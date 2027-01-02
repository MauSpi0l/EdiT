//! Advanced range operations use the existing isolated journal copy.
use super::*;
use std::collections::BTreeSet;
use super::super::{editorial_tools::Policy,timebase::Clock};
const LOCKS:&str="_edit_track_locks_v1";
fn locks(d:&migration::Document)->Result<BTreeSet<String>>{
 let set:BTreeSet<String>=match d.settings.get(LOCKS){None=>BTreeSet::new(),Some(v)=>serde_json::from_value(v.clone())?};
 if set.iter().any(|id|!d.sequence.tracks.iter().any(|t|t.id==*id)){return Err(err("Invalid track lock identity"))}Ok(set)
}
pub(super) fn set_lock(d:&mut migration::Document,track:&str,locked:bool)->Result<()>{
 if !d.sequence.tracks.iter().any(|t|t.id==track){return Err(err("Unknown track"))}
 let mut set=locks(d)?;if locked{set.insert(track.into());}else{set.remove(track);}
 let obj=d.settings.as_object_mut().ok_or("Invalid settings")?;
 if set.is_empty(){obj.remove(LOCKS);}else{obj.insert(LOCKS.into(),serde_json::to_value(set)?);}Ok(())
}
pub(super) fn validate_locks(old:&migration::Document,next:&migration::Document)->Result<()>{
 let set=locks(old)?;locks(next)?;
 if set.is_empty(){return Ok(())}
 let old_order:Vec<_>=old.sequence.tracks.iter().filter(|t|t.role==Role::Video).map(|t|&t.id).collect();
 let new_order:Vec<_>=next.sequence.tracks.iter().filter(|t|t.role==Role::Video&&old_order.contains(&&t.id)).map(|t|&t.id).collect();
 for t in old.sequence.tracks.iter().filter(|t|set.contains(&t.id)){
  let n=next.sequence.tracks.iter().find(|n|n.id==t.id).ok_or("Locked track removed")?;
  if t!=n||t.items.iter().any(|i|i.effects.iter().any(|e|old.effects.get(e)!=next.effects.get(e))||matches!(&i.source,Source::Composition(c) if old.sequence.compositions.get(c)!=next.sequence.compositions.get(c)))||
   (t.role==Role::Video&&old_order.iter().position(|id|*id==&t.id)!=new_order.iter().position(|id|*id==&t.id)){
   return Err(err(format!("Pista bloqueada: {}",t.id)))
  }
 }Ok(())
}
pub(super) fn compact(d:&mut migration::Document,track:&str)->Result<()>{
 let t=d.sequence.tracks.iter().find(|t|t.id==track&&t.role==Role::Video).ok_or("Compact requiere pista de video")?;
 let mut at=0;let mut moves=vec![];
 for i in &t.items{let start=i.timeline.start.ticks;let len=i.timeline.end_exclusive.ticks-start;if start!=at{moves.push(Edit::MoveVideo{id:i.id.clone(),track:track.into(),start_frame:at});}at+=len;}
 if moves.len()>4096{return Err(err("Compact move budget"))}for op in moves{mutate(d,&op)?;}Ok(())
}
pub(super) fn move_policy(d:&mut migration::Document,id:&str,track:&str,at:i64,policy:Policy,sync:&[String],prefix:&str)->Result<()>{
 let(t,i)=locate(d,id)?;let old=&d.sequence.tracks[t];let item=&old.items[i];let frames=item.timeline.end_exclusive.ticks-item.timeline.start.ticks;
 if at<0||!valid_id(prefix)||prefix.len()>64{return Err(err("Invalid move intent"))}
 if policy!=Policy::Reject{
  if old.id==track||sync.iter().any(|x|x==&old.id){return Err(err("Insert/Overwrite move requires distinct target; origin remains a gap and cannot be sync-shifted"))}
  let Source::Media(asset)=&item.source else{return Err(err("Move requires media"))};
  let p=Splice{id:prefix.into(),asset:asset.clone(),track:track.into(),dialogue:None,at,frames,source_start:item.source_range.start.ticks,sync:(policy==Policy::Insert).then(||sync.to_vec())};
  splice::open_or_clear(d,&p)?;
 }
 mutate(d,&Edit::MoveVideo{id:id.into(),track:track.into(),start_frame:at})
}

