//! Translational region tracking using zero-mean normalized correlation, with rejection.
use serde::{Serialize,Deserialize};
use douno_core::Result;
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]pub struct MaskKey{pub frame:u64,pub center:[f32;2]}
pub fn valid(k:&[MaskKey])->bool{k.len()<=4096&&k.windows(2).all(|p|p[0].frame<p[1].frame)&&k.iter().all(|p|p.center.iter().all(|v|v.is_finite()&&(0.0..=1.).contains(v)))}
pub fn center(keys:&[MaskKey],f:u64,default:[f32;2])->[f32;2]{if keys.is_empty(){return default}let i=keys.partition_point(|k|k.frame<=f);if i==0{return keys[0].center}if i==keys.len(){return keys[i-1].center}let(a,b)=(keys[i-1],keys[i]);let t=(f-a.frame)as f32/(b.frame-a.frame)as f32;std::array::from_fn(|c|a.center[c]+t*(b.center[c]-a.center[c]))}
#[derive(Clone,Copy,Debug,Serialize)]pub struct Hit{pub x:usize,pub y:usize,pub score:f64,pub margin:f64,pub accepted:bool}
pub fn locate(a:&[u8],b:&[u8],w:usize,h:usize,x:usize,y:usize,r:usize,search:usize)->Result<Hit>{locate_near(a,b,w,h,x,y,r,[x,y],[search,search])}
fn locate_near(a:&[u8],b:&[u8],w:usize,h:usize,x:usize,y:usize,r:usize,center:[usize;2],radius:[usize;2])->Result<Hit>{if w.checked_mul(h)!=Some(a.len())||a.len()!=b.len()||w>4096||h>4096||!(2..=24).contains(&r)||radius.iter().any(|v|*v>32)||center[0]>=w||center[1]>=h||x<r||y<r||x>=w.saturating_sub(r)||y>=h.saturating_sub(r){return Err("invalid tracking geometry".into())}let mut scores=Vec::new();let cy=center[1].clamp(r,h-r-1);let cx=center[0].clamp(r,w-r-1);for yy in cy.saturating_sub(radius[1]).max(r)..=(cy+radius[1]).min(h-r-1){for xx in cx.saturating_sub(radius[0]).max(r)..=(cx+radius[0]).min(w-r-1){let(mut sa,mut sb,mut aa,mut bb,mut ab,mut n)=(0.,0.,0.,0.,0.,0.);for j in 0..2*r+1{for i in 0..2*r+1{let p=a[(y-r+j)*w+x-r+i]as f64;let q=b[(yy-r+j)*w+xx-r+i]as f64;sa+=p;sb+=q;aa+=p*p;bb+=q*q;ab+=p*q;n+=1.;}}let va=aa-sa*sa/n;let vb=bb-sb*sb/n;let corr=if va/n<4.||vb/n<4.{-1.}else{(ab-sa*sb/n)/(va*vb).sqrt()};scores.push((corr,xx,yy));}}scores.sort_by(|a,b|b.0.total_cmp(&a.0));let(s,xx,yy)=scores[0];let second=scores.iter().find(|p|p.1.abs_diff(xx)>2||p.2.abs_diff(yy)>2).map_or(-1.,|p|p.0);let margin=s-second;Ok(Hit{x:xx,y:yy,score:s,margin,accepted:s>=0.80&&margin>=0.04})}
#[cfg(test)]mod tests{use super::*;#[test]fn translated(){let mut a=vec![0;64*48];let mut b=a.clone();for y in 15..26{for x in 15..26{let q=((x*67+y*103+x*y*29)%251)as u8;a[y*64+x]=q;b[(y+2)*64+x+4]=q;}}let h=locate(&a,&b,64,48,20,20,5,8).unwrap();assert!(h.accepted);assert_eq!((h.x,h.y),(24,22));}#[test]fn flat_rejected(){assert!(!locate(&[0;400],&[0;400],20,20,10,10,3,3).unwrap().accepted)}}
/// Track one clip from a user-provided source-normalized seed, stop on ambiguity.
pub fn clip(p:&douno_core::Project,style:&mut crate::compositor::Style,id:u64,seed:[f32;2],assume:bool,color_layer:Option<usize>)->Result<serde_json::Value>{use douno_core::TrackKind;let c=p.tracks.iter().filter(|t|t.kind==TrackKind::Video).flat_map(|t|&t.clips).find(|c|c.id==id).ok_or("video clip not found")?;if c.locked{return Err("locked clip".into())}if !seed.iter().all(|v|(0.0..=1.).contains(v)){return Err("seed outside normalized source".into())}let a=p.assets.iter().find(|a|a.id==c.asset_id).ok_or("missing asset")?;let s=crate::source::Source::inspect(a,assume,Some(192))?;let mut dec=std::collections::BTreeMap::new();let mut opens=0;let mut prev=Vec::new();let mut keys=vec![MaskKey{frame:0,center:seed}];let mut hits=Vec::new();let(mut x,mut y)=((seed[0]*s.w as f32)as usize,(seed[1]*s.h as f32)as usize);let mut stopped=None;for f in (0..c.frames).step_by(2).take(4096){let ordinal=s.ordinal(crate::retime::sample(&p.profile,c,style.retime.get(&id),f)?)?;crate::source::load_at(&mut dec,id,&s,ordinal,&mut opens,&||false)?;let cur:Vec<u8>=dec[&id].raw.chunks_exact(8).map(|q|((q[1]as u32*54+q[3]as u32*183+q[5]as u32*19)/256)as u8).collect();if !prev.is_empty(){let h=consensus(&prev,&cur,s.w,s.h,x,y,5,10)?;hits.push(serde_json::json!({"frame":f,"hit":h}));if !h.accepted{stopped=Some(f);break}let back=consensus(&cur,&prev,s.w,s.h,h.x,h.y,5,10)?;if !back.accepted||back.x.abs_diff(x)>1||back.y.abs_diff(y)>1{stopped=Some(f);break}(x,y)=(h.x,h.y);keys.push(MaskKey{frame:f,center:[(x as f32+0.5)/s.w as f32,(y as f32+0.5)/s.h as f32]});}prev=cur;}let l=style.layers.entry(id).or_default();let default_mask=crate::compositor::Mask{shape:crate::compositor::Shape::Ellipse,center:seed,size:[0.2,0.2],feather:0.15,invert:false};let last=keys.last().map(|k|k.frame);if let Some(i)=color_layer{let g=l.color_layers.get_mut(i).ok_or("color layer index missing")?;if g.mask.is_none(){g.mask=Some(default_mask);}g.mask_keys=keys;}else{if l.mask.is_none(){l.mask=Some(default_mask);}l.mask_keys=keys;}style.validate()?;Ok(serde_json::json!({"clip":id,"color_layer":color_layer,"stopped_at":stopped,"last_key":last,"hits":hits,"policy":"hold last accepted center, review manually"}))}

