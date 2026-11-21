//! Testes de integração do timeout sem fala da Janela_Escuta (Req 5.5, design §6.4).
//!
//! Nenhum teste dorme 8 s: o prazo é injetado por [`ConfiguracaoJanela`] com um valor curto.
//! Para provar que o STT não é acionado nesse caminho, os testes usam um executável falso
//! chamado `ciclops-sttd`: quando ele é `spawn`ado, deixa um marcador no disco. A ausência
//! do marcador é, portanto, a prova de que o `spawn` nunca aconteceu no timeout.

use ciclops_core::persistencia::obter_migracoes;
use ciclops_core::voz::{
    AcionadorSttProcesso, ConfiguracaoJanela, JanelaEscuta, QuadroAudio, TIPO_EVENTO_TEMPO_ESGOTADO,
};
use rusqlite::Connection;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Duração curta o bastante para o teste terminar rápido e longa o bastante para
/// a detecção e a chegada dos quadros ocorrerem antes do disparo.
const TIMEOUT_TESTE: Duration = Duration::from_millis(400);
const LIMIATE_ESPERA: Duration = Duration::from_secs(5);

static SEQUENCIA: AtomicUsize = AtomicUsize::new(0);

/// Executável falso com o mesmo nome do STT real: registra a hora em que foi spawnado.
struct FalsoSttd {
    diretorio: PathBuf,
}

impl FalsoSttd {
    fn novo() -> Self {
        let diretorio = std::env::temp_dir().join(format!(
            "ciclops-task66-{}-{}",
            std::process::id(),
            SEQUENCIA.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir_all(&diretorio).expect("criar diretório do falso ciclops-sttd");

        let executavel = diretorio.join("ciclops-sttd");
        fs::write(
            &executavel,
            "#!/bin/sh\n: > \"$(dirname \"$0\")/spawned.marker\"\n",
        )
        .expect("gravar script do falso ciclops-sttd");
        let mut permissoes = fs::metadata(&executavel)
            .expect("ler permissões do falso ciclops-sttd")
            .permissions();
        permissoes.set_mode(0o755);
        fs::set_permissions(&executavel, permissoes)
            .expect("tornar o falso ciclops-sttd executável");

        Self { diretorio }
    }

    fn programa(&self) -> PathBuf {
        self.diretorio.join("ciclops-sttd")
    }

    fn foi_spawnado(&self) -> bool {
        self.diretorio.join("spawned.marker").exists()
    }
}

impl Drop for FalsoSttd {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.diretorio);
    }
}

/// Banco em memória com cache compartilhado: uma conexão fica com a janela e a
/// outra com o teste, que inspeciona o Registro_Eventos depois.
fn abrir_banco(nome: &str) -> (Connection, Connection) {
    let uri = format!("file:ciclops_task66_{nome}?mode=memory&cache=shared");
    let mut conexao_teste = Connection::open(&uri).expect("abrir conexão de teste");
    conexao_teste
        .execute_batch("PRAGMA foreign_keys = ON;")
        .expect("ativar chaves estrangeiras");
    obter_migracoes()
        .to_latest(&mut conexao_teste)
        .expect("aplicar migrações");

    let conexao_janela = Connection::open(&uri).expect("abrir conexão da Janela_Escuta");
    conexao_janela
        .execute_batch("PRAGMA foreign_keys = ON;")
        .expect("ativar chaves estrangeiras na janela");
    (conexao_teste, conexao_janela)
}

/// Linhas de tempo esgotado: `(tipo_evento, severidade, servico_id)`.
fn tempos_esgotados(conexao: &Connection) -> Vec<(String, String, Option<i64>)> {
    let mut consulta = conexao
        .prepare("SELECT tipo_evento, severidade, servico_id FROM eventos ORDER BY id")
        .expect("preparar consulta de eventos");
    consulta
        .query_map([], |linha| {
            Ok((linha.get(0)?, linha.get(1)?, linha.get(2)?))
        })
        .expect("consultar eventos")
        .map(|linha| linha.expect("ler linha de evento"))
        .filter(|(tipo, _, _)| tipo == TIPO_EVENTO_TEMPO_ESGOTADO)
        .collect()
}