/// Parte títulos propios que cruzan el borde `at` de un split de
/// rango: izquierda recortada en el borde, derecha con composición
/// nueva poseída por el clip derecho (`new_video_id`) y title-style
/// re-ligado. Matte/otros efectos abstienen nombrados. Sin esto,
/// lift/extract de cualquier clip con título cruzando el borde
/// rechazaba entero.
fn partir_graficos(d:&mut migration::Document,video_id:&str,at:i64,new_video_id:&str,prefix:&str,serial:&mut usize)->Result<()>{
 let title_style:HashSet<String>=d.effects.iter()
  .filter(|(_,e)|e.domain=="title_style_v1").map(|(k,_)|k.clone()).collect();
 let existentes:HashSet<String>=d.sequence.tracks.iter().flat_map(|x|&x.items).map(|i|i.id.clone()).collect();
 let mut nuevos:Vec<(usize,douno_core::project_v2::Item)>=vec![];
 for (ti,t) in d.sequence.tracks.iter_mut().enumerate(){
  for item in &mut t.items{
   let Source::Composition(comp)=&item.source else{continue};
   if d.sequence.compositions.get(comp).is_none_or(|c|c.owner!=video_id){continue}
   if !(item.timeline.start.ticks<at&&at<item.timeline.end_exclusive.ticks){continue}
   if item.locked{return Err(err("Titulo bloqueado cruza el borde del rango; desbloquealo primero"));}
   if item.effects.iter().any(|e|!title_style.contains(e)){
    return Err(err("abstencion declarada: titulo con matte/efecto no-title-style cruza el borde del rango"));
   }
   *serial+=1;
   if *serial>256{return Err(err("Range graphic split budget"));}
   let gid=format!("{prefix}:g:{serial}");
   let cid=format!("{prefix}:title:{serial}");
   if existentes.contains(&gid)||d.sequence.compositions.contains_key(&cid){
    return Err(err(format!("Range graphic split id en uso {gid}")));
   }
   let mut comp_nueva=d.sequence.compositions.get(comp).cloned().ok_or("Missing composition")?;
   comp_nueva.owner=new_video_id.to_string();
   d.sequence.compositions.insert(cid.clone(),comp_nueva);
   let mut derecha=item.clone();
   derecha.id=gid.clone();
   derecha.source=Source::Composition(cid);
   derecha.timeline.start.ticks=at;
   derecha.source_range.start.ticks=0;
   derecha.source_range.end_exclusive.ticks=derecha.timeline.end_exclusive.ticks-at;
   let mut fx_nuevos=vec![];
   for fx in &item.effects.clone(){
    let mut e=d.effects.get(fx).unwrap().clone();
    if e.parameters.get("id").and_then(|v|v.as_str())==Some(item.id.as_str()){
     e.parameters["id"]=serde_json::json!(gid);
    }
    e.owner=gid.clone();
    e.digest=crate::key(&e.parameters)?;
    let nfx=format!("title-style:{gid}");
    if d.effects.contains_key(&nfx){return Err(err(format!("Range graphic split efecto en uso {nfx}")));}
    d.effects.insert(nfx.clone(),e);
    fx_nuevos.push(nfx);
   }
   derecha.effects=fx_nuevos;
   item.timeline.end_exclusive.ticks=at;
   item.source_range.start.ticks=0;
   item.source_range.end_exclusive.ticks=at-item.timeline.start.ticks;
   nuevos.push((ti,derecha));
  }
 }
 for (ti,item) in nuevos{d.sequence.tracks[ti].items.push(item);}
 Ok(())
}

