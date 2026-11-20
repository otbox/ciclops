//! # Suíte de testes da Política de Atenção (Política_Atenção) — Ciclops
//!
//! ## Fase RED (TDD) — alvo: `processar_evento` ainda não implementada
//!
//! Este arquivo é a **specification test suite** da Política_Atenção: deve compilar e passar
//! uma vez que a implementação de destino existir. No worktree atual (`branch testes/politica`,
//! base `e44dc91`) a função **ainda não foi implementada** (tarefa 3.6 do plano SDD pendente), e
//! por isso este arquivo **não compila**: o erro observado na fase RED é exatamente o de módulo
//! ausente `ciclops_core::atencao::politica` (`could not find `politica` in `atencao`) — consequência
//! direta da inexistente `crates/core/src/atencao/politica.rs` — e passa a ser, ao resolver-se o
//! módulo, o de "cannot find function `processar_evento`" / "cannot find enum `AcaoEmitir`" para
//! os itens que a implementação ainda não expõe. Nenhum erro de deslocamento de tipos, de paths
//! ou de nomes de campos foi observado: o estado RED confirmado é o esperado e correto; a fase
//! GREEN começa quando a implementação existir.
//!
//! ## Contrato codificado
//!
//! ```text
//! processar_evento(
//!     alertas_abertos: &mut AlertasAbertos,   // HashMap<(i64, String), AlertaAberto>
//!     evento: &Evento,                          // o Evento classificado
//!     config: &ConfigTipoEvento,                // configuração por tipo de Evento
//!     modo_operacao: ModoOperacao,
//!     agora: Instant,                           // clock injetado — sem leitura de relógio real, sem sleeps
//! ) -> (AlertasAbertos, Option<AcaoEmitir>)
//! ```
//!
//! ### `AcaoEmitir` — variantes mínimas assumidas (a implementar)
//!
//! - [`AcaoEmitir::NotificarVisual`] { .. }: notificação visual a entregar;
//! - [`AcaoEmitir::Falar`] { .. }: Resposta_Falada a entregar (Crítico com voz habilitada);
//! - [`AcaoEmitir::AtualizarContagem`] { .. }: incremento de contagem (ocorrência repetida dentro
//!   da janela de debounce);
//! - [`AcaoEmitir::Recuperacao`] { .. }: Alerta de recuperação a emitir.
//!
//! ## Fonte da verdade
//!
//! - Design: `.kiro/specs/ciclops/design.md` — seções 5.1 (estado em memória), 5.2 (fluxo com os
//!   nós `ALERTAVEL`, `EPISODIO`, `CONTAGEM`, `MANIF`, `MODOSUP`, `CFGTIPO`, `MARCAV`, `ATUALIZA`,
//!   `REGISTRA`, `NOVO`, `AGRUPA`), 5.3 (Regra "Resolvido": `ABERTO`/`LIMPA`/`MANI`) e 5.4
//!   (testabilidade/pureza); seção 25 (Decisão **Opção B**: um Alerta por episódio).
//! - Requisitos: `.kiro/specs/ciclops/requirements.md` — Requisitos 2 (2.1–2.4), 6 (6.1–6.5, 6.6,
//!   6.7) e 7 (7.1–7.4).

#[allow(dead_code)]
mod apoio;

use ciclops_core::atencao::politica::{processar_evento, AcaoEmitir};
use ciclops_core::modelo::{ConfigTipoEvento, ModoOperacao, Severidade};
use std::time::{Duration, Instant};

use apoio::politica_fixtures::{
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
    let agora = Instant::now();

    let (alertas_finais, acao) = processar_evento(&mut alertas, &evento_informativo, &config, ModoOperacao::Normal, agora);

    assert!(alertas_finais.is_empty(), "Evento Informativo não deve criar Alerta (Req 6.1)");
    assert!(acao.is_none(), "Evento Informativo não deve emitir ação — nem notificação visual nem Resposta_Falada (Req 6.1)");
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

    let (alertas_finais, acao) = processar_evento(&mut alertas, &evento, &config, ModoOperacao::Normal, agora);

    let alerta = alertas_finais
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Evento Relevante deve abrir Alerta aberto");
    assert_eq!(alerta.contagem, 1, "Alerta recém-criado começa com contagem 1");
    assert!(alerta.manifestado, "Modo Normal não suprime: Alerta Relevante nasce manifestado");
    assert_eq!(alerta.fim_contagem, agora + Duration::from_secs(DEBOUNCE_PADRAO as u64));

    assert!(matches!(acao, Some(AcaoEmitir::NotificarVisual { .. })), "Evento Relevante deve emitir notificação visual (Req 6.2)");
    assert!(!matches!(acao, Some(AcaoEmitir::Falar { .. })), "Evento Relevante não deve emitir Resposta_Falada — só visual (Req 6.2)");
}

