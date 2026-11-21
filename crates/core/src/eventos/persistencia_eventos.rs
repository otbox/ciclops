//! Persistência do Registro_Eventos (design seção 9.2, nó `LOG` da seção 5.2).
//!
//! Toda vez que `classificar` devolve `Some(tipo_evento)`, o Motor_Eventos chama
//! [`registrar_evento`] **antes** de qualquer decisão de Alerta ou notificação: "logar primeiro,
//! notificar depois" (design seção 5.2/9.1). A tabela `eventos` é append-only — esta tarefa só
//! insere; `gerou_alerta` fica no padrão 0 e será marcado pela tarefa 3.6 na transação que cria
//! o `Alerta`.
//!
//! A Severidade nunca é fixa em código: vem de `config_tipo_evento.severidade_padrao` do
//! `tipo_evento` (Requisito 6.6, design seção 9.2), lida do próprio SQLite.

use crate::modelo::{Evento, ResultadoColeta, Severidade};
use chrono::Utc;
use rusqlite::params;
use rusqlite::types::Type;
use rusqlite::Connection;
use std::io;
use tracing::debug;

/// Converte o valor textual de `config_tipo_evento.severidade_padrao` no enum do domínio.
/// O `CHECK` do esquema garante que só estes três valores possam existir no banco; ainda assim
/// um valor inesperado é tratado como erro de leitura, nunca como padrão silencioso em código.
fn severidade_de_texto(valor: &str) -> rusqlite::Result<Severidade> {
    match valor {
        "Informativo" => Ok(Severidade::Informativo),
        "Relevante" => Ok(Severidade::Relevante),
        "Critico" => Ok(Severidade::Critico),
        outro => Err(rusqlite::Error::FromSqlConversionFailure(
            0,
            Type::Text,
            Box::new(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("severidade_padrao desconhecida no banco: {outro}"),
            )),
        )),
    }
}

/// Monta e insere em `eventos` o Evento correspondente a um `ResultadoColeta` já classificado.
///
/// - `servico_id` e `coletor_tipo` vêm do resultado (`tipo_verificacao` é o Coletor de origem,
///   não o tipo de Evento — design seção 5.1);
/// - `severidade` é lida de `config_tipo_evento.severidade_padrao`, nunca deduzida em Rust;
/// - `dados_brutos_json` guarda o desfecho bruto da coleta (sucesso com estado/detalhe ou a
///   variante de `ErroColeta`);
/// - `ocorrido_em` usa o mesmo formato RFC 3339 já adotado pelo esquema e pela reconstrução de
///   `EstadoServicos` (design seção 5.1), que ordena por esta coluna;
/// - `gerou_alerta` é explicitamente 0: nenhuma linha em `alertas` é criada nesta tarefa.
///
/// Devolve o `Evento` com o `id` atribuído pelo banco, para que a política de atenção (tarefas
/// 3.5/3.6) possa usá-lo como `evento_origem_id` sem reler o SQLite.
pub fn registrar_evento(
    conn: &Connection,
    resultado: &ResultadoColeta,
    tipo_evento: &str,
) -> rusqlite::Result<Evento> {
    let dados_brutos_json = serde_json::to_string(&resultado.resultado)
        .map_err(|erro| rusqlite::Error::ToSqlConversionFailure(Box::new(erro)))?;

    inserir_evento(
        conn,
        Some(resultado.servico_id),
        resultado.tipo_verificacao,
        &dados_brutos_json,
        tipo_evento,
    )
}

/// Registra um Evento **sem Serviço_Monitorado associado** (`servico_id` NULL — design seção 9.2),
/// como o de tempo esgotado da Janela_Escuta (Req 5.5).
///
/// Usa exatamente o mesmo caminho de persistência de [`registrar_evento`] — a função interna
/// [`inserir_evento`]: severidade lida de `config_tipo_evento.severidade_padrao`, `gerou_alerta = 0`,
/// linha append-only em `eventos`. Não é um canal à parte: é o mesmo `Evento` de sempre, apenas sem
/// serviço (o que o design prevê para eventos de voz). Sendo Informativo, nunca notifica (Req 6.1).
pub fn registrar_evento_sem_servico(
    conn: &Connection,
    coletor_tipo: &str,
    dados_brutos_json: &str,
    tipo_evento: &str,
) -> rusqlite::Result<Evento> {
    inserir_evento(conn, None, coletor_tipo, dados_brutos_json, tipo_evento)
}

/// Nó `LOG` comum a todo Evento: grava em `eventos` e devolve a linha com o `id` atribuído.
/// `servico_id = None` é o caso dos Eventos de voz, que não têm Serviço_Monitorado (design §9.2).
fn inserir_evento(
    conn: &Connection,
    servico_id: Option<i64>,
    coletor_tipo: &str,
    dados_brutos_json: &str,
    tipo_evento: &str,
) -> rusqlite::Result<Evento> {
    let severidade_padrao: String = conn.query_row(
        "SELECT severidade_padrao FROM config_tipo_evento WHERE tipo_evento = ?1",
        [tipo_evento],
        |linha| linha.get(0),
    )?;
    let severidade = severidade_de_texto(&severidade_padrao)?;

    let ocorrido_em = Utc::now().to_rfc3339();

    conn.execute(
        "INSERT INTO eventos
            (servico_id, coletor_tipo, tipo_evento, severidade, dados_brutos_json, ocorrido_em, gerou_alerta)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)",
        params![
            servico_id,
            coletor_tipo,
            tipo_evento,
            severidade.as_str(),
            dados_brutos_json,
            ocorrido_em,
        ],
    )?;

    let evento = Evento {
        id: Some(conn.last_insert_rowid()),
        servico_id,
        coletor_tipo: Some(coletor_tipo.to_string()),
        tipo_evento: tipo_evento.to_string(),
        severidade,
        dados_brutos_json: dados_brutos_json.to_string(),
        ocorrido_em,
        gerou_alerta: false,
    };

    debug!(
        evento_id = evento.id,
        ?servico_id,
        tipo_evento,
        severidade = %evento.severidade,
        "Evento registrado em eventos (append-only, gerou_alerta = 0)"
    );

    Ok(evento)
}
