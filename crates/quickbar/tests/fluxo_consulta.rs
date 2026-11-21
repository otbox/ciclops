//! Testes de ponta a ponta do fluxo de pergunta por texto (design seção 8.4).
//!
//! O Núcleo é real: `ServidorIpc` + `ProcessadorDominio` + `Consultas` sobre um
//! banco SQLite em memória com as migrações da crate, escutando num socket
//! Unix temporário. O provedor de LLM é um servidor HTTP efêmero em loopback,
//! nunca um provedor externo; o caminho offline usa só o fallback determinístico.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ciclops_core::ipc::servidor::{caminho_socket_em, ProcessadorDominio, ServidorIpc};
use ciclops_core::persistencia::abrir_conexao_memoria;
use ciclops_core::Consultas;
use ciclops_nlu_client::{ClienteNlu, ConfiguracaoNlu, ErroNlu, IntencaoClassificada};
use ciclops_quickbar::decisao::ProvedorNlu;
use ciclops_quickbar::fallback::RESPOSTA_NAO_ENTENDI;
use ciclops_quickbar::fluxo_consulta::{
    responder_pergunta, ConexaoNucleo, OrigemResposta, RESPOSTA_FORA_DO_CATALOGO,
};
use ciclops_quickbar::janela::{EstadoJanela, Fase};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

const ATUALIZADO_NGINX: &str = "2026-11-20T10:00:00-03:00";
const ATUALIZADO_REDIS: &str = "2026-11-20T10:05:00-03:00";

/// Núcleo real (socket + handlers de consulta) com dados observados semeados.
struct NucleoTeste {
    _diretorio: PathBuf,
    caminho: PathBuf,
    tarefa: JoinHandle<()>,
}

impl NucleoTeste {
    async fn novo() -> Self {
        static CONTADOR: AtomicU64 = AtomicU64::new(0);

        // `/tmp` direto: um TMPDIR profundo pode estourar SUN_LEN no Linux.
        let diretorio = Path::new("/tmp").join(format!(
            "ciclops-quickbar-fluxo-{}-{}",
            std::process::id(),
            CONTADOR.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&diretorio).expect("cria diretório temporário");

        let conexao = abrir_conexao_memoria().expect("abre banco com migrações do Núcleo");
        conexao
            .execute_batch(&format!(
                "INSERT INTO servicos_monitorados
                    (id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, debounce_segundos, ativo, criado_em)
                 VALUES
                    (1, 'nginx', 'http', '{{}}', 10, 5, 300, 1, '2026-01-01T00:00:00Z'),
                    (2, 'redis', 'http', '{{}}', 10, 5, 300, 1, '2026-01-01T00:00:00Z');
                 INSERT INTO estado_servico (servico_id, estado, motivo, atualizado_em)
                 VALUES
                    (1, 'operacional', NULL, '{ATUALIZADO_NGINX}'),
                    (2, 'com_problema', 'latência alta', '{ATUALIZADO_REDIS}');"
            ))
            .expect("semear serviços e estados observados");

        let caminho = caminho_socket_em(&diretorio);
        let servidor = ServidorIpc::bind(&caminho).expect("abre o socket do Núcleo");
        let processador = Arc::new(ProcessadorDominio::new(Consultas::com_conexao(conexao)));
        let tarefa = tokio::spawn(servidor.aceitar_conexoes(processador));

        Self {
            _diretorio: diretorio,
            caminho,
            tarefa,
        }
    }

    fn conectar(&self) -> ConexaoNucleo {
        ConexaoNucleo::conectar(&self.caminho).expect("conecta ao socket do Núcleo")
    }
}

impl Drop for NucleoTeste {
    fn drop(&mut self) {
        self.tarefa.abort();
        let _ = std::fs::remove_dir_all(&self._diretorio);
    }
}

/// Provedor NLU determinístico que conta chamadas, para provar que o fallback
/// não aciona o LLM mesmo quando um provedor está configurado.
struct MockNlu {
    classificacoes: AtomicUsize,
    formulacoes: AtomicUsize,
}

impl MockNlu {
    fn novo() -> Self {
        Self {
            classificacoes: AtomicUsize::new(0),
            formulacoes: AtomicUsize::new(0),
        }
    }
}

impl ProvedorNlu for MockNlu {
    async fn classificar_intencao(&self, _pergunta: &str) -> Result<IntencaoClassificada, ErroNlu> {
        self.classificacoes.fetch_add(1, Ordering::SeqCst);
        Ok(IntencaoClassificada::EstadoServico {
            nome: "redis".to_string(),
        })
    }