/// Consensus of five independently forward/backward-checked region matches.
/// A coherent translation is accepted only if at least three points agree.
pub fn consensus(a:&[u8],b:&[u8],w:usize,h:usize,x:usize,y:usize,r:usize,search:usize)->Result<Hit>{let d=(r+3)as isize;let mut votes=vec![];for (dx,dy) in [(0,0),(-d,0),(d,0),(0,-d),(0,d)]{let xx=x as isize+dx;let yy=y as isize+dy;if xx<r as isize||yy<r as isize||xx>=w.saturating_sub(r)as isize||yy>=h.saturating_sub(r)as isize{continue}let(xx,yy)=(xx as usize,yy as usize);let q=locate(a,b,w,h,xx,yy,r,search)?;if !q.accepted{continue}let rev=locate(b,a,w,h,q.x,q.y,r,search)?;if rev.accepted&&rev.x.abs_diff(xx)<=1&&rev.y.abs_diff(yy)<=1{votes.push((q.x as isize-xx as isize,q.y as isize-yy as isize,q.score,q.margin));}}let Some(best)=votes.iter().max_by_key(|v|votes.iter().filter(|u|(u.0-v.0).abs()<=1&&(u.1-v.1).abs()<=1).count())else{return Ok(Hit{x,y,score:0.,margin:0.,accepted:false})};let mut group:Vec<_>=votes.iter().filter(|v|(v.0-best.0).abs()<=1&&(v.1-best.1).abs()<=1).copied().collect();if group.len()<3{return Ok(Hit{x,y,score:0.,margin:0.,accepted:false})}group.sort_by_key(|v|v.0);let dx=group[group.len()/2].0;group.sort_by_key(|v|v.1);let dy=group[group.len()/2].1;let nx=x as isize+dx;let ny=y as isize+dy;if nx<r as isize||ny<r as isize||nx>=w.saturating_sub(r)as isize||ny>=h.saturating_sub(r)as isize{return Ok(Hit{x,y,score:0.,margin:0.,accepted:false})}Ok(Hit{x:nx as usize,y:ny as usize,score:group.iter().map(|v|v.2).sum::<f64>()/group.len()as f64,margin:group.iter().map(|v|v.3).fold(1.,f64::min),accepted:true})}

