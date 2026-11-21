//! Testes de integração da Resposta_Falada (design seção 6.5, Requisito 6.3).
//!
//! O nó `MARCAV` e o handler `falar_resposta` não fazem `spawn`: enviam o texto a uma fila
//! `mpsc` consumida por uma única tarefa. Estes testes usam o [`FaladorFalso`] para observar a
//! ordem das falas sem depender de áudio real — dois Eventos Críticos em sequência rápida só
//! começam a segunda fala depois que a primeira termina. Um teste separado exerce o binário
//! `espeak-ng` real para provar a forma da invocação (`-v pt-br --stdin`).

use ciclops_core::voz::tts::{
    criar_fila_com_falador, Falador, FaladorEspeak, FaladorFalso, RegistroFala,
};
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;
use tokio::time::timeout;
use tracing_subscriber::fmt::MakeWriter;

/// Limite para a tarefa consumidora da fila drenar e terminar.
const ESPERA_FILA: Duration = Duration::from_secs(5);

/// Limite para esperar eventos que devem acontecer.
const LIMIATE: Duration = Duration::from_secs(5);
/// Janela curta para afirmar que um evento **não** aconteceu (sem dormir muito).
const SEM_EVENTO: Duration = Duration::from_millis(150);

/// Escritor em memória para capturar os `tracing::warn!` do consumidor sem depender de terminal.
#[derive(Clone, Default)]
struct EscritorMemoria(Arc<Mutex<Vec<u8>>>);

struct GuardaEscrita(Arc<Mutex<Vec<u8>>>);

impl Write for GuardaEscrita {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for EscritorMemoria {
    type Writer = GuardaEscrita;

