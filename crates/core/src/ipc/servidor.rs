//! Servidor do socket Unix do Núcleo (design seção 8.1 — "Transporte e protocolo").
//!
//! O socket fica em `$XDG_RUNTIME_DIR/ciclops/core.sock` e usa NDJSON: cada linha é um
//! objeto JSON com o discriminador `tipo` (catálogo em `ciclops_ipc_proto::Mensagem`).
//! `serde_json` escapa qualquer `\n` literal dentro de strings, então uma linha nunca
//! divide um objeto.
//!
//! A **regra de caminho** do socket não vive aqui: `caminho_socket_em` e
//! `caminho_socket` são reexportados de `ciclops-ipc-proto`, a casa canônica
//! compartilhada com o quickbar e o Console — assim o Núcleo e as superfícies
//! procuram o socket exatamente no mesmo lugar (design seção 8.1, Task 4.13).
//!
//! Cada conexão é atendida por uma tarefa independente. Uma mensagem malformada (ou com
//! `tipo` desconhecido) recebe uma resposta `{"tipo":"erro", ...}` com o `id` da mensagem,
//! sem derrubar a conexão, o laço de `accept` ou o processo (design seção 12, tabela
//! "Mensagens IPC recebidas pelo Núcleo").

use crate::atencao::ModoOperacaoMemoria;
use crate::coletores::registro::RegistroColetores;
use crate::ipc::config_voz::ConfigVoz;
use crate::ipc::consultas::Consultas;
use crate::ipc::falar_resposta::{tratar_falar_resposta, ColetorEfeitosFalso};
use crate::ipc::historico::listar_historico;
use crate::ipc::permissoes::{desabilitar_integracao, listar_permissoes};
use async_trait::async_trait;
use ciclops_ipc_proto::Mensagem;
use serde_json::Value;
use std::fs;
use std::io;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream as UnixStreamSincrono;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::OwnedWriteHalf;
use tokio::net::{UnixListener, UnixStream};
use tracing::{debug, error, info};

/// Regra de caminho do socket (design seção 8.1) — implementação única, em
/// `ciclops-ipc-proto`: o quickbar e o Console usam as mesmas funções, então os
/// três resolvem o mesmo caminho para o mesmo ambiente (Task 4.13).
pub use ciclops_ipc_proto::{caminho_socket, caminho_socket_em};

/// Ponto de extensão para os handlers de domínio (tarefas 4.3 em diante).
///
/// A chamada acontece na tarefa da conexão, dentro do runtime tokio, sem bloquear o laço
/// que aceita novas conexões. As mensagens devolvidas são escritas ao cliente na mesma
/// conexão, na ordem em que foram produzidas.
#[async_trait]
pub trait ProcessadorMensagens: Send + Sync {
    /// Processa uma mensagem válida e devolve as respostas a enviar ao cliente.
    async fn processar(&self, mensagem: Mensagem) -> Vec<Mensagem>;
}

/// Processador de domínio usado no bootstrap do Núcleo.
///
/// Encaminha `consultar_estado_estrutural` ao handler da tarefa 4.3, que **apenas lê**
/// `servicos_monitorados`/`estado_servico` (nunca toca em `eventos`/`alertas`, cujo
/// único escritor é o `Motor_Eventos`). Também encaminha `falar_resposta` ao handler
/// da tarefa 4.10: o Núcleo consulta o `Modo_Operação` vigente e, se a voz estiver
/// habilitada e o modo não suprimir, registra o efeito de fala no coletor. O cliente
/// nunca decide o modo, e nenhum `Evento`, `Alerta` ou notificação visual é criado.
/// Também encaminha as mensagens de preferência de voz (5.13) ao handler `config_voz`,
/// que persiste a escolha no mesmo banco das consultas. Os pedidos de Permissões
/// (`listar_permissoes`, `desabilitar_integracao` — tarefa 5.11) são encaminhados ao
/// handler em `ipc::permissoes`: a lista reflete `integracoes_habilitadas` (leitura)
/// e a desabilitação escreve `habilitado = 0` nela, com efeito na próxima despacho
/// (gate em `RegistroColetores::despachar`). O pedido de histórico
/// (`listar_historico` — tarefa 5.2) é encaminhado ao handler em `ipc::historico`,
/// que **apenas lê** `eventos`/`alertas` e devolve a contagem atual do Alerta
/// agrupador. As demais mensagens apenas
/// geram um `debug!` e não produzem resposta.
pub struct ProcessadorDominio {
    consultas: Consultas,
    config_voz: ConfigVoz,
    modo: ModoOperacaoMemoria,
    voz_habilitada: bool,
    falas: ColetorEfeitosFalso,
    permissoes: RegistroColetores,
}

