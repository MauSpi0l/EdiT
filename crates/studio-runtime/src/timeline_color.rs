//! Independent time-bounded SDR correction layers, backed by the same journal
//! and global ColorLayer stack. No generated media or per-clip mutation.
use super::*;
use douno_linear_render::{color_program::VisualGrade,looks::ColorLayer};
const KEY:&str="_edit_color_adjustments_v1";
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Adjustment{pub id:String,pub name:String,pub start:u64,pub end:u64,pub enabled:bool,pub grade:VisualGrade}
impl Adjustment{
 pub fn compile(&self,frames:u64)->Result<ColorLayer>{
  if self.id.is_empty()||self.id.len()>128||!self.id.bytes().all(|b|b.is_ascii_alphanumeric()||b"-_:".contains(&b))||self.name.trim().is_empty()||self.name.chars().count()>80||self.name.chars().any(char::is_control)||self.start>=self.end||self.end>frames{return Err(err("Invalid color adjustment interval or identity"))}
  if self.grade.spatial.is_some(){return Err(err("Source-space color masks cannot be copied to a sequence adjustment"))}let mut layer=self.grade.compile(self.end-self.start)?;
  layer.name=self.name.clone();layer.start_frame=self.start;layer.end_frame=Some(self.end);layer.enabled=self.enabled;
  // Existing mask tracking expects global frame positions for global layers.
  for k in &mut layer.mask_keys{k.frame=k.frame.checked_add(self.start).ok_or("Color adjustment key overflow")?;}
  if !layer.validate(){return Err(err("Invalid timeline color adjustment"))}Ok(layer)
 }
}
/// A layer as a shareable look file (`.editlook`): grade only, no interval.
/// Layers with clip-bound grade parts are rejected by look validation.
pub fn look_of(a:&Adjustment)->Result<douno_linear_render::look_file::LookFile>{
 let look=douno_linear_render::look_file::LookFile::new(a.name.clone(),a.grade.clone());
 look.validate()?;Ok(look)
}
/// A shared look as a new adjustment layer over `[start,end)`. A look with an
/// embedded LUT is rejected here: sequence layers carry grades, and silently
/// dropping the LUT would change the look.
pub fn adjustment_from_look(look:&douno_linear_render::look_file::LookFile,id:&str,start:u64,end:u64,frames:u64)->Result<Adjustment>{
 look.validate()?;
 if look.lut_cube.is_some(){return Err(err("Look with LUT cannot become a sequence layer yet"))}
 let a=Adjustment{id:id.into(),name:look.name.clone(),start,end,enabled:true,grade:look.grade.clone()};
 a.compile(frames)?;Ok(a)
}
pub fn read(d:&migration::Document)->Result<Vec<Adjustment>>{
 let entries:Vec<Adjustment>=match d.settings.get(KEY){Some(v)=>serde_json::from_value(v.clone())?,None=>vec![]};
 if entries.len()>16{return Err(err("Timeline color adjustment budget: 16"))}
 let mut ids=std::collections::BTreeSet::new();let frames:u64=d.sequence.frames.try_into()?;
 for a in &entries{if !ids.insert(a.id.as_str()){return Err(err("Duplicate color adjustment"))}a.compile(frames)?;}
 Ok(entries)
}
fn write(d:&mut migration::Document,entries:Vec<Adjustment>)->Result<()>{
 let s=d.settings.as_object_mut().ok_or("Invalid document settings")?;if entries.is_empty(){s.remove(KEY);}else{s.insert(KEY.into(),serde_json::to_value(entries)?);}Ok(())
}
pub(crate) fn set(d:&mut migration::Document,a:&Adjustment)->Result<()>{
 a.compile(d.sequence.frames.try_into()?)?;let mut entries=read(d)?;
 if let Some(i)=entries.iter().position(|v|v.id==a.id){entries[i]=a.clone()}else{if entries.len()>=16{return Err(err("Timeline color adjustment budget"))}entries.push(a.clone())}write(d,entries)
}
pub(crate) fn remove(d:&mut migration::Document,id:&str)->Result<()>{
 let mut entries=read(d)?;let n=entries.len();entries.retain(|v|v.id!=id);if entries.len()==n{return Err(err("Unknown timeline color adjustment"))}write(d,entries)
}
/// Layer order is application order (the last layer applies last), so moving a
/// layer is a real edit, journaled like any other. `position` is the final
/// index in the stack, 0 = applied first.
pub(crate) fn reorder(d:&mut migration::Document,id:&str,position:usize)->Result<()>{
 let mut entries=read(d)?;reorder_entries(&mut entries,id,position)?;write(d,entries)
}
fn reorder_entries(entries:&mut Vec<Adjustment>,id:&str,position:usize)->Result<()>{
 let i=entries.iter().position(|v|v.id==id).ok_or("Unknown timeline color adjustment")?;
 if position>=entries.len(){return Err(err("Color adjustment position out of range"))}
 let a=entries.remove(i);entries.insert(position,a);Ok(())
}
/// Duplicate a layer directly above the original (applied right after it),
/// with a fresh id supplied by the caller. The copy keeps interval, grade
/// and enabled state; the name gains a suffix within the 80-char budget.
pub(crate) fn duplicate(d:&mut migration::Document,id:&str,new_id:&str)->Result<()>{
 let mut entries=read(d)?;duplicate_entry(&mut entries,id,new_id)?;
 entries.iter().find(|v|v.id==new_id).unwrap().compile(d.sequence.frames.try_into()?)?;
 write(d,entries)
}
fn duplicate_entry(entries:&mut Vec<Adjustment>,id:&str,new_id:&str)->Result<()>{
 if entries.len()>=16{return Err(err("Timeline color adjustment budget"))}
 let i=entries.iter().position(|v|v.id==id).ok_or("Unknown timeline color adjustment")?;
 if entries.iter().any(|v|v.id==new_id){return Err(err("Duplicate color adjustment"))}
 let mut copy=entries[i].clone();copy.id=new_id.into();
 let suffix=" copia";let room=80usize.saturating_sub(suffix.chars().count());
 copy.name=format!("{}{suffix}",copy.name.chars().take(room).collect::<String>().trim_end());
 entries.insert(i+1,copy);Ok(())
}
pub(crate) fn layers(d:&migration::Document)->Result<Vec<ColorLayer>>{let frames=d.sequence.frames.try_into()?;read(d)?.iter().map(|a|a.compile(frames)).collect()}
pub(crate) fn changed(a:&migration::Document,b:&migration::Document)->bool{a.settings.get(SCENE_KEY)!=b.settings.get(SCENE_KEY)||a.settings.get(KEY)!=b.settings.get(KEY)||a.settings.get(FILM_KEY)!=b.settings.get(FILM_KEY)||a.settings.get(CAMERA_KEY)!=b.settings.get(CAMERA_KEY)||a.settings.get(NODAL_KEY)!=b.settings.get(NODAL_KEY)||a.settings.get(PIPELINE_KEY)!=b.settings.get(PIPELINE_KEY)||a.settings.get(VERSIONES_KEY)!=b.settings.get(VERSIONES_KEY)}
#[cfg(test)]mod tests{use super::*;
 #[test]fn bounded_non_destructive_layer(){let a=Adjustment{id:"grade:one".into(),name:"Exposure".into(),start:2,end:4,enabled:true,grade:VisualGrade{exposure_milli_ev:500,..Default::default()}};let l=a.compile(6).unwrap();assert!(l.active(1).is_none()&&l.active(2).is_some()&&l.active(3).is_some()&&l.active(4).is_none());assert!(a.compile(3).is_err());}
 #[test]fn reorder_and_duplicate_layers(){let mk=|id:&str,name:&str|Adjustment{id:id.into(),name:name.into(),start:0,end:4,enabled:true,grade:VisualGrade::default()};let mut v=vec![mk("grade:1","A"),mk("grade:2","B"),mk("grade:3","C")];
  reorder_entries(&mut v,"grade:1",2).unwrap();assert_eq!(v.iter().map(|a|a.id.as_str()).collect::<Vec<_>>(),["grade:2","grade:3","grade:1"]);
  assert!(reorder_entries(&mut v,"grade:1",3).is_err());assert!(reorder_entries(&mut v,"grade:x",0).is_err());
  duplicate_entry(&mut v,"grade:3","grade:4").unwrap();assert_eq!(v.iter().map(|a|a.id.as_str()).collect::<Vec<_>>(),["grade:2","grade:3","grade:4","grade:1"]);assert_eq!(v[2].name,"C copia");
  assert!(duplicate_entry(&mut v,"grade:3","grade:4").is_err());
  let mut full:Vec<_>=(0..16).map(|i|mk(&format!("grade:{i}"),"X")).collect();assert!(duplicate_entry(&mut full,"grade:0","grade:99").is_err());}
 #[test]fn layer_look_bridge_roundtrips(){let a=Adjustment{id:"grade:1".into(),name:"Noche".into(),start:2,end:9,enabled:true,grade:VisualGrade{exposure_milli_ev:-300,saturation_ppm:800000,..Default::default()}};
  let look=look_of(&a).unwrap();let json=look.to_json().unwrap();
  let back=douno_linear_render::look_file::LookFile::from_json(&json).unwrap();
  let layer=adjustment_from_look(&back,"grade:2",0,12,12).unwrap();
  assert_eq!(layer.grade,a.grade);assert_eq!(layer.name,"Noche");
  let mut with_lut=back.clone();with_lut.lut_cube=Some("LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n".into());
  assert!(adjustment_from_look(&with_lut,"grade:3",0,12,12).is_err());}
}


