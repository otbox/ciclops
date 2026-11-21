//! Síntese de voz (TTS) da Resposta_Falada — design seção 6.5 (Requisitos 6.3, 7.5 e 13.4).
//!
//! A Política_Atenção (nó `MARCAV`, tarefa 3.6) e o handler `falar_resposta` (tarefa 4.10)
//! **nunca** chamam `spawn` diretamente: elas apenas entregam o texto a [`FilaFala`], uma alça
//! clonável sobre um `tokio::sync::mpsc`. Uma única tarefa de vida longa ([`consumir_fila`])
//! consome o canal, um item por vez, e chama [`Falador::falar`]. Como a tarefa espera cada fala
//! terminar antes de receber a próxima, duas Respostas_Falada quase simultâneas nunca se
//! sobrepõem no dispositivo de áudio — a garantia do Achado 7 do design.
//!
//! O falador real ([`FaladorEspeak`]) executa a invocação decidida no design:
//! `tokio::process::Command::new("espeak-ng").arg("-v").arg("pt-br").arg("--stdin")`, com o
//! texto escrito no **stdin** do filho (nunca como argumento de linha de comando bruto, o que
//! evita problemas de escaping de texto gerado a partir de dados de Evento). A flag correta é
//! `--stdin` — a forma `-f -` foi testada nesta máquina e falha (`Failed to stat() file '-'`).
//!
//! Falha de `spawn` ou código de saída diferente de zero é apenas logada (`tracing::warn!`):
//! a Resposta_Falada é melhor esforço, a notificação visual do Evento Crítico permanece de pé
//! (design seção 11) e a fila segue para o próximo item, sem pânico e sem travamento.
//!
//! [`FaladorFalso`] é o sumidouro de teste (mesma abordagem de `FakeNotificacaoSink`): permite
//! observar a ordem das falas, simular falha de spawn e travar uma fala até o teste liberá-la.

use async_trait::async_trait;
use std::collections::VecDeque;
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

/// Falha ao tentar sintetizar uma Resposta_Falada.
///
/// Erro de melhor esforço: nunca propaga pânico nem interrompe a fila.
#[derive(Debug)]
pub enum ErroFala {
    /// O processo `espeak-ng` não pôde ser iniciado (binário ausente, `ENOENT`, etc.).
    Spawn(std::io::Error),
    /// Não foi possível escrever o texto no stdin do processo filho.
    EscritaStdin(std::io::Error),
    /// O filho não expôs stdin apesar de `Stdio::piped()` (situação inesperada).
    StdinAusente,
    /// Não foi possível esperar o término do processo filho.
    Espera(std::io::Error),
    /// O processo terminou com código de saída diferente de zero.
    CodigoSaida(std::process::ExitStatus),
}

/// Falha ao entregar um texto à fila (a tarefa consumidora já terminou).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErroFila {
    /// O canal foi fechado; o texto não pôde ser enfileirado.
    CanalFechado(String),
}

/// Sumidouro de fala — a "seam" por trás da fila (padrão `NotificationSink`).
#[async_trait]
pub trait Falador: Send + Sync {
    /// Sintetiza `texto` e só retorna quando o processo terminar.
    async fn falar(&self, texto: String) -> Result<(), ErroFala>;
}

/// Alça clonável usada por quem decide falar (política e handler). Nunca faz `spawn`:
/// apenas envia o texto ao canal consumido pela tarefa única.
#[derive(Clone)]
pub struct FilaFala {
    remetente: mpsc::UnboundedSender<String>,
}

impl FilaFala {
    /// Enfileira um texto para ser falado, sem bloquear e sem iniciar processo algum.
    pub fn falar(&self, texto: impl Into<String>) -> Result<(), ErroFila> {
        self.remetente
            .send(texto.into())
            .map_err(|erro| ErroFila::CanalFechado(erro.0))
    }

