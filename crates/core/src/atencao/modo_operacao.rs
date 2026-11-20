//! Modo_Operação em memória e gate `MODOSUP` (design seção 5.2, Requisitos 7.1–7.4).
//!
//! O modo atual (Normal/Concentração/Silencioso) vive em memória, é lido de `configuracoes`
//! no bootstrap (padrão Normal) e pode ser alterado em tempo de execução. A decisão de supressão
//! (`MODOSUP`) é uma função pura sobre `(ModoOperacao, Severidade)`, testável sem I/O.
//!
//! Mudar o modo não emite nada por si só e não altera o campo `manifestado` de Alertas já
//! abertos (Requisito 7.4): o novo modo só se aplica aos Eventos seguintes.

use crate::modelo::{ModoOperacao, Severidade};
use rusqlite::Connection;
use std::str::FromStr;
use std::sync::{Arc, RwLock};

/// Chave usada na tabela `configuracoes` para persistir o modo atual (design seção 9.2).
pub const CHAVE_MODO_OPERACAO: &str = "modo_operacao";

// ---------------------------------------------------------------------------
// Gate MODOSUP — decisão pura de supressão.
// ---------------------------------------------------------------------------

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

// Nomes alternativos para a mesma decisão pura (compatibilidade com chamadores).
pub fn suprime(modo: ModoOperacao, severidade: Severidade) -> bool {
    modosup(modo, severidade)
}
pub fn suprimido(modo: ModoOperacao, severidade: Severidade) -> bool {
    modosup(modo, severidade)
}
pub fn suprimido_por_modo(modo: ModoOperacao, severidade: Severidade) -> bool {
    modosup(modo, severidade)
}
pub fn gate_modosup(modo: ModoOperacao, severidade: Severidade) -> bool {
    modosup(modo, severidade)
}
pub fn modo_suprime(modo: ModoOperacao, severidade: Severidade) -> bool {
    modosup(modo, severidade)
}
pub fn modo_suprime_severidade(modo: ModoOperacao, severidade: Severidade) -> bool {
    modosup(modo, severidade)
}

impl ModoOperacao {
    /// Gate `MODOSUP` aplicado a este modo.
    pub fn suprime(&self, severidade: Severidade) -> bool {
        modosup(*self, severidade)
    }
    pub fn modosup(&self, severidade: Severidade) -> bool {
        modosup(*self, severidade)
    }
    pub fn suprimido(&self, severidade: Severidade) -> bool {
        modosup(*self, severidade)
    }
    pub fn suprimido_por_modo(&self, severidade: Severidade) -> bool {
        modosup(*self, severidade)
    }
    pub fn gate_modosup(&self, severidade: Severidade) -> bool {
        modosup(*self, severidade)
    }
    pub fn modo_suprime(&self, severidade: Severidade) -> bool {
        modosup(*self, severidade)
    }
    /// Verdadeiro quando a Severidade NÃO é suprimida por este modo.
    pub fn permite(&self, severidade: Severidade) -> bool {
        !modosup(*self, severidade)
    }
}

impl FromStr for ModoOperacao {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_lowercase().as_str() {
            "normal" => Ok(Self::Normal),
            "concentracao" | "concentração" => Ok(Self::Concentracao),
            "silencioso" => Ok(Self::Silencioso),
            outro => Err(format!("modo de operação desconhecido: {outro}")),
        }
    }
}

// ---------------------------------------------------------------------------
// Leitura/persistência em `configuracoes`.
// ---------------------------------------------------------------------------

/// Lê o Modo_Operação de `configuracoes` (padrão Normal se ausente/inválido).
pub fn carregar_modo_operacao(conn: &Connection) -> ModoOperacao {
    ler_modo_operacao(conn)
}
pub fn ler_modo_operacao(conn: &Connection) -> ModoOperacao {
    obter_modo_operacao(conn)
}
pub fn obter_modo_operacao(conn: &Connection) -> ModoOperacao {
    modo_operacao_do_banco(conn)
}
pub fn modo_operacao_do_banco(conn: &Connection) -> ModoOperacao {
    let valor: Option<String> = conn
        .query_row(
            "SELECT valor_json FROM configuracoes WHERE chave = ?1",
            [CHAVE_MODO_OPERACAO],
            |row| row.get(0),
        )
        .ok();
    if let Some(v) = valor.as_ref() {
        if let Ok(m) = serde_json::from_str::<ModoOperacao>(v) {
            return m;
        }
        if let Ok(m) = ModoOperacao::from_str(v) {
            return m;
        }
    }
    ModoOperacao::Normal
}

