pub mod http;
pub mod processo;
pub mod registro;
pub mod systemd;

use crate::modelo::{AlvoColeta, ErroColeta, EstadoColetado, Permissao};
use async_trait::async_trait;

#[async_trait]
pub trait Coletor: Send + Sync {
    /// Identificador estável do tipo (ex.: "processo", "systemd", "http", "porta_rede", "arquivo_log").
    fn tipo(&self) -> &'static str;

    /// Executa uma verificação pontual.
    async fn verificar(&self, alvo: &AlvoColeta) -> Result<EstadoColetado, ErroColeta>;

    /// Permissões exigidas por este Coletor (tela de Permissões, Requisito 13.1).
    fn permissoes(&self) -> &[Permissao];
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeColetor;

    #[async_trait]
    impl Coletor for FakeColetor {
        fn tipo(&self) -> &'static str {
            "fake"
        }

        async fn verificar(&self, _alvo: &AlvoColeta) -> Result<EstadoColetado, ErroColeta> {
            Ok(EstadoColetado::Operacional { detalhe: Some("ok".into()) })
        }

        fn permissoes(&self) -> &[Permissao] {
            const PERMS: &[Permissao] = &[Permissao { descricao: "teste fake" }];
            PERMS
        }
    }

    #[tokio::test]
    async fn test_coletor_trait_object_safety() {
        let coletores: Vec<Box<dyn Coletor>> = vec![Box::new(FakeColetor)];
        let coletor = &coletores[0];

        assert_eq!(coletor.tipo(), "fake");
        assert_eq!(coletor.permissoes().len(), 1);
        assert_eq!(coletor.permissoes()[0].descricao, "teste fake");

        let alvo = AlvoColeta::Processo { nome_ou_pid: "123".into() };
        let res = coletor.verificar(&alvo).await;
        assert!(matches!(res, Ok(EstadoColetado::Operacional { .. })));
    }
}
