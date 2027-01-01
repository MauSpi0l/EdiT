//! Superficies Color Studio / Audio Studio sobre los motores y el
//! journal existentes: ningún estado paralelo. Las curvas escriben
//! en `VisualGrade` (programa de color journalado al aplicar), los
//! faders/medidores/EQ en `sequence_audio::Mix` y los buses,
//! envíos, restauración y automatización en `Mix.grafo`
//! (`GrafoConfig` del grafo de buses realtime), que hasta ahora no
//! tenía superficie en el escritorio.
use super::*;
use douno_audio_analysis::grafo_consumidor::{
    FaderConfig, FormaCurva, InsertConfig, PuntoAutomatizacion, SendConfig, TapConfig,
};
use douno_linear_render::color_program::VisualGrade;

// ------------------------------------------------------------------
// Geometría pura (testeable sin ventana)
// ------------------------------------------------------------------

/// Columnas y lado de las ruedas para un ancho dado: nunca se
/// cortan; si no caben tres, se envuelven a dos o una columna y el
/// lado se reduce hasta el ancho disponible.
pub(super) fn wheel_layout(width: f32) -> (usize, f32) {
    let width = width.max(24.);
    let cols = if width >= 252. {
        3
    } else if width >= 168. {
        2
    } else {
        1
    };
    let side = ((width - (cols - 1) as f32 * 6.) / cols as f32).clamp(24., 168.);
    (cols, side.min(width))
}

/// Escala de fader: +6 dB arriba, −60 dB abajo, silencio bajo eso.
pub(super) const FADER_TOP_DB: f64 = 6.0;
pub(super) const FADER_BOTTOM_DB: f64 = -60.0;
pub(super) fn gain_to_db(gain: f64) -> f64 {
    if gain <= 0. {
        FADER_BOTTOM_DB
    } else {
        (20. * gain.log10()).clamp(FADER_BOTTOM_DB, FADER_TOP_DB)
    }
}
pub(super) fn db_to_gain(db: f64) -> f64 {
    if db <= FADER_BOTTOM_DB {
        0.
    } else {
        10f64.powf(db / 20.)
    }
}
/// Fracción vertical 0 (arriba) .. 1 (abajo) para unos dB.
pub(super) fn db_to_frac(db: f64) -> f32 {
    ((FADER_TOP_DB - db.clamp(FADER_BOTTOM_DB, FADER_TOP_DB))
        / (FADER_TOP_DB - FADER_BOTTOM_DB)) as f32
}
pub(super) fn frac_to_db(frac: f32) -> f64 {
    FADER_TOP_DB - frac.clamp(0., 1.) as f64 * (FADER_TOP_DB - FADER_BOTTOM_DB)
}

/// Inserta un punto de curva ppm manteniendo x estrictamente
/// creciente (contrato del motor). Si ya hay un punto en esa x,
/// actualiza su y. Devuelve el índice o None si se supera el
/// presupuesto de 128 puntos del motor.
pub(super) fn curve_insert(p: &mut Vec<[u32; 2]>, x: u32, y: u32) -> Option<usize> {
    let x = x.min(1_000_000);
    let y = y.min(1_000_000);
    match p.binary_search_by_key(&x, |q| q[0]) {
        Ok(i) => {
            p[i][1] = y;
            Some(i)
        }
        Err(i) => {
            if p.len() >= 128 {
                return None;
            }
            p.insert(i, [x, y]);
            Some(i)
        }
    }
}

/// Mueve un punto sin cruzar a sus vecinos (x estrictamente
/// creciente siempre, como exige `Curve::valid`).
pub(super) fn curve_move(p: &mut [[u32; 2]], i: usize, x: u32, y: u32) {
    if i >= p.len() {
        return;
    }
    let lo = if i == 0 { 0 } else { p[i - 1][0] + 1 };
    let hi = if i + 1 == p.len() {
        1_000_000
    } else {
        p[i + 1][0].saturating_sub(1)
    };
    if lo <= hi {
        p[i][0] = x.clamp(lo, hi);
    }
    p[i][1] = y.min(1_000_000);
}

/// Igual para curvas selectivas (y con signo, factor ppm).
pub(super) fn selective_insert(p: &mut Vec<[i32; 2]>, x: i32, y: i32) -> Option<usize> {
    let x = x.clamp(0, 1_000_000);
    let y = y.clamp(0, 2_000_000);
    match p.binary_search_by_key(&x, |q| q[0]) {
        Ok(i) => {
            p[i][1] = y;
            Some(i)
        }
        Err(i) => {
            if p.len() >= 128 {
                return None;
            }
            p.insert(i, [x, y]);
            Some(i)
        }
    }
}
pub(super) fn selective_move(p: &mut [[i32; 2]], i: usize, x: i32, y: i32) {
    if i >= p.len() {
        return;
    }
    let lo = if i == 0 { 0 } else { p[i - 1][0] + 1 };
    let hi = if i + 1 == p.len() {
        1_000_000
    } else {
        p[i + 1][0].saturating_sub(1)
    };
    if lo <= hi {
        p[i][0] = x.clamp(lo, hi);
    }
    p[i][1] = y.clamp(0, 2_000_000);
}

/// LUT .cube identidad (neutra) de n³, dentro del límite inline
/// ≤9³ del programa de color.
pub(super) fn neutral_lut_cube(n: usize) -> String {
    let n = n.clamp(2, 9);
    let mut s = format!("TITLE \"neutra\"\nLUT_3D_SIZE {n}\n");
    for b in 0..n {
        for g in 0..n {
            for r in 0..n {
                let f = |v: usize| v as f64 / (n - 1) as f64;
                s.push_str(&format!("{:.6} {:.6} {:.6}\n", f(r), f(g), f(b)));
            }
        }
    }
    s
}

/// Posición EQ: x logarítmica 20 Hz–20 kHz, y ±18 dB.
pub(super) fn eq_frac_to_band(fx: f32, fy: f32) -> (f64, f64) {
    let hz = 20. * 1000f64.powf(fx.clamp(0., 1.) as f64);
    let db = (0.5 - fy.clamp(0., 1.) as f64) * 36.;
    (hz, db)
}
pub(super) fn eq_band_to_frac(hz: f64, db: f64) -> (f32, f32) {
    let fx = ((hz.clamp(20., 20000.) / 20.).ln() / 1000f64.ln()) as f32;
    let fy = (0.5 - db.clamp(-18., 18.) / 36.) as f32;
    (fx, fy)
}

