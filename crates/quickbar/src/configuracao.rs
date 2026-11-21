//! Configuração do provedor de LLM usada pelo quickbar (design seção 8.4, P14).
//!
//! O quickbar é um **cliente**: a base da API, o modelo e a chave do provedor vêm
//! de variáveis de ambiente — nunca de um valor fixo no código. Sem configuração
//! de provedor, [`provedor_nlu_do_ambiente`] devolve `None` e o fluxo roda apenas
//! no caminho determinístico por padrão fixo (seção 8.4, "Fallback sem LLM"),
//! sem nenhuma chamada de rede.
//!
//! Variáveis lidas (todas opcionais; `endpoint` e `modelo` são obrigatórios em
//! conjunto para que um provedor seja considerado configurado):
//!
//! - `CICLOPS_LLM_ENDPOINT`: base compatível com a API da OpenAI
//!   (ex.: `http://localhost:11434/v1`).
//! - `CICLOPS_LLM_MODELO`: nome do modelo a usar.
//! - `CICLOPS_LLM_CHAVE_API`: chave opcional, enviada como `Bearer`.

use ciclops_nlu_client::{ClienteNlu, ConfiguracaoNlu};

/// Nome da variável com a base da API do provedor.
pub const VARIAVEL_ENDPOINT: &str = "CICLOPS_LLM_ENDPOINT";
/// Nome da variável com o modelo do provedor.
pub const VARIAVEL_MODELO: &str = "CICLOPS_LLM_MODELO";
/// Nome da variável com a chave de API do provedor.
pub const VARIAVEL_CHAVE_API: &str = "CICLOPS_LLM_CHAVE_API";

/// Configuração lida do ambiente. Dados puros, sem I/O e sem cliente HTTP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigNlu {
    pub endpoint: String,
    pub modelo: String,
    pub chave_api: Option<String>,
}

impl ConfigNlu {
    /// Monta a configuração a partir de valores textuais.
    ///
    /// Devolve `None` quando `endpoint` ou `modelo` estão ausentes ou vazios:
    /// nesse caso não há provedor configurado e o fluxo usa só o fallback.
    /// Espaços são aparados e uma chave vazia é tratada como ausente.
    pub fn de_texto(
        endpoint: Option<&str>,
        modelo: Option<&str>,
        chave_api: Option<&str>,
    ) -> Option<Self> {
        let endpoint = endpoint.map(str::trim).filter(|valor| !valor.is_empty())?;
        let modelo = modelo.map(str::trim).filter(|valor| !valor.is_empty())?;
        let chave_api = chave_api
            .map(str::trim)
            .filter(|valor| !valor.is_empty())
            .map(str::to_string);

        Some(Self {
            endpoint: endpoint.to_string(),
            modelo: modelo.to_string(),
            chave_api,
        })
    }

    /// Constrói o cliente de NLU a partir da configuração lida.
    ///
    /// Falha ao montar o cliente HTTP (raro) é degradada para `None`, mantendo
    /// o fluxo no caminho offline em vez de derrubar a janela.
    pub fn para_cliente(&self) -> Option<ClienteNlu> {
        let mut config = ConfiguracaoNlu::nova(self.endpoint.clone(), self.modelo.clone());
        if let Some(chave) = &self.chave_api {
            config = config.com_chave_api(chave.clone());
        }
        ClienteNlu::novo(config).ok()
    }
}

/// Lê a configuração do provedor das variáveis de ambiente.
pub fn provedor_nlu_do_ambiente() -> Option<ClienteNlu> {
    let endpoint = std::env::var(VARIAVEL_ENDPOINT).ok();
    let modelo = std::env::var(VARIAVEL_MODELO).ok();
    let chave_api = std::env::var(VARIAVEL_CHAVE_API).ok();

    ConfigNlu::de_texto(
        endpoint.as_deref(),
        modelo.as_deref(),
        chave_api.as_deref(),
    )?
    .para_cliente()
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn sem_endpoint_nao_configura_provedor() {
        assert_eq!(ConfigNlu::de_texto(None, Some("gpt"), None), None);
        assert_eq!(ConfigNlu::de_texto(Some("   "), Some("gpt"), None), None);
    }

    #[test]
    fn sem_modelo_nao_configura_provedor() {
        assert_eq!(
            ConfigNlu::de_texto(Some("http://localhost:11434/v1"), None, None),
            None
        );
        assert_eq!(
            ConfigNlu::de_texto(Some("http://localhost:11434/v1"), Some(" "), None),
            None
        );
    }

    #[test]
    fn endpoint_e_modelo_configuram_provedor() {
        let config = ConfigNlu::de_texto(
            Some("  http://localhost:11434/v1  "),
            Some("  llama3  "),
            None,
        )
        .expect("configuração completa");
        assert_eq!(config.endpoint, "http://localhost:11434/v1");
        assert_eq!(config.modelo, "llama3");
        assert_eq!(config.chave_api, None);
    }

    #[test]
    fn chave_vazia_e_tratada_como_ausente() {
        let config = ConfigNlu::de_texto(
            Some("http://localhost:11434/v1"),
            Some("llama3"),
            Some("   "),
        )
        .expect("configuração completa");
        assert_eq!(config.chave_api, None);
    }

    #[test]
    fn chave_preenchida_e_guardada() {
        let config = ConfigNlu::de_texto(
            Some("http://localhost:11434/v1"),
            Some("llama3"),
            Some("  segredo  "),
        )
        .expect("configuração completa");
        assert_eq!(config.chave_api.as_deref(), Some("segredo"));
    }

    #[test]
    fn config_valida_monta_cliente_sem_rede() {
        let config = ConfigNlu::de_texto(Some("http://127.0.0.1:1/v1"), Some("modelo"), None)
            .expect("configuração completa");
        assert!(
            config.para_cliente().is_some(),
            "montar o cliente HTTP não exige contatar o provedor"
        );
    }
}
