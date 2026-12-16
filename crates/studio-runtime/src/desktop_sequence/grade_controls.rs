//! Native controls over the canonical LUMA color program. Drafts are revision
//! bound and committed explicitly through the same SetColorProgram transaction.
use super::*;
use douno_linear_render::color_program::{Program,GradeNode,VisualGrade,Region,VisualQualifier};
#[derive(Default)]
pub struct Draft{style:super::color_layers::Swatch,key:Option<(u64,String,String)>,program:Option<Program>,original:Option<Program>,node:usize}
fn new_sdr()->Program{Program::Sdr{nodes:vec![GradeNode::Visual{input:0,grade:Box::default()}],output:1,lut_cube:None}}
fn new_hdr()->Program{Program::HdrAdvanced{exposure_milli_ev:0,exposure_keys:vec![],zone_milli_ev:[0;3],saturation_ppm:1000000,region:None}}
fn curve(ui:&mut egui::Ui,name:&str,p:&mut Vec<[u32;2]>){
 ui.collapsing(name,|ui|{
  if p.is_empty(){if ui.button("Activar curva neutra").clicked(){*p=vec![[0,0],[1000000,1000000]];}return}
  let mut remove=None;for i in 0..p.len(){let lo=if i==0{0}else{p[i-1][0].saturating_add(1)};let hi=if i+1==p.len(){1000000}else{p[i+1][0].saturating_sub(1)};ui.push_id(i,|ui|{ui.horizontal_wrapped(|ui|{if lo<=hi{ui.add(egui::DragValue::new(&mut p[i][0]).range(lo..=hi).prefix("X "));}ui.add(egui::DragValue::new(&mut p[i][1]).range(0..=1000000).prefix("Y "));if p.len()>2&&ui.button("×").clicked(){remove=Some(i);}});});}
  if let Some(i)=remove{p.remove(i);}
  if p.len()<128&&ui.button("Añadir punto en intervalo mayor").clicked(){if let Some((i,pair))=p.windows(2).enumerate().filter(|(_,w)|w[1][0]>w[0][0]+1).max_by_key(|(_,w)|w[1][0]-w[0][0]){let mid=[(pair[0][0]+pair[1][0])/2,(pair[0][1]+pair[1][1])/2];p.insert(i+1,mid);}}
  if ui.button("Quitar curva").clicked(){p.clear();}
 });
}
fn region(ui:&mut egui::Ui,r:&mut Option<Region>){
 let mut active=r.is_some();if ui.checkbox(&mut active,"Región local").changed(){*r=active.then(||Region{center_ppm:[500000;2],size_ppm:[500000;2],feather_ppm:100000,ellipse:true,centers:vec![]});}
 if let Some(r)=r{ui.checkbox(&mut r.ellipse,"Elipse");for (i,label) in ["X","Y"].into_iter().enumerate(){ui.add(egui::Slider::new(&mut r.center_ppm[i],0..=1000000).text(format!("Centro {label} ppm")));ui.add(egui::Slider::new(&mut r.size_ppm[i],1000..=4000000).text(format!("Tamaño {label} ppm")));}ui.add(egui::Slider::new(&mut r.feather_ppm,0..=1000000).text("Suavidad ppm"));ui.small(format!("{} claves de centro conservadas",r.centers.len()));}
}
fn visual(ui:&mut egui::Ui,g:&mut VisualGrade){
 super::wheels::show(ui,&mut g.primaries);
 ui.add(egui::Slider::new(&mut g.exposure_milli_ev,-4000..=4000).text("Exposición mEV"));
 ui.add(egui::Slider::new(&mut g.saturation_ppm,0..=3000000).text("Saturación ppm"));
 ui.add(egui::Slider::new(&mut g.contrast_ppm,400000..=2500000).text("Contraste ppm"));
 ui.add(egui::Slider::new(&mut g.vibrance_ppm,-1000000..=1000000).text("Vibrance ppm"));
 ui.add(egui::Slider::new(&mut g.black_lift_ppm,0..=200000).text("Negros ppm"));
 ui.add(egui::Slider::new(&mut g.shoulder_ppm,0..=1000000).text("Hombro ppm"));
 ui.add(egui::Slider::new(&mut g.warm_protection_ppm,0..=1000000).text("Protección cálidos ppm"));
 ui.collapsing("Primarias RGB · Lift / Gamma / Gain / Offset",|ui|{for(i,c)in ["R","G","B"].into_iter().enumerate(){ui.label(c);ui.add(egui::Slider::new(&mut g.primaries.lift_ppm[i],-250000..=250000).text("Lift"));ui.add(egui::Slider::new(&mut g.primaries.gamma_ppm[i],250000..=4000000).text("Gamma"));ui.add(egui::Slider::new(&mut g.primaries.gain_ppm[i],250000..=4000000).text("Gain"));ui.add(egui::Slider::new(&mut g.primaries.offset_ppm[i],-250000..=250000).text("Offset"));}});
 ui.collapsing("Zonas · siete bandas",|ui|{for(i,v)in g.zones_milli_ev.iter_mut().enumerate(){ui.add(egui::Slider::new(v,-3000..=3000).text(format!("Zona {} mEV",i+1)));}});
 ui.collapsing("Curvas maestras y RGB",|ui|{curve(ui,"Maestra",&mut g.master_curve_ppm);for (i,n) in ["Rojo","Verde","Azul"].into_iter().enumerate(){curve(ui,n,&mut g.channel_curves_ppm[i]);}});
 ui.collapsing("Mezclador matricial RGB",|ui|{for(i,row)in g.matrix_ppm.iter_mut().enumerate(){ui.label(format!("Salida {}",["R","G","B"][i]));for (j,v) in row.iter_mut().enumerate(){ui.add(egui::DragValue::new(v).range(-3000000..=3000000).prefix(format!("{} ",["R","G","B"][j])));}}});
 ui.collapsing("Calificador y región",|ui|{
  let mut on=g.qualifier.is_some();if ui.checkbox(&mut on,"Calificador HSL").changed(){g.qualifier=on.then(||VisualQualifier{hue_deg:None,hue_width_deg:30,min_chroma_ppm:0,luma_min_ppm:0,luma_max_ppm:1000000,feather_ppm:50000,invert:false});}
  if let Some(q)=&mut g.qualifier{let mut hue=q.hue_deg.is_some();if ui.checkbox(&mut hue,"Seleccionar tono").changed(){q.hue_deg=hue.then_some(0);}if let Some(h)=&mut q.hue_deg{ui.add(egui::Slider::new(h,0..=360).text("Tono °"));}ui.add(egui::Slider::new(&mut q.hue_width_deg,1..=180).text("Ancho °"));ui.add(egui::Slider::new(&mut q.min_chroma_ppm,0..=1000000).text("Croma mín"));ui.add(egui::Slider::new(&mut q.luma_min_ppm,0..=q.luma_max_ppm).text("Y mín"));ui.add(egui::Slider::new(&mut q.luma_max_ppm,q.luma_min_ppm..=1000000).text("Y máx"));ui.add(egui::Slider::new(&mut q.feather_ppm,1000..=500000).text("Feather"));ui.checkbox(&mut q.invert,"Invertir calificador");}
  region(ui,&mut g.region);if g.region.is_some(){ui.checkbox(&mut g.invert_region,"Invertir región");}else{g.invert_region=false;}
 });
 ui.add(egui::Slider::new(&mut g.strength_ppm,0..=1000000).text("Intensidad ppm"));
 ui.small("Se conservan claves, LUT, máscaras raster, curvas selectivas y warper existentes que no se editan aquí.");
}
pub(super) fn basics(ui:&mut egui::Ui,g:&mut VisualGrade){
 use super::direct::amount;
 super::wheels::compact(ui,&mut g.primaries);
 ui.horizontal_wrapped(|ui|{
  if ui.small_button("B y N").on_hover_text("Saturación a cero").clicked(){g.saturation_ppm=0;}
  if ui.small_button("+ ½ EV").on_hover_text("Subir medio paso").clicked(){g.exposure_milli_ev=(g.exposure_milli_ev+500).min(4000);}
  if ui.small_button("Contraste +").clicked(){g.contrast_ppm=(g.contrast_ppm+100000).min(2500000);}
 });
 if let Some(n)=amount(ui,"Exposición",g.exposure_milli_ev as f64/1000.,-4.,4.," EV",0.){g.exposure_milli_ev=(n*1000.).round()as i32;}
 if let Some(n)=amount(ui,"Saturación",g.saturation_ppm as f64/10000.,0.,300.," %",100.){g.saturation_ppm=(n*10000.).round()as u32;}
 if let Some(n)=amount(ui,"Contraste",g.contrast_ppm as f64/10000.,40.,250.," %",100.){g.contrast_ppm=(n*10000.).round()as u32;}
}
impl Draft{
 pub(super) fn changed_sdr(&self,id:&str)->Option<&Program>{
  if self.key.as_ref()?.2!=id||self.program==self.original{return None}
  self.program.as_ref().filter(|p|matches!(p,Program::Sdr{..}))
 }
 pub fn show(&mut self,ui:&mut egui::Ui,v:&View,id:&str,source:&str,frames:u64)->Option<Action>{
  let key=(v.status.revision,v.status.document_sha256.clone(),id.to_owned());
  if self.key.as_ref()!=Some(&key){self.key=Some(key);self.node=0;self.style=Default::default();self.program=v.document.effects.get(&format!("color:{id}")).and_then(|fx|serde_json::from_value::<Edit>(fx.parameters.clone()).ok()).and_then(|op|if let Edit::SetColorProgram{id:owner,source_sha256,program}=op{(owner==id&&source_sha256==source).then_some(program)}else{None});self.original=self.program.clone();}
  let mut action=None;
  let unrecoverable=self.program.is_none()&&v.document.effects.contains_key(&format!("color:{id}"));
  if !unrecoverable{
   let mut fresh=new_sdr();
   let draft=self.program.as_mut().unwrap_or(&mut fresh);
   self.style.show(ui,draft,frames,&mut self.node);
   if let Program::Sdr{nodes,..}=draft{
    if let Some(GradeNode::Visual{grade,..})=nodes.get_mut(self.node){
     basics(ui,grade);
    }
   }
   if self.program.is_none()&&fresh!=new_sdr(){self.program=Some(fresh);}
   let changed=self.program!=self.original;
   ui.horizontal_wrapped(|ui|{
    if ui.add_enabled(changed,super::direct::primary("Aplicar color")).clicked(){
     if let Some(p)=&self.program{match p.compile(frames){
      Ok(c) if c.valid()=>action=Some(Action::Edit{ops:vec![Edit::SetColorProgram{id:id.into(),source_sha256:source.into(),program:p.clone()}]}),
      Ok(_)=>{ui.label("Revisa la corrección.");},Err(e)=>{ui.label(e.to_string());}
     }}
    }
    if ui.add_enabled(changed,egui::Button::new("Descartar")).clicked(){self.program=self.original.clone();self.node=0;self.style=Default::default();}
    if changed{ui.small("Borrador");}
   });
  }
  ui.collapsing("Curvas, LUT y HDR",|ui|{
   if self.program.is_none(){if v.document.effects.contains_key(&format!("color:{id}")){ui.label("Programa existente no reconocido; no se reemplaza.");return}
    ui.horizontal_wrapped(|ui|{if ui.button("Iniciar SDR").clicked(){self.program=Some(new_sdr());}if ui.button("Iniciar HDR avanzado").clicked(){self.program=Some(new_hdr());}});
   }
   if let Some(p)=&mut self.program{match p{
    Program::Sdr{nodes,output,lut_cube}=>{
     ui.label(format!("{} nodos · salida {}",nodes.len(),output));
     if !nodes.is_empty(){self.node=self.node.min(nodes.len()-1);egui::ComboBox::from_id_salt("grade-node-native").selected_text(format!("Nodo {}",self.node+1)).show_ui(ui,|ui|{for i in 0..nodes.len(){ui.selectable_value(&mut self.node,i,format!("Nodo {}",i+1));}});match &mut nodes[self.node]{GradeNode::Visual{grade,..}=>visual(ui,grade),GradeNode::Grade{exposure_milli_ev,saturation_ppm,contrast_ppm,strength_ppm,..}=>{ui.add(egui::Slider::new(exposure_milli_ev,-4000..=4000).text("Exposición mEV"));ui.add(egui::Slider::new(saturation_ppm,0..=3000000).text("Saturación ppm"));ui.add(egui::Slider::new(contrast_ppm,400000..=2500000).text("Contraste ppm"));ui.add(egui::Slider::new(strength_ppm,0..=1000000).text("Intensidad ppm"));},GradeNode::Mix{weight_ppm,..}=>{ui.add(egui::Slider::new(weight_ppm,0..=1000000).text("Mezcla ppm"));}}}
     if nodes.len()<32&&ui.button("Añadir corrección neutra a salida").clicked(){nodes.push(GradeNode::Visual{input:*output,grade:Box::default()});*output=nodes.len();self.node=nodes.len()-1;}
     ui.collapsing("LUT .cube inline (≤9³)",|ui|{if let Some(lut)=lut_cube{ui.text_edit_multiline(lut);if ui.button("Retirar LUT").clicked(){*lut_cube=None;}}else if ui.button("Añadir texto .cube").clicked(){*lut_cube=Some(String::new());}});
    }
    Program::Hdr{exposure_milli_ev,region:r,..}=>{ui.small("HDR lineal Rec.2020");ui.add(egui::Slider::new(exposure_milli_ev,-4000..=4000).text("Exposición mEV"));region(ui,r);}
    Program::HdrAdvanced{exposure_milli_ev,zone_milli_ev,saturation_ppm,region:r,..}=>{ui.small("HDR lineal Rec.2020 · no SDR");ui.add(egui::Slider::new(exposure_milli_ev,-4000..=4000).text("Exposición mEV"));for(i,z)in zone_milli_ev.iter_mut().enumerate(){ui.add(egui::Slider::new(z,-2000..=2000).text(["Sombras mEV","Medios mEV","Altas luces mEV"][i]));}ui.add(egui::Slider::new(saturation_ppm,0..=2000000).text("Saturación ppm"));region(ui,r);}
   }}
   ui.small("Aplica el color para guardarlo en el montaje. Ctrl+Z deshace el cambio.");
  });action
 }
}
#[test]fn desktop_sequence_grade_controls_neutral_and_hdr_compile(){
 for p in [new_sdr(),new_hdr()]{assert!(p.compile(10).unwrap().valid());}
 let mut p=new_sdr();if let Program::Sdr{nodes,..}=&mut p{if let GradeNode::Visual{grade,..}=&mut nodes[0]{grade.primaries.lift_ppm=[10000,-10000,0];grade.master_curve_ppm=vec![[0,0],[500000,550000],[1000000,1000000]];}}
 assert!(p.compile(10).unwrap().valid());
}

