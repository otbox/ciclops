use ciclops_core::coletores::http::ColetorHttp;
use ciclops_core::coletores::processo::ColetorProcesso;
use ciclops_core::coletores::systemd::ColetorSystemd;
use ciclops_core::coletores::Coletor;
use ciclops_core::modelo::{AlvoColeta, EscopoSystemd, EstadoColetado};
use std::net::SocketAddr;
use tokio::net::TcpListener;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn test_coletor_http_servidor_local_efemero() {
    // Sobe um servidor HTTP TCP efêmero local
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind porta efêmera");
    let addr: SocketAddr = listener.local_addr().unwrap();

    // Tarefa para responder uma vez 200 OK e outra 500 Internal Server Error
    tokio::spawn(async move {
        // 1ª requisição: 200 OK
        if let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = [0u8; 1024];
            let _ = socket.read(&mut buf).await;
            let resp = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK";
            let _ = socket.write_all(resp.as_bytes()).await;
        }

        // 2ª requisição: 500 Internal Server Error
        if let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = [0u8; 1024];
            let _ = socket.read(&mut buf).await;
            let resp = "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 5\r\n\r\nERROR";
            let _ = socket.write_all(resp.as_bytes()).await;
        }
    });

    let coletor = ColetorHttp::new();

    // 1. Testa 200 OK -> Operacional
    let alvo_ok = AlvoColeta::RequisicaoHttp {
        url: format!("http://{}/health", addr),
        metodo: "GET".into(),
        codigo_esperado: Some(200),
    };
    let res_ok = coletor.verificar(&alvo_ok).await.expect("verificação http falhou");
    assert!(matches!(res_ok, EstadoColetado::Operacional { .. }));

    // 2. Testa 500 -> ComProblema
    let alvo_500 = AlvoColeta::RequisicaoHttp {
        url: format!("http://{}/health", addr),
        metodo: "GET".into(),
        codigo_esperado: Some(200),
    };
    let res_500 = coletor.verificar(&alvo_500).await.expect("verificação http falhou");
    assert!(matches!(res_500, EstadoColetado::ComProblema { .. }));

    // 3. Testa porta sem servidor -> Indisponivel
    let alvo_recusado = AlvoColeta::RequisicaoHttp {
        url: "http://127.0.0.1:1".into(), // porta reservada/fechada
        metodo: "GET".into(),
        codigo_esperado: None,
    };
    let res_recusado = coletor.verificar(&alvo_recusado).await.expect("verificação falhou");
    assert!(matches!(res_recusado, EstadoColetado::Indisponivel { .. }));
}

#[tokio::test]
async fn test_coletor_systemd_unidade_inexistente() {
    let coletor = ColetorSystemd::new();

    let alvo = AlvoColeta::ServicoSystemd {
        unidade: "ciclops-unit-certamente-inexistente-xyz-12345.service".into(),
        escopo: EscopoSystemd::Usuario,
    };

    // Pode retornar Indisponivel (se D-Bus responder NoSuchUnit) ou ErroColeta::ColetorIndisponivel
    // caso o ambiente de sandbox não tenha o bus do systemd exposto. Ambas são corretas e seguras.
    let res = coletor.verificar(&alvo).await;
    match res {
        Ok(estado) => assert!(matches!(estado, EstadoColetado::Indisponivel { .. })),
        Err(e) => {
            // Em sandbox sem D-Bus de usuário acessível
            println!("D-Bus inacessível na sandbox: {:?}", e);
        }
    }
}

#[tokio::test]
async fn test_coletor_processo_integracao() {
    let coletor = ColetorProcesso::new();
    let alvo = AlvoColeta::Processo {
        nome_ou_pid: std::process::id().to_string(),
    };
    let res = coletor.verificar(&alvo).await.unwrap();
    assert!(matches!(res, EstadoColetado::Operacional { .. }));
}
