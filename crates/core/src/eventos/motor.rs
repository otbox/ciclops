//! Motor_Eventos: consumidor único e de vida longa do canal de coletas (design seção 5.1).
//!
//! Até 50 tarefas de Coletor produzem `ResultadoColeta` concorrentemente, mas nenhuma delas
//! toca `AlertasAbertos`, `EstadoServicos` ou as tabelas `eventos`/`alertas`. Esta tarefa é a
//! única a possuir esse estado e a conexão SQLite do caminho de decisão, que por isso não
//! precisa de `Mutex`/`RwLock`: a exclusividade vem de ser o único consumidor do canal.
//!
//! A classificação (tarefa 3.3) e a gravação do Evento em `eventos` (tarefa 3.4) acontecem dentro
//! deste mesmo consumidor, antes de qualquer decisão de Alerta/notificação — "logar primeiro,
//! notificar depois" (design seção 5.2). As tarefas seguintes acrescentam a política e os efeitos
//! neste mesmo ponto, sem introduzir lock compartilhado. As únicas leituras de SQLite fora do
//! consumidor acontecem uma vez no bootstrap, para reconstruir `EstadoServicos` (tarefa 3.2) e
//! `AlertasAbertos` (tarefa 3.5) — design seção 5.1.

use crate::eventos::{classificar, registrar_evento};
use crate::modelo::{
    AlertaAberto, AlertasAbertos, EstadoColetado, EstadoServicos, ResultadoColeta,
    UltimoResultadoConhecido,
};
use chrono::{DateTime, Utc};
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension};
use std::io;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::Receiver;
use tracing::{debug, error};

/// Capacidade do canal único criado no bootstrap. Com no máximo 50 Coletores concorrentes,
/// 1024 resultados pendentes absorvem picos sem obrigar os produtores a esperar na maior parte
/// do tempo, mantendo backpressure se o consumidor ficar temporariamente atrasado.
pub const CAPACIDADE_CANAL: usize = 1024;

/// Ponto de extensão do processamento de cada `ResultadoColeta`.
///
/// A implementação padrão só registra a chegada do item. A classificação e a persistência do
/// Evento (tarefas 3.3/3.4) já vivem no Motor_Eventos, antes desta chamada; as tarefas seguintes
/// acrescentam a política e os efeitos também dentro da única tarefa consumidora. Os testes
/// injetam um processador que observa o que foi entregue.
pub trait ProcessadorResultado: Send {
    fn processar(&mut self, resultado: ResultadoColeta);
}

/// Processador padrão, usado no bootstrap até a lógica de decisão ser implementada.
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
}

impl MotorEventos {
    /// Constrói o Motor_Eventos com o processamento padrão (somente observação da chegada).
    pub fn new(conn: Connection) -> Self {
        Self::com_processador(conn, Box::new(ProcessadorNulo))
    }

    /// Permite injetar o processamento de cada item (usado pelos testes e pelas tarefas seguintes).
    ///
    /// As reconstruções de `EstadoServicos` e `AlertasAbertos` acontecem aqui, antes de
    /// `executar` começar a consumir o canal. Um erro de esquema/consulta é fatal no bootstrap:
    /// seguir com os mapas vazios faria o Núcleo perder a detecção de recuperação de um serviço
    /// que ficou bom enquanto ele estava fora do ar e reabrir um episódio já em andamento,
    /// duplicando o Alerta (design seção 5.1).
    pub fn com_processador(conn: Connection, processador: Box<dyn ProcessadorResultado>) -> Self {
        let estado_servicos = reconstruir_estado_servicos(&conn)
            .expect("falha ao reconstruir EstadoServicos do SQLite no bootstrap");
        let alertas_abertos = reconstruir_alertas_abertos(&conn)
            .expect("falha ao reconstruir AlertasAbertos do SQLite no bootstrap");

        Self {
            conn,
            alertas_abertos,
            estado_servicos,
            processador,
        }
    }

    /// Consome o canal em ordem de chegada, um item por vez, até todos os remetentes serem
    /// descartados. Chamada uma única vez, numa tarefa `tokio::spawn` de vida longa.
    pub async fn executar(&mut self, mut receptor: Receiver<ResultadoColeta>) {
        while let Some(resultado) = receptor.recv().await {
            self.processar(resultado);
        }
        debug!("Canal de coletas encerrado; Motor_Eventos finalizando");
    }

