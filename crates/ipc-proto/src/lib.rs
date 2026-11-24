//! Catálogo de mensagens do IPC entre o Núcleo e as superfícies (design seção 8.1 —
//! "Transporte e protocolo").
//!
//! Protocolo NDJSON (design seção 8.1): cada mensagem é um objeto JSON delimitado por
//! `\n`; serde_json escapa qualquer `\n` literal dentro de strings, então um objeto
//! nunca é dividido por um `\n` não controlado.
//!
//! Cada mensagem tem o campo discriminador `tipo`; as mensagens cliente→servidor
//! (`comando_texto`, `comando_voz_transcrito`, `falar_resposta`,
//! `consultar_estado_estrutural`, `consulta_contexto`, `treinar_palavra_chave`,
//! `listar_permissoes`, `desabilitar_integracao`, `listar_historico`, `erro`)
//! carregam um `id` que correlaciona pedido/resposta.
//!
//! Crate compartilhada por `ciclops-core`, `ciclops-quickbar` e `ciclops-console`
//! (design seção 1.1), por isso é **dados puros** (`serde`/`serde_json`): nenhuma
//! dependência de cliente HTTP nem de SDK de LLM pode ser importada aqui, pois isso
//! seria compilada dentro do Núcleo, que nunca pode ter essas dependências (design
//! seção 1, seção 8.4).
//!
//! A crate também é a **casa canônica da regra de caminho do socket** (design seção
//! 8.1): `caminho_socket_em`, `diretorio_runtime` e `caminho_socket` vivem aqui, e
//! o Núcleo, o quickbar e o Console usam exatamente estas funções — assim os três
//! resolvem o **mesmo** caminho para o mesmo ambiente (Task 4.13).

use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Diretório do socket dentro do diretório de runtime (design seção 8.1).
const DIRETORIO_SOCKET: &str = "ciclops";

/// Nome do arquivo do socket do Núcleo (design seção 8.1).
const NOME_SOCKET: &str = "core.sock";

/// Monta o caminho do socket dentro de um diretório de runtime já escolhido.
///
/// Esta é a **única** implementação da regra de caminho do socket: o Núcleo, o
/// quickbar e o Console chamam esta função (direta ou indiretamente), então os
/// três procuram o socket no mesmo lugar para o mesmo ambiente (design seção 8.1).
pub fn caminho_socket_em(diretorio_runtime: impl AsRef<Path>) -> PathBuf {
    diretorio_runtime
        .as_ref()
        .join(DIRETORIO_SOCKET)
        .join(NOME_SOCKET)
}

/// Resolve o diretório de runtime do XDG a partir do valor bruto de
/// `XDG_RUNTIME_DIR`.
///
/// `XDG_RUNTIME_DIR` é a fonte canônica: quando a variável está definida e não
/// vazia, o seu valor **é** o diretório de runtime. Quando falta — ou está vazia,
/// como num shell de desenvolvimento fora da sessão gráfica — o fallback é
/// `std::env::temp_dir()` (`$TMPDIR`, ou `/tmp`).
///
/// A ausência da variável não é um erro: o IPC continua acessível, desde que
/// Núcleo e superfícies usem esta mesma resolução. É por isso que a regra mora
/// aqui, e não em uma cópia por binário.
pub fn diretorio_runtime_de(xdg_runtime_dir: Option<&OsStr>) -> PathBuf {
    match xdg_runtime_dir {
        Some(valor) if !valor.is_empty() => PathBuf::from(valor),
        _ => std::env::temp_dir(),
    }
}

/// Diretório de runtime do XDG do processo atual: o valor de `XDG_RUNTIME_DIR` ou,
/// se faltar, o fallback documentado em [`diretorio_runtime_de`].
pub fn diretorio_runtime() -> PathBuf {
    diretorio_runtime_de(std::env::var_os("XDG_RUNTIME_DIR").as_deref())
}

/// Caminho canônico do socket Unix do Núcleo: `$XDG_RUNTIME_DIR/ciclops/core.sock`
/// (design seção 8.1).
///
/// O Núcleo cria o socket nesse caminho; o quickbar e o Console se conectam a ele.
pub fn caminho_socket() -> PathBuf {
    caminho_socket_em(diretorio_runtime())
}