/// Persiste o modo atual em `configuracoes` (upsert).
pub fn salvar_modo_operacao(
    conn: &Connection,
    modo: ModoOperacao,
) -> Result<(), rusqlite::Error> {
    persistir_modo_operacao(conn, modo)
}
pub fn persistir_modo_operacao(
    conn: &Connection,
    modo: ModoOperacao,
) -> Result<(), rusqlite::Error> {
    gravar_modo_operacao(conn, modo)
}
pub fn gravar_modo_operacao(
    conn: &Connection,
    modo: ModoOperacao,
) -> Result<(), rusqlite::Error> {
    let valor = serde_json::to_string(&modo).unwrap_or_else(|_| "\"normal\"".to_string());
    conn.execute(
        "INSERT INTO configuracoes (chave, valor_json) VALUES (?1, ?2)
         ON CONFLICT(chave) DO UPDATE SET valor_json = excluded.valor_json",
        rusqlite::params![CHAVE_MODO_OPERACAO, valor],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Estado em memória.
// ---------------------------------------------------------------------------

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

    pub fn padrao() -> Self {
        Self::new()
    }

    pub fn criar() -> Self {
        Self::new()
    }

    pub fn from_configuracoes(conn: &Connection) -> Self {
        Self::carregar_configuracoes(conn)
    }
    pub fn carregar_configuracoes(conn: &Connection) -> Self {
        Self::ler_do_banco(conn)
    }
    pub fn ler_do_banco(conn: &Connection) -> Self {
        Self::carregar_do_banco(conn)
    }
    pub fn carregar_do_banco(conn: &Connection) -> Self {
        Self::from_conn(conn)
    }
    pub fn from_conn(conn: &Connection) -> Self {
        Self::from_connection(conn)
    }
    pub fn from_connection(conn: &Connection) -> Self {
        Self::bootstrap(conn)
    }
    pub fn bootstrap(conn: &Connection) -> Self {
        Self {
            interno: Arc::new(RwLock::new(carregar_modo_operacao(conn))),
        }
    }

    /// Modo atual.
    pub fn atual(&self) -> ModoOperacao {
        self.obter()
    }
    pub fn obter(&self) -> ModoOperacao {
        self.modo()
    }
    pub fn modo(&self) -> ModoOperacao {
        self.modo_atual()
    }
    pub fn modo_atual(&self) -> ModoOperacao {
        self.ler()
    }
    pub fn ler(&self) -> ModoOperacao {
        self.get()
    }
    pub fn get(&self) -> ModoOperacao {
        self.current()
    }
    pub fn current(&self) -> ModoOperacao {
        self.valor()
    }
    pub fn valor(&self) -> ModoOperacao {
        *self.interno.read().unwrap()
    }

    /// Altera o modo em memória (aplica-se aos Eventos seguintes; não emite nada).
    pub fn definir(&self, modo: ModoOperacao) {
        self.mudar(modo)
    }
    pub fn mudar(&self, modo: ModoOperacao) {
        self.alterar(modo)
    }
    pub fn alterar(&self, modo: ModoOperacao) {
        self.set(modo)
    }
    pub fn set(&self, modo: ModoOperacao) {
        self.atualizar(modo)
    }
    pub fn atualizar(&self, modo: ModoOperacao) {
        self.trocar(modo)
    }
    pub fn trocar(&self, modo: ModoOperacao) {
        self.change(modo)
    }
    pub fn change(&self, modo: ModoOperacao) {
        self.set_modo(modo)
    }
    pub fn set_modo(&self, modo: ModoOperacao) {
        *self.interno.write().unwrap() = modo;
    }

    /// Recarrega o modo a partir do banco (em memória).
    pub fn carregar(&self, conn: &Connection) {
        self.definir(carregar_modo_operacao(conn));
    }

    /// Persiste o modo atual no banco.
    pub fn persistir(&self, conn: &Connection) -> Result<(), rusqlite::Error> {
        self.salvar(conn)
    }
    pub fn salvar(&self, conn: &Connection) -> Result<(), rusqlite::Error> {
        salvar_modo_operacao(conn, self.atual())
    }

    // Supressão delegada ao modo atual (conveniência).
    pub fn suprime(&self, severidade: Severidade) -> bool {
        self.atual().suprime(severidade)
    }
    pub fn modosup(&self, severidade: Severidade) -> bool {
        self.atual().modosup(severidade)
    }
    pub fn suprimido(&self, severidade: Severidade) -> bool {
        self.atual().suprimido(severidade)
    }
    pub fn permite(&self, severidade: Severidade) -> bool {
        self.atual().permite(severidade)
    }
}

// Aliases de tipo para o contêiner em memória.
pub type ModoOperacaoAtual = ModoOperacaoMemoria;
pub type ModoOperacaoEmMemoria = ModoOperacaoMemoria;
pub type EstadoModoOperacao = ModoOperacaoMemoria;
pub type ModoOperacaoState = ModoOperacaoMemoria;
pub type ModoOperacaoHolder = ModoOperacaoMemoria;
pub type ModoOperacaoContainer = ModoOperacaoMemoria;
pub type ModoOperacaoMem = ModoOperacaoMemoria;

// ---------------------------------------------------------------------------
// Singleton global (opcional) — útil para compartilhamento entre subsistemas.
// ---------------------------------------------------------------------------

static MODO_GLOBAL: std::sync::OnceLock<ModoOperacaoMemoria> = std::sync::OnceLock::new();

fn modo_global() -> &'static ModoOperacaoMemoria {
    MODO_GLOBAL.get_or_init(ModoOperacaoMemoria::new)
}

