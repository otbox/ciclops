use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EscopoSystemd {
    Sistema,
    Usuario,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum AlvoColeta {
    Processo {
        nome_ou_pid: String,
    },
    ServicoSystemd {
        unidade: String,
        escopo: EscopoSystemd,
    },
    RequisicaoHttp {
        url: String,
        metodo: String,
        codigo_esperado: Option<u16>,
    },
    PortaRede {
        host: String,
        porta: u16,
    },
    ArquivoLog {
        caminho: PathBuf,
        padrao: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "estado", rename_all = "snake_case")]
pub enum EstadoColetado {
    Operacional { detalhe: Option<String> },
    ComProblema { motivo: String },
    Indisponivel { motivo: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "erro", rename_all = "snake_case")]
pub enum ErroColeta {
    TempoEsgotado,
    ColetorIndisponivel(String),
    ErroVerificacao(String),
    AlvoIncompativel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permissao {
    pub descricao: &'static str,
}

#[derive(Debug)]
pub struct ResultadoColeta {
    pub servico_id: i64,
    pub tipo_verificacao: &'static str,
    pub resultado: Result<EstadoColetado, ErroColeta>,
    pub coletado_em: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EstadoServicoTexto {
    Verificando,
    Operacional,
    ComProblema,
    Indisponivel,
    FalhaVerificar,
}

impl EstadoServicoTexto {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Verificando => "verificando",
            Self::Operacional => "operacional",
            Self::ComProblema => "com_problema",
            Self::Indisponivel => "indisponivel",
            Self::FalhaVerificar => "falha_verificar",
        }
    }
}

impl std::fmt::Display for EstadoServicoTexto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_estado_servico_texto_serialization_matches_sqlite_check() {
        assert_eq!(serde_json::to_string(&EstadoServicoTexto::Verificando).unwrap(), "\"verificando\"");
        assert_eq!(serde_json::to_string(&EstadoServicoTexto::Operacional).unwrap(), "\"operacional\"");
        assert_eq!(serde_json::to_string(&EstadoServicoTexto::ComProblema).unwrap(), "\"com_problema\"");
        assert_eq!(serde_json::to_string(&EstadoServicoTexto::Indisponivel).unwrap(), "\"indisponivel\"");
        assert_eq!(serde_json::to_string(&EstadoServicoTexto::FalhaVerificar).unwrap(), "\"falha_verificar\"");
    }

    #[test]
    fn test_alvo_coleta_serialization() {
        let alvo = AlvoColeta::Processo {
            nome_ou_pid: "nginx".to_string(),
        };
        let json = serde_json::to_string(&alvo).unwrap();
        assert!(json.contains("\"tipo\":\"processo\""));
        assert!(json.contains("\"nome_ou_pid\":\"nginx\""));

        let de: AlvoColeta = serde_json::from_str(&json).unwrap();
        assert_eq!(de, alvo);
    }
}
