//! The bin is a derived view. A placement is a journal command, never a second clip model.
use super::*;
use crate::desktop_ui::tokens as ink;
use std::collections::BTreeMap;
use studio::media_ingestion::{self, Kind};

#[derive(Clone)]
pub(super) struct Asset {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub source: PathBuf,
    pub kind: Kind,
    pub samples: i64,
    pub audio: bool,
    pub uses: usize,
    pub assumed: bool,
}
#[derive(Default)]
pub(super) struct Library {
    key: String,
    assets: BTreeMap<String, Asset>,
    filter: usize,
    search: String,
    pub selected: String,
    pub preview: bool,
    last_press: Option<(String, Pos2)>,
    pub drag: Option<String>,
    pub cache: visuals::Cache,
    pub input: u64,
    pub output: u64,
    pub target: String,
}
impl Asset {
    fn tag(&self) -> &'static str {
        match self.kind {
            Kind::Video if self.audio => "Video + audio",
            Kind::Video => "Video",
            Kind::Image => "Imagen",
            Kind::Audio => "Audio",
        }
    }
    pub fn count(&self, v: &View) -> u64 {
        let rate = v.document.sequence.profile.fps;
        ((self.samples.max(0) as u64) * u64::from(rate.num) / (48000 * u64::from(rate.den))).max(1)
    }
}
impl Library {
    pub fn is_empty(&self) -> bool {
        self.assets.is_empty()
    }
    pub fn refresh(&mut self, v: &View, base: &std::path::Path) -> Result<()> {
        if self.key == v.status.document_sha256 {
            return Ok(());
        }
        let seq = &v.document.sequence;
        let records = media_ingestion::list(&v.document)?;
        self.assets.clear();
        for (id, a) in &seq.assets {
            let Some(samples) = a.available_samples else {
                continue;
            };
            let m = records.get(id);
            let path = base.join(&a.path);
            let source = m.map_or_else(|| path.clone(), |r| PathBuf::from(&r.source_path));
            let name = source
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            self.assets.insert(
                id.clone(),
                Asset {
                    id: id.clone(),
                    name,
                    path,
                    source,
                    kind: m.map_or(Kind::Video, |r| r.kind),
                    samples,
                    audio: a.audio,
                    uses: 0,
                    assumed: m.is_some_and(|r| r.assumed_709),
                },
            );
        }
        for i in seq.tracks.iter().flat_map(|t| &t.items) {
            if let Source::Media(k) = &i.source {
                if let Some(a) = self.assets.get_mut(k) {
                    a.uses += 1
                }
            }
        }
        self.drag = None;
        self.last_press = None;
        self.key.clone_from(&v.status.document_sha256);
        if let Some(a) = self.assets.get(&self.selected) {
            (self.input, self.output) = bounded_range(self.input, self.output, a.count(v));
            let role = if a.kind == Kind::Audio {
                Role::Dialogue
            } else {
                Role::Video
            };
            if !seq
                .tracks
                .iter()
                .any(|t| t.id == self.target && t.role == role)
            {
                self.target = seq
                    .tracks
                    .iter()
                    .find(|t| t.role == role)
                    .map(|t| t.id.clone())
                    .unwrap_or_default();
            }
        } else {
            self.selected.clear();
            self.input = 0;
            self.output = 0;
            self.target.clear();
        }
        Ok(())
    }
    pub fn select(&mut self, k: String, v: &View) {
        let Some(a) = self.assets.get(&k) else { return };
        self.input = 0;
        self.output = a.count(v);
        let role = if a.kind == Kind::Audio {
            Role::Dialogue
        } else {
            Role::Video
        };
        self.target = v
            .document
            .sequence
            .tracks
            .iter()
            .find(|t| t.role == role)
            .map(|t| t.id.clone())
            .unwrap_or_default();
        self.selected = k;
    }
    pub fn current(&self) -> Option<&Asset> {
        self.assets.get(&self.selected)
    }
    pub fn name(&self, k: &str) -> Option<&str> {
        self.assets.get(k).map(|a| a.name.as_str())
    }
    pub fn placement(&self, v: &View, track: &str, at: i64) -> Result<(String, Action)> {
        let a = self
            .assets
            .get(&self.selected)
            .ok_or("Selecciona un medio")?;
        let n = (self.output != a.count(v) || self.input != 0)
            .then_some(self.output.saturating_sub(self.input));
        studio::cut_room::placement(v, &self.selected, track, at, self.input, n)
    }
    pub fn clip(&mut self, ui: &egui::Ui, r: Rect, t: &Role, i: &douno_core::project_v2::Item) {
        let Source::Media(k) = &i.source else { return };
        let Some(a) = self.assets.get(k) else { return };
        if r.width() < 10. || r.height() < 4. {
            return;
        }
        let Some(tex) = self.cache.get(ui.ctx(), a) else {
            return;
        };
        let a0 = i.source_range.start.ticks as f32 / a.samples as f32;
        let b = i.source_range.end_exclusive.ticks as f32 / a.samples as f32;
        tex.paint(ui.painter(), r, *t == Role::Dialogue, a0, b, true);
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        v: &View,
        frame: u64,
        luma: bool,
    ) -> Option<Result<(String, Action)>> {
        self.preview = false;
        if self.assets.is_empty() {
            ui.add_space(15.);
            ui.label("Arrastra videos, fotos o audio.");
            return None;
        }
        let mut command = None;
        ui.add(
            egui::TextEdit::singleline(&mut self.search)
                .hint_text(format!("Buscar en medios   ·   {}",self.assets.len()))
                .desired_width(f32::INFINITY),
        );
        // Filtros como texto subrayado en una fila, sin cajas:
        // LUMA respira, DOUNO aprieta el aire entre palabras.
        ui.horizontal(|ui| {
            let estrecho = ui.available_width() < 260.;
            ui.spacing_mut().item_spacing.x = if estrecho {
                7.
            } else if luma {
                14.
            } else {
                10.
            };
            for (i, label) in ["Todo", "Video", "Fotos", "Audio", "Sin usar"]
                .iter()
                .enumerate()
            {
                if components::pestana_texto(
                    ui,
                    self.filter == i,
                    label,
                    if luma { 32. } else { 26. },
                    if estrecho { 11.5 } else { 12.5 },
                    false,
                )
                .clicked()
                {
                    self.filter = i;
                }
            }
        });
        let query = self.search.trim().to_lowercase();
        let mut items = self
            .assets
            .values()
            .filter(|a| {
                (match self.filter {
                    1 => a.kind == Kind::Video,
                    2 => a.kind == Kind::Image,
                    3 => a.kind == Kind::Audio,
                    4 => a.uses == 0,
                    _ => true,
                }) && a.name.to_lowercase().contains(&query)
            })
            .collect::<Vec<_>>();
        items.sort_by_key(|a| &a.name);
        let mut clicked = None;
        let mut append = false;
        if items.is_empty() {
            ui.small("Sin coincidencias");
        }
        let columns = ((ui.available_width() + 6.)
            / if ui.available_height() < 350. || (ui.available_width()>310. && items.len()>=6) {
                96.
            } else {
                117.
            })
        .floor()
        .clamp(1., 5.) as usize;
        let width = ((ui.available_width() - 8.) / columns as f32 - 6.).clamp(
            84.,
            if ui.available_height() < 330. {
                105.
            } else {
                135.
            },
        );
        let height = (width * 9. / 16. + 23.).round();
        egui::ScrollArea::vertical()
            .id_salt("source-grid")
            .max_height((ui.available_height() - 86.).max(height + 6.))
            .auto_shrink([false, true])
            .show_rows(ui, height, items.len().div_ceil(columns), |ui, range| {
                for row in range {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = if luma { 10. } else { 6. };
                        for a in items.iter().skip(row * columns).take(columns) {
                            let (r, res) = ui.allocate_exact_size(
                                egui::vec2(width, height),
                                egui::Sense::click_and_drag(),
                            );
                            let selected = self.selected == a.id;
                            let p = ui.painter();
                            // Sin tarjeta: la miniatura manda y el
                            // nombre va debajo; la selección se lee
                            // en el subrayado, no en una caja.
                            let poster = Rect::from_min_max(
                                r.min,
                                r.max - egui::vec2(0., 21.),
                            );
                            let mut error = None;
                            if let Some(tex) = self.cache.get(ui.ctx(), a) {
                                tex.paint(p, poster, a.kind == Kind::Audio, 0., 1., false);
                                error = tex.error.as_deref();
                            } else {
                                p.text(
                                    poster.center(),
                                    egui::Align2::CENTER_CENTER,
                                    a.tag(),
                                    egui::FontId::proportional(11.),
                                    ink::MUTED,
                                );
                            }
                            let badge = Rect::from_min_size(
                                poster.right_bottom() - egui::vec2(44., 16.),
                                egui::vec2(44., 16.),
                            );
                            p.rect_filled(badge, 2., Color32::from_black_alpha(190));
                            p.text(
                                badge.center(),
                                egui::Align2::CENTER_CENTER,
                                format!("{:.1} s", a.samples as f32 / 48000.),
                                egui::FontId::monospace(10.),
                                Color32::WHITE,
                            );
                            p.with_clip_rect(r).text(
                                r.left_bottom() + egui::vec2(0., -10.),
                                egui::Align2::LEFT_CENTER,
                                &a.name,
                                egui::FontId::proportional(if luma { 12.5 } else { 11.5 }),
                                if selected || res.hovered() {
                                    ink::TEXT
                                } else {
                                    ink::MUTED
                                },
                            );
                            if selected {
                                p.line_segment(
                                    [
                                        egui::pos2(r.left(), r.bottom() - 1.),
                                        egui::pos2(r.right(), r.bottom() - 1.),
                                    ],
                                    Stroke::new(2., ink::ACCENT_TEXT),
                                );
                            } else if res.hovered() {
                                p.rect_stroke(
                                    poster,
                                    2.,
                                    Stroke::new(1., ink::MUTED),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            if res.clicked() || res.drag_started() || res.double_clicked() {
                                clicked = Some(a.id.clone());
                            }
                            if res.drag_started() {
                                self.drag = Some(a.id.clone());
                            }
                            let add = Rect::from_min_size(
                                poster.right_top() + egui::vec2(-23., 3.),
                                Vec2::splat(20.),
                            );
                            let on_add = res.hover_pos().is_some_and(|p| add.contains(p));
                            if selected || res.hovered() {
                                p.rect_filled(
                                    add,
                                    5.,
                                    if on_add {
                                        ink::ACCENT
                                    } else {
                                        Color32::from_black_alpha(195)
                                    },
                                );
                                let line =
                                    Stroke::new(1.8, if on_add { ink::CANVAS } else { ink::TEXT });
                                for d in [egui::vec2(5., 0.), egui::vec2(0., 5.)] {
                                    p.line_segment([add.center() - d, add.center() + d], line);
                                }
                            }
                            // egui counts rapid clicks across widgets. Switching workspaces
                            // and then selecting a source must never append it by accident.
                            let same = self.last_press.as_ref().is_some_and(|(id, pos)| {
                                id == &a.id
                                    && res
                                        .interact_pointer_pos()
                                        .is_some_and(|p| p.distance(*pos) <= 6.)
                            });
                            append |= res.double_clicked() && same || res.clicked() && on_add;
                            if res.clicked() {
                                self.last_press = res
                                    .interact_pointer_pos()
                                    .filter(|_| !append)
                                    .map(|pos| (a.id.clone(), pos));
                            }
                            self.preview |= res.clicked() && !append;
                            if on_add {
                                res.on_hover_text("Añadir al final");
                                continue;
                            }
                            res.on_hover_text(format!(
                                "{} · {}{}\n{}\n{}",
                                a.name,
                                a.tag(),
                                if a.assumed {
                                    " · Rec.709 confirmado"
                                } else {
                                    ""
                                },
                                a.source.display(),
                                error.unwrap_or(
                                    "Doble clic para añadir al final. Arrastra para colocar."
                                )
                            ));
                        }
                    });
                }
            });
        if let Some(id) = clicked {
            if self.selected != id {
                self.select(id, v)
            }
        }
        if let Some(a) = self.assets.get(&self.selected).cloned() {
            let n = a.count(v);
            (self.input, self.output) = bounded_range(self.input, self.output, n);
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::DragValue::new(&mut self.input)
                        .range(0..=self.output - 1)
                        .prefix("Entrada "),
                );
                ui.add(
                    egui::DragValue::new(&mut self.output)
                        .range(self.input + 1..=n)
                        .prefix("Salida "),
                );
                let role = if a.kind == Kind::Audio {
                    Role::Dialogue
                } else {
                    Role::Video
                };
                egui::ComboBox::from_id_salt("bin-track")
                    .width(54.)
                    .selected_text(&self.target)
                    .show_ui(ui, |ui| components::menu_acotado(ui, |ui| {
                        for t in &v.document.sequence.tracks {
                            if t.role == role {
                                ui.selectable_value(&mut self.target, t.id.clone(), &t.id);
                            }
                        }
                    }));
            });
            ui.horizontal_wrapped(|ui| {
                let at = if a.kind == Kind::Audio {
                    v.document
                        .sequence
                        .tracks
                        .iter()
                        .find(|t| t.id == self.target)
                        .and_then(|t| t.items.last())
                        .map_or(0, |i| i.timeline.end_exclusive.ticks)
                } else {
                    v.document
                        .sequence
                        .tracks
                        .iter()
                        .filter(|t| t.role == Role::Video)
                        .flat_map(|t| &t.items)
                        .map(|i| i.timeline.end_exclusive.ticks)
                        .max()
                        .unwrap_or(0)
                };
                // Acciones de texto: la principal en acento, el
                // resto en gris. Sin botones con caja bajo la rejilla.
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("+ Al final")
                                .size(12.5)
                                .color(ink::ACCENT_TEXT),
                        )
                        .frame(false),
                    )
                    .clicked()
                    || append
                {
                    command = Some(self.placement(v, &self.target, at));
                }
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("En cursor").size(12.5).color(ink::MUTED),
                        )
                        .frame(false),
                    )
                    .on_hover_text("Colocar en el cursor de la línea de tiempo")
                    .clicked()
                {
                    command = Some(self.placement(v, &self.target, frame as i64));
                }
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Todo el clip").size(12.5).color(ink::MUTED),
                        )
                        .frame(false),
                    )
                    .on_hover_text("Eliminar las marcas de entrada y salida")
                    .clicked()
                {
                    self.input = 0;
                    self.output = n;
                }
            });
        }
        command
    }
}

fn bounded_range(input: u64, output: u64, count: u64) -> (u64, u64) {
    let count = count.max(1);
    let input = input.min(count - 1);
    (input, output.clamp(input + 1, count))
}

#[cfg(test)]
mod range_tests {
    use super::bounded_range;

    #[test]
    fn preserves_valid_source_marks() {
        assert_eq!(bounded_range(3, 12, 20), (3, 12));
    }

    #[test]
    fn clamps_marks_after_duration_change() {
        assert_eq!(bounded_range(30, 40, 10), (9, 10));
        assert_eq!(bounded_range(3, 2, 10), (3, 4));
        assert_eq!(bounded_range(u64::MAX, 0, 0), (0, 1));
    }
}
