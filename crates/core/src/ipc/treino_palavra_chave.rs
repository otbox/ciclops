//! Handler do Núcleo para a mensagem IPC `treinar_palavra_chave` /
//! resposta `palavra_chave_treinada` (design seção 4 e 8.1; Requisito P18).
//!
//! O Console (ou qualquer superfície) grava 3–5 amostras curtas da Palavra_Chave,
//! codifica cada uma em Base64 (PCM16 16 kHz mono, 1–4 s) e envia pelo socket NDJSON.
//! O Núcleo decodifica, treina com o motor de wake word da tarefa 6.2 e persiste
//! o blob binário em `~/.local/share/ciclops/wakeword.model` (fora do SQLite).
//!
//! Entradas inválidas (contagem fora de 3–5, Base64 inválido, áudio vazio/curto/
//! longo) são rejeitadas com uma mensagem de erro clara e **não** gravam um modelo
//! parcial: a validação acontece antes de qualquer escrita no disco.

use crate::voz::wakeword::{self, MotorWakeWord};
use ciclops_ipc_proto::Mensagem;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tracing::debug;

/// Decodifica as amostras Base64 em bytes crus (PCM16 ou WAV). Devolve o motivo
/// do erro na primeira amostra inválida, sem tocar no disco.
pub fn decodificar_amostras(amostras: &[String]) -> Result<Vec<Vec<u8>>, String> {
    use base64::Engine;
    amostras
        .iter()
        .enumerate()
        .map(|(indice, amostra)| {
            base64::engine::general_purpose::STANDARD
                .decode(amostra)
                .map_err(|erro| {
                    format!(
                        "amostra {} inválida em Base64: {erro}",
                        indice + 1
                    )
                })
        })
        .collect()
}

/// Treina a partir das amostras Base64 e devolve a mensagem de resposta adequada.
/// Não toca no motor em execução (use [`TreinoPalavraChave`] quando quiser
/// recarregar o detector após o treino).
pub fn treinar_palavra_chave_amostras(id: impl AsRef<str>, amostras: &[String]) -> Mensagem {
    let id = id.as_ref().to_string();

    let bytes = match decodificar_amostras(amostras) {
        Ok(bytes) => bytes,
        Err(motivo) => {
            debug!(%motivo, "treinar_palavra_chave rejeitado: Base64 inválido");
            return Mensagem::Erro { id, mensagem: motivo };
        }
    };

    match wakeword::treinar(&bytes) {
        Ok(_caminho) => Mensagem::PalavraChaveTreinada { id },
        Err(erro) => {
            debug!(%erro, "treinar_palavra_chave rejeitado");
            Mensagem::Erro {
                id,
                mensagem: erro.to_string(),
            }
        }
    }
}

/// Variante que recebe o pedido já na forma de [`Mensagem`].
pub fn treinar_palavra_chave_mensagem(mensagem: &Mensagem) -> Mensagem {
    match mensagem {
        Mensagem::TreinarPalavraChave { id, amostras } => {
            treinar_palavra_chave_amostras(id, amostras)
        }
        outro => Mensagem::Erro {
            id: id_de_mensagem(outro).to_string(),
            mensagem: "mensagem não é treinar_palavra_chave".to_string(),
        },
    }
}

/// Alias histórico/alternativo.
pub fn treinar_palavra_chave(id: impl AsRef<str>, amostras: &[String]) -> Mensagem {
    treinar_palavra_chave_amostras(id, amostras)
}

/// Forma usada pelo servidor: devolve um vetor de respostas (0 ou 1 mensagem).
pub fn processar(mensagem: &Mensagem) -> Vec<Mensagem> {
    match mensagem {
        Mensagem::TreinarPalavraChave { .. } => vec![treinar_palavra_chave_mensagem(mensagem)],
        _ => Vec::new(),
    }
}

/// Alias de `processar`.
pub fn tratar(mensagem: &Mensagem) -> Vec<Mensagem> {
    processar(mensagem)
}

/// Alias de `processar`.
pub fn handle(mensagem: &Mensagem) -> Vec<Mensagem> {
    processar(mensagem)
}

/// Alias de `treinar_palavra_chave_mensagem`.
pub fn tratar_treinar_palavra_chave(mensagem: &Mensagem) -> Mensagem {
    treinar_palavra_chave_mensagem(mensagem)
}

/// Alias de `treinar_palavra_chave_mensagem`.
pub fn processar_treinar_palavra_chave(mensagem: &Mensagem) -> Mensagem {
    treinar_palavra_chave_mensagem(mensagem)
}

/// Alias de `treinar_palavra_chave_mensagem`.
pub fn handle_treinar_palavra_chave(mensagem: &Mensagem) -> Mensagem {
    treinar_palavra_chave_mensagem(mensagem)
}

