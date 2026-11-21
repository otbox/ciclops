//! Testes de integração da persistência do Registro_Eventos (design seção 9.2, nó `LOG` da
//! seção 5.2). O Motor_Eventos real consome o canal, classifica cada resultado com o estado
//! anterior e grava o Evento antes de qualquer decisão de Alerta. Nenhum teste usa rede/LLM.

#[allow(dead_code)]
mod apoio;

use apoio::servicos_teste::inserir_servico_teste;
use ciclops_core::eventos::{MotorEventos, ProcessadorResultado};
use ciclops_core::modelo::{AlvoColeta, ErroColeta, EstadoColetado, ResultadoColeta};
use ciclops_core::persistencia::obter_migracoes;
use rusqlite::Connection;
use std::time::Instant;
use tokio::sync::mpsc;

const SERVICO_ID: i64 = 42;

/// A conexão do Motor_Eventos fica presa ao struct; um banco em memória com cache compartilhado
/// permite que o teste mantenha a sua própria conexão e inspecione `eventos`/`alertas` depois.
/// Cada teste usa um nome distinto para não compartilhar estado com os demais em paralelo.
fn abrir_banco_para_teste(nome: &str) -> (Connection, Connection) {
    let uri = format!("file:ciclops_task34_{nome}?mode=memory&cache=shared");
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

fn registrar_servico(conn: &Connection) {
    inserir_servico_teste(
        conn,
        SERVICO_ID,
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

/// Evento antigo semeado só para fixar o estado anterior pelo bootstrap (design seção 5.1).
fn semear_evento(conn: &Connection, tipo_evento: &str, ocorrido_em: &str) {
    conn.execute(
        "INSERT INTO eventos
            (servico_id, coletor_tipo, tipo_evento, severidade, dados_brutos_json, ocorrido_em, gerou_alerta)
         VALUES (?1, 'processo', ?2, 'Relevante', '{}', ?3, 0)",
        rusqlite::params![SERVICO_ID, tipo_evento, ocorrido_em],
    )
    .expect("falha ao semear evento no SQLite de teste");
}

fn resultado(resultado: Result<EstadoColetado, ErroColeta>) -> ResultadoColeta {
    ResultadoColeta {
        servico_id: SERVICO_ID,
        tipo_verificacao: "processo",
        resultado,
        coletado_em: Instant::now(),
    }
}

/// Envia os resultados em ordem pelo canal real e deixa o Motor_Eventos drená-los.
async fn processar(conn: Connection, resultados: Vec<ResultadoColeta>) {
    let (remetente, receptor) = mpsc::channel::<ResultadoColeta>(16);
    for item in resultados {
        remetente
            .send(item)
            .await
            .expect("produtor não conseguiu enviar ao canal único");
    }
    drop(remetente);

    let mut motor = MotorEventos::new(conn);
    motor.executar(receptor).await;
}

fn contar(conn: &Connection, tabela: &str) -> i64 {
    // `tabela` é literal fornecido pelo próprio teste, nunca entrada externa.
    conn.query_row(&format!("SELECT COUNT(*) FROM {tabela}"), [], |linha| {
        linha.get(0)
    })
    .expect("falha ao contar linhas")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn todo_evento_classificado_e_registrado_em_eventos() {
    let (conn, conn_motor) = abrir_banco_para_teste("sequencia");
    registrar_servico(&conn);

    // Quatro transições conhecidas, seguidas de um sucesso sem transição (classificar -> None).
    let resultados = vec![
        resultado(Err(ErroColeta::TempoEsgotado)),
        resultado(Ok(EstadoColetado::Operacional {
            detalhe: Some("http 200".to_string()),
        })),
        resultado(Ok(EstadoColetado::ComProblema {
            motivo: "http 500".to_string(),
        })),
        resultado(Ok(EstadoColetado::Operacional { detalhe: None })),
        resultado(Ok(EstadoColetado::Operacional { detalhe: None })),
    ];
    processar(conn_motor, resultados).await;

    // O quinto resultado não classifica como Evento: nada é gravado por ele.
    assert_eq!(contar(&conn, "eventos"), 4);
    assert_eq!(
        contar(&conn, "alertas"),
        2,
        "a Política_Atenção abre um Alerta por episódio Relevante; as recuperações só os resolvem"
    );

    let esperados = [
        ("falha_coleta", "Relevante"),
        ("recuperacao_coleta", "Informativo"),
        ("queda_servico", "Relevante"),
        ("recuperacao_servico", "Informativo"),
    ];
    let mut stmt = conn
        .prepare(
            "SELECT id, servico_id, coletor_tipo, tipo_evento, severidade, dados_brutos_json,
                    ocorrido_em, gerou_alerta
             FROM eventos ORDER BY id ASC",
        )
        .expect("preparar consulta de eventos");
    let linhas = stmt
        .query_map([], |linha| {
            Ok((
                linha.get::<_, i64>(0)?,
                linha.get::<_, Option<i64>>(1)?,
                linha.get::<_, Option<String>>(2)?,
                linha.get::<_, String>(3)?,
                linha.get::<_, String>(4)?,
                linha.get::<_, String>(5)?,
                linha.get::<_, String>(6)?,
                linha.get::<_, i64>(7)?,
            ))
        })
        .expect("consultar eventos")
        .map(|linha| linha.expect("ler linha de evento"))
        .collect::<Vec<_>>();

    let mut id_anterior = 0;
    for (indice, linha) in linhas.iter().enumerate() {
        let (id, servico_id, coletor_tipo, tipo_evento, severidade, _, ocorrido_em, gerou_alerta) =
            linha;
        let (tipo_esperado, severidade_esperada) = esperados[indice];

        assert!(
            *id > id_anterior,
            "eventos é append-only: ids devem crescer"
        );
        id_anterior = *id;
        assert_eq!(*servico_id, Some(SERVICO_ID));
        assert_eq!(coletor_tipo.as_deref(), Some("processo"));
        assert_eq!(tipo_evento, tipo_esperado, "ordem das transições divergiu");
        assert_eq!(
            severidade, severidade_esperada,
            "severidade gravada para {tipo_evento}"
        );
        assert!(
            !ocorrido_em.is_empty(),
            "ocorrido_em deve ser RFC 3339 preenchido"
        );
        // A falha de coleta (0) e a queda (2) abriram episódios; as recuperações não abrem.
        let gerou_alerta_esperado = if indice == 0 || indice == 2 { 1 } else { 0 };
        assert_eq!(
            *gerou_alerta, gerou_alerta_esperado,
            "gerou_alerta é marcado na mesma transação que cria o Alerta (Task 3.19)"
        );

        // A severidade gravada tem de ser a mesma que está no banco para o tipo (Req 6.6).
        let severidade_config: String = conn
            .query_row(
                "SELECT severidade_padrao FROM config_tipo_evento WHERE tipo_evento = ?1",
                [tipo_evento.as_str()],
                |linha| linha.get(0),
            )
            .expect("tipo_evento sem linha em config_tipo_evento");
        assert_eq!(*severidade, severidade_config);
    }

    // Os dados brutos guardam o desfecho da coleta, não um placeholder.
    let brutos_queda: &String = &linhas[2].5;
    assert!(
        brutos_queda.contains("http 500"),
        "dados_brutos_json deveria conter o motivo reportado pelo Coletor: {brutos_queda}"
    );
    let brutos_falha: &String = &linhas[0].5;
    assert!(
        brutos_falha.contains("tempo_esgotado"),
        "dados_brutos_json deveria conter a variante de ErroColeta: {brutos_falha}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn evento_informativo_e_registrado_sem_gerar_alerta() {
    let (conn, conn_motor) = abrir_banco_para_teste("informativo");
    registrar_servico(&conn);
    semear_evento(&conn, "falha_coleta", "2026-01-01T00:00:00Z");

    // Após a falha semeada, um sucesso classifica como recuperacao_coleta — Informativo (Req 6.1).
    processar(
        conn_motor,
        vec![resultado(Ok(EstadoColetado::Operacional { detalhe: None }))],
    )
    .await;

    let (severidade, gerou_alerta): (String, i64) = conn
        .query_row(
            "SELECT severidade, gerou_alerta FROM eventos WHERE tipo_evento = 'recuperacao_coleta'",
            [],
            |linha| Ok((linha.get(0)?, linha.get(1)?)),
        )
        .expect("Evento Informativo de recuperação não foi registrado");
    assert_eq!(severidade, "Informativo");
    assert_eq!(gerou_alerta, 0);
    assert_eq!(
        contar(&conn, "alertas"),
        0,
        "Evento Informativo nunca gera notificação, mas sempre é registrado (Req 6.1)"
    );
}

/// Processador observador: no instante em que é chamado, o Evento já está em `eventos` e a
/// decisão de Alerta já foi persistida pelo Motor_Eventos (a ordem do design seção 5.2 é
/// classificar → logar → persistir o Alerta → entregar efeitos → observar).
struct ProcessadorObservaLog {
    conn: Connection,
    observacoes: mpsc::UnboundedSender<(bool, i64)>,
}

impl ProcessadorResultado for ProcessadorObservaLog {
    fn processar(&mut self, resultado: ResultadoColeta) {
        if !matches!(resultado.resultado, Err(_)) {
            return; // só nos interessa a transição falha_coleta deste teste
        }
        let ja_registrado: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM eventos
                 WHERE servico_id = ?1 AND tipo_evento = 'falha_coleta'",
                [resultado.servico_id],
                |linha| linha.get(0),
            )
            .expect("consultar eventos no ponto de decisão");
        let alertas: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM alertas", [], |linha| linha.get(0))
            .expect("consultar alertas no ponto de decisão");
        self.observacoes
            .send((ja_registrado > 0, alertas))
            .expect("canal de observações fechado");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn evento_e_registrado_antes_de_qualquer_decisao_de_alerta() {
    let (conn, conn_motor) = abrir_banco_para_teste("ordem");
    registrar_servico(&conn);

    let (observacoes_tx, mut observacoes_rx) = mpsc::unbounded_channel::<(bool, i64)>();
    let (remetente, receptor) = mpsc::channel::<ResultadoColeta>(4);
    remetente
        .send(resultado(Err(ErroColeta::TempoEsgotado)))
        .await
        .expect("produtor não conseguiu enviar ao canal único");
    drop(remetente);

    let mut motor = MotorEventos::com_processador(
        conn_motor,
        Box::new(ProcessadorObservaLog {
            conn,
            observacoes: observacoes_tx,
        }),
    );
    motor.executar(receptor).await;

    let (ja_registrado, alertas) = observacoes_rx
        .recv()
        .await
        .expect("a decisão de Alerta não foi observada");
    assert!(
        ja_registrado,
        "o Evento já deve estar em eventos quando a decisão de Alerta/notificação começa"
    );
    assert_eq!(
        alertas, 1,
        "o Alerta já foi persistido antes deste ponto de extensão (log → persistir → efeitos)"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn severidade_do_evento_vem_de_config_tipo_evento() {
    let (conn, conn_motor) = abrir_banco_para_teste("config");
    registrar_servico(&conn);
    semear_evento(&conn, "falha_coleta", "2026-01-01T00:00:00Z");

    // Muda a configuração no banco: a gravação do Evento deve refletir a leitura, não um valor
    // fixo em Rust (Requisito 6.6 / design seção 9.2).
    conn.execute(
        "UPDATE config_tipo_evento SET severidade_padrao = 'Critico'
         WHERE tipo_evento = 'recuperacao_coleta'",
        [],
    )
    .expect("falha ao alterar config_tipo_evento");

    processar(
        conn_motor,
        vec![resultado(Ok(EstadoColetado::Operacional { detalhe: None }))],
    )
    .await;

    let severidade: String = conn
        .query_row(
            "SELECT severidade FROM eventos WHERE tipo_evento = 'recuperacao_coleta'",
            [],
            |linha| linha.get(0),
        )
        .expect("Evento de recuperação não foi registrado");
    assert_eq!(
        severidade, "Critico",
        "a severidade deve ser lida de config_tipo_evento.severidade_padrao"
    );
}