#[test]
fn teste_evento_critico_emite_notificacao_visual_quando_fala_negada() {
    let mut alertas = sem_alertas();
    let evento = evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID);
    let config = config_para(TIPO_EVENTO_FALL, Severidade::Critico, true, false, DEBOUNCE_PADRAO);
    let agora = Instant::now();

    let (alertas_finais, acao) = processar_evento(&mut alertas, &evento, &config, ModoOperacao::Normal, agora);

    let alerta = alertas_finais
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Evento Crítico deve abrir Alerta aberto");
    assert_eq!(alerta.contagem, 1);
    assert!(alerta.manifestado);

    assert!(matches!(acao, Some(AcaoEmitir::NotificarVisual { .. })), "Evento Crítico notifica visualmente mesmo com permite_resposta_falada = 0 (Req 6.2)");
    assert!(!matches!(acao, Some(AcaoEmitir::Falar { .. })), "permite_resposta_falada = 0 deve negar a Resposta_Falada ao Crítico (Req 13.3)");
}

#[test]
fn teste_evento_critico_falou_resposta_falada_como_acao_quando_voz_habilitada() {
    let mut alertas = sem_alertas();
    let evento = evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID);
    let config = config_para(TIPO_EVENTO_FALL, Severidade::Critico, true, true, DEBOUNCE_PADRAO);
    let agora = Instant::now();

    let (alertas_finais, acao) = processar_evento(&mut alertas, &evento, &config, ModoOperacao::Normal, agora);

    let alerta = alertas_finais
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Evento Crítico deve abrir Alerta aberto");
    assert_eq!(alerta.contagem, 1);
    assert!(alerta.manifestado);

    assert!(matches!(acao, Some(AcaoEmitir::Falar { .. })), "Evento Crítico com voz habilitada (permite_resposta_falada = 1) deve emitir Resposta_Falada (Req 6.3)");
}

// ---------------------------------------------------------------------------
// Requisito 2.4 / 6.4 — Repetido (debounce): ocorrências dentro da janela viram UMA ação.
// ---------------------------------------------------------------------------

