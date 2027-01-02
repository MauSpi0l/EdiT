//! PTS-driven reference runtime: video frames streamed with bounded application-owned buffers.
pub mod certificacion_gpu;
pub mod compositor;
pub mod pipeline_color;
pub mod capas_secuencia;
pub mod layer_fx;
pub mod dissolve;
pub mod morphing;
pub mod formas;
mod mosh;
pub mod clip_fx;
mod bridge;
mod flow_bridge;
pub use flow_bridge::MotionGrid;
pub mod scene_program;
pub mod malla_edicion;
pub mod auto_color;
pub mod creative_color;
pub mod look_file;
pub mod spatial_color;
pub mod color_calibration;
pub mod color_intelligence;
pub mod color_constraints;
pub mod interactive_color;
pub mod competitive_color;
pub mod camera_raster;
pub mod vfx;
pub mod keying;
pub mod mask_fx;
pub mod tracked_mask;
pub mod title_keyframes;
pub mod stabilize;
pub mod time_fx;
pub mod matte;
pub mod raster_mask;
pub mod graphic_matte;
pub mod spatial_title;
pub mod scene3d;
pub mod espacial_fase4;
pub mod video3d;
pub mod retime;
pub mod adaptive_master;
pub mod framing;
pub mod proof;
pub mod hdr_delivery;
pub mod hdr_pipeline;
pub mod native_transport;
pub mod audio_queue;
pub mod transport_control;
pub mod spsc_pcm;
pub mod seek_transport;
pub mod transport_bench;
pub mod graph;
pub mod enhance;
pub mod tracking;
pub mod object_tracking;
pub mod multi_tracking;
pub mod detector_native;
pub mod temporal_motion;
pub mod surface_tracking;
pub mod mot_metrics;
pub mod tracking_sandwich;
pub mod tracking_spatial;
pub mod spatial_depth;
pub mod spatial_geometry;
pub mod projective_placement;
pub mod tracking_masks;
pub mod surface_deform;
pub mod tracking_adaptive_masks;
pub mod mask_metrics;
pub mod assignment_dual;
pub mod filmcraft_geom;
/// Single source: the color engine lives in `douno-color` (`craft_full`);
/// this alias keeps the historical `filmcraft_color` path working.
pub use douno_color::craft_full as filmcraft_color;
pub mod filmcraft_scopes;
pub mod filmcraft_keyframe;
pub mod surface_sequence;
pub mod mastering;
pub mod hdr;
pub mod interactive;
pub mod looks;
pub mod pro_color;
pub mod tiles;
pub mod proxy;
pub mod gpu;
mod frame_cache;
mod source;
/// Exact rational A/V origin check shared with audio-only sequence preparation.
pub fn audio_origin_matches(index:&douno_media_io::vfr::Index,audio:&serde_json::Value)->bool{source::audio_origin_matches(index,audio)}
pub mod transport;
pub mod scrub;
use compositor::{Canvas,Image,Style,Layer};
use source::{Source,Decoder};
use douno_core::*;
use douno_color::{Transfer,advanced::Lut3d};
use std::{collections::{BTreeMap,BTreeSet},path::Path,time::Instant};
#[derive(Clone,Debug,serde::Serialize)]pub struct Report{pub width:u32,pub height:u32,pub frames:u64,pub elapsed_ms:u128,pub owned_buffer_budget:u64,pub estimated_peak_bytes:u64,pub decoder_opens:u64,pub provider:&'static str,pub depth:u8,pub audio:&'static str,pub preview_cache_hits:u64,pub preview_cache_misses:u64,pub preview_cache_bytes:usize,pub preview_cache_evictions:u64,pub tile_size:Option<usize>,pub gpu_dispatches:u64,pub gpu_fallbacks:u64,pub compressed_proxy_reads:u64,pub hardware_decoded_layers:u64,pub hardware_admission:Vec<douno_media_io::gpu_decode::Admission>,pub color_authority:Vec<source::ColorReceipt>}
pub fn end(p:&Project)->Result<u64>{p.tracks.iter().flat_map(|t|&t.clips).map(|c|c.start_frame+c.frames).max().ok_or_else(||"empty timeline".into())}
/// Application-owned memory estimate; OS/codec working memory is separate.
pub fn dimensions(p:&Project,max_side:Option<u32>)->(u32,u32){if let Some(m)=max_side{let a=p.profile.width.max(p.profile.height);let m=m.min(a).max(2);(((p.profile.width as u64*m as u64/a as u64)as u32&!1).max(2),((p.profile.height as u64*m as u64/a as u64)as u32&!1).max(2))}else{(p.profile.width,p.profile.height)}}
pub fn budget_default()->u64{let available=douno_performance::available_mib().unwrap_or(1024);(available/3).clamp(64,2048)*1024*1024}
mod craft_timeline;
#[derive(Clone,Copy,Debug,Default,serde::Serialize)]pub struct GraphicsStats{pub updates:u64,pub background_builds:u64,pub background_hits:u64,pub dirty_pixels:u64,pub full_pixels:u64,pub dirty_tiles:u64,pub reused_tiles:u64,pub display_encoded_pixels:u64,pub display_reused_pixels:u64}
struct GraphicResident{
 /// Pre-graphics background as linear RGB. Alpha is not stored: the canvas
 /// is cleared opaque and every pre-graphics stage preserves alpha, so a
 /// snapshot is only taken when every alpha is exactly 1 (otherwise
 /// residency is skipped for that frame, never approximated).
 background:Vec<[f32;3]>,frame:Option<u64>,keys:Vec<[u8;32]>,scratch:Canvas,display:Option<Vec<u8>>}
