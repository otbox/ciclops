//! Preferência global de voz (Requisito 13.4 / 15.5), persistida em `configuracoes`.
//!
//! Segue o padrão de [`ModoOperacaoMemoria`](crate::atencao::ModoOperacaoMemoria): o valor é lido
//! do SQLite no bootstrap, vive em memória num contêiner `Clone` compartilhado e pode ser alterado
//! em tempo de execução sem reiniciar o Núcleo.
//!
//! Este é o **único** gate global de fala. A Política_Atenção (nó `MARCAV`, seção 5.2) já aplica
//! o gate por tipo de Evento (`CFGTIPO`, Req 13.3) e o Modo_Operação (`MODOSUP`); a decisão de
//! entregar ou não a Resposta_Falada pertence ao Motor_Eventos e ao handler `falar_resposta`,
//! que consultam este valor antes de tocar na fila de TTS. A fila em si apenas entrega o texto
//! (seção 6.5) — nenhuma decisão é tomada dentro dela.
//!
//! A chave e a semântica de leitura/escrita seguem o padrão de `ipc::config_voz` (Task 4.10):
//! chave `voz_habilitada` em `configuracoes`, padrão desabilitada quando ausente/inválida
//! (recurso opcional, Req 13.4).

use rusqlite::Connection;
use std::sync::{Arc, RwLock};

/// Chave usada na tabela `configuracoes` para persistir a habilitação global de voz.
pub const CHAVE_VOZ_HABILITADA: &str = "voz_habilitada";

/// Padrão quando a chave está ausente ou inválida: voz desabilitada (recurso opcional, Req 13.4).
pub const VOZ_HABILITADA_PADRAO: bool = false;

/// Chaves alternativas consultadas na leitura (compatibilidade com possíveis semeaduras).
const CHAVES_ALTERNATIVAS: &[&str] = &[
    "voz_habilitada",
    "voz",
    "voz_ativa",
    "entrada_voz",
    "entrada_voz_habilitada",
];

fn parse_bool_valor(valor: &str) -> Option<bool> {
    if let Ok(b) = serde_json::from_str::<bool>(valor) {
        return Some(b);
    }
    if let Ok(n) = serde_json::from_str::<i64>(valor) {
        return Some(n != 0);
    }
    let limpo = valor.trim().trim_matches('"').trim();
    match limpo.to_lowercase().as_str() {
        "true" | "1" | "sim" | "yes" | "on" | "habilitada" | "habilitado" | "ativa" | "ativo" => {
            Some(true)
        }
        "false" | "0" | "nao" | "não" | "no" | "off" | "desabilitada" | "desabilitado"
        | "inativa" | "inativo" => Some(false),
        _ => None,
    }
}

/// Lê a habilitação global de voz de `configuracoes` (padrão desabilitada se ausente/inválida).
pub fn carregar_voz_habilitada(conn: &Connection) -> bool {
    for chave in CHAVES_ALTERNATIVAS {
        if let Ok(valor) = conn.query_row(
            "SELECT valor_json FROM configuracoes WHERE chave = ?1",
            [chave],
            |row| row.get::<_, String>(0),
        ) {
            if let Some(b) = parse_bool_valor(&valor) {
                return b;
            }
        }
    }
    VOZ_HABILITADA_PADRAO
}

/// Persiste a habilitação global de voz em `configuracoes` (upsert).
pub fn salvar_voz_habilitada(
    conn: &Connection,
    habilitada: bool,
) -> Result<(), rusqlite::Error> {
    let valor = serde_json::to_string(&habilitada).expect("bool é serializável como JSON");
    conn.execute(
        "INSERT INTO configuracoes (chave, valor_json) VALUES (?1, ?2)
         ON CONFLICT(chave) DO UPDATE SET valor_json = excluded.valor_json",
        rusqlite::params![CHAVE_VOZ_HABILITADA, valor],
    )?;
    Ok(())
}

/// Contêiner thread-safe para a habilitação global de voz (padrão desabilitada).
#[derive(Clone)]
pub struct VozHabilitadaMemoria {
    interno: Arc<RwLock<bool>>,
}

impl Default for VozHabilitadaMemoria {
    fn default() -> Self {
        Self::new()
    }
}

impl VozHabilitadaMemoria {
    pub fn new() -> Self {
        Self {
            interno: Arc::new(RwLock::new(VOZ_HABILITADA_PADRAO)),
        }
    }

    /// Bootstrap: lê a preferência de `configuracoes` (padrão desabilitada se ausente/inválida).
    pub fn bootstrap(conn: &Connection) -> Self {
        Self {
            interno: Arc::new(RwLock::new(carregar_voz_habilitada(conn))),
        }
    }

    /// Valor atual em memória.
    pub fn atual(&self) -> bool {
        *self.interno.read().unwrap()
    }

    /// Altera a preferência em memória, sem emitir nada por si só.
    pub fn definir(&self, habilitada: bool) {
        *self.interno.write().unwrap() = habilitada;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistencia::abrir_conexao_memoria;

    #[test]
    fn padrao_e_voz_desabilitada() {
        let conn = abrir_conexao_memoria().unwrap();
        assert_eq!(carregar_voz_habilitada(&conn), VOZ_HABILITADA_PADRAO);
        assert!(!VozHabilitadaMemoria::bootstrap(&conn).atual());
    }

    #[test]
    fn bootstrap_le_configuracoes_e_aceita_troca_em_runtime() {
        let conn = abrir_conexao_memoria().unwrap();
        salvar_voz_habilitada(&conn, false).unwrap();
        let voz = VozHabilitadaMemoria::bootstrap(&conn);
        assert!(!voz.atual());

        // Um clone compartilha o mesmo estado em memória entre subsistemas.
        let clone = voz.clone();
        clone.definir(true);
        assert!(voz.atual());
        assert!(
            !carregar_voz_habilitada(&conn),
            "definir() altera só a memória, não persiste sozinho"
        );
    }

    #[test]
    fn bootstrap_padrao_quando_valor_invalido() {
        let conn = abrir_conexao_memoria().unwrap();
        conn.execute(
            "INSERT INTO configuracoes (chave, valor_json) VALUES (?1, ?2)",
            rusqlite::params![CHAVE_VOZ_HABILITADA, "\"lixo\""],
        )
        .unwrap();
        assert_eq!(carregar_voz_habilitada(&conn), VOZ_HABILITADA_PADRAO);
    }

    #[test]
    fn salvar_voz_habilitada_faz_upsert() {
        let conn = abrir_conexao_memoria().unwrap();
        salvar_voz_habilitada(&conn, false).unwrap();
        salvar_voz_habilitada(&conn, true).unwrap();
        assert!(carregar_voz_habilitada(&conn));
        let total: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM configuracoes WHERE chave = ?1",
                [CHAVE_VOZ_HABILITADA],
                |linha| linha.get(0),
            )
            .unwrap();
        assert_eq!(total, 1);
    }
}
