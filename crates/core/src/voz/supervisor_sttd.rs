//! Supervisor do processo filho `ciclops-sttd` no Núcleo (design seções 6.3 e 6.4;
//! Requisito 5.3).
//!
//! Responsável por, **somente quando a janela de escuta terminou de capturar o
//! Comando_Voz** (nunca antes — design §6.4), fazer o `spawn` de `ciclops-sttd`,
//! aguardar o handshake de modelo carregado (o instante em que a UX considera
//! "STT pronto", nunca o instante do `spawn`), enviar o áudio capturado (PCM16
//! 16 kHz mono, enquadrado por `u32` little-endian + payload) e receber a
//! transcrição (texto ou erro) no mesmo canal.
//!
//! O protocolo binário por tamanho é o exato de `ciclops-sttd::protocolo`
//! (`PRONTO`/`TEXTO`/`ERRO`); este módulo não inventa outro. O filho é tratado
//! como processo isolado: nenhuma memória compartilhada, só pipes.
//!
//! # Encerramento por ociosidade (design §6.3; Requisitos 5.6 e 14.6; P7)
//!
//! O supervisor mede o tempo desde o **último Comando_Voz**. Ao atingir o prazo
//! de ociosidade configurado (padrão **120 s**, P7), o Núcleo envia um **pedido de
//! encerramento gracioso pelo pipe** (quadro de tamanho zero — o mesmo pedido de
//! término que `ciclops_sttd::executar_laco` entende). Se o filho não sair em
//! **2 s**, o Núcleo envia **`SIGKILL`** de reforço: matar o processo devolve
//! 100% da memória dele ao kernel de forma determinística (design §6.1), o que
//! garante o teto de **10 s** do Requisito 14.6 mesmo que o filho trave.
//!
//! O ciclo completo é: `SttAtivo → SttDescarregando → WakeWordAtivo` (design
//! §6.4) — o prazo de ociosidade vence, o pedido gracioso sai pelo pipe, o
//! filho sai (ou recebe `SIGKILL`) e a memória do STT volta para o kernel.
//!
//! O prazo de ociosidade é **configurável** ([`ConfiguracaoSupervisorSttd::timeout_ociosidade`])
//! para que os testes não esperem dois minutos, e o prazo do `SIGKILL` de reforço
//! também ([`ConfiguracaoSupervisorSttd::timeout_encerramento_gracioso`]).

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::time::{timeout, Duration as TokioDuration};

/// Tipo de payload emitido por `ciclops-sttd` no stdout (espelha
/// `ciclops_sttd::protocolo`).
const TIPO_PRONTO: u8 = 1;
const TIPO_TEXTO: u8 = 2;
const TIPO_ERRO: u8 = 3;
const TAMANHO_MAXIMO_QUADRO: u32 = 64 * 1024 * 1024;

/// Prazo padrão de ociosidade sem novo Comando_Voz antes de descarregar o STT
/// (P7; design §6.3). Configurável para que os testes não esperem dois minutos.
pub const DURACAO_OCIOSIDADE_PADRAO: Duration = Duration::from_secs(120);

/// Prazo padrão de espera pelo encerramento gracioso antes do `SIGKILL` de
/// reforço (design §6.3: "se o filho não sair em 2 segundos").
pub const DURACAO_ENCERRAMENTO_GRACIOSO_PADRAO: Duration = Duration::from_secs(2);

/// Estado observável do supervisor (design §6.4: `JanelaEscuta → SttCarregando →
/// SttAtivo → SttDescarregando`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EstadoSupervisorSttd {
    /// Nenhum filho ativo.
    Parado,
    /// Filho spawnado, aguardando handshake de modelo carregado.
    Carregando,
    /// Handshake recebido: STT pronto (esse é o instante que importa para a UX).
    Ativo,
    /// Pedido de encerramento gracioso enviado, aguardando o filho sair
    /// (design §6.4: `SttAtivo → SttDescarregando`).
    Descarregando,
}

/// Desfecho do encerramento de um filho (design §6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesfechoEncerramento {
    /// Não havia filho ativo (ou ele já tinha saído): nada a descarregar.
    NadaAFazer,
    /// O filho saiu sozinho após receber o pedido gracioso pelo pipe.
    Gracioso,
    /// O filho ignorou o pedido gracioso e não saiu no prazo: recebeu `SIGKILL`
    /// de reforço (design §6.3).
    ReforcadoComSigkill,
}

