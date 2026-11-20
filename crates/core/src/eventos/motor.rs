//! Motor_Eventos: consumidor único e de vida longa do canal de coletas (design seção 5.1).
//!
//! Até 50 tarefas de Coletor produzem `ResultadoColeta` concorrentemente, mas nenhuma delas
//! toca `AlertasAbertos`, `EstadoServicos` ou as tabelas `eventos`/`alertas`. Esta tarefa é a
//! única a possuir esse estado e a conexão SQLite do caminho de decisão, que por isso não
//! precisa de `Mutex`/`RwLock`: a exclusividade vem de ser o único consumidor do canal.
//!
//! Esta é a base estrutural da tarefa 3.1. As tarefas seguintes (3.3 a 3.17) acrescentam
//! classificação, persistência, política e efeitos dentro deste mesmo consumidor; nenhuma delas
//! precisará introduzir lock compartilhado. A única leitura de SQLite fora do consumidor acontece
//! uma vez no bootstrap, para reconstruir `EstadoServicos` (design seção 5.1, tarefa 3.2).

use crate::modelo::{
    AlertasAbertos, EstadoColetado, EstadoServicos, ResultadoColeta, UltimoResultadoConhecido,
};
use rusqlite::{Connection, OptionalExtension};
use tokio::sync::mpsc::Receiver;
use tracing::debug;

/// Capacidade do canal único criado no bootstrap. Com no máximo 50 Coletores concorrentes,
/// 1024 resultados pendentes absorvem picos sem obrigar os produtores a esperar na maior parte
/// do tempo, mantendo backpressure se o consumidor ficar temporariamente atrasado.
pub const CAPACIDADE_CANAL: usize = 1024;

/// Ponto de extensão do processamento de cada `ResultadoColeta`.
///
/// A implementação padrão só registra a chegada do item (tarefa 3.1); as tarefas 3.3+ trocam
/// este passo pela classificação, persistência, política e efeitos, sempre dentro da única
/// tarefa consumidora. Os testes injetam um processador que observa o que foi entregue.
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

/// Único dono do estado do caminho de decisão; não é compartilhado com nenhuma outra tarefa.
pub struct MotorEventos {
    /// Conexão exclusiva do caminho de decisão. Usada na reconstrução inicial (antes de entrar
    /// no struct); a tarefa 3.4 passará a gravar `eventos` e `alertas` aqui, sem
    /// `Arc<Mutex<Connection>>`.
    #[allow(dead_code)]
    conn: Connection,
    /// Episódios de Alerta ainda não resolvidos — reconstruído do SQLite na tarefa 3.5.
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
    /// A reconstrução de `EstadoServicos` acontece aqui, antes de `executar` começar a consumir
    /// o canal. Um erro de esquema/consulta é fatal no bootstrap: seguir com o mapa vazio faria
    /// o Núcleo perder a detecção de recuperação de um serviço que ficou bom enquanto ele estava
    /// fora do ar (design seção 5.1).
    pub fn com_processador(conn: Connection, processador: Box<dyn ProcessadorResultado>) -> Self {
        let estado_servicos = reconstruir_estado_servicos(&conn)
            .expect("falha ao reconstruir EstadoServicos do SQLite no bootstrap");

        Self {
            conn,
            alertas_abertos: AlertasAbertos::new(),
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

    /// Único ponto onde um `ResultadoColeta` é tratado. As próximas tarefas estendem aqui,
    /// sempre com `&mut self` e sem locks sobre os mapas.
    fn processar(&mut self, resultado: ResultadoColeta) {
        self.processador.processar(resultado);
    }

    pub fn alertas_abertos(&self) -> &AlertasAbertos {
        &self.alertas_abertos
    }

    pub fn estado_servicos(&self) -> &EstadoServicos {
        &self.estado_servicos
    }
}
