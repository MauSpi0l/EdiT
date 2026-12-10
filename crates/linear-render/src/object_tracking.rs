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
/// Shared bounded appearance memory. Anchor remains immutable; callers own update gates.
#[derive(Clone)]
pub(crate) struct Appearance{anchor:Feature,learned:Feature,examples:Vec<Feature>}
impl Appearance{
 pub(crate) fn train(rgb:&[u8],w:usize,h:usize,r:Rect)->Option<Self>{if w.checked_mul(h)?.checked_mul(3)?!=rgb.len()||!r.valid(w,h){return None}let anchor=feature(rgb,w,r);Some(Self{learned:anchor.clone(),anchor,examples:vec![]})}
 fn adaptive_similarity(&self,f:&Feature)->f32{let mean=similarity(&self.learned,f);let exemplar=self.examples.iter().map(|p|similarity(p,f)).fold(mean,f32::max);0.8*mean+0.2*exemplar}
 pub(crate) fn score(&self,rgb:&[u8],w:usize,h:usize,r:Rect)->Option<f32>{if w.checked_mul(h)?.checked_mul(3)?!=rgb.len()||!r.valid(w,h){return None}let f=feature(rgb,w,r);Some(0.65*similarity(&self.anchor,&f)+0.35*self.adaptive_similarity(&f))}
 pub(crate) fn update(&mut self,rgb:&[u8],w:usize,h:usize,r:Rect)->bool{if w.checked_mul(h).and_then(|n|n.checked_mul(3))!=Some(rgb.len())||!r.valid(w,h){return false}let f=feature(rgb,w,r);let anchor=similarity(&self.anchor,&f);if anchor<0.90||0.65*anchor+0.35*self.adaptive_similarity(&f)<0.90{return false}
 // Keep four diverse, individually anchor-verified appearances. FIFO on novelty only;
 // callers still gate on geometry and margins and never update on recovery.
 if std::iter::once(&self.anchor).chain(self.examples.iter()).all(|e|similarity(e,&f)<0.97){if self.examples.len()==4{self.examples.remove(0);}self.examples.push(f.clone());}for i in 0..192{self.learned.patch[i]=0.95*self.learned.patch[i]+0.05*f.patch[i]}for i in 0..64{self.learned.hist[i]=0.95*self.learned.hist[i]+0.05*f.hist[i]}true}
}
pub struct Tracker{w:usize,h:usize,appearance:Appearance,bg:[f32;64],last:Rect,velocity:[f32;2],lost:u32,learning_hold:u8}
impl Tracker{
 pub fn train(rgb:&[u8],w:usize,h:usize,r:Rect)->Result<Self>{
 if w>256||h>256||w.checked_mul(h).and_then(|n|n.checked_mul(3))!=Some(rgb.len())||!r.valid(w,h){return Err("Invalid object training geometry".into())}
 let anchor=feature(rgb,w,r);let bg=background(rgb,w,h,r);
 if bg.iter().sum::<f32>()<0.9||hist_sim(&anchor.hist,&bg)>0.85{return Err("Object appearance insufficiently distinct from surrounding pixels".into())}
 Ok(Self{w,h,appearance:Appearance{learned:anchor.clone(),anchor,examples:vec![]},bg,last:r,velocity:[0.;2],lost:0,learning_hold:0})
 }
 fn rank(&self,r:Rect,f:&Feature,rgb:&[u8])->f32{let anchor=similarity(&self.appearance.anchor,f);let adaptive=self.appearance.adaptive_similarity(f);let fg=hist_sim(&self.appearance.anchor.hist,&f.hist);let bg=hist_sim(&self.bg,&f.hist);if anchor<0.72||fg-bg<0.12{return 0.}
 // The immediate exterior should differ from the object. This discourages
 // scale collapse into a small interior patch of the same color.
 let mut ring=[0.;64];let mut n=0.;let mut add=|x:usize,y:usize|{ring[bin(&rgb[(y*self.w+x)*3..][..3])]+=1.;n+=1.;};
 for i in 0..8{let x=r.x+(2*i+1)*r.w/16;let y=r.y+(2*i+1)*r.h/16;if r.y>0{add(x,r.y-1)}if r.y+r.h<self.h{add(x,r.y+r.h)}if r.x>0{add(r.x-1,y)}if r.x+r.w<self.w{add(r.x+r.w,y)}}
 if n>0.{for x in &mut ring{*x/=n}}
 let boundary=if n>0.{1.-hist_sim(&self.appearance.anchor.hist,&ring)}else{0.};
 0.85*(0.65*anchor+0.35*adaptive)+0.15*boundary
 }
 pub fn step(&mut self,rgb:&[u8])->Result<Observation>{
 if rgb.len()!=self.w*self.h*3{return Err("Object frame size changed".into())}
 // Cache only scores, within this frame and unchanged appearance/background.
 let mut scores=std::collections::BTreeMap::new();self.step_cached(rgb,&mut scores)
 }
 fn step_cached(&mut self,rgb:&[u8],scores:&mut std::collections::BTreeMap<(usize,usize,usize,usize),f32>)->Result<Observation>{
 let center=self.last.center();let global=self.lost>0;let predicted=[center[0]+self.velocity[0],center[1]+self.velocity[1]];
 let mut candidates=Vec::new();let mut evaluated=std::collections::BTreeSet::new();
 for scale in [0.85f32,1.,1.18]{let w=((self.last.w as f32*scale).round()as usize).clamp(8,self.w);let h=((self.last.h as f32*scale).round()as usize).clamp(8,self.h);
 let radius=(self.last.w.max(self.last.h)*2).clamp(12,48)as f32;
 let (xmin,xmax,ymin,ymax)=if global{(0,self.w-w,0,self.h-h)}else{let x=predicted[0]-w as f32/2.;let y=predicted[1]-h as f32/2.;((x-radius).max(0.).min((self.w-w)as f32)as usize,(x+radius).max(0.).min((self.w-w)as f32)as usize,(y-radius).max(0.).min((self.h-h)as f32)as usize,(y+radius).max(0.).min((self.h-h)as f32)as usize)};
 for y in (ymin..=ymax).step_by(3).chain(std::iter::once(ymax)){for x in (xmin..=xmax).step_by(3).chain(std::iter::once(xmax)){let r=Rect{x,y,w,h};if !evaluated.insert((x,y,w,h)){continue}let score=*scores.entry((r.x,r.y,r.w,r.h)).or_insert_with(||self.rank(r,&feature(rgb,self.w,r),rgb));if score>0.{candidates.push((score,r));}}}
 }
 let order=|a:&(f32,Rect),b:&(f32,Rect)|b.0.total_cmp(&a.0).then_with(||{let d=|r:Rect|{let c=r.center();(c[0]-predicted[0]).powi(2)+(c[1]-predicted[1]).powi(2)};d(a.1).total_cmp(&d(b.1))});
 candidates.sort_by(order);
 let mut refine=Vec::<Rect>::new();for &(_,r) in &candidates{if refine.iter().all(|q|q.iou(r)<0.25){refine.push(r);if refine.len()==4{break}}}
 for r in refine{for y in r.y.saturating_sub(3)..=(r.y+3).min(self.h-r.h){for x in r.x.saturating_sub(3)..=(r.x+3).min(self.w-r.w){let q=Rect{x,y,..r};if !evaluated.insert((q.x,q.y,q.w,q.h)){continue}let score=*scores.entry((q.x,q.y,q.w,q.h)).or_insert_with(||self.rank(q,&feature(rgb,self.w,q),rgb));if score>0.{candidates.push((score,q))}}}}candidates.sort_by(order);
 let (score,rect)=candidates.first().copied().unwrap_or((0.,self.last));let second=candidates.iter().find(|(_,r)|rect.iou(*r)<0.25).map(|x|x.0).unwrap_or(0.);let margin=score-second;
 let threshold=if global{0.82}else{0.78};let margin_floor=if global{0.08}else{0.055};
 if score<threshold||margin<margin_floor{
 // Search beyond the motion prior immediately, but never adapt on recovery.
 self.lost=self.lost.saturating_add(1);self.learning_hold=2;self.velocity=[0.;2];if !global{return self.step_cached(rgb,scores)}
 return Ok(Observation{rect:None,confidence:score,margin,state:if score>=threshold{"ambiguous"}else{"lost"},updated:false})}
 let recovered=self.lost>0;let next=rect.center();self.velocity=if recovered{[0.;2]}else{[next[0]-center[0],next[1]-center[1]]};self.last=rect;self.lost=0;
 // Recovery may be reported promptly, but do not learn from the recovered frame
 // or the next two high-confidence observations. Uncertain frames reset the hold.
 let updated=if recovered{self.learning_hold=2;false}else if self.learning_hold>0{if score>=0.90&&margin>=0.10{self.learning_hold-=1}else{self.learning_hold=2}false}else{score>=0.90&&margin>=0.10&&self.appearance.update(rgb,self.w,self.h,rect)};
 Ok(Observation{rect:Some(rect),confidence:score,margin,state:if recovered{"recovered"}else{"tracked"},updated})
 }
}
#[cfg(test)]mod tests{use super::*;
 fn scene(rects:&[Rect])->Vec<u8>{let mut a=vec![20;96*64*3];for r in rects{for y in r.y..r.y+r.h{for x in r.x..r.x+r.w{let i=(y*96+x)*3;a[i..i+3].copy_from_slice(&[220,if (x-r.x)*2<r.w{20}else{100},40]);}}}a}
 #[test]fn tracks_occlusion_and_recovers(){let a=Rect{x:12,y:20,w:16,h:16};let b=Rect{x:18,y:23,..a};let c=Rect{x:60,y:32,..a};let mut t=Tracker::train(&scene(&[a]),96,64,a).unwrap();assert!(t.step(&scene(&[b])).unwrap().rect.unwrap().iou(b)>0.65);assert!(t.step(&scene(&[])).unwrap().rect.is_none());let q=t.step(&scene(&[c])).unwrap();assert_eq!(q.state,"recovered");assert!(q.rect.unwrap().iou(c)>0.65);assert!(!q.updated);}
 #[test]fn duplicate_after_loss_rejected(){let a=Rect{x:12,y:20,w:16,h:16};let b=Rect{x:60,y:20,..a};let mut t=Tracker::train(&scene(&[a]),96,64,a).unwrap();assert!(t.step(&scene(&[])).unwrap().rect.is_none());let q=t.step(&scene(&[a,b])).unwrap();assert!(q.rect.is_none());assert!(!q.updated);}
 #[test]fn changing_scale_stays_on_object(){let a=Rect{x:12,y:20,w:16,h:16};let b=Rect{x:14,y:21,w:19,h:19};let mut t=Tracker::train(&scene(&[a]),96,64,a).unwrap();let q=t.step(&scene(&[b])).unwrap().rect.unwrap();assert!(q.iou(b)>0.65);assert!(q.w>=a.w);}
 #[test]fn sudden_jump_same_frame(){let a=Rect{x:12,y:20,w:16,h:16};let b=Rect{x:72,y:36,..a};let mut t=Tracker::train(&scene(&[a]),96,64,a).unwrap();let q=t.step(&scene(&[b])).unwrap();assert_eq!(q.state,"recovered");assert!(!q.updated);assert!(q.rect.unwrap().iou(b)>0.65);}
 #[test]fn flat_seed_rejected(){assert!(Tracker::train(&scene(&[]),96,64,Rect{x:12,y:20,w:16,h:16}).is_err());}
}

