//! Teste de desempenho do Requisito 14.3 (P10): RSS total com STT carregado ≤ 1536 MiB.
//!
//! Design: seção 10, linha "RSS total com STT carregado" (≤ 1536 MiB) e, sobretudo, a
//! **"Nota de escopo de medição do Requisito 14.3"**: o texto fala em "RSS total do
//! processo" no singular, mas a arquitetura usa dois processos exatamente enquanto o STT
//! está carregado. A métrica verificada aqui é, portanto, a **soma do RSS de
//! `ciclops-core` e de `ciclops-sttd` no mesmo instante**, e não o RSS de um processo
//! isolado. A seção 10.1 fixa o harness: leitura direta de `/proc/<pid>/status` (`VmRSS`),
//! sem crate de profiling e sem `ps`/`top`, nesta máquina de referência (P17).
//!
//! O teste inicia os **binários reais**: o `ciclops-core` exatamente como em
//! `desempenho_repouso.rs` (dados/runtime isolados por `XDG_*`, prontidão pelo socket IPC)
//! e o `ciclops-sttd` com o modelo Whisper "base" multilíngue carregado. O STT confirma o
//! carregamento com o quadro de handshake `PRONTO` (emitido só depois de
//! `TranscritorWhisper::carregar()`). Em seguida o teste envia um **Comando_Voz sintético**
//! (1 s de PCM 16 kHz mono s16le gerado em memória — nenhum hardware de áudio é usado) e
//! espera a resposta do STT, exercitando o caminho real de transcrição antes de medir.
//!
//! A cada amostra da janela (padrão: 600 s, a cada 30 s — P16/seção 10.1) o teste lê o
//! `VmRSS` dos **dois PIDs filhos** com [`ciclops_medicao_proc::ler_rss_kib`] e falha se a
//! soma exceder 1536 MiB (1572864 KiB), com mensagem que traz o teto, o valor medido e o
//! detalhamento por processo.
//!
//! # Configuração (somente smoke-test; os padrões preservam o design)
//!
//! - `CICLOPS_TESTE_STT_SEGUNDOS` — duração total da janela (padrão 600);
//! - `CICLOPS_TESTE_STT_INTERVALO_SEGUNDOS` — intervalo entre amostras (padrão 30);
//! - `CICLOPS_TESTE_STT_MODELO` — caminho de um `ggml-*.bin` (padrão: procurar nos locais
//!   usuais; se nenhum existir, o teste é **pulado com motivo explícito**, nunca passa
//!   vazio);
//! - `CICLOPS_TESTE_STTD_BIN` — caminho do binário `ciclops-sttd` (padrão: o binário ao
//!   lado de `ciclops-core` no diretório `target/debug` do workspace).
//!
//! Exemplo: `CICLOPS_TESTE_STT_SEGUNDOS=60 CICLOPS_TESTE_STT_INTERVALO_SEGUNDOS=10
//! cargo test -p ciclops-core --test desempenho_stt -- --nocapture`.

use ciclops_core::ipc::servidor::caminho_socket_em;
use ciclops_medicao_proc::ler_rss_kib;
use ciclops_sttd::protocolo::{decodificar_resposta, escrever_quadro, ler_quadro, RespostaSttd};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Teto do Requisito 14.3 (design seção 10): 1536 MiB = 1536 * 1024 KiB.
const TETO_RSS_KIB: u64 = 1536 * 1024;

/// Janela padrão de medição contínua (P16, design seção 10.1): 10 minutos = 600 s.
const JANELA_PADRAO_SEGUNDOS: u64 = 10 * 60;

/// Intervalo padrão entre amostras de RSS (design seção 10.1): 30 segundos.
const INTERVALO_PADRAO_SEGUNDOS: u64 = 30;

/// Variáveis de configuração do smoke-test (os padrões acima não mudam).
const VAR_JANELA_SEGUNDOS: &str = "CICLOPS_TESTE_STT_SEGUNDOS";
const VAR_INTERVALO_SEGUNDOS: &str = "CICLOPS_TESTE_STT_INTERVALO_SEGUNDOS";
const VAR_MODELO: &str = "CICLOPS_TESTE_STT_MODELO";
const VAR_BIN_STTD: &str = "CICLOPS_TESTE_STTD_BIN";

