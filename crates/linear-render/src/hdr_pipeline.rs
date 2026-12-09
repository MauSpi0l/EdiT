//! Explicit display-referred Rec.2020 linear light. Internal 1.0 = 10000 cd/m².
use crate::{compositor::{Style,Blend},hdr_delivery::Settings};
use douno_core::Result;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Signal { Sdr709, Pq2020 }
pub fn signal(v:&serde_json::Value)->Result<Signal>{
 let p=v["color_primaries"].as_str().unwrap_or("");
 let t=v["color_transfer"].as_str().unwrap_or("");
 let m=v["color_space"].as_str().unwrap_or("");
 if !matches!(v["color_range"].as_str(),Some("tv"|"pc")) {return Err("HDR requires explicit input range".into())}
 match (p,t,m){("bt709","bt709","bt709")=>Ok(Signal::Sdr709),("bt2020","smpte2084","bt2020nc")=>Ok(Signal::Pq2020),_=>Err(format!("Unsupported HDR timeline signal: {p:?}/{t:?}/{m:?}; no guessing").into())}
}
pub fn input_filter(s:Signal,full:bool)->String{
 let range=if full{"full"}else{"limited"};
 let (prim,transfer,matrix,target)=match s{Signal::Sdr709=>("709","709","709","linear"),Signal::Pq2020=>("2020","smpte2084","2020_ncl","smpte2084")};
 format!("showinfo,zscale=pin={prim}:tin={transfer}:min={matrix}:rin={range}:p=2020:t={target}:m=gbr:r=full,format=gbrp16le,format=rgba64le")
}
pub fn check_style(cfg:&Settings,style:&Style)->Result<()>{
 cfg.validate()?;
 if cfg.mode!="pq"||cfg.white_nits>cfg.knee_nits||style.render.provider!=crate::tiles::Provider::Cpu||style.render.proxy_dir.is_some()||style.graph.is_some()||style.grade.is_some()||style.lut_cube.is_some()||!style.color_layers.is_empty()||!style.groups.is_empty()||!style.clip_groups.is_empty()||!style.retime.is_empty()||style.optical.grain!=0.||style.spatial.enabled()||style.blur!=0.||style.sharpen!=0.||style.vignette||style.grain!=0||style.layers.values().any(|l|l.chroma.is_some()||l.roto.is_some()||l.raster_mask.is_some()||l.contour_mask.is_some()||l.graph.is_some()||!l.color_layers.is_empty()||l.brightness!=0.||l.saturation!=1.||!matches!(l.blend,Blend::Normal)){
 return Err("HDR V2 requires PQ output, reference white <= knee, CPU, neutral grade and supported geometry/normal blend; unsupported effects are not discarded".into())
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
/// Explicit SDR approximation of the mastered signal; not a calibrated HDR display.
pub fn proof_rgb(rgb:[f32;3],cfg:&Settings)->[u8;3]{
 let n=map_nits(rgb,cfg);let y=0.2627*n[0]+0.678*n[1]+0.0593*n[2];
 let relative=y/cfg.white_nits;let scale=1./(1.+relative)/cfg.white_nits;
 let [r,g,b]=n.map(|x|(x*scale)as f32);
 let rgb709=[1.660491*r-0.587641*g-0.07285*b,-0.12455*r+1.1329*g-0.008349*b,-0.018151*r-0.100579*g+1.11873*b];
 crate::looks::gamut(rgb709).map(|v|(crate::compositor::encode_srgb(v)*255.).round() as u8)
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