/// Versiones de grade (apartado 4): foto nombrada de la pila de
/// capas de ajuste de la secuencia. Activar una versión sustituye la
/// pila viva por la guardada en la misma transacción del journal
/// (undo exacto restaura la anterior); guardar no toca la pila.
const VERSIONES_KEY:&str="_edit_color_versions_v1";
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct VersionGrade{pub id:String,pub name:String,pub capas:Vec<Adjustment>}
pub(crate) fn versiones(d:&migration::Document)->Result<Vec<VersionGrade>>{
 let v:Vec<VersionGrade>=match d.settings.get(VERSIONES_KEY){Some(x)=>serde_json::from_value(x.clone())?,None=>vec![]};
 if v.len()>32{return Err(err("Color version budget: 32"))}
 let frames:u64=d.sequence.frames.try_into()?;
 let mut ids=std::collections::BTreeSet::new();
 for ver in &v{
  if ver.id.is_empty()||ver.id.len()>80||!ver.id.bytes().all(|b|b.is_ascii_alphanumeric()||b"-_:".contains(&b))||ver.name.trim().is_empty()||ver.name.chars().count()>80||ver.name.chars().any(char::is_control)||!ids.insert(ver.id.as_str()){return Err(err("Invalid color version identity"))}
  if ver.capas.len()>16{return Err(err("Color version layer budget: 16"))}
  for a in &ver.capas{a.compile(frames)?;}
 }
 Ok(v)
}
fn write_versiones(d:&mut migration::Document,v:Vec<VersionGrade>)->Result<()>{
 let s=d.settings.as_object_mut().ok_or("Invalid document settings")?;
 if v.is_empty(){s.remove(VERSIONES_KEY);}else{s.insert(VERSIONES_KEY.into(),serde_json::to_value(v)?);}Ok(())
}
pub(crate) fn guardar_version(d:&mut migration::Document,id:&str,name:&str)->Result<()>{
 let capas=read(d)?;
 let mut v=versiones(d)?;
 let nueva=VersionGrade{id:id.into(),name:name.into(),capas};
 if let Some(i)=v.iter().position(|x|x.id==id){v[i]=nueva;}else{
  if v.len()>=32{return Err(err("Color version budget: 32"))}v.push(nueva);}
 write_versiones(d,v)?;versiones(d)?;Ok(())
}
pub(crate) fn activar_version(d:&mut migration::Document,id:&str)->Result<()>{
 let v=versiones(d)?;
 let ver=v.iter().find(|x|x.id==id).ok_or("Unknown color version")?;
 write(d,ver.capas.clone())
}
pub(crate) fn borrar_version(d:&mut migration::Document,id:&str)->Result<()>{
 let mut v=versiones(d)?;let n=v.len();v.retain(|x|x.id!=id);
 if v.len()==n{return Err(err("Unknown color version"))}write_versiones(d,v)
}
#[cfg(test)]
mod versiones_tests{
 use super::*;
 #[test]
 fn guardar_activar_borrar_sobre_documento(){
  let (mut d,_)=migration::new_sequence("test").unwrap();
  // Sin capas: la versión guarda la pila vacía y activarla la deja vacía.
  guardar_version(&mut d,"v1","Base").unwrap();
  assert_eq!(versiones(&d).unwrap().len(),1);
  assert!(activar_version(&mut d,"v1").is_ok());
  assert!(activar_version(&mut d,"fantasma").is_err());
  // Reguardar el mismo id sustituye, no duplica.
  guardar_version(&mut d,"v1","Base 2").unwrap();
  assert_eq!(versiones(&d).unwrap()[0].name,"Base 2");
  borrar_version(&mut d,"v1").unwrap();
  assert!(versiones(&d).unwrap().is_empty());
  assert!(d.settings.get(VERSIONES_KEY).is_none(),"vacío = sin clave");
  assert!(guardar_version(&mut d,"mal id!","X").is_err());
 }
}

