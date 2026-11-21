use super::http::ColetorHttp;
use super::processo::ColetorProcesso;
use super::systemd::ColetorSystemd;
use super::Coletor;
use crate::modelo::{AlvoColeta, ErroColeta, EstadoColetado, ResultadoColeta};
use rusqlite::Connection;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct ServicoMonitorado {
    pub id: i64,
    pub nome: String,
    pub tipo_verificacao: String,
    pub alvo: AlvoColeta,
    pub intervalo_segundos: u32,
    pub timeout_segundos: u32,
    pub debounce_segundos: Option<u32>,
    pub ativo: bool,
    pub criado_em: String,
}

#[derive(Clone)]
pub struct RegistroColetores {
    coletores: HashMap<&'static str, Arc<dyn Coletor>>,
}

impl Default for RegistroColetores {
    fn default() -> Self {
        Self::new()
    }
}

impl RegistroColetores {
    pub fn new() -> Self {
        let mut registro = Self {
            coletores: HashMap::new(),
        };
        registro.registrar(Arc::new(ColetorProcesso::new()));
        registro.registrar(Arc::new(ColetorSystemd::new()));
        registro.registrar(Arc::new(ColetorHttp::new()));
        registro
    }

    pub fn registrar(&mut self, coletor: Arc<dyn Coletor>) {
        self.coletores.insert(coletor.tipo(), coletor);
    }

    pub fn obter(&self, tipo: &str) -> Option<Arc<dyn Coletor>> {
        self.coletores.get(tipo).cloned()
    }

    /// Tipos de verificação registrados (chaves do mapa, em ordem alfabética) —
    /// usada pela Tela_Permissoes (Requisito 13.1).
    pub fn tipos_registrados(&self) -> Vec<&'static str> {
        let mut tipos: Vec<&'static str> = self.coletores.keys().copied().collect();
        tipos.sort_unstable();
        tipos
    }

    pub fn integracao_habilitada(conn: &Connection, tipo_verificacao: &str) -> bool {
        let query = "SELECT habilitado FROM integracoes_habilitadas WHERE tipo_verificacao = ?";
        let res: Result<i64, _> = conn.query_row(query, [tipo_verificacao], |r| r.get(0));
        match res {
            Ok(hab) => hab == 1,
            Err(_) => false,
        }
    }

    /// Despacha uma verificação pontual com verificação de integração e timeout uniforme.
    /// Retorna `Ok(None)` se a integração estiver desabilitada (pula o despacho).
    pub async fn despachar(
        &self,
        servico: &ServicoMonitorado,
        integracao_ativa: bool,
    ) -> Result<Option<ResultadoColeta>, ErroColeta> {
        if !integracao_ativa {
            return Ok(None);
        }

        let coletor = match self.obter(&servico.tipo_verificacao) {
            Some(c) => c,
            None => {
                return Err(ErroColeta::ColetorIndisponivel(format!(
                    "Nenhum coletor registrado para o tipo '{}'",
                    servico.tipo_verificacao
                )))
            }
        };

        let timeout_dur = Duration::from_secs(servico.timeout_segundos.max(1) as u64);
        let alvo = servico.alvo.clone();

        let resultado: Result<EstadoColetado, ErroColeta> = match tokio::time::timeout(
            timeout_dur,
            async move { coletor.verificar(&alvo).await },
        )
        .await
        {
            Ok(res) => res,
            Err(_) => Err(ErroColeta::TempoEsgotado),
        };

        // Vazamento estático seguro para a string de tipo de verificação
        let tipo_static = match servico.tipo_verificacao.as_str() {
            "processo" => "processo",
            "systemd" => "systemd",
            "http" => "http",
            "porta_rede" => "porta_rede",
            "arquivo_log" => "arquivo_log",
            _ => "desconhecido",
        };

        Ok(Some(ResultadoColeta {
            servico_id: servico.id,
            tipo_verificacao: tipo_static,
            resultado,
            coletado_em: Instant::now(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modelo::Permissao;
    use async_trait::async_trait;

    struct FakeHangColetor;

    #[async_trait]
    impl Coletor for FakeHangColetor {
        fn tipo(&self) -> &'static str {
            "fake_hang"
        }

        async fn verificar(&self, _alvo: &AlvoColeta) -> Result<EstadoColetado, ErroColeta> {
            tokio::time::sleep(Duration::from_secs(10)).await;
            Ok(EstadoColetado::Operacional { detalhe: None })
        }

        fn permissoes(&self) -> &[Permissao] {
            &[]
        }
    }

    #[tokio::test]
    async fn test_timeout_uniforme_converte_para_tempo_esgotado() {
        let mut registro = RegistroColetores::new();
        registro.registrar(Arc::new(FakeHangColetor));

        let srv = ServicoMonitorado {
            id: 1,
            nome: "teste_hang".into(),
            tipo_verificacao: "fake_hang".into(),
            alvo: AlvoColeta::Processo {
                nome_ou_pid: "1".into(),
            },
            intervalo_segundos: 10,
            timeout_segundos: 1, // timeout curto de 1s
            debounce_segundos: None,
            ativo: true,
            criado_em: "2026-01-01".into(),
        };

        let resultado = registro
            .despachar(&srv, true)
            .await
            .expect("despacho falhou")
            .expect("deveria retornar resultado");

        assert!(matches!(resultado.resultado, Err(ErroColeta::TempoEsgotado)));
    }

    #[tokio::test]
    async fn test_integracao_desabilitada_pula_despacho() {
        let registro = RegistroColetores::new();
        let srv = ServicoMonitorado {
            id: 2,
            nome: "teste_desab".into(),
            tipo_verificacao: "processo".into(),
            alvo: AlvoColeta::Processo {
                nome_ou_pid: "1".into(),
            },
            intervalo_segundos: 10,
            timeout_segundos: 5,
            debounce_segundos: None,
            ativo: true,
            criado_em: "2026-01-01".into(),
        };

        // integracao_ativa = false
        let resultado = registro.despachar(&srv, false).await.expect("despacho falhou");
        assert!(resultado.is_none());
    }
}
