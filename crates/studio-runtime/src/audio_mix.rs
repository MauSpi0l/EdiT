//! Premix/master de proyecto sobre el BusGraph nativo (la ruta legacy
//! FFmpeg de mezcla quedó retirada): diálogo y música son buses con
//! inserts (restauración en diálogo si `clean_dialogue`, limitador
//! true-peak en el máster a -1,5 dBTP, y los inserts/sends/faders que
//! traiga el usuario —reverb incluida—), ducking de música por
//! sidechain nativo, fade-out de música por envolvente de clip y
//! normalización lineal a -16 LUFS medida con el QC BS.1770/true-peak
//! del propio grafo. FFmpeg queda solo como respaldo explícito de
//! decodificación (diálogo por plano en `cached_shot` y música cuando
//! el decodificador nativo PCM24 no cubre el formato), declarado en
//! el informe; nunca mezcla.
use super::*;
fn audio_key(p:&Project,s:&Shot,provider:&str,noise_hash:&str)->Result<String>{key(&json!([VERSION,provider,s.sha256,s.start,s.frames,s.dialogue,p.clean_dialogue,noise_hash,p.noise_db]))}
pub(crate) fn cached_shot(p:&Project,s:&Shot,cache:&Path,budget:u64,provider:&str,noise_hash:&str,dir:&Path,r:&Runner,dly:&mut Option<u64>)->Result<(PathBuf,bool)>{
 cached_shot_mode(p,s,cache,budget,provider,noise_hash,dir,r,dly,false)
}
pub(crate) fn cached_shot_mode(p:&Project,s:&Shot,cache:&Path,budget:u64,provider:&str,noise_hash:&str,dir:&Path,r:&Runner,dly:&mut Option<u64>,raw_dialogue:bool)->Result<(PathBuf,bool)>{
 let identity=audio_key(p,s,provider,noise_hash)?;
 let identity=if raw_dialogue{key(&("raw_dialogue_v1",identity))?}else{identity};
 let af=cache.join(format!("a-{identity}"));let af=&af;let samples=s.frames*SPF;let start=format!("{:.9}",s.start as f64/30.);
 if valid_cache(af,"audio.raw")&&fs::metadata(af.join("audio.raw"))?.len()==samples*8{return Ok((af.join("audio.raw"),true))}
 let raw=dir.join("audio.raw");if s.dialogue&&raw_dialogue{let f=format!("aresample=48000,apad,atrim=end_sample={samples}");r.ff(ss(&["-ss",&start,"-i",&s.path,"-map","0:a:0","-vn","-af",&f,"-ac","2","-ar","48000","-f","f32le",&strpath(&raw)?]),None,false)?;}else if s.dialogue&&p.clean_dialogue&&!p.room_tone.is_empty(){audio_native::restore(p,s,dir,r,&raw)?;}else if s.dialogue{let mut f="aresample=48000,highpass=f=80".to_string();if p.clean_dialogue{let d=match *dly{Some(d)=>d,None=>{let d=delay(r)?;*dly=Some(d);d}};f+=&format!(",apad=pad_len={},afftdn=nr=10:nf=-45,atrim=start_sample={d},asetpts=PTS-STARTPTS",d+4800);}f+=&format!(",equalizer=f=250:t=q:w=1:g=-2,acompressor=threshold=0.125:ratio=2:attack=10:release=120,apad,atrim=end_sample={samples}");r.ff(ss(&["-ss",&start,"-i",&s.path,"-map","0:a:0","-vn","-af",&f,"-ac","2","-ar","48000","-f","f32le",&strpath(&raw)?]),None,false)?;}else{File::create(&raw)?.set_len(samples*8)?;}if fs::metadata(&raw)?.len()!=samples*8{return Err(err("PCM sample count mismatch"))}store(af,"audio.raw",&raw,budget,cache)?;
 Ok((af.join("audio.raw"),false))
}
/// Grafo por defecto del premix más el del usuario: restauración en
/// diálogo (si limpia) y true-peak en máster entran salvo que el
/// usuario ya traiga los suyos en ese bus.
fn grafo_premix(p:&Project,dialogue:bool,usuario:&audio_graph::GrafoConfig)->Result<audio_graph::GrafoConfig>{
 usuario.validar().map_err(|e|err(e.to_string()))?;
 if usuario.inserts.iter().any(|i|!matches!(i.bus(),"dialogue"|"music"|"effects"|"master"))
  ||usuario.sends.iter().any(|x|!matches!(x.desde.as_str(),"dialogue"|"music"|"effects")||!matches!(x.hacia.as_str(),"dialogue"|"music"|"effects"))
  ||usuario.faders.iter().any(|f|!matches!(f.bus.as_str(),"dialogue"|"music"|"effects")){
  return Err(err("Grafo de premix: solo buses dialogue/music/effects/master"));
 }
 let mut grafo=usuario.clone();
 if p.clean_dialogue&&dialogue&&!grafo.inserts.iter().any(|i|i.bus()=="dialogue"&&i.nombre()=="restauracion"){
  grafo.inserts.insert(0,serde_json::from_value(json!({"tipo":"restauracion","bus":"dialogue"}))?);
 }
 if !grafo.inserts.iter().any(|i|i.bus()=="master"&&i.nombre()=="true_peak"){
  grafo.inserts.push(serde_json::from_value(json!({"tipo":"true_peak","bus":"master","ceiling_dbtp":-1.5}))?);
 }
 Ok(grafo)
}

