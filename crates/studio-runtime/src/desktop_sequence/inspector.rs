use super::*;
use studio::studio_tools::{Cue, Layers};
#[derive(Default)]
pub(super) struct Panel {
    pub desk: assembly::Desk,
    pub pair: studio::studio_tools::Pair,
    pub calibrated: bool,
    pub depth: Option<(usize, usize, Vec<Option<f64>>)>,
    pub layers: Option<Layers>,
    pub cut: usize,
    pub path: studio::motion_path::PathDraft,
    pub path_note: String,
    pub hits: Vec<(u64, f64)>,
    pub threshold: f64,
    pub labels: std::collections::BTreeMap<u64, (f64, bool)>,
    pub language: usize,
    pub quick: bool,
    pub vocabulary: String,
    pub motion: u8,
    pub jump: Option<u64>,
    pub note: String,

    pub cues: Vec<Cue>,
    pub save_cues: bool,
    pub script:String,
    pub line_width:usize,
    pub takes:Vec<studio::captions::Hit>,
    pub take_key: String,
    pub track: String,
    pub shift: i64,
    pub report: String,
    pub reference: Option<PathBuf>,
    pub page: usize,
    pub samples: std::collections::VecDeque<u128>,
    pub predictor: douno_performance::planificador::Predictor,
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
        ui.small("I / O · Inicio y fin de mezcla");
        ui.small("Alt + ← / → · Frase anterior y siguiente");
        ui.small("Alt + Espacio · Escuchar frase");
    }
    pub fn cut_key(&self) -> egui::Key {
        [egui::Key::K, egui::Key::B, egui::Key::X, egui::Key::D][self.cut]
    }
    pub fn sample(&mut self, ms: u128) -> bool {
        if self.samples.len() == 120 {
            self.samples.pop_front();
        }
        self.samples.push_back(ms);
        self.predictor.observar(ms as f64);
        self.slow = if ms > self.limit.max(80) {
            self.slow.saturating_add(1)
        } else {
            0
        };
        // Predictivo: un cuadro lento + tendencia que supera el
        // límite aligera ya, sin esperar a encadenar tres lentos.
        let anticipado = self.predictor.observaciones >= 5
            && self.slow >= 1
            && self
                .predictor
                .predecir()
                .is_some_and(|p| p > self.limit.max(80) as f64);
        self.automatic && (self.slow >= 3 || anticipado)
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
        ui.small("Si la tendencia anticipa cuadros lentos se desactiva la resolución nativa del visor antes de encadenarlos. La exportación conserva su calidad.");
        if let Some(predicho) = self.predictor.predecir() {
            let precision = self.predictor.precision().map_or_else(
                || "sin error medido todavía".to_string(),
                |(n, medio, p95)| {
                    format!(
                        "error medio {:.0} % · P95 {:.0} % en {n} vistas",
                        medio * 100.0,
                        p95 * 100.0
                    )
                },
            );
            ui.label(format!(
                "Siguiente vista ≈ {predicho:.0} ms · {precision}"
            ));
        }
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
            self.predictor = Default::default();
            self.slow = 0;
        }
    }
    pub fn captions(
        &mut self,
        ui: &mut egui::Ui,
        v: &View,
        cursor: u64,
        journal: Option<&std::path::Path>,
    ) -> bool {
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
        if ui.button("Guardar subtítulos en el montaje").on_hover_text("Journala mezcla y cues: deshacer los revierte y el MP4 los lleva como pista mov_text").clicked() {
            self.save_cues = true;
        }
        if self.cues.is_empty() {
            ui.small("Sin cues: guardar retira los subtítulos journalados.");
            return false;
        }
        ui.add(
            egui::DragValue::new(&mut self.shift)
                .range(-100000..=100000)
                .prefix("Desfase (cuadros) "),
        );
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut self.motion, 0, "Fijo");
            ui.radio_value(&mut self.motion, 1, "Subir");
            ui.radio_value(&mut self.motion, 2, "Entrar de lado");
        });
        if self.line_width==0 {self.line_width=42;}
        ui.add(egui::Slider::new(&mut self.line_width,12..=80).text("Caracteres por línea"));
        ui.collapsing("Guion · buscar tomas",|ui|{
         ui.text_edit_multiline(&mut self.script);
         if self.script.trim().is_empty(){self.takes.clear();return}
         ui.small("Una frase por línea. El porcentaje mide coincidencia de palabras sobre los tiempos de los subtítulos.");
         let key=studio::key(&self.cues.iter().map(|c|(c.start,c.end,&c.text)).collect::<Vec<_>>()).unwrap_or_default();
         if self.take_key!=key{self.takes.clear();}
         for line in self.script.lines().filter(|l|!l.trim().is_empty()).take(64){
           if ui.button(line).clicked(){
             self.take_key=key.clone();
             self.takes=studio::captions::takes(line,&self.cues).unwrap_or_else(|e|{self.note=e.to_string();vec![]});
             if self.takes.is_empty(){self.note="Sin coincidencias suficientes".into();}
           }
         }
         for h in &self.takes{
            let start=self.cues[h.first].start+self.shift;
            if ui.button(format!("{}–{} · {} % {}",start,self.cues[h.last].end+self.shift,h.score,if h.complete{""}else{"· incompleta"})).clicked(){
              self.desk.selected=(h.first..=h.last).collect();self.desk.plan=None;self.page=h.first/12;self.jump=Some(start.max(0) as u64);
            }
         }
        });
        for extension in ["srt","vtt","ttml"] {
        if ui.button(format!("Guardar {} junto al montaje",extension.to_uppercase())).clicked() {
            let save = || -> Result<String> {
                use std::io::Write;
                let raw = studio::captions::sidecar(
                    &self.cues,
                    v.document.sequence.profile.fps,
                    self.shift,
                    v.document.sequence.frames,extension,self.line_width,
                )?;
                let path = journal.ok_or("Falta montaje")?.with_extension(format!(
                    "{}.{extension}",
                    SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis()
                ));
                std::fs::File::create_new(&path)?.write_all(raw.as_bytes())?;
                Ok(format!("Guardado en {}", path.display()))
            };
            self.note = save().unwrap_or_else(|e| e.to_string());
        }
        }
        ui.label(&self.note);
        let mut split = None;
        let mut join = None;
        ui.add(egui::TextEdit::singleline(&mut self.desk.search).hint_text("Buscar en el diálogo"));
        let search = self.desk.search.to_lowercase();
        if !search.trim().is_empty() {
            let matches: Vec<_> = self
                .cues
                .iter()
                .enumerate()
                .filter(|(_, c)| c.text.to_lowercase().contains(&search))
                .map(|(i, _)| i)
                .collect();
            if ui
                .button(format!("Seleccionar {} coincidencias", matches.len()))
                .clicked()
            {
                self.desk.selected = matches.into_iter().collect();
                self.page = self.desk.selected.first().copied().unwrap_or_default() / 12;
                self.desk.plan = None;
            }
        }
        ui.small("Selecciona frases y revisa los cortes en Montaje por voz y ritmo.");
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
                for (idx, c) in self
                    .cues
                    .iter_mut()
                    .enumerate()
                    .skip(self.page * 12)
                    .take(12)
                {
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
                    if ui.text_edit_singleline(&mut c.text).changed() {
                        self.desk.plan = None;
                    }
                    let mut selected = self.desk.selected.contains(&idx);
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut selected, "Recortar").changed() {
                            if selected {
                                self.desk.selected.insert(idx);
                            } else {
                                self.desk.selected.remove(&idx);
                            }
                            self.desk.plan = None;
                        }
                        if ui.small_button("Escuchar").clicked() {
                            let a = (c.start + self.shift).max(0);
                            let b = (c.end + self.shift).min(v.document.sequence.frames);
                            if b > a {
                                self.desk.listen = Some((a as u64, b as u64))
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("Ir").clicked() {
                            self.jump = Some(
                                (c.start + self.shift).clamp(0, v.document.sequence.frames - 1)
                                    as u64,
                            );
                        }
                        if ui.small_button("Dividir aquí").clicked() {
                            split = Some(idx)
                        }
                        if ui.small_button("Unir siguiente").clicked() {
                            join = Some(idx)
                        }
                    });
                }
            });
        if split.is_some() || join.is_some() {
            self.desk.selected.clear();
            self.desk.plan = None;
        }
        if let Some(i) = split {
            self.note = studio::rhythm::split(&mut self.cues, i, cursor as i64 - self.shift)
                .err()
                .map(|e| e.to_string())
                .unwrap_or_default();
        }
        if let Some(i) = join {
            if i + 1 < self.cues.len() {
                let text = format!("{} {}", self.cues[i].text, self.cues[i + 1].text);
                if text.chars().count() <= 80 {
                    let right = self.cues.remove(i + 1);
                    self.cues[i].text = text;
                    self.cues[i].end = right.end;
                    self.note.clear();
                } else {
                    self.note = "La unión supera 80 caracteres".into()
                }
            } else {
                self.note = "Es la última frase".into()
            }
        }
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

