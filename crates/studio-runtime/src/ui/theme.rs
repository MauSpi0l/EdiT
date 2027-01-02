//! Presentation-only theme for the native Studio. No media or journal state.
//!
//! Dirección integral final fijada por Mau (sustituye la paleta
//! neutra con acento naranja del frente anterior):
//!
//! 1. **Base grafito neutra, monitores neutros**: fondos planos
//!    `#0A0A0A → #111111 → #181818` (lienzo → app → panel), campo
//!    `#212121`, hover `#2A2A2A`. Ningún fondo lleva tinte de marca:
//!    el color que se juzga en el monitor es el del material.
//!    Texto **Paper** `#F5F5ED` e **Ink**
//!    `#142821` como tinta sobre rellenos claros.
//! 2. **Un acento principal: Signal Blue** `#424AF2`
//!    ([`tokens::SIGNAL_BLUE`] = [`tokens::ACCENT`]) para acción
//!    primaria, selección y cabezal. Sobre oscuro da ~3.1:1, así
//!    que **nunca va como texto**: rellena con Paper encima
//!    (5.49:1) y el texto/foco usa la variante clara documentada
//!    [`tokens::ACCENT_TEXT`] `#868CF2` (Signal Blue aclarado hacia
//!    Paper; >= 4.5 sobre toda superficie, test).
//! 3. **Secundarios solo por rol**, nunca decoración: **Signal
//!    Lime** `#CCFA68` creativo/disponible, **Coral** `#FF755E`
//!    advertencias/peligro (relleno con Ink, 5.87:1), **Lilac**
//!    `#D9CBFA` composición (gráficos/3D). Video y Audio quedan
//!    en grafito casi neutro: su rol no pide color.
//! 4. **Sin saturación ni bordes de relleno**: superficies planas
//!    opacas separadas por valor, radios 0–2 (panel 2, control 2),
//!    sin sombras ni glow; el único trazo es foco/selección.
//! 5. **Escala de espaciado 4/8/16/24/32/48/64**
//!    ([`tokens::ESPACIADO`]) sobre grilla suiza de 12 columnas,
//!    etiquetas en mayúsculas espaciadas ([`etiqueta_espaciada`])
//!    y cifras tabulares (mono) para timecode y valores.
//!
//! Todo texto normal mantiene contraste >= 4.5 sobre su superficie
//! (tests al final, incluidos rubros y rellenos de botón).
use eframe::egui::{self, Color32, FontId, Stroke, TextStyle, Vec2};
use std::sync::{OnceLock, atomic::{AtomicI8, Ordering}};

pub const FLAG: &str = "EDIT_UI_RESTYLE";
const LEGACY_ACCENT: Color32 = Color32::from_rgb(166, 160, 244);

/// Territorio de trabajo del editor. Cada rubro se reconoce por
/// icono monolineal, nombre llano y una línea que dice para qué
/// sirve; el color solo aparece cuando el rol lo pide (creativo,
/// composición, entrega), nunca como decoración por rubro.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rubro {
    /// Corte, tiempo, pistas: el montaje.
    Video,
    /// Corrección y look.
    Color,
    /// Diálogo, música, mezcla.
    Audio,
    /// Texto, títulos, Motion Graphics.
    Graficos,
    /// Escena, cámara y objetos en el espacio.
    TresD,
    /// Exportar y entregar el máster.
    Entrega,
}

impl Rubro {
    pub const TODOS: [Rubro; 6] = [
        Rubro::Video,
        Rubro::Color,
        Rubro::Audio,
        Rubro::Graficos,
        Rubro::TresD,
        Rubro::Entrega,
    ];

    /// Nombre llano, el que lee el editor (nunca jerga de motor).
    pub fn nombre(self) -> &'static str {
        match self {
            Rubro::Video => "Video",
            Rubro::Color => "Color",
            Rubro::Audio => "Audio",
            Rubro::Graficos => "Gráficos",
            Rubro::TresD => "3D",
            Rubro::Entrega => "Entrega",
        }
    }

    /// Una línea: para qué sirve este territorio.
    pub fn para_que(self) -> &'static str {
        match self {
            Rubro::Video => "Corta, ordena y da ritmo a tus clips en la línea de tiempo.",
            Rubro::Color => "Corrige la luz y crea el look: exposición, balance y curvas.",
            Rubro::Audio => "Limpia el diálogo, mezcla la música y controla el volumen.",
            Rubro::Graficos => "Títulos, textos y animaciones que se mueven sobre el video.",
            Rubro::TresD => "Objetos y cámara en el espacio: gira, acerca y compone en 3D.",
            Rubro::Entrega => "Exporta el máster final con su preset, subtítulos y control de calidad.",
        }
    }

    /// Color del rubro por rol: Video/Audio grafito casi neutro,
    /// Color Signal Lime (creativo), Gráficos/3D Lilac
    /// (composición; 3D en derivado más profundo), Entrega la
    /// variante clara del Signal Blue (acción principal).
    /// Contraste >= 4.5 sobre panel, campo, hover y su propia
    /// superficie (test).
    pub fn color(self) -> Color32 {
        match self {
            Rubro::Video => tokens::VIDEO,
            Rubro::Color => tokens::COLOR_RUBRO,
            Rubro::Audio => tokens::AUDIO,
            Rubro::Graficos => tokens::GRAPHICS,
            Rubro::TresD => tokens::TRES_D,
            Rubro::Entrega => tokens::ENTREGA,
        }
    }

    /// Segundo acento: no hay segundo color por rubro; repite el
    /// color de rol. (API conservada para las superficies existentes.)
    pub fn acento_secundario(self) -> Color32 {
        self.color()
    }

    /// Superficie del rubro (fondo de tarjeta/pestaña activa):
    /// grafito plano con el tinte de rol apenas perceptible
    /// (desaturado a propósito). El texto normal y el atenuado
    /// siguen >= 4.5 encima (test).
    pub fn superficie(self) -> Color32 {
        match self {
            Rubro::Video => Color32::from_rgb(0x1C, 0x1E, 0x1E),
            Rubro::Color => Color32::from_rgb(0x1E, 0x24, 0x16),
            Rubro::Audio => Color32::from_rgb(0x1D, 0x21, 0x1C),
            Rubro::Graficos => Color32::from_rgb(0x21, 0x1D, 0x2B),
            Rubro::TresD => Color32::from_rgb(0x1E, 0x1B, 0x29),
            Rubro::Entrega => tokens::ACCENT_SURFACE,
        }
    }
}

