//! Teste de integração do transporte NDJSON sobre socket Unix (design seções 8.1 e 12).
//!
//! Os testes usam `tokio::net::UnixStream` real contra um socket criado num diretório
//! temporário, sem substituir o servidor por mocks: o que se verifica é o caminho
//! completo de rede local (bind → accept → linha NDJSON → handler → resposta).

use async_trait::async_trait;
use ciclops_core::ipc::servidor::{caminho_socket_em, ProcessadorMensagens, ServidorIpc};
use ciclops_ipc_proto::Mensagem;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::UnixStream;
use tokio::task::JoinHandle;
use tokio::time::{timeout, Duration};

const LIMIATE: Duration = Duration::from_secs(5);

/// Diretório temporário único por teste, sem depender de nenhuma crate de teste externa.
///
/// Usa `/tmp` diretamente em vez de `std::env::temp_dir()`: um `TMPDIR` profundo pode
/// estourar o limite `SUN_LEN` do caminho de um socket Unix (108 bytes no Linux).
struct DiretorioTeste(PathBuf);

impl DiretorioTeste {
    fn novo() -> Self {
        static CONTADOR: AtomicU64 = AtomicU64::new(0);
        let caminho = Path::new("/tmp").join(format!(
            "ciclops-ipc-{}-{}",
            std::process::id(),
            CONTADOR.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&caminho).expect("cria diretório temporário do socket");
        Self(caminho)
    }

    fn caminho_socket(&self) -> PathBuf {
        caminho_socket_em(&self.0)
    }
}

impl Drop for DiretorioTeste {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Handler de teste: responde a `comando_texto` com um eco e guarda todas as mensagens
/// válidas recebidas, provando que o payload chega intacto ao processador.
#[derive(Default)]
struct ProcessadorEco {
    recebidas: Arc<Mutex<Vec<Mensagem>>>,
}

#[async_trait]
impl ProcessadorMensagens for ProcessadorEco {
    async fn processar(&self, mensagem: Mensagem) -> Vec<Mensagem> {
        self.recebidas.lock().unwrap().push(mensagem.clone());
        match mensagem {
            Mensagem::ComandoTexto { id, texto } => vec![Mensagem::Resposta {
                id,
                texto: format!("eco: {texto}"),
            }],
            _ => Vec::new(),
        }
    }
}

/// Servidor real com socket temporário e o handler de teste injetado.
struct ServidorTeste {
    _diretorio: DiretorioTeste,
    caminho: PathBuf,
    tarefa: JoinHandle<()>,
    recebidas: Arc<Mutex<Vec<Mensagem>>>,
}

impl ServidorTeste {
    async fn iniciar() -> Self {
        let diretorio = DiretorioTeste::novo();
        let caminho = diretorio.caminho_socket();
        let servidor = ServidorIpc::bind(&caminho).expect("abre o socket temporário");
        assert_eq!(servidor.caminho(), caminho);

        let recebidas = Arc::new(Mutex::new(Vec::new()));
        let processador = Arc::new(ProcessadorEco {
            recebidas: recebidas.clone(),
        });
        let tarefa = tokio::spawn(servidor.aceitar_conexoes(processador));
        Self {
            _diretorio: diretorio,
            caminho,
            tarefa,
            recebidas,
        }
    }

    async fn conectar(&self) -> UnixStream {
        timeout(LIMIATE, UnixStream::connect(&self.caminho))
            .await
            .expect("conexão ao socket não demorou além do limite")
            .expect("conectou ao socket temporário")
    }

