//! Política de Atenção (Política_Atenção): máquina de estados determinística e pura
//! (design seção 5.2, Requisitos 2, 6 e 7).
//!
//! `processar_evento` é uma função pura: não faz I/O (SQLite, D-Bus, rede), não lê relógio de
//! parede, não usa `sleep` nem aleatoriedade. O instante `agora` é injetado pelo chamador, que
//! também é responsável por persistir o estado devolvido e entregar os efeitos de `AcoesEmitir`
//! (design seção 5.4, Requisitos 6.7 e 16.3).
//!
//! Opção B (design seção 25): um `AlertaAberto` por `(ServicoId, TipoEvento)` — o episódio
//! aberto impede um novo Alerta, e a janela de `debounce` limita **apenas** a contagem, que fica
//! congelada depois de `fim_contagem`. A única saída do mapa é a recuperação (design seção 5.3).

use super::configuracao::cfgtipo;
use super::modo_operacao::modosup;
use crate::modelo::{AlertaAberto, AlertasAbertos, ConfigTipoEvento, Evento, ModoOperacao, Severidade};
use std::time::{Duration, Instant};

/// Tipos de Evento que representam uma recuperação (saída de `classificar`, design seção 5.1).
/// Um Evento de recuperação não segue o fluxo `ALERTAVEL`: ele encerra o episódio aberto do
/// Serviço (regra "Resolvido", design seção 5.3).
const TIPOS_RECUPERACAO: [&str; 2] = ["recuperacao_servico", "recuperacao_coleta"];

/// Notificação visual a entregar ao Usuário (nó `MARCAV`, Requisitos 6.2/6.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificacaoVisual {
    pub tipo_evento: String,
    pub servico_id: Option<i64>,
    pub severidade: Severidade,
    pub titulo: String,
    pub corpo: String,
}

/// Atualização da contagem de um Alerta já em tela (nó `ATUALIZA`, Requisitos 2.4/6.4).
/// O chamador usa `replaces_id` para substituir a notificação atual via D-Bus, por isso este
/// efeito é distinto de `NotificacaoVisual`: nenhuma notificação nova é emitida no agrupamento.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtualizacaoContagem {
    pub tipo_evento: String,
    pub servico_id: Option<i64>,
    pub contagem: u32,
    /// Id da notificação em tela a substituir, preenchido pelo chamador ao persistir o Alerta.
    pub replaces_id: Option<u32>,
}

/// Alerta de recuperação a emitir quando o problema original tinha sido manifestado
/// (nó `ALERTAR` da regra "Resolvido", Requisito 6.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recuperacao {
    pub tipo_evento: String,
    pub servico_id: Option<i64>,
    pub titulo: String,
    pub corpo: String,
}

/// Conjunto de efeitos a entregar ao Usuário por um Evento (design seção 5.4).
///
/// Cada canal é independente: um Evento Crítico com ambos os canais habilitados produz notificação
/// visual **e** Resposta_Falada no mesmo Evento — algo que um `Option<AcaoEmitir>` não representaria.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AcoesEmitir {
    pub notificacao_visual: Option<NotificacaoVisual>,
    pub resposta_falada: Option<String>,
    pub atualizacao_contagem: Option<AtualizacaoContagem>,
    pub recuperacao: Option<Recuperacao>,
}

/// Gate `ALERTAVEL`: a Severidade, por si só, justifica abrir um Alerta?
/// Informativo nunca alerta; Relevante e Crítico alertam (Requisitos 6.1–6.3).
fn alertavel(severidade: Severidade) -> bool {
    severidade != Severidade::Informativo
}

/// Um Evento de recuperação encerra o episódio aberto do Serviço (design seção 5.3).
fn eh_recuperacao(tipo_evento: &str) -> bool {
    TIPOS_RECUPERACAO.contains(&tipo_evento)
}

/// Monta os efeitos de manifestação (nó `MARCAV`): notificação visual e/ou Resposta_Falada,
/// aplicando o gate `CFGTIPO` ao que a Severidade já permite (Requisito 13.3).
/// As flags só restringem — nunca estendem o que a Severidade não permitiria.
/// Nesta chamada o chamador já decidiu que o Alerta é manifestado; `config` apenas filtra canais.
fn efeitos_marcav(
    evento: &Evento,
    severidade: Severidade,
    config: &ConfigTipoEvento,
    contagem: u32,
) -> AcoesEmitir {
    let (visual_permitida, fala_permitida) = cfgtipo(config, severidade);
    let mut acoes = AcoesEmitir::default();

    if visual_permitida {
        let corpo = if contagem > 1 {
            format!(
                "{}: {} ({}ª ocorrência)",
                evento.tipo_evento, severidade, contagem
            )
        } else {
            format!("{}: {}", evento.tipo_evento, severidade)
        };
        acoes.notificacao_visual = Some(NotificacaoVisual {
            tipo_evento: evento.tipo_evento.clone(),
            servico_id: evento.servico_id,
            severidade,
            titulo: format!("Alerta de {}", severidade),
            corpo,
        });
    }

    if fala_permitida {
        acoes.resposta_falada = Some(format!(
            "Alerta crítico: {} para o serviço {:?}",
            evento.tipo_evento, evento.servico_id
        ));
    }

    acoes
}

