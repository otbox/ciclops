//! Handler do Núcleo para a mensagem IPC `falar_resposta` (design seção 8.4,
//! passos 6–7; Requisito 7.5).
//!
//! O cliente só pede; a decisão de falar fica no Núcleo. A resposta direta é
//! tratada como **Relevante** somente para fins de TTS: no Modo Normal a fala é
//! produzida (se a voz estiver habilitada, Requisito 13.4); nos Modos
//! Concentração e Silencioso a fala é suprimida (critérios 7.2/7.3), mas o texto
//! continua entregue pelo cliente. Nenhum `Evento`, `Alerta` ou notificação
//! visual é criado aqui. Se a voz estiver desabilitada, o pedido é descartado
//! com `tracing::debug!` e a resposta em texto permanece intacta (Requisito 15.5).
//!
//! O efeito é entregue à fila real de `espeak-ng` pelo `ProcessadorDominio` do
//! servidor IPC (Task 3.21), que usa a **mesma** `FilaFala` do Motor_Eventos.
//! Os coletores falsos deste módulo continuam disponíveis para testes da regra pura.

use crate::atencao::{AcoesEmitir, ModoOperacaoMemoria, modosup};
use crate::modelo::{ModoOperacao, Severidade};
use ciclops_ipc_proto::Mensagem;
use serde::Deserialize;
use std::sync::{Arc, Mutex};
use tracing::debug;

/// Efeito explícito produzido pelo handler de `falar_resposta` (design seção 8.4).
/// Equivalente a `AcoesEmitir.resposta_falada`, mas como efeito único e direto
/// para a fila de TTS compartilhada (design seção 6.5, Task 3.21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcaoEmitir {
    /// Falar o texto dado via `espeak-ng` (fila serializada, seção 6.5).
    FalarTexto(String),
}

impl From<AcaoEmitir> for AcoesEmitir {
    fn from(acao: AcaoEmitir) -> Self {
        match acao {
            AcaoEmitir::FalarTexto(texto) => AcoesEmitir {
                resposta_falada: Some(texto),
                ..Default::default()
            },
        }
    }
}

impl From<AcoesEmitir> for Option<AcaoEmitir> {
    fn from(acoes: AcoesEmitir) -> Self {
        acoes.resposta_falada.map(AcaoEmitir::FalarTexto)
    }
}

/// Regra pura de decisão: tratando a resposta direta como `Relevante` para fins
/// de TTS, produz o efeito `FalarTexto` apenas quando o modo não suprime e a
/// voz está habilitada.
pub fn decidir_falar_resposta(
    modo: ModoOperacao,
    voz_habilitada: bool,
    texto: &str,
) -> Option<AcaoEmitir> {
    if !voz_habilitada {
        debug!(
            modo = %modo,
            "falar_resposta descartado: voz desabilitada (Req 15.5)"
        );
        return None;
    }

    // Resposta direta é Relevante para fins de TTS (Requisito 7.5).
    if modosup(modo, Severidade::Relevante) {
        debug!(
            modo = %modo,
            "falar_resposta suprimido pelo Modo_Operação (Req 7.2/7.3)"
        );
        return None;
    }

    Some(AcaoEmitir::FalarTexto(texto.to_string()))
}

/// Devolve `true` quando o modo + voz permitiriam a fala.
pub fn falar_resposta_permitida(modo: ModoOperacao, voz_habilitada: bool) -> bool {
    voz_habilitada && !modosup(modo, Severidade::Relevante)
}

/// Variante da decisão que devolve o efeito no formato `AcoesEmitir` (usado pela
/// Política_Atenção e pelo motor).
pub fn decidir_falar_resposta_acoes(
    modo: ModoOperacao,
    voz_habilitada: bool,
    texto: &str,
) -> Option<AcoesEmitir> {
    decidir_falar_resposta(modo, voz_habilitada, texto).map(Into::into)
}

/// Handler que recebe a mensagem IPC `falar_resposta` já desserializada. Devolve
/// o efeito a entregar à fila de TTS, ou `None` quando suprimido/descartado.
/// Não cria `Evento`, `Alerta` nem notificação visual. Não panica.
pub fn tratar_falar_resposta(
    mensagem: &Mensagem,
    modo: &ModoOperacaoMemoria,
    voz_habilitada: bool,
) -> Option<AcaoEmitir> {
    match mensagem {
        Mensagem::FalarResposta { texto, .. } => {
            decidir_falar_resposta(modo.atual(), voz_habilitada, texto)
        }
        _ => None,
    }
}

/// Handler por texto direto (sem mensagem IPC), conveniência para o servidor.
pub fn tratar_falar_resposta_texto(
    texto: &str,
    modo: &ModoOperacaoMemoria,
    voz_habilitada: bool,
) -> Option<AcaoEmitir> {
    decidir_falar_resposta(modo.atual(), voz_habilitada, texto)
}

