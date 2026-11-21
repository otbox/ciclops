//! Fluxo completo de pergunta por texto no quickbar (design seção 8.4).
//!
//! Ordem fixa dos passos, com ou sem provedor de LLM configurado:
//!
//! 1. O texto é classificado pelo fallback determinístico por padrão fixo
//!    ([`fallback::reconhecer_intencao`]). Nenhuma chamada de rede acontece aqui.
//! 2. Se nenhum padrão casar **e** houver provedor de LLM, a intenção é
//!    classificada por `nlu-client` (primeira chamada HTTP).
//! 3. O cliente envia `consultar_estado_estrutural` ao Núcleo, com o filtro
//!    derivado da intenção.
//! 4. O Núcleo responde `estado_estrutural` somente com fatos já observados.
//! 5. A resposta é formulada por template fixo (caminho de fallback) ou pela
//!    segunda chamada de `nlu-client` (caminho com LLM), sempre a partir dos
//!    fatos recebidos — nunca com um estado inventado (Requisito 3.2).
//! 6. O texto pronto é devolvido em [`RespostaFluxo`] para exibição na mesma
//!    janela. A entrega falada (`falar_resposta`) pertence à Task 6.15.
//!
//! Se o provedor falhar (indisponível, timeout, JSON inválido), o fluxo
//! degrada para o comportamento determinístico sem pânico: resposta fixa
//! [`fallback::RESPOSTA_NAO_ENTENDI`] quando não há intenção reconhecida, ou
//! template a partir dos fatos do Núcleo quando a intenção já foi classificada.

use std::fmt;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ciclops_ipc_proto::{Estado, EstadoServico, FiltroEstadoEstrutural, Mensagem};
use ciclops_nlu_client::IntencaoClassificada;

use crate::decisao::{self, Classificacao, ProvedorNlu};
use crate::fallback;

/// Tempo limite da troca de mensagens com o Núcleo. Evita travar a janela se o
/// socket parar de responder (Requisito 9.4).
const LIMITE_IPC: Duration = Duration::from_secs(5);

/// Resposta usada quando o LLM classifica a pergunta como fora do catálogo
/// fechado do Requisito 3: o cliente redireciona ao Chat_Contextual (Req. 12)
/// em vez de formular uma resposta de estado com dados insuficientes.
pub const RESPOSTA_FORA_DO_CATALOGO: &str =
    "essa pergunta está fora do catálogo de consultas de estado; use o Chat_Contextual no Console";

/// Origem da resposta, útil para a janela decidir como apresentá-la e para
/// verificar em teste que o LLM não foi chamado no caminho de fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrigemResposta {
    /// Padrão fixo reconhecido; nenhuma chamada de LLM.
    Fallback,
    /// Intenção classificada e resposta formulada (ou degradada a template) com LLM.
    Nlu,
    /// Sem padrão reconhecido e sem provedor de LLM disponível.
    SemEntendimento,
    /// Pergunta fora do catálogo fechado do Requisito 3.
    ForaDoCatalogo,
}

/// Texto pronto para exibição na mesma janela do quickbar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RespostaFluxo {
    pub texto: String,
    pub origem: OrigemResposta,
}

/// Fatos devolvidos pelo Núcleo em `estado_estrutural`: somente estados já
/// observados, sem prosa e sem inferência (design seção 8.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DadosEstado {
    pub servicos: Vec<EstadoServico>,
    pub nao_encontrado: Vec<String>,
}

impl DadosEstado {
    /// Formato dos fatos enviados à segunda chamada de LLM. Contém apenas o
    /// que veio do Núcleo; o prompt de `nlu-client` proíbe estados ausentes.
    pub fn como_json(&self) -> serde_json::Value {
        serde_json::json!({
            "servicos": self.servicos,
            "nao_encontrado": self.nao_encontrado,
        })
    }
}

/// Erros de transporte/protocolo do fluxo. Falhas do LLM não aparecem aqui:
/// elas são convertidas em resposta determinística (ver cabeçalho do módulo).
#[derive(Debug)]
pub enum ErroFluxo {
    Ipc(io::Error),
    Json(serde_json::Error),
    Protocolo(String),
}

