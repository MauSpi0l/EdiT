//! Transactional local media ingestion. Source references or immutable managed
//! derivatives are registered by an ordinary journal event. Replay is pure.
use super::*;
use std::collections::BTreeMap;
use douno_core::{project_v2::{Asset,Item,Role,Source},time::{Rate,RationalTime,TimeRange}};
const FIELD:&str="_edit_ingested_v1";
#[derive(Clone,Copy,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="snake_case")]pub enum Kind{Video,Image,Audio}
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]pub struct Record{
 #[serde(default, skip_serializing_if = "is_false")]
 pub assumed_709:bool,
 pub kind:Kind,pub source_path:String,pub source_sha256:String,pub media_path:String,pub media_sha256:String,pub frames:u64,pub has_audio:bool}
fn is_false(v:&bool)->bool{!*v}
pub fn kind_for(path:&Path) -> Option<Kind> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "jpg"|"jpeg"|"png" => Some(Kind::Image),
        "wav"|"m4a"|"mp3"|"flac"|"aac"|"ogg"|"opus" => Some(Kind::Audio),
        "mp4"|"mov"|"mkv"|"webm"|"avi"|"m4v" => Some(Kind::Video),
        _=>None,
    }
}
fn digest_ok(s:&str)->bool{s.len()==64&&s.bytes().all(|b|b.is_ascii_hexdigit())}
fn records(d:&migration::Document)->Result<BTreeMap<String,Record>>{match d.settings.get(FIELD){None=>Ok(BTreeMap::new()),Some(v)=>Ok(serde_json::from_value(v.clone())?)}}
pub fn list(d:&migration::Document)->Result<BTreeMap<String,Record>>{records(d)}
pub(crate) fn is_audio(d:&migration::Document,id:&str)->Result<bool>{Ok(records(d)?.get(id).is_some_and(|v|v.kind==Kind::Audio))}
fn structural(m:&Record)->Result<()>{
 if !digest_ok(&m.source_sha256)||!digest_ok(&m.media_sha256)||!Path::new(&m.source_path).is_absolute()||!Path::new(&m.media_path).is_absolute()||m.source_path.len()>4096||m.media_path.len()>4096||!(1..=MAX_FRAMES).contains(&m.frames){return Err(err("Invalid import identity or duration"))}
 match m.kind{Kind::Video if m.source_sha256!=m.media_sha256||m.source_path!=m.media_path=>return Err(err("Direct video identity mismatch")),Kind::Image if m.has_audio=>return Err(err("Still cannot have audio")),Kind::Audio if !m.has_audio=>return Err(err("Audio import must contain audio")),_=>{}}
 Ok(())
}
pub(crate) fn register(d:&mut migration::Document,m:&Record)->Result<()>{
 structural(m)?;
 if m.assumed_709 && (!d.native_start() || m.kind!=Kind::Video){
    return Err(err("La interpretación SDR por archivo requiere un proyecto nuevo de Studio"));
 }
 let mut items=records(d)?;
 if items.len()>=256||d.sequence.assets.contains_key(&m.media_sha256){return Err(err("Duplicate asset identity or import budget exceeded"))}
 d.sequence.assets.insert(m.media_sha256.clone(),Asset{path:m.media_path.clone(),audio:m.has_audio,available_samples:Some(i64::try_from(m.frames*SPF)?)});
 items.insert(m.media_sha256.clone(),m.clone());d.settings.as_object_mut().ok_or("Invalid project settings")?.insert(FIELD.into(),serde_json::to_value(items)?);Ok(())
}
fn range(a:i64,b:i64,rate:Rate)->Result<TimeRange>{Ok(TimeRange::new_timeline(RationalTime::new(a,rate)?,RationalTime::new(b,rate)?)?)}
pub(crate) fn insert_audio(d:&mut migration::Document,id:&str,asset:&str,track:&str,start:i64,frames:i64,offset:i64)->Result<()>{
 if id.is_empty()||id.len()>100||!id.bytes().all(|b|b.is_ascii_alphanumeric()||b"-_: .".contains(&b))||!is_audio(d,asset)?||start<0||frames<=0||offset<0{return Err(err("Invalid standalone audio insertion"))}
 let end=start.checked_add(frames).ok_or("Timeline overflow")?;let duration:i64=super::timebase::Clock::new(d.sequence.profile.fps)?.span(start.try_into()?,end.try_into()?)?.try_into()?;let source_end=offset.checked_add(duration).ok_or("Audio span overflow")?;
 if (end>d.sequence.frames && !d.native_start())||d.sequence.assets[asset].available_samples.is_none_or(|n|source_end>n)||d.sequence.tracks.iter().flat_map(|t|&t.items).any(|i|i.id==id){return Err(err("El audio supera los límites de la fuente o del montaje, o ya está registrado"))}
 let t=d.sequence.tracks.iter_mut().find(|t|t.role==Role::Dialogue&&t.id==track).ok_or("Unknown audio track")?;
 t.items.push(Item{id:id.into(),source:Source::Media(asset.into()),timeline:range(start,end,d.sequence.profile.fps)?,source_range:range(offset,source_end,Rate::AUDIO_48K)?,linked_group:None,locked:false,effects:vec![]});Ok(())
}
pub(crate) fn remove_audio(d:&mut migration::Document,id:&str)->Result<()>{
 let (ti,ii)=d.sequence.tracks.iter().enumerate().filter(|(_,t)|t.role==Role::Dialogue).find_map(|(ti,t)|t.items.iter().position(|i|i.id==id&&i.linked_group.is_none()&&!i.locked).map(|ii|(ti,ii))).ok_or("Unknown or locked standalone audio")?;
 let i=&d.sequence.tracks[ti].items[ii];let Source::Media(asset)=&i.source else{return Err(err("Invalid audio source"))};if !is_audio(d,asset)?{return Err(err("Not an imported audio asset"))}d.sequence.tracks[ti].items.remove(ii);Ok(())
}
pub const COLOR_CHOICE:&str="Faltan etiquetas de color";
fn sdr_choice(v:&Value,allow:bool)->Result<bool>{
 let mut missing=false;
 for (key,options) in [
    ("color_primaries",&["bt709"][..]),
    ("color_transfer",&["bt709","iec61966-2-1"][..]),
    ("color_space",&["bt709","gbr"][..]),
 ] {
    let tag=v[key].as_str().unwrap_or("unknown");
    if matches!(tag,"unknown"|"unspecified"|"reserved"){missing=true}
    else if !options.contains(&tag){
        return Err(err(format!("Color {tag} incompatible con la entrada SDR. Convierte una copia a Rec.709.")));
    }
 }
 if v["side_data_list"].as_array().is_some_and(|a|a.iter().any(|x|{
     let name=x["side_data_type"].as_str().unwrap_or("").to_lowercase();
     ["mastering display","content light","dovi","dolby vision","hdr"].iter().any(|n| name.contains(n))
 })){
     return Err(err("La fuente declara HDR. Usa el flujo HDR o convierte una copia a SDR."));
 }
 if missing&&!allow{return Err(err(format!("{COLOR_CHOICE}. Confirma Rec.709 solo si conoces el origen SDR.")))}
 Ok(missing)
}