/// Falhas do supervisor.
#[derive(Debug)]
pub enum ErroSupervisorSttd {
    /// Falha ao fazer `spawn` do filho.
    Spawn(io::Error),
    /// O filho morreu (EOF limpo) antes de concluir a operação.
    FilhoMorreu,
    /// Timeout aguardando o handshake de prontidão.
    TimeoutPronto,
    /// O handshake recebido não é um `PRONTO` válido.
    HandshakeInvalido(String),
    /// Timeout aguardando a transcrição.
    TimeoutTranscricao,
    /// Falha de escrita no stdin do filho.
    Escrita(io::Error),
    /// Falha de leitura no stdout do filho.
    Leitura(io::Error),
    /// Quadro recebido é inválido (tamanho, UTF-8, tipo desconhecido).
    QuadroInvalido(String),
    /// O filho devolveu um erro de transcrição (`TIPO_ERRO`).
    Transcricao(String),
    /// Operação exige um filho pronto e não há nenhum.
    NaoPronto,
}

impl fmt::Display for ErroSupervisorSttd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn(e) => write!(f, "falha ao spawnar ciclops-sttd: {e}"),
            Self::FilhoMorreu => write!(f, "ciclops-sttd terminou inesperadamente"),
            Self::TimeoutPronto => write!(f, "timeout aguardando handshake de prontidão do sttd"),
            Self::HandshakeInvalido(m) => write!(f, "handshake inválido: {m}"),
            Self::TimeoutTranscricao => write!(f, "timeout aguardando transcrição do sttd"),
            Self::Escrita(e) => write!(f, "falha de escrita no stdin do sttd: {e}"),
            Self::Leitura(e) => write!(f, "falha de leitura no stdout do sttd: {e}"),
            Self::QuadroInvalido(m) => write!(f, "quadro inválido do sttd: {m}"),
            Self::Transcricao(m) => write!(f, "sttd reportou erro de transcrição: {m}"),
            Self::NaoPronto => write!(f, "sttd não está pronto"),
        }
    }
}

impl std::error::Error for ErroSupervisorSttd {}

impl From<io::Error> for ErroSupervisorSttd {
    fn from(e: io::Error) -> Self {
        // Heurística: EOF limpo vira FilhoMorreu.
        if e.kind() == io::ErrorKind::UnexpectedEof {
            Self::FilhoMorreu
        } else {
            Self::Leitura(e)
        }
    }
}

/// Configuração do supervisor. Todos os campos têm valores padrão sensatos.
#[derive(Debug, Clone)]
pub struct ConfiguracaoSupervisorSttd {
    /// Executável a spawnar (padrão: `ciclops-sttd`).
    pub programa: PathBuf,
    /// Argumentos de linha de comando (padrão: vazio; para o binário real,
    /// passe o caminho do modelo como primeiro argumento).
    pub args: Vec<String>,
    /// Tempo máximo aguardando o handshake `PRONTO` após o `spawn`.
    pub timeout_pronto: Duration,
    /// Tempo máximo aguardando a resposta de uma transcrição.
    pub timeout_transcricao: Duration,
    /// Tempo de ociosidade sem novo Comando_Voz antes de encerrar o filho
    /// (P7; padrão: 120 s). Configurável — os testes usam um prazo menor para
    /// não esperar dois minutos.
    pub timeout_ociosidade: Duration,
    /// Tempo de espera pelo encerramento gracioso antes do `SIGKILL` de reforço
    /// (padrão: 2 s; design §6.3).
    pub timeout_encerramento_gracioso: Duration,
}

impl Default for ConfiguracaoSupervisorSttd {
    fn default() -> Self {
        Self {
            programa: PathBuf::from("ciclops-sttd"),
            args: Vec::new(),
            timeout_pronto: Duration::from_secs(30),
            timeout_transcricao: Duration::from_secs(60),
            timeout_ociosidade: DURACAO_OCIOSIDADE_PADRAO,
            timeout_encerramento_gracioso: DURACAO_ENCERRAMENTO_GRACIOSO_PADRAO,
        }
    }
}

/// Estado interno do filho ativo.
struct FilhoAtivo {
    filho: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
    pronto: bool,
}

/// Supervisor do `ciclops-sttd`.
pub struct SupervisorSttd {
    configuracao: ConfiguracaoSupervisorSttd,
    filho: Option<FilhoAtivo>,
    estado: EstadoSupervisorSttd,
    /// Instante do **último Comando_Voz**: base do temporizador de ociosidade
    /// (P7). `None` quando não há filho ativo.
    ultimo_comando: Option<Instant>,
    /// Código de saída (ou sinal) do último filho encerrado por este supervisor.
    ultimo_status: Option<ExitStatus>,
}

impl SupervisorSttd {
    /// Cria um supervisor a partir de uma configuração completa.
    pub fn com_configuracao(configuracao: ConfiguracaoSupervisorSttd) -> Self {
        Self {
            configuracao,
            filho: None,
            estado: EstadoSupervisorSttd::Parado,
            ultimo_comando: None,
            ultimo_status: None,
        }
    }

