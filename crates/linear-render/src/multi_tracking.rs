//! T01: independent bounded online association, no neural dependency.
//! Observation-centric velocity, two confidence shelves, one-to-one
//! assignment and protected appearance. No claim of full OC-SORT/ByteTrack.
use serde::{Deserialize,Serialize};
pub type Box4=[f64;4];
const BAD:f64=1e6;
const UNMATCHED:f64=0.90;
const MAX:usize=32;
#[derive(Clone,Debug,Deserialize,Serialize)]
pub struct Detection{pub bbox:Box4,pub class_id:u8,pub confidence:f64,#[serde(default)]pub appearance:Option<Vec<f64>>,#[serde(default)]pub regions:Option<Vec<Vec<f64>>>}
#[derive(Clone,Debug,Deserialize)]
pub struct Frame{pub frame:u64,pub detections:Vec<Detection>,#[serde(default)]pub camera_shift:Option<[f64;2]>,#[serde(default)]pub cut:bool,#[serde(default)]pub flow_supported:bool}
#[derive(Clone,Debug,Deserialize)]
pub struct Request{pub source_sha256:String,pub frames:Vec<Frame>,#[serde(default)]pub geometry_only:bool,#[serde(default)]pub directional:bool,#[serde(default)]pub multidirectional:bool,#[serde(default)]pub adaptive_motion:bool}
#[derive(Clone,Debug,Serialize)]
pub struct Observation{pub id:u64,pub class_id:u8,pub bbox:Option<Box4>,pub prediction:Option<Box4>,pub detection_index:Option<usize>,pub state:&'static str,pub confidence:Option<f64>,pub appearance_updated:bool,#[serde(skip_serializing_if="Option::is_none")]pub extent_estimate:Option<Box4>,#[serde(skip_serializing_if="Option::is_none")]pub visible_fraction:Option<f64>,#[serde(skip_serializing_if="Option::is_none")]pub occlusion_direction:Option<&'static str>}
#[derive(Clone,Debug,Default,Serialize)]
pub struct AssociationDepth{pub feasible_edges:usize,pub partial_evaluations:usize,pub components:usize,pub single_row_components:usize,pub component_certificates:usize,pub hungarian_components:usize,pub hungarian_cells:usize,pub max_component_rows:usize,pub max_component_cols:usize}
#[derive(Clone,Debug,Serialize)]
pub struct OutputFrame{pub frame:u64,pub observations:Vec<Observation>,pub edges_evaluated:usize,pub edges_pruned:usize,pub weak_matches:usize,pub ambiguous:usize,pub partial_matches:usize,pub flow_matches:usize,#[serde(skip_serializing_if="is_zero")]pub certified_passes:usize,#[serde(skip_serializing_if="is_zero")]pub dual_certified:usize,#[serde(skip_serializing_if="is_zero")]pub dual_attempts:usize,#[serde(skip_serializing_if="is_zero")]pub dual_rounds:usize,pub depth:AssociationDepth}
#[derive(Serialize)]
pub struct Report{pub source_sha256:String,pub frames:Vec<OutputFrame>,pub applied:bool,pub scope:&'static str}
#[derive(Clone)]
struct Track{id:u64,class_id:u8,b:Box4,v:[f64;2],last:u64,hits:u32,anchor:Option<Vec<f64>>,learned:Option<Vec<f64>>,hold:u8,partial:bool,regions:Option<Vec<Vec<f64>>>,last_detector:u64,motion:crate::temporal_motion::Motion}
fn valid(b:Box4)->bool{b.iter().all(|x|x.is_finite())&&b[0]>=0.&&b[1]>=0.&&b[2]>0.&&b[3]>0.&&b[0]+b[2]<=1.000001&&b[1]+b[3]<=1.000001}
fn center(b:Box4)->[f64;2]{[b[0]+b[2]/2.,b[1]+b[3]/2.]}
fn iou(a:Box4,b:Box4)->f64{let v=((a[0]+a[2]).min(b[0]+b[2])-a[0].max(b[0])).max(0.)*((a[1]+a[3]).min(b[1]+b[3])-a[1].max(b[1])).max(0.);v/(a[2]*a[3]+b[2]*b[3]-v).max(1e-12)}
fn shift(mut b:Box4,d:[f64;2])->Box4{b[0]+=d[0];b[1]+=d[1];b}
fn clipped(b:Box4)->Option<Box4>{let x=b[0].clamp(0.,1.);let y=b[1].clamp(0.,1.);let w=(b[0]+b[2]).clamp(0.,1.)-x;let h=(b[1]+b[3]).clamp(0.,1.)-y;if w>0.&&h>0.{Some([x,y,w,h])}else{None}}
fn sim(a:&[f64],b:&[f64])->f64{a.iter().zip(b).map(|(x,y)|x.min(*y)).sum::<f64>().clamp(0.,1.)}
fn predict(t:&Track,f:u64)->Box4{let dt=(f-t.last)as f64;shift(t.b,t.motion.displacement(t.v,dt))}
fn histogram_valid(a:&[f64])->bool{a.len()==64&&a.iter().all(|x|x.is_finite()&&*x>=0.)&&(a.iter().sum::<f64>()-1.).abs()<1e-5}
fn validate(d:&Detection)->bool{valid(d.bbox)&&d.class_id<80&&d.confidence.is_finite()&&(0. ..=1.).contains(&d.confidence)&&d.appearance.as_ref().is_none_or(|a|histogram_valid(a))&&d.regions.as_ref().is_none_or(|r|r.len()==4&&r.iter().all(|a|histogram_valid(a)))}
fn intersect(a:Box4,b:Box4)->Option<Box4>{let x=a[0].max(b[0]);let y=a[1].max(b[1]);let w=(a[0]+a[2]).min(b[0]+b[2])-x;let h=(a[1]+a[3]).min(b[1]+b[3])-y;if w>0.&&h>0.{Some([x,y,w,h])}else{None}}
fn area(b:Box4)->f64{b[2]*b[3]}
/// A partial observation must be contained in the predicted full extent;
/// a separate confident detection must explain the missing side. The
/// hypothesis never changes the reported measured box.
fn partial_extent(t:&Track,d:&Detection,f:u64,j:usize,ds:&[Detection],p:Box4)->Option<(Box4,f64,f64)>{
 if t.hits<2||t.class_id!=d.class_id||f-t.last>2{return None}
 if !valid(p){return None}let b=d.bbox;let ip=intersect(p,b)?;
 let visible=area(b)/area(p);if !(0.15..=0.75).contains(&visible)||area(ip)/area(b)<0.85{return None}
 let support=t.anchor.as_ref().zip(d.appearance.as_ref()).map(|(a,b)|sim(a,b))?;
 if support<0.60{return None}
 // Only a directional crop: one axis largely intact, one edge aligned.
 let x0=(b[0]-p[0]).abs()/p[2];let x1=(b[0]+b[2]-p[0]-p[2]).abs()/p[2];
 let y0=(b[1]-p[1]).abs()/p[3];let y1=(b[1]+b[3]-p[1]-p[3]).abs()/p[3];
 let axis=(x0.min(x1)<=0.18&&x0.max(x1)>=0.20&&y0.max(y1)<=0.20)||(y0.min(y1)<=0.18&&y0.max(y1)>=0.20&&x0.max(x1)<=0.20);
 if !axis{return None}
 let missing=area(p)-area(ip);
 let explain=ds.iter().enumerate().filter(|(k,o)|*k!=j&&o.confidence>=0.50).filter_map(|(_,o)|intersect(p,o.bbox)).map(|o|(area(o)-intersect(o,b).map_or(0.,area)).max(0.)/missing.max(1e-12)).fold(0.,f64::max);
 if explain<0.65{return None}
 Some((p,visible,0.20+0.20*(1.-support)+0.12*(1.-explain.min(1.))))
}
/// Exact union area of a bounded set of axis-aligned rectangles.
fn union_area(rs:&[Box4])->f64{
 let mut xs:Vec<f64>=rs.iter().flat_map(|r|[r[0],r[0]+r[2]]).collect();
 xs.sort_by(f64::total_cmp);xs.dedup();
 let mut total=0.;
 for a in xs.windows(2){let x=(a[0]+a[1])*0.5;
 let mut ys:Vec<(f64,f64)>=rs.iter().filter(|r|r[0]<=x&&x<r[0]+r[2]).map(|r|(r[1],r[1]+r[3])).collect();
 ys.sort_by(|a,b|a.0.total_cmp(&b.0));let mut len=0.;let mut last:Option<(f64,f64)>=None;
 for(y0,y1)in ys{if let Some((lo,hi))=last{if y0<=hi{last=Some((lo,hi.max(y1)))}else{len+=hi-lo;last=Some((y0,y1))}}else{last=Some((y0,y1))}}
 if let Some((lo,hi))=last{len+=hi-lo}total+=(a[1]-a[0])*len;
 }total
}
fn regional_support(t:&Track,d:&Detection,p:Box4)->Option<f64>{
 let global=t.anchor.as_ref().zip(d.appearance.as_ref()).map(|(a,b)|sim(a,b));
 let (Some(regions),Some(hist))=(&t.regions,&d.appearance)else{return global};
 let mut weights=[0.;4];let mut total=0.;
 for j in 0..4{let q=[p[0]+(j%2)as f64*p[2]/2.,p[1]+(j/2)as f64*p[3]/2.,p[2]/2.,p[3]/2.];
 let w=intersect(q,d.bbox).map_or(0.,area);total+=w;weights[j]=w}
 if total<=0.{return global}
 let mut expected=[0.;64];for(j,w)in weights.into_iter().enumerate(){for(k,v)in expected.iter_mut().enumerate(){*v+=regions[j][k]*w/total}}
 Some(global.unwrap_or(0.).max(sim(&expected,hist)))
}
fn direction(p:Box4,b:Box4)->&'static str{
 let dx=(center(b)[0]-center(p)[0])/p[2];let dy=(center(b)[1]-center(p)[1])/p[3];
 match (if dx>0.10{-1}else if dx< -0.10{1}else{0},if dy>0.10{-1}else if dy< -0.10{1}else{0}){
 (-1,-1)=>"upper_left",(1,-1)=>"upper_right",(-1,1)=>"lower_left",(1,1)=>"lower_right",(-1,0)=>"left",(1,0)=>"right",(0,-1)=>"top",(0,1)=>"bottom",_=>"central"}
}
fn multi_extent(t:&Track,d:&Detection,f:u64,j:usize,ds:&[Detection],p:Box4)->Option<(Box4,f64,f64)>{
 if let Some(h)=partial_extent(t,d,f,j,ds,p){return Some(h)}
 if t.hits<2||t.class_id!=d.class_id||f-t.last>2{return None}
 if !valid(p){return None}let b=d.bbox;let ip=intersect(p,b)?;
 let visible=area(b)/area(p);if !(0.12..=0.75).contains(&visible)||area(ip)/area(b)<0.85{return None}
 let support=regional_support(t,d,p)?;if support<0.65{return None}
 let x0=(b[0]-p[0]).abs()/p[2];let x1=(b[0]+b[2]-p[0]-p[2]).abs()/p[2];
 let y0=(b[1]-p[1]).abs()/p[3];let y1=(b[1]+b[3]-p[1]-p[3]).abs()/p[3];
 // Visible corner, or one side intact. Require alignment to a predicted edge.
 let aligned=x0.min(x1)<=0.18&&y0.min(y1)<=0.18&&(x0.max(x1)>=0.20||y0.max(y1)>=0.20);
 if !aligned{return None}
 let covers:Vec<Box4>=ds.iter().enumerate().filter(|(k,o)|*k!=j&&o.confidence>=0.50).filter_map(|(_,o)|intersect(p,o.bbox)).collect();
 let visible_covers:Vec<Box4>=covers.iter().filter_map(|&o|intersect(o,b)).collect();
 let explain=(union_area(&covers)-union_area(&visible_covers)).max(0.)/(area(p)-area(ip)).max(1e-12);
 if explain<0.65{return None}Some((p,visible,0.20+0.20*(1.-support)+0.12*(1.-explain.min(1.))))
}
fn cost(t:&Track,d:&Detection,f:u64,weak:bool,geometry:bool,p:Box4)->f64{
 if t.class_id!=d.class_id{return BAD}
 let a=center(p);let b=center(d.bbox);let dt=(f-t.last)as f64;
 let radius=(p[2].hypot(p[3])*(0.7+0.25*dt.min(8.))).max(0.025);
 let dist=(a[0]-b[0]).hypot(a[1]-b[1])/radius;
 let area=(d.bbox[2]*d.bbox[3]/(p[2]*p[3])).ln().abs();
 if dist>1.||area>1.2{return BAD}
 let overlap=iou(p,d.bbox);
 let appearance=if geometry{None}else{t.anchor.as_ref().zip(d.appearance.as_ref()).map(|(a,b)|{let anchor=sim(a,b);0.7*anchor+0.3*t.learned.as_ref().map_or_else(||anchor,|l|sim(l,b))})};
 if appearance.is_some_and(|s|s<0.35){return BAD}
 if weak&&(t.hits<2||overlap<0.1&&appearance.unwrap_or(0.)<0.8){return BAD}
 let v=if let Some(s)=appearance{0.38*(1.-overlap)+0.28*dist+0.30*(1.-s)+0.04*area}else{0.62*(1.-overlap)+0.32*dist+0.06*area};
 if v>=UNMATCHED{BAD}else{v}
}
/// Rectangular Hungarian minimization, rows <= columns, dummy unassigned
/// columns supplied by caller. O(n^2 m). Deterministic stable tie order.
pub(crate) fn assign(a:&[Vec<f64>])->Vec<usize>{
 let n=a.len();if n==0{return vec![]}let m=a[0].len();
 let(mut u,mut v,mut p,mut way)=(vec![0.;n+1],vec![0.;m+1],vec![0usize;m+1],vec![0usize;m+1]);
 let mut minv=vec![f64::INFINITY;m+1];let mut used=vec![false;m+1];
 for i in 1..=n{p[0]=i;let mut j0=0;minv.fill(f64::INFINITY);used.fill(false);
 loop{used[j0]=true;let i0=p[j0];let mut delta=f64::INFINITY;let mut j1=0;
 for j in 1..=m{if !used[j]{let cur=a[i0-1][j-1]-u[i0]-v[j];if cur<minv[j]{minv[j]=cur;way[j]=j0}if minv[j]<delta{delta=minv[j];j1=j}}}
 for j in 0..=m{if used[j]{u[p[j]]+=delta;v[j]-=delta}else{minv[j]-=delta}}
 j0=j1;if p[j0]==0{break}}
 loop{let j1=way[j0];p[j0]=p[j1];j0=j1;if j0==0{break}}
 }
 let mut out=vec![m;n];for j in 1..=m{if p[j]>0{out[p[j]-1]=j-1}}out
}
/// Connected components of feasible associations are independent because
/// all unmatched columns have identical cost. Solve each component once.
/// Exact objective, tie ordering may differ from dense Hungarian.
/// Exact lower-bound certificate: the sum of row minima is attainable
/// if all unique real minima have distinct columns. Unmatched is private.
fn is_zero(n:&usize)->bool{*n==0}
fn certified_rows(a:&[Vec<f64>],m:usize)->Option<Vec<usize>>{
 let mut used=vec![false;m];let mut out=Vec::with_capacity(a.len());
 for row in a{let mut best=UNMATCHED;let mut j=m;let mut tied=false;
 for(k,&v)in row[..m].iter().enumerate(){if v<best{best=v;j=k;tied=false}else if v==best&&j<m{tied=true}}
 if tied{return None}if j<m{if used[j]{return None}used[j]=true;}out.push(j);
 }Some(out)
}
fn sparse_assign(a:&[Vec<f64>],m:usize,depth:&mut AssociationDepth)->Vec<usize>{
 let n=a.len();let mut out=vec![m;n];let mut seen=vec![false;n];let mut seen_col=vec![false;m];
 let mut adj=vec![vec![];m];let mut by_row=vec![vec![];n];
 for i in 0..n{for j in 0..m{if a[i][j]<UNMATCHED{adj[j].push(i);by_row[i].push(j)}}}
 for i in 0..n{if seen[i]||by_row[i].is_empty(){continue}
 let mut rs=vec![i];let mut cs=vec![];seen[i]=true;let mut k=0;
 while k<rs.len(){for &j in &by_row[rs[k]]{if seen_col[j]{continue}seen_col[j]=true;cs.push(j);for &r in &adj[j]{if !seen[r]{seen[r]=true;rs.push(r)}}}k+=1}
 rs.sort_unstable();cs.sort_unstable();depth.components+=1;depth.max_component_rows=depth.max_component_rows.max(rs.len());depth.max_component_cols=depth.max_component_cols.max(cs.len());
 if rs.len()==1{depth.single_row_components+=1;let r=rs[0];out[r]=*cs.iter().min_by(|&&x,&&y|a[r][x].total_cmp(&a[r][y]).then(x.cmp(&y))).unwrap();continue}
 let local:Vec<_>=rs.iter().map(|&r|{let mut v:Vec<_>=cs.iter().map(|&c|a[r][c]).collect();v.resize(cs.len()+rs.len(),UNMATCHED);v}).collect();
 let solution=if let Some(v)=certified_rows(&local,cs.len()){depth.component_certificates+=1;v}else{depth.hungarian_components+=1;depth.hungarian_cells+=rs.len()*(cs.len()+rs.len());assign(&local)};
 for (r,c) in solution.into_iter().enumerate(){if c<cs.len()&&local[r][c]<UNMATCHED{out[rs[r]]=cs[c]}}
 }out
}
#[cfg(test)]
fn sparse_assign_legacy(a:&[Vec<f64>],m:usize)->Vec<usize>{
 let n=a.len();let mut out=vec![m;n];let mut seen=vec![false;n];let mut seen_col=vec![false;m];
 let mut adj=vec![vec![];m];let mut by_row=vec![vec![];n];
 for i in 0..n{for j in 0..m{if a[i][j]<UNMATCHED{adj[j].push(i);by_row[i].push(j)}}}
 for i in 0..n{if seen[i]||by_row[i].is_empty(){continue}
 let mut rs=vec![i];let mut cs=vec![];seen[i]=true;let mut k=0;
 while k<rs.len(){for &j in &by_row[rs[k]]{if seen_col[j]{continue}seen_col[j]=true;cs.push(j);for &r in &adj[j]{if !seen[r]{seen[r]=true;rs.push(r)}}}k+=1}
 rs.sort_unstable();cs.sort_unstable();
 if rs.len()==1{let r=rs[0];out[r]=*cs.iter().min_by(|&&x,&&y|a[r][x].total_cmp(&a[r][y]).then(x.cmp(&y))).unwrap();continue}
 let local:Vec<_>=rs.iter().map(|&r|{let mut v:Vec<_>=cs.iter().map(|&c|a[r][c]).collect();v.resize(cs.len()+rs.len(),UNMATCHED);v}).collect();
 for (r,c) in assign(&local).into_iter().enumerate(){if c<cs.len()&&local[r][c]<UNMATCHED{out[rs[r]]=cs[c]}}
 }out
}
fn observe(t:&mut Track,d:&Detection,f:u64,j:usize,weak:bool,geometry:bool,overlap_risk:bool)->Observation{
 let old=center(t.b);let new=center(d.bbox);let gap=f-t.last;
 let measured=[(new[0]-old[0])/gap as f64,(new[1]-old[1])/gap as f64];
 // Re-estimate velocity from the last actual observation after a gap,
 // rather than treating predicted occluded frames as measurements.
 t.v=if gap>1||t.hits==1{measured}else{[0.35*t.v[0]+0.65*measured[0],0.35*t.v[1]+0.65*measured[1]]};
 let was_partial=t.partial;t.motion.observe(measured,gap,!weak&&!overlap_risk&&!was_partial&&d.confidence>=0.75);t.partial=false;t.b=d.bbox;t.last=f;t.last_detector=f;t.hits+=1;
 let mut updated=false;
 if weak||gap>1||overlap_risk||was_partial{t.hold=2}else if t.hold>0{t.hold-=1}else if !geometry&&d.confidence>=0.75{
 if let(Some(a),Some(x),Some(l))=(&t.anchor,&d.appearance,&mut t.learned){if sim(a,x)>=0.85{for(i,v)in l.iter_mut().enumerate(){*v=0.95**v+0.05*x[i]}updated=true}}
 }
 Observation{id:t.id,class_id:t.class_id,bbox:Some(d.bbox),prediction:None,detection_index:Some(j),state:if gap>1{"recovered"}else if weak{"weak_observed"}else{"tracked"},confidence:Some(d.confidence),appearance_updated:updated,extent_estimate:None,visible_fraction:None,occlusion_direction:None}
}
fn observe_partial(t:&mut Track,d:&Detection,f:u64,j:usize,p:Box4,visible:f64)->Observation{
 // Preserve latent extent and motion; no appearance or scale learning
 // from a cropped observation. Full extent is explicitly an estimate.
 t.motion.freeze();t.b=p;t.last=f;t.last_detector=f;t.hits=t.hits.saturating_add(1);t.hold=2;t.partial=true;
 Observation{id:t.id,class_id:t.class_id,bbox:Some(d.bbox),prediction:None,detection_index:Some(j),state:"partial_observed",confidence:Some(d.confidence),appearance_updated:false,extent_estimate:Some(p),visible_fraction:Some(visible),occlusion_direction:Some(direction(p,d.bbox))}
}
fn observe_flow(t:&mut Track,d:&Detection,f:u64)->Observation{
 // Only a bounded visual-motion estimate. Never create a detector observation
 // or update appearance, nor extend lifetime since the last detector.
 let old=center(t.b);let new=center(d.bbox);let dt=(f-t.last)as f64;
 t.motion.freeze();t.v=[0.5*t.v[0]+0.5*(new[0]-old[0])/dt,0.5*t.v[1]+0.5*(new[1]-old[1])/dt];t.b=d.bbox;t.last=f;t.hold=2;
 Observation{id:t.id,class_id:t.class_id,bbox:None,prediction:Some(d.bbox),detection_index:None,state:"flow_supported",confidence:None,appearance_updated:false,extent_estimate:None,visible_fraction:None,occlusion_direction:None}
}
/// Experimental track-centric policies. Historical run remains unchanged.
#[derive(Clone,Copy,PartialEq,Eq)]pub enum Policy{Baseline,Capacity,Cooperate,Protected,Direction,ActiveFirst,AgeWeighted,Conservative,TemporalSandwich,LocalSandwich,GlobalSandwich,DualLocal,HistoryLocal,ConflictLocal}
pub(crate) fn validate_request(req:&Request)->Result<(),String>{
 if req.source_sha256.len()!=64||!req.source_sha256.bytes().all(|c|c.is_ascii_hexdigit())||req.frames.is_empty()||req.frames.len()>600{return Err("source/frame budget".into())}
 let mut previous=None;
 for f in &req.frames{
 if f.detections.len()>MAX||f.detections.iter().any(|d|!validate(d))||previous.is_some_and(|p|f.frame<=p){return Err("invalid frame/detection".into())}
 if f.camera_shift.is_some_and(|s|s.iter().any(|v|!v.is_finite()||v.abs()>0.25)){return Err("camera shift budget".into())}
 if f.flow_supported&&(f.cut||previous.is_none_or(|p|f.frame-p!=1)){return Err("flow requires adjacent non-cut frame".into())}
 previous=Some(f.frame);
 }
 Ok(())
}
pub fn run(req:&Request)->Result<Report,String>{run_policy(req,Policy::Baseline)}
pub fn run_policy(req:&Request,policy:Policy)->Result<Report,String>{
 let sandwich=matches!(policy,Policy::TemporalSandwich|Policy::LocalSandwich|Policy::GlobalSandwich|Policy::DualLocal|Policy::HistoryLocal|Policy::ConflictLocal);let dual=matches!(policy,Policy::DualLocal|Policy::HistoryLocal|Policy::ConflictLocal);let protected=matches!(policy,Policy::Protected|Policy::Direction);let staged=matches!(policy,Policy::ActiveFirst|Policy::Conservative|Policy::TemporalSandwich|Policy::LocalSandwich|Policy::DualLocal|Policy::HistoryLocal|Policy::ConflictLocal);let cooperative=policy==Policy::Cooperate||protected||staged||policy==Policy::AgeWeighted||sandwich;let expanded=policy!=Policy::Baseline;
 validate_request(req)?;
 let mut tracks=Vec::<Track>::new();let mut next=1u64;let mut previous=None;let mut out=vec![];
 for f in &req.frames{
 if f.cut||previous.is_some_and(|p|f.frame-p>1){tracks.clear()}
 previous=Some(f.frame);tracks.retain(|t|f.frame-t.last_detector<=12&&(!expanded||t.hits>=2||f.frame-t.last<=1));
 if let Some(s)=f.camera_shift{for t in &mut tracks{t.b=shift(t.b,s)}}
 // FC-Track-inspired learning freeze on overlap, not a new association veto.
 let overlap_risk:Vec<bool>=f.detections.iter().enumerate().map(|(j,d)|f.detections.iter().enumerate().any(|(k,e)|{
 if j==k||e.confidence<0.25{return false}let a=d.bbox;let b=e.bbox;
 let inter=((a[0]+a[2]).min(b[0]+b[2])-a[0].max(b[0])).max(0.)*((a[1]+a[3]).min(b[1]+b[3])-a[1].max(b[1])).max(0.);
 inter/(a[2]*a[3]).max(1e-12)>=0.30})).collect();
 let mut obs=vec![];let mut used=vec![false;f.detections.len()];let mut blocked=used.clone();let mut matched=vec![false;tracks.len()];let(mut edges,mut pruned,mut weak_matches,mut ambiguous,mut partial_matches,mut flow_matches)=(0,0,0,0,0,0);
 let mut depth=AssociationDepth::default();let mut certified_passes=0usize;let mut dual_stats=crate::assignment_dual::Stats::default();
 let passes: &[(bool,u8)]=if staged{&[(false,1),(false,2),(true,1)]}else{&[(false,0),(true,0)]};
 for &(weak,shelf) in passes{
 if weak&&(req.geometry_only||f.flow_supported){continue}
 let ti:Vec<_>=(0..tracks.len()).filter(|i|!matched[*i]&&(!cooperative||!weak||f.frame-tracks[*i].last==1)&&(shelf==0||if shelf==1{f.frame-tracks[*i].last==1}else{f.frame-tracks[*i].last>1})).collect();
 let di:Vec<_>=f.detections.iter().enumerate().filter(|(j,d)|!used[*j]&&!blocked[*j]&&if weak{d.confidence>=0.10&&d.confidence<0.50}else{d.confidence>=0.50}).map(|(j,_)|j).collect();
 let mut matrix=vec![];let mut hypotheses=vec![];
 for &i in &ti{let mut row=Vec::with_capacity(di.len()+ti.len());let mut hs=Vec::with_capacity(di.len());let t=&tracks[i];let prediction=predict(t,f.frame);for &j in &di{let d=&f.detections[j];let mut c=cost(t,d,f.frame,weak,req.geometry_only,prediction);
 // Strong overlap in measured or predicted coordinates is a second
 // geometric shelf, not a new measurement. Retain class/appearance gates.
 if cooperative&&(!protected||c>=UNMATCHED)&&t.class_id==d.class_id&&!f.flow_supported{
 let gap=f.frame-t.last;let a=iou(prediction,d.bbox);let b=iou(t.b,d.bbox);
 let visual=t.anchor.as_ref().zip(d.appearance.as_ref()).map(|(x,y)|sim(x,y));
 if !visual.is_some_and(|v|v<0.55)&&(!weak||gap==1&&t.hits>=2){
 let ov=a.max(b*if gap<=2{0.95}else{0.80});
 if ov>=if weak{0.30}else{0.20}{let v=1.-ov*(if weak{1.}else{0.85+0.15*d.confidence})+0.012*(gap-1).min(12)as f64;
 if v<UNMATCHED{c=c.min(v)}}
 }}

 let h=if f.flow_supported||req.geometry_only||d.appearance.is_none(){None}else if req.multidirectional&&(t.anchor.is_some()||t.regions.is_some()){{depth.partial_evaluations+=1;multi_extent(t,d,f.frame,j,&f.detections,prediction)}}else if req.directional&&t.anchor.is_some(){{depth.partial_evaluations+=1;partial_extent(t,d,f.frame,j,&f.detections,prediction)}}else{None};
 let c=if let Some((_,_,v))=h{c.min(v)}else{c};
 // Observation-direction evidence only when displacement is resolved.
 // Do not veto a turn; add bounded cost for a contrary direction.
 let c=if policy==Policy::Direction&&c<UNMATCHED&&h.is_none()&&t.hits>=3{
 let a=center(t.b);let b=center(d.bbox);let u=[b[0]-a[0],b[1]-a[1]];
 let v=t.v;let n=u[0].hypot(u[1])*v[0].hypot(v[1]);
 if n>1e-5{(c+0.12*(1.-((u[0]*v[0]+u[1]*v[1])/n).clamp(-1.,1.))*0.5).min(UNMATCHED-1e-8)}else{c}
 }else{c};
 let c=if policy==Policy::AgeWeighted&&c<UNMATCHED{(c+0.025*(f.frame-t.last-1).min(8)as f64+if t.hits<2{0.035}else{0.}).min(UNMATCHED-1e-8)}else{c};edges+=1;if c==BAD{pruned+=1}if c<UNMATCHED{depth.feasible_edges+=1}row.push(c);hs.push(h)}row.extend(std::iter::repeat(UNMATCHED).take(ti.len()));matrix.push(row);hypotheses.push(hs)}
 let solution=if sandwich{if let Some(x)=certified_rows(&matrix,di.len()){if !matrix.is_empty()&&!di.is_empty(){certified_passes+=1}x}else if dual{if let Some(x)=crate::assignment_dual::certify(&matrix,di.len(),UNMATCHED,&mut dual_stats){x}else{sparse_assign(&matrix,di.len(),&mut depth)}}else{sparse_assign(&matrix,di.len(),&mut depth)}}else if cooperative{sparse_assign(&matrix,di.len(),&mut depth)}else{if !matrix.is_empty(){depth.hungarian_components+=1;depth.hungarian_cells+=matrix.len()*matrix[0].len()}assign(&matrix)};
 // Resolve ambiguous pairs before mutating any track or assignment.
 if !req.geometry_only&&!cooperative{for (r,&c) in solution.iter().enumerate(){if c>=di.len()||matrix[r][c]>=UNMATCHED{continue}let score=matrix[r][c];if matrix[r][..di.len()].iter().enumerate().any(|(k,v)|k!=c&&(*v-score).abs()<0.035)||matrix.iter().enumerate().any(|(k,row)|k!=r&&(row[c]-score).abs()<0.035){ambiguous+=1;for(k,&v)in matrix[r][..di.len()].iter().enumerate(){if v<UNMATCHED{blocked[di[k]]=true}}}}}
 for (r,c) in solution.into_iter().enumerate(){
 if c>=di.len()||matrix[r][c]>=UNMATCHED{continue}
 let(i,j)=(ti[r],di[c]);
 if blocked[j]{continue}
 if cooperative&&!req.geometry_only&&(tracks[i].anchor.is_some()||policy==Policy::Conservative||sandwich){
 let score=matrix[r][c];
 // Age/hit continuity supplies a local margin; never uses sequence name or labels.
 let margin=if policy==Policy::TemporalSandwich{0.035+if f.frame-tracks[i].last>1{0.015}else{0.}-if tracks[i].hits>=4{0.010}else{0.}}else{0.035};
 let competing_row=matrix[r][..di.len()].iter().enumerate().any(|(k,v)|k!=c&&(!sandwich||*v<UNMATCHED)&&(*v-score).abs()<margin);
 let competing_col=matrix.iter().enumerate().any(|(k,row)|k!=r&&(!sandwich||row[c]<UNMATCHED)&&(row[c]-score).abs()<margin);
 // Local variant intervenes only when a detection has competing identities,
 // or when a recovered/weak track has competing observations.
 let veto=if matches!(policy,Policy::LocalSandwich|Policy::DualLocal|Policy::HistoryLocal|Policy::ConflictLocal){
 // HistoryLocal uses an age-weighted margin only for competing identities.
 // ConflictLocal restricts mature active ambiguity to competing rows
 // whose alternative is also feasible for another trajectory.
 let extra=if policy==Policy::HistoryLocal{
 let age=f.frame-tracks[i].last;let hits=tracks[i].hits;
 let margin=(0.035+0.004*(age-1).min(5)as f64-0.002*hits.saturating_sub(2).min(5)as f64).clamp(0.025,0.055);
 matrix.iter().enumerate().any(|(k,row)|k!=r&&row[c]<UNMATCHED&&(row[c]-score).abs()<margin)
 }else{competing_col};
 let row_risk=competing_row&&(shelf==2||weak||tracks[i].hits<2);
 let coupled=policy==Policy::ConflictLocal&&competing_row&&matrix[r][..di.len()].iter().enumerate().any(|(k,v)|k!=c&&*v<UNMATCHED&&(*v-score).abs()<0.035&&matrix.iter().enumerate().any(|(rr,z)|rr!=r&&z[k]<UNMATCHED));
 extra||row_risk||coupled
 }else{competing_row||competing_col};
 if veto{ambiguous+=1;blocked[j]=true;continue}
 }
 used[j]=true;matched[i]=true;weak_matches+=usize::from(weak);if f.flow_supported{flow_matches+=1;obs.push(observe_flow(&mut tracks[i],&f.detections[j],f.frame));}else if let Some((p,v,_))=hypotheses[r][c]{partial_matches+=1;obs.push(observe_partial(&mut tracks[i],&f.detections[j],f.frame,j,p,v));}else{obs.push(observe(&mut tracks[i],&f.detections[j],f.frame,j,weak,req.geometry_only,overlap_risk[j]));}
 }
 // Do not create a fresh identity from an unresolved feasible match.
 for (r,&i) in ti.iter().enumerate(){if !matched[i]&&(!staged||weak){for (k,&j) in di.iter().enumerate(){if matrix[r][k]<UNMATCHED&&!used[j]&&(!cooperative||matrix[r][k]<0.35){blocked[j]=true}}}}
 }
 for(i,t)in tracks.iter().enumerate(){if !matched[i]{obs.push(Observation{id:t.id,class_id:t.class_id,bbox:None,prediction:clipped(predict(t,f.frame)),detection_index:None,state:"occluded_or_unmatched",confidence:None,appearance_updated:false,extent_estimate:None,visible_fraction:None,occlusion_direction:None})}}
 for(j,d)in f.detections.iter().enumerate(){if f.flow_supported||used[j]||blocked[j]||d.confidence<0.50||tracks.len()>=if expanded{128}else{MAX}{continue}
 if cooperative&&obs.iter().any(|o|o.class_id==d.class_id&&o.bbox.is_some_and(|b|iou(b,d.bbox)>=0.75)){continue}
 let id=next;next+=1;tracks.push(Track{id,class_id:d.class_id,b:d.bbox,v:[0.;2],last:f.frame,hits:1,anchor:d.appearance.clone(),learned:d.appearance.clone(),hold:2,partial:false,regions:d.regions.clone(),last_detector:f.frame,motion:crate::temporal_motion::Motion::new(req.adaptive_motion&&!req.geometry_only)});
 obs.push(Observation{id,class_id:d.class_id,bbox:Some(d.bbox),prediction:None,detection_index:Some(j),state:"tentative",confidence:Some(d.confidence),appearance_updated:false,extent_estimate:None,visible_fraction:None,occlusion_direction:None});
 }
 obs.sort_by_key(|q|q.id);out.push(OutputFrame{frame:f.frame,observations:obs,edges_evaluated:edges,edges_pruned:pruned,weak_matches,ambiguous,partial_matches,flow_matches,certified_passes,dual_certified:dual_stats.certified,dual_attempts:dual_stats.passes,dual_rounds:dual_stats.rounds,depth});
 }
 Ok(Report{source_sha256:req.source_sha256.clone(),frames:out,applied:false,scope:"online box association; predicted occluded boxes separate from observations; no export mask or identity guarantee"})
}
#[cfg(test)]
mod tests{
 use super::*;
 fn det(x:f64,c:f64,k:usize)->Detection{let mut h=vec![0.;64];h[k]=1.;Detection{bbox:[x,0.3,0.14,0.25],class_id:0,confidence:c,appearance:Some(h),regions:None}}
 fn req(ds:Vec<Vec<Detection>>)->Request{Request{source_sha256:"a".repeat(64),geometry_only:false,directional:false,multidirectional:false,adaptive_motion:false,frames:ds.into_iter().enumerate().map(|(i,d)|Frame{frame:i as u64,detections:d,camera_shift:None,cut:false,flow_supported:false}).collect()}}
 #[test]fn global_assignment(){assert_eq!(assign(&[vec![0.1,0.2,0.9,0.9],vec![0.11,0.8,0.9,0.9]]),vec![1,0]);}
 #[test]fn weak_then_occlusion(){let q=run(&req(vec![vec![det(0.1,0.9,1)],vec![det(0.14,0.9,1)],vec![det(0.18,0.2,1)],vec![],vec![det(0.26,0.9,1)]])).unwrap();assert_eq!(q.frames[2].weak_matches,1);assert!(q.frames[3].observations[0].bbox.is_none());assert_eq!(q.frames[4].observations[0].state,"recovered");assert_eq!(q.frames[4].observations[0].id,1);assert!(!q.frames[4].observations[0].appearance_updated);}
 #[test]fn weak_never_birth(){assert!(run(&req(vec![vec![det(0.1,0.2,1)]])).unwrap().frames[0].observations.is_empty())}
 #[test]fn cut_resets_ids(){let mut r=req(vec![vec![det(0.1,0.9,1)],vec![det(0.1,0.9,1)]]);r.frames[1].cut=true;assert_eq!(run(&r).unwrap().frames[1].observations[0].id,2)}
 #[test]fn component_certificate_exact_legacy_parity(){
 let mut seed=19u64;
 for n in 1..=12{for m in 1..=12{for _ in 0..20{
  let mut a=vec![vec![UNMATCHED;m+n];n];for row in &mut a{for x in &mut row[..m]{seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);*x=if seed>>62==0{BAD}else{((seed>>32)%10)as f64/10.};}}
  let mut depth=AssociationDepth::default();assert_eq!(sparse_assign(&a,m,&mut depth),sparse_assign_legacy(&a,m));
 }}}
 }
 #[test]fn invalid_rejected(){let mut r=req(vec![vec![det(0.1,0.9,1)]]);r.frames[0].detections[0].confidence=f64::NAN;assert!(run(&r).is_err())}
 #[test]fn overlap_freezes_learning(){let mut r=req((0..6).map(|_|vec![det(0.1,0.9,1)]).collect());r.frames[5].detections.push(det(0.15,0.9,2));let q=run(&r).unwrap();let a=q.frames[5].observations.iter().find(|o|o.id==1).unwrap();assert!(!a.appearance_updated);}
 #[test]fn directional_crop_preserves_extent(){
 let a=det(0.1,0.9,1);let b=det(0.12,0.9,1);let mut c=det(0.14,0.9,1);c.bbox[2]=0.04;
 let mut cover=det(0.18,0.9,2);cover.bbox[2]=0.12;
 let mut r=req(vec![vec![a],vec![b],vec![c,cover],vec![det(0.16,0.9,1)]]);r.directional=true;
 let q=run(&r).unwrap();let p=q.frames[2].observations.iter().find(|o|o.id==1).unwrap();
 assert_eq!(p.state,"partial_observed");assert_eq!(p.bbox.unwrap()[2],0.04);assert!((p.extent_estimate.unwrap()[2]-0.14).abs()<1e-9);assert!(!p.appearance_updated);
 assert_eq!(q.frames[3].observations.iter().find(|o|o.id==1).unwrap().state,"tracked");
 }
 #[test]fn shrink_without_occluder_is_not_partial(){let mut r=req(vec![vec![det(0.1,0.9,1)],vec![det(0.12,0.9,1)],vec![det(0.14,0.9,1)]]);r.frames[2].detections[0].bbox[2]=0.04;r.directional=true;assert_eq!(run(&r).unwrap().frames[2].partial_matches,0);}
 #[test]fn exact_union_does_not_double_count(){assert!((union_area(&[[0.,0.,0.5,0.5],[0.25,0.,0.5,0.5]])-0.375).abs()<1e-9);}
 #[test]fn diagonal_multiple_occluders(){let a=det(0.1,0.9,1);let b=det(0.12,0.9,1);let mut c=det(0.14,0.9,1);c.bbox[2]=0.07;c.bbox[3]=0.125;
 let mut d=det(0.21,0.9,2);d.bbox=[0.21,0.3,0.07,0.25];let mut e=det(0.14,0.9,3);e.bbox=[0.14,0.425,0.07,0.125];
 let mut r=req(vec![vec![a],vec![b],vec![c,d,e]]);r.multidirectional=true;
 let q=run(&r).unwrap();let p=q.frames[2].observations.iter().find(|o|o.id==1).unwrap();assert_eq!(p.state,"partial_observed");assert_eq!(p.occlusion_direction,Some("lower_right"));}
 #[test]fn flow_never_detector_or_birth(){let mut r=req(vec![vec![det(0.1,0.9,1)],vec![det(0.12,0.9,1),det(0.7,0.9,2)]]);r.frames[1].flow_supported=true;
 let q=run(&r).unwrap();assert_eq!(q.frames[1].observations.len(),1);let o=&q.frames[1].observations[0];assert_eq!(o.state,"flow_supported");assert!(o.bbox.is_none()&&o.detection_index.is_none()&&o.prediction.is_some()&&!o.appearance_updated);}
 #[test]fn adaptive_acceleration_gap(){let mut r=req(vec![vec![det(0.1,0.9,1)],vec![det(0.12,0.9,1)],vec![det(0.15,0.9,1)],vec![det(0.19,0.9,1)],vec![det(0.24,0.9,1)],vec![],vec![det(0.37,0.9,1)]]);r.adaptive_motion=true;let q=run(&r).unwrap();assert_eq!(q.frames[6].observations[0].id,1);}
 #[test]fn expanded_capacity_keeps_lost_tracks_from_starving_births(){
 let mut r=req(vec![(0..32).map(|i|{let mut d=det((i%8)as f64*0.12,0.9,1);d.bbox=[d.bbox[0],(i/8)as f64*0.12,0.05,0.05];d}).collect(),vec![det(0.8,0.9,2)]]);
 r.frames[1].detections[0].bbox=[0.8,0.8,0.05,0.05];
 assert_eq!(run(&r).unwrap().frames[1].observations.iter().filter(|o|o.bbox.is_some()).count(),0);
 assert_eq!(run_policy(&r,Policy::Capacity).unwrap().frames[1].observations.iter().filter(|o|o.bbox.is_some()).count(),1);
 }
 #[test]fn row_certificate(){let a=vec![vec![0.1,0.5,UNMATCHED,UNMATCHED],vec![0.4,0.2,UNMATCHED,UNMATCHED]];assert_eq!(certified_rows(&a,2),Some(vec![0,1]));let b=vec![vec![0.1,0.5,UNMATCHED,UNMATCHED],vec![0.1,0.2,UNMATCHED,UNMATCHED]];assert!(certified_rows(&b,2).is_none());let c=vec![vec![0.1,0.1,UNMATCHED]];assert!(certified_rows(&c,2).is_none());}
 #[test]fn sparse_objective_matches_dense(){let mut seed=17u64;for n in 1..=16{for m in 0..=16{let mut a=vec![vec![UNMATCHED;m+n];n];for r in &mut a{for v in &mut r[..m]{seed=seed.wrapping_mul(6364136223846793005).wrapping_add(1);let k=(seed>>32)%100;*v=if k<70{BAD}else{(k-70)as f64/40.}}}
 let score=|p:Vec<usize>|p.iter().enumerate().map(|(i,&j)|if j<m{a[i][j]}else{UNMATCHED}).sum::<f64>();assert!((score(assign(&a))-score(sparse_assign(&a,m,&mut AssociationDepth::default()))).abs()<1e-9);}}}
 #[test]fn camera_pan(){let mut r=req(vec![vec![det(0.1,0.9,1)],vec![det(0.3,0.9,1)]]);r.frames[1].camera_shift=Some([0.2,0.]);assert_eq!(run(&r).unwrap().frames[1].observations[0].id,1)}
}
