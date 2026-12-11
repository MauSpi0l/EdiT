//! Chromium principal graphics provider. Typed Canvas2D scenes, offline and interactive.
//! Native media slots never enter the browser; captures remain straight sRGB8.
//! Standalone captures use bounded cold windows; dynamic delivery and interactive monitor use isolated CDP pipes.
#![forbid(unsafe_code)]
use super::*;
use std::{collections::{BTreeMap,VecDeque},time::Instant};
use douno_core::project_v2::{Role,Source};
use douno_linear_render::authority::{self,Signal};
const MAX_PACKET:usize=4*1024*1024;
const CACHE_LIMIT:usize=8*1024*1024;
const MAX_WIRE:u64=9*1024*1024;
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]pub struct Key{frame:u64,rect:[f64;4],opacity:f64}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]pub enum Shape{Rectangle,Ellipse}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]pub struct Graphic{shape:Shape,start:u64,end:u64,rgba:[u8;4],keys:Vec<Key>}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]pub struct Band{after_video_track:Option<String>,graphics:Vec<Graphic>}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]pub struct Request{pub revision:u64,pub document_sha256:String,pub width:u32,pub height:u32,pub bands:Vec<Band>,pub frames:Vec<u64>}
fn signal()->Signal{Signal{matrix:authority::Matrix::Rgb,range:authority::Range::Full,layout:authority::Layout::Rgb,bits:8,alpha:authority::Alpha::Straight,intent:authority::Intent::Srgb,chroma:None,peak_nits:None,route:authority::Route::ChromiumSdrLayer}}
fn validate(q:&Request,d:&migration::Document)->Result<usize>{validate_limit(q,d,MAX_PACKET)}
const INTERACTIVE_PACKET:usize=32*1024*1024;
fn validate_limit(q:&Request,d:&migration::Document,limit:usize)->Result<usize>{
 signal().validate()?;let total:u64=d.sequence.frames.try_into()?;
 if q.width<2||q.height<2||q.width>3840||q.height>2160||q.bands.is_empty()||q.bands.len()>8||q.frames.is_empty()||q.frames.len()>64||q.frames.iter().any(|f|*f>=total){return Err(err("Chromium request geometry/range budget"))}
 let bytes=(q.width as usize).checked_mul(q.height as usize).and_then(|v|v.checked_mul(4*q.bands.len())).ok_or("Capture byte overflow")?;
 if bytes>limit{return Err(err("Chromium band packet exceeds route budget"))}
 let mut seen=HashSet::new();let mut n=0;
 for b in &q.bands{
  if !seen.insert(b.after_video_track.as_deref())||b.after_video_track.as_ref().is_some_and(|id|!d.sequence.tracks.iter().any(|t|t.role==Role::Video&&t.id==*id)){return Err(err("Duplicate or unknown graphics band anchor"))}
  for g in &b.graphics{
   n+=1;if n>128||g.start>=g.end||g.end>total||g.keys.is_empty()||g.keys.len()>64||g.keys[0].frame!=g.start||g.keys.last().unwrap().frame>=g.end||g.keys.windows(2).any(|w|w[0].frame>=w[1].frame){return Err(err("Invalid graphic interval or keyframes"))}
   if g.keys.iter().any(|k|!k.opacity.is_finite()||!(0.0..=1.).contains(&k.opacity)||k.rect.iter().any(|v|!v.is_finite()||v.abs()>4.)||k.rect[2]<0.||k.rect[3]<0.){return Err(err("Invalid graphic geometry or opacity"))}
  }
 }
 Ok(bytes)
}
fn order(d:&migration::Document,q:&Request,f:u64)->Result<Vec<Value>>{
 let mut out=vec![];
 let band=|track:Option<&str>|q.bands.iter().position(|b|b.after_video_track.as_deref()==track);
 if let Some(i)=band(None){out.push(json!({"kind":"chromium_sdr","band":i}));}
 let at=d.sequence.profile.checked_samples_at(f)?;
 for t in d.sequence.tracks.iter().filter(|t|t.role==Role::Video){
  if let Some(i)=t.items.iter().find(|i|i.timeline.start.ticks<=f as i64&&i.timeline.end_exclusive.ticks>f as i64){
   let Source::Media(asset)=&i.source else{return Err(err("Invalid native media slot"))};
   let origin=d.sequence.profile.checked_samples_at(i.timeline.start.ticks.try_into()?)?;
   let sample=i.source_range.start.ticks.checked_add(at-origin).ok_or("Native sample overflow")?;
   out.push(json!({"kind":"native_media","track":t.id,"item":i.id,"source_sha256":asset,"source_sample":sample,"local_frame":f-i.timeline.start.ticks as u64,"effects":i.effects,"route":"native_high_depth"}));
  }
  if let Some(i)=band(Some(&t.id)){out.push(json!({"kind":"chromium_sdr","band":i}));}
 }
 Ok(out)
}
fn file_url(path:&Path)->Result<String>{
 let raw=path.to_str().ok_or("Non-UTF8 Chromium scratch path")?.replace('\\',"/");
 let raw=raw.strip_prefix("//?/").unwrap_or(&raw);
 if raw.starts_with("//")||raw.starts_with("UNC/"){return Err(err("Chromium scratch must be local"))}
 let mut url=String::from("file://");if !raw.starts_with('/'){url.push('/')}
 for b in raw.bytes(){if b.is_ascii_alphanumeric()||b"/:-._~".contains(&b){url.push(b as char)}else{url.push_str(&format!("%{b:02X}"))}}
 Ok(url)
}
const JS:&str=r#"
let captureCanvas=null,captureContext=null;const staticPixels=new Map();
const hex=Array.from({length:256},(_,i)=>i.toString(16).padStart(2,'0'));
function render(S,binary=false){
if(!captureCanvas||captureCanvas.width!==S.width||captureCanvas.height!==S.height){
 staticPixels.clear();captureCanvas=document.createElement('canvas');captureCanvas.width=S.width;captureCanvas.height=S.height;
 captureContext=captureCanvas.getContext('2d',{alpha:true,colorSpace:'srgb',willReadFrequently:true});
}
const ctx=captureContext;if(!ctx)throw Error('No Canvas2D');
const pixelBytes=S.width*S.height*4,packetBytes=16+pixelBytes;
const wire=binary?new Uint8Array((S.end-S.start)*S.bands.length*packetBytes):null;
const view=wire?new DataView(wire.buffer):null;let offset=0;
function values(g,f){
 let a=g.keys[0],b=a;
 for(const k of g.keys){if(k.frame<=f){a=k;b=k}else{b=k;break}}
 const t=b.frame===a.frame?0:(f-a.frame)/(b.frame-a.frame);
 return {rect:a.rect.map((v,i)=>v+(b.rect[i]-v)*t),opacity:a.opacity+(b.opacity-a.opacity)*t}
}
let lines=[];
const staticKeys=S.bands.map((band,i)=>{
 const stable=band.every(g=>g.start<=S.start&&g.end>=S.end&&g.keys.length===1);
 const key=stable?JSON.stringify(band):null;
 if(!stable||staticPixels.get(i)?.key!==key)staticPixels.delete(i);
 return key;
});
for(let f=S.start;f<S.end;f++){
 for(let i=0;i<S.bands.length;i++){
  let pixels=staticKeys[i]!==null?staticPixels.get(i)?.pixels:null;
  if(!pixels){
  ctx.clearRect(0,0,S.width,S.height);
  for(const g of S.bands[i]){
   if(f<g.start||f>=g.end)continue;
   const v=values(g,f),r=v.rect.map((x,j)=>x*(j%2===0?S.width:S.height));
   ctx.globalAlpha=v.opacity;ctx.fillStyle='rgba('+g.rgba.slice(0,3).join(',')+','+(g.rgba[3]/255)+')';
   if(g.shape==='rectangle'){ctx.fillRect(...r)}else if(r[2]>0&&r[3]>0){ctx.beginPath();ctx.ellipse(r[0]+r[2]/2,r[1]+r[3]/2,r[2]/2,r[3]/2,0,0,2*Math.PI);ctx.fill()}
  }
  ctx.globalAlpha=1;pixels=ctx.getImageData(0,0,S.width,S.height,{colorSpace:'srgb'}).data;
  if(staticKeys[i]!==null)staticPixels.set(i,{key:staticKeys[i],pixels});
  }
  if(binary){
   view.setBigUint64(offset,BigInt(f),true);view.setUint32(offset+8,i,true);view.setUint32(offset+12,pixelBytes,true);
   wire.set(pixels,offset+16);offset+=packetBytes;
  }else{let line='';for(let k=0;k<pixels.length;k++)line+=hex[pixels[k]];lines.push(f+':'+i+':'+line);}
 }
}
return binary?wire:lines.join('\n');
}
"#;
struct ChildGuard(std::process::Child);
impl Drop for ChildGuard{fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}
fn run_browser(exe:&Path,temp:&Path,html:&Path,r:&Runner)->Result<Vec<u8>>{
 let stdout=temp.join("stdout");let stderr=temp.join("stderr");
 let mut cmd=Command::new(exe);cmd.args(["--headless=new","--dump-dom","--disable-gpu","--disable-background-networking","--disable-component-update","--disable-sync","--disable-extensions","--no-first-run","--no-default-browser-check","--host-resolver-rules=MAP * ~NOTFOUND"]).arg(format!("--user-data-dir={}",strpath(&temp.join("profile"))?));
 // Explicit test-only opt-in for isolated CI hosts lacking Chrome sandbox.
 if env::var("EDIT_CHROMIUM_TEST_NO_SANDBOX").as_deref()==Ok("1"){cmd.arg("--no-sandbox");}
 cmd.arg(file_url(html)?).stdin(Stdio::null()).stdout(File::create(&stdout)?).stderr(File::create(&stderr)?);
 #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
 let mut child=ChildGuard(cmd.spawn()?);let start=Instant::now();
 loop{r.check()?;if start.elapsed()>Duration::from_secs(30)||fs::metadata(&stdout)?.len()>MAX_WIRE||fs::metadata(&stderr)?.len()>1024*1024{return Err(err("Chromium timeout or output budget"))}if let Some(status)=child.0.try_wait()?{if !status.success(){return Err(err(format!("Chromium exited: {status}")))}break}std::thread::sleep(Duration::from_millis(10));}
 if fs::metadata(&stdout)?.len()>MAX_WIRE{return Err(err("Chromium output exceeds budget"))}Ok(fs::read(stdout)?)
}
fn nibble(b:u8)->Result<u8>{match b{b'0'..=b'9'=>Ok(b-b'0'),b'a'..=b'f'=>Ok(b-b'a'+10),_=>Err(err("Invalid Chromium raster hex"))}}
fn parse(bytes:&[u8],start:u64,end:u64,bands:usize,frame_bytes:usize)->Result<Vec<Vec<u8>>>{
 let s=std::str::from_utf8(bytes)?;let content=s.split_once("<pre id=\"edit-rgba\">").and_then(|(_,s)|s.split_once("</pre>")).ok_or("Missing Chromium capture")?.0;
 parse_content(content,start,end,bands,frame_bytes)
}
fn parse_content(content:&str,start:u64,end:u64,bands:usize,frame_bytes:usize)->Result<Vec<Vec<u8>>>{
 let mut lines=content.lines();let mut out=vec![];
 for f in start..end{for b in 0..bands{let line=lines.next().ok_or("Missing Chromium frame")?;let prefix=format!("{f}:{b}:");let raw=line.strip_prefix(&prefix).ok_or("Chromium frame/band identity mismatch")?.as_bytes();if raw.len()!=frame_bytes*2{return Err(err("Chromium raster size mismatch"))}let mut p=Vec::with_capacity(frame_bytes);for x in raw.chunks_exact(2){p.push(nibble(x[0])?*16+nibble(x[1])?)}out.push(p);}}
 if lines.next().is_some(){return Err(err("Unexpected extra Chromium raster"))}Ok(out)
}
/// Binary transport: exact frame/band ID, length and RGBA payload; no hex expansion.
fn parse_binary(bytes:&[u8],start:u64,end:u64,bands:usize,frame_bytes:usize)->Result<Vec<Vec<u8>>>{
 let packet=frame_bytes.checked_add(16).ok_or("Chromium packet overflow")?;
 let count=usize::try_from(end.checked_sub(start).ok_or("Chromium frame interval")?)?.checked_mul(bands).ok_or("Chromium packet count overflow")?;
 if packet.checked_mul(count)!=Some(bytes.len()){return Err(err("Chromium binary wire size mismatch"))}
 let mut frames=Vec::with_capacity(count);
 for (i,p) in bytes.chunks_exact(packet).enumerate(){
  let f=u64::from_le_bytes(p[..8].try_into()?);let b=u32::from_le_bytes(p[8..12].try_into()?) as usize;let n=u32::from_le_bytes(p[12..16].try_into()?) as usize;
  if f!=start+(i/bands)as u64||b!=i%bands||n!=frame_bytes{return Err(err("Chromium binary frame/band identity mismatch"))}
  frames.push(p[16..].to_vec());
 }Ok(frames)
}
#[cfg(test)]mod binary_tests{use super::*;
 #[test]fn wire_frame_identity(){let mut p=Vec::new();p.extend(7u64.to_le_bytes());p.extend(0u32.to_le_bytes());p.extend(4u32.to_le_bytes());p.extend([1,2,3,4]);assert_eq!(parse_binary(&p,7,8,1,4).unwrap(),vec![vec![1,2,3,4]]);assert!(parse_binary(&p,8,9,1,4).is_err());assert!(parse_binary(&p[..19],7,8,1,4).is_err());}
}
struct Window{start:u64,end:u64,frames:Vec<Vec<u8>>,bytes:usize}
fn window(exe:&Path,q:&Request,start:u64,end:u64,r:&Runner)->Result<Window>{
 let t=Temp::new(&env::temp_dir())?;let path=t.0.join("scene.html");let graphics=q.bands.iter().map(|b|&b.graphics).collect::<Vec<_>>();
 let scene=serde_json::to_string(&json!({"width":q.width,"height":q.height,"start":start,"end":end,"bands":graphics}))?.replace('<',"\\u003c");
 let page=format!("<!doctype html><meta charset=utf-8><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; script-src 'unsafe-inline'; connect-src 'none'; img-src 'none'; media-src 'none'\"><pre id=\"edit-rgba\"></pre><script>const S={scene};{JS}document.getElementById('edit-rgba').textContent=render(S);</script>");
 fs::write(&path,page)?;let result=run_browser(exe,&t.0,&path,r)?;let frames=parse(&result,start,end,q.bands.len(),q.width as usize*q.height as usize*4)?;let bytes=frames.iter().map(Vec::len).sum();Ok(Window{start,end,frames,bytes})
}

