//! Handler da Tela_Permissoes: `listar_permissoes` (resposta
//! `permissoes_por_integracao`) e `desabilitar_integracao` — design seção 7
//! (`Permissao` por Coletor), seção 9.2 (`integracoes_habilitadas`);
//! Requisitos 13.1 e 13.2.
//!
//! A lista vem de `Coletor::permissoes()` por meio de `RegistroColetores` — nunca
//! de uma tabela hardcoded neste módulo — e reflete apenas os tipos com
//! `integracoes_habilitadas.habilitado = 1` (design seção 9.2).
//!
//! Desabilitar um tipo de verificação inteiro escreve `habilitado = 0` em
//! `integracoes_habilitadas`, e o gate de despacho (`RegistroColetores::despachar`)
//! relê essa tabela a cada verificação: a interrupção afeta a próxima despacho,
//! sem reinício do Núcleo. Isso é distinto de desativar um Servição_Monitorado
//! (`servicos_monitorados.ativo`), que muda o ciclo de um serviço cadastrado:
//! desabilitar um tipo para todos os serviços desse tipo.

use crate::coletores::registro::RegistroColetores;
use ciclops_ipc_proto::{IntegracaoPermissoes, Mensagem};
use rusqlite::Connection;
use tracing::debug;

/// Lista, para cada Coletor/Integração habilitada, as permissões que o Coletor
/// declara — a fonte é `RegistroColetores::tipos_registrados` +
/// `Coletor::permissoes()` (Requisito 13.1). Resposta:
/// `Mensagem::PermissoesPorIntegracao`.
pub fn listar_permissoes(
    conn: &Connection,
    id: impl AsRef<str>,
    registro: &RegistroColetores,
) -> Mensagem {
    let mut integracoes: Vec<IntegracaoPermissoes> = registro
        .tipos_registrados()
        .into_iter()
        .filter(|tipo| RegistroColetores::integracao_habilitada(conn, tipo))
        .map(|tipo| {
            let permissoes = registro
                .obter(tipo)
                .map(|coletor| {
                    coletor
                        .permissoes()
                        .iter()
                        .map(|p| p.descricao.to_string())
                        .collect()
                })
                .unwrap_or_default();
            IntegracaoPermissoes {
                tipo_verificacao: (*tipo).to_string(),
                habilitada: true,
                permissoes,
            }
        })
        .collect();
    integracoes.sort_by(|a, b| a.tipo_verificacao.cmp(&b.tipo_verificacao));

    Mensagem::PermissoesPorIntegracao {
        id: id.as_ref().to_string(),
        integracoes,
    }
}

