//! Motor de wake word (design seção 4; Requisitos 5.1/15.1): treino a partir de
//! 3–5 gravações curtas da Palavra_Chave, persistência em
//! `~/.local/share/ciclops/wakeword.model` (fora do SQLite, por ser um blob
//! binário específico de um motor) e carregamento automático no bootstrap.
//!
//! O motor é o `ciclops-rustpotter`, cópia vendorizada do `rustpotter 3.0.2` sem
//! o backend de rede neural: a detecção é MFCC + Dynamic Time Warping sobre as
//! amostras de referência. Não há FFI, runtime de inferência, cliente HTTP ou
//! processo extra — o wake word vive dentro do `ciclops-core` (seção 1 do design).
//!
//! # Contrato
//!
//! - [`treinar`] recebe 3–5 amostras PCM16 16 kHz mono (WAV ou PCM cru) de 1–4 s,
//!   extrai os MFCC e grava o modelo no caminho padrão.
//! - [`carregar_modelo`] devolve `None` quando ainda não há modelo (bootstrap limpo).
//! - [`MotorWakeWord::novo`] carrega o modelo automaticamente, se existir, e expõe
//!   [`MotorWakeWord::processar_quadro`], que consome os quadros PCM16 de
//!   [`crate::voz::captura::QuadroAudio`] e devolve uma [`DeteccaoWakeWord`].
//! - [`LoopDeteccao`] é o laço de detecção contínua (tarefa 6.4): enquanto a voz
//!   está habilitada ele consome os quadros da captura e emite a detecção pela
//!   costura com a Janela_Escuta, **sem nunca carregar nem executar o
//!   `ciclops-sttd`** (Requisito 5.1).

use crate::voz::captura::{CANAIS_MONO, QuadroAudio, TAXA_AMOSTRAGEM};
use crate::voz::janela_escuta::EventoDeteccao;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use ciclops_rustpotter::{
    Endianness, Rustpotter, RustpotterConfig, SampleFormat, WakewordLoad, WakewordRef,
    WakewordRefBuildFromBuffers, WakewordSave,
};
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

/// Nome da Palavra_Chave no detector (o modelo é treinado com uma única palavra).
pub const NOME_WAKEWORD: &str = "palavra_chave";
/// Número mínimo de gravações exigido pelo mecanismo de referências DTW.
pub const MIN_AMOSTRAS_TREINO: usize = 3;
/// Número máximo de gravações: cada uma custa uma comparação DTW por quadro.
pub const MAX_AMOSTRAS_TREINO: usize = 5;
/// Duração mínima de cada gravação, em segundos (design seção 4).
pub const DURACAO_MIN_AMOSTRA_SEGUNDOS: f64 = 1.0;
/// Duração máxima de cada gravação, em segundos (design seção 4).
pub const DURACAO_MAX_AMOSTRA_SEGUNDOS: f64 = 4.0;
/// Nome do blob binário fora do SQLite (design seção 4).
pub const NOME_ARQUIVO_MODELO: &str = "wakeword.model";

/// Número de coeficientes MFCC retidos (o primeiro é descartado pelo extrator).
const TAMANHO_MFCC: u16 = 12;
/// Pontuação mínima para uma detecção (padrão upstream do DTW).
const LIMIAR_PONTUACAO: f32 = 0.5;
/// Detecções parciais necessárias antes de emitir (padrão upstream).
const MIN_PONTUACOES_PARCIAIS: usize = 5;

/// Falhas no treino, na persistência ou na carga do modelo de wake word.
#[derive(Debug)]
pub enum ErroWakeWord {
    /// `dirs` não conseguiu resolver `${XDG_DATA_HOME}`/`~/.local/share`.
    DiretorioIndisponivel,
    /// Número de gravações fora de [`MIN_AMOSTRAS_TREINO`]..[`MAX_AMOSTRAS_TREINO`].
    NumeroAmostrasInvalido(usize),
    /// Uma gravação tem duração fora de 1–4 s ou não contém amostras.
    DuracaoAmostraInvalida { indice: usize, segundos: f64 },
    /// O cabeçalho WAV está truncado ou incompreensível.
    WavInvalido(String),
    /// PCM cru com número ímpar de bytes (não é PCM16).
    PcmInvalido,
    /// Falha de E/S ao criar diretórios/escrever o modelo.
    Persistencia(String),
    /// Falha ao desserializar o blob do modelo.
    Carregamento(String),
    /// Falha ao configurar ou alimentar o detector `rustpotter`.
    Detector(String),
}

