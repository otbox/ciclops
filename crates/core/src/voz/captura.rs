//! Captura contínua de áudio via `cpal` (design seções 3.1, 6.4 e 10; Requisitos 5.1, 13.4, 15.1).
//!
//! `cpal` foi escolhida na seção 3.1 do design porque abstrai ALSA/Pulse/PipeWire pelo
//! backend ALSA já confirmado nesta máquina (`pactl info` mostra PipeWire 1.6.9 por trás
//! da compatibilidade Pulse). Nenhum áudio sai do processo: a captação é inteiramente
//! local (Requisito 15.1, Risco R-1) e este módulo não tem cliente HTTP nem LLM.
//!
//! # Contrato
//!
//! - [`CapturaAudio::habilitar`] abre o stream **somente quando a voz está habilitada**
//!   (Requisito 13.4) e devolve um canal assíncrono de [`QuadroAudio`]: PCM16, 16 kHz, mono.
//! - [`CapturaAudio::desabilitar`] derruba o stream e a tarefa de repasse, liberando o
//!   dispositivo em muito menos que os 5 s do Requisito 13.4 (transição `WakeWordAtivo →
//!   SemVoz` da seção 6.4 do design).
//! - O callback do `cpal` roda na thread de áudio do dispositivo e só faz duas coisas:
//!   converter o formato nativo para PCM16 16 kHz mono e copiar para um buffer circular
//!   limitado. A ponte para o `tokio` é feita por [`tokio::sync::Notify`], não por polling:
//!   a tarefa consumidora dorme até haver áudio (sem busy-loop, análise de CPU da seção 10).
//! - O buffer circular guarda [`DURACAO_BUFFER_SEGUNDOS`] de áudio (≈250 KiB), o "ring
//!   buffer de poucos segundos a 16 kHz mono ≈ centenas de KiB" da seção 10, para que a
//!   janela de escuta de 8 s (Requisito 5.5) tenha o áudio recente disponível sem crescer
//!   sem limite quando o consumidor estiver atrasado: as amostras mais antigas são
//!   sobrescritas.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    Device, Error as CpalError, FromSample, I24, InputCallbackInfo, Sample, SampleFormat,
    SizedSample, Stream, StreamConfig, SupportedStreamConfigRange, U24,
};
use std::fmt;
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, Notify};
use tokio::task::JoinHandle;

/// Taxa de amostragem PCM exigida pelo contrato de voz (design seção 6.3).
pub const TAXA_AMOSTRAGEM: u32 = 16_000;
/// Mono: o STT e o wake word consomem um único canal (design seções 4 e 6.3).
pub const CANAIS_MONO: u16 = 1;
/// Segundos de áudio retidos no buffer circular (seção 10: centenas de KiB).
pub const DURACAO_BUFFER_SEGUNDOS: usize = 8;
/// Capacidade do buffer circular, em amostras PCM16 mono.
pub const CAPACIDADE_BUFFER_AMOSTRAS: usize = DURACAO_BUFFER_SEGUNDOS * TAXA_AMOSTRAGEM as usize;
/// Granularidade de um quadro entregue ao canal: 32 ms a 16 kHz.
pub const TAMANHO_QUADRO_AMOSTRAS: usize = 512;
/// Quadros à frente na ponte assíncrona (1 s): o limite real de memória é o buffer circular.
const CAPACIDADE_CANAL_QUADROS: usize = 32;

/// Um bloco de áudio PCM16, 16 kHz, mono, entregue pelo canal assíncrono.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuadroAudio {
    /// Amostras PCM16 em ordem temporal; uma amostra por instante a 16 kHz.
    pub amostras: Vec<i16>,
}

impl QuadroAudio {
    /// Duração do quadro na taxa de amostragem do contrato.
    pub fn duracao(&self) -> std::time::Duration {
        std::time::Duration::from_secs_f64(self.amostras.len() as f64 / TAXA_AMOSTRAGEM as f64)
    }
}

/// Falhas ao abrir, configurar ou servir o stream de captura.
#[derive(Debug)]
pub enum ErroCaptura {
    /// O host de áudio não expõe nenhum dispositivo de entrada.
    NenhumDispositivoEntrada,
    /// Não foi possível consultar as configurações de entrada do dispositivo.
    NenhumaConfiguracaoEntrada,
    /// `habilitar` foi chamado com o stream já aberto.
    JaHabilitada,
    /// Configuração de entrada inválida retornada pelo dispositivo.
    ConfiguracaoInvalida(String),
    /// Formato de amostra que este módulo não sabe converter para PCM16.
    FormatoNaoSuportado(SampleFormat),
    /// Falha reportada pelo `cpal` (dispositivo ocupado, permissão, configuração, etc.).
    Cpal(CpalError),
}

