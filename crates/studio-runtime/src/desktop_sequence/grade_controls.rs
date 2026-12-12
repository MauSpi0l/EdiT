//! Native controls over the canonical LUMA color program. Drafts are revision
//! bound and committed explicitly through the same SetColorProgram transaction.
use super::*;
use douno_linear_render::color_program::{Program,GradeNode,VisualGrade,Region,VisualQualifier};
#[derive(Default)]
pub struct Draft{key:Option<(u64,String,String)>,program:Option<Program>,original:Option<Program>,node:usize}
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
impl Draft{
 pub fn show(&mut self,ui:&mut egui::Ui,v:&View,id:&str,source:&str,frames:u64)->Option<Action>{
  let key=(v.status.revision,v.status.document_sha256.clone(),id.to_owned());
  if self.key.as_ref()!=Some(&key){self.key=Some(key);self.node=0;self.program=v.document.effects.get(&format!("color:{id}")).and_then(|fx|serde_json::from_value::<Edit>(fx.parameters.clone()).ok()).and_then(|op|if let Edit::SetColorProgram{id:owner,source_sha256,program}=op{(owner==id&&source_sha256==source).then_some(program)}else{None});self.original=self.program.clone();}
  let mut action=None;
  ui.collapsing("Color profesional · programa LUMA",|ui|{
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
   let changed=self.program!=self.original;ui.small(if changed{"Borrador sin guardar"}else{"Programa sin cambios"});
   if ui.add_enabled(changed,egui::Button::new("Aplicar corrección")).clicked(){if let Some(p)=&self.program{match p.compile(frames){Ok(c) if c.valid()=>action=Some(Action::Edit{ops:vec![Edit::SetColorProgram{id:id.into(),source_sha256:source.into(),program:p.clone()}]}),Ok(_)=>{ui.label("Programa compilado no válido");},Err(e)=>{ui.label(e.to_string());}}}}
   if ui.add_enabled(changed,egui::Button::new("Descartar borrador")).clicked(){self.program=self.original.clone();}
   ui.small("La aplicación crea una sola transacción del journal. No previsualización por cada movimiento.");
  });action
 }
}
#[test]fn desktop_sequence_grade_controls_neutral_and_hdr_compile(){
 for p in [new_sdr(),new_hdr()]{assert!(p.compile(10).unwrap().valid());}
 let mut p=new_sdr();if let Program::Sdr{nodes,..}=&mut p{if let GradeNode::Visual{grade,..}=&mut nodes[0]{grade.primaries.lift_ppm=[10000,-10000,0];grade.master_curve_ppm=vec![[0,0],[500000,550000],[1000000,1000000]];}}
 assert!(p.compile(10).unwrap().valid());
}
