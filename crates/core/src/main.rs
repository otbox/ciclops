use ciclops_core::atencao::VozHabilitadaMemoria;
use ciclops_core::coletores::registro::RegistroColetores;
use ciclops_core::dbus::notificacoes::NotificacaoZbus;
use ciclops_core::eventos::motor::{EfeitosMotor, FilaFalaSumidouro};
use ciclops_core::eventos::{EstadoAmbiente, MotorEventos, VerificadorInicial, CAPACIDADE_CANAL};
use ciclops_core::ipc::consultas::Consultas;
use ciclops_core::ipc::servidor::{
    caminho_socket_padrao, ProcessadorDominio, ProcessadorMensagens, ServidorIpc,
};
use ciclops_core::modelo::{AlvoColeta, ResultadoColeta};
use ciclops_core::persistencia;
use chrono::Utc;
use rusqlite::Connection;
use std::error::Error;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use tracing::{error, info};

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    // 1. Inicializa persistência SQLite e migrações
    let caminho_banco = persistencia::caminho_padrao_banco()?;
    let conn = persistencia::abrir_conexao(Some(&caminho_banco))?;
    // O Motor_Eventos tem sua própria conexão: ele é o único escritor de eventos/alertas,
    // sem partilhar lock com as tarefas de Coletor (design seção 5.1).
    let conn_motor = persistencia::abrir_conexao(Some(&caminho_banco))?;
    // Conexão dedicada do Modo_Bordo: só leitura, usada para recalcular a variante do
    // ícone (design seção 8.3).
    let conn_bandeja = persistencia::abrir_conexao(Some(&caminho_banco))?;
    // Conexão dedicada do Modo_Operação (Task 3.22): a troca feita pelo menu da bandeja
    // grava `configuracoes.modo_operacao` aqui, sem partilhar o lock das consultas de
    // Estado_Ambiente nem o do Motor_Eventos. Pequeno timeout para conviver com a escrita
    // concorrente de eventos em WAL; falha eventual é apenas logada por `definir`.
    let conn_modo = persistencia::abrir_conexao(Some(&caminho_banco))?;
    conn_modo.busy_timeout(std::time::Duration::from_millis(500))?;
    // Instância única do Modo_Operação do Kernel: lida do SQLite no bootstrap e
    // partilhada (por clones) com todos os consumidores — o Modo_Bordo abaixo e,
    // Instância única do Modo_Operação do Kernel: lida do SQLite no bootstrap e
    // partilhada (por clones) com todos os consumidores — o Modo_Borda abaixo e,
    // no futuro, a política de manifestação da Task 3.6. O clone da bandeja também
    // partilha a conexão de persistência, então trocar o modo pelo menu sobrevive ao
    // reinício (Task 3.22).
    let modo_memoria = ciclops_core::atencao::ModoOperacaoMemoria::bootstrap(&conn)
        .com_persistencia(Arc::new(Mutex::new(conn_modo)));
    // Gate global de voz (Req 13.4): lido de `configuracoes` no bootstrap e partilhado com o
    // Motor_Eventos (antes de entregar a fala) e com o handler `falar_resposta`.
    let voz_habilitada = VozHabilitadaMemoria::bootstrap(&conn);
    let conn_arc = Arc::new(Mutex::new(conn));

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;

    runtime.block_on(async {
        info!("ciclops-core bootstrap iniciado (runtime: 2 worker threads)");

        // 1.1 Modo_Bordo: registra o ícone no org.kde.StatusNotifierWatcher (ksni) já no
        // início do Núcleo; a variante é recalcada localmente enquanto o Núcleo vive
        // (design seção 8.3).
        let bandeja = ciclops_core::dbus::tray::iniciar(conn_bandeja, modo_memoria.clone()).await;
        if bandeja.is_none() {
            info!("Modo_Bordo indisponível nesta sessão (sem org.kde.StatusNotifierWatcher)");
        }

        // 1.2 Wake word (design seção 4): o motor vive no Núcleo e carrega o blob
        // `~/.local/share/ciclops/wakeword.model` automaticamente no bootstrap,
        // quando o Usuário já treinou a Palavra_Chave. Sem processo extra, sem FFI.
        let _motor_wakeword = ciclops_core::voz::wakeword::MotorWakeWord::novo()?;
        info!(
            modelo_carregado = _motor_wakeword.modelo_carregado(),
            caminho = %_motor_wakeword.caminho_modelo().display(),
            "Motor de wake word inicializado (modelo carregado automaticamente quando presente)"
        );

        // 2. Capacidade 1: Verificação honesta do ambiente ao iniciar (Requisito 1)
        let servicos = {
            let conn_guard = conn_arc.lock().unwrap();
            carregar_servicos_ativos(&conn_guard)
        };

        let registro = RegistroColetores::new();
        let estado_ambiente = EstadoAmbiente::new();
        let verificador = VerificadorInicial::new(registro, estado_ambiente);

        let resumo = verificador.executar(&servicos, conn_arc.clone()).await;
        info!(
            total = resumo.total_servicos,
            operacionais = resumo.operacionais,
            com_problema = resumo.com_problema,
            indisponiveis = resumo.indisponiveis,
            falha_verificar = resumo.falha_verificar,
            tudo_operacional = resumo.tudo_operacional,
            "Resumo inicial do Estado_Ambiente pronto"
        );

        // 3. Fila de Resposta_Falada (design seção 6.5): uma única tarefa de vida longa consome
        // o canal e serializa as falas via espeak-ng. Criada ANTES do motor para que a mesma alça
        // seja entregue ao Motor_Eventos e ao handler `falar_resposta` — uma fila só, nunca duas.
        // Nenhum produtor faz `spawn` diretamente (Requisito 6.3, Achado 7 do design).
        let (fila_fala, tarefa_fala) = ciclops_core::voz::iniciar_fala();
        info!("Fila de Resposta_Falada iniciada (consumidor único, espeak-ng -v pt-br --stdin)");

        // 3.1 Canal único de coletas e tarefa de vida longa do Motor_Eventos (design seção 5.1)
        // Todas as tarefas de Coletor (até 50) apenas clonarão `remetente_raiz` e enviarão
        // `ResultadoColeta`; nenhuma delas escreve em AlertasAbertos/eventos/alertas.
        let (remetente_raiz, receptor) = mpsc::channel::<ResultadoColeta>(CAPACIDADE_CANAL);
        // Efeitos da Política_Atenção (Task 3.19): notificação D-Bus com fallback ao portal XDG,
        // o mesmo Modo_Operação da bandeja, a fila real de TTS (Task 3.21) e o gate global de voz.
        let efeitos = EfeitosMotor {
            notificacao: Arc::new(NotificacaoZbus::new()),
            modo: modo_memoria.clone(),
            fala: Arc::new(FilaFalaSumidouro::novo(fila_fala.clone())),
            voz_habilitada: voz_habilitada.clone(),
        };
        let mut motor = MotorEventos::com_efeitos(conn_motor, efeitos);
        let tarefa_motor = tokio::spawn(async move {
            motor.executar(receptor).await;
        });
        info!(
            capacidade = CAPACIDADE_CANAL,
            "Canal único de ResultadoColeta criado; Motor_Eventos consumindo"
        );

        // 4. Serviço D-Bus próprio org.ciclops.Core (design seção 8.3, Requisito 9.1/9.4)
        // Expõe AbrirEntradaComando(), que faz spawn do ciclops-quickbar.
        let _conexao_dbus = zbus::connection::Builder::session()            .map_err(|e| format!("falha ao criar builder da conexão D-Bus de sessão: {e}"))?
            .name("org.ciclops.Core")
            .map_err(|e| format!("falha ao requisitar nome D-Bus org.ciclops.Core: {e}"))?
            .serve_at(
                "/org/ciclops/Core",
                ciclops_core::dbus::servico_core::ServicoCore,
            )
            .map_err(|e| format!("falha ao servir objeto /org/ciclops/Core: {e}"))?
            .build()
            .await
            .map_err(|e| format!("falha ao conectar ao barramento de sessão D-Bus: {e}"))?;
        info!("Serviço D-Bus org.ciclops.Core registrado em /org/ciclops/Core");

        // 5. Socket Unix do IPC (design seção 8.1): uma tarefa aceita conexões de
        // quickbar/console e cada mensagem NDJSON é processada na tarefa da conexão.
        // O ProcessadorDominio encaminha `consultar_estado_estrutural` ao handler da
        // tarefa 4.3, usando a conexão partilhada. Esse handler apenas lê
        // `servicos_monitorados`/`estado_servico`: o único escritor de
        // `eventos`/`alertas` continua sendo o Motor_Eventos (design seção 5.1).
        let caminho_socket = caminho_socket_padrao();
        let servidor_ipc = ServidorIpc::bind(&caminho_socket)?;
        let processador: Arc<dyn ProcessadorMensagens> = Arc::new(ProcessadorDominio::com_fala(
            Consultas::new(conn_arc.clone()),
            fila_fala.clone(),
            modo_memoria.clone(),
            voz_habilitada.clone(),
        ));
        let tarefa_ipc = tokio::spawn(servidor_ipc.aceitar_conexoes(processador));
        info!(
            caminho = %caminho_socket.display(),
            "Servidor do socket Unix do IPC iniciado"
        );

        // 6. Job diário de compactação do Registro_Eventos (design seção 26.2,
        // Requisito 18). Conexão própria: a tarefa só escreve em `eventos`/`alertas`
        // via SQLite, nunca chama `processar_evento` nem altera Política_Atenção,
        // EstadoServicos ou AlertasAbertos (Requisito 16). A chave de retenção é
        // relida a cada disparo, então mudá-la não exige reinício.
        let conn_retencao = persistencia::abrir_conexao(Some(&caminho_banco))?;
        let tarefa_retencao = tokio::spawn(async move {
            let mut intervalo =
                tokio::time::interval(std::time::Duration::from_secs(24 * 60 * 60));
            intervalo.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                intervalo.tick().await;
                let dias = persistencia::retencao::carregar_retencao_dias(&conn_retencao);
                match persistencia::retencao::compactar(&conn_retencao, Utc::now(), dias) {
                    Ok(contagem) => info!(
                        eventos_removidos = contagem.eventos_removidos,
                        alertas_removidos = contagem.alertas_removidos,
                        dias,
                        "Compactação diária do Registro_Eventos executada"
                    ),
                    Err(erro) => error!(erro = ?erro, "Falha na compactação do Registro_Eventos"),
                }
            }
        });
        info!("Job diário de compactação do Registro_Eventos iniciado");

        // Aguarda sinal de encerramento (Ctrl+C ou SIGTERM)
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                info!("Sinal de interrupção (Ctrl+C) recebido");
            }
            _ = aguardar_sigterm() => {
                info!("Sinal SIGTERM recebido");
            }
        }

        // Descarta o remetente raiz e deixa o motor drenar o que restou no canal.
        drop(remetente_raiz);
        drop(_conexao_dbus);
        tarefa_ipc.abort();
        // Espera a tarefa abortada soltar o `ProcessadorDominio` (e com ele o clone da fila).
        let _ = tarefa_ipc.await;
        tarefa_retencao.abort();
        let _ = std::fs::remove_file(&caminho_socket);
        if let Err(erro) = tarefa_motor.await {
            error!(erro = ?erro, "tarefa do Motor_Eventos terminou com erro");
        }
        // Com o motor e o IPC encerrados, este é o último clone da alça: fecha o canal de fala
        // para que a tarefa única drene o que restou e termine sozinha (design seção 6.5).
        drop(fila_fala);
        if let Err(erro) = tarefa_fala.await {
            error!(erro = ?erro, "tarefa da fila de Resposta_Falada terminou com erro");
        }

        // Encerra o ícone do Modo_Bordo antes de sair.
        if let Some(bandeja) = &bandeja {
            bandeja.shutdown().await;
        }

        info!("ciclops-core encerrando de forma limpa");
        Ok::<(), Box<dyn Error>>(())
    })?;

    Ok(())
}

