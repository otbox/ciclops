//! Testes de integração do wake word (design seção 4; Requisito 14.8).
//!
//! Todo o áudio é **sintético**: um tom com envelope suave gerado de forma
//! determinística. Voz real não é determinística e tornaria o CI instável; o
//! contrato testado aqui é o fluxo treino → persistência → carga automática →
//! comparação, não a qualidade perceptual do reconhecedor.

use ciclops_core::voz::captura::{QuadroAudio, TAXA_AMOSTRAGEM};
use ciclops_core::voz::wakeword::{
    carregar_modelo, caminho_modelo_padrao, treinar, treinar_em, wav_pcm16, ErroWakeWord,
    MotorWakeWord, NOME_WAKEWORD,
};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Variáveis usadas para alternar o próprio binário de teste para o modo "filho"
/// da medição de RSS (o harness lê `/proc/<pid>/status` de fora do processo).
const ENV_FILHO: &str = "CICLOPS_MEDICAO_FILHO";
const ENV_MODELO: &str = "CICLOPS_MODELO_TESTE";

/// Diretório temporário único, para não colidir com testes paralelos.
fn diretorio_temporario(rotulo: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("relógio do sistema")
        .as_nanos();
    let caminho = env::temp_dir().join(format!(
        "ciclops-wakeword-{rotulo}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&caminho).expect("criar diretório temporário");
    caminho
}

/// Gera um "tom" determinístico: seno com vibrato e fade in/out de 50 ms.
/// Pequenas variações de fase/frequência simulam gravações diferentes da mesma palavra.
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

/// Três gravações de referência de ~1,2 s (PCM16 já embrulhado em WAV).
fn amostras_treino() -> Vec<Vec<u8>> {
    [
        (1.2, 320.0, 0.0),
        (1.3, 322.0, 0.4),
        (1.1, 318.0, 0.8),
    ]
    .iter()
    .map(|(duracao, frequencia, fase)| wav_pcm16(&tom_sintetico(*duracao, *frequencia, *fase)))
    .collect()
}

/// Alimenta o motor com `segundos` de áudio contínuo em quadros de 512 amostras,
/// devolvendo todas as detecções emitidas.
fn reproduzir(motor: &mut MotorWakeWord, amostras: &[i16], segundos: f64) -> Vec<ciclops_core::voz::wakeword::DeteccaoWakeWord> {
    let limite = (segundos * TAXA_AMOSTRAGEM as f64) as usize;
    let mut deteccoes = Vec::new();
    let mut enviadas = 0usize;
    while enviadas < limite {
        let fim = (enviadas + 512).min(limite).min(amostras.len());
        if fim <= enviadas {
            break;
        }
        let quadro = QuadroAudio {
            amostras: amostras[enviadas..fim].to_vec(),
        };
        if let Some(deteccao) = motor.processar_quadro(&quadro) {
            deteccoes.push(deteccao);
        }
        enviadas = fim;
    }
    deteccoes
}

#[test]
fn treinar_persistir_carregar_automaticamente_e_comparar() {
    // O `dirs` respeita XDG_DATA_HOME em Linux: apontamos para um diretório
    // temporário para não tocar o modelo real do usuário durante os testes.
    let raiz = diretorio_temporario("fluxo-completo");
    env::set_var("XDG_DATA_HOME", &raiz);

    let esperado = raiz.join("ciclops").join("wakeword.model");
    assert_eq!(caminho_modelo_padrao().expect("caminho padrão"), esperado);
    assert!(carregar_modelo(&esperado).expect("modelo inexistente").is_none());

    let caminho = treinar(&amostras_treino()).expect("treino");
    assert_eq!(caminho, esperado);
    assert!(caminho.is_file(), "o blob binário deve estar fora do SQLite");
    assert!(carregar_modelo(&caminho).expect("carregar blob").is_some());

    // Carga automática no construtor (é exatamente o que o bootstrap chama).
    let mut motor = MotorWakeWord::novo().expect("motor com carga automática");
    assert!(motor.modelo_carregado(), "o modelo persistido deve ser carregado sozinho");

    // O mesmo tom sintético deve gerar detecções. Como no `rustpotter` upstream,
    // a detecção parcial só é confirmada quando a contagem decrescente expira —
    // ou seja, quando o áudio da palavra é seguido de uma pausa (como na fala real).
    let ao_vivo = tom_sintetico(2.0, 320.0, 0.1);
    let mut deteccoes = reproduzir(&mut motor, &ao_vivo, 2.0);
    let pausa = vec![0i16; TAXA_AMOSTRAGEM as usize * 2];
    deteccoes.extend(reproduzir(&mut motor, &pausa, 2.0));
    assert!(
        !deteccoes.is_empty(),
        "o tom de referência seguido de pausa deveria ser detectado"
    );
    assert_eq!(deteccoes[0].nome, NOME_WAKEWORD);
    assert!(
        deteccoes[0].pontuacao > 0.5,
        "pontuação inesperadamente baixa: {}",
        deteccoes[0].pontuacao
    );

    // Silêncio não deve disparar o wake word.
    let mut motor_silencio = MotorWakeWord::com_caminho(caminho).expect("motor para silêncio");
    let silencio = vec![0i16; TAXA_AMOSTRAGEM as usize * 3];
    assert!(
        reproduzir(&mut motor_silencio, &silencio, 3.0).is_empty(),
        "silêncio não pode ser reconhecido como a Palavra_Chave"
    );

    fs::remove_dir_all(&raiz).ok();
}

#[test]
fn valida_numero_e_duracao_das_amostras() {
    let diretorio = diretorio_temporario("validacao");
    let um = wav_pcm16(&tom_sintetico(1.5, 300.0, 0.0));
    let destino = diretorio.join("modelo.model");

    assert!(matches!(
        treinar_em(&[um.clone(), um.clone()], &destino),
        Err(ErroWakeWord::NumeroAmostrasInvalido(2))
    ));
    let curto = wav_pcm16(&tom_sintetico(0.4, 300.0, 0.0));
    assert!(matches!(
        treinar_em(&[um.clone(), curto, um.clone()], &destino),
        Err(ErroWakeWord::DuracaoAmostraInvalida { indice: 1, .. })
    ));
    assert!(!destino.exists(), "um treino inválido não pode gravar modelo");

    fs::remove_dir_all(&diretorio).ok();
}

/// Mede o RSS de um processo que realmente carregou o modelo, usando o harness
/// `ciclops-medicao-proc` (Task 7.1) — leitura direta de `VmRSS` em `/proc`.
///
/// O próprio binário de teste é reexecutado em modo filho para isolar o custo do
/// motor: o filho mede seu RSS antes e depois de carregar o blob, sinaliza o pai
/// e dorme enquanto o pai amostra `/proc` de fora.
#[test]
fn medicao_rss_com_modelo_carregado() {
    if env::var_os(ENV_FILHO).is_some() {
        let caminho = PathBuf::from(env::var(ENV_MODELO).expect("caminho do modelo no filho"));
        let rss_base = ciclops_medicao_proc::ler_rss_kib(std::process::id())
            .expect("RSS base do filho");
        println!("BASE_KIB {rss_base}");

        let motor = MotorWakeWord::com_caminho(caminho).expect("carregar modelo no filho");
        assert!(motor.modelo_carregado());
        let rss_modelo = ciclops_medicao_proc::ler_rss_kib(std::process::id())
            .expect("RSS com modelo carregado");
        println!("MODELO_KIB {rss_modelo}");
        println!("PRONTO");
        std::io::stdout().flush().ok();
        thread::sleep(Duration::from_secs(2));
        return;
    }

    let diretorio = diretorio_temporario("rss");
    let caminho = diretorio.join("wakeword.model");
    treinar_em(&amostras_treino(), &caminho).expect("treino para medição");

    let executavel = env::current_exe().expect("binário de teste");
    let mut filho = Command::new(executavel)
        .arg("medicao_rss_com_modelo_carregado")
        .arg("--exact")
        .arg("--nocapture")
        .env(ENV_FILHO, "1")
        .env(ENV_MODELO, &caminho)
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn do processo medido");

    let saida = BufReader::new(filho.stdout.take().expect("stdout do filho"));
    let (mut rss_base, mut rss_modelo) = (None, None);
    for linha in saida.lines() {
        let linha = linha.expect("linha do filho");
        if let Some(valor) = linha.strip_prefix("BASE_KIB ") {
            rss_base = valor.trim().parse::<u64>().ok();
        } else if let Some(valor) = linha.strip_prefix("MODELO_KIB ") {
            rss_modelo = valor.trim().parse::<u64>().ok();
        } else if linha.trim() == "PRONTO" {
            break;
        }
    }
    let rss_base = rss_base.expect("RSS base reportado");
    let rss_modelo = rss_modelo.expect("RSS com modelo reportado");
    let externo = ciclops_medicao_proc::ler_rss_kib(filho.id()).expect("RSS externo");
    thread::sleep(Duration::from_millis(200));
    let externo_tardio = ciclops_medicao_proc::ler_rss_kib(filho.id()).expect("RSS externo tardio");

    filho.kill().ok();
    let _ = filho.wait();
    fs::remove_dir_all(&diretorio).ok();

    assert!(rss_base > 0 && rss_modelo > 0 && externo > 0 && externo_tardio > 0);
    let delta = rss_modelo as i64 - rss_base as i64;
    eprintln!(
        "RSS wake word (design ~1–5 MiB): base={rss_base} KiB, com_modelo={rss_modelo} KiB, \
         delta={delta} KiB, externo={externo}/{externo_tardio} KiB"
    );
}