    /// Cria um supervisor para o executável dado (sem argumentos).
    pub fn novo(programa: impl AsRef<Path>) -> Self {
        Self::com_configuracao(ConfiguracaoSupervisorSttd {
            programa: programa.as_ref().to_path_buf(),
            ..Default::default()
        })
    }

    /// Alias em inglês.
    pub fn new(programa: impl AsRef<Path>) -> Self {
        Self::novo(programa)
    }

    /// Cria um supervisor com programa e argumentos.
    pub fn com_comando(programa: impl AsRef<Path>, args: Vec<String>) -> Self {
        Self::com_configuracao(ConfiguracaoSupervisorSttd {
            programa: programa.as_ref().to_path_buf(),
            args,
            ..Default::default()
        })
    }

    /// Cria um supervisor para o binário real `ciclops-sttd` com o modelo dado.
    pub fn com_modelo(programa: impl AsRef<Path>, modelo: impl AsRef<Path>) -> Self {
        Self::com_comando(
            programa,
            vec![modelo.as_ref().to_string_lossy().to_string()],
        )
    }

    /// Alias.
    pub fn with_model(programa: impl AsRef<Path>, modelo: impl AsRef<Path>) -> Self {
        Self::com_modelo(programa, modelo)
    }

    // ---- builders ----

    pub fn com_args(mut self, args: Vec<String>) -> Self {
        self.configuracao.args = args;
        self
    }
    pub fn with_args(self, args: Vec<String>) -> Self {
        self.com_args(args)
    }
    pub fn com_modelo_path(mut self, modelo: impl AsRef<Path>) -> Self {
        self.configuracao.args = vec![modelo.as_ref().to_string_lossy().to_string()];
        self
    }
    pub fn with_model_path(self, modelo: impl AsRef<Path>) -> Self {
        self.com_modelo_path(modelo)
    }
    pub fn com_timeout_pronto(mut self, duracao: Duration) -> Self {
        self.configuracao.timeout_pronto = duracao;
        self
    }
    pub fn with_ready_timeout(self, duracao: Duration) -> Self {
        self.com_timeout_pronto(duracao)
    }
    pub fn com_timeout_transcricao(mut self, duracao: Duration) -> Self {
        self.configuracao.timeout_transcricao = duracao;
        self
    }
    pub fn with_transcription_timeout(self, duracao: Duration) -> Self {
        self.com_timeout_transcricao(duracao)
    }
    /// Prazo de ociosidade sem novo Comando_Voz (P7; padrão: 120 s).
    pub fn com_timeout_ociosidade(mut self, duracao: Duration) -> Self {
        self.configuracao.timeout_ociosidade = duracao;
        self
    }
    pub fn with_idle_timeout(self, duracao: Duration) -> Self {
        self.com_timeout_ociosidade(duracao)
    }
    /// Prazo de espera pelo encerramento gracioso antes do `SIGKILL` (padrão: 2 s).
    pub fn com_timeout_encerramento_gracioso(mut self, duracao: Duration) -> Self {
        self.configuracao.timeout_encerramento_gracioso = duracao;
        self
    }
    pub fn with_graceful_timeout(self, duracao: Duration) -> Self {
        self.com_timeout_encerramento_gracioso(duracao)
    }
    /// Prazo de ociosidade configurado (P7).
    pub fn timeout_ociosidade(&self) -> Duration {
        self.configuracao.timeout_ociosidade
    }
    /// Prazo de espera pelo encerramento gracioso antes do `SIGKILL` de reforço.
    pub fn timeout_encerramento_gracioso(&self) -> Duration {
        self.configuracao.timeout_encerramento_gracioso
    }

    /// Estado atual.
    pub fn estado(&self) -> EstadoSupervisorSttd {
        self.estado
    }
    pub fn esta_pronto(&self) -> bool {
        self.estado == EstadoSupervisorSttd::Ativo
    }
    pub fn pronto(&self) -> bool {
        self.esta_pronto()
    }

    // ---- operações ----

    /// Faz o `spawn` do filho, sem aguardar o handshake. Idempotente enquanto o
    /// filho estiver vivo.
    pub async fn spawn(&mut self) -> Result<(), ErroSupervisorSttd> {
        // Se já existe e está vivo, não faz nada.
        if let Some(filho) = &mut self.filho {
            match filho.filho.try_wait() {
                Ok(Some(_)) => {
                    // morreu: descarta e respawna abaixo.
                    self.filho = None;
                }
                Ok(None) => return Ok(()),
                Err(_) => {
                    self.filho = None;
                }
            }
        }

        let mut comando = Command::new(&self.configuracao.programa);
        comando.args(&self.configuracao.args);
        comando.stdin(Stdio::piped());
        comando.stdout(Stdio::piped());
        comando.stderr(Stdio::piped());

        let mut child = comando.spawn().map_err(ErroSupervisorSttd::Spawn)?;
        let stdin = child.stdin.take().ok_or_else(|| {
            ErroSupervisorSttd::Spawn(io::Error::new(io::ErrorKind::Other, "stdin indisponível"))
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            ErroSupervisorSttd::Spawn(io::Error::new(io::ErrorKind::Other, "stdout indisponível"))
        })?;

        self.filho = Some(FilhoAtivo {
            filho: child,
            stdin,
            stdout,
            pronto: false,
        });
        self.estado = EstadoSupervisorSttd::Carregando;
        // O `spawn` só acontece por causa de um Comando_Voz: o temporizador de
        // ociosidade (P7) começa a contar a partir daqui.
        self.ultimo_comando = Some(Instant::now());
        Ok(())
    }

