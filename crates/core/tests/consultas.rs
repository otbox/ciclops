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

/// Prova a integração ponta a ponta: um cliente que envia `consultar_estado_estrutural`
/// pelo socket recebe `estado_estrutural` com o `id` ecoado (tarefa 4.3 ligada ao
/// servidor da tarefa 4.2).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn consulta_por_socket_devolve_estado_estrutural() {
    use ciclops_core::ipc::consultas::Consultas;
    use ciclops_core::ipc::servidor::{
        caminho_socket_em, ProcessadorDominio, ProcessadorMensagens, ServidorIpc,
    };
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::UnixStream;
    use tokio::time::timeout;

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
    semear_estado(&conn, 1, "operacional", "2025-01-10T14:03:00-03:00");

    let processador: Arc<dyn ProcessadorMensagens> = Arc::new(ProcessadorDominio::new(
        Consultas::com_conexao(conn),
    ));

    static CONTADOR: AtomicU64 = AtomicU64::new(0);
    let diretorio = Path::new("/tmp").join(format!(
        "ciclops-consultas-{}-{}",
        std::process::id(),
        CONTADOR.fetch_add(1, Ordering::SeqCst)
    ));
    fs::create_dir_all(&diretorio).expect("cria diretório temporário do socket");
    let caminho = caminho_socket_em(&diretorio);

    let servidor = ServidorIpc::bind(&caminho).expect("abre o socket temporário");
    let tarefa = tokio::spawn(servidor.aceitar_conexoes(processador));

    let stream = timeout(Duration::from_secs(5), UnixStream::connect(&caminho))
        .await
        .expect("conexão não demorou além do limite")
        .expect("conectou ao socket temporário");
    let (leitura, mut escrita) = stream.into_split();

    let pedido = Mensagem::ConsultarEstadoEstrutural {
        id: "req-socket".to_string(),
        filtro: FiltroEstadoEstrutural::ServicoNome {
            servico_nome: "NGINX".to_string(),
        },
    };
    let linha = serde_json::to_string(&pedido).expect("serializa pedido");
    escrita
        .write_all(format!("{linha}\n").as_bytes())
        .await
        .expect("enviou pedido NDJSON");

    let mut resposta_linha = String::new();
    timeout(
        Duration::from_secs(5),
        BufReader::new(leitura).read_line(&mut resposta_linha),
    )
    .await
    .expect("resposta não demorou além do limite")
    .expect("leu a resposta");
    let resposta: Mensagem =
        serde_json::from_str(resposta_linha.trim_end()).expect("resposta é JSON válido");

    match resposta {
        Mensagem::EstadoEstrutural {
            id,
            servicos,
            nao_encontrado,
        } => {
            assert_eq!(id, "req-socket");
            assert_eq!(servicos.len(), 1);
            assert_eq!(servicos[0].nome, "Nginx");
            assert_eq!(servicos[0].estado, Estado::Operacional);
            assert_eq!(servicos[0].atualizado_em, "2025-01-10T14:03:00-03:00");
            assert!(nao_encontrado.is_empty());
        }
        outro => panic!("resposta inesperada: {outro:?}"),
    }

    tarefa.abort();
    let _ = fs::remove_dir_all(&diretorio);
}