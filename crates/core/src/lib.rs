pub mod descriptor;
pub mod domain;
pub mod normalization;
pub mod project_v2;
pub mod tau;
pub mod time;
mod clock;
pub use clock::ClipTiming;
use serde::{Deserialize, Serialize};
/// Los dos espacios del editor final: **Luma** (rápido e intuitivo:
/// asistentes) y **DOUNO** (profesional: timeline multipista y
/// paneles expertos). Tipo único (paquete D 2026-12-31): antes
/// existían cuatro enums idénticos (`session::busqueda`,
/// `estabilidad::ux_abstraccion`, `superficie_mcp` y
/// `superficie_profesional::ModoEspacio`); ahora esos sitios
/// re-exportan este tipo, así un espacio de la paleta, del MCP y de
/// la superficie es el mismo valor y no una conversión. Conmutar no
/// toca el estado de ninguno. `EspacioDestino` (nucleos) sigue
/// aparte a propósito: añade `Ambos`, que no es un espacio.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Espacio {
    Luma,
    Douno,
}

impl Espacio {
    pub const TODOS: [Self; 2] = [Self::Luma, Self::Douno];

    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Luma => "Luma",
            Self::Douno => "DOUNO",
        }
    }
    /// Nombre visible; mismo texto que `etiqueta` (la búsqueda y el
    /// MCP lo llamaban así).
    pub fn nombre(self) -> &'static str {
        self.etiqueta()
    }
    pub fn descripcion(self) -> &'static str {
        match self {
            Self::Luma => {
                "Rápido e intuitivo: asistentes que montan por ti — anuncio, forma rápida, morphing y corrientes"
            }
            Self::Douno => {
                "El mejor profesional: timeline multipista y paneles expertos de efectos, movimiento, color, sonido y 3D"
            }
        }
    }
    /// Descripción corta que la superficie MCP ya publicaba; se
    /// conserva literal para no cambiar su salida JSON.
    pub fn descripcion_breve(self) -> &'static str {
        match self {
            Self::Luma => "rápido e intuitivo: asistentes, sin paneles expertos",
            Self::Douno => "profesional: catálogo completo, timeline y paneles expertos",
        }
    }
    pub fn otro(self) -> Self {
        match self {
            Self::Luma => Self::Douno,
            Self::Douno => Self::Luma,
        }
    }
    /// `luma`/`douno` sin importar mayúsculas; `None` si no es un
    /// espacio (cada superficie pone su error nombrado encima).
    pub fn desde_nombre(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "luma" => Some(Self::Luma),
            "douno" => Some(Self::Douno),
            _ => None,
        }
    }
}

use std::{collections::BTreeMap,path::PathBuf};
pub const SR: u64 = 48_000;
pub const SCHEMA: u32 = 1;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rational { pub num: u32, pub den: u32 }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span { pub start: u64, pub end: u64 }
impl Span { pub fn contains_interior(&self, t:u64)->bool { self.start<t && t<self.end } }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Beat { pub sample:u64, pub confidence:f32, pub downbeat_candidate:bool }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Energy { pub sample:u64, pub low:f32, pub mid:f32, pub high:f32, pub rms:f32 }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum SectionKind { BuildUp, Drop, Silence }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Section { pub span:Span, pub kind:SectionKind, pub confidence:f32 }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MusicMap { pub schema:u32, pub hash:String, pub analyzer:String, pub sample_rate:u64, pub duration:u64, pub bpm:Option<f32>, pub confidence:f32, pub meter_candidate:Option<u8>, pub beats:Vec<Beat>, pub energy:Vec<Energy>, pub sections:Vec<Section> }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Motion { pub sample:u64, pub difference:f32, pub brightness:f32 }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipMap { pub schema:u32, pub hash:String, pub analyzer:String, pub duration:u64, pub motion:Vec<Motion>, pub scene_candidates:Vec<u64>, pub voice_candidates:Vec<Span>, pub has_audio:bool }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asset { pub id:String, pub path:PathBuf, pub map:ClipMap }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip { pub id:u64, pub asset_id:String, pub start_frame:u64, pub frames:u64, pub source_start:u64, pub locked:bool }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track { pub id:u64, pub kind:TrackKind, pub clips:Vec<Clip> }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum TrackKind { Video, Audio }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputProfile { pub width:u32,pub height:u32,pub fps:Rational }
impl OutputProfile {
 pub fn samples_at(&self,frame:u64)->u64 { ((frame as u128 * SR as u128 * self.fps.den as u128)/self.fps.num as u128) as u64 }
 pub fn frame_at(&self,sample:u64)->u64 { ((sample as u128 * self.fps.num as u128 + SR as u128*self.fps.den as u128/2)/(SR as u128*self.fps.den as u128)) as u64 }
 pub fn validate(&self)->Result<()> {
    self.fps.validate()?;
    if self.width==0 || self.height==0 || self.width>7680 || self.height>4320 || !self.width.is_multiple_of(2) || !self.height.is_multiple_of(2) ||
       !matches!(self.fps.reduced(), Rational::FPS_24 | Rational::FPS_25 | Rational::FPS_30 | Rational::FPS_50 | Rational::FPS_60 |
                 Rational::FPS_23_976 | Rational::FPS_29_97 | Rational::FPS_59_94) {
        return Err("invalid dimensions or unsupported frame rate".into());
    }
    Ok(())
 }
 pub fn validate_compatible(&self)->Result<()> {
    self.validate()?;
    if !matches!(self.fps,Rational::FPS_24|Rational::FPS_30|Rational::FPS_60) {return Err("Compatible requires 24/30/60 integer fps".into());}
    Ok(())
 }
}