    /// Aliases.
    pub async fn iniciar(&mut self) -> Result<(), ErroSupervisorSttd> {
        self.spawn().await
    }
    pub async fn start(&mut self) -> Result<(), ErroSupervisorSttd> {
        self.spawn().await
    }

    /// Aguarda o handshake `PRONTO`. Faz `spawn` se necessário.
    pub async fn aguardar_pronto(&mut self) -> Result<(), ErroSupervisorSttd> {
        if self.filho.is_none() {
            self.spawn().await?;
        }
        // Se já pronto, retorna.
        if let Some(f) = &self.filho {
            if f.pronto {
                self.estado = EstadoSupervisorSttd::Ativo;
                return Ok(());
            }
        }

        let timeout_pronto = self.configuracao.timeout_pronto;
        let filho = self.filho.as_mut().expect("filho presente após spawn");
        let quadro = match timeout(
            TokioDuration::from(timeout_pronto),
            ler_quadro_async(&mut filho.stdout),
        )
        .await
        {
            Ok(Ok(Some(bytes))) => bytes,
            Ok(Ok(None)) => {
                return Err(ErroSupervisorSttd::FilhoMorreu);
            }
            Ok(Err(e)) => {
                return Err(ErroSupervisorSttd::Leitura(e));
            }
            Err(_) => {
                return Err(ErroSupervisorSttd::TimeoutPronto);
            }
        };

        // Decodifica o tipo do payload.
        if quadro.is_empty() {
            return Err(ErroSupervisorSttd::HandshakeInvalido(
                "payload vazio".into(),
            ));
        }
        if quadro[0] != TIPO_PRONTO {
            return Err(ErroSupervisorSttd::HandshakeInvalido(format!(
                "tipo {} (esperado {})",
                quadro[0], TIPO_PRONTO
            )));
        }

        let filho = self.filho.as_mut().expect("filho presente");
        filho.pronto = true;
        self.estado = EstadoSupervisorSttd::Ativo;
        Ok(())
    }

    /// Aliases para aguardar o handshake.
    pub async fn aguardar_handshake(&mut self) -> Result<(), ErroSupervisorSttd> {
        self.aguardar_pronto().await
    }
    pub async fn aguardar_modelo(&mut self) -> Result<(), ErroSupervisorSttd> {
        self.aguardar_pronto().await
    }
    pub async fn wait_ready(&mut self) -> Result<(), ErroSupervisorSttd> {
        self.aguardar_pronto().await
    }
    pub async fn wait_handshake(&mut self) -> Result<(), ErroSupervisorSttd> {
        self.aguardar_pronto().await
    }
    pub async fn ready(&mut self) -> Result<(), ErroSupervisorSttd> {
        self.aguardar_pronto().await
    }

    /// Garante que o filho esteja vivo e pronto (spawn + handshake se necessário).
    async fn garantir_pronto(&mut self) -> Result<(), ErroSupervisorSttd> {
        // Verifica se o filho morreu.
        if let Some(filho) = &mut self.filho {
            match filho.filho.try_wait() {
                Ok(Some(_)) => {
                    self.filho = None;
                    self.estado = EstadoSupervisorSttd::Parado;
                    self.ultimo_comando = None;
                }
                Ok(None) => {}
                Err(_) => {
                    self.filho = None;
                    self.estado = EstadoSupervisorSttd::Parado;
                    self.ultimo_comando = None;
                }
            }
        }
        if self.filho.is_none() {
            self.spawn().await?;
        }
        if !self.filho.as_ref().unwrap().pronto {
            self.aguardar_pronto().await?;
        }
        Ok(())
    }

    /// Envia um quadro de áudio (bytes PCM s16le) ao filho. Exige pronto.
    ///
    /// O envio de áudio é o momento de um **novo Comando_Voz**: o temporizador de
    /// ociosidade (P7) é reiniciado aqui.
    pub async fn enviar_audio(&mut self, audio: &[u8]) -> Result<(), ErroSupervisorSttd> {
        self.garantir_pronto().await?;
        let filho = self.filho.as_mut().expect("filho presente");
        escrever_quadro_async(&mut filho.stdin, audio)
            .await
            .map_err(ErroSupervisorSttd::Escrita)?;
        self.registrar_comando_voz();
        Ok(())
    }

