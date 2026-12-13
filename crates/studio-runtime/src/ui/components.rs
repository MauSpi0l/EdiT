//! Shared presentation adapters around existing egui widgets and painter geometry.
use crate::desktop_ui::{self, tokens};
use eframe::egui::{self, Color32, RichText, Stroke, Ui};
use std::sync::OnceLock;

fn reduced_motion() -> bool {
    static REDUCED: OnceLock<bool> = OnceLock::new();
    *REDUCED.get_or_init(|| std::env::var("EDIT_UI_REDUCED_MOTION").ok().as_deref() == Some("1"))
}

pub fn heading(ui: &mut Ui, label: &str) -> egui::Response {
    if desktop_ui::enabled() {
        ui.label(RichText::new(label).size(tokens::HEADING_SIZE).strong().color(tokens::TEXT))
    } else {
        ui.heading(label)
    }
}

/// Same button and response as the original. Hover decoration never owns hit testing.
pub fn action(ui: &mut Ui, enabled: bool, label: impl Into<egui::WidgetText>, primary: bool) -> egui::Response {
    let mut button = egui::Button::new(label);
    if desktop_ui::enabled() && primary && enabled && ui.is_enabled() {
        button = button.fill(tokens::ACCENT_SURFACE)
            .stroke(Stroke::new(1.0, tokens::ACCENT_BORDER));
    }
    let response = ui.add_enabled(enabled, button);
    if desktop_ui::enabled() && enabled && ui.is_enabled() {
        let hover = response.hovered();
        let t = if reduced_motion() {
            if hover { 1.0 } else { 0.0 }
        } else {
            ui.ctx().animate_bool_with_time(response.id.with("ui-hover"), hover, tokens::TRANSITION_SECONDS)
        };
        if response.has_focus() || t > 0.0 {
            let opacity = if response.has_focus() { 255 } else { (153.0 * t).round() as u8 };
            let c = Color32::from_rgba_unmultiplied(tokens::ACCENT.r(), tokens::ACCENT.g(), tokens::ACCENT.b(), opacity);
            ui.painter().rect_stroke(response.rect, egui::CornerRadius::same(tokens::CONTROL_RADIUS), Stroke::new(1.0, c), egui::StrokeKind::Inside);
        }
    }
    response
}

pub fn time_readout(ui: &mut Ui, text: String) -> egui::Response {
    if desktop_ui::enabled() {
        ui.label(RichText::new(text).monospace().color(tokens::ACCENT))
    } else { ui.label(text) }
}

fn tint(base: Color32, color: Color32) -> Color32 {
    // 40% semantic color over opaque field; independent of the painter's background.
    let mix = |a: u8, b: u8| ((u16::from(a) * 60 + u16::from(b) * 40 + 50) / 100) as u8;
    Color32::from_rgb(mix(base.r(), color.r()), mix(base.g(), color.g()), mix(base.b(), color.b()))
}

fn clip_palette(restyle: bool, selected: bool, legacy: Color32, role: Color32) -> (Color32, Option<Color32>) {
    if !restyle { return (legacy, None); }
    (tint(tokens::FIELD, role), Some(if selected { tokens::ACCENT } else { role }))
}

pub fn paint_clip(painter: &egui::Painter, rect: egui::Rect, selected: bool, legacy: Color32, role: Color32) {
    let (fill, border) = clip_palette(desktop_ui::enabled(), selected, legacy, role);
    painter.rect_filled(rect, 3.0, fill);
    if let Some(border) = border {
        painter.rect_stroke(rect, 3.0, Stroke::new(if selected { 1.5 } else { 1.0 }, border), egui::StrokeKind::Inside);
    }
}

pub fn playhead() -> Color32 {
    if desktop_ui::enabled() { tokens::ACCENT } else { Color32::from_rgb(227, 185, 117) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_sequence_components_keep_role_and_legacy_paint() {
        let legacy = Color32::from_rgb(90, 101, 144);
        assert_eq!(clip_palette(false, true, legacy, tokens::VIDEO), (legacy, None));
        let (fill, border) = clip_palette(true, false, legacy, tokens::VIDEO);
        assert_eq!(border, Some(tokens::VIDEO));
        assert_eq!(clip_palette(true, true, legacy, tokens::VIDEO), (fill, Some(tokens::ACCENT)));
        assert_ne!(fill, tokens::VIDEO);
        assert_ne!(fill, tokens::FIELD);
    }
}
