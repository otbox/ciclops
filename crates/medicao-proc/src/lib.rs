//! Harness de medição de consumo de memória (RSS) e CPU de processos Linux.
//!
//! Este módulo é infraestrutura de **teste**, não código de produção. Ele existe para que
//! a suíte do Requisito 14 (design, seção 10.1) possa medir os processos reais
//! `ciclops-core` e `ciclops-sttd` sem nenhuma crate de profiling e sem invocar binários
//! externos (`ps`, `top`, etc.): lê diretamente de `/proc/<pid>/status` (campo `VmRSS`) e
//! de `/proc/<pid>/stat` (campos `utime` + `stime`, convertidos de ticks por
//! `sysconf(_SC_CLK_TCK)`).
//!
//! Toda função que toca `/proc` retorna [`Result`]: um processo que desapareceu (PID
//! inexistente), uma entrada ilegível ou um conteúdo inesperado são erros tratáveis,
//! nunca `panic`. Nenhuma função assume que o PID continua vivo além da leitura.

use std::fmt;
use std::fs;
use std::io;
use std::thread;
use std::time::{Duration, Instant};

// `sysconf` é uma função da libc, sempre disponível em Linux. `_SC_CLK_TCK` tem o valor
// estável 2 em todas as bibliotecas C Linux (glibc, musl e bionic), então declaramos a
// constante aqui para não adicionar dependências ao harness.
extern "C" {
    fn sysconf(name: i32) -> i64;
}
const _SC_CLK_TCK: i32 = 2;

/// Erros possíveis ao medir um processo via `/proc`.
#[derive(Debug)]
pub enum ErroMedicao {
    /// Falha ao ler o arquivo em `/proc` (PID inexistente, permissão negada etc.).
    Leitura {
        pid: u32,
        arquivo: &'static str,
        erro: io::Error,
    },
    /// O campo esperado não estava presente no arquivo de `/proc`.
    CampoAusente {
        pid: u32,
        arquivo: &'static str,
        campo: &'static str,
    },
    /// O campo estava presente, mas com formato inesperado.
    FormatoInvalido {
        pid: u32,
        arquivo: &'static str,
        campo: &'static str,
    },
    /// A janela de tempo entre duas amostras é inválida (duração zero ou tempo voltou).
    JanelaInvalida,
    /// `sysconf(_SC_CLK_TCK)` não conseguiu informar a frequência do relógio.
    RelogioIndisponivel,
}

impl fmt::Display for ErroMedicao {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Leitura {
                pid,
                arquivo,
                erro,
            } => write!(f, "falha ao ler /proc/{pid}/{arquivo}: {erro}"),
            Self::CampoAusente {
                pid,
                arquivo,
                campo,
            } => write!(f, "campo {campo} ausente em /proc/{pid}/{arquivo}"),
            Self::FormatoInvalido {
                pid,
                arquivo,
                campo,
            } => write!(f, "campo {campo} inválido em /proc/{pid}/{arquivo}"),
            Self::JanelaInvalida => write!(f, "janela de medição inválida"),
            Self::RelogioIndisponivel => {
                write!(f, "sysconf(_SC_CLK_TCK) indisponível")
            }
        }
    }
}

impl std::error::Error for ErroMedicao {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Leitura { erro, .. } => Some(erro),
            _ => None,
        }
    }
}

/// Uma leitura instantânea do tempo de CPU acumulado pelo processo.
#[derive(Debug, Clone, Copy)]
pub struct AmostraCpu {
    /// Instante do relógio monotônico em que a leitura foi feita.
    pub instante: Instant,
    /// Soma de `utime` + `stime` (em ticks de CPU) no momento da leitura.
    pub ticks_totais: u64,
}

/// Lê o RSS (resident set size) do processo `pid`, em KiB, do campo `VmRSS` de
/// `/proc/<pid>/status`.
///
/// Retorna `Err` se o processo não existir mais, se a entrada em `/proc` estiver ilegível
/// ou se `VmRSS` estiver ausente/em formato inesperado — nunca faz `panic`.
pub fn ler_rss_kib(pid: u32) -> Result<u64, ErroMedicao> {
    let conteudo = ler_proc(pid, "status")?;
    parse_vmss_kib(pid, &conteudo)
}

