//! Abertura da Janela_Escuta ao detectar a Palavra_Chave (design seções 6.4 e 10;
//! Requisitos 5.2 e 14.5).
//!
//! # Contrato
//!
//! - A transição `WakeWordAtivo → JanelaEscuta` acontece **por redirecionamento do
//!   mesmo fluxo de quadros já em captura** ([`crate::voz::captura::CapturaAudio::habilitar`],
//!   módulo [`crate::voz::captura`]): o supervisor deste módulo é o único consumidor do canal
//!   de [`QuadroAudio`]. Enquanto a janela está fechada ele descarta os quadros (que
//!   seriam consumidos pelo motor de wake word); ao receber um [`EventoDeteccao`] ele
//!   passa a empilhar os quadros seguintes no buffer da janela. Não há segundo stream
//!   `cpal`, nem round-trip de IPC/D-Bus no caminho crítico — é só trocar o destino dos
//!   quadros dentro do mesmo processo (seção 10 do design).
//! - A costura com o detector é pequena: o motor de wake word (tarefa 6.4) envia um
//!   [`EventoDeteccao`] pelo canal obtido em [`JanelaEscuta::remetente_deteccoes`], ou
//!   chama [`JanelaEscuta::detectar`]. Este módulo **não depende de nenhuma
//!   implementação concreta do detector**.
//! - Entre a detecção e a abertura da janela é gravado um [`Instant`] interno
//!   ([`RegistroLatencia`]); a diferença alimenta a medição do p95 ≤ 300 ms do
//!   Requisito 14.5, consolidada na tarefa 7.5. O histórico fica disponível em
//!   [`JanelaEscuta::registros_latencia`] / [`JanelaEscuta::duracoes_latencia`].

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use crate::voz::captura::{QuadroAudio, TAXA_AMOSTRAGEM, DURACAO_BUFFER_SEGUNDOS};

/// Número máximo de amostras retidas na Janela_Escuta (8 s, Req 5.5).
///
/// Espelha o buffer circular da captura (seção 10 do design) para que a janela não
/// cresça sem limite se o consumidor do Comando_Voz estiver atrasado.
const CAPACIDADE_AMOSTRAS_JANELA: usize =
    DURACAO_BUFFER_SEGUNDOS * TAXA_AMOSTRAGEM as usize;

/// Capacidade do canal de detecções. A costura é acionada poucas vezes por minuto;
/// 16 eventos são mais que suficientes e não criam fila com áudio.
const CAPACIDADE_CANAL_DETECCOES: usize = 16;

/// Estado do ciclo de vida que este módulo governa (seção 6.4 do design).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EstadoJanela {
    /// `WakeWordAtivo`: quadros consumidos pelo detector e descartados.
    WakeWordAtivo,
    /// `JanelaEscuta`: quadros redirecionados para o buffer do Comando_Voz.
    JanelaEscuta,
}

/// Evento enviado pelo motor de wake word quando a Palavra_Chave é detectada.
///
/// É a única costura (seam) entre o detector — ainda em construção na tarefa 6.4 — e
/// a abertura da Janela_Escuta. O detector só precisa construir o evento com
/// [`EventoDeteccao::agora`] (ou com [`EventoDeteccao::com_instante`] se já mediu o
/// fim do áudio da Palavra_Chave) e enviá-lo pelo canal de detecções.
#[derive(Debug)]
pub struct EventoDeteccao {
    /// Instante considerado como o da detecção: origem da medição do Req 14.5.
    pub detectado_em: Instant,
    /// Confirmação interna usada por [`JanelaEscuta::detectar`] para esperar a abertura.
    /// Produtores externos não precisam preenchê-la (use [`EventoDeteccao::agora`]).
    confirmacao: Option<oneshot::Sender<()>>,
}

impl EventoDeteccao {
    /// Evento com o instante atual — forma simples de o detector sinalizar a detecção.
    pub fn agora() -> Self {
        Self {
            detectado_em: Instant::now(),
            confirmacao: None,
        }
    }

    /// Evento com instante explícito, para quem já registrou o fim do áudio da
    /// Palavra_Chave e quer medir a latência desde esse ponto (Req 14.5).
    pub fn com_instante(detectado_em: Instant) -> Self {
        Self {
            detectado_em,
            confirmacao: None,
        }
    }
}

