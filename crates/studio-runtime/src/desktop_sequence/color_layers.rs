//! Clip styles and time-bounded SDR grades share the native creative compiler.
//! Only a confirmed action changes the journal. Frame intervals are half-open.
use super::*;
use douno_linear_render::color_program::{GradeNode, Program, VisualGrade};
use douno_linear_render::creative_color::Style;
use studio::timeline_color::Adjustment;

const STYLES: [(&str, Style); 6] = [
    ("Natural", Style::Natural),
    ("Cine", Style::Cinema),
    ("Editorial", Style::Editorial),
    ("Cálido", Style::Warm),
    ("Noir", Style::Noir),
    ("Producto", Style::Product),
];

fn menu(ui: &mut egui::Ui, selected: Option<Style>) -> Option<(&'static str, Style)> {
    let label = STYLES
        .iter()
        .find(|(_, s)| Some(*s) == selected)
        .map_or("Estilos", |s| s.0);
    let mut choice = None;
    crate::desktop_components::menu_boton_acotado(ui, label, |ui| {
        ui.small("Estilo SDR");
        for (name, style) in STYLES {
            if ui.selectable_label(Some(style) == selected, name).clicked() {
                choice = Some((name, style));
                ui.close_menu();
            }
        }
    });
    choice
}

#[derive(Default)]
pub(super) struct Swatch {
    last: Option<(usize, Style)>,
    error: Option<String>,
}

impl Swatch {
    fn install(
        &mut self,
        program: &mut Program,
        frames: u64,
        choice: (&str, Style),
    ) -> Result<usize> {
        let mut base = program.clone();
        let Program::Sdr { nodes, output, .. } = &mut base else {
            return Err("Solo SDR".into());
        };
        // Replace only the terminal node created during this audition.
        if self
            .last
            .is_some_and(|(i, _)| i + 1 == nodes.len() && *output == nodes.len())
        {
            if let Some(GradeNode::Visual { input, .. }) = nodes.last() {
                *output = *input;
                nodes.pop();
            }
        }
        let index = nodes.len();
        *program = choice.1.recipe(choice.0).append(&base, frames, 1_000_000)?;
        self.last = Some((index, choice.1));
        Ok(index)
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        p: &mut Program,
        frames: u64,
        node: &mut usize,
    ) {
        if !matches!(p, Program::Sdr { .. }) {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if let Some(s) = menu(ui, self.last.map(|(_, s)| s)) {
                match self.install(p, frames, s) {
                    Ok(i) => {
                        *node = i;
                        self.error = None;
                    }
                    Err(e) => self.error = Some(e.to_string()),
                }
            }
            ui.small(format!("SDR   ·   Nodo {}", *node + 1));
        });
        if let Some(e) = &self.error {
            ui.small(e);
        }
        if let Program::Sdr { nodes, .. } = p {
            if let Some(GradeNode::Visual { grade, .. }) = nodes.get_mut(*node) {
                if self.last.is_some_and(|(i, _)| i == *node) {
                    intensity(ui, grade);
                }
            }
        }
    }
}

fn intensity(ui: &mut egui::Ui, g: &mut VisualGrade) {
    if g.strength_keys.is_empty() {
        if let Some(v) = direct::amount(
            ui,
            "Intensidad",
            g.strength_ppm as f64 / 10000.,
            0.,
            100.,
            " %",
            100.,
        ) {
            g.strength_ppm = (v * 10000.).round() as u32;
        }
    } else {
        ui.small("Intensidad animada");
    }
}

#[derive(Default)]
pub(super) struct Panel {
    pub(super) open: bool,
    saved: Vec<Adjustment>,
    draft: Option<Adjustment>,
    error: Option<String>,
    selected: Option<Style>,
}

impl Panel {
    pub(super) fn reload(&mut self, v: &View) {
        self.draft = None;
        self.selected = None;
        self.saved.clear();
        self.error = match studio::timeline_color::read(&v.document) {
            Ok(layers) => {
                self.saved = layers;
                None
            }
            Err(e) => Some(e.to_string()),
        };
    }
    pub(super) fn pending(&self) -> Option<&Adjustment> {
        self.draft.as_ref().filter(|d| !self.saved.contains(d))
    }
    pub(super) fn valid_preview(&self) -> Option<&Adjustment> {
        self.pending().filter(|a| {
            !a.name.trim().is_empty() && a.name.chars().count() <= 80 && a.compile(a.end).is_ok()
        })
    }