/// Lê uma amostra do tempo de CPU acumulado (`utime` + `stime`, em ticks) do processo
/// `pid` a partir de `/proc/<pid>/stat`, junto com o instante da leitura.
///
/// A amostra é o insumo de [`cpu_percentual_entre`]; combine duas amostras para medir o
/// uso de CPU em uma janela, ou use [`ler_cpu_percentual`] para isso diretamente.
pub fn ler_amostra_cpu(pid: u32) -> Result<AmostraCpu, ErroMedicao> {
    let conteudo = ler_proc(pid, "stat")?;
    let ticks_totais = parse_ticks_cpu(pid, &conteudo)?;
    Ok(AmostraCpu {
        instante: Instant::now(),
        ticks_totais,
    })
}

/// Calcula o percentual de uso de CPU **entre duas amostras** do mesmo processo.
///
/// O resultado é `(delta_de_ticks / _SC_CLK_TCK) / delta_de_tempo * 100`, ou seja, o
/// percentual de **um único núcleo lógico** (100% = um núcleo inteiramente ocupado);
/// processos com várias threads podem ultrapassar 100%. As amostras devem vir do mesmo
/// PID — se o processo morreu e o PID foi reaproveitado, os ticks podem ter diminuído e
/// a diferença é saturada em zero para evitar subtração com underflow.
///
/// Retorna [`ErroMedicao::JanelaInvalida`] se o tempo entre as amostras for zero (ou se
/// o relógio, impossivelmente, tiver voltado).
pub fn cpu_percentual_entre(
    inicio: &AmostraCpu,
    fim: &AmostraCpu,
) -> Result<f64, ErroMedicao> {
    let janela = fim
        .instante
        .checked_duration_since(inicio.instante)
        .filter(|d| !d.is_zero())
        .ok_or(ErroMedicao::JanelaInvalida)?;

    let ticks = fim.ticks_totais.saturating_sub(inicio.ticks_totais);
    let segundos_cpu = ticks as f64 / ticks_por_segundo()?;
    Ok(segundos_cpu / janela.as_secs_f64() * 100.0)
}

/// Mede o percentual de uso de CPU do processo `pid` ao longo de uma janela de tempo.
///
/// O que é medido, exatamente: uma primeira amostra de `utime`+`stime` é lida em
/// `/proc/<pid>/stat`; a função aguarda `janela`; uma segunda amostra é lida; o resultado
/// é o percentual de um núcleo calculado por [`cpu_percentual_entre`] sobre **essa janela
/// entre as duas amostras** (não é um valor instantâneo, nem uma média desde o início do
/// processo). A chamada é bloqueante pelo tempo da janela.
///
/// Retorna `Err` se o processo desaparecer entre as duas amostras ou se a janela for
/// inválida — nunca faz `panic`.
pub fn ler_cpu_percentual(pid: u32, janela: Duration) -> Result<f64, ErroMedicao> {
    let inicio = ler_amostra_cpu(pid)?;
    thread::sleep(janela);
    let fim = ler_amostra_cpu(pid)?;
    cpu_percentual_entre(&inicio, &fim)
}

// ---------------------------------------------------------------------------
// Auxiliares privados
// ---------------------------------------------------------------------------

/// Lê um arquivo textual de `/proc/<pid>/` tratando qualquer falha como erro recuperável.
fn ler_proc(pid: u32, arquivo: &'static str) -> Result<String, ErroMedicao> {
    let caminho = format!("/proc/{pid}/{arquivo}");
    fs::read_to_string(&caminho).map_err(|erro| ErroMedicao::Leitura {
        pid,
        arquivo,
        erro,
    })
}

/// Extrai o valor numérico de `VmRSS` (em kB) do conteúdo de `/proc/<pid>/status`.
fn parse_vmss_kib(pid: u32, conteudo: &str) -> Result<u64, ErroMedicao> {
    let linha = conteudo
        .lines()
        .find_map(|linha| linha.strip_prefix("VmRSS:"))
        .ok_or(ErroMedicao::CampoAusente {
            pid,
            arquivo: "status",
            campo: "VmRSS",
        })?;

    let mut campos = linha.split_whitespace();
    let valor = campos.next().ok_or(ErroMedicao::FormatoInvalido {
        pid,
        arquivo: "status",
        campo: "VmRSS",
    })?;
    let unidade = campos.next().ok_or(ErroMedicao::FormatoInvalido {
        pid,
        arquivo: "status",
        campo: "VmRSS",
    })?;
    if unidade != "kB" {
        return Err(ErroMedicao::FormatoInvalido {
            pid,
            arquivo: "status",
            campo: "VmRSS",
        });
    }

    valor.parse::<u64>().map_err(|_| ErroMedicao::FormatoInvalido {
        pid,
        arquivo: "status",
        campo: "VmRSS",
    })
}

