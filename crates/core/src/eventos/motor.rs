//! Motor_Eventos: consumidor único e de vida longa do canal de coletas (design seção 5.1).
//!
//! Até 50 tarefas de Coletor produzem `ResultadoColeta` concorrentemente, mas nenhuma delas
//! toca `AlertasAbertos`, `EstadoServicos` ou as tabelas `eventos`/`alertas`. Esta tarefa é a
//! única a possuir esse estado e a conexão SQLite do caminho de decisão, que por isso não
//! precisa de `Mutex`/`RwLock`: a exclusividade vem de ser o único consumidor do canal.
//!
//! Para cada item, a ordem é fixada pelo design seção 5.2: classificar → registrar o Evento
//! (nó `LOG`) → chamar a Política_Atenção pura com o relógio injetado → **persistir** a decisão
//! (linha em `alertas` + `gerou_alerta = 1` na mesma transação, contagem, resolução) → **só
//! então** entregar os efeitos (notificação visual, Resposta_Falada, fechamento na recuperação).
//! A política não faz I/O; quem persiste e entrega é este motor, como descreve a seção 5.4.
//!
//! As únicas leituras de SQLite fora do consumidor acontecem uma vez no bootstrap, para
//! reconstruir `EstadoServicos` (tarefa 3.2) e `AlertasAbertos` (tarefa 3.5) — design seção 5.1.

use crate::atencao::configuracao::{carregar_config_tipo_evento, resolver_debounce_segundos_opt};
use crate::atencao::modo_operacao::ModoOperacaoMemoria;
use crate::atencao::politica::{processar_evento, AcoesEmitir, Recuperacao};
use crate::atencao::voz_habilitada::VozHabilitadaMemoria;
use crate::dbus::notificacoes::{
    fechar_em_tarefa, notificar_em_tarefa, ErroNotificacao, NotificacaoParams, NotificationSink,
    ICONE_CRITICO, ICONE_RELEVANTE,
};
use crate::eventos::{classificar, registrar_evento};
use crate::modelo::{
    AlertaAberto, AlertasAbertos, ErroColeta, EstadoColetado, EstadoServicos,
    Evento, ResultadoColeta, Severidade, UltimoResultadoConhecido,
};
use crate::persistencia::alertas::{
    atualizar_alerta, criar_alerta, registrar_notificacao, resolver_alertas, DadosNovoAlerta,
};
use crate::voz::tts::FilaFala;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::Receiver;
use tracing::{debug, error};

/// Capacidade do canal único criado no bootstrap. Com no máximo 50 Coletores concorrentes,
/// 1024 resultados pendentes absorvem picos sem obrigar os produtores a esperar na maior parte
/// do tempo, mantendo backpressure se o consumidor ficar temporariamente atrasado.
pub const CAPACIDADE_CANAL: usize = 1024;

/// Ponto de extensão do processamento de cada `ResultadoColeta`.
///
/// A implementação padrão só registra a chegada do item. A classificação, a persistência do
/// Evento, a política e os efeitos já vivem no Motor_Eventos, antes desta chamada; os testes
/// injetam um processador que observa o que foi entregue.
pub trait ProcessadorResultado: Send {
    fn processar(&mut self, resultado: ResultadoColeta);
}

/// Processador padrão, usado no bootstrap.
struct ProcessadorNulo;

impl ProcessadorResultado for ProcessadorNulo {
    fn processar(&mut self, resultado: ResultadoColeta) {
        debug!(
            servico_id = resultado.servico_id,
            tipo_verificacao = resultado.tipo_verificacao,
            "Motor_Eventos recebeu um ResultadoColeta"
        );
    }
}

/// Sumidouro da Resposta_Falada (design seção 6.5): o motor decide **se** fala (política +
/// `CFGTIPO` + gate global de voz) e esta seam apenas **entrega** o texto. A implementação real
/// é [`FilaFalaSumidouro`], que encaminha o texto ao `tokio::mpsc` consumido pela tarefa única de
/// TTS; [`FalaFalsa`] é o sumidouro de teste e [`FalaNula`] o de desligamento explícito.
pub trait SumidouroFala: Send + Sync {
    fn falar(&self, texto: &str);
}

