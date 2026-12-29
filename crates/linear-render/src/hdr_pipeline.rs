//! Explicit display-referred Rec.2020 linear light. Internal 1.0 = 10000 cd/m².
use crate::{compositor::{Style,Blend},hdr_delivery::Settings};
use douno_core::Result;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Signal { Sdr709, Pq2020, Hlg2020 }
pub fn signal(v:&serde_json::Value)->Result<Signal>{
 let p=v["color_primaries"].as_str().unwrap_or("");
 let t=v["color_transfer"].as_str().unwrap_or("");
 let m=v["color_space"].as_str().unwrap_or("");
 if !matches!(v["color_range"].as_str(),Some("tv"|"pc")) {return Err("HDR requires explicit input range".into())}
 let pix=v["pix_fmt"].as_str().unwrap_or("");if pix.starts_with("yuva")||pix.starts_with("gbrap")||matches!(pix,"rgba"|"bgra"|"argb"|"abgr"|"rgba64le"|"rgba64be"|"ya8"|"ya16le"|"ya16be"){return Err("HDR native source alpha requires explicit alpha-preserving adapter".into())}
 match (p,t,m){("bt709","bt709","bt709")=>Ok(Signal::Sdr709),("bt2020","smpte2084","bt2020nc")=>Ok(Signal::Pq2020),("bt2020","arib-std-b67","bt2020nc")=>Ok(Signal::Hlg2020),_=>Err(format!("Unsupported HDR timeline signal: {p:?}/{t:?}/{m:?}; no guessing").into())}
}
pub fn input_filter(s:Signal,full:bool)->String{
 let range=if full{"full"}else{"limited"};
 let (prim,transfer,matrix,target)=match s{Signal::Sdr709=>("709","709","709","linear"),Signal::Pq2020=>("2020","smpte2084","2020_ncl","smpte2084"),Signal::Hlg2020=>("2020","arib-std-b67","2020_ncl","arib-std-b67")};
 format!("showinfo,zscale=pin={prim}:tin={transfer}:min={matrix}:rin={range}:p=2020:t={target}:m=gbr:r=full,format=gbrp16le,format=rgba64le")
}
pub fn check_style(cfg:&Settings,style:&Style)->Result<()>{
 cfg.validate()?;
 if style.motion.layers.iter().any(|l|l.paint.uses_video()){return Err("Video-filled typography currently requires SDR; HDR source-aware graphics path not yet admitted".into())}
 if cfg.mode!="pq"||cfg.white_nits>cfg.knee_nits||style.render.proxy_dir.is_some()||style.graph.is_some()||style.grade.is_some()||style.lut_cube.is_some()||!style.color_layers.is_empty()||!style.groups.is_empty()||!style.clip_groups.is_empty()||!style.retime.is_empty()||style.optical.grain!=0.||style.spatial.enabled()||style.blur!=0.||style.sharpen!=0.||style.vignette||style.grain!=0||style.layers.values().any(|l|l.color_program.as_ref().is_some_and(|p|!p.is_hdr())||l.optics.gamma||l.optics.matte.is_some()||l.chroma.is_some()||l.keyer.is_some()||l.feather_mask.is_some()||l.tracked_mask.is_some()||l.graph.is_some()||!l.color_layers.is_empty()||l.brightness!=0.||l.saturation!=1.||!matches!(l.blend,Blend::Normal)){
 return Err("HDR V2 requires PQ output, reference white <= knee, neutral global grade and supported geometry/linear exposure/normal blend; unsupported effects are not discarded".into())
 }
 Ok(())
}
pub fn tables(cfg:&Settings)->(Vec<f32>,Vec<f32>){
 ((0..=65535).map(|i|i as f32/65535.*(cfg.white_nits/10000.)as f32).collect(),(0..=65535).map(|i|(crate::hdr::pq_decode(i as f64/65535.)/10000.)as f32).collect())
}
/// Premultiplied linear Rec.709 graphics -> linear Rec.2020 at reference white.
pub fn graphic(rgb:[f32;3],white:f64)->[f32;3]{
 let [r,g,b]=rgb;let s=(white/10000.)as f32;
 [(0.627404*r+0.329283*g+0.043313*b)*s,(0.069097*r+0.91954*g+0.011363*b)*s,(0.016391*r+0.088013*g+0.895596*b)*s]
}
pub fn map_nits(rgb:[f32;3],cfg:&Settings)->[f64;3]{
 let n=rgb.map(|x|x.max(0.) as f64*10000.);
 let y=0.2627*n[0]+0.678*n[1]+0.0593*n[2];
 let mut scale=if y>1e-9{crate::hdr_delivery::shoulder(y,cfg.knee_nits,cfg.peak_nits)/y}else{1.};
 let max=n.into_iter().fold(0.,f64::max);if max>0.{scale=scale.min(cfg.peak_nits/max);}
 n.map(|x|x*scale)
}
pub fn pq_rgb(rgb:[f32;3],cfg:&Settings)->[u16;3]{map_nits(rgb,cfg).map(|v|(crate::hdr::pq_encode(v)*65535.).round()as u16)}
/// DXGI R10G10B10A2_UNORM, full-range PQ/Rec.2020, opaque.
pub fn pq10_word(rgb:[f32;3],cfg:&Settings)->u32{
 let [r,g,b]=map_nits(rgb,cfg).map(|v|(crate::hdr::pq_encode(v)*1023.).round() as u32);
 r|(g<<10)|(b<<20)|(3<<30)
}
#[cfg(test)]mod monitor_pack_tests{use super::*;
 #[test]fn pack_order_and_precision(){let cfg=Settings::default();let x=[0.04,0.01,0.002];let p=pq10_word(x,&cfg);let q=pq_rgb(x,&cfg);assert_eq!(p>>30,3);for i in 0..3{let a=((p>>(10*i))&1023)as f64/1023.;assert!((a-q[i]as f64/65535.).abs()<=0.00051);}assert_eq!(pq10_word([0.;3],&cfg),3<<30);}
}
/// Explicit SDR approximation of the mastered signal; not a calibrated HDR display.
pub fn proof_linear709(rgb:[f32;3],cfg:&Settings)->[f32;3]{
 let n=map_nits(rgb,cfg);let y=0.2627*n[0]+0.678*n[1]+0.0593*n[2];
 let relative=y/cfg.white_nits;let scale=1./(1.+relative)/cfg.white_nits;
 let [r,g,b]=n.map(|x|(x*scale)as f32);
 let rgb709=[1.660491*r-0.587641*g-0.07285*b,-0.12455*r+1.1329*g-0.008349*b,-0.018151*r-0.100579*g+1.11873*b];
 crate::looks::gamut(rgb709)
}
pub fn proof_rgb(rgb:[f32;3],cfg:&Settings)->[u8;3]{proof_linear709(rgb,cfg).map(|v|(crate::compositor::encode_srgb(v)*255.).round() as u8)
}
#[cfg(test)]mod tests{use super::*;#[test]fn light_and_white(){
 let c=Settings::default();let(s,p)=tables(&c);assert!((s[65535] as f64*10000.-203.).abs()<0.001);
 assert!((p[65535]-1.).abs()<1e-6);let white=graphic([1.;3],203.);assert!(white.iter().all(|x|(*x as f64*10000.-203.).abs()<0.001));
 let a=crate::compositor::Pixel{rgb:[0.08;3],a:1.};let b=crate::compositor::Pixel{rgb:[0.01015;3],a:0.5};
 let blend=b.over(a,Blend::Normal);assert!((blend.rgb[0]-0.05015).abs()<1e-7);
 let q=pq_rgb([0.08;3],&c);assert!(crate::hdr::pq_decode(q[0] as f64/65535.)<800.);assert!(map_nits([1.;3],&c).iter().all(|x|*x<=1000.000001));
}
#[test]fn strict_tags(){assert!(signal(&serde_json::json!({"color_range":"tv","color_space":"bt709"})).is_err());assert_eq!(signal(&serde_json::json!({"color_range":"tv","color_space":"bt709","color_transfer":"bt709","color_primaries":"bt709"})).unwrap(),Signal::Sdr709);}
}

