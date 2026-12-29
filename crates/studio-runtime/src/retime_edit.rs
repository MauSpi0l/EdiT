//! Local retimed derivative. Rust owns identity, rational timing, cancellation,
//! media admission and one atomic edit. The existing FFmpeg provider performs
//! motion-compensated interpolation; native-retime-audio optionally stages Rust DSP.
//! FFmpeg remains the decoder and encoder for this candidate.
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
    // Constant-rate τ(t) over the output window; one ceiling at coverage.
    let tau=douno_core::tau::Tau::from_permille(douno_core::tau::TauUnit::Samples48k,
        &[(0,rate as i32),(output,rate as i32)])?;
    let consumed=u64::try_from(tau.consumed_ceil()?)?;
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
    if let Some(sound)=audio.first(){
        // The filters reset both timestamps. Never silently discard an A/V offset.
        if video["start_pts"].as_i64()!=Some(0)||sound["start_pts"].as_i64()!=Some(0){
            return Err(err("Velocidad requiere video y audio con origen común en cero."));
        }
    }
    let stage=Temp::new(&j)?;
    let dest=stage.0.join("retimed.mov");
    let speed=settings.rate_permille;
    let count=output/800; // 60 fps; even frame count preserves the 30 fps asset budget.
    let sampler=if settings.optical{
        "minterpolate=fps=60:mi_mode=mci:mc_mode=aobmc:me_mode=bidir:vsbmc=1"
    }else{"fps=60:round=near"};
    let vf=format!("setpts=PTS-STARTPTS,trim=start={}:end={},setpts=(PTS-STARTPTS)*1000/{speed},{sampler},trim=end_frame={count},setpts=PTS-STARTPTS",seconds(first),seconds(limit));
    let mut args=crate::ss(&["-protocol_whitelist","file,pipe","-format_whitelist",douno_media_io::format_router::LOCAL_FORMATS,"-i",&crate::strpath(&source)?]);
    #[cfg(feature="native-retime-audio")]
    if asset.audio {
        let a=audio[0];let rate=a["sample_rate"].as_str().and_then(|v|v.parse::<u32>().ok()).ok_or("Missing native audio rate")?;
        let ch=a["channels"].as_u64().ok_or("Missing channel count")? as usize;
        let native=stage.0.join("retimed.f32");
        let timing=crate::av_native::Plan::new(Clock::new(douno_core::time::Rate::FPS_60)?,count,first,speed,limit)?;
        if timing.consumed_samples()!=consumed||timing.output_samples()!=output{
            return Err(err("El reloj de audio no coincide con el plan de velocidad"));
        }
        prepare_native_audio(&source,&stage.0,&native,first,limit,&timing,rate,ch,r)?;
        args.extend(crate::ss(&["-f","f32le","-ar","48000","-ac",&ch.to_string(),"-i",&crate::strpath(&native)?]));
    }
    args.extend(crate::ss(&["-map","0:v:0","-vf",&vf,"-r","60","-fps_mode","cfr","-c:v","libx264","-preset","fast","-crf","0","-pix_fmt","yuv420p",
        "-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709",
        "-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv",
        "-video_track_timescale","48000","-use_editlist","0"]));
    if asset.audio {
        // atempo preserves pitch rather than changing the sample playback rate.
        // Bounded padding accommodates filter latency, never an unbounded tail.
        #[cfg(not(feature="native-retime-audio"))]
        let af=format!("asetpts=PTS-STARTPTS,atrim=start={}:end={},asetpts=PTS-STARTPTS,aresample=48000,atempo={:.6},apad=pad_len=4800,atrim=end_sample={output},asetpts=PTS-STARTPTS",seconds(first),seconds(first+consumed),speed as f64/1000.);
        #[cfg(not(feature="native-retime-audio"))]
        args.extend(crate::ss(&["-map","0:a:0","-af",&af,"-c:a","pcm_s24le","-ar","48000"]));
        #[cfg(feature="native-retime-audio")]
        args.extend(crate::ss(&["-map","1:a:0","-c:a","pcm_s24le","-ar","48000"]));
    }else{args.push("-an".into());}
    args.push(crate::strpath(&dest)?);
    r.ff(args,None,false)?;
    r.check()?;
    let proof=r.probe(&dest,true)?;
    let streams=proof["streams"].as_array().ok_or("Missing derived streams")?;
    let picture=streams.iter().find(|s|s["codec_type"]=="video").ok_or("Missing derived video")?;
    let frames=picture["nb_read_frames"].as_str().and_then(|s|s.parse::<u64>().ok());
    let ticks=picture["duration_ts"].as_u64().or_else(||picture["duration_ts"].as_str()?.parse().ok());
    if picture["color_primaries"]!="bt709" || picture["color_transfer"]!="bt709"
        || picture["color_space"]!="bt709" || picture["color_range"]!="tv"
        || picture["pix_fmt"]!="yuv420p" || picture["field_order"]!="progressive" {
        return Err(err("La copia no conservó la señal SDR Rec.709. No se aplicó el cambio."));
    }
    if frames!=Some(count)||picture["time_base"]!="1/48000"||ticks!=Some(output)||picture["start_pts"].as_i64()!=Some(0){
        return Err(err("La interpolación no cubrió exactamente todos los cuadros y tiempos; no se aplicó"));
    }
    if asset.audio{
        let sound=streams.iter().find(|s|s["codec_type"]=="audio").ok_or("Missing derived audio")?;
        let n=sound["duration_ts"].as_u64().or_else(||sound["duration_ts"].as_str()?.parse().ok());
        if sound["start_pts"].as_i64()!=Some(0)||sound["channels"]!=audio[0]["channels"]||
            sound["codec_name"]!="pcm_s24le"||sound["sample_rate"]!="48000"||
            sound["time_base"]!="1/48000"||n!=Some(output){return Err(err("La duración de audio no coincide; no se aplicó"));}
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

#[cfg(feature="native-retime-audio")]
fn prepare_native_audio(source:&Path,stage:&Path,dest:&Path,first:u64,limit:u64,plan:&crate::av_native::Plan,rate:u32,ch:usize,r:&Runner)->Result<()>{
    use std::io::{Read,Write};
    if !(8000..=192000).contains(&rate)||!(1..=2).contains(&ch)||limit<=first{return Err(err("Unsupported native audio window"));}
    let a=u128::from(first)*u128::from(rate);
    if a%48000!=0{return Err(err("Source audio origin is not sample aligned"));}
    let a=u64::try_from(a/48000)?;
    let b=u64::try_from((u128::from(limit)*u128::from(rate)).div_ceil(48000))?;
    let frames=b.checked_sub(a).ok_or("Audio window overflow")?;
    let samples=usize::try_from(frames)?.checked_mul(ch).ok_or("PCM window overflow")?;
    if samples>16_000_000{return Err(err("PCM window budget"));}
    let raw=stage.join("source-window.f32");
    // Provider decodes native-rate samples, without resampling or tempo filters.
    let af=format!("asetpts=PTS-STARTPTS,atrim=start_sample={a}:end_sample={b}");
    r.ff(crate::ss(&["-protocol_whitelist","file,pipe","-format_whitelist",douno_media_io::format_router::LOCAL_FORMATS,
        "-i",&crate::strpath(source)?,"-map","0:a:0","-vn","-af",&af,"-c:a","pcm_f32le","-f","f32le",&crate::strpath(&raw)?]),None,false)?;
    let mut file=std::fs::File::open(&raw)?;
    if file.metadata()?.len()!=samples as u64*4{return Err(err("Decoded PCM window incomplete"));}
    let mut pcm=Vec::with_capacity(samples);let mut buf=[0u8;8192];let mut left=samples*4;
    while left>0{r.check()?;let n=left.min(buf.len());file.read_exact(&mut buf[..n])?;for x in buf[..n].chunks_exact(4){pcm.push(f32::from_le_bytes(x.try_into()?));}left-=n;}
    let out=plan.audio(&pcm,ch,rate,&||r.check().is_err())?;
    if out.len()!=usize::try_from(plan.output_samples())?*ch{return Err(err("Native audio duration mismatch"));}
    let mut file=std::io::BufWriter::new(std::fs::File::create(dest)?);
    for block in out.chunks(2048){r.check()?;for v in block{file.write_all(&v.to_le_bytes())?;}}
    file.flush()?;Ok(())
}
#[cfg(all(test,feature="native-retime-audio"))]
#[test]fn native_retime_audio_provider(){
    let r=Runner::default();let stage=Temp::new(&std::env::temp_dir()).unwrap();
    let source=stage.0.join("tone.wav");let dest=stage.0.join("out.f32");
    r.ff(crate::ss(&["-f","lavfi","-i","sine=frequency=440:sample_rate=44100:duration=2","-c:a","pcm_s16le",&crate::strpath(&source).unwrap()]),None,false).unwrap();
    let plan=crate::av_native::Plan::new(Clock::new(douno_core::time::Rate::FPS_60).unwrap(),60,0,1250,72000).unwrap();
    prepare_native_audio(&source,&stage.0,&dest,0,72000,&plan,44100,1,&r).unwrap();
    let raw=std::fs::read(dest).unwrap();assert_eq!(raw.len(),48000*4);
    let samples:Vec<f32>=raw.chunks_exact(4).map(|x|f32::from_le_bytes(x.try_into().unwrap())).collect();
    let n=samples.windows(2).filter(|x|x[0]<=0.&&x[1]>0.).count();assert!((n as i32-440).abs()<10);
}
