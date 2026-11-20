use ciclops_core::persistencia::{abrir_conexao_memoria, obter_migracoes};
use rusqlite::Connection;
use std::collections::HashSet;

#[test]
fn test_esquema_tabelas_e_indices_exatos() {
    let conn = abrir_conexao_memoria().expect("falha ao abrir banco em memória");

    // 1. Verifica as 8 tabelas exatas da seção 9.2
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'")
        .unwrap();
    let tabelas: HashSet<String> = stmt
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();

    let esperadas_tabelas = [
        "config_tipo_evento",
        "integracoes_habilitadas",
        "servicos_monitorados",
        "estado_servico",
        "eventos",
        "alertas",
        "notas",
        "configuracoes",
    ];

    for tab in esperadas_tabelas {
        assert!(
            tabelas.contains(tab),
            "Tabela esperada não encontrada no sqlite_master: {}",
            tab
        );
    }

    // 2. Verifica os 2 índices da tabela eventos
    let mut stmt_idx = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'eventos'")
        .unwrap();
    let indices: HashSet<String> = stmt_idx
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();

    assert!(indices.contains("idx_eventos_busca"), "idx_eventos_busca não encontrado");
    assert!(
        indices.contains("idx_eventos_servico_recente"),
        "idx_eventos_servico_recente não encontrado"
    );

    // 3. Verifica o índice único parcial da Opção B (design seção 9.2)
    let idx_alerta: Option<String> = conn
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'alertas' AND name = 'ux_alerta_aberto'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(idx_alerta.is_some(), "ux_alerta_aberto não encontrado");
}

#[test]
fn test_indice_unico_alerta_aberto() {
    let conn = abrir_conexao_memoria().expect("falha ao abrir banco em memória");

    conn.execute(
        "INSERT INTO servicos_monitorados (id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, debounce_segundos, ativo, criado_em) VALUES (100, 'srv1', 'http', '{}', 10, 5, 300, 1, '2026-01-01')",
        [],
    ).unwrap();
    for id in [200, 201, 202, 203] {
        conn.execute(
            "INSERT INTO eventos (id, servico_id, coletor_tipo, tipo_evento, severidade, dados_brutos_json, ocorrido_em, gerou_alerta) VALUES (?1, 100, 'http', 'queda_servico', 'Critico', '{}', '2026-01-01', 1)",
            [id],
        ).unwrap();
    }

    let abrir = |id: i64, evento: i64, tipo: &str| {
        conn.execute(
            "INSERT INTO alertas (id, evento_origem_id, servico_id, tipo_evento, contagem, manifestado, notificacao_dbus_id, aberto_em, fim_janela_debounce, resolvido_em) VALUES (?1, ?2, 100, ?3, 1, 1, NULL, '2026-01-01', '2026-01-01', NULL)",
            rusqlite::params![id, evento, tipo],
        )
    };

    // Um episódio aberto por (servico_id, tipo_evento)
    abrir(300, 200, "queda_servico").expect("primeiro Alerta aberto deveria ser aceito");

    // Segundo Alerta aberto para o mesmo par é recusado pelo banco
    assert!(
        abrir(301, 201, "queda_servico").is_err(),
        "ux_alerta_aberto deveria impedir dois Alertas abertos para o mesmo par"
    );

    // Par diferente (outro tipo) pode ter seu próprio episódio aberto
    abrir(302, 202, "falha_coleta").expect("par (serviço, tipo) diferente deveria ser aceito");

    // Resolvendo o primeiro, um episódio novo para o mesmo par volta a ser permitido
    conn.execute("UPDATE alertas SET resolvido_em = '2026-01-02' WHERE id = 300", [])
        .unwrap();
    abrir(303, 203, "queda_servico").expect("novo episódio após resolução deveria ser aceito");
}

#[test]
fn test_migracao_idempotencia() {
    let mut conn = Connection::open_in_memory().unwrap();
    let migrations = obter_migracoes();

    // Primeira aplicação
    migrations.to_latest(&mut conn).expect("primeira aplicação falhou");

    // Segunda aplicação não deve falhar
    migrations.to_latest(&mut conn).expect("segunda aplicação falhou (não idempotente)");
}

