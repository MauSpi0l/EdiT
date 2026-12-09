//! Compact, versioned agent discovery contract. No transport or arbitrary execution.
use super::*;
#[derive(Clone,Copy,Serialize)]pub struct Operation{pub id:u16,pub name:&'static str,pub owner:&'static str,pub formula:&'static str,pub mutates:bool}
pub const OPS:&[Operation]=&[
Operation{id:1,name:"media.identity",owner:"studio",formula:"SHA256(bytes)",mutates:false},
Operation{id:2,name:"rhythm.analyze",owner:"audio-analysis",formula:"flux=sum(max(0,log(1+mag_t)-log(1+mag_prev)))",mutates:false},
Operation{id:3,name:"editorial.score",owner:"audio-analysis",formula:"score=wr*r+wa*a+ws*s",mutates:false},
Operation{id:4,name:"motion.interpolate",owner:"motion-graphics",formula:"v=a+(b-a)*bezier(t)",mutates:false},
Operation{id:5,name:"project.edit",owner:"studio",formula:"validate(next) AND locked_positions_unchanged",mutates:true},
Operation{id:6,name:"automation.order",owner:"studio",formula:"topological_order(DAG)",mutates:false},
Operation{id:7,name:"scene.compare",owner:"audio-analysis",formula:"S=0.5*histogram+0.3*pixel_delta+0.2*luma_delta",mutates:false},
Operation{id:8,name:"motion.accent",owner:"motion-graphics",formula:"layer(t)=shape(transform(t))*opacity(t)",mutates:true},
Operation{id:9,name:"editorial.propose",owner:"audio-analysis",formula:"arg_rule(score,style,protection,overlap)",mutates:false},
Operation{id:10,name:"motion.source_over",owner:"motion-graphics",formula:"out=src+dst*(1-src.alpha)",mutates:false},
Operation{id:11,name:"time.sample_to_cfr",owner:"studio",formula:"frame=floor((sample+800)/1600)",mutates:false},
];
pub fn catalog()->Result<Value>{Ok(json!({"version":3,"digest":key(&(OPS,schemas()))?,"operations":OPS,"transport":"not_implemented"}))}
pub fn describe(id:u16)->Result<Value>{let op=OPS.iter().find(|x|x.id==id).ok_or_else(||err("Unknown operation"))?;Ok(serde_json::to_value(op)?)}
#[cfg(test)]mod tests{use super::*;#[test]fn stable(){assert_eq!(catalog().unwrap(),catalog().unwrap());assert_eq!(describe(3).unwrap()["owner"],"audio-analysis");}#[test]fn unique(){let mut ids=HashSet::new();let mut names=HashSet::new();assert!(OPS.iter().all(|o|ids.insert(o.id)&&names.insert(o.name)));assert!(describe(999).is_err());}}

 /// JSON Schema subset, with explicit units and no implicit coercion.
 pub fn schemas()->Value{json!({
 "3":{"type":"object","additionalProperties":false,"required":["rhythm","accent","scene"],"properties":{"rhythm":{"type":"number","minimum":0,"maximum":1},"accent":{"type":"number","minimum":0,"maximum":1},"scene":{"type":"number","minimum":0,"maximum":1}}},
 "8":{"type":"object","additionalProperties":false,"required":["start","end"],"properties":{"start":{"type":"integer","minimum":0,"maximum":54000},"end":{"type":"integer","minimum":0,"maximum":54000}}},
 "9":{"type":"object","additionalProperties":false,"required":["overlap","protection"],"properties":{"overlap":{"type":"integer","minimum":0,"maximum":86400000},"protection":{"type":"string","enum":["unknown","protected","clear"]}}}
 })}
 pub fn schema(id:u16)->Result<Value>{describe(id)?;schemas().get(id.to_string()).cloned().ok_or_else(||err("Schema not registered"))}
 pub fn validate_args(id:u16,args:&Value)->Result<()>{
 let s=schema(id)?;let obj=args.as_object().ok_or_else(||err("Expected object"))?;let props=s["properties"].as_object().ok_or_else(||err("Invalid registry"))?;
 if obj.len()!=props.len(){return Err(err("Missing or extra parameters"))}
 for(k,p)in props{let v=obj.get(k).ok_or_else(||err("Missing parameter"))?;match p["type"].as_str(){
 Some("number")|Some("integer")=>{if p["type"]=="integer"&&v.as_u64().is_none(){return Err(err("Expected unsigned integer"))}let n=v.as_f64().ok_or_else(||err("Expected number"))?;if !n.is_finite()||n<p["minimum"].as_f64().unwrap()||n>p["maximum"].as_f64().unwrap(){return Err(err("Parameter outside bounds"))}},
 Some("string")=>{if !p["enum"].as_array().is_some_and(|a|a.contains(v)){return Err(err("Unknown enum value"))}},_=>return Err(err("Unsupported schema type"))}}
 if id==8&&args["end"].as_u64().unwrap().saturating_sub(args["start"].as_u64().unwrap())<6{return Err(err("Accent requires six frames"))}Ok(())
 }
 /// Negotiation is advisory: caller claims never certify hardware or authorize writes.
 pub fn negotiate(id:u16,registry_digest:&str,allow_mutation:bool)->Result<Value>{
 let op=OPS.iter().find(|o|o.id==id).ok_or_else(||err("Unknown operation"))?;
 let c=catalog()?;if c["digest"].as_str()!=Some(registry_digest){return Err(err("Registry mismatch"))}
 let registered=schema(id).is_ok();let allowed=registered&&(!op.mutates||allow_mutation);
 Ok(json!({"id":id,"owner":op.owner,"schema_registered":registered,"compatible":allowed,"execution_available":false,"hardware_certified":false,"reason":if !registered{"schema missing"}else if !allowed{"mutation denied"}else{"discovery only"}}))
 }
 #[cfg(test)]mod schema_tests{use super::*;#[test]fn bounds(){assert!(validate_args(3,&json!({"rhythm":0.5,"accent":1,"scene":0})).is_ok());assert!(validate_args(3,&json!({"rhythm":2,"accent":1,"scene":0})).is_err());assert!(validate_args(8,&json!({"start":10,"end":12})).is_err());}#[test]fn negotiation(){let c=catalog().unwrap();let d=c["digest"].as_str().unwrap();assert_eq!(negotiate(8,d,false).unwrap()["compatible"],false);assert_eq!(negotiate(3,d,false).unwrap()["execution_available"],false);assert!(negotiate(3,"bad",false).is_err());}}