/// Registro interno da latência entre a detecção e a abertura da Janela_Escuta.
///
/// Insumo do teste de p95 ≤ 300 ms do Requisito 14.5 (tarefa 7.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegistroLatencia {
    /// Instante da detecção (passado no [`EventoDeteccao`]).
    pub detectado_em: Instant,
    /// Instante em que a Janela_Escuta foi aberta.
    pub aberto_em: Instant,
    /// `aberto_em - detectado_em`: tempo decorrido no caminho crítico.
    pub duracao: Duration,
}

/// Estado partilhado entre a tarefa supervisora e o chamador de [`JanelaEscuta`].
#[derive(Debug)]
struct EstadoInterno {
    estado: EstadoJanela,
    /// Quadros redirecionados para a Janela_Escuta, em ordem temporal.
    quadros: VecDeque<QuadroAudio>,
    /// Somatório de amostras dos quadros, para aplicar o limite de memória.
    amostras_totais: usize,
    /// Histórico de latências detecção → abertura (Req 14.5).
    registros: Vec<RegistroLatencia>,
    /// Total de quadros vistos pelo supervisor, dentro ou fora da janela.
    quadros_processados: usize,
}

impl EstadoInterno {
    fn novo() -> Self {
        Self {
            estado: EstadoJanela::WakeWordAtivo,
            quadros: VecDeque::new(),
            amostras_totais: 0,
            registros: Vec::new(),
            quadros_processados: 0,
        }
    }
}

/// Supervisor da Janela_Escuta.
///
/// Construído com o `Receiver` devolvido por [`crate::voz::captura::CapturaAudio::habilitar`]
/// (ou, em testes, com um canal sintético). A tarefa interna é o único consumidor
/// desse canal e decide, a cada quadro, se ele é descartado (`WakeWordAtivo`) ou
/// redirecionado para a janela (`JanelaEscuta`).
#[derive(Debug)]
pub struct JanelaEscuta {
    interno: Arc<Mutex<EstadoInterno>>,
    /// Remetente mantido vivo para o canal de detecções não fechar enquanto a janela existe.
    deteccoes: mpsc::Sender<EventoDeteccao>,
    tarefa: JoinHandle<()>,
}

impl JanelaEscuta {
    /// Cria a janela no estado `WakeWordAtivo` e começa a supervisionar `quadros`.
    pub fn nova(quadros: mpsc::Receiver<QuadroAudio>) -> Self {
        let (remetente, receptor) = mpsc::channel(CAPACIDADE_CANAL_DETECCOES);
        let interno = Arc::new(Mutex::new(EstadoInterno::novo()));
        let tarefa = tokio::spawn(Self::supervisionar(
            quadros,
            receptor,
            Arc::clone(&interno),
        ));
        Self {
            interno,
            deteccoes: remetente,
            tarefa,
        }
    }

    /// Devolve o remetente do canal de detecções — a costura para o futuro motor de
    /// wake word (tarefa 6.4). Basta ao detector enviar [`EventoDeteccao::agora`].
    pub fn remetente_deteccoes(&self) -> mpsc::Sender<EventoDeteccao> {
        self.deteccoes.clone()
    }

    /// Sinaliza uma detecção com o instante atual e espera que a janela seja aberta.
    ///
    /// Devolve o [`RegistroLatencia`] gravado. É a forma mais simples de disparar a
    /// transição e, por isso, também é o que o teste de p95 da tarefa 7.5 usa.
    pub async fn detectar(&self) -> RegistroLatencia {
        let (confirmacao, espera) = oneshot::channel();
        let evento = EventoDeteccao {
            detectado_em: Instant::now(),
            confirmacao: Some(confirmacao),
        };
        if self.deteccoes.send(evento).await.is_err() {
            // O supervisor já encerrou (canal de quadros fechado): nada a medir.
            return RegistroLatencia {
                detectado_em: Instant::now(),
                aberto_em: Instant::now(),
                duracao: Duration::ZERO,
            };
        }
        let _ = espera.await;
        self.registros_latencia()
            .last()
            .copied()
            .unwrap_or(RegistroLatencia {
                detectado_em: Instant::now(),
                aberto_em: Instant::now(),
                duracao: Duration::ZERO,
            })
    }

    /// Estado atual do ciclo de vida (seção 6.4 do design).
    pub fn estado(&self) -> EstadoJanela {
        self.travar().estado
    }

    /// Verdadeiro enquanto a Janela_Escuta estiver aberta.
    pub fn esta_aberta(&self) -> bool {
        self.estado() == EstadoJanela::JanelaEscuta
    }

