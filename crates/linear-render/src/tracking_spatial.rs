//! T08 spatial evidence lane: direct forward/backward surface anchors
//! and verified caller-supplied ROSI/SANDWICH proposals. Estimates only.
use crate::{multi_tracking as m,tracking_sandwich as s,surface_tracking::Anchor};
use serde::{Deserialize,Serialize};
use sha2::{Digest,Sha256};
use std::{io::Read,collections::BTreeMap,time::Instant};
#[derive(Deserialize)]pub struct SpatialFrame{pub frame:u64,pub pixel_sha256:String,pub proposals:Vec<m::Box4>}
#[derive(Deserialize)]pub struct Request{pub tracking:m::Request,pub width:usize,pub height:usize,pub spatial:Vec<SpatialFrame>}
#[derive(Serialize)]pub struct Audit{pub gap_candidates:usize,pub tested:usize,pub surface_rejected:usize,pub conflict_rejected:usize,pub visual_accepted:usize,pub rosi_accepted:usize,pub patch_tests:u64,pub ms:f64}
#[derive(Serialize)]pub struct Report{pub source_sha256:String,pub measured:Vec<s::Row>,pub visual:Vec<s::Row>,pub corroborated:Vec<s::Row>,pub audit:Audit,pub applied:bool,pub scope:&'static str}
fn valid(b:m::Box4)->bool{b.iter().all(|v|v.is_finite())&&b[0]>=0.&&b[1]>=0.&&b[2]>0.&&b[3]>0.&&b[0]+b[2]<=1.000001&&b[1]+b[3]<=1.000001}
fn iou(a:m::Box4,b:m::Box4)->f64{let v=((a[0]+a[2]).min(b[0]+b[2])-a[0].max(b[0])).max(0.)*((a[1]+a[3]).min(b[1]+b[3])-a[1].max(b[1])).max(0.);v/(a[2]*a[3]+b[2]*b[3]-v).max(1e-12)}
fn px(b:m::Box4,w:usize,h:usize)->[usize;4]{[(b[0]*w as f64).floor().max(0.)as usize,(b[1]*h as f64).floor().max(0.)as usize,((b[0]+b[2])*w as f64).ceil().min(w as f64)as usize,((b[1]+b[3])*h as f64).ceil().min(h as f64)as usize]}
fn crop(a:&[u8],w:usize,r:[usize;4])->Vec<u8>{let mut v=Vec::with_capacity((r[2]-r[0])*(r[3]-r[1]));for y in r[1]..r[3]{v.extend_from_slice(&a[y*w+r[0]..y*w+r[2]])}v}
fn seed(b:[usize;4],r:[usize;4])->Vec<u8>{let w=r[2]-r[0];let h=r[3]-r[1];let mut v=vec![0;w*h];for y in b[1]..b[3]{for x in b[0]..b[2]{v[(y-r[1])*w+x-r[0]]=1}}v}
fn extent(a:&[u8],r:[usize;4],w:usize,h:usize)->Option<m::Box4>{let cw=r[2]-r[0];let mut l=cw;let mut t=r[3]-r[1];let(mut rr,mut bb)=(0,0);for(i,&v)in a.iter().enumerate(){if v!=0{let x=i%cw;let y=i/cw;l=l.min(x);t=t.min(y);rr=rr.max(x+1);bb=bb.max(y+1)}}if rr<=l||bb<=t{return None}Some([(r[0]+l)as f64/w as f64,(r[1]+t)as f64/h as f64,(rr-l)as f64/w as f64,(bb-t)as f64/h as f64])}
fn compatible(rows:&[s::Row],k:usize,id:u64,class:u8,b:m::Box4)->bool{rows[k].observations.iter().all(|o|o.id!=id&&(o.class_id!=class||iou(o.bbox,b)<0.5))}
pub fn run(q:&Request,mut packed:impl Read)->Result<Report,String>{
 let start=Instant::now();let(w,h)=(q.width,q.height);let n=q.tracking.frames.len();
 if !(16..=192).contains(&w)||!(16..=192).contains(&h)||n==0||n>120||q.spatial.len()!=n{return Err("spatial budget".into())}
 let mut gray=vec![];let mut rgb=vec![0;w*h*3];
 for (i,f) in q.spatial.iter().enumerate(){if f.frame!=q.tracking.frames[i].frame||f.proposals.len()>32||f.proposals.iter().any(|&b|!valid(b)){return Err("spatial metadata".into())}
 packed.read_exact(&mut rgb).map_err(|e|e.to_string())?;if format!("{:x}",Sha256::digest(&rgb))!=f.pixel_sha256{return Err("raster hash".into())}
 gray.push(rgb.chunks_exact(3).map(|p|((77*p[0]as u32+150*p[1]as u32+29*p[2]as u32+128)>>8)as u8).collect::<Vec<_>>());}
 let mut tail=[0];if packed.read(&mut tail).map_err(|e|e.to_string())?!=0{return Err("trailing raster".into())}
 let mut report=s::run_t08(&q.tracking)?;let measured=report.profiles.remove("anchored").unwrap().frames;let mut visual=measured.clone();let mut corroborated=measured.clone();
 let mut audit=Audit{gap_candidates:0,tested:0,surface_rejected:0,conflict_rejected:0,visual_accepted:0,rosi_accepted:0,patch_tests:0,ms:0.};
 let mut tracks:BTreeMap<u64,Vec<(usize,&s::Obs)>>=BTreeMap::new();for(i,f)in measured.iter().enumerate(){for o in &f.observations{tracks.entry(o.id).or_default().push((i,o));}}
 for(id,points)in tracks{for pair in points.windows(2){let(a,x)=pair[0];let(b,y)=pair[1];let gap=b-a;
 if !(2..=5).contains(&gap)||x.confidence.unwrap_or(0.)<0.5||y.confidence.unwrap_or(0.)<0.5{continue}
 if q.tracking.frames[b].frame-q.tracking.frames[a].frame!=gap as u64||q.tracking.frames[a+1..=b].iter().any(|f|f.cut||f.flow_supported){continue}
 audit.gap_candidates+=gap-1;if audit.tested+gap-1>128{continue}
 let aa=px(x.bbox,w,h);let bb=px(y.bbox,w,h);let r=[aa[0].min(bb[0]).saturating_sub(12),aa[1].min(bb[1]).saturating_sub(12),(aa[2].max(bb[2])+12).min(w),(aa[3].max(bb[3])+12).min(h)];
 let(cw,ch)=(r[2]-r[0],r[3]-r[1]);if cw<16||ch<16||aa[2]-aa[0]<8||aa[3]-aa[1]<8||bb[2]-bb[0]<8||bb[3]-bb[1]<8{continue}
 let pa=Anchor::prepare(&crop(&gray[a],w,r),&seed(aa,r),cw,ch)?;let pb=Anchor::prepare(&crop(&gray[b],w,r),&seed(bb,r),cw,ch)?;
 for k in a+1..b{audit.tested+=1;let image=crop(&gray[k],w,r);let u=pa.propagate(&image,12)?;let v=pb.propagate(&image,12)?;audit.patch_tests+=u.tested_patches+v.tested_patches;
 let (Some(p),Some(t))=(u.mask.as_ref().and_then(|m|extent(m,r,w,h)),v.mask.as_ref().and_then(|m|extent(m,r,w,h)))else{audit.surface_rejected+=1;continue};
 if iou(p,t)<0.60{audit.surface_rejected+=1;continue}let boxx=std::array::from_fn(|j|(p[j]+t[j])*0.5);
 let fraction=(k-a)as f64/gap as f64;let expected=std::array::from_fn(|j|x.bbox[j]*(1.-fraction)+y.bbox[j]*fraction);
 if !valid(boxx)||iou(boxx,expected)<0.45{audit.surface_rejected+=1;continue}
 if !compatible(&visual,k,id,x.class_id,boxx){audit.conflict_rejected+=1;continue}
 let o=s::Obs{id,class_id:x.class_id,bbox:boxx,confidence:None,detection_index:None,state:"surface_supported_estimate",evidence:"bidirectional_surface"};
 visual[k].observations.push(o.clone());audit.visual_accepted+=1;
 // ROSI is class-agnostic, only corroborates geometry. Never creates identity.
 if q.spatial[k].proposals.iter().any(|&p|iou(p,boxx)>=0.45)&&compatible(&corroborated,k,id,x.class_id,boxx){corroborated[k].observations.push(s::Obs{evidence:"surface_and_rosi",..o});audit.rosi_accepted+=1}
 }
 }}
 audit.ms=start.elapsed().as_secs_f64()*1000.;Ok(Report{source_sha256:q.tracking.source_sha256.clone(),measured,visual,corroborated,audit,applied:false,scope:"offline RGB evidence, two detector-box surface anchors; ROSI corroboration only, no measured detection or semantic mask claim"})
}
