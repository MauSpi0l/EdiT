//! Offline review exchange. Only metadata leaves the project, never source paths.
use super::*;
use picker::Pick;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;

const TEMPLATE: &str = include_str!("review.html");
const MAX_PACKET: u64 = 65536;
const MAX_NOTES: usize = 64;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Note {
    frame: u64,
    text: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Packet {
    format: String,
    cut: String,
    frames: u64,
    num: u32,
    den: u32,
    notes: Vec<Note>,
}

impl Packet {
    fn new(v: &View) -> Result<Self> {
        let seq = &v.document.sequence;
        let fps = seq.profile.fps;
        Ok(Self {
            format: "edit-review-1".into(),
            cut: studio::roles::review_fingerprint(&v.document)?,
            frames: seq.frames.try_into()?,
            num: fps.num,
            den: fps.den,
            notes: vec![],
        })
    }

    fn validate(&self, v: &View) -> Result<()> {
        let target = Self::new(v)?;
        if self.format != target.format
            || self.cut != target.cut
            || self.frames != target.frames
            || self.num != target.num
            || self.den != target.den
        {
            return Err(
                "Las notas pertenecen a otro montaje o el corte cambió. Abre la versión revisada."
                    .into(),
            );
        }
        if !(1..=MAX_NOTES).contains(&self.notes.len()) {
            return Err("Revisa el lote. Se admiten entre 1 y 64 notas.".into());
        }
        let mut seen = BTreeSet::new();
        for n in &self.notes {
            if n.frame >= self.frames || !seen.insert(n.frame) {
                return Err("Hay cuadros repetidos o fuera del montaje.".into());
            }
            if n.text.trim().is_empty()
                || n.text.len() > 160
                || n.text.chars().any(char::is_control)
            {
                return Err("Cada nota debe ocupar una línea de hasta 160 bytes.".into());
            }
        }
        Ok(())
    }
}

pub(super) fn page(v: &View, include_marks: bool) -> Result<String> {
    let mut packet = Packet::new(v)?;
    if include_marks {
        for (frame, text) in studio::roles::markers(&v.document)? {
            if frame < packet.frames {
                packet.notes.push(Note { frame, text });
            }
        }
    }
    let json = serde_json::to_string(&packet)?
        .replace('<', r"\u003c")
        .replace('>', r"\u003e")
        .replace('&', r"\u0026");
    Ok(TEMPLATE.replacen("@EDIT_CUT@", &json, 1))
}

fn write_page(v: &View, path: &Path, include_marks: bool) -> Result<()> {
    if !path
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("html"))
    {
        return Err("Elige un archivo nuevo con extensión .html".into());
    }
    let html = page(v, include_marks)?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(html.as_bytes())?;
    file.sync_all()?;
    Ok(())
}

struct Row {
    note: Note,
    existing: Option<String>,
    checked: bool,
}

pub(super) struct Inbox {
    document: String,
    rows: Vec<Row>,
    rate: f64,
}

impl Inbox {
    fn from_bytes(bytes: &[u8], v: &View) -> Result<Self> {
        let mut packet: Packet = serde_json::from_slice(bytes)
            .map_err(|_| "Archivo de notas inválido. Vuelve a guardarlo desde Revisión.")?;
        packet.validate(v)?;
        packet.notes.sort_by_key(|n| n.frame);
        let marks = studio::roles::markers(&v.document)?;
        let rows = packet
            .notes
            .into_iter()
            .map(|note| {
                let existing = marks.get(&note.frame).cloned();
                Row {
                    note,
                    checked: existing.is_none(),
                    existing,
                }
            })
            .collect();
        Ok(Self {
            document: v.status.document_sha256.clone(),
            rows,
            rate: f64::from(packet.num) / f64::from(packet.den),
        })
    }

