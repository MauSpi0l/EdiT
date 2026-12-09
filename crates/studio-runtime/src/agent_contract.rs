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
Operation{id:12,name:"motion.inverse_transform",owner:"motion-graphics",formula:"q=diag(1/w,1/h)*R(-theta)*(p-center)",mutates:false},
Operation{id:13,name:"motion.segment_distance",owner:"motion-graphics",formula:"d=norm(p-a-clamp(dot(p-a,b-a)/norm2(b-a),0,1)*(b-a)); degenerate: norm(p-a)",mutates:false},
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

const MAX:usize=256;const LIMIT:u64=86400000;
fn point()->Value{json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"number","minimum":-8,"maximum":8}})}
pub fn editorial_schema()->Value{let unit=json!({"type":"number","minimum":0,"maximum":1});json!({"type":"object","additionalProperties":false,"required":["style","events"],"properties":{"style":{"type":"string","enum":["music","dialogue","cine","product"]},"events":{"type":"array","minItems":1,"maxItems":MAX,"items":{"type":"object","additionalProperties":false,"required":["sample","rhythm","accent","scene","motion","protection","locked","overlap"],"properties":{"sample":{"type":"integer","minimum":0,"maximum":LIMIT},"rhythm":unit,"accent":unit,"scene":unit,"motion":unit,"protection":{"type":"string","enum":["unknown","protected","clear"]},"locked":{"type":"boolean"},"overlap":{"type":"integer","minimum":0,"maximum":LIMIT}}}}}})}
 pub fn executable()->Value{
 let mut ops=json!([
 {"id":4,"args":{"type":"array","minItems":3,"maxItems":3,"prefixItems":[{"type":"number","minimum":-8,"maximum":8},{"type":"number","minimum":-8,"maximum":8},{"type":"number","minimum":0,"maximum":1}]},"result":"scalar; cubic ease [0.25,0.1,0.25,1]"},
 {"id":7,"args":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"array","minItems":3,"maxItems":12288,"items":{"type":"integer","minimum":0,"maximum":255}}},"result":"[luma_delta,motion_proxy,histogram_delta,scene]; equal RGB24 buffers"},
 {"id":9,"args":editorial_schema(),"result":"editorial_batch v1"},
 {"id":10,"args":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"array","minItems":4,"maxItems":4,"items":{"type":"number","minimum":0,"maximum":1}}},"result":"premultiplied linear RGBA; each RGB component <= alpha"},
 {"id":11,"args":{"type":"integer","minimum":0,"maximum":LIMIT},"result":"nearest CFR30 frame from 48kHz samples; ties up; not VFR"},
 {"id":12,"args":{"type":"array","minItems":4,"maxItems":4,"prefixItems":[point(),point(),{"type":"array","minItems":2,"maxItems":2,"items":{"type":"number","minimum":0.001,"maximum":8}},{"type":"number","minimum":-3600,"maximum":3600}]},"result":"local normalized x,y"},
 {"id":13,"args":{"type":"array","minItems":3,"maxItems":3,"items":point()},"result":"Euclidean distance in canvas-height units"},
 {"id":1,"args":{"type":"array","maxItems":32768,"items":{"type":"integer","minimum":0,"maximum":255}},"result":"SHA256 of supplied bytes; not a media lease"},
 {"id":3,"args":{"type":"array","minItems":4,"maxItems":4,"prefixItems":[{"type":"string","enum":["music","dialogue","cine","product"]},{"type":"number","minimum":0,"maximum":1},{"type":"number","minimum":0,"maximum":1},{"type":"number","minimum":0,"maximum":1}]},"result":"native QT score for profile,rhythm,accent,scene"}
 ]);
 for row in ops.as_array_mut().unwrap(){let id=row["id"].as_u64().unwrap() as u16;let meta=describe(id).expect("static registered ID");for k in ["name","owner","formula","mutates"]{row[k]=meta[k].clone();}row["output"]=match id{4=>json!({"type":"number","minimum":-8.00001,"maximum":8.00001}),7|10=>json!({"type":"array","minItems":4,"maxItems":4,"items":{"type":"number","minimum":0,"maximum":1.00001}}),9=>json!({"type":"object","required":["v","sample_rate","held","proposals","applied"],"additionalProperties":false,"properties":{"v":{"type":"integer","minimum":1,"maximum":1},"sample_rate":{"type":"integer","minimum":48000,"maximum":48000},"held":{"type":"integer","minimum":0,"maximum":MAX},"proposals":{"type":"array","maxItems":MAX,"items":{"type":"array","minItems":4,"maxItems":4,"prefixItems":[{"type":"integer","minimum":0,"maximum":LIMIT},{"type":"integer","minimum":1,"maximum":5},{"type":"integer","minimum":0,"maximum":144000},{"type":"boolean"}]}},"applied":{"type":"boolean"}}}),11=>json!({"type":"integer","minimum":0,"maximum":54000}),12=>json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"number","minimum":-23000,"maximum":23000}}),13=>json!({"type":"number","minimum":0,"maximum":23}),1=>json!({"type":"string","minLength":64,"maxLength":64}),3=>json!({"type":"number","minimum":0,"maximum":1.00001}),_=>unreachable!()};}
 ops
 }