/// Inserta/actualiza un punto de automatización (muestra absoluta,
/// valor ganancia 0..=2 en la superficie; el motor admite 0..=4).
pub(super) fn automation_insert(
    p: &mut Vec<PuntoAutomatizacion>,
    muestra: u64,
    valor: f64,
) -> usize {
    let valor = valor.clamp(0., 2.);
    match p.binary_search_by_key(&muestra, |q| q.muestra) {
        Ok(i) => {
            p[i].valor = valor;
            i
        }
        Err(i) => {
            p.insert(
                i,
                PuntoAutomatizacion {
                    muestra,
                    valor,
                    forma: FormaCurva::Linear,
                },
            );
            i
        }
    }
}

// ------------------------------------------------------------------
// Curvas de color gráficas (luma / RGB / luma→sat / sat→sat)
// ------------------------------------------------------------------

fn plot_frame(ui: &mut egui::Ui, height: f32) -> (Rect, egui::Response) {
    let width = ui.available_width().clamp(80., 460.);
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click_and_drag());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 4., Color32::from_rgb(10, 11, 15));
    for i in 1..4 {
        let f = i as f32 / 4.;
        p.vline(
            rect.left() + rect.width() * f,
            rect.y_range(),
            Stroke::new(0.6, Color32::from_gray(42)),
        );
        p.hline(
            rect.x_range(),
            rect.top() + rect.height() * f,
            Stroke::new(0.6, Color32::from_gray(42)),
        );
    }
    p.rect_stroke(
        rect,
        4.,
        Stroke::new(1., Color32::from_gray(70)),
        egui::StrokeKind::Inside,
    );
    (rect, response)
}

fn curve_plot(
    ui: &mut egui::Ui,
    points: &mut Vec<[u32; 2]>,
    color: Color32,
    id: &'static str,
) {
    if points.is_empty() {
        if ui.small_button("Activar curva").clicked() {
            *points = vec![[0, 0], [1_000_000, 1_000_000]];
        }
        return;
    }
    let (rect, response) = plot_frame(ui, 132.);
    let to_pos = |q: [u32; 2]| {
        egui::pos2(
            rect.left() + rect.width() * q[0] as f32 / 1_000_000.,
            rect.bottom() - rect.height() * q[1] as f32 / 1_000_000.,
        )
    };
    let p = ui.painter_at(rect);
    p.line_segment(
        [rect.left_bottom(), rect.right_top()],
        Stroke::new(0.8, Color32::from_gray(80)),
    );
    // Interpolación lineal del motor, extendida a los bordes.
    let mut line: Vec<Pos2> = Vec::new();
    line.push(to_pos([0, points[0][1]]));
    line.extend(points.iter().map(|&q| to_pos(q)));
    line.push(to_pos([1_000_000, points[points.len() - 1][1]]));
    p.add(egui::Shape::line(line, Stroke::new(1.8, color)));
    for &q in points.iter() {
        p.circle_filled(to_pos(q), 4., Color32::WHITE);
        p.circle_stroke(to_pos(q), 4., Stroke::new(1.6, color));
    }
    let drag_id = ui.id().with((id, "curve-drag"));
    let mut dragging: Option<usize> = ui.ctx().data(|d| d.get_temp(drag_id)).flatten();
    if let Some(pos) = response.interact_pointer_pos() {
        let fx = ((pos.x - rect.left()) / rect.width()).clamp(0., 1.);
        let fy = ((rect.bottom() - pos.y) / rect.height()).clamp(0., 1.);
        let (x, y) = (
            (fx * 1_000_000.).round() as u32,
            (fy * 1_000_000.).round() as u32,
        );
        if response.drag_started() || (response.clicked() && dragging.is_none()) {
            let near = points
                .iter()
                .enumerate()
                .min_by_key(|(_, q)| {
                    let d = to_pos(**q) - pos;
                    (d.length_sq() * 100.) as i64
                })
                .filter(|(_, q)| (to_pos(**q) - pos).length() < 14.)
                .map(|(i, _)| i);
            if response.double_clicked() {
                if let Some(i) = near.filter(|_| points.len() > 2) {
                    points.remove(i);
                }
                dragging = None;
            } else if let Some(i) = near {
                dragging = Some(i);
                curve_move(points, i, x, y);
            } else if response.clicked() || response.drag_started() {
                dragging = curve_insert(points, x, y);
            }
        } else if response.dragged() {
            if let Some(i) = dragging {
                curve_move(points, i, x, y);
            }
        }
    }
    if response.drag_stopped() {
        dragging = None;
    }
    ui.ctx().data_mut(|d| d.insert_temp(drag_id, dragging));
    ui.horizontal_wrapped(|ui| {
        ui.small(format!("◆ {}", points.len()))
            .on_hover_text("Clic añade · arrastra mueve · doble clic quita");
        if ui.small_button("Neutro").clicked() {
            *points = vec![[0, 0], [1_000_000, 1_000_000]];
        }
        if ui.small_button("Quitar").clicked() {
            points.clear();
        }
    });
}