impl fmt::Display for ErroFluxo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ipc(erro) => write!(f, "falha de IPC com o Núcleo: {erro}"),
            Self::Json(erro) => write!(f, "mensagem IPC inválida: {erro}"),
            Self::Protocolo(mensagem) => write!(f, "protocolo IPC inesperado: {mensagem}"),
        }
    }
}

impl std::error::Error for ErroFluxo {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Ipc(erro) => Some(erro),
            Self::Json(erro) => Some(erro),
            Self::Protocolo(_) => None,
        }
    }
}

impl From<io::Error> for ErroFluxo {
    fn from(erro: io::Error) -> Self {
        Self::Ipc(erro)
    }
}

impl From<serde_json::Error> for ErroFluxo {
    fn from(erro: serde_json::Error) -> Self {
        Self::Json(erro)
    }
}

/// Identificador único para correlacionar pedido e resposta no NDJSON.
/// Combina PID, nanossegundos desde a época e um contador — sem crate extra.
pub fn novo_id() -> String {
    static SEQUENCIA: AtomicU64 = AtomicU64::new(0);

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duracao| duracao.as_nanos())
        .unwrap_or(0);
    let sequencia = SEQUENCIA.fetch_add(1, Ordering::Relaxed);

    format!("quickbar-{}-{nanos}-{sequencia}", std::process::id())
}

/// Conexão NDJSON com o Núcleo, já separada em leitura e escrita.
///
/// Um `BufReader` próprio guarda bytes excedentes entre respostas, para que
/// duas consultas na mesma conexão não percam mensagens.
pub struct ConexaoNucleo {
    leitor: BufReader<UnixStream>,
    escritor: UnixStream,
}

impl ConexaoNucleo {
    /// Conecta ao socket do Núcleo no caminho dado (design seção 8.1).
    pub fn conectar(caminho: &Path) -> Result<Self, ErroFluxo> {
        Self::de_stream(UnixStream::connect(caminho)?)
    }

    /// Adapta uma conexão já aberta pelo binário (que conecta ao nascer).
    pub fn de_stream(stream: UnixStream) -> Result<Self, ErroFluxo> {
        stream.set_read_timeout(Some(LIMITE_IPC))?;
        stream.set_write_timeout(Some(LIMITE_IPC))?;
        let leitor = BufReader::new(stream.try_clone()?);
        Ok(Self {
            leitor,
            escritor: stream,
        })
    }

    /// Envia uma consulta com um `id` novo.
    pub fn consultar(&mut self, filtro: FiltroEstadoEstrutural) -> Result<DadosEstado, ErroFluxo> {
        self.consultar_com_id(&novo_id(), filtro)
    }

    /// Envia uma consulta com `id` explícito (útil para testar correlação).
    pub fn consultar_com_id(
        &mut self,
        id: &str,
        filtro: FiltroEstadoEstrutural,
    ) -> Result<DadosEstado, ErroFluxo> {
        let pedido = Mensagem::ConsultarEstadoEstrutural {
            id: id.to_string(),
            filtro,
        };
        enviar_mensagem(&mut self.escritor, &pedido)?;

        let mut linha = String::new();
        if self.leitor.read_line(&mut linha)? == 0 {
            return Err(ErroFluxo::Protocolo(
                "Núcleo fechou a conexão antes de responder".to_string(),
            ));
        }

        match serde_json::from_str::<Mensagem>(linha.trim())? {
            Mensagem::EstadoEstrutural {
                id: id_resposta,
                servicos,
                nao_encontrado,
            } => {
                if id_resposta != id {
                    return Err(ErroFluxo::Protocolo(format!(
                        "id da resposta ({id_resposta}) diverge do pedido ({id})"
                    )));
                }
                Ok(DadosEstado {
                    servicos,
                    nao_encontrado,
                })
            }
            Mensagem::Erro { mensagem, .. } => Err(ErroFluxo::Protocolo(format!(
                "Núcleo respondeu erro: {mensagem}"
            ))),
            outra => Err(ErroFluxo::Protocolo(format!(
                "esperava estado_estrutural, recebeu {outra:?}"
            ))),
        }
    }
}

