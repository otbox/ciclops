//! Modo_Bordo: ícone do Núcleo registrado em `org.kde.StatusNotifierWatcher` via `ksni`.
//!
//! O ícone vive dentro do próprio processo do Núcleo (não há processo nem IPC próprios,
//! design seção 8.3). A variante reflete a pior Severidade entre **todo** Alerta com
//! `resolvido_em IS NULL`, inclusive os suprimidos pelo Modo_Operação (`manifestado = false`)
//! — um Alerta suprimido ainda é um problema real não resolvido (Requisito 17.2).
//!
//! Os ícones são geométricos (círculo colorido + símbolo branco), nunca avatar/rosto,
//! conforme o Requisito 17.1.

use crate::atencao::modo_operacao::ModoOperacaoMemoria;
use crate::modelo::ModoOperacao;
use ksni::menu::{MenuItem, StandardItem};
use ksni::{Icon, Status, Tray, TrayMethods};
use rusqlite::Connection;
use std::process::Command;
use std::time::Duration;
use tracing::{error, info, warn};

/// Intervalo da verificação local que mantém o ícone sincronizado com o SQLite.
///
/// É uma leitura local (nunca rede/LLM) e barata; o ícone não depende de IPC nem de
/// sondagem de superfícies externas. Cinco segundos mantêm a indicação visual fiel sem
/// qualquer impacto relevante no orçamento de CPU do Requisito 14.4.
const INTERVALO_ATUALIZACAO: Duration = Duration::from_secs(5);

/// Fragmento SQL partilhado que mapeia a Severidade textual para uma ordem numérica.
///
/// Extraído para um único ponto porque o mapeamento não pode divergir entre a consulta
/// da pior gravidade (ícone) e o resumo do DBusMenu: se um mudar e o outro não, o ícone e
/// o menu poderiam discordar. `MAX` sobre texto não ordena por gravidade, por isso a
/// ordem numérica é `Critico (3) > Relevante (2) > Informativo (1)`.
///
/// É um `macro_rules!` (e não uma `const`) porque `concat!` só aceita literais: assim o
/// fragmento é expandido em tempo de compilação dentro das duas consultas, mantendo uma
/// única fonte do mapeamento e nenhum custo de formatação em tempo de execução.
macro_rules! fragmento_gravidade_max {
    () => {
        concat!(
            "MAX(CASE eventos.severidade ",
            "WHEN 'Critico' THEN 3 ",
            "WHEN 'Relevante' THEN 2 ",
            "WHEN 'Informativo' THEN 1 ",
            "ELSE 0 END)"
        )
    };
}

/// Consulta da "pior Severidade ativa" (design seção 8.3).
///
/// O filtro é só `alertas.resolvido_em IS NULL` — `manifestado` **não** participa,
/// conforme a decisão de design (Achado 6 da revisão).
pub const CONSULTA_PIOR_GRAVIDADE: &str = concat!(
    "SELECT ",
    fragmento_gravidade_max!(),
    " FROM alertas ",
    "JOIN eventos ON alertas.evento_origem_id = eventos.id ",
    "WHERE alertas.resolvido_em IS NULL"
);

/// Consulta do resumo do Estado_Ambiente para o primeiro item do DBusMenu (Req 17.3):
/// pior Severidade entre Alertas não resolvidos e contagem de Serviços_Monitorados com problema.
///
/// "Serviços_Monitorados com problema" = quantidade de `servico_id` distintos com ao menos
/// um Alerta não resolvido (`alertas.resolvido_em IS NULL`), independentemente de `manifestado`.
pub const CONSULTA_RESUMO_MENU: &str = concat!(
    "SELECT ",
    fragmento_gravidade_max!(),
    ", COUNT(DISTINCT CASE WHEN alertas.servico_id IS NOT NULL THEN alertas.servico_id END) ",
    "FROM alertas ",
    "JOIN eventos ON alertas.evento_origem_id = eventos.id ",
    "WHERE alertas.resolvido_em IS NULL"
);