fn selective_plot(
    ui: &mut egui::Ui,
    points: &mut Vec<[i32; 2]>,
    color: Color32,
    id: &'static str,
    x_label: &str,
) {
    if points.is_empty() {
        if ui.small_button("Activar curva").clicked() {
            *points = vec![[0, 1_000_000], [1_000_000, 1_000_000]];
        }
        return;
    }
    let (rect, response) = plot_frame(ui, 132.);
    // y: factor 0..2, neutro 1 en el centro.
    let to_pos = |q: [i32; 2]| {
        egui::pos2(
            rect.left() + rect.width() * q[0] as f32 / 1_000_000.,
            rect.bottom() - rect.height() * (q[1] as f32 / 2_000_000.),
        )
    };
    let p = ui.painter_at(rect);
    p.hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(0.8, Color32::from_gray(90)),
    );
    p.text(
        rect.left_top() + Vec2::new(4., 2.),
        egui::Align2::LEFT_TOP,
        "×2",
        egui::FontId::proportional(10.),
        Color32::GRAY,
    );
    p.text(
        rect.right_bottom() + Vec2::new(-4., -2.),
        egui::Align2::RIGHT_BOTTOM,
        x_label,
        egui::FontId::proportional(10.),
        Color32::GRAY,
    );
    let mut line: Vec<Pos2> = vec![to_pos([0, points[0][1]])];
    line.extend(points.iter().map(|&q| to_pos(q)));
    line.push(to_pos([1_000_000, points[points.len() - 1][1]]));
    p.add(egui::Shape::line(line, Stroke::new(1.8, color)));
    for &q in points.iter() {
        p.circle_filled(to_pos(q), 4., Color32::WHITE);
        p.circle_stroke(to_pos(q), 4., Stroke::new(1.6, color));
    }
    let drag_id = ui.id().with((id, "selective-drag"));
    let mut dragging: Option<usize> = ui.ctx().data(|d| d.get_temp(drag_id)).flatten();
    if let Some(pos) = response.interact_pointer_pos() {
        let fx = ((pos.x - rect.left()) / rect.width()).clamp(0., 1.);
        let fy = ((rect.bottom() - pos.y) / rect.height()).clamp(0., 1.);
        let (x, y) = (
            (fx * 1_000_000.).round() as i32,
            (fy * 2_000_000.).round() as i32,
        );
        if response.drag_started() || (response.clicked() && dragging.is_none()) {
            let near = points
                .iter()
                .enumerate()
                .min_by_key(|(_, q)| ((to_pos(**q) - pos).length_sq() * 100.) as i64)
                .filter(|(_, q)| (to_pos(**q) - pos).length() < 14.)
                .map(|(i, _)| i);
            if response.double_clicked() {
                if let Some(i) = near.filter(|_| points.len() > 2) {
                    points.remove(i);
                }
                dragging = None;
            } else if let Some(i) = near {
                dragging = Some(i);
                selective_move(points, i, x, y);
            } else {
                dragging = selective_insert(points, x, y);
            }
        } else if response.dragged() {
            if let Some(i) = dragging {
                selective_move(points, i, x, y);
            }
        }
    }
    if response.drag_stopped() {
        dragging = None;
    }
    ui.ctx().data_mut(|d| d.insert_temp(drag_id, dragging));
    ui.horizontal_wrapped(|ui| {
        ui.small(format!("◆ {}", points.len()));
        if ui.small_button("Neutro").clicked() {
            *points = vec![[0, 1_000_000], [1_000_000, 1_000_000]];
        }
        if ui.small_button("Quitar").clicked() {
            points.clear();
        }
    });
}

