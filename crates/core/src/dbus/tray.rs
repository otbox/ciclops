//! Modo_Bordo: ícone do Núcleo registrado em `org.kde.StatusNotifierWatcher` via `ksni`.
//!
//! O ícone vive dentro do próprio processo do Núcleo (não há processo nem IPC próprios,
//! design seção 8.3). A variante reflete a pior Severidade entre **todo** Alerta com
//! `resolvido_em IS NULL`, inclusive os suprimidos pelo Modo_Operação (`manifestado = false`)
//! — um Alerta suprimido ainda é um problema real não resolvido (Requisito 17.2).
//!
//! Os ícones são geométricos (círculo colorido + símbolo branco), nunca avatar/rosto,
//! conforme o Requisito 17.1.

use ksni::{Icon, Status, Tray, TrayMethods};
use rusqlite::Connection;
use std::time::Duration;
use tracing::{info, warn};

/// Intervalo da verificação local que mantém o ícone sincronizado com o SQLite.
///
/// É uma leitura local (nunca rede/LLM) e barata; o ícone não depende de IPC nem de
/// sondagem de superfícies externas. Cinco segundos mantêm a indicação visual fiel sem
/// qualquer impacto relevante no orçamento de CPU do Requisito 14.4.
const INTERVALO_ATUALIZACAO: Duration = Duration::from_secs(5);

/// Consulta da "pior Severidade ativa" (design seção 8.3).
///
/// `MAX` sobre texto não ordena por gravidade, por isso a Severidade é mapeada para uma
/// ordem numérica na própria consulta: `Critico (3) > Relevante (2) > Informativo (1)`.
/// O filtro é só `alertas.resolvido_em IS NULL` — `manifestado` **não** participa,
/// conforme a decisão de design (Achado 6 da revisão).
pub const CONSULTA_PIOR_GRAVIDADE: &str = "SELECT MAX(CASE eventos.severidade \
    WHEN 'Critico' THEN 3 \
    WHEN 'Relevante' THEN 2 \
    WHEN 'Informativo' THEN 1 \
    ELSE 0 END) \
    FROM alertas \
    JOIN eventos ON alertas.evento_origem_id = eventos.id \
    WHERE alertas.resolvido_em IS NULL";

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

/// Item de bandeja do Núcleo (`ksni::Tray`).
pub struct BandejaCiclops {
    variante: VarianteIcone,
}

impl BandejaCiclops {
    pub fn nova(variante: VarianteIcone) -> Self {
        Self { variante }
    }
}

impl Tray for BandejaCiclops {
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
}

/// Registra o ícone no `org.kde.StatusNotifierWatcher` e mantém a variante sincronizada.
///
/// Falha de registro (ambiente sem SNI, sessão gráfica ainda não pronta) é registrada em
/// log e não derruba o Núcleo — o restante das capacidades não depende do ícone.
pub async fn iniciar(conn: Connection) -> Option<ksni::Handle<BandejaCiclops>> {
    let variante = match consultar_variante(&conn) {
        Ok(variante) => variante,
        Err(erro) => {
            warn!(
                erro = %erro,
                "Não foi possível ler a pior Severidade para o ícone do Modo_Bordo; usando variante neutra"
            );
            VarianteIcone::Neutro
        }
    };
    info!(
        variante = variante.nome(),
        "Iniciando ícone do Modo_Bordo (ksni)"
    );

    let handle = match BandejaCiclops::nova(variante).spawn().await {
        Ok(handle) => handle,
        Err(erro) => {
            warn!(
                erro = %erro,
                "Não foi possível registrar o ícone do Modo_Bordo no org.kde.StatusNotifierWatcher"
            );
            return None;
        }
    };

    tokio::spawn(atualizar_periodicamente(conn, handle.clone()));
    Some(handle)
}

/// Recalcula a variante no SQLite e aplica ao ícone quando ela muda.
async fn atualizar_periodicamente(conn: Connection, handle: ksni::Handle<BandejaCiclops>) {
    let mut intervalo = tokio::time::interval(INTERVALO_ATUALIZACAO);
    intervalo.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        intervalo.tick().await;

        let variante = match consultar_variante(&conn) {
            Ok(variante) => variante,
            Err(erro) => {
                tracing::debug!(erro = %erro, "Falha ao recalcular a variante do ícone do Modo_Bordo");
                continue;
            }
        };

        let alterou = match handle
            .update(|bandeja| {
                let alterou = bandeja.variante != variante;
                bandeja.variante = variante;
                alterou
            })
            .await
        {
            Some(alterou) => alterou,
            None => break, // serviço do ícone encerrado
        };

        if alterou {
            info!(variante = variante.nome(), "Ícone do Modo_Bordo atualizado");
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
}