/// Extrai `utime` + `stime` (campos 14 e 15, em ticks) do conteúdo de `/proc/<pid>/stat`.
///
/// O campo `comm` (segundo campo) é colocado entre parênteses e pode conter espaços e
/// até parênteses, então o parser começa depois do último `)` da linha: todos os campos
/// posteriores a `comm` são numerais ou um único caractere e não contêm `)`.
fn parse_ticks_cpu(pid: u32, conteudo: &str) -> Result<u64, ErroMedicao> {
    let depois_comm = conteudo.rfind(')').map(|i| &conteudo[i + 1..]).ok_or(
        ErroMedicao::FormatoInvalido {
            pid,
            arquivo: "stat",
            campo: "comm",
        },
    )?;

    // Depois de `comm` vem o campo 3 (state); utime é o campo 14 e stime o 15.
    let campos: Vec<&str> = depois_comm.split_whitespace().collect();
    let utime = campos.get(11).ok_or(ErroMedicao::CampoAusente {
        pid,
        arquivo: "stat",
        campo: "utime",
    })?;
    let stime = campos.get(12).ok_or(ErroMedicao::CampoAusente {
        pid,
        arquivo: "stat",
        campo: "stime",
    })?;

    let utime = utime
        .parse::<u64>()
        .map_err(|_| ErroMedicao::FormatoInvalido {
            pid,
            arquivo: "stat",
            campo: "utime",
        })?;
    let stime = stime
        .parse::<u64>()
        .map_err(|_| ErroMedicao::FormatoInvalido {
            pid,
            arquivo: "stat",
            campo: "stime",
        })?;

    Ok(utime + stime)
}

/// Frequência do relógio do kernel em ticks por segundo, via `sysconf(_SC_CLK_TCK)`.
fn ticks_por_segundo() -> Result<f64, ErroMedicao> {
    let ticks = unsafe { sysconf(_SC_CLK_TCK) };
    if ticks <= 0 {
        return Err(ErroMedicao::RelogioIndisponivel);
    }
    Ok(ticks as f64)
}

#[cfg(test)]
mod testes {
    use super::*;

    /// Um PID que não pode existir em nenhuma máquina Linux (máximo de u32).
    const PID_INEXISTENTE: u32 = u32::MAX;

    #[test]
    fn ler_rss_kib_do_proprio_processo_retorna_valor_positivo() {
        let pid = std::process::id();
        let rss = ler_rss_kib(pid).expect("não foi possível ler o RSS do próprio processo");
        assert!(
            rss > 0,
            "o processo de teste deveria ter RSS positivo, mas VmRSS = {rss} kB"
        );
    }

    #[test]
    fn ler_rss_kib_com_pid_inexistente_retorna_erro_sem_panico() {
        let erro = ler_rss_kib(PID_INEXISTENTE).expect_err("PID inexistente deveria dar erro");
        assert!(
            matches!(erro, ErroMedicao::Leitura { pid, .. } if pid == PID_INEXISTENTE),
            "erro inesperado: {erro}"
        );
    }

    #[test]
    fn ler_amostra_cpu_do_proprio_processo_retorna_ticks() {
        let pid = std::process::id();
        let amostra =
            ler_amostra_cpu(pid).expect("não foi possível ler a amostra de CPU do próprio processo");
        // Basta que a leitura tenha acontecido: o valor absoluto é desde o início do processo.
        let _ = amostra.ticks_totais;
    }

