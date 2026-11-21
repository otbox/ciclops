//! # Suíte de testes da Política de Atenção (Política_Atenção) — Ciclops
//!
//! ## Fase RED (TDD) — alvo: `processar_evento` ainda não implementada
//!
//! Esta é a **specification test suite** da Política de Atenção: deve compilar e passar quando a
//! implementação de destino existir. No worktree desta task (`branch testes/politica`, base
//! `e44dc91`) a função **ainda não foi implementada**, por isso o arquivo **não compila**: o erro
//! RED observado é o de módulo ausente `ciclops_core::atencao::politica` (`could not find
//! `politica` in `atencao`), consequência direta de `crates/core/src/atencao/politica.rs` ainda
//! não existir. Ao resolver-se o módulo, os erros seguintes seriam de "cannot find function
//! `processar_evento`" / "cannot find struct `AcoesEmitir`". Nenhum erro de tipo, de path ou de
//! nome de campo foi observado nos tipos já existentes. A fase GREEN começa com a implementação.
//!
//! ## Contrato CORRIGIDO codificado (design seção 5.4, redação atualizada)
//!
//! ```text
//! processar_evento(
//!     alertas_abertos: &mut AlertasAbertos,   // HashMap<(i64, String), AlertaAberto>
//!     evento: &Evento,                          // o Evento classificado
//!     config: &ConfigTipoEvento,                // configuração por tipo de Evento
//!     modo_operacao: ModoOperacao,
//!     agora: Instant,                           // clock injetado — sem leitura de relógio real, sem sleeps
//! ) -> (AlertasAbertos, AcoesEmitir)
//!
//! #[derive(Debug, Clone, Default, PartialEq, Eq)]
//! pub struct AcoesEmitir {
//!     pub notificacao_visual: Option<NotificacaoVisual>,
//!     pub resposta_falada: Option<String>,
//!     pub atualizacao_contagem: Option<AtualizacaoContagem>,
//!     pub recuperacao: Option<Recuperacao>,
//! }
//! ```
//!
//! "Nenhuma ação" é `AcoesEmitir::default()` (todos os quatro campos `None`). Cada canal é
//! **independente**: o nó `MARCAV` pode determinar, para o mesmo Evento Crítico, notificação
//! visual **e** Resposta_Falada. O antigo `Option<AcaoEmitir>` não conseguia expressar isso —
//! daí a correção do contrato pelo especificador.
//!
//! ### Disciplina de asserção
//!
//! A suíte **não depende de nenhum campo interno** de `NotificacaoVisual`,
//! `AtualizacaoContagem` ou `Recuperacao`: usa apenas `is_some()`/`is_none()` nos quatro campos de
//! `AcoesEmitir` (e `assert_eq!` contra `AcoesEmitir::default()` quando nenhum efeito é devido).
//! Os valores de estado `contagem`, `manifestado` e `fim_contagem` de `AlertaAberto` — tipos já
//! existentes no domínio — são assertados quando são o comportamento sob teste (agrupamento,
//! congelamento da janela, manifestação tardia). A forma dos payloads fica livre ao implementador.
//!
//! ## Fonte da verdade
//!
//! - Design: `.kiro/specs/ciclops/design.md` — seções 5.1 (estado em memória), 5.2 (fluxo com os
//!   nós `ALERTAVEL`, `EPISODIO`, `CONTAGEM`, `MANIF`, `MODOSUP`, `CFGTIPO`, `MARCAV`, `ATUALIZA`,
//!   `REGISTRA`, `NOVO`, `AGRUPA`), 5.3 (Regra "Resolvido": `ABERTO`/`LIMPA`/`MANI`), 5.4
//!   (testabilidade/pureza e forma corrigida do retorno) e seção 25 (Opção B: um Alerta por
//!   episódio).
//! - Requisitos: `.kiro/specs/ciclops/requirements.md` — Requisitos 2 (2.1–2.4), 6 (6.1–6.5, 6.6,
//!   6.7) e 7 (7.1–7.4).

// Fixture específica desta suíte: incluída diretamente para não ser compilada pelos
// demais alvos de teste que só usam `apoio::servicos_teste`.
#[allow(dead_code)]
#[path = "apoio/politica_fixtures.rs"]
mod politica_fixtures;