    /// Cópia dos quadros redirecionados para a janela, em ordem temporal.
    pub fn quadros_capturados(&self) -> Vec<QuadroAudio> {
        self.travar().quadros.iter().cloned().collect()
    }

    /// Histórico completo das latências detecção → abertura (Req 14.5).
    pub fn registros_latencia(&self) -> Vec<RegistroLatencia> {
        self.travar().registros.clone()
    }

    /// Só as durações registradas — conveniência para calcular o p95 na tarefa 7.5.
    pub fn duracoes_latencia(&self) -> Vec<Duration> {
        self.registros_latencia()
            .into_iter()
            .map(|registro| registro.duracao)
            .collect()
    }

    /// Total de quadros vistos pelo supervisor (inclusive os descartados).
    pub fn quadros_processados(&self) -> usize {
        self.travar().quadros_processados
    }

    /// Fecha a janela e volta a `WakeWordAtivo` (transição `JanelaEscuta →
    /// WakeWordAtivo` da seção 6.4: tempo esgotado sem fala ou Comando_Voz capturado).
    /// Os registros de latência são preservados para a medição do Req 14.5.
    pub fn fechar(&self) {
        let mut estado = self.travar();
        estado.estado = EstadoJanela::WakeWordAtivo;
        estado.quadros.clear();
        estado.amostras_totais = 0;
    }

    fn travar(&self) -> std::sync::MutexGuard<'_, EstadoInterno> {
        self.interno.lock().unwrap_or_else(|erro| erro.into_inner())
    }

    /// Laço do supervisor: seleciona entre um evento de detecção e um quadro de áudio,
    /// ambos do mesmo processo — sem IPC, sem D-Bus e sem segundo stream.
    async fn supervisionar(
        mut quadros: mpsc::Receiver<QuadroAudio>,
        mut deteccoes: mpsc::Receiver<EventoDeteccao>,
        interno: Arc<Mutex<EstadoInterno>>,
    ) {
        loop {
            tokio::select! {
                evento = deteccoes.recv() => {
                    let Some(evento) = evento else { break };
                    Self::abrir(&interno, evento);
                }
                quadro = quadros.recv() => {
                    let Some(quadro) = quadro else { break };
                    Self::redirecionar(&interno, quadro);
                }
            }
        }
        tracing::debug!("supervisor da Janela_Escuta encerrado");
    }

    /// Abre a janela: registra o instante interno e muda o destino dos quadros.
    fn abrir(interno: &Mutex<EstadoInterno>, evento: EventoDeteccao) {
        // Instante interno entre a detecção e a abertura — Req 14.5 (tarefa 7.5).
        let aberto_em = Instant::now();
        let detectado_em = evento.detectado_em;
        let duracao = aberto_em
            .checked_duration_since(detectado_em)
            .unwrap_or_default();

        {
            let mut estado = interno.lock().unwrap_or_else(|erro| erro.into_inner());
            estado.estado = EstadoJanela::JanelaEscuta;
            estado.registros.push(RegistroLatencia {
                detectado_em,
                aberto_em,
                duracao,
            });
        }

        tracing::info!(
            ?duracao,
            "Palavra_Chave detectada: Janela_Escuta aberta por redirecionamento de buffer"
        );
        if let Some(confirmacao) = evento.confirmacao {
            let _ = confirmacao.send(());
        }
    }

    /// Encaminha um quadro: descartado em `WakeWordAtivo`, retido na janela quando
    /// aberta. O limite de 8 s evita crescimento sem limite (seção 10 do design).
    fn redirecionar(interno: &Mutex<EstadoInterno>, quadro: QuadroAudio) {
        let mut estado = interno.lock().unwrap_or_else(|erro| erro.into_inner());
        estado.quadros_processados += 1;
        if estado.estado != EstadoJanela::JanelaEscuta {
            return; // WakeWordAtivo: seria consumido pelo detector e descartado.
        }
        estado.amostras_totais += quadro.amostras.len();
        estado.quadros.push_back(quadro);
        while estado.amostras_totais > CAPACIDADE_AMOSTRAS_JANELA && estado.quadros.len() > 1 {
            let antigo = estado.quadros.pop_front().expect("mais de um quadro na fila");
            estado.amostras_totais = estado.amostras_totais.saturating_sub(antigo.amostras.len());
        }
    }
}