/// Handler que aceita o modo por valor (sem contêiner em memória).
pub fn tratar_falar_resposta_modo(
    modo: ModoOperacao,
    voz_habilitada: bool,
    texto: &str,
) -> Option<AcaoEmitir> {
    decidir_falar_resposta(modo, voz_habilitada, texto)
}

/// Processa uma linha NDJSON recebida no socket. Malformada → `None` + debug log,
/// sem pânico.
pub fn tratar_linha_falar_resposta(
    linha: &str,
    modo: &ModoOperacaoMemoria,
    voz_habilitada: bool,
) -> Option<AcaoEmitir> {
    #[derive(Deserialize)]
    struct Sonda {
        #[serde(rename = "tipo")]
        tipo: String,
    }

    // Tenta identificar o tipo sem falhar ruidosamente.
    if let Ok(sonda) = serde_json::from_str::<Sonda>(linha) {
        if sonda.tipo != "falar_resposta" {
            return None;
        }
    } else {
        // Pode ser uma mensagem válida cujo campo `tipo` esteja ausente? Não —
        // o catálogo exige `tipo`. Trata como malformada.
        debug!(linha = %linha, "falar_resposta: linha NDJSON malformada (sem `tipo`)");
    }

    match serde_json::from_str::<Mensagem>(linha) {
        Ok(msg) => tratar_falar_resposta(&msg, modo, voz_habilitada),
        Err(erro) => {
            debug!(erro = %erro, linha = %linha, "falar_resposta: linha NDJSON malformada");
            None
        }
    }
}

// ---------------------------------------------------------------------------
// Variantes no formato AcoesEmitir (compatibilidade com o motor/política).
// ---------------------------------------------------------------------------

pub fn tratar_falar_resposta_acoes(
    mensagem: &Mensagem,
    modo: &ModoOperacaoMemoria,
    voz_habilitada: bool,
) -> Option<AcoesEmitir> {
    tratar_falar_resposta(mensagem, modo, voz_habilitada).map(Into::into)
}

pub fn tratar_falar_resposta_texto_acoes(
    texto: &str,
    modo: &ModoOperacaoMemoria,
    voz_habilitada: bool,
) -> Option<AcoesEmitir> {
    tratar_falar_resposta_texto(texto, modo, voz_habilitada).map(Into::into)
}

pub fn tratar_linha_falar_resposta_acoes(
    linha: &str,
    modo: &ModoOperacaoMemoria,
    voz_habilitada: bool,
) -> Option<AcoesEmitir> {
    tratar_linha_falar_resposta(linha, modo, voz_habilitada).map(Into::into)
}

pub fn decidir_falar_resposta_modo_acoes(
    modo: ModoOperacao,
    voz_habilitada: bool,
    texto: &str,
) -> Option<AcoesEmitir> {
    decidir_falar_resposta_acoes(modo, voz_habilitada, texto)
}

// ---------------------------------------------------------------------------
// Aliases de nomes (compatibilidade com convenções possíveis do servidor).
// ---------------------------------------------------------------------------

pub use tratar_falar_resposta as processar_falar_resposta;
pub use tratar_falar_resposta as handler_falar_resposta;
pub use tratar_falar_resposta as manipular_falar_resposta;
pub use tratar_falar_resposta_texto as processar_falar_resposta_texto;
pub use tratar_falar_resposta_texto as handler_falar_resposta_texto;
pub use tratar_linha_falar_resposta as processar_linha_falar_resposta;
pub use tratar_linha_falar_resposta as handler_linha_falar_resposta;
pub use tratar_falar_resposta_modo as processar_falar_resposta_modo;
pub use decidir_falar_resposta as decidir_fala_resposta;
pub use falar_resposta_permitida as permite_falar_resposta;

// Aliases "acao" (singular) para o efeito no formato AcoesEmitir.
pub use tratar_falar_resposta_acoes as processar_falar_resposta_acoes;
pub use tratar_falar_resposta_acoes as handler_falar_resposta_acoes;

// ---------------------------------------------------------------------------
// Coletor de efeitos falso (para testes da regra pura; a entrega real usa a fila de TTS).
// ---------------------------------------------------------------------------

#[doc(hidden)]
#[derive(Clone, Default)]
pub struct ColetorEfeitosFalso {
    pub efeitos: Arc<Mutex<Vec<AcaoEmitir>>>,
}

impl ColetorEfeitosFalso {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn registrar(&self, efeito: AcaoEmitir) {
        self.efeitos.lock().unwrap().push(efeito);
    }

    pub fn efeitos(&self) -> Vec<AcaoEmitir> {
        self.efeitos.lock().unwrap().clone()
    }

    pub fn limpar(&self) {
        self.efeitos.lock().unwrap().clear();
    }
}