/// CDP messages use private inherited pipes, never network navigation. Each
/// command is issued only by this typed renderer, not by Studio clients.
const CDP_LIMIT:usize=48*1024*1024;
fn cdp_message(input:&mut impl std::io::BufRead)->Result<Vec<u8>>{
 let mut result=Vec::new();
 loop{
  let data=input.fill_buf()?;if data.is_empty(){return Err(err("Chromium CDP pipe closed"))}
  let end=data.iter().position(|v|*v==0);let n=end.unwrap_or(data.len());
  if result.len().checked_add(n).is_none_or(|v|v>CDP_LIMIT){return Err(err("Chromium CDP response exceeds budget"))}
  result.extend_from_slice(&data[..n]);input.consume(n+usize::from(end.is_some()));
  if end.is_some(){return Ok(result)}
 }
}
fn base64_bytes(s:&str,expected:usize)->Result<Vec<u8>>{
 if s.len()!=expected.div_ceil(3)*4{return Err(err("Chromium base64 length mismatch"))}
 let value=|v:u8|->Result<u8>{Ok(match v{b'A'..=b'Z'=>v-b'A',b'a'..=b'z'=>v-b'a'+26,b'0'..=b'9'=>v-b'0'+52,b'+'=>62,b'/'=>63,_=>return Err(err("Invalid Chromium base64"))})};
 let mut out=Vec::with_capacity(expected);
 for (i,q) in s.as_bytes().chunks_exact(4).enumerate(){
  let last=i+1==s.len()/4;let a=value(q[0])?;let b=value(q[1])?;
  out.push(a<<2|b>>4);
  if q[2]==b'='{if !last||q[3]!=b'='||b&15!=0{return Err(err("Invalid Chromium base64 padding"))}continue}
  let c=value(q[2])?;out.push(b<<4|c>>2);
  if q[3]==b'='{if !last||c&3!=0{return Err(err("Invalid Chromium base64 padding"))}continue}
  out.push(c<<6|value(q[3])?);
 }
 if out.len()!=expected{return Err(err("Chromium decoded length mismatch"))}Ok(out)
}
struct PersistentBrowser{
 child:ChildGuard,_temp:Temp,stderr:PathBuf,tx:std::sync::mpsc::SyncSender<Vec<u8>>,
 rx:std::sync::mpsc::Receiver<Result<Vec<u8>>>,next:u64,session:String
}
impl PersistentBrowser{
 fn new(exe:&Path,r:&Runner)->Result<Self>{
  use std::sync::mpsc;
  let temp=Temp::new(&env::temp_dir())?;let profile=temp.0.join("profile");let stderr=temp.0.join("stderr");
  let test=env::var("EDIT_CHROMIUM_TEST_NO_SANDBOX").as_deref()==Ok("1");
  #[cfg(windows)]let mut cmd={
   let helper=env::current_exe()?.parent().ok_or("Missing runtime directory")?.join("edit-chromium-pipe.exe");
   if !helper.is_file(){return Err(err("Install edit-chromium-pipe.exe next to douno-studio.exe"))}
   let mut cmd=Command::new(helper);cmd.arg(exe).arg(&profile);if test{cmd.arg("--test-no-sandbox");}
   use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);cmd
  };
  #[cfg(unix)]let mut cmd={
   // Fixed shell program only duplicates the two inherited pipes. All path
   // and switch values are separate argv entries; no interpolation.
   let mut cmd=Command::new("/bin/sh");cmd.args(["-c","exec 3<&0 4>&1; exec \"$@\" </dev/null >/dev/null","edit-chromium"]).arg(exe);
   cmd.args(["--headless=new","--disable-gpu","--disable-background-networking","--disable-component-update","--disable-sync","--disable-extensions","--no-first-run","--no-default-browser-check","--no-proxy-server","--host-resolver-rules=MAP * ~NOTFOUND","--remote-debugging-pipe"]).arg(format!("--user-data-dir={}",strpath(&profile)?));
   if test{cmd.arg("--no-sandbox");}cmd.arg("about:blank");cmd
  };
  cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(File::create(&stderr)?);
  let mut child=ChildGuard(cmd.spawn()?);
  let mut input=child.0.stdin.take().ok_or("Missing Chromium command pipe")?;
  let output=child.0.stdout.take().ok_or("Missing Chromium response pipe")?;
  let(tx,commands)=mpsc::sync_channel::<Vec<u8>>(1);let(responses,rx)=mpsc::sync_channel::<Result<Vec<u8>>>(2);
  std::thread::spawn(move||{while let Ok(v)=commands.recv(){if input.write_all(&v).and_then(|_|input.write_all(&[0])).and_then(|_|input.flush()).is_err(){break}}});
  std::thread::spawn(move||{let mut input=BufReader::new(output);loop{let v=cdp_message(&mut input);let ok=v.is_ok();if responses.send(v).is_err()||!ok{break}}});
  let mut browser=Self{child,_temp:temp,stderr,tx,rx,next:0,session:String::new()};
  browser.call("Browser.getVersion",json!({}),false,r)?;
  let target=browser.call("Target.createTarget",json!({"url":"about:blank"}),false,r)?;
  let target=target["targetId"].as_str().ok_or("Missing Chromium target")?;
  let attached=browser.call("Target.attachToTarget",json!({"targetId":target,"flatten":true}),false,r)?;
  browser.session=attached["sessionId"].as_str().ok_or("Missing Chromium session")?.to_owned();
  browser.call("Network.enable",json!({}),true,r)?;
  browser.call("Network.setBlockedURLs",json!({"urls":["*"]}),true,r)?;
  let expr=format!("globalThis.editRender=(()=>{{{JS};return render;}})();true");
  browser.evaluate(&expr,r)?;
  Ok(browser)
 }
 fn call(&mut self,method:&str,params:Value,target:bool,r:&Runner)->Result<Value>{
  self.next=self.next.checked_add(1).ok_or("CDP command id overflow")?;let id=self.next;
  let mut command=json!({"id":id,"method":method,"params":params});if target{command["sessionId"]=json!(self.session);}
  let bytes=serde_json::to_vec(&command)?;if bytes.len()>1024*1024{return Err(err("Chromium command exceeds budget"))}
  self.tx.try_send(bytes).map_err(|_|err("Chromium command pipe unavailable"))?;
  let deadline=Instant::now()+Duration::from_secs(30);let mut events=0;
  loop{
   r.check()?;if Instant::now()>=deadline||fs::metadata(&self.stderr)?.len()>1024*1024{return Err(err(format!("Chromium CDP timeout/log budget at {method}")))}
   if let Some(status)=self.child.0.try_wait()?{return Err(err(format!("Chromium CDP exited at {method}: {status}")))}
   match self.rx.recv_timeout(Duration::from_millis(5)){
    Ok(raw)=>{let mut v:Value=serde_json::from_slice(&raw?)?;
     if v.get("id").is_none(){events+=1;if events>1024{return Err(err("Chromium CDP event budget"))}continue}
     if v["id"].as_u64()!=Some(id)||target&&v["sessionId"].as_str()!=Some(self.session.as_str()){return Err(err("Chromium CDP response identity mismatch"))}
     if v.get("error").is_some(){return Err(err(format!("Chromium CDP rejected {method}: {}",v["error"])))}
     return Ok(v["result"].take())
    },
    Err(std::sync::mpsc::RecvTimeoutError::Timeout)=>{},
    Err(_)=>return Err(err(format!("Chromium CDP disconnected at {method}")))
   }
  }
 }
 fn evaluate(&mut self,expression:&str,r:&Runner)->Result<Value>{
  let mut result=self.call("Runtime.evaluate",json!({"expression":expression,"returnByValue":true,"awaitPromise":false}),true,r)?;
  if result.get("exceptionDetails").is_some(){return Err(err("Chromium typed graphics evaluation failed"))}
  Ok(result["result"]["value"].take())
 }
 fn window(&mut self,q:&Request,start:u64,end:u64,r:&Runner)->Result<Window>{
  let graphics=q.bands.iter().map(|b|&b.graphics).collect::<Vec<_>>();
  let job=serde_json::to_string(&json!({"width":q.width,"height":q.height,"start":start,"end":end,"bands":graphics}))?;
  let frame_bytes=q.width as usize*q.height as usize*4;
  let expected=(frame_bytes+16).checked_mul(q.bands.len()).and_then(|n|n.checked_mul((end-start)as usize)).ok_or("Chromium CDP packet overflow")?;
  if expected.div_ceil(3)*4+4096>CDP_LIMIT{return Err(err("Chromium CDP packet exceeds budget"))}
  let expr=format!("(()=>{{const p=editRender({job},true);if(typeof p.toBase64==='function')return p.toBase64();let chunks=[];for(let i=0;i<p.length;i+=16384)chunks.push(String.fromCharCode(...p.subarray(i,i+16384)));return btoa(chunks.join(''));}})()");
  let v=self.evaluate(&expr,r)?;let raw=base64_bytes(v.as_str().ok_or("Missing Chromium raster")?,expected)?;
  let frames=parse_binary(&raw,start,end,q.bands.len(),frame_bytes)?;let bytes=frames.iter().map(Vec::len).sum();Ok(Window{start,end,frames,bytes})
 }
}
#[cfg(test)]mod cdp_tests{use super::*;
 #[test]fn private_pipe_framing(){let mut r=std::io::Cursor::new(b"{\"id\":1}\0{}\0");assert_eq!(cdp_message(&mut r).unwrap(),b"{\"id\":1}");assert_eq!(cdp_message(&mut r).unwrap(),b"{}");assert!(cdp_message(&mut r).is_err());}
 #[test]fn exact_base64(){assert_eq!(base64_bytes("AQIDBA==",4).unwrap(),vec![1,2,3,4]);assert_eq!(base64_bytes("AQI=",2).unwrap(),vec![1,2]);assert!(base64_bytes("AR==",1).is_err());assert!(base64_bytes("AQID",2).is_err());}
}
/// Export validated graphics bands, ordered native slots and exact timing receipts.
/// No native source path, bytes or HDR signal is ever passed into Chromium.
pub fn capture(j:&Path,q:&Request,exe:&Path,out:&Path,r:&Runner)->Result<Value>{
 let exe=fs::canonicalize(exe)?;if !exe.is_file()||out.exists(){return Err(err("Explicit Chromium executable and new output directory required"))}
 let binary_sha=hash(&exe)?;let(doc,_,status)=commands::render_snapshot(j)?;
 if status.revision!=q.revision||status.document_sha256!=q.document_sha256{return Err(err("Stale Chromium scene revision"))}
 let bytes=validate(q,&doc)?;let total:u64=doc.sequence.frames.try_into()?;let clock=timebase::Clock::new(doc.sequence.profile.fps)?;
 let window_size=(MAX_PACKET/bytes).min(av_scheduler::Plan::detect().max_batch as usize).max(1)as u64;
 let scene_sha=key(&("chromium-canvas-v1",&binary_sha,q.revision,&q.document_sha256,q.width,q.height,&q.bands))?;
 let tmp=Temp::new(parent(out))?;let dest=tmp.0.join("capture");fs::create_dir(&dest)?;
 let mut cache:VecDeque<Window>=VecDeque::new();let mut captures=0;let mut hits=0;let mut peak=0;let mut records=vec![];let mut published=BTreeMap::new();let mut resident=0;let timer=Instant::now();
 for &f in &q.frames{
  r.check()?;
  let w=if let Some(i)=cache.iter().position(|w|w.start<=f&&f<w.end){hits+=1;cache.remove(i).unwrap()}else{
   let start=f/window_size*window_size;let end=(start+window_size).min(total);
   while resident+bytes*(end-start)as usize>CACHE_LIMIT{if let Some(w)=cache.pop_front(){resident-=w.bytes}else{break}}
   captures+=1;let w=window(&exe,q,start,end,r)?;resident+=w.bytes;w
  };
  let mut layers=vec![];
  for b in 0..q.bands.len(){let raw=&w.frames[(f-w.start)as usize*q.bands.len()+b];let digest=format!("{:x}",Sha256::digest(raw));let name=format!("frame-{f}-band-{b}.rgba");
   if let Some(old)=published.get(&name){if old!=&digest{return Err(err("Repeated frame differs within session"))}}else{fs::write(dest.join(&name),raw)?;published.insert(name.clone(),digest.clone());}
   layers.push(json!({"band":b,"file":name,"sha256":digest,"bytes":raw.len(),"signal":signal()}));
  }
  records.push(json!({"frame":f,"sample_start":clock.boundary(f)?,"sample_end":clock.boundary(f+1)?,"order":order(&doc,q,f)?,"layers":layers}));
  cache.push_back(w);peak=peak.max(resident);
 }
 // Reverify actual source dependencies and journal stamp before publishing.
 let(_,_,end)=commands::render_snapshot(j)?;if end.revision!=q.revision||end.document_sha256!=q.document_sha256||hash(&exe)?!=binary_sha{return Err(err("Scene or browser identity changed during capture"))}
 let report=json!({"schema":1,"revision":q.revision,"document_sha256":q.document_sha256,"scene_sha256":scene_sha,"chromium_sha256":binary_sha,"width":q.width,"height":q.height,"fps":clock.rate,"capture_route":"chromium_canvas2d_sdr","window_frames":window_size,"browser_starts":captures,"window_hits":hits,"peak_cached_rgba_bytes":peak,"elapsed_ms":timer.elapsed().as_millis(),"frames":records,"native_hdr_composited":false,"sandbox_disabled_for_test":env::var("EDIT_CHROMIUM_TEST_NO_SANDBOX").as_deref()==Ok("1")});
 save_new(&dest.join("manifest.json"),&report)?;if out.exists(){return Err(err("Capture destination exists"))}fs::rename(&dest,out)?;Ok(report)
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn exact_packet_and_identity(){let good=b"<pre id=\"edit-rgba\">7:0:ff000080\n7:1:00000000</pre>";assert_eq!(parse(good,7,8,2,4).unwrap(),vec![vec![255,0,0,128],vec![0;4]]);assert!(parse(good,6,7,2,4).is_err());assert!(parse(good,7,8,1,4).is_err());}
}

