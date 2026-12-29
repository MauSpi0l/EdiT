//! Presentation-only theme for the native Studio. No media or journal state.
use eframe::egui::{self, Color32, FontId, Stroke, TextStyle, Vec2};
use std::sync::OnceLock;

pub const FLAG: &str = "EDIT_UI_RESTYLE";
const LEGACY_ACCENT: Color32 = Color32::from_rgb(166, 160, 244);

/// Paleta semántica única de la casa: grafito (superficies) + iris
/// (acento, el mismo 166,160,244 histórico del editor y de la plantilla
/// motion «Iris») bajo la marca douno · BY MAUCHRYS. Las superficies
/// nuevas consumen estos tokens; nada de colores sueltos por panel.
#[allow(dead_code)]
pub mod tokens {
    use eframe::egui::Color32;
    pub const MARCA: &str = "douno · BY MAUCHRYS";
    // Grafito: escala de superficies de más profunda a más cercana.
    pub const GRAFITO_0: Color32 = Color32::from_rgb(9, 11, 15);
    pub const GRAFITO_1: Color32 = Color32::from_rgb(13, 15, 20);
    pub const GRAFITO_2: Color32 = Color32::from_rgb(20, 23, 29);
    pub const GRAFITO_3: Color32 = Color32::from_rgb(26, 30, 38);
    pub const GRAFITO_4: Color32 = Color32::from_rgb(32, 37, 48);
    pub const GRAFITO_BORDE: Color32 = Color32::from_rgb(38, 43, 52);
    // Iris: acento único (selección, foco, curvas, gráficos).
    pub const IRIS: Color32 = Color32::from_rgb(166, 160, 244);
    pub const IRIS_SUPERFICIE: Color32 = Color32::from_rgb(44, 42, 72);
    pub const IRIS_BORDE: Color32 = Color32::from_rgb(110, 104, 180);
    pub const CANVAS: Color32 = GRAFITO_0;
    pub const APP: Color32 = GRAFITO_1;
    pub const PANEL: Color32 = GRAFITO_2;
    pub const FIELD: Color32 = GRAFITO_3;
    pub const HOVER: Color32 = GRAFITO_4;
    pub const BORDER: Color32 = GRAFITO_BORDE;
    pub const TEXT: Color32 = Color32::from_rgb(230, 232, 236);
    pub const MUTED: Color32 = Color32::from_rgb(139, 147, 161);
    pub const DISABLED: Color32 = Color32::from_rgb(90, 97, 112);
    pub const ACCENT: Color32 = IRIS;
    pub const ACCENT_SURFACE: Color32 = IRIS_SUPERFICIE;
    pub const ACCENT_BORDER: Color32 = IRIS_BORDE;
    pub const GRAPHICS: Color32 = IRIS;
    pub const TITLE: Color32 = IRIS;
    pub const DIALOGUE: Color32 = Color32::from_rgb(47, 143, 78);
    pub const AMBIENCE: Color32 = Color32::from_rgb(44, 122, 123);
    pub const VIDEO: Color32 = Color32::from_rgb(46, 111, 216);
    pub const WARNING: Color32 = Color32::from_rgb(255, 92, 92);
    pub const GRID: f32 = 4.0;
    pub const GUTTER: f32 = 8.0;
    pub const PANEL_PADDING: f32 = 12.0;
    pub const PANEL_RADIUS: u8 = 10;
    pub const CONTROL_RADIUS: u8 = 6;
    pub const BORDER_WIDTH: f32 = 1.0;
    pub const BODY_SIZE: f32 = 13.0;
    pub const SMALL_SIZE: f32 = 11.0;
    pub const HEADING_SIZE: f32 = 15.0;
    pub const TIMECODE_SIZE: f32 = 24.0;
    pub const TRANSITION_SECONDS: f32 = 0.14;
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

pub fn reduced_motion() -> bool {
    static REDUCED: OnceLock<bool> = OnceLock::new();
    *REDUCED.get_or_init(|| flag_value(std::env::var("EDIT_UI_REDUCED_MOTION").ok().as_deref()))
}

fn animation_seconds(reduced: bool) -> f32 {
    if reduced { 0.0 } else { tokens::TRANSITION_SECONDS }
}

fn accent_for(restyle: bool) -> Color32 {
    if restyle { tokens::ACCENT } else { LEGACY_ACCENT }
}

/// Used only for interface selection and headers; diagnostic overlays stay unchanged.
pub fn accent() -> Color32 {
    accent_for(enabled())
}

fn widget(
    v: &mut egui::style::WidgetVisuals,
    fill: Color32,
    border: Color32,
    foreground: Color32,
) {
    v.bg_fill = fill;
    v.weak_bg_fill = fill;
    v.bg_stroke = Stroke::new(tokens::BORDER_WIDTH, border);
    v.fg_stroke = Stroke::new(tokens::BORDER_WIDTH, foreground);
    v.corner_radius = egui::CornerRadius::same(tokens::CONTROL_RADIUS);
}

fn apply_if_enabled(ctx: &egui::Context, restyle: bool) {
    if !restyle {
        return;
    }
    use tokens::*;
    let mut style = (*ctx.style()).clone();
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = APP;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = CANVAS;
    visuals.faint_bg_color = FIELD;
    visuals.window_stroke = Stroke::new(BORDER_WIDTH, BORDER);
    visuals.window_corner_radius = egui::CornerRadius::same(PANEL_RADIUS);
    visuals.selection.bg_fill = ACCENT_SURFACE;
    visuals.selection.stroke = Stroke::new(BORDER_WIDTH, ACCENT);
    widget(&mut visuals.widgets.noninteractive, PANEL, BORDER, MUTED);
    widget(&mut visuals.widgets.inactive, FIELD, BORDER, TEXT);
    widget(&mut visuals.widgets.hovered, HOVER, ACCENT_BORDER, TEXT);
    widget(&mut visuals.widgets.active, ACCENT_SURFACE, ACCENT, ACCENT);
    widget(&mut visuals.widgets.open, HOVER, ACCENT_BORDER, TEXT);
    style.visuals = visuals;
    style.spacing.item_spacing = Vec2::new(GUTTER, GRID);
    style.spacing.button_padding = Vec2::new(GUTTER, GRID);
    style.text_styles.insert(TextStyle::Small, FontId::proportional(SMALL_SIZE));
    style.text_styles.insert(TextStyle::Body, FontId::proportional(BODY_SIZE));
    style.text_styles.insert(TextStyle::Button, FontId::proportional(BODY_SIZE));
    style.text_styles.insert(TextStyle::Heading, FontId::proportional(HEADING_SIZE));
    // egui built-in interaction timing only; no perpetual repaint or video animation.
    style.animation_time = animation_seconds(reduced_motion());
    ctx.set_style(style);
}

pub fn apply(ctx: &egui::Context) {
    apply_if_enabled(ctx, enabled());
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
        assert_eq!(style.visuals.selection.stroke.color, tokens::ACCENT);
        assert_eq!(style.visuals.widgets.inactive.fg_stroke.color, tokens::TEXT);
        assert_eq!(style.visuals.widgets.hovered.bg_fill, tokens::HOVER);
        assert_eq!(style.text_styles.get(&TextStyle::Monospace), before.text_styles.get(&TextStyle::Monospace));
        assert_eq!(style.animation_time, animation_seconds(reduced_motion()));
    }

