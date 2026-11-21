//! Subsistema de voz (design seção 6): captura contínua, wake word e STT sob demanda.
//!
//! A captura contínua vive em [`captura`]: ela é iniciada quando a voz é habilitada
//! (Requisito 13.4) e libera o dispositivo quando desabilitada. O wake word vive em
//! [`wakeword`], dentro do próprio Núcleo (design seção 4), e consome os quadros
//! PCM16 16 kHz mono que a captura expõe. O supervisor do `ciclops-sttd` será
//! acrescentado numa tarefa seguinte, sobre o mesmo canal de quadros.

pub mod captura;
pub mod wakeword;

pub use captura::*;
pub use wakeword::*;
