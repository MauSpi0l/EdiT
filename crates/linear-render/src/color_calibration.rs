//! SDR Rec.709 D65 regional color measurement and held-out camera matching.
use serde::{Serialize,Deserialize};
use douno_core::Result;
pub fn lab(rgb:[f64;3])->[f64;3]{
 let [r,g,b]=rgb;let xyz=[0.4123907993*r+0.3575843394*g+0.1804807884*b,0.2126390059*r+0.7151686788*g+0.0721923154*b,0.0193308187*r+0.1191947798*g+0.9505321522*b];
 let f=|v:f64|if v>216./24389.{v.cbrt()}else{(24389./27.*v+16.)/116.};
 let [x,y,z]=[f(xyz[0]/0.9504559271),f(xyz[1]),f(xyz[2]/1.0890577508)];[116.*y-16.,500.*(x-y),200.*(y-z)]
}
/// CIEDE2000, unit parametric factors. Sharma/Wu/Dalal (2005).
pub fn delta_e(a:[f64;3],b:[f64;3])->f64{
 let [l1,a1,b1]=a;let [l2,a2,b2]=b;let c1=a1.hypot(b1);let c2=a2.hypot(b2);let c=(c1+c2)/2.;
 let ratio=|c:f64|{let t=(c/25.).powi(7);(t/(1.+t)).sqrt()};
 let g=0.5*(1.-ratio(c));let a1=(1.+g)*a1;let a2=(1.+g)*a2;let c1=a1.hypot(b1);let c2=a2.hypot(b2);
 let hue=|a:f64,b:f64|if a==0.&&b==0.{0.}else{b.atan2(a).to_degrees().rem_euclid(360.)};
 let h1=hue(a1,b1);let h2=hue(a2,b2);let dh=if c1*c2==0.{0.}else if (h2-h1).abs()<=180.{h2-h1}else if h2<=h1{h2-h1+360.}else{h2-h1-360.};
 let dl=l2-l1;let dc=c2-c1;let dh=2.*(c1*c2).sqrt()*(dh/2.).to_radians().sin();
 let l=(l1+l2)/2.;let c=(c1+c2)/2.;
 let h=if c1*c2==0.{h1+h2}else if (h1-h2).abs()<=180.{(h1+h2)/2.}else if h1+h2<360.{(h1+h2+360.)/2.}else{(h1+h2-360.)/2.};
 let cos=|v:f64|v.to_radians().cos();let t=1.-0.17*cos(h-30.)+0.24*cos(2.*h)+0.32*cos(3.*h+6.)-0.20*cos(4.*h-63.);
 let sl=1.+0.015*(l-50.).powi(2)/(20.+(l-50.).powi(2)).sqrt();let sc=1.+0.045*c;let sh=1.+0.015*c*t;
 let rt=-2.*ratio(c)*(60.*(-((h-275.)/25.).powi(2)).exp()).to_radians().sin();
 let (x,y,z)=(dl/sl,dc/sc,dh/sh);(x*x+y*y+z*z+rt*y*z).max(0.).sqrt()
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patch{pub name:String,pub measured:[f64;3],pub target:[f64;3],pub validation:bool}
#[derive(Debug,Serialize)]
pub struct Score{pub name:String,pub before:f64,pub after:f64,pub validation:bool}
#[derive(Debug,Serialize)]
pub struct Fit{pub matrix_ppm:[[i32;3];3],pub condition_bound:f64,pub training:usize,pub validation:usize,pub before_mean:f64,pub after_mean:f64,pub before_max:f64,pub after_max:f64,pub accepted:bool,pub scores:Vec<Score>}
fn valid(x:[f64;3])->bool{x.iter().all(|v|v.is_finite()&&(0.0..=1.).contains(v))}
/// Modified Gram-Schmidt with reorthogonalization, no normal equations.
/// Holdout rows NEVER participate in the solve.
pub fn fit(patches:&[Patch])->Result<Fit>{
 if patches.len()>64||patches.iter().any(|p|p.name.is_empty()||p.name.len()>128||!valid(p.measured)||!valid(p.target)){return Err("Invalid calibration patches".into())}
 let train:Vec<_>=patches.iter().filter(|p|!p.validation).collect();let n=train.len();let held=patches.len()-n;
 if n<6||held<3{return Err("At least six training and three independent validation patches required".into())}
 let mut q:[Vec<f64>;3]=std::array::from_fn(|j|train.iter().map(|p|p.measured[j]).collect());let mut r=[[0f64;3];3];
 for j in 0..3{for _ in 0..2{for i in 0..j{let d=q[i].iter().zip(&q[j]).map(|(a,b)|a*b).sum::<f64>();r[i][j]+=d;for k in 0..n{let v=q[i][k];q[j][k]-=d*v}}}r[j][j]=q[j].iter().map(|x|x*x).sum::<f64>().sqrt();if r[j][j]<1e-8{return Err("Rank deficient calibration patches".into())}for v in &mut q[j]{*v/=r[j][j]}}
 let solve=|rhs:[f64;3]|{let mut x=[0.;3];for i in (0..3).rev(){x[i]=(rhs[i]-(i+1..3).map(|j|r[i][j]*x[j]).sum::<f64>())/r[i][i]}x};
 let inv:[[f64;3];3]=std::array::from_fn(|j|solve(std::array::from_fn(|i|if i==j{1.}else{0.})));
 let norm=|a:&[[f64;3];3]|a.iter().flatten().map(|v|v*v).sum::<f64>().sqrt();let condition=norm(&r)*norm(&inv);
 if !condition.is_finite()||condition>100.{return Err("Ill-conditioned calibration; choose more diverse patches".into())}
 let mut matrix=[[0i32;3];3];for k in 0..3{let x=solve(std::array::from_fn(|j|q[j].iter().zip(&train).map(|(v,p)|v*p.target[k]).sum()));for j in 0..3{if !(-3.0..=3.).contains(&x[j]){return Err("Matrix outside professional bounds".into())}matrix[k][j]=(x[j]*1000000.).round()as i32}}
 // Evaluate the ACTUAL grade including quantization and gamut mapping.
 let grade=crate::color_program::VisualGrade{matrix_ppm:matrix,..Default::default()}.compile(1)?;
 let active=grade.active(0);
 let mut scores=vec![];let(mut sb,mut sa,mut mb,mut ma)=(0f64,0f64,0f64,0f64);
 for p in patches{let x=p.measured.map(|v|v as f32);let y=active.as_ref().map_or(x,|g|g.apply(x,0.5,0.5));let before=delta_e(lab(p.measured),lab(p.target));let after=delta_e(lab(y.map(f64::from)),lab(p.target));
 if p.validation{sb+=before;sa+=after;mb=mb.max(before);ma=ma.max(after)}
 scores.push(Score{name:p.name.clone(),before,after,validation:p.validation});}
 Ok(Fit{matrix_ppm:matrix,condition_bound:condition,training:n,validation:held,before_mean:sb/held as f64,after_mean:sa/held as f64,before_max:mb,after_max:ma,accepted:sa+1e-4<sb&&ma<=mb+0.1,scores})
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region{pub bounds_ppm:[u32;4]}
#[derive(Debug,Serialize)]
pub struct Measurement{pub rgb:[f64;3],pub lab:[f64;3],pub samples:usize,pub near_clip_fraction:f64,pub spread_de76:f64}
pub fn measure(pixels:&[[f32;3]],w:usize,h:usize,roi:&Region)->Result<Measurement>{
 let [x0,y0,x1,y1]=roi.bounds_ppm;if w==0||h==0||w>192||h>192||pixels.len()!=w*h||x0>=x1||y0>=y1||x1>1000000||y1>1000000{return Err("Invalid region geometry".into())}
 let mut values=vec![];for y in 0..h{for x in 0..w{let u=((x as u64*2+1)*500000/w as u64)as u32;let v=((y as u64*2+1)*500000/h as u64)as u32;if u>=x0&&u<x1&&v>=y0&&v<y1{let p=pixels[y*w+x].map(f64::from);if !valid(p){return Err("Invalid region signal".into())}values.push(p)}}}
 if values.len()<9{return Err("Region needs at least nine sample pixels".into())}
 let n=values.len();let rgb=std::array::from_fn(|k|values.iter().map(|p|p[k]).sum::<f64>()/n as f64);let l=lab(rgb);
 let spread=(values.iter().map(|p|lab(*p).iter().zip(l).map(|(a,b)|(a-b).powi(2)).sum::<f64>()).sum::<f64>()/n as f64).sqrt();
 let clipped=values.iter().filter(|p|p.iter().any(|v|*v<=0.001||*v>=0.999)).count();
 Ok(Measurement{rgb,lab:l,samples:n,near_clip_fraction:clipped as f64/n as f64,spread_de76:spread})
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn published_delta_e(){for(a,b,e)in [
 ([50.,2.6772,-79.7751],[50.,0.,-82.7485],2.0425),([50.,3.1571,-77.2803],[50.,0.,-82.7485],2.8615),([50.,2.8361,-74.0200],[50.,0.,-82.7485],3.4412),([50.,-1.3802,-84.2814],[50.,0.,-82.7485],1.0000),([50.,0.,0.],[50.,-1.,2.],2.3669),([50.,2.49,-0.001],[50.,-2.49,0.001],7.1792)]{assert!((delta_e(a,b)-e).abs()<0.0001);assert!((delta_e(a,b)-delta_e(b,a)).abs()<1e-10)}}
 #[test]fn exact_fit_and_holdout(){let x=[[0.6,0.1,0.1],[0.1,0.6,0.1],[0.1,0.1,0.6],[0.5,0.5,0.1],[0.5,0.1,0.5],[0.1,0.5,0.5],[0.3,0.2,0.4],[0.4,0.3,0.2],[0.2,0.4,0.3]];let p:Vec<_>=x.iter().enumerate().map(|(i,&x)|Patch{name:i.to_string(),measured:x,target:[x[0]*0.9,x[1]*1.1,x[2]],validation:i>=6}).collect();let f=fit(&p).unwrap();assert!(f.accepted&&f.after_mean<0.001);assert_eq!(f.matrix_ppm,[[900000,0,0],[0,1100000,0],[0,0,1000000]]);let mut bad=p.clone();for z in &mut bad[6..]{z.target=z.measured;}assert!(!fit(&bad).unwrap().accepted);for z in &mut bad{z.measured=[0.3;3]}assert!(fit(&bad).is_err());}
 #[test]fn region_mean(){let mut x=vec![[0.2,0.3,0.4];64];x[0]=[1.;3];let m=measure(&x,8,8,&Region{bounds_ppm:[250000,250000,750000,750000]}).unwrap();assert_eq!(m.samples,16);assert!(m.spread_de76<1e-9&&m.near_clip_fraction==0.);}
}

#[derive(Debug,Serialize)]
pub struct RegionalMatch{pub program:crate::color_program::Program,pub before_de00:f64,pub after_de00:f64,pub accepted:bool,pub strength_ppm:u32}
/// Single-frame, source-space regional proposal. Use real graph (including
/// output LUT) for candidate scoring, not a promise that RGB ratios match Lab.
pub fn match_region(base:&crate::color_program::Program,frames:u64,local:u64,pixels:&[[f32;3]],w:usize,h:usize,roi:&Region,target:[f64;3])->Result<RegionalMatch>{
 use crate::color_program::{Program,GradeNode,VisualGrade,VisualPrimaries};
 if !valid(target)||local>=frames{return Err("Invalid regional target".into())}
 let Program::Sdr{nodes,output,lut_cube}=base else{return Err("Regional matching requires SDR".into())};
 if nodes.len()>=32{return Err("Regional match node budget".into())}
 measure(pixels,w,h,roi)?;
 let render=|p:&Program|->Result<Vec<[f32;3]>>{let c=p.compile(frames)?;let g=c.prepare(local);Ok(pixels.iter().enumerate().map(|(i,&x)|g.apply(x,((i%w)as f32+0.5)/w as f32,((i/w)as f32+0.5)/h as f32)).collect())};
 let baseline=render(base)?;let before=measure(&baseline,w,h,roi)?;let target_lab=lab(target);let d0=delta_e(before.lab,target_lab);
 let [x0,y0,x1,y1]=roi.bounds_ppm;
 let alpha:Vec<u16>=(0..w*h).map(|i|{let x=((i%w)as u64*2+1)*500000/w as u64;let y=((i/w)as u64*2+1)*500000/h as u64;if x<x0 as u64||x>=x1 as u64||y<y0 as u64||y>=y1 as u64{return 0}let dx=(x-x0 as u64).min(x1 as u64-x)as f64/((x1-x0)as f64*0.1);let dy=(y-y0 as u64).min(y1 as u64-y)as f64/((y1-y0)as f64*0.1);let t=dx.min(dy).clamp(0.,1.);(65535.*t*t*(3.-2.*t)).round()as u16}).collect();
 let mask=crate::raster_mask::from_alpha16(w,h,&alpha).ok_or("Regional mask storage budget")?;
 let gains=std::array::from_fn(|k|((target[k]/before.rgb[k].max(0.01)).clamp(0.5,2.)*1000000.).round()as u32);
 let mut best=RegionalMatch{program:base.clone(),before_de00:d0,after_de00:d0,accepted:false,strength_ppm:0};
 for strength in [1000000,750000,500000,250000]{
  let grade=VisualGrade{primaries:VisualPrimaries{gain_ppm:gains,..Default::default()},strength_ppm:strength,spatial:Some(crate::spatial_color::Selection{start_frame:local,hold:false,invert:false,masks:vec![mask.clone()]}),..Default::default()};
  let mut graph=nodes.clone();graph.push(GradeNode::Visual{input:*output,grade:Box::new(grade)});let p=Program::Sdr{output:graph.len(),nodes:graph,lut_cube:lut_cube.clone()};
  let after_pixels=render(&p)?;let after=measure(&after_pixels,w,h,roi)?;let d=delta_e(after.lab,target_lab);
  if d+0.05<best.after_de00&&after.near_clip_fraction<=before.near_clip_fraction+0.005&&after.spread_de76<=before.spread_de76+3.{best=RegionalMatch{program:p,before_de00:d0,after_de00:d,accepted:true,strength_ppm:strength};}
 }
 Ok(best)
}
#[cfg(test)]mod match_tests{use super::*;use crate::color_program::Program;
 #[test]fn localized_match_improves_and_leaves_other_frames(){let x=vec![[0.2,0.3,0.4];32*32];let base=Program::Sdr{nodes:vec![],output:0,lut_cube:None};let p=match_region(&base,3,1,&x,32,32,&Region{bounds_ppm:[250000,250000,750000,750000]},[0.3,0.3,0.3]).unwrap();assert!(p.accepted&&p.after_de00<p.before_de00);let c=p.program.compile(3).unwrap();assert_eq!(c.prepare(0).apply(x[0],0.5,0.5),x[0]);assert_eq!(c.prepare(1).apply(x[0],0.05,0.05),x[0]);}
}