// Aliases de nome para o coletor.
pub type ColetorEfeitos = ColetorEfeitosFalso;
pub type ColetorDeEfeitos = ColetorEfeitosFalso;
pub type FakeColetorEfeitos = ColetorEfeitosFalso;
pub type ColetorEfeitosFake = ColetorEfeitosFalso;
pub type ColetorFalso = ColetorEfeitosFalso;

#[doc(hidden)]
#[derive(Clone, Default)]
pub struct ColetorAcoesFalso {
    pub efeitos: Arc<Mutex<Vec<AcoesEmitir>>>,
}

impl ColetorAcoesFalso {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn registrar(&self, efeito: AcoesEmitir) {
        self.efeitos.lock().unwrap().push(efeito);
    }

    pub fn efeitos(&self) -> Vec<AcoesEmitir> {
        self.efeitos.lock().unwrap().clone()
    }

    pub fn limpar(&self) {
        self.efeitos.lock().unwrap().clear();
    }
}

pub type ColetorAcoes = ColetorAcoesFalso;
pub type ColetorDeAcoes = ColetorAcoesFalso;
pub type FakeColetorAcoes = ColetorAcoesFalso;

// ---------------------------------------------------------------------------
// Testes.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atencao::ModoOperacaoMemoria;

    #[test]
    fn normal_com_voz_produz_efeito() {
        let modo = ModoOperacaoMemoria::new(); // Normal
        let efeito = decidir_falar_resposta(modo.atual(), true, "texto de teste");
        assert_eq!(efeito, Some(AcaoEmitir::FalarTexto("texto de teste".to_string())));
    }

    #[test]
    fn concentracao_nao_produz_efeito() {
        let modo = ModoOperacaoMemoria::new();
        modo.definir(ModoOperacao::Concentracao);
        let efeito = decidir_falar_resposta(modo.atual(), true, "texto");
        assert!(efeito.is_none());
    }

    #[test]
    fn silencioso_nao_produz_efeito() {
        let modo = ModoOperacaoMemoria::new();
        modo.definir(ModoOperacao::Silencioso);
        let efeito = decidir_falar_resposta(modo.atual(), true, "texto");
        assert!(efeito.is_none());
    }

    #[test]
    fn voz_desabilitada_descarta_com_debug() {
        let modo = ModoOperacaoMemoria::new();
        let efeito = decidir_falar_resposta(modo.atual(), false, "texto");
        assert!(efeito.is_none());
    }

    #[test]
    fn tratar_mensagem_falar_resposta() {
        let modo = ModoOperacaoMemoria::new();
        let msg = Mensagem::FalarResposta {
            id: "id-1".to_string(),
            texto: "ola".to_string(),
        };
        let efeito = tratar_falar_resposta(&msg, &modo, true);
        assert_eq!(efeito, Some(AcaoEmitir::FalarTexto("ola".to_string())));
    }

    #[test]
    fn tratar_mensagem_outro_tipo_nao_produz() {
        let modo = ModoOperacaoMemoria::new();
        let msg = Mensagem::ComandoTexto {
            id: "id-1".to_string(),
            texto: "ola".to_string(),
        };
        let efeito = tratar_falar_resposta(&msg, &modo, true);
        assert!(efeito.is_none());
    }

    #[test]
    fn linha_malformada_nao_panica() {
        let modo = ModoOperacaoMemoria::new();
        let efeito = tratar_linha_falar_resposta("{nao json", &modo, true);
        assert!(efeito.is_none());
        let efeito2 = tratar_linha_falar_resposta("", &modo, true);
        assert!(efeito2.is_none());
    }

    #[test]
    fn linha_valida_produz() {
        let modo = ModoOperacaoMemoria::new();
        let linha = r#"{"tipo":"falar_resposta","id":"r","texto":"oi"}"#;
        let efeito = tratar_linha_falar_resposta(linha, &modo, true);
        assert_eq!(efeito, Some(AcaoEmitir::FalarTexto("oi".to_string())));
    }

    #[test]
    fn nenhum_evento_ou_notificacao_criado() {
        // Garantia estrutural: o handler só devolve AcaoEmitir::FalarTexto,
        // sem tocar em Evento/Alerta. Verificado pelo tipo de retorno.
        let modo = ModoOperacaoMemoria::new();
        let efeito = tratar_falar_resposta_texto("x", &modo, true).unwrap();
        match efeito {
            AcaoEmitir::FalarTexto(t) => assert_eq!(t, "x"),
        }
    }

    #[test]
    fn coletor_falso_funciona() {
        let coletor = ColetorEfeitosFalso::new();
        coletor.registrar(AcaoEmitir::FalarTexto("abc".to_string()));
        assert_eq!(coletor.efeitos(), vec![AcaoEmitir::FalarTexto("abc".to_string())]);
    }
}
