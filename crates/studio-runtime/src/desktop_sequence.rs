//! PR-006: first desktop authoring surface over the single V2 journal.
//! V1 remains available as the compatibility workspace, not a mutable copy of V2.
use douno_studio::{self as studio,commands::{self,Action,Edit,Request,View},preview,Runner,Result};
use douno_core::project_v2::{Role,Source};
use eframe::egui::{self,Color32,RichText,Stroke,Vec2,Rect,Pos2};
use std::{path::PathBuf,sync::{mpsc,atomic::Ordering},time::{Duration,SystemTime,UNIX_EPOCH}};
#[cfg(test)] mod workflow_test;
mod conexiones_ui;
mod timeline;
mod fluidez;
mod viewport;
mod direct;
mod trial;
mod source;
mod library;
mod picker;
mod visuals;
mod room;
mod suite;
mod review;
mod review_file;
mod transport;
use room::Page;
mod inspector;
mod assembly;
mod tools;
mod trim;
mod nodes;
mod motion;
mod index;
mod cuts;
mod grade_controls;
mod studios;
mod color_layers;
mod mastering;
mod entrega_panel;
mod wheels;
mod organization;
mod escena3d;
mod motion_vfx_3d;
mod controles;
mod help;
const IRIS:Color32=Color32::from_rgb(166,160,244);
use studio::timeline_tracking::guided::{self,Seed};
use studio::typography::kinetic as kt;
use crate::desktop_luma::{components,shell};
enum Done { EntregaGui(studio::entrega_gui::ResumenEntregaGui,View), SavedVersion(u32,View), Restored(u32,studio::sequence_audio::Mix,View), Matched(String,studio::sequence_audio::Matched), ReviewEdit(View,u64,&'static str), Still(PathBuf), Narrated(View),#[cfg(feature="native-audio")] Scrub(studio::scrub::Prepared,View),Indexed(String,u64),Camera(String,String,douno_linear_render::layer_fx::Stabilizer), SyncReport(studio::organization::sync::Report), HdrScopes(crate::desktop_instruments::HdrReport), Batch(studio::cut_room::Imported),Peaks(i64,Vec<f32>,View),Heard(View),Reflow(View,Vec<studio::studio_tools::Cue>), Review(studio::rhythm::Review), Depth((usize,usize,Vec<Option<f64>>)), Copies(studio::studio_tools::Layers,View), Comparison(String), Kinetic(String,kt::Style,Vec<kt::AxisInfo>), RotoSeed(Seed), RotoDraft(studio::timeline_tracking::roto::Draft), PictureSaved, Seed(Seed),Follow(Request), Open(PathBuf,View,Result<Option<(u32,studio::sequence_audio::Mix)>>), Edited(View), Rendered(serde_json::Value,View), AudioExported(serde_json::Value,View), MixLoaded(studio::sequence_audio::Mix,View), MixSaved(View), Analyzed(String,studio::audio_intelligence::Advice), Auditioned(studio::audio_intelligence::Audition,View) }
#[derive(Clone)]
enum MixAction { Role(String,String), Version(Option<u32>), Match(i32), #[cfg(feature="native-audio")] Scrub,Measure, Listen(bool), RhythmCut(u8), Retime(u32,bool), Insert, Separate, Room, Wav, Video, Save, Load, Analyze, Audition, Reset, SaveCues }
struct Drag { edge:i8,end:i64, id:String, start:i64, track:String, destination:String, candidate:i64,origin_x:f32,valid:bool }
#[derive(Clone,Copy,PartialEq,Eq)]enum GraphicTool{Move,Scale,Rotate,Tilt,Depth}
pub(crate) fn supported_media_path(path:&std::path::Path)->bool{
 matches!(path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase().as_str(),
 "jpg"|"jpeg"|"png"|"wav"|"m4a"|"mp3"|"flac"|"aac"|"ogg"|"opus"|"mp4"|"mov"|"mkv"|"webm"|"avi"|"m4v")
}
fn stage_media(queue:&mut Vec<PathBuf>,files:Vec<PathBuf>)->bool{
 if files.len()>32usize.saturating_sub(queue.len()){return false}
 queue.extend(files);true
}
fn shift_pair(a:[i16;2],delta:i16,lo:i16,hi:i16)->[i16;2]{let d=delta.clamp(lo-a[0].min(a[1]),hi-a[0].max(a[1]));[a[0]+d,a[1]+d]}
struct EditReview {revision:u64,digest:String,at:u64,label:&'static str}
struct GraphicGesture{tool:GraphicTool,center:Pos2,id:String,revision:u64,frame:u64,original:kt::Style,origin:Pos2,position:[f64;2],last:Option<String>}
pub struct Workspace {
 // Espacio pintado Luma/DOUNO: mismo montaje, selección, cursor y
 // formularios; DOUNO solo revela lo experto. Se sincroniza con la
 // paleta de Controles · Buscar.
 espacio:douno_session::busqueda::Espacio,
 entrega:studio::entrega_gui::EleccionEntrega,
 entrega_resumen:Option<studio::entrega_gui::ResumenEntregaGui>,
 conexiones:Option<(String,studio::conexiones::Documento)>,
 room: room::Room,
 edit_review:Option<EditReview>,
 wide_layout:bool,
 ui_samples:crate::desktop_quality::Samples,
 scopes:crate::desktop_instruments::Scopes,
 scope_epoch:u64,
 hdr_scopes:crate::desktop_instruments::HdrDisplay,
 inspector_tab:crate::desktop_contextual::Section,
 aux_selection:Option<String>,
 #[cfg(feature="native-audio")] scrub:Option<studio::scrub::Session>,
 #[cfg(feature="native-audio")] native_av:Option<studio::native_av::Session>,
 layers:color_layers::Panel,grade_draft:grade_controls::Draft,
 scene_draft:grade_controls::SceneDraft,
 audio_edit:Option<(String,i64,i64,i64)>,
 #[cfg(feature="native-audio")] live_meter:Option<std::sync::Arc<studio::audio_meter::Meter>>,
 panel:inspector::Panel,escena3d:escena3d::Panel,ws_mv3d:motion_vfx_3d::Panel,controles:controles::Panel,ayuda:help::Panel,
 graphic_gesture:Option<GraphicGesture>,graphic_tool:GraphicTool,pick_scene:Option<std::sync::Arc<studio::graphic_pick::PickScene>>,
 style_template:Option<kt::Style>,new_title:String,new_title_frames:i64,title_timing:Option<(String,i64,i64)>,kinetic_edit:Option<(String,kt::Style,Vec<kt::AxisInfo>)>,title_edit:Option<(String,String,String)>,roto_first:u64,roto_end:u64,roto_seed:Option<(Seed,egui::TextureHandle)>,roto_points:Vec<[u32;2]>,roto_draft:Option<studio::timeline_tracking::roto::Draft>,roto_preview:Option<egui::TextureHandle>,roto_at:usize,roto_alpha:bool,roto_soft:bool,roto_reviewed:bool,
 indexed:Option<String>,ot_path:String,angle_len:i64,organization:organization::Panel,index:index::Index,cuts:cuts::Cuts,
 seed:Option<(Seed,egui::TextureHandle)>,proposal:Option<Request>,region_size:u32,
 pair:Option<trim::Pair>,trim_edges:bool,tools:tools::Tools,solo_video:Option<String>,
 strength:u32,max_jump:u32,
 media_path_input:String,
 source:String,v2:String,journal:String,output:String,deliver_pq:bool,pq:douno_linear_render::hdr_delivery::Settings,cache:PathBuf,
 mix_journal:Option<String>,cues_journal:Option<String>,stem:Option<String>,audio_output:String,audition_output:String,mix_path:String,audio_start:u64,audio_end:u64,mix:studio::sequence_audio::Mix,mix_report:Option<serde_json::Value>, mastering:mastering::Panel, advice:Option<(String,studio::audio_intelligence::Advice)>,voice_intent:bool,
 opened:Option<PathBuf>,view:Option<View>,selection:Option<String>,
 motion:studio::timeline_effects::Motion,frame:u64,zoom:f32,snap:bool,destination:String,start:i64,end:i64,new_track:String,delta:i64,
 mode:preview::Mode,full_resolution:bool,monitor:preview::Session,native_graphic:Option<preview::AsyncNativeGraphic>,hdr_status:String,texture:Option<egui::TextureHandle>,texture_rgb:Vec<u8>,texture_dims:[usize;2],upload_scratch:Vec<u8>,waiting:bool,shown:Option<u64>,
 work:Option<mpsc::Receiver<Result<Done>>>,runner:Runner,status:String,drag:Option<Drag>,indice:fluidez::Indice,saltados:u64,
}
impl Workspace {
 pub fn new(source:String,cache:PathBuf)->Self{
  let p=PathBuf::from(&source);
  Self{espacio:if std::env::var("EDIT_UI_ESPACIO").is_ok_and(|v|v.eq_ignore_ascii_case("douno")){douno_session::busqueda::Espacio::Douno}else{douno_session::busqueda::Espacio::Luma},entrega:Default::default(),entrega_resumen:None,conexiones:None,room:room::Room{suite:suite::Suite::load(&cache),..Default::default()},edit_review:None,wide_layout:false,ui_samples:Default::default(),scopes:Default::default(),scope_epoch:0,hdr_scopes:Default::default(),inspector_tab:crate::desktop_contextual::Section::Edit,aux_selection:None,#[cfg(feature="native-audio")] scrub:None,#[cfg(feature="native-audio")] native_av:None,layers:Default::default(),grade_draft:Default::default(),scene_draft:Default::default(),audio_edit:None,#[cfg(feature="native-audio")] live_meter:None,panel:Default::default(),escena3d:Default::default(),ws_mv3d:Default::default(),controles:Default::default(),ayuda:Default::default(),graphic_gesture:None,graphic_tool:GraphicTool::Move,pick_scene:None,style_template:None,new_title:"Nuevo título".into(),new_title_frames:90,title_timing:None,kinetic_edit:None,title_edit:None,roto_first:0,roto_end:1,roto_seed:None,roto_points:vec![],roto_draft:None,roto_preview:None,roto_at:0,roto_alpha:false,roto_soft:false,roto_reviewed:false,indexed:None,ot_path:p.with_extension("otio").to_string_lossy().into_owned(),angle_len:30,organization:Default::default(),index:Default::default(),cuts:Default::default(),seed:None,proposal:None,region_size:25,pair:None,trim_edges:false,tools:Default::default(),solo_video:None,strength:100,max_jump:15,media_path_input:String::new(),source,v2:p.with_extension("v2.json").to_string_lossy().into_owned(),journal:p.with_extension("journal").to_string_lossy().into_owned(),
  deliver_pq:false,pq:Default::default(),output:p.with_extension("sequence.mp4").to_string_lossy().into_owned(),mix_journal:None,cues_journal:None,stem:None,audio_output:p.with_extension("sequence.wav").to_string_lossy().into_owned(),audition_output:p.with_extension("ab.wav").to_string_lossy().into_owned(),mix_path:p.with_extension("mezcla.edit").to_string_lossy().into_owned(),audio_start:0,audio_end:1,mix:Default::default(),mix_report:None,mastering:Default::default(),advice:None,voice_intent:false,cache,opened:None,view:None,selection:None,motion:Default::default(),frame:0,zoom:2.,snap:true,destination:String::new(),start:0,end:0,new_track:"V2".into(),delta:1,
  mode:preview::Mode::Fast,full_resolution:false,monitor:preview::Session::new(),native_graphic:None,hdr_status:String::new(),texture:None,texture_rgb:vec![],texture_dims:[0,0],upload_scratch:vec![],waiting:false,shown:None,work:None,runner:Runner::default(),status:"Arrastra archivos o usa Importar para empezar.".into(),drag:None,indice:Default::default(),saltados:0}
 }
 fn task(&mut self,ctx:&egui::Context,f:impl FnOnce(Runner)->Result<Done>+Send+'static){
  #[cfg(feature="native-audio")] if self.native_av.is_some(){return}
  #[cfg(feature="native-audio")] {self.scrub=None;}
  if self.work.is_some(){return}self.room.player=None;self.room.error=None;self.room.notice=None;self.panel.desk.playing=None;if let Some(h)=&self.native_graphic{h.clear();}self.graphic_gesture=None;self.escena3d.limpiar();self.pick_scene=None;self.pair=None;self.monitor.clear();self.waiting=false;self.texture=None;self.texture_rgb=vec![];self.upload_scratch=vec![];self.shown=None;self.drag=None;
  self.runner=Runner::default();let r=self.runner.clone();let c=ctx.clone();let(tx,rx)=mpsc::channel();self.work=Some(rx);self.status="Procesando…".into();
  std::thread::spawn(move||{let _=tx.send(f(r));c.request_repaint();});
 }
 fn mix_key(mix:&studio::sequence_audio::Mix)->String{studio::key(&studio::mezcla_cues::mezcla_canonica(mix)).unwrap_or_default()}
 fn cues_key(shift:i64,cues:&[studio::studio_tools::Cue])->String{if cues.is_empty(){String::new()}else{studio::key(&studio::mezcla_cues::Cues::desde_panel(shift,cues)).unwrap_or_default()}}
 fn cues_actuales(&self)->Option<studio::mezcla_cues::Cues>{(!self.panel.cues.is_empty()).then(||studio::mezcla_cues::Cues::desde_panel(self.panel.shift,&self.panel.cues))}
 fn set_view(&mut self,v:View){
  self.layers.reload(&v);
  if self.edit_review.as_ref().is_some_and(|p|p.revision!=v.status.revision||p.digest!=v.status.document_sha256){self.edit_review=None;}
  let base=self.opened.as_deref().and_then(|p|p.parent()).unwrap_or_else(||std::path::Path::new("."));
  if let Err(e)=self.room.bin.refresh(&v,base).and_then(|_|self.index.refresh(&v)){self.room.error=Some(e.to_string());}
  if self.view.as_ref().is_none_or(|prev|prev.status.document_sha256!=v.status.document_sha256){
   self.tools.clear_selection();
   if self.view.as_ref().is_none_or(|prev|self.audio_end==prev.document.sequence.frames as u64){self.audio_end=v.document.sequence.frames as u64;}
  }
  if self.view.as_ref().is_some_and(|old|old.document.sequence.profile.fps!=v.document.sequence.profile.fps) {
   self.frame=0;
   self.audio_start=0;
   self.audio_end=v.document.sequence.frames.max(1) as u64;
   self.tools=Default::default();
   self.organization=Default::default();
   #[cfg(feature="native-audio")]
   { self.scrub=None; }
  }
  let nueva_secuencia=self.view.as_ref().is_none_or(|old|old.document.sequence.id!=v.document.sequence.id);
  if self.view.as_ref().is_some_and(|old|old.document.sequence.id!=v.document.sequence.id){self.room.review=Default::default();self.selection=None;self.aux_selection=None;self.solo_video=None;self.mix=Default::default();self.panel.cues.clear();self.panel.shift=0;self.panel.desk.history.clear();self.tools=Default::default();self.organization=Default::default();self.stem=None;self.frame=0;self.mix_journal=None;self.cues_journal=None;}
  self.scope_epoch=self.scope_epoch.wrapping_add(1);
  self.panel.desk.invalidate();
  // Mezcla y cues viven en el journal: al abrir/deshacer/rehacer se
  // adopta lo journalado exacto. Un ajuste aún sin guardar (sucio
  // frente a lo journalado) no se pisa con otra edición: se
  // journala al guardar, escuchar o exportar.
  match studio::mezcla_cues::mezcla(&v.document){
   Ok(mezcla_doc)=>{
    let clave_doc=mezcla_doc.as_ref().map(Self::mix_key);
    let limpia=nueva_secuencia||Self::mix_key(&self.mix)==self.mix_journal.clone().unwrap_or_else(||Self::mix_key(&studio::sequence_audio::Mix::default()));
    if limpia{self.mix=mezcla_doc.unwrap_or_default();}
    self.mix_journal=clave_doc;
   }
   Err(e)=>self.room.error=Some(format!("Mezcla journalada ilegible · {e}")),
  }
  match studio::mezcla_cues::cues(&v.document){
   Ok(cues_doc)=>{
    let clave_doc=cues_doc.as_ref().map(|c|Self::cues_key(c.shift,&c.a_panel()));
    let limpios=nueva_secuencia||Self::cues_key(self.panel.shift,&self.panel.cues)==self.cues_journal.clone().unwrap_or_default();
    if limpios{match cues_doc{Some(c)=>{self.panel.cues=c.a_panel();self.panel.shift=c.shift;}None=>{self.panel.cues.clear();self.panel.shift=0;}}}
    self.cues_journal=clave_doc;
   }
   Err(e)=>self.room.error=Some(format!("Cues journalados ilegibles · {e}")),
  }
  self.panel.hits.clear();self.panel.labels.clear();self.panel.depth=None;self.panel.layers=None;self.panel.report.clear();
  if let Some(h)=&self.native_graphic{h.clear();}self.graphic_gesture=None;self.escena3d.limpiar();self.pick_scene=None;
  let prior=self.kinetic_edit.take();
  self.frame=self.frame.min(v.document.sequence.frames.saturating_sub(1) as u64);
  let total=v.document.sequence.frames.max(1) as u64;self.audio_start=self.audio_start.min(total-1);self.audio_end=self.audio_end.clamp(self.audio_start+1,total);
  self.mix.strips.retain(|id,_|v.document.sequence.tracks.iter().filter(|t|t.role==Role::Dialogue).flat_map(|t|&t.items).any(|i|&i.id==id));
  self.mix.tracks.retain(|id,_|v.document.sequence.tracks.iter().any(|t|&t.id==id&&matches!(t.role,Role::Dialogue|Role::Music)));self.mix.dialogue_envelopes.retain(|id,_|v.document.sequence.tracks.iter().filter(|t|t.role==Role::Dialogue).flat_map(|t|&t.items).any(|i|&i.id==id));self.mix_report=None;self.advice=None;self.mastering.result=None;self.mastering.version=0;
  self.seed=None;self.proposal=None;self.title_timing=None;self.kinetic_edit=None;self.title_edit=None;self.roto_seed=None;self.roto_draft=None;self.roto_preview=None;self.roto_points.clear();self.roto_reviewed=false;self.view=Some(v);if let (Some((id,_,axes)),Some(v))=(prior,&self.view){if let Some(Edit::SetTitleStyle{style,..})=v.document.effects.get(&format!("title-style:{id}")).and_then(|e|serde_json::from_value::<Edit>(e.parameters.clone()).ok()){self.kinetic_edit=Some((id,style,axes));}}let previous=self.selection.clone();let aux=self.aux_selection.take();self.selection=None;self.grade_draft=Default::default();
  if let Some(id)=previous{self.select(id);}
  if let Some(id)=aux{self.select_aux(id);}
 }
 fn select(&mut self,id:String){
  self.aux_selection=None;self.audio_edit=None;self.grade_draft=Default::default();
  if let Some(v)=&self.view{
   if let Some((t,i))=v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video).find_map(|t|t.items.iter().find(|i|i.id==id).map(|i|(t,i))){
    self.motion=i.effects.iter().filter_map(|id|v.document.effects.get(id)).find_map(|fx|match serde_json::from_value::<Edit>(fx.parameters.clone()).ok(){Some(Edit::SetMotion{motion,..})=>Some(motion),_=>None}).unwrap_or_default();self.room.trial.saved=self.motion.clone();self.room.trial.before=false;self.destination=t.id.clone();self.start=i.timeline.start.ticks;self.end=i.timeline.end_exclusive.ticks;self.selection=Some(id);return
   }
  }
  self.selection=None;
 }
 // Audio and graphics use their own IDs. The video owner is only a context
 // reference for existing title commands, not the highlighted timeline selection.
 fn select_aux(&mut self,id:String)->Option<String>{
  let v=self.view.as_ref()?;
  let (t,i)=v.document.sequence.tracks.iter().find_map(|t|t.items.iter().find(|i|i.id==id).map(|i|(t,i)))?;
  let range=(i.timeline.start.ticks,i.timeline.end_exclusive.ticks);
  match t.role{
   Role::Dialogue|Role::Music=>{
    self.selection=None;self.kinetic_edit=None;self.panel.desk.live=false;self.panel.desk.playing=None;self.grade_draft=Default::default();
    self.audio_start=range.0.max(0)as u64;self.audio_end=range.1.max(range.0+1)as u64;self.audio_edit=Some((t.id.clone(),range.0,range.1-range.0,i.source_range.start.ticks));self.aux_selection=Some(id);None
   }
   Role::Graphics=>{
    let Source::Composition(c)=&i.source else{return None};let owner=v.document.sequence.compositions.get(c)?.owner.clone();let locked=i.locked;
    if self.kinetic_edit.as_ref().is_some_and(|k|k.0!=id){self.kinetic_edit=None;self.panel.desk.live=false;self.panel.desk.playing=None;}
    self.select(owner);if self.selection.is_none(){return None}
    self.aux_selection=Some(id.clone());self.inspector_tab=crate::desktop_contextual::Section::Graphics;
    (!locked).then_some(id)
   }
   _=>None
  }
 }
 fn request(&mut self,ctx:&egui::Context){
  self.room.trial.reference=None;
  self.room.trial.reference_pixels=None;
  self.room.trial.clean=false;
  if self.room.trial.shown.take().is_some(){self.scope_epoch=self.scope_epoch.wrapping_add(1);}
  if self.scene_draft.invalidate_preview(){if let Some(h)=&self.native_graphic{h.clear();}self.hdr_status.clear();}
  #[cfg(feature="native-audio")] if self.native_av.is_some(){return}
  if self.work.is_some(){return}
  if let (Some(j),Some(v))=(&self.opened,&self.view){
   if !v.document.has_picture(){self.texture=None;self.texture_rgb.clear();self.shown=None;self.waiting=false;return}
   #[cfg(feature="native-audio")]
   if let Some(s)=&mut self.scrub{if let Err(e)=s.seek(self.frame,&v.status.document_sha256,&self.mix){self.scrub=None;self.status=e.to_string();}}
   if let Some(track)=&self.solo_video{if v.document.sequence.tracks.iter().any(|t|t.role==Role::Video&&t.id==*track){self.monitor.request_video_solo(j.clone(),v.status.revision,v.status.document_sha256.clone(),self.frame,track.clone());self.waiting=true;ctx.request_repaint_after(Duration::from_millis(16));return}else{self.solo_video=None;}}
   if self.panel.desk.live{
    if let Some((id,s,_))=&self.kinetic_edit{
     if s.valid()&&v.document.sequence.tracks.iter().flat_map(|t|&t.items).any(|t|t.id==*id&&(t.timeline.start.ticks..t.timeline.end_exclusive.ticks).contains(&(self.frame as i64))){
      self.room.trial.clean=false;match self.monitor.request_graphic_draft_resolution(j.clone(),v.status.revision,v.status.document_sha256.clone(),self.frame,id.clone(),s.clone(),preview::Mode::Fast,false){
       Ok(())=>{self.waiting=true;ctx.request_repaint_after(Duration::from_millis(16));return},Err(e)=>{self.status=e.to_string();return}
      }
     }
    }
   }
   self.room.trial.clean=true;
   self.monitor.request_indexed(j.clone(),v.status.revision,v.status.document_sha256.clone(),self.frame,self.mode,self.full_resolution&&self.mode!=preview::Mode::Proof,self.indexed.as_ref()==Some(&v.status.document_sha256));
   // Prefetch predictivo del siguiente fotograma (reproducción y
   // scrub hacia adelante): caché acotada, prioridad a lo real.
   if self.frame+1 < v.document.sequence.frames as u64 {
    self.monitor.prefetch_indexed(j.clone(),v.status.revision,v.status.document_sha256.clone(),self.frame+1,self.mode,self.full_resolution&&self.mode!=preview::Mode::Proof,self.indexed.as_ref()==Some(&v.status.document_sha256));
   }
   self.waiting=true;ctx.request_repaint_after(Duration::from_millis(16));
  }
 }
 fn edit(&mut self,ctx:&egui::Context,change:Action){
  let (Some(dir),Some(v))=(&self.opened,&self.view) else{return};
  let dir=dir.clone();let expected_revision=v.status.revision;
  let mut change=change;
  let mut reflow=None;
  if let Action::Edit{ops}=&change{if let [Edit::Assembly{remove,..}]=ops.as_slice(){if !remove.is_empty(){
   match studio::assistant_edit::remap(&self.panel.cues,self.panel.shift,remove){
    Ok(c)=>{reflow=Some(c);},Err(e)=>{self.status=e.to_string();return}
   }
  }}}
  // Los cues remapeados por el assembly entran en la MISMA
  // transacción: deshacer restaura montaje y subtítulos exactos.
  if let Some(c)=&reflow{
   if let Action::Edit{ops}=&mut change{
    let cues=(!c.is_empty()).then(||serde_json::to_value(studio::mezcla_cues::Cues::desde_panel(0,c)).ok()).flatten();
    if v.document.settings.get(studio::mezcla_cues::CUES_KEY).cloned()!=cues{
     ops.push(Edit::SetSubtitleCues{cues});
    }
   }
  }
  let request_id=format!("ui-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos());
  self.task(ctx,move|r|{if r.cancel.load(Ordering::Relaxed){return Err("Cancelled".into())}let request=Request{expected_revision,request_id,change};commands::preview(&dir,&request)?;if r.cancel.load(Ordering::Relaxed){return Err("Cancelled".into())}commands::commit(&dir,request)?;let v=commands::view(&dir)?;Ok(if let Some(c)=reflow{Done::Reflow(v,c)}else{Done::Edited(v)})});
 }
 fn poll(&mut self,ctx:&egui::Context){
  if let Some(res)=self.work.as_ref().map(|r|r.try_recv()){
   match res{
    Ok(v)=>{self.work=None;match v{
     Ok(Done::HdrScopes(report))=>{self.hdr_scopes.install(ctx,report);self.status="Captura PQ10 analizada".into();self.request(ctx);}
     Ok(Done::Kinetic(id,s,axes))=>{self.kinetic_edit=Some((id,s,axes));self.status="Estilo tipográfico preparado".into();self.request(ctx);}
     Ok(Done::RotoSeed(s))=>{let t=ctx.load_texture("roto-source",egui::ColorImage::from_rgb([s.w,s.h],&s.rgb),Default::default());self.roto_seed=Some((s,t));self.roto_points.clear();self.roto_draft=None;self.roto_preview=None;self.roto_reviewed=false;self.status="Marca el contorno del sujeto".into();}
     Ok(Done::RotoDraft(d))=>{self.panel.issues=studio::studio_tools::mask_review(&d.masks);self.roto_at=0;self.roto_alpha=false;self.roto_reviewed=false;self.roto_preview=d.overlay(0,false).ok().map(|rgb|ctx.load_texture("roto-preview",egui::ColorImage::from_rgb([d.width,d.height],&rgb),Default::default()));self.status=format!("{} cuadros calculados · {} ms · revisa antes de aplicar",d.count,d.elapsed_ms);self.roto_draft=Some(d);}
     #[cfg(feature="native-audio")]
     Ok(Done::Scrub(pcm,v))=>{self.set_view(v);match pcm.start(self.frame){Ok(s)=>{self.scrub=Some(s);self.status="Escucha activa dentro del intervalo preparado".into();},Err(e)=>self.status=e.to_string()}self.request(ctx);}
     Ok(Done::Indexed(hash,bytes))=>{self.indexed=Some(hash);self.mode=preview::Mode::Fast;self.full_resolution=false;self.status=format!("Proxies verificados · {} MiB",bytes/1048576);self.request(ctx);}
     Ok(Done::Still(p))=>{self.room.notice=Some(format!("Fotograma guardado · {}",p.display()));self.request(ctx);}
     Ok(Done::PictureSaved)=>self.status="Cortes de imagen exportados".into(),
     Ok(Done::Camera(id,digest,stab))=>{if self.selection.as_ref()==Some(&id)&&self.view.as_ref().is_some_and(|v|v.status.document_sha256==digest){self.motion.stabilization=Some(stab);self.status="Estabilización lista · pulsa Aplicar al clip".into();}else{self.status="Cambió la selección o la revisión".into();}}
     Ok(Done::Seed(s))=>{let texture=ctx.load_texture("source-pick",egui::ColorImage::from_rgb([s.w,s.h],&s.rgb),Default::default());self.seed=Some((s,texture));self.proposal=None;self.status="Elige un detalle en la imagen de origen".into();}
     Ok(Done::Follow(q))=>{self.proposal=Some(q);self.status="Trayectoria calculada. Confirma para aplicar.".into();}
     Ok(Done::Open(path,v,restored))=>{self.edit_review=None;let staged=if self.opened.is_none(){std::mem::take(&mut self.panel.desk.queue)}else{Vec::new()};self.room.player=None;self.room.review=Default::default();self.room.bin=Default::default();if !staged.is_empty(){self.room.suite.page(Page::Edit).library=true;}self.room.source=Default::default();self.room.page=Page::Edit;self.room.pane=0;self.room.fit=true;self.index=Default::default();self.room.assume=false;
      self.inspector_tab=crate::desktop_contextual::Section::Edit;
      self.layers.open=false;self.journal=path.to_string_lossy().into_owned();
      self.output=path.with_extension("sequence.mp4").to_string_lossy().into_owned();
      self.ot_path=path.with_extension("otio").to_string_lossy().into_owned();
      self.deliver_pq=false;self.pq=Default::default();self.panel=inspector::Panel{cut:self.panel.cut,..Default::default()};self.panel.load_preferences();self.panel.desk.ingest=!staged.is_empty();self.panel.desk.queue=staged;self.tools=Default::default();self.organization=Default::default();self.stem=None;self.solo_video=None;self.audio_start=0;self.audio_end=v.document.sequence.frames.max(1) as u64;self.mix=Default::default();self.audio_output=path.with_extension("sequence.wav").to_string_lossy().into_owned();self.audition_output=path.with_extension("ab.wav").to_string_lossy().into_owned();self.mix_path=path.with_extension("mezcla.edit").to_string_lossy().into_owned();self.opened=Some(path);self.view=None;self.mix_journal=None;self.cues_journal=None;self.selection=None;self.aux_selection=None;self.audio_edit=None;self.scene_draft=Default::default();self.kinetic_edit=None;self.frame=0;self.set_view(v);self.workspace(Page::Edit);self.status="Montaje abierto".into();
      match restored{
       // La mezcla que manda es la journalada (adoptada en
       // set_view); las versiones en archivo son snapshots: solo se
       // adoptan al restaurarlas, y al hacerlo se journalan.
       Ok(Some((n,_)))=>{self.mastering.version=n;if self.mix_journal.is_none(){self.status=format!("Montaje abierto · hay {n} mezcla(s) en versiones: restáurala desde Versiones para journalarla");}}
       Err(e)=>self.room.error=Some(format!("Montaje abierto sin versiones de mezcla · {e}")),
       _=>()
      }
      self.request(ctx);}
     Ok(Done::Reflow(v,c))=>{self.set_view(v);self.panel.cues=c;self.panel.shift=0;self.cues_journal=(!self.panel.cues.is_empty()).then(||Self::cues_key(0,&self.panel.cues));self.panel.page=0;self.status="Montaje y frases ajustados".into();self.request(ctx);}
     Ok(Done::Narrated(v))=>{self.set_view(v);self.request(ctx);self.status="Voz disponible en la bandeja de medios".into();}
     Ok(Done::Batch(b))=>self.install_batch(ctx,b),
     Ok(Done::Heard(v))=>{self.set_view(v);self.status="Escucha terminada".into();self.request(ctx);}
     Ok(Done::Peaks(a,p,v))=>{self.set_view(v);self.panel.desk.origin=a;self.panel.desk.peaks=p;self.panel.desk.reset_pauses();self.status="Revisa las pausas en Montaje por voz y ritmo".into();self.request(ctx);}
     Ok(Done::SyncReport(report))=>{self.organization.report=Some(report);self.status="Sincronización analizada · revisa el resultado".into();self.request(ctx);}
     Ok(Done::ReviewEdit(v,at,label))=>{let at=at.min(v.document.sequence.frames.saturating_sub(1) as u64);self.set_view(v);self.workspace(Page::Edit);self.room.source.active=false;self.room.suite.page(Page::Edit).pair=false;self.solo_video=None;self.frame=at;self.room.trial.before=false;self.edit_review=self.view.as_ref().map(|v|EditReview{revision:v.status.revision,digest:v.status.document_sha256.clone(),at,label});self.status="Edición guardada · revisa el resultado en Programa".into();self.request(ctx);}
     Ok(Done::Edited(v))=>{self.set_view(v);if let Some(id)=self.room.pending.take(){self.select_placed(id);}self.status="Cambio guardado".into();self.request(ctx);}
     Ok(Done::EntregaGui(resumen,v))=>{self.set_view(v);self.status=resumen.titular.clone();self.room.notice=Some(resumen.titular.clone());self.entrega_resumen=Some(resumen);self.request(ctx);}
     Ok(Done::Rendered(v,view))=>{self.set_view(view);if v["audio_provider"]=="native_range_graph"{self.mix_report=Some(v["native_mix"].clone());}self.room.notice=Some(format!("Video exportado · {} cuadros · {} · subtítulos {} · {}",v["frames"],if v["hdr_settings"].is_null(){"SDR Rec.709"}else{"HDR PQ 10 bits"},v["subtitulos"]["ruta"].as_str().unwrap_or("sin pista"),self.output));self.request(ctx);}
     Ok(Done::AudioExported(v,view))=>{self.set_view(view);self.room.notice=Some(format!("WAV exportado · revisión {} · {} muestras",v["revision"],v["mix"]["frames"]));self.mix_report=Some(v);self.request(ctx);}
     Ok(Done::SavedVersion(n,v))=>{self.set_view(v);self.mastering.version=n;self.status=format!("Mezcla {n} guardada en este montaje");self.request(ctx);}
     Ok(Done::Restored(n,m,v))=>{self.set_view(v);self.restored_mix(n,m);self.request(ctx);}
     Ok(Done::Matched(k,m))=>{self.accept_match(k,m);self.request(ctx);}
     Ok(Done::MixLoaded(m,v))=>{self.set_view(v);self.mix=m;self.mix_report=None;self.status="Perfil de mezcla cargado".into();self.request(ctx);}
     Ok(Done::Copies(layers,v))=>{self.set_view(v);self.panel.layers=Some(layers);self.status="Elige las pistas que deseas añadir en el mezclador.".into();}
     Ok(Done::Depth(d))=>{self.panel.depth=Some(d);self.status="Mapa de profundidad listo".into();}
     Ok(Done::Review(studio::rhythm::Review::Speech(c)))=>{self.panel.desk.invalidate();self.panel.cues=c;self.panel.shift=0;self.panel.page=0;self.panel.note.clear();self.status="Transcripción guardada en el montaje · abre Subtítulos para revisarla".into();self.journalar_mezcla_cues(ctx);}
     Ok(Done::Review(studio::rhythm::Review::Hits(h)))=>{self.status=format!("{} golpes detectados · revisa Ritmo de la mezcla",h.len());self.panel.hits=h;self.panel.threshold=self.panel.threshold.max(2.);self.panel.labels.clear();self.panel.desk.plan=None;}
     Ok(Done::Comparison(report))=>{self.panel.report=report;self.status="Comparación lista".into();}
     Ok(Done::MixSaved(v))=>{self.set_view(v);self.status="Perfil de mezcla guardado y mezcla journalada".into();self.request(ctx);}
     Ok(Done::Analyzed(k,a))=>{self.advice=Some((k,a));self.status="Análisis acústico completado; revisa la propuesta".into();self.request(ctx);}
     Ok(Done::Auditioned(a,v))=>{self.set_view(v);self.status=format!("A/B WAV exportado · A {:.2} / B {:.2} dBFS RMS · pico {:.2} dBFS",a.matched_rms_a_dbfs,a.matched_rms_b_dbfs,a.peak_dbfs);self.request(ctx);}
     Err(e)=>{self.room.pending=None;self.room.error=Some(e.to_string());self.status="Revisa la operación".into();self.request(ctx);},
    }}
    Err(mpsc::TryRecvError::Disconnected)=>{self.work=None;self.status="Worker detenido".into();}
    Err(mpsc::TryRecvError::Empty)=>ctx.request_repaint_after(Duration::from_millis(50)),
   }
  }
  if let Some(result)=self.monitor.take(){
   self.waiting=false;
   match result{
    Ok(f) if f.frame==self.frame && f.rgb.len()==f.width*f.height*3=>{
     if let (Some(t),Some(original))=(&self.texture,&self.room.trial.reference){
      if t.id()==original.id(){
       self.room.trial.reference_pixels=Some((self.texture_dims,std::mem::take(&mut self.texture_rgb)));
       self.texture=None;
      }
     }
     let dims=[f.width,f.height];if let Some(t)=&mut self.texture{if dims==self.texture_dims{match studio::preview_upload::plan(&self.texture_rgb,&f.rgb,f.width,f.height){studio::preview_upload::Upload::Full=>t.set(egui::ColorImage::from_rgb(dims,&f.rgb),egui::TextureOptions::LINEAR),studio::preview_upload::Upload::Regions(regions)=>{for r in regions{studio::preview_upload::pack(&f.rgb,f.width,r,&mut self.upload_scratch);t.set_partial([r.x,r.y],egui::ColorImage::from_rgb([r.w,r.h],&self.upload_scratch),egui::TextureOptions::LINEAR);}}}}else{t.set(egui::ColorImage::from_rgb(dims,&f.rgb),egui::TextureOptions::LINEAR);}}else{self.texture=Some(ctx.load_texture("sequence-monitor",egui::ColorImage::from_rgb(dims,&f.rgb),egui::TextureOptions::LINEAR));}self.texture_rgb=f.rgb;self.texture_dims=dims;self.scope_epoch=self.scope_epoch.wrapping_add(1);
     self.pick_scene=f.pick;self.shown=Some(f.frame);self.status=format!("Cuadro {} · {} × {}",f.frame,f.width,f.height);
     if self.graphic_gesture.is_none()&&self.panel.sample(f.queue_to_ready_ms)&&self.full_resolution&&self.mode!=preview::Mode::Proof{
      self.full_resolution=false;self.status="Vista aligerada para los próximos cuadros. Exportación sin cambios.".into();self.panel.slow=0;
     }
    }
    Ok(_)=>{},Err(e) if self.room.trial.shown.is_some()=>{
     self.room.trial.before=true;self.room.error=Some(format!("No se pudo mostrar el ajuste. {e}"));self.request(ctx);
    },Err(e)=>{self.room.player=None;self.room.notice=None;self.panel.desk.playing=None;if self.graphic_gesture.is_none(){self.texture=None;self.texture_rgb=vec![];self.upload_scratch=vec![];self.shown=None;}self.status=e.to_string();}
   }
  }
  self.hdr_scopes.poll_resident(ctx);
  if let Some(h)=&self.native_graphic{if let Some(result)=h.take(){self.hdr_status=match result{Ok(value)=>{self.hdr_scopes.queue_resident(ctx,&value);"HDR: borrador enviado a superficie nativa (Present, no medición física)".into()},Err(e)=>format!("HDR: {e}")};}if self.graphic_gesture.is_some()||self.waiting||h.pending(){ctx.request_repaint_after(Duration::from_millis(16));}}
  if self.waiting{ctx.request_repaint_after(Duration::from_millis(16));}
 }
 fn open(&mut self,ctx:&egui::Context,create:bool){
  let source=PathBuf::from(&self.source);let v2=PathBuf::from(&self.v2);let j=PathBuf::from(&self.journal);
  self.task(ctx,move|r|{if r.cancel.load(Ordering::Relaxed){return Err("Cancelled".into())}if create{studio::migration::migrate(&source,&v2)?;commands::init(&v2,&j)?;}let j=std::fs::canonicalize(j)?;let v=commands::view(&j)?;let mix=studio::sequence_audio::restore_version(&j,&v,None);Ok(Done::Open(j,v,mix))});
 }
 /// Guarda mezcla+cues actuales en el journal (una transacción si
 /// cambiaron) y refresca la vista: deshacer los revierte exactos.
 fn journalar_mezcla_cues(&mut self,ctx:&egui::Context){
  let Some(j)=self.opened.clone() else{return};
  let mix=self.mix.clone();let cues=self.cues_actuales();
  self.task(ctx,move|r|{r.check()?;studio::mezcla_cues::journalar(&j,&mix,cues.as_ref())?;Ok(Done::Edited(commands::view(&j)?))});
 }
 fn export_mix(&mut self,ctx:&egui::Context,video:bool,copy:Option<bool>){
  let (Some(j),Some(v))=(&self.opened,&self.view) else{return};
  // Exportar/escuchar journala primero mezcla+cues: el MP4/WAV sale
  // de la mezcla journalada (con subtítulos mov_text) y deshacer
  // revierte también ese guardado.
  let mut mix=self.mix.clone();if copy.is_none(){for t in mix.tracks.values_mut(){t.solo=false;}}
  let cues=self.cues_actuales();
  let j=j.clone();let cache=self.cache.clone();let blocks=cache.with_extension("mix-blocks");
  if video{
   let out=PathBuf::from(&self.output);
   let hdr=self.deliver_pq.then(||self.pq.clone());
   self.task(ctx,move|r|{
    let status=studio::mezcla_cues::journalar(&j,&mix,cues.as_ref())?;
    let expected=(status.revision,status.document_sha256.clone());
    let mut mix=mix;mix.expected_revision=Some(status.revision);mix.expected_document_sha256=Some(status.document_sha256);
    let report=studio::sequence::render_program(&j,&out,&cache,&r,2048,&mix,&blocks,256,hdr.as_ref(),expected)?;
    Ok(Done::Rendered(report,commands::view(&j)?))
   });
  }else{
   let total=v.document.sequence.frames.max(1) as u64;let start=self.audio_start.min(total-1);let end=self.audio_end.clamp(start+1,total);
   let Ok((first,count))=studio::editorial::audio_range(&v.document,start,end) else {self.status="Intervalo de audio inválido".into();return};
   if let Some(room)=copy {
    if count>48000*if room{30}else{1800}{
     self.status=if room{"Selecciona hasta 30 segundos de diálogo."}else{"Selecciona hasta 30 minutos."}.into();
     return;
    }
    self.task(ctx,move|r|{
     let status=studio::mezcla_cues::journalar(&j,&mix,cues.as_ref())?;
     let mut mix=mix;mix.expected_revision=Some(status.revision);mix.expected_document_sha256=Some(status.document_sha256.clone());
     let path=studio::audio_copies(&j,&cache,first,count,&mix,room,&r)?;
     Ok(Done::Copies(studio::studio_tools::Layers::read(&path,status.revision,status.document_sha256,start as i64,end as i64)?,commands::view(&j)?))
    });
    return;
   }
   mix.stem_role=self.stem.clone();let out=PathBuf::from(&self.audio_output);
   self.task(ctx,move|r|{
    let status=studio::mezcla_cues::journalar(&j,&mix,cues.as_ref())?;
    let mut mix=mix;mix.expected_revision=Some(status.revision);mix.expected_document_sha256=Some(status.document_sha256);
    let report=studio::sequence_audio::render_wav(&j,&out,&cache,first,count,&mix,&r,2048,&blocks,256)?;
    Ok(Done::AudioExported(report,commands::view(&j)?))
   });
  }
 }
 fn mixer(&mut self,ui:&mut egui::Ui,busy:bool)->Option<MixAction>{
  let Some(v)=&self.view else{return None};
  let total=v.document.sequence.frames.max(1) as u64;
  let ids:Vec<_>=v.document.sequence.tracks.iter().filter(|t|matches!(t.role,Role::Dialogue|Role::Music)).map(|t|(t.id.clone(),t.role==Role::Music)).collect();
  let linked=self.aux_selection.as_ref().filter(|id|v.document.sequence.tracks.iter().filter(|t|t.role==Role::Dialogue).flat_map(|t|&t.items).any(|i|&i.id==*id)).cloned().or_else(||self.selection.as_ref().and_then(|id|v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|i|&i.id==id))
    .and_then(|item|item.linked_group.as_ref()).and_then(|group|v.document.sequence.tracks.iter().filter(|t|t.role==Role::Dialogue).flat_map(|t|&t.items).find(|i|i.linked_group.as_ref()==Some(group))).map(|i|i.id.clone()));
  let mut action=None;
  if crate::desktop_ui::enabled(){
   #[cfg(feature="native-audio")] Self::live_meter_ui(ui,self.live_meter.as_deref());
   #[cfg(not(feature="native-audio"))] Self::live_meter_ui(ui);
  }
  // Medidores individuales: bloque preparado en vivo si hay
  // escucha nativa; si no, picos de la última entrega (declarado).
  let mut meters:std::collections::BTreeMap<String,(f64,f64)>=Default::default();
  let mut meters_live=false;
  #[cfg(feature="native-audio")]
  if let Some(m)=self.live_meter.as_deref(){if let Some(prep)=m.prepared(){if let Some(b)=prep.timeline.at_submitted(m.submitted()){meters_live=true;for (label,val) in prep.tracks.iter().zip(&b.tracks).chain(prep.buses.iter().zip(&b.buses)){meters.insert(label.clone(),(val[0] as f64,val[1] as f64));}}}}
  if meters.is_empty(){if let Some(r)=&self.mix_report{for key in ["track_meters","bus_meters"]{if let Some(list)=r["mix"][key].as_array(){for meter in list{if let (Some(id),Some(peak))=(meter["id"].as_str(),meter["peak"].as_f64()){let label=r["track_map"].as_array().and_then(|a|a.iter().find(|x|x["graph_id"].as_str()==Some(id))).and_then(|x|x["journal_track"].as_str()).unwrap_or(id);meters.insert(label.to_string(),(peak,meter["rms"].as_f64().unwrap_or(0.)));}}}}}}
  let fps=v.document.sequence.profile.fps;
  let total_samples=(total as f64*48000.*fps.den as f64/fps.num.max(1) as f64).round() as u64;
  egui::CollapsingHeader::new("Mezclador").default_open(true).show(ui,|ui|{
   ui.add_enabled_ui(!busy,|ui|{
    action=self.mastering.show(ui,&mut self.mix);
    ui.horizontal_wrapped(|ui|{
     if ui.button("Restablecer mezcla").clicked(){action=Some(MixAction::Reset);}
     ui.label("Salida");
     if ui.selectable_label(!self.mix.es_51(),"Estéreo").clicked(){self.mix.master_layout=Some("stereo".into());}
     if ui.selectable_label(self.mix.es_51(),"5.1").on_hover_text("Diálogo al centro; música/efectos a laterales y LFE por cruce 120 Hz; QC por canal en la entrega").clicked(){self.mix.master_layout=Some("5.1".into());}
    });
    // Faders verticales con medidor individual; scroll horizontal
    // propio para que muchas pistas no corten la superficie.
    egui::ScrollArea::horizontal().id_salt("audio-faders-scroll").show(ui,|ui|{
     ui.horizontal(|ui|{
      studios::vertical_fader(ui,"Máster",&mut self.mix.master_gain,meters.get("master").copied());
      studios::vertical_fader(ui,"Diálogo",&mut self.mix.dialogue_bus_gain,meters.get("dialogue").copied());
      let default_music=v.document.settings["music_gain"].as_f64().unwrap_or(0.22);
      let mut music=self.mix.music_bus_gain.unwrap_or(default_music);
      if studios::vertical_fader(ui,"Música",&mut music,meters.get("music").copied()){self.mix.music_bus_gain=Some(music);}
      for (id,is_music) in &ids{
       let meter=meters.get(id).copied();
       let t=self.mix.tracks.entry(id.clone()).or_default();
       ui.vertical(|ui|{
        studios::vertical_fader(ui,&format!("{} · {}",id,if *is_music{"Mús"}else{"Diá"}),&mut t.gain,meter);
        ui.add(egui::Slider::new(&mut t.balance,-1.0..=1.0).text("Bal"));
        ui.horizontal(|ui|{ui.checkbox(&mut t.mute,"M");ui.checkbox(&mut t.solo,"S");});
       });
      }
     });
    });
    ui.small(if meters_live{"Medidores del bloque preparado en posición enviada (post-fader)"}else if meters.is_empty(){"Sin medidores todavía: escucha o exporta para medir por pista/bus"}else{"Medidores de la última entrega, no monitor en vivo"});
    ui.collapsing("Buses, envíos, restauración y automatización",|ui|{
     studios::grafo_panel(ui,&mut self.mix,total_samples);
    });
    if let Some(id)=&linked{
     ui.separator();ui.label("Ganancia del clip");
     if let Some(role)=self.index.audio_bus(ui,id){action=Some(MixAction::Role(id.clone(),role));}
     let e=self.mix.dialogue_envelopes.entry(id.clone()).or_insert(studio::sequence_audio::Envelope{start:1.,end:1.});
     ui.add(egui::Slider::new(&mut e.start,0.0..=2.0).text("Inicio"));
     ui.add(egui::Slider::new(&mut e.end,0.0..=2.0).text("Final"));
     ui.small("Interpolación lineal durante el clip.");
     ui.collapsing("Nivel, paneo y fundidos del clip",|ui|{
       use studio::strip::{Law,Shape};
       let mut c=self.mix.strips.get(id).copied().unwrap_or_default();
       let mut db=c.db_tenths as f32/10.;
       if ui.add(egui::Slider::new(&mut db,-96.0..=12.0).suffix(" dB")).changed(){c.db_tenths=(db*10.).round() as i16;}
       ui.add(egui::Slider::new(&mut c.pan,-1000..=1000).text("Pan"));
       ui.horizontal_wrapped(|ui|{for (law,label) in [(Law::Stereo,"Balance"),(Law::Power,"−3 dB"),(Law::Mid,"−4.5 dB"),(Law::Deep,"−6 dB")]{ui.selectable_value(&mut c.law,law,label);}});
       for (j,label) in ["Entrada","Salida"].iter().enumerate(){ui.push_id(j,|ui|{
         ui.add(egui::Slider::new(&mut c.fade_ms[j],0..=60000).logarithmic(true).text(*label).suffix(" ms"));
         ui.horizontal_wrapped(|ui|{for (shape,label) in [(Shape::Linear,"Lineal"),(Shape::Power,"Potencia"),(Shape::Smooth,"S"),(Shape::Exponential,"Exponencial")]{ui.selectable_value(&mut c.shape[j],shape,label);}});
       });}
       ui.checkbox(&mut c.micro,"Microfundidos de 5 ms en cortes");
       if ui.small_button("Restablecer canal").clicked(){c=Default::default();}
       if c==Default::default(){self.mix.strips.remove(id);}else{self.mix.strips.insert(id.clone(),c);}
     });
    }
    ui.separator();
    ui.collapsing("DSP de máster",|ui|{
     if ui.button("Preset voz clara").clicked(){let dialog=self.mix.dsp.dialogue;self.mix.dsp=studio::audio_dsp::Settings::dialogue_preset();self.mix.dsp.dialogue=dialog;}
     if ui.button("Desactivar DSP").clicked(){self.mix.dsp=Default::default();}
     let d=&mut self.mix.dsp;
     ui.checkbox(&mut d.eq_enabled,"Ecualizador paramétrico");
     ui.add_enabled_ui(d.eq_enabled,|ui|{
      let mut hp=d.highpass_hz.is_some();
      if ui.checkbox(&mut hp,"Pasa-altos").changed(){d.highpass_hz=hp.then_some(75.);}
      if let Some(hz)=&mut d.highpass_hz{ui.add(egui::Slider::new(hz,20.0..=500.0).logarithmic(true).suffix(" Hz"));}
      for (i,b) in d.bands.iter_mut().enumerate(){
       ui.label(format!("Banda {}",i+1));
       use studio::audio_dsp::Filter::*;
       ui.push_id(i,|ui|ui.horizontal_wrapped(|ui|{for (kind,label) in [(Bell,"Campana"),(HighPass,"Pasa altos"),(LowPass,"Pasa bajos"),(HighShelf,"Estante alto"),(LowShelf,"Estante bajo"),(Notch,"Muesca")]{ui.selectable_value(&mut d.filters[i],kind,label);}}));
       ui.add(egui::Slider::new(&mut b.hz,20.0..=20000.0).logarithmic(true).suffix(" Hz"));
       ui.add(egui::Slider::new(&mut b.q,0.25..=12.0).logarithmic(true).text("Q"));
       if matches!(d.filters[i],Bell|LowShelf|HighShelf){ui.add(egui::Slider::new(&mut b.db,-18.0..=18.0).suffix(" dB"));}
      }
     });
     if d.eq_enabled{studios::eq_editor(ui,d);}
     let c=&mut d.compressor;ui.checkbox(&mut c.enabled,"Compresor estéreo");
     ui.add_enabled_ui(c.enabled,|ui|{
      ui.add(egui::Slider::new(&mut c.threshold_db,-60.0..=0.0).text("Umbral dB"));
      ui.add(egui::Slider::new(&mut c.ratio,1.0..=20.0).text("Ratio"));
      ui.add(egui::Slider::new(&mut c.knee_db,0.0..=24.0).text("Knee dB"));
      ui.add(egui::Slider::new(&mut c.attack_ms,0.1..=200.0).logarithmic(true).text("Ataque ms"));
      ui.add(egui::Slider::new(&mut c.release_ms,5.0..=2000.0).logarithmic(true).text("Release ms"));
      ui.add(egui::Slider::new(&mut c.makeup_db,-12.0..=18.0).text("Makeup dB"));
     });
     let l=&mut d.limiter;ui.checkbox(&mut l.enabled,"Limitador de picos");
     ui.add_enabled_ui(l.enabled,|ui|{
      ui.add(egui::Slider::new(&mut l.ceiling_db,-24.0..=0.0).text("Techo dBFS"));
      ui.add(egui::Slider::new(&mut l.release_ms,5.0..=2000.0).logarithmic(true).text("Release ms"));
     });
     ui.small("DSP aplicado a WAV y MP4 nativos. No es limitación true peak; la caché de fuentes permanece, la mezcla final se recalcula.");
    });
    ui.separator();
    ui.collapsing("Inteligencia acústica",|ui|{
      ui.checkbox(&mut self.voice_intent,"El intervalo contiene principalmente voz");
      ui.small("Usa el rango WAV seleccionado, entre 2 cuadros y 30 segundos. Compara la mezcla sin DSP con una propuesta; no modifica el proyecto.");
      if ui.button("Analizar y proponer").clicked(){action=Some(MixAction::Analyze);}
      if let Some((k,a))=&self.advice{
        ui.label(format!("RMS {:.1} dBFS · pico {:.1} · centroide {:.0} Hz",a.baseline.rms_dbfs,a.baseline.peak_dbfs,a.baseline.centroid_hz));
        if let Some(l)=a.baseline.loudness.integrated_lufs{ui.label(format!("Sonoridad del intervalo {:.1} LUFS",l));}else{ui.small("LUFS no disponible: intervalo breve o señal bajo compuerta.");}
        if let Some(p)=a.baseline.loudness.stereo_correlation{ui.small(format!("Correlación estéreo {:.3}",p));}if let Some(p)=a.baseline.loudness.mono_fold_loss_db{ui.small(format!("Pérdida al plegar a mono {:.1} dB",p));}
        ui.small(format!("Percentil silencioso {:.1} dBFS (no piso de ruido aislado)",a.baseline.quiet_window_rms_dbfs));
        if a.baseline.noise_evidence.broadband_quiet_candidate{ui.small("Posible fondo de banda ancha en ventanas silenciosas; requiere revisión.");}
        for (i,f) in a.baseline.energy_fraction.iter().enumerate(){ui.small(format!("{}: {:.1}%",["0–80 Hz","80–250 Hz","250–1000 Hz","1–4 kHz","4–8 kHz","8–24 kHz"][i],f*100.));}
        for p in &a.baseline.tonal_candidates{ui.small(format!("Revisar tono {:.0} Hz · {:.1} dB · {:.0}% persistencia",p.hz,p.prominence_db,p.persistence*100.));}
        for why in &a.rationale{ui.small(why);}
        if let Some(c)=&a.comparison{ui.label(format!("Compensación RMS {:.2} dB · residual {:.2} dB · correlación {:.3}",c.rms_matching_gain_db,c.matched_residual_db,c.correlation));}
        if let Some(c)=&a.comparison{if let Some(v)=c.loudness_delta_lu{ui.label(format!("Cambio de sonoridad {:.2} LU",v));}}
        ui.small("Las métricas describen cambios; no certifican calidad perceptual ni true peak.");
        let fresh=studio::key(&self.mix).ok().as_ref()==Some(k)&&a.revision==v.status.revision&&a.document_sha256==v.status.document_sha256&&a.voice_intent==self.voice_intent&&studio::editorial::audio_range(&v.document,self.audio_start,self.audio_end).ok()==Some((a.start,a.frames));
        if ui.add_enabled(fresh&&a.candidate.is_some(),egui::Button::new("Aplicar propuesta DSP")).clicked(){if let Some(s)=&a.candidate{let dialog=self.mix.dsp.dialogue;self.mix.dsp=s.clone();self.mix.dsp.dialogue=dialog;}}
        if !fresh{ui.small("Controles o rango cambiaron: vuelve a analizar.");}
      }
    });
    ui.separator();ui.label("Ajuste de mezcla");
    ui.small("Perfil reutilizable fuera del historial de versiones.");
    ui.horizontal(|ui|{if ui.button("Crear perfil").clicked(){action=Some(MixAction::Save);}if ui.button("Cargar perfil").clicked(){action=Some(MixAction::Load);}});
    ui.separator();ui.label("Rango de mezcla · cuadros");
    ui.horizontal(|ui|{if ui.button("Desde cursor").clicked(){self.audio_start=self.frame.min(total-1);self.audio_end=self.audio_end.max(self.audio_start+1);}if ui.button("Todo").clicked(){self.audio_start=0;self.audio_end=total;}});
    ui.add(egui::DragValue::new(&mut self.audio_start).range(0..=total-1).prefix("Inicio "));
    self.audio_end=self.audio_end.clamp(self.audio_start+1,total);
    ui.add(egui::DragValue::new(&mut self.audio_end).range(self.audio_start+1..=total).prefix("Fin "));
    if ui.button("Buscar pausas · hasta 30 s").clicked(){action=Some(MixAction::Measure)}
    #[cfg(feature="native-audio")] {
       if self.scrub.is_some(){if ui.button("Desactivar escucha al arrastrar").clicked(){self.scrub=None;}}
       else if ui.button("Preparar escucha al arrastrar · hasta 60 s").clicked(){action=Some(MixAction::Scrub);}
    }
    if ui.button("Escuchar selección").clicked(){self.panel.desk.listen=Some((self.audio_start,self.audio_end))}
    #[cfg(feature="native-audio")] if crate::desktop_ui::enabled()&&ui.button("Escuchar máster de secuencia completa").clicked(){self.panel.desk.listen=Some((0,total));}
    #[cfg(feature="native-audio")] if crate::desktop_ui::enabled(){ui.small("Escucha completa: prepara mezcla en disco, LUFS M/S/I; pista/bus y análisis final avanzado solo hasta 30 s.");}
    ui.separator();
    ui.heading("Montaje musical");
    ui.small("Edita directamente los clips de imagen del rango seleccionado. La música, el diálogo protegido y los efectos no se modifican.");
    for (density,title,help) in [
        (1u8,"Enérgico","Corta en cada pulso fiable. Adecuado para montaje rápido."),
        (2u8,"Equilibrado","Alterna pulsos para conservar continuidad."),
        (4u8,"Narrativo","Mantiene tomas más largas para un montaje pausado.")
    ] {
        ui.horizontal(|ui|{
            let (rect,_) = ui.allocate_exact_size(egui::vec2(56.,24.),egui::Sense::hover());
            let painter=ui.painter_at(rect);
            let color=Color32::from_rgb(242,177,52);
            let count=8/usize::from(density);
            for i in 0..count {
                let x=rect.left()+rect.width()*(i as f32+0.5)/count as f32;
                painter.line_segment([egui::pos2(x,rect.top()+3.),egui::pos2(x,rect.bottom()-3.)],egui::Stroke::new(1.5,color));
            }
            if ui.button(title).on_hover_text(help).clicked(){action=Some(MixAction::RhythmCut(density));}
            ui.small(help);
        });
    }
    ui.small("Cada botón analiza la mezcla actual, realiza los cortes y los guarda juntos en Deshacer. No requiere subtítulos.");
    if ui.button("Detectar golpes · hasta 10 min").on_hover_text("Solo muestra marcas, sin editar.").clicked(){action=Some(MixAction::Listen(false));}
    ui.horizontal_wrapped(|ui|{for (i,l) in ["Español","Inglés","Detectar idioma"].into_iter().enumerate(){ui.radio_value(&mut self.panel.language,i,l);}});
    ui.checkbox(&mut self.panel.quick,"Modelo ligero");
    ui.add(egui::TextEdit::singleline(&mut self.panel.vocabulary).hint_text("Nombres y términos del diálogo").char_limit(180));
    if self.panel.cues.is_empty(){
     if ui.button("Transcribir selección · hasta 10 min").clicked(){action=Some(MixAction::Listen(true));}
    }else{ui.menu_button("Nueva transcripción",|ui| components::menu_acotado(ui, |ui| {if ui.button("Reemplazar borrador de subtítulos").clicked(){action=Some(MixAction::Listen(true));ui.close_menu();}}));}
    ui.small("Crear copias junto al proyecto sin cambiar el montaje");
    if ui.button("Separar por sonido · hasta 30 min").on_hover_text("Separa graves, golpes, armonía y resto en archivos de audio").clicked(){action=Some(MixAction::Separate);}
    if ui.button("Reducir reverberación · hasta 30 s").on_hover_text("Guarda el diálogo y el sonido retirado para comparar").clicked(){action=Some(MixAction::Room);}
    if let Some(l)=&mut self.panel.layers{
     ui.label(format!("Añadir como pistas · cuadros {} a {}",l.start,l.end-1));
     for (name,_,_,enabled) in &mut l.files{ui.checkbox(enabled,name.as_str());}
     ui.small("La mezcla original sigue activa. Silencia las pistas que no quieras sumar.");
     if ui.add_enabled(l.files.iter().any(|x|x.3),egui::Button::new("Insertar selección en pistas nuevas")).clicked(){action=Some(MixAction::Insert);}
    }
    ui.text_edit_singleline(&mut self.audio_output);
    if self.index.refresh(v).is_ok(){self.index.stem(ui,&mut self.stem);}
    if ui.button("Exportar WAV 32-bit").clicked(){action=Some(MixAction::Wav);}
    ui.label("Comparación auditiva A/B del DSP actual");
    ui.text_edit_singleline(&mut self.audition_output);
    if ui.add_enabled(self.mix.dsp.active()&&(2..=900).contains(&(self.audio_end-self.audio_start)),egui::Button::new("Exportar A/B WAV compensado")).clicked(){action=Some(MixAction::Audition);}
    ui.small("A: máster sin DSP; 0.5 s de silencio; B: con DSP. Mismo RMS, sin amplificación. Escucha el archivo en tu reproductor. No es un test ciego.");
    if ui.button(if self.deliver_pq{"Exportar MP4 HDR PQ con esta mezcla"}else{"Exportar MP4 SDR con esta mezcla"}).clicked(){action=Some(MixAction::Video);}
    ui.small("Igualar mide el máster PCM completo. WAV y MP4 usan tus ajustes. Solo se aplica durante la escucha.");
   });
   if let Some(r)=&self.mix_report{
    ui.separator();ui.label(format!("Última entrega de mezcla · rev {}",r["revision"]));
    let m=&r["mix"];ui.label(format!("Peak {:.3} · RMS {:.3}",m["peak"].as_f64().unwrap_or(0.),m["rms"].as_f64().unwrap_or(0.)));
    ui.small(format!("Muestras saturadas · {}",m["clipped_samples"]));
    if let Some(c)=r["clip_match"].as_object(){
      ui.small(format!("Diálogo · {} igualados · {} limitados · {} omitidos",c["matched"],c["limited"],c["skipped"]));
    }
    if let Some(d)=m["dsp"].as_object(){
      if let Some(g)=d["max_music_reduction_db"].as_f64().filter(|g|*g>0.){ui.small(format!("Música bajo diálogo · −{g:.1} dB máx."));}
      ui.small(format!("DSP · compresión {:.2} dB · limitación {:.2} dB",d["max_compressor_reduction_db"].as_f64().unwrap_or(0.),d["max_limiter_reduction_db"].as_f64().unwrap_or(0.)));ui.small("Mezcla recalculada con historial DSP.");}
    else{ui.small(format!("Caché: {} aciertos / {} fallos",m["block_cache"]["hits"],m["block_cache"]["misses"]));}
    if let Some(meters)=m["track_meters"].as_array(){for meter in meters{
      let id=meter["id"].as_str().unwrap_or("");let label=r["track_map"].as_array().and_then(|a|a.iter().find(|v|v["graph_id"].as_str()==Some(id))).and_then(|v|v["journal_track"].as_str()).unwrap_or(id);
      let peak=meter["peak"].as_f64().unwrap_or(0.);ui.add(egui::ProgressBar::new(peak.clamp(0.,1.)as f32).text(format!("{label} · {:.3}",peak)));
    }}
    ui.small("Medidores de la última exportación, no monitor en vivo.");
    studios::qc_panel(ui,r);
   }
  });
  action
 }
 fn live_meter_ui(ui:&mut egui::Ui,#[cfg(feature="native-audio")] meter:Option<&studio::audio_meter::Meter>){
  ui.label(RichText::new("Máster estéreo · escucha nativa").strong());
  #[cfg(feature="native-audio")]{
   let Some(m)=meter else{ui.small("Inactivo · usa Escuchar selección");return};
   let db=|x:f64|if x>0.{(20.*x.log10()).max(-90.)}else{-90.};
   if let Some(read)=m.reading(){
    for (i,name) in ["L","R"].into_iter().enumerate(){
     let peak=db(read.peak[i]);let rms=db(read.rms[i]);
     ui.horizontal(|ui|{
      ui.label(name);
      ui.add(egui::ProgressBar::new(((peak+60.)/60.).clamp(0.,1.) as f32)
        .fill(if read.peak[i]>=1.{crate::desktop_ui::tokens::WARNING}else if peak>=-6.{crate::desktop_ui::tokens::ACCENT}else{crate::desktop_ui::tokens::DIALOGUE})
        .text(format!("{peak:.1} dBFS")));
     });
     ui.small(format!("RMS {rms:.1} dBFS · Hold {:.1} dBFS",db(m.held()[i])));
    }
    ui.small("Última ventana PCM entregada al dispositivo (20 ms, salvo final). Peak/RMS de muestra; LUFS se mide por separado.");
   }else{ui.small(match m.phase(){0=>"Preparando mezcla verificada…",1=>"Esperando primera ventana…",2=>"Esperando lectura…",4=>"Analizando sonoridad del intervalo…",_=>"Escucha finalizada · sin señal en vivo"});}
   ui.collapsing("LUFS continuo · máster de la selección",|ui|{
    if m.live_loudness_invalid(){ui.small("Medición invalidada: discontinuidad o PCM inválido.");}
    else if let Some(l)=m.live_loudness(){for (label,value) in [("M · 400 ms",l.momentary),("S · 3 s",l.short_term),("I · integrada hasta cursor",l.integrated)]{ui.label(match value{Some(v)=>format!("{label}: {v:.2} LUFS"),None=>format!("{label}: —")});}ui.small(format!("Hasta muestra {} · actualizaciones de 100 ms",l.end_frame));}
    else{ui.small("Esperando una ventana completa o resumen del feeder.");}
    let (miss,under,_,_,_)=m.diagnostics();if miss+under>0{ui.small("Discontinuidades de dispositivo: LUFS mide el contenido PCM enviado, no el silencio insertado ni la salida física.");}
   });
   if let Some(p)=m.prepared(){if let Some(b)=p.timeline.at_submitted(m.submitted()){
    ui.collapsing("Pistas y buses · bloque preparado en posición enviada",|ui|{
     for (label,v) in p.tracks.iter().zip(&b.tracks).chain(p.buses.iter().zip(&b.buses)){ui.label(format!("{label} · pico {:.1} / RMS {:.1} dBFS",db(v[0]as f64),db(v[1]as f64)));}
     ui.small(format!("{} muestras por canal · post-fader / pre-DSP máster · no medición DAC",b.frames));
    });
   }}
   let (miss,under,lag,ns,first)=m.diagnostics();ui.collapsing("Diagnóstico del dispositivo",|ui|{
    ui.label(format!("Cuadros PCM enviados {} · underruns {under} · lock misses {miss}",m.submitted()));
    if let Some(us)=lag{ui.label(format!("Retardo informado CPAL {:.2} ms",us as f64/1000.));}
    if let Some(us)=first{ui.label(format!("Inicio transporte → primer envío {:.2} ms",us as f64/1000.));}
    if m.submitted()>0{ui.label(format!("Máximo tiempo tap {:.2} µs",ns as f64/1000.));}
    ui.small("No latencia física loopback ni tiempo total de callback.");
   });
   if let Some(s)=m.advanced(){ui.collapsing("Análisis del intervalo completo",|ui|{
    for (label,v) in [("Integrada LUFS",s.integrated_lufs),("Momentánea máxima LUFS",s.momentary_max_lufs),("Corta máxima LUFS",s.short_term_max_lufs),("True Peak 4× · dBTP (FIR ITU)",s.estimated_true_peak_db)]{if let Some(v)=v{ui.label(format!("{label}: {v:.2}"));}else{ui.small(format!("{label}: no disponible"));}}
    ui.small("FIR de referencia BS.1770-5 Annex 2; corpus EBU completo aún no certificado. Sonoridad de selección, no medición continua.");
   });}
  }
  #[cfg(not(feature="native-audio"))]ui.small("Disponible con compilación native-audio; escucha FFplay sin telemetría.");
 }
 /// Instrumentos de Color en un solo sitio: gráfico protagonista
 /// SDR o HDR (conmutador en su única fila mínima), sin
 /// encabezados ni desplegables de texto alrededor. Devuelve si
 /// se pidió analizar un cuadro HDR.
 fn instrumentos_color(&mut self,ui:&mut egui::Ui,busy:bool)->bool{
  let libre=!busy&&!self.waiting&&self.graphic_gesture.is_none()&&self.drag.is_none();
  if self.scopes.hdr{
   let revision=self.view.as_ref().map(|v|(v.status.revision,v.status.document_sha256.as_str()));
   let ready=libre&&self.panel.desk.playing.is_none()&&self.opened.is_some()&&revision.is_some();
   self.hdr_scopes.show(ui,revision,self.frame,ready,&mut self.scopes.hdr)
  }else{
   self.scopes.show(ui,self.scope_epoch,self.shown,self.frame,&self.texture_rgb,self.texture_dims,libre&&!self.room.source.active);
   false
  }
 }
 pub fn update(&mut self,ctx:&egui::Context)->bool{
  if self.drag.is_none()&&self.room.bin.drag.is_none()&&self.graphic_gesture.is_none(){self.wide_layout=shell::wide_layout(ctx.screen_rect().size(),crate::desktop_ui::enabled());}
  if !crate::desktop_ui::enabled(){return self.update_layout(ctx,self.wide_layout);}
  let started=std::time::Instant::now();let back=self.update_layout(ctx,self.wide_layout);self.ui_samples.record(started.elapsed());back
 }
 fn update_layout(&mut self,ctx:&egui::Context,wide_layout:bool)->bool{
  crate::desktop_ui::apply_density(ctx,self.espacio==douno_session::busqueda::Espacio::Luma);
  self.poll(ctx);
  self.room.bin.cache.poll(ctx);
  self.tick(ctx);
  #[cfg(feature="native-audio")] if let Some(av)=&self.native_av{let s=av.snapshot();self.frame=s.frame;if let Some(receipt)=av.take_receipt(){self.hdr_scopes.queue_committed(ctx,&receipt);}if let Some(e)=s.error{self.status=e;self.native_av=None;self.request(ctx);}else if s.ended{self.status="Reproducción A/V finalizada".into();self.native_av=None;self.request(ctx);}else{ctx.request_repaint_after(Duration::from_millis(16));}}
  let old_style=self.kinetic_edit.as_ref().filter(|_|self.panel.desk.live).map(|k|k.1.clone());let busy=self.room.inbox.is_some()||self.work.is_some()||{#[cfg(feature="native-audio")] {self.native_av.is_some()} #[cfg(not(feature="native-audio"))] {false}};let mut back=false;
  let mut sync_job=None;
  let mut proxies=false;let mut camera=None;let mut hdr_request=false;let mut depth=false;let mut captions=false;let mut compare=false;let mut create_title=None;let mut kinetic_pick=None;let mut title_matte=None;let mut roto_pick=None;let mut roto_run=false;let mut roto_apply=false;let mut ot=None;let mut pick_seed=None;let mut follow=None;let mut action=None;let mut seek=false;let mut reload=false;let mut render=false;let mut picked=None;let mut aux_picked=None;let mut mix_action=None;
  let mut placement=None;
  let mut reveal=None;
  let mut box_selection=None;
  let mut transport=None;
  let mut review=None;
  {
   let files=ctx.input_mut(|i|std::mem::take(&mut i.raw.dropped_files).into_iter().filter_map(|f|f.path).collect::<Vec<_>>());
   if !files.is_empty(){if busy{self.room.error=Some("Espera a que termine la tarea para importar".into());}else{self.receive(ctx,files);}}
   if !busy&&self.room.inbox.is_none()&&!ctx.wants_keyboard_input()&&self.drag.is_none()&&self.graphic_gesture.is_none(){
    if self.room.bin.drag.is_none()&&!ctx.is_using_pointer(){self.studio_keys(ctx);}
    // Teclado del sistema: Alt+1..8 espacios en orden espacial fijo;
    // Ctrl+Mayús+L conmuta LUMA/DOUNO sin perder estado editorial.
    if ctx.input_mut(|i|i.consume_key(egui::Modifiers::CTRL|egui::Modifiers::SHIFT,egui::Key::L)){
     self.espacio=if self.espacio==douno_session::busqueda::Espacio::Luma{douno_session::busqueda::Espacio::Douno}else{douno_session::busqueda::Espacio::Luma};
     self.controles.paleta.espacio=self.espacio;
    }else if let Some(espacio)=shell::EspacioTrabajo::TODOS.into_iter().enumerate().find_map(|(i,espacio)|ctx.input_mut(|input|input.consume_key(egui::Modifiers::ALT,[egui::Key::Num1,egui::Key::Num2,egui::Key::Num3,egui::Key::Num4,egui::Key::Num5,egui::Key::Num6,egui::Key::Num7,egui::Key::Num8][i])).then_some(espacio)){
     self.ir_a_espacio(espacio);
    }else     if ctx.input_mut(|i|i.consume_key(egui::Modifiers::CTRL,egui::Key::I)){self.browse(ctx,picker::Pick::Import);}
    else if ctx.input_mut(|i|i.consume_key(egui::Modifiers::CTRL,egui::Key::O)){self.browse(ctx,picker::Pick::Project);}
    else if ctx.input_mut(|i|i.consume_key(egui::Modifiers::CTRL,egui::Key::E)){self.workspace(Page::Delivery);}
    else if ctx.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::F)){
     reveal=self.aux_selection.clone().or_else(||self.selection.clone());
    }else{transport=transport::shortcuts(ctx);}
   }
  }
  let busy=busy||self.work.is_some()||self.room.inbox.is_some();
  self.mostrar_conexiones(ctx,busy);
  // Ayuda (F1): solo lectura, se abre incluso con una tarea en
  // curso y no toca journal, selección ni cursor.
  if ctx.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::F1)){self.ayuda.abierto=!self.ayuda.abierto;}
  // Esc cierra ventanas de lectura antes que cualquier gesto.
  if ctx.input_mut(|i|i.consume_key(egui::Modifiers::NONE,egui::Key::Escape))&&(self.ayuda.abierto||self.controles.abierto||self.conexiones.is_some()){
   self.ayuda.abierto=false;self.controles.abierto=false;self.conexiones=None;
  }
  self.ayuda.mostrar(ctx);
  let solicitud_controles=self.controles.mostrar(ctx,self.opened.as_ref(),self.view.as_ref().map(|v|v.status.revision),self.frame);
  // Sincronía inversa: cambiar LUMA/DOUNO en Controles · Buscar
  // mueve también cabecera, banda e inspector.
  if self.controles.abierto{self.espacio=self.controles.paleta.espacio;}
  if let Some(solicitud)=solicitud_controles{
   if let Some(dir)=self.opened.clone(){self.task(ctx,move|r|{commands::preview(&dir,&solicitud)?;r.check()?;commands::commit(&dir,solicitud)?;Ok(Done::Edited(commands::view(&dir)?))});}
  }
  // Una sola barra superior (48 px): marca compacta y ocho espacios
  // en texto a la izquierda; a la derecha Importar, Luma/DOUNO y el
  // menú Más con el resto de utilidades. Sin segunda fila ni banda
  // de contexto: deshacer/rehacer viven en la timeline, el estado
  // en el pie y la ayuda en Más/F1.
  egui::TopBottomPanel::top("v2-header")
   .resizable(false).exact_height(suite::CABECERA_ALTO)
   .frame(egui::Frame::new().fill(crate::desktop_ui::tokens::PANEL).inner_margin(egui::Margin::symmetric(16,6)))
   .show(ctx,|ui|{
   ui.horizontal(|ui|{
    ui.spacing_mut().item_spacing=Vec2::new(8.,4.);
    ui.spacing_mut().button_padding=Vec2::new(10.,5.);
    ui.set_min_height(suite::FILA_RUBROS);
    let libre=!busy&&self.drag.is_none()&&self.graphic_gesture.is_none();
    ui.add_enabled_ui(libre,|ui|self.menu(ui,ctx));
    if self.room.page==Page::Assembly{if let Some(v)=&self.view{self.organization.capture_header(ui,ctx,v,self.frame);}}
    if self.work.is_some()&&suite::fantasma(ui,"Cancelar tarea").clicked(){self.runner.cancel.store(true,Ordering::Relaxed);}
    if self.room.suite.focus!=suite::Focus::Desk&&suite::fantasma(ui,"Restaurar").on_hover_text("Esc · Volver al espacio completo").clicked(){self.room.suite.focus=suite::Focus::Desk;self.room.source.active=false;}
    // Grupo derecho; en derecha-a-izquierda se añade en orden
    // inverso: visualmente Importar · Luma/DOUNO · Más.
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
     ui.spacing_mut().item_spacing=Vec2::new(8.,4.);
     ui.spacing_mut().button_padding=Vec2::new(10.,5.);
     suite::menu_fantasma(ui,"Más",|ui|{
      ui.set_min_width(220.);
      ui.add_enabled_ui(libre,|ui|self.acciones_proyecto(ui,ctx));
      ui.separator();
      if suite::item_menu_habilitado(ui,!busy,"Controles").on_hover_text("Montaje · Sonido · Relieve y 3D · Efectos · Buscar").clicked(){self.controles.abierto=!self.controles.abierto;ui.close_menu();}
      if suite::item_menu_habilitado(ui,!busy&&self.view.is_some(),"Conexiones").clicked(){
       if let Err(error)=self.abrir_conexiones(){self.status=error.to_string();}
       ui.close_menu();
      }
      ui.add_enabled_ui(libre&&self.room.bin.drag.is_none(),|ui|self.studio_views(ui,&mut back));
      suite::submenu(ui,"Atajos",|ui|{
       for help in ["Ctrl+I   Importar","Ctrl+O   Abrir proyecto","Ctrl+E   Exportación","Alt+1..8   Espacios","Clic derecho   Opciones del clip","F   Buscar la toma en Origen","Espacio   Reproducir / pausar","J / K / L   Atrás sin audio / pausa / adelante","Ctrl+K   Cortar en el cursor","Ctrl o Mayús + clic   Selección múltiple","Arrastrar en vacío   Selección por área","Mayús + ← / →   Mover un cuadro","Supr   Borrar la selección","Z   Ver la selección","Mayús + Z   Ver todo","− / +   Zoom en el cabezal","Tiempo   Escribe HH:MM:SS:FF o un cuadro"]{ui.label(help);}
       self.panel.shortcuts(ui);
       if ui.button("Guardar atajos, voz y sensibilidad").clicked(){
        self.status=match self.panel.save_preferences(){Ok(())=>"Preferencias guardadas".into(),Err(e)=>e.to_string()};
       }
       for label in ["F6 / F7   Visor / pistas · Esc restaura","F8   Doble visor","M   Añadir marca · Mayús+M   Siguiente","I / O   Entrada y salida · B   Bucle","← / →   Un fotograma","↑ / ↓   Corte anterior o siguiente","Inicio / Fin   Extremos","Ctrl + Z   Deshacer","Ctrl + Y   Rehacer","Esc   Cancelar arrastre"]{ui.label(label);}
      });
      if suite::item_menu(ui,"Ayuda").on_hover_text("F1 · Rubros, botones, Ritmos, IA/MCP, entrega/QC y atajos").clicked(){self.ayuda.abierto=!self.ayuda.abierto;ui.close_menu();}
      ui.separator();
      let reducido=crate::desktop_ui::reduced_motion();
      if suite::item_menu(ui,if reducido{"Movimiento reducido · sí"}else{"Movimiento reducido · no"}).on_hover_text("Preferencia de movimiento: el estado final no cambia").clicked(){crate::desktop_ui::set_reduced_motion(!reducido);}
      if let Some((n,p50,p95))=self.ui_samples.summary(){
       ui.small(format!("UI {n} · {:.1}/{:.1} ms p50/p95",p50 as f64/1000.,p95 as f64/1000.));
      }
      #[cfg(feature="native-audio")] if self.native_av.is_some()||studio::native_av::available(){
       ui.separator();
       if let Some(av)=&self.native_av{
        let s=av.snapshot();ui.small(format!("A/V HDR · cuadro {} · ACK {} · saltos {} · underruns {} · contención {}",s.frame,s.presented,s.skipped,s.underruns,s.lock_misses));
        if let Some(l)=s.loudness{ui.small(format!("M {:?} · S {:?} · I {:?} LUFS",l.momentary,l.short_term,l.integrated));}
        if suite::item_menu(ui,"Detener A/V nativo").clicked(){self.native_av=None;self.status="A/V detenido".into();self.request(ctx);ui.close_menu();}
       }else if ui.add_enabled(!busy&&self.opened.is_some()&&self.view.is_some()&&self.solo_video.is_none()&&studio::native_av::available()&&self.native_graphic.as_ref().is_none_or(|h|!h.pending()),egui::Button::new("A/V HDR").frame(false)).clicked(){
        if let Some(j)=self.opened.clone(){
         self.room.player=None;self.monitor.clear();if let Some(h)=&self.native_graphic{h.clear();}self.waiting=false;self.graphic_gesture=None;self.drag=None;self.panel.desk.playing=None;self.panel.desk.live=false;
         self.scrub=None;
         // Preview con la mezcla journalada: se guarda antes de arrancar.
         let cues=self.cues_actuales();
         match studio::mezcla_cues::journalar(&j,&self.mix,cues.as_ref()).and_then(|_|commands::view(&j)){
          Ok(v)=>{let revision=v.status.revision;let digest=v.status.document_sha256.clone();self.set_view(v);
           match studio::native_av::Session::start(j,revision,digest,self.frame,self.mix.clone()){Ok(av)=>{self.native_av=Some(av);self.status="Preparando A/V HDR nativo".into();ctx.request_repaint_after(Duration::from_millis(16));},Err(e)=>self.status=e.to_string()}}
          Err(e)=>self.status=e.to_string(),
         }
        }
        ui.close_menu();
       }
      }
     });
     ui.separator();
     // Luma/DOUNO en texto: conmutar no pierde montaje, selección,
     // cursor, página ni formularios abiertos.
     if let Some(luma)=suite::espacios(ui,self.espacio==douno_session::busqueda::Espacio::Luma){
      self.espacio=if luma{douno_session::busqueda::Espacio::Luma}else{douno_session::busqueda::Espacio::Douno};
      self.controles.paleta.espacio=self.espacio;
     }
     ui.separator();
     ui.add_enabled_ui(libre,|ui|self.importar(ui,ctx));
    });
   });
  });
  let busy=busy||self.work.is_some();
  egui::TopBottomPanel::bottom("v2-status").resizable(false).exact_height(24.)
   .frame(egui::Frame::new().fill(crate::desktop_ui::tokens::PANEL).inner_margin(egui::Margin::symmetric(16,3)))
   .show(ctx,|ui|self.bar(ui));
  if let Some(p)=&self.edit_review {
   let valid=self.view.as_ref().is_some_and(|v|v.status.revision==p.revision&&v.status.document_sha256==p.digest);
   let ready=valid&&!busy&&!self.waiting&&self.shown==Some(self.frame)&&self.texture.is_some()&&!self.room.source.active;
   let (mut keep,mut reject,mut jump)=(false,false,false);
   egui::TopBottomPanel::top("luma-edit-review").show(ctx,|ui|{
    (keep,reject)=crate::desktop_luma::decision(ui,p.label,ready,valid&&!busy);
    jump=ui.add_enabled(!busy,egui::Button::new("Ir al resultado")).on_hover_text("Vuelve al inicio de la edición para reproducirla en Programa").clicked();
   });
   if keep||!valid{self.edit_review=None;}
   else if reject {action=Some(Action::Undo);}
   else if jump{self.frame=p.at;self.room.source.active=false;seek=true;}
  }
  // Render every existing section exactly once and in its original editorial order.
  // These local macros keep the legacy path intact and reuse the same source of handlers
  // in the new nested panels. No journal, selection or gesture state is copied.
  macro_rules! library_body { ($u:ident) => {{ let ui=&mut *$u;egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui,|ui|{
   ui.add_enabled_ui(!busy,|ui|{
    if self.room.page!=Page::Delivery{
     // Tabs de texto subrayado en una fila, sin cajas. LUMA:
     // divulgación progresiva real (Medios/Efectos); DOUNO: Índice
     // y Proyecto completos. Mismo proyecto.
     let luma=self.espacio==douno_session::busqueda::Espacio::Luma;
     if luma&&matches!(self.room.pane,1|2){self.room.pane=0;}
     ui.horizontal(|ui|{
      // Una fila también con el panel estrecho: cede el aire y la
      // fuente antes que envolver o recortar una pestaña.
      let estrecho=ui.available_width()<300.;
      ui.spacing_mut().item_spacing.x=if estrecho{8.}else if luma{16.}else{12.};
      let alto=if luma{34.}else{28.};
      let fuente=if estrecho{11.5}else{12.5};
      if self.room.page==Page::Color&&components::pestana_texto(ui,self.room.pane==3,"Señal",alto,fuente,false).clicked(){self.room.pane=3;}
      for (n,label) in [(0,"Medios"),(1,"Índice"),(2,"Proyecto"),(4,"Efectos")]{if luma&&matches!(n,1|2){continue;}if components::pestana_texto(ui,self.room.pane==n,label,alto,fuente,false).clicked(){self.room.pane=n;}}
     });
     ui.separator();
     self.pending_files(ui,ctx);
     if self.room.page==Page::Color&&self.room.pane==3{
      // Señal: el gráfico llena el panel; sin filas de texto
      // debajo ni desplegable HDR (conmutador en la fila mínima).
      if self.room.source.active{ui.small("Vuelve a Programa para medir la imagen del montaje.");}
      else{hdr_request|=self.instrumentos_color(ui,busy);}
     }else if self.room.pane==4{
      // Sin título ni línea descriptiva: la rejilla es la biblioteca.
      // Clic prepara un ajuste sobre el clip, no lo aplica.
      let target=self.view.as_ref().and_then(|v|self.selection.as_ref().and_then(|id|v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|i|&i.id==id&&!i.locked))).map(|i|i.timeline.start.ticks.max(0) as u64);
      let pinned=self.motion.stack.first().is_some_and(|x|x.kind==douno_linear_render::clip_fx::Kind::Mosh);
      if let Some(kind)=crate::desktop_luma::effect_library(ui,target.is_some()&&self.motion.stack.len()<16,pinned){
       if let Some(at)=target{
        use douno_linear_render::clip_fx::{Fx,Kind};
        let pos=if kind==Kind::Mosh{0}else{self.motion.stack.len()};
        self.motion.stack.insert(pos,Fx{kind,..Default::default()});
        self.room.page=Page::Edit;self.room.workspace=shell::EspacioTrabajo::Vfx;self.room.suite.workspace(shell::EspacioTrabajo::Vfx).inspector=true;
        self.inspector_tab=crate::desktop_contextual::Section::Motion;
        self.room.source.active=false;self.room.player=None;self.room.trial.before=false;
        self.frame=at;self.mode=preview::Mode::Fast;seek=true;
       }
      }
      if target.is_none(){ui.small("Selecciona un clip de vídeo desbloqueado para preparar un efecto.");}
     }else if self.room.pane==0{
      if let Some(v)=&self.view{
       let selected=self.room.bin.selected.clone();
       placement=self.room.bin.show(ui,v,self.frame,self.espacio==douno_session::busqueda::Espacio::Luma);
       if self.room.bin.selected!=selected||self.room.bin.preview{
        self.room.source=source::SourceMonitor::default();
        self.room.notice=None;
        self.room.source.active=self.room.bin.drag.is_none()&&placement.is_none();
        self.room.player=None;
       }
      }
      else{ui.label("Video, fotos y audio");ui.small("MP4, MOV, MKV, WebM · JPG, PNG · WAV, MP3 y más");ui.add_space(7.);}
      self.import_options(ui,ctx);
     }else if self.room.pane==1{
      if let Some(v)=&self.view{
       let (change,jump)=self.index.show(ui,v,self.frame,self.aux_selection.as_deref().or(self.selection.as_deref()));
       if change.is_some(){action=change;}
       if let Some((f,id,k))=jump{self.frame=f;seek=true;if k==1{picked=Some(id)}else if k!=4{aux_picked=Some(id)}}
      }
     }else{
    if let Some(j)=&self.opened{ui.separator();ui.small(room::nombre_proyecto(j));if ui.button("Recargar revisión").clicked(){reload=true;}if ui.button("Composición nodal · prueba").clicked(){match std::env::current_exe().and_then(|exe|std::process::Command::new(exe).arg("nodal-gui").arg(j).arg(self.frame.to_string()).spawn()){Ok(_)=>self.status="Vista de composición abierta. El montaje se conserva.".into(),Err(e)=>self.status=e.to_string()}}}
    if let Some(v)=&self.view{
     ui.label(format!("Revisión {} · {} cuadros",v.status.revision,v.document.sequence.frames));
     ui.horizontal(|ui|{
      if ui.add_enabled(v.status.undo_depth>0,egui::Button::new("Deshacer")).clicked(){action=Some(Action::Undo);}
      if ui.add_enabled(v.status.redo_depth>0,egui::Button::new("Rehacer")).clicked(){action=Some(Action::Redo);}
     });
     let fps=v.document.sequence.profile.fps;
     ui.collapsing(format!("Frecuencia de secuencia · {}/{} fps",fps.num,fps.den),|ui|{
      ui.small("Conserva los tiempos exactos de corte. Aplica antes de crear títulos, efectos, marcas o subtítulos.");
      if !self.panel.cues.is_empty() || v.document.settings.as_object().is_some_and(|m|m.keys().any(|k|k.starts_with("_edit_"))) {
       ui.label("Hay ajustes de montaje o subtítulos vinculados a cuadros. Conserva la frecuencia actual.");
       return;
      }
      ui.horizontal_wrapped(|ui|{
       for rate in studio::timebase::RATES {
        if rate==fps {continue}
        let label=if rate.den==1 {format!("{} fps",rate.num)} else {format!("{}/{} fps",rate.num,rate.den)};
        if ui.button(label).clicked(){
         match rate_action(v,rate) {
          Ok(a)=>action=Some(a),
          Err(e)=>self.status=format!("No se cambió la frecuencia · {e}"),
         }
        }
       }
      });
     });
     ui.collapsing("Profundidad estéreo",|ui|depth=self.panel.depth_ui(ui,self.frame,v.document.sequence.frames.saturating_sub(1) as u64));
     ui.collapsing("Subtítulos",|ui|{captions=self.panel.captions(ui,v,self.frame,self.opened.as_deref());});if std::mem::take(&mut self.panel.save_cues){mix_action=Some(MixAction::SaveCues);}
     if let Some(a)=self.panel.desk.media(ui,v,self.frame,self.selection.as_deref()){action=Some(a)}
     if crate::desktop_ui::enabled(){let old=self.frame;if let Some(a)=self.tools.advanced(ui,v,&mut self.frame,self.selection.as_deref()){action=Some(a)}seek|=old!=self.frame;
      if let Some(a)=self.organization.show(ui,v,self.frame,self.selection.as_deref(),&mut sync_job){action=Some(a);}
      let previous=self.solo_video.clone();ui.collapsing("Solo de video · vista SDR",|ui|{ui.radio_value(&mut self.solo_video,None,"Montaje completo");for t in v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video){ui.radio_value(&mut self.solo_video,Some(t.id.clone()),&t.id);}ui.small("Aísla imagen, sin gráficos; solo visor SDR, no exportación ni prueba HDR.");});if previous!=self.solo_video{self.panel.desk.live=false;self.panel.desk.playing=None;self.graphic_gesture=None;self.monitor.clear();if let Some(h)=&self.native_graphic{h.clear();}seek=true;}
      if let Some(t)=&self.solo_video{ui.label(format!("SOLO VISOR SDR · {t}"));}
     }
     ui.separator();
     ui.heading("Velocidad del clip");
     ui.small("Conserva la duración del montaje. Crea una copia retimada; el original permanece intacto.");
     if self.selection.is_none(){ui.small("Selecciona un clip de imagen en la línea de tiempo.");}
     let optical_id=egui::Id::new("retime-optical");
     let mut optical=ui.ctx().data(|d|d.get_temp::<bool>(optical_id)).unwrap_or(true);
     ui.checkbox(&mut optical,"Interpolación óptica").on_hover_text("Reconstruye fotogramas con compensación de movimiento. Desactívala para muestreo por fotogramas. No es un efecto de transición.");
     ui.ctx().data_mut(|d|d.insert_temp(optical_id,optical));
     ui.small("Audio mono/estéreo: mantiene el tono mediante time-stretch. Ruta inicial SDR hasta 1080p, máx. 30 s.");
     for (speed,title,help) in [
        (750u32,"0.75× · Lento","Consume menos material, manteniendo la duración del clip."),
        (1250u32,"1.25× · Ágil","Consume más material de la fuente y conserva la duración."),
        (1500u32,"1.50× · Rápido","Requiere más margen de fuente después del punto de entrada.")
     ] {
        ui.horizontal(|ui|{
            let (rect,response)=ui.allocate_exact_size(egui::vec2(62.,28.),egui::Sense::hover());
            let p=ui.painter_at(rect);
            let color=Color32::from_rgb(242,177,52);
            let y=rect.bottom()-4.-(speed as f32/2000.)*(rect.height()-8.);
            p.line_segment([egui::pos2(rect.left()+2.,y),egui::pos2(rect.right()-2.,y)],egui::Stroke::new(1.5,color));
            if response.hovered(){let phase=ui.ctx().input(|i|i.time as f32).rem_euclid(1.);p.circle_filled(egui::pos2(rect.left()+phase*rect.width(),y),3.,color);ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));}
            response.on_hover_text("Diagrama de velocidad constante; no es una vista previa del video.");
            if ui.add_enabled(self.selection.is_some()&&!busy,egui::Button::new(title)).on_hover_text(help).clicked(){mix_action=Some(MixAction::Retime(speed,optical));}
        });
     }
     if let Some(a)=self.panel.assemble(ui,v){action=Some(a)}
     let old_threshold=self.panel.threshold;
     self.panel.marks(ui,self.frame);
     if self.panel.threshold!=old_threshold{self.panel.desk.plan=None;}
     if let Some(f)=self.panel.jump.take(){self.frame=f;seek=true;}
     ui.collapsing("Comparar cortes",|ui|{
      ui.small("Arrastra un OTIO de referencia. Se comparan los cortes de imagen, sin cambiar el montaje.");
      if let Some(p)=&self.panel.reference{ui.label(p.file_name().unwrap_or_default().to_string_lossy());compare=ui.button("Comparar con el montaje").clicked();}
      ui.label(&self.panel.report);
     });
     // Respuesta del visor vive aquí también en ancho: el panel
     // de instrumentos de Color es solo el gráfico de scopes.
     ui.collapsing("Respuesta del visor",|ui|{self.panel.performance(ui);if crate::desktop_ui::enabled(){self.ui_samples.show(ui);}});
     ui.separator();ui.label("Nombre de pista");ui.text_edit_singleline(&mut self.new_track);
     if ui.button("Añadir pista de video").clicked(){action=Some(Action::Edit{ops:vec![Edit::AddVideoTrack{id:self.new_track.clone()}]});}
     if ui.button("Añadir pista de diálogo").on_hover_text("Usa el nombre escrito arriba, por ejemplo A3").clicked(){
      action=Some(Action::Edit{ops:vec![Edit::AddDialogueTrack{id:self.new_track.clone()}]});
     }
     ui.collapsing("OpenTimelineIO · CMX3600",|ui|{
      ui.small("Solo imagen sin títulos, audio ni efectos. Importar añade capas en el cursor. Las pilas anidadas se abren como pistas.");
      ui.small("Exporta .otio o .edl (una lista por pista de vídeo más informe JSON).");
      ui.text_edit_singleline(&mut self.ot_path);
      if ui.button("Exportar archivo nuevo").clicked(){ot=Some(false);}
      if ui.button("Añadir pistas desde .otio").clicked(){ot=Some(true);}
     });
     ui.collapsing("Multicámara · pistas sincronizadas",|ui|{
      ui.small("Copia imagen de la fuente a Programa sin cambiar la mezcla. Primero alinea las pistas.");
      ui.add(egui::DragValue::new(&mut self.angle_len).range(1..=v.document.sequence.frames).suffix(" cuadros"));
      for t in v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video&&t.id!="Programa"){
       if ui.button(format!("Tomar {}",t.id)).clicked(){
        match studio::otio::angle(v,&t.id,self.frame as i64,self.angle_len){
         Ok(a)=>action=Some(a),Err(e)=>self.status=e.to_string()
        }
       }
      }
     });
    }
    }
    }else if self.view.is_some(){
     components::heading(ui,"Entrega");
     if let Some(v)=&self.view{let p=&v.document.sequence.profile;ui.small(format!("{} × {}   ·   {:.2} fps",p.width,p.height,p.fps.num as f64/p.fps.den as f64));}
     ui.separator();
     if self.has_unsaved_clip(){ui.colored_label(crate::desktop_ui::tokens::ACCENT_TEXT,"Los ajustes sin aplicar quedan fuera de la exportación.");}
     if ui.button("Elegir destino").clicked(){self.browse(ctx,picker::Pick::Output);}
     // Destino en llano; la ruta completa solo al editarla a mano.
     ui.small(format!("Archivo · {}",room::nombre_archivo_limpio(std::path::Path::new(&self.output))));
     ui.collapsing("Editar ruta de destino",|ui|{ui.text_edit_singleline(&mut self.output);});
     if !self.view.as_ref().is_some_and(|v|v.document.has_picture()){
      ui.small("Añade imagen para exportar MP4. Para WAV, ve a Audio.");return
     }
     if let (Some(j),Some(v))=(&self.opened,&self.view){
      if ui.button("Fotograma PNG").on_hover_text("SDR · hasta 1280 px · junto al destino de video").clicked(){
       let j=j.clone();let rev=v.status.revision;let sha=v.status.document_sha256.clone();let frame=self.frame;
       let out=PathBuf::from(&self.output).with_extension(format!("r{rev}-f{frame}.png"));
       self.task(ctx,move|r|{studio::cut_room::still(&j,rev,&sha,frame,&out,&r)?;Ok(Done::Still(out))});
      }
     }
     // Presets, Entregar todo, subtítulos y sonido: compone la
     // ruta real de entrega propia (preset journalado + QC llano)
     // y declara la abstención 5.1/subtítulos antes de crear nada.
     ui.separator();
     components::heading(ui,"Preset de entrega");
     ui.horizontal_wrapped(|ui|{
      for (id,nombre,descripcion) in studio::entrega_gui::presets_ventana(){
       if ui.selectable_label(self.entrega.preset==id,nombre).on_hover_text(descripcion).clicked(){self.entrega.preset=id.to_string();}
      }
     });
     ui.small(studio::entrega_gui::presets_ventana().iter().find(|(id,_,_)|*id==self.entrega.preset).map(|(_,_,d)|*d).unwrap_or_default());
     ui.label("Subtítulos");
     ui.horizontal_wrapped(|ui|{
      for (valor,nombre) in [(studio::entrega_gui::SubtitulosEntrega::Sin,"Sin subtítulos"),(studio::entrega_gui::SubtitulosEntrega::Quemados,"Quemados en pantalla"),(studio::entrega_gui::SubtitulosEntrega::EnPista,"En pista / archivos")]{ui.selectable_value(&mut self.entrega.subtitulos,valor,nombre);}
     });
     // La mezcla cargada manda si trae 5.1; el selector escribe la
     // misma elección en la mezcla que exporta el montaje completo.
     if self.entrega.sonido_51!=self.mix.es_51(){self.entrega.sonido_51=self.mix.es_51();}
     ui.label("Sonido");
     ui.horizontal_wrapped(|ui|{
      if ui.selectable_label(!self.entrega.sonido_51,"Estéreo").clicked(){self.entrega.sonido_51=false;self.mix.master_layout=Some("stereo".into());}
      if ui.selectable_label(self.entrega.sonido_51,"5.1").on_hover_text("Diálogo al centro, música y efectos a laterales; verificado 5.1 en el archivo del montaje completo").clicked(){self.entrega.sonido_51=true;self.mix.master_layout=Some("5.1".into());}
     });
     ui.add(egui::DragValue::new(&mut self.entrega.fundido_cuadros).range(0..=120).prefix("Fundido entre planos (cuadros) "));
     let salida_preset=self.entrega.salida_para(std::path::Path::new(&self.output));
     ui.small(format!("Destino del preset · {}",room::nombre_archivo_limpio(&salida_preset)));
     if let Some(motivo)=self.entrega.abstencion_ruta_propia(){ui.colored_label(crate::desktop_ui::tokens::ACCENT_TEXT,motivo);}
     if components::action(ui,!busy,if self.entrega.es_todo(){"Entregar todo"}else{"Entregar con preset"},false).clicked(){
      if let Some(j)=self.opened.clone(){let eleccion=self.entrega.clone();let destino=PathBuf::from(&self.output);self.task(ctx,move|r|{r.check()?;let resumen=studio::entrega_gui::entregar_desde_ventana(&j,&eleccion,&destino)?;Ok(Done::EntregaGui(resumen,commands::view(&j)?))});}
     }
     if let Some(resumen)=&self.entrega_resumen{
      ui.separator();
      ui.label(egui::RichText::new(&resumen.titular).strong());
      for linea in &resumen.lineas{ui.small(linea);}
      if let Some(salida)=&resumen.salida{ui.small(format!("Archivo · {}",room::nombre_archivo_limpio(salida)));}
     }
     ui.separator();
     components::heading(ui,"Montaje completo");
     if self.entrega.subtitulos==studio::entrega_gui::SubtitulosEntrega::Quemados{ui.small("Esta ruta no quema subtítulos: los quemados van por el preset de arriba.");}
     ui.checkbox(&mut self.deliver_pq,"HDR · PQ 10 bits / BT.2020");
     if self.deliver_pq {
      ui.add(egui::DragValue::new(&mut self.pq.peak_nits).range(100.0..=4000.0).prefix("Pico ").suffix(" nits"));
      ui.add(egui::DragValue::new(&mut self.pq.white_nits).range(80.0..=300.0).prefix("Blanco ").suffix(" nits"));
      ui.add(egui::DragValue::new(&mut self.pq.knee_nits).range(0.0..=3999.0).prefix("Rodilla ").suffix(" nits"));
      if self.pq.knee_nits>=self.pq.peak_nits || self.pq.white_nits>self.pq.peak_nits {
       ui.label("La rodilla debe quedar debajo del pico y el blanco no puede superarlo.");
      }
     }
     ui.small("Mezcla nativa completa sin Solo ni selección de stem. No aplica normalización automática del proyecto.");
     if components::action(ui,!busy,if self.deliver_pq{"Exportar MP4 HDR PQ"}else{"Exportar MP4 SDR Rec.709"},true).clicked(){mix_action=Some(MixAction::Video);}
     if !self.deliver_pq {
      ui.collapsing("Compatibilidad SDR",|ui|{
       ui.small("Conserva el máster original del proyecto e ignora los ajustes del mezclador nativo.");
       if ui.add_enabled(!busy,egui::Button::new("Exportar con máster original")).clicked(){render=true;}
      });
     }
    }else{
     components::heading(ui,"Exportar");
     ui.label("Primero añade un video, una foto o una pista de audio.");
     if ui.add(direct::primary("Importar medios")).clicked(){self.browse(ctx,picker::Pick::Import);}
    }
   });
  });
  }}; }
  macro_rules! inspector_body { ($u:ident) => {{ let ui=&mut *$u;egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui,|ui|{
   // Exportación: inspector de entrega (presets/QC), no del clip;
   // Transformar vive en Edición.
   if self.room.page==Page::Delivery{self.inspector_entrega(ui,busy);return}
   if self.view.is_none(){direct::guide(ui);return}
   if self.room.page==Page::Audio{mix_action=self.mixer(ui,busy).or(mix_action.take());return}
   let contextual=crate::desktop_ui::enabled();
   // UX contextual: la recomendación sale de lo seleccionado (rol de
   // pista, máscara activa, HDR) y se marca sin robar la pestaña.
   let seleccion_contextual={
    use crate::desktop_contextual::Seleccion;
    let buscar=|id:&str|self.view.as_ref().and_then(|v|v.document.sequence.tracks.iter().find_map(|t|t.items.iter().find(|i|&i.id==id).map(|i|(t.role.clone(),i))));
    if let Some((rol,_))=self.aux_selection.as_deref().and_then(buscar){
     match rol{Role::Dialogue|Role::Music=>Seleccion::Audio,Role::Graphics=>Seleccion::Grafico,_=>Seleccion::Video{con_mascara:false,hdr:self.deliver_pq}}
    }else if let Some((rol,item))=self.selection.as_deref().and_then(buscar){
     match rol{Role::Dialogue|Role::Music=>Seleccion::Audio,Role::Graphics=>Seleccion::Grafico,
      _=>Seleccion::Video{con_mascara:item.effects.iter().any(|e|e.contains("mask")||e.contains("roto")||e.contains("track")),hdr:self.deliver_pq}}
    }else{Seleccion::Ninguna}};
   // Color: UNA sola fila — Clip · Capas · sección actual ▾ — en
   // vez de la doble fila Clip/Capas + pestañas del inspector.
   // El resto de secciones vive en el menú contenido de la
   // sección actual; los controles empiezan justo debajo.
   let mut fila_color=false;
   if self.room.page==Page::Color && self.aux_selection.is_none(){
    fila_color=true;
    let v=self.view.as_ref().unwrap();
    let allow=self.grade_draft.changed_sdr(self.selection.as_deref().unwrap_or("")).is_none()&&!self.scene_draft.viewing()&&!self.deliver_pq&&v.document.settings.get("_edit_scene_program_v1").is_none();
    let luma=self.espacio==douno_session::busqueda::Espacio::Luma;
    let alto=if luma{34.}else{28.};
    ui.horizontal(|ui|{
     ui.spacing_mut().item_spacing.x=12.;
     ui.add_enabled_ui(!busy&&self.layers.pending().is_none(),|ui|{
      if components::pestana_texto(ui,!self.layers.open,"Clip",alto,12.5,false).clicked(){self.layers.open=false;}
     });
     ui.add_enabled_ui(!busy&&(allow||self.layers.open),|ui|{
      if components::pestana_texto(ui,self.layers.open,"Capas",alto,12.5,false).on_hover_text("Ajustes por intervalo en SDR · aplica o descarta primero el color del clip").clicked(){self.layers.open=true;}
     });
     if !self.layers.open&&contextual{
      components::separador_vertical(ui,alto);
      ui.add_enabled_ui(!busy&&self.drag.is_none()&&self.graphic_gesture.is_none()&&self.panel.desk.playing.is_none(),|ui|crate::desktop_contextual::menu_secciones(ui,&mut self.inspector_tab,seleccion_contextual.recomendada(),luma));
     }
    });
    ui.separator();
    if self.layers.open{
     if allow {
      ui.add_enabled_ui(!busy,|ui|{
       if let Some(a)=self.layers.show(ui,[self.audio_start,self.audio_end],v.document.sequence.frames.max(1) as u64,self.frame){action=Some(a);}
      });
     }else{ui.small("Capas disponibles en SDR sin programa CE2 ni borradores de clip.");}
     return
    }
   }
   if contextual&&self.aux_selection.is_none()&&!fila_color{ui.add_enabled_ui(!busy&&self.drag.is_none()&&self.graphic_gesture.is_none()&&self.panel.desk.playing.is_none(),|ui|crate::desktop_contextual::tabs_con_recomendada_espacio(ui,&mut self.inspector_tab,seleccion_contextual.recomendada(),self.espacio==douno_session::busqueda::Espacio::Luma));}
   let tab=if contextual&&self.aux_selection.is_some(){
    // Antes todo aux caía en Texto, también el audio: ahora manda el rol.
    seleccion_contextual.recomendada().map(|(s,_)|s).unwrap_or(crate::desktop_contextual::Section::Graphics)
   }else if contextual{self.inspector_tab}else{crate::desktop_contextual::Section::All};
   if let (Some(v),Some(id))=(&self.view,&self.aux_selection){if let Some((t,i))=v.document.sequence.tracks.iter().find_map(|t|t.items.iter().find(|i|&i.id==id).map(|i|(t,i))){
    ui.label(RichText::new(format!("{} · {}",t.id,id)).strong());ui.small(format!("Timeline {}–{} · {}",i.timeline.start.ticks,i.timeline.end_exclusive.ticks,if i.locked{"Bloqueado"}else{"Editable"}));
    if matches!(t.role,Role::Dialogue|Role::Music){ui.add_enabled_ui(!busy,|ui|{
     let m=self.mix.tracks.entry(t.id.clone()).or_default();ui.add(egui::Slider::new(&mut m.gain,0.0..=2.0).text("Ganancia de pista"));ui.add(egui::Slider::new(&mut m.balance,-1.0..=1.0).text("Balance"));ui.horizontal(|ui|{ui.checkbox(&mut m.mute,"Mute");ui.checkbox(&mut m.solo,"Solo");});
     if t.role==Role::Dialogue&&!i.locked{let e=self.mix.dialogue_envelopes.entry(id.clone()).or_insert(studio::sequence_audio::Envelope{start:1.,end:1.});ui.add(egui::Slider::new(&mut e.start,0.0..=2.0).text("Ganancia clip · inicio"));ui.add(egui::Slider::new(&mut e.end,0.0..=2.0).text("Ganancia clip · final"));}
     if ui.button("Escuchar intervalo seleccionado").clicked(){self.panel.desk.listen=Some((i.timeline.start.ticks.max(0)as u64,i.timeline.end_exclusive.ticks.max(0)as u64));}ui.small("Escucha del máster en este intervalo; no solo automático. Los controles de pista usan la mezcla existente.");
     if t.role==Role::Dialogue&&i.linked_group.is_none()&&i.effects.is_empty(){
      if let (Source::Media(asset),Some((track,at,duration,offset)))=(&i.source,&mut self.audio_edit){
       ui.collapsing("Edición independiente · audio importado",|ui|{
        ui.add_enabled_ui(!i.locked,|ui|{
         egui::ComboBox::from_id_salt("aux-audio-dest").selected_text(track.as_str()).show_ui(ui,|ui| components::menu_acotado(ui, |ui| {for d in v.document.sequence.tracks.iter().filter(|t|t.role==Role::Dialogue){ui.selectable_value(track,d.id.clone(),&d.id);}}));
         ui.add(egui::DragValue::new(at).range(0..=v.document.sequence.frames-1).prefix("Inicio cuadro "));
         ui.add(egui::DragValue::new(duration).range(1..=v.document.sequence.frames).prefix("Duración "));
         ui.add(egui::DragValue::new(offset).range(0..=i64::MAX).prefix("Origen muestra "));
         if ui.button("Aplicar movimiento / recorte").clicked(){
          let ops=vec![Edit::RemoveAudio{id:id.clone()},Edit::InsertAudio{id:id.clone(),asset:asset.clone(),track:track.clone(),start_frame:*at,frames:*duration,source_start:*offset}];
          match commands::apply(&v.document,&ops){Ok(_)=>action=Some(Action::Edit{ops}),Err(e)=>self.status=e.to_string()}
         }
         if ui.button("Restablecer intervalo").clicked(){*track=t.id.clone();*at=i.timeline.start.ticks;*duration=i.timeline.end_exclusive.ticks-*at;*offset=i.source_range.start.ticks;}
        });
        ui.small("Mismo ID, una transacción validada; conserva mezcla por clip. No desvincula grupos A/V.");
       });
      }
     }
     if ui.button(if i.locked{"Desbloquear selección y grupo relacionado"}else{"Bloquear selección y grupo relacionado"}).clicked(){action=Some(Action::Edit{ops:vec![Edit::SetLocked{id:id.clone(),locked:!i.locked}]});}
    });}
   }}
   if let (Some(v),Some(id))=(&self.view,&self.selection){
    if let Some(item)=v.document.sequence.tracks.iter().flat_map(|t|&t.items).find(|i|&i.id==id){
     let label=if let Source::Media(k)=&item.source{self.room.bin.name(k).unwrap_or(id)}else{id};
     ui.horizontal(|ui|{ui.add(egui::Label::new(RichText::new(label).strong()).truncate()).on_hover_text(format!("{} · Origen {}–{} muestras",id,item.source_range.start.ticks,item.source_range.end_exclusive.ticks));ui.label(RichText::new(format!("{} · {} cuadros",self.destination,item.timeline.end_exclusive.ticks-item.timeline.start.ticks)).size(11.).color(crate::desktop_ui::tokens::MUTED));});
     ui.add_enabled_ui(!busy,|ui|{
      if tab.shows(crate::desktop_contextual::Section::Edit){
      if contextual&&tab==crate::desktop_contextual::Section::Edit{
       if let Source::Media(k)=&item.source{
        if let Some(a)=direct::transform(ui,&mut self.motion,&self.room.trial.saved,item.locked,id,k){action=Some(a);}
       }
      }
      ui.separator();
      if let Some(a)=self.cuts.show(ui,v,id,self.opened.as_deref()){action=Some(a);}
      ui.collapsing("Tiempo y pista",|ui|{
      ui.horizontal_wrapped(|ui|{
      egui::ComboBox::from_id_salt("v2-dest").width(65.).selected_text(&self.destination).show_ui(ui,|ui| components::menu_acotado(ui, |ui| {
       for t in &v.document.sequence.tracks{if t.role==Role::Video{ui.selectable_value(&mut self.destination,t.id.clone(),&t.id);}}
      }));
      ui.add(egui::DragValue::new(&mut self.start).range(0..=v.document.sequence.frames-1).prefix("Inicio "));
      ui.add(egui::DragValue::new(&mut self.end).range(1..=if v.document.native_start(){v.document.sequence.frames+54000}else{v.document.sequence.frames}).prefix("Fin "));
      });
      ui.horizontal_wrapped(|ui|{
      if ui.add_enabled(!item.locked,egui::Button::new("Mover")).clicked(){action=Some(Action::Edit{ops:vec![Edit::MoveVideo{id:id.clone(),track:self.destination.clone(),start_frame:self.start}]});}
      if ui.add_enabled(!item.locked,egui::Button::new("Recortar")).clicked(){action=Some(Action::Edit{ops:vec![Edit::TrimVideo{id:id.clone(),start_frame:self.start,end_frame:self.end}]});}
      });
      });
      if let Source::Media(asset)=&item.source{if let Some(a)=self.tools.place(ui,v,asset,item.source_range.start.ticks,item.timeline.end_exclusive.ticks-item.timeline.start.ticks,&self.destination,self.frame as i64,Some(id.as_str())){action=Some(a);}}
      }
      crate::desktop_contextual::group(ui,tab,crate::desktop_contextual::Section::Edit,"Orden de capas y diálogo",|ui|{
       let videos:Vec<_>=v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video).collect();
       if let Some(pos)=videos.iter().position(|t|t.items.iter().any(|i|i.id==*id)){
        ui.label(format!("Pista {} · mueve toda la capa",videos[pos].id));
        ui.horizontal(|ui|{
         for (name,target) in [("Subir",pos+1),("Bajar",pos.wrapping_sub(1))]{
          if ui.add_enabled(target<videos.len(),egui::Button::new(name)).clicked(){
           action=Some(Action::Edit{ops:vec![Edit::ReorderVideoTrack{id:videos[pos].id.clone(),position:target}]});
          }
         }
        });
       }
       if let Some(link)=&item.linked_group{
        for track in v.document.sequence.tracks.iter().filter(|t|t.role==Role::Dialogue){
         let current=track.items.iter().any(|i|i.linked_group.as_ref()==Some(link));
         if ui.add_enabled(!item.locked&&!current,egui::Button::new(format!("Diálogo a {}",track.id))).clicked(){
          action=Some(Action::Edit{ops:vec![Edit::MoveDialogueTrack{video_id:id.clone(),track:track.id.clone()}]});
         }
        }
       }
      });
      if contextual&&tab.shows(crate::desktop_contextual::Section::Color){if let Source::Media(source)=&item.source{ui.add_enabled_ui(!item.locked,|ui|{if let Some(a)=self.grade_draft.show(ui,v,id,source,(item.timeline.end_exclusive.ticks-item.timeline.start.ticks)as u64){action=Some(a);}});}}
      crate::desktop_contextual::group(ui,tab,crate::desktop_contextual::Section::Color,"Nodos y efectos · SDR",|ui|{
       use studio::editorial::{LookStep,append_step};
       if let Some(fx)=v.document.effects.get(&format!("color:{id}")){
        if let Ok(op)=serde_json::from_value::<Edit>(fx.parameters.clone()){
         let local=(self.frame as i64)-item.timeline.start.ticks;
         let at=(local>=0&&(self.frame as i64)<item.timeline.end_exclusive.ticks).then_some(local as u64);
         ui.add_enabled_ui(!item.locked,|ui|{if let Some(a)=nodes::panel(ui,op,at,self.strength){action=Some(a);}});
        }
       }
       ui.add(egui::Slider::new(&mut self.strength,0..=100).text("Intensidad %"));
       ui.small("Cada clic añade un paso. Deshacer quita el último cambio.");
       ui.horizontal_wrapped(|ui|{
        for (name,step) in [("Blanco y negro",LookStep::Monochrome),("Más contraste",LookStep::Contrast),("Más luz",LookStep::Light),("Suavizar color",LookStep::Muted)]{
         if ui.add_enabled(!item.locked,egui::Button::new(name)).clicked(){
          match append_step(&v.document,id,step,self.strength){
           Ok(op)=>action=Some(Action::Edit{ops:vec![op]}),
           Err(e)=>self.status=e.to_string(),
          }
         }
        }
       });
      });
      crate::desktop_contextual::group(ui,tab,crate::desktop_contextual::Section::Color,"Seguir un detalle con luz",|ui|{
       ui.small("Coloca el cursor en la toma y abre la fuente. Pulsa un detalle con textura para seguirlo en ambas direcciones. Hasta 120 cuadros. Mayús + clic toma una muestra para croma.");
       let at=self.frame as i64-item.timeline.start.ticks;
       let n=item.timeline.end_exclusive.ticks-item.timeline.start.ticks;
       if ui.add_enabled(!item.locked&&(0..n).contains(&at)&&n<=120,egui::Button::new("Abrir cuadro de origen")).clicked(){pick_seed=Some((id.clone(),at as usize));}
       if let Some((seed,texture))=&self.seed{
        if seed.item==*id&&seed.digest==v.status.document_sha256&&seed.revision==v.status.revision{
         ui.small(format!("Origen · cuadro local {}",seed.frame));
         ui.add(egui::Slider::new(&mut self.region_size,5..=80).text("Tamaño %"));
         ui.add(egui::Slider::new(&mut self.max_jump,1..=142).text("Salto %"));
         let size=texture.size_vec2();let width=ui.available_width().min(360.);
         let (rect,response)=ui.allocate_exact_size(size*(width/size.x),egui::Sense::click());
         ui.painter().image(texture.id(),rect,Rect::from_min_max(Pos2::ZERO,egui::pos2(1.,1.)),Color32::WHITE);
         if let Some(p)=response.hover_pos(){
          ui.painter().circle_stroke(p,rect.height()*self.region_size as f32/200.,Stroke::new(1.,Color32::WHITE));
         }
         if response.clicked(){if let Some(p)=response.interact_pointer_pos(){
          let uv=(p-rect.min)/rect.size();
          if ui.input(|i|i.modifiers.shift){let x=((uv.x*size.x)as usize).min(seed.w-1);let y=((uv.y*size.y)as usize).min(seed.h-1);let i=3*(x+y*seed.w);self.motion.optics.matte=Some(studio::timeline_effects::Matte{key:Some([seed.rgb[i],seed.rgb[i+1],seed.rgb[i+2]]),threshold:80,softness:100,invert:false,despill:800});self.status="Croma tomado · aplica desde Movimiento".into();}else{follow=Some([ (uv.x*size.x)as usize,(uv.y*size.y)as usize ]);}
         }}
        }
       }
       if let Some(q)=&self.proposal{
        if q.expected_revision==v.status.revision&&matches!(&q.change,Action::Edit{ops} if matches!(ops.as_slice(),[Edit::SetColorProgram{id:owner,..}] if owner==id)){
         if ui.button("Aplicar luz localizada · +½ paso").clicked(){action=Some(q.change.clone());}
        }
       }
      });
      crate::desktop_contextual::group(ui,tab,crate::desktop_contextual::Section::Graphics,"Tipografía y gráficos",|ui|{
       if self.aux_selection.is_none(){ui.label("Crear título en el cursor");ui.text_edit_singleline(&mut self.new_title);ui.add(egui::DragValue::new(&mut self.new_title_frames).range(3..=600).suffix(" cuadros"));
       let at=(self.frame as i64).max(item.timeline.start.ticks);let n=self.new_title_frames.min(item.timeline.end_exclusive.ticks-at);
       if ui.add_enabled(!item.locked&&n>=3&&!self.new_title.trim().is_empty(),egui::Button::new("Crear título")).clicked(){create_title=Some((id.clone(),self.new_title.clone(),at,n));}}
       for title in v.document.sequence.tracks.iter().filter(|t|t.role==Role::Graphics).flat_map(|t|&t.items){if let Source::Composition(comp)=&title.source{if let Some(comp)=v.document.sequence.compositions.get(comp){if comp.owner==*id&&self.aux_selection.as_ref().is_none_or(|selected|selected==&title.id){
        ui.label(&comp.text);
        ui.horizontal_wrapped(|ui|{if ui.add_enabled(!title.locked,egui::Button::new("Eliminar título")).clicked(){action=Some(Action::Edit{ops:vec![Edit::DeleteTitle{id:title.id.clone()}]});}if ui.add_enabled(!title.locked&&title.effects.iter().any(|e|e==&format!("title-style:{}",title.id)),egui::Button::new("Editar intervalo")).clicked(){self.title_timing=Some((title.id.clone(),title.timeline.start.ticks,title.timeline.end_exclusive.ticks-title.timeline.start.ticks));}});
        if let Some((owner,at,n))=&mut self.title_timing{if owner==&title.id{ui.add(egui::DragValue::new(at).range(item.timeline.start.ticks..=item.timeline.end_exclusive.ticks-3).prefix("Inicio "));ui.add(egui::DragValue::new(n).range(3..=600).suffix(" cuadros"));if ui.add_enabled(!title.locked,egui::Button::new("Guardar intervalo")).clicked(){action=Some(Action::Edit{ops:vec![Edit::MoveTitle{id:title.id.clone(),start_frame:*at,frames:*n}]});}}}
        if ui.add_enabled(!title.locked,egui::Button::new("Diseño y animadores avanzados")).clicked(){kinetic_pick=Some(title.id.clone());}
        if title.effects.iter().any(|e|e==&format!("title-style:{}",title.id))&&ui.add_enabled(!title.locked,egui::Button::new("Restablecer estilo")).clicked(){let old=v.document.effects.get(&format!("title-style:{}",title.id)).and_then(|e|serde_json::from_value::<Edit>(e.parameters.clone()).ok());let op=if let Some(Edit::SetTitleStyle{style,..})=old{if let Some(hash)=style.font_sha256{let mut s=kt::Style::default();s.font_sha256=Some(hash);Edit::SetTitleStyle{id:title.id.clone(),style:s}}else{Edit::RemoveTitleStyle{id:title.id.clone()}}}else{Edit::RemoveTitleStyle{id:title.id.clone()}};action=Some(Action::Edit{ops:vec![op]});}
        if let Some((owner,s,axes))=&mut self.kinetic_edit{if owner==&title.id{ui.push_id(("kinetic",owner.as_str()),|ui|{
         let begin=title.timeline.start.ticks as u64;let end=title.timeline.end_exclusive.ticks as u64;
         if ui.checkbox(&mut self.panel.desk.live,"Ver cambios en el visor").changed(){seek=true;if !self.panel.desk.live{self.panel.desk.playing=None}}
         ui.horizontal_wrapped(|ui|{
          if ui.button("Probar animación").clicked(){self.panel.desk.live=true;self.frame=begin;seek=true;self.panel.desk.playing=Some((begin,end,std::time::Instant::now()))}
          if ui.button("Pausar").clicked(){self.panel.desk.playing=None}
         });
         if s.spatial.is_none(){ui.collapsing("Entradas rápidas · reemplazar animadores",|ui|{
          ui.horizontal_wrapped(|ui|{for (idx,label) in ["Acercar","Deslizar","Girar","Por palabras"].iter().enumerate(){
           if ui.button(*label).clicked(){assembly::preset(s,idx,end-begin);self.panel.desk.live=true;self.frame=begin;seek=true;self.panel.desk.playing=Some((begin,end,std::time::Instant::now()));}
          }});
         });}
         ui.label("Estilo del texto");ui.color_edit_button_srgb(&mut s.rgb);ui.add(egui::Slider::new(&mut s.size,10..=600).text("Altura / 1000"));ui.add(egui::Slider::new(&mut s.tracking,-50..=300).text("Espaciado / em"));ui.add(egui::Slider::new(&mut s.position[0],-1500..=1500).text("Posición X"));ui.add(egui::Slider::new(&mut s.position[1],-1500..=1500).text("Posición Y"));ui.add(egui::Slider::new(&mut s.opacity,0..=1000).text("Opacidad"));ui.add(egui::Slider::new(&mut s.plate,0..=1000).text("Fondo"));ui.checkbox(&mut s.kern,"Kerning");ui.checkbox(&mut s.liga,"Ligaduras");ui.collapsing("Transformación de objeto",|ui|{let mut o=s.object.unwrap_or_default();ui.add(egui::Slider::new(&mut o.scale,100..=4000).text("Escala / 1000"));if s.spatial.is_none(){ui.add(egui::Slider::new(&mut o.rotation,-360000..=360000).text("Giro / 1000°"));ui.add(egui::Slider::new(&mut o.pivot[0],-1000..=1000).text("Pivote X"));ui.add(egui::Slider::new(&mut o.pivot[1],-1000..=1000).text("Pivote Y"));}s.object=(o!=kt::ObjectTransform::default()).then_some(o);});
         ui.collapsing("OpenType avanzado",|ui|{ui.label("Idioma BCP 47 (vacío: automático)");ui.text_edit_singleline(&mut s.language);for tag in kt::FEATURES{let mut on=s.features.iter().any(|v|v==tag);if ui.checkbox(&mut on,tag).changed(){s.features.retain(|v|v!=tag);if on{s.features.push(tag.to_string());}}}});
         ui.horizontal_wrapped(|ui|{if ui.button("Copiar diseño a plantilla de sesión").clicked(){self.style_template=Some(s.clone());}if let Some(t)=&self.style_template{if ui.button("Reutilizar diseño").clicked(){let mut next=t.clone();next.font_sha256=s.font_sha256.clone();next.axes.clear();*s=next;}}});
         ui.collapsing("Fotogramas clave · posición 2D",|ui|{if s.spatial.is_some(){ui.small("Curva 2D conservada; inactiva en 3D.");return}let at=self.frame as i64-title.timeline.start.ticks;if (0..title.timeline.end_exclusive.ticks-title.timeline.start.ticks).contains(&at)&&at<600{let at=at as u16;ui.label(format!("Cuadro local {at}"));if ui.button("Añadir/actualizar clave desde posición X/Y").clicked(){s.put_position_key(at,s.position,true);}if ui.button("Eliminar clave en cursor").clicked(){s.position_keys.retain(|k|k.frame!=at);}}let duration=(title.timeline.end_exclusive.ticks-title.timeline.start.ticks).clamp(1,600) as u16;self.panel.draw_path(ui,s,duration,title.timeline.start.ticks as u64);inspector::curve(ui,s,duration);let (strip,_)=ui.allocate_exact_size(Vec2::new(ui.available_width().max(40.),48.),egui::Sense::hover());let x=|f:u16|strip.left()+4.+(strip.width()-8.)*f as f32/(duration-1).max(1) as f32;let y=strip.center().y;ui.painter().line_segment([egui::pos2(x(0),y),egui::pos2(x(duration-1),y)],Stroke::new(1.,Color32::GRAY));let mut retime=None;for(i,k)in s.position_keys.iter().enumerate(){let p=egui::pos2(x(k.frame.min(duration-1)),y);let r=ui.interact(Rect::from_center_size(p,Vec2::splat(16.)),ui.id().with(("pos-key",i)),egui::Sense::click_and_drag());ui.painter().add(egui::Shape::convex_polygon(vec![p+Vec2::new(0.,-5.),p+Vec2::new(5.,0.),p+Vec2::new(0.,5.),p+Vec2::new(-5.,0.)],IRIS,Stroke::NONE));if r.dragged(){if let Some(p)=r.interact_pointer_pos(){let n=((p.x-strip.left()-4.)/(strip.width()-8.)*(duration-1)as f32).round().clamp(0.,(duration-1)as f32)as u16;retime=Some((i,n));}}else if r.clicked(){self.frame=(title.timeline.start.ticks+k.frame as i64)as u64;seek=true;}}if let Some((i,n))=retime{s.retime_position_key(i,n,duration);}let mut remove=None;for (i,k) in s.position_keys.iter_mut().enumerate(){ui.horizontal_wrapped(|ui|{ui.label(format!("◆ {}",k.frame));ui.add(egui::DragValue::new(&mut k.position[0]).range(-1500..=1500).prefix("X "));ui.add(egui::DragValue::new(&mut k.position[1]).range(-1500..=1500).prefix("Y "));ui.checkbox(&mut k.smooth,"Suave");if ui.button("Ir").clicked(){self.frame=(title.timeline.start.ticks+k.frame as i64) as u64;seek=true;}if ui.button("×").clicked(){remove=Some(i);}});}if let Some(i)=remove{s.position_keys.remove(i);}});
         if !axes.is_empty(){ui.collapsing("Fuente variable",|ui|{for a in axes.iter(){let mut val=s.axes.iter().find(|x|x.tag==a.tag).map_or(a.default,|x|x.milli);if ui.add(egui::Slider::new(&mut val,a.min..=a.max).text(&a.tag)).changed(){s.axes.retain(|x|x.tag!=a.tag);if val!=a.default{s.axes.push(kt::Axis{tag:a.tag.clone(),milli:val});}}}});}else{ui.small("La fuente actual no tiene ejes variables.");}
         ui.collapsing("Texto 3D · geometría y luz",|ui|{
          let mut enabled=s.spatial.is_some();if ui.checkbox(&mut enabled,"Extrusión 3D real").changed(){if enabled{s.spatial=Some(douno_linear_render::spatial_title::Config::default());}else{s.spatial=None;}}
          if let Some(p)=&mut s.spatial{ui.small("Cámara virtual · capa 3D sobre gráficos 2D. Los ajustes 2D se conservan, pero quedan inactivos en este modo.");ui.add(egui::Slider::new(&mut p.depth,1..=250).text("Profundidad"));ui.add(egui::Slider::new(&mut p.camera_distance,2500..=6000).text("Distancia cámara"));ui.checkbox(&mut p.smooth_orientation,"Orientación suavizada");for i in 0..2{ui.label(if i==0{"Orientación inicial"}else{"Orientación final"});ui.add(egui::Slider::new(&mut p.yaw[i],-70..=70).text("Giro Y"));ui.add(egui::Slider::new(&mut p.pitch[i],-70..=70).text("Giro X"));ui.add(egui::Slider::new(&mut p.roll[i],-180..=180).text("Giro Z"));}ui.color_edit_button_srgb(&mut p.side);ui.label("Color lateral");ui.color_edit_button_srgb(&mut p.back);ui.label("Color posterior");ui.add(egui::Slider::new(&mut p.light_azimuth,-180..=180).text("Luz horizontal"));ui.add(egui::Slider::new(&mut p.light_elevation,0..=90).text("Luz vertical"));ui.add(egui::Slider::new(&mut p.ambient,0..=1000).text("Ambiente"));ui.add(egui::Slider::new(&mut p.intensity,0..=2000).text("Intensidad"));ui.add(egui::Slider::new(&mut p.metallic,0..=1000).text("Componente metálico"));ui.add(egui::Slider::new(&mut p.roughness,50..=1000).text("Rugosidad"));}
         });
         ui.collapsing("Relleno, contorno y revelado",|ui|{
          let a=s.appearance.get_or_insert_with(kt::Appearance::default);
          ui.horizontal_wrapped(|ui|{for(f,l)in [(kt::Fill::Solid,"Sólido"),(kt::Fill::Gradient,"Degradado"),(kt::Fill::Video,"Vídeo dentro del texto")]{ui.selectable_value(&mut a.fill,f,l);}});
          if a.fill==kt::Fill::Gradient{ui.color_edit_button_srgb(&mut a.gradient);ui.add(egui::Slider::new(&mut a.angle,-360..=360).text("Ángulo"));}
          if a.fill==kt::Fill::Video{ui.label("Fondo del recorte · usa el vídeo compuesto antes de gráficos");ui.color_edit_button_srgb(&mut a.backdrop);}
          ui.add(egui::Slider::new(&mut a.stroke,0..=40).text("Contorno / 1000"));ui.color_edit_button_srgb(&mut a.stroke_rgb);
          ui.add(egui::Slider::new(&mut a.shadow,0..=1000).text("Sombra"));ui.color_edit_button_srgb(&mut a.shadow_rgb);ui.add(egui::Slider::new(&mut a.shadow_offset[0],-100..=100).text("Sombra X"));ui.add(egui::Slider::new(&mut a.shadow_offset[1],-100..=100).text("Sombra Y"));
          ui.horizontal_wrapped(|ui|{for(r,l)in [(kt::Reveal::None,"Sin revelado"),(kt::Reveal::Left,"Izquierda"),(kt::Reveal::Right,"Derecha"),(kt::Reveal::Top,"Arriba"),(kt::Reveal::Bottom,"Abajo")]{ui.selectable_value(&mut a.reveal,r,l);}});
          ui.add(egui::Slider::new(&mut a.reveal_frames,1..=600).text("Duración revelado"));ui.add(egui::Slider::new(&mut a.feather,0..=100).text("Suavidad"));ui.add(egui::Slider::new(&mut a.arc,-120..=120).text("Arco tipográfico"));
         });
         ui.horizontal_wrapped(|ui|{if ui.add_enabled(s.animators.len()<4,egui::Button::new("Ascenso por letra")).clicked(){s.animators.push(kt::Animator::default());}if ui.add_enabled(s.animators.len()<4,egui::Button::new("Revelado por palabra")).clicked(){let mut a=kt::Animator::default();a.unit=kt::Unit::Word;a.offset=[0,0];a.stagger=6;s.animators.push(a);}if ui.add_enabled(s.animators.len()<4,egui::Button::new("Giro y escala")).clicked(){let mut a=kt::Animator::default();a.offset=[0,0];a.scale=500;a.rotation=-45000;s.animators.push(a);}});
         let mut remove=None;for(i,a)in s.animators.iter_mut().enumerate(){ui.push_id(i,|ui|{ui.collapsing(format!("Animador {}",i+1),|ui|{
          ui.horizontal_wrapped(|ui|{for(u,l)in [(kt::Unit::Cluster,"Letras ligadas"),(kt::Unit::Word,"Palabras"),(kt::Unit::Title,"Título")]{ui.selectable_value(&mut a.unit,u,l);}});
          ui.horizontal_wrapped(|ui|{for(o,l)in [(kt::Order::Forward,"Normal"),(kt::Order::Reverse,"Inverso"),(kt::Order::Seeded,"Aleatorio")]{ui.selectable_value(&mut a.order,o,l);}});
          if a.order==kt::Order::Seeded{ui.add(egui::DragValue::new(&mut a.seed).prefix("Semilla "));}
          ui.horizontal_wrapped(|ui|{for(f,l)in [(kt::Falloff::Hard,"Uniforme"),(kt::Falloff::Ramp,"Rampa"),(kt::Falloff::Triangle,"Triángulo"),(kt::Falloff::SmoothRamp,"Rampa suave"),(kt::Falloff::ReverseRamp,"Rampa inversa")]{ui.selectable_value(&mut a.falloff,f,l);}});
          let hi=a.range[1].saturating_sub(1);ui.add(egui::Slider::new(&mut a.range[0],0..=hi).text("Desde"));let lo=a.range[0]+1;ui.add(egui::Slider::new(&mut a.range[1],lo..=1000).text("Hasta"));ui.add(egui::Slider::new(&mut a.amount,0..=1000).text("Intensidad"));
          ui.add(egui::Slider::new(&mut a.start,0..=135).text("Inicio"));ui.add(egui::Slider::new(&mut a.duration,1..=135).text("Duración"));ui.add(egui::Slider::new(&mut a.stagger,0..=60).text("Retardo"));ui.horizontal_wrapped(|ui|{for(e,l)in [(kt::Ease::Linear,"Lineal"),(kt::Ease::Smooth,"Suave"),(kt::Ease::CubicOut,"Desacelerar"),(kt::Ease::CubicIn,"Acelerar"),(kt::Ease::CubicInOut,"Acelerar/desacelerar")]{ui.selectable_value(&mut a.ease,e,l);}});
          ui.add(egui::Slider::new(&mut a.offset[0],-2000..=2000).text("Desplazar X"));ui.add(egui::Slider::new(&mut a.offset[1],-2000..=2000).text("Desplazar Y"));ui.add(egui::Slider::new(&mut a.scale,10..=3000).text("Escala"));ui.add(egui::Slider::new(&mut a.rotation,-360000..=360000).text("Giro / 1000°"));ui.add(egui::Slider::new(&mut a.opacity,0..=1000).text("Alfa inicial"));if ui.button("Quitar animador").clicked(){remove=Some(i);}
         });});}if let Some(i)=remove{s.animators.remove(i);}
         if ui.add_enabled(!title.locked&&s.valid(),egui::Button::new("Aplicar diseño")).clicked(){action=Some(Action::Edit{ops:vec![Edit::SetTitleStyle{id:title.id.clone(),style:s.clone()}]});}
        });}}
        if ui.add_enabled(!title.locked,egui::Button::new("Editar texto y animación")).clicked(){self.title_edit=Some((title.id.clone(),comp.text.clone(),comp.template.clone()));}
        if title.effects.iter().any(|e|e==&format!("graphic-matte:{}",title.id))&&ui.add_enabled(!title.locked,egui::Button::new("Quitar máscara gráfica")).clicked(){action=Some(Action::Edit{ops:vec![Edit::RemoveGraphicMatte{id:title.id.clone()}]});}
        if let Some((owner,text,template))=&mut self.title_edit{if owner==&title.id{ui.text_edit_singleline(text);egui::ComboBox::from_id_salt(("title-motion",title.id.as_str())).selected_text(template.as_str()).show_ui(ui,|ui| components::menu_acotado(ui, |ui| {for (value,label) in [("rise","Subir"),("slide","Deslizar"),("center","Centrado")]{ui.selectable_value(template,value.into(),label);}}));if ui.add_enabled(!title.locked,egui::Button::new("Guardar título")).clicked(){action=Some(Action::Edit{ops:vec![Edit::SetTitleText{id:title.id.clone(),text:text.clone(),template:template.clone()}]});}}}
       }}}}
      });
      crate::desktop_contextual::group(ui,tab,crate::desktop_contextual::Section::Mask,"Rotoscopia · aislar sujeto",|ui|{
       let at=self.frame as i64-item.timeline.start.ticks;let n=item.timeline.end_exclusive.ticks-item.timeline.start.ticks;
       ui.small("1. Coloca el cursor en una imagen clara del sujeto. Selecciona hasta 120 cuadros para el seguimiento.");
       if ui.add_enabled(!item.locked&&(0..n).contains(&at),egui::Button::new("Marcar sujeto")).clicked(){self.roto_first=if n<=120{0}else{at as u64};self.roto_end=if n<=120{n as u64}else{at as u64+1};roto_pick=Some((id.clone(),at as usize));}
       if let Some((s,t))=&self.roto_seed{if s.item==*id&&s.revision==v.status.revision&&s.digest==v.status.document_sha256{
        ui.small("2. Pulsa puntos alrededor del sujeto; el contorno se cierra al calcular.");
        let size=t.size_vec2();let width=ui.available_width().min(460.);let(rect,response)=ui.allocate_exact_size(size*(width/size.x),egui::Sense::click());ui.painter().image(t.id(),rect,Rect::from_min_max(Pos2::ZERO,egui::pos2(1.,1.)),Color32::WHITE);
        let pos=|p:[u32;2]|rect.min+egui::vec2(p[0]as f32/1_000_000.*rect.width(),p[1]as f32/1_000_000.*rect.height());
        for p in &self.roto_points{ui.painter().circle_filled(pos(*p),3.,IRIS);}for p in self.roto_points.windows(2){ui.painter().line_segment([pos(p[0]),pos(p[1])],Stroke::new(1.5,IRIS));}
        if self.roto_points.len()>=3{ui.painter().line_segment([pos(self.roto_points[0]),pos(*self.roto_points.last().unwrap())],Stroke::new(1.,IRIS));}
        let mut changed=false;if response.clicked()&&self.roto_points.len()<64{if let Some(p)=response.interact_pointer_pos(){let uv=(p-rect.min)/rect.size();self.roto_points.push([(uv.x.clamp(0.,1.)*1_000_000.).round()as u32,(uv.y.clamp(0.,1.)*1_000_000.).round()as u32]);changed=true;}}
        ui.horizontal(|ui|{if ui.button("Quitar punto").clicked(){self.roto_points.pop();changed=true;}if ui.button("Limpiar").clicked(){self.roto_points.clear();changed=true;}});
        ui.label("Intervalo del efecto (cuadros del clip, fin exclusivo)");let anchor=s.frame as u64;ui.horizontal(|ui|{changed|=ui.add(egui::DragValue::new(&mut self.roto_first).range(anchor.saturating_sub(119)..=anchor).prefix("Desde ")).changed();changed|=ui.add(egui::DragValue::new(&mut self.roto_end).range(anchor+1..=(self.roto_first+120).min(n as u64)).prefix("Hasta ")).changed();});self.roto_end=self.roto_end.clamp(anchor+1,(self.roto_first+120).min(n as u64));
        changed|=ui.checkbox(&mut self.roto_soft,"Refinar bordes suaves").changed();
        if changed{self.roto_draft=None;self.roto_preview=None;self.roto_reviewed=false;}
        if ui.add_enabled(!item.locked&&self.roto_points.len()>=3,egui::Button::new("Seguir sujeto")).clicked(){roto_run=true;}
       }}
       if let Some(d)=&self.roto_draft{if d.item==*id&&d.revision==v.status.revision&&d.digest==v.status.document_sha256{
        ui.small(format!("3. Revisa los cuadros {}–{}. Verde oscuro: zona eliminada.",d.range_start,d.range_start+d.count as u64-1));
        if !self.panel.issues.is_empty(){
         ui.label(format!("{} cambios bruscos de área o posición",self.panel.issues.len()));
         if ui.button("Revisar siguiente salto").clicked(){
          self.roto_at=self.panel.issues.iter().copied().find(|&x|x>self.roto_at).unwrap_or(self.panel.issues[0]);self.roto_preview=None;self.roto_reviewed=false;
         }
        }
        if ui.button("Volver a marcar en este cuadro").clicked(){roto_pick=Some((id.clone(),d.range_start as usize+self.roto_at));}
        let changed=ui.add(egui::Slider::new(&mut self.roto_at,0..=d.count-1).text("Cuadro")).changed()|ui.checkbox(&mut self.roto_alpha,"Solo máscara").changed();
        if changed||self.roto_preview.is_none(){match d.overlay(self.roto_at,self.roto_alpha){Ok(rgb)=>self.roto_preview=Some(ctx.load_texture("roto-preview",egui::ColorImage::from_rgb([d.width,d.height],&rgb),Default::default())),Err(e)=>self.status=e.to_string()}}
        if let Some(t)=&self.roto_preview{let sz=t.size_vec2();ui.image((t.id(),sz*(ui.available_width().min(460.)/sz.x)));}
        ui.checkbox(&mut self.roto_reviewed,"Revisé el resultado");
        if ui.add_enabled(!item.locked&&self.roto_reviewed&&d.request.is_some(),egui::Button::new("Aplicar máscara al clip")).clicked(){roto_apply=true;}
        ui.separator();ui.label("Texto y gráficos");ui.small("Conserva el vídeo completo; usa la máscara solo en el intervalo del título. Fuera del intervalo queda normal.");for title in v.document.sequence.tracks.iter().filter(|t|t.role==Role::Graphics).flat_map(|t|&t.items){if let Source::Composition(comp)=&title.source{if let Some(comp)=v.document.sequence.compositions.get(comp){if comp.owner==*id{ui.label(&comp.text);ui.horizontal_wrapped(|ui|{if ui.add_enabled(self.roto_reviewed&&!title.locked,egui::Button::new("Detrás del sujeto")).clicked(){title_matte=Some((title.id.clone(),false));}if ui.add_enabled(self.roto_reviewed&&!title.locked,egui::Button::new("Dentro del sujeto")).clicked(){title_matte=Some((title.id.clone(),true));}});if title.effects.iter().any(|e|e==&format!("graphic-matte:{}",title.id))&&ui.button("Quitar máscara del texto").clicked(){action=Some(Action::Edit{ops:vec![Edit::RemoveGraphicMatte{id:title.id.clone()}]});}}}}}
       }}
      });
      crate::desktop_contextual::group(ui,tab,crate::desktop_contextual::Section::Motion,"Movimiento y exposición",|ui|{
       ui.horizontal_wrapped(|ui|{
        if ui.button("Acercar 15 %").clicked(){self.motion.zoom_ppm=1_150_000;}
        if ui.button("Centrar").clicked(){self.motion.x_ppm=0;self.motion.y_ppm=0;}
        if ui.button("Aclarar ½ paso").clicked(){self.motion.exposure_milli_ev=(self.motion.exposure_milli_ev+500).min(4000);}
       });
       ui.small("Ajusta y pulsa Aplicar al clip. Deshacer restaura el cambio anterior.");
       let motor_estado=match studio::panel_motor::estado(&v.document){Ok(e)=>e,Err(e)=>{ui.colored_label(crate::desktop_ui::tokens::WARNING,e.to_string());studio::panel_motor::EstadoMotor{solicitud:studio::panel_motor::Solicitud::Auto,journalado:false,digest:None}}};
       let motor_materiales=studio::panel_motor::materiales(&v.document);
       let m=&mut self.motion;
       let start=item.timeline.start.ticks as u64;let n=item.timeline.end_exclusive.ticks as u64-start;
       let ctx_catalogo=studio::catalogo_aplicar::ContextoCatalogo{frames_secuencia:v.document.sequence.frames.max(0) as u64,cursor:self.frame,clip_seleccionado:self.selection.clone(),journal:self.opened.clone(),fps_num:v.document.sequence.profile.fps.num,fps_den:v.document.sequence.profile.fps.den};
       let douno=self.espacio==douno_session::busqueda::Espacio::Douno;
       if let Some(op)=motion::show(ui,m,self.frame.checked_sub(start).filter(|f|*f<n),n,studio::timeline_effects::content_frame(item.source_range.start.ticks as u64,v.document.sequence.profile.fps),&motor_estado,&motor_materiales,&ctx_catalogo,douno){action=Some(op);}
       ui.collapsing("Estabilización · posición",|ui|{
        ui.small("2–120 cuadros · recalcula tras cambiar la fuente. Se detiene si no hay consenso.");
        for (name,radius) in [("Suave",3),("Fuerte",10),("Cámara fija",120)]{if ui.add_enabled(!item.locked&&(2..=120).contains(&n),egui::Button::new(name)).clicked(){camera=Some((id.clone(),v.status.revision,v.status.document_sha256.clone(),radius));}}
        if let Some(s)=&m.stabilization{ui.small(format!("Zoom automático {:.2} %",s.zoom_ppm as f64/10000.));if ui.button("Quitar corrección").clicked(){m.stabilization=None;}}
       });
       let mut zoom=m.zoom_ppm as f64/10000.;
       if ui.add(egui::Slider::new(&mut zoom,5.0..=800.0).text("Escala %")).changed(){m.zoom_ppm=(zoom*10000.).round() as u32;}
       for (label,val) in [("Horizontal %",&mut m.x_ppm),("Vertical %",&mut m.y_ppm)]{
        let mut amount=*val as f64/10000.;
        if ui.add(egui::DragValue::new(&mut amount).range(-400.0..=400.0).prefix(label)).changed(){*val=(amount*10000.).round() as i32;}
       }
       let mut angle=m.rotation_mdeg as f64/1000.;
       if ui.add(egui::DragValue::new(&mut angle).range(-3600.0..=3600.0).suffix("°").prefix("Rotación ")).changed(){m.rotation_mdeg=(angle*1000.).round() as i32;}
       let mut opacity=m.opacity_ppm as f64/10000.;
       if ui.add(egui::Slider::new(&mut opacity,0.0..=100.0).text("Opacidad %")).changed(){m.opacity_ppm=(opacity*10000.).round() as u32;}
       if (item.timeline.start.ticks..item.timeline.end_exclusive.ticks).contains(&(self.frame as i64)){if !m.channels.contains_key(&studio::timeline_effects::Param::Opacity){nodes::opacity(ui,m,self.frame-item.timeline.start.ticks as u64);}}
       let mut ev=m.exposure_milli_ev as f64/1000.;
       if ui.add(egui::Slider::new(&mut ev,-4.0..=4.0).text("Luz EV")).changed(){m.exposure_milli_ev=(ev*1000.).round() as i32;}
       if let Source::Media(source)=&item.source{
        if ui.add_enabled(!item.locked,egui::Button::new("Aplicar al clip")).clicked(){action=Some(Action::Edit{ops:vec![Edit::SetMotion{id:id.clone(),source_sha256:source.clone(),motion:self.motion.clone()}]});}
       }
      });
      if tab.shows(crate::desktop_contextual::Section::Edit){
      let at=self.frame as i64;
      let (a,b)=(item.timeline.start.ticks,item.timeline.end_exclusive.ticks);
      ui.collapsing("Recorte avanzado",|ui|{
      ui.label("Recortar en el cursor");
      let inside=!item.locked&&a<at&&at<b;
      ui.horizontal_wrapped(|ui|{
      for (name,start_frame,end_frame) in [("Quitar antes",at,b),("Quitar después",a,at)]{
       if ui.add_enabled(inside,egui::Button::new(name)).on_hover_text("Deja el espacio libre. El cuadro del cursor pertenece al lado derecho.").clicked(){
        action=Some(Action::Edit{ops:vec![Edit::TrimVideo{id:id.clone(),start_frame,end_frame}]});
       }
      }
      if ui.add_enabled(inside,egui::Button::new("Rizo de salida")).on_hover_text("Mueve también el material posterior de las otras pistas.").clicked(){
       action=Some(Action::Edit{ops:vec![Edit::RippleVideo{id:id.clone(),delta_frames:at-b}]});
      }
      });
      if let Ok(h)=studio::editorial_tools::handles(&v.document,id){
       ui.small(format!("Margen de origen   ·   {:.2} s antes   ·   {:.2} s después",h.backward_ticks as f64/48000.,h.forward_ticks as f64/48000.));
      }
      ui.separator();
      ui.horizontal_wrapped(|ui|{
      ui.label("Ajuste en cuadros");
      ui.add(egui::DragValue::new(&mut self.delta).range(-54000..=54000));
      if ui.add_enabled(!item.locked&&self.frame as i64>item.timeline.start.ticks&&(self.frame as i64)<item.timeline.end_exclusive.ticks,egui::Button::new("Cortar en cursor")).clicked(){
       let new_id=format!("v:split-{}-{}",v.status.revision,self.frame);
       action=Some(Action::Edit{ops:vec![Edit::SplitVideo{id:id.clone(),at_frame:self.frame as i64,new_id}]});
      }
      });
      ui.horizontal_wrapped(|ui|{
      if ui.add_enabled(!item.locked,egui::Button::new("Slip")).on_hover_text("Cambia el intervalo de origen sin mover el clip").clicked(){action=Some(Action::Edit{ops:vec![Edit::SlipVideo{id:id.clone(),delta_frames:self.delta}]});}
      if ui.add_enabled(!item.locked,egui::Button::new("Ripple · Salida")).clicked(){action=Some(Action::Edit{ops:vec![Edit::RippleVideo{id:id.clone(),delta_frames:self.delta}]});}
      if ui.add_enabled(!item.locked,egui::Button::new("Ripple · Entrada")).on_hover_text("Δ positivo consume entrada; conserva el inicio de timeline y el Out de origen. Ripple global.").clicked(){action=Some(Action::Edit{ops:vec![Edit::RippleStartVideo{id:id.clone(),delta_frames:self.delta}]});}
      if ui.add_enabled(!item.locked,egui::Button::new("Slide")).clicked(){action=Some(Action::Edit{ops:vec![Edit::SlideVideo{id:id.clone(),delta_frames:self.delta}]});}
      let right=v.document.sequence.tracks.iter().find(|t|t.role==Role::Video&&t.items.iter().any(|i|i.id==*id)).and_then(|t|t.items.iter().find(|i|i.timeline.start.ticks==item.timeline.end_exclusive.ticks));
      if ui.add_enabled(!item.locked&&right.is_some_and(|i|!i.locked),egui::Button::new("Roll")).clicked(){if let Some(right)=right{action=Some(Action::Edit{ops:vec![Edit::RollVideo{left:id.clone(),right:right.id.clone(),delta_frames:self.delta}]});}}
      });
      });
      }
      if self.aux_selection.is_none()&&ui.button(if item.locked{"Desbloquear grupo"}else{"Bloquear grupo"}).clicked(){action=Some(Action::Edit{ops:vec![Edit::SetLocked{id:id.clone(),locked:!item.locked}]});}
     });
    }
   }else if self.aux_selection.is_none(){ui.label("Selecciona un clip de video, audio o gráficos.");}
   if contextual&&self.aux_selection.is_none()&&tab.shows(crate::desktop_contextual::Section::Color){if let Some(v)=&self.view{ui.add_enabled_ui(!busy,|ui|{if let Some(a)=self.scene_draft.show(ui,v){action=Some(a);}if let Some(a)=studios::pipeline_panel(ui,v){action=Some(a);}});}}
   if !wide_layout&&self.room.page==Page::Color&&self.room.pane!=3{
    if crate::desktop_ui::enabled()&&tab.shows(crate::desktop_contextual::Section::Color){hdr_request|=self.instrumentos_color(ui,busy);}
   }
  });
  }}; }
  let mut dual_now=false;
  macro_rules! monitor_body { ($u:ident,$wide:expr,$height:expr) => {{ let ui=&mut *$u;
   // Cabecera del visor en una fila: Programa/Origen como texto
   // subrayado y Guías/Calidad como menús de texto, sin cajas.
   let header=|ui:&mut egui::Ui|{
    ui.spacing_mut().item_spacing.x=14.;
    if dual_now{let _=components::pestana_texto(ui,true,"Programa",28.,12.5,false);}
    else if components::pestana_texto(ui,!self.room.source.active,"Programa",28.,12.5,false).clicked(){self.room.source.active=false;}
    if !dual_now&&self.room.bin.current().is_some()&&components::pestana_texto(ui,self.room.source.active,"Origen",28.,12.5,false).clicked(){self.room.source.active=true;self.room.player=None;}
    self.compare_clip(ui);
    if !self.room.source.active{self.guides_menu(ui);}
    if let Some(shown)=self.shown{if shown!=self.frame{ui.label(RichText::new(format!("Vista {shown}")).font(crate::desktop_ui::tabular(11.)).color(crate::desktop_ui::tokens::MUTED));}}
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui|{
    ui.add_enabled_ui(!busy,|ui|{
     components::menu_texto(ui,"Calidad",28.,|ui|{
     let before=self.mode;
     ui.selectable_value(&mut self.mode,preview::Mode::Fast,"Rápido");
     ui.selectable_value(&mut self.mode,preview::Mode::Proof,"Proof");
     if cfg!(feature="gpu"){ui.selectable_value(&mut self.mode,preview::Mode::GpuPreview,"GPU Auto · experimental");}
     if before!=self.mode{seek=true;}if ui.add_enabled(self.mode!=preview::Mode::Proof&&self.graphic_gesture.is_none(),egui::Checkbox::new(&mut self.full_resolution,"Resolución nativa")).changed(){seek=true;}
     if self.indexed.is_some()&&self.indexed.as_ref()==self.view.as_ref().map(|v|&v.status.document_sha256){
       if ui.button("Desactivar proxies").clicked(){self.indexed=None;seek=true;}
     }else if ui.button("Proxies 480").on_hover_text("Preparar y verificar vídeo de la secuencia · máximo 8 GiB · sólo en Rápido reducido").clicked(){proxies=true;}
     if ui.button("Actualizar").clicked(){seek=true;}
     });
    });
    });
   };
   ui.horizontal(header);
   if self.room.page==Page::Graphics{
   // Una sola barra compacta (dominio + herramientas + menú de
   // capas contenido); el lienzo va junto al visor, nunca un
   // panel central de texto encima de él.
   if let Some((owner,id))=self.ws_mv3d_barra(ui,busy){picked=Some(owner);kinetic_pick=Some(id);}
   if preview::AsyncNativeGraphic::available(){let mut enabled=self.native_graphic.is_some();if ui.add_enabled(!busy&&self.graphic_gesture.is_none(),egui::Checkbox::new(&mut enabled,"Salida HDR nativa durante gesto (experimental)")).changed(){if enabled{self.native_graphic=Some(preview::AsyncNativeGraphic::new());self.hdr_status="HDR: habilitado para el próximo gesto".into();}else{self.native_graphic=None;self.hdr_status.clear();}}if !self.hdr_status.is_empty(){ui.small(&self.hdr_status);}}
   }
   let w=ui.available_width().max(80.);
   // Visor de tamaño estable: mismo alto en todo espacio para el
   // mismo ancho/aspecto; el cromo reservado no depende de qué
   // controles pinte el espacio.
   let aspecto=self.view.as_ref().map_or(16./9.,|v|v.document.sequence.profile.width.max(1) as f32/v.document.sequence.profile.height.max(1) as f32);
   // La cabecera de texto ocupa 28 px de los 72 reservados: el
   // resto va a la imagen (ancho) sin superar el aspecto ni
   // robar la fila de pistas en ventanas estrechas (24 px).
   let base=if $wide {$height}else{shell::alto_visor_estable(w,ui.available_height(),aspecto)};
   let h=viewport::alto_visor(w,base,aspecto,if $wide{40.}else{24.});
   // Motion/VFX/3D: visor protagonista + lienzo (curvas/grafo/
   // viewport) al lado con ancho de sobra o debajo acotado en
   // columna estrecha. Sin doble visor ni origen, que ya mandan.
   let reparto=if self.room.page==Page::Graphics&&!dual_now&&!self.room.source.active{
    motion_vfx_3d::reparto_lienzo(w,h,self.ws_mv3d.dominio())
   }else{
    motion_vfx_3d::Reparto{visor_ancho:w,visor_alto:h,lienzo:None}
   };
   let alto_total=match reparto.lienzo{Some((_,lh,false))=>reparto.visor_alto+lh+8.,_=>reparto.visor_alto};
   let(total,_)=ui.allocate_exact_size(Vec2::new(w,alto_total),egui::Sense::hover());
   let rect=Rect::from_min_size(total.min,Vec2::new(reparto.visor_ancho,reparto.visor_alto));
   if let Some((lw,lh,al_lado))=reparto.lienzo{
    let lienzo_rect=if al_lado{
     Rect::from_min_size(egui::pos2(total.right()-lw,total.top()),Vec2::new(lw,lh))
    }else{
     Rect::from_min_size(egui::pos2(total.left(),total.top()+reparto.visor_alto+8.),Vec2::new(lw,lh))
    };
    let mut hijo=ui.new_child(egui::UiBuilder::new().id_salt("mv3d-lienzo").max_rect(lienzo_rect).layout(egui::Layout::top_down(egui::Align::Min)));
    self.ws_mv3d_lienzo(&mut hijo,busy,&mut action,&mut seek);
   }
   ui.painter().rect_filled(rect,0.,Color32::from_rgb(9,10,13));
   if self.room.source.active&&self.room.bin.current().is_some(){
    if let Some(v)=&self.view{self.room.source.show(ui,rect,&mut self.room.bin,v,busy);}
   }else{
   if let (Some(cut),Some(dir),Some(view))=(self.drag.as_ref().filter(|d|d.edge!=0&&self.view.as_ref().is_some_and(|v|v.document.sequence.tracks.iter().any(|t|t.id==d.track&&t.role==Role::Video))).map(|d|d.candidate),&self.opened,&self.view){
    self.pair.get_or_insert_with(Default::default).paint(ui,rect,dir,view,cut);
   }else if let Some(t)=&self.texture{let size=t.size_vec2();let scale=(rect.width()/size.x).min(rect.height()/size.y);let dst=Rect::from_center_size(rect.center(),size*scale);ui.painter().image(t.id(),dst,Rect::from_min_max(Pos2::ZERO,egui::pos2(1.,1.)),Color32::WHITE);
    self.wipe(ui,dst);
    suite::guides(ui.painter(),dst,*self.room.suite.workspace(self.room.workspace));
    self.pixel_probe(ui,dst);
    if !busy&&self.shown==Some(self.frame)&&self.room.page==Page::Graphics{
     let to_screen=|p:[f32;2]|dst.center()+Vec2::new(p[0],p[1])*dst.height();
     if self.graphic_gesture.is_none(){
      let response=ui.interact(dst,ui.id().with("graphic-pick"),egui::Sense::click());
      if response.clicked(){if let (Some(p),Some(scene),Some(v))=(response.interact_pointer_pos(),&self.pick_scene,&self.view){
       let q=(p-dst.center())/dst.height();let hits=scene.hits([q.x,q.y]);let current=self.kinetic_edit.as_ref().map(|x|x.0.as_str());let alt=ctx.input(|i|i.modifiers.alt);
       let ids=hits.into_iter().filter_map(|id|{let item=v.document.sequence.tracks.iter().filter(|t|t.role==Role::Graphics).flat_map(|t|&t.items).find(|i|i.id==id&&!i.locked)?;let Source::Composition(c)=&item.source else{return None};Some((id,v.document.sequence.compositions.get(c)?.owner.clone()))}).collect::<Vec<_>>();
       if !ids.is_empty(){let i=if alt{current.and_then(|c|ids.iter().position(|(id,_)|id==c)).map_or(0,|i|(i+1)%ids.len())}else{0};let(id,owner)=&ids[i];if current!=Some(id.as_str()){picked=Some(owner.clone());kinetic_pick=Some(id.clone());}}
      }}
     }
     if let (Some((id,s,_)),Some(v))=(&mut self.kinetic_edit,&self.view){
      if let Some(title)=v.document.sequence.tracks.iter().filter(|t|t.role==Role::Graphics).flat_map(|t|&t.items).find(|i|i.id==*id&&!i.locked&&i.timeline.start.ticks<=self.frame as i64&&(self.frame as i64)<i.timeline.end_exclusive.ticks){
       let at=(self.frame as i64-title.timeline.start.ticks) as u16;let keyed=s.spatial.is_none()&&!s.position_keys.is_empty();let pos=if keyed{s.position_at(f64::from(at))}else{s.position.map(f64::from)};
       let anchor=to_screen([pos[0] as f32/1000.,pos[1] as f32/1000.]);let o=s.object.unwrap_or_default();let pivot=if s.spatial.is_some(){anchor}else{anchor+Vec2::new(o.pivot[0] as f32,o.pivot[1] as f32)*(dst.height()/1000.)};
       let bounds=self.pick_scene.as_ref().and_then(|p|p.bounds(id)).map(|b|Rect::from_min_max(to_screen([b[0],b[1]]),to_screen([b[2],b[3]])));
       if let Some(b)=bounds{ui.painter().rect_stroke(b,0.,Stroke::new(1.,IRIS),egui::StrokeKind::Inside);}
       let tool=self.graphic_gesture.as_ref().map_or(self.graphic_tool,|g|g.tool);
       if !matches!(tool,GraphicTool::Tilt|GraphicTool::Depth)||s.spatial.is_some(){
        let handle=match tool{GraphicTool::Move=>anchor,GraphicTool::Scale=>bounds.map_or(pivot+Vec2::new(40.,30.),|b|b.right_bottom()),GraphicTool::Rotate=>bounds.map_or(pivot+Vec2::new(0.,-40.),|b|egui::pos2(b.center().x,b.top()-18.)),GraphicTool::Tilt=>anchor+Vec2::new(30.,-30.),GraphicTool::Depth=>anchor+Vec2::new(30.,30.)};
        let response=ui.interact(Rect::from_center_size(handle,Vec2::splat(24.)),ui.id().with(("title-anchor",id.as_str())),egui::Sense::drag());
        ui.painter().circle_stroke(handle,9.,Stroke::new(2.,IRIS));ui.painter().line_segment([pivot,handle],Stroke::new(1.,IRIS));ui.painter().circle_filled(pivot,3.,IRIS);
        if response.drag_started(){if let Some(origin)=ctx.input(|i|i.pointer.press_origin()){self.graphic_gesture=Some(GraphicGesture{tool,center:pivot,id:id.clone(),revision:v.status.revision,frame:self.frame,original:s.clone(),origin,position:pos,last:None});}}
        if let Some(g)=&self.graphic_gesture{if g.id==*id&&g.frame==self.frame&&g.revision==v.status.revision&&ctx.input(|i|i.pointer.primary_down()||i.pointer.button_released(egui::PointerButton::Primary)){if let Some(pointer)=ctx.input(|i|i.pointer.interact_pos()){
         let mut delta=pointer-g.origin;let shift=ctx.input(|i|i.modifiers.shift);let mut next=g.original.clone();
         match g.tool{
          GraphicTool::Move=>{if shift{if delta.x.abs()>=delta.y.abs(){delta.y=0.;}else{delta.x=0.;}}let mut p=[(g.position[0]+f64::from(delta.x/dst.height()*1000.)).round().clamp(-1500.,1500.) as i32,(g.position[1]+f64::from(delta.y/dst.height()*1000.)).round().clamp(-1500.,1500.) as i32];if self.snap{let tol=6000./dst.height();for x in &mut p{if (*x as f32).abs()<=tol{*x=0;}}}if keyed{next.put_position_key(at,p,true);}else{next.position=p;}},
          GraphicTool::Scale=>{let d=(g.origin-g.center).length().max(4.);let k=(pointer-g.center).length()/d;let mut o=g.original.object.unwrap_or_default();let mut q=(o.scale as f32*k).round();if shift{q=(q/100.).round()*100.;}o.scale=q.clamp(100.,4000.) as u16;next.object=(o!=kt::ObjectTransform::default()).then_some(o);},
          GraphicTool::Rotate=>{let a=g.origin-g.center;let b=pointer-g.center;let mut angle=(a.x*b.y-a.y*b.x).atan2(a.dot(b)).to_degrees();if shift{angle=(angle/15.).round()*15.;}if let Some(c)=&mut next.spatial{c.roll=shift_pair(c.roll,angle.round() as i16,-180,180);}else{let mut o=g.original.object.unwrap_or_default();o.rotation=(o.rotation as f32+angle*1000.).round().clamp(-360000.,360000.) as i32;next.object=(o!=kt::ObjectTransform::default()).then_some(o);}},
          GraphicTool::Tilt=>{if let Some(c)=&mut next.spatial{c.yaw=shift_pair(c.yaw,(delta.x*0.5).round().clamp(-140.,140.) as i16,-70,70);c.pitch=shift_pair(c.pitch,(delta.y*0.5).round().clamp(-140.,140.) as i16,-70,70);}},
          GraphicTool::Depth=>{if let Some(c)=&mut next.spatial{c.depth=(c.depth as f32+delta.x).round().clamp(1.,250.) as u16;}}
         }if next.valid(){*s=next;}
        }}}
       }
      }
     }
    }
   }
   else if self.waiting||busy{ui.painter().text(rect.center(),egui::Align2::CENTER_CENTER,"Preparando…",egui::FontId::proportional(14.),Color32::GRAY);}
   else if self.view.as_ref().is_some_and(|v|studio::cut_room::end(v)>0){
    ui.painter().text(rect.center(),egui::Align2::CENTER_CENTER,if self.view.as_ref().is_some_and(|v|v.document.has_picture()){"Vista no disponible"}else{"Solo audio"},egui::FontId::proportional(15.),Color32::GRAY);
   }else{
    let empty=self.room.bin.is_empty();
    let p=suite::drop_target(ui,rect,empty);
    let title=if empty{"Importar medios"}else{"Añadir al montaje"};
    let r=Rect::from_center_size(p-egui::vec2(0.,10.),egui::vec2(155.,34.));
    if ui.put(r,direct::primary(title)).clicked(){
     if empty{self.browse(ctx,picker::Pick::Import);}else if let Some(v)=&self.view{
      placement=Some(self.room.bin.placement(v,&self.room.bin.target,0));
     }
    }
    ui.painter().text(p+egui::vec2(0.,28.),egui::Align2::CENTER_CENTER,if empty{"Arrastra archivos o pulsa Ctrl+I"}else{"Arrastra un medio a una pista"},egui::FontId::proportional(13.),Color32::LIGHT_GRAY);
   }
   if !$wide{self.transport(ui,busy,&mut seek,&mut transport);}
   }
   if let Some((id,s,_))=&self.kinetic_edit{ui.horizontal_wrapped(|ui|{ui.small(if self.graphic_gesture.is_some(){"BORRADOR · composición residente provisional · Esc cancela"}else{"Arrastra el ancla: vista provisional y una operación al soltar."});if ui.add_enabled(!busy&&s.valid(),egui::Button::new("Aplicar gráfico")).clicked(){action=Some(Action::Edit{ops:vec![Edit::SetTitleStyle{id:id.clone(),style:s.clone()}]});}});}
   w
  }}; }
  macro_rules! timeline_body { ($u:ident,$width:expr) => {{ let ui=&mut *$u;let w=$width;
   if let Some(v)=&self.view{
    let seq=&v.document.sequence;
    let max=seq.frames.saturating_sub(1) as u64;
    if !busy && self.drag.is_none() && self.graphic_gesture.is_none() && !ctx.wants_keyboard_input() && !ctx.is_using_pointer(){
     use egui::{Modifiers as M,Key as K};
     ctx.input_mut(|i|{
      if i.consume_key(M::CTRL,K::Z)&&v.status.undo_depth>0{action=Some(Action::Undo);}
      else if (i.consume_key(M::CTRL,K::Y)||i.consume_key(M::CTRL|M::SHIFT,K::Z))&&v.status.redo_depth>0{action=Some(Action::Redo);}
      else {
       let old=self.frame;
       if i.consume_key(M::ALT,K::ArrowLeft){if let Some(n)=self.panel.cues.iter().map(|c|c.start+self.panel.shift).filter(|&n|n>=0&&n<old as i64).max(){self.frame=n as u64}}
       else if i.consume_key(M::ALT,K::ArrowRight){if let Some(n)=self.panel.cues.iter().map(|c|c.start+self.panel.shift).filter(|&n|n>old as i64&&n<=max as i64).min(){self.frame=n as u64}}
       else if i.consume_key(M::ALT,K::Space){if let Some(c)=self.panel.cues.iter().find(|c|(c.start+self.panel.shift..c.end+self.panel.shift).contains(&(old as i64))){self.panel.desk.listen=Some(((c.start+self.panel.shift).max(0) as u64,((c.end+self.panel.shift)as u64).min(max+1)))}}
       else if i.consume_key(M::SHIFT,K::ArrowLeft)||i.consume_key(M::SHIFT,K::ArrowRight){
        let ids=self.tools.ids(self.aux_selection.as_deref().or(self.selection.as_deref()));
        let delta=if i.key_down(K::ArrowLeft){-1}else{1};
        match studio::editorial_tools::selection_action(&v.document,&ids,Some(delta)){
         Ok(a)=>action=Some(a),Err(e)=>self.room.error=Some(e.to_string()),
        }
       }
       else if i.consume_key(M::NONE,K::ArrowLeft){self.frame=old.saturating_sub(1);}
       else if i.consume_key(M::NONE,K::ArrowRight){self.frame=old.saturating_add(1).min(max);}
       else if i.consume_key(M::NONE,K::Home){self.frame=0;}
       else if i.consume_key(M::NONE,K::End){self.frame=max;}
       seek|=old!=self.frame;
      }
     });
    }
    let fps=f64::from(seq.profile.fps.num)/f64::from(seq.profile.fps.den);
    // Barra de timeline en una fila de iconos agrupados:
    // historial | cortar/borrar/cerrar | anterior/siguiente |
    // zoom | imán/marcas/bucle | pista. Nombre y atajo en el
    // tooltip; ningún botón con texto. LUMA espacioso, DOUNO denso.
    let luma=self.espacio==douno_session::busqueda::Espacio::Luma;
    let alto_barra=if luma{32.}else{28.};
    ui.horizontal_wrapped(|ui|{
     ui.spacing_mut().item_spacing=Vec2::new(if luma{4.}else{2.},4.);
     timeline::historial(ui,v,busy||self.drag.is_some(),luma,&mut action);
     components::separador_vertical(ui,alto_barra);
     let at=self.frame as i64;
     let focus=self.tools.ids(self.aux_selection.as_deref().or(self.selection.as_deref()));
     let single=self.graphic_gesture.is_none()&&!ctx.wants_keyboard_input()&&ctx.input_mut(|i|i.consume_key(egui::Modifiers::CTRL,egui::Key::K));
     let shortcut=self.graphic_gesture.is_none()&&!ctx.wants_keyboard_input()&&ctx.input_mut(|i|i.consume_key(egui::Modifiers::CTRL|egui::Modifiers::SHIFT,self.panel.cut_key()));
     let cuts={
      let targets=self.tools.cut_targets();
      let mut cuts=studio::editorial::cut_targeted(&v.document,at,v.status.revision,targets);
      if single&&!focus.is_empty(){
       cuts.retain(|op|matches!(op,Edit::SplitVideo{id,..} if focus.contains(id)));
       if cuts.is_empty(){self.room.error=Some("Sitúa el cursor dentro del video seleccionado en una pista objetivo.".into());}
      }
      cuts
     };
     let enabled=!busy&&!cuts.is_empty()&&cuts.len()<=64&&self.drag.is_none();
     let button=timeline::boton_icono(ui,enabled,false,"Cortar",timeline::IconoTimeline::Cortar,luma)
         .on_hover_text("Cortar · Corta las pistas objetivo con su audio. Ctrl+K limita el corte al video seleccionado.");
     if enabled&&(single||shortcut||button.clicked()){action=Some(Action::Edit{ops:cuts});}
     timeline::borrar_y_cerrar(ui,v,&mut self.tools,self.aux_selection.as_deref().or(self.selection.as_deref()),self.frame,busy||self.drag.is_some(),luma,&mut action,&mut self.room.error);
     ui.add_enabled_ui(!busy&&self.drag.is_none(),|ui|{
      if timeline::boton_icono(ui,true,self.trim_edges,"Recorte",timeline::IconoTimeline::Recorte,luma)
       .on_hover_text("Recorte · Arrastra la mitad izquierda o derecha. Las dos imágenes muestran la secuencia actual alrededor del borde. Esc cancela.")
       .clicked(){self.trim_edges=!self.trim_edges;}
     });
     self.tools.cut_targets_menu(ui,v);
     components::separador_vertical(ui,alto_barra);
     self.indice.asegurar(v);
     let prev=self.indice.corte_video(at,false,seq.frames);
     let next=self.indice.corte_video(at,true,seq.frames);
     for (name,icono,target,key) in [("Anterior",timeline::IconoTimeline::Anterior,prev,egui::Key::ArrowUp),("Siguiente",timeline::IconoTimeline::Siguiente,next,egui::Key::ArrowDown)]{
      let keyboard=!busy&&self.graphic_gesture.is_none()&&self.drag.is_none()&&!ctx.wants_keyboard_input()
       &&ctx.input_mut(|i|i.consume_key(egui::Modifiers::NONE,key));
      if timeline::boton_icono(ui,!busy&&target.is_some(),false,name,icono,luma)
       .on_hover_text(format!("{name} corte · {}",if name=="Anterior"{"↑"}else{"↓"}))
       .clicked()||keyboard{
       if let Some(n)=target{self.frame=n as u64;seek=true;}
      }
     }
     components::separador_vertical(ui,alto_barra);
     ui.add_enabled_ui(self.drag.is_none()&&self.room.bin.drag.is_none(),|ui|{
      self.room.nav.controls(ui,&mut self.zoom,&mut self.room.fit,w,v,&focus,self.frame,luma);
     });
     components::separador_vertical(ui,alto_barra);
     if timeline::boton_icono(ui,true,self.snap,"Imán",timeline::IconoTimeline::Iman,luma)
      .on_hover_text("Imán · Ajusta arrastres y colocaciones a cortes y marcas")
      .clicked(){self.snap=!self.snap;}
     ui.add_enabled_ui(!busy&&self.drag.is_none()&&self.graphic_gesture.is_none(),|ui|{
      self.room.review.menu(ui,&self.index,v.status.revision,self.frame,fps,[self.audio_start,self.audio_end],&mut review,luma);
     });
     components::separador_vertical(ui,alto_barra);
     let pista=egui::menu::menu_custom_button(ui,egui::Button::new("").frame(false).min_size(Vec2::splat(alto_barra)),|ui| components::menu_acotado(ui, |ui| {
      for (role,name,prefix) in [(Role::Video,"Video","V"),(Role::Dialogue,"Audio","A")]{
       if ui.add_enabled(!busy,egui::Button::new(name)).clicked(){
        if let Some(id)=(1..=65).map(|n|format!("{prefix}{n}")).find(|id|seq.tracks.iter().all(|t|&t.id!=id)){
         let op=if role==Role::Video{Edit::AddVideoTrack{id}}else{Edit::AddDialogueTrack{id}};
         action=Some(Action::Edit{ops:vec![op]});
        }
        ui.close_menu();
       }
      }
     }));
     pista.response.widget_info(||egui::WidgetInfo::labeled(egui::WidgetType::Button,ui.is_enabled(),"+ Pista"));
     timeline::pintar_icono(ui,pista.response.rect,ui.is_enabled(),false,pista.response.hovered(),timeline::IconoTimeline::MasPista);
     pista.response.on_hover_text("Añadir pista");
    });
    let rows=seq.tracks.iter().filter(|t|t.role==Role::Graphics).chain(seq.tracks.iter().filter(|t|t.role==Role::Video).rev()).chain(seq.tracks.iter().filter(|t|matches!(t.role,Role::Dialogue|Role::Music))).collect::<Vec<_>>();
    let scale=self.zoom;let label=viewport::LABEL;let rh=self.room.suite.workspace(self.room.workspace).track_height(ui.available_height(),rows.len(),self.room.suite.focus==suite::Focus::Tracks);let ruler=23.;
    let viewport=ui.available_rect_before_wrap();
    let pan=self.drag.is_some()||self.room.bin.drag.is_some()||ctx.input(|i|i.pointer.primary_down());
    let scrolled=self.room.nav.scroll(self.frame,scale,w,pan).show(ui,|ui|{
     let width=(seq.frames as f32*scale+label+18.).max(w-2.);
     let height=ruler+rh*rows.len() as f32+8.;
     let (canvas,_)=ui.allocate_exact_size(Vec2::new(width,height),egui::Sense::hover());
     let x0=canvas.left()+label;let y0=canvas.top()+ruler;
     let screen=ui.clip_rect().intersect(viewport);
     let head=screen.left()+label;
     let top=screen.top();
     let divider=top+ruler;
     let ruler_rect=Rect::from_min_max(egui::pos2(head,top),egui::pos2(screen.right(),divider));
     let clip=Rect::from_min_max(egui::pos2(head,divider),screen.max);
     let ruler_paint=ui.painter().with_clip_rect(ruler_rect);
     let painter=&ruler_paint;
     viewport::ruler(painter,ruler_rect,x0,scale,fps,seq.frames);
     if self.room.page==Page::Color{self.layers.ruler(painter,ruler_rect,x0,scale);}
     ui.painter().text(egui::pos2(screen.left()+4.,top+8.),egui::Align2::LEFT_CENTER,
         format!("{fps:.2} fps"),egui::FontId::monospace(10.),crate::desktop_quality::ruler_text());
     for &(mark,strength) in &self.panel.hits{if strength>=self.panel.threshold{let x=x0+mark as f32*scale;if !crate::desktop_quality::visible_x(clip,x,x){continue}painter.line_segment([egui::pos2(x,divider-8.),egui::pos2(x,divider)],Stroke::new(2.,Color32::GOLD));}}
     if let Some(Edit::Assembly{cuts,remove,..})=&self.panel.desk.plan{
      for [a,b] in remove{if !crate::desktop_quality::visible_x(clip,x0+*a as f32*scale,x0+*b as f32*scale){continue}painter.rect_filled(Rect::from_min_max(egui::pos2(x0+*a as f32*scale,top),egui::pos2(x0+*b as f32*scale,divider)),0.,Color32::from_rgba_unmultiplied(225,65,55,115));}
      for at in cuts{let x=x0+*at as f32*scale;if !crate::desktop_quality::visible_x(clip,x,x){continue}painter.line_segment([egui::pos2(x,top),egui::pos2(x,divider)],Stroke::new(2.,Color32::LIGHT_GREEN));}
     }
     let flag=review::ruler(ui,ruler_rect,x0,scale,&self.index.markers,[self.audio_start,self.audio_end],self.room.review.looping||self.audio_start>0||self.audio_end<max+1);
     let rr=ui.interact(ruler_rect,ui.id().with("ruler"),egui::Sense::click_and_drag());
     if !busy&&rr.clicked()&&flag.is_some(){review=flag.map(review::Intent::Jump);}
     else if !busy&&(rr.clicked()||rr.dragged()){if let Some(p)=rr.interact_pointer_pos(){self.frame=(((p.x-x0)/scale).round().max(0.) as u64).min(max);seek=true;}}
     let painter=&ui.painter().with_clip_rect(clip);
     let area=Rect::from_min_max(egui::pos2(x0,y0),canvas.max).intersect(clip);
     let selected_group=self.aux_selection.as_deref().or(self.selection.as_deref())
       .and_then(|id|self.indice.grupo(id));
     let track_clip=Rect::from_min_max(egui::pos2(screen.left(),divider),egui::pos2(head,screen.bottom()));
     if let Some(pos)=self.room.marquee.start(ui,area,!busy&&self.drag.is_none()&&self.room.bin.drag.is_none()){
      box_selection=Some(Default::default());
      self.frame=(((pos.x-x0)/scale).floor().max(0.) as u64).min(max);
      seek=true;
     }
     for (row,t) in rows.iter().enumerate(){
      let y=y0+row as f32*rh;
      if y+rh<clip.top()||y>clip.bottom(){continue}
      let bg=Rect::from_min_max(egui::pos2(canvas.left(),y),egui::pos2(canvas.right(),y+rh-2.));
      painter.rect_filled(bg,2.,if row%2==0{crate::desktop_ui::tokens::PANEL}else{crate::desktop_ui::tokens::FIELD});
      // Separador de grupo de pistas: gráficos | video | audio se
      // leen como territorios, no como filas sueltas.
      if row>0{let grupo=|r:&Role|match r{Role::Graphics=>0,Role::Video=>1,_=>2};if grupo(&rows[row-1].role)!=grupo(&t.role){painter.line_segment([egui::pos2(canvas.left(),y-1.),egui::pos2(canvas.right(),y-1.)],Stroke::new(1.,crate::desktop_ui::tokens::ACCENT_TEXT));}}
      let track_locked=studio::editorial_tools::track_locked(&v.document,&t.id);
      let label_rect=Rect::from_min_size(egui::pos2(screen.left(),y),egui::vec2(label-4.,rh-2.));
      ui.set_clip_rect(track_clip);
      let header=ui.painter().clone();
      let sound=matches!(t.role,Role::Dialogue|Role::Music);
      let lock_hit=if sound{Rect::from_min_max(egui::pos2(label_rect.right()-13.,label_rect.top()),label_rect.max)}else{label_rect};
      let click=ui.interact(lock_hit,ui.id().with(("track",&t.id)),egui::Sense::click()).on_hover_text(if track_locked{"Desbloquear pista"}else{"Bloquear pista"});
      if click.clicked()&&!busy{action=Some(Action::Edit{ops:vec![Edit::SetTrackLocked{track:t.id.clone(),locked:!track_locked}]});}
      header.rect_filled(label_rect,3.,if track_locked{Color32::from_rgb(78,56,20)}else if click.hovered(){Color32::from_gray(61)}else{crate::desktop_ui::tokens::FIELD});
      direct::track_label(&header.with_clip_rect(label_rect.intersect(track_clip)),label_rect,track_locked,&t.id,sound);
      if sound&&direct::audio_switches(ui,label_rect,&t.id,&mut self.mix,busy){
       self.mix_report=None;
       if self.room.player.is_some(){transport=Some(transport::Control::Play);}
      }
      ui.set_clip_rect(clip);
      let ventana_inicio=(((clip.left()-x0)/scale).floor() as i64).saturating_sub(2);
      let ventana_fin=(((clip.right()-x0)/scale).ceil() as i64).saturating_add(2);
      for indice_item in self.indice.visibles(&t.id,ventana_inicio,ventana_fin){
       let i=&t.items[indice_item];
       let a=i.timeline.start.ticks;let b=i.timeline.end_exclusive.ticks;
       let r=Rect::from_min_max(egui::pos2(x0+a as f32*scale,y+3.),egui::pos2((x0+b as f32*scale-1.).max(x0+a as f32*scale+1.),y+rh-5.));
       if !r.intersects(clip){continue}
       self.room.marquee.include(v,&t.role,i,r,track_locked);
       let selected=self.aux_selection.as_ref().or(self.selection.as_ref())==Some(&i.id)||self.tools.selected(&i.id);
       let linked=!selected&&selected_group.is_some()&&i.linked_group==selected_group;
       let col=if selected{crate::desktop_ui::accent()}else{match t.role{Role::Video=>Color32::from_rgb(90,101,144),Role::Graphics=>Color32::from_rgb(135,102,159),Role::Dialogue=>Color32::from_rgb(75,131,115),Role::Music=>Color32::from_rgb(89,115,96)}};
       let role_color=match t.role{Role::Video=>crate::desktop_ui::tokens::VIDEO,Role::Graphics=>crate::desktop_ui::tokens::GRAPHICS,Role::Dialogue=>crate::desktop_ui::tokens::DIALOGUE,Role::Music=>crate::desktop_ui::tokens::AMBIENCE};
       let role_color=self.index.tint(&i.id,&t.role).unwrap_or(role_color);
       components::paint_clip(painter,r,selected,col,role_color);
       let inner=Rect::from_min_max(r.min+Vec2::new(3.,15.),r.max-Vec2::splat(3.));
       self.room.bin.clip(ui,inner,&t.role,i);
       let text=||match &i.source{Source::Composition(id)=>seq.compositions.get(id).map(|c|c.text.clone()).unwrap_or_else(||i.id.clone()),Source::Media(id)|Source::Loop(id)=>self.room.bin.name(id).map(str::to_owned).or_else(||seq.assets.get(id).and_then(|a|std::path::Path::new(&a.path).file_name()).map(|x|x.to_string_lossy().into_owned())).unwrap_or_else(||i.id.clone())};
       if linked && r.width()>24.{viewport::linked(painter,r);}
       let mut title_rect=r;
       if linked { title_rect.min.x=title_rect.min.x.max(clip.left())+8.; }
       if r.width()>24.{viewport::clip_title(painter,title_rect,format!("{}{}",if i.locked{"🔒 "}else{""},text()),b-a,fps,selected);}
       let independent=t.role==Role::Dialogue&&i.linked_group.is_none()&&i.effects.is_empty();
       if (t.role==Role::Video||independent)&&!busy{
        if self.trim_edges&&!i.locked&&!track_locked{for x in [r.left()+1.,r.right()-1.]{painter.line_segment([egui::pos2(x,r.top()),egui::pos2(x,r.bottom())],Stroke::new(2.,IRIS));}}
        let res=ui.interact(r,ui.id().with(&i.id),egui::Sense::click_and_drag());
        viewport::grips(painter,r,(selected||res.hovered())&&!i.locked&&!track_locked&&self.drag.is_none());
        crate::desktop_quality::describe_clip(&res,painter,||format!("{} · {} · cuadros {} a {}{}",t.id,text(),a,b,if i.locked{" · bloqueado"}else{""}));
        if !track_locked&&!i.locked&&res.hovered()&&ui.input(|i|i.pointer.hover_pos().is_some_and(|p|self.trim_edges||r.width()>20.&&(p.x-r.left()<7.||r.right()-p.x<7.))){ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);}
        if direct::clip_menu(&res,v,i,self.frame as i64,!independent,track_locked,&mut action,&mut self.room.error)||res.double_clicked(){
         reveal=Some(i.id.clone());
        }
        if res.clicked()||res.secondary_clicked(){if independent{aux_picked=Some(i.id.clone());}else{picked=Some(i.id.clone());}self.frame=res.interact_pointer_pos().map_or(a,|p|(((p.x-x0)/scale).floor()as i64).clamp(a,b-1)) as u64;seek=true;}
        if res.drag_started_by(egui::PointerButton::Primary)&&!i.locked&&!track_locked{
         if let Some(origin)=ctx.input(|i|i.pointer.press_origin()){let edge=if !self.trim_edges&&(r.width()<=20.||origin.x-r.left()>=7.&&r.right()-origin.x>=7.){0}else if origin.x<r.center().x{-1}else{1};if independent{aux_picked=Some(i.id.clone());}else{picked=Some(i.id.clone());}self.drag=Some(Drag{edge,end:b,id:i.id.clone(),start:a,track:t.id.clone(),destination:t.id.clone(),candidate:if edge==1{b}else{a},origin_x:origin.x,valid:true});}
        }
       }else if crate::desktop_ui::enabled()&&!busy&&self.drag.is_none()&&self.graphic_gesture.is_none(){
        let res=ui.interact(r,ui.id().with(&i.id),egui::Sense::click());crate::desktop_quality::describe_clip(&res,painter,||format!("{} · {} · cuadros {} a {}{}",t.id,text(),a,b,if i.locked{" · bloqueado"}else{""}));
        if res.clicked(){aux_picked=Some(i.id.clone());self.frame=res.interact_pointer_pos().map_or(a,|p|(((p.x-x0)/scale).floor()as i64).clamp(a,b-1)) as u64;seek=true;}
       }
      }
      if !busy{if let Some(drop)=timeline::drop_here(ui,v,&self.room.bin,&self.indice,&t.id,bg,x0,scale,self.snap){placement=Some(drop);}}
     }
     if let Some(ids)=self.room.marquee.finish(painter){box_selection=Some(ids);}
     if let Some(d)=&mut self.drag{
      if let Some(p)=ctx.input(|i|i.pointer.interact_pos()){
       let index=((p.y-y0)/rh).floor() as isize;
       d.valid=false;
       if clip.contains(p)&&p.x>=x0&&index>=0 {if let Some(t)=rows.get(index as usize){if rows.iter().any(|origin|origin.id==d.track&&origin.role==t.role)&&!studio::editorial_tools::track_locked(&v.document,&t.id){d.destination=t.id.clone();d.valid=true;}}}
       // Absolute displacement is derived from the captured press origin, including release.
       {
        let arrastre=fluidez::Arrastre{borde:d.edge,inicio:d.start,fin:d.end,origen_x:d.origin_x,escala:scale,iman:self.snap,cuadros_secuencia:seq.frames,inicio_nativo:v.document.native_start()};
        let id=d.id.clone();
        let indice=&self.indice;
        let at=fluidez::resolver_candidato(&arrastre,p.x,|cuadro,radio|indice.borde_cercano(cuadro,radio,Some(&id)));
        if d.edge!=0{d.valid=clip.contains(p)&&p.x>=x0;d.destination=d.track.clone();}
        d.candidate=at;
       }
       if let Some(row)=rows.iter().position(|t|t.id==d.destination){
        let left=if d.edge==1{d.start}else{d.candidate};
        let duration=match d.edge{-1=>d.end-left,1=>d.candidate-left,_=>d.end-d.start};
        let r=Rect::from_min_size(egui::pos2(x0+left as f32*scale,y0+row as f32*rh+3.),Vec2::new(duration as f32*scale,rh-8.));
        viewport::ghost(painter,r,p,d,duration,fps);
       }
      }
      if ctx.input(|i|i.key_pressed(egui::Key::Escape)){self.drag=None;}
      else if ctx.input(|i|i.pointer.button_released(egui::PointerButton::Primary)){
       if let Some(d)=self.drag.take(){if d.valid{
        if rows.iter().any(|t|t.id==d.track&&t.role==Role::Dialogue){
         match timeline::sound_edit(v,&d){Ok(c)=>action=c,Err(e)=>self.room.error=Some(e.to_string())}
        }else{
        let magnetic=crate::desktop_ui::enabled()&&studio::organization::primary(&v.document).ok().flatten().as_deref()==Some(d.track.as_str());let position=ctx.input(|i|i.modifiers.alt);
        let op=if magnetic&&position&&d.edge==0&&(d.start!=d.candidate||d.track!=d.destination){Some(Edit::PositionVideo{id:d.id,track:d.destination,start_frame:d.candidate,prefix:format!("position-{}",v.status.revision)})}else if magnetic&&!position&&d.edge==-1&&d.candidate!=d.start{Some(Edit::RippleStartVideo{id:d.id,delta_frames:d.candidate-d.start})}else if magnetic&&!position&&d.edge==1&&d.candidate!=d.end{Some(Edit::RippleVideo{id:d.id,delta_frames:d.candidate-d.end})}else{d.operation()};if let Some(op)=op{action=Some(Action::Edit{ops:vec![op]});}
        }
       }}
      }
     }
     ui.set_clip_rect(screen);
     let x=x0+self.frame as f32*scale;
     let marker=ui.painter().with_clip_rect(Rect::from_min_max(egui::pos2(head-5.,top),screen.max));
     marker.line_segment([egui::pos2(x,top+7.),egui::pos2(x,canvas.bottom())],Stroke::new(1.5,components::playhead()));
     marker.add(egui::Shape::convex_polygon(vec![egui::pos2(x-5.,top),egui::pos2(x+5.,top),egui::pos2(x+5.,top+7.),egui::pos2(x,top+12.),egui::pos2(x-5.,top+7.)],components::playhead(),Stroke::NONE));
    });
    self.room.nav.offset=scrolled.state.offset.x;
   }
   else{ui.add_enabled_ui(!busy,|ui|self.presets(ui,ctx));}

  }}; }
  let espacio_trabajo=self.room.workspace;
  // Responsivo: la vista se adapta al tamano sin tocar la
  // distribucion guardada de cada espacio (shell::ModoResponsivo).
  let layout=self.room.suite.visible_workspace(espacio_trabajo)
   .responsivo(espacio_trabajo,ctx.screen_rect().size());
  // Inspector solo selección en Motion/VFX/3D: sin clip, gráfico,
  // nodo u objeto seleccionado no ocupa pantalla; el visor y el
  // lienzo se quedan ese ancho.
  let inspector_visible=layout.inspector&&!(self.room.page==Page::Graphics&&self.selection.is_none()&&self.aux_selection.is_none()&&!self.ws_mv3d.tiene_seleccion());
  if wide_layout&&layout.pair{self.ensure_source();}
  let full_picture=self.room.suite.focus==suite::Focus::Picture;
  let full_tracks=self.room.suite.focus==suite::Focus::Tracks;
  let panel_id=self.room.suite.id_workspace(espacio_trabajo);
  let screen_w=ctx.screen_rect().width().max(1.);
  if wide_layout || full_picture || full_tracks {
   egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::desktop_ui::tokens::APP)).show(ctx,|root|{ // raíz sin margen: más lienzo
    let available=root.available_height().max(1.);
    let (_,min_height,max_height)=shell::upper_heights(available);
    if !full_tracks{
    let mut top=egui::TopBottomPanel::top(panel_id.with(if full_picture{"picture"}else{"upper"}))
      .resizable(!full_picture).default_height(available*layout.top).height_range(min_height..=max_height);
    if full_picture{top=top.exact_height(available);}
    let upper=top.show_inside(root,|upper|{
       if layout.library{
        let left=shell::task_panel(panel_id,screen_w,layout.left,true).show_inside(upper,|ui|library_body!(ui));
        self.room.suite.workspace(espacio_trabajo).left=left.response.rect.width()/screen_w;
       }
       let pair=layout.pair&&self.view.is_some()&&self.room.bin.current().is_some();
       if inspector_visible && !(pair&&upper.available_width()>=800.&&upper.available_width()-screen_w*layout.right<815.){
        let right=shell::task_panel(panel_id,screen_w,layout.right,false).show_inside(upper,|ui|inspector_body!(ui));
        self.room.suite.workspace(espacio_trabajo).right=right.response.rect.width()/screen_w;
       }
       egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::desktop_ui::tokens::CANVAS).inner_margin(egui::Margin::symmetric(4,2))).show_inside(upper,|ui|{
        // Transporte fijado bajo el visor: siempre visible, fuera
        // del scroll de herramientas del espacio.
        egui::TopBottomPanel::bottom(panel_id.with("transporte")).resizable(false).exact_height(shell::ALTO_TRANSPORTE)
         .frame(egui::Frame::new().fill(crate::desktop_ui::tokens::APP).inner_margin(egui::Margin::symmetric(8,4)))
         .show_inside(ui,|ui|{self.transport(ui,busy,&mut seek,&mut transport);});
        let aspecto=self.view.as_ref().map_or(16./9.,|v|v.document.sequence.profile.width.max(1) as f32/v.document.sequence.profile.height.max(1) as f32);
        let ancho_columna=if pair&&ui.available_width()>=780.{ui.available_width()/2.}else{ui.available_width()};
        let height=shell::alto_visor_estable(ancho_columna,ui.available_height()+shell::ALTO_TRANSPORTE,aspecto);
        egui::ScrollArea::vertical().auto_shrink([false,false]).show(ui,|ui|{
         dual_now=pair&&ui.available_width()>=780.;
         if dual_now{self.room.source.active=false;}
         // One program renderer, irrespective of which monitor arrangement is active.
         ui.columns(if dual_now{2}else{1},|columns|{
          if dual_now{self.origin(&mut columns[0],height,busy);}
          let ui=&mut columns[usize::from(dual_now)];
          let _=monitor_body!(ui,true,height);
         });
        });
       });
      });
    if !full_picture{self.room.suite.workspace(espacio_trabajo).top=upper.response.rect.height()/available;}
    }
    if full_picture{return;}
    if !full_tracks&&self.room.page==Page::Color&&self.room.pane!=3{
    // Panel de instrumentos = solo el gráfico de scopes a todo
    // el panel: sin encabezado, sin desplegables de texto y sin
    // scroll que le robe alto a la señal.
    shell::instruments_panel(root.available_width()).show_inside(root,|ui|{
     hdr_request|=self.instrumentos_color(ui,busy);
    });
    }
    egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::desktop_ui::tokens::APP).inner_margin(egui::Margin::symmetric(4,2))).show_inside(root,|ui|{
     if full_tracks {self.transport(ui,busy,&mut seek,&mut transport);ui.separator();}
     let width=ui.available_width().max(80.);
     timeline_body!(ui,width);
    });
   });
  }else{
   if layout.library{shell::left_panel(ctx).show(ctx,|ui|library_body!(ui));}
   if inspector_visible{shell::right_panel(ctx).show(ctx,|ui|inspector_body!(ui));}
   egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::desktop_ui::tokens::APP).inner_margin(egui::Margin::symmetric(4,2))).show(ctx,|ui|{
    let width=monitor_body!(ui,false,0.);
    timeline_body!(ui,width);
   });
  }
  self.room.suite.dual_now=dual_now;
  if !busy&&self.work.is_none()&&action.is_none()&&self.graphic_gesture.is_none()&&self.drag.is_none()&&self.room.bin.drag.is_none(){
   if full_picture&&!ctx.wants_keyboard_input()&&!ctx.is_using_pointer(){
    if let Some(v)=&self.view{
     let last=v.document.sequence.frames.saturating_sub(1) as u64;
     ctx.input_mut(|i|{
      use egui::{Key,Modifiers};
      let old=self.frame;
      if i.consume_key(Modifiers::NONE,Key::ArrowLeft){self.frame=old.saturating_sub(1);}
      else if i.consume_key(Modifiers::NONE,Key::ArrowRight){self.frame=(old+1).min(last);}
      else if i.consume_key(Modifiers::NONE,Key::Home){self.frame=0;}
      else if i.consume_key(Modifiers::NONE,Key::End){self.frame=last;}
      seek|=old!=self.frame;
     });
    }
   }
   if !ctx.wants_keyboard_input()&&!ctx.is_using_pointer()&&review.is_none(){
    review=review::Review::keys(ctx,!self.room.source.active&&!dual_now);
   }
   if let Some(intent)=review{self.review_gesture(intent,&mut seek,&mut action);}
  }
  if ctx.input(|i|i.pointer.any_released()||i.key_pressed(egui::Key::Escape)){self.room.bin.drag=None;}
  if seek||self.drag.is_some()||self.graphic_gesture.is_some(){self.room.player=None;self.room.source.active=false;}
  else if let Some(cmd)=transport{if !busy{self.room.source.active=false;self.control(ctx,cmd);}}
  if let Some(result)=placement{match result{
   Ok((id,change))=>{self.room.pending=Some(id);action=Some(change);}
   Err(e)=>self.room.error=Some(e.to_string())
  }}
  if let Some(g)=self.graphic_gesture.as_mut(){
   let cancel=seek||ctx.input(|i|i.key_pressed(egui::Key::Escape))||self.view.as_ref().is_none_or(|v|v.status.revision!=g.revision)||self.frame!=g.frame||kinetic_pick.is_some()||action.is_some();
   let released=ctx.input(|i|i.pointer.button_released(egui::PointerButton::Primary));
   let lost=!ctx.input(|i|i.pointer.primary_down())&&!released;
   if cancel||lost||released{if let Some(h)=&self.native_graphic{h.clear();}let g=self.graphic_gesture.take().unwrap();if let Some((id,s,_))=&mut self.kinetic_edit{if *id==g.id{if cancel||lost{*s=g.original;}else if serde_json::to_value(&*s).ok()!=serde_json::to_value(&g.original).ok()&&s.valid(){action=Some(Action::Edit{ops:vec![Edit::SetTitleStyle{id:id.clone(),style:s.clone()}]});}}}self.monitor.clear();self.pick_scene=None;self.waiting=false;self.texture=None;self.texture_rgb=vec![];self.upload_scratch=vec![];self.shown=None;seek=true;}
   else if !self.waiting{if let (Some((id,s,_)),Some(j),Some(v))=(&self.kinetic_edit,&self.opened,&self.view){if *id==g.id&&s.valid(){if let Ok(k)=serde_json::to_string(s){if g.last.as_ref()!=Some(&k){self.room.trial.clean=false;match self.monitor.request_graphic_draft_resolution(j.clone(),g.revision,v.status.document_sha256.clone(),g.frame,id.clone(),s.clone(),if self.mode==preview::Mode::GpuPreview{self.mode}else{preview::Mode::Fast},self.full_resolution&&self.mode!=preview::Mode::Proof){Ok(())=>{if let Some(h)=&self.native_graphic{h.request(j.clone(),g.revision,v.status.document_sha256.clone(),g.frame,id.clone(),s.clone());}g.last=Some(k);self.waiting=true;ctx.request_repaint_after(Duration::from_millis(16));},Err(e)=>self.status=e.to_string()}}}}}}
  }
  if !busy&&self.graphic_gesture.is_none()&&self.panel.desk.live{
   if self.kinetic_edit.as_ref().map(|k|&k.1)!=old_style.as_ref(){seek=true}
   if let (Some((begin,end,instant)),Some(v))=(self.panel.desk.playing,self.view.as_ref()){
    if ctx.input(|i|i.key_pressed(egui::Key::Escape)){self.panel.desk.playing=None}
    else if !self.waiting{
     let fps=v.document.sequence.profile.fps;let at=begin+(instant.elapsed().as_secs_f64()*f64::from(fps.num)/f64::from(fps.den)) as u64;
     let next=at.min(end-1);if next!=self.frame{self.frame=next;seek=true;}
     if next==end-1{self.panel.desk.playing=None}
    }
    ctx.request_repaint_after(Duration::from_millis(16));
   }
  }
  if self.drag.is_none(){self.pair=None;}
  if let Some(ids)=box_selection{self.select_box(ctx,ids);}
  if let Some(id)=picked{self.clicked(ctx,id,false);}
  if let Some(id)=aux_picked{kinetic_pick=self.clicked(ctx,id,true);}
  if let Some(id)=reveal{self.match_source(&id);}
  if !busy{
   if proxies{if let Some(j)=self.opened.clone(){self.task(ctx,move|r|{let (hash,bytes)=studio::sequence::build_indexed(&j,&r)?;Ok(Done::Indexed(hash,bytes))});}}
   else if std::mem::take(&mut self.panel.desk.synthesize){
     if let (Some(j),Some(v))=(self.opened.clone(),self.view.as_ref()){
       let rev=v.status.revision;let voice=self.panel.desk.narration.clone();
       self.task(ctx,move|r|Ok(Done::Narrated(voice.generate(&j,rev,&r)?)));
     }
   }
   else if self.view.is_some()&&std::mem::take(&mut self.panel.desk.ingest){
    if let (Some(j),Some(v))=(self.opened.clone(),self.view.as_ref()){
     let rev=v.status.revision;let files=self.panel.desk.queue.clone();let still=self.panel.desk.still;
     let assume=std::mem::take(&mut self.room.assume);let first=!self.room.only_bin;
     self.task(ctx,move|r|Ok(Done::Batch(studio::cut_room::import(&j,rev,&files,if still==0{90}else{still},assume,first,&r)?)));
    }
   }else if self.panel.desk.listen.is_some()||matches!(mix_action,Some(MixAction::Measure)){
    if let (Some(j),Some(v))=(self.opened.clone(),self.view.as_ref()){
     let _=v;let mix=self.mix.clone();let cues=self.cues_actuales();
     let cache=self.cache.clone();let listen=self.panel.desk.listen.take();let (a,b)=listen.unwrap_or((self.audio_start,self.audio_end));
     #[cfg(feature="native-audio")]
     let meter=if listen.is_some()&&crate::desktop_ui::enabled(){let m=std::sync::Arc::new(studio::audio_meter::Meter::default());self.live_meter=Some(m.clone());Some(m)}else{None};
     self.task(ctx,move|r|{
      // Escuchar/medir usa la mezcla journalada: se guarda primero.
      let status=studio::mezcla_cues::journalar(&j,&mix,cues.as_ref())?;
      let mut mix=mix;mix.expected_revision=Some(status.revision);mix.expected_document_sha256=Some(status.document_sha256);
      if listen.is_some(){
       #[cfg(feature="native-audio")]
       if let Some(m)=meter{studio::assistant_edit::audition_native(&j,&cache,&mix,a,b,&r,m)?;return Ok(Done::Heard(commands::view(&j)?));}
       studio::assistant_edit::audition(&j,&cache,&mix,a,b,&r)?;Ok(Done::Heard(commands::view(&j)?))
      }else{Ok(Done::Peaks(a as i64,studio::assistant_edit::levels(&j,&cache,&mix,a,b,&r)?,commands::view(&j)?))}
     });
    }
   }else if hdr_request{
    if let (Some(j),Some(v))=(self.opened.clone(),self.view.as_ref()){let rev=v.status.revision;let hash=v.status.document_sha256.clone();let frame=self.frame;self.task(ctx,move|r|Ok(Done::HdrScopes(crate::desktop_instruments::capture_hdr(j,rev,hash,frame,&r)?)));}
   }else if depth{
    if let (Some(j),Some(v))=(self.opened.clone(),self.view.as_ref()){
     let pair=self.panel.pair;let rev=v.status.revision;
     self.panel.depth=None;
     self.task(ctx,move|r|Ok(Done::Depth(pair.measure(&j,rev,&r)?)));
    }
   }else if captions||compare{
    if let (Some(j),Some(v))=(self.opened.clone(),self.view.as_ref()){
     let rev=v.status.revision;
     if captions{
      let motion=self.panel.motion;let track=self.panel.track.clone();let shift=self.panel.shift;
      let cues=self.panel.cues.iter().skip(self.panel.page*12).take(12).cloned().collect::<Vec<_>>();
      self.task(ctx,move|r|{
       let v=commands::view(&j)?;
       if v.status.revision!=rev{return Err("El montaje cambió".into())}
       let change=studio::studio_tools::animated_titles(&v,&track,&cues,shift,kt::journal_font_digest(&j)?,motion)?;
       let q=Request{expected_revision:rev,request_id:format!("subtitles-{rev}"),change};
       commands::preview_impact(&j,&q)?;r.check()?;commands::commit(&j,q)?;Ok(Done::Edited(commands::view(&j)?))
      });
     }else if let Some(reference)=self.panel.reference.clone(){
      self.task(ctx,move|_|Ok(Done::Comparison(studio::studio_tools::compare_current(&j,rev,&reference)?)));
     }
    }
   }
   else if reload{if let Some(dir)=self.opened.clone(){self.task(ctx,move|_|Ok(Done::Edited(commands::view(&dir)?)));}}
   else if let (Some(import),Some(dir),Some(v))=(ot,self.opened.clone(),self.view.as_ref()){
    let path=PathBuf::from(self.ot_path.trim());let revision=v.status.revision;let at=self.frame as i64;
    self.task(ctx,move|r|{
     let v=commands::view(&dir)?;
     if revision!=v.status.revision{return Err("Actualiza el proyecto".into())}
     if !import{if path.extension().is_some_and(|x|x.eq_ignore_ascii_case("edl")){studio::exchange::export(&v,&path)?;}else{studio::save_new(&path,&studio::otio::picture(&v)?)?;}return Ok(Done::PictureSaved)}
     let change=studio::otio::read(&v,&path,at)?;
     let q=Request{expected_revision:revision,request_id:format!("otio:{}",studio::key(&(revision,&change))?),change};
     commands::preview_impact(&dir,&q)?;r.check()?;commands::commit(&dir,q)?;
     Ok(Done::Edited(commands::view(&dir)?))
    });
   }
   else if let (Some((id,rev,digest,radius)),Some(dir))=(camera,self.opened.clone()){self.task(ctx,move|r|{let stab=studio::timeline_tracking::stabilizer::analyze(&dir,&id,rev,radius,&r)?;Ok(Done::Camera(id,digest,stab))});}
   else if let (Some((id,at)),Some(dir))=(roto_pick,self.opened.clone()){
    self.roto_draft=None;self.roto_preview=None;self.roto_reviewed=false;self.roto_seed=None;self.roto_points.clear();self.task(ctx,move|r|Ok(Done::RotoSeed(guided::pick(&dir,id,at,&r)?)));
   }
   else if roto_run{if let (Some((s,_)),Some(dir))=(&self.roto_seed,self.opened.clone()){let seed=Seed{item:s.item.clone(),revision:s.revision,digest:s.digest.clone(),frame:s.frame,w:s.w,h:s.h,rgb:s.rgb.clone()};let points=self.roto_points.clone();let soft=self.roto_soft;let first=self.roto_first;let end=self.roto_end;self.roto_draft=None;self.roto_preview=None;self.roto_reviewed=false;self.task(ctx,move|r|Ok(Done::RotoDraft(studio::timeline_tracking::roto::draft_range(&dir,&seed,points,soft,first,end,&r)?)));}}
   else if let (Some((owner,text,at,n)),Some(dir),Some(v))=(create_title,self.opened.clone(),self.view.as_ref()){let revision=v.status.revision;self.task(ctx,move|r|{r.check()?;let font_sha256=kt::journal_font_digest(&dir)?;let change=Action::Edit{ops:vec![Edit::CreateTitle{id:format!("g:new:{revision}"),owner,text,start_frame:at,frames:n,font_sha256}]};let q=Request{expected_revision:revision,request_id:format!("new-title:{}",studio::key(&(revision,&change))?),change};commands::preview(&dir,&q)?;r.check()?;commands::commit(&dir,q)?;Ok(Done::Edited(commands::view(&dir)?))});}
   else if let (Some(id),Some(dir))=(kinetic_pick,self.opened.clone()){if let Some(v)=&self.view{let s=v.document.effects.get(&format!("title-style:{id}")).and_then(|e|serde_json::from_value::<Edit>(e.parameters.clone()).ok()).and_then(|op|if let Edit::SetTitleStyle{style,..}=op{Some(style)}else{None}).unwrap_or_default();self.task(ctx,move|r|{r.check()?;let axes=kt::journal_axes(&dir)?;r.check()?;Ok(Done::Kinetic(id,s,axes))});}}
   else if let Some((title,inside))=title_matte{if let (Some(d),Some(dir),Some(v))=(&self.roto_draft,self.opened.clone(),&self.view){if self.roto_reviewed&&d.revision==v.status.revision&&d.digest==v.status.document_sha256&&self.selection.as_deref()==Some(d.item.as_str()){match d.title_request(&dir,&title,inside){Ok(q)=>self.task(ctx,move|r|{commands::preview(&dir,&q)?;r.check()?;commands::commit(&dir,q)?;Ok(Done::Edited(commands::view(&dir)?))}),Err(e)=>self.status=e.to_string()}}}}
   else if roto_apply{if let (Some(d),Some(dir),Some(v))=(&self.roto_draft,self.opened.clone(),&self.view){if self.roto_reviewed&&d.revision==v.status.revision&&d.digest==v.status.document_sha256&&self.selection.as_deref()==Some(d.item.as_str()){if let Some(q)=d.request.clone(){self.task(ctx,move|r|{commands::preview(&dir,&q)?;r.check()?;commands::commit(&dir,q)?;Ok(Done::Edited(commands::view(&dir)?))});}}}}
   else if let (Some((id,at)),Some(dir))=(pick_seed,self.opened.clone()){
    self.proposal=None;self.task(ctx,move|r|Ok(Done::Seed(guided::pick(&dir,id,at,&r)?)));
   }
   else if let (Some(point),Some(dir))=(follow,self.opened.clone()){
    if let Some((seed,_))=self.seed.take(){
     let (jump,size)=(self.max_jump,self.region_size);self.proposal=None;
     self.task(ctx,move|r|Ok(Done::Follow(guided::proposal(&dir,&seed,point,jump,size,&r)?)));
    }
   }
   else if let Some(a)=action{
    let requires_review=matches!(&a,Action::Edit{ops} if matches!(ops.as_slice(),[Edit::SetMotion{motion,..}] if motion.stack!=self.room.trial.saved.stack));
    let reviewed=matches!(&a,Action::Edit{ops} if ops.len()==1&&self.room.trial.shown.as_ref()==ops.first())&&!self.waiting&&!self.room.trial.clean&&!self.room.trial.before&&self.shown==Some(self.frame)&&self.texture.is_some();
    if requires_review&&!reviewed{self.status="Previsualiza el efecto sobre el clip real antes de aplicarlo".into();}
    else{self.edit(ctx,a);}
   }
   else if let Some((reference,target,method,search))=sync_job{if let (Some(j),Some(v))=(self.opened.clone(),self.view.as_ref()){let rev=v.status.revision;let hash=v.status.document_sha256.clone();self.task(ctx,move|r|Ok(Done::SyncReport(studio::organization::sync::analyze(&j,rev,&hash,&reference,&target,method,search,&r)?)));}}
   else if render{if let (Some(j),Some(v))=(&self.opened,&self.view){let j=j.clone();let expected=(v.status.revision,v.status.document_sha256.clone());let out=PathBuf::from(&self.output);let cache=self.cache.clone();self.task(ctx,move|r|{let report=studio::sequence::render_checked(&j,&out,&cache,&r,2048,Some(expected))?;Ok(Done::Rendered(report,commands::view(&j)?))});}}
   else if let Some(m)=mix_action{match m{
    #[cfg(feature="native-audio")]
    MixAction::Scrub=>{if let Some(j)=self.opened.clone(){let cache=self.cache.clone();let mix=self.mix.clone();let cues=self.cues_actuales();let (a,b)=(self.audio_start,self.audio_end);
       self.task(ctx,move|r|{studio::mezcla_cues::journalar(&j,&mix,cues.as_ref())?;let pcm=studio::scrub::prepare(&j,&cache,&mix,a,b,&r)?;Ok(Done::Scrub(pcm,commands::view(&j)?))});
    }},
    MixAction::Measure=>(),MixAction::Retime(speed,optical)=>{
     if let (Some(j),Some(v),Some(id))=(self.opened.clone(),self.view.as_ref(),self.selection.clone()){
      let revision=v.status.revision;let digest=v.status.document_sha256.clone();
      let at=v.document.sequence.tracks.iter().flat_map(|t|&t.items).find(|i|i.id==id).map_or(self.frame,|i|i.timeline.start.ticks.max(0) as u64);self.task(ctx,move|r|Ok(Done::ReviewEdit(studio::retime_edit::apply(&j,&id,revision,&digest,studio::retime_edit::Settings{rate_permille:speed,optical},&r)?,at,"¿Conservar este cambio de velocidad?")));
     }
    },MixAction::RhythmCut(density)=>{
     if let (Some(j),Some(v))=(self.opened.clone(),self.view.as_ref()){
      let revision=v.status.revision;let digest=v.status.document_sha256.clone();
      let mut mix=self.mix.clone();mix.expected_revision=Some(revision);mix.expected_document_sha256=Some(digest.clone());
      let cache=self.cache.clone();let (a,b)=(self.audio_start,self.audio_end);
      let shift=self.panel.shift;let guards:Vec<[u64;2]>=self.panel.cues.iter().filter_map(|c|{
        let l=c.start.saturating_add(shift).max(0) as u64;
        let h=c.end.saturating_add(shift).max(0) as u64;
        (l<h&&l<b&&h>a).then_some([l,h])
      }).collect();
      self.task(ctx,move|r|Ok(Done::ReviewEdit(studio::rhythm::adaptive::commit_cuts(&j,&cache,a,b,&mix,revision,&digest,&guards,density,&r)?,a,"¿Conservar estos cortes musicales?")));
     }
    },MixAction::Listen(voice)=>{
 if let (Some(j),Some(v))=(self.opened.clone(),self.view.as_ref()){
 let mut mix=self.mix.clone();mix.expected_revision=Some(v.status.revision);mix.expected_document_sha256=Some(v.status.document_sha256.clone());
 let cache=self.cache.clone();let (a,b)=(self.audio_start,self.audio_end);let lang=["es","en","auto"][self.panel.language];let vocabulary=self.panel.vocabulary.clone();let quick=self.panel.quick;
 self.task(ctx,move|r|Ok(Done::Review(studio::rhythm::review(&j,&cache,a,b,&mix,voice.then_some(studio::rhythm::Speech{language:lang,vocabulary:&vocabulary,quick}),&r)?)));
 }
 },MixAction::Insert=>{if let (Some(l),Some(j))=(self.panel.layers.clone(),self.opened.clone()){self.task(ctx,move|r|Ok(Done::Edited(l.insert(&j,&r)?)));}},MixAction::Separate=>self.export_mix(ctx,false,Some(false)),MixAction::Room=>self.export_mix(ctx,false,Some(true)),MixAction::Role(id,role)=>{if let (Some(j),Some(v))=(self.opened.clone(),self.view.as_ref()){
    let expected_revision=v.status.revision;
    self.task(ctx,move|r|{
      r.check()?;
      let q=Request{expected_revision,request_id:format!("audio-role-{}",studio::key(&(expected_revision,&id,&role))?),change:Action::Edit{ops:vec![Edit::AssignRole{id,role}]}};
      commands::commit(&j,q)?;Ok(Done::Edited(commands::view(&j)?))
    });
 }},MixAction::Version(n)=>self.mix_version(ctx,n),MixAction::Match(t)=>self.match_mix(ctx,t),MixAction::Wav=>self.export_mix(ctx,false,None),MixAction::Video=>self.export_mix(ctx,true,None),MixAction::Audition=>{if let (Some(j),Some(v))=(self.opened.clone(),self.view.as_ref()){let cache=self.cache.clone();let blocks=cache.with_extension("mix-blocks");let out=PathBuf::from(&self.audition_output);let mix=self.mix.clone();let cues=self.cues_actuales();let Ok((start,count))=studio::editorial::audio_range(&v.document,self.audio_start,self.audio_end) else {self.status="Intervalo de audio inválido".into();return back};self.task(ctx,move|r|{let status=studio::mezcla_cues::journalar(&j,&mix,cues.as_ref())?;let mut mix=mix;mix.expected_revision=Some(status.revision);mix.expected_document_sha256=Some(status.document_sha256);let a=studio::audio_intelligence::audition_sequence(&j,&out,&cache,&blocks,start,count,&mix,&r)?;Ok(Done::Auditioned(a,commands::view(&j)?))});}},MixAction::Analyze=>{if let (Some(j),Some(v))=(self.opened.clone(),self.view.as_ref()){let cache=self.cache.clone();let blocks=cache.with_extension("mix-blocks");let mix=self.mix.clone();let Ok((start,count))=studio::editorial::audio_range(&v.document,self.audio_start,self.audio_end) else {self.status="Intervalo de audio inválido".into();return back};let voice=self.voice_intent;self.task(ctx,move|r|{let k=studio::key(&mix)?;let a=studio::audio_intelligence::recommend_sequence(&j,&cache,&blocks,start,count,&mix,voice,&r)?;Ok(Done::Analyzed(k,a))});}},MixAction::Save|MixAction::Load=>{if let Some(j)=self.opened.clone(){let path=PathBuf::from(&self.mix_path);let mix=self.mix.clone();let cues=self.cues_actuales();self.task(ctx,move|r|{r.check()?;match m{MixAction::Save=>{studio::mezcla_cues::journalar(&j,&mix,cues.as_ref())?;studio::sequence_audio::save_profile(&j,&path,&mix)?;Ok(Done::MixSaved(commands::view(&j)?))},MixAction::Load=>{let mix=studio::sequence_audio::load_profile(&j,&path)?;studio::mezcla_cues::journalar(&j,&mix,cues.as_ref())?;Ok(Done::MixLoaded(mix,commands::view(&j)?))},_=>unreachable!()}});}},MixAction::Reset=>{self.mix=Default::default();self.mix_report=None;self.journalar_mezcla_cues(ctx);},MixAction::SaveCues=>{self.journalar_mezcla_cues(ctx);}}}
   else if seek{self.request(ctx);}
   else if self.preview_clip(ctx){}
   else if let Some(draft)=if !self.waiting&&self.graphic_gesture.is_none()&&self.solo_video.is_none(){self.scene_draft.take_preview()}else{None}{
    if let (Some(j),Some(v))=(&self.opened,&self.view){
     if let Some(edit)=draft{
      self.panel.desk.live=false;self.panel.desk.playing=None;
      if self.mode==preview::Mode::Proof{self.status="CE2 provisional no se presenta en modo Proof; selecciona Fast o GPU Preview".into();return back}
      let mode=self.mode;
      self.room.trial.clean=false;match self.monitor.request_scene_draft(j.clone(),v.status.revision,v.status.document_sha256.clone(),self.frame,edit.clone(),mode,self.full_resolution&&mode!=preview::Mode::Proof){
       Ok(())=>{self.waiting=true;self.status="CE2 · borrador residente sin guardar".into();if let Some(h)=&self.native_graphic{h.request_edit(j.clone(),v.status.revision,v.status.document_sha256.clone(),self.frame,edit);}ctx.request_repaint_after(Duration::from_millis(16));},Err(e)=>self.status=e.to_string()
      }
     }else{if let Some(h)=&self.native_graphic{h.clear();}self.request(ctx);}
    }
   }
  }
  if self.room.inbox.is_some(){self.review_notes_dialog(ctx);return false;}
  back&&!busy
 }
}
fn rate_action(v:&View,rate:douno_core::time::Rate)->Result<Action>{
 studio::editorial_tools::validated(&v.document,Edit::SetSequenceRate{
  num:rate.num,den:rate.den,floor_boundaries:false
 })
}
impl Drop for Workspace{fn drop(&mut self){self.runner.cancel.store(true,Ordering::Relaxed);self.monitor.clear();}}
#[cfg(test)]
mod editorial_ui_tests {
    use super::*;
    #[test]
    fn media_path_filter_matches_import_formats() {
        for ext in ["MP4","mov","WAV","mp3","PNG","jpg","jpeg","mkv","webm","avi","m4v","m4a","flac","aac","ogg","opus"] {
            assert!(supported_media_path(&PathBuf::from(format!("clip.{ext}"))));
        }
        for name in ["project.json","notes.txt","clip.exe","subtitle.srt","reference.otio","no_extension"] {
            assert!(!supported_media_path(&PathBuf::from(name)));
        }
    }
    #[test]
    fn media_staging_is_bounded_and_preserves_existing_batch() {
        let mut queue=vec![PathBuf::from("first.mp4")];
        assert!(stage_media(&mut queue,vec![PathBuf::from("second.wav")]));
        let before=queue.clone();
        assert!(!stage_media(&mut queue,vec![PathBuf::from("extra.png");31]));
        assert_eq!(queue,before);
        assert!(stage_media(&mut queue,vec![PathBuf::from("extra.png");30]));
        assert_eq!(queue.len(),32);
    }
    #[test]
    fn wide_layout_dispatches_existing_cut_and_preserves_journal_authority() {
        let folder=std::env::temp_dir().join(format!("edit-wide-{}-{}",std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&folder).unwrap();
        let demo=PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo");
        for name in ["red.mp4","blue.mp4","green.mp4","music.wav","production.studio.json"] {
            std::fs::copy(demo.join(name),folder.join(name)).unwrap();
        }
        let journal=folder.join("journal");
        let doc=folder.join("v2.json");
        studio::migration::migrate(&folder.join("production.studio.json"),&doc).unwrap();
        commands::init(&doc,&journal).unwrap();
        let mut workspace=Workspace::new(String::new(),folder.join("cache"));
        workspace.set_view(commands::view(&journal).unwrap());
        workspace.frame=140;
        let ctx=egui::Context::default();
        let mut raw=egui::RawInput::default();
        raw.screen_rect=Some(Rect::from_min_size(Pos2::ZERO,Vec2::new(1440.,900.)));
        let first=ctx.run(raw.clone(),|ctx|{workspace.update_layout(ctx,true);});
        assert!(!first.shapes.is_empty());
        assert_eq!(workspace.frame,140);
        assert_eq!(commands::view(&journal).unwrap().status.revision,0);
        let mut nav=raw.clone();
        nav.events.push(egui::Event::Key{key:egui::Key::ArrowDown,physical_key:None,
            pressed:true,repeat:false,modifiers:egui::Modifiers::NONE});
        let _=ctx.run(nav,|ctx|{workspace.update_layout(ctx,true);});
        assert_eq!(workspace.frame,150);
        workspace.frame=140;
        workspace.opened=Some(journal.clone());
        workspace.panel.cut=1;
        let modifiers=egui::Modifiers::CTRL|egui::Modifiers::SHIFT;
        raw.modifiers=modifiers;
        raw.events.push(egui::Event::Key{key:egui::Key::B,physical_key:None,
            pressed:true,repeat:false,modifiers});
        let _=ctx.run(raw,|ctx|{workspace.update_layout(ctx,true);});
        let result=workspace.work.take().expect("one shortcut dispatched")
            .recv_timeout(Duration::from_secs(30)).unwrap().unwrap();
        let Done::Edited(v)=result else{panic!("expected committed edit")};
        assert_eq!(v.status.revision,1);
        assert_eq!(commands::view(&journal).unwrap().status.revision,1);
        assert!(v.document.sequence.tracks.iter().flat_map(|t|&t.items)
            .any(|i|i.id=="v:all-0-140-0"&&i.timeline.start.ticks==140));
        drop(workspace);
        std::fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn shortcut_from_egui_to_journal() {
        let folder = std::env::temp_dir().join(format!("edit-egui-{}-{}",std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&folder).unwrap();
        let demo=PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo");
        for name in ["red.mp4","blue.mp4","green.mp4","music.wav","production.studio.json"] {
            std::fs::copy(demo.join(name),folder.join(name)).unwrap();
        }
        let journal=folder.join("journal");
        let doc=folder.join("v2.json");
        studio::migration::migrate(&folder.join("production.studio.json"),&doc).unwrap();
        commands::init(&doc,&journal).unwrap();
        let mut workspace=Workspace::new(String::new(),folder.join("cache"));
        workspace.set_view(commands::view(&journal).unwrap());
        workspace.frame=140;
        let ctx=egui::Context::default();
        let modifiers=egui::Modifiers::CTRL|egui::Modifiers::SHIFT;
        let mut raw=egui::RawInput::default();
        raw.screen_rect=Some(Rect::from_min_size(Pos2::ZERO,Vec2::new(1440.,900.)));
        // Navigate without opening a monitor session. Then attach the real journal.
        for (key,expected) in [(egui::Key::ArrowDown,150),(egui::Key::ArrowUp,0)] {
            let mut nav=raw.clone();
            nav.events.push(egui::Event::Key{key,physical_key:None,
                pressed:true,repeat:false,modifiers:egui::Modifiers::NONE});
            let _=ctx.run(nav,|ctx|{workspace.update(ctx);});
            assert_eq!(workspace.frame,expected);
            assert!(workspace.work.is_none());
        }
        workspace.panel.cues=vec![studio::studio_tools::Cue{start:121,end:130,text:"voz".into()}];
        for (key,mods) in [(egui::Key::ArrowRight,egui::Modifiers::ALT),(egui::Key::I,egui::Modifiers::NONE),(egui::Key::O,egui::Modifiers::NONE)]{
            let mut nav=raw.clone();
            nav.modifiers=mods;
            nav.events.push(egui::Event::Key{key,physical_key:None,pressed:true,repeat:false,modifiers:mods});
            let _=ctx.run(nav,|ctx|{workspace.update(ctx);});
        }
        assert_eq!((workspace.frame,workspace.audio_start,workspace.audio_end),(121,121,122));
        workspace.frame=140;
        workspace.opened=Some(journal.clone());
        assert_eq!(workspace.panel.cut_key(),egui::Key::K);workspace.panel.cut=1;
        raw.modifiers=modifiers;
        raw.events.push(egui::Event::Key{key:egui::Key::B,physical_key:None,
            pressed:true,repeat:false,modifiers});
        let _=ctx.run(raw,|ctx|{workspace.update(ctx);});
        let result=workspace.work.take().expect("shortcut dispatched")
            .recv_timeout(Duration::from_secs(30)).unwrap().unwrap();
        let Done::Edited(v)=result else{panic!("expected committed edit")};
        assert_eq!(v.status.revision,1);
        assert!(v.document.sequence.tracks.iter().flat_map(|t|&t.items)
            .any(|i|i.id=="v:all-0-140-0"&&i.timeline.start.ticks==140));
        drop(workspace);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
impl Drag{
 fn operation(self)->Option<Edit>{
  match self.edge{
   -1 if self.candidate!=self.start=>Some(Edit::TrimVideo{id:self.id,start_frame:self.candidate,end_frame:self.end}),
   1 if self.candidate!=self.end=>Some(Edit::TrimVideo{id:self.id,start_frame:self.start,end_frame:self.candidate}),
   0 if self.start!=self.candidate||self.track!=self.destination=>Some(Edit::MoveVideo{id:self.id,track:self.destination,start_frame:self.candidate}),
   _=>None,
  }
 }
}
#[test]
fn e6_edges_do_not_move_the_other_end(){
 let drag=|edge,candidate|Drag{edge,candidate,id:"v".into(),start:3,end:10,track:"V1".into(),destination:"V1".into(),valid:true,origin_x:0.};
 assert!(matches!(drag(-1,5).operation(),Some(Edit::TrimVideo{start_frame:5,end_frame:10,..})));
 assert!(matches!(drag(1,8).operation(),Some(Edit::TrimVideo{start_frame:3,end_frame:8,..})));
 assert!(drag(1,10).operation().is_none());
}
#[cfg(test)]
#[test]
#[ignore="requires FFmpeg and ffprobe"]
fn desktop_sequence_export_button_to_mp4() {
    let dir=std::env::temp_dir().join(format!("studio-click-{}-{}",std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir(&dir).unwrap();
    let demo=PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo");
    for name in ["red.mp4","music.wav"] {
        std::fs::copy(demo.join(name),dir.join(name)).unwrap();
    }
    let source=dir.join("project.json");
    let mut project:serde_json::Value=serde_json::from_slice(&std::fs::read(demo.join("production.studio.json")).unwrap()).unwrap();
    project["assume_sdr"]=true.into();
    project["shots"].as_array_mut().unwrap().truncate(1);
    project["shots"][0]["frames"]=30.into();
    project["shots"][0]["title"]="".into();
    std::fs::write(&source,serde_json::to_vec(&project).unwrap()).unwrap();
    let journal=dir.join("journal");
    let doc=dir.join("v2.json");
    studio::migration::migrate(&source,&doc).unwrap();
    commands::init(&doc,&journal).unwrap();
    let mut w=Workspace::new(String::new(),dir.join("cache"));
    w.set_view(commands::view(&journal).unwrap());
    w.opened=Some(journal.clone());
    let before=w.view.as_ref().unwrap();
    assert!(rate_action(before,douno_core::time::Rate::FPS_29_97).is_err());
    let change=rate_action(before,douno_core::time::Rate::FPS_25).unwrap();
    commands::commit(&journal,commands::Request{expected_revision:0,request_id:"rate".into(),change}).unwrap();
    w.set_view(commands::view(&journal).unwrap());
    assert_eq!(w.audio_end,25);
    let out=dir.join("clicked.mp4");
    w.output=out.to_string_lossy().into_owned();
    w.mix.master_gain=0.5;
    let ctx=egui::Context::default();
    let mut draw=|events| {
        let raw=egui::RawInput{screen_rect:Some(Rect::from_min_size(Pos2::ZERO,Vec2::new(1920.,4000.))),events,..Default::default()};
        ctx.run(raw,|ctx|{w.update_layout(ctx,true);})
    };
    draw(vec![]);
    let tabs=draw(vec![]);
    let tab=tabs.shapes.iter().find_map(|c| match &c.shape{
       egui::Shape::Text(t) if t.galley.text()=="Exportación"=>Some(t.pos+t.galley.size()*0.5),_=>None
    }).expect("delivery workspace");
    for pressed in [true,false]{
        draw(vec![egui::Event::PointerMoved(tab),egui::Event::PointerButton{pos:tab,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}]);
    }
    draw(vec![]);
    let frame=draw(vec![]);
    let pos=frame.shapes.iter().find_map(|c| match &c.shape {
        egui::Shape::Text(t) if t.galley.text()=="Exportar MP4 SDR Rec.709" => Some(t.pos+t.galley.size()*0.5),
        _=>None
    }).expect("visible program export button");
    for pressed in [true,false] {
        draw(vec![egui::Event::PointerMoved(pos),egui::Event::PointerButton{
            pos,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}]);
    }
    let result=w.work.take().expect("export dispatched").recv_timeout(Duration::from_secs(120)).unwrap().unwrap();
    let Done::Rendered(rep,_view)=result else {panic!("expected render")};
    assert_eq!(rep["audio_provider"],"native_range_graph");
    assert_eq!(rep["color_tags"]["transfer"],"bt709");
    assert_eq!(rep["frames"],25);
    assert_eq!(rep["samples_per_channel"],48000);
    assert!(out.is_file());
    drop(w);
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(test)]
#[test]
fn conmutador_luma_douno_pintado_sin_perder_estado() {
    // Conmutador pintado en la cabecera: Luma y DOUNO visibles,
    // conmutar no pierde página, cursor, selección ni la paleta
    // de Controles (mismo espacio en Buscar).
    let dir = std::env::temp_dir().join(format!(
        "studio-espacio-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let mut w = Workspace::new(String::new(), dir.join("cache"));
    w.frame = 42;
    w.selection = Some("clip-1".into());
    w.room.page = Page::Color;
    let ctx = egui::Context::default();
    crate::desktop_ui::apply(&ctx);
    let draw = |w: &mut Workspace, events: Vec<egui::Event>| {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1600., 900.))),
            events,
            ..Default::default()
        };
        ctx.run(raw, |ctx| {
            w.update(ctx);
        })
    };
    let punto = |output: &egui::FullOutput, label: &str| {
        output
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("«{label}» no está pintado en la cabecera"))
    };
    let salida = draw(&mut w, vec![]);
    let _luma = punto(&salida, "Luma");
    let douno = punto(&salida, "DOUNO");
    assert!(w.espacio == douno_session::busqueda::Espacio::Luma);
    for pressed in [true, false] {
        draw(
            &mut w,
            vec![
                egui::Event::PointerMoved(douno),
                egui::Event::PointerButton {
                    pos: douno,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert!(w.espacio == douno_session::busqueda::Espacio::Douno);
    assert!(
        w.controles.paleta.espacio == douno_session::busqueda::Espacio::Douno,
        "Buscar comparte el espacio conmutado"
    );
    // Nada se perdió al conmutar.
    assert_eq!(w.frame, 42);
    assert_eq!(w.selection.as_deref(), Some("clip-1"));
    assert!(w.room.page == Page::Color);
    // Y de vuelta a Luma, igual.
    let salida = draw(&mut w, vec![]);
    let luma = punto(&salida, "Luma");
    for pressed in [true, false] {
        draw(
            &mut w,
            vec![
                egui::Event::PointerMoved(luma),
                egui::Event::PointerButton {
                    pos: luma,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert!(w.espacio == douno_session::busqueda::Espacio::Luma);
    assert_eq!(w.frame, 42);
    assert_eq!(w.selection.as_deref(), Some("clip-1"));
    drop(w);
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(test)]
#[test]
fn shell_ocho_espacios_conservan_proyecto_seleccion_e_historial() {
    // Navegar Montaje→…→Exportación por la barra superior no toca
    // selección ni cursor; cada espacio pinta su página/panel/
    // inspector y el transporte sigue visible incluso sin proyecto.
    let dir = std::env::temp_dir().join(format!(
        "studio-shell-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let mut w = Workspace::new(String::new(), dir.join("cache"));
    w.frame = 42;
    w.selection = Some("clip-1".into());
    let ctx = egui::Context::default();
    crate::desktop_ui::apply(&ctx);
    let draw = |w: &mut Workspace, events: Vec<egui::Event>| {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1600., 900.))),
            events,
            ..Default::default()
        };
        ctx.run(raw, |ctx| {
            w.update(ctx);
        })
    };
    let punto = |output: &egui::FullOutput, label: &str| {
        output
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("«{label}» no está pintado"))
    };
    let salida = draw(&mut w, vec![]);
    // Transporte visible sin proyecto (deshabilitado, mismo sitio).
    let _ = punto(&salida, "--:--:--:--");
    // Reproducir es icono sin texto: su nombre vive en tooltip/accesible.
    for (label, espacio, pagina) in [
        ("Montaje", shell::EspacioTrabajo::Montaje, Page::Assembly),
        ("Color", shell::EspacioTrabajo::Color, Page::Color),
        ("Audio", shell::EspacioTrabajo::Audio, Page::Audio),
        ("Motion", shell::EspacioTrabajo::Motion, Page::Graphics),
        ("VFX", shell::EspacioTrabajo::Vfx, Page::Graphics),
        ("3D", shell::EspacioTrabajo::TresD, Page::Graphics),
        ("Exportación", shell::EspacioTrabajo::Exportacion, Page::Delivery),
        ("Edición", shell::EspacioTrabajo::Edicion, Page::Edit),
    ] {
        let salida = draw(&mut w, vec![]);
        let pos = punto(&salida, label);
        for pressed in [true, false] {
            draw(
                &mut w,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(w.room.workspace, espacio, "{label}");
        assert!(w.room.page == pagina, "{label}");
        assert_eq!(w.frame, 42, "{label} movió el cursor");
        assert_eq!(w.selection.as_deref(), Some("clip-1"), "{label} perdió la selección");
        if espacio == shell::EspacioTrabajo::Vfx {
            assert_eq!(w.room.pane, 4, "VFX abre la biblioteca de efectos");
            assert_eq!(w.inspector_tab, crate::desktop_contextual::Section::Motion);
        }
        if espacio == shell::EspacioTrabajo::TresD {
            assert!(w.escena3d.abierto, "3D abre su viewport de autoría");
        }
    }
    drop(w);
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(test)]
#[test]
fn exportacion_inspector_qc_presets_sin_transformar_ni_ruta_en_pie() {
    // Proyecto real migrado de la demo, clip seleccionado: en
    // Exportación el inspector muestra presets/entrega/QC y no
    // Transformar; el pie no pinta ruta ni nombre feo.
    let dir = std::env::temp_dir().join(format!(
        "studio-export-inspector-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo");
    for name in ["red.mp4", "music.wav"] {
        std::fs::copy(demo.join(name), dir.join(name)).unwrap();
    }
    let mut project: serde_json::Value =
        serde_json::from_slice(&std::fs::read(demo.join("production.studio.json")).unwrap())
            .unwrap();
    project["assume_sdr"] = true.into();
    project["shots"].as_array_mut().unwrap().truncate(1);
    project["shots"][0]["frames"] = 30.into();
    project["shots"][0]["title"] = "".into();
    let source = dir.join("production.studio.1798757877210967479.json");
    std::fs::write(&source, serde_json::to_vec(&project).unwrap()).unwrap();
    let journal = dir.join("production.studio.1798757877210967479.journal");
    let doc = dir.join("v2.json");
    studio::migration::migrate(&source, &doc).unwrap();
    commands::init(&doc, &journal).unwrap();

    let mut w = Workspace::new(String::new(), dir.join("cache"));
    w.set_view(commands::view(&journal).unwrap());
    w.opened = Some(journal.clone());
    w.output = dir
        .join("fiesta-karen.mp4")
        .to_string_lossy()
        .into_owned();
    w.selection = w.view.as_ref().and_then(|v| {
        v.document
            .sequence
            .tracks
            .iter()
            .filter(|t| t.role == Role::Video)
            .flat_map(|t| &t.items)
            .next()
            .map(|i| i.id.clone())
    });
    assert!(w.selection.is_some(), "clip de vídeo seleccionado");
    w.room.page = Page::Delivery;
    w.room.workspace = shell::EspacioTrabajo::Exportacion;
    w.entrega_resumen = Some(studio::entrega_gui::ResumenEntregaGui {
        publicado: true,
        titular: "Entrega lista".into(),
        lineas: vec!["30 cuadros · 1.0 s".into(), "Volumen −14.0 LUFS".into()],
        salida: Some(dir.join("fiesta-karen.mp4")),
    });
    w.status = format!(
        "Video exportado · {}",
        dir.join("fiesta-karen.mp4").display()
    );

    let ctx = egui::Context::default();
    crate::desktop_ui::apply(&ctx);
    let draw = |w: &mut Workspace| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1600., 900.))),
                ..Default::default()
            },
            |ctx| {
                w.update(ctx);
            },
        )
    };
    draw(&mut w);
    let salida = draw(&mut w);
    let textos: Vec<String> = salida
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect();
    let todo = textos.join("\n");
    for esperado in [
        "Preset de entrega",
        "Control de calidad",
        "Entrega lista",
        "Volumen −14.0 LUFS",
        "Destino · fiesta-karen.mp4",
        "Sonido · estéreo",
    ] {
        assert!(todo.contains(esperado), "falta «{esperado}»:\n{todo}");
    }
    assert!(
        !todo.contains("Transformar"),
        "el inspector de Exportación sigue mostrando Transformar"
    );
    assert!(
        !todo.contains("1798757877210967479"),
        "nombre feo pintado:\n{todo}"
    );
    // El pie (última franja) no pinta ruta: el campo editable de
    // destino en Salida sí conserva la ruta que la persona eligió.
    let pie: Vec<String> = salida
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.pos.y > 870. => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect();
    assert!(
        pie.iter().all(|t| !t.contains('/')),
        "ruta en el pie: {pie:?}"
    );
    assert!(
        pie.iter().any(|t| t == "Montaje"),
        "nombre limpio en el pie: {pie:?}"
    );
    drop(w);
    std::fs::remove_dir_all(dir).unwrap();
}