/// As 4 variantes de ícone do Modo_Bordo (design seção 8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VarianteIcone {
    /// Nenhum Alerta não resolvido.
    Neutro,
    /// Pior Severidade ativa: Informativo.
    Informativo,
    /// Pior Severidade ativa: Relevante.
    Relevante,
    /// Pior Severidade ativa: Crítico.
    Critico,
}

impl VarianteIcone {
    /// Nome curto da variante, usado em logs.
    pub fn nome(&self) -> &'static str {
        match self {
            Self::Neutro => "neutro",
            Self::Informativo => "informativo",
            Self::Relevante => "relevante",
            Self::Critico => "critico",
        }
    }

    /// Texto legível para o título/tooltip do ícone.
    pub fn resumo(&self) -> &'static str {
        match self {
            Self::Neutro => "Ciclops — nenhum problema ativo",
            Self::Informativo => "Ciclops — eventos informativos ativos",
            Self::Relevante => "Ciclops — problema relevante ativo",
            Self::Critico => "Ciclops — problema crítico ativo",
        }
    }

    /// Decisão pura: mapeia a gravidade numérica vinda da consulta SQL para a variante.
    ///
    /// `None` (nenhum Alerta não resolvido) e valores não previstos caem em `Neutro`.
    /// Esta função é o ponto testável automaticamente: o teste de integração executa
    /// [`CONSULTA_PIOR_GRAVIDADE`] num SQLite real e valida a variante resultante.
    pub fn a_partir_de_gravidade(gravidade: Option<i64>) -> Self {
        match gravidade {
            Some(3) => Self::Critico,
            Some(2) => Self::Relevante,
            Some(1) => Self::Informativo,
            _ => Self::Neutro,
        }
    }

    /// Pixmap ARGB32 do ícone da variante (32×32), gerado localmente.
    ///
    /// Símbolos geométricos (verificação, "i", "!" e "×") sobre um círculo colorido;
    /// deliberadamente sem qualquer avatar, personagem ou rosto (Requisito 17.1).
    pub fn icone(&self) -> Icon {
        let cor = match self {
            Self::Neutro => [0x78, 0x90, 0x9C],
            Self::Informativo => [0x1E, 0x88, 0xE5],
            Self::Relevante => [0xFB, 0x8C, 0x00],
            Self::Critico => [0xE5, 0x39, 0x35],
        };
        let glifo = match self {
            Self::Neutro => Glifo::Verificacao,
            Self::Informativo => Glifo::Info,
            Self::Relevante => Glifo::Exclamacao,
            Self::Critico => Glifo::Cruz,
        };

        let mut data = vec![0u8; TAMANHO_ICONE * TAMANHO_ICONE * 4];
        preencher_circulo(&mut data, 16.0, 16.0, RAIO_ICONE, cor);
        glifo.desenhar(&mut data);

        Icon {
            width: TAMANHO_ICONE as i32,
            height: TAMANHO_ICONE as i32,
            data,
        }
    }
}

/// Rótulo legível da pior Severidade para o resumo do menu (Req 17.3).
pub fn rotulo_pior_severidade(gravidade: Option<i64>) -> &'static str {
    match gravidade {
        Some(3) => "Crítico",
        Some(2) => "Relevante",
        Some(1) => "Informativo",
        _ => "Nenhuma",
    }
}

/// Resumo exibido no primeiro item (não clicável) do DBusMenu do Modo_Bordo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumoMenuBordo {
    pub gravidade: Option<i64>,
    pub servicos_com_problema: i64,
}

impl ResumoMenuBordo {
    pub fn variante(&self) -> VarianteIcone {
        VarianteIcone::a_partir_de_gravidade(self.gravidade)
    }

    /// Texto do item de resumo: pior Severidade e contagem de Serviços_Monitorados com problema.
    pub fn texto(&self) -> String {
        format!(
            "Pior severidade: {} | Serviços com problema: {}",
            rotulo_pior_severidade(self.gravidade),
            self.servicos_com_problema
        )
    }
}

/// Lê a pior gravidade numérica diretamente do SQLite.
pub fn consultar_pior_gravidade(conn: &Connection) -> rusqlite::Result<Option<i64>> {
    conn.query_row(CONSULTA_PIOR_GRAVIDADE, [], |row| row.get(0))
}

