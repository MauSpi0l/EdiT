//! Local, bounded editorial batch. The same pure kernel serves CLI and MCP.
use douno_studio::Result;
use douno_audio_analysis::editorial::{self as qt,Action,Style,Context,Protection,Material};
use serde::Deserialize;
use serde_json::{json,Value};
use std::io::{self,BufRead,Write};
const MAX:usize=256;
const LIMIT:u64=86400000;
const VERSION:&str="2025-11-25";
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct Request{style:String,events:Vec<Event>}
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
struct Event{sample:u64,rhythm:f32,accent:f32,scene:f32,motion:f32,protection:String,locked:bool,overlap:u64}
fn schema()->Value{let unit=json!({"type":"number","minimum":0,"maximum":1});json!({"type":"object","additionalProperties":false,"required":["style","events"],"properties":{"style":{"type":"string","enum":["music","dialogue","cine","product"]},"events":{"type":"array","minItems":1,"maxItems":MAX,"items":{"type":"object","additionalProperties":false,"required":["sample","rhythm","accent","scene","motion","protection","locked","overlap"],"properties":{"sample":{"type":"integer","minimum":0,"maximum":LIMIT},"rhythm":unit,"accent":unit,"scene":unit,"motion":unit,"protection":{"type":"string","enum":["unknown","protected","clear"]},"locked":{"type":"boolean"},"overlap":{"type":"integer","minimum":0,"maximum":LIMIT}}}}}})}
pub fn batch(args:Value)->Result<Value>{
 let r:Request=serde_json::from_value(args)?;
 let style=match r.style.as_str(){"music"=>Style::MusicVideo,"dialogue"=>Style::Dialogue,"cine"=>Style::Cinematic,"product"=>Style::Product,_=>return Err("unknown style".into())};
 if r.events.is_empty()||r.events.len()>MAX{return Err("event budget".into())}
 let mut prev=None;let mut last=None;let mut decisions=Vec::new();let mut holds=0;
 for e in r.events{if e.sample>LIMIT||e.overlap>LIMIT||prev.is_some_and(|p|p>=e.sample)||[e.rhythm,e.accent,e.scene,e.motion].iter().any(|v|!v.is_finite()||!(0.0..=1.).contains(v)){return Err("invalid or unordered event".into())}prev=Some(e.sample);
 let protection=match e.protection.as_str(){"unknown"=>Protection::Unknown,"protected"=>Protection::Protected,"clear"=>Protection::Clear,_=>return Err("unknown protection state".into())};
 let p=qt::propose(Context{sample:e.sample,rhythm:e.rhythm,accent:e.accent,scene:e.scene,motion:e.motion,speech:false,locked:e.locked},style,last,protection,e.overlap);
 if p.decision.action==Action::Hold{holds+=1;continue}last=Some(e.sample);
 let material=match p.material{Material::None=>0,Material::HardCut=>1,Material::Dissolve=>2,Material::DirectionalSlide=>3,Material::ColorPulse=>4,Material::LowerThird=>5};
 decisions.push(json!([e.sample,material,p.duration_samples,p.sound_accent]));
 }
 Ok(json!({"v":1,"sample_rate":48000,"held":holds,"proposals":decisions,"applied":false}))
}

 // One executable catalog, separate from the larger descriptive registry.
 // IDs reuse the native registry; only these three operations are exposed here.
 fn executable()->Value{json!([
 {"id":4,"name":"motion.interpolate","args":{"type":"array","minItems":3,"maxItems":3,"prefixItems":[{"type":"number","minimum":-8,"maximum":8},{"type":"number","minimum":-8,"maximum":8},{"type":"number","minimum":0,"maximum":1}]},"result":"scalar; cubic ease [0.25,0.1,0.25,1]"},
 {"id":7,"name":"scene.compare","args":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"array","minItems":3,"maxItems":12288,"items":{"type":"integer","minimum":0,"maximum":255}}},"result":"[luma_delta,motion_proxy,histogram_delta,scene]; equal RGB24 buffers"},
 {"id":9,"name":"editorial.propose","args":schema(),"result":"editorial_batch v1"}
 ])}
 fn contract_digest()->Result<String>{douno_studio::key(&(1u32,executable()))}
 pub fn discover(args:Value)->Result<Value>{
 #[derive(Deserialize)]#[serde(deny_unknown_fields)]struct Query{#[serde(default)]known:Option<String>,#[serde(default)]id:Option<u16>}
 let q:Query=serde_json::from_value(args)?;let digest=contract_digest()?;
 let all=executable();let ops=all.as_array().unwrap();if q.id.is_some_and(|id|!ops.iter().any(|o|o["id"].as_u64()==Some(id as u64))){return Err("Unknown executable operation".into())}
 if q.known.as_deref()==Some(digest.as_str())&&q.id.is_none(){return Ok(json!({"v":1,"digest":digest,"unchanged":true}))}
 let selected:Vec<_>=ops.iter().filter(|o|q.id.is_none_or(|id|o["id"].as_u64()==Some(id as u64))).collect();
 Ok(json!({"v":1,"digest":digest,"operations":selected,"max_calls":32,"mutates":false}))
 }
 fn execute_one(id:u16,args:Value)->Result<Value>{match id{
 4=>{let a=args.as_array().filter(|a|a.len()==3).ok_or("Expected [a,b,t]")?;let mut n=[0f64;3];for(i,v)in a.iter().enumerate(){n[i]=v.as_f64().filter(|v|v.is_finite()).ok_or("Invalid scalar")?;}if !(-8.0..=8.0).contains(&n[0])||!(-8.0..=8.0).contains(&n[1])||!(0.0..=1.0).contains(&n[2]){return Err("Scalar outside bounds".into())}
 let ease=[0.25,0.1,0.25,1.];let k=douno_motion_graphics::Scalar::Animated(vec![douno_motion_graphics::Key{frame:0,value:n[0] as f32,bezier:ease},douno_motion_graphics::Key{frame:1,value:n[1] as f32,bezier:ease}]);Ok(json!(k.at(n[2])))},
 7=>{let a=args.as_array().filter(|a|a.len()==2).ok_or("Expected two RGB buffers")?;let read=|v:&Value|->Result<Vec<u8>>{let a=v.as_array().filter(|a|(3..=12288).contains(&a.len())&&a.len()%3==0).ok_or("RGB budget or alignment")?;a.iter().map(|v|v.as_u64().and_then(|x|u8::try_from(x).ok()).ok_or_else(||"Invalid RGB byte".into())).collect()};let x=read(&a[0])?;let y=read(&a[1])?;let e=qt::visual(&x,&y).ok_or("RGB size mismatch")?;Ok(json!([e.luminance_change,e.motion_proxy,e.histogram_change,e.scene]))},
 9=>batch(args),_=>Err("Operation unavailable; no writes permitted".into())}}
 pub fn compact(args:Value)->Result<Value>{
 #[derive(Deserialize)]#[serde(deny_unknown_fields)]struct Packet{digest:String,calls:Vec<(u16,Value)>}
 let p:Packet=serde_json::from_value(args)?;if p.digest!=contract_digest()?{return Err("Executable catalog changed; discover again".into())}if !(1..=32).contains(&p.calls.len()){return Err("Call budget".into())}
 let mut seen=std::collections::BTreeMap::<String,usize>::new();let mut results=Vec::new();let mut map=Vec::new();let mut errors=0;
 for(id,args)in p.calls{let k=douno_studio::key(&(id,&args))?;if let Some(i)=seen.get(&k){map.push(*i);continue}
 let row=match execute_one(id,args){Ok(v)=>json!([id,true,v]),Err(e)=>{errors+=1;json!([id,false,e.to_string()])}};let i=results.len();seen.insert(k,i);map.push(i);results.push(row);}
 let out=json!({"v":1,"map":map,"results":results,"errors":errors,"applied":false});if serde_json::to_vec(&out)?.len()>262144{return Err("Response budget exceeded".into())}Ok(out)
 }
 #[cfg(test)]mod compact_tests{use super::*;
 #[test]fn reuse_and_isolate(){let d=contract_digest().unwrap();let x=compact(json!({"digest":d,"calls":[[4,[0,1,0.5]],[7,[[0,0,0],[255,255,255]]],[4,[0,1,0.5]],[5,{}]]})).unwrap();assert_eq!(x["map"],json!([0,1,0,2]));assert_eq!(x["errors"],1);assert_eq!(x["results"][0][1],true);assert!(x["results"][1][2][3].as_f64().unwrap()>0.95);}
 #[test]fn catalog_identity(){let d=contract_digest().unwrap();assert_eq!(discover(json!({"known":d})).unwrap()["unchanged"],true);assert!(compact(json!({"digest":"wrong","calls":[[4,[0,1,0]]]})).is_err());}
 #[test]fn bounds_and_endpoints(){assert_eq!(execute_one(4,json!([0,1,0])).unwrap(),json!(0.0));assert_eq!(execute_one(4,json!([0,1,1])).unwrap(),json!(1.0));assert!(execute_one(4,json!([0,1,2])).is_err());assert!(execute_one(7,json!([[0,0,0],[0,0,0,0,0,0]])).is_err());}
 }
