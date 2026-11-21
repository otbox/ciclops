//! Binário `ciclops-quickbar` — a barra de comando rápida do Modo_Bordo.
//!
//! Nasce via `spawn` do Núcleo (atalho de teclado ou detecção da Palavra_Chave),
//! conecta ao socket Unix do Núcleo em `$XDG_RUNTIME_DIR/ciclops/core.sock` já no
//! `main` — antes de abrir a janela — e desenha o campo de texto com
//! `egui`/`eframe` (design seções 8.2, 9.1, 9.4 e 13.1).
//!
//! O caminho do socket **não** é calculado aqui: vem de `ciclops_ipc_proto::caminho_socket`,
//! a regra canônica compartilhada com o Núcleo e o Console (design seção 8.1, Task 4.13),
//! para que os três procurem o socket no mesmo lugar.
//!
//! Ao confirmar uma pergunta, a janela executa o fluxo completo da seção 8.4
//! (`fluxo_consulta`: fallback por regex primeiro, `nlu-client` só se não casar,
//! `consultar_estado_estrutural` ao Núcleo e formulação da resposta) e **exibe o
//! texto resultante nela mesma**, em vez de fechar (Requisitos 5.4/9.3 — Task
//! 4.11). O texto exibido é exatamente o que seria falado; a entrega falada
//! (`falar_resposta`) pertence à Task 6.15 e não acontece aqui.
//!
//! A janela continua fechando ao cancelar (Esc) ou ao perder o foco, sem
//! processo residente após o uso (`run_and_return = false`, seção 13.1). O
//! fluxo roda em thread de fundo para não bloquear a UI durante a espera do IPC
//! (limite de 5 s) ou do provedor de LLM; o resultado volta por um canal e é
//! aplicado ao estado da janela no próximo frame.
//!
//! Este módulo **não** contém caminho de chamada a LLM: a interpretação e a
//! formulação da resposta vivem em `decisao.rs`/`fluxo_consulta.rs`. A janela
//! apenas entrega o texto digitado ao fluxo e mostra o que ele devolve.

use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

use ciclops_ipc_proto::caminho_socket;
use ciclops_quickbar::configuracao::provedor_nlu_do_ambiente;
use ciclops_quickbar::fluxo_consulta::{
    responder_pergunta, ConexaoNucleo, ErroFluxo, RespostaFluxo,
};
use ciclops_quickbar::janela::{deve_fechar_por_foco, EstadoJanela, Fase};
use eframe::egui;

/// Título da janela e do aplicativo nativo.
const TITULO: &str = "Ciclops — comando rápido";
/// Dimensões da janela: campo de entrada, status e área da resposta.
const LARGURA: f32 = 520.0;
const ALTURA: f32 = 208.0;

/// Resultado do fluxo enviado pela thread de fundo.
type ResultadoFluxo = Result<RespostaFluxo, ErroFluxo>;

/// Estado da janela. A conexão é opcional: se o socket ainda não existir (o
/// Núcleo pode estar iniciando), a janela abre assim mesmo e a consulta cai no
/// caminho de erro exibido na própria janela — o ciclo de vida da janela não
/// depende do IPC.
struct BarraRapida {
    /// Conexão NDJSON com o Núcleo, compartilhada com a thread do fluxo.
    conexao: Arc<Mutex<Option<ConexaoNucleo>>>,
    /// Conteúdo e fase da interação (lógica pura, testável).
    estado: EstadoJanela,
    /// Canal de volta da thread que executa o fluxo.
    recebedor: Option<Receiver<ResultadoFluxo>>,
    /// Controle de foco — usado só para decidir o fechamento.
    ja_teve_foco: bool,
    campo_focado: bool,
}

impl BarraRapida {
    fn new(conexao: Option<UnixStream>) -> Self {
        let conexao = conexao.and_then(|fluxo| match ConexaoNucleo::de_stream(fluxo) {
            Ok(conexao) => Some(conexao),
            Err(erro) => {
                eprintln!("ciclops-quickbar: falha ao preparar a conexão: {erro}");
                None
            }
        });

        Self {
            conexao: Arc::new(Mutex::new(conexao)),
            estado: EstadoJanela::nova(),
            recebedor: None,
            ja_teve_foco: false,
            campo_focado: false,
        }
    }

    /// Despacha o fluxo da seção 8.4 em segundo plano e guarda o canal de volta.
    /// A janela permanece aberta; o resultado será exibido no próximo frame.
    fn enviar(&mut self, ctx: &egui::Context) {
        let Some(pergunta) = self.estado.iniciar_envio() else {
            return;
        };

        let conexao = Arc::clone(&self.conexao);
        let (remetente, recebedor) = mpsc::channel();
        self.recebedor = Some(recebedor);

        std::thread::spawn(move || {
            let resultado = executar_fluxo(&pergunta, &conexao);
            let _ = remetente.send(resultado);
        });

        ctx.request_repaint();
    }

