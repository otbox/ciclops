//! Helpers de teste da Política de Atenção (Política_Atenção) — Ciclops.
//!
//! Fábricas para os tipos do domínio usados pela specification test suite
//! `crates/core/tests/politica_atencao.rs`: Eventos sintéticos, Configurações por tipo de
//! Evento e Alertas em aberto. Tudo puro — sem SQLite, D-Bus, rede ou relógio real.

use ciclops_core::modelo::{AlertaAberto, AlertasAbertos, ConfigTipoEvento, Severidade};
use ciclops_core::modelo::Evento;
use std::collections::HashMap;
use std::time::Instant;

/// Serviço_Monitorado usado nos Eventos sintéticos (fixo para determinismo).
pub const SERVICO_ID: i64 = 42;

/// Tipo de Evento de queda (requer alerta quando a Severidade o permitir).
pub const TIPO_EVENTO_FALL: &str = "queda_servico";

/// Tipo de Evento de recuperação (pareamento com `TIPO_EVENTO_FALL`).
pub const TIPO_EVENTO_RECUPERACAO: &str = "recuperacao_servico";

/// Tipo de Evento Informativo (ex.: tempo esgotado de Janela_Escuta).
pub const TIPO_EVENTO_TEMPO_ESGOTADO: &str = "voz_tempo_esgotado";

/// Janela de debounce padrão (P6, design/Requisito 6.4/Req 2.4).
pub const DEBOUNCE_PADRAO: u32 = 300;

/// Chave do episódio: `(ServicoId, TipoEvento)`.
pub fn chave(servico_id: i64, tipo_evento: &str) -> (i64, String) {
    (servico_id, tipo_evento.to_string())
}

/// Configuração por tipo de Evento (design seções 5.2, 9.2; Requisitos 6.6 e 13.3).
pub fn config_para(
    tipo_evento: &str,
    severidade: Severidade,
    permitir_notificacao_visual: bool,
    permitir_resposta_falada: bool,
    debounce_segundos: u32,
) -> ConfigTipoEvento {
    ConfigTipoEvento {
        tipo_evento: tipo_evento.to_string(),
        severidade_padrao: severidade,
        debounce_segundos,
        regra_contagem: "incrementa_unico".to_string(),
        permite_notificacao_visual: permitir_notificacao_visual,
        permite_resposta_falada: permitir_resposta_falada,
        atualizado_em: "1970-01-01T00:00:00Z".to_string(),
    }
}

/// Evento classificado sintético (design seção 5.1).
pub fn evento(tipo_evento: &str, severidade: Severidade, servico_id: i64) -> Evento {
    Evento {
        id: Some(1),
        servico_id: Some(servico_id),
        coletor_tipo: Some("processo".to_string()),
        tipo_evento: tipo_evento.to_string(),
        severidade,
        dados_brutos_json: "{}".to_string(),
        ocorrido_em: "2026-01-01T00:00:00Z".to_string(),
        gerou_alerta: false,
    }
}

/// Mapa de Alertas abertos vazio (sem episódios em andamento).
pub fn sem_alertas() -> AlertasAbertos {
    HashMap::new()
}

/// Alerta em aberto de um episódio (design seção 5.1).
pub fn alerta(
    alerta_id: i64,
    contagem: u32,
    inicio: Instant,
    fim: Instant,
    manifestado: bool,
) -> AlertaAberto {
    AlertaAberto {
        alerta_id,
        contagem,
        inicio_contagem: inicio,
        fim_contagem: fim,
        manifestado,
    }
}
