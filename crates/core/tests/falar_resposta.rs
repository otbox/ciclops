//! Teste de integração do handler `falar_resposta` pelo socket Unix do Núcleo
//! (design seções 8.1/8.4, Requisitos 7.5 e 16.1).
//!
//! Diferente dos testes de unidade do módulo, aqui a mensagem percorre o caminho
//! real: `UnixStream` → `ServidorIpc` → `ProcessadorDominio` → handler. O efeito
//! é observado no coletor falso injetado no processador (a fila real de
//! `espeak-ng` só existirá nas tarefas 6.12/6.15).

use ciclops_core::atencao::{AcoesEmitir, ModoOperacaoMemoria};
use ciclops_core::ipc::consultas::Consultas;
use ciclops_core::ipc::falar_resposta::ColetorEfeitosFalso;
use ciclops_core::ipc::servidor::{caminho_socket_em, ProcessadorDominio, ServidorIpc};
use ciclops_core::modelo::ModoOperacao;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

const LIMIATE: Duration = Duration::from_secs(5);

/// Diretório temporário único por teste (caminho curto, dentro do limite `SUN_LEN`).
struct DiretorioTeste(PathBuf);

impl DiretorioTeste {
    fn novo() -> Self {
        static CONTADOR: AtomicU64 = AtomicU64::new(0);
        let caminho = Path::new("/tmp").join(format!(
            "ciclops-falar-resposta-{}-{}",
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

struct NucleoTeste {
    _diretorio: DiretorioTeste,
    caminho: PathBuf,
    tarefa: JoinHandle<()>,
    modo: ModoOperacaoMemoria,
    falas: ColetorEfeitosFalso,
}

impl NucleoTeste {
    async fn iniciar(voz_habilitada: bool) -> Self {
        Self::iniciar_com_modo(voz_habilitada, ModoOperacaoMemoria::new()).await
    }

    async fn iniciar_com_modo(voz_habilitada: bool, modo: ModoOperacaoMemoria) -> Self {
        let diretorio = DiretorioTeste::novo();
        let caminho = diretorio.caminho_socket();
        let servidor = ServidorIpc::bind(&caminho).expect("abre o socket temporário");

        let conexao = ciclops_core::persistencia::abrir_conexao_memoria()
            .expect("abre banco em memória com as migrações");
        let falas = ColetorEfeitosFalso::new();
        let processador = Arc::new(ProcessadorDominio::com_configuracao(
            Consultas::com_conexao(conexao),
            modo.clone(),
            voz_habilitada,
            falas.clone(),
        ));
        let tarefa = tokio::spawn(servidor.aceitar_conexoes(processador));

        Self {
            _diretorio: diretorio,
            caminho,
            tarefa,
            modo,
            falas,
        }
    }

    async fn conectar(&self) -> UnixStream {
        timeout(LIMIATE, UnixStream::connect(&self.caminho))
            .await
            .expect("conexão ao socket não demorou além do limite")
            .expect("conectou ao socket temporário")
    }
}

impl Drop for NucleoTeste {
    fn drop(&mut self) {
        self.tarefa.abort();
    }
}

async fn enviar_linha(escrita: &mut tokio::net::unix::OwnedWriteHalf, linha: &str) {
    escrita
        .write_all(format!("{linha}\n").as_bytes())
        .await
        .expect("enviou linha NDJSON");
    escrita.flush().await.expect("descarregou a linha NDJSON");
}

/// Espera o efeito atravessar a tarefa da conexão sem dormir um tempo fixo.
async fn esperar_efeitos(coletor: &ColetorEfeitosFalso, minimo: usize) -> Vec<AcoesEmitir> {
    let limite = Instant::now() + LIMIATE;
    loop {
        let efeitos = coletor.efeitos();
        if efeitos.len() >= minimo || Instant::now() >= limite {
            return efeitos;
        }
        sleep(Duration::from_millis(10)).await;
    }
}

async fn ler_resposta(leitor: &mut BufReader<tokio::net::unix::OwnedReadHalf>) -> Value {
    let mut linha = String::new();
    let tamanho = timeout(LIMIATE, leitor.read_line(&mut linha))
        .await
        .expect("resposta não demorou além do limite")
        .expect("leu a resposta");
    assert!(tamanho > 0, "o servidor fechou a conexão");
    serde_json::from_str(linha.trim_end()).expect("a resposta é um JSON válido")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn falar_resposta_pelo_socket_produz_efeito_e_mantem_conexao() {
    let nucleo = NucleoTeste::iniciar(true).await;
    let (leitura, mut escrita) = nucleo.conectar().await.into_split();
    let mut leitor = BufReader::new(leitura);

    // Normal + voz habilitada: o efeito de fala é registrado e nenhuma resposta
    // é enviada ao cliente (o cliente só pede, a decisão é do Núcleo).
    enviar_linha(
        &mut escrita,
        r#"{"tipo":"falar_resposta","id":"r-1","texto":"ola mundo"}"#,
    )
    .await;
    let efeitos = esperar_efeitos(&nucleo.falas, 1).await;
    assert_eq!(efeitos.len(), 1);
    assert_eq!(efeitos[0].resposta_falada.as_deref(), Some("ola mundo"));
    assert!(efeitos[0].notificacao_visual.is_none());
    assert!(efeitos[0].atualizacao_contagem.is_none());
    assert!(efeitos[0].recuperacao.is_none());

    // A conexão não foi derrubada pelo `falar_resposta`: uma mensagem malformada
    // (JSON válido, campo obrigatório `texto` ausente) ainda recebe o erro do
    // protocolo, com o `id` correlacionado ao pedido.
    enviar_linha(
        &mut escrita,
        r#"{"tipo":"falar_resposta","id":"quebrado"}"#,
    )
    .await;
    let erro = ler_resposta(&mut leitor).await;
    assert_eq!(erro["tipo"], "erro");
    assert_eq!(erro["id"], "quebrado");

    // Com o modo alterado no Núcleo (o cliente não decide), a mesma mensagem é
    // suprimida: nenhum efeito novo é registrado. A linha malformada seguinte
    // funciona como sincronização: a resposta de erro só chega depois que o
    // `falar_resposta` anterior foi processado na mesma conexão.
    nucleo.modo.definir(ModoOperacao::Silencioso);
    enviar_linha(
        &mut escrita,
        r#"{"tipo":"falar_resposta","id":"r-2","texto":"segredo"}"#,
    )
    .await;
    enviar_linha(
        &mut escrita,
        r#"{"tipo":"falar_resposta","id":"sync-2"}"#,
    )
    .await;
    assert_eq!(ler_resposta(&mut leitor).await["id"], "sync-2");
    assert_eq!(nucleo.falas.efeitos().len(), 1);

    assert!(!nucleo.tarefa.is_finished());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn falar_resposta_com_voz_desabilitada_nao_registra_efeito() {
    let nucleo = NucleoTeste::iniciar(false).await;
    let (leitura, mut escrita) = nucleo.conectar().await.into_split();
    let mut leitor = BufReader::new(leitura);

    enviar_linha(
        &mut escrita,
        r#"{"tipo":"falar_resposta","id":"r-3","texto":"silencio"}"#,
    )
    .await;
    // Sincroniza pelo protocolo: o erro só é devolvido após o processamento da
    // mensagem anterior na mesma conexão.
    enviar_linha(
        &mut escrita,
        r#"{"tipo":"falar_resposta","id":"sync-3"}"#,
    )
    .await;
    assert_eq!(ler_resposta(&mut leitor).await["id"], "sync-3");
    assert!(nucleo.falas.efeitos().is_empty());
    assert!(!nucleo.tarefa.is_finished());
}