/// Adaptador que liga a seam do motor à fila real de `espeak-ng` (design seção 6.5, Task 6.12).
///
/// É entrega pura: não consulta modo, tipo de Evento nem habilitação de voz — essas decisões já
/// foram tomadas pela política e pelo motor antes de `falar` ser chamado. O único efeito aqui é
/// `tokio::mpsc::send`, que nunca faz `spawn` nem bloqueia; falha de envio (consumidor encerrado)
/// é logada e descartada, sem abortar o motor.
pub struct FilaFalaSumidouro {
    fila: FilaFala,
}

impl FilaFalaSumidouro {
    pub fn novo(fila: FilaFala) -> Self {
        Self { fila }
    }
}

impl SumidouroFala for FilaFalaSumidouro {
    fn falar(&self, texto: &str) {
        if let Err(erro) = self.fila.falar(texto) {
            error!(erro = ?erro, "falha ao enfileirar Resposta_Falada na fila de TTS");
        }
    }
}

/// Implementação sem áudio, usada por testes diretos e quando a fala não foi ligada no bootstrap.
pub struct FalaNula;

impl SumidouroFala for FalaNula {
    fn falar(&self, _texto: &str) {}
}

/// Sumidouro de fala de teste: apenas grava os textos entregues, sem abrir `espeak-ng`.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct FalaFalsa {
    textos: Arc<Mutex<Vec<String>>>,
}

#[doc(hidden)]
impl FalaFalsa {
    pub fn textos(&self) -> Vec<String> {
        self.textos.lock().unwrap().clone()
    }
}

impl SumidouroFala for FalaFalsa {
    fn falar(&self, texto: &str) {
        self.textos.lock().unwrap().push(texto.to_string());
    }
}

/// Sumidouro de notificação usado quando nenhum foi injetado (tests/ chamadas diretas a
/// `MotorEventos::new`). Devolve id 0, que o motor interpreta como "nenhuma notificação em tela".
struct SemNotificacao;

impl NotificationSink for SemNotificacao {
    fn notificar(&self, _params: NotificacaoParams) -> Result<u32, ErroNotificacao> {
        Ok(0)
    }

    fn fechar(&self, _id: u32) {}
}

/// Dependências de efeitos do Motor_Eventos, injetadas no bootstrap do `ciclops-core`.
///
/// `notificacao` é o `NotificationSink` real (`NotificacaoZbus`, com fallback ao portal XDG) e
/// `modo` é a mesma instância de `ModoOperacaoMemoria` usada pela bandeja — um clone compartilha
/// o estado, sem `Mutex` novo sobre `AlertasAbertos`. `fala` é a seam da fila de TTS (seção 6.5),
/// ligada ao `FilaFala` real no bootstrap; `voz_habilitada` é o gate global de voz (Req 13.4),
/// aplicado pelo motor antes de entregar qualquer texto ao sumidouro.
pub struct EfeitosMotor {
    pub notificacao: Arc<dyn NotificationSink>,
    pub modo: ModoOperacaoMemoria,
    pub fala: Arc<dyn SumidouroFala>,
    pub voz_habilitada: VozHabilitadaMemoria,
}

impl Default for EfeitosMotor {
    fn default() -> Self {
        Self {
            notificacao: Arc::new(SemNotificacao),
            modo: ModoOperacaoMemoria::new(),
            fala: Arc::new(FalaNula),
            voz_habilitada: VozHabilitadaMemoria::new(),
        }
    }
}

