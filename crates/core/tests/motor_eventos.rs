//! Teste de integração do canal único de coletas e da tarefa de vida longa do Motor_Eventos
//! (design seção 5.1, tarefa 3.1). Nenhum produtor toca `AlertasAbertos`, SQLite ou efeitos:
//! todos apenas enviam `ResultadoColeta` ao canal, e o consumidor serializa o processamento.

use ciclops_core::eventos::motor::{MotorEventos, ProcessadorResultado};
use ciclops_core::modelo::{ErroColeta, EstadoColetado, ResultadoColeta};
use ciclops_core::persistencia::abrir_conexao_memoria;
use std::collections::{HashMap, HashSet};
use std::time::Instant;
use tokio::sync::mpsc;

#[derive(Debug, PartialEq, Eq)]
struct Observacao {
    servico_id: i64,
    tipo_verificacao: &'static str,
    id_tarefa: String,
    operacional: bool,
}

/// Processador de teste: grava o que o Motor_Eventos entregou, sem tocar em nada além do canal
/// de observações. `ocupado` detecta reentrância (dois itens "em processamento" ao mesmo tempo).
struct ProcessadorObservador {
    observacoes: mpsc::UnboundedSender<Observacao>,
    ocupado: bool,
}

impl ProcessadorResultado for ProcessadorObservador {
    fn processar(&mut self, resultado: ResultadoColeta) {
        assert!(
            !self.ocupado,
            "o Motor_Eventos processou dois ResultadoColeta ao mesmo tempo"
        );
        self.ocupado = true;

        let operacional = matches!(resultado.resultado, Ok(EstadoColetado::Operacional { .. }));
        self.observacoes
            .send(Observacao {
                servico_id: resultado.servico_id,
                tipo_verificacao: resultado.tipo_verificacao,
                id_tarefa: tokio::task::id().to_string(),
                operacional,
            })
            .expect("canal de observações fechado antes do fim do teste");

        std::thread::yield_now();
        self.ocupado = false;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn canal_unico_50_produtores_processa_um_por_vez_em_ordem_de_chegada() {
    const N_PRODUTORES: i64 = 50;
    const N_ITENS_POR_PRODUTOR: i64 = 20;
    const CAPACIDADE: usize = 64; // menor que a carga total: exercita backpressure

    let (remetente, receptor) = mpsc::channel::<ResultadoColeta>(CAPACIDADE);
    let (observacoes_tx, mut observacoes_rx) = mpsc::unbounded_channel::<Observacao>();

    let conn = abrir_conexao_memoria().expect("abrir SQLite em memória para o Motor_Eventos");
    let mut motor = MotorEventos::com_processador(
        conn,
        Box::new(ProcessadorObservador {
            observacoes: observacoes_tx,
            ocupado: false,
        }),
    );

    // Uma única tarefa de vida longa consome o canal até todos os remetentes serem descartados.
    let tarefa_motor = tokio::spawn(async move {
        motor.executar(receptor).await;
    });

    let mut produtores = Vec::new();
    for produtor in 0..N_PRODUTORES {
        let tx = remetente.clone();
        produtores.push(tokio::spawn(async move {
            for sequencia in 0..N_ITENS_POR_PRODUTOR {
                let servico_id = produtor * N_ITENS_POR_PRODUTOR + sequencia;
                let resultado = if sequencia % 5 == 0 {
                    Err(ErroColeta::TempoEsgotado)
                } else {
                    Ok(EstadoColetado::Operacional { detalhe: None })
                };

                tx.send(ResultadoColeta {
                    servico_id,
                    tipo_verificacao: "processo",
                    resultado,
                    coletado_em: Instant::now(),
                })
                .await
                .expect("produtor não conseguiu enviar ao canal único");
            }
        }));
    }

    drop(remetente); // encerra o canal quando o último clone (dos produtores) for descartado

    for produtor in produtores {
        produtor.await.expect("tarefa produtora panicked");
    }
    tarefa_motor
        .await
        .expect("tarefa do Motor_Eventos panicked");

    let mut observacoes = Vec::new();
    while let Some(obs) = observacoes_rx.recv().await {
        observacoes.push(obs);
    }

    assert_eq!(
        observacoes.len() as i64,
        N_PRODUTORES * N_ITENS_POR_PRODUTOR,
        "nenhum ResultadoColeta pode ser perdido pelo consumidor"
    );

    let ids_tarefa: HashSet<&str> = observacoes.iter().map(|o| o.id_tarefa.as_str()).collect();
    assert_eq!(
        ids_tarefa.len(),
        1,
        "todos os itens devem ser processados pela mesma tarefa de vida longa"
    );

    let mut por_produtor: HashMap<i64, Vec<i64>> = HashMap::new();
    for obs in &observacoes {
        assert_eq!(
            obs.tipo_verificacao, "processo",
            "payload trocado entre itens"
        );

        let produtor = obs.servico_id / N_ITENS_POR_PRODUTOR;
        let sequencia = obs.servico_id % N_ITENS_POR_PRODUTOR;
        assert_eq!(
            obs.operacional,
            sequencia % 5 != 0,
            "o resultado enviado não corresponde ao item processado"
        );
        por_produtor.entry(produtor).or_default().push(sequencia);
    }

    assert_eq!(
        por_produtor.len() as i64,
        N_PRODUTORES,
        "todo produtor deve ter enviado ao menos um item"
    );

    let esperado: Vec<i64> = (0..N_ITENS_POR_PRODUTOR).collect();
    for (produtor, sequencias) in por_produtor {
        assert_eq!(
            sequencias, esperado,
            "produtor {produtor}: itens processados fora da ordem de envio"
        );
    }
}