/// Escreve uma mensagem como uma linha NDJSON terminada em `\n`.
fn enviar_mensagem(conexao: &mut UnixStream, mensagem: &Mensagem) -> io::Result<()> {
    let mut linha = serde_json::to_vec(mensagem)
        .map_err(|erro| io::Error::new(io::ErrorKind::InvalidData, erro))?;
    linha.push(b'\n');
    conexao.write_all(&linha)?;
    conexao.flush()
}

/// Filtro IPC derivado de uma intenção reconhecida pelo fallback (Req. 3.1).
fn filtro_da_intencao_fallback(intencao: &fallback::Intencao) -> FiltroEstadoEstrutural {
    match intencao {
        fallback::Intencao::EstadoServico { nome } => FiltroEstadoEstrutural::ServicoNome {
            servico_nome: nome.clone(),
        },
        fallback::Intencao::ResumoGeral | fallback::Intencao::ListaProblemas => {
            FiltroEstadoEstrutural::Todos { todos: true }
        }
    }
}

/// Filtro IPC derivado de uma intenção classificada pelo LLM (Req. 3.1).
fn filtro_da_intencao_nlu(intencao: &IntencaoClassificada) -> FiltroEstadoEstrutural {
    match intencao {
        IntencaoClassificada::EstadoServico { nome } => FiltroEstadoEstrutural::ServicoNome {
            servico_nome: nome.clone(),
        },
        IntencaoClassificada::ResumoGeral | IntencaoClassificada::ListaComProblema => {
            FiltroEstadoEstrutural::Todos { todos: true }
        }
        // Nunca chega aqui: `fora_do_catalogo` é redirecionado antes da consulta.
        IntencaoClassificada::ForaDoCatalogo => FiltroEstadoEstrutural::Todos { todos: true },
    }
}

/// Texto legível do estado do protocolo (design seção 9.2).
fn texto_estado(estado: Estado) -> &'static str {
    match estado {
        Estado::Verificando => "em verificação",
        Estado::Operacional => "operacional",
        Estado::ComProblema => "com problema",
        Estado::Indisponivel => "indisponível",
        Estado::FalhaVerificar => "com falha na verificação",
    }
}

/// Linha de template sugerida pela seção 8.4: `"{nome} está {estado} desde
/// {atualizado_em}"`. A hora da última verificação é obrigatória (Req. 3.3).
fn linha_servico(servico: &EstadoServico) -> String {
    format!(
        "{} está {} desde {}",
        servico.nome,
        texto_estado(servico.estado),
        servico.atualizado_em
    )
}

/// Verdadeiro quando o estado representa um problema agora.
fn com_problema(estado: Estado) -> bool {
    matches!(
        estado,
        Estado::ComProblema | Estado::Indisponivel | Estado::FalhaVerificar
    )
}

/// Template determinístico para uma intenção do fallback (sem LLM).
fn template_fallback(intencao: &fallback::Intencao, dados: &DadosEstado) -> String {
    match intencao {
        fallback::Intencao::EstadoServico { nome } => {
            let encontrados: Vec<String> = dados
                .servicos
                .iter()
                .filter(|servico| servico.nome.eq_ignore_ascii_case(nome))
                .map(linha_servico)
                .collect();

            let mut partes = encontrados;
            for ausente in dados
                .nao_encontrado
                .iter()
                .filter(|ausente| ausente.eq_ignore_ascii_case(nome))
            {
                partes.push(format!("não tenho esse dado: {ausente}"));
            }
            if partes.is_empty() {
                partes.push(format!("não tenho esse dado: {nome}"));
            }
            partes.join("; ")
        }
        fallback::Intencao::ResumoGeral => {
            if dados.servicos.is_empty() {
                "não há serviços com estado observado".to_string()
            } else {
                dados
                    .servicos
                    .iter()
                    .map(linha_servico)
                    .collect::<Vec<_>>()
                    .join("; ")
            }
        }
        fallback::Intencao::ListaProblemas => {
            let problemas: Vec<String> = dados
                .servicos
                .iter()
                .filter(|servico| com_problema(servico.estado))
                .map(linha_servico)
                .collect();
            if problemas.is_empty() {
                "não há serviços com problema agora".to_string()
            } else {
                problemas.join("; ")
            }
        }
    }
}

