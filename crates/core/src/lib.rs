pub mod descriptor;
pub mod domain;
pub mod normalization;
pub mod project_v2;
pub mod tau;
pub mod time;
mod clock;
pub use clock::ClipTiming;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag="op",rename_all="snake_case")]
pub enum Command { Insert{track:u64,clip:Clip}, Remove{track:u64,id:u64}, Move{track:u64,id:u64,start_frame:u64}, Trim{track:u64,id:u64,source_start:u64,frames:u64}, Split{track:u64,id:u64,at_frame:u64,new_id:u64}, Lock{track:u64,id:u64,locked:bool}, AddTrack{id:u64,kind:TrackKind}, RippleTrim{track:u64,id:u64,delta_frames:i64}, Roll{track:u64,left:u64,right:u64,delta_frames:i64}, Slip{track:u64,id:u64,delta_frames:i64}, Slide{track:u64,left:u64,id:u64,right:u64,delta_frames:i64} }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project { pub schema:u32,pub seed:u64,pub tone:String,pub profile:OutputProfile,pub music:PathBuf,pub music_map:MusicMap,pub assets:Vec<Asset>,pub tracks:Vec<Track>,pub commands:Vec<Command>,pub notes:Vec<String> }
#[cfg(test)] mod tests { use super::*; #[test] fn time_roundtrip(){let p=OutputProfile{width:1920,height:1080,fps:Rational{num:30,den:1}}; assert_eq!(p.samples_at(900),1_440_000); assert_eq!(p.frame_at(1_440_000),900); } }

pub mod semantic;

pub mod filmcraft_timecode;