/// Scoped ripple. The global sequence duration and music bed stay unchanged.
/// Video groups retain linked audio and graphics. Independent audio is split
/// using exact source sample spans; effect-bearing independent audio rejects.
pub(super) fn ripple_range(d:&mut migration::Document,prefix:&str,a:i64,b:i64,tracks:&[String])->Result<()>{
 if !valid_id(prefix)||prefix.len()>64||a<0||a>=b||b>d.sequence.frames||tracks.is_empty(){return Err(err("Invalid ripple range"))}
 let set:BTreeSet<_>=tracks.iter().cloned().collect();
 if set.len()!=tracks.len()||set.iter().any(|id|!d.sequence.tracks.iter().any(|t|t.id==*id&&matches!(t.role,Role::Video|Role::Dialogue))){return Err(err("Invalid ripple track scope"))}
 let selected=|t:&Track|set.contains(&t.id)&&t.role==Role::Video;
 let groups:HashSet<_>=d.sequence.tracks.iter().filter(|t|selected(t)).flat_map(|t|&t.items).filter_map(|i|i.linked_group.clone()).collect();
 for t in d.sequence.tracks.iter().filter(|t|t.role==Role::Dialogue&&set.contains(&t.id)){
  if t.items.iter().any(|i|i.timeline.end_exclusive.ticks>a&&i.linked_group.as_ref().is_some_and(|g|!groups.contains(g))){return Err(err("Incluye la pista de video del diálogo vinculado"))}
 }
 let mut serial=0;
 for at in [b,a]{
  let ids:Vec<_>=d.sequence.tracks.iter().filter(|t|selected(t)).flat_map(|t|&t.items).filter(|i|i.timeline.start.ticks<at&&at<i.timeline.end_exclusive.ticks).map(|i|i.id.clone()).collect();
  for id in ids{serial+=1;if serial>128{return Err(err("Ripple split budget"))}let new_id=format!("{prefix}:v:{serial}");partir_graficos(d,&id,at,&new_id,prefix,&mut serial)?;mutate(d,&Edit::SplitVideo{id,at_frame:at,new_id})?;}
 }
 let deletes:Vec<_>=d.sequence.tracks.iter().filter(|t|selected(t)).flat_map(|t|&t.items).filter(|i|i.timeline.start.ticks>=a&&i.timeline.end_exclusive.ticks<=b).map(|i|i.id.clone()).collect();
 if deletes.len()>256{return Err(err("Ripple delete budget"))}
 for id in deletes{mutate(d,&Edit::RemoveMedia{id})?;}
 let moves:Vec<_>=d.sequence.tracks.iter().filter(|t|selected(t)).flat_map(|t|t.items.iter().filter(|i|i.timeline.start.ticks>=b).map(move|i|Edit::MoveVideo{id:i.id.clone(),track:t.id.clone(),start_frame:i.timeline.start.ticks-(b-a)})).collect();
 if moves.len()>4096{return Err(err("Ripple move budget"))}
 for op in moves{mutate(d,&op)?;}
 let c=Clock::new(d.sequence.profile.fps)?;let width=b-a;
 for t in d.sequence.tracks.iter_mut().filter(|t|t.role==Role::Dialogue&&set.contains(&t.id)){
  let mut next=Vec::with_capacity(t.items.len());
  for i in t.items.drain(..){
   if i.linked_group.is_some()||i.timeline.end_exclusive.ticks<=a{next.push(i);continue}
   if i.locked||!i.effects.is_empty(){return Err(err("Audio independiente bloqueado o con efectos"))}
   let s=i.timeline.start.ticks;let e=i.timeline.end_exclusive.ticks;
   if s<a{let mut left=i.clone();left.timeline.end_exclusive.ticks=a;let n:i64=c.span(s.try_into()?,a.try_into()?)?.try_into()?;left.source_range.end_exclusive.ticks=left.source_range.start.ticks.checked_add(n).ok_or("Audio split overflow")?;next.push(left);}
   if e>b{let from=s.max(b);let mut right=i;let n:i64=c.span(s.try_into()?,from.try_into()?)?.try_into()?;right.source_range.start.ticks=right.source_range.start.ticks.checked_add(n).ok_or("Audio split overflow")?;right.timeline.start.ticks=from-width;right.timeline.end_exclusive.ticks=e-width;
    if s<a{serial+=1;if serial>256{return Err(err("Ripple audio split budget"))}right.id=format!("{prefix}:a:{serial}");}
    next.push(right);
   }
  }t.items=next;
 }
 Ok(())
}