fn tools()->Value{json!({"tools":[
{"name":"editorial_batch","description":"Propose local edits from ordered 48 kHz sample events. No writes. Rows: sample, material (1 cut,2 dissolve,3 slide,4 color pulse,5 lower third), duration samples, sound accent.","inputSchema":schema(),"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}},
{"name":"discover_compact","description":"Discover executable operations by ID, or send known digest for unchanged response.","inputSchema":{"type":"object","additionalProperties":false,"properties":{"known":{"type":"string"},"id":{"type":"integer","minimum":1,"maximum":65535}}},"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}},
{"name":"execute_compact","description":"Read-only batch of up to 32 [operation ID,args] pairs. Discover first. Result map indexes unique results [id,ok,value]; repeated calls reuse results.","inputSchema":{"type":"object","additionalProperties":false,"required":["digest","calls"],"properties":{"digest":{"type":"string"},"calls":{"type":"array","minItems":1,"maxItems":32,"items":{"type":"array","minItems":2,"maxItems":2,"prefixItems":[{"type":"integer"},{}]}}}},"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}}
]})}
fn rpc_error(id:Value,code:i32,message:&str)->Value{json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})}
fn handle(v:Value,state:&mut u8)->Option<Value>{
 let id=v.get("id").cloned();if v["jsonrpc"]!="2.0"||!v["method"].is_string(){return Some(rpc_error(id.unwrap_or(Value::Null),-32600,"Invalid Request"))}
 let method=v["method"].as_str().unwrap();
 if method=="notifications/initialized"&&id.is_none(){if *state==1{*state=2;}return None}
 let id=id?;if !id.is_string()&&!id.is_i64()&&!id.is_u64(){return Some(rpc_error(Value::Null,-32600,"Invalid id"))}
 let result=match method{
 "initialize" if *state==0=>{if !v["params"]["protocolVersion"].is_string(){return Some(rpc_error(id,-32602,"Missing protocol version"))}*state=1;json!({"protocolVersion":VERSION,"capabilities":{"tools":{}},"serverInfo":{"name":"douno-local","version":"0.1.0"}})},
 "ping"=>json!({}),
 "tools/list" if *state==2=>tools(),
 "tools/call" if *state==2=>{let args=v["params"]["arguments"].clone();let call=match v["params"]["name"].as_str(){Some("editorial_batch")=>batch(args),Some("discover_compact")=>discover(args),Some("execute_compact")=>compact(args),_=>return Some(rpc_error(id,-32602,"Unknown tool"))};match call{Ok(x)=>json!({"content":[{"type":"text","text":x.to_string()}],"isError":false}),Err(e)=>json!({"content":[{"type":"text","text":e.to_string()}],"isError":true})}},
 _=>return Some(rpc_error(id,-32601,"Method unavailable"))
 };
 Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
pub fn serve()->Result<()>{
 let stdin=io::stdin();let stdout=io::stdout();let mut input=stdin.lock();let mut output=stdout.lock();let mut state=0u8;
 loop{let mut line=Vec::new();let n=std::io::Read::take(&mut input,262145).read_until(b'\n',&mut line)?;if n==0{break}if n>262144||!line.ends_with(b"\n"){return Err("MCP line limit or incomplete message".into())}
 let response=match serde_json::from_slice(&line){Ok(v)=>handle(v,&mut state),Err(_)=>Some(rpc_error(Value::Null,-32700,"Parse error"))};
 if let Some(v)=response{serde_json::to_writer(&mut output,&v)?;output.write_all(b"\n")?;output.flush()?;}
 }Ok(())
}
#[cfg(test)]mod tests{use super::*;fn event(sample:u64,protection:&str)->Value{json!({"sample":sample,"rhythm":1,"accent":1,"scene":1,"motion":0,"protection":protection,"locked":false,"overlap":48000})}
#[test]fn batch_protects_and_spaces(){let v=batch(json!({"style":"music","events":[event(0,"unknown"),event(48000,"clear"),event(48001,"clear"),event(96000,"clear")]})).unwrap();assert_eq!(v["held"],2);assert_eq!(v["proposals"].as_array().unwrap().len(),2);assert_eq!(v["applied"],false);}
#[test]fn rejects_unordered(){assert!(batch(json!({"style":"music","events":[event(1,"clear"),event(0,"clear")]})).is_err());}
#[test]fn lifecycle(){let mut s=0;let v=handle(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":VERSION}}),&mut s).unwrap();assert_eq!(v["result"]["protocolVersion"],VERSION);assert!(handle(json!({"jsonrpc":"2.0","method":"notifications/initialized"}),&mut s).is_none());let v=handle(json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"editorial_batch","arguments":{"style":"cine","events":[event(48000,"clear")]}}}),&mut s).unwrap();assert_eq!(v["result"]["isError"],false);}
}

#[cfg(test)]mod compact_rpc_tests{use super::*;
#[test]fn mixed_transport_matches_direct(){
 let mut state=0;handle(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":VERSION}}),&mut state).unwrap();
 handle(json!({"jsonrpc":"2.0","method":"notifications/initialized"}),&mut state);
 let list=handle(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),&mut state).unwrap();assert_eq!(list["result"]["tools"].as_array().unwrap().len(),3);
 let args=json!({"digest":contract_digest().unwrap(),"calls":[[4,[0,1,0.5]],[4,[0,1,0.5]],[7,[[0,0,0],[255,255,255]]],[9,{"style":"music","events":[{"sample":48000,"rhythm":1,"accent":1,"scene":1,"motion":0,"protection":"clear","locked":false,"overlap":48000}]}]]});
 let direct=compact(args.clone()).unwrap();
 let wire=handle(json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"execute_compact","arguments":args}}),&mut state).unwrap();
 assert_eq!(wire["result"]["isError"],false);let decoded:Value=serde_json::from_str(wire["result"]["content"][0]["text"].as_str().unwrap()).unwrap();assert_eq!(decoded,direct);
 assert_eq!(direct["map"],json!([0,0,1,2]));assert_eq!(direct["results"][2][2]["proposals"][0][1],1);
}
#[test]fn bounded_and_no_mutation(){let d=contract_digest().unwrap();assert!(compact(json!({"digest":d,"calls":vec![json!([4,[0,1,0]]);33]})).is_err());let r=compact(json!({"digest":d,"calls":[[8,{}],[4,[0,1,0]]]})).unwrap();assert_eq!(r["results"][0][1],false);assert_eq!(r["results"][1][1],true);assert_eq!(r["applied"],false);}
}