/// Resolve scene band anchors against the exact video track order used by
/// the native sequence adapter. No path or external manifest is trusted.
pub(crate) fn anchors(q:&Request,d:&migration::Document)->Result<Vec<(usize,usize)>>{
 validate(q,d)?;resolve_anchors(q,d)
}
fn resolve_anchors(q:&Request,d:&migration::Document)->Result<Vec<(usize,usize)>>{
 let tracks:Vec<_>=d.sequence.tracks.iter().filter(|t|t.role==Role::Video).map(|t|t.id.as_str()).collect();
 let mut out=vec![];for(i,b)in q.bands.iter().enumerate(){let n=match b.after_video_track.as_deref(){None=>0,Some(t)=>tracks.iter().position(|v|*v==t).ok_or("Unknown video track")?+1};out.push((n,i));}out.sort_unstable();Ok(out)
}

/// Reusable in-memory window provider for sequential delivery. A static scene
/// is captured exactly once, then reused without browser starts or disk reads.
/// Dynamic scenes reuse one private-pipe Chromium browser across bounded windows.
pub(crate) struct DeliveryWindows<'a>{q:&'a Request,exe:PathBuf,binary_sha:String,total:u64,window_size:u64,static_scene:bool,cached:Option<Window>,browser:Option<PersistentBrowser>,persistent_only:bool,pub starts:u64,pub hits:u64,pub peak_bytes:usize}
impl<'a> DeliveryWindows<'a>{
 pub fn new(q:&'a Request,d:&migration::Document,exe:&Path)->Result<Self>{
  let bytes=validate(q,d)?;let total:u64=d.sequence.frames.try_into()?;
  let exe=fs::canonicalize(exe)?;if !exe.is_file(){return Err(err("Local Chromium executable required"))}
  let binary_sha=hash(&exe)?;
  let static_scene=q.bands.iter().all(|b|b.graphics.iter().all(|g|g.start==0&&g.end==total&&g.keys.len()==1));
  Ok(Self{q,exe,binary_sha,total,window_size:(MAX_PACKET/bytes).min(av_scheduler::Plan::detect().max_batch as usize).max(1)as u64,static_scene,cached:None,browser:None,persistent_only:false,starts:0,hits:0,peak_bytes:0})
 }
 pub(crate) fn interactive(c:&'a Configured)->Result<Self>{
  if hash(&c.exe)?!=c.binary_sha{return Err(err("Configured Chromium executable changed"))}
  let q=&c.request;let total=c.total;let static_scene=q.bands.iter().all(|b|b.graphics.iter().all(|g|g.start==0&&g.end==total&&g.keys.len()==1));
  Ok(Self{q,exe:c.exe.clone(),binary_sha:c.binary_sha.clone(),total,window_size:(INTERACTIVE_PACKET/c.bytes).min(av_scheduler::Plan::detect().max_batch as usize).max(1)as u64,static_scene,cached:None,browser:None,persistent_only:true,starts:0,hits:0,peak_bytes:0})
 }
 pub fn frame(&mut self,f:u64,r:&Runner)->Result<&[Vec<u8>]>{
  if f>=self.total{return Err(err("Delivery frame out of range"))}
  let f=if self.static_scene{0}else{f};
  if self.cached.as_ref().is_some_and(|w|w.start<=f&&f<w.end){self.hits+=1;}else{
   self.cached=None;let start=if self.static_scene{0}else{f/self.window_size*self.window_size};let end=if self.static_scene{1}else{(start+self.window_size).min(self.total)};
   let w=if self.static_scene&&!self.persistent_only{self.starts+=1;window(&self.exe,self.q,start,end,r)?}else{if self.browser.is_none(){self.browser=Some(PersistentBrowser::new(&self.exe,r)?);self.starts+=1;}self.browser.as_mut().unwrap().window(self.q,start,end,r)?};self.peak_bytes=self.peak_bytes.max(w.bytes);self.cached=Some(w);
  }
  let w=self.cached.as_ref().unwrap();let b=self.q.bands.len();let i=(f-w.start)as usize*b;Ok(&w.frames[i..i+b])
 }
 pub fn verify(&self)->Result<()> {if hash(&self.exe)?!=self.binary_sha{return Err(err("Chromium identity changed"))}Ok(())}
 pub fn receipt(&self)->Value{json!({"chromium_sha256":self.binary_sha,"static_scene":self.static_scene,"browser_starts":self.starts,"window_hits":self.hits,"peak_cached_rgba_bytes":self.peak_bytes,"window_frames":self.window_size,"persistent_browser":self.browser.is_some()})}
}

