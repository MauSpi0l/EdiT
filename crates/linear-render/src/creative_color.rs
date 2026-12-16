//! Creative intent compiler: one editable professional grade per style and
//! a true parallel mix, never a new pixel engine. SDR linear Rec.709.
use crate::color_program::{GradeNode,PaletteColor,Program,VisualGrade};
use serde::{Serialize,Deserialize};
use douno_core::Result;
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="snake_case")]
pub enum Style{Natural,Cinema,Editorial,Warm,Noir,Product}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Recipe{
 pub version:u32,pub name:String,pub client:String,pub style:Style,pub second:Style,
 pub mix_ppm:u32,pub intensity_ppm:u32,pub depth:i32,pub warmth:i32,pub color:i32,pub softness:i32,
 pub preserve_warm_ppm:u32,pub adaptive:bool,pub palette:Vec<PaletteColor>
}
impl Style {
pub fn recipe(self, name:&str)->Recipe {
    let style=self;
    Recipe {
        version: 1,
        name: name.into(),
        client: String::new(),
        style,
        second: style,
        mix_ppm: 0,
        intensity_ppm: 1_000_000,
        depth: 0,
        warmth: 0,
        color: 0,
        softness: 0,
        preserve_warm_ppm: 0,
        adaptive: false,
        palette: Vec::new(),
    }
}

pub fn grade(self)->VisualGrade{self.recipe("SDR").grade(self,1_000_000)}
}
impl Recipe{
 pub fn validate(&self)->Result<()>{
  if self.version!=1||self.name.trim().is_empty()||self.name.chars().count()>80||self.client.chars().count()>80||self.name.chars().chain(self.client.chars()).any(char::is_control)||self.mix_ppm>1000000||self.intensity_ppm>1000000||self.preserve_warm_ppm>1000000||[self.depth,self.warmth,self.color,self.softness].iter().any(|v|!(-100..=100).contains(v))||self.palette.len()>8||self.palette.iter().any(|p|p.hue_deg>360||!(1..=90).contains(&p.width_deg)||!(1000..=500000).contains(&p.min_chroma_ppm)){return Err("Invalid creative recipe".into())}Ok(())
 }
 fn grade(&self,style:Style,cap:u32)->VisualGrade{
  // Style is a starting point, not a fixed LUT. All controls are bounded
  // and can be changed in the ordinary professional node editor.
  let (depth,warmth,color,softness)=match style{Style::Natural=>(0,0,0,0),Style::Cinema=>(30,8,-12,20),Style::Editorial=>(20,-5,-18,30),Style::Warm=>(10,35,8,20),Style::Noir=>(40,0,-100,10),Style::Product=>(8,0,3,15)};
  let d=(depth+self.depth).clamp(-100,100);
  let w=(warmth+self.warmth).clamp(-100,100);
  let c=(color+self.color).clamp(-100,100);
  let s=(softness+self.softness).clamp(-100,100);
  let tint=w*850;
  VisualGrade{contrast_ppm:(1000000+d*4500+(-s).max(0)*1500)as u32,saturation_ppm:(1000000+c*10000)as u32,
   shoulder_ppm:(s.max(0)*7000)as u32,black_lift_ppm:(s.max(0)*350)as u32,
   tint_ppm:[[-tint/3,0,tint/3],[tint/2,0,-tint/2],[tint,0,-tint]],
   warm_protection_ppm:self.preserve_warm_ppm,protected_colors:self.palette.clone(),
   strength_ppm:((self.intensity_ppm as u64*cap as u64)/1000000)as u32,..Default::default()}
 }
 /// Append at current graph output; LUT and existing topology preserved.
 /// Cap is an explicitly reported sampled safety attenuation, not hidden.
 pub fn append(&self,base:&Program,frames:u64,cap:u32)->Result<Program>{
  self.validate()?;if cap>1000000{return Err("Creative cap bounds".into())}
  let Program::Sdr{nodes,output,lut_cube}=base else{return Err("Creative recipe currently requires SDR".into())};
  base.compile(frames)?;let mut nodes=nodes.clone();let input=*output;
  let blended=self.mix_ppm>0&&self.mix_ppm<1000000&&self.style!=self.second;
  if nodes.len()+(if blended{3}else{1})>32{return Err("Creative node budget".into())}
  if blended{
   nodes.push(GradeNode::Visual{input,grade:Box::new(self.grade(self.style,cap))});let a=nodes.len();
   nodes.push(GradeNode::Visual{input,grade:Box::new(self.grade(self.second,cap))});let b=nodes.len();
   nodes.push(GradeNode::Mix{a,b,weight_ppm:self.mix_ppm});
  }else{let style=if self.mix_ppm==1000000{self.second}else{self.style};nodes.push(GradeNode::Visual{input,grade:Box::new(self.grade(style,cap))});}
  let p=Program::Sdr{output:nodes.len(),nodes,lut_cube:lut_cube.clone()};p.compile(frames)?;Ok(p)
 }
}
#[derive(Debug,Serialize)]
pub struct Proposal{pub program:Program,pub cap_ppm:u32,pub before:crate::auto_color::Diagnosis,pub after:crate::auto_color::Diagnosis,pub accepted:bool}
/// Evaluate the ACTUAL candidate graph on isolated samples. Base effects are
/// retained. Spatial masks are evaluated at normalized source coordinates.
pub fn propose(recipe:&Recipe,base:&Program,frames:u64,positions:&[u64],samples:&[Vec<[f32;3]>],width:usize,height:usize)->Result<Proposal>{
 recipe.validate()?;if width==0||height==0||width>192||height>192||positions.len()!=samples.len()||positions.iter().any(|&f|f>=frames)||samples.iter().any(|s|s.len()!=width*height){return Err("Creative sample geometry".into())}
 let apply=|p:&Program|->Result<Vec<Vec<[f32;3]>>>{let c=p.compile(frames)?;Ok(samples.iter().zip(positions).map(|(s,&f)|{let g=c.prepare(f);s.iter().enumerate().map(|(i,&x)|g.apply(x,((i%width)as f32+0.5)/width as f32,((i/width)as f32+0.5)/height as f32)).collect()}).collect())};
 let baseline=apply(base)?;let before=crate::auto_color::diagnose(&baseline)?;
 for cap in if recipe.adaptive{vec![1000000,750000,500000,250000]}else{vec![1000000]}{
  let program=recipe.append(base,frames,cap)?;let output=apply(&program)?;let after=crate::auto_color::diagnose(&output)?;
  let mut safe=true;
  for (a,b) in baseline.iter().zip(&output){let a=crate::auto_color::diagnose(&[a.clone()])?;let b=crate::auto_color::diagnose(&[b.clone()])?;if b.white_fraction>a.white_fraction+0.005||b.black_fraction>a.black_fraction+0.005{safe=false;break}}
  if !recipe.adaptive||(safe&&after.temporal_ev_span<=before.temporal_ev_span+0.15){return Ok(Proposal{program,cap_ppm:cap,before,after,accepted:true})}
 }
 Ok(Proposal{program:base.clone(),cap_ppm:0,after:before.clone(),before,accepted:false})
}
#[cfg(test)]mod tests{use super::*;
 fn recipe()->Recipe{Recipe{version:1,name:"Test".into(),client:"Client".into(),style:Style::Natural,second:Style::Cinema,mix_ppm:0,intensity_ppm:1000000,depth:0,warmth:0,color:0,softness:0,preserve_warm_ppm:0,adaptive:true,palette:vec![]}}
 fn base()->Program{Program::Sdr{nodes:vec![],output:0,lut_cube:None}}
 #[test]fn neutral_identity_and_parallel_mix(){let mut r=recipe();let x=[0.2,0.4,0.6];let p=r.append(&base(),1,1000000).unwrap().compile(1).unwrap();assert_eq!(p.prepare(0).apply(x,0.5,0.5),x);r.mix_ppm=1000000;let b=r.append(&base(),1,1000000).unwrap().compile(1).unwrap().prepare(0).apply(x,0.5,0.5);r.mix_ppm=500000;let c=r.append(&base(),1,1000000).unwrap().compile(1).unwrap().prepare(0).apply(x,0.5,0.5);for i in 0..3{assert!((c[i]-(x[i]+b[i])*0.5).abs()<1e-6)}}
 #[test]fn palette_protects_both_branches(){let mut r=recipe();r.style=Style::Noir;r.mix_ppm=500000;r.palette=vec![PaletteColor{hue_deg:0,width_deg:25,min_chroma_ppm:20000},PaletteColor{hue_deg:240,width_deg:25,min_chroma_ppm:20000}];let p=r.append(&base(),1,1000000).unwrap().compile(1).unwrap();let g=p.prepare(0);for x in [[0.7,0.1,0.1],[0.1,0.1,0.7]]{assert_eq!(g.apply(x,0.5,0.5),x)}let x=[0.1,0.7,0.1];assert_ne!(g.apply(x,0.5,0.5),x);}
 #[test]fn invalid_recipe_rejected(){let mut r=recipe();r.mix_ppm=1000001;assert!(r.append(&base(),1,1000000).is_err())}
 #[test]fn adaptive_uses_real_program(){let mut r=recipe();r.style=Style::Cinema;let s=vec![(0..64).map(|i|[0.05+0.8*i as f32/63.;3]).collect()];let p=propose(&r,&base(),1,&[0],&s,8,8).unwrap();assert!(p.accepted);assert!(p.after.white_fraction<=p.before.white_fraction+0.005);}
}
