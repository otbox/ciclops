//! Handler do pedido `listar_historico` / resposta `historico` — a tela de
//! histórico do Console (Requisito 4.1, design seções 9.2 e 5.2).
//!
//! O Núcleo é o único dono do `Registro_Eventos` (tabela `eventos`, append-only),
//! então a listagem é feita aqui e enviada ao Console pelo socket IPC já aberto.
//! Este módulo **apenas lê**: nenhuma linha de `eventos` é alterada e nenhum Alerta
//! é criado — o único escritor do Registro_Eventos é o `Motor_Eventos`.
//!
//! A coluna `contagem` exibida vem da linha **atual** de `alertas` — nunca de um
//! valor capturado na criação do Evento (design seção 5.2, "Onde o Usuário de fato
//! vê a contagem atualizada", caminho 2). O `JOIN` principal é exatamente
//! `alertas.evento_origem_id = eventos.id`; um segundo `JOIN` cobre os Eventos
//! agrupados por debounce que não abriram o próprio Alerta (nó `AGRUPA`),
//! apontando a contagem para o Alerta agrupador do mesmo `(serviço, tipo)`.

use ciclops_ipc_proto::{EventoHistorico, Mensagem, Severidade};
use rusqlite::Connection;
use tracing::debug;

/// Converte o valor textual persistido (`eventos.severidade`) no enum do protocolo.
/// O `CHECK` do esquema (design seção 9.2) garante só estes três valores.
fn severidade_de_texto(texto: &str) -> Severidade {
    match texto {
        "Critico" => Severidade::Critico,
        "Relevante" => Severidade::Relevante,
        _ => Severidade::Informativo,
    }
}

/// Lê o Registro_Eventos, do mais recente para o mais antigo, já com a contagem
/// do Alerta agrupador resolvida pelo banco (não pelo cliente).
fn carregar_eventos(conn: &Connection) -> Vec<EventoHistorico> {
    let mut stmt = match conn.prepare(
        "SELECT e.id, s.nome, e.coletor_tipo, e.tipo_evento, e.severidade,
                e.ocorrido_em, e.gerou_alerta, COALESCE(a.contagem, a_grupo.contagem)
         FROM eventos e
         LEFT JOIN servicos_monitorados s ON s.id = e.servico_id
         -- Caminho 2 da seção 5.2: contagem do Alerta cujo evento_origem_id é este Evento.
         LEFT JOIN alertas a ON a.id = (
             SELECT a0.id FROM alertas a0
             WHERE a0.evento_origem_id = e.id
             ORDER BY a0.id ASC LIMIT 1
         )
         -- Eventos que só incrementaram a contagem (nó AGRUPA) não têm Alerta próprio:
         -- usam o Alerta agrupador do mesmo (servico_id, tipo_evento), de preferência
         -- o ainda aberto; evento_origem_id <= e.id evita casar com episódio futuro.
         LEFT JOIN alertas a_grupo ON a_grupo.id = (
             SELECT ag.id FROM alertas ag
             WHERE ag.servico_id = e.servico_id
               AND ag.tipo_evento = e.tipo_evento
               AND ag.evento_origem_id <= e.id
               AND ag.id <> COALESCE(a.id, -1)
             ORDER BY (ag.resolvido_em IS NULL) DESC, ag.id DESC
             LIMIT 1
         )
         ORDER BY e.ocorrido_em DESC, e.id DESC",
    ) {
        Ok(stmt) => stmt,
        Err(erro) => {
            debug!(%erro, "falha ao preparar consulta de histórico");
            return Vec::new();
        }
    };

    let linhas = stmt.query_map([], |linha| {
        let id: i64 = linha.get(0)?;
        let servico: Option<String> = linha.get(1)?;
        let coletor_tipo: Option<String> = linha.get(2)?;
        let tipo_evento: String = linha.get(3)?;
        let severidade_texto: String = linha.get(4)?;
        let ocorrido_em: String = linha.get(5)?;
        let gerou_alerta: i64 = linha.get(6)?;
        let contagem: Option<i64> = linha.get(7)?;

        Ok(EventoHistorico {
            id,
            servico,
            coletor_tipo,
            tipo_evento,
            severidade: severidade_de_texto(&severidade_texto),
            ocorrido_em,
            gerou_alerta: gerou_alerta != 0,
            contagem: contagem.map(|valor| valor as u32),
        })
    });

    match linhas {
        Ok(linhas) => linhas.flatten().collect(),
        Err(erro) => {
            debug!(%erro, "falha ao executar consulta de histórico");
            Vec::new()
        }
    }
}

/// Handler principal: devolve `historico` com o `id` do pedido ecoado e a lista de
/// Eventos com os campos do Requisito 4.1.
pub fn listar_historico(conn: &Connection, id: impl AsRef<str>) -> Mensagem {
    Mensagem::Historico {
        id: id.as_ref().to_string(),
        eventos: carregar_eventos(conn),
    }
}

/// Variante que aceita o pedido já na forma de `Mensagem`.
pub fn listar_historico_mensagem(conn: &Connection, mensagem: &Mensagem) -> Mensagem {
    match mensagem {
        Mensagem::ListarHistorico { id } => listar_historico(conn, id),
        outro => Mensagem::Erro {
            id: id_de_mensagem(outro).to_string(),
            mensagem: "mensagem não é listar_historico".to_string(),
        },
    }
}