/// Lift multipista (`ed.lift`): como ripple pero deja hueco — parte
/// en los bordes, quita lo interior en las pistas nombradas y NO
/// desplaza lo posterior. Diálogo enlazado y títulos siguen al clip
/// (RemoveMedia); audio independiente incluido se recorta en sitio
/// con reloj exacto. Alcance sync-lock: solo pistas nombradas.
pub(super) fn lift_range(d:&mut migration::Document,prefix:&str,a:i64,b:i64,tracks:&[String])->Result<()>{
 if !valid_id(prefix)||prefix.len()>64||a<0||a>=b||b>d.sequence.frames||tracks.is_empty(){return Err(err("Invalid lift range"))}
 let set:BTreeSet<_>=tracks.iter().cloned().collect();
 if set.len()!=tracks.len()||set.iter().any(|id|!d.sequence.tracks.iter().any(|t|t.id==*id&&matches!(t.role,Role::Video|Role::Dialogue))){return Err(err("lift_range: alcance solo pistas Video/Dialogue existentes (gráficos siguen a su clip; música es cama, no se lifta)"))}
 let selected=|t:&Track|set.contains(&t.id)&&t.role==Role::Video;
 let groups:HashSet<_>=d.sequence.tracks.iter().filter(|t|selected(t)).flat_map(|t|&t.items).filter_map(|i|i.linked_group.clone()).collect();
 for t in d.sequence.tracks.iter().filter(|t|t.role==Role::Dialogue&&set.contains(&t.id)){
  if t.items.iter().any(|i|i.timeline.end_exclusive.ticks>a&&i.timeline.start.ticks<b&&i.linked_group.as_ref().is_some_and(|g|!groups.contains(g))){return Err(err("Incluye la pista de video del diálogo vinculado"))}
 }
 let mut serial=0;
 for at in [b,a]{
  let ids:Vec<_>=d.sequence.tracks.iter().filter(|t|selected(t)).flat_map(|t|&t.items).filter(|i|i.timeline.start.ticks<at&&at<i.timeline.end_exclusive.ticks).map(|i|i.id.clone()).collect();
  for id in ids{serial+=1;if serial>128{return Err(err("Lift split budget"))}let new_id=format!("{prefix}:v:{serial}");partir_graficos(d,&id,at,&new_id,prefix,&mut serial)?;mutate(d,&Edit::SplitVideo{id,at_frame:at,new_id})?;}
 }
 let deletes:Vec<_>=d.sequence.tracks.iter().filter(|t|selected(t)).flat_map(|t|&t.items).filter(|i|i.timeline.start.ticks>=a&&i.timeline.end_exclusive.ticks<=b).map(|i|i.id.clone()).collect();
 if deletes.len()>256{return Err(err("Lift delete budget"))}
 for id in deletes{mutate(d,&Edit::RemoveMedia{id})?;}
 let c=Clock::new(d.sequence.profile.fps)?;
 for t in d.sequence.tracks.iter_mut().filter(|t|t.role==Role::Dialogue&&set.contains(&t.id)){
  let mut next=Vec::with_capacity(t.items.len());
  for i in t.items.drain(..){
   if i.linked_group.is_some()||i.timeline.end_exclusive.ticks<=a||i.timeline.start.ticks>=b{next.push(i);continue}
   if i.locked||!i.effects.is_empty(){return Err(err("Audio independiente bloqueado o con efectos"))}
   let s=i.timeline.start.ticks;let e=i.timeline.end_exclusive.ticks;
   if s<a{let mut left=i.clone();left.timeline.end_exclusive.ticks=a;let n:i64=c.span(s.try_into()?,a.try_into()?)?.try_into()?;left.source_range.end_exclusive.ticks=left.source_range.start.ticks.checked_add(n).ok_or("Audio split overflow")?;next.push(left);}
   if e>b{let mut right=i;let n:i64=c.span(s.try_into()?,b.try_into()?)?.try_into()?;right.source_range.start.ticks=right.source_range.start.ticks.checked_add(n).ok_or("Audio split overflow")?;right.timeline.start.ticks=b;
    if s<a{serial+=1;if serial>256{return Err(err("Lift audio split budget"))}right.id=format!("{prefix}:a:{serial}");}
    next.push(right);
   }
  }t.items=next;
 }
 Ok(())
}

