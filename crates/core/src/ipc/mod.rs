pub mod falar_resposta;
pub mod servidor;

// Reexporta os handlers de `falar_resposta` (4.10) no namespace do módulo `ipc`,
// preservando a API pública introduzida pelo commit 4.10. O servidor do socket
// (4.2) continua acessível em `ipc::servidor`.
pub use falar_resposta::*;
