//! Cliente de NLU/LLM usado apenas por superfícies (`ciclops-quickbar` e `ciclops-console`).
//!
//! Esta crate concentra as chamadas HTTP ao provedor de LLM configurado. Ela nunca deve ser
//! importada por `ciclops-core`, para que o Núcleo permaneça sem dependência de provedor de LLM.
//!
//! Ordem de uso esperada no quickbar/console (design 8.4): tentar primeiro o fallback
//! determinístico por padrão fixo (tarefa 4.5). Se nenhum padrão casar, então chamar este
//! cliente para classificar a intenção e, depois, formular a resposta a partir dos fatos recebidos.

use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use thiserror::Error;

/// Configuração do provedor de LLM compatível com a API da OpenAI.
///
/// `endpoint` deve apontar para a base da API (por exemplo `https://api.openai.com/v1`
/// ou `http://localhost:11434/v1`). O cliente faz POST em `{endpoint}/chat/completions`.
#[derive(Clone)]
pub struct ConfiguracaoNlu {
    pub endpoint: String,
    pub chave_api: Option<String>,
    pub modelo: String,
    pub timeout: Duration,
}

impl ConfiguracaoNlu {
    /// Cria uma configuração com timeout padrão de 10 segundos.
    pub fn nova(endpoint: impl Into<String>, modelo: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
            chave_api: None,
            modelo: modelo.into(),
            timeout: Duration::from_secs(10),
        }
    }

    pub fn com_chave_api(mut self, chave_api: impl Into<String>) -> Self {
        self.chave_api = Some(chave_api.into());
        self
    }

    pub fn com_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

/// Erros tipados retornados pelo cliente de NLU.
///
/// O chamador pode converter qualquer falha em resposta de fallback determinístico,
/// sem pânico e sem travamento.
#[derive(Debug, Error)]
pub enum ErroNlu {
    #[error("provedor de LLM inacessível: {0}")]
    ProvedorInacessivel(String),
    #[error("tempo esgotado ao contatar o provedor de LLM")]
    TempoEsgotado,
    #[error("provedor de LLM retornou status inesperado {status}: {corpo}")]
    StatusInesperado { status: u16, corpo: String },
    #[error("resposta inválida do provedor de LLM: {0}")]
    RespostaInvalida(String),
}

/// Intenção classificada a partir da pergunta do usuário (catálogo fechado do Requisito 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum IntencaoClassificada {
    /// Estado de um Serviço_Monitorado nomeado.
    EstadoServico { nome: String },
    /// Resumo geral do Estado_Ambiente.
    ResumoGeral,
    /// Lista do que está com problema agora.
    ListaComProblema,
    /// Pergunta fora do catálogo fechado (redirecionar ao Chat_Contextual no cliente).
    ForaDoCatalogo,
}

#[derive(Clone)]
pub struct ClienteNlu {
    http: Client,
    config: ConfiguracaoNlu,
}

impl ClienteNlu {
    pub fn novo(config: ConfiguracaoNlu) -> Result<Self, ErroNlu> {
        let http = Client::builder()
            .timeout(config.timeout)
            .build()
            .map_err(|e| ErroNlu::ProvedorInacessivel(format!("falha ao criar cliente HTTP: {e}")))?;
        Ok(Self { http, config })
    }

    fn url_chat_completions(&self) -> String {
        let base = self.config.endpoint.trim_end_matches('/');
        format!("{base}/chat/completions")
    }

    /// Primeira chamada: classifica a intenção da pergunta do usuário.
    pub async fn classificar_intencao(
        &self,
        pergunta: &str,
    ) -> Result<IntencaoClassificada, ErroNlu> {
        let sistema = "Você classifica perguntas sobre o estado de serviços monitorados. \
Responda SOMENTE com um JSON válido, sem texto extra, em uma das formas: \
{\"tipo\":\"estado_servico\",\"nome\":\"<nome do serviço>\"} \
ou {\"tipo\":\"resumo_geral\"} \
ou {\"tipo\":\"lista_com_problema\"} \
ou {\"tipo\":\"fora_do_catalogo\"}. \
Use \"estado_servico\" quando a pergunta pedir o estado de um serviço específico e extraia o nome em \"nome\". \
Use \"resumo_geral\" para visão geral do ambiente. \
Use \"lista_com_problema\" para o que está com problema/agora. \
Use \"fora_do_catalogo\" para qualquer outra pergunta.";
        let conteudo = self
            .chamar_chat_completions(sistema, &format!("Pergunta: {pergunta}"))
            .await?;
        extrair_json::<IntencaoClassificada>(&conteudo)
    }

