//! Explicit, bounded file handoff from LUMA browser schema 1 into the existing
//! verified native project + journal. No HTTP listener, arbitrary subprocess
//! command, implicit conversion or dropped unsupported editing parameters.
#![forbid(unsafe_code)]
use super::*;
use std::collections::BTreeMap;
const MAX_JSON:u64=8*MIB;
const MAX_SOURCE:u64=2*1024*MIB;
#[derive(Clone,Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings{fps:u32,resolution:[u32;2],#[serde(rename="sampleRate")]sample_rate:u32}
#[derive(Clone,Deserialize)]
#[serde(deny_unknown_fields)]
struct Local{name:String,size:u64,modified:u64,mime:String,seconds:f64,width:u32,height:u32}
#[derive(Clone,Deserialize)]
#[serde(deny_unknown_fields)]
struct Asset{id:String,name:String,#[serde(rename="type")]kind:String,duration:u64,still:Option<String>,local:Option<Local>}
#[derive(Clone,Deserialize)]
#[serde(deny_unknown_fields)]
struct Track{id:String,name:String,#[serde(rename="type")]kind:String,height:u32,locked:bool,mute:bool,solo:bool}
#[derive(Clone,Deserialize)]
#[serde(deny_unknown_fields)]
struct Clip{id:String,#[serde(rename="assetId")]asset_id:String,#[serde(rename="trackId")]track_id:String,start:u64,#[serde(rename="in")]inn:u64,out:u64,speed:f64,effects:BTreeMap<String,Value>,keyframes:BTreeMap<String,Value>}
#[derive(Clone,Deserialize)]
#[serde(deny_unknown_fields)]
struct Marker{id:String,frame:u64,label:String}
#[derive(Clone,Deserialize)]
#[serde(deny_unknown_fields)]
struct Range{#[serde(rename="in")]inn:u64,out:u64}
#[derive(Clone,Deserialize)]
#[serde(deny_unknown_fields)]
struct Browser{schema:u32,name:String,settings:Settings,duration:u64,assets:Vec<Asset>,tracks:Vec<Track>,clips:Vec<Clip>,markers:Vec<Marker>,range:Range}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding{asset_id:String,path:PathBuf,sha256:String}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bindings{schema:u32,sources:Vec<Binding>}
#[derive(Debug,Serialize)]
pub struct Required{pub asset_id:String,pub name:String,pub bytes:u64,pub duration_frames:u64,pub kind:String}
#[derive(Debug,Serialize)]
pub struct Audit{pub ready:bool,pub blockers:Vec<String>,pub notes:Vec<String>,pub frames:u64,pub sources:Vec<Required>}
fn bounded(path:&Path)->Result<Vec<u8>>{if !regular(path){return Err(err("Regular JSON file required"))}let mut b=vec![];File::open(path)?.take(MAX_JSON+1).read_to_end(&mut b)?;if b.len()as u64>MAX_JSON{return Err(err("JSON budget exceeded"))}Ok(b)}
fn id(s:&str)->bool{!s.is_empty()&&s.len()<=90&&s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_')}
fn unique<'a>(ids:impl Iterator<Item=&'a String>)->bool{let mut seen=HashSet::new();ids.into_iter().all(|s|id(s)&&seen.insert(s))}
fn label(s:&str,n:usize)->bool{s.chars().count()<=n&&!s.chars().any(char::is_control)}
fn gain(c:&Clip)->Option<f64>{let d=c.effects.get("volume")?.as_f64()?;if !(-60.0..=12.0).contains(&d){return None}Some(10f64.powf(d/20.))}
fn neutral(c:&Clip)->bool{
 let expected=json!({"x":0,"y":0,"scale":100,"rotation":0,"anchorX":0,"anchorY":0,"opacity":100,"speed":100,"volume":0,"pan":0,"fadeIn":0,"fadeOut":0,"exposure":0,"contrast":0,"temperature":0,"saturation":100,"text":"THE QUIET NORTH","fontSize":100});
 let e=expected.as_object().unwrap();
 c.speed==100.&&gain(c).is_some()&&c.keyframes.values().all(|v|v.as_array().is_some_and(|a|a.is_empty()))&&c.keyframes.keys().all(|k|e.contains_key(k)&&k!="text")&&c.effects.len()==e.len()&&e.iter().all(|(k,v)|if k=="volume"{true}else if k=="text"{c.effects.get(k).and_then(Value::as_str).is_some_and(|s|label(s,200))}else{c.effects.get(k).and_then(Value::as_f64)==v.as_f64()})
}
fn audit_doc(p:&Browser)->Audit{
 let mut a=Audit{ready:false,blockers:vec![],notes:vec!["Full occupied sequence exported; In/Out and markers retained in source JSON, not native delivery controls.".into(),"Media path selection and SHA-256 identify the native files; browser metadata alone does not prove historical byte identity.".into(),"Native rendering is not pixel-identical to browser CSS; linked audio uses decoded/resampled PCM without legacy dialogue filters.".into()],frames:0,sources:vec![]};
 if p.schema!=1||p.settings.fps!=30||p.settings.resolution!=[1920,1080]||p.settings.sample_rate!=48000||!(1..=MAX_FRAMES).contains(&p.duration)||!label(&p.name,120)||p.assets.len()>5000||p.tracks.is_empty()||p.tracks.len()>64||p.clips.is_empty()||p.clips.len()>128||p.markers.len()>10000||p.range.inn>=p.range.out||p.range.out>p.duration{a.blockers.push("Unsupported project profile, limits or range".into());return a}
 if !unique(p.assets.iter().map(|x|&x.id))||!unique(p.tracks.iter().map(|x|&x.id))||!unique(p.clips.iter().map(|x|&x.id))||!unique(p.markers.iter().map(|x|&x.id)){a.blockers.push("Invalid or duplicate identifiers".into());return a}
 if p.markers.iter().any(|m|m.frame>p.duration||!label(&m.label,160)){a.blockers.push("Invalid markers".into());}
 if p.tracks.iter().any(|t|!label(&t.name,160)||!(30..=150).contains(&t.height)||!matches!(t.kind.as_str(),"video"|"audio")){a.blockers.push("Invalid tracks".into());}
 let assets:BTreeMap<_,_>=p.assets.iter().map(|x|(x.id.as_str(),x)).collect();let tracks:BTreeMap<_,_>=p.tracks.iter().map(|x|(x.id.as_str(),x)).collect();
 let mut used=BTreeMap::new();let mut videos=vec![];let mut music=vec![];let mut video_track=None;
 for c in &p.clips{
   let (Some(s),Some(t))=(assets.get(c.asset_id.as_str()),tracks.get(c.track_id.as_str()))else{a.blockers.push(format!("{}: unknown asset/track",c.id));continue};
   let Some(l)=&s.local else{a.blockers.push(format!("{}: sample or unlinked media",c.id));continue};
   if s.still.is_some()||!label(&s.name,160)||!label(&l.name,160)||!label(&l.mime,120)||l.modified>9_007_199_254_740_991||!(1..=MAX_SOURCE).contains(&l.size)||!l.seconds.is_finite()||l.seconds<=0.||l.seconds>1801.||!(1..=MAX_FRAMES).contains(&s.duration)||((l.seconds*30.+1e-6).floor()as u64)!=s.duration||c.out<=c.inn||c.out>s.duration||c.start.checked_add(c.out-c.inn).is_none_or(|v|v>p.duration)||!neutral(c){a.blockers.push(format!("{}: unsupported source range, speed, effect, keyframe or metadata",c.id));continue}
   if t.mute||t.solo{a.blockers.push(format!("{}: mute/solo must be resolved before handoff",c.id));continue}
   if s.kind=="video"&&t.kind=="video"&&l.width>0&&l.height>0&&l.width<=16384&&l.height<=16384{
      if video_track.is_some_and(|v|v!=t.id.as_str()){a.blockers.push("Multiple populated video tracks not yet supported".into());}
      video_track=Some(t.id.as_str());videos.push(c);
   }else if s.kind=="audio"&&t.kind=="audio"&&l.width==0&&l.height==0{music.push(c);}
   else{a.blockers.push(format!("{}: unsupported media/track role",c.id));continue}
   used.insert(s.id.clone(),Required{asset_id:s.id.clone(),name:l.name.clone(),bytes:l.size,duration_frames:s.duration,kind:s.kind.clone()});
 }
 videos.sort_by_key(|c|c.start);let mut end=0u64;
 for c in videos{if c.start!=end{a.blockers.push(format!("{}: gap or overlap on video track",c.id));}end=c.start+(c.out-c.inn);}
 if end==0{a.blockers.push("No real video sequence".into());}
 if music.len()>1||music.iter().any(|c|c.start!=0||c.inn!=0||c.out!=end){a.blockers.push("Only one independent audio clip from source zero spanning the entire video sequence is currently supported".into());}
 a.frames=end;a.sources=used.into_values().collect();a.ready=a.blockers.is_empty();a
}
pub fn audit(path:&Path)->Result<Audit>{let p:Browser=serde_json::from_slice(&bounded(path)?)?;Ok(audit_doc(&p))}
pub(crate) fn exact_cfr(i:&douno_media_io::vfr::Index)->bool{
 if i.pts.first()!=Some(&0)||i.num==0||i.den==0{return false}
 let scale=i.num as i128*30;
 i.pts.iter().enumerate().all(|(n,p)|*p as i128*scale==n as i128*i.den as i128)&&i.end as i128*scale==i.pts.len()as i128*i.den as i128
}
fn verified_binding(b:&Binding,l:&Local)->Result<PathBuf>{
 if !b.path.is_absolute()||!regular(&b.path)||b.sha256.len()!=64||!b.sha256.bytes().all(|v|v.is_ascii_hexdigit()){return Err(err("Absolute regular media path and SHA-256 required"))}
 let p=fs::canonicalize(&b.path)?;
 if p.file_name().and_then(|v|v.to_str())!=Some(l.name.as_str())||fs::metadata(&p)?.len()!=l.size||hash(&p)?!=b.sha256.to_ascii_lowercase(){return Err(err(format!("Media binding mismatch: {}",b.asset_id)))}
 Ok(p)
}
/// Build a fresh native journal and a pinned mix profile. A receipt is published
/// last; if the final directory transfer fails, incomplete files are not accepted.
pub fn import(project:&Path,bindings:&Path,out:&Path,r:&Runner)->Result<Value>{
 let raw=bounded(project)?;let p:Browser=serde_json::from_slice(&raw)?;let audit=audit_doc(&p);
 if !audit.ready{return Err(err(format!("Handoff blocked: {}",audit.blockers.join("; "))))}
 let b:Bindings=serde_json::from_slice(&bounded(bindings)?)?;
 if b.schema!=1||b.sources.len()!=audit.sources.len()||!unique(b.sources.iter().map(|s|&s.asset_id))||out.exists(){return Err(err("Exact binding set and new output directory required"))}
 let bindings:BTreeMap<_,_>=b.sources.iter().map(|s|(s.asset_id.as_str(),s)).collect();
 let mut verified=BTreeMap::<String,(PathBuf,String,Option<Shot>)>::new();
 for req in &audit.sources{
    r.check()?;let s=p.assets.iter().find(|x|x.id==req.asset_id).ok_or("Missing source")?;let l=s.local.as_ref().ok_or("Missing metadata")?;
    let b=bindings.get(req.asset_id.as_str()).ok_or("Missing binding")?;let path=verified_binding(b,l)?;
    let info=r.probe(&path,false)?;let sha=b.sha256.to_ascii_lowercase();
    let streams=info["streams"].as_array().ok_or("Missing stream table")?;
    let video_count=streams.iter().filter(|s|s["codec_type"]=="video").count();let audio_count=streams.iter().filter(|s|s["codec_type"]=="audio").count();
    if audio_count>1||(req.kind=="video"&&video_count!=1)||(req.kind=="audio"&&(video_count!=0||audio_count!=1)){return Err(err("Ambiguous stream selection; conform explicitly"))}
    let shot=if req.kind=="video"{
      let v=stream(&info,"video")?;
      if v["disposition"]["attached_pic"].as_i64()==Some(1)||v["color_transfer"].as_str()!=Some("bt709")||v["color_primaries"].as_str()!=Some("bt709")||v["color_space"].as_str()!=Some("bt709")||!matches!(v["color_range"].as_str(),Some("tv"|"pc")){return Err(err(format!("Handoff requires explicit BT.709 SDR signal and range; observed primaries={}, transfer={}, matrix={}, range={}",v["color_primaries"],v["color_transfer"],v["color_space"],v["color_range"])))}
      if v["width"].as_u64()!=Some(l.width as u64)||v["height"].as_u64()!=Some(l.height as u64)||v["tags"]["rotate"].as_str().is_some_and(|x|x!="0")||v["side_data_list"].as_array().is_some_and(|a|a.iter().any(|x|x["rotation"].as_i64().is_some_and(|v|v!=0)))||v["sample_aspect_ratio"].as_str().is_some_and(|x|x!="1:1"&&x!="0:1"){return Err(err("Geometry/rotation differs or needs conform"))}
      let idx=douno_media_io::vfr::inspect(&path)?;
      if !exact_cfr(&idx)||idx.pts.len()as u64!=s.duration{return Err(err(format!("{}: exact zero-origin 30 fps required; conform source explicitly",s.name)))}
      let shot=inspect(r,&path)?;
      if shot.sha256!=sha||shot.available!=s.duration{return Err(err("Native source identity/duration differs"))}
      if shot.has_audio{let a=stream(&info,"audio")?;if !douno_linear_render::audio_origin_matches(&idx,a){return Err(err("Linked audio origin differs; explicit conform required"))}if a["channels"].as_u64().is_none_or(|n|n==0||n>2){return Err(err("Only mono/stereo linked audio is supported"))}}
      Some(shot)
    }else{
      let a=stream(&info,"audio")?;
      if a["channels"].as_u64().is_none_or(|n|n==0||n>2){return Err(err("Only mono/stereo independent audio is supported"))}
      let seconds=num(&a["duration"]).or_else(||num(&info["format"]["duration"])).ok_or("Missing audio duration")?;
      if num(&a["start_time"]).is_some_and(|v|v.abs()>1./48000.)||((seconds*30.+1e-6).floor()as u64)<s.duration{return Err(err("Independent audio duration/origin differs"))}
      None
    };
    if hash(&path)?!=sha{return Err(err("Source changed while inspecting"))}
    verified.insert(req.asset_id.clone(),(path,sha,shot));
 }
 let mut native=Project{normalize:false,clean_dialogue:false,video_backend:VideoBackend::Native,..Default::default()};
 let mut mix=sequence_audio::Mix{master_gain:0.65,raw_dialogue:true,..Default::default()};
 let mut clips:Vec<_>=p.clips.iter().collect();clips.sort_by_key(|c|c.start);
 let mut map=vec![];
 for c in clips{
    let (path,_,shot)=verified.get(&c.asset_id).ok_or("Missing source")?;
    let t=p.tracks.iter().find(|x|x.id==c.track_id).ok_or("Missing track")?;
    if let Some(s)=shot{
       let mut s=s.clone();s.id=c.id.clone();s.start=c.inn;s.frames=c.out-c.inn;s.locked=t.locked;s.dialogue=s.has_audio;s.reason="LUMA explicit native handoff".into();
       if s.dialogue{let g=gain(c).ok_or("Invalid gain")?;mix.dialogue_envelopes.insert(format!("a:{}",c.id),sequence_audio::Envelope{start:g,end:g});}
       map.push(json!({"browser_clip":c.id,"native_item":format!("v:{}",c.id),"start_frame":c.start,"source_in":c.inn,"frames":s.frames}));native.shots.push(s);
    }else{
       native.music=strpath(path)?;mix.music_bus_gain=Some(gain(c).ok_or("Invalid music gain")?);
       map.push(json!({"browser_clip":c.id,"native_item":"music:1","start_frame":0,"source_in":0,"frames":audit.frames}));
    }
 }
 if validate(&native)?!=audit.frames{return Err(err("Handoff frame count mismatch"))}
 let stage=Temp::new(parent(out))?;let root=&stage.0;
 let v1=root.join("native-v1.json");let v2=root.join("native-v2.json");let j=root.join("journal");
 save_new(&v1,&native)?;migration::migrate(&v1,&v2)?;let status=commands::init(&v2,&j)?;
 mix.expected_revision=Some(status.revision);mix.expected_document_sha256=Some(status.document_sha256.clone());save_new(&root.join("mix.json"),&mix)?;
 fs::write(root.join("source-luma.json"),&raw)?;
 for (path,sha,_) in verified.values(){r.check()?;if hash(path)?!=*sha{return Err(err("Source changed during handoff"))}}
 if bounded(project)?!=raw{return Err(err("Browser project changed during handoff"))}
 let receipt=json!({"schema":1,"provider":"luma_native_handoff_v1","frames":audit.frames,"source_project_sha256":format!("{:x}",Sha256::digest(&raw)),"native_document_sha256":status.document_sha256,"revision":status.revision,"clip_map":map,"source_hashes":verified.iter().map(|(id,(_,sha,_))|(id,sha)).collect::<BTreeMap<_,_>>(),"audio_policy":"raw linked source audio plus optional full-span independent audio; browser master 0.65","notes":audit.notes});
 save_new(&root.join("HANDOFF-RECEIPT.json"),&receipt)?;r.check()?;
 fs::create_dir(out)?;
 for name in ["native-v1.json","native-v2.json","journal","mix.json","source-luma.json","HANDOFF-RECEIPT.json"]{fs::rename(root.join(name),out.join(name))?;}
 Ok(receipt)
}
#[cfg(test)]mod tests{
 use super::*;
 fn example()->Browser{serde_json::from_value(json!({"schema":1,"name":"Cut","settings":{"fps":30,"resolution":[1920,1080],"sampleRate":48000},"duration":30,"assets":[{"id":"v","name":"clip.mp4","type":"video","duration":30,"still":null,"local":{"name":"clip.mp4","size":100,"modified":0,"mime":"video/mp4","seconds":1.0,"width":160,"height":90}}],"tracks":[{"id":"V1","name":"Video","type":"video","height":70,"locked":false,"mute":false,"solo":false}],"clips":[{"id":"c","assetId":"v","trackId":"V1","start":0,"in":0,"out":30,"speed":100,"effects":{"x":0,"y":0,"scale":100,"rotation":0,"anchorX":0,"anchorY":0,"opacity":100,"speed":100,"volume":0,"pan":0,"fadeIn":0,"fadeOut":0,"exposure":0,"contrast":0,"temperature":0,"saturation":100,"text":"THE QUIET NORTH","fontSize":100},"keyframes":{}}],"markers":[],"range":{"in":0,"out":30}})).unwrap()}
 #[test]fn rejects_unrepresentable_edits(){let mut p=example();assert!(audit_doc(&p).ready);p.clips[0].effects.insert("scale".into(),json!(120));assert!(!audit_doc(&p).ready);p=example();p.clips[0].start=1;p.clips[0].out=29;assert!(!audit_doc(&p).ready);p=example();p.tracks[0].mute=true;assert!(!audit_doc(&p).ready);}
 #[test]fn integer_timestamp_contract(){let mut i=douno_media_io::vfr::Index{version:1,source:String::new(),width:2,height:2,num:1,den:90000,pts:vec![0,3000,6000],key_ordinals:vec![],end:9000,rgb_hash:String::new(),transfer:String::new(),primaries:String::new(),matrix:String::new(),range:String::new()};assert!(exact_cfr(&i));i.pts[1]+=1;assert!(!exact_cfr(&i));}
}