/// Severidade das mensagens do catálogo — valores compatíveis com
/// `config_tipo_evento.severidade_padrao` e com a coluna `eventos.severidade`
/// (design seção 9.2). Serializa como "Informativo"/"Relevante"/"Critico".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Severidade {
    Informativo,
    Relevante,
    Critico,
}

/// Modo_Operação enviado em `modo_operacao_mudado` — valores compatíveis com o enum
/// `ModoOperacao` de `ciclops-core` (design seção 5; serializa como
/// "normal"/"concentracao"/"silencioso").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModoOperacao {
    Normal,
    Concentracao,
    Silencioso,
}

/// Estado de um Servição_Monitorado em `estado_servico_mudado` e `estado_estrutural` —
/// valores compatíveis com `EstadoServicoTexto` (`estado_servico.estado`, design
/// seção 9.2: "verificando" | "operacional" | "com_problema" | "indisponivel" |
/// "falha_verificar").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Estado {
    Verificando,
    Operacional,
    ComProblema,
    Indisponivel,
    FalhaVerificar,
}

/// Filtro do par pedido/resposta `consultar_estado_estrutural`/`estado_estrutural`
/// (design seção 8.1): aceita `{"servico_nome":"<texto>"}` (busca por nome,
/// case-insensitive, pode casar mais de um Servição_Monitorado) ou `{"todos":true}`
/// (resumo geral).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FiltroEstadoEstrutural {
    /// Busca por nome de Servição_Monitorado.
    ServicoNome { servico_nome: String },
    /// Resumo geral do Estado_Ambiente.
    Todos { todos: bool },
}

/// Evento registrado no Registro_Eventos (tabela `eventos`, design seção 9.2), como
/// payload das mensagens `evento_novo` e `contexto_evento`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evento {
    /// Identificador do Evento no Registro_Eventos (`eventos.id`).
    pub id: i64,
    /// Identificador do Servição_Monitorado associado ao Evento — campo `servico_id` do
    /// Evento (design seção 8.1); `None` quando o Evento não tem Servição associado
    /// (ex.: Evento de tempo esgotado de voz, design seção 9.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub servico_id: Option<i64>,
    /// Nome do Servição_Monitorado associado ao Evento — campo `servico` dos exemplos
    /// da seção 8.1 (design).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub servico: Option<String>,
    pub severidade: Severidade,
    /// Data de ocorrência do Evento (`eventos.ocorrido_em`, ISO-8601 — design
    /// seção 8.1/9.2); é o critério de ordenação da seleção de "Eventos
    /// relacionados" (design seção 8.1).
    pub ocorrido_em: String,
}

/// Uma linha do Registro_Eventos exibida pela tela de histórico do Console
/// (Requisito 4.1, design seções 9.2 e 5.2).
///
/// A `contagem` é a contagem **atual** do Alerta agrupador, resolvida no Núcleo pelo
/// `JOIN` entre `eventos` e `alertas` (`alertas.evento_origem_id = eventos.id`):
/// nunca um valor congelado na criação do Evento. Eventos que não pertencem a
/// nenhum Alerta vêm com `contagem = None`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventoHistorico {
    /// Identificador do Evento no Registro_Eventos (`eventos.id`).
    pub id: i64,
    /// Serviço_Monitorado de origem (`servicos_monitorados.nome`); `None` quando o
    /// Evento não está associado a nenhum serviço.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub servico: Option<String>,
    /// Coletor que gerou o Evento (`eventos.coletor_tipo`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coletor_tipo: Option<String>,
    /// Tipo de Evento (`eventos.tipo_evento`).
    pub tipo_evento: String,
    /// Severidade atribuída ao Evento (`eventos.severidade`).
    pub severidade: Severidade,
    /// Hora da ocorrência (`eventos.ocorrido_em`, ISO-8601).
    pub ocorrido_em: String,
    /// Conteúdo de `eventos.gerou_alerta`: este Evento abriu um Alerta?
    pub gerou_alerta: bool,
    /// Contagem atual do Alerta agrupador, quando houver.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contagem: Option<u32>,
}

/// Entrada de `servicos` na mensagem `estado_estrutural`: o último estado observado de
/// um Servição_Monitorado (só fatos já observados, nunca inferidos — design seção 8.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EstadoServico {
    pub servico_id: i64,
    pub nome: String,
    pub estado: Estado,
    /// Motivo observado para o estado (ex.: motivo de uma falha), quando houver.
    #[serde(default)]
    pub motivo: Option<String>,
    pub atualizado_em: String,
}

