//! Teste de desempenho do Requisito 14.5 (P12): latência de abertura da
//! Janela_Escuta p95 ≤ 300 ms após o fim do áudio da Palavra_Chave.
//!
//! Design: seção 10, linha "Latência de abertura da Janela_Escuta" (≤ 300 ms,
//! p95), e seção 6.4. A abertura ocorre por **redirecionamento do mesmo fluxo de
//! quadros já em captura**, no mesmo processo: não há segundo stream `cpal`, nem
//! round-trip de IPC/D-Bus no caminho crítico. O que se mede aqui é exatamente o
//! intervalo entre a detecção e essa abertura, gravado pelo [`Instant`] interno
//! da tarefa 6.5 em `RegistroLatencia` (`JanelaEscuta::abrir`).
//!
//! O teste usa a costura real da tarefa 6.5: `JanelaEscuta::detectar()` envia um
//! `EventoDeteccao` pelo canal de detecções, o supervisor processa o evento e
//! `abrir()` registra a duração. Não há microfone nem motor de wake word reais —
//! apenas o gatilho sintético na mesma costura que o detector concreto usará
//! (tarefa 6.4). As durações lidas são as do histórico interno da Janela_Escuta,
//! nunca um tempo computado pelo próprio teste em torno do `await`.
//!
//! # Amostras e smoke-test
//!
//! O padrão é **N = 100 detecções** (design: "N suficiente para um p95 estável,
//! ex.: ≥ 100"). Para validar o harness sem gerar 100 eventos, a variável
//! `CICLOPS_TESTE_LATENCIA_DETECCOES=<n>` reduz N **sem alterar o padrão**:
//!
//! ```text
//! CICLOPS_TESTE_LATENCIA_DETECCOES=10 cargo test -p ciclops-core --test desempenho_latencia_wakeword
//! ```
//!
//! # Método do percentil
//!
//! Nearest-rank (sem interpolação): com N durações ordenadas de forma crescente,
//! `posto = ceil(0,95 * N)` e `p95 = amostra[posto - 1]` (índice base 0). É o
//! percentil empírico exato, determinístico e reproduzível. Para N = 100 o
//! posto é 95: as cinco maiores amostras ficam **fora** do cálculo, de modo que
//! um único outlier (ou até cinco) não altera o valor do p95 nem muda o veredito
//! silenciosamente. O máximo também é impresso para qualquer outlier restar
//! visível na saída do teste.

use ciclops_core::voz::{JanelaEscuta, QuadroAudio};
use std::time::Duration;
use tokio::sync::mpsc;

/// Teto do p95 de latência detecção → abertura (Req 14.5 / P12, design seção 10).
const TETO_P95: Duration = Duration::from_millis(300);

/// Número padrão de detecções sintéticas (design: "N suficiente para um p95 estável, ex.: ≥ 100").
const AMOSTRAS_PADRAO: usize = 100;

/// Variável de ambiente que reduz N apenas para smoke-test (padrão permanece 100).
const VAR_AMOSTRAS: &str = "CICLOPS_TESTE_LATENCIA_DETECCOES";

/// Interpreta a quantidade de amostras de forma validada.
///
/// Separada de `std::env` para poder ser testada sem mutar o ambiente do processo.
fn interpretar_quantidade(nome: &str, valor: Option<&str>, padrao: usize) -> Result<usize, String> {
    match valor {
        None => Ok(padrao),
        Some(texto) => {
            let numero = texto
                .trim()
                .parse::<usize>()
                .map_err(|_| format!("{nome} deve ser um inteiro positivo, veio {texto:?}"))?;
            if numero == 0 {
                return Err(format!("{nome} deve ser maior que zero, veio 0"));
            }
            Ok(numero)
        }
    }
}

/// Lê a configuração de N, com mensagem clara se o valor estiver inválido.
fn configurar_quantidade() -> usize {
    interpretar_quantidade(
        VAR_AMOSTRAS,
        std::env::var(VAR_AMOSTRAS).ok().as_deref(),
        AMOSTRAS_PADRAO,
    )
    .unwrap_or_else(|erro| panic!("configuração inválida do teste de latência: {erro}"))
}

/// Percentil 95 pelo método nearest-rank (sem interpolação).
///
/// `posto = ceil(0,95 * N)`; a resposta é a amostra de ordem `posto` (índice
/// `posto - 1`) na lista ordenada. A ordenação é feita sobre uma cópia, sem
/// mutar a entrada.
fn percentil_95(duracoes: &[Duration]) -> Duration {
    assert!(!duracoes.is_empty(), "não é possível calcular p95 sem amostras");
    let mut ordenadas: Vec<Duration> = duracoes.to_vec();
    ordenadas.sort_unstable();
    let posto = (ordenadas.len() * 95).div_ceil(100);
    ordenadas[posto - 1]
}