const FILM_KEY:&str="_edit_film_finish_v1";
#[derive(Clone,Debug,Default,Serialize,Deserialize,PartialEq,Eq)]
#[serde(default,deny_unknown_fields)]
pub struct FilmFinish{pub grain_ppm:u32,pub bloom_ppm:u32,pub halation_ppm:u32,pub threshold_ppm:u32,pub radius:u32,pub seed:u32}
impl FilmFinish{
 pub fn validate(&self)->Result<()>{if self.grain_ppm>200000||self.bloom_ppm>1000000||self.halation_ppm>1000000||self.threshold_ppm>1000000||self.radius>64||((self.bloom_ppm!=0||self.halation_ppm!=0)&&self.radius==0){return Err(err("Film finish out of bounds"))}Ok(())}
 pub fn apply(&self,style:&mut douno_linear_render::compositor::Style)->Result<()>{self.validate()?;style.optical.grain=self.grain_ppm as f32/1e6;style.optical.seed=self.seed as u64;style.spatial.bloom=self.bloom_ppm as f32/1e6;style.spatial.halation=self.halation_ppm as f32/1e6;style.spatial.threshold=self.threshold_ppm as f32/1e6;style.spatial.radius=self.radius.max(1)as usize;Ok(())}
}
pub(crate) fn film(d:&migration::Document)->Result<FilmFinish>{let f:FilmFinish=match d.settings.get(FILM_KEY){Some(v)=>serde_json::from_value(v.clone())?,None=>Default::default()};f.validate()?;Ok(f)}
pub(crate) fn set_film(d:&mut migration::Document,f:&FilmFinish)->Result<()>{f.validate()?;let s=d.settings.as_object_mut().ok_or("Invalid settings")?;if *f==FilmFinish::default(){s.remove(FILM_KEY);}else{s.insert(FILM_KEY.into(),serde_json::to_value(f)?);}Ok(())}
#[cfg(test)]mod film_tests{use super::*;#[test]fn film_controls_map_existing_engines(){let f=FilmFinish{grain_ppm:30000,bloom_ppm:200000,halation_ppm:100000,threshold_ppm:700000,radius:12,seed:42};let mut s=douno_linear_render::compositor::Style::default();f.apply(&mut s).unwrap();assert!(s.spatial.enabled()&&s.optical.grain==0.03&&s.optical.seed==42);assert!(FilmFinish{radius:65,..f}.validate().is_err());}}

