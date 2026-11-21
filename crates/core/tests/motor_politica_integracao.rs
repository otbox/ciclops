//! Teste de integração ponta a ponta da ligação Política_Atenção → Motor_Eventos (Task 3.19).
//!
//! Diferente da suíte pura de `politica_atencao.rs`, aqui os `ResultadoColeta` entram pelo canal
//! `mpsc` real do Motor_Eventos, numa tarefa de vida longa, e observamos os três lados do efeito:
//! a linha em `alertas`/`eventos.gerou_alerta`, os `NotificacaoParams` entregues ao
//! `NotificationSink` falso e a Resposta_Falada entregue à seam da fila de TTS. Nenhum teste abre
//! sessão D-Bus nem toca em `espeak-ng`.
//!
//! Cobertura: queda → Alerta + notificação; repetição na janela → contagem + `replaces_id`;
//! janela expirada → nada novo; recuperação → resolvido + notificação original fechada; e falha
//! de notificação → logada sem abortar o consumidor.

#[allow(dead_code)]
mod apoio;

use apoio::servicos_teste::inserir_servico_teste;
use chrono::{Duration as ChronoDuration, Utc};
use ciclops_core::atencao::{ModoOperacaoMemoria, VozHabilitadaMemoria};
use ciclops_core::dbus::notificacoes::{
    ErroNotificacao, FakeNotificacaoSink, NotificationSink, ICONE_CRITICO,
};
use ciclops_core::eventos::motor::{
    EfeitosMotor, FalaFalsa, FilaFalaSumidouro, MotorEventos, SumidouroFala,
};
use ciclops_core::modelo::{AlvoColeta, EstadoColetado, ResultadoColeta};
use ciclops_core::persistencia::obter_migracoes;
use ciclops_core::voz::tts::{criar_fila_com_falador, FaladorFalso, RegistroFala};
use rusqlite::{params, Connection};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio::time::timeout;

/// Limite para a tarefa consumidora da fila drenar e terminar.
const LIMIATE_FALA: Duration = Duration::from_secs(5);

/// Banco em memória com cache compartilhado: o motor toma posse de uma conexão e o teste mantém
/// outra para semear e inspecionar `alertas`/`eventos`.
fn abrir_banco_compartilhado(nome: &str) -> (Connection, Connection) {
    let uri = format!("file:ciclops_task319_{nome}?mode=memory&cache=shared");
    let mut conn_teste = Connection::open(&uri).expect("abrir conexão de teste");
    conn_teste
        .execute_batch("PRAGMA foreign_keys = ON;")
        .expect("ativar chaves estrangeiras");
    obter_migracoes()
        .to_latest(&mut conn_teste)
        .expect("aplicar migrações");

    let conn_motor = Connection::open(&uri).expect("abrir conexão do Motor_Eventos");
    conn_motor
        .execute_batch("PRAGMA foreign_keys = ON;")
        .expect("ativar chaves estrangeiras no motor");
    (conn_teste, conn_motor)
}

fn inserir_servico(conn: &Connection, id: i64) {
    inserir_servico_teste(
        conn,
        id,
        "nginx",
        "processo",
        &AlvoColeta::Processo {
            nome_ou_pid: "nginx".into(),
        },
        60,
        10,
        None,
        true,
    );
}

fn queda(servico_id: i64, motivo: &str) -> ResultadoColeta {
    ResultadoColeta {
        servico_id,
        tipo_verificacao: "processo",
        resultado: Ok(EstadoColetado::ComProblema {
            motivo: motivo.to_string(),
        }),
        coletado_em: Instant::now(),
    }
}

fn recuperacao(servico_id: i64) -> ResultadoColeta {
    ResultadoColeta {
        servico_id,
        tipo_verificacao: "processo",
        resultado: Ok(EstadoColetado::Operacional { detalhe: None }),
        coletado_em: Instant::now(),
    }
}

/// Envia os itens pelo canal real e deixa o Motor_Eventos drená-los até o fim.
async fn executar_motor(conn_motor: Connection, efeitos: EfeitosMotor, itens: Vec<ResultadoColeta>) -> MotorEventos {
    let (remetente, receptor) = mpsc::channel::<ResultadoColeta>(16);
    for item in itens {
        remetente
            .send(item)
            .await
            .expect("produtor não conseguiu enviar ao canal único");
    }
    drop(remetente);

    let mut motor = MotorEventos::com_efeitos(conn_motor, efeitos);
    motor.executar(receptor).await;
    motor
}

