//! Compare a pending inspector edit against the saved timeline, without
//! publishing it to the journal. An in-flight render is never queued twice.
use super::*;
use crate::desktop_contextual::Section;
use studio::timeline_effects::Motion;

#[derive(Default)]
pub(super) struct Trial {
    pub saved: Motion,
    pub shown: Option<Edit>,
    pub before: bool,
    pub split: bool,
    pub clean: bool,
    pub reference: Option<egui::TextureHandle>,
    pub fraction: Option<f32>,
    pub reference_pixels: Option<([usize; 2], Vec<u8>)>,
}

impl Workspace {
    pub(super) fn has_unsaved_clip(&self) -> bool {
        self.layers.pending().is_some()
            || self.selection.as_ref().is_some_and(|id| {
                self.room.trial.saved != self.motion || self.grade_draft.changed_sdr(id).is_some()
            })
    }
    fn trial_allowed(&self) -> bool {
        self.room.player.is_none()
            && self.aux_selection.is_none()
            && !self.room.source.active
            && matches!(self.room.page, Page::Color | Page::Edit)
            && matches!(self.mode, preview::Mode::Fast | preview::Mode::GpuPreview)
            && !self.panel.desk.live
            && !self.scene_draft.viewing()
            && self.solo_video.is_none()
            && self.drag.is_none()
            && self.graphic_gesture.is_none()
    }
    fn layer_active(&self) -> bool {
        self.room.page == Page::Color && self.layers.open && self.aux_selection.is_none()
    }

    fn can_compare(&self) -> bool {
        if self.layer_active() {
            self.trial_allowed() && !self.deliver_pq && self.layers.valid_preview().is_some()
        } else {
            self.trial_item().is_some()
        }
    }

