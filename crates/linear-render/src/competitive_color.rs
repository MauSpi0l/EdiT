//! CE2.6 independent digital certification. Synthetic fixtures are not camera footage.
use douno_core::Result;
use douno_color::{authority::scene::{ScenePixel,Extrapolation,curves::Interpolation,primary::{Primary,PrimaryStack,Control,Influence}},craft_full::Gamut};
use crate::{compositor::{Canvas,Pixel,Blend},scene_program::{SceneProgram,CurveControl,CurveSpec,Axis,Coordinates},color_constraints::{Goal,GoalKind,Region}};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{path::Path,fs};
const W:usize=128;const H:usize=72;const FRAMES:usize=4;
const CASES:[&str;9]=["signed_ramp","synthetic_chart","log_slog3_yuv","overexposed","underexposed","skin_proxy","saturated_product_proxy","mixed_light_gradient","multicamera_proxy"];
fn hash(b:&[u8])->String{format!("{:x}",Sha256::digest(b))}
fn save(dir:&Path,name:&str,b:&[u8])->Result<Value>{let path=dir.join(name);fs::write(&path,b)?;Ok(json!({"path":name,"sha256":hash(b),"bytes":b.len()}))}
fn exposure(ev:f32)->SceneProgram{SceneProgram{primaries:PrimaryStack{controls:vec![Control{influence:Influence::All,strength:1.,operations:vec![Primary::Exposure{ev}]}]},..Default::default()}}
fn curve(mode:Interpolation,points:Vec<[f64;2]>,tangents:Vec<f64>,periodic:bool,mono:bool)->CurveSpec{CurveSpec{points,interpolation:mode,extrapolation:Extrapolation::Linear,tangents,periodic,monotone:mono,no_overshoot:true}}
fn program()->SceneProgram{let mut p=exposure(0.375);p.curves.push(CurveControl{axis:Axis::Rgb,coordinates:Coordinates::Linear,curve:curve(Interpolation::Hermite,vec![[0.,0.],[1.,1.]],vec![0.5,1.5],false,true),strength:1.,keys:vec![],region:None,protection:vec![],geometry_keys:vec![]});p}
/// Independent polynomial oracle: Hermite with endpoint slopes 0.5 and 1.5
/// reduces to (x+x²)/2, with tangent-line extrapolation outside [0,1].
fn oracle(x:f32)->f64{let x=x as f64*2f64.powf(0.375);if x<0.{0.5*x}else if x>1.{1.+1.5*(x-1.)}else{(x+x*x)/2.}}
fn slog3(code:f64)->f64{if code>=171.2102946929{0.19*10f64.powf((code-420.)/261.5)-0.01}else{(code-95.)*0.01125/(171.2102946929-95.)}}
fn fixture(case:usize,frame:usize)->Result<(Canvas,Option<Vec<u8>>,f64)>{
 let mut c=Canvas::new(W,H)?;let mut wire=None;let mut ingress_error=0f64;
 if case==2{
  let mut bytes=Vec::new();for i in 0..W*H{let code=(i%W*1023/(W-1))as u16;bytes.extend(code.to_le_bytes());}for _ in 0..W*H*2{bytes.extend(512u16.to_le_bytes());}
  let cam=crate::camera_raster::NativeCamera::from_yuv(douno_color::craft_full::ColorSpace::SLog3SGamut3,&json!({"pix_fmt":"yuv444p10le","color_range":"pc","color_space":"bt709"}))?;
  let mut decoded=Vec::new();cam.decode(&bytes,W,H,&mut decoded)?;
  for(i,p)in c.pixels.iter_mut().enumerate(){let f=|k:usize|f32::from_le_bytes(decoded[i*16+k*4..i*16+k*4+4].try_into().unwrap());let rgb=[f(0),f(1),f(2)];let expected=slog3((i%W*1023/(W-1))as f64);for x in rgb{ingress_error=ingress_error.max((x as f64-expected).abs()/expected.abs().max(1.));}*p=Pixel::from_straight(rgb,1.);}
  wire=Some(bytes);
 }else{for(i,p)in c.pixels.iter_mut().enumerate(){let x=(i%W)as f32/(W-1)as f32;let y=(i/W)as f32/(H-1)as f32;let t=frame as f32/3.;let rgb=match case{
  0=>[-0.25+x*4.,x,y],
  1=>{let row=(i/W)*4/H;let col=(i%W)*6/W;let a=(row*6+col)as f32/23.;[a,((col*3+row)%7)as f32/7.,((row*2+col)%5)as f32/5.]},
  3=>[2.+x*10.,0.5+y*3.,0.18+x*2.],
  4=>[x*0.018,y*0.012,0.002+x*0.008],
  5=>{let a=0.25+0.75*x;[0.58*a,0.29*a,0.17*a]},
  6=>{if (x-0.25-t*0.4).abs()<0.15&&(y-0.5).abs()<0.3{[0.9,0.015,0.08]}else{[0.08,0.3,0.72]}},
  7=>[0.1+0.7*x,0.1+0.6*y,0.75-0.6*x],
  _=>{let a=Pixel::from_straight([0.1+x*0.7,0.18,0.3],1.);let b=Pixel::from_straight([0.3,0.14+y*0.4,0.8-x*0.5],0.2+0.6*t);b.over(a,Blend::Normal).rgb}
 };*p=Pixel::from_straight(rgb,1.);}}
 Ok((c,wire,ingress_error))
}
fn raw(c:&Canvas)->Vec<u8>{c.linear_pixels().iter().flat_map(|p|p.rgb.into_iter().flat_map(f32::to_le_bytes)).collect()}
fn quantile(v:&mut[f64],q:f64)->f64{v.sort_by(f64::total_cmp);v[((q*v.len()as f64).ceil()as usize).clamp(1,v.len())-1]}
/// CIEDE2000, unit parametric factors. Lab coordinates share a reference white.
pub fn delta_e00(a:[f64;3],b:[f64;3])->f64{
 let [l1,a1,b1]=a;let [l2,a2,b2]=b;let c1=a1.hypot(b1);let c2=a2.hypot(b2);let c=(c1+c2)/2.;let g=0.5*(1.-(c.powi(7)/(c.powi(7)+25f64.powi(7))).sqrt());
 let a1=(1.+g)*a1;let a2=(1.+g)*a2;let c1=a1.hypot(b1);let c2=a2.hypot(b2);let hue=|a:f64,b:f64|if a==0.&&b==0.{0.}else{b.atan2(a).to_degrees().rem_euclid(360.)};let h1=hue(a1,b1);let h2=hue(a2,b2);
 let dh=if c1*c2==0.{0.}else if (h2-h1).abs()<=180.{h2-h1}else if h2<=h1{h2-h1+360.}else{h2-h1-360.};
 let hm=if c1*c2==0.{h1+h2}else if (h1-h2).abs()<=180.{(h1+h2)/2.}else if h1+h2<360.{(h1+h2+360.)/2.}else{(h1+h2-360.)/2.};
 let lm=(l1+l2)/2.;let cm=(c1+c2)/2.;let cos=|x:f64|x.to_radians().cos();
 let t=1.-0.17*cos(hm-30.)+0.24*cos(2.*hm)+0.32*cos(3.*hm+6.)-0.20*cos(4.*hm-63.);
 let sl=1.+0.015*(lm-50.).powi(2)/(20.+(lm-50.).powi(2)).sqrt();let sc=1.+0.045*cm;let sh=1.+0.015*cm*t;
 let rt=-2.*(cm.powi(7)/(cm.powi(7)+25f64.powi(7))).sqrt()*(60.*(-((hm-275.)/25.).powi(2)).exp()).to_radians().sin();
 let dl=(l2-l1)/sl;let dc=(c2-c1)/sc;let dh=2.*(c1*c2).sqrt()*(dh/2.).to_radians().sin()/sh;(dl*dl+dc*dc+dh*dh+rt*dc*dh).max(0.).sqrt()
}
/// Only for controlled in-gamut SDR Rec709 relative linear samples (D65).
pub fn lab(rgb:[f32;3])->[f64;3]{let [r,g,b]=rgb.map(|v|v as f64);let x=(0.4123908*r+0.3575843*g+0.1804808*b)/0.9504559;let y=0.2126390*r+0.7151687*g+0.0721923*b;let z=(0.0193308*r+0.1191948*g+0.9505322*b)/1.0890578;let f=|v:f64|if v>216./24389.{v.cbrt()}else{(24389./27.*v+16.)/116.};[116.*f(y)-16.,500.*(f(x)-f(y)),200.*(f(y)-f(z))]}
fn curve_checks()->Result<Value>{
 let mut monotone=0;let mut cases=0;
 for m in [Interpolation::Linear,Interpolation::Cubic,Interpolation::Hermite,Interpolation::Pchip]{let s=curve(m,vec![[0.,0.],[0.5,0.5],[1.,1.]],if m==Interpolation::Hermite{vec![1.;3]}else{vec![]},false,true);let c=s.prepare()?;let samples=c.samples(0.,1.,4096)?;cases+=1;if samples.windows(2).all(|p|p[1][1]>=p[0][1]){monotone+=1}}
 let p=curve(Interpolation::Pchip,vec![[0.,0.],[0.25,1.],[0.75,-1.],[1.,0.]],vec![],true,false).prepare()?;let e=1e-7;let jump=(p.sample(0.)?-p.sample(1.)?).abs();let slope_jump=((p.sample(e)?-p.sample(0.)?)/e-(p.sample(1.)?-p.sample(1.-e)?)/e).abs();
 Ok(json!({"monotone_cases":cases,"monotone_passed":monotone,"periodic_seam_jump":jump,"periodic_slope_difference":slope_jump,"passed":monotone==cases&&jump==0.&&slope_jump<=1e-3}))
}
fn protected_test()->Result<Value>{
 let mut c=fixture(6,0)?.0;let source=c.linear_pixels().to_vec();let goal=Goal{protected_track:vec![],kind:GoalKind::Ambience,amount:1.,region:None,protected_region:Some(Region{x:0.1,y:0.2,w:0.3,h:0.6}),protected_color:None,color_radius:0.04,target_rgb:None,protect_highlights:false};
 let mut p=SceneProgram::default();p.constraint_layers.push(crate::scene_program::ConstraintLayer{primaries:PrimaryStack{controls:vec![Control{influence:Influence::All,strength:1.,operations:vec![Primary::Wheel{ev:0.,tint:[0.035,0.,-0.035]}]}]},goal:Some(goal)});
 c.apply_scene_program(&p.prepare(0)?)?;let(mut max,mut count,mut outside_changed)=(0f64,0,0);
 for(i,(a,b))in source.iter().zip(c.linear_pixels()).enumerate(){let u=(i%W)as f32/W as f32+0.5/W as f32;let v=(i/W)as f32/H as f32+0.5/H as f32;if (0.1..=0.4).contains(&u)&&(0.2..=0.8).contains(&v){count+=1;max=max.max(delta_e00(lab(a.rgb),lab(b.rgb)));}else if a!=b{outside_changed+=1}}
 Ok(json!({"protected_pixels":count,"max_delta_e00":max,"outside_changed":outside_changed,"passed":count>0&&max<=1.&&outside_changed>0,"domain":"controlled SDR Rec709 D65; synthetic product proxy"}))
}
pub fn run(dir:&Path,commit:&str,gpu:bool)->Result<Value>{
 if commit.len()!=40||!commit.bytes().all(|x|x.is_ascii_hexdigit()){return Err("Exact 40-character Git SHA required".into())}fs::create_dir_all(dir)?;
 let p=program();let mut results=vec![];let mut all_pass=true;
 let mut backend=if gpu{Some(crate::gpu::Backend::new(crate::tiles::Provider::Gpu,W*H)?)}else{None};
 let mut max_pq=0u32;let mut gpu_dispatches=0u64;
 for(case,name)in CASES.iter().enumerate(){let mut src=vec![];let mut output=vec![];let mut fp64=vec![];let mut errors=vec![];let mut neutral_mismatch=0;let mut reversibility=0f64;let mut ingress=0f64;let mut native_wire=vec![];
  for frame in 0..FRAMES{let(mut c,wire,e)=fixture(case,frame)?;ingress=ingress.max(e);if let Some(w)=wire{native_wire.push(save(dir,&format!("{name}-{frame}.yuv444p10le"),&w)?);}
   let original=c.linear_pixels().to_vec();src.extend(raw(&c));
   c.apply_scene_program(&SceneProgram::default().prepare(frame as u64)?)?;for(a,b)in original.iter().zip(c.linear_pixels()){neutral_mismatch+=usize::from(a.a.to_bits()!=b.a.to_bits()||a.rgb.map(f32::to_bits)!=b.rgb.map(f32::to_bits));}
   c.apply_scene_program(&exposure(2.).prepare(frame as u64)?)?;c.apply_scene_program(&exposure(-2.).prepare(frame as u64)?)?;for(a,b)in original.iter().zip(c.linear_pixels()){for i in 0..3{reversibility=reversibility.max((a.rgb[i]as f64-b.rgb[i]as f64).abs());}}
   c.pixels.copy_from_slice(&original);c.apply_scene_program(&p.prepare(frame as u64)?)?;
   for(a,b)in original.iter().zip(c.linear_pixels()){for i in 0..3{let z=oracle(a.rgb[i]);fp64.extend(z.to_le_bytes());errors.push((z-b.rgb[i]as f64).abs()/z.abs().max(1.));}}
   output.extend(raw(&c));
   if let Some(b)=backend.as_mut(){// same Rec2020 input semantics on both backends for digital PQ10 parity.
    let mut a=Canvas::new(W,H)?;a.pixels.copy_from_slice(&original);let mut g=Canvas::new(W,H)?;g.copy_linear_from(&a)?;
    let ready=p.prepare_gamut(frame as u64,Gamut::Bt2020)?;a.apply_scene_program(&ready)?;let before=b.dispatches;crate::tiles::apply_interactive_scene(&mut g,&ready,b)?;gpu_dispatches+=b.dispatches-before;if b.dispatches==before{return Err("GPU candidate did not dispatch".into())}
    let cfg=crate::hdr_delivery::Settings::default();let scale=(cfg.white_nits/10000.)as f32;for(a,g)in a.linear_pixels().iter().zip(g.linear_pixels()){let x=crate::hdr_pipeline::pq10_word(a.rgb.map(|v|v*scale),&cfg);let y=crate::hdr_pipeline::pq10_word(g.rgb.map(|v|v*scale),&cfg);for k in 0..3{max_pq=max_pq.max(((x>>(10*k))&1023).abs_diff((y>>(10*k))&1023));}}
   }
  }
  let p99=quantile(&mut errors,0.99);let max=*errors.last().unwrap();let passed=neutral_mismatch==0&&reversibility==0.&&p99<=1e-5&&ingress<=1e-5;all_pass&=passed;
  results.push(json!({"case":name,"origin":"synthetic","width":W,"height":H,"frames":FRAMES,"components":errors.len(),"neutral_mismatch":neutral_mismatch,"reversible_max_abs":reversibility,"fp32_p99_scaled":p99,"fp32_max_scaled":max,"log_ingress_max_scaled":if case==2{Some(ingress)}else{None},"passed":passed,"native_wire":native_wire,"source":save(dir,&format!("{name}.rgb32f"),&src)?,"actual":save(dir,&format!("{name}-edit.rgb32f"),&output)?,"oracle":save(dir,&format!("{name}-oracle.rgb64f"),&fp64)?}));
 }
 let curves=curve_checks()?;let protection=protected_test()?;all_pass&=curves["passed"]==true&&protection["passed"]==true;if gpu{all_pass&=max_pq<=1;}
 let report=json!({"schema":"ce2-certification-v1","commit":commit,"scope":"synthetic raster sequence; no camera footage or commercial editors","arch":std::env::consts::ARCH,"os":std::env::consts::OS,"fixture_version":1,"error_contract":"abs(error)/max(1,abs(FP64 reference)); per case P99 nearest rank","cases":results,"curves":curves,"protection":protection,"gpu":if gpu{json!({"dispatches":gpu_dispatches,"max_pq10_code_delta":max_pq,"physical_adapter":backend.as_ref().and_then(|b|b.physical_adapter()),"scope":"digital PQ10; not monitor measurement"})}else{Value::Null},"competitive":"NOT_MEASURED","passed":all_pass});
 fs::write(dir.join("report.json"),serde_json::to_vec_pretty(&report)?)?;Ok(report)
}
#[cfg(test)]mod tests{use super::*;#[test]fn published_delta_e00_pairs(){for(a,b,want)in [([50.,2.6772,-79.7751],[50.,0.,-82.7485],2.0425),([50.,3.1571,-77.2803],[50.,0.,-82.7485],2.8615),([50.,2.8361,-74.0200],[50.,0.,-82.7485],3.4412)]{assert!((delta_e00(a,b)-want).abs()<0.0001);assert!((delta_e00(b,a)-want).abs()<0.0001);}assert_eq!(delta_e00([50.,0.,0.],[50.,0.,0.]),0.);}}
