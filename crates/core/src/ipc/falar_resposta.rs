//! Handler do Núcleo para a mensagem IPC `falar_resposta` (design seção 8.4,
//! passos 6–7; Requisito 7.5).
//!
//! O cliente só pede; a decisão de falar fica no Núcleo. A resposta direta é
//! tratada como **Relevante** somente para fins de TTS: no Modo Normal a fala é
//! produzida (se a voz estiver habilitada, Requisito 13.4); nos Modos
//! Concentração e Silencioso a fala é suprimida (critérios 7.2/7.3), mas o texto
//! continua entregue pelo cliente. Nenhum `Evento`, `Alerta` ou notificação
//! visual é criado aqui: o efeito é somente `AcoesEmitir.resposta_falada`, sem
//! tocar nos demais canais. Se a voz estiver desabilitada, o pedido é descartado
//! com `tracing::debug!` e a resposta em texto permanece intacta (Requisito 15.5).
//!
//! O efeito é entregue à fila real de `espeak-ng` pelo `ProcessadorDominio` do
//! servidor IPC (Task 3.21), que usa a **mesma** `FilaFala` do Motor_Eventos.
//! Os coletores falsos deste módulo continuam disponíveis para testes da regra pura
//! e para o processador sem TTS ligado.

use crate::atencao::{AcoesEmitir, ModoOperacaoMemoria, modosup};
use crate::modelo::{ModoOperacao, Severidade};
use ciclops_ipc_proto::Mensagem;
use std::sync::{Arc, Mutex};
use tracing::debug;

/// Regra pura de decisão: tratando a resposta direta como `Relevante` para fins
/// de TTS, produz o efeito de fala apenas quando o modo não suprime e a voz está
/// habilitada. Nenhum outro canal de `AcoesEmitir` é preenchido.
pub fn decidir_falar_resposta(
    modo: ModoOperacao,
    voz_habilitada: bool,
    texto: &str,
) -> Option<AcoesEmitir> {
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

    Some(AcoesEmitir {
        resposta_falada: Some(texto.to_string()),
        ..Default::default()
    })
}

/// Único ponto de entrada do handler: recebe a mensagem IPC `falar_resposta` já
/// desserializada, consulta o `Modo_Operação` vigente no Núcleo e devolve o efeito
/// de fala, ou `None` quando suprimido/descartado. O cliente nunca decide o modo.
/// Não cria `Evento`, `Alerta` nem notificação visual. Não panica.
pub fn tratar_falar_resposta(
    mensagem: &Mensagem,
    modo: &ModoOperacaoMemoria,
    voz_habilitada: bool,
) -> Option<AcoesEmitir> {
    match mensagem {
        Mensagem::FalarResposta { texto, .. } => {
            decidir_falar_resposta(modo.atual(), voz_habilitada, texto)
        }
        _ => None,
    }
}

/// Coletor falso de efeitos, usado pelo servidor quando a fila real de `espeak-ng`
/// não está ligada (bootstrap sem TTS e testes de integração). Compartilha o
/// armazenamento entre clones para que o chamador (por exemplo, um teste de integração
/// com `UnixStream`) possa inspecionar os efeitos registrados pela tarefa da conexão.
#[doc(hidden)]
#[derive(Clone, Default)]
pub struct ColetorEfeitosFalso {
    pub efeitos: Arc<Mutex<Vec<AcoesEmitir>>>,
}

impl ColetorEfeitosFalso {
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

// ---------------------------------------------------------------------------
// Testes.
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_com_voz_produz_efeito() {
        let modo = ModoOperacaoMemoria::new(); // Normal
        let efeito = decidir_falar_resposta(modo.atual(), true, "texto de teste");
        assert_eq!(
            efeito,
            Some(AcoesEmitir {
                resposta_falada: Some("texto de teste".to_string()),
                ..Default::default()
            })
        );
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
        assert_eq!(
            efeito,
            Some(AcoesEmitir {
                resposta_falada: Some("ola".to_string()),
                ..Default::default()
            })
        );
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
    fn nenhum_evento_ou_notificacao_criado() {
        // Garantia estrutural: o handler só preenche `resposta_falada`, deixando
        // os canais de notificação visual, contagem e recuperação intactos.
        let modo = ModoOperacaoMemoria::new();
        let efeito = decidir_falar_resposta(modo.atual(), true, "x").unwrap();
        assert_eq!(efeito.resposta_falada.as_deref(), Some("x"));
        assert!(efeito.notificacao_visual.is_none());
        assert!(efeito.atualizacao_contagem.is_none());
        assert!(efeito.recuperacao.is_none());
    }

    #[test]
    fn coletor_falso_funciona() {
        let coletor = ColetorEfeitosFalso::new();
        let efeito = AcoesEmitir {
            resposta_falada: Some("abc".to_string()),
            ..Default::default()
        };
        coletor.registrar(efeito.clone());
        assert_eq!(coletor.efeitos(), vec![efeito]);
        coletor.limpar();
        assert!(coletor.efeitos().is_empty());
    }
}