impl fmt::Display for ErroWakeWord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DiretorioIndisponivel => {
                write!(f, "não foi possível localizar o diretório de dados local")
            }
            Self::NumeroAmostrasInvalido(total) => write!(
                f,
                "o treino exige de {MIN_AMOSTRAS_TREINO} a {MAX_AMOSTRAS_TREINO} amostras, recebidas {total}"
            ),
            Self::DuracaoAmostraInvalida { indice, segundos } => write!(
                f,
                "amostra {} dura {:.2}s; o intervalo aceito é de {} a {}s",
                indice + 1,
                segundos,
                DURACAO_MIN_AMOSTRA_SEGUNDOS,
                DURACAO_MAX_AMOSTRA_SEGUNDOS
            ),
            Self::WavInvalido(detalhe) => write!(f, "WAV inválido: {detalhe}"),
            Self::PcmInvalido => write!(f, "PCM cru precisa de um número par de bytes (PCM16)"),
            Self::Persistencia(detalhe) => write!(f, "falha ao persistir o modelo: {detalhe}"),
            Self::Carregamento(detalhe) => write!(f, "falha ao carregar o modelo: {detalhe}"),
            Self::Detector(detalhe) => write!(f, "falha no detector de wake word: {detalhe}"),
        }
    }
}

impl std::error::Error for ErroWakeWord {}

/// Uma detecção de Palavra_Chave já convertida para os nomes do Ciclops.
#[derive(Debug, Clone, PartialEq)]
pub struct DeteccaoWakeWord {
    /// Nome da Palavra_Chave reconhecida.
    pub nome: String,
    /// Similaridade DTW agregada (0–1) com as gravações de referência.
    pub pontuacao: f32,
    /// Similaridade contra a matriz média das referências (0 se desativada).
    pub pontuacao_media: f32,
    /// Número de quadros parciais que sustentaram a detecção.
    pub quadros_parciais: usize,
}

impl From<ciclops_rustpotter::RustpotterDetection> for DeteccaoWakeWord {
    fn from(deteccao: ciclops_rustpotter::RustpotterDetection) -> Self {
        Self {
            nome: deteccao.name,
            pontuacao: deteccao.score,
            pontuacao_media: deteccao.avg_score,
            quadros_parciais: deteccao.counter,
        }
    }
}

/// Caminho padrão do blob: `${XDG_DATA_HOME}/ciclops/wakeword.model`
/// (por omissão, `~/.local/share/ciclops/wakeword.model`).
pub fn caminho_modelo_padrao() -> Result<PathBuf, ErroWakeWord> {
    Ok(dirs::data_local_dir()
        .ok_or(ErroWakeWord::DiretorioIndisponivel)?
        .join("ciclops")
        .join(NOME_ARQUIVO_MODELO))
}

/// Converte amostras PCM16 mono em um arquivo WAV em memória (cabeçalho RIFF de 44 bytes).
///
/// As amostras já devem estar na taxa de [`TAXA_AMOSTRAGEM`]; é assim que o
/// `rustpotter` recebe as referências no treino e o áudio ao vivo na detecção.
pub fn wav_pcm16(amostras: &[i16]) -> Vec<u8> {
    let tamanho_dados = amostras.len() * 2;
    let mut wav = Vec::with_capacity(44 + tamanho_dados);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32 + tamanho_dados as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // tamanho do chunk fmt
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM inteiro
    wav.extend_from_slice(&CANAIS_MONO.to_le_bytes());
    wav.extend_from_slice(&(TAXA_AMOSTRAGEM as u32).to_le_bytes());
    wav.extend_from_slice(&(TAXA_AMOSTRAGEM as u32 * 2).to_le_bytes()); // bytes/s
    wav.extend_from_slice(&2u16.to_le_bytes()); // bloco de 2 bytes por amostra
    wav.extend_from_slice(&16u16.to_le_bytes()); // 16 bits por amostra
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(tamanho_dados as u32).to_le_bytes());
    for amostra in amostras {
        wav.extend_from_slice(&amostra.to_le_bytes());
    }
    wav
}