impl ProcessadorDominio {
    /// Cria o processador com o handler de consultas já configurado com a conexão
    /// SQLite compartilhada (a mesma injetada no resto do Núcleo). O modo começa em
    /// `Normal` e a voz habilitada; o efeito de fala é registrado num coletor falso
    /// até a fila real de `espeak-ng` existir (tarefas 6.12/6.15).
    pub fn new(consultas: Consultas) -> Self {
        Self::com_configuracao(
            consultas,
            ModoOperacaoMemoria::new(),
            true,
            ColetorEfeitosFalso::new(),
        )
    }

    /// Variante que injeta o `Modo_Operação` compartilhado com o resto do Núcleo, o
    /// estado da voz e o coletor de efeitos de fala. Útil no bootstrap real e nos
    /// testes de integração que inspecionam os efeitos produzidos pelo socket.
    pub fn com_configuracao(
        consultas: Consultas,
        modo: ModoOperacaoMemoria,
        voz_habilitada: bool,
        falas: ColetorEfeitosFalso,
    ) -> Self {
        // A preferência de voz (5.13) é persistida no mesmo banco usado pelas consultas.
        let config_voz = ConfigVoz::new(consultas.conexao());
        Self {
            consultas,
            config_voz,
            modo,
            voz_habilitada,
            falas,
            // A Tela de Permissões (5.11) lê as permissões declaradas pelos Coletores
            // registrados — o mesmo catálogo de tipos que a lista exibe.
            permissoes: RegistroColetores::new(),
        }
    }
}

#[async_trait]
impl ProcessadorMensagens for ProcessadorDominio {
    async fn processar(&self, mensagem: Mensagem) -> Vec<Mensagem> {
        match &mensagem {
            Mensagem::ConsultarEstadoEstrutural { .. } => self.consultas.processar(&mensagem),
            Mensagem::FalarResposta { .. } => {
                // A decisão permanece no Núcleo: o handler lê o modo vigente e a
                // flag de voz. Nenhuma resposta é enviada ao cliente — o efeito de
                // fala é registrado no coletor até a fila real existir.
                if let Some(efeito) =
                    tratar_falar_resposta(&mensagem, &self.modo, self.voz_habilitada)
                {
                    self.falas.registrar(efeito);
                }
                Vec::new()
            }
            // Preferência de voz (5.13): o Núcleo lê/grava a preferência no SQLite.
            Mensagem::ConsultarVoz { .. }
            | Mensagem::ConsultarConfigVoz { .. }
            | Mensagem::ConsultarPreferenciaVoz { .. }
            | Mensagem::ObterVoz { .. }
            | Mensagem::ObterConfigVoz { .. }
            | Mensagem::LerVoz { .. }
            | Mensagem::LerConfigVoz { .. }
            | Mensagem::ConfigurarVoz { .. }
            | Mensagem::ConfigurarConfigVoz { .. }
            | Mensagem::DefinirVoz { .. }
            | Mensagem::DefinirConfigVoz { .. }
            | Mensagem::HabilitarVoz { .. }
            | Mensagem::AlternarVoz { .. }
            | Mensagem::ToggleVoz { .. }
            | Mensagem::ConfigurarVozHabilitada { .. }
            | Mensagem::DefinirVozHabilitada { .. } => self.config_voz.processar(&mensagem),
            // Permissões (5.11): a lista e a desabilitação usam a conexão
            // compartilhada com as consultas — o gate de habilitação fica no SQLite.
            Mensagem::ListarPermissoes { id, .. } => {
                let conn = self.consultas.conexao();
                let conn = conn.lock().unwrap();
                vec![listar_permissoes(&conn, id, &self.permissoes)]
            }
            Mensagem::DesabilitarIntegracao {
                id,
                tipo_verificacao,
            } => {
                let conn = self.consultas.conexao();
                let conn = conn.lock().unwrap();
                vec![desabilitar_integracao(&conn, id, tipo_verificacao)]
            }
            // Histórico (5.2): o Registro_Eventos é lido (nunca escrito) e a
            // contagem do Alerta agrupador sai do próprio banco, no `JOIN` entre
            // `eventos` e `alertas` (design seção 5.2, caminho 2).
            Mensagem::ListarHistorico { id } => {
                let conn = self.consultas.conexao();
                let conn = conn.lock().unwrap();
                vec![listar_historico(&conn, id)]
            }
            _ => {
                debug!(
                    ?mensagem,
                    "Mensagem IPC válida recebida (sem handler de domínio)"
                );
                Vec::new()
            }
        }
    }
}

/// Resultado da interpretação de uma linha NDJSON.
enum Entrada {
    /// Mensagem do catálogo, pronta para o processador.
    Mensagem(Mensagem),
    /// Mensagem rejeitada pelo protocolo; já convertida em resposta de erro.
    Erro(Mensagem),
    /// Linha em branco: não é mensagem e não recebe resposta.
    Vazia,
}

