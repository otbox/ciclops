use ciclops_core::voz::supervisor_sttd::{
    DesfechoEncerramento, ErroSupervisorSttd, EstadoSupervisorSttd, SupervisorSttd,
    DURACAO_ENCERRAMENTO_GRACIOSO_PADRAO,
};
use ciclops_medicao_proc::ler_rss_kib;
use std::time::{Duration, Instant, SystemTime};

#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;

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

// ---------------------------------------------------------------------------
// Encerramento gracioso com SIGKILL de reforço por ociosidade (tarefa 6.9;
// design §6.3; Requisitos 5.6 e 14.6; P7).
// ---------------------------------------------------------------------------

/// Filho que **ignora o pedido gracioso**: recebe o quadro vazio, registra o
/// instante em que ele chegou (para o teste medir o prazo do reforço) e
/// continua vivo. Também ignora `SIGTERM`, de modo que só o `SIGKILL` de
/// reforço consegue derrubá-lo.
fn script_ignora_pedido_gracioso(registro: &std::path::Path) -> String {
    let dir = std::path::PathBuf::from("/tmp/opencode/sttd-test");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("filho_ignora_gracioso.py");
    let conteudo = format!(
        r#"import signal, struct, sys, time
signal.signal(signal.SIGTERM, signal.SIG_IGN)
signal.signal(signal.SIGINT, signal.SIG_IGN)
sys.stdout.buffer.write(struct.pack('<I', 1) + b'\x01')
sys.stdout.buffer.flush()
while True:
    hdr = sys.stdin.buffer.read(4)
    if not hdr:
        time.sleep(0.02)
        continue
    (tam,) = struct.unpack('<I', hdr)
    if tam:
        sys.stdin.buffer.read(tam)
        continue
    # Pedido gracioso recebido: registra o instante e faz de conta que não viu.
    with open({registro}, 'w') as f:
        f.write(repr(time.time()))
        f.flush()
    while True:
        time.sleep(0.02)
"#,
        registro = format!("{:?}", registro.to_string_lossy().to_string()),
    );
    std::fs::write(&path, conteudo).unwrap();
    path.to_string_lossy().to_string()
}

/// Filho que **respeita o pedido gracioso**: sai sozinho ao receber o quadro
/// vazio (o mesmo pedido de término que `ciclops_sttd::executar_laco` entende).
fn script_respeita_pedido_gracioso() -> String {
    let dir = std::path::PathBuf::from("/tmp/opencode/sttd-test");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("filho_respeita_gracioso.py");
    let conteudo = r#"import struct, sys
sys.stdout.buffer.write(struct.pack('<I', 1) + b'\x01')
sys.stdout.buffer.flush()
while True:
    hdr = sys.stdin.buffer.read(4)
    if not hdr:
        sys.exit(0)
    (tam,) = struct.unpack('<I', hdr)
    if tam == 0:
        sys.exit(0)
    sys.stdin.buffer.read(tam)
    msg = b'\x02' + 'texto fixo'.encode()
    sys.stdout.buffer.write(struct.pack('<I', len(msg)) + msg)
    sys.stdout.buffer.flush()
"#;
    std::fs::write(&path, conteudo).unwrap();
    path.to_string_lossy().to_string()
}

/// Instante (epoch em segundos) registrado pelo filho que ignorou o pedido.
fn instante_registrado(registro: &std::path::Path) -> Option<Duration> {
    let conteudo = std::fs::read_to_string(registro).ok()?;
    let segundos: f64 = conteudo.trim().parse().ok()?;
    let instante = SystemTime::UNIX_EPOCH + Duration::from_secs_f64(segundos);
    // Tempo decorrido desde o instante registrado pelo filho.
    SystemTime::now().duration_since(instante).ok()
}

/// Filho que **aloca memória de verdade** (RSS mensurável por `/proc`) e
/// ignora o pedido gracioso: o caminho mais exigente, em que só o `SIGKILL`
/// de reforço consegue devolver a memória ao kernel.
fn script_aloca_memoria_e_ignora(mib: usize) -> String {
    let dir = std::path::PathBuf::from("/tmp/opencode/sttd-test");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("filho_aloca_memoria.py");
    let conteudo = format!(
        r#"import signal, struct, sys, time
signal.signal(signal.SIGTERM, signal.SIG_IGN)
signal.signal(signal.SIGINT, signal.SIG_IGN)
bloco = bytearray({mib} * 1024 * 1024)
for i in range(0, len(bloco), 4096):
    bloco[i] = 1
sys.stdout.buffer.write(struct.pack('<I', 1) + b'\x01')
sys.stdout.buffer.flush()
while True:
    time.sleep(0.05)
"#,
        mib = mib,
    );
    std::fs::write(&path, conteudo).unwrap();
    path.to_string_lossy().to_string()
}

