pub mod config_voz;
pub mod consultas;
pub mod falar_resposta;
pub mod historico;
pub mod permissoes;
pub mod servidor;

// Reexporta os handlers de `falar_resposta` (4.10) no namespace do módulo `ipc`,
// preservando a API pública introduzida pelo commit 4.10. O servidor do socket
// (4.2) continua acessível em `ipc::servidor`.
pub use falar_resposta::*;

// O módulo `consultas` (4.3) é reexportado em `lib.rs` (`pub use ipc::consultas::*`)
// e continua acessível aqui como `ipc::consultas`.

// Reexporta os handlers de `config_voz` (5.13).
pub use config_voz::*;
