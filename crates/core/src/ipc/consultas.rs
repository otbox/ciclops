//! Handler da consulta `consultar_estado_estrutural` / resposta `estado_estrutural`
//! (design seção 8.1, Requisitos 3.1, 3.2 e 3.3).
//!
//! O Núcleo nunca inventa estado: a resposta é montada exclusivamente a partir do
//! que já está persistido em `estado_servico` (fatos observados pelos Coletores),
//! associado a `servicos_monitorados`. Quando `filtro.servico_nome` não casa com
//! nenhum serviço cadastrado, `servicos` vem vazio e `nao_encontrado` lista o nome
//! pedido — nunca um estado inferido.

use ciclops_ipc_proto::{
    Estado as EstadoIpc, EstadoServico as EstadoServicoIpc, FiltroEstadoEstrutural, Mensagem,
};
use rusqlite::Connection;
use std::sync::{Arc, Mutex};
use tracing::debug;

/// Converte o estado textual persistido (`estado_servico.estado`) no enum do protocolo.
fn estado_de_texto(texto: &str) -> EstadoIpc {
    match texto {
        "verificando" => EstadoIpc::Verificando,
        "operacional" => EstadoIpc::Operacional,
        "com_problema" => EstadoIpc::ComProblema,
        "indisponivel" => EstadoIpc::Indisponivel,
        "falha_verificar" => EstadoIpc::FalhaVerificar,
        _ => EstadoIpc::Verificando,
    }
}

/// Lê do banco os serviços cujo estado já foi observado, aplicando o filtro pedido.
fn carregar_servicos(
    conn: &Connection,
    filtro: &FiltroEstadoEstrutural,
) -> (Vec<EstadoServicoIpc>, Vec<String>) {
    match filtro {
        FiltroEstadoEstrutural::ServicoNome { servico_nome } => {
            let mut stmt = match conn.prepare(
                "SELECT s.id, s.nome, e.estado, e.motivo, e.atualizado_em
                 FROM servicos_monitorados s
                 JOIN estado_servico e ON e.servico_id = s.id
                 WHERE LOWER(s.nome) = LOWER(?1)
                 ORDER BY s.id ASC",
            ) {
                Ok(s) => s,
                Err(erro) => {
                    debug!(%erro, "falha ao preparar consulta de estado estrutural");
                    return (Vec::new(), vec![servico_nome.clone()]);
                }
            };

            let linhas = stmt.query_map([servico_nome], |linha| {
                let servico_id: i64 = linha.get(0)?;
                let nome: String = linha.get(1)?;
                let estado_texto: String = linha.get(2)?;
                let motivo: Option<String> = linha.get(3)?;
                let atualizado_em: String = linha.get(4)?;
                Ok(EstadoServicoIpc {
                    servico_id,
                    nome,
                    estado: estado_de_texto(&estado_texto),
                    motivo,
                    atualizado_em,
                })
            });

            let mut servicos = Vec::new();
            if let Ok(linhas) = linhas {
                for item in linhas.flatten() {
                    servicos.push(item);
                }
            }

            let nao_encontrado = if servicos.is_empty() {
                vec![servico_nome.clone()]
            } else {
                Vec::new()
            };
            (servicos, nao_encontrado)
        }
        FiltroEstadoEstrutural::Todos { .. } => {
            let mut stmt = match conn.prepare(
                "SELECT s.id, s.nome, e.estado, e.motivo, e.atualizado_em
                 FROM servicos_monitorados s
                 JOIN estado_servico e ON e.servico_id = s.id
                 ORDER BY s.id ASC",
            ) {
                Ok(s) => s,
                Err(erro) => {
                    debug!(%erro, "falha ao preparar consulta de estado estrutural (todos)");
                    return (Vec::new(), Vec::new());
                }
            };

            let linhas = stmt.query_map([], |linha| {
                let servico_id: i64 = linha.get(0)?;
                let nome: String = linha.get(1)?;
                let estado_texto: String = linha.get(2)?;
                let motivo: Option<String> = linha.get(3)?;
                let atualizado_em: String = linha.get(4)?;
                Ok(EstadoServicoIpc {
                    servico_id,
                    nome,
                    estado: estado_de_texto(&estado_texto),
                    motivo,
                    atualizado_em,
                })
            });

            let mut servicos = Vec::new();
            if let Ok(linhas) = linhas {
                for item in linhas.flatten() {
                    servicos.push(item);
                }
            }
            (servicos, Vec::new())
        }
    }
}

