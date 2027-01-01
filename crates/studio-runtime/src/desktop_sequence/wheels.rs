//! Direct manipulation of the existing RGB controls. No secondary color state.
use super::*;
use douno_linear_render::color_program::VisualPrimaries;
/// Ruedas Lift/Gamma/Gain directas, sin desplegable: son la idea
/// dominante del workspace Color.
pub fn show(ui: &mut egui::Ui, p: &mut VisualPrimaries) {
    compact(ui, p);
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
    let radius = side * 0.46;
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
    wheel.colored_vertex(c, Color32::from_gray(38));
    for i in 0..=48 {
        let f = i as f32 / 48.;
        let dir = Vec2::angled(-std::f32::consts::TAU * f);
        wheel.colored_vertex(
            c + dir * radius,
            egui::ecolor::Hsva::new(f, 0.52, 0.72, 1.).into(),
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
        egui::FontId::proportional(11.),
        Color32::from_gray(168),
    );
}

pub(super) fn compact(ui: &mut egui::Ui, p: &mut VisualPrimaries) {
    // Distribución adaptable: 3 columnas si caben, 2 o 1 si el
    // panel se estrecha; ninguna rueda queda cortada por el borde
    // y en panel ancho crecen (tope 168 en `wheel_layout`).
    let (cols, side) = super::studios::wheel_layout(ui.available_width());
    let mut gamma = p.gamma_ppm.map(|n| n as i32);
    let mut gain = p.gain_ppm.map(|n| n as i32);
    let mut wheels: Vec<(&str, &mut [i32; 3], i32, i32, i32, f32)> = vec![
        ("Lift", &mut p.lift_ppm, 0, -250000, 250000, 250000.),
        ("Gamma", &mut gamma, 1000000, 250000, 4000000, 750000.),
        ("Gain", &mut gain, 1000000, 250000, 4000000, 750000.),
    ];
    for chunk in wheels.chunks_mut(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            for (label, rgb, neutral, lo, hi, span) in chunk.iter_mut() {
                ui.vertical(|ui| {
                    ui.set_width(side);
                    disc(ui, label, rgb, *neutral, *lo, *hi, *span, side);
                    // Maestro Y bajo la rueda, como en DaVinci: mueve
                    // los tres canales sin tocar el tinte.
                    let mut master = (rgb.iter().sum::<i32>() / 3).clamp(*lo, *hi);
                    let before = master;
                    ui.spacing_mut().slider_width = (side - 4.).max(24.);
                    if ui
                        .add(egui::Slider::new(&mut master, *lo..=*hi).show_value(false))
                        .on_hover_text("Y · maestro (doble clic en la rueda restablece)")
                        .changed()
                    {
                        let delta = master - before;
                        **rgb = (**rgb).map(|v| (v + delta).clamp(*lo, *hi));
                    }
                });
            }
        });
    }
    p.gamma_ppm = gamma.map(|n| n as u32);
    p.gain_ppm = gain.map(|n| n as u32);
}
