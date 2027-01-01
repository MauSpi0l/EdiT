//! Bounded local UI-pass instrumentation and presentation culling.
//! Times cover the Workspace update, not GPU completion, media latency or physical FPS.
use eframe::egui::{self, Color32, Rect, Stroke, Ui};
use crate::desktop_ui::{self, tokens};

const CAPACITY: usize = 120;

#[derive(Default)]
pub struct Samples {
    values: std::collections::VecDeque<u64>,
}

impl Samples {
    pub fn record(&mut self, elapsed: std::time::Duration) {
        if self.values.len() == CAPACITY { self.values.pop_front(); }
        self.values.push_back(elapsed.as_micros().min(u128::from(u64::MAX)) as u64);
    }

    pub(crate) fn summary(&self) -> Option<(usize,u64,u64)> {
        let mut sorted = [0u64; CAPACITY];
        let n = self.values.len();
        if n == 0 { return None; }
        for (dst, src) in sorted.iter_mut().zip(&self.values) { *dst = *src; }
        sorted[..n].sort_unstable();
        Some((n, sorted[(n-1)/2], sorted[(n*95).div_ceil(100)-1]))
    }

    pub fn show(&mut self, ui: &mut Ui) {
        ui.separator();
        ui.label("Actualización de interfaz · CPU / tiempo de pared");
        if let Some((n,p50,p95)) = self.summary() {
            ui.label(format!("{n} pasadas · P50 {:.2} ms · P95 {:.2} ms", p50 as f64/1000., p95 as f64/1000.));
        } else {
            ui.small("Sin muestras todavía");
        }
        ui.small("Incluye el update de Sequence Studio; no mide FPS físicos, tiempo GPU, presentación ni latencia de decodificación.");
        if ui.button("Reiniciar muestras de interfaz").clicked() { self.values.clear(); }
    }
}

/// Conservative horizontal cull, keeping stroke margins and touching edges.
pub fn visible_x(clip: Rect, a: f32, b: f32) -> bool {
    !desktop_ui::enabled() || interval_visible(clip.left(),clip.right(),a,b)
}

fn interval_visible(left: f32, right: f32, a: f32, b: f32) -> bool {
    if ![left,right,a,b].iter().all(|v| v.is_finite()) { return true; }
    a.min(b) <= right+2.0 && a.max(b) >= left-2.0
}

/// Adds semantics and focus decoration to the existing timeline hit target.
pub fn describe_clip(response: &egui::Response, painter: &egui::Painter, label: impl Fn() -> String) {
    if !desktop_ui::enabled() { return; }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label()));
    if response.has_focus() {
        painter.rect_stroke(response.rect, 3., Stroke::new(2.,tokens::ACCENT),egui::StrokeKind::Inside);
    }
}

pub fn ruler_text() -> Color32 {
    if desktop_ui::enabled() { tokens::MUTED } else { Color32::GRAY }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_sequence_quality_metrics_are_bounded_and_quantiles_defined() {
        let mut s=Samples::default();
        assert!(s.summary().is_none());
        for n in 1..=200 { s.record(std::time::Duration::from_micros(n)); }
        assert_eq!(s.summary(),Some((120,140,194)));
        assert_eq!(s.values.len(),120);
    }
    #[test]
    fn desktop_sequence_quality_cull_keeps_edges_and_crossing_ranges() {
        assert!(!interval_visible(100.,200.,0.,97.));
        assert!(interval_visible(100.,200.,0.,98.));
        assert!(interval_visible(100.,200.,50.,250.));
        assert!(interval_visible(100.,200.,202.,202.));
        assert!(!interval_visible(100.,200.,203.,240.));
        assert!(interval_visible(100.,200.,f32::NAN,240.));
    }
}
