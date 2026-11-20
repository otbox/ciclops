//! Classificação determinística da transição de um `ResultadoColeta` (design seção 5.1).
//!
//! `classificar` é pura: compara apenas o resultado recebido com o último resultado conhecido do
//! Serviço_Monitorado. Não há I/O, relógio, aleatoriedade nem leitura de SQLite — a atualização de
//! `EstadoServicos` e a persistência do Evento ficam no Motor_Eventos (tarefas 3.4+). Assim a regra
//! é testável por entradas sintéticas e determinística (Requisitos 6.7 e 16.3; design seção 5.4).

use crate::modelo::{ErroColeta, EstadoColetado, UltimoResultadoConhecido};

/// Classifica a transição em um `TipoEvento`, ou `None` quando não há transição a registrar
/// (design seção 5.1).
///
/// A ordem dos braços importa: `Err` e `Ok(ComProblema | Indisponivel)` não dependem do estado
/// anterior. Somente `Ok(Operacional)` depende dele — recuperação de coleta após
/// `UltimaFalhaColeta`, recuperação de serviço após um último sucesso com problema, ou `None`
/// quando não havia problema anterior.
pub fn classificar(
    resultado: &Result<EstadoColetado, ErroColeta>,
    estado_anterior: &UltimoResultadoConhecido,
) -> Option<&'static str> {
    match (resultado, estado_anterior) {
        (Err(_), _) => Some("falha_coleta"),
        (Ok(EstadoColetado::ComProblema { .. } | EstadoColetado::Indisponivel { .. }), _) => {
            Some("queda_servico")
        }
        (Ok(EstadoColetado::Operacional { .. }), UltimoResultadoConhecido::UltimaFalhaColeta) => {
            Some("recuperacao_coleta")
        }
        (
            Ok(EstadoColetado::Operacional { .. }),
            UltimoResultadoConhecido::UltimoSucesso(
                EstadoColetado::ComProblema { .. } | EstadoColetado::Indisponivel { .. },
            ),
        ) => Some("recuperacao_servico"),
        (Ok(EstadoColetado::Operacional { .. }), _) => None, // sem problema anterior — nenhum Evento
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modelo::UltimoResultadoConhecido as U;

    /// Os cinco braços da tabela `match` da design seção 5.1. As variantes `ComProblema` e
    /// `Indisponivel` e os estados anteriores coringa são exercitados separadamente para
    /// garantir que nenhum braço depende de um detalhe que a tabela declara irrelevante.
    #[test]
    fn classificar_cobre_os_cinco_casos_da_tabela_do_design() {
        let casos: Vec<(
            &str,
            Result<EstadoColetado, ErroColeta>,
            U,
            Option<&'static str>,
        )> = vec![
            // (Err(_), _) -> falha_coleta, independente do estado anterior e do erro
            (
                "erro com SemDados",
                Err(ErroColeta::TempoEsgotado),
                U::SemDados,
                Some("falha_coleta"),
            ),
            (
                "erro após sucesso com problema",
                Err(ErroColeta::AlvoIncompativel),
                U::UltimoSucesso(EstadoColetado::ComProblema {
                    motivo: "nginx lento".to_string(),
                }),
                Some("falha_coleta"),
            ),
            // (Ok(ComProblema | Indisponivel), _) -> queda_servico
            (
                "problema com SemDados",
                Ok(EstadoColetado::ComProblema {
                    motivo: "http 500".to_string(),
                }),
                U::SemDados,
                Some("queda_servico"),
            ),
            (
                "indisponível após sucesso operacional",
                Ok(EstadoColetado::Indisponivel {
                    motivo: "porta fechada".to_string(),
                }),
                U::UltimoSucesso(EstadoColetado::Operacional { detalhe: None }),
                Some("queda_servico"),
            ),
            // (Ok(Operacional), UltimaFalhaColeta) -> recuperacao_coleta
            (
                "sucesso após falha de coleta",
                Ok(EstadoColetado::Operacional { detalhe: None }),
                U::UltimaFalhaColeta,
                Some("recuperacao_coleta"),
            ),
            // (Ok(Operacional), UltimoSucesso(ComProblema | Indisponivel)) -> recuperacao_servico
            (
                "sucesso após ComProblema",
                Ok(EstadoColetado::Operacional {
                    detalhe: Some("http 200".to_string()),
                }),
                U::UltimoSucesso(EstadoColetado::ComProblema {
                    motivo: "http 500".to_string(),
                }),
                Some("recuperacao_servico"),
            ),
            (
                "sucesso após Indisponivel",
                Ok(EstadoColetado::Operacional { detalhe: None }),
                U::UltimoSucesso(EstadoColetado::Indisponivel {
                    motivo: "porta fechada".to_string(),
                }),
                Some("recuperacao_servico"),
            ),
            // (Ok(Operacional), _) -> None: nenhuma transição a registrar
            (
                "sucesso com SemDados",
                Ok(EstadoColetado::Operacional { detalhe: None }),
                U::SemDados,
                None,
            ),
            (
                "sucesso após sucesso operacional",
                Ok(EstadoColetado::Operacional { detalhe: None }),
                U::UltimoSucesso(EstadoColetado::Operacional { detalhe: None }),
                None,
            ),
        ];

        for (descricao, resultado, anterior, esperado) in casos {
            assert_eq!(
                classificar(&resultado, &anterior),
                esperado,
                "caso '{descricao}' classificado incorretamente"
            );
        }
    }
}
