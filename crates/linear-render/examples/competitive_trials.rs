//! Matched professional workflow study. Does not authenticate operator claims.
use douno_core::Result;
use serde::Deserialize;
use serde_json::{json,Value};
use sha2::{Sha256,Digest};
use std::{path::{Path,PathBuf},fs,io::{Read,BufReader},collections::{BTreeMap,BTreeSet}};
use douno_linear_render::competitive_color::{delta_e00,lab};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileRef{path:String,sha256:String}
impl FileRef{
 fn checked(&self,root:&Path)->Result<PathBuf>{let path=root.join(&self.path);let mut f=BufReader::new(fs::File::open(&path)?);let mut h=Sha256::new();let mut b=[0u8;65536];loop{let n=f.read(&mut b)?;if n==0{break}h.update(&b[..n]);}if format!("{:x}",h.finalize())!=self.sha256.to_ascii_lowercase(){return Err(format!("Evidence hash mismatch: {}",self.path).into())}Ok(path)}
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Task{id:String,source:FileRef,reference:FileRef,protected_reference:FileRef,protected_mask:FileRef,width:usize,height:usize,frames:usize,max_p99_scaled:f64,max_delta_e00:f64,contract:Value}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trial{task:String,operator:String,qualification:String,editor:String,version:String,order:u8,source_sha256:String,hardware:Value,contract:Value,output:FileRef,recording:FileRef,telemetry:FileRef,actions:FileRef,elapsed_ms:f64,interaction_ms:Vec<f64>}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Study{schema:String,hardware:Value,versions:BTreeMap<String,String>,tasks:Vec<Task>,trials:Vec<Trial>}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Action{at_ms:f64,kind:String}
fn q(v:&[f64],p:f64)->f64{let mut v=v.to_vec();v.sort_by(f64::total_cmp);v[((v.len()as f64*p).ceil()as usize).clamp(1,v.len())-1]}
fn median(v:&[f64])->f64{let mut v=v.to_vec();v.sort_by(f64::total_cmp);(v[(v.len()-1)/2]+v[v.len()/2])/2.}
fn metrics(t:&Task,root:&Path,out:&FileRef)->Result<(f64,f64,usize)>{
 let n=t.width.checked_mul(t.height).and_then(|n|n.checked_mul(t.frames)).ok_or("Geometry overflow")?;
 if n==0||n>10_000_000||!t.max_p99_scaled.is_finite()||t.max_p99_scaled<=0.||!t.max_delta_e00.is_finite()||t.max_delta_e00<=0.||t.max_delta_e00>1.{return Err("Invalid study bounds".into())}
 let bytes=n*12;let read=|f:&FileRef|->Result<Vec<u8>>{let p=f.checked(root)?;if fs::metadata(&p)?.len()!=bytes as u64{return Err("Export geometry mismatch".into())}Ok(fs::read(p)?)};
 let a=read(&t.reference)?;let b=read(out)?;let c=read(&t.protected_reference)?;let mask=fs::read(t.protected_mask.checked(root)?)?;
 if mask.len()!=n||mask.iter().any(|v|*v>1)||!mask.contains(&1){return Err("Nonempty binary protection mask required".into())}
 let pixel=|a:&[u8],i:usize|std::array::from_fn::<f32,3,_>(|k|f32::from_le_bytes(a[i*12+k*4..i*12+k*4+4].try_into().unwrap()));
 let mut e=Vec::with_capacity(n*3);let mut de=0f64;let mut protected=0;
 for i in 0..n{let(a,b,c)=(pixel(&a,i),pixel(&b,i),pixel(&c,i));if a.iter().chain(&b).chain(&c).any(|v|!v.is_finite()){return Err("Nonfinite study raster".into())}
  for k in 0..3{e.push((a[k]as f64-b[k]as f64).abs()/(a[k]as f64).abs().max(1.));}
  if mask[i]==1{protected+=1;if b.iter().chain(&c).any(|v|!(0.0..=1.).contains(v)){return Err("Delta E00 trial must use controlled in-gamut SDR Rec709".into())}de=de.max(delta_e00(lab(c),lab(b)));}
 }Ok((q(&e,0.99),de,protected))
}
fn action_count(path:&Path,elapsed:f64)->Result<usize>{
 let a:Vec<Action>=serde_json::from_slice(&fs::read(path)?)?;
 let allowed=["adjust","select","mask","keyframe","navigate","confirm","undo","redo","shortcut","preset","script_invocation"];
 if a.is_empty()||a.iter().any(|x|!x.at_ms.is_finite()||x.at_ms<0.||x.at_ms>elapsed||!allowed.contains(&x.kind.as_str()))||a.windows(2).any(|p|p[0].at_ms>p[1].at_ms){return Err("Invalid or empty action ledger".into())}Ok(a.len())
}
fn run(study:Study,root:&Path)->Result<Value>{
 let editors=["EdiT","Premiere","DaVinci"];
 if study.schema!="ce2-professional-study-v1"||study.tasks.is_empty()||study.tasks.len()>32||study.trials.len()>1000||!study.hardware.is_object()||["cpu","gpu","driver","ram_bytes","os","display","power_mode"].iter().any(|k|study.hardware.get(k).is_none())||study.versions.len()!=3||editors.iter().any(|e|study.versions.get(*e).is_none_or(|v|v.trim().is_empty())){return Err("Incomplete study metadata".into())}
 let mut tasks=BTreeMap::new();for t in &study.tasks{if tasks.insert(t.id.as_str(),t).is_some()||t.id.is_empty()||t.contract.get("comparison_domain").and_then(Value::as_str)!=Some("linear_rec709_d65")||["resolution","fps","codec","transform","tone_mapping","gamut_mapping","cache_policy","task_instruction"].iter().any(|k|t.contract.get(k).is_none()){return Err("Task requires explicit matched SDR color contract".into())}t.source.checked(root)?;}
 let mut pairs=BTreeMap::<(&str,&str),BTreeMap<&str,(usize,f64,f64,bool,u8)>>::new();let mut rows=vec![];
 for r in &study.trials{
  let t=*tasks.get(r.task.as_str()).ok_or("Unknown task")?;
  if !editors.contains(&r.editor.as_str())||r.operator.trim().is_empty()||r.qualification.trim().is_empty()||study.versions.get(&r.editor)!=Some(&r.version)||r.source_sha256!=t.source.sha256||r.hardware!=study.hardware||r.contract!=t.contract||!(1..=3).contains(&r.order)||!r.elapsed_ms.is_finite()||r.elapsed_ms<=0.||r.interaction_ms.len()<30||r.interaction_ms.iter().any(|v|!v.is_finite()||*v<=0.){return Err("Unmatched or incomplete professional trial".into())}
  r.recording.checked(root)?;r.telemetry.checked(root)?;let actions=action_count(&r.actions.checked(root)?,r.elapsed_ms)?;
  let(e,de,n)=metrics(t,root,&r.output)?;let pass=e<=t.max_p99_scaled&&de<=t.max_delta_e00;let p95=q(&r.interaction_ms,0.95);
  if pairs.entry((&r.task,&r.operator)).or_default().insert(&r.editor,(actions,r.elapsed_ms,p95,pass,r.order)).is_some(){return Err("Duplicate paired trial".into())}
  rows.push(json!({"task":r.task,"operator":r.operator,"editor":r.editor,"version":r.version,"order":r.order,"actions":actions,"elapsed_ms":r.elapsed_ms,"interaction_p95_ms":p95,"fp32_p99_scaled":e,"max_delta_e00":de,"protected_pixels":n,"quality_passed":pass,"recording_sha256":r.recording.sha256,"telemetry_sha256":r.telemetry.sha256,"output_sha256":r.output.sha256}));
 }
 let mut comparisons=vec![];for task in tasks.keys(){let group=pairs.iter().filter(|((id,_),_)|id==task).map(|(_,v)|v).collect::<Vec<_>>();
  if group.len()<5||group.iter().any(|v|v.len()!=3||v.values().map(|a|a.4).collect::<BTreeSet<_>>().len()!=3){return Err("At least five qualified paired operators, all three editors per task".into())}
  // Each editor must appear in each order position; avoid always learning on one editor first.
  if editors.iter().any(|e|group.iter().map(|v|v[*e].4).collect::<BTreeSet<_>>().len()!=3){return Err("Counterbalanced editor order required".into())}
  for e in ["Premiere","DaVinci"]{let mut actions=vec![];let mut elapsed=vec![];let mut latency=vec![];for v in &group{let a=v["EdiT"];let b=v[e];if a.3&&b.3{actions.push(1.-a.0 as f64/b.0 as f64);elapsed.push(1.-a.1/b.1);latency.push(a.2);}}
   let admissible=actions.len()==group.len();comparisons.push(json!({"task":task,"against":e,"paired_operators":group.len(),"quality_matched_pairs":actions.len(),"median_manual_action_reduction":if admissible{Some(median(&actions))}else{None},"median_elapsed_reduction":if admissible{Some(median(&elapsed))}else{None},"edit_interaction_worst_operator_p95_ms":if admissible{Some(latency.iter().copied().fold(0.,f64::max))}else{None},"action_goal_met":admissible&&median(&actions)>=0.30,"latency_goal_met":admissible&&latency.iter().all(|x|*x<=50.)}));
  }
 }
 Ok(json!({"scope":"operator-supplied matched study; evidence hashes verified, qualification and telemetry not independently authenticated","hardware":study.hardware,"versions":study.versions,"rows":rows,"comparisons":comparisons,"physical_certified":false,"monitor_certified":false}))
}
fn main()->Result<()>{let args=std::env::args().skip(1).collect::<Vec<_>>();if args.len()!=1{return Err("Usage: competitive_trials manifest.json".into())}let p=Path::new(&args[0]);let s:Study=serde_json::from_slice(&fs::read(p)?)?;println!("{}",serde_json::to_string_pretty(&run(s,p.parent().unwrap_or(Path::new(".")))?)?);Ok(())}
#[cfg(test)]mod tests{use super::*;#[test]fn quantile_nearest_rank(){assert_eq!(q(&[1.,2.,3.,4.,5.],0.95),5.);assert_eq!(q(&[3.,1.,2.],0.5),2.);}#[test]fn empty_study_rejected(){let s=Study{schema:"ce2-professional-study-v1".into(),hardware:json!({}),versions:BTreeMap::new(),tasks:vec![],trials:vec![]};assert!(run(s,Path::new(".")).is_err());}}