    /// Coleta o resultado do fluxo, se já chegou, e atualiza a exibição.
    fn coletar_resultado(&mut self, ctx: &egui::Context) {
        let Some(recebedor) = &self.recebedor else {
            return;
        };

        let resultado = match recebedor.try_recv() {
            Ok(resultado) => Some(resultado),
            // Enquanto espera, pede outro frame para voltar a consultar o canal.
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint();
                None
            }
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(ErroFluxo::Protocolo(
                "o fluxo terminou sem devolver uma resposta".to_string(),
            ))),
        };

        if let Some(resultado) = resultado {
            self.recebedor = None;
            match resultado {
                Ok(resposta) => self.estado.exibir(resposta),
                Err(erro) => {
                    eprintln!("ciclops-quickbar: falha no fluxo de consulta: {erro}");
                    self.estado
                        .exibir_erro(format!("não foi possível consultar o Núcleo: {erro}"));
                }
            }
        }
    }
}

/// Executa o fluxo completo na thread de fundo. O runtime local existe só para
/// dirigir as chamadas assíncronas do `nlu-client`; o roteamento IPC usa a
/// conexão já aberta ao nascer (design seção 8.2).
fn executar_fluxo(
    pergunta: &str,
    conexao: &Mutex<Option<ConexaoNucleo>>,
) -> ResultadoFluxo {
    let mut guarda = conexao
        .lock()
        .map_err(|_| ErroFluxo::Protocolo("a conexão com o Núcleo está em uso".to_string()))?;
    let conexao = guarda
        .as_mut()
        .ok_or_else(|| ErroFluxo::Protocolo("sem conexão com o Núcleo".to_string()))?;

    let provedor = provedor_nlu_do_ambiente();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|erro| {
            ErroFluxo::Protocolo(format!("falha ao iniciar o runtime do cliente: {erro}"))
        })?;

    runtime.block_on(responder_pergunta(pergunta, conexao, provedor.as_ref()))
}

impl eframe::App for BarraRapida {
    /// Decisões de entrada, resultado e encerramento ficam em `logic` (eframe
    /// 0.37), que roda antes de `ui` e também quando a janela está oculta.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.coletar_resultado(ctx);

        let enter = ctx.input(|entrada| entrada.key_pressed(egui::Key::Enter));
        let esc = ctx.input(|entrada| entrada.key_pressed(egui::Key::Escape));
        let focado = ctx.input(|entrada| entrada.viewport().focused.unwrap_or(entrada.focused));
        if focado {
            self.ja_teve_foco = true;
        }

        if enter && self.estado.fase == Fase::Entrada {
            self.enviar(ctx);
            return;
        }

        // Enviar NÃO fecha: a resposta aparece na mesma janela. Fecham só o
        // cancelar (Esc) e a perda de foco (design seção 8.2 / Task 4.11).
        if esc || deve_fechar_por_foco(self.ja_teve_foco, focado) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.vertical(|ui| {
                ui.add_space(10.0);

                let campo = ui.add(
                    egui::TextEdit::singleline(&mut self.estado.pergunta)
                        .hint_text("Digite uma pergunta e pressione Enter (Esc para cancelar)")
                        .desired_width(LARGURA - 48.0)
                        .interactive(self.estado.fase == Fase::Entrada),
                );
                if !self.campo_focado && self.estado.fase == Fase::Entrada {
                    campo.request_focus();
                    self.campo_focado = true;
                }

                match self.estado.fase {
                    Fase::Aguardando => {
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new("consultando o Núcleo…").weak());
                    }
                    Fase::Resposta => {
                        ui.add_space(8.0);
                        let resposta = self.estado.resposta.clone();
                        egui::ScrollArea::vertical()
                            .max_height(84.0)
                            .show(ui, |ui| {
                                ui.label(&resposta);
                            });
                        if ui.button("Nova pergunta").clicked() {
                            self.estado.nova_pergunta();
                            self.campo_focado = false;
                        }
                    }
                    Fase::Entrada => {}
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

    /// O quickbar procura o socket exatamente onde o Núcleo o cria: a regra de
    /// caminho é a canônica de `ciclops-ipc-proto`, usada pelo Núcleo, pelo
    /// quickbar e pelo Console (design seção 8.1, Task 4.13).
    #[test]
    fn o_quickbar_procura_o_socket_no_mesmo_lugar_do_nucleo() {
        assert_eq!(caminho_socket(), ciclops_ipc_proto::caminho_socket());
        assert_eq!(caminho_socket(), ciclops_core::ipc::servidor::caminho_socket());
    }

    /// Caminho canônico e fallback (sem `XDG_RUNTIME_DIR`) da regra compartilhada:
    /// o quickbar herda os dois da mesma função do Núcleo.
    #[test]
    fn a_regra_de_caminho_do_quickbar_e_a_do_ipc_proto() {
        assert_eq!(
            ciclops_ipc_proto::caminho_socket_em(
                ciclops_ipc_proto::diretorio_runtime_de(Some(std::ffi::OsStr::new(
                    "/run/user/1000"
                )))
            ),
            std::path::PathBuf::from("/run/user/1000/ciclops/core.sock")
        );
        assert_eq!(
            ciclops_ipc_proto::caminho_socket_em(ciclops_ipc_proto::diretorio_runtime_de(None)),
            std::env::temp_dir().join("ciclops").join("core.sock")
        );
    }

    #[test]
    fn sem_conexao_a_janela_abre_em_entrada() {
        let janela = BarraRapida::new(None);
        assert_eq!(janela.estado.fase, Fase::Entrada);
        assert_eq!(janela.estado.texto_exibido(), "");
        assert!(janela.recebedor.is_none());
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
