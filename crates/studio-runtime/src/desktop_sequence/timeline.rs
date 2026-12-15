//! Pointer and keyboard gestures resolve to the same V2 editorial operations.
use super::*;
use studio::editorial_tools as engine;

pub(super) fn bar(
    ui: &mut egui::Ui,
    v: &View,
    tools: &mut tools::Tools,
    active: Option<&str>,
    frame: u64,
    busy: bool,
    action: &mut Option<Action>,
    error: &mut Option<String>,
) {
    let ctx = ui.ctx().clone();
    let key = |key: egui::Key| {
        !ctx.wants_keyboard_input() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key))
    };
    if ui
        .add_enabled(
            !busy && v.status.undo_depth > 0,
            egui::Button::new("Deshacer"),
        )
        .clicked()
    {
        *action = Some(Action::Undo);
    }
    if ui
        .add_enabled(
            !busy && v.status.redo_depth > 0,
            egui::Button::new("Rehacer"),
        )
        .clicked()
    {
        *action = Some(Action::Redo);
    }
    let selection = tools.ids(active);
    let del = !busy && !selection.is_empty();
    if ui
        .add_enabled(del, egui::Button::new("Borrar"))
        .on_hover_text("Supr · Incluye el audio vinculado")
        .clicked()
        || del && key(egui::Key::Delete)
    {
        match engine::selection_action(&v.document, &selection, None) {
            Ok(op) => *action = Some(op),
            Err(e) => *error = Some(e.to_string()),
        }
    }
    if selection.len() > 1 {
        ui.small(format!("{} clips", selection.len()));
    }
    if ui
        .add_enabled(!busy, egui::Button::new("Cerrar hueco"))
        .on_hover_text("Quita el espacio libre común en el cursor. Conserva la cama musical.")
        .clicked()
    {
        let gap = engine::common_gaps(&v.document, true)
            .into_iter()
            .find(|g| (g[0]..g[1]).contains(&(frame as i64)));
        if let Some(g) = gap {
            *action = Some(Action::Edit {
                ops: vec![Edit::Assembly {
                    prefix: format!("gap-{}", v.status.revision),
                    cuts: vec![],
                    remove: vec![g],
                }],
            });
        } else {
            *error = Some("Coloca el cursor en un hueco común de las pistas.".into());
        }
    }
}
pub(super) fn drop_here(
    ui: &egui::Ui,
    v: &View,
    bin: &library::Library,
    track: &str,
    row: Rect,
    x0: f32,
    scale: f32,
    snap: bool,
) -> Option<Result<(String, Action)>> {
    bin.drag.as_deref()?;
    let (p, released) = ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_released()));
    let p = p?;
    if p.x < x0 || !row.intersect(ui.clip_rect()).contains(p) {
        return None;
    }
    let seq = &v.document.sequence;
    let mut at = (((p.x - x0) / scale).round() as i64).clamp(0, studio::cut_room::end(v));
    if snap {
        let threshold = (8. / scale).ceil().clamp(1., 60.) as i64;
        if let Some(edge) = seq
            .tracks
            .iter()
            .flat_map(|t| &t.items)
            .flat_map(|i| [i.timeline.start.ticks, i.timeline.end_exclusive.ticks])
            .chain([0])
            .filter(|&n| (at - n).abs() <= threshold)
            .min_by_key(|&n| (at - n).abs())
        {
            at = edge;
        }
    }
    let r = Rect::from_min_size(
        egui::pos2(x0 + at as f32 * scale, row.top() + 2.),
        egui::vec2(
            (bin.output.saturating_sub(bin.input) as f32 * scale).max(2.),
            row.height() - 4.,
        ),
    );
    let accent = crate::desktop_ui::accent();
    ui.painter().rect_filled(r, 3., accent.linear_multiply(0.3));
    ui.painter()
        .rect_stroke(r, 3., Stroke::new(1.5, accent), egui::StrokeKind::Inside);
    released.then(|| bin.placement(v, track, at))
}

impl Workspace {
    pub(super) fn clicked(&mut self, ctx: &egui::Context, id: String, aux: bool) -> Option<String> {
        if ctx.input(|i| i.modifiers.shift || i.modifiers.command || i.modifiers.ctrl) {
            if let Some(v) = &self.view {
                let current = self.aux_selection.as_deref().or(self.selection.as_deref());
                let Some(next) = self.tools.toggle(v, current, id.clone()) else {
                    self.selection = None;
                    self.aux_selection = None;
                    return None;
                };
                self.select(next.clone());
                if self.selection.is_none() {
                    return self.select_aux(next);
                }
            }
        } else {
            self.tools.clear_selection();
            if aux {
                return self.select_aux(id);
            }
            // Scrubbing inside the same clip must preserve its unapplied motion/color.
            if self.aux_selection.is_some() || self.selection.as_deref() != Some(id.as_str()) {
                self.select(id);
            }
        }
        None
    }
}

