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
}

impl Workspace {
    pub(super) fn has_unsaved_clip(&self) -> bool {
        self.selection.as_ref().is_some_and(|id| {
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
        if self.has_unsaved_clip() && self.trial_item().is_some() {
            let before = self.room.trial.before;
            if ui
                .selectable_label(before, if before { "Ver cambio" } else { "Ver original" })
                .on_hover_text("Comparar con el último ajuste guardado")
                .clicked()
            {
                self.room.trial.before = !before;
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
    fn next_trial(&self) -> Option<Edit> {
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
        if self.room.trial.before || !self.has_unsaved_clip() || self.trial_item().is_none() {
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