/// Prepared per-channel contributions for straight Chromium sRGB8 -> absolute
/// linear Rec.2020. Reuse Color Authority/ColorBridge, no per-pixel curve or
/// gamut matrix construction. Reference-white scaling is explicit (80–300 nits).
pub struct BrowserTransform{lut:[[[f32;3];256];3]}
impl BrowserTransform{
 pub fn new(white:f64)->Result<Self>{
  use douno_color::{authority::*,craft_full::{ColorPipeline,ColorSpace,WorkingSpace}};
  if !white.is_finite()||!(80.0..=300.).contains(&white){return Err("Invalid graphics reference white".into())}
  let signal=douno_color::authority::Signal{matrix:Matrix::Rgb,range:Range::Full,layout:Layout::Rgb,bits:8,alpha:Alpha::Straight,intent:Intent::Srgb,chroma:None,peak_nits:None,route:Route::ChromiumSdrLayer};
  let pipe=ColorPipeline{working:WorkingSpace::Rec2100Pq,..ColorPipeline::REC709};
  let sandwich=Sandwich::prepare(signal,pipe,ColorSpace::Rec2100Pq,203.)?;
  let mut lut=[[[0.;3];256];3];for c in 0..3{for i in 0..256{let mut v=[0.;3];v[c]=i as f32/255.;lut[c][i]=sandwich.rgb(v,1.)?.rgb.map(|x|x*(white/203.)as f32);}}
  Ok(Self{lut})
 }
 #[inline]pub fn pixel(&self,p:&[u8])->crate::compositor::Pixel{
  let a=p[3]as f32/255.;let r=self.lut[0][p[0]as usize];let g=self.lut[1][p[1]as usize];let b=self.lut[2][p[2]as usize];
  crate::compositor::Pixel{rgb:std::array::from_fn(|i|(r[i]+g[i]+b[i])*a),a}
 }
}
#[cfg(test)]mod browser_tests{use super::*;
 #[test]fn white_and_alpha_preserve_hdr(){let t=BrowserTransform::new(203.).unwrap();let p=t.pixel(&[255,255,255,128]);let bg=crate::compositor::Pixel{rgb:[0.08;3],a:1.};let v=p.over(bg,Blend::Normal);let want=(203.*128./255.+800.*127./255.)/10000.;for c in v.rgb{assert!((c-want).abs()<1e-6)}assert_eq!(t.pixel(&[255,5,255,0]).over(bg,Blend::Normal),bg);let white=t.pixel(&[255,255,255,255]);assert!(white.rgb.iter().all(|v|(*v-0.0203).abs()<1e-6));}
 #[test]fn table_matches_existing_graphics_matrix(){for white in [100.,203.,300.]{let t=BrowserTransform::new(white).unwrap();for p in [[255,0,0,255],[0,255,0,128],[0,0,255,255],[45,123,222,173]]{let a=p[3]as f32/255.;let rgb=[p[0],p[1],p[2]].map(|v|douno_color::Transfer::Srgb.decode(v as f32/255.)*a);let expected=graphic(rgb,white);let v=t.pixel(&p);for i in 0..3{assert!((v.rgb[i]-expected[i]).abs()<0.000003);}}}}
}

