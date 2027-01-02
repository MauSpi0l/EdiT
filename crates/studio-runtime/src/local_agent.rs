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
 struct ProjectScope{journal:std::path::PathBuf,allow_edits:bool,pending:Option<(String,crate::commands::Request)>,ecap_calls:u64,ecap_req_b:u64,ecap_resp_b:u64,ledger:douno_core::token_ledger::TokenLedger}
 impl ProjectScope{
 fn open(path:&std::path::Path,allow_edits:bool)->Result<Self>{let journal=std::fs::canonicalize(path)?;crate::commands::status(&journal)?;
 // Libro integral de tokens nativo (paridad con el puente):
 // persistido junto al journal, sobrevive a la sesion MCP.
 let ledger=std::fs::read(journal.join("token-ledger.json")).ok()
  .and_then(|b|serde_json::from_slice::<douno_core::token_ledger::TokenLedger>(&b).ok())
  .unwrap_or_else(||douno_core::token_ledger::TokenLedger::nuevo("proyecto","sesion-nativa"));
 Ok(Self{journal,allow_edits,pending:None,ecap_calls:0,ecap_req_b:0,ecap_resp_b:0,ledger})}
 fn guardar_ledger(&self){
  // Escritura atomica tmp+rename; si falla, el libro de sesion
  // sigue en memoria y budget.get lo declara en su nota.
  let destino=self.journal.join("token-ledger.json");
  let tmp=self.journal.join("token-ledger.json.tmp");
  if let Ok(b)=serde_json::to_vec(&self.ledger){
   if std::fs::write(&tmp,&b).is_ok(){let _=std::fs::rename(&tmp,&destino);}
  }
 }
 fn path(&self)->Result<&std::path::Path>{if std::fs::canonicalize(&self.journal)?!=self.journal{return Err("Journal scope changed".into())}Ok(&self.journal)}
 fn status(&self,args:Value)->Result<Value>{
 if args!=json!({}){return Err("Expected empty arguments".into())}
 let view=crate::commands::view(self.path()?)?;
 use douno_core::project_v2::Source;
 let tracks:Vec<_>=view.document.sequence.tracks.iter().map(|t|json!({"id":t.id,"name":t.name,"role":t.role,"items":t.items.iter().map(|i|json!([i.id,i.timeline.start.ticks,i.timeline.end_exclusive.ticks,i.locked,match &i.source{Source::Media(sha)|Source::Loop(sha)=>json!(sha),Source::Composition(id)=>json!(format!("comp:{id}"))},i.source_range.start.ticks,i.effects.len()])).collect::<Vec<_>>()})).collect();
 let params=crate::params_ecap::params(&view.document).unwrap_or_default();
 let selection=match params.get("proyecto|proyecto|selection"){Some(douno_core::ParamValue::Text{v})=>json!(v),_=>Value::Null};
 let playhead=match params.get("proyecto|proyecto|playhead"){Some(douno_core::ParamValue::Num{v})=>json!(*v as i64),_=>Value::Null};
 let out=json!({"status":view.status,"frames":view.document.sequence.frames,"selection":selection,"playhead":playhead,"tracks":tracks,"item_columns":["id","start_frame","end_frame","locked","source_sha256","source_start","effects_n"],"writes_enabled":self.allow_edits,"contrato":douno_core::mcp_contract::digest(),"contrato_v":douno_core::mcp_contract::CONTRACT_V});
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
 /// ECAP nativo: misma semántica que `edit_ecap` del puente
 /// (`douno_core::ecap`), journalada en el documento v2 en 1
 /// revisión. `{c,a,base_rev?,dry_run?}` o plan atómico
 /// `{ops:[{c,a}...],base_rev,dry_run?}` de mutaciones ECAP.
 /// Lecturas sin base_rev; mutaciones exigen base_rev actual y
 /// que el operador haya habilitado ediciones al arrancar
 /// (dry_run no). Abstención = ok:0,abst:1 sin revisión nueva,
 /// igual que el puente; nunca éxito fingido.
 fn ecap(&mut self,args:Value)->Result<Value>{
  use douno_core::ecap;
  let req_b=serde_json::to_vec(&args)?.len() as u64;
  if req_b>262144{return Err("ECAP request budget".into())}
  #[derive(Deserialize)]#[serde(deny_unknown_fields)]
  struct EcapOp{c:String,#[serde(default)]a:Value}
  #[derive(Deserialize)]#[serde(deny_unknown_fields)]
  struct EcapReq{#[serde(default)]c:Option<String>,#[serde(default)]a:Value,
   #[serde(default)]ops:Option<Vec<EcapOp>>,#[serde(default)]base_rev:Option<u64>,
   #[serde(default)]dry_run:bool}
  let req:EcapReq=serde_json::from_value(args)?;
  let view=crate::commands::view(self.path()?)?;
  let rev=view.status.revision;
  let params=crate::params_ecap::params(&view.document)?;
  let envolver=|c:&str,mut v:Value|->Value{
   v["v"]=json!(douno_core::mcp_contract::CONTRACT_V);
   v["contrato"]=json!(douno_core::mcp_contract::digest());
   v["c"]=json!(c);
   if v.get("r").is_none(){v["r"]=json!(rev);}
   v
  };
  let salida=|scope:&mut Self,c:&str,v:Value|->Result<Value>{
   let v=envolver(c,v);
   let resp_b=serde_json::to_vec(&v)?.len() as u64;
   scope.ecap_calls+=1;scope.ecap_req_b+=req_b;
   scope.ecap_resp_b+=resp_b;
   // Libro integral por fase, misma clasificacion que el puente.
   use douno_core::token_ledger::Fase;
   let fase=match c{"perception.get"=>Fase::PercepcionTexto,
    "budget.get"|"budget.usage"=>Fase::Reporte,_=>Fase::Ecap};
   scope.ledger.registrar_texto(fase,c,req_b,resp_b);
   scope.guardar_ledger();
   Ok(v)
  };
  // ---- plan atómico de mutaciones ECAP (1 revisión, como el puente)
  let lista:Vec<(String,Value)>=match (&req.c,&req.ops){
   (Some(c),None)=>vec![(c.clone(),if req.a.is_null(){json!({})}else{req.a.clone()})],
   (None,Some(ops)) if !ops.is_empty()&&ops.len()<=64=>
    ops.iter().map(|o|(o.c.clone(),if o.a.is_null(){json!({})}else{o.a.clone()})).collect(),
   _=>return Err("project_ecap: {c,a,base_rev?} o {ops:[{c,a}],base_rev}".into()),
  };
  let es_plan=req.ops.is_some();
  let c0=lista[0].0.clone();
  if lista.iter().any(|(_,a)|!a.is_object()){
   return salida(self,&c0,json!({"ok":0,"e":"a debe ser objeto"}));
  }
  // ---- lecturas de superficie (medición/journal/contadores)
  if !es_plan{
   let (c,a)=&lista[0];
   match c.as_str(){
    "perception.get"=>{
     let lv=ecap::arg_u64(a,&["lv","nivel"]).unwrap_or(0);
     if lv>6{return salida(self,c,json!({"ok":0,"e":"lv fuera de 0..6"}));}
     let tgt=ecap::arg_str(a,&["tgt","target"]);
     // Media b1 tambien via project_ecap: mismos opts/presupuesto
     // que project_perception; _media sube al nivel superior para
     // que tools/call lo emita como content blocks image/audio.
     let opts=crate::mcp_percepcion::MediaOpts{
      enabled:ecap::arg_bool(a,&["media"]).unwrap_or(true),
      bytes:ecap::arg_u64(a,&["media_bytes"]),
      frag_s:ecap::arg_u64(a,&["frag_s"])};
     if opts.bytes.is_some_and(|n|n>1048576)||opts.frag_s.is_some_and(|n|!(1..=8).contains(&n)){
      return salida(self,c,json!({"ok":0,"e":"media_bytes/frag_s fuera de presupuesto del contrato"}));}
     let mut v=crate::mcp_percepcion::percepcion(self.path()?,lv as u8,tgt,ecap::arg_u64(a,&["at"]),opts)?;
     let media=v.as_object_mut().and_then(|o|o.remove("_media"));
     let mut resp=json!({"ok":1,"percepcion":v});
     if let Some(media)=media{resp["_media"]=media;}
     return salida(self,c,resp);
    }
    "cap.require"=>{
     let Some(cod)=ecap::arg_str(a,&["c","cap","codigo"])else{
      return salida(self,c,json!({"ok":0,"e":"falta a.c (codigo)"}));};
     let cap=match douno_core::mcp_contract::op_spec(cod){
      Some(o)=>json!({"c":o.code,"dept":o.dept,"permiso":o.perm.as_str(),
       "rv":if o.reversible{1}else{0},"puente":o.puente,"nativo":o.nativo,
       "st":o.nativo,"lim":o.why,
       "alt":"project_catalog: catalogo unico + rangos + reglas; digest del contrato en contrato"}),
      None=>json!({"c":cod,"st":"desconocida","lim":"no esta en catalogo",
       "alt":"project_catalog: ops ed/co/au/mo/vx/d3/ex/jr/perc/ecap del contrato compartido"}),
     };
     return salida(self,c,json!({"ok":1,"cap":cap}));
    }
    "exec.log"=>{
     let mut v=crate::commands::historial(self.path()?,ecap::arg_u64(a,&["since","seq"]).unwrap_or(0))?;
     v["ok"]=json!(1);
     return salida(self,c,v);
    }
    "budget.get"=>{
     let limite=match params.get("budget|proyecto|tk_max"){
      Some(douno_core::ParamValue::Num{v})=>Some(*v as u64),_=>None};
     let l=&self.ledger;
     use douno_core::token_ledger::Fase;
     let fases:Vec<Value>=Fase::TODAS.iter()
      .map(|f|(*f,l.totales(*f))).filter(|(_,t)|t.calls>0)
      .map(|(f,t)|json!([f.clave(),t.calls,t.req_b,t.resp_b,t.bytes(),t.tk_texto,t.tk_media,t.tk()]))
      .collect();
     let mut v=json!({"ok":1,"calls":self.ecap_calls,
      "req_b":self.ecap_req_b,"req_tk":self.ecap_req_b/4,
      "resp_b":self.ecap_resp_b,"resp_tk":self.ecap_resp_b/4,
      "tk_max":limite,"total_tk":l.tk_total(),
      "proyecto":l.proyecto,"sesion":l.sesion,
      "medido_tk":l.tk_medido(),"razonamiento_tk":l.usage_razonamiento_tk,
      "total_parcial":if l.total_parcial(){1}else{0},
      "usage":{"reportes":l.usage_reportes,"input_tk":l.usage_input_tk,
       "output_tk":l.usage_output_tk,"razonamiento_tk":l.usage_razonamiento_tk,
       "estado":if l.usage_reportes==0{"sin_reportar"}else{"reportado"}},
      "fases_f":"[fase,calls,req_b,resp_b,bytes,tk_texto,tk_media,tk]",
      "fases":fases,
      "formulas":{"texto":douno_core::token_ledger::FORMULA_TEXTO,
       "imagen":douno_core::token_ledger::FORMULA_IMAGEN,
       "audio":douno_core::token_ledger::FORMULA_AUDIO,
       "total":douno_core::token_ledger::REGLA_TOTAL},
      "compacto":l.reporte_compacto(),
      "nota":"libro integral nativo persistido en token-ledger.json junto al journal, hasta la llamada anterior; esta respuesta cuenta como reporte; tk_max journalado en params; medido y razonamiento declarado siempre separados (sin reporte = sin_reportar, total parcial)"});
     if let Some(max)=limite{
      v["resto_tk"]=json!(max.saturating_sub(l.tk_total()));
      v["sobre_limite"]=json!(if l.tk_total()>max{1}else{0});
     }
     return salida(self,c,v);
    }
    "budget.usage"=>{
     // Usage declarado por el agente (su proveedor); solo el
     // razonamiento suma al integral, nunca inventado.
     let u=a.get("usage").unwrap_or(a);
     let num=|ks:&[&str]|ks.iter().find_map(|k|u.get(*k)).and_then(|x|x.as_u64());
     let usage=douno_core::token_ledger::UsageReportado{
      input_tk:num(&["input_tk","input"]),output_tk:num(&["output_tk","output"]),
      razonamiento_tk:num(&["razonamiento_tk","reasoning_tk","razonamiento"]),
      fuente:u.get("fuente").or_else(||u.get("source"))
       .and_then(|x|x.as_str()).unwrap_or("").to_string()};
     return match self.ledger.registrar_usage("budget.usage",usage){
      Ok(_)=>{self.guardar_ledger();
       salida(self,c,json!({"ok":1,"registrado":1,
        "compacto":self.ledger.reporte_compacto(),
        "total_tk":self.ledger.tk_total(),
        "nota":"solo razonamiento suma al integral; input/output se guardan para contrastar"}))},
      Err(e)=>salida(self,c,json!({"ok":0,"e":e})),
     };
    }
    _=>{}
   }
   // ---- lecturas ricas nativas (documento v2): organizacion y firma AV
   if c=="org.query"{
    return match crate::ecap_nativo::org_query(a,&view.document,&params){
     Ok(mut cuerpo)=>{cuerpo["ok"]=json!(1);salida(self,c,cuerpo)}
     Err(e)=>salida(self,c,json!({"ok":0,"e":e})),
    };
   }
   if c=="ref.get"{
    return match crate::ecap_nativo::ref_get(a,&params){
     Ok(mut cuerpo)=>{cuerpo["ok"]=json!(1);salida(self,c,cuerpo)}
     Err(e)=>salida(self,c,json!({"ok":0,"e":e})),
    };
   }
   // ---- lecturas de params (semántica compartida)
   if let Some(lectura)=ecap::read(c,a,&params){
    return match lectura{
     Ok(mut cuerpo)=>{
      cuerpo["ok"]=json!(1);
      if c=="research.query"{
       // ops desde el catálogo único (puente: su CATALOGO; hits idénticos)
       let q=ecap::arg_str(a,&["q","query","v"]).unwrap_or("").to_lowercase();
       cuerpo["ops"]=json!(douno_core::mcp_contract::OPS.iter().filter(|o|{
        let t=format!("{} {} {}",o.code,o.dept,o.why).to_lowercase();
        !q.is_empty()&&q.split_whitespace().any(|x|t.contains(x))
       }).take(16).map(|o|json!([o.code,o.nativo])).collect::<Vec<_>>());
      }
      salida(self,c,cuerpo)
     }
     Err(e)=>salida(self,c,json!({"ok":0,"e":e})),
    };
   }
  }
  // ---- ex.out con out: entrega real, va solo (como el puente);
  // no journala revision, pero exige base_rev actual y operador
  // con ediciones habilitadas (dry_run valida sin renderizar).
  if !es_plan&&lista[0].0=="ex.out"&&(ecap::arg_str(&lista[0].1,&["out","salida"]).is_some()||lista[0].1.get("cola").is_some()){
   let Some(base_rev)=req.base_rev else{
    return salida(self,"ex.out",json!({"ok":0,"e":"base_rev requerido para ex.out (entrega de una revision exacta)"}));};
   if base_rev!=rev{
    return salida(self,"ex.out",json!({"ok":0,"e":"base_rev_obsoleta","base_rev":base_rev,
     "hint":"project_status y replantea sobre r actual"}));
   }
   if !self.allow_edits&&!req.dry_run{
    return Err("Local operator did not enable edits".into());
   }
   let v=if lista[0].1.get("cola").is_some(){
    crate::ecap_nativo::entregar_ex_out_cola(self.path()?,&view.document,rev,
     &view.status.document_sha256,&lista[0].1,req.dry_run)
   }else{
    crate::ecap_nativo::entregar_ex_out(self.path()?,&view.document,rev,
     &view.status.document_sha256,&lista[0].1,req.dry_run)
   };
   return salida(self,"ex.out",v);
  }
  // ---- mutaciones (ECAP compartido + ricas nativas org/ref/ex n-v)
  const MUT_NATIVO:&[&str]=&["org.tag","org.save","ref.profile","ex.out"];
  let mutacion_ok=|c:&str|ecap::es_mutacion_ecap(c)||MUT_NATIVO.contains(&c);
  if lista.iter().any(|(c,_)|!mutacion_ok(c.as_str())){
   let desconocida=lista.iter().map(|(c,_)|c.clone())
    .find(|c|!mutacion_ok(c.as_str())).unwrap();
   return salida(self,&desconocida,json!({"ok":0,
    "e":format!("codigo ECAP desconocido o de lectura en plan: {desconocida} (ver project_catalog)")}));
  }
  let Some(base_rev)=req.base_rev else{
   return salida(self,&c0,json!({"ok":0,"e":"base_rev requerido para mutacion ECAP"}));};
  if base_rev!=rev{
   return salida(self,&c0,json!({"ok":0,"e":"base_rev_obsoleta","base_rev":base_rev,
    "hint":"project_status/project_ecap lecturas y replantea sobre r actual"}));
  }
  if !self.allow_edits&&!req.dry_run{
   return Err("Local operator did not enable edits".into());
  }
  // Simulación secuencial como el plan del puente: cada op ve los
  // params que dejan las anteriores (protegidos/rev.delta exactos).
  let mut sim=params.clone();
  let mut cmds:Vec<douno_core::Command>=vec![];
  let mut firma_compacta:Option<Value>=None;
  for (c,a) in &lista{
   let despacho=match c.as_str(){
    "org.tag"|"org.save"=>crate::ecap_nativo::org_cmds(c,a,&view.document),
    "ref.profile"=>match crate::ecap_nativo::medir_referencia(&view.document,a){
     Ok(sig)=>{firma_compacta=Some(crate::ecap_nativo::firma_compacta(&sig));
      crate::ecap_nativo::cmds_firma(&sig,&sim)}
     Err(e)=>Err(e),
    },
    "ref.set"=>match crate::ecap_nativo::ref_set_cmds(a,&sim){
     Some(cmds)=>cmds,
     None=>ecap::mutation_cmds(c,a,&sim),
    },
    "ex.out"=>match crate::ecap_nativo::ex_out_param_cmds(a){
     Some(cmds)=>cmds,
     None=>Err((false,"ex.out en plan solo forma n/v; con out va solo".into())),
    },
    _=>ecap::mutation_cmds(c,a,&sim),
   };
   match despacho{
    Ok(nuevos)=>{
     for cmd in &nuevos{
      if let douno_core::Command::SetParam{domain,target,name,..}=cmd{
       if ecap::toca_protegida(&sim,domain,target,name){
        return salida(self,c,json!({"ok":0,"abst":1,"applied":0,
         "e":format!("{domain}|{target}|{name} está protegida")}));
       }
      }
      if let Err(e)=ecap::aplicar_param(&mut sim,cmd){
       return salida(self,c,json!({"ok":0,"applied":0,"e":e}));
      }
     }
     cmds.extend(nuevos);
    }
    Err((true,m))=>return salida(self,c,json!({"ok":0,"abst":1,"applied":0,"e":m})),
    Err((false,m))=>return salida(self,c,json!({"ok":0,"applied":0,"e":m})),
   }
  }
  let used:Vec<String>={
   let mut v:Vec<String>=vec![];
   for cmd in &cmds{
    if let douno_core::Command::SetParam{domain,target,name,..}=cmd{
     let k=format!("{domain}|{target}|{name}");
     if !v.contains(&k){v.push(k);}
    }
   }v
  };
  if sim==params{
   // Sin cambio real no se journala ruido (rev.delta ya abstiene;
   // intent.set/mem.set repetidos idénticos también aquí).
   return salida(self,&c0,json!({"ok":0,"abst":1,"applied":0,
    "e":"sin cambio: los params ya tienen ese valor; no se journala ruido","used":{"pm":used}}));
  }
  let ops:Vec<crate::commands::Edit>=cmds.iter().map(|cmd|match cmd{
   douno_core::Command::SetParam{domain,target,name,value}=>crate::commands::Edit::SetParam{
    domain:domain.clone(),target:target.clone(),name:name.clone(),
    value:value.as_ref().map(ecap::param_json)},
   _=>unreachable!("mutation_cmds solo emite SetParam"),
  }).collect();
  if ops.len()>douno_core::mcp_contract::MAX_OPS{
   return salida(self,&c0,json!({"ok":0,"applied":0,
    "e":format!("plan ECAP excede {} params en 1 revision",douno_core::mcp_contract::MAX_OPS)}));
  }
  let request=crate::commands::Request{expected_revision:base_rev,
   request_id:format!("ecap-{}-{}",base_rev,&crate::key(&(&lista,base_rev))?[..16]),
   change:crate::commands::Action::Edit{ops}};
  check_edit(&request)?;
  if req.dry_run{
   let receipt=crate::commands::preview(self.path()?,&request)?;
   let mut v=json!({"ok":1,"dry":1,"applied":0,"used":{"pm":used},
    "receipt":receipt});
   if let Some(f)=&firma_compacta{v["firma"]=f.clone();}
   if lista.len()==1&&lista[0].0=="au.voice"{
    v["perfil"]=douno_core::voz_catalogo::PerfilVozAbierto::desde_json(&lista[0].1).a_json();
    v["backend"]=douno_gen_audio::kokoro::disponibilidad();
   }
   return salida(self,&c0,v);
  }
  let receipt=crate::commands::commit(self.path()?,request)?;
  let mut v=json!({"ok":1,"applied":1,"r":receipt.revision,
   "rev_delta":receipt.revision-rev,"used":{"pm":used},"receipt":receipt});
  if let Some(f)=&firma_compacta{v["firma"]=f.clone();}
  if lista.len()==1&&lista[0].0=="au.voice"{
   // Sintesis tras el journal (perfil voz|tgt|* ya es verdad del
   // documento): WAV+recibo junto al journal, Kokoro o fallback
   // declarado; sin texto/out solo declara perfil y backend.
   let a=&lista[0].1;
   let perfil=douno_core::voz_catalogo::PerfilVozAbierto::desde_json(a);
   let out=ecap::arg_str(a,&["out","salida"]).map(|x|x.to_string());
   if perfil.texto.is_none()&&out.is_none(){
    v["voz"]=json!({"ok":1,"sintetizado":0,"perfil":perfil.a_json(),
     "backend":douno_gen_audio::kokoro::disponibilidad(),
     "nota":"perfil journalado en voz|tgt|*; aporta texto (y out opcional) para sintetizar WAV+recibo"});
   }else{
    let texto=perfil.texto.clone().unwrap_or_else(||"Hola.".into());
    let nombre_crudo=out.unwrap_or_else(||format!("{}-r{}.wav",
     perfil.catalogo_id.as_deref().unwrap_or("voz"),receipt.revision));
    let nombre:String=nombre_crudo.chars().map(|c|
     if c.is_alphanumeric()||matches!(c,'.'|'-'|'_'){c}else{'-'}).collect();
    let nombre=if nombre.to_lowercase().ends_with(".wav"){nombre}else{format!("{nombre}.wav")};
    let dir=self.path()?.parent().map(|p|p.join("voces"))
     .unwrap_or_else(||std::path::PathBuf::from("voces"));
    let mut destino=dir.join(&nombre);
    if destino.exists(){destino=dir.join(format!("{}-r{}.wav",
     nombre.trim_end_matches(".wav"),receipt.revision));}
    let semilla=ecap::arg_u64(a,&["semilla","seed"]).unwrap_or(7);
    match douno_gen_audio::kokoro::sintetizar_a_wav(&perfil,&texto,semilla,&destino){
     Ok(recibo)=>{
      let recibo_json=serde_json::to_value(&recibo).unwrap_or(Value::Null);
      let recibo_path=destino.with_extension("recibo.json");
      let _=std::fs::write(&recibo_path,
       serde_json::to_string_pretty(&recibo_json).unwrap_or_default());
      v["voz"]=json!({"ok":1,"sintetizado":1,
       "archivo":destino.display().to_string(),
       "recibo":recibo_path.display().to_string(),
       "backend":recibo.backend,"motivo_fallback":recibo.motivo_fallback,
       "duracion_s":recibo.duracion_s,"huella_pcm16":recibo.huella_pcm16,
       "detalle":recibo_json});
     }
     Err(e)=>{v["voz"]=json!({"ok":0,"e":e,
      "nota":"perfil journalado; la sintesis no dejo WAV"});}
    }
   }
  }
  if lista.len()==1&&lista[0].0=="eval.q"{
   if let Ok((q,detalle))=ecap::eval_q(&lista[0].1){v["q"]=json!(q);v["detalle"]=detalle;}
  }
  salida(self,&c0,v)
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
   "limites":{"max_ops":mc::MAX_OPS,"max_frame":mc::MAX_FRAME,"max_id_chars":mc::MAX_ID_CHARS,"max_text_chars":mc::MAX_TEXT_CHARS,"max_nums":mc::MAX_NUMS,"perception_lv":mc::MAX_PERCEPTION_LV,"pixel_frames":mc::MAX_PIXEL_FRAMES,"audio_excerpt_s":mc::MAX_AUDIO_EXCERPT_S,"media_bytes_max":mc::MAX_MEDIA_BYTES,"fragment_frames":mc::MAX_FRAGMENT_FRAMES,"fragment_s_max":mc::MAX_FRAGMENT_S,"source_sha256":mc::SOURCE_SHA256_PATTERN},
   "op_cols":["code","dept","permiso","reversible","puente","nativo","frontera"],
   "ops":mc::OPS.iter().map(|o|json!([o.code,o.dept,o.perm.as_str(),o.reversible,o.puente,o.nativo,o.why])).collect::<Vec<_>>(),
   "param_cols":["domain","name","min","max","unit"],
   "params":mc::PARAM_SPECS.iter().map(|(d,n,lo,hi,u)|json!([d,n,lo,hi,u])).collect::<Vec<_>>(),
   "color_programs":mc::COLOR_PROGRAMS.iter().map(|(d,r)|json!([d,r])).collect::<Vec<_>>(),
   "reglas":mc::JOURNAL_RULES.iter().map(|(k,v)|json!([k,v])).collect::<Vec<_>>(),
   "percepcion":mc::PERCEPTION_LEVELS.iter().map(|(k,v)|json!([k,v])).collect::<Vec<_>>(),
   "voces":douno_core::voz_catalogo::catalogo_json(),
   "voz_backend":douno_gen_audio::kokoro::disponibilidad()})
 }
 fn project_tools(scope:Option<&ProjectScope>)->Value{
 let mut out=tools();if let Some(s)=scope{let a=out["tools"].as_array_mut().unwrap();
 a.push(json!({"name":"project_catalog","description":"Catalogo unico MCP compartido con el puente ECAP: ops por departamento (ed/co/au/mo/vx/d3/ex), permiso, superficie ejecutable o abstencion nombrada, rangos, color sdr|hdr|hdr_advanced, reglas lock/undo/redo y digest del contrato.","inputSchema":{"type":"object","additionalProperties":false},"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}}));
 a.push(json!({"name":"project_status","description":"Read bound journal revision and track items as compact rows [id,start,end,locked,source_sha256,source_start,effects_n], undo/redo depths and contract digest. No file paths accepted.","inputSchema":{"type":"object","additionalProperties":false},"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}}));
 a.push(json!({"name":"project_perception","description":"Percepcion selectiva lv0..6 del journal ligado con media efectiva para agente multimodal: lv3/4 frames representativos como content blocks image PNG reales del proof compuesto, lv5 fragmento (secuencia de frames + audio WAV de la mezcla) como content blocks image+audio, lv6 ambos; presupuesto media_bytes (max 1048576, media:false apaga, frag_s 1..8) con manifiesto media{bytes,tokens_est,sha256} en el texto. Ademas estructura/cortes, loudness+beats medidos, entidades desde titulos/efectos reales, transcripcion solo desde cues existentes; sin insumo, abstencion nombrada en abs[].","inputSchema":{"type":"object","additionalProperties":false,"required":["lv"],"properties":{"lv":{"type":"integer","minimum":0,"maximum":6},"tgt":{"type":"string","maxLength":128},"at":{"type":"integer","minimum":0,"maximum":432000},"media":{"type":"boolean"},"media_bytes":{"type":"integer","minimum":0,"maximum":1048576},"frag_s":{"type":"integer","minimum":1,"maximum":8}}},"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}}));
 a.push(json!({"name":"project_ecap","description":"ECAP nativo, misma semantica que edit_ecap del puente (douno_core::ecap, contrato compartido): {c,a,base_rev?,dry_run?} o plan atomico {ops:[{c,a}],base_rev}. intent.set/get (meta+protegidos), mem.set/get (creativa|audiovisual|operativa), eval.q (Q dim22, store=1 journala), au.voice (Kokoro abierto mexicano es-MX: catalogo 57 en project_catalog voces o cualquier id/mezcla/emocion/acento/extra sin rechazar tipos de voz; peso_rr=2 defecto R/rr pesada, modismos_mex, emocion centrada/intensidad; journala voz|tgt|* y con texto/out sintetiza WAV+recibo, fallback formantes declarado sin modelo), ref.profile/set/get rico medido desde asset registrado, org.tag/save/query (rating/tags/colecciones/duplicados, asset=sha256), ex.out (n/v journala export; out entrega real local en entregas/ con recibo, va solo, draft abstiene), sem/plan/research/budget/rev.delta/perception.get/cap.require/exec.log. Mutaciones journalan params en 1 revision con undo exacto; exigen base_rev actual y ediciones habilitadas por el operador; protegida/sin cambio = abstencion nombrada sin revision.","inputSchema":{"type":"object","additionalProperties":false,"properties":{"c":{"type":"string","maxLength":64},"a":{"type":"object"},"ops":{"type":"array","minItems":1,"maxItems":64,"items":{"type":"object","additionalProperties":false,"required":["c"],"properties":{"c":{"type":"string","maxLength":64},"a":{"type":"object"}}}},"base_rev":{"type":"integer","minimum":0},"dry_run":{"type":"boolean"}}},"annotations":{"readOnlyHint":false,"destructiveHint":false,"idempotentHint":false,"openWorldHint":false}}));
 let id=json!({"type":"string","minLength":1,"maxLength":128});let frame=json!({"type":"integer","minimum":0,"maximum":432000});let delta=json!({"type":"integer","minimum":-432000,"maximum":432000});
 let sha=json!({"type":"string","pattern":"^[a-fA-F0-9]{64}$"});
 let typed=|desc:&str|json!({"type":["object","null"],"description":desc});
 let op=|name:&str,fields:Vec<(&str,Value)>|{let mut props=serde_json::Map::new();props.insert("op".into(),json!({"const":name,"type":"string"}));let mut required=vec!["op"];for(k,v)in fields{props.insert(k.into(),v);required.push(k);}json!({"type":"object","additionalProperties":false,"required":required,"properties":props})};
 let op_opt=|name:&str,fields:Vec<(&str,Value)>,optional:Vec<(&str,Value)>|{let mut props=serde_json::Map::new();props.insert("op".into(),json!({"const":name,"type":"string"}));let mut required=vec!["op"];for(k,v)in fields{props.insert(k.into(),v);required.push(k);}for(k,v)in optional{props.insert(k.into(),v);}json!({"type":"object","additionalProperties":false,"required":required,"properties":props})};
 let arr_id=json!({"type":"array","maxItems":256,"items":{"type":"string","minLength":1,"maxLength":128}});
 let arr_int=json!({"type":"array","maxItems":1024,"items":{"type":"integer","minimum":-432000,"maximum":432000}});
 let pos=json!({"type":"integer","minimum":0,"maximum":4096});
 let any=|desc:&str|json!({"description":desc});
 let grade=json!({"type":"object","required":["domain"],"properties":{"domain":{"enum":["sdr","hdr","hdr_advanced"]}},"description":"Typed native color program: sdr nodes<=32/output/lut_cube<=9^3; hdr exposure_milli_ev[-4000,4000]/keys/region; hdr_advanced +zone_milli_ev[3]x[-2000,2000]/saturation_ppm[0,2000000]. Runtime rejects unknown fields, invalid graph and out-of-range parameters."});
 let ops=vec![
  op("set_color_program",vec![("id",id.clone()),("source_sha256",sha.clone()),("program",grade)]),
  op("set_nodal_color",vec![("grafo",typed("grafo nodal de color de la secuencia o null"))]),
  op("set_color_pipeline",vec![("pipeline",typed("pipeline de color ACES/OCIO/HDR o null"))]),
  op("set_scene_program",vec![("program",typed("programa de escena 3D tipado o null"))]),
  op("set_mix",vec![("mezcla",typed("mezcla canonica: master/dialogue/music gains, strips, grafo de buses, layout stereo|5.1, o null"))]),
  op("set_subtitle_cues",vec![("cues",typed("{version:1,shift,cues:[{start,end,text}]} o null"))]),
  op("set_param",vec![("domain",id.clone()),("target",id.clone()),("name",id.clone()),("value",json!({"description":"param ECAP num|str|bool|[nums]; null borra; protegida abstiene"}))]),
  op("set_motion",vec![("id",id.clone()),("source_sha256",sha.clone()),("motion",typed("Motion tipado: zoom/x/y/rotation/opacity/exposure ppm-mdeg, channels con keyframes, stack fx"))]),
  op("set_roto_mask",vec![("id",id.clone()),("source_sha256",sha.clone()),("points_ppm",json!({"type":"array","minItems":3,"maxItems":64,"items":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":0,"maximum":1000000}}})),("feather_ppm",json!({"type":"integer","minimum":0,"maximum":250000}))]),
  op_opt("set_transition",vec![("a",id.clone()),("b",id.clone()),("spec",typed("spec dissolve tipada o null"))],vec![("morph",typed("morph tipado o null; opcional"))]),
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
  op("split_video",vec![("id",id.clone()),("at_frame",frame.clone()),("new_id",id.clone())]),
  op("slip_video",vec![("id",id.clone()),("delta_frames",delta.clone())]),
  op("roll_video",vec![("left",id.clone()),("right",id.clone()),("delta_frames",delta.clone())]),
  op("slide_video",vec![("id",id.clone()),("delta_frames",delta.clone())]),
  op("ripple_video",vec![("id",id.clone()),("delta_frames",delta.clone())]),
  op("set_locked",vec![("id",id.clone()),("locked",json!({"type":"boolean"}))]),
  op("set_track_locked",vec![("track",id.clone()),("locked",json!({"type":"boolean"}))]),
  op("set_primitive_enabled",vec![("id",id.clone()),("enabled",json!({"type":"boolean"}))]),
  // Paridad agente=humano (apartado 11): toda op Edit que el
  // journal ejecuta se declara aqui; solo register_media y
  // replace_with_derivative quedan fuera (operador local,
  // ed.media). Antes el runtime las aceptaba sin declararlas:
  // capacidad real invisible para el agente.
  op("define_role",vec![("id",id.clone()),("label",any("{name,color:[r,g,b] 0..255,parent:id|null,enabled:bool}"))]),
  op("assign_role",vec![("id",id.clone()),("role",id.clone())]),
  op("assembly",vec![("prefix",id.clone()),("cuts",arr_int.clone()),("remove",json!({"type":"array","maxItems":256,"items":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer"}}}))]),
  op("splice",vec![("plan",any("{id,asset:sha256,track,dialogue:id|null,at:frame,frames,source_start,sync:[track]|null}"))]),
  op("splice_batch",vec![("plans",json!({"type":"array","minItems":1,"maxItems":64,"items":{"type":"object","description":"plan splice; at estrictamente creciente"}}))]),
  op_opt("set_sequence_rate",vec![("num",json!({"type":"integer","minimum":1,"maximum":100000})),("den",json!({"type":"integer","minimum":1,"maximum":100000}))],vec![("floor_boundaries",json!({"type":"boolean"}))]),
  op("reorder_video_track",vec![("id",id.clone()),("position",pos.clone())]),
  op("move_dialogue_track",vec![("video_id",id.clone()),("track",id.clone())]),
  op("set_projective_placement",vec![("id",id.clone()),("source_sha256",sha.clone()),("source_start",delta.clone()),("reference_id",id.clone()),("reference_sha256",sha.clone()),("reference_start",delta.clone()),("track_id",json!({"type":"integer","minimum":0})),("evidence_sha256",sha.clone()),("quad",any("TemporalQuad tipado con evidencia"))]),
  op("move_title",vec![("id",id.clone()),("start_frame",frame.clone()),("frames",frame.clone())]),
  op("set_title_style",vec![("id",id.clone()),("style",any("Style tipado de tipografia cinetica"))]),
  op("remove_title_style",vec![("id",id.clone())]),
  op("set_graphic_matte",vec![("id",id.clone()),("reference_id",id.clone()),("source_sha256",sha.clone()),("source_start",delta.clone()),("first",json!({"type":"integer","minimum":0})),("evidence_sha256",sha.clone()),("mask",any("TemporalMask tipada")),("inside",json!({"type":"boolean"}))]),
  op("remove_graphic_matte",vec![("id",id.clone())]),
  op("set_temporal_mask",vec![("id",id.clone()),("source_sha256",sha.clone()),("source_start",delta.clone()),("track_id",json!({"type":"integer","minimum":0})),("association",id.clone()),("evidence_sha256",sha.clone()),("mask",any("TemporalMask tipada"))]),
  op("set_camera_group",vec![("group",any("CameraGroup tipado"))]),
  op("remove_camera_group",vec![("id",id.clone())]),
  op("set_film_finish",vec![("finish",any("FilmFinish tipado"))]),
  op("save_color_version",vec![("id",id.clone()),("name",json!({"type":"string"}))]),
  op("activate_color_version",vec![("id",id.clone())]),
  op("remove_color_version",vec![("id",id.clone())]),
  op("set_candidatos_montaje",vec![("candidatos",any("candidatos medidos del montaje semantico (JSON del documento)"))]),
  op("evento_rama_montaje",vec![("evento",any("evento RamaMontaje/HistorialTimeline (JSON del documento)"))]),
  op("set_timeline_color",vec![("adjustment",any("Adjustment tipado de la pila de color de secuencia"))]),
  op("remove_timeline_color",vec![("id",id.clone())]),
  op("move_timeline_color",vec![("id",id.clone()),("position",pos.clone())]),
  op("duplicate_timeline_color",vec![("id",id.clone()),("new_id",id.clone())]),
  op("set_primitive",vec![("registro",any("{id,clase,item:id|null,source_sha256:sha|null,payload,motivos:[str],digest:sha256}; clase abierta sin whitelist (voz/gen-audio incluidos), el motor valida cada clase"))]),
  op("apply_primitive_plan",vec![("registro",any("registro de primitiva aprobado; aplica cortes+LUT+mezcla atomico o abstiene"))]),
  op("remove_primitive",vec![("id",id.clone())]),
  op("move_primitive",vec![("id",id.clone()),("position",pos.clone())]),
  op("duplicate_primitive",vec![("id",id.clone()),("new_id",id.clone())]),
  op("set_contour_mask",vec![("id",id.clone()),("source_sha256",sha.clone()),("loops_ppm",json!({"type":"array","maxItems":64,"items":{"type":"array","maxItems":512,"items":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":0,"maximum":1000000}}}}))]),
  op("set_raster_mask",vec![("id",id.clone()),("source_sha256",sha.clone()),("width",json!({"type":"integer","minimum":1,"maximum":8192})),("height",json!({"type":"integer","minimum":1,"maximum":8192})),("runs_hex",json!({"type":"string","maxLength":1048576}))]),
  op("ripple_start_video",vec![("id",id.clone()),("delta_frames",delta.clone())]),
  op("replace_video",vec![("id",id.clone()),("asset",sha.clone()),("source_start",json!({"type":"integer","minimum":0}))]),
  op("ripple_range",vec![("prefix",id.clone()),("start",delta.clone()),("end",delta.clone()),("tracks",arr_id.clone())]),
  op("compact_track",vec![("track",id.clone())]),
  op("create_subclip",vec![("id",id.clone()),("asset",sha.clone()),("name",json!({"type":"string","minLength":1,"maxLength":256})),("source_in",delta.clone()),("source_out",delta.clone())]),
  op("remove_subclip",vec![("id",id.clone())]),
  op("duplicate_sequence",vec![("id",id.clone())]),
  op("activate_sequence",vec![("id",id.clone())]),
  op("permute_video",vec![("track",id.clone()),("ids",arr_id.clone()),("order",arr_id.clone())]),
  op("stack_video",vec![("id",id.clone()),("new_track",id.clone())]),
  op("camera_cuts",vec![("prefix",id.clone()),("start",delta.clone()),("end",delta.clone()),("angles",arr_id.clone()),("cuts",json!({"type":"array","maxItems":128,"items":{"type":"object","additionalProperties":false,"required":["frame","angle"],"properties":{"frame":{"type":"integer"},"angle":{"type":"integer","minimum":0,"maximum":63}}}}))]),
  op("change_camera",vec![("id",id.clone()),("angle",id.clone())]),
  op("set_primary_storyline",vec![("track",json!({"type":["string","null"],"maxLength":128}))]),
  op("position_video",vec![("id",id.clone()),("track",id.clone()),("start_frame",frame.clone()),("prefix",id.clone())]),
  op("set_connection",vec![("child",id.clone()),("parent",json!({"type":["string","null"],"maxLength":128})),("offset",delta.clone())]),
  op("move_video_policy",vec![("id",id.clone()),("track",id.clone()),("start_frame",frame.clone()),("policy",json!({"type":"string","enum":["insert","overwrite","reject"]})),("sync",arr_id.clone()),("prefix",id.clone())]),
  // Paridad nativa fase 2 (ed.lift/dup/trk-/rename/sel): confirm
  // destructivo = preview+commit con operador que habilita.
  op("lift_range",vec![("prefix",id.clone()),("start",delta.clone()),("end",delta.clone()),("tracks",arr_id)]),
  op("duplicate_video",vec![("id",id.clone()),("new_id",id.clone()),("track",id.clone()),("start_frame",frame.clone())]),
  op("remove_track",vec![("track",id.clone())]),
  op("rename_track",vec![("track",id.clone()),("name",json!({"type":["string","null"],"maxLength":128}))]),
  op_opt("set_selection",vec![],vec![("selection",json!({"type":["string","null"],"maxLength":128})),("clear_selection",json!({"type":"boolean"})),("playhead",frame)])];
 a.push(json!({"name":"project_preview","description":"Validate native journal edit (1-64 ops: edicion/color/audio/motion/vfx/3d/subtitulos) or undo/redo alone at expected revision. No project mutation. Lock changes are their own transaction; advanced trims individual; media registration is operator-only.","inputSchema":{"type":"object","additionalProperties":false,"required":["expected_revision","request_id","change"],"properties":{"expected_revision":{"type":"integer","minimum":0},"request_id":json!({"type":"string","minLength":1,"maxLength":128}),"change":{"oneOf":[{"type":"object","additionalProperties":false,"required":["action","ops"],"properties":{"action":{"type":"string","const":"edit"},"ops":{"type":"array","minItems":1,"maxItems":64,"items":{"oneOf":ops}}}},{"type":"object","additionalProperties":false,"required":["action"],"properties":{"action":{"type":"string","enum":["undo","redo"]}}}]}}},"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}}));
 a.push(json!({"name":"project_color_preview","description":"Measure actual SDR before/after frames and Filmcraft scopes for one proposed grade. Read only, bound journal.","inputSchema":{"type":"object","additionalProperties":false,"required":["request","frame"],"properties":{"request":{"type":"object"},"frame":{"type":"integer","minimum":0,"maximum":432000}}},"annotations":{"readOnlyHint":true,"idempotentHint":true,"openWorldHint":false}}));
 if s.allow_edits{a.push(json!({"name":"project_commit","description":"Apply exactly the last previewed transaction to the bound journal. Local operator explicitly enabled edits at startup. Stale revision rejected by native journal.","inputSchema":{"type":"object","additionalProperties":false,"required":["preview_token"],"properties":{"preview_token":{"type":"string","minLength":64,"maxLength":64}}},"annotations":{"readOnlyHint":false,"destructiveHint":true,"idempotentHint":false,"openWorldHint":false}}));}
 }out
 }
/// Nombres de ops Edit declaradas en el schema MCP nativo
/// (project_preview/project_commit), leidos del schema servido:
/// la matriz de paridad los contrasta con el enum Edit real.
pub(crate) fn ops_schema_nombres()->Vec<String>{
 let s=ProjectScope{journal:"unused".into(),allow_edits:true,pending:None,ecap_calls:0,ecap_req_b:0,ecap_resp_b:0,ledger:douno_core::token_ledger::TokenLedger::nuevo("test","test")};
 let tools=project_tools(Some(&s));
 let preview=tools["tools"].as_array().unwrap().iter().find(|t|t["name"]=="project_preview").unwrap();
 preview["inputSchema"]["properties"]["change"]["oneOf"][0]["properties"]["ops"]["items"]["oneOf"].as_array().unwrap()
  .iter().map(|o|o["properties"]["op"]["const"].as_str().unwrap().to_string()).collect()
}
/// Nombres de herramientas MCP nativas servidas con journal y
/// ediciones habilitadas por el operador.
pub(crate) fn herramientas_nombres()->Vec<String>{
 let s=ProjectScope{journal:"unused".into(),allow_edits:true,pending:None,ecap_calls:0,ecap_req_b:0,ecap_resp_b:0,ledger:douno_core::token_ledger::TokenLedger::nuevo("test","test")};
 project_tools(Some(&s))["tools"].as_array().unwrap().iter().map(|t|t["name"].as_str().unwrap().to_string()).collect()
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
 "tools/call" if *state==2=>{let args=v["params"]["arguments"].clone();let call=match v["params"]["name"].as_str(){Some("editorial_batch")=>batch(args),Some("discover_compact")=>discover(args),Some("execute_compact")=>compact_session(args,cache),Some("negotiate_compact")=>negotiation(args),Some("project_catalog")=>if args!=json!({}){Err("Expected empty arguments".into())}else{Ok(contract_catalog())},Some("project_perception")=>scope.as_ref().ok_or_else(||"No bound journal".into()).and_then(|s|{#[derive(Deserialize)]#[serde(deny_unknown_fields)]struct Q{lv:u8,#[serde(default)]tgt:Option<String>,#[serde(default)]at:Option<u64>,#[serde(default)]media:Option<bool>,#[serde(default)]media_bytes:Option<u64>,#[serde(default)]frag_s:Option<u64>}let q:Q=serde_json::from_value(args)?;if q.media_bytes.is_some_and(|n|n>1048576)||q.frag_s.is_some_and(|n|!(1..=8).contains(&n)){return Err("media_bytes/frag_s fuera de presupuesto del contrato".into())}crate::mcp_percepcion::percepcion(s.path()?,q.lv,q.tgt.as_deref(),q.at,crate::mcp_percepcion::MediaOpts{enabled:q.media.unwrap_or(true),bytes:q.media_bytes,frag_s:q.frag_s})}),Some("project_ecap")=>scope.as_mut().ok_or_else(||"No bound journal".into()).and_then(|s|s.ecap(args)),Some("project_status")=>scope.as_ref().ok_or_else(||"No bound journal".into()).and_then(|s|s.status(args)),Some("project_color_preview")=>scope.as_ref().ok_or_else(||"No bound journal".into()).and_then(|s|{#[derive(Deserialize)]#[serde(deny_unknown_fields)]struct Q{request:crate::commands::Request,frame:u64}let q:Q=serde_json::from_value(args)?;if serde_json::to_vec(&q.request)?.len()>65536{return Err("Grade request budget".into())}crate::sequence::color_preview(s.path()?,&q.request,q.frame,&crate::Runner::default())}),Some("project_preview")=>scope.as_mut().ok_or_else(||"No bound journal".into()).and_then(|s|s.preview(args)),Some("project_commit")=>scope.as_mut().ok_or_else(||"No bound journal".into()).and_then(|s|s.commit(args)),_=>return Some(rpc_error(id,-32602,"Unknown tool"))};match call{Ok(mut x)=>{let media=x.as_object_mut().and_then(|o|o.remove("_media"));let mut content=vec![json!({"type":"text","text":x.to_string()})];if let Some(blocks)=media.and_then(|m|m.as_array().cloned()){content.extend(blocks);}json!({"content":content,"isError":false})},Err(e)=>json!({"content":[{"type":"text","text":e.to_string()}],"isError":true})}},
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
#[test]fn no_implicit_write_tools(){let s=ProjectScope{journal:"unused".into(),allow_edits:false,pending:None,ecap_calls:0,ecap_req_b:0,ecap_resp_b:0,ledger:douno_core::token_ledger::TokenLedger::nuevo("test","test")};assert_eq!(project_tools(Some(&s))["tools"].as_array().unwrap().len(),10);assert_eq!(project_tools(None)["tools"].as_array().unwrap().len(),4);let mut s=s;assert!(s.commit(json!({"preview_token":"x"})).is_err());s.allow_edits=true;assert_eq!(project_tools(Some(&s))["tools"].as_array().unwrap().len(),11);assert!(s.commit(json!({"preview_token":"x"})).is_err());}
#[test]fn lock_changes_allowed_unified_contract(){let r:crate::commands::Request=serde_json::from_value(json!({"expected_revision":0,"request_id":"r","change":{"action":"edit","ops":[{"op":"set_locked","id":"x","locked":false}]}})).unwrap();assert!(check_edit(&r).is_ok());}
#[test]fn catalogo_compartido_y_schema_departamentos(){
 let cat=contract_catalog();assert_eq!(cat["digest"],json!(douno_core::mcp_contract::digest()));
 let codigos:Vec<&str>=cat["ops"].as_array().unwrap().iter().map(|o|o[0].as_str().unwrap()).collect();
 for c in ["au.mix","mo.motion","vx.matte","d3.scene","co.program","perception.get","ed.media"]{assert!(codigos.contains(&c),"falta {c}");}
 let scope=ProjectScope{journal:"unused".into(),allow_edits:true,pending:None,ecap_calls:0,ecap_req_b:0,ecap_resp_b:0,ledger:douno_core::token_ledger::TokenLedger::nuevo("test","test")};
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

#[cfg(test)]
mod ecap_paridad_tests{
 use super::*;
 use douno_core::ecap;

 fn raiz(nombre:&str)->std::path::PathBuf{
  static N:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(0);
  let d=std::env::temp_dir().join(format!("ecap-paridad-{nombre}-{}-{}-{}",std::process::id(),
   std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
   N.fetch_add(1,std::sync::atomic::Ordering::Relaxed)));
  std::fs::create_dir_all(&d).unwrap();d
 }
 /// Superficie puente (journal sesión v1) tal como `ai_ecap` muta:
 /// mutation_cmds compartido + protegidos + session.edit atómico.
 /// Devuelve (rev, abstuvo).
 fn puente_ecap(s:&mut douno_session::Session,ops:&[(String,Value)])->(u64,bool){
  let mut sim=s.project().params.clone();
  let mut cmds=vec![];
  for (c,a) in ops{
   match ecap::mutation_cmds(c,a,&sim){
    Ok(nuevos)=>{
     for cmd in &nuevos{
      if let douno_core::Command::SetParam{domain,target,name,..}=cmd{
       if ecap::toca_protegida(&sim,domain,target,name){
        return (s.status().revision,true);
       }
      }
      ecap::aplicar_param(&mut sim,cmd).unwrap();
     }
     cmds.extend(nuevos);
    }
    Err((true,_))=>return (s.status().revision,true),
    Err((false,m))=>panic!("puente {c}: {m}"),
   }
  }
  if sim==s.project().params{return (s.status().revision,true);}
  s.edit(cmds).unwrap();
  (s.status().revision,false)
 }
 fn proyecto_v1()->douno_core::Project{
  use douno_core::*;
  Project{schema:SCHEMA,seed:7,tone:"test".into(),
   profile:OutputProfile{width:320,height:180,fps:Rational{num:30,den:1}},
   music:"music.wav".into(),
   music_map:MusicMap{schema:SCHEMA,hash:"m".into(),analyzer:"test".into(),
    sample_rate:SR,duration:SR,bpm:None,confidence:0.,meter_candidate:None,
    beats:vec![],energy:vec![],sections:vec![]},
   assets:vec![],tracks:vec![],commands:vec![],notes:vec![],params:Default::default()}
 }

 /// Mismo plan ECAP en puente (v1) y nativo (v2): misma revisión
 /// en cada paso, misma abstención, mismos params finales, mismo
 /// undo. Es la paridad que antes no existía (nativo sin ECAP).
 #[test]
 fn paridad_puente_nativo_mismo_plan_misma_rev(){
  let raiz=raiz("plan");
  let mut puente=douno_session::Session::create(&raiz.join("puente"),proyecto_v1()).unwrap();
  let journal=raiz.join("nativo");
  crate::commands::create(&journal,"test").unwrap();
  let mut nativo=ProjectScope::open(&journal,true).unwrap();
  // Plan: intent+prot, 3 memorias, rev.delta protegida (abst),
  // rev.delta allow_partial, eval.q store, plan atómico multi-op.
  let pasos:Vec<Vec<(String,Value)>>=vec![
   vec![("intent.set".into(),json!({"meta":"fiesta calida 60s vertical","audiencia":"familia","prot":["color|clip:101|exposure"]}))],
   vec![("mem.set".into(),json!({"k":"creativa","n":"tono","v":"calido"}))],
   vec![("mem.set".into(),json!({"k":"audiovisual","n":"ritmo","v":"cortes en beat"}))],
   vec![("mem.set".into(),json!({"k":"operativa","n":"entrega","v":"web-1080"}))],
   vec![("rev.delta".into(),json!({"vars":{"color|clip:101|exposure":0.5,"audio|proyecto|gain_db":-6}}))],
   vec![("rev.delta".into(),json!({"allow_partial":true,"vars":{"color|clip:101|exposure":0.5,"audio|proyecto|gain_db":-6}}))],
   vec![("eval.q".into(),json!({"I":1,"R":0.5,"N":0,"E":0.5,"T":1,"C":0.5,"store":1}))],
   vec![("ref.set".into(),json!({"n":"paleta","v":"calida"})),
        ("sem.set".into(),json!({"tgt":"clip:101","n":"escena","v":"brindis"})),
        ("plan.set".into(),json!({"goal":"60s","steps":["cortar","color"]})),
        ("research.note".into(),json!({"n":"fuente","v":"nota suministrada por la IA"}))],
   vec![("budget.set".into(),json!({"tk_max":100000}))],
  ];
  let mut rev=0u64;
  for ops in &pasos{
   let (rev_p,abst_p)=puente_ecap(&mut puente,ops);
   let args=if ops.len()==1{
    json!({"c":ops[0].0,"a":ops[0].1,"base_rev":rev})
   }else{
    json!({"ops":ops.iter().map(|(c,a)|json!({"c":c,"a":a})).collect::<Vec<_>>(),"base_rev":rev})
   };
   let r=nativo.ecap(args).unwrap();
   let abst_n=r["abst"]==json!(1);
   assert_eq!(abst_n,abst_p,"abstencion diverge en {ops:?}: {r}");
   assert_eq!(r["r"],json!(rev_p),"rev diverge en {ops:?}: nativo {r} puente {rev_p}");
   rev=rev_p;
  }
  assert_eq!(rev,8,"8 mutaciones aplicadas, 1 abstencion");
  // Mismos params finales, clave a clave.
  let params_n=crate::params_ecap::params(&crate::commands::view(&journal).unwrap().document).unwrap();
  assert_eq!(params_n,puente.project().params);
  assert_eq!(params_n["intent|proyecto|meta"],
   douno_core::ParamValue::Text{v:"fiesta calida 60s vertical".into()});
  assert_eq!(params_n["eval|proyecto|q"],douno_core::ParamValue::Num{v:0.55});
  assert!(!params_n.contains_key("color|clip:101|exposure"),"protegida intacta");
  // Lecturas idénticas (cuerpo compartido).
  for (c,a) in [("intent.get",json!({})),("mem.get",json!({})),
                ("eval.q",json!({"I":1,"R":0.5,"N":0,"E":0.5,"T":1,"C":0.5})),
                ("research.query",json!({"q":"suministrada"})),
                ("plan.get",json!({})),("ref.get",json!({})),("sem.get",json!({}))]{
   let esperado=ecap::read(c,&a,&puente.project().params).unwrap().unwrap();
   let r=nativo.ecap(json!({"c":c,"a":a})).unwrap();
   assert_eq!(r["ok"],json!(1),"{c}: {r}");
   for (k,v) in esperado.as_object().unwrap(){
    assert_eq!(&r[k],v,"{c}.{k} diverge: {r}");
   }
   assert_eq!(r["contrato"],json!(douno_core::mcp_contract::digest()));
  }
  // exec.log y budget.get nativos leen el journal/params reales.
  let r=nativo.ecap(json!({"c":"exec.log","a":{"since":0}})).unwrap();
  assert_eq!(r["total"],json!(8),"{r}");
  let r=nativo.ecap(json!({"c":"budget.get","a":{}})).unwrap();
  assert_eq!(r["tk_max"],json!(100000),"{r}");
  let r=nativo.ecap(json!({"c":"cap.require","a":{"c":"mem.set"}})).unwrap();
  assert_eq!(r["cap"]["nativo"],json!("project_ecap"),"{r}");
  // Undo en ambas: rev+1 y params anteriores exactos.
  puente.undo().unwrap();
  let prev=nativo.preview(json!({"expected_revision":rev,"request_id":"undo-ecap",
   "change":{"action":"undo"}})).unwrap();
  let token=prev["preview_token"].as_str().unwrap().to_string();
  let r=nativo.commit(json!({"preview_token":token})).unwrap();
  assert_eq!(r["receipt"]["revision"],json!(puente.status().revision));
  let params_n=crate::params_ecap::params(&crate::commands::view(&journal).unwrap().document).unwrap();
  assert_eq!(params_n,puente.project().params,"undo diverge");
  assert!(!params_n.contains_key("budget|proyecto|tk_max"));
  drop(nativo);drop(puente);
  std::fs::remove_dir_all(&raiz).unwrap();
 }

 #[test]
 fn ecap_nativo_permisos_base_rev_y_dry_run(){
  let raiz=raiz("permisos");
  let journal=raiz.join("nativo");
  crate::commands::create(&journal,"test").unwrap();
  // Sin ediciones habilitadas: lectura sí, mutación no, dry_run sí.
  let mut scope=ProjectScope::open(&journal,false).unwrap();
  let r=scope.ecap(json!({"c":"intent.get","a":{}})).unwrap();
  assert_eq!(r["meta"],Value::Null);
  assert!(scope.ecap(json!({"c":"intent.set","base_rev":0,"a":{"meta":"x"}})).is_err());
  let r=scope.ecap(json!({"c":"intent.set","base_rev":0,"dry_run":true,"a":{"meta":"x"}})).unwrap();
  assert_eq!(r["dry"],json!(1),"{r}");
  assert_eq!(crate::commands::status(&journal).unwrap().revision,0);
  // Con ediciones: base_rev ausente/obsoleta abstiene sin rev.
  let mut scope=ProjectScope::open(&journal,true).unwrap();
  let r=scope.ecap(json!({"c":"intent.set","a":{"meta":"x"}})).unwrap();
  assert_eq!(r["ok"],json!(0),"{r}");
  let r=scope.ecap(json!({"c":"intent.set","base_rev":9,"a":{"meta":"x"}})).unwrap();
  assert_eq!(r["e"],json!("base_rev_obsoleta"),"{r}");
  let r=scope.ecap(json!({"c":"intent.set","base_rev":0,"a":{"meta":"fiesta","prot":["exposure"]}})).unwrap();
  assert_eq!(r["r"],json!(1),"{r}");
  assert_eq!(r["used"]["pm"],json!(["intent|proyecto|meta","intent|proyecto|protegidos"]));
  // Repetir idéntico: abstención sin ruido, no revisión nueva.
  let r=scope.ecap(json!({"c":"intent.set","base_rev":1,"a":{"meta":"fiesta","prot":["exposure"]}})).unwrap();
  assert_eq!(r["abst"],json!(1),"{r}");
  assert_eq!(crate::commands::status(&journal).unwrap().revision,1);
  // Protegida por nombre: set_param directo vía preview también abstiene.
  let r=scope.preview(json!({"expected_revision":1,"request_id":"prot",
   "change":{"action":"edit","ops":[{"op":"set_param","domain":"color","target":"proyecto","name":"exposure","value":1}]}}));
  assert!(r.is_err()&&r.unwrap_err().to_string().contains("protegida"));
  // Desconocido y lectura en plan: error nombrado.
  let r=scope.ecap(json!({"c":"no.existe","a":{}})).unwrap();
  assert_eq!(r["ok"],json!(0),"{r}");
  let r=scope.ecap(json!({"ops":[{"c":"intent.get","a":{}}],"base_rev":1})).unwrap();
  assert_eq!(r["ok"],json!(0),"{r}");
  drop(scope);
  std::fs::remove_dir_all(&raiz).unwrap();
 }

 /// Journal nativo con un WAV sintético registrado por el operador
 /// (sin material de Mau): base de org/ref/ex nativos.
 fn journal_con_wav(nombre:&str)->(std::path::PathBuf,std::path::PathBuf,String){
  let raiz=raiz(nombre);
  let journal=raiz.join("nativo");
  crate::commands::create(&journal,"test").unwrap();
  // WAV PCM24 estéreo 48k (formato derivado que exige la ingesta),
  // 2 s de seno 440 Hz a -12 dBFS aprox.
  let wav=raiz.join("tono.wav");
  let frames=96000usize;
  let mut bytes:Vec<u8>=Vec::new();
  let data_len=(frames*6) as u32;
  bytes.extend_from_slice(b"RIFF");bytes.extend_from_slice(&(36+data_len).to_le_bytes());
  bytes.extend_from_slice(b"WAVEfmt ");bytes.extend_from_slice(&16u32.to_le_bytes());
  bytes.extend_from_slice(&1u16.to_le_bytes());bytes.extend_from_slice(&2u16.to_le_bytes());
  bytes.extend_from_slice(&48000u32.to_le_bytes());bytes.extend_from_slice(&288000u32.to_le_bytes());
  bytes.extend_from_slice(&6u16.to_le_bytes());bytes.extend_from_slice(&24u16.to_le_bytes());
  bytes.extend_from_slice(b"data");bytes.extend_from_slice(&data_len.to_le_bytes());
  for i in 0..frames{
   let v=(0.25*(2.0*std::f64::consts::PI*440.0*i as f64/48000.0).sin()*8388607.0) as i32;
   bytes.extend_from_slice(&v.to_le_bytes()[..3]);bytes.extend_from_slice(&v.to_le_bytes()[..3]);
  }
  std::fs::write(&wav,&bytes).unwrap();
  // La ingesta exige rutas canónicas, también en Windows (prefijo
  // \\?\ de canonicalize). El fixture debe respetar el mismo contrato
  // que prepare_with_color, sin relajar la verificación de identidad.
  let wav=std::fs::canonicalize(&wav).unwrap();
  let path=crate::strpath(&wav).unwrap();
  let sha=crate::hash(&wav).unwrap();
  let media=crate::media_ingestion::Record{assumed_709:false,
   kind:crate::media_ingestion::Kind::Audio,
   source_path:path.clone(),source_sha256:sha.clone(),
   media_path:path,media_sha256:sha.clone(),
   frames:60,has_audio:true};
  crate::commands::commit(&journal,crate::commands::Request{expected_revision:0,
   request_id:"registro-operador".into(),
   change:crate::commands::Action::Edit{ops:vec![crate::commands::Edit::RegisterMedia{media}]}}).unwrap();
  (raiz,journal,sha)
 }

 #[test]
 fn org_nativo_tag_save_query_y_undo(){
  let (raiz,journal,sha)=journal_con_wav("org");
  let mut scope=ProjectScope::open(&journal,true).unwrap();
  // Asset no registrado: abstención, sin revisión.
  let r=scope.ecap(json!({"c":"org.tag","base_rev":1,"a":{"as":"0".repeat(64),"rating":5}})).unwrap();
  assert_eq!(r["abst"],json!(1),"{r}");
  assert_eq!(crate::commands::status(&journal).unwrap().revision,1);
  // Rating+tag journalados en params meta (mismas claves puente).
  let r=scope.ecap(json!({"c":"org.tag","base_rev":1,"a":{"as":sha,"rating":4.5,"tag":"buena"}})).unwrap();
  assert_eq!(r["r"],json!(2),"{r}");
  let params=crate::params_ecap::params(&crate::commands::view(&journal).unwrap().document).unwrap();
  assert_eq!(params[&format!("meta|asset:{sha}|rating")],douno_core::ParamValue::Num{v:4.5});
  assert_eq!(params[&format!("meta|asset:{sha}|tag:buena")],douno_core::ParamValue::Bool{v:true});
  // Colección inteligente = regla; query la reevalúa.
  let r=scope.ecap(json!({"c":"org.save","base_rev":2,"a":{"nombre":"buenas","regla":{"tag":"buena","rating_min":4}}})).unwrap();
  assert_eq!(r["r"],json!(3),"{r}");
  let r=scope.ecap(json!({"c":"org.query","a":{"coleccion":"buenas"}})).unwrap();
  assert_eq!(r["total"],json!(1),"{r}");
  assert_eq!(r["assets"][0]["id"],json!(sha));
  assert_eq!(r["assets"][0]["dur_s"],json!(2.0));
  assert_eq!(r["colecciones"],json!(["buenas"]));
  // Reclasificar fuera: la colección lo expulsa sin tocar la regla.
  let r=scope.ecap(json!({"c":"org.tag","base_rev":3,"a":{"as":sha,"rating":1}})).unwrap();
  assert_eq!(r["r"],json!(4),"{r}");
  let r=scope.ecap(json!({"c":"org.query","a":{"coleccion":"buenas"}})).unwrap();
  assert_eq!(r["total"],json!(0),"{r}");
  // Filtro directo audio+usado; colección inexistente error nombrado.
  let r=scope.ecap(json!({"c":"org.query","a":{"audio":true,"usado":false}})).unwrap();
  assert_eq!(r["total"],json!(1),"{r}");
  let r=scope.ecap(json!({"c":"org.query","a":{"coleccion":"nope"}})).unwrap();
  assert_eq!(r["ok"],json!(0),"{r}");
  // Undo exacto del último tag: rating vuelve a 4.5.
  let prev=scope.preview(json!({"expected_revision":4,"request_id":"undo-org",
   "change":{"action":"undo"}})).unwrap();
  let token=prev["preview_token"].as_str().unwrap().to_string();
  scope.commit(json!({"preview_token":token})).unwrap();
  let r=scope.ecap(json!({"c":"org.query","a":{"coleccion":"buenas"}})).unwrap();
  assert_eq!(r["total"],json!(1),"{r}");
  drop(scope);
  std::fs::remove_dir_all(&raiz).unwrap();
 }

 #[test]
 fn ref_nativo_profile_set_get_y_abstenciones(){
  let (raiz,journal,sha)=journal_con_wav("ref");
  let mut scope=ProjectScope::open(&journal,true).unwrap();
  // Sin firma: ref.get abstiene nombrado en abs[].
  let r=scope.ecap(json!({"c":"ref.get","a":{}})).unwrap();
  assert_eq!(r["firmas"],json!([]),"{r}");
  assert!(r["abs"][0].as_str().unwrap().contains("ref.profile"),"{r}");
  // Asset no registrado: abstención sin revisión.
  let r=scope.ecap(json!({"c":"ref.profile","base_rev":1,"a":{"asset":"0".repeat(64)}})).unwrap();
  assert_eq!(r["abst"],json!(1),"{r}");
  assert_eq!(crate::commands::status(&journal).unwrap().revision,1);
  // Dry-run mide sin journalar.
  let r=scope.ecap(json!({"c":"ref.profile","base_rev":1,"dry_run":true,
   "a":{"asset":sha,"nombre":"tono-ref","decision":"adaptar"}})).unwrap();
  assert_eq!(r["dry"],json!(1),"{r}");
  assert_eq!(r["firma"]["id"],json!("ref-tono-ref"),"{r}");
  assert!(r["firma"]["lufs"].as_f64().is_some(),"{r}");
  assert_eq!(crate::commands::status(&journal).unwrap().revision,1);
  // Aplicado: firma troceada + memoria audiovisual journaladas.
  let r=scope.ecap(json!({"c":"ref.profile","base_rev":1,
   "a":{"asset":sha,"nombre":"tono-ref","decision":"adaptar"}})).unwrap();
  assert_eq!(r["r"],json!(2),"{r}");
  let params=crate::params_ecap::params(&crate::commands::view(&journal).unwrap().document).unwrap();
  assert!(params.contains_key("ref|ref-tono-ref|sig_n"));
  assert!(params.contains_key("memoria|audiovisual|ref:ref-tono-ref"));
  // ref.get compacto y completo; id desconocido error nombrado.
  let r=scope.ecap(json!({"c":"ref.get","a":{}})).unwrap();
  assert_eq!(r["firmas"][0]["id"],json!("ref-tono-ref"),"{r}");
  let r=scope.ecap(json!({"c":"ref.get","a":{"id":"ref-tono-ref"}})).unwrap();
  assert_eq!(r["firma"]["asset"],json!(sha),"{r}");
  assert!(r["firma"]["loudness"]["integrado_lufs"].as_f64().is_some(),"{r}");
  let r=scope.ecap(json!({"c":"ref.get","a":{"id":"nope"}})).unwrap();
  assert_eq!(r["ok"],json!(0),"{r}");
  // ref.set rico cambia decisión del rasgo loudness.
  let r=scope.ecap(json!({"c":"ref.set","base_rev":2,
   "a":{"id":"ref-tono-ref","rasgo":"loudness","decision":"descartar"}})).unwrap();
  assert_eq!(r["r"],json!(3),"{r}");
  let r=scope.ecap(json!({"c":"ref.get","a":{"id":"ref-tono-ref"}})).unwrap();
  let rasgo=r["firma"]["rasgos"].as_array().unwrap().iter()
   .find(|x|x["clave"]=="loudness").unwrap();
  assert_eq!(rasgo["decision"],json!("descartar"),"{r}");
  drop(scope);
  std::fs::remove_dir_all(&raiz).unwrap();
 }

 /// Certificación fase5: MCP nativo -> journal -> preview/commit
 /// -> percepción -> export, con research/sem estructurados,
 /// ledger integral persistente y budget.usage (antes solo puente).
 #[test]
 fn fase5_certificacion_mcp_journal_preview_export(){
  let (raiz,journal,sha)=journal_con_wav("fase5-cert");
  let mut scope=ProjectScope::open(&journal,true).unwrap();
  // Organización + research/sem estructurados journalados.
  let r=scope.ecap(json!({"c":"org.tag","base_rev":1,"a":{"as":sha,"rating":5,"tag":"buena"}})).unwrap();
  assert_eq!(r["r"],json!(2),"{r}");
  let r=scope.ecap(json!({"c":"research.note","base_rev":2,"a":{
   "titulo":"Ritmo fiesta","texto":"cortes en beat","fuente":"referencia usuario",
   "conf":0.8,"decision":"adaptar","evidencia":[[0,90]]}})).unwrap();
  assert_eq!(r["r"],json!(3),"{r}");
  let r=scope.ecap(json!({"c":"research.get","a":{}})).unwrap();
  assert_eq!(r["research"][0][0],json!("ritmo-fiesta"),"{r}");
  let r=scope.ecap(json!({"c":"sem.set","base_rev":3,"a":{
   "kind":"persona","nombre":"Karen","tgt":"proyecto","conf":0.9}})).unwrap();
  assert_eq!(r["r"],json!(4),"{r}");
  let r=scope.ecap(json!({"c":"sem.get","a":{"kind":"persona"}})).unwrap();
  assert_eq!(r["sem"][0][2],json!("Karen"),"{r}");
  // Voz abierta journalada (ningún tipo rechazado).
  let r=scope.ecap(json!({"c":"au.voice","base_rev":4,"a":{
   "catalogo_id":"douno-cine","emocion":"cinematografica","velocidad":0.95}})).unwrap();
  assert_eq!(r["r"],json!(5),"{r}");
  // Preview -> commit de una op de edición tipada + undo exacto.
  let prev=scope.preview(json!({"expected_revision":5,"request_id":"fase5-rol",
   "change":{"action":"edit","ops":[{"op":"define_role","id":"principal",
    "label":{"name":"Principal","color":[200,40,40],"parent":null,"enabled":true}}]}})).unwrap();
  let token=prev["preview_token"].as_str().unwrap().to_string();
  let r=scope.commit(json!({"preview_token":token})).unwrap();
  assert_eq!(r["receipt"]["revision"],json!(6),"{r}");
  // Percepción lv0 medida sobre el journal real.
  let r=scope.ecap(json!({"c":"perception.get","a":{"lv":0}})).unwrap();
  assert_eq!(r["ok"],json!(1),"{r}");
  // budget.usage + libro integral por fases.
  let r=scope.ecap(json!({"c":"budget.usage","a":{
   "input_tk":1000,"output_tk":200,"razonamiento_tk":300,"fuente":"proveedor-test"}})).unwrap();
  assert_eq!(r["ok"],json!(1),"{r}");
  let r=scope.ecap(json!({"c":"budget.get","a":{}})).unwrap();
  assert_eq!(r["usage"]["estado"],json!("reportado"),"{r}");
  assert_eq!(r["razonamiento_tk"],json!(300),"{r}");
  assert_eq!(r["total_parcial"],json!(0),"{r}");
  assert!(r["fases"].as_array().unwrap().iter()
   .any(|f|f[0]==json!("ecap")),"{r}");
  assert!(r["total_tk"].as_u64().unwrap()>300,"{r}");
  let total=r["total_tk"].as_u64().unwrap();
  // Export: dry-run declara ruta sin archivos; entrega sin vídeo
  // abstiene nombrada (nunca éxito fingido).
  let r=scope.ecap(json!({"c":"ex.out","base_rev":6,"dry_run":true,"a":{"out":"prog.mp4"}})).unwrap();
  assert_eq!(r["dry"],json!(1),"{r}");
  assert!(!journal.join("entregas/prog.mp4").exists());
  // El ledger sobrevive a reabrir la sesión MCP.
  drop(scope);
  assert!(journal.join("token-ledger.json").exists());
  let mut scope=ProjectScope::open(&journal,true).unwrap();
  let r=scope.ecap(json!({"c":"budget.get","a":{}})).unwrap();
  assert!(r["total_tk"].as_u64().unwrap()>=total,"{r}");
  assert_eq!(r["usage"]["reportes"],json!(1),"{r}");
  drop(scope);
  std::fs::remove_dir_all(&raiz).unwrap();
 }

 #[test]
 fn ex_out_nativo_params_dry_abstenciones_y_entrega(){
  let (raiz,journal,_sha)=journal_con_wav("exout");
  let mut scope=ProjectScope::open(&journal,true).unwrap();
  // n/v journala param export (misma clave puente), undo exacto.
  let r=scope.ecap(json!({"c":"ex.out","base_rev":1,"a":{"n":"preset","v":"mp4_distribucion"}})).unwrap();
  assert_eq!(r["r"],json!(2),"{r}");
  let params=crate::params_ecap::params(&crate::commands::view(&journal).unwrap().document).unwrap();
  assert_eq!(params["export|proyecto|preset"],
   douno_core::ParamValue::Text{v:"mp4_distribucion".into()});
  // Ruta fuera de entregas/: rechazada, no crea nada.
  let r=scope.ecap(json!({"c":"ex.out","base_rev":2,"a":{"out":"../fuera.mp4"}})).unwrap();
  assert_eq!(r["ok"],json!(0),"{r}");
  assert!(!raiz.join("fuera.mp4").exists());
  // draft: abstención nombrada.
  let r=scope.ecap(json!({"c":"ex.out","base_rev":2,"a":{"out":"x.mp4","draft":true}})).unwrap();
  assert_eq!(r["abst"],json!(1),"{r}");
  // base_rev obsoleta: no entrega.
  let r=scope.ecap(json!({"c":"ex.out","base_rev":1,"a":{"out":"x.mp4"}})).unwrap();
  assert_eq!(r["e"],json!("base_rev_obsoleta"),"{r}");
  // Dry-run: ruta declarada sin archivos.
  let r=scope.ecap(json!({"c":"ex.out","base_rev":2,"dry_run":true,"a":{"out":"prog.mp4"}})).unwrap();
  assert_eq!(r["dry"],json!(1),"{r}");
  assert_eq!(r["ruta"],json!("programa_completo_mp4"),"{r}");
  assert!(!journal.join("entregas/prog.mp4").exists());
  // Entrega real por preset sobre journal sin vídeo: abstención
  // nombrada de entrega_propia, sin archivo ni recibo engañosos.
  let r=scope.ecap(json!({"c":"ex.out","base_rev":2,"a":{"out":"master.y4m"}})).unwrap();
  assert_eq!(r["abst"],json!(1),"{r}");
  assert!(!journal.join("entregas/master.y4m").exists());
  assert!(!journal.join("entregas/master.y4m.recibo.json").exists());
  // Salida existente no se sobrescribe.
  std::fs::create_dir_all(journal.join("entregas")).unwrap();
  std::fs::write(journal.join("entregas/ya.mp4"),b"previo").unwrap();
  let r=scope.ecap(json!({"c":"ex.out","base_rev":2,"a":{"out":"ya.mp4"}})).unwrap();
  assert_eq!(r["abst"],json!(1),"{r}");
  assert_eq!(std::fs::read(journal.join("entregas/ya.mp4")).unwrap(),b"previo");
  drop(scope);
  std::fs::remove_dir_all(&raiz).unwrap();
 }
}
