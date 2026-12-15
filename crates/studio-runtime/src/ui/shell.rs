//! Presentation-only geometry and navigation for Sequence Studio.
use eframe::egui::{self};
use crate::desktop_ui;

#[derive(Clone, Copy, Debug)]
struct Widths { left: f32, right: f32, left_max: f32, right_max: f32 }

fn widths(w: f32) -> Widths {
    let side_budget = (w - 400.0).max(340.0);
    let left_max = (w * 0.28).min(side_budget * 0.48).max(160.0);
    let right_max = (w * 0.37).min(side_budget * 0.52).max(180.0);
    Widths {
        left: (w * 0.23).clamp(160.0, left_max),
        right: (w * 0.26).clamp(180.0, right_max),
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

/// Use task-specific IDs so egui keeps each resize gesture in its own space.
pub fn task_panel(id: egui::Id, screen: f32, fraction: f32, left: bool) -> egui::SidePanel {
    let w = widths(screen);
    let (panel, range) = if left {
        (egui::SidePanel::left(id.with("library")), 160.0..=w.left_max)
    } else {
        (egui::SidePanel::right(id.with("inspector")), 180.0..=w.right_max)
    };
    panel.default_width(screen * fraction).width_range(range).resizable(true)
}

fn monitor_height_for(available: f32, restyle: bool) -> f32 {
    if !restyle { return (available * 0.42).clamp(100.0, 300.0); }
    // Keep room for the existing editing toolbar and timeline; no change to frame math.
    (available * 0.53).clamp(100.0, (available - 176.0).clamp(100.0, 520.0))
}

pub fn monitor_height(available: f32) -> f32 {
    monitor_height_for(available, desktop_ui::enabled())
}

/// Compact windows preserve the existing column layout. The caller freezes the
/// mode during a clip drag or graphic gesture so widget geometry is not reparented.
pub fn wide_layout(size: egui::Vec2, restyle: bool) -> bool {
    restyle && size.x >= 1100.0 && size.y >= 620.0
}

fn instrument_widths(width:f32)->(f32,f32){
    let max=(width*0.36).min(width-600.).max(220.);
    ((width*0.25).clamp(220.,max),max)
}

pub fn instruments_panel(width:f32)->egui::SidePanel{
    let (default,max)=instrument_widths(width);
    egui::SidePanel::right("v2-instruments").resizable(true).default_width(default).width_range(220.0..=max)
}

/// Height bounds for the resizable upper row, leaving the lower timeline usable.
pub fn upper_heights(available: f32) -> (f32, f32, f32) {
    let min = 220.0_f32.min((available - 180.0).max(80.0));
    let max = (available - 262.0).max(min);
    ((available * 0.58).clamp(min, max), min, max)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_sequence_instrument_panel_preserves_timeline_width(){
        for width in [1080.,1280.,1920.,3840.] {
            let (d,max)=instrument_widths(width);
            assert!(220.<=d&&d<=max);
            assert!(width-max>=600.);
        }
    }
    #[test]
    fn desktop_sequence_migration_breakpoints_and_upper_bounds() {
        assert!(!wide_layout(egui::vec2(1920.,1080.),false));
        assert!(!wide_layout(egui::vec2(900.,600.),true));
        assert!(!wide_layout(egui::vec2(1280.,619.),true));
        assert!(wide_layout(egui::vec2(1280.,760.),true));
        for h in [440.,600.,850.,1200.] {
            let (d,min,max)=upper_heights(h);
            assert!(min<=d&&d<=max);
            assert!(h-max>=179.9);
        }
    }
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
