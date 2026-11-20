use chrono::Utc;
use ciclops_core::coletores::registro::ServicoMonitorado;
use ciclops_core::modelo::AlvoColeta;
use rusqlite::Connection;

pub fn inserir_servico_teste(
    conn: &Connection,
    id: i64,
    nome: &str,
    tipo_verificacao: &str,
    alvo: &AlvoColeta,
    intervalo_segundos: u32,
    timeout_segundos: u32,
    debounce_segundos: Option<u32>,
    ativo: bool,
) -> ServicoMonitorado {
    let alvo_json = serde_json::to_string(alvo).expect("falha ao serializar AlvoColeta");
    let criado_em = Utc::now().to_rfc3339();

    conn.execute(
        "INSERT INTO servicos_monitorados (id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, debounce_segundos, ativo, criado_em)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            id,
            nome,
            tipo_verificacao,
            alvo_json,
            intervalo_segundos,
            timeout_segundos,
            debounce_segundos,
            if ativo { 1 } else { 0 },
            criado_em,
        ],
    ).expect("falha ao inserir serviço monitorado no banco");

    ServicoMonitorado {
        id,
        nome: nome.to_string(),
        tipo_verificacao: tipo_verificacao.to_string(),
        alvo: alvo.clone(),
        intervalo_segundos,
        timeout_segundos,
        debounce_segundos,
        ativo,
        criado_em,
    }
}

pub fn carregar_servicos_ativos(conn: &Connection) -> Vec<ServicoMonitorado> {
    let mut stmt = conn
        .prepare(
            "SELECT id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, debounce_segundos, ativo, criado_em
             FROM servicos_monitorados WHERE ativo = 1 ORDER BY id ASC",
        )
        .expect("preparar consulta de servicos");

    let servicos_iter = stmt
        .query_map([], |row| {
            let alvo_json: String = row.get(3)?;
            let alvo: AlvoColeta = serde_json::from_str(&alvo_json)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;

            let deb: Option<u32> = row.get(6)?;
            let ativo_num: i64 = row.get(7)?;

            Ok(ServicoMonitorado {
                id: row.get(0)?,
                nome: row.get(1)?,
                tipo_verificacao: row.get(2)?,
                alvo,
                intervalo_segundos: row.get(4)?,
                timeout_segundos: row.get(5)?,
                debounce_segundos: deb,
                ativo: ativo_num == 1,
                criado_em: row.get(8)?,
            })
        })
        .expect("executar query");

    servicos_iter.map(|r| r.expect("ler linha de servico")).collect()
}
