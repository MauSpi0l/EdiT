//! Color-only source-space coverage. Reuses exact alpha RLE, closed-form
//! matting and surface tracking. No alteration of compositing opacity.
use crate::{raster_mask::{RasterMask,from_alpha16},surface_tracking::Anchor};
use serde::{Serialize,Deserialize};
use douno_core::Result;
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Selection{pub start_frame:u64,pub hold:bool,pub invert:bool,pub masks:Vec<RasterMask>}
impl Selection{
 pub fn valid(&self)->bool{
  !self.masks.is_empty()&&self.masks.len()<=120&&(!self.hold||self.masks.len()==1&&self.start_frame==0)&&self.start_frame.checked_add(self.masks.len()as u64).is_some()&&self.masks.iter().map(|m|m.runs_hex.len()).sum::<usize>()<=48000&&self.masks.iter().all(|m|m.width==self.masks[0].width&&m.height==self.masks[0].height&&m.valid())
 }
 pub fn fits(&self,frames:u64)->bool{self.valid()&&frames>0&&(self.hold||self.start_frame+self.masks.len()as u64<=frames)}
 pub fn at(&self,frame:u64)->Option<&RasterMask>{if self.hold{self.masks.first()}else{self.masks.get(usize::try_from(frame.checked_sub(self.start_frame)?).ok()?)}}
}
#[derive(Debug,Serialize)]
pub struct Evidence{pub frame:u64,pub state:&'static str,pub inliers:usize,pub selected:usize,pub patches:u64,pub residual:Option<f64>,pub coverage_ppm:u32}
#[derive(Debug,Serialize)]
pub struct Proposal{pub selection:Selection,pub evidence:Vec<Evidence>,pub requested:usize,pub stopped_at:Option<u64>}
fn gray(rgb:&[u8])->Vec<u8>{rgb.chunks_exact(3).map(|p|((77*p[0]as u32+150*p[1]as u32+29*p[2]as u32+128)>>8)as u8).collect()}
fn area(a:&[u16])->u32{(a.iter().map(|&x|x as u64).sum::<u64>()*1000000/(a.len()as u64*65535))as u32}
fn matte(rgb:&[u8],w:usize,h:usize,trimap:Vec<u8>)->Result<(Vec<u16>,f64)>{
 if trimap.len()!=w*h||!trimap.iter().all(|v|matches!(v,0|128|255))||!trimap.contains(&0)||!trimap.contains(&255){return Err("Selection requires both foreground and background".into())}
 if !trimap.contains(&128){return Ok((trimap.into_iter().map(|v|u16::from(v)*257).collect(),0.))}
 let q=crate::matte::Request{width:w,height:h,transfer:douno_color::Transfer::Bt709,rgb16:rgb.chunks_exact(3).map(|p|[u16::from(p[0])*257,u16::from(p[1])*257,u16::from(p[2])*257]).collect(),trimap};
 let v=crate::matte::solve(&q)?;
 if !v.relative_residual.is_finite()||v.relative_residual>1e-6{return Err("Matte residual exceeded".into())}Ok((v.alpha16,v.relative_residual))
}
fn edges(mask:&[u8],w:usize,h:usize)->Vec<u8>{
 (0..mask.len()).map(|i|{let(x,y)=(i%w,i/w);let v=mask[i];if (y.saturating_sub(1)..=(y+1).min(h-1)).any(|j|(x.saturating_sub(1)..=(x+1).min(w-1)).any(|k|mask[j*w+k]!=v)){128}else{v*255}}).collect()
}
fn iou(a:&[u8],b:&[u8])->f64{let(mut i,mut u)=(0,0);for(&a,&b)in a.iter().zip(b){i+=usize::from(a==1&&b==1);u+=usize::from(a==1||b==1);}i as f64/u.max(1)as f64}
/// Start from an explicitly reviewed trimap. Each subsequent frame requires
/// geometric evidence and a consistent refined matte. No implicit hold on loss.
pub fn propose(rgb:&[Vec<u8>],w:usize,h:usize,start:u64,trimap:Vec<u8>,hold:bool,invert:bool)->Result<Proposal>{
 if w.min(h)<3||w.max(h)>192||rgb.is_empty()||rgb.len()>12||(hold&&rgb.len()!=1)||rgb.iter().any(|p|p.len()!=w*h*3){return Err("Spatial selection budget".into())}
 let (alpha,residual)=matte(&rgb[0],w,h,trimap)?;
 propagate(rgb,w,h,start,alpha,hold,invert,Some(residual))
}
/// Preserve an explicitly reviewed provider alpha seed bit-for-bit.
pub fn propagate_reviewed(rgb:&[Vec<u8>],w:usize,h:usize,start:u64,mask:&RasterMask,invert:bool)->Result<Proposal>{
 if w.min(h)<3||w.max(h)>192||rgb.is_empty()||rgb.len()>12||rgb.iter().any(|p|p.len()!=w*h*3)||mask.width!=w||mask.height!=h{return Err("Reviewed seed geometry mismatch".into())}
 let alpha=mask.decode().ok_or("Invalid reviewed seed")?;
 if !alpha.iter().any(|v|*v>=32768)||!alpha.iter().any(|v|*v<32768){return Err("Reviewed seed must contain foreground and background".into())}
 propagate(rgb,w,h,start,alpha,false,invert,None)
}
fn propagate(rgb:&[Vec<u8>],w:usize,h:usize,start:u64,mut alpha:Vec<u16>,hold:bool,invert:bool,residual:Option<f64>)->Result<Proposal>{
 let first=from_alpha16(w,h,&alpha).ok_or("Selection exceeds RLE budget")?;
 let mut selection=Selection{start_frame:if hold{0}else{start},hold,invert,masks:vec![first]};
 let mut evidence=vec![Evidence{frame:start,state:"reviewed_seed",inliers:0,selected:0,patches:0,residual,coverage_ppm:area(&alpha)}];let mut stopped_at=None;
 for i in 1..rgb.len(){
  let frame=start.checked_add(i as u64).ok_or("Selection frame overflow")?;
  let previous:Vec<u8>=alpha.iter().map(|&v|u8::from(v>=32768)).collect();
  // Exact equal source pixels can retain the same reviewed matte without
  // another estimate. Equality is bytewise, not a perceptual assumption.
  if rgb[i]==rgb[i-1]{
   selection.masks.push(selection.masks.last().unwrap().clone());
   if !selection.valid(){selection.masks.pop();stopped_at=Some(frame);break}
   evidence.push(Evidence{frame,state:"exact_reuse",inliers:0,selected:0,patches:0,residual:None,coverage_ppm:area(&alpha)});continue
  }
  let before=gray(&rgb[i-1]);let after=gray(&rgb[i]);
  let Ok(anchor)=Anchor::prepare_dense(&before,&previous,w,h)else{stopped_at=Some(frame);break};
  let Ok((s,_))=anchor.propagate_adaptive(&after,8)else{stopped_at=Some(frame);break};
  let Some(binary)=s.mask else{stopped_at=Some(frame);break};
  if s.inliers<6||s.inliers*100<s.selected*65{stopped_at=Some(frame);break}
  let Ok((refined,residual))=matte(&rgb[i],w,h,edges(&binary,w,h))else{stopped_at=Some(frame);break};
  let threshold:Vec<_>=refined.iter().map(|&v|u8::from(v>=32768)).collect();
  if iou(&binary,&threshold)<0.95{stopped_at=Some(frame);break}
  let Some(mask)=from_alpha16(w,h,&refined)else{stopped_at=Some(frame);break};
  selection.masks.push(mask);if !selection.valid(){selection.masks.pop();stopped_at=Some(frame);break}
  alpha=refined;evidence.push(Evidence{frame,state:"tracked_refined",inliers:s.inliers,selected:s.selected,patches:s.tested_patches,residual:Some(residual),coverage_ppm:area(&alpha)});
 }
 if !selection.valid(){return Err("Selection storage budget".into())}
 Ok(Proposal{selection,evidence,requested:rgb.len(),stopped_at})
}
#[cfg(test)]mod tests{use super::*;
 fn seed()->(Vec<u8>,Vec<u8>){let mut rgb=vec![32;24*24*3];let mut t=vec![0;24*24];for y in 6..18{for x in 6..18{t[y*24+x]=255;rgb[(y*24+x)*3..(y*24+x)*3+3].fill(180)}}(rgb,t)}
 #[test]fn exact_reuse_and_missing_frames(){let(a,t)=seed();let p=propose(&[a.clone(),a],24,24,4,t,false,false).unwrap();assert!(p.stopped_at.is_none());assert_eq!(p.evidence[1].state,"exact_reuse");assert!(p.selection.at(3).is_none()&&p.selection.at(4).is_some()&&p.selection.at(5).is_some()&&p.selection.at(6).is_none());assert!(p.selection.fits(6));assert!(!p.selection.fits(5));}
 #[test]fn loss_abstains(){let(a,t)=seed();let p=propose(&[a,vec![0;24*24*3]],24,24,0,t,false,true).unwrap();assert_eq!(p.stopped_at,Some(1));assert!(p.selection.at(1).is_none());}
 #[test]fn invalid_seed(){let(a,_)=seed();assert!(propose(&[a],24,24,0,vec![128;24*24],false,false).is_err())}
}