    fn read(path: &Path, v: &View) -> Result<Self> {
        use std::io::Read;
        if !path.is_file() || path.metadata()?.len() > MAX_PACKET {
            return Err("Elige un archivo de notas de hasta 64 KiB.".into());
        }
        let mut data = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_PACKET + 1)
            .read_to_end(&mut data)?;
        if data.len() as u64 > MAX_PACKET {
            return Err("Archivo demasiado grande.".into());
        }
        Self::from_bytes(&data, v)
    }

    fn action(self) -> Action {
        let ops = self
            .rows
            .into_iter()
            .filter(|r| r.checked && r.existing.is_none())
            .map(|r| Edit::IndexMarker {
                frame: r.note.frame,
                text: Some(r.note.text.trim().into()),
            })
            .collect();
        Action::Edit { ops }
    }

    fn panel(&mut self, ui: &mut egui::Ui) -> Choice {
        ui.set_width((ui.ctx().screen_rect().width() - 70.).clamp(240., 515.));
        ui.heading("Notas de revisión");
        let existing = self.rows.iter().filter(|r| r.existing.is_some()).count();
        ui.small(format!(
            "{} recibidas  ·  {} cuadros con marca previa",
            self.rows.len(),
            existing
        ));
        ui.separator();
        egui::ScrollArea::vertical()
            .max_height(ui.ctx().screen_rect().height() * 0.44)
            .show(ui, |ui| {
                for row in &mut self.rows {
                    ui.push_id(row.note.frame, |ui| {
                        ui.horizontal(|ui| {
                            ui.add_enabled(
                                row.existing.is_none(),
                                egui::Checkbox::without_text(&mut row.checked),
                            );
                            ui.monospace(transport::time(row.note.frame, self.rate));
                            ui.add(egui::Label::new(&row.note.text).wrap());
                        });
                        if let Some(prior) = &row.existing {
                            ui.colored_label(
                                crate::desktop_ui::accent(),
                                format!("Se conserva · {prior}"),
                            );
                        }
                    });
                    ui.separator();
                }
            });
        let n = self.rows.iter().filter(|r| r.checked).count();
        if existing == self.rows.len() {
            ui.label("Todos los cuadros ya tienen marca.");
        } else {
            ui.small("Ctrl+Z deshace la importación completa.");
        }
        let mut choice = Choice::Wait;
        ui.horizontal(|ui| {
            if ui.button("Cerrar").clicked() {
                choice = Choice::Close;
            }
            if ui
                .add_enabled(n > 0, direct::primary("Añadir marcas"))
                .clicked()
            {
                choice = Choice::Add;
            }
            ui.small(format!("{n} seleccionadas"));
        });
        choice
    }
}

enum Choice {
    Wait,
    Close,
    Add,
}

impl Workspace {
    pub(super) fn share_review(&mut self, include: bool) {
        let Some(v) = self.view.as_ref() else { return };
        self.room.player = None;
        let result = picker::choose(Pick::Review).and_then(|files| {
            let Some(path) = files.first() else {
                return Ok(false);
            };
            write_page(v, path, include)?;
            Ok(true)
        });
        match result {
            Ok(true) => {
                self.room.error = None;
                self.room.notice = Some(
                    "Página guardada. Entrega el HTML junto con el MP4 completo de este corte."
                        .into(),
                );
            }
            Ok(false) => {}
            Err(e) => self.room.error = Some(e.to_string()),
        }
    }

    pub(super) fn pick_notes(&mut self) {
        self.room.player = None;
        match picker::choose(Pick::Notes) {
            Ok(files) => {
                if let Some(path) = files.first() {
                    self.receive_notes(path)
                }
            }
            Err(e) => self.room.error = Some(e.to_string()),
        }
    }

    pub(super) fn receive_notes(&mut self, path: &Path) {
        if self.has_unsaved_clip()
            || self.panel.desk.live
            || self.scene_draft.viewing()
            || self.drag.is_some()
            || self.graphic_gesture.is_some()
        {
            self.room.error = Some("Termina el ajuste en curso antes de recibir notas.".into());
            return;
        }
        let Some(v) = &self.view else {
            self.room.error = Some("Abre el montaje revisado antes de añadir las notas.".into());
            return;
        };
        self.room.player = None;
        match Inbox::read(path, v) {
            Ok(inbox) => {
                self.room.error = None;
                self.room.inbox = Some(inbox);
            }
            Err(e) => self.room.error = Some(e.to_string()),
        }
    }

