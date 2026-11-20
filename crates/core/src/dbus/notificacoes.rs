//! Sumidouro de notificações visuais — design seção 7 (`NotificationSink` e os parâmetros
//! reais da chamada `Notify`).
//!
//! A Política_Atenção não toca em D-Bus diretamente: ela chama `NotificationSink`, como o
//! `Coletor` chama `verificar`. O sumidouro real usa `org.freedesktop.Notifications` como via
//! principal e, se essa chamada falhar (serviço ausente do barramento), cai para o backend do
//! XDG Desktop Portal `org.freedesktop.impl.portal.desktop.plasmanotify` (Req 8.2, design
//! seção 11). Se ambos falharem, a falha é apenas logada: o Evento já foi persistido antes
//! (design 5.2) e o consumidor segue sem notificação visual. O `FakeNotificacaoSink` de teste
//! também vive aqui (design seção 15).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::Value;

/// Nome do serviço de notificações na sessão D-Bus.
const SERVIDOR_NOTIFICACOES: &str = "org.freedesktop.Notifications";
/// Caminho do objeto do serviço de notificações.
const CAMINHO_SERVIDOR_NOTIFICACOES: &str = "/org/freedesktop/Notifications";

/// Backend do XDG Desktop Portal de notificações, confirmado ativo nesta máquina (Req 8.2).
const PORTAL_NOTIFICACOES: &str = "org.freedesktop.impl.portal.desktop.plasmanotify";
/// Caminho do objeto que implementa `org.freedesktop.impl.portal.Notification` no backend.
const CAMINHO_PORTAL_NOTIFICACOES: &str = "/org/freedesktop/portal/desktop";
/// Interface do portal usada para adicionar/remover notificações.
const INTERFACE_PORTAL_NOTIFICACOES: &str = "org.freedesktop.impl.portal.Notification";
/// `application_id` passado ao portal nos métodos `AddNotification`/`RemoveNotification`.
const APLICATIVO_PORTAL: &str = "Ciclops";
/// Prefixo do `id` (string) usado para identificar uma notificação no portal.
const PREFIXO_ID_PORTAL: &str = "ciclops-";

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

/// `NotificationSink` falso que apenas grava os parâmetros recebidos — design seção 15.
///
/// Vive fora do módulo `#[cfg(test)]` para que os testes de integração em `crates/core/tests/`
/// consigam observar o `NotificacaoParams` gerado para um Evento sem sessão D-Bus real. Os
/// registros ficam em `Arc<Mutex<_>>` para o sumidouro poder ser compartilhado como
/// `Arc<dyn NotificationSink>`; `que_falha` simula um serviço ausente/falha de chamada para
/// exercitar o fallback. Não usar fora de testes.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct FakeNotificacaoSink {
    registro: Arc<Mutex<Vec<NotificacaoParams>>>,
    fechados: Arc<Mutex<Vec<u32>>>,
    proximo_id: Arc<AtomicU32>,
    falhar_com: Option<ErroNotificacao>,
}

#[doc(hidden)]
impl FakeNotificacaoSink {
    /// Constrói um sumidouro que devolve `erro` em `notificar` (após gravar os parâmetros).
    pub fn que_falha(erro: ErroNotificacao) -> Self {
        Self {
            falhar_com: Some(erro),
            ..Self::default()
        }
    }

    /// Cópia dos parâmetros de todas as chamadas `notificar` recebidas, em ordem.
    pub fn registro(&self) -> Vec<NotificacaoParams> {
        self.registro.lock().unwrap().clone()
    }

    /// Cópia dos ids de todas as chamadas `fechar` recebidas, em ordem.
    pub fn fechados(&self) -> Vec<u32> {
        self.fechados.lock().unwrap().clone()
    }
}

impl NotificationSink for FakeNotificacaoSink {
    fn notificar(&self, params: NotificacaoParams) -> Result<u32, ErroNotificacao> {
        self.registro.lock().unwrap().push(params);
        if let Some(erro) = &self.falhar_com {
            return Err(erro.clone());
        }
        Ok(self
            .proximo_id
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1))
    }

    fn fechar(&self, id: u32) {
        self.fechados.lock().unwrap().push(id);
    }
}