/// Episódio deixado por uma execução anterior, com `fim_janela_debounce` já no passado: serve para
/// exercitar o ramo `REGISTRA` sem `sleep` de 300 segundos.
fn semear_episodio_expirado(conn: &Connection, servico_id: i64) -> i64 {
    let aberto = Utc::now() - ChronoDuration::seconds(600);
    let fim = Utc::now() - ChronoDuration::seconds(60);
    conn.execute(
        "INSERT INTO eventos
            (servico_id, coletor_tipo, tipo_evento, severidade, dados_brutos_json, ocorrido_em, gerou_alerta)
         VALUES (?1, 'processo', 'queda_servico', 'Relevante', '{}', ?2, 1)",
        params![servico_id, aberto.to_rfc3339()],
    )
    .expect("semear Evento origem");
    let evento_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO alertas
            (evento_origem_id, servico_id, tipo_evento, contagem, manifestado, notificacao_dbus_id,
             aberto_em, fim_janela_debounce)
         VALUES (?1, ?2, 'queda_servico', 3, 1, 7, ?3, ?4)",
        params![evento_id, servico_id, aberto.to_rfc3339(), fim.to_rfc3339()],
    )
    .expect("semear Alerta aberto com janela expirada");
    conn.last_insert_rowid()
}

/// Sequência completa do fluxograma 5.2/5.3 pela fila real. A Severidade é Crítica para que o
/// mesmo Evento produza notificação visual **e** Resposta_Falada (Req 6.3) e para verificar
/// `expire_timeout_ms = 0` (Req 8.3).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queda_repetida_e_recuperacao_persistem_e_entregam_efeitos() {
    const SERVICO_ID: i64 = 201;

    let (conn, conn_motor) = abrir_banco_compartilhado("fluxo_completo");
    inserir_servico(&conn, SERVICO_ID);
    conn.execute(
        "UPDATE config_tipo_evento SET severidade_padrao = 'Critico' WHERE tipo_evento = 'queda_servico'",
        [],
    )
    .expect("tornar a queda Crítica");

    let sink = FakeNotificacaoSink::default();
    let fala = FalaFalsa::default();
    let voz_habilitada = VozHabilitadaMemoria::new();
    voz_habilitada.definir(true);
    let efeitos = EfeitosMotor {
        notificacao: Arc::new(sink.clone()) as Arc<dyn NotificationSink>,
        modo: ModoOperacaoMemoria::new(),
        fala: Arc::new(fala.clone()) as Arc<dyn SumidouroFala>,
        voz_habilitada,
    };

    let motor = executar_motor(
        conn_motor,
        efeitos,
        vec![
            queda(SERVICO_ID, "nginx fora"),
            queda(SERVICO_ID, "nginx ainda fora"),
            recuperacao(SERVICO_ID),
        ],
    )
    .await;

    // Persistência: a queda abriu UM Alerta; só o Evento que o abriu marca gerou_alerta = 1.
    let (total_eventos, marcados): (i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(gerou_alerta), 0) FROM eventos",
            [],
            |linha| Ok((linha.get(0)?, linha.get(1)?)),
        )
        .expect("contar Eventos");
    assert_eq!(total_eventos, 3);
    assert_eq!(marcados, 1, "apenas o Evento que abriu o Alerta marca gerou_alerta");

    let (total_alertas, contagem, manifestado, dbus_id, resolvido): (
        i64,
        i64,
        i64,
        Option<u32>,
        Option<String>,
    ) = conn
        .query_row(
            "SELECT COUNT(*), MAX(contagem), MAX(manifestado), MAX(notificacao_dbus_id), MAX(resolvido_em)
             FROM alertas",
            [],
            |linha| Ok((linha.get(0)?, linha.get(1)?, linha.get(2)?, linha.get(3)?, linha.get(4)?)),
        )
        .expect("inspecionar Alerta");
    assert_eq!(total_alertas, 1, "a repetição nunca cria um segundo Alerta");
    assert_eq!(contagem, 2, "a ocorrência dentro da janela incrementa a contagem");
    assert_eq!(manifestado, 1);
    assert!(resolvido.is_some(), "a recuperação marcou resolvido_em");
    assert_eq!(dbus_id, Some(2), "o id da notificação atualizada substitui o original");

    // Efeitos: manifestação (id 1), atualização com replaces_id = 1 (id 2) e recuperação (id 3).
    let registro = sink.registro();
    assert_eq!(registro.len(), 3, "três notificações: abertura, atualização, recuperação");
    assert_eq!(registro[0].summary, "Crítico: nginx");
    assert_eq!(registro[0].body, "nginx fora — via Coletor processo");
    assert_eq!(registro[0].replaces_id, 0);
    assert_eq!(registro[0].expire_timeout_ms, 0, "Req 8.3");
    assert_eq!(registro[0].app_icon, ICONE_CRITICO);

    assert_eq!(registro[1].replaces_id, 1, "ATUALIZA reusa o id da notificação em tela");
    assert!(
        registro[1].body.contains("2ª ocorrência"),
        "a contagem atualizada precisa aparecer no corpo: {}",
        registro[1].body
    );
    assert!(
        registro[2].summary.contains("Serviço recuperado"),
        "a recuperação emite o Alerta de recuperação (Req 2.3/6.5)"
    );
    assert_eq!(
        sink.fechados(),
        vec![2],
        "a recuperação fecha a notificação que estava em tela"
    );

    assert_eq!(
        fala.textos().len(),
        1,
        "a Resposta_Falada Crítica é entregue uma vez, na manifestação"
    );

    assert!(motor.alertas_abertos().is_empty(), "LIMPA removeu o episódio do mapa");
}

