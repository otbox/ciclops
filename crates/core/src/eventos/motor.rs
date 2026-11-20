//! Motor_Eventos: consumidor único e de vida longa do canal de coletas (design seção 5.1).
//!
//! Até 50 tarefas de Coletor produzem `ResultadoColeta` concorrentemente, mas nenhuma delas
//! toca `AlertasAbertos`, `EstadoServicos` ou as tabelas `eventos`/`alertas`. Esta tarefa é a
//! única a possuir esse estado e a conexão SQLite do caminho de decisão, que por isso não
//! precisa de `Mutex`/`RwLock`: a exclusividade vem de ser o único consumidor do canal.
//!
//! Esta é a base estrutural da tarefa 3.1. As tarefas seguintes (3.2 a 3.17) acrescentam
//! reconstrução de estado, classificação, persistência, política e efeitos dentro deste mesmo
//! consumidor; nenhuma delas precisará introduzir lock compartilhado.

use crate::modelo::{AlertasAbertos, EstadoServicos, ResultadoColeta};
use rusqlite::Connection;
use tokio::sync::mpsc::Receiver;
use tracing::debug;

/// Capacidade do canal único criado no bootstrap. Com no máximo 50 Coletores concorrentes,
/// 1024 resultados pendentes absorvem picos sem obrigar os produtores a esperar na maior parte
/// do tempo, mantendo backpressure se o consumidor ficar temporariamente atrasado.
pub const CAPACIDADE_CANAL: usize = 1024;

/// Ponto de extensão do processamento de cada `ResultadoColeta`.
///
/// A implementação padrão só registra a chegada do item (tarefa 3.1); as tarefas 3.2+ trocam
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

/// Único dono do estado do caminho de decisão; não é compartilhado com nenhuma outra tarefa.
pub struct MotorEventos {
    /// Conexão exclusiva do caminho de decisão. A tarefa 3.4 passará a gravar `eventos` e
    /// `alertas` aqui, sem `Arc<Mutex<Connection>>`.
    #[allow(dead_code)]
    conn: Connection,
    /// Episódios de Alerta ainda não resolvidos — reconstruído do SQLite na tarefa 3.5.
    alertas_abertos: AlertasAbertos,
    /// Último resultado conhecido por Serviço_Monitorado — reconstruído na tarefa 3.2.
    estado_servicos: EstadoServicos,
    processador: Box<dyn ProcessadorResultado>,
}

impl MotorEventos {
    /// Constrói o Motor_Eventos com o processamento padrão (somente observação da chegada).
    pub fn new(conn: Connection) -> Self {
        Self::com_processador(conn, Box::new(ProcessadorNulo))
    }

    /// Permite injetar o processamento de cada item (usado pelos testes e pelas tarefas seguintes).
    pub fn com_processador(conn: Connection, processador: Box<dyn ProcessadorResultado>) -> Self {
        Self {
            conn,
            alertas_abertos: AlertasAbertos::new(),
            estado_servicos: EstadoServicos::new(),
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
