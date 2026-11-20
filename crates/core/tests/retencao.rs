//! Testes de especificação da compactação do Registro_Eventos (design seção 26.2,
//! Requisito 18). O corte é sempre injetado explicitamente: nenhum teste lê relógio
//! real, dorme, usa rede ou LLM.
//!
//! O comportamento especificado é:
//!   1. apagar Alertas **resolvidos** cujo `evento_origem_id` aponta para um Evento
//!      antigo que será removido (antes dos Eventos, por causa da FK);
//!   2. apagar Eventos com `ocorrido_em < agora - dias`, exceto os que têm nota ou
//!      que são origem de Alerta com `resolvido_em IS NULL`;
//!   3. nunca apagar notas;
//!   4. reportar as duas contagens num único valor de retorno.

use chrono::{DateTime, Duration, TimeZone, Utc};
use ciclops_core::persistencia::retencao::{compactar, ContagemCompactacao};
use rusqlite::Connection;

const SERVICO_ID: i64 = 100;

/// Instante fixo, identificado explicitamente em todos os testes. Não é `Utc::now()`.
fn agora_fixo() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 6, 15, 12, 0, 0)
        .single()
        .expect("data fixa válida")
}

fn atras(agora: DateTime<Utc>, dias: i64) -> DateTime<Utc> {
    agora - Duration::days(dias)
}

fn abrir_banco() -> Connection {
    ciclops_core::persistencia::abrir_conexao_memoria().expect("abrir banco SQLite em memória")
}

/// Todo Evento/Nota/Alerta semeado aponta para um Serviço_Monitorado real, para que
/// as chaves estrangeiras do esquema sejam respeitadas (PRAGMA foreign_keys = ON).
fn semear_servico(conn: &Connection) {
    conn.execute(
        "INSERT INTO servicos_monitorados
            (id, nome, tipo_verificacao, alvo_json, intervalo_segundos,
             timeout_segundos, debounce_segundos, ativo, criado_em)
         VALUES (?1, 'srv-retencao', 'processo', '{}', 60, 10, 0, 1, ?2)",
        rusqlite::params![SERVICO_ID, agora_fixo().to_rfc3339()],
    )
    .expect("semear Serviço_Monitorado");
}

fn semear_evento(conn: &Connection, id: i64, ocorrido_em: DateTime<Utc>) {
    conn.execute(
        "INSERT INTO eventos
            (id, servico_id, coletor_tipo, tipo_evento, severidade,
             dados_brutos_json, ocorrido_em, gerou_alerta)
         VALUES (?1, ?2, 'processo', 'queda_servico', 'Critico', '{}', ?3, 0)",
        rusqlite::params![id, SERVICO_ID, ocorrido_em.to_rfc3339()],
    )
    .expect("semear Evento");
}

fn semear_alerta(
    conn: &Connection,
    id: i64,
    evento_origem_id: i64,
    tipo_evento: &str,
    resolvido_em: Option<DateTime<Utc>>,
) {
    conn.execute(
        "INSERT INTO alertas
            (id, evento_origem_id, servico_id, tipo_evento, contagem,
             manifestado, notificacao_dbus_id, aberto_em, fim_janela_debounce, resolvido_em)
         VALUES (?1, ?2, ?3, ?4, 1, 1, NULL, ?5, ?5, ?6)",
        rusqlite::params![
            id,
            evento_origem_id,
            SERVICO_ID,
            tipo_evento,
            agora_fixo().to_rfc3339(),
            resolvido_em.map(|instante| instante.to_rfc3339()),
        ],
    )
    .expect("semear Alerta");
}

fn semear_nota(conn: &Connection, id: i64, evento_id: Option<i64>, texto: &str) {
    conn.execute(
        "INSERT INTO notas
            (id, texto, evento_id, servico_id, caminho_arquivo, criado_em, atualizado_em)
         VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?5)",
        rusqlite::params![
            id,
            texto,
            evento_id,
            SERVICO_ID,
            agora_fixo().to_rfc3339(),
        ],
    )
    .expect("semear Nota");
}

/// `tabela`/`id` vêm de literais do próprio teste, nunca de entrada externa.
fn existe(conn: &Connection, tabela: &str, id: i64) -> bool {
    conn.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM {tabela} WHERE id = ?1)"),
        [id],
        |linha| linha.get(0),
    )
    .unwrap_or_else(|erro| panic!("consultar {tabela}: {erro}"))
}

