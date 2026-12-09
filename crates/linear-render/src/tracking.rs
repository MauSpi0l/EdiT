//! Translational region tracking using zero-mean normalized correlation, with rejection.
use serde::{Serialize,Deserialize};
use douno_core::Result;
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]pub struct MaskKey{pub frame:u64,pub center:[f32;2]}
pub fn valid(k:&[MaskKey])->bool{k.len()<=4096&&k.windows(2).all(|p|p[0].frame<p[1].frame)&&k.iter().all(|p|p.center.iter().all(|v|v.is_finite()&&(0.0..=1.).contains(v)))}
pub fn center(keys:&[MaskKey],f:u64,default:[f32;2])->[f32;2]{if keys.is_empty(){return default}let i=keys.partition_point(|k|k.frame<=f);if i==0{return keys[0].center}if i==keys.len(){return keys[i-1].center}let(a,b)=(keys[i-1],keys[i]);let t=(f-a.frame)as f32/(b.frame-a.frame)as f32;std::array::from_fn(|c|a.center[c]+t*(b.center[c]-a.center[c]))}
#[derive(Clone,Copy,Debug,Serialize)]pub struct Hit{pub x:usize,pub y:usize,pub score:f64,pub margin:f64,pub accepted:bool}
pub fn locate(a:&[u8],b:&[u8],w:usize,h:usize,x:usize,y:usize,r:usize,search:usize)->Result<Hit>{if w.checked_mul(h)!=Some(a.len())||a.len()!=b.len()||w>4096||h>4096||!(2..=24).contains(&r)||search>32||x<r||y<r||x>=w.saturating_sub(r)||y>=h.saturating_sub(r){return Err("invalid tracking geometry".into())}let mut scores=Vec::new();for yy in y.saturating_sub(search).max(r)..=(y+search).min(h-r-1){for xx in x.saturating_sub(search).max(r)..=(x+search).min(w-r-1){let(mut sa,mut sb,mut aa,mut bb,mut ab,mut n)=(0.,0.,0.,0.,0.,0.);for j in 0..2*r+1{for i in 0..2*r+1{let p=a[(y-r+j)*w+x-r+i]as f64;let q=b[(yy-r+j)*w+xx-r+i]as f64;sa+=p;sb+=q;aa+=p*p;bb+=q*q;ab+=p*q;n+=1.;}}let va=aa-sa*sa/n;let vb=bb-sb*sb/n;let corr=if va/n<4.||vb/n<4.{-1.}else{(ab-sa*sb/n)/(va*vb).sqrt()};scores.push((corr,xx,yy));}}scores.sort_by(|a,b|b.0.total_cmp(&a.0));let(s,xx,yy)=scores[0];let second=scores.iter().find(|p|p.1.abs_diff(xx)>2||p.2.abs_diff(yy)>2).map_or(-1.,|p|p.0);let margin=s-second;Ok(Hit{x:xx,y:yy,score:s,margin,accepted:s>=0.80&&margin>=0.04})}
#[cfg(test)]mod tests{use super::*;#[test]fn translated(){let mut a=vec![0;64*48];let mut b=a.clone();for y in 15..26{for x in 15..26{let q=((x*67+y*103+x*y*29)%251)as u8;a[y*64+x]=q;b[(y+2)*64+x+4]=q;}}let h=locate(&a,&b,64,48,20,20,5,8).unwrap();assert!(h.accepted);assert_eq!((h.x,h.y),(24,22));}#[test]fn flat_rejected(){assert!(!locate(&[0;400],&[0;400],20,20,10,10,3,3).unwrap().accepted)}}
/// Track one clip from a user-provided source-normalized seed, stop on ambiguity.
pub fn clip(p:&douno_core::Project,style:&mut crate::compositor::Style,id:u64,seed:[f32;2],assume:bool,color_layer:Option<usize>)->Result<serde_json::Value>{use douno_core::TrackKind;let c=p.tracks.iter().filter(|t|t.kind==TrackKind::Video).flat_map(|t|&t.clips).find(|c|c.id==id).ok_or("video clip not found")?;if c.locked{return Err("locked clip".into())}if !seed.iter().all(|v|(0.0..=1.).contains(v)){return Err("seed outside normalized source".into())}let a=p.assets.iter().find(|a|a.id==c.asset_id).ok_or("missing asset")?;let s=crate::source::Source::inspect(a,assume,Some(192))?;let mut dec=std::collections::BTreeMap::new();let mut opens=0;let mut prev=Vec::new();let mut keys=vec![MaskKey{frame:0,center:seed}];let mut hits=Vec::new();let(mut x,mut y)=((seed[0]*s.w as f32)as usize,(seed[1]*s.h as f32)as usize);let mut stopped=None;for f in (0..c.frames).step_by(2).take(4096){let ordinal=s.ordinal(crate::retime::sample(&p.profile,c,style.retime.get(&id),f)?)?;crate::source::load_at(&mut dec,id,&s,ordinal,&mut opens,&||false)?;let cur:Vec<u8>=dec[&id].raw.chunks_exact(8).map(|q|((q[1]as u32*54+q[3]as u32*183+q[5]as u32*19)/256)as u8).collect();if !prev.is_empty(){let h=consensus(&prev,&cur,s.w,s.h,x,y,5,10)?;hits.push(serde_json::json!({"frame":f,"hit":h}));if !h.accepted{stopped=Some(f);break}let back=consensus(&cur,&prev,s.w,s.h,h.x,h.y,5,10)?;if !back.accepted||back.x.abs_diff(x)>1||back.y.abs_diff(y)>1{stopped=Some(f);break}(x,y)=(h.x,h.y);keys.push(MaskKey{frame:f,center:[(x as f32+0.5)/s.w as f32,(y as f32+0.5)/s.h as f32]});}prev=cur;}let l=style.layers.entry(id).or_default();let default_mask=crate::compositor::Mask{shape:crate::compositor::Shape::Ellipse,center:seed,size:[0.2,0.2],feather:0.15,invert:false};let last=keys.last().map(|k|k.frame);if let Some(i)=color_layer{let g=l.color_layers.get_mut(i).ok_or("color layer index missing")?;if g.mask.is_none(){g.mask=Some(default_mask);}g.mask_keys=keys;}else{if l.mask.is_none(){l.mask=Some(default_mask);}l.mask_keys=keys;}style.validate()?;Ok(serde_json::json!({"clip":id,"color_layer":color_layer,"stopped_at":stopped,"last_key":last,"hits":hits,"policy":"hold last accepted center, review manually"}))}

