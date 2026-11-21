//! Protocolo de enquadramento por tamanho entre Núcleo e `ciclops-sttd`.
//!
//! Cada mensagem é um quadro: `u32` little-endian com o tamanho do payload,
//! seguido de exatamente `tamanho` bytes de payload. A mesma convenção vale
//! nos dois sentidos (stdin: Núcleo -> sttd; stdout: sttd -> Núcleo).

use std::io::{self, Read, Write};

/// Limite máximo de um quadro (64 MiB) para rejeitar entradas malformadas
/// sem risco de exaustão de memória.
pub const TAMANHO_MAXIMO_QUADRO: u32 = 64 * 1024 * 1024;

/// Tipos de payload emitidos por `ciclops-sttd` no stdout.
pub const TIPO_PRONTO: u8 = 1;
pub const TIPO_TEXTO: u8 = 2;
pub const TIPO_ERRO: u8 = 3;

/// Lê um quadro do fluxo.
///
/// Retorna `Ok(None)` em EOF limpo no início de um quadro (nenhum byte lido).
/// Retorna erro se o EOF ocorrer no meio do cabeçalho/payload ou se o tamanho
/// exceder [`TAMANHO_MAXIMO_QUADRO`].
pub fn ler_quadro(leitor: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut cabecalho = [0u8; 4];
    match ler_exato_ou_eof(leitor, &mut cabecalho)? {
        Leitura::Eof => return Ok(None),
        Leitura::Completo => {}
    }

    let tamanho = u32::from_le_bytes(cabecalho);
    if tamanho > TAMANHO_MAXIMO_QUADRO {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "quadro excede o limite ({} > {} bytes)",
                tamanho, TAMANHO_MAXIMO_QUADRO
            ),
        ));
    }

    let mut payload = vec![0u8; tamanho as usize];
    leitor.read_exact(&mut payload)?;
    Ok(Some(payload))
}

/// Escreve um quadro no fluxo: tamanho (`u32` little-endian) + payload.
pub fn escrever_quadro(escritor: &mut impl Write, payload: &[u8]) -> io::Result<()> {
    let tamanho = u32::try_from(payload.len()).map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidInput, "payload excede u32::MAX")
    })?;
    escritor.write_all(&tamanho.to_le_bytes())?;
    escritor.write_all(payload)?;
    escritor.flush()
}

/// Escreve a mensagem de handshake "pronto" (modelo carregado).
pub fn escrever_pronto(escritor: &mut impl Write) -> io::Result<()> {
    escrever_quadro(escritor, &[TIPO_PRONTO])
}

/// Escreve uma resposta de transcrição bem-sucedida.
pub fn escrever_texto(escritor: &mut impl Write, texto: &str) -> io::Result<()> {
    let mut payload = Vec::with_capacity(1 + texto.len());
    payload.push(TIPO_TEXTO);
    payload.extend_from_slice(texto.as_bytes());
    escrever_quadro(escritor, &payload)
}

/// Escreve uma resposta de erro de transcrição/processamento.
pub fn escrever_erro(escritor: &mut impl Write, mensagem: &str) -> io::Result<()> {
    let mut payload = Vec::with_capacity(1 + mensagem.len());
    payload.push(TIPO_ERRO);
    payload.extend_from_slice(mensagem.as_bytes());
    escrever_quadro(escritor, &payload)
}

/// Decodifica um payload de resposta do stdout em uma variante tipada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RespostaSttd {
    Pronto,
    Texto(String),
    Erro(String),
}

/// Interpreta o payload de uma mensagem emitida pelo sttd.
pub fn decodificar_resposta(payload: &[u8]) -> io::Result<RespostaSttd> {
    let Some((&tipo, dados)) = payload.split_first() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "payload de resposta vazio",
        ));
    };
    match tipo {
        TIPO_PRONTO => Ok(RespostaSttd::Pronto),
        TIPO_TEXTO => {
            let texto = String::from_utf8(dados.to_vec()).map_err(|e| {
                io::Error::new(io::ErrorKind::InvalidData, format!("texto UTF-8 inválido: {e}"))
            })?;
            Ok(RespostaSttd::Texto(texto))
        }
        TIPO_ERRO => {
            let mensagem = String::from_utf8(dados.to_vec()).map_err(|e| {
                io::Error::new(io::ErrorKind::InvalidData, format!("erro UTF-8 inválido: {e}"))
            })?;
            Ok(RespostaSttd::Erro(mensagem))
        }
        outro => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("tipo de resposta desconhecido: {outro}"),
        )),
    }
}

enum Leitura {
    Eof,
    Completo,
}

/// Lê exatamente `buf.len()` bytes, mas trata EOF no primeiro byte como EOF limpo.
fn ler_exato_ou_eof(leitor: &mut impl Read, buf: &mut [u8]) -> io::Result<Leitura> {
    let mut lidos = 0;
    while lidos < buf.len() {
        match leitor.read(&mut buf[lidos..]) {
            Ok(0) if lidos == 0 => return Ok(Leitura::Eof),
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "EOF inesperado no meio de um quadro",
                ))
            }
            Ok(n) => lidos += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(Leitura::Completo)
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn quadro_ida_e_volta() {
        let payload = b"ola mundo";
        let mut buffer = Vec::new();
        escrever_quadro(&mut buffer, payload).unwrap();
        assert_eq!(&buffer[..4], &(payload.len() as u32).to_le_bytes());
        let mut cursor = Cursor::new(buffer);
        let lido = ler_quadro(&mut cursor).unwrap().unwrap();
        assert_eq!(lido, payload);
    }

    #[test]
    fn eof_limpo_retorna_none() {
        let mut cursor = Cursor::new(Vec::<u8>::new());
        assert!(ler_quadro(&mut cursor).unwrap().is_none());
    }

    #[test]
    fn eof_no_meio_do_cabecalho_e_erro() {
        let mut cursor = Cursor::new(vec![0x05, 0x00]); // cabeçalho incompleto
        let err = ler_quadro(&mut cursor).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn quadro_acima_do_limite_e_rejeitado() {
        let tamanho = (TAMANHO_MAXIMO_QUADRO + 1).to_le_bytes();
        let mut cursor = Cursor::new(tamanho.to_vec());
        let err = ler_quadro(&mut cursor).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn respostas_tipadas() {
        let mut buf = Vec::new();
        escrever_pronto(&mut buf).unwrap();
        escrever_texto(&mut buf, "oi").unwrap();
        escrever_erro(&mut buf, "falha").unwrap();
        let mut cursor = Cursor::new(buf);
        assert_eq!(
            decodificar_resposta(&ler_quadro(&mut cursor).unwrap().unwrap()).unwrap(),
            RespostaSttd::Pronto
        );
        assert_eq!(
            decodificar_resposta(&ler_quadro(&mut cursor).unwrap().unwrap()).unwrap(),
            RespostaSttd::Texto("oi".into())
        );
        assert_eq!(
            decodificar_resposta(&ler_quadro(&mut cursor).unwrap().unwrap()).unwrap(),
            RespostaSttd::Erro("falha".into())
        );
    }
}
