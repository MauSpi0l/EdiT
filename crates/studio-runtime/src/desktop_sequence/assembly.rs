use super::*;
use std::collections::{BTreeMap, BTreeSet};
use studio::{
    assistant_edit as engine,
    media_ingestion::{self as media, Kind},
    studio_tools::Cue,
};

#[derive(Default)]
pub(super) struct Desk {
    pub queue: Vec<PathBuf>,
    pub narration:studio::voice::Narration,
    pub synthesize:bool,
    usage_key:String,
    usage:Vec<(String,studio::usage::Usage)>,
    unused_only:bool,
    usage_error:String,
    pub still: u64,
    pub ingest: bool,
    pub listen: Option<(u64, u64)>,
    pub peaks: Vec<f32>,
    pub origin: i64,
    pub history: BTreeMap<String, (Vec<Cue>, i64)>,
    pub selected: BTreeSet<usize>,
    pub search: String,
    pub live: bool,
    pub playing: Option<(u64, u64, std::time::Instant)>,
    db: i32,
    pad: usize,
    min: usize,
    spacing: u64,
    unprotected: bool,
    pub plan: Option<Edit>,
    snapshot: Vec<(i64, i64)>,
    msg: String,
    skip: BTreeSet<i64>,
    filter: String,
    asset: String,
    track: String,
    offset: i64,
    length: i64,
    tools: tools::Tools,
}
impl Desk {
    pub fn invalidate(&mut self) {
        self.plan = None;
        self.selected.clear();
        self.peaks.clear();
        self.skip.clear();
        self.msg.clear();
        self.playing = None;
        self.live = false;
    }
    pub fn media(&mut self, ui: &mut egui::Ui, v: &View, frame: u64, selected:Option<&str>) -> Option<Action> {
        let mut action = None;
        ui.collapsing(
            format!("Bandeja de medios · {} por importar", self.queue.len()),
            |ui| {
                ui.collapsing("Narración local",|ui|{
                   use studio::voice::Voice;
                   ui.text_edit_multiline(&mut self.narration.text);
                   ui.horizontal_wrapped(|ui|{
                   if cfg!(windows){ui.selectable_value(&mut self.narration.voice,Voice::Windows,"Voz del sistema");}
                   for (voice,name) in [(Voice::Slt,"SLT"),(Voice::Kal,"Kal"),(Voice::Awb,"AWB")]{ui.selectable_value(&mut self.narration.voice,voice,name);}
                   });
                   ui.small("SLT, Kal y AWB requieren FFmpeg con Flite y leen en inglés. Se conservan el texto y la voz junto al audio.");
                   ui.add(egui::Slider::new(&mut self.narration.speed,85..=115).text("Velocidad %"));
                   if ui.add_enabled(!self.narration.text.trim().is_empty(),egui::Button::new("Generar e importar voz")).clicked(){self.synthesize=true;}
                });
                ui.small("Arrastra video, audio o fotos al montaje. Conserva los originales.");
                ui.collapsing("Uso de originales en el proyecto",|ui|{
                    if self.usage_key!=v.status.document_sha256 {
                        self.usage_key.clone_from(&v.status.document_sha256);
                        self.usage.clear();self.usage_error.clear();
                        match studio::usage::index(&v.document,0){
                            Ok(index)=>self.usage=index.into_iter().collect(),
                            Err(e)=>self.usage_error=e.to_string(),
                        }
                        self.usage.sort_by_key(|(_,u)|!u.unused());
                    }
                    if !self.usage_error.is_empty(){ui.label(&self.usage_error);return;}
                    let unused=self.usage.partition_point(|(_,u)|u.unused());
                    ui.checkbox(&mut self.unused_only,format!("Sólo sin usar · {unused} de {}",self.usage.len()));
                    let n=if self.unused_only{unused}else{self.usage.len()};
                    egui::ScrollArea::vertical().max_height(180.).show_rows(ui,22.,n,|ui,range|{
                        for (id,u) in &self.usage[range]{
                            let name=std::path::Path::new(&u.path).file_name().unwrap_or_default().to_string_lossy();
                            ui.add(egui::Label::new(format!("{} sec. · {} subclips · {name}",u.sequences.len(),u.subclips.len())).truncate())
                             .on_hover_text(format!("{}\n{}\n{}\n{} intervalos de fuente",u.path,id,u.sequences.iter().cloned().collect::<Vec<_>>().join(", "),u.intervals.len()));
                        }
                    });
                });
                if !self.queue.is_empty() {
                    if self.still == 0 {
                        self.still = 90
                    }
                    ui.add(
                        egui::DragValue::new(&mut self.still)
                            .range(1..=1800)
                            .prefix("Fotos · cuadros a 30 fps "),
                    );
                    self.queue.retain(|p| {
                        ui.horizontal(|ui| {
                            let keep = !ui.small_button("×").clicked();
                            ui.label(p.file_name().unwrap_or_default().to_string_lossy());
                            keep
                        })
                        .inner
                    });
                    if ui.button("Importar lote").clicked() {
                        self.ingest = true
                    }
                    if ui.button("Vaciar bandeja").clicked() {
                        self.queue.clear();
                        self.ingest = false
                    }
                }
                let Ok(items) = media::list(&v.document) else {
                    ui.label("No se pudo leer la bandeja");
                    return;
                };
                if items.is_empty() {
                    return;
                }
                ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Buscar medio"));
                for (key, m) in &items {
                    let name = std::path::Path::new(&m.source_path)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy();
                    if !name.to_lowercase().contains(&self.filter.to_lowercase()) {
                        continue;
                    }
                    let kind = match m.kind {
                        Kind::Video => "Video",
                        Kind::Image => "Foto",
                        Kind::Audio if std::path::Path::new(&m.source_path).parent().and_then(|p|p.file_name()).is_some_and(|s|s=="generated-voice") => "Voz generada",
                        Kind::Audio => "Audio",
                    };
                    if ui
                        .push_id(key, |ui| {
                            ui.selectable_label(self.asset == *key, format!("{kind} · {name}"))
                        })
                        .inner
                        .clicked()
                    {
                        self.asset = key.clone();
                        self.track.clear();
                        self.offset = 0;
                        self.length = m.frames as i64;
                        self.tools = Default::default()
                    }
                }
                if let Some(m) = items.get(&self.asset) {
                    let audio = m.kind == Kind::Audio;
                    let seq = &v.document.sequence;
                    let available = seq.assets[&self.asset]
                        .available_samples
                        .unwrap_or_default() as u64;
                    let rate = seq.profile.fps;
                    let frames =
                        (available * u64::from(rate.num) / (48000 * u64::from(rate.den))) as i64;
                    if frames == 0 {
                        return;
                    }
                    self.offset = self.offset.clamp(0, frames - 1);
                    ui.add(
                        egui::DragValue::new(&mut self.offset)
                            .range(0..=frames - 1)
                            .prefix("Entrada "),
                    );
                    self.length = self.length.clamp(1, frames - self.offset);
                    ui.add(
                        egui::DragValue::new(&mut self.length)
                            .range(1..=frames - self.offset)
                            .prefix("Duración "),
                    );
                    let Ok(clock) = studio::timebase::Clock::new(rate) else {
                        return;
                    };
                    let Ok(offset) = clock.boundary(self.offset as u64) else {
                        return;
                    };
                    for t in seq
                        .tracks
                        .iter()
                        .filter(|t| t.role == if audio { Role::Dialogue } else { Role::Video })
                    {
                        ui.radio_value(
                            &mut self.track,
                            t.id.clone(),
                            format!("Destino · {}", t.id),
                        );
                    }
                    if self.track.is_empty() {
                        return;
                    }
                    if audio {
                        if ui.button("Añadir audio en cursor").clicked() {
                            action = Some(Action::Edit {
                                ops: vec![Edit::InsertAudio {
                                    id: format!("sound-{}", v.status.revision),
                                    asset: self.asset.clone(),
                                    track: self.track.clone(),
                                    start_frame: frame as i64,
                                    frames: self.length,
                                    source_start: offset as i64,
                                }],
                            })
                        }
                    } else {
                        action = self.tools.place(
                            ui,
                            v,
                            &self.asset,
                            offset as i64,
                            self.length,
                            &self.track,
                            frame as i64,
                            selected,
                        )
                    }
                }
            },
        );
        action
    }
    fn prepare(
        &mut self,
        v: &View,
        cues: &[Cue],
        shift: i64,
        cuts: Vec<i64>,
        remove: Vec<[i64; 2]>,
    ) {
        self.plan = None;
        let n = cuts.len() + remove.len();
        if n == 0 || n > 32 {
            self.msg = "Selecciona de 1 a 32 intervalos o golpes".into();
            return;
        }
        let op = Edit::Assembly {
            prefix: format!("rough-{}", v.status.revision),
            cuts,
            remove: remove.clone(),
        };
        match engine::remap(cues, shift, &remove)
            .and_then(|_| commands::apply(&v.document, std::slice::from_ref(&op)))
        {
            Ok(d) => {
                self.msg=format!("{n} cambios en todas las pistas de imagen y diálogo vinculado · {} → {} cuadros",v.document.sequence.frames,d.sequence.frames);
                self.snapshot = cues
                    .iter()
                    .map(|c| (c.start + shift, c.end + shift))
                    .collect();
                self.plan = Some(op)
            }
            Err(e) => self.msg = format!("No se aplicará el lote · {e}"),
        }
    }
}
impl inspector::Panel {
    pub fn assemble(&mut self, ui: &mut egui::Ui, v: &View) -> Option<Action> {
        let mut action = None;
        let d = &mut self.desk;
        let fps = v.document.sequence.profile.fps;
        let rate = f64::from(fps.num) / f64::from(fps.den);
        if d.min == 0 {
            d.min = (rate * 0.5).ceil() as usize;
            d.db = -42;
            d.pad = 3
        }
        if d.spacing == 0 {
            d.spacing = 12
        }
        let initial = (d.db, d.min, d.pad, d.spacing, d.unprotected);
        let cues = &self.cues;
        let shift = self.shift;
        if d.plan.is_some()
            && !d
                .snapshot
                .iter()
                .copied()
                .eq(cues.iter().map(|c| (c.start + shift, c.end + shift)))
        {
            d.plan = None;
            d.msg = "Cambió la transcripción. Revisa de nuevo el lote".into()
        }
        ui.collapsing("Montaje por voz y ritmo",|ui|{
 if !cues.is_empty(){
 ui.small("Selecciona frases en Subtítulos. El recorte afecta a todas las pistas de video.");
 if ui.button(format!("Revisar eliminación de {} frases",d.selected.len())).clicked(){
 let ranges=d.selected.iter().filter_map(|&i|cues.get(i)).map(|c|[c.start+shift,c.end+shift]).collect();
 d.prepare(v,cues,shift,vec![],ranges)
 }
 if ui.button("Quitar selección").clicked(){d.selected.clear();d.plan=None}
 }
 if !d.peaks.is_empty(){

 ui.label("Pausas de la mezcla analizada");
 ui.add(egui::Slider::new(&mut d.db,-70..=-20).text("Nivel dBFS"));
 ui.add(egui::Slider::new(&mut d.min,2..=180).text("Mínimo en cuadros"));
 ui.add(egui::Slider::new(&mut d.pad,0..=24).text("Margen"));
 let ranges=engine::quiet(&d.peaks,d.origin,d.db,d.min,d.pad).into_iter().filter(|&[a,b]|!engine::protected(cues,shift,a,b)).collect::<Vec<_>>();
 if let Some(at)=d.draw_levels(ui,&ranges){self.jump=Some(at)}
 ui.small(format!("{} pausas fuera de las frases · rojo para recortar · pulsa para ir",ranges.len()));
 egui::ScrollArea::vertical().id_salt("silences").max_height(120.).show(ui,|ui|{
 for &[a,b] in &ranges{ui.horizontal(|ui|{
 let mut keep=!d.skip.contains(&a);
 if ui.checkbox(&mut keep,format!("{a}–{b}")).changed(){d.plan=None;d.msg.clear();if keep{d.skip.remove(&a);}else{d.skip.insert(a);}}
 if ui.small_button("Ir").clicked(){self.jump=Some(a as u64)}
 if ui.small_button("Oír").clicked(){d.listen=Some(((a-10).max(0) as u64,(b+10).min(v.document.sequence.frames) as u64))}
 });}
 });
 if ui.button("Revisar recorte de pausas").clicked(){d.prepare(v,cues,shift,vec![],ranges.into_iter().filter(|p|!d.skip.contains(&p[0])).collect())}
 }
 if !self.hits.is_empty(){

 ui.add(egui::Slider::new(&mut d.spacing,1..=180).text("Separación en cuadros"));
 if cues.is_empty(){ui.small("Sin transcripción no se puede proteger el diálogo.");}
 ui.checkbox(&mut d.unprotected,"Permitir cortes dentro del diálogo");
 if ui.add_enabled(!cues.is_empty()||d.unprotected,egui::Button::new("Revisar cortes al ritmo")).clicked(){
 let mut cuts=vec![];
 for &(mark,score) in &self.hits{
 let a=mark as i64;
 if score<self.threshold||(!d.unprotected&&engine::protected(cues,shift,a-2,a+2))||cuts.last().is_some_and(|&prev|a-prev<d.spacing as i64)||studio::editorial::cut_all(&v.document,a,v.status.revision).is_empty(){continue}
 cuts.push(a);
 }
 d.prepare(v,cues,shift,cuts,vec![])
 }
 }
 if initial!=(d.db,d.min,d.pad,d.spacing,d.unprotected){d.plan=None;d.msg.clear()}
 ui.label(&d.msg);
 if let Some(Edit::Assembly{cuts,remove,..})=&d.plan{
 let points=cuts.iter().map(|&x|(x,x)).chain(remove.iter().map(|&[a,b]|(a,b)));
 ui.horizontal_wrapped(|ui|{for (a,b) in points{if ui.small_button(if a==b{a.to_string()}else{format!("{a}–{b}")}).clicked(){self.jump=Some(a as u64)}}});
 if ui.button("Confirmar este lote").clicked(){action=Some(Action::Edit{ops:vec![d.plan.take().unwrap()]})}
 if ui.button("Descartar propuesta").clicked(){d.plan=None;d.msg.clear()}
 }
 });
        action
    }
}
impl Desk {
    pub fn reset_pauses(&mut self) {
        self.skip.clear();
        self.plan = None;
        self.msg.clear()
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Preferences {
    cut: usize,
    language: usize,
    quick: bool,
    threshold: f64,
    spacing: u64,
    db: i32,
    pad: usize,
    min: usize,
}
fn settings_path() -> Result<PathBuf> {
    let root = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .ok_or("Sin carpeta de preferencias")?;
    if !root.is_absolute() {
        return Err("Carpeta de preferencias inválida".into());
    }
    Ok(root.join("BY-MAUCHRYS").join("editor-v1.json"))
}
impl inspector::Panel {
    pub fn load_preferences(&mut self) {
        let Ok(p) = settings_path() else { return };
        if !p.is_file() || p.metadata().map_or(true, |m| m.len() > 4096) {
            return;
        }
        if let Ok(raw) = std::fs::read(p) {
            if let Ok(p) = serde_json::from_slice::<Preferences>(&raw) {
                self.restore(p)
            }
        }
    }
    fn restore(&mut self, p: Preferences) {
        self.cut = p.cut.min(3);
        self.language = p.language.min(2);
        self.quick = p.quick;
        self.threshold = p.threshold.clamp(2., 1e6);
        self.desk.spacing = p.spacing.clamp(1, 180);
        self.desk.db = p.db.clamp(-70, -20);
        self.desk.pad = p.pad.min(24);
        self.desk.min = p.min.clamp(2, 180);
    }
    pub fn save_preferences(&self) -> Result<()> {
        use std::io::Write;
        let p = settings_path()?;
        std::fs::create_dir_all(p.parent().unwrap())?;
        let tmp = p.with_extension(format!("{}.tmp", std::process::id()));
        let settings = Preferences {
            cut: self.cut,
            language: self.language,
            quick: self.quick,
            threshold: self.threshold.max(2.),
            spacing: if self.desk.spacing == 0 {
                12
            } else {
                self.desk.spacing
            },
            db: if self.desk.min == 0 {
                -42
            } else {
                self.desk.db
            },
            pad: if self.desk.min == 0 { 3 } else { self.desk.pad },
            min: if self.desk.min == 0 {
                15
            } else {
                self.desk.min
            },
        };
        let bytes = serde_json::to_vec(&settings)?;
        let mut file = std::fs::File::create_new(&tmp)?;
        let result = (|| -> std::io::Result<()> {
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&tmp, p)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(tmp);
        }
        Ok(result?)
    }
}
pub fn preset(style: &mut kt::Style, index: usize, duration: u64) {
    let mut a = kt::Animator {
        unit: kt::Unit::Title,
        duration: duration.saturating_sub(1).clamp(1, 16) as u16,
        stagger: 0,
        ..Default::default()
    };
    match index {
        0 => {
            a.offset = [0, 0];
            a.scale = 650;
        }
        1 => {
            a.offset = [-320, 0];
            a.ease = kt::Ease::CubicInOut;
        }
        2 => {
            a.offset = [0, 0];
            a.rotation = -24000;
            a.scale = 1280;
        }
        _ => {
            a.unit = kt::Unit::Word;
            a.offset = [0, 65];
            a.stagger = if duration >= 30 { 2 } else { 0 };
            a.duration = a.duration.min(9);
        }
    }
    style.animators = vec![a];
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn e38_presets_and_preferences() {
        let mut p = inspector::Panel::default();
        p.restore(Preferences {
            cut: 90,
            language: 98,
            quick: true,
            threshold: -2.,
            spacing: 400,
            db: 1,
            pad: 100,
            min: 0,
        });
        assert_eq!(p.cut_key(), egui::Key::D);
        assert_eq!(p.language, 2);
        assert_eq!(p.desk.db, -20);
        let mut style = kt::Style::default();
        style.put_position_key(1, [0, 4], false);
        for i in 0..4 {
            preset(&mut style, i, 36);
            assert!(style.valid());
            assert_eq!(style.position_keys.len(), 1);
            assert_eq!(style.animators.len(), 1)
        }
    }
}
impl Desk {
    fn draw_levels(&self, ui: &mut egui::Ui, ranges: &[[i64; 2]]) -> Option<u64> {
        let (rect, res) = ui.allocate_exact_size(
            Vec2::new(ui.available_width().max(40.), 68.),
            egui::Sense::click_and_drag(),
        );
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 4., Color32::from_rgb(16, 20, 30));
        let count = self.peaks.len();
        let x = |i: usize| rect.left() + rect.width() * i as f32 / count as f32;
        for &[a, b] in ranges {
            if !self.skip.contains(&a) {
                p.rect_filled(
                    Rect::from_min_max(
                        egui::pos2(x((a - self.origin) as usize), rect.top()),
                        egui::pos2(x((b - self.origin) as usize), rect.bottom()),
                    ),
                    0.,
                    Color32::from_rgb(104, 50, 45),
                );
            }
        }
        let step = count.div_ceil(rect.width().ceil() as usize).max(1);
        for (i, chunk) in self.peaks.chunks(step).enumerate() {
            let level = chunk.iter().copied().fold(0f32, f32::max);
            let height = (1. + 20. * level.max(0.0001).log10() / 80.).clamp(0., 1.) * 32.;
            let x = x(i * step);
            p.line_segment(
                [
                    egui::pos2(x, rect.center().y - height),
                    egui::pos2(x, rect.center().y + height),
                ],
                Stroke::new(1.6, Color32::LIGHT_BLUE),
            );
        }
        let y = rect.center().y - (1. + self.db as f32 / 80.) * 32.;
        p.line_segment(
            [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
            Stroke::new(1., Color32::GOLD),
        );
        if res.clicked() || res.dragged() {
            let pt = res.interact_pointer_pos()?;
            Some(
                self.origin as u64
                    + (((pt.x - rect.left()) / rect.width() * count as f32) as usize).min(count - 1)
                        as u64,
            )
        } else {
            None
        }
    }
}