/// Template usado se a segunda chamada de LLM falhar: a intenção já foi
/// classificada, então ainda é possível responder com os fatos do Núcleo.
fn template_classificada(intencao: &IntencaoClassificada, dados: &DadosEstado) -> String {
    let equivalente = match intencao {
        IntencaoClassificada::EstadoServico { nome } => {
            fallback::Intencao::EstadoServico { nome: nome.clone() }
        }
        IntencaoClassificada::ResumoGeral => fallback::Intencao::ResumoGeral,
        IntencaoClassificada::ListaComProblema => fallback::Intencao::ListaProblemas,
        IntencaoClassificada::ForaDoCatalogo => return RESPOSTA_FORA_DO_CATALOGO.to_string(),
    };
    template_fallback(&equivalente, dados)
}

fn resposta_sem_entendimento() -> RespostaFluxo {
    RespostaFluxo {
        texto: fallback::RESPOSTA_NAO_ENTENDI.to_string(),
        origem: OrigemResposta::SemEntendimento,
    }
}

/// Executa o fluxo completo da seção 8.4 e devolve o texto a exibir na janela.
///
/// `nlu == None` representa "nenhum provedor de LLM configurado": nesse caso o
/// único caminho possível é o fallback determinístico. Um provedor informado é
/// chamado **somente** quando o fallback não reconhecer a pergunta.
pub async fn responder_pergunta<P: ProvedorNlu>(
    pergunta: &str,
    conexao: &mut ConexaoNucleo,
    nlu: Option<&P>,
) -> Result<RespostaFluxo, ErroFluxo> {
    // Passos 1–2: fallback primeiro; LLM apenas se não casar.
    let classificacao = match nlu {
        Some(provedor) => match decisao::classificar_pergunta(pergunta, provedor).await {
            Ok(classificacao) => classificacao,
            // Provedor indisponível: degrada sem travar e sem inventar estado.
            Err(_) => return Ok(resposta_sem_entendimento()),
        },
        None => match fallback::reconhecer_intencao(pergunta) {
            Some(intencao) => Classificacao::Fallback(intencao),
            None => return Ok(resposta_sem_entendimento()),
        },
    };

    // Pergunta aberta: o catálogo fechado do Requisito 3 não a cobre.
    if let Classificacao::Nlu(IntencaoClassificada::ForaDoCatalogo) = &classificacao {
        return Ok(RespostaFluxo {
            texto: RESPOSTA_FORA_DO_CATALOGO.to_string(),
            origem: OrigemResposta::ForaDoCatalogo,
        });
    }

    // Passos 3–4: fatos estruturados vindos do Núcleo, sem LLM do lado dele.
    let filtro = match &classificacao {
        Classificacao::Fallback(intencao) => filtro_da_intencao_fallback(intencao),
        Classificacao::Nlu(intencao) => filtro_da_intencao_nlu(intencao),
    };
    let dados = conexao.consultar(filtro)?;

    // Passo 5: template fixo no fallback; segunda chamada de LLM no outro caso.
    match classificacao {
        Classificacao::Fallback(intencao) => Ok(RespostaFluxo {
            texto: template_fallback(&intencao, &dados),
            origem: OrigemResposta::Fallback,
        }),
        Classificacao::Nlu(intencao) => {
            let fatos = dados.como_json();
            let texto = match nlu {
                Some(provedor) => match provedor.formular_resposta(&fatos).await {
                    Ok(texto) => texto,
                    // Formulação falhou: cai para o template com os fatos recebidos.
                    Err(_) => template_classificada(&intencao, &dados),
                },
                // Sem provedor não há classificação NLU; apenas defesa extra.
                None => template_classificada(&intencao, &dados),
            };
            Ok(RespostaFluxo {
                texto,
                origem: OrigemResposta::Nlu,
            })
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn filtro_estado_de_servico_usa_nome() {
        assert_eq!(
            filtro_da_intencao_fallback(&fallback::Intencao::EstadoServico {
                nome: "nginx".to_string()
            }),
            FiltroEstadoEstrutural::ServicoNome {
                servico_nome: "nginx".to_string()
            }
        );
    }

    #[test]
    fn filtros_de_resumo_e_lista_usam_todos() {
        assert_eq!(
            filtro_da_intencao_fallback(&fallback::Intencao::ResumoGeral),
            FiltroEstadoEstrutural::Todos { todos: true }
        );
        assert_eq!(
            filtro_da_intencao_fallback(&fallback::Intencao::ListaProblemas),
            FiltroEstadoEstrutural::Todos { todos: true }
        );
        assert_eq!(
            filtro_da_intencao_nlu(&IntencaoClassificada::ListaComProblema),
            FiltroEstadoEstrutural::Todos { todos: true }
        );
    }

    #[test]
    fn template_de_servico_inclui_ultima_verificacao() {
        let servico = EstadoServico {
            servico_id: 1,
            nome: "nginx".to_string(),
            estado: Estado::Operacional,
            motivo: None,
            atualizado_em: "2026-11-20T10:00:00-03:00".to_string(),
        };
        let dados = DadosEstado {
            servicos: vec![servico.clone()],
            nao_encontrado: Vec::new(),
        };
        assert_eq!(
            template_fallback(
                &fallback::Intencao::EstadoServico {
                    nome: "nginx".to_string()
                },
                &dados
            ),
            "nginx está operacional desde 2026-11-20T10:00:00-03:00"
        );
        assert_eq!(
            linha_servico(&servico),
            template_fallback(
                &fallback::Intencao::EstadoServico {
                    nome: "nginx".to_string()
                },
                &dados
            )
        );
    }

    #[test]
    fn template_de_servico_ausente_nao_inventa_estado() {
        let dados = DadosEstado {
            servicos: Vec::new(),
            nao_encontrado: vec!["postgres".to_string()],
        };
        let texto = template_fallback(
            &fallback::Intencao::EstadoServico {
                nome: "postgres".to_string(),
            },
            &dados,
        );
        assert_eq!(texto, "não tenho esse dado: postgres");
        for estado in [
            "operacional",
            "com problema",
            "indisponível",
            "em verificação",
            "falha na verificação",
        ] {
            assert!(!texto.contains(estado), "estado inventado: {estado}");
        }
    }

    #[test]
    fn template_de_lista_filtra_problemas() {
        let dados = DadosEstado {
            servicos: vec![
                EstadoServico {
                    servico_id: 1,
                    nome: "nginx".to_string(),
                    estado: Estado::Operacional,
                    motivo: None,
                    atualizado_em: "t1".to_string(),
                },
                EstadoServico {
                    servico_id: 2,
                    nome: "redis".to_string(),
                    estado: Estado::Indisponivel,
                    motivo: None,
                    atualizado_em: "t2".to_string(),
                },
            ],
            nao_encontrado: Vec::new(),
        };
        assert_eq!(
            template_fallback(&fallback::Intencao::ListaProblemas, &dados),
            "redis está indisponível desde t2"
        );
    }

    #[test]
    fn fatos_json_trazem_servicos_e_nao_encontrado() {
        let dados = DadosEstado {
            servicos: vec![EstadoServico {
                servico_id: 1,
                nome: "nginx".to_string(),
                estado: Estado::Operacional,
                motivo: None,
                atualizado_em: "t1".to_string(),
            }],
            nao_encontrado: vec!["redis".to_string()],
        };
        let valor = dados.como_json();
        assert_eq!(valor["servicos"][0]["nome"], "nginx");
        assert_eq!(valor["servicos"][0]["estado"], "operacional");
        assert_eq!(valor["nao_encontrado"][0], "redis");
    }

    #[test]
    fn novo_id_e_unico_e_correlacionavel() {
        let primeiro = novo_id();
        let segundo = novo_id();
        assert_ne!(primeiro, segundo);
        assert!(primeiro.starts_with(&format!("quickbar-{}", std::process::id())));
    }
}