#[cfg(test)]mod color_contract{
 use super::*;use crate::color_program::{VisualGrade,GradeNode,Program};
 fn compiled(invert:bool)->crate::color_program::Compiled{
  let m=from_alpha16(3,3,&[0,0,0,0,32768,65535,0,0,0]).unwrap();
  let g=VisualGrade{exposure_milli_ev:600,spatial:Some(Selection{start_frame:1,hold:false,invert,masks:vec![m]}),..Default::default()};
  Program::Sdr{nodes:vec![GradeNode::Visual{input:0,grade:Box::new(g)}],output:1,lut_cube:None}.compile(3).unwrap()
 }
 #[test]fn color_only_exact_exclusion_and_fractional_alpha(){
  let x=[0.15,0.23,0.32];let p=compiled(false);let a=p.prepare(1);let full=a.apply(x,5./6.,0.5);let half=a.apply(x,0.5,0.5);
  assert_ne!(full,x);assert_eq!(a.apply(x,1./6.,1./6.),x);
  for i in 0..3{assert!((half[i]-(x[i]+(full[i]-x[i])*32768./65535.)).abs()<1e-6)}
  for f in [0,2]{assert_eq!(p.prepare(f).apply(x,0.5,0.5),x)}
  let inv=compiled(true);assert_eq!(inv.prepare(1).apply(x,5./6.,0.5),x);assert_ne!(inv.prepare(1).apply(x,1./6.,1./6.),x);
  assert_eq!(inv.prepare(2).apply(x,0.5,0.5),x);
 }
 #[test]fn serialization_and_range(){
  let m=from_alpha16(3,3,&[0,0,0,0,65535,0,0,0,0]).unwrap();let s=Selection{start_frame:2,hold:false,invert:false,masks:vec![m]};
  let g=VisualGrade{spatial:Some(s),..Default::default()};let loaded:VisualGrade=serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();assert_eq!(g,loaded);assert!(loaded.compile(2).is_err());assert!(loaded.compile(3).is_ok());
 }
}

#[cfg(test)]mod provider_tests{use super::*;#[test]fn exact_seed_retained_and_reused(){let mut a=vec![0u16;64];a[27]=65535;a[28]=32768;let m=from_alpha16(8,8,&a).unwrap();let rgb=vec![vec![50;192];2];let p=propagate_reviewed(&rgb,8,8,2,&m,false).unwrap();assert_eq!(p.selection.masks[0].decode().unwrap(),a);assert_eq!(p.selection.masks[0],p.selection.masks[1]);}}