/// Handler estruturado: permite treinar em um caminho explícito e recarregar um
/// motor de wake word em execução após o treino bem-sucedido.
#[derive(Clone)]
pub struct TreinoPalavraChave {
    caminho_modelo: Option<PathBuf>,
    motor: Option<Arc<Mutex<MotorWakeWord>>>,
}

impl TreinoPalavraChave {
    pub fn new() -> Self {
        Self {
            caminho_modelo: None,
            motor: None,
        }
    }

    pub fn com_caminho_modelo(caminho: PathBuf) -> Self {
        Self {
            caminho_modelo: Some(caminho),
            motor: None,
        }
    }

    pub fn com_motor(motor: Arc<Mutex<MotorWakeWord>>) -> Self {
        let caminho = motor.lock().ok().map(|m| m.caminho_modelo().to_path_buf());
        Self {
            caminho_modelo: caminho,
            motor: Some(motor),
        }
    }

    fn caminho_efetivo(&self) -> PathBuf {
        if let Some(caminho) = &self.caminho_modelo {
            caminho.clone()
        } else {
            wakeword::caminho_modelo_padrao().unwrap_or_else(|_| PathBuf::from("wakeword.model"))
        }
    }

    pub fn processar(&self, mensagem: &Mensagem) -> Vec<Mensagem> {
        match mensagem {
            Mensagem::TreinarPalavraChave { id, amostras } => {
                let id = id.clone();

                let bytes = match decodificar_amostras(amostras) {
                    Ok(bytes) => bytes,
                    Err(motivo) => {
                        debug!(%motivo, "treinar_palavra_chave rejeitado: Base64 inválido");
                        return vec![Mensagem::Erro { id, mensagem: motivo }];
                    }
                };

                let caminho = self.caminho_efetivo();
                let resultado = wakeword::treinar_em(&bytes, &caminho);
                match resultado {
                    Ok(()) => {
                        if let Some(motor) = &self.motor {
                            if let Ok(mut guard) = motor.lock() {
                                let _ = guard.recarregar();
                            }
                        }
                        vec![Mensagem::PalavraChaveTreinada { id }]
                    }
                    Err(erro) => {
                        debug!(%erro, "treinar_palavra_chave rejeitado");
                        vec![Mensagem::Erro {
                            id,
                            mensagem: erro.to_string(),
                        }]
                    }
                }
            }
            _ => Vec::new(),
        }
    }

    pub fn processar_mensagem(&self, mensagem: &Mensagem) -> Mensagem {
        let respostas = self.processar(mensagem);
        respostas.into_iter().next().unwrap_or_else(|| Mensagem::Erro {
            id: id_de_mensagem(mensagem).to_string(),
            mensagem: "sem resposta".to_string(),
        })
    }
}

impl Default for TreinoPalavraChave {
    fn default() -> Self {
        Self::new()
    }
}

// Aliases de nomes para a struct.
pub type TreinadorPalavraChave = TreinoPalavraChave;
pub type HandlerTreinoPalavraChave = TreinoPalavraChave;
pub type TreinoPalavraChaveHandler = TreinoPalavraChave;
pub type ProcessadorTreinoPalavraChave = TreinoPalavraChave;
pub type ManipuladorTreinoPalavraChave = TreinoPalavraChave;

fn id_de_mensagem(mensagem: &Mensagem) -> &str {
    match mensagem {
        Mensagem::ComandoTexto { id, .. }
        | Mensagem::Resposta { id, .. }
        | Mensagem::ComandoVozTranscrito { id, .. }
        | Mensagem::FalarResposta { id, .. }
        | Mensagem::ConsultarEstadoEstrutural { id, .. }
        | Mensagem::EstadoEstrutural { id, .. }
        | Mensagem::ConsultaContexto { id, .. }
        | Mensagem::ContextoEvento { id, .. }
        | Mensagem::TreinarPalavraChave { id, .. }
        | Mensagem::PalavraChaveTreinada { id, .. }
        | Mensagem::Erro { id, .. } => id,
        _ => "",
    }
}

// Reexporta o erro do wake word para conveniência.
pub use wakeword::ErroWakeWord as ErroTreinoPalavraChave;

// Variantes com conexão (ignoradas — o treino não usa SQLite), para compatibilidade
// com assinaturas de handlers que recebem uma conexão.
pub fn treinar_palavra_chave_com_conexao(
    _conn: &rusqlite::Connection,
    id: impl AsRef<str>,
    amostras: &[String],
) -> Mensagem {
    treinar_palavra_chave_amostras(id, amostras)
}