const CAMERA_KEY:&str="_edit_camera_groups_v1";
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct CameraGroup{pub id:String,pub name:String,pub sources:Vec<String>,pub matrix_ppm:[[i32;3];3]}
impl CameraGroup{
 pub fn layer(&self)->Result<ColorLayer>{
  if self.id.is_empty()||self.id.len()>80||!self.id.bytes().all(|b|b.is_ascii_alphanumeric()||b"-_".contains(&b))||self.name.trim().is_empty()||self.name.len()>80||self.name.chars().any(char::is_control)||self.sources.is_empty()||self.sources.len()>256||self.sources.iter().any(|s|s.len()!=64||!s.bytes().all(|b|b.is_ascii_hexdigit()&&!b.is_ascii_uppercase())){return Err(err("Invalid camera group"))}
  VisualGrade{matrix_ppm:self.matrix_ppm,..Default::default()}.compile(1)
 }
}
pub(crate) fn cameras(d:&migration::Document)->Result<Vec<CameraGroup>>{
 let groups:Vec<CameraGroup>=match d.settings.get(CAMERA_KEY){Some(v)=>serde_json::from_value(v.clone())?,None=>vec![]};
 if groups.len()>32{return Err(err("Camera group budget"))}
 let mut ids=std::collections::BTreeSet::new();let mut sources=std::collections::BTreeSet::new();
 for g in &groups{g.layer()?;if !ids.insert(&g.id)||g.sources.iter().any(|s|!sources.insert(s)){return Err(err("Camera source may belong to only one group"))}}
 Ok(groups)
}
pub(crate) fn set_camera(d:&mut migration::Document,g:&CameraGroup)->Result<()>{
 g.layer()?;let mut groups=cameras(d)?;
 let old=groups.iter().find(|v|v.id==g.id);
 for t in &d.sequence.tracks{if t.role!=douno_core::project_v2::Role::Video{continue}for i in &t.items{if let douno_core::project_v2::Source::Media(s)=&i.source{if i.locked&&(g.sources.contains(s)||old.is_some_and(|v|v.sources.contains(s))){return Err(err("Camera group would modify locked clip"))}}}}
 for s in &g.sources{if !d.sequence.tracks.iter().filter(|t|t.role==douno_core::project_v2::Role::Video).flat_map(|t|&t.items).any(|i|matches!(&i.source,douno_core::project_v2::Source::Media(x) if x==s)){return Err(err("Camera group requires a source in sequence"))}}
 if let Some(i)=groups.iter().position(|v|v.id==g.id){groups[i]=g.clone()}else{groups.push(g.clone())}
 d.settings.as_object_mut().ok_or("Invalid settings")?.insert(CAMERA_KEY.into(),serde_json::to_value(groups)?);cameras(d)?;Ok(())
}
pub(crate) fn remove_camera(d:&mut migration::Document,id:&str)->Result<()>{
 let mut groups=cameras(d)?;let g=groups.iter().find(|g|g.id==id).ok_or("Unknown camera group")?;
 if d.sequence.tracks.iter().filter(|t|t.role==douno_core::project_v2::Role::Video).flat_map(|t|&t.items).any(|i|i.locked&&matches!(&i.source,douno_core::project_v2::Source::Media(s) if g.sources.contains(s))){return Err(err("Camera group would modify locked clip"))}
 groups.retain(|g|g.id!=id);let s=d.settings.as_object_mut().ok_or("Invalid settings")?;if groups.is_empty(){s.remove(CAMERA_KEY);}else{s.insert(CAMERA_KEY.into(),serde_json::to_value(groups)?);}Ok(())
}
pub(crate) fn apply_cameras(d:&migration::Document,style:&mut douno_linear_render::compositor::Style)->Result<()>{
 style.groups.clear();style.clip_groups.clear();
 for g in cameras(d)?{style.groups.insert(g.id.clone(),vec![g.layer()?]);
 for (index,item) in d.sequence.tracks.iter().filter(|t|t.role==douno_core::project_v2::Role::Video).flat_map(|t|&t.items).enumerate(){
 if matches!(&item.source,douno_core::project_v2::Source::Media(s) if g.sources.contains(s)){
  // Do not silently double-normalize a previously calibrated clip.
  if let Some(fx)=d.effects.get(&format!("color:{}",item.id)){let op:commands::Edit=serde_json::from_value(fx.parameters.clone())?;if let commands::Edit::SetColorProgram{program,..}=op{match program{douno_linear_render::color_program::Program::Sdr{nodes,..}=>{if nodes.iter().any(|n|matches!(n,douno_linear_render::color_program::GradeNode::Visual{grade,..} if grade.calibration_origin)){return Err(err("Remove individual calibration before assigning shared group"))}},_=>return Err(err("Camera groups currently require SDR"))}}}
  style.clip_groups.insert(index as u64+1,g.id.clone());
 }}
 }Ok(())
}

