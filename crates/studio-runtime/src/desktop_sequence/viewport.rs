//! Timeline coordinates are always in sequence frames. The viewport moves,
//! never the edit points. Manual panning is retained while paused.
use super::*;
use std::collections::BTreeSet;

pub(super) const LABEL: f32 = 72.;
const MIN_ZOOM: f32 = 0.00001;
const MAX_ZOOM: f32 = 64.;

#[derive(Default)]
pub(super) struct Navigation {
    pub offset: f32,
    pub last_frame: Option<u64>,
    focus: Option<f32>,
    last_fit: Option<f32>,
}

fn scale_for(width: f32, frames: i64) -> f32 {
    (width.max(1.) / frames.max(1) as f32).clamp(MIN_ZOOM, MAX_ZOOM)
}

/// Alto del visor reclamando el cromo que la cabecera de texto ya
/// no ocupa: la cabecera de una fila (28 px) sustituye a la reserva
/// histórica de 72, y esos píxeles van a la imagen, no a una banda
/// muerta bajo el visor. Nunca supera el alto que manda el aspecto
/// (más sería solo negro) y se cuantiza a 8 px para que microcambios
/// de panel no muevan el visor: protagonista y estable.
pub(super) fn alto_visor(ancho: f32, alto_base: f32, aspecto: f32, reclamo: f32) -> f32 {
    let aspecto = if aspecto.is_finite() && aspecto > 0.1 {
        aspecto
    } else {
        16.0 / 9.0
    };
    let por_aspecto = ancho.max(80.0) / aspecto;
    let alto = (alto_base + reclamo.max(0.0)).min(por_aspecto).max(120.0_f32.min(por_aspecto));
    (alto / 8.0).floor() * 8.0
}

fn focus_range(v: &View, ids: &BTreeSet<String>) -> Option<(i64, i64)> {
    let items = v.document.sequence.tracks.iter().flat_map(|t| &t.items);
    items
        .filter(|i| ids.contains(&i.id))
        .map(|i| (i.timeline.start.ticks, i.timeline.end_exclusive.ticks))
        .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
}

impl Navigation {
    pub fn controls(
        &mut self,
        ui: &mut egui::Ui,
        zoom: &mut f32,
        fit: &mut bool,
        width: f32,
        v: &View,
        ids: &BTreeSet<String>,
        frame: u64,
        luma: bool,
    ) {
        let ctx = ui.ctx().clone();
        let key = |m, k| {
            !ctx.wants_keyboard_input()
                && !ctx.is_using_pointer()
                && ctx.input_mut(|i| i.consume_key(m, k))
        };
        use egui::{Key as K, Modifiers as M};
        let space = (width - LABEL - 30.).max(1.);
        let full = scale_for(space, v.document.sequence.frames);
        let minimum = (full * 0.5).max(MIN_ZOOM);
        // Keep a fitted timeline fitted on resize. Never override a manual zoom.
        if self.last_fit.replace(full) == Some(*zoom) {
            *zoom = full;
        }
        // Grupo zoom de la barra: iconos sin texto, atajos intactos.
        use super::timeline::{boton_icono, IconoTimeline as Icono};
        let whole = boton_icono(ui, true, false, "Ajustar", Icono::Ajustar, luma)
            .on_hover_text("Ajustar · Mayús+Z · Ver toda la secuencia")
            .clicked()
            || key(M::SHIFT, K::Z)
            || *fit;
        *fit = false;
        let selected = boton_icono(ui, !ids.is_empty(), false, "Selección", Icono::Seleccion, luma)
            .on_hover_text("Selección · Z · Ampliar los clips seleccionados")
            .clicked()
            || key(M::NONE, K::Z);
        let old = *zoom;
        if boton_icono(ui, true, false, "Alejar", Icono::Menos, luma)
            .on_hover_text("Alejar · −")
            .clicked()
            || key(M::NONE, K::Minus)
        {
            *zoom *= 0.5;
        }
        ui.spacing_mut().slider_width = if luma { 72. } else { 56. };
        ui.add(
            egui::Slider::new(zoom, minimum..=MAX_ZOOM)
                .logarithmic(true)
                .show_value(false),
        )
        .on_hover_text("Zoom en el cabezal");
        if boton_icono(ui, true, false, "Acercar", Icono::Mas, luma)
            .on_hover_text("Acercar · +")
            .clicked()
            || key(M::NONE, K::Plus)
            || key(M::NONE, K::Equals)
            || key(M::SHIFT, K::Plus)
        {
            *zoom *= 2.;
        }
        *zoom = zoom.clamp(minimum, MAX_ZOOM);
        if whole {
            *zoom = full;
            self.focus = Some(0.);
        } else if let Some((a, b)) = selected.then(|| focus_range(v, ids)).flatten() {
            *zoom = scale_for(space * 0.86, b - a);
            self.focus = Some(((a + b) as f32 * 0.5 * *zoom - space * 0.5).max(0.));
        } else if old != *zoom {
            self.focus = Some((frame as f32 * *zoom - space * 0.5).max(0.));
        }
    }
    fn offset_for(&mut self, frame: u64, scale: f32, width: f32, dragging: bool) -> Option<f32> {
        let moved = self.last_frame.replace(frame) != Some(frame);
        if let Some(left) = self.focus.take() {
            return Some(left);
        }
        if !moved || dragging {
            return None;
        }
        let x = frame as f32 * scale;
        let space = (width - LABEL - 24.).max(1.);
        let relative = x - self.offset;
        if relative < 0. {
            Some((x - space * 0.82).max(0.))
        } else if relative > space {
            Some(x - space * 0.18)
        } else {
            None
        }
    }
    pub fn scroll(
        &mut self,
        frame: u64,
        scale: f32,
        width: f32,
        dragging: bool,
    ) -> egui::ScrollArea {
        let area = egui::ScrollArea::both()
            .auto_shrink([false, false])
            .drag_to_scroll(false);
        if let Some(offset) = self.offset_for(frame, scale, width, dragging) {
            area.horizontal_scroll_offset(offset)
        } else {
            area
        }
    }
}