fn contar(conn: &Connection, tabela: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {tabela}"), [], |linha| {
        linha.get(0)
    })
    .unwrap_or_else(|erro| panic!("contar {tabela}: {erro}"))
}

fn assert_contagem(
    contagem: &ContagemCompactacao,
    eventos_removidos: u64,
    alertas_removidos: u64,
) {
    assert_eq!(
        contagem.eventos_removidos, eventos_removidos,
        "eventos_removidos incorreto"
    );
    assert_eq!(
        contagem.alertas_removidos, alertas_removidos,
        "alertas_removidos incorreto"
    );
}

// ---------------------------------------------------------------------------
// 1. Evento antigo comum é removido
// ---------------------------------------------------------------------------

#[test]
fn evento_antigo_comum_e_removido() {
    let conn = abrir_banco();
    semear_servico(&conn);
    let antigo = atras(agora_fixo(), 100);
    semear_evento(&conn, 1, antigo);

    let contagem = compactar(&conn, agora_fixo(), 90).expect("compactar não deve falhar");

    assert_contagem(&contagem, 1, 0);
    assert!(!existe(&conn, "eventos", 1), "Evento antigo comum devia sumir");
}

// ---------------------------------------------------------------------------
// 2. Evento antigo com nota é preservado (Requisito 18.3)
// ---------------------------------------------------------------------------

#[test]
fn evento_antigo_com_nota_e_preservado() {
    let conn = abrir_banco();
    semear_servico(&conn);
    semear_evento(&conn, 2, atras(agora_fixo(), 120));
    semear_nota(&conn, 20, Some(2), "Nota do usuário: não apagar");

    let contagem = compactar(&conn, agora_fixo(), 90).expect("compactar não deve falhar");

    assert_contagem(&contagem, 0, 0);
    assert!(existe(&conn, "eventos", 2), "Evento com nota devia sobreviver");
    assert!(existe(&conn, "notas", 20), "Nota devia sobreviver");
}

// ---------------------------------------------------------------------------
// 3. Evento antigo que é origem de Alerta aberto é preservado (Requisito 18.2)
// ---------------------------------------------------------------------------

#[test]
fn evento_antigo_origem_de_alerta_aberto_e_preservado() {
    let conn = abrir_banco();
    semear_servico(&conn);
    semear_evento(&conn, 3, atras(agora_fixo(), 150));
    semear_alerta(&conn, 30, 3, "queda_servico", None);

    let contagem = compactar(&conn, agora_fixo(), 90).expect("compactar não deve falhar");

    assert_contagem(&contagem, 0, 0);
    assert!(
        existe(&conn, "eventos", 3),
        "Episódio ainda aberto: Evento devia sobreviver"
    );
    assert!(
        existe(&conn, "alertas", 30),
        "Alerta não resolvido nunca deve ser apagado"
    );
}

// ---------------------------------------------------------------------------
// 4. Alerta resolvido antigo sai junto com seu Evento origem
// ---------------------------------------------------------------------------

#[test]
fn alerta_resolvido_antigo_e_removido_junto_com_evento_origem() {
    let conn = abrir_banco();
    semear_servico(&conn);
    // Evento com 100 dias. O Alerta foi resolvido há apenas 5 dias: a remoção
    // deve ser decidida pelo Evento origem, não por `resolvido_em`.
    semear_evento(&conn, 4, atras(agora_fixo(), 100));
    semear_alerta(&conn, 40, 4, "queda_servico", Some(atras(agora_fixo(), 5)));

    let contagem = compactar(&conn, agora_fixo(), 90).expect("compactar não deve falhar");

    assert_contagem(&contagem, 1, 1);
    assert!(!existe(&conn, "eventos", 4), "Evento origem devia sumir");
    assert!(
        !existe(&conn, "alertas", 40),
        "Alerta resolvido órfão devia sumir"
    );
}

// ---------------------------------------------------------------------------
// 5. Evento recente é preservado independentemente de qualquer outra coisa
// ---------------------------------------------------------------------------

