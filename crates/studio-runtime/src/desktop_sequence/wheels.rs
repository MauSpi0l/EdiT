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

/// Normalized chroma control. Its origin is the current channel mean, so moving
/// the handle does not change master luminance unless a channel reaches a bound.
fn disc(
    ui: &mut egui::Ui,
    label: &str,
    rgb: &mut [i32; 3],
    neutral: i32,
    min: i32,
    max: i32,
    span: f32,
    side: f32,
) {
    let (r, res) =
        ui.allocate_exact_size(egui::vec2(side, side + 18.), egui::Sense::click_and_drag());
    let c = r.center() - egui::vec2(0., 9.);
    let radius = side * 0.44;
    let value = rgb.map(|v| v as f32);
    let y = value.iter().sum::<f32>() / 3.;
    let mut xy = egui::vec2(value[0] - y, (value[2] - value[1]) / 3f32.sqrt()) / span;
    if let Some(mouse) = res.interact_pointer_pos() {
        let d = (mouse - c) / radius;
        xy = d / d.length().max(1.);
        *rgb = [
            xy.x,
            -0.5 * xy.x - 0.8660254 * xy.y,
            -0.5 * xy.x + 0.8660254 * xy.y,
        ]
        .map(|v| ((y + v * span).round() as i32).clamp(min, max));
    }
    if res.double_clicked() {
        *rgb = [neutral; 3];
        xy = Vec2::ZERO;
    }
    res.on_hover_text("Arrastra para teñir · Doble clic para restablecer");
    if !ui.is_rect_visible(r) {
        return;
    }
    let p = ui.painter();
    let mut wheel = egui::Mesh::default();
    wheel.colored_vertex(c, Color32::from_gray(56));
    for i in 0..=48 {
        let f = i as f32 / 48.;
        let dir = Vec2::angled(-std::f32::consts::TAU * f);
        wheel.colored_vertex(
            c + dir * radius,
            egui::ecolor::Hsva::new(f, 0.75, 0.94, 1.).into(),
        );
        if i > 0 {
            wheel.add_triangle(0, i, i + 1);
        }
    }
    p.add(egui::Shape::mesh(wheel));
    p.circle_stroke(
        c,
        radius * 0.55,
        Stroke::new(0.6, Color32::from_white_alpha(66)),
    );
    p.circle_filled(c, 1.2, Color32::GRAY);
    let handle = c + xy / xy.length().max(1.) * radius;
    p.circle_stroke(handle, 4., Stroke::new(3., Color32::BLACK));
    p.circle_stroke(handle, 4., Stroke::new(1.6, Color32::WHITE));
    p.text(
        r.center_bottom(),
        egui::Align2::CENTER_BOTTOM,
        label,
        egui::FontId::proportional(12.),
        Color32::WHITE,
    );
}

pub(super) fn compact(ui: &mut egui::Ui, p: &mut VisualPrimaries) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        let side = ((ui.available_width() - 7.) / 3.).clamp(40., 94.);
        disc(
            ui,
            "Lift",
            &mut p.lift_ppm,
            0,
            -250000,
            250000,
            250000.,
            side,
        );
        let mut gamma = p.gamma_ppm.map(|n| n as i32);
        let mut gain = p.gain_ppm.map(|n| n as i32);
        disc(
            ui, "Gamma", &mut gamma, 1000000, 250000, 4000000, 750000., side,
        );
        disc(
            ui, "Gain", &mut gain, 1000000, 250000, 4000000, 750000., side,
        );
        p.gamma_ppm = gamma.map(|n| n as u32);
        p.gain_ppm = gain.map(|n| n as u32);
    });
}