    #[test]
    fn desktop_sequence_theme_reduced_motion_has_no_theme_transition() {
        assert_eq!(animation_seconds(true), 0.0);
        assert_eq!(animation_seconds(false), tokens::TRANSITION_SECONDS);
    }

    #[test]
    fn grafito_iris_jerarquia_y_marca() {
        use tokens::*;
        // Grafito monótono en luminancia: la jerarquía se lee sin texto.
        let escala = [GRAFITO_0, GRAFITO_1, GRAFITO_2, GRAFITO_3, GRAFITO_4];
        for par in escala.windows(2) {
            assert!(luminance(par[0]) < luminance(par[1]));
        }
        // Un solo acento: selección, gráficos y títulos son el mismo iris.
        assert_eq!(ACCENT, IRIS);
        assert_eq!(GRAPHICS, IRIS);
        assert_eq!(TITLE, IRIS);
        assert_eq!(MARCA, "douno · BY MAUCHRYS");
        // Tipografía jerárquica y rejilla de 4 pt.
        assert!(SMALL_SIZE < BODY_SIZE && BODY_SIZE < HEADING_SIZE);
        assert_eq!(GUTTER, 2.0 * GRID);
        assert_eq!(PANEL_PADDING, 3.0 * GRID);
    }

    fn luminance(c: Color32) -> f64 {
        fn linear(v: u8) -> f64 {
            let x = f64::from(v) / 255.0;
            if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
        }
        0.2126 * linear(c.r()) + 0.7152 * linear(c.g()) + 0.0722 * linear(c.b())
    }

    #[test]
    fn desktop_sequence_theme_normal_text_token_contrast() {
        use tokens::*;
        for (fg, bg) in [(TEXT, PANEL), (TEXT, FIELD), (TEXT, HOVER), (MUTED, PANEL), (MUTED, APP), (ACCENT, ACCENT_SURFACE), (IRIS, PANEL), (IRIS, APP), (WARNING, PANEL)] {
            let (a, b) = (luminance(fg), luminance(bg));
            assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
        }
    }
}
