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
  if self.id.is_empty()||self.id.len()>128||!self.id.bytes().all(|b|b.is_ascii_alphanumeric()||b"-_:".contains(&b))||self.name.is_empty()||self.name.chars().count()>80||self.name.chars().any(char::is_control)||self.start>=self.end||self.end>frames{return Err(err("Invalid color adjustment interval or identity"))}
  if self.grade.spatial.is_some(){return Err(err("Source-space color masks cannot be copied to a sequence adjustment"))}let mut layer=self.grade.compile(self.end-self.start)?;
  layer.name=self.name.clone();layer.start_frame=self.start;layer.end_frame=Some(self.end);layer.enabled=self.enabled;
  // Existing mask tracking expects global frame positions for global layers.
  for k in &mut layer.mask_keys{k.frame=k.frame.checked_add(self.start).ok_or("Color adjustment key overflow")?;}
  if !layer.validate(){return Err(err("Invalid timeline color adjustment"))}Ok(layer)
 }
}
pub(crate) fn read(d:&migration::Document)->Result<Vec<Adjustment>>{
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
pub(crate) fn layers(d:&migration::Document)->Result<Vec<ColorLayer>>{let frames=d.sequence.frames.try_into()?;read(d)?.iter().map(|a|a.compile(frames)).collect()}
pub(crate) fn changed(a:&migration::Document,b:&migration::Document)->bool{a.settings.get(KEY)!=b.settings.get(KEY)||a.settings.get(FILM_KEY)!=b.settings.get(FILM_KEY)}
#[cfg(test)]mod tests{use super::*;
 #[test]fn bounded_non_destructive_layer(){let a=Adjustment{id:"grade:one".into(),name:"Exposure".into(),start:2,end:4,enabled:true,grade:VisualGrade{exposure_milli_ev:500,..Default::default()}};let l=a.compile(6).unwrap();assert!(l.active(1).is_none()&&l.active(2).is_some()&&l.active(3).is_some()&&l.active(4).is_none());assert!(a.compile(3).is_err());}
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
