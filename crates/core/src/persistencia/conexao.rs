use rusqlite::Connection;
use rusqlite_migration::{Migrations, M};
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::info;

pub const SQL_MIGRATION_0001: &str = include_str!("../../migrations/0001_inicial.sql");
pub const SQL_MIGRATION_0002: &str = include_str!("../../migrations/0002_seed.sql");
pub const SQL_MIGRATION_0003: &str = include_str!("../../migrations/0003_retencao.sql");

pub fn obter_migracoes() -> Migrations<'static> {
    Migrations::new(vec![
        M::up(SQL_MIGRATION_0001),
        M::up(SQL_MIGRATION_0002),
        M::up(SQL_MIGRATION_0003),
    ])
}

pub fn caminho_padrao_banco() -> Result<PathBuf, Box<dyn Error>> {
    let data_dir = if let Ok(xdg_data) = std::env::var("XDG_DATA_HOME") {
        PathBuf::from(xdg_data)
    } else if let Some(dir) = dirs::data_dir() {
        dir
    } else {
        PathBuf::from(".")
    };

    let ciclops_dir = data_dir.join("ciclops");
    fs::create_dir_all(&ciclops_dir)?;
    Ok(ciclops_dir.join("ciclops.db"))
}

pub fn abrir_conexao(caminho: Option<&Path>) -> Result<Connection, Box<dyn Error>> {
    let path = match caminho {
        Some(p) => p.to_path_buf(),
        None => caminho_padrao_banco()?,
    };

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let mut conn = Connection::open(&path)?;
    configurar_e_migrar(&mut conn)?;

    info!(caminho = %path.display(), "Conexão com SQLite inicializada em modo WAL");
    Ok(conn)
}

pub fn abrir_conexao_memoria() -> Result<Connection, Box<dyn Error>> {
    let mut conn = Connection::open_in_memory()?;
    configurar_e_migrar(&mut conn)?;
    Ok(conn)
}

fn configurar_e_migrar(conn: &mut Connection) -> Result<(), Box<dyn Error>> {
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA journal_mode = WAL;",
    )?;

    // Verifica que o modo WAL foi configurado
    let journal_mode: String = conn.query_row("PRAGMA journal_mode;", [], |row| row.get(0))?;
    // No SQLite em memória, journal_mode pode retornar 'memory', mas em arquivo retorna 'wal'
    if !journal_mode.eq_ignore_ascii_case("wal") && !journal_mode.eq_ignore_ascii_case("memory") {
        return Err(format!("journal_mode inesperado: {}", journal_mode).into());
    }

    let migrations = obter_migracoes();
    migrations.to_latest(conn)?;

    Ok(())
}
