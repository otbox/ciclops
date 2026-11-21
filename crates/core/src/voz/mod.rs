//! Subsistema de voz (design seção 6): captura contínua, wake word e STT sob demanda.
//!
//! A captura contínua vive em [`captura`]: ela é iniciada quando a voz é habilitada
//! (Requisito 13.4) e libera o dispositivo quando desabilitada. [`janela_escuta`]
//! abre a Janela_Escuta ao detectar a Palavra_Chave por redirecionamento do mesmo
//! fluxo de quadros (seções 6.4 e 10, Req 14.5). O módulo [`tts`] serializa a
//! Resposta_Falada via espeak-ng (Req 6.3). O detector concreto e o supervisor
//! do `ciclops-sttd` serão acrescentados às próximas tarefas, sobre o mesmo canal de
//! quadros PCM16 16 kHz mono que este módulo expõe.

pub mod captura;
pub mod janela_escuta;
pub mod tts;

pub use captura::*;
pub use janela_escuta::*;
pub use tts::*;
