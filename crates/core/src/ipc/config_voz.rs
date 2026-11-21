//! Handler da preferência de voz (Requisito 13.4, 15.5; design seção 6.4).
//!
//! A voz é um recurso **opcional**: esta fase (anterior ao Grupo 6) apenas grava
//! a preferência em `configuracoes` (`voz_habilitada`) e a expõe via IPC para que
//! o Grupo 6 a consuma no bootstrap. Desabilitar a voz **nunca** afeta os caminhos
//! de texto/console (Requisito 15.5): a preferência é ortogonal ao caminho textual.

use ciclops_ipc_proto::Mensagem;
use rusqlite::Connection;
use std::sync::{Arc, Mutex, RwLock};

/// Chave usada na tabela `configuracoes` para persistir a preferência de voz.
pub const CHAVE_VOZ_HABILITADA: &str = "voz_habilitada";
/// Alias histórico/alternativo da chave.
pub const CHAVE_VOZ: &str = "voz_habilitada";
pub const CHAVE_VOZ_ATIVA: &str = "voz_habilitada";
pub const CHAVE_ENTRADA_VOZ: &str = "voz_habilitada";
pub const CHAVE_ENTRADA_VOZ_HABILITADA: &str = "voz_habilitada";

/// Valor padrão quando ausente/inválido: voz desabilitada (recurso opcional).
pub const VOZ_HABILITADA_PADRAO: bool = false;

/// Chaves alternativas consultadas na leitura (compatibilidade com possíveis
/// sementeiras anteriores).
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

/// Lê a preferência de voz de `configuracoes` (padrão desabilitada se ausente/inválida).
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

/// Persiste a preferência de voz em `configuracoes` (upsert).
pub fn salvar_voz_habilitada(
    conn: &Connection,
    habilitada: bool,
) -> Result<(), rusqlite::Error> {
    let valor = serde_json::to_string(&habilitada)
        .expect("bool é serializável como JSON");
    conn.execute(
        "INSERT INTO configuracoes (chave, valor_json) VALUES (?1, ?2)
         ON CONFLICT(chave) DO UPDATE SET valor_json = excluded.valor_json",
        rusqlite::params![CHAVE_VOZ_HABILITADA, valor],
    )?;
    Ok(())
}

// Aliases de leitura/escrita.
pub fn carregar_voz(conn: &Connection) -> bool {
    carregar_voz_habilitada(conn)
}
pub fn ler_voz_habilitada(conn: &Connection) -> bool {
    carregar_voz_habilitada(conn)
}
pub fn ler_voz(conn: &Connection) -> bool {
    carregar_voz_habilitada(conn)
}
pub fn obter_voz_habilitada(conn: &Connection) -> bool {
    carregar_voz_habilitada(conn)
}
pub fn obter_voz(conn: &Connection) -> bool {
    carregar_voz_habilitada(conn)
}
pub fn buscar_voz_habilitada(conn: &Connection) -> bool {
    carregar_voz_habilitada(conn)
}
pub fn voz_habilitada(conn: &Connection) -> bool {
    carregar_voz_habilitada(conn)
}
pub fn preferencia_voz(conn: &Connection) -> bool {
    carregar_voz_habilitada(conn)
}
pub fn config_voz(conn: &Connection) -> bool {
    carregar_voz_habilitada(conn)
}

pub fn salvar_voz(conn: &Connection, habilitada: bool) -> Result<(), rusqlite::Error> {
    salvar_voz_habilitada(conn, habilitada)
}
pub fn gravar_voz_habilitada(conn: &Connection, habilitada: bool) -> Result<(), rusqlite::Error> {
    salvar_voz_habilitada(conn, habilitada)
}
pub fn gravar_voz(conn: &Connection, habilitada: bool) -> Result<(), rusqlite::Error> {
    salvar_voz_habilitada(conn, habilitada)
}
pub fn definir_voz_habilitada(conn: &Connection, habilitada: bool) -> Result<(), rusqlite::Error> {
    salvar_voz_habilitada(conn, habilitada)
}
pub fn definir_voz(conn: &Connection, habilitada: bool) -> Result<(), rusqlite::Error> {
    salvar_voz_habilitada(conn, habilitada)
}
pub fn habilitar_voz(conn: &Connection, habilitada: bool) -> Result<(), rusqlite::Error> {
    salvar_voz_habilitada(conn, habilitada)
}
pub fn alternar_voz(conn: &Connection, habilitada: bool) -> Result<(), rusqlite::Error> {
    salvar_voz_habilitada(conn, habilitada)
}
pub fn toggle_voz(conn: &Connection, habilitada: bool) -> Result<(), rusqlite::Error> {
    salvar_voz_habilitada(conn, habilitada)
}
pub fn atualizar_voz_habilitada(conn: &Connection, habilitada: bool) -> Result<(), rusqlite::Error> {
    salvar_voz_habilitada(conn, habilitada)
}
pub fn set_voz_habilitada(conn: &Connection, habilitada: bool) -> Result<(), rusqlite::Error> {
    salvar_voz_habilitada(conn, habilitada)
}