#[tokio::test]
async fn filho_que_ignora_o_pedido_gracioso_e_morto_com_sigkill_de_reforco() {
    let dir = std::path::PathBuf::from("/tmp/opencode/sttd-test");
    let _ = std::fs::create_dir_all(&dir);
    let registro = dir.join("instante_pedido_gracioso.txt");
    let _ = std::fs::remove_file(&registro);

    let script = script_ignora_pedido_gracioso(&registro);
    // Ociosidade curta (configurável, P7) para o teste não esperar 120 s; o
    // prazo do reforço continua o do design (2 s).
    let ociosidade = Duration::from_millis(300);
    let mut supervisor = SupervisorSttd::com_comando("python3", vec![script])
        .com_timeout_pronto(Duration::from_secs(5))
        .com_timeout_transcricao(Duration::from_secs(5))
        .com_timeout_ociosidade(ociosidade);

    supervisor.aguardar_pronto().await.expect("handshake do filho");
    assert!(supervisor.pid_filho().is_some(), "filho ativo");

    let inicio = Instant::now();
    let desfecho = supervisor.encerrar_por_ociosidade().await;
    let decorrido = inicio.elapsed();

    // O filho ignorou o pedido gracioso: só o SIGKILL de reforço o derruba.
    assert_eq!(
        desfecho,
        DesfechoEncerramento::ReforcadoComSigkill,
        "decorrido={decorrido:?}"
    );

    // O reforço só aconteceu depois do prazo de 2 s do design §6.3: o instante
    // em que o filho recebeu o pedido gracioso é o ponto de partida da espera.
    let desde_pedido = instante_registrado(&registro).expect("filho registrou o pedido");
    assert!(
        desde_pedido + Duration::from_millis(100) >= DURACAO_ENCERRAMENTO_GRACIOSO_PADRAO,
        "SIGKILL saiu antes do prazo de 2 s: esperou={desde_pedido:?}"
    );
    assert!(
        desde_pedido < DURACAO_ENCERRAMENTO_GRACIOSO_PADRAO + Duration::from_secs(2),
        "SIGKILL tardou demais: esperou={desde_pedido:?}"
    );

    // O ciclo inteiro (ociosidade + reforço) cabe no teto de 10 s do Req 14.6.
    assert!(
        decorrido <= ociosidade + Duration::from_secs(10),
        "ciclo de descarregamento acima do teto de 10 s: decorrido={decorrido:?}"
    );

    // O processo morreu por SIGKILL (9), não por saída voluntária.
    let status = supervisor.ultimo_status().expect("status do filho encerrado");
    #[cfg(unix)]
    assert_eq!(
        status.signal(),
        Some(9),
        "esperado SIGKILL de reforço, status={status:?}"
    );
    assert!(!status.success(), "status={status:?}");

    // O supervisor volta ao estado "sem filho".
    assert_eq!(supervisor.estado(), EstadoSupervisorSttd::Parado);
    assert!(supervisor.pid_filho().is_none());
}

#[tokio::test]
async fn filho_que_respeita_o_pedido_gracioso_sai_sem_sigkill() {
    let script = script_respeita_pedido_gracioso();
    let ociosidade = Duration::from_millis(300);
    let mut supervisor = SupervisorSttd::com_comando("python3", vec![script])
        .com_timeout_pronto(Duration::from_secs(5))
        .com_timeout_transcricao(Duration::from_secs(5))
        .com_timeout_ociosidade(ociosidade);

    supervisor.aguardar_pronto().await.expect("handshake do filho");

    let inicio = Instant::now();
    let desfecho = supervisor.encerrar_por_ociosidade().await;
    let decorrido = inicio.elapsed();

    // O caminho normal: o pedido gracioso pelo pipe bastou.
    assert_eq!(
        desfecho,
        DesfechoEncerramento::Gracioso,
        "decorrido={decorrido:?}"
    );
    // Saiu antes do prazo do reforço de 2 s (o `SIGKILL` não foi necessário).
    assert!(
        decorrido < ociosidade + DURACAO_ENCERRAMENTO_GRACIOSO_PADRAO,
        "o filho demorou demais para sair: decorrido={decorrido:?}"
    );

    let status = supervisor.ultimo_status().expect("status do filho encerrado");
    assert!(status.success(), "o filho devolveu código de saída não zero: {status:?}");
    #[cfg(unix)]
    assert_eq!(status.signal(), None, "o filho não devia ter morrido por sinal");

    assert_eq!(supervisor.estado(), EstadoSupervisorSttd::Parado);
    assert!(supervisor.pid_filho().is_none());
}

