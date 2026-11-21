//! Testes de integração da Capacidade 3 — Requisito 3 completo (design seção 15).
//!
//! O Requisito 3 fecha aqui, por três ângulos que os testes de unidade e de
//! fluxo (`fluxo_consulta.rs`, `ordem_nlu.rs`) não cobrem:
//!
//! 1. **Contrato do Núcleo no IPC**: `consultar_estado_estrutural` devolve
//!    `estado_estrutural` com fatos puros — o estado observado e a hora da
//!    última verificação — sem prosa e sem estado inferido (Req. 3.1, 3.2, 3.3).
//! 2. **Cadeia completa do quickbar**: variável de ambiente → provedor → fluxo →
//!    janela → Núcleo, exatamente como o binário monta (Req. 3.4).
//! 3. **Provedor indisponível**: um endpoint que recusa a conexão não impede a
//!    resposta determinística do fallback, e a resposta não trava (Req. 3.2).
//!
//! Nenhuma rede externa: o provedor de LLM é um servidor HTTP local efêmero
//! (ou um endpoint que recusa a conexão) e o Núcleo é o `ciclops-core` real
//! escutando num socket Unix temporário.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ciclops_core::ipc::servidor::{caminho_socket_em, ProcessadorDominio, ServidorIpc};
use ciclops_core::persistencia::abrir_conexao_memoria;
use ciclops_core::Consultas;
use ciclops_ipc_proto::{Estado, FiltroEstadoEstrutural, Mensagem};
use ciclops_nlu_client::ClienteNlu;
use ciclops_quickbar::configuracao::{
    provedor_nlu_do_ambiente, VARIAVEL_CHAVE_API, VARIAVEL_ENDPOINT, VARIAVEL_MODELO,
};
use ciclops_quickbar::fallback::RESPOSTA_NAO_ENTENDI;
use ciclops_quickbar::fluxo_consulta::{
    responder_pergunta, ConexaoNucleo, OrigemResposta, RespostaFluxo,
};
use ciclops_quickbar::janela::{EstadoJanela, Fase};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

/// Hora da última verificação observada do `nginx`.
const ATUALIZADO_NGINX: &str = "2026-11-20T10:00:00-03:00";
/// Hora da última verificação observada do `redis`.
const ATUALIZADO_REDIS: &str = "2026-11-20T10:05:00-03:00";
/// Teto de tempo da resposta quando o provedor de LLM está indisponível: o
/// fallback tem de responder sem travar a janela (Req. 3.4).
const LIMITE_RESPOSTA: Duration = Duration::from_secs(5);

// ---------------------------------------------------------------------------
// Harness: o Núcleo real, com estados já observados semeados.
// ---------------------------------------------------------------------------

/// Núcleo real (socket + handler de consulta) sobre um banco SQLite em memória.
///
/// Os dados semeados cobrem os três casos que importam para o Requisito 3:
/// `nginx` observado como operacional, `redis` observado com problema e
/// `postgres` **cadastrado mas nunca verificado** — sem linha em
/// `estado_servico`, ou seja, sem nenhum estado observado pelo Núcleo.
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
            "ciclops-quickbar-consulta-{}-{}",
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
                    (2, 'redis', 'http', '{{}}', 10, 5, 300, 1, '2026-01-01T00:00:00Z'),
                    (3, 'postgres', 'http', '{{}}', 10, 5, 300, 1, '2026-01-01T00:00:00Z');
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

// ---------------------------------------------------------------------------
// Harness: o provedor de LLM, sempre local.
// ---------------------------------------------------------------------------

/// Lê uma requisição HTTP completa (cabeçalho + corpo) do cliente `reqwest`.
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

/// Servidor HTTP local que imita um provedor de LLM: devolve uma resposta
/// pré-definida por conexão e guarda os corpos recebidos para as asserções.
///
/// Quando a fila de respostas acaba, o servidor devolve um erro 500 em vez de
/// ficar em silêncio: assim uma chamada inesperada termina logo, em vez de
/// deixar o cliente esperando até o tempo limite.
struct ProvedorHttpFalso {
    endpoint: String,
    requisicoes: Arc<Mutex<Vec<String>>>,
    tarefa: JoinHandle<()>,
}