/// Duplicar clip (`ed.dup`): copia vídeo (+diálogo enlazado como
/// `a:{new_id}`, +títulos propios con composición nueva) en destino
/// libre de pista Video, misma fuente/duración, copia desbloqueada.
/// Efectos color/motion/roto/título se re-ligan al nuevo id
/// (owner/id/digest); matte/projective atan otro clip/evidencia:
/// abstención nombrada, nunca binding falso.
pub(super) fn duplicate_video(d:&mut migration::Document,id:&str,new_id:&str,track:&str,start_frame:i64)->Result<()>{
 if !valid_id(new_id)||start_frame<0{return Err(err("duplicate_video: new_id válido y start_frame>=0"))}
 let dest=d.sequence.tracks.iter().position(|t|t.id==track&&t.role==Role::Video).ok_or_else(||err(format!("duplicate_video: pista Video destino desconocida {track}")))?;
 let (vt,vi)=locate(d,id)?;
 let orig=d.sequence.tracks[vt].items[vi].clone();
 let delta=start_frame-orig.timeline.start.ticks;
 let len=orig.timeline.end_exclusive.ticks-orig.timeline.start.ticks;
 if d.sequence.tracks[dest].items.iter().any(|i|i.timeline.start.ticks<start_frame+len&&start_frame<i.timeline.end_exclusive.ticks){
  return Err(err("duplicate_video: destino ocupado (solape); elige hueco libre"));
 }
 let grupo=related(d,id)?;
 // Mapa item viejo -> (track destino, item nuevo) y composición vieja -> nueva.
 let mut mapa:Vec<(usize,String,String)>=vec![]; // track, old_id, new_id
 let mut comps:Vec<(String,String)>=vec![];
 let mut n_titulo=0usize;
 for (ti,t) in d.sequence.tracks.iter().enumerate(){
  for i in &t.items{
   if !grupo.contains(&i.id){continue}
   let nid=if i.id==id{new_id.to_string()}
    else if t.role==Role::Dialogue{format!("a:{new_id}")}
    else{n_titulo+=1;format!("{new_id}:g:{n_titulo}")};
   if let Source::Composition(c)=&i.source{
    comps.push((c.clone(),format!("{new_id}:title:{n_titulo}")));
   }
   mapa.push((if i.id==id{dest}else{ti},i.id.clone(),nid));
  }
 }
 let existentes:HashSet<&str>=d.sequence.tracks.iter().flat_map(|t|&t.items).map(|i|i.id.as_str()).collect();
 for (_,_,nid) in &mapa{
  if existentes.contains(nid.as_str()){return Err(err(format!("duplicate_video: id destino en uso {nid}")));}
 }
 for (_,nc) in &comps{
  if d.sequence.compositions.contains_key(nc){return Err(err(format!("duplicate_video: composición destino en uso {nc}")));}
 }
 let grupo_nuevo=orig.linked_group.as_ref().map(|_|format!("dup:{new_id}"));
 if let Some(g)=&grupo_nuevo{
  if d.sequence.tracks.iter().flat_map(|t|&t.items).any(|i|i.linked_group.as_ref()==Some(g)){
   return Err(err(format!("duplicate_video: grupo enlazado destino en uso {g}")));
  }
 }
 // Prevalidación de efectos: nada se muta si un binding no viaja.
 for (_,old,nid) in &mapa{
  let item=d.sequence.tracks.iter().flat_map(|t|&t.items).find(|i|&i.id==old).unwrap();
  for fx in &item.effects{
   let e=d.effects.get(fx).ok_or_else(||err(format!("duplicate_video: efecto desconocido {fx}")))?;
   if matches!(e.domain.as_str(),"projective_placement_v1"|"graphic_matte_v1"){
    return Err(err(format!("abstención declarada: duplicate_video no copia {} (ata otro clip/evidencia); duplica sin ese efecto o re-aplica {} sobre {nid}",e.domain,e.domain)));
   }
   let nfx=if fx.ends_with(&format!(":{old}")){format!("{}:{nid}",&fx[..fx.len()-old.len()-1])}else{format!("{fx}@{nid}")};
   if d.effects.contains_key(&nfx){return Err(err(format!("duplicate_video: efecto destino en uso {nfx}")));}
  }
 }
 for (vieja,nueva) in &comps{
  let mut c=d.sequence.compositions.get(vieja).cloned().ok_or_else(||err(format!("duplicate_video: composición desconocida {vieja}")))?;
  c.owner=new_id.to_string();
  d.sequence.compositions.insert(nueva.clone(),c);
 }
 // Dialogo/titulo copiados a la misma hora solapan su pista de
 // origen: van a pista nueva determinista declarada, no se pierde
 // el enlazado ni se pisa el original.
 let mut pistas_nuevas:Vec<(usize,Track)>=vec![];
 for (ti,old,nid) in &mapa{
  let mut item=d.sequence.tracks.iter().flat_map(|t|&t.items).find(|i|&i.id==old).unwrap().clone();
  item.id=nid.clone();
  item.timeline.start.ticks+=delta;
  item.timeline.end_exclusive.ticks+=delta;
  item.locked=false;
  if item.linked_group.is_some(){item.linked_group=grupo_nuevo.clone();}
  if let Source::Composition(c)=&item.source{
   item.source=Source::Composition(comps.iter().find(|(v,_)|v==c).unwrap().1.clone());
  }
  let mut fx_nuevos=vec![];
  for fx in &item.effects.clone(){
   let mut e=d.effects.get(fx).unwrap().clone();
   let nfx=if fx.ends_with(&format!(":{old}")){format!("{}:{nid}",&fx[..fx.len()-old.len()-1])}else{format!("{fx}@{nid}")};
   if e.parameters.get("id").and_then(|v|v.as_str())==Some(old.as_str()){
    e.parameters["id"]=serde_json::json!(nid);
   }
   e.owner=nid.clone();
   e.digest=crate::key(&e.parameters)?;
   d.effects.insert(nfx.clone(),e);
   fx_nuevos.push(nfx);
  }
  item.effects=fx_nuevos;
  let solapa=d.sequence.tracks[*ti].items.iter().any(|i|
   i.timeline.start.ticks<item.timeline.end_exclusive.ticks&&
   item.timeline.start.ticks<i.timeline.end_exclusive.ticks);
  if solapa&&old!=id{
   let rol=d.sequence.tracks[*ti].role.clone();
   let prefijo=if rol==Role::Dialogue{"A-dup:"}else{"G-dup:"};
   let nueva_id=format!("{prefijo}{new_id}");
   if let Some(pos)=d.sequence.tracks.iter().position(|t|t.id==nueva_id){
    d.sequence.tracks[pos].items.push(item);
   }else if let Some((_,t))=pistas_nuevas.iter_mut().find(|(_,t)|t.id==nueva_id){
    t.items.push(item);
   }else{
    pistas_nuevas.push((d.sequence.tracks.len()+pistas_nuevas.len(),
     Track{id:nueva_id,name:None,role:rol,items:vec![item]}));
   }
  }else{
   d.sequence.tracks[*ti].items.push(item);
  }
 }
 for (_,t) in pistas_nuevas{d.sequence.tracks.push(t);}
 Ok(())
}