/// Depois de `fim_contagem`, o episódio continua aberto mas nada é reemitido (Opção B).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn janela_expirada_nao_gera_alerta_nem_notificacao() {
    const SERVICO_ID: i64 = 202;

    let (conn, conn_motor) = abrir_banco_compartilhado("janela_expirada");
    inserir_servico(&conn, SERVICO_ID);
    let id_aberto = semear_episodio_expirado(&conn, SERVICO_ID);

    let sink = FakeNotificacaoSink::default();
    let efeitos = EfeitosMotor {
        notificacao: Arc::new(sink.clone()) as Arc<dyn NotificationSink>,
        ..EfeitosMotor::default()
    };
    let motor = executar_motor(conn_motor, efeitos, vec![queda(SERVICO_ID, "ainda fora")]).await;

    let (total, contagem, resolvido): (i64, i64, Option<String>) = conn
        .query_row(
            "SELECT COUNT(*), MAX(contagem), MAX(resolvido_em) FROM alertas",
            [],
            |linha| Ok((linha.get(0)?, linha.get(1)?, linha.get(2)?)),
        )
        .expect("inspecionar Alertas");
    assert_eq!(total, 1, "janela expirada não abre outro episódio");
    assert_eq!(contagem, 3, "contagem congelada depois de fim_contagem");
    assert!(resolvido.is_none());

    let mapa = motor.alertas_abertos();
    assert_eq!(mapa.len(), 1);
    assert_eq!(
        mapa.get(&(SERVICO_ID, "queda_servico".to_string())).unwrap().alerta_id,
        id_aberto
    );

    assert!(sink.registro().is_empty(), "REGISTRA não emite notificação");
    assert!(sink.fechados().is_empty());

    let gerou: i64 = conn
        .query_row(
            "SELECT gerou_alerta FROM eventos WHERE tipo_evento = 'queda_servico' AND gerou_alerta = 0",
            [],
            |linha| linha.get(0),
        )
        .expect("o Evento repetido fica sem Alerta");
    assert_eq!(gerou, 0);
}

/// Uma falha no sink é logada e não aborta a tarefa de vida longa: o segundo Evento ainda é
/// processado e persistido (design seção 11).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn falha_de_notificacao_nao_aborta_o_consumidor() {
    let (conn, conn_motor) = abrir_banco_compartilhado("falha_notificacao");
    for id in [203, 204] {
        inserir_servico(&conn, id);
    }

    let sink = FakeNotificacaoSink::que_falha(ErroNotificacao::FalhaChamada(
        "Notify devolveu erro".to_string(),
    ));
    let efeitos = EfeitosMotor {
        notificacao: Arc::new(sink.clone()) as Arc<dyn NotificationSink>,
        ..EfeitosMotor::default()
    };
    let motor = executar_motor(
        conn_motor,
        efeitos,
        vec![queda(203, "fora"), queda(204, "fora")],
    )
    .await;

    let (alertas, eventos, marcados): (i64, i64, i64) = conn
        .query_row(
            "SELECT
                (SELECT COUNT(*) FROM alertas),
                (SELECT COUNT(*) FROM eventos),
                (SELECT COALESCE(SUM(gerou_alerta), 0) FROM eventos)",
            [],
            |linha| Ok((linha.get(0)?, linha.get(1)?, linha.get(2)?)),
        )
        .expect("contar Alertas e Eventos");
    assert_eq!(alertas, 2, "os dois Eventos foram processados apesar da falha");
    assert_eq!(eventos, 2);
    assert_eq!(marcados, 2, "a falha da notificação não impede a persistência");
    assert_eq!(sink.registro().len(), 2);
    assert_eq!(motor.alertas_abertos().len(), 2);
}