impl fmt::Display for ErroCaptura {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NenhumDispositivoEntrada => {
                write!(f, "nenhum dispositivo de captura de áudio disponível")
            }
            Self::NenhumaConfiguracaoEntrada => {
                write!(f, "nenhuma configuração de entrada suportada pelo dispositivo")
            }
            Self::JaHabilitada => write!(f, "a captura de áudio já está habilitada"),
            Self::ConfiguracaoInvalida(detalhe) => write!(f, "configuração inválida: {detalhe}"),
            Self::FormatoNaoSuportado(formato) => {
                write!(f, "formato de amostra não suportado na captura: {formato:?}")
            }
            Self::Cpal(erro) => write!(f, "falha do cpal na captura de áudio: {erro}"),
        }
    }
}

impl std::error::Error for ErroCaptura {}

impl From<CpalError> for ErroCaptura {
    fn from(erro: CpalError) -> Self {
        Self::Cpal(erro)
    }
}

/// Buffer circular de amostras PCM16: o produtor sobrescreve a amostra mais antiga
/// quando chega ao limite, mantendo o consumo de memória constante (design seção 10).
#[derive(Debug)]
struct BufferCircular {
    amostras: Vec<i16>,
    inicio: usize,
    comprimento: usize,
}

impl BufferCircular {
    fn nova(capacidade: usize) -> Self {
        assert!(capacidade > 0, "o buffer circular precisa de capacidade > 0");
        Self {
            amostras: vec![0; capacidade],
            inicio: 0,
            comprimento: 0,
        }
    }

    fn escrever(&mut self, novas: &[i16]) {
        let capacidade = self.amostras.len();
        for &amostra in novas {
            if self.comprimento < capacidade {
                let fim = (self.inicio + self.comprimento) % capacidade;
                self.amostras[fim] = amostra;
                self.comprimento += 1;
            } else {
                self.amostras[self.inicio] = amostra;
                self.inicio = (self.inicio + 1) % capacidade;
            }
        }
    }

    fn limpar(&mut self) {
        self.inicio = 0;
        self.comprimento = 0;
    }

    fn ler(&mut self, maximo: usize) -> Vec<i16> {
        let quantidade = maximo.min(self.comprimento);
        let capacidade = self.amostras.len();
        let mut saida = Vec::with_capacity(quantidade);
        for _ in 0..quantidade {
            saida.push(self.amostras[self.inicio]);
            self.inicio = (self.inicio + 1) % capacidade;
            self.comprimento -= 1;
        }
        saida
    }

    #[cfg(test)]
    fn comprimento(&self) -> usize {
        self.comprimento
    }
}

/// Estado partilhado entre a thread de áudio do `cpal` e a tarefa assíncrona.
///
/// O `Mutex` protege uma seção crítica curta (uma cópia de no máximo 512 amostras);
/// o `Notify` é o único mecanismo de espera do consumidor — nunca há polling.
#[derive(Debug)]
struct EstadoCaptura {
    buffer: Mutex<BufferCircular>,
    notificador: Notify,
}

impl EstadoCaptura {
    fn nova() -> Self {
        Self {
            buffer: Mutex::new(BufferCircular::nova(CAPACIDADE_BUFFER_AMOSTRAS)),
            notificador: Notify::new(),
        }
    }

    /// Descarta o áudio retido para que uma nova habilitação comece do zero.
    fn limpar(&self) {
        let mut buffer = self.buffer.lock().unwrap_or_else(|erro| erro.into_inner());
        buffer.limpar();
    }

    /// Entrada do callback de áudio (e das fontes sintéticas dos testes).
    fn escrever(&self, amostras: &[i16]) {
        if amostras.is_empty() {
            return;
        }
        {
            let mut buffer = self.buffer.lock().unwrap_or_else(|erro| erro.into_inner());
            buffer.escrever(amostras);
        }
        self.notificador.notify_one();
    }