/// Explicit user seeds and polygon; bounded appearance adaptation, no semantic class recognition.
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualKey{pub frame:u64,pub points:Vec<[f32;2]>,pub polygon:Vec<[f32;2]>}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualTrack{pub keys:Vec<ManualKey>,pub feather:f32,#[serde(default)]pub model:MotionModel,#[serde(default)]pub adaptive_support:bool}
#[derive(Clone,Copy,Debug,Default,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum MotionModel{#[default] Similarity,Affine}
#[derive(Clone,Debug,Serialize)]
pub struct ManualReport{pub roto:crate::vfx::Roto,pub points:Vec<ManualKey>,pub complete:bool,pub stopped_at:Option<u64>,pub decoder_opens:u64,pub evidence:Vec<ManualEvidence>}
fn inside(p:[f32;2])->bool{p.iter().all(|v|v.is_finite()&&(0.0..=1.).contains(v))}
pub fn polygon_valid(p:&[[f32;2]])->bool{
 if p.len()<3||p.len()>64||!p.iter().all(|v|inside(*v)){return false}
 let area=p.iter().zip(p.iter().cycle().skip(1)).map(|(a,b)|a[0]*b[1]-a[1]*b[0]).sum::<f32>().abs()/2.;
 if area<=0.0001||!p.iter().zip(p.iter().cycle().skip(1)).all(|(a,b)|(a[0]-b[0]).hypot(a[1]-b[1])>0.0001){return false}
 let cross=|a:Point,b:Point,c:Point|(b[0]-a[0])*(c[1]-a[1])-(b[1]-a[1])*(c[0]-a[0]);
 let on=|a:Point,b:Point,c:Point|cross(a,b,c).abs()<1e-7&&c[0]>=a[0].min(b[0])-1e-7&&c[0]<=a[0].max(b[0])+1e-7&&c[1]>=a[1].min(b[1])-1e-7&&c[1]<=a[1].max(b[1])+1e-7;
 for i in 0..p.len(){let ni=(i+1)%p.len();for j in i+1..p.len(){let nj=(j+1)%p.len();if ni==j||nj==i{continue}
 let(a,b,c,d)=(p[i],p[ni],p[j],p[nj]);if (cross(a,b,c)*cross(a,b,d)<0.&&cross(c,d,a)*cross(c,d,b)<0.)||on(a,b,c)||on(a,b,d)||on(c,d,a)||on(c,d,b){return false}
 }}true
}
fn point_pixel(p:[f32;2],w:usize,h:usize)->Option<(usize,usize)>{
 if !inside(p)||w<11||h<11{return None}
 let x=(p[0]*w as f32).floor()as usize;let y=(p[1]*h as f32).floor()as usize;
 (x>=5&&y>=5&&x<w-5&&y<h-5).then_some((x,y))
}
/// The matrix maps source raster pixels to destination raster pixels.
#[derive(Clone,Copy,Debug,Serialize)]
pub struct MotionFit{pub matrix:[[f64;2];2],pub translation:[f64;2],pub rms_px:f64,pub max_px:f64,pub scale:[f64;2],pub rotation_deg:f64,pub residual_covariance_px2:[[f32;2];2]}
fn geometry(a:&[[f32;2]],b:&[[f32;2]],w:usize,h:usize,model:MotionModel)->Option<MotionFit>{
 if a.is_empty()||a.len()!=b.len()||w==0||h==0||a.iter().chain(b).any(|p|!inside(*p)){return None}
 let pix=|p:[f32;2]|[p[0]as f64*w as f64,p[1]as f64*h as f64];
 let aa:Vec<_>=a.iter().copied().map(pix).collect();let bb:Vec<_>=b.iter().copied().map(pix).collect();
 let center=|p:&[[f64;2]]|[p.iter().map(|x|x[0]).sum::<f64>()/p.len()as f64,p.iter().map(|x|x[1]).sum::<f64>()/p.len()as f64];
 let ca=center(&aa);let cb=center(&bb);
 let(mut xx,mut yy,mut xy,mut ux,mut uy,mut vx,mut vy)=(0.,0.,0.,0.,0.,0.,0.);
 for(x,y)in aa.iter().zip(&bb){let p=x[0]-ca[0];let q=x[1]-ca[1];let u=y[0]-cb[0];let v=y[1]-cb[1];xx+=p*p;yy+=q*q;xy+=p*q;ux+=u*p;uy+=u*q;vx+=v*p;vy+=v*q;}
 let m=match model{MotionModel::Similarity=>{if a.len()==1{[[1.,0.],[0.,1.]]}else{let n=xx+yy;if n<16.{return None}let c=(ux+vy)/n;let s=(vx-uy)/n;[[c,-s],[s,c]]}},MotionModel::Affine=>{
 // Four points give at least one redundant observation; reject collinear/ill-conditioned support.
 if a.len()<4{return None}let det=xx*yy-xy*xy;if det<=0.02*(xx+yy).powi(2)||xx+yy<32.{return None}
 [[(ux*yy-uy*xy)/det,(uy*xx-ux*xy)/det],[(vx*yy-vy*xy)/det,(vy*xx-vx*xy)/det]]
 }};
 let det=m[0][0]*m[1][1]-m[0][1]*m[1][0];if det<=0.{return None}
 let tr=m.iter().flatten().map(|x|x*x).sum::<f64>();let disc=(tr*tr-4.*det*det).max(0.).sqrt();let scale=[((tr-disc)/2.).max(0.).sqrt(),((tr+disc)/2.).sqrt()];
 if scale[0]<0.70||scale[1]>1.43||scale[1]/scale[0]>1.35{return None}
 let t=[cb[0]-m[0][0]*ca[0]-m[0][1]*ca[1],cb[1]-m[1][0]*ca[0]-m[1][1]*ca[1]];
 let mut cov=[[0.;2];2];let mut max=0f64;
 for(x,y)in aa.iter().zip(&bb){let e=[m[0][0]*x[0]+m[0][1]*x[1]+t[0]-y[0],m[1][0]*x[0]+m[1][1]*x[1]+t[1]-y[1]];max=max.max(e[0].hypot(e[1]));for i in 0..2{for j in 0..2{cov[i][j]+=e[i]*e[j]/aa.len()as f64;}}}
 if max>2.{return None}
 Some(MotionFit{matrix:m,translation:t,rms_px:(cov[0][0]+cov[1][1]).sqrt(),max_px:max,scale,rotation_deg:(m[1][0]-m[0][1]).atan2(m[0][0]+m[1][1]).to_degrees(),residual_covariance_px2:cov.map(|r|r.map(|v|v as f32))})
}
fn map_polygon(fit:&MotionFit,polygon:&[[f32;2]],w:usize,h:usize)->Option<Vec<[f32;2]>>{
 let m=fit.matrix;let t=fit.translation;
 let out:Vec<_>=polygon.iter().map(|p|{let x=p[0]as f64*w as f64;let y=p[1]as f64*h as f64;[((m[0][0]*x+m[0][1]*y+t[0])/w as f64)as f32,((m[1][0]*x+m[1][1]*y+t[1])/h as f64)as f32]}).collect();polygon_valid(&out).then_some(out)
}
#[cfg(test)]
fn follow_polygon(a:&[[f32;2]],b:&[[f32;2]],polygon:&[[f32;2]],w:usize,h:usize)->Option<Vec<[f32;2]>>{map_polygon(&geometry(a,b,w,h,MotionModel::Similarity)?,polygon,w,h)}
#[derive(Clone,Debug,Serialize)]
pub struct ManualEvidence{pub frame:u64,pub state:&'static str,pub appearance:Option<f32>,pub min_margin:Option<f64>,pub fb_error_px:Option<f64>,pub motion_sigma_px:[f32;2],pub residual_covariance_px2:Option<[[f32;2];2]>,pub transform:Option<MotionFit>,pub observed_points:Vec<bool>,pub learned:bool}
type Point=[f32;2];
use crate::object_tracking::{Appearance,Rect};
fn patch(p:Point,w:usize,h:usize)->Option<Rect>{let(x,y)=point_pixel(p,w,h)?;Some(Rect{x:x-5,y:y-5,w:11,h:11})}
fn gray(rgb:&[u8])->Vec<u8>{rgb.chunks_exact(3).map(|q|((q[0]as u32*54+q[1]as u32*183+q[2]as u32*19)/256)as u8).collect()}
fn anchor_memory(rgb:&[u8],w:usize,h:usize,key:&ManualKey)->Option<Vec<Appearance>>{key.points.iter().map(|&p|Appearance::train(rgb,w,h,patch(p,w,h)?)).collect()}
/// Full raster scan for one immutable reference patch. Two-pass maximum with
/// a nonlocal competitor; no nearest-position tie break can hide ambiguity.
fn global_radius(a:&[u8],b:&[u8],w:usize,h:usize,p:Point,r:usize)->Option<Hit>{
 let(x,y)=point_pixel(p,w,h)?;if x<r||y<r||x>=w.saturating_sub(r)||y>=h.saturating_sub(r){return None}let count=(2*r+1).pow(2);let mut t=vec![0f64;count];let mut n=0;let mut sum=0.;
 for j in y-r..=y+r{for i in x-r..=x+r{let v=a[j*w+i]as f64;t[n]=v;n+=1;sum+=v}}
 let count_f=count as f64;let mean=sum/count_f;let mut var=0.;for v in &mut t{*v-=mean;var+=*v * *v}if var/count_f<4.{return None}
 let mut scores=Vec::with_capacity((w-2*r)*(h-2*r));
 for yy in r..h-r{for xx in r..w-r{let(mut sum,mut sq,mut dot,mut k)=(0.,0.,0.,0);for j in yy-r..=yy+r{for i in xx-r..=xx+r{let v=b[j*w+i]as f64;sum+=v;sq+=v*v;dot+=v*t[k];k+=1;}}let v=sq-sum*sum/count_f;let score=if v/count_f<4.{-1.}else{dot/(var*v).sqrt()};scores.push((score,xx,yy));}}
 let &(score,x,y)=scores.iter().max_by(|a,b|a.0.total_cmp(&b.0))?;
 let second=scores.iter().filter(|q|q.1.abs_diff(x)>3||q.2.abs_diff(y)>3).map(|q|q.0).fold(-1.,f64::max);
 Some(Hit{x,y,score,margin:score-second,accepted:score>=0.88&&score-second>=0.08})
}
/// Global multiscale support search: preserve ambiguity rejection across patch sizes.
/// Only low-evidence primary matches can invoke alternate supports.
fn global_point(a:&[u8],b:&[u8],w:usize,h:usize,p:Point)->Option<Hit>{
 let primary=global_radius(a,b,w,h,p,5);
 if primary.is_some_and(|q|q.accepted||q.score>=0.88){return primary}
 let mut winner:Option<Hit>=None;
 for r in [7usize,3]{if let Some(q)=global_radius(a,b,w,h,p,r){if q.score>=0.88&&!q.accepted{return Some(q)}if q.accepted&&q.score>=0.92&&q.margin>=0.10{if let Some(old)=winner{if old.x.abs_diff(q.x)>2||old.y.abs_diff(q.y)>2{return Some(Hit{accepted:false,..q})}}if winner.is_none_or(|old|q.score>old.score){winner=Some(q)}}}}
 winner.or(primary)
}
/// Deterministic exhaustive consensus over <=8 matches (at most 255 subsets).
/// Inferred points are not measurements and cannot update appearance.
fn robust_fit_policy(a:&[Point],b:&[Option<Point>],w:usize,h:usize,model:MotionModel,adaptive:bool)->Option<(MotionFit,Vec<bool>)>{
 let n=a.len();if n==0||n>8||n!=b.len(){return None}
 let minimum=match model{MotionModel::Affine=>4,MotionModel::Similarity=>if n==1{1}else{2}};
 let required=minimum.max(if adaptive&&n>=5{n/2+1}else{(2*n+2)/3});
 let mut best:Option<(MotionFit,Vec<bool>,usize)>=None;
 let mut conflict=false;
 let project=|f:&MotionFit,p:Point|{let x=p[0]as f64*w as f64;let y=p[1]as f64*h as f64;[(f.matrix[0][0]*x+f.matrix[0][1]*y+f.translation[0])/w as f64,(f.matrix[1][0]*x+f.matrix[1][1]*y+f.translation[1])/h as f64]};
 for mask in 1usize..1usize<<n{
 if (mask.count_ones()as usize)<minimum||(0..n).any(|i|mask&(1<<i)!=0&&b[i].is_none()){continue}
 let ids:Vec<_>=(0..n).filter(|i|mask&(1<<i)!=0).collect();
 let aa:Vec<_>=ids.iter().map(|&i|a[i]).collect();let bb:Vec<_>=ids.iter().map(|&i|b[i].unwrap()).collect();
 let Some(seed)=geometry(&aa,&bb,w,h,model)else{continue};
 let support:Vec<_>=(0..n).map(|i|b[i].is_some_and(|p|{let q=project(&seed,a[i]);((q[0]-p[0]as f64)*w as f64).hypot((q[1]-p[1]as f64)*h as f64)<=2.})).collect();
 let k=support.iter().filter(|v|**v).count();if k<required{continue}
 // A majority is not enough when the surviving points all lie in one corner.
 if k<(2*n+2)/3{let span=|mask:&[bool],axis:usize|{let (lo,hi)=a.iter().zip(mask).filter(|(_,v)|**v).fold((f32::INFINITY,f32::NEG_INFINITY),|(lo,hi),(p,_)|(lo.min(p[axis]),hi.max(p[axis])));hi-lo};let all=vec![true;n];if (0..2).any(|axis|span(&all,axis)>0.04&&span(&support,axis)<0.65*span(&all,axis)){continue}}
 let ids:Vec<_>=(0..n).filter(|&i|support[i]).collect();let aa:Vec<_>=ids.iter().map(|&i|a[i]).collect();let bb:Vec<_>=ids.iter().map(|&i|b[i].unwrap()).collect();
 let Some(fit)=geometry(&aa,&bb,w,h,model)else{continue};
 // Equally supported but materially different motion must not be resolved by ordering.
 if let Some((old,_,count))=&best{if k==*count&&a.iter().any(|&p|{let x=project(old,p);let y=project(&fit,p);((x[0]-y[0])*w as f64).hypot((x[1]-y[1])*h as f64)>3.}){conflict=true;}}
 if best.as_ref().is_none_or(|(old,_,count)|k>*count||k==*count&&fit.rms_px<old.rms_px){if best.as_ref().is_none_or(|(_,_,count)|k>*count){conflict=false}best=Some((fit,support,k));}
 }
 if conflict{return None}best.map(|(f,m,_)|(f,m))
}
#[cfg(test)]
fn robust_fit(a:&[Point],b:&[Option<Point>],w:usize,h:usize,model:MotionModel)->Option<(MotionFit,Vec<bool>)>{robust_fit_policy(a,b,w,h,model,false)}
/// Different patch supports compensate for small occlusions and texture changes.
/// A strong ambiguous primary match cannot be bypassed by a smaller window.
fn local_multiscale(a:&[u8],b:&[u8],w:usize,h:usize,x:usize,y:usize)->Result<Hit>{
 let mut q=locate(a,b,w,h,x,y,5,10)?;if q.accepted{return Ok(q)}
 q=locate(a,b,w,h,x,y,5,24)?;if q.accepted||q.score>=0.80{return Ok(q)}
 for r in [7usize,3]{if x<r||y<r||x>=w.saturating_sub(r)||y>=h.saturating_sub(r){continue}
 let h0=locate(a,b,w,h,x,y,r,24)?;if h0.accepted&&h0.score>=0.88&&h0.margin>=0.08{return Ok(h0)}
 }Ok(q)
}
fn measure_supported(frame:u64,prior:&ManualKey,from:&[u8],to:&[u8],rgb:&[u8],w:usize,h:usize,memory:&mut [Appearance],global:bool,model:MotionModel,prior_support:&[bool],adaptive:bool,prediction:Option<(&ManualKey,[f32;2])>)->Result<Option<(ManualKey,ManualEvidence)>>{
 let n=prior.points.len();let mut measured=vec![None;n];let mut stats=vec![(0f32,0f64,0f64);n];
 for (i,&p) in prior.points.iter().enumerate(){if !prior_support.get(i).copied().unwrap_or(false){continue}let Some((x,y))=point_pixel(p,w,h)else{continue};
 let q=if global{let Some(q)=global_point(from,to,w,h,p)else{continue};q}else{let q=local_multiscale(from,to,w,h,x,y)?;if q.accepted||q.score>=0.80{q}else if let Some((older,sigma))=prediction{let old=older.points[i];let cx=(x as f32+(p[0]-old[0])*w as f32).round().clamp(0.,(w-1)as f32)as usize;let cy=(y as f32+(p[1]-old[1])*h as f32).round().clamp(0.,(h-1)as f32)as usize;let radius=sigma.map(|v|(8.+3.*v).round().clamp(10.,24.)as usize);locate_near(from,to,w,h,x,y,5,[cx,cy],radius)?}else{q}};
 if !q.accepted{continue}
 let back=if global{let Some(q)=global_point(to,from,w,h,[(q.x as f32+0.5)/w as f32,(q.y as f32+0.5)/h as f32])else{continue};q}else{if q.x<5||q.y<5||q.x>=w.saturating_sub(5)||q.y>=h.saturating_sub(5){continue}let back=local_multiscale(to,from,w,h,q.x,q.y)?;if back.accepted||back.score>=0.80{back}else{locate_near(to,from,w,h,q.x,q.y,5,[x,y],[24,24])?}};
 let err=(back.x.abs_diff(x)as f64).hypot(back.y.abs_diff(y)as f64);if !back.accepted||err>1.5{continue}
 let pt=[(q.x as f32+0.5)/w as f32,(q.y as f32+0.5)/h as f32];let Some(score)=patch(pt,w,h).and_then(|r|memory[i].score(rgb,w,h,r))else{continue};
 if score<(if global{0.82}else{0.65}){continue}
 measured[i]=Some(pt);stats[i]=(score,q.margin.min(back.margin),err);
 }
 let strict=robust_fit_policy(&prior.points,&measured,w,h,model,false);let fit_result=if strict.is_some()||!adaptive||global{strict}else{for i in 0..n{if stats[i].0<0.90||stats[i].1<0.10||stats[i].2>1.{measured[i]=None}}robust_fit_policy(&prior.points,&measured,w,h,model,true)};let Some((fit,support))=fit_result else{return Ok(None)};
 let Some(polygon)=map_polygon(&fit,&prior.polygon,w,h)else{return Ok(None)};
 let m=fit.matrix;let t=fit.translation;let mut points=Vec::with_capacity(n);
 let(mut appearance,mut min_margin,mut fb)=(1f32,1f64,0f64);
 for i in 0..n{if support[i]{points.push(measured[i].unwrap());appearance=appearance.min(stats[i].0);min_margin=min_margin.min(stats[i].1);fb=fb.max(stats[i].2);}else{let p=prior.points[i];let x=p[0]as f64*w as f64;let y=p[1]as f64*h as f64;let q=[((m[0][0]*x+m[0][1]*y+t[0])/w as f64)as f32,((m[1][0]*x+m[1][1]*y+t[1])/h as f64)as f32];if !inside(q){return Ok(None)}points.push(q);}}
 let cov=fit.residual_covariance_px2;let missing=support.iter().filter(|v|!**v).count();let penalty=missing as f32/n as f32*3.;
 let sigma=[cov[0][0].sqrt()+fb as f32+0.5+penalty,cov[1][1].sqrt()+fb as f32+0.5+penalty];
 let mut learned=false;if !global&&missing==0&&appearance>=0.90&&min_margin>=0.10&&fb<=1.{for (m,&p) in memory.iter_mut().zip(&points){if let Some(r)=patch(p,w,h){learned|=m.update(rgb,w,h,r)}}}
 Ok(Some((ManualKey{frame,points,polygon},ManualEvidence{frame,state:if global{"recovered"}else if missing>0{"partial_support"}else{"tracked"},appearance:Some(appearance),min_margin:Some(min_margin),fb_error_px:Some(fb),motion_sigma_px:sigma,residual_covariance_px2:Some(cov),transform:Some(fit),observed_points:support,learned})))
}
#[cfg(test)]
fn measure(frame:u64,prior:&ManualKey,from:&[u8],to:&[u8],rgb:&[u8],w:usize,h:usize,memory:&mut [Appearance],global:bool,model:MotionModel)->Result<Option<(ManualKey,ManualEvidence)>>{measure_supported(frame,prior,from,to,rgb,w,h,memory,global,model,&vec![true;prior.points.len()],false,None)}
pub fn manual_clip(p:&douno_core::Project,style:&crate::compositor::Style,id:u64,cfg:&ManualTrack,assume:bool,cancel:&dyn Fn()->bool)->Result<ManualReport>{
 use douno_core::TrackKind;
 let clip=p.tracks.iter().filter(|t|t.kind==TrackKind::Video).flat_map(|t|&t.clips).find(|c|c.id==id).ok_or("Missing video clip")?;
 if clip.locked||clip.frames==0||clip.frames>600||cfg.keys.is_empty()||cfg.keys.len()>600||cfg.keys[0].frame!=0||!cfg.keys.windows(2).all(|w|w[0].frame<w[1].frame)||!(0.0..=0.25).contains(&cfg.feather){return Err("Invalid manual tracking range or keys".into())}
 let n=cfg.keys[0].points.len();let vertices=cfg.keys[0].polygon.len();
 if !(1..=8).contains(&n)||matches!(cfg.model,MotionModel::Affine)&&n<4||cfg.keys.iter().any(|k|k.frame>=clip.frames||k.points.len()!=n||k.polygon.len()!=vertices||!k.points.iter().all(|p|inside(*p))||!polygon_valid(&k.polygon)){return Err("Invalid manual points or polygon".into())}
 let asset=p.assets.iter().find(|a|a.id==clip.asset_id).ok_or("Missing tracking asset")?;
 let source=crate::source::Source::inspect(asset,assume,Some(192))?;let(w,h)=(source.w,source.h);
 let mut dec=std::collections::BTreeMap::new();let mut opens=0;let mut frames=Vec::new();
 // RGB+gray budget <= 85 MiB, independent of source resolution.
 if clip.frames*w as u64*h as u64*4>90*1024*1024{return Err("Manual tracking frame budget".into())}
 for f in 0..clip.frames{if cancel(){return Err("Manual tracking cancelled".into())}let ordinal=source.ordinal(crate::retime::sample(&p.profile,clip,style.retime.get(&id),f)?)?;crate::source::load_at(&mut dec,id,&source,ordinal,&mut opens,cancel)?;
 let raw=&dec[&id].raw;if raw.len()!=w*h*8{return Err("Unexpected tracking pixels".into())}
 let rgb:Vec<u8>=raw.chunks_exact(8).flat_map(|q|[q[1],q[3],q[5]]).collect();let g=gray(&rgb);frames.push((rgb,g));}
 let count=frames.len();let mut keys=vec![None::<ManualKey>;count];let mut evidence=vec![None::<ManualEvidence>;count];let mut scans=0usize;
 // Each user correction starts a new verified appearance interval.
 for (i,seed) in cfg.keys.iter().enumerate(){let a=seed.frame as usize;let b=cfg.keys.get(i+1).map_or(count,|k|k.frame as usize);
 let mut memory=anchor_memory(&frames[a].0,w,h,seed).ok_or("Invalid appearance seed")?;
 keys[a]=Some(seed.clone());evidence[a]=Some(ManualEvidence{frame:seed.frame,state:"manual",appearance:None,min_margin:None,fb_error_px:None,motion_sigma_px:[0.;2],residual_covariance_px2:None,transform:None,observed_points:vec![true;n],learned:false});
 let mut last=a;
 for f in a+1..b{if cancel(){return Err("Manual tracking cancelled".into())}
 let prior=keys[last].as_ref().unwrap();let mut found=None;
 if last+1==f{found=measure_supported(f as u64,prior,&frames[last].1,&frames[f].1,&frames[f].0,w,h,&mut memory,false,cfg.model,&evidence[last].as_ref().unwrap().observed_points,cfg.adaptive_support,if last>a{keys[last-1].as_ref().map(|k|(k,evidence[last].as_ref().unwrap().motion_sigma_px))}else{None})?;}
 if found.as_ref().is_none_or(|(_,e)|e.observed_points.iter().any(|v|!*v))&&scans<12{scans+=1;let recovered=measure_supported(f as u64,seed,&frames[a].1,&frames[f].1,&frames[f].0,w,h,&mut memory,true,cfg.model,&vec![true;n],false,None)?;if let Some((k,e))=recovered{if found.as_ref().is_none_or(|(_,old)|e.observed_points.iter().filter(|v|**v).count()>old.observed_points.iter().filter(|v|**v).count()){found=Some((k,e));}}}
 if let Some((k,e))=found{keys[f]=Some(k);evidence[f]=Some(e);last=f;}
 }
 // Backfill only genuinely observed gaps from the next explicit correction,
 // never interpolate an occlusion. Stop when the first backward check fails.
 if let Some(next)=cfg.keys.get(i+1){let mut reverse=anchor_memory(&frames[b].0,w,h,next).ok_or("Invalid correction seed")?;let mut prior=next.clone();let mut support=vec![true;n];
 for f in (a+1..b).rev(){if cancel(){return Err("Manual tracking cancelled".into())}
 let Some((k,mut e))=measure_supported(f as u64,&prior,&frames[f+1].1,&frames[f].1,&frames[f].0,w,h,&mut reverse,false,cfg.model,&support,cfg.adaptive_support,None)?else{break};
 if let Some(forward)=&keys[f]{
 let disagreement=forward.points.iter().zip(&k.points).chain(forward.polygon.iter().zip(&k.polygon)).map(|(p,q)|((p[0]-q[0])*w as f32).hypot((p[1]-q[1])*h as f32)).fold(0.,f32::max);
 if disagreement>3.{keys[f]=None;e.state="correction_conflict";e.learned=false;evidence[f]=Some(e);}else{if let Some(ev)=&mut evidence[f]{ev.state="bidirectional";}}
 break
 }
 e.state="backward";support=e.observed_points.clone();keys[f]=Some(k.clone());evidence[f]=Some(e);prior=k;}
 }
 }
 if douno_media_io::hash(&asset.path)?!=asset.id{return Err("Tracked source changed".into())}
 let stopped_at=keys.iter().position(Option::is_none).map(|f|f as u64);let complete=stopped_at.is_none();
 let points:Vec<_>=keys.into_iter().flatten().collect();
 // Partial reports expose observations, but the roto is only the contiguous prefix.
 let roto=crate::vfx::Roto{keys:points.iter().take_while(|k|stopped_at.is_none_or(|f|k.frame<f)).map(|k|crate::vfx::RotoKey{frame:k.frame,points:k.polygon.clone()}).collect(),feather:cfg.feather,invert:false};
 if !roto.valid(){return Err("Invalid generated mask".into())}
 let evidence=evidence.into_iter().enumerate().map(|(f,e)|e.unwrap_or(ManualEvidence{frame:f as u64,state:"unresolved",appearance:None,min_margin:None,fb_error_px:None,motion_sigma_px:[w as f32,h as f32],residual_covariance_px2:None,transform:None,observed_points:vec![false;n],learned:false})).collect();
 Ok(ManualReport{roto,points,complete,stopped_at,decoder_opens:opens,evidence})
}
#[cfg(test)]mod manual_tests{use super::*;
 #[test]fn one_point_translation(){let q=follow_polygon(&[[0.4,0.4]],&[[0.5,0.5]],&[[0.2,0.2],[0.5,0.2],[0.5,0.5]],100,50).unwrap();assert!((q[0][0]-0.3).abs()<1e-6);assert!((q[0][1]-0.3).abs()<1e-6);}
 #[test]fn similarity_scale_and_rotation(){let a=[[0.3,0.5],[0.5,0.5]];let b=[[0.4,0.3],[0.4,0.7]];let q=follow_polygon(&a,&b,&[[0.3,0.4],[0.5,0.4],[0.5,0.6]],100,50).unwrap();assert!((q[0][0]-0.45).abs()<1e-6);assert!((q[0][1]-0.3).abs()<1e-6);}
 #[test]fn bad_geometry_rejected(){assert!(follow_polygon(&[[0.4,0.4],[0.4,0.4]],&[[0.5,0.5],[0.5,0.5]],&[[0.2,0.2],[0.5,0.2],[0.5,0.5]],100,50).is_none());assert!(!polygon_valid(&[[0.1,0.1],[0.2,0.2],[0.3,0.3]]));assert!(!polygon_valid(&[[0.1,0.1],[0.8,0.8],[0.1,0.8],[0.7,0.1]]));}
}

#[cfg(test)]mod advanced_manual_tests{use super::*;
 #[test]fn affine_with_redundant_points(){let a=[[0.2,0.2],[0.6,0.2],[0.2,0.6],[0.6,0.6]];let b=a.map(|p|[0.9*p[0]+0.08*p[1]+0.04,1.1*p[1]+0.02]);let fit=geometry(&a,&b,100,100,MotionModel::Affine).unwrap();assert!(fit.rms_px<1e-4);assert!((fit.matrix[0][1]-0.08).abs()<1e-5);assert!(geometry(&a[..3],&b[..3],100,100,MotionModel::Affine).is_none());let col=[[0.2,0.2],[0.3,0.3],[0.4,0.4],[0.5,0.5]];assert!(geometry(&col,&col,100,100,MotionModel::Affine).is_none());}
 fn scene(xs:&[usize])->Vec<u8>{let mut a=vec![20;96*64*3];for &x in xs{for j in 0..11{for i in 0..11{let v=((i*67+j*103+i*j*29)%220+25)as u8;let k=((20+j)*96+x+i)*3;a[k..k+3].fill(v);}}}a}
 #[test]fn unexpected_reappearance_and_duplicate(){let a=scene(&[10]);let b=scene(&[70]);let d=scene(&[10,70]);let p=[15.5/96.,25.5/64.];let ga=gray(&a);let gb=gray(&b);let gd=gray(&d);let q=global_point(&ga,&gb,96,64,p).unwrap();assert!(q.accepted);assert_eq!((q.x,q.y),(75,25));assert!(!global_point(&ga,&gd,96,64,p).unwrap().accepted);
 let key=ManualKey{frame:0,points:vec![p],polygon:vec![[10./96.,20./64.],[21./96.,20./64.],[21./96.,31./64.],[10./96.,31./64.]]};let mut mem=anchor_memory(&a,96,64,&key).unwrap();let (k,e)=measure(7,&key,&ga,&gb,&b,96,64,&mut mem,true,MotionModel::Similarity).unwrap().unwrap();assert_eq!(e.state,"recovered");assert!(!e.learned);assert!((k.polygon[0][0]-70./96.).abs()<1e-5);assert!(measure(8,&key,&ga,&gd,&d,96,64,&mut mem,true,MotionModel::Similarity).unwrap().is_none());}
}

