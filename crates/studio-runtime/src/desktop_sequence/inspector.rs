use super::*;
use studio::studio_tools::{Cue, Layers};
#[derive(Default)]
pub(super) struct Panel {
    pub pair: studio::studio_tools::Pair,
    pub calibrated: bool,
    pub depth: Option<(usize, usize, Vec<Option<f64>>)>,
    pub layers: Option<Layers>,
    pub cut: usize,
    pub cues: Vec<Cue>,
    pub track: String,
    pub shift: i64,
    pub report: String,
    pub reference: Option<PathBuf>,
    pub page: usize,
    pub samples: std::collections::VecDeque<u128>,
    pub issues: Vec<usize>,
    pub automatic: bool,
    pub limit: u128,
    pub slow: u8,
}
impl Panel {
    pub fn shortcuts(&mut self, ui: &mut egui::Ui) {
        ui.label("Cortar pistas · Ctrl + Mayús");
        for (i, k) in ["K", "B", "X", "D"].iter().enumerate() {
            ui.radio_value(&mut self.cut, i, *k);
        }
        ui.small("Cambio para esta sesión");
    }
    pub fn cut_key(&self) -> egui::Key {
        [egui::Key::K, egui::Key::B, egui::Key::X, egui::Key::D][self.cut]
    }
    pub fn sample(&mut self, ms: u128) -> bool {
        if self.samples.len() == 120 {
            self.samples.pop_front();
        }
        self.samples.push_back(ms);
        self.slow = if ms > self.limit.max(80) {
            self.slow.saturating_add(1)
        } else {
            0
        };
        self.automatic && self.slow >= 3
    }
    pub fn performance(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.automatic, "Aligerar vista si tarda demasiado");
        let mut ms = self.limit.max(80) as u32;
        if ui
            .add(egui::Slider::new(&mut ms, 80..=800).text("Límite (ms)"))
            .changed()
        {
            self.limit = ms.into();
            self.slow = 0;
        }
        ui.small("Tras tres cuadros lentos se desactiva la resolución nativa del visor. La exportación conserva su calidad.");
        let mut xs: Vec<_> = self.samples.iter().copied().collect();
        xs.sort_unstable();
        if !xs.is_empty() {
            ui.label(format!(
                "{} vistas · mediana {} ms · P95 {} ms",
                xs.len(),
                xs[xs.len() / 2],
                xs[(xs.len() * 95).div_ceil(100) - 1]
            ));
        }
        if ui.button("Reiniciar medición").clicked() {
            self.samples.clear();
            self.slow = 0;
        }
    }
    pub fn captions(&mut self, ui: &mut egui::Ui, v: &View) -> bool {
        ui.small("Arrastra un SRT. Selecciona la pista que acompaña a los subtítulos.");
        for t in v
            .document
            .sequence
            .tracks
            .iter()
            .filter(|t| t.role == Role::Video)
        {
            ui.radio_value(&mut self.track, t.id.clone(), &t.id);
        }
        if self.cues.is_empty() {
            return false;
        }
        ui.add(
            egui::DragValue::new(&mut self.shift)
                .range(-100000..=100000)
                .prefix("Desfase (cuadros) "),
        );
        let pages = self.cues.len().div_ceil(12);
        self.page = self.page.min(pages - 1);
        ui.horizontal(|ui| {
            if ui.button("Anterior").clicked() {
                self.page = self.page.saturating_sub(1);
            }
            ui.label(format!("{}/{}", self.page + 1, pages));
            if ui.button("Siguiente").clicked() {
                self.page = (self.page + 1).min(pages - 1);
            }
        });
        egui::ScrollArea::vertical()
            .max_height(200.)
            .show(ui, |ui| {
                for c in self.cues.iter_mut().skip(self.page * 12).take(12) {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut c.start)
                                .range(0..=v.document.sequence.frames)
                                .prefix("De "),
                        );
                        ui.add(
                            egui::DragValue::new(&mut c.end)
                                .range(0..=v.document.sequence.frames)
                                .prefix("A "),
                        );
                    });
                    ui.text_edit_singleline(&mut c.text);
                }
            });
        ui.button("Crear títulos de esta página").clicked()
    }
}
pub(super) fn curve(ui: &mut egui::Ui, s: &mut kt::Style, duration: u16) {
    if s.position_keys.len() < 2 {
        return;
    }
    ui.label("Trayectoria · X azul / Y naranja");
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(40.), 82.),
        egui::Sense::hover(),
    );
    ui.painter().rect_filled(rect, 3., Color32::from_gray(24));
    let range = s
        .position_keys
        .iter()
        .flat_map(|k| k.position)
        .map(i32::abs)
        .max()
        .unwrap_or(0)
        .max(10) as f32;
    for (axis, color) in [Color32::LIGHT_BLUE, Color32::LIGHT_RED]
        .into_iter()
        .enumerate()
    {
        let line = (0..=96)
            .map(|i| {
                let t = i as f32 / 96.;
                let p = s.position_at(f64::from(t) * f64::from(duration - 1));
                egui::pos2(
                    rect.left() + rect.width() * t,
                    rect.center().y - 38. * p[axis] as f32 / range,
                )
            })
            .collect();
        ui.painter()
            .add(egui::Shape::line(line, Stroke::new(1.6, color)));
    }
    ui.horizontal_wrapped(|ui| {
        for (label, smooth) in [("Suavizar todo", true), ("Lineal", false)] {
            if ui.button(label).clicked() {
                for k in &mut s.position_keys {
                    k.smooth = smooth;
                }
            }
        }
        if ui.button("Invertir recorrido").clicked() {
            let sum =
                s.position_keys.first().unwrap().frame + s.position_keys.last().unwrap().frame;
            let easing: Vec<_> = s.position_keys.iter().map(|k| k.smooth).collect();
            s.position_keys.reverse();
            for (i, k) in s.position_keys.iter_mut().enumerate() {
                k.frame = sum - k.frame;
                k.smooth = easing[easing.len().saturating_sub(i + 2)];
            }
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quality_guard() {
        let mut p = Panel {
            automatic: true,
            ..Default::default()
        };
        for ms in [100, 100, 10, 90, 90] {
            assert!(!p.sample(ms));
        }
        assert!(p.sample(90));
        for _ in 0..200 {
            p.sample(10);
        }
        assert_eq!(p.samples.len(), 120);
    }
}

impl Panel {
    pub fn depth_ui(&mut self, ui: &mut egui::Ui, frame: u64, last: u64) -> bool {
        let p = &mut self.pair;
        ui.small("Solo pares estéreo rectificados de la misma escena con cámaras paralelas y centro óptico centrado.");
        let mut changed = false;
        for (name, at) in [("Izquierda", &mut p.left), ("Derecha", &mut p.right)] {
            ui.horizontal(|ui| {
                changed |= ui
                    .add(egui::DragValue::new(at).range(0..=last).prefix(name))
                    .changed();
                if ui.button("Usar cursor").clicked() {
                    *at = frame;
                    changed = true;
                }
            });
        }
        changed |= ui
            .add(
                egui::DragValue::new(&mut p.baseline_mm)
                    .range(1.0..=5000.)
                    .prefix("Separación ")
                    .suffix(" mm"),
            )
            .changed();
        changed |= ui
            .add(
                egui::DragValue::new(&mut p.horizontal_degrees)
                    .range(10.0..=140.)
                    .prefix("Campo horizontal ")
                    .suffix("°"),
            )
            .changed();
        changed |= ui
            .checkbox(&mut p.detail, "Buscar más detalle en zonas difíciles")
            .changed();
        if changed {
            self.depth = None;
            self.calibrated = false;
        }
        ui.checkbox(&mut self.calibrated, "Verifiqué el par y su calibración");
        let request = ui
            .add_enabled(
                self.calibrated && p.left != p.right,
                egui::Button::new("Calcular profundidad"),
            )
            .clicked();
        if let Some((nx, ny, z)) = &self.depth {
            let n = z.iter().flatten().count();
            ui.label(format!(
                "{n} de {} puntos estimados · gris sin datos",
                z.len()
            ));
            let size = ui.available_width() / (*nx as f32);
            let (rect, response) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), size * (*ny as f32)),
                egui::Sense::hover(),
            );
            let mut hover = None;
            for (i, value) in z.iter().enumerate() {
                let point = rect.min + Vec2::new((i % nx) as f32, (i / nx) as f32) * size;
                let cell = Rect::from_min_size(point, Vec2::splat(size));
                let color = value.map_or(Color32::DARK_GRAY, |d| {
                    let c = (255. / (1. + d)) as u8;
                    Color32::from_rgb(c, 170, 255 - c)
                });
                ui.painter().rect_filled(cell, 0., color);
                if response.hover_pos().is_some_and(|p| cell.contains(p)) {
                    hover = *value;
                }
            }
            if let Some(z) = hover {
                response.on_hover_text(format!("Profundidad estimada {z:.2} m"));
            }
        }
        request
    }
}
