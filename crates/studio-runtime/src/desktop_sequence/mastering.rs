//! Mastering controls share the graph, profile, and revision of the delivery mix.
use super::*;
use studio::audio_dsp::{Dialogue, Mains};
use studio::sequence_audio::{Matched, Mix};

#[derive(Default)]
pub(super) struct Panel {
    pub(super) result: Option<(String, Matched, f64)>,
    target: Option<i32>,
    pub(super) version: u32,
}

/// Controles de diálogo en la fila única del mezclador (sin fila
/// propia: los faders deben verse de inmediato debajo).
fn dialogue(ui: &mut egui::Ui, d: &mut Dialogue) {
    {
        let active = d.hum != Mains::Off || d.quiet_db > 0.;
        if ui
            .selectable_label(active, "Limpiar voz")
            .on_hover_text("Reduce el zumbido de red y atenúa el fondo en pausas del diálogo")
            .clicked()
        {
            (d.hum, d.quiet_db) = if active {
                (Mains::Off, 0.)
            } else {
                (Mains::Hz60, 12.)
            };
        }
        if ui
            .selectable_label(d.duck_db > 0., "Bajar música")
            .on_hover_text("Atenúa el bus Música al entrar señal en Diálogo")
            .clicked()
        {
            d.duck_db = if d.duck_db > 0. { 0. } else { 12. };
        }
        ui.menu_button("Ajustes", |ui| components::menu_acotado(ui, |ui| {
            ui.set_min_width(212.);
            ui.strong("Diálogo");
            ui.horizontal(|ui| {
                for (f, text) in [
                    (Mains::Off, "Sin filtro"),
                    (Mains::Hz50, "50 Hz"),
                    (Mains::Hz60, "60 Hz"),
                ] {
                    ui.selectable_value(&mut d.hum, f, text);
                }
            });
            ui.add(
                egui::Slider::new(&mut d.quiet_db, 0.0..=24.)
                    .text("Pausas")
                    .suffix(" dB"),
            );
            ui.separator();
            ui.strong("Música bajo diálogo");
            ui.add(
                egui::Slider::new(&mut d.duck_db, 0.0..=30.)
                    .text("Reducción")
                    .suffix(" dB"),
            );
            ui.add(
                egui::Slider::new(&mut d.threshold_db, -60.0..=-6.)
                    .text("Umbral")
                    .suffix(" dB"),
            );
            ui.add(
                egui::Slider::new(&mut d.attack_ms, 1.0..=250.)
                    .text("Ataque")
                    .suffix(" ms"),
            );
            ui.add(
                egui::Slider::new(&mut d.release_ms, 30.0..=2000.)
                    .text("Retorno")
                    .suffix(" ms"),
            );
            if ui.button("Restablecer diálogo").clicked() {
                *d = Dialogue::default();
            }
        }));
    }
}

impl Panel {
    pub(super) fn show(&mut self, ui: &mut egui::Ui, mix: &mut Mix) -> Option<MixAction> {
        // Una sola fila tranquila sobre los faders: voz, igualado
        // LUFS/TP y versiones. Nada descriptivo entre el título del
        // mezclador y los faders.
        let mut action = None;
        let target = self.target.get_or_insert(-16);
        ui.horizontal_wrapped(|ui| {
            dialogue(ui, &mut mix.dsp.dialogue);
            ui.separator();
            let mut on = mix.match_dialogue_lufs.is_some();
            if ui.checkbox(&mut on,"Igualar clips").on_hover_text("Ajusta cada toma del bus Diálogo antes de la mezcla. Excluye silencios y tomas menores de 400 ms.").changed(){
                mix.match_dialogue_lufs=on.then_some(-23);
            }
            if let Some(t)=&mut mix.match_dialogue_lufs{
                ui.add(egui::DragValue::new(t).range(-36..=-10).suffix(" LUFS"));
            }
            if ui
                .button("Igualar máster")
                .on_hover_text(
                    "Mide el máster completo dos veces y conserva margen de pico. Hasta 20 min.",
                )
                .clicked()
            {
                action = Some(MixAction::Match(*target));
            }
            ui.add(
                egui::DragValue::new(target)
                    .range(-36..=-10)
                    .suffix(" LUFS"),
            );
            if mix.dsp.output_trim_db != 0.
                && ui
                    .small_button(format!("{:+.1} dB ×", mix.dsp.output_trim_db))
                    .on_hover_text("Quitar ajuste de salida")
                    .clicked()
            {
                mix.dsp.output_trim_db = 0.;
                self.result = None;
            }
            ui.separator();
            if ui
                .small_button("Guardar mezcla")
                .on_hover_text(
                    "Journala la mezcla en el montaje (deshacer la revierte) y guarda una versión snapshot, sin Solo.",
                )
                .clicked()
            {
                action = Some(MixAction::Version(None));
            }
            if self.version > 0 {
                ui.menu_button(format!("Versiones · {}", self.version), |ui| components::menu_acotado(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(154.)
                        .show(ui, |ui| {
                            for n in (1..=self.version).rev() {
                                if ui.button(format!("Mezcla {n}")).clicked() {
                                    action = Some(MixAction::Version(Some(n)));
                                    ui.close_menu();
                                }
                            }
                        });
                }));
            }
        });
        if self
            .result
            .as_ref()
            .is_some_and(|(key, _, _)| studio::key(mix).ok().as_ref() != Some(key))
        {
            self.result = None;
        }
        if let Some((_, report, previous)) = &self.result {
            let texto = format!(
                "{:.1} → {:.1} LUFS · {:.1} dBTP{}",
                report.before_lufs,
                report.after_lufs,
                report.peak_dbtp,
                if report.limited { " · limitado por margen" } else { "" }
            );
            let previous = *previous;
            ui.horizontal_wrapped(|ui| {
                ui.small(texto);
                if ui.small_button("Deshacer igualado").clicked() {
                    mix.dsp.output_trim_db = previous;
                    self.result = None;
                }
            });
        }
        action
    }
}