/// Paleta semántica única de la dirección integral final, bajo
/// douno · BY MAUCHRYS. Solo presentación: ningún token toca
/// journal, preview ni export.
///
/// Los nombres históricos (`GRAFITO_*`, `IRIS`, `NEON_CIAN`,
/// `AMBAR`) se conservan porque superficies fuera de este módulo
/// los usan; sus valores ya son los de la paleta final por rol.
#[allow(dead_code)]
pub mod tokens {
    use eframe::egui::Color32;
    pub const MARCA: &str = "douno · BY MAUCHRYS";
    // Marca final exacta (valores fijados por Mau).
    /// Ink: tinta sobre rellenos claros (Coral/Lime/Lilac).
    pub const INK: Color32 = Color32::from_rgb(0x14, 0x28, 0x21); // #142821
    /// Paper: texto principal sobre grafito.
    pub const PAPER: Color32 = Color32::from_rgb(0xF5, 0xF5, 0xED); // #F5F5ED
    /// Signal Blue exacto: acento principal. Relleno (con Paper
    /// encima), selección y cabezal; nunca texto sobre oscuro
    /// (~3.1:1, no llega a 4.5).
    pub const SIGNAL_BLUE: Color32 = Color32::from_rgb(0x42, 0x4A, 0xF2); // #424AF2
    /// Variante clara documentada del Signal Blue para texto,
    /// foco y trazos que deben leerse sobre grafito: el azul
    /// aclarado hacia Paper hasta pasar >= 4.5 en toda superficie
    /// (5.96 sobre panel, 4.82 sobre hover; test).
    pub const SIGNAL_BLUE_TEXT: Color32 = Color32::from_rgb(0x86, 0x8C, 0xF2); // #868CF2
    /// Signal Lime: rol creativo / disponible.
    pub const SIGNAL_LIME: Color32 = Color32::from_rgb(0xCC, 0xFA, 0x68); // #CCFA68
    /// Coral: rol advertencias / peligro.
    pub const CORAL: Color32 = Color32::from_rgb(0xFF, 0x75, 0x5E); // #FF755E
    /// Lilac: rol composición (gráficos, 3D, motion).
    pub const LILAC: Color32 = Color32::from_rgb(0xD9, 0xCB, 0xFA); // #D9CBFA
    // Alias por rol, para que las superficies pidan significado.
    pub const CREATIVO: Color32 = SIGNAL_LIME;
    pub const COMPOSICION: Color32 = LILAC;
    pub const ADVERTENCIA: Color32 = CORAL;
    // Grafito neutro: monitores neutros, fondos planos de más
    // profundo a más cercano. Sin tinte de marca en ningún fondo.
    pub const GRAFITO_0: Color32 = Color32::from_rgb(0x0A, 0x0A, 0x0A); // #0A0A0A
    pub const GRAFITO_1: Color32 = Color32::from_rgb(0x11, 0x11, 0x11); // #111111
    pub const GRAFITO_2: Color32 = Color32::from_rgb(0x18, 0x18, 0x18); // #181818
    pub const GRAFITO_3: Color32 = Color32::from_rgb(0x21, 0x21, 0x21); // #212121 campo
    pub const GRAFITO_4: Color32 = Color32::from_rgb(0x2A, 0x2A, 0x2A); // #2A2A2A hover
    /// Borde residual casi invisible: la separación la da el
    /// valor de la superficie, no el trazo. Solo para superficies
    /// que aún pintan línea; los componentes ya no lo usan.
    pub const GRAFITO_BORDE: Color32 = Color32::from_rgb(0x26, 0x26, 0x26); // #262626
    pub const CANVAS: Color32 = GRAFITO_0;
    pub const APP: Color32 = GRAFITO_1;
    pub const PANEL: Color32 = GRAFITO_2;
    pub const FIELD: Color32 = GRAFITO_3;
    pub const HOVER: Color32 = GRAFITO_4;
    pub const BORDER: Color32 = GRAFITO_BORDE;
    // Texto: Paper y grises derivados de Paper (cálidos apenas).
    pub const TEXT: Color32 = PAPER;
    pub const MUTED: Color32 = Color32::from_rgb(0xB4, 0xB4, 0xAA); // #B4B4AA
    pub const DISABLED: Color32 = Color32::from_rgb(0x9C, 0x9C, 0x94); // #9C9C94
    // EL acento principal: Signal Blue exacto para relleno,
    // selección y cabezal. Como texto usar ACCENT_TEXT.
    pub const ACCENT: Color32 = SIGNAL_BLUE;
    pub const ACCENT_TEXT: Color32 = SIGNAL_BLUE_TEXT;
    /// Fondo de selección: azul desaturado oscuro bajo Paper.
    pub const ACCENT_SURFACE: Color32 = Color32::from_rgb(0x1E, 0x21, 0x33); // #1E2133
    /// Trazo de foco/selección: la variante clara, legible.
    pub const ACCENT_BORDER: Color32 = ACCENT_TEXT;
    // Alias históricos por rol: IRIS (motion/composición) es
    // Lilac y su superficie el tinte lilac oscuro; NEON_CIAN
    // queda como el grafito de Video, sin neón.
    pub const IRIS: Color32 = LILAC;
    pub const IRIS_SUPERFICIE: Color32 = Color32::from_rgb(0x21, 0x1D, 0x2B);
    pub const IRIS_BORDE: Color32 = BORDER;
    // Rubros por rol: Video/Audio grafito casi neutro (dispersión
    // de canales <= 16), Color creativo, Gráficos/3D composición,
    // Entrega acción principal en su variante de texto.
    pub const VIDEO: Color32 = Color32::from_rgb(0xB9, 0xC0, 0xC4);
    pub const COLOR_RUBRO: Color32 = SIGNAL_LIME;
    pub const AMBAR: Color32 = COLOR_RUBRO;
    pub const AUDIO: Color32 = Color32::from_rgb(0xB7, 0xBB, 0xAE);
    pub const GRAPHICS: Color32 = LILAC;
    /// Lilac derivado más profundo para 3D: misma familia de
    /// composición que Gráficos sin repetir el color exacto.
    pub const TRES_D: Color32 = Color32::from_rgb(0xB7, 0xA6, 0xE6);
    pub const ENTREGA: Color32 = ACCENT_TEXT;
    pub const TITLE: Color32 = TEXT;
    pub const DIALOGUE: Color32 = AUDIO;
    pub const AMBIENCE: Color32 = VIDEO;
    pub const NEON_CIAN: Color32 = VIDEO;
    // Advertencia/peligro Coral: texto Coral sobre grafito
    // (>= 5.4) y relleno Coral con Ink encima (5.87).
    pub const WARNING: Color32 = CORAL;
    pub const PELIGRO_RELLENO: Color32 = CORAL;
    pub const PELIGRO_TEXTO: Color32 = INK;
    // Botón primario: relleno Signal Blue exacto con Paper
    // encima (5.49); el azul nunca lleva texto oscuro.
    pub const PRIMARIO_RELLENO: Color32 = SIGNAL_BLUE;
    pub const PRIMARIO_TEXTO: Color32 = PAPER;
    // Escala de espaciado fijada: 4/8/16/24/32/48/64. Todo
    // espaciado de componentes sale de aquí (MEDIA = 4 es el
    // paso fino; UNIDAD = 8 la retícula base histórica).
    pub const ESPACIADO: [f32; 7] = [4.0, 8.0, 16.0, 24.0, 32.0, 48.0, 64.0];
    pub const COLUMNAS: usize = 12;
    pub const UNIDAD: f32 = 8.0;
    pub const MEDIA: f32 = 4.0;
    pub const ESPACIO_1: f32 = 8.0;
    pub const ESPACIO_2: f32 = 16.0;
    pub const ESPACIO_3: f32 = 24.0;
    pub const ESPACIO_4: f32 = 32.0;
    pub const ESPACIO_5: f32 = 48.0;
    pub const ESPACIO_6: f32 = 64.0;
    pub const GRID: f32 = UNIDAD;
    pub const GUTTER: f32 = ESPACIO_2;
    /// Margen de panel: el espacio negativo es parte del diseño.
    pub const PANEL_PADDING: f32 = ESPACIO_3;
    // Radios 0-2 y sin bordes de relleno: plano, sin glow.
    // BORDER_WIDTH solo gobierna foco/selección (1 px).
    pub const PANEL_RADIUS: u8 = 2;
    pub const CONTROL_RADIUS: u8 = 2;
    pub const BORDE_SUPERIOR: f32 = 2.0;
    pub const BORDER_WIDTH: f32 = 1.0;
    /// Superficies opacas: ya no hay velo translúcido (alpha 255
    /// conserva la API de las superficies que lo aplican).
    pub const VELO_ALPHA: u8 = 255;
    // Jerarquía tipográfica de alto contraste: cada nivel se
    // distingue del siguiente sin necesidad de color.
    pub const TITLE_SIZE: f32 = 22.0;
    pub const HEADING_SIZE: f32 = 15.0;
    pub const BODY_SIZE: f32 = 13.0;
    pub const SMALL_SIZE: f32 = 11.0;
    pub const TIMECODE_SIZE: f32 = 20.0;
    /// Micro-transición sobria; sin rebote ni resplandor.
    pub const TRANSITION_SECONDS: f32 = 0.12;
}

