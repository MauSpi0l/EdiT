use super::*;
use studio::organization as org;
use org::sync::{Method,Report};
#[derive(Default)]
pub(super) struct Panel{
 digest:String,seqs:Vec<String>,subclips:Vec<(String,org::Subclip)>,name:String,sub_name:String,sub_id:String,sub_track:String,
 primary:String,anchor_parent:String,swap_track:String,swap_left:String,swap_right:String,seed:u64,smart:bool,
 angles:Vec<String>,cuts:Vec<org::CameraCut>,cam_start:i64,cam_end:i64,page:usize,page_size:usize,delay:i64,recording:bool,
 sync_ref:String,sync_target:String,search:u32,pub report:Option<Report>,msg:String,pending:Option<(u64,Action,String)>,
}
fn choose(ui:&mut egui::Ui,key:&str,value:&mut String,items:&[String]){
 egui::ComboBox::from_id_salt(key).selected_text(if value.is_empty(){"Selecciona"}else{value.as_str()}).show_ui(ui,|ui| components::menu_acotado(ui, |ui| {for x in items{ui.selectable_value(value,x.clone(),x);}}));
}
impl Panel{
 fn refresh(&mut self,v:&View){
  if self.digest==v.status.document_sha256{return}
  self.digest=v.status.document_sha256.clone();self.seqs=org::sequence_names(&v.document).unwrap_or_default();self.subclips=org::subclips(&v.document).unwrap_or_default().into_iter().collect();
  self.primary=org::primary(&v.document).ok().flatten().unwrap_or_default();self.pending=None;self.report=None;self.recording=false;self.cuts.clear();
  self.angles=v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video&&t.id!="Programa").take(64).map(|t|t.id.clone()).collect();
  self.page=0;self.cam_start=0;self.cam_end=v.document.sequence.frames;
  if ![4,9,16].contains(&self.page_size){self.page_size=4;}if self.search==0{self.search=10;}
 }
 fn capture(&mut self,frame:i64,angle:usize){if let Err(e)=org::record_cut(&mut self.cuts,frame,angle,self.delay,self.cam_start,self.cam_end,self.angles.len()){self.msg=e.to_string();}}
 pub(super) fn capture_header(&mut self,ui:&mut egui::Ui,ctx:&egui::Context,v:&View,frame:u64){
  self.refresh(v);if !self.recording{return}
  ui.menu_button(format!("REC CAM · {} cortes",self.cuts.len()),|ui| components::menu_acotado(ui, |ui| {
   if ui.button("Finalizar captura").clicked(){self.recording=false;}
   if self.page>0&&ui.button("Página anterior").clicked(){self.page-=1;}
   if (self.page+1)*self.page_size<self.angles.len()&&ui.button("Página siguiente").clicked(){self.page+=1;}
   if let Ok(range)=org::camera_page(self.angles.len(),self.page,self.page_size){for idx in range{if ui.button(self.angles[idx].clone()).clicked(){self.capture(frame as i64,idx);}}}
  }));
  if !ctx.wants_keyboard_input(){for (slot,key) in [egui::Key::Num1,egui::Key::Num2,egui::Key::Num3,egui::Key::Num4,egui::Key::Num5,egui::Key::Num6,egui::Key::Num7,egui::Key::Num8,egui::Key::Num9].into_iter().enumerate(){let idx=self.page*self.page_size+slot;if slot<self.page_size&&idx<self.angles.len()&&ctx.input_mut(|i|i.consume_key(egui::Modifiers::NONE,key)){self.capture(frame as i64,idx);}}}
 }
 pub(super) fn show(&mut self,ui:&mut egui::Ui,v:&View,frame:u64,selected:Option<&str>,sync_job:&mut Option<(String,String,Method,u32)>)->Option<Action>{
  self.refresh(v);let doc=&v.document;let seq=&doc.sequence;
  let tracks:Vec<_>=seq.tracks.iter().filter(|t|t.role==Role::Video).map(|t|t.id.clone()).collect();
  let clips:Vec<_>=seq.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).map(|i|i.id.clone()).collect();
  let mut op=None;let mut result=None;
  ui.collapsing("Organización · secuencias y medios",|ui|{
   ui.small(format!("Secuencia activa: {}",seq.id));ui.text_edit_singleline(&mut self.name);
   if ui.button("Duplicar secuencia").clicked(){op=Some(Edit::DuplicateSequence{id:self.name.trim().into()});}
   for id in &self.seqs{if id!=&seq.id&&ui.button(format!("Abrir {id}")).clicked(){op=Some(Edit::ActivateSequence{id:id.clone()});}}
   ui.small("Copia estructura, no archivos. Anidados renderizables aún no admitidos.");
   if let Some(id)=selected{if let Some(i)=seq.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|i|i.id==id){if let Source::Media(asset)=&i.source{
    ui.text_edit_singleline(&mut self.sub_name);
    if ui.button("Guardar selección como subclip").clicked(){op=Some(Edit::CreateSubclip{id:format!("sub-{}",v.status.revision),asset:asset.clone(),name:self.sub_name.clone(),source_in:i.source_range.start.ticks,source_out:i.source_range.end_exclusive.ticks});}
   }}}
   let subids:Vec<_>=self.subclips.iter().map(|(id,_)|id.clone()).collect();choose(ui,"org-subclip",&mut self.sub_id,&subids);
   if let Some((id,s))=self.subclips.iter().find(|(id,_)|id==&self.sub_id){
    ui.small(format!("{} · {}–{} muestras",s.name,s.source_in,s.source_out));choose(ui,"org-subtrack",&mut self.sub_track,&tracks);
    if ui.button("Revisar colocar subclip · sin colisión").clicked(){let plan=(||->Result<Action>{
     let clock=studio::timebase::Clock::new(seq.profile.fps)?;let(asset,a,b)=org::resolve_subclip(doc,id,0,s.source_out-s.source_in)?;
     let x=studio::editorial_tools::resolve(clock,b,frame as i64,studio::editorial_tools::Marks{source_in:Some(a),source_out:Some(b),timeline_in:Some(frame as i64),timeline_out:None})?;
     studio::editorial_tools::placement(doc,format!("sub-use-{}",v.status.revision),asset,self.sub_track.clone(),None,vec![],studio::editorial_tools::Policy::Reject,x)
    })();match plan{Ok(a)=>self.pending=Some((v.status.revision,a,"Colocar rango de origen".into())),Err(e)=>self.msg=e.to_string()}}
    if ui.button("Quitar subclip del bin").clicked(){op=Some(Edit::RemoveSubclip{id:id.clone()});}
    ui.small("Handles posteriores: media padre.");
   }
  });
  ui.collapsing("Swap / Shuffle / Stacking",|ui|{
   choose(ui,"org-swap-track",&mut self.swap_track,&tracks);
   if let Some(t)=seq.tracks.iter().find(|t|t.id==self.swap_track&&t.role==Role::Video){
    let ids:Vec<_>=t.items.iter().map(|i|i.id.clone()).collect();choose(ui,"org-swap-left",&mut self.swap_left,&ids);choose(ui,"org-swap-right",&mut self.swap_right,&ids);
    if let(Some(l),Some(r))=(ids.iter().position(|id|id==&self.swap_left),ids.iter().position(|id|id==&self.swap_right)){let(lo,hi)=(l.min(r),l.max(r));if lo<hi{
     let slice=ids[lo..=hi].to_vec();ui.add(egui::DragValue::new(&mut self.seed).prefix("Semilla "));ui.checkbox(&mut self.smart,"Evitar vecinos y fuentes repetidas");
     if ui.button("Revisar Swap").clicked(){let mut order=slice.clone();order.swap(0,hi-lo);op=Some(Edit::PermuteVideo{track:t.id.clone(),ids:slice.clone(),order});}
     if ui.button("Revisar Shuffle").clicked(){match org::shuffle_order(doc,&t.id,&slice,self.seed,self.smart){Ok(order)=>op=Some(Edit::PermuteVideo{track:t.id.clone(),ids:slice,order}),Err(e)=>self.msg=e.to_string()}}
    }}
   }
   if let Some(id)=selected{if ui.button("Subir a pista superior").clicked(){op=Some(Edit::StackVideo{id:id.into(),new_track:format!("stack-{}",v.status.revision)});}}
  });
  ui.collapsing("Storyline · política magnética",|ui|{
   choose(ui,"org-primary",&mut self.primary,&tracks);if ui.button("Aplicar primaria").clicked(){op=Some(Edit::SetPrimaryStoryline{track:Some(self.primary.clone())});}if ui.button("Desactivar primaria").clicked(){op=Some(Edit::SetPrimaryStoryline{track:None});}
   if let Some(primary)=org::primary(doc).ok().flatten(){ui.small(format!("Primaria: {primary} · Insert por defecto, Ripple al recortar; Alt+arrastre = posición absoluta"));
    if let Ok(items)=org::storyline(doc,&primary){ui.small(format!("{} unidades (huecos virtuales)",items.len()));}
    if let Some(id)=selected{if let Some(i)=seq.tracks.iter().find(|t|t.id==primary).and_then(|t|t.items.iter().find(|i|i.id==id)){if ui.button("Ripple Delete de primaria").clicked(){op=Some(Edit::RippleRange{prefix:format!("mag-{}",v.status.revision),start:i.timeline.start.ticks,end:i.timeline.end_exclusive.ticks,tracks:vec![primary]});}}}
   }
   if let Some(child)=selected{choose(ui,"org-parent",&mut self.anchor_parent,&clips);
    if ui.button("Conectar al padre en posición actual").clicked(){let p=seq.tracks.iter().flat_map(|t|&t.items).find(|i|i.id==self.anchor_parent);let c=seq.tracks.iter().flat_map(|t|&t.items).find(|i|i.id==child);if let(Some(p),Some(c))=(p,c){op=Some(Edit::SetConnection{child:child.into(),parent:Some(p.id.clone()),offset:c.timeline.start.ticks-p.timeline.start.ticks});}}
    if org::connections(doc).ok().is_some_and(|a|a.contains_key(child))&&ui.button("Desconectar clip").clicked(){op=Some(Edit::SetConnection{child:child.into(),parent:None,offset:0});}
   }ui.small("Anclas en pistas existentes; borrado de padre o cortes ambiguos requieren desconectar.");
  });
  ui.collapsing("Multicámara · eventos y sincronización",|ui|{
   ui.small(format!("{} pistas candidatas · requieren alineación · Programa conserva mezcla",self.angles.len()));
   ui.horizontal(|ui|{for n in [4,9,16]{if ui.selectable_value(&mut self.page_size,n,n.to_string()).changed(){self.page=0;}}});
   ui.horizontal(|ui|{if self.page>0&&ui.button("←").clicked(){self.page-=1;}ui.small(format!("Página {}",self.page+1));if(self.page+1)*self.page_size<self.angles.len()&&ui.button("→").clicked(){self.page+=1;}});
   ui.add(egui::DragValue::new(&mut self.cam_start).range(0..=seq.frames-1).prefix("In "));ui.add(egui::DragValue::new(&mut self.cam_end).range(1..=seq.frames).prefix("Out "));ui.add(egui::DragValue::new(&mut self.delay).range(0..=30).prefix("Compensación cuadros "));
   if ui.button(if self.recording{"Detener captura"}else{"Armar captura (teclas 1–9)"}).clicked(){self.recording=!self.recording;}
   if let Ok(range)=org::camera_page(self.angles.len(),self.page,self.page_size){for idx in range{ui.horizontal(|ui|{if ui.button(format!("{} · {}",idx+1,self.angles[idx])).clicked(){self.capture(frame as i64,idx);}if let Some(id)=selected{if ui.small_button("Cambiar toma").clicked(){op=Some(Edit::ChangeCamera{id:id.into(),angle:self.angles[idx].clone()});}}});}}
   ui.small(format!("{} eventos · primer corte en In",self.cuts.len()));
   if ui.button("Limpiar eventos").clicked(){self.cuts.clear();}
   if ui.add_enabled(!self.recording&&!self.cuts.is_empty(),egui::Button::new("Revisar montaje multicámara")).clicked(){op=Some(Edit::CameraCuts{prefix:format!("{}",v.status.revision),start:self.cam_start,end:self.cam_end,angles:self.angles.clone(),cuts:self.cuts.clone()});}
   ui.separator();choose(ui,"sync-reference",&mut self.sync_ref,&clips);choose(ui,"sync-target",&mut self.sync_target,&clips);ui.add(egui::DragValue::new(&mut self.search).range(1..=30).prefix("Búsqueda ± ").suffix(" s"));
   ui.horizontal(|ui|{if ui.button("Analizar onda").clicked(){*sync_job=Some((self.sync_ref.clone(),self.sync_target.clone(),Method::Waveform,self.search));}if ui.button("Leer timecode").clicked(){*sync_job=Some((self.sync_ref.clone(),self.sync_target.clone(),Method::Timecode,self.search));}});
   if let Some(r)=&self.report{if r.reference==self.sync_ref&&r.target==self.sync_target&&r.digest==v.status.document_sha256{ui.small(format!("{} · offset {:?} muestras · deriva {:?} ppm · {} anclas",r.status,r.offset_ticks,r.drift_ppm,r.anchors.len()));if matches!(r.status.as_str(),"constant"|"timecode"){if let Some(n)=r.offset_ticks{if ui.button("Revisar alineación").clicked(){match org::sync::plan(doc,&r.reference,&r.target,n){Ok((f,res,a))=>self.pending=Some((v.status.revision,a,format!("Mover a {f} · residual {res} muestras"))),Err(e)=>self.msg=e.to_string()}}}}else{ui.small("Revisión manual; no se altera velocidad.");}}}
  });
  if let Some(op)=op{self.pending=None;match studio::editorial_tools::validated(doc,op.clone()){Ok(a)=>{self.msg.clear();self.pending=Some((v.status.revision,a,match op{Edit::CameraCuts{cuts,..}=>format!("{} cortes · Programa, audio original",cuts.len()),Edit::DuplicateSequence{id}=>format!("Duplicar a {id}"),Edit::ActivateSequence{id}=>format!("Abrir {id}"),Edit::PermuteVideo{order,..}=>format!("Reordenar {} unidades",order.len()),_=>"Plan validado · confirma para aplicar".into()}));},Err(e)=>self.msg=e.to_string()}}
  if self.pending.as_ref().is_some_and(|(rev,_,_)|*rev!=v.status.revision){self.pending=None;}
  if !self.msg.is_empty(){ui.label(&self.msg);}
  let mut clear=false;if let Some((_,a,msg))=&self.pending{ui.label(msg);ui.horizontal(|ui|{if ui.button("Confirmar organización").clicked(){result=Some(a.clone());clear=true;}if ui.button("Cancelar plan").clicked(){clear=true;}});}
  if clear{self.pending=None;}result
 }
}