impl Panel {
    pub fn marks(&mut self, ui: &mut egui::Ui, frame: u64) {
        if self.hits.is_empty() {
            return;
        }
        ui.collapsing("Ritmo de la mezcla", |ui| {
            let max = self.hits.iter().map(|x| x.1).fold(2.1, f64::max);
            ui.add(
                egui::Slider::new(&mut self.threshold, 2.0..=max)
                    .logarithmic(true)
                    .text("Fuerza mínima"),
            );
            let active = || self.hits.iter().filter(|(_, s)| *s >= self.threshold);
            ui.label(format!("{} sugerencias", active().count()));
            ui.horizontal(|ui| {
                if ui.button("Anterior").clicked() {
                    self.jump = active().rev().find(|x| x.0 < frame).map(|x| x.0)
                }
                if ui.button("Siguiente").clicked() {
                    self.jump = active().find(|x| x.0 > frame).map(|x| x.0)
                }
            });
            if let Some(&(f, score)) = self.hits.iter().find(|x| x.0 == frame) {
                ui.horizontal_wrapped(|ui| {
                    for (name, want) in [("Me sirve", true), ("Ignorar", false)] {
                        if ui
                            .selectable_label(
                                self.labels.get(&f).is_some_and(|x| x.1 == want),
                                name,
                            )
                            .clicked()
                        {
                            self.labels.insert(f, (score, want));
                        }
                    }
                });
            }
            let learned =
                studio::rhythm::calibrate(&self.labels.values().copied().collect::<Vec<_>>());
            if ui
                .add_enabled(
                    learned.is_some(),
                    egui::Button::new("Ajustar con mis ejemplos"),
                )
                .on_hover_text("Marca al menos un golpe útil y otro que quieras ignorar")
                .clicked()
            {
                self.threshold = learned.unwrap()
            }
            if ui.button("Restablecer sugerencias").clicked() {
                self.threshold = 2.;
                self.labels.clear()
            }
            ui.small("Usa Cortar en la marca elegida. Al editar se borra el análisis.");
        });
    }
    pub fn draw_path(&mut self, ui: &mut egui::Ui, s: &mut kt::Style, duration: u16, start: u64) {
        use kurbo::ParamCurve;
        ui.collapsing("Dibujar trayectoria", |ui| {
 ui.small("Arrastra los extremos y los dos controles interiores. El centro representa el centro del cuadro.");
 let (rect,_)=ui.allocate_exact_size(Vec2::new(ui.available_width().max(80.),160.),egui::Sense::hover());
 let paint=ui.painter();paint.rect_filled(rect,3.,Color32::from_gray(24));
 let screen=|x:f64,y:f64|rect.center()+Vec2::new(x as f32*rect.width(),y as f32*rect.height())/3000.;
 let pts=self.path.points.map(|[x,y]|screen(x as f64,y as f64));
 for pair in [[pts[0],pts[1]],[pts[2],pts[3]]]{paint.line_segment(pair,Stroke::new(1.,Color32::GRAY));}
 let curve=self.path.curve();
 paint.add(egui::Shape::line((0..=64).map(|i|{let p=curve.eval(i as f64/64.);screen(p.x,p.y)}).collect(),Stroke::new(2.,Color32::LIGHT_BLUE)));
 for (i,p) in pts.iter().enumerate(){
 let res=ui.interact(Rect::from_center_size(*p,Vec2::splat(16.)),ui.id().with(("path",i)),egui::Sense::drag());
 if res.dragged(){if let Some(q)=res.interact_pointer_pos(){let d=q-rect.center();self.path.points[i]=[d.x/rect.width(),d.y/rect.height()].map(|v|(3000.*v).round().clamp(-1500.,1500.) as i32);}}
 paint.circle_filled(*p,5.,if i==0||i==3{Color32::WHITE}else{Color32::LIGHT_RED});
 }
 ui.checkbox(&mut self.path.constant,"Uniformar recorrido");ui.checkbox(&mut self.path.ease,"Arranque y frenado suaves");
 ui.add(egui::Slider::new(&mut self.path.samples,2..=32).text("Claves"));
 if ui.button("Invertir trazado").clicked(){self.path.points.reverse()}
 if ui.button("Restablecer trazado").clicked(){self.path=Default::default()}
 let marks:Vec<_>=self.hits.iter().filter(|&&(frame,score)|frame>=start && frame<start+u64::from(duration)&&score>=self.threshold).map(|x|(x.0-start) as u16).collect();
 let manual=ui.button("Reemplazar claves del borrador").clicked();
 let sync=ui.add_enabled((2..=32).contains(&marks.len()),egui::Button::new(format!("Sincronizar con {} golpes",marks.len()))).on_hover_text("Usa de 2 a 32 golpes dentro del título. Ajusta la fuerza mínima en Ritmo de la mezcla.").clicked();
 if manual || sync {
 let ok=if sync{ self.path.on_hits(s,duration,&marks) }else{self.path.apply(s,duration)};
 self.path_note=if ok{"Confirma el estilo para guardar el movimiento"}else{"Separa los puntos y usa dos cuadros o más"}.into();
 }
 ui.small(&self.path_note);
 });
    }
}