// Skip labels when zoomed out. Always bound painting to the visible interval.
fn ruler_step(scale: f32, fps: f64) -> i64 {
    let base = fps.round().max(1.) as i64;
    // Within a second, favor regular divisions of the non-drop counter.
    for frames in [1, 2, 3, 4, 5, 6, 8, 10, 12, 15, 20, 24, 25, 30] {
        if base % frames == 0 && frames as f32 * scale >= 85. {
            return frames;
        }
    }
    for seconds in [
        1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 14400, 43200, 86400,
    ] {
        let frames = base * seconds;
        if frames as f32 * scale >= 85. {
            return frames;
        }
    }
    base * (((85. / scale) as f64 / base as f64).ceil() as i64)
}

pub fn ruler(p: &egui::Painter, r: Rect, x0: f32, scale: f32, fps: f64, end: i64) {
    let step = ruler_step(scale, fps);
    let small = [10, 5, 4, 3, 2, 1]
        .into_iter()
        .find(|n| step % n == 0 && step as f32 * scale / *n as f32 >= 9.)
        .unwrap_or(1);
    let tick = step / small;
    let first = (((r.left() - x0) / scale).max(0.) as i64 / tick) * tick;
    let last = (((r.right() - x0) / scale).ceil() as i64).min(end);
    let ink = crate::desktop_quality::ruler_text();
    for f in (first..=last).step_by(tick as usize) {
        let x = x0 + f as f32 * scale;
        let major = f % step == 0;
        let height = if major {
            9.
        } else if (f / tick) % 5 == 0 {
            6.
        } else {
            3.
        };
        let bottom = egui::pos2(x, r.bottom());
        p.line_segment(
            [bottom - egui::vec2(0., height), bottom],
            Stroke::new(1., ink.gamma_multiply(0.7)),
        );
        if major && x >= r.left() - 1. && x + 75. <= r.right() {
            p.text(
                egui::pos2(x + 3., r.top() + 1.),
                egui::Align2::LEFT_TOP,
                transport::time(f as u64, fps),
                egui::FontId::monospace(10.5),
                ink,
            );
        }
    }
}

pub fn linked(p: &egui::Painter, r: Rect) {
    let center = r.intersect(p.clip_rect()).left_center();
    let stroke = Stroke::new(1.4, crate::desktop_ui::tokens::ACCENT_TEXT);
    for dy in [-2.5, 2.5] {
        p.rect_stroke(
            Rect::from_center_size(center + Vec2::new(6., dy), Vec2::new(5., 8.)),
            2.,
            stroke,
            egui::StrokeKind::Inside,
        );
    }
}