/// Tempo máximo esperado para o Núcleo abrir o socket IPC do bootstrap.
const LIMITE_PRONTIDAO_NUCLEO: Duration = Duration::from_secs(60);

/// Tempo máximo esperado para o STT carregar o modelo e emitir o handshake `PRONTO`.
/// O arquivo "base" tem ~142 MiB; a leitura/ inicialização do whisper.cpp é feita uma vez.
const LIMITE_PRONTO_STT: Duration = Duration::from_secs(300);

/// Tempo máximo esperado para a transcrição do Comando_Voz sintético (1 s de áudio).
const LIMITE_TRANSCRICAO: Duration = Duration::from_secs(120);

/// Interpretar uma variável de ambiente de duração em segundos, com validação.
///
/// Separada de `std::env` para poder ser testada sem mutar o ambiente do processo.
fn interpretar_segundos(nome: &str, valor: Option<&str>, padrao: u64) -> Result<u64, String> {
    match valor {
        None => Ok(padrao),
        Some(texto) => {
            let numero = texto.trim().parse::<u64>().map_err(|_| {
                format!("{nome} deve ser um inteiro positivo (segundos), veio {texto:?}")
            })?;
            if numero == 0 {
                return Err(format!("{nome} deve ser maior que zero, veio 0"));
            }
            Ok(numero)
        }
    }
}

/// Lê a configuração da janela/intervalo, com mensagem clara se o valor estiver inválido.
fn configuracao() -> (Duration, Duration) {
    let janela_segundos = interpretar_segundos(
        VAR_JANELA_SEGUNDOS,
        std::env::var(VAR_JANELA_SEGUNDOS).ok().as_deref(),
        JANELA_PADRAO_SEGUNDOS,
    )
    .unwrap_or_else(|erro| panic!("configuração inválida do teste de RSS com STT: {erro}"));

    let intervalo_segundos = interpretar_segundos(
        VAR_INTERVALO_SEGUNDOS,
        std::env::var(VAR_INTERVALO_SEGUNDOS).ok().as_deref(),
        INTERVALO_PADRAO_SEGUNDOS,
    )
    .unwrap_or_else(|erro| panic!("configuração inválida do teste de RSS com STT: {erro}"));

    (
        Duration::from_secs(janela_segundos),
        Duration::from_secs(intervalo_segundos),
    )
}

/// Localiza um arquivo de modelo Whisper `ggml-*.bin` para o STT real.
///
/// Primeiro respeita `CICLOPS_TESTE_STT_MODELO`; se ausente, procura os nomes canônicos
/// nos locais usuais. Devolve o motivo e os caminhos tentados quando não há modelo — o
/// chamador usa isso para **pular o teste com justificativa explícita**, nunca para
/// registrar uma passagem vazia.
fn localizar_modelo() -> Result<PathBuf, String> {
    if let Some(valor) = std::env::var_os(VAR_MODELO) {
        let caminho = PathBuf::from(&valor);
        if caminho.is_file() {
            return Ok(caminho);
        }
        return Err(format!(
            "{VAR_MODELO} foi definido, mas não aponta para um arquivo existente: {}",
            caminho.display()
        ));
    }

    let mut candidatos: Vec<PathBuf> = Vec::new();
    if let Some(casa) = std::env::var_os("HOME") {
        let casa = PathBuf::from(casa);
        for relativo in [
            ".local/share/ciclops/ggml-base.bin",
            ".cache/whisper/ggml-base.bin",
            ".cache/openwhispr/whisper-models/ggml-base.bin",
        ] {
            candidatos.push(casa.join(relativo));
        }
    }

    for candidato in &candidatos {
        if candidato.is_file() {
            return Ok(candidato.clone());
        }
    }

    let tentados: Vec<String> = candidatos
        .iter()
        .map(|caminho| caminho.display().to_string())
        .collect();
    Err(format!(
        "nenhum modelo Whisper `ggml-*.bin` disponível; caminhos verificados: [{}]",
        tentados.join(", ")
    ))
}

