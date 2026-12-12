use super::*;
#[derive(Default)]
pub(super) struct Tools {
    sync: std::collections::BTreeSet<String>,
    with_dialogue: Option<String>,
    pending: Option<(u64, Edit, String)>,
}
impl Tools {
    pub(super) fn place(
        &mut self,
        ui: &mut egui::Ui,
        v: &View,
        source: &str,
        offset: i64,
        length: i64,
        target: &str,
        at: i64,
    ) -> Option<Action> {
        let mut result = None;
        ui.collapsing("Usar esta toma en el cursor", |ui| {
            ui.small(format!(
                "Fuente sin efectos · {length} cuadros en {target} desde {at}"
            ));
            ui.small("Al insertar, mover también");
            let seq = &v.document.sequence;
            for t in seq
                .tracks
                .iter()
                .filter(|t| t.role == Role::Video && t.id != target)
            {
                let mut yes = self.sync.contains(&t.id);
                if ui.checkbox(&mut yes, &t.id).changed() {
                    if yes {
                        self.sync.insert(t.id.clone());
                    } else {
                        self.sync.remove(&t.id);
                    }
                }
            }
            if seq.assets.get(source).is_some_and(|s| s.audio) {
                egui::ComboBox::from_id_salt("e5-audio")
                    .selected_text(self.with_dialogue.as_deref().unwrap_or("Solo imagen"))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.with_dialogue, None, "Solo imagen");
                        for t in seq.tracks.iter().filter(|t| t.role == Role::Dialogue) {
                            ui.selectable_value(&mut self.with_dialogue, Some(t.id.clone()), &t.id);
                        }
                    });
            } else {
                self.with_dialogue = None;
            }
            let make = |insert: bool| Edit::Splice {
                plan: commands::Splice {
                    id: format!("take-{}-{at}", v.status.revision),
                    asset: source.into(),
                    track: target.into(),
                    at,
                    frames: length,
                    source_start: offset,
                    dialogue: self.with_dialogue.clone(),
                    sync: insert.then(|| {
                        self.sync
                            .iter()
                            .filter(|s| s.as_str() != target)
                            .cloned()
                            .collect()
                    }),
                },
            };
            for (name, insert) in [
                ("Insertar y abrir espacio", true),
                ("Sobrescribir y sustituir audio vinculado", false),
            ] {
                let op = make(insert);
                if ui.button(name).clicked() {
                    let message =
                        commands::apply(&v.document, std::slice::from_ref(&op)).map(|d| {
                            format!("Duración {} → {} cuadros", seq.frames, d.sequence.frames)
                        });
                    match message {
                        Ok(s) => self.pending = Some((v.status.revision, op.clone(), s)),
                        Err(e) => {
                            self.pending =
                                Some((v.status.revision, op.clone(), format!("Error · {e}")))
                        }
                    }
                }
                if let Some((rev, proposed, msg)) = &self.pending {
                    if *rev == v.status.revision && op == *proposed {
                        ui.label(msg);
                        if !msg.starts_with("Error") && ui.button("Confirmar montaje").clicked() {
                            result = Some(Action::Edit { ops: vec![op] });
                        }
                    }
                }
            }
        });
        result
    }
}
