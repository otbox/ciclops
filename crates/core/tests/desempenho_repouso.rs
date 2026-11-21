//! Teste de desempenho do Requisito 14.1 (P8): RSS do Núcleo em repouso, sem voz.
//!
//! Design: seção 10, linha "RSS do Núcleo em repouso, sem voz" (≤ 25 MiB), e seção 10.1
//! (harness de leitura direta de `/proc`, sem rede, nesta máquina de referência — P17).
//!
//! O teste **inicia o binário real `ciclops-core`** num diretório de dados/runtime isolado
//! (variáveis `XDG_DATA_HOME`/`XDG_RUNTIME_DIR` apontando para um diretório temporário),
//! portanto não há Serviços_Monitorados cadastrados, nem modelo de wake word, nem processo
//! de STT: é exatamente a condição "em repouso, sem voz" do Requisito 14.1. O RSS medido é
//! o do **processo filho** (PID devolvido por `Command::spawn`), nunca o do próprio processo
//! de teste. A leitura usa [`ciclops_medicao_proc::ler_rss_kib`], que lê `VmRSS` de
//! `/proc/<pid>/status` — nenhuma crate de profiling e nenhum `ps`/`top`.
//!
//! Amostra a cada 30 segundos durante 10 minutos contínuos (P16) e falha se **qualquer**
//! amostra exceder 25 MiB, com mensagem contendo o teto, o valor medido e o instante.
//!
//! # Janela configurável (apenas para smoke-test)
//!
//! O padrão é o exigido pelo design: janela de 600 s (10 min) e intervalo de 30 s. Para
//! validar o harness sem esperar 10 minutos, os env_vars abaixo encurtam a execução **sem
//! alterar o padrão**:
//!
//! - `CICLOPS_TESTE_RSS_SEGUNDOS=<n>` — duração total da janela (padrão 600);
//! - `CICLOPS_TESTE_RSS_INTERVALO_SEGUNDOS=<n>` — intervalo entre amostras (padrão 30).
//!
//! Exemplo: `CICLOPS_TESTE_RSS_SEGUNDOS=60 CICLOPS_TESTE_RSS_INTERVALO_SEGUNDOS=10 cargo test -p ciclops-core --test desempenho_repouso`.
//!
//! # Execução: fora da suíte padrão
//!
//! Por medir 10 minutos contínuos de RSS real, o teste longo é marcado com `#[ignore]` e
//! **não** roda no `cargo test --workspace` do dia a dia. A janela e o intervalo padrão
//! continuam sendo, respectivamente, 600 s e 30 s — o `#[ignore]` apenas o tira da suíte
//! padrão, sem encurtar ou aproximar a medição.
//!
//! Um único comando roda toda a suíte de desempenho (sem acesso de rede), incluindo os
//! testes ignorados:
//!
//! ```text
//! scripts/suite_desempenho.sh
//! ```
//!
//! Para um smoke test curto, exporte as variáveis acima antes de chamá-lo:
//!
//! ```text
//! CICLOPS_TESTE_RSS_SEGUNDOS=30 CICLOPS_TESTE_RSS_INTERVALO_SEGUNDOS=10 scripts/suite_desempenho.sh
//! ```

use ciclops_core::ipc::servidor::caminho_socket_em;
use ciclops_medicao_proc::ler_rss_kib;
use std::fs::{self, File};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Teto de RSS do Núcleo em repouso, sem voz (P8, design seção 10): 25 MiB = 25 * 1024 KiB.
const TETO_RSS_KIB: u64 = 25 * 1024;

/// Janela padrão de medição contínua (P16, design seção 10.1): 10 minutos = 600 segundos.
const JANELA_PADRAO_SEGUNDOS: u64 = 10 * 60;

/// Intervalo padrão entre amostras de RSS (design seção 10.1): 30 segundos.
const INTERVALO_PADRAO_SEGUNDOS: u64 = 30;

/// Nome da variável que encurta a janela total (somente smoke-test; padrão permanece 600 s).
const VAR_JANELA_SEGUNDOS: &str = "CICLOPS_TESTE_RSS_SEGUNDOS";

/// Nome da variável que altera o intervalo entre amostras (padrão permanece 30 s).
const VAR_INTERVALO_SEGUNDOS: &str = "CICLOPS_TESTE_RSS_INTERVALO_SEGUNDOS";

