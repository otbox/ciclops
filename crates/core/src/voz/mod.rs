//! Subsistema de voz (design seção 6): captura contínua, wake word e STT sob demanda.
//!
//! A captura contínua vive em [`captura`]: ela é iniciada quando a voz é habilitada
//! (Requisito 13.4) e libera o dispositivo quando desabilitada. O wake word e o
//! supervisor do `ciclops-sttd` serão acrescentados às próximas tarefas, sobre o
//! mesmo canal de quadros PCM16 16 kHz mono que este módulo expõe.

pub mod captura;
pub mod supervisor_sttd;

pub use captura::*;
pub use supervisor_sttd::*;
