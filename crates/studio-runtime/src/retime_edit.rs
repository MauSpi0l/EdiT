//! Local retimed derivative. Rust owns identity, rational timing, cancellation,
//! media admission and one atomic edit. The existing FFmpeg provider performs
//! motion-compensated interpolation and pitch-preserving audio time stretch.
//! Only explicitly tagged 8-bit SDR 4:2:0 is admitted in this first route.
use crate::{commands::{self,Action,Edit,Request,View}, err, hash, media_ingestion, timebase::Clock, Result, Runner, Temp};
use douno_core::project_v2::{Role,Source};
use std::path::Path;

#[derive(Clone,Copy,Debug)]
pub struct Settings {pub rate_permille:u32,pub optical:bool}

fn seconds(samples:u64)->String{format!("{:.9}",samples as f64/48000.)}
fn plan(duration:u64,rate:u32)->Result<(u64,u64,u64)>{
    if !(500..=2000).contains(&rate)||!(1600..=30*48000).contains(&duration){
        return Err(err("Velocidad 0.5–2x y duración entre 1 cuadro de 30 fps y 30 s"));
    }
    let output=duration.div_ceil(1600)*1600;
    let consumed=(u128::from(output)*u128::from(rate)).div_ceil(1000) as u64;
    // Additional input pictures for motion estimation. No silent frame padding.
    let input=consumed.checked_add(12000).ok_or("Retime overflow")?;
    Ok((output,consumed,input))
}
pub fn apply(j:&Path,id:&str,revision:u64,digest:&str,settings:Settings,r:&Runner)->Result<View>{
    let j=std::fs::canonicalize(j)?;
    let v=commands::view(&j)?;
    if v.status.revision!=revision||v.status.document_sha256!=digest{return Err(err("Montaje desactualizado"));}
    let (track,item)=v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video)
        .find_map(|t|t.items.iter().find(|i|i.id==id).map(|i|(t,i))).ok_or("Selecciona un clip de imagen")?;
    if item.locked||!item.effects.is_empty()||crate::editorial_tools::track_locked(&v.document,&track.id){
        return Err(err("El clip debe estar desbloqueado y sin efectos"));
    }
    let Source::Media(asset_id)=&item.source else{return Err(err("Selecciona una fuente de video real"));};
    if media_ingestion::is_audio(&v.document,asset_id)?{return Err(err("No es un clip de imagen"));}
    let asset=v.document.sequence.assets.get(asset_id).ok_or("Fuente inexistente")?;
    let clock=Clock::new(v.document.sequence.profile.fps)?;
    let a=u64::try_from(item.timeline.start.ticks)?;
    let b=u64::try_from(item.timeline.end_exclusive.ticks)?;
    let duration=clock.span(a,b)?;
    let first=u64::try_from(item.source_range.start.ticks)?;
    if item.source_range.end_exclusive.ticks-item.source_range.start.ticks!=i64::try_from(duration)?{
        return Err(err("El clip ya utiliza un mapa temporal no admitido"));
    }
    let (output,consumed,input)=plan(duration,settings.rate_permille)?;
    let limit=first.checked_add(input).ok_or("Retime source overflow")?;
    if asset.available_samples.is_none_or(|n|u64::try_from(n).map_or(true,|n|limit>n)){
        return Err(err("Falta material después del clip para esta velocidad. Acorta el clip o selecciona una velocidad menor."));
    }
    let source=std::fs::canonicalize(j.parent().unwrap_or(&j).join(&asset.path))?;
    if hash(&source)?!=*asset_id{return Err(err("Cambió la fuente original"));}
    let info=r.probe(&source,false)?;
    let streams=info["streams"].as_array().ok_or("Missing media streams")?;
    let videos:Vec<_>=streams.iter().filter(|s|s["codec_type"]=="video").collect();
    let audio:Vec<_>=streams.iter().filter(|s|s["codec_type"]=="audio").collect();
    if videos.len()!=1||audio.len()>1||asset.audio!=(!audio.is_empty()){return Err(err("Pistas de origen no admitidas"));}
    let video=videos[0];
    let w=video["width"].as_u64().unwrap_or(0);let h=video["height"].as_u64().unwrap_or(0);
    if !(16..=1920).contains(&w)||!(16..=1080).contains(&h)||w%2!=0||h%2!=0
        ||video["pix_fmt"]!="yuv420p"||video["color_primaries"]!="bt709"||video["color_space"]!="bt709"
        ||video["color_transfer"]!="bt709"||video["color_range"]!="tv"
        ||video["field_order"]!="progressive"||video["sample_aspect_ratio"]!="1:1"
        ||video["side_data_list"].as_array().is_some_and(|a|!a.is_empty()){
        return Err(err("Esta ruta inicial admite video progresivo SDR Rec.709 limitado, 8-bit 4:2:0, hasta 1920×1080; no convierte HDR."));
    }
    if audio.first().is_some_and(|a|!matches!(a["channels"].as_u64(),Some(1|2))){
        return Err(err("Esta ruta admite audio mono o estéreo"));
    }
    let stage=Temp::new(&j)?;
    let dest=stage.0.join("retimed.mov");
    let speed=settings.rate_permille;
    let count=output/800; // 60 fps; even frame count preserves the 30 fps asset budget.
    let sampler=if settings.optical{
        "minterpolate=fps=60:mi_mode=mci:mc_mode=aobmc:me_mode=bidir:vsbmc=1"
    }else{"fps=60:round=near"};
    let vf=format!("setpts=PTS-STARTPTS,trim=start={}:end={},setpts=(PTS-STARTPTS)*1000/{speed},{sampler},trim=end_frame={count},setpts=PTS-STARTPTS",seconds(first),seconds(limit));
    let mut args=crate::ss(&["-protocol_whitelist","file,pipe","-format_whitelist",douno_media_io::format_router::LOCAL_FORMATS,"-i",&crate::strpath(&source)?,
        "-map","0:v:0","-vf",&vf,"-r","60","-fps_mode","cfr","-c:v","libx264","-preset","fast","-crf","0","-pix_fmt","yuv420p",
        "-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv",
        "-video_track_timescale","48000","-use_editlist","0"]);
    if asset.audio {
        // atempo preserves pitch rather than changing the sample playback rate.
        // Bounded padding accommodates filter latency, never an unbounded tail.
        let af=format!("asetpts=PTS-STARTPTS,atrim=start={}:end={},asetpts=PTS-STARTPTS,aresample=48000,atempo={:.6},apad=pad_len=4800,atrim=end_sample={output},asetpts=PTS-STARTPTS",seconds(first),seconds(first+consumed),speed as f64/1000.);
        args.extend(crate::ss(&["-map","0:a:0","-af",&af,"-c:a","pcm_s24le","-ar","48000"]));
    }else{args.push("-an".into());}
    args.push(crate::strpath(&dest)?);
    r.ff(args,None,false)?;
    r.check()?;
    let proof=r.probe(&dest,true)?;
    let streams=proof["streams"].as_array().ok_or("Missing derived streams")?;
    let picture=streams.iter().find(|s|s["codec_type"]=="video").ok_or("Missing derived video")?;
    let frames=picture["nb_read_frames"].as_str().and_then(|s|s.parse::<u64>().ok());
    let ticks=picture["duration_ts"].as_u64().or_else(||picture["duration_ts"].as_str()?.parse().ok());
    if frames!=Some(count)||picture["time_base"]!="1/48000"||ticks!=Some(output)||picture["start_pts"].as_i64()!=Some(0){
        return Err(err("La interpolación no cubrió exactamente todos los cuadros y tiempos; no se aplicó"));
    }
    if asset.audio{
        let sound=streams.iter().find(|s|s["codec_type"]=="audio").ok_or("Missing derived audio")?;
        let n=sound["duration_ts"].as_u64().or_else(||sound["duration_ts"].as_str()?.parse().ok());
        if sound["time_base"]!="1/48000"||n!=Some(output){return Err(err("La duración de audio no coincide; no se aplicó"));}
    }
    if hash(&source)?!=*asset_id{return Err(err("Cambió el original durante el procesamiento"));}
    let sha=hash(&dest)?;
    let store=j.join("retimed");std::fs::create_dir_all(&store)?;
    let saved=store.join(format!("{sha}.mov"));
    if saved.exists(){if hash(&saved)?!=sha{return Err(err("Derivative collision"));}}
    else{std::fs::hard_link(&dest,&saved)?;}
    let media=media_ingestion::prepare(&j,&saved,media_ingestion::Kind::Video,0,None,r)?;
    if media.frames*1600<duration||media.has_audio!=asset.audio{return Err(err("No se verificó la duración de la copia"));}
    let change=Action::Edit{ops:vec![Edit::ReplaceWithDerivative{id:id.into(),media}]};
    let q=Request{expected_revision:revision,request_id:format!("retime:{}",crate::key(&(revision,&change))?),change};
    commands::preview(&j,&q)?;
    r.check()?;
    commands::commit(&j,q)?;
    commands::view(&j)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn exact_budget(){
        assert_eq!(plan(48001,1250).unwrap(),(49600,62000,74000));
        assert!(plan(0,1000).is_err());assert!(plan(48000,2001).is_err());
    }
}