/// Valor tipado de parámetro de dominio (color/audio/motion/vfx/3d/
/// export/mezcla/subtítulos/meta...). Journalado con undo exacto vía
/// replay: nunca pérdida silenciosa.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag="t",rename_all="snake_case")]
pub enum ParamValue { Num{ v:f64 }, Bool{ v:bool }, Text{ v:String }, Nums{ v:Vec<f64> } }
impl ParamValue {
 pub fn validate(&self, domain:&str, name:&str)->Result<()>{
  let rango=|v:f64,lo:f64,hi:f64| if v.is_finite()&&(lo..=hi).contains(&v){Ok(())}else{Err(format!("param {domain}.{name}={v} fuera de [{lo},{hi}]").into())};
  // Esquema por (dominio,nombre): un nombre conocido en otro dominio
  // no hereda su rango ni su tipo.
  let numerico_conocido=matches!(name,"exposicion"|"exposure"|"ev"|"gain_db"|"ganancia_db"|"volumen_db"|"pan"|"paneo"|"opacidad"|"opacity"|"saturacion"|"saturation"|"contraste"|"contrast"|"temperatura"|"temperature"|"lufs"|"loudness_lufs");
  if numerico_conocido && !matches!(self,Self::Num{..}) {return Err(format!("param {domain}.{name} debe ser num").into());}
  match self {
   Self::Num{v}=>{
     if !v.is_finite()||v.abs()>1e9 {return Err("param num no finito o enorme".into());}
     match (domain,name) {
      ("color","exposicion")|("color","exposure")|("color","ev")=>rango(*v,-8.,8.),
      ("audio","gain_db")|("audio","ganancia_db")|("audio","volumen_db")|("mezcla","gain_db")=>rango(*v,-60.,24.),
      ("audio","pan")|("audio","paneo")|("mezcla","pan")=>rango(*v,-1.,1.),
      ("motion","opacidad")|("motion","opacity")|("vfx","opacidad")=>rango(*v,0.,1.),
      ("color","saturacion")|("color","saturation")|("color","contraste")|("color","contrast")=>rango(*v,0.,4.),
      ("color","temperatura")|("color","temperature")=>rango(*v,1000.,20000.),
      ("audio","lufs")|("audio","loudness_lufs")|("mezcla","lufs")=>rango(*v,-40.,0.),
      _ if numerico_conocido=>Err(format!("param {name} no pertenece al dominio {domain}").into()),
      _=>Ok(())
     }
   },
   Self::Bool{..}=>Ok(()),
   Self::Text{v}=>if v.chars().count()<=4096&&!v.chars().any(|c|c.is_control()&&c!='\n'){Ok(())}else{Err("param text invalido".into())},
   Self::Nums{v}=>if v.len()<=1024&&v.iter().all(|x|x.is_finite()&&x.abs()<=1e9){Ok(())}else{Err("param nums invalido".into())},
  }
 }
}
pub fn validate_param_key(domain:&str,target:&str,name:&str)->Result<()>{
 const DOMINIOS:&[&str]=&["color","audio","motion","vfx","3d","export","mezcla","subtitulos","meta","intent","memoria","eval","plan","perception","sem","ref","research","cap","budget","rev","exec","timeline","proyecto"];
 if !DOMINIOS.contains(&domain){return Err(format!("dominio de parametro desconocido: {domain}").into());}
 for (etiqueta,v,max) in [("target",target,256usize),("name",name,128)]{
  if v.is_empty()||v.chars().count()>max||v.chars().any(|c|c.is_control()||c=='/'||c=='\\'||c=='|'){return Err(format!("param {etiqueta} invalido").into());}
 }
 Ok(())
}
pub fn param_key(domain:&str,target:&str,name:&str)->String{format!("{domain}|{target}|{name}")}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag="op",rename_all="snake_case")]
pub enum Command { Insert{track:u64,clip:Clip}, Remove{track:u64,id:u64}, Move{track:u64,id:u64,start_frame:u64}, Trim{track:u64,id:u64,source_start:u64,frames:u64}, Split{track:u64,id:u64,at_frame:u64,new_id:u64}, Lock{track:u64,id:u64,locked:bool}, AddTrack{id:u64,kind:TrackKind}, RippleTrim{track:u64,id:u64,delta_frames:i64}, Roll{track:u64,left:u64,right:u64,delta_frames:i64}, Slip{track:u64,id:u64,delta_frames:i64}, Slide{track:u64,left:u64,id:u64,right:u64,delta_frames:i64}, SetParam{domain:String,target:String,name:String,value:Option<ParamValue>} }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project { pub schema:u32,pub seed:u64,pub tone:String,pub profile:OutputProfile,pub music:PathBuf,pub music_map:MusicMap,pub assets:Vec<Asset>,pub tracks:Vec<Track>,pub commands:Vec<Command>,pub notes:Vec<String>,#[serde(default)] pub params:BTreeMap<String,ParamValue> }
#[cfg(test)] mod tests { use super::*; #[test] fn time_roundtrip(){let p=OutputProfile{width:1920,height:1080,fps:Rational{num:30,den:1}}; assert_eq!(p.samples_at(900),1_440_000); assert_eq!(p.frame_at(1_440_000),900); } }

pub mod semantic;

pub mod filmcraft_timecode;