    /// Envia amostras PCM16 (i16) ao filho.
    pub async fn enviar_audio_amostras(
        &mut self,
        amostras: &[i16],
    ) -> Result<(), ErroSupervisorSttd> {
        let mut bytes = Vec::with_capacity(amostras.len() * 2);
        for amostra in amostras {
            bytes.extend_from_slice(&amostra.to_le_bytes());
        }
        self.enviar_audio(&bytes).await
    }

    /// Aliases.
    pub async fn enviar_pcm(&mut self, audio: &[u8]) -> Result<(), ErroSupervisorSttd> {
        self.enviar_audio(audio).await
    }
    pub async fn send_audio(&mut self, audio: &[u8]) -> Result<(), ErroSupervisorSttd> {
        self.enviar_audio(audio).await
    }
    pub async fn send_pcm(&mut self, audio: &[u8]) -> Result<(), ErroSupervisorSttd> {
        self.enviar_audio(audio).await
    }

    /// Recebe o próximo texto (ou erro) do filho. Exige pronto.
    pub async fn receber_texto(&mut self) -> Result<String, ErroSupervisorSttd> {
        // Garante filho vivo.
        if self.filho.is_none() {
            return Err(ErroSupervisorSttd::NaoPronto);
        }
        let filho = self.filho.as_mut().expect("filho presente");
        let timeout_transcricao = self.configuracao.timeout_transcricao;

        let quadro = match timeout(
            TokioDuration::from(timeout_transcricao),
            ler_quadro_async(&mut filho.stdout),
        )
        .await
        {
            Ok(Ok(Some(bytes))) => bytes,
            Ok(Ok(None)) => {
                return Err(ErroSupervisorSttd::FilhoMorreu);
            }
            Ok(Err(e)) => {
                return Err(ErroSupervisorSttd::Leitura(e));
            }
            Err(_) => {
                return Err(ErroSupervisorSttd::TimeoutTranscricao);
            }
        };

        if quadro.is_empty() {
            return Err(ErroSupervisorSttd::QuadroInvalido("payload vazio".into()));
        }
        match quadro[0] {
            TIPO_TEXTO => {
                let texto = String::from_utf8(quadro[1..].to_vec())
                    .map_err(|e| ErroSupervisorSttd::QuadroInvalido(e.to_string()))?;
                Ok(texto)
            }
            TIPO_ERRO => {
                let mensagem = String::from_utf8(quadro[1..].to_vec())
                    .map_err(|e| ErroSupervisorSttd::QuadroInvalido(e.to_string()))?;
                Err(ErroSupervisorSttd::Transcricao(mensagem))
            }
            TIPO_PRONTO => Err(ErroSupervisorSttd::QuadroInvalido(
                "PRONTO inesperado após envio de áudio".into(),
            )),
            outro => Err(ErroSupervisorSttd::QuadroInvalido(format!(
                "tipo desconhecido: {outro}"
            ))),
        }
    }

    /// Aliases.
    pub async fn receber_transcricao(&mut self) -> Result<String, ErroSupervisorSttd> {
        self.receber_texto().await
    }
    pub async fn receive_text(&mut self) -> Result<String, ErroSupervisorSttd> {
        self.receber_texto().await
    }
    pub async fn receive_transcription(&mut self) -> Result<String, ErroSupervisorSttd> {
        self.receber_texto().await
    }

    /// Transcreve um buffer de áudio (bytes PCM s16le): garante pronto, envia e
    /// recebe o texto. Spawn do filho acontece aqui (nunca no construtor).
    pub async fn transcrever(&mut self, audio: &[u8]) -> Result<String, ErroSupervisorSttd> {
        self.garantir_pronto().await?;
        self.enviar_audio(audio).await?;
        self.receber_texto().await
    }

