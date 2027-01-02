use douno_studio::*;
use std::{env,fs::File,io::BufReader,path::{Path,PathBuf}};
#[cfg(feature="desktop")] mod desktop;
#[cfg(feature="desktop")] mod desktop_sequence;
#[cfg(feature="desktop")] mod portable_entry;
#[cfg(feature="desktop")] mod desktop_nodal;
#[cfg(feature="desktop")] #[path="ui/theme.rs"] mod desktop_ui;
#[cfg(feature="desktop")] #[path="ui/luma.rs"] mod desktop_luma;
#[cfg(feature="desktop")] #[path="ui/shell.rs"] mod desktop_shell;
#[cfg(feature="desktop")] #[path="ui/components.rs"] mod desktop_components;
#[cfg(feature="desktop")] #[path="ui/quality.rs"] mod desktop_quality;
#[cfg(feature="desktop")] #[path="ui/instruments.rs"] mod desktop_instruments;
#[cfg(feature="desktop")] #[path="ui/contextual.rs"] mod desktop_contextual;
#[cfg(feature="desktop")] #[path="ui/system.rs"] mod desktop_system;
mod tracking_cli;
fn main(){
 #[cfg(all(windows,feature="desktop"))]
 portable_entry::configure();
 if let Err(e)=run(){eprintln!("BY MAUCHRYS: {e}");std::process::exit(1);}}
