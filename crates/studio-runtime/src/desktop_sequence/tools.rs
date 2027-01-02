use super::*;
use studio::editorial_tools::{self as engine,Marks,Policy,Alignment};
use std::collections::BTreeSet;
#[derive(Default)]
pub(super) struct Tools {
    sync:BTreeSet<String>, with_dialogue:Option<String>,
    pending:Option<(String,Action,String)>, error:Option<String>, intent:Option<String>,
    policy:Policy, custom:bool, marks:Marks, source_key:Option<(String,i64,i64,String,bool)>,
    alignment:Alignment, target_all:bool, targets:Option<BTreeSet<String>>,
    advanced:Advanced,
}
fn mark(ui:&mut egui::Ui,name:&str,m:&mut Option<i64>,default:i64){
 ui.horizontal(|ui|{let mut on=m.is_some();if ui.checkbox(&mut on,name).changed(){*m=on.then_some(default);}if let Some(n)=m{ui.add(egui::DragValue::new(n).range(0..=i64::MAX));}});
}
impl Tools {
 /// Pistas objetivo del corte, sin pintar: la barra decide dónde
 /// va el menú y el corte lee el estado en su grupo.
 pub(super) fn cut_targets(&mut self)->Option<&BTreeSet<String>>{
  self.target_all=self.targets.is_none();
  self.targets.as_ref()
 }
 pub(super) fn cut_targets_menu(&mut self,ui:&mut egui::Ui,v:&View){
  self.target_all=self.targets.is_none();
  components::menu_texto(ui,"Pistas",28.,|ui|{
   if ui.checkbox(&mut self.target_all,"Todas las pistas de video").changed(){self.targets=if self.target_all{None}else{Some(v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video).map(|t|t.id.clone()).collect())};}
   if let Some(set)=&mut self.targets{
    set.retain(|id|v.document.sequence.tracks.iter().any(|t|t.role==Role::Video&&t.id==*id));
    for t in v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video){let mut on=set.contains(&t.id);if ui.checkbox(&mut on,&t.id).changed(){if on{set.insert(t.id.clone());}else{set.remove(&t.id);}}}
   }
   ui.small("Corte conserva el enlace A/V. No omite grupos bloqueados.");
  });
 }
 pub(super) fn place(&mut self,ui:&mut egui::Ui,v:&View,source:&str,offset:i64,length:i64,target:&str,at:i64,selected:Option<&str>)->Option<Action>{
  let mut result=None;
  ui.collapsing("Insertar o sustituir",|ui|{
   let seq=&v.document.sequence;
   let Ok(clock)=studio::timebase::Clock::new(seq.profile.fps)else{return};
   let Some(available)=seq.assets.get(source).and_then(|a|a.available_samples)else{ui.label("Fuente sin duración verificada");return};
   let Some(end)=at.checked_add(length)else{return};let Ok(n)=clock.span(at as u64,end as u64)else{return};let Some(out)=offset.checked_add(n as i64)else{return};
   let magnetic=studio::organization::primary(&v.document).ok().flatten().as_deref()==Some(target);let key=(source.to_owned(),offset,length,target.to_owned(),magnetic);
   if self.source_key.as_ref()!=Some(&key){self.source_key=Some(key);if magnetic{self.policy=Policy::Insert;}self.marks=Marks{source_in:Some(offset),source_out:Some(out),timeline_in:None,timeline_out:None};self.pending=None;self.error=None;}
   ui.small(format!("Origen: {}–{} muestras a 48 kHz · destino {}",offset,out,target));
   ui.checkbox(&mut self.custom,"Marcas de tres o cuatro puntos");
   if self.custom{
    mark(ui,"Origen In (muestras)",&mut self.marks.source_in,offset);mark(ui,"Origen Out (muestras)",&mut self.marks.source_out,out);
    mark(ui,"Destino In (cuadros)",&mut self.marks.timeline_in,at);mark(ui,"Destino Out (cuadros)",&mut self.marks.timeline_out,end);
    ui.small("Sin destino: cursor. Sin origen: intervalo entero disponible. Cuatro puntos incompatibles no se redondean.");
   }
   let marks=if self.custom{self.marks}else{Marks{source_in:Some(offset),source_out:Some(out),timeline_in:Some(at),timeline_out:None}};
   ui.horizontal_wrapped(|ui|{for(p,n)in [(Policy::Insert,"Insert"),(Policy::Overwrite,"Overwrite"),(Policy::Reject,"Sin colisión")]{ui.selectable_value(&mut self.policy,p,n);}});
   if self.policy==Policy::Insert{ui.small("Sync lock · pistas de video y diálogo adicionales");for t in seq.tracks.iter().filter(|t|matches!(t.role,Role::Video|Role::Dialogue)&&t.id!=target){let mut on=self.sync.contains(&t.id);if ui.checkbox(&mut on,&t.id).changed(){if on{self.sync.insert(t.id.clone());}else{self.sync.remove(&t.id);}}}ui.small("Los grupos A/V permanecen unidos; el audio independiente posterior se desplaza. Se bloquea si un audio independiente cruza el corte o si su compañero de video queda fuera del sync lock.");}
   if seq.assets.get(source).is_some_and(|a|a.audio){
    egui::ComboBox::from_id_salt("place-dialogue").selected_text(self.with_dialogue.as_deref().unwrap_or("Solo imagen")).show_ui(ui,|ui| components::menu_acotado(ui, |ui| {ui.selectable_value(&mut self.with_dialogue,None,"Solo imagen");for t in seq.tracks.iter().filter(|t|t.role==Role::Dialogue){ui.selectable_value(&mut self.with_dialogue,Some(t.id.clone()),&t.id);}}));
   }else{self.with_dialogue=None;}
   let resolved=engine::resolve(clock,available,at,marks);
   match &resolved{Ok(x)=>{ui.small(format!("Plan: origen {}–{} muestras → destino {}–{} cuadros",x.source_in,x.source_out,x.timeline_in,x.timeline_out));},Err(e)=>{ui.label(e.to_string());if let (Some(a),Some(b),Some(c),Some(d))=(marks.source_in,marks.source_out,marks.timeline_in,marks.timeline_out){if let Some(n)=b.checked_sub(a){if let Ok((p,q))=engine::fit_ratio(clock,n,c,d){ui.small(format!("Fit to Fill · {p}/{q}×"));}}}}}
   let sync:Vec<_>=self.sync.iter().filter(|id|id.as_str()!=target&&seq.tracks.iter().any(|t|matches!(t.role,Role::Video|Role::Dialogue)&&t.id==**id)).cloned().collect();
   let replace_id=selected.or_else(||engine::clip_at(&v.document,target,at).map(|i|i.id.as_str()));
   ui.horizontal_wrapped(|ui|{ui.selectable_value(&mut self.alignment,Alignment::Start,"Replace · alinear inicio");ui.selectable_value(&mut self.alignment,Alignment::Reference,"Alinear referencia al cursor");});
   let signature=format!("{:?}",(v.status.revision,&v.status.document_sha256,source,target,at,marks,self.policy,&sync,&self.with_dialogue,replace_id,self.alignment));
   if self.intent.as_ref()!=Some(&signature){self.intent=Some(signature.clone());self.pending=None;self.error=None;}
   let mut planned=None;
   if let (Some(si),Some(so),Some(ti),Some(to))=(marks.source_in,marks.source_out,marks.timeline_in,marks.timeline_out){
    if so>si && si>=0 && so<=available && ti>=0 && to>ti && engine::fit_ratio(clock,so-si,ti,to).is_ok() && resolved.is_err(){
     ui.small("Fit to Fill · solo imagen, sin colisión. Crea un corte por cuadro (máx. 64), sin interpolación. Para cámara lenta deja un cuadro de margen al final del medio.");
     if ui.add_enabled(self.policy==Policy::Reject && self.with_dialogue.is_none() && !magnetic && to-ti<=64,egui::Button::new("Revisar Fit to Fill")).on_disabled_hover_text("Elige Solo imagen y Sin colisión en una pista no magnética, hasta 64 cuadros.").clicked(){
      planned=Some(engine::fit_picture(&v.document,&format!("fit-{}-{ti}",v.status.revision),source,target,marks));
     }
    }
   }
   if ui.add_enabled(resolved.is_ok(),egui::Button::new("Revisar colocación")).clicked(){
    planned=Some(resolved.and_then(|x|engine::placement(&v.document,format!("take-{}-{}",v.status.revision,x.timeline_in),source.into(),target.into(),self.with_dialogue.clone(),sync.clone(),self.policy,x)));
   }
   if ui.add_enabled(replace_id.is_some()&&marks.source_in.is_some(),egui::Button::new("Revisar Replace")).clicked(){
    if let (Some(id),Some(mark))=(replace_id,marks.source_in){planned=Some(engine::replacement(&v.document,id,source,mark,at,self.alignment));}
   }
   if let Some(plan)=planned{self.pending=None;self.error=None;match plan{Ok(action)=>{let summary=match &action{Action::Edit{ops} if ops.len()>1=>format!("Fit to Fill · {} cortes de imagen en {} · una operación de deshacer",ops.len(),target),Action::Edit{ops}=>match ops.first(){Some(Edit::ReplaceVideo{id,source_start,..})=>format!("Replace · {id} · origen {source_start} muestras · conserva pista y duración"),Some(Edit::Splice{plan})=>format!("{} · {} cuadros desde {} · {}",if plan.sync.is_some(){"Insert"}else{"Overwrite"},plan.frames,plan.at,plan.track),Some(Edit::InsertMedia{start_frame,frames,video_track,..})=>format!("Colocación sin colisión · {frames} cuadros desde {start_frame} · {video_track}"),_=>"Plan validado".into()},_=>"Plan validado".into()};self.pending=Some((signature.clone(),action,summary));},Err(e)=>self.error=Some(e.to_string())}}
   if let Some(e)=&self.error{ui.label(e);}
   let mut cancel=false;if let Some((_,a,msg))=&self.pending{ui.label(msg);ui.horizontal(|ui|{if ui.button("Confirmar montaje").clicked(){result=Some(a.clone());}if ui.button("Cancelar plan").clicked(){cancel=true;}});}
   if result.is_some()||cancel{self.pending=None;self.error=None;}
  });result
 }
}