    async fn formular_resposta(&self, _fatos: &Value) -> Result<String, ErroNlu> {
        self.formulacoes.fetch_add(1, Ordering::SeqCst);
        Ok("resposta do mock".to_string())
    }
}

/// Lê uma requisição HTTP completa (cabecalho + corpo) do cliente `reqwest`.
async fn ler_requisicao(socket: &mut TcpStream) -> String {
    let mut texto = String::new();
    let mut buffer = [0_u8; 4096];
    loop {
        let lidos = socket.read(&mut buffer).await.unwrap_or(0);
        if lidos == 0 {
            break;
        }
        texto.push_str(&String::from_utf8_lossy(&buffer[..lidos]));
        if let Some(fim_cabecalho) = texto.find("\r\n\r\n") {
            let tamanho = texto[..fim_cabecalho]
                .lines()
                .find_map(|linha| {
                    linha
                        .to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|valor| valor.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            if texto[fim_cabecalho + 4..].len() >= tamanho {
                break;
            }
        }
    }
    texto
}

/// Servidor HTTP local que devolve uma resposta pré-definida por conexão e
/// guarda os corpos recebidos para as asserções do caminho com LLM.
struct ProvedorHttpTeste {
    endpoint: String,
    requisicoes: Arc<Mutex<Vec<String>>>,
    tarefa: JoinHandle<()>,
}

impl ProvedorHttpTeste {
    async fn novo(respostas_http: Vec<String>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("abre listener HTTP efêmero");
        let endereco = listener.local_addr().expect("endereço local");
        let requisicoes = Arc::new(Mutex::new(Vec::new()));
        let capturas = requisicoes.clone();

        let tarefa = tokio::spawn(async move {
            for resposta in respostas_http {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let requisicao = ler_requisicao(&mut socket).await;
                capturas.lock().unwrap().push(requisicao);
                let _ = socket.write_all(resposta.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });

        Self {
            endpoint: format!("http://{endereco}"),
            requisicoes,
            tarefa,
        }
    }

    fn cliente(&self) -> ClienteNlu {
        ClienteNlu::novo(
            ConfiguracaoNlu::nova(self.endpoint.clone(), "modelo-teste")
                .com_timeout(Duration::from_secs(3)),
        )
        .expect("cria cliente NLU apontando para o servidor local")
    }

    fn requisicoes(&self) -> Vec<String> {
        self.requisicoes.lock().unwrap().clone()
    }
}

impl Drop for ProvedorHttpTeste {
    fn drop(&mut self) {
        self.tarefa.abort();
    }
}

fn resposta_chat_completions(conteudo: &str) -> String {
    let corpo = json!({
        "choices": [{ "message": { "role": "assistant", "content": conteudo } }]
    })
    .to_string();
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        corpo.len(),
        corpo
    )
}

fn resposta_erro(status: u16) -> String {
    let corpo = r#"{"erro":"falha no provedor de teste"}"#;
    format!(
        "HTTP/1.1 {status} Erro\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        corpo.len(),
        corpo
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fallback_offline_usa_nucleo_real_e_template_com_hora() {
    let nucleo = NucleoTeste::novo().await;
    let mut conexao = nucleo.conectar();

    let resposta = responder_pergunta("estado do nginx", &mut conexao, None::<&ClienteNlu>)
        .await
        .expect("fluxo offline deve concluir");

    assert_eq!(resposta.origem, OrigemResposta::Fallback);
    assert_eq!(
        resposta.texto,
        format!("nginx está operacional desde {ATUALIZADO_NGINX}")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fallback_com_llm_configurado_nao_chama_o_provedor() {
    let nucleo = NucleoTeste::novo().await;
    let mut conexao = nucleo.conectar();
    let mock = MockNlu::novo();

    let resposta = responder_pergunta("estado do nginx", &mut conexao, Some(&mock))
        .await
        .expect("fluxo deve concluir");

    assert_eq!(resposta.origem, OrigemResposta::Fallback);
    assert_eq!(
        resposta.texto,
        format!("nginx está operacional desde {ATUALIZADO_NGINX}")
    );
    assert_eq!(
        mock.classificacoes.load(Ordering::SeqCst),
        0,
        "fallback reconhecido não deve classificar via LLM"
    );
    assert_eq!(
        mock.formulacoes.load(Ordering::SeqCst),
        0,
        "fallback reconhecido não deve formular via LLM"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resumo_e_lista_de_problemas_sao_template_offline() {
    let nucleo = NucleoTeste::novo().await;
    let resumo = responder_pergunta("resumo", &mut nucleo.conectar(), None::<&ClienteNlu>)
        .await
        .expect("resumo deve concluir");
    assert_eq!(resumo.origem, OrigemResposta::Fallback);
    assert_eq!(
        resumo.texto,
        format!(
            "nginx está operacional desde {ATUALIZADO_NGINX}; redis está com problema desde {ATUALIZADO_REDIS}"
        )
    );

    let problemas = responder_pergunta(
        "o que está com problema",
        &mut nucleo.conectar(),
        None::<&ClienteNlu>,
    )
    .await
    .expect("lista deve concluir");
    assert_eq!(
        problemas.texto,
        format!("redis está com problema desde {ATUALIZADO_REDIS}")
    );
    assert!(
        !problemas.texto.contains("nginx"),
        "nginx não está com problema"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn servico_inexistente_nao_recebe_estado_inventado() {
    let nucleo = NucleoTeste::novo().await;
    let mut conexao = nucleo.conectar();

    let resposta = responder_pergunta("estado do postgres", &mut conexao, None::<&ClienteNlu>)
        .await
        .expect("consulta de serviço ausente deve concluir");

    assert_eq!(resposta.texto, "não tenho esse dado: postgres");
    for estado in ["operacional", "com problema", "indisponível"] {
        assert!(
            !resposta.texto.contains(estado),
            "estado inventado: {estado}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sem_fallback_e_sem_llm_devolve_resposta_fixa() {
    let nucleo = NucleoTeste::novo().await;
    let mut conexao = nucleo.conectar();

    let resposta = responder_pergunta(
        "por que o nginx caiu ontem?",
        &mut conexao,
        None::<&ClienteNlu>,
    )
    .await
    .expect("pergunta fora do fallback deve concluir sem LLM");

    assert_eq!(resposta.texto, RESPOSTA_NAO_ENTENDI);
    assert_eq!(resposta.origem, OrigemResposta::SemEntendimento);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn caminho_com_llm_classifica_consultar_e_formula_com_fatos_do_nucleo() {
    let nucleo = NucleoTeste::novo().await;
    let mut conexao = nucleo.conectar();

    let classificacao = resposta_chat_completions(r#"{"tipo":"estado_servico","nome":"nginx"}"#);
    let formulacao = resposta_chat_completions(&format!(
        "O nginx está operacional desde {ATUALIZADO_NGINX}."
    ));
    let provedor = ProvedorHttpTeste::novo(vec![classificacao, formulacao]).await;
    let cliente = provedor.cliente();

    // Não casa com nenhum padrão do fallback: obriga as duas chamadas de LLM.
    let resposta = responder_pergunta("como anda o nginx hoje?", &mut conexao, Some(&cliente))
        .await
        .expect("fluxo com LLM deve concluir");

    assert_eq!(resposta.origem, OrigemResposta::Nlu);
    assert_eq!(
        resposta.texto,
        format!("O nginx está operacional desde {ATUALIZADO_NGINX}.")
    );

    let requisicoes = provedor.requisicoes();
    assert_eq!(requisicoes.len(), 2, "esperadas 2 chamadas HTTP");
    assert!(
        requisicoes[0].contains("Você classifica"),
        "prompt de classificação ausente"
    );
    assert!(requisicoes[0].contains("como anda o nginx hoje?"));
    assert!(
        requisicoes[1].contains("Você formula"),
        "prompt de formulação ausente"
    );
    assert!(
        requisicoes[1].contains("Nunca afirme"),
        "prompt deve proibir estados ausentes dos fatos (Req. 3.2)"
    );
    assert!(
        requisicoes[1].contains(ATUALIZADO_NGINX),
        "segunda chamada deve receber os fatos reais do Núcleo"
    );
    assert!(
        requisicoes[1].contains("operacional"),
        "segunda chamada deve receber o estado observado"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn provedor_indisponivel_na_classificacao_devolve_resposta_fixa() {
    let nucleo = NucleoTeste::novo().await;
    let mut conexao = nucleo.conectar();
    let provedor = ProvedorHttpTeste::novo(vec![resposta_erro(500)]).await;
    let cliente = provedor.cliente();

    let resposta = responder_pergunta("como anda o nginx hoje?", &mut conexao, Some(&cliente))
        .await
        .expect("erro do provedor não deve derrubar o fluxo");

    assert_eq!(resposta.texto, RESPOSTA_NAO_ENTENDI);
    assert_eq!(resposta.origem, OrigemResposta::SemEntendimento);
    assert_eq!(provedor.requisicoes().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn falha_na_formulacao_cai_para_template_com_fatos_reais() {
    let nucleo = NucleoTeste::novo().await;
    let mut conexao = nucleo.conectar();

    let classificacao = resposta_chat_completions(r#"{"tipo":"estado_servico","nome":"nginx"}"#);
    let provedor = ProvedorHttpTeste::novo(vec![classificacao, resposta_erro(500)]).await;
    let cliente = provedor.cliente();

    let resposta = responder_pergunta("como anda o nginx hoje?", &mut conexao, Some(&cliente))
        .await
        .expect("falha na formulação não deve derrubar o fluxo");

    assert_eq!(resposta.origem, OrigemResposta::Nlu);
    assert_eq!(
        resposta.texto,
        format!("nginx está operacional desde {ATUALIZADO_NGINX}")
    );
    assert_eq!(provedor.requisicoes().len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pergunta_fora_do_catalogo_e_redirecionada_sem_segunda_chamada() {
    let nucleo = NucleoTeste::novo().await;
    let mut conexao = nucleo.conectar();

    let classificacao = resposta_chat_completions(r#"{"tipo":"fora_do_catalogo"}"#);
    let provedor = ProvedorHttpTeste::novo(vec![classificacao]).await;
    let cliente = provedor.cliente();

    let resposta = responder_pergunta("quem criou o nginx?", &mut conexao, Some(&cliente))
        .await
        .expect("fora do catálogo deve concluir");

    assert_eq!(resposta.texto, RESPOSTA_FORA_DO_CATALOGO);
    assert_eq!(resposta.origem, OrigemResposta::ForaDoCatalogo);
    assert_eq!(provedor.requisicoes().len(), 1);
}

// ---------------------------------------------------------------------------
// Caminho de exibição na janela (Task 4.11). O fluxo real alimenta o estado da
// janela exatamente como `main.rs` faz no eframe; a moldura em si depende de uma
// superfície gráfica e não é automatizada aqui (comentado no relatório).
// ---------------------------------------------------------------------------

/// Executa o fluxo com o Núcleo real e entrega o resultado ao estado da janela,
/// reproduzindo o caminho `fluxo -> RespostaFluxo -> EstadoJanela::exibir`.
async fn exibir_resposta(pergunta: &str) -> EstadoJanela {
    let nucleo = NucleoTeste::novo().await;
    let mut conexao = nucleo.conectar();
    let resposta = responder_pergunta(pergunta, &mut conexao, None::<&ClienteNlu>)
        .await
        .expect("fluxo deve concluir sem provedor de LLM");

    let mut janela = EstadoJanela::nova();
    janela.pergunta = pergunta.to_string();
    assert_eq!(
        janela.iniciar_envio().as_deref(),
        Some(pergunta),
        "o envio deve levar a janela a Aguardando"
    );
    assert_eq!(janela.fase, Fase::Aguardando);

    janela.exibir(resposta);
    janela
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn janela_exibe_resposta_de_servico_cadastrado_com_a_hora() {
    let janela = exibir_resposta("estado do nginx").await;

    assert_eq!(janela.fase, Fase::Resposta);
    assert_eq!(
        janela.texto_exibido(),
        format!("nginx está operacional desde {ATUALIZADO_NGINX}")
    );
    assert!(
        janela.texto_exibido().contains(ATUALIZADO_NGINX),
        "a hora da última verificação deve aparecer na janela (Req. 3.3)"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn janela_exibe_nao_tenho_esse_dado_para_servico_inexistente() {
    let janela = exibir_resposta("estado do postgres").await;

    assert_eq!(janela.fase, Fase::Resposta);
    assert_eq!(janela.texto_exibido(), "não tenho esse dado: postgres");
    for estado in ["operacional", "com problema", "indisponível"] {
        assert!(
            !janela.texto_exibido().contains(estado),
            "estado inventado exibido: {estado}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn janela_exibe_resposta_fixa_quando_nao_ha_entendimento() {
    let janela = exibir_resposta("por que o nginx caiu ontem?").await;

    assert_eq!(janela.fase, Fase::Resposta);
    assert_eq!(janela.texto_exibido(), RESPOSTA_NAO_ENTENDI);
}