/// Tempo máximo esperado para o Núcleo abrir o socket IPC do bootstrap.
const LIMITE_PRONTIDAO: Duration = Duration::from_secs(60);

/// Interpreta uma variável de ambiente de duração em segundos, com validação.
///
/// Separada da leitura de `std::env` para poder ser testada sem mutar o ambiente do processo.
fn interpretar_segundos(
    nome: &str,
    valor: Option<&str>,
    padrao: u64,
) -> Result<u64, String> {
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
    .unwrap_or_else(|erro| panic!("configuração inválida do teste de RSS: {erro}"));

    let intervalo_segundos = interpretar_segundos(
        VAR_INTERVALO_SEGUNDOS,
        std::env::var(VAR_INTERVALO_SEGUNDOS).ok().as_deref(),
        INTERVALO_PADRAO_SEGUNDOS,
    )
    .unwrap_or_else(|erro| panic!("configuração inválida do teste de RSS: {erro}"));

    (
        Duration::from_secs(janela_segundos),
        Duration::from_secs(intervalo_segundos),
    )
}

/// Guarda o processo real do Núcleo e o diretório temporário usado para isolá-lo.
///
/// O `Drop` encerra o processo (mesmo em caso de falha/pânico no teste) e remove o diretório
/// temporário, para que execuções repetidas não deixem um `ciclops-core` órfão nem compartilhem
/// banco/socket com a máquina de referência.
struct NucleoMedido {
    processo: Child,
    diretorio: PathBuf,
    arquivo_stdout: PathBuf,
    arquivo_stderr: PathBuf,
}

impl NucleoMedido {
    /// Inicia o binário real com `XDG_DATA_HOME`/`XDG_RUNTIME_DIR` isolados.
    fn iniciar() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("relógio do sistema anterior a UNIX_EPOCH")
            .as_nanos();
        let diretorio = std::env::temp_dir().join(format!(
            "ciclops-teste-rss-{}-{nanos}",
            std::process::id()
        ));
        let dados = diretorio.join("dados");
        let runtime = diretorio.join("runtime");
        fs::create_dir_all(&dados).expect("falha ao criar diretório de dados isolado");
        fs::create_dir_all(&runtime).expect("falha ao criar diretório de runtime isolado");

        let arquivo_stdout = diretorio.join("stdout.log");
        let arquivo_stderr = diretorio.join("stderr.log");
        let stdout = File::create(&arquivo_stdout).expect("falha ao criar arquivo de stdout");
        let stderr = File::create(&arquivo_stderr).expect("falha ao criar arquivo de stderr");

        let processo = Command::new(env!("CARGO_BIN_EXE_ciclops-core"))
            .env("XDG_DATA_HOME", &dados)
            .env("XDG_RUNTIME_DIR", &runtime)
            .stdout(Stdio::from(stdout))
            .stderr(Stdio::from(stderr))
            .spawn()
            .expect("falha ao iniciar o binário real ciclops-core");