/// Prepara um banco com `queda_servico` Crítica e um falador falso ligado à fila real de TTS
/// através da seam do motor (Task 3.21). Devolve também o `FaladorFalso` para observação.
fn preparar_com_fila_real(
    nome: &str,
    servico_id: i64,
    voz_habilitada: bool,
) -> (
    Connection,
    Connection,
    FakeNotificacaoSink,
    FaladorFalso,
    tokio::task::JoinHandle<()>,
    EfeitosMotor,
) {
    let (conn, conn_motor) = abrir_banco_compartilhado(nome);
    inserir_servico(&conn, servico_id);
    conn.execute(
        "UPDATE config_tipo_evento SET severidade_padrao = 'Critico' WHERE tipo_evento = 'queda_servico'",
        [],
    )
    .expect("tornar a queda Crítica");

    let (falador, _inicios) = FaladorFalso::novo();
    let (fila, tarefa_fala) = criar_fila_com_falador(falador.clone());
    let sink = FakeNotificacaoSink::default();
    let voz = VozHabilitadaMemoria::new();
    voz.definir(voz_habilitada);

    let efeitos = EfeitosMotor {
        notificacao: Arc::new(sink.clone()) as Arc<dyn NotificationSink>,
        modo: ModoOperacaoMemoria::new(),
        fala: Arc::new(FilaFalaSumidouro::novo(fila)),
        voz_habilitada: voz,
    };
    (conn, conn_motor, sink, falador, tarefa_fala, efeitos)
}

/// Aceite (a): um Evento Crítico com voz habilitada coloca o texto na fila real. O falador falso
/// observa a fala sem abrir `espeak-ng`; a notificação visual continua sendo entregue (Req 6.3).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn evento_critico_com_voz_habilitada_fala_pela_fila_real() {
    const SERVICO_ID: i64 = 205;
    let (_conn, conn_motor, sink, falador, tarefa_fala, efeitos) =
        preparar_com_fila_real("voz_habilitada", SERVICO_ID, true);

    let motor = executar_motor(conn_motor, efeitos, vec![queda(SERVICO_ID, "nginx fora")]).await;
    drop(motor); // solta o clone da alça da fila guardado na seam
    timeout(LIMIATE_FALA, tarefa_fala).await.unwrap().unwrap();

    let texto = format!("Alerta crítico: queda_servico para o serviço Some({SERVICO_ID})");
    assert_eq!(
        falador.registro(),
        vec![RegistroFala::Inicio(texto.clone()), RegistroFala::Fim(texto)],
        "a Resposta_Falada do Evento Crítico deve chegar à fila e ser falada uma vez"
    );
    assert_eq!(falador.max_concorrencia(), 1);
    assert_eq!(sink.registro().len(), 1, "a notificação visual permanece (Req 6.3)");
}

/// Aceite (b): com a voz desabilitada nada é enfileirado, e a resposta em texto/notificação e a
/// persistência do Alerta permanecem intactas (Req 13.4/15.5).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn evento_critico_com_voz_desabilitada_nao_fala_mas_notifica() {
    const SERVICO_ID: i64 = 206;
    let (conn, conn_motor, sink, falador, tarefa_fala, efeitos) =
        preparar_com_fila_real("voz_desabilitada", SERVICO_ID, false);

    let motor = executar_motor(conn_motor, efeitos, vec![queda(SERVICO_ID, "nginx fora")]).await;
    drop(motor);
    timeout(LIMIATE_FALA, tarefa_fala).await.unwrap().unwrap();

    assert!(falador.registro().is_empty(), "voz desabilitada: nenhum item na fila");
    assert_eq!(
        sink.registro().len(),
        1,
        "a resposta em texto/notificação permanece intacta (Req 15.5)"
    );
    let alertas: i64 = conn
        .query_row("SELECT COUNT(*) FROM alertas", [], |linha| linha.get(0))
        .expect("contar Alertas");
    assert_eq!(alertas, 1, "o gate de voz não interfere na persistência do Alerta");
}