    /// Aliases e variantes de entrada.
    pub async fn transcrever_audio(&mut self, audio: &[u8]) -> Result<String, ErroSupervisorSttd> {
        self.transcrever(audio).await
    }
    pub async fn transcribe(&mut self, audio: &[u8]) -> Result<String, ErroSupervisorSttd> {
        self.transcrever(audio).await
    }
    pub async fn transcribe_audio(&mut self, audio: &[u8]) -> Result<String, ErroSupervisorSttd> {
        self.transcrever(audio).await
    }
    pub async fn transcrever_comando(&mut self, audio: &[u8]) -> Result<String, ErroSupervisorSttd> {
        self.transcrever(audio).await
    }
    pub async fn transcrever_comando_voz(
        &mut self,
        audio: &[u8],
    ) -> Result<String, ErroSupervisorSttd> {
        self.transcrever(audio).await
    }
    pub async fn transcrever_amostras(
        &mut self,
        amostras: &[i16],
    ) -> Result<String, ErroSupervisorSttd> {
        let mut bytes = Vec::with_capacity(amostras.len() * 2);
        for amostra in amostras {
            bytes.extend_from_slice(&amostra.to_le_bytes());
        }
        self.transcrever(&bytes).await
    }
    pub async fn transcrever_quadros(
        &mut self,
        quadros: &[crate::voz::captura::QuadroAudio],
    ) -> Result<String, ErroSupervisorSttd> {
        let mut amostras = Vec::new();
        for q in quadros {
            amostras.extend_from_slice(&q.amostras);
        }
        self.transcrever_amostras(&amostras).await
    }

    // ---- ociosidade (P7) e encerramento gracioso com SIGKILL de reforço ----

    /// Registra um **novo Comando_Voz**: reinicia o temporizador de ociosidade
    /// (P7; design §6.4: "novo Comando_Voz dentro de 120s — reinicia o
    /// temporizador de ociosidade").
    pub fn registrar_comando_voz(&mut self) {
        self.ultimo_comando = Some(Instant::now());
    }

    /// Tempo decorrido desde o último Comando_Voz.
    pub fn tempo_ocioso(&self) -> Duration {
        self.ultimo_comando
            .map(|instante| instante.elapsed())
            .unwrap_or_default()
    }

    /// Instante em que a ociosidade configurada (P7) vence. `None` quando não
    /// há filho ativo: não há o que descarregar.
    pub fn prazo_ociosidade(&self) -> Option<Instant> {
        if self.filho.is_none() {
            return None;
        }
        let ultimo = self.ultimo_comando?;
        Some(ultimo + self.configuracao.timeout_ociosidade)
    }

    /// `true` quando o prazo de ociosidade (P7) já venceu.
    pub fn ociosidade_atingida(&self) -> bool {
        self.prazo_ociosidade()
            .map(|prazo| Instant::now() >= prazo)
            .unwrap_or(false)
    }

    /// Aguarda o vencimento do prazo de ociosidade (P7).
    ///
    /// A espera é **cancelável**: quem chama pode usar `tokio::select!` para
    /// interrompê-la quando um novo Comando_Voz chega (o novo comando reinicia
    /// o temporizador por [`Self::registrar_comando_voz`] /
    /// [`Self::enviar_audio`]). Exemplo de uso:
    ///
    /// ```ignore
    /// loop {
    ///     let prazo = supervisor.prazo_ociosidade();
    ///     tokio::select! {
    ///         _ = tokio::time::sleep_until(prazo.unwrap().into()), se prazo.is_some() => {
    ///             supervisor.encerrar_graciosamente().await;
    ///         }
    ///         Some(audio) = comandos.recv() => {
    ///             supervisor.enviar_audio(&audio).await?; // reinicia o prazo
    ///         }
    ///     }
    /// }
    /// ```
    pub async fn esperar_ociosidade(&self) {
        let Some(prazo) = self.prazo_ociosidade() else {
            // Sem filho ativo: não há o que descarregar.
            return;
        };
        tokio::time::sleep_until(prazo.into()).await;
    }

    /// Encerra o filho: **pedido gracioso pelo pipe** (quadro de tamanho zero) e
    /// **`SIGKILL` de reforço** se ele não sair no prazo configurado (2 s por
    /// padrão; design §6.3).
    ///
    /// O `SIGKILL` garante a devolução de memória ao kernel (design §6.1) mesmo
    /// que o filho trave, o que sustenta o teto de 10 s do Requisito 14.6.
    pub async fn encerrar_graciosamente(&mut self) -> DesfechoEncerramento {
        let Some(mut filho) = self.filho.take() else {
            self.estado = EstadoSupervisorSttd::Parado;
            self.ultimo_comando = None;
            return DesfechoEncerramento::NadaAFazer;
        };

        // O filho pode ter morrido por conta própria: não há pedido a fazer e a
        // memória já foi devolvida ao kernel.
        if let Ok(Some(status)) = filho.filho.try_wait() {
            self.ultimo_status = Some(status);
            self.estado = EstadoSupervisorSttd::Parado;
            self.ultimo_comando = None;
            return DesfechoEncerramento::NadaAFazer;
        }

        // Estado intermediário do design §6.4: `SttAtivo → SttDescarregando`.
        self.estado = EstadoSupervisorSttd::Descarregando;
        self.ultimo_comando = None;

        // 1) Pedido gracioso pelo pipe: quadro vazio é o pedido de término que
        //    `ciclops_sttd::executar_laco` entende.
        let _ = escrever_quadro_async(&mut filho.stdin, &[]).await;
        // Fecha a escrita no pipe: um filho que espera EOF em vez do quadro
        // vazio também é liberado (o quadro já está no buffer do pipe, então o
        // pedido não se perde).
        drop(filho.stdin);

        // 2) Espera o filho sair por conta própria.
        let limite = TokioDuration::from(self.configuracao.timeout_encerramento_gracioso);
        let desfecho = match timeout(limite, filho.filho.wait()).await {
            Ok(Ok(status)) => {
                self.ultimo_status = Some(status);
                DesfechoEncerramento::Gracioso
            }
            _ => {
                // 3) Reforço: `SIGKILL` (o filho travou ou ignorou o pedido).
                //    Matar o processo devolve 100% da memória dele ao kernel de
                //    forma determinística (design §6.1).
                let _ = filho.filho.start_kill();
                if let Ok(status) = filho.filho.wait().await {
                    self.ultimo_status = Some(status);
                }
                DesfechoEncerramento::ReforcadoComSigkill
            }
        };
        self.estado = EstadoSupervisorSttd::Parado;
        desfecho
    }

