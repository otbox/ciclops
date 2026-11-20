use super::estado_ambiente::{EstadoAmbiente, ResumoAmbiente};
use crate::coletores::registro::{RegistroColetores, ServicoMonitorado};
use crate::modelo::{ErroColeta, EstadoColetado, EstadoServicoTexto};
use rusqlite::Connection;
use std::sync::{Arc, Mutex};
use tracing::info;

pub struct VerificadorInicial {
    pub registro: RegistroColetores,
    pub estado_ambiente: EstadoAmbiente,
}

impl VerificadorInicial {
    pub fn new(registro: RegistroColetores, estado_ambiente: EstadoAmbiente) -> Self {
        Self {
            registro,
            estado_ambiente,
        }
    }

    /// Executa a verificação honesta inicial de todos os serviços monitorados ativos (Requisito 1).
    pub async fn executar(
        &self,
        servicos: &[ServicoMonitorado],
        conn: Arc<Mutex<Connection>>,
    ) -> ResumoAmbiente {
        info!(
            total = servicos.len(),
            "Iniciando verificação honesta do ambiente ao iniciar"
        );

        // 1. Marca imediatamente todos os serviços ativos como 'verificando' (Requisito 1.2)
        {
            let conn_guard = conn.lock().unwrap();
            for srv in servicos {
                if srv.ativo {
                    let _ = self.estado_ambiente.definir_verificando(srv.id, &conn_guard);
                }
            }
        }

        // 2. Despacha as verificações concorrentemente
        let mut tarefas = Vec::new();

        for srv in servicos.iter().cloned() {
            if !srv.ativo {
                continue;
            }

            let registro = self.registro.clone();
            let conn_clone = conn.clone();
            let estado_amb = self.estado_ambiente.clone();

            let integracao_ativa = {
                let conn_guard = conn.lock().unwrap();
                RegistroColetores::integracao_habilitada(&conn_guard, &srv.tipo_verificacao)
            };

            tarefas.push(tokio::spawn(async move {
                let despachado = registro.despachar(&srv, integracao_ativa).await;

                let (estado_texto, motivo) = match despachado {
                    Ok(Some(res_coleta)) => match res_coleta.resultado {
                        Ok(EstadoColetado::Operacional { detalhe }) => {
                            (EstadoServicoTexto::Operacional, detalhe)
                        }
                        Ok(EstadoColetado::ComProblema { motivo }) => {
                            (EstadoServicoTexto::ComProblema, Some(motivo))
                        }
                        Ok(EstadoColetado::Indisponivel { motivo }) => {
                            (EstadoServicoTexto::Indisponivel, Some(motivo))
                        }
                        Err(ErroColeta::TempoEsgotado) => (
                            EstadoServicoTexto::FalhaVerificar,
                            Some("Tempo esgotado ao verificar".into()),
                        ),
                        Err(ErroColeta::ColetorIndisponivel(m)) => {
                            (EstadoServicoTexto::FalhaVerificar, Some(m))
                        }
                        Err(ErroColeta::ErroVerificacao(m)) => {
                            (EstadoServicoTexto::FalhaVerificar, Some(m))
                        }
                        Err(ErroColeta::AlvoIncompativel) => (
                            EstadoServicoTexto::FalhaVerificar,
                            Some("Alvo incompatível com coletor".into()),
                        ),
                    },
                    Ok(None) => (
                        EstadoServicoTexto::FalhaVerificar,
                        Some("Integração desabilitada".into()),
                    ),
                    Err(e) => (
                        EstadoServicoTexto::FalhaVerificar,
                        Some(format!("Falha no despacho: {:?}", e)),
                    ),
                };

                let conn_guard = conn_clone.lock().unwrap();
                let _ = estado_amb.atualizar(srv.id, estado_texto, motivo, &conn_guard);
            }));
        }

        // Aguarda todas as verificações terminarem
        for t in tarefas {
            let _ = t.await;
        }

        let resumo = self.estado_ambiente.obter_resumo();
        info!(
            operacionais = resumo.operacionais,
            com_problema = resumo.com_problema,
            indisponiveis = resumo.indisponiveis,
            falha_verificar = resumo.falha_verificar,
            tudo_operacional = resumo.tudo_operacional,
            "Verificação honesta inicial concluída"
        );

        resumo
    }
}