    /// Conveniência para `AcoesEmitir::resposta_falada` (que é um `Option<String>`).
    pub fn falar_se_presente(&self, texto: Option<String>) -> Result<(), ErroFila> {
        match texto {
            Some(texto) => self.falar(texto),
            None => Ok(()),
        }
    }
}

/// Tarefa consumidora única: processa um item por vez e nunca sobrepõe falas.
///
/// O `await` em [`Falador::falar`] é o ponto de serialização: o próximo item do canal só é
/// recebido depois que o processo anterior terminou (o falador real usa `Child::wait()`).
pub async fn consumir_fila<F: Falador>(mut receptor: mpsc::UnboundedReceiver<String>, falador: F) {
    while let Some(texto) = receptor.recv().await {
        if let Err(erro) = falador.falar(texto).await {
            tracing::warn!(
                erro = ?erro,
                "Falha ao sintetizar Resposta_Falada; descartando item e seguindo a fila"
            );
        }
    }
}

/// Cria uma fila com um falador arbitrário (útil para testes com [`FaladorFalso`]).
pub fn criar_fila_com_falador<F: Falador + 'static>(falador: F) -> (FilaFala, JoinHandle<()>) {
    let (remetente, receptor) = mpsc::unbounded_channel();
    let tarefa = tokio::spawn(consumir_fila(receptor, falador));
    (FilaFala { remetente }, tarefa)
}

/// Fila de produção: falador real `espeak-ng`, com a tarefa única já iniciada (bootstrap).
pub fn iniciar_fala() -> (FilaFala, JoinHandle<()>) {
    criar_fila_com_falador(FaladorEspeak)
}

/// Monta exatamente a invocação decidida no design: `espeak-ng -v pt-br --stdin`, com o
/// stdin do filho aberto para receber o texto (isolado aqui para poder ser verificado em teste).
fn comando_espeak() -> Command {
    let mut comando = Command::new("espeak-ng");
    comando
        .arg("-v")
        .arg("pt-br")
        .arg("--stdin")
        .stdin(Stdio::piped());
    comando
}

/// Falador real: `espeak-ng -v pt-br --stdin`, texto escrito no stdin do filho.
pub struct FaladorEspeak;

#[async_trait]
impl Falador for FaladorEspeak {
    async fn falar(&self, texto: String) -> Result<(), ErroFala> {
        let mut filho = comando_espeak().spawn().map_err(ErroFala::Spawn)?;

        let resultado_escrita = match filho.stdin.take() {
            Some(mut stdin) => stdin
                .write_all(texto.as_bytes())
                .await
                .map_err(ErroFala::EscritaStdin),
            None => Err(ErroFala::StdinAusente),
        };

        // Sempre espera o filho — inclusive se a escrita falhou — para não deixar zumbi e
        // para manter a serialização: a próxima fala só começa após esta terminar.
        let status = filho.wait().await.map_err(ErroFala::Espera)?;
        resultado_escrita?;
        if !status.success() {
            return Err(ErroFala::CodigoSaida(status));
        }
        Ok(())
    }
}

/// Registro de cada chamada a [`FaladorFalso::falar`], em ordem de início.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistroFala {
    /// A fala começou (o texto foi recebido pelo falador).
    Inicio(String),
    /// A fala terminou com sucesso.
    Fim(String),
    /// A fala simulou uma falha de `spawn` do binário.
    FalhaSpawn(String),
}

/// Falador de teste: observa a ordem das falas, permite travar uma fala até o teste liberar o
/// gate e simular falha de spawn. Vive fora de `#[cfg(test)]` para os testes de integração.
#[doc(hidden)]
#[derive(Clone)]
pub struct FaladorFalso {
    registro: Arc<Mutex<Vec<RegistroFala>>>,
    inicio_tx: mpsc::UnboundedSender<String>,
    gates: Arc<Mutex<VecDeque<oneshot::Receiver<()>>>>,
    falhar_spawn: Arc<Mutex<Vec<String>>>,
    ativas: Arc<AtomicUsize>,
    max_concorrencia: Arc<AtomicUsize>,
}