pub fn executable_digest()->Result<String>{key(&(4u32,executable(),"backward-json-pointer-v1","shared-input-v1","session-cache-v1"))}
/// Strict validator for the finite schema subset emitted by executable().
pub fn validate_value(s:&Value,v:&Value)->Result<()>{
 let bad=||err("Executable schema constraint violated");
 match s["type"].as_str(){
 Some("number")|Some("integer")=>{let n=v.as_f64().filter(|x|x.is_finite()).ok_or_else(bad)?;if s["type"]=="integer"&&v.as_u64().is_none(){return Err(bad())}if s["minimum"].as_f64().is_some_and(|x|n<x)||s["maximum"].as_f64().is_some_and(|x|n>x){return Err(bad())}},
 Some("string")=>{let t=v.as_str().ok_or_else(bad)?;if s["enum"].as_array().is_some_and(|a|!a.contains(v))||s["minLength"].as_u64().is_some_and(|n|(t.chars().count() as u64)<n)||s["maxLength"].as_u64().is_some_and(|n|(t.chars().count() as u64)>n){return Err(bad())}},
 Some("boolean")=>{if !v.is_boolean(){return Err(bad())}},
 Some("array")=>{let a=v.as_array().ok_or_else(bad)?;if s["minItems"].as_u64().is_some_and(|n|(a.len() as u64)<n)||s["maxItems"].as_u64().is_some_and(|n|(a.len() as u64)>n){return Err(bad())}if let Some(p)=s["prefixItems"].as_array(){if a.len()!=p.len(){return Err(bad())}for(x,y)in p.iter().zip(a){validate_value(x,y)?}}else if let Some(i)=s.get("items"){for y in a{validate_value(i,y)?}}},
 Some("object")=>{let a=v.as_object().ok_or_else(bad)?;let p=s["properties"].as_object().ok_or_else(bad)?;if let Some(r)=s["required"].as_array(){for k in r{if !a.contains_key(k.as_str().ok_or_else(bad)?){return Err(bad())}}}for(k,y)in a{if let Some(x)=p.get(k){validate_value(x,y)?}else if s["additionalProperties"]==false{return Err(bad())}}},
 _=>return Err(err("Unsupported executable schema type"))
 }Ok(())
}
#[cfg(test)]mod executable_tests{use super::*;#[test]fn complete_contracts(){let ops=executable();assert_eq!(ops.as_array().unwrap().len(),9);for o in ops.as_array().unwrap(){assert!(o["args"].is_object()&&o["output"].is_object()&&o["formula"].is_string());assert_eq!(o["mutates"],false);}assert_eq!(executable_digest().unwrap().len(),64);}
#[test]fn strict_schema(){let ops=executable();let s=&ops[0]["args"];assert!(validate_value(s,&json!([0,1,0.5])).is_ok());assert!(validate_value(s,&json!([0,1,2])).is_err());assert!(validate_value(s,&json!([0,1])).is_err());assert!(validate_value(&editorial_schema(),&json!({"style":"music","events":[]})).is_err());}}

pub fn executable_negotiate(digest:&str,ids:&[u16])->Result<Value>{
 if digest!=executable_digest()?||ids.is_empty()||ids.len()>32{return Err(err("Invalid capability request or stale catalog"))}
 let ops=executable();let a=ops.as_array().unwrap();let mut seen=HashSet::new();
 if ids.iter().any(|id|!seen.insert(*id)){return Err(err("Duplicate requested capability"))}
 let rows:Vec<_>=ids.iter().map(|id|{let op=a.iter().find(|o|o["id"].as_u64()==Some(*id as u64));match op{Some(o)=>json!([id,true,o["owner"],"cpu"]),None=>json!([id,false,null,"unavailable"])}}).collect();
 Ok(json!({"digest":digest,"capabilities":rows,"mutates":false,"gpu_certified":false}))
}
#[cfg(test)]mod capability_tests{use super::*;#[test]fn executable_only(){let d=executable_digest().unwrap();let r=executable_negotiate(&d,&[1,3,5,13]).unwrap();assert_eq!(r["capabilities"][0][1],true);assert_eq!(r["capabilities"][2][1],false);assert!(executable_negotiate(&d,&[1,1]).is_err());assert!(executable_negotiate("bad",&[1]).is_err());}}
