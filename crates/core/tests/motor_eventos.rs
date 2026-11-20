//! Testes de integração do canal único de coletas e da tarefa de vida longa do Motor_Eventos
//! (design seção 5.1, tarefas 3.1, 3.2 e 3.5). Nenhum produtor toca `AlertasAbertos`, SQLite ou
//! efeitos: todos apenas enviam `ResultadoColeta` ao canal, e o consumidor serializa o
//! processamento. As reconstruções de `EstadoServicos` e `AlertasAbertos` são exercitadas com
//! SQLite semeado por teste.

// Este alvo de teste usa apenas `inserir_servico_teste` do módulo de apoio.
#[allow(dead_code)]
mod apoio;

use apoio::servicos_teste::inserir_servico_teste;
use chrono::{Duration as ChronoDuration, Utc};
use ciclops_core::eventos::classificacao::classificar;
use ciclops_core::eventos::motor::{MotorEventos, ProcessadorResultado};
use ciclops_core::modelo::{
    AlvoColeta, ErroColeta, EstadoColetado, ResultadoColeta, UltimoResultadoConhecido,
};
use ciclops_core::persistencia::{abrir_conexao_memoria, obter_migracoes};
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
        classificar(
            &resultado.resultado,
            estado_reconstruido.get(&SERVICO_ID).unwrap_or(&sem_dados)
        ),
        Some("recuperacao_servico"),
        "o sucesso após a queda reconstruída deve classificar como recuperação, nunca None"
    );
    assert_eq!(
        classificar(&resultado.resultado, &sem_dados),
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

/// Banco em memória com cache compartilhado: o Motor_Eventos toma posse de uma conexão e o teste
/// mantém outra para semear e inspecionar `alertas` (mesmo padrão do teste de persistência).
fn abrir_banco_compartilhado(nome: &str) -> (Connection, Connection) {
    let uri = format!("file:ciclops_task35_{nome}?mode=memory&cache=shared");
    let mut conn_teste = Connection::open(&uri).expect("abrir conexão de teste");
    conn_teste
        .execute_batch("PRAGMA foreign_keys = ON;")
        .expect("ativar chaves estrangeiras");
    obter_migracoes()
        .to_latest(&mut conn_teste)
        .expect("aplicar migrações");

    let conn_motor = Connection::open(&uri).expect("abrir conexão do Motor_Eventos");
    conn_motor
        .execute_batch("PRAGMA foreign_keys = ON;")
        .expect("ativar chaves estrangeiras no motor");
    (conn_teste, conn_motor)
}

/// Semeadura direta de um episódio deixado por uma execução anterior do Núcleo.
/// `deslocamento_janela_s` controla se `fim_janela_debounce` está no futuro ou no passado;
/// `resolvido_em = None` para um episódio ainda aberto.
fn semear_alerta(
    conn: &Connection,
    servico_id: i64,
    tipo_evento: &str,
    contagem: i64,
    manifestado: bool,
    deslocamento_janela_s: i64,
    resolvido_em: Option<&str>,
) -> i64 {
    let aberto_em = Utc::now() - ChronoDuration::seconds(30);
    let fim_janela = Utc::now() + ChronoDuration::seconds(deslocamento_janela_s);
    conn.execute(
        "INSERT INTO eventos
            (servico_id, coletor_tipo, tipo_evento, severidade, dados_brutos_json, ocorrido_em, gerou_alerta)
         VALUES (?1, 'processo', ?2, 'Relevante', '{}', ?3, 1)",
        rusqlite::params![servico_id, tipo_evento, aberto_em.to_rfc3339()],
    )
    .expect("semear Evento origem do Alerta");
    let evento_id = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO alertas
            (evento_origem_id, servico_id, tipo_evento, contagem, manifestado, aberto_em,
             fim_janela_debounce, resolvido_em)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![
            evento_id,
            servico_id,
            tipo_evento,
            contagem,
            if manifestado { 1 } else { 0 },
            aberto_em.to_rfc3339(),
            fim_janela.to_rfc3339(),
            resolvido_em,
        ],
    )
    .expect("semear Alerta no SQLite de teste");
    conn.last_insert_rowid()
}