/// Remove os episódios abertos do Serviço e devolve os efeitos de recuperação (design seção 5.3).
/// O `LIMPA` acontece para todo episódio do Serviço, manifestado ou não; o Alerta de recuperação
/// só é emitido para os que tinham `manifestado = true` (Requisito 6.5).
fn resolver_servico(alertas_abertos: &mut AlertasAbertos, evento: &Evento) -> AcoesEmitir {
    let servico_id = evento.servico_id.unwrap_or_default();
    let chaves: Vec<_> = alertas_abertos
        .keys()
        .filter(|(sid, _)| *sid == servico_id)
        .cloned()
        .collect();

    let mut acoes = AcoesEmitir::default();
    let mut algum_manifestado = false;
    for chave in chaves {
        if let Some(alerta) = alertas_abertos.remove(&chave) {
            algum_manifestado |= alerta.manifestado;
        }
    }

    if algum_manifestado {
        acoes.recuperacao = Some(Recuperacao {
            tipo_evento: evento.tipo_evento.clone(),
            servico_id: evento.servico_id,
            titulo: "Serviço recuperado".to_string(),
            corpo: format!("Recuperação de {} ({})", servico_id, evento.tipo_evento),
        });
    }
    acoes
}

/// Aplica a regra de decisão da Política de Atenção a um Evento (design seção 5.2).
///
/// Devolve o estado atualizado dos episódios abertos e o conjunto de efeitos a entregar. O mapa
/// recebido por `&mut` é atualizado em lugar e também devolvido: o chamador pode usar qualquer uma
/// das duas visões. Nenhuma persistência, notificação ou leitura de relógio acontece aqui.
pub fn processar_evento(
    alertas_abertos: &mut AlertasAbertos,
    evento: &Evento,
    config: &ConfigTipoEvento,
    modo_operacao: ModoOperacao,
    agora: Instant,
) -> (AlertasAbertos, AcoesEmitir) {
    // Regra "Resolvido" (seção 5.3): precedes `ALERTAVEL`, pois um Evento de recuperação é
    // Informativo e nunca abriria Alerta — mas precisa encerrar o episódio do Serviço.
    if eh_recuperacao(&evento.tipo_evento) {
        let acoes = resolver_servico(alertas_abertos, evento);
        return (alertas_abertos.clone(), acoes);
    }

    let severidade = evento.severidade;

    // ALERTAVEL: Informativo nunca cria Alerta nem produz efeito algum (Req 6.1).
    if !alertavel(severidade) {
        return (alertas_abertos.clone(), AcoesEmitir::default());
    }

    let chave = (evento.servico_id.unwrap_or_default(), evento.tipo_evento.clone());

    match alertas_abertos.get_mut(&chave) {
        Some(alerta) => {
            // EPISODIO -- sim: nunca se cria um segundo Alerta para o mesmo par (Opção B).
            // CONTAGEM: a janela limita SÓ a contagem; ela fica congelada depois de `fim_contagem`.
            let dentro_da_janela = agora <= alerta.fim_contagem;
            if dentro_da_janela {
                alerta.contagem += 1;
            }

            // MANIF: monotônico (false -> true). O modo atual decide se a Severidade pode ser
            // notificada agora — permite a manifestação tardia (Req 7.4), inclusive depois do
            // fim da janela (caminho REGISTRA -> MANIF do fluxograma).
            if !alerta.manifestado && !modosup(modo_operacao, severidade) {
                alerta.manifestado = true;
                let acoes = efeitos_marcav(evento, severidade, config, alerta.contagem);
                return (alertas_abertos.clone(), acoes);
            }

            let acoes = if dentro_da_janela && alerta.manifestado {
                // ATUALIZA (veio de AGRUPA): substitui a notificação em tela, sem emitir uma nova.
                let mut acoes = AcoesEmitir::default();
                acoes.atualizacao_contagem = Some(AtualizacaoContagem {
                    tipo_evento: evento.tipo_evento.clone(),
                    servico_id: evento.servico_id,
                    contagem: alerta.contagem,
                    replaces_id: None,
                });
                acoes
            } else {
                // REGISTRA (contagem congelada) ou supressão pelo modo: nenhum efeito.
                AcoesEmitir::default()
            };
            (alertas_abertos.clone(), acoes)
        }
        None => {
            // EPISODIO -- não (NOVO): abre um Alerta, contagem = 1, janela = agora + debounce.
            // O `alerta_id` é provisório: a camada chamadora atribui o id ao persistir (a política
            // não toca o banco). O campo não é usado por nenhuma decisão desta máquina de estados.
            let fim_contagem = agora + Duration::from_secs(config.debounce_segundos as u64);
            let manifestado = !modosup(modo_operacao, severidade);
            alertas_abertos.insert(
                chave,
                AlertaAberto {
                    alerta_id: 0,
                    contagem: 1,
                    inicio_contagem: agora,
                    fim_contagem,
                    manifestado,
                },
            );

            // MODOSUP suprimiu: registra só no log, sem notificar (Req 7.2/7.3).
            if !manifestado {
                return (alertas_abertos.clone(), AcoesEmitir::default());
            }

            // MODOSUP não suprimiu -> CFGTIPO -> MARCAV (Req 6.2/6.3/13.3).
            let acoes = efeitos_marcav(evento, severidade, config, 1);
            (alertas_abertos.clone(), acoes)
        }
    }
}