use ciclops_core::atencao::politica::{processar_evento, AcoesEmitir};
use ciclops_core::modelo::{ConfigTipoEvento, ModoOperacao, Severidade};
use std::time::{Duration, Instant};

use politica_fixtures::{
    chave, config_para, evento, sem_alertas, DEBOUNCE_PADRAO, SERVICO_ID, TIPO_EVENTO_FALL,
    TIPO_EVENTO_RECUPERACAO, TIPO_EVENTO_TEMPO_ESGOTADO,
};

fn config_padrao(tipo_evento: &str, severidade: Severidade) -> ConfigTipoEvento {
    config_para(tipo_evento, severidade, true, true, DEBOUNCE_PADRAO)
}

// ---------------------------------------------------------------------------
// Requisito 6.1 — Informativo: nunca cria Alerta, nunca notifica, nunca fala.
// ---------------------------------------------------------------------------

#[test]
fn teste_evento_informativo_nunca_abriu_alerta_nem_notificou() {
    let mut alertas = sem_alertas();
    let evento_informativo = evento(TIPO_EVENTO_TEMPO_ESGOTADO, Severidade::Informativo, SERVICO_ID);
    let config = config_para(TIPO_EVENTO_TEMPO_ESGOTADO, Severidade::Informativo, true, true, DEBOUNCE_PADRAO);

    let (alertas_finais, acoes) = processar_evento(&mut alertas, &evento_informativo, &config, ModoOperacao::Normal, Instant::now());

    assert!(alertas_finais.is_empty(), "Evento Informativo não deve criar Alerta (Req 6.1)");
    assert_eq!(acoes, AcoesEmitir::default(), "Evento Informativo não deve emitir efeito algum — nem visual, nem fala, nem contagem, nem recuperação (Req 6.1)");
}

// ---------------------------------------------------------------------------
// Requisitos 6.2/6.3 — Relevante notifica sem falar; Crítico notifica e fala.
// ---------------------------------------------------------------------------

#[test]
fn teste_evento_relevante_abriu_alerta_notificou_sem_falar() {
    let mut alertas = sem_alertas();
    let evento = evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID);
    let config = config_padrao(TIPO_EVENTO_FALL, Severidade::Relevante);
    let agora = Instant::now();

    let (alertas_finais, acoes) = processar_evento(&mut alertas, &evento, &config, ModoOperacao::Normal, agora);

    let alerta = alertas_finais
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Evento Relevante deve abrir Alerta aberto");
    assert_eq!(alerta.contagem, 1, "Alerta recém-criado começa com contagem 1");
    assert!(alerta.manifestado, "Modo Normal não suprime: Alerta Relevante nasce manifestado");
    assert_eq!(alerta.fim_contagem, agora + Duration::from_secs(DEBOUNCE_PADRAO as u64));

    assert!(acoes.notificacao_visual.is_some(), "Evento Relevante deve emitir notificação visual (Req 6.2)");
    assert!(acoes.resposta_falada.is_none(), "Evento Relevante não deve falar — só notificação visual (Req 6.2)");
    assert!(acoes.atualizacao_contagem.is_none(), "Abertura de Alerta não é atualização de contagem");
    assert!(acoes.recuperacao.is_none(), "Queda não emite Alerta de recuperação");
}