/// Localiza o binário real `ciclops-sttd`.
///
/// Cargo só define `CARGO_BIN_EXE_*` para binários do próprio pacote do teste
/// (`ciclops-core`), então o binário do STT é procurado ao lado do `ciclops-core`
/// (o `cargo test --workspace` / `cargo build --workspace` coloca ambos em `target/debug`).
/// `CICLOPS_TESTE_STTD_BIN` permite apontar para outro local.
fn localizar_binario_sttd() -> Result<PathBuf, String> {
    if let Some(valor) = std::env::var_os(VAR_BIN_STTD) {
        let caminho = PathBuf::from(&valor);
        if caminho.is_file() {
            return Ok(caminho);
        }
        return Err(format!(
            "{VAR_BIN_STTD} foi definido, mas não aponta para um arquivo existente: {}",
            caminho.display()
        ));
    }

    let binario_core = PathBuf::from(env!("CARGO_BIN_EXE_ciclops-core"));
    let diretorio = binario_core.parent().ok_or_else(|| {
        format!(
            "não foi possível obter o diretório do binário {}",
            binario_core.display()
        )
    })?;
    let candidato = diretorio.join("ciclops-sttd");
    if candidato.is_file() {
        return Ok(candidato);
    }

    Err(format!(
        "binário `ciclops-sttd` não encontrado ao lado de {} ({}); \
         execute `cargo build --workspace` antes deste teste ou defina {VAR_BIN_STTD}",
        binario_core.display(),
        candidato.display()
    ))
}

/// Guarda os dois processos reais e o diretório temporário que os isola.
///
/// O `Drop` encerra ambos (SIGKILL + `wait`) e remove o diretório mesmo em caso de falha ou
/// pânico, para não deixar processos órfãos nem compartilhar banco/socket com a máquina
/// de referência.
struct ParMedido {
    nucleo: Child,
    sttd: Child,
    diretorio: PathBuf,
    arquivo_stdout_nucleo: PathBuf,
    arquivo_stderr_nucleo: PathBuf,
    arquivo_stderr_sttd: PathBuf,
    /// Quadro de resposta do STT lido por uma thread dedicada (evita bloquear o stdout).
    respostas: Receiver<Result<RespostaSttd, String>>,
}

impl ParMedido {
    /// Inicia os dois binários reais com diretórios isolados.
    fn iniciar(binario_sttd: &Path, modelo: &Path) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("relógio do sistema anterior a UNIX_EPOCH")
            .as_nanos();
        let diretorio = std::env::temp_dir().join(format!(
            "ciclops-teste-rss-stt-{}-{nanos}",
            std::process::id()
        ));
        let dados = diretorio.join("dados");
        let runtime = diretorio.join("runtime");
        fs::create_dir_all(&dados).expect("falha ao criar diretório de dados isolado");
        fs::create_dir_all(&runtime).expect("falha ao criar diretório de runtime isolado");

        let arquivo_stdout_nucleo = diretorio.join("stdout-core.log");
        let arquivo_stderr_nucleo = diretorio.join("stderr-core.log");
        let arquivo_stderr_sttd = diretorio.join("stderr-sttd.log");

        let nucleo = Command::new(env!("CARGO_BIN_EXE_ciclops-core"))
            .env("XDG_DATA_HOME", &dados)
            .env("XDG_RUNTIME_DIR", &runtime)
            .stdout(Stdio::from(
                File::create(&arquivo_stdout_nucleo).expect("falha ao criar stdout do Núcleo"),
            ))
            .stderr(Stdio::from(
                File::create(&arquivo_stderr_nucleo).expect("falha ao criar stderr do Núcleo"),
            ))
            .spawn()
            .expect("falha ao iniciar o binário real ciclops-core");

