use ciclops_core::voz::supervisor_sttd::{ErroSupervisorSttd, SupervisorSttd};
use std::time::{Duration, Instant};

fn script_handshake_atrasado(texto: &str, atraso_ms: u64) -> String {
    let dir = std::path::PathBuf::from("/tmp/opencode/sttd-test");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("filho_ok.py");
    let conteudo = format!(
        r#"import struct, sys, time
time.sleep({atraso}/1000.0)
sys.stdout.buffer.write(struct.pack('<I', 1) + b'\x01')
sys.stdout.buffer.flush()
hdr = sys.stdin.buffer.read(4)
if not hdr:
    sys.exit(0)
(tam,) = struct.unpack('<I', hdr)
payload = sys.stdin.buffer.read(tam)
msg = b'\x02' + {texto}.encode()
sys.stdout.buffer.write(struct.pack('<I', len(msg)) + msg)
sys.stdout.buffer.flush()
"#,
        atraso = atraso_ms,
        texto = format!("{:?}", texto)
    );
    std::fs::write(&path, conteudo).unwrap();
    path.to_string_lossy().to_string()
}

fn script_morre() -> String {
    let dir = std::path::PathBuf::from("/tmp/opencode/sttd-test");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("filho_morre.py");
    std::fs::write(&path, "import sys\nsys.exit(1)\n").unwrap();
    path.to_string_lossy().to_string()
}

#[tokio::test]
async fn handshake_aguardado_audio_enviado_texto_recebido() {
    let script = script_handshake_atrasado("transcrição fixa em português", 200);
    let mut supervisor = SupervisorSttd::com_comando("python3", vec![script])
        .com_timeout_pronto(Duration::from_secs(5))
        .com_timeout_transcricao(Duration::from_secs(5));

    let inicio = Instant::now();
    let audio = vec![0u8, 0, 0, 0]; // 2 amostras silêncio
    let texto = supervisor.transcrever(&audio).await.expect("transcrição deve vir");
    let decorrido = inicio.elapsed();

    assert_eq!(texto, "transcrição fixa em português");
    // handshake atrasado em 200ms: prova que aguardou o handshake
    assert!(decorrido >= Duration::from_millis(180), "decorrido={:?}", decorrido);

    supervisor.encerrar().await;
}

#[tokio::test]
async fn filho_que_morre_nao_trava_chamador() {
    let script = script_morre();
    let mut supervisor = SupervisorSttd::com_comando("python3", vec![script])
        .com_timeout_pronto(Duration::from_secs(1))
        .com_timeout_transcricao(Duration::from_secs(1));

    let inicio = Instant::now();
    let resultado = tokio::time::timeout(Duration::from_secs(3), supervisor.transcrever(&[0u8; 4])).await;
    let decorrido = inicio.elapsed();

    // Deve concluir (timeout externo não disparar) e ser erro.
    assert!(resultado.is_ok(), "chamador travou além de 3s");
    assert!(resultado.unwrap().is_err(), "morte do filho deve ser erro");
    assert!(decorrido < Duration::from_secs(3), "decorrido={:?}", decorrido);

    // Tipo de erro pode ser FilhoMorreu ou TimeoutPronto — ambos aceitáveis.
    let _ = ErroSupervisorSttd::FilhoMorreu;
}