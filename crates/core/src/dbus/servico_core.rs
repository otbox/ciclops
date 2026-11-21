use std::process::Command;

use tracing::{error, info};

/// Serviço D-Bus próprio do núcleo Ciclops, exposto no barramento de sessão
/// como `org.ciclops.Core` em `/org/ciclops/Core`.
///
/// `AbrirEntradaComando()` é invocado pelo atalho de teclado configurado pelo
/// usuário no Plasma (design seção 8.3) e faz `spawn` do `ciclops-quickbar`.
#[derive(Debug, Default, Clone)]
pub struct ServicoCore;

#[zbus::interface(name = "org.ciclops.Core")]
impl ServicoCore {
    /// Solicita a abertura da entrada de comando (quickbar).
    ///
    /// Atalho de teclado configurado pelo usuário no Plasma chama este método.
    /// Faz `spawn` do binário `ciclops-quickbar`; falhas de execução são
    /// registradas em log e nunca derrubam o daemon (restrição global).
    async fn abrir_entrada_comando(&self) {
        info!("Chamada D-Bus recebida: AbrirEntradaComando()");
        match Command::new("ciclops-quickbar").spawn() {
            Ok(_) => {
                info!("ciclops-quickbar solicitado a partir de AbrirEntradaComando()");
            }
            Err(erro) => {
                error!(
                    erro = %erro,
                    "Falha ao abrir o quickbar (ciclops-quickbar) a partir de AbrirEntradaComando()"
                );
            }
        }
    }
}

#[cfg(test)]
mod testes {
    use super::ServicoCore;

    #[tokio::test]
    async fn abrir_entrada_comando_nao_falha_e_retorna() {
        let servico = ServicoCore;
        // O método faz spawn do quickbar (que pode não existir no ambiente de
        // teste); o contrato unitário é que a chamada conclui sem pânico/erro
        // independentemente do resultado do spawn.
        servico.abrir_entrada_comando().await;
    }
}
