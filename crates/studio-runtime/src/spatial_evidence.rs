//! Bounded 2D composition evidence, not object recognition, depth or camera pose.
use serde::Serialize;
#[derive(Clone,Copy,Debug,Default,Serialize)]
pub struct Spatial{pub center:[f32;2],pub spread:[f32;2],pub occupancy:f32,pub contrast:f32,pub confidence:f32,pub rgb:[f32;3]}
pub fn describe(rgb:&[u8],w:usize,h:usize)->Option<Spatial>{
 let n=w.checked_mul(h)?;if w<2||h<2||n>65536||n.checked_mul(3)?!=rgb.len(){return None}
 let mut mean=[0.;3];for p in rgb.chunks_exact(3){for k in 0..3{mean[k]+=p[k]as f32/255./n as f32}}
 let mut sum=0.;let mut xsum=0.;let mut ysum=0.;let mut xx=0.;let mut yy=0.;let mut count=0;
 for (i,p) in rgb.chunks_exact(3).enumerate(){let weight=p.iter().zip(mean).map(|(v,m)|(*v as f32/255.-m).abs()).sum::<f32>()/3.;let x=(i%w)as f32/w as f32+0.5/w as f32;let y=(i/w)as f32/h as f32+0.5/h as f32;sum+=weight;xsum+=weight*x;ysum+=weight*y;xx+=weight*x*x;yy+=weight*y*y;if weight>0.12{count+=1}}
 if sum<0.02*n as f32{return Some(Spatial{center:[0.5,0.5],rgb:mean,..Default::default()})}
 let center=[xsum/sum,ysum/sum];let spread=[(xx/sum-center[0]*center[0]).max(0.).sqrt(),(yy/sum-center[1]*center[1]).max(0.).sqrt()];
 let contrast=sum/n as f32;Some(Spatial{center,spread,occupancy:count as f32/n as f32,contrast,confidence:(contrast*3.).clamp(0.,1.),rgb:mean})
}
pub fn distance(a:Spatial,b:Spatial)->f32{
 let color=a.rgb.iter().zip(b.rgb).map(|(x,y)|(*x-y).abs()).sum::<f32>()/3.;
 let geometry=(a.center[0]-b.center[0]).abs()*0.35+(a.center[1]-b.center[1]).abs()*0.35+(a.occupancy-b.occupancy).abs()*0.15+(a.spread[0]-b.spread[0]).abs()*0.075+(a.spread[1]-b.spread[1]).abs()*0.075;
 (0.5*color+0.5*geometry*a.confidence.min(b.confidence)).clamp(0.,1.)
}
#[cfg(test)]mod tests{use super::*;#[test]fn flat_is_unknown(){let x=describe(&[128;48],4,4).unwrap();assert_eq!(x.confidence,0.);assert_eq!(x.center,[0.5,0.5]);}#[test]fn spatial_shift(){let mut a=vec![0;16*8*3];let mut b=a.clone();for y in 2..6{for x in 1..4{let i=(y*16+x)*3;a[i..i+3].fill(255);let j=(y*16+x+10)*3;b[j..j+3].fill(255);}}let x=describe(&a,16,8).unwrap();let y=describe(&b,16,8).unwrap();assert!(x.center[0]<y.center[0]);assert!(distance(x,y)>0.01);assert_eq!(distance(x,x),0.);}}