/// Ponte segura do `NotificationSink` (síncrono, design seção 7) para código assíncrono.
///
/// As implementações reais usam `zbus::blocking`, cujo `Connection::session()` chama
/// `Runtime::block_on` num runtime tokio estático: invocá-las diretamente na thread de um
/// runtime tokio entra em pânico ("Cannot start a runtime from within a runtime"). Este helper
/// executa o sumidouro em `tokio::task::spawn_blocking`, fora do contexto do runtime — é a ÚNICA
/// via prevista para o Motor_Eventos (design seção 5.1) chamar o sink sem pânico.
///
/// Chamar `NotificationSink::notificar`/`fechar` diretamente de código async é **proibido**;
/// ver a documentação de [`NotificacaoFreedesktop`] e [`NotificacaoPortal`]. O id e o erro
/// devolvidos pelo sink são propagados sem alteração; uma falha da própria tarefa de bridge é
/// mapeada para [`ErroNotificacao::FalhaChamada`].
pub async fn notificar_em_tarefa(
    sink: Arc<dyn NotificationSink>,
    params: NotificacaoParams,
) -> Result<u32, ErroNotificacao> {
    tokio::task::spawn_blocking(move || sink.notificar(params))
        .await
        .map_err(|e| ErroNotificacao::FalhaChamada(format!("tarefa de notificação falhou: {e}")))?
}

