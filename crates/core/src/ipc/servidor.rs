//! Servidor do socket Unix do Núcleo (design seção 8.1 — "Transporte e protocolo").
//!
//! O socket fica em `$XDG_RUNTIME_DIR/ciclops/core.sock` e usa NDJSON: cada linha é um
//! objeto JSON com o discriminador `tipo` (catálogo em `ciclops_ipc_proto::Mensagem`).
//! `serde_json` escapa qualquer `\n` literal dentro de strings, então uma linha nunca
//! divide um objeto.
//!
//! Cada conexão é atendida por uma tarefa independente. Uma mensagem malformada (ou com
//! `tipo` desconhecido) recebe uma resposta `{"tipo":"erro", ...}` com o `id` da mensagem,
//! sem derrubar a conexão, o laço de `accept` ou o processo (design seção 12, tabela
//! "Mensagens IPC recebidas pelo Núcleo").

use crate::ipc::consultas::Consultas;
use crate::ipc::treino_palavra_chave::TreinoPalavraChave;
use crate::voz::wakeword::MotorWakeWord;
use async_trait::async_trait;
use ciclops_ipc_proto::Mensagem;
use serde_json::Value;
use std::fs;
use std::io;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream as UnixStreamSincrono;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::OwnedWriteHalf;
use tokio::net::{UnixListener, UnixStream};
use tracing::{debug, error, info};

/// Diretório relativo ao diretório de runtime e nome do arquivo do socket (design seção 8.1).
const DIRETORIO_SOCKET: &str = "ciclops";
const NOME_SOCKET: &str = "core.sock";

/// Monta o caminho do socket dentro de um diretório de runtime já escolhido.
pub fn caminho_socket_em(diretorio_runtime: impl AsRef<Path>) -> PathBuf {
    diretorio_runtime
        .as_ref()
        .join(DIRETORIO_SOCKET)
        .join(NOME_SOCKET)
}

/// Caminho canônico do socket: `$XDG_RUNTIME_DIR/ciclops/core.sock` (design seção 8.1).
///
/// Quando `XDG_RUNTIME_DIR` não está definida ou está vazia — por exemplo num shell de
/// desenvolvimento fora da sessão gráfica — usa `std::env::temp_dir()` como fallback.
/// Isso é documentado aqui para deixar claro que a ausência da variável não é um erro:
/// o IPC continua acessível, desde que cliente e Núcleo usem a mesma resolução.
pub fn caminho_socket_padrao() -> PathBuf {
    let diretorio_runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|valor| !valor.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);

    caminho_socket_em(diretorio_runtime)
}

/// Ponto de extensão para os handlers de domínio (tarefas 4.3 em diante).
///
/// A chamada acontece na tarefa da conexão, dentro do runtime tokio, sem bloquear o laço
/// que aceita novas conexões. As mensagens devolvidas são escritas ao cliente na mesma
/// conexão, na ordem em que foram produzidas.
#[async_trait]
pub trait ProcessadorMensagens: Send + Sync {
    /// Processa uma mensagem válida e devolve as respostas a enviar ao cliente.
    async fn processar(&self, mensagem: Mensagem) -> Vec<Mensagem>;
}

/// Processador usado no bootstrap: o transporte e o tratamento de erros de protocolo já
/// funcionam, mas os handlers de domínio ainda não existem (tarefa 4.3).
pub struct ProcessadorPadrao;

#[async_trait]
impl ProcessadorMensagens for ProcessadorPadrao {
    async fn processar(&self, mensagem: Mensagem) -> Vec<Mensagem> {
        debug!(
            ?mensagem,
            "Mensagem IPC válida recebida (sem handler de domínio)"
        );
        Vec::new()
    }
}

/// Processador de domínio usado no bootstrap do Núcleo.
///
/// Encaminha `consultar_estado_estrutural` ao handler da tarefa 4.3, que **apenas lê**
/// `servicos_monitorados`/`estado_servico` (nunca toca em `eventos`/`alertas`, cujo
/// único escritor é o `Motor_Eventos`). As demais mensagens mantêm o comportamento de
/// log do [`ProcessadorPadrao`].
pub struct ProcessadorDominio {
    consultas: Consultas,
    treino: TreinoPalavraChave,
}

impl ProcessadorDominio {
    /// Cria o processador com o handler de consultas já configurado com a conexão
    /// SQLite compartilhada (a mesma injetada no resto do Núcleo).
    pub fn new(consultas: Consultas) -> Self {
        Self {
            consultas,
            treino: TreinoPalavraChave::new(),
        }
    }

    /// Cria o processador com um handler de treino explícito (permite recarregar
    /// o motor de wake word em execução após o treino).
    pub fn com_treino(consultas: Consultas, treino: TreinoPalavraChave) -> Self {
        Self { consultas, treino }
    }

    /// Cria o processador ligando um motor de wake word compartilhado.
    pub fn com_motor(consultas: Consultas, motor: Arc<Mutex<MotorWakeWord>>) -> Self {
        Self {
            consultas,
            treino: TreinoPalavraChave::com_motor(motor),
        }
    }
}