/// O caso que o contrato antigo (`Option<AcaoEmitir>`) não conseguia expressar: `MARCAV` determina
/// DOIS efeitos independentes para o mesmo Evento Crítico quando ambos os canais estão habilitados.
#[test]
fn teste_evento_critico_emite_notificacao_visual_e_resposta_falada_de_forma_independente() {
    // Ambos os canais habilitados: visual E fala no mesmo Evento.
    let mut alertas = sem_alertas();
    let evento = evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID);
    let config = config_para(TIPO_EVENTO_FALL, Severidade::Critico, true, true, DEBOUNCE_PADRAO);

    let (alertas_finais, acoes) = processar_evento(&mut alertas, &evento, &config, ModoOperacao::Normal, Instant::now());
    let alerta = alertas_finais
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Evento Crítico deve abrir Alerta aberto");
    assert_eq!(alerta.contagem, 1);
    assert!(alerta.manifestado);

    assert!(acoes.notificacao_visual.is_some(), "Crítico com ambos os canais deve notificar visualmente (Req 6.2)");
    assert!(acoes.resposta_falada.is_some(), "Crítico com voz habilitada deve FALAR no MESMO evento em que notifica (Req 6.3) — era isso que Option<AcaoEmitir> não representava");
    assert!(acoes.atualizacao_contagem.is_none());
    assert!(acoes.recuperacao.is_none());

    // Resposta falada negada: visual continua, fala some — canais independentes (Req 13.3).
    let mut alertas_sem_voz = sem_alertas();
    let config_sem_voz = config_para(TIPO_EVENTO_FALL, Severidade::Critico, true, false, DEBOUNCE_PADRAO);
    let (alertas_sem_voz_finais, acoes_sem_voz) = processar_evento(&mut alertas_sem_voz, &evento, &config_sem_voz, ModoOperacao::Normal, Instant::now());
    let alerta_sem_voz = alertas_sem_voz_finais
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Crítico com fala negada continua abrindo Alerta");
    assert!(alerta_sem_voz.manifestado);
    assert!(acoes_sem_voz.notificacao_visual.is_some(), "permite_resposta_falada = 0 não pode negar a notificação visual do Crítico (Req 6.2/13.3)");
    assert!(acoes_sem_voz.resposta_falada.is_none(), "permite_resposta_falada = 0 deve negar somente a Resposta_Falada (Req 13.3)");
}

// ---------------------------------------------------------------------------
// Requisito 2.4 / 6.4 — Repetido (debounce): agrupamento substitui a notificação em tela.
// ---------------------------------------------------------------------------

#[test]
fn teste_eventos_repetidos_agrupam_contagem_no_mesmo_alerta() {
    let mut alertas = sem_alertas();
    let config = config_padrao(TIPO_EVENTO_FALL, Severidade::Relevante);
    let agora = Instant::now();

    // Primeira ocorrência: cria Alerta (contagem = 1) e notifica visualmente.
    let (mut alertas_apos_primeira, acoes_primeira) =
        processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Normal, agora);
    assert!(acoes_primeira.notificacao_visual.is_some());

    // Segunda ocorrência dentro da janela: incrementa a contagem do MESMO Alerta.
    let (alertas_apos_segunda, acoes_segunda) =
        processar_evento(&mut alertas_apos_primeira, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Normal, agora + Duration::from_secs(60));

    let alerta = alertas_apos_segunda
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Repetição dentro da janela deve manter o Alerta aberto");
    assert_eq!(alerta.contagem, 2, "Ocorrência repetida deve incrementar a contagem do Alerta existente");
    assert!(acoes_segunda.atualizacao_contagem.is_some(), "Incremento dentro da janela deve emitir atualizacao_contagem (Req 2.4/6.4)");
    assert!(acoes_segunda.notificacao_visual.is_none(), "ATUALIZA substitui a notificação já em tela via replaces_id — não emite uma nova notificação visual");
    assert!(acoes_segunda.resposta_falada.is_none());
    assert!(acoes_segunda.recuperacao.is_none());
}

// ---------------------------------------------------------------------------
// Decisão Opção B (design seção 25) — depois de `fim_contagem`, com serviço ainda fora.
// ---------------------------------------------------------------------------

#[test]
fn teste_apos_fim_contagem_servico_ainda_fora_congelado_sem_novo_alerta() {
    let mut alertas = sem_alertas();
    let config = config_padrao(TIPO_EVENTO_FALL, Severidade::Relevante);
    let agora = Instant::now();

    let (mut alertas_apos_primeira, _) =
        processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Normal, agora);
    assert_eq!(alertas_apos_primeira.len(), 1);

    // O serviço segue fora do ar depois de `fim_contagem` (agora > fim_contagem).
    let (alertas_finais, acoes) = processar_evento(&mut alertas_apos_primeira, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Normal, agora + Duration::from_secs(400));

    let alerta = alertas_finais
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Episódio aberto deve sobreviver ao fim da janela de contagem (Opção B)");
    assert_eq!(alerta.contagem, 1, "Após fim_contagem a contagem deve congelar no último valor da janela");
    assert_eq!(acoes, AcoesEmitir::default(), "Após fim_contagem (serviço ainda fora) TODOS os quatro efeitos devem ser None — sem novo Alerta, notificação, fala, atualização ou recuperação (Opção B)");
}