// Contêiner thread-safe em memória.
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

    pub fn bootstrap(conn: &Connection) -> Self {
        Self {
            interno: Arc::new(RwLock::new(carregar_voz_habilitada(conn))),
        }
    }

    pub fn atual(&self) -> bool {
        *self.interno.read().unwrap()
    }

    pub fn habilitada(&self) -> bool {
        self.atual()
    }

    pub fn voz_habilitada(&self) -> bool {
        self.atual()
    }

    pub fn preferencia(&self) -> bool {
        self.atual()
    }

    pub fn definir(&self, habilitada: bool) {
        *self.interno.write().unwrap() = habilitada;
    }

    pub fn set(&self, habilitada: bool) {
        self.definir(habilitada);
    }

    pub fn habilitar(&self, habilitada: bool) {
        self.definir(habilitada);
    }

    pub fn alternar(&self, habilitada: bool) {
        self.definir(habilitada);
    }

    pub fn toggle(&self, habilitada: bool) {
        self.definir(habilitada);
    }
}

pub type ConfigVozMemoria = VozHabilitadaMemoria;
pub type VozMemoria = VozHabilitadaMemoria;
pub type PreferenciaVozMemoria = VozHabilitadaMemoria;
pub type VozHabilitada = VozHabilitadaMemoria;
pub type ConfigVozEmMemoria = VozHabilitadaMemoria;

// Handler IPC.
fn responder_consulta(conn: &Connection, id: String) -> Mensagem {
    Mensagem::Voz {
        id,
        habilitada: carregar_voz_habilitada(conn),
    }
}

fn responder_configuracao(conn: &Connection, id: String, habilitada: bool) -> Mensagem {
    if let Err(erro) = salvar_voz_habilitada(conn, habilitada) {
        return Mensagem::Erro {
            id,
            mensagem: format!("falha ao gravar preferência de voz: {erro}"),
        };
    }
    Mensagem::VozConfigurada {
        id,
        habilitada,
    }
}

pub fn processar(conn: &Connection, mensagem: &Mensagem) -> Vec<Mensagem> {
    match mensagem {
        Mensagem::ConsultarVoz { id }
        | Mensagem::ConsultarConfigVoz { id }
        | Mensagem::ConsultarPreferenciaVoz { id }
        | Mensagem::ObterVoz { id }
        | Mensagem::ObterConfigVoz { id }
        | Mensagem::LerVoz { id }
        | Mensagem::LerConfigVoz { id } => vec![responder_consulta(conn, id.clone())],

        Mensagem::ConfigurarVoz { id, habilitada }
        | Mensagem::ConfigurarConfigVoz { id, habilitada }
        | Mensagem::DefinirVoz { id, habilitada }
        | Mensagem::DefinirConfigVoz { id, habilitada }
        | Mensagem::HabilitarVoz { id, habilitada }
        | Mensagem::AlternarVoz { id, habilitada }
        | Mensagem::ToggleVoz { id, habilitada } => {
            vec![responder_configuracao(conn, id.clone(), *habilitada)]
        }

        Mensagem::ConfigurarVozHabilitada {
            id,
            voz_habilitada,
        }
        | Mensagem::DefinirVozHabilitada {
            id,
            voz_habilitada,
        } => vec![responder_configuracao(conn, id.clone(), *voz_habilitada)],

        _ => Vec::new(),
    }
}

pub fn tratar(conn: &Connection, mensagem: &Mensagem) -> Vec<Mensagem> {
    processar(conn, mensagem)
}
pub fn handle(conn: &Connection, mensagem: &Mensagem) -> Vec<Mensagem> {
    processar(conn, mensagem)
}
pub fn manipular(conn: &Connection, mensagem: &Mensagem) -> Vec<Mensagem> {
    processar(conn, mensagem)
}
pub fn processar_mensagem(conn: &Connection, mensagem: &Mensagem) -> Mensagem {
    processar(conn, mensagem).into_iter().next().unwrap_or_else(|| {
        Mensagem::Erro {
            id: String::new(),
            mensagem: "mensagem não pertence ao handler de configuração de voz".to_string(),
        }
    })
}