    #[test]
    fn ler_cpu_percentual_do_proprio_processo_com_carga_detecta_cpu() {
        let pid = std::process::id();
        let janela = Duration::from_millis(300);

        // Gera carga durante mais tempo que a janela para que a medição a capture.
        let carga = thread::spawn(|| {
            let ate = Instant::now() + Duration::from_millis(600);
            let mut acumulador: u64 = 0;
            while Instant::now() < ate {
                acumulador = acumulador.wrapping_mul(6364136223846793005).wrapping_add(1);
            }
            std::hint::black_box(acumulador);
        });

        let percentual =
            ler_cpu_percentual(pid, janela).expect("não foi possível medir a CPU do próprio processo");
        carga.join().expect("a thread de carga falhou");

        assert!(
            percentual.is_finite() && percentual > 0.0,
            "com carga própria a CPU medida deveria ser maior que zero, veio {percentual}%"
        );
    }

    #[test]
    fn ler_cpu_percentual_com_pid_inexistente_retorna_erro_sem_panico() {
        let erro = ler_cpu_percentual(PID_INEXISTENTE, Duration::from_millis(10))
            .expect_err("PID inexistente deveria dar erro");
        assert!(
            matches!(erro, ErroMedicao::Leitura { pid, .. } if pid == PID_INEXISTENTE),
            "erro inesperado: {erro}"
        );
    }

    #[test]
    fn cpu_percentual_entre_rejeita_janela_zero() {
        let agora = Instant::now();
        let amostra = AmostraCpu {
            instante: agora,
            ticks_totais: 10,
        };
        assert!(matches!(
            cpu_percentual_entre(&amostra, &amostra),
            Err(ErroMedicao::JanelaInvalida)
        ));
    }

    #[test]
    fn cpu_percentual_entre_calcula_percentual_de_um_nucleo() {
        // 20 ticks em 200 ms, com CLK_TCK = 100, dá 0,2 s de CPU em 0,2 s de janela.
        // O teste usa a frequência real da máquina para ser portátil.
        let ticks_por_seg = ticks_por_segundo().expect("sysconf(_SC_CLK_TCK) deveria funcionar");
        let inicio = AmostraCpu {
            instante: Instant::now(),
            ticks_totais: 0,
        };
        let fim = AmostraCpu {
            instante: inicio.instante + Duration::from_millis(200),
            ticks_totais: (ticks_por_seg * 0.2) as u64,
        };
        let percentual = cpu_percentual_entre(&inicio, &fim).expect("cálculo falhou");
        assert!(
            (percentual - 100.0).abs() < 5.0,
            "esperado ~100% de um núcleo, veio {percentual}%"
        );
    }

    #[test]
    fn cpu_percentual_entre_satura_ticks_quando_pid_e_reaproveitado() {
        let inicio = AmostraCpu {
            instante: Instant::now(),
            ticks_totais: 500,
        };
        let fim = AmostraCpu {
            instante: inicio.instante + Duration::from_millis(100),
            ticks_totais: 100,
        };
        assert_eq!(
            cpu_percentual_entre(&inicio, &fim).expect("cálculo falhou"),
            0.0
        );
    }

    #[test]
    fn parse_vmss_kib_aceita_formato_real_e_rejeita_formato_invalido() {
        let status = "Name:\tcore\nVmRSS:\t  12345 kB\nThreads:\t3\n";
        assert_eq!(parse_vmss_kib(7, status).expect("parser falhou"), 12_345);

        assert!(matches!(
            parse_vmss_kib(7, "Name:\tcore\n"),
            Err(ErroMedicao::CampoAusente { campo: "VmRSS", .. })
        ));
        assert!(matches!(
            parse_vmss_kib(7, "VmRSS:\t12345 MB\n"),
            Err(ErroMedicao::FormatoInvalido { campo: "VmRSS", .. })
        ));
        assert!(matches!(
            parse_vmss_kib(7, "VmRSS:\tabc kB\n"),
            Err(ErroMedicao::FormatoInvalido { campo: "VmRSS", .. })
        ));
    }

    #[test]
    fn parse_ticks_cpu_lida_com_comm_contendo_espacos_e_parenteses() {
        // O campo comm é "(meu (prog) com espaço)"; utime=120, stime=30.
        let stat = "123 (meu (prog) com espaço) S 1 2 3 4 5 0 0 0 0 0 120 30 0 0 0";
        assert_eq!(parse_ticks_cpu(123, stat).expect("parser falhou"), 150);
    }
}
