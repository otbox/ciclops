//! Backend da tela de histórico do Console (Requisito 4.1, design seções 8.1,
//! 9.2 e 5.2).
//!
//! O Console não abre o SQLite do Núcleo: ele pede o `Registro_Eventos` pelo socket
//! NDJSON já usado pelas demais consultas (`consulta_contexto`,
//! `consultar_estado_estrutural`, `listar_permissoes`). O Núcleo faz o `JOIN` com
//! `alertas` e devolve a contagem **atual** do Alerta agrupador; aqui só traduzimos
//! a resposta para a tela. O histórico é estritamente somente-leitura — nenhum
//! comando de escrita é enviado ao Registro_Eventos.

use ciclops_ipc_proto::Mensagem;

/// Comando — tela de histórico: pede o `Registro_Eventos` ao Núcleo e devolve a
/// resposta `historico`, com os campos do Requisito 4.1 (Serviço/origem, Coletor,
/// tipo de Evento, Severidade, hora, se gerou Alerta e a contagem do Alerta
/// agrupador) prontos para a renderização da tabela.
#[tauri::command]
pub async fn carregar_historico() -> Result<Mensagem, String> {
    crate::roundtrip(&Mensagem::ListarHistorico { id: String::new() }).await
}

#[cfg(test)]
mod testes {
    use super::*;
    use ciclops_ipc_proto::{EventoHistorico, Severidade};

    const TELA: &str = include_str!("../../dist/historico.html");
    const CONSOLE: &str = include_str!("../../dist/index.html");

    /// A tela de histórico exibe todos os campos do Requisito 4.1 e pede o
    /// Registro_Eventos ao Núcleo pelo comando do Console.
    #[test]
    fn a_tela_exibe_os_campos_do_requisito_4_1() {
        for cabecalho in [
            "Serviço/origem",
            "Coletor",
            "Tipo de Evento",
            "Severidade",
            "Hora",
            "Gerou Alerta",
            "Contagem (Alerta)",
        ] {
            assert!(
                TELA.contains(cabecalho),
                "a tela de histórico deve exibir a coluna {cabecalho}"
            );
        }
        assert!(TELA.contains("carregar_historico"));
    }

    /// A tela de histórico entra pela navegação do Console, ao lado das demais
    /// telas já existentes.
    #[test]
    fn a_navegacao_do_console_aponta_para_a_tela_de_historico() {
        assert!(CONSOLE.contains("historico.html"));
    }

    /// O pedido de histórico viaja como uma linha NDJSON do catálogo do protocolo
    /// (design seção 8.1) — o mesmo formato das demais consultas do Console.
    #[test]
    fn o_pedido_de_historico_e_uma_linha_ndjson_do_catalogo() {
        let linha = serde_json::to_string(&Mensagem::ListarHistorico {
            id: "req-hist-1".to_string(),
        })
        .expect("serializar pedido de histórico");
        assert_eq!(linha, "{\"tipo\":\"listar_historico\",\"id\":\"req-hist-1\"}");
    }

    /// A resposta do Núcleo traz todos os campos do Requisito 4.1 — inclusive a
    /// contagem do Alerta agrupador, que é a contagem **atual** do Alerta.
    #[test]
    fn a_resposta_traz_todos_os_campos_do_requisito_4_1() {
        let linha = r#"{"tipo":"historico","id":"req-hist-1","eventos":[{"id":7,"servico":"nginx","coletor_tipo":"processo","tipo_evento":"queda_servico","severidade":"Critico","ocorrido_em":"2025-01-10T14:03:00-03:00","gerou_alerta":true,"contagem":3}]}"#;
        let resposta: Mensagem = serde_json::from_str(linha).expect("resposta válida");

        match resposta {
            Mensagem::Historico { id, eventos } => {
                assert_eq!(id, "req-hist-1");
                assert_eq!(eventos.len(), 1);
                let evento = &eventos[0];
                assert_eq!(evento.id, 7);
                assert_eq!(evento.servico.as_deref(), Some("nginx"));
                assert_eq!(evento.coletor_tipo.as_deref(), Some("processo"));
                assert_eq!(evento.tipo_evento, "queda_servico");
                assert_eq!(evento.severidade, Severidade::Critico);
                assert_eq!(evento.ocorrido_em, "2025-01-10T14:03:00-03:00");
                assert!(evento.gerou_alerta);
                assert_eq!(evento.contagem, Some(3));
            }
            outra => panic!("resposta inesperada: {outra:?}"),
        }
    }

    /// Evento sem Alerta: os campos opcionais (serviço, coletor, contagem) simplesmente
    /// não aparecem no JSON, e a tela mostra um traço no lugar.
    #[test]
    fn evento_sem_alerta_vem_sem_contagem() {
        let linha = r#"{"tipo":"historico","id":"req-hist-2","eventos":[{"id":8,"tipo_evento":"informativo","severidade":"Informativo","ocorrido_em":"2025-01-10T14:04:00-03:00","gerou_alerta":false}]}"#;
        let resposta: Mensagem = serde_json::from_str(linha).expect("resposta válida");

        match resposta {
            Mensagem::Historico { eventos, .. } => {
                assert_eq!(eventos.len(), 1);
                let evento: &EventoHistorico = &eventos[0];
                assert_eq!(evento.servico, None);
                assert_eq!(evento.coletor_tipo, None);
                assert!(!evento.gerou_alerta);
                assert_eq!(evento.contagem, None);
            }
            outra => panic!("resposta inesperada: {outra:?}"),
        }
    }
}
