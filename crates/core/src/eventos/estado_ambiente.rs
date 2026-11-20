use crate::modelo::EstadoServicoTexto;
use chrono::Utc;
use rusqlite::Connection;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EstadoServicoAtual {
    pub servico_id: i64,
    pub estado: EstadoServicoTexto,
    pub motivo: Option<String>,
    pub atualizado_em: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumoAmbiente {
    pub total_servicos: usize,
    pub operacionais: usize,
    pub com_problema: usize,
    pub indisponiveis: usize,
    pub falha_verificar: usize,
    pub verificando: usize,
    pub tudo_operacional: bool,
}

#[derive(Clone, Default)]
pub struct EstadoAmbiente {
    memoria: Arc<RwLock<HashMap<i64, EstadoServicoAtual>>>,
}

impl EstadoAmbiente {
    pub fn new() -> Self {
        Self {
            memoria: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Grava e atualiza o estado de um serviço como 'verificando'
    pub fn definir_verificando(&self, servico_id: i64, conn: &Connection) -> Result<(), rusqlite::Error> {
        let agora = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO estado_servico (servico_id, estado, motivo, atualizado_em)
             VALUES (?1, 'verificando', NULL, ?2)
             ON CONFLICT(servico_id) DO UPDATE SET
             estado = 'verificando',
             motivo = NULL,
             atualizado_em = ?2",
            rusqlite::params![servico_id, agora],
        )?;

        let mut lock = self.memoria.write().unwrap();
        lock.insert(
            servico_id,
            EstadoServicoAtual {
                servico_id,
                estado: EstadoServicoTexto::Verificando,
                motivo: None,
                atualizado_em: agora,
            },
        );
        Ok(())
    }

    /// Atualiza o estado do serviço após conclusão da verificação
    pub fn atualizar(
        &self,
        servico_id: i64,
        estado: EstadoServicoTexto,
        motivo: Option<String>,
        conn: &Connection,
    ) -> Result<(), rusqlite::Error> {
        let agora = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT INTO estado_servico (servico_id, estado, motivo, atualizado_em)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(servico_id) DO UPDATE SET
             estado = ?2,
             motivo = ?3,
             atualizado_em = ?4",
            rusqlite::params![servico_id, estado.as_str(), motivo, agora],
        )?;

        let mut lock = self.memoria.write().unwrap();
        lock.insert(
            servico_id,
            EstadoServicoAtual {
                servico_id,
                estado,
                motivo,
                atualizado_em: agora,
            },
        );
        Ok(())
    }

    pub fn obter(&self, servico_id: i64) -> Option<EstadoServicoAtual> {
        let lock = self.memoria.read().unwrap();
        lock.get(&servico_id).cloned()
    }

    pub fn obter_resumo(&self) -> ResumoAmbiente {
        let lock = self.memoria.read().unwrap();
        let total = lock.len();
        let mut operacionais = 0;
        let mut com_problema = 0;
        let mut indisponiveis = 0;
        let mut falha_verificar = 0;
        let mut verificando = 0;

        for item in lock.values() {
            match item.estado {
                EstadoServicoTexto::Operacional => operacionais += 1,
                EstadoServicoTexto::ComProblema => com_problema += 1,
                EstadoServicoTexto::Indisponivel => indisponiveis += 1,
                EstadoServicoTexto::FalhaVerificar => falha_verificar += 1,
                EstadoServicoTexto::Verificando => verificando += 1,
            }
        }

        // Requisito 1.2 / 1.3 / 1.5: NUNCA afirma "tudo operacional" se houver algum
        // serviço ainda em 'verificando', com falha ou problema
        let tudo_operacional = total > 0
            && operacionais == total
            && verificando == 0
            && falha_verificar == 0
            && com_problema == 0
            && indisponiveis == 0;

        ResumoAmbiente {
            total_servicos: total,
            operacionais,
            com_problema,
            indisponiveis,
            falha_verificar,
            verificando,
            tudo_operacional,
        }
    }
}
