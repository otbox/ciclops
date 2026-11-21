pub mod consultas;
pub mod falar_resposta;
pub mod servidor;
pub mod treino_palavra_chave;

// Reexporta os handlers de `falar_resposta` (4.10) no namespace do módulo `ipc`,
// preservando a API pública introduzida pelo commit 4.10. O servidor do socket
// (4.2) continua acessível em `ipc::servidor`.
pub use falar_resposta::*;
// Reexporta os handlers de treino da Palavra_Chave (6.3).
pub use treino_palavra_chave::*;

// O módulo `consultas` (4.3) é reexportado em `lib.rs` (`pub use ipc::consultas::*`)
// e continua acessível aqui como `ipc::consultas`.