        let mut sttd = Command::new(binario_sttd)
            .arg(modelo)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(
                File::create(&arquivo_stderr_sttd).expect("falha ao criar stderr do STT"),
            ))
            .spawn()
            .expect("falha ao iniciar o binário real ciclops-sttd");

        // Drena o stdout do STT em uma thread para que o handshake e as respostas não
        // fiquem presos em um pipe cheio nem bloqueiem a thread do teste.
        let mut stdout_sttd = sttd
            .stdout
            .take()
            .expect("stdout do ciclops-sttd não foi canalizado");
        let (remetente, respostas) = mpsc::channel();
        thread::spawn(move || loop {
            match ler_quadro(&mut stdout_sttd) {
                Ok(Some(payload)) => {
                    let resposta = decodificar_resposta(&payload).map_err(|erro| erro.to_string());
                    if remetente.send(resposta).is_err() {
                        break;
                    }
                }
                Ok(None) => break, // EOF limpo: STT encerrou.
                Err(erro) => {
                    let _ = remetente.send(Err(format!(
                        "falha de leitura do stdout do ciclops-sttd: {erro}"
                    )));
                    break;
                }
            }
        });

        Self {
            nucleo,
            sttd,
            diretorio,
            arquivo_stdout_nucleo,
            arquivo_stderr_nucleo,
            arquivo_stderr_sttd,
            respostas,
        }
    }

    /// Caminho do socket IPC dentro do diretório de runtime isolado.
    fn socket(&self) -> PathBuf {
        caminho_socket_em(self.diretorio.join("runtime"))
    }

    /// Últimas linhas dos logs dos dois processos, para mensagens de falha.
    fn logs(&self) -> String {
        let mut saida = String::new();
        for (rotulo, caminho) in [
            ("stdout-core", &self.arquivo_stdout_nucleo),
            ("stderr-core", &self.arquivo_stderr_nucleo),
            ("stderr-sttd", &self.arquivo_stderr_sttd),
        ] {
            match fs::read_to_string(caminho) {
                Ok(conteudo) => {
                    let linhas: Vec<&str> = conteudo.lines().collect();
                    let inicio = linhas.len().saturating_sub(20);
                    saida.push_str(&format!("--- {rotulo} ({}) ---\n", caminho.display()));
                    for linha in &linhas[inicio..] {
                        saida.push_str(linha);
                        saida.push('\n');
                    }
                }
                Err(erro) => {
                    saida.push_str(&format!("--- {rotulo}: falha ao ler: {erro} ---\n"));
                }
            }
        }
        saida
    }
}

impl Drop for ParMedido {
    fn drop(&mut self) {
        // SIGKILL + wait nos dois processos: devolução determinística de memória e nenhum
        // zumbi/órfão, mesmo quando o teste falha no meio da janela.
        let _ = self.nucleo.kill();
        let _ = self.nucleo.wait();
        let _ = self.sttd.kill();
        let _ = self.sttd.wait();
        let _ = fs::remove_dir_all(&self.diretorio);
    }
}

/// Espera o bootstrap do Núcleo (socket IPC criado), falhando com logs se ele sair antes.
fn aguardar_prontidao_nucleo(par: &mut ParMedido) {
    let socket = par.socket();
    let inicio = Instant::now();
    loop {
        if let Some(status) = par
            .nucleo
            .try_wait()
            .expect("falha ao consultar ciclops-core")
        {
            panic!(
                "ciclops-core (pid {}) terminou antes do bootstrap (status {status}).\n{}",
                par.nucleo.id(),
                par.logs()
            );
        }
        if socket.exists() {
            return;
        }
        assert!(
            inicio.elapsed() < LIMITE_PRONTIDAO_NUCLEO,
            "ciclops-core (pid {}) não criou o socket IPC em {:?}.\n{}",
            par.nucleo.id(),
            LIMITE_PRONTIDAO_NUCLEO,
            par.logs()
        );
        thread::sleep(Duration::from_millis(100));
    }
}

/// Recebe um quadro de resposta do STT com timeout, transformando cada forma de falha
/// (timeout, canal fechado, erro de protocolo) em uma mensagem explícita.
fn aguardar_resposta(
    respostas: &Receiver<Result<RespostaSttd, String>>,
    limite: Duration,
    rotulo: &str,
    logs: &str,
) -> RespostaSttd {
    match respostas.recv_timeout(limite) {
        Ok(Ok(resposta)) => resposta,
        Ok(Err(erro)) => panic!("{rotulo}: {erro}.\n{logs}"),
        Err(RecvTimeoutError::Timeout) => {
            panic!("{rotulo} não chegou em {limite:?}.\n{logs}")
        }
        Err(RecvTimeoutError::Disconnected) => {
            panic!("ciclops-sttd fechou o stdout antes de {rotulo}.\n{logs}")
        }
    }
}