    /// Espera por um quadro sem busy-loop: dorme em `Notify` enquanto o buffer está vazio.
    async fn proximo_quadro(&self) -> Vec<i16> {
        loop {
            let quadro = {
                let mut buffer = self.buffer.lock().unwrap_or_else(|erro| erro.into_inner());
                buffer.ler(TAMANHO_QUADRO_AMOSTRAS)
            };
            if !quadro.is_empty() {
                return quadro;
            }
            self.notificador.notified().await;
        }
    }
}

/// Faz a ponte entre o estado de captura (thread de áudio) e um canal `tokio`.
fn iniciar_repassador(estado: Arc<EstadoCaptura>) -> (JoinHandle<()>, mpsc::Receiver<QuadroAudio>) {
    let (remetente, receptor) = mpsc::channel(CAPACIDADE_CANAL_QUADROS);
    let tarefa = tokio::spawn(async move {
        loop {
            let quadro = estado.proximo_quadro().await;
            if remetente.send(QuadroAudio { amostras: quadro }).await.is_err() {
                // O receptor foi descartado: não há mais ninguém para consumir áudio.
                break;
            }
        }
    });
    (tarefa, receptor)
}

/// Converte o formato nativo do dispositivo para PCM16 16 kHz mono.
///
/// O `to_sample::<i16>()` do `cpal` faz a conversão de formato (f32 em `[-1, 1]`, u16 com
/// centro em 32768, etc.); o downmix usa um acumulador `i32` para não estourar ao somar
/// canais. A taxa é ajustada por interpolação linear com um cursor fracionário que
/// atravessa os blocos, para não haver descontinuidade entre callbacks.
#[derive(Debug)]
struct ConversorParaPcm16Mono {
    canais: usize,
    passo: f64,
    pendentes: Vec<i16>,
    posicao: f64,
}

impl ConversorParaPcm16Mono {
    fn nova(canais: u16, taxa_entrada: u32) -> Result<Self, ErroCaptura> {
        if canais == 0 {
            return Err(ErroCaptura::ConfiguracaoInvalida(
                "dispositivo reportou zero canais de entrada".into(),
            ));
        }
        if taxa_entrada == 0 {
            return Err(ErroCaptura::ConfiguracaoInvalida(
                "dispositivo reportou taxa de amostragem zero".into(),
            ));
        }
        Ok(Self {
            canais: canais as usize,
            passo: taxa_entrada as f64 / TAXA_AMOSTRAGEM as f64,
            pendentes: Vec::new(),
            posicao: 0.0,
        })
    }

    fn processar<S: Sample>(&mut self, amostras: &[S]) -> Vec<i16>
    where
        i16: FromSample<S>,
    {
        if amostras.is_empty() {
            return Vec::new();
        }

        for quadro in amostras.chunks(self.canais) {
            if quadro.len() < self.canais {
                break; // bloco incompleto no fim: não é um quadro de áudio válido
            }
            let soma: i32 = quadro.iter().map(|amostra| amostra.to_sample::<i16>() as i32).sum();
            self.pendentes.push((soma / self.canais as i32) as i16);
        }

        if self.passo == 1.0 {
            return self.pendentes.drain(..).collect();
        }

        let capacidade_estimada = (self.pendentes.len() as f64 / self.passo) as usize + 1;
        let mut saida = Vec::with_capacity(capacidade_estimada);
        while self.posicao + 1.0 < self.pendentes.len() as f64 {
            let indice = self.posicao as usize; // `posicao` é sempre >= 0
            let fracao = self.posicao - indice as f64;
            let atual = self.pendentes[indice] as f64;
            let seguinte = self.pendentes[indice + 1] as f64;
            saida.push((atual + (seguinte - atual) * fracao).round() as i16);
            self.posicao += self.passo;
        }

        // Descarta o que já foi consumido, preservando a última amostra como extremidade
        // esquerda da próxima interpolação e mantendo a fase do cursor.
        let descartar = (self.posicao as usize).min(self.pendentes.len().saturating_sub(1));
        if descartar > 0 {
            self.pendentes.drain(..descartar);
            self.posicao -= descartar as f64;
        }
        saida
    }
}

