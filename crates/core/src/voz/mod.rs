//! Subsistema de voz (design seção 6): captura contínua, wake word e STT sob demanda.
//!
//! A captura contínua vive em [`captura`]: ela é iniciada quando a voz é habilitada
//! (Requisito 13.4) e libera o dispositivo quando desabilitada. [`janela_escuta`]
//! abre a Janela_Escuta ao detectar a Palavra_Chave por redirecionamento do mesmo
//! fluxo de quadros (seções 6.4 e 10, Req 14.5). O wake word vive em [`wakeword`],
//! dentro do próprio Núcleo (design seção 4), e consome os quadros PCM16 16 kHz mono
//! que a captura expõe: o laço [`wakeword::LoopDeteccao`] roda continuamente
//! enquanto a voz está habilitada, sem carregar nem executar o `ciclops-sttd`
//! (Requisito 5.1). O módulo [`tts`] serializa a Resposta_Falada via espeak-ng
//! (Req 6.3). [`supervisor_sttd`] supervisiona o processo filho `ciclops-sttd`: faz
//! `spawn`, aguarda o handshake do modelo carregado e troca áudio e texto pelo mesmo
//! fluxo de quadros PCM16 16 kHz mono que este módulo expõe.

pub mod captura;
pub mod janela_escuta;
pub mod supervisor_sttd;
pub mod tts;
pub mod wakeword;

pub use captura::*;
pub use janela_escuta::*;
pub use supervisor_sttd::*;
pub use tts::*;
pub use wakeword::*;