/// Reconstroi `EstadoServicos` uma única vez no bootstrap, a partir do último Evento registrado
/// para cada Serviço_Monitorado (design seção 5.1). A consulta é apoiada por
/// `idx_eventos_servico_recente` (tarefa 1.5); `idx_eventos_busca` não ordena por `ocorrido_em`
/// para um `servico_id` fixo. Depois desta leitura o mapa vive somente em memória, no motor.
///
/// Serviços sem Evento algum — ou cujo último Evento não representa uma transição conhecida —
/// ficam de fora do mapa, o que `classificar` já trata como `SemDados` por omissão.
fn reconstruir_estado_servicos(conn: &Connection) -> rusqlite::Result<EstadoServicos> {
    let mut consulta_servicos =
        conn.prepare("SELECT id FROM servicos_monitorados ORDER BY id ASC")?;
    let servicos = consulta_servicos.query_map([], |linha| linha.get::<_, i64>(0))?;

    let mut consulta_evento = conn.prepare(
        "SELECT tipo_evento FROM eventos
          WHERE servico_id = ? ORDER BY ocorrido_em DESC LIMIT 1",
    )?;

    let mut estado = EstadoServicos::new();
    for servico in servicos {
        let servico_id = servico?;
        let tipo_evento: Option<String> = consulta_evento
            .query_row([servico_id], |linha| linha.get(0))
            .optional()?;

        let Some(tipo_evento) = tipo_evento else {
            continue; // nenhum Evento: SemDados por omissão
        };

        let ultimo = match tipo_evento.as_str() {
            "falha_coleta" => UltimoResultadoConhecido::UltimaFalhaColeta,
            "recuperacao_coleta" | "recuperacao_servico" => {
                UltimoResultadoConhecido::UltimoSucesso(EstadoColetado::Operacional {
                    detalhe: None,
                })
            }
            "queda_servico" => {
                UltimoResultadoConhecido::UltimoSucesso(EstadoColetado::ComProblema {
                    motivo: "reconstruído na inicialização".to_string(),
                })
            }
            _ => continue, // tipo sem transição conhecida: SemDados por omissão
        };
        estado.insert(servico_id, ultimo);
    }

    Ok(estado)
}

/// Converte um instante RFC 3339 gravado no SQLite num `Instant` relativo a `agora`. `Instant` é
/// monotônico e o banco guarda tempo de parede, mas só o delta importa para as comparações
/// `agora <= fim_contagem` do gate `CONTAGEM` (design seção 5.2); um instante já passado vira um
/// `Instant` no passado, que portanto continuará expirado após a reconstrução.
fn instant_relativo(agora: Instant, valor: &str) -> rusqlite::Result<Instant> {
    let instante = DateTime::parse_from_rfc3339(valor).map_err(|erro| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            Type::Text,
            Box::new(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("timestamp RFC 3339 inválido no banco: {valor} ({erro})"),
            )),
        )
    })?;

    let delta = instante.with_timezone(&Utc) - Utc::now();
    if delta < chrono::Duration::zero() {
        let passado = (-delta).to_std().unwrap_or_default();
        Ok(agora
            .checked_sub(passado)
            .unwrap_or_else(|| agora - Duration::from_secs(1)))
    } else {
        Ok(agora + delta.to_std().unwrap_or_default())
    }
}

/// Reconstroi `AlertasAbertos` uma única vez no bootstrap, a partir de **todos** os Alertas ainda
/// não resolvidos (design seção 5.1/25, tarefa 3.5). Não há filtro por `fim_janela_debounce`
/// expirado: o que impede um Alerta novo é o episódio aberto, não a janela de contagem (Opção B).
/// `contagem`, `manifestado`, `inicio_contagem` (de `aberto_em`) e `fim_contagem` (de
/// `fim_janela_debounce`) são restaurados das colunas da linha. Depois desta leitura o mapa vive
/// somente em memória, possuído pelo motor.
fn reconstruir_alertas_abertos(conn: &Connection) -> rusqlite::Result<AlertasAbertos> {
    let agora = Instant::now();
    let mut consulta = conn.prepare(
        "SELECT id, servico_id, tipo_evento, contagem, manifestado, aberto_em, fim_janela_debounce
          FROM alertas WHERE resolvido_em IS NULL",
    )?;
    let linhas = consulta.query_map([], |linha| {
        Ok((
            linha.get::<_, i64>(0)?,
            linha.get::<_, Option<i64>>(1)?,
            linha.get::<_, String>(2)?,
            linha.get::<_, i64>(3)?,
            linha.get::<_, i64>(4)? != 0,
            linha.get::<_, String>(5)?,
            linha.get::<_, String>(6)?,
        ))
    })?;

    let mut alertas = AlertasAbertos::new();
    for linha in linhas {
        let (id, servico_id, tipo_evento, contagem, manifestado, aberto_em, fim_janela) = linha?;
        let Some(servico_id) = servico_id else {
            // O mapa é chaveado por ServicoId; Alertas sem serviço não têm entrada nele.
            continue;
        };
        alertas.insert(
            (servico_id, tipo_evento),
            AlertaAberto {
                alerta_id: id,
                contagem: contagem as u32,
                inicio_contagem: instant_relativo(agora, &aberto_em)?,
                fim_contagem: instant_relativo(agora, &fim_janela)?,
                manifestado,
            },
        );
    }

    Ok(alertas)
}

