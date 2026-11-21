//! Compactação do Registro_Eventos (design seção 26.2, Requisito 18).
//!
//! Operação **puramente de banco**: não chama `processar_evento`, não toca
//! `EstadoServicos`/`AlertasAbertos` e não emite notificação ou fala
//! (Requisito 16). Todo o trabalho acontece numa única transação, para que as
//! duas contagens devolvidas sejam exatas e o banco nunca fique num estado
//! intermediário.
//!
//! A ordem dos `DELETE`s é load-bearing (design linha 936): os Alertas
//! resolvidos órfãos saem **antes** dos Eventos, para não violar a FK
//! `alertas.evento_origem_id → eventos.id`; e só saem os Alertas cujo Evento
//! origem realmente será removido, preservando o histórico quando o Evento
//! sobrevive por ter nota ou outro Alerta ainda aberto.

use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection};
use tracing::info;

/// Chave da janela de retenção em `configuracoes` (design seção 26.2).
pub const CHAVE_RETENCAO_EVENTOS_DIAS: &str = "retencao_eventos_dias";

/// Valor padrão da janela de retenção, semeado na migração 0002.
pub const RETENCAO_EVENTOS_DIAS_PADRAO: u32 = 90;

/// Resultado de uma execução da compactação.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContagemCompactacao {
    pub eventos_removidos: u64,
    pub alertas_removidos: u64,
}

/// Lê a janela de retenção de `configuracoes` a cada execução (Requisito 18.1).
///
/// A leitura acontece no job diário, não no bootstrap: alterar a chave passa a
/// valer na próxima execução, sem reiniciar o Núcleo. Valor ausente ou inválido
/// cai no padrão de 90 dias, seguindo o padrão de `carregar_modo_operacao`.
pub fn carregar_retencao_dias(conn: &Connection) -> u32 {
    conn.query_row(
        "SELECT valor_json FROM configuracoes WHERE chave = ?1",
        [CHAVE_RETENCAO_EVENTOS_DIAS],
        |linha| linha.get::<_, String>(0),
    )
    .ok()
    .and_then(|valor| serde_json::from_str::<u32>(&valor).ok())
    .unwrap_or(RETENCAO_EVENTOS_DIAS_PADRAO)
}

/// Executa a compactação do Registro_Eventos numa única transação.
///
/// `agora` é injetado para que o corte seja determinístico e testável sem
/// relógio real: `ocorrido_em < agora - dias`. A comparação usa `julianday()`,
/// que normaliza RFC3339 (inclusive sufixos `Z` / `+00:00` e frações de segundo)
/// antes de comparar, em vez de depender da ordem lexicográfica do texto.
pub fn compactar(
    conn: &Connection,
    agora: DateTime<Utc>,
    dias: u32,
) -> Result<ContagemCompactacao, rusqlite::Error> {
    let corte = (agora - Duration::days(i64::from(dias))).to_rfc3339();

    // `unchecked_transaction` aceita `&Connection` (a API pública recebe uma
    // referência compartilhada); o chamador é responsável por não aninhar
    // transações — o job diário usa uma conexão dedicada.
    let transacao = conn.unchecked_transaction()?;

    // 1. Alertas resolvidos cujo Evento origem será removido. Usamos o mesmo
    // predicato do passo 2; como só excluímos Alertas *resolvidos*, o conjunto
    // de Eventos elegíveis não muda entre os dois passos.
    let alertas_removidos = transacao.execute(
        "DELETE FROM alertas
         WHERE resolvido_em IS NOT NULL
           AND evento_origem_id IN (
               SELECT e.id FROM eventos AS e
               WHERE julianday(e.ocorrido_em) < julianday(?1)
                 AND NOT EXISTS (SELECT 1 FROM notas AS n WHERE n.evento_id = e.id)
                 AND NOT EXISTS (
                     SELECT 1 FROM alertas AS a
                     WHERE a.evento_origem_id = e.id AND a.resolvido_em IS NULL
                 )
           )",
        params![corte],
    )? as u64;

    // 2. Eventos antigos, exceto os protegidos por nota ou por Alerta aberto.
    // Notas nunca são apagadas: a FK notas.evento_id permite NULL, mas aqui
    // nenhum Evento com nota entra no conjunto removido.
    let eventos_removidos = transacao.execute(
        "DELETE FROM eventos
         WHERE julianday(ocorrido_em) < julianday(?1)
           AND NOT EXISTS (SELECT 1 FROM notas AS n WHERE n.evento_id = eventos.id)
           AND NOT EXISTS (
               SELECT 1 FROM alertas AS a
               WHERE a.evento_origem_id = eventos.id AND a.resolvido_em IS NULL
           )",
        params![corte],
    )? as u64;

    transacao.commit()?;

    // 3. Registro auditável (Requisito 18.5).
    info!(
        eventos_removidos,
        alertas_removidos, dias, "Compactação do Registro_Eventos concluída"
    );

    Ok(ContagemCompactacao {
        eventos_removidos,
        alertas_removidos,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carregar_retencao_dias_le_chave_a_cada_execucao() {
        let conn = crate::persistencia::abrir_conexao_memoria().unwrap();

        // A migração 0002 semeia o padrão.
        assert_eq!(carregar_retencao_dias(&conn), RETENCAO_EVENTOS_DIAS_PADRAO);

        // Uma alteração em runtime é vista na próxima leitura, sem reinício.
        conn.execute(
            "INSERT INTO configuracoes (chave, valor_json) VALUES (?1, ?2)
             ON CONFLICT(chave) DO UPDATE SET valor_json = excluded.valor_json",
            params![CHAVE_RETENCAO_EVENTOS_DIAS, "30"],
        )
        .unwrap();
        assert_eq!(carregar_retencao_dias(&conn), 30);

        conn.execute(
            "INSERT INTO configuracoes (chave, valor_json) VALUES (?1, ?2)
             ON CONFLICT(chave) DO UPDATE SET valor_json = excluded.valor_json",
            params![CHAVE_RETENCAO_EVENTOS_DIAS, "\"invalido\""],
        )
        .unwrap();
        assert_eq!(carregar_retencao_dias(&conn), RETENCAO_EVENTOS_DIAS_PADRAO);
    }
}
