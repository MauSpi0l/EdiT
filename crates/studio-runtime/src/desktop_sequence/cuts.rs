use super::*;
use douno_linear_render::{
    compositor::Ease,
    dissolve::{Align, Kind, Spec, MENU},
    morphing::Morph,
};
#[derive(Default)]
pub struct Cuts {
    key: Option<(String, String, u64)>,
    draft: Spec,
    morph: Option<Morph>,
    search: String,
    preview: Option<studio::preview::Session>,
    requested: Option<(Edit,u64)>,
    approved_frame: Option<(Edit,u64)>,
    image: Option<egui::TextureHandle>,
    scrub: u64,
    error: String,
    playing: bool,
    last_step: Option<std::time::Instant>,
}
impl Cuts {
    pub fn show(&mut self, ui: &mut egui::Ui, v: &View, id: &str, journal: Option<&std::path::Path>) -> Option<Action> {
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
        let k = (id.to_owned(), v.status.document_sha256.clone(), v.status.revision);
        let mut op = None;
        ui.heading("Transición al siguiente clip");
        ui.scope(|ui| {
            if self.key.as_ref() != Some(&k) {
                self.preview=None;self.requested=None;self.approved_frame=None;self.image=None;self.error.clear();self.scrub=0;self.playing=false;self.last_step=None;
                self.key = Some(k);
                let corte = studio::transitions::cuts(&v.document)
                    .ok()
                    .and_then(|m| m.get(id).cloned());
                self.draft = corte.as_ref().map(|c| c.spec).unwrap_or_default();
                self.morph = corte.and_then(|c| c.morph.map(|m| *m));
            }
            let s = &mut self.draft;
            ui.small("Biblioteca LUMA · selecciona para configurar, no para aplicar");
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Buscar transición"));
            egui::ScrollArea::vertical().id_salt("luma-transition-library").max_height(210.).show(ui,|ui|{
                ui.horizontal_wrapped(|ui|{
                    for &(kind,label) in MENU {
                        if !label.to_lowercase().contains(&self.search.to_lowercase()) {continue;}
                        if crate::desktop_luma::transition_tile(ui,kind,label,s.kind==kind){s.kind=kind;}
                    }
                });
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
            if s.kind == Kind::Morphing {
                // Morphing con malla: zona principal editable aquí
                // (feather, peso, easing τ y desplazamiento del
                // punto central); el editor de puntos completo y
                // las zonas extra entran por panel-op morphing con
                // el mismo payload journalado.
                let morph = self.morph.get_or_insert_with(Morph::defecto);
                ui.small("Morphing: malla deformable con correspondencia de puntos; fuera de la zona, disolución declarada");
                if let Some(zona) = morph.zonas.first_mut() {
                    ui.add(egui::Slider::new(&mut zona.feather_milli, 0..=500).text("Feather de la zona /1000"));
                    ui.add(egui::Slider::new(&mut zona.peso_milli, 0..=1000).text("Peso de la zona /1000"));
                    let centro = zona.malla.puntos.len() / 2;
                    if let Some(punto) = zona.malla.puntos.get_mut(centro) {
                        ui.add(egui::Slider::new(&mut punto.b_milli[0], 0..=1000).text("Punto central destino X /1000"));
                        ui.add(egui::Slider::new(&mut punto.b_milli[1], 0..=1000).text("Punto central destino Y /1000"));
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    for nombre in douno_linear_render::morphing::EASINGS_MORPH {
                        ui.selectable_value(&mut morph.easing, nombre.to_string(), nombre);
                    }
                });
                if let Err(e) = morph.validar() {
                    ui.colored_label(Color32::LIGHT_RED, e.to_string());
                }
            }
            let (tail, head) = s.handles();
            ui.small(format!(
                "Extensión de salida +{tail} · entrada −{head} · SDR CPU"
            ));
            let edit=Edit::SetTransition{a:id.into(),b:pair[1].id.clone(),spec:Some(*s),morph:if s.kind==Kind::Morphing{self.morph.clone().map(Box::new)}else{None}};
            if self.requested.as_ref().is_some_and(|(e,_)|e!=&edit){
                if let Some(p)=&self.preview{p.clear();}
                self.requested=None;self.approved_frame=None;self.image=None;self.error.clear();self.playing=false;
            }
            if self.approved_frame.as_ref().is_some_and(|(e,_)|e!=&edit){
                self.approved_frame=None;self.image=None;
            }
            let cut=pair[1].timeline.start.ticks as u64;
            let begin=cut.saturating_sub(head);
            let end=cut.saturating_add(tail).min(v.document.sequence.frames.max(1) as u64);
            self.scrub=self.scrub.clamp(begin,end.saturating_sub(1).max(begin));
            let changed=ui.add(egui::Slider::new(&mut self.scrub,begin..=end.saturating_sub(1).max(begin)).text("Fotograma de prueba")).changed();
            let press=ui.button("Ver transición con mis clips").on_hover_text("Renderiza el borrador real sin guardarlo").clicked();
            let toggle=ui.button(if self.playing{"Pausar muestra"}else{"Reproducir transición"}).on_hover_text("Secuencia de fotogramas reales, sin audio ni promesa de tiempo real").clicked();
            if toggle{self.playing=!self.playing;if self.playing{self.scrub=begin;self.last_step=None;}}
            if changed{self.playing=false;}
            let advance=self.playing&&self.requested.is_none()&&self.last_step.is_none_or(|t|t.elapsed()>=std::time::Duration::from_millis(83));
            if advance&&self.last_step.is_some(){self.scrub=if self.scrub+1>=end{begin}else{self.scrub+1};}
            if press||changed||advance{
                if let Some(j)=journal{
                    if !self.playing{self.image=None;}
                    self.approved_frame=None;self.error.clear();
                    self.last_step=Some(std::time::Instant::now());
                    let p=self.preview.get_or_insert_with(studio::preview::Session::new);
                    match p.request_clip_draft(j.to_path_buf(),v.status.revision,v.status.document_sha256.clone(),self.scrub,&edit,studio::preview::Mode::Fast,false){
                        Ok(())=>{self.requested=Some((edit.clone(),self.scrub));}
                        Err(e)=>{self.requested=None;self.error=e.to_string();}
                    }
                }
            }
            if let Some(p)=&self.preview {
                if let Some(result)=p.take(){
                    let pending=self.requested.take();
                    match (result,pending){
                        (Ok(f),Some((e,at))) if e==edit&&f.frame==at&&f.rgb.len()==f.width*f.height*3=>{
                            self.image=Some(ui.ctx().load_texture("luma-transition-preview",egui::ColorImage::from_rgb([f.width,f.height],&f.rgb),egui::TextureOptions::LINEAR));
                            self.approved_frame=Some((e,at));
                        }
                        (Err(e),_)=>{self.error=e.to_string();self.approved_frame=None;self.playing=false;}
                        _=>{}
                    }
                }
            }
            if self.playing{ui.ctx().request_repaint_after(std::time::Duration::from_millis(83));}
            if self.requested.is_some(){ui.spinner();ui.small("Renderizando el corte real");ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));}
            if let Some(t)=&self.image{let sz=t.size_vec2();ui.image((t.id(),sz*(ui.available_width().min(420.)/sz.x.max(1.))));ui.small("Borrador SDR · todavía no guardado");}
            if !self.error.is_empty(){ui.colored_label(Color32::LIGHT_RED,&self.error);}
            let ready=self.approved_frame.as_ref()==Some(&(edit.clone(),self.scrub))&&self.requested.is_none()&&!self.playing;
            if ui.add_enabled(ready,egui::Button::new("Aprobar y aplicar transición")).clicked(){
                op=Some(Action::Edit{ops:vec![edit]});
            }
            if ui.button("Cancelar borrador").clicked(){
                if let Some(p)=&self.preview{p.clear();}
                self.requested=None;self.approved_frame=None;self.image=None;self.error.clear();self.playing=false;
                self.draft=studio::transitions::cuts(&v.document).ok().and_then(|m|m.get(id).map(|p|p.spec)).unwrap_or_default();
            }
            if studio::transitions::cuts(&v.document).ok().is_some_and(|m|m.contains_key(id))&&ui.button("Retirar transición guardada").clicked(){
                op=Some(Action::Edit{ops:vec![Edit::SetTransition{a:id.into(),b:pair[1].id.clone(),spec:None,morph:None}]});
            }
        });
        op
    }
}
