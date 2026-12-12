//! E12.1: bounded, review-only tracklet identity continuity over native T08.
//! Never changes measured boxes, never treats flow as a detector, never crosses cuts.
use crate::multi_tracking::{self as mot, Box4, Policy};
use serde::Serialize;
use std::collections::BTreeMap;
const MAX_GAP:u64=48;
const MAX_PAIRS:usize=250_000;
const MARGIN:f64=0.10;

#[derive(Clone,Debug)]
struct Anchor { frame:u64, shot:usize, b:Box4, hist:Vec<f64> }
#[derive(Debug)]
struct Tracklet { class:u8, first:u64, last:u64, first_anchor:Option<Anchor>,
    last_anchor:Option<Anchor>, previous_anchor:Option<Anchor>, anchors:usize, second_anchor:Option<Anchor> }
#[derive(Debug,Serialize)]
pub struct Link { pub from_raw:u64, pub to_raw:u64, pub stable_id:u64,
    pub last_frame:u64, pub first_frame:u64, pub appearance:f64, pub spatial_error:f64, pub cost:f64 }
#[derive(Debug,Serialize)]
pub struct Identity { pub raw_id:u64, pub stable_id:u64, pub class_id:u8 }
#[derive(Serialize)]
pub struct Report { pub source_sha256:String, pub native:mot::Report, pub identities:Vec<Identity>,
    pub rejected:BTreeMap<&'static str,usize>, pub anchored_tracklets:usize, pub viable_pairs:usize, pub links:Vec<Link>, pub compared_pairs:usize, pub budget_exhausted:bool, pub applied:bool, pub scope:&'static str }
