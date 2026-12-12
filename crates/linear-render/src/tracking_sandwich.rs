//! T07 offline SANDWICH: preserve T06 online observations; recover
//! unused measured boxes, link disjoint tracklets, optionally interpolate.
//! No detector threshold/weight change and no synthetic box called measured.
use crate::multi_tracking::{self as m,Box4};
use serde::Serialize;
use std::collections::{BTreeMap,BTreeSet};
use std::time::Instant;
#[derive(Clone,Debug,Serialize)]
pub struct Obs{pub id:u64,pub class_id:u8,pub bbox:Box4,pub confidence:Option<f64>,pub detection_index:Option<usize>,pub state:&'static str,pub evidence:&'static str}
#[derive(Clone,Debug,Serialize)]
pub struct Row{pub frame:u64,pub observations:Vec<Obs>}
#[derive(Clone,Debug,Default,Serialize)]
pub struct Audit{#[serde(skip_serializing_if="zero_count")]pub certified_passes:usize,#[serde(skip_serializing_if="zero_count")]pub dual_certified:usize,#[serde(skip_serializing_if="zero_count")]pub dual_attempts:usize,#[serde(skip_serializing_if="zero_count")]pub dual_rounds:usize,pub recovered:usize,pub chains:usize,pub linked:usize,pub estimated:usize,pub pairs:usize,pub gated:usize,pub ambiguous:usize,pub candidate_edges:usize,#[serde(skip_serializing_if="zero_count")]pub skipped_panels:usize,#[serde(skip_serializing_if="zero_count")]pub coverage_checks:usize,pub ms:f64}
#[derive(Clone,Debug,Serialize)]
pub struct Profile{pub frames:Vec<Row>,pub audit:Audit}
#[derive(Serialize)]
pub struct Report{pub source_sha256:String,pub profiles:BTreeMap<&'static str,Profile>,pub baseline_ms:f64,pub applied:bool,pub scope:&'static str}
fn iou(a:Box4,b:Box4)->f64{let v=((a[0]+a[2]).min(b[0]+b[2])-a[0].max(b[0])).max(0.)*((a[1]+a[3]).min(b[1]+b[3])-a[1].max(b[1])).max(0.);v/(a[2]*a[3]+b[2]*b[3]-v).max(1e-12)}
fn ctr(a:Box4)->[f64;2]{[a[0]+a[2]/2.,a[1]+a[3]/2.]}
fn shift(mut a:Box4,d:[f64;2])->Box4{a[0]+=d[0];a[1]+=d[1];a}
fn app(a:&m::Detection,b:&m::Detection)->Option<f64>{a.appearance.as_ref().zip(b.appearance.as_ref()).map(|(x,y)|x.iter().zip(y).map(|(v,w)|v.min(*w)).sum())}
fn measured<'a>(q:&'a m::Request,i:usize,o:&Obs)->Option<&'a m::Detection>{o.detection_index.and_then(|j|q.frames[i].detections.get(j))}
fn elapsed(t:Instant)->f64{t.elapsed().as_secs_f64()*1000.}
fn contiguous(q:&m::Request,a:usize,b:usize)->bool{a<b&&b<q.frames.len()&&q.frames[b].frame-q.frames[a].frame==(b-a)as u64&&q.frames[a+1..=b].iter().all(|f|!f.cut&&!f.flow_supported)}
fn camera(q:&m::Request,a:usize,b:usize)->[f64;2]{let mut s=[0.;2];for f in &q.frames[a+1..=b]{if let Some(d)=f.camera_shift{s[0]+=d[0];s[1]+=d[1]}}s}
fn clean(q:&m::Request,rows:&[Row],i:usize,j:usize)->bool{
 let d=&q.frames[i].detections[j];!q.frames[i].flow_supported&&d.confidence>=0.10&&rows[i].observations.iter().all(|o|o.detection_index!=Some(j)&&(o.class_id!=d.class_id||iou(o.bbox,d.bbox)<0.60))
}
/// Match mutually unambiguous candidates. Stable order, no per-pair
/// allocations or sorting. Margin is in similarity units.
fn mutual(edges:&[(usize,usize,f64)],n:usize,m:usize,margin:f64)->(Vec<(usize,usize)>,usize){
 let mut a=vec![(None,-1.,-1.);n];let mut b=vec![(None,-1.,-1.);m];
 fn add(x:&mut(Option<usize>,f64,f64),i:usize,v:f64){if v>x.1{x.2=x.1;x.1=v;x.0=Some(i)}else if v>x.2{x.2=v}}
 for &(i,j,v) in edges{add(&mut a[i],j,v);add(&mut b[j],i,v)}
 let(mut r,mut ambiguous)=(vec![],0);
 for(i,&(j,v,u))in a.iter().enumerate(){if let Some(j)=j{if b[j].0==Some(i)&&v-u>=margin&&b[j].1-b[j].2>=margin{r.push((i,j))}else{ambiguous+=1}}}
 (r,ambiguous)
}
fn recover(q:&m::Request,base:&[Row])->Profile{
 let start=Instant::now();let mut rows=base.to_vec();let mut audit=Audit::default();
 let mut chains:Vec<Vec<(usize,usize)>>=vec![];let mut active:Vec<usize>=vec![];
 for i in 0..q.frames.len(){
 if i==0||!contiguous(q,i-1,i){active.clear()}
 let unused:Vec<_>=(0..q.frames[i].detections.len()).filter(|&j|clean(q,base,i,j)).collect();
 let mut edges=vec![];
 if i>0{let cam=camera(q,i-1,i);for (k,&c) in active.iter().enumerate(){let(a,j)=*chains[c].last().unwrap();let old=&q.frames[a].detections[j];for(l,&j)in unused.iter().enumerate(){audit.pairs+=1;let d=&q.frames[i].detections[j];if old.class_id!=d.class_id{audit.gated+=1;continue}let v=iou(shift(old.bbox,cam),d.bbox);if v<0.50||app(old,d).is_some_and(|x|x<0.70){audit.gated+=1;continue}edges.push((k,l,v));}}}
 audit.candidate_edges+=edges.len();let(matches,amb)=mutual(&edges,active.len(),unused.len(),0.08);audit.ambiguous+=amb;
 let mut used=vec![false;unused.len()];let mut next=vec![];
 for(k,l)in matches{let c=active[k];chains[c].push((i,unused[l]));used[l]=true;next.push(c)}
 for(l,&j)in unused.iter().enumerate(){if !used[l]{chains.push(vec![(i,j)]);next.push(chains.len()-1)}}active=next;
 }
 let mut id=base.iter().flat_map(|r|&r.observations).map(|o|o.id).max().unwrap_or(0)+1;
 for chain in chains{if chain.len()<3{continue}
 // Require repeated measurements, not a one-off low confidence box.
 // Do not add a chain if it conflicts with an already recovered chain.
 if chain.iter().any(|&(i,j)|!clean(q,&rows,i,j)){continue}
 for(i,j)in chain{let d=&q.frames[i].detections[j];rows[i].observations.push(Obs{id,class_id:d.class_id,bbox:d.bbox,confidence:Some(d.confidence),detection_index:Some(j),state:"recovered_measurement",evidence:"detector"});audit.recovered+=1}
 id+=1;audit.chains+=1;
 }
 audit.ms=elapsed(start);Profile{frames:rows,audit}
}
#[derive(Clone)]struct Segment{ id:u64, class_id:u8, points:Vec<(usize,Obs)> }
fn segments(rows:&[Row])->Vec<Segment>{
 let mut v:BTreeMap<u64,Segment>=BTreeMap::new();for(i,r)in rows.iter().enumerate(){for o in &r.observations{v.entry(o.id).or_insert_with(||Segment{id:o.id,class_id:o.class_id,points:vec![]}).points.push((i,o.clone()))}}v.into_values().collect()
}
fn velocity(q:&m::Request,s:&Segment,end:bool)->Option<[f64;2]>{
 let n=s.points.len();if n<2{return None}let (a,b)=if end{(&s.points[n-2],&s.points[n-1])}else{(&s.points[0],&s.points[1])};
 if b.0-a.0>3||!contiguous(q,a.0,b.0){return None}let x=ctr(a.1.bbox);let y=ctr(b.1.bbox);let c=camera(q,a.0,b.0);let dt=(b.0-a.0)as f64;Some([(y[0]-x[0]-c[0])/dt,(y[1]-x[1]-c[1])/dt])
}
fn link(q:&m::Request,base:&[Row])->Profile{
 let start=Instant::now();let mut rows=base.to_vec();let mut audit=Audit::default();let ss=segments(base);
 // Sorted start/end windows bound candidate comparisons in time.
 let mut order:Vec<_>=(0..ss.len()).collect();order.sort_by_key(|&i|ss[i].points[0].0);
 let mut edges=vec![];
 for(i,a)in ss.iter().enumerate(){
 if a.points.len()<2{continue}let (at,last)=a.points.last().unwrap();
 let begin=order.partition_point(|&j|ss[j].points[0].0<=*at);
 for &j in &order[begin..]{let b=&ss[j];let(bt,first)=&b.points[0];let gap=bt-at;if gap>12{break}audit.pairs+=1;
 if b.points.len()<2||a.class_id!=b.class_id||!contiguous(q,*at,*bt){audit.gated+=1;continue}
 let ca=camera(q,*at,*bt);let g=gap as f64;let plain=shift(last.bbox,ca);
 let va=velocity(q,a,true).unwrap_or([0.;2]);let vb=velocity(q,b,false).unwrap_or([0.;2]);
 let pred=shift(plain,[va[0]*g,va[1]*g]);let back=shift(first.bbox,[-ca[0]-vb[0]*g,-ca[1]-vb[1]*g]);
 let f=iou(pred,first.bbox);let r=iou(back,last.bbox);let still=iou(plain,first.bbox);
 let visual=measured(q,*at,last).zip(measured(q,*bt,first)).and_then(|(x,y)|app(x,y));
 let score=(0.5*f+0.5*r).max(0.92*still);
 if score<if visual.is_some_and(|v|v>=0.85){0.45}else{0.60}||visual.is_some_and(|v|v<0.65){audit.gated+=1;continue}
 // Refuse crossing over another measured track of same class.
 let conflict=(*at+1..*bt).any(|k|{let t=(k-at)as f64/g;let boxx=std::array::from_fn(|l|last.bbox[l]*(1.-t)+first.bbox[l]*t);base[k].observations.iter().any(|o|o.id!=a.id&&o.id!=b.id&&o.class_id==a.class_id&&iou(o.bbox,boxx)>0.65)});
 if conflict{audit.gated+=1;continue}
 edges.push((i,j,score-0.005*(g-1.)));
 }}
 audit.candidate_edges=edges.len();let(pairs,amb)=mutual(&edges,ss.len(),ss.len(),0.10);audit.ambiguous=amb;
 // Forward-only links: each node has at most one predecessor/successor;
 // no cycle or simultaneous observed time span can occur.
 let mut parent=BTreeMap::new();for(i,j)in pairs{parent.insert(ss[j].id,ss[i].id);audit.linked+=1}
 for r in &mut rows{for o in &mut r.observations{while let Some(&p)=parent.get(&o.id){o.id=p}}r.observations.sort_by_key(|o|o.id)}
 audit.ms=elapsed(start);Profile{frames:rows,audit}
}
fn interpolate(q:&m::Request,base:&[Row])->Profile{
 let start=Instant::now();let mut rows=base.to_vec();let mut audit=Audit::default();
 for s in segments(base){for w in s.points.windows(2){let(a,x)=&w[0];let(b,y)=&w[1];let gap=b-a;
 if !(2..=5).contains(&gap)||!contiguous(q,*a,*b)||x.confidence.unwrap_or(0.)<0.50||y.confidence.unwrap_or(0.)<0.50{continue}
 let c=camera(q,*a,*b);let adjusted=shift(x.bbox,c);
 if iou(adjusted,y.bbox)<0.35{continue}
 let mut adds=vec![];
 for k in *a+1..*b{let t=(k-a)as f64/gap as f64;let cam=camera(q,*a,k);
 let mut z:Box4=std::array::from_fn(|l|x.bbox[l]*(1.-t)+y.bbox[l]*t);z[0]+=cam[0]-c[0]*t;z[1]+=cam[1]-c[1]*t;
 if z[0]<0.||z[1]<0.||z[0]+z[2]>1.000001||z[1]+z[3]>1.000001||rows[k].observations.iter().any(|o|o.id==s.id||(o.class_id==s.class_id&&iou(o.bbox,z)>0.50)){adds.clear();break}
 adds.push((k,Obs{id:s.id,class_id:s.class_id,bbox:z,confidence:None,detection_index:None,state:"interpolated_estimate",evidence:"offline_estimate"}));
 }
 for(k,o)in adds{rows[k].observations.push(o);audit.estimated+=1}
 }}
 audit.ms=elapsed(start);Profile{frames:rows,audit}
}
fn zero_count(n:&usize)->bool{*n==0}
fn combine(a:&Audit,b:&Audit)->Audit{Audit{certified_passes:a.certified_passes+b.certified_passes,dual_certified:a.dual_certified+b.dual_certified,dual_attempts:a.dual_attempts+b.dual_attempts,dual_rounds:a.dual_rounds+b.dual_rounds,recovered:a.recovered+b.recovered,chains:a.chains+b.chains,linked:a.linked+b.linked,estimated:a.estimated+b.estimated,pairs:a.pairs+b.pairs,gated:a.gated+b.gated,ambiguous:a.ambiguous+b.ambiguous,candidate_edges:a.candidate_edges+b.candidate_edges,skipped_panels:a.skipped_panels+b.skipped_panels,coverage_checks:a.coverage_checks+b.coverage_checks,ms:a.ms+b.ms}}
fn baseline(q:&m::Request)->Result<(Vec<Row>,f64),String>{baseline_policy(q,m::Policy::Baseline)}
fn baseline_policy(q:&m::Request,policy:m::Policy)->Result<(Vec<Row>,f64),String>{
 let(base,ms,_)=baseline_policy_stats(q,policy)?;Ok((base,ms))
}
fn baseline_policy_stats(q:&m::Request,policy:m::Policy)->Result<(Vec<Row>,f64,usize),String>{
 let t=Instant::now();let r=m::run_policy(q,policy)?;let baseline_ms=elapsed(t);let certificates=r.frames.iter().map(|f|f.certified_passes).sum();
 let base:Vec<_>=r.frames.iter().map(|f|Row{frame:f.frame,observations:f.observations.iter().filter_map(|o|Some(Obs{id:o.id,class_id:o.class_id,bbox:o.bbox?,confidence:o.confidence,detection_index:o.detection_index,state:o.state,evidence:"detector"})).collect()}).collect();
 Ok((base,baseline_ms,certificates))
}
fn verify(q:&m::Request,p:&Profile)->Result<(),String>{
 for (i,r)in p.frames.iter().enumerate(){let mut ids=BTreeSet::new();let mut det=BTreeSet::new();for o in &r.observations{if !ids.insert(o.id){return Err("overlapping identity".into())}if let Some(j)=o.detection_index{if !det.insert(j)||q.frames[i].detections.get(j).is_none_or(|d|d.bbox!=o.bbox){return Err("measurement changed or reused".into())}}else if o.evidence!="offline_estimate"{return Err("unlabelled prediction".into())}}}Ok(())
}
/// Recover measurements inside an already identified temporal interval.
fn anchored(q:&m::Request,base:&[Row])->Profile{
 let start=Instant::now();let mut rows=base.to_vec();let mut audit=Audit::default();
 let mut proposals:Vec<Vec<(u64,u8,usize,f64)>>=vec![vec![];rows.len()];
 for s in segments(base){for w in s.points.windows(2){let(a,x)=&w[0];let(b,y)=&w[1];let gap=b-a;
 if !(2..=9).contains(&gap)||!contiguous(q,*a,*b){continue}
 let c=camera(q,*a,*b);
 for k in *a+1..*b{let t=(k-a)as f64/gap as f64;let cam=camera(q,*a,k);
 let mut z:Box4=std::array::from_fn(|l|x.bbox[l]*(1.-t)+y.bbox[l]*t);z[0]+=cam[0]-c[0]*t;z[1]+=cam[1]-c[1]*t;
 for(j,d)in q.frames[k].detections.iter().enumerate(){audit.pairs+=1;
 if d.class_id!=s.class_id||!clean(q,base,k,j){audit.gated+=1;continue}
 let v=iou(z,d.bbox);
 if v<0.45{audit.gated+=1;continue}
 let visual=measured(q,*a,x).and_then(|p|app(p,d));if visual.is_some_and(|p|p<0.65){audit.gated+=1;continue}
 proposals[k].push((s.id,s.class_id,j,v));
 }
 }
 }}
 for(k,ps)in proposals.into_iter().enumerate(){let ids:BTreeSet<_>=ps.iter().map(|p|p.0).collect();let ids:Vec<_>=ids.into_iter().collect();
 let edges:Vec<_>=ps.iter().map(|p|(ids.binary_search(&p.0).unwrap(),p.2,p.3)).collect();audit.candidate_edges+=edges.len();
 let (pairs,amb)=mutual(&edges,ids.len(),q.frames[k].detections.len(),0.08);audit.ambiguous+=amb;
 for(i,j)in pairs{let d=&q.frames[k].detections[j];if !clean(q,&rows,k,j){continue}
 rows[k].observations.push(Obs{id:ids[i],class_id:d.class_id,bbox:d.bbox,confidence:Some(d.confidence),detection_index:Some(j),state:"anchored_measurement",evidence:"detector"});audit.recovered+=1;
 }
 rows[k].observations.sort_by_key(|o|o.id);
 }
 audit.ms=elapsed(start);Profile{frames:rows,audit}
}
pub fn run_t08_anchored(q:&m::Request)->Result<Profile,String>{let(base,ms)=baseline_policy(q,m::Policy::Cooperate)?;let mut p=anchored(q,&base);p.audit.ms+=ms;verify(q,&p)?;Ok(p)}

