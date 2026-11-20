//! Teste de integração do `NotificationSink` falso (design seção 15, Requisito 8.3):
//! gera um Evento Crítico sintético, captura o `NotificacaoParams` recebido por um
//! `NotificationSink` de teste (que grava, sem chamar D-Bus real) e falha se
//! `expire_timeout_ms != 0`. Cobre também o par Relevante (urgency 1, -1).

use ciclops_core::dbus::notificacoes::{
    FakeNotificacaoSink, NotificacaoParams, NotificationSink, ICONE_CRITICO, ICONE_RELEVANTE,
};

fn params_critico() -> NotificacaoParams {
    NotificacaoParams {
        app_name: "Ciclops",
        replaces_id: 0,
        app_icon: ICONE_CRITICO,
        summary: "Crítico: nginx".to_string(),
        body: "processo não responde — via Coletor systemd".to_string(),
        actions: Vec::new(),
        urgency: 2,
        // Crítico: 0 = não expira por tempo (design seção 7 — Requisito 8.3).
        expire_timeout_ms: 0,
    }
}

fn params_relevante() -> NotificacaoParams {
    NotificacaoParams {
        app_name: "Ciclops",
        replaces_id: 0,
        app_icon: ICONE_RELEVANTE,
        summary: "Relevante: nginx".to_string(),
        body: "conexão reprovada — via Coletor HTTP".to_string(),
        actions: Vec::new(),
        urgency: 1,
        // Relevante: -1 = padrão do servidor de notificações.
        expire_timeout_ms: -1,
    }
}

#[test]
fn notificacao_critica_nao_expira_por_tempo() {
    let sink = FakeNotificacaoSink::default();

    let id = sink
        .notificar(params_critico())
        .expect("o sink falso não deve falhar ao gravar uma notificação Crítica");
    assert_ne!(id, 0, "o sink falso deve devolver um id não nulo");

    let gravado = &sink.registro()[0];
    // Requisito 8.3: uma notificação Crítica nunca desaparece só por tempo.
    assert_eq!(
        gravado.expire_timeout_ms, 0,
        "Crítico não pode ter expire_timeout_ms != 0 (Requisito 8.3)"
    );
    assert_eq!(gravado.urgency, 2, "Crítico deve ter urgency critical (2)");
    assert_eq!(gravado.app_name, "Ciclops");
    assert_eq!(gravado.app_icon, ICONE_CRITICO);
    assert_eq!(gravado.replaces_id, 0);
    assert!(gravado.actions.is_empty());
}

#[test]
fn notificacao_relevante_usa_expire_timeout_padrao_do_servidor() {
    let sink = FakeNotificacaoSink::default();

    sink.notificar(params_relevante())
        .expect("o sink falso não deve falhar ao gravar uma notificação Relevante");

    let gravado = &sink.registro()[0];
    assert_eq!(
        gravado.expire_timeout_ms, -1,
        "Relevante deve usar expire_timeout_ms = -1 (padrão do servidor)"
    );
    assert_eq!(gravado.urgency, 1, "Relevante deve ter urgency normal (1)");
    assert_eq!(gravado.app_icon, ICONE_RELEVANTE);
}

#[test]
fn fake_sink_grava_sem_sessao_dbus_real() {
    let sink = FakeNotificacaoSink::default();

    // Simula um Evento Crítico sintético chegando ao sumidouro visual.
    sink.notificar(params_critico()).unwrap();
    sink.notificar(params_relevante()).unwrap();

    assert_eq!(sink.registro().len(), 2);
    assert_eq!(sink.fechados().len(), 0);

    // O primeiro registro continua sendo o Crítico (ordem preservada).
    assert_eq!(sink.registro()[0].expire_timeout_ms, 0);
    assert_eq!(sink.registro()[1].expire_timeout_ms, -1);

    // Fechamento registrado sem tocar em D-Bus.
    let id = 7u32;
    sink.fechar(id);
    assert_eq!(sink.fechados(), vec![id]);
}