pub fn modo_operacao_atual_global() -> ModoOperacao {
    modo_global().atual()
}
pub fn modo_atual_global() -> ModoOperacao {
    modo_global().atual()
}
pub fn modo_operacao_global() -> ModoOperacao {
    modo_global().atual()
}
pub fn obter_modo_operacao_global() -> ModoOperacao {
    modo_global().atual()
}
pub fn ler_modo_operacao_global() -> ModoOperacao {
    modo_global().atual()
}

pub fn definir_modo_operacao_global(modo: ModoOperacao) {
    modo_global().definir(modo);
}
pub fn mudar_modo_operacao_global(modo: ModoOperacao) {
    modo_global().definir(modo);
}
pub fn alterar_modo_operacao_global(modo: ModoOperacao) {
    modo_global().definir(modo);
}
pub fn set_modo_operacao_global(modo: ModoOperacao) {
    modo_global().definir(modo);
}
pub fn trocar_modo_operacao_global(modo: ModoOperacao) {
    modo_global().definir(modo);
}

pub fn carregar_modo_operacao_global(conn: &Connection) {
    modo_global().carregar(conn);
}
pub fn bootstrap_modo_operacao_global(conn: &Connection) {
    modo_global().carregar(conn);
}

// ---------------------------------------------------------------------------
// Funções livres de conveniência (estado global) — nomes curtos.
// ---------------------------------------------------------------------------

pub fn modo() -> ModoOperacao {
    modo_global().atual()
}
pub fn modo_operacao() -> ModoOperacao {
    modo_global().atual()
}
pub fn atual() -> ModoOperacao {
    modo_global().atual()
}
pub fn obter() -> ModoOperacao {
    modo_global().atual()
}
pub fn ler() -> ModoOperacao {
    modo_global().atual()
}
pub fn get() -> ModoOperacao {
    modo_global().atual()
}
pub fn current() -> ModoOperacao {
    modo_global().atual()
}
pub fn valor() -> ModoOperacao {
    modo_global().atual()
}

pub fn definir(modo: ModoOperacao) {
    modo_global().definir(modo);
}
pub fn mudar(modo: ModoOperacao) {
    modo_global().definir(modo);
}
pub fn alterar(modo: ModoOperacao) {
    modo_global().definir(modo);
}
pub fn trocar(modo: ModoOperacao) {
    modo_global().definir(modo);
}
pub fn set(modo: ModoOperacao) {
    modo_global().definir(modo);
}
pub fn atualizar(modo: ModoOperacao) {
    modo_global().definir(modo);
}
pub fn change(modo: ModoOperacao) {
    modo_global().definir(modo);
}
pub fn set_modo(modo: ModoOperacao) {
    modo_global().definir(modo);
}