    fn make_writer(&'a self) -> Self::Writer {
        GuardaEscrita(self.0.clone())
    }
}

#[tokio::test]
async fn test_dois_eventos_criticos_nao_sobrepoem_a_fala() {
    let (liberar_primeiro, primeiro_gate) = oneshot::channel();
    let (liberar_segundo, segundo_gate) = oneshot::channel();
    let (falador, mut inicios) = FaladorFalso::novo();
    let falador = falador.com_gate(primeiro_gate).com_gate(segundo_gate);
    let (fila, tarefa) = criar_fila_com_falador(falador.clone());

    let texto1 = "Alerta crítico: queda_servico para o serviço Some(7)";
    let texto2 = "Alerta crítico: falha_coleta para o serviço Some(9)";

    // Dois "Eventos Críticos" em sequência rápida: cada handler só envia ao canal.
    fila.falar(texto1).unwrap();
    fila.falar(texto2).unwrap();

    assert_eq!(
        timeout(LIMIATE, inicios.recv()).await.unwrap().unwrap(),
        texto1,
        "a primeira fala deve começar"
    );
    assert!(
        timeout(SEM_EVENTO, inicios.recv()).await.is_err(),
        "a segunda fala não pode começar antes de o primeiro processo terminar"
    );
    assert_eq!(falador.max_concorrencia(), 1);

    liberar_primeiro.send(()).unwrap();
    assert_eq!(
        timeout(LIMIATE, inicios.recv()).await.unwrap().unwrap(),
        texto2,
        "a segunda fala começa assim que a primeira termina"
    );
    assert!(
        timeout(SEM_EVENTO, inicios.recv()).await.is_err(),
        "não há terceira fala: a fila processa exatamente os dois itens"
    );

    liberar_segundo.send(()).unwrap();
    drop(fila);
    timeout(LIMIATE, tarefa).await.unwrap().unwrap();

    assert_eq!(
        falador.max_concorrencia(),
        1,
        "nunca pode haver mais de um espeak-ng falando ao mesmo tempo"
    );
    assert_eq!(
        falador.registro(),
        vec![
            RegistroFala::Inicio(texto1.to_string()),
            RegistroFala::Fim(texto1.to_string()),
            RegistroFala::Inicio(texto2.to_string()),
            RegistroFala::Fim(texto2.to_string()),
        ]
    );
}

#[tokio::test]
async fn test_falha_de_spawn_e_logada_e_a_fila_continua() {
    // Subscriber restrito à thread do teste (current_thread), equivalente ao padrão usado
    // nos testes de notificação. Captura o `tracing::warn!` do consumidor da fila.
    let memoria = EscritorMemoria::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(memoria.clone())
        .with_level(true)
        .with_ansi(false)
        .without_time()
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let (falador, _inicios) = FaladorFalso::novo();
    let falador = falador.com_falha_spawn("texto-ruim");
    let (fila, tarefa) = criar_fila_com_falador(falador.clone());

    fila.falar("texto-ruim").unwrap();
    fila.falar("texto-bom").unwrap();
    drop(fila);

    timeout(LIMIATE, tarefa).await.unwrap().unwrap();
    drop(_guard);

    let logs = String::from_utf8_lossy(&memoria.0.lock().unwrap()).into_owned();
    assert!(logs.contains("WARN"), "esperado log de aviso: {logs}");
    assert!(
        logs.contains("Falha ao sintetizar Resposta_Falada"),
        "esperado aviso sobre a fala falhada: {logs}"
    );
    assert_eq!(
        falador.registro(),
        vec![
            RegistroFala::Inicio("texto-ruim".to_string()),
            RegistroFala::FalhaSpawn("texto-ruim".to_string()),
            RegistroFala::Inicio("texto-bom".to_string()),
            RegistroFala::Fim("texto-bom".to_string()),
        ],
        "a falha do primeiro item não pode impedir o segundo de ser falado"
    );
    assert_eq!(falador.max_concorrencia(), 1);
}

#[tokio::test]
async fn test_invocacao_real_espeak_ng_stdin_pt_br() {
    // Máquina de referência (P17): se o binário não estiver instalado, nada a provar aqui.
    if tokio::process::Command::new("espeak-ng")
        .arg("--version")
        .output()
        .await
        .is_err()
    {
        eprintln!("espeak-ng ausente; teste de integração real ignorado");
        return;
    }

    let falador = FaladorEspeak;
    falador
        .falar("Teste de síntese de voz do Ciclops em português".to_string())
        .await
        .expect("espeak-ng -v pt-br --stdin deve terminar com código 0 nesta máquina");
}

// ---------------------------------------------------------------------------
// Task 3.21 — o handler `falar_resposta` e o Motor_Eventos partilham a MESMA fila.
// ---------------------------------------------------------------------------

use ciclops_core::atencao::{ModoOperacaoMemoria, VozHabilitadaMemoria};
use ciclops_core::dbus::notificacoes::{FakeNotificacaoSink, NotificationSink};
use ciclops_core::eventos::motor::{EfeitosMotor, FilaFalaSumidouro, MotorEventos};
use ciclops_core::ipc::consultas::Consultas;
use ciclops_core::ipc::servidor::{ProcessadorDominio, ProcessadorMensagens};
use ciclops_core::modelo::{AlvoColeta, EstadoColetado, ModoOperacao, ResultadoColeta};
use ciclops_core::persistencia::{abrir_conexao_memoria, obter_migracoes};
use ciclops_ipc_proto::Mensagem;
use rusqlite::Connection;
use std::time::Instant;

/// Processador IPC ligado a uma fila já existente, com modo/voz controlados pelo teste.
fn processador_com_fila(
    fila: ciclops_core::voz::tts::FilaFala,
    modo: ModoOperacaoMemoria,
    voz: VozHabilitadaMemoria,
) -> ProcessadorDominio {
    ProcessadorDominio::com_fala(
        Consultas::com_conexao(abrir_conexao_memoria().unwrap()),
        fila,
        modo,
        voz,
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn falar_resposta_reaches_the_same_queue() {
    let (falador, _inicios) = FaladorFalso::novo();
    let (fila, tarefa_fala) = criar_fila_com_falador(falador.clone());
    let voz = VozHabilitadaMemoria::new();
    voz.definir(true); // o gate global é explícito no teste, não depende do padrão
    let processador = processador_com_fila(fila.clone(), ModoOperacaoMemoria::new(), voz);

    let respostas = processador
        .processar(Mensagem::FalarResposta {
            id: "r1".to_string(),
            texto: "resposta direta".to_string(),
        })
        .await;
    assert!(respostas.is_empty(), "falar_resposta não responde ao cliente");

    drop(processador);
    drop(fila);
    timeout(ESPERA_FILA, tarefa_fala).await.unwrap().unwrap();
    assert_eq!(
        falador.registro(),
        vec![
            RegistroFala::Inicio("resposta direta".to_string()),
            RegistroFala::Fim("resposta direta".to_string()),
        ]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn falar_resposta_suprimida_por_voz_ou_modo_nao_entra_na_fila() {
    let (falador, _inicios) = FaladorFalso::novo();
    let (fila, tarefa_fala) = criar_fila_com_falador(falador.clone());

    // Voz desabilitada: nada é enfileirado (Req 15.5).
    let voz = VozHabilitadaMemoria::new();
    voz.definir(false);
    let processador = processador_com_fila(fila.clone(), ModoOperacaoMemoria::new(), voz);
    let _ = processador
        .processar(Mensagem::FalarResposta {
            id: "r2".to_string(),
            texto: "voz desligada".to_string(),
        })
        .await;
    drop(processador);

    // Concentração suprime a resposta direta (tratada como Relevante para fins de TTS).
    // A voz fica habilitada para isolar a supressão pelo modo.
    let modo = ModoOperacaoMemoria::new();
    modo.definir(ModoOperacao::Concentracao);
    let voz = VozHabilitadaMemoria::new();
    voz.definir(true);
    let processador = processador_com_fila(fila.clone(), modo, voz);
    let _ = processador
        .processar(Mensagem::FalarResposta {
            id: "r3".to_string(),
            texto: "modo concentracao".to_string(),
        })
        .await;
    drop(processador);
    drop(fila);

    timeout(ESPERA_FILA, tarefa_fala).await.unwrap().unwrap();
    assert!(
        falador.registro().is_empty(),
        "nem voz desabilitada nem supressão pelo modo podem enfileirar fala"
    );
}

/// Banco em memória com cache compartilhado para o teste que mistura Motor_Eventos e IPC.
fn banco_compartilhado(nome: &str) -> (Connection, Connection) {
    let uri = format!("file:ciclops_321_{nome}?mode=memory&cache=shared");
    let mut teste = Connection::open(&uri).unwrap();
    teste.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    obter_migracoes().to_latest(&mut teste).unwrap();
    let motor = Connection::open(&uri).unwrap();
    motor.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    (teste, motor)
}

/// Aceite (c) reforçado: os dois produtores (motor e `falar_resposta`) usam a mesma fila, e a
/// serialização vale também entre eles — o texto do IPC só começa quando a fala do motor termina.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn motor_e_ipc_compartilham_fila_e_serializam_falas() {
    const SERVICO_ID: i64 = 210;
    let (liberar_primeira, primeiro_gate) = oneshot::channel();
    let (falador, mut inicios) = FaladorFalso::novo();
    let falador = falador.com_gate(primeiro_gate);
    let (fila, tarefa_fala) = criar_fila_com_falador(falador.clone());

    // Motor com o efeito falado ligado à MESMA fila usada pelo IPC.
    let (conn, conn_motor) = banco_compartilhado("mesma_fila");
    conn.execute(
        "INSERT INTO servicos_monitorados
            (id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, criado_em)
         VALUES (?1, 'nginx', 'processo', ?2, 60, 10, '2026-01-01T00:00:00Z')",
        rusqlite::params![
            SERVICO_ID,
            serde_json::to_string(&AlvoColeta::Processo {
                nome_ou_pid: "nginx".into(),
            })
            .unwrap()
        ],
    )
    .unwrap();
    conn.execute(
        "UPDATE config_tipo_evento SET severidade_padrao = 'Critico' WHERE tipo_evento = 'queda_servico'",
        [],
    )
    .unwrap();

    let voz = VozHabilitadaMemoria::new();
    voz.definir(true);
    let efeitos = EfeitosMotor {
        notificacao: Arc::new(FakeNotificacaoSink::default()) as Arc<dyn NotificationSink>,
        modo: ModoOperacaoMemoria::new(),
        fala: Arc::new(FilaFalaSumidouro::novo(fila.clone())),
        voz_habilitada: voz.clone(),
    };
    let (remetente, receptor) = tokio::sync::mpsc::channel::<ResultadoColeta>(4);
    remetente
        .send(ResultadoColeta {
            servico_id: SERVICO_ID,
            tipo_verificacao: "processo",
            resultado: Ok(EstadoColetado::ComProblema {
                motivo: "nginx fora".to_string(),
            }),
            coletado_em: Instant::now(),
        })
        .await
        .unwrap();
    drop(remetente);
    let mut motor = MotorEventos::com_efeitos(conn_motor, efeitos);
    motor.executar(receptor).await;

    let texto_motor =
        format!("Alerta crítico: queda_servico para o serviço Some({SERVICO_ID})");
    assert_eq!(
        timeout(ESPERA_FILA, inicios.recv()).await.unwrap().unwrap(),
        texto_motor,
        "a fala do Evento Crítico começa primeiro"
    );

    // Enquanto a primeira fala está travada no gate, o IPC enfileira a resposta direta.
    let processador = processador_com_fila(fila.clone(), ModoOperacaoMemoria::new(), voz);
    let _ = processador
        .processar(Mensagem::FalarResposta {
            id: "r4".to_string(),
            texto: "resposta via ipc".to_string(),
        })
        .await;
    assert!(
        timeout(Duration::from_millis(150), inicios.recv()).await.is_err(),
        "a resposta do IPC não pode começar antes de a fala do motor terminar"
    );
    assert_eq!(falador.max_concorrencia(), 1);

    liberar_primeira.send(()).unwrap();
    assert_eq!(
        timeout(ESPERA_FILA, inicios.recv()).await.unwrap().unwrap(),
        "resposta via ipc",
        "a resposta do IPC usa a mesma fila e só fala depois"
    );

    drop(processador);
    drop(motor);
    drop(fila);
    timeout(ESPERA_FILA, tarefa_fala).await.unwrap().unwrap();
    assert_eq!(falador.max_concorrencia(), 1, "uma única fala por vez, sempre");
}