impl Workspace {
    pub(super) fn match_mix(&mut self, ctx: &egui::Context, target: i32) {
        let (Some(j), Some(v)) = (self.opened.clone(), self.view.as_ref()) else {
            return;
        };
        let key = match studio::key(&self.mix) {
            Ok(k) => k,
            Err(e) => {
                self.status = e.to_string();
                return;
            }
        };
        let mut mix = self.mix.clone();
        mix.expected_revision = Some(v.status.revision);
        mix.expected_document_sha256 = Some(v.status.document_sha256.clone());
        let cache = self.cache.clone();
        self.task(ctx, move |r| {
            let result =
                studio::sequence_audio::match_loudness(&j, &cache, &mix, target as f64, &r)?;
            Ok(Done::Matched(key, result))
        });
    }
    pub(super) fn accept_match(&mut self, key: String, m: Matched) {
        if self
            .view
            .as_ref()
            .is_none_or(|v| v.status.revision != m.revision || v.status.document_sha256 != m.digest)
            || studio::key(&self.mix).ok() != Some(key)
        {
            self.status = "Cambió la mezcla. Vuelve a medir.".into();
            return;
        }
        let old = self.mix.dsp.output_trim_db;
        self.mix.dsp.output_trim_db = m.trim_db;
        self.status = format!(
            "Máster medido · {:.1} LUFS · {:.1} dBTP estimados",
            m.after_lufs, m.peak_dbtp
        );
        self.mix_report = None;
        if let Ok(k) = studio::key(&self.mix) {
            self.mastering.result = Some((k, m, old));
        }
    }
}

impl Workspace {
    pub(super) fn mix_version(&mut self, ctx: &egui::Context, version: Option<u32>) {
        let (Some(j), Some(v)) = (self.opened.clone(), self.view.as_ref()) else {
            return;
        };
        let revision = v.status.revision;
        let digest = v.status.document_sha256.clone();
        let m = self.mix.clone();
        let cues = self.cues_actuales();
        self.task(ctx, move |r| {
            r.check()?;
            if let Some(n) = version {
                let v = commands::view(&j)?;
                if v.status.revision != revision || v.status.document_sha256 != digest {
                    return Err("El montaje cambió. Vuelve a abrirlo.".into());
                }
                let (n, m) = studio::sequence_audio::restore_version(&j, &v, Some(n))?
                    .ok_or("No hay mezcla guardada")?;
                // Restaurar una versión la journala: pasa a ser la
                // mezcla del documento, reversible con deshacer.
                studio::mezcla_cues::journalar(&j, &m, cues.as_ref())?;
                Ok(Done::Restored(n, m, commands::view(&j)?))
            } else {
                // Primero el journal (la mezcla que manda), después
                // el snapshot de versión atado a esa revisión.
                let status = studio::mezcla_cues::journalar(&j, &m, cues.as_ref())?;
                let mut m = m;
                m.expected_revision = Some(status.revision);
                m.expected_document_sha256 = Some(status.document_sha256);
                let view = commands::view(&j)?;
                let n = studio::sequence_audio::save_version(&j, &view, &m)?;
                Ok(Done::SavedVersion(n, view))
            }
        });
    }
    pub(super) fn restored_mix(&mut self, n: u32, mix: Mix) {
        self.mix = mix;
        self.mastering.result = None;
        self.mastering.version = self.mastering.version.max(n);
        self.status = format!("Mezcla {n} recuperada y journalada");
        self.mix_report = None;
    }
}