        Self {
            processo,
            diretorio,
            arquivo_stdout,
            arquivo_stderr,
        }
    }

    /// Caminho do socket IPC dentro do diretório de runtime isolado.
    fn socket(&self) -> PathBuf {
        caminho_socket_em(self.diretorio.join("runtime"))
    }

    /// Últimas linhas dos logs do Núcleo, para incluir em mensagens de falha.
    fn logs(&self) -> String {
        let mut saida = String::new();
        for (rotulo, caminho) in [
            ("stdout", &self.arquivo_stdout),
            ("stderr", &self.arquivo_stderr),
        ] {
            match fs::read_to_string(caminho) {
                Ok(conteudo) => {
                    let linhas: Vec<&str> = conteudo.lines().collect();
                    let inicio = linhas.len().saturating_sub(30);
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

impl Drop for NucleoMedido {
    fn drop(&mut self) {
        // SIGKILL + wait: devolução determinística de memória e nenhum processo zumbi/órfão.
        let _ = self.processo.kill();
        let _ = self.processo.wait();
        let _ = fs::remove_dir_all(&self.diretorio);
    }
}

/// Espera o bootstrap terminar (socket IPC criado), falhando com logs se o Núcleo sair antes.
fn aguardar_prontidao(nucleo: &mut NucleoMedido) {
    let socket = nucleo.socket();
    let inicio = Instant::now();
    loop {
        if let Some(status) = nucleo
            .processo
            .try_wait()
            .expect("falha ao consultar o estado do processo ciclops-core")
        {
            panic!(
                "ciclops-core (pid {}) terminou antes de completar o bootstrap (status {status}).\n{}",
                nucleo.processo.id(),
                nucleo.logs()
            );
        }
        if socket.exists() {
            return;
        }
        assert!(
            inicio.elapsed() < LIMITE_PRONTIDAO,
            "ciclops-core (pid {}) não criou o socket IPC em {:?}.\n{}",
            nucleo.processo.id(),
            LIMITE_PRONTIDAO,
            nucleo.logs()
        );
        thread::sleep(Duration::from_millis(100));
    }
}

#[test]
#[ignore = "mede 10 minutos de RSS real — rode com a suíte de desempenho: scripts/suite_desempenho.sh"]
fn rss_em_repouso_sem_voz_nao_excede_25_mib_por_10_minutos() {
    let (janela, intervalo) = configuracao();
    let intervalo_segundos = intervalo.as_secs();

    // "sem voz": nenhum wake word carregado e nenhum STT — o Núcleo real é iniciado com o
    // banco vazio do diretório isolado e nenhum Comando_Voz é enviado pelo teste.
    let mut nucleo = NucleoMedido::iniciar();
    aguardar_prontidao(&mut nucleo);
    let pid = nucleo.processo.id();

    let inicio = Instant::now();
    let limite = inicio + janela;
    let mut amostras: Vec<u64> = Vec::new();
    let mut indice = 0u64;

    loop {
        if let Some(status) = nucleo
            .processo
            .try_wait()
            .expect("falha ao consultar o estado do processo ciclops-core")
        {
            panic!(
                "ciclops-core (pid {pid}) terminou durante a janela de medição após {:?} (status {status}).\n{}",
                inicio.elapsed(),
                nucleo.logs()
            );
        }

        // Mede o PID do processo filho (o Núcleo real), não o PID deste teste.
        let rss_kib = ler_rss_kib(pid).unwrap_or_else(|erro| {
            panic!(
                "falha ao ler VmRSS do ciclops-core (pid {pid}) via /proc: {erro}.\n{}",
                nucleo.logs()
            )
        });
        let decorrido = inicio.elapsed();
        let mib = rss_kib as f64 / 1024.0;
        println!(
            "amostra #{} em {:.1}s: {rss_kib} KiB ({mib:.2} MiB); teto 25 MiB",
            amostras.len() + 1,
            decorrido.as_secs_f64()
        );

        // Falha explícita: diz o teto (25 MiB / 25600 KiB), o valor medido e quando ocorreu.
        assert!(
            rss_kib <= TETO_RSS_KIB,
            "RSS do ciclops-core (pid {pid}) excedeu o teto de 25 MiB ({TETO_RSS_KIB} KiB) \
             na amostra #{} aos {:.1}s: {rss_kib} KiB ({mib:.2} MiB). \
             Janela {:?}, intervalo {:?}. (Requisito 14.1 / P8; design seção 10.)\n{}",
            amostras.len() + 1,
            decorrido.as_secs_f64(),
            janela,
            intervalo,
            nucleo.logs()
        );
        amostras.push(rss_kib);

        if Instant::now() >= limite {
            break;
        }

        indice += 1;
        // Próxima amostra em `indice * intervalo`, limitada ao fim da janela.
        let alvo = inicio
            + Duration::from_secs(intervalo_segundos.saturating_mul(indice)).min(janela);
        let agora = Instant::now();
        if alvo > agora {
            thread::sleep(alvo - agora);
        }
    }

    let pico_kib = amostras.iter().copied().max().expect("nenhuma amostra coletada");
    println!(
        "concluído: {} amostras contínuas em {:?}; pico {pico_kib} KiB ({:.2} MiB) \
         — dentro do teto de 25 MiB",
        amostras.len(),
        inicio.elapsed(),
        pico_kib as f64 / 1024.0
    );
}

#[cfg(test)]
mod testes_configuracao {
    use super::{interpretar_segundos, INTERVALO_PADRAO_SEGUNDOS, JANELA_PADRAO_SEGUNDOS};

    #[test]
    fn constantes_de_padrao_seguem_o_design() {
        // P16 / design seção 10.1: 10 min de janela e 30 s de amostragem — não encurtar.
        assert_eq!(JANELA_PADRAO_SEGUNDOS, 10 * 60);
        assert_eq!(INTERVALO_PADRAO_SEGUNDOS, 30);
    }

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
}
