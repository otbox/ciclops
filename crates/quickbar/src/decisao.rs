//! Costura de decisão do quickbar para o fluxo da seção 8.4 do design.
//!
//! Ordem fixa (Requisito 3.4/5.4):
//! 1. Tenta primeiro o fallback determinístico (`fallback::reconhecer_intencao`).
//! 2. Só se o fallback NÃO casar, chama o cliente de NLU para classificar a
//!    intenção e, em seguida, formular a resposta a partir dos fatos recebidos.
//!
//! Esta costura não constrói UI nem faz I/O de rede diretamente: ela depende de
//! um [`ProvedorNlu`] injetável, o que permite testar a ordem sem provedor real.

use crate::fallback;
use ciclops_nlu_client::{ErroNlu, IntencaoClassificada};
use serde_json::Value;

/// Abstração sobre o cliente de NLU, para permitir injeção em testes.
#[allow(async_fn_in_trait)]
pub trait ProvedorNlu {
    async fn classificar_intencao(&self, pergunta: &str) -> Result<IntencaoClassificada, ErroNlu>;

    async fn formular_resposta(&self, fatos: &Value) -> Result<String, ErroNlu>;
}

impl ProvedorNlu for ciclops_nlu_client::ClienteNlu {
    async fn classificar_intencao(&self, pergunta: &str) -> Result<IntencaoClassificada, ErroNlu> {
        ciclops_nlu_client::ClienteNlu::classificar_intencao(self, pergunta).await
    }

    async fn formular_resposta(&self, fatos: &Value) -> Result<String, ErroNlu> {
        ciclops_nlu_client::ClienteNlu::formular_resposta(self, fatos).await
    }
}

/// Resultado da costura de decisão.
#[derive(Debug)]
pub enum ResultadoConsulta {
    /// O fallback determinístico casou; nenhuma chamada de NLU foi feita.
    Fallback(fallback::Intencao),
    /// O fallback não casou; o NLU classificou e formulou a resposta.
    Nlu {
        intencao: IntencaoClassificada,
        resposta: String,
    },
}

/// Resultado apenas da classificação (passos 1–2 da seção 8.4), sem formular.
///
/// O fluxo real (`fluxo_consulta`) precisa deste ponto de corte: a resposta só
/// pode ser formulada depois que o Núcleo devolver os fatos estruturados.
#[derive(Debug)]
pub enum Classificacao {
    /// O fallback determinístico casou; nenhuma chamada de NLU foi feita.
    Fallback(fallback::Intencao),
    /// O fallback não casou; o NLU classificou a intenção.
    Nlu(IntencaoClassificada),
}

/// Erro propagado pela costura.
#[derive(Debug)]
pub enum ErroConsulta {
    Nlu(ErroNlu),
}

/// Classifica na ordem exigida: fallback determinístico primeiro, NLU só se
/// nenhum padrão fixo casar (Requisito 3.4/16).
///
/// Esta é a costura usada pelo fluxo completo: ele para aqui, consulta os fatos
/// ao Núcleo e só então chama a formulação da resposta.
pub async fn classificar_pergunta<P: ProvedorNlu>(
    pergunta: &str,
    nlu: &P,
) -> Result<Classificacao, ErroConsulta> {
    // 1. Fallback determinístico PRIMEIRO.
    if let Some(intencao) = fallback::reconhecer_intencao(pergunta) {
        return Ok(Classificacao::Fallback(intencao));
    }

    // 2. Só então classifica via NLU.
    let intencao = nlu
        .classificar_intencao(pergunta)
        .await
        .map_err(ErroConsulta::Nlu)?;

    Ok(Classificacao::Nlu(intencao))
}

/// Executa o fluxo da seção 8.4 na ordem correta (costura completa, usada
/// pelos testes de ordem). O fluxo de produção usa [`classificar_pergunta`]
/// porque precisa consultar o Núcleo antes de formular.
pub async fn processar_pergunta<P: ProvedorNlu>(
    pergunta: &str,
    nlu: &P,
) -> Result<ResultadoConsulta, ErroConsulta> {
    match classificar_pergunta(pergunta, nlu).await? {
        Classificacao::Fallback(intencao) => Ok(ResultadoConsulta::Fallback(intencao)),
        Classificacao::Nlu(intencao) => {
            // Fatos de exemplo: o fluxo real os obtém do `estado_estrutural`.
            let fatos = serde_json::json!({"servicos": [], "nao_encontrado": []});
            let resposta = nlu
                .formular_resposta(&fatos)
                .await
                .map_err(ErroConsulta::Nlu)?;

            Ok(ResultadoConsulta::Nlu { intencao, resposta })
        }
    }
}