const SCENE_KEY:&str="_edit_scene_program_v1";
pub(crate) fn scene(d:&migration::Document)->Result<Option<douno_linear_render::scene_program::SceneProgram>>{
 let Some(v)=d.settings.get(SCENE_KEY)else{return Ok(None)};
 let p:douno_linear_render::scene_program::SceneProgram=serde_json::from_value(v.clone())?;
 p.prepare(0)?;
 let frames:u64=d.sequence.frames.try_into()?;
 if p.constraint_layers.iter().any(|l|l.goal.as_ref().is_some_and(|g|g.protected_track.iter().any(|k|k.frame>=frames)))||p.curves.iter().any(|c|c.keys.iter().any(|k|k.frame>=frames)||c.geometry_keys.iter().any(|k|k.frame>=frames)){return Err(err("Scene key outside sequence"))}
 if d.effects.values().any(|e|e.domain=="color_program_v1")||!read(d)?.is_empty()||d.settings.get(CAMERA_KEY).is_some()||film(d)?!=FilmFinish::default(){return Err(err("Remove legacy color grades before enabling CE2"))}
 Ok(Some(p))
}
pub(crate) fn set_scene(d:&mut migration::Document,v:Option<&serde_json::Value>)->Result<()>{
 let s=d.settings.as_object_mut().ok_or("Invalid settings")?;
 if let Some(v)=v{s.insert(SCENE_KEY.into(),v.clone());}else{s.remove(SCENE_KEY);}
 scene(d)?;Ok(())
}