/// Único dono do estado do caminho de decisão; não é compartilhado com nenhuma outra tarefa.
pub struct MotorEventos {
    /// Conexão exclusiva do caminho de decisão: usada na reconstrução inicial e, a partir da
    /// tarefa 3.4, para gravar `eventos` (append-only), sem `Arc<Mutex<Connection>>`.
    conn: Connection,
    /// Episódios de Alerta ainda não resolvidos — reconstruído do SQLite no bootstrap, uma única
    /// vez (design seção 5.1); durante a operação é somente estado em memória.
    alertas_abertos: AlertasAbertos,
    /// Último resultado conhecido por Serviço_Monitorado — reconstruído do SQLite no bootstrap,
    /// uma única vez (design seção 5.1); durante a operação é somente estado em memória.
    estado_servicos: EstadoServicos,
    processador: Box<dyn ProcessadorResultado>,
    /// Sumidouros dos efeitos decididos pela política (notificação, fala e modo vigente).
    efeitos: EfeitosMotor,
}

impl MotorEventos {
    /// Constrói o Motor_Eventos com processamento padrão e efeitos silenciosos (sem D-Bus/fala).
    pub fn new(conn: Connection) -> Self {
        Self::com_processador(conn, Box::new(ProcessadorNulo))
    }

    /// Permite injetar o processamento de cada item, mantendo os efeitos padrão (usado pelos
    /// testes que não exercitam notificação).
    pub fn com_processador(conn: Connection, processador: Box<dyn ProcessadorResultado>) -> Self {
        Self::com_processador_e_efeitos(conn, processador, EfeitosMotor::default())
    }

    /// Constrói o motor com os sumidouros reais injetados pelo bootstrap (usado pelo `main.rs`).
    pub fn com_efeitos(conn: Connection, efeitos: EfeitosMotor) -> Self {
        Self::com_processador_e_efeitos(conn, Box::new(ProcessadorNulo), efeitos)
    }

    /// Construtor completo: injeta ao mesmo tempo o observador de resultados e os efeitos.
    ///
    /// As reconstruções de `EstadoServicos` e `AlertasAbertos` acontecem aqui, antes de
    /// `executar` começar a consumir o canal. Um erro de esquema/consulta é fatal no bootstrap:
    /// seguir com os mapas vazios faria o Núcleo perder a detecção de recuperação de um serviço
    /// que ficou bom enquanto ele estava fora do ar e reabrir um episódio já em andamento,
    /// duplicando o Alerta (design seção 5.1).
    pub fn com_processador_e_efeitos(
        conn: Connection,
        processador: Box<dyn ProcessadorResultado>,
        efeitos: EfeitosMotor,
    ) -> Self {
        let estado_servicos = reconstruir_estado_servicos(&conn)
            .expect("falha ao reconstruir EstadoServicos do SQLite no bootstrap");
        let alertas_abertos = reconstruir_alertas_abertos(&conn)
            .expect("falha ao reconstruir AlertasAbertos do SQLite no bootstrap");

        Self {
            conn,
            alertas_abertos,
            estado_servicos,
            processador,
            efeitos,
        }
    }

