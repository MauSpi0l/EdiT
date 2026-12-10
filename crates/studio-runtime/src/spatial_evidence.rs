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

/// Detailed image-plane geometry. Line endpoints are normalized, not camera calibration.
#[derive(Clone,Debug,Serialize)]
pub struct Line{pub endpoints:[[f32;2];2],pub normal_rad:f32,pub rho_pixels:f32,pub support:u32}
#[derive(Clone,Debug,Serialize)]
pub struct Convergence{pub point:[f32;2],pub supporting_lines:usize,pub mean_residual_pixels:f32}
#[derive(Clone,Debug,Serialize)]
pub struct ScaleEvidence{pub radius:usize,pub attention:[f32;9],pub contrast_mean:f32,pub regions:Vec<Region>}
#[derive(Clone,Debug,Serialize)]
pub struct Detailed{pub base:Analysis,pub lines:Vec<Line>,pub convergence:Option<Convergence>,pub scales:Vec<ScaleEvidence>,pub hierarchy:Hierarchy,pub atlas:Atlas}
fn components(map:&[f32],w:usize,h:usize,threshold:f32)->Vec<Region>{
 let n=w*h;let mut visited=vec![false;n];let mut out=vec![];
 for i in 0..n{if visited[i]||map[i]<threshold{continue}visited[i]=true;let mut q=vec![i];let mut k=0;let(mut x0,mut y0,mut x1,mut y1)=(w,h,0,0);let mut strength=0.;
 while k<q.len(){let j=q[k];k+=1;let x=j%w;let y=j/w;x0=x0.min(x);x1=x1.max(x);y0=y0.min(y);y1=y1.max(y);strength+=map[j];
 for next in [x.checked_sub(1).map(|_|j-1),(x+1<w).then_some(j+1),y.checked_sub(1).map(|_|j-w),(y+1<h).then_some(j+w)].into_iter().flatten(){if !visited[next]&&map[next]>=threshold{visited[next]=true;q.push(next)}}
 }
 if k>=4&&k*500>=n{out.push(Region{bbox:[x0 as f32/w as f32,y0 as f32/h as f32,(x1-x0+1)as f32/w as f32,(y1-y0+1)as f32/h as f32],area:k as f32/n as f32,strength:strength/k as f32});}
 }out.sort_by(|a,b|(b.area*b.strength).total_cmp(&(a.area*a.strength)));out.truncate(8);out
}
fn scales(rgb:&[u8],w:usize,h:usize)->Vec<ScaleEvidence>{
 // Integral images give exact box means in O(1) per pixel per scale.
 let stride=w+1;let mut sat=vec![[0f64;3];stride*(h+1)];
 for y in 0..h{let mut row=[0.;3];for x in 0..w{let p=&rgb[(y*w+x)*3..][..3];for k in 0..3{row[k]+=p[k]as f64/255.;sat[(y+1)*stride+x+1][k]=sat[y*stride+x+1][k]+row[k];}}}
 let mean=|x:usize,y:usize,r:usize|{let x0=x.saturating_sub(r);let y0=y.saturating_sub(r);let x1=(x+r+1).min(w);let y1=(y+r+1).min(h);let mut m=[0.;3];for k in 0..3{m[k]=(sat[y1*stride+x1][k]-sat[y0*stride+x1][k]-sat[y1*stride+x0][k]+sat[y0*stride+x0][k])/((x1-x0)*(y1-y0))as f64;}m};
 let m=w.min(h);let mut radii=vec![(m/16).max(1),(m/6).max(2),(m/3).max(3)];radii.sort_unstable();radii.dedup();
 radii.into_iter().map(|r|{let mut map=vec![0.;w*h];let mut attention=[0.;9];let mut sum=0.;
 for y in 0..h{for x in 0..w{let a=mean(x,y,(r/4).max(1));let b=mean(x,y,r);let v=(a.iter().zip(b).map(|(a,b)|(a-b).abs()).sum::<f64>()/3.)as f32;map[y*w+x]=v;sum+=v;attention[zone(x,y,w,h)]+=v;}}
 let avg=sum/(w*h)as f32;if avg>=0.002{for a in &mut attention{*a/=sum}}else{attention=[0.;9]}
 ScaleEvidence{radius:r,attention,contrast_mean:avg,regions:components(&map,w,h,(avg*2.).max(0.055))}
 }).collect()
}
fn lines(rgb:&[u8],w:usize,h:usize)->(Vec<Line>,Option<Convergence>){
 // Bounded Hough voting. Pixel coordinates centered at origin, 36 angles.
 const A:usize=36;const R:usize=257;let span=((w*w+h*h)as f32).sqrt()/2.;let dr=2.*span/(R-1)as f32;
 let trig:Vec<_>=(0..A).map(|i|{let a=i as f32*std::f32::consts::PI/A as f32;(a.cos(),a.sin())}).collect();
 let yv:Vec<_>=rgb.chunks_exact(3).map(|p|{let p=p.map_rgb();0.2126*p[0]+0.7152*p[1]+0.0722*p[2]}).collect();
 let mut votes=vec![0u32;A*R];let mut points=vec![];
 for y in 1..h-1{for x in 1..w-1{let gx=(yv[y*w+x+1]-yv[y*w+x-1])/2.;let gy=(yv[(y+1)*w+x]-yv[(y-1)*w+x])/2.;if gx*gx+gy*gy<0.0036{continue}
 let px=x as f32-(w-1)as f32/2.;let py=y as f32-(h-1)as f32/2.;let a=gy.atan2(gx).rem_euclid(std::f32::consts::PI);points.push((px,py,a));
 for (i,(c,s)) in trig.iter().enumerate(){let theta=i as f32*std::f32::consts::PI/A as f32;if (theta-a).abs().min(std::f32::consts::PI-(theta-a).abs())>0.20{continue}let r=((px*c+py*s+span)/dr).round()as usize;if r<R{votes[i*R+r]+=1;}}
 }}
 let min_support=(w.min(h)/4).max(6)as u32;let mut ranked:Vec<_>=votes.iter().enumerate().filter(|(_,v)|**v>=min_support).map(|(i,v)|(i,*v)).collect();ranked.sort_by(|a,b|b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
 let mut chosen:Vec<(usize,f32,Line)>=vec![];
 for (idx,_) in ranked.into_iter().take(256){let i=idx/R;let rho=(idx%R)as f32*dr-span;let(c,s)=trig[i];if chosen.iter().any(|(j,r,_)|{let d=i.abs_diff(*j);if d<=2{(rho-r).abs()<4.*dr}else if A-d<=2{(rho+r).abs()<4.*dr}else{false}}){continue}
 let theta=i as f32*std::f32::consts::PI/A as f32;let mut lo=f32::INFINITY;let mut hi=f32::NEG_INFINITY;let mut count=0;
 for &(x,y,a) in &points{let diff=(theta-a).abs();if diff.min(std::f32::consts::PI-diff)>0.20||(x*c+y*s-rho).abs()>dr.max(1.25){continue}let t=-x*s+y*c;lo=lo.min(t);hi=hi.max(t);count+=1;}
 if count<min_support||hi-lo<w.min(h)as f32*0.25{continue}
 let norm=|t:f32|[((rho*c-t*s+(w-1)as f32/2.)/(w-1)as f32).clamp(0.,1.),((rho*s+t*c+(h-1)as f32/2.)/(h-1)as f32).clamp(0.,1.)];
 chosen.push((i,rho,Line{endpoints:[norm(lo),norm(hi)],normal_rad:theta,rho_pixels:rho,support:count}));if chosen.len()==12{break}
 }
 // Require at least three line families agreeing; pair intersections alone are not evidence.
 let mut best:Option<(usize,f32,[f32;2])>=None;
 for a in 0..chosen.len(){for b in a+1..chosen.len(){let(i,r,_)=chosen[a];let(j,q,_)=chosen[b];let(c,s)=trig[i];let(d,t)=trig[j];let det=c*t-s*d;if det.abs()<0.35{continue}let x=(r*t-s*q)/det;let y=(c*q-r*d)/det;if x.abs()>w as f32||y.abs()>h as f32{continue}
 let mut support=0;let mut residual=0.;let mut families=Vec::<usize>::new();for(k,r,_)in &chosen{let(c,s)=trig[*k];let e=(x*c+y*s-r).abs();if e<=dr.max(2.)&&families.iter().all(|j|{let d=j.abs_diff(*k);d.min(A-d)>2}){families.push(*k);support+=1;residual+=e}}
 if support>=3{let avg=residual/support as f32;if best.as_ref().is_none_or(|b|support>b.0||support==b.0&&avg<b.1){best=Some((support,avg,[x/(w-1)as f32+0.5,y/(h-1)as f32+0.5]))}}
 }}
 let convergence=best.map(|(supporting_lines,mean_residual_pixels,point)|Convergence{point,supporting_lines,mean_residual_pixels});
 (chosen.into_iter().map(|(_,_,l)|l).collect(),convergence)
}
pub fn detailed(rgb:&[u8],w:usize,h:usize)->Option<Detailed>{
 let base=composition(rgb,w,h)?;let(lines,convergence)=lines(rgb,w,h);let scales=scales(rgb,w,h);let hierarchy=hierarchy(&base,&scales);let atlas=atlas(rgb,w,h,&base,&hierarchy,&lines,&convergence);Some(Detailed{base,lines,convergence,scales,hierarchy,atlas})
}
#[cfg(test)]mod detail_tests{use super::*;
 #[test]fn straight_boundary_and_flat_rejection(){let(w,h)=(96,64);let mut rgb=vec![20;w*h*3];for y in 0..h{for x in 48..w{rgb[(y*w+x)*3..(y*w+x)*3+3].fill(230)}}let d=detailed(&rgb,w,h).unwrap();assert!(d.lines.iter().any(|l|(l.endpoints[0][0]-0.5).abs()<0.05&&(l.endpoints[1][0]-0.5).abs()<0.05));assert!(d.convergence.is_none());let f=detailed(&vec![128;w*h*3],w,h).unwrap();assert!(f.lines.is_empty()&&f.convergence.is_none());assert!(f.scales.iter().all(|s|s.regions.is_empty()&&s.contrast_mean<1e-5));}
 #[test]fn multiple_scales_and_bounds(){let(w,h)=(96,64);let mut rgb=vec![20;w*h*3];for y in 10..18{for x in 8..16{rgb[(y*w+x)*3..(y*w+x)*3+3].fill(255)}}for y in 28..52{for x in 48..82{rgb[(y*w+x)*3..(y*w+x)*3+3].fill(200)}}let a=detailed(&rgb,w,h).unwrap();assert_eq!(a.scales.len(),3);assert!(a.scales.iter().all(|s|s.contrast_mean>0.&&s.regions.len()<=8));assert!(a.scales.iter().any(|s|s.regions.iter().any(|r|r.bbox[0]<0.25)));assert!(a.scales.iter().any(|s|s.regions.iter().any(|r|r.bbox[0]>0.3))); }
}

