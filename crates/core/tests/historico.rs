//! Teste de integração da tela de histórico do Console (Requisito 4.1,
//! design seções 9.2 e 5.2): popula o Registro_Eventos e confere que todos os
//! campos exibidos — inclusive a contagem atual do Alerta agrupador — chegam
//! na resposta `historico`. Sem rede: banco SQLite em memória e chamada direta
//! ao handler (o mesmo registrado no `ProcessadorDominio`).

#[allow(dead_code)]
mod apoio;

use apoio::servicos_teste::inserir_servico_teste;
use ciclops_core::ipc::consultas::Consultas;
use ciclops_core::ipc::historico::listar_historico;
use ciclops_core::ipc::servidor::{ProcessadorDominio, ProcessadorMensagens};
use ciclops_core::modelo::AlvoColeta;
use ciclops_ipc_proto::{EventoHistorico, Mensagem, Severidade};
use rusqlite::{params, Connection};

fn abrir_banco() -> Connection {
    ciclops_core::persistencia::abrir_conexao_memoria().expect("abrir sqlite em memória")
}

fn inserir_nginx(conn: &Connection) {
    inserir_servico_teste(
        conn,
        1,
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

#[allow(clippy::too_many_arguments)]
fn inserir_evento(
    conn: &Connection,
    id: i64,
    servico_id: Option<i64>,
    coletor_tipo: Option<&str>,
    tipo_evento: &str,
    severidade: &str,
    ocorrido_em: &str,
    gerou_alerta: bool,
) {
    conn.execute(
        "INSERT INTO eventos (id, servico_id, coletor_tipo, tipo_evento, severidade,
                              dados_brutos_json, ocorrido_em, gerou_alerta)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            servico_id,
            coletor_tipo,
            tipo_evento,
            severidade,
            "{}",
            ocorrido_em,
            if gerou_alerta { 1 } else { 0 },
        ],
    )
    .expect("inserir evento de teste");
}

#[allow(clippy::too_many_arguments)]
fn inserir_alerta(
    conn: &Connection,
    id: i64,
    evento_origem_id: i64,
    servico_id: Option<i64>,
    tipo_evento: &str,
    contagem: i64,
    resolvido_em: Option<&str>,
) {
    conn.execute(
        "INSERT INTO alertas (id, evento_origem_id, servico_id, tipo_evento, contagem,
                              manifestado, aberto_em, fim_janela_debounce, resolvido_em)
         VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?7, ?8)",
        params![
            id,
            evento_origem_id,
            servico_id,
            tipo_evento,
            contagem,
            "2025-01-10T14:03:00-03:00",
            "2025-01-10T14:08:00-03:00",
            resolvido_em,
        ],
    )
    .expect("inserir alerta de teste");
}

fn eventos_da(mensagem: Mensagem) -> (String, Vec<EventoHistorico>) {
    match mensagem {
        Mensagem::Historico { id, eventos } => (id, eventos),
        outra => panic!("resposta inesperada: {outra:?}"),
    }
}

#[test]
fn historico_devolve_todos_os_campos_do_requisito_4_1() {
    let conn = abrir_banco();
    inserir_nginx(&conn);
    inserir_evento(
        &conn,
        10,
        Some(1),
        Some("processo"),
        "queda_servico",
        "Critico",
        "2025-01-10T14:03:00-03:00",
        true,
    );
    inserir_alerta(&conn, 20, 10, Some(1), "queda_servico", 3, None);

    let (id, eventos) = eventos_da(listar_historico(&conn, "req-1"));
    assert_eq!(id, "req-1");
    assert_eq!(eventos.len(), 1);

    let evento = &eventos[0];
    assert_eq!(evento.id, 10);
    assert_eq!(evento.servico.as_deref(), Some("nginx"));
    assert_eq!(evento.coletor_tipo.as_deref(), Some("processo"));
    assert_eq!(evento.tipo_evento, "queda_servico");
    assert_eq!(evento.severidade, Severidade::Critico);
    assert_eq!(evento.ocorrido_em, "2025-01-10T14:03:00-03:00");
    assert!(evento.gerou_alerta);
    assert_eq!(evento.contagem, Some(3));
}

#[test]
fn contagem_e_a_atual_do_alerta_agrupador_nao_a_da_criacao() {
    let conn = abrir_banco();
    inserir_nginx(&conn);
    inserir_evento(
        &conn,
        11,
        Some(1),
        Some("systemd"),
        "falha_coleta",
        "Relevante",
        "2025-01-10T15:00:00-03:00",
        true,
    );
    inserir_alerta(&conn, 21, 11, Some(1), "falha_coleta", 1, None);

    // Simula o nó AGRUPA da seção 5.2: o Alerta é mutável, o Evento não.
    conn.execute("UPDATE alertas SET contagem = 7 WHERE id = 21", [])
        .expect("atualizar contagem do alerta");

    let (_, eventos) = eventos_da(listar_historico(&conn, "req-2"));
    assert_eq!(eventos[0].contagem, Some(7));

    // O histórico permanece append-only: nada foi escrito em `eventos`.
    let gerou: i64 = conn
        .query_row("SELECT gerou_alerta FROM eventos WHERE id = 11", [], |linha| {
            linha.get(0)
        })
        .expect("ler evento");
    assert_eq!(gerou, 1);
}

