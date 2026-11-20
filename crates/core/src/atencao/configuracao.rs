//! Configuração por tipo de Evento (`config_tipo_evento`) e gate `CFGTIPO`
//! (design seção 5.2, Requisitos 6.6, 10.3, 13.3).
//!
//! Carrega as linhas de `config_tipo_evento` do SQLite (por `tipo_evento`), resolve o
//! `debounce_segundos` efetivo com a precedência de `servicos_monitorados.debounce_segundos`
//! quando não-`NULL` (Requisito 10.3 sobre 6.6) e expõe a restrição de
//! `permite_notificacao_visual`/`permite_resposta_falada` como função pura que só pode
//! *restringir* o que a Severidade já permitiria, nunca estender (Requisito 13.3).

use crate::modelo::{ConfigTipoEvento, Severidade};
use rusqlite::Connection;
use rusqlite::OptionalExtension;

// ---------------------------------------------------------------------------
// Conversão texto <-> enum (mesmo padrão de persistencia_eventos).
// ---------------------------------------------------------------------------

fn severidade_de_texto(valor: &str) -> rusqlite::Result<Severidade> {
    match valor {
        "Informativo" => Ok(Severidade::Informativo),
        "Relevante" => Ok(Severidade::Relevante),
        "Critico" => Ok(Severidade::Critico),
        outro => Err(rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("severidade_padrao desconhecida no banco: {outro}"),
            )),
        )),
    }
}

fn bool_de_int(v: i64) -> bool {
    v != 0
}

// ---------------------------------------------------------------------------
// Carregamento de `config_tipo_evento` (por `tipo_evento`).
// ---------------------------------------------------------------------------

fn carregar_config_tipo_evento_impl(
    conn: &Connection,
    tipo_evento: &str,
) -> Result<ConfigTipoEvento, rusqlite::Error> {
    conn.query_row(
        "SELECT tipo_evento, severidade_padrao, debounce_segundos, regra_contagem,
                permite_notificacao_visual, permite_resposta_falada, atualizado_em
         FROM config_tipo_evento WHERE tipo_evento = ?1",
        [tipo_evento],
        |row| {
            let severidade_txt: String = row.get(1)?;
            let severidade = severidade_de_texto(&severidade_txt)?;
            Ok(ConfigTipoEvento {
                tipo_evento: row.get(0)?,
                severidade_padrao: severidade,
                debounce_segundos: row.get::<_, i64>(2)? as u32,
                regra_contagem: row.get(3)?,
                permite_notificacao_visual: bool_de_int(row.get::<_, i64>(4)?),
                permite_resposta_falada: bool_de_int(row.get::<_, i64>(5)?),
                atualizado_em: row.get(6)?,
            })
        },
    )
}

pub fn carregar_config_tipo_evento(
    conn: &Connection,
    tipo_evento: &str,
) -> Result<ConfigTipoEvento, rusqlite::Error> {
    carregar_config_tipo_evento_impl(conn, tipo_evento)
}

// Aliases de leitura (Result).
pub fn obter_config_tipo_evento(
    conn: &Connection,
    tipo_evento: &str,
) -> Result<ConfigTipoEvento, rusqlite::Error> {
    carregar_config_tipo_evento_impl(conn, tipo_evento)
}
pub fn ler_config_tipo_evento(
    conn: &Connection,
    tipo_evento: &str,
) -> Result<ConfigTipoEvento, rusqlite::Error> {
    carregar_config_tipo_evento_impl(conn, tipo_evento)
}
pub fn buscar_config_tipo_evento(
    conn: &Connection,
    tipo_evento: &str,
) -> Result<ConfigTipoEvento, rusqlite::Error> {
    carregar_config_tipo_evento_impl(conn, tipo_evento)
}
pub fn config_tipo_evento_do_banco(
    conn: &Connection,
    tipo_evento: &str,
) -> Result<ConfigTipoEvento, rusqlite::Error> {
    carregar_config_tipo_evento_impl(conn, tipo_evento)
}
pub fn config_do_banco(
    conn: &Connection,
    tipo_evento: &str,
) -> Result<ConfigTipoEvento, rusqlite::Error> {
    carregar_config_tipo_evento_impl(conn, tipo_evento)
}