/// Treina o wake word com as amostras e persiste no caminho padrão.
///
/// Cada entrada pode ser um WAV (o cabeçalho é inspecionado) ou PCM16 cru em
/// little-endian, que é automaticamente embrulhado em WAV antes de ir ao
/// `rustpotter`. Devolve o caminho do blob gravado.
pub fn treinar(amostras: &[Vec<u8>]) -> Result<PathBuf, ErroWakeWord> {
    let caminho = caminho_modelo_padrao()?;
    treinar_em(amostras, &caminho)?;
    Ok(caminho)
}

/// Variante de [`treinar`] com caminho explícito (útil em testes e em instalações
/// que realocam o diretório de dados).
pub fn treinar_em(amostras: &[Vec<u8>], caminho: &Path) -> Result<(), ErroWakeWord> {
    if !(MIN_AMOSTRAS_TREINO..=MAX_AMOSTRAS_TREINO).contains(&amostras.len()) {
        return Err(ErroWakeWord::NumeroAmostrasInvalido(amostras.len()));
    }

    let mut preparadas: HashMap<String, Vec<u8>> = HashMap::with_capacity(amostras.len());
    for (indice, amostra) in amostras.iter().enumerate() {
        let wav = preparar_amostra(amostra, indice)?;
        preparadas.insert(format!("amostra_{}.wav", indice + 1), wav);
    }

    let referencia = WakewordRef::new_from_sample_buffers(
        NOME_WAKEWORD.to_string(),
        None,
        None,
        preparadas,
        TAMANHO_MFCC,
    )
    .map_err(ErroWakeWord::Detector)?;

    if let Some(pai) = caminho.parent() {
        fs::create_dir_all(pai).map_err(|erro| ErroWakeWord::Persistencia(erro.to_string()))?;
    }
    referencia
        .save_to_file(&caminho.to_string_lossy())
        .map_err(ErroWakeWord::Persistencia)
}

/// Carrega o modelo de um caminho; `Ok(None)` significa "ainda não treinado".
pub fn carregar_modelo(caminho: &Path) -> Result<Option<WakewordRef>, ErroWakeWord> {
    if !caminho.is_file() {
        return Ok(None);
    }
    WakewordRef::load_from_file(&caminho.to_string_lossy())
        .map(Some)
        .map_err(ErroWakeWord::Carregamento)
}

/// Carrega o modelo no caminho padrão, se ele existir (bootstrap da aplicação).
pub fn carregar_modelo_automatico() -> Result<Option<WakewordRef>, ErroWakeWord> {
    carregar_modelo(&caminho_modelo_padrao()?)
}

/// Aceita WAV ou PCM cru, valida a duração de 1–4 s e devolve bytes WAV.
fn preparar_amostra(amostra: &[u8], indice: usize) -> Result<Vec<u8>, ErroWakeWord> {
    if amostra.len() >= 12 && &amostra[..4] == b"RIFF" && &amostra[8..12] == b"WAVE" {
        let segundos = duracao_wav(amostra)?;
        validar_duracao(segundos, indice)?;
        Ok(amostra.to_vec())
    } else {
        if amostra.len() % 2 != 0 {
            return Err(ErroWakeWord::PcmInvalido);
        }
        let segundos = (amostra.len() / 2) as f64 / TAXA_AMOSTRAGEM as f64;
        validar_duracao(segundos, indice)?;
        let pcm: Vec<i16> = amostra
            .chunks_exact(2)
            .map(|par| i16::from_le_bytes([par[0], par[1]]))
            .collect();
        Ok(wav_pcm16(&pcm))
    }
}

fn validar_duracao(segundos: f64, indice: usize) -> Result<(), ErroWakeWord> {
    if !(DURACAO_MIN_AMOSTRA_SEGUNDOS..=DURACAO_MAX_AMOSTRA_SEGUNDOS).contains(&segundos) {
        return Err(ErroWakeWord::DuracaoAmostraInvalida { indice, segundos });
    }
    Ok(())
}