/// Build exactly the PCM master used for AAC encoding, on the native
/// bus graph. Files in `t` must be private scratch with `dialogue.raw`
/// already staged (stereo f32le, `total*SPF` frames).
pub(crate) fn master(p:&Project,total:u64,t:&Path,r:&Runner)->Result<Value>{
 master_con_grafo(p,total,t,r,&audio_graph::GrafoConfig::default())
}
pub(crate) fn master_con_grafo(p:&Project,total:u64,t:&Path,r:&Runner,usuario:&audio_graph::GrafoConfig)->Result<Value>{
 let samples=total*SPF;let dialogue=p.shots.iter().any(|s|s.dialogue);
 if fs::metadata(t.join("dialogue.raw"))?.len()!=samples*8{return Err(err("Dialogue PCM length mismatch before native master"))}
 if p.normalize&&!usuario.master.is_empty(){return Err(err("Premix: normalización a -16 LUFS y automatización de máster del usuario a la vez; elige una"))}
 // Música: bucle decodificado a PCM en el scratch. Nativo PCM24 si
 // cubre el formato; si no, FFmpeg solo decodifica (respaldo
 // explícito declarado), la mezcla sigue siendo el grafo nativo.
 let mut music_decode:Option<&'static str>=None;
 if !p.music.is_empty(){
  let target=t.join("music.raw");
  if douno_media_io::pcm24::supports_loop(Path::new(&p.music)){
   let mut raw=File::create(&target)?;
   douno_media_io::pcm24::decode_loop(Path::new(&p.music),0,samples,&mut raw,||r.check().is_err())?;
   drop(raw);music_decode=Some("native_pcm24_loop");
  }else{
   let filter=format!("aresample=48000,aformat=channel_layouts=stereo,atrim=end_sample={samples},asetpts=PTS-STARTPTS");
   r.ff(ss(&["-stream_loop","-1","-i",&p.music,"-map","0:a:0","-vn","-af",&filter,"-ac","2","-ar","48000","-f","f32le",&strpath(&target)?]),None,false)?;
   music_decode=Some("ffmpeg_respaldo_explicito_solo_decodificacion");
  }
  if fs::metadata(&target)?.len()!=samples*8{return Err(err("Music loop PCM length mismatch"))}
 }
 let grafo=grafo_premix(p,dialogue,usuario)?;
 let duck=dialogue&&!p.music.is_empty();
 let mut dsp=audio_dsp::Settings::default();
 if duck{
  // Equivalente nativo del sidechain legacy (threshold 0,035 =
  // -29,1 dBFS, attack 15 ms, release 250 ms); la reducción es un
  // suelo declarado de 12 dB con rodilla suave, no la curva ratio 6
  // de FFmpeg: capacidad conservada, curva declarada en el informe.
  dsp.dialogue.duck_db=12.;dsp.dialogue.threshold_db=-29.;dsp.dialogue.attack_ms=15.;dsp.dialogue.release_ms=250.;
 }
 let fade=(samples/4).min(24_000);
 let mut tracks=vec![audio_graph::Track{id:"dialogue".into(),bus:"dialogue".into(),gain:1.,balance:0.,mute:false,solo:false,
  clips:vec![audio_graph::Clip{path:"dialogue.raw".into(),sha256:hash(&t.join("dialogue.raw"))?,at:0,source_start:0,frames:samples,gain_start:1.,gain_end:1.}]}];
 if !p.music.is_empty(){
  let sha=hash(&t.join("music.raw"))?;
  let clips=if fade>0&&fade<samples{
   vec![
    audio_graph::Clip{path:"music.raw".into(),sha256:sha.clone(),at:0,source_start:0,frames:samples-fade,gain_start:1.,gain_end:1.},
    audio_graph::Clip{path:"music.raw".into(),sha256:sha,at:samples-fade,source_start:samples-fade,frames:fade,gain_start:1.,gain_end:0.},
   ]
  }else{
   vec![audio_graph::Clip{path:"music.raw".into(),sha256:sha,at:0,source_start:0,frames:samples,gain_start:1.,gain_end:1.}]
  };
  tracks.push(audio_graph::Track{id:"music".into(),bus:"music".into(),gain:1.,balance:0.,mute:false,solo:false,clips});
 }
 let mut buses=vec![
  audio_graph::Bus{id:"dialogue".into(),gain:1.,layout:None,destino_51:None},
  audio_graph::Bus{id:"music".into(),gain:p.music_gain,layout:None,destino_51:None},
 ];
 if grafo.inserts.iter().any(|i|i.bus()=="effects")||grafo.sends.iter().any(|x|x.desde=="effects"||x.hacia=="effects")||grafo.faders.iter().any(|f|f.bus=="effects"){
  buses.push(audio_graph::Bus{id:"effects".into(),gain:1.,layout:None,destino_51:None});
 }
 let manifest=audio_graph::Manifest{schema:1,sample_rate:48000,frames:samples,master_gain:1.,buses,grafo:grafo.clone(),master_layout:None,tracks};
 let manifest_path=t.join("premix-graph.json");save_new(&manifest_path,&manifest)?;
 let primera=t.join("premix-mix.raw");
 let receipt=audio_graph::render_dsp(&manifest_path,&primera,0,samples,r,&dsp)?;
 let qc=receipt.qc.as_ref().ok_or("Native premix QC missing")?;
 let (input_lufs,input_tp)=(qc.integrated_lufs,qc.true_peak_dbtp);
 let mut status="disabled_or_silent";let mut gain_db=0f64;let mut capped=false;
 let mut final_receipt=None;
 if p.normalize&&(dialogue||!p.music.is_empty()){
  match input_lufs{
   Some(lufs)=>{
    // loudnorm lineal nativo: ganancia a -16 LUFS acotada por el
    // margen true-peak a -1,5 dBTP (sin aplastar con el limitador).
    let target=-16.-lufs;
    let headroom=input_tp.map_or(f64::INFINITY,|tp|-1.5-tp);
    gain_db=target.min(headroom);capped=headroom<target;
    status="applied";
    if gain_db.abs()>0.01{
     let manifest2=audio_graph::Manifest{schema:1,sample_rate:48000,frames:samples,master_gain:1.,
      buses:manifest.buses.iter().map(|b|audio_graph::Bus{id:b.id.clone(),gain:b.gain,layout:None,destino_51:None}).collect(),
      grafo:audio_graph::GrafoConfig{master:vec![serde_json::from_value(json!({"muestra":0,"valor":10f64.powf(gain_db/20.)}))?],..grafo.clone()},
      master_layout:None,
      tracks:manifest.tracks.iter().map(|t|audio_graph::Track{id:t.id.clone(),bus:t.bus.clone(),gain:t.gain,balance:t.balance,mute:t.mute,solo:t.solo,
       clips:t.clips.iter().map(|c|audio_graph::Clip{path:c.path.clone(),sha256:c.sha256.clone(),at:c.at,source_start:c.source_start,frames:c.frames,gain_start:c.gain_start,gain_end:c.gain_end}).collect()}).collect()};
     let manifest2_path=t.join("premix-graph-norm.json");save_new(&manifest2_path,&manifest2)?;
     final_receipt=Some(audio_graph::render_dsp(&manifest2_path,&t.join("master.raw"),0,samples,r,&dsp)?);
    }
   }
   None=>{status="silent_or_unmeasurable";}
  }
 }
 if final_receipt.is_none(){
  fs::rename(&primera,t.join("master.raw"))?;
 }
 if fs::metadata(t.join("master.raw"))?.len()!=samples*8{return Err(err("Master PCM length mismatch"))}
 let salida=final_receipt.as_ref().unwrap_or(&receipt);
 let qc_out=salida.qc.as_ref().ok_or("Native premix QC missing")?;
 Ok(json!({
  "status":status,
  "provider":"native_bus_graph_premix",
  "ffmpeg_en_mezcla":false,
  "music_decode":music_decode,
  "dialogue_decode":"cached_shot_respaldo_explicito_decodificacion_y_limpieza_por_plano",
  "inserts":salida.grafo.as_ref().map(|g|g.inserts.clone()),
  "latency_samples":salida.grafo.as_ref().map(|g|g.latency_samples),
  "latency_compensated":true,
  "ducking":if duck{json!({"threshold_db":-29.0,"duck_db":12.0,"attack_ms":15.0,"release_ms":250.0,"max_music_reduction_db":salida.dsp.as_ref().map(|d|d.max_music_reduction_db)})}else{Value::Null},
  "music_fade_out_samples":if p.music.is_empty(){0}else{fade},
  "input_lufs":input_lufs,
  "gain_db":gain_db,
  "true_peak_capped":capped,
  "output_lufs":qc_out.integrated_lufs,
  "output_true_peak_dbtp":qc_out.true_peak_dbtp,
  "qc":serde_json::to_value(qc_out)?,
 }))
}
/// Produce one immutable PCM file from a project snapshot, sharing the render audio cache.
/// Publication is atomic; callers own and remove `out`. Max sequence length bounds disk use.
pub fn premix(p:&Project,out:&Path,cache:&Path,r:&Runner,budget_mib:u64)->Result<u64>{
 Ok(premix_con_informe(p,out,cache,r,budget_mib,&audio_graph::GrafoConfig::default())?.0)
}
/// Premix con grafo del usuario (inserts/sends/faders sobre
/// dialogue/music/effects/master, reverb incluida) sobre la misma
/// ruta nativa; devuelve frames e informe de mezcla/QC.
pub fn premix_con_grafo(p:&Project,out:&Path,cache:&Path,r:&Runner,budget_mib:u64,grafo:&audio_graph::GrafoConfig)->Result<(u64,Value)>{
 premix_con_informe(p,out,cache,r,budget_mib,grafo)
}
fn premix_con_informe(p:&Project,out:&Path,cache:&Path,r:&Runner,budget_mib:u64,grafo:&audio_graph::GrafoConfig)->Result<(u64,Value)>{
 let total=validate(p)?;if out.exists()||!(64..=32768).contains(&budget_mib){return Err(err("New PCM output and valid cache budget required"))}let before=fingerprint(p)?;let _lock=Lock::new(cache)?;let cache=fs::canonicalize(cache)?;let scratch=Temp::new(parent(out))?;let t=&scratch.0;let provider=key(&r.run(&env::var("DOUNO_FFMPEG").unwrap_or_else(|_|"ffmpeg".into()),&ss(&["-version"]),None)?.0)?;let noise_hash=if p.room_tone.is_empty(){String::new()}else{hash(Path::new(&p.room_tone))?};let mut dly=None;let mut audio=File::create(t.join("dialogue.raw"))?;
 for s in &p.shots{r.check()?;let unit=Temp::new(t)?;let (raw,_)=cached_shot(p,s,&cache,budget_mib*MIB,&provider,&noise_hash,&unit.0,r,&mut dly)?;io::copy(&mut File::open(raw)?,&mut audio)?;}drop(audio);let informe=master_con_grafo(p,total,t,r,grafo)?;r.check()?;if fingerprint(p)?!=before{return Err(err("Source changed during audio premix"))}fs::hard_link(t.join("master.raw"),out)?;Ok((total*SPF,informe))
}