/// Reuse the online pass, retaining predictions and partial visibility metadata.
pub(crate) fn restore_anchored(q: &m::Request, report: &mut m::Report) -> Result<(), String> {
    let rows: Vec<Row> = report.frames.iter().map(|frame| Row {
        frame: frame.frame,
        observations: frame.observations.iter().filter_map(|o| Some(Obs {
            id: o.id, class_id: o.class_id, bbox: o.bbox?, confidence: o.confidence,
            detection_index: o.detection_index, state: o.state, evidence: "detector",
        })).collect(),
    }).collect();
    let profile = anchored(q, &rows);
    verify(q, &profile)?;
    for (frame, row) in report.frames.iter_mut().zip(profile.frames) {
        for obs in row.observations.iter().filter(|o| o.state == "anchored_measurement") {
            let slot = frame.observations.iter_mut().find(|o| o.id == obs.id)
                .ok_or("missing online track for anchored measurement")?;
            if slot.bbox.is_some() || slot.detection_index.is_some() {
                return Err("anchored measurement would replace a detector observation".into());
            }
            slot.bbox = Some(obs.bbox);
            slot.detection_index = obs.detection_index;
            slot.confidence = obs.confidence;
            slot.state = obs.state;
        }
    }
    report.scope = "T08 online association with offline recovery of measured detections only";
    Ok(())
}
/// Recover only an isolated hole with matching measured identities on both
/// sides in the two independently run policies. Never rewrite existing IDs.
fn consensus_holes(q:&m::Request,primary:&Profile,reference:&Profile)->Profile{
 let started=Instant::now();let mut p=primary.clone();
 for k in 1..p.frames.len().saturating_sub(1){
 if !contiguous(q,k-1,k+1){continue}
 for x in &reference.frames[k].observations{
 let Some(j)=x.detection_index else{continue};let d=&q.frames[k].detections[j];
 if d.confidence<0.50||!clean(q,&p.frames,k,j){continue}
 let (Some(a),Some(b))=(reference.frames[k-1].observations.iter().find(|o|o.id==x.id),reference.frames[k+1].observations.iter().find(|o|o.id==x.id))else{continue};
 let (Some(ja),Some(jb))=(a.detection_index,b.detection_index)else{continue};
 let (Some(pa),Some(pb))=(primary.frames[k-1].observations.iter().find(|o|o.detection_index==Some(ja)),primary.frames[k+1].observations.iter().find(|o|o.detection_index==Some(jb)))else{continue};
 if pa.id!=pb.id||pa.class_id!=x.class_id||p.frames[k].observations.iter().any(|o|o.id==pa.id){continue}
 let ca=camera(q,k-1,k);let cb=camera(q,k-1,k+1);let mut pred:Box4=std::array::from_fn(|i|(pa.bbox[i]+pb.bbox[i])*0.5);pred[0]+=ca[0]-0.5*cb[0];pred[1]+=ca[1]-0.5*cb[1];
 if iou(pred,d.bbox)<0.65||app(&q.frames[k-1].detections[ja],d).is_some_and(|v|v<0.75)||app(&q.frames[k+1].detections[jb],d).is_some_and(|v|v<0.75){continue}
 if q.frames[k].detections.iter().enumerate().any(|(other,z)|other!=j&&z.class_id==d.class_id&&z.confidence>=0.50&&clean(q,&p.frames,k,other)&&iou(pred,z.bbox)>=iou(pred,d.bbox)-0.08){continue}
 let mut recovered=x.clone();recovered.id=pa.id;recovered.state="consensus_measurement";p.frames[k].observations.push(recovered);p.audit.recovered+=1;
 }
 p.frames[k].observations.sort_by_key(|o|o.id);
 }
 p.audit.ms+=reference.audit.ms+elapsed(started);p
}
/// Experimental spatial association panel: bridge bounded disagreements using
/// shared measured detections as identity witnesses, not annotation labels.
/// All proposals are computed against immutable input; a competing row or
/// detection must win by a mutual margin. No existing measurement is rewritten.
fn spatial_panel(q:&m::Request,primary:&Profile,reference:&Profile)->Profile{
 let start=Instant::now();let mut out=primary.clone();
 let mut audit=Audit::default();
 for k in 1..primary.frames.len().saturating_sub(1){
  let mut proposals=Vec::<(u64,u8,usize,f64)>::new();
  let base=&primary.frames[k].observations;
  for x in &reference.frames[k].observations{
   let Some(j)=x.detection_index else{continue};
   let d=&q.frames[k].detections[j];
   if d.confidence<0.50||q.frames[k].flow_supported||base.iter().any(|o|o.detection_index==Some(j)){continue}
   let mut left=None;let mut right=None;let mut identity=None;let mut conflict=false;
   for t in k.saturating_sub(6)..=(k+6).min(primary.frames.len()-1){
    if t==k||!(if t<k{contiguous(q,t,k)}else{contiguous(q,k,t)}){continue}
    let Some(y)=reference.frames[t].observations.iter().find(|o|o.id==x.id&&o.class_id==x.class_id)else{continue};
    let Some(jt)=y.detection_index else{continue};
    let Some(z)=primary.frames[t].observations.iter().find(|o|o.detection_index==Some(jt)&&o.class_id==x.class_id)else{continue};
    if identity.is_some_and(|id|id!=z.id){conflict=true;break}
    identity=Some(z.id);
    if t<k{left=Some((t,z,jt));}else if right.is_none(){right=Some((t,z,jt));}
   }
   let (Some((a,pa,ja)),Some((b,pb,jb)),Some(id))=(left,right,identity)else{continue};
   if conflict||base.iter().any(|o|o.id==id){continue}
   audit.pairs+=1;
   let f=(k-a)as f64/(b-a)as f64;let ca=camera(q,a,k);let cb=camera(q,a,b);
   let mut pred:Box4=std::array::from_fn(|i|pa.bbox[i]*(1.-f)+pb.bbox[i]*f);
   pred[0]+=ca[0]-f*cb[0];pred[1]+=ca[1]-f*cb[1];
   let overlap=iou(pred,d.bbox);
   if overlap<0.55||app(&q.frames[a].detections[ja],d).is_some_and(|v|v<0.75)||app(&q.frames[b].detections[jb],d).is_some_and(|v|v<0.75)
    ||base.iter().any(|o|o.class_id==d.class_id&&iou(o.bbox,d.bbox)>=0.85){audit.gated+=1;continue}
   // Relative position consistency against other persistent measured neighbors.
   // Normalize by object size; no absolute image-coordinate or sequence routing.
   let norm=(pred[2].hypot(pred[3])).max(1e-6);
   let dc=ctr(d.bbox);let pc=ctr(pred);let mut support=0usize;let mut residual=0.;
   for n in base.iter().filter(|n|n.class_id==d.class_id&&n.detection_index.is_some()){
    let (Some(na),Some(nb))=(primary.frames[a].observations.iter().find(|o|o.id==n.id&&o.detection_index.is_some()),primary.frames[b].observations.iter().find(|o|o.id==n.id&&o.detection_index.is_some()))else{continue};
    let ac=ctr(na.bbox);let bc=ctr(nb.bbox);let nc=ctr(n.bbox);
    if (nc[0]-pc[0]).hypot(nc[1]-pc[1])>3.*norm{continue}
    let aa=ctr(pa.bbox);let bb=ctr(pb.bbox);
    let rx=(aa[0]-ac[0])*(1.-f)+(bb[0]-bc[0])*f;
    let ry=(aa[1]-ac[1])*(1.-f)+(bb[1]-bc[1])*f;
    residual+=((dc[0]-nc[0]-rx).hypot(dc[1]-nc[1]-ry)/norm).min(2.);
    support+=1;
   }
   let spatial=if support>0{1./(1.+residual/support as f64)}else{1.};
   let score=overlap*(0.8+0.2*spatial);
   // A raw unused alternative with similar geometry vetoes this proposal.
   if q.frames[k].detections.iter().enumerate().any(|(other,z)|other!=j&&z.class_id==d.class_id&&z.confidence>=0.50&&!base.iter().any(|o|o.detection_index==Some(other))&&iou(pred,z.bbox)>=overlap-0.08){audit.ambiguous+=1;continue}
   proposals.push((id,x.class_id,j,score));
  }
  let ids:Vec<_>=proposals.iter().map(|p|p.0).collect::<BTreeSet<_>>().into_iter().collect();
  let edges:Vec<_>=proposals.iter().map(|p|(ids.binary_search(&p.0).unwrap(),p.2,p.3)).collect();
  audit.candidate_edges+=edges.len();
  let (pairs,amb)=mutual(&edges,ids.len(),q.frames[k].detections.len(),0.08);audit.ambiguous+=amb;
  for (i,j) in pairs{
   let d=&q.frames[k].detections[j];
   if out.frames[k].observations.iter().any(|o|o.id==ids[i]||o.detection_index==Some(j)||(o.class_id==d.class_id&&iou(o.bbox,d.bbox)>=0.85)){continue}
   out.frames[k].observations.push(Obs{id:ids[i],class_id:d.class_id,bbox:d.bbox,confidence:Some(d.confidence),detection_index:Some(j),state:"spatial_panel_measurement",evidence:"detector"});
   audit.recovered+=1;
  }
  out.frames[k].observations.sort_by_key(|o|o.id);
 }
 audit.ms=reference.audit.ms+elapsed(start);out.audit=combine(&primary.audit,&audit);out
}
/// R3: reconcile missing measured observations with local shared identity
/// witnesses, including one-sided entry/exit and low-confidence observations.
/// No ground truth, no sequence-specific routing, no ID rewrite.
fn witness_panel(q:&m::Request,primary:&Profile,reference:&Profile)->Profile{
 let start=Instant::now();let mut out=primary.clone();let mut audit=Audit::default();
 let n=primary.frames.len();
 for k in 0..n{
  let base=&primary.frames[k].observations;
  let mut proposals=Vec::<(u64,usize,f64)>::new();
  if q.frames[k].flow_supported||q.frames[k].cut{continue}
  for x in &reference.frames[k].observations{
   let Some(j)=x.detection_index else{continue};
   let d=&q.frames[k].detections[j];
   if d.confidence<0.10||base.iter().any(|o|o.detection_index==Some(j)){continue}
   audit.pairs+=1;
   let mut witnesses=Vec::new();
   for t in k.saturating_sub(12)..=(k+12).min(n-1){
    if t==k||!(if t<k{contiguous(q,t,k)}else{contiguous(q,k,t)}){continue}
    let Some(a)=reference.frames[t].observations.iter().find(|o|o.id==x.id&&o.class_id==x.class_id)else{continue};
    let Some(jt)=a.detection_index else{continue};
    let Some(b)=primary.frames[t].observations.iter().find(|o|o.detection_index==Some(jt)&&o.class_id==x.class_id)else{continue};
    witnesses.push((t,b,jt));
   }
   let Some((_,first,_))=witnesses.first()else{audit.gated+=1;continue};
   let id=first.id;
   if witnesses.iter().any(|(_,o,_)|o.id!=id)||base.iter().any(|o|o.id==id||o.class_id==d.class_id&&iou(o.bbox,d.bbox)>=0.85){audit.ambiguous+=1;continue}
   let left=witnesses.iter().filter(|(t,_,_)|*t<k).next_back();
   let right=witnesses.iter().find(|(t,_,_)|*t>k);
   let mut pred=d.bbox;
   let mut anchor_scores=Vec::new();
   let supported=match(left,right){
    (Some((a,pa,ja)),Some((b,pb,jb)))=>{
     let f=(k-a)as f64/(b-a)as f64;let ca=camera(q,*a,k);let cb=camera(q,*a,*b);
     pred=std::array::from_fn(|i|pa.bbox[i]*(1.-f)+pb.bbox[i]*f);
     pred[0]+=ca[0]-f*cb[0];pred[1]+=ca[1]-f*cb[1];
     anchor_scores.extend([app(&q.frames[*a].detections[*ja],d),app(&q.frames[*b].detections[*jb],d)].into_iter().flatten());true
    },
    _=>{
     // At least three matching observations on one side; nearest within two frames.
     let mut ordered=witnesses.clone();ordered.sort_by_key(|(t,_,_)|t.abs_diff(k));
     if ordered.len()<3||ordered[0].0.abs_diff(k)>2{false}else{
      let(a,pa,ja)=ordered[0];let(b,pb,jb)=ordered[1];
      let ca=if a<k{camera(q,a,k)}else{let c=camera(q,k,a);[-c[0],-c[1]]};
      let cb=if b<a{camera(q,b,a)}else{let c=camera(q,a,b);[-c[0],-c[1]]};
      let x=ctr(pa.bbox);let y=ctr(pb.bbox);let dt=a as f64-b as f64;let gap=k as f64-a as f64;
      pred=shift(pa.bbox,[ca[0]+(x[0]-y[0]-cb[0])*gap/dt,ca[1]+(x[1]-y[1]-cb[1])*gap/dt]);
      anchor_scores.extend([app(&q.frames[a].detections[ja],d),app(&q.frames[b].detections[jb],d)].into_iter().flatten());true
     }
    }
   };
   let ov=iou(pred,d.bbox);
   let floor=if left.is_some()&&right.is_some(){0.55}else{0.65};
   if !supported||ov<floor||anchor_scores.iter().any(|v|*v<0.75){audit.gated+=1;continue}
   if q.frames[k].detections.iter().enumerate().any(|(l,z)|l!=j&&z.class_id==d.class_id&&z.confidence>=0.10&&!base.iter().any(|o|o.detection_index==Some(l))&&iou(pred,z.bbox)>=ov-0.08){audit.ambiguous+=1;continue}
   proposals.push((id,j,ov));
  }
  let ids:Vec<_>=proposals.iter().map(|p|p.0).collect::<BTreeSet<_>>().into_iter().collect();
  let edges:Vec<_>=proposals.iter().map(|p|(ids.binary_search(&p.0).unwrap(),p.1,p.2)).collect();
  audit.candidate_edges+=edges.len();let(pairs,amb)=mutual(&edges,ids.len(),q.frames[k].detections.len(),0.08);audit.ambiguous+=amb;
  for(i,j)in pairs{
   let d=&q.frames[k].detections[j];
   if out.frames[k].observations.iter().any(|o|o.id==ids[i]||o.detection_index==Some(j)||o.class_id==d.class_id&&iou(o.bbox,d.bbox)>=0.85){continue}
   out.frames[k].observations.push(Obs{id:ids[i],class_id:d.class_id,bbox:d.bbox,confidence:Some(d.confidence),detection_index:Some(j),state:"witness_measurement",evidence:"detector"});audit.recovered+=1;
  }
  out.frames[k].observations.sort_by_key(|o|o.id);
 }
 // Primary already includes the T08 cost if it is the spatial panel.
 audit.ms=elapsed(start);out.audit=combine(&primary.audit,&audit);out
}
/// R4: reference tracklet dominance on the shared-measurement graph.
/// A reciprocal 1:1 component may extend a primary track only when it
/// contains every measured point of that track. No primary point removed.
/// Separate persistent reference-only tracks require clean repeated evidence.
fn partition_panel(q:&m::Request,primary:&Profile,reference:&Profile)->Profile{
 let start=Instant::now();let mut out=primary.clone();let mut audit=Audit::default();
 let ps=segments(&primary.frames);let rs=segments(&reference.frames);
 let mut p_by_det=BTreeMap::new();let mut p_points=BTreeMap::<u64,BTreeSet<(usize,usize)>>::new();
 for p in &ps{for(t,o)in &p.points{if let Some(j)=o.detection_index{p_by_det.insert((*t,j),p.id);p_points.entry(p.id).or_default().insert((*t,j));}}}
 let mut r_to_p=BTreeMap::<u64,BTreeSet<u64>>::new();let mut p_to_r=BTreeMap::<u64,BTreeSet<u64>>::new();
 for r in &rs{for(t,o)in &r.points{if let Some(id)=o.detection_index.and_then(|j|p_by_det.get(&(*t,j)).copied()){r_to_p.entry(r.id).or_default().insert(id);p_to_r.entry(id).or_default().insert(r.id);}}}
 let mut next=ps.iter().map(|s|s.id).max().unwrap_or(0)+1;
 for r in &rs{
  audit.pairs+=1;
  let r_points:BTreeSet<_>=r.points.iter().filter_map(|(t,o)|o.detection_index.map(|j|(*t,j))).collect();
  let empty=BTreeSet::new();let links=r_to_p.get(&r.id).unwrap_or(&empty);
  if links.is_empty(){
   // No shared observation: do not create an isolated or duplicate track.
   if r.points.len()<3||r.points.iter().any(|(t,o)|o.confidence.unwrap_or(0.)<0.50||o.detection_index.is_none_or(|j|!clean(q,&out.frames,*t,j)))||r.points.windows(2).any(|z|!contiguous(q,z[0].0,z[1].0)||z[1].0-z[0].0>2||iou(shift(z[0].1.bbox,camera(q,z[0].0,z[1].0)),z[1].1.bbox)<0.50){audit.gated+=1;continue}
   for(t,o)in &r.points{let mut v=o.clone();v.id=next;v.state="partition_new_measurement";out.frames[*t].observations.push(v);audit.recovered+=1;}
   next+=1;audit.chains+=1;continue
  }
  if links.len()!=1{audit.ambiguous+=1;continue}
  let id=*links.iter().next().unwrap();
  let Some(p)=p_points.get(&id)else{continue};
  if p_to_r.get(&id).is_none_or(|x|x.len()!=1)||p.len()<2||!p.is_subset(&r_points){audit.ambiguous+=1;continue}
  // Extension of an unchanged partition: preserve every primary observation.
  let missing:Vec<_>=r.points.iter().filter(|(t,o)|o.detection_index.is_some_and(|j|!p.contains(&(*t,j)))).collect();
  if missing.is_empty(){continue}
  let shared:Vec<_>=r.points.iter().filter(|(t,o)|o.detection_index.is_some_and(|j|p.contains(&(*t,j)))).collect();
  for (t,o) in missing{
   let Some(j)=o.detection_index else{continue};
   if q.frames[*t].flow_supported||q.frames[*t].cut||out.frames[*t].observations.iter().any(|v|v.id==id||v.detection_index==Some(j)||v.class_id==o.class_id&&iou(v.bbox,o.bbox)>=0.95){audit.gated+=1;continue}
   // Shared track identity is a graph certificate, not a correctness oracle.
   // Require a nearby continuous observed anchor, even for long tracks.
   let support=shared.iter().any(|(k,a)|k.abs_diff(*t)<=12&&if *k<*t{contiguous(q,*k,*t)}else{contiguous(q,*t,*k)}&&app(&q.frames[*k].detections[a.detection_index.unwrap()],&q.frames[*t].detections[j]).is_none_or(|v|v>=0.65));
   if !support{audit.gated+=1;continue}
   let mut v=o.clone();v.id=id;v.state="partition_extension_measurement";out.frames[*t].observations.push(v);audit.recovered+=1;
  }
 }
 for r in &mut out.frames{r.observations.sort_by_key(|o|o.id);}
 audit.ms=elapsed(start);out.audit=combine(&primary.audit,&audit);out
}
pub fn run_editor_association_audit(q:&m::Request)->Result<Report,String>{
 let mut r=run_t13(q)?;
 let p=consensus_holes(q,&r.profiles["history"],&r.profiles["t08"]);verify(q,&p)?;
 r.profiles.insert("history_consensus",p);
 let candidate=spatial_panel(q,&r.profiles["history"],&r.profiles["t08"]);verify(q,&candidate)?;
 let witness=witness_panel(q,&candidate,&r.profiles["t08"]);verify(q,&witness)?;
 let partition=partition_panel(q,&witness,&r.profiles["t08"]);verify(q,&partition)?;
 r.profiles.insert("spatial_panel",candidate);r.profiles.insert("witness_panel",witness);r.profiles.insert("partition_panel",partition);Ok(r)
}
pub fn run_t13(q:&m::Request)->Result<Report,String>{
 let(base,baseline_ms)=baseline(q)?;
 let(coop,cm)=baseline_policy(q,m::Policy::Cooperate)?;
 let mut reference=anchored(q,&coop);reference.audit.ms+=cm;
 let mut profiles=BTreeMap::from([("baseline",Profile{frames:base,audit:Audit{ms:baseline_ms,..Audit::default()}}),("t08",reference)]);
 for (name,policy) in [("local",m::Policy::LocalSandwich),("dual_local",m::Policy::DualLocal),("history",m::Policy::HistoryLocal),("conflict",m::Policy::ConflictLocal)]{
 let t=Instant::now();let r=m::run_policy(q,policy)?;let ms=elapsed(t);
 let b:Vec<_>=r.frames.iter().map(|f|Row{frame:f.frame,observations:f.observations.iter().filter_map(|o|Some(Obs{id:o.id,class_id:o.class_id,bbox:o.bbox?,confidence:o.confidence,detection_index:o.detection_index,state:o.state,evidence:"detector"})).collect()}).collect();
 let mut a=anchored(q,&b);a.audit.ms+=ms;a.audit.certified_passes=r.frames.iter().map(|f|f.certified_passes).sum();a.audit.dual_certified=r.frames.iter().map(|f|f.dual_certified).sum();a.audit.dual_attempts=r.frames.iter().map(|f|f.dual_attempts).sum();a.audit.dual_rounds=r.frames.iter().map(|f|f.dual_rounds).sum();
 profiles.insert(name,a);
 }
 for p in profiles.values(){verify(q,p)?;}
 if serde_json::to_value(&profiles["local"].frames).map_err(|e|e.to_string())?!=serde_json::to_value(&profiles["dual_local"].frames).map_err(|e|e.to_string())?{return Err("dual solver changed local measured output".into())}
 Ok(Report{source_sha256:q.source_sha256.clone(),profiles,baseline_ms,applied:false,scope:"T13 bounded dual certificates and history/conflict ablations; exact Local frame parity required"})
}
pub fn run_t12(q:&m::Request)->Result<Report,String>{
 let(base,baseline_ms)=baseline(q)?;
 let(coop,cm)=baseline_policy(q,m::Policy::Cooperate)?;
 let mut reference=anchored(q,&coop);reference.audit.ms+=cm;
 let mut profiles=BTreeMap::from([("baseline",Profile{frames:base,audit:Audit{ms:baseline_ms,..Audit::default()}}),("t08",reference)]);
 for (name,policy) in [("conservative",m::Policy::Conservative),("temporal",m::Policy::TemporalSandwich),("local",m::Policy::LocalSandwich),("global",m::Policy::GlobalSandwich)]{
 let(b,ms,certificates)=baseline_policy_stats(q,policy)?;let mut a=anchored(q,&b);a.audit.ms+=ms;a.audit.certified_passes=certificates;profiles.insert(name,a);
 }
 for p in profiles.values(){verify(q,p)?;}
 Ok(Report{source_sha256:q.source_sha256.clone(),profiles,baseline_ms,applied:false,scope:"T12 fixed history and ambiguity policies, exact row lower-bound shortcut; no promotion"})
}
pub fn run_t11(q:&m::Request)->Result<Report,String>{
 let(base,baseline_ms)=baseline(q)?;
 let(coop,cm)=baseline_policy(q,m::Policy::Cooperate)?;
 let mut reference=anchored(q,&coop);reference.audit.ms+=cm;
 let mut profiles=BTreeMap::from([("baseline",Profile{frames:base,audit:Audit{ms:baseline_ms,..Audit::default()}}),("t08",reference)]);
 for (name,policy) in [("active_first",m::Policy::ActiveFirst),("age_weighted",m::Policy::AgeWeighted),("conservative",m::Policy::Conservative)]{
 let(b,ms)=baseline_policy(q,policy)?;let mut a=anchored(q,&b);a.audit.ms+=ms;profiles.insert(name,a);
 }
 for p in profiles.values(){verify(q,p)?;}
 Ok(Report{source_sha256:q.source_sha256.clone(),profiles,baseline_ms,applied:false,scope:"T11 fixed lifecycle and ambiguity ablation; T08 reference retained"})
}
pub fn run_t10(q:&m::Request)->Result<Report,String>{
 let(base,baseline_ms)=baseline(q)?;
 let(coop,cm)=baseline_policy(q,m::Policy::Cooperate)?;
 let(protected,pm)=baseline_policy(q,m::Policy::Protected)?;
 let(direction,dm)=baseline_policy(q,m::Policy::Direction)?;
 let mut a=anchored(q,&direction);a.audit.ms+=dm;
 let profiles=BTreeMap::from([("baseline",Profile{frames:base,audit:Audit{ms:baseline_ms,..Audit::default()}}),("cooperative",Profile{frames:coop,audit:Audit{ms:cm,..Audit::default()}}),("protected",Profile{frames:protected,audit:Audit{ms:pm,..Audit::default()}}),("direction",Profile{frames:direction,audit:Audit{ms:dm,..Audit::default()}}),("anchored",a)]);
 for p in profiles.values(){verify(q,p)?;}
 Ok(Report{source_sha256:q.source_sha256.clone(),profiles,baseline_ms,applied:false,scope:"T10 fixed association ablation; no promotion"})
}
pub fn run_t08(q:&m::Request)->Result<Report,String>{
 let(base,baseline_ms)=baseline(q)?;
 let(capacity,cap_ms)=baseline_policy(q,m::Policy::Capacity)?;
 let(cooperative,coop_ms)=baseline_policy(q,m::Policy::Cooperate)?;
 let mut anchor=anchored(q,&cooperative);
 let mut estimates=interpolate(q,&anchor.frames);
 estimates.audit=combine(&anchor.audit,&estimates.audit);estimates.audit.ms+=coop_ms;
 anchor.audit.ms+=coop_ms;
 let profiles=BTreeMap::from([("baseline",Profile{frames:base,audit:Audit{ms:baseline_ms,..Audit::default()}}),("capacity",Profile{frames:capacity,audit:Audit{ms:cap_ms,..Audit::default()}}),("cooperative",Profile{frames:cooperative,audit:Audit{ms:coop_ms,..Audit::default()}}),("anchored",anchor),("estimated",estimates)]);
 for p in profiles.values(){verify(q,p)?;}
 Ok(Report{source_sha256:q.source_sha256.clone(),profiles,baseline_ms,applied:false,scope:"T08 capacity, track-centric assignment, endpoint-anchored measurement recovery and explicit estimates; profile audit ms includes own online pass"})
}
/// Production candidate route: compute only explicitly requested shelves.