/// Ponte segura de [`NotificationSink::fechar`] para código assíncrono.
///
/// Mesma motivação de [`notificar_em_tarefa`]: a implementação real usa `zbus::blocking`, que
/// é proibido chamar diretamente na thread de um runtime tokio (ver
/// [`NotificacaoFreedesktop`]). Como o contrato de `fechar` não devolve erro, uma falha da
/// tarefa de bridge é apenas logada.
pub async fn fechar_em_tarefa(sink: Arc<dyn NotificationSink>, id: u32) {
    if let Err(e) = tokio::task::spawn_blocking(move || sink.fechar(id)).await {
        tracing::debug!(erro = ?e, "Tarefa de fechamento de notificação falhou");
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

/// Via principal: chamada `Notify` a `org.freedesktop.Notifications` (design seção 7).
///
/// Os métodos de [`NotificationSink`] são síncronos e usam `zbus::blocking`: **é proibido
/// chamá-los diretamente na thread de um runtime tokio** — `Connection::session()` entraria em
/// pânico ("Cannot start a runtime from within a runtime"). De código assíncrono, use
/// [`notificar_em_tarefa`] / [`fechar_em_tarefa`], que executam o sink em `spawn_blocking`.
pub struct NotificacaoFreedesktop;

impl NotificationSink for NotificacaoFreedesktop {
    fn notificar(&self, params: NotificacaoParams) -> Result<u32, ErroNotificacao> {
        let proxy = self.proxy()?;

        let mut hints = HashMap::new();
        hints.insert("urgency", Value::U8(params.urgency));

        // `expire_timeout_ms` é passado intacto: 0 para Crítico (Req 8.3), -1 para Relevante.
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

impl NotificacaoFreedesktop {
    /// Conexão + proxy do `org.freedesktop.Notifications` reaproveitados por `notificar` e
    /// `fechar_interno` (Minor do revisor): uma única construção, sem mudar o contrato.
    fn proxy(&self) -> Result<Proxy<'static>, ErroNotificacao> {
        let conn = Connection::session().map_err(|e| {
            ErroNotificacao::ServicoIndisponivel(format!(
                "Sessão D-Bus da sessão não disponível: {e}"
            ))
        })?;
        Proxy::new(
            &conn,
            SERVIDOR_NOTIFICACOES,
            CAMINHO_SERVIDOR_NOTIFICACOES,
            SERVIDOR_NOTIFICACOES,
        )
        .map_err(|e| ErroNotificacao::FalhaChamada(e.to_string()))
    }

    fn fechar_interno(&self, id: u32) -> Result<(), ErroNotificacao> {
        let proxy = self.proxy()?;

        proxy
            .call_noreply("CloseNotification", &(id,))
            .map_err(|e| ErroNotificacao::FalhaChamada(e.to_string()))
    }
}

/// Mapeia a urgência numérica do protocolo de notificações para a chave `priority` do
/// `org.freedesktop.portal.Notification`, cujos valores são `low`/`normal`/`high`/`urgent`.
/// Informativo (0) vira `low`, Relevante (1) vira `normal` e Crítico (2 ou acima) vira `urgent`,
/// preservando a gravidade no fallback.
fn prioridade_portal(urgency: u8) -> &'static str {
    match urgency {
        0 => "low",
        1 => "normal",
        _ => "urgent", // 2 (Crítico) e acima
    }
}

/// Monta o vardict `notification` do `AddNotification` do portal. A chave é `priority` (com
/// valores `low`/`normal`/`high`/`urgent`): `urgency` é o nome do hint de
/// `org.freedesktop.Notifications`, que existe apenas na via principal.
fn vardict_notificacao_portal(
    summary: String,
    body: String,
    urgency: u8,
) -> HashMap<&'static str, Value<'static>> {
    let mut notificacao = HashMap::new();
    notificacao.insert("title", Value::from(summary));
    notificacao.insert("body", Value::from(body));
    notificacao.insert("priority", Value::from(prioridade_portal(urgency)));
    notificacao
}

/// Segunda via: backend do XDG Desktop Portal de notificações (Req 8.2, design seção 11).
///
/// O portal não tem `expire_timeout` nem id numérico: a notificação permanece até
/// `RemoveNotification`. Por isso o `expire_timeout_ms = 0` de Crítico (Req 8.3) é preservado
/// simplesmente por não haver expiração nesse caminho; os parâmetros chegam intactos a ele.
///
/// Os métodos são síncronos (contrato do design seção 7) e fazem o bridge para as chamadas
/// assíncronas do D-Bus por `zbus::blocking`: **é proibido chamá-los diretamente na thread de
/// um runtime tokio** — `Connection::session()` entra em pânico ("Cannot start a runtime from
/// within a runtime"). De código assíncrono, use [`notificar_em_tarefa`] /
/// [`fechar_em_tarefa`], que executam o sink em `tokio::task::spawn_blocking`.
pub struct NotificacaoPortal {
    proximo_id: AtomicU32,
}

impl Default for NotificacaoPortal {
    fn default() -> Self {
        Self::new()
    }
}

impl NotificacaoPortal {
    pub fn new() -> Self {
        Self {
            proximo_id: AtomicU32::new(0),
        }
    }

    fn id_portal(id: u32) -> String {
        format!("{PREFIXO_ID_PORTAL}{id}")
    }

    /// Conexão + proxy do backend do portal reaproveitados por `notificar` e `fechar_interno`
    /// (Minor do revisor): uma única construção, sem mudar o contrato.
    fn proxy(&self) -> Result<Proxy<'static>, ErroNotificacao> {
        let conn = Connection::session().map_err(|e| {
            ErroNotificacao::ServicoIndisponivel(format!(
                "Sessão D-Bus da sessão não disponível: {e}"
            ))
        })?;
        Proxy::new(
            &conn,
            PORTAL_NOTIFICACOES,
            CAMINHO_PORTAL_NOTIFICACOES,
            INTERFACE_PORTAL_NOTIFICACOES,
        )
        .map_err(|e| ErroNotificacao::FalhaChamada(e.to_string()))
    }

    fn fechar_interno(&self, id: u32) -> Result<(), ErroNotificacao> {
        let proxy = self.proxy()?;

        proxy
            .call_noreply(
                "RemoveNotification",
                &(APLICATIVO_PORTAL, Self::id_portal(id)),
            )
            .map_err(erro_chamada)
    }
}

impl NotificationSink for NotificacaoPortal {
    fn notificar(&self, params: NotificacaoParams) -> Result<u32, ErroNotificacao> {
        let proxy = self.proxy()?;

        let id = self
            .proximo_id
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1);
        let notificacao =
            vardict_notificacao_portal(params.summary, params.body, params.urgency);

        // AddNotification(application_id: s, id: s, notification: a{sv}) — sem valor de
        // retorno; devolvemos um id numérico local para fechar a notificação depois.
        proxy
            .call_noreply(
                "AddNotification",
                &(APLICATIVO_PORTAL, Self::id_portal(id), notificacao),
            )
            .map_err(erro_chamada)?;

        Ok(id)
    }

    fn fechar(&self, id: u32) {
        if let Err(e) = self.fechar_interno(id) {
            tracing::debug!(id, erro = ?e, "Falha ao remover notificação do portal XDG");
        }
    }
}