#[tokio::test]
async fn novo_comando_voz_reinicia_o_temporizador_de_ociosidade() {
    let script = script_respeita_pedido_gracioso();
    let ociosidade = Duration::from_secs(1);
    let mut supervisor = SupervisorSttd::com_comando("python3", vec![script])
        .com_timeout_pronto(Duration::from_secs(5))
        .com_timeout_transcricao(Duration::from_secs(5))
        .com_timeout_ociosidade(ociosidade);

    supervisor.aguardar_pronto().await.expect("handshake do filho");

    // Primeiro Comando_Voz.
    supervisor.enviar_audio(&[0u8; 4]).await.expect("áudio enviado");
    let prazo_apos_primeiro = supervisor.prazo_ociosidade().expect("prazo");

    // Segundo Comando_Voz antes do vencimento: o temporizador reinicia.
    tokio::time::sleep(Duration::from_millis(700)).await;
    supervisor.enviar_audio(&[0u8; 4]).await.expect("áudio enviado");
    let prazo_apos_segundo = supervisor.prazo_ociosidade().expect("prazo");
    assert!(
        prazo_apos_segundo > prazo_apos_primeiro,
        "o novo Comando_Voz não reiniciou o temporizador de ociosidade"
    );

    // O encerramento por ociosidade espera o prazo **do segundo** comando.
    let inicio = Instant::now();
    let desfecho = supervisor.encerrar_por_ociosidade().await;
    let decorrido = inicio.elapsed();

    assert_eq!(desfecho, DesfechoEncerramento::Gracioso);
    assert!(
        decorrido + Duration::from_millis(200) >= ociosidade,
        "o encerramento veio cedo demais (temporizador não reiniciou): decorrido={decorrido:?}"
    );
}

#[tokio::test]
async fn encerrar_sem_filho_ativo_nao_faz_nada() {
    let mut supervisor = SupervisorSttd::novo("ciclops-sttd");
    assert_eq!(
        supervisor.encerrar_graciosamente().await,
        DesfechoEncerramento::NadaAFazer
    );
    assert!(supervisor.prazo_ociosidade().is_none());
    assert!(!supervisor.ociosidade_atingida());
}

// ---------------------------------------------------------------------------
// Requisito 14.6: a memória do STT volta para o kernel em até 10 s após o
// limite de ociosidade. A memória do modelo vive no **processo filho**
// (design §6.1), então "voltar à faixa de repouso" é o RSS do filho
// desaparecer — o Núcleo nunca carrega o modelo em si.
// ---------------------------------------------------------------------------

#[tokio::test]
async fn rss_do_stt_volta_ao_kernel_em_ate_10s_apos_o_limite_de_ociosidade() {
    const MEMORIA_FILHO_MIB: usize = 64;

    let script = script_aloca_memoria_e_ignora(MEMORIA_FILHO_MIB);
    // Ociosidade curta (configurável, P7): o teste não espera 120 s. O prazo
    // do reforço continua sendo o do design (2 s).
    let ociosidade = Duration::from_millis(300);
    let mut supervisor = SupervisorSttd::com_comando("python3", vec![script])
        .com_timeout_pronto(Duration::from_secs(10))
        .com_timeout_transcricao(Duration::from_secs(5))
        .com_timeout_ociosidade(ociosidade);

    let rss_nucleo_antes = ler_rss_kib(std::process::id()).expect("RSS do processo de teste");

    supervisor.aguardar_pronto().await.expect("handshake do filho");
    let pid = supervisor.pid_filho().expect("pid do filho ativo");

    // RSS do filho com o "modelo carregado": a memória do STT vive nele.
    let rss_filho = ler_rss_kib(pid).expect("RSS do filho antes da descarga");
    assert!(
        rss_filho >= (MEMORIA_FILHO_MIB as u64 / 2) * 1024,
        "o filho deveria ter alocado {MEMORIA_FILHO_MIB} MiB, RSS medido = {rss_filho} KiB"
    );

    // O instante-limite de ociosidade (P7) é a referência do teto de 10 s.
    let prazo = supervisor.prazo_ociosidade().expect("prazo de ociosidade");

    let desfecho = supervisor.encerrar_por_ociosidade().await;

    // Requisito 14.6: em até 10 s após o limite de ociosidade, a memória do STT
    // volta para o kernel.
    let decorrido_apos_prazo = Instant::now().saturating_duration_since(prazo);
    assert!(
        decorrido_apos_prazo <= Duration::from_secs(10),
        "a memória do STT não voltou em até 10 s após o limite de ociosidade: {decorrido_apos_prazo:?}"
    );

    // O filho ignorou o pedido gracioso: o `SIGKILL` de reforço decidiu.
    assert_eq!(desfecho, DesfechoEncerramento::ReforcadoComSigkill);

    // O processo do filho não existe mais: o RSS dele foi devolvido ao kernel.
    assert!(
        ler_rss_kib(pid).is_err(),
        "o filho ainda existe após a descarga (RSS={:?})",
        ler_rss_kib(pid).ok()
    );

    // O Núcleo não absorveu a memória do filho (o modelo nunca é carregado aqui).
    let rss_nucleo_depois = ler_rss_kib(std::process::id()).expect("RSS do processo de teste");
    assert!(
        rss_nucleo_depois < rss_nucleo_antes + rss_filho / 2,
        "o Núcleo reteve memória do STT: antes={rss_nucleo_antes} KiB, depois={rss_nucleo_depois} KiB, filho={rss_filho} KiB"
    );

    assert_eq!(supervisor.estado(), EstadoSupervisorSttd::Parado);
    assert!(supervisor.pid_filho().is_none());
}
