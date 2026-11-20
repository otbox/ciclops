use tracing::info;

/// Serviço D-Bus próprio do núcleo Ciclops, exposto no barramento de sessão
/// como `org.ciclops.Core` em `/org/ciclops/Core`.
///
/// Nesta fase (Capacidade 1), a chamada a `AbrirEntradaComando` apenas registra
/// que chegou; o `spawn` real do `ciclops-quickbar` será feito na tarefa 4.8.
#[derive(Debug, Default, Clone)]
pub struct ServicoCore;

#[zbus::interface(name = "org.ciclops.Core")]
impl ServicoCore {
    /// Solicita a abertura da entrada de comando (quickbar).
    ///
    /// Atalho de teclado configurado pelo usuário no Plasma chama este método.
    /// Por enquanto apenas loga a chegada da chamada.
    async fn abrir_entrada_comando(&self) {
        info!("Chamada D-Bus recebida: AbrirEntradaComando()");
    }
}

#[cfg(test)]
mod testes {
    use super::ServicoCore;

    #[tokio::test]
    async fn abrir_entrada_comando_nao_falha_e_retorna() {
        let servico = ServicoCore;
        // O método apenas loga; o contrato unitário é que a chamada conclui sem pânico/erro.
        servico.abrir_entrada_comando().await;
    }
}
