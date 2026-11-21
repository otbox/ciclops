//! Testes de integração do laço de detecção contínua da Palavra_Chave (tarefa 6.4).
//!
//! Contrato verificado (Requisito 5.1 literal e design seção 6.4):
//!
//! - enquanto a voz está habilitada, o Motor_WakeWord consome os quadros do
//!   canal da captura continuamente e a detecção da Palavra_Chave abre a
//!   Janela_Escuta (costura da tarefa 6.5);
//! - durante toda a janela de escuta passiva **não existe** o processo
//!   `ciclops-sttd` — o wake word fica ativo sem exigir o STT carregado;
//! - com a voz desabilitada o laço termina e nenhum quadro é processado.
//!
//! Todo o áudio é sintético (o mesmo tom determinístico do treino da tarefa
//! 6.2): nenhum teste depende de microfone, de hardware de áudio ou de rede.

use ciclops_core::voz::captura::{QuadroAudio, TAMANHO_QUADRO_AMOSTRAS, TAXA_AMOSTRAGEM};
use ciclops_core::voz::janela_escuta::JanelaEscuta;
use ciclops_core::voz::wakeword::{treinar_em, LoopDeteccao, MotorWakeWord};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;

/// Nome do processo filho do STT: neste caminho ele **nunca** pode existir.
const NOME_PROCESSO_STTD: &str = "ciclops-sttd";

/// Tamanho nativo do motor (30 ms a 16 kHz): o ritmo da comparação DTW.
const TAMANHO_QUADRO_MOTOR: usize = 480;