/// Fixed BT.2100 reference display (1000 nits, gamma 1.2).
/// Inverse OETF uses existing Filmcraft math. OOTF is applied to each native
/// pixel before interpolation, NOT to each channel independently or after blending.
pub fn hlg_table()->Vec<f32>{(0..=65535).map(|i|douno_color::advanced::hlg_scene(i as f32/65535.)).collect()}
pub fn hlg_display(p:crate::compositor::Pixel)->crate::compositor::Pixel{
 let rgb=p.straight();let y=(0.2627*rgb[0]+0.678*rgb[1]+0.0593*rgb[2]).max(0.);
 let scale=if y>0.{0.1*y.powf(0.2)}else{0.};
 crate::compositor::Pixel::from_straight(rgb.map(|v|v*scale),p.a)
}
#[cfg(test)]mod hlg_tests{use super::*;
 #[test]fn reference_display_matches_craft(){use douno_color::{authority::*,craft_full::{ColorPipeline,ColorSpace,WorkingSpace}};let s=douno_color::authority::Signal{matrix:Matrix::Rgb,range:Range::Full,layout:Layout::Rgb,bits:16,alpha:Alpha::Opaque,intent:Intent::Managed(ColorSpace::Rec2100Hlg),chroma:None,peak_nits:None,route:Route::NativeHighDepth};let p=ColorPipeline{working:WorkingSpace::Rec2100Pq,..ColorPipeline::REC709};let b=Sandwich::prepare(s,p,ColorSpace::Rec2100Pq,203.).unwrap();let table=hlg_table();for code in [[65535,65535,65535],[49151,49151,49151],[32768,20000,60000],[0,0,0]]{let native=hlg_display(crate::compositor::Pixel::from_straight(code.map(|v|table[v]),1.));let expected=b.rgb(code.map(|v|v as f32/65535.),1.).unwrap();for i in 0..3{assert!((native.rgb[i]-expected.rgb[i]).abs()<0.00001)}}}
}