#[cfg(test)]mod robust_tests{use super::*;
 #[test]fn missing_and_outlier(){let a=[[0.2,0.2],[0.6,0.2],[0.2,0.6],[0.6,0.6],[0.4,0.3],[0.4,0.7]];let mut b=a.map(|p|Some([p[0]+0.1,p[1]+0.05]));b[1]=None;b[4]=Some([0.8,0.8]);let(f,m)=robust_fit(&a,&b,100,100,MotionModel::Similarity).unwrap();assert_eq!(m,vec![true,false,true,true,false,true]);assert!((f.translation[0]-10.).abs()<1e-4);assert!((f.translation[1]-5.).abs()<1e-4);b[2]=None;assert!(robust_fit(&a,&b,100,100,MotionModel::Similarity).is_none());}
}

#[cfg(test)]mod partial_image_tests{use super::*;
 fn scene(pts:&[(usize,usize)],shift:usize,missing:Option<usize>)->Vec<u8>{
 let mut a=vec![24;120*80*3];for (i,&(x,y)) in pts.iter().enumerate(){if missing==Some(i){continue}
 for yy in 0..11{for xx in 0..11{let v=((xx*67+yy*103+xx*yy*29+i*xx*37+i*yy*19+i*71)%220+25)as u8;let j=((y-5+yy)*120+x-5+xx+shift)*3;a[j..j+3].fill(v);}}
 }a
 }
 #[test]fn observed_points_support_mask_with_one_missing(){
 let pts=[(20,20),(50,20),(80,20),(20,50),(50,50),(80,50)];
 let a=scene(&pts,0,None);let b=scene(&pts,4,Some(2));
 let key=ManualKey{frame:0,points:pts.iter().map(|&(x,y)|[(x as f32+0.5)/120.,(y as f32+0.5)/80.]).collect(),polygon:vec![[0.1,0.1],[0.8,0.1],[0.8,0.8],[0.1,0.8]]};
 let mut memory=anchor_memory(&a,120,80,&key).unwrap();
 let (next,e)=measure(1,&key,&gray(&a),&gray(&b),&b,120,80,&mut memory,false,MotionModel::Similarity).unwrap().unwrap();
 assert!(!e.observed_points[2]);assert!(e.observed_points.iter().filter(|v|**v).count()>=4);assert!(!e.learned);
 assert!((next.polygon[0][0]-(0.1+4./120.)).abs()<0.005);assert_eq!(e.state,"partial_support");
 let c=scene(&pts,8,None);
 let (_,recovered)=measure(2,&key,&gray(&a),&gray(&c),&c,120,80,&mut memory,true,MotionModel::Similarity).unwrap().unwrap();assert!(recovered.observed_points.iter().all(|v|*v));assert!(!recovered.learned);
 }
}

