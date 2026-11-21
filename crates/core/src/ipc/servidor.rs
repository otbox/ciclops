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

use crate::atencao::{ModoOperacaoMemoria, VozHabilitadaMemoria};
use crate::ipc::config_voz::ConfigVoz;
use crate::ipc::consultas::Consultas;
use crate::ipc::falar_resposta::{tratar_falar_resposta, ColetorEfeitosFalso};
use crate::voz::tts::FilaFala;
use async_trait::async_trait;
use ciclops_ipc_proto::Mensagem;
use serde_json::Value;
use std::fs;
use std::io;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream as UnixStreamSincrono;
use std::path::{Path, PathBuf};
use std::sync::Arc;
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

/// Processador de domínio usado no bootstrap do Núcleo.
///
/// Encaminha `consultar_estado_estrutural` ao handler da tarefa 4.3, que **apenas lê**
/// `servicos_monitorados`/`estado_servico` (nunca toca em `eventos`/`alertas`, cujo
/// único escritor é o `Motor_Eventos`). Também encaminha `falar_resposta` ao handler da
/// tarefa 4.10: o Núcleo consulta o `Modo_Operação` vigente e, se a voz estiver
/// habilitada e o modo não suprimir, entrega o efeito de fala à **fila real** de TTS
/// (Task 3.21) — a **mesma** `FilaFala` do `Motor_Eventos` (design seção 6.5), nunca uma
/// segunda fila — ou, sem fila ligada, o registra no coletor. O cliente nunca decide o
/// modo, e nenhum `Evento`, `Alerta` ou notificação visual é criado. Também encaminha as
/// mensagens de preferência de voz (5.13) ao handler `config_voz`, que persiste a escolha
/// no mesmo banco das consultas. As demais mensagens apenas geram um `debug!` e não
/// produzem resposta.
pub struct ProcessadorDominio {
    consultas: Consultas,
    config_voz: ConfigVoz,
    modo: ModoOperacaoMemoria,
    /// Gate global de voz (Req 13.4/15.5): checado no DECISÃO do handler, nunca no sink.
    /// Padrão desabilitado (`VozHabilitadaMemoria`); em produção vem do bootstrap.
    voz_habilitada: VozHabilitadaMemoria,
    falas: ColetorEfeitosFalso,
    /// Fila real de TTS (Task 3.21): única alça usada pelo handler `falar_resposta` para
    /// entregar o texto ao consumidor que spawn do `espeak-ng` (design seção 6.5). `None`
    /// quando o bootstrap não ligou o TTS; nesse caso o efeito de fala vai para o coletor.
    fala: Option<FilaFala>,
}

impl ProcessadorDominio {
    /// Cria o processador com o handler de consultas já configurado com a conexão
    /// SQLite compartilhada (a mesma injetada no resto do Núcleo). O modo começa em
    /// `Normal` e a voz habilitada; o efeito de fala é registrado num coletor falso
    /// até a fila real de `espeak-ng` existir (tarefas 6.12/6.15).
    pub fn new(consultas: Consultas) -> Self {
        Self::com_configuracao(
            consultas,
            ModoOperacaoMemoria::new(),
            true,
            ColetorEfeitosFalso::new(),
        )
    }

    /// Variante que injeta o `Modo_Operação` compartilhado com o resto do Núcleo, o
    /// estado da voz e o coletor de efeitos de fala. Útil no bootstrap real e nos
    /// testes de integração que inspecionam os efeitos produzidos pelo socket.
    pub fn com_configuracao(
        consultas: Consultas,
        modo: ModoOperacaoMemoria,
        voz_habilitada: bool,
        falas: ColetorEfeitosFalso,
    ) -> Self {
        // A preferência de voz (5.13) é persistida no mesmo banco usado pelas consultas.
        let voz = VozHabilitadaMemoria::new();
        voz.definir(voz_habilitada);
        let config_voz = ConfigVoz::new(consultas.conexao());
        Self {
            consultas,
            config_voz,
            modo,
            voz_habilitada: voz,
            falas,
            fala: None,
        }
    }

