//! Teste de integração da ponte segura entre o `NotificationSink` síncrono (design seção 7)
//! e o runtime tokio do Motor_Eventos (design seção 5.1).
//!
//! O finding "Important" da revisão da tarefa 3.9 mostrou que chamar a implementação real
//! (`zbus::blocking`) diretamente na thread de um runtime tokio entra em pânico:
//! `Connection::session()` usa `Runtime::block_on` num runtime estático e o tokio recusa
//! iniciar um runtime de dentro de outro. Estes testes chamam os helpers
//! `notificar_em_tarefa`/`fechar_em_tarefa` de dentro de `tokio::spawn` e provam que a chamada
//! acontece em `tokio::task::spawn_blocking`, sem pânico nem travamento.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use ciclops_core::dbus::notificacoes::{
    fechar_em_tarefa, notificar_em_tarefa, ErroNotificacao, NotificacaoParams, NotificationSink,
    ICONE_CRITICO,
};

const LIMIATE_TESTE: Duration = Duration::from_secs(5);
const ID_ESPERADO: u32 = 42;

fn params_critico() -> NotificacaoParams {
    NotificacaoParams {
        app_name: "Ciclops",
        replaces_id: 0,
        app_icon: ICONE_CRITICO,
        summary: "Crítico: nginx".to_string(),
        body: "processo não responde — via Coletor systemd".to_string(),
        actions: Vec::new(),
        urgency: 2,
        expire_timeout_ms: 0,
    }
}

/// Sink que reproduz exatamente a chamada que dispara o pânico do finding:
/// `zbus::blocking::Connection::session()`. O resultado da conexão é ignorado — o que importa
/// é que ela não seja executada na thread do runtime. O id devolvido é um literal para
/// verificar a propagação fiel pelo helper (não é derivado do código sob teste).
struct SinkQueExercitaABridge {
    fechou: Arc<AtomicBool>,
    erro: Option<ErroNotificacao>,
}

impl NotificationSink for SinkQueExercitaABridge {
    fn notificar(&self, _params: NotificacaoParams) -> Result<u32, ErroNotificacao> {
        let _ = zbus::blocking::Connection::session();
        if let Some(erro) = &self.erro {
            return Err(erro.clone());
        }
        Ok(ID_ESPERADO)
    }

    fn fechar(&self, _id: u32) {
        let _ = zbus::blocking::Connection::session();
        self.fechou.store(true, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn test_notificar_em_tarefa_dentro_do_runtime_nao_entra_em_panico_e_devolve_o_id() {
    let sink: Arc<dyn NotificationSink> = Arc::new(SinkQueExercitaABridge {
        fechou: Arc::new(AtomicBool::new(false)),
        erro: None,
    });

    let tarefa = tokio::spawn(async move { notificar_em_tarefa(sink, params_critico()).await });

    let id = tokio::time::timeout(LIMIATE_TESTE, tarefa)
        .await
        .expect("notificar_em_tarefa não pode travar (hang)")
        .expect("a tarefa não pode entrar em pânico");

    assert_eq!(id.expect("o sink devolveu Ok"), ID_ESPERADO);
}

#[tokio::test]
async fn test_notificar_em_tarefa_propagao_fielmente_o_erro_do_sink() {
    let erro = ErroNotificacao::FalhaChamada("Notify devolveu erro".to_string());
    let sink: Arc<dyn NotificationSink> = Arc::new(SinkQueExercitaABridge {
        fechou: Arc::new(AtomicBool::new(false)),
        erro: Some(erro.clone()),
    });

    let tarefa = tokio::spawn(async move { notificar_em_tarefa(sink, params_critico()).await });

    let obtido = tokio::time::timeout(LIMIATE_TESTE, tarefa)
        .await
        .expect("notificar_em_tarefa não pode travar (hang)")
        .expect("a tarefa não pode entrar em pânico")
        .expect_err("o sink falhou, logo o helper deve devolver Err");

    assert_eq!(obtido, erro);
}

#[tokio::test]
async fn test_fechar_em_tarefa_dentro_do_runtime_nao_entra_em_panico() {
    let fechou = Arc::new(AtomicBool::new(false));
    let sink: Arc<dyn NotificationSink> = Arc::new(SinkQueExercitaABridge {
        fechou: fechou.clone(),
        erro: None,
    });

    let tarefa = tokio::spawn(async move { fechar_em_tarefa(sink, 7).await });

    tokio::time::timeout(LIMIATE_TESTE, tarefa)
        .await
        .expect("fechar_em_tarefa não pode travar (hang)")
        .expect("a tarefa não pode entrar em pânico");

    assert!(
        fechou.load(Ordering::SeqCst),
        "o sink deve ter registrado o fechamento"
    );
}