/// Converte uma linha NDJSON numa mensagem do catálogo ou numa resposta de erro.
///
/// O `id` é lido do JSON mesmo quando a mensagem não desserializa, para que o erro
/// correlacione com o pedido. Se não houver um `id` string legível, usa string vazia —
/// nunca inventa um identificador nem encerra a conexão.
fn interpretar_linha(linha: &str) -> Entrada {
    if linha.trim().is_empty() {
        return Entrada::Vazia;
    }

    match serde_json::from_str::<Mensagem>(linha) {
        Ok(mensagem) => Entrada::Mensagem(mensagem),
        Err(erro) => {
            let id = serde_json::from_str::<Value>(linha)
                .ok()
                .and_then(|valor| valor.get("id").and_then(Value::as_str).map(str::to_owned))
                .unwrap_or_default();
            debug!(%erro, id = %id, "Mensagem IPC malformada ou com tipo desconhecido");
            Entrada::Erro(Mensagem::Erro {
                id,
                mensagem: format!("mensagem malformada ou tipo desconhecido: {erro}"),
            })
        }
    }
}

/// Escreve uma mensagem como uma única linha NDJSON.
async fn escrever_mensagem(escrita: &mut OwnedWriteHalf, mensagem: &Mensagem) -> io::Result<()> {
    let json = serde_json::to_string(mensagem)
        .map_err(|erro| io::Error::new(io::ErrorKind::InvalidData, erro))?;
    escrita.write_all(format!("{json}\n").as_bytes()).await?;
    escrita.flush().await
}

/// Atende uma conexão até o cliente desconectar. Qualquer falha de leitura/escrita afeta
/// somente esta conexão.
async fn servir_cliente(stream: UnixStream, processador: Arc<dyn ProcessadorMensagens>) {
    let (leitura, mut escrita) = stream.into_split();
    let mut leitor = BufReader::new(leitura);
    let mut linha = String::new();

    loop {
        linha.clear();
        match leitor.read_line(&mut linha).await {
            Ok(0) => {
                debug!("Cliente IPC desconectou");
                break;
            }
            Ok(_) => {}
            Err(erro) => {
                debug!(%erro, "Falha ao ler linha do cliente IPC");
                break;
            }
        }

        let respostas = match interpretar_linha(&linha) {
            Entrada::Mensagem(mensagem) => processador.processar(mensagem).await,
            Entrada::Erro(erro) => vec![erro],
            Entrada::Vazia => continue,
        };

        for resposta in respostas {
            if let Err(erro) = escrever_mensagem(&mut escrita, &resposta).await {
                debug!(%erro, "Falha ao responder ao cliente IPC; encerrando conexão");
                return;
            }
        }
    }
}

/// Servidor do socket Unix do Núcleo, preso a um único caminho (design seção 8.1).
pub struct ServidorIpc {
    listener: UnixListener,
    caminho: PathBuf,
}

impl ServidorIpc {
    /// Cria o diretório pai, descarta um socket obsoleto de execução anterior e passa a
    /// escutar em `caminho`. Um servidor ativo no mesmo caminho não é substituído.
    pub fn bind(caminho: &Path) -> io::Result<Self> {
        if let Some(pai) = caminho.parent() {
            fs::create_dir_all(pai)?;
        }

        if UnixStreamSincrono::connect(caminho).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                format!("já existe um servidor IPC ativo em {}", caminho.display()),
            ));
        }

        match fs::symlink_metadata(caminho) {
            Ok(metadados) if metadados.file_type().is_socket() => fs::remove_file(caminho)?,
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("o caminho {} não é um socket Unix", caminho.display()),
                ));
            }
            Err(erro) if erro.kind() == io::ErrorKind::NotFound => {}
            Err(erro) => return Err(erro),
        }

        let listener = UnixListener::bind(caminho)?;
        info!(caminho = %caminho.display(), "Socket Unix do IPC criado");
        Ok(Self {
            listener,
            caminho: caminho.to_path_buf(),
        })
    }

    /// Caminho em que o servidor escuta (útil para logging e para clientes de teste).
    pub fn caminho(&self) -> &Path {
        &self.caminho
    }

    /// Aceita conexões indefinidamente; cada cliente ganha uma tarefa própria.
    pub async fn aceitar_conexoes(self, processador: Arc<dyn ProcessadorMensagens>) {
        loop {
            match self.listener.accept().await {
                Ok((stream, _endereco)) => {
                    let processador = processador.clone();
                    tokio::spawn(async move { servir_cliente(stream, processador).await });
                }
                Err(erro) => {
                    error!(%erro, "Falha ao aceitar conexão no socket Unix do IPC");
                    return;
                }
            }
        }
    }
}