    /// Bootstrap com TTS (Task 3.21): liga o handler `falar_resposta` à **mesma** `FilaFala`
    /// do `Motor_Eventos` — uma fila só, nunca duas (design seção 6.5). Recebe clones do
    /// `fila`, do `modo` e da habilitação de voz já usados pelo Motor_Eventos/bandeja.
    pub fn com_fala(
        consultas: Consultas,
        fila: FilaFala,
        modo: ModoOperacaoMemoria,
        voz_habilitada: VozHabilitadaMemoria,
    ) -> Self {
        let config_voz = ConfigVoz::new(consultas.conexao());
        Self {
            consultas,
            config_voz,
            modo: modo.clone(),
            voz_habilitada: voz_habilitada.clone(),
            falas: ColetorEfeitosFalso::new(),
            fala: Some(fila),
        }
    }
}

#[async_trait]
impl ProcessadorMensagens for ProcessadorDominio {
    async fn processar(&self, mensagem: Mensagem) -> Vec<Mensagem> {
        match &mensagem {
            Mensagem::ConsultarEstadoEstrutural { .. } => self.consultas.processar(&mensagem),
            Mensagem::FalarResposta { .. } => {
                // A decisão permanece no Núcleo: o handler consulta o `Modo_Operação` vigente e
                // a habilitação global de voz (Req 13.4/15.5) e só então a fila real de TTS — a
                // **mesma** `FilaFala` do `Motor_Eventos` (design seção 6.5, Task 3.21) — recebe o
                // texto. Sem fila (bootstrap sem TTS), o efeito vai para o coletor. Nenhuma
                // resposta é enviada ao cliente: o cliente só pede, a decisão é do Núcleo.
                if let Some(efeito) = tratar_falar_resposta(&mensagem, &self.modo, self.voz_habilitada.atual()) {
                    if let Some(fila) = self.fala.as_ref() {
                        // Fila real: única responsável por despachar o texto ao consumidor que
                        // spawn do `espeak-ng` (design seção 6.5). A decisão (modo + voz) já foi
                        // tomada no handler; o sink apenas entrega.
                        if let Some(texto) = efeito.resposta_falada.as_ref() {
                            if let Err(erro) = fila.falar(texto.as_str()) {
                                error!(
                                    erro = ?erro,
                                    "falha ao enfileirar Resposta_Falada de falar_resposta"
                                );
                            }
                        }
                    } else {
                        self.falas.registrar(efeito);
                    }
                }
                Vec::new()
            }
            // Preferência de voz (5.13): o Núcleo lê/grava a preferência no SQLite.
            Mensagem::ConsultarVoz { .. }
            | Mensagem::ConsultarConfigVoz { .. }
            | Mensagem::ConsultarPreferenciaVoz { .. }
            | Mensagem::ObterVoz { .. }
            | Mensagem::ObterConfigVoz { .. }
            | Mensagem::LerVoz { .. }
            | Mensagem::LerConfigVoz { .. }
            | Mensagem::ConfigurarVoz { .. }
            | Mensagem::ConfigurarConfigVoz { .. }
            | Mensagem::DefinirVoz { .. }
            | Mensagem::DefinirConfigVoz { .. }
            | Mensagem::HabilitarVoz { .. }
            | Mensagem::AlternarVoz { .. }
            | Mensagem::ToggleVoz { .. }
            | Mensagem::ConfigurarVozHabilitada { .. }
            | Mensagem::DefinirVozHabilitada { .. } => self.config_voz.processar(&mensagem),
            _ => {
                debug!(
                    ?mensagem,
                    "Mensagem IPC válida recebida (sem handler de domínio)"
                );
                Vec::new()
            }
        }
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
