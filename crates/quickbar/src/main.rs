//! Binário `ciclops-quickbar` — a barra de comando rápida do Modo_Bordo.
//!
//! Nasce via `spawn` do Núcleo (atalho de teclado ou detecção da Palavra_Chave),
//! conecta ao socket Unix do Núcleo em `$XDG_RUNTIME_DIR/ciclops/core.sock` já no
//! `main` — antes de abrir a janela — e desenha um único campo de texto com
//! `egui`/`eframe` (design seções 8.2, 9.1, 9.4 e 13.1). Fecha o processo por
//! completo ao enviar o comando, cancelar (Esc) ou perder o foco: não fica
//! nenhum processo residente após o uso.
//!
//! Este módulo **não** contém caminho de chamada a LLM: a interpretação e a
//! formulação da resposta vivem em `decisao.rs`/`fluxo_consulta.rs` (design
//! seção 8.4). A janela apenas entrega o texto digitado ao Núcleo como uma
//! mensagem NDJSON `comando_texto` pela conexão aberta ao nascer.

use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ciclops_ipc_proto::Mensagem;
use eframe::egui;

/// Título da janela e do aplicativo nativo.
const TITULO: &str = "Ciclops — comando rápido";
/// Dimensões fixas da janela: uma linha de entrada, nada mais.
const LARGURA: f32 = 520.0;
const ALTURA: f32 = 96.0;

/// Diretório de runtime do XDG. `XDG_RUNTIME_DIR` é a fonte canônica; o
/// fallback cobre sessões em que a variável não foi exportada (o Núcleo usa o
/// mesmo diretório para criar `ciclops/core.sock`).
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

/// Identificador único para correlacionar pedido e resposta no NDJSON.
/// Combina PID, nanossegundos desde a época e um contador — sem crate extra.
fn novo_id() -> String {
    static SEQUENCIA: AtomicU64 = AtomicU64::new(0);

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duracao| duracao.as_nanos())
        .unwrap_or(0);
    let sequencia = SEQUENCIA.fetch_add(1, Ordering::Relaxed);

    format!("quickbar-{}-{nanos}-{sequencia}", std::process::id())
}

/// Monta a mensagem `comando_texto` do catálogo (design seção 8.1).
fn mensagem_comando(texto: &str, id: &str) -> Mensagem {
    Mensagem::ComandoTexto {
        id: id.to_string(),
        texto: texto.to_string(),
    }
}

/// Escreve uma mensagem NDJSON no socket: um objeto JSON por linha, terminado
/// por `\n` (design seção 8.1).
fn enviar_mensagem(conexao: &mut UnixStream, mensagem: &Mensagem) -> io::Result<()> {
    let mut linha = serde_json::to_vec(mensagem)
        .map_err(|erro| io::Error::new(io::ErrorKind::InvalidData, erro))?;
    linha.push(b'\n');
    conexao.write_all(&linha)?;
    conexao.flush()
}

/// A janela já teve o foco e agora o perdeu: é o sinal para encerrar.
fn deve_fechar_por_foco(ja_teve_foco: bool, focado: bool) -> bool {
    ja_teve_foco && !focado
}

/// Estado da janela. A conexão é opcional: se o socket ainda não existir (o
/// Núcleo pode estar iniciando), a janela abre assim mesmo e apenas registra a
/// falha no stderr — o ciclo de vida da janela não depende do IPC.
struct BarraRapida {
    conexao: Option<UnixStream>,
    texto: String,
    campo_focado: bool,
    ja_teve_foco: bool,
}

impl BarraRapida {
    fn new(conexao: Option<UnixStream>) -> Self {
        Self {
            conexao,
            texto: String::new(),
            campo_focado: false,
            ja_teve_foco: false,
        }
    }

    /// Entrega o texto ao Núcleo e descarta a conexão ao sair.
    fn enviar(&mut self) {
        let texto = self.texto.trim();
        if texto.is_empty() {
            return;
        }

        match self.conexao.as_mut() {
            Some(conexao) => {
                let mensagem = mensagem_comando(texto, &novo_id());
                if let Err(erro) = enviar_mensagem(conexao, &mensagem) {
                    eprintln!("ciclops-quickbar: falha ao enviar comando: {erro}");
                }
            }
            None => eprintln!("ciclops-quickbar: sem conexão com o Núcleo; comando descartado"),
        }
    }
}

impl eframe::App for BarraRapida {
    /// Decisões de entrada e encerramento ficam em `logic` (eframe 0.37), que
    /// roda antes de `ui` e também quando a janela está oculta.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let enter = ctx.input(|entrada| entrada.key_pressed(egui::Key::Enter));
        let esc = ctx.input(|entrada| entrada.key_pressed(egui::Key::Escape));
        let focado = ctx.input(|entrada| entrada.viewport().focused.unwrap_or(entrada.focused));
        if focado {
            self.ja_teve_foco = true;
        }