/// Compõe dois sumidouros: tenta o primário e, em caso de falha (serviço ausente do
/// barramento), tenta o fallback antes de desistir — design seção 11, Req 8.2.
///
/// A composição acontece dentro do próprio `NotificationSink`, então a Política_Atenção
/// continua sem conhecer D-Bus. Falha de notificação nunca faz pânico: se as duas vias falham,
/// o erro é só logado (`tracing::error!`); o Evento já foi persistido antes da tentativa.
///
/// Assim como as vias que compõe, **não deve ser chamada diretamente na thread de um runtime
/// tokio** (as vias usam `zbus::blocking`); de código assíncrono, use
/// [`notificar_em_tarefa`] / [`fechar_em_tarefa`].
pub struct NotificacaoComFallback<P, F> {
    primario: P,
    fallback: F,
}

impl<P: NotificationSink, F: NotificationSink> NotificacaoComFallback<P, F> {
    pub fn novo(primario: P, fallback: F) -> Self {
        Self { primario, fallback }
    }
}

/// O sumidouro real usado pelo Núcleo: D-Bus primeiro, portal XDG em seguida.
pub type NotificacaoZbus = NotificacaoComFallback<NotificacaoFreedesktop, NotificacaoPortal>;

impl NotificacaoComFallback<NotificacaoFreedesktop, NotificacaoPortal> {
    pub fn new() -> Self {
        Self::novo(NotificacaoFreedesktop, NotificacaoPortal::new())
    }
}

impl Default for NotificacaoComFallback<NotificacaoFreedesktop, NotificacaoPortal> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: NotificationSink, F: NotificationSink> NotificationSink for NotificacaoComFallback<P, F> {
    fn notificar(&self, params: NotificacaoParams) -> Result<u32, ErroNotificacao> {
        // Clonar media que o fallback recebe exatamente os mesmos parâmetros — inclusive
        // `expire_timeout_ms = 0` de Crítico (Req 8.3).
        match self.primario.notificar(params.clone()) {
            Ok(id) => Ok(id),
            Err(erro_primario) => {
                tracing::warn!(
                    erro = ?erro_primario,
                    "Via principal (org.freedesktop.Notifications) falhou; tentando portal XDG"
                );
                match self.fallback.notificar(params) {
                    Ok(id) => Ok(id),
                    Err(erro_fallback) => {
                        tracing::error!(
                            erro_primario = ?erro_primario,
                            erro_portal = ?erro_fallback,
                            "Falha nos dois caminhos de notificação (D-Bus e portal XDG); \
                             Evento já persistido, seguindo sem notificação visual"
                        );
                        Err(erro_fallback)
                    }
                }
            }
        }
    }