const NODAL_KEY:&str="_edit_nodal_color_v1";
/// Grafo nodal de color de la secuencia (serial/paralelo/capa,
/// FP16/FP32, ACES): vive en el documento y entra por el journal
/// con undo/redo como el resto del color. El backend queda oculto:
/// la superficie es el grafo de nodos en lenguaje de color, sin
/// motores ni rutas. `None` = sin grafo nodal (no se inventa uno).
pub(crate) fn nodal(d:&migration::Document)->Result<Option<douno_linear_render::residencia::Grafo>>{
 let Some(v)=d.settings.get(NODAL_KEY)else{return Ok(None)};
 let g:douno_linear_render::residencia::Grafo=serde_json::from_value(v.clone())?;
 g.validar().map_err(err)?;
 Ok(Some(g))
}
pub(crate) fn set_nodal(d:&mut migration::Document,v:Option<&serde_json::Value>)->Result<()>{
 let s=d.settings.as_object_mut().ok_or("Invalid settings")?;
 if let Some(v)=v{s.insert(NODAL_KEY.into(),v.clone());}else{s.remove(NODAL_KEY);}
 nodal(d)?;Ok(())
}
/// Huella del grafo nodal vigente (digest para journal/QC).
pub fn nodal_huella(d:&migration::Document)->Result<Option<u64>>{Ok(nodal(d)?.map(|g|g.huella()))}
/// Ejecuta el grafo nodal sobre píxeles lineales premultiplicados
/// con la precisión declarada; sin grafo se abstiene nombrando,
/// nunca sustituye por otro grade en silencio.
pub fn aplicar_nodal(d:&migration::Document,pixeles:&mut Vec<douno_linear_render::compositor::Pixel>,ancho:&mut usize,alto:&mut usize,precision:douno_performance::planificador::Precision)->Result<f32>{
 let g=nodal(d)?.ok_or("Sin grafo nodal de color en la secuencia")?;
 if precision==douno_performance::planificador::Precision::Fp16{
  // FP16 nodal medido en CPU (cuantización por nodo declarada).
  return g.ejecutar_precision(pixeles,ancho,alto,precision).map_err(err);
 }
 // FP32: grafo completo residente, Roofline medido decide CPU/GPU
 // con backend oculto; sin adaptador real, abstención nombrada.
 let capacidad=pixeles.len();
 douno_linear_render::gpu::con_backend_residente(capacidad,|backend|{
  g.ejecutar_residente(pixeles,ancho,alto,backend)
   .map(|_|0.0f32)
   .map_err(|e|->Box<dyn std::error::Error+Send+Sync>{e.into()})
 }).map_err(|e|err(e.to_string()))
}

