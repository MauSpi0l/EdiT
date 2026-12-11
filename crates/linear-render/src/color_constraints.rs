//! CE2.4: bounded deterministic constrained search over the executable CE2 graph.
//! Hard constraints are never traded for a lower soft objective.
use douno_core::Result;
use douno_color::{authority::scene::{ScenePixel,primary::{Primary,Control,Influence,Axis}},craft_full::Gamut};
use crate::scene_program::SceneProgram;
use serde::{Serialize,Deserialize};
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample{
 pub frame:u64,pub uv:[f32;2],pub rgb:[f32;3],
 /// A paired target in the declared working gamut, not a guessed semantic label.
 pub target:Option<[f32;3]>,pub protect:bool,
 #[serde(default)]pub track:Option<u32>,
}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits{
 pub protected_max:f32,pub output_low:f32,pub output_high:f32,pub new_clip_max:usize,
 pub min_improvement:f64,pub temporal_max:f32,
}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Weights{pub objective:f64,pub color:f64,pub clipping:f64,pub temporal:f64,pub complexity:f64}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request{
 #[serde(default)]pub goal:Option<Goal>,
 pub base:SceneProgram,pub gamut:Gamut,pub train:Vec<Sample>,pub holdout:Vec<Sample>,pub limits:Limits,pub weights:Weights,
 #[serde(default)]pub require_protection:bool,
}
#[derive(Clone,Copy,Debug,Default,Serialize)]
pub struct Score{pub objective:f64,pub protected_max:f64,pub protected_rms:f64,pub new_clip:usize,pub temporal_max:f64,pub temporal_rms:f64,pub temporal_pairs:usize,pub total:f64,pub targets:usize,pub protected:usize}
#[derive(Clone,Debug,Serialize)]
pub struct Proposal{pub program:SceneProgram,pub accepted:bool,pub reason:String,pub before:Score,pub after:Score,pub train_before:Score,pub train_after:Score,pub evaluated:usize,pub parameters:[f32;7],pub c6:Option<Score>,pub improves_c6:Option<bool>}
fn norm(x:[f32;3],y:[f32;3])->f64{(0..3).map(|i|(x[i]as f64-y[i]as f64).powi(2)).sum::<f64>().sqrt()}
fn valid(r:&Request)->Result<()>{
 let l=r.limits;let w=r.weights;
 if ![l.protected_max,l.output_low,l.output_high,l.temporal_max].iter().all(|v|v.is_finite())||l.protected_max<0.||l.temporal_max<0.||l.output_low>=l.output_high||!l.min_improvement.is_finite()||l.min_improvement<0.||[w.objective,w.color,w.clipping,w.temporal,w.complexity].iter().any(|v|!v.is_finite()||*v<0.||*v>1e6)||w.objective<=0.||r.base.halo()>0{return Err("Invalid optimization contract or spatial operation".into())}
 for s in [&r.train,&r.holdout]{
  if !(8..=4096).contains(&s.len())||!s.iter().any(|p|p.target.is_some()&&!p.protect)||r.require_protection&&!s.iter().any(|p|p.protect){return Err("Independent target/protection evidence required".into())}
  let mut keys=std::collections::BTreeSet::new();
  for p in s{if p.rgb.iter().chain(p.target.iter().flatten()).any(|v|!v.is_finite()||v.abs()>1024.)||p.uv.iter().any(|v|!(0.0..=1.).contains(v))||!keys.insert((p.frame,p.uv[0].to_bits(),p.uv[1].to_bits())){return Err("Invalid or duplicate color sample".into())}}
  let mut tracks=std::collections::BTreeSet::new();for p in s{if let Some(t)=p.track{if !tracks.insert((t,p.frame)){return Err("Duplicate temporal sample identity".into())}}}
 }
 // Partition by frames: adjacent or identical pixels cannot leak into holdout.
 let train_frames:std::collections::BTreeSet<_>=r.train.iter().map(|s|s.frame).collect();
 if r.holdout.iter().any(|s|train_frames.contains(&s.frame)){return Err("Holdout must use disjoint frames".into())}
 if let Some(g)=&r.goal{g.validate()?;}r.base.prepare_gamut(0,r.gamut)?;Ok(())
}
fn eval(p:&SceneProgram,g:Gamut,s:&[Sample])->Result<Vec<[f32;3]>>{
 let mut frames=std::collections::BTreeMap::new();
 let mut out=Vec::with_capacity(s.len());for a in s{
  if !frames.contains_key(&a.frame){frames.insert(a.frame,p.prepare_gamut(a.frame,g)?);}
  out.push(frames[&a.frame].apply(ScenePixel::new(a.rgb,1.,g)?,a.uv[0],a.uv[1])?.rgb());
 }Ok(out)
}
fn score(r:&Request,s:&[Sample],base:&[[f32;3]],out:&[[f32;3]],complexity:f64)->Score{
 let mut v=Score::default();let mut tracks=std::collections::BTreeMap::<u32,Vec<(u64,[f32;3])>>::new();
 for ((p,b),a) in s.iter().zip(base).zip(out){
  if p.protect{let e=norm(*a,*b);v.protected_max=v.protected_max.max(e);v.protected_rms+=e*e;v.protected+=1;}
  else if let Some(t)=p.target{let e=norm(*a,t);v.objective+=e*e;v.targets+=1;}
  // No new out-of-range component, including worsening an already out-of-range value.
  for i in 0..3{let excess=|x:f32|(r.limits.output_low-x).max(0.)+(x-r.limits.output_high).max(0.);if excess(a[i])>excess(b[i])+1e-6{v.new_clip+=1;}}
  if let Some(t)=p.track{tracks.entry(t).or_default().push((p.frame,std::array::from_fn(|i|a[i]-b[i])));}
 }
 let mut n=0;for t in tracks.values_mut(){t.sort_by_key(|v|v.0);for p in t.windows(2){let e=norm(p[0].1,p[1].1);v.temporal_max=v.temporal_max.max(e);v.temporal_rms+=e*e;n+=1;}}
 v.objective=(v.objective/v.targets.max(1)as f64).sqrt();v.protected_rms=(v.protected_rms/v.protected.max(1)as f64).sqrt();v.temporal_rms=(v.temporal_rms/n.max(1)as f64).sqrt();v.temporal_pairs=n;
 v.total=r.weights.objective*v.objective+r.weights.color*v.protected_rms+r.weights.clipping*v.new_clip as f64/(s.len()*3)as f64+r.weights.temporal*v.temporal_rms+r.weights.complexity*complexity;v
}
fn feasible(r:&Request,s:Score)->bool{s.protected_max<=r.limits.protected_max as f64&&s.new_clip<=r.limits.new_clip_max&&s.temporal_max<=r.limits.temporal_max as f64}
fn candidate(base:&SceneProgram,x:[f32;7],goal:Option<&Goal>)->SceneProgram{
 let mut p=base.clone();let mut controls=vec![];let mut push=|inf,op|controls.push(Control{influence:inf,strength:1.,operations:vec![op]});
 if x[0]!=0.{push(Influence::Shadows{end:-0.25,feather:2.},Primary::Exposure{ev:x[0]});}
 if x[1]!=0.{push(Influence::All,Primary::Contrast{pivot:0.18,slope:2f32.powf(x[1]),toe:0.,shoulder:0.,axis:Axis::Luminance});}
 if x[2]!=0.{push(Influence::All,Primary::PerceptualSaturation{factor:2f32.powf(x[2])});}
 if x[3]!=0.{push(Influence::Highlights{start:1.,feather:2.},Primary::Exposure{ev:x[3]});}
 if x[4]!=0.||x[5]!=0.||x[6]!=0.{push(Influence::All,Primary::Wheel{ev:0.,tint:[x[4],x[5],x[6]]});}if !controls.is_empty(){p.constraint_layers.push(crate::scene_program::ConstraintLayer{primaries:douno_color::authority::scene::primary::PrimaryStack{controls},goal:goal.cloned()});}p
}
fn complexity(x:[f32;7])->f64{x.iter().map(|v|v.abs()as f64).sum()}
/// Exact same graph as preview/export. Holdout is evaluated once after search:
/// it may veto but never selects another candidate.
pub fn solve(r:&Request)->Result<Proposal>{
 valid(r)?;let b=eval(&r.base,r.gamut,&r.train)?;let h=eval(&r.base,r.gamut,&r.holdout)?;
 let before=score(r,&r.train,&b,&b,0.);let hb=score(r,&r.holdout,&h,&h,0.);
 let mut x=[0f32;7];let mut best=before;let mut evaluated=0;
 for step in [0.5,0.25,0.125,0.0625,0.03125]{
  for _ in 0..2{let mut changed=false;for i in 0..7{let current=x;for sign in [-1.,1.]{let mut a=current;let scale:f32=if i>=4{0.1}else{1.};a[i]=(a[i]+sign*step*scale).clamp(-2.*scale,2.*scale);if a==x{continue}
   let p=candidate(&r.base,a,r.goal.as_ref());evaluated+=1;if let Ok(out)=eval(&p,r.gamut,&r.train){let s=score(r,&r.train,&b,&out,complexity(a));if feasible(r,s)&&s.total+1e-10<best.total{x=a;best=s;changed=true;}}
  }}if !changed{break}}
 }
 let p=candidate(&r.base,x,r.goal.as_ref());let hs=score(r,&r.holdout,&h,&eval(&p,r.gamut,&r.holdout)?,complexity(x));
 let accepted=feasible(r,best)&&feasible(r,hs)&&before.objective-best.objective>r.limits.min_improvement&&hb.objective-hs.objective>r.limits.min_improvement&&hs.total<hb.total;
 let reason=if accepted{"validated on disjoint holdout"}else if !feasible(r,hs){"holdout violates protected color, clipping or temporal limits"}else{"insufficient independent improvement; retain original"};
 Ok(Proposal{program:if accepted{p}else{r.base.clone()},accepted,reason:reason.into(),before:hb,after:if accepted{hs}else{hb},train_before:before,train_after:best,evaluated,parameters:if accepted{x}else{[0.;7]},c6:None,improves_c6:None})
}
/// Compare with independently produced C6 pixels, same order and working domain.
/// A C6 comparison is not inferred from its own diagnostic objective.
pub fn compare_c6(r:&Request,proposal:&mut Proposal,c6:&[[f32;3]])->Result<()>{
 valid(r)?;if c6.len()!=r.holdout.len()||c6.iter().flatten().any(|v|!v.is_finite()){return Err("Invalid C6 evidence".into())}
 let h=eval(&r.base,r.gamut,&r.holdout)?;let s=score(r,&r.holdout,&h,c6,0.);proposal.improves_c6=Some(proposal.accepted&&proposal.after.objective+r.limits.min_improvement<s.objective&&proposal.after.protected_max<=s.protected_max+1e-7&&proposal.after.new_clip<=s.new_clip&&(!feasible(r,s)||proposal.after.temporal_max<=s.temporal_max+1e-7));proposal.c6=Some(s);Ok(())
}
#[cfg(test)]mod tests{
 use super::*;
 fn samples(frame:u64,delta:f32)->Vec<Sample>{(0..32).map(|i|{let shadow=i<16;let x=if shadow{0.02+i as f32*0.002+delta}else{0.5+(i-16)as f32*0.02};Sample{frame,uv:[(i as f32+0.5)/32.,0.5],rgb:[x;3],target:shadow.then_some([x*1.5;3]),protect:!shadow,track:None}}).collect()}
 fn request()->Request{Request{goal:None,base:SceneProgram::default(),gamut:Gamut::Bt709,train:samples(0,0.),holdout:samples(10,0.001),limits:Limits{protected_max:0.,output_low:0.,output_high:1.,new_clip_max:0,min_improvement:0.001,temporal_max:0.01},weights:Weights{objective:1.,color:1.,clipping:10.,temporal:1.,complexity:0.00001},require_protection:true}}
 #[test]fn shadows_improve_holdout_protect_highlights(){let r=request();let p=solve(&r).unwrap();assert!(p.accepted,"{}",p.reason);assert!(p.after.objective<p.before.objective);assert_eq!(p.after.protected_max,0.);assert_eq!(p.after.new_clip,0);}
 #[test]fn no_leakage_and_no_change(){let mut r=request();r.holdout=r.train.clone();assert!(solve(&r).is_err());let mut r=request();for s in r.train.iter_mut().chain(&mut r.holdout){if s.target.is_some(){s.target=Some(s.rgb)}}assert!(!solve(&r).unwrap().accepted);}
 #[test]fn disjoint_holdout_veto(){let mut r=request();for s in &mut r.holdout{if s.target.is_some(){s.target=Some(s.rgb.map(|v|v*0.5));}}let p=solve(&r).unwrap();assert!(!p.accepted);assert_eq!(p.parameters,[0.;7]);}
}

