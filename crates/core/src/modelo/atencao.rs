use super::coleta::EstadoColetado;
use super::evento::Severidade;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModoOperacao {
    Normal,
    Concentracao,
    Silencioso,
}

impl ModoOperacao {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Concentracao => "concentracao",
            Self::Silencioso => "silencioso",
        }
    }
}

impl std::fmt::Display for ModoOperacao {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// Um episódio aberto por (ServicoId, TipoEvento): a entrada vive até o Alerta ser
/// resolvido — nunca é removida quando `fim_contagem` passa (design seção 5.1/5.2, Opção B).
#[derive(Debug, Clone)]
pub struct AlertaAberto {
    pub alerta_id: i64,
    pub contagem: u32,
    pub inicio_contagem: Instant,
    pub fim_contagem: Instant,
    /// Este Alerta já interrompeu o Usuário alguma vez? Monotônico: false -> true,
    /// inclusive tardiamente, quando o Modo_Operação volta a permitir (design seção 5.2).
    pub manifestado: bool,
}

// (ServicoId, TipoEvento) -> Alerta aberto, se houver (no máximo um por par — ux_alerta_aberto)
pub type AlertasAbertos = HashMap<(i64, String), AlertaAberto>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UltimoResultadoConhecido {
    SemDados,
    UltimoSucesso(EstadoColetado),
    UltimaFalhaColeta,
}

pub type EstadoServicos = HashMap<i64, UltimoResultadoConhecido>; // ServicoId -> UltimoResultadoConhecido

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigTipoEvento {
    pub tipo_evento: String,
    pub severidade_padrao: Severidade,
    pub debounce_segundos: u32,
    pub regra_contagem: String,
    pub permite_notificacao_visual: bool,
    pub permite_resposta_falada: bool,
    pub atualizado_em: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegracaoHabilitada {
    pub tipo_verificacao: String,
    pub habilitado: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_modo_operacao_serialization_matches_spec() {
        assert_eq!(serde_json::to_string(&ModoOperacao::Normal).unwrap(), "\"normal\"");
        assert_eq!(serde_json::to_string(&ModoOperacao::Concentracao).unwrap(), "\"concentracao\"");
        assert_eq!(serde_json::to_string(&ModoOperacao::Silencioso).unwrap(), "\"silencioso\"");

        let de: ModoOperacao = serde_json::from_str("\"concentracao\"").unwrap();
        assert_eq!(de, ModoOperacao::Concentracao);
    }
}