/// Registro de vídeo con el motor propio, sin ffprobe/ffmpeg:
/// material de cámara en la tabla medida (HEVC/H.264/ProRes…)
/// inspeccionado y con muestra decodificada propia. `None` = fuera
/// de ese perfil: manda la excepción declarada ffprobe de siempre.
/// Los cuadros son los de la línea de tiempo a 30 fps sobre la
/// duración presentada, la misma cuenta que la ruta ffprobe
/// (span PTS × 30), para que un journal importado por una ruta
/// verifique por la otra.
fn video_record_nativo(path:&Path,allow:bool)->Option<Result<(u64,bool,bool)>>{
 let info=douno_media_io::camara::inspeccionar(path).ok()?;
 if info.codec_video.is_none()||info.hdr.is_some()||info.color_autoridad.matriz==9{return None}
 let (w,h)=(info.ancho?,info.alto?);
 if !(2..=7680).contains(&w)||!(2..=4320).contains(&h){return None}
 let lector=douno_media_io::camara::LectorCamara::abrir(path).ok()?;
 let presentada=lector.duracion_muestras.saturating_sub(lector.inicio_muestras);
 let frames=presentada*30/48_000;
 if !(1..=MAX_FRAMES).contains(&frames)||lector.cuadros==0{return None}
 let assumed=info.color_autoridad.fuente.starts_with("inferido")||info.color_autoridad.primarias.is_none()||info.color_autoridad.transferencia.is_none();
 if assumed&&!allow{return Some(Err(err(format!("{COLOR_CHOICE}. Confirma Rec.709 solo si conoces el origen SDR."))))}
 if let Err(e)=douno_media_io::camara::probar_muestra(path){return Some(Err(err(format!("Muestra del material no decodificable con el motor propio: {e}"))))}
 Some(Ok((frames,info.tiene_audio,assumed)))
}
/// ¿Este vídeo se importa entero con el motor propio? Lo usa la
/// superficie para no exigir FFmpeg cuando no hace falta.
pub fn importable_nativo(path:&Path)->bool{
 douno_media_io::camara::inspeccionar(path).is_ok_and(|i|i.codec_video.is_some()&&i.hdr.is_none()&&i.color_autoridad.matriz!=9)
}
fn video_record(path:&Path,sha:&str,r:&Runner,allow:bool)->Result<(u64,bool,bool)>{
 if let Some(nativo)=video_record_nativo(path,allow){return nativo}
 let info=r.probe(path,false)?;let streams=info["streams"].as_array().ok_or("Missing streams")?;
 let video=streams.iter().filter(|s|s["codec_type"]=="video").collect::<Vec<_>>();let audio=streams.iter().filter(|s|s["codec_type"]=="audio").collect::<Vec<_>>();
 if video.len()!=1||audio.len()>1||video[0]["disposition"]["attached_pic"]==1{return Err(err("Selecciona una sola pista de video y como máximo una de audio."))}
 let v=video[0];
 let assumed=sdr_choice(v,allow)?;
 if !matches!(v["sample_aspect_ratio"].as_str(),None|Some("1:1"|"0:1"|"N/A"))||!matches!(v["field_order"].as_str(),None|Some("progressive"|"unknown"))||v["tags"]["rotate"].as_str().is_some_and(|v|v!="0")||v["side_data_list"].as_array().is_some_and(|a|a.iter().any(|v|v["side_data_type"]=="Display Matrix")){return Err(err("Normaliza orientación, entrelazado o proporción de píxel del video."))}
 let w=v["width"].as_u64().unwrap_or(0);let h=v["height"].as_u64().unwrap_or(0);if !(2..=7680).contains(&w)||!(2..=4320).contains(&h){return Err(err("Video geometry outside budget"))}
 let idx=douno_media_io::temporal_index::inspect(path,sha,&||r.check().is_err())?;
 let span=i128::from(idx.end)-i128::from(idx.pts[0]);let frames:u64=(span*i128::from(idx.num)*30/i128::from(idx.den)).try_into()?;
 if !(1..=MAX_FRAMES).contains(&frames){return Err(err("Video duration outside editorial budget"))}
 if let Some(a)=audio.first(){if !douno_linear_render::audio_origin_matches(&idx,a){return Err(err("El video y el audio comienzan en tiempos distintos. Sincroniza una copia antes de importar."))}}
 Ok((frames,!audio.is_empty(),assumed))
}
fn audio_record(path:&Path,r:&Runner)->Result<u64>{
 let info=r.probe(path,false)?;let ss=info["streams"].as_array().ok_or("Missing streams")?;if ss.len()!=1{return Err(err("Expected single PCM audio stream"))}let a=&ss[0];
 if a["codec_name"]!="pcm_s24le"||a["sample_rate"]!="48000"||a["channels"]!=2||a["time_base"]!="1/48000"{return Err(err("Audio derivative must be stereo PCM24/48k"))}
 let n=a["duration_ts"].as_u64().or_else(||a["duration_ts"].as_str()?.parse().ok()).ok_or("Missing PCM duration")?;let frames=n/1600;if !(1..=MAX_FRAMES).contains(&frames)||n>MAX_FRAMES*1600{return Err(err("PCM duration outside budget"))}Ok(frames)
}
fn verify_record(m:&Record,r:&Runner)->Result<()>{
 structural(m)?;if hash(Path::new(&m.source_path))?!=m.source_sha256{return Err(err("Original import provenance changed"))}let p=Path::new(&m.media_path);if fs::canonicalize(p)?!=p||!p.is_file()||hash(p)?!=m.media_sha256{return Err(err("Imported media identity changed"))}
 if !(m.kind==Kind::Video&&importable_nativo(p)){let proof=douno_media_io::format_router::inspect(p,&||r.check().is_err())?;if proof.source_sha256!=m.media_sha256||!proof.streams.iter().filter(|s|matches!(s.kind.as_str(),"video"|"audio")).all(|s|s.status=="decoded_sample"){return Err(err("Imported media sample failed"))}}
 let (n,a,assumed)=match m.kind{Kind::Audio=>(audio_record(p,r)?,true,false),_=>video_record(p,&m.media_sha256,r,m.assumed_709)?};
 if n!=m.frames||a!=m.has_audio||assumed!=m.assumed_709{return Err(err("Imported media metadata mismatch"))}Ok(())
}
pub(crate) fn verify_new(before:&migration::Document,after:&migration::Document)->Result<()>{
 let old=records(before)?;for(id,m)in records(after)?{if old.get(&id)!=Some(&m){verify_record(&m,&Runner::default())?}}Ok(())
}
pub(crate) fn verify_all(d:&migration::Document)->Result<()>{for m in records(d)?.values(){structural(m)?;if hash(Path::new(&m.media_path))?!=m.media_sha256{return Err(err("Imported media changed"))}}Ok(())}
pub(crate) fn extend_project(d:&migration::Document,p:&mut Project)->Result<bool>{
 let imports=records(d)?;for(id,m)in &imports{structural(m)?;let a=d.sequence.assets.get(id).ok_or("Missing imported asset")?;
 if id!=&m.media_sha256||a.path!=m.media_path||a.audio!=m.has_audio||a.available_samples!=Some(i64::try_from(m.frames*SPF)?){return Err(err("Imported asset contract mismatch"))}
 // Only verified imports populate an initially empty native project.
 if m.assumed_709 {
    if !d.native_start()||m.kind!=Kind::Video{return Err(err("Invalid SDR declaration"))}
    p.assume_sdr=true;
 }
 p.shots.push(Shot{path:m.media_path.clone(),available:m.frames,has_audio:m.has_audio,sha256:id.clone(),id:format!("import:{id}"),start:0,frames:1,locked:false,dialogue:false,title:String::new(),template:"none".into(),reason:"journal import".into(),native_style:String::new()});
 }Ok(!imports.is_empty())
}
/// Explicit local CLI only. Derivatives are kept in the journal for undo/redo.
/// Source originals are never written. Unreferenced derivatives remain safe for retry.
pub fn ingest(j:&Path,input:&Path,kind:Kind,image_frames:u64,revision:u64,request_id:String,r:&Runner)->Result<Value>{
 let j=fs::canonicalize(j)?;let input=fs::canonicalize(input)?;
 let state=commands::view(&j)?;if state.status.revision!=revision{return Err(err("Stale import revision"))}
 let media=prepare(&j,&input,kind,image_frames,None,r)?;
 let sha=media.source_sha256.clone();
 let result=(||->Result<Value>{
  r.check()?;if hash(&input)?!=sha{return Err(err("Original changed during import"))}
  if state.document.sequence.assets.contains_key(&media.media_sha256){return Ok(json!({"duplicate":true,"asset":media.media_sha256,"revision":revision}))}
  let receipt=commands::commit(&j,commands::Request{expected_revision:revision,request_id,change:commands::Action::Edit{ops:vec![commands::Edit::RegisterMedia{media:media.clone()}]}})?;
  Ok(json!({"duplicate":false,"asset":media.media_sha256,"media":media,"receipt":receipt}))
 })();
 result
}
fn ss_args(s:&[&str])->Vec<String>{s.iter().map(|v|v.to_string()).collect()}

