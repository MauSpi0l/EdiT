//! Presentation-only geometry and navigation for Sequence Studio.
use eframe::egui::{self, Align, Ui};
use crate::desktop_ui;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination { Library, Inspector, Audio, Delivery }

#[derive(Clone, Copy, Debug)]
struct Widths { left: f32, right: f32, left_max: f32, right_max: f32 }

fn widths(w: f32) -> Widths {
    let side_budget = (w - 400.0).max(340.0);
    let left_max = (w * 0.28).min(side_budget * 0.48).max(160.0);
    let right_max = (w * 0.37).min(side_budget * 0.52).max(180.0);
    Widths {
        left: (w * 0.23).clamp(160.0, left_max),
        right: (w * 0.32).clamp(180.0, right_max),
        left_max,
        right_max,
    }
}

pub fn left_panel(ctx: &egui::Context) -> egui::SidePanel {
    let panel = egui::SidePanel::left("v2-project").default_width(255.0).resizable(true);
    if !desktop_ui::enabled() { return panel; }
    let w = widths(ctx.screen_rect().width());
    panel.width_range(160.0..=w.left_max).default_width(w.left)
}

pub fn right_panel(ctx: &egui::Context) -> egui::SidePanel {
    let panel = egui::SidePanel::right("v2-inspector").default_width(245.0).resizable(true);
    if !desktop_ui::enabled() { return panel; }
    let w = widths(ctx.screen_rect().width());
    panel.width_range(180.0..=w.right_max).default_width(w.right)
}

fn monitor_height_for(available: f32, restyle: bool) -> f32 {
    if !restyle { return (available * 0.42).clamp(100.0, 300.0); }
    // Keep room for the existing editing toolbar and timeline; no change to frame math.
    (available * 0.53).clamp(100.0, (available - 176.0).clamp(100.0, 520.0))
}

pub fn monitor_height(available: f32) -> f32 {
    monitor_height_for(available, desktop_ui::enabled())
}

/// Jump to real sections; no fake workspaces or hidden editing handlers.
pub fn navigation(ctx: &egui::Context, enabled: bool, has_project: bool) -> Option<Destination> {
    if !desktop_ui::enabled() { return None; }
    let mut target = None;
    egui::TopBottomPanel::top("v2-quick-navigation").show(ctx, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.small("Ir a");
            for (destination, text, available) in [
                (Destination::Library, "Proyecto", true),
                (Destination::Inspector, "Inspector", has_project),
                (Destination::Audio, "Audio", has_project),
                (Destination::Delivery, "Entrega", has_project),
            ] {
                if crate::desktop_components::action(ui, enabled && available, text, false).clicked() {
                    target = Some(destination);
                }
            }
        });
    });
    target
}

pub fn jump(ui: &mut Ui, target: Option<Destination>, section: Destination) {
    if target == Some(section) { ui.scroll_to_cursor(Some(Align::Min)); }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_sequence_shell_reserves_center_and_legacy_monitor() {
        for width in [900.0, 1280.0, 1920.0, 3840.0] {
            let w = widths(width);
            assert!(w.left >= 160.0 && w.right >= 180.0);
            assert!(w.left <= w.left_max && w.right <= w.right_max);
            assert!(width - w.left_max - w.right_max >= 399.9);
        }
        assert_eq!(monitor_height_for(500.0, false), 210.0);
        for h in [276.0, 500.0, 800.0, 1200.0] {
            assert!(h - monitor_height_for(h, true) >= 175.9);
        }
    }
}
