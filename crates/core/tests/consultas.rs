//! Testes de integração do handler `consultar_estado_estrutural` (Requisitos 3.1, 3.2, 3.3).

#[allow(dead_code)]
mod apoio;

use apoio::servicos_teste::inserir_servico_teste;
use ciclops_core::ipc::consultas::consultar_estado_estrutural;
use ciclops_core::modelo::AlvoColeta;
use ciclops_ipc_proto::{Estado, FiltroEstadoEstrutural, Mensagem};
use rusqlite::Connection;

fn abrir_banco() -> Connection {
    ciclops_core::persistencia::abrir_conexao_memoria().expect("abrir sqlite em memória")
}

fn semear_estado(conn: &Connection, servico_id: i64, estado: &str, atualizado_em: &str) {
    conn.execute(
        "INSERT INTO estado_servico (servico_id, estado, motivo, atualizado_em) VALUES (?1, ?2, NULL, ?3)",
        rusqlite::params![servico_id, estado, atualizado_em],
    )
    .expect("inserir estado_servico");
}

#[test]
fn filtro_por_nome_case_insensitive_e_multiplos() {
    let conn = abrir_banco();
    inserir_servico_teste(
        &conn,
        1,
        "Nginx",
        "processo",
        &AlvoColeta::Processo {
            nome_ou_pid: "nginx".into(),
        },
        60,
        10,
        None,
        true,
    );
    inserir_servico_teste(
        &conn,
        2,
        "nginx",
        "http",
        &AlvoColeta::RequisicaoHttp {
            url: "http://localhost".into(),
            metodo: "GET".into(),
            codigo_esperado: None,
        },
        60,
        10,
        None,
        true,
    );
    semear_estado(&conn, 1, "operacional", "2025-01-10T14:03:00-03:00");
    semear_estado(&conn, 2, "com_problema", "2025-01-10T14:05:00-03:00");

    let filtro = FiltroEstadoEstrutural::ServicoNome {
        servico_nome: "NGINX".to_string(),
    };
    let resposta = consultar_estado_estrutural(&conn, "req-1", &filtro);

    match resposta {
        Mensagem::EstadoEstrutural {
            id,
            servicos,
            nao_encontrado,
        } => {
            assert_eq!(id, "req-1");
            assert_eq!(servicos.len(), 2);
            assert!(nao_encontrado.is_empty());
            assert_eq!(servicos[0].estado, Estado::Operacional);
            assert_eq!(servicos[1].estado, Estado::ComProblema);
            assert_eq!(servicos[0].atualizado_em, "2025-01-10T14:03:00-03:00");
        }
        outro => panic!("resposta inesperada: {outro:?}"),
    }
}

#[test]
fn filtro_todos_retorna_todos_os_servicos() {
    let conn = abrir_banco();
    inserir_servico_teste(
        &conn,
        1,
        "nginx",
        "processo",
        &AlvoColeta::Processo {
            nome_ou_pid: "nginx".into(),
        },
        60,
        10,
        None,
        true,
    );
    inserir_servico_teste(
        &conn,
        2,
        "redis",
        "processo",
        &AlvoColeta::Processo {
            nome_ou_pid: "redis".into(),
        },
        60,
        10,
        None,
        true,
    );
    semear_estado(&conn, 1, "operacional", "2025-01-10T14:03:00-03:00");
    semear_estado(&conn, 2, "indisponivel", "2025-01-10T14:04:00-03:00");

    let filtro = FiltroEstadoEstrutural::Todos { todos: true };
    let resposta = consultar_estado_estrutural(&conn, "req-2", &filtro);

    match resposta {
        Mensagem::EstadoEstrutural {
            id,
            servicos,
            nao_encontrado,
        } => {
            assert_eq!(id, "req-2");
            assert_eq!(servicos.len(), 2);
            assert!(nao_encontrado.is_empty());
        }
        outro => panic!("resposta inesperada: {outro:?}"),
    }
}

#[test]
fn sem_correspondencia_retorna_vazio_e_nao_encontrado() {
    let conn = abrir_banco();
    inserir_servico_teste(
        &conn,
        1,
        "nginx",
        "processo",
        &AlvoColeta::Processo {
            nome_ou_pid: "nginx".into(),
        },
        60,
        10,
        None,
        true,
    );
    semear_estado(&conn, 1, "operacional", "2025-01-10T14:03:00-03:00");

    let filtro = FiltroEstadoEstrutural::ServicoNome {
        servico_nome: "redis".to_string(),
    };
    let resposta = consultar_estado_estrutural(&conn, "req-3", &filtro);

    match resposta {
        Mensagem::EstadoEstrutural {
            id,
            servicos,
            nao_encontrado,
        } => {
            assert_eq!(id, "req-3");
            assert!(servicos.is_empty());
            assert_eq!(nao_encontrado, vec!["redis".to_string()]);
        }
        outro => panic!("resposta inesperada: {outro:?}"),
    }
}