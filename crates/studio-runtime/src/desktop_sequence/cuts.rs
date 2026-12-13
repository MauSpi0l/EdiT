use super::*;
use douno_linear_render::{
    compositor::Ease,
    dissolve::{Align, Spec, MENU},
};
#[derive(Default)]
pub struct Cuts {
    key: Option<(String, String)>,
    draft: Spec,
}
impl Cuts {
    pub fn show(&mut self, ui: &mut egui::Ui, v: &View, id: &str) -> Option<Action> {
        let pair = v
            .document
            .sequence
            .tracks
            .iter()
            .filter(|t| t.role == Role::Video)
            .flat_map(|t| t.items.windows(2))
            .find(|p| {
                p[0].id == id && p[0].timeline.end_exclusive.ticks == p[1].timeline.start.ticks
            })?;
        let k = (id.to_owned(), v.status.document_sha256.clone());
        let mut op = None;
        ui.collapsing("Transición al siguiente clip", |ui| {
            if self.key.as_ref() != Some(&k) {
                self.key = Some(k);
                self.draft = studio::transitions::cuts(&v.document)
                    .ok()
                    .and_then(|m| m.get(id).map(|p| p.1))
                    .unwrap_or_default();
            }
            let s = &mut self.draft;
            egui::ComboBox::from_id_salt("cut-type")
                .selected_text(MENU.iter().find(|p| p.0 == s.kind).unwrap().1)
                .show_ui(ui, |ui| {
                    for &(kind, label) in MENU {
                        if studio::transitions::exportable(Spec { kind, ..*s }) {
                            ui.selectable_value(&mut s.kind, kind, label);
                        }
                    }
                });
            ui.add(
                egui::DragValue::new(&mut s.duration)
                    .range(2..=600)
                    .suffix(" cuadros"),
            );
            ui.horizontal_wrapped(|ui| {
                for (a, label) in [
                    (Align::Start, "Inicia en corte"),
                    (Align::Center, "Centro"),
                    (Align::End, "Termina en corte"),
                ] {
                    ui.selectable_value(&mut s.align, a, label);
                }
            });
            ui.horizontal_wrapped(|ui| {
                for (e, label) in [
                    (Ease::Linear, "Lineal"),
                    (Ease::Smooth, "Suave"),
                    (Ease::Bezier([420000, 0, 1000000, 1000000]), "Acelerar"),
                    (Ease::Bezier([0, 0, 580000, 1000000]), "Frenar"),
                ] {
                    ui.selectable_value(&mut s.ease, e, label);
                }
            });
            ui.checkbox(&mut s.reverse, "Invertir tiempo e intercambiar");
            let req = s.requirements();
            if req.mirror {
                ui.checkbox(&mut s.mirror, "Espejo horizontal");
            }
            if req.analysis {
                ui.small("Análisis bidireccional · disolución en zonas sin correspondencia");
            }
            if req.retime {
                ui.small("Rampa temporal de imagen · fundido de audio");
            }
            if req.neighbors != [0; 2] {
                ui.small(format!(
                    "Muestras adicionales · {} antes y {} después",
                    req.neighbors[0], req.neighbors[1]
                ));
            }
            if let Ease::Bezier(mut h) = s.ease {
                ui.collapsing("Curva temporal", |ui| {
                    for (value, name) in
                        h.iter_mut()
                            .zip(["Salida X", "Salida Y", "Entrada X", "Entrada Y"])
                    {
                        ui.add(egui::Slider::new(value, 0..=1000000).text(name));
                    }
                });
                s.ease = Ease::Bezier(h);
            }
            ui.checkbox(
                &mut s.correlated,
                "Audio correlacionado · ganancia constante",
            );
            if req.softness || req.intensity || req.density || req.center || req.seed {
                ui.collapsing("Diseño", |ui| {
                    if req.softness {
                        ui.add(egui::Slider::new(&mut s.width, 0..=1000).text("Suavidad"));
                    }
                    if req.intensity {
                        ui.add(egui::Slider::new(&mut s.power, 0..=1000).text("Intensidad"));
                    }
                    if req.density {
                        let temporal = req.neighbors != [0; 2];
                        ui.add(
                            egui::Slider::new(&mut s.count, 2..=if temporal { 8 } else { 48 })
                                .text(if temporal { "Muestras" } else { "Densidad" }),
                        );
                    }
                    if req.center {
                        ui.add(egui::Slider::new(&mut s.center[0], 0..=1000).text("Centro X"));
                        ui.add(egui::Slider::new(&mut s.center[1], 0..=1000).text("Centro Y"));
                    }
                    if req.seed {
                        ui.add(egui::DragValue::new(&mut s.seed).prefix("Semilla "));
                    }
                });
            }
            let (tail, head) = s.handles();
            ui.small(format!(
                "Extensión de salida +{tail} · entrada −{head} · SDR CPU"
            ));
            for (name, spec) in [("Aplicar transición", Some(*s)), ("Retirar", None)] {
                if ui.button(name).clicked() {
                    op = Some(Action::Edit {
                        ops: vec![Edit::SetTransition {
                            a: id.into(),
                            b: pair[1].id.clone(),
                            spec,
                        }],
                    });
                }
            }
        });
        op
    }
}
