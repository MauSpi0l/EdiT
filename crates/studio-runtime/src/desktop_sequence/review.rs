//! Review gestures share sequence coordinates, the existing index and I/O range.
use super::*;
use std::collections::BTreeMap;
type Marks = BTreeMap<u64, String>;
const AQUA: Color32 = Color32::from_rgb(85, 222, 208);

#[derive(Default)]
pub(super) struct Review {
    pub looping: bool,
    target: Option<(u64, u64)>,
    note: String,
    include_marks: bool,
}
pub(super) enum Intent {
    Mark(Option<String>),
    Quick,
    Jump(u64),
    Previous,
    Next,
    SetIn,
    SetOut,
    Clip,
    Clear,
    Toggle,
    Share(bool),
    Import,
}

fn adjacent(m: &Marks, f: u64, back: bool) -> Option<u64> {
    if back {
        m.range(..f).next_back().or_else(|| m.last_key_value())
    } else {
        m.range(f.saturating_add(1)..)
            .next()
            .or_else(|| m.first_key_value())
    }
    .map(|(&n, _)| n)
}

impl Review {
    pub fn keys(ctx: &egui::Context, program: bool) -> Option<Intent> {
        use egui::{Key as K, Modifiers as M};
        ctx.input_mut(|i| {
            if i.consume_key(M::CTRL | M::SHIFT, K::M) {
                Some(Intent::Previous)
            } else if i.consume_key(M::SHIFT, K::M) {
                Some(Intent::Next)
            } else if i.consume_key(M::NONE, K::M) {
                Some(Intent::Quick)
            } else if i.consume_key(M::NONE, K::B) {
                Some(Intent::Toggle)
            } else if program && i.consume_key(M::NONE, K::I) {
                Some(Intent::SetIn)
            } else if program && i.consume_key(M::NONE, K::O) {
                Some(Intent::SetOut)
            } else {
                None
            }
        })
    }

    /// Grupo imán/marcas/bucle de la barra: marcas es un icono que
    /// abre su menú y bucle un icono con estado. Sin botones de texto.
    pub fn menu(
        &mut self,
        ui: &mut egui::Ui,
        index: &index::Index,
        revision: u64,
        frame: u64,
        fps: f64,
        io: [u64; 2],
        intent: &mut Option<Intent>,
        luma: bool,
    ) {
        let marks = &index.markers;
        let lado = if luma { 32. } else { 28. };
        let menu = egui::menu::menu_custom_button(
            ui,
            egui::Button::new("")
                .frame(false)
                .min_size(Vec2::splat(lado)),
            |ui| components::menu_acotado(ui, |ui| {
            ui.set_width(256.);
            if self.target != Some((revision, frame)) {
                self.target = Some((revision, frame));
                self.note = marks.get(&frame).cloned().unwrap_or_default();
            }
            ui.horizontal(|ui| {
                ui.colored_label(AQUA, transport::time(frame, fps));
                ui.small(if marks.len() == 1 {
                    "1 marca".to_owned()
                } else {
                    format!("{} marcas", marks.len())
                });
            });
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.note)
                    .hint_text("Nota del fotograma")
                    .desired_width(f32::INFINITY),
            );
            let name = self.note.trim();
            let exists = marks.contains_key(&frame);
            let valid = name.len() <= 160 && (!exists || !name.is_empty());
            ui.horizontal(|ui| {
                let text = if exists { "Renombrar" } else { "Añadir marca" };
                if valid
                    && (ui.button(text).clicked()
                        || r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    *intent = Some(if name.is_empty() {
                        Intent::Quick
                    } else {
                        Intent::Mark(Some(name.into()))
                    });
                    ui.close_menu();
                }
                if exists && ui.button("Eliminar marca").clicked() {
                    *intent = Some(Intent::Mark(None));
                    ui.close_menu();
                }
            });
            if !valid {
                ui.colored_label(Color32::LIGHT_RED, "Escribe una nota de hasta 160 bytes.");
            }
            if !marks.is_empty() {
                mark_list(ui, marks, frame, fps, intent);
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .button("Crear revisión")
                    .on_hover_text(
                        "Guarda una página HTML para revisar el MP4 sin subirlo a internet.",
                    )
                    .clicked()
                {
                    *intent = Some(Intent::Share(self.include_marks));
                    self.include_marks = false;
                    ui.close_menu();
                }
                if ui.button("Recibir notas").on_hover_text(
                    "Abre un archivo .editmarks para elegir los comentarios que quieres añadir."
                ).clicked() {
                    *intent = Some(Intent::Import);
                    ui.close_menu();
                }
            });
            if !marks.is_empty() {
                ui.checkbox(&mut self.include_marks, "Incluir marcas en la página");
            }
            ui.separator();
            ui.small("Intervalo de revisión y de audio");
            ui.horizontal(|ui| {
                let [a, b] = io;
                if ui
                    .button(format!("I   {}", transport::time(a, fps)))
                    .on_hover_text("Fijar entrada en el cursor")
                    .clicked()
                {
                    *intent = Some(Intent::SetIn);
                }
                if ui
                    .button(format!("O   {}", transport::time(b.saturating_sub(1), fps)))
                    .on_hover_text("Fijar salida en el cursor")
                    .clicked()
                {
                    *intent = Some(Intent::SetOut);
                }
            });
            ui.horizontal(|ui| {
                if ui.button("Usar clip").clicked() {
                    *intent = Some(Intent::Clip);
                    ui.close_menu();
                }
                if ui.button("Todo el montaje").clicked() {
                    *intent = Some(Intent::Clear);
                    ui.close_menu();
                }
            });
            }),
        );
        menu.response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "Marcas")
        });
        timeline::pintar_icono(
            ui,
            menu.response.rect,
            ui.is_enabled(),
            false,
            menu.response.hovered(),
            timeline::IconoTimeline::Marcas,
        );
        menu.response
            .on_hover_text("Marcas · M añade marca · Mayús+M siguiente");
        if timeline::boton_icono(
            ui,
            true,
            self.looping,
            "Bucle",
            timeline::IconoTimeline::Bucle,
            luma,
        )
        .on_hover_text("Bucle · B · Repetir entre entrada y salida en Programa. Espacio inicia o pausa.")
        .clicked()
        {
            *intent = Some(Intent::Toggle);
        }
    }
}

