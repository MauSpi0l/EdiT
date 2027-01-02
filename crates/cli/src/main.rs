use douno_core::*;
use std::{path::{Path,PathBuf},collections::BTreeMap};
mod fixture;
mod runtime;
mod advanced;
mod studio;
mod linear;
mod precision;
mod consolidated;
mod production;
mod audio_studio;
mod studio_087;
fn write_new(path:&Path,data:&[u8])->Result<()>{use std::io::Write;let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;f.write_all(data)?;f.sync_all()?;Ok(())}
fn run()->Result<()> {let mut args=std::env::args().skip(1);let mode=args.next().unwrap_or_default();let mut opts=BTreeMap::new();while let Some(k)=args.next(){if !k.starts_with("--"){return Err("expected --option value".into());}opts.insert(k,args.next().ok_or("missing option value")?);}let get=|k:&str|opts.get(k).map(String::as_str).ok_or_else(||format!("missing {k}"));
 if studio_087::run(&mode,&opts)?||audio_studio::run(&mode,&opts)?||production::run(&mode,&opts)?||consolidated::run(&mode,&opts)?||precision::run(&mode,&opts)?||linear::run(&mode,&opts)?||studio::run(&mode,&opts)?||advanced::run(&mode,&opts)?||runtime::run(&mode,&opts)?{return Ok(());}
 if mode=="motor"{
  // Superficie del motor de medios: decide sin fallback silencioso y
  // lo declara en JSON. `--motor nativo` sobre material fuera de
  // perfil se abstiene con motivo (exit 1), no usa FFmpeg a escondidas.
  let input=Path::new(get("--in")?);
  let solicitud=douno_media_io::motor::Solicitud::parse(opts.get("--motor").map(String::as_str).unwrap_or("auto"))?;
  let op=douno_media_io::motor::Operacion::parse(opts.get("--op").map(String::as_str).unwrap_or("probe"))?;
  let decision=douno_media_io::motor::decidir(op,input,solicitud)?;
  let mut informe=serde_json::json!({"operacion":op.nombre(),"motor":decision.motor.nombre(),"excepcion":decision.excepcion,"motivo":decision.motivo,"entrada":input.display().to_string()});
  match op{
   douno_media_io::motor::Operacion::Probe=>{
    if decision.motor==douno_media_io::motor::Motor::Nativo{
     let n=douno_media_io::motor::probe_nativo(input)?;
     informe["probe"]=serde_json::json!({"formato":n.formato,"duracion_muestras_48k":n.duracion_muestras,"tiene_audio":n.tiene_audio,"tiene_video":n.tiene_video,"ancho":n.ancho,"alto":n.alto,"fps_num":n.fps_num,"fps_den":n.fps_den,"cuadros":n.cuadros,"canales":n.canales,"solo_cabecera":n.solo_cabecera});
    }else{
     let (duracion,tiene_audio)=douno_media_io::probe(input)?;
     informe["probe"]=serde_json::json!({"duracion_muestras_48k":duracion,"tiene_audio":tiene_audio,"solo_cabecera":false});
    }
   }
   douno_media_io::motor::Operacion::AudioMono48=>{
    let pcm=douno_media_io::motor::audio_mono48(input,solicitud)?;
    let pico=pcm.iter().fold(0f32,|a,&v|a.max(v.abs()));
    informe["audio"]=serde_json::json!({"muestras_mono_48k":pcm.len(),"pico":pico});
   }
   douno_media_io::motor::Operacion::Gris5=>{
    let gris=douno_media_io::motor::gris5(input,solicitud)?;
    informe["gris"]=serde_json::json!({"bytes":gris.len(),"fotogramas_96x54":gris.len()/(96*54)});
   }
   douno_media_io::motor::Operacion::AudioEstereo48=>{
    let (pcm,_)=douno_media_io::motor::audio_estereo48(input,solicitud)?;
    let pico=pcm.iter().fold(0f32,|a,f|a.max(f[0].abs()).max(f[1].abs()));
    informe["estereo"]=serde_json::json!({"muestras_48k":pcm.len(),"pico":pico});
   }
   douno_media_io::motor::Operacion::VideoRgb=>{
    let (rgb,_)=douno_media_io::motor::video_rgb(input,solicitud,64,36,5)?;
    informe["rgb"]=serde_json::json!({"bytes":rgb.len(),"fotogramas_64x36":rgb.len()/(64*36*3)});
   }
   douno_media_io::motor::Operacion::ProxyPreview=>{
    // Solo decisión: el proxy se construye en preview con su Spec.
    informe["proxy"]=serde_json::json!({"decision_solo":true});
   }
  }
  println!("{}",serde_json::to_string_pretty(&informe)?);
  return Ok(());
 }
 if mode=="fixture"{return fixture::generate(Path::new(get("--out")?));}
 if mode=="verify"{
  let p:Project=serde_json::from_slice(&std::fs::read(get("--project")?)?)?;douno_timeline::validate(&p)?;let out=Path::new(get("--out")?);let end=p.tracks.iter().flat_map(|t|t.clips.iter()).map(|c|c.start_frame+c.frames).max().ok_or("empty timeline")?;let expected=p.profile.samples_at(end);let (w,h)=douno_export::dimensions(&p.profile,opts.get("--draft").map(String::as_str)==Some("true"));
  if douno_media_io::native::is_y4m(out){let v=douno_media_io::native::Y4m::open(out)?;let a=douno_media_io::native::read_wav(&out.with_extension("wav"))?;if v.duration()!=expected||a.frames() as u64!=expected||v.width!=w as usize||v.height!=h as usize||v.fps_num!=p.profile.fps.num as u64||v.fps_den!=1{return Err("output profile or duration mismatch".into())}}
  else{let mut cmd=std::process::Command::new(std::env::var_os("DOUNO_FFPROBE").unwrap_or_else(||"ffprobe".into()));let o=douno_media_io::checked(cmd.args(["-v","error","-count_frames","-show_streams","-show_format","-of","json"]).arg(out))?;let m:serde_json::Value=serde_json::from_slice(&o.stdout)?;let streams=m["streams"].as_array().ok_or("no streams")?;let v=streams.iter().find(|s|s["codec_type"]=="video").ok_or("no video")?;let count=v["nb_read_frames"].as_str().ok_or("frame count missing")?.parse::<u64>()?;let duration=m["format"]["duration"].as_str().ok_or("duration missing")?.parse::<f64>()?;if count!=end||v["width"].as_u64()!=Some(w as u64)||v["height"].as_u64()!=Some(h as u64)||!duration.is_finite()||(duration-expected as f64/SR as f64).abs()>0.05||!streams.iter().any(|s|s["codec_type"]=="audio"){return Err("compressed output verification failed".into())}}
  println!("Verified {} frames; expected {} audio samples/channel",end,expected);return Ok(());
 }
 if mode=="render"{
  let p:Project=serde_json::from_slice(&std::fs::read(get("--project")?)?)?;
  let out=Path::new(get("--out")?);
  let backend=douno_export::Backend::select(out,opts.get("--backend").map(String::as_str).unwrap_or("auto"))?;
  let draft=opts.get("--draft").map(String::as_str)==Some("true");
  // Color/subtítulos en la salida nativa: grade JSON (PreviewGrade),
  // LUT .cube y cues SRT → sidecars SRT/VTT/TTML del motor propio.
  // Pedirlos con backend ffmpeg se abstiene: esa ruta los lleva por
  // la entrega con preset, no se ignoran en silencio.
  // Params del proyecto consumidos de verdad (color/audio/motion/
  // vfx/export/subtitulos/timeline); los flags de abajo pisan.
  let consumo=douno_export::consumir_params(&p);
  if !consumo.recibo.aplicados.is_empty()||!consumo.recibo.abstenciones.is_empty(){println!("Params: aplicados [{}] abstenciones [{}]",consumo.recibo.aplicados.join("; "),consumo.recibo.abstenciones.join("; "));}
  let (proyecto_salida,mut opciones)=douno_export::aplicar_salida_export(&p,&consumo);
  if let Some(path)=opts.get("--grade-json"){opciones.grade=Some(serde_json::from_slice(&std::fs::read(path)?)?);}
  if let Some(path)=opts.get("--lut-cube"){opciones.lut_cube=Some(PathBuf::from(path));}
  if let Some(path)=opts.get("--subtitulos"){opciones.subtitulos=douno_export::parse_srt_cues(&std::fs::read_to_string(path)?)?;}
  if let Some(formatos)=opts.get("--formatos-subtitulos"){for f in formatos.split(','){opciones.formatos_subtitulos.push(douno_export::FormatoSubtitulos::desde_nombre(f.trim())?);}}
  // Fundido cruzado y título quemado del motor propio:
  // --fundido-cuadros N (ventana centrada en cada corte) y
  // --titulo inicio:fin:texto (muestras a 48 kHz, \n = línea nueva).
  if let Some(n)=opts.get("--fundido-cuadros"){opciones.fundido_cruzado_cuadros=n.parse().map_err(|_|format!("--fundido-cuadros inválido: {n:?}"))?;}
  if let Some(t)=opts.get("--titulo"){let mut partes=t.splitn(3,':');let inicio:u64=partes.next().unwrap_or("").parse().map_err(|_|format!("--titulo inicio inválido: {t:?} (inicio:fin:texto)"))?;let fin:u64=partes.next().unwrap_or("").parse().map_err(|_|format!("--titulo fin inválido: {t:?} (inicio:fin:texto)"))?;let texto=partes.next().ok_or("--titulo sin texto (inicio:fin:texto)")?.replace("\\n","\n");opciones.titulos.push(douno_export::TituloNativo{inicio,fin,texto});}
  // Loudness propio BS.1770: --loudness LUFS[:techo_dbtp] (defecto -1,5).
  // Perfil de imagen de la salida nativa: base (defecto) o
  // extendido (color-detallado/profundidad-alta/color-y-profundidad).
  if let Some(v)=opts.get("--perfil-salida"){opciones.perfil_salida=douno_export::PerfilY4m::desde_nombre(v)?;}
  if let Some(v)=opts.get("--loudness"){let mut partes=v.splitn(2,':');let lufs:f64=partes.next().unwrap_or("").parse().map_err(|_|format!("--loudness inválido: {v:?} (LUFS[:techo_dbtp])"))?;let techo:f64=match partes.next(){Some(s)=>s.parse().map_err(|_|format!("--loudness techo inválido: {v:?}"))?,None=>-1.5};opciones.loudness=Some(douno_export::ObjetivoLoudness::nuevo(lufs,techo));}
  let con_opciones=!consumo.recibo.aplicados.is_empty()||opciones.perfil_salida.es_extendido()||opciones.loudness.is_some()||opciones.grade.is_some()||opciones.lut_cube.is_some()||!opciones.subtitulos.is_empty()||!opciones.formatos_subtitulos.is_empty()||opciones.fundido_cruzado_cuadros>0||!opciones.titulos.is_empty();
  if con_opciones&&backend!=douno_export::Backend::Native{return Err("abstención de motor: --grade-json/--lut-cube/--subtitulos/--fundido-cuadros/--titulo/--loudness/--perfil-salida son de la entrega nativa (salida .y4m); con FFmpeg usa la entrega con preset".into());}
  if backend==douno_export::Backend::Native{
   let informe=douno_export::render_nativo_con(&proyecto_salida,out,draft,&opciones)?;
   println!("Nativo: {} cuadros, {} muestras, color {}, sidecars {}, transiciones {}, títulos {}, perfil {}, loudness {}",informe.cuadros,informe.muestras,informe.color.as_deref().unwrap_or("sin tocar"),informe.sidecars_subtitulos.len(),informe.transiciones,informe.titulos_quemados,informe.perfil_salida,informe.loudness.as_ref().map(|l|format!("{:.2}→{:.2} LUFS, TP {:.2} dBTP",l.antes.integrada_lufs.unwrap_or(f64::NAN),l.despues.integrada_lufs.unwrap_or(f64::NAN),l.despues.true_peak_dbtp.unwrap_or(f64::NAN))).unwrap_or_else(||"sin tocar".into()));
   return Ok(());
  }
  return douno_export::render_with(&p,out,draft,backend,opts.get("--codec").map(String::as_str).unwrap_or("mpeg4"));
 }
 if mode=="edit"{let path=get("--project")?;let mut p:Project=serde_json::from_slice(&std::fs::read(path)?)?;let data=std::fs::read(get("--command")?)?;let value:serde_json::Value=serde_json::from_slice(&data)?;let cmds:Vec<douno_core::Command>=if value.is_array(){serde_json::from_value(value)?}else{vec![serde_json::from_value(value)?]};douno_timeline::apply_batch(&mut p,&cmds)?;write_new(Path::new(get("--out")?),&serde_json::to_vec_pretty(&p)?)?;return Ok(());}
 if mode!="autocut"&&mode!="init"{return Err("usage: fixture --out fixtures; autocut --music a.wav --clips ./media --tone hype --out v.y4m; init --music ... --clips ... --out v.mp4; render/edit --project ... --out ...".into());}
 let music=std::fs::canonicalize(get("--music")?)?;let dir=PathBuf::from(get("--clips")?);let out=PathBuf::from(get("--out")?);let tone=opts.get("--tone").map(String::as_str).unwrap_or("hype");let backend=douno_export::Backend::select(&out,opts.get("--backend").map(String::as_str).unwrap_or("auto"))?;let native=backend==douno_export::Backend::Native;let codec=opts.get("--codec").map(String::as_str).unwrap_or("mpeg4");if native&&!douno_media_io::native::is_wav(&music){return Err("native mode requires PCM16 WAV music".into())}let config=match tone{"hype"=>include_str!("../../../tones/hype.toml"),"tranquilo"=>include_str!("../../../tones/tranquilo.toml"),"cine"=>include_str!("../../../tones/cine.toml"),"prueba"=>include_str!("../../../tones/prueba.toml"),_=>return Err("unknown tone".into())};let mut r=douno_rules::Rule::parse(config)?;if let Some(s)=opts.get("--seed"){r.seed=s.parse()?;}
 let cache=out.parent().unwrap_or(Path::new(".")).join(".douno-cache");std::fs::create_dir_all(&cache)?;let h=douno_media_io::hash(&music)?;let adaptive=match opts.get("--music-engine").map(String::as_str).unwrap_or("adaptive"){"adaptive"=>true,"fixed"=>false,_=>return Err("music engine must be adaptive or fixed".into())};let analyzer=if adaptive{"native-local-viterbi-v4"}else{"native-fft-dp-v2"};let mp=cache.join(format!("music-{analyzer}-{}-{h}.json",if native{"native"}else{"hybrid"}));let m:MusicMap=if mp.exists(){let cached:MusicMap=serde_json::from_slice(&std::fs::read(&mp)?)?;if cached.schema!=SCHEMA||cached.hash!=h||cached.sample_rate!=SR||cached.analyzer!=analyzer||cached.duration>=SR*1800{return Err("invalid music cache; remove it and retry".into())}cached}else{let x=douno_media_io::audio_with(&music,!native)?;if x.len()>=SR as usize*1800{return Err("music limit <30 minutes".into());}let m=if adaptive{douno_audio_analysis::analyze_adaptive(&x,h)}else{douno_audio_analysis::analyze(&x,h)};std::fs::write(&mp,serde_json::to_vec(&m)?)?;m};
 let mut paths=vec![];for e in std::fs::read_dir(dir)?{let e=e?;let p=e.path();if p.is_file()&&matches!(p.extension().and_then(|x|x.to_str()).unwrap_or("").to_ascii_lowercase().as_str(),"mp4"|"mov"|"mkv"|"webm"|"avi"|"m4v"|"y4m"){if native&&!douno_media_io::native::is_y4m(&p){return Err(format!("native mode does not support {}",p.display()).into());}paths.push(std::fs::canonicalize(p)?);}}paths.sort_by(|a,b|douno_media_io::natural_cmp(&a.to_string_lossy(),&b.to_string_lossy()));let mut assets=vec![];
 for path in paths{let h=douno_media_io::hash(&path)?;if assets.iter().any(|a:&Asset|a.id==h){continue;}let exact=opts.get("--exact-vfr").map(String::as_str)==Some("true")&&!douno_media_io::native::is_y4m(&path);let clip_analyzer=if exact{"gray5-activity-v1-vfr"}else{"gray5-activity-v1"};let cp=cache.join(format!("clip-{clip_analyzer}-{h}.json"));let map:ClipMap=if cp.exists(){let cached:ClipMap=serde_json::from_slice(&std::fs::read(&cp)?)?;if cached.schema!=SCHEMA||cached.hash!=h||cached.analyzer!=clip_analyzer||cached.duration>=SR*1800{return Err("invalid clip cache; remove it and retry".into())}cached}else{let (mut duration,has_audio)=douno_media_io::probe(&path)?;if exact{let ix=douno_media_io::vfr::inspect(&path)?;duration=u64::try_from((ix.end as i128-ix.pts[0]as i128)*ix.num as i128*SR as i128/ix.den as i128)?;}if duration>=SR*1800{return Err("clip limit <30 minutes".into());}let (motion,scene_candidates)=douno_motion_analysis::analyze(&douno_media_io::gray_frames(&path)?);let voice_candidates=if has_audio{douno_voice_detect::candidates(&douno_media_io::audio(&path)?)}else{vec![]};let map=ClipMap{schema:SCHEMA,hash:h.clone(),analyzer:clip_analyzer.into(),duration,motion,scene_candidates,voice_candidates,has_audio};std::fs::write(&cp,serde_json::to_vec(&map)?)?;map};assets.push(Asset{id:h,path,map});}
 let (width,height)=match opts.get("--aspect").map(String::as_str).unwrap_or("16:9"){"16:9"=>(1920,1080),"9:16"=>(1080,1920),"1:1"=>(1080,1080),_=>return Err("invalid aspect".into())};let (width,height)=if opts.get("--size").map(String::as_str)==Some("test"){match (width,height){(1920,1080)=>(320,180),(1080,1920)=>(180,320),_=>(180,180)}}else{(width,height)};let fps=opts.get("--fps").map(|v|v.parse()).transpose()?.unwrap_or(30);
 let mut p=Project{schema:SCHEMA,seed:r.seed,tone:tone.into(),profile:OutputProfile{width,height,fps:Rational{num:fps,den:1}},music,music_map:m,assets,tracks:vec![Track{id:1,kind:TrackKind::Video,clips:vec![]}],commands:vec![],notes:vec!["natural filename order; capture date ordering not yet implemented".into()],params:Default::default()};let recognition=douno_audio_analysis::recognition::classify(&p.music_map);if opts.get("--acoustic-adapt").map(String::as_str)==Some("true") {r.fallback_ms=((r.fallback_ms as f32/recognition.cut_bias).round() as u64).max(r.min_shot_ms);}
 let editorial=if mode=="autocut"{if opts.get("--planner").map(String::as_str)==Some("adaptive"){Some(douno_rules::editorial::plan(&mut p,&r,1)?)}else{douno_rules::plan(&mut p,&r)?;None}}else{douno_timeline::validate(&p)?;None};let project=out.with_extension("project.json");write_new(&out.with_extension("recognition.json"),&serde_json::to_vec_pretty(&recognition)?)?;write_new(&project,&serde_json::to_vec_pretty(&p)?)?;if let Some(report)=editorial{write_new(&out.with_extension("editorial.json"),&serde_json::to_vec_pretty(&report)?)?;write_new(&out.with_extension("rhythm.json"),&serde_json::to_vec_pretty(&douno_audio_analysis::adaptive::detail(&p.music_map))?)?;}if mode=="init"||opts.get("--plan-only").map(String::as_str)==Some("true"){println!("Project: {}",project.display());return Ok(());}let draft=out.with_extension(if native{"draft.y4m"}else{"draft.mp4"});douno_export::render_with(&p,&draft,true,backend,codec)?;println!("Draft: {}\nProject: {}",draft.display(),project.display());if opts.get("--draft-only").map(String::as_str)!=Some("true"){douno_export::render_with(&p,&out,false,backend,codec)?;println!("Final: {}",out.display());}Ok(())}
fn main(){if let Err(e)=run(){eprintln!("BY MAUCHRYS: {e}");std::process::exit(1);}}