// Versões que devolvem valor (panic interno) — estilo ModoOperacao.
pub fn config_tipo_evento(conn: &Connection, tipo_evento: &str) -> ConfigTipoEvento {
    carregar_config_tipo_evento_impl(conn, tipo_evento).expect("config_tipo_evento ausente/inválido")
}
pub fn config_tipo_evento_por_tipo(conn: &Connection, tipo_evento: &str) -> ConfigTipoEvento {
    config_tipo_evento(conn, tipo_evento)
}
pub fn obter_config(conn: &Connection, tipo_evento: &str) -> ConfigTipoEvento {
    config_tipo_evento(conn, tipo_evento)
}
pub fn ler_config(conn: &Connection, tipo_evento: &str) -> ConfigTipoEvento {
    config_tipo_evento(conn, tipo_evento)
}

// Listagem de todas as linhas.
pub fn carregar_configs_tipo_evento(
    conn: &Connection,
) -> Result<Vec<ConfigTipoEvento>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT tipo_evento, severidade_padrao, debounce_segundos, regra_contagem,
                permite_notificacao_visual, permite_resposta_falada, atualizado_em
         FROM config_tipo_evento ORDER BY tipo_evento ASC",
    )?;
    let linhas = stmt.query_map([], |row| {
        let severidade_txt: String = row.get(1)?;
        let severidade = severidade_de_texto(&severidade_txt).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
        })?;
        // Reutiliza conversão via erro simplificado: refaz abaixo não é possível; usa helper.
        Ok(ConfigTipoEvento {
            tipo_evento: row.get(0)?,
            severidade_padrao: severidade,
            debounce_segundos: row.get::<_, i64>(2)? as u32,
            regra_contagem: row.get(3)?,
            permite_notificacao_visual: bool_de_int(row.get::<_, i64>(4)?),
            permite_resposta_falada: bool_de_int(row.get::<_, i64>(5)?),
            atualizado_em: row.get(6)?,
        })
    })?;
    let mut out = Vec::new();
    for r in linhas {
        out.push(r?);
    }
    Ok(out)
}

pub fn listar_config_tipo_evento(
    conn: &Connection,
) -> Result<Vec<ConfigTipoEvento>, rusqlite::Error> {
    carregar_configs_tipo_evento(conn)
}
pub fn todos_config_tipo_evento(
    conn: &Connection,
) -> Result<Vec<ConfigTipoEvento>, rusqlite::Error> {
    carregar_configs_tipo_evento(conn)
}

// ---------------------------------------------------------------------------
// Resolução de debounce efetivo (override de servicos_monitorados).
// ---------------------------------------------------------------------------

fn override_servico_db(conn: &Connection, servico_id: i64) -> Option<i64> {
    conn.query_row(
        "SELECT debounce_segundos FROM servicos_monitorados WHERE id = ?1",
        [servico_id],
        |row| row.get::<_, Option<i64>>(0),
    )
    .optional()
    .unwrap_or(None)
    .flatten()
}

pub fn resolver_debounce_segundos(
    conn: &Connection,
    servico_id: i64,
    tipo_evento: &str,
) -> Result<u32, rusqlite::Error> {
    let cfg = carregar_config_tipo_evento_impl(conn, tipo_evento)?;
    match override_servico_db(conn, servico_id) {
        Some(v) if v >= 0 => Ok(v as u32),
        _ => Ok(cfg.debounce_segundos),
    }
}