const GRAPHIC_TILE:usize=64;
/// Scene/spatial transient for an engine: tiled engines bound both by their
/// render tile; the full-frame engine runs the scene program on the whole
/// canvas but composites graphics in GRAPHIC_TILE tiles.
fn scene_extra(w:usize,h:usize,tile:Option<usize>,style:&Style)->u64{
 match tile{Some(t)=>tiles::scene_extra(w,h,t,t,style),None=>tiles::scene_extra(w,h,w.max(h),GRAPHIC_TILE,style)}
}
/// Owned full-frame buffers of the non-tiled engine, bytes: canvas 16 B/px
/// plus packed output 6 B/px (rgb48, or display cache 3 + rgb8 out 3, which
/// never coexist with rgb48: see frame_bytes_inner), plus the 16 B/px canvas
/// scratch only when blur/sharpen/spatial-grade will allocate it, plus the
/// scene/spatial transient. Before this accounting every 4K frame was
/// charged 38 B/px + a full-frame spatial transient (48 B/px) even when no
/// scratch or spatial buffer of that size ever existed.
fn full_frame_bytes(w:usize,h:usize,style:&Style)->u64{
 let n=w as u64*h as u64;
 // Etapas finales de cuadro completo: estado temporal + entrada/
 // salida del pipeline (36 B/px), bytes RGB8 del plugin y render
 // de splats acotado a 512². Se cobra, no se esconde.
 let etapas=if style.pipeline_color.is_some(){n*36}else{0}
  +if style.plugins_wasm.is_empty(){0}else{n*3+4*1024*1024}
  +if style.capas_splats.is_empty(){0}else{512*512*16};
 n*(22+if style.needs_scratch(){16}else{0})+scene_extra(w,h,None,style)+etapas
}
/// Resident graphics extra: RGB background 12 B/px, one ROI tile canvas
/// 16 B/px, per-tile keys and bookkeeping. The display cache is not extra:
/// it replaces half of the 6 B/px output charge above.
fn resident_extra(w:usize,h:usize)->u64{
 let n=w as u64*h as u64;
 let tiles=(w as u64).div_ceil(GRAPHIC_TILE as u64)*(h as u64).div_ceil(GRAPHIC_TILE as u64);
 n*12+GRAPHIC_TILE as u64*GRAPHIC_TILE as u64*16+tiles*320
}
pub struct Engine<'a>{has_fx:bool,pair:bridge::Workspace,graphic_resident:Option<GraphicResident>,graphic_stats:GraphicsStats,graphic_extra:u64,hardware_admission:Vec<douno_media_io::gpu_decode::Admission>,hardware_layers:u64,hardware_in_frame:bool,craft:Option<craft_timeline::Pool>,craft_frames:u64,p:&'a Project,style:Style,sources:BTreeMap<String,Source>,decoders:BTreeMap<u64,Decoder>,canvas:Option<Canvas>,backend:gpu::Backend,tile_size:Option<usize>,proxy_side:Option<u32>,proxies:BTreeMap<u64,proxy::Reader>,proxy_reads:u64,bt:Vec<f32>,srgb:Vec<f32>,hdr:Option<hdr_delivery::Settings>,hdr_sdr:Vec<f32>,hdr_pq:Vec<f32>,hdr_hlg:Vec<f32>,hdr_workspace:Option<tiles::HdrWorkspace>,lut:Option<Lut3d>,default_layer:Layer,tracks:Vec<Vec<&'a Clip>>,cache:frame_cache::Cache,cache_frame:Vec<u8>,pub opens:u64,pub budget:u64,pub peak:u64,pub width:u32,pub height:u32,pub end:u64,estado_pipeline:douno_color::reduccion_ruido::EstadoTemporal,validacion_pipeline:Option<pipeline_color::ValidacionPipeline>,ultimo_informe_pipeline:Option<pipeline_color::InformePipeline>,ultimo_cuadro_pipeline:Option<u64>,pub cuadros_pipeline:u64,plugins_compilados:Vec<douno_estabilidad::wasm_plugin::PluginWasm>,ultimos_informes_wasm:Vec<capas_secuencia::InformeCapaWasm>,ultimos_informes_splats:Vec<capas_secuencia::InformeCapaSplats>,ultimos_informes_espaciales:Vec<espacial_fase4::InformeEspacial>,pub cuadros_capas:u64}
impl<'a> Engine<'a>{
 pub fn new(p:&'a Project,style:&Style,preview:Option<u32>,budget:u64,assume:bool)->Result<Self>{Self::new_mode(p,style,preview,budget,assume,false,None)}
 pub fn new_tiled(p:&'a Project,style:&Style,preview:Option<u32>,budget:u64,assume:bool)->Result<Self>{Self::new_mode(p,style,preview,budget,assume,true,None)}
 pub fn new_hdr(p:&'a Project,style:&Style,budget:u64,cfg:&hdr_delivery::Settings)->Result<Self>{hdr_pipeline::check_style(cfg,style)?;Self::new_mode(p,style,None,budget,false,true,Some(cfg.clone()))}
 /// Full-resolution HDR monitor enables existing indexed keyframe seeking
 /// without changing source geometry, transfer or export behavior.
 pub fn new_hdr_monitor(p:&'a Project,style:&Style,budget:u64,cfg:&hdr_delivery::Settings)->Result<Self>{
  let mut engine=Self::new_hdr(p,style,budget,cfg)?;
  for source in engine.sources.values_mut(){source.allow_seek=true;}
  Ok(engine)
 }
 fn new_mode(p:&'a Project,style:&Style,preview:Option<u32>,budget:u64,assume:bool,tiled:bool,hdr:Option<hdr_delivery::Settings>)->Result<Self>{if hdr.is_some()&&style.needs_full_frame(){return Err("pipeline de color/plugin WASM/splats por cuadro son etapas finales SDR; la entrega HDR PQ no las aplica ni las descarta en silencio: entrega SDR o retira la etapa".into())}let tiled=(tiled||style.render.provider==tiles::Provider::Gpu)&&!style.needs_full_frame();douno_timeline::validate_native(p)?;style.validate()?;if style.layers.values().any(|l|l.color_program.as_ref().is_some_and(|v|v.is_hdr()!=hdr.is_some())){return Err("Grade domain differs from compositor working space".into())}if style.retime.keys().any(|id|!p.tracks.iter().filter(|t|t.kind==TrackKind::Video).flat_map(|t|&t.clips).any(|c|c.id==*id)){return Err("retime references missing video clip".into())}let end=end(p)?;if preview.is_none()&&style.render.proxy_dir.is_some(){eprintln!("final export uses originals; compressed proxies are preview-only");}let(width,height)=dimensions(p,preview);let mut effective=style.clone();if preview.is_some(){let scale=width as f32/p.profile.width as f32;effective.blur*=scale;effective.spatial.radius=((effective.spatial.radius as f32*scale).round()as usize).max(1);}let style=&effective;if hdr.is_none()&&style.scene_program.as_ref().is_some_and(|p|!p.camera_sources.is_empty()||!p.raw_sources.is_empty()){return Err("Camera Log sources require HDR compositor".into())}let mut sources=BTreeMap::new();let mut tracks=vec![];let mut decoder_sum=0u64;let mut index_bytes=0u64;
  for t in p.tracks.iter().filter(|t|t.kind==TrackKind::Video){let mut track_max=0u64;let mut track_index=0u64;let mut clips:Vec<_>=t.clips.iter().collect();clips.sort_by_key(|c|c.start_frame);for c in &clips{if !sources.contains_key(&c.asset_id){let a=p.assets.iter().find(|a|a.id==c.asset_id).ok_or("missing asset")?;let camera=style.scene_program.as_ref().and_then(|p|p.camera_sources.get(&a.id)).copied();let raw=style.scene_program.as_ref().and_then(|p|p.raw_sources.get(&a.id));let s=Source::inspect_mode_camera(a,assume,preview,hdr.is_some(),camera,raw)?;if let Some(c)=&s.camera_log{index_bytes=index_bytes.checked_add((c.table.len()*4)as u64).ok_or("camera table budget overflow")?;}index_bytes=index_bytes.checked_add(s.index.pts.len()as u64*8).ok_or("index budget overflow")?;sources.insert(c.asset_id.clone(),s);}let s=&sources[&c.asset_id];track_max=track_max.max(s.working_bytes());track_index=track_index.max(s.index.pts.len()as u64*240);if let Some(r)=style.retime.get(&c.id){if c.locked{return Err("retime on locked clip".into())}if r.keys.last().unwrap().frame>=c.frames{return Err("retime key outside clip".into())}let(lo,hi)=r.bounds(c.frames-1);for v in [lo,hi]{let at=c.source_start as f64+v*SR as f64*p.profile.fps.den as f64/p.profile.fps.num as f64;if !at.is_finite()||at<0.||at>=u64::MAX as f64{return Err("retime exceeds source".into())}s.ordinal(at.floor()as u64)?;}}else{s.ordinal(crate::retime::sample(&p.profile,c,None,c.frames-1)?)?;}}decoder_sum=decoder_sum.checked_add(if preview.is_some()&&style.render.proxy_dir.is_some(){track_max*3+track_index}else{track_max}).ok_or("decode budget overflow")?;tracks.push(clips);}
  if style.scene_program.as_ref().is_some_and(|p|p.camera_sources.keys().chain(p.raw_sources.keys()).any(|id|!sources.contains_key(id))){return Err("Camera interpretation references missing source".into())}let lut_budget=if let Some(l)=&style.lut_cube{let n=std::fs::metadata(l)?.len();if n>32*1024*1024{return Err("LUT file too large".into())}n*2+4*1024*1024}else{0};let mut extra=0;
  if !style.bridges.is_empty(){
    if hdr.is_some()||style.bridges.len()>256{return Err("Cut transitions require SDR composition and at most 256 cuts".into())}
    for b in &style.bridges{
      if !b.spec.valid()||!tracks.iter().any(|t|t.windows(2).any(|q|q[0].id==b.a&&q[1].id==b.b&&q[0].start_frame+q[0].frames==q[1].start_frame&&q[1].start_frame.checked_sub(b.spec.handles().1)==Some(b.start)&&b.start>=q[0].start_frame&&b.spec.handles().0<=q[1].frames)){return Err("Invalid cut binding".into())}
    }
    extra=decoder_sum+width as u64*height as u64*if tiled{82}else{50};
  }
  let has_fx=style.layers.values().any(|l|l.stack.iter().any(|f|f.active()));
  if style.layers.values().any(|l|l.stack.first().is_some_and(|f|f.active()&&f.kind==clip_fx::Kind::Mosh)){extra+=width as u64*height as u64*80;}
  if has_fx {
    if hdr.is_some(){return Err("Clip filters require SDR composition".into())}
    extra+=width as u64*height as u64*if !style.bridges.is_empty(){32}else if tiled{80}else{48};
  }
  let fixed=extra+decoder_sum+index_bytes+8*1024*1024+lut_budget+if hdr.is_some(){width as u64*height as u64*6}else{0};let provider=if tiled{style.render.provider}else{tiles::Provider::Cpu};let mut tile=style.render.tile_size;
  if tiled{while tile>32&&fixed+tiles::bytes(width as usize,height as usize,tile,tiles::halo(style),provider,style.needs_scratch())+scene_extra(width as usize,height as usize,Some(tile),style)>budget{tile=(tile/2).max(32);}}
  let base=fixed+if tiled{tiles::bytes(width as usize,height as usize,tile,tiles::halo(style),provider,style.needs_scratch())+scene_extra(width as usize,height as usize,Some(tile),style)}else{full_frame_bytes(width as usize,height as usize,style)};let max_source=sources.values().map(|s|s.bytes()as u64).max().unwrap_or(0);let reserve=max_source.saturating_mul(4);let cache_budget=if !tiled&&preview.is_some()&&style.render.proxy_dir.is_none()&&budget.saturating_sub(base)>reserve{(budget-base-reserve).min(douno_performance::detect().cache_mib*1048576)}else{0};let peak=base+if cache_budget>0{reserve+cache_budget}else{0};if peak>budget{return Err(format!("estimated application-owned buffers require {} MiB; budget {} MiB; final quality never reduced",peak.div_ceil(1048576),budget/1048576).into())}
  let cap=(tile+2*tiles::halo(style)).min(width as usize)*(tile+2*tiles::halo(style)).min(height as usize);let backend=gpu::Backend::new(provider,cap)?;
  let lut=if let Some(l)=&style.lut_cube{if std::fs::metadata(l)?.len()>32*1024*1024{return Err("LUT file too large".into())}Some(Lut3d::parse(&std::fs::read_to_string(l)?)?)}else{None};
  let hdr_workspace=if hdr.is_some(){Some(tiles::HdrWorkspace::new(width as usize,height as usize,tile+2*tiles::halo(style),backend.enabled())?)}else{None};
  let(hdr_sdr,hdr_pq)=hdr.as_ref().map(hdr_pipeline::tables).unwrap_or_default();let hdr_hlg=if sources.values().any(|s|s.hdr_signal==Some(hdr_pipeline::Signal::Hlg2020)){hdr_pipeline::hlg_table()}else{vec![]};
  let mut stored=style.clone();if let Some(cfg)=&hdr{for clips in &tracks{for clip in clips{if let Some(camera)=&sources[&clip.asset_id].camera_log{let scale=(cfg.white_nits/10000.)as f32;stored.layers.entry(clip.id).or_default().camera_matrix=Some(camera.matrix.map(|r|r.map(|v|v*scale)));}}}}
   Ok(Self{has_fx,pair:Default::default(),graphic_resident:None,graphic_stats:GraphicsStats::default(),graphic_extra:scene_extra(width as usize,height as usize,tiled.then_some(tile),style),hardware_admission:Vec::new(),hardware_layers:0,hardware_in_frame:false,craft:None,craft_frames:0,p,style:stored,hdr,hdr_sdr,hdr_pq,hdr_hlg,hdr_workspace,sources,decoders:BTreeMap::new(),canvas:if tiled{None}else{Some(Canvas::new(width as usize,height as usize)?)},backend,tile_size:tiled.then_some(tile),proxy_side:preview.filter(|_|style.render.proxy_dir.is_some()),proxies:BTreeMap::new(),proxy_reads:0,bt:compositor::transfer_table(Transfer::Bt709),srgb:compositor::transfer_table(Transfer::Srgb),lut,default_layer:Layer::default(),tracks,cache:frame_cache::Cache::new(cache_budget as usize),cache_frame:Vec::new(),opens:0,budget,peak,width,height,end,estado_pipeline:Default::default(),validacion_pipeline:None,ultimo_informe_pipeline:None,ultimo_cuadro_pipeline:None,cuadros_pipeline:0,plugins_compilados:style.plugins_wasm.iter().map(|c|c.cargar()).collect::<Result<Vec<_>>>()?,ultimos_informes_wasm:vec![],ultimos_informes_splats:vec![],ultimos_informes_espaciales:vec![],cuadros_capas:0})
 }
 /// Only the graphic overlay is replaceable; all video/color/decoder state stays resident.
 pub fn replace_graphics(&mut self,motion:douno_motion_graphics::Scene,mattes:Vec<graphic_matte::GraphicMatte>,titles:Vec<spatial_title::Title>)->Result<()>{
  // Move only the overlay program. Do not clone video grades, masks, LUT paths or scene programs.
  let old_motion=std::mem::replace(&mut self.style.motion,motion);
  let old_mattes=std::mem::replace(&mut self.style.graphic_mattes,mattes);
  let old_titles=std::mem::replace(&mut self.style.spatial_titles,titles);
  let validated=(||->Result<u64>{self.style.validate()?;if let Some(cfg)=&self.hdr{hdr_pipeline::check_style(cfg,&self.style)?;}let extra=scene_extra(self.width as usize,self.height as usize,self.tile_size,&self.style);let growth=extra.saturating_sub(self.graphic_extra);if self.peak.checked_add(growth).is_none_or(|n|n>self.budget){return Err("Resident graphic update exceeds compositor budget".into())}Ok(extra)})();
  match validated{Ok(extra)=>{self.peak+=extra.saturating_sub(self.graphic_extra);self.graphic_extra=self.graphic_extra.max(extra);self.graphic_stats.updates+=1;Ok(())},Err(e)=>{self.style.motion=old_motion;self.style.graphic_mattes=old_mattes;self.style.spatial_titles=old_titles;Err(e)}}
 }
 /// Update only the post-composite scene program. A source interpretation or
 /// larger halo requires a new admission; never reuse decoders for that change.
 pub fn replace_scene_program(&mut self,next:Option<scene_program::SceneProgram>)->Result<()>{
  fn sources(p:Option<&scene_program::SceneProgram>)->Result<serde_json::Value>{Ok(match p{Some(p)=>serde_json::to_value((&p.camera_sources,&p.raw_sources))?,None=>serde_json::json!([{},{}])})}
  if sources(self.style.scene_program.as_ref())?!=sources(next.as_ref())?{return Err("Resident CE2 source interpretation changed; reopen".into())}
  let old_halo=tiles::halo(&self.style);
  let old=std::mem::replace(&mut self.style.scene_program,next);
  let validated=(||->Result<()>{
   self.style.validate()?;if let Some(cfg)=&self.hdr{hdr_pipeline::check_style(cfg,&self.style)?;}
   if tiles::halo(&self.style)>old_halo{return Err("Resident CE2 halo increase requires new admission".into())}
   let extra=scene_extra(self.width as usize,self.height as usize,self.tile_size,&self.style);
   if extra>self.graphic_extra{return Err("Resident CE2 scratch growth requires new admission".into())}Ok(())
  })();
  if let Err(e)=validated{self.style.scene_program=old;return Err(e)}
  // Cached pre-graphics pixels already contain the old grade; invalidate them
  // without discarding media decoders, source leases or GPU allocations.
  if let Some(r)=&mut self.graphic_resident{r.frame=None;if let Some(rgb)=&mut r.display{rgb.clear();}}
  Ok(())
 }
 /// Read-only view of the exact installed program, including the current draft.
 pub fn graphics_style(&self)->&Style{&self.style}
 pub fn graphics_stats(&self)->GraphicsStats{self.graphic_stats}
 /// Optional SDR pre-graphics background cache. Reserve enough for background and worst-case ROI scratch.
 pub fn enable_graphic_residency(&mut self)->bool{
  if self.tile_size.is_some()||self.hdr.is_some(){return false}
  if self.graphic_resident.is_some(){return true}
  let extra=resident_extra(self.width as usize,self.height as usize);
  let short=extra.saturating_sub(self.budget.saturating_sub(self.peak));
  if short>self.cache.limit()as u64{return false}
  if short>0{self.cache.shrink(self.cache.limit()-short as usize);self.peak-=short;}
  self.peak+=extra;
  let Ok(scratch)=Canvas::new(1,1)else{return false};
  // Display cache shares the 6 B/px output charge (3 cache + 3 out); it is
  // released before any rgb48 output so the two never coexist.
  self.graphic_resident=Some(GraphicResident{background:vec![],frame:None,keys:vec![],scratch,display:Some(vec![])});
  true
 }
 // Ordered content identity per tile: unchanged layers, masks, or order outside the
 // tile cannot affect its output. Temporal shutter conservatively covers all tiles.
 fn graphic_keys(style:&Style,frame:u64,w:usize,h:usize)->Result<Vec<[u8;32]>>{
  use sha2::{Digest,Sha256};
  let nx=w.div_ceil(GRAPHIC_TILE);let ny=h.div_ceil(GRAPHIC_TILE);
  let mut keys=vec![Sha256::new();nx*ny];let global=serde_json::to_vec(&(style.motion.shutter,style.motion.temporal_samples))?;
  for k in &mut keys{k.update(&global)}
  let mut mattes=BTreeMap::new();for m in &style.graphic_mattes{let key:[u8;32]=Sha256::digest(serde_json::to_vec(m)?).into();for id in &m.layers{mattes.insert(id.as_str(),key);}}
  let mut mark=|id:&str,tag:u8,bytes:Vec<u8>,bounds:[f64;4]|{
   let mut hash=Sha256::new();hash.update([tag]);hash.update(&bytes);if let Some(m)=mattes.get(id){hash.update(m);}let digest=hash.finalize();
   let r=[(bounds[0].floor()-2.).clamp(0.,w as f64)as usize,(bounds[1].floor()-2.).clamp(0.,h as f64)as usize,(bounds[2].ceil()+2.).clamp(0.,w as f64)as usize,(bounds[3].ceil()+2.).clamp(0.,h as f64)as usize];
   if r[0]>=r[2]||r[1]>=r[3]{return}for y in r[1]/GRAPHIC_TILE..r[3].div_ceil(GRAPHIC_TILE){for x in r[0]/GRAPHIC_TILE..r[2].div_ceil(GRAPHIC_TILE){keys[y*nx+x].update(&digest);}}
  };
  for l in &style.motion.layers{let bounds=if style.motion.shutter!=0.{[0.,0.,w as f64,h as f64]}else if let Some(b)=l.frame_bounds(frame){[f64::from(b[0])*h as f64+w as f64/2.,f64::from(b[1])*h as f64+h as f64/2.,f64::from(b[2])*h as f64+w as f64/2.,f64::from(b[3])*h as f64+h as f64/2.]}else{continue};mark(&l.id,0,serde_json::to_vec(l)?,bounds);}
  for t in &style.spatial_titles{if let Some((m,a))=t.mesh(frame,w,h)?{if a>0.{mark(&t.id,1,serde_json::to_vec(t)?,m.projected_bounds(frame)?);}}}
  for e in &style.escenas3d{if frame>=e.start&&frame<e.end{mark("escena3d",2,serde_json::to_vec(&(e,frame))?,[0.,0.,w as f64,h as f64]);}}
  Ok(keys.into_iter().map(|k|k.finalize().into()).collect())
 }
 fn try_graphic_resident(&mut self,f:u64,cancel:&dyn Fn()->bool)->Result<bool>{
  let Some(r)=&mut self.graphic_resident else{return Ok(false)};if r.background.len()!=self.width as usize*self.height as usize{r.frame=None;return Ok(false)}if r.frame!=Some(f){r.frame=None;if let Some(rgb)=&mut r.display{rgb.clear();}return Ok(false)}
  let w=self.width as usize;let h=self.height as usize;let nx=w.div_ceil(GRAPHIC_TILE);let next=Self::graphic_keys(&self.style,f,w,h)?;if next.len()!=r.keys.len(){r.frame=None;if let Some(rgb)=&mut r.display{rgb.clear();}return Ok(false)}
  // A cancelled update must never leave a partially valid cache.
  r.frame=None;
  let canvas=self.canvas.as_mut().ok_or("Resident canvas missing")?;
  let mut prepared=None;
  for(i,k)in next.iter().enumerate(){if cancel(){return Err("Resident graphic cancelled".into())}if *k==r.keys[i]{self.graphic_stats.reused_tiles+=1;if r.display.as_ref().is_some_and(|v|v.len()==w*h*3){self.graphic_stats.display_reused_pixels+=(GRAPHIC_TILE.min(w-(i%nx)*GRAPHIC_TILE)*GRAPHIC_TILE.min(h-(i/nx)*GRAPHIC_TILE))as u64;}continue}
   if prepared.is_none(){prepared=Some(graphic_matte::Prepared::with_spatial(&self.style.motion,&self.style.graphic_mattes,&self.style.spatial_titles,&self.style.escenas3d,f,w,h)?);}
   let x=(i%nx)*GRAPHIC_TILE;let y=(i/nx)*GRAPHIC_TILE;let rw=GRAPHIC_TILE.min(w-x);let rh=GRAPHIC_TILE.min(h-y);
   let roi=&mut r.scratch;roi.reset_region(w,h,x,y,rw,rh);
   for j in 0..rh{for i in 0..rw{roi.pixels[j*rw+i]=compositor::Pixel{rgb:r.background[(y+j)*w+x+i],a:1.};}}
   roi.motion_matted(prepared.as_ref().unwrap(),cancel)?;
   if cancel(){return Err("Resident graphic cancelled".into())}
   for j in 0..rh{canvas.pixels[(y+j)*w+x..(y+j)*w+x+rw].copy_from_slice(&roi.pixels[j*rw..(j+1)*rw]);}
   if let Some(rgb)=&mut r.display{if rgb.len()==w*h*3{for j in 0..rh{let offset=((y+j)*w+x)*3;compositor::encode_display_pixels(&roi.pixels[j*rw..(j+1)*rw],&mut rgb[offset..offset+rw*3]);}self.graphic_stats.display_encoded_pixels+=(rw*rh)as u64;}}
   self.graphic_stats.dirty_pixels+=(rw*rh)as u64;self.graphic_stats.dirty_tiles+=1;
  }
  self.graphic_stats.full_pixels+=(w*h)as u64;self.graphic_stats.background_hits+=1;r.keys=next;r.frame=Some(f);Ok(true)
 }
 fn active_clips(&self,f:u64)->Result<Vec<&'a Clip>>{if f>=self.end{return Err("frame outside timeline".into())}Ok(self.tracks.iter().filter_map(|t|{let i=t.partition_point(|c|c.start_frame<=f);if i==0{return None}let c=t[i-1];(f<c.start_frame+c.frames&&{let l=self.style.layers.get(&c.id).unwrap_or(&self.default_layer);compositor::animated(&l.opacity_keys,(f-c.start_frame).saturating_add(l.key_offsets[4]),l.opacity)>0.}).then_some(c)}).collect())}
 fn retain(&mut self,active:&[&Clip]){let keep:BTreeSet<_>=active.iter().map(|c|c.id).collect();self.decoders.retain(|id,_|keep.contains(id));self.proxies.retain(|id,_|keep.contains(id));}
 pub fn frame(&mut self,f:u64,cancel:&dyn Fn()->bool)->Result<&Canvas>{self.hardware_in_frame=false;if cancel(){return Err("frame request cancelled".into())}if self.active_bridge(f){return self.pair_frame(f,cancel)}if !self.style.needs_full_frame()&&self.try_graphic_resident(f,cancel)?{return Ok(self.canvas.as_ref().ok_or("Resident canvas missing")?)}let active=self.active_clips(f)?;self.retain(&active);if let Some(pool)=&mut self.craft{pool.begin_frame(active.iter().filter(|c|self.sources[&c.asset_id].craft_eligible()).map(|c|c.asset_id.as_str()));}let canvas=self.canvas.as_mut().ok_or("tiled engine requires frame_bytes")?;canvas.clear();
 for c in active{if cancel(){return Err("frame request cancelled".into())}let s=&self.sources[&c.asset_id];let sample=crate::retime::sample(&self.p.profile,c,self.style.retime.get(&c.id),f-c.start_frame)?;let ordinal=s.ordinal(sample)?;let table=if s.color_authority.raster.sdr_transfer()==Some(Transfer::Srgb){&self.srgb}else{&self.bt};let layer=self.style.layers.get(&c.id).unwrap_or(&self.default_layer);let group=self.style.clip_groups.get(&c.id).and_then(|g|self.style.groups.get(g)).map_or(&[][..],Vec::as_slice);
 if let Some(side)=self.proxy_side{if !self.proxies.contains_key(&c.id){self.proxies.insert(c.id,proxy::Reader::open(s,self.style.render.proxy_dir.as_deref().ok_or("proxy root missing")?,side)?);}let d=self.proxies.get_mut(&c.id).unwrap();d.load(ordinal,s.bytes())?;self.proxy_reads+=1;canvas.layer_group(Image{raw:&d.raw,width:s.w,height:s.h,transfer:table},layer,f-c.start_frame,group);continue}
 if let Some(pool)=&mut self.craft{
  if s.craft_eligible(){
   let before=pool.opens();
   let used=pool.with_frame(s,ordinal,cancel,|w,h,raw|{
    canvas.layer_group(Image{raw,width:w,height:h,transfer:&self.srgb},layer,f-c.start_frame,group);Ok(())
   })?;
   self.opens=self.opens.saturating_add(pool.opens().saturating_sub(before));
   if used{self.craft_frames=self.craft_frames.saturating_add(1);continue}
  }
 }
 if self.cache.get(&c.asset_id,ordinal,&mut self.cache_frame,s.bytes()){self.hardware_in_frame|=s.d3d11;canvas.layer_group(Image{raw:&self.cache_frame,width:s.w,height:s.h,transfer:table},layer,f-c.start_frame,group);continue}// Reuse validated intermediate pictures from the current GOP/seek window.
 // Only this existing preview cache accepts them; proof and export do not.
 let lower=ordinal.saturating_sub(12);let cache=&mut self.cache;
 source::load_at_observed(&mut self.decoders,c.id,s,ordinal,&mut self.opens,cancel,&mut |at,raw|{
 if at>=lower&&at<ordinal{cache.insert(&c.asset_id,at,raw);}
 })?;if s.d3d11{self.hardware_in_frame=true;self.hardware_layers=self.hardware_layers.saturating_add(1);}let d=self.decoders.get_mut(&c.id).ok_or("decoder unavailable")?;self.cache.insert(&c.asset_id,ordinal,&d.raw);canvas.layer_group(Image{raw:&d.raw,width:s.w,height:s.h,transfer:table},layer,f-c.start_frame,group);}
 canvas.effects(&self.style,self.lut.as_ref(),f);if let Some(p)=&self.style.scene_program{canvas.apply_scene_program(&p.prepare(f)?)?;}let mut resident_frame=None;
  if let Some(r)=&mut self.graphic_resident{
   if canvas.pixels.iter().all(|p|p.a==1.){
    r.background.clear();r.background.extend(canvas.pixels.iter().map(|p|p.rgb));
    r.keys=Self::graphic_keys(&self.style,f,self.width as usize,self.height as usize)?;
    self.graphic_stats.background_builds+=1;resident_frame=Some(f);
   }else{r.background.clear();r.frame=None;}
  }
  canvas.motion_style(&self.style,f,cancel)?;
  if cancel(){return Err("frame request cancelled".into())}
  if let Some(r)=&mut self.graphic_resident{r.frame=resident_frame;}
  self.etapas_finales(f)?;
  Ok(self.canvas.as_ref().ok_or("Canvas missing")?)}
 /// Etapas finales de cuadro completo en orden declarado: composiciones espaciales fase4 → splats
 /// con cámara del cuadro → plugin WASM aislado → pipeline de
 /// color. Mismo camino en preview/proof/entrega SDR.
 pub(crate) fn etapas_finales(&mut self,f:u64)->Result<()>{
  if !self.style.needs_full_frame(){return Ok(())}
  let (w,h)=(self.width as usize,self.height as usize);
  self.ultimos_informes_espaciales.clear();
  for comp in &self.style.composiciones{
   if comp.activa(f){
    let canvas=self.canvas.as_mut().ok_or("Canvas missing")?;
    let informe=comp.aplicar(f,&mut canvas.pixels,w,h)?;
    self.ultimos_informes_espaciales.push(informe);
   }
  }
  self.ultimos_informes_splats.clear();
  for capa in &self.style.capas_splats{
   if capa.activa(f){
    let canvas=self.canvas.as_mut().ok_or("Canvas missing")?;
    let informe=capa.aplicar(f,&mut canvas.pixels,w,h)?;
    self.ultimos_informes_splats.push(informe);
   }
  }
  self.ultimos_informes_wasm.clear();
  for (capa,plugin) in self.style.plugins_wasm.iter().zip(&self.plugins_compilados){
   if capa.activa(f){
    let canvas=self.canvas.as_mut().ok_or("Canvas missing")?;
    let informe=capa.aplicar(plugin,&mut canvas.pixels)?;
    self.ultimos_informes_wasm.push(informe);
   }
  }
  if !self.ultimos_informes_espaciales.is_empty()||!self.ultimos_informes_splats.is_empty()||!self.ultimos_informes_wasm.is_empty(){self.cuadros_capas+=1;}
  if let Some(pipeline)=&self.style.pipeline_color{
   if self.validacion_pipeline.is_none(){self.validacion_pipeline=Some(pipeline.validacion()?);}
   let secuencial=self.ultimo_cuadro_pipeline==Some(f.wrapping_sub(1))||(self.ultimo_cuadro_pipeline.is_none()&&f==0);
   if !secuencial{self.estado_pipeline.reiniciar();}
   let validacion=self.validacion_pipeline.as_ref();
   let canvas=self.canvas.as_mut().ok_or("Canvas missing")?;
   let mut informe=pipeline.ejecutar_sobre_lienzo(&mut canvas.pixels,w,&mut self.estado_pipeline,validacion)?;
   if !secuencial{informe.continuidad="reinicio_por_salto".into();}
   self.ultimo_informe_pipeline=Some(informe);
   self.ultimo_cuadro_pipeline=Some(f);
   self.cuadros_pipeline+=1;
  }
  Ok(())
 }
 /// Informe del pipeline del último cuadro producido (medido en
 /// salida: trim/scopes/ΔE2000/ACES-OCIO), si hay pipeline.
 pub fn informe_pipeline(&self)->Option<&pipeline_color::InformePipeline>{self.ultimo_informe_pipeline.as_ref()}
 pub fn informes_wasm(&self)->&[capas_secuencia::InformeCapaWasm]{&self.ultimos_informes_wasm}
 pub fn informes_splats(&self)->&[capas_secuencia::InformeCapaSplats]{&self.ultimos_informes_splats}
 pub fn informes_espaciales(&self)->&[espacial_fase4::InformeEspacial]{&self.ultimos_informes_espaciales}
 pub fn frame_bytes(&mut self,f:u64,display:bool,out:&mut Vec<u8>,cancel:&dyn Fn()->bool)->Result<()>{self.frame_bytes_inner(f,display,false,false,&[],None,None,out,cancel)}
 /// Absolute linear Rec2020 float32, RGB interleaved little endian, no tone mapping.
 /// Band anchor = number of native video tracks below the band, including gaps.
 pub fn hdr_linear_bands(&mut self,f:u64,bands:&[(usize,&[u8])],transform:&hdr_pipeline::BrowserTransform,out:&mut Vec<u8>,cancel:&dyn Fn()->bool)->Result<()>{
  if self.hdr.is_none()||self.tile_size.is_none()||bands.len()>8||bands.iter().any(|(n,_)|*n>self.tracks.len())||bands.windows(2).any(|w|w[0].0>=w[1].0){return Err("HDR tiled engine and ordered distinct track anchors required".into())}
  let n=u64::from(self.width)*u64::from(self.height);let borrowed=bands.iter().try_fold(0u64,|a,(_,b)|a.checked_add(b.len()as u64)).ok_or("Band budget overflow")?;
  if self.peak.checked_add(n*6).and_then(|v|v.checked_add(borrowed)).is_none_or(|v|v>self.budget){return Err("HDR linear output exceeds owned buffer budget".into())}
  self.frame_bytes_inner(f,false,true,false,bands,Some(transform),None,out,cancel)
 }
 /// Native monitor packet, packed PQ10 directly from tiles, without RGB48 or RGBf32 full-frame intermediate.
 pub fn hdr_pq10(&mut self,f:u64,out:&mut Vec<u8>,cancel:&dyn Fn()->bool)->Result<()>{
  if self.hdr.is_none()||self.tile_size.is_none(){return Err("HDR monitor requires HDR tiled engine".into())}
  self.frame_bytes_inner(f,false,false,true,&[],None,None,out,cancel)
 }
 /// Render native HDR layers directly to a resident GPU surface consumer.
 pub fn hdr_surface(&mut self,f:u64,sink:&mut dyn tiles::HdrSurfaceSink,cancel:&dyn Fn()->bool)->Result<()>{
  if self.hdr.is_none()||self.tile_size.is_none(){return Err("HDR surface requires HDR tiled engine".into())}
  self.frame_bytes_inner(f,false,false,false,&[],None,Some(sink),&mut Vec::new(),cancel)
 }
 /// Stream SDR browser bands between native layers before the same GPU PQ mapping.
 pub fn hdr_surface_bands(&mut self,f:u64,bands:&[(usize,&[u8])],transform:&hdr_pipeline::BrowserTransform,sink:&mut dyn tiles::HdrSurfaceSink,cancel:&dyn Fn()->bool)->Result<()>{
  self.check_monitor_bands(bands)?;
  self.frame_bytes_inner(f,false,false,false,bands,Some(transform),Some(sink),&mut Vec::new(),cancel)
 }
 pub fn hdr_pq10_bands(&mut self,f:u64,bands:&[(usize,&[u8])],transform:&hdr_pipeline::BrowserTransform,out:&mut Vec<u8>,cancel:&dyn Fn()->bool)->Result<()>{
  self.check_monitor_bands(bands)?;
  self.frame_bytes_inner(f,false,false,true,bands,Some(transform),None,out,cancel)
 }
 fn check_monitor_bands(&self,bands:&[(usize,&[u8])])->Result<()>{
  if self.hdr.is_none()||self.tile_size.is_none()||bands.len()>8||bands.iter().any(|(n,b)|*n>self.tracks.len()||b.len()!=self.width as usize*self.height as usize*4)||bands.windows(2).any(|w|w[0].0>=w[1].0){return Err("HDR monitor band geometry/order mismatch".into())}
  let bytes=bands.iter().map(|(_,b)|b.len()as u64).sum::<u64>();
  if self.peak.checked_add(bytes).is_none_or(|v|v>self.budget){return Err("HDR monitor band budget exceeded".into())}Ok(())
 }
 fn frame_bytes_inner(&mut self,f:u64,display:bool,linear:bool,packed:bool,bands:&[(usize,&[u8])],transform:Option<&hdr_pipeline::BrowserTransform>,sink:Option<&mut dyn tiles::HdrSurfaceSink>,out:&mut Vec<u8>,cancel:&dyn Fn()->bool)->Result<()>{
  // The display cache and an rgb48 output share one 6 B/px charge; release
  // the cache (it re-encodes in full on the next display frame) before a
  // non-display output so they never coexist.
  if !display&&self.tile_size.is_none(){if let Some(rgb)=self.graphic_resident.as_mut().and_then(|r|r.display.as_mut()){rgb.clear();rgb.shrink_to_fit();}}
  let Some(tile)=self.tile_size.filter(|_|!self.active_bridge(f)) else{self.frame(f,cancel)?;let c=self.canvas.as_ref().ok_or("Canvas missing")?;if display{if let Some(rgb)=self.graphic_resident.as_mut().and_then(|r|r.display.as_mut()){if rgb.len()!=c.pixels.len()*3{c.rgb8_display(rgb);self.graphic_stats.display_encoded_pixels+=c.pixels.len()as u64;}out.clear();out.extend_from_slice(rgb);}else{c.rgb8_display(out);self.graphic_stats.display_encoded_pixels+=c.pixels.len()as u64;}}else{c.rgb48(out)}return Ok(())};let active=self.active_clips(f)?;self.retain(&active);
 if let (Some(s),Some(p))=(sink.as_ref(),self.style.scene_program.as_ref()){let ready=p.prepare_gamut(f,douno_color::craft_full::Gamut::Bt2020)?;let passes=ready.resident_passes().ok_or("CE2 resident HDR requires supported GPU passes")?;if !passes.is_empty()&&!s.supports_scene_passes(){return Err("Resident sink lacks CE2 support".into())}}let mut sink=sink;if let Some(ref mut sink)=sink{sink.begin_native_frame(&active.iter().map(|c|c.id).collect::<Vec<_>>())?;}
 let mut native_layers=BTreeMap::<u64,tiles::NativeLayer>::new();
 let mut shared=BTreeMap::<(&str,usize),u64>::new();let mut owners=BTreeMap::<u64,u64>::new();for c in &active{if cancel(){return Err("frame request cancelled".into())}let s=&self.sources[&c.asset_id];let ordinal=s.ordinal(crate::retime::sample(&self.p.profile,c,self.style.retime.get(&c.id),f-c.start_frame)?)?;
 if let Some(ref mut sink)=sink{
  let layer=self.style.layers.get(&c.id).unwrap_or(&self.default_layer);
  let tags=&s.color_authority.original_tags;
  let depth=match(tags["codec_name"].as_str(),tags["pixel_format"].as_str()){(Some("h264"|"hevc"),Some("yuv420p"))=>Some(8),(Some("hevc"),Some("yuv420p10le"))=>Some(10),_=>None};
  let mode=match s.hdr_signal{Some(hdr_pipeline::Signal::Sdr709)=>Some(0),Some(hdr_pipeline::Signal::Pq2020)=>Some(1),Some(hdr_pipeline::Signal::Hlg2020)|None=>None};
  if self.style.clip_groups.get(&c.id).and_then(|g|self.style.groups.get(g)).is_none_or(Vec::is_empty)&&self.hdr.as_ref().is_some_and(|cfg|cfg.white_nits==203.)&&self.proxy_side.is_none()&&s.w==self.width as usize&&s.h==self.height as usize&&s.w%2==0&&s.h%2==0&&s.path.extension().is_some_and(|v|v.eq_ignore_ascii_case("mp4"))&&tags["sample_aspect_ratio"]=="1:1"&&tags["field_order"]=="progressive"&&matches!(tags["chroma_location"].as_str(),Some("left"|"center"))&&matches!(tags["range"].as_str(),Some("pc"|"tv"))&&s.index.pts.len()<=216000{
   if let (Some(bits),Some(signal),Some(n))=(depth,mode,tiles::NativeLayer::from_layer(c.id,ordinal,layer,f-c.start_frame)){
    let candidate=tiles::NativeCandidate{clip_id:c.id,path:&s.path,sha:&s.hash,index:&s.index,bits,signal,full:tags["range"]=="pc",chroma:if tags["chroma_location"]=="left"{2}else{1}};
    if (signal==0||bits==10)&&sink.prepare_native(&candidate,&n)?{native_layers.insert(c.id,n);self.decoders.remove(&c.id);continue}
   }
  }
 }
 if let Some(&id)=shared.get(&(c.asset_id.as_str(),ordinal)){owners.insert(c.id,id);self.decoders.remove(&c.id);self.proxies.remove(&c.id);continue}shared.insert((c.asset_id.as_str(),ordinal),c.id);owners.insert(c.id,c.id);if let Some(side)=self.proxy_side{if !self.proxies.contains_key(&c.id){self.proxies.insert(c.id,proxy::Reader::open(s,self.style.render.proxy_dir.as_deref().ok_or("proxy root missing")?,side)?);}self.proxies.get_mut(&c.id).unwrap().load(ordinal,s.bytes())?;self.proxy_reads+=1;}else{source::load_at(&mut self.decoders,c.id,s,ordinal,&mut self.opens,cancel)?;}}

 let inputs:Vec<_>=active.iter().map(|c|{let s=&self.sources[&c.asset_id];let raw:&[u8]=if native_layers.contains_key(&c.id){&[]}else{let owner=owners[&c.id];if self.proxy_side.is_some(){&self.proxies[&owner].raw}else{&self.decoders[&owner].raw}};let transfer=if let Some(camera)=&s.camera_log{&camera.table}else{match s.hdr_signal{Some(hdr_pipeline::Signal::Sdr709)=>&self.hdr_sdr,Some(hdr_pipeline::Signal::Pq2020)=>&self.hdr_pq,Some(hdr_pipeline::Signal::Hlg2020)=>&self.hdr_hlg,None if s.transfer==Transfer::Srgb=>&self.srgb,None=>&self.bt}};let layer=self.style.layers.get(&c.id).unwrap_or(&self.default_layer);let group=self.style.clip_groups.get(&c.id).and_then(|g|self.style.groups.get(g)).map_or(&[][..],Vec::as_slice);tiles::Input{image:Image{raw,width:s.w,height:s.h,transfer},layer,local_frame:f-c.start_frame,group}}).collect();if let Some(cfg)=&self.hdr{let workspace=self.hdr_workspace.as_mut().ok_or("Missing HDR workspace")?;let hlg:Vec<_>=active.iter().map(|c|self.sources[&c.asset_id].hdr_signal==Some(hdr_pipeline::Signal::Hlg2020)).collect();let ordered:Vec<_>=bands.iter().map(|(anchor,raw)|tiles::HdrBand{position:self.tracks[..*anchor].iter().filter(|t|t.iter().any(|c|active.iter().any(|a|a.id==c.id))).count(),rgba:raw}).collect();if let Some(sink)=sink{tiles::stream_hdr_surface(self.width as usize,self.height as usize,tile,&inputs,&self.style,f,cfg,&ordered,transform,&hlg,workspace,sink,&active.iter().map(|c|native_layers.get(&c.id).copied()).collect::<Vec<_>>(),cancel)}else if packed||linear{tiles::render_hdr_bands(self.width as usize,self.height as usize,tile,&inputs,&self.style,f,cfg,display,linear,packed,&ordered,transform,&hlg,&mut self.backend,workspace,out,cancel)}else{tiles::render_hdr(self.width as usize,self.height as usize,tile,&inputs,&self.style,f,cfg,display,&hlg,&mut self.backend,workspace,out,cancel)}}else{tiles::render(self.width as usize,self.height as usize,tile,&inputs,&self.style,self.lut.as_ref(),f,&mut self.backend,display,out,cancel)}
 }
 /// Explicit experimental Windows H.264 preview decode; no software fallback.
 pub fn enable_d3d11_preview(&mut self)->Result<()>{if !cfg!(windows)||self.hdr.is_some()||self.proxy_side.is_some()||self.opens!=0||self.sources.is_empty()||self.sources.values().any(|s|!s.allow_seek||!s.hardware_eligible){return Err("D3D11 requires a fresh Windows SDR H264 8-bit preview engine".into())}for s in self.sources.values_mut(){s.d3d11=true;}Ok(())}
 /// Opt-in original monitor only. Admit at most two sources, after actual hardware
 /// decode and quality/performance comparison. Failures before admission retain CPU.
 /// After admission any decoder/PTS failure is propagated, never hidden by CPU fallback.
 pub fn enable_adaptive_d3d11(&mut self,strict:bool,cancel:&dyn Fn()->bool)->Result<()>{
  if self.tile_size.is_some()||self.hdr.is_some()||self.proxy_side.is_some()||self.opens!=0||self.craft.is_some()||self.sources.values().any(|s|!s.allow_seek){return Err("adaptive D3D11 requires a fresh original fast preview".into())}
  if !self.hardware_admission.is_empty(){return Err("hardware admission already configured".into())}
  let mut admitted=0usize;let mut attempted=0usize;
  for (id,s) in &mut self.sources{
   if cancel(){return Err("hardware admission cancelled".into())}
   let eligible=(s.hardware_eligible||s.hevc_eligible)&&s.original_geometry_within_hardware_budget();
   let mut a=if !eligible{douno_media_io::gpu_decode::Admission::skipped(id,"ineligible_source")}
    else if admitted>=2||attempted>=2{douno_media_io::gpu_decode::Admission::skipped(id,"source_limit")}
    else{attempted+=1;douno_media_io::gpu_decode::qualify(&s.path,&s.hash,id,s.w as u32,s.h as u32,s.index.pts.len().min(3),cancel)?};
   // Auto only selects hardware when the paired initial sample is faster. Strict
   // admits quality-qualified hardware for explicit diagnostics, even if slower.
   if a.quality_pass&&(strict||a.hardware_us.zip(a.cpu_us).is_some_and(|(g,c)|g<c)){s.d3d11=true;a.selected=true;a.reason="admitted".into();admitted+=1;}
   else if a.quality_pass{a.reason="hardware_not_faster_in_sample".into();}
   if strict&&eligible&&!a.selected{return Err(format!("strict D3D11 admission refused: {}",a.reason).into())}
   self.hardware_admission.push(a);
  }
  if strict&&admitted==0{return Err("no source qualified for strict hardware preview".into())}Ok(())
 }
 pub fn reset_decoders(&mut self){if let Some(r)=&mut self.graphic_resident{r.frame=None;if let Some(rgb)=&mut r.display{rgb.clear();}}self.decoders.clear();self.proxies.clear();if let Some(p)=&mut self.craft{p.clear();}self.estado_pipeline.reiniciar();self.ultimo_cuadro_pipeline=None;}
 /// Explicit experimental SDR monitor only, never proof, HDR, proxy or tiled export.
 pub fn enable_craft_timeline_preview(&mut self)->Result<()>{if self.tile_size.is_some()||self.hdr.is_some()||self.proxy_side.is_some()||self.opens!=0||self.sources.values().any(|s|!s.allow_seek){return Err("Craft timeline requires fresh original fast-preview engine".into())}if self.craft.is_some(){return Err("Craft preview already configured".into())}let pool=craft_timeline::Pool::new(self.budget.saturating_sub(self.peak))?;self.peak=self.peak.checked_add(pool.reserved()).ok_or("Craft budget overflow")?;self.craft=Some(pool);Ok(())}
 pub fn craft_preview_frames(&self)->u64{self.craft_frames}
 pub fn hardware_admissions(&self)->&[douno_media_io::gpu_decode::Admission]{&self.hardware_admission}
 pub fn color_receipts(&self)->Vec<source::ColorReceipt>{self.sources.values().map(|s|s.color_authority.clone()).collect()}
 pub fn media_providers(&self)->Vec<&'static str>{self.sources.values().map(|s|s.provider.label()).collect::<BTreeSet<_>>().into_iter().collect()}
 pub fn verify_sources(&self)->Result<()> {for s in self.sources.values(){if douno_media_io::hash(&s.path)?!=s.hash{return Err("source changed during processing".into())}}Ok(())}
 pub fn audio_aligned(&self,id:&str)->Option<bool>{self.sources.get(id).map(|s|s.audio_aligned)}
 pub fn frame_file(&mut self,f:u64,path:&Path)->Result<()> {use std::io::Write;let(w,h)=(self.width,self.height);let mut rgb=Vec::new();self.frame_bytes(f,true,&mut rgb,&||false)?;let mut out=std::fs::OpenOptions::new().create_new(true).write(true).open(path)?;write!(out,"P6\n{w} {h}\n255\n")?;out.write_all(&rgb)?;Ok(())}
 pub fn report(&self,frames:u64,t:Instant,depth:u8,audio:&'static str)->Report{Report{width:self.width,height:self.height,frames,elapsed_ms:t.elapsed().as_millis(),owned_buffer_budget:self.budget,estimated_peak_bytes:self.peak,decoder_opens:self.opens,provider:if self.tile_size.is_some(){self.backend.label()}else if self.hardware_in_frame{"d3d11va_preview"}else if self.craft_frames>0{"craft_adaptive_preview"}else{"linear_cpu_reference"},depth,audio,preview_cache_hits:self.cache.hits,preview_cache_misses:self.cache.misses,preview_cache_bytes:self.cache.used(),preview_cache_evictions:self.cache.evictions,tile_size:self.tile_size,gpu_dispatches:self.backend.dispatches,gpu_fallbacks:self.backend.fallbacks,compressed_proxy_reads:self.proxy_reads,hardware_decoded_layers:self.hardware_layers,hardware_admission:self.hardware_admission.clone(),color_authority:self.sources.values().map(|s|s.color_authority.clone()).collect()}}
}

pub mod craft_preview;

pub use douno_color::authority;

/// Single-vector diagnostic, using the same compiled color authority API.
pub fn color_vector_reference(signal:authority::Signal,codes:Option<[u32;3]>,rgb:Option<[f32;3]>,alpha:f32)->Result<authority::Vector>{let t=authority::Sandwich::prepare(signal,douno_color::craft_full::ColorPipeline::REC709,douno_color::craft_full::ColorSpace::Rec709,203.)?;match(codes,rgb){(Some(c),None)=>Ok(t.ycbcr(c,alpha)?),(None,Some(c))=>Ok(t.rgb(c,alpha)?),_=>Err("Supply exactly one encoded vector".into())}}

pub mod color_program;

pub mod nodal;

#[cfg(test)]mod e233r_tests{
 use super::*;use douno_motion_graphics::{Layer,Scalar,Shape,Paint};
 fn tile_layer(id:&str,x:f32,y:f32)->Layer{Layer{id:id.into(),start:0,end:30,shape:Shape::RoundedRect{radius:0.},paint:Paint::Solid{rgb:[1.,0.,0.]},x:Scalar::Constant(x),y:Scalar::Constant(y),width:Scalar::Constant(0.1),height:Scalar::Constant(0.1),rotation:Scalar::Constant(0.),opacity:Scalar::Constant(1.),blend:Default::default()}}
 #[test]fn e233r_tile_keys_selective_and_ordered(){let mut s=Style::default();s.motion.layers=vec![tile_layer("a",-0.7,-0.3),tile_layer("b",0.7,0.3)];let a=Engine::graphic_keys(&s,15,512,256).unwrap();s.motion.layers[0].x=Scalar::Constant(-0.4);let b=Engine::graphic_keys(&s,15,512,256).unwrap();let changed=a.iter().zip(&b).enumerate().filter_map(|(i,(a,b))|(a!=b).then_some(i)).collect::<Vec<_>>();assert!(!changed.is_empty());assert!(changed.iter().all(|i|i%8<4));assert!(changed.len()<a.len());s.motion.layers[0]=tile_layer("a",0.7,0.3);let c=Engine::graphic_keys(&s,15,512,256).unwrap();s.motion.layers.swap(0,1);let d=Engine::graphic_keys(&s,15,512,256).unwrap();assert_ne!(c,d);assert!(c.iter().zip(d.iter()).filter(|(a,b)|a!=b).count()<c.len());}
 #[test]fn e233r_shutter_invalidates_conservatively(){let mut s=Style::default();s.motion.shutter=1.;s.motion.temporal_samples=8;s.motion.layers.push(tile_layer("a",0.,0.));let a=Engine::graphic_keys(&s,15,512,256).unwrap();s.motion.layers[0].x=Scalar::Constant(0.1);let b=Engine::graphic_keys(&s,15,512,256).unwrap();assert!(a.iter().zip(b.iter()).all(|(a,b)|a!=b));}
}

#[cfg(test)]mod e234_budget_tests{
 use super::*;
 use douno_motion_graphics::{Layer,Scalar,Shape,Paint};
 fn spatial_style()->Style{
  let layer=Layer{id:"ring".into(),start:0,end:30,
   shape:Shape::WindingPath{contours:vec![vec![[-0.5,-0.5],[0.5,-0.5],[0.5,0.5],[-0.5,0.5]]]},
   paint:Paint::Solid{rgb:[1.;3]},x:Scalar::Constant(0.),y:Scalar::Constant(0.),
   width:Scalar::Constant(0.8),height:Scalar::Constant(0.8),rotation:Scalar::Constant(0.),opacity:Scalar::Constant(0.),blend:Default::default()};
  let mut s=Style::default();
  s.spatial_titles.push(spatial_title::Title::from_layers(&[layer.clone()],&spatial_title::Config::default(),[240,210,170],1000).unwrap());
  s.motion.layers=vec![layer];s
 }
 #[test]fn e234_peak_estimate_fits_observed_287_mib_budget(){
  // Regression: at 4K the old estimate charged 38 B/px (canvas+scratch+out)
  // plus a 48 B/px full-frame spatial transient = 309 MiB before residency,
  // against a 287 MiB budget, although no scratch/spatial buffer of that
  // size existed. The corrected peak includes residency and the spatial
  // draft growth, plus the engine's fixed 8 MiB allowance.
  let fixed=8*1024*1024u64;let budget=287*1024*1024u64;
  for (w,h) in [(1920usize,1080usize),(3840,2160)]{
   let plain=Style::default();let spatial=spatial_style();
   let growth=scene_extra(w,h,None,&spatial)-scene_extra(w,h,None,&plain);
   assert_eq!(growth,64*64*48+2*1024*1024,"spatial transient is tile-bounded at {w}x{h}");
   let peak=fixed+full_frame_bytes(w,h,&plain)+resident_extra(w,h)+growth;
   assert!(peak<=budget,"{w}x{h} peak {peak} over {budget}");
   // Committed spatial style: same total through the creation path.
   let committed=fixed+full_frame_bytes(w,h,&spatial)+resident_extra(w,h);
   assert_eq!(committed,peak);
  }
  let (w,h)=(3840usize,2160usize);let n=w as u64*h as u64;
  assert_eq!(full_frame_bytes(w,h,&Style::default()),n*22);
  assert_eq!(resident_extra(w,h),n*12+64*64*16+2040*320);
  // Scratch is charged exactly when an effect will allocate it.
  let blur=Style{blur:4.,..Default::default()};
  assert_eq!(full_frame_bytes(w,h,&blur),n*38);
 }
}

pub mod residencia;
pub mod programa_residente;
pub mod prediccion;
pub mod color_pro;
