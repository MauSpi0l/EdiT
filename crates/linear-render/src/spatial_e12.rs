//! E12.2: verified raster camera translation, separate observed and latent extents,
//! bounded occlusion evidence and source-bound mask admission. No generated alpha.
use crate::{identity_e12 as identity,multi_tracking as mot,surface_tracking,raster_mask};
use serde::{Deserialize,Serialize};
use sha2::{Sha256,Digest};
use std::{collections::{BTreeMap,BTreeSet},io::Read};
type B=mot::Box4;
#[derive(Deserialize)]
pub struct Request{pub tracking:mot::Request,pub width:usize,pub height:usize,pub raster_sha256:Vec<String>}
#[derive(Debug,Serialize)]
pub struct Camera{pub frame:u64,pub state:&'static str,pub shift:Option<[f64;2]>,pub points:usize,pub inliers:usize,pub patch_tests:u64}
#[derive(Debug,Serialize)]
pub struct Item{pub stable_id:u64,pub raw_id:Option<u64>,pub detection_index:Option<usize>,pub observed:Option<B>,pub extent:Option<B>,pub state:&'static str,pub covered_fraction:Option<f64>,pub mask_action:&'static str}
#[derive(Debug,Serialize)]
pub struct Frame{pub frame:u64,pub raster_sha256:String,pub items:Vec<Item>}
#[derive(Serialize)]
pub struct Report{pub source_sha256:String,pub width:usize,pub height:usize,pub camera:Vec<Camera>,pub frames:Vec<Frame>,pub identity:identity::Report,pub applied:bool}
fn sha(bytes:&[u8])->String{format!("{:x}",Sha256::digest(bytes))}
fn contains(b:B,x:f64,y:f64)->bool{x>=b[0]&&x<b[0]+b[2]&&y>=b[1]&&y<b[1]+b[3]}
fn valid(b:B)->bool{b.iter().all(|v|v.is_finite())&&b[0]>=0.&&b[1]>=0.&&b[2]>0.&&b[3]>0.&&b[0]+b[2]<=1.000001&&b[1]+b[3]<=1.000001}
fn gray(rgb:&[u8])->Vec<u8>{rgb.chunks_exact(3).map(|p|((77*p[0]as u32+150*p[1]as u32+29*p[2]as u32+128)>>8)as u8).collect()}
fn background(f:&mot::Frame,w:usize,h:usize)->Vec<u8>{
    (0..w*h).map(|i|{let x=(i%w)as f64/w as f64;let y=(i/w)as f64/h as f64;
        u8::from(!f.detections.iter().any(|d|d.confidence>=0.25&&contains([d.bbox[0]-0.02,d.bbox[1]-0.02,d.bbox[2]+0.04,d.bbox[3]+0.04],x,y))) }).collect()
}
fn camera(a:&[u8],b:&[u8],fa:&mot::Frame,fb:&mot::Frame,w:usize,h:usize)->Result<Camera,String>{
    let mut c=Camera{frame:fb.frame,state:"unresolved",shift:None,points:0,inliers:0,patch_tests:0};
    if fb.cut||fb.frame.checked_sub(fa.frame)!=Some(1)||fa.flow_supported||fb.flow_supported{return Ok(c)}
    let ma=background(fa,w,h);let mb=background(fb,w,h);
    if ma.iter().filter(|&&v|v==1).count()<w*h/4||mb.iter().filter(|&&v|v==1).count()<w*h/4{return Ok(c)}
    if a==b{c.state="exact_raster";c.shift=Some([0.,0.]);return Ok(c)}
    let s=surface_tracking::track(&gray(a),&gray(b),&ma,w,h,8)?;
    c.patch_tests=s.tested_patches;c.points=s.points.len();
    // Use only destinations also outside detected foreground, robust median translation.
    let pts:Vec<_>=s.points.iter().filter(|p|{
        let x=p.after[0].round()as usize;let y=p.after[1].round()as usize;
        x>=2&&y>=2&&x+2<w&&y+2<h&&(y-2..=y+2).all(|j|(x-2..=x+2).all(|i|mb[j*w+i]!=0))
    }).collect();
    if pts.len()<8{return Ok(c)}
    let mut dx:Vec<_>=pts.iter().map(|p|p.after[0]-p.before[0]).collect();
    let mut dy:Vec<_>=pts.iter().map(|p|p.after[1]-p.before[1]).collect();
    dx.sort_by(f64::total_cmp);dy.sort_by(f64::total_cmp);
    let (x,y)=(dx[dx.len()/2],dy[dy.len()/2]);
    let good:Vec<_>=pts.iter().filter(|p|(p.after[0]-p.before[0]-x).hypot(p.after[1]-p.before[1]-y)<=1.).collect();
    c.inliers=good.len();let mut cells=BTreeSet::new();
    for p in good{cells.insert(((p.before[0]*3./w as f64)as usize,(p.before[1]*3./h as f64)as usize));}
    if c.inliers>=8&&c.inliers*5>=pts.len()*4&&cells.len()>=4&&x.abs()<=w as f64*0.25&&y.abs()<=h as f64*0.25{
        c.state="background_translation_candidate";c.shift=Some([x/w as f64,y/h as f64]);
    }Ok(c)
}
// Exact rectangle union intersection via bounded x sweep; overlaps counted once.
fn coverage(b:B,others:&[B])->f64{
    let mut r=Vec::new();
    for o in others{let x=b[0].max(o[0]);let y=b[1].max(o[1]);let x1=(b[0]+b[2]).min(o[0]+o[2]);let y1=(b[1]+b[3]).min(o[1]+o[3]);if x1>x&&y1>y{r.push([x,y,x1,y1]);}}
    let mut xs:Vec<_>=r.iter().flat_map(|v|[v[0],v[2]]).collect();xs.sort_by(f64::total_cmp);xs.dedup();
    let mut total=0.;
    for x in xs.windows(2){let mut ys:Vec<_>=r.iter().filter(|v|v[0]<=x[0]&&v[2]>=x[1]).map(|v|(v[1],v[3])).collect();ys.sort_by(|a,b|a.0.total_cmp(&b.0));let mut end=0.;let mut len=0.;for (a,b) in ys{if b>end{len+=b-a.max(end);end=b;}}total+=(x[1]-x[0])*len;}
    (total/(b[2]*b[3])).clamp(0.,1.)
}
fn classify(o:&mot::Observation,stable:u64,others:&[B])->Item{
    let extent=o.extent_estimate.or(o.prediction);
    let covered=extent.filter(|b|valid(*b)).map(|b|coverage(b,others));
    let state=if o.detection_index.is_some()&&o.bbox.is_some(){
        if o.state=="partial_observed"{"partial_observed"}else{"observed"}
    }else if o.state=="flow_supported"{"flow_only"}
    else if covered.is_some_and(|x|x>=0.90){"full_occlusion_candidate"}else{"unresolved_gap"};
    Item{stable_id:stable,raw_id:Some(o.id),detection_index:o.detection_index,observed:o.bbox,extent,state,covered_fraction:covered,
        mask_action:if state=="observed"{"validate_measured_mask"}else if state=="partial_observed"{"validate_visible_mask_only"}else{"withhold"}}
}
pub fn run(mut q:Request,mut packed:impl Read)->Result<Report,String>{
    let(w,h)=(q.width,q.height);let n=q.tracking.frames.len();
    if !(16..=192).contains(&w)||!(16..=192).contains(&h)||!(1..=120).contains(&n)||q.raster_sha256.len()!=n{return Err("E12 raster budget".into())}
    // Validate the original tracking contract before any raster geometry operations.
    mot::validate_request(&q.tracking)?;
    let mut cameras=Vec::new();let mut offsets=Vec::new();let mut domains=Vec::new();let mut domain=0usize;let mut accum=[0.,0.];
    let mut old=Vec::new();
    for i in 0..n{
        let mut rgb=vec![0;w*h*3];packed.read_exact(&mut rgb).map_err(|e|e.to_string())?;
        if sha(&rgb)!=q.raster_sha256[i]{return Err("E12 raster hash".into())}
        let mut c=if i==0{Camera{frame:q.tracking.frames[i].frame,state:"origin",shift:Some([0.,0.]),points:0,inliers:0,patch_tests:0}}
            else{camera(&old,&rgb,&q.tracking.frames[i-1],&q.tracking.frames[i],w,h)?};
        // An externally supplied shift cannot silently override raster evidence.
        if let Some(hint)=q.tracking.frames[i].camera_shift{if c.shift.is_none_or(|v|(v[0]-hint[0]).abs()>1./w as f64||(v[1]-hint[1]).abs()>1./h as f64){c.state="camera_conflict";c.shift=None;}}
        if let Some(s)=c.shift{accum[0]+=s[0];accum[1]+=s[1];offsets.push(Some(accum));}else{domain+=1;accum=[0.,0.];offsets.push(None);}
        // Estimated background motion is evidence for offline links only.
        // Keep online association independent of unconfirmed raster motion.
        if c.state=="camera_conflict"{q.tracking.frames[i].camera_shift=None;}
        domains.push(domain);cameras.push(c);old=rgb;
    }
    let mut tail=[0];if packed.read(&mut tail).map_err(|e|e.to_string())?!=0{return Err("extra raster bytes".into())}
    let identity=identity::run_camera(&q.tracking,&offsets)?;
    let ids:BTreeMap<_,_>=identity.identities.iter().map(|x|(x.raw_id,x.stable_id)).collect();
    let mut frames=Vec::new();
    for (i,f) in identity.native.frames.iter().enumerate(){
        let mut items=Vec::new();let mut used=BTreeSet::new();
        // A measured object takes precedence over an older unmatched raw ID.
        let mut obs:Vec<_>=f.observations.iter().collect();obs.sort_by_key(|o|(o.detection_index.is_none(),o.id));
        for o in obs{let stable=*ids.get(&o.id).unwrap_or(&o.id);if !used.insert(stable){continue}
            let others:Vec<_>=f.observations.iter().filter(|x|x.id!=o.id&&x.confidence.unwrap_or(0.)>=0.5).filter_map(|x|x.bbox).collect();
            items.push(classify(o,stable,&others));
        }
        frames.push(Frame{frame:f.frame,raster_sha256:q.raster_sha256[i].clone(),items});
    }
    // Fill long recovered gaps as explicitly bracketed hypotheses, never observations.
    let index:BTreeMap<_,_>=frames.iter().enumerate().map(|(i,f)|(f.frame,i)).collect();
    for link in &identity.links{
        let (a,b)=(index[&link.last_frame],index[&link.first_frame]);
        if domains[a]!=domains[b]||offsets[a].is_none()||offsets[b].is_none(){continue}
        let get=|i:usize|frames[i].items.iter().find(|x|x.stable_id==link.stable_id).and_then(|x|x.observed);
        let (Some(left),Some(right))=(get(a),get(b))else{continue};
        let (la,rb)=(offsets[a].unwrap(),offsets[b].unwrap());
        for i in a+1..b{
            let Some(o)=offsets[i]else{continue};let t=(i-a)as f64/(b-a)as f64;
            let mut z=std::array::from_fn(|k|left[k]*(1.-t)+right[k]*t);
            for k in 0..2{z[k]+=o[k]-la[k]*(1.-t)-rb[k]*t;}
            if !valid(z){continue}
            let others:Vec<_>=frames[i].items.iter().filter(|v|v.stable_id!=link.stable_id&&v.detection_index.is_some_and(|j|q.tracking.frames[i].detections[j].confidence>=0.5)).filter_map(|v|v.observed).collect();
            let covered=coverage(z,&others);
            if let Some(old)=frames[i].items.iter_mut().find(|x|x.stable_id==link.stable_id){
                if old.observed.is_some(){continue}
                old.extent=Some(z);old.covered_fraction=Some(covered);old.state=if covered>=0.90{"full_occlusion_candidate"}else{"bracketed_gap"};old.mask_action="withhold";
            }else{frames[i].items.push(Item{stable_id:link.stable_id,raw_id:None,detection_index:None,observed:None,extent:Some(z),state:if covered>=0.90{"full_occlusion_candidate"}else{"bracketed_gap"},covered_fraction:Some(covered),mask_action:"withhold"});}
        }
    }
    for f in &mut frames{f.items.sort_by_key(|x|x.stable_id);}
    Ok(Report{source_sha256:q.tracking.source_sha256,width:w,height:h,camera:cameras,frames,identity,applied:false})
}
// Match mask pixels to a measured observation, not to an independently assigned ID.
// Mask bounds must substantially agree with the measured visible rectangle.
pub fn validate_mask(item:&Item,w:usize,h:usize,runs:&[[usize;2]],others:&[Vec<[usize;2]>])->Result<raster_mask::RasterMask,String>{
    let b=item.observed.filter(|b|valid(*b)).ok_or("no measured visible extent")?;
    if item.detection_index.is_none()||!matches!(item.state,"observed"|"partial_observed"){return Err("unresolved identity".into())}
    let m=raster_mask::from_binary_runs(w,h,runs).ok_or("mask intervals")?;
    let pixels=m.decode().ok_or("mask decode")?;let mut total=0;let mut inside=0;
    let padded=[b[0]-1./w as f64,b[1]-1./h as f64,b[2]+2./w as f64,b[3]+2./h as f64];
    for(i,&p)in pixels.iter().enumerate(){if p!=0{total+=1;if contains(padded,((i%w)as f64+0.5)/w as f64,((i/w)as f64+0.5)/h as f64){inside+=1;}}}
    if total==0||inside*100<95*total{return Err("mask outside measured extent".into())}
    for r in others{let other=raster_mask::from_binary_runs(w,h,r).ok_or("other mask intervals")?.decode().ok_or("other mask decode")?;
        if pixels.iter().zip(other).any(|(&a,b)|a!=0&&b!=0){return Err("conflicting visible masks".into())}}
    Ok(m)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn union_no_double_count(){let b=[0.,0.,1.,1.];assert!((coverage(b,&[[0.,0.,0.5,1.],[0.25,0.,0.5,1.]])-0.75).abs()<1e-12);}
    #[test]fn missing_is_not_visible(){
        let o=mot::Observation{id:1,class_id:0,bbox:None,prediction:Some([0.2,0.2,0.2,0.2]),detection_index:None,state:"occluded_or_unmatched",confidence:None,appearance_updated:false,extent_estimate:None,visible_fraction:None,occlusion_direction:None};
        let item=classify(&o,1,&[[0.1,0.1,0.5,0.5]]);assert_eq!(item.state,"full_occlusion_candidate");assert!(validate_mask(&item,16,16,&[[51,1]],&[]).is_err());
    }
    #[test]fn visible_mask_conflict_and_bounds(){
        let item=Item{stable_id:1,raw_id:Some(1),detection_index:Some(0),observed:Some([0.25,0.25,0.25,0.25]),extent:None,state:"partial_observed",covered_fraction:None,mask_action:"validate_visible_mask_only"};
        assert!(validate_mask(&item,16,16,&[[68,4]],&[]).is_ok());
        assert!(validate_mask(&item,16,16,&[[68,4]],&[vec![[69,1]]]).is_err());
        assert!(validate_mask(&item,16,16,&[[0,4]],&[]).is_err());
    }
    fn fixture()->(Request,Vec<u8>){
        let rgb=vec![42;16*16*3];let frames=(0..24).map(|f|{
            let mut a=vec![0.;64];a[0]=1.;
            mot::Frame{frame:f,detections:if [0,1,22,23].contains(&f){vec![mot::Detection{bbox:[0.3,0.3,0.2,0.2],class_id:0,confidence:0.95,appearance:Some(a),regions:None}]}else{vec![]},camera_shift:None,cut:false,flow_supported:false}
        }).collect();
        (Request{tracking:mot::Request{source_sha256:"a".repeat(64),frames,geometry_only:false,directional:true,multidirectional:true,adaptive_motion:false},width:16,height:16,raster_sha256:vec![sha(&rgb);24]},rgb.repeat(24))
    }
    #[test]fn recovered_gap_is_review_only(){let(q,b)=fixture();let r=run(q,&b[..]).unwrap();assert_eq!(r.identity.links.len(),1);let v=&r.frames[17].items[0];assert_eq!(v.state,"bracketed_gap");assert!(v.observed.is_none());assert_eq!(v.mask_action,"withhold");}
    #[test]fn raster_mismatch_and_cut(){let(q,mut b)=fixture();b[0]=0;assert!(run(q,&b[..]).is_err());let(mut q,b)=fixture();q.tracking.frames[12].cut=true;assert!(run(q,&b[..]).unwrap().identity.links.is_empty());}
    #[test]fn textureless_change_abstains(){let(mut q,mut b)=fixture();let start=12*16*16*3;b[start..start+16*16*3].fill(43);q.raster_sha256[12]=sha(&b[start..start+16*16*3]);let r=run(q,&b[..]).unwrap();assert_eq!(r.camera[12].state,"unresolved");assert!(r.identity.links.is_empty());}

    #[test]fn textured_background_translation(){
        let(w,h)=(64usize,64usize);let mut a=vec![0u8;w*h*3];let mut rng=193u32;
        for p in a.chunks_exact_mut(3){rng=rng.wrapping_mul(1664525).wrapping_add(1013904223);p.fill((rng>>24)as u8);}
        let mut b=vec![0u8;a.len()];
        for y in 1..h{for x in 2..w{let dst=(y*w+x)*3;let src=((y-1)*w+x-2)*3;b[dst..dst+3].copy_from_slice(&a[src..src+3]);}}
        let f=|frame|mot::Frame{frame,detections:vec![],camera_shift:None,cut:false,flow_supported:false};
        let c=camera(&a,&b,&f(0),&f(1),w,h).unwrap();
        assert_eq!(c.state,"background_translation_candidate");assert_eq!(c.shift,Some([2./w as f64,1./h as f64]));
    }
    #[test]fn partial_extent_keeps_measured_visible_box(){
        let visible=[0.2,0.2,0.1,0.2];let full=[0.2,0.2,0.2,0.2];
        let o=mot::Observation{id:1,class_id:0,bbox:Some(visible),prediction:None,detection_index:Some(0),state:"partial_observed",confidence:Some(0.9),appearance_updated:false,extent_estimate:Some(full),visible_fraction:Some(0.5),occlusion_direction:Some("right")};
        let item=classify(&o,1,&[[0.3,0.2,0.1,0.2]]);
        assert_eq!(item.observed,Some(visible));assert_eq!(item.extent,Some(full));assert_eq!(item.mask_action,"validate_visible_mask_only");
        assert!((item.covered_fraction.unwrap()-0.5).abs()<1e-10);
    }
}
