//! Ordered DAG, source slot zero; each node may reference only an earlier slot.
use crate::{looks::{ColorLayer,Active},compositor::Mask};
use serde::{Serialize,Deserialize};
use douno_core::Result;
#[derive(Clone,Debug,Serialize,Deserialize)]#[serde(tag="op",rename_all="snake_case")]
pub enum Node{Grade{input:usize,layer:ColorLayer},Mix{a:usize,b:usize,weight:f32,#[serde(default)]mask:Option<Mask>}}
#[derive(Clone,Debug,Serialize,Deserialize)]pub struct Graph{pub nodes:Vec<Node>,pub output:usize}
impl Graph{
 pub fn validate(&self)->Result<()>{if self.nodes.len()>64||self.output>self.nodes.len(){return Err("invalid graph output or size".into())}for(i,n)in self.nodes.iter().enumerate(){let valid=match n{Node::Grade{input,layer}=>*input<=i&&layer.validate(),Node::Mix{a,b,weight,mask}=>*a<=i&&*b<=i&&(0.0..=1.).contains(weight)&&mask.as_ref().is_none_or(Mask::validate)};if !valid{return Err(format!("invalid graph node {}: require topological order and valid parameters",i+1).into())}}Ok(())}
 pub fn prepare(&self,frame:u64)->Prepared<'_>{let mut live=[false;65];live[self.output]=true;for(i,n)in self.nodes.iter().enumerate().rev(){if !live[i+1]{continue}match n{Node::Grade{input,..}=>live[*input]=true,Node::Mix{a,b,..}=>{live[*a]=true;live[*b]=true;}}}Prepared{graph:self,live,grades:self.nodes.iter().enumerate().map(|(i,n)|if live[i+1]{match n{Node::Grade{layer,..}=>layer.active(frame),_=>None}}else{None}).collect()}}
}
pub struct Prepared<'a>{graph:&'a Graph,live:[bool;65],grades:Vec<Option<Active<'a>>>}
impl Prepared<'_>{pub fn apply(&self,x:[f32;3],u:f32,v:f32)->[f32;3]{let mut slots=[[0.;3];65];slots[0]=x;for(i,n)in self.graph.nodes.iter().enumerate(){if !self.live[i+1]{continue}slots[i+1]=match n{Node::Grade{input,..}=>self.grades[i].as_ref().map_or(slots[*input],|g|g.apply(slots[*input],u,v)),Node::Mix{a,b,weight,mask}=>{let t=*weight*mask.as_ref().map_or(1.,|m|m.coverage(u,v));std::array::from_fn(|c|slots[*a][c]+t*(slots[*b][c]-slots[*a][c]))}}}slots[self.graph.output]}}
#[cfg(test)]mod tests{use super::*;#[test]fn parallel(){let g=Graph{nodes:vec![Node::Grade{input:0,layer:ColorLayer::default()},Node::Mix{a:0,b:1,weight:0.5,mask:None}],output:2};g.validate().unwrap();assert_eq!(g.prepare(0).apply([0.2,0.4,0.6],0.5,0.5),[0.2,0.4,0.6]);}#[test]fn rejects_cycle(){assert!(Graph{nodes:vec![Node::Mix{a:1,b:0,weight:1.,mask:None}],output:1}.validate().is_err());}}

#[cfg(test)] mod pruning_tests { use super::*; #[test] fn unused_nodes_are_skipped(){let g=Graph{nodes:vec![Node::Mix{a:0,b:0,weight:0.5,mask:None}],output:0};g.validate().unwrap();let p=g.prepare(0);assert!(!p.live[1]);assert_eq!(p.apply([0.1,0.2,0.3],0.,0.),[0.1,0.2,0.3]);}}
