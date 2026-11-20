//! Testes de integração do canal único de coletas e da tarefa de vida longa do Motor_Eventos
//! (design seção 5.1, tarefas 3.1 e 3.2). Nenhum produtor toca `AlertasAbertos`, SQLite ou
//! efeitos: todos apenas enviam `ResultadoColeta` ao canal, e o consumidor serializa o
//! processamento. A reconstrução de `EstadoServicos` é exercitada com SQLite semeado por teste.

// Este alvo de teste usa apenas `inserir_servico_teste` do módulo de apoio.
#[allow(dead_code)]
mod apoio;

use apoio::servicos_teste::inserir_servico_teste;
use ciclops_core::eventos::motor::{MotorEventos, ProcessadorResultado};
use ciclops_core::modelo::{
    AlvoColeta, ErroColeta, EstadoColetado, ResultadoColeta, UltimoResultadoConhecido,
};
use ciclops_core::persistencia::abrir_conexao_memoria;
use rusqlite::Connection;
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

/// Semeadura direta do Registro_Eventos para simular o estado deixado por uma execução anterior
/// do Núcleo. A tarefa 3.4 é que passará a gravar eventos a partir do próprio Motor_Eventos.
fn inserir_evento_teste(conn: &Connection, servico_id: i64, tipo_evento: &str, ocorrido_em: &str) {
    conn.execute(
        "INSERT INTO eventos (servico_id, tipo_evento, severidade, dados_brutos_json, ocorrido_em)
         VALUES (?1, ?2, 'Relevante', '{}', ?3)",
        rusqlite::params![servico_id, tipo_evento, ocorrido_em],
    )
    .expect("falha ao semear evento no SQLite de teste");
}

/// Processador de teste que devolve o próprio `ResultadoColeta` para inspeção pelo teste.
struct ProcessadorRepassador {
    resultados: mpsc::UnboundedSender<ResultadoColeta>,
}

impl ProcessadorResultado for ProcessadorRepassador {
    fn processar(&mut self, resultado: ResultadoColeta) {
        self.resultados
            .send(resultado)
            .expect("canal de resultados fechado antes do fim do teste");
    }
}

/// Espelha a tabela de `classificar` da design seção 5.1 até a tarefa 3.3 extrair a função pura
/// de produção. Aqui o que se testa é a reconstrução: o estado devolvido por ela é justamente o
/// que faz a regra produzir `'recuperacao_servico'` em vez de `None`.
fn classificar_segundo_design(
    resultado: &Result<EstadoColetado, ErroColeta>,
    anterior: &UltimoResultadoConhecido,
) -> Option<&'static str> {
    use UltimoResultadoConhecido::*;

    match (resultado, anterior) {
        (Err(_), _) => Some("falha_coleta"),
        (Ok(EstadoColetado::ComProblema { .. } | EstadoColetado::Indisponivel { .. }), _) => {
            Some("queda_servico")
        }
        (Ok(EstadoColetado::Operacional { .. }), UltimaFalhaColeta) => Some("recuperacao_coleta"),
        (
            Ok(EstadoColetado::Operacional { .. }),
            UltimoSucesso(EstadoColetado::ComProblema { .. } | EstadoColetado::Indisponivel { .. }),
        ) => Some("recuperacao_servico"),
        (Ok(EstadoColetado::Operacional { .. }), _) => None,
    }
}