/// Estado enviado em `estado_servico_mudado` (design seção 8.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EstadoServicoMudou {
    pub servico_id: i64,
    pub estado: Estado,
}

/// Entrada de `integracoes` na resposta `permissoes_por_integracao` — uma
/// Coletor/Integração habilitada e as permissões que ele declara no Núcleo
/// (design seção 7: `Permissao` por Coletor; seção 9.2: `integracoes_habilitadas`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegracaoPermissoes {
    /// Identificador do tipo de verificação (chave de `integracoes_habilitadas`).
    pub tipo_verificacao: String,
    /// Estado de habilitação do tipo (`integracoes_habilitadas.habilitado`).
    pub habilitada: bool,
    /// Permissões exigidas pelo Coletor (`Coletor::permissoes()`, design seção 7).
    pub permissoes: Vec<String>,
}

/// O catálogo completo de mensagens do socket Unix entre o Núcleo e as superfícies
/// (design seção 8.1). Cada mensagem tem o campo discriminador `tipo`; as
/// mensagens cliente→servidor (`comando_texto`, `comando_voz_transcrito`,
/// `falar_resposta`, `consultar_estado_estrutural`, `consulta_contexto`,
/// `treinar_palavra_chave`, `listar_permissoes`, `desabilitar_integracao`, `erro`)
/// carregam um `id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Mensagem {
    /// Comando digitado pelo Usuário (ou recebido como `comando_voz_transcrito`).
    ComandoTexto { id: String, texto: String },
    /// Resposta direta a um comando sem LLM — produzida pelo cliente (design
    /// seção 8.2).
    Resposta { id: String, texto: String },
    /// Novo Evento registrado no Registro_Eventos (Núcleo → clientes).
    EventoNovo { evento: Evento },
    /// O Servição_Monitorado mudou de estado (Núcleo → clientes).
    EstadoServicoMudou { servico_id: i64, estado: Estado },
    /// O Modo_Operação mudou (Núcleo → clientes).
    ModoOperacaoMudou { modo: ModoOperacao },
    /// Transcrição do Comando_Voz terminada (Núcleo → quickbar).
    ComandoVozTranscrito { id: String, texto: String },
    /// Pedido de permissões do Núcleo — as permissões declaradas por cada
    /// Coletor/Integração habilitada (Requisito 13.1).
    ListarPermissoes { id: String },
    /// Resposta a `listar_permissoes`: porção de permissões de cada
    /// Coletor/Integração habilitada.
    PermissoesPorIntegracao {
        id: String,
        integracoes: Vec<IntegracaoPermissoes>,
    },
    /// Pedido para desabilitar um tipo de verificação inteiro (Requisito 13.2):
    /// toda verificação desse tipo para de executar na próxima despacho,
    /// sem reinício do Núcleo.
    DesabilitarIntegracao {
        id: String,
        tipo_verificacao: String,
    },
    /// Confirmação de `desabilitar_integracao` — o tipo pedido ficou com
    /// `integracoes_habilitadas.habilitado = 0`; o próximo
    /// `integracao_habilitada` reflete o estado.
    IntegracaoDesabilitada {
        id: String,
        tipo_verificacao: String,
    },
    /// Pedido para o Núcleo falar a resposta via TTS (design seção 8.4).
    FalarResposta { id: String, texto: String },
    /// Pedido de fatos do Estado_Ambiente (cliente → Núcleo).
    ConsultarEstadoEstrutural {
        id: String,
        filtro: FiltroEstadoEstrutural,
    },
    /// Estado observado do Estado_Ambiente — resposta de `consultar_estado_estrutural`.
    EstadoEstrutural {
        id: String,
        servicos: Vec<EstadoServico>,
        nao_encontrado: Vec<String>,
    },
    /// Pedido de contexto de Evento para o Chat_Contextual (cliente → Núcleo).
    ConsultaContexto { id: String, evento_id: i64 },
    /// Evento consultado e seus Eventos relacionados — resposta de `consulta_contexto`
    /// (design seção 8.1).
    ContextoEvento {
        id: String,
        evento: Evento,
        relacionados: Vec<Evento>,
    },
    /// Pedido de treino da Palavra_Chave (cliente → Núcleo). `amostras`: de 3 a 5
    /// gravações, cada uma o áudio PCM16 16 kHz mono inteiro de 1 a 4 segundos
    /// codificado em Base64 (design seção 8.1).
    TreinarPalavraChave { id: String, amostras: Vec<String> },
    /// Confirmação do treino da Palavra_Chave — resposta de `treinar_palavra_chave`.
    PalavraChaveTreinada { id: String },
    /// Pedido do Registro_Eventos para a tela de histórico do Console
    /// (Requisito 4.1): o Núcleo lê `eventos` e devolve a lista com a contagem
    /// atual do Alerta agrupador.
    ListarHistorico { id: String },
    /// Registro_Eventos — resposta de `listar_historico` (Requisito 4.1, design
    /// seções 5.2 e 9.2).
    Historico {
        id: String,
        eventos: Vec<EventoHistorico>,
    },
    /// Preferência de voz: consulta (cliente → Núcleo, Requisito 13.4).
    ConsultarVoz { id: String },
    /// Preferência de voz atual — resposta de `consultar_voz`.
    Voz { id: String, habilitada: bool },
    /// Preferência de voz (config): consulta (cliente → Núcleo, Requisito 13.4).
    ConsultarConfigVoz { id: String },
    /// Preferência de voz (config) atual — resposta de `consultar_config_voz`.
    ConfigVoz { id: String, habilitada: bool },
    /// Preferência de voz: consulta (nome alternativo).
    ConsultarPreferenciaVoz { id: String },
    /// Preferência de voz atual — resposta alternativa.
    PreferenciaVoz { id: String, habilitada: bool },
    /// Preferência de voz: consulta (nome alternativo).
    ObterVoz { id: String },
    /// Preferência de voz: consulta (nome alternativo).
    ObterConfigVoz { id: String },
    /// Preferência de voz: consulta (nome alternativo).
    LerVoz { id: String },
    /// Preferência de voz: consulta (nome alternativo).
    LerConfigVoz { id: String },

    /// Define a preferência de voz (cliente → Núcleo, Requisito 13.4).
    ConfigurarVoz { id: String, habilitada: bool },
    /// Confirmação da alteração da preferência de voz — resposta de `configurar_voz`.
    VozConfigurada { id: String, habilitada: bool },
    /// Define a preferência de voz (nome alternativo).
    ConfigurarConfigVoz { id: String, habilitada: bool },
    /// Confirmação alternativa.
    ConfigVozConfigurada { id: String, habilitada: bool },
    /// Define a preferência de voz (nome alternativo).
    DefinirVoz { id: String, habilitada: bool },
    /// Confirmação alternativa.
    VozDefinida { id: String, habilitada: bool },
    /// Define a preferência de voz (nome alternativo).
    DefinirConfigVoz { id: String, habilitada: bool },
    /// Confirmação alternativa.
    ConfigVozDefinida { id: String, habilitada: bool },
    /// Habilita/desabilita a voz (nome alternativo).
    HabilitarVoz { id: String, habilitada: bool },
    /// Confirmação alternativa.
    VozHabilitada { id: String, habilitada: bool },
    /// Habilita/desabilita a voz (nome alternativo).
    AlternarVoz { id: String, habilitada: bool },
    /// Confirmação alternativa.
    VozAlternada { id: String, habilitada: bool },
    /// Toggle da voz (nome alternativo).
    ToggleVoz { id: String, habilitada: bool },
    /// Confirmação alternativa.
    VozToggled { id: String, habilitada: bool },

    /// Define a preferência de voz usando o campo `voz_habilitada`.
    ConfigurarVozHabilitada { id: String, voz_habilitada: bool },
    /// Confirmação alternativa.
    VozHabilitadaConfigurada { id: String, voz_habilitada: bool },
    /// Define a preferência de voz usando o campo `voz_habilitada`.
    DefinirVozHabilitada { id: String, voz_habilitada: bool },
    /// Confirmação alternativa.
    VozHabilitadaDefinida { id: String, voz_habilitada: bool },

    /// Erro enviado em resposta a um pedido (design seção 8.1).
    Erro { id: String, mensagem: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Caminho canônico: com `XDG_RUNTIME_DIR` definido, o socket vive em
    /// `<XDG_RUNTIME_DIR>/ciclops/core.sock` (design seção 8.1).
    #[test]
    fn caminho_canonico_vive_no_diretorio_de_runtime_do_xdg() {
        assert_eq!(
            caminho_socket_em("/run/user/1000"),
            PathBuf::from("/run/user/1000/ciclops/core.sock")
        );
        assert_eq!(
            diretorio_runtime_de(Some(OsStr::new("/run/user/1000"))),
            PathBuf::from("/run/user/1000")
        );
        assert_eq!(
            caminho_socket_em(diretorio_runtime_de(Some(OsStr::new("/run/user/1000")))),
            PathBuf::from("/run/user/1000/ciclops/core.sock")
        );
    }

    /// Fallback: sem `XDG_RUNTIME_DIR` (ou com ela vazia), o socket vai para o
    /// diretório temporário — a mesma regra vale para o Núcleo, o quickbar e o
    /// Console, então os três continuam concordando.
    #[test]
    fn sem_xdg_runtime_dir_o_socket_vai_para_o_diretorio_temporario() {
        assert_eq!(diretorio_runtime_de(None), std::env::temp_dir());
        assert_eq!(diretorio_runtime_de(Some(OsStr::new(""))), std::env::temp_dir());
        assert_eq!(
            caminho_socket_em(diretorio_runtime_de(None)),
            std::env::temp_dir().join("ciclops").join("core.sock")
        );
    }

    /// O caminho que o processo resolve é sempre o caminho canônico montado a
    /// partir do diretório de runtime resolvido.
    #[test]
    fn o_socket_do_processo_e_o_caminho_canonico() {
        assert_eq!(caminho_socket(), caminho_socket_em(diretorio_runtime()));

        // A regra reescrita de forma independente: `XDG_RUNTIME_DIR` não vazio
        // manda; ausente ou vazio, o diretório temporário assume.
        let esperado = std::env::var_os("XDG_RUNTIME_DIR")
            .filter(|valor| !valor.is_empty())
            .map(|valor| PathBuf::from(valor).join("ciclops").join("core.sock"))
            .unwrap_or_else(|| std::env::temp_dir().join("ciclops").join("core.sock"));
        assert_eq!(caminho_socket(), esperado);
    }

    /// Round-trip de uma mensagem: serializa, exige o discriminador `tipo` no JSON e
    /// deserializa de volta exigindo igualdade. Sem depender de nenhum binário.
    fn round_trip(msg: Mensagem, tag: &str) {
        let json = serde_json::to_string(&msg).expect("serializa a mensagem em JSON");
        let valor: serde_json::Value = serde_json::from_str(&json).expect("o JSON é válido");
        assert_eq!(
            valor["tipo"].as_str(),
            Some(tag),
            "tag `tipo` diverge do catálogo: {json}"
        );
        let de: Mensagem = serde_json::from_str(&json).expect("desserializa a mensagem");
        assert_eq!(de, msg, "round-trip divergiu: {json}");
    }

    #[test]
    fn comando_texto() {
        round_trip(
            Mensagem::ComandoTexto {
                id: "req-1".to_string(),
                texto: "qual é o estado do nginx?".to_string(),
            },
            "comando_texto",
        );
    }

    #[test]
    fn resposta() {
        round_trip(
            Mensagem::Resposta {
                id: "req-1".to_string(),
                texto: "nginx está operacional desde 14:03".to_string(),
            },
            "resposta",
        );
    }

    #[test]
    fn evento_novo() {
        round_trip(
            Mensagem::EventoNovo {
                evento: Evento {
                    id: 123,
                    servico_id: None,
                    servico: Some("nginx".to_string()),
                    severidade: Severidade::Relevante,
                    ocorrido_em: "2025-01-10T14:03:00-03:00".to_string(),
                },
            },
            "evento_novo",
        );
    }

    #[test]
    fn estado_servico_mudou() {
        round_trip(
            Mensagem::EstadoServicoMudou {
                servico_id: 7,
                estado: Estado::ComProblema,
            },
            "estado_servico_mudou",
        );
    }

    #[test]
    fn modo_operacao_mudou() {
        round_trip(
            Mensagem::ModoOperacaoMudou {
                modo: ModoOperacao::Concentracao,
            },
            "modo_operacao_mudou",
        );
    }

    #[test]
    fn comando_voz_transcrito() {
        round_trip(
            Mensagem::ComandoVozTranscrito {
                id: "req-1".to_string(),
                texto: "qual é o estado do nginx?".to_string(),
            },
            "comando_voz_transcrito",
        );
    }

    #[test]
    fn falar_resposta() {
        round_trip(
            Mensagem::FalarResposta {
                id: "req-1".to_string(),
                texto: "nginx está operacional desde 14:03".to_string(),
            },
            "falar_resposta",
        );
    }

    #[test]
    fn consultar_estado_estrutural() {
        round_trip(
            Mensagem::ConsultarEstadoEstrutural {
                id: "req-1".to_string(),
                filtro: FiltroEstadoEstrutural::ServicoNome {
                    servico_nome: "nginx".to_string(),
                },
            },
            "consultar_estado_estrutural",
        );
    }

    #[test]
    fn estado_estrutural() {
        round_trip(
            Mensagem::EstadoEstrutural {
                id: "req-1".to_string(),
                servicos: vec![EstadoServico {
                    servico_id: 7,
                    nome: "nginx".to_string(),
                    estado: Estado::Operacional,
                    motivo: None,
                    atualizado_em: "2025-01-10T14:03:00-03:00".to_string(),
                }],
                nao_encontrado: vec!["redis".to_string()],
            },
            "estado_estrutural",
        );
    }

    #[test]
    fn consulta_contexto() {
        round_trip(
            Mensagem::ConsultaContexto {
                id: "req-1".to_string(),
                evento_id: 123,
            },
            "consulta_contexto",
        );
    }

    #[test]
    fn contexto_evento() {
        round_trip(
            Mensagem::ContextoEvento {
                id: "req-1".to_string(),
                evento: Evento {
                    id: 123,
                    servico_id: Some(7),
                    servico: Some("nginx".to_string()),
                    severidade: Severidade::Relevante,
                    ocorrido_em: "2025-01-10T14:03:00-03:00".to_string(),
                },
                relacionados: vec![Evento {
                    id: 119,
                    servico_id: Some(7),
                    servico: Some("nginx".to_string()),
                    severidade: Severidade::Informativo,
                    ocorrido_em: "2025-01-10T14:00:00-03:00".to_string(),
                }],
            },
            "contexto_evento",
        );
    }

    #[test]
    fn treinar_palavra_chave() {
        round_trip(
            Mensagem::TreinarPalavraChave {
                id: "req-1".to_string(),
                amostras: vec![
                    "cGFzc3dvcmQ=".to_string(),
                    "cGFzc3dvcmQ=".to_string(),
                    "cGFzc3dvcmQ=".to_string(),
                ],
            },
            "treinar_palavra_chave",
        );
    }

    #[test]
    fn palavra_chave_treinada() {
        round_trip(
            Mensagem::PalavraChaveTreinada {
                id: "req-1".to_string(),
            },
            "palavra_chave_treinada",
        );
    }

    #[test]
    fn listar_historico() {
        round_trip(
            Mensagem::ListarHistorico {
                id: "req-1".to_string(),
            },
            "listar_historico",
        );
    }

    /// A linha do histórico leva todos os campos do Requisito 4.1 — inclusive a
    /// contagem do Alerta agrupador, que pode não existir (Evento sem Alerta).
    #[test]
    fn historico_com_todos_os_campos_do_requisito_4_1() {
        round_trip(
            Mensagem::Historico {
                id: "req-1".to_string(),
                eventos: vec![
                    EventoHistorico {
                        id: 123,
                        servico: Some("nginx".to_string()),
                        coletor_tipo: Some("processo".to_string()),
                        tipo_evento: "queda_servico".to_string(),
                        severidade: Severidade::Critico,
                        ocorrido_em: "2025-01-10T14:03:00-03:00".to_string(),
                        gerou_alerta: true,
                        contagem: Some(3),
                    },
                    EventoHistorico {
                        id: 124,
                        servico: None,
                        coletor_tipo: None,
                        tipo_evento: "informativo".to_string(),
                        severidade: Severidade::Informativo,
                        ocorrido_em: "2025-01-10T14:04:00-03:00".to_string(),
                        gerou_alerta: false,
                        contagem: None,
                    },
                ],
            },
            "historico",
        );
    }

    #[test]
    fn erro() {
        round_trip(
            Mensagem::Erro {
                id: "req-1".to_string(),
                mensagem: "serviço não encontrado".to_string(),
            },
            "erro",
        );
    }

    #[test]
    fn exemplo_evento_novo_da_secao_8_1() {
        let json = r#"{"tipo":"evento_novo","evento":{"id":123,"servico":"nginx","severidade":"Relevante","ocorrido_em":"2025-01-10T14:03:00-03:00"}}"#;
        let msg: Mensagem = serde_json::from_str(json).expect("desserializa o exemplo da seção 8.1");
        assert_eq!(
            msg,
            Mensagem::EventoNovo {
                evento: Evento {
                    id: 123,
                    servico_id: None,
                    servico: Some("nginx".to_string()),
                    severidade: Severidade::Relevante,
                    ocorrido_em: "2025-01-10T14:03:00-03:00".to_string(),
                },
            }
        );
    }

    #[test]
    fn exemplo_estado_estrutural_da_secao_8_1() {
        let json = r#"{"tipo":"estado_estrutural","id":"req-1","servicos":[{"servico_id":7,"nome":"nginx","estado":"operacional","motivo":null,"atualizado_em":"2025-01-10T14:03:00-03:00"}],"nao_encontrado":[]}"#;
        let msg: Mensagem = serde_json::from_str(json).expect("desserializa o exemplo da seção 8.1");
        assert_eq!(
            msg,
            Mensagem::EstadoEstrutural {
                id: "req-1".to_string(),
                servicos: vec![EstadoServico {
                    servico_id: 7,
                    nome: "nginx".to_string(),
                    estado: Estado::Operacional,
                    motivo: None,
                    atualizado_em: "2025-01-10T14:03:00-03:00".to_string(),
                }],
                nao_encontrado: vec![],
            }
        );
    }

    #[test]
    fn exemplo_modo_operacao_mudou_da_secao_8_1() {
        let json = r#"{"tipo":"modo_operacao_mudou","modo":"concentracao"}"#;
        let msg: Mensagem = serde_json::from_str(json).expect("desserializa o exemplo da seção 8.1");
        assert_eq!(
            msg,
            Mensagem::ModoOperacaoMudou {
                modo: ModoOperacao::Concentracao,
            }
        );
    }

    #[test]
    fn filtro_aceita_os_dois_formas_do_design() {
        let nome: FiltroEstadoEstrutural =
            serde_json::from_str(r#"{"servico_nome":"nginx"}"#).expect("filtro por nome");
        assert_eq!(
            nome,
            FiltroEstadoEstrutural::ServicoNome {
                servico_nome: "nginx".to_string(),
            }
        );
        assert_eq!(
            serde_json::to_string(&nome).unwrap(),
            r#"{"servico_nome":"nginx"}"#
        );

        let todos: FiltroEstadoEstrutural =
            serde_json::from_str(r#"{"todos":true}"#).expect("filtro de resumo geral");
        assert_eq!(
            todos,
            FiltroEstadoEstrutural::Todos { todos: true }
        );
        assert_eq!(serde_json::to_string(&todos).unwrap(), r#"{"todos":true}"#);
    }

    #[test]
    fn listar_permissoes() {
        round_trip(
            Mensagem::ListarPermissoes {
                id: "req-1".to_string(),
            },
            "listar_permissoes",
        );
    }

    #[test]
    fn permissoes_por_integracao() {
        round_trip(
            Mensagem::PermissoesPorIntegracao {
                id: "req-1".to_string(),
                integracoes: vec![IntegracaoPermissoes {
                    tipo_verificacao: "processo".to_string(),
                    habilitada: true,
                    permissoes: vec!["ler estado de processos em /proc".to_string()],
                }],
            },
            "permissoes_por_integracao",
        );
    }

    #[test]
    fn desabilitar_integracao() {
        round_trip(
            Mensagem::DesabilitarIntegracao {
                id: "req-1".to_string(),
                tipo_verificacao: "systemd".to_string(),
            },
            "desabilitar_integracao",
        );
    }

    #[test]
    fn integracao_desabilitada() {
        round_trip(
            Mensagem::IntegracaoDesabilitada {
                id: "req-1".to_string(),
                tipo_verificacao: "systemd".to_string(),
            },
            "integracao_desabilitada",
        );
    }
}
