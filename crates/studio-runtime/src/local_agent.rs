//! Local, bounded editorial batch. The same pure kernel serves CLI and MCP.
use crate::Result;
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
fn schema()->Value{crate::agent_contract::editorial_schema()}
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

 fn executable()->Value{crate::agent_contract::executable()}
 fn contract_digest()->Result<String>{crate::agent_contract::executable_digest()}
 pub fn discover(args:Value)->Result<Value>{
 #[derive(Deserialize)]#[serde(deny_unknown_fields)]struct Query{#[serde(default)]known:Option<String>,#[serde(default)]id:Option<u16>}
 let q:Query=serde_json::from_value(args)?;let digest=contract_digest()?;
 let all=executable();let ops=all.as_array().unwrap();if q.id.is_some_and(|id|!ops.iter().any(|o|o["id"].as_u64()==Some(id as u64))){return Err("Unknown executable operation".into())}
 if q.known.as_deref()==Some(digest.as_str())&&q.id.is_none(){return Ok(json!({"v":4,"digest":digest,"unchanged":true}))}
 let selected:Vec<_>=ops.iter().filter(|o|q.id.is_none_or(|id|o["id"].as_u64()==Some(id as u64))).collect();
 Ok(json!({"v":4,"digest":digest,"operations":selected,"max_calls":32,"mutates":false,"references":"$ref:[earlier_call_index,JSON_pointer_to_value]","select":"optional array of call indices","inputs":"shared named arguments; reference with {$arg:name}","session_cache":{"entries":128,"serialized_bytes":1048576,"scope":"stdio process; successful pure computations only"}}))
 }
 fn execute_one(id:u16,args:Value)->Result<Value>{static CATALOG:std::sync::OnceLock<Value>=std::sync::OnceLock::new();let catalog=CATALOG.get_or_init(executable);let op=catalog.as_array().unwrap().iter().find(|o|o["id"].as_u64()==Some(id as u64)).ok_or("Operation unavailable; no writes permitted")?;crate::agent_contract::validate_value(&op["args"],&args)?;let result=dispatch(id,args)?;crate::agent_contract::validate_value(&op["output"],&result)?;Ok(result)}
 fn dispatch(id:u16,args:Value)->Result<Value>{match id{
 1=>{use sha2::{Sha256,Digest};let bytes:Vec<u8>=args.as_array().unwrap().iter().map(|v|v.as_u64().unwrap() as u8).collect();Ok(json!(format!("{:x}",Sha256::digest(&bytes))))},
 3=>{let a=args.as_array().unwrap();let style=match a[0].as_str().unwrap(){"music"=>Style::MusicVideo,"dialogue"=>Style::Dialogue,"cine"=>Style::Cinematic,"product"=>Style::Product,_=>return Err("Unknown style".into())};let c=Context{sample:0,rhythm:a[1].as_f64().unwrap() as f32,accent:a[2].as_f64().unwrap() as f32,scene:a[3].as_f64().unwrap() as f32,motion:0.,speech:false,locked:false};Ok(json!(qt::decide(c,style,None).score))},
 4=>{let a=args.as_array().filter(|a|a.len()==3).ok_or("Expected [a,b,t]")?;let mut n=[0f64;3];for(i,v)in a.iter().enumerate(){n[i]=v.as_f64().filter(|v|v.is_finite()).ok_or("Invalid scalar")?;}if !(-8.0..=8.0).contains(&n[0])||!(-8.0..=8.0).contains(&n[1])||!(0.0..=1.0).contains(&n[2]){return Err("Scalar outside bounds".into())}
 let ease=[0.25,0.1,0.25,1.];let k=douno_motion_graphics::Scalar::Animated(vec![douno_motion_graphics::Key{frame:0,value:n[0] as f32,bezier:ease},douno_motion_graphics::Key{frame:1,value:n[1] as f32,bezier:ease}]);Ok(json!(k.at(n[2])))},
 7=>{let a=args.as_array().filter(|a|a.len()==2).ok_or("Expected two RGB buffers")?;let read=|v:&Value|->Result<Vec<u8>>{let a=v.as_array().filter(|a|(3..=12288).contains(&a.len())&&a.len()%3==0).ok_or("RGB budget or alignment")?;a.iter().map(|v|v.as_u64().and_then(|x|u8::try_from(x).ok()).ok_or_else(||"Invalid RGB byte".into())).collect()};let x=read(&a[0])?;let y=read(&a[1])?;let e=qt::visual(&x,&y).ok_or("RGB size mismatch")?;Ok(json!([e.luminance_change,e.motion_proxy,e.histogram_change,e.scene]))},
 9=>batch(args),
 10=>{let a=args.as_array().filter(|a|a.len()==2).ok_or("Expected two RGBA values")?;let read=|v:&Value|->Result<[f32;4]>{let a=v.as_array().filter(|a|a.len()==4).ok_or("Expected RGBA")?;let mut p=[0f32;4];for(i,x)in a.iter().enumerate(){p[i]=x.as_f64().filter(|x|x.is_finite()&&(0.0..=1.0).contains(x)).ok_or("RGBA outside bounds")? as f32;}if p[..3].iter().any(|x|*x>p[3]){return Err("RGBA must be premultiplied".into())}Ok(p)};Ok(json!(douno_motion_graphics::geometry::over(read(&a[0])?,read(&a[1])?)))},
 11=>{let sample=args.as_u64().filter(|x|*x<=LIMIT).ok_or("Sample outside bounds")?;Ok(json!((sample+800)/1600))},
 12=>{let a=args.as_array().ok_or("Expected geometry arguments")?;let point=|v:&Value|->[f32;2]{[v[0].as_f64().unwrap() as f32,v[1].as_f64().unwrap() as f32]};Ok(json!(douno_motion_graphics::geometry::local(point(&a[0]),point(&a[1]),point(&a[2]),a[3].as_f64().unwrap() as f32)))},
 13=>{let a=args.as_array().ok_or("Expected segment arguments")?;let point=|v:&Value|->[f32;2]{[v[0].as_f64().unwrap() as f32,v[1].as_f64().unwrap() as f32]};Ok(json!(douno_motion_graphics::geometry::segment(point(&a[0]),point(&a[1]),point(&a[2]))))},
 _=>Err("Operation unavailable; no writes permitted".into())}}
 // References are backward-only; failed producers cannot feed consumers.
 fn resolve_refs(v:Value,map:&[usize],results:&[Value],inputs:&std::collections::BTreeMap<String,Value>,depth:u8,budget:&mut usize)->Result<Value>{
 if depth>24{return Err("Reference nesting limit".into())}
 // Charge every visited node and every cloned reference before accumulating.
 *budget=budget.checked_sub(1).ok_or("Resolved argument budget")?;
 match v{
 Value::Object(mut o) if o.contains_key("$arg")=>{if o.len()!=1{return Err("Shared reference must be sole field".into())}let name=o.remove("$arg").unwrap();let v=inputs.get(name.as_str().ok_or("Invalid shared input name")?).ok_or("Unknown shared input")?;let size=serde_json::to_vec(v)?.len();*budget=budget.checked_sub(size).ok_or("Resolved argument budget")?;Ok(v.clone())},
 Value::Object(mut o) if o.contains_key("$ref")=>{if o.len()!=1{return Err("Reference must be sole field".into())}let r=o.remove("$ref").unwrap();let a=r.as_array().filter(|a|a.len()==2).ok_or("Invalid reference")?;let i=a[0].as_u64().and_then(|x|usize::try_from(x).ok()).ok_or("Invalid call index")?;let ptr=a[1].as_str().filter(|s|s.len()<=256&&(s.is_empty()||s.starts_with('/'))).ok_or("Invalid JSON pointer")?;let j=*map.get(i).ok_or("Reference must target earlier call")?;let row=&results[j];if row[1]!=true{return Err("Dependency failed".into())}let value=row[2].pointer(ptr).ok_or("Missing result path")?;let size=serde_json::to_vec(value)?.len();*budget=budget.checked_sub(size).ok_or("Resolved argument budget")?;Ok(value.clone())},
 Value::Object(o)=>{let mut out=serde_json::Map::new();for(k,v)in o{out.insert(k,resolve_refs(v,map,results,inputs,depth+1,budget)?);}Ok(Value::Object(out))},
 Value::Array(a)=>Ok(Value::Array(a.into_iter().map(|v|resolve_refs(v,map,results,inputs,depth+1,budget)).collect::<Result<Vec<_>>>()?)),
 other=>Ok(other)
 }}
 #[derive(Default)]pub(crate) struct SessionCache{entries:std::collections::VecDeque<(String,Value,usize)>,bytes:usize}
 impl SessionCache{
 fn get(&self,k:&str)->Option<Value>{self.entries.iter().find(|(key,_,_)|key==k).map(|(_,v,_)|v.clone())}
 fn put(&mut self,k:String,v:Value)->Result<()>{let n=serde_json::to_vec(&v)?.len()+k.len();if n>1048576{return Ok(())}while self.entries.len()>=128||self.bytes+n>1048576{if let Some((_,_,size))=self.entries.pop_front(){self.bytes-=size;}else{break}}self.bytes+=n;self.entries.push_back((k,v,n));Ok(())}
 }
 pub fn compact(args:Value)->Result<Value>{compact_session(args,&mut SessionCache::default())}
 pub(crate) fn compact_session(args:Value,cache:&mut SessionCache)->Result<Value>{
 #[derive(Deserialize)]#[serde(deny_unknown_fields)]struct Packet{digest:String,calls:Vec<(u16,Value)>,#[serde(default)]select:Option<Vec<usize>>,#[serde(default)]inputs:std::collections::BTreeMap<String,Value>}
 let packet_bytes=serde_json::to_vec(&args)?.len();let p:Packet=serde_json::from_value(args)?;if p.digest!=contract_digest()?{return Err("Executable catalog changed; discover again".into())}if !(1..=32).contains(&p.calls.len()){return Err("Call budget".into())}
 if p.inputs.len()>32||p.inputs.keys().any(|k|k.is_empty()||k.len()>32||!k.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'))||serde_json::to_vec(&p.inputs)?.len()>131072{return Err("Shared input budget or name".into())}
 if p.select.as_ref().is_some_and(|s|s.len()>32||s.iter().any(|i|*i>=p.calls.len())){return Err("Invalid selection".into())}
 let mut seen=std::collections::BTreeMap::<String,usize>::new();let mut results=Vec::new();let mut map=Vec::new();let mut errors=0;let mut blocked=0;let mut reused=0;let mut executed=0;let mut session_hits=0;let mut expanded_arg_bytes=0usize;let mut unique_arg_bytes=0usize;
 for(id,args)in p.calls{
 let mut budget=262144usize;
 let args=match resolve_refs(args,&map,&results,&p.inputs,0,&mut budget){Ok(v)=>v,Err(e)=>{blocked+=1;map.push(results.len());results.push(json!([id,false,e.to_string()]));continue}};
 let arg_bytes=serde_json::to_vec(&args)?.len();if arg_bytes>262144{return Err("Resolved argument size limit".into())}expanded_arg_bytes+=arg_bytes;
 let k=crate::key(&(&p.digest,id,&args))?;if let Some(i)=seen.get(&k){map.push(*i);reused+=1;continue}
 unique_arg_bytes+=arg_bytes;
 let row=if let Some(v)=cache.get(&k){session_hits+=1;json!([id,true,v])}else{executed+=1;match execute_one(id,args){Ok(v)=>{cache.put(k.clone(),v.clone())?;json!([id,true,v])},Err(e)=>{errors+=1;json!([id,false,e.to_string()])}}};let i=results.len();seen.insert(k,i);map.push(i);results.push(row);
 }
 let mut out=if let Some(s)=p.select{let selected:Vec<_>=s.iter().map(|i|json!([i,&results[map[*i]]])).collect();json!({"v":4,"selected":selected,"errors":errors,"blocked":blocked,"reused":reused,"executed":executed,"applied":false})}else{json!({"v":4,"map":map,"results":results,"errors":errors,"blocked":blocked,"reused":reused,"executed":executed,"applied":false})};
 out["session_hits"]=json!(session_hits);
 out["metrics"]=json!({"packet_bytes":packet_bytes,"expanded_arg_bytes":expanded_arg_bytes,"unique_arg_bytes":unique_arg_bytes,"avoided_arg_bytes":expanded_arg_bytes-unique_arg_bytes});
 if serde_json::to_vec(&out)?.len()>262144{return Err("Response budget exceeded".into())}Ok(out)
 }
 #[cfg(test)]mod compact_tests{use super::*;
 #[test]fn reuse_and_isolate(){let d=contract_digest().unwrap();let x=compact(json!({"digest":d,"calls":[[4,[0,1,0.5]],[7,[[0,0,0],[255,255,255]]],[4,[0,1,0.5]],[5,{}]]})).unwrap();assert_eq!(x["map"],json!([0,1,0,2]));assert_eq!(x["errors"],1);assert_eq!(x["results"][0][1],true);assert!(x["results"][1][2][3].as_f64().unwrap()>0.95);}
 #[test]fn catalog_identity(){let d=contract_digest().unwrap();assert_eq!(discover(json!({"known":d})).unwrap()["unchanged"],true);assert!(compact(json!({"digest":"wrong","calls":[[4,[0,1,0]]]})).is_err());}
 #[test]fn bounds_and_endpoints(){assert_eq!(execute_one(4,json!([0,1,0])).unwrap(),json!(0.0));assert_eq!(execute_one(4,json!([0,1,1])).unwrap(),json!(1.0));assert!(execute_one(4,json!([0,1,2])).is_err());assert!(execute_one(7,json!([[0,0,0],[0,0,0,0,0,0]])).is_err());}
 }