pub fn clip_title(
    p: &egui::Painter,
    rect: Rect,
    name: String,
    frames: i64,
    fps: f64,
    highlight: bool,
) {
    let r = rect.intersect(p.clip_rect());
    if r.width() < 22. {
        return;
    }
    let color = if highlight {
        crate::desktop_ui::tokens::ACCENT_TEXT
    } else {
        Color32::WHITE
    };
    let mut left = r;
    let pad = if highlight { 10. } else { 5. };
    if r.width() > 138. {
        let tc = transport::time(frames as u64, fps);
        let text = tc.strip_prefix("00:").unwrap_or(&tc);
        p.with_clip_rect(r).text(
            r.right_top() + Vec2::new(-pad, 8.),
            egui::Align2::RIGHT_CENTER,
            text,
            egui::FontId::monospace(10.),
            color.gamma_multiply(0.94),
        );
        left.max.x -= pad + 52.;
    }
    p.with_clip_rect(left).text(
        r.left_top() + Vec2::new(pad, 8.),
        egui::Align2::LEFT_CENTER,
        name,
        egui::FontId::proportional(11.5),
        Color32::WHITE,
    );
}

pub fn grips(p: &egui::Painter, r: Rect, enabled: bool) {
    if !enabled || r.width() < 24. {
        return;
    }
    for x in [r.left() + 4., r.right() - 4.] {
        let center = egui::pos2(x, r.center().y);
        p.rect_filled(
            Rect::from_center_size(center, egui::vec2(6., 17.)),
            2.,
            Color32::from_black_alpha(162),
        );
        p.rect_filled(
            Rect::from_center_size(center, egui::vec2(2., 11.)),
            1.,
            crate::desktop_ui::accent(),
        );
    }
}

pub fn ghost(p: &egui::Painter, r: Rect, at: Pos2, d: &Drag, duration: i64, fps: f64) {
    let accent = if d.valid {
        crate::desktop_ui::accent()
    } else {
        Color32::from_rgb(255, 124, 126)
    };
    p.rect_filled(r, 3., accent.linear_multiply(0.28));
    p.rect_stroke(r, 3., Stroke::new(1.5, accent), egui::StrokeKind::Inside);
    let delta = d.candidate - if d.edge == 1 { d.end } else { d.start };
    let kind = match d.edge {
        -1 => "Entrada",
        1 => "Salida",
        _ => "Mover",
    };
    let title = if d.valid {
        format!(
            "{}   {}  {:+} f   ·   Duración {}",
            d.destination,
            kind,
            delta,
            transport::time(duration as u64, fps)
        )
    } else {
        "Fuera de pista".into()
    };
    let text = p.layout_no_wrap(title, egui::FontId::monospace(11.), accent);
    let size = text.size() + egui::vec2(16., 8.);
    let clip = p.clip_rect();
    let x = (at.x - size.x * 0.5)
        .min(clip.right() - size.x)
        .max(clip.left());
    let y = (r.top() - size.y - 3.).max(clip.top());
    let badge = Rect::from_min_size(egui::pos2(x, y), size);
    p.rect_filled(badge, 4., Color32::from_rgb(19, 22, 28));
    p.galley(badge.min + egui::vec2(8., 4.), text, accent);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_stationary_cursor_never_undoes_manual_scrolling() {
        let mut nav = Navigation {
            offset: 1500.,
            last_frame: Some(12),
            focus: None,
            last_fit: None,
        };
        assert_eq!(nav.offset_for(12, 3., 1100., false), None);
        assert_eq!(nav.offset_for(0, 3., 1100., false), Some(0.));
        assert_eq!(nav.offset_for(1900, 3., 1100., true), None);
        let left = nav.offset_for(1901, 3., 1100., false).unwrap();
        assert!((0.0..1004.).contains(&(1901. * 3. - left)));
    }
    #[test]
    fn visor_reclama_el_cromo_sin_superar_el_aspecto() {
        // Limitado por alto: el reclamo va a la imagen.
        assert_eq!(alto_visor(1600., 400., 16. / 9., 40.), 440.);
        // Limitado por ancho/aspecto: más alto sería solo negro.
        assert_eq!(alto_visor(800., 448., 16. / 9., 40.), 448.);
        // Vertical: manda el alto disponible más el reclamo.
        assert_eq!(alto_visor(800., 400., 9. / 16., 40.), 440.);
        // Cuantizado a 8 px y con suelo útil.
        assert_eq!(alto_visor(803., 401., 16. / 9., 40.) % 8.0, 0.0);
        assert!(alto_visor(800., 40., 16. / 9., 0.) >= 120.0);
    }
    #[test]
    fn ruler_density_is_bounded_for_long_timelines() {
        for frames in [1, 600, 240_000, 8_000_000, 72_000_000] {
            let scale = scale_for(1100., frames);
            assert!(ruler_step(scale, 30.) as f32 * scale >= 85.);
            assert!(frames as f32 * scale <= 1101.);
        }
    }
}