// Aliases de resolução (DB).
pub fn debounce_segundos_efetivo(
    conn: &Connection,
    servico_id: i64,
    tipo_evento: &str,
) -> Result<u32, rusqlite::Error> {
    resolver_debounce_segundos(conn, servico_id, tipo_evento)
}
pub fn debounce_efetivo(
    conn: &Connection,
    servico_id: i64,
    tipo_evento: &str,
) -> Result<u32, rusqlite::Error> {
    resolver_debounce_segundos(conn, servico_id, tipo_evento)
}
pub fn resolver_debounce(
    conn: &Connection,
    servico_id: i64,
    tipo_evento: &str,
) -> Result<u32, rusqlite::Error> {
    resolver_debounce_segundos(conn, servico_id, tipo_evento)
}
pub fn debounce_resolvido(
    conn: &Connection,
    servico_id: i64,
    tipo_evento: &str,
) -> Result<u32, rusqlite::Error> {
    resolver_debounce_segundos(conn, servico_id, tipo_evento)
}
pub fn debounce_do_servico_ou_tipo(
    conn: &Connection,
    servico_id: i64,
    tipo_evento: &str,
) -> Result<u32, rusqlite::Error> {
    resolver_debounce_segundos(conn, servico_id, tipo_evento)
}

// Versão com servico_id opcional.
pub fn resolver_debounce_segundos_opt(
    conn: &Connection,
    servico_id: Option<i64>,
    tipo_evento: &str,
) -> Result<u32, rusqlite::Error> {
    match servico_id {
        Some(id) => resolver_debounce_segundos(conn, id, tipo_evento),
        None => carregar_config_tipo_evento_impl(conn, tipo_evento).map(|c| c.debounce_segundos),
    }
}
pub fn debounce_segundos_efetivo_opt(
    conn: &Connection,
    servico_id: Option<i64>,
    tipo_evento: &str,
) -> Result<u32, rusqlite::Error> {
    resolver_debounce_segundos_opt(conn, servico_id, tipo_evento)
}
pub fn debounce_efetivo_opt(
    conn: &Connection,
    servico_id: Option<i64>,
    tipo_evento: &str,
) -> Result<u32, rusqlite::Error> {
    resolver_debounce_segundos_opt(conn, servico_id, tipo_evento)
}

// Versão que devolve valor (panic interno).
pub fn debounce_segundos_efetivo_valor(
    conn: &Connection,
    servico_id: i64,
    tipo_evento: &str,
) -> u32 {
    resolver_debounce_segundos(conn, servico_id, tipo_evento).expect("falha ao resolver debounce")
}

// Resolução pura com override explícito.
pub fn resolver_debounce_override(config_debounce: u32, servico_override: Option<u32>) -> u32 {
    servico_override.unwrap_or(config_debounce)
}
pub fn debounce_com_override(config_debounce: u32, servico_override: Option<u32>) -> u32 {
    resolver_debounce_override(config_debounce, servico_override)
}
pub fn debounce_override(config_debounce: u32, servico_override: Option<u32>) -> u32 {
    resolver_debounce_override(config_debounce, servico_override)
}
pub fn resolver_debounce_puro(config_debounce: u32, servico_override: Option<u32>) -> u32 {
    resolver_debounce_override(config_debounce, servico_override)
}

// Variantes com i64/Option<i64> para override.
pub fn resolver_debounce_override_i64(config_debounce: u32, servico_override: Option<i64>) -> u32 {
    servico_override.map(|v| v as u32).unwrap_or(config_debounce)
}
pub fn debounce_com_override_i64(config_debounce: u32, servico_override: Option<i64>) -> u32 {
    resolver_debounce_override_i64(config_debounce, servico_override)
}

// ---------------------------------------------------------------------------
// Gate CFGTIPO — restrição pura (só restringe, nunca estende).
// ---------------------------------------------------------------------------

/// Gate `CFGTIPO`: devolve (notificacao_visual_permitida, resposta_falada_permitida)
/// aplicando AND lógico entre as flags de `config_tipo_evento` e o que a Severidade
/// já permitiria (visual: Relevante/Crítico; fala: Crítico).
pub fn cfgtipo(config: &ConfigTipoEvento, severidade: Severidade) -> (bool, bool) {
    cfgtipo_flags(
        config.permite_notificacao_visual,
        config.permite_resposta_falada,
        severidade,
    )
}

pub fn cfgtipo_flags(
    permite_notificacao_visual: bool,
    permite_resposta_falada: bool,
    severidade: Severidade,
) -> (bool, bool) {
    let visual_por_severidade = severidade == Severidade::Relevante || severidade == Severidade::Critico;
    let fala_por_severidade = severidade == Severidade::Critico;
    (
        permite_notificacao_visual && visual_por_severidade,
        permite_resposta_falada && fala_por_severidade,
    )
}