    fn fechar(&self, id: u32) {
        // Não sabemos qual das vias gerou o id; fechar nas duas é inofensivo (métodos
        // silently ignoram ids desconhecidos) e mantém o melhor esforço do contrato.
        self.primario.fechar(id);
        self.fallback.fechar(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::{Arc, Mutex};
    use tracing_subscriber::fmt::MakeWriter;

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

    /// Escritor em memória para capturar os `tracing::error!` do fallback sem depender de
    /// terminal, rede ou subscriber global (o teste usa `with_default`, restrito à thread).
    #[derive(Clone, Default)]
    struct EscritorMemoria(Arc<Mutex<Vec<u8>>>);

    struct GuardaEscrita(Arc<Mutex<Vec<u8>>>);

    impl Write for GuardaEscrita {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for EscritorMemoria {
        type Writer = GuardaEscrita;

        fn make_writer(&'a self) -> Self::Writer {
            GuardaEscrita(self.0.clone())
        }
    }

    fn capturar_logs(f: impl FnOnce()) -> String {
        let memoria = EscritorMemoria::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(memoria.clone())
            .with_level(true)
            .with_ansi(false)
            .without_time()
            .finish();
        tracing::subscriber::with_default(subscriber, f);
        let bytes = memoria.0.lock().unwrap().clone();
        String::from_utf8_lossy(&bytes).into_owned()
    }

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

    #[test]
    fn test_prioridade_portal_mapeia_critico_para_urgent() {
        assert_eq!(prioridade_portal(2), "urgent");
        assert_eq!(prioridade_portal(1), "normal");
        assert_eq!(prioridade_portal(0), "low");
    }

    #[test]
    fn test_vardict_portal_usa_chave_priority_para_preservar_critico() {
        let params = params_critico();
        let vardict = vardict_notificacao_portal(
            params.summary.clone(),
            params.body.clone(),
            params.urgency,
        );

        assert!(
            !vardict.contains_key("urgency"),
            "`urgency` é hint do org.freedesktop.Notifications, não chave do portal"
        );
        assert_eq!(
            vardict.get("priority"),
            Some(&Value::from("urgent")),
            "o portal espera `priority = urgent` para Crítico"
        );
        assert_eq!(vardict.get("title"), Some(&Value::from(params.summary)));
        assert_eq!(vardict.get("body"), Some(&Value::from(params.body)));
    }

    #[test]
    fn test_via_principal_sucesso_nao_chama_portal() {
        let primario = FakeNotificacaoSink::default();
        let portal = FakeNotificacaoSink::default();
        let sink = NotificacaoComFallback::novo(primario.clone(), portal.clone());

        let id = sink.notificar(params_critico()).unwrap();

        assert_eq!(id, 1, "deve devolver o id da via principal");
        assert_eq!(primario.registro(), vec![params_critico()]);
        assert!(portal.registro().is_empty(), "portal não deve ser chamado");
    }

    #[test]
    fn test_servico_ausente_cai_para_o_portal_e_preserva_expire_timeout_zero() {
        let primario = FakeNotificacaoSink::que_falha(ErroNotificacao::ServicoIndisponivel(
            "org.freedesktop.Notifications ausente do barramento".to_string(),
        ));
        let portal = FakeNotificacaoSink::default();
        let sink = NotificacaoComFallback::novo(primario.clone(), portal.clone());

        let id = sink.notificar(params_critico()).unwrap();

        assert_eq!(id, 1, "deve devolver o id do portal");
        assert_eq!(primario.registro().len(), 1);
        assert_eq!(portal.registro(), vec![params_critico()]);
        assert_eq!(
            portal.registro()[0].expire_timeout_ms,
            0,
            "Req 8.3: Crítico deve chegar ao portal com expire_timeout_ms = 0"
        );
    }

    #[test]
    fn test_falha_de_chamada_tambem_cai_para_o_portal() {
        let primario = FakeNotificacaoSink::que_falha(ErroNotificacao::FalhaChamada(
            "Notify devolveu erro".to_string(),
        ));
        let portal = FakeNotificacaoSink::default();
        let sink = NotificacaoComFallback::novo(primario.clone(), portal.clone());

        assert_eq!(sink.notificar(params_relevante()).unwrap(), 1);
        assert_eq!(portal.registro(), vec![params_relevante()]);
    }

    #[test]
    fn test_ambas_as_vias_falham_loga_erro_e_nao_entra_em_panico() {
        let primario = FakeNotificacaoSink::que_falha(ErroNotificacao::ServicoIndisponivel(
            "sem org.freedesktop.Notifications".to_string(),
        ));
        let portal = FakeNotificacaoSink::que_falha(ErroNotificacao::ServicoIndisponivel(
            "sem portal XDG".to_string(),
        ));
        let sink = NotificacaoComFallback::novo(primario.clone(), portal.clone());

        let logs = capturar_logs(|| {
            let resultado = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                sink.notificar(params_critico())
            }));
            assert!(resultado.is_ok(), "notificar não pode entrar em pânico");
            assert!(
                resultado.unwrap().is_err(),
                "as duas vias falhando devem devolver Erro, não um id falso"
            );
        });

        assert!(
            logs.contains("ERROR"),
            "esperado log de nível error: {logs}"
        );
        assert!(
            logs.contains("Falha nos dois caminhos de notificação"),
            "esperado log da falha das duas vias: {logs}"
        );
        assert_eq!(primario.registro().len(), 1);
        assert_eq!(portal.registro().len(), 1);
    }
}