async fn esperar_por(mut condicao: impl FnMut() -> bool, motivo: &str) {
    let inicio = Instant::now();
    while !condicao() {
        assert!(
            inicio.elapsed() < LIMIATE_ESPERA,
            "condição não satisfeita a tempo: {motivo}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn timeout_sem_fala_registra_evento_e_nunca_spawna_ciclops_sttd() {
    let falso = FalsoSttd::novo();
    let (conexao_teste, conexao_janela) = abrir_banco("timeout");
    let (_quadros, receptor) = mpsc::channel(16);
    let janela = JanelaEscuta::nova_com_configuracao(
        receptor,
        ConfiguracaoJanela {
            duracao_timeout: TIMEOUT_TESTE,
            acionador_stt: Arc::new(AcionadorSttProcesso::com_programa(falso.programa())),
            conexao: conexao_janela,
        },
    );

    janela.detectar().await;
    assert!(janela.esta_aberta());

    // Nenhum quadro é enviado: não há Comando_Voz.
    esperar_por(|| !janela.esta_aberta(), "a janela expirar sem fala").await;
    esperar_por(
        || !tempos_esgotados(&conexao_teste).is_empty(),
        "o Evento Informativo ser registrado",
    )
    .await;

    let eventos = tempos_esgotados(&conexao_teste);
    assert_eq!(eventos.len(), 1);
    assert_eq!(eventos[0].0, TIPO_EVENTO_TEMPO_ESGOTADO);
    assert_eq!(eventos[0].1, "Informativo");
    assert_eq!(
        eventos[0].2, None,
        "Evento de voz não tem Serviço_Monitorado"
    );

    // Prova central do Req 5.5: o executável chamado `ciclops-sttd` nunca foi spawnado.
    assert!(
        !falso.foi_spawnado(),
        "ciclops-sttd não pode ser spawnado no caminho de timeout"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn com_fala_a_janela_fecha_aciona_stt_e_nao_registra_timeout() {
    let falso = FalsoSttd::novo();
    let (conexao_teste, conexao_janela) = abrir_banco("com_fala");
    let (remetente_quadros, receptor) = mpsc::channel(16);
    let janela = JanelaEscuta::nova_com_configuracao(
        receptor,
        ConfiguracaoJanela {
            duracao_timeout: TIMEOUT_TESTE,
            acionador_stt: Arc::new(AcionadorSttProcesso::com_programa(falso.programa())),
            conexao: conexao_janela,
        },
    );

    janela.detectar().await;
    remetente_quadros
        .send(QuadroAudio {
            amostras: vec![1, 2, 3],
        })
        .await
        .expect("canal de quadros aberto");
    esperar_por(
        || !janela.quadros_capturados().is_empty(),
        "o quadro entrar na janela",
    )
    .await;
    assert!(janela.esta_aberta());

    janela.concluir_captura();

    assert!(!janela.esta_aberta());
    // Controle: se o timeout acionasse o STT, o marcador apareceria aqui.
    esperar_por(|| falso.foi_spawnado(), "o falso ciclops-sttd ser spawnado").await;

    // O prazo foi cancelado: nenhum evento espúrio aparece depois da captura.
    tokio::time::sleep(TIMEOUT_TESTE * 3).await;
    assert!(tempos_esgotados(&conexao_teste).is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sem_deteccao_nao_dispara_timeout_nem_spawna_sttd() {
    let falso = FalsoSttd::novo();
    let (conexao_teste, conexao_janela) = abrir_banco("sem_deteccao");
    let (_quadros, receptor) = mpsc::channel(16);
    let janela = JanelaEscuta::nova_com_configuracao(
        receptor,
        ConfiguracaoJanela {
            duracao_timeout: TIMEOUT_TESTE,
            acionador_stt: Arc::new(AcionadorSttProcesso::com_programa(falso.programa())),
            conexao: conexao_janela,
        },
    );

    tokio::time::sleep(TIMEOUT_TESTE * 2).await;

    assert!(!janela.esta_aberta());
    assert!(tempos_esgotados(&conexao_teste).is_empty());
    assert!(!falso.foi_spawnado());
}