/// Composição da consulta com a decisão pura: devolve a variante do ícone.
pub fn consultar_variante(conn: &Connection) -> rusqlite::Result<VarianteIcone> {
    Ok(VarianteIcone::a_partir_de_gravidade(
        consultar_pior_gravidade(conn)?,
    ))
}

/// Consulta o resumo completo usado pelo DBusMenu (pior Severidade + contagem).
pub fn consultar_resumo_menu(conn: &Connection) -> rusqlite::Result<ResumoMenuBordo> {
    conn.query_row(CONSULTA_RESUMO_MENU, [], |row| {
        let gravidade: Option<i64> = row.get(0)?;
        let servicos: i64 = row.get::<_, Option<i64>>(1)?.unwrap_or(0);
        Ok(ResumoMenuBordo {
            gravidade,
            servicos_com_problema: servicos,
        })
    })
}

fn rotulo_modo(modo: ModoOperacao) -> &'static str {
    match modo {
        ModoOperacao::Normal => "Normal",
        ModoOperacao::Concentracao => "Concentração",
        ModoOperacao::Silencioso => "Silencioso",
    }
}

/// Item de troca de Modo_Operação. `definir` publica o novo modo em memória (Efeitos do
/// Motor_Eventos veem o valor em até 1 segundo, Req 7.4) e, quando a conexão de persistência
/// está ligada (Task 3.22), grava `configuracoes.modo_operacao` para o próximo bootstrap.
fn item_modo(
    modo: ModoOperacao,
    atual: ModoOperacao,
    memoria: ModoOperacaoMemoria,
) -> MenuItem<BandejaCiclops> {
    let selecionado = modo == atual;
    let prefixo = if selecionado { "● " } else { "○ " };
    let label = format!("{prefixo}Modo: {}", rotulo_modo(modo));
    MenuItem::Standard(StandardItem {
        label,
        activate: Box::new(move |bandeja: &mut BandejaCiclops| {
            memoria.definir(modo);
            bandeja.modo_atual = modo;
            info!(
                modo = rotulo_modo(modo),
                "Modo_Operação alterado pelo DBusMenu do Modo_Bordo"
            );
        }),
        ..Default::default()
    })
}

/// Abre o Console (`ciclops-console`). O binário pode não existir nesta fase;
/// a ação deve existir e falhar de forma registrada em log, nunca com panic.
pub fn abrir_console() {
    match Command::new("ciclops-console").spawn() {
        Ok(_) => {
            info!("Console solicitado a partir do DBusMenu do Modo_Bordo");
        }
        Err(erro) => {
            error!(
                erro = %erro,
                "Falha ao abrir o Console (ciclops-console) a partir do Modo_Bordo"
            );
        }
    }
}

/// Item de bandeja do Núcleo (`ksni::Tray`).
pub struct BandejaCiclops {
    variante: VarianteIcone,
    resumo: ResumoMenuBordo,
    modo_atual: ModoOperacao,
    /// Estado partilhado com o Kernel: clones apontam para o mesmo `Arc<RwLock<_>>`.
    modo_memoria: ModoOperacaoMemoria,
}

impl BandejaCiclops {
    pub fn nova(
        resumo: ResumoMenuBordo,
        modo_atual: ModoOperacao,
        modo_memoria: ModoOperacaoMemoria,
    ) -> Self {
        Self {
            variante: resumo.variante(),
            resumo,
            modo_atual,
            modo_memoria,
        }
    }
}