    fn trial_item(&self) -> Option<(&str, &str)> {
        if !self.trial_allowed() {
            return None;
        }
        let id = self.selection.as_deref()?;
        let v = self.view.as_ref()?;
        let item = v
            .document
            .sequence
            .tracks
            .iter()
            .flat_map(|t| &t.items)
            .find(|i| {
                i.id == id
                    && !i.locked
                    && (i.timeline.start.ticks..i.timeline.end_exclusive.ticks)
                        .contains(&(self.frame as i64))
            })?;
        let Source::Media(source) = &item.source else {
            return None;
        };
        match self.inspector_tab {
            Section::Edit | Section::Motion if self.motion != self.room.trial.saved => {
                Some((id, source))
            }
            Section::Color if self.grade_draft.changed_sdr(id).is_some() => Some((id, source)),
            _ => None,
        }
    }
    pub(super) fn compare_clip(&mut self, ui: &mut egui::Ui) {
        if self.has_unsaved_clip() && self.can_compare() {
            let before = self.room.trial.before;
            if components::pestana_texto(
                ui,
                before,
                if before { "Ver cambio" } else { "Ver original" },
                28.,
                12.5,
                false,
            )
            .on_hover_text("Comparar con el último ajuste guardado")
            .clicked()
            {
                self.room.trial.before = !before;
                self.room.trial.split = false;
            }
            if !before && self.room.trial.reference.is_some() &&
                components::pestana_texto(ui,self.room.trial.split,"Dividir",28.,12.5,false)
                    .on_hover_text("Arrastra la línea para comparar el mismo fotograma · doble clic para centrar").clicked(){
                self.room.trial.split = !self.room.trial.split;
            }
            ui.small(if before {
                "Original"
            } else if self.waiting {
                "Calculando…"
            } else {
                "Borrador"
            });
        }
    }
    pub(super) fn wipe(&mut self, ui: &mut egui::Ui, dst: Rect) {
        if !self.room.trial.split
            || self.waiting
            || self.work.is_some()
            || self.shown != Some(self.frame)
            || self.room.trial.shown.is_none()
            || !self.can_compare()
            || self.next_trial().is_some()
        {
            return;
        }
        let Some(t) = &self.room.trial.reference else {
            return;
        };
        let k = self.room.trial.fraction.get_or_insert(0.5);
        let x = dst.left() + dst.width() * *k;
        let handle =
            Rect::from_center_size(egui::pos2(x, dst.center().y), Vec2::new(28., dst.height()));
        let drag = ui
            .interact(
                handle.intersect(dst),
                ui.id().with("split-view"),
                egui::Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if drag.double_clicked() {
            *k = 0.5;
        } else if drag.dragged() {
            if let Some(p) = drag.interact_pointer_pos() {
                *k = ((p.x - dst.left()) / dst.width()).clamp(0.02, 0.98);
            }
        }
        let x = dst.left() + dst.width() * *k;
        let p = ui.painter().with_clip_rect(dst);
        let left = Rect::from_min_max(dst.min, egui::pos2(x, dst.bottom()));
        p.image(
            t.id(),
            left,
            Rect::from_min_max(Pos2::ZERO, egui::pos2(*k, 1.)),
            Color32::WHITE,
        );
        let color = crate::desktop_ui::accent();
        p.vline(
            x,
            dst.y_range(),
            Stroke::new(3., Color32::from_black_alpha(144)),
        );
        p.vline(x, dst.y_range(), Stroke::new(1.4, color));
        let c = egui::pos2(x, dst.center().y);
        p.circle(
            c,
            12.,
            Color32::from_rgb(19, 22, 28),
            Stroke::new(1.5, color),
        );
        for sign in [-1., 1.] {
            let peak = c + Vec2::new(sign * 7., 0.);
            for dy in [-3., 3.] {
                p.line_segment(
                    [peak, peak + Vec2::new(-sign * 3., dy)],
                    Stroke::new(1.4, color),
                );
            }
        }
        for (width, x, text) in [
            (x - dst.left(), dst.left() + 45., "Original"),
            (dst.right() - x, dst.right() - 45., "Ajuste"),
        ] {
            if width < 90. {
                continue;
            }
            let c = egui::pos2(x, dst.top() + 19.);
            p.rect_filled(
                Rect::from_center_size(c, Vec2::new(70., 22.)),
                5.,
                Color32::from_black_alpha(175),
            );
            p.text(
                c,
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(12.),
                Color32::WHITE,
            );
        }
    }

    fn next_trial(&self) -> Option<Edit> {
        if self.layer_active() {
            let a = self.layers.valid_preview()?;
            if matches!(&self.room.trial.shown,Some(Edit::SetTimelineColor{adjustment}) if adjustment==a)
            {
                return None;
            }
            return Some(Edit::SetTimelineColor {
                adjustment: a.clone(),
            });
        }
        let (id, source) = self.trial_item()?;
        let shown = self.room.trial.shown.as_ref();
        if self.inspector_tab == Section::Color {
            let grade = self.grade_draft.changed_sdr(id)?;
            if matches!(shown,Some(Edit::SetColorProgram{id:k,program,..}) if k==id&&program==grade)
            {
                return None;
            }
            return Some(Edit::SetColorProgram {
                id: id.into(),
                source_sha256: source.into(),
                program: grade.clone(),
            });
        }
        if matches!(shown,Some(Edit::SetMotion{id:k,motion,..}) if k==id&&motion==&self.motion) {
            return None;
        }
        Some(Edit::SetMotion {
            id: id.into(),
            source_sha256: source.into(),
            motion: self.motion.clone(),
        })
    }
    pub(super) fn preview_clip(&mut self, ctx: &egui::Context) -> bool {
        if self.waiting || self.work.is_some() || ctx.input(|i| i.pointer.primary_down()) {
            return false;
        }
        if self.room.trial.before || !self.has_unsaved_clip() || !self.can_compare() {
            if self.room.trial.shown.is_some() {
                self.request(ctx);
                return true;
            }
            return false;
        }
        let (Some(j), Some(v), Some(edit)) = (&self.opened, &self.view, self.next_trial()) else {
            return false;
        };
        let status = &v.status;
        match self.monitor.request_clip_draft(
            j.clone(),
            status.revision,
            status.document_sha256.clone(),
            self.frame,
            &edit,
            self.mode,
            self.full_resolution,
        ) {
            Ok(()) => {
                // A clone shares the GPU image. Detach it on first draft upload,
                // then update the draft in place. No readback or extra render.
                if self.room.trial.clean && self.shown == Some(self.frame) {
                    self.room.trial.reference = self.texture.clone();
                }
                self.room.trial.clean = false;
                self.room.trial.shown = Some(edit);
                self.scope_epoch = self.scope_epoch.wrapping_add(1);
                self.waiting = true;
                ctx.request_repaint_after(Duration::from_millis(16));
            }
            Err(e) => {
                self.room.trial.before = true;
                self.room.error = Some(e.to_string());
            }
        }
        true
    }
}

/// Sample the actual SDR preview buffers in image coordinates, not the
/// composited UI surface. Do not require a second upload or GPU readback.
fn probe(rgb: &[u8], [w, h]: [usize; 2], uv: Vec2) -> Option<[u8; 3]> {
    if w == 0 || h == 0 || w.checked_mul(h)?.checked_mul(3)? != rgb.len() || !uv.is_finite() {
        return None;
    }
    let x = ((uv.x * w as f32) as usize).min(w - 1);
    let y = ((uv.y * h as f32) as usize).min(h - 1);
    let k = 3 * (y * w + x);
    Some([rgb[k], rgb[k + 1], rgb[k + 2]])
}
impl Workspace {
    pub(super) fn pixel_probe(&self, ui: &mut egui::Ui, dst: Rect) {
        if self.room.page != Page::Color
            || self.shown != Some(self.frame)
            || self.waiting
            || self.scene_draft.viewing()
            || self.work.is_some()
            || dst.width() < 201.
        {
            return;
        }
        let Some(pos) = ui.input(|i| {
            i.pointer
                .hover_pos()
                .filter(|p| i.modifiers.alt && dst.contains(*p))
        }) else {
            return;
        };
        if !ui.rect_contains_pointer(dst) {
            return;
        }
        let uv = (pos - dst.min) / dst.size();
        let Some(rgb) = probe(&self.texture_rgb, self.texture_dims, uv) else {
            return;
        };
        let before = self
            .room
            .trial
            .reference_pixels
            .as_ref()
            .and_then(|(dims, data)| probe(data, *dims, uv));
        let p = ui.painter().with_clip_rect(dst);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        for (radius, color) in [(7., Color32::BLACK), (6., Color32::WHITE)] {
            p.circle_stroke(pos, radius, Stroke::new(1., color));
        }
        let size = Vec2::new(188., if before.is_some() { 76. } else { 54. });
        let origin = egui::pos2(
            if pos.x + size.x + 15. > dst.right() {
                pos.x - size.x - 15.
            } else {
                pos.x + 15.
            },
            (pos.y - size.y * 0.5).clamp(dst.top(), (dst.bottom() - size.y).max(dst.top())),
        );
        let r = Rect::from_min_size(origin, size);
        let r = r.translate(Vec2::new((dst.left() - r.left()).max(0.), 0.));
        p.rect_filled(r, 6., Color32::from_black_alpha(222));
        let text = |x, y, t: String| {
            p.text(
                r.min + Vec2::new(x, y),
                egui::Align2::LEFT_CENTER,
                t,
                egui::FontId::monospace(11.),
                Color32::WHITE,
            );
        };
        text(10., 13., "RGB 8 bits · vista SDR".into());
        let row = |y, name: &str, [r8, g, b]: [u8; 3]| {
            p.rect_filled(
                Rect::from_center_size(r.left_top() + Vec2::new(17., y), Vec2::splat(15.)),
                2.,
                Color32::from_rgb(r8, g, b),
            );
            text(32., y, format!("{name:<9} {r8:>3} {g:>3} {b:>3}"));
        };
        if let Some(orig) = before {
            row(35., "Original", orig);
            row(57., "Ajuste", rgb);
        } else {
            row(35., "Programa", rgb);
        }
    }
}

#[test]
fn probe_maps_normalized_coordinates_to_each_native_buffer() {
    let rgb = [10, 11, 12, 20, 21, 22, 30, 31, 32, 40, 41, 42];
    assert_eq!(probe(&rgb, [2, 2], Vec2::new(0.7, 0.4)), Some([20, 21, 22]));
    assert_eq!(probe(&rgb, [2, 2], Vec2::new(1., 1.)), Some([40, 41, 42]));
    assert_eq!(probe(&rgb, [1, 4], Vec2::new(0.1, 0.7)), Some([30, 31, 32]));
    assert!(probe(&rgb, [2, 3], Vec2::ZERO).is_none());
    assert!(probe(&rgb, [0, 0], Vec2::ZERO).is_none());
}