#[doc(hidden)]
impl FaladorFalso {
    /// Devolve o falador e um canal que recebe o texto de cada fala que começa.
    pub fn novo() -> (Self, mpsc::UnboundedReceiver<String>) {
        let (inicio_tx, inicio_rx) = mpsc::unbounded_channel();
        let falador = Self {
            registro: Arc::new(Mutex::new(Vec::new())),
            inicio_tx,
            gates: Arc::new(Mutex::new(VecDeque::new())),
            falhar_spawn: Arc::new(Mutex::new(Vec::new())),
            ativas: Arc::new(AtomicUsize::new(0)),
            max_concorrencia: Arc::new(AtomicUsize::new(0)),
        };
        (falador, inicio_rx)
    }

    /// Faz a próxima chamada a `falar` esperar até que `gate` seja liberado pelo teste.
    pub fn com_gate(self, gate: oneshot::Receiver<()>) -> Self {
        self.gates.lock().unwrap().push_back(gate);
        self
    }

    /// Faz falas com este texto simularem falha de spawn (binário ausente).
    pub fn com_falha_spawn(self, texto: impl Into<String>) -> Self {
        self.falhar_spawn.lock().unwrap().push(texto.into());
        self
    }

    /// Cópia do registro de falas, em ordem de início.
    pub fn registro(&self) -> Vec<RegistroFala> {
        self.registro.lock().unwrap().clone()
    }

    /// Maior número de falas simultâneas observado; sem sobreposição, deve ser sempre 1.
    pub fn max_concorrencia(&self) -> usize {
        self.max_concorrencia.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl Falador for FaladorFalso {
    async fn falar(&self, texto: String) -> Result<(), ErroFala> {
        let ativas = self.ativas.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_concorrencia.fetch_max(ativas, Ordering::SeqCst);
        self.registro
            .lock()
            .unwrap()
            .push(RegistroFala::Inicio(texto.clone()));
        let _ = self.inicio_tx.send(texto.clone());

        // O guard do mutex é solto antes do `await` (escopo do `let`), para não tornar o
        // futuro !Send nem bloquear outras chamadas enquanto esta espera o gate.
        let gate = self.gates.lock().unwrap().pop_front();
        if let Some(gate) = gate {
            let _ = gate.await;
        }
        // Rendimento cooperativo: dá oportunidade de intercalar falas se a serialização
        // estivesse quebrada (dois spawns concorrentes), tornando a sobreposição visível.
        tokio::task::yield_now().await;

        let falhar = self.falhar_spawn.lock().unwrap().contains(&texto);
        let desfecho = if falhar {
            self.registro
                .lock()
                .unwrap()
                .push(RegistroFala::FalhaSpawn(texto.clone()));
            Err(ErroFala::Spawn(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "espeak-ng simulado ausente",
            )))
        } else {
            self.registro
                .lock()
                .unwrap()
                .push(RegistroFala::Fim(texto.clone()));
            Ok(())
        };
        self.ativas.fetch_sub(1, Ordering::SeqCst);
        desfecho
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn test_comando_espeak_e_exatamente_stdin_com_voz_pt_br() {
        // Design seção 6.5: `-v pt-br --stdin`, nunca `-f -` e nunca texto como argumento.
        let comando = comando_espeak();
        let std = comando.as_std();
        assert_eq!(std.get_program(), OsStr::new("espeak-ng"));
        let args: Vec<_> = std.get_args().collect();
        assert_eq!(
            args,
            vec![OsStr::new("-v"), OsStr::new("pt-br"), OsStr::new("--stdin")]
        );
        assert!(
            !args.iter().any(|arg| *arg == OsStr::new("-f")),
            "a forma `-f -` falha nesta máquina (Failed to stat() file '-')"
        );
    }
}