/// R5 executes only the two required association policies. The full audit
/// remains independent; its measured partition output is the parity oracle.
fn run_partition_selected(q:&m::Request)->Result<Report,String>{
 let start=Instant::now();
 let (base,ms)=baseline_policy(q,m::Policy::HistoryLocal)?;
 let mut primary=anchored(q,&base);primary.audit.ms+=ms;
 let (base,ms)=baseline_policy(q,m::Policy::Cooperate)?;
 let mut reference=anchored(q,&base);reference.audit.ms+=ms;
 verify(q,&primary)?;verify(q,&reference)?;
 let spatial=spatial_panel(q,&primary,&reference);
 let witness=witness_panel(q,&spatial,&reference);
 let mut partition=partition_panel(q,&witness,&reference);
 verify(q,&partition)?;partition.audit.ms=elapsed(start);
 Ok(Report{source_sha256:q.source_sha256.clone(),profiles:BTreeMap::from([("partition_panel",partition)]),baseline_ms:0.,applied:false,scope:"R5 selected R4 partition; two association policies only; no automatic promotion"})
}
/// R6: bounded two-policy execution. Same R4 reconciliation, with an exact
/// no-additions shortcut when reference measurements are already covered.
fn reference_covered(primary:&Profile,reference:&Profile)->bool{
 primary.frames.len()==reference.frames.len()&&primary.frames.iter().zip(&reference.frames).all(|(a,b)|{
  if a.frame!=b.frame{return false}
  // The normal request budget is 32 detections. Preserve behavior even
  // for a wider hypothetical profile instead of silently truncating.
  let mask=a.observations.iter().filter_map(|v|v.detection_index).filter(|&j|j<64).fold(0u64,|bits,j|bits|(1u64<<j));
  b.observations.iter().all(|o|o.detection_index.is_some_and(|j|if j<64{mask&(1u64<<j)!=0}else{a.observations.iter().any(|v|v.detection_index==Some(j))}))
 })
}
fn prepared(q:&m::Request,policy:m::Policy)->Result<Profile,String>{
 let (base,ms)=baseline_policy(q,policy)?;let mut p=anchored(q,&base);p.audit.ms+=ms;verify(q,&p)?;Ok(p)
}
fn run_partition_parallel(q:&m::Request)->Result<Report,String>{
 let start=Instant::now();
 let (primary,reference)=if std::thread::available_parallelism().map(|n|n.get()).unwrap_or(1)>=2{
  std::thread::scope(|scope|->Result<(Profile,Profile),String>{
   let worker=scope.spawn(||prepared(q,m::Policy::Cooperate));
   let primary=prepared(q,m::Policy::HistoryLocal);
   let reference=worker.join().map_err(|_|"reference association worker panicked".to_string())?;
   Ok((primary?,reference?))
  })?
 }else{(prepared(q,m::Policy::HistoryLocal)?,prepared(q,m::Policy::Cooperate)?)};
 // All R4 panels only append reference measurements; if none is missing,
 // the exact observed frames are already final. Audit work counters differ.
 let (mut partition,checks,skipped)=if reference_covered(&primary,&reference){(primary,1,3)}else{
  let spatial=spatial_panel(q,&primary,&reference);
  if reference_covered(&spatial,&reference){(spatial,2,2)}else{
   let witness=witness_panel(q,&spatial,&reference);
   if reference_covered(&witness,&reference){(witness,3,1)}else{(partition_panel(q,&witness,&reference),3,0)}
  }
 };
 partition.audit.skipped_panels+=skipped;partition.audit.coverage_checks+=checks;
 verify(q,&partition)?;partition.audit.ms=elapsed(start);
 Ok(Report{source_sha256:q.source_sha256.clone(),profiles:BTreeMap::from([("partition_panel",partition)]),baseline_ms:0.,applied:false,scope:"R8 bounded parallel partition; exact stage-by-stage coverage exits; no automatic promotion"})
}
pub fn run_selected(q:&m::Request,mode:&str)->Result<Report,String>{
 if mode=="partition_parallel"{return run_partition_parallel(q)}
 if mode=="partition_panel"{return run_partition_selected(q)}
 if mode=="history"||mode=="t08"{
 let policy=if mode=="history"{m::Policy::HistoryLocal}else{m::Policy::Cooperate};
 let(base,ms)=baseline_policy(q,policy)?;let mut p=anchored(q,&base);p.audit.ms+=ms;verify(q,&p)?;
 let key=if mode=="history"{"history"}else{"t08"};
 return Ok(Report{source_sha256:q.source_sha256.clone(),profiles:BTreeMap::from([(key,p)]),baseline_ms:ms,applied:false,scope:"explicit single association profile; no automatic promotion"})
 }
 let(base,baseline_ms)=baseline(q)?;
 let (key,p)=match mode{
 "baseline"=>("baseline",Profile{frames:base,audit:Audit::default()}),
 "coverage"=>("coverage",recover(q,&base)),
 "identity"=>("identity",link(q,&base)),
 "combined"|"estimated"=>{let coverage=recover(q,&base);let mut combined=link(q,&coverage.frames);combined.audit=combine(&coverage.audit,&combined.audit);if mode=="estimated"{let mut est=interpolate(q,&combined.frames);est.audit=combine(&combined.audit,&est.audit);("estimated",est)}else{("combined",combined)}},
 _=>return Err("unknown tracking profile".into())};verify(q,&p)?;
 Ok(Report{source_sha256:q.source_sha256.clone(),profiles:BTreeMap::from([(key,p)]),baseline_ms,applied:false,scope:"explicit offline SANDWICH profile; estimates optional and labelled"})
}
pub fn run(q:&m::Request)->Result<Report,String>{
 let(base,baseline_ms)=baseline(q)?;
 let coverage=recover(q,&base);let identity=link(q,&base);let mut combined=link(q,&coverage.frames);combined.audit=combine(&coverage.audit,&combined.audit);
 let mut estimates=interpolate(q,&combined.frames);estimates.audit=combine(&combined.audit,&estimates.audit);
 let profiles=BTreeMap::from([("baseline",Profile{frames:base,audit:Audit::default()}),("coverage",coverage),("identity",identity),("combined",combined),("estimated",estimates)]);
 for p in profiles.values(){verify(q,p)?;}
 Ok(Report{source_sha256:q.source_sha256.clone(),profiles,baseline_ms,applied:false,scope:"offline SANDWICH ablation, measured coverage and identity separately; estimates explicit and optional"})
}
#[cfg(test)]mod tests{use super::*;
fn d(x:f64,c:f64)->m::Detection{m::Detection{bbox:[x,0.2,0.2,0.3],class_id:0,confidence:c,appearance:None,regions:None}}
fn req(ds:Vec<Vec<m::Detection>>)->m::Request{m::Request{source_sha256:"a".repeat(64),frames:ds.into_iter().enumerate().map(|(i,detections)|m::Frame{frame:i as u64,detections,camera_shift:None,cut:false,flow_supported:false}).collect(),geometry_only:false,directional:true,multidirectional:true,adaptive_motion:false}}
#[test]fn weak_chain_not_single(){let q=req(vec![vec![d(0.1,0.2),d(0.7,0.2)],vec![d(0.11,0.2)],vec![d(0.12,0.2)]]);let r=run(&q).unwrap();assert_eq!(r.profiles["baseline"].frames[0].observations.len(),0);assert_eq!(r.profiles["coverage"].audit.recovered,3)}
#[test]fn cut_prevents_chain(){let mut q=req(vec![vec![d(0.1,0.2)],vec![d(0.11,0.2)],vec![d(0.12,0.2)]]);q.frames[1].cut=true;assert_eq!(run(&q).unwrap().profiles["coverage"].audit.recovered,0)}
#[test]fn gap_estimate_label(){let q=req(vec![vec![d(0.1,0.9)],vec![d(0.11,0.9)],vec![],vec![d(0.13,0.9)]]);let r=run(&q).unwrap();let o=&r.profiles["estimated"].frames[2].observations[0];assert_eq!(o.evidence,"offline_estimate");assert!(o.detection_index.is_none()&&o.confidence.is_none());assert!(r.profiles["combined"].frames[2].observations.is_empty())}
#[test]fn linking_preserves_box(){let q=req((0..5).map(|i|vec![d(0.1+i as f64*0.01,0.9)]).collect());let base:Vec<_>=q.frames.iter().enumerate().map(|(i,f)|Row{frame:f.frame,observations:vec![Obs{id:if i<2{1}else{2},class_id:0,bbox:f.detections[0].bbox,confidence:Some(0.9),detection_index:Some(0),state:"tracked",evidence:"detector"}]}).collect();let r=link(&q,&base);assert_eq!(r.audit.linked,1);assert!(r.frames.iter().all(|v|v.observations[0].id==1));}
#[test]fn selected_matches_ablation(){let q=req(vec![vec![d(0.1,0.2)],vec![d(0.11,0.2)],vec![d(0.12,0.2)]]);let a=run(&q).unwrap();for k in ["baseline","coverage","identity","combined","estimated"]{let b=run_selected(&q,k).unwrap();assert_eq!(b.profiles.len(),1);assert_eq!(serde_json::to_value(&a.profiles[k].frames).unwrap(),serde_json::to_value(&b.profiles[k].frames).unwrap())}}
#[test]fn spatial_panel_bridges_two_frame_disagreement(){
 let q=req((0..4).map(|i|vec![d(0.1+i as f64*0.01,0.9)]).collect());
 let rows:Vec<_>=q.frames.iter().enumerate().map(|(i,f)|Row{frame:i as u64,observations:vec![Obs{id:7,class_id:0,bbox:f.detections[0].bbox,confidence:Some(0.9),detection_index:Some(0),state:"tracked",evidence:"detector"}]}).collect();
 let reference=Profile{frames:rows.clone(),audit:Audit::default()};
 let mut primary=Profile{frames:rows,audit:Audit::default()};
 primary.frames[1].observations.clear();primary.frames[2].observations.clear();
 let p=spatial_panel(&q,&primary,&reference);verify(&q,&p).unwrap();
 assert_eq!(p.audit.recovered,2);assert!(p.frames.iter().all(|f|f.observations[0].id==7));
 let mut cut=req((0..4).map(|i|vec![d(0.1+i as f64*0.01,0.9)]).collect());cut.frames[2].cut=true;assert_eq!(spatial_panel(&cut,&primary,&reference).audit.recovered,0);
}
#[test]fn witness_panel_recovers_weak_entry_without_rewriting(){
 let q=req((0..5).map(|i|vec![d(0.1+i as f64*0.01,if i==0{0.3}else{0.9})]).collect());
 let rows:Vec<_>=q.frames.iter().enumerate().map(|(i,f)|Row{frame:i as u64,observations:vec![Obs{id:7,class_id:0,bbox:f.detections[0].bbox,confidence:Some(f.detections[0].confidence),detection_index:Some(0),state:"tracked",evidence:"detector"}]}).collect();
 let reference=Profile{frames:rows.clone(),audit:Audit::default()};
 let mut primary=Profile{frames:rows,audit:Audit::default()};primary.frames[0].observations.clear();
 let p=witness_panel(&q,&primary,&reference);verify(&q,&p).unwrap();assert_eq!(p.audit.recovered,1);assert_eq!(p.frames[0].observations[0].id,7);
 let mut bad=req((0..5).map(|i|vec![d(0.1+i as f64*0.01,0.9)]).collect());bad.frames[1].cut=true;
 assert_eq!(witness_panel(&bad,&primary,&reference).audit.recovered,0);
}
#[test]fn partition_extends_reciprocal_track_and_keeps_primary(){
 let q=req((0..5).map(|i|vec![d(0.1+i as f64*0.01,0.9)]).collect());
 let rows:Vec<_>=q.frames.iter().map(|f|Row{frame:f.frame,observations:vec![Obs{id:9,class_id:0,bbox:f.detections[0].bbox,confidence:Some(0.9),detection_index:Some(0),state:"tracked",evidence:"detector"}]}).collect();
 let reference=Profile{frames:rows.clone(),audit:Audit::default()};
 let mut primary=Profile{frames:rows,audit:Audit::default()};primary.frames[2].observations.clear();
 for row in &mut primary.frames{for o in &mut row.observations{o.id=2;}}
 let p=partition_panel(&q,&primary,&reference);verify(&q,&p).unwrap();assert_eq!(p.audit.recovered,1);assert!(p.frames.iter().all(|r|r.observations[0].id==2));
 let mut split=reference.clone();split.frames[4].observations[0].id=10;
 assert_eq!(partition_panel(&q,&primary,&split).audit.recovered,0);
}
#[test]fn partition_selected_exact_frame_parity(){
 let mut q=req((0..16).map(|i|vec![d(0.1+i as f64*0.01,if i==3{0.3}else{0.9}),d(0.6-i as f64*0.005,0.9)]).collect());
 q.frames[8].cut=true;
 let a=run_editor_association_audit(&q).unwrap();let b=run_selected(&q,"partition_panel").unwrap();
 assert_eq!(b.profiles.len(),1);
 assert_eq!(serde_json::to_value(&a.profiles["partition_panel"].frames).unwrap(),serde_json::to_value(&b.profiles["partition_panel"].frames).unwrap());
}
#[test]fn parallel_partition_matches_serial(){
 let mut q=req((0..24).map(|i|vec![d(0.1+i as f64*0.001,0.9),d(0.6,0.9)]).collect());
 q.frames[10].detections.pop();q.frames[16].cut=true;
 let a=run_selected(&q,"partition_panel").unwrap();let b=run_selected(&q,"partition_parallel").unwrap();
 assert_eq!(serde_json::to_value(&a.profiles["partition_panel"].frames).unwrap(),serde_json::to_value(&b.profiles["partition_panel"].frames).unwrap());
 let p=&a.profiles["partition_panel"];assert!(reference_covered(p,p));
 let mut missing=p.clone();missing.frames[0].observations.clear();assert!(!reference_covered(&missing,p));
}
#[test]fn mutual_rejects_ties(){assert!(mutual(&[(0,0,0.8),(0,1,0.79)],1,2,0.08).0.is_empty())}
}