impl Tray for BandejaCiclops {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "ciclops".to_string()
    }

    fn title(&self) -> String {
        self.variante.resumo().to_string()
    }

    fn status(&self) -> Status {
        match self.variante {
            VarianteIcone::Critico => Status::NeedsAttention,
            _ => Status::Active,
        }
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        vec![self.variante.icone()]
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            MenuItem::Standard(StandardItem {
                label: self.resumo.texto(),
                enabled: false,
                ..Default::default()
            }),
            MenuItem::Separator,
            MenuItem::Standard(StandardItem {
                label: "Abrir Console".to_string(),
                activate: Box::new(|_| {
                    abrir_console();
                }),
                ..Default::default()
            }),
            MenuItem::Separator,
            item_modo(
                ModoOperacao::Normal,
                self.modo_atual,
                self.modo_memoria.clone(),
            ),
            item_modo(
                ModoOperacao::Concentracao,
                self.modo_atual,
                self.modo_memoria.clone(),
            ),
            item_modo(
                ModoOperacao::Silencioso,
                self.modo_atual,
                self.modo_memoria.clone(),
            ),
        ]
    }
}

/// Registra o ícone no `org.kde.StatusNotifierWatcher` e mantém a variante sincronizada.
///
/// Falha de registro (ambiente sem SNI, sessão gráfica ainda não pronta) é registrada em
/// log e não derruba o Núcleo — o restante das capacidades não depende do ícone.
pub async fn iniciar(
    conn: Connection,
    modo_memoria: ModoOperacaoMemoria,
) -> Option<ksni::Handle<BandejaCiclops>> {
    let resumo = match consultar_resumo_menu(&conn) {
        Ok(resumo) => resumo,
        Err(erro) => {
            warn!(
                erro = %erro,
                "Não foi possível ler o resumo para o ícone do Modo_Bordo; usando estado neutro"
            );
            ResumoMenuBordo {
                gravidade: None,
                servicos_com_problema: 0,
            }
        }
    };
    let modo_atual = modo_memoria.atual();
    info!(
        variante = resumo.variante().nome(),
        servicos_com_problema = resumo.servicos_com_problema,
        modo = rotulo_modo(modo_atual),
        "Iniciando ícone do Modo_Bordo (ksni)"
    );

    let handle = match BandejaCiclops::nova(resumo, modo_atual, modo_memoria.clone())
        .spawn()
        .await
    {
        Ok(handle) => handle,
        Err(erro) => {
            warn!(
                erro = %erro,
                "Não foi possível registrar o ícone do Modo_Bordo no org.kde.StatusNotifierWatcher"
            );
            return None;
        }
    };

    tokio::spawn(atualizar_periodicamente(conn, handle.clone(), modo_memoria));
    Some(handle)
}

