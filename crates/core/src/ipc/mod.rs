pub mod config_voz;
pub mod consultas;
pub mod falar_resposta;
pub mod historico;
pub mod permissoes;
pub mod servidor;
pub mod treino_palavra_chave;

// Reexporta os handlers de `falar_resposta` (4.10) no namespace do módulo `ipc`,
// preservando a API pública introduzida pelo commit 4.10. O servidor do socket
// (4.2) continua acessível em `ipc::servidor`.
pub use falar_resposta::*;
// Reexporta os handlers de treino da Palavra_Chave (6.3). Só os nomes próprios
// são reexportados: `processar`/`tratar`/`handle` também existem em `config_voz`
// (5.13) e permanecem acessíveis pelo caminho do módulo
// (`ipc::treino_palavra_chave::*`), evitando reexportações ambíguas.
pub use treino_palavra_chave::{
    decodificar_amostras, treinar_palavra_chave, treinar_palavra_chave_amostras,
    treinar_palavra_chave_mensagem, TreinoPalavraChave,
};

// O módulo `consultas` (4.3) é reexportado em `lib.rs` (`pub use ipc::consultas::*`)
// e continua acessível aqui como `ipc::consultas`.

// Reexporta os handlers de `config_voz` (5.13).
pub use config_voz::*;