const PIPELINE_KEY:&str="_edit_color_pipeline_v1";
/// Pipeline de color de la secuencia sobre el motor `douno-color`
/// existente (trim HDR→SDR, scopes profesionales, reducción
/// temporal+bilateral, ACES/OCIO con ΔE2000 por etapa). Vive en el
/// documento y entra por el journal con undo/redo exacto, como el
/// grafo nodal, y se ejecuta como etapa final del render de
/// cuadros de secuencia (preview/proof/entrega, mismo motor que el
/// inspector). Todo opcional y declarado: sin pipeline, el
/// inspector se abstiene nombrando; nunca se inventa un trim.
#[derive(Clone,Debug,Default,Serialize,Deserialize,PartialEq)]
#[serde(default,deny_unknown_fields)]
pub struct PipelineColor{
 /// Trim HDR Rec.2020 (cd/m²) → SDR Rec.709 lineal. Sin trim, la
 /// salida del inspector es el HDR normalizado al blanco SDR
 /// (preservado, >1 sigue >1) y se declara `hdr_preservado`.
 #[serde(skip_serializing_if="Option::is_none")]pub trim:Option<TrimConfig>,
 /// Reducción de ruido temporal adaptativa + bilateral espacial en
 /// luz lineal normalizada al blanco SDR (antes del trim).
 #[serde(skip_serializing_if="Option::is_none")]pub reduccion:Option<ReduccionConfig>,
 /// Config OCIO (texto YAML del subconjunto declarado) y espacios
 /// src→dst evaluados sobre AP1 en la validación ACES/OCIO.
 #[serde(skip_serializing_if="Option::is_none")]pub ocio:Option<OcioConfig>,
 /// Precisión de la ruta lineal: "fp16" (binary16 real por etapa)
 /// o "fp32". Defecto fp32.
 #[serde(skip_serializing_if="Option::is_none")]pub precision:Option<String>,
 /// Presupuesto ΔE2000 máximo por etapa ACES/OCIO. Defecto 1.0.
 #[serde(skip_serializing_if="Option::is_none")]pub presupuesto_delta_e:Option<f64>,
}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq)]
#[serde(default,deny_unknown_fields)]
pub struct TrimConfig{pub blanco_sdr_nits:f64,pub rodilla_nits:f64,pub pico_contenido_nits:f64}
impl Default for TrimConfig{fn default()->Self{Self{blanco_sdr_nits:100.,rodilla_nits:80.,pico_contenido_nits:1000.}}}
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq)]
#[serde(default,deny_unknown_fields)]
pub struct ReduccionConfig{pub fuerza_temporal:f32,pub umbral_movimiento:f32,pub radio_espacial:usize,pub sigma_espacial:f32,pub sigma_rango:f32}
impl Default for ReduccionConfig{fn default()->Self{let p=douno_color::reduccion_ruido::ParamsRuido::default();Self{fuerza_temporal:p.fuerza_temporal,umbral_movimiento:p.umbral_movimiento,radio_espacial:p.radio_espacial,sigma_espacial:p.sigma_espacial,sigma_rango:p.sigma_rango}}}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OcioConfig{pub config_yaml:String,pub src:String,pub dst:String}
impl PipelineColor{
 /// Forma ejecutable del render de secuencia (misma configuración,
 /// un solo motor en `douno-linear-render::pipeline_color`).
 pub fn a_render(&self)->douno_linear_render::pipeline_color::PipelineColorRender{
  use douno_linear_render::pipeline_color as pc;
  pc::PipelineColorRender{
   trim:self.trim.map(|t|pc::TrimConfig{blanco_sdr_nits:t.blanco_sdr_nits,rodilla_nits:t.rodilla_nits,pico_contenido_nits:t.pico_contenido_nits}),
   reduccion:self.reduccion.map(|r|pc::ReduccionConfig{fuerza_temporal:r.fuerza_temporal,umbral_movimiento:r.umbral_movimiento,radio_espacial:r.radio_espacial,sigma_espacial:r.sigma_espacial,sigma_rango:r.sigma_rango}),
   ocio:self.ocio.as_ref().map(|o|pc::OcioConfig{config_yaml:o.config_yaml.clone(),src:o.src.clone(),dst:o.dst.clone()}),
   precision:self.precision.clone(),
   presupuesto_delta_e:self.presupuesto_delta_e,
  }
 }
 pub fn validate(&self)->Result<()>{self.a_render().validate()}
}
pub(crate) fn pipeline(d:&migration::Document)->Result<Option<PipelineColor>>{
 let Some(v)=d.settings.get(PIPELINE_KEY)else{return Ok(None)};
 let p:PipelineColor=serde_json::from_value(v.clone())?;p.validate()?;Ok(Some(p))
}
pub(crate) fn set_pipeline(d:&mut migration::Document,v:Option<&serde_json::Value>)->Result<()>{
 let s=d.settings.as_object_mut().ok_or("Invalid settings")?;
 if let Some(v)=v{s.insert(PIPELINE_KEY.into(),v.clone());}else{s.remove(PIPELINE_KEY);}
 pipeline(d)?;Ok(())
}
/// Informe medido del pipeline (inspector y render comparten tipo
/// y motor: lo que el inspector mide es lo que la entrega produce).
pub type InformeInspector=douno_linear_render::pipeline_color::InformePipeline;
/// Pipeline ejecutable del documento para el render de secuencia.
/// `None` = sin pipeline declarado (no se inventa un trim).
pub(crate) fn pipeline_render(d:&migration::Document)->Result<Option<douno_linear_render::pipeline_color::PipelineColorRender>>{
 Ok(pipeline(d)?.map(|p|p.a_render()))
}
/// Ejecuta el pipeline del documento sobre un cuadro HDR Rec.2020
/// lineal en cd/m² (inspector). El render de secuencia ejecuta la
/// misma función sobre el lienzo compuesto (`Engine::etapas_finales`).
pub fn aplicar_pipeline(d:&migration::Document,pixeles_2020_nits:&[[f64;3]],ancho:usize,estado:&mut douno_color::reduccion_ruido::EstadoTemporal)->Result<(Vec<[f32;3]>,InformeInspector)>{
 let p=pipeline(d)?.ok_or("Sin pipeline de color en la secuencia; no se inventa un trim")?;
 p.a_render().ejecutar(pixeles_2020_nits,ancho,estado,None)
}