    /// Consome o canal em ordem de chegada, um item por vez, até todos os remetentes serem
    /// descartados. Chamada uma única vez, numa tarefa `tokio::spawn` de vida longa.
    pub async fn executar(&mut self, mut receptor: Receiver<ResultadoColeta>) {
        while let Some(resultado) = receptor.recv().await {
            self.processar(resultado).await;
        }
        debug!("Canal de coletas encerrado; Motor_Eventos finalizando");
    }

    /// Único ponto onde um `ResultadoColeta` é tratado. A ordem é fixada pelo design seção 5.2:
    /// classificar com o estado anterior → registrar o Evento (nó `LOG`, sempre que houver
    /// transição) → aplicar a Política_Atenção e persistir a decisão → atualizar `EstadoServicos`
    /// → entregar os efeitos. Sem locks: este método só é chamado pelo único consumidor do canal.
    async fn processar(&mut self, resultado: ResultadoColeta) {
        let anterior = self
            .estado_servicos
            .get(&resultado.servico_id)
            .cloned()
            .unwrap_or(UltimoResultadoConhecido::SemDados);
        let tipo_evento = classificar(&resultado.resultado, &anterior);

        // Nó `LOG`: grava ANTES de qualquer decisão de Alerta ou notificação, inclusive para
        // Eventos Informativos (Req 4.4/6.1). Um tipo sem transição (None) não gera linha alguma.
        let mut evento_persistido = None;
        if let Some(tipo_evento) = tipo_evento {
            match registrar_evento(&self.conn, &resultado, tipo_evento) {
                Ok(evento) => {
                    debug!(
                        evento_id = evento.id,
                        tipo_evento, "Evento classificado persistido antes da decisão de Alerta"
                    );
                    evento_persistido = Some(evento);
                }
                Err(erro) => error!(
                    servico_id = resultado.servico_id,
                    tipo_evento,
                    erro = ?erro,
                    "falha ao registrar Evento classificado em eventos"
                ),
            }
        }

        // Depois de cada chamada a `classificar`, o estado em memória passa a refletir o resultado
        // recém-processado — também quando não houve transição (design seção 5.1). É o que permite
        // detectar a recuperação seguinte sem reler o SQLite durante a operação normal.
        let novo_estado = match &resultado.resultado {
            Err(_) => UltimoResultadoConhecido::UltimaFalhaColeta,
            Ok(estado) => UltimoResultadoConhecido::UltimoSucesso(estado.clone()),
        };
        self.estado_servicos
            .insert(resultado.servico_id, novo_estado);

        // A política só entra em cena quando há um Evento persistido: é o `evento_origem_id` da
        // futura linha em `alertas` e o dono da Severidade/Coletor usados nos efeitos.
        if let Some(evento) = evento_persistido {
            self.aplicar_politica(&evento).await;
        }

        // Ponto de extensão/observação: continua intacto para os testes.
        self.processador.processar(resultado);
    }