/// Parse the exact bounded P6 format emitted by the existing reference compositor.
pub fn proof_pixels(raw:&[u8])->Option<(usize,usize,&[u8])>{
 if raw.len()>196800{return None}
 let mut parts=raw.splitn(4,|b|*b==b'\n');if parts.next()!=Some(b"P6".as_slice()){return None}
 let mut wh=std::str::from_utf8(parts.next()?).ok()?.split_whitespace();
 let w:usize=wh.next()?.parse().ok()?;let h:usize=wh.next()?.parse().ok()?;
 if wh.next().is_some()||parts.next()!=Some(b"255".as_slice())||!(3..=192).contains(&w)||!(3..=192).contains(&h){return None}
 let bytes=parts.next()?;if bytes.len()!=w*h*3{return None}Some((w,h,bytes))
}
#[cfg(test)]mod ppm_tests{use super::*;#[test]fn bounded_proof(){let mut b=b"P6\n3 3\n255\n".to_vec();b.extend([10;27]);assert_eq!(proof_pixels(&b).unwrap().2.len(),27);b.push(0);assert!(proof_pixels(&b).is_none());assert!(proof_pixels(b"P6\n200 3\n255\n").is_none());}}

/// Relative layout, not semantic identity. Multi-scale proposals remain explicitly uncertain.
#[derive(Clone,Debug,Serialize)]
pub struct RankedRegion{pub bbox:[f32;4],pub weight:f32,pub scale_support:usize,pub center:[f32;2],pub border_clearance:f32}
#[derive(Clone,Debug,Serialize)]
pub struct Relation{pub a:usize,pub b:usize,pub displacement:[f32;2],pub distance:f32,pub overlap:f32}
#[derive(Clone,Debug,Serialize)]
pub struct Hierarchy{pub regions:Vec<RankedRegion>,pub relations:Vec<Relation>,pub quiet_rectangles:Vec<[f32;4]>,pub balance:[f32;2],pub attention_entropy:Option<f32>}
fn overlap(a:[f32;4],b:[f32;4])->f32{let x=(a[0]+a[2]).min(b[0]+b[2])-a[0].max(b[0]);let y=(a[1]+a[3]).min(b[1]+b[3])-a[1].max(b[1]);let i=x.max(0.)*y.max(0.);i/(a[2]*a[3]+b[2]*b[3]-i).max(1e-9)}
pub fn hierarchy(base:&Analysis,scales:&[ScaleEvidence])->Hierarchy{
 let mut regions=Vec::<RankedRegion>::new();
 for (level,list) in std::iter::once((0,&base.regions)).chain(scales.iter().enumerate().map(|(i,s)|(i+1,&s.regions))){
 for r in list{let b=r.bbox;let weight=r.strength*r.area.sqrt();if let Some(existing)=regions.iter_mut().find(|x|overlap(x.bbox,b)>=0.55){existing.scale_support|=1usize<<level;existing.weight=existing.weight.max(weight);continue}
 regions.push(RankedRegion{bbox:b,weight,scale_support:1usize<<level,center:[b[0]+b[2]/2.,b[1]+b[3]/2.],border_clearance:b[0].min(b[1]).min(1.-b[0]-b[2]).min(1.-b[1]-b[3]).max(0.)});
 }}
 for r in &mut regions{r.scale_support=r.scale_support.count_ones()as usize;r.weight*=1.+0.1*(r.scale_support.saturating_sub(1))as f32;}
 regions.sort_by(|a,b|b.weight.total_cmp(&a.weight));regions.truncate(8);
 let total=regions.iter().map(|r|r.weight).sum::<f32>();if total>0.{for r in &mut regions{r.weight/=total}}
 let mut relations=vec![];for a in 0..regions.len(){for b in a+1..regions.len(){let x=regions[a].center;let y=regions[b].center;let d=[y[0]-x[0],y[1]-x[1]];relations.push(Relation{a,b,displacement:d,distance:d[0].hypot(d[1]),overlap:overlap(regions[a].bbox,regions[b].bbox)});}}
 let c=&base.descriptor;let mut quiet=vec![];
 // Search every contiguous rectangle on the existing 3x3 grid.
 for y in 0..3{for x in 0..3{for y1 in y+1..=3{for x1 in x+1..=3{
 if (y..y1).all(|j|(x..x1).all(|i|c.quiet[j*3+i]>=0.85&&c.attention[j*3+i]<=0.08)){quiet.push([x as f32/3.,y as f32/3.,(x1-x)as f32/3.,(y1-y)as f32/3.]);}
 }}}}
 quiet.sort_by(|a,b|(b[2]*b[3]).total_cmp(&(a[2]*a[3])));let mut quiet_rectangles=vec![];for b in quiet{if quiet_rectangles.iter().all(|q:&[f32;4]|overlap(*q,b)<0.5){quiet_rectangles.push(b);if quiet_rectangles.len()==4{break}}}
 let attention_entropy=if c.evidence>0.{Some(-c.attention.iter().filter(|p|**p>0.).map(|p|p*p.ln()).sum::<f32>()/9f32.ln())}else{None};
 Hierarchy{regions,relations,quiet_rectangles,balance:[c.centroid[0]-0.5,c.centroid[1]-0.5],attention_entropy}
}
#[cfg(test)]mod hierarchy_tests{use super::*;
 #[test]fn flat_and_weighted_regions(){let flat=detailed(&vec![20;96*64*3],96,64).unwrap();assert!(flat.hierarchy.regions.is_empty());assert_eq!(flat.hierarchy.quiet_rectangles[0],[0.,0.,1.,1.]);assert!(flat.hierarchy.attention_entropy.is_none());let mut rgb=vec![20;96*64*3];for y in 12..30{for x in 9..23{rgb[(y*96+x)*3..(y*96+x)*3+3].fill(230)}}let a=detailed(&rgb,96,64).unwrap();assert!(!a.hierarchy.regions.is_empty());assert!((a.hierarchy.regions.iter().map(|r|r.weight).sum::<f32>()-1.).abs()<1e-5);assert!(a.hierarchy.regions.iter().all(|r|r.scale_support>=1&&r.scale_support<=4));}
}

