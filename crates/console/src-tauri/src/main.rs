//! Binário `ciclops-console` — Console Pessoal do Ciclops (design seção 13.2).
//!
//! Esqueleto Tauri v2: conecta ao socket Unix do Núcleo em
//! `$XDG_RUNTIME_DIR/ciclops/core.sock` ao abrir (design seção 8.1) e encerra o
//! processo por completo quando a janela é fechada. Não há bandeja, nem
//! qualquer caminho que mantenha o processo vivo com a janela fechada
//! (Requisito 14.7 — "zero custo com a janela fechada").
//!
//! A ausência de bandeja é explícita no `tauri.conf.json` (`trayIcon: null`) e
//! nenhum `TrayIcon` é criado no código. No fechamento da janela, o evento
//! `WindowEvent::Destroyed` dispara `app.exit(0)`, garantindo a saída do
//! processo mesmo que algum handler de fechamento tente apenas esconder a
//! janela — o que não acontece aqui.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ciclops_ipc_proto::Mensagem;
use tauri::{Manager, RunEvent, WindowEvent};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Conexão NDJSON com o Núcleo, mantida viva enquanto a janela está aberta.
/// O campo não é lido neste esqueleto: sua única função é manter o socket
/// aberto (e derrubá-lo quando o processo sai).
struct ConexaoNucleo {
    _fluxo: Option<UnixStream>,
}

/// Diretório de runtime do XDG. `XDG_RUNTIME_DIR` é a fonte canônica; o
/// fallback cobre sessões em que a variável não foi exportada (o Núcleo usa o
/// mesmo diretório para criar `ciclops/core.sock`). Espelha o `ciclops-quickbar`.
fn diretorio_runtime() -> PathBuf {
    if let Some(diretorio) = std::env::var_os("XDG_RUNTIME_DIR") {
        return PathBuf::from(diretorio);
    }

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(metadados) = std::fs::metadata("/proc/self") {
            return PathBuf::from(format!("/run/user/{}", metadados.uid()));
        }
    }

    PathBuf::from("/tmp")
}

/// Monta o caminho do socket a partir de uma base — separado para ser testável
/// sem mexer em variáveis de ambiente de processos de teste paralelos.
fn caminho_socket_em(base: impl AsRef<Path>) -> PathBuf {
    base.as_ref().join("ciclops").join("core.sock")
}

/// Caminho do socket Unix do Núcleo (design seção 8.1).
fn caminho_socket() -> PathBuf {
    caminho_socket_em(diretorio_runtime())
}

/// Pedido NDJSON ao Núcleo sobre uma conexão dedicada (design seção 8.1):
/// escreve a mensagem e devolve a primeira linha de resposta no protocolo do
/// Núcleo. Conexão aberta por chamada — o `ConexaoNucleo` do app é um cliente
/// residente, não o canal de pedidos.
async fn roundtrip(mensagem: &Mensagem) -> Result<Mensagem, String> {
    let stream = std::os::unix::net::UnixStream::connect(caminho_socket())
        .map_err(|erro| format!("não foi possível conectar ao socket do Núcleo: {erro}"))?;
    let stream = tokio::net::UnixStream::from_std(stream).map_err(|erro| erro.to_string())?;
    let (leitura, mut escrita) = stream.into_split();

    let mut linha = serde_json::to_string(mensagem)
        .map_err(|erro| erro.to_string())?
        .into_bytes();
    linha.push(b'\n');
    tokio::time::timeout(Duration::from_secs(5), escrita.write_all(&linha))
        .await
        .map_err(|_| "tempo esgotado ao enviar pedido ao Núcleo".to_string())?
        .map_err(|erro| erro.to_string())?;

    let mut leitor = BufReader::new(leitura);
    let mut resposta = String::new();
    tokio::time::timeout(Duration::from_secs(5), leitor.read_line(&mut resposta))
        .await
        .map_err(|_| "tempo esgotado ao aguardar resposta do Núcleo".to_string())?
        .map_err(|erro| erro.to_string())?;
    if resposta.is_empty() {
        return Err("o Núcleo fechou a conexão sem responder".to_string());
    }
    serde_json::from_str(&resposta).map_err(|erro| format!("resposta inválida do Núcleo: {erro}"))
}

/// Comando — tela de Permissões: devolve, por Integração/Coletor habilitada,
/// as permissões declaradas no Núcleo — a lista vem de `Coletor::permissoes()`
/// no Núcleo, não de tabela no Console (Requisito 13.1).
#[tauri::command]
async fn listar_permissoes() -> Result<Mensagem, String> {
    roundtrip(&Mensagem::ListarPermissoes { id: String::new() }).await
}

/// Comando — tela de Permissões: desabilita um tipo de verificação inteiro —
/// afeta a próxima despacho, sem reinício do Núcleo (Requisito 13.2).
#[tauri::command]
async fn desabilitar_integracao(tipo_verificacao: String) -> Result<Mensagem, String> {
    roundtrip(&Mensagem::DesabilitarIntegracao {
        id: String::new(),
        tipo_verificacao,
    })
    .await
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            // Conecta ao abrir, antes de qualquer interação (design seção 8.1).
            let conexao = match UnixStream::connect(caminho_socket()) {
                Ok(fluxo) => {
                    eprintln!("ciclops-console: conectado ao socket do Núcleo");
                    Some(fluxo)
                }
                Err(erro) => {
                    eprintln!(
                        "ciclops-console: não foi possível conectar ao socket do Núcleo: {erro}"
                    );
                    None
                }
            };
            app.manage(ConexaoNucleo { _fluxo: conexao });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            listar_permissoes,
            desabilitar_integracao
        ])
        .build(tauri::generate_context!())
        .expect("erro ao construir o ciclops-console")
        // O Tauri já encerra o processo quando a última janela fecha; o handler
        // explícito torna o Requisito 14.7 garantido por construção: fechar a
        // janela ⇒ saída imediata do processo, sem bandeja nem qualquer estado
        // residente em segundo plano. Não há `prevent_exit`/`prevent_close`.
        .run(|app_handle, evento| {
            if let RunEvent::WindowEvent {
                event: WindowEvent::Destroyed,
                ..
            } = evento
            {
                app_handle.exit(0);
            }
        });
}

#[cfg(test)]
mod testes {
    use super::*;

    const CONFIG: &str = include_str!("../tauri.conf.json");
    const FRONTEND: &str = include_str!("../../dist/index.html");

    #[test]
    fn caminho_do_socket_usa_xdg_runtime_dir() {
        assert_eq!(
            caminho_socket_em("/run/user/1000"),
            PathBuf::from("/run/user/1000/ciclops/core.sock")
        );
    }

    #[test]
    fn configuracao_desabilita_bandeja_explicitamente() {
        let config: serde_json::Value = serde_json::from_str(CONFIG).expect("config inválida");
        let app = &config["app"];

        // `trayIcon: null` é a forma explícita da configuração v2 declarar que
        // não há bandeja; nenhum comportamento de "minimizar para a bandeja".
        assert!(app.get("trayIcon").is_some(), "trayIcon deve estar explícito");
        assert!(app["trayIcon"].is_null(), "trayIcon deve ser null");
        assert_eq!(app["windows"].as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn frontend_minimo_esta_embutido() {
        assert!(FRONTEND.contains("Ciclops — Console Pessoal"));
    }
}