fn construir_stream<S>(
    dispositivo: &Device,
    config: &StreamConfig,
    estado: Arc<EstadoCaptura>,
) -> Result<Stream, ErroCaptura>
where
    S: SizedSample + Send + 'static,
    i16: FromSample<S>,
{
    let mut conversor = ConversorParaPcm16Mono::nova(config.channels, config.sample_rate)?;
    dispositivo.build_input_stream::<S, _, _>(
        *config,
        move |dados: &[S], _info: &InputCallbackInfo| {
            let quadro = conversor.processar(dados);
            estado.escrever(&quadro);
        },
        |erro| tracing::error!("erro no stream de captura de áudio: {erro}"),
        None,
    )
    .map_err(ErroCaptura::from)
}

fn construir_stream_para_formato(
    dispositivo: &Device,
    config: &StreamConfig,
    formato: SampleFormat,
    estado: Arc<EstadoCaptura>,
) -> Result<Stream, ErroCaptura> {
    match formato {
        SampleFormat::I8 => construir_stream::<i8>(dispositivo, config, estado),
        SampleFormat::I16 => construir_stream::<i16>(dispositivo, config, estado),
        SampleFormat::I24 => construir_stream::<I24>(dispositivo, config, estado),
        SampleFormat::I32 => construir_stream::<i32>(dispositivo, config, estado),
        SampleFormat::I64 => construir_stream::<i64>(dispositivo, config, estado),
        SampleFormat::U8 => construir_stream::<u8>(dispositivo, config, estado),
        SampleFormat::U16 => construir_stream::<u16>(dispositivo, config, estado),
        SampleFormat::U24 => construir_stream::<U24>(dispositivo, config, estado),
        SampleFormat::U32 => construir_stream::<u32>(dispositivo, config, estado),
        SampleFormat::U64 => construir_stream::<u64>(dispositivo, config, estado),
        SampleFormat::F32 => construir_stream::<f32>(dispositivo, config, estado),
        SampleFormat::F64 => construir_stream::<f64>(dispositivo, config, estado),
        outro => Err(ErroCaptura::FormatoNaoSuportado(outro)),
    }
}

/// Ordem de preferência na escolha do formato nativo: I16 é o mais barato de converter.
const FORMATOS_PREFERIDOS: [SampleFormat; 12] = [
    SampleFormat::I16,
    SampleFormat::F32,
    SampleFormat::U16,
    SampleFormat::I24,
    SampleFormat::U24,
    SampleFormat::I32,
    SampleFormat::U32,
    SampleFormat::I64,
    SampleFormat::U64,
    SampleFormat::F64,
    SampleFormat::I8,
    SampleFormat::U8,
];

/// Escolhe a configuração de entrada mais próxima de 16 kHz mono.
///
/// Se o dispositivo aceitar 16 kHz, o áudio chega exatamente no contrato; caso contrário
/// usa-se a configuração padrão e o conversor faz downmix/interpolação. Assim o canal
/// entregue é sempre PCM16 16 kHz mono, independentemente do dispositivo (seção 3.1).
fn escolher_configuracao(
    dispositivo: &Device,
) -> Result<(StreamConfig, SampleFormat), ErroCaptura> {
    let faixas: Vec<SupportedStreamConfigRange> = dispositivo.supported_input_configs()?.collect();
    let taxa = TAXA_AMOSTRAGEM;

    let mut escolhida: Option<&SupportedStreamConfigRange> = None;
    for formato in FORMATOS_PREFERIDOS {
        if let Some(faixa) = faixas.iter().find(|faixa| {
            faixa.channels() == CANAIS_MONO
                && faixa.sample_format() == formato
                && faixa.contains_rate(taxa)
        }) {
            escolhida = Some(faixa);
            break;
        }
    }

    if escolhida.is_none() {
        // Aceita 16 kHz com mais de um canal: o conversor faz o downmix para mono.
        escolhida = faixas.iter().find(|faixa| faixa.contains_rate(taxa));
    }

    if let Some(faixa) = escolhida {
        let formato = faixa.sample_format();
        let config = faixa
            .try_with_sample_rate(taxa)
            .ok_or_else(|| ErroCaptura::ConfiguracaoInvalida("taxa fora da faixa".into()))?
            .config();
        return Ok((config, formato));
    }

    let padrao = dispositivo
        .default_input_config()
        .map_err(|_| ErroCaptura::NenhumaConfiguracaoEntrada)?;
    Ok((padrao.config(), padrao.sample_format()))
}

/// Dono do stream de captura. Vive em memória apenas enquanto a voz estiver habilitada.
pub struct CapturaAudio {
    estado: Arc<EstadoCaptura>,
    stream: Option<Stream>,
    tarefa: Option<JoinHandle<()>>,
}

