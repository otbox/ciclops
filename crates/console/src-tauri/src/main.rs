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

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ciclops_ipc_proto::Mensagem;
use tauri::{Manager, RunEvent, WindowEvent};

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

/// Envia as amostras Base64 (PCM16 16 kHz mono, 3–5 gravações) ao Núcleo pelo
/// socket NDJSON e espera a confirmação `palavra_chave_treinada` (tarefa 6.3).
/// Qualquer `erro` do Núcleo é devolvido ao frontend com o motivo recebido.
#[tauri::command]
fn treinar_palavra_chave(amostras: Vec<String>) -> Result<(), String> {
    let id = format!(
        "treino-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default()
    );
    let pedido = Mensagem::TreinarPalavraChave { id: id.clone(), amostras };
    let linha = serde_json::to_string(&pedido).map_err(|e| e.to_string())?;

    let mut fluxo = UnixStream::connect(caminho_socket())
        .map_err(|erro| format!("não foi possível conectar ao Núcleo: {erro}"))?;
    fluxo
        .write_all(format!("{linha}\n").as_bytes())
        .map_err(|erro| format!("falha ao enviar o pedido: {erro}"))?;
    fluxo.flush().ok();

    let mut resposta = String::new();
    BufReader::new(fluxo)
        .read_line(&mut resposta)
        .map_err(|erro| format!("falha ao ler a resposta: {erro}"))?;
    let mensagem: Mensagem = serde_json::from_str(resposta.trim())
        .map_err(|erro| format!("resposta inválida do Núcleo: {erro}"))?;

    match mensagem {
        Mensagem::PalavraChaveTreinada { .. } => Ok(()),
        Mensagem::Erro { mensagem, .. } => Err(mensagem),
        outra => Err(format!("resposta inesperada do Núcleo: {outra:?}")),
    }
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![treinar_palavra_chave])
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

    #[test]
    fn frontend_oferece_tela_de_treino_da_palavra_chave() {
        assert!(FRONTEND.contains("Treino da Palavra_Chave"));
        assert!(FRONTEND.contains("treinar_palavra_chave"));
    }
}