impl Drop for JanelaEscuta {
    fn drop(&mut self) {
        self.tarefa.abort();
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::voz::captura::TAMANHO_QUADRO_AMOSTRAS;

    /// Cria uma Janela_Escuta ligada a um canal sintético de quadros.
    fn nova_com_canal() -> (JanelaEscuta, mpsc::Sender<QuadroAudio>) {
        let (remetente, receptor) = mpsc::channel(64);
        (JanelaEscuta::nova(receptor), remetente)
    }

    /// Espera o supervisor processar `quantidade` quadros sem dormir tempos fixos.
    async fn aguardar_quadros_processados(janela: &JanelaEscuta, quantidade: usize) {
        while janela.quadros_processados() < quantidade {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn janela_abre_ao_detectar_palavra_chave() {
        let (janela, _quadros) = nova_com_canal();
        assert_eq!(janela.estado(), EstadoJanela::WakeWordAtivo);
        assert!(!janela.esta_aberta());

        let registro = janela.detectar().await;

        assert_eq!(janela.estado(), EstadoJanela::JanelaEscuta);
        assert!(janela.esta_aberta());
        assert_eq!(janela.registros_latencia(), vec![registro]);
    }

    #[tokio::test]
    async fn quadros_sao_redirecionados_para_a_janela_apos_deteccao() {
        let (janela, quadros) = nova_com_canal();

        // Antes da detecção o quadro é consumido/descartado: não entra na janela.
        let antes = QuadroAudio {
            amostras: vec![1, 2, 3],
        };
        quadros.send(antes.clone()).await.expect("canal aberto");
        aguardar_quadros_processados(&janela, 1).await;
        assert!(janela.quadros_capturados().is_empty());

        // A detecção abre a janela redirecionando o mesmo fluxo de quadros.
        janela.detectar().await;
        assert!(janela.esta_aberta());

        let primeiro = QuadroAudio {
            amostras: vec![4, 5, 6],
        };
        let segundo = QuadroAudio {
            amostras: vec![7, 8],
        };
        quadros.send(primeiro.clone()).await.expect("canal aberto");
        quadros.send(segundo.clone()).await.expect("canal aberto");
        aguardar_quadros_processados(&janela, 3).await;

        assert_eq!(janela.quadros_capturados(), vec![primeiro, segundo]);
    }

    #[tokio::test]
    async fn latencia_entre_deteccao_e_abertura_e_registrada() {
        let (janela, _quadros) = nova_com_canal();
        let inicio = Instant::now();

        let registro = janela.detectar().await;

        assert!(registro.detectado_em >= inicio);
        assert!(registro.aberto_em >= registro.detectado_em);
        assert_eq!(registro.duracao, registro.aberto_em - registro.detectado_em);
        assert!(registro.duracao < Duration::from_millis(300));
        assert_eq!(janela.duracoes_latencia(), vec![registro.duracao]);
    }

    #[tokio::test]
    async fn detector_externo_alimenta_a_costura_com_instante_proprio() {
        let (janela, _quadros) = nova_com_canal();
        let detector = janela.remetente_deteccoes();
        let instante = Instant::now() - Duration::from_millis(20);

        detector
            .send(EventoDeteccao::com_instante(instante))
            .await
            .expect("supervisor vivo");
        // O evento externo não tem confirmação: espera o registro aparecer.
        while janela.registros_latencia().is_empty() {
            tokio::task::yield_now().await;
        }

        let registro = janela.registros_latencia()[0];
        assert_eq!(registro.detectado_em, instante);
        assert!(registro.duracao >= Duration::from_millis(20));
        assert!(janela.esta_aberta());
    }

    #[tokio::test]
    async fn fechar_volta_para_wake_word_ativo_e_preserva_latencia() {
        let (janela, quadros) = nova_com_canal();
        janela.detectar().await;
        quadros
            .send(QuadroAudio {
                amostras: vec![1, 2],
            })
            .await
            .expect("canal aberto");
        aguardar_quadros_processados(&janela, 1).await;
        assert_eq!(janela.quadros_capturados().len(), 1);

        janela.fechar();

        assert_eq!(janela.estado(), EstadoJanela::WakeWordAtivo);
        assert!(janela.quadros_capturados().is_empty());
        assert_eq!(janela.registros_latencia().len(), 1);
    }

    #[test]
    fn janela_retem_no_maximo_a_duracao_de_oito_segundos() {
        assert_eq!(
            CAPACIDADE_AMOSTRAS_JANELA,
            DURACAO_BUFFER_SEGUNDOS * TAXA_AMOSTRAGEM as usize
        );
        assert_eq!(
            CAPACIDADE_AMOSTRAS_JANELA / TAMANHO_QUADRO_AMOSTRAS,
            250
        );
    }
}