#[test]
fn eventos_agrupados_e_sem_alerta_sao_listados_com_a_contagem_correspondente() {
    let conn = abrir_banco();
    inserir_nginx(&conn);

    // Evento que abriu o Alerta.
    inserir_evento(
        &conn,
        30,
        Some(1),
        Some("processo"),
        "queda_servico",
        "Relevante",
        "2025-01-10T14:03:00-03:00",
        true,
    );
    inserir_alerta(&conn, 40, 30, Some(1), "queda_servico", 4, None);

    // Evento que só incrementou a contagem (nó AGRUPA): não tem Alerta próprio,
    // mas a contagem exibida aponta para o mesmo Alerta agrupador (design 5.2).
    inserir_evento(
        &conn,
        31,
        Some(1),
        Some("processo"),
        "queda_servico",
        "Relevante",
        "2025-01-10T14:04:00-03:00",
        false,
    );

    // Evento informativo sem serviço nem Alerta.
    inserir_evento(
        &conn,
        32,
        None,
        None,
        "informativo",
        "Informativo",
        "2025-01-10T14:05:00-03:00",
        false,
    );

    let (_, eventos) = eventos_da(listar_historico(&conn, "req-3"));
    assert_eq!(eventos.len(), 3);

    // Ordenação: mais recente primeiro.
    assert_eq!(
        eventos.iter().map(|evento| evento.id).collect::<Vec<_>>(),
        vec![32, 31, 30]
    );
    assert_eq!(eventos[0].servico, None);
    assert_eq!(eventos[0].coletor_tipo, None);
    assert!(!eventos[0].gerou_alerta);
    assert_eq!(eventos[0].contagem, None);

    assert!(!eventos[1].gerou_alerta);
    assert_eq!(eventos[1].contagem, Some(4));
    assert_eq!(eventos[2].contagem, Some(4));
}

/// O grouped Alert acumula ocorrências enquanto a janela de debounce está aberta:
/// o Evento que só incrementou mostra a contagem **atual** do Alerta agrupador, e
/// não o valor que o Alerta tinha quando o Evento foi registrado (design 5.2).
#[test]
fn evento_agrupado_mostra_a_contagem_atual_do_alerta_agrupador() {
    let conn = abrir_banco();
    inserir_nginx(&conn);

    inserir_evento(
        &conn,
        40,
        Some(1),
        Some("processo"),
        "queda_servico",
        "Critico",
        "2025-01-10T16:00:00-03:00",
        true,
    );
    inserir_alerta(&conn, 60, 40, Some(1), "queda_servico", 1, None);

    // Segunda ocorrência: só incrementa a contagem do mesmo Alerta (nó AGRUPA).
    inserir_evento(
        &conn,
        41,
        Some(1),
        Some("processo"),
        "queda_servico",
        "Critico",
        "2025-01-10T16:01:00-03:00",
        false,
    );
    conn.execute("UPDATE alertas SET contagem = 5 WHERE id = 60", [])
        .expect("incrementar contagem do alerta");

    let (_, eventos) = eventos_da(listar_historico(&conn, "req-4"));
    assert_eq!(eventos.len(), 2);

    // O Evento que abriu o Alerta e o Evento agrupado mostram a mesma contagem
    // atual do Alerta agrupador.
    assert_eq!(eventos[0].id, 41);
    assert!(!eventos[0].gerou_alerta);
    assert_eq!(eventos[0].contagem, Some(5));
    assert_eq!(eventos[1].id, 40);
    assert!(eventos[1].gerou_alerta);
    assert_eq!(eventos[1].contagem, Some(5));
}

#[tokio::test]
async fn processador_dominio_encaminha_listar_historico() {
    let conn = abrir_banco();
    inserir_nginx(&conn);
    inserir_evento(
        &conn,
        50,
        Some(1),
        Some("http"),
        "queda_servico",
        "Critico",
        "2025-01-10T16:00:00-03:00",
        true,
    );
    inserir_alerta(&conn, 51, 50, Some(1), "queda_servico", 2, None);

    let processador = ProcessadorDominio::new(Consultas::com_conexao(conn));
    let respostas = processador
        .processar(Mensagem::ListarHistorico {
            id: "req-5".to_string(),
        })
        .await;

    assert_eq!(respostas.len(), 1);
    let (id, eventos) = eventos_da(respostas.into_iter().next().expect("uma resposta"));
    assert_eq!(id, "req-5");
    assert_eq!(eventos.len(), 1);
    assert_eq!(eventos[0].contagem, Some(2));
    assert_eq!(eventos[0].coletor_tipo.as_deref(), Some("http"));
}