// ---------------------------------------------------------------------------
// Requisito 7.4 — manifestação tardia: Alerta suprimido pelo modo passa a ser manifestado
// pelo próximo Evento do mesmo par, na mesma entrada.
// ---------------------------------------------------------------------------

#[test]
fn teste_alerta_suprimida_pelo_modo_depois_manifestada_pelo_proximo_evento() {
    let mut alertas = sem_alertas();
    let config = config_padrao(TIPO_EVENTO_FALL, Severidade::Relevante);
    let agora = Instant::now();

    // Modo Concentração: Relevante cria Alerta com manifestado = false (suprimido), sem efeitos.
    let (mut alertas_concentracao, acoes_concentracao) =
        processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Concentracao, agora);
    let alerta_concentracao = alertas_concentracao
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Modo Concentração ainda cria Alerta, com manifestado = false");
    assert!(!alerta_concentracao.manifestado);
    assert_eq!(acoes_concentracao, AcoesEmitir::default(), "Concentração suprime Relevante: nenhum efeito");

    // Modo Normal: próximo evento do mesmo par (ainda dentro da janela) manifesta o Alerta
    // existente — mesma entrada, sem criar segundo Alerta.
    let (alertas_finais, acoes_finais) =
        processar_evento(&mut alertas_concentracao, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Normal, agora + Duration::from_secs(10));

    let alerta = alertas_finais
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Manifestação tardia deve atualizar o Alerta existente, nunca criar outro");
    assert_eq!(alerta.contagem, 2, "Incremento da ocorrência + manifestação tardia");
    assert!(alerta.manifestado, "Modo Normal passou a permitir: Alerta deve ficar manifestado");
    assert!(acoes_finais.notificacao_visual.is_some(), "Manifestação tardia deve emitir notificação visual (Req 7.4)");
    assert!(acoes_finais.resposta_falada.is_none());
    assert!(acoes_finais.recuperacao.is_none());
}

// ---------------------------------------------------------------------------
// Requisitos 2.3 / 6.5 — Regra "Resolvido" (fluxo: ABERTO → LIMPA → MANI).
// ---------------------------------------------------------------------------

#[test]
fn teste_resolucao_recuperacao_gera_alerta_somente_se_original_manifestado() {
    // Caso A: original Crítico, modo Normal (manifestado = true) → recuperação gera Alerta.
    let mut alertas = sem_alertas();
    let config_fall = config_padrao(TIPO_EVENTO_FALL, Severidade::Critico);
    let config_recuperacao = config_para(TIPO_EVENTO_RECUPERACAO, Severidade::Informativo, true, true, DEBOUNCE_PADRAO);
    let agora = Instant::now();

    let (mut alertas_apos_fall, _) =
        processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID), &config_fall, ModoOperacao::Normal, agora);
    let (alertas_finais, acoes) = processar_evento(&mut alertas_apos_fall, &evento(TIPO_EVENTO_RECUPERACAO, Severidade::Informativo, SERVICO_ID), &config_recuperacao, ModoOperacao::Normal, agora + Duration::from_secs(50));

    assert!(alertas_finais.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).is_none(), "Recuperação deve encerrar o episódio (LIMPA) mesmo com Alerta original manifestado");
    assert!(acoes.recuperacao.is_some(), "Recuperação emite Alerta de recuperação somente quando o original foi manifestado (Req 2.3/6.5)");
    assert!(acoes.notificacao_visual.is_none());
    assert!(acoes.resposta_falada.is_none());
    assert!(acoes.atualizacao_contagem.is_none());

    // Caso B: original Relevante suprimido pelo Modo Concentração (manifestado = false) →
    // a recuperação não gera Alerta.
    let mut alertas_suprimido = sem_alertas();
    let config_fall_relevante = config_padrao(TIPO_EVENTO_FALL, Severidade::Relevante);
    let (mut alertas_apos_fall_suprimido, _) =
        processar_evento(&mut alertas_suprimido, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config_fall_relevante, ModoOperacao::Concentracao, agora);
    let (alertas_finais_suprimido, acoes_suprimido) = processar_evento(
        &mut alertas_apos_fall_suprimido,
        &evento(TIPO_EVENTO_RECUPERACAO, Severidade::Informativo, SERVICO_ID),
        &config_recuperacao,
        ModoOperacao::Concentracao,
        agora + Duration::from_secs(50),
    );
    assert!(alertas_finais_suprimido.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).is_none(), "Recuperação deve encerrar o episódio mesmo quando o original foi suprimido");
    assert_eq!(acoes_suprimido, AcoesEmitir::default(), "Recuperação de Alerta suprimido (nunca manifestado) não gera efeito algum (Req 6.5)");
}