/// Desabilita um tipo de verificação inteiro — a próxima despacho deste tipo é
/// pausada pelo gate de `RegistroColetores::despachar` (Requisito 13.2), sem
/// reinício do Núcleo. Resposta: `Mensagem::IntegracaoDesabilitada` ou
/// `Mensagem::Erro`.
pub fn desabilitar_integracao(
    conn: &Connection,
    id: impl AsRef<str>,
    tipo_verificacao: &str,
) -> Mensagem {
    let id = id.as_ref().to_string();
    let res = conn.execute(
        "UPDATE integracoes_habilitadas SET habilitado = 0 WHERE tipo_verificacao = ?1",
        [tipo_verificacao],
    );
    match res {
        Ok(_) => {
            debug!(tipo = %tipo_verificacao, "Tipo de verificação desabilitado (Req 13.2)");
            Mensagem::IntegracaoDesabilitada {
                id,
                tipo_verificacao: tipo_verificacao.to_string(),
            }
        }
        Err(erro) => {
            debug!(
                %erro,
                tipo = %tipo_verificacao,
                "Falha ao desabilitar tipo de verificação"
            );
            Mensagem::Erro {
                id,
                mensagem: format!(
                    "falha ao desabilitar o tipo de verificação '{tipo_verificacao}': {erro}"
                ),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coletores::Coletor;
    use crate::coletores::registro::ServicoMonitorado;
    use crate::modelo::{AlvoColeta, ErroColeta, EstadoColetado, Permissao};
    use async_trait::async_trait;
    use std::sync::Arc;

    fn abrir_banco() -> Connection {
        crate::persistencia::abrir_conexao_memoria().expect("abrir sqlite em memória")
    }

    fn inserir_habilitacao(conn: &Connection, tipo_verificacao: &str, habilitado: i64) {
        conn.execute(
            "INSERT OR REPLACE INTO integracoes_habilitadas (tipo_verificacao, habilitado) VALUES (?1, ?2)",
            rusqlite::params![tipo_verificacao, habilitado],
        )
        .expect("inserir integracoes_habilitadas");
    }

    #[test]
    fn test_lista_permissoes_dos_coletores_habilitados() {
        let conn = abrir_banco();
        inserir_habilitacao(&conn, "processo", 1);
        inserir_habilitacao(&conn, "systemd", 1);
        inserir_habilitacao(&conn, "http", 0);

        let registro = RegistroColetores::new();
        let resposta = listar_permissoes(&conn, "req-1", &registro);

        match resposta {
            Mensagem::PermissoesPorIntegracao { id, integracoes } => {
                assert_eq!(id, "req-1");
                let tipos: Vec<&str> = integracoes
                    .iter()
                    .map(|i| i.tipo_verificacao.as_str())
                    .collect();
                assert_eq!(tipos, vec!["processo", "systemd"]);
                assert!(integracoes.iter().all(|i| i.habilitada));
                // O tipo desabilitado não aparece.
                assert!(!tipos.contains(&"http"));

                // A lista vem de `Coletor::permissoes()` (design seção 7).
                for entrada in &integracoes {
                    let coletor = registro
                        .obter(&entrada.tipo_verificacao)
                        .expect("coletor registrado");
                    assert_eq!(
                        entrada.permissoes,
                        coletor
                            .permissoes()
                            .iter()
                            .map(|p| p.descricao.to_string())
                            .collect::<Vec<_>>()
                    );
                }
                let proc = integracoes
                    .iter()
                    .find(|i| i.tipo_verificacao == "processo")
                    .unwrap();
                assert!(
                    proc.permissoes.iter().any(|p| p.contains("processos")),
                    "permissões do ColetorProcesso: {:?}",
                    proc.permissoes
                );
            }
            outro => panic!("resposta inesperada: {outro:?}"),
        }
    }

    #[test]
    fn test_desabilitar_integracao_atualiza_o_banco() {
        let conn = abrir_banco();
        inserir_habilitacao(&conn, "processo", 1);

        let resposta = desabilitar_integracao(&conn, "req-2", "processo");
        match resposta {
            Mensagem::IntegracaoDesabilitada { id, tipo_verificacao } => {
                assert_eq!(id, "req-2");
                assert_eq!(tipo_verificacao, "processo");
            }
            outro => panic!("resposta inesperada: {outro:?}"),
        }
        assert!(!RegistroColetores::integracao_habilitada(&conn, "processo"));
    }

    /// Coletor falso usado para provar que a desabilitação interrumpe o
    /// despacho no próximo ciclo, sem reinício do Núcleo.
    struct FakePermColetor;

    #[async_trait]
    impl Coletor for FakePermColetor {
        fn tipo(&self) -> &'static str {
            "fake_perm"
        }

        async fn verificar(
            &self,
            _alvo: &AlvoColeta,
        ) -> Result<EstadoColetado, ErroColeta> {
            Ok(EstadoColetado::Operacional { detalhe: None })
        }

        fn permissoes(&self) -> &[Permissao] {
            const PERMS: &[Permissao] = &[Permissao {
                descricao: "executar check local fake",
            }];
            PERMS
        }
    }

    #[tokio::test]
    async fn test_desabilitar_tipo_pausa_despacho_nao_reiniciando() {
        let conn = abrir_banco();
        inserir_habilitacao(&conn, "fake_perm", 1);

        let mut registro = RegistroColetores::new();
        registro.registrar(Arc::new(FakePermColetor));

        let srv = ServicoMonitorado {
            id: 1,
            nome: "fake".into(),
            tipo_verificacao: "fake_perm".into(),
            alvo: AlvoColeta::Processo {
                nome_ou_pid: "1".into(),
            },
            intervalo_segundos: 10,
            timeout_segundos: 1,
            debounce_segundos: None,
            ativo: true,
            criado_em: "2026-01-01".into(),
        };

        // Primeiro despacho: gate lido do banco antes da verificação
        // (mesma sequência de `VerificadorInicial`, eventos/verificacao_inicial.rs).
        let habilitado = RegistroColetores::integracao_habilitada(&conn, "fake_perm");
        assert!(habilitado);
        registro
            .despachar(&srv, habilitado)
            .await
            .expect("despacho falhou")
            .expect("deveria despachar com tipo habilitado");

        // Desabilita via o handler — o Núcleo não é reiniciado.
        assert!(matches!(
            desabilitar_integracao(&conn, "req-3", "fake_perm"),
            Mensagem::IntegracaoDesabilitada { .. }
        ));

        // Próximo despacho: o gate relê o banco — pula sem reinício.
        let habilitado = RegistroColetores::integracao_habilitada(&conn, "fake_perm");
        assert!(!habilitado);
        assert!(
            registro
                .despachar(&srv, habilitado)
                .await
                .expect("despacho falhou")
                .is_none(),
            "despacho deve pausar logo na próxima verificação"
        );
    }
}