/// Typed evidence. Unknown means unavailable, not a measured zero or absence of an object.
#[derive(Clone,Debug,Serialize)]
pub struct ShapeEvidence{pub region:usize,pub aspect:f32,pub foreground_fraction:f32,pub circularity:Option<f32>,pub elongation:Option<f32>,pub axis_deg:Option<f32>,pub centroid:Option<[f32;2]>,pub support_pixels:usize,pub touches_region_edge:bool}
#[derive(Clone,Debug,Serialize)]
pub struct ColorEvidence{pub hue_hist:[f32;12],pub chromatic_fraction:f32,pub dark_fraction:f32,pub highlight_fraction:f32,pub tone_quantiles:[f32;3]}
#[derive(Clone,Debug,Serialize)]
pub struct Atlas{pub version:u32,pub grid:[usize;2],pub shapes:Vec<ShapeEvidence>,pub color:ColorEvidence,pub alignments:Vec<[usize;3]>,pub spacing:Option<f32>,pub occupied_box_union:f32,pub area_grid:[f32;9],pub contrast_support_union:f32,pub contrast_area_grid:[f32;9],pub quiet_fraction:f32,pub orientation_strength:Option<f32>,pub evidence:Vec<Family>,pub editorial_candidates:Vec<EditorialCandidate>}
#[derive(Clone,Debug,Serialize)]
pub struct Family{pub id:&'static str,pub state:&'static str,pub measured:&'static str,pub missing:&'static str}
#[derive(Clone,Debug,Serialize)]
pub struct EditorialCandidate{pub action:&'static str,pub bbox:Option<[f32;4]>,pub reason:&'static str,pub requires:&'static str}
fn atlas(rgb:&[u8],w:usize,h:usize,base:&Analysis,layout:&Hierarchy,lines:&[Line],convergence:&Option<Convergence>)->Atlas{
 let n=w*h;let mut hue=[0.;12];let(mut chromatic,mut dark,mut high)=(0usize,0usize,0usize);let mut tone=Vec::with_capacity(n);let mut mean=[0f64;3];
 for p in rgb.chunks_exact(3){let a=p.map_rgb();let y=0.2126*a[0]+0.7152*a[1]+0.0722*a[2];tone.push(y);dark+=usize::from(y<=0.10);high+=usize::from(y>=0.90);
 for k in 0..3{mean[k]+=a[k]as f64/n as f64}
 let hi=a.iter().copied().fold(0.,f32::max);let lo=a.iter().copied().fold(1.,f32::min);let d=hi-lo;if d>=0.08&&hi>=0.12{let angle=if hi==a[0]{(a[1]-a[2])/d}else if hi==a[1]{2.+(a[2]-a[0])/d}else{4.+(a[0]-a[1])/d};let bin=((angle.rem_euclid(6.)*2.)as usize).min(11);hue[bin]+=1.;chromatic+=1;}
 }
 tone.sort_by(f32::total_cmp);if chromatic>0{for x in &mut hue{*x/=chromatic as f32}}
 let color=ColorEvidence{hue_hist:hue,chromatic_fraction:chromatic as f32/n as f32,dark_fraction:dark as f32/n as f32,highlight_fraction:high as f32/n as f32,tone_quantiles:[tone[(n-1)/10],tone[(n-1)/2],tone[(n-1)*9/10]]};
 let mut occupied=vec![false;n];let mut contrast=vec![false;n];let mut shapes=vec![];
 // Contrast support within each proposal; not a pixel-accurate object silhouette.
 for (i,r) in layout.regions.iter().enumerate(){let b=r.bbox;let x0=(b[0]*w as f32).floor()as usize;let y0=(b[1]*h as f32).floor()as usize;let x1=(((b[0]+b[2])*w as f32).ceil()as usize).min(w);let y1=(((b[1]+b[3])*h as f32).ceil()as usize).min(h);
 if x1<=x0||y1<=y0{continue}let rw=x1-x0;let rh=y1-y0;let mut mask=vec![false;rw*rh];let mut count=0usize;let(mut sx,mut sy,mut xx,mut xy,mut yy)=(0f64,0f64,0f64,0f64,0f64);let mut touches=false;
 for y in y0..y1{for x in x0..x1{occupied[y*w+x]=true;let p=rgb[(y*w+x)*3..][..3].map_rgb();let delta=p.iter().zip(mean).map(|(a,b)|(*a as f64-b).abs()).sum::<f64>()/3.;if delta<0.12{continue}contrast[y*w+x]=true;let j=(y-y0)*rw+x-x0;mask[j]=true;count+=1;let(a,b)=(x as f64+0.5,y as f64+0.5);sx+=a;sy+=b;xx+=a*a;xy+=a*b;yy+=b*b;touches|=x==x0||x+1==x1||y==y0||y+1==y1;}}
 let(mut centroid,mut circularity,mut elongation,mut axis)=(None,None,None,None);
 if count>=8{let f=count as f64;let mx=sx/f;let my=sy/f;let a=(xx/f-mx*mx).max(0.);let b=xy/f-mx*my;let d=(yy/f-my*my).max(0.);let disc=(a-d).hypot(2.*b);let hi=(a+d+disc)/2.;let lo=((a+d-disc)/2.).max(0.);centroid=Some([(mx/w as f64)as f32,(my/h as f64)as f32]);
 if hi>1e-6{elongation=Some((1.-lo/hi).clamp(0.,1.)as f32);if disc/hi>0.12{axis=Some((0.5*(2.*b).atan2(a-d)).to_degrees()as f32);}}
 let mut perimeter=0usize;for y in 0..rh{for x in 0..rw{let j=y*rw+x;if !mask[j]{continue}perimeter+=usize::from(x==0||!mask[j-1])+usize::from(x+1==rw||!mask[j+1])+usize::from(y==0||!mask[j-rw])+usize::from(y+1==rh||!mask[j+rw]);}}
 // A clipped proposal cannot establish shape closure.
 if !touches&&perimeter>0{circularity=Some((4.*std::f64::consts::PI*f/(perimeter as f64).powi(2)).clamp(0.,1.)as f32);}
 }
 shapes.push(ShapeEvidence{region:i,aspect:rw as f32/rh as f32,foreground_fraction:count as f32/(rw*rh)as f32,circularity,elongation,axis_deg:axis,centroid,support_pixels:count,touches_region_edge:touches});
 }
 let mut alignments=vec![];for r in &layout.relations{if r.displacement[0].abs()<=0.035{alignments.push([r.a,r.b,0]);}if r.displacement[1].abs()<=0.035{alignments.push([r.a,r.b,1]);}}
 let spacing=if layout.regions.len()>1{Some(layout.relations.iter().map(|r|r.distance).fold(f32::INFINITY,f32::min))}else{None};
 let orientation_strength=if base.descriptor.edge_density>0.{Some(base.descriptor.orientation.iter().copied().fold(0.,f32::max))}else{None};
 let family=|id,state,measured,missing|Family{id,state,measured,missing};
 let region_state=if layout.regions.is_empty(){"insufficient"}else{"measured_proxy"};
 let evidence=vec![
 family("geometry",region_state,"boxes, support moments, aspect, axis, perimeter proxy","closed contours, vector primitive and semantic shape classes"),
 family("organization",region_state,"pair relations, alignments, nearest spacing","Gestalt closure and semantic grouping"),
 family("hierarchy",region_state,"contrast-ranked scale-supported regions","human gaze and editorial importance"),
 family("chromatic","measured","RGB, hue, saturation, chromatic fraction","color-managed perceptual distances"),
 family("tonal","measured","code-value luma distribution, quantiles, clipping candidates","physical luminance and HDR intent"),
 family("spatial",region_state,"box union, border clearance, normalized coordinates","true occupied silhouette, depth"),
 family("compositional_space","measured_proxy","quiet rectangles and quiet fraction","text safe zones and subject protection"),
 family("perspective",if convergence.is_some(){"measured_proxy"}else if lines.is_empty(){"insufficient"}else{"partial"},"dominant lines and candidate convergence","calibrated camera and metric depth"),
 family("texture",if orientation_strength.is_some(){"measured_proxy"}else{"insufficient"},"gradient density and orientation","material identity and multiband spectrum"),
 family("perception",region_state,"attention centroid and entropy","human preference and gaze validation"),
 family("symmetry","measured_proxy","horizontal and vertical mirror similarity","rotational and object-relative symmetry"),
 family("temporal","not_observed","single frame only","verified multi-frame trajectories and scene changes"),
 family("semantic","not_observed","no semantic classification","object identity, class, function"),
 family("editorial","proposal_only","quiet region candidates and composition inspection","story, audio energy, format and explicit review"),
 family("uncertainty","explicit","support count, missing state and clipped proposals","calibrated confidence probabilities"),
 ];
 let editorial_candidates=layout.quiet_rectangles.iter().map(|b|EditorialCandidate{action:"inspect_graphic_placement",bbox:Some(*b),reason:"low contrast and attention in coarse grid",requires:"legibility, subject exclusion, platform safe zone and editorial review"}).collect();
 let grid=|mask:&[bool]|{let mut total=[0usize;9];let mut hits=[0usize;9];for y in 0..h{for x in 0..w{let k=zone(x,y,w,h);total[k]+=1;hits[k]+=usize::from(mask[y*w+x]);}}std::array::from_fn(|i|hits[i]as f32/total[i].max(1)as f32)};
 Atlas{version:2,grid:[w,h],shapes,color,alignments,spacing,occupied_box_union:occupied.iter().filter(|v|**v).count()as f32/n as f32,area_grid:grid(&occupied),contrast_support_union:contrast.iter().filter(|v|**v).count()as f32/n as f32,contrast_area_grid:grid(&contrast),quiet_fraction:base.descriptor.quiet.iter().sum::<f32>()/9.,orientation_strength,evidence,editorial_candidates}
}
#[cfg(test)]mod atlas_tests{use super::*;
 #[test]fn evidence_not_absence(){let a=detailed(&vec![128;96*64*3],96,64).unwrap();assert!(a.atlas.shapes.is_empty());assert_eq!(a.atlas.color.chromatic_fraction,0.);assert!(a.atlas.evidence.iter().any(|x|x.id=="semantic"&&x.state=="not_observed"));assert_eq!(a.atlas.occupied_box_union,0.);assert_eq!(a.atlas.area_grid,[0.;9]);assert_eq!(a.atlas.contrast_area_grid,[0.;9]);assert!(a.atlas.orientation_strength.is_none());assert_eq!(a.atlas.evidence.len(),15);assert!(a.atlas.evidence.iter().any(|x|x.id=="temporal"&&x.state=="not_observed"));assert!(a.atlas.editorial_candidates.iter().all(|x|x.action=="inspect_graphic_placement"));}
 #[test]fn colored_region_and_hue(){let mut rgb=vec![20;96*64*3];for y in 12..40{for x in 12..30{rgb[(y*96+x)*3..(y*96+x)*3+3].copy_from_slice(&[240,20,20]);}}let a=detailed(&rgb,96,64).unwrap();assert!(a.atlas.color.hue_hist[0]>0.99);assert!(a.atlas.color.chromatic_fraction>0.05);assert!(a.atlas.shapes.iter().any(|s|s.support_pixels>=8&&s.elongation.is_some()));assert!((0.0..=1.).contains(&a.atlas.occupied_box_union));}
}

#[cfg(test)]mod area_atlas_tests{use super::*;
 #[test]fn occupancy_is_bounded_and_support_is_subset(){let(w,h)=(96,64);let mut rgb=vec![20;w*h*3];for y in 10..26{for x in 8..24{rgb[(y*w+x)*3..(y*w+x)*3+3].fill(240);}}let a=detailed(&rgb,w,h).unwrap().atlas;assert_eq!(a.version,2);assert!(a.contrast_support_union>0.);assert!(a.contrast_support_union<=a.occupied_box_union);assert!(a.area_grid.iter().zip(a.contrast_area_grid).all(|(b,c)|c>=0.&&c<=*b&&*b<=1.));}
}