    /// Liga a Política_Atenção ao caminho de decisão: chama a função pura com o modo vigente e o
    /// relógio injetado, persiste o que ela decidiu e só depois entrega os efeitos.
    async fn aplicar_politica(&mut self, evento: &Evento) {
        // Deixar a configuração cair aqui (em vez de dentro da política) preserva a pureza dela.
        // O debounce efetivo respeita o override por Serviço_Monitorado (Req 10.3 x Req 6.6).
        let Ok(mut config) = carregar_config_tipo_evento(&self.conn, &evento.tipo_evento) else {
            error!(
                servico_id = evento.servico_id,
                tipo_evento = evento.tipo_evento,
                "config_tipo_evento ausente/inválida: política não aplicada"
            );
            return;
        };
        match resolver_debounce_segundos_opt(&self.conn, evento.servico_id, &evento.tipo_evento) {
            Ok(debounce) => config.debounce_segundos = debounce,
            Err(erro) => debug!(
                erro = ?erro,
                tipo_evento = evento.tipo_evento,
                "falha ao resolver override de debounce; usando o valor do tipo de Evento"
            ),
        }

        // Cópia do estado anterior: serve para detectar o que a política mudou (novo episódio,
        // agrupamento, manifestação tardia, resolução) e para desfazer o mapa se a persistência
        // falhar — memória e SQLite nunca podem divergir sobre se o episódio está aberto.
        let antes = self.alertas_abertos.clone();
        let chave = (
            evento.servico_id.unwrap_or_default(),
            evento.tipo_evento.clone(),
        );
        let servico_id = chave.0;
        let agora = Instant::now();
        let modo = self.efeitos.modo.atual();

        let (_, acoes) = processar_evento(
            &mut self.alertas_abertos,
            evento,
            &config,
            modo,
            agora,
        );

        let agora_txt = Utc::now().to_rfc3339();

        // 1) Regra "Resolvido" (seção 5.3): a política removeu do mapa todos os episódios abertos
        // do Serviço. Persistir antes de notificar — inclusive antes de fechar a notificação.
        let resolvidas: Vec<i64> = antes
            .iter()
            .filter(|((sid, _), _)| *sid == servico_id)
            .filter(|(chave, _)| !self.alertas_abertos.contains_key(chave))
            .map(|(_, alerta)| alerta.alerta_id)
            .collect();
        let mut notificacoes_a_fechar = Vec::new();
        if !resolvidas.is_empty() {
            match resolver_alertas(&mut self.conn, &resolvidas, &agora_txt) {
                Ok(ids) => notificacoes_a_fechar = ids,
                Err(erro) => {
                    error!(servico_id, erro = ?erro, "falha ao marcar Alertas como resolvidos");
                    self.alertas_abertos = antes;
                    return;
                }
            }
        }

        // 2) Ramo `NOVO`: criar a linha em `alertas` e marcar `gerou_alerta = 1` juntos.
        if !antes.contains_key(&chave) && self.alertas_abertos.contains_key(&chave) {
            let (contagem, manifestado) = {
                let alerta = self.alertas_abertos.get(&chave).expect("episódio recém-criado");
                (alerta.contagem, alerta.manifestado)
            };
            let evento_id = evento
                .id
                .expect("Evento persistido por registrar_evento sempre tem id");
            let fim = Utc::now() + ChronoDuration::seconds(config.debounce_segundos as i64);
            let dados = DadosNovoAlerta {
                evento_id,
                servico_id: evento.servico_id,
                tipo_evento: &evento.tipo_evento,
                contagem,
                manifestado,
                aberto_em: &agora_txt,
                fim_janela_debounce: &fim.to_rfc3339(),
            };
            match criar_alerta(&mut self.conn, &dados) {
                Ok(id) => {
                    self.alertas_abertos
                        .get_mut(&chave)
                        .expect("episódio recém-criado")
                        .alerta_id = id;
                }
                Err(erro) => {
                    error!(
                        servico_id,
                        tipo_evento = evento.tipo_evento,
                        erro = ?erro,
                        "falha ao criar Alerta e marcar gerou_alerta"
                    );
                    self.alertas_abertos = antes;
                    return;
                }
            }
        } else if let (Some(anterior), Some(atual)) =
            (antes.get(&chave), self.alertas_abertos.get(&chave))
        {
            // Ramos `AGRUPA` (contagem) e manifestação tardia (manifestado 0 -> 1).
            if anterior.contagem != atual.contagem || anterior.manifestado != atual.manifestado {
                if let Err(erro) = atualizar_alerta(
                    &self.conn,
                    atual.alerta_id,
                    atual.contagem,
                    atual.manifestado,
                ) {
                    error!(
                        alerta_id = atual.alerta_id,
                        erro = ?erro,
                        "falha ao atualizar contagem/manifestação do Alerta aberto"
                    );
                    self.alertas_abertos = antes;
                    return;
                }
            }
        }

        // 3) Só agora, com o estado persistido, entregamos os efeitos ao Usuário.
        self.entregar_efeitos(evento, &acoes, &chave).await;
        for id in notificacoes_a_fechar {
            fechar_em_tarefa(self.efeitos.notificacao.clone(), id).await;
        }
    }