pub(crate) fn negotiation(args:Value)->Result<Value>{#[derive(Deserialize)]#[serde(deny_unknown_fields)]struct N{digest:String,ids:Vec<u16>}let n:N=serde_json::from_value(args)?;crate::agent_contract::executable_negotiate(&n.digest,&n.ids)}
fn tools()->Value{json!({"tools":[
{"name":"negotiate_compact","description":"Check available read-only CPU operations against catalog digest. No GPU or write authorization.","inputSchema":{"type":"object","additionalProperties":false,"required":["digest","ids"],"properties":{"digest":{"type":"string"},"ids":{"type":"array","minItems":1,"maxItems":32,"uniqueItems":true,"items":{"type":"integer","minimum":1,"maximum":65535}}}},"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}},
{"name":"editorial_batch","description":"Propose local edits from ordered 48 kHz sample events. No writes. Rows: sample, material (1 cut,2 dissolve,3 slide,4 color pulse,5 lower third), duration samples, sound accent.","inputSchema":schema(),"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}},
{"name":"discover_compact","description":"Discover executable operations by ID, or send known digest for unchanged response.","inputSchema":{"type":"object","additionalProperties":false,"properties":{"known":{"type":"string"},"id":{"type":"integer","minimum":1,"maximum":65535}}},"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}},
{"name":"execute_compact","description":"Read-only batch of up to 32 [operation ID,args] pairs. Discover first. Use backward references and optional select to return only final results. Result map indexes unique results [id,ok,value].","inputSchema":{"type":"object","additionalProperties":false,"required":["digest","calls"],"properties":{"digest":{"type":"string"},"calls":{"type":"array","minItems":1,"maxItems":32,"items":{"type":"array","minItems":2,"maxItems":2,"prefixItems":[{"type":"integer"},{}]}},"select":{"type":"array","maxItems":32,"items":{"type":"integer","minimum":0,"maximum":31}},"inputs":{"type":"object","maxProperties":32}}},"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}}
]})}

 // Scope is selected by the local operator at startup, never by RPC arguments.
 struct ProjectScope{journal:std::path::PathBuf,allow_edits:bool,pending:Option<(String,crate::commands::Request)>}
 impl ProjectScope{
 fn open(path:&std::path::Path,allow_edits:bool)->Result<Self>{let journal=std::fs::canonicalize(path)?;crate::commands::status(&journal)?;Ok(Self{journal,allow_edits,pending:None})}
 fn path(&self)->Result<&std::path::Path>{if std::fs::canonicalize(&self.journal)?!=self.journal{return Err("Journal scope changed".into())}Ok(&self.journal)}
 fn status(&self,args:Value)->Result<Value>{
 if args!=json!({}){return Err("Expected empty arguments".into())}
 let view=crate::commands::view(self.path()?)?;
 use douno_core::project_v2::Source;
 let tracks:Vec<_>=view.document.sequence.tracks.iter().map(|t|json!({"id":t.id,"role":t.role,"items":t.items.iter().map(|i|json!([i.id,i.timeline.start.ticks,i.timeline.end_exclusive.ticks,i.locked,match &i.source{Source::Media(sha)|Source::Loop(sha)=>json!(sha),Source::Composition(id)=>json!(format!("comp:{id}"))},i.source_range.start.ticks,i.effects.len()])).collect::<Vec<_>>()})).collect();
 let out=json!({"status":view.status,"frames":view.document.sequence.frames,"tracks":tracks,"item_columns":["id","start_frame","end_frame","locked","source_sha256","source_start","effects_n"],"writes_enabled":self.allow_edits,"contrato":douno_core::mcp_contract::digest(),"contrato_v":douno_core::mcp_contract::CONTRACT_V});
 if serde_json::to_vec(&out)?.len()>131072{return Err("Project summary exceeds budget".into())}Ok(out)
 }
 fn preview(&mut self,args:Value)->Result<Value>{
 self.pending=None;
 if serde_json::to_vec(&args)?.len()>262144{return Err("Edit request budget".into())}
 let request:crate::commands::Request=serde_json::from_value(args)?;
 check_edit(&request)?;
 let status=crate::commands::status(self.path()?)?;
 if status.revision!=request.expected_revision{return Err("Stale project revision".into())}
 let receipt=crate::commands::preview(self.path()?,&request)?;
 // previous_sha256 del recibo es la cadena de eventos del journal,
 // no el hash del documento: compararlo con document_sha256 solo
 // coincidia en revision 0 y rompia todo preview posterior.
 if receipt.revision!=request.expected_revision.checked_add(1).ok_or("Revision overflow")?||receipt.document_sha256==status.document_sha256{return Err("Preview revision mismatch".into())}
 let token=crate::key(&(&request,&receipt))?;
 if self.allow_edits{self.pending=Some((token.clone(),request));}
 Ok(json!({"receipt":receipt,"preview_token":token,"applied":false,"writes_enabled":self.allow_edits}))
 }
 fn commit(&mut self,args:Value)->Result<Value>{
 if !self.allow_edits{return Err("Local operator did not enable edits".into())}
 #[derive(Deserialize)]#[serde(deny_unknown_fields)]struct Approval{preview_token:String}
 let a:Approval=serde_json::from_value(args)?;
 let (token,request)=self.pending.take().ok_or("Preview required in this session")?;
 if token!=a.preview_token{return Err("Preview token mismatch; preview again".into())}
 let receipt=crate::commands::commit(self.path()?,request)?;
 Ok(json!({"receipt":receipt,"applied":true}))
 }
 }
 fn check_edit(r:&crate::commands::Request)->Result<()>{
 use crate::commands::{Action,Edit};
 match &r.change{Action::Undo|Action::Redo=>Ok(()),Action::Edit{ops} if !ops.is_empty()&&ops.len()<=douno_core::mcp_contract::MAX_OPS&&!ops.iter().any(|o|matches!(o,Edit::RegisterMedia{..}|Edit::ReplaceWithDerivative{..}))=>Ok(()),_=>Err("Only 1-64 native edit operations, undo or redo; media registration/derivative remains a local operator action (ed.media operador)".into())}
 }
 /// Catalogo unico del contrato compartido (mismo que sirve el
 /// puente ECAP): ops por departamento con permiso y superficie
 /// ejecutable, rangos de parametros, programas de color y reglas
 /// lock/undo/redo. Compacto: filas, sin prosa repetida.
 pub fn contract_catalog()->Value{
  use douno_core::mcp_contract as mc;
  json!({"v":mc::CONTRACT_V,"digest":mc::digest(),
   "limites":{"max_ops":mc::MAX_OPS,"max_frame":mc::MAX_FRAME,"max_id_chars":mc::MAX_ID_CHARS,"max_text_chars":mc::MAX_TEXT_CHARS,"max_nums":mc::MAX_NUMS,"perception_lv":mc::MAX_PERCEPTION_LV,"pixel_frames":mc::MAX_PIXEL_FRAMES,"audio_excerpt_s":mc::MAX_AUDIO_EXCERPT_S,"source_sha256":mc::SOURCE_SHA256_PATTERN},
   "op_cols":["code","dept","permiso","reversible","puente","nativo","frontera"],
   "ops":mc::OPS.iter().map(|o|json!([o.code,o.dept,o.perm.as_str(),o.reversible,o.puente,o.nativo,o.why])).collect::<Vec<_>>(),
   "param_cols":["domain","name","min","max","unit"],
   "params":mc::PARAM_SPECS.iter().map(|(d,n,lo,hi,u)|json!([d,n,lo,hi,u])).collect::<Vec<_>>(),
   "color_programs":mc::COLOR_PROGRAMS.iter().map(|(d,r)|json!([d,r])).collect::<Vec<_>>(),
   "reglas":mc::JOURNAL_RULES.iter().map(|(k,v)|json!([k,v])).collect::<Vec<_>>(),
   "percepcion":mc::PERCEPTION_LEVELS.iter().map(|(k,v)|json!([k,v])).collect::<Vec<_>>()})
 }
 fn project_tools(scope:Option<&ProjectScope>)->Value{
 let mut out=tools();if let Some(s)=scope{let a=out["tools"].as_array_mut().unwrap();
 a.push(json!({"name":"project_catalog","description":"Catalogo unico MCP compartido con el puente ECAP: ops por departamento (ed/co/au/mo/vx/d3/ex), permiso, superficie ejecutable o abstencion nombrada, rangos, color sdr|hdr|hdr_advanced, reglas lock/undo/redo y digest del contrato.","inputSchema":{"type":"object","additionalProperties":false},"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}}));
 a.push(json!({"name":"project_status","description":"Read bound journal revision and track items as compact rows [id,start,end,locked,source_sha256,source_start,effects_n], undo/redo depths and contract digest. No file paths accepted.","inputSchema":{"type":"object","additionalProperties":false},"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}}));
 a.push(json!({"name":"project_perception","description":"Percepcion selectiva lv0..6 del journal ligado: estructura/cortes, loudness+beats medidos de extracto renderizado, frames representativos con pixeles/scopes del proof real, entidades desde titulos/efectos reales, transcripcion solo desde cues existentes; sin insumo, abstencion nombrada en abs[].","inputSchema":{"type":"object","additionalProperties":false,"required":["lv"],"properties":{"lv":{"type":"integer","minimum":0,"maximum":6},"tgt":{"type":"string","maxLength":128},"at":{"type":"integer","minimum":0,"maximum":432000}}},"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}}));
 let id=json!({"type":"string","minLength":1,"maxLength":128});let frame=json!({"type":"integer","minimum":0,"maximum":432000});let delta=json!({"type":"integer","minimum":-432000,"maximum":432000});
 let sha=json!({"type":"string","pattern":"^[a-fA-F0-9]{64}$"});
 let typed=|desc:&str|json!({"type":["object","null"],"description":desc});
 let op=|name:&str,fields:Vec<(&str,Value)>|{let mut props=serde_json::Map::new();props.insert("op".into(),json!({"const":name,"type":"string"}));let mut required=vec!["op"];for(k,v)in fields{props.insert(k.into(),v);required.push(k);}json!({"type":"object","additionalProperties":false,"required":required,"properties":props})};
 let grade=json!({"type":"object","required":["domain"],"properties":{"domain":{"enum":["sdr","hdr","hdr_advanced"]}},"description":"Typed native color program: sdr nodes<=32/output/lut_cube<=9^3; hdr exposure_milli_ev[-4000,4000]/keys/region; hdr_advanced +zone_milli_ev[3]x[-2000,2000]/saturation_ppm[0,2000000]. Runtime rejects unknown fields, invalid graph and out-of-range parameters."});
 let ops=vec![
  op("set_color_program",vec![("id",id.clone()),("source_sha256",sha.clone()),("program",grade)]),
  op("set_nodal_color",vec![("grafo",typed("grafo nodal de color de la secuencia o null"))]),
  op("set_color_pipeline",vec![("pipeline",typed("pipeline de color ACES/OCIO/HDR o null"))]),
  op("set_scene_program",vec![("program",typed("programa de escena 3D tipado o null"))]),
  op("set_mix",vec![("mezcla",typed("mezcla canonica: master/dialogue/music gains, strips, grafo de buses, layout stereo|5.1, o null"))]),
  op("set_subtitle_cues",vec![("cues",typed("{version:1,shift,cues:[{start,end,text}]} o null"))]),
  op("set_motion",vec![("id",id.clone()),("source_sha256",sha.clone()),("motion",typed("Motion tipado: zoom/x/y/rotation/opacity/exposure ppm-mdeg, channels con keyframes, stack fx"))]),
  op("set_roto_mask",vec![("id",id.clone()),("source_sha256",sha.clone()),("points_ppm",json!({"type":"array","minItems":3,"maxItems":64,"items":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":0,"maximum":1000000}}})),("feather_ppm",json!({"type":"integer","minimum":0,"maximum":250000}))]),
  op("set_transition",vec![("a",id.clone()),("b",id.clone()),("spec",typed("spec dissolve tipada o null"))]),
  op("index_marker",vec![("frame",frame.clone()),("text",json!({"type":["string","null"],"maxLength":4096}))]),
  op("create_title",vec![("id",id.clone()),("owner",id.clone()),("text",json!({"type":"string","maxLength":4096})),("start_frame",frame.clone()),("frames",frame.clone()),("font_sha256",sha.clone())]),
  op("set_title_text",vec![("id",id.clone()),("text",json!({"type":"string","maxLength":4096})),("template",id.clone())]),
  op("delete_title",vec![("id",id.clone())]),
  op("add_video_track",vec![("id",id.clone())]),op("add_dialogue_track",vec![("id",id.clone())]),
  op("insert_media",vec![("id",id.clone()),("asset",sha.clone()),("video_track",id.clone()),("dialogue_track",json!({"type":["string","null"]})),("start_frame",frame.clone()),("frames",frame.clone()),("source_start",json!({"type":"integer","minimum":0}))]),
  op("insert_audio",vec![("id",id.clone()),("asset",sha.clone()),("track",id.clone()),("start_frame",frame.clone()),("frames",frame.clone()),("source_start",json!({"type":"integer","minimum":0}))]),
  op("remove_media",vec![("id",id.clone())]),op("remove_audio",vec![("id",id.clone())]),
  op("move_video",vec![("id",id.clone()),("track",id.clone()),("start_frame",frame.clone())]),
  op("trim_video",vec![("id",id.clone()),("start_frame",frame.clone()),("end_frame",frame.clone())]),
  op("split_video",vec![("id",id.clone()),("at_frame",frame),("new_id",id.clone())]),
  op("slip_video",vec![("id",id.clone()),("delta_frames",delta.clone())]),
  op("roll_video",vec![("left",id.clone()),("right",id.clone()),("delta_frames",delta.clone())]),
  op("slide_video",vec![("id",id.clone()),("delta_frames",delta.clone())]),
  op("ripple_video",vec![("id",id.clone()),("delta_frames",delta)]),
  op("set_locked",vec![("id",id.clone()),("locked",json!({"type":"boolean"}))]),
  op("set_track_locked",vec![("track",id.clone()),("locked",json!({"type":"boolean"}))]),
  op("set_primitive_enabled",vec![("id",id),("enabled",json!({"type":"boolean"}))])];
 a.push(json!({"name":"project_preview","description":"Validate native journal edit (1-64 ops: edicion/color/audio/motion/vfx/3d/subtitulos) or undo/redo alone at expected revision. No project mutation. Lock changes are their own transaction; advanced trims individual; media registration is operator-only.","inputSchema":{"type":"object","additionalProperties":false,"required":["expected_revision","request_id","change"],"properties":{"expected_revision":{"type":"integer","minimum":0},"request_id":json!({"type":"string","minLength":1,"maxLength":128}),"change":{"oneOf":[{"type":"object","additionalProperties":false,"required":["action","ops"],"properties":{"action":{"type":"string","const":"edit"},"ops":{"type":"array","minItems":1,"maxItems":64,"items":{"oneOf":ops}}}},{"type":"object","additionalProperties":false,"required":["action"],"properties":{"action":{"type":"string","enum":["undo","redo"]}}}]}}},"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}}));
 a.push(json!({"name":"project_color_preview","description":"Measure actual SDR before/after frames and Filmcraft scopes for one proposed grade. Read only, bound journal.","inputSchema":{"type":"object","additionalProperties":false,"required":["request","frame"],"properties":{"request":{"type":"object"},"frame":{"type":"integer","minimum":0,"maximum":432000}}},"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}}));
 if s.allow_edits{a.push(json!({"name":"project_commit","description":"Apply exactly the last previewed transaction to the bound journal. Local operator explicitly enabled edits at startup. Stale revision rejected by native journal.","inputSchema":{"type":"object","additionalProperties":false,"required":["preview_token"],"properties":{"preview_token":{"type":"string","minLength":64,"maxLength":64}}},"annotations":{"readOnlyHint":false,"destructiveHint":true,"idempotentHint":false,"openWorldHint":false}}));}
 }out
 }
fn rpc_error(id:Value,code:i32,message:&str)->Value{json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})}
#[cfg(test)]fn handle(v:Value,state:&mut u8)->Option<Value>{handle_session(v,state,&mut SessionCache::default(),&mut None)}
fn handle_session(v:Value,state:&mut u8,cache:&mut SessionCache,scope:&mut Option<ProjectScope>)->Option<Value>{
 let id=v.get("id").cloned();if v["jsonrpc"]!="2.0"||!v["method"].is_string(){return Some(rpc_error(id.unwrap_or(Value::Null),-32600,"Invalid Request"))}
 let method=v["method"].as_str().unwrap();
 if method=="notifications/initialized"&&id.is_none(){if *state==1{*state=2;}return None}
 let id=id?;if !id.is_string()&&!id.is_i64()&&!id.is_u64(){return Some(rpc_error(Value::Null,-32600,"Invalid id"))}
 let result=match method{
 "initialize" if *state==0=>{if !v["params"]["protocolVersion"].is_string(){return Some(rpc_error(id,-32602,"Missing protocol version"))}*state=1;json!({"protocolVersion":VERSION,"capabilities":{"tools":{}},"serverInfo":{"name":"douno-local","version":"0.1.0"}})},
 "ping"=>json!({}),
 "tools/list" if *state==2=>project_tools(scope.as_ref()),
 "tools/call" if *state==2=>{let args=v["params"]["arguments"].clone();let call=match v["params"]["name"].as_str(){Some("editorial_batch")=>batch(args),Some("discover_compact")=>discover(args),Some("execute_compact")=>compact_session(args,cache),Some("negotiate_compact")=>negotiation(args),Some("project_catalog")=>if args!=json!({}){Err("Expected empty arguments".into())}else{Ok(contract_catalog())},Some("project_perception")=>scope.as_ref().ok_or_else(||"No bound journal".into()).and_then(|s|{#[derive(Deserialize)]#[serde(deny_unknown_fields)]struct Q{lv:u8,#[serde(default)]tgt:Option<String>,#[serde(default)]at:Option<u64>}let q:Q=serde_json::from_value(args)?;crate::mcp_percepcion::percepcion(s.path()?,q.lv,q.tgt.as_deref(),q.at)}),Some("project_status")=>scope.as_ref().ok_or_else(||"No bound journal".into()).and_then(|s|s.status(args)),Some("project_color_preview")=>scope.as_ref().ok_or_else(||"No bound journal".into()).and_then(|s|{#[derive(Deserialize)]#[serde(deny_unknown_fields)]struct Q{request:crate::commands::Request,frame:u64}let q:Q=serde_json::from_value(args)?;if serde_json::to_vec(&q.request)?.len()>65536{return Err("Grade request budget".into())}crate::sequence::color_preview(s.path()?,&q.request,q.frame,&crate::Runner::default())}),Some("project_preview")=>scope.as_mut().ok_or_else(||"No bound journal".into()).and_then(|s|s.preview(args)),Some("project_commit")=>scope.as_mut().ok_or_else(||"No bound journal".into()).and_then(|s|s.commit(args)),_=>return Some(rpc_error(id,-32602,"Unknown tool"))};match call{Ok(x)=>json!({"content":[{"type":"text","text":x.to_string()}],"isError":false}),Err(e)=>json!({"content":[{"type":"text","text":e.to_string()}],"isError":true})}},
 _=>return Some(rpc_error(id,-32601,"Method unavailable"))
 };
 Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
pub fn serve()->Result<()>{serve_inner(None)}
pub fn serve_scoped(path:&std::path::Path,allow_edits:bool)->Result<()>{serve_inner(Some(ProjectScope::open(path,allow_edits)?))}
fn serve_inner(mut scope:Option<ProjectScope>)->Result<()>{
 let stdin=io::stdin();let stdout=io::stdout();let mut input=stdin.lock();let mut output=stdout.lock();let mut state=0u8;let mut cache=SessionCache::default();
 loop{let mut line=Vec::new();let n=std::io::Read::take(&mut input,262145).read_until(b'\n',&mut line)?;if n==0{break}if n>262144||!line.ends_with(b"\n"){return Err("MCP line limit or incomplete message".into())}
 let response=match serde_json::from_slice(&line){Ok(v)=>handle_session(v,&mut state,&mut cache,&mut scope),Err(_)=>Some(rpc_error(Value::Null,-32700,"Parse error"))};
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
 let list=handle(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),&mut state).unwrap();assert_eq!(list["result"]["tools"].as_array().unwrap().len(),4);
 let args=json!({"digest":contract_digest().unwrap(),"calls":[[4,[0,1,0.5]],[4,[0,1,0.5]],[7,[[0,0,0],[255,255,255]]],[9,{"style":"music","events":[{"sample":48000,"rhythm":1,"accent":1,"scene":1,"motion":0,"protection":"clear","locked":false,"overlap":48000}]}]]});
 let direct=compact(args.clone()).unwrap();
 let wire=handle(json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"execute_compact","arguments":args}}),&mut state).unwrap();
 assert_eq!(wire["result"]["isError"],false);let decoded:Value=serde_json::from_str(wire["result"]["content"][0]["text"].as_str().unwrap()).unwrap();assert_eq!(decoded,direct);
 assert_eq!(direct["map"],json!([0,0,1,2]));assert_eq!(direct["results"][2][2]["proposals"][0][1],1);
}
#[test]fn bounded_and_no_mutation(){let d=contract_digest().unwrap();assert!(compact(json!({"digest":d,"calls":vec![json!([4,[0,1,0]]);33]})).is_err());let r=compact(json!({"digest":d,"calls":[[8,{}],[4,[0,1,0]]]})).unwrap();assert_eq!(r["results"][0][1],false);assert_eq!(r["results"][1][1],true);assert_eq!(r["applied"],false);}
}

#[cfg(test)]mod graph_tests{use super::*;
#[test]fn chain_and_select(){let d=contract_digest().unwrap();let v=compact(json!({"digest":d,"calls":[[7,[[0,0,0],[255,255,255]]],[9,{"style":"music","events":[{"sample":48000,"rhythm":1,"accent":1,"scene":{"$ref":[0,"/3"]},"motion":{"$ref":[0,"/1"]},"protection":"clear","locked":false,"overlap":48000}]}],[11,48000],[11,48000]],"select":[1,3]})).unwrap();assert_eq!(v["executed"],3);assert_eq!(v["reused"],1);assert_eq!(v["selected"][0][1][2]["proposals"][0][1],3);assert_eq!(v["selected"][1][1][2],30);assert!(v.get("results").is_none());}
#[test]fn dependency_failure_isolated(){let v=compact(json!({"digest":contract_digest().unwrap(),"calls":[[5,{}],[11,{"$ref":[0,""]}],[11,{"$ref":[3,""]}],[11,800]]})).unwrap();assert_eq!(v["errors"],1);assert_eq!(v["blocked"],2);assert_eq!(v["results"][3][2],1);}
#[test]fn math_and_contract(){assert_eq!(execute_one(10,json!([[0.5,0,0,0.5],[0,0,1,1]])).unwrap(),json!([0.5,0.,0.5,1.]));assert!(execute_one(10,json!([[1,0,0,0.5],[0,0,0,0]])).is_err());assert_eq!(execute_one(11,json!(799)).unwrap(),0);assert_eq!(execute_one(11,json!(800)).unwrap(),1);for row in executable().as_array().unwrap(){assert_eq!(row["formula"],crate::agent_contract::describe(row["id"].as_u64().unwrap() as u16).unwrap()["formula"]);}}
}

#[cfg(test)]mod shared_tests{use super::*;
#[test]fn shared_and_resolved_dedup(){let x=compact(json!({"digest":contract_digest().unwrap(),"inputs":{"p":[0,1]},"calls":[[12,[{"$arg":"p"},[0,0],[2,1],90]],[13,[{"$arg":"p"},[0,0],[1,0]]],[13,[[0,1],[0,0],[1,0]]]],"select":[0,2]})).unwrap();assert_eq!(x["reused"],1);assert_eq!(x["executed"],2);assert_eq!(x["selected"][1][1][2],json!(1.0));assert!((x["selected"][0][1][2][0].as_f64().unwrap()-0.5).abs()<1e-6);}
#[test]fn unknown_shared_blocks_only_consumer(){let x=compact(json!({"digest":contract_digest().unwrap(),"calls":[[11,{"$arg":"missing"}],[11,1600]]})).unwrap();assert_eq!(x["blocked"],1);assert_eq!(x["results"][1][2],1);}
#[test]fn rejects_nonpositive_geometry(){assert!(execute_one(12,json!([[0,0],[0,0],[0,1],0])).is_err());assert!(execute_one(13,json!([[0,0],[0,0],[9,0]])).is_err());}
}

#[cfg(test)]mod metrics_tests{use super::*;#[test]fn counts_actual_serialized_bytes(){let args=json!({"digest":contract_digest().unwrap(),"calls":[[11,48000],[11,48000]]});let size=serde_json::to_vec(&args).unwrap().len();let v=compact(args).unwrap();assert_eq!(v["metrics"]["packet_bytes"].as_u64(),Some(size as u64));assert_eq!(v["metrics"]["expanded_arg_bytes"],10);assert_eq!(v["metrics"]["unique_arg_bytes"],5);assert_eq!(v["metrics"]["avoided_arg_bytes"],5);}}

#[cfg(test)]mod session_tests{use super::*;
#[test]fn reuse_between_requests(){let mut c=SessionCache::default();let p=json!({"digest":contract_digest().unwrap(),"calls":[[1,[97,98,99]],[3,["music",1,1,1]],[11,48000]]});let a=compact_session(p.clone(),&mut c).unwrap();let b=compact_session(p,&mut c).unwrap();assert_eq!(a["executed"],3);assert_eq!(b["executed"],0);assert_eq!(b["session_hits"],3);assert_eq!(a["results"],b["results"]);assert_eq!(a["results"][0][2],"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");}
#[test]fn bounded_cache(){let mut c=SessionCache::default();for i in 0..200{c.put(i.to_string(),json!(i)).unwrap();}assert_eq!(c.entries.len(),128);assert!(c.get("0").is_none());assert_eq!(c.get("199"),Some(json!(199)));assert!(c.bytes<=1048576);}
#[test]fn errors_not_cached(){let mut c=SessionCache::default();let p=json!({"digest":contract_digest().unwrap(),"calls":[[5,{}]]});assert_eq!(compact_session(p.clone(),&mut c).unwrap()["errors"],1);assert_eq!(compact_session(p,&mut c).unwrap()["session_hits"],0);assert!(c.entries.is_empty());}
}

#[cfg(test)]mod scope_tests{use super::*;
#[test]fn no_implicit_write_tools(){let s=ProjectScope{journal:"unused".into(),allow_edits:false,pending:None};assert_eq!(project_tools(Some(&s))["tools"].as_array().unwrap().len(),9);assert_eq!(project_tools(None)["tools"].as_array().unwrap().len(),4);let mut s=s;assert!(s.commit(json!({"preview_token":"x"})).is_err());s.allow_edits=true;assert_eq!(project_tools(Some(&s))["tools"].as_array().unwrap().len(),10);assert!(s.commit(json!({"preview_token":"x"})).is_err());}
#[test]fn lock_changes_allowed_unified_contract(){let r:crate::commands::Request=serde_json::from_value(json!({"expected_revision":0,"request_id":"r","change":{"action":"edit","ops":[{"op":"set_locked","id":"x","locked":false}]}})).unwrap();assert!(check_edit(&r).is_ok());}
#[test]fn catalogo_compartido_y_schema_departamentos(){
 let cat=contract_catalog();assert_eq!(cat["digest"],json!(douno_core::mcp_contract::digest()));
 let codigos:Vec<&str>=cat["ops"].as_array().unwrap().iter().map(|o|o[0].as_str().unwrap()).collect();
 for c in ["au.mix","mo.motion","vx.matte","d3.scene","co.program","perception.get","ed.media"]{assert!(codigos.contains(&c),"falta {c}");}
 let scope=ProjectScope{journal:"unused".into(),allow_edits:true,pending:None};
 let tools=project_tools(Some(&scope));let texto=tools.to_string();
 for esperado in ["project_catalog","project_perception","set_mix","set_subtitle_cues","set_motion","set_scene_program","set_nodal_color","hdr_advanced","source_sha256","undo","432000"]{assert!(texto.contains(esperado),"schema sin {esperado}");}
 assert!(!texto.contains("54000"),"rango de frame divergente");
}
#[test]fn media_de_operador_rechazada_en_rpc(){
 let sha="a".repeat(64);
 for op in [json!({"op":"register_media","media":{"kind":"video","source_path":"x.mp4","source_sha256":sha,"media_path":"x.mp4","media_sha256":sha,"frames":30,"has_audio":true}}),
            json!({"op":"replace_with_derivative","id":"v:1","media":{"kind":"video","source_path":"x.mp4","source_sha256":sha,"media_path":"x.mp4","media_sha256":sha,"frames":30,"has_audio":true}})]{
  let r:crate::commands::Request=serde_json::from_value(json!({"expected_revision":0,"request_id":"r","change":{"action":"edit","ops":[op]}})).unwrap();
  assert!(check_edit(&r).is_err(),"media de operador debe rechazarse en RPC");
 }
 let r:crate::commands::Request=serde_json::from_value(json!({"expected_revision":0,"request_id":"r","change":{"action":"undo"}})).unwrap();
 assert!(check_edit(&r).is_ok());
}
}
