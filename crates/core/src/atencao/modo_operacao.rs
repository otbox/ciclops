//! Modo_Operação em memória e gate `MODOSUP` (design seção 5.2, Requisitos 7.1–7.4).
//!
//! O modo atual (Normal/Concentração/Silencioso) vive em memória, é lido de `configuracoes`
//! no bootstrap (padrão Normal) e pode ser alterado em tempo de execução. A decisão de supressão
//! (`MODOSUP`) é uma função pura sobre `(ModoOperacao, Severidade)`, testável sem I/O.
//!
//! Mudar o modo não emite nada por si só e não altera o campo `manifestado` de Alertas já
//! abertos (Requisito 7.4): o novo modo só se aplica aos Eventos seguintes — a manifestação
//! tardia de um Alerta ainda não manifestado é decidida pela Task 3.6.
//!
//! Quando uma conexão de persistência é ligada ([`ModoOperacaoMemoria::com_persistencia`]),
//! [`ModoOperacaoMemoria::definir`] também grava a escolha na chave `modo_operacao` (Task 3.22),
//! para que um reinício do Núcleo recarregue o modo. A gravação é best-effort: falha é registrada
//! em log e nunca impede a troca em memória.

use crate::modelo::{ModoOperacao, Severidade};
use rusqlite::Connection;
use std::sync::{Arc, Mutex, RwLock};
use tracing::error;

/// Chave usada na tabela `configuracoes` para persistir o modo atual (design seção 9.2).
pub const CHAVE_MODO_OPERACAO: &str = "modo_operacao";

/// Gate `MODOSUP` (design seção 5.2): o Modo_Operação suprime esta Severidade agora?
///
/// - Normal: não suprime nada.
/// - Concentração: suprime Relevante (Crítico é mantido).
/// - Silencioso: suprime Informativo e Relevante (Crítico é mantido).
pub fn modosup(modo: ModoOperacao, severidade: Severidade) -> bool {
    match modo {
        ModoOperacao::Normal => false,
        ModoOperacao::Concentracao => severidade == Severidade::Relevante,
        ModoOperacao::Silencioso => {
            severidade == Severidade::Informativo || severidade == Severidade::Relevante
        }
    }
}