impl ProvedorHttpFalso {
    async fn novo(respostas: Vec<String>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("abre listener HTTP efêmero");
        let endereco = listener.local_addr().expect("endereço local");
        let requisicoes = Arc::new(Mutex::new(Vec::new()));
        let capturas = requisicoes.clone();
        let mut respostas = respostas.into_iter();

        let tarefa = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let requisicao = ler_requisicao(&mut socket).await;
                capturas.lock().unwrap().push(requisicao);
                let resposta = respostas.next().unwrap_or_else(|| resposta_erro(500));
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

    fn requisicoes(&self) -> Vec<String> {
        self.requisicoes.lock().unwrap().clone()
    }
}

impl Drop for ProvedorHttpFalso {
    fn drop(&mut self) {
        self.tarefa.abort();
    }
}

/// Resposta de chat completions com o conteúdo informado.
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

/// Resposta de erro do provedor de teste.
fn resposta_erro(status: u16) -> String {
    let corpo = r#"{"erro":"falha no provedor de teste"}"#;
    format!(
        "HTTP/1.1 {status} Erro\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        corpo.len(),
        corpo
    )
}

/// Verdadeiro quando o endereço recusa a conexão (nada escutando na porta).
fn conexao_recusada(endereco: &str) -> bool {
    let alvo = endereco
        .trim_start_matches("http://")
        .parse::<std::net::SocketAddr>()
        .expect("endereço válido");
    std::net::TcpStream::connect_timeout(&alvo, Duration::from_millis(500)).is_err()
}

/// Endpoint de um provedor que **recusa a conexão**: a porta é aberta e fechada
/// em seguida, de modo que o `connect` do cliente falha na hora
/// (`ECONNREFUSED`), sem espera e sem rede externa.
///
/// A recusa é verificada de fato — se outro processo tiver tomado a porta no
/// meio do caminho, outra é sorteada: o que o teste precisa é da conexão
/// recusada, não de uma porta específica.
fn endpoint_recusando_conexao() -> String {
    for _ in 0..10 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("abre porta efêmera");
        let porta = listener.local_addr().expect("endereço do listener").port();
        drop(listener);

        let endpoint = format!("http://127.0.0.1:{porta}");
        if conexao_recusada(&endpoint) {
            return endpoint;
        }
    }
    panic!("não foi possível achar uma porta que recuse a conexão");
}

// ---------------------------------------------------------------------------
// Harness: a configuração do provedor lida do ambiente.
// ---------------------------------------------------------------------------

/// Travão dos testes que mexem nas variáveis de ambiente do processo: elas são
/// globais, então esses testes rodam um de cada vez.
static AMBIENTE: Mutex<()> = Mutex::new(());