/// A reconstrução do bootstrap lê `SELECT * FROM alertas WHERE resolvido_em IS NULL` **sem**
/// filtrar por janela expirada (design seção 5.1/25): um episódio cuja contagem já fechou continua
/// no mapa, e um episódio resolvido não volta. `contagem`, `manifestado` e os limites da janela
/// são restaurados das colunas da linha.
#[test]
fn reconstrucao_alertas_abertos_restaura_episodios_nao_resolvidos() {
    const SERVICO_ABERTO: i64 = 81;
    const SERVICO_EXPIRADO: i64 = 82;

    let (conn, conn_motor) = abrir_banco_compartilhado("reconstrucao");
    for id in [SERVICO_ABERTO, SERVICO_EXPIRADO] {
        inserir_servico_teste(
            &conn,
            id,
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
    }

    let id_aberto = semear_alerta(&conn, SERVICO_ABERTO, "queda_servico", 4, true, 120, None);
    let id_expirado = semear_alerta(
        &conn,
        SERVICO_EXPIRADO,
        "falha_coleta",
        2,
        false,
        -120,
        None,
    );
    // Mesmo par do primeiro, mas resolvido: não pode reaparecer no mapa.
    semear_alerta(
        &conn,
        SERVICO_ABERTO,
        "queda_servico",
        9,
        true,
        120,
        Some("2026-01-01T00:00:00Z"),
    );

    let motor = MotorEventos::new(conn_motor);
    let mapa = motor.alertas_abertos();
    assert_eq!(
        mapa.len(),
        2,
        "apenas os dois episódios não resolvidos devem ser reconstruídos"
    );

    let alerta = mapa
        .get(&(SERVICO_ABERTO, "queda_servico".to_string()))
        .expect("episódio aberto ausente do mapa");
    assert_eq!(alerta.alerta_id, id_aberto);
    assert_eq!(alerta.contagem, 4);
    assert!(alerta.manifestado);
    assert!(
        alerta.fim_contagem > alerta.inicio_contagem,
        "fim da janela deve ser restaurado depois do início"
    );
    assert!(
        alerta.fim_contagem > Instant::now(),
        "janela ainda vigente deve continuar no futuro"
    );

    let expirado = mapa
        .get(&(SERVICO_EXPIRADO, "falha_coleta".to_string()))
        .expect("episódio com janela expirada NÃO deve ser descartado pela reconstrução");
    assert_eq!(expirado.alerta_id, id_expirado);
    assert_eq!(expirado.contagem, 2);
    assert!(!expirado.manifestado);
    assert!(
        expirado.fim_contagem < Instant::now(),
        "janela expirada deve permanecer no passado, sem reabrir o episódio"
    );
}

/// Envia um `ResultadoColeta` pelo canal real e deixa o Motor_Eventos drená-lo até o fim.
/// Devolve o motor para que o teste também inspecione o mapa em memória após o processamento.
async fn processar_resultado(conn: Connection, resultado: ResultadoColeta) -> MotorEventos {
    let (remetente, receptor) = mpsc::channel::<ResultadoColeta>(4);
    remetente
        .send(resultado)
        .await
        .expect("produtor não conseguiu enviar ao canal único");
    drop(remetente);

    let mut motor = MotorEventos::new(conn);
    motor.executar(receptor).await;
    motor
}

fn queda_servico(servico_id: i64) -> ResultadoColeta {
    ResultadoColeta {
        servico_id,
        tipo_verificacao: "processo",
        resultado: Ok(EstadoColetado::ComProblema {
            motivo: "nginx fora".to_string(),
        }),
        coletado_em: Instant::now(),
    }
}

/// Um Evento repetido chegando logo após reiniciar o Núcleo é agrupado no episódio reconstruído:
/// a contagem sobe, mas nenhum Alerta novo é criado (design seção 5.2, Opção B).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn evento_repetido_pos_restart_agrupa_em_alerta_existente() {
    const SERVICO_ID: i64 = 83;

    let (conn, conn_motor) = abrir_banco_compartilhado("agrupa");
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
    let id_aberto = semear_alerta(&conn, SERVICO_ID, "queda_servico", 2, true, 300, None);

    let motor = processar_resultado(conn_motor, queda_servico(SERVICO_ID)).await;

    let (total, contagem): (i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), MAX(contagem) FROM alertas WHERE resolvido_em IS NULL",
            [],
            |linha| Ok((linha.get(0)?, linha.get(1)?)),
        )
        .expect("consultar alertas abertos");
    assert_eq!(total, 1, "o restart não pode duplicar o Alerta aberto");
    assert_eq!(
        contagem, 3,
        "a ocorrência repetida deve incrementar a contagem"
    );

    let mapa = motor.alertas_abertos();
    assert_eq!(mapa.len(), 1);
    let alerta = mapa
        .get(&(SERVICO_ID, "queda_servico".to_string()))
        .expect("episódio reconstruído desapareceu do mapa");
    assert_eq!(
        alerta.alerta_id, id_aberto,
        "o Alerta original deve ser reaproveitado"
    );
    assert_eq!(
        alerta.contagem, 3,
        "mapa em memória e SQLite não podem divergir"
    );
    assert!(alerta.manifestado);
}

/// Mesmo cenário, mas com `fim_janela_debounce` já expirado: a contagem congela e, ainda assim,
/// nenhum Alerta novo é criado — o episódio aberto é a unidade de supressão (design seção 25).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn evento_repetido_apos_fim_da_janela_nao_cria_alerta_novo() {
    const SERVICO_ID: i64 = 84;

    let (conn, conn_motor) = abrir_banco_compartilhado("expirado");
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
    let id_aberto = semear_alerta(&conn, SERVICO_ID, "queda_servico", 2, true, -60, None);

    let motor = processar_resultado(conn_motor, queda_servico(SERVICO_ID)).await;

    let (total, contagem): (i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), MAX(contagem) FROM alertas WHERE resolvido_em IS NULL",
            [],
            |linha| Ok((linha.get(0)?, linha.get(1)?)),
        )
        .expect("consultar alertas abertos");
    assert_eq!(total, 1, "janela expirada não abre outro Alerta");
    assert_eq!(contagem, 2, "contagem congelada ao fim da janela");

    let mapa = motor.alertas_abertos();
    assert_eq!(mapa.len(), 1);
    let alerta = mapa
        .get(&(SERVICO_ID, "queda_servico".to_string()))
        .expect("episódio com janela expirada desapareceu do mapa");
    assert_eq!(alerta.alerta_id, id_aberto);
    assert_eq!(
        alerta.contagem, 2,
        "a contagem em memória também deve ficar congelada"
    );
}