#[test]
fn teste_eventos_repetidos_agrupam_contagem_no_mesmo_alerta() {
    let mut alertas = sem_alertas();
    let config = config_padrao(TIPO_EVENTO_FALL, Severidade::Relevante);
    let agora = Instant::now();

    // Primeira ocorrência: cria Alerta (contagem = 1) e notifica visualmente.
    let (mut alertas_apos_primeira, acao_primeira) =
        processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Normal, agora);
    assert!(matches!(acao_primeira, Some(AcaoEmitir::NotificarVisual { .. })));

    // Segunda ocorrência dentro da janela: incrementa a contagem do MESMO Alerta.
    let (alertas_apos_segunda, acao_segunda) =
        processar_evento(&mut alertas_apos_primeira, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Normal, agora + Duration::from_secs(60));

    let alerta = alertas_apos_segunda
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Repetição dentro da janela deve manter o Alerta aberto");
    assert_eq!(alerta.contagem, 2, "Ocorrência repetida deve incrementar a contagem do Alerta existente");
    assert!(matches!(acao_segunda, Some(AcaoEmitir::AtualizarContagem { .. })), "Incremento dentro da janela deve emitir AtualizarContagem (Req 2.4/6.4)");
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
    let (alertas_finais, acao) = processar_evento(&mut alertas_apos_primeira, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Normal, agora + Duration::from_secs(400));

    let alerta = alertas_finais
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Episódio aberto deve sobreviver ao fim da janela de contagem (Opção B)");
    assert_eq!(alerta.contagem, 1, "Após fim_contagem a contagem deve congelar no último valor da janela");
    assert!(acao.is_none(), "Após fim_contagem (serviço ainda fora) nenhuma nova ação/notificação deve emitir (Opção B)");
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

    // Modo Concentração: Relevante cria Alerta com manifestado = false (suprimido), sem ação.
    let (mut alertas_concentracao, acao_concentracao) =
        processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Concentracao, agora);
    let alerta_concentracao = alertas_concentracao
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Modo Concentração ainda cria Alerta, com manifestado = false");
    assert!(!alerta_concentracao.manifestado);
    assert!(acao_concentracao.is_none());

    // Modo Normal: próximo evento do mesmo par (ainda dentro da janela) manifesta o Alerta
    // existente — mesma entrada, sem criar segundo Alerta.
    let (alertas_finais, acao_finais) =
        processar_evento(&mut alertas_concentracao, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Normal, agora + Duration::from_secs(10));

    let alerta = alertas_finais
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Manifestação tardia deve atualizar o Alerta existente, nunca criar outro");
    assert_eq!(alerta.contagem, 2, "Incremento da ocorrência + manifestação tardia");
    assert!(alerta.manifestado, "Modo Normal passou a permitir: Alerta deve ficar manifestado");
    assert!(matches!(acao_finais, Some(AcaoEmitir::NotificarVisual { .. })), "Manifestação tardia deve emitir notificação visual (Req 7.4)");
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
    let (alertas_finais, acao) = processar_evento(&mut alertas_apos_fall, &evento(TIPO_EVENTO_RECUPERACAO, Severidade::Informativo, SERVICO_ID), &config_recuperacao, ModoOperacao::Normal, agora + Duration::from_secs(50));

    assert!(alertas_finais.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).is_none(), "Recuperação deve encerrar o episódio (LIMPA) mesmo com Alerta original manifestado");
    assert!(matches!(acao, Some(AcaoEmitir::Recuperacao { .. })), "Recuperação só gera Alerta quando o Alerta original foi manifestado (Req 2.3/6.5)");

    // Caso B: original Relevante suprimido pelo Modo Concentração (manifestado = false) →
    // a recuperação não gera Alerta.
    let mut alertas_suprimido = sem_alertas();
    let config_fall_relevante = config_padrao(TIPO_EVENTO_FALL, Severidade::Relevante);
    let (mut alertas_apos_fall_suprimido, _) =
        processar_evento(&mut alertas_suprimido, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config_fall_relevante, ModoOperacao::Concentracao, agora);
    let (alertas_finais_suprimido, acao_suprimido) = processar_evento(
        &mut alertas_apos_fall_suprimido,
        &evento(TIPO_EVENTO_RECUPERACAO, Severidade::Informativo, SERVICO_ID),
        &config_recuperacao,
        ModoOperacao::Concentracao,
        agora + Duration::from_secs(50),
    );
    assert!(alertas_finais_suprimido.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).is_none(), "Recuperação deve encerrar o episódio mesmo quando o original foi suprimido");
    assert!(acao_suprimido.is_none(), "Recuperação de Alerta suprimido (nunca manifestado) não gera Alerta de recuperação (Req 6.5)");
}

// ---------------------------------------------------------------------------
// Requisitos 2.1/2.3/2.4/6.5 — após resolução, nova queda abre novo Alerta.
// ---------------------------------------------------------------------------

#[test]
fn teste_apos_resolucao_nova_queda_gera_novo_alerta() {
    let mut alertas = sem_alertas();
    let config = config_padrao(TIPO_EVENTO_FALL, Severidade::Critico);
    let agora = Instant::now();

    // Queda (Crítico, Normal) → Alerta.
    let (mut alertas_apos_queda_1, acao_queda_1) =
        processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID), &config, ModoOperacao::Normal, agora);
    assert!(matches!(acao_queda_1, Some(AcaoEmitir::Falar { .. })));

    // Recuperação → resolve o episódio.
    let (alertas_resolvidos, acao_recuperacao) =
        processar_evento(&mut alertas_apos_queda_1, &evento(TIPO_EVENTO_RECUPERACAO, Severidade::Informativo, SERVICO_ID), &config_para(TIPO_EVENTO_RECUPERACAO, Severidade::Informativo, true, true, DEBOUNCE_PADRAO), ModoOperacao::Normal, agora + Duration::from_secs(50));
    assert!(matches!(acao_recuperacao, Some(AcaoEmitir::Recuperacao { .. })));

    // Nova queda após a recuperação → novo Alerta (não incrementa o já resolvido).
    let (alertas_finais, acao_queda_2) =
        processar_evento(&mut alertas_resolvidos, &evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID), &config, ModoOperacao::Normal, agora + Duration::from_secs(60));

    let alerta = alertas_finais
        .get(&chave(SERVICO_ID, TIPO_EVENTO_FALL))
        .expect("Após recuperação, nova queda deve abrir novo Alerta (nunca reaproveitar episódio resolvido)");
    assert_eq!(alerta.contagem, 1, "Novo Alerta após recuperação começa com contagem 1");
    assert!(matches!(acao_queda_2, Some(AcaoEmitir::Falar { .. })), "Nova queda após recuperação deve emitir nova fala (AcaoEmitir::Falar)");
}