/// Independent audio moves keep the original asset, clip ID, mix binding and sample clock.
/// Removing and reinserting is a single validated journal transaction.
pub(super) fn sound_edit(v: &View, d: &Drag) -> Result<Option<Action>> {
    let seq = &v.document.sequence;
    let item = seq
        .tracks
        .iter()
        .filter(|t| t.id == d.track && t.role == Role::Dialogue)
        .flat_map(|t| &t.items)
        .find(|i| i.id == d.id)
        .ok_or("Selecciona audio independiente")?;
    let Source::Media(k) = &item.source else {
        return Err("Solo audio importado".into());
    };
    if item.locked || item.linked_group.is_some() || !item.effects.is_empty() {
        return Err("Usa el clip de video para mover el grupo vinculado".into());
    }
    let start = if d.edge == 1 { d.start } else { d.candidate };
    let end = match d.edge {
        1 => d.candidate,
        -1 => d.end,
        _ => start + (d.end - d.start),
    };
    if start == d.start && end == d.end && d.track == d.destination {
        return Ok(None);
    }
    let mut source_start = item.source_range.start.ticks;
    if d.edge == -1 {
        let c = studio::timebase::Clock::new(seq.profile.fps)?;
        source_start +=
            c.boundary(start.try_into()?)? as i64 - c.boundary(d.start.try_into()?)? as i64;
    }
    let ops = vec![
        Edit::RemoveAudio { id: d.id.clone() },
        Edit::InsertAudio {
            id: d.id.clone(),
            asset: k.clone(),
            track: d.destination.clone(),
            start_frame: start,
            frames: end - start,
            source_start,
        },
    ];
    Ok(Some(Action::Edit { ops }))
}

use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Marquee {
    origin: Option<Pos2>,
    area: Option<Rect>,
    ids: BTreeSet<String>,
    finished: bool,
}

impl Marquee {
    pub(super) fn start(&mut self, ui: &egui::Ui, bounds: Rect, enabled: bool) -> Option<Pos2> {
        self.area = None;
        self.finished = false;
        self.ids.clear();
        if !enabled || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.origin = None;
            return None;
        }
        let res = ui.interact(
            bounds,
            ui.id().with("box-select"),
            egui::Sense::click_and_drag(),
        );
        if res.clicked() {
            return res.interact_pointer_pos();
        }
        if res.drag_started_by(egui::PointerButton::Primary) {
            self.origin = ui.input(|i| i.pointer.press_origin());
        }
        let p = self.origin?;
        if let Some(to) = res.interact_pointer_pos() {
            self.area = Some(
                Rect::from_two_pos(p, to)
                    .intersect(ui.clip_rect())
                    .intersect(bounds),
            );
        }
        self.finished = res.drag_stopped_by(egui::PointerButton::Primary);
        if self.finished || !ui.input(|i| i.pointer.primary_down()) {
            self.origin = None;
        }
        None
    }
    pub(super) fn include(
        &mut self,
        v: &View,
        t: &Role,
        i: &douno_core::project_v2::Item,
        r: Rect,
        locked: bool,
    ) {
        if locked || i.locked || *t == Role::Music || !self.area.is_some_and(|a| a.intersects(r)) {
            return;
        }
        if *t == Role::Dialogue && i.linked_group.is_some() {
            for track in v
                .document
                .sequence
                .tracks
                .iter()
                .filter(|t| t.role == Role::Video)
            {
                if let Some(owner) = track
                    .items
                    .iter()
                    .find(|p| p.linked_group == i.linked_group)
                {
                    if !owner.locked && !engine::track_locked(&v.document, &track.id) {
                        self.ids.insert(owner.id.clone());
                    }
                    return;
                }
            }
        }
        self.ids.insert(i.id.clone());
    }
    pub(super) fn finish(&mut self, p: &egui::Painter) -> Option<BTreeSet<String>> {
        let r = self.area?;
        let ink = crate::desktop_ui::accent();
        p.rect_filled(r, 2., ink.linear_multiply(0.16));
        p.rect_stroke(r, 2., Stroke::new(1., ink), egui::StrokeKind::Inside);
        if !self.finished {
            return None;
        }
        Some(std::mem::take(&mut self.ids))
    }
}
impl Workspace {
    pub(super) fn select_box(&mut self, ctx: &egui::Context, mut ids: BTreeSet<String>) {
        if ctx.input(|i| i.modifiers.ctrl || i.modifiers.shift) {
            ids.extend(
                self.tools
                    .ids(self.aux_selection.as_deref().or(self.selection.as_deref())),
            );
        }
        if ids.len() > 64 {
            self.room.error = Some("Selecciona hasta 64 clips por operación.".into());
            return;
        }
        self.aux_selection = None;
        self.selection = None;
        self.kinetic_edit = None;
        self.panel.desk.live = false;
        self.panel.desk.playing = None;
        if let Some(id) = ids.first() {
            self.select(id.clone());
            if self.selection.is_none() {
                self.select_aux(id.clone());
            }
        }
        if let Some(v) = &self.view {
            self.tools.set_selection(v, ids);
        }
    }
}
