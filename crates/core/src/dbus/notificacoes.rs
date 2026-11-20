//! Sumidouro de notificações visuais — design seção 7 (`NotificationSink` e os parâmetros
//! reais da chamada `Notify`).
//!
//! A Política_Atenção não toca em D-Bus diretamente: ela chama `NotificationSink`, como o
//! `Coletor` chama `verificar`. Duas implementações vivem aqui: a real, sobre `zbus`, e o
//! `FakeNotificacaoSink` de teste (design seção 15). O fallback por portal XDG
//! (`org.freedesktop.impl.portal.desktop.plasmanotify`) é a tarefa 3.10 — a estrutura aqui
//! já prepara a abstração para ele.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::Value;

/// Nome do serviço de notificações na sessão D-Bus.
const SERVIDOR_NOTIFICACOES: &str = "org.freedesktop.Notifications";
/// Caminho do objeto do serviço de notificações.
const CAMINHO_SERVIDOR_NOTIFICACOES: &str = "/org/freedesktop/Notifications";

/// Ícone de notificação para Relevante — variante do ícone do Modo_Bordo (design seção 8.3).
pub const ICONE_RELEVANTE: &str = "dialog-warning";
/// Ícone de notificação para Crítico — variante do ícone do Modo_Bordo (design seção 8.3).
pub const ICONE_CRITICO: &str = "dialog-error";

/// Erro de uma chamada ao `NotificationSink`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErroNotificacao {
    /// O serviço de notificação não está disponível no barramento da sessão.
    ServicoIndisponivel(String),
    /// A chamada `Notify` ou `CloseNotification` falhou.
    FalhaChamada(String),
}

/// Parâmetros da notificação — design seção 7.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificacaoParams {
    pub app_name: &'static str,     // sempre "Ciclops"
    pub replaces_id: u32, // 0 = nova notificação; notificacao_dbus_id anterior = atualiza (seção 5.2)
    pub app_icon: &'static str, // mesma variante por Severidade do ícone do Modo_Bordo (seção 8.3): relevante/critico (Informativo nunca chega ao NotificationSink — gate ALERTAVEL, seção 5.2, já bloqueia a notificação antes)
    pub summary: String,        // "<Severidade>: <Serviço>", ex.: "Crítico: nginx"
    pub body: String, // "<motivo> — via <Coletor>", ex.: "processo não responde — via Coletor systemd"
    pub actions: Vec<&'static str>, // [] nesta versão — nenhuma ação customizada no MVP
    pub urgency: u8, // 1 (normal) para Relevante, 2 (critical) para Crítico — hint "urgency" do protocolo
    pub expire_timeout_ms: i32, // 0 se Severidade == Crítico (nunca expira por tempo, Req 8.3); -1 (padrão do servidor) para Relevante
}

/// Sumidouro de notificações visuais — design seção 7.
pub trait NotificationSink: Send + Sync {
    /// Retorna o id da notificação (para replaces_id/CloseNotification futuros).
    fn notificar(&self, params: NotificacaoParams) -> Result<u32, ErroNotificacao>;
    fn fechar(&self, id: u32);
}

/// `NotificationSink` falso que grava os parâmetros recebidos — design seção 15;
/// permite testar o consumidor sem sessão D-Bus real. Disponível fora de `cfg(test)`
/// para que os testes de integração em `crates/core/tests/` possam usá-lo.
#[derive(Default)]
pub struct FakeNotificacaoSink {
    registro: Mutex<Vec<NotificacaoParams>>,
    fechados: Mutex<Vec<u32>>,
    proximo_id: AtomicU32,
}

impl FakeNotificacaoSink {
    /// Cópia dos parâmetros gravados até agora.
    pub fn registro(&self) -> Vec<NotificacaoParams> {
        self.registro.lock().unwrap().clone()
    }

    /// Cópia dos ids fechados até agora.
    pub fn fechados(&self) -> Vec<u32> {
        self.fechados.lock().unwrap().clone()
    }
}

impl NotificationSink for FakeNotificacaoSink {
    fn notificar(&self, params: NotificacaoParams) -> Result<u32, ErroNotificacao> {
        self.registro.lock().unwrap().push(params);
        Ok(self
            .proximo_id
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1))
    }

    fn fechar(&self, id: u32) {
        self.fechados.lock().unwrap().push(id);
    }
}

/// Implementação real do `NotificationSink` sobre `org.freedesktop.Notifications` (zbus, design seção 7).
///
/// Os métodos são síncronos (contrato do design seção 7) e fazem o bridge para as chamadas
/// assíncronas do D-Bus por `zbus::blocking`: invocar um de dentro de contexto assíncrono tokio
/// faz `Runtime::block_on` dar panic — quem o invocar de contexto assíncrono deve ponteá-lo
/// (ex.: `tokio::task::spawn_blocking`).
pub struct NotificacaoZbus;

impl Default for NotificacaoZbus {
    fn default() -> Self {
        Self
    }
}