    /// Entrega os canais independentes de `AcoesEmitir`. Nenhuma falha aqui é fatal: o Evento e
    /// o Alerta já foram persistidos antes desta chamada (design seção 11).
    async fn entregar_efeitos(
        &mut self,
        evento: &Evento,
        acoes: &AcoesEmitir,
        chave: &(i64, String),
    ) {
        if let Some(visual) = &acoes.notificacao_visual {
            let replaces_id = self.id_notificacao(chave).unwrap_or(0);
            let contagem = self
                .alertas_abertos
                .get(chave)
                .map(|alerta| alerta.contagem)
                .unwrap_or(1);
            let params = Self::params_notificacao(
                &self.conn,
                evento,
                visual.severidade,
                replaces_id,
                contagem,
            );
            self.notificar_e_registrar(params, chave).await;
        }

        if let Some(atualizacao) = &acoes.atualizacao_contagem {
            // A política não conhece o id em tela: `replaces_id` vem da coluna gravada no banco.
            let replaces_id = self.id_notificacao(chave).unwrap_or(0);
            let params = Self::params_notificacao(
                &self.conn,
                evento,
                evento.severidade,
                replaces_id,
                atualizacao.contagem,
            );
            self.notificar_e_registrar(params, chave).await;
        }

        if let Some(texto) = &acoes.resposta_falada {
            // Req 6.3/13.4: a política já aplicou MODOSUP e CFGTIPO (só Crítico com
            // permite_resposta_falada chega aqui). Falta o gate global de voz, que pertence ao
            // motor — a seam `SumidouroFala` continua sendo apenas entrega. Com a voz desligada
            // nada é enfileirado e a resposta em texto/notificação permanece intacta (Req 15.5).
            if self.efeitos.voz_habilitada.atual() {
                self.efeitos.fala.falar(texto);
            } else {
                debug!("Resposta_Falada suprimida: voz desabilitada (Req 13.4/15.5)");
            }
        }

        if let Some(recuperacao) = &acoes.recuperacao {
            let params = Self::params_recuperacao(&self.conn, recuperacao);
            if let Err(erro) = notificar_em_tarefa(self.efeitos.notificacao.clone(), params).await {
                error!(erro = ?erro, "falha ao emitir notificação de recuperação; Alerta já resolvido");
            }
        }
    }

    /// Chama o sink pela ponte segura e, se receber um id de notificação, o grava no Alerta para
    /// usar como `replaces_id`/fechamento depois. Um id 0 (sem notificação) não é gravado.
    async fn notificar_e_registrar(&mut self, params: NotificacaoParams, chave: &(i64, String)) {
        match notificar_em_tarefa(self.efeitos.notificacao.clone(), params).await {
            Ok(id) => {
                if id == 0 {
                    return;
                }
                if let Some(alerta) = self.alertas_abertos.get(chave) {
                    if let Err(erro) = registrar_notificacao(&self.conn, alerta.alerta_id, id) {
                        error!(
                            alerta_id = alerta.alerta_id,
                            erro = ?erro,
                            "falha ao guardar id da notificação no Alerta"
                        );
                    }
                }
            }
            Err(erro) => error!(
                erro = ?erro,
                "falha ao emitir notificação visual; Evento/Alerta já persistidos, seguindo o motor"
            ),
        }
    }