#[cfg(test)]mod adaptive_tests{use super::*;
 #[test]fn adaptive_majority_requires_spatial_coverage(){let a=[[0.2,0.2],[0.3,0.2],[0.2,0.3],[0.3,0.3],[0.6,0.2],[0.2,0.6],[0.6,0.6],[0.4,0.4]];let mut b=a.map(|p|Some([p[0]+0.1,p[1]+0.05]));for i in [1,3,7]{b[i]=None}assert!(robust_fit_policy(&a,&b,100,100,MotionModel::Similarity,false).is_none());assert_eq!(robust_fit_policy(&a,&b,100,100,MotionModel::Similarity,true).unwrap().1.iter().filter(|v|**v).count(),5);let mut c=a.map(|p|Some([p[0]+0.1,p[1]+0.05]));for i in [4,5,6]{c[i]=None}assert!(robust_fit_policy(&a,&c,100,100,MotionModel::Similarity,true).is_none());}
 #[test]fn directional_center(){let mut a=vec![0;96*64];let mut b=a.clone();for y in 15..26{for x in 15..26{let v=((x*67+y*103+x*y*29)%251)as u8;a[y*96+x]=v;b[(y+3)*96+x+40]=v;}}let q=locate_near(&a,&b,96,64,20,20,5,[60,23],[8,8]).unwrap();assert!(q.accepted);assert_eq!((q.x,q.y),(60,23));}
}