/// Instala a configuração do provedor nas variáveis de ambiente e restaura o
/// valor anterior quando o guard cai — o `provedor_nlu_do_ambiente` do binário
/// lê exatamente estas variáveis.
struct ProvedorDoAmbiente {
    anteriores: Vec<(&'static str, Option<String>)>,
}

impl ProvedorDoAmbiente {
    /// Instala `endpoint` e `modelo` no ambiente (sem chave de API).
    fn instalar(endpoint: &str, modelo: &str) -> Self {
        let mut anteriores: Vec<(&'static str, Option<String>)> = Vec::new();
        for (nome, valor) in [
            (VARIAVEL_ENDPOINT, Some(endpoint.to_string())),
            (VARIAVEL_MODELO, Some(modelo.to_string())),
            (VARIAVEL_CHAVE_API, None),
        ] {
            anteriores.push((nome, std::env::var(nome).ok()));
            match valor {
                Some(valor) => std::env::set_var(nome, valor),
                None => std::env::remove_var(nome),
            }
        }
        Self { anteriores }
    }
}

impl Drop for ProvedorDoAmbiente {
    fn drop(&mut self) {
        for (nome, valor) in self.anteriores.iter() {
            match valor {
                Some(valor) => std::env::set_var(nome, valor),
                None => std::env::remove_var(nome),
            }
        }
    }
}

/// Configura o provedor nas variáveis de ambiente e devolve o cliente
/// correspondente — é o que o binário faz ao nascer (design 8.4).
///
/// O travão do ambiente é segurado só durante a configuração: o cliente já
/// carrega a configuração, o ambiente volta ao que era e o fluxo segue sem
/// nenhuma chamada ao provedor real.
fn cliente_do_ambiente(endpoint: &str) -> ClienteNlu {
    let _travão = AMBIENTE.lock().unwrap_or_else(|erro| erro.into_inner());
    let _configuracao = ProvedorDoAmbiente::instalar(endpoint, "modelo-teste");
    provedor_nlu_do_ambiente().expect("provedor configurado no ambiente")
}

// ---------------------------------------------------------------------------
// Helpers do teste.
// ---------------------------------------------------------------------------

/// Envia um `consultar_estado_estrutural` pelo socket do Núcleo e devolve a
/// linha NDJSON da resposta — o nível bruto do protocolo, sem passar pelo
/// cliente do quickbar.
fn consultar_por_ipc(
    nucleo: &NucleoTeste,
    id: &str,
    filtro: FiltroEstadoEstrutural,
) -> String {
    let mut socket = UnixStream::connect(&nucleo.caminho).expect("conecta ao socket do Núcleo");
    let pedido = Mensagem::ConsultarEstadoEstrutural {
        id: id.to_string(),
        filtro,
    };
    let mut linha = serde_json::to_string(&pedido).expect("serializa o pedido");
    linha.push('\n');
    socket.write_all(linha.as_bytes()).expect("envia o pedido");
    socket.flush().expect("descarrega o pedido");

    let mut leitor = BufReader::new(socket);
    let mut resposta = String::new();
    leitor.read_line(&mut resposta).expect("lê a resposta");
    resposta
}

/// Reproduz o caminho do binário: a pergunta sai da janela, o fluxo consulta o
/// Núcleo e a resposta volta para a mesma janela (Task 4.11).
async fn perguntar(
    nucleo: &NucleoTeste,
    pergunta: &str,
    provedor: Option<&ClienteNlu>,
) -> RespostaFluxo {
    let mut janela = EstadoJanela::nova();
    janela.pergunta = pergunta.to_string();
    assert_eq!(
        janela.iniciar_envio().as_deref(),
        Some(pergunta),
        "a janela deve entrar em Aguardando"
    );

    let mut conexao = nucleo.conectar();
    let resposta = responder_pergunta(pergunta, &mut conexao, provedor)
        .await
        .expect("o fluxo deve concluir");

    janela.exibir(resposta.clone());
    assert_eq!(janela.fase, Fase::Resposta, "a janela exibe a resposta");
    assert_eq!(
        janela.texto_exibido(),
        resposta.texto,
        "a janela exibe exatamente o texto do fluxo"
    );

    resposta
}

// ---------------------------------------------------------------------------
// 1. Contrato do Núcleo no IPC (Req. 3.1, 3.2, 3.3).
// ---------------------------------------------------------------------------

/// Contrato do Núcleo no IPC: a resposta traz o estado observado e a hora da
/// última verificação, e nada de prosa (Req. 3.1, 3.3).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nucleo_responde_por_ipc_com_fatos_puros_e_hora_da_verificacao() {
    let nucleo = NucleoTeste::novo().await;

    let linha = consultar_por_ipc(
        &nucleo,
        "t1",
        FiltroEstadoEstrutural::ServicoNome {
            servico_nome: "nginx".to_string(),
        },
    );

    let mensagem: Mensagem =
        serde_json::from_str(linha.trim()).expect("a resposta é uma mensagem do catálogo");
    match mensagem {
        Mensagem::EstadoEstrutural {
            id,
            servicos,
            nao_encontrado,
        } => {
            assert_eq!(id, "t1", "o id da resposta correlaciona com o pedido");
            assert_eq!(servicos.len(), 1, "apenas o serviço pedido volta");
            assert_eq!(servicos[0].nome, "nginx");
            assert_eq!(servicos[0].estado, Estado::Operacional);
            assert_eq!(
                servicos[0].atualizado_em, ATUALIZADO_NGINX,
                "a hora da última verificação acompanha o estado (Req. 3.3)"
            );
            assert!(
                nao_encontrado.is_empty(),
                "o serviço pedido existe: nada vai para `nao_encontrado`"
            );
        }
        outra => panic!("esperava estado_estrutural, recebeu {outra:?}"),
    }

    assert!(
        !linha.contains("está"),
        "o Núcleo responde com fatos, não com prosa (design 8.4, passo 4)"
    );
}

/// Serviço cadastrado mas nunca verificado: o Núcleo devolve o nome em
/// `nao_encontrado` e nenhum estado — nem no protocolo (Req. 3.2).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nucleo_nao_devolve_estado_para_servico_sem_verificacao_observada() {
    let nucleo = NucleoTeste::novo().await;