#[derive(Clone,Debug,Serialize)]
pub struct TrackPoint{pub frame:u64,pub source_sample:u64,pub source_ordinal:usize,pub bbox:Option<[f32;4]>,pub center:Option<[f32;2]>,pub area_fraction:Option<f32>,pub displacement:Option<[f32;2]>,pub confidence:f32,pub margin:f32,pub state:&'static str,pub updated:bool}
#[derive(Clone,Debug,Serialize)]
pub struct TrackReport{pub clip:u64,pub source_sha256:String,pub width:usize,pub height:usize,pub observations:Vec<TrackPoint>,pub complete:bool,pub decoder_opens:u64,pub updates:usize,pub lost:usize,pub recovered:usize}
/// Use the same PTS decoder, retime mapping and source identity as the compositor.
pub fn clip(p:&douno_core::Project,style:&crate::compositor::Style,id:u64,seed:[f32;4],assume:bool,cancel:&dyn Fn()->bool)->Result<TrackReport>{
 use douno_core::TrackKind;
 let c=p.tracks.iter().filter(|t|t.kind==TrackKind::Video).flat_map(|t|&t.clips).find(|c|c.id==id).ok_or("Video clip missing")?;
 if c.frames==0||c.frames>600||c.locked||seed.iter().any(|v|!v.is_finite()||!(0.0..=1.).contains(v))||seed[2]<=0.||seed[3]<=0.||seed[0]+seed[2]>1.000001||seed[1]+seed[3]>1.000001{return Err("Tracking requires an unlocked 1–600 frame clip and a normalized source box".into())}
 let a=p.assets.iter().find(|a|a.id==c.asset_id).ok_or("Asset missing")?;
 let source=crate::source::Source::inspect(a,assume,Some(192))?;
 let (w,h)=(source.w,source.h);let x=(seed[0]*w as f32).floor()as usize;let y=(seed[1]*h as f32).floor()as usize;
 let rect=Rect{x,y,w:((seed[0]+seed[2])*w as f32).round()as usize-x,h:((seed[1]+seed[3])*h as f32).round()as usize-y};
 let mut tracker=None;let mut dec=std::collections::BTreeMap::new();let mut opens=0;let mut points=Vec::with_capacity(c.frames as usize);
 let mut updates=0;let mut lost=0;let mut recovered=0;let mut previous:Option<[f32;2]>=None;
 for f in 0..c.frames{if cancel(){return Err("Object tracking cancelled".into())}let sample=crate::retime::sample(&p.profile,c,style.retime.get(&id),f)?;let ordinal=source.ordinal(sample)?;
 crate::source::load_at(&mut dec,id,&source,ordinal,&mut opens,cancel)?;
 let raw=&dec[&id].raw;if raw.len()!=w*h*8{return Err("Unexpected native RGBA16 frame".into())}
 let rgb:Vec<u8>=raw.chunks_exact(8).flat_map(|q|[q[1],q[3],q[5]]).collect();
 let o=if let Some(t)=tracker.as_mut(){Tracker::step(t,&rgb)?}else{tracker=Some(Tracker::train(&rgb,w,h,rect)?);Observation{rect:Some(rect),confidence:1.,margin:1.,state:"seed",updated:false}};
 if o.updated{updates+=1}if o.rect.is_none(){lost+=1}if o.state=="recovered"{recovered+=1}
 let bbox=o.rect.map(|r|r.normalized(w,h));let center=bbox.map(|b|[b[0]+b[2]/2.,b[1]+b[3]/2.]);let displacement=center.zip(previous).map(|(a,b)|[a[0]-b[0],a[1]-b[1]]);previous=center;
 points.push(TrackPoint{frame:f,source_sample:sample,source_ordinal:ordinal,bbox,center,area_fraction:bbox.map(|b|b[2]*b[3]),displacement,confidence:o.confidence,margin:o.margin,state:o.state,updated:o.updated});
 }
 if douno_media_io::hash(&a.path)?!=a.id{return Err("Tracked source changed".into())}
 Ok(TrackReport{clip:id,source_sha256:a.id.clone(),width:w,height:h,observations:points,complete:lost==0,decoder_opens:opens,updates,lost,recovered})
}
/// Strict bridge to the existing framing engine; never fabricate keys over lost frames.
pub fn framing_keys(report:&TrackReport)->Result<Vec<crate::tracking::MaskKey>>{
 if !report.complete||report.observations.is_empty()||report.observations.iter().any(|p|p.bbox.is_none()){return Err("Object trajectory has gaps; correct seed or review before reframing".into())}
 Ok(report.observations.iter().map(|p|{let b=p.bbox.unwrap();crate::tracking::MaskKey{frame:p.frame,center:[b[0]+b[2]/2.,b[1]+b[3]/2.]}}).collect())
}

#[cfg(test)]mod appearance_memory_tests{use super::*;
 #[test]fn immutable_anchor_and_bounded_examples(){let(w,h)=(24,24);let r=Rect{x:4,y:4,w:16,h:16};let mut a=vec![20;w*h*3];for y in 4..20{for x in 4..20{let i=(y*w+x)*3;a[i..i+3].copy_from_slice(&[170,90,40]);}}let mut m=Appearance::train(&a,w,h,r).unwrap();let anchor=m.anchor.clone();for k in 0..20{let mut b=a.clone();for y in 4..20{for x in 4..20{let i=(y*w+x)*3;b[i]=170+(k%8)as u8;b[i+1]=90+(k%5)as u8;}}m.update(&b,w,h,r);}
 assert!(m.examples.len()<=4);assert_eq!(m.anchor.patch,anchor.patch);assert_eq!(m.anchor.hist,anchor.hist);let unrelated=vec![250;w*h*3];assert!(!m.update(&unrelated,w,h,r));}
}

#[cfg(test)]mod temporal_hold_tests{use super::*;#[test]fn reacquisition_does_not_immediately_retrain(){let(w,h)=(64,48);let r=Rect{x:12,y:12,w:16,h:16};let mut a=vec![20;w*h*3];for y in r.y..r.y+r.h{for x in r.x..r.x+r.w{let i=(y*w+x)*3;a[i..i+3].copy_from_slice(&[210,40,90]);}}let mut t=Tracker::train(&a,w,h,r).unwrap();assert!(t.step(&vec![20;w*h*3]).unwrap().rect.is_none());let q=t.step(&a).unwrap();assert_eq!(q.state,"recovered");assert!(!q.updated);assert!(!t.step(&a).unwrap().updated);assert!(!t.step(&a).unwrap().updated);}}