fn mark_list(ui: &mut egui::Ui, marks: &Marks, frame: u64, fps: f64, intent: &mut Option<Intent>) {
    ui.separator();
    ui.horizontal(|ui| {
        if ui
            .button("Anterior")
            .on_hover_text("Ctrl+Mayús+M")
            .clicked()
        {
            *intent = Some(Intent::Previous);
            ui.close_menu();
        }
        if ui.button("Siguiente").on_hover_text("Mayús+M").clicked() {
            *intent = Some(Intent::Next);
            ui.close_menu();
        }
    });
    egui::ScrollArea::vertical()
        .max_height(132.)
        .show(ui, |ui| {
            for (&n, name) in marks {
                let r = ui.add(
                    egui::Button::new(format!("{}   {name}", transport::time(n, fps)))
                        .truncate()
                        .selected(n == frame)
                        .frame(false),
                );
                if r.on_hover_text(name).clicked() {
                    *intent = Some(Intent::Jump(n));
                    ui.close_menu();
                }
            }
        });
}

impl Workspace {
    pub(super) fn review_gesture(
        &mut self,
        intent: Intent,
        seek: &mut bool,
        change: &mut Option<Action>,
    ) {
        let Some(v) = &self.view else { return };
        let len = v.document.sequence.frames as u64;
        let marks = &self.index.markers;
        let frame = self.frame;
        use Intent::*;
        match intent {
            Share(include) => return self.share_review(include),
            Import => return self.pick_notes(),
            Quick | Mark(_) => {
                if self.has_unsaved_clip() || self.panel.desk.live || self.scene_draft.viewing() {
                    self.room.error =
                        Some("Aplica o descarta el ajuste antes de modificar las marcas.".into());
                    return;
                }
                let text = if let Mark(note) = intent {
                    note
                } else {
                    if let Some(s) = marks.get(&frame) {
                        self.room.notice = Some(format!("{s} · Abre Marcas para editarla"));
                        return;
                    }
                    Some(format!(
                        "Marca · {}",
                        transport::time(
                            frame,
                            v.document.sequence.profile.fps.num as f64
                                / v.document.sequence.profile.fps.den as f64
                        )
                    ))
                };
                *change = Some(Action::Edit {
                    ops: vec![Edit::IndexMarker { frame, text }],
                });
                return;
            }
            Previous | Next | Jump(_) => {
                let target = if let Jump(n) = intent {
                    Some(n)
                } else {
                    adjacent(marks, frame, matches!(intent, Previous))
                };
                if let Some(n) = target.filter(|&n| n < len) {
                    self.frame = n;
                    *seek = true;
                    self.room.notice = marks.get(&n).cloned();
                } else {
                    self.room.notice =
                        Some("Pulsa M para marcar el primer fotograma de interés".into());
                }
                return;
            }
            SetIn => {
                self.audio_start = frame;
                self.audio_end = self.audio_end.max(frame + 1);
            }
            SetOut => {
                self.audio_end = frame + 1;
                self.audio_start = self.audio_start.min(frame);
            }
            Clear => {
                self.audio_start = 0;
                self.audio_end = len;
                self.room.review.looping = false;
            }
            Clip => {
                let id = self.aux_selection.as_ref().or(self.selection.as_ref());
                if let Some(item) = v
                    .document
                    .sequence
                    .tracks
                    .iter()
                    .flat_map(|t| &t.items)
                    .find(|i| Some(&i.id) == id)
                {
                    self.audio_start = item.timeline.start.ticks as u64;
                    self.audio_end = item.timeline.end_exclusive.ticks as u64;
                    self.frame = self.audio_start;
                    *seek = true;
                } else {
                    self.room.notice = Some("Selecciona un clip en la línea de tiempo".into());
                    return;
                }
            }
            Toggle => {
                self.room.review.looping = !self.room.review.looping;
            }
        }
        self.room.player = None;
        self.room.notice = Some(format!(
            "{} · {} · Espacio para reproducir",
            if self.room.review.looping {
                "Bucle"
            } else {
                "Intervalo"
            },
            if self.audio_end - self.audio_start == 1 {
                "1 fotograma".to_owned()
            } else {
                format!("{} fotogramas", self.audio_end - self.audio_start)
            }
        ));
    }
}