#[tokio::test(flavor = "current_thread")]
async fn latencia_p95_da_janela_escuta_nao_excede_300_ms() {
    let quantidade = configurar_quantidade();

    // Canal sintético de quadros mantém o supervisor vivo sem exigir hardware de
    // áudio. Nenhum quadro é enviado: a latência medida é só detecção → abertura,
    // que é o caminho crítico do Requisito 14.5.
    let (_quadros, receptor) = mpsc::channel::<QuadroAudio>(1);
    let janela = JanelaEscuta::nova(receptor);

    // Dispara N detecções na costura real da tarefa 6.5. Cada `detectar()` aguarda
    // a confirmação de que `abrir()` registrou o instante interno.
    let mut devolvidas = Vec::with_capacity(quantidade);
    for indice in 0..quantidade {
        let registro = janela.detectar().await;
        assert_eq!(
            janela.registros_latencia().len(),
            indice + 1,
            "a detecção sintética #{} não gravou o registro interno da tarefa 6.5; \
             a medição não está cobrindo o caminho real detecção → abertura",
            indice + 1
        );
        devolvidas.push(registro.duracao);
    }

    // O histórico interno da Janela_Escuta é a fonte da verdade (Req 14.5).
    // Comparar com o devolvido por `detectar()` impede medir um valor fabricado
    // pelo teste (p.ex. o fallback de duração zero se o supervisor tiver morrido).
    let registradas = janela.duracoes_latencia();
    assert_eq!(
        registradas.len(),
        quantidade,
        "esperados {} registros internos de latência, obtidos {}; \
         o supervisor pode ter encerrado antes de todas as detecções",
        quantidade,
        registradas.len()
    );
    assert_eq!(
        devolvidas, registradas,
        "as durações devolvidas por detectar() divergiram dos registros internos"
    );

    let p95 = percentil_95(&registradas);
    let maximo = registradas.iter().copied().max().expect("amostras não vazias");
    println!(
        "latência detecção → Janela_Escuta: N={quantidade}, p95={:?} ({:.3} ms), \
         máximo={:?} ({:.3} ms), teto={TETO_P95:?}",
        p95,
        p95.as_secs_f64() * 1000.0,
        maximo,
        maximo.as_secs_f64() * 1000.0
    );

    assert!(
        p95 <= TETO_P95,
        "latência p95 da Janela_Escuta (Req 14.5 / P12) excedeu o teto de 300 ms: \
         p95 medido {:?} ({:.3} ms) em {} amostras (máximo {:?}); \
         teto {TETO_P95:?}. Caminho medido: detecção → abertura por redirecionamento de buffer.",
        p95,
        p95.as_secs_f64() * 1000.0,
        quantidade,
        maximo
    );
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn percentil_com_amostra_unica_e_a_propria_amostra() {
        assert_eq!(percentil_95(&[Duration::from_millis(7)]), Duration::from_millis(7));
    }

    #[test]
    fn percentil_ordenada_entrada_em_baralho() {
        let amostras = vec![
            Duration::from_millis(30),
            Duration::from_millis(10),
            Duration::from_millis(20),
        ];
        // N=3 → posto=ceil(2,85)=3 → maior amostra.
        assert_eq!(percentil_95(&amostras), Duration::from_millis(30));
    }

    #[test]
    fn nearest_rank_ignora_as_cinco_maiores_de_cent() {
        let mut amostras = vec![Duration::from_millis(1); 100];
        for amostra in amostras.iter_mut().skip(95) {
            *amostra = Duration::from_secs(10);
        }
        // Cinco outliers no topo não podem alterar o p95 (posto 95 de 100).
        assert_eq!(percentil_95(&amostras), Duration::from_millis(1));
        assert!(Duration::from_millis(1) <= TETO_P95);
    }

    #[test]
    fn interpretar_quantidade_valida_entrada() {
        assert_eq!(
            interpretar_quantidade(VAR_AMOSTRAS, None, AMOSTRAS_PADRAO),
            Ok(AMOSTRAS_PADRAO)
        );
        assert_eq!(
            interpretar_quantidade(VAR_AMOSTRAS, Some(" 10 "), AMOSTRAS_PADRAO),
            Ok(10)
        );
        assert!(interpretar_quantidade(VAR_AMOSTRAS, Some("0"), AMOSTRAS_PADRAO).is_err());
        assert!(interpretar_quantidade(VAR_AMOSTRAS, Some("abc"), AMOSTRAS_PADRAO).is_err());
    }
}
