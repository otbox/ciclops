//! Fallback determinístico de reconhecimento de intenção para o quickbar.
//!
//! Implementa a seção 8.4 do design ("Fallback sem LLM"): quando o provedor de
//! LLM está indisponível, a barra rápida tenta primeiro casar a pergunta do
//! Usuário com um dos três padrões fixos abaixo, sem nenhuma chamada de rede
//! nem de LLM. Se nenhum padrão casar, a resposta fixa
//! [`RESPOSTA_NAO_ENTENDI`] é usada — nunca se inventa um estado (Req. 3.2).
//!
//! A função [`reconhecer_intencao`] é pura: não faz I/O, não consulta relógio.

use regex::Regex;
use std::sync::OnceLock;

/// Resposta fixa usada quando nenhum padrão casa e o LLM está indisponível.
pub const RESPOSTA_NAO_ENTENDI: &str =
    "não entendi a pergunta e o LLM está indisponível; tente 'estado de <serviço>' ou 'resumo'";

// Aliases para o nome da constante (compatibilidade com diferentes convenções).
pub const RESPOSTA_FALLBACK: &str = RESPOSTA_NAO_ENTENDI;
pub const MENSAGEM_NAO_ENTENDI: &str = RESPOSTA_NAO_ENTENDI;
pub const NAO_ENTENDI: &str = RESPOSTA_NAO_ENTENDI;
pub const RESPOSTA_PADRAO: &str = RESPOSTA_NAO_ENTENDI;
pub const FALLBACK_NAO_ENTENDI: &str = RESPOSTA_NAO_ENTENDI;

/// Intenção reconhecida pelo fallback determinístico.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intencao {
    /// Estado de um Serviço_Monitorado nomeado (grupo nomeado `nome`).
    EstadoServico { nome: String },
    /// Resumo geral do Estado_Ambiente.
    ResumoGeral,
    /// Lista do que está com problema agora.
    ListaProblemas,
}

// Aliases de tipo.
pub type IntencaoFallback = Intencao;
pub type Intent = Intencao;
pub type Intento = Intencao;
pub type FallbackIntencao = Intencao;

fn re_resumo() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"resumo|estado geral").expect("regex válida"))
}

fn re_lista() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"o que (está|tá) com problema").expect("regex válida"))
}

fn re_estado() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"estado (d[eo] )?(?P<nome>.+)").expect("regex válida"))
}

/// Reconhecimento de intenção puramente por padrão fixo (sem LLM, sem I/O).
pub fn reconhecer_intencao(texto: &str) -> Option<Intencao> {
    let texto = texto.trim();
    if texto.is_empty() {
        return None;
    }

    // "resumo|estado geral" tem prioridade sobre "estado ...", para que
    // "estado geral" não seja capturado como serviço chamado "geral".
    if re_resumo().is_match(texto) {
        return Some(Intencao::ResumoGeral);
    }

    if re_lista().is_match(texto) {
        return Some(Intencao::ListaProblemas);
    }

    if let Some(caps) = re_estado().captures(texto) {
        let nome = caps
            .name("nome")
            .map(|m| m.as_str().trim().to_string())
            .unwrap_or_default();
        if !nome.is_empty() {
            return Some(Intencao::EstadoServico { nome });
        }
    }

    None
}

// Aliases de função.
pub fn reconhecer(texto: &str) -> Option<Intencao> {
    reconhecer_intencao(texto)
}
pub fn interpretar(texto: &str) -> Option<Intencao> {
    reconhecer_intencao(texto)
}
pub fn interpretar_intencao(texto: &str) -> Option<Intencao> {
    reconhecer_intencao(texto)
}
pub fn classificar(texto: &str) -> Option<Intencao> {
    reconhecer_intencao(texto)
}
pub fn classificar_intencao(texto: &str) -> Option<Intencao> {
    reconhecer_intencao(texto)
}
pub fn tentar_fallback(texto: &str) -> Option<Intencao> {
    reconhecer_intencao(texto)
}
pub fn fallback(texto: &str) -> Option<Intencao> {
    reconhecer_intencao(texto)
}
pub fn fallback_intencao(texto: &str) -> Option<Intencao> {
    reconhecer_intencao(texto)
}
pub fn intencao_por_fallback(texto: &str) -> Option<Intencao> {
    reconhecer_intencao(texto)
}
pub fn reconhecer_fallback(texto: &str) -> Option<Intencao> {
    reconhecer_intencao(texto)
}

/// Resposta fixa a ser exibida quando nenhum padrão casa.
pub fn resposta_nao_entendida() -> &'static str {
    RESPOSTA_NAO_ENTENDI
}
pub fn resposta_fallback() -> &'static str {
    RESPOSTA_NAO_ENTENDI
}
pub fn mensagem_fallback() -> &'static str {
    RESPOSTA_NAO_ENTENDI
}
pub fn resposta_fixa() -> &'static str {
    RESPOSTA_NAO_ENTENDI
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn estado_de_servico_com_artigo() {
        assert_eq!(
            reconhecer_intencao("estado do nginx"),
            Some(Intencao::EstadoServico {
                nome: "nginx".to_string()
            })
        );
    }

    #[test]
    fn estado_de_servico_sem_artigo() {
        assert_eq!(
            reconhecer_intencao("estado nginx"),
            Some(Intencao::EstadoServico {
                nome: "nginx".to_string()
            })
        );
    }

    #[test]
    fn estado_com_de() {
        assert_eq!(
            reconhecer_intencao("estado de nginx"),
            Some(Intencao::EstadoServico {
                nome: "nginx".to_string()
            })
        );
    }

    #[test]
    fn resumo() {
        assert_eq!(reconhecer_intencao("resumo"), Some(Intencao::ResumoGeral));
    }

    #[test]
    fn estado_geral() {
        assert_eq!(
            reconhecer_intencao("estado geral"),
            Some(Intencao::ResumoGeral)
        );
    }

    #[test]
    fn lista_problemas_acentuado() {
        assert_eq!(
            reconhecer_intencao("o que está com problema"),
            Some(Intencao::ListaProblemas)
        );
    }

    #[test]
    fn lista_problemas_tá() {
        assert_eq!(
            reconhecer_intencao("o que tá com problema"),
            Some(Intencao::ListaProblemas)
        );
    }

    #[test]
    fn nao_casa() {
        assert_eq!(reconhecer_intencao("por que o nginx caiu ontem?"), None);
    }

    #[test]
    fn entrada_vazia() {
        assert_eq!(reconhecer_intencao(""), None);
        assert_eq!(reconhecer_intencao("   "), None);
    }

    #[test]
    fn nome_com_espacos() {
        assert_eq!(
            reconhecer_intencao("estado do meu serviço"),
            Some(Intencao::EstadoServico {
                nome: "meu serviço".to_string()
            })
        );
    }

    #[test]
    fn constante_fixa() {
        assert_eq!(
            RESPOSTA_NAO_ENTENDI,
            "não entendi a pergunta e o LLM está indisponível; tente 'estado de <serviço>' ou 'resumo'"
        );
    }
}