// ---------------------------------------------------------------------------
// Requisitos 2.1/2.3/2.4/6.5 — após resolução, nova queda abre novo Alerta.
// ---------------------------------------------------------------------------

#[test]
fn teste_apos_resolucao_nova_queda_gera_novo_alerta() {
    let mut alertas = sem_alertas();
    let config = config_padrao(TIPO_EVENTO_FALL, Severidade::Critico);
    let agora = Instant::now();

    // Queda (Crítico, Normal) → Alerta com ambos os efeitos.
    let (mut alertas_apos_queda_1, acoes_queda_1) =
        processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID), &config, ModoOperacao::Normal, agora);
    assert!(acoes_queda_1.notificacao_visual.is_some());
    assert!(acoes_queda_1.resposta_falada.is_some());

    // Recuperação → resolve o episódio.
    let (mut alertas_resolvidos, acoes_recuperacao) =
        processar_evento(&mut alertas_apos_queda_1, &evento(TIPO_EVENTO_RECUPERACAO, Severidade::Informativo, SERVICO_ID), &config_para(TIPO_EVENTO_RECUPERACAO, Severidade::Informativo, true, true, DEBOUNCE_PADRAO), ModoOperacao::Normal, agora + Duration::from_secs(50));
    assert!(acoes_recuperacao.recuperacao.is_some());

    // Nova queda após a recuperação → novo Alerta (não incrementa o já resolvido).
    let (alertas_finais, acoes_queda_2) =
        processar_evento(&mut alertas_resolvidos, &evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID), &config, ModoOperacao::Normal, agora + Duration::from_secs(60));

    let alerta = alertas_finais
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Após recuperação, nova queda deve abrir novo Alerta (nunca reaproveitar episódio resolvido)");
    assert_eq!(alerta.contagem, 1, "Novo Alerta após recuperação começa com contagem 1");
    assert!(acoes_queda_2.notificacao_visual.is_some(), "Nova queda após recuperação deve emitir nova notificação visual");
    assert!(acoes_queda_2.resposta_falada.is_some(), "Nova queda Crítica após recuperação deve falar novamente");
}

// ---------------------------------------------------------------------------
// Requisito 7 — Modos de operação.
// ---------------------------------------------------------------------------

#[test]
fn teste_modo_normal_nao_suprime_nada() {
    let mut alertas = sem_alertas();
    let config = config_padrao(TIPO_EVENTO_FALL, Severidade::Relevante);
    let (alertas_finais, acoes) = processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Normal, Instant::now());
    let alerta = alertas_finais.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Modo Normal não suprime Relevante");
    assert!(alerta.manifestado);
    assert!(acoes.notificacao_visual.is_some(), "Normal não suprime: Relevante notifica");
    assert!(acoes.resposta_falada.is_none(), "Relevante nunca fala");

    let mut alertas_criticos = sem_alertas();
    let (alertas_criticos_finais, acoes_criticos) = processar_evento(&mut alertas_criticos, &evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID), &config_padrao(TIPO_EVENTO_FALL, Severidade::Critico), ModoOperacao::Normal, Instant::now());
    let alerta_critico = alertas_criticos_finais.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Modo Normal não suprime Crítico");
    assert!(alerta_critico.manifestado);
    assert!(acoes_criticos.notificacao_visual.is_some(), "Normal não suprime: Crítico notifica");
    assert!(acoes_criticos.resposta_falada.is_some(), "Normal não suprime: Crítico fala");
}

