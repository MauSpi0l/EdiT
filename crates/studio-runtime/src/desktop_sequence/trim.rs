use super::*;
#[derive(Default)]
pub(super) struct Pair {
    sessions: [preview::Session; 2],
    key: Option<(String, i64)>,
    images: [Option<egui::TextureHandle>; 2],
    errors: [Option<String>; 2],
}
impl Pair {
    pub fn paint(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        dir: &std::path::Path,
        v: &View,
        cut: i64,
    ) {
        let key = (v.status.document_sha256.clone(), cut);
        let total = v.document.sequence.frames;
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.images = [None, None];
            self.errors = [None, None];
            for (idx, frame) in [cut - 1, cut].into_iter().enumerate() {
                if (0..total).contains(&frame) {
                    self.sessions[idx].request_sequence(
                        dir.to_owned(),
                        v.status.revision,
                        v.status.document_sha256.clone(),
                        frame as u64,
                        preview::Mode::Fast,
                    );
                } else {
                    self.sessions[idx].clear();
                    self.errors[idx] = Some("Fuera de secuencia".into());
                }
            }
        }
        for idx in 0..2 {
            let expected = cut - 1 + idx as i64;
            if let Some(frame) = self.sessions[idx].take() {
                match frame {
                    Ok(f) if f.frame as i64 == expected => {
                        self.images[idx] = Some(ui.ctx().load_texture(
                            format!("edge-{idx}"),
                            egui::ColorImage::from_rgb([f.width, f.height], &f.rgb),
                            Default::default(),
                        ));
                    }
                    Err(e) => self.errors[idx] = Some(e.to_string()),
                    _ => {}
                }
            }
            let center = rect.center() + Vec2::new(rect.width() * (idx as f32 - 0.5) * 0.5, 0.);
            let panel =
                Rect::from_center_size(center, Vec2::new(rect.width() * 0.49, rect.height() - 32.));
            if let Some(tex) = &self.images[idx] {
                let sz = tex.size_vec2();
                let scale = (panel.width() / sz.x).min(panel.height() / sz.y);
                ui.painter().image(
                    tex.id(),
                    Rect::from_center_size(center, sz * scale),
                    Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                    Color32::WHITE,
                );
            } else {
                if self.errors[idx].is_none() {
                    ui.ctx().request_repaint_after(Duration::from_millis(30));
                }
                ui.painter().with_clip_rect(panel).text(
                    center,
                    egui::Align2::CENTER_CENTER,
                    self.errors[idx].as_deref().unwrap_or("Cargando…"),
                    egui::FontId::proportional(11.),
                    Color32::GRAY,
                );
            }
            ui.painter().text(
                panel.center_bottom(),
                egui::Align2::CENTER_TOP,
                format!("{} · {expected}", ["Antes", "Desde el corte"][idx]),
                egui::FontId::proportional(12.),
                IRIS,
            );
        }
    }
}