/// Output signal identity is distinct from the working-space configuration.
/// HLG uses the fixed BT.2100 1000-nit reference display with gamma 1.2.
#[derive(Clone,Copy,Debug,PartialEq,Eq,serde::Serialize,serde::Deserialize)]
#[serde(rename_all="snake_case")]pub enum DeliveryTarget{Sdr,Pq,Hlg}
impl DeliveryTarget{
 pub fn parse(s:&str)->Result<Self>{match s{"sdr"=>Ok(Self::Sdr),"pq"=>Ok(Self::Pq),"hlg"=>Ok(Self::Hlg),_=>Err("Expected sdr, pq or hlg".into())}}
 pub fn tags(self)->(&'static str,&'static str,&'static str){match self{Self::Sdr=>("bt709","bt709","bt709"),Self::Pq=>("bt2020","smpte2084","bt2020nc"),Self::Hlg=>("bt2020","arib-std-b67","bt2020nc")}}
 pub fn validate(self,cfg:&Settings)->Result<()>{cfg.validate()?;if cfg.mode!="pq"||cfg.white_nits>cfg.knee_nits||self==Self::Hlg&&cfg.peak_nits!=1000.{return Err("Explicit PQ working configuration and 1000-nit HLG target required".into())}Ok(())}
}
pub fn delivery_rgb(rgb:[f32;3],cfg:&Settings,target:DeliveryTarget)->[u16;3]{
 match target{
  DeliveryTarget::Pq=>pq_rgb(rgb,cfg),
  DeliveryTarget::Sdr=>proof_linear709(rgb,cfg).map(|x|(crate::compositor::encode709(x)*65535.).round()as u16),
  DeliveryTarget::Hlg=>{
   let n=map_nits(rgb,cfg).map(|v|v/1000.);
   let y=0.2627*n[0]+0.678*n[1]+0.0593*n[2];if y<=0.{return [0;3]}
   // Inverse display OOTF. If scene gamut is exceeded, preserve RGB ratios
   // by scaling the entire vector before OETF (explicit highlight policy).
   let mut scene=n.map(|v|v*y.powf(-1./6.));let max=scene.into_iter().fold(1.,f64::max);scene=scene.map(|v|v/max);
   scene.map(|v|(douno_color::craft_full::hlg_oetf(v as f32).clamp(0.,1.)*65535.).round()as u16)
  }
 }
}
#[cfg(test)]mod delivery_tests{use super::*;
 #[test]fn hlg_inverse_reference(){let cfg=Settings::default();for n in [0.,1.,100.,203.,400.,800.,2000.]{let rgb=[n/10000.;3];let encoded=delivery_rgb(rgb,&cfg,DeliveryTarget::Hlg);let scene=encoded.map(|v|douno_color::advanced::hlg_scene(v as f32/65535.));let p=hlg_display(crate::compositor::Pixel::from_straight(scene,1.));let expected=map_nits(rgb,&cfg)[0];assert!((p.rgb[0]as f64*10000.-expected).abs()<0.15)}}
 #[test]fn sdr_proof_consistency(){let c=Settings::default();for x in [[0.;3],[0.02;3],[0.08,0.02,0.01]]{let y=delivery_rgb(x,&c,DeliveryTarget::Sdr).map(|v|(crate::compositor::encode_srgb(douno_color::Transfer::Bt709.decode(v as f32/65535.))*255.).round()as u8);let p=proof_rgb(x,&c);assert!(y.iter().zip(p).all(|(a,b)|a.abs_diff(b)<=1))}}
}
