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
pub(crate) fn changed(a:&migration::Document,b:&migration::Document)->bool{a.settings.get(SCENE_KEY)!=b.settings.get(SCENE_KEY)||a.settings.get(KEY)!=b.settings.get(KEY)||a.settings.get(FILM_KEY)!=b.settings.get(FILM_KEY)||a.settings.get(CAMERA_KEY)!=b.settings.get(CAMERA_KEY)||a.settings.get(NODAL_KEY)!=b.settings.get(NODAL_KEY)||a.settings.get(PIPELINE_KEY)!=b.settings.get(PIPELINE_KEY)}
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
/// grafo nodal. Todo opcional y declarado: sin pipeline, el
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
 fn params_trim(&self)->douno_color::hdr_sdr::ParametrosTrim{
  let t=self.trim.unwrap_or_default();
  douno_color::hdr_sdr::ParametrosTrim{blanco_sdr_nits:t.blanco_sdr_nits,rodilla_nits:t.rodilla_nits,pico_contenido_nits:t.pico_contenido_nits}
 }
 fn precision(&self)->Result<douno_color::validacion_evolucion::Precision>{
  use douno_color::validacion_evolucion::Precision;
  match self.precision.as_deref(){None|Some("fp32")=>Ok(Precision::F32),Some("fp16")=>Ok(Precision::Fp16),Some(otro)=>Err(err(format!("Precisión de pipeline no soportada: {otro} (fp16|fp32)")))}
 }
 pub fn validate(&self)->Result<()>{
  self.params_trim().validar().map_err(err)?;
  self.precision()?;
  if let Some(r)=&self.reduccion{
   let p=douno_color::reduccion_ruido::ParamsRuido{fuerza_temporal:r.fuerza_temporal,umbral_movimiento:r.umbral_movimiento,radio_espacial:r.radio_espacial,sigma_espacial:r.sigma_espacial,sigma_rango:r.sigma_rango};
   if !p.valida(){return Err(err("Parámetros de reducción de ruido fuera de rango"))}
  }
  if let Some(o)=&self.ocio{
   if o.config_yaml.len()>256*1024||o.src.is_empty()||o.dst.is_empty(){return Err(err("Config OCIO fuera de presupuesto o sin espacios"))}
   let config=douno_color::ciencia::parse_config_ocio(&o.config_yaml).map_err(err)?;
   if config.espacio(&o.src).is_none()||config.espacio(&o.dst).is_none(){return Err(err("Espacio OCIO src/dst desconocido en la config"))}
  }
  if let Some(p)=self.presupuesto_delta_e{if !p.is_finite()||p<=0.{return Err(err("Presupuesto ΔE2000 debe ser finito y positivo"))}}
  Ok(())
 }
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
/// Informe del inspector: todo medido, nada asumido. Los scopes van
/// sobre señal sRGB codificada desde la salida lineal (dominio
/// declarado de `medir_scopes`); el HDR de entrada no se toca.
#[derive(Debug,Serialize)]
pub struct InformeInspector{
 pub precision:String,
 pub hdr_preservado:bool,
 pub trim:Option<douno_color::hdr_sdr::InformeTrim>,
 pub reduccion_sigma_antes:Option<f64>,
 pub reduccion_sigma_despues:Option<f64>,
 pub error_cuantizacion_max:f64,
 pub scopes:douno_color::scopes_pro::ScopesPro,
 pub aces_ocio:douno_color::validacion_evolucion::InformeValidacion,
 pub equivalencia_preview_export:douno_color::validacion_evolucion::InformeEquivalencia,
}
/// Ejecuta el pipeline del documento sobre un cuadro HDR Rec.2020
/// lineal en cd/m² y devuelve la salida lineal (SDR 709 con trim, o
/// HDR normalizado preservado sin trim) más el informe del
/// inspector. `estado` es el estado temporal de la reducción entre
/// cuadros (continuidad; reiniciarlo declara un corte).
pub fn aplicar_pipeline(d:&migration::Document,pixeles_2020_nits:&[[f64;3]],ancho:usize,estado:&mut douno_color::reduccion_ruido::EstadoTemporal)->Result<(Vec<[f32;3]>,InformeInspector)>{
 let p=pipeline(d)?.ok_or("Sin pipeline de color en la secuencia; no se inventa un trim")?;
 if ancho==0||pixeles_2020_nits.is_empty()||!pixeles_2020_nits.len().is_multiple_of(ancho){return Err(err("Geometría de cuadro inválida para el inspector"))}
 let trim_params=p.params_trim();
 // Luz lineal normalizada al blanco SDR: HDR > blanco sigue > 1.
 let mut lineal:Vec<[f32;3]>=pixeles_2020_nits.iter().map(|px|px.map(|v|(v/trim_params.blanco_sdr_nits) as f32)).collect();
 if lineal.iter().flatten().any(|v|!v.is_finite()){return Err(err("Píxel HDR no finito; no se recorta en silencio"))}
 let sigma_antes=p.reduccion.as_ref().and_then(|_|douno_color::reduccion_ruido::estimar_sigma_ruido(&lineal,ancho));
 if let Some(r)=&p.reduccion{
  let params=douno_color::reduccion_ruido::ParamsRuido{fuerza_temporal:r.fuerza_temporal,umbral_movimiento:r.umbral_movimiento,radio_espacial:r.radio_espacial,sigma_espacial:r.sigma_espacial,sigma_rango:r.sigma_rango};
  if !douno_color::reduccion_ruido::reducir(&mut lineal,ancho,&params,estado){return Err(err("Reducción temporal+bilateral rechazó el cuadro"))}
 }
 let sigma_despues=p.reduccion.as_ref().and_then(|_|douno_color::reduccion_ruido::estimar_sigma_ruido(&lineal,ancho));
 // Cuantización de la ruta declarada (FP16 real / FP32), medida.
 let precision=p.precision()?;
 let mut error_max=0f64;
 if precision==douno_color::validacion_evolucion::Precision::Fp16{
  for px in &mut lineal{for v in px.iter_mut(){let q=douno_color::half::F16::from_f32(*v).to_f32();error_max=error_max.max((*v as f64-q as f64).abs());*v=q;}}
 }
 // Trim HDR→SDR sobre los nits ya reducidos/cuantizados, o HDR
 // normalizado preservado si no hay trim declarado.
 let (salida,informe_trim,hdr_preservado)=if p.trim.is_some(){
  let nits:Vec<[f64;3]>=lineal.iter().map(|px|px.map(|v|v as f64*trim_params.blanco_sdr_nits)).collect();
  let (sdr,informe)=douno_color::hdr_sdr::trim_hdr_a_sdr(&nits,&trim_params).map_err(err)?;
  (sdr.iter().map(|px|px.map(|v|v as f32)).collect::<Vec<_>>(),Some(informe),false)
 }else{(lineal.clone(),None,true)};
 // Scopes profesionales sobre señal sRGB de la salida lineal.
 let senal:Vec<[f32;3]>=salida.iter().map(|px|px.map(douno_linear_render::compositor::encode_srgb)).collect();
 let scopes=douno_color::scopes_pro::medir_scopes(&senal,ancho,&douno_color::scopes_pro::ConfigScopes::default()).ok_or("Scopes rechazaron el cuadro")?;
 // ACES/OCIO ΔE2000 por etapa + equivalencia preview/export.
 let ocio=p.ocio.as_ref().map(|o|{
  let config=douno_color::ciencia::parse_config_ocio(&o.config_yaml).map_err(err)?;
  Ok::<_,Box<dyn std::error::Error+Send+Sync>>((config,douno_color::ciencia::TransformacionOcio::Espacio{src:o.src.clone(),dst:o.dst.clone()}))
 }).transpose()?;
 let presupuesto=douno_color::validacion_evolucion::PresupuestoError{max_por_etapa:p.presupuesto_delta_e.unwrap_or(1.0),..Default::default()};
 let carta=douno_color::validacion_evolucion::carta_referencia();
 let sin_resolver=|_:&str|None;
 let aces_ocio=douno_color::validacion_evolucion::validar_pipeline_aces_ocio(&carta,precision,ocio.as_ref().map(|(c,t)|(c,t)),&sin_resolver,&presupuesto).map_err(|e|err(e.to_string()))?;
 let equivalencia=douno_color::validacion_evolucion::equivalencia_preview_export(&carta,ocio.as_ref().map(|(c,t)|(c,t)),&sin_resolver,presupuesto.max_por_etapa).map_err(|e|err(e.to_string()))?;
 Ok((salida,InformeInspector{
  precision:match precision{douno_color::validacion_evolucion::Precision::Fp16=>"fp16".into(),_=>"fp32".into()},
  hdr_preservado,trim:informe_trim,
  reduccion_sigma_antes:sigma_antes,reduccion_sigma_despues:sigma_despues,
  error_cuantizacion_max:error_max,scopes,aces_ocio,equivalencia_preview_export:equivalencia,
 }))
}