/// Lê a duração de um WAV PCM percorrendo os chunks RIFF.
fn duracao_wav(bytes: &[u8]) -> Result<f64, ErroWakeWord> {
    let invalido = || ErroWakeWord::WavInvalido("cabeçalho RIFF truncado".to_string());
    if bytes.len() < 12 {
        return Err(invalido());
    }
    let mut posicao = 12usize;
    let mut formato: Option<(u16, u16, u16)> = None; // (canais, bits, código)
    let mut tamanho_dados: Option<usize> = None;
    while posicao + 8 <= bytes.len() {
        let id = &bytes[posicao..posicao + 4];
        let tamanho =
            u32::from_le_bytes(bytes[posicao + 4..posicao + 8].try_into().expect("4 bytes")) as usize;
        let inicio = posicao + 8;
        let fim = inicio.saturating_add(tamanho).min(bytes.len());
        match id {
            b"fmt " if fim >= inicio + 16 => {
                let codigo = u16::from_le_bytes([bytes[inicio], bytes[inicio + 1]]);
                let canais = u16::from_le_bytes([bytes[inicio + 2], bytes[inicio + 3]]);
                let taxa = u32::from_le_bytes(
                    bytes[inicio + 4..inicio + 8].try_into().expect("4 bytes"),
                );
                let bits = u16::from_le_bytes([bytes[inicio + 14], bytes[inicio + 15]]);
                if codigo != 1 {
                    return Err(ErroWakeWord::WavInvalido(format!(
                        "formato de compressão {codigo} não é PCM"
                    )));
                }
                if taxa != TAXA_AMOSTRAGEM {
                    return Err(ErroWakeWord::WavInvalido(format!(
                        "taxa de amostragem {taxa} Hz; o contrato exige {TAXA_AMOSTRAGEM} Hz"
                    )));
                }
                formato = Some((canais, bits, codigo));
            }
            b"data" => tamanho_dados = Some(fim - inicio),
            _ => {}
        }
        let proxima = inicio.saturating_add(tamanho).saturating_add(tamanho % 2);
        if proxima <= posicao {
            break;
        }
        posicao = proxima;
    }
    let (canais, bits, _) =
        formato.ok_or_else(|| ErroWakeWord::WavInvalido("chunk fmt ausente".to_string()))?;
    let tamanho_dados = tamanho_dados
        .ok_or_else(|| ErroWakeWord::WavInvalido("chunk data ausente".to_string()))?;
    let bytes_por_amostra = (bits / 8) as usize;
    if bytes_por_amostra == 0 {
        return Err(ErroWakeWord::WavInvalido("bits por amostra inválido".to_string()));
    }
    let total_amostras = tamanho_dados / (bytes_por_amostra * canais as usize);
    Ok(total_amostras as f64 / TAXA_AMOSTRAGEM as f64)
}

/// Motor de wake word residente no Núcleo: detém o detector e a janela de amostras.
pub struct MotorWakeWord {
    detector: Rustpotter,
    /// Amostras de sobra até completar um quadro do tamanho exigido pelo detector.
    pendentes: Vec<i16>,
    /// Quantos quadros nativos do motor (30 ms) foram entregues ao detector.
    quadros_analisados: usize,
    modelo_carregado: bool,
    caminho_modelo: PathBuf,
}

impl MotorWakeWord {
    /// Cria o motor no caminho padrão, carregando o modelo automaticamente se existir.
    pub fn novo() -> Result<Self, ErroWakeWord> {
        Self::com_caminho(caminho_modelo_padrao()?)
    }

    /// Cria o motor com um caminho explícito (.carregamento também é automático).
    pub fn com_caminho(caminho_modelo: PathBuf) -> Result<Self, ErroWakeWord> {
        let mut configuracao = RustpotterConfig::default();
        configuracao.fmt.sample_rate = TAXA_AMOSTRAGEM as usize;
        configuracao.fmt.sample_format = SampleFormat::I16;
        configuracao.fmt.channels = CANAIS_MONO;
        configuracao.fmt.endianness = Endianness::Little;
        configuracao.detector.threshold = LIMIAR_PONTUACAO;
        configuracao.detector.min_scores = MIN_PONTUACOES_PARCIAIS;
        // O portão de voz do próprio motor (`detector.vad_mode`) fica desligado de
        // propósito: o VAD do `rustpotter` compara a energia de cada quadro MFCC com
        // o mínimo da janela de 50 quadros e só libera a comparação DTW quando
        // algum quadro o dobro desse mínimo. Num sinal de amplitude constante —
        // como o tom sintético dos testes e como os trechos estáveis da fala — essa
        // razão nunca é atingida e a detecção deixa de acontecer. A disciplina de
        // CPU do laço vem do agrupamento nativo do motor (quadros de 30 ms, salto
        // MFCC de 10 ms) e da ausência de busy-spin, não de um portão que cega o
        // detector. O custo real é medido pela suíte de desempenho (Req 14.4).

        let detector = Rustpotter::new(&configuracao).map_err(ErroWakeWord::Detector)?;
        let mut motor = Self {
            detector,
            pendentes: Vec::new(),
            quadros_analisados: 0,
            modelo_carregado: false,
            caminho_modelo,
        };
        motor.recarregar()?;
        Ok(motor)
    }