/// Verified untransformed source raster at the source clock, not a composed preview.
pub fn source_raster(asset:&douno_core::Asset,sample:u64,assume:bool,cancel:&dyn Fn()->bool)->Result<(usize,usize,Vec<u8>)>{
 let source=crate::source::Source::inspect(asset,assume,Some(192))?;
 let ordinal=source.ordinal(sample)?;let mut dec=std::collections::BTreeMap::new();let mut opens=0;
 crate::source::load_at(&mut dec,1,&source,ordinal,&mut opens,cancel)?;
 let raw=&dec[&1].raw;let(w,h)=(source.w,source.h);if raw.len()!=w*h*8||w<3||h<3{return Err("Unexpected source raster".into())}
 let mut ppm=format!("P6\n{w} {h}\n255\n").into_bytes();ppm.extend(raw.chunks_exact(8).flat_map(|q|[q[1],q[3],q[5]]));
 if douno_media_io::hash(&asset.path)?!=asset.id{return Err("Mask source changed".into())}
 Ok((w,h,ppm))
}

 /// Bounded persistent SDR sample window for source-space color selections.
 /// Output is explicitly Rec.709 encoded RGB8 (regardless of source transfer).
 pub fn color_rasters(asset:&douno_core::Asset,samples:&[u64],assume:bool,cancel:&dyn Fn()->bool)->Result<(usize,usize,Vec<Vec<u8>>,u64)>{
  if samples.is_empty()||samples.len()>12||samples.windows(2).any(|p|p[0]>p[1]){return Err("Color raster window".into())}
  let lease=douno_media_io::verified_lease::VerifiedMediaLease::open(&asset.path,&asset.id,cancel)?;
  let source=crate::source::Source::inspect(asset,assume,Some(192))?;
  let(w,h)=(source.w,source.h);if w.min(h)<3||w.max(h)>192{return Err("Color raster dimensions".into())}
  let lut=crate::compositor::transfer_table(source.transfer);
  let mut dec=std::collections::BTreeMap::new();let mut opens=0;let mut output=Vec::with_capacity(samples.len());
  for &sample in samples{lease.verify(cancel)?;let ordinal=source.ordinal(sample)?;crate::source::load_at(&mut dec,1,&source,ordinal,&mut opens,cancel)?;
   let raw=&dec[&1].raw;if raw.len()!=w*h*8{return Err("Color raster bytes".into())}
   let rgb=raw.chunks_exact(8).flat_map(|q|[0,2,4].map(|k|(crate::compositor::encode709(lut[u16::from_le_bytes([q[k],q[k+1]])as usize])*255.).round()as u8)).collect();
   output.push(rgb);
  }
  lease.verify(cancel)?;Ok((w,h,output,opens))
 }