impl Default for CapturaAudio {
    fn default() -> Self {
        Self::nova()
    }
}

impl CapturaAudio {
    /// Cria uma captura desabilitada: nenhum dispositivo é aberto neste ponto.
    pub fn nova() -> Self {
        Self {
            estado: Arc::new(EstadoCaptura::nova()),
            stream: None,
            tarefa: None,
        }
    }

    /// Verdadeiro enquanto o stream de áudio estiver aberto (voz habilitada).
    pub fn esta_habilitada(&self) -> bool {
        self.stream.is_some()
    }

    /// Abre o stream de captura — chamada quando a voz é habilitada (Requisito 13.4).
    ///
    /// Devolve o canal de [`QuadroAudio`] para o consumidor (futuro motor de wake word,
    /// design seção 6.4). O áudio é entregue por callback do dispositivo e repassado ao
    /// `tokio` por `Notify`, sem busy-loop.
    pub fn habilitar(&mut self) -> Result<mpsc::Receiver<QuadroAudio>, ErroCaptura> {
        if self.esta_habilitada() {
            return Err(ErroCaptura::JaHabilitada);
        }

        let dispositivo = cpal::default_host()
            .default_input_device()
            .ok_or(ErroCaptura::NenhumDispositivoEntrada)?;
        tracing::info!(
            dispositivo = ?dispositivo.description().map(|descricao| descricao.name().to_owned()),
            "Abrindo captura contínua de áudio (PCM16, 16 kHz, mono) — voz habilitada"
        );

        let (config, formato) = escolher_configuracao(&dispositivo)?;
        tracing::info!(
            canais = config.channels,
            taxa = config.sample_rate,
            ?formato,
            "Configuração de entrada selecionada"
        );
        let stream = construir_stream_para_formato(
            &dispositivo,
            &config,
            formato,
            Arc::clone(&self.estado),
        )?;
        stream.play()?;

        let (tarefa, receptor) = iniciar_repassador(Arc::clone(&self.estado));
        self.stream = Some(stream);
        self.tarefa = Some(tarefa);
        Ok(receptor)
    }

    /// Fecha o stream e libera o dispositivo — chamada quando a voz é desabilitada
    /// (Requisito 13.4, transição `WakeWordAtivo → SemVoz` da seção 6.4 do design).
    pub fn desabilitar(&mut self) {
        self.stream = None; // derrubar o Stream encerra o callback do dispositivo
        if let Some(tarefa) = self.tarefa.take() {
            tarefa.abort();
        }
        self.estado.limpar();
    }
}

