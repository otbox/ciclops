//! Biblioteca do processo filho `ciclops-sttd`.
//!
//! Expõe o protocolo de enquadramento e utilitários de transcrição para que
//! testes de integração possam validar o comportamento sem duplicar lógica.

pub mod protocolo;
pub mod transcricao;

use std::io::{Read, Write};

use protocolo::{escrever_erro, escrever_pronto, escrever_texto, ler_quadro};
use transcricao::{pcm_s16le_para_f32, Transcritor};

/// Executa o laço de serviço do STT sobre fluxos genéricos.
///
/// 1. Envia o handshake `PRONTO` imediatamente (o chamador deve garantir que o
///    modelo/transcritor já esteja carregado e pronto antes de invocar).
/// 2. Lê quadros de áudio PCM 16 kHz mono (s16le) do `entrada`.
/// 3. Para cada quadro não vazio, transcreve e escreve `TEXTO` ou `ERRO`.
/// 4. Encerra graciosamente ao receber um quadro vazio (pedido de término) ou EOF.
///
/// Retorna erro apenas em falhas de E/S irrecuperáveis no canal.
pub fn executar_laco<R: Read, W: Write, T: Transcritor>(
    entrada: &mut R,
    saida: &mut W,
    transcritor: &mut T,
) -> std::io::Result<()> {
    escrever_pronto(saida)?;

    while let Some(quadro) = ler_quadro(entrada)? {
        if quadro.is_empty() {
            // Pedido de encerramento gracioso.
            break;
        }

        let audio = match pcm_s16le_para_f32(&quadro) {
            Ok(amostras) => amostras,
            Err(e) => {
                escrever_erro(saida, &e.to_string())?;
                continue;
            }
        };

        match transcritor.transcrever(&audio) {
            Ok(texto) => escrever_texto(saida, &texto)?,
            Err(e) => escrever_erro(saida, &e.to_string())?,
        }
    }

    Ok(())
}
