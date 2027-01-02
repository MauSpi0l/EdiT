//! Pointer and keyboard gestures resolve to the same V2 editorial operations.
use super::*;
use studio::editorial_tools as engine;

/// Iconos monolineales de la barra de timeline: solo icono, con el
/// nombre y el atajo en el tooltip y en la etiqueta accesible.
/// Nada de quince botones con texto compitiendo con las pistas.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum IconoTimeline {
    Deshacer,
    Rehacer,
    Cortar,
    Borrar,
    CerrarHueco,
    Recorte,
    Anterior,
    Siguiente,
    Ajustar,
    Seleccion,
    Menos,
    Mas,
    Iman,
    Marcas,
    Bucle,
    MasPista,
}

/// Botón de icono sin caja en reposo: el hover aclara el fondo, el
/// estado activo (imán, bucle, recorte) se lee en acento con
/// subrayado. LUMA respira (32 px), DOUNO es denso (28 px).
pub(super) fn boton_icono(
    ui: &mut egui::Ui,
    habilitado: bool,
    activo: bool,
    etiqueta: &str,
    icono: IconoTimeline,
    luma: bool,
) -> egui::Response {
    use crate::desktop_ui::tokens;
    let lado = if luma { 32.0 } else { 28.0 };
    let (rect, respuesta) = ui.allocate_exact_size(
        Vec2::splat(lado),
        if habilitado && ui.is_enabled() {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    respuesta.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::Button,
            habilitado && ui.is_enabled(),
            activo,
            etiqueta,
        )
    });
    pintar_icono(ui, rect, habilitado && ui.is_enabled(), activo, respuesta.hovered(), icono);
    if respuesta.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(1.0),
            3.0,
            Stroke::new(2.0, tokens::ACCENT_TEXT),
            egui::StrokeKind::Outside,
        );
    }
    respuesta
}