use engine::{TrimKind,NumericMode,EditPoint};
#[derive(Default)]
struct Advanced{
 track:String,edge:Option<EditPoint>,trim:TrimKind,numeric:String,mode:NumericMode,
 range_in:i64,range_out:i64,global:bool,gap_only:bool,ignore_bed:bool,
 all_select:bool,selection:BTreeSet<String>,selection_digest:String,move_delta:i64,
 move_policy:Policy,move_at:i64,move_track:String,
 pending:Option<(String,Action,String)>,intent:String,msg:String,
}
impl Tools{
 pub(super) fn ids(&self,primary:Option<&str>)->BTreeSet<String>{
    let mut set=self.advanced.selection.clone();
    if set.is_empty(){if let Some(id)=primary{set.insert(id.into());}}
    set
 }
 pub(super) fn toggle(&mut self,v:&View,primary:Option<&str>,id:String)->Option<String>{
    let mut set=self.ids(primary);
    let next=if set.remove(&id){set.iter().next().cloned()}else{set.insert(id.clone());Some(id)};
    self.advanced.selection=set;
    self.advanced.selection_digest.clone_from(&v.status.document_sha256);
    self.advanced.pending=None;
    next
 }
 pub(super) fn set_selection(&mut self,v:&View,ids:BTreeSet<String>){
    self.advanced.selection=ids;
    self.advanced.selection_digest.clone_from(&v.status.document_sha256);
    self.advanced.pending=None;
 }
 pub(super) fn selected(&self,id:&str)->bool{self.advanced.selection.contains(id)}
 pub(super) fn clear_selection(&mut self){self.advanced.selection.clear();self.advanced.pending=None;}
 pub(super) fn advanced(&mut self,ui:&mut egui::Ui,v:&View,frame:&mut u64,selected:Option<&str>)->Option<Action>{
  let a=&mut self.advanced;let doc=&v.document;let seq=&doc.sequence;
  if a.selection_digest!=v.status.document_sha256{a.selection.clear();a.edge=None;a.pending=None;a.selection_digest=v.status.document_sha256.clone();}
  if !seq.tracks.iter().any(|t|t.id==a.track&&matches!(t.role,Role::Video|Role::Dialogue)){a.track=seq.tracks.iter().find(|t|t.role==Role::Video).map(|t|t.id.clone()).unwrap_or_default();}
  let mut result=None;
  ui.collapsing("Herramientas de montaje avanzado",|ui|{
   let at=*frame as i64;
   egui::ComboBox::from_id_salt("editorial-target").selected_text(&a.track).show_ui(ui,|ui| components::menu_acotado(ui, |ui| {for t in seq.tracks.iter().filter(|t|matches!(t.role,Role::Video|Role::Dialogue)){ui.selectable_value(&mut a.track,t.id.clone(),&t.id);}}));
   let locked=engine::track_locked(doc,&a.track);
   if ui.button(if locked{"Desbloquear pista"}else{"Bloquear pista"}).clicked(){result=Some(Action::Edit{ops:vec![Edit::SetTrackLocked{track:a.track.clone(),locked:!locked}]});}
   ui.small("Lock protege los cambios; sync lock controla el alcance del desplazamiento.");
   if a.edge.as_ref().is_some_and(|e|e.track!=a.track){a.edge=None;}
   ui.horizontal_wrapped(|ui|{
    for (label,direction) in [("Borde anterior",-1),("Elegir borde",0),("Borde siguiente",1)]{
     if ui.button(label).clicked(){let points=engine::edit_points(doc,Some(&a.track));let p=match direction{-1=>points.into_iter().rev().find(|p|p.frame<at),1=>points.into_iter().find(|p|p.frame>at),_=>points.into_iter().min_by_key(|p|p.frame.abs_diff(at))};
      if let Some(p)=p{*frame=p.frame.min(seq.frames-1)as u64;a.edge=Some(p);}
     }
    }
    if ui.button("Soltar borde").clicked(){a.edge=None;}
   });
   if let Some(e)=&a.edge{ui.small(format!("Borde seleccionado: {} · {} · {:?}",e.track,e.frame,e.kind));}
   egui::ComboBox::from_id_salt("editorial-trim").selected_text(format!("{:?}",a.trim)).show_ui(ui,|ui| components::menu_acotado(ui, |ui| {for (kind,name) in [(TrimKind::In,"Trim In"),(TrimKind::Out,"Trim Out"),(TrimKind::RippleIn,"Ripple In"),(TrimKind::RippleOut,"Ripple Out"),(TrimKind::Roll,"Roll"),(TrimKind::Slip,"Slip"),(TrimKind::Slide,"Slide")]{ui.selectable_value(&mut a.trim,kind,name);}}));
   let item=if let Some(e)=&a.edge{seq.tracks.iter().find(|t|t.id==e.track&&t.role==Role::Video).and_then(|t|t.items.iter().find(|i|match a.trim{TrimKind::In|TrimKind::RippleIn=>i.timeline.start.ticks==e.frame,TrimKind::Out|TrimKind::RippleOut|TrimKind::Roll=>i.timeline.end_exclusive.ticks==e.frame,_=>i.timeline.start.ticks<=e.frame&&e.frame<i.timeline.end_exclusive.ticks}))}else{selected.and_then(|id|seq.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|i|i.id==id)).or_else(||engine::clip_at(doc,&a.track,*frame as i64))};
   if let Some(i)=item{ui.small(format!("Clip: {}",i.id));match engine::delta_limits(doc,&i.id,a.trim){Ok(l)=>{ui.small(format!("Δ geométrico {} a {} cuadros",l.min,l.max));},Err(e)=>{ui.small(e.to_string());}}}
   if a.numeric.is_empty(){a.numeric="+1".into();}
   ui.horizontal_wrapped(|ui|{for (mode,name) in [(NumericMode::Delta,"Delta"),(NumericMode::Absolute,"Absoluto"),(NumericMode::Duration,"Duración")]{ui.selectable_value(&mut a.mode,mode,name);}});
   ui.text_edit_singleline(&mut a.numeric);ui.small("Ej.: +5, -1, 125, 00:01:02:10 (NDF)");
   let mut proposal:Option<Result<(Action,String)>>=None;
   let mut review=false;
   ui.horizontal_wrapped(|ui|{for n in [-5,-1,1,5]{if ui.button(format!("{n:+}")).clicked(){a.numeric=format!("{n:+}");review=true;}}if ui.button("Revisar ajuste").clicked(){review=true;}});
   if review{proposal=Some(item.ok_or_else(||"Selecciona un borde o clip de video".into()).and_then(|i|engine::numeric_plan(doc,&i.id,a.trim,&a.numeric,a.mode)).map(|(wanted,applied,op)|(op,format!("Δ solicitado {wanted:+} · permitido {applied:+} cuadros"))));}
   ui.separator();
   ui.label("Ripple Delete / Close Gaps");
   if ui.button("Marcar In en cursor").clicked(){a.range_in=*frame as i64;}
   if ui.button("Marcar Out en cursor").clicked(){a.range_out=*frame as i64;}
   ui.add(egui::DragValue::new(&mut a.range_in).range(0..=seq.frames-1).prefix("In "));
   ui.add(egui::DragValue::new(&mut a.range_out).range(0..=seq.frames).prefix("Out "));
   ui.checkbox(&mut a.global,"Ripple global · acorta secuencia");
   if !a.global{ui.small("Solo pista elegida + sync lock explícito. Conserva longitud global; puede cambiar sincronía relativa.");
    for t in seq.tracks.iter().filter(|t|matches!(t.role,Role::Video|Role::Dialogue)&&t.id!=a.track){let mut on=self.sync.contains(&t.id);if ui.checkbox(&mut on,format!("Sync {}",t.id)).changed(){if on{self.sync.insert(t.id.clone());}else{self.sync.remove(&t.id);}}}
   }
   ui.checkbox(&mut a.gap_only,"Solo rango vacío común");ui.checkbox(&mut a.ignore_bed,"Ignorar cama musical de duración completa al buscar huecos");
   let prefix=format!("adv-{}",v.status.revision);
   if ui.button("Revisar Ripple Delete").clicked(){
    let mut end=a.range_out;
    let check:Result<()>=if a.gap_only{engine::common_gaps(doc,a.ignore_bed).into_iter().find(|g|g[0]<=a.range_in&&a.range_in<g[1]).map(|g|{end=end.min(g[1]);}).ok_or_else(||"No existe hueco común en In".into())}else{Ok(())};
    proposal=Some(check.and_then(|_|{
     let op=if a.global{Edit::Assembly{prefix:prefix.clone(),cuts:vec![],remove:vec![[a.range_in,end]]}}else{let mut tracks=vec![a.track.clone()];tracks.extend(self.sync.iter().filter(|id|**id!=a.track&&seq.tracks.iter().any(|t|t.id==**id&&matches!(t.role,Role::Video|Role::Dialogue))).cloned());Edit::RippleRange{prefix:prefix.clone(),start:a.range_in,end,tracks}};
     engine::validated(doc,op).map(|op|(op,format!("Eliminar [{}, {}) · {} cuadros",a.range_in,end,end-a.range_in)))
    }));
   }
   if ui.button("Revisar cerrar huecos comunes").clicked(){
    let gaps=engine::common_gaps(doc,a.ignore_bed);let count=gaps.len();let removed:i64=gaps.iter().map(|g|g[1]-g[0]).sum();
    proposal=Some(engine::validated(doc,Edit::Assembly{prefix:prefix.clone(),cuts:vec![],remove:gaps}).map(|op|(op,format!("{count} huecos comunes · {removed} cuadros"))));
   }
   if ui.button("Revisar compactar pista de video").clicked(){proposal=Some(engine::validated(doc,Edit::CompactTrack{track:a.track.clone()}).map(|op|(op,"Compactar pista y compañeros vinculados · revisar sincronía relativa".into())));}
   ui.separator();ui.label("Track Select");
   ui.checkbox(&mut a.all_select,"Todas las pistas");
   ui.horizontal_wrapped(|ui|{if ui.button("Seleccionar hacia delante").clicked(){a.selection=engine::track_select(doc,(!a.all_select).then_some(a.track.as_str()),*frame as i64,true);}if ui.button("Hacia atrás").clicked(){a.selection=engine::track_select(doc,(!a.all_select).then_some(a.track.as_str()),*frame as i64,false);}if ui.button("Limpiar").clicked(){a.selection.clear();}});
   ui.small(format!("{} clips seleccionados · no modifica journal",a.selection.len()));
   ui.add(egui::DragValue::new(&mut a.move_delta).range(-seq.frames..=seq.frames).prefix("Mover Δ "));
   if ui.button("Revisar mover selección").clicked(){proposal=Some(engine::selection_action(doc,&a.selection,Some(a.move_delta)).map(|op|(op,"Mover selección y grupos vinculados".into())));}
   if ui.button("Revisar borrar selección (lift)").clicked(){proposal=Some(engine::selection_action(doc,&a.selection,None).map(|op|(op,"Borrar selección; deja hueco".into())));}
   ui.small("Se deduplican grupos vinculados. Audio importado y títulos independientes usan sus comandos. La cama musical requiere exclusión explícita.");
   if ui.button("Excluir cama musical de selección").clicked(){a.selection.retain(|id|!seq.tracks.iter().filter(|t|t.role==Role::Music).flat_map(|t|&t.items).any(|i|i.id==*id));}
   if let Some(id)=selected{
    ui.separator();ui.label("Mover clip seleccionado a pista");
    if !seq.tracks.iter().any(|t|t.role==Role::Video&&t.id==a.move_track){a.move_track=seq.tracks.iter().find(|t|t.role==Role::Video).map(|t|t.id.clone()).unwrap_or_default();}
    egui::ComboBox::from_id_salt("move-track").selected_text(&a.move_track).show_ui(ui,|ui| components::menu_acotado(ui, |ui| {for t in seq.tracks.iter().filter(|t|t.role==Role::Video){ui.selectable_value(&mut a.move_track,t.id.clone(),&t.id);}}));
    if ui.button("Destino = cursor").clicked(){a.move_at=*frame as i64;}
    ui.add(egui::DragValue::new(&mut a.move_at).range(0..=seq.frames).prefix("Cuadro "));
    ui.horizontal_wrapped(|ui|{for(p,n)in [(Policy::Reject,"Reject"),(Policy::Overwrite,"Overwrite"),(Policy::Insert,"Insert")]{ui.selectable_value(&mut a.move_policy,p,n);}});
    if ui.button("Revisar traslado").clicked(){let sync=self.sync.iter().filter(|t|**t!=a.move_track&&seq.tracks.iter().any(|s|s.id==**t&&matches!(s.role,Role::Video|Role::Dialogue))).cloned().collect();
     proposal=Some(engine::validated(doc,Edit::MoveVideoPolicy{id:id.into(),track:a.move_track.clone(),start_frame:a.move_at,policy:a.move_policy,sync,prefix:prefix.clone()}).map(|op|(op,"Traslado con ID y grupo conservados; origen lift".into())));
    }
   }
   // Store a bounded intent witness. Selected IDs need not be serialized every
   // repaint: change of set invalidates the pending plan via its compact hash.
   use std::hash::{Hash,Hasher};let mut h=std::collections::hash_map::DefaultHasher::new();a.selection.hash(&mut h);self.sync.hash(&mut h);
   let sig=format!("{:?}",(&v.status.document_sha256,&a.track,&a.edge,a.trim,&a.numeric,a.mode,(a.range_in,a.range_out,a.global,a.gap_only,a.ignore_bed),h.finish(),a.move_delta,(a.move_policy,a.move_at,&a.move_track),selected,*frame));
   if a.intent!=sig{a.intent=sig.clone();a.pending=None;a.msg.clear();}
   if let Some(p)=proposal{a.pending=None;match p{Ok((op,msg))=>{a.msg.clear();a.pending=Some((sig,op,msg));},Err(e)=>a.msg=e.to_string()}}
   if !a.msg.is_empty(){ui.label(&a.msg);}
   let mut clear=false;if let Some((_,op,msg))=&a.pending{ui.label(msg);ui.horizontal(|ui|{if ui.button("Confirmar operación").clicked(){result=Some(op.clone());clear=true;}if ui.button("Cancelar").clicked(){clear=true;}});}
   if clear{a.pending=None;}
  });result
 }
}
