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
fn tools()->Value{json!({"tools":[{"name":"editorial_batch","description":"Propose local edits from ordered 48 kHz sample events. No writes. Rows: sample, material (1 cut,2 dissolve,3 slide,4 color pulse,5 lower third), duration samples, sound accent.","inputSchema":schema(),"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}}]})}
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
 "tools/call" if *state==2=>{if v["params"]["name"]!="editorial_batch"{return Some(rpc_error(id,-32602,"Unknown tool"))}match batch(v["params"]["arguments"].clone()){Ok(x)=>json!({"content":[{"type":"text","text":x.to_string()}],"isError":false}),Err(e)=>json!({"content":[{"type":"text","text":e.to_string()}],"isError":true})}},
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
