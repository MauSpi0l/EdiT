//! Direct manipulation of the existing RGB controls. No secondary color state.
use super::*;
use douno_linear_render::color_program::VisualPrimaries;
fn wheel(
    ui: &mut egui::Ui,
    name: &str,
    mut rgb: [i32; 3],
    neutral: i32,
    lo: i32,
    hi: i32,
    span: f32,
) -> [i32; 3] {
    ui.push_id(name, |ui| {
        ui.horizontal(|ui| {
            let (rect, r) =
                ui.allocate_exact_size(Vec2::splat(102.), egui::Sense::click_and_drag());
            let center = rect.center();
            let radius = 44.;
            let value = rgb.map(|x| x as f32);
            let avg = value.iter().sum::<f32>() / 3.;
            let mut master = avg.round() as i32;
            let xy = Vec2::new(value[0] - avg, (value[2] - value[1]) / 3f32.sqrt()) / span;
            let painter = ui.painter();
            if ui.is_rect_visible(rect) {
                painter.circle_filled(center, radius, Color32::from_gray(32));
                for k in 0..48 {
                    let hue = k as f32 / 48.;
                    let dir = Vec2::angled(-std::f32::consts::TAU * hue);
                    let color = Color32::from(egui::ecolor::Hsva::new(hue, 0.72, 0.95, 1.));
                    painter.line_segment(
                        [center + dir * (radius - 3.), center + dir * radius],
                        Stroke::new(6., color),
                    );
                }
                painter.circle_stroke(center, radius * 0.5, Stroke::new(1., Color32::DARK_GRAY));
                painter.circle_filled(center, 1.5, Color32::GRAY);
                painter.circle_stroke(
                    center + xy.normalized() * (xy.length().min(1.) * radius),
                    4.,
                    Stroke::new(2., Color32::WHITE),
                );
            }
            if let Some(p) = r.interact_pointer_pos() {
                let d = (p - center) / radius;
                let delta = d / d.length().max(1.) * span;
                rgb = [
                    delta.x,
                    -0.5 * delta.x - 0.8660254 * delta.y,
                    -0.5 * delta.x + 0.8660254 * delta.y,
                ]
                .map(|x| ((avg + x).round() as i32).clamp(lo, hi));
            }
            ui.vertical(|ui| {
                ui.strong(name);
                let before = master;
                if ui
                    .add(
                        egui::DragValue::new(&mut master)
                            .range(lo..=hi)
                            .speed(500.)
                            .prefix("Y · "),
                    )
                    .changed()
                {
                    rgb = rgb.map(|v| (v + master - before).clamp(lo, hi));
                }
                if ui.small_button("Restablecer").clicked() || r.double_clicked() {
                    rgb = [neutral; 3];
                }
            });
        });
    });
    rgb
}
pub fn show(ui: &mut egui::Ui, p: &mut VisualPrimaries) {
    ui.collapsing("Ruedas · Lift / Gamma / Gain", |ui| {
        p.lift_ppm = wheel(ui, "Lift", p.lift_ppm, 0, -250000, 250000, 250000.);
        p.gamma_ppm = wheel(
            ui,
            "Gamma",
            p.gamma_ppm.map(|v| v as i32),
            1000000,
            250000,
            4000000,
            750000.,
        )
        .map(|v| v as u32);
        p.gain_ppm = wheel(
            ui,
            "Gain",
            p.gain_ppm.map(|v| v as i32),
            1000000,
            250000,
            4000000,
            750000.,
        )
        .map(|v| v as u32);
    });
}