#[test]
fn test_sementeira_inicial() {
    let conn = abrir_conexao_memoria().expect("falha ao abrir banco em memória");

    // Verifica config_tipo_evento
    let tipos_esperados = [
        "queda_servico",
        "recuperacao_servico",
        "falha_coleta",
        "recuperacao_coleta",
        "voz_tempo_esgotado",
    ];

    for tipo in tipos_esperados {
        let (sev, deb, regra, visual, fala): (String, i64, String, i64, i64) = conn
            .query_row(
                "SELECT severidade_padrao, debounce_segundos, regra_contagem, permite_notificacao_visual, permite_resposta_falada FROM config_tipo_evento WHERE tipo_evento = ?",
                [tipo],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .unwrap_or_else(|_| panic!("tipo_evento {} não encontrado", tipo));

        assert_eq!(deb, 300, "debounce de {} deve ser 300", tipo);
        assert_eq!(regra, "incrementa_unico");
        assert_eq!(visual, 1);
        assert_eq!(fala, 1);

        if tipo == "queda_servico" || tipo == "falha_coleta" {
            assert_eq!(sev, "Relevante");
        } else {
            assert_eq!(sev, "Informativo");
        }
    }

    // Verifica integracoes_habilitadas
    let integracoes_esperadas = ["processo", "systemd", "http", "porta_rede", "arquivo_log"];
    for tipo_v in integracoes_esperadas {
        let hab: i64 = conn
            .query_row(
                "SELECT habilitado FROM integracoes_habilitadas WHERE tipo_verificacao = ?",
                [tipo_v],
                |row| row.get(0),
            )
            .unwrap_or_else(|_| panic!("tipo_verificacao {} não encontrado", tipo_v));
        assert_eq!(hab, 1, "{} deve iniciar habilitado = 1", tipo_v);
    }
}

#[test]
fn test_checks_positivos_e_negativos() {
    let conn = abrir_conexao_memoria().expect("falha ao abrir banco em memória");

    // 1. config_tipo_evento
    // Positivo:
    conn.execute(
        "INSERT INTO config_tipo_evento (tipo_evento, severidade_padrao, debounce_segundos, regra_contagem, permite_notificacao_visual, permite_resposta_falada, atualizado_em) VALUES ('teste_ok', 'Critico', 10, 'incrementa_unico', 1, 0, '2026-01-01')",
        [],
    ).expect("caso positivo config_tipo_evento falhou");

    // Negativo severidade:
    assert!(conn.execute(
        "INSERT INTO config_tipo_evento (tipo_evento, severidade_padrao, debounce_segundos, regra_contagem, permite_notificacao_visual, permite_resposta_falada, atualizado_em) VALUES ('teste_err1', 'Grave', 10, 'incrementa_unico', 1, 0, '2026-01-01')",
        [],
    ).is_err(), "deveria ter falhado CHECK severidade_padrao");

    // Negativo debounce_segundos negativo:
    assert!(conn.execute(
        "INSERT INTO config_tipo_evento (tipo_evento, severidade_padrao, debounce_segundos, regra_contagem, permite_notificacao_visual, permite_resposta_falada, atualizado_em) VALUES ('teste_err2', 'Relevante', -1, 'incrementa_unico', 1, 0, '2026-01-01')",
        [],
    ).is_err(), "deveria ter falhado CHECK debounce_segundos >= 0");

    // 2. integracoes_habilitadas
    conn.execute("INSERT INTO integracoes_habilitadas (tipo_verificacao, habilitado) VALUES ('teste_integ', 0)", [])
        .expect("caso positivo integracoes_habilitadas falhou");
    assert!(conn.execute("INSERT INTO integracoes_habilitadas (tipo_verificacao, habilitado) VALUES ('teste_integ2', 2)", []).is_err(), "deveria ter falhado CHECK habilitado IN (0, 1)");

    // 3. servicos_monitorados
    conn.execute(
        "INSERT INTO servicos_monitorados (id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, debounce_segundos, ativo, criado_em) VALUES (100, 'srv1', 'http', '{}', 10, 5, 300, 1, '2026-01-01')",
        [],
    ).expect("caso positivo servicos_monitorados falhou");

    // Negativo intervalo < 1:
    assert!(conn.execute(
        "INSERT INTO servicos_monitorados (id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, debounce_segundos, ativo, criado_em) VALUES (101, 'srv_err', 'http', '{}', 0, 5, 300, 1, '2026-01-01')",
        [],
    ).is_err(), "deveria ter falhado CHECK intervalo_segundos >= 1");

    // Negativo timeout < 1:
    assert!(conn.execute(
        "INSERT INTO servicos_monitorados (id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, debounce_segundos, ativo, criado_em) VALUES (102, 'srv_err', 'http', '{}', 5, 0, 300, 1, '2026-01-01')",
        [],
    ).is_err(), "deveria ter falhado CHECK timeout_segundos >= 1");

    // Negativo debounce < 0:
    assert!(conn.execute(
        "INSERT INTO servicos_monitorados (id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, debounce_segundos, ativo, criado_em) VALUES (103, 'srv_err', 'http', '{}', 5, 5, -1, 1, '2026-01-01')",
        [],
    ).is_err(), "deveria ter falhado CHECK debounce_segundos >= 0");

    // 4. eventos
    conn.execute(
        "INSERT INTO eventos (id, servico_id, coletor_tipo, tipo_evento, severidade, dados_brutos_json, ocorrido_em, gerou_alerta) VALUES (200, 100, 'http', 'queda_servico', 'Critico', '{}', '2026-01-01', 1)",
        [],
    ).expect("caso positivo eventos falhou");

    assert!(conn.execute(
        "INSERT INTO eventos (id, servico_id, coletor_tipo, tipo_evento, severidade, dados_brutos_json, ocorrido_em, gerou_alerta) VALUES (201, 100, 'http', 'queda_servico', 'Grave', '{}', '2026-01-01', 1)",
        [],
    ).is_err(), "deveria ter falhado CHECK severidade");

    assert!(conn.execute(
        "INSERT INTO eventos (id, servico_id, coletor_tipo, tipo_evento, severidade, dados_brutos_json, ocorrido_em, gerou_alerta) VALUES (202, 100, 'http', 'queda_servico', 'Critico', '{}', '2026-01-01', 5)",
        [],
    ).is_err(), "deveria ter falhado CHECK gerou_alerta IN (0, 1)");

    // 5. alertas
    conn.execute(
        "INSERT INTO alertas (id, evento_origem_id, servico_id, tipo_evento, contagem, manifestado, notificacao_dbus_id, aberto_em, fim_janela_debounce, resolvido_em) VALUES (300, 200, 100, 'queda_servico', 1, 1, NULL, '2026-01-01', '2026-01-01', NULL)",
        [],
    ).expect("caso positivo alertas falhou");

    assert!(conn.execute(
        "INSERT INTO alertas (id, evento_origem_id, servico_id, tipo_evento, contagem, manifestado, notificacao_dbus_id, aberto_em, fim_janela_debounce, resolvido_em) VALUES (301, 200, 100, 'queda_servico', 0, 1, NULL, '2026-01-01', '2026-01-01', NULL)",
        [],
    ).is_err(), "deveria ter falhado CHECK contagem >= 1");

    assert!(conn.execute(
        "INSERT INTO alertas (id, evento_origem_id, servico_id, tipo_evento, contagem, manifestado, notificacao_dbus_id, aberto_em, fim_janela_debounce, resolvido_em) VALUES (302, 200, 100, 'queda_servico', 1, 3, NULL, '2026-01-01', '2026-01-01', NULL)",
        [],
    ).is_err(), "deveria ter falhado CHECK manifestado IN (0, 1)");

    // 6. notas
    conn.execute(
        "INSERT INTO notas (id, texto, evento_id, servico_id, caminho_arquivo, criado_em, atualizado_em) VALUES (400, 'Nota válida', 200, 100, NULL, '2026-01-01', '2026-01-01')",
        [],
    ).expect("caso positivo notas falhou");

    let texto_longo = "a".repeat(2001);
    assert!(conn.execute(
        "INSERT INTO notas (id, texto, evento_id, servico_id, caminho_arquivo, criado_em, atualizado_em) VALUES (401, ?1, 200, 100, NULL, '2026-01-01', '2026-01-01')",
        [&texto_longo],
    ).is_err(), "deveria ter falhado CHECK length(texto) <= 2000");

    // 7. estado_servico
    conn.execute(
        "INSERT INTO estado_servico (servico_id, estado, motivo, atualizado_em) VALUES (100, 'operacional', NULL, '2026-01-01')",
        [],
    ).expect("caso positivo estado_servico falhou");

    assert!(conn.execute(
        "INSERT INTO estado_servico (servico_id, estado, motivo, atualizado_em) VALUES (100, 'desconhecido', NULL, '2026-01-01')",
        [],
    ).is_err(), "deveria ter falhado CHECK estado");
}