    /// Segunda chamada: formula a resposta em português a partir dos fatos recebidos.
    ///
    /// `fatos` deve conter apenas estados já observados (ex.: resposta `estado_estrutural`).
    /// O prompt instrui o modelo a nunca afirmar um estado que não esteja nos fatos.
    pub async fn formular_resposta(
        &self,
        fatos: &impl Serialize,
    ) -> Result<String, ErroNlu> {
        let fatos_json = serde_json::to_string(fatos)
            .map_err(|e| ErroNlu::RespostaInvalida(format!("falha ao serializar fatos: {e}")))?;
        let sistema = "Você formula respostas em português sobre o estado de serviços monitorados. \
Use SOMENTE os fatos fornecidos em JSON. Nunca afirme, invente ou infira um estado que não esteja presente nos fatos. \
Se um serviço pedido não estiver nos fatos ou estiver em 'nao_encontrado', diga claramente que não há esse dado. \
Inclua a hora da última verificação (atualizado_em) de cada serviço citado quando estiver disponível. \
Seja direto e objetivo.";
        let usuario = format!("Fatos observados (JSON):\n{fatos_json}\n\nFormule a resposta para o usuário.");
        self.chamar_chat_completions(sistema, &usuario).await
    }

    async fn chamar_chat_completions(
        &self,
        sistema: &str,
        usuario: &str,
    ) -> Result<String, ErroNlu> {
        let corpo = RequisicaoChat {
            model: self.config.modelo.clone(),
            messages: vec![
                MensagemChat {
                    role: "system".to_string(),
                    content: sistema.to_string(),
                },
                MensagemChat {
                    role: "user".to_string(),
                    content: usuario.to_string(),
                },
            ],
        };

        let mut req = self.http.post(self.url_chat_completions()).json(&corpo);
        if let Some(chave) = &self.config.chave_api {
            req = req.bearer_auth(chave);
        }

        let resposta = req.send().await.map_err(mapear_erro_reqwest)?;
        let status = resposta.status();
        if !status.is_success() {
            let corpo_erro = resposta.text().await.unwrap_or_default();
            return Err(ErroNlu::StatusInesperado {
                status: status.as_u16(),
                corpo: corpo_erro,
            });
        }

        let parsed: RespostaChat = resposta
            .json()
            .await
            .map_err(|e| ErroNlu::RespostaInvalida(format!("JSON de resposta inválido: {e}")))?;

        let conteudo = parsed
            .choices
            .into_iter()
            .next()
            .map(|c| c.message.content)
            .ok_or_else(|| ErroNlu::RespostaInvalida("resposta sem choices".to_string()))?;
        Ok(conteudo)
    }
}

fn mapear_erro_reqwest(erro: reqwest::Error) -> ErroNlu {
    if erro.is_timeout() {
        ErroNlu::TempoEsgotado
    } else {
        ErroNlu::ProvedorInacessivel(erro.to_string())
    }
}

fn extrair_json<T: for<'de> Deserialize<'de>>(conteudo: &str) -> Result<T, ErroNlu> {
    let texto = conteudo.trim();
    if let Ok(valor) = serde_json::from_str::<T>(texto) {
        return Ok(valor);
    }
    // Tenta extrair o primeiro objeto JSON caso o modelo inclua texto ao redor.
    if let (Some(inicio), Some(fim)) = (texto.find('{'), texto.rfind('}')) {
        if inicio <= fim {
            let fatia = &texto[inicio..=fim];
            if let Ok(valor) = serde_json::from_str::<T>(fatia) {
                return Ok(valor);
            }
        }
    }
    Err(ErroNlu::RespostaInvalida(format!(
        "não foi possível interpretar JSON de intenção: {texto}"
    )))
}

#[derive(Debug, Serialize)]
struct RequisicaoChat {
    model: String,
    messages: Vec<MensagemChat>,
}

#[derive(Debug, Serialize, Deserialize)]
struct MensagemChat {
    role: String,
    content: String,
}

#[derive(Debug, Deserialize)]
struct RespostaChat {
    choices: Vec<EscolhaChat>,
}

#[derive(Debug, Deserialize)]
struct EscolhaChat {
    message: MensagemChat,
}


impl std::fmt::Debug for ConfiguracaoNlu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let chave = self.chave_api.as_ref().map(|_| "<redacted>");
        f.debug_struct("ConfiguracaoNlu")
            .field("endpoint", &self.endpoint)
            .field("chave_api", &chave)
            .field("modelo", &self.modelo)
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl std::fmt::Debug for ClienteNlu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClienteNlu")
            .field("http", &"<client>")
            .field("config", &self.config)
            .finish()
    }
}
