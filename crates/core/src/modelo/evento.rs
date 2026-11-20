use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Severidade {
    Informativo,
    Relevante,
    Critico,
}

impl Severidade {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Informativo => "Informativo",
            Self::Relevante => "Relevante",
            Self::Critico => "Critico",
        }
    }
}

impl std::fmt::Display for Severidade {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evento {
    pub id: Option<i64>,
    pub servico_id: Option<i64>,
    pub coletor_tipo: Option<String>,
    pub tipo_evento: String,
    pub severidade: Severidade,
    pub dados_brutos_json: String,
    pub ocorrido_em: String,
    pub gerou_alerta: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alerta {
    pub id: Option<i64>,
    pub evento_origem_id: i64,
    pub servico_id: Option<i64>,
    pub tipo_evento: String,
    pub contagem: u32,
    pub manifestado: bool,
    pub notificacao_dbus_id: Option<u32>,
    pub aberto_em: String,
    pub fim_janela_debounce: String,
    pub resolvido_em: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_severidade_serialization_matches_sqlite_check() {
        assert_eq!(serde_json::to_string(&Severidade::Informativo).unwrap(), "\"Informativo\"");
        assert_eq!(serde_json::to_string(&Severidade::Relevante).unwrap(), "\"Relevante\"");
        assert_eq!(serde_json::to_string(&Severidade::Critico).unwrap(), "\"Critico\"");

        // Deserialization round-trip
        let crit: Severidade = serde_json::from_str("\"Critico\"").unwrap();
        assert_eq!(crit, Severidade::Critico);
    }
}
