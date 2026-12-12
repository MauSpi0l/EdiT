use super::*;
use studio::editorial_tools::{self as engine,Marks,Policy,Alignment};
use std::collections::BTreeSet;
#[derive(Default)]
pub(super) struct Tools {
    sync:BTreeSet<String>, with_dialogue:Option<String>,
    pending:Option<(String,Action,String)>, error:Option<String>, intent:Option<String>,
    policy:Policy, custom:bool, marks:Marks, source_key:Option<(String,i64,i64)>,
    alignment:Alignment, target_all:bool, targets:Option<BTreeSet<String>>,
}
fn mark(ui:&mut egui::Ui,name:&str,m:&mut Option<i64>,default:i64){
 ui.horizontal(|ui|{let mut on=m.is_some();if ui.checkbox(&mut on,name).changed(){*m=on.then_some(default);}if let Some(n)=m{ui.add(egui::DragValue::new(n).range(0..=i64::MAX));}});
}
impl Tools {
 pub(super) fn cut_targets(&mut self,ui:&mut egui::Ui,v:&View)->Option<&BTreeSet<String>>{
  self.target_all=self.targets.is_none();
  ui.menu_button("Pistas objetivo",|ui|{
   if ui.checkbox(&mut self.target_all,"Todas las pistas de video").changed(){self.targets=if self.target_all{None}else{Some(v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video).map(|t|t.id.clone()).collect())};}
   if let Some(set)=&mut self.targets{
    set.retain(|id|v.document.sequence.tracks.iter().any(|t|t.role==Role::Video&&t.id==*id));
    for t in v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video){let mut on=set.contains(&t.id);if ui.checkbox(&mut on,&t.id).changed(){if on{set.insert(t.id.clone());}else{set.remove(&t.id);}}}
   }
   ui.small("Corte conserva el enlace A/V. No omite grupos bloqueados.");
  });self.targets.as_ref()
 }
 pub(super) fn place(&mut self,ui:&mut egui::Ui,v:&View,source:&str,offset:i64,length:i64,target:&str,at:i64,selected:Option<&str>)->Option<Action>{
  let mut result=None;
  ui.collapsing("Colocación · Insert / Overwrite / Replace",|ui|{
   let seq=&v.document.sequence;
   let Ok(clock)=studio::timebase::Clock::new(seq.profile.fps)else{return};
   let Some(available)=seq.assets.get(source).and_then(|a|a.available_samples)else{ui.label("Fuente sin duración verificada");return};
   let Some(end)=at.checked_add(length)else{return};let Ok(n)=clock.span(at as u64,end as u64)else{return};let Some(out)=offset.checked_add(n as i64)else{return};
   let key=(source.to_owned(),offset,length);
   if self.source_key.as_ref()!=Some(&key){self.source_key=Some(key);self.marks=Marks{source_in:Some(offset),source_out:Some(out),timeline_in:None,timeline_out:None};self.pending=None;self.error=None;}
   ui.small(format!("Origen: {}–{} muestras a 48 kHz · destino {}",offset,out,target));
   ui.checkbox(&mut self.custom,"Marcas de tres puntos");
   if self.custom{
    mark(ui,"Origen In (muestras)",&mut self.marks.source_in,offset);mark(ui,"Origen Out (muestras)",&mut self.marks.source_out,out);
    mark(ui,"Destino In (cuadros)",&mut self.marks.timeline_in,at);mark(ui,"Destino Out (cuadros)",&mut self.marks.timeline_out,end);
    ui.small("Sin destino: cursor. Sin origen: intervalo entero disponible. Cuatro puntos incompatibles no se redondean.");
   }
   let marks=if self.custom{self.marks}else{Marks{source_in:Some(offset),source_out:Some(out),timeline_in:Some(at),timeline_out:None}};
   ui.horizontal_wrapped(|ui|{for(p,n)in [(Policy::Insert,"Insert"),(Policy::Overwrite,"Overwrite"),(Policy::Reject,"Sin colisión")]{ui.selectable_value(&mut self.policy,p,n);}});
   if self.policy==Policy::Insert{ui.small("Sync lock · pistas de video y diálogo adicionales");for t in seq.tracks.iter().filter(|t|matches!(t.role,Role::Video|Role::Dialogue)&&t.id!=target){let mut on=self.sync.contains(&t.id);if ui.checkbox(&mut on,&t.id).changed(){if on{self.sync.insert(t.id.clone());}else{self.sync.remove(&t.id);}}}ui.small("Los grupos A/V permanecen unidos; el audio independiente posterior se desplaza. Se bloquea si un audio independiente cruza el corte o si su compañero de video queda fuera del sync lock.");}
   if seq.assets.get(source).is_some_and(|a|a.audio){
    egui::ComboBox::from_id_salt("place-dialogue").selected_text(self.with_dialogue.as_deref().unwrap_or("Solo imagen")).show_ui(ui,|ui|{ui.selectable_value(&mut self.with_dialogue,None,"Solo imagen");for t in seq.tracks.iter().filter(|t|t.role==Role::Dialogue){ui.selectable_value(&mut self.with_dialogue,Some(t.id.clone()),&t.id);}});
   }else{self.with_dialogue=None;}
   let resolved=engine::resolve(clock,available,at,marks);
   match &resolved{Ok(x)=>{ui.small(format!("Plan: origen {}–{} muestras → destino {}–{} cuadros",x.source_in,x.source_out,x.timeline_in,x.timeline_out));},Err(e)=>{ui.label(e.to_string());if let (Some(a),Some(b),Some(c),Some(d))=(marks.source_in,marks.source_out,marks.timeline_in,marks.timeline_out){if let Some(n)=b.checked_sub(a){if let Ok((p,q))=engine::fit_ratio(clock,n,c,d){ui.small(format!("Fit to Fill requerido: {p}/{q}×. Retiming V2 aún no admitido."));}}}}}
   let sync:Vec<_>=self.sync.iter().filter(|id|id.as_str()!=target&&seq.tracks.iter().any(|t|matches!(t.role,Role::Video|Role::Dialogue)&&t.id==**id)).cloned().collect();
   let replace_id=selected.or_else(||engine::clip_at(&v.document,target,at).map(|i|i.id.as_str()));
   ui.horizontal_wrapped(|ui|{ui.selectable_value(&mut self.alignment,Alignment::Start,"Replace · alinear inicio");ui.selectable_value(&mut self.alignment,Alignment::Reference,"Alinear referencia al cursor");});
   let signature=format!("{:?}",(v.status.revision,&v.status.document_sha256,source,target,at,marks,self.policy,&sync,&self.with_dialogue,replace_id,self.alignment));
   if self.intent.as_ref()!=Some(&signature){self.intent=Some(signature.clone());self.pending=None;self.error=None;}
   let mut planned=None;
   if ui.add_enabled(resolved.is_ok(),egui::Button::new("Revisar colocación")).clicked(){
    planned=Some(resolved.and_then(|x|engine::placement(&v.document,format!("take-{}-{}",v.status.revision,x.timeline_in),source.into(),target.into(),self.with_dialogue.clone(),sync.clone(),self.policy,x)));
   }
   if ui.add_enabled(replace_id.is_some()&&marks.source_in.is_some(),egui::Button::new("Revisar Replace")).clicked(){
    if let (Some(id),Some(mark))=(replace_id,marks.source_in){planned=Some(engine::replacement(&v.document,id,source,mark,at,self.alignment));}
   }
   if let Some(plan)=planned{self.pending=None;self.error=None;match plan{Ok(action)=>{let summary=match &action{Action::Edit{ops}=>match ops.first(){Some(Edit::ReplaceVideo{id,source_start,..})=>format!("Replace · {id} · origen {source_start} muestras · conserva pista y duración"),Some(Edit::Splice{plan})=>format!("{} · {} cuadros desde {} · {}",if plan.sync.is_some(){"Insert"}else{"Overwrite"},plan.frames,plan.at,plan.track),Some(Edit::InsertMedia{start_frame,frames,video_track,..})=>format!("Colocación sin colisión · {frames} cuadros desde {start_frame} · {video_track}"),_=>"Plan validado".into()},_=>"Plan validado".into()};self.pending=Some((signature.clone(),action,summary));},Err(e)=>self.error=Some(e.to_string())}}
   if let Some(e)=&self.error{ui.label(e);}
   let mut cancel=false;if let Some((_,a,msg))=&self.pending{ui.label(msg);ui.horizontal(|ui|{if ui.button("Confirmar montaje").clicked(){result=Some(a.clone());}if ui.button("Cancelar plan").clicked(){cancel=true;}});}
   if result.is_some()||cancel{self.pending=None;self.error=None;}
  });result
 }
}