// Sequence-level CE2 draft. Preserve all unsupported operations, source
// bindings, geometry keys, surfaces and constraints verbatim.
use douno_color::authority::scene::{GradeCoordinates,primary::{Primary,Control,Influence,Axis as PrimaryAxis,WhitePoint,Adaptation}};
use douno_linear_render::scene_program::SceneProgram;
#[derive(Default)]
pub struct SceneDraft{stamp:Option<(u64,String)>,program:Option<SceneProgram>,dirty:bool,invalid:bool,live:bool,last:Option<std::time::Instant>,sent:Option<String>,pending:Option<Option<Edit>>}
impl SceneDraft{
 pub(super) fn viewing(&self)->bool{self.live&&self.dirty}
 pub fn take_preview(&mut self)->Option<Option<Edit>>{self.pending.take()}
 pub fn invalidate_preview(&mut self)->bool{let active=self.sent.take().is_some();self.pending=None;active}
 pub fn show(&mut self,ui:&mut egui::Ui,v:&View)->Option<Action>{
  let key=(v.status.revision,v.status.document_sha256.clone());
  if self.stamp.as_ref()!=Some(&key){self.stamp=Some(key);self.dirty=false;self.invalid=false;self.program=None;self.sent=None;self.pending=None;
   if let Some(raw)=v.document.settings.get("_edit_scene_program_v1"){match serde_json::from_value::<SceneProgram>(raw.clone()){Ok(p)=>self.program=Some(p),Err(_)=>self.invalid=true}}
  }
  let mut result=None;
  ui.collapsing("CE2 · corrección de escena completa",|ui|{
   if self.invalid{ui.label("Programa CE2 no reconocido; edición bloqueada.");return}
   ui.small("Dominio lineal extendido antes de entrega. No se combina con programas de clip SDR/HDR ni Film Finish heredado.");
   let conflict=v.document.effects.values().any(|e|e.domain=="color_program_v1")||v.document.settings.get("_edit_color_adjustments_v1").is_some()||v.document.settings.get("_edit_camera_groups_v1").is_some()||v.document.settings.get("_edit_film_finish_v1").is_some();
   if conflict&&self.program.is_none(){ui.label("Hay correcciones heredadas. Conserva el programa existente; no se elimina automáticamente.");return}
   if self.program.is_none()&&ui.button("Iniciar escena CE2 neutra").clicked(){self.program=Some(SceneProgram::default());self.dirty=true;}
   if let Some(p)=&mut self.program{
    ui.label(format!("{} controles · {} curvas · {} superficies · {} restricciones",p.primaries.controls.len(),p.curves.len(),p.surfaces.len(),p.constraint_layers.len()));
    let mut remove=None;
    for (i,c) in p.primaries.controls.iter_mut().enumerate(){ui.push_id(("ce2-native",i),|ui|{ui.collapsing(format!("Primaria {}",i+1),|ui|{
     self.dirty|=ui.add(egui::Slider::new(&mut c.strength,0.0..=1.0).text("Intensidad")).changed();
     for op in &mut c.operations{match op{
      Primary::Exposure{ev}=>{self.dirty|=ui.add(egui::Slider::new(ev,-8.0..=8.0).text("Exposición EV")).changed();},
      Primary::Contrast{pivot,slope,toe,shoulder,..}=>{for(label,value,range)in [("Pivote",pivot,0.001..=2.0),("Pendiente",slope,0.05..=4.0),("Toe",toe,0.0..=4.0),("Shoulder",shoulder,0.0..=4.0)]{self.dirty|=ui.add(egui::Slider::new(value,range).text(label)).changed();}},
      Primary::Lggo{lift,gamma,gain,offset,..}=>{for (label,values,range)in [("Lift",lift,-0.25..=0.25),("Gamma",gamma,0.25..=4.0),("Gain",gain,0.0..=4.0),("Offset",offset,-0.25..=0.25)]{ui.label(label);for (i,v)in values.iter_mut().enumerate(){self.dirty|=ui.add(egui::Slider::new(v,range.clone()).text(["R","G","B"][i])).changed();}}},
      Primary::WhiteBalance{source:WhitePoint::Temperature{kelvin,tint_duv},..}=>{self.dirty|=ui.add(egui::Slider::new(kelvin,1667.0..=25000.0).text("Temperatura K")).changed();self.dirty|=ui.add(egui::Slider::new(tint_duv,-0.05..=0.05).text("Tint Δuv")).changed();},
      Primary::PerceptualSaturation{factor}=>{self.dirty|=ui.add(egui::Slider::new(factor,0.0..=3.0).text("Saturación perceptual")).changed();},
      _=>{ui.small("Operación existente conservada; editar en LUMA.");}
     }}
     if ui.button("Quitar control").clicked(){remove=Some(i);}
    });});}
    if let Some(i)=remove{p.primaries.controls.remove(i);self.dirty=true;}
    ui.add_enabled_ui(p.primaries.controls.len()<64,|ui|{ui.horizontal_wrapped(|ui|{
     for (label,op) in [
      ("+ Exposición",Primary::Exposure{ev:0.}),
      ("+ LGGO",Primary::Lggo{lift:[0.;3],gamma:[1.;3],gain:[1.;3],offset:[0.;3],coordinates:GradeCoordinates::Linear}),
      ("+ Contraste",Primary::Contrast{pivot:0.18,slope:1.,toe:0.,shoulder:0.,axis:PrimaryAxis::Luminance}),
      ("+ Balance",Primary::WhiteBalance{source:WhitePoint::Temperature{kelvin:6504.,tint_duv:0.},target:WhitePoint::D65,method:Adaptation::Bradford}),
      ("+ Saturación",Primary::PerceptualSaturation{factor:1.})
     ]{if ui.button(label).clicked(){p.primaries.controls.push(Control{influence:Influence::All,strength:if label=="+ Balance"{0.}else{1.},operations:vec![op]});self.dirty=true;}}
    });});
    for (i,c) in p.curves.iter_mut().enumerate(){ui.push_id(("ce2-curve",i),|ui|{ui.collapsing(format!("Curva CE2 {}",i+1),|ui|{if c.keys.is_empty(){self.dirty|=ui.add(egui::Slider::new(&mut c.strength,0.0..=1.0).text("Intensidad")).changed();}else{ui.small("Intensidad animada conservada.");}ui.small(format!("{} puntos · {} claves geométricas",c.curve.points.len(),c.geometry_keys.len()));});});}
   }
   let was_live=self.live;ui.checkbox(&mut self.live,"Previsualización residente CE2");
   if was_live&&!self.live{self.pending=Some(None);self.sent=None;}
   if self.live&&self.dirty{
    if let Some(p)=&self.program{if let Ok(raw)=serde_json::to_value(p){let key=raw.to_string();if self.sent.as_ref()!=Some(&key){
     if self.last.is_none_or(|t|t.elapsed()>=Duration::from_millis(100)){
      self.last=Some(std::time::Instant::now());self.sent=Some(key);self.pending=Some(Some(Edit::SetSceneProgram{program:Some(raw)}));
     }else{ui.ctx().request_repaint_after(Duration::from_millis(100));}
    }}}
   }
   if ui.add_enabled(self.dirty,egui::Button::new("Aplicar escena CE2")).clicked(){if let Some(p)=&self.program{
    match serde_json::to_value(p){Ok(raw)=>{let op=Edit::SetSceneProgram{program:Some(raw)};match commands::apply(&v.document,&[op.clone()]){Ok(_)=>result=Some(Action::Edit{ops:vec![op]}),Err(e)=>{ui.label(e.to_string());}}},Err(e)=>{ui.label(e.to_string());}}
   }}
   if ui.add_enabled(self.dirty,egui::Button::new("Descartar borrador CE2")).clicked(){self.stamp=None;self.pending=Some(None);self.sent=None;}
   ui.small("No se modifica calibración, RAW, curvas animadas, máscaras ni restricciones no editadas. Aplicación explícita; previsualización comparativa avanzada permanece en LUMA.");
  });result
 }
}
#[test]fn desktop_sequence_ce2_native_neutral_primary(){let p=SceneProgram{primaries:douno_color::authority::scene::primary::PrimaryStack{controls:vec![Control{influence:Influence::All,strength:1.,operations:vec![Primary::Exposure{ev:0.}]}]},..Default::default()};assert!(p.prepare(0).is_ok());}