/// Normalized video-space rectangles; the caller deliberately labels the
/// protected face/product instead of pretending to infer identity.
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region{pub x:f32,pub y:f32,pub w:f32,pub h:f32}
impl Region{fn valid(self)->bool{[self.x,self.y,self.w,self.h].iter().all(|v|v.is_finite())&&self.x>=0.&&self.y>=0.&&self.w>0.&&self.h>0.&&self.x+self.w<=1.&&self.y+self.h<=1.}fn contains(self,[x,y]:[f32;2])->bool{x>=self.x&&x<=self.x+self.w&&y>=self.y&&y<=self.y+self.h}}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum GoalKind{Shadows,Contrast,Saturation,Ambience,Reference,Tonal}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Goal{#[serde(default,skip_serializing_if="Vec::is_empty")]pub protected_track:Vec<crate::tracking::MaskKey>,pub kind:GoalKind,pub amount:f32,pub region:Option<Region>,pub protected_region:Option<Region>,pub protected_color:Option<[f32;3]>,pub color_radius:f32,pub target_rgb:Option<[f32;3]>,pub protect_highlights:bool}
impl Goal{
 pub fn validate(&self)->Result<()>{
  if !crate::tracking::valid(&self.protected_track)||(!self.protected_track.is_empty()&&self.protected_region.is_none())||!self.amount.is_finite()||!(-1.0..=1.).contains(&self.amount)||self.region.is_some_and(|r|!r.valid())||self.protected_region.is_some_and(|r|!r.valid())||!self.color_radius.is_finite()||self.color_radius<0.||self.target_rgb.iter().chain(self.protected_color.iter()).flatten().any(|x|!x.is_finite()||x.abs()>1024.){return Err("Invalid visual goal".into())}
  if matches!(self.kind,GoalKind::Reference|GoalKind::Tonal)&&self.target_rgb.is_none(){return Err("Explicit target color or tonal value required".into())}
  Ok(())
 }
 pub fn at(&self,frame:u64)->Option<Self>{let mut g=self.clone();if !g.protected_track.is_empty(){if frame<g.protected_track[0].frame||frame>g.protected_track.last()?.frame{return None}let r=g.protected_region.as_mut()?;let c=crate::tracking::center(&g.protected_track,frame,[r.x+r.w/2.,r.y+r.h/2.]);r.x=(c[0]-r.w/2.).clamp(0.,1.-r.w);r.y=(c[1]-r.h/2.).clamp(0.,1.-r.h);g.protected_track.clear();}Some(g)}
 pub fn influence(&self,x:[f32;3],uv:[f32;2],l:[f32;3])->f32{
  let smooth=|t:f32|{let t=t.clamp(0.,1.);t*t*(3.-2.*t)};
  let mut w=1.;if let Some(r)=self.region{if !r.contains(uv){return 0.}let d=(uv[0]-r.x).min(r.x+r.w-uv[0]).min(uv[1]-r.y).min(r.y+r.h-uv[1]);w*=smooth(d/0.02);}
  if let Some(r)=self.protected_region{if r.contains(uv){return 0.}let dx=(r.x-uv[0]).max(uv[0]-r.x-r.w).max(0.);let dy=(r.y-uv[1]).max(uv[1]-r.y-r.h).max(0.);w*=smooth(dx.hypot(dy)/0.02);}
  if let Some(c)=self.protected_color{w*=smooth((norm(c,x)as f32-self.color_radius)/0.02);}
  if self.protect_highlights{let y=x[0]*l[0]+x[1]*l[1]+x[2]*l[2];w*=smooth((0.5-y)/0.1);}w
 }
 pub fn label(&self,base:&SceneProgram,gamut:Gamut,mut samples:Vec<Sample>)->Result<Vec<Sample>>{
  self.validate()?;let values=eval(base,gamut,&samples)?;let l=gamut.luma().map(|v|v as f32);
  for (s,x) in samples.iter_mut().zip(values){let Some(g)=self.at(s.frame)else{s.protect=true;s.target=None;continue};let y=x[0]*l[0]+x[1]*l[1]+x[2]*l[2];let protected=g.protected_region.is_some_and(|r|r.contains(s.uv))||self.protected_color.is_some_and(|c|norm(c,x)<=self.color_radius as f64)||self.protect_highlights&&y>=0.5||self.region.is_some_and(|r|!r.contains(s.uv));
   s.protect=protected;s.target=if protected{None}else{match self.kind{
    GoalKind::Shadows if y<=0.15=>Some(x.map(|v|v*2f32.powf(self.amount))),
    GoalKind::Shadows=>None,
    GoalKind::Contrast=>Some(x.map(|v|v+(y-0.18)*(2f32.powf(self.amount)-1.))),
    GoalKind::Saturation=>Some(x.map(|v|y+(v-y)*2f32.powf(self.amount))),
    GoalKind::Ambience=>Some([x[0]+self.amount*0.05,x[1],x[2]-self.amount*0.05]),
    GoalKind::Reference=>self.target_rgb.map(|t|std::array::from_fn(|i|x[i]+(t[i]-x[i])*self.amount.abs())),
    GoalKind::Tonal=>self.target_rgb.map(|t|x.map(|v|v+(t[0]-y)*self.amount.abs())),
   }};
  }Ok(samples)
 }
}
/// Execute the existing C6 auto + creative workflow on training samples only,
/// then apply its actual graph to the identical SDR holdout and score it.
pub fn actual_c6(r:&Request,proposal:&mut Proposal,recipe:&crate::creative_color::Recipe)->Result<bool>{
 if r.gamut!=Gamut::Bt709{return Ok(false)}
 let before=eval(&r.base,r.gamut,&r.train)?;let hold=eval(&r.base,r.gamut,&r.holdout)?;
 if before.iter().chain(&hold).flatten().any(|x|!(0.0..=1.).contains(x)){return Ok(false)}
 let mut frames=std::collections::BTreeMap::<u64,Vec<[f32;3]>>::new();for (s,x) in r.train.iter().zip(before){frames.entry(s.frame).or_default().push(x);}
 if frames.len()>5{return Ok(false)}let w=frames.values().next().unwrap().len();if w==0||w>192*192||frames.values().any(|v|v.len()!=w){return Ok(false)}
 // C6 uses a rectangular sample raster. For the Studio 16x16 grid,
 // preserve its actual geometry and sample order (otherwise abstain).
 let side=(w as f64).sqrt()as usize;if side>192||side*side!=w{return Ok(false)}
 for frame in frames.keys(){let samples=r.train.iter().filter(|p|p.frame==*frame);for (i,p) in samples.enumerate(){let u=(i%side)as f32/side as f32+0.5/side as f32;let v=(i/side)as f32/side as f32+0.5/side as f32;if (p.uv[0]-u).abs()>1e-6||(p.uv[1]-v).abs()>1e-6{return Ok(false)}}}
 let positions=frames.keys().copied().collect::<Vec<_>>();let samples=frames.into_values().collect::<Vec<_>>();let n=r.train.iter().chain(&r.holdout).map(|s|s.frame).max().unwrap().checked_add(1).ok_or("frame overflow")?;
 let base=crate::color_program::Program::Sdr{nodes:vec![],output:0,lut_cube:None};
 let p=crate::color_intelligence::workflow(&base,n,&positions,&samples,side,side,None,recipe,1000000)?;
 let compiled=p.program.compile(n)?;let out=r.holdout.iter().zip(hold).map(|(s,x)|compiled.prepare(s.frame).apply(x,s.uv[0],s.uv[1])).collect::<Vec<_>>();
 compare_c6(r,proposal,&out)?;Ok(true)
}

pub fn neutral_c6_recipe()->crate::creative_color::Recipe{use crate::creative_color::{Recipe,Style};Recipe{version:1,name:"CE2 reference C6 neutral".into(),client:String::new(),style:Style::Natural,second:Style::Natural,mix_ppm:0,intensity_ppm:1000000,depth:0,warmth:0,color:0,softness:0,preserve_warm_ppm:0,adaptive:true,palette:vec![]}}

#[cfg(test)]mod regional_tests{use super::*;#[test]fn preserve_same_color_inside_region(){let g=Goal{protected_track:vec![],kind:GoalKind::Ambience,amount:1.,region:None,protected_region:Some(Region{x:0.4,y:0.4,w:0.2,h:0.2}),protected_color:None,color_radius:0.04,target_rgb:None,protect_highlights:false};let p=candidate(&SceneProgram::default(),[0.,0.,0.,0.,0.05,0.,-0.05],Some(&g)).prepare(0).unwrap();let x=ScenePixel::new([0.3;3],1.,Gamut::Bt709).unwrap();assert_eq!(p.apply(x,0.5,0.5).unwrap(),x);assert_ne!(p.apply(x,0.1,0.1).unwrap(),x);}}

#[cfg(test)]mod c6_comparison_tests{
 use super::*;
 fn corpus(frame:u64,delta:f32)->Vec<Sample>{(0..256).map(|i|{let x=i%16;let y=i/16;let v=if y<8{0.02+(x as f32)*0.004+delta}else{0.5+(x as f32)*0.025};Sample{frame,uv:[(x as f32+0.5)/16.,(y as f32+0.5)/16.],rgb:[v;3],target:(y<8).then_some([v*1.4;3]),protect:y>=8,track:None}}).collect()}
 #[test]fn actual_c6_on_independent_synthetic_frames(){
 let r=Request{goal:None,base:SceneProgram::default(),gamut:Gamut::Bt709,train:corpus(0,0.),holdout:corpus(10,0.002),limits:Limits{protected_max:0.001,output_low:0.,output_high:1.,new_clip_max:0,min_improvement:0.0001,temporal_max:0.02},weights:Weights{objective:1.,color:4.,clipping:10.,temporal:1.,complexity:0.0001},require_protection:true};
 let mut p=solve(&r).unwrap();assert!(p.accepted);assert!(actual_c6(&r,&mut p,&neutral_c6_recipe()).unwrap());let c6=p.c6.unwrap();println!("CE2_C6_SYNTHETIC {}",serde_json::json!({"ce2":p.after,"c6":c6,"improves_c6":p.improves_c6,"physical":false}));assert!(p.after.objective<p.before.objective);assert_eq!(p.after.protected_max,0.);assert_eq!(p.after.new_clip,0);
 }
}

#[cfg(test)]mod tracked_tests{use super::*;#[test]fn track_protects_moving_region_and_abstains_outside(){
 let g=Goal{protected_track:vec![crate::tracking::MaskKey{frame:1,center:[0.25,0.5]},crate::tracking::MaskKey{frame:3,center:[0.75,0.5]}],kind:GoalKind::Ambience,amount:1.,region:None,protected_region:Some(Region{x:0.15,y:0.4,w:0.2,h:0.2}),protected_color:None,color_radius:0.04,target_rgb:None,protect_highlights:false};
 let p=candidate(&SceneProgram::default(),[0.,0.,0.,0.,0.05,0.,-0.05],Some(&g));let x=ScenePixel::new([0.3;3],1.,Gamut::Bt709).unwrap();for (f,u) in [(1,0.25),(2,0.5),(3,0.75)]{let q=p.prepare(f).unwrap();assert_eq!(q.apply(x,u,0.5).unwrap(),x);assert_ne!(q.apply(x,0.02,0.02).unwrap(),x);}
 for f in [0,4]{assert_eq!(p.prepare(f).unwrap().apply(x,0.02,0.02).unwrap(),x);}
}}
