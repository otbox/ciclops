//! Integração do Modo_Bordo (tarefa 3.14): cobre a consulta SQL que decide a variante do
//! ícone. A detecção visual real do tray não é automatizável em CI (design seção 15);
//! o que é determinístico — e portanto testado aqui — é a decisão `Severidade → variante`
//! sobre o resultado da consulta no esquema real.

use ciclops_core::dbus::tray::{consultar_pior_gravidade, consultar_variante, VarianteIcone};
use ciclops_core::persistencia::abrir_conexao_memoria;
use rusqlite::{params, Connection};

fn semear_servico(conn: &Connection) {
    conn.execute(
        "INSERT INTO servicos_monitorados (id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, debounce_segundos, ativo, criado_em)
         VALUES (1, 'srv', 'http', '{}', 10, 5, 300, 1, '2026-01-01')",
        [],
    )
    .unwrap();
}

fn semear_evento(conn: &Connection, id: i64, tipo_evento: &str, severidade: &str) {
    conn.execute(
        "INSERT INTO eventos (id, servico_id, coletor_tipo, tipo_evento, severidade, dados_brutos_json, ocorrido_em, gerou_alerta)
         VALUES (?1, 1, 'http', ?2, ?3, '{}', '2026-01-01', 1)",
        params![id, tipo_evento, severidade],
    )
    .unwrap();
}

fn semear_alerta(
    conn: &Connection,
    id: i64,
    evento_id: i64,
    tipo_evento: &str,
    manifestado: bool,
    resolvido_em: Option<&str>,
) {
    conn.execute(
        "INSERT INTO alertas (id, evento_origem_id, servico_id, tipo_evento, contagem, manifestado, notificacao_dbus_id, aberto_em, fim_janela_debounce, resolvido_em)
         VALUES (?1, ?2, 1, ?3, 1, ?4, NULL, '2026-01-01', '2026-01-01', ?5)",
        params![id, evento_id, tipo_evento, manifestado as i64, resolvido_em],
    )
    .unwrap();
}

#[test]
fn teste_pior_severidade_inclui_alerta_suprimido() {
    let conn = abrir_conexao_memoria().unwrap();
    semear_servico(&conn);

    // Alerta Crítico suprimido pelo Modo_Operação (manifestado = false): ainda é um
    // problema real não resolvido e deve ser considerado (design seção 8.3).
    semear_evento(&conn, 10, "queda_servico", "Critico");
    semear_alerta(&conn, 100, 10, "queda_servico", false, None);

    // Alerta Relevante manifestado.
    semear_evento(&conn, 11, "falha_coleta", "Relevante");
    semear_alerta(&conn, 101, 11, "falha_coleta", true, None);

    assert_eq!(consultar_pior_gravidade(&conn).unwrap(), Some(3));
    assert_eq!(consultar_variante(&conn).unwrap(), VarianteIcone::Critico);
}

#[test]
fn teste_manifestado_nao_afeta_variante() {
    let conn = abrir_conexao_memoria().unwrap();
    semear_servico(&conn);

    // Mesma Severidade, única diferença sendo `manifestado`: a variante não pode mudar.
    semear_evento(&conn, 20, "queda_servico", "Relevante");
    semear_alerta(&conn, 200, 20, "queda_servico", false, None);

    semear_evento(&conn, 21, "falha_coleta", "Relevante");
    semear_alerta(&conn, 201, 21, "falha_coleta", true, None);

    assert_eq!(consultar_variante(&conn).unwrap(), VarianteIcone::Relevante);
}

#[test]
fn teste_alerta_resolvido_nao_conta() {
    let conn = abrir_conexao_memoria().unwrap();
    semear_servico(&conn);

    semear_evento(&conn, 30, "queda_servico", "Critico");
    semear_alerta(&conn, 300, 30, "queda_servico", true, Some("2026-01-02"));

    assert_eq!(consultar_pior_gravidade(&conn).unwrap(), None);
    assert_eq!(consultar_variante(&conn).unwrap(), VarianteIcone::Neutro);
}

#[test]
fn teste_pior_relevante_quando_nao_ha_critico() {
    let conn = abrir_conexao_memoria().unwrap();
    semear_servico(&conn);

    semear_evento(&conn, 40, "recuperacao_servico", "Informativo");
    semear_alerta(&conn, 400, 40, "recuperacao_servico", true, None);

    semear_evento(&conn, 41, "queda_servico", "Relevante");
    semear_alerta(&conn, 401, 41, "queda_servico", false, None);

    assert_eq!(consultar_pior_gravidade(&conn).unwrap(), Some(2));
    assert_eq!(consultar_variante(&conn).unwrap(), VarianteIcone::Relevante);
}

#[test]
fn teste_informativo_puro() {
    let conn = abrir_conexao_memoria().unwrap();
    semear_servico(&conn);

    semear_evento(&conn, 50, "recuperacao_servico", "Informativo");
    semear_alerta(&conn, 500, 50, "recuperacao_servico", true, None);

    assert_eq!(consultar_pior_gravidade(&conn).unwrap(), Some(1));
    assert_eq!(
        consultar_variante(&conn).unwrap(),
        VarianteIcone::Informativo
    );
}

#[test]
fn teste_sem_alertas_e_neutro() {
    let conn = abrir_conexao_memoria().unwrap();
    semear_servico(&conn);

    // Evento sem Alerta (Informativo nunca abre Alerta) não altera o ícone.
    semear_evento(&conn, 60, "recuperacao_servico", "Informativo");

    assert_eq!(consultar_pior_gravidade(&conn).unwrap(), None);
    assert_eq!(consultar_variante(&conn).unwrap(), VarianteIcone::Neutro);
}
