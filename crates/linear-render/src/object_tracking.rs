//! Seeded single-object appearance learning. Original bounded CPU implementation.
//! No class recognition, identity across cameras or pixel-accurate segmentation.
use douno_core::Result;
use serde::{Serialize,Deserialize};
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
pub struct Rect{pub x:usize,pub y:usize,pub w:usize,pub h:usize}
impl Rect{
 fn valid(self,w:usize,h:usize)->bool{self.w>=8&&self.h>=8&&self.x.checked_add(self.w).is_some_and(|x|x<=w)&&self.y.checked_add(self.h).is_some_and(|y|y<=h)}
 pub fn normalized(self,w:usize,h:usize)->[f32;4]{[self.x as f32/w as f32,self.y as f32/h as f32,self.w as f32/w as f32,self.h as f32/h as f32]}
 pub fn iou(self,b:Self)->f32{let i=(self.x+self.w).min(b.x+b.w).saturating_sub(self.x.max(b.x))*(self.y+self.h).min(b.y+b.h).saturating_sub(self.y.max(b.y));i as f32/(self.w*self.h+b.w*b.h-i).max(1)as f32}
 fn center(self)->[f32;2]{[self.x as f32+self.w as f32/2.,self.y as f32+self.h as f32/2.]}
}
#[derive(Clone)]
struct Feature{patch:[f32;192],hist:[f32;64]}
fn bin(p:&[u8])->usize{(p[0]as usize/64)*16+(p[1]as usize/64)*4+p[2]as usize/64}
fn feature(rgb:&[u8],w:usize,r:Rect)->Feature{
 let mut f=Feature{patch:[0.;192],hist:[0.;64]};
 for y in 0..8{for x in 0..8{let px=r.x+((2*x+1)*r.w/16).min(r.w-1);let py=r.y+((2*y+1)*r.h/16).min(r.h-1);let i=(py*w+px)*3;let p=&rgb[i..i+3];for k in 0..3{f.patch[(y*8+x)*3+k]=p[k]as f32/255.;}f.hist[bin(p)]+=1./64.;}}f
}
fn hist_sim(a:&[f32;64],b:&[f32;64])->f32{a.iter().zip(b).map(|(x,y)|x.min(*y)).sum::<f32>().clamp(0.,1.)}
fn similarity(a:&Feature,b:&Feature)->f32{let patch=1.-a.patch.iter().zip(b.patch).map(|(x,y)|(*x-y).abs()).sum::<f32>()/192.;0.65*patch+0.35*hist_sim(&a.hist,&b.hist)}
fn background(rgb:&[u8],w:usize,h:usize,r:Rect)->[f32;64]{let pad=(r.w.min(r.h)/2).max(4);let mut out=[0.;64];let mut n=0.;for y in r.y.saturating_sub(pad)..(r.y+r.h+pad).min(h){for x in r.x.saturating_sub(pad)..(r.x+r.w+pad).min(w){if x>=r.x&&x<r.x+r.w&&y>=r.y&&y<r.y+r.h{continue}out[bin(&rgb[(y*w+x)*3..][..3])]+=1.;n+=1.;}}if n>0.{for x in &mut out{*x/=n}}out}
#[derive(Clone,Copy,Debug,Serialize)]
pub struct Observation{pub rect:Option<Rect>,pub confidence:f32,pub margin:f32,pub state:&'static str,pub updated:bool}
pub struct Tracker{w:usize,h:usize,anchor:Feature,learned:Feature,bg:[f32;64],last:Rect,velocity:[f32;2],lost:u32}
impl Tracker{
 pub fn train(rgb:&[u8],w:usize,h:usize,r:Rect)->Result<Self>{
 if w>256||h>256||w.checked_mul(h).and_then(|n|n.checked_mul(3))!=Some(rgb.len())||!r.valid(w,h){return Err("Invalid object training geometry".into())}
 let anchor=feature(rgb,w,r);let bg=background(rgb,w,h,r);
 if bg.iter().sum::<f32>()<0.9||hist_sim(&anchor.hist,&bg)>0.85{return Err("Object appearance insufficiently distinct from surrounding pixels".into())}
 Ok(Self{w,h,learned:anchor.clone(),anchor,bg,last:r,velocity:[0.;2],lost:0})
 }
 fn rank(&self,r:Rect,f:&Feature)->f32{let anchor=similarity(&self.anchor,f);let adaptive=similarity(&self.learned,f);let fg=hist_sim(&self.anchor.hist,&f.hist);let bg=hist_sim(&self.bg,&f.hist);if anchor<0.72||fg-bg<0.12{return 0.}0.65*anchor+0.35*adaptive}
 pub fn step(&mut self,rgb:&[u8])->Result<Observation>{
 if rgb.len()!=self.w*self.h*3{return Err("Object frame size changed".into())}
 let center=self.last.center();let global=self.lost>0;let predicted=[center[0]+self.velocity[0],center[1]+self.velocity[1]];
 let mut candidates=Vec::new();
 for scale in [0.85f32,1.,1.18]{let w=((self.last.w as f32*scale).round()as usize).clamp(8,self.w);let h=((self.last.h as f32*scale).round()as usize).clamp(8,self.h);
 let radius=(self.last.w.max(self.last.h)*2).clamp(12,48)as f32;
 let (xmin,xmax,ymin,ymax)=if global{(0,self.w-w,0,self.h-h)}else{let x=predicted[0]-w as f32/2.;let y=predicted[1]-h as f32/2.;((x-radius).max(0.).min((self.w-w)as f32)as usize,(x+radius).max(0.).min((self.w-w)as f32)as usize,(y-radius).max(0.).min((self.h-h)as f32)as usize,(y+radius).max(0.).min((self.h-h)as f32)as usize)};
 for y in (ymin..=ymax).step_by(3).chain(std::iter::once(ymax)){for x in (xmin..=xmax).step_by(3).chain(std::iter::once(xmax)){let r=Rect{x,y,w,h};let score=self.rank(r,&feature(rgb,self.w,r));if score>0.{candidates.push((score,r));}}}
 }
 let order=|a:&(f32,Rect),b:&(f32,Rect)|b.0.total_cmp(&a.0).then_with(||{let d=|r:Rect|{let c=r.center();(c[0]-predicted[0]).powi(2)+(c[1]-predicted[1]).powi(2)};d(a.1).total_cmp(&d(b.1))});
 candidates.sort_by(order);
 if let Some((_,r))=candidates.first().copied(){for y in r.y.saturating_sub(3)..=(r.y+3).min(self.h-r.h){for x in r.x.saturating_sub(3)..=(r.x+3).min(self.w-r.w){let q=Rect{x,y,..r};let score=self.rank(q,&feature(rgb,self.w,q));if score>0.{candidates.push((score,q))}}}candidates.sort_by(order);}
 let (score,rect)=candidates.first().copied().unwrap_or((0.,self.last));let second=candidates.iter().find(|(_,r)|rect.iou(*r)<0.25).map(|x|x.0).unwrap_or(0.);let margin=score-second;
 if score<0.78||margin<0.055{self.lost=self.lost.saturating_add(1);self.velocity=[0.;2];return Ok(Observation{rect:None,confidence:score,margin,state:if score>=0.78{"ambiguous"}else{"lost"},updated:false})}
 let recovered=self.lost>0;let next=rect.center();self.velocity=if recovered{[0.;2]}else{[next[0]-center[0],next[1]-center[1]]};self.last=rect;self.lost=0;
 let updated=!recovered&&score>=0.90&&margin>=0.10;if updated{let f=feature(rgb,self.w,rect);for i in 0..192{self.learned.patch[i]=0.95*self.learned.patch[i]+0.05*f.patch[i]}for i in 0..64{self.learned.hist[i]=0.95*self.learned.hist[i]+0.05*f.hist[i]}}
 Ok(Observation{rect:Some(rect),confidence:score,margin,state:if recovered{"recovered"}else{"tracked"},updated})
 }
}
#[cfg(test)]mod tests{use super::*;
 fn scene(rects:&[Rect])->Vec<u8>{let mut a=vec![20;96*64*3];for r in rects{for y in r.y..r.y+r.h{for x in r.x..r.x+r.w{let i=(y*96+x)*3;a[i..i+3].copy_from_slice(&[220,if (x-r.x)*2<r.w{20}else{100},40]);}}}a}
 #[test]fn tracks_occlusion_and_recovers(){let a=Rect{x:12,y:20,w:16,h:16};let b=Rect{x:18,y:23,..a};let c=Rect{x:60,y:32,..a};let mut t=Tracker::train(&scene(&[a]),96,64,a).unwrap();assert!(t.step(&scene(&[b])).unwrap().rect.unwrap().iou(b)>0.65);assert!(t.step(&scene(&[])).unwrap().rect.is_none());let q=t.step(&scene(&[c])).unwrap();assert_eq!(q.state,"recovered");assert!(q.rect.unwrap().iou(c)>0.65);assert!(!q.updated);}
 #[test]fn duplicate_after_loss_rejected(){let a=Rect{x:12,y:20,w:16,h:16};let b=Rect{x:60,y:20,..a};let mut t=Tracker::train(&scene(&[a]),96,64,a).unwrap();assert!(t.step(&scene(&[])).unwrap().rect.is_none());let q=t.step(&scene(&[a,b])).unwrap();assert!(q.rect.is_none());assert!(!q.updated);}
 #[test]fn flat_seed_rejected(){assert!(Tracker::train(&scene(&[]),96,64,Rect{x:12,y:20,w:16,h:16}).is_err());}
}