#[test]
fn evento_recente_e_preservado() {
    let conn = abrir_banco();
    semear_servico(&conn);

    // Recente simples.
    semear_evento(&conn, 5, atras(agora_fixo(), 1));
    // Recente com nota.
    semear_evento(&conn, 6, atras(agora_fixo(), 2));
    semear_nota(&conn, 60, Some(6), "Nota em Evento recente");
    // Recente que é origem de Alerta aberto (tipo_evento distinto para a
    // ux_alerta_aberto não rejeitar o segundo Alerta aberto).
    semear_evento(&conn, 7, atras(agora_fixo(), 3));
    semear_alerta(&conn, 70, 7, "servico_indisponivel", None);

    let contagem = compactar(&conn, agora_fixo(), 90).expect("compactar não deve falhar");

    assert_contagem(&contagem, 0, 0);
    for id in [5, 6, 7] {
        assert!(existe(&conn, "eventos", id), "Evento recente {id} devia ficar");
    }
    assert!(existe(&conn, "notas", 60), "Nota de Evento recente devia ficar");
    assert!(existe(&conn, "alertas", 70), "Alerta aberto devia ficar");
}

// ---------------------------------------------------------------------------
// 6. Notas nunca são deletadas
// ---------------------------------------------------------------------------

#[test]
fn notas_nunca_sao_removidas() {
    let conn = abrir_banco();
    semear_servico(&conn);

    // Nota ligada a Evento antigo preservado.
    semear_evento(&conn, 8, atras(agora_fixo(), 200));
    semear_nota(&conn, 80, Some(8), "Histórico antigo com nota");
    // Nota ligada a Evento recente.
    semear_evento(&conn, 9, atras(agora_fixo(), 4));
    semear_nota(&conn, 90, Some(9), "Histórico recente com nota");
    // Nota avulsa, sem Evento associado.
    semear_nota(&conn, 91, None, "Nota avulsa do usuário");

    let contagem = compactar(&conn, agora_fixo(), 90).expect("compactar não deve falhar");

    assert_contagem(&contagem, 0, 0);
    assert_eq!(contar(&conn, "notas"), 3, "Nenhuma nota pode ser apagada");
    for id in [80, 90, 91] {
        assert!(existe(&conn, "notas", id), "Nota {id} devia permanecer");
    }
}

// ---------------------------------------------------------------------------
// 7. A janela de retenção é parâmetro (o corte segue `dias`)
// ---------------------------------------------------------------------------

#[test]
fn janela_de_retencao_e_parametro() {
    // Mesmo cenário em dois bancos frescos: só muda `dias`.
    fn semear_cenario(conn: &Connection) {
        semear_servico(conn);
        semear_evento(conn, 1, atras(agora_fixo(), 100)); // 100 dias
        semear_evento(conn, 2, atras(agora_fixo(), 40)); // 40 dias (entre 30 e 90)
    }

    let conn_90 = abrir_banco();
    semear_cenario(&conn_90);
    let com_90 = compactar(&conn_90, agora_fixo(), 90).expect("compactar com 90 dias");
    assert_contagem(&com_90, 1, 0);
    assert!(!existe(&conn_90, "eventos", 1), "100 dias > 90: devia sair");
    assert!(existe(&conn_90, "eventos", 2), "40 dias < 90: devia ficar");

    let conn_30 = abrir_banco();
    semear_cenario(&conn_30);
    let com_30 = compactar(&conn_30, agora_fixo(), 30).expect("compactar com 30 dias");
    assert_contagem(&com_30, 2, 0);
    assert!(!existe(&conn_30, "eventos", 1), "100 dias > 30: devia sair");
    assert!(!existe(&conn_30, "eventos", 2), "40 dias > 30: também devia sair");
}

// ---------------------------------------------------------------------------
// 8. ContagemCompactacao relata os números corretos (cenário canônico 26.2)
// ---------------------------------------------------------------------------

