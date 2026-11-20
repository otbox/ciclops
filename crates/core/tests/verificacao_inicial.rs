mod apoio;

use apoio::servicos_teste::{carregar_servicos_ativos, inserir_servico_teste};
use async_trait::async_trait;
use ciclops_core::coletores::registro::RegistroColetores;
use ciclops_core::coletores::Coletor;
use ciclops_core::eventos::{EstadoAmbiente, VerificadorInicial};
use ciclops_core::modelo::{AlvoColeta, ErroColeta, EstadoColetado, EstadoServicoTexto, Permissao};
use ciclops_core::persistencia::abrir_conexao_memoria;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct FakeHangColetor;

#[async_trait]
impl Coletor for FakeHangColetor {
    fn tipo(&self) -> &'static str {
        "fake_hang"
    }

    async fn verificar(&self, _alvo: &AlvoColeta) -> Result<EstadoColetado, ErroColeta> {
        // Dorme por tempo maior que o timeout de 1s
        tokio::time::sleep(Duration::from_secs(5)).await;
        Ok(EstadoColetado::Operacional { detalhe: None })
    }

    fn permissoes(&self) -> &[Permissao] {
        &[]
    }
}

#[tokio::test]
async fn test_capacidade1_verificacao_honesta_inicial() {
    let conn = abrir_conexao_memoria().expect("abrir sqlite em memória");
    let conn_arc = Arc::new(Mutex::new(conn));

    // 1. Cadastra serviço real (próprio PID) que deve virar 'operacional' (Caso a)
    let pid_atual = std::process::id();
    {
        let c = conn_arc.lock().unwrap();
        c.execute("INSERT INTO integracoes_habilitadas (tipo_verificacao, habilitado) VALUES ('fake_hang', 1)", []).unwrap();
        inserir_servico_teste(
            &c,
            1,
            "processo_atual",
            "processo",
            &AlvoColeta::Processo {
                nome_ou_pid: pid_atual.to_string(),
            },
            10,
            2,
            None,
            true,
        );

        // Cadastra serviço que dá timeout -> deve virar 'falha_verificar' (Caso b)
        inserir_servico_teste(
            &c,
            2,
            "servico_timeout",
            "fake_hang",
            &AlvoColeta::Processo {
                nome_ou_pid: "1".into(),
            },
            10,
            1, // timeout de 1 segundo
            None,
            true,
        );
    }

    let mut registro = RegistroColetores::new();
    registro.registrar(Arc::new(FakeHangColetor));
    let estado_ambiente = EstadoAmbiente::new();
    let verificador = VerificadorInicial::new(registro, estado_ambiente.clone());

    let servicos = {
        let c = conn_arc.lock().unwrap();
        carregar_servicos_ativos(&c)
    };
    assert_eq!(servicos.len(), 2);

    // Antes de executar ou logo no agendamento:
    // Caso (c): Verifica que durante 'verificando' o resumo NUNCA é "tudo operacional"
    {
        let c = conn_arc.lock().unwrap();
        estado_ambiente.definir_verificando(1, &c).unwrap();
        estado_ambiente.definir_verificando(2, &c).unwrap();
    }
    let resumo_durante = estado_ambiente.obter_resumo();
    assert!(!resumo_durante.tudo_operacional, "Resumo não pode ser 'tudo operacional' enquanto em verificação");
    assert_eq!(resumo_durante.verificando, 2);

    // Executa a verificação completa
    let resumo_final = verificador.executar(&servicos, conn_arc.clone()).await;

    // Caso (a): Serviço 1 deve estar 'operacional'
    let est1 = estado_ambiente.obter(1).expect("servico 1 presente");
    assert_eq!(est1.estado, EstadoServicoTexto::Operacional);

    // Caso (b): Serviço 2 com timeout deve virar 'falha_verificar'
    let est2 = estado_ambiente.obter(2).expect("servico 2 presente");
    assert_eq!(est2.estado, EstadoServicoTexto::FalhaVerificar);
    assert!(est2.motivo.unwrap().contains("Tempo esgotado"));

    // Caso (c): Como há 1 serviço com falha_verificar, tudo_operacional DEVE ser falso
    assert!(!resumo_final.tudo_operacional);
    assert_eq!(resumo_final.operacionais, 1);
    assert_eq!(resumo_final.falha_verificar, 1);
    assert_eq!(resumo_final.verificando, 0);
}

#[tokio::test]
async fn test_capacidade1_50_servicos_concorrentes_resumo_em_ate_5s() {
    // Caso (d): 50 Serviços Monitorados sintéticos concluídos e resumo pronto em até 5s (P13, Req 1.4)
    let conn = abrir_conexao_memoria().expect("abrir sqlite em memória");
    let conn_arc = Arc::new(Mutex::new(conn));

    let pid_atual = std::process::id();
    {
        let c = conn_arc.lock().unwrap();
        for id in 1..=50 {
            inserir_servico_teste(
                &c,
                id,
                &format!("servico_{}", id),
                "processo",
                &AlvoColeta::Processo {
                    nome_ou_pid: pid_atual.to_string(),
                },
                10,
                5,
                None,
                true,
            );
        }
    }

    let registro = RegistroColetores::new();
    let estado_ambiente = EstadoAmbiente::new();
    let verificador = VerificadorInicial::new(registro, estado_ambiente.clone());

    let servicos = {
        let c = conn_arc.lock().unwrap();
        carregar_servicos_ativos(&c)
    };
    assert_eq!(servicos.len(), 50);

    let inicio = Instant::now();
    let resumo = verificador.executar(&servicos, conn_arc.clone()).await;
    let duracao = inicio.elapsed();

    assert!(
        duracao <= Duration::from_secs(5),
        "50 verificações devem concluir em até 5s, demorou {:?}",
        duracao
    );
    assert_eq!(resumo.total_servicos, 50);
    assert_eq!(resumo.operacionais, 50);
    assert_eq!(resumo.verificando, 0);
    assert_eq!(resumo.falha_verificar, 0);
    assert!(resumo.tudo_operacional, "Todos os 50 processos são o atual, logo todos devem ser operacionais");
}