    fn add(&mut self, [start, end]: [u64; 2]) {
        let Some(n) = (1..=16).find(|n| !self.saved.iter().any(|a| a.id == format!("grade:{n}")))
        else {
            return;
        };
        let default = STYLES[1];
        self.draft = Some(Adjustment {
            id: format!("grade:{n}"),
            name: format!("Capa {n}"),
            start,
            end,
            enabled: true,
            grade: default.1.grade(),
        });
        self.selected = Some(default.1);
    }
    fn list(&mut self, ui: &mut egui::Ui, range: [u64; 2], total: u64) -> Option<Action> {
        let mut op = None;
        if ui
            .add_enabled(
                self.saved.len() < 16 && total > 0,
                direct::primary("+ Capa"),
            )
            .clicked()
        {
            self.add(range);
        }
        ui.small(format!(
            "Marcas I/O   ·   {}–{}   ·   {} capas de 16",
            range[0],
            range[1] - 1,
            self.saved.len()
        ));
        // Displayed top-first = applied last; position is the stack index.
        let count = self.saved.len();
        for (position, a) in self.saved.iter().enumerate().rev() {
            ui.push_id(&a.id, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let mut enabled = a.enabled;
                    if ui
                        .checkbox(&mut enabled, "")
                        .on_hover_text("Activar capa")
                        .changed()
                    {
                        op = Some(Edit::SetTimelineColor {
                            adjustment: Adjustment {
                                enabled,
                                ..a.clone()
                            },
                        });
                    }
                    if ui.button(&a.name).clicked() {
                        self.draft = Some(a.clone());
                        self.selected = None;
                    }
                    ui.small(format!("{}–{}", a.start, a.end - 1));
                    if ui
                        .add_enabled(position + 1 < count, egui::Button::new("↑").small())
                        .on_hover_text("Aplicar después (subir en la pila)")
                        .clicked()
                    {
                        op = Some(Edit::MoveTimelineColor {
                            id: a.id.clone(),
                            position: position + 1,
                        });
                    }
                    if ui
                        .add_enabled(position > 0, egui::Button::new("↓").small())
                        .on_hover_text("Aplicar antes (bajar en la pila)")
                        .clicked()
                    {
                        op = Some(Edit::MoveTimelineColor {
                            id: a.id.clone(),
                            position: position - 1,
                        });
                    }
                    if ui
                        .add_enabled(count < 16, egui::Button::new("Duplicar").small())
                        .clicked()
                    {
                        if let Some(n) =
                            (1..=16).find(|n| !self.saved.iter().any(|x| x.id == format!("grade:{n}")))
                        {
                            op = Some(Edit::DuplicateTimelineColor {
                                id: a.id.clone(),
                                new_id: format!("grade:{n}"),
                            });
                        }
                    }
                    if ui.small_button("Quitar").clicked() {
                        op = Some(Edit::RemoveTimelineColor { id: a.id.clone() });
                    }
                });
            });
        }
        ui.small("La corrección actúa sobre la composición SDR dentro del intervalo. La última capa se aplica al final.");
        op.map(|e| Action::Edit { ops: vec![e] })
    }
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        range: [u64; 2],
        total: u64,
        frame: u64,
    ) -> Option<Action> {
        if let Some(e) = &self.error {
            ui.label(e);
            return None;
        }
        let Some(a) = self.draft.as_mut() else {
            return self.list(ui, range, total);
        };
        ui.horizontal_wrapped(|ui| {
            if let Some(c) = menu(ui, self.selected) {
                self.selected = Some(c.1);
                a.grade = c.1.grade();
            }
            ui.add(
                egui::TextEdit::singleline(&mut a.name)
                    .char_limit(80)
                    .desired_width(112.),
            );
            ui.checkbox(&mut a.enabled, "Activa");
        });
        interval(ui, a, range, total);
        if !(a.start..a.end).contains(&frame) {
            ui.small("Cabezal fuera de la capa");
        }
        intensity(ui, &mut a.grade);
        let valid =
            !a.name.trim().is_empty() && a.compile(total).is_ok() && !self.saved.contains(a);
        let mut op = None;
        let mut cancel = false;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(valid, direct::primary("Aplicar capa"))
                .clicked()
            {
                op = Some(Action::Edit {
                    ops: vec![Edit::SetTimelineColor {
                        adjustment: a.clone(),
                    }],
                });
            }
            cancel = ui.button("Descartar").clicked();
        });
        grade_controls::basics(ui, &mut a.grade);
        if cancel {
            self.draft = None;
            self.selected = None;
        }
        op
    }

    pub(super) fn ruler(&self, p: &egui::Painter, rect: Rect, x0: f32, scale: f32) {
        let draft = self.draft.as_ref().filter(|_| self.open);
        for (i, a) in self
            .saved
            .iter()
            .filter(|a| draft.is_none_or(|d| d.id != a.id))
            .chain(draft)
            .enumerate()
        {
            let y = rect.bottom() - 2. - (i % 3) as f32 * 3.;
            let color = if !a.enabled {
                Color32::GRAY
            } else if draft == Some(a) {
                crate::desktop_ui::accent()
            } else {
                Color32::from_rgb(189, 146, 247)
            };
            p.hline(
                (x0 + scale * a.start as f32)..=(x0 + scale * a.end as f32),
                y,
                Stroke::new(2., color),
            );
        }
    }
}

fn interval(ui: &mut egui::Ui, a: &mut Adjustment, range: [u64; 2], total: u64) {
    ui.horizontal_wrapped(|ui| {
        if ui.small_button("Usar I/O").clicked() {
            [a.start, a.end] = range;
        }
        if ui.small_button("Todo").clicked() {
            a.start = 0;
            a.end = total;
        }
        let mut last = a.end - 1;
        ui.add(
            egui::DragValue::new(&mut a.start)
                .prefix("De ")
                .range(0..=last),
        );
        if ui
            .add(
                egui::DragValue::new(&mut last)
                    .prefix("a ")
                    .range(a.start..=total - 1),
            )
            .changed()
        {
            a.end = last + 1;
        }
    });
}