#[test]
fn teste_modo_concentracao_suprime_relevante_mantem_critico() {
    let mut alertas = sem_alertas();
    let config = config_padrao(TIPO_EVENTO_FALL, Severidade::Relevante);
    let (alertas_concentracao, acoes_concentracao) = processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Concentracao, Instant::now());
    let alerta = alertas_concentracao.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Concentração cria Alerta com manifestado = false para Relevante");
    assert!(!alerta.manifestado);
    assert_eq!(acoes_concentracao, AcoesEmitir::default(), "Concentração suprime Relevante (visual + fala), nenhum efeito");

    let mut alertas_criticos = sem_alertas();
    let (alertas_criticos_finais, acoes_criticos) = processar_evento(&mut alertas_criticos, &evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID), &config_padrao(TIPO_EVENTO_FALL, Severidade::Critico), ModoOperacao::Concentracao, Instant::now());
    let alerta_critico = alertas_criticos_finais.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Concentração mantém Crítico");
    assert!(alerta_critico.manifestado);
    assert!(acoes_criticos.notificacao_visual.is_some(), "Concentração mantém a notificação visual de Crítico");
    assert!(acoes_criticos.resposta_falada.is_some(), "Concentração mantém a fala de Crítico");
}

#[test]
fn teste_modo_silencioso_suprime_informativo_e_relevante_mantem_critico() {
    let mut alertas_informativo = sem_alertas();
    let (alertas_informativo_finais, acoes_informativo) = processar_evento(&mut alertas_informativo, &evento(TIPO_EVENTO_TEMPO_ESGOTADO, Severidade::Informativo, SERVICO_ID), &config_para(TIPO_EVENTO_TEMPO_ESGOTADO, Severidade::Informativo, true, true, DEBOUNCE_PADRAO), ModoOperacao::Silencioso, Instant::now());
    assert!(alertas_informativo_finais.is_empty());
    assert_eq!(acoes_informativo, AcoesEmitir::default(), "Silencioso suprime Informativo");

    let mut alertas = sem_alertas();
    let (alertas_relevante, acoes_relevante) = processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config_padrao(TIPO_EVENTO_FALL, Severidade::Relevante), ModoOperacao::Silencioso, Instant::now());
    let alerta = alertas_relevante.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Silencioso cria Alerta com manifestado = false para Relevante");
    assert!(!alerta.manifestado);
    assert_eq!(acoes_relevante, AcoesEmitir::default(), "Silencioso suprime Relevante (visual + fala), nenhum efeito");

    let mut alertas_criticos = sem_alertas();
    let (alertas_criticos_finais, acoes_criticos) = processar_evento(&mut alertas_criticos, &evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID), &config_padrao(TIPO_EVENTO_FALL, Severidade::Critico), ModoOperacao::Silencioso, Instant::now());
    let alerta_critico = alertas_criticos_finais.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Silencioso mantém Crítico");
    assert!(alerta_critico.manifestado);
    assert!(acoes_criticos.notificacao_visual.is_some(), "Silencioso mantém a notificação visual de Crítico");
    assert!(acoes_criticos.resposta_falada.is_some(), "Silencioso mantém a fala de Crítico");
}

// ---------------------------------------------------------------------------
// Requisito 13.3 / design seção 5.2 — gate CFGTIPO: restrição nunca estende a Severidade.
// ---------------------------------------------------------------------------

