//! Costura de decisão do quickbar para o fluxo da seção 8.4 do design.
//!
//! Ordem fixa (Requisito 3.4/5.4):
//! 1. Tenta primeiro o fallback determinístico (`fallback::reconhecer_intencao`).
//! 2. Só se o fallback NÃO casar, chama o cliente de NLU para classificar a
//!    intenção e, em seguida, formular a resposta a partir dos fatos recebidos.
//!
//! Esta costura não constrói UI nem faz I/O de rede diretamente: ela depende de
//! um [`ProvedorNlu`] injetável, o que permite testar a ordem sem provedor real.

use ciclops_nlu_client::{ErroNlu, IntencaoClassificada};
use crate::fallback;
use serde_json::Value;

/// Abstração sobre o cliente de NLU, para permitir injeção em testes.
#[allow(async_fn_in_trait)]
pub trait ProvedorNlu {
    async fn classificar_intencao(
        &self,
        pergunta: &str,
    ) -> Result<IntencaoClassificada, ErroNlu>;

    async fn formular_resposta(
        &self,
        fatos: &Value,
    ) -> Result<String, ErroNlu>;
}

impl ProvedorNlu for ciclops_nlu_client::ClienteNlu {
    async fn classificar_intencao(
        &self,
        pergunta: &str,
    ) -> Result<IntencaoClassificada, ErroNlu> {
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

/// Erro propagado pela costura.
#[derive(Debug)]
pub enum ErroConsulta {
    Nlu(ErroNlu),
}

/// Executa o fluxo da seção 8.4 na ordem correta.
pub async fn processar_pergunta<P: ProvedorNlu>(
    pergunta: &str,
    nlu: &P,
) -> Result<ResultadoConsulta, ErroConsulta> {
    // 1. Fallback determinístico PRIMEIRO.
    if let Some(intencao) = fallback::reconhecer_intencao(pergunta) {
        return Ok(ResultadoConsulta::Fallback(intencao));
    }

    // 2. Só então classifica via NLU.
    let intencao = nlu
        .classificar_intencao(pergunta)
        .await
        .map_err(ErroConsulta::Nlu)?;

    // 3. Formula a resposta a partir dos fatos (placeholder; o fluxo real
    //    abastece com o `estado_estrutural` recebido do Núcleo).
    let fatos = serde_json::json!({"servicos": [], "nao_encontrado": []});
    let resposta = nlu
        .formular_resposta(&fatos)
        .await
        .map_err(ErroConsulta::Nlu)?;

    Ok(ResultadoConsulta::Nlu {
        intencao,
        resposta,
    })
}
