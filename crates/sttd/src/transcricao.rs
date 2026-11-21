//! Interface de transcrição e implementação baseada em `whisper-rs`.
//!
//! O traço [`Transcritor`] permite testar o laço de protocolo com uma
//! implementação simulada (stub), sem depender de modelo ou biblioteca nativa.

use std::path::Path;

/// Erro de transcrição ou de carregamento do modelo.
#[derive(Debug)]
pub struct ErroTranscricao(pub String);

impl std::fmt::Display for ErroTranscricao {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ErroTranscricao {}

/// Transcreve áudio PCM 16 kHz mono (amostras `f32` em [-1, 1]) para texto.
pub trait Transcritor {
    fn transcrever(&mut self, audio: &[f32]) -> Result<String, ErroTranscricao>;
}

/// Transcritor real usando whisper.cpp via `whisper-rs` (modelo "base" multilíngue).
pub struct TranscritorWhisper {
    estado: whisper_rs::WhisperState,
}

impl TranscritorWhisper {
    /// Carrega o modelo uma única vez. Deve ser chamado na inicialização,
    /// antes de aceitar o primeiro quadro de áudio.
    pub fn carregar(caminho_modelo: &Path) -> Result<Self, ErroTranscricao> {
        let parametros_ctx = whisper_rs::WhisperContextParameters::default();
        let contexto =
            whisper_rs::WhisperContext::new_with_params(caminho_modelo.to_string_lossy().as_ref(), parametros_ctx)
                .map_err(|e| ErroTranscricao(format!("falha ao carregar modelo: {e:?}")))?;
        let estado = contexto
            .create_state()
            .map_err(|e| ErroTranscricao(format!("falha ao criar estado do whisper: {e:?}")))?;
        Ok(Self { estado })
    }
}

impl Transcritor for TranscritorWhisper {
    fn transcrever(&mut self, audio: &[f32]) -> Result<String, ErroTranscricao> {
        let mut parametros = whisper_rs::FullParams::new(whisper_rs::SamplingStrategy::Greedy {
            best_of: 1,
        });
        parametros.set_language(Some("pt"));
        parametros.set_translate(false);
        parametros.set_print_special(false);
        parametros.set_print_progress(false);
        parametros.set_print_realtime(false);
        parametros.set_print_timestamps(false);

        self.estado
            .full(parametros, audio)
            .map_err(|e| ErroTranscricao(format!("falha ao transcrever: {e:?}")))?;

        let mut texto = String::new();
        for segmento in self.estado.as_iter() {
            // `to_string()` do segmento converte bytes possivelmente inválidos
            // em U+FFFD; aparar espaços em branco ao redor de cada segmento.
            let trecho = segmento.to_string();
            let trecho = trecho.trim();
            if !trecho.is_empty() {
                if !texto.is_empty() {
                    texto.push(' ');
                }
                texto.push_str(trecho);
            }
        }
        Ok(texto)
    }
}

/// Converte bytes PCM 16-bit little-endian mono em amostras `f32` normalizadas.
///
/// Retorna erro se o número de bytes for ímpar.
pub fn pcm_s16le_para_f32(bytes: &[u8]) -> Result<Vec<f32>, ErroTranscricao> {
    if !bytes.len().is_multiple_of(2) {
        return Err(ErroTranscricao(
            "áudio PCM inválido: número ímpar de bytes".to_string(),
        ));
    }
    let amostras_i16: Vec<i16> = bytes
        .chunks_exact(2)
        .map(|par| i16::from_le_bytes([par[0], par[1]]))
        .collect();
    let mut amostras_f32 = vec![0.0f32; amostras_i16.len()];
    whisper_rs::convert_integer_to_float_audio(&amostras_i16, &mut amostras_f32)
        .map_err(|e| ErroTranscricao(format!("falha ao converter áudio: {e:?}")))?;
    Ok(amostras_f32)
}