/// Caso de borda da seção 14: o serviço se recuperou enquanto o Núcleo estava fora do ar. Sem a
/// reconstrução, o primeiro sucesso casaria com `SemDados` e `classificar` devolveria `None` —
/// nenhum Evento de recuperação, Alerta preso com `resolvido_em IS NULL` (Req 2.2/2.3).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reconstrucao_estado_servicos_detecta_recuperacao_apos_restart() {
    const SERVICO_ID: i64 = 77;

    let conn = abrir_conexao_memoria().expect("abrir SQLite em memória para o Motor_Eventos");
    inserir_servico_teste(
        &conn,
        SERVICO_ID,
        "nginx",
        "processo",
        &AlvoColeta::Processo {
            nome_ou_pid: "nginx".into(),
        },
        60,
        10,
        None,
        true,
    );
    // Uma recuperação antiga não pode ganhar da queda mais recente: a reconstrução deve olhar
    // o último evento por `ocorrido_em DESC`, apoiada por `idx_eventos_servico_recente`.
    inserir_evento_teste(
        &conn,
        SERVICO_ID,
        "recuperacao_servico",
        "2026-01-01T00:00:00Z",
    );
    inserir_evento_teste(&conn, SERVICO_ID, "queda_servico", "2026-01-02T00:00:00Z");

    // "Restart": novo Motor_Eventos, sem nenhum estado em memória prévio.
    let (resultados_tx, mut resultados_rx) = mpsc::unbounded_channel::<ResultadoColeta>();
    let mut motor = MotorEventos::com_processador(
        conn,
        Box::new(ProcessadorRepassador {
            resultados: resultados_tx,
        }),
    );

    // Retrato do estado reconstruído antes do primeiro resultado: nas tarefas seguintes o motor
    // atualizará o mapa depois de classificar, e é este estado anterior que importa aqui.
    let estado_reconstruido = motor.estado_servicos().clone();
    assert_eq!(
        estado_reconstruido.get(&SERVICO_ID),
        Some(&UltimoResultadoConhecido::UltimoSucesso(
            EstadoColetado::ComProblema {
                motivo: "reconstruído na inicialização".to_string(),
            }
        )),
        "a reconstrução deve registrar a queda como última coleta conhecida do serviço"
    );

    // Primeiro ResultadoColeta de sucesso recebido depois do restart.
    let (remetente, receptor) = mpsc::channel::<ResultadoColeta>(4);
    remetente
        .send(ResultadoColeta {
            servico_id: SERVICO_ID,
            tipo_verificacao: "processo",
            resultado: Ok(EstadoColetado::Operacional { detalhe: None }),
            coletado_em: Instant::now(),
        })
        .await
        .expect("produtor não conseguiu enviar ao canal único");
    drop(remetente);
    motor.executar(receptor).await;

    let resultado = resultados_rx
        .recv()
        .await
        .expect("o Motor_Eventos não entregou o primeiro ResultadoColeta pós-restart");
    assert_eq!(resultado.servico_id, SERVICO_ID);

    let sem_dados = UltimoResultadoConhecido::SemDados;
    assert_eq!(
        classificar_segundo_design(
            &resultado.resultado,
            estado_reconstruido.get(&SERVICO_ID).unwrap_or(&sem_dados)
        ),
        Some("recuperacao_servico"),
        "o sucesso após a queda reconstruída deve classificar como recuperação, nunca None"
    );
    assert_eq!(
        classificar_segundo_design(&resultado.resultado, &sem_dados),
        None,
        "sem a reconstrução o mesmo sucesso seria descartado como sem transição"
    );
}

/// Tradução completa da tabela do design seção 5.1 e omissão de serviços sem Evento algum.
#[test]
fn reconstrucao_estado_servicos_traduz_ultimo_tipo_evento() {
    use UltimoResultadoConhecido as U;

    let conn = abrir_conexao_memoria().expect("abrir SQLite em memória");
    let casos: [(i64, &str, U); 4] = [
        (1, "falha_coleta", U::UltimaFalhaColeta),
        (
            2,
            "recuperacao_coleta",
            U::UltimoSucesso(EstadoColetado::Operacional { detalhe: None }),
        ),
        (
            3,
            "recuperacao_servico",
            U::UltimoSucesso(EstadoColetado::Operacional { detalhe: None }),
        ),
        (
            4,
            "queda_servico",
            U::UltimoSucesso(EstadoColetado::ComProblema {
                motivo: "reconstruído na inicialização".to_string(),
            }),
        ),
    ];

    for (id, tipo_evento, _) in &casos {
        inserir_servico_teste(
            &conn,
            *id,
            &format!("servico-{id}"),
            "processo",
            &AlvoColeta::Processo {
                nome_ou_pid: "nginx".into(),
            },
            60,
            10,
            None,
            true,
        );
        inserir_evento_teste(&conn, *id, "queda_servico", "2025-01-01T00:00:00Z");
        inserir_evento_teste(&conn, *id, tipo_evento, "2026-01-01T00:00:00Z");
    }
    // Serviço cadastrado sem nenhum Evento: entrada ausente (SemDados por omissão).
    inserir_servico_teste(
        &conn,
        5,
        "servico-sem-evento",
        "processo",
        &AlvoColeta::Processo {
            nome_ou_pid: "nginx".into(),
        },
        60,
        10,
        None,
        true,
    );

    // A consulta de reconstrução precisa ser sustentada pelo índice criado na tarefa 1.5.
    let plano: Vec<String> = conn
        .prepare(
            "EXPLAIN QUERY PLAN SELECT tipo_evento FROM eventos
             WHERE servico_id = ?1 ORDER BY ocorrido_em DESC LIMIT 1",
        )
        .expect("preparar EXPLAIN QUERY PLAN")
        .query_map([1_i64], |linha| linha.get(3))
        .expect("executar EXPLAIN QUERY PLAN")
        .map(|linha| linha.expect("ler linha do plano"))
        .collect();
    assert!(
        plano
            .iter()
            .any(|linha| linha.contains("idx_eventos_servico_recente")),
        "a reconstrução deve apoiar-se em idx_eventos_servico_recente, não em varredura: {plano:?}"
    );

    let motor = MotorEventos::new(conn);
    let estado = motor.estado_servicos();
    for (id, _, esperado) in &casos {
        assert_eq!(
            estado.get(id),
            Some(esperado),
            "serviço {id}: tradução incorreta do último tipo_evento"
        );
    }
    assert!(
        !estado.contains_key(&5),
        "serviço sem Evento deve ficar ausente do mapa (SemDados por omissão)"
    );
}