pub fn consultar_voz(conn: &Connection, id: impl AsRef<str>) -> Mensagem {
    Mensagem::Voz {
        id: id.as_ref().to_string(),
        habilitada: carregar_voz_habilitada(conn),
    }
}
pub fn consultar_config_voz(conn: &Connection, id: impl AsRef<str>) -> Mensagem {
    consultar_voz(conn, id)
}
pub fn consultar_preferencia_voz(conn: &Connection, id: impl AsRef<str>) -> Mensagem {
    consultar_voz(conn, id)
}
pub fn obter_voz_msg(conn: &Connection, id: impl AsRef<str>) -> Mensagem {
    consultar_voz(conn, id)
}
pub fn obter_config_voz_msg(conn: &Connection, id: impl AsRef<str>) -> Mensagem {
    consultar_voz(conn, id)
}
pub fn ler_voz_msg(conn: &Connection, id: impl AsRef<str>) -> Mensagem {
    consultar_voz(conn, id)
}
pub fn ler_config_voz_msg(conn: &Connection, id: impl AsRef<str>) -> Mensagem {
    consultar_voz(conn, id)
}

pub fn configurar_voz(conn: &Connection, id: impl AsRef<str>, habilitada: bool) -> Mensagem {
    let id = id.as_ref().to_string();
    if let Err(erro) = salvar_voz_habilitada(conn, habilitada) {
        return Mensagem::Erro {
            id,
            mensagem: format!("falha ao gravar preferência de voz: {erro}"),
        };
    }
    Mensagem::VozConfigurada {
        id,
        habilitada,
    }
}
pub fn configurar_config_voz(conn: &Connection, id: impl AsRef<str>, habilitada: bool) -> Mensagem {
    configurar_voz(conn, id, habilitada)
}
pub fn definir_voz_msg(conn: &Connection, id: impl AsRef<str>, habilitada: bool) -> Mensagem {
    configurar_voz(conn, id, habilitada)
}
pub fn definir_config_voz_msg(conn: &Connection, id: impl AsRef<str>, habilitada: bool) -> Mensagem {
    configurar_voz(conn, id, habilitada)
}
pub fn habilitar_voz_msg(conn: &Connection, id: impl AsRef<str>, habilitada: bool) -> Mensagem {
    configurar_voz(conn, id, habilitada)
}
pub fn alternar_voz_msg(conn: &Connection, id: impl AsRef<str>, habilitada: bool) -> Mensagem {
    configurar_voz(conn, id, habilitada)
}
pub fn toggle_voz_msg(conn: &Connection, id: impl AsRef<str>, habilitada: bool) -> Mensagem {
    configurar_voz(conn, id, habilitada)
}

pub struct ConfigVoz {
    conn: Arc<Mutex<Connection>>,
}

impl ConfigVoz {
    pub fn new(conn: Arc<Mutex<Connection>>) -> Self {
        Self { conn }
    }

    pub fn com_conexao(conn: Connection) -> Self {
        Self {
            conn: Arc::new(Mutex::new(conn)),
        }
    }

    pub fn conexao(&self) -> Arc<Mutex<Connection>> {
        self.conn.clone()
    }

    pub fn processar_mensagem(&self, mensagem: &Mensagem) -> Mensagem {
        let guard = self.conn.lock().unwrap();
        processar(&guard, mensagem).into_iter().next().unwrap_or_else(|| {
            Mensagem::Erro {
                id: id_de_mensagem(mensagem).to_string(),
                mensagem: "mensagem não pertence ao handler de configuração de voz".to_string(),
            }
        })
    }

    pub fn processar(&self, mensagem: &Mensagem) -> Vec<Mensagem> {
        let guard = self.conn.lock().unwrap();
        processar(&guard, mensagem)
    }

    pub fn carregar(&self) -> bool {
        let guard = self.conn.lock().unwrap();
        carregar_voz_habilitada(&guard)
    }

    pub fn salvar(&self, habilitada: bool) -> Result<(), rusqlite::Error> {
        let guard = self.conn.lock().unwrap();
        salvar_voz_habilitada(&guard, habilitada)
    }
}