pub fn treinar_palavra_chave_com_conexao_arc(
    _conn: &std::sync::Arc<std::sync::Mutex<rusqlite::Connection>>,
    id: impl AsRef<str>,
    amostras: &[String],
) -> Mensagem {
    treinar_palavra_chave_amostras(id, amostras)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Diretório temporário único, para não colidir com testes paralelos nem
    /// alterar variáveis de ambiente globais (como `XDG_DATA_HOME`).
    fn diretorio_temporario(rotulo: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("relógio do sistema")
            .as_nanos();
        let caminho = std::env::temp_dir().join(format!(
            "ciclops-treino-ipc-{rotulo}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&caminho).expect("criar diretório temporário");
        caminho
    }

    /// Três tons sintéticos determinísticos: WAV PCM16 16 kHz mono codificado em Base64.
    fn amostras_base64() -> Vec<String> {
        fn tom(duracao: f64, freq: f32, fase: f32) -> Vec<i16> {
            let total = (duracao * 16000.0) as usize;
            (0..total)
                .map(|i| {
                    let t = i as f32 / 16000.0;
                    let env = ((t / 0.05).min(1.0)) * (((duracao as f32 - t) / 0.05).min(1.0));
                    ((2.0 * std::f32::consts::PI * freq * t + fase).sin() * 9000.0 * env.max(0.0))
                        as i16
                })
                .collect()
        }
        use base64::Engine;
        [
            (1.2, 320.0, 0.0),
            (1.3, 322.0, 0.4),
            (1.1, 318.0, 0.8),
        ]
        .iter()
        .map(|(d, f, ph)| {
            let pcm = tom(*d, *f, *ph);
            let wav = crate::voz::wakeword::wav_pcm16(&pcm);
            base64::engine::general_purpose::STANDARD.encode(wav)
        })
        .collect()
    }

    fn pedido(id: &str, amostras: Vec<String>) -> Mensagem {
        Mensagem::TreinarPalavraChave {
            id: id.to_string(),
            amostras,
        }
    }

    #[test]
    fn treino_via_ipc_persiste_modelo() {
        let raiz = diretorio_temporario("sucesso");
        let modelo = raiz.join("wakeword.model");
        let handler = TreinoPalavraChave::com_caminho_modelo(modelo.clone());

        let respostas = handler.processar(&pedido("req-1", amostras_base64()));
        assert_eq!(respostas.len(), 1);
        match &respostas[0] {
            Mensagem::PalavraChaveTreinada { id } => assert_eq!(id, "req-1"),
            outro => panic!("esperado sucesso, obtido {outro:?}"),
        }
        assert!(modelo.is_file(), "modelo deve ser persistido fora do SQLite");
        let _ = std::fs::remove_dir_all(&raiz);
    }

    #[test]
    fn poucas_amostras_sao_rejeitadas_sem_modelo() {
        let raiz = diretorio_temporario("poucas");
        let modelo = raiz.join("wakeword.model");
        let handler = TreinoPalavraChave::com_caminho_modelo(modelo.clone());

        let respostas = handler.processar(&pedido("req-2", vec!["AAAA".to_string(); 2]));
        match &respostas[0] {
            Mensagem::Erro { id, mensagem } => {
                assert_eq!(id, "req-2");
                assert!(mensagem.contains("3"));
            }
            outro => panic!("esperado erro, obtido {outro:?}"),
        }
        assert!(!modelo.exists(), "nenhum modelo deve ser gravado");
        let _ = std::fs::remove_dir_all(&raiz);
    }

    #[test]
    fn base64_invalido_e_rejeitado_sem_modelo() {
        let raiz = diretorio_temporario("base64");
        let modelo = raiz.join("wakeword.model");
        let handler = TreinoPalavraChave::com_caminho_modelo(modelo.clone());

        let mut amostras = amostras_base64();
        amostras[0] = "isto-nao-e-base64!!!".to_string();
        let respostas = handler.processar(&pedido("req-3", amostras));
        match &respostas[0] {
            Mensagem::Erro { id, mensagem } => {
                assert_eq!(id, "req-3");
                assert!(mensagem.to_lowercase().contains("base64"), "{mensagem}");
            }
            outro => panic!("esperado erro, obtido {outro:?}"),
        }
        assert!(!modelo.exists(), "nenhum modelo deve ser gravado");
        let _ = std::fs::remove_dir_all(&raiz);
    }

    #[test]
    fn amostra_curta_e_rejeitada_sem_modelo() {
        let raiz = diretorio_temporario("curta");
        let modelo = raiz.join("wakeword.model");
        let handler = TreinoPalavraChave::com_caminho_modelo(modelo.clone());

        let curta = {
            use base64::Engine;
            let wav = crate::voz::wakeword::wav_pcm16(&vec![0i16; 8000]); // 0,5 s
            base64::engine::general_purpose::STANDARD.encode(wav)
        };
        let amostras = vec![curta.clone(), curta.clone(), curta];
        let respostas = handler.processar(&pedido("req-4", amostras));
        assert!(matches!(&respostas[0], Mensagem::Erro { .. }));
        assert!(!modelo.exists(), "nenhum modelo deve ser gravado");
        let _ = std::fs::remove_dir_all(&raiz);
    }
}