    fn recebidas(&self) -> Vec<Mensagem> {
        self.recebidas.lock().unwrap().clone()
    }
}

impl Drop for ServidorTeste {
    fn drop(&mut self) {
        self.tarefa.abort();
    }
}

async fn enviar_linha(escrita: &mut OwnedWriteHalf, linha: &str) {
    escrita
        .write_all(format!("{linha}\n").as_bytes())
        .await
        .expect("enviou linha NDJSON");
}

/// Lê uma resposta com limite de tempo: um travamento no servidor falha o teste em vez
/// de pendurar a suíte.
async fn ler_resposta(leitor: &mut BufReader<OwnedReadHalf>) -> Value {
    let mut linha = String::new();
    let tamanho = timeout(LIMIATE, leitor.read_line(&mut linha))
        .await
        .expect("resposta não demorou além do limite")
        .expect("leu a resposta");
    assert!(tamanho > 0, "o servidor fechou a conexão");
    serde_json::from_str(linha.trim_end()).expect("a resposta é um JSON válido")
}

#[test]
fn caminho_do_socket_segue_o_diretorio_de_runtime() {
    assert_eq!(
        caminho_socket_em("/run/user/1000"),
        Path::new("/run/user/1000/ciclops/core.sock")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn conexoes_simultaneas_recebem_respostas_e_mensagens_validas_chegam_ao_handler() {
    let servidor = ServidorTeste::iniciar().await;
    let (leitura_a, mut escrita_a) = servidor.conectar().await.into_split();
    let (leitura_b, mut escrita_b) = servidor.conectar().await.into_split();

    // O `\n` no texto é um escape JSON: não pode virar quebra de linha no NDJSON.
    enviar_linha(
        &mut escrita_a,
        r#"{"tipo":"comando_texto","id":"a-1","texto":"linha 1\nlinha 2"}"#,
    )
    .await;
    enviar_linha(
        &mut escrita_b,
        r#"{"tipo":"comando_texto","id":"b-1","texto":"oi"}"#,
    )
    .await;

    let mut leitor_a = BufReader::new(leitura_a);
    let mut leitor_b = BufReader::new(leitura_b);
    let resposta_a = ler_resposta(&mut leitor_a).await;
    let resposta_b = ler_resposta(&mut leitor_b).await;

    assert_eq!(resposta_a["tipo"], "resposta");
    assert_eq!(resposta_a["id"], "a-1");
    assert_eq!(resposta_a["texto"], "eco: linha 1\nlinha 2");
    assert_eq!(resposta_b["tipo"], "resposta");
    assert_eq!(resposta_b["id"], "b-1");
    assert_eq!(resposta_b["texto"], "eco: oi");

    let recebidas = servidor.recebidas();
    assert_eq!(recebidas.len(), 2);
    assert!(recebidas.contains(&Mensagem::ComandoTexto {
        id: "a-1".to_string(),
        texto: "linha 1\nlinha 2".to_string(),
    }));
    assert!(recebidas.contains(&Mensagem::ComandoTexto {
        id: "b-1".to_string(),
        texto: "oi".to_string(),
    }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mensagens_invalidas_geram_erro_com_id_sem_derrubar_conexao_nem_servidor() {
    let servidor = ServidorTeste::iniciar().await;
    let (leitura, mut escrita) = servidor.conectar().await.into_split();
    let mut leitor = BufReader::new(leitura);

    // `tipo` fora do catálogo: é um JSON válido, mas não uma Mensagem conhecida.
    enviar_linha(
        &mut escrita,
        r#"{"tipo":"tipo_inexistente","id":"desconhecido-1"}"#,
    )
    .await;
    let erro_tipo = ler_resposta(&mut leitor).await;
    assert_eq!(erro_tipo["tipo"], "erro");
    assert_eq!(erro_tipo["id"], "desconhecido-1");
    assert!(erro_tipo["mensagem"]
        .as_str()
        .unwrap()
        .contains("tipo_inexistente"));

    // JSON válido, mensagem malformada: falta o campo obrigatório `texto`.
    enviar_linha(&mut escrita, r#"{"tipo":"comando_texto","id":"ruim-1"}"#).await;
    let erro_campo = ler_resposta(&mut leitor).await;
    assert_eq!(erro_campo["tipo"], "erro");
    assert_eq!(erro_campo["id"], "ruim-1");

    // JSON sintaticamente inválido: não há `id` para correlacionar, mas ainda assim
    // chega uma resposta `erro` e a conexão segue utilizável.
    enviar_linha(&mut escrita, r#"{"tipo":"comando_texto","id":"quebrado"#).await;
    let erro_json = ler_resposta(&mut leitor).await;
    assert_eq!(erro_json["tipo"], "erro");
    assert_eq!(erro_json["id"], "");

    // Linhas em branco são ignoradas sem consumir uma resposta.
    enviar_linha(&mut escrita, "").await;

    enviar_linha(
        &mut escrita,
        r#"{"tipo":"comando_texto","id":"ok-1","texto":"ainda vivo"}"#,
    )
    .await;
    let resposta = ler_resposta(&mut leitor).await;
    assert_eq!(resposta["tipo"], "resposta");
    assert_eq!(resposta["id"], "ok-1");
    assert_eq!(resposta["texto"], "eco: ainda vivo");

    // O laço de accept também continua vivo: um novo cliente é atendido normalmente.
    let (leitura_outro, mut escrita_outro) = servidor.conectar().await.into_split();
    enviar_linha(
        &mut escrita_outro,
        r#"{"tipo":"comando_texto","id":"outro-1","texto":"oi"}"#,
    )
    .await;
    let mut leitor_outro = BufReader::new(leitura_outro);
    assert_eq!(ler_resposta(&mut leitor_outro).await["id"], "outro-1");
    assert!(!servidor.tarefa.is_finished());
}