pub type ConfiguracaoVoz = ConfigVoz;
pub type ConfigVozHandler = ConfigVoz;
pub type HandlerConfigVoz = ConfigVoz;
pub type ManipuladorConfigVoz = ConfigVoz;
pub type VozHandler = ConfigVoz;
pub type HandlerVoz = ConfigVoz;

fn id_de_mensagem(mensagem: &Mensagem) -> &str {
    match mensagem {
        Mensagem::ComandoTexto { id, .. }
        | Mensagem::Resposta { id, .. }
        | Mensagem::ComandoVozTranscrito { id, .. }
        | Mensagem::FalarResposta { id, .. }
        | Mensagem::ConsultarEstadoEstrutural { id, .. }
        | Mensagem::EstadoEstrutural { id, .. }
        | Mensagem::ConsultaContexto { id, .. }
        | Mensagem::ContextoEvento { id, .. }
        | Mensagem::TreinarPalavraChave { id, .. }
        | Mensagem::PalavraChaveTreinada { id, .. }
        | Mensagem::ConsultarVoz { id, .. }
        | Mensagem::Voz { id, .. }
        | Mensagem::ConsultarConfigVoz { id, .. }
        | Mensagem::ConfigVoz { id, .. }
        | Mensagem::ConsultarPreferenciaVoz { id, .. }
        | Mensagem::PreferenciaVoz { id, .. }
        | Mensagem::ObterVoz { id, .. }
        | Mensagem::ObterConfigVoz { id, .. }
        | Mensagem::LerVoz { id, .. }
        | Mensagem::LerConfigVoz { id, .. }
        | Mensagem::ConfigurarVoz { id, .. }
        | Mensagem::VozConfigurada { id, .. }
        | Mensagem::ConfigurarConfigVoz { id, .. }
        | Mensagem::ConfigVozConfigurada { id, .. }
        | Mensagem::DefinirVoz { id, .. }
        | Mensagem::VozDefinida { id, .. }
        | Mensagem::DefinirConfigVoz { id, .. }
        | Mensagem::ConfigVozDefinida { id, .. }
        | Mensagem::HabilitarVoz { id, .. }
        | Mensagem::VozHabilitada { id, .. }
        | Mensagem::AlternarVoz { id, .. }
        | Mensagem::VozAlternada { id, .. }
        | Mensagem::ToggleVoz { id, .. }
        | Mensagem::VozToggled { id, .. }
        | Mensagem::ConfigurarVozHabilitada { id, .. }
        | Mensagem::VozHabilitadaConfigurada { id, .. }
        | Mensagem::DefinirVozHabilitada { id, .. }
        | Mensagem::VozHabilitadaDefinida { id, .. }
        | Mensagem::Erro { id, .. } => id,
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistencia::abrir_conexao_memoria;

    #[test]
    fn preferencia_persiste_e_le_no_bootstrap() {
        let conn = abrir_conexao_memoria().expect("abrir banco");
        assert!(!carregar_voz_habilitada(&conn));
        salvar_voz_habilitada(&conn, true).unwrap();
        assert!(carregar_voz_habilitada(&conn));
        assert!(VozHabilitadaMemoria::bootstrap(&conn).atual());
    }

    #[test]
    fn valor_invalido_cai_no_padrao() {
        let conn = abrir_conexao_memoria().expect("abrir banco");
        conn.execute(
            "INSERT INTO configuracoes (chave, valor_json) VALUES (?1, ?2)",
            rusqlite::params![CHAVE_VOZ_HABILITADA, "\"lixo\""],
        )
        .unwrap();
        assert!(!carregar_voz_habilitada(&conn));
    }

    #[test]
    fn handler_roundtrip() {
        let conn = abrir_conexao_memoria().expect("abrir banco");
        let handler = ConfigVoz::com_conexao(conn);
        let resp = handler.processar_mensagem(&Mensagem::ConfigurarVoz {
            id: "r1".into(),
            habilitada: true,
        });
        match resp {
            Mensagem::VozConfigurada { id, habilitada } => {
                assert_eq!(id, "r1");
                assert!(habilitada);
            }
            outro => panic!("inesperado: {outro:?}"),
        }
        let resp2 = handler.processar_mensagem(&Mensagem::ConsultarVoz {
            id: "r2".into(),
        });
        match resp2 {
            Mensagem::Voz { id, habilitada } => {
                assert_eq!(id, "r2");
                assert!(habilitada);
            }
            outro => panic!("inesperado: {outro:?}"),
        }
    }
}