fn read_json(path:&str)->Result<serde_json::Value>{
 let f=File::open(path)?;
 if f.metadata()?.len()>1048576{return Err("JSON input exceeds 1 MiB budget".into())}
 Ok(serde_json::from_reader(BufReader::new(f))?)
}
fn read_op(path:&str)->Result<commands::Edit>{Ok(serde_json::from_value(read_json(path)?)?)}
fn run()->Result<()>{let a:Vec<String>=env::args().skip(1).collect();
 #[cfg(feature="desktop")]
 if let Some(files)=portable_entry::dropped(&a){return desktop::run(files)}
 let usage="douno-studio: --version | --help | gui [JOURNAL | FILE...] | edit-new JOURNAL PROFILE | edit-import JOURNAL REV strict|assume709 bin|first FILE... | typography-shape FONT TEXT [STYLE_JSON] | nodal-auto-spatial REQUEST NEW_RECEIPT | nodal-reconstruct REQUEST NEW_RECEIPT | nodal-camera REQUEST NEW_RECEIPT | nodal-refine-camera REQUEST NEW_RECEIPT | nodal-plan MANIFEST | nodal-render MANIFEST NEW_DIR | nodal-batch BATCH NEW_DIR | nodal-benchmark NEW_RECEIPT cpu|gpu | nodal-journal-spatial JOURNAL CONFIG NEW_RECEIPT | nodal-gui JOURNAL FRAME [SIDE] | rhythm-direct JOURNAL CACHE START END REQUEST_JSON NEW_REPORT [MIX_JSON] | rhythm-place-preview JOURNAL CACHE START END REQUEST_JSON SELECTION_JSON NEW_REPORT [MIX_JSON] | rhythm-place-commit JOURNAL CACHE START END REQUEST_JSON SELECTION_JSON APPROVAL_SHA256 [MIX_JSON] | rhythm-review JOURNAL CACHE START END PROTECTED_JSON NEW_REPORT [MIX_JSON] | timebase NUM DEN START COUNT | sequence-rate JOURNAL REV REQUEST_ID NUM DEN exact|floor | media-ingest JOURNAL REV REQUEST_ID video|audio|image SOURCE [IMAGE_FRAMES] | media-library JOURNAL | chromium-deliver JOURNAL SCENE CHROMIUM HDR_CONFIG sdr|pq|hlg MIX_JSON OUT_MP4 CACHE | color-preview JOURNAL REQUEST_JSON FRAME | chromium-hdr JOURNAL REQUEST_JSON CHROMIUM_EXE HDR_CONFIG NEW_DIR | chromium-capture JOURNAL REQUEST_JSON CHROMIUM_EXE NEW_DIR | color-vector REQUEST_JSON | temporal-index SOURCE | media-preflight SOURCE | media-conform SOURCE NEW_DIR VIDEO_STREAM AUDIO_STREAM_OR_- strict|assume709 | matte-cf-profile REQUEST_JSON | matte-cf REQUEST_JSON NEW_OUT [SIGNAL_JSON] | mask-source-proof JOURNAL ITEM LOCAL_FRAME OUT | mask-request JOURNAL ITEM LOCAL_FRAME REV REPORT NEW_REQUEST --hold | mask-layers PROJECT SHOT CONFIG_JSON NEW_OUT_DIR | object-track PROJECT SHOT X Y WIDTH HEIGHT OUT_DIR [--reframe] | tracking associate|masks|surface|metrics|audit ... | aesthetic-delivery | aesthetic-dynamic OUT_DIR REFERENCE MUSIC_OR_- PROFILE CONFIG_JSON CLIP... | editorial-correlate BUNDLE PCM CONFIG NEW_OUT | region-rank-ppm SOURCE_PPM | aesthetic-composition-batch SOURCE full|selective|rank FRAME... | aesthetic-composition SOURCE FRAME | aesthetic-profiles | aesthetic-describe REFERENCE | aesthetic-plan OUT REFERENCE MUSIC_OR_- PROFILE CLIP... | mcp-stdio [JOURNAL [--allow-edits]] | agent-batch REQUEST_JSON | agent-compact REQUEST_JSON | agent-discover REQUEST_JSON | auto-plan OUT MUSIC_OR_- TONE TITLE CLIP... | plan-hdr OUT MUSIC_OR_- TONE TITLE CLIP... | sequence-hdr-render JOURNAL SETTINGS OUT CACHE | banco-hdr [MEDICIONES_JSON|-] | sequence-hdr-proof JOURNAL SETTINGS FRAME OUT | sequence-proof JOURNAL FRAME SIDE OUT | sequence-render JOURNAL OUT CACHE | luma-audit PROJECT | luma-import PROJECT BINDINGS NEW_DIR | luma-session JOURNAL | luma-session-proxy JOURNAL ROOT | luma-session-proxy-d3d11 JOURNAL ROOT | luma-proxy SOURCE NEW_DIR SIDE | luma-proxy-check SOURCE DIR | edit-init V2 JOURNAL | sequence-plan JOURNAL START COUNT NEW_OUT | sequence-scopes JOURNAL FRAME NEW_OUT | sequence-fcp7 JOURNAL NEW_XML | sequence-fcpxml JOURNAL NEW_FCPXML | fcpxml-inspect FCPXML | aaf-inventario AAF | certificacion-formatos | timeline-track-source JOURNAL ITEM NEW_DIR | timeline-track-request JOURNAL ITEM TRACK REPORT NEW_REQUEST | timeline-track-alpha-request JOURNAL ITEM TRACK REPORT NEW_REQUEST | timeline-projective-request JOURNAL REFERENCE OVERLAY TRACK REPORT NEW_REQUEST | timeline-depth-request JOURNAL ITEM NEAR FAR MASK_REPORT DEPTH_REPORT NEW_REQUEST | timeline-composition-request JOURNAL BUNDLE REVIEW MASKS MODE AUX_OR_- TARGET_OR_- NEW_REQUEST | panel3d-gltf PIEZA_JSON NEW_GLTF [FPS] | panel-catalogo | panel-op SOLICITUD_JSON | panel-motor JOURNAL | raw-inspeccionar SOURCE | raw-op ID SOURCE | primitivas-list JOURNAL | primitivas-preview JOURNAL OP_JSON | primitivas-commit JOURNAL OP_JSON APPROVAL_SHA256 | primitivas-aplicar-preview JOURNAL OP_JSON | primitivas-aplicar-commit JOURNAL OP_JSON APPROVAL_SHA256 | primitivas-limpieza-dialogo | primitivas-estilo PROFILE_JSON MATERIAL_JSON | primitivas-corrientes REFERENCIA_JSON MATERIAL_JSON horizontal|vertical|cuadrado | primitivas-limpieza-preview PCM_F32LE RUIDO_F32LE_O_- [CLEANUP_JSON] | primitivas-mascara-trackeada JOURNAL ITEM [SEMILLA_JSON] | corrientes-flujo JOURNAL REFERENCIA_JSON MATERIAL_JSON horizontal|vertical|cuadrado [OP_SALIDA_JSON] | corrientes-flujo --help | corrientes-exportar JOURNAL PRESET_ID AUDIO_LIMPIO_O_- SUBTITULOS_O_- SALIDA_MP4 [OPCIONES_JSON] | corrientes-exportar --help | corrientes-exportar --presets | corrientes-medir VIDEO referencia|material SALIDA_JSON | corrientes-medir --help | entrega-propia JOURNAL [PRESET_ID] SALIDA | entrega-propia --presets | entrega-propia --help | analisis-escenas JOURNAL ITEM TONO | analisis-escenas-commit JOURNAL ITEM TONO APPROVAL_SHA256 | analisis-multicam REFERENCIA CAMARA... | analisis-proxy ANCHO ALTO CUADROS PRESUPUESTO_MIB LADO_MAX BYTES_POR_PIXEL MS_POR_MEGAPIXEL MS_OBJETIVO | edit-status JOURNAL | edit-preview JOURNAL REQUEST_JSON | edit-commit JOURNAL REQUEST_JSON | edit-snapshot JOURNAL NEW_V2 | migrate INPUT NEW_V2 | restore INPUT NEW_V1 | gui | plan OUT MUSIC_OR_- TONE TITLE CLIP... | render PROJECT OUT CACHE REPORT | publish PROJECT REVIEW REPORT OUT | batch JOBS JOURNAL | check PROJECT | adaptive PROJECT DIR STRENGTH | premix PROJECT PCM CACHE [GRAFO_JSON] | transport-check PCM CAPACITY | transport-seek-check PCM CAPACITY | transport-bench CAPACITY FRAMES | transport-concurrent CAPACITY FRAMES | audio-graph MANIFEST OUT START COUNT | audio-graph-cached MANIFEST OUT BLOCK_CACHE START COUNT | sequence-audio JOURNAL OUT CACHE START COUNT [MIX_JSON] | sequence-audio-cached JOURNAL OUT CACHE BLOCK_CACHE START COUNT [MIX_JSON] | sequence-wav JOURNAL OUT CACHE BLOCK_CACHE START COUNT [MIX_JSON] | sequence-analyze JOURNAL CACHE BLOCK_CACHE START COUNT voice|mix [MIX_JSON] | sequence-audition JOURNAL OUT CACHE BLOCK_CACHE START COUNT MIX_JSON | sequence-audition-loudness JOURNAL OUT CACHE BLOCK_CACHE START COUNT MIX_JSON | sequence-match JOURNAL CACHE NEW_PROFILE LUFS [MIX] | sequence-render-mixed JOURNAL OUT CACHE BLOCK_CACHE [MIX_JSON] | hdr-conform INPUT SETTINGS OUT | proof PROJECT SHOT_INDEX FRAME SIDE OUT | otio-picture-export JOURNAL NEW_OTIO | otio-picture-request JOURNAL OTIO AT NEW_REQUEST | edl-request JOURNAL EDL AT FPS_NUM FPS_DEN [aceptar-perdidas] NEW_REQUEST | web-relieve HTML_PANEL_JSON CUADRO DURACION ID | gen-audio PEDIDO_JSON NUEVO_WAV | paleta JOURNAL_O_- CONSULTA luma|douno | editorial-compare JOURNAL REFERENCE CANDIDATE | editorial-study JOURNAL INPUT | audio-separate SOURCE SHA256 NEW_DIR | audio-separate-semantic SOURCE SHA256 PROVIDER PROVIDER_SHA MODEL MODEL_SHA NEW_DIR [baseline|context] | dialogue-restore SOURCE SOURCE_SHA NOISE NOISE_SHA CONFIG NEW_DIR | dialogue-reference SOURCE SOURCE_SHA REFERENCE REFERENCE_SHA CONFIG NEW_DIR | dialogue-acoustic SOURCE SOURCE_SHA CONFIG NEW_DIR | dialogue-neural SOURCE SHA PROVIDER SHA MODEL SHA NEW_DIR | primitivas-limpieza-escribir PCM_F32LE RUIDO_F32LE_O_- SALIDA_WAV [CLEANUP_JSON] | primitivas-limpieza-escribir --help";if tracking_cli::dispatch(&a)?{return Ok(())}let r=Runner::default();let cmd=a.first().map(String::as_str).unwrap_or("gui");match cmd{
 "edit-new" if a.len()==3=>println!("{}",serde_json::to_string(&commands::create(Path::new(&a[1]),&a[2])?)?),
 "edit-import" if a.len()>=6=>{
    let assume=match a[3].as_str(){"strict"=>false,"assume709"=>true,_=>return Err("Expected strict or assume709".into())};
    let first=match a[4].as_str(){"bin"=>false,"first"=>true,_=>return Err("Expected bin or first".into())};
    let files:Vec<_>=a[5..].iter().map(PathBuf::from).collect();
    let result=cut_room::import(Path::new(&a[1]),a[2].parse()?,&files,90,assume,first,&r)?;
    println!("{}",serde_json::json!({"status":result.view.status,"assets":result.sources,"first":result.first,"notice":result.notice}));
 },
 "--version" | "-V" if a.len()==1 => println!("douno-studio {}",env!("CARGO_PKG_VERSION")),
 "--help" | "-h" if a.len()==1 => {
     for entry in usage.trim_start_matches("douno-studio: ").split(" | ") {
         println!("douno-studio {entry}");
     }
 },
 "editorial-compare" if a.len()==4=>{println!("{}",editorial_trials::compare(&commands::view(Path::new(&a[1]))?,Path::new(&a[2]),Path::new(&a[3]))?);},
 "editorial-study" if a.len()==3=>{println!("{}",editorial_trials::study(&commands::view(Path::new(&a[1]))?,Path::new(&a[2]))?);},
 "otio-picture-export" if a.len()==3=>{let v=commands::view(Path::new(&a[1]))?;save_new(Path::new(&a[2]),&otio::picture(&v)?)?;},
 "otio-picture-request" if a.len()==5=>{let v=commands::view(Path::new(&a[1]))?;let change=otio::read(&v,Path::new(&a[2]),a[3].parse()?)?;let q=commands::Request{expected_revision:v.status.revision,request_id:format!("otio:{}",key(&(v.status.revision,&change))?),change};let impact=commands::preview_impact(Path::new(&a[1]),&q)?;save_new(Path::new(&a[4]),&q)?;println!("{}",serde_json::to_string(&impact)?);},
 "edl-request" if a.len()==7||a.len()==8=>{let v=commands::view(Path::new(&a[1]))?;let aceptar=a.len()==8&&a[6]=="aceptar-perdidas";if a.len()==8&&!aceptar{return Err("edl-request: se esperaba aceptar-perdidas".into())}let fps=douno_core::Rational{num:a[4].parse()?,den:a[5].parse()?};let imp=edl_import::leer(&v,Path::new(&a[2]),fps,a[3].parse()?,aceptar)?;let q=commands::Request{expected_revision:v.status.revision,request_id:format!("edl:{}",key(&(v.status.revision,&imp.accion))?),change:imp.accion.clone()};let impact=commands::preview_impact(Path::new(&a[1]),&q)?;save_new(Path::new(&a[a.len()-1]),&q)?;println!("{}",serde_json::to_string(&serde_json::json!({"titulo":imp.titulo,"fps":imp.fps,"eventos":imp.eventos,"operaciones":imp.operaciones,"sin_perdida":imp.es_sin_perdida(),"informe":imp.informe,"impacto":impact}))?);},
 "web-relieve" if a.len()==5=>{let c=serde_json::from_value(read_json(&a[1])?)?;let p=web_relieve::desde_html(&c,a[2].parse()?,a[3].parse()?)?;println!("{}",serde_json::to_string(&panel3d::op_escena3d(&a[4],&p)?)?);},
 "gen-audio" if a.len()==3=>{let pedido:superficie_gen_audio::PedidoGenAudio=serde_json::from_value(read_json(&a[1])?)?;let recibo=superficie_gen_audio::generar(&pedido,Path::new(&a[2]))?;println!("{}",serde_json::to_string_pretty(&recibo)?);},
 "paleta" if a.len()==4=>{let espacio=paleta::espacio_por_nombre(&a[3])?;let contexto=if a[1]=="-"{douno_session::busqueda::ContextoBusqueda{espacio,nivel_maximo_visible:douno_session::busqueda::Nivel::Profesional,hay_seleccion:false,deshacer:0,rehacer:0}}else{let v=commands::view(Path::new(&a[1]))?;paleta::contexto_desde_vista(&v,espacio,douno_session::busqueda::Nivel::Profesional,false)};let r=paleta::buscar_paleta(&a[2],&contexto,20)?;println!("{}",serde_json::to_string_pretty(&r)?);},
 "media-conform" if a.len()==6=>{let assume=match a[5].as_str(){"strict"=>false,"assume709"=>true,_=>return Err("Expected strict or assume709".into())};let audio=if a[4]=="-"{None}else{Some(a[4].parse()?)};println!("{}",media_conform::conform(Path::new(&a[1]),Path::new(&a[2]),a[3].parse()?,audio,assume,&r)?);},
 "color-preview" if a.len()==4=>{let q=commands::read_request(Path::new(&a[2]))?;println!("{}",sequence::color_preview(Path::new(&a[1]),&q,a[3].parse()?,&r)?);},
 "chromium-deliver" if a.len()==9=>{let f=File::open(&a[2])?;if f.metadata()?.len()>262144{return Err("Chromium scene request too large".into())}let q:chromium_layers::Request=serde_json::from_reader(BufReader::new(f))?;let cfg=File::open(&a[4])?;if cfg.metadata()?.len()>4096{return Err("HDR config too large".into())}let cfg:douno_linear_render::hdr_delivery::Settings=serde_json::from_reader(BufReader::new(cfg))?;let target=douno_linear_render::hdr_pipeline::DeliveryTarget::parse(&a[5])?;let mix=sequence_audio::read_mix(Path::new(&a[6]))?;println!("{}",sequence::chromium_delivery(Path::new(&a[1]),&q,Path::new(&a[3]),&cfg,target,&mix,Path::new(&a[7]),Path::new(&a[8]),&r)?);},
 "chromium-monitor-probe" if a.len()==5=>{let f=File::open(&a[2])?;if f.metadata()?.len()>262144{return Err("Chromium scene request too large".into())}let q:chromium_layers::Request=serde_json::from_reader(BufReader::new(f))?;println!("{}",sequence::chromium_monitor_probe(Path::new(&a[1]),&q,Path::new(&a[3]),Path::new(&a[4]),&r)?);},
 "chromium-hdr" if a.len()==6=>{let f=File::open(&a[2])?;if f.metadata()?.len()>262144{return Err("Chromium scene request too large".into())}let q:chromium_layers::Request=serde_json::from_reader(BufReader::new(f))?;let cfg=File::open(&a[4])?;if cfg.metadata()?.len()>4096{return Err("HDR config too large".into())}let cfg:douno_linear_render::hdr_delivery::Settings=serde_json::from_reader(BufReader::new(cfg))?;println!("{}",sequence::chromium_hdr(Path::new(&a[1]),&q,Path::new(&a[3]),Path::new(&a[5]),&r,&cfg)?);},
 "chromium-capture" if a.len()==5=>{let f=File::open(&a[2])?;if f.metadata()?.len()>262144{return Err("Chromium scene request too large".into())}let q:chromium_layers::Request=serde_json::from_reader(BufReader::new(f))?;println!("{}",chromium_layers::capture(Path::new(&a[1]),&q,Path::new(&a[3]),Path::new(&a[4]),&r)?);},
 "color-vector" if a.len()==2=>{#[derive(serde::Deserialize)]#[serde(deny_unknown_fields)]struct Q{signal:douno_linear_render::authority::Signal,codes:Option<[u32;3]>,rgb:Option<[f32;3]>,alpha:f32}let f=File::open(&a[1])?;if f.metadata()?.len()>4096{return Err("Color vector request too large".into())}let q:Q=serde_json::from_reader(BufReader::new(f))?;let v=douno_linear_render::color_vector_reference(q.signal,q.codes,q.rgb,q.alpha)?;println!("{}",serde_json::to_string(&v)?);},
 "temporal-index" if a.len()==2=>{let path=Path::new(&a[1]);let sha=douno_media_io::hash(path)?;let idx=douno_media_io::temporal_index::inspect(path,&sha,&||false)?;println!("{}",serde_json::json!({"source_sha256":sha,"index":idx,"stats":douno_media_io::temporal_index::stats()}));},
 "media-preflight" if a.len()==2=>println!("{}",serde_json::to_string(&douno_media_io::format_router::inspect(Path::new(&a[1]),&||false)?)?),
 "matte-cf-large" if a.len()==3=>{let f=File::open(&a[1])?;if f.metadata()?.len()>8388608{return Err("Large matte request budget".into())}let q:douno_linear_render::matte::Request=serde_json::from_reader(BufReader::new(f))?;let t=std::time::Instant::now();let r=douno_linear_render::matte::solve_high_precision(&q)?;let ms=t.elapsed().as_secs_f64()*1000.;save_new(Path::new(&a[2]),&r)?;println!("{}",serde_json::json!({"compute_ms":ms,"iterations":r.iterations,"relative_residual":r.relative_residual,"unknown_count":r.unknown_count,"preconditioner":r.preconditioner}));},
 "matte-cf-profile" if a.len()==2=>{
 let f=File::open(&a[1])?;if f.metadata()?.len()>2097152{return Err("Matte request budget".into())}
 let q:douno_linear_render::matte::Request=serde_json::from_reader(BufReader::new(f))?;
 let mut results=Vec::new();
 for mode in ["jacobi","ic0","two_level"]{
 let mut timings=Vec::new();let mut estimate=None;let mut error=None;
 for i in 0..4{let start=std::time::Instant::now();match douno_linear_render::matte::solve_with_preconditioner(&q,mode){Ok(r)=>{let ms=start.elapsed().as_secs_f64()*1000.;if i>0{timings.push(ms)}estimate=Some(r)},Err(e)=>{error=Some(e);break}}}
 results.push(serde_json::json!({"requested":mode,"compute_ms":timings,"estimate":estimate,"error":error}));
 }
 println!("{}",serde_json::json!({"scope":"in-process decode, assembly, preconditioner, solve, quantization; first call excluded; JSON I/O excluded","strategies":results}));
 },
 "matte-cf" if a.len()==3||a.len()==4=>{let f=File::open(&a[1])?;if f.metadata()?.len()>2097152{return Err("Matte request budget".into())}let q:douno_linear_render::matte::Request=serde_json::from_reader(BufReader::new(f))?;let r=if a.len()==4{let f=File::open(&a[3])?;if f.metadata()?.len()>4096{return Err("Signal request budget".into())}let signal=serde_json::from_reader(BufReader::new(f))?;douno_linear_render::matte::solve_managed(&q,signal)?}else{douno_linear_render::matte::solve(&q)?};save_new(Path::new(&a[2]),&r)?;println!("{}",serde_json::json!({"iterations":r.iterations,"relative_residual":r.relative_residual,"unknown_count":r.unknown_count,"scope":r.scope}));},
 "mask-source-proof" if a.len()==5=>println!("{}",sequence::mask_source_proof(Path::new(&a[1]),&a[2],a[3].parse()?,Path::new(&a[4]),&r)?),
 "mask-request" if a.len()==8&&a[7]=="--hold"=>println!("{}",sequence::mask_request(Path::new(&a[1]),&a[2],a[3].parse()?,a[4].parse()?,Path::new(&a[5]),Path::new(&a[6]),&r)?),
 "mask-layers" if a.len()==5=>{let p=load(Path::new(&a[1]))?;let f=File::open(&a[3])?;if f.metadata()?.len()>1048576{return Err("Mask config too large".into())}let cfg:connector::MaskPackage=serde_json::from_reader(BufReader::new(f))?;println!("{}",connector::mask_layers(&p,a[2].parse()?,&cfg,Path::new(&a[4]),&r)?);},
 "object-track" if a.len()==8||a.len()==9&&a[8]=="--reframe"=>{let p=load(Path::new(&a[1]))?;let seed=[a[3].parse()?,a[4].parse()?,a[5].parse()?,a[6].parse()?];println!("{}",connector::object_track(&p,a[2].parse()?,seed,Path::new(&a[7]),a.len()==9,&r)?);},
 "aesthetic-delivery" if a.len()==1=>println!("{}",serde_json::to_string_pretty(aesthetic::DELIVERY)?),
 "aesthetic-dynamic" if a.len()>=7=>{let mut f=File::open(&a[5])?;if f.metadata()?.len()>65536{return Err("Dynamic config too large".into())}let cfg:aesthetic::DynamicConfig=serde_json::from_reader(&mut f)?;let report=aesthetic::dynamic(&r,Path::new(&a[2]),&a[6..].iter().map(PathBuf::from).collect::<Vec<_>>(),if a[3]=="-"{""}else{&a[3]},&a[4],&cfg,Path::new(&a[1]))?;println!("{}",report);},
 "region-rank-sandwich-ppm" if a.len()==2=>println!("{}",region_rank::sandwich_ppm(Path::new(&a[1]))?),
 "editorial-correlate" if a.len()==5=>println!("{}",editorial_correlation::run(Path::new(&a[1]),Path::new(&a[2]),Path::new(&a[3]),Path::new(&a[4]),&r)?),
 "region-rank-ppm" if a.len()==2=>println!("{}",region_rank::rank_ppm(Path::new(&a[1]))?),
 "aesthetic-composition-shared" if a.len()>=4=>{let frames=a[3..].iter().map(|s|s.parse::<u64>()).collect::<std::result::Result<Vec<_>,_>>()?;println!("{}",aesthetic::composition_batch_shared(&r,Path::new(&a[1]),&frames,Path::new(&a[2]))?);},
 "aesthetic-composition-batch" if a.len()>=4&&matches!(a[2].as_str(),"sandwich"|"sandwich-rank")=>{let frames=a[3..].iter().map(|s|s.parse::<u64>()).collect::<std::result::Result<Vec<_>,_>>()?;println!("{}",aesthetic::composition_batch_sandwich(&r,Path::new(&a[1]),&frames,a[2]=="sandwich-rank")?);},
 "aesthetic-composition-batch" if a.len()>=4&&matches!(a[2].as_str(),"full"|"selective"|"rank")=>{let frames=a[3..].iter().map(|s|s.parse::<u64>()).collect::<std::result::Result<Vec<_>,_>>()?;println!("{}",aesthetic::composition_batch(&r,Path::new(&a[1]),&frames,a[2]!="full",a[2]=="rank")?);},
 "aesthetic-composition" if a.len()==4&&a[3]=="--sandwich"=>println!("{}",aesthetic::composition_frame_sandwich(&r,Path::new(&a[1]),a[2].parse()?)?),
 "aesthetic-composition" if a.len()==4&&a[3]=="--experimental-r12"=>println!("{}",aesthetic::composition_frame_experimental(&r,Path::new(&a[1]),a[2].parse()?)?),
 "aesthetic-composition" if a.len()==4&&a[3]=="--selective"=>println!("{}",aesthetic::composition_frame_mode(&r,Path::new(&a[1]),a[2].parse()?,true)?),
 "aesthetic-composition" if a.len()==3=>println!("{}",aesthetic::composition_frame(&r,Path::new(&a[1]),a[2].parse()?)?),
 "aesthetic-profiles" if a.len()==1=>println!("{}",serde_json::to_string_pretty(douno_core::semantic::PROFILES)?),
 "aesthetic-describe" if a.len()==2=>println!("{}",aesthetic::describe(&r,Path::new(&a[1]))?),
 "aesthetic-plan" if a.len()>=6=>{let (p,report)=aesthetic::plan(&r,Path::new(&a[2]),&a[5..].iter().map(PathBuf::from).collect::<Vec<_>>(),if a[3]=="-"{""}else{&a[3]},&a[4])?;save_new(Path::new(&a[1]),&p)?;println!("{}",report);},
 "mcp-stdio" if a.len()==1=>local_agent::serve()?,
 "mcp-stdio" if a.len()==2=>local_agent::serve_scoped(Path::new(&a[1]),false)?,
 "mcp-stdio" if a.len()==3&&a[2]=="--allow-edits"=>local_agent::serve_scoped(Path::new(&a[1]),true)?,
 "agent-batch"|"agent-compact"|"agent-discover" if a.len()==2=>{let file=File::open(&a[1])?;let mut raw=Vec::new();use std::io::Read;file.take(262145).read_to_end(&mut raw)?;if raw.len()>262144{return Err("Agent request too large".into())}let request=serde_json::from_slice(&raw)?;let result=match cmd{"agent-batch"=>local_agent::batch(request),"agent-compact"=>local_agent::compact(request),_=>local_agent::discover(request)}?;println!("{}",result);},
 "auto-plan" if a.len()>=6=>{let p=plan(&r,&a[5..].iter().map(PathBuf::from).collect::<Vec<_>>(),if a[2]=="-" {""}else{&a[2]},&a[3],&a[4],true)?;let frames=validate(&p)?;save_new(Path::new(&a[1]),&p)?;println!("{}",serde_json::json!({"shots":p.shots.len(),"frames":frames,"protected":p.shots.iter().filter(|s|s.dialogue).count(),"review_required":true}));},
 "banco-hdr" if a.len()<=2=>{let mediciones=match a.get(1).map(String::as_str){None|Some("-")=>None,Some(ruta)=>Some(serde_json::from_reader::<_,banco_hdr::MedicionesDisplay>(BufReader::new(File::open(ruta)?))?)};println!("{}",serde_json::to_string_pretty(&banco_hdr::informe(mediciones.as_ref())?)?);},
 "sequence-hdr-render" if a.len()==5=>{let cfg:douno_linear_render::hdr_delivery::Settings=serde_json::from_reader(BufReader::new(File::open(&a[2])?))?;println!("{}",sequence::render_hdr(Path::new(&a[1]),Path::new(&a[3]),Path::new(&a[4]),&r,2048,&cfg)?);},
 "sequence-hdr-monitor-probe" if a.len()>=4=>{let frames=a[3..].iter().map(|x|x.parse::<u64>()).collect::<std::result::Result<Vec<_>,_>>()?;println!("{}",sequence::hdr_monitor_probe(Path::new(&a[1]),Path::new(&a[2]),&frames,&r)?);},
 "sequence-hdr-proof" if a.len()==5=>{let cfg:douno_linear_render::hdr_delivery::Settings=serde_json::from_reader(BufReader::new(File::open(&a[2])?))?;println!("{}",sequence::proof_hdr(Path::new(&a[1]),a[3].parse()?,Path::new(&a[4]),&r,&cfg)?);},
 "plan-hdr" if a.len()>=6=>{let p=plan_hdr(&r,&a[5..].iter().map(PathBuf::from).collect::<Vec<_>>(),if a[2]=="-"{""}else{&a[2]},&a[3],&a[4],false)?;save_new(Path::new(&a[1]),&p)?;},
 "sequence-proof" if a.len()==5=>{println!("{}",sequence::proof(Path::new(&a[1]),a[2].parse()?,a[3].parse()?,Path::new(&a[4]),&r)?);},
 "luma-proxy" if a.len()==4=>{println!("{}",serde_json::to_string_pretty(&luma_proxy::build(Path::new(&a[1]),Path::new(&a[2]),a[3].parse()?,&r)?)?);},
 "luma-proxy-check" if a.len()==3=>{println!("{}",serde_json::to_string_pretty(&luma_proxy::verify(Path::new(&a[1]),Path::new(&a[2]),&r)?)?);},
 "luma-session-proxy-d3d11" if a.len()==3=>{luma_session::launch_hardware(Path::new(&a[1]),Path::new(&a[2]))?;},
 "luma-session-proxy" if a.len()==3=>{luma_session::launch_mode(Path::new(&a[1]),Some(Path::new(&a[2])))?;},
 "luma-session" if a.len()==2=>{luma_session::launch(Path::new(&a[1]))?;},
 "luma-audit" if a.len()==2=>{let report=luma_bridge::audit(Path::new(&a[1]))?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "luma-import" if a.len()==4=>{let report=luma_bridge::import(Path::new(&a[1]),Path::new(&a[2]),Path::new(&a[3]),&r)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "sequence-render" if a.len()==4=>{println!("{}",sequence::render(Path::new(&a[1]),Path::new(&a[2]),Path::new(&a[3]),&r,2048)?);},
 "timebase" if a.len()==5=>{println!("{}",timebase::report(douno_core::Rational::new(a[1].parse()?,a[2].parse()?)?,a[3].parse()?,a[4].parse()?)?);},
 "sequence-rate" if a.len()==7=>{let floor=match a[6].as_str(){"exact"=>false,"floor"=>true,_=>return Err("Rate conversion policy must be exact or floor".into())};let receipt=commands::commit(Path::new(&a[1]),commands::Request{expected_revision:a[2].parse()?,request_id:a[3].clone(),change:commands::Action::Edit{ops:vec![commands::Edit::SetSequenceRate{num:a[4].parse()?,den:a[5].parse()?,floor_boundaries:floor}]}})?;println!("{}",serde_json::to_string(&receipt)?);},
 "media-ingest" if a.len()==6||a.len()==7=>{let kind=match a[4].as_str(){"video"=>media_ingestion::Kind::Video,"audio"=>media_ingestion::Kind::Audio,"image"=>media_ingestion::Kind::Image,_=>return Err("Expected video, audio or image".into())};if a.len()==7&&kind!=media_ingestion::Kind::Image{return Err("Frame duration is for images only".into())}let frames=a.get(6).map(|v|v.parse::<u64>()).transpose()?.unwrap_or(150);println!("{}",media_ingestion::ingest(Path::new(&a[1]),Path::new(&a[5]),kind,frames,a[2].parse()?,a[3].clone(),&r)?);},
 "media-library" if a.len()==2=>{let v=commands::view(Path::new(&a[1]))?;println!("{}",serde_json::json!({"status":v.status,"assets":v.document.sequence.assets,"imports":media_ingestion::list(&v.document)?}));},
 "edit-init" if a.len()==3=>{println!("{}",serde_json::to_string_pretty(&commands::init(Path::new(&a[1]),Path::new(&a[2]))?)?);},
 "sequence-fcp7" if a.len()==3=>{println!("{}",timeline_interchange::export(Path::new(&a[1]),Path::new(&a[2]))?);},
 "sequence-fcpxml" if a.len()==3=>{println!("{}",timeline_interchange::export_fcpxml(Path::new(&a[1]),Path::new(&a[2]))?);},
 "fcpxml-inspect" if a.len()==2=>{let t=std::fs::read_to_string(&a[1])?;println!("{}",serde_json::to_string_pretty(&timeline_interchange::leer_fcpxml(&t)?)?);},
 "aaf-inventario" if a.len()==2=>{let d=std::fs::read(&a[1])?;println!("{}",serde_json::to_string_pretty(&timeline_interchange::inventario_aaf(&d)?)?);},
 "certificacion-formatos" if a.len()==1=>{println!("{}",serde_json::to_string_pretty(&certificacion_formatos::rutas_certificacion())?);},
 "sequence-scopes" if a.len()==4=>{println!("{}",timeline_scopes::read(Path::new(&a[1]),a[2].parse()?,Path::new(&a[3]),&r)?);},
 "timeline-track-source" if a.len()==4=>{println!("{}",timeline_tracking::source(Path::new(&a[1]),&a[2],Path::new(&a[3]),&r)?);},
 "timeline-track-request" if a.len()==6=>{println!("{}",timeline_tracking::request(Path::new(&a[1]),&a[2],a[3].parse()?,Path::new(&a[4]),Path::new(&a[5]),&r)?);},
 "timeline-track-alpha-request" if a.len()==6=>{println!("{}",timeline_tracking::request_alpha(Path::new(&a[1]),&a[2],a[3].parse()?,Path::new(&a[4]),Path::new(&a[5]),&r)?);},
 "timeline-projective-request" if a.len()==7=>{println!("{}",timeline_tracking::request_projective(Path::new(&a[1]),&a[2],&a[3],a[4].parse()?,Path::new(&a[5]),Path::new(&a[6]),&r)?);},
 "timeline-composition-request" if a.len()==9=>{println!("{}",timeline_tracking::request_composition(Path::new(&a[1]),Path::new(&a[2]),Path::new(&a[3]),Path::new(&a[4]),&a[5],&a[6],&a[7],Path::new(&a[8]),&r)?);},
 "timeline-depth-request" if a.len()==8=>{println!("{}",timeline_tracking::request_depth(Path::new(&a[1]),&a[2],a[3].parse()?,a[4].parse()?,Path::new(&a[5]),Path::new(&a[6]),Path::new(&a[7]),&r)?);},
 "sequence-plan" if a.len()==5=>{let v=timeline_plan::plan(Path::new(&a[1]),a[2].parse()?,a[3].parse()?)?;save_new(Path::new(&a[4]),&v)?;},
 "panel-catalogo" if a.len()==1=>{println!("{}",serde_json::to_string_pretty(&panel::catalogo())?);},
 "panel-op" if a.len()==2=>{let q=read_json(&a[1])?;let id=q["id"].as_str().ok_or("panel-op: id")?;let clase=q["clase"].as_str().ok_or("panel-op: clase")?;let op=match clase{"solid"=>panel::op_solido(id,&serde_json::from_value(q["payload"].clone())?)?,"motion_template"=>panel::op_plantilla(id,&serde_json::from_value(q["payload"].clone())?)?,"expression"=>panel::op_expresion(id,&serde_json::from_value(q["payload"].clone())?)?,"scene3d"=>panel3d::op_escena3d(id,&serde_json::from_value(q["payload"].clone())?)?,"motion_mapa"=>panel::op_mapa(id,&serde_json::from_value(q["payload"].clone())?)?,"motion_anuncio"=>panel::op_anuncio(id,&serde_json::from_value(q["payload"].clone())?)?,"composicion_html"=>panel::op_composicion_html(id,&serde_json::from_value(q["payload"].clone())?)?,"video_3d"=>panel::op_video_3d(id,&serde_json::from_value(q["payload"].clone())?)?,"morphing"=>morph_formas::op_morphing(id,&serde_json::from_value(q["payload"].clone())?,q["source_sha256"].as_str().map(str::to_string))?,"forma_rapida"=>morph_formas::op_forma(id,&serde_json::from_value(q["payload"].clone())?)?,"grafo_creativo"=>grafo_web3d::op_grafo(id,&serde_json::from_value(q["payload"].clone())?)?,"imagen_web"=>imagen_web::op_pieza(id,&serde_json::from_value(q["payload"].clone())?)?,"comp_espacial"=>comp_espacial::op_comp(id,&serde_json::from_value(q["payload"].clone())?)?,"splats"=>superficie_splats::op_splats(id,&serde_json::from_value(q["payload"].clone())?)?,"plugin_wasm"=>plugin_wasm_journal::op_plugin_wasm(id,&serde_json::from_value(q["payload"].clone())?)?,"entrega_nativa"=>primitivas::op_entrega_nativa(&serde_json::from_value(q["payload"].clone())?)?,"motor"=>panel_motor::op_motor(q["payload"]["solicitud"].as_str().ok_or("panel-op motor: payload.solicitud")?)?,"raw_frontera"=>raw_editor::op_registro_raw(id,&serde_json::from_value(q["payload"].clone())?)?,_=>return Err(format!("panel-op: clase desconocida {clase}").into())};println!("{}",serde_json::to_string_pretty(&op)?);},
 "panel-motor" if a.len()==2=>{let v=commands::view(Path::new(&a[1]))?;println!("{}",serde_json::to_string_pretty(&panel_motor::vista(&v.document)?)?);},
 "raw-inspeccionar" if a.len()==2=>{println!("{}",serde_json::to_string_pretty(&raw_editor::inspeccionar(Path::new(&a[1])))?);},
 "raw-op" if a.len()==3=>{let op=raw_editor::op_importar_raw(&a[1],Path::new(&a[2]))?;println!("{}",serde_json::to_string_pretty(&op)?);},
 "forma-catalogo" if a.len()==1=>{println!("{}",serde_json::to_string_pretty(&douno_linear_render::formas::CATALOGO_FORMAS.iter().map(|f|serde_json::json!({"nombre":f.nombre,"etiqueta":f.etiqueta,"descripcion":f.descripcion})).collect::<Vec<_>>())?);},
 "forma-importar" if a.len()==3||a.len()==6=>{let datos=std::fs::read(&a[1])?;let (objetos,inv)=interop::importar_forma(&a[1],&datos)?;if a.len()==3{println!("{}",serde_json::to_string_pretty(&serde_json::json!({"objetos":objetos.iter().map(|o|o.nombre.clone()).collect::<Vec<_>>(),"inventario":inv}))?);}else{let op=match a[1].to_lowercase().rsplit('.').next(){Some("blend")=>interop::op_importar_blend(&a[2],&datos,a[3].parse()?,a[4].parse()?,&a[5])?,Some("gltf")=>interop::op_importar_gltf(&a[2],std::str::from_utf8(&datos)?,30.,a[3].parse()?,a[4].parse()?,&a[5])?,Some("obj")=>interop::op_importar_obj(&a[2],std::str::from_utf8(&datos)?,None,a[3].parse()?,a[4].parse()?,&a[5])?,_=>return Err("forma-importar: OBJ, glTF o .blend".into())};println!("{}",serde_json::to_string_pretty(&op)?);}},
 "forma-plantilla" if a.len()==2=>{let plantilla:douno_linear_render::formas::PlantillaForma=serde_json::from_value(read_json(&a[1])?)?;println!("{}",plantilla.exportar()?);},
 "panel3d-obj" if a.len()==2=>{println!("{}",serde_json::to_string_pretty(&panel3d::cli_obj(Path::new(&a[1]))?)?);},
 "panel3d-render" if a.len()==6=>{let pieza:panel3d::PiezaEscena3d=serde_json::from_value(read_json(&a[1])?)?;println!("{}",serde_json::to_string_pretty(&panel3d::cli_render(&pieza,a[2].parse()?,a[3].parse()?,a[4].parse()?,Path::new(&a[5]))?)?);},
 "panel3d-gltf" if a.len()==3||a.len()==4=>{let pieza:panel3d::PiezaEscena3d=serde_json::from_value(read_json(&a[1])?)?;let fps=a.get(3).map(|v|v.parse()).transpose()?.unwrap_or(30.0);println!("{}",serde_json::to_string_pretty(&panel3d::exportar_pieza_gltf(&pieza,fps,Path::new(&a[2]))?)?);},
 "panel3d-seleccionar" if a.len()==7=>{let pieza:panel3d::PiezaEscena3d=serde_json::from_slice(&std::fs::read(&a[1])?)?;println!("{}",serde_json::to_string_pretty(&panel3d::viewport_seleccionar(&pieza,a[2].parse()?,a[3].parse()?,a[4].parse()?,a[5].parse()?,a[6].parse()?)?)?);},
 "panel3d-gizmo" if a.len()==4=>{let pieza:panel3d::PiezaEscena3d=serde_json::from_slice(&std::fs::read(&a[2])?)?;let arrastre:panel3d::ArrastreGizmo=serde_json::from_slice(&std::fs::read(&a[3])?)?;println!("{}",serde_json::to_string_pretty(&panel3d::op_gizmo(&a[1],&pieza,&arrastre)?)?);},
 "panel3d-textura" if a.len()==3=>{let (textura,notas)=interop::textura_desde_png(&a[2],&std::fs::read(&a[1])?)?;println!("{}",serde_json::to_string_pretty(&serde_json::json!({"textura":textura,"notas":notas}))?);},
 "primitivas-list" if a.len()==2=>{println!("{}",serde_json::to_string_pretty(&primitivas::list(Path::new(&a[1]))?)?);},
 "primitivas-preview" if a.len()==3=>{let op=read_op(&a[2])?;println!("{}",serde_json::to_string_pretty(&primitivas::preview(Path::new(&a[1]),&op)?)?);},
 "primitivas-commit" if a.len()==4=>{let op=read_op(&a[2])?;println!("{}",serde_json::to_string_pretty(&primitivas::commit(Path::new(&a[1]),op,&a[3])?)?);},
 "primitivas-aplicar-preview" if a.len()==3=>{let op=read_op(&a[2])?;println!("{}",serde_json::to_string_pretty(&primitivas::preview_aplicar(Path::new(&a[1]),&op)?)?);},
 "primitivas-aplicar-commit" if a.len()==4=>{let op=read_op(&a[2])?;println!("{}",serde_json::to_string_pretty(&primitivas::commit_aplicar(Path::new(&a[1]),op,&a[3])?)?);},
 "primitivas-limpieza-dialogo" if a.len()==1=>{println!("{}",serde_json::to_string_pretty(&primitivas::op_limpieza_dialogo()?)?);},
 "primitivas-estilo" if a.len()==3=>{println!("{}",serde_json::to_string_pretty(&primitivas::op_estilo(&read_json(&a[1])?,&read_json(&a[2])?)?)?);},
 "primitivas-corrientes" if a.len()==4=>{println!("{}",serde_json::to_string_pretty(&primitivas::op_corrientes(&read_json(&a[1])?,&read_json(&a[2])?,&a[3])?)?);},
 "primitivas-limpieza-preview" if a.len()==3||a.len()==4=>{
    let cleanup=if a.len()==4{serde_json::from_value(read_json(&a[3])?)?}else{audio_cleanup::Cleanup::dialogue()};
    let ruido=if a[2]=="-"{None}else{Some(Path::new(&a[2]))};
    println!("{}",serde_json::to_string_pretty(&primitivas::limpieza_preview(Path::new(&a[1]),ruido,&cleanup,&r)?)?);
 },
 "primitivas-limpieza-escribir" if a.len()==2&&(a[1]=="--help"||a[1]=="-h")=>{
    print!("{}",primitivas::AYUDA_LIMPIEZA_ESCRIBIR);
 },
 "primitivas-limpieza-escribir" if a.len()==4||a.len()==5=>{
    // Productor del audio limpio que corrientes-exportar exige: misma
    // cadena del preview, escrita a WAV nuevo. Abstención imprime el
    // JSON con motivos y sale con error: no se crea archivo.
    let cleanup=if a.len()==5{serde_json::from_value(read_json(&a[4])?)?}else{audio_cleanup::Cleanup::dialogue()};
    let ruido=if a[2]=="-"{None}else{Some(Path::new(&a[2]))};
    let salida=primitivas::limpieza_escribir(Path::new(&a[1]),ruido,Path::new(&a[3]),&cleanup,&r)?;
    if let Some(motivos)=salida["motivos_abstencion"].as_array(){
        for m in motivos{if let Some(m)=m.as_str(){eprintln!("abstención: {m}");}}
    }
    println!("{}",serde_json::to_string_pretty(&salida)?);
    if salida["escrito"]!=serde_json::json!(true){
        return Err("primitivas-limpieza-escribir: abstencion — no se escribió archivo (motivos en el JSON)".into());
    }
 },
 "primitivas-mascara-trackeada" if a.len()==3||a.len()==4=>{
    let semilla:primitivas::SemillaMascara=if a.len()==4{serde_json::from_value(read_json(&a[3])?)?}else{Default::default()};
    let op=primitivas::op_mascara_trackeada_desde_clip(Path::new(&a[1]),&a[2],&semilla,&r)?;
    if let commands::Edit::SetPrimitive{registro}=&op{for m in &registro.motivos{eprintln!("motivo: {m}");}}
    println!("{}",serde_json::to_string_pretty(&op)?);
 },
 "corrientes-flujo" if a.len()==2&&(a[1]=="--help"||a[1]=="-h")=>{
    print!("{}",primitivas::AYUDA_FLUJO);
 },
 "corrientes-flujo" if a.len()==5||a.len()==6=>{
    // Flujo guiado: propuesta + vista previa con motivos en una llamada.
    // No publica nada; el commit por digest es el paso explícito siguiente.
    let op_path=a.get(5).map(PathBuf::from);
    let mut salida=primitivas::flujo_guiado(Path::new(&a[1]),&read_json(&a[2])?,&read_json(&a[3])?,&a[4],op_path.as_deref())?;
    if let Some(p)=&op_path{
        let op:commands::Edit=serde_json::from_value(salida["op"].clone())?;
        save_new(p,&op)?;
        salida["op_path"]=serde_json::json!(p.display().to_string());
    }
    if let Some(motivos)=salida["motivos"].as_array(){
        for m in motivos{if let Some(m)=m.as_str(){eprintln!("motivo: {m}");}}
    }
    if salida["califica"]!=serde_json::json!(true){
        if let Some(motivos)=salida["motivos_abstencion"].as_array(){
            for m in motivos{if let Some(m)=m.as_str(){eprintln!("abstención: {m}");}}
        }
    }
    eprintln!("siguiente paso: {}",salida["siguiente_paso"].as_str().unwrap_or(""));
    println!("{}",serde_json::to_string_pretty(&salida)?);
 },
 "corrientes-exportar" if a.len()==2&&(a[1]=="--help"||a[1]=="-h")=>{
    print!("{}",entrega_cli::AYUDA_EXPORTAR);
 },
 "corrientes-exportar" if a.len()==2&&a[1]=="--presets"=>{
    println!("{}",serde_json::to_string_pretty(&entrega_cli::presets_json())?);
 },
 "corrientes-exportar" if a.len()==6||a.len()==7=>{
    // Paso 5 del flujo guiado: exportar con preset y QC desde la
    // superficie de producto. Abstención o QC fallido imprimen el JSON
    // con motivos y salen con error: no se crea archivo.
    let audio=if a[3]=="-"{None}else{Some(Path::new(&a[3]))};
    let subtitulos=if a[4]=="-"{None}else{Some(Path::new(&a[4]))};
    let opciones=if a.len()==7{read_json(&a[6])?}else{serde_json::json!({})};
    let salida=entrega_cli::exportar(Path::new(&a[1]),&a[2],audio,subtitulos,Path::new(&a[5]),&opciones)?;
    if let Some(motivos)=salida["motivos_abstencion"].as_array(){
        for m in motivos{if let Some(m)=m.as_str(){eprintln!("abstención: {m}");}}
    }
    if let Some(notas)=salida["notas"].as_array(){
        for n in notas{if let Some(n)=n.as_str(){eprintln!("nota: {n}");}}
    }
    if let Some(resumen)=salida["qc"]["resumen"].as_str(){eprint!("{resumen}");}
    println!("{}",serde_json::to_string_pretty(&salida)?);
    if salida["publicado"]!=serde_json::json!(true){
        return Err(format!("corrientes-exportar: {} — no se publicó archivo (motivos en el JSON)",salida["estado"].as_str().unwrap_or("sin publicar")).into());
    }
 },
 "corrientes-medir" if a.len()==2&&(a[1]=="--help"||a[1]=="-h")=>{
    print!("{}",corrientes_medir::AYUDA_MEDIR);
 },
 "entrega-propia" if a.len()==2&&(a[1]=="--help"||a[1]=="-h")=>{
    print!("{}",entrega_propia::AYUDA_ENTREGA_PROPIA);
 },
 "entrega-propia" if a.len()==2&&a[1]=="--presets"=>{
    println!("{}",serde_json::to_string_pretty(&entrega_propia::presets_json())?);
 },
 "entrega-propia" if a.len()==3||a.len()==4=>{
    // Entrega con el motor propio de principio a fin desde el
    // journal: preset del argumento o el journalado en el panel.
    // Abstención imprime el JSON con motivos y sale con error.
    let (preset,salida)=if a.len()==4{(Some(a[2].as_str()),Path::new(&a[3]))}else{(None,Path::new(&a[2]))};
    let salida_json=entrega_propia::entregar(Path::new(&a[1]),preset,salida)?;
    if let Some(motivos)=salida_json["motivos_abstencion"].as_array(){
        for m in motivos{if let Some(m)=m.as_str(){eprintln!("abstención: {m}");}}
    }
    println!("{}",serde_json::to_string_pretty(&salida_json)?);
    if salida_json["publicado"]!=serde_json::json!(true){
        return Err(format!("entrega-propia: {} — no se publicó archivo (motivos en el JSON)",salida_json["estado"].as_str().unwrap_or("sin publicar")).into());
    }
 },
 "corrientes-medir" if a.len()==4=>{
    // Productor de referencia/material: mide el vídeo con FFmpeg y
    // escribe el JSON que consumen primitivas-corrientes/corrientes-flujo.
    // Abstención: JSON con motivos, sin archivo y exit != 0.
    let salida=corrientes_medir::medir(Path::new(&a[1]),&a[2],Path::new(&a[3]))?;
    if let Some(motivos)=salida["motivos_abstencion"].as_array(){
        for m in motivos{if let Some(m)=m.as_str(){eprintln!("abstención: {m}");}}
    }
    if let Some(abstenciones)=salida["evidencia"]["abstenciones"].as_array(){
        for m in abstenciones{if let Some(m)=m.as_str(){eprintln!("nota: {m}");}}
    }
    println!("{}",serde_json::to_string_pretty(&salida)?);
    if salida["estado"]!=serde_json::json!("medido"){
        return Err("corrientes-medir: abstención — no se escribió archivo (motivos en el JSON)".into());
    }
 },
 "analisis-escenas" if a.len()==4=>{println!("{}",serde_json::to_string_pretty(&analisis_edicion::preview_escenas(Path::new(&a[1]),&a[2],&a[3])?)?);},
 "analisis-escenas-commit" if a.len()==5=>{println!("{}",serde_json::to_string_pretty(&analisis_edicion::commit_escenas(Path::new(&a[1]),&a[2],&a[3],&a[4])?)?);},
 "analisis-multicam" if a.len()>=3=>{let cams:Vec<&Path>=a[2..].iter().map(|x|Path::new(x)).collect();println!("{}",serde_json::to_string_pretty(&analisis_edicion::multicam(Path::new(&a[1]),&cams)?)?);},
 "analisis-proxy" if a.len()==9=>{let req=douno_edit_analysis::proxy_lod::ProxyRequest{source_width:a[1].parse()?,source_height:a[2].parse()?,frames:a[3].parse()?,disk_budget_bytes:a[4].parse::<u64>()?.saturating_mul(1024*1024),preview_max_side:a[5].parse()?,bytes_per_pixel:a[6].parse()?,decode_ms_per_megapixel:a[7].parse()?,target_frame_ms:a[8].parse()?};println!("{}",serde_json::to_string_pretty(&analisis_edicion::proxy(&req))?);},
 "edit-status" if a.len()==2=>{println!("{}",serde_json::to_string_pretty(&commands::status(Path::new(&a[1]))?)?);},
 "edit-preview" if a.len()==3=>{let request=commands::read_request(Path::new(&a[2]))?;println!("{}",serde_json::to_string_pretty(&commands::preview(Path::new(&a[1]),&request)?)?);},
 "edit-commit" if a.len()==3=>{let request=commands::read_request(Path::new(&a[2]))?;println!("{}",serde_json::to_string_pretty(&commands::commit(Path::new(&a[1]),request)?)?);},
 "edit-snapshot" if a.len()==3=>{println!("{}",serde_json::to_string_pretty(&commands::snapshot(Path::new(&a[1]),Path::new(&a[2]))?)?);},
 "migrate" if a.len()==3=>{let d=migration::migrate(Path::new(&a[1]),Path::new(&a[2]))?;println!("{} frames, {} samples. {:?}",d.sequence.frames,d.sequence.samples,d.warnings);},
 "restore" if a.len()==3=>migration::restore(Path::new(&a[1]),Path::new(&a[2]))?,
 "gui"=>{#[cfg(feature="desktop")]{desktop::run(a.iter().skip(1).map(PathBuf::from).collect())?;}#[cfg(not(feature="desktop"))]{return Err("Build with --features desktop".into());}},
 "plan" if a.len()>=6=>{let p=plan(&r,&a[5..].iter().map(PathBuf::from).collect::<Vec<_>>(),if a[2]=="-"{""}else{&a[2]},&a[3],&a[4],false)?;save_new(Path::new(&a[1]),&p)?;},
 "render" if a.len()==5=>{let p=load(Path::new(&a[1]))?;if Path::new(&a[4]).exists(){return Err("Report exists".into())}let rep=render(&p,Path::new(&a[2]),Path::new(&a[3]),&r,2048)?;save_new(Path::new(&a[4]),&rep)?;println!("{}",serde_json::to_string_pretty(&rep)?);},
 "publish" if a.len()==5=>{let p=load(Path::new(&a[1]))?;let rep:Report=serde_json::from_reader(BufReader::new(File::open(&a[3])?))?;println!("{}",publish_review(&p,Path::new(&a[2]),&rep,Path::new(&a[4]))?);},
 "batch" if a.len()==3=>{let (count,v)=automation::execute(Path::new(&a[1]),Path::new(&a[2]),&r)?;println!("{}",serde_json::to_string_pretty(&v)?);if v.len()!=count||v.iter().any(|x|x["status"]!="ok"){return Err("Some jobs incomplete or failed; successful receipts retained".into())}},
 "proof" if a.len()==6=>{let p=load(Path::new(&a[1]))?;println!("{}",connector::proof(&p,a[2].parse()?,a[3].parse()?,a[4].parse()?,Path::new(&a[5]))?);},
 "adaptive" if a.len()==4=>{let p=load(Path::new(&a[1]))?;let q=connector::adaptive_project(&p,Path::new(&a[2]),a[3].parse()?,&r)?;println!("{} shots; see production.studio.json",q.shots.len());},
 "transport-seek-check" if a.len()==3=>{let report=douno_linear_render::seek_transport::audit_seek(Path::new(&a[1]),a[2].parse()?)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "transport-concurrent" if a.len()==3=>{let report=douno_linear_render::transport_bench::compare(a[1].parse()?,a[2].parse()?)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "sequence-audition-loudness" if a.len()==8=>{let mix=sequence_audio::read_mix(Path::new(&a[7]))?;let rep=audio_intelligence::audition_sequence_loudness(Path::new(&a[1]),Path::new(&a[2]),Path::new(&a[3]),Path::new(&a[4]),a[5].parse()?,a[6].parse()?,&mix,&r)?;println!("{}",serde_json::to_string_pretty(&rep)?);},
 "sequence-audition" if a.len()==8=>{let mix=sequence_audio::read_mix(Path::new(&a[7]))?;let rep=audio_intelligence::audition_sequence(Path::new(&a[1]),Path::new(&a[2]),Path::new(&a[3]),Path::new(&a[4]),a[5].parse()?,a[6].parse()?,&mix,&r)?;println!("{}",serde_json::to_string_pretty(&rep)?);},
 "rhythm-direct" if a.len()==7||a.len()==8=>{
    let file=File::open(&a[5])?;
    if file.metadata()?.len()>1048576{return Err("Director request too large".into())}
    let request:rhythm::director::Request=serde_json::from_reader(BufReader::new(file))?;
    let mix=if let Some(p)=a.get(7){sequence_audio::read_mix(Path::new(p))?}else{sequence_audio::Mix::default()};
    let report=rhythm::director::review(Path::new(&a[1]),Path::new(&a[2]),a[3].parse()?,a[4].parse()?,&mix,&request,&r)?;
    save_new(Path::new(&a[6]),&report)?;
    println!("{}",serde_json::json!({"revision":report.rhythm.revision,"sections":report.sections.len(),"segments":report.montage.len(),"motion_cues":report.motion.len(),"review_required":true}));
 },
 "rhythm-place-preview" | "rhythm-place-commit" if a.len()==8||a.len()==9=>{
    let director_file=File::open(&a[5])?;
    let selection_file=File::open(&a[6])?;
    if director_file.metadata()?.len()>1048576||selection_file.metadata()?.len()>16384{return Err("Placement input exceeds budget".into())}
    let request:rhythm::director::Request=serde_json::from_reader(BufReader::new(director_file))?;
    let selection:rhythm::director::PlacementSelection=serde_json::from_reader(BufReader::new(selection_file))?;
    let mix=if let Some(p)=a.get(8){sequence_audio::read_mix(Path::new(p))?}else{sequence_audio::Mix::default()};
    let j=Path::new(&a[1]);let cache=Path::new(&a[2]);
    let start=a[3].parse()?;let end=a[4].parse()?;
    if cmd=="rhythm-place-preview"{
        let preview=rhythm::director::placement_preview(j,cache,start,end,&mix,&request,&selection,&r)?;
        save_new(Path::new(&a[7]),&preview)?;
        println!("{}",serde_json::json!({"approval_sha256":preview.approval_sha256,"review_required":true,"revision":preview.request.expected_revision}));
    }else{
        let receipt=rhythm::director::placement_commit(j,cache,start,end,&mix,&request,&selection,&a[7],&r)?;
        println!("{}",serde_json::to_string_pretty(&receipt)?);
    }
 },
 "rhythm-review" if a.len()==7||a.len()==8=>{
    let guards=File::open(&a[5])?;
    if guards.metadata()?.len()>262144{return Err("Protected intervals file too large".into())}
    let protected:Vec<[u64;2]>=serde_json::from_reader(BufReader::new(guards))?;
    let mix=if let Some(p)=a.get(7){sequence_audio::read_mix(Path::new(p))?}else{sequence_audio::Mix::default()};
    let report=rhythm::adaptive::review(Path::new(&a[1]),Path::new(&a[2]),a[3].parse()?,a[4].parse()?,&mix,&protected,rhythm::adaptive::Options::default(),&r)?;
    save_new(Path::new(&a[6]),&report)?;
    println!("{}",serde_json::json!({"revision":report.revision,"events":report.analysis.events.len(),"cuts":report.analysis.cuts.len(),"review_required":true,"truncated":report.analysis.truncated}));
 },
 "sequence-analyze" if a.len()==7||a.len()==8=>{let voice=match a[6].as_str(){"voice"=>true,"mix"=>false,_=>return Err("Analysis intent must be voice or mix".into())};let mix=if let Some(p)=a.get(7){sequence_audio::read_mix(Path::new(p))?}else{sequence_audio::Mix::default()};let rep=audio_intelligence::recommend_sequence(Path::new(&a[1]),Path::new(&a[2]),Path::new(&a[3]),a[4].parse()?,a[5].parse()?,&mix,voice,&r)?;println!("{}",serde_json::to_string_pretty(&rep)?);},
 "sequence-wav" if a.len()==7||a.len()==8=>{let mix=if let Some(p)=a.get(7){sequence_audio::read_mix(Path::new(p))?}else{sequence_audio::Mix::default()};println!("{}",sequence_audio::render_wav(Path::new(&a[1]),Path::new(&a[2]),Path::new(&a[3]),a[5].parse()?,a[6].parse()?,&mix,&r,2048,Path::new(&a[4]),256)?);},
 "sequence-match" if a.len()==5||a.len()==6=>{
    let mut mix=if let Some(p)=a.get(5){sequence_audio::read_mix(Path::new(p))?}else{sequence_audio::Mix::default()};
    let m=sequence_audio::match_loudness(Path::new(&a[1]),Path::new(&a[2]),&mix,a[4].parse()?,&r)?;
    mix.dsp.output_trim_db=m.trim_db;
    mix.expected_revision=Some(m.revision);
    mix.expected_document_sha256=Some(m.digest.clone());
    douno_studio::save_new(Path::new(&a[3]),&mix)?;
    println!("{}",serde_json::to_string_pretty(&m)?);
 },
 "sequence-render-mixed" if a.len()==5||a.len()==6=>{let mix=if let Some(p)=a.get(5){sequence_audio::read_mix(Path::new(p))?}else{mezcla_cues::mezcla(&commands::view(Path::new(&a[1]))?.document)?.unwrap_or_default()};println!("{}",sequence::render_mixed(Path::new(&a[1]),Path::new(&a[2]),Path::new(&a[3]),&r,2048,&mix,Path::new(&a[4]),256)?);},
 "sequence-audio-cached" if a.len()==7||a.len()==8=>{let options=if let Some(p)=a.get(7){sequence_audio::read_mix(Path::new(p))?}else{sequence_audio::Mix::default()};let report=sequence_audio::render_cached(Path::new(&a[1]),Path::new(&a[2]),Path::new(&a[3]),a[5].parse()?,a[6].parse()?,&options,&r,2048,Path::new(&a[4]),256)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "sequence-audio" if a.len()==6||a.len()==7=>{let options=if let Some(p)=a.get(6){sequence_audio::read_mix(Path::new(p))?}else{sequence_audio::Mix::default()};let report=sequence_audio::render(Path::new(&a[1]),Path::new(&a[2]),Path::new(&a[3]),a[4].parse()?,a[5].parse()?,&options,&r,2048)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "audio-separate-semantic" if a.len()==9=>{println!("{}",audio_separation::semantic_profile(Path::new(&a[1]),&a[2],Path::new(&a[3]),&a[4],Path::new(&a[5]),&a[6],Path::new(&a[7]),&a[8],&r)?);},
 "audio-separate-semantic" if a.len()==8=>{println!("{}",audio_separation::semantic(Path::new(&a[1]),&a[2],Path::new(&a[3]),&a[4],Path::new(&a[5]),&a[6],Path::new(&a[7]),&r)?);},
 "audio-separate" if a.len()==4=>{println!("{}",audio_separation::run(Path::new(&a[1]),&a[2],Path::new(&a[3]),&r)?);},
 "dialogue-neural" if a.len()==8=>{println!("{}",dialogue_restore::deepfilter(Path::new(&a[1]),&a[2],Path::new(&a[3]),&a[4],Path::new(&a[5]),&a[6],Path::new(&a[7]),&r)?);},
 "dialogue-acoustic" if a.len()==5=>{println!("{}",dialogue_restore::acoustic(Path::new(&a[1]),&a[2],Path::new(&a[3]),Path::new(&a[4]),&r)?);},
 "dialogue-reference" if a.len()==7=>{println!("{}",dialogue_restore::reference(Path::new(&a[1]),&a[2],Path::new(&a[3]),&a[4],Path::new(&a[5]),Path::new(&a[6]),&r)?);},
 "dialogue-restore" if a.len()==7=>{println!("{}",dialogue_restore::run(Path::new(&a[1]),&a[2],Path::new(&a[3]),&a[4],Path::new(&a[5]),Path::new(&a[6]),&r)?);},
 "nodal-journal-spatial" if a.len()==4=>{println!("{}",nodal_runtime::journal_spatial(Path::new(&a[1]),Path::new(&a[2]),Path::new(&a[3]),&r)?);},
 "nodal-gui" if a.len()==3||a.len()==4=>{#[cfg(feature="desktop")]{desktop_nodal::run(PathBuf::from(&a[1]),a[2].parse()?,a.get(3).map(|s|s.parse::<u32>()).transpose()?.unwrap_or(960))?;}#[cfg(not(feature="desktop"))]{return Err("Build with --features desktop".into());}},
 "nodal-benchmark" if a.len()==3=>{let provider=match a[2].as_str(){"cpu"=>douno_linear_render::tiles::Provider::Cpu,"gpu"=>douno_linear_render::tiles::Provider::Gpu,_=>return Err("cpu or gpu required".into())};println!("{}",nodal_runtime::benchmark(Path::new(&a[1]),&r,provider)?);},
 "typography-shape" if a.len()==3||a.len()==4=>{if a.len()==4{if std::fs::metadata(&a[3])?.len()>65536{return Err("Typography style budget".into())}let style:typography::kinetic::Style=serde_json::from_reader(BufReader::new(File::open(&a[3])?))?;println!("{}",typography::inspect_styled(Path::new(&a[1]),&a[2],&[],&style)?);}else{println!("{}",typography::inspect(Path::new(&a[1]),&a[2],&[])?);}},
 "nodal-auto-spatial" if a.len()==3=>{println!("{}",nodal_runtime::auto_spatial(Path::new(&a[1]),Path::new(&a[2]),&r)?);},
 "nodal-reconstruct" if a.len()==3=>{println!("{}",nodal_runtime::reconstruct(Path::new(&a[1]),Path::new(&a[2]),&r,false)?);},
 "nodal-refine-camera" if a.len()==3=>{println!("{}",nodal_runtime::refine_camera(Path::new(&a[1]),Path::new(&a[2]),&r)?);},
 "nodal-camera" if a.len()==3=>{println!("{}",nodal_runtime::reconstruct(Path::new(&a[1]),Path::new(&a[2]),&r,true)?);},
 "nodal-plan" if a.len()==2=>{println!("{}",nodal_runtime::plan(Path::new(&a[1]))?);},
 "nodal-batch" if a.len()==3=>{println!("{}",nodal_runtime::batch(Path::new(&a[1]),Path::new(&a[2]),&r)?);},
 "nodal-render" if a.len()==3=>{println!("{}",nodal_runtime::run(Path::new(&a[1]),Path::new(&a[2]),&r)?);},
 "audio-graph-cached" if a.len()==6=>{let report=audio_graph::render_cached(Path::new(&a[1]),Path::new(&a[2]),a[4].parse()?,a[5].parse()?,&r,Path::new(&a[3]),256)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "audio-graph" if a.len()==5=>{let report=audio_graph::render(Path::new(&a[1]),Path::new(&a[2]),a[3].parse()?,a[4].parse()?,&r)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "transport-bench" if a.len()==3=>{let report=douno_linear_render::seek_transport::benchmark(a[1].parse()?,a[2].parse()?)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "transport-check" if a.len()==3=>{let report=douno_linear_render::spsc_pcm::audit_file(Path::new(&a[1]),a[2].parse()?)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "premix" if a.len()==4||a.len()==5=>{let p=load(Path::new(&a[1]))?;let grafo=if let Some(g)=a.get(4){serde_json::from_reader(BufReader::new(File::open(g)?))?}else{audio_graph::GrafoConfig::default()};let (frames,informe)=audio_mix::premix_con_grafo(&p,Path::new(&a[2]),Path::new(&a[3]),&r,2048,&grafo)?;println!("{}",serde_json::json!({"pcm_frames":frames,"mezcla":informe}));},
 "hdr-conform" if a.len()==4=>{let cfg:douno_linear_render::hdr_delivery::Settings=serde_json::from_reader(BufReader::new(File::open(&a[2])?))?;println!("{}",douno_linear_render::hdr_delivery::conform(Path::new(&a[1]),Path::new(&a[3]),&cfg)?);},
 "check" if a.len()==2=>{let p=load(Path::new(&a[1]))?;println!("{} frames; SHA256 {}",validate(&p)?,fingerprint(&p)?);},
 _=>return Err(usage.into())}Ok(())}