/// Editor de curvas del nodo: luma (maestra), RGB y selectivas
/// luma→saturación / saturación→saturación / tono→saturación,
/// sobre los campos existentes de `VisualGrade`.
pub(super) fn curves_editor(ui: &mut egui::Ui, g: &mut VisualGrade) {
    let tab_id = ui.id().with("color-curve-tab");
    let mut tab: usize = ui.ctx().data(|d| d.get_temp(tab_id)).unwrap_or(0);
    ui.horizontal_wrapped(|ui| {
        for (i, label) in [
            "Luma",
            "Rojo",
            "Verde",
            "Azul",
            "Luma→Sat",
            "Sat→Sat",
            "Tono→Sat",
        ]
        .into_iter()
        .enumerate()
        {
            ui.selectable_value(&mut tab, i, label);
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(tab_id, tab));
    match tab {
        0 => curve_plot(ui, &mut g.master_curve_ppm, Color32::WHITE, "master"),
        1..=3 => {
            let color = [Color32::LIGHT_RED, Color32::LIGHT_GREEN, Color32::LIGHT_BLUE][tab - 1];
            curve_plot(ui, &mut g.channel_curves_ppm[tab - 1], color, "channel");
        }
        // selective_curves: [hue→hue, hue→chroma, hue→light,
        // light→chroma, chroma→chroma, chroma→light]
        4 => selective_plot(
            ui,
            &mut g.selective_curves[3],
            Color32::from_rgb(242, 177, 52),
            "luma-sat",
            "luma →",
        ),
        5 => selective_plot(
            ui,
            &mut g.selective_curves[4],
            Color32::from_rgb(200, 130, 255),
            "sat-sat",
            "saturación →",
        ),
        _ => selective_plot(
            ui,
            &mut g.selective_curves[1],
            Color32::from_rgb(120, 220, 200),
            "hue-sat",
            "tono →",
        ),
    }
}

// ------------------------------------------------------------------
// Pipeline de secuencia / ACES neutro
// ------------------------------------------------------------------

/// Estado del pipeline de color de la secuencia (trim HDR→SDR,
/// precisión, OCIO/ACES validado por ΔE2000 en el motor) y su
/// neutro: sin pipeline declarado no se inventa trim; quitarlo es
/// la vuelta al neutro, journalada con deshacer.
pub(super) fn pipeline_panel(ui: &mut egui::Ui, v: &View) -> Option<Action> {
    let mut action = None;
    ui.collapsing("Pipeline · HDR / ACES", |ui| {
        let raw = v.document.settings.get("_edit_color_pipeline_v1");
        let pipeline: Option<studio::timeline_color::PipelineColor> = raw
            .and_then(|r| serde_json::from_value(r.clone()).ok());
        match (&raw, &pipeline) {
            (None, _) => {
                ui.small("Sin pipeline declarado.");
                if ui.small_button("Declarar neutro").clicked() {
                    action = Some(Action::Edit {
                        ops: vec![Edit::SetColorPipeline {
                            pipeline: Some(serde_json::json!({})),
                        }],
                    });
                }
            }
            (Some(_), None) => {
                ui.small("Pipeline no reconocido; no se reemplaza.");
            }
            (Some(_), Some(p)) => {
                ui.small(match &p.trim {
                    Some(t) => format!(
                        "Trim HDR→SDR · {:.0}/{:.0}/{:.0} nits",
                        t.blanco_sdr_nits, t.rodilla_nits, t.pico_contenido_nits
                    ),
                    None => "Sin trim HDR→SDR".into(),
                });
                ui.small(match &p.ocio {
                    Some(o) => format!("OCIO/ACES · {} → {}", o.src, o.dst),
                    None => "Sin OCIO declarado".into(),
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Precisión");
                    for (value, label) in [(None, "FP32"), (Some("fp16"), "FP16")] {
                        let selected = p.precision.as_deref() == value;
                        if ui.selectable_label(selected, label).clicked() && !selected {
                            let mut next = p.clone();
                            next.precision = value.map(str::to_string);
                            if let Ok(json) = serde_json::to_value(&next) {
                                action = Some(Action::Edit {
                                    ops: vec![Edit::SetColorPipeline {
                                        pipeline: Some(json),
                                    }],
                                });
                            }
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if p.trim.is_none() && ui.small_button("Añadir trim").clicked() {
                        let mut next = p.clone();
                        next.trim = Some(Default::default());
                        if let Ok(json) = serde_json::to_value(&next) {
                            action = Some(Action::Edit {
                                ops: vec![Edit::SetColorPipeline {
                                    pipeline: Some(json),
                                }],
                            });
                        }
                    }
                    if ui.small_button("Quitar pipeline").clicked() {
                        action = Some(Action::Edit {
                            ops: vec![Edit::SetColorPipeline { pipeline: None }],
                        });
                    }
                });
                ui.small("Con trim, la entrega HDR PQ se abstiene.");
            }
        }
    });
    action
}

// ------------------------------------------------------------------
// Audio: faders verticales con medidor individual
// ------------------------------------------------------------------

/// Medidor vertical (pico relleno + marca RMS) junto al fader.
fn meter_column(ui: &mut egui::Ui, rect: Rect, meter: Option<(f64, f64)>) {
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 2., Color32::from_rgb(12, 13, 17));
    // Zonas: verde hasta −12, ámbar hasta −3, rojo sobre −3 dBFS.
    for (db_lo, db_hi, color) in [
        (FADER_BOTTOM_DB, -12., Color32::from_rgb(52, 140, 96)),
        (-12., -3., Color32::from_rgb(214, 164, 52)),
        (-3., 0., Color32::from_rgb(208, 72, 60)),
    ] {
        let top = rect.top() + rect.height() * db_to_frac(db_hi);
        let bottom = rect.top() + rect.height() * db_to_frac(db_lo);
        p.rect_filled(
            Rect::from_min_max(
                egui::pos2(rect.left() + 1., top),
                egui::pos2(rect.right() - 1., bottom),
            ),
            0.,
            color.gamma_multiply(0.25),
        );
    }
    if let Some((peak, rms)) = meter {
        let peak_db = if peak > 0. { 20. * peak.log10() } else { -90. };
        let rms_db = if rms > 0. { 20. * rms.log10() } else { -90. };
        let y = rect.top() + rect.height() * db_to_frac(peak_db.clamp(-60., 0.));
        let color = if peak >= 1. {
            Color32::from_rgb(240, 80, 64)
        } else if peak_db >= -3. {
            Color32::from_rgb(242, 177, 52)
        } else {
            Color32::from_rgb(84, 200, 140)
        };
        p.rect_filled(
            Rect::from_min_max(egui::pos2(rect.left() + 1., y), rect.right_bottom() - Vec2::new(1., 0.)),
            0.,
            color,
        );
        let yr = rect.top() + rect.height() * db_to_frac(rms_db.clamp(-60., 0.));
        p.hline(rect.x_range(), yr, Stroke::new(1.6, Color32::WHITE));
    }
}

/// Fader vertical con escala dB, medidor individual y lectura.
/// Doble clic = unidad (0 dB). Devuelve true si cambió.
pub(super) fn vertical_fader(
    ui: &mut egui::Ui,
    label: &str,
    gain: &mut f64,
    meter: Option<(f64, f64)>,
) -> bool {
    let mut changed = false;
    ui.vertical(|ui| {
        ui.set_width(62.);
        ui.add(egui::Label::new(RichText::new(label).small().strong()).truncate());
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(62., 196.), egui::Sense::click_and_drag());
        let track_x = rect.left() + 18.;
        let track = Rect::from_min_max(
            egui::pos2(track_x - 3., rect.top() + 4.),
            egui::pos2(track_x + 3., rect.bottom() - 4.),
        );
        let p = ui.painter_at(rect);
        p.rect_filled(track, 3., Color32::from_gray(48));
        // Marcas 0 / −12 / −24 / −48 dB.
        for db in [0., -12., -24.] {
            let y = track.top() + track.height() * db_to_frac(db);
            p.hline(
                (track_x + 6.)..=(track_x + 11.),
                y,
                Stroke::new(1., Color32::from_gray(120)),
            );
            p.text(
                egui::pos2(track_x + 13., y),
                egui::Align2::LEFT_CENTER,
                format!("{db:.0}"),
                egui::FontId::proportional(8.),
                Color32::GRAY,
            );
        }
        let y = track.top() + track.height() * db_to_frac(gain_to_db(*gain));
        let handle = Rect::from_center_size(egui::pos2(track_x, y), Vec2::new(26., 13.));
        p.rect_filled(handle, 3., Color32::from_gray(210));
        p.hline(
            handle.x_range(),
            y,
            Stroke::new(2., crate::desktop_ui::accent()),
        );
        meter_column(
            ui,
            Rect::from_min_max(
                egui::pos2(rect.left() + 1., track.top()),
                egui::pos2(rect.left() + 9., track.bottom()),
            ),
            meter,
        );
        if response.double_clicked() {
            *gain = 1.;
            changed = true;
        } else if let Some(pos) = response.interact_pointer_pos() {
            if response.dragged() || response.clicked() {
                let frac = (pos.y - track.top()) / track.height();
                let next = db_to_gain(frac_to_db(frac));
                if (next - *gain).abs() > f64::EPSILON {
                    *gain = next;
                    changed = true;
                }
            }
        }
        response.on_hover_text("Arrastra · doble clic = 0 dB");
        let db = gain_to_db(*gain);
        ui.small(if *gain <= 0. {
            "−∞ dB".to_string()
        } else {
            format!("{db:+.1} dB")
        });
    });
    changed
}

// ------------------------------------------------------------------
// Audio: EQ interactivo sobre la curva real del motor
// ------------------------------------------------------------------

pub(super) fn eq_editor(ui: &mut egui::Ui, d: &mut studio::audio_dsp::Settings) {
    let (rect, response) = plot_frame(ui, 128.);
    let p = ui.painter_at(rect);
    for (hz, label) in [(100., "100"), (1000., "1k"), (10000., "10k")] {
        let (fx, _) = eq_band_to_frac(hz, 0.);
        let x = rect.left() + rect.width() * fx;
        p.vline(x, rect.y_range(), Stroke::new(0.6, Color32::from_gray(42)));
        p.text(
            egui::pos2(x, rect.bottom() - 2.),
            egui::Align2::CENTER_BOTTOM,
            label,
            egui::FontId::proportional(9.),
            Color32::GRAY,
        );
    }
    p.hline(rect.x_range(), rect.center().y, Stroke::new(0.8, Color32::from_gray(90)));
    if let Ok(curve) = d.eq_curve() {
        let points: Vec<Pos2> = curve
            .iter()
            .enumerate()
            .map(|(i, db)| {
                egui::pos2(
                    rect.left() + rect.width() * i as f32 / 127.,
                    rect.center().y - (*db as f32).clamp(-24., 24.) / 24. * rect.height() / 2.,
                )
            })
            .collect();
        p.add(egui::Shape::line(
            points,
            Stroke::new(1.8, Color32::LIGHT_BLUE),
        ));
    }
    let colors = [
        Color32::from_rgb(242, 177, 52),
        Color32::from_rgb(120, 220, 160),
        Color32::from_rgb(220, 130, 255),
    ];
    let mut handles = Vec::new();
    for (i, band) in d.bands.iter().enumerate() {
        let (fx, fy) = eq_band_to_frac(band.hz, band.db);
        let pos = egui::pos2(
            rect.left() + rect.width() * fx,
            rect.top() + rect.height() * fy,
        );
        handles.push(pos);
        p.circle_filled(pos, 7., colors[i]);
        p.text(
            pos,
            egui::Align2::CENTER_CENTER,
            format!("{}", i + 1),
            egui::FontId::proportional(10.),
            Color32::BLACK,
        );
    }
    let drag_id = ui.id().with("eq-drag-band");
    let mut dragging: Option<usize> = ui.ctx().data(|d| d.get_temp(drag_id)).flatten();
    if let Some(pos) = response.interact_pointer_pos() {
        if response.drag_started() || (response.clicked() && dragging.is_none()) {
            dragging = handles
                .iter()
                .enumerate()
                .min_by_key(|(_, h)| ((**h - pos).length_sq() * 100.) as i64)
                .filter(|(_, h)| (**h - pos).length() < 22.)
                .map(|(i, _)| i);
            if response.double_clicked() {
                if let Some(i) = dragging {
                    d.bands[i].db = 0.;
                }
                dragging = None;
            }
        }
        if response.dragged() || response.clicked() {
            if let Some(i) = dragging {
                let fx = (pos.x - rect.left()) / rect.width();
                let fy = (pos.y - rect.top()) / rect.height();
                let (hz, db) = eq_frac_to_band(fx, fy);
                d.bands[i].hz = hz.clamp(20., 20000.);
                use studio::audio_dsp::Filter::*;
                if matches!(d.filters[i], Bell | LowShelf | HighShelf) {
                    d.bands[i].db = db.clamp(-18., 18.);
                }
            }
        }
    }
    if response.drag_stopped() {
        dragging = None;
    }
    ui.ctx().data_mut(|d| d.insert_temp(drag_id, dragging));
}

// ------------------------------------------------------------------
// Audio: buses, envíos, restauración, automatización (Mix.grafo)
// ------------------------------------------------------------------

const BUSES: [(&str, &str); 3] = [
    ("dialogue", "Diálogo"),
    ("music", "Música"),
    ("effects", "Efectos"),
];

fn bus_label(id: &str) -> &str {
    match id {
        "dialogue" => "Diálogo",
        "music" => "Música",
        "effects" => "Efectos",
        "master" => "Máster",
        _ => id,
    }
}

/// Flujo visual de buses con envíos activos resaltados.
fn bus_flow(ui: &mut egui::Ui, mix: &studio::sequence_audio::Mix) {
    ui.horizontal_wrapped(|ui| {
        let chip = |ui: &mut egui::Ui, label: &str, active: bool| {
            let color = if active {
                Color32::from_gray(205)
            } else {
                Color32::from_gray(95)
            };
            ui.label(RichText::new(label).color(color).small());
        };
        let arrow = |ui: &mut egui::Ui| {
            ui.label(RichText::new("→").color(Color32::from_gray(95)).small());
        };
        chip(ui, "Pistas", true);
        arrow(ui);
        chip(ui, "Diálogo", true);
        arrow(ui);
        chip(ui, "Música", true);
        ui.label(
            RichText::new(if mix.grafo.sends.is_empty() { "·" } else { "⇢" })
                .color(Color32::from_gray(95))
                .small(),
        );
        chip(
            ui,
            "Efectos",
            mix.grafo.sends.iter().any(|s| s.hacia == "effects")
                || mix.grafo.inserts.iter().any(|i| i.bus() == "effects"),
        );
        arrow(ui);
        chip(ui, "Máster", true);
        arrow(ui);
        chip(ui, if mix.es_51() { "5.1" } else { "Estéreo" }, true);
    });
}

fn insert_index(
    mix: &studio::sequence_audio::Mix,
    bus: &str,
    kind: &str,
) -> Option<usize> {
    mix.grafo
        .inserts
        .iter()
        .position(|i| i.bus() == bus && i.nombre() == kind)
}

/// Panel del grafo de buses: restauración por bus, reverb en
/// Efectos, limitador true-peak en Máster, envíos y automatización
/// de faders por muestra. Todo escribe en `mix.grafo`, que el
/// render de secuencia ya compila y ejecuta con PDC.
pub(super) fn grafo_panel(
    ui: &mut egui::Ui,
    mix: &mut studio::sequence_audio::Mix,
    total_samples: u64,
) {
    bus_flow(ui, mix);
    // Divulgación progresiva: cada sección se despliega; si ya
    // está activa en el grafo, nace abierta.
    let restauracion_activa = BUSES.iter().any(|(bus, _)| insert_index(mix, bus, "restauracion").is_some());
    egui::CollapsingHeader::new("Restauración").default_open(restauracion_activa).show(ui, |ui| {
    for (bus, label) in BUSES {
        let idx = insert_index(mix, bus, "restauracion");
        let mut on = idx.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui.checkbox(&mut on, label).changed() {
                if on {
                    mix.grafo.inserts.push(InsertConfig::Restauracion {
                        bus: bus.into(),
                        dehum: Some(Default::default()),
                        deesser: Some(Default::default()),
                        cantidad: vec![],
                    });
                } else if let Some(i) = idx {
                    mix.grafo.inserts.remove(i);
                }
            }
            if let Some(i) = insert_index(mix, bus, "restauracion") {
                if let InsertConfig::Restauracion {
                    dehum,
                    deesser,
                    cantidad,
                    ..
                } = &mut mix.grafo.inserts[i]
                {
                    let mut hum = dehum.is_some();
                    if ui.checkbox(&mut hum, "Zumbido").changed() {
                        *dehum = hum.then(Default::default);
                    }
                    if let Some(h) = dehum {
                        ui.horizontal_wrapped(|ui| {
                            for hz in [50., 60.] {
                                ui.selectable_value(&mut h.mains_hz, hz, format!("{hz:.0} Hz"));
                            }
                        });
                    }
                    let mut ess = deesser.is_some();
                    if ui.checkbox(&mut ess, "Sibilancia").changed() {
                        *deesser = ess.then(Default::default);
                    }
                    if let Some(s) = deesser {
                        ui.add(
                            egui::Slider::new(&mut s.threshold_db, -48.0..=-6.0)
                                .text("Umbral")
                                .suffix(" dB"),
                        );
                    }
                    let mut amount = cantidad.first().map(|p| p.valor).unwrap_or(1.);
                    if ui
                        .add(egui::Slider::new(&mut amount, 0.0..=1.0).text("Cantidad"))
                        .changed()
                    {
                        *cantidad = if amount >= 1. {
                            vec![]
                        } else {
                            vec![PuntoAutomatizacion {
                                muestra: 0,
                                valor: amount,
                                forma: FormaCurva::Linear,
                            }]
                        };
                    }
                }
            }
        });
    }
    });
    // Reverb en el bus Efectos (destino típico de envío).
    let reverb_activa = insert_index(mix, "effects", "reverb").is_some();
    egui::CollapsingHeader::new("Reverb · Efectos").default_open(reverb_activa).show(ui, |ui| {
    let idx = insert_index(mix, "effects", "reverb");
    let mut on = idx.is_some();
    if ui.checkbox(&mut on, "Reverb algorítmica").changed() {
        if on {
            mix.grafo.inserts.push(InsertConfig::Reverb {
                bus: "effects".into(),
                rt60_s: 1.8,
                damping: 0.35,
                pre_delay_ms: 12.,
                dry: 1.,
                wet: 0.25,
                width: 1.,
            });
        } else if let Some(i) = idx {
            mix.grafo.inserts.remove(i);
        }
    }
    if let Some(i) = insert_index(mix, "effects", "reverb") {
        if let InsertConfig::Reverb {
            rt60_s,
            damping,
            wet,
            ..
        } = &mut mix.grafo.inserts[i]
        {
            ui.add(egui::Slider::new(rt60_s, 0.2..=8.0).text("RT60").suffix(" s"));
            ui.add(egui::Slider::new(wet, 0.0..=1.0).text("Wet"));
            ui.add(egui::Slider::new(damping, 0.0..=1.0).text("Amortiguación"));
        }
    }
    });
    // Envíos Diálogo/Música → Efectos.
    let envios_activos = !mix.grafo.sends.is_empty();
    egui::CollapsingHeader::new("Envíos a Efectos").default_open(envios_activos).show(ui, |ui| {
    for (bus, label) in [("dialogue", "Diálogo"), ("music", "Música")] {
        let idx = mix
            .grafo
            .sends
            .iter()
            .position(|s| s.desde == bus && s.hacia == "effects");
        let mut on = idx.is_some();
        ui.horizontal_wrapped(|ui| {
            if ui.checkbox(&mut on, label).changed() {
                if on {
                    mix.grafo.sends.push(SendConfig {
                        desde: bus.into(),
                        hacia: "effects".into(),
                        ganancia: 0.5,
                        tap: TapConfig::PostFader,
                    });
                } else if let Some(i) = idx {
                    mix.grafo.sends.remove(i);
                }
            }
            if let Some(i) = mix
                .grafo
                .sends
                .iter()
                .position(|s| s.desde == bus && s.hacia == "effects")
            {
                ui.add(egui::Slider::new(&mut mix.grafo.sends[i].ganancia, 0.0..=2.0).text("Nivel"));
                for (tap, name) in [
                    (TapConfig::PreInsert, "Pre"),
                    (TapConfig::PostInsert, "Post-insert"),
                    (TapConfig::PostFader, "Post-fader"),
                ] {
                    ui.selectable_value(&mut mix.grafo.sends[i].tap, tap, name);
                }
            }
        });
    }
    });
    // Limitador true-peak de entrega en el máster.
    let tp_activo = insert_index(mix, "master", "true_peak").is_some();
    egui::CollapsingHeader::new("True Peak · Máster").default_open(tp_activo).show(ui, |ui| {
    let idx = insert_index(mix, "master", "true_peak");
    let mut on = idx.is_some();
    if ui
        .checkbox(&mut on, "Limitador true-peak")
        .changed()
    {
        if on {
            mix.grafo.inserts.push(InsertConfig::TruePeak {
                bus: "master".into(),
                ceiling_dbtp: -1.,
                lookahead_samples: 192,
                release_ms: 100.,
            });
        } else if let Some(i) = idx {
            mix.grafo.inserts.remove(i);
        }
    }
    if let Some(i) = insert_index(mix, "master", "true_peak") {
        if let InsertConfig::TruePeak {
            ceiling_dbtp,
            release_ms,
            ..
        } = &mut mix.grafo.inserts[i]
        {
            ui.add(
                egui::Slider::new(ceiling_dbtp, -6.0..=0.0)
                    .text("Techo")
                    .suffix(" dBTP"),
            );
            ui.add(
                egui::Slider::new(release_ms, 10.0..=1000.0)
                    .logarithmic(true)
                    .text("Release")
                    .suffix(" ms"),
            );
        }
    }
    });
    let automatizacion_activa = !mix.grafo.faders.is_empty() || !mix.grafo.master.is_empty();
    egui::CollapsingHeader::new("Automatización").default_open(automatizacion_activa).show(ui, |ui| {
        automation_lane(ui, mix, total_samples);
    });
    if mix.grafo.activo() {
        ui.horizontal_wrapped(|ui| {
            ui.small(format!(
                "Grafo activo · {} inserts · {} envíos",
                mix.grafo.inserts.len(),
                mix.grafo.sends.len()
            ));
            if ui.small_button("Quitar grafo").clicked() {
                mix.grafo = Default::default();
            }
        });
    }
}