pub fn cfgtipo_visual(config: &ConfigTipoEvento, severidade: Severidade) -> bool {
    cfgtipo(config, severidade).0
}
pub fn cfgtipo_fala(config: &ConfigTipoEvento, severidade: Severidade) -> bool {
    cfgtipo(config, severidade).1
}

// Aliases do gate.
pub fn gate_cfgtipo(config: &ConfigTipoEvento, severidade: Severidade) -> (bool, bool) {
    cfgtipo(config, severidade)
}
pub fn aplicar_cfgtipo(config: &ConfigTipoEvento, severidade: Severidade) -> (bool, bool) {
    cfgtipo(config, severidade)
}
pub fn restricao_cfgtipo(config: &ConfigTipoEvento, severidade: Severidade) -> (bool, bool) {
    cfgtipo(config, severidade)
}
pub fn cfg_tipo(config: &ConfigTipoEvento, severidade: Severidade) -> (bool, bool) {
    cfgtipo(config, severidade)
}
pub fn cfg_tipo_evento(config: &ConfigTipoEvento, severidade: Severidade) -> (bool, bool) {
    cfgtipo(config, severidade)
}
pub fn cfg_tipo_evento_gate(config: &ConfigTipoEvento, severidade: Severidade) -> (bool, bool) {
    cfgtipo(config, severidade)
}

// Variantes que operam sobre flags brutas.
pub fn gate_cfgtipo_flags(
    permite_notificacao_visual: bool,
    permite_resposta_falada: bool,
    severidade: Severidade,
) -> (bool, bool) {
    cfgtipo_flags(permite_notificacao_visual, permite_resposta_falada, severidade)
}
pub fn aplicar_cfgtipo_flags(
    permite_notificacao_visual: bool,
    permite_resposta_falada: bool,
    severidade: Severidade,
) -> (bool, bool) {
    cfgtipo_flags(permite_notificacao_visual, permite_resposta_falada, severidade)
}

// Funções de canal com nome natural (free functions).
pub fn permite_notificacao_visual(config: &ConfigTipoEvento, severidade: Severidade) -> bool {
    cfgtipo_visual(config, severidade)
}
pub fn permite_resposta_falada(config: &ConfigTipoEvento, severidade: Severidade) -> bool {
    cfgtipo_fala(config, severidade)
}
pub fn notificacao_visual_permitida(config: &ConfigTipoEvento, severidade: Severidade) -> bool {
    cfgtipo_visual(config, severidade)
}
pub fn resposta_falada_permitida(config: &ConfigTipoEvento, severidade: Severidade) -> bool {
    cfgtipo_fala(config, severidade)
}
pub fn visual_permitido(config: &ConfigTipoEvento, severidade: Severidade) -> bool {
    cfgtipo_visual(config, severidade)
}
pub fn fala_permitida(config: &ConfigTipoEvento, severidade: Severidade) -> bool {
    cfgtipo_fala(config, severidade)
}

// Variantes que recebem severidade por referência / valor.
pub fn cfgtipo_ref(config: &ConfigTipoEvento, severidade: &Severidade) -> (bool, bool) {
    cfgtipo(config, *severidade)
}
pub fn cfgtipo_visual_ref(config: &ConfigTipoEvento, severidade: &Severidade) -> bool {
    cfgtipo_visual(config, *severidade)
}
pub fn cfgtipo_fala_ref(config: &ConfigTipoEvento, severidade: &Severidade) -> bool {
    cfgtipo_fala(config, *severidade)
}

// ---------------------------------------------------------------------------
// Métodos em ConfigTipoEvento (conveniência para a política).
// ---------------------------------------------------------------------------