    // `postgres` está cadastrado, mas nunca foi verificado: não existe linha em
    // `estado_servico`, logo o Núcleo não tem nenhum estado observado dele.
    let linha = consultar_por_ipc(
        &nucleo,
        "t2",
        FiltroEstadoEstrutural::ServicoNome {
            servico_nome: "postgres".to_string(),
        },
    );

    let mensagem: Mensagem =
        serde_json::from_str(linha.trim()).expect("a resposta é uma mensagem do catálogo");
    match mensagem {
        Mensagem::EstadoEstrutural {
            servicos,
            nao_encontrado,
            ..
        } => {
            assert!(servicos.is_empty(), "nenhum estado sem observação");
            assert_eq!(
                nao_encontrado,
                vec!["postgres".to_string()],
                "o nome pedido volta em `nao_encontrado`"
            );
        }
        outra => panic!("esperava estado_estrutural, recebeu {outra:?}"),
    }

    for estado in [
        "operacional",
        "com_problema",
        "indisponivel",
        "verificando",
        "falha_verificar",
    ] {
        assert!(
            !linha.contains(estado),
            "estado inventado no IPC: {estado} (Req. 3.2)"
        );
    }
}

// ---------------------------------------------------------------------------
// 2. Cadeia completa do quickbar (Req. 3.1, 3.2, 3.3, 3.4).
// ---------------------------------------------------------------------------

/// Cadeia completa do quickbar com provedor configurado no ambiente: a
/// resposta cita a hora da última verificação e o fallback tem precedência
/// sobre o provedor (Req. 3.1, 3.3, 3.4).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pergunta_sobre_servico_cadastrado_cita_hora_da_ultima_verificacao() {
    let nucleo = NucleoTeste::novo().await;
    let provedor = ProvedorHttpFalso::novo(Vec::new()).await;

    let cliente = cliente_do_ambiente(&provedor.endpoint);

    let resposta = perguntar(&nucleo, "estado do nginx", Some(&cliente)).await;

    assert_eq!(resposta.origem, OrigemResposta::Fallback);
    assert_eq!(
        resposta.texto,
        format!("nginx está operacional desde {ATUALIZADO_NGINX}")
    );
    assert!(
        resposta.texto.contains(ATUALIZADO_NGINX),
        "a resposta cita a hora da última verificação (Req. 3.3)"
    );
    assert!(
        provedor.requisicoes().is_empty(),
        "com o provedor configurado, o fallback determinístico tem precedência (Req. 3.4)"
    );
}

/// Caminho com LLM ponta a ponta pela configuração do ambiente: os fatos da
/// segunda chamada vêm do Núcleo (estado observado e hora da verificação) e a
/// janela exibe a resposta (Req. 3.1, 3.3, 3.4).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn caminho_com_llm_usa_os_fatos_do_nucleo_e_cita_a_hora() {
    let nucleo = NucleoTeste::novo().await;

    let classificacao = resposta_chat_completions(r#"{"tipo":"estado_servico","nome":"nginx"}"#);
    let formulacao = resposta_chat_completions(&format!(
        "O nginx está operacional desde {ATUALIZADO_NGINX}."
    ));
    let provedor = ProvedorHttpFalso::novo(vec![classificacao, formulacao]).await;

    let cliente = cliente_do_ambiente(&provedor.endpoint);

    // Não casa com nenhum padrão do fallback: obriga as duas chamadas de LLM.
    let resposta = perguntar(&nucleo, "como anda o nginx hoje?", Some(&cliente)).await;

    assert_eq!(resposta.origem, OrigemResposta::Nlu);
    assert_eq!(
        resposta.texto,
        format!("O nginx está operacional desde {ATUALIZADO_NGINX}.")
    );

    let requisicoes = provedor.requisicoes();
    assert_eq!(requisicoes.len(), 2, "esperadas 2 chamadas HTTP");
    assert!(
        requisicoes[1].contains(ATUALIZADO_NGINX),
        "a segunda chamada recebe a hora da última verificação vinda do Núcleo (Req. 3.3)"
    );
    assert!(
        requisicoes[1].contains("operacional"),
        "a segunda chamada recebe o estado observado no Núcleo (Req. 3.1)"
    );
    assert!(
        requisicoes[1].contains("Nunca afirme"),
        "o prompt proíbe afirmar estados ausentes dos fatos (Req. 3.2)"
    );
}

