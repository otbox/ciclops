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