#[async_trait]
impl ProcessadorMensagens for ProcessadorDominio {
    async fn processar(&self, mensagem: Mensagem) -> Vec<Mensagem> {
        let consultas = self.consultas.clone();
        let treino = self.treino.clone();
        let mensagem_clonada = mensagem.clone();

        // O treino é CPU-bound: roda fora do caminho crítico do runtime tokio
        // (e do consumidor do motor) via spawn_blocking.
        let resultado = tokio::task::spawn_blocking(move || match &mensagem_clonada {
            Mensagem::ConsultarEstadoEstrutural { .. } => consultas.processar(&mensagem_clonada),
            Mensagem::TreinarPalavraChave { .. } => treino.processar(&mensagem_clonada),
            _ => {
                debug!(
                    ?mensagem_clonada,
                    "Mensagem IPC válida recebida (sem handler de domínio)"
                );
                Vec::new()
            }
        })
        .await;

        resultado.unwrap_or_default()
    }
}

/// Resultado da interpretação de uma linha NDJSON.
enum Entrada {
    /// Mensagem do catálogo, pronta para o processador.
    Mensagem(Mensagem),
    /// Mensagem rejeitada pelo protocolo; já convertida em resposta de erro.
    Erro(Mensagem),
    /// Linha em branco: não é mensagem e não recebe resposta.
    Vazia,
}

/// Converte uma linha NDJSON numa mensagem do catálogo ou numa resposta de erro.
///
/// O `id` é lido do JSON mesmo quando a mensagem não desserializa, para que o erro
/// correlacione com o pedido. Se não houver um `id` string legível, usa string vazia —
/// nunca inventa um identificador nem encerra a conexão.
fn interpretar_linha(linha: &str) -> Entrada {
    if linha.trim().is_empty() {
        return Entrada::Vazia;
    }

    match serde_json::from_str::<Mensagem>(linha) {
        Ok(mensagem) => Entrada::Mensagem(mensagem),
        Err(erro) => {
            let id = serde_json::from_str::<Value>(linha)
                .ok()
                .and_then(|valor| valor.get("id").and_then(Value::as_str).map(str::to_owned))
                .unwrap_or_default();
            debug!(%erro, id = %id, "Mensagem IPC malformada ou com tipo desconhecido");
            Entrada::Erro(Mensagem::Erro {
                id,
                mensagem: format!("mensagem malformada ou tipo desconhecido: {erro}"),
            })
        }
    }
}

/// Escreve uma mensagem como uma única linha NDJSON.
async fn escrever_mensagem(escrita: &mut OwnedWriteHalf, mensagem: &Mensagem) -> io::Result<()> {
    let json = serde_json::to_string(mensagem)
        .map_err(|erro| io::Error::new(io::ErrorKind::InvalidData, erro))?;
    escrita.write_all(format!("{json}\n").as_bytes()).await?;
    escrita.flush().await
}

/// Atende uma conexão até o cliente desconectar. Qualquer falha de leitura/escrita afeta
/// somente esta conexão.
async fn servir_cliente(stream: UnixStream, processador: Arc<dyn ProcessadorMensagens>) {
    let (leitura, mut escrita) = stream.into_split();
    let mut leitor = BufReader::new(leitura);
    let mut linha = String::new();

    loop {
        linha.clear();
        match leitor.read_line(&mut linha).await {
            Ok(0) => {
                debug!("Cliente IPC desconectou");
                break;
            }
            Ok(_) => {}
            Err(erro) => {
                debug!(%erro, "Falha ao ler linha do cliente IPC");
                break;
            }
        }

        let respostas = match interpretar_linha(&linha) {
            Entrada::Mensagem(mensagem) => processador.processar(mensagem).await,
            Entrada::Erro(erro) => vec![erro],
            Entrada::Vazia => continue,
        };

        for resposta in respostas {
            if let Err(erro) = escrever_mensagem(&mut escrita, &resposta).await {
                debug!(%erro, "Falha ao responder ao cliente IPC; encerrando conexão");
                return;
            }
        }
    }
}

/// Servidor do socket Unix do Núcleo, preso a um único caminho (design seção 8.1).
pub struct ServidorIpc {
    listener: UnixListener,
    caminho: PathBuf,
}

impl ServidorIpc {
    /// Cria o diretório pai, descarta um socket obsoleto de execução anterior e passa a
    /// escutar em `caminho`. Um servidor ativo no mesmo caminho não é substituído.
    pub fn bind(caminho: &Path) -> io::Result<Self> {
        if let Some(pai) = caminho.parent() {
            fs::create_dir_all(pai)?;
        }

        if UnixStreamSincrono::connect(caminho).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                format!("já existe um servidor IPC ativo em {}", caminho.display()),
            ));
        }

        match fs::symlink_metadata(caminho) {
            Ok(metadados) if metadados.file_type().is_socket() => fs::remove_file(caminho)?,
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("o caminho {} não é um socket Unix", caminho.display()),
                ));
            }
            Err(erro) if erro.kind() == io::ErrorKind::NotFound => {}
            Err(erro) => return Err(erro),
        }

        let listener = UnixListener::bind(caminho)?;
        info!(caminho = %caminho.display(), "Socket Unix do IPC criado");
        Ok(Self {
            listener,
            caminho: caminho.to_path_buf(),
        })
    }

    /// Caminho em que o servidor escuta (útil para logging e para clientes de teste).
    pub fn caminho(&self) -> &Path {
        &self.caminho
    }

    /// Aceita conexões indefinidamente; cada cliente ganha uma tarefa própria.
    pub async fn aceitar_conexoes(self, processador: Arc<dyn ProcessadorMensagens>) {
        loop {
            match self.listener.accept().await {
                Ok((stream, _endereco)) => {
                    let processador = processador.clone();
                    tokio::spawn(async move { servir_cliente(stream, processador).await });
                }
                Err(erro) => {
                    error!(%erro, "Falha ao aceitar conexão no socket Unix do IPC");
                    return;
                }
            }
        }
    }
}
