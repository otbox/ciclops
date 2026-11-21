//! Estado da janela do quickbar, separado de `egui` para ser testável (4.11).
//!
//! A janela **não fecha** ao enviar: ela executa o fluxo da seção 8.4 e mostra o
//! texto resultante nela mesma (Requisitos 5.4/9.3). Continua fechando ao
//! cancelar (Esc) ou ao perder o foco. Toda a decisão sobre o que exibir vive
//! aqui; a camada `eframe` em `main.rs` só desenha o estado e entrega eventos.

use crate::fluxo_consulta::RespostaFluxo;

/// Fase da interação na janela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fase {
    /// Campo livre para digitar a pergunta.
    Entrada,
    /// Fluxo em andamento em segundo plano; aguardando o texto.
    Aguardando,
    /// Resposta pronta para exibição na mesma janela.
    Resposta,
}

/// Estado de conteúdo da janela (sem dependência de UI).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EstadoJanela {
    /// Texto digitado pelo Usuário.
    pub pergunta: String,
    /// Texto exibido — exatamente o que seria entregue à fala (Task 6.15).
    pub resposta: String,
    pub fase: Fase,
}

impl EstadoJanela {
    pub fn nova() -> Self {
        Self {
            pergunta: String::new(),
            resposta: String::new(),
            fase: Fase::Entrada,
        }
    }

    /// Inicia o envio e devolve a pergunta aparada, se houver texto e a janela
    /// estiver pronta para uma nova pergunta. Evita disparos duplos enquanto o
    /// fluxo anterior ainda está em andamento.
    pub fn iniciar_envio(&mut self) -> Option<String> {
        if self.fase != Fase::Entrada {
            return None;
        }
        let pergunta = self.pergunta.trim().to_string();
        if pergunta.is_empty() {
            return None;
        }
        self.fase = Fase::Aguardando;
        Some(pergunta)
    }

    /// Exibe a resposta do fluxo na mesma janela. O texto é copiado sem
    /// alteração: o que aparece é exatamente o que seria falado.
    pub fn exibir(&mut self, resposta: RespostaFluxo) {
        self.resposta = resposta.texto;
        self.fase = Fase::Resposta;
    }

    /// Exibe uma falha de transporte/protocolo sem inventar um estado.
    pub fn exibir_erro(&mut self, mensagem: impl Into<String>) {
        self.resposta = mensagem.into();
        self.fase = Fase::Resposta;
    }

    /// Volta ao campo de entrada para uma nova pergunta.
    pub fn nova_pergunta(&mut self) {
        self.pergunta.clear();
        self.resposta.clear();
        self.fase = Fase::Entrada;
    }

    /// Texto atualmente exibido (vazio antes de qualquer resposta).
    pub fn texto_exibido(&self) -> &str {
        &self.resposta
    }
}

/// A janela já teve o foco e agora o perdeu: é o sinal para encerrar.
pub fn deve_fechar_por_foco(ja_teve_foco: bool, focado: bool) -> bool {
    ja_teve_foco && !focado
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::fluxo_consulta::OrigemResposta;

    fn resposta(texto: &str) -> RespostaFluxo {
        RespostaFluxo {
            texto: texto.to_string(),
            origem: OrigemResposta::Fallback,
        }
    }

    #[test]
    fn comeca_em_entrada_e_sem_texto_exibido() {
        let mut estado = EstadoJanela::nova();
        assert_eq!(estado.fase, Fase::Entrada);
        assert_eq!(estado.texto_exibido(), "");
        assert_eq!(estado.iniciar_envio(), None, "texto vazio não envia");
    }

    #[test]
    fn enviar_apara_e_entra_em_aguardando() {
        let mut estado = EstadoJanela::nova();
        estado.pergunta = "  estado do nginx  ".to_string();
        assert_eq!(estado.iniciar_envio().as_deref(), Some("estado do nginx"));
        assert_eq!(estado.fase, Fase::Aguardando);
        assert_eq!(estado.iniciar_envio(), None, "não dispara duas vezes");
    }

    #[test]
    fn exibe_texto_exatamente_como_vem_do_fluxo() {
        let mut estado = EstadoJanela::nova();
        estado.pergunta = "estado do nginx".to_string();
        estado.iniciar_envio();

        let texto = "nginx está operacional desde 2026-11-20T10:00:00-03:00";
        estado.exibir(resposta(texto));

        assert_eq!(estado.fase, Fase::Resposta);
        assert_eq!(estado.texto_exibido(), texto);
    }

    #[test]
    fn exibe_resposta_de_servico_inexistente_sem_estado_inventado() {
        let mut estado = EstadoJanela::nova();
        estado.exibir(resposta("não tenho esse dado: postgres"));
        assert_eq!(estado.texto_exibido(), "não tenho esse dado: postgres");
        for estado_inventado in ["operacional", "com problema", "indisponível"] {
            assert!(!estado.texto_exibido().contains(estado_inventado));
        }
    }

    #[test]
    fn nova_pergunta_limpa_e_volta_a_entrada() {
        let mut estado = EstadoJanela::nova();
        estado.pergunta = "estado do nginx".to_string();
        estado.iniciar_envio();
        estado.exibir(resposta("nginx está operacional desde t1"));

        estado.nova_pergunta();
        assert_eq!(estado.fase, Fase::Entrada);
        assert_eq!(estado.pergunta, "");
        assert_eq!(estado.texto_exibido(), "");
    }

    #[test]
    fn fecha_por_perda_de_foco_so_depois_de_ter_foco() {
        assert!(!deve_fechar_por_foco(false, false));
        assert!(!deve_fechar_por_foco(false, true));
        assert!(!deve_fechar_por_foco(true, true));
        assert!(deve_fechar_por_foco(true, false));
    }
}