// ---------------------------------------------------------------------------
// Requisito 7 — Modos de operação.
// ---------------------------------------------------------------------------

#[test]
fn teste_modo_normal_nao_suprime_nada() {
    let mut alertas = sem_alertas();
    let config = config_padrao(TIPO_EVENTO_FALL, Severidade::Relevante);
    let (alertas_finais, acao) = processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Normal, Instant::now());
    let alerta = alertas_finais.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Modo Normal não suprime Relevante");
    assert!(alerta.manifestado);
    assert!(matches!(acao, Some(AcaoEmitir::NotificarVisual { .. })));

    let mut alertas_criticos = sem_alertas();
    let (alertas_criticos_finais, acao_criticos) = processar_evento(&mut alertas_criticos, &evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID), &config_padrao(TIPO_EVENTO_FALL, Severidade::Critico), ModoOperacao::Normal, Instant::now());
    let alerta_critico = alertas_criticos_finais.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Modo Normal não suprime Crítico");
    assert!(alerta_critico.manifestado);
    assert!(matches!(acao_criticos, Some(AcaoEmitir::Falar { .. })));
}

#[test]
fn teste_modo_concentracao_suprime_relevante_mantem_critico() {
    let mut alertas = sem_alertas();
    let config = config_padrao(TIPO_EVENTO_FALL, Severidade::Relevante);
    let (alertas_concentracao, acao_concentracao) = processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Concentracao, Instant::now());
    let alerta = alertas_concentracao.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Concentração cria Alerta com manifestado = false para Relevante");
    assert!(!alerta.manifestado);
    assert!(acao_concentracao.is_none(), "Concentração suprime Relevante (visual + fala)");

    let mut alertas_criticos = sem_alertas();
    let (alertas_criticos_finais, acao_criticos) = processar_evento(&mut alertas_criticos, &evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID), &config_padrao(TIPO_EVENTO_FALL, Severidade::Critico), ModoOperacao::Concentracao, Instant::now());
    let alerta_critico = alertas_criticos_finais.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Concentração mantém Crítico");
    assert!(alerta_critico.manifestado);
    assert!(matches!(acao_criticos, Some(AcaoEmitir::Falar { .. })));
}

#[test]
fn teste_modo_silencioso_suprime_informativo_e_relevante_mantem_critico() {
    let mut alertas_informativo = sem_alertas();
    let (alertas_informativo_finais, acao_informativo) = processar_evento(&mut alertas_informativo, &evento(TIPO_EVENTO_TEMPO_ESGOTADO, Severidade::Informativo, SERVICO_ID), &config_para(TIPO_EVENTO_TEMPO_ESGOTADO, Severidade::Informativo, true, true, DEBOUNCE_PADRAO), ModoOperacao::Silencioso, Instant::now());
    assert!(alertas_informativo_finais.is_empty());
    assert!(acao_informativo.is_none(), "Silencioso suprime Informativo");

    let mut alertas = sem_alertas();
    let (alertas_relevante, acao_relevante) = processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config_padrao(TIPO_EVENTO_FALL, Severidade::Relevante), ModoOperacao::Silencioso, Instant::now());
    let alerta = alertas_relevante.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Silencioso cria Alerta com manifestado = false para Relevante");
    assert!(!alerta.manifestado);
    assert!(acao_relevante.is_none(), "Silencioso suprime Relevante (visual + fala)");

    let mut alertas_criticos = sem_alertas();
    let (alertas_criticos_finais, acao_criticos) = processar_evento(&mut alertas_criticos, &evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID), &config_padrao(TIPO_EVENTO_FALL, Severidade::Critico), ModoOperacao::Silencioso, Instant::now());
    let alerta_critico = alertas_criticos_finais.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Silencioso mantém Crítico");
    assert!(alerta_critico.manifestado);
    assert!(matches!(acao_criticos, Some(AcaoEmitir::Falar { .. })));
}

// ---------------------------------------------------------------------------
// Requisito 13.3 / design seção 5.2 — gate CFGTIPO: restrição nunca estende a Severidade.
// ---------------------------------------------------------------------------