/// Consensus of five independently forward/backward-checked region matches.
/// A coherent translation is accepted only if at least three points agree.
pub fn consensus(a:&[u8],b:&[u8],w:usize,h:usize,x:usize,y:usize,r:usize,search:usize)->Result<Hit>{let d=(r+3)as isize;let mut votes=vec![];for (dx,dy) in [(0,0),(-d,0),(d,0),(0,-d),(0,d)]{let xx=x as isize+dx;let yy=y as isize+dy;if xx<r as isize||yy<r as isize||xx>=w.saturating_sub(r)as isize||yy>=h.saturating_sub(r)as isize{continue}let(xx,yy)=(xx as usize,yy as usize);let q=locate(a,b,w,h,xx,yy,r,search)?;if !q.accepted{continue}let rev=locate(b,a,w,h,q.x,q.y,r,search)?;if rev.accepted&&rev.x.abs_diff(xx)<=1&&rev.y.abs_diff(yy)<=1{votes.push((q.x as isize-xx as isize,q.y as isize-yy as isize,q.score,q.margin));}}let Some(best)=votes.iter().max_by_key(|v|votes.iter().filter(|u|(u.0-v.0).abs()<=1&&(u.1-v.1).abs()<=1).count())else{return Ok(Hit{x,y,score:0.,margin:0.,accepted:false})};let mut group:Vec<_>=votes.iter().filter(|v|(v.0-best.0).abs()<=1&&(v.1-best.1).abs()<=1).copied().collect();if group.len()<3{return Ok(Hit{x,y,score:0.,margin:0.,accepted:false})}group.sort_by_key(|v|v.0);let dx=group[group.len()/2].0;group.sort_by_key(|v|v.1);let dy=group[group.len()/2].1;let nx=x as isize+dx;let ny=y as isize+dy;if nx<r as isize||ny<r as isize||nx>=w.saturating_sub(r)as isize||ny>=h.saturating_sub(r)as isize{return Ok(Hit{x,y,score:0.,margin:0.,accepted:false})}Ok(Hit{x:nx as usize,y:ny as usize,score:group.iter().map(|v|v.2).sum::<f64>()/group.len()as f64,margin:group.iter().map(|v|v.3).fold(1.,f64::min),accepted:true})}