/// Serviço sem dado observado (cadastrado e nunca verificado) e serviço
/// inexistente: a resposta diz "não tenho esse dado" e nenhum estado é
/// inventado (Req. 3.2, 3.3).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pergunta_sobre_servico_sem_estado_observado_diz_nao_tenho_esse_dado() {
    let nucleo = NucleoTeste::novo().await;
    let provedor = ProvedorHttpFalso::novo(Vec::new()).await;

    let cliente = cliente_do_ambiente(&provedor.endpoint);

    // Cadastrado, mas nunca verificado: o Núcleo não tem estado observado.
    let cadastrado = perguntar(&nucleo, "estado do postgres", Some(&cliente)).await;
    assert_eq!(cadastrado.texto, "não tenho esse dado: postgres");

    // Nem cadastrado: o Núcleo não tem o dado.
    let inexistente = perguntar(&nucleo, "estado do mongodb", Some(&cliente)).await;
    assert_eq!(inexistente.texto, "não tenho esse dado: mongodb");

    for texto in [&cadastrado.texto, &inexistente.texto] {
        for estado in [
            "operacional",
            "com problema",
            "indisponível",
            "em verificação",
            "falha na verificação",
        ] {
            assert!(
                !texto.contains(estado),
                "estado inventado na resposta: {estado} (Req. 3.2)"
            );
        }
        assert!(
            !texto.contains("desde"),
            "sem hora de verificação, porque não há verificação observada (Req. 3.3)"
        );
    }
}

// ---------------------------------------------------------------------------
// 3. Provedor indisponível: o fallback responde e a resposta não trava.
// ---------------------------------------------------------------------------

/// Provedor que recusa a conexão: o fallback determinístico ainda responde
/// com o fato observado, e a resposta não trava (Req. 3.1, 3.3, 3.4).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fallback_responde_com_provedor_recusando_conexao() {
    let nucleo = NucleoTeste::novo().await;

    let cliente = cliente_do_ambiente(&endpoint_recusando_conexao());

    let mut conexao = nucleo.conectar();
    let resposta = tokio::time::timeout(
        LIMITE_RESPOSTA,
        responder_pergunta("estado do nginx", &mut conexao, Some(&cliente)),
    )
    .await
    .expect("a resposta não pode travar com o provedor indisponível")
    .expect("o fluxo deve concluir");

    assert_eq!(resposta.origem, OrigemResposta::Fallback);
    assert_eq!(
        resposta.texto,
        format!("nginx está operacional desde {ATUALIZADO_NGINX}"),
        "o fallback determinístico ainda responde com o fato observado"
    );
}

/// Provedor que recusa a conexão e pergunta fora do fallback: a resposta fixa
/// entra sem travar e sem inventar estado (Req. 3.2, 3.4).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn provedor_recusando_conexao_nao_trava_e_nao_inventa_estado() {
    let nucleo = NucleoTeste::novo().await;

    let cliente = cliente_do_ambiente(&endpoint_recusando_conexao());

    // Pergunta fora dos padrões do fallback: sem o provedor, não há como
    // interpretá-la — a resposta fixa entra, sem travar e sem inventar estado.
    let mut conexao = nucleo.conectar();
    let resposta = tokio::time::timeout(
        LIMITE_RESPOSTA,
        responder_pergunta("como anda o nginx hoje?", &mut conexao, Some(&cliente)),
    )
    .await
    .expect("a resposta não pode travar com o provedor indisponível")
    .expect("o fluxo deve concluir");

    assert_eq!(resposta.origem, OrigemResposta::SemEntendimento);
    assert_eq!(resposta.texto, RESPOSTA_NAO_ENTENDI);
    assert!(
        !resposta.texto.contains("nginx"),
        "a resposta fixa não afirma estado de serviço algum"
    );
    // A resposta fixa menciona "indisponível" (o LLM), então as demais formas
    // de estado são as verificadas aqui.
    for estado in ["operacional", "com problema", "em verificação", "falha na verificação"] {
        assert!(
            !resposta.texto.contains(estado),
            "estado inventado na resposta: {estado} (Req. 3.2)"
        );
    }
}