    /// (Re)carrega o blob do disco. Devolve `true` se um modelo foi instalado.
    pub fn recarregar(&mut self) -> Result<bool, ErroWakeWord> {
        self.detector.remove_wakewords();
        self.modelo_carregado = match carregar_modelo(&self.caminho_modelo)? {
            Some(referencia) => {
                self.detector
                    .add_wakeword_ref(NOME_WAKEWORD, referencia)
                    .map_err(ErroWakeWord::Detector)?;
                true
            }
            None => false,
        };
        Ok(self.modelo_carregado)
    }

    /// Treina a partir das amostras, persiste no caminho do motor e recarrega.
    pub fn treinar_e_recarregar(&mut self, amostras: &[Vec<u8>]) -> Result<(), ErroWakeWord> {
        treinar_em(amostras, &self.caminho_modelo)?;
        self.recarregar()?;
        Ok(())
    }

    /// `true` quando há um modelo de wake word ativo no detector.
    pub fn modelo_carregado(&self) -> bool {
        self.modelo_carregado
    }

    /// Caminho do blob usado por este motor.
    pub fn caminho_modelo(&self) -> &Path {
        &self.caminho_modelo
    }

    /// Número de amostras PCM16 que o detector espera por chamada (480 a 16 kHz).
    pub fn amostras_por_quadro(&self) -> usize {
        self.detector.get_samples_per_frame()
    }

    /// Melhor detecção parcial pendente (diagnóstico e ajuste de limiares).
    pub fn deteccao_parcial(&self) -> Option<DeteccaoWakeWord> {
        self.detector.get_partial_detection().map(|deteccao| DeteccaoWakeWord {
            nome: deteccao.name.clone(),
            pontuacao: deteccao.score,
            pontuacao_media: deteccao.avg_score,
            quadros_parciais: deteccao.counter,
        })
    }

    /// Alimenta o detector com um quadro PCM16 16 kHz mono da captura contínua.
    ///
    /// O `cpal` entrega quadros de 512 amostras e o `rustpotter` pede 480 (30 ms),
    /// então as sobras são retidas para a próxima chamada. Devolve a primeira
    /// detecção completa ocorrida nesse quadro, se houver.
    pub fn processar_quadro(&mut self, quadro: &QuadroAudio) -> Option<DeteccaoWakeWord> {
        self.processar_amostras(&quadro.amostras)
    }

    /// Mesmo contrato de [`Self::processar_quadro`], para amostras avulsas.
    ///
    /// As amostras são acumuladas até o tamanho nativo do motor (480 amostras,
    /// 30 ms) e só então entregues ao detector. É a disciplina de CPU do laço: a
    /// comparação DTW roda no ritmo do motor, nunca uma vez por amostra e nunca
    /// uma vez por quadro capturado.
    pub fn processar_amostras(&mut self, amostras: &[i16]) -> Option<DeteccaoWakeWord> {
        if !self.modelo_carregado {
            return None;
        }
        self.pendentes.extend_from_slice(amostras);
        let tamanho_quadro = self.amostras_por_quadro();
        let mut primeira: Option<DeteccaoWakeWord> = None;
        while self.pendentes.len() >= tamanho_quadro {
            let bloco: Vec<i16> = self.pendentes.drain(..tamanho_quadro).collect();
            self.quadros_analisados += 1;
            if let Some(resultado) = self.detector.process_samples(bloco) {
                if primeira.is_none() {
                    primeira = Some(resultado.into());
                }
            }
        }
        primeira
    }

    /// Quantos quadros nativos do motor (30 ms) foram entregues ao detector.
    ///
    /// Determina o custo real do laço: o motor consome o áudio no próprio ritmo
    /// (480 amostras), de modo que o número de quadros analisados acompanha o
    /// tamanho do áudio e não o número de chamadas.
    pub fn quadros_analisados(&self) -> usize {
        self.quadros_analisados
    }
}

