pub mod atencao;
pub mod coletores;
pub mod dbus;
pub mod eventos;
pub mod ipc;
pub mod modelo;
pub mod voz;

pub use ipc::consultas::*;
// Reexporta apenas os símbolos com nomes próprios (evita ambiguidade com
// `consultas::processar`/`tratar`, reexportados acima).
pub use ipc::treino_palavra_chave::{
    treinar_palavra_chave, treinar_palavra_chave_amostras, treinar_palavra_chave_mensagem,
    TreinoPalavraChave,
};
pub mod persistencia;