#[test]
fn teste_config_tipo_evento_restricao_nao_estende_o_que_a_severidade_permite() {
    // Informativo: nenhum canal pode fazer notificar/falar — a Restrição nunca estende a Severidade.
    let mut alertas_informativo = sem_alertas();
    let (alertas_informativo_finais, acoes_informativo) = processar_evento(&mut alertas_informativo, &evento(TIPO_EVENTO_TEMPO_ESGOTADO, Severidade::Informativo, SERVICO_ID), &config_para(TIPO_EVENTO_TEMPO_ESGOTADO, Severidade::Informativo, false, false, DEBOUNCE_PADRAO), ModoOperacao::Normal, Instant::now());
    assert!(alertas_informativo_finais.is_empty());
    assert_eq!(acoes_informativo, AcoesEmitir::default());

    // Relevante com permite_notificacao_visual = 0: o Alerta pode existir (modo Normal), sem notificação.
    let mut alertas_relevante = sem_alertas();
    let (alertas_relevante_finais, acoes_relevante) = processar_evento(&mut alertas_relevante, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config_para(TIPO_EVENTO_FALL, Severidade::Relevante, false, true, DEBOUNCE_PADRAO), ModoOperacao::Normal, Instant::now());
    let alerta_relevante = alertas_relevante_finais.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Restrição visual não impede a existência do Alerta (apenas o canal de entrega)");
    assert!(alerta_relevante.manifestado, "O gate de modo (Normal) define manifestado; a restrição é sobre o canal, não sobre a existência");
    assert_eq!(acoes_relevante, AcoesEmitir::default(), "Relevante com permite_notificacao_visual = 0 não notifica nem fala (Req 13.3)");

    // Crítico com permite_resposta_falada = 0: notifica visualmente, não fala.
    let mut alertas_criticos = sem_alertas();
    let (alertas_criticos_finais, acoes_criticos) = processar_evento(&mut alertas_criticos, &evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID), &config_para(TIPO_EVENTO_FALL, Severidade::Critico, true, false, DEBOUNCE_PADRAO), ModoOperacao::Normal, Instant::now());
    let alerta_critico = alertas_criticos_finais.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Crítico com fala negada continua abrindo Alerta");
    assert!(alerta_critico.manifestado);
    assert!(acoes_criticos.notificacao_visual.is_some(), "Crítico com permite_resposta_falada = 0 notifica visualmente (canal visual permitido)");
    assert!(acoes_criticos.resposta_falada.is_none(), "Crítico com permite_resposta_falada = 0 não fala (Req 13.3)");
}

// ---------------------------------------------------------------------------
// Design seção 5.4 / Requisitos 6.7 e 16.3 — pureza e determinismo.
// ---------------------------------------------------------------------------

#[test]
fn teste_politica_atencao_e_pure_determinista() {
    // Mesmo instante injetado nas duas execuções: nenhuma diferença pode vir do relógio.
    let inicio = Instant::now();
    let executar = |inicio: Instant| -> (AcoesEmitir, AcoesEmitir, AcoesEmitir) {
        let mut alertas = sem_alertas();
        let config = config_padrao(TIPO_EVENTO_FALL, Severidade::Relevante);

        let (mut apos_primeira, acoes_primeira) =
            processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Normal, inicio);
        let (mut apos_segunda, acoes_segunda) =
            processar_evento(&mut apos_primeira, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Normal, inicio + Duration::from_secs(60));
        let (_, acoes_terceira) =
            processar_evento(&mut apos_segunda, &evento(TIPO_EVENTO_RECUPERACAO, Severidade::Informativo, SERVICO_ID), &config_para(TIPO_EVENTO_RECUPERACAO, Severidade::Informativo, true, true, DEBOUNCE_PADRAO), ModoOperacao::Normal, inicio + Duration::from_secs(120));

        (acoes_primeira, acoes_segunda, acoes_terceira)
    };

    let (notificou_1, atualizou_1, recuperou_1) = executar(inicio);
    let (notificou_2, atualizou_2, recuperou_2) = executar(inicio);

    assert_eq!(notificou_1, notificou_2, "Mesma entrada deve produzir o mesmo conjunto de efeitos na abertura do Alerta (pureza/determinismo)");
    assert_eq!(atualizou_1, atualizou_2, "Mesma entrada deve produzir o mesmo conjunto de efeitos no agrupamento");
    assert_eq!(recuperou_1, recuperou_2, "Mesma entrada deve produzir o mesmo conjunto de efeitos na recuperação");
}