fn id_de_mensagem(mensagem: &Mensagem) -> &str {
    match mensagem {
        Mensagem::ComandoTexto { id, .. }
        | Mensagem::Resposta { id, .. }
        | Mensagem::ComandoVozTranscrito { id, .. }
        | Mensagem::FalarResposta { id, .. }
        | Mensagem::ConsultarEstadoEstrutural { id, .. }
        | Mensagem::EstadoEstrutural { id, .. }
        | Mensagem::ConsultaContexto { id, .. }
        | Mensagem::ContextoEvento { id, .. }
        | Mensagem::TreinarPalavraChave { id, .. }
        | Mensagem::PalavraChaveTreinada { id, .. }
        | Mensagem::ListarPermissoes { id, .. }
        | Mensagem::PermissoesPorIntegracao { id, .. }
        | Mensagem::DesabilitarIntegracao { id, .. }
        | Mensagem::IntegracaoDesabilitada { id, .. }
        | Mensagem::ListarHistorico { id, .. }
        | Mensagem::Historico { id, .. }
        | Mensagem::Erro { id, .. } => id,
        _ => "",
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn abrir_banco() -> Connection {
        crate::persistencia::abrir_conexao_memoria().expect("abrir sqlite em memória")
    }

    fn inserir_evento(
        conn: &Connection,
        id: i64,
        tipo_evento: &str,
        severidade: &str,
        gerou_alerta: bool,
    ) {
        conn.execute(
            "INSERT INTO eventos (id, servico_id, coletor_tipo, tipo_evento, severidade,
                                  dados_brutos_json, ocorrido_em, gerou_alerta)
             VALUES (?1, NULL, 'processo', ?2, ?3, '{}', '2025-01-10T14:03:00-03:00', ?4)",
            rusqlite::params![id, tipo_evento, severidade, i64::from(gerou_alerta)],
        )
        .expect("inserir evento de teste");
    }

    fn inserir_alerta(conn: &Connection, id: i64, evento_origem_id: i64, contagem: i64) {
        conn.execute(
            "INSERT INTO alertas (id, evento_origem_id, servico_id, tipo_evento, contagem,
                                  manifestado, aberto_em, fim_janela_debounce, resolvido_em)
             VALUES (?1, ?2, NULL, 'queda_servico', ?3, 1,
                     '2025-01-10T14:03:00-03:00', '2025-01-10T14:08:00-03:00', NULL)",
            rusqlite::params![id, evento_origem_id, contagem],
        )
        .expect("inserir alerta de teste");
    }

    #[test]
    fn o_pedido_e_respondido_com_o_id_ecoado() {
        let conn = abrir_banco();
        let resposta = listar_historico(&conn, "req-1");
        match resposta {
            Mensagem::Historico { id, eventos } => {
                assert_eq!(id, "req-1");
                assert!(eventos.is_empty());
            }
            outra => panic!("resposta inesperada: {outra:?}"),
        }
    }

    #[test]
    fn a_contagem_exibida_e_a_atual_do_alerta_agrupador() {
        let conn = abrir_banco();
        inserir_evento(&conn, 10, "queda_servico", "Critico", true);
        inserir_alerta(&conn, 20, 10, 1);

        // O Alerta é mutável; o Evento não. A contagem exibida é a do Alerta no
        // momento da consulta (design seção 5.2, caminho 2).
        conn.execute("UPDATE alertas SET contagem = 7 WHERE id = 20", [])
            .expect("atualizar contagem do alerta");

        match listar_historico(&conn, "req-2") {
            Mensagem::Historico { eventos, .. } => {
                assert_eq!(eventos.len(), 1);
                assert_eq!(eventos[0].contagem, Some(7));
                assert!(eventos[0].gerou_alerta);
            }
            outra => panic!("resposta inesperada: {outra:?}"),
        }
    }

    #[test]
    fn evento_sem_alerta_vem_sem_contagem() {
        let conn = abrir_banco();
        inserir_evento(&conn, 11, "informativo", "Informativo", false);

        match listar_historico(&conn, "req-3") {
            Mensagem::Historico { eventos, .. } => {
                assert_eq!(eventos.len(), 1);
                assert_eq!(eventos[0].contagem, None);
                assert!(!eventos[0].gerou_alerta);
                assert_eq!(eventos[0].servico, None);
            }
            outra => panic!("resposta inesperada: {outra:?}"),
        }
    }

    #[test]
    fn a_mensagem_precisa_ser_o_pedido_de_listagem() {
        let conn = abrir_banco();
        let resposta = listar_historico_mensagem(
            &conn,
            &Mensagem::ConsultarEstadoEstrutural {
                id: "req-4".to_string(),
                filtro: ciclops_ipc_proto::FiltroEstadoEstrutural::Todos { todos: true },
            },
        );
        match resposta {
            Mensagem::Erro { id, mensagem } => {
                assert_eq!(id, "req-4");
                assert!(mensagem.contains("listar_historico"));
            }
            outra => panic!("resposta inesperada: {outra:?}"),
        }
    }
}
