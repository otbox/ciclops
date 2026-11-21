//! Testes de integração do fluxo de treino da Palavra_Chave pelo IPC (tarefa 6.3).
//!
//! O cliente fala com o `ServidorIpc` real por NDJSON; o `ProcessadorDominio`
//! encaminha `treinar_palavra_chave` ao handler, que decodifica o Base64, treina
//! com o motor da tarefa 6.2 e persiste o blob binário fora do SQLite.
//! Áudio sintético e determinístico: voz real não é reproduzível no CI.

use base64::Engine;
use ciclops_core::ipc::consultas::Consultas;
use ciclops_core::ipc::servidor::{
    caminho_socket_em, ProcessadorDominio, ProcessadorMensagens, ServidorIpc,
};
use ciclops_core::ipc::treino_palavra_chave::TreinoPalavraChave;
use ciclops_core::voz::wakeword::wav_pcm16;
use ciclops_ipc_proto::Mensagem;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::time::timeout;

const LIMIATE: Duration = Duration::from_secs(20);

/// Diretório temporário único por teste; usa `/tmp` direto para não estourar
/// `SUN_LEN` no caminho do socket Unix.
struct DiretorioTeste(PathBuf);

impl DiretorioTeste {
    fn novo() -> Self {
        static CONTADOR: AtomicU64 = AtomicU64::new(0);
        let caminho = Path::new("/tmp").join(format!(
            "ciclops-treino-ipc-{}-{}",
            std::process::id(),
            CONTADOR.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&caminho).expect("cria diretório temporário");
        Self(caminho)
    }

    fn socket(&self) -> PathBuf {
        caminho_socket_em(&self.0)
    }

    fn modelo(&self) -> PathBuf {
        self.0.join("wakeword.model")
    }
}

impl Drop for DiretorioTeste {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Tom com envelope suave, três gravações de ~1,2 s (WAV PCM16 16 kHz mono).
fn amostras_sinteticas() -> Vec<String> {
    fn tom(duracao: f64, frequencia: f32, fase: f32) -> Vec<i16> {
        let total = (duracao * 16_000.0) as usize;
        (0..total)
            .map(|i| {
                let t = i as f32 / 16_000.0;
                let entrada = (t / 0.05).min(1.0);
                let saida = ((duracao as f32 - t) / 0.05).min(1.0);
                let envoltoria = entrada.max(0.0) * saida.max(0.0);
                let valor = (2.0 * std::f32::consts::PI * frequencia * t + fase).sin()
                    * 9_000.0
                    * envoltoria;
                valor as i16
            })
            .collect()
    }

    [(1.2, 320.0, 0.0), (1.3, 322.0, 0.4), (1.1, 318.0, 0.8)]
        .iter()
        .map(|(duracao, frequencia, fase)| {
            let wav = wav_pcm16(&tom(*duracao, *frequencia, *fase));
            base64::engine::general_purpose::STANDARD.encode(wav)
        })
        .collect()
}

/// Inicia um servidor real com o handler de treino apontando para um blob isolado.
async fn iniciar(diretorio: &DiretorioTeste) -> tokio::task::JoinHandle<()> {
    let conn = ciclops_core::persistencia::abrir_conexao_memoria().expect("sqlite em memória");
    let treino = TreinoPalavraChave::com_caminho_modelo(diretorio.modelo());
    let processador: Arc<dyn ProcessadorMensagens> = Arc::new(ProcessadorDominio::com_treino(
        Consultas::com_conexao(conn),
        treino,
    ));
    let servidor = ServidorIpc::bind(&diretorio.socket()).expect("bind do socket temporário");
    tokio::spawn(servidor.aceitar_conexoes(processador))
}

async fn enviar_e_ler(socket: &Path, pedido: Mensagem) -> Mensagem {
    let stream = timeout(LIMIATE, UnixStream::connect(socket))
        .await
        .expect("conexão dentro do limite")
        .expect("conectou ao socket");
    let (leitura, mut escrita) = stream.into_split();
    let linha = serde_json::to_string(&pedido).expect("serializa pedido");
    escrita
        .write_all(format!("{linha}\n").as_bytes())
        .await
        .expect("enviou pedido NDJSON");
    let mut resposta = String::new();
    timeout(LIMIATE, BufReader::new(leitura).read_line(&mut resposta))
        .await
        .expect("resposta dentro do limite")
        .expect("leu resposta");
    serde_json::from_str(resposta.trim()).expect("resposta é JSON válido")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tres_amostras_sinteticas_treinam_e_persistem_modelo() {
    let diretorio = DiretorioTeste::novo();
    let tarefa = iniciar(&diretorio).await;

    let resposta = enviar_e_ler(
        &diretorio.socket(),
        Mensagem::TreinarPalavraChave {
            id: "req-ok".to_string(),
            amostras: amostras_sinteticas(),
        },
    )
    .await;

    assert_eq!(
        resposta,
        Mensagem::PalavraChaveTreinada {
            id: "req-ok".to_string()
        }
    );
    assert!(
        diretorio.modelo().is_file(),
        "o blob binário deve ser persistido fora do SQLite"
    );

    tarefa.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn poucas_amostras_sao_rejeitadas_com_motivo_e_sem_modelo() {
    let diretorio = DiretorioTeste::novo();
    let tarefa = iniciar(&diretorio).await;

    let resposta = enviar_e_ler(
        &diretorio.socket(),
        Mensagem::TreinarPalavraChave {
            id: "req-poucas".to_string(),
            amostras: vec!["AAAA".to_string(); 2],
        },
    )
    .await;

    match resposta {
        Mensagem::Erro { id, mensagem } => {
            assert_eq!(id, "req-poucas");
            assert!(mensagem.contains("3"), "motivo claro: {mensagem}");
        }
        outro => panic!("esperado erro, obtido {outro:?}"),
    }
    assert!(!diretorio.modelo().exists(), "modelo inválido não pode ser gravado");

    tarefa.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn base64_invalido_e_rejeitado_com_motivo_e_sem_modelo() {
    let diretorio = DiretorioTeste::novo();
    let tarefa = iniciar(&diretorio).await;

    let mut amostras = amostras_sinteticas();
    amostras[0] = "!!!base64-invalido!!!".to_string();
    let resposta = enviar_e_ler(
        &diretorio.socket(),
        Mensagem::TreinarPalavraChave {
            id: "req-b64".to_string(),
            amostras,
        },
    )
    .await;

    match resposta {
        Mensagem::Erro { id, mensagem } => {
            assert_eq!(id, "req-b64");
            assert!(
                mensagem.to_lowercase().contains("base64"),
                "motivo claro: {mensagem}"
            );
        }
        outro => panic!("esperado erro, obtido {outro:?}"),
    }
    assert!(!diretorio.modelo().exists(), "modelo inválido não pode ser gravado");

    tarefa.abort();
}