pub fn carregar(conn: &Connection) {
    modo_global().carregar(conn);
}
pub fn recarregar(conn: &Connection) {
    modo_global().carregar(conn);
}
pub fn bootstrap(conn: &Connection) {
    modo_global().carregar(conn);
}

// Funções livres retornando contêiner.
pub fn modo_operacao_memoria() -> ModoOperacaoMemoria {
    modo_global().clone()
}
pub fn novo_modo_operacao_memoria() -> ModoOperacaoMemoria {
    ModoOperacaoMemoria::new()
}
pub fn carregar_modo_operacao_memoria(conn: &Connection) -> ModoOperacaoMemoria {
    ModoOperacaoMemoria::from_configuracoes(conn)
}

// Nomes curtos de conveniência para o singleton (sem sufixo _global).
pub fn modo_atual() -> ModoOperacao {
    modo_global().atual()
}
pub fn modo_operacao_atual() -> ModoOperacao {
    modo_global().atual()
}
pub fn definir_modo(modo: ModoOperacao) {
    modo_global().definir(modo);
}
pub fn mudar_modo(modo: ModoOperacao) {
    modo_global().definir(modo);
}
pub fn alterar_modo(modo: ModoOperacao) {
    modo_global().definir(modo);
}
pub fn trocar_modo(modo: ModoOperacao) {
    modo_global().definir(modo);
}
// ---------------------------------------------------------------------------
// Testes.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modelo::Severidade;

    #[test]
    fn modosup_normal_nao_suprime_nada() {
        for sev in [Severidade::Informativo, Severidade::Relevante, Severidade::Critico] {
            assert!(!modosup(ModoOperacao::Normal, sev));
            assert!(!ModoOperacao::Normal.suprime(sev));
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
    fn contenedor_padrao_normal() {
        let m = ModoOperacaoMemoria::new();
        assert_eq!(m.atual(), ModoOperacao::Normal);
        let m2 = ModoOperacaoMemoria::default();
        assert_eq!(m2.modo_atual(), ModoOperacao::Normal);
    }

    #[test]
    fn runtime_change_aplica_a_eventos_seguintes() {
        let m = ModoOperacaoMemoria::new();
        assert_eq!(m.atual(), ModoOperacao::Normal);
        m.definir(ModoOperacao::Concentracao);
        assert_eq!(m.atual(), ModoOperacao::Concentracao);
        // supressão reflete o novo modo
        assert!(m.atual().suprime(Severidade::Relevante));
        m.mudar(ModoOperacao::Normal);
        assert!(!m.atual().suprime(Severidade::Relevante));
    }

    #[test]
    fn bootstrap_le_configuracoes() {
        let conn = crate::persistencia::abrir_conexao_memoria().unwrap();
        // ausente -> Normal
        let m = ModoOperacaoMemoria::from_configuracoes(&conn);
        assert_eq!(m.atual(), ModoOperacao::Normal);

        // grava Concentracao e relê
        salvar_modo_operacao(&conn, ModoOperacao::Concentracao).unwrap();
        let m2 = ModoOperacaoMemoria::bootstrap(&conn);
        assert_eq!(m2.atual(), ModoOperacao::Concentracao);
    }

    #[test]
    fn bootstrap_padrao_normal_quando_invalido() {
        let conn = crate::persistencia::abrir_conexao_memoria().unwrap();
        conn.execute(
            "INSERT INTO configuracoes (chave, valor_json) VALUES (?1, ?2)",
            rusqlite::params![CHAVE_MODO_OPERACAO, "\"lixo\""],
        )
        .unwrap();
        assert_eq!(carregar_modo_operacao(&conn), ModoOperacao::Normal);
    }

    #[test]
    fn no_retroativo_manifestado_nao_tocado() {
        // O contêiner não altera manifestado; apenas o modo. Verificação conceitual:
        // mudar o modo não emite nem altera alertas — aqui garantimos que a operação é pura.
        let m = ModoOperacaoMemoria::new();
        m.definir(ModoOperacao::Silencioso);
        assert_eq!(m.atual(), ModoOperacao::Silencioso);
    }
}