    /// Id da notificação atualmente em tela para o episódio, lido da coluna persistida.
    fn id_notificacao(&self, chave: &(i64, String)) -> Option<u32> {
        let alerta = self.alertas_abertos.get(chave)?;
        self.conn
            .query_row(
                "SELECT notificacao_dbus_id FROM alertas WHERE id = ?1 AND resolvido_em IS NULL",
                [alerta.alerta_id],
                |linha| linha.get::<_, Option<u32>>(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
    }

    /// Rótulo do design seção 7 para o `summary` (com acento, como nos exemplos do contrato).
    fn rotulo_severidade(severidade: Severidade) -> &'static str {
        match severidade {
            Severidade::Informativo => "Informativo",
            Severidade::Relevante => "Relevante",
            Severidade::Critico => "Crítico",
        }
    }

    /// Parâmetros do `Notify` para manifestação/atualização de contagem (design seção 7).
    fn params_notificacao(
        conn: &Connection,
        evento: &Evento,
        severidade: Severidade,
        replaces_id: u32,
        contagem: u32,
    ) -> NotificacaoParams {
        let critico = severidade == Severidade::Critico;
        let coletor = evento.coletor_tipo.as_deref().unwrap_or("desconhecido");
        let servico = nome_servico(conn, evento.servico_id);
        let mut corpo = format!("{} — via Coletor {}", Self::motivo_evento(evento), coletor);
        if contagem > 1 {
            corpo.push_str(&format!(" ({contagem}ª ocorrência)"));
        }

        NotificacaoParams {
            app_name: "Ciclops",
            replaces_id,
            app_icon: if critico { ICONE_CRITICO } else { ICONE_RELEVANTE },
            summary: format!("{}: {}", Self::rotulo_severidade(severidade), servico),
            body: corpo,
            actions: Vec::new(),
            urgency: if critico { 2 } else { 1 },
            expire_timeout_ms: if critico { 0 } else { -1 },
        }
    }

    /// Parâmetros do Alerta de recuperação (nó `ALERTAR` da seção 5.3).
    fn params_recuperacao(conn: &Connection, recuperacao: &Recuperacao) -> NotificacaoParams {
        NotificacaoParams {
            app_name: "Ciclops",
            replaces_id: 0,
            app_icon: ICONE_RELEVANTE,
            summary: format!(
                "{}: {}",
                recuperacao.titulo,
                nome_servico(conn, recuperacao.servico_id)
            ),
            body: recuperacao.corpo.clone(),
            actions: Vec::new(),
            urgency: 1,
            expire_timeout_ms: -1,
        }
    }

    /// Extrai o motivo do desfecho bruto gravado pelo `registrar_evento` para o `body` da
    /// notificação (Req 8.1). Nunca inventa texto: usa o que o Coletor reportou.
    fn motivo_evento(evento: &Evento) -> String {
        match serde_json::from_str::<Result<EstadoColetado, ErroColeta>>(&evento.dados_brutos_json) {
            Ok(Ok(EstadoColetado::ComProblema { motivo }))
            | Ok(Ok(EstadoColetado::Indisponivel { motivo })) => motivo,
            Ok(Ok(EstadoColetado::Operacional { detalhe })) => {
                detalhe.unwrap_or_else(|| "coleta operacional".to_string())
            }
            Ok(Err(erro)) => match erro {
                ErroColeta::TempoEsgotado => "tempo esgotado ao verificar".to_string(),
                ErroColeta::ColetorIndisponivel(detalhe) => {
                    format!("coletor indisponível: {detalhe}")
                }
                ErroColeta::ErroVerificacao(detalhe) => format!("erro de verificação: {detalhe}"),
                ErroColeta::AlvoIncompativel => "alvo incompatível com o coletor".to_string(),
            },
            Err(_) => evento.tipo_evento.clone(),
        }
    }

    pub fn alertas_abertos(&self) -> &AlertasAbertos {
        &self.alertas_abertos
    }

    pub fn estado_servicos(&self) -> &EstadoServicos {
        &self.estado_servicos
    }
}

/// Nome do Serviço_Monitorado para o `summary` (Req 8.1). Eventos sem serviço usam "origem".
fn nome_servico(conn: &Connection, servico_id: Option<i64>) -> String {
    match servico_id {
        Some(id) => conn
            .query_row(
                "SELECT nome FROM servicos_monitorados WHERE id = ?1",
                [id],
                |linha| linha.get::<_, String>(0),
            )
            .unwrap_or_else(|_| id.to_string()),
        None => "origem".to_string(),
    }
}