        if enter || esc || deve_fechar_por_foco(self.ja_teve_foco, focado) {
            if enter {
                self.enviar();
            }
            // Fecha a janela; `run_and_return = false` garante que o processo
            // termina junto, sem ficar residente (design seção 13.1).
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(12.0);
                let campo = ui.add(
                    egui::TextEdit::singleline(&mut self.texto)
                        .hint_text("Digite um comando e pressione Enter (Esc para cancelar)")
                        .desired_width(LARGURA - 48.0),
                );
                if !self.campo_focado {
                    campo.request_focus();
                    self.campo_focado = true;
                }
            });
        });
    }
}

fn main() -> eframe::Result<()> {
    // Conecta ao nascer, antes de qualquer janela (design seção 8.2).
    let conexao = match UnixStream::connect(caminho_socket()) {
        Ok(fluxo) => Some(fluxo),
        Err(erro) => {
            eprintln!("ciclops-quickbar: não foi possível conectar ao socket do Núcleo: {erro}");
            None
        }
    };

    let opcoes = eframe::NativeOptions {
        run_and_return: false,
        viewport: egui::ViewportBuilder::default()
            .with_title(TITULO)
            .with_inner_size([LARGURA, ALTURA])
            .with_resizable(false)
            .with_always_on_top(),
        ..Default::default()
    };

    eframe::run_native(
        TITULO,
        opcoes,
        Box::new(move |_contexto| Ok(Box::new(BarraRapida::new(conexao)))),
    )
}

#[cfg(test)]
mod testes {
    use super::*;
    use std::io::Read;
    use std::os::unix::net::UnixListener;

    #[test]
    fn caminho_do_socket_usa_xdg_runtime_dir() {
        assert_eq!(
            caminho_socket_em("/run/user/1000"),
            PathBuf::from("/run/user/1000/ciclops/core.sock")
        );
    }

    #[test]
    fn mensagem_comando_tem_tipo_e_id() {
        let mensagem = mensagem_comando("qual é o estado do nginx?", "req-1");
        let json = serde_json::to_string(&mensagem).expect("serializa a mensagem");
        let valor: serde_json::Value = serde_json::from_str(&json).expect("JSON válido");
        assert_eq!(valor["tipo"].as_str(), Some("comando_texto"));
        assert_eq!(valor["id"].as_str(), Some("req-1"));
        assert_eq!(
            valor["texto"].as_str(),
            Some("qual é o estado do nginx?")
        );
        assert_eq!(mensagem, Mensagem::ComandoTexto {
            id: "req-1".to_string(),
            texto: "qual é o estado do nginx?".to_string(),
        });
    }

    #[test]
    fn envia_uma_linha_ndjson_pelo_socket() {
        let diretorio = std::env::temp_dir().join(format!(
            "ciclops-quickbar-teste-{}-{}",
            std::process::id(),
            novo_id()
        ));
        let caminho = caminho_socket_em(&diretorio);
        std::fs::create_dir_all(caminho.parent().expect("o caminho tem pai"))
            .expect("cria diretório temporário");
        let _ = std::fs::remove_file(&caminho);

        let listener = UnixListener::bind(&caminho).expect("bind no socket de teste");
        let mut cliente = UnixStream::connect(&caminho).expect("conecta ao socket de teste");
        let (mut servidor, _) = listener.accept().expect("aceita a conexão");

        enviar_comando_no(&mut cliente, "estado do nginx").expect("envia o comando");

        let mut buffer = [0_u8; 2048];
        let lidos = servidor.read(&mut buffer).expect("lê o comando");
        let recebido = std::str::from_utf8(&buffer[..lidos]).expect("UTF-8");
        assert!(recebido.ends_with('\n'), "mensagem não é NDJSON: {recebido}");

        let mensagem: Mensagem =
            serde_json::from_str(recebido.trim()).expect("desserializa a mensagem");
        match mensagem {
            Mensagem::ComandoTexto { id, texto } => {
                assert_eq!(texto, "estado do nginx");
                assert!(id.starts_with("quickbar-"), "id inesperado: {id}");
            }
            outra => panic!("mensagem inesperada: {outra:?}"),
        }

        drop(listener);
        std::fs::remove_file(&caminho).ok();
        std::fs::remove_dir(&diretorio).ok();
    }

    /// Caminho de envio usado pelo teste (evita depender de `self.conexao`).
    fn enviar_comando_no(conexao: &mut UnixStream, texto: &str) -> io::Result<()> {
        enviar_mensagem(conexao, &mensagem_comando(texto, &novo_id()))
    }

    #[test]
    fn fecha_por_perda_de_foco_so_depois_de_ter_foco() {
        assert!(!deve_fechar_por_foco(false, false));
        assert!(!deve_fechar_por_foco(false, true));
        assert!(!deve_fechar_por_foco(true, true));
        assert!(deve_fechar_por_foco(true, false));
    }

    #[test]
    fn escape_e_enter_sao_detectados_pelo_contexto() {
        for tecla in [egui::Key::Escape, egui::Key::Enter] {
            let contexto = egui::Context::default();
            let mut entrada = egui::RawInput::default();
            entrada.events.push(egui::Event::Key {
                key: tecla,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });

            let mut detectado = false;
            let saida = contexto.run_pass(entrada, |contexto| {
                detectado = contexto.input(|estado| estado.key_pressed(tecla));
            });
            saida.drop_without_applying_deltas();
            assert!(detectado, "tecla {tecla:?} não detectada");
        }
    }
}