/// Quitar pista (`ed.trk-`): elimina la pista y sus clips; títulos
/// propios de clips eliminados se van con ellos, el compañero
/// enlazado superviviente se desenlaza (declarado, no se borra clip
/// de otra pista). Bloqueados, pista bloqueada, storyline primaria
/// y conexiones vivas abstienen nombrados. Assets no se tocan.
pub(super) fn remove_track(d:&mut migration::Document,track:&str)->Result<()>{
 let ti=d.sequence.tracks.iter().position(|t|t.id==track).ok_or_else(||err(format!("remove_track: pista desconocida {track}")))?;
 if locks(d)?.contains(track){return Err(err(format!("remove_track: pista bloqueada {track}; desbloquéala primero")));}
 let t=&d.sequence.tracks[ti];
 if t.role==Role::Video&&d.sequence.tracks.iter().filter(|x|x.role==Role::Video).count()<=1{
  return Err(err("remove_track: es la única pista de vídeo; el documento exige una"));
 }
 if let Some(i)=t.items.iter().find(|i|i.locked){
  return Err(err(format!("remove_track: clip bloqueado {} en {track}; desbloquéalo primero",i.id)));
 }
 if crate::organization::primary(d)?.as_deref()==Some(track){
  return Err(err(format!("remove_track: {track} es la storyline primaria; cambia la primaria primero")));
 }
 let mut quitar:HashSet<String>=t.items.iter().map(|i|i.id.clone()).collect();
 // Títulos propios de vídeos eliminados: dependientes imposibles.
 for tr in &d.sequence.tracks{for i in &tr.items{
  if let Source::Composition(c)=&i.source{
   if d.sequence.compositions.get(c).is_some_and(|v|quitar.contains(&v.owner)){quitar.insert(i.id.clone());}
  }
 }}
 for (hijo,conexion) in crate::organization::connections(d)?{
  let padre=&conexion.parent;
  if quitar.contains(&hijo)||quitar.contains(padre){
   return Err(err(format!("remove_track: conexión viva {hijo}->{padre}; desconecta primero")));
  }
 }
 let grupos:HashSet<String>=d.sequence.tracks.iter().flat_map(|x|&x.items)
  .filter(|i|quitar.contains(&i.id)).filter_map(|i|i.linked_group.clone()).collect();
 let comps:Vec<String>=d.sequence.tracks.iter().flat_map(|x|&x.items)
  .filter(|i|quitar.contains(&i.id))
  .filter_map(|i|if let Source::Composition(c)=&i.source{Some(c.clone())}else{None}).collect();
 for tr in &mut d.sequence.tracks{
  tr.items.retain(|i|!quitar.contains(&i.id));
  for i in &mut tr.items{
   if i.linked_group.as_ref().is_some_and(|g|grupos.contains(g)){i.linked_group=None;}
  }
 }
 for c in comps{d.sequence.compositions.remove(&c);}
 d.effects.retain(|_,e|!quitar.contains(&e.owner));
 d.sequence.tracks.remove(ti);
 Ok(())
}