    pub(super) fn review_notes_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut inbox) = self.room.inbox.take() else {
            return;
        };
        if self
            .view
            .as_ref()
            .is_none_or(|v| v.status.document_sha256 != inbox.document)
            || self.work.is_some()
        {
            self.room.error = Some("El proyecto cambió. Abre de nuevo las notas.".into());
            return;
        }
        let modal = egui::Modal::new("edit-notes".into()).show(ctx, |ui| inbox.panel(ui));
        if modal.should_close() {
            return;
        }
        match modal.inner {
            Choice::Wait => self.room.inbox = Some(inbox),
            Choice::Close => {}
            Choice::Add => self.edit(ctx, inbox.action()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(name: &str) -> (PathBuf, View) {
        let root = std::env::temp_dir().join(format!(
            "review-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let file = root.join("Corte.edit");
        std::fs::create_dir(&root).unwrap();
        commands::create(&file, "test").unwrap();
        (root, commands::view(&file).unwrap())
    }

    #[test]
    fn rejects_wrong_cut_rate_frames_duplicate_and_invalid_notes() {
        let (root, v) = project("invalid");
        let mut packet = Packet::new(&v).unwrap();
        packet.notes.push(Note {
            frame: 0,
            text: "Música".into(),
        });
        let raw = serde_json::to_value(packet).unwrap();
        let check = |val: &serde_json::Value| {
            Inbox::from_bytes(&serde_json::to_vec(val).unwrap(), &v).is_ok()
        };
        assert!(check(&raw));
        for key in ["num", "den", "frames", "cut", "format", "extra"] {
            let mut wrong = raw.clone();
            wrong[key] = if raw[key].is_number() {
                serde_json::json!(42)
            } else {
                serde_json::json!("otro")
            };
            assert!(!check(&wrong), "{key}");
        }
        let mut bad = raw.clone();
        bad["notes"] = serde_json::json!([raw["notes"][0], raw["notes"][0]]);
        assert!(!check(&bad));
        bad["notes"] = serde_json::json!([]);
        assert!(!check(&bad));
        bad = raw.clone();
        bad["notes"][0]["frame"] = raw["frames"].clone();
        assert!(!check(&bad));
        for text in ["  ", "\n", "niño\t", "á".repeat(81).as_str()] {
            bad = raw.clone();
            bad["notes"][0]["text"] = serde_json::json!(text);
            assert!(!check(&bad));
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn template_escapes_notes_never_exports_paths_or_replaces_a_file() {
        let (root, mut v) = project("template");
        let file = root.join("mis notas.html");
        let attack = "</script><script>evil()</script>&";
        let key = studio::roles::review_fingerprint(&v.document).unwrap();
        v.document = commands::apply(
            &v.document,
            &[Edit::IndexMarker {
                frame: 0,
                text: Some(attack.into()),
            }],
        )
        .unwrap();
        assert_eq!(studio::roles::review_fingerprint(&v.document).unwrap(), key);
        let private = page(&v, false).unwrap();
        assert!(!private.contains("evil()"));
        write_page(&v, &file, true).unwrap();
        let source = std::fs::read_to_string(&file).unwrap();
        assert!(
            source.contains("evil()") && !source.contains(attack) && !source.contains("@EDIT_CUT@")
        );
        assert!(!source.contains(root.to_str().unwrap()));
        assert!(write_page(&v, &file, false).is_err());
        assert_eq!(source, std::fs::read_to_string(&file).unwrap());
        v.document.settings["changed"] = serde_json::json!(true);
        assert_ne!(studio::roles::review_fingerprint(&v.document).unwrap(), key);
        std::fs::remove_dir_all(root).unwrap();
    }
}