pub(crate) fn prepare(j:&Path,input:&Path,kind:Kind,image_frames:u64,exact_samples:Option<u64>,r:&Runner)->Result<Record>{
 prepare_with_color(j,input,kind,image_frames,exact_samples,r,false)
}
pub(crate) fn prepare_with_color(j:&Path,input:&Path,kind:Kind,image_frames:u64,exact_samples:Option<u64>,r:&Runner,assume:bool)->Result<Record>{
 let input=fs::canonicalize(input)?;
 // Vídeo en la tabla medida propia: identidad por hash y muestra
 // decodificada propia, sin preflight FFmpeg. El resto, la
 // excepción declarada de siempre.
 let sha=if kind==Kind::Video&&importable_nativo(&input){hash(&input)?}else{let proof=douno_media_io::format_router::inspect(&input,&||r.check().is_err())?;proof.source_sha256};let mut media=Record{assumed_709:false,kind:kind.clone(),source_path:strpath(&input)?,source_sha256:sha.clone(),media_path:strpath(&input)?,media_sha256:sha.clone(),frames:0,has_audio:false};
 if kind==Kind::Video{let(n,a,used)=video_record(&input,&sha,r,assume)?;media.assumed_709=used;media.frames=n;media.has_audio=a;}
 else{
  let info=r.probe(&input,false)?;let ss=info["streams"].as_array().ok_or("Missing streams")?;
  let stage=Temp::new(&j)?;let dest=if kind==Kind::Audio{stage.0.join("audio.wav")}else{stage.0.join("still.mov")};
  if kind==Kind::Audio{
   if ss.iter().filter(|s|s["codec_type"]=="audio").count()!=1||ss.iter().any(|s|s["codec_type"]=="video"&&s["disposition"]["attached_pic"]!=1){return Err(err("Expected audio-only source or attached artwork"))}
   if !num(&info["format"]["duration"]).is_some_and(|v|v>0.&&v<=1800.){return Err(err("Audio duration outside budget"))}
   // Imported assets store whole 1600-sample blocks. Pad only beyond the selected range.
   let mut filter=String::from("anull");
   if let Some(n)=exact_samples{
    let audio=ss.iter().find(|s|s["codec_type"]=="audio").ok_or("Missing audio")?;
    if audio["time_base"]!="1/48000"||audio["duration_ts"].as_u64()!=Some(n){return Err(err("La copia no coincide con el intervalo seleccionado"))}
    filter=format!("apad=whole_len={}",n.div_ceil(1600)*1600);
   }
   r.ff(ss_args(&["-protocol_whitelist","file,pipe","-format_whitelist",douno_media_io::format_router::LOCAL_FORMATS,"-i",&strpath(&input)?,"-map","0:a:0","-vn","-sn","-dn","-t","1800","-ac","2","-ar","48000","-af",&filter,"-c:a","pcm_s24le",&strpath(&dest)?]),None,false)?;
   media.frames=audio_record(&dest,r)?;media.has_audio=true;
  }else{
   if !(1..=1800).contains(&image_frames)||ss.len()!=1{return Err(err("Still duration must be 1–1800 frames; single image required"))}
   let v=&ss[0];let pix=v["pix_fmt"].as_str().unwrap_or("");let ext=input.extension().and_then(|s|s.to_str()).unwrap_or("").to_ascii_lowercase();
   if !(ext=="png"&&pix=="rgb24"||matches!(ext.as_str(),"jpg"|"jpeg")&&pix.starts_with("yuvj"))||v["width"].as_u64().is_none_or(|n|n<2||n>3840)||v["height"].as_u64().is_none_or(|n|n<2||n>2160){return Err(err("Still ingestion v1 requires opaque sRGB PNG/JPEG up to 4K"))}
   if v["side_data_list"].as_array().is_some_and(|a|a.iter().any(|s|s["side_data_type"]=="Display Matrix")){return Err(err("Normalize still orientation first"))}
   r.ff(ss_args(&["-protocol_whitelist","file,pipe","-f","image2","-pattern_type","none","-loop","1","-framerate","30","-i",&strpath(&input)?,"-frames:v",&image_frames.to_string(),"-an","-vf","setsar=1,format=bgr24","-c:v","libx264rgb","-crf","0","-preset","ultrafast","-threads","1","-color_primaries","bt709","-color_trc","iec61966-2-1","-colorspace","rgb","-color_range","pc","-x264-params","colorprim=bt709:transfer=iec61966-2-1:colormatrix=gbr:range=pc","-movflags","+write_colr","-video_track_timescale","48000","-use_editlist","0",&strpath(&dest)?]),None,false)?;
   media.frames=image_frames;
  }
  media.media_sha256=hash(&dest)?;let store=j.join("ingested");fs::create_dir_all(&store)?;let path=store.join(format!("{}.{}",media.media_sha256,if kind==Kind::Audio{"wav"}else{"mov"}));
  if path.exists(){if hash(&path)?!=media.media_sha256{return Err(err("Managed derivative collision"))}}else{fs::hard_link(&dest,&path)?;}
  media.media_path=strpath(&fs::canonicalize(path)?)?;
 }
 Ok(media)
}

#[cfg(test)]
#[test]
fn explicit_709_only_resolves_missing_fields(){
    use serde_json::json;
    let good=json!({"color_primaries":"bt709","color_space":"bt709","color_transfer":"bt709"});
    assert!(!sdr_choice(&good,false).unwrap());
    assert!(sdr_choice(&json!({}),false).is_err());
    assert!(sdr_choice(&json!({}),true).unwrap());
    for invalid in [
        json!({"color_transfer":"smpte2084"}), json!({"color_transfer":"arib-std-b67"}),
        json!({"color_primaries":"bt2020"}), json!({"color_space":"bt2020nc"}),
        json!({"side_data_list":[{"side_data_type":"DOVI configuration record"}]}),
    ] {
        assert!(sdr_choice(&invalid,true).is_err());
    }
}