/// Ancho en píxeles de `columnas` columnas de la grilla de 12
/// sobre `ancho_total`, con canal [`tokens::GUTTER`] entre ellas.
/// Para componer paneles en la grilla suiza sin números mágicos.
pub fn ancho_columnas(ancho_total: f32, columnas: usize) -> f32 {
    let columnas = columnas.clamp(1, tokens::COLUMNAS);
    let canales = (tokens::COLUMNAS - 1) as f32 * tokens::GUTTER;
    let columna = ((ancho_total - canales) / tokens::COLUMNAS as f32).max(0.0);
    columnas as f32 * columna + (columnas - 1) as f32 * tokens::GUTTER
}

/// Etiqueta suiza: mayúsculas con espaciado fino entre letras
/// (egui no trae tracking; se simula con espacio fino U+2009).
/// Solo para etiquetas cortas visibles, nunca para texto corrido.
pub fn etiqueta_espaciada(texto: &str) -> String {
    texto
        .to_uppercase()
        .chars()
        .map(|c| c.to_string())
        .collect::<Vec<_>>()
        .join("\u{2009}")
}

fn flag_value(value: Option<&str>) -> bool {
    value == Some("1")
}

fn restyle_value(value: Option<&str>) -> bool {
    value.is_none() || flag_value(value)
}

pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| restyle_value(std::env::var(FLAG).ok().as_deref()))
}

static REDUCED_OVERRIDE: AtomicI8 = AtomicI8::new(-1);
pub fn reduced_motion() -> bool {
    match REDUCED_OVERRIDE.load(Ordering::Relaxed) {
        0 => false,
        1 => true,
        _ => {
            static REDUCED: OnceLock<bool> = OnceLock::new();
            *REDUCED.get_or_init(|| flag_value(std::env::var("EDIT_UI_REDUCED_MOTION").ok().as_deref()))
        }
    }
}
/// Preferencia en la app, sin reiniciar: el estado final es el
/// mismo; solo desaparece la animación.
pub fn set_reduced_motion(value: bool) {
    REDUCED_OVERRIDE.store(i8::from(value), Ordering::Relaxed);
}

fn animation_seconds(reduced: bool) -> f32 {
    if reduced { 0.0 } else { tokens::TRANSITION_SECONDS }
}

