//! Bounded source-graph continuity and temporal correction. No claim of
//! semantic scene continuity or full clip temporal certification.
use crate::{color_program::{Program,GradeNode,VisualGrade,KeyValue},auto_color::{diagnose,Diagnosis}};
use douno_core::Result;
use serde::Serialize;
#[derive(Debug,Serialize)]
pub struct TemporalProposal{pub program:Program,pub accepted:bool,pub before_ev_rms:f32,pub after_ev_rms:f32,pub correction_ev:Vec<f32>,pub reason:&'static str}
fn apply(p:&Program,n:u64,positions:&[u64],samples:&[Vec<[f32;3]>],w:usize,h:usize)->Result<Vec<Vec<[f32;3]>>>{
 if w==0||h==0||w>192||h>192||positions.len()!=samples.len()||positions.iter().any(|&f|f>=n)||samples.iter().any(|s|s.len()!=w*h){return Err("Invalid color sample geometry".into())}
 let c=p.compile(n)?;if c.is_hdr(){return Err("SDR intelligence required".into())}
 Ok(samples.iter().zip(positions).map(|(s,&f)|{let g=c.prepare(f);s.iter().enumerate().map(|(i,&x)|g.apply(x,((i%w)as f32+0.5)/w as f32,((i/w)as f32+0.5)/h as f32)).collect()}).collect())
}
fn stats(s:&[Vec<[f32;3]>])->Result<Vec<Diagnosis>>{s.iter().map(|f|diagnose(std::slice::from_ref(f))).collect()}
fn rms(d:&[Diagnosis])->f32{let ev:Vec<_>=d.iter().map(|v|v.p50.max(0.001).log2()).collect();(ev.windows(2).map(|p|(p[1]-p[0]).powi(2)).sum::<f32>()/(ev.len()-1)as f32).sqrt()}
pub fn temporal(base:&Program,n:u64,positions:&[u64],samples:&[Vec<[f32;3]>],w:usize,h:usize,strength:u32)->Result<TemporalProposal>{
 if !(3..=12).contains(&positions.len())||positions.windows(2).any(|p|p[0].checked_add(1)!=Some(p[1]))||strength>1000000{return Err("Temporal window must have 3–12 consecutive frames".into())}
 let Program::Sdr{nodes,output,lut_cube}=base else{return Err("Temporal correction requires SDR".into())};if nodes.len()>30{return Err("Temporal graph budget".into())}
 let baseline=apply(base,n,positions,samples,w,h)?;let d=stats(&baseline)?;let b=rms(&d);let mut result=TemporalProposal{program:base.clone(),accepted:false,before_ev_rms:b,after_ev_rms:b,correction_ev:vec![0.;d.len()],reason:"no measured improvement"};
 let ev:Vec<_>=d.iter().map(|v|v.p50.max(0.001).log2()).collect();
 // Explicit abstention near discontinuities or inadequate tonal evidence.
 if d.iter().any(|v|v.p50<0.01||v.p95-v.p05<0.015)||ev.windows(2).any(|p|(p[1]-p[0]).abs()>0.75){result.reason="low evidence or possible cut";return Ok(result)}
 let mut corrections=vec![0.;d.len()];
 // Local symmetric low-pass, endpoints fixed to avoid changes at window boundary.
 for i in 1..d.len()-1{let target=(ev[i-1]+2.*ev[i]+ev[i+1])/4.;corrections[i]=(target-ev[i]).clamp(-0.35,0.35)*strength as f32/1e6;}
 for cap in [1.,0.75,0.5,0.25]{
  let mut graph=nodes.clone();let mut input=*output;
  for sign in [1f32,-1.]{
   let gain=2f32.powf(sign*0.35);let keys=positions.iter().zip(&corrections).map(|(&frame,&ev)|{let ev=ev*cap;let weight=if ev*sign>0.{(2f32.powf(ev)-1.)/(gain-1.)}else{0.};KeyValue{frame,value:(weight.clamp(0.,1.)*1e6).round()as i32}}).collect();
   let grade=VisualGrade{exposure_milli_ev:(sign*350.)as i32,strength_keys:keys,..Default::default()};graph.push(GradeNode::Visual{input,grade:Box::new(grade)});input=graph.len();
  }
  let p=Program::Sdr{nodes:graph,output:input,lut_cube:lut_cube.clone()};let after=stats(&apply(&p,n,positions,samples,w,h)?)?;let a=rms(&after);
  if a+0.0001<result.after_ev_rms&&after.iter().zip(&d).all(|(x,y)|x.white_fraction<=y.white_fraction+0.005&&x.black_fraction<=y.black_fraction+0.005){
   result=TemporalProposal{program:p,accepted:true,before_ev_rms:b,after_ev_rms:a,correction_ev:corrections.iter().map(|v|v*cap).collect(),reason:"sampled temporal median variation reduced"};
  }
 }Ok(result)
}
#[derive(Debug,Serialize)]
pub struct WorkflowProposal{pub program:Program,pub balance_accepted:bool,pub creative_accepted:bool,pub before:Diagnosis,pub after:Diagnosis,pub accepted:bool}
/// Compose auto balance upstream of the existing clip graph, then the
/// editable creative recipe downstream; qualify the combined actual graph.
pub fn workflow(base:&Program,n:u64,pos:&[u64],samples:&[Vec<[f32;3]>],w:usize,h:usize,reference:Option<&Diagnosis>,recipe:&crate::creative_color::Recipe,strength:u32)->Result<WorkflowProposal>{
 let before=diagnose(&apply(base,n,pos,samples,w,h)?)?;
 let Program::Sdr{nodes,output,lut_cube}=base else{return Err("SDR workflow required".into())};
 if nodes.iter().any(|n|matches!(n,GradeNode::Visual{grade,..} if grade.calibration_origin)){return Err("Move individual calibration to shared camera stage or use manual balance".into())}
 let advice=crate::auto_color::propose(samples,reference,strength,None)?;
 let mut p=base.clone();
 if advice.accepted{
  let mut nodes=nodes.clone();
  let existing:Vec<_>=nodes.iter().enumerate().filter_map(|(i,n)|match n{GradeNode::Visual{grade,..} if grade.auto_origin=>Some(i),_=>None}).collect();
  if existing.len()==1&&existing[0]==0&&matches!(&nodes[0],GradeNode::Visual{input:0,..}){nodes[0]=GradeNode::Visual{input:0,grade:Box::new(advice.grade)};p=Program::Sdr{nodes,output:*output,lut_cube:lut_cube.clone()};}
  else if existing.is_empty()&&nodes.len()<32{for node in &mut nodes{match node{GradeNode::Visual{input,..}|GradeNode::Grade{input,..}=>*input+=1,GradeNode::Mix{a,b,..}=>{*a+=1;*b+=1}}}nodes.insert(0,GradeNode::Visual{input:0,grade:Box::new(advice.grade)});p=Program::Sdr{nodes,output:output+1,lut_cube:lut_cube.clone()};}
  else{return Err("Existing intelligent node requires manual review".into())}
 }
 let creative=crate::creative_color::propose(recipe,&p,n,pos,samples,w,h)?;
 let after=diagnose(&apply(&creative.program,n,pos,samples,w,h)?)?;
 let original_frames=stats(&apply(base,n,pos,samples,w,h)?)?;let result_frames=stats(&apply(&creative.program,n,pos,samples,w,h)?)?;
 let safe=after.white_fraction<=before.white_fraction+0.005&&after.black_fraction<=before.black_fraction+0.005&&after.temporal_ev_span<=before.temporal_ev_span+0.15&&result_frames.iter().zip(&original_frames).all(|(a,b)|a.white_fraction<=b.white_fraction+0.005&&a.black_fraction<=b.black_fraction+0.005);
 let accepted=safe&&(advice.accepted||creative.accepted)&&creative.program!=*base;
 Ok(WorkflowProposal{program:if accepted{creative.program}else{base.clone()},balance_accepted:accepted&&advice.accepted,creative_accepted:accepted&&creative.accepted,before:before.clone(),after:if accepted{after}else{before},accepted})
}
#[cfg(test)]mod tests{use super::*;fn base()->Program{Program::Sdr{nodes:vec![],output:0,lut_cube:None}}
 #[test]fn temporal_reduces_variation_preserves_boundaries(){let samples:Vec<_>=[1.,1.12,0.9,1.12,1.].iter().map(|g|(0..64).map(|i|[(0.08+i as f32/200.)*g;3]).collect()).collect();let p=temporal(&base(),7,&[1,2,3,4,5],&samples,8,8,1000000).unwrap();assert!(p.accepted&&p.after_ev_rms<p.before_ev_rms);let c=p.program.compile(7).unwrap();for f in [0,1,5,6]{assert_eq!(c.prepare(f).apply([0.2;3],0.5,0.5),[0.2;3]);}}
 #[test]fn discontinuity_abstains(){let s:Vec<_>=[1.,4.,1.].iter().map(|g|(0..64).map(|i|[(0.03+i as f32/500.)*g;3]).collect()).collect();let p=temporal(&base(),3,&[0,1,2],&s,8,8,1000000).unwrap();assert!(!p.accepted);}
}