/// Diretório temporário único, para não colidir com testes paralelos.
fn diretorio_temporario(rotulo: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("relógio do sistema")
        .as_nanos();
    let caminho = std::env::temp_dir().join(format!(
        "ciclops-loop-deteccao-{rotulo}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&caminho).expect("criar diretório temporário");
    caminho
}

/// Gera um "tom" determinístico: seno com vibrato e fade in/out de 50 ms.
/// É o mesmo sinal usado no treino da tarefa 6.2, então o tom gravado é
/// reconhecido como a Palavra_Chave.
fn tom_sintetico(duracao_segundos: f64, frequencia: f32, fase: f32) -> Vec<i16> {
    let total = (duracao_segundos * TAXA_AMOSTRAGEM as f64) as usize;
    (0..total)
        .map(|indice| {
            let t = indice as f32 / TAXA_AMOSTRAGEM as f32;
            let entrada = (t / 0.05).min(1.0);
            let saida = ((duracao_segundos as f32 - t) / 0.05).min(1.0);
            let envoltoria = entrada.max(0.0) * saida.max(0.0);
            let vib = 1.0 + 0.01 * (2.0 * std::f32::consts::PI * 3.0 * t).sin();
            let valor =
                (2.0 * std::f32::consts::PI * frequencia * vib * t + fase).sin() * 9_000.0 * envoltoria;
            valor as i16
        })
        .collect()
}

/// Três gravações de referência de ~1,2 s (o mesmo conjunto da tarefa 6.2).
fn amostras_treino() -> Vec<Vec<u8>> {
    [
        (1.2, 320.0, 0.0),
        (1.3, 322.0, 0.4),
        (1.1, 318.0, 0.8),
    ]
    .iter()
    .map(|(duracao, frequencia, fase)| {
        ciclops_core::voz::wakeword::wav_pcm16(&tom_sintetico(*duracao, *frequencia, *fase))
    })
    .collect()
}

/// Caminho de um modelo que não existe — o motor fica sem wake word.
fn caminho_sem_modelo() -> PathBuf {
    PathBuf::from(format!(
        "/tmp/ciclops-wakeword-sem-modelo-{}",
        std::process::id()
    ))
}

/// Afirma que o laço de detecção não sobrou filho do STT neste ponto do fluxo.
///
/// Em sessão compartilhada outras tarefas podem ter `ciclops-sttd` rodando;
/// o que importa aqui é que *este* laço não o fez nascer (nem um filho nosso:
/// o pai dele é outro PID).
fn afirmar_sem_sttd(momento: &str) {
    let minimo = std::process::id();
    let mut levados = Vec::new();
    let Ok(entradas) = fs::read_dir("/proc") else { return };
    for entrada in entradas.flatten() {
        let Some(pid) = entrada.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        if fs::read_to_string(entrada.path().join("comm"))
            .map(|comm| comm.trim() == NOME_PROCESSO_STTD)
            .unwrap_or(false)
        {
            let ppid = ppid_do_processo(pid).unwrap_or(0);
            if ppid == minimo {
                levados.push(pid);
            }
        }
    }
    assert!(
        levados.is_empty(),
        "o processo `{NOME_PROCESSO_STTD}` não pode ser filho do laço {momento}: o wake \
         word é ativo sem exigir o STT carregado (Requisito 5.1)"
    );
}

/// Lê o PPID de um PID lendo `/proc/<pid>/stat` (sem `ps`/`pgrep`: o próprio
/// teste não pode deixar processos auxiliares no caminho).
fn ppid_do_processo(pid: u32) -> Option<u32> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let fim = stat.rfind(')')?;
    let depois = stat[fim + 1..].trim_start();
    let mut campos = depois.split_whitespace();
    campos.next()?; // estado
    campos.next()?.parse().ok()
}

/// Quadro sintético de 512 amostras (o tamanho que a captura entrega).
fn quadro_sintetico() -> QuadroAudio {
    QuadroAudio {
        amostras: vec![0; TAMANHO_QUADRO_AMOSTRAS],
    }
}

/// Espera uma condição virar verdadeira, sem busy-spin e com prazo.
async fn aguardar(mut condicao: impl FnMut() -> bool, limite: Duration) -> bool {
    let fim = Instant::now() + limite;
    while Instant::now() < fim {
        if condicao() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    condicao()
}

/// O laço detecta a Palavra_Chave, abre a Janela_Escuta e — o ponto central do
/// Requisito 5.1 — **nunca** cria o processo `ciclops-sttd`.
#[tokio::test]
async fn loop_detecta_a_palavra_chave_sem_spawnar_o_sttd() {
    let diretorio = diretorio_temporario("deteccao");
    let caminho = diretorio.join("wakeword.model");
    treinar_em(&amostras_treino(), &caminho).expect("treino sintético");

    let motor = MotorWakeWord::com_caminho(caminho).expect("motor com modelo");
    assert!(motor.modelo_carregado(), "o modelo sintético deve ser carregado");
    afirmar_sem_sttd("antes do laço");

    let (tx_captura, rx_captura) = mpsc::channel(64);
    let (tx_janela, rx_janela) = mpsc::channel(64);
    let janela = JanelaEscuta::nova(rx_janela);
    let voz = Arc::new(AtomicBool::new(true));

    let laco = LoopDeteccao::nova(motor, rx_captura)
        .com_deteccoes(janela.remetente_deteccoes())
        .com_quadros_janela(tx_janela)
        .com_voz(voz.clone());
    let contadores = laco.contadores();
    let tarefa = laco.iniciar();

    // A Palavra_Chave: o tom do treino, seguido de pausa (como na fala real, em
    // que a detecção só se confirma quando o áudio é seguido de silêncio).
    let palavra = tom_sintetico(2.0, 320.0, 0.1);
    let pausa = vec![0i16; TAXA_AMOSTRAGEM as usize * 2];
    let mut amostras_enviadas = 0usize;
    let mut quadros_enviados = 0usize;
    for bloco in palavra
        .chunks(TAMANHO_QUADRO_AMOSTRAS)
        .chain(pausa.chunks(TAMANHO_QUADRO_AMOSTRAS))
    {
        amostras_enviadas += bloco.len();
        quadros_enviados += 1;
        tx_captura
            .send(QuadroAudio {
                amostras: bloco.to_vec(),
            })
            .await
            .expect("canal da captura aberto");
    }
    assert!(
        aguardar(
            || contadores.instantaneo().quadros_recebidos >= quadros_enviados,
            Duration::from_secs(10)
        )
        .await,
        "o laço deve consumir os quadros enviados antes de continuar"
    );

    // Janela de escuta passiva: o STT continua ausente enquanto o laço roda.
    afirmar_sem_sttd("durante a janela de escuta passiva");

    assert!(
        aguardar(|| janela.esta_aberta(), Duration::from_secs(10)).await,
        "a detecção da Palavra_Chave deve abrir a Janela_Escuta"
    );
    afirmar_sem_sttd("com a Janela_Escuta aberta");

    // O Comando_Voz seguinte é capturado pela janela pelo mesmo fluxo de
    // quadros: o laço redireciona, não abre um segundo stream.
    let comando = tom_sintetico(0.5, 220.0, 0.0);
    for bloco in comando.chunks(TAMANHO_QUADRO_AMOSTRAS) {
        amostras_enviadas += bloco.len();
        quadros_enviados += 1;
        tx_captura
            .send(QuadroAudio {
                amostras: bloco.to_vec(),
            })
            .await
            .expect("canal da captura aberto");
    }
    assert!(
        aguardar(|| !janela.quadros_capturados().is_empty(), Duration::from_secs(10)).await,
        "a Janela_Escuta deve reter o áudio do Comando_Voz"
    );
    assert!(
        aguardar(
            || contadores.instantaneo().quadros_recebidos >= quadros_enviados,
            Duration::from_secs(10)
        )
        .await,
        "o laço deve consumir os quadros do Comando_Voz antes de continuar"
    );
    afirmar_sem_sttd("com a janela capturando o Comando_Voz");

    // Com a voz desabilitada o laço termina.
    voz.store(false, Ordering::SeqCst);
    // O laço só percebe a bandeira no próximo quadro recebido (é assim que o
    // toggle de voz interrompe a escuta sem esperar o fim do stream).
    tx_captura.send(quadro_sintetico()).await.expect("canal aberto");
    tokio::time::timeout(Duration::from_secs(10), tarefa)
        .await
        .expect("o laço deve terminar quando a voz é desabilitada")
        .expect("tarefa do laço concluída");

    let instantaneo = contadores.instantaneo();
    assert!(
        instantaneo.quadros_recebidos > 0,
        "o laço deve consumir os quadros da captura"
    );
    assert!(
        instantaneo.deteccoes_emitidas >= 1,
        "a detecção da Palavra_Chave deve ser emitida"
    );
    // Disciplina de CPU: o motor consome o áudio no quadro nativo dele (30 ms),
    // sem repetir trabalho e sem descartar o resto do buffer.
    let analisados = instantaneo.quadros_analisados;
    assert!(
        analisados * TAMANHO_QUADRO_MOTOR <= amostras_enviadas,
        "não se pode analisar mais amostras do que as recebidas"
    );
    assert!(
        amostras_enviadas - analisados * TAMANHO_QUADRO_MOTOR < TAMANHO_QUADRO_MOTOR,
        "o motor deve consumir o áudio em quadros nativos de {TAMANHO_QUADRO_MOTOR} amostras"
    );
    afirmar_sem_sttd("ao fim do laço");

    fs::remove_dir_all(&diretorio).ok();
}

/// Com a voz desabilitada, nenhum quadro é processado e o laço termina (Req 13.4).
#[tokio::test]
async fn loop_para_e_nao_processa_nada_quando_a_voz_desabilitada() {
    let motor = MotorWakeWord::com_caminho(caminho_sem_modelo()).expect("motor sem modelo");
    assert!(!motor.modelo_carregado());

    let (tx_captura, rx_captura) = mpsc::channel(64);
    let voz = Arc::new(AtomicBool::new(true));
    let laco = LoopDeteccao::nova(motor, rx_captura).com_voz(voz.clone());
    let contadores = laco.contadores();
    let tarefa = laco.iniciar();

    for _ in 0..5 {
        tx_captura.send(quadro_sintetico()).await.expect("canal aberto");
    }
    assert!(
        aguardar(
            || contadores.instantaneo().quadros_recebidos == 5,
            Duration::from_secs(10)
        )
        .await,
        "o laço deve consumir os quadros enquanto a voz está habilitada"
    );

    // Voz desligada: o quadro que chega agora não pode ser processado, e o laço
    // termina sem esperar o canal de captura fechar.
    voz.store(false, Ordering::SeqCst);
    tx_captura.send(quadro_sintetico()).await.expect("canal aberto");
    tokio::time::timeout(Duration::from_secs(10), tarefa)
        .await
        .expect("o laço deve terminar quando a voz é desabilitada")
        .expect("tarefa do laço concluída");

    let instantaneo = contadores.instantaneo();
    assert_eq!(
        instantaneo.quadros_recebidos, 5,
        "nenhum quadro pode ser processado com a voz desabilitada"
    );
    assert_eq!(
        instantaneo.quadros_analisados, 0,
        "sem modelo treinado não há comparação DTW nenhuma"
    );
    assert_eq!(instantaneo.deteccoes_emitidas, 0);
    afirmar_sem_sttd("com a voz desabilitada");
}

/// Com a voz já desabilitada o laço não consome nada do canal da captura.
#[tokio::test]
async fn loop_com_a_voz_desabilitada_desconserta_a_captura() {
    let motor = MotorWakeWord::com_caminho(caminho_sem_modelo()).expect("motor sem modelo");
    let (tx_captura, rx_captura) = mpsc::channel(64);
    let voz = Arc::new(AtomicBool::new(false));

    let laco = LoopDeteccao::nova(motor, rx_captura).com_voz(voz);
    let contadores = laco.contadores();
    let tarefa = laco.iniciar();

    for _ in 0..3 {
        tx_captura.send(quadro_sintetico()).await.expect("canal aberto");
    }
    drop(tx_captura);

    tokio::time::timeout(Duration::from_secs(10), tarefa)
        .await
        .expect("o laço deve terminar imediatamente")
        .expect("tarefa do laço concluída");
    assert_eq!(
        contadores.instantaneo().quadros_recebidos,
        0,
        "com a voz desabilitada não há captura nem detecção"
    );
    afirmar_sem_sttd("com a voz desabilitada desde o início");
}

/// Desabilitar a voz fecha o stream de captura: o laço termina sozinho, sem
/// esperar nenhum quadro novo (transição `WakeWordAtivo → SemVoz`, Req 13.4).
#[tokio::test]
async fn loop_encerra_quando_a_captura_e_desabilitada() {
    let motor = MotorWakeWord::com_caminho(caminho_sem_modelo()).expect("motor sem modelo");
    let (tx_captura, rx_captura) = mpsc::channel(64);
    let voz = Arc::new(AtomicBool::new(true));

    let laco = LoopDeteccao::nova(motor, rx_captura).com_voz(voz);
    let contadores = laco.contadores();
    let tarefa = laco.iniciar();

    for _ in 0..4 {
        tx_captura.send(quadro_sintetico()).await.expect("canal aberto");
    }
    assert!(
        aguardar(
            || contadores.instantaneo().quadros_recebidos == 4,
            Duration::from_secs(10)
        )
        .await,
        "o laço deve consumir os quadros enquanto a voz está habilitada"
    );

    // A captura é desabilitada: o canal fecha e o laço percebe na hora.
    drop(tx_captura);
    tokio::time::timeout(Duration::from_secs(10), tarefa)
        .await
        .expect("o laço deve terminar quando a captura fecha")
        .expect("tarefa do laço concluída");

    assert_eq!(contadores.instantaneo().quadros_recebidos, 4);
    assert_eq!(contadores.instantaneo().deteccoes_emitidas, 0);
    afirmar_sem_sttd("com a captura desabilitada");
}

/// Garantia estrutural do Requisito 5.1: o caminho do wake word não executa
/// processo algum.
///
/// O `ciclops-sttd` só pode nascer depois que a Janela_Escuta captura o
/// Comando_Voz (tarefa 6.8). O módulo do wake word, portanto, não pode
/// mentions nenhuma API de execução de processo — nem para "só verificar se o
/// STT já está rodando".
#[test]
fn o_caminho_do_wake_word_nao_executa_nenhum_processo() {
    let fonte = fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("voz")
            .join("wakeword.rs"),
    )
    .expect("ler o código do motor de wake word");

    for proibido in [
        "std::process",
        "tokio::process",
        "process::Command",
        "Command::new",
    ] {
        assert!(
            !fonte.contains(proibido),
            "o módulo de wake word não pode usar `{proibido}`: a Palavra_Chave é \
             reconhecida sem exigir o STT carregado (Requisito 5.1)"
        );
    }
}