#[test]
fn teste_config_tipo_evento_restricao_nao_estende_o_que_a_severidade_permite() {
    // Informativo: nenhum canal pode fazer notificar/falar — a Restrição nunca estende a Severidade.
    let mut alertas_informativo = sem_alertas();
    let (alertas_informativo_finais, acao_informativo) = processar_evento(&mut alertas_informativo, &evento(TIPO_EVENTO_TEMPO_ESGOTADO, Severidade::Informativo, SERVICO_ID), &config_para(TIPO_EVENTO_TEMPO_ESGOTADO, Severidade::Informativo, false, false, DEBOUNCE_PADRAO), ModoOperacao::Normal, Instant::now());
    assert!(alertas_informativo_finais.is_empty());
    assert!(acao_informativo.is_none());

    // Relevante com permite_notificacao_visual = 0: o Alerta pode existir (modo Normal), sem notificação.
    let mut alertas_relevante = sem_alertas();
    let (alertas_relevante_finais, acao_relevante) = processar_evento(&mut alertas_relevante, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config_para(TIPO_EVENTO_FALL, Severidade::Relevante, false, true, DEBOUNCE_PADRAO), ModoOperacao::Normal, Instant::now());
    let alerta_relevante = alertas_relevante_finais.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Restrição visual não impede a existência do Alerta (apenas o canal de entrega)");
    assert!(alerta_relevante.manifestado, "O gate de modo (Normal) define manifestado; a restrição é sobre o canal, não sobre a existência");
    assert!(acao_relevante.is_none(), "Relevante com permite_notificacao_visual = 0 não notifica (Req 13.3)");

    // Crítico com permite_resposta_falada = 0: notifica visualmente, não fala.
    let mut alertas_criticos = sem_alertas();
    let (alertas_criticos_finais, acao_criticos) = processar_evento(&mut alertas_criticos, &evento(TIPO_EVENTO_FALL, Severidade::Critico, SERVICO_ID), &config_para(TIPO_EVENTO_FALL, Severidade::Critico, true, false, DEBOUNCE_PADRAO), ModoOperacao::Normal, Instant::now());
    let alerta_critico = alertas_criticos_finais.get(&chave(SERVICO_ID, TIPO_EVENTO_FALL)).expect("Crítico com permite_resposta_falada = 0 notifica visualmente (canal visual mantido)");
    assert!(alerta_critico.manifestado);
    assert!(matches!(acao_criticos, Some(AcaoEmitir::NotificarVisual { .. })), "Crítico com permite_resposta_falada = 0 notifica visualmente (canal visual permitido)");
    assert!(!matches!(acao_criticos, Some(AcaoEmitir::Falar { .. })), "Crítico com permite_resposta_falada = 0 não fala (Req 13.3)");
}

// ---------------------------------------------------------------------------
// Design seção 5.4 / Requisitos 6.7 e 16.3 — pureza e determinismismo.
// ---------------------------------------------------------------------------

#[test]
fn teste_politica_atencao_e_pure_determinista() {
    let executar = |inicio: Instant| -> (bool, bool, bool) {
        let mut alertas = sem_alertas();
        let config = config_padrao(TIPO_EVENTO_FALL, Severidade::Relevante);

        let (apos_primeira, acao_primeira) =
            processar_evento(&mut alertas, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Normal, inicio);
        let notificou_primeira = matches!(acao_primeira, Some(AcaoEmitir::NotificarVisual { .. }));

        let (apos_segunda, acao_segunda) =
            processar_evento(&mut apos_primeira, &evento(TIPO_EVENTO_FALL, Severidade::Relevante, SERVICO_ID), &config, ModoOperacao::Normal, inicio + Duration::from_secs(60));
        let atualizou_segunda = matches!(acao_segunda, Some(AcaoEmitir::AtualizarContagem { .. }));

        let (apos_terceira, acao_terceira) =
            processar_evento(&mut apos_segunda, &evento(TIPO_EVENTO_RECUPERACAO, Severidade::Informativo, SERVICO_ID), &config_para(TIPO_EVENTO_RECUPERACAO, Severidade::Informativo, true, true, DEBOUNCE_PADRAO), ModoOperacao::Normal, inicio + Duration::from_secs(120));
        let recuperou_terceira = matches!(acao_terceira, Some(AcaoEmitir::Recuperacao { .. }));

        (notificou_primeira, atualizou_segunda, recuperou_terceira)
    };

    let (notificou_1, atualizou_1, recuperou_1) = executar(Instant::now());
    let (notificou_2, atualizou_2, recuperou_2) = executar(Instant::now());

    assert_eq!(notificou_1, notificou_2, "A mesma sequência deve produzir a mesma decisão de notificação visual");
    assert_eq!(atualizou_1, atualizou_2, "A mesma sequência deve produzir a mesma decisão de atualização de contagem");
    assert_eq!(recuperou_1, recuperou_2, "A mesma sequência deve produzir a mesma decisão de recuperação");
}