#[test]
fn contagem_compactacao_relata_numeros_corretos() {
    let conn = abrir_banco();
    semear_servico(&conn);
    let antigo = atras(agora_fixo(), 100);

    // A: antigo, sem nada preso -> REMOVIDO.
    semear_evento(&conn, 11, antigo);
    // B: antigo, com nota -> preservado.
    semear_evento(&conn, 12, antigo);
    semear_nota(&conn, 120, Some(12), "Nota protege o Evento B");
    // C: antigo, origem de Alerta aberto -> preservado com o Alerta.
    semear_evento(&conn, 13, antigo);
    semear_alerta(&conn, 130, 13, "queda_servico", None);
    // D: antigo, origem de Alerta resolvido -> ambos REMOVIDOS.
    semear_evento(&conn, 14, antigo);
    semear_alerta(&conn, 140, 14, "servico_indisponivel", Some(atras(agora_fixo(), 3)));
    // E: antigo, com nota e com Alerta resolvido -> Evento preservado e,
    // portanto, o Alerta resolvido também deve ser preservado (design 26.2:
    // apagar só Alertas cujo Evento realmente será removido).
    semear_evento(&conn, 15, antigo);
    semear_nota(&conn, 150, Some(15), "Nota protege o Evento E");
    semear_alerta(&conn, 151, 15, "latencia_alta", Some(atras(agora_fixo(), 95)));
    // F: recente -> preservado.
    semear_evento(&conn, 16, atras(agora_fixo(), 1));

    let contagem = compactar(&conn, agora_fixo(), 90).expect("compactar não deve falhar");

    assert_contagem(&contagem, 2, 1);

    for (id, deve_sobreviver) in [
        (11, false),
        (12, true),
        (13, true),
        (14, false),
        (15, true),
        (16, true),
    ] {
        assert_eq!(
            existe(&conn, "eventos", id),
            deve_sobreviver,
            "sobrevivência inesperada do Evento {id}"
        );
    }
    assert!(!existe(&conn, "alertas", 140), "Alerta resolvido de D devia sair");
    assert!(existe(&conn, "alertas", 130), "Alerta aberto de C devia ficar");
    assert!(
        existe(&conn, "alertas", 151),
        "Alerta resolvido de E devia ficar: o Evento origem não foi removido"
    );
    assert_eq!(contar(&conn, "notas"), 2, "notas nunca são apagadas");
}

// ---------------------------------------------------------------------------
// 9. Banco vazio e idempotência
// ---------------------------------------------------------------------------

#[test]
fn compactacao_em_banco_vazio_e_idempotente() {
    // Banco recém-migrado, sem nenhuma linha semeada.
    let vazio = abrir_banco();
    let contagem_vazia =
        compactar(&vazio, agora_fixo(), 90).expect("compactar banco vazio não deve falhar");
    assert_contagem(&contagem_vazia, 0, 0);
    assert_eq!(contar(&vazio, "eventos"), 0);
    assert_eq!(contar(&vazio, "alertas"), 0);

    // Segunda execução sobre cenário já compactado não remove nada.
    let conn = abrir_banco();
    semear_servico(&conn);
    semear_evento(&conn, 1, atras(agora_fixo(), 200));

    let primeira = compactar(&conn, agora_fixo(), 90).expect("primeira compactação");
    assert_contagem(&primeira, 1, 0);

    let segunda = compactar(&conn, agora_fixo(), 90).expect("segunda compactação");
    assert_contagem(&segunda, 0, 0);
    assert!(!existe(&conn, "eventos", 1));
}

// ---------------------------------------------------------------------------
// 10. Pureza/determinismo: mesma entrada, mesma saída, mesmo estado final
// ---------------------------------------------------------------------------

#[test]
fn compactacao_e_deterministica_pura() {
    fn semear_cenario(conn: &Connection) {
        semear_servico(conn);
        semear_evento(conn, 1, atras(agora_fixo(), 100));
        semear_evento(conn, 2, atras(agora_fixo(), 200));
        semear_nota(conn, 20, Some(2), "Nota protege o Evento 2");
        semear_evento(conn, 3, atras(agora_fixo(), 150));
        semear_alerta(conn, 30, 3, "queda_servico", None);
        semear_evento(conn, 4, atras(agora_fixo(), 180));
        semear_alerta(conn, 40, 4, "servico_indisponivel", Some(atras(agora_fixo(), 10)));
        semear_evento(conn, 5, atras(agora_fixo(), 1));
    }

    let conn_a = abrir_banco();
    semear_cenario(&conn_a);
    let resultado_a = compactar(&conn_a, agora_fixo(), 90).expect("execução A");

    let conn_b = abrir_banco();
    semear_cenario(&conn_b);
    let resultado_b = compactar(&conn_b, agora_fixo(), 90).expect("execução B");

    assert_eq!(
        resultado_a.eventos_removidos, resultado_b.eventos_removidos,
        "contagem de Eventos não determinística"
    );
    assert_eq!(
        resultado_a.alertas_removidos, resultado_b.alertas_removidos,
        "contagem de Alertas não determinística"
    );
    assert_contagem(&resultado_a, 2, 1);

    for id in 1..=5 {
        assert_eq!(
            existe(&conn_a, "eventos", id),
            existe(&conn_b, "eventos", id),
            "estado final divergente para o Evento {id}"
        );
    }
    for id in [30, 40] {
        assert_eq!(
            existe(&conn_a, "alertas", id),
            existe(&conn_b, "alertas", id),
            "estado final divergente para o Alerta {id}"
        );
    }
    assert_eq!(contar(&conn_a, "notas"), contar(&conn_b, "notas"));
}
