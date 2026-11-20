use ciclops_nlu_client::{ErroNlu, IntencaoClassificada};
use ciclops_quickbar::decisao::{processar_pergunta, ProvedorNlu, ResultadoConsulta};
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct MockNlu {
    chamadas: Arc<AtomicUsize>,
}

impl ProvedorNlu for MockNlu {
    async fn classificar_intencao(
        &self,
        _pergunta: &str,
    ) -> Result<IntencaoClassificada, ErroNlu> {
        self.chamadas.fetch_add(1, Ordering::SeqCst);
        Ok(IntencaoClassificada::ResumoGeral)
    }

    async fn formular_resposta(&self, _fatos: &Value) -> Result<String, ErroNlu> {
        self.chamadas.fetch_add(1, Ordering::SeqCst);
        Ok("resposta mock".to_string())
    }
}

#[tokio::test]
async fn fallback_reconhecido_nao_chama_nlu() {
    let chamadas = Arc::new(AtomicUsize::new(0));
    let mock = MockNlu {
        chamadas: chamadas.clone(),
    };

    let resultado = processar_pergunta("estado do nginx", &mock)
        .await
        .expect("processamento deve ter sucesso");

    match resultado {
        ResultadoConsulta::Fallback(_) => {}
        outro => panic!("esperava Fallback, recebeu: {outro:?}"),
    }

    assert_eq!(
        chamadas.load(Ordering::SeqCst),
        0,
        "NLU não deve ser chamado quando o fallback reconhece a entrada"
    );
}

#[tokio::test]
async fn nao_reconhecido_chama_nlu() {
    let chamadas = Arc::new(AtomicUsize::new(0));
    let mock = MockNlu {
        chamadas: chamadas.clone(),
    };

    let resultado = processar_pergunta("por que o nginx caiu ontem?", &mock)
        .await
        .expect("processamento deve ter sucesso");

    match resultado {
        ResultadoConsulta::Nlu { .. } => {}
        outro => panic!("esperava Nlu, recebeu: {outro:?}"),
    }

    assert!(
        chamadas.load(Ordering::SeqCst) >= 1,
        "NLU deve ser chamado quando o fallback não reconhece a entrada"
    );
}
