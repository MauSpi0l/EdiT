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

/// Composition descriptor on an explicitly sampled RGB code-value grid.
/// No semantic object, gaze, horizon, depth or safe-text inference.
#[derive(Clone,Copy,Debug,Serialize)]
pub struct Composition{
 pub palette:[f32;27],pub luma_hist:[f32;16],pub luma_mean:f32,pub luma_std:f32,pub saturation:f32,
 pub attention:[f32;9],pub quiet:[f32;9],pub edge_density:f32,pub orientation:[f32;4],
 pub mirror_similarity:[f32;2],pub centroid:[f32;2],pub thirds_distance:f32,pub evidence:f32,
}
impl Default for Composition{fn default()->Self{Self{palette:[0.;27],luma_hist:[0.;16],luma_mean:0.,luma_std:0.,saturation:0.,attention:[0.;9],quiet:[0.;9],edge_density:0.,orientation:[0.;4],mirror_similarity:[0.;2],centroid:[0.;2],thirds_distance:0.,evidence:0.}}}
#[derive(Clone,Copy,Debug,Serialize)]
pub struct Region{pub bbox:[f32;4],pub area:f32,pub strength:f32}
#[derive(Clone,Debug,Serialize)]
pub struct Analysis{pub descriptor:Composition,pub regions:Vec<Region>}
fn zone(x:usize,y:usize,w:usize,h:usize)->usize{(y*3/h)*3+x*3/w}
pub fn composition(rgb:&[u8],w:usize,h:usize)->Option<Analysis>{
 let n=w.checked_mul(h)?;if w<3||h<3||n>65536||n.checked_mul(3)?!=rgb.len(){return None}
 let mut c=Composition::default();let inv=1./n as f32;
 let mut luma=Vec::with_capacity(n);let mut mean=[0.;3];let mut second=0.;
 for p in rgb.chunks_exact(3){
 let v=p.map_rgb();let y=0.2126*v[0]+0.7152*v[1]+0.0722*v[2];luma.push(y);c.luma_mean+=y*inv;second+=y*y*inv;
 let hi=v.iter().copied().fold(0.,f32::max);let lo=v.iter().copied().fold(1.,f32::min);c.saturation+=if hi>0.{(hi-lo)/hi*inv}else{0.};
 for k in 0..3{mean[k]+=v[k]*inv}
 let b=|a:f32|((a*3.)as usize).min(2);c.palette[b(v[0])*9+b(v[1])*3+b(v[2])]+=inv;c.luma_hist[((y*16.)as usize).min(15)]+=inv;
 }
 c.luma_std=(second-c.luma_mean*c.luma_mean).max(0.).sqrt();
 let mut sal=vec![0.;n];let mut sum=0.;let mut counts=[0usize;9];let mut quiet=[0usize;9];let mut orientation_total=0.;let mut cx=0.;let mut cy=0.;
 for y in 0..h{for x in 0..w{let i=y*w+x;let p=rgb[i*3..i*3+3].map_rgb();
 let gx=(luma[y*w+(x+1).min(w-1)]-luma[y*w+x.saturating_sub(1)])/2.;let gy=(luma[(y+1).min(h-1)*w+x]-luma[y.saturating_sub(1)*w+x])/2.;let g=(gx*gx+gy*gy).sqrt();
 let delta=p.iter().zip(mean).map(|(a,b)|(*a-b).abs()).sum::<f32>()/3.;
 let value=(0.65*delta+0.35*g).clamp(0.,1.);sal[i]=value;sum+=value;
 let z=zone(x,y,w,h);counts[z]+=1;c.attention[z]+=value;if g<0.025&&delta<0.08{quiet[z]+=1}
 if g>=0.05{c.edge_density+=inv;let angle=gy.atan2(gx).rem_euclid(std::f32::consts::PI);let b=((angle/std::f32::consts::PI*4.+0.5)as usize)%4;c.orientation[b]+=g;orientation_total+=g}
 cx+=value*(x as f32+0.5)/w as f32;cy+=value*(y as f32+0.5)/h as f32;
 let mirror=|j:usize|rgb[i*3..i*3+3].iter().zip(&rgb[j*3..j*3+3]).map(|(a,b)|a.abs_diff(*b)as f32/765.).sum::<f32>();
 c.mirror_similarity[0]+=(1.-mirror(y*w+w-1-x))*inv;c.mirror_similarity[1]+=(1.-mirror((h-1-y)*w+x))*inv;
 }}
 c.evidence=(sum*inv*4.).clamp(0.,1.);
 if sum*inv>=0.02{c.centroid=[cx/sum,cy/sum];for a in &mut c.attention{*a/=sum}c.thirds_distance=c.centroid.iter().map(|v|(v-1./3.).abs().min((v-2./3.).abs())).sum::<f32>()/2.;}else{c.centroid=[0.5,0.5];c.attention=[0.;9];c.thirds_distance=0.;c.evidence=0.;}
 for k in 0..9{c.quiet[k]=quiet[k]as f32/counts[k].max(1)as f32}
 if orientation_total>0.{for a in &mut c.orientation{*a/=orientation_total}}
 // Components of local RGB contrast, not semantic masks. Deterministic 4-neighbour flood fill.
 let threshold=(sum*inv*1.6).max(0.12);let mut seen=vec![false;n];let mut regions=Vec::new();
 for i in 0..n{if seen[i]||sal[i]<threshold{continue}seen[i]=true;let mut queue=vec![i];let mut k=0;let(mut x0,mut y0,mut x1,mut y1)=(w,h,0,0);let mut strength=0.;
 while k<queue.len(){let j=queue[k];k+=1;let x=j%w;let y=j/w;x0=x0.min(x);x1=x1.max(x);y0=y0.min(y);y1=y1.max(y);strength+=sal[j];
 for next in [x.checked_sub(1).map(|_|j-1),(x+1<w).then_some(j+1),y.checked_sub(1).map(|_|j-w),(y+1<h).then_some(j+w)].into_iter().flatten(){if !seen[next]&&sal[next]>=threshold{seen[next]=true;queue.push(next)}}
 }
 if k>=4&&k*100>=n{regions.push(Region{bbox:[x0 as f32/w as f32,y0 as f32/h as f32,(x1-x0+1)as f32/w as f32,(y1-y0+1)as f32/h as f32],area:k as f32*inv,strength:strength/k as f32});}
 }
 regions.sort_by(|a,b|(b.area*b.strength).total_cmp(&(a.area*a.strength)));regions.truncate(8);
 Some(Analysis{descriptor:c,regions})
}
trait Rgb{fn map_rgb(&self)->[f32;3];}
impl Rgb for [u8]{fn map_rgb(&self)->[f32;3]{[self[0]as f32/255.,self[1]as f32/255.,self[2]as f32/255.]}}
impl Composition{
 pub fn add(&mut self,b:&Self,w:f32){
 for (a,b) in self.palette.iter_mut().zip(b.palette){*a+=b*w}for(a,b)in self.luma_hist.iter_mut().zip(b.luma_hist){*a+=b*w}
 for(a,b)in self.attention.iter_mut().zip(b.attention){*a+=b*w}for(a,b)in self.quiet.iter_mut().zip(b.quiet){*a+=b*w}for(a,b)in self.orientation.iter_mut().zip(b.orientation){*a+=b*w}
 for k in 0..2{self.mirror_similarity[k]+=b.mirror_similarity[k]*w;self.centroid[k]+=b.centroid[k]*w}
 self.luma_mean+=b.luma_mean*w;self.luma_std+=b.luma_std*w;self.saturation+=b.saturation*w;self.edge_density+=b.edge_density*w;self.thirds_distance+=b.thirds_distance*w;self.evidence+=b.evidence*w;
 }
}
#[derive(Clone,Copy,Debug,Serialize)]
pub struct Differences{pub palette:f32,pub tone:f32,pub layout:f32,pub texture:f32,pub quiet:f32,pub balance:f32,pub total:f32,pub spatial_evidence:f32}
pub fn compare(a:&Composition,b:&Composition)->Differences{
 let tv=|x:&[f32],y:&[f32]|(x.iter().zip(y).map(|(a,b)|(a-b).abs()).sum::<f32>()/2.).clamp(0.,1.);
 let avg=|x:&[f32],y:&[f32]|x.iter().zip(y).map(|(a,b)|(a-b).abs()).sum::<f32>()/x.len()as f32;
 let palette=tv(&a.palette,&b.palette);let tone=0.7*tv(&a.luma_hist,&b.luma_hist)+0.3*(a.luma_std-b.luma_std).abs();
 let spatial_evidence=a.evidence.min(b.evidence);let layout=(0.7*tv(&a.attention,&b.attention)+0.3*avg(&a.centroid,&b.centroid))*spatial_evidence;
 let texture=0.6*tv(&a.orientation,&b.orientation)+0.4*(a.edge_density-b.edge_density).abs();
 let quiet=avg(&a.quiet,&b.quiet);let balance=avg(&a.mirror_similarity,&b.mirror_similarity);
 let total=(0.24*palette+0.18*tone+0.25*layout+0.13*texture+0.12*quiet+0.08*balance).clamp(0.,1.);
 Differences{palette,tone,layout,texture,quiet,balance,total,spatial_evidence}
}
#[cfg(test)]mod composition_tests{use super::*;
 fn block(x0:usize,y0:usize,color:[u8;3])->Vec<u8>{let mut v=vec![20;32*24*3];for y in y0..y0+6{for x in x0..x0+6{v[(y*32+x)*3..(y*32+x)*3+3].copy_from_slice(&color)}}v}
 #[test]fn flat_is_not_subject(){let a=composition(&vec![100;32*24*3],32,24).unwrap();assert_eq!(a.descriptor.evidence,0.);assert!(a.regions.is_empty());assert!(a.descriptor.quiet.iter().all(|x|*x==1.));}
 #[test]fn different_palette(){let a=composition(&block(2,8,[255,0,0]),32,24).unwrap();let b=composition(&block(2,8,[0,0,255]),32,24).unwrap();assert!(compare(&a.descriptor,&b.descriptor).palette>0.02);assert_eq!(compare(&a.descriptor,&a.descriptor).total,0.);}
 #[test]fn layout_and_regions(){let a=composition(&block(2,8,[255;3]),32,24).unwrap();let b=composition(&block(24,8,[255;3]),32,24).unwrap();assert!(a.descriptor.centroid[0]<b.descriptor.centroid[0]);assert!(compare(&a.descriptor,&b.descriptor).layout>0.01);assert!(!a.regions.is_empty());assert!(a.regions[0].bbox[0]<0.2);}
 #[test]fn bounds_and_normalization(){assert!(composition(&[0;9],2,2).is_none());let a=composition(&block(2,8,[255;3]),32,24).unwrap();assert!((a.descriptor.palette.iter().sum::<f32>()-1.).abs()<1e-4);assert!((a.descriptor.attention.iter().sum::<f32>()-1.).abs()<1e-4);assert!(a.regions.iter().all(|r|r.bbox[0]+r.bbox[2]<=1.00001&&r.bbox[1]+r.bbox[3]<=1.00001));}
}

#[cfg(test)]mod layout_tests{use super::*;
 #[test]fn directional_texture(){let (w,h)=(24,24);let stripes=|vertical:bool|{let mut a=vec![0;w*h*3];for y in 0..h{for x in 0..w{let k=if vertical{x}else{y};a[(y*w+x)*3..(y*w+x)*3+3].fill(if k/4%2==0{20}else{230});}}composition(&a,w,h).unwrap().descriptor};let a=stripes(true);let b=stripes(false);assert!(a.orientation[0]>0.99&&b.orientation[2]>0.99);assert!(compare(&a,&b).texture>0.5);}
 #[test]fn mirror_and_quiet(){let(w,h)=(24,24);let mut a=vec![20;w*h*3];for y in 8..16{for x in 8..16{a[(y*w+x)*3..(y*w+x)*3+3].fill(180);}}let c=composition(&a,w,h).unwrap().descriptor;assert!(c.mirror_similarity.iter().all(|x|*x>0.999));assert!(c.quiet[0]>c.quiet[4]);}
}
