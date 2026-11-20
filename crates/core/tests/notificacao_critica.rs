//! Teste de integração do `NotificationSink` falso cobrindo o Requisito 8.3 (design seções 7
//! e 15): um Evento Crítico sintético deve chegar ao sumidouro com `expire_timeout_ms == 0`,
//! isto é, uma notificação que nunca desaparece só por tempo. Nenhum teste aqui abre sessão
//! D-Bus nem acessa rede: o sumidouro apenas grava os `NotificacaoParams` recebidos.

use std::sync::Arc;

use ciclops_core::dbus::notificacoes::{
    FakeNotificacaoSink, NotificacaoParams, NotificationSink, ICONE_CRITICO, ICONE_RELEVANTE,
};
use ciclops_core::modelo::{ErroColeta, EstadoColetado, Evento, Severidade};
use serde_json::Value;

const SERVICO: &str = "nginx";

/// Evento sintético como o Motor_Eventos registraria: `dados_brutos_json` guarda o desfecho
/// bruto da coleta (design seção 9), serializado exatamente como `registrar_evento` faz.
fn evento_sintetico(severidade: Severidade, estado: EstadoColetado, coletor: &str) -> Evento {
    let dados_brutos_json = serde_json::to_string(&Ok::<_, ErroColeta>(estado))
        .expect("serializar o desfecho bruto da coleta");
    Evento {
        id: Some(1),
        servico_id: Some(7),
        coletor_tipo: Some(coletor.to_string()),
        tipo_evento: "queda_servico".to_string(),
        severidade,
        dados_brutos_json,
        ocorrido_em: "2026-01-01T00:00:00+00:00".to_string(),
        gerou_alerta: false,
    }
}

fn extrair_motivo(dados_brutos_json: &str) -> String {
    let brutos: Value =
        serde_json::from_str(dados_brutos_json).expect("dados_brutos_json do Evento sintético");
    brutos["Ok"]["motivo"]
        .as_str()
        .expect("desfecho bem-sucedido com motivo")
        .to_string()
}

/// Tradução Evento + Serviço_Monitorado -> parâmetros do `Notify` fixada no design seção 7.
/// A camada de efeitos do Núcleo ainda não existe nesta revisão; este teste congela o contrato
/// que ela deve cumprir ao notificar (em especial `expire_timeout_ms = 0` para Crítico).
fn params_para_notificar(evento: &Evento, servico: &str) -> NotificacaoParams {
    let critico = evento.severidade == Severidade::Critico;
    let severidade = match evento.severidade {
        Severidade::Critico => "Crítico",
        Severidade::Relevante => "Relevante",
        Severidade::Informativo => "Informativo",
    };
    let motivo = extrair_motivo(&evento.dados_brutos_json);
    let coletor = evento.coletor_tipo.as_deref().unwrap_or("desconhecido");

    NotificacaoParams {
        app_name: "Ciclops",
        replaces_id: 0,
        app_icon: if critico {
            ICONE_CRITICO
        } else {
            ICONE_RELEVANTE
        },
        summary: format!("{severidade}: {servico}"),
        body: format!("{motivo} — via Coletor {coletor}"),
        actions: Vec::new(),
        urgency: if critico { 2 } else { 1 },
        expire_timeout_ms: if critico { 0 } else { -1 },
    }
}

#[test]
fn test_evento_critico_gera_notificacao_que_nao_expira_por_tempo() {
    let evento = evento_sintetico(
        Severidade::Critico,
        EstadoColetado::Indisponivel {
            motivo: "processo não responde".to_string(),
        },
        "systemd",
    );
    let params = params_para_notificar(&evento, SERVICO);

    // Compartilha o falso como trait object, exatamente como a camada de efeitos o recebe.
    let sink = Arc::new(FakeNotificacaoSink::default());
    let sumidouro: Arc<dyn NotificationSink> = sink.clone();
    assert_eq!(sumidouro.notificar(params.clone()).unwrap(), 1);

    let gravados = sink.registro();
    assert_eq!(
        gravados,
        vec![params],
        "o sumidouro deve gravar os parâmetros recebidos"
    );
    let capturado = &gravados[0];

    // Requisito 8.3: crítica nunca desaparece só por tempo. Este teste falha se != 0.
    assert_eq!(
        capturado.expire_timeout_ms, 0,
        "Req 8.3: notificação Crítica não pode expirar por tempo (expire_timeout_ms != 0)"
    );
    assert_eq!(
        capturado.urgency, 2,
        "urgency do protocolo para Crítico é 2 (critical)"
    );
    assert_eq!(capturado.app_name, "Ciclops");
    assert_eq!(capturado.app_icon, ICONE_CRITICO);
    assert_eq!(capturado.replaces_id, 0);
    assert!(capturado.actions.is_empty());
    assert_eq!(
        capturado.summary, "Crítico: nginx",
        "formato do design: <Severidade>: <Serviço>"
    );
    assert_eq!(
        capturado.body, "processo não responde — via Coletor systemd",
        "formato do design: <motivo> — via <Coletor>"
    );
}

#[test]
fn test_evento_relevante_usa_urgencia_normal_e_timeout_padrao_do_servidor() {
    let evento = evento_sintetico(
        Severidade::Relevante,
        EstadoColetado::ComProblema {
            motivo: "conexão reprovada".to_string(),
        },
        "http",
    );
    let params = params_para_notificar(&evento, SERVICO);

    let sink = FakeNotificacaoSink::default();
    sink.notificar(params.clone()).unwrap();
    let capturado = &sink.registro()[0];

    assert_eq!(
        capturado.urgency, 1,
        "urgency do protocolo para Relevante é 1 (normal)"
    );
    assert_eq!(
        capturado.expire_timeout_ms, -1,
        "Relevante usa o padrão do servidor (-1), não expiração imediata"
    );
    assert_eq!(capturado.app_name, "Ciclops");
    assert_eq!(capturado.app_icon, ICONE_RELEVANTE);
    assert_eq!(capturado.summary, "Relevante: nginx");
    assert_eq!(capturado.body, "conexão reprovada — via Coletor http");
}
