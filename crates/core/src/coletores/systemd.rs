use super::Coletor;
use crate::modelo::{AlvoColeta, ErroColeta, EscopoSystemd, EstadoColetado, Permissao};
use async_trait::async_trait;
use zbus::zvariant::OwnedObjectPath;
use zbus::Proxy;

pub struct ColetorSystemd;

impl Default for ColetorSystemd {
    fn default() -> Self {
        Self
    }
}

impl ColetorSystemd {
    pub fn new() -> Self {
        Self
    }

    async fn obter_conexao(&self, escopo: EscopoSystemd) -> Result<zbus::Connection, ErroColeta> {
        match escopo {
            EscopoSystemd::Sistema => zbus::Connection::system().await.map_err(|e| {
                ErroColeta::ColetorIndisponivel(format!("Falha ao conectar no D-Bus de sistema: {}", e))
            }),
            EscopoSystemd::Usuario => zbus::Connection::session().await.map_err(|e| {
                ErroColeta::ColetorIndisponivel(format!("Falha ao conectar no D-Bus de sessão: {}", e))
            }),
        }
    }
}

#[async_trait]
impl Coletor for ColetorSystemd {
    fn tipo(&self) -> &'static str {
        "systemd"
    }

    async fn verificar(&self, alvo: &AlvoColeta) -> Result<EstadoColetado, ErroColeta> {
        let (unidade, escopo) = match alvo {
            AlvoColeta::ServicoSystemd { unidade, escopo } => (unidade, *escopo),
            _ => return Err(ErroColeta::AlvoIncompativel),
        };

        let conn = self.obter_conexao(escopo).await?;

        // 1. Chama GetUnit no Manager do systemd
        let proxy_manager: Proxy = match Proxy::new(
            &conn,
            "org.freedesktop.systemd1",
            "/org/freedesktop/systemd1",
            "org.freedesktop.systemd1.Manager",
        )
        .await
        {
            Ok(p) => p,
            Err(e) => return Err(ErroColeta::ColetorIndisponivel(e.to_string())),
        };

        let reply: Result<OwnedObjectPath, zbus::Error> =
            proxy_manager.call("GetUnit", &(unidade.as_str(),)).await;

        let unit_path = match reply {
            Ok(path) => path,
            Err(e) => {
                let err_str = e.to_string();
                if err_str.contains("NoSuchUnit") || err_str.contains("not loaded") {
                    return Ok(EstadoColetado::Indisponivel {
                        motivo: format!("Unidade systemd '{}' não encontrada", unidade),
                    });
                }
                return Err(ErroColeta::ErroVerificacao(format!(
                    "Erro ao consultar unidade {}: {}",
                    unidade, e
                )));
            }
        };

        // 2. Consulta ActiveState na Unit
        let proxy_unit: Proxy = match Proxy::new(
            &conn,
            "org.freedesktop.systemd1",
            unit_path,
            "org.freedesktop.systemd1.Unit",
        )
        .await
        {
            Ok(p) => p,
            Err(e) => return Err(ErroColeta::ColetorIndisponivel(e.to_string())),
        };

        let active_state: String = match proxy_unit.get_property("ActiveState").await {
            Ok(s) => s,
            Err(e) => {
                return Err(ErroColeta::ErroVerificacao(format!(
                    "Erro ao ler ActiveState de {}: {}",
                    unidade, e
                )))
            }
        };

        match active_state.as_str() {
            "active" => Ok(EstadoColetado::Operacional {
                detalhe: Some(format!("systemd unit '{}' está ativa", unidade)),
            }),
            "activating" | "reloading" => Ok(EstadoColetado::Operacional {
                detalhe: Some(format!("systemd unit '{}' em transição ({})", unidade, active_state)),
            }),
            "failed" => Ok(EstadoColetado::ComProblema {
                motivo: format!("systemd unit '{}' em estado 'failed'", unidade),
            }),
            "inactive" | "deactivating" => Ok(EstadoColetado::Indisponivel {
                motivo: format!("systemd unit '{}' está inativa ({})", unidade, active_state),
            }),
            outro => Ok(EstadoColetado::ComProblema {
                motivo: format!("systemd unit '{}' em estado desconhecido: {}", unidade, outro),
            }),
        }
    }

    fn permissoes(&self) -> &[Permissao] {
        const PERMS: &[Permissao] = &[Permissao {
            descricao: "consultar serviços systemd via D-Bus (sistema e usuário)",
        }];
        PERMS
    }
}
