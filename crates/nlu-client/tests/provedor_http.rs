use ciclops_nlu_client::{ClienteNlu, ConfiguracaoNlu, ErroNlu, IntencaoClassificada};
use serde_json::json;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

async fn iniciar_servidor_falso(resposta_http: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("falha ao abrir listener de teste");
    let addr = listener.local_addr().expect("falha ao obter endereço local");

    tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = [0u8; 4096];
            // Consome a requisição (cabeçalhos/corpo) o suficiente para o cliente enviar.
            let _ = socket.read(&mut buf).await;
            let _ = socket.write_all(resposta_http.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });

    format!("http://{addr}")
}

fn resposta_chat_completions(conteudo: &str) -> String {
    let corpo = json!({
        "choices": [
            { "message": { "role": "assistant", "content": conteudo } }
        ]
    })
    .to_string();
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        corpo.len(),
        corpo
    )
}

#[tokio::test]
async fn classificar_intencao_com_sucesso() {
    let conteudo = r#"{"tipo":"estado_servico","nome":"nginx"}"#;
    let endpoint = iniciar_servidor_falso(resposta_chat_completions(conteudo)).await;
    let config = ConfiguracaoNlu::nova(endpoint, "modelo-teste").com_timeout(Duration::from_secs(2));
    let cliente = ClienteNlu::novo(config).expect("cliente deve ser criado");

    let intencao = cliente
        .classificar_intencao("qual é o estado do nginx?")
        .await
        .expect("classificação deve ter sucesso");

    assert_eq!(
        intencao,
        IntencaoClassificada::EstadoServico {
            nome: "nginx".to_string()
        }
    );
}

#[tokio::test]
async fn formular_resposta_com_sucesso() {
    let conteudo = "nginx está operacional desde 2026-11-20T10:00:00Z.";
    let endpoint = iniciar_servidor_falso(resposta_chat_completions(conteudo)).await;
    let config = ConfiguracaoNlu::nova(endpoint, "modelo-teste").com_timeout(Duration::from_secs(2));
    let cliente = ClienteNlu::novo(config).expect("cliente deve ser criado");

    let fatos = json!({
        "servicos": [{
            "nome": "nginx",
            "estado": "operacional",
            "motivo": null,
            "atualizado_em": "2026-11-20T10:00:00Z"
        }],
        "nao_encontrado": []
    });

    let resposta = cliente
        .formular_resposta(&fatos)
        .await
        .expect("formulação deve ter sucesso");

    assert_eq!(resposta, conteudo);
}

#[tokio::test]
async fn retorna_erro_quando_provedor_responde_status_de_erro() {
    let corpo = r#"{"erro":"falha interna"}"#;
    let resposta_http = format!(
        "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        corpo.len(),
        corpo
    );
    let endpoint = iniciar_servidor_falso(resposta_http).await;
    let config = ConfiguracaoNlu::nova(endpoint, "modelo-teste").com_timeout(Duration::from_secs(2));
    let cliente = ClienteNlu::novo(config).expect("cliente deve ser criado");

    let erro = cliente
        .classificar_intencao("qual é o estado do nginx?")
        .await
        .expect_err("deve falhar com status de erro");

    match erro {
        ErroNlu::StatusInesperado { status, .. } => assert_eq!(status, 500),
        outro => panic!("esperava StatusInesperado, recebeu: {outro:?}"),
    }
}

#[tokio::test]
async fn retorna_erro_quando_provedor_inacessivel() {
    // Reserva uma porta efêmera e a libera para garantir que nada esteja escutando.
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("falha ao abrir listener temporário");
    let addr = listener.local_addr().expect("falha ao obter endereço local");
    drop(listener);

    let endpoint = format!("http://{addr}");
    let config = ConfiguracaoNlu::nova(endpoint, "modelo-teste").com_timeout(Duration::from_millis(500));
    let cliente = ClienteNlu::novo(config).expect("cliente deve ser criado");

    let erro = cliente
        .formular_resposta(&json!({"servicos": [], "nao_encontrado": ["nginx"]}))
        .await
        .expect_err("deve falhar com provedor inacessível");

    assert!(
        matches!(erro, ErroNlu::ProvedorInacessivel(_) | ErroNlu::TempoEsgotado),
        "esperava erro de conexão/timeout, recebeu: {erro:?}"
    );
}

#[tokio::test]
async fn retorna_tempo_esgotado_quando_servidor_aceita_mas_nao_responde() {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("falha ao abrir listener temporário");
    let addr = listener.local_addr().expect("falha ao obter endereço local");

    tokio::spawn(async move {
        if let Ok((socket, _)) = listener.accept().await {
            // Mantém a conexão aberta sem jamais responder, para forçar timeout.
            let _socket = socket;
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    });

    let endpoint = format!("http://{addr}");
    let config = ConfiguracaoNlu::nova(endpoint, "modelo-teste").com_timeout(Duration::from_millis(100));
    let cliente = ClienteNlu::novo(config).expect("cliente deve ser criado");

    let erro = cliente
        .classificar_intencao("qual é o estado do nginx?")
        .await
        .expect_err("deve falhar por timeout");

    match erro {
        ErroNlu::TempoEsgotado => {}
        outro => panic!("esperava TempoEsgotado, recebeu: {outro:?}"),
    }
}