/// Explicit local launch configuration; the RPC client cannot supply paths or
/// JavaScript. Scene JSON is read once, validated and bound to the generation.
#[derive(Clone)]
pub(crate) struct Configured{pub request:Request,pub anchors:Vec<(usize,usize)>,exe:PathBuf,binary_sha:String,total:u64,bytes:usize,pub scene_sha:String}
impl Configured{
 pub(crate) fn from_env(d:&migration::Document,rev:u64,digest:&str)->Result<Option<Self>>{
  match (env::var_os("EDIT_HDR_CHROMIUM_SCENE"),env::var_os("EDIT_HDR_CHROMIUM_EXE")){
   (None,None)=>Ok(None),
   (Some(scene),Some(exe))=>{let f=File::open(scene)?;if f.metadata()?.len()>262144{return Err(err("Interactive scene manifest exceeds budget"))}
    let q:Request=serde_json::from_reader(BufReader::new(f))?;
    Ok(Some(Self::new(q,d,rev,digest,Path::new(&exe))?))},
   _=>Err(err("Set both EDIT_HDR_CHROMIUM_SCENE and EDIT_HDR_CHROMIUM_EXE"))
  }
 }
 pub(crate) fn new(q:Request,d:&migration::Document,rev:u64,digest:&str,exe:&Path)->Result<Self>{
  if q.revision!=rev||q.document_sha256!=digest||q.width!=d.sequence.profile.width||q.height!=d.sequence.profile.height{return Err(err("Interactive scene revision or native geometry mismatch"))}
  let bytes=validate_limit(&q,d,INTERACTIVE_PACKET)?;let anchors=resolve_anchors(&q,d)?;let total=d.sequence.frames.try_into()?;
  let exe=fs::canonicalize(exe)?;if !exe.is_file(){return Err(err("Explicit local Chromium executable required"))}
  let binary_sha=hash(&exe)?;let scene_sha=key(&("interactive-chromium-cdp-v1",&binary_sha,rev,digest,q.width,q.height,&q.bands))?;
  Ok(Self{request:q,anchors,exe,binary_sha,total,bytes,scene_sha})
 }
}
