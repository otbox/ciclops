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

/// Alias histórico/alternativo do handler (mesma semântica).
pub fn handle(conn: &Connection, mensagem: &Mensagem) -> Mensagem {
    consultar_estado_estrutural_mensagem(conn, mensagem)
}

/// Alias alternativo.
pub fn tratar(conn: &Connection, mensagem: &Mensagem) -> Mensagem {
    consultar_estado_estrutural_mensagem(conn, mensagem)
}

/// Forma usada pelo servidor: devolve um vetor de respostas (0 ou 1 mensagem).
pub fn processar(conn: &Connection, mensagem: &Mensagem) -> Vec<Mensagem> {
    match mensagem {
        Mensagem::ConsultarEstadoEstrutural { .. } => {
            vec![consultar_estado_estrutural_mensagem(conn, mensagem)]
        }
        _ => Vec::new(),
    }
}

/// Variante que aceita uma conexão protegida por `Mutex`.
pub fn consultar_estado_estrutural_arc(
    conn: &Arc<Mutex<Connection>>,
    id: impl AsRef<str>,
    filtro: &FiltroEstadoEstrutural,
) -> Mensagem {
    let guard = conn.lock().unwrap();
    consultar_estado_estrutural(&guard, id, filtro)
}

/// Variante com `Mutex` e pedido em forma de `Mensagem`.
pub fn consultar_estado_estrutural_mensagem_arc(
    conn: &Arc<Mutex<Connection>>,
    mensagem: &Mensagem,
) -> Mensagem {
    let guard = conn.lock().unwrap();
    consultar_estado_estrutural_mensagem(&guard, mensagem)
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

    pub fn conexao(&self) -> Arc<Mutex<Connection>> {
        self.conn.clone()
    }

    pub fn consultar(
        &self,
        id: impl AsRef<str>,
        filtro: &FiltroEstadoEstrutural,
    ) -> Mensagem {
        consultar_estado_estrutural_arc(&self.conn, id, filtro)
    }

    pub fn consultar_estado_estrutural(
        &self,
        id: impl AsRef<str>,
        filtro: &FiltroEstadoEstrutural,
    ) -> Mensagem {
        self.consultar(id, filtro)
    }

    pub fn processar_mensagem(&self, mensagem: &Mensagem) -> Mensagem {
        consultar_estado_estrutural_mensagem_arc(&self.conn, mensagem)
    }

    pub fn processar(&self, mensagem: &Mensagem) -> Vec<Mensagem> {
        let resposta = self.processar_mensagem(mensagem);
        // Só devolve resposta para o pedido de consulta; demais mensagens não geram
        // resposta neste handler.
        match mensagem {
            Mensagem::ConsultarEstadoEstrutural { .. } => vec![resposta],
            _ => Vec::new(),
        }
    }
}

// Aliases de nomes possíveis esperados por testes/integração.
pub type ProcessadorConsultas = Consultas;
pub type HandlerConsultas = Consultas;
pub type ManipuladorConsultas = Consultas;
pub type ConsultasHandler = Consultas;
pub type EstadoEstruturalHandler = Consultas;

// Reexporta o tipo de filtro para conveniência.
pub use ciclops_ipc_proto::FiltroEstadoEstrutural as Filtro;