/// Lê o Modo_Operação de `configuracoes` (padrão Normal se ausente/inválido).
pub fn carregar_modo_operacao(conn: &Connection) -> ModoOperacao {
    conn.query_row(
        "SELECT valor_json FROM configuracoes WHERE chave = ?1",
        [CHAVE_MODO_OPERACAO],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .and_then(|valor| serde_json::from_str::<ModoOperacao>(&valor).ok())
    .unwrap_or(ModoOperacao::Normal)
}

/// Persiste o modo atual em `configuracoes` (upsert).
pub fn salvar_modo_operacao(conn: &Connection, modo: ModoOperacao) -> Result<(), rusqlite::Error> {
    let valor = serde_json::to_string(&modo).expect("ModoOperacao é serializável como string JSON");
    conn.execute(
        "INSERT INTO configuracoes (chave, valor_json) VALUES (?1, ?2)
         ON CONFLICT(chave) DO UPDATE SET valor_json = excluded.valor_json",
        rusqlite::params![CHAVE_MODO_OPERACAO, valor],
    )?;
    Ok(())
}

/// Contêiner thread-safe para o Modo_Operação atual (padrão Normal).
#[derive(Clone)]
pub struct ModoOperacaoMemoria {
    interno: Arc<RwLock<ModoOperacao>>,
    /// Conexão dedicada para a persistência da troca de modo (Task 3.22).
    ///
    /// `Mutex` porque `Connection` é `Send`, mas não `Sync`. É um lock **distinto** do `RwLock`
    /// do estado: assim a escrita síncrita no SQLite nunca bloqueia quem chama `atual()`.
    persistencia: Option<Arc<Mutex<Connection>>>,
}

impl Default for ModoOperacaoMemoria {
    fn default() -> Self {
        Self::new()
    }
}

impl ModoOperacaoMemoria {
    pub fn new() -> Self {
        Self {
            interno: Arc::new(RwLock::new(ModoOperacao::Normal)),
            persistencia: None,
        }
    }

    /// Bootstrap: lê o modo de `configuracoes` (padrão Normal se ausente/inválido).
    pub fn bootstrap(conn: &Connection) -> Self {
        Self {
            interno: Arc::new(RwLock::new(carregar_modo_operacao(conn))),
            persistencia: None,
        }
    }

    /// Liga a persistência em `configuracoes`: a partir daqui, `definir` também grava o modo
    /// na chave `modo_operacao` (Task 3.22). Todos os clones partilham a mesma conexão.
    pub fn com_persistencia(self, persistencia: Arc<Mutex<Connection>>) -> Self {
        Self {
            persistencia: Some(persistencia),
            ..self
        }
    }

    /// Modo atual em memória.
    pub fn atual(&self) -> ModoOperacao {
        *self.interno.read().unwrap_or_else(|erro| erro.into_inner())
    }

    /// Altera o modo em memória: aplica-se aos Eventos seguintes, sem emitir nada.
    ///
    /// O valor em memória é publicado **antes** da escrita no SQLite e o guard do `RwLock` é
    /// solto logo em seguida (Requisito 7.4): os Eventos seguintes já veem o novo modo mesmo
    /// que a persistência falhe ou esteja lenta. A falha de gravação é apenas registrada em log.
    pub fn definir(&self, modo: ModoOperacao) {
        {
            let mut guard = self.interno.write().unwrap_or_else(|erro| erro.into_inner());
            *guard = modo;
        } // guard solto aqui — nunca mantido durante a escrita no banco
        self.persistir(modo);
    }

    /// Grava o modo em `configuracoes` (best-effort): nunca faz panic nem derruba o chamador.
    fn persistir(&self, modo: ModoOperacao) {
        let Some(persistencia) = &self.persistencia else {
            return;
        };
        let conn = match persistencia.lock() {
            Ok(conn) => conn,
            Err(erro) => {
                error!(erro = %erro, "Lock de persistência do Modo_Operação envenenado");
                return;
            }
        };
        if let Err(erro) = salvar_modo_operacao(&conn, modo) {
            error!(
                erro = %erro,
                modo = modo.as_str(),
                "Falha ao persistir o Modo_Operação em configuracoes"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modelo::AlertaAberto;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// Dois acessos ao mesmo banco em memória com cache partilhado: um fica com o contêiner
    /// (persistência), o outro simula a conexão fresh de um reinício do Núcleo.
    fn abrir_banco_compartilhado(nome: &str) -> (Connection, Connection) {
        let uri = format!("file:ciclops_task322_{nome}?mode=memory&cache=shared");
        let mut conn_teste = Connection::open(&uri).expect("abrir conexão de teste");
        crate::persistencia::obter_migracoes()
            .to_latest(&mut conn_teste)
            .expect("aplicar migrações");
        let conn_persistencia = Connection::open(&uri).expect("abrir conexão de persistência");
        (conn_teste, conn_persistencia)
    }

    #[test]
    fn modosup_normal_nao_suprime_nada() {
        for sev in [Severidade::Informativo, Severidade::Relevante, Severidade::Critico] {
            assert!(!modosup(ModoOperacao::Normal, sev));
        }
    }

    #[test]
    fn modosup_concentracao_suprime_relevante_mantem_critico() {
        assert!(modosup(ModoOperacao::Concentracao, Severidade::Relevante));
        assert!(!modosup(ModoOperacao::Concentracao, Severidade::Critico));
        assert!(!modosup(ModoOperacao::Concentracao, Severidade::Informativo));
    }

    #[test]
    fn modosup_silencioso_suprime_informativo_e_relevante_mantem_critico() {
        assert!(modosup(ModoOperacao::Silencioso, Severidade::Informativo));
        assert!(modosup(ModoOperacao::Silencioso, Severidade::Relevante));
        assert!(!modosup(ModoOperacao::Silencioso, Severidade::Critico));
    }

    #[test]
    fn bootstrap_le_configuracoes_com_padrao_normal() {
        let conn = crate::persistencia::abrir_conexao_memoria().unwrap();
        assert_eq!(ModoOperacaoMemoria::bootstrap(&conn).atual(), ModoOperacao::Normal);

        salvar_modo_operacao(&conn, ModoOperacao::Concentracao).unwrap();
        assert_eq!(
            ModoOperacaoMemoria::bootstrap(&conn).atual(),
            ModoOperacao::Concentracao
        );
    }

    #[test]
    fn bootstrap_padrao_normal_quando_valor_invalido() {
        let conn = crate::persistencia::abrir_conexao_memoria().unwrap();
        conn.execute(
            "INSERT INTO configuracoes (chave, valor_json) VALUES (?1, ?2)",
            rusqlite::params![CHAVE_MODO_OPERACAO, "\"lixo\""],
        )
        .unwrap();
        assert_eq!(carregar_modo_operacao(&conn), ModoOperacao::Normal);
    }

    #[test]
    fn runtime_change_aplica_a_eventos_seguintes_sem_efeito_retroativo() {
        let agora = Instant::now();
        let alerta = AlertaAberto {
            alerta_id: 1,
            contagem: 1,
            inicio_contagem: agora,
            fim_contagem: agora,
            manifestado: false,
        };

        let modo = ModoOperacaoMemoria::new();
        assert_eq!(modo.atual(), ModoOperacao::Normal);

        // Sob Concentração, o evento seguinte de um Relevante é suprimido.
        modo.definir(ModoOperacao::Concentracao);
        assert_eq!(modo.atual(), ModoOperacao::Concentracao);
        assert!(modosup(modo.atual(), Severidade::Relevante));
        assert!(!alerta.manifestado);

        // Voltar a Normal não rebaixa (nem eleva) o manifestado do Alerta já aberto:
        // a manifestação tardia pertence à Task 3.6, disparada pelo próximo Evento.
        modo.definir(ModoOperacao::Normal);
        assert!(!modosup(modo.atual(), Severidade::Relevante));
        assert!(!alerta.manifestado);

        // Clone compartilha o mesmo estado em memória entre subsistemas.
        let clone = modo.clone();
        clone.definir(ModoOperacao::Silencioso);
        assert_eq!(modo.atual(), ModoOperacao::Silencioso);
    }

    #[test]
    fn definir_persiste_e_reinicio_relê_o_modo() {
        let (conn_teste, conn_persistencia) = abrir_banco_compartilhado("reinicio");
        let memoria = ModoOperacaoMemoria::bootstrap(&conn_teste)
            .com_persistencia(Arc::new(Mutex::new(conn_persistencia)));
        assert_eq!(memoria.atual(), ModoOperacao::Normal);

        // Mesmo caminho usado pela ação do menu da bandeja.
        memoria.definir(ModoOperacao::Concentracao);

        let valor_json: String = conn_teste
            .query_row(
                "SELECT valor_json FROM configuracoes WHERE chave = ?1",
                [CHAVE_MODO_OPERACAO],
                |row| row.get(0),
            )
            .expect("modo persistido em configuracoes");
        assert_eq!(valor_json, "\"concentracao\"");

        // Conexão nova + novo contêiner: simula o bootstrap após reiniciar o Núcleo.
        let conn_reinicio =
            Connection::open("file:ciclops_task322_reinicio?mode=memory&cache=shared").unwrap();
        assert_eq!(
            ModoOperacaoMemoria::bootstrap(&conn_reinicio).atual(),
            ModoOperacao::Concentracao
        );
    }

    #[test]
    fn definir_sobrescreve_valor_persistido_existente() {
        let (conn_teste, conn_persistencia) = abrir_banco_compartilhado("sobrescrita");
        salvar_modo_operacao(&conn_teste, ModoOperacao::Normal).unwrap();
        let memoria = ModoOperacaoMemoria::bootstrap(&conn_teste)
            .com_persistencia(Arc::new(Mutex::new(conn_persistencia)));

        memoria.definir(ModoOperacao::Silencioso);
        assert_eq!(
            carregar_modo_operacao(&conn_teste),
            ModoOperacao::Silencioso
        );

        let total: i64 = conn_teste
            .query_row(
                "SELECT COUNT(*) FROM configuracoes WHERE chave = ?1",
                [CHAVE_MODO_OPERACAO],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(total, 1, "a troca deve atualizar a linha, não duplicá-la");
    }

    #[test]
    fn valor_persistido_ausente_ou_invalido_cai_em_normal() {
        let (conn_teste, _) = abrir_banco_compartilhado("ausente_invalido");
        assert_eq!(carregar_modo_operacao(&conn_teste), ModoOperacao::Normal);

        conn_teste
            .execute(
                "INSERT INTO configuracoes (chave, valor_json) VALUES (?1, ?2)",
                rusqlite::params![CHAVE_MODO_OPERACAO, "\"lixo\""],
            )
            .unwrap();
        assert_eq!(carregar_modo_operacao(&conn_teste), ModoOperacao::Normal);
        assert_eq!(
            ModoOperacaoMemoria::bootstrap(&conn_teste).atual(),
            ModoOperacao::Normal
        );
    }

    #[test]
    fn definir_mantem_troca_em_memoria_quando_gravacao_falha() {
        let (conn_teste, conn_persistencia) = abrir_banco_compartilhado("falha_gravacao");
        // Sem a tabela, `salvar_modo_operacao` falha — o erro deve ser só logado.
        conn_teste.execute_batch("DROP TABLE configuracoes;").unwrap();
        let memoria = ModoOperacaoMemoria::bootstrap(&conn_teste)
            .com_persistencia(Arc::new(Mutex::new(conn_persistencia)));

        memoria.definir(ModoOperacao::Silencioso);

        assert_eq!(memoria.atual(), ModoOperacao::Silencioso);
        assert!(modosup(memoria.atual(), Severidade::Relevante));
    }

    #[test]
    fn definir_nao_bloqueia_leitura_do_estado_durante_gravacao() {
        let (conn_teste, conn_persistencia) = abrir_banco_compartilhado("sem_bloqueio");
        let persistencia = Arc::new(Mutex::new(conn_persistencia));
        let memoria = ModoOperacaoMemoria::new().com_persistencia(persistencia.clone());

        // Mantém a conexão ocupada: a escrita de `definir` fica presa neste mutex.
        let trava = persistencia.lock().unwrap();
        let memoria_escrita = memoria.clone();
        let (tx_escrita, rx_escrita) = mpsc::channel();
        std::thread::spawn(move || {
            memoria_escrita.definir(ModoOperacao::Silencioso);
            let _ = tx_escrita.send(());
        });

        // O novo modo precisa estar visível ANTES de a escrita no SQLite terminar.
        let memoria_leitura = memoria.clone();
        let (tx_leitura, rx_leitura) = mpsc::channel();
        std::thread::spawn(move || loop {
            if memoria_leitura.atual() == ModoOperacao::Silencioso {
                let _ = tx_leitura.send(());
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        });
        rx_leitura
            .recv_timeout(Duration::from_secs(2))
            .expect("atual() bloqueou durante a escrita no banco");
        assert!(
            rx_escrita.recv_timeout(Duration::from_millis(50)).is_err(),
            "a escrita ainda deveria estar presa no mutex da conexão"
        );

        drop(trava);
        rx_escrita
            .recv_timeout(Duration::from_secs(2))
            .expect("a escrita deve terminar ao liberar a conexão");
        assert_eq!(
            carregar_modo_operacao(&conn_teste),
            ModoOperacao::Silencioso
        );
    }
}