impl ConfigTipoEvento {
    pub fn cfgtipo(&self, severidade: Severidade) -> (bool, bool) {
        cfgtipo(self, severidade)
    }
    pub fn cfgtipo_visual(&self, severidade: Severidade) -> bool {
        cfgtipo_visual(self, severidade)
    }
    pub fn cfgtipo_fala(&self, severidade: Severidade) -> bool {
        cfgtipo_fala(self, severidade)
    }
    pub fn gate_cfgtipo(&self, severidade: Severidade) -> (bool, bool) {
        cfgtipo(self, severidade)
    }
    pub fn aplicar_cfgtipo(&self, severidade: Severidade) -> (bool, bool) {
        cfgtipo(self, severidade)
    }
    pub fn permite_notificacao_visual_para(&self, severidade: Severidade) -> bool {
        cfgtipo_visual(self, severidade)
    }
    pub fn permite_resposta_falada_para(&self, severidade: Severidade) -> bool {
        cfgtipo_fala(self, severidade)
    }
    pub fn notificacao_visual_permitida(&self, severidade: Severidade) -> bool {
        cfgtipo_visual(self, severidade)
    }
    pub fn resposta_falada_permitida(&self, severidade: Severidade) -> bool {
        cfgtipo_fala(self, severidade)
    }
    pub fn debounce_efetivo_com(&self, servico_override: Option<u32>) -> u32 {
        resolver_debounce_override(self.debounce_segundos, servico_override)
    }
}

// ---------------------------------------------------------------------------
// Testes.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistencia::abrir_conexao_memoria;

    fn conn() -> Connection {
        abrir_conexao_memoria().expect("abrir banco em memória")
    }

    #[test]
    fn severidade_vem_do_banco() {
        let c = conn();
        let cfg = carregar_config_tipo_evento(&c, "queda_servico").expect("carregar");
        assert_eq!(cfg.severidade_padrao, Severidade::Relevante);
        assert_eq!(cfg.tipo_evento, "queda_servico");
        let cfg2 = config_tipo_evento(&c, "recuperacao_servico");
        assert_eq!(cfg2.severidade_padrao, Severidade::Informativo);
    }

    #[test]
    fn debounce_precedencia_override_vence() {
        let c = conn();
        // servico com override
        crate::persistencia::abrir_conexao_memoria().ok();
        c.execute(
            "INSERT INTO servicos_monitorados (id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, debounce_segundos, ativo, criado_em)
             VALUES (7, 'svc', 'processo', '{}', 60, 10, 999, 1, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        let eff = resolver_debounce_segundos(&c, 7, "queda_servico").unwrap();
        assert_eq!(eff, 999);
        // sem override (NULL) -> valor do tipo (300)
        c.execute(
            "INSERT INTO servicos_monitorados (id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, debounce_segundos, ativo, criado_em)
             VALUES (8, 'svc2', 'processo', '{}', 60, 10, NULL, 1, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        let eff2 = resolver_debounce_segundos(&c, 8, "queda_servico").unwrap();
        assert_eq!(eff2, 300);
    }

    #[test]
    fn flags_so_restringem() {
        let cfg = ConfigTipoEvento {
            tipo_evento: "recuperacao_servico".to_string(),
            severidade_padrao: Severidade::Informativo,
            debounce_segundos: 300,
            regra_contagem: "incrementa_unico".to_string(),
            permite_notificacao_visual: true,
            permite_resposta_falada: true,
            atualizado_em: "x".to_string(),
        };
        // Informativo: nem visual nem fala, mesmo com flags true.
        let (v, f) = cfgtipo(&cfg, Severidade::Informativo);
        assert!(!v);
        assert!(!f);
        assert!(!permite_resposta_falada(&cfg, Severidade::Informativo));
        // Relevante: visual pode, fala nunca.
        let cfg2 = ConfigTipoEvento {
            permite_resposta_falada: true,
            severidade_padrao: Severidade::Relevante,
            ..cfg.clone()
        };
        let (v2, f2) = cfgtipo(&cfg2, Severidade::Relevante);
        assert!(v2);
        assert!(!f2);
        // Crítico com flags false: bloqueado.
        let cfg3 = ConfigTipoEvento {
            permite_notificacao_visual: false,
            permite_resposta_falada: false,
            severidade_padrao: Severidade::Critico,
            ..cfg.clone()
        };
        let (v3, f3) = cfgtipo(&cfg3, Severidade::Critico);
        assert!(!v3);
        assert!(!f3);
    }
}