impl Drop for CapturaAudio {
    fn drop(&mut self) {
        // Não deixa a tarefa de repasse nem o dispositivo órfãos se o dono sair sem
        // chamar `desabilitar` explicitamente.
        self.desabilitar();
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn teste_conversao_de_formato_para_pcm16() {
        let mut conversor = ConversorParaPcm16Mono::nova(CANAIS_MONO, TAXA_AMOSTRAGEM).unwrap();
        let entrada: [f32; 5] = [0.0, 0.5, -0.5, 1.0, -1.0];
        assert_eq!(
            conversor.processar(&entrada),
            vec![0, 16_384, -16_384, 32_767, -32_768]
        );
    }

    #[test]
    fn teste_downmix_estereo_para_mono() {
        let mut conversor = ConversorParaPcm16Mono::nova(2, TAXA_AMOSTRAGEM).unwrap();
        let entrada: [i16; 6] = [1_000, 3_000, -1_000, 1_000, 0, 0];
        assert_eq!(conversor.processar(&entrada), vec![2_000, 0, 0]);
    }

    #[test]
    fn teste_resample_48khz_para_16khz_mantem_fase_entre_blocos() {
        let mut conversor = ConversorParaPcm16Mono::nova(CANAIS_MONO, 48_000).unwrap();
        let entrada: Vec<i16> = (0..12).map(|indice| indice * 300).collect();
        // passo = 3: saídas nas posições 0, 3, 6 e 9 da entrada; a posição 12 fica
        // pendente para o próximo bloco.
        assert_eq!(conversor.processar(&entrada), vec![0, 900, 1_800, 2_700]);
        let bloco: [i16; 4] = [3_600, 3_900, 4_200, 4_500];
        assert_eq!(conversor.processar(&bloco), vec![3_600]);
    }

    #[test]
    fn teste_buffer_circular_sobrescreve_amostra_mais_antiga() {
        let mut buffer = BufferCircular::nova(5);
        buffer.escrever(&[1, 2, 3]);
        buffer.escrever(&[4, 5, 6, 7]);
        assert_eq!(buffer.ler(5), vec![3, 4, 5, 6, 7]);
        assert_eq!(buffer.comprimento(), 0);

        buffer.escrever(&[8, 9]);
        buffer.limpar();
        assert!(buffer.ler(5).is_empty());
    }

    #[test]
    fn teste_buffer_tem_poucos_segundos_e_centenas_de_kib() {
        assert_eq!(CAPACIDADE_BUFFER_AMOSTRAS, DURACAO_BUFFER_SEGUNDOS * 16_000);
        let bytes = CAPACIDADE_BUFFER_AMOSTRAS * std::mem::size_of::<i16>();
        assert_eq!(bytes, 256_000);
        assert!((128 * 1024..=512 * 1024).contains(&bytes));
    }

    #[tokio::test]
    async fn teste_quadros_entregues_por_canal_sem_busy_loop() {
        let estado = Arc::new(EstadoCaptura::nova());
        let (_tarefa, mut receptor) = iniciar_repassador(Arc::clone(&estado));

        // Sem áudio, a tarefa dorme em Notify: nenhum quadro é entregue.
        assert!(tokio::time::timeout(Duration::from_millis(50), receptor.recv())
            .await
            .is_err());

        estado.escrever(&[1, 2, 3]);
        let quadro = receptor.recv().await.expect("canal ainda aberto");
        assert_eq!(quadro.amostras, vec![1, 2, 3]);
        assert_eq!(quadro.duracao(), Duration::from_secs_f64(3.0 / 16_000.0));

        let bloco: Vec<i16> = (0..TAMANHO_QUADRO_AMOSTRAS + 10)
            .map(|indice| indice as i16)
            .collect();
        estado.escrever(&bloco);
        assert_eq!(
            receptor.recv().await.unwrap().amostras.len(),
            TAMANHO_QUADRO_AMOSTRAS
        );
        assert_eq!(receptor.recv().await.unwrap().amostras.len(), 10);
    }

    /// Captura com microfone real — MANUAL (o áudio real não é determinístico em CI;
    /// design seção 15). Executar com:
    /// `cargo test -p ciclops-core captura::testes::teste_manual_captura_microfone_real -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "requer microfone real e dispositivo de áudio disponível"]
    async fn teste_manual_captura_microfone_real() {
        let dispositivo = cpal::default_host()
            .default_input_device()
            .expect("dispositivo de entrada de áudio disponível");
        eprintln!(
            "dispositivo: {:?}",
            dispositivo.description().map(|descricao| descricao.name().to_owned())
        );
        eprintln!("configuração padrão: {:?}", dispositivo.default_input_config());
        eprintln!("configuração escolhida: {:?}", escolher_configuracao(&dispositivo));

        let mut captura = CapturaAudio::nova();
        assert!(!captura.esta_habilitada());
        let mut receptor = captura
            .habilitar()
            .expect("dispositivo de entrada de áudio disponível");
        assert!(captura.esta_habilitada());
        assert!(captura.habilitar().is_err(), "segundo habilitar deve falhar");

        let inicio = Instant::now();
        let mut amostras_recebidas = 0usize;
        while inicio.elapsed() < Duration::from_secs(2) {
            match tokio::time::timeout(Duration::from_secs(1), receptor.recv()).await {
                Ok(Some(quadro)) => {
                    assert!(!quadro.amostras.is_empty());
                    assert!(quadro.amostras.len() <= TAMANHO_QUADRO_AMOSTRAS);
                    println!(
                        "quadro recebido: {} amostras, duração {:?}",
                        quadro.amostras.len(),
                        quadro.duracao()
                    );
                    amostras_recebidas += quadro.amostras.len();
                }
                Ok(None) => panic!("canal de captura fechou inesperadamente"),
                Err(_) => break,
            }
        }

        captura.desabilitar();
        assert!(!captura.esta_habilitada());
        assert!(
            amostras_recebidas > 0,
            "nenhum quadro capturado do microfone em 2 s"
        );
    }
}