    /// Aguarda o fim da ociosidade configurada (P7) e então encerra o filho:
    /// pedido gracioso pelo pipe e `SIGKILL` de reforço após o prazo de 2 s.
    ///
    /// É o ciclo completo de descarregamento do STT (design §6.4:
    /// `SttAtivo → SttDescarregando → WakeWordAtivo`).
    pub async fn encerrar_por_ociosidade(&mut self) -> DesfechoEncerramento {
        self.esperar_ociosidade().await;
        self.encerrar_graciosamente().await
    }

    /// Encerra o filho graciosamente (pedido vazio + `SIGKILL` de reforço).
    pub async fn encerrar(&mut self) -> DesfechoEncerramento {
        self.encerrar_graciosamente().await
    }

    /// Código de saída (ou sinal) do último filho encerrado por este supervisor.
    /// No caso do `SIGKILL` de reforço, `ExitStatus::signal()` é `Some(9)` em Unix.
    pub fn ultimo_status(&self) -> Option<ExitStatus> {
        self.ultimo_status
    }

    /// PID do filho ativo (`None` quando não há filho). Usado pela medição de
    /// RSS por `/proc` (design §10.1).
    pub fn pid_filho(&self) -> Option<u32> {
        self.filho.as_ref().and_then(|filho| filho.filho.id())
    }

    /// Aliases.
    pub async fn parar(&mut self) -> DesfechoEncerramento {
        self.encerrar().await
    }
    pub async fn matar(&mut self) -> DesfechoEncerramento {
        self.encerrar().await
    }
    pub async fn shutdown(&mut self) -> DesfechoEncerramento {
        self.encerrar().await
    }
    pub async fn kill(&mut self) -> DesfechoEncerramento {
        self.encerrar().await
    }
}

impl Drop for SupervisorSttd {
    fn drop(&mut self) {
        if let Some(mut filho) = self.filho.take() {
            // Melhor esforço: mata sem bloquear o runtime.
            let _ = filho.filho.start_kill();
        }
    }
}

// ---------------------------------------------------------------------------
// I/O enquadrado (espelha ciclops_sttd::protocolo).
// ---------------------------------------------------------------------------

enum LeituraAsync {
    Eof,
    Completo,
}

async fn ler_exato_ou_eof_async<R: AsyncRead + Unpin>(
    leitor: &mut R,
    buf: &mut [u8],
) -> io::Result<LeituraAsync> {
    let mut lidos = 0usize;
    while lidos < buf.len() {
        match leitor.read(&mut buf[lidos..]).await {
            Ok(0) if lidos == 0 => return Ok(LeituraAsync::Eof),
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "EOF inesperado no meio de um quadro",
                ))
            }
            Ok(n) => lidos += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(LeituraAsync::Completo)
}

async fn ler_quadro_async<R: AsyncRead + Unpin>(
    leitor: &mut R,
) -> io::Result<Option<Vec<u8>>> {
    let mut cabecalho = [0u8; 4];
    match ler_exato_ou_eof_async(leitor, &mut cabecalho).await? {
        LeituraAsync::Eof => return Ok(None),
        LeituraAsync::Completo => {}
    }
    let tamanho = u32::from_le_bytes(cabecalho);
    if tamanho > TAMANHO_MAXIMO_QUADRO {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("quadro excede o limite ({} > {} bytes)", tamanho, TAMANHO_MAXIMO_QUADRO),
        ));
    }
    let mut payload = vec![0u8; tamanho as usize];
    if tamanho > 0 {
        leitor.read_exact(&mut payload).await?;
    }
    Ok(Some(payload))
}