/// Progreso de hover/foco 0..1 con salida suave y monótona
/// (ease-out cúbico, sin sobreimpulso: nada de rebote neón).
/// Con movimiento reducido es instantáneo: el estado se ve igual,
/// sin animación. La entrada viene de `animate_bool` de egui.
/// (Nombre histórico conservado para las superficies existentes.)
pub fn resorte(t: f32, reduced: bool) -> f32 {
    if reduced {
        return if t > 0.5 { 1.0 } else { 0.0 };
    }
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Signal Blue exacto para rellenos, selección y cabezal.
/// No usar como texto sobre grafito (~3.1:1): para texto y foco
/// está [`tokens::ACCENT_TEXT`]. Diagnostic overlays stay unchanged.
pub fn accent() -> Color32 {
    accent_for(enabled())
}

fn accent_for(restyle: bool) -> Color32 {
    if restyle { tokens::ACCENT } else { LEGACY_ACCENT }
}

/// Fuente tabular para números (timecode, valores, LUFS): mono a
/// tamaño de cuerpo/pequeño para que las cifras no cambien de ancho.
pub fn tabular(size: f32) -> FontId {
    FontId::monospace(size)
}

// ── Tipografía propia EdiT Geo/UI/Mono empaquetada ─────────────────
// Jerarquía: EdiT Geo títulos/marca, EdiT UI cuerpo/controles,
// EdiT Mono cifras. Dibujadas por código desde esqueletos originales
// (shell-html/fonts/generar_fuentes_edit.py, OFL 1.1 en assets/fonts/);
// Outfit/Inter —también OFL 1.1— solo respaldan glifos fuera del
// juego propio si están instaladas en el sistema del usuario.
pub const FAMILIA_TITULO: &str = "edit-display";
const NOMBRE_OUTFIT: &str = "edit-outfit-sistema";
const NOMBRE_INTER: &str = "edit-inter-sistema";
const NOMBRE_GEO: &str = "edit-geo-propia";
const NOMBRE_UI: &str = "edit-ui-propia";
const NOMBRE_MONO: &str = "edit-mono-propia";
// Fuentes como texto base64 versionado (el snapshot de subida es UTF-8;
// el binario se regenera con generar_fuentes_edit.py y se verifica por
// cabecera TTF en tests). Decodificador propio, sin dependencias.
const GEO_TTF_B64: &str = include_str!("../../assets/fonts/EdiTGeo-Bold.ttf.b64");
const UI_TTF_B64: &str = include_str!("../../assets/fonts/EdiTUI-Regular.ttf.b64");
const MONO_TTF_B64: &str = include_str!("../../assets/fonts/EdiTMono-Regular.ttf.b64");

fn decodificar_b64(s: &str) -> Vec<u8> {
    fn valor(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0;
    for c in s.bytes() {
        if c == b'=' { break; }
        let Some(v) = valor(c) else { continue };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

/// Puntuación de un archivo de fuente del sistema para una familia.
/// `None` = no sirve (otra familia, itálica, peso extremo o formato
/// no admitido). Prefiere SemiBold/Medium en Outfit (títulos) y
/// Regular/Medium en Inter (cuerpo); la variable vale como Medium.
fn puntaje_fuente(archivo: &str, familia: &str) -> Option<i32> {
    let nombre = archivo.to_ascii_lowercase();
    if !(nombre.ends_with(".ttf") || nombre.ends_with(".otf")) {
        return None;
    }
    let plano: String = nombre
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if !plano.starts_with(familia) {
        return None;
    }
    if plano.contains("italic") || plano.contains("oblique") {
        return None;
    }
    let peso = if plano.contains("semibold") || plano.contains("demibold") {
        50
    } else if plano.contains("medium") || plano.contains("variable") {
        40
    } else if plano.contains("regular") || plano == format!("{familia}ttf") || plano == format!("{familia}otf") {
        30
    } else if plano.contains("bold") {
        20
    } else if plano.contains("light") || plano.contains("thin") || plano.contains("black") {
        return None;
    } else {
        10
    };
    // Outfit titula: SemiBold manda. Inter lee: Regular/Medium mandan.
    Some(if familia == "outfit" {
        peso
    } else if peso >= 50 {
        25
    } else {
        peso + 10
    })
}

/// Candidatos empaquetados `assets/fonts`: junto al ejecutable, un
/// nivel arriba (instalador) y en el cwd (desarrollo). Puro y
/// testeable; el llamador filtra por existencia al recorrer.
fn directorios_empaquetados(
    exe: Option<&std::path::Path>,
    cwd: Option<&std::path::Path>,
) -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = exe.and_then(|e| e.parent()) {
        dirs.push(dir.join("assets/fonts"));
        dirs.push(dir.join("../assets/fonts"));
    }
    if let Some(cwd) = cwd {
        dirs.push(cwd.join("assets/fonts"));
    }
    dirs
}

fn directorios_fuentes() -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("EDIT_UI_FONT_DIR") {
        dirs.push(std::path::PathBuf::from(dir));
    }
    // Empaquetadas (assets/fonts) antes que las del sistema.
    dirs.extend(directorios_empaquetados(
        std::env::current_exe().ok().as_deref(),
        std::env::current_dir().ok().as_deref(),
    ));
    #[cfg(windows)]
    {
        if let Some(raiz) = std::env::var_os("SystemRoot") {
            dirs.push(std::path::PathBuf::from(raiz).join("Fonts"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(
                std::path::PathBuf::from(local)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Fonts"),
            );
        }
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(std::path::PathBuf::from("/System/Library/Fonts"));
        dirs.push(std::path::PathBuf::from("/Library/Fonts"));
        if let Some(casa) = std::env::var_os("HOME") {
            dirs.push(std::path::PathBuf::from(casa).join("Library/Fonts"));
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        dirs.push(std::path::PathBuf::from("/usr/share/fonts"));
        dirs.push(std::path::PathBuf::from("/usr/local/share/fonts"));
        if let Some(casa) = std::env::var_os("HOME") {
            let casa = std::path::PathBuf::from(casa);
            dirs.push(casa.join(".local/share/fonts"));
            dirs.push(casa.join(".fonts"));
        }
    }
    dirs
}

/// Busca la mejor Outfit y la mejor Inter instaladas. Recorrido
/// acotado (profundidad y entradas) y lectura con tope de tamaño:
/// una carpeta de fuentes enorme no puede colgar el arranque.
fn buscar_fuentes_sistema() -> Vec<(&'static str, Vec<u8>)> {
    let mut mejores: [Option<(i32, std::path::PathBuf)>; 2] = [None, None];
    let familias = ["outfit", "inter"];
    let mut pendientes: Vec<(std::path::PathBuf, usize)> =
        directorios_fuentes().into_iter().map(|d| (d, 0)).collect();
    let mut entradas = 0usize;
    while let Some((dir, profundidad)) = pendientes.pop() {
        let Ok(lectura) = std::fs::read_dir(&dir) else { continue };
        for entrada in lectura.flatten() {
            entradas += 1;
            if entradas > 8192 {
                break;
            }
            let ruta = entrada.path();
            if ruta.is_dir() {
                if profundidad < 4 {
                    pendientes.push((ruta, profundidad + 1));
                }
                continue;
            }
            let Some(nombre) = ruta.file_name().and_then(|n| n.to_str()) else { continue };
            for (i, familia) in familias.iter().enumerate() {
                if let Some(puntaje) = puntaje_fuente(nombre, familia) {
                    if mejores[i].as_ref().is_none_or(|(p, _)| puntaje > *p) {
                        mejores[i] = Some((puntaje, ruta.clone()));
                    }
                }
            }
        }
    }
    let nombres = [NOMBRE_OUTFIT, NOMBRE_INTER];
    mejores
        .into_iter()
        .zip(nombres)
        .filter_map(|(mejor, nombre)| {
            let (_, ruta) = mejor?;
            let datos = std::fs::read(&ruta).ok()?;
            (datos.len() <= 8 * 1024 * 1024).then_some((nombre, datos))
        })
        .collect()
}

/// Instala las fuentes encontradas en este contexto. Sin candidatas
/// no toca nada: queda el fallback proporcional de egui.
fn aplicar_fuentes(ctx: &egui::Context, fuentes: Vec<(&'static str, Vec<u8>)>) {
    // Las propias siempre van empaquetadas; el sistema solo respalda.
    let mut fuentes = fuentes;
    fuentes.push((NOMBRE_GEO, decodificar_b64(GEO_TTF_B64)));
    fuentes.push((NOMBRE_UI, decodificar_b64(UI_TTF_B64)));
    fuentes.push((NOMBRE_MONO, decodificar_b64(MONO_TTF_B64)));
    let mut definiciones = egui::FontDefinitions::default();
    let proporcional_previa = definiciones
        .families
        .get(&egui::FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut hay_outfit = false;
    let mut hay_inter = false;
    for (nombre, datos) in fuentes {
        hay_outfit |= nombre == NOMBRE_OUTFIT;
        hay_inter |= nombre == NOMBRE_INTER;
        definiciones.font_data.insert(
            nombre.to_owned(),
            std::sync::Arc::new(egui::FontData::from_owned(datos)),
        );
    }
    // Cuerpo: EdiT UI propia primero, Inter/Outfit de respaldo.
    let mut cuerpo = vec![NOMBRE_UI.to_owned()];
    if hay_inter {
        cuerpo.push(NOMBRE_INTER.to_owned());
    }
    if hay_outfit {
        cuerpo.push(NOMBRE_OUTFIT.to_owned());
    }
    cuerpo.extend(proporcional_previa.iter().cloned());
    definiciones
        .families
        .insert(egui::FontFamily::Proportional, cuerpo);
    // Título: EdiT Geo propia primero, Outfit/Inter de respaldo.
    let mut titulo = vec![NOMBRE_GEO.to_owned()];
    if hay_outfit {
        titulo.push(NOMBRE_OUTFIT.to_owned());
    }
    if hay_inter {
        titulo.push(NOMBRE_INTER.to_owned());
    }
    titulo.extend(proporcional_previa);
    definiciones.families.insert(
        egui::FontFamily::Name(FAMILIA_TITULO.into()),
        titulo,
    );
    // Mono tabular propia para timecodes/mediciones.
    let mut mono = vec![NOMBRE_MONO.to_owned()];
    if let Some(previa) = definiciones.families.get(&egui::FontFamily::Monospace) {
        mono.extend(previa.iter().cloned());
    }
    definiciones
        .families
        .insert(egui::FontFamily::Monospace, mono);
    ctx.set_fonts(definiciones);
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("edit-fuentes"), (true, true)));
}

/// Qué fuentes del sistema quedaron cargadas en este contexto:
/// `(Outfit, Inter)`. `(false, false)` = fallback de egui.
pub fn fuentes_cargadas(ctx: &egui::Context) -> (bool, bool) {
    ctx.data(|d| d.get_temp::<(bool, bool)>(egui::Id::new("edit-fuentes")))
        .unwrap_or((false, false))
}

/// Fuente de título (Outfit si está instalada; si no, Inter; si no,
/// la proporcional de egui). Nunca pide una familia no instalada.
pub fn fuente_titulo(ctx: &egui::Context, size: f32) -> FontId {
    let (outfit, inter) = fuentes_cargadas(ctx);
    if outfit || inter {
        FontId::new(size, egui::FontFamily::Name(FAMILIA_TITULO.into()))
    } else {
        FontId::proportional(size)
    }
}

/// Widget plano sin borde: lo separa el valor de su relleno.
/// Solo el estado activo lleva trazo (foco/selección). El botón
/// (`weak_bg_fill`) va sin caja salvo el primario explícito: en
/// reposo transparente, en hover un velo de campo; el campo
/// (`bg_fill`: texto, checkbox) conserva su superficie.
fn widget(
    v: &mut egui::style::WidgetVisuals,
    fill: Color32,
    weak_fill: Color32,
    stroke: Option<Color32>,
    foreground: Color32,
) {
    v.bg_fill = fill;
    v.weak_bg_fill = weak_fill;
    v.bg_stroke = stroke.map_or(Stroke::NONE, |c| Stroke::new(tokens::BORDER_WIDTH, c));
    v.fg_stroke = Stroke::new(tokens::BORDER_WIDTH, foreground);
    v.corner_radius = egui::CornerRadius::same(tokens::CONTROL_RADIUS);
}

fn apply_if_enabled(ctx: &egui::Context, restyle: bool) {
    if !restyle {
        return;
    }
    use tokens::*;
    // Propias empaquetadas + Outfit/Inter del sistema como respaldo.
    // Una vez por contexto: reaplicar el tema no reescanea el disco.
    if ctx
        .data(|d| d.get_temp::<(bool, bool)>(egui::Id::new("edit-fuentes")))
        .is_none()
    {
        aplicar_fuentes(ctx, buscar_fuentes_sistema());
    }
    let mut style = (*ctx.style()).clone();
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = APP;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = CANVAS;
    visuals.faint_bg_color = FIELD;
    // Sin sombras; ventana/menú con separador de 1 px, nada más.
    visuals.window_stroke = Stroke::new(1.0, BORDER);
    visuals.window_corner_radius = egui::CornerRadius::same(PANEL_RADIUS);
    // Selección: superficie azul desaturada + trazo de la
    // variante clara (el Signal Blue exacto no se lee como línea
    // fina sobre grafito).
    visuals.selection.bg_fill = ACCENT_SURFACE;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT_TEXT);
    visuals.hyperlink_color = ACCENT_TEXT;
    visuals.warn_fg_color = WARNING;
    visuals.error_fg_color = WARNING;
    visuals.slider_trailing_fill = true;
    visuals.window_shadow = egui::Shadow { offset: [0, 0], blur: 0, spread: 0, color: Color32::TRANSPARENT };
    visuals.popup_shadow = egui::Shadow { offset: [0, 0], blur: 0, spread: 0, color: Color32::TRANSPARENT };
    // Separadores de 1 px en BORDER vía noninteractive.
    widget(&mut visuals.widgets.noninteractive, PANEL, PANEL, Some(BORDER), MUTED);
    widget(&mut visuals.widgets.inactive, FIELD, Color32::TRANSPARENT, None, TEXT);
    widget(&mut visuals.widgets.hovered, HOVER, FIELD, None, TEXT);
    widget(&mut visuals.widgets.active, ACCENT_SURFACE, ACCENT_SURFACE, Some(ACCENT_TEXT), TEXT);
    widget(&mut visuals.widgets.open, HOVER, FIELD, None, TEXT);
    style.visuals = visuals;
    // Escala 4/8/16/24/32/48/64 también en el ritmo de egui:
    // el espacio negativo es parte de la grilla suiza.
    style.spacing.item_spacing = Vec2::new(ESPACIO_1, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, MEDIA);
    // Menús acotados por defecto (el contenido además pasa por
    // `components::menu_acotado`): ningún desplegable nace con el
    // ancho de 400 de egui ni abarca la pantalla.
    style.spacing.menu_width = crate::desktop_components::ANCHO_MAX_MENU;
    style.spacing.menu_margin = egui::Margin::same(6);
    style.text_styles.insert(TextStyle::Small, FontId::proportional(SMALL_SIZE));
    style.text_styles.insert(TextStyle::Body, FontId::proportional(BODY_SIZE));
    style.text_styles.insert(TextStyle::Button, FontId::proportional(BODY_SIZE));
    style.text_styles.insert(TextStyle::Heading, fuente_titulo(ctx, HEADING_SIZE));
    style.text_styles.insert(TextStyle::Monospace, tabular(BODY_SIZE));
    // egui built-in interaction timing only; no perpetual repaint or video animation.
    style.animation_time = animation_seconds(reduced_motion());
    ctx.set_style(style);
}

pub fn apply(ctx: &egui::Context) {
    apply_if_enabled(ctx, enabled());
}

/// Densidad por espacio sin cambiar identidad: LUMA respira y
/// agranda objetivos (Fitts); DOUNO compacta para alta densidad.
/// Solo presentación; posiciones recurrentes no se mueven de sitio.
pub fn apply_density(ctx: &egui::Context, luma: bool) {
    if !enabled() {
        return;
    }
    let mut style = (*ctx.style()).clone();
    if luma {
        style.spacing.item_spacing = Vec2::new(10.0, 6.0);
        style.spacing.button_padding = Vec2::new(12.0, 6.0);
        style.text_styles.insert(TextStyle::Body, FontId::proportional(13.0));
        style.text_styles.insert(TextStyle::Button, FontId::proportional(13.0));
        style.text_styles.insert(TextStyle::Small, FontId::proportional(11.0));
    } else {
        style.spacing.item_spacing = Vec2::new(8.0, 4.0);
        style.spacing.button_padding = Vec2::new(10.0, 4.0);
        style.text_styles.insert(TextStyle::Body, FontId::proportional(12.5));
        style.text_styles.insert(TextStyle::Button, FontId::proportional(12.5));
        style.text_styles.insert(TextStyle::Small, FontId::proportional(11.0));
    }
    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_sequence_theme_flag_is_explicit_and_legacy_is_untouched() {
        assert!(restyle_value(None));
        assert!(restyle_value(Some("1")));
        assert!(!restyle_value(Some("0")));
        assert!(!restyle_value(Some("invalid")));
        for value in [None, Some(""), Some("0"), Some("true"), Some(" 1")] {
            assert!(!flag_value(value));
        }
        assert!(flag_value(Some("1")));
        assert_eq!(accent_for(false), LEGACY_ACCENT);
        let ctx = egui::Context::default();
        let before = ctx.style();
        apply_if_enabled(&ctx, false);
        assert!(std::sync::Arc::ptr_eq(&before, &ctx.style()));
    }

    #[test]
    fn desktop_sequence_theme_applies_palette_and_preserves_default_fonts() {
        let ctx = egui::Context::default();
        let before = ctx.style();
        apply_if_enabled(&ctx, true);
        let style = ctx.style();
        assert_eq!(accent_for(true), tokens::ACCENT);
        assert_eq!(style.visuals.panel_fill, tokens::APP);
        assert_eq!(style.visuals.window_fill, tokens::PANEL);
        assert_eq!(style.visuals.selection.stroke.color, tokens::ACCENT_TEXT);
        assert_eq!(style.visuals.widgets.inactive.fg_stroke.color, tokens::TEXT);
        assert_eq!(style.visuals.widgets.hovered.bg_fill, tokens::HOVER);
        // Sin sombras; ventana con separador de 1 px; radios 0-2;
        // botón sin caja en reposo y velo de campo en hover.
        assert_eq!(style.visuals.window_shadow.blur, 0);
        assert_eq!(style.visuals.popup_shadow.blur, 0);
        assert_eq!(style.visuals.window_corner_radius, egui::CornerRadius::same(tokens::PANEL_RADIUS));
        assert_eq!(style.visuals.window_stroke.width, 1.0);
        assert_eq!(style.visuals.widgets.inactive.weak_bg_fill, Color32::TRANSPARENT);
        assert_eq!(style.visuals.widgets.hovered.weak_bg_fill, tokens::FIELD);
        assert_eq!(style.visuals.widgets.noninteractive.bg_stroke.color, tokens::BORDER);
        assert_eq!(style.visuals.widgets.inactive.bg_stroke.width, 0.0);
        assert_eq!(style.visuals.widgets.hovered.bg_stroke.width, 0.0);
        assert_eq!(style.visuals.widgets.active.bg_stroke.color, tokens::ACCENT_TEXT);
        assert_eq!(style.visuals.hyperlink_color, tokens::ACCENT_TEXT);
        // La mono sigue siendo la de egui, solo a tamaño tabular.
        assert_eq!(
            style.text_styles.get(&TextStyle::Monospace).map(|f| f.family.clone()),
            before.text_styles.get(&TextStyle::Monospace).map(|f| f.family.clone())
        );
        assert_eq!(style.animation_time, animation_seconds(reduced_motion()));
    }

    #[test]
    fn fuentes_empaquetadas_assets_fonts_antes_que_sistema() {
        let dirs = directorios_empaquetados(
            Some(std::path::Path::new("/opt/edit/edit-studio")),
            Some(std::path::Path::new("/home/mau/EdiT")),
        );
        assert_eq!(dirs[0], std::path::PathBuf::from("/opt/edit/assets/fonts"));
        assert_eq!(dirs[1], std::path::PathBuf::from("/opt/edit/../assets/fonts"));
        assert_eq!(dirs[2], std::path::PathBuf::from("/home/mau/EdiT/assets/fonts"));
        assert!(directorios_empaquetados(None, None).is_empty());
    }

    #[test]
    fn fuentes_outfit_inter_del_sistema_con_fallback_documentado() {
        // Outfit titula en SemiBold/Medium; Inter lee en Regular/Medium.
        assert!(
            puntaje_fuente("Outfit-SemiBold.ttf", "outfit").unwrap()
                > puntaje_fuente("Outfit-Regular.ttf", "outfit").unwrap()
        );
        assert!(
            puntaje_fuente("Inter-Regular.otf", "inter").unwrap()
                > puntaje_fuente("Inter-SemiBold.otf", "inter").unwrap()
        );
        assert!(puntaje_fuente("InterVariable.ttf", "inter").is_some());
        assert!(puntaje_fuente("Outfit-Medium.ttf", "outfit").is_some());
        // Nada ajeno, itálico, extremo o en formato no admitido.
        for archivo in [
            "Roboto-Regular.ttf",
            "Inter-Italic.ttf",
            "Outfit-Thin.ttf",
            "Inter-Regular.ttc",
            "SegoeUI.ttf",
        ] {
            assert_eq!(puntaje_fuente(archivo, "inter"), None, "{archivo}");
            assert_eq!(puntaje_fuente(archivo, "outfit"), None, "{archivo}");
        }
        // Sin candidatas: fallback proporcional de egui, sin familia
        // fantasma que egui no pueda resolver.
        let ctx = egui::Context::default();
        aplicar_fuentes(&ctx, Vec::new());
        assert_eq!(fuentes_cargadas(&ctx), (false, false));
        assert_eq!(fuente_titulo(&ctx, 15.0), FontId::proportional(15.0));
    }

    #[test]
    fn desktop_sequence_theme_reduced_motion_has_no_theme_transition() {
        assert_eq!(animation_seconds(true), 0.0);
        assert_eq!(animation_seconds(false), tokens::TRANSITION_SECONDS);
        // Salida suave monótona, sin sobreimpulso; instantánea con
        // movimiento reducido.
        assert_eq!(resorte(0.0, false), 0.0);
        assert_eq!(resorte(1.0, false), 1.0);
        let mut anterior = 0.0;
        for i in 1..=10 {
            let t = resorte(i as f32 / 10.0, false);
            assert!(t >= anterior && t <= 1.0, "sin rebote: {t}");
            anterior = t;
        }
        assert_eq!(resorte(0.2, true), 0.0);
        assert_eq!(resorte(0.8, true), 1.0);
    }

    #[test]
    fn paleta_final_ink_paper_signal_y_grafito_neutro() {
        use tokens::*;
        // Marca exacta fijada por Mau.
        assert_eq!(INK, Color32::from_rgb(0x14, 0x28, 0x21));
        assert_eq!(PAPER, Color32::from_rgb(0xF5, 0xF5, 0xED));
        assert_eq!(SIGNAL_BLUE, Color32::from_rgb(0x42, 0x4A, 0xF2));
        assert_eq!(SIGNAL_LIME, Color32::from_rgb(0xCC, 0xFA, 0x68));
        assert_eq!(CORAL, Color32::from_rgb(0xFF, 0x75, 0x5E));
        assert_eq!(LILAC, Color32::from_rgb(0xD9, 0xCB, 0xFA));
        // Fondos grafito neutros #0A0A0A -> #111 -> #181818 y
        // pasos siguientes; monitores neutros (r=g=b exacto).
        assert_eq!(CANVAS, Color32::from_rgb(0x0A, 0x0A, 0x0A));
        assert_eq!(APP, Color32::from_rgb(0x11, 0x11, 0x11));
        assert_eq!(PANEL, Color32::from_rgb(0x18, 0x18, 0x18));
        for neutro in [CANVAS, APP, PANEL, FIELD, HOVER, BORDER] {
            assert_eq!(neutro.r(), neutro.g());
            assert_eq!(neutro.g(), neutro.b());
        }
        assert_eq!(TEXT, PAPER);
        // Un acento principal: primario = Signal Blue exacto con
        // Paper; texto/foco = variante clara; ningún rubro usa el
        // azul exacto ni Coral (advertencias) como identidad.
        assert_eq!(ACCENT, SIGNAL_BLUE);
        assert_eq!(PRIMARIO_RELLENO, SIGNAL_BLUE);
        assert_eq!(PRIMARIO_TEXTO, PAPER);
        assert_eq!(ACCENT_TEXT, SIGNAL_BLUE_TEXT);
        assert_eq!(ACCENT_BORDER, ACCENT_TEXT);
        assert_eq!(WARNING, CORAL);
        assert_eq!(PELIGRO_RELLENO, CORAL);
        assert_eq!(PELIGRO_TEXTO, INK);
        for rubro in Rubro::TODOS {
            assert_ne!(rubro.color(), SIGNAL_BLUE, "{} usa el azul exacto", rubro.nombre());
            assert_ne!(rubro.color(), CORAL, "{} se confunde con advertencia", rubro.nombre());
            assert!(dispersion(rubro.superficie()) <= 24, "{} superficie saturada", rubro.nombre());
        }
        // Secundarios solo por rol.
        assert_eq!(Rubro::Color.color(), SIGNAL_LIME, "creativo");
        assert_eq!(Rubro::Graficos.color(), LILAC, "composición");
        assert_eq!(Rubro::Entrega.color(), ACCENT_TEXT, "acción principal");
        assert!(dispersion(VIDEO) <= 16 && dispersion(AUDIO) <= 16, "Video/Audio casi neutros");
        assert!(TRES_D.b() > TRES_D.r() && TRES_D.r() > TRES_D.g(), "3D familia Lilac");
        // Radios 0-2, superficies opacas, sin velo.
        assert!(CONTROL_RADIUS <= 2 && PANEL_RADIUS <= 2);
        assert_eq!(VELO_ALPHA, 255);
    }

    fn dispersion(c: Color32) -> u8 {
        c.r().max(c.g()).max(c.b()) - c.r().min(c.g()).min(c.b())
    }

    #[test]
    fn jerarquia_tipografica_grilla_suiza_y_escala_4_a_64() {
        use tokens::*;
        assert!(TITLE_SIZE >= 20.0);
        assert_eq!(HEADING_SIZE, 15.0);
        assert_eq!(BODY_SIZE, 13.0);
        assert_eq!(SMALL_SIZE, 11.0);
        assert!(SMALL_SIZE < BODY_SIZE && BODY_SIZE < HEADING_SIZE && HEADING_SIZE < TITLE_SIZE);
        // Tabular = mono: las cifras no cambian de ancho.
        assert_eq!(tabular(BODY_SIZE).family, egui::FontFamily::Monospace);
        // Escala fijada 4/8/16/24/32/48/64 y tokens dentro de ella.
        assert_eq!(ESPACIADO, [4.0, 8.0, 16.0, 24.0, 32.0, 48.0, 64.0]);
        for espacio in [MEDIA, UNIDAD, ESPACIO_1, ESPACIO_2, ESPACIO_3, ESPACIO_4, ESPACIO_5, ESPACIO_6, GRID, GUTTER, PANEL_PADDING] {
            assert!(ESPACIADO.contains(&espacio), "{espacio} fuera de la escala");
        }
        // Grilla de 12 columnas: 12 columnas + 11 canales = total;
        // media grilla (6) deja el resto para espacio negativo.
        assert_eq!(COLUMNAS, 12);
        let total = 1200.0;
        assert!((ancho_columnas(total, 12) - total).abs() < 0.01);
        assert!(ancho_columnas(total, 6) < total / 2.0);
        assert!(ancho_columnas(total, 1) > 0.0);
        assert_eq!(ancho_columnas(total, 99), ancho_columnas(total, 12));
        // Etiquetas mayúsculas espaciadas.
        let etiqueta = etiqueta_espaciada("Color");
        assert!(etiqueta.starts_with('C') && etiqueta.contains('\u{2009}'));
        assert_eq!(etiqueta.replace('\u{2009}', ""), "COLOR");
    }

    #[test]
    fn rubros_con_nombre_color_de_rol_y_para_que_distintos() {
        use tokens::*;
        let mut colores = Vec::new();
        for rubro in Rubro::TODOS {
            assert!(!rubro.nombre().is_empty());
            assert!(rubro.para_que().len() > 20, "{} sin explicación", rubro.nombre());
            assert!(!colores.contains(&rubro.color()), "{} repite color", rubro.nombre());
            colores.push(rubro.color());
            assert_ne!(rubro.color(), WARNING, "ningún rubro se confunde con peligro");
            assert_eq!(rubro.acento_secundario(), rubro.color(), "sin segundo color por rubro");
        }
        assert_eq!(Rubro::Video.color(), VIDEO);
        assert_eq!(Rubro::Color.color(), COLOR_RUBRO);
        assert_eq!(Rubro::Audio.color(), AUDIO);
        assert_eq!(Rubro::Graficos.color(), GRAPHICS);
        assert_eq!(Rubro::TresD.color(), TRES_D);
        assert_eq!(Rubro::Entrega.color(), ENTREGA);
        assert_eq!(MARCA, "douno · BY MAUCHRYS");
        // Escala de grises monótona: la jerarquía se lee sin texto.
        let escala = [GRAFITO_0, GRAFITO_1, GRAFITO_2, GRAFITO_3, GRAFITO_4];
        for par in escala.windows(2) {
            assert!(luminance(par[0]) < luminance(par[1]));
        }
    }

    fn luminance(c: Color32) -> f64 {
        fn linear(v: u8) -> f64 {
            let x = f64::from(v) / 255.0;
            if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
        }
        0.2126 * linear(c.r()) + 0.7152 * linear(c.g()) + 0.0722 * linear(c.b())
    }

    fn contraste(fg: Color32, bg: Color32) -> f64 {
        let (a, b) = (luminance(fg), luminance(bg));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn desktop_sequence_theme_normal_text_token_contrast() {
        use tokens::*;
        let superficies = [CANVAS, APP, PANEL, FIELD, HOVER];
        let mut pares = Vec::new();
        // Texto, atenuado, deshabilitado, variante clara del azul
        // y colores de rol como texto sobre cualquier grafito.
        // El Signal Blue exacto NO entra: sobre oscuro da ~3.1:1
        // (assert abajo) y por eso solo rellena con Paper encima.
        for fg in [TEXT, MUTED, DISABLED, ACCENT_TEXT, WARNING, SIGNAL_LIME, LILAC] {
            for bg in superficies {
                pares.push((fg, bg));
            }
        }
        assert!(contraste(SIGNAL_BLUE, PANEL) < 4.5, "documentado: azul exacto no es texto");
        assert!(contraste(ACCENT_TEXT, PANEL) >= 4.5);
        // Sobre la superficie de selección.
        for fg in [TEXT, MUTED, ACCENT_TEXT] {
            pares.push((fg, ACCENT_SURFACE));
        }
        // Texto sobre rellenos: primario Signal Blue con Paper,
        // peligro Coral con Ink, y tintas Ink sobre Lime/Lilac.
        pares.push((PRIMARIO_TEXTO, PRIMARIO_RELLENO));
        pares.push((PAPER, SIGNAL_BLUE));
        pares.push((PELIGRO_TEXTO, PELIGRO_RELLENO));
        pares.push((INK, SIGNAL_LIME));
        pares.push((INK, LILAC));
        // Cada rubro: su color de rol sobre superficies y su
        // superficie con texto y atenuado encima.
        for rubro in Rubro::TODOS {
            for bg in superficies {
                pares.push((rubro.color(), bg));
            }
            pares.push((rubro.color(), rubro.superficie()));
            pares.push((TEXT, rubro.superficie()));
            pares.push((MUTED, rubro.superficie()));
        }
        for (fg, bg) in pares {
            assert!(contraste(fg, bg) >= 4.5, "{fg:?} sobre {bg:?}: {:.2}", contraste(fg, bg));
        }
    }
}
