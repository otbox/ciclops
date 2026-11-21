//! Binário `ciclops-sttd`: processo filho isolado de transcrição de fala.
//!
//! Uso: `ciclops-sttd <caminho-modelo>`
//!
//! Carrega o modelo Whisper "base" multilíngue uma única vez na inicialização,
//! confirma prontidão com um quadro de handshake no stdout e então processa
//! quadros de áudio PCM 16 kHz mono (s16le) recebidos do stdin, devolvendo o
//! texto transcrito (ou erro) em quadros no stdout. Protocolo de enquadramento:
//! `u32` little-endian (tamanho) + payload.

use std::io::{stdin, stdout};
use std::path::PathBuf;
use std::process::ExitCode;

use ciclops_sttd::executar_laco;
use ciclops_sttd::transcricao::TranscritorWhisper;

fn main() -> ExitCode {
    let caminho_modelo = match std::env::args_os().nth(1) {
        Some(arg) => PathBuf::from(arg),
        None => {
            eprintln!("uso: ciclops-sttd <caminho-modelo>");
            return ExitCode::from(2);
        }
    };

    // Carrega o modelo uma única vez, antes de aceitar o primeiro quadro de áudio
    // e antes de emitir o handshake de prontidão.
    let mut transcritor = match TranscritorWhisper::carregar(&caminho_modelo) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("ciclops-sttd: {e}");
            return ExitCode::from(1);
        }
    };

    let stdin = stdin();
    let stdout = stdout();
    let mut entrada = stdin.lock();
    let mut saida = stdout.lock();

    if let Err(e) = executar_laco(&mut entrada, &mut saida, &mut transcritor) {
        eprintln!("ciclops-sttd: erro de E/S no protocolo: {e}");
        return ExitCode::from(1);
    }

    ExitCode::SUCCESS
}