/// Gera um Comando_Voz sintético determinístico: 1 s de PCM 16-bit signed little-endian,
/// mono, 16 kHz (um tom suave de 440 Hz). Nenhum dispositivo de áudio é acessado.
fn audio_comando_voz_sintetico() -> Vec<u8> {
    const TAXA_AMOSTRAGEM: usize = 16_000;
    const DURACAO_S: usize = 1;
    const FREQUENCIA_HZ: f64 = 440.0;
    const AMPLITUDE: f64 = 6000.0;

    let mut bytes = Vec::with_capacity(TAXA_AMOSTRAGEM * DURACAO_S * 2);
    for indice in 0..TAXA_AMOSTRAGEM * DURACAO_S {
        let fase =
            2.0 * std::f64::consts::PI * FREQUENCIA_HZ * indice as f64 / TAXA_AMOSTRAGEM as f64;
        let amostra = (fase.sin() * AMPLITUDE) as i16;
        bytes.extend_from_slice(&amostra.to_le_bytes());
    }
    bytes
}

#[test]
fn rss_total_com_stt_carregado_nao_excede_1536_mib() {
    let (janela, intervalo) = configuracao();
    let intervalo_segundos = intervalo.as_secs();

    let modelo = match localizar_modelo() {
        Ok(caminho) => caminho,
        Err(motivo) => {
            // Pulagem explícita: sem modelo não há "STT carregado" para medir, e um
            // `return` silencioso aqui seria uma passagem vazia (proibido).
            eprintln!(
                "PULANDO Requisito 14.3 (RSS total com STT carregado): {motivo}. \
                 Defina {VAR_MODELO}=/caminho/para/ggml-base.bin para executar a medição."
            );
            return;
        }
    };
    let binario_sttd = match localizar_binario_sttd() {
        Ok(caminho) => caminho,
        Err(motivo) => panic!("harness do teste de RSS com STT indisponível: {motivo}"),
    };

    println!(
        "modelo STT: {} | binário STT: {} | janela {janela:?} | intervalo {intervalo:?}",
        modelo.display(),
        binario_sttd.display()
    );

    let mut par = ParMedido::iniciar(&binario_sttd, &modelo);
    aguardar_prontidao_nucleo(&mut par);

    // O handshake PRONTO só é emitido depois que o modelo Whisper foi carregado: é o
    // sinal exato de que o STT está "carregado" para fins do Requisito 14.3.
    let pronto = aguardar_resposta(
        &par.respostas,
        LIMITE_PRONTO_STT,
        "handshake PRONTO do STT",
        &par.logs(),
    );
    assert_eq!(
        pronto,
        RespostaSttd::Pronto,
        "a primeira resposta do STT deve ser o handshake de modelo carregado.\n{}",
        par.logs()
    );

    // Comando_Voz sintético de ponta a ponta pelo protocolo real do `ciclops-sttd`:
    // confirma que o modelo carregado de fato responde antes de medir a memória.
    let audio = audio_comando_voz_sintetico();
    {
        let stdin_sttd = par
            .sttd
            .stdin
            .as_mut()
            .expect("stdin do ciclops-sttd não foi canalizado");
        escrever_quadro(stdin_sttd, &audio).expect("falha ao enviar Comando_Voz sintético ao STT");
    }
    let resposta = aguardar_resposta(
        &par.respostas,
        LIMITE_TRANSCRICAO,
        "resposta à transcrição do Comando_Voz sintético",
        &par.logs(),
    );
    println!("Comando_Voz sintético transcrito pelo STT: {resposta:?}");

    let pid_nucleo = par.nucleo.id();
    let pid_stt = par.sttd.id();

    let inicio = Instant::now();
    let limite = inicio + janela;
    // Cada amostra: (soma, RSS do ciclops-core, RSS do ciclops-sttd), todas em KiB.
    let mut amostras: Vec<(u64, u64, u64)> = Vec::new();
    let mut indice = 0u64;

    loop {
        // `try_wait` exige `&mut Child`; consulta os dois antes de montar a mensagem para
        // não misturar empréstimo mutável dos filhos com a leitura dos logs.
        let status_nucleo = par
            .nucleo
            .try_wait()
            .expect("falha ao consultar ciclops-core");
        let status_stt = par
            .sttd
            .try_wait()
            .expect("falha ao consultar ciclops-sttd");
        if let Some(status) = status_nucleo {
            panic!(
                "ciclops-core (pid {pid_nucleo}) terminou durante a medição após {:?} (status {status}).\n{}",
                inicio.elapsed(),
                par.logs()
            );
        }
        if let Some(status) = status_stt {
            panic!(
                "ciclops-sttd (pid {pid_stt}) terminou durante a medição após {:?} (status {status}).\n{}",
                inicio.elapsed(),
                par.logs()
            );
        }

        // Mede os DOIS PIDs filhos no mesmo instante — a soma é o metric do Req 14.3.
        let rss_nucleo = ler_rss_kib(pid_nucleo).unwrap_or_else(|erro| {
            panic!(
                "falha ao ler VmRSS do ciclops-core (pid {pid_nucleo}) via /proc: {erro}.\n{}",
                par.logs()
            )
        });
        let rss_stt = ler_rss_kib(pid_stt).unwrap_or_else(|erro| {
            panic!(
                "falha ao ler VmRSS do ciclops-sttd (pid {pid_stt}) via /proc: {erro}.\n{}",
                par.logs()
            )
        });
        let total_kib = rss_nucleo + rss_stt;
        let total_mib = total_kib as f64 / 1024.0;
        let decorrido = inicio.elapsed();
        println!(
            "amostra #{} em {:.1}s: soma {total_kib} KiB ({total_mib:.2} MiB) = \
             ciclops-core {rss_nucleo} KiB + ciclops-sttd {rss_stt} KiB; teto 1536 MiB",
            amostras.len() + 1,
            decorrido.as_secs_f64()
        );

        // Falha explícita: teto (1536 MiB / 1572864 KiB), valor medido e repartição.
        assert!(
            total_kib <= TETO_RSS_KIB,
            "RSS total com STT carregado excedeu o teto de 1536 MiB ({TETO_RSS_KIB} KiB) \
             na amostra #{} aos {:.1}s: medido {total_kib} KiB ({total_mib:.2} MiB) = \
             ciclops-core (pid {pid_nucleo}) {rss_nucleo} KiB + \
             ciclops-sttd (pid {pid_stt}) {rss_stt} KiB. \
             Janela {janela:?}, intervalo {intervalo:?}. \
             (Requisito 14.3 / P10; design seção 10, soma dos dois processos).\n{}",
            amostras.len() + 1,
            decorrido.as_secs_f64(),
            par.logs()
        );
        amostras.push((total_kib, rss_nucleo, rss_stt));

        if Instant::now() >= limite {
            break;
        }

        indice += 1;
        let alvo =
            inicio + Duration::from_secs(intervalo_segundos.saturating_mul(indice)).min(janela);
        let agora = Instant::now();
        if alvo > agora {
            thread::sleep(alvo - agora);
        }
    }

    let (pico, pico_nucleo, pico_stt) = amostras
        .iter()
        .copied()
        .max_by_key(|amostra| amostra.0)
        .expect("nenhuma amostra coletada");
    println!(
        "concluído: {} amostras contínuas em {:?}; pico da SOMA {pico} KiB ({:.2} MiB) \
         = ciclops-core {pico_nucleo} KiB + ciclops-sttd {pico_stt} KiB — dentro do teto de 1536 MiB",
        amostras.len(),
        inicio.elapsed(),
        pico as f64 / 1024.0
    );
}

#[cfg(test)]
mod testes_configuracao {
    use super::{audio_comando_voz_sintetico, interpretar_segundos};

    #[test]
    fn padrao_e_usado_quando_variavel_ausente() {
        assert_eq!(interpretar_segundos("VAR", None, 600).unwrap(), 600);
    }

    #[test]
    fn valor_valido_e_aceito_com_espacos() {
        assert_eq!(interpretar_segundos("VAR", Some(" 60 "), 600).unwrap(), 60);
    }

    #[test]
    fn valores_invalidos_sao_rejeitados() {
        for valor in ["0", "abc", "-5", "1.5", ""] {
            assert!(
                interpretar_segundos("VAR", Some(valor), 600).is_err(),
                "valor {valor:?} deveria ser rejeitado"
            );
        }
    }

    #[test]
    fn comando_sintetico_e_pcm16_mono_a_16khz_de_um_segundo() {
        let audio = audio_comando_voz_sintetico();
        assert_eq!(audio.len(), 16_000 * 2, "1 s de PCM16 mono a 16 kHz");
        assert_ne!(
            audio,
            vec![0u8; audio.len()],
            "o tom sintético não é silêncio"
        );
    }
}