    /// Gate `EPISODIO`/`CONTAGEM` da seção 5.2 (Opção B) aplicado sobre um episódio reconstruído
    /// no bootstrap: se já existe um `Alerta` não resolvido para o par, um Evento repetido nunca
    /// abre outro — dentro da janela ele incrementa a `contagem` (no banco e no mapa), depois dela
    /// a contagem fica congelada. A criação de um episódio novo (ramo `NOVO`) e a resolução (nó
    /// `LIMPA`) pertencem às tarefas 3.6/3.7; sem entrada no mapa este método não faz nada.
    fn agrupar_em_alerta_aberto(&mut self, servico_id: i64, tipo_evento: &str) {
        let Some(alerta) = self
            .alertas_abertos
            .get_mut(&(servico_id, tipo_evento.to_string()))
        else {
            return;
        };

        if Instant::now() > alerta.fim_contagem {
            debug!(
                alerta_id = alerta.alerta_id,
                servico_id,
                tipo_evento,
                "Evento repetido após fim_contagem: contagem congelada, nenhum Alerta novo"
            );
            return;
        }

        let nova_contagem = alerta.contagem + 1;
        match self.conn.execute(
            "UPDATE alertas SET contagem = ?1 WHERE id = ?2 AND resolvido_em IS NULL",
            rusqlite::params![nova_contagem, alerta.alerta_id],
        ) {
            Ok(1) => {
                alerta.contagem = nova_contagem;
                debug!(
                    alerta_id = alerta.alerta_id,
                    servico_id,
                    tipo_evento,
                    contagem = nova_contagem,
                    "Evento repetido agrupado no Alerta aberto (janela de contagem vigente)"
                );
            }
            Ok(_) => error!(
                alerta_id = alerta.alerta_id,
                "o Alerta aberto reconstruído desapareceu do SQLite ao agrupar"
            ),
            Err(erro) => error!(
                alerta_id = alerta.alerta_id,
                erro = ?erro,
                "falha ao atualizar contagem do Alerta aberto ao agrupar"
            ),
        }
    }

    /// Único ponto onde um `ResultadoColeta` é tratado. A ordem é fixada pelo design seção 5.2:
    /// classificar com o estado anterior → registrar o Evento (nó `LOG`, sempre que houver
    /// transição) → agrupar num episódio já aberto → atualizar `EstadoServicos` → decisão de
    /// Alerta/efeitos (tarefas seguintes). Sem locks: este método só é chamado pelo único
    /// consumidor do canal.
    fn processar(&mut self, resultado: ResultadoColeta) {
        let anterior = self
            .estado_servicos
            .get(&resultado.servico_id)
            .cloned()
            .unwrap_or(UltimoResultadoConhecido::SemDados);
        let tipo_evento = classificar(&resultado.resultado, &anterior);

        // Nó `LOG`: grava ANTES de qualquer decisão de Alerta ou notificação, inclusive para
        // Eventos Informativos (Req 4.4/6.1). Um tipo sem transição (None) não gera linha alguma.
        if let Some(tipo_evento) = tipo_evento {
            match registrar_evento(&self.conn, &resultado, tipo_evento) {
                Ok(evento) => {
                    debug!(
                        evento_id = evento.id,
                        tipo_evento, "Evento classificado persistido antes da decisão de Alerta"
                    );

                    // Tarefa 3.5: o episódio aberto sobrevive ao restart e continua suprimindo
                    // novos Alertas — o Evento repetido é agrupado no Alerta reconstruído, nunca
                    // duplicado. Só agrupa depois de o Evento ter sido persistido (log first).
                    self.agrupar_em_alerta_aberto(resultado.servico_id, tipo_evento);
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

        // Ponto de extensão/observação: continua intacto para os testes e para as tarefas 3.5+.
        self.processador.processar(resultado);
    }

    pub fn alertas_abertos(&self) -> &AlertasAbertos {
        &self.alertas_abertos
    }

    pub fn estado_servicos(&self) -> &EstadoServicos {
        &self.estado_servicos
    }
}