/// Handler principal: recebe a conexão (ou o estado já carregado) e o pedido, devolvendo
/// a mensagem de resposta `estado_estrutural` com o `id` ecoado.
pub fn consultar_estado_estrutural(
    conn: &Connection,
    id: impl AsRef<str>,
    filtro: &FiltroEstadoEstrutural,
) -> Mensagem {
    let id = id.as_ref().to_string();
    let (servicos, nao_encontrado) = carregar_servicos(conn, filtro);
    Mensagem::EstadoEstrutural {
        id,
        servicos,
        nao_encontrado,
    }
}

/// Variante que aceita o pedido já na forma de `Mensagem`, extraindo `id` e `filtro`.
pub fn consultar_estado_estrutural_mensagem(conn: &Connection, mensagem: &Mensagem) -> Mensagem {
    match mensagem {
        Mensagem::ConsultarEstadoEstrutural { id, filtro } => {
            consultar_estado_estrutural(conn, id, filtro)
        }
        outro => Mensagem::Erro {
            id: id_de_mensagem(outro).to_string(),
            mensagem: "mensagem não é consultar_estado_estrutural".to_string(),
        },
    }
}

fn id_de_mensagem(mensagem: &Mensagem) -> &str {
    match mensagem {
        Mensagem::ComandoTexto { id, .. }
        | Mensagem::Resposta { id, .. }
        | Mensagem::ComandoVozTranscrito { id, .. }
        | Mensagem::FalarResposta { id, .. }
        | Mensagem::ConsultarEstadoEstrutural { id, .. }
        | Mensagem::EstadoEstrutural { id, .. }
        | Mensagem::ConsultaContexto { id, .. }
        | Mensagem::ContextoEvento { id, .. }
        | Mensagem::TreinarPalavraChave { id, .. }
        | Mensagem::PalavraChaveTreinada { id, .. }
        | Mensagem::ListarPermissoes { id, .. }
        | Mensagem::PermissoesPorIntegracao { id, .. }
        | Mensagem::DesabilitarIntegracao { id, .. }
        | Mensagem::IntegracaoDesabilitada { id, .. }
        | Mensagem::Erro { id, .. } => id,
        _ => "",
    }
}

/// Estrutura que encapsula uma conexão e pode ser usada como "handler" pelo servidor.
#[derive(Clone)]
pub struct Consultas {
    conn: Arc<Mutex<Connection>>,
}

impl Consultas {
    pub fn new(conn: Arc<Mutex<Connection>>) -> Self {
        Self { conn }
    }

    pub fn com_conexao(conn: Connection) -> Self {
        Self {
            conn: Arc::new(Mutex::new(conn)),
        }
    }

    /// Devolve a conexão compartilhada para handlers que persistem configurações no
    /// mesmo banco (5.13 — preferência de voz). Não expõe escrita direta: o `Mutex`
    /// continua protegendo o acesso.
    pub fn conexao(&self) -> Arc<Mutex<Connection>> {
        self.conn.clone()
    }

    /// Forma usada pelo servidor: devolve um vetor de respostas (0 ou 1 mensagem).
    /// Só o pedido de consulta gera resposta; demais mensagens não são tratadas aqui.
    pub fn processar(&self, mensagem: &Mensagem) -> Vec<Mensagem> {
        match mensagem {
            Mensagem::ConsultarEstadoEstrutural { .. } => {
                let guard = self.conn.lock().unwrap();
                vec![consultar_estado_estrutural_mensagem(&guard, mensagem)]
            }
            _ => Vec::new(),
        }
    }
}

// Reexporta o tipo de filtro para conveniência.
pub use ciclops_ipc_proto::FiltroEstadoEstrutural as Filtro;