/// Only visible markers need hit testing. Clicking a flag jumps to its exact
/// frame even when a single screen pixel represents many frames.
pub(super) fn ruler(
    ui: &egui::Ui,
    r: Rect,
    x0: f32,
    scale: f32,
    marks: &Marks,
    range: [u64; 2],
    show: bool,
) -> Option<u64> {
    if !r.is_positive() {
        return None;
    }
    let p = ui.painter().with_clip_rect(r);
    let x = |n: u64| x0 + n as f32 * scale;
    if show {
        let [a, b] = range;
        let seg = Rect::from_min_max(egui::pos2(x(a), r.top()), egui::pos2(x(b), r.bottom()));
        p.rect_filled(seg, 0., Color32::from_rgba_unmultiplied(91, 190, 246, 28));
        p.hline(seg.x_range(), r.top() + 1., Stroke::new(2., AQUA));
        for f in range {
            p.vline(x(f), r.y_range(), Stroke::new(2., AQUA));
        }
    }
    let first = ((r.left() - x0 - 6.) / scale).max(0.) as u64;
    let last = ((r.right() - x0 + 6.) / scale).max(0.) as u64;
    let mut hovered = None;
    for (&n, label) in marks.range(first..=last) {
        let pos = egui::pos2(x(n), r.bottom() - 6.);
        let v = Vec2::new(5., 0.);
        let h = Vec2::new(0., 5.);
        let hit =
            ui.rect_contains_pointer(Rect::from_center_size(pos, Vec2::splat(13.)).intersect(r));
        let fill = if hit { Color32::WHITE } else { AQUA };
        p.add(egui::Shape::convex_polygon(
            vec![pos - h, pos + v, pos + h, pos - v],
            fill,
            Stroke::new(1., Color32::BLACK),
        ));
        if hit {
            hovered = Some((n, label));
        }
    }
    if let Some((n, name)) = hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        egui::show_tooltip_at_pointer(ui.ctx(), ui.layer_id(), ui.id().with("mark-label"), |ui| {
            ui.label(name);
        });
        Some(n)
    } else {
        None
    }
}

#[test]
fn nearest_marker_wraps_in_both_directions() {
    let m = Marks::from([(10, "one".into()), (44, "two".into()), (51, "three".into())]);
    assert_eq!(adjacent(&m, 44, true), Some(10));
    assert_eq!(adjacent(&m, 44, false), Some(51));
    assert_eq!(adjacent(&m, 51, false), Some(10));
    assert_eq!(adjacent(&m, 10, true), Some(51));
    assert_eq!(adjacent(&Marks::new(), 10, true), None);
}