async fn escrever_quadro_async<W: AsyncWrite + Unpin>(
    escritor: &mut W,
    payload: &[u8],
) -> io::Result<()> {
    let tamanho = u32::try_from(payload.len()).map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidInput, "payload excede u32::MAX")
    })?;
    escritor.write_all(&tamanho.to_le_bytes()).await?;
    escritor.write_all(payload).await?;
    escritor.flush().await
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn prazos_padrao_sao_120s_de_ociosidade_e_2s_de_reforco() {
        // P7 (design §6.3): 120 s sem novo Comando_Voz antes de descarregar o STT.
        assert_eq!(DURACAO_OCIOSIDADE_PADRAO, Duration::from_secs(120));
        // Design §6.3: "se o filho não sair em 2 segundos, o Núcleo envia SIGKILL".
        assert_eq!(
            DURACAO_ENCERRAMENTO_GRACIOSO_PADRAO,
            Duration::from_secs(2)
        );

        let configuracao = ConfiguracaoSupervisorSttd::default();
        assert_eq!(configuracao.timeout_ociosidade, Duration::from_secs(120));
        assert_eq!(
            configuracao.timeout_encerramento_gracioso,
            Duration::from_secs(2)
        );
    }

    #[test]
    fn sem_filho_ativo_nao_ha_prazo_de_ociosidade() {
        let supervisor = SupervisorSttd::novo("ciclops-sttd");
        assert!(supervisor.prazo_ociosidade().is_none());
        assert!(!supervisor.ociosidade_atingida());
        assert_eq!(supervisor.tempo_ocioso(), Duration::ZERO);
        assert!(supervisor.pid_filho().is_none());
        assert!(supervisor.ultimo_status().is_none());
    }

    #[tokio::test]
    async fn novo_comando_voz_move_o_prazo_de_ociosidade_para_frente() {
        let mut supervisor = SupervisorSttd::com_comando("sleep", vec!["30".into()])
            .com_timeout_ociosidade(Duration::from_secs(120))
            // `sleep` não lê o stdin: só o `SIGKILL` de reforço o derruba.
            .com_timeout_encerramento_gracioso(Duration::from_millis(200));
        supervisor.spawn().await.expect("spawn");
        let prazo_inicial = supervisor.prazo_ociosidade().expect("prazo com filho ativo");

        tokio::time::sleep(Duration::from_millis(20)).await;
        supervisor.registrar_comando_voz();
        let prazo_novo = supervisor.prazo_ociosidade().expect("prazo com filho ativo");

        assert!(
            prazo_novo > prazo_inicial,
            "o novo Comando_Voz não reiniciou o temporizador de ociosidade"
        );
        assert!(!supervisor.ociosidade_atingida());

        supervisor.encerrar_graciosamente().await;
    }

    #[tokio::test]
    async fn apos_o_encerramento_nao_ha_filho_nem_prazo_de_ociosidade() {
        let mut supervisor = SupervisorSttd::com_comando("sleep", vec!["30".into()])
            .com_timeout_encerramento_gracioso(Duration::from_millis(200));
        supervisor.spawn().await.expect("spawn");
        assert!(supervisor.prazo_ociosidade().is_some());

        let desfecho = supervisor.encerrar_graciosamente().await;

        // `sleep` ignora o pedido gracioso: o reforço com `SIGKILL` decide.
        assert_eq!(desfecho, DesfechoEncerramento::ReforcadoComSigkill);
        assert_eq!(supervisor.estado(), EstadoSupervisorSttd::Parado);
        assert!(supervisor.prazo_ociosidade().is_none());
        assert!(!supervisor.ociosidade_atingida());
        assert!(supervisor.pid_filho().is_none());
    }

    #[tokio::test]
    async fn o_temporizador_de_ociosidade_conta_desde_o_ultimo_comando() {
        let mut supervisor = SupervisorSttd::com_comando("sleep", vec!["30".into()])
            .com_timeout_ociosidade(Duration::from_secs(120))
            .com_timeout_encerramento_gracioso(Duration::from_millis(200));
        supervisor.spawn().await.expect("spawn");

        // O `spawn` só acontece por causa de um Comando_Voz: o prazo nasce aqui.
        let prazo = supervisor.prazo_ociosidade().expect("prazo com filho ativo");
        assert!(prazo >= Instant::now() + Duration::from_secs(119));

        // Um novo Comando_Voz (aqui: o envio de áudio) reinicia a contagem.
        tokio::time::sleep(Duration::from_millis(20)).await;
        supervisor.registrar_comando_voz();
        let prazo_novo = supervisor.prazo_ociosidade().expect("prazo com filho ativo");
        assert!(prazo_novo > prazo);

        supervisor.encerrar_graciosamente().await;
    }
}

// Fim do módulo.