impl NotificacaoZbus {
    pub fn new() -> Self {
        Self
    }

    fn fechar_interno(&self, id: u32) -> Result<(), ErroNotificacao> {
        let conn = Connection::session()
            .map_err(|e| ErroNotificacao::ServicoIndisponivel(e.to_string()))?;
        let proxy = Proxy::new(
            &conn,
            SERVIDOR_NOTIFICACOES,
            CAMINHO_SERVIDOR_NOTIFICACOES,
            SERVIDOR_NOTIFICACOES,
        )
        .map_err(|e| ErroNotificacao::FalhaChamada(e.to_string()))?;

        proxy
            .call_noreply("CloseNotification", &(id,))
            .map_err(|e| ErroNotificacao::FalhaChamada(e.to_string()))
    }
}

fn erro_chamada(e: zbus::Error) -> ErroNotificacao {
    let servico_ausente = match &e {
        zbus::Error::FDO(fdo_err) => matches!(&**fdo_err, zbus::fdo::Error::ServiceUnknown(_)),
        _ => false,
    };
    if servico_ausente {
        ErroNotificacao::ServicoIndisponivel(e.to_string())
    } else {
        ErroNotificacao::FalhaChamada(e.to_string())
    }
}

impl NotificationSink for NotificacaoZbus {
    fn notificar(&self, params: NotificacaoParams) -> Result<u32, ErroNotificacao> {
        let conn = Connection::session().map_err(|e| {
            ErroNotificacao::ServicoIndisponivel(format!(
                "Sessão D-Bus da sessão não disponível: {e}"
            ))
        })?;
        let proxy = Proxy::new(
            &conn,
            SERVIDOR_NOTIFICACOES,
            CAMINHO_SERVIDOR_NOTIFICACOES,
            SERVIDOR_NOTIFICACOES,
        )
        .map_err(|e| ErroNotificacao::FalhaChamada(e.to_string()))?;

        let mut hints = HashMap::new();
        hints.insert("urgency", Value::U8(params.urgency));

        proxy
            .call(
                "Notify",
                &(
                    params.app_name,
                    params.replaces_id,
                    params.app_icon,
                    params.summary,
                    params.body,
                    params.actions,
                    hints,
                    params.expire_timeout_ms,
                ),
            )
            .map_err(erro_chamada)
    }

    fn fechar(&self, id: u32) {
        if let Err(e) = self.fechar_interno(id) {
            tracing::debug!(id, erro = ?e, "Falha ao fechar notificação no D-Bus");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn params_relevante() -> NotificacaoParams {
        NotificacaoParams {
            app_name: "Ciclops",
            replaces_id: 0,
            app_icon: ICONE_RELEVANTE,
            summary: "Relevante: nginx".to_string(),
            body: "conexão reprovada — via Coletor HTTP".to_string(),
            actions: Vec::new(),
            urgency: 1,
            expire_timeout_ms: -1,
        }
    }

    // `FakeNotificacaoSink` agora vive no módulo (público) — ver acima — e é reexportado
    // por `use super::*` abaixo.

    #[test]
    fn test_fake_sink_grava_params_e_devolve_e_registra_fechamento() {
        let sink = FakeNotificacaoSink::default();

        let id = sink.notificar(params_critico()).unwrap();
        assert_eq!(id, 1);
        assert_eq!(sink.registro(), vec![params_critico()]);

        sink.fechar(id);
        assert_eq!(sink.fechados(), vec![1]);
    }

    #[test]
    fn test_params_critico_tem_expire_timeout_zero_e_urgency_critica() {
        // Requisito 8.3 — a notificação Crítica não pode desaparecer só por tempo (design
        // seção 7): `expire_timeout_ms = 0` faz a notificação fixa no servidor.
        let sink = FakeNotificacaoSink::default();
        sink.notificar(params_critico()).unwrap();

        let gravado = &sink.registro()[0];
        assert_eq!(gravado.expire_timeout_ms, 0);
        assert_eq!(gravado.urgency, 2);
        assert_eq!(gravado.app_name, "Ciclops");
        assert_eq!(gravado.app_icon, ICONE_CRITICO);
        assert_eq!(gravado.replaces_id, 0);
        assert!(gravado.actions.is_empty());
    }

    #[test]
    fn test_params_relevante_tem_expire_timeout_menos_um() {
        let sink = FakeNotificacaoSink::default();
        sink.notificar(params_relevante()).unwrap();

        let gravado = &sink.registro()[0];
        assert_eq!(gravado.expire_timeout_ms, -1);
        assert_eq!(gravado.urgency, 1);
        assert_eq!(gravado.app_icon, ICONE_RELEVANTE);
    }

    #[test]
    fn test_notificacao_zbus_satisfaz_a_trait() {
        let sink: Box<dyn NotificationSink> = Box::new(NotificacaoZbus::new());
        drop(sink);
    }
}