/// Sequential working set of two proxy planes, one decoder map for the whole range.
pub fn camera_path(asset:&douno_core::Asset,samples:&[u64],assume:bool,cancel:&dyn Fn()->bool)->Result<Vec<[f64;2]>>{
 if !(2..=120).contains(&samples.len())||samples.windows(2).any(|w|w[0]>=w[1]){return Err("Invalid camera analysis window".into())}
 let lease=douno_media_io::verified_lease::VerifiedMediaLease::open(&asset.path,&asset.id,cancel)?;
 let source=crate::source::Source::inspect(asset,assume,Some(192))?;
 let(w,h)=(source.w,source.h);
 if w.min(h)<32||w.max(h)>192{return Err("Invalid camera proxy".into())}
 let mut dec=std::collections::BTreeMap::new();let mut opens=0;let mut prev=Vec::new();let mut path=vec![[0.,0.]];
 for &sample in samples{
 lease.verify(cancel)?;crate::source::load_at(&mut dec,1,&source,source.ordinal(sample)?,&mut opens,cancel)?;
 let raw=&dec[&1].raw;if raw.len()!=w*h*8{return Err("Invalid camera raster".into())}
 let gray:Vec<u8>=raw.chunks_exact(8).map(|q|((54*q[1] as u32+183*q[3] as u32+19*q[5] as u32)>>8)as u8).collect();
 if !prev.is_empty(){
 let [dx,dy]=camera_shift(&prev,&gray,w,h)?;
 let p=path.last().unwrap();path.push([p[0]+dx/w as f64,p[1]+dy/h as f64]);
 }
 prev=gray;
 }
 lease.verify(cancel)?;Ok(path)
}
fn camera_shift(a:&[u8],b:&[u8],w:usize,h:usize)->Result<[f64;2]>{
 let mut votes=vec![];
 for j in 1..=4{for i in 1..=5{
 let(x,y)=(i*w/6,j*h/5);
 let hit=locate(a,b,w,h,x,y,4,6)?;
 if hit.accepted{votes.push([hit.x as f64-x as f64,hit.y as f64-y as f64]);}
 }}
 let close=|p:&[f64;2],q:&[f64;2]|(p[0]-q[0]).hypot(p[1]-q[1])<=1.5;
 let center=votes.iter().max_by_key(|p|votes.iter().filter(|q|close(p,q)).count()).ok_or("No reliable camera points")?;
 let inliers:Vec<_>=votes.iter().filter(|q|close(center,q)).collect();
 if inliers.len()<5||inliers.len()*2<=votes.len(){return Err("Ambiguous camera motion".into())}
 Ok(std::array::from_fn(|k|inliers.iter().map(|v|v[k]).sum::<f64>()/inliers.len() as f64))
}
#[test]fn robust_translation(){
 let mut a=vec![0u8;96*72];let mut b=a.clone();
 for y in 0..70{for x in 0..93{a[y*96+x]=((x*67+y*103+x*y*29)%251)as u8;b[(y+2)*96+x+3]=a[y*96+x];}}
 assert_eq!(camera_shift(&a,&b,96,72).unwrap(),[3.,2.]);assert!(camera_shift(&a,&vec![0;96*72],96,72).is_err());
}
