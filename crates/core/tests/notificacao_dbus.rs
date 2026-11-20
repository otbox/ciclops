//! Teste de integração contra a sessão D-Bus real (design seção 7, tarefa 3.9): uma
//! notificação Crítica deve alcançar o serviço `org.freedesktop.Notifications` ativo nesta
//! sessão (plasmashell). Se o serviço não está no barramento, o teste "skipe" com mensagem
//! clara — nunca falha spuriousmente onde não há sessão D-Bus real.

use ciclops_core::dbus::notificacoes::{
    ErroNotificacao, NotificacaoParams, NotificacaoPortal, NotificacaoZbus, NotificationSink,
    ICONE_CRITICO,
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

#[test]
fn test_notificacao_critica_alcanca_a_sessao_dbus_real() {
    let params = params_critico();
    assert_eq!(
        params.expire_timeout_ms, 0,
        "Crítico não pode ter expire_timeout"
    );

    let sink = NotificacaoZbus::new();
    match sink.notificar(params) {
        Ok(id) => {
            assert_ne!(id, 0, "servidor retornou id nulo para a notificação");
        }
        Err(ErroNotificacao::ServicoIndisponivel(_)) => {
            eprintln!(
                "[notificacao_dbus] SKIP: org.freedesktop.Notifications não está ativo nesta \
                 sessão; o teste de integração contra a sessão D-Bus real não se aplica aqui"
            );
        }
        Err(e) => panic!("Notificação Crítica deveria alcançar a sessão D-Bus real: {e:?}"),
    }
}

/// Teste de integração da segunda via (tarefa 3.10): o backend do XDG Desktop Portal
/// `org.freedesktop.impl.portal.desktop.plasmanotify` deve receber a mesma notificação Crítica.
/// Sem o serviço no barramento, o teste "skipe" — a suíte nunca depende de sessão real.
#[test]
fn test_notificacao_critica_alcanca_o_portal_xdg_real() {
    let params = params_critico();
    assert_eq!(
        params.expire_timeout_ms, 0,
        "Crítico não pode ter expire_timeout"
    );

    let portal = NotificacaoPortal::new();
    match portal.notificar(params) {
        Ok(id) => {
            assert_ne!(id, 0, "portal retornou id nulo para a notificação");
        }
        Err(ErroNotificacao::ServicoIndisponivel(_)) => {
            eprintln!(
                "[notificacao_dbus] SKIP: backend do portal XDG não está ativo nesta sessão; \
                 o teste de integração contra o portal real não se aplica aqui"
            );
        }
        Err(e) => panic!("Notificação Crítica deveria alcançar o portal XDG real: {e:?}"),
    }
}