/// Fotografia numérica dos contadores do laço de detecção contínua.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InstantaneoLoop {
    /// Quadros recebidos do canal da captura.
    pub quadros_recebidos: usize,
    /// Quadros nativos do motor (30 ms) entregues ao detector — o ritmo real da
    /// comparação DTW.
    pub quadros_analisados: usize,
    /// Detecções da Palavra_Chave emitidas no canal de detecções.
    pub deteccoes_emitidas: usize,
}

/// Contadores do laço de detecção contínua, observáveis enquanto ele corre.
///
/// São compartilhados por `Arc` porque o laço roda em uma tarefa dedicada: quem
/// o inicia (o bootstrap do Núcleo) precisa ler o progresso sem disputar a posse
/// do motor.
#[derive(Debug, Default)]
pub struct ContadoresLoop {
    quadros_recebidos: AtomicUsize,
    quadros_analisados: AtomicUsize,
    deteccoes_emitidas: AtomicUsize,
}

impl ContadoresLoop {
    /// Fotografia numérica dos contadores.
    pub fn instantaneo(&self) -> InstantaneoLoop {
        InstantaneoLoop {
            quadros_recebidos: self.quadros_recebidos.load(Ordering::Relaxed),
            quadros_analisados: self.quadros_analisados.load(Ordering::Relaxed),
            deteccoes_emitidas: self.deteccoes_emitidas.load(Ordering::Relaxed),
        }
    }
}

/// Supervisor do laço de detecção contínua da Palavra_Chave (design seção 6.4;
/// Requisito 5.1).
///
/// # Contrato
///
/// - O laço é o **único consumidor** do canal de quadros entregue pela captura
///   (`cpal`): cada quadro vai para o motor de detecção e, quando configurado, é
///   repassado à Janela_Escuta (tarefa 6.5), que decide entre descartá-lo e
///   retê-lo como áudio do Comando_Voz. Não há segundo stream, nem IPC, nem
///   D-Bus no caminho crítico.
/// - Nenhum processo `ciclops-sttd` é carregado, executado ou mencionado por
///   este caminho: o wake word fica ativo *sem exigir o STT carregado*
///   (Requisito 5.1, literal). O STT só nasce depois que a Janela_Escuta
///   captura o Comando_Voz (tarefa 6.8).
/// - A voz habilitada governa o laço (Requisito 13.4): com a voz desabilitada
///   nenhum quadro é processado, nenhuma detecção é emitida e o laço termina.
///
/// # Disciplina de CPU
///
/// - **Sem busy-spin:** a tarefa dorme no canal (`recv().await`); não há
///   polling, `sleep` fixo nem laço ocupado.
/// - **Sem DTW por quadro capturado:** os quadros da captura (512 amostras) são
///   acumulados até o tamanho nativo do motor (480 amostras, 30 ms) e só então
///   entregues ao detector, que faz a própria janela MFCC com passo de 10 ms.
/// - **Sem trabalho de silenciar o motor:** o laço não inventa portões de voz
///   próprios; ele entrega o áudio no ritmo do motor e deixa o motor decidir
///   (design seção 10: MFCC + distância vetorial por quadro, sem inferência de
///   rede neural). O custo de repouso é medido pela suíte de desempenho do
///   Requisito 14.4, com o wake word ativo.
pub struct LoopDeteccao {
    motor: MotorWakeWord,
    quadros: mpsc::Receiver<QuadroAudio>,
    deteccoes: Option<mpsc::Sender<EventoDeteccao>>,
    quadros_janela: Option<mpsc::Sender<QuadroAudio>>,
    voz_habilitada: Arc<AtomicBool>,
    contadores: Arc<ContadoresLoop>,
}

impl LoopDeteccao {
    /// Cria o laço sobre o canal de quadros entregue pela captura.
    ///
    /// Sem modelo treinado o motor não faz nenhuma comparação DTW: o laço
    /// consome e descarta os quadros até o modelo ser carregado.
    pub fn nova(motor: MotorWakeWord, quadros: mpsc::Receiver<QuadroAudio>) -> Self {
        Self {
            motor,
            quadros,
            deteccoes: None,
            quadros_janela: None,
            voz_habilitada: Arc::new(AtomicBool::new(true)),
            contadores: Arc::new(ContadoresLoop::default()),
        }
    }