/// Pinta un icono de la barra centrado en `rect`. También lo usan
/// los menús de icono (Marcas, + Pista) sobre su botón sin marco.
pub(super) fn pintar_icono(
    ui: &egui::Ui,
    rect: Rect,
    habilitado: bool,
    activo: bool,
    hover: bool,
    icono: IconoTimeline,
) {
    use crate::desktop_ui::tokens;
    let p = ui.painter();
    if habilitado && hover {
        p.rect_filled(rect, 4.0, tokens::HOVER);
    }
    let tinta = if !habilitado {
        tokens::DISABLED
    } else if activo {
        tokens::ACCENT_TEXT
    } else {
        tokens::MUTED
    };
    let trazo = Stroke::new(1.4, tinta);
    let c = rect.center();
    let linea = |x: f32, y: f32, u: f32, v: f32| {
        p.line_segment([c + Vec2::new(x, y), c + Vec2::new(u, v)], trazo);
    };
    match icono {
        IconoTimeline::Deshacer | IconoTimeline::Rehacer => {
            let dir = if icono == IconoTimeline::Deshacer { -1.0 } else { 1.0 };
            linea(5.0 * dir, 5.0, 5.0 * dir, -1.0);
            linea(5.0 * dir, -1.0, -2.0 * dir, -1.0);
            linea(-2.0 * dir, -1.0, -5.0 * dir, -4.0);
            linea(-2.0 * dir, -1.0, -5.0 * dir, 2.0);
        }
        IconoTimeline::Cortar => {
            // Tijera: dos hojas que se cruzan y dos anillos.
            linea(-4.0, -6.0, 4.0, 3.0);
            linea(4.0, -6.0, -4.0, 3.0);
            p.circle_stroke(c + Vec2::new(-4.5, 5.5), 2.2, trazo);
            p.circle_stroke(c + Vec2::new(4.5, 5.5), 2.2, trazo);
        }
        IconoTimeline::Borrar => {
            linea(-5.0, -4.0, 5.0, -4.0);
            linea(-3.5, -4.0, -2.5, 6.0);
            linea(3.5, -4.0, 2.5, 6.0);
            linea(-2.5, 6.0, 2.5, 6.0);
            linea(-1.5, -4.0, -1.5, -6.5);
            linea(1.5, -4.0, 1.5, -6.5);
            linea(-1.5, -6.5, 1.5, -6.5);
        }
        IconoTimeline::CerrarHueco => {
            // Dos clips y flechas que cierran el espacio entre ellos.
            p.rect_stroke(
                Rect::from_center_size(c + Vec2::new(-6.0, 0.0), Vec2::new(4.0, 11.0)),
                1.0,
                trazo,
                egui::StrokeKind::Inside,
            );
            p.rect_stroke(
                Rect::from_center_size(c + Vec2::new(6.0, 0.0), Vec2::new(4.0, 11.0)),
                1.0,
                trazo,
                egui::StrokeKind::Inside,
            );
            linea(-3.0, 0.0, 0.0, 0.0);
            linea(3.0, 0.0, 0.0, 0.0);
            linea(-1.5, -2.0, 0.0, 0.0);
            linea(1.5, -2.0, 0.0, 0.0);
        }
        IconoTimeline::Recorte => {
            // Bordes de clip: dos corchetes que se arrastran.
            linea(-6.0, -6.0, -6.0, 6.0);
            linea(-6.0, -6.0, -2.0, -6.0);
            linea(-6.0, 6.0, -2.0, 6.0);
            linea(6.0, -6.0, 6.0, 6.0);
            linea(6.0, -6.0, 2.0, -6.0);
            linea(6.0, 6.0, 2.0, 6.0);
        }
        IconoTimeline::Anterior | IconoTimeline::Siguiente => {
            let dir = if icono == IconoTimeline::Anterior { -1.0 } else { 1.0 };
            linea(6.0 * dir, -6.0, 6.0 * dir, 6.0);
            linea(-4.0 * dir, -6.0, 4.0 * dir, 0.0);
            linea(-4.0 * dir, 6.0, 4.0 * dir, 0.0);
        }
        IconoTimeline::Ajustar => {
            // Esquinas que abrazan toda la secuencia.
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                linea(6.0 * sx, 2.0 * sy, 6.0 * sx, 6.0 * sy);
                linea(2.0 * sx, 6.0 * sy, 6.0 * sx, 6.0 * sy);
            }
        }
        IconoTimeline::Seleccion => {
            // Marco de selección con el clip dentro.
            p.rect_stroke(
                Rect::from_center_size(c, Vec2::new(13.0, 10.0)),
                1.0,
                trazo,
                egui::StrokeKind::Inside,
            );
            p.rect_filled(Rect::from_center_size(c, Vec2::new(5.0, 4.0)), 0.0, tinta);
        }
        IconoTimeline::Menos => linea(-5.0, 0.0, 5.0, 0.0),
        IconoTimeline::Mas | IconoTimeline::MasPista => {
            linea(-5.0, 0.0, 5.0, 0.0);
            linea(0.0, -5.0, 0.0, 5.0);
            if icono == IconoTimeline::MasPista {
                linea(-7.0, 7.0, 7.0, 7.0);
            }
        }
        IconoTimeline::Iman => {
            // Herradura: dos patas y el arco que las une.
            linea(-4.5, 6.0, -4.5, -1.0);
            linea(4.5, 6.0, 4.5, -1.0);
            let arco: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let a = std::f32::consts::PI * i as f32 / 12.0;
                    c + Vec2::new(-4.5 * a.cos(), -1.0 - 4.5 * a.sin())
                })
                .collect();
            for par in arco.windows(2) {
                p.line_segment([par[0], par[1]], trazo);
            }
            linea(-6.5, 6.0, -2.5, 6.0);
            linea(2.5, 6.0, 6.5, 6.0);
        }
        IconoTimeline::Marcas => {
            // Bandera de marca sobre su mástil.
            linea(-4.0, -7.0, -4.0, 7.0);
            p.add(egui::Shape::convex_polygon(
                vec![
                    c + Vec2::new(-4.0, -7.0),
                    c + Vec2::new(6.0, -4.0),
                    c + Vec2::new(-4.0, -1.0),
                ],
                tinta,
                Stroke::NONE,
            ));
        }
        IconoTimeline::Bucle => {
            // Dos flechas que se persiguen en círculo.
            for giro in [0.0_f32, std::f32::consts::PI] {
                let arco: Vec<Pos2> = (0..=10)
                    .map(|i| {
                        let a = giro + 0.5 + (std::f32::consts::PI - 1.0) * i as f32 / 10.0;
                        c + Vec2::new(5.5 * a.cos(), 5.5 * a.sin())
                    })
                    .collect();
                for par in arco.windows(2) {
                    p.line_segment([par[0], par[1]], trazo);
                }
                let fin = *arco.last().unwrap();
                let a = giro + std::f32::consts::PI - 0.5;
                let tangente = Vec2::new(-a.sin(), a.cos());
                let normal = Vec2::new(a.cos(), a.sin());
                p.line_segment([fin, fin - tangente * 3.5 + normal * 2.0], trazo);
                p.line_segment([fin, fin - tangente * 3.5 - normal * 2.0], trazo);
            }
        }
    }
    if activo && habilitado {
        p.line_segment(
            [
                Pos2::new(rect.left() + 6.0, rect.bottom() - 2.0),
                Pos2::new(rect.right() - 6.0, rect.bottom() - 2.0),
            ],
            Stroke::new(2.0, tokens::ACCENT_TEXT),
        );
    }
}