/// Recalcula a variante/resumo no SQLite e aplica ao ícone quando mudam.
async fn atualizar_periodicamente(
    conn: Connection,
    handle: ksni::Handle<BandejaCiclops>,
    modo_memoria: ModoOperacaoMemoria,
) {
    let mut intervalo = tokio::time::interval(INTERVALO_ATUALIZACAO);
    intervalo.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        intervalo.tick().await;

        let resumo = match consultar_resumo_menu(&conn) {
            Ok(resumo) => resumo,
            Err(erro) => {
                tracing::debug!(erro = %erro, "Falha ao recalcular o resumo do ícone do Modo_Bordo");
                continue;
            }
        };
        let modo_atual = modo_memoria.atual();

        let nome_variante = resumo.variante().nome();
        let alterou = match handle
            .update(|bandeja| {
                let alterou = bandeja.variante != resumo.variante()
                    || bandeja.resumo != resumo
                    || bandeja.modo_atual != modo_atual;
                bandeja.variante = resumo.variante();
                bandeja.resumo = resumo;
                bandeja.modo_atual = modo_atual;
                alterou
            })
            .await
        {
            Some(alterou) => alterou,
            None => break, // serviço do ícone encerrado
        };

        if alterou {
            info!(
                variante = nome_variante,
                "Ícone/menu do Modo_Bordo atualizado"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Geração dos ícones (geométricos, sem dependência de assets externos)
// ---------------------------------------------------------------------------

const TAMANHO_ICONE: usize = 32;
const RAIO_ICONE: f32 = 15.0;
const COR_GRAFO: [u8; 3] = [0xFF, 0xFF, 0xFF];

#[derive(Debug, Clone, Copy)]
enum Glifo {
    Verificacao,
    Info,
    Exclamacao,
    Cruz,
}

impl Glifo {
    fn desenhar(self, data: &mut [u8]) {
        match self {
            Self::Verificacao => {
                desenhar_linha(data, 10.5, 16.5, 14.5, 21.5, 3.0);
                desenhar_linha(data, 14.5, 21.5, 22.5, 9.5, 3.0);
            }
            Self::Info => {
                preencher_circulo(data, 16.0, 10.0, 2.0, COR_GRAFO);
                preencher_retangulo(data, 14, 13, 17, 23, COR_GRAFO);
            }
            Self::Exclamacao => {
                preencher_retangulo(data, 14, 8, 17, 19, COR_GRAFO);
                preencher_circulo(data, 16.0, 23.0, 2.0, COR_GRAFO);
            }
            Self::Cruz => {
                desenhar_linha(data, 10.5, 10.5, 21.5, 21.5, 3.0);
                desenhar_linha(data, 21.5, 10.5, 10.5, 21.5, 3.0);
            }
        }
    }
}

fn definir_pixel(data: &mut [u8], x: usize, y: usize, cor: [u8; 3]) {
    let indice = (y * TAMANHO_ICONE + x) * 4;
    data[indice..indice + 4].copy_from_slice(&[0xFF, cor[0], cor[1], cor[2]]);
}

fn preencher_circulo(data: &mut [u8], cx: f32, cy: f32, raio: f32, cor: [u8; 3]) {
    for y in 0..TAMANHO_ICONE {
        for x in 0..TAMANHO_ICONE {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            if dx * dx + dy * dy <= raio * raio {
                definir_pixel(data, x, y, cor);
            }
        }
    }
}

fn preencher_retangulo(data: &mut [u8], x0: usize, y0: usize, x1: usize, y1: usize, cor: [u8; 3]) {
    for y in y0..=y1 {
        for x in x0..=x1 {
            definir_pixel(data, x, y, cor);
        }
    }
}

fn desenhar_linha(data: &mut [u8], x0: f32, y0: f32, x1: f32, y1: f32, espessura: f32) {
    for y in 0..TAMANHO_ICONE {
        for x in 0..TAMANHO_ICONE {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            if distancia_ponto_segmento(px, py, x0, y0, x1, y1) <= espessura / 2.0 {
                definir_pixel(data, x, y, COR_GRAFO);
            }
        }
    }
}

fn distancia_ponto_segmento(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let comprimento_quadrado = dx * dx + dy * dy;
    let t = if comprimento_quadrado == 0.0 {
        0.0
    } else {
        (((px - x0) * dx + (py - y0) * dy) / comprimento_quadrado).clamp(0.0, 1.0)
    };
    let mais_proximo_x = x0 + t * dx;
    let mais_proximo_y = y0 + t * dy;
    ((px - mais_proximo_x).powi(2) + (py - mais_proximo_y).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksni::menu::MenuItem;
    use ksni::Tray;
    use std::sync::{Arc, Mutex};

    #[test]
    fn teste_variante_por_gravidade() {
        assert_eq!(
            VarianteIcone::a_partir_de_gravidade(None),
            VarianteIcone::Neutro
        );
        assert_eq!(
            VarianteIcone::a_partir_de_gravidade(Some(0)),
            VarianteIcone::Neutro
        );
        assert_eq!(
            VarianteIcone::a_partir_de_gravidade(Some(1)),
            VarianteIcone::Informativo
        );
        assert_eq!(
            VarianteIcone::a_partir_de_gravidade(Some(2)),
            VarianteIcone::Relevante
        );
        assert_eq!(
            VarianteIcone::a_partir_de_gravidade(Some(3)),
            VarianteIcone::Critico
        );
        // Valor fora do domínio do CASE: tratamento conservador (neutro).
        assert_eq!(
            VarianteIcone::a_partir_de_gravidade(Some(99)),
            VarianteIcone::Neutro
        );
    }

    #[test]
    fn teste_icones_tem_formato_esperado() {
        for variante in [
            VarianteIcone::Neutro,
            VarianteIcone::Informativo,
            VarianteIcone::Relevante,
            VarianteIcone::Critico,
        ] {
            let icone = variante.icone();
            assert_eq!(icone.width, TAMANHO_ICONE as i32);
            assert_eq!(icone.height, TAMANHO_ICONE as i32);
            assert_eq!(icone.data.len(), TAMANHO_ICONE * TAMANHO_ICONE * 4);
            // Todo pixel é totalmente opaco ou totalmente transparente.
            for pixel in icone.data.as_chunks::<4>().0 {
                assert!(pixel[0] == 0x00 || pixel[0] == 0xFF);
            }
        }
    }

    #[test]
    fn teste_quatro_variantes_geram_icones_distintos() {
        let mut icones = std::collections::HashSet::new();
        for variante in [
            VarianteIcone::Neutro,
            VarianteIcone::Informativo,
            VarianteIcone::Relevante,
            VarianteIcone::Critico,
        ] {
            let icone = variante.icone();
            assert!(
                icones.insert(icone.data),
                "variante {:?} repetiu um ícone",
                variante
            );
        }
        assert_eq!(icones.len(), 4);
    }

    #[test]
    fn teste_item_is_menu_ativo() {
        assert!(BandejaCiclops::MENU_ON_ACTIVATE);
    }

    #[test]
    fn teste_resumo_menu_texto_mostra_pior_severidade_e_contagem() {
        let neutro = ResumoMenuBordo {
            gravidade: None,
            servicos_com_problema: 0,
        };
        assert_eq!(
            neutro.texto(),
            "Pior severidade: Nenhuma | Serviços com problema: 0"
        );

        let critico = ResumoMenuBordo {
            gravidade: Some(3),
            servicos_com_problema: 2,
        };
        assert_eq!(
            critico.texto(),
            "Pior severidade: Crítico | Serviços com problema: 2"
        );

        let relevante = ResumoMenuBordo {
            gravidade: Some(2),
            servicos_com_problema: 1,
        };
        assert_eq!(
            relevante.texto(),
            "Pior severidade: Relevante | Serviços com problema: 1"
        );

        let informativo = ResumoMenuBordo {
            gravidade: Some(1),
            servicos_com_problema: 4,
        };
        assert_eq!(
            informativo.texto(),
            "Pior severidade: Informativo | Serviços com problema: 4"
        );
    }

    fn rotulo_item(item: &MenuItem<BandejaCiclops>) -> String {
        match item {
            MenuItem::Standard(i) => i.label.clone(),
            MenuItem::Separator => "---".to_string(),
            _ => "<outro>".to_string(),
        }
    }

    #[test]
    fn teste_menu_contem_resumo_nao_clicavel_acoes_modo_e_console() {
        let bandeja = BandejaCiclops::nova(
            ResumoMenuBordo {
                gravidade: Some(2),
                servicos_com_problema: 3,
            },
            ModoOperacao::Normal,
            ModoOperacaoMemoria::new(),
        );
        let menu = bandeja.menu();

        // Primeiro item: resumo não clicável.
        match &menu[0] {
            MenuItem::Standard(item) => {
                assert_eq!(
                    item.label,
                    "Pior severidade: Relevante | Serviços com problema: 3"
                );
                assert!(!item.enabled, "resumo deve ser não clicável");
            }
            _ => panic!("primeiro item deve ser Standard"),
        }

        let rotulos: Vec<String> = menu.iter().map(rotulo_item).collect();
        assert!(rotulos.contains(&"Abrir Console".to_string()));
        assert!(rotulos.iter().any(|r| r.contains("Modo: Normal")));
        assert!(rotulos.iter().any(|r| r.contains("Modo: Concentração")));
        assert!(rotulos.iter().any(|r| r.contains("Modo: Silencioso")));

        // Ação Abrir Console deve ser clicável.
        let abrir = menu
            .iter()
            .find_map(|i| match i {
                MenuItem::Standard(s) if s.label == "Abrir Console" => Some(s),
                _ => None,
            })
            .expect("item Abrir Console deve existir");
        assert!(abrir.enabled);
    }

    #[test]
    fn teste_menu_reflete_modo_atual() {
        let bandeja = BandejaCiclops::nova(
            ResumoMenuBordo {
                gravidade: None,
                servicos_com_problema: 0,
            },
            ModoOperacao::Concentracao,
            ModoOperacaoMemoria::new(),
        );
        let menu = bandeja.menu();
        let rotulos: Vec<String> = menu.iter().map(rotulo_item).collect();
        assert!(rotulos.iter().any(|r| r.starts_with("● ") && r.contains("Modo: Concentração")));
        assert!(rotulos.iter().any(|r| r.starts_with("○ ") && r.contains("Modo: Normal")));
    }

    #[test]
    fn teste_acao_modo_atualiza_instancia_partilhada() {
        // O Kernel guarda um clone; a ação do menu altera o MESMO estado em memória.
        let memoria_kernel = ModoOperacaoMemoria::new();
        let mut bandeja = BandejaCiclops::nova(
            ResumoMenuBordo {
                gravidade: None,
                servicos_com_problema: 0,
            },
            ModoOperacao::Normal,
            memoria_kernel.clone(),
        );
        let menu = bandeja.menu();
        let item = menu
            .iter()
            .find_map(|i| match i {
                MenuItem::Standard(s) if s.label.contains("Modo: Silencioso") => Some(s),
                _ => None,
            })
            .expect("item de troca de modo deve existir");
        (item.activate)(&mut bandeja);

        assert_eq!(memoria_kernel.atual(), ModoOperacao::Silencioso);
        assert_eq!(bandeja.modo_atual, ModoOperacao::Silencioso);
    }

    #[test]
    fn teste_acao_modo_do_menu_persiste_e_sobrevive_a_reinicio() {
        // Banco partilhado entre a conexão de persistência da bandeja e a conexão que
        // simula um bootstrap fresco (reinício do Núcleo).
        let uri = "file:ciclops_task322_tray?mode=memory&cache=shared";
        let mut conn_reinicio = Connection::open(uri).expect("abrir conexão de teste");
        crate::persistencia::obter_migracoes()
            .to_latest(&mut conn_reinicio)
            .expect("aplicar migrações");
        let conn_persistencia = Connection::open(uri).expect("abrir conexão de persistência");

        let memoria = ModoOperacaoMemoria::bootstrap(&conn_reinicio)
            .com_persistencia(Arc::new(Mutex::new(conn_persistencia)));
        let mut bandeja = BandejaCiclops::nova(
            ResumoMenuBordo {
                gravidade: None,
                servicos_com_problema: 0,
            },
            ModoOperacao::Normal,
            memoria.clone(),
        );

        let menu = bandeja.menu();
        let item = menu
            .iter()
            .find_map(|i| match i {
                MenuItem::Standard(s) if s.label.contains("Modo: Concentração") => Some(s),
                _ => None,
            })
            .expect("item de troca de modo deve existir");
        (item.activate)(&mut bandeja);

        // Mesmo efeito de sempre em memória/ícone...
        assert_eq!(memoria.atual(), ModoOperacao::Concentracao);
        assert_eq!(bandeja.modo_atual, ModoOperacao::Concentracao);
        // ...e agora a escolha também está em `configuracoes`.
        assert_eq!(
            crate::atencao::carregar_modo_operacao(&conn_reinicio),
            ModoOperacao::Concentracao
        );
        assert_eq!(
            ModoOperacaoMemoria::bootstrap(&conn_reinicio).atual(),
            ModoOperacao::Concentracao,
            "um reinício deve recarregar o modo escolhido no menu"
        );
    }

    #[test]
    fn teste_consultar_resumo_menu_sem_alertas() {
        let conn = crate::persistencia::abrir_conexao_memoria().unwrap();
        let resumo = consultar_resumo_menu(&conn).unwrap();
        assert_eq!(resumo.gravidade, None);
        assert_eq!(resumo.servicos_com_problema, 0);
        assert_eq!(resumo.variante(), VarianteIcone::Neutro);
        assert_eq!(
            resumo.texto(),
            "Pior severidade: Nenhuma | Serviços com problema: 0"
        );
    }

    #[test]
    fn teste_consultar_resumo_menu_pior_severidade_e_contagem_servicos() {
        let conn = crate::persistencia::abrir_conexao_memoria().unwrap();

        // Serviço monitorado para associar alertas.
        conn.execute(
            "INSERT INTO servicos_monitorados (id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, debounce_segundos, ativo, criado_em)
             VALUES (1, 'svc1', 'http', '{}', 10, 10, NULL, 1, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO servicos_monitorados (id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, debounce_segundos, ativo, criado_em)
             VALUES (2, 'svc2', 'http', '{}', 10, 10, NULL, 1, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();

        // Evento + alerta relevante (serviço 1), não resolvido.
        conn.execute(
            "INSERT INTO eventos (id, servico_id, coletor_tipo, tipo_evento, severidade, dados_brutos_json, ocorrido_em, gerou_alerta)
             VALUES (1, 1, 'http', 'queda_servico', 'Relevante', '{}', '2026-01-01T00:00:00Z', 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO alertas (id, evento_origem_id, servico_id, tipo_evento, contagem, manifestado, notificacao_dbus_id, aberto_em, fim_janela_debounce, resolvido_em)
             VALUES (1, 1, 1, 'queda_servico', 1, 1, NULL, '2026-01-01T00:00:00Z', '2026-01-01T00:05:00Z', NULL)",
            [],
        )
        .unwrap();

        // Evento + alerta crítico (serviço 2), suprimido (manifestado=0) mas não resolvido — deve contar.
        conn.execute(
            "INSERT INTO eventos (id, servico_id, coletor_tipo, tipo_evento, severidade, dados_brutos_json, ocorrido_em, gerou_alerta)
             VALUES (2, 2, 'http', 'queda_servico', 'Critico', '{}', '2026-01-01T00:01:00Z', 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO alertas (id, evento_origem_id, servico_id, tipo_evento, contagem, manifestado, notificacao_dbus_id, aberto_em, fim_janela_debounce, resolvido_em)
             VALUES (2, 2, 2, 'queda_servico', 1, 0, NULL, '2026-01-01T00:01:00Z', '2026-01-01T00:06:00Z', NULL)",
            [],
        )
        .unwrap();

        let resumo = consultar_resumo_menu(&conn).unwrap();
        assert_eq!(resumo.gravidade, Some(3));
        assert_eq!(resumo.servicos_com_problema, 2);
        assert_eq!(resumo.variante(), VarianteIcone::Critico);
        assert!(resumo.texto().contains("Crítico"));
        assert!(resumo.texto().contains("Serviços com problema: 2"));
    }

    #[test]
    fn teste_consultar_resumo_menu_ignora_alertas_resolvidos() {
        let conn = crate::persistencia::abrir_conexao_memoria().unwrap();
        conn.execute(
            "INSERT INTO servicos_monitorados (id, nome, tipo_verificacao, alvo_json, intervalo_segundos, timeout_segundos, debounce_segundos, ativo, criado_em)
             VALUES (1, 'svc1', 'http', '{}', 10, 10, NULL, 1, '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO eventos (id, servico_id, coletor_tipo, tipo_evento, severidade, dados_brutos_json, ocorrido_em, gerou_alerta)
             VALUES (1, 1, 'http', 'queda_servico', 'Critico', '{}', '2026-01-01T00:00:00Z', 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO alertas (id, evento_origem_id, servico_id, tipo_evento, contagem, manifestado, notificacao_dbus_id, aberto_em, fim_janela_debounce, resolvido_em)
             VALUES (1, 1, 1, 'queda_servico', 1, 1, NULL, '2026-01-01T00:00:00Z', '2026-01-01T00:05:00Z', '2026-01-01T00:10:00Z')",
            [],
        )
        .unwrap();

        let resumo = consultar_resumo_menu(&conn).unwrap();
        assert_eq!(resumo.gravidade, None);
        assert_eq!(resumo.servicos_com_problema, 0);
    }

    #[test]
    fn teste_abrir_console_falha_sem_panic_quando_binario_inexistente() {
        // O binário pode não existir nesta fase; a ação deve existir e falhar
        // de forma registrada em log, nunca com panic.
        abrir_console();
    }
}
