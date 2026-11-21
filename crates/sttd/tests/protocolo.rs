//! Testes de integração do protocolo de enquadramento e handshake do `ciclops-sttd`.
//!
//! Valida o framing (`u32` LE + payload), o handshake de prontidão e o laço
//! de requisição/resposta usando um transcritor simulado (stub), sem depender
//! de modelo Whisper nem de áudio real.

use std::io::Cursor;

use ciclops_sttd::executar_laco;
use ciclops_sttd::protocolo::{
    decodificar_resposta, escrever_quadro, ler_quadro, RespostaSttd,
};
use ciclops_sttd::transcricao::{ErroTranscricao, Transcritor};

/// Transcritor simulado: devolve um texto fixo para qualquer áudio não vazio.
struct TranscritorStub;

impl Transcritor for TranscritorStub {
    fn transcrever(&mut self, _audio: &[f32]) -> Result<String, ErroTranscricao> {
        Ok("transcrição simulada em português".to_string())
    }
}

/// Transcritor simulado que sempre falha, para exercitar o caminho de erro.
struct TranscritorFalho;

impl Transcritor for TranscritorFalho {
    fn transcrever(&mut self, _audio: &[f32]) -> Result<String, ErroTranscricao> {
        Err(ErroTranscricao("falha simulada".to_string()))
    }
}

/// Constrói um quadro PCM s16le mono com `n` amostras de silêncio.
fn quadro_audio_silencio(amostras: usize) -> Vec<u8> {
    vec![0u8; amostras * 2]
}

#[test]
fn handshake_e_emitido_antes_de_qualquer_resposta() {
    // Um quadro de áudio válido (silêncio, 16 kHz * 0,1 s = 1600 amostras) seguido de EOF.
    let mut entrada_bytes = Vec::new();
    let audio = quadro_audio_silencio(1600);
    escrever_quadro(&mut entrada_bytes, &audio).unwrap();

    let mut entrada = Cursor::new(entrada_bytes);
    let mut saida = Vec::new();
    let mut transcritor = TranscritorStub;

    executar_laco(&mut entrada, &mut saida, &mut transcritor).unwrap();

    let mut cursor = Cursor::new(saida);
    let primeiro = ler_quadro(&mut cursor).unwrap().expect("handshake ausente");
    assert_eq!(
        decodificar_resposta(&primeiro).unwrap(),
        RespostaSttd::Pronto,
        "o primeiro quadro emitido deve ser o handshake PRONTO"
    );

    let segundo = ler_quadro(&mut cursor)
        .unwrap()
        .expect("resposta de transcrição ausente");
    match decodificar_resposta(&segundo).unwrap() {
        RespostaSttd::Texto(t) => assert!(!t.is_empty(), "texto da transcrição não deve ser vazio"),
        outro => panic!("esperava Texto, obteve {outro:?}"),
    }

    assert!(
        ler_quadro(&mut cursor).unwrap().is_none(),
        "não deve haver quadros extras"
    );
}

#[test]
fn quadro_vazio_solicita_encerramento_gracioso() {
    let mut entrada_bytes = Vec::new();
    // Quadro vazio = pedido de encerramento.
    escrever_quadro(&mut entrada_bytes, &[]).unwrap();

    let mut entrada = Cursor::new(entrada_bytes);
    let mut saida = Vec::new();
    let mut transcritor = TranscritorStub;

    executar_laco(&mut entrada, &mut saida, &mut transcritor).unwrap();

    let mut cursor = Cursor::new(saida);
    let primeiro = ler_quadro(&mut cursor).unwrap().expect("handshake ausente");
    assert_eq!(
        decodificar_resposta(&primeiro).unwrap(),
        RespostaSttd::Pronto
    );
    assert!(
        ler_quadro(&mut cursor).unwrap().is_none(),
        "nenhuma resposta deve ser emitida após encerramento gracioso"
    );
}

#[test]
fn multiplos_quadros_de_audio_geram_multiplas_respostas() {
    let mut entrada_bytes = Vec::new();
    for _ in 0..3 {
        escrever_quadro(&mut entrada_bytes, &quadro_audio_silencio(800)).unwrap();
    }

    let mut entrada = Cursor::new(entrada_bytes);
    let mut saida = Vec::new();
    let mut transcritor = TranscritorStub;

    executar_laco(&mut entrada, &mut saida, &mut transcritor).unwrap();

    let mut cursor = Cursor::new(saida);
    assert_eq!(
        decodificar_resposta(&ler_quadro(&mut cursor).unwrap().unwrap()).unwrap(),
        RespostaSttd::Pronto
    );
    for i in 0..3 {
        let quadro = ler_quadro(&mut cursor)
            .unwrap()
            .unwrap_or_else(|| panic!("resposta {i} ausente"));
        assert!(matches!(
            decodificar_resposta(&quadro).unwrap(),
            RespostaSttd::Texto(_)
        ));
    }
    assert!(ler_quadro(&mut cursor).unwrap().is_none());
}

#[test]
fn erro_do_transcritor_e_devolvido_como_quadro_de_erro() {
    let mut entrada_bytes = Vec::new();
    escrever_quadro(&mut entrada_bytes, &quadro_audio_silencio(800)).unwrap();

    let mut entrada = Cursor::new(entrada_bytes);
    let mut saida = Vec::new();
    let mut transcritor = TranscritorFalho;

    executar_laco(&mut entrada, &mut saida, &mut transcritor).unwrap();

    let mut cursor = Cursor::new(saida);
    assert_eq!(
        decodificar_resposta(&ler_quadro(&mut cursor).unwrap().unwrap()).unwrap(),
        RespostaSttd::Pronto
    );
    let resposta = decodificar_resposta(&ler_quadro(&mut cursor).unwrap().unwrap()).unwrap();
    match resposta {
        RespostaSttd::Erro(msg) => assert!(msg.contains("falha simulada"), "msg: {msg}"),
        outro => panic!("esperava Erro, obteve {outro:?}"),
    }
}

#[test]
fn audio_pcm_com_tamanho_impar_retorna_erro_e_continua() {
    let mut entrada_bytes = Vec::new();
    // Payload com número ímpar de bytes (PCM s16le inválido).
    escrever_quadro(&mut entrada_bytes, &[0x01, 0x02, 0x03]).unwrap();
    // Quadro válido depois para garantir que o laço continua.
    escrever_quadro(&mut entrada_bytes, &quadro_audio_silencio(800)).unwrap();

    let mut entrada = Cursor::new(entrada_bytes);
    let mut saida = Vec::new();
    let mut transcritor = TranscritorStub;

    executar_laco(&mut entrada, &mut saida, &mut transcritor).unwrap();

    let mut cursor = Cursor::new(saida);
    assert_eq!(
        decodificar_resposta(&ler_quadro(&mut cursor).unwrap().unwrap()).unwrap(),
        RespostaSttd::Pronto
    );
    let primeiro = decodificar_resposta(&ler_quadro(&mut cursor).unwrap().unwrap()).unwrap();
    assert!(matches!(primeiro, RespostaSttd::Erro(_)), "esperava erro para PCM ímpar, obteve {primeiro:?}");
    let segundo = decodificar_resposta(&ler_quadro(&mut cursor).unwrap().unwrap()).unwrap();
    assert!(matches!(segundo, RespostaSttd::Texto(_)), "laço deve continuar após erro, obteve {segundo:?}");
}
