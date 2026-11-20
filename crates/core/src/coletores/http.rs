use super::Coletor;
use crate::modelo::{AlvoColeta, ErroColeta, EstadoColetado, Permissao};
use async_trait::async_trait;
use reqwest::{Client, Method};
use std::time::Duration;

pub struct ColetorHttp {
    client: Client,
}

impl Default for ColetorHttp {
    fn default() -> Self {
        Self::new()
    }
}

impl ColetorHttp {
    pub fn new() -> Self {
        let client = Client::builder()
            .pool_idle_timeout(Duration::from_secs(90))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self { client }
    }
}

#[async_trait]
impl Coletor for ColetorHttp {
    fn tipo(&self) -> &'static str {
        "http"
    }

    async fn verificar(&self, alvo: &AlvoColeta) -> Result<EstadoColetado, ErroColeta> {
        let (url, metodo, codigo_esperado) = match alvo {
            AlvoColeta::RequisicaoHttp {
                url,
                metodo,
                codigo_esperado,
            } => (url, metodo, codigo_esperado),
            _ => return Err(ErroColeta::AlvoIncompativel),
        };

        let method = match metodo.to_uppercase().as_str() {
            "GET" => Method::GET,
            "HEAD" => Method::HEAD,
            "POST" => Method::POST,
            "PUT" => Method::PUT,
            "DELETE" => Method::DELETE,
            outro => {
                return Err(ErroColeta::ErroVerificacao(format!(
                    "Método HTTP não suportado: {}",
                    outro
                )))
            }
        };

        let resp_result = self.client.request(method, url).send().await;

        match resp_result {
            Ok(resp) => {
                let status = resp.status().as_u16();
                let sucesso = match codigo_esperado {
                    Some(esperado) => status == *esperado,
                    None => (200..300).contains(&status),
                };

                if sucesso {
                    Ok(EstadoColetado::Operacional {
                        detalhe: Some(format!("HTTP status {}", status)),
                    })
                } else {
                    Ok(EstadoColetado::ComProblema {
                        motivo: format!(
                            "HTTP status {} diferente do esperado (esperado: {:?})",
                            status, codigo_esperado
                        ),
                    })
                }
            }
            Err(e) => {
                if e.is_connect() || e.is_timeout() {
                    Ok(EstadoColetado::Indisponivel {
                        motivo: format!("Falha de conexão com {}: {}", url, e),
                    })
                } else {
                    Ok(EstadoColetado::ComProblema {
                        motivo: format!("Erro na requisição para {}: {}", url, e),
                    })
                }
            }
        }
    }

    fn permissoes(&self) -> &[Permissao] {
        const PERMS: &[Permissao] = &[Permissao {
            descricao: "realizar requisições HTTP locais e remotas",
        }];
        PERMS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_coletor_http_alvo_incompativel() {
        let coletor = ColetorHttp::new();
        let alvo = AlvoColeta::Processo {
            nome_ou_pid: "123".into(),
        };
        assert!(matches!(
            coletor.verificar(&alvo).await,
            Err(ErroColeta::AlvoIncompativel)
        ));
    }
}