#[derive(Clone,Copy,Debug)]
struct Edge { from:u64, to:u64, appearance:f64, spatial_error:f64, cost:f64 }
fn center(b:Box4)->[f64;2]{[b[0]+b[2]*0.5,b[1]+b[3]*0.5]}
fn similarity(a:&Anchor,b:&Anchor)->f64{
    a.hist.iter().zip(&b.hist).map(|(x,y)|x.min(*y)).sum::<f64>().clamp(0.,1.)
}
fn clean(d:&mot::Detection, others:&[mot::Detection], j:usize)->bool{
    let b=d.bbox;
    d.confidence>=0.70 && d.appearance.is_some() && !others.iter().enumerate().any(|(k,o)|{
        if k==j || o.confidence<0.25 {return false}
        let a=o.bbox;
        let overlap=((a[0]+a[2]).min(b[0]+b[2])-a[0].max(b[0])).max(0.)
            *((a[1]+a[3]).min(b[1]+b[3])-a[1].max(b[1])).max(0.);
        overlap/(b[2]*b[3])>=0.20
    })
}
fn candidate(from:u64,a:&Tracklet,to:u64,b:&Tracklet)->Result<Edge,&'static str>{
    if from==to || a.class!=b.class || a.last>=b.first{return Err("order_or_class")}
    if a.anchors<2 || b.anchors<2{return Err("insufficient_anchors")}
    let gap=b.first-a.last;
    if !(1..=MAX_GAP).contains(&gap){return Err("gap")}
    let (p,q,r,s)=(a.previous_anchor.as_ref().ok_or("missing_anchor")?,a.last_anchor.as_ref().ok_or("missing_anchor")?,b.first_anchor.as_ref().ok_or("missing_anchor")?,b.second_anchor.as_ref().ok_or("missing_anchor")?);
    if p.shot!=q.shot || q.shot!=r.shot || r.shot!=s.shot{return Err("shot")}
    // Only a short obscured tail/head may separate clean observations from
    // measured endpoints. Both motion tests use the true anchor distance.
    let tail=a.last.checked_sub(q.frame).ok_or("anchor_order")?;
    let head=r.frame.checked_sub(b.first).ok_or("anchor_order")?;
    let span=r.frame.checked_sub(q.frame).ok_or("anchor_order")?;
    if tail+head>2 || span>MAX_GAP {return Err("obscured_boundary")}
    // Nonconsecutive clean measurements are usable only inside the same shot.
    let before=q.frame.checked_sub(p.frame).ok_or("anchor_order")?;
    let after=s.frame.checked_sub(r.frame).ok_or("anchor_order")?;
    if !(1..=3).contains(&before)||!(1..=3).contains(&after){return Err("anchor_spacing")}
    let appearance=similarity(q,r).min(similarity(p,r)).min(similarity(q,s));
    if appearance<0.85{return Err("appearance")}
    let (x,y,z)=(center(p.b),center(q.b),center(r.b));
    let dt=span as f64;
    // Compare stationary and bounded constant-velocity hypotheses. No generated boxes in report.
    let vx=(y[0]-x[0])/before as f64; let vy=(y[1]-x[1])/before as f64;
    if vx.hypot(vy)>0.025{return Err("speed")}
    let error=(z[0]-y[0]).hypot(z[1]-y[1]).min((z[0]-y[0]-vx*dt).hypot(z[1]-y[1]-vy*dt));
    let radius=(0.5*q.b[2].hypot(q.b[3])).clamp(0.015,0.10);
    let spatial_error=error/radius;
    let scale=(r.b[2]/q.b[2]).ln().abs().max((r.b[3]/q.b[3]).ln().abs());
    if spatial_error>0.75 || scale>0.30{return Err("position_or_scale")}
    if head+tail>0 || gap==1 || before>1 || after>1 {
        // Require reverse prediction and four-way appearance for fragmented measurements.
        let w=center(s.b);
        let ux=(w[0]-z[0])/after as f64;
        let uy=(w[1]-z[1])/after as f64;
        let reverse=(z[0]-ux*dt-y[0]).hypot(z[1]-uy*dt-y[1]);
        if appearance.min(similarity(p,s))<0.90 || ux.hypot(uy)>0.025 ||
           reverse>radius*0.5 || spatial_error>0.5 || scale>0.2 {return Err("bidirectional")}
    }
    let cost=0.55*(1.-appearance)+0.35*spatial_error+0.10*scale;
    Ok(Edge{from,to,appearance,spatial_error,cost})
}
fn select(edges:&[Edge])->Vec<Edge>{
    // Best and runner-up at each endpoint; only mutually unique winners survive.
    fn insert(map:&mut BTreeMap<u64,(Edge,Option<f64>)>,key:u64,e:Edge){
        match map.get_mut(&key){
            None=>{map.insert(key,(e,None));},
            Some((best,second))=>{
                if e.cost<best.cost{*second=Some(best.cost);*best=e;}
                else if second.map_or(true,|s|e.cost<s){*second=Some(e.cost);}
            }
        }
    }
    let(mut outgoing,mut incoming)=(BTreeMap::new(),BTreeMap::new());
    for &e in edges{insert(&mut outgoing,e.from,e);insert(&mut incoming,e.to,e);}
    outgoing.values().filter_map(|(e,other)|{
        let (back,alternative)=incoming.get(&e.to)?;
        if back.from==e.from && other.map_or(true,|v|v-e.cost>=MARGIN)
            && alternative.map_or(true,|v|v-e.cost>=MARGIN){Some(*e)}else{None}
    }).collect()
}
pub fn run(req:&mot::Request)->Result<Report,String>{run_inner(req,None)}
// Offsets derived from verified raster correspondence; None starts a new domain.
pub(crate) fn run_camera(req:&mot::Request,offsets:&[Option<[f64;2]>])->Result<Report,String>{
    if offsets.len()!=req.frames.len(){return Err("camera offset count".into())}
    run_inner(req,Some(offsets))
}
fn run_inner(req:&mot::Request,offsets:Option<&[Option<[f64;2]>]>)->Result<Report,String>{
    let mut native=mot::run_policy(req,Policy::Cooperate)?;
    crate::tracking_sandwich::restore_anchored(req, &mut native)?;
    let mut ts:BTreeMap<u64,Tracklet>=BTreeMap::new();
    let mut shot=0usize;
    let mut prev:Option<u64>=None;
    for (k,(f,o)) in req.frames.iter().zip(&native.frames).enumerate(){
        // Camera motion splits the recovery domain until a calibrated transform is available.
        if f.cut || prev.is_some_and(|p|f.frame-p!=1) || offsets.map_or_else(||f.camera_shift.is_some_and(|v|v!=[0.,0.]),|v|v[k].is_none()){shot+=1;}
        prev=Some(f.frame);
        for obs in &o.observations{
            let (Some(j),Some(b))=(obs.detection_index,obs.bbox) else{continue};
            let d=&f.detections[j];
            let t=ts.entry(obs.id).or_insert_with(||Tracklet{class:obs.class_id,first:f.frame,last:f.frame,
                first_anchor:None,last_anchor:None,previous_anchor:None,anchors:0,second_anchor:None});
            t.last=f.frame;
            if req.geometry_only || f.flow_supported || matches!(obs.state,"partial_observed"|"anchored_measurement") || offsets.is_some_and(|v|v[k].is_none()) || !clean(d,&f.detections,j){continue}
            let Some(hist)=d.appearance.clone() else{continue};
            let mut b=b;
            if let Some(s)=offsets.and_then(|v|v[k]){b[0]-=s[0];b[1]-=s[1];}
            let a=Anchor{frame:f.frame,shot,b,hist};
            if t.anchors==0{t.first_anchor=Some(a.clone());}
            if t.anchors==1{t.second_anchor=Some(a.clone());}
            t.anchors+=1;
            t.previous_anchor=t.last_anchor.take();t.last_anchor=Some(a);
        }
    }
    let mut ends:BTreeMap<u64,Vec<u64>>=BTreeMap::new();
    for (&id,t) in &ts{ends.entry(t.last).or_default().push(id);}
    let(mut compared,mut edges,mut exhausted)=(0usize,Vec::new(),false);
    let mut rejected=BTreeMap::new();
    'scan: for (&id,t) in &ts{
        if t.first<1{continue}
        for (_,ids) in ends.range(t.first.saturating_sub(MAX_GAP)..=t.first-1){
            for &old in ids{
                if compared==MAX_PAIRS{exhausted=true;break 'scan}
                compared+=1;
                match candidate(old,&ts[&old],id,t){
                    Ok(e)=>edges.push(e),
                    Err(reason)=>*rejected.entry(reason).or_insert(0usize)+=1,
                }
            }
        }
    }
    // Fail closed on incomplete search; no link is preferred merely by iteration order.
    let mut chosen=if exhausted{Vec::new()}else{select(&edges)};
    chosen.sort_by_key(|e|(ts[&e.to].first,e.to));
    let mut ids:BTreeMap<u64,u64>=ts.keys().map(|&id|(id,id)).collect();
    let mut links=Vec::new();
    for e in chosen{
        let stable=ids[&e.from];ids.insert(e.to,stable);
        links.push(Link{from_raw:e.from,to_raw:e.to,stable_id:stable,last_frame:ts[&e.from].last,
            first_frame:ts[&e.to].first,appearance:e.appearance,spatial_error:e.spatial_error,cost:e.cost});
    }
    let identities=ids.into_iter().map(|(raw_id,stable_id)|Identity{raw_id,stable_id,class_id:ts[&raw_id].class}).collect();
    Ok(Report{rejected,anchored_tracklets:ts.values().filter(|t|t.anchors>=2).count(),viable_pairs:edges.len(),source_sha256:req.source_sha256.clone(),native,identities,links,compared_pairs:compared,
        budget_exhausted:exhausted,applied:false,scope:"offline measured-tracklet identity review; no mask, interpolation or journal edit"})
}
#[cfg(test)]
mod tests{
    use super::*;
    fn request(cut:bool,wrong:bool)->mot::Request{
        let mut frames=Vec::new();
        for f in 0..24{
            let detections=if [0,1,22,23].contains(&f){
                let mut a=vec![0.;64];a[usize::from(wrong&&f>=22)]=1.;
                vec![mot::Detection{bbox:[0.3,0.3,0.2,0.2],class_id:0,confidence:0.95,appearance:Some(a),regions:None}]
            }else{vec![]};
            frames.push(mot::Frame{frame:f,detections,camera_shift:None,cut:cut&&f==12,flow_supported:false});
        }
        mot::Request{source_sha256:"a".repeat(64),frames,geometry_only:false,directional:false,multidirectional:false,adaptive_motion:false}
    }
    #[test]fn adjacent_or_sparse_requires_bidirectional_agreement(){
        fn part(first:u64,last:u64,x:f64)->Tracklet{
            let anchor=|frame|Some(Anchor{frame,shot:0,b:[if frame==first{0.3}else{x},0.3,0.2,0.2],hist:vec![1.]});
            Tracklet{class:1,first,last,first_anchor:anchor(first),second_anchor:anchor(last),previous_anchor:anchor(first),last_anchor:anchor(last),anchors:2}
        }
        let a=part(0,2,0.3);
        assert!(candidate(1,&a,2,&part(3,5,0.3)).is_ok());
        let mut occluded=part(0,2,0.3);
        occluded.last=4;
        assert!(candidate(1,&occluded,2,&part(5,7,0.3)).is_ok());
        assert!(candidate(1,&occluded,2,&part(5,7,0.6)).is_err());
        occluded.last=5;
        assert_eq!(candidate(1,&occluded,2,&part(6,8,0.3)).unwrap_err(),"obscured_boundary");
        assert!(candidate(1,&a,2,&part(3,5,0.6)).is_err());
        assert!(candidate(1,&a,2,&part(2,4,0.3)).is_err());
        assert!(candidate(1,&a,2,&part(3,7,0.3)).is_err());
    }
    #[test]fn recovers_beyond_native_retention(){
        let r=run(&request(false,false)).unwrap();
        assert_eq!(r.links.len(),1);
        assert_eq!(r.identities.len(),2);
        assert_eq!(r.identities[0].stable_id,r.identities[1].stable_id);
        assert!(r.native.frames[10].observations.iter().all(|o|o.bbox.is_none()));
        assert!(!r.applied);
    }
    #[test]
    fn measured_hole_matches_t08_without_synthetic_boxes() {
        let mut q = request(false, false);
        q.frames.truncate(5);
        let d = q.frames[0].detections[0].clone();
        q.frames[4].detections.push(d.clone());
        q.frames[3].detections.push(mot::Detection { confidence: 0.25, ..d });
        let expected = crate::tracking_sandwich::run_t08_anchored(&q).unwrap();
        let result = run(&q).unwrap();
        let obs = &result.native.frames[3].observations[0];
        assert_eq!(obs.state, "anchored_measurement");
        assert_eq!(obs.detection_index, Some(0));
        assert_eq!(obs.bbox, Some(expected.frames[3].observations[0].bbox));
        assert!(result.native.frames[2].observations[0].bbox.is_none());
        assert!(!obs.appearance_updated);
    }
    #[test]fn cut_and_changed_appearance_veto(){
        let r=run(&request(true,false)).unwrap();
        assert!(r.links.is_empty());
        assert_eq!(r.rejected.get("shot"),Some(&1));
        assert_eq!(r.compared_pairs,r.rejected.values().sum::<usize>()+r.viable_pairs);
        assert!(run(&request(false,true)).unwrap().links.is_empty());
    }
    #[test]fn unknown_camera_motion_veto(){
        let mut q=request(false,false);q.frames[12].camera_shift=Some([0.01,0.]);
        assert!(run(&q).unwrap().links.is_empty());
    }
    #[test]fn geometry_only_does_not_claim_identity(){
        let mut q=request(false,false);q.geometry_only=true;
        assert!(run(&q).unwrap().links.is_empty());
    }
    #[test]fn mutual_margin_rejects_ties_and_competitors(){
        let e=|from,to,cost|Edge{from,to,cost,appearance:1.,spatial_error:0.};
        assert!(select(&[e(1,3,0.1),e(2,3,0.12)]).is_empty());
        assert!(select(&[e(1,3,0.1),e(1,4,0.12)]).is_empty());
        assert_eq!(select(&[e(1,3,0.1),e(2,3,0.3)]).len(),1);
    }
}
