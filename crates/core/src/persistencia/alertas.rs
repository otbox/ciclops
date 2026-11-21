//! Persistência do `Alerta` e da flag `eventos.gerou_alerta` (design seções 5.2 e 9.2).
//!
//! A Política_Atenção é pura e não faz I/O: quem grava a linha em `alertas`, quem incrementa a
//! contagem, quem marca a resolução e quem atualiza `eventos.gerou_alerta` é o chamador — neste
//! projeto, o Motor_Eventos, único escritor destas tabelas (design seção 5.1).
//!
//! A criação do Alerta e a marcação de `gerou_alerta = 1` acontecem **na mesma transação** (design
//! seção 9.2): não pode existir Alerta sem que seu Evento de origem esteja marcado, nem um Evento
//! marcado sem o Alerta correspondente. `eventos` continua append-only no sentido observado
//! (nenhuma linha é removida e nenhum dado da coleta é alterado); apenas a flag derivada muda.

use rusqlite::{params, Connection};

/// Dados da linha de `alertas` a gravar quando a política abre um episódio novo (ramo `NOVO` do
/// fluxograma da seção 5.2).
pub struct DadosNovoAlerta<'a> {
    pub evento_id: i64,
    pub servico_id: Option<i64>,
    pub tipo_evento: &'a str,
    pub contagem: u32,
    pub manifestado: bool,
    pub aberto_em: &'a str,
    pub fim_janela_debounce: &'a str,
}

/// Cria a linha em `alertas` e marca `eventos.gerou_alerta = 1` na **mesma transação**.
///
/// Devolve o `id` do Alerta inserido, que o Motor_Eventos copia para o `AlertaAberto` em memória
/// (a política não conhece ids do banco e deixa `alerta_id = 0` como valor provisório).
///
/// Se o Evento de origem não existir ou já estiver marcado, a transação é desfeita: um Alerta sem
/// origem marcada seria uma inconsistência visível no Console (Req 4.1/coluna "gerou Alerta").
pub fn criar_alerta(conn: &mut Connection, dados: &DadosNovoAlerta<'_>) -> rusqlite::Result<i64> {
    let transacao = conn.transaction()?;
    transacao.execute(
        "INSERT INTO alertas
            (evento_origem_id, servico_id, tipo_evento, contagem, manifestado, aberto_em,
             fim_janela_debounce)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            dados.evento_id,
            dados.servico_id,
            dados.tipo_evento,
            dados.contagem,
            if dados.manifestado { 1 } else { 0 },
            dados.aberto_em,
            dados.fim_janela_debounce,
        ],
    )?;
    let id = transacao.last_insert_rowid();

    let marcados = transacao.execute(
        "UPDATE eventos SET gerou_alerta = 1 WHERE id = ?1 AND gerou_alerta = 0",
        params![dados.evento_id],
    )?;
    if marcados != 1 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }

    transacao.commit()?;
    Ok(id)
}

/// Atualiza `contagem` e/ou `manifestado` de um episódio aberto (nós `AGRUPA` e manifestação
/// tardia do fluxograma). `manifestado` é monotônico: a política nunca pede para voltar a `false`.
pub fn atualizar_alerta(
    conn: &Connection,
    id: i64,
    contagem: u32,
    manifestado: bool,
) -> rusqlite::Result<()> {
    let alterados = conn.execute(
        "UPDATE alertas SET contagem = ?1, manifestado = ?2
         WHERE id = ?3 AND resolvido_em IS NULL",
        params![
            contagem,
            if manifestado { 1 } else { 0 },
            id,
        ],
    )?;
    if alterados != 1 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

/// Guarda o id devolvido por `Notify`, para `replaces_id` na atualização de contagem e para
/// `CloseNotification` na recuperação (design seções 5.2 e 7).
pub fn registrar_notificacao(
    conn: &Connection,
    id: i64,
    notificacao_dbus_id: u32,
) -> rusqlite::Result<()> {
    let alterados = conn.execute(
        "UPDATE alertas SET notificacao_dbus_id = ?1
         WHERE id = ?2 AND resolvido_em IS NULL",
        params![notificacao_dbus_id, id],
    )?;
    if alterados != 1 {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    Ok(())
}

/// Resolve os episódios indicados na **mesma transação**, devolvendo os ids de notificação que
/// estavam em tela para que o chamador os feche depois de persistir (nó `LIMPA` da seção 5.3).
///
/// A remoção de `AlertasAbertos` em memória já foi feita pela política pura; aqui o SQLite é
/// atualizado antes de qualquer efeito, preservando "persistir antes de notificar".
pub fn resolver_alertas(
    conn: &mut Connection,
    ids: &[i64],
    resolvido_em: &str,
) -> rusqlite::Result<Vec<u32>> {
    let transacao = conn.transaction()?;

    let mut notificacoes = Vec::new();
    {
        let mut consulta = transacao.prepare(
            "SELECT notificacao_dbus_id FROM alertas WHERE id = ?1 AND resolvido_em IS NULL",
        )?;
        for id in ids {
            let dbus_id: Option<u32> = consulta.query_row([*id], |linha| linha.get(0))?;
            if let Some(dbus_id) = dbus_id {
                notificacoes.push(dbus_id);
            }
        }
    }

    for id in ids {
        let alterados = transacao.execute(
            "UPDATE alertas SET resolvido_em = ?1 WHERE id = ?2 AND resolvido_em IS NULL",
            params![resolvido_em, id],
        )?;
        if alterados != 1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
    }

    transacao.commit()?;
    Ok(notificacoes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistencia::abrir_conexao_memoria;

    #[test]
    fn criar_alerta_marca_gerou_alerta_na_mesma_transacao() {
        let mut conn = abrir_conexao_memoria().expect("abrir banco de teste");
        conn.execute(
            "INSERT INTO eventos (tipo_evento, severidade, dados_brutos_json, ocorrido_em, gerou_alerta)
             VALUES ('queda_servico', 'Relevante', '{}', '2026-01-01T00:00:00Z', 0)",
            [],
        )
        .unwrap();
        let evento_id = conn.last_insert_rowid();

        let id = criar_alerta(
            &mut conn,
            &DadosNovoAlerta {
                evento_id,
                servico_id: None,
                tipo_evento: "queda_servico",
                contagem: 1,
                manifestado: true,
                aberto_em: "2026-01-01T00:00:00Z",
                fim_janela_debounce: "2026-01-01T00:05:00Z",
            },
        )
        .expect("criar alerta");

        let (gerou, manifestado): (i64, i64) = conn
            .query_row(
                "SELECT gerou_alerta, 1 FROM eventos WHERE id = ?1",
                [evento_id],
                |linha| Ok((linha.get(0)?, linha.get(1)?)),
            )
            .unwrap();
        assert_eq!((gerou, manifestado), (1, 1));
        assert!(id > 0);
    }

    #[test]
    fn criar_alerta_sem_evento_origem_desfaz_a_transacao() {
        let mut conn = abrir_conexao_memoria().expect("abrir banco de teste");
        let resultado = criar_alerta(
            &mut conn,
            &DadosNovoAlerta {
                evento_id: 999,
                servico_id: None,
                tipo_evento: "queda_servico",
                contagem: 1,
                manifestado: true,
                aberto_em: "2026-01-01T00:00:00Z",
                fim_janela_debounce: "2026-01-01T00:05:00Z",
            },
        );
        assert!(resultado.is_err());
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM alertas", [], |linha| linha.get(0))
            .unwrap();
        assert_eq!(total, 0, "a transação não pode deixar um Alerta órfão");
    }
}