    /// Define o canal de detecções — a costura com a Janela_Escuta (tarefa 6.5).
    ///
    /// É o canal devolvido por [`crate::voz::janela_escuta::JanelaEscuta::remetente_deteccoes`].
    pub fn com_deteccoes(mut self, deteccoes: mpsc::Sender<EventoDeteccao>) -> Self {
        self.deteccoes = Some(deteccoes);
        self
    }

    /// Define o canal de quadros repassados à Janela_Escuta (tarefa 6.5).
    ///
    /// A janela é quem decide, entre descartar e reter, o que fazer com cada
    /// quadro; o laço só redireciona o mesmo fluxo de áudio.
    pub fn com_quadros_janela(mut self, quadros: mpsc::Sender<QuadroAudio>) -> Self {
        self.quadros_janela = Some(quadros);
        self
    }

    /// Define a bandeira de voz habilitada (Requisito 13.4).
    pub fn com_voz(mut self, voz_habilitada: Arc<AtomicBool>) -> Self {
        self.voz_habilitada = voz_habilitada;
        self
    }

    /// Contadores compartilhados do laço, observáveis enquanto ele corre.
    pub fn contadores(&self) -> Arc<ContadoresLoop> {
        Arc::clone(&self.contadores)
    }

    /// Executa o laço até o canal de quadros fechar ou a voz ser desabilitada.
    ///
    /// A detecção é enviada **antes** de o quadro corrente ser repassado à
    /// Janela_Escuta: assim a janela abre no primeiro quadro seguinte e o áudio
    /// do Comando_Voz é capturado sem o rabo da própria Palavra_Chave.
    pub async fn executar(mut self) {
        while let Some(quadro) = self.quadros.recv().await {
            if !self.voz_habilitada.load(Ordering::Relaxed) {
                tracing::info!("voz desabilitada: laço de detecção contínua encerrado");
                break;
            }
            self.contadores.quadros_recebidos.fetch_add(1, Ordering::Relaxed);
            if let Some(deteccao) = self.motor.processar_quadro(&quadro) {
                self.contadores.deteccoes_emitidas.fetch_add(1, Ordering::Relaxed);
                tracing::info!(
                    nome = %deteccao.nome,
                    pontuacao = deteccao.pontuacao,
                    "Palavra_Chave detectada — abrindo a Janela_Escuta (sem carregar o STT)"
                );
                if let Some(remetente) = &self.deteccoes {
                    if remetente
                        .send(EventoDeteccao::com_instante(Instant::now()))
                        .await
                        .is_err()
                    {
                        tracing::warn!(
                            "canal de detecções fechado: a Janela_Escuta não está mais acompanhando"
                        );
                    }
                }
            }
            if let Some(remetente) = &self.quadros_janela {
                let _ = remetente.send(quadro).await;
            }
            // O ritmo da comparação DTW é o do motor (quadros de 30 ms), não o
            // do quadro capturado: é esse contador que mede o custo do laço.
            self.contadores
                .quadros_analisados
                .store(self.motor.quadros_analisados(), Ordering::Relaxed);
        }
        tracing::debug!("laço de detecção contínua encerrado");
    }

    /// Executa o laço em uma tarefa dedicada e devolve o `JoinHandle`.
    pub fn iniciar(self) -> JoinHandle<()> {
        tokio::spawn(self.executar())
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    /// Caminho de um modelo que não existe — o motor fica sem wake word.
    fn caminho_inexistente() -> PathBuf {
        PathBuf::from("/tmp/ciclops-wakeword-modelo-inexistente")
    }

    /// Motor sem modelo: nenhum quadro chega ao detector (nenhuma comparação DTW).
    #[test]
    fn motor_sem_modelo_nao_analisa_nenhum_quadro() {
        let mut motor = MotorWakeWord::com_caminho(caminho_inexistente()).expect("motor sem modelo");
        assert!(!motor.modelo_carregado());

        let quadro = QuadroAudio {
            amostras: vec![0; 512],
        };
        assert!(motor.processar_quadro(&quadro).is_none());
        assert_eq!(motor.quadros_analisados(), 0);
    }

    /// O tamanho nativo do motor é o do `rustpotter`: 480 amostras (30 ms a 16 kHz).
    #[test]
    fn tamanho_nativo_do_quadro_do_motor() {
        let motor =
            MotorWakeWord::com_caminho(caminho_inexistente()).expect("motor sem modelo");
        assert_eq!(motor.amostras_por_quadro(), 480);
    }
}