/// Carril de automatización de fader por muestra absoluta.
fn automation_lane(
    ui: &mut egui::Ui,
    mix: &mut studio::sequence_audio::Mix,
    total_samples: u64,
) {
    let target_id = ui.id().with("automation-target");
    let mut target: usize = ui.ctx().data(|d| d.get_temp(target_id)).unwrap_or(0);
    ui.horizontal_wrapped(|ui| {
        for (i, label) in ["Diálogo", "Música", "Efectos", "Máster"].into_iter().enumerate() {
            ui.selectable_value(&mut target, i, label);
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(target_id, target));
    let bus = ["dialogue", "music", "effects", "master"][target];
    // Puntos actuales (copia para dibujar; se escribe al editar).
    let mut points: Vec<PuntoAutomatizacion> = if bus == "master" {
        mix.grafo.master.clone()
    } else {
        mix.grafo
            .faders
            .iter()
            .find(|f| f.bus == bus)
            .map(|f| f.puntos.clone())
            .unwrap_or_default()
    };
    let total = total_samples.max(48_000) as f64;
    let (rect, response) = plot_frame(ui, 96.);
    let p = ui.painter_at(rect);
    let to_pos = |q: &PuntoAutomatizacion| {
        egui::pos2(
            rect.left() + rect.width() * (q.muestra as f64 / total).clamp(0., 1.) as f32,
            rect.bottom() - rect.height() * (q.valor.clamp(0., 2.) / 2.) as f32,
        )
    };
    p.hline(
        rect.x_range(),
        rect.bottom() - rect.height() * 0.5,
        Stroke::new(0.8, Color32::from_gray(90)),
    );
    p.text(
        rect.left_top() + Vec2::new(4., 2.),
        egui::Align2::LEFT_TOP,
        "×2",
        egui::FontId::proportional(10.),
        Color32::GRAY,
    );
    p.text(
        rect.right_bottom() + Vec2::new(-4., -2.),
        egui::Align2::RIGHT_BOTTOM,
        format!("{:.1} s", total / 48_000.),
        egui::FontId::proportional(10.),
        Color32::GRAY,
    );
    if points.is_empty() {
        p.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Clic: punto",
            egui::FontId::proportional(11.),
            Color32::GRAY,
        );
    } else {
        let mut line: Vec<Pos2> = vec![egui::pos2(rect.left(), to_pos(&points[0]).y)];
        line.extend(points.iter().map(&to_pos));
        line.push(egui::pos2(
            rect.right(),
            to_pos(&points[points.len() - 1]).y,
        ));
        p.add(egui::Shape::line(
            line,
            Stroke::new(1.8, crate::desktop_ui::accent()),
        ));
        for q in &points {
            p.circle_filled(to_pos(q), 4., Color32::WHITE);
        }
    }
    let drag_id = ui.id().with("automation-drag");
    let mut dragging: Option<usize> = ui.ctx().data(|d| d.get_temp(drag_id)).flatten();
    let mut edited = false;
    if let Some(pos) = response.interact_pointer_pos() {
        let muestra = (((pos.x - rect.left()) / rect.width()).clamp(0., 1.) as f64 * total)
            .round() as u64;
        let valor = (((rect.bottom() - pos.y) / rect.height()).clamp(0., 1.) as f64) * 2.;
        if response.drag_started() || (response.clicked() && dragging.is_none()) {
            let near = points
                .iter()
                .enumerate()
                .min_by_key(|(_, q)| ((to_pos(q) - pos).length_sq() * 100.) as i64)
                .filter(|(_, q)| (to_pos(q) - pos).length() < 14.)
                .map(|(i, _)| i);
            if response.double_clicked() {
                if let Some(i) = near {
                    points.remove(i);
                    edited = true;
                }
                dragging = None;
            } else if let Some(i) = near {
                dragging = Some(i);
            } else {
                dragging = Some(automation_insert(&mut points, muestra, valor));
                edited = true;
            }
        } else if response.dragged() {
            if let Some(i) = dragging {
                if i < points.len() {
                    let forma = points[i].forma;
                    points.remove(i);
                    let j = automation_insert(&mut points, muestra, valor);
                    points[j].forma = forma;
                    dragging = Some(j);
                    edited = true;
                }
            }
        }
    }
    if response.drag_stopped() {
        dragging = None;
    }
    ui.ctx().data_mut(|d| d.insert_temp(drag_id, dragging));
    if edited {
        if bus == "master" {
            mix.grafo.master = points.clone();
        } else if points.is_empty() {
            mix.grafo.faders.retain(|f| f.bus != bus);
        } else if let Some(f) = mix.grafo.faders.iter_mut().find(|f| f.bus == bus) {
            f.puntos = points.clone();
        } else {
            mix.grafo.faders.push(FaderConfig {
                bus: bus.into(),
                puntos: points.clone(),
            });
        }
    }
    ui.horizontal_wrapped(|ui| {
        ui.small(format!("{} · ◆ {}", bus_label(bus), points.len()));
        if !points.is_empty() && ui.small_button("Quitar").clicked() {
            if bus == "master" {
                mix.grafo.master.clear();
            } else {
                mix.grafo.faders.retain(|f| f.bus != bus);
            }
        }
    });
}

// ------------------------------------------------------------------
// QC multicanal / LUFS / True Peak de la última entrega
// ------------------------------------------------------------------

/// Lee `mix.qc` del informe de la última entrega (medido sobre el
/// PCM entregado por el grafo) y lo pinta por canal.
pub(super) fn qc_panel(ui: &mut egui::Ui, report: &serde_json::Value) {
    let qc = &report["mix"]["qc"];
    if qc.is_null() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!(
            "QC · {}",
            qc["layout"].as_str().unwrap_or("estéreo")
        ));
        if let Some(lufs) = qc["integrated_lufs"].as_f64() {
            ui.strong(format!("{lufs:.2} LUFS"));
        }
        if let Some(tp) = qc["true_peak_dbtp"].as_f64() {
            ui.strong(format!("{tp:.2} dBTP"));
        }
        if let Some(lra) = qc["loudness_range_lu"].as_f64() {
            ui.small(format!("LRA {lra:.1} LU"));
        }
    });
    if let Some(canales) = qc["canales"].as_array() {
        for canal in canales {
            let nombre = canal["nombre"].as_str().unwrap_or("?");
            let peak = canal["peak"].as_f64().unwrap_or(0.);
            let rms = canal["rms"].as_f64().unwrap_or(0.);
            let db = |x: f64| {
                if x > 0. {
                    format!("{:.1}", 20. * x.log10())
                } else {
                    "−∞".into()
                }
            };
            ui.horizontal(|ui| {
                ui.add_sized(
                    Vec2::new(28., 14.),
                    egui::Label::new(RichText::new(nombre).small().strong()),
                );
                ui.add(
                    egui::ProgressBar::new(peak.clamp(0., 1.) as f32)
                        .desired_width(150.)
                        .text(format!("{} / {} dBFS", db(peak), db(rms))),
                );
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_sequence_studios_wheels_never_overflow() {
        for width in [80., 120., 167., 168., 200., 251., 252., 320., 460.] {
            let (cols, side) = wheel_layout(width);
            let total = cols as f32 * side + (cols - 1) as f32 * 6.;
            assert!(total <= width + 0.01, "{width}: {cols}×{side}={total}");
            assert!(side >= 24.);
        }
        assert_eq!(wheel_layout(320.).0, 3);
        assert_eq!(wheel_layout(200.).0, 2);
        assert_eq!(wheel_layout(120.).0, 1);
    }

    #[test]
    fn desktop_sequence_studios_fader_scale_round_trip() {
        assert!((gain_to_db(1.)).abs() < 1e-9);
        assert!((db_to_gain(0.) - 1.).abs() < 1e-9);
        assert_eq!(db_to_gain(FADER_BOTTOM_DB), 0.);
        assert!((db_to_gain(6.) - 1.995).abs() < 0.01);
        for db in [-48., -24., -12., -3., 0., 6.] {
            assert!((frac_to_db(db_to_frac(db)) - db).abs() < 0.05, "{db}");
            assert!((gain_to_db(db_to_gain(db)) - db).abs() < 0.05, "{db}");
        }
    }

    #[test]
    fn desktop_sequence_studios_curve_points_stay_sorted() {
        let mut p = vec![[0, 0], [1_000_000, 1_000_000]];
        assert_eq!(curve_insert(&mut p, 500_000, 600_000), Some(1));
        assert_eq!(curve_insert(&mut p, 500_000, 400_000), Some(1));
        assert_eq!(p[1], [500_000, 400_000]);
        curve_move(&mut p, 1, 2_000_000, 2_000_000);
        assert!(p[1][0] < p[2][0] && p[1][1] == 1_000_000);
        curve_move(&mut p, 1, 0, 0);
        assert!(p[1][0] > p[0][0]);
        let mut s = vec![[0, 1_000_000], [1_000_000, 1_000_000]];
        selective_insert(&mut s, 250_000, 1_500_000);
        selective_move(&mut s, 1, 0, 9_000_000);
        assert!(s[1][0] > s[0][0] && s[1][1] == 2_000_000);
        // La curva resultante compila en el motor de color.
        let mut g = VisualGrade::default();
        g.master_curve_ppm = p;
        g.selective_curves[3] = s;
        assert!(g.compile(10).unwrap().validate());
    }

    #[test]
    fn desktop_sequence_studios_neutral_lut_is_identity_and_compiles() {
        let lut = neutral_lut_cube(4);
        assert!(lut.contains("LUT_3D_SIZE 4"));
        assert_eq!(lut.lines().count(), 2 + 64);
        let program = douno_linear_render::color_program::Program::Sdr {
            nodes: vec![douno_linear_render::color_program::GradeNode::Visual {
                input: 0,
                grade: Box::default(),
            }],
            output: 1,
            lut_cube: Some(lut),
        };
        assert!(program.compile(10).unwrap().valid());
    }

    #[test]
    fn desktop_sequence_studios_eq_mapping_round_trip() {
        for (hz, db) in [(20., -18.), (150., 3.), (1000., 0.), (6500., -6.), (20000., 18.)] {
            let (fx, fy) = eq_band_to_frac(hz, db);
            let (hz2, db2) = eq_frac_to_band(fx, fy);
            assert!((hz2 / hz - 1.).abs() < 0.01, "{hz} -> {hz2}");
            assert!((db2 - db).abs() < 0.1, "{db} -> {db2}");
        }
    }

    #[test]
    fn desktop_sequence_studios_automation_points_sorted_and_valid() {
        let mut p = Vec::new();
        automation_insert(&mut p, 96_000, 0.5);
        automation_insert(&mut p, 0, 1.);
        automation_insert(&mut p, 96_000, 1.5);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].muestra, 0);
        assert_eq!(p[1].valor, 1.5);
        let mut mix = studio::sequence_audio::Mix::default();
        mix.grafo.faders.push(FaderConfig {
            bus: "dialogue".into(),
            puntos: p,
        });
        mix.grafo.sends.push(SendConfig {
            desde: "dialogue".into(),
            hacia: "effects".into(),
            ganancia: 0.5,
            tap: TapConfig::PostFader,
        });
        mix.grafo.inserts.push(InsertConfig::Restauracion {
            bus: "dialogue".into(),
            dehum: Some(Default::default()),
            deesser: Some(Default::default()),
            cantidad: vec![],
        });
        mix.grafo.inserts.push(InsertConfig::TruePeak {
            bus: "master".into(),
            ceiling_dbtp: -1.,
            lookahead_samples: 192,
            release_ms: 100.,
        });
        assert!(mix.grafo.activo());
        assert!(mix.grafo.validar().is_ok());
        // Viaja en la mezcla journalada (serialización de Mix).
        let json = serde_json::to_value(&mix).unwrap();
        let back: studio::sequence_audio::Mix = serde_json::from_value(json).unwrap();
        assert_eq!(back.grafo, mix.grafo);
    }
}