/// Grupo historial de la barra: deshacer/rehacer. El resto de
/// grupos (cortar/borrar/cerrar, anterior/siguiente, zoom,
/// imán/marcas/bucle) se monta en la misma fila desde la superficie.
pub(super) fn historial(
    ui: &mut egui::Ui,
    v: &View,
    busy: bool,
    luma: bool,
    action: &mut Option<Action>,
) {
    if boton_icono(ui, !busy && v.status.undo_depth > 0, false, "Deshacer", IconoTimeline::Deshacer, luma)
        .on_hover_text("Deshacer · Ctrl+Z")
        .clicked()
    {
        *action = Some(Action::Undo);
    }
    if boton_icono(ui, !busy && v.status.redo_depth > 0, false, "Rehacer", IconoTimeline::Rehacer, luma)
        .on_hover_text("Rehacer · Ctrl+Y · Ctrl+Mayús+Z")
        .clicked()
    {
        *action = Some(Action::Redo);
    }
}

/// Borrar la selección y cerrar el hueco del cursor: las dos
/// acciones de edición que no dependen del objetivo de corte.
pub(super) fn borrar_y_cerrar(
    ui: &mut egui::Ui,
    v: &View,
    tools: &mut tools::Tools,
    active: Option<&str>,
    frame: u64,
    busy: bool,
    luma: bool,
    action: &mut Option<Action>,
    error: &mut Option<String>,
) {
    let ctx = ui.ctx().clone();
    let selection = tools.ids(active);
    let del = !busy && !selection.is_empty();
    let borrar = boton_icono(ui, del, false, "Borrar", IconoTimeline::Borrar, luma)
        .on_hover_text("Borrar selección · Supr · Incluye el audio vinculado");
    if borrar.clicked()
        || del
            && !ctx.wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete))
    {
        match engine::selection_action(&v.document, &selection, None) {
            Ok(op) => *action = Some(op),
            Err(e) => *error = Some(e.to_string()),
        }
    }
    if selection.len() > 1 {
        ui.small(format!("{}", selection.len()))
            .on_hover_text(format!("{} clips seleccionados", selection.len()));
    }
    if boton_icono(ui, !busy, false, "Cerrar hueco", IconoTimeline::CerrarHueco, luma)
        .on_hover_text("Cerrar hueco · Quita el espacio libre común en el cursor. Conserva la cama musical.")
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
    indice: &super::fluidez::Indice,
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
    let mut at = (((p.x - x0) / scale).round() as i64).clamp(0, studio::cut_room::end(v));
    if snap {
        let threshold = (8. / scale).ceil().clamp(1., 60.) as i64;
        if let Some(edge) = indice.borde_cercano(at, threshold, None) {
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