/// Explicit user seeds and polygon; no appearance learning or object classification.
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualKey{pub frame:u64,pub points:Vec<[f32;2]>,pub polygon:Vec<[f32;2]>}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManualTrack{pub keys:Vec<ManualKey>,pub feather:f32}
#[derive(Clone,Debug,Serialize)]
pub struct ManualReport{pub roto:crate::vfx::Roto,pub points:Vec<ManualKey>,pub complete:bool,pub stopped_at:Option<u64>,pub decoder_opens:u64}
fn inside(p:[f32;2])->bool{p.iter().all(|v|v.is_finite()&&(0.0..=1.).contains(v))}
fn polygon_valid(p:&[[f32;2]])->bool{
 if p.len()<3||p.len()>64||!p.iter().all(|v|inside(*v)){return false}
 let area=p.iter().zip(p.iter().cycle().skip(1)).map(|(a,b)|a[0]*b[1]-a[1]*b[0]).sum::<f32>().abs()/2.;
 area>0.0001&&p.iter().zip(p.iter().cycle().skip(1)).all(|(a,b)|(a[0]-b[0]).hypot(a[1]-b[1])>0.0001)
}
fn point_pixel(p:[f32;2],w:usize,h:usize)->Option<(usize,usize)>{
 if !inside(p)||w<11||h<11{return None}
 let x=(p[0]*w as f32).floor()as usize;let y=(p[1]*h as f32).floor()as usize;
 (x>=5&&y>=5&&x<w-5&&y<h-5).then_some((x,y))
}
/// Fit translation for one point, or orientation-preserving similarity for multiple points.
/// Work in pixel coordinates to avoid aspect-ratio distortion.
fn follow_polygon(a:&[[f32;2]],b:&[[f32;2]],polygon:&[[f32;2]],w:usize,h:usize)->Option<Vec<[f32;2]>>{
 if a.is_empty()||a.len()!=b.len(){return None}
 let wh=[w as f64,h as f64];let pix=|p:[f32;2]|[p[0]as f64*wh[0],p[1]as f64*wh[1]];
 let aa:Vec<_>=a.iter().copied().map(pix).collect();let bb:Vec<_>=b.iter().copied().map(pix).collect();
 let center=|p:&[[f64;2]]|[p.iter().map(|x|x[0]).sum::<f64>()/p.len()as f64,p.iter().map(|x|x[1]).sum::<f64>()/p.len()as f64];
 let ca=center(&aa);let cb=center(&bb);let mut dot=0.;let mut cross=0.;let mut norm=0.;
 for (x,y) in aa.iter().zip(&bb){let x=[x[0]-ca[0],x[1]-ca[1]];let y=[y[0]-cb[0],y[1]-cb[1]];dot+=x[0]*y[0]+x[1]*y[1];cross+=x[0]*y[1]-x[1]*y[0];norm+=x[0]*x[0]+x[1]*x[1];}
 let (c,s)=if a.len()==1{(1.,0.)}else{if norm<16.{return None}(dot/norm,cross/norm)};
 if !(0.75..=1.33).contains(&c.hypot(s)){return None}
 let transform=|p:[f64;2]|{let x=p[0]-ca[0];let y=p[1]-ca[1];[c*x-s*y+cb[0],s*x+c*y+cb[1]]};
 if aa.iter().zip(&bb).any(|(x,y)|{let q=transform(*x);(q[0]-y[0]).hypot(q[1]-y[1])>2.}){return None}
 let out:Vec<_>=polygon.iter().map(|p|{let q=transform(pix(*p));[(q[0]/wh[0])as f32,(q[1]/wh[1])as f32]}).collect();
 polygon_valid(&out).then_some(out)
}
pub fn manual_clip(p:&douno_core::Project,style:&crate::compositor::Style,id:u64,cfg:&ManualTrack,assume:bool,cancel:&dyn Fn()->bool)->Result<ManualReport>{
 use douno_core::TrackKind;
 let clip=p.tracks.iter().filter(|t|t.kind==TrackKind::Video).flat_map(|t|&t.clips).find(|c|c.id==id).ok_or("Missing video clip")?;
 if clip.locked||clip.frames==0||clip.frames>600||cfg.keys.is_empty()||cfg.keys.len()>600||cfg.keys[0].frame!=0||!cfg.keys.windows(2).all(|w|w[0].frame<w[1].frame)||!(0.0..=0.25).contains(&cfg.feather){return Err("Invalid manual tracking range or keys".into())}
 let n=cfg.keys[0].points.len();let vertices=cfg.keys[0].polygon.len();
 if !(1..=8).contains(&n)||cfg.keys.iter().any(|k|k.frame>=clip.frames||k.points.len()!=n||k.polygon.len()!=vertices||!k.points.iter().all(|p|inside(*p))||!polygon_valid(&k.polygon)){return Err("Invalid manual points or polygon".into())}
 let asset=p.assets.iter().find(|a|a.id==clip.asset_id).ok_or("Missing tracking asset")?;
 let source=crate::source::Source::inspect(asset,assume,Some(192))?;let(w,h)=(source.w,source.h);
 let mut dec=std::collections::BTreeMap::new();let mut opens=0;let mut prev=vec![];let mut keys=Vec::<ManualKey>::new();let mut stopped_at=None;let mut next=0;
 for f in 0..clip.frames{
 if cancel(){return Err("Manual tracking cancelled".into())}
 let ordinal=source.ordinal(crate::retime::sample(&p.profile,clip,style.retime.get(&id),f)?)?;
 crate::source::load_at(&mut dec,id,&source,ordinal,&mut opens,cancel)?;
 let raw=&dec[&id].raw;if raw.len()!=w*h*8{return Err("Unexpected tracking pixels".into())}
 let cur:Vec<u8>=raw.chunks_exact(8).map(|q|((q[1]as u32*54+q[3]as u32*183+q[5]as u32*19)/256)as u8).collect();
 if cfg.keys.get(next).is_some_and(|k|k.frame==f){let k=cfg.keys[next].clone();if k.points.iter().any(|p|point_pixel(*p,w,h).is_none()){return Err("Manual point too close to source boundary".into())}keys.push(k);next+=1;}
 else{
 let prior=keys.last().ok_or("Missing seed")?;let mut points=vec![];
 for pt in &prior.points{
 let Some((x,y))=point_pixel(*pt,w,h)else{break};let q=locate(&prev,&cur,w,h,x,y,5,10)?;
 if !q.accepted{break}let back=locate(&cur,&prev,w,h,q.x,q.y,5,10)?;
 if !back.accepted||back.x.abs_diff(x)>1||back.y.abs_diff(y)>1{break}
 points.push([(q.x as f32+0.5)/w as f32,(q.y as f32+0.5)/h as f32]);
 }
 if points.len()!=n{stopped_at=Some(f);break}
 let Some(polygon)=follow_polygon(&prior.points,&points,&prior.polygon,w,h)else{stopped_at=Some(f);break};
 keys.push(ManualKey{frame:f,points,polygon});
 }
 prev=cur;
 }
 if douno_media_io::hash(&asset.path)?!=asset.id{return Err("Tracked source changed".into())}
 let roto=crate::vfx::Roto{keys:keys.iter().map(|k|crate::vfx::RotoKey{frame:k.frame,points:k.polygon.clone()}).collect(),feather:cfg.feather,invert:false};
 if !roto.valid(){return Err("Invalid generated mask".into())}
 Ok(ManualReport{roto,points:keys,complete:stopped_at.is_none(),stopped_at,decoder_opens:opens})
}
#[cfg(test)]mod manual_tests{use super::*;
 #[test]fn one_point_translation(){let q=follow_polygon(&[[0.4,0.4]],&[[0.5,0.5]],&[[0.2,0.2],[0.5,0.2],[0.5,0.5]],100,50).unwrap();assert!((q[0][0]-0.3).abs()<1e-6);assert!((q[0][1]-0.3).abs()<1e-6);}
 #[test]fn similarity_scale_and_rotation(){let a=[[0.3,0.5],[0.5,0.5]];let b=[[0.4,0.3],[0.4,0.7]];let q=follow_polygon(&a,&b,&[[0.3,0.4],[0.5,0.4],[0.5,0.6]],100,50).unwrap();assert!((q[0][0]-0.45).abs()<1e-6);assert!((q[0][1]-0.3).abs()<1e-6);}
 #[test]fn bad_geometry_rejected(){assert!(follow_polygon(&[[0.4,0.4],[0.4,0.4]],&[[0.5,0.5],[0.5,0.5]],&[[0.2,0.2],[0.5,0.2],[0.5,0.5]],100,50).is_none());assert!(!polygon_valid(&[[0.1,0.1],[0.2,0.2],[0.3,0.3]]));}
}