fn carregar_servicos_ativos(conn: &Connection) -> Vec<ciclops_core::coletores::registro::ServicoMonitorado> {
    let mut stmt = match conn.prepare(
        "SELECT id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, debounce_segundos, ativo, criado_em
         FROM servicos_monitorados WHERE ativo = 1 ORDER BY id ASC",
    ) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };

    let servicos_iter = stmt.query_map([], |row| {
        let alvo_json: String = row.get(3)?;
        let alvo: AlvoColeta = serde_json::from_str(&alvo_json)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;

        let deb: Option<u32> = row.get(6)?;
        let ativo_num: i64 = row.get(7)?;

        Ok(ciclops_core::coletores::registro::ServicoMonitorado {
            id: row.get(0)?,
            nome: row.get(1)?,
            tipo_verificacao: row.get(2)?,
            alvo,
            intervalo_segundos: row.get(4)?,
            timeout_segundos: row.get(5)?,
            debounce_segundos: deb,
            ativo: ativo_num == 1,
            criado_em: row.get(8)?,
        })
    });

    match servicos_iter {
        Ok(iter) => iter.filter_map(|r| r.ok()).collect(),
        Err(_) => Vec::new(),
    }
}

#[cfg(unix)]
async fn aguardar_sigterm() {
    use tokio::signal::unix::{signal, SignalKind};
    if let Ok(mut sig) = signal(SignalKind::terminate()) {
        sig.recv().await;
    } else {
        std::future::pending::<()>().await;
    }
}

#[cfg(not(unix))]
async fn aguardar_sigterm() {
    std::future::pending::<()>().await;
}
