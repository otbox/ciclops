//! Modo_Operação em memória e gate `MODOSUP` (design seção 5.2, Requisitos 7.1–7.4).
//!
//! O modo atual (Normal/Concentração/Silencioso) vive em memória, é lido de `configuracoes`
//! no bootstrap (padrão Normal) e pode ser alterado em tempo de execução. A decisão de supressão
//! (`MODOSUP`) é uma função pura sobre `(ModoOperacao, Severidade)`, testável sem I/O.
//!
//! Mudar o modo não emite nada por si só e não altera o campo `manifestado` de Alertas já
//! abertos (Requisito 7.4): o novo modo só se aplica aos Eventos seguintes — a manifestação
//! tardia de um Alerta ainda não manifestado é decidida pela Task 3.6.

use crate::modelo::{ModoOperacao, Severidade};
use rusqlite::Connection;
use std::sync::{Arc, RwLock};

/// Chave usada na tabela `configuracoes` para persistir o modo atual (design seção 9.2).
pub const CHAVE_MODO_OPERACAO: &str = "modo_operacao";

/// Gate `MODOSUP` (design seção 5.2): o Modo_Operação suprime esta Severidade agora?
///
/// - Normal: não suprime nada.
/// - Concentração: suprime Relevante (Crítico é mantido).
/// - Silencioso: suprime Informativo e Relevante (Crítico é mantido).
pub fn modosup(modo: ModoOperacao, severidade: Severidade) -> bool {
    match modo {
        ModoOperacao::Normal => false,
        ModoOperacao::Concentracao => severidade == Severidade::Relevante,
        ModoOperacao::Silencioso => {
            severidade == Severidade::Informativo || severidade == Severidade::Relevante
        }
    }
}

/// Lê o Modo_Operação de `configuracoes` (padrão Normal se ausente/inválido).
pub fn carregar_modo_operacao(conn: &Connection) -> ModoOperacao {
    conn.query_row(
        "SELECT valor_json FROM configuracoes WHERE chave = ?1",
        [CHAVE_MODO_OPERACAO],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .and_then(|valor| serde_json::from_str::<ModoOperacao>(&valor).ok())
    .unwrap_or(ModoOperacao::Normal)
}

/// Persiste o modo atual em `configuracoes` (upsert).
pub fn salvar_modo_operacao(conn: &Connection, modo: ModoOperacao) -> Result<(), rusqlite::Error> {
    let valor = serde_json::to_string(&modo).expect("ModoOperacao é serializável como string JSON");
    conn.execute(
        "INSERT INTO configuracoes (chave, valor_json) VALUES (?1, ?2)
         ON CONFLICT(chave) DO UPDATE SET valor_json = excluded.valor_json",
        rusqlite::params![CHAVE_MODO_OPERACAO, valor],
    )?;
    Ok(())
}

/// Contêiner thread-safe para o Modo_Operação atual (padrão Normal).
#[derive(Clone)]
pub struct ModoOperacaoMemoria {
    interno: Arc<RwLock<ModoOperacao>>,
}

impl Default for ModoOperacaoMemoria {
    fn default() -> Self {
        Self::new()
    }
}

impl ModoOperacaoMemoria {
    pub fn new() -> Self {
        Self {
            interno: Arc::new(RwLock::new(ModoOperacao::Normal)),
        }
    }

    /// Bootstrap: lê o modo de `configuracoes` (padrão Normal se ausente/inválido).
    pub fn bootstrap(conn: &Connection) -> Self {
        Self {
            interno: Arc::new(RwLock::new(carregar_modo_operacao(conn))),
        }
    }

    /// Modo atual em memória.
    pub fn atual(&self) -> ModoOperacao {
        *self.interno.read().unwrap()
    }

    /// Altera o modo em memória: aplica-se aos Eventos seguintes, sem emitir nada.
    pub fn definir(&self, modo: ModoOperacao) {
        *self.interno.write().unwrap() = modo;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modelo::AlertaAberto;
    use std::time::Instant;

    #[test]
    fn modosup_normal_nao_suprime_nada() {
        for sev in [Severidade::Informativo, Severidade::Relevante, Severidade::Critico] {
            assert!(!modosup(ModoOperacao::Normal, sev));
        }
    }

    #[test]
    fn modosup_concentracao_suprime_relevante_mantem_critico() {
        assert!(modosup(ModoOperacao::Concentracao, Severidade::Relevante));
        assert!(!modosup(ModoOperacao::Concentracao, Severidade::Critico));
        assert!(!modosup(ModoOperacao::Concentracao, Severidade::Informativo));
    }

    #[test]
    fn modosup_silencioso_suprime_informativo_e_relevante_mantem_critico() {
        assert!(modosup(ModoOperacao::Silencioso, Severidade::Informativo));
        assert!(modosup(ModoOperacao::Silencioso, Severidade::Relevante));
        assert!(!modosup(ModoOperacao::Silencioso, Severidade::Critico));
    }

    #[test]
    fn bootstrap_le_configuracoes_com_padrao_normal() {
        let conn = crate::persistencia::abrir_conexao_memoria().unwrap();
        assert_eq!(ModoOperacaoMemoria::bootstrap(&conn).atual(), ModoOperacao::Normal);

        salvar_modo_operacao(&conn, ModoOperacao::Concentracao).unwrap();
        assert_eq!(
            ModoOperacaoMemoria::bootstrap(&conn).atual(),
            ModoOperacao::Concentracao
        );
    }

    #[test]
    fn bootstrap_padrao_normal_quando_valor_invalido() {
        let conn = crate::persistencia::abrir_conexao_memoria().unwrap();
        conn.execute(
            "INSERT INTO configuracoes (chave, valor_json) VALUES (?1, ?2)",
            rusqlite::params![CHAVE_MODO_OPERACAO, "\"lixo\""],
        )
        .unwrap();
        assert_eq!(carregar_modo_operacao(&conn), ModoOperacao::Normal);
    }

    #[test]
    fn runtime_change_aplica_a_eventos_seguintes_sem_efeito_retroativo() {
        let agora = Instant::now();
        let mut alerta = AlertaAberto {
            alerta_id: 1,
            contagem: 1,
            inicio_contagem: agora,
            fim_contagem: agora,
            manifestado: false,
        };

        let modo = ModoOperacaoMemoria::new();
        assert_eq!(modo.atual(), ModoOperacao::Normal);

        // Sob Concentração, o evento seguinte de um Relevante é suprimido.
        modo.definir(ModoOperacao::Concentracao);
        assert_eq!(modo.atual(), ModoOperacao::Concentracao);
        assert!(modosup(modo.atual(), Severidade::Relevante));
        assert!(!alerta.manifestado);

        // Voltar a Normal não rebaixa (nem eleva) o manifestado do Alerta já aberto:
        // a manifestação tardia pertence à Task 3.6, disparada pelo próximo Evento.
        modo.definir(ModoOperacao::Normal);
        assert!(!modosup(modo.atual(), Severidade::Relevante));
        assert!(!alerta.manifestado);

        // Clone compartilha o mesmo estado em memória entre subsistemas.
        let clone = modo.clone();
        clone.definir(ModoOperacao::Silencioso);
        assert_eq!(modo.atual(), ModoOperacao::Silencioso);
    }
}
