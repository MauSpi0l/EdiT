//! One persistent worker, one pending request, one completed frame. No temporary images.
use super::*;
use douno_linear_render::{self as linear, compositor::Style};
use std::{sync::{Mutex,Condvar},time::Instant};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum Mode{Fast,Proof,GpuPreview,HdrPq10}
#[derive(Clone,PartialEq,Eq)]struct SequenceKey{indexed:bool,journal:PathBuf,revision:u64,hash:String,proxies:Option<Arc<luma_proxy::Set>>,draft:Option<String>,solo:Option<String>}
struct Request{full_resolution:bool,submitted:Instant,pick:bool,p:Arc<Project>,sequence:Option<SequenceKey>,shot:usize,frame:u64,mode:Mode,generation:u64,epoch:u64,prefetch:bool}
struct State{pending:Option<Request>,prefetch:Option<Request>,result:Option<Result<Frame>>,clear:bool,stop:bool,epoch:u64,cache:Vec<(String,Frame)>,cache_bytes:usize,cache_hits:u64}
struct Shared{state:Mutex<State>,wake:Condvar,generation:AtomicU64}
#[derive(Clone)]pub struct Frame{pub gpu_dispatches:Option<u64>,pub gpu_fallbacks:Option<u64>,pub estimated_engine_peak_bytes:Option<u64>,pub engine_budget_bytes:Option<u64>,pub queue_to_ready_ms:u128,pub graphics_stats:Option<linear::GraphicsStats>,pub prepare_ms:u128,pub pick:Option<Arc<graphic_pick::PickScene>>,pub width:usize,pub height:usize,pub rgb:Vec<u8>,pub frame:u64,pub shot:usize,pub mode:Mode,pub elapsed_ms:u128,pub decoder_opens:u64,pub backend:String,pub hardware_admission:Vec<douno_media_io::gpu_decode::Admission>}
pub struct Session{shared:Arc<Shared>}
impl Default for Session{fn default()->Self{Self::new()}}
impl Session{
 pub fn new()->Self{let shared=Arc::new(Shared{state:Mutex::new(State{pending:None,prefetch:None,result:None,clear:false,stop:false,epoch:0,cache:Vec::new(),cache_bytes:0,cache_hits:0}),wake:Condvar::new(),generation:AtomicU64::new(0)});let worker=shared.clone();std::thread::spawn(move||run(worker));Self{shared}}
 pub fn request(&self,p:Arc<Project>,shot:usize,frame:u64,mode:Mode){let mut s=self.shared.state.lock().unwrap();let generation=self.shared.generation.fetch_add(1,Ordering::AcqRel)+1;s.pending=Some(Request{full_resolution:false,submitted:Instant::now(),pick:false,p,sequence:None,shot,frame,mode,generation,epoch:s.epoch,prefetch:false});s.result=None;s.clear=false;self.shared.wake.notify_all();}
 pub fn request_sequence(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,mode:Mode){self.request_sequence_proxy(journal,revision,hash,frame,mode,None)}
 pub(crate) fn request_sequence_proxy(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,mode:Mode,proxies:Option<Arc<luma_proxy::Set>>){let mut s=self.shared.state.lock().unwrap();let generation=self.shared.generation.fetch_add(1,Ordering::AcqRel)+1;s.pending=Some(Request{full_resolution:false,submitted:Instant::now(),pick:false,p:Arc::new(Project::default()),sequence:Some(SequenceKey{indexed:false,journal,revision,hash,proxies,draft:None,solo:None}),shot:0,frame,mode,generation,epoch:s.epoch,prefetch:false});s.result=None;s.clear=false;self.shared.wake.notify_all();}
 /// A single ephemeral style proposal, sharing the normal monitor's generation fence.
 pub fn request_sequence_pick(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,mode:Mode){self.request_sequence_pick_resolution(journal,revision,hash,frame,mode,false)}
 pub fn request_sequence_pick_resolution(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,mode:Mode,full_resolution:bool){self.request_indexed(journal,revision,hash,frame,mode,full_resolution,false)}
 pub fn request_indexed(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,mode:Mode,full_resolution:bool,indexed:bool){let mut s=self.shared.state.lock().unwrap();let generation=self.shared.generation.fetch_add(1,Ordering::AcqRel)+1;s.pending=Some(Request{full_resolution,submitted:Instant::now(),pick:true,p:Arc::new(Project::default()),sequence:Some(SequenceKey{indexed,journal,revision,hash,proxies:None,draft:None,solo:None}),shot:0,frame,mode,generation,epoch:s.epoch,prefetch:false});s.result=None;s.clear=false;self.shared.wake.notify_all();}
 pub fn request_video_solo(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,track:String){let mut s=self.shared.state.lock().unwrap();let generation=self.shared.generation.fetch_add(1,Ordering::AcqRel)+1;s.pending=Some(Request{full_resolution:false,submitted:Instant::now(),pick:false,p:Arc::new(Project::default()),sequence:Some(SequenceKey{indexed:false,journal,revision,hash,proxies:None,draft:None,solo:Some(track)}),shot:0,frame,mode:Mode::Fast,generation,epoch:s.epoch,prefetch:false});s.result=None;s.clear=false;self.shared.wake.notify_all();}
 pub fn request_graphic_draft(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,id:String,style:typography::kinetic::Style)->Result<()> {self.request_graphic_draft_mode(journal,revision,hash,frame,id,style,Mode::Fast)}
 pub fn request_graphic_draft_mode(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,id:String,style:typography::kinetic::Style,mode:Mode)->Result<()> {self.request_graphic_draft_resolution(journal,revision,hash,frame,id,style,mode,false)}
 pub fn request_graphic_draft_resolution(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,id:String,style:typography::kinetic::Style,mode:Mode,full_resolution:bool)->Result<()> {if mode==Mode::Proof{return Err(err("Proof does not accept provisional graphics"))}let edit=commands::Edit::SetTitleStyle{id,style};let draft=serde_json::to_string(&edit)?;let mut s=self.shared.state.lock().unwrap();let generation=self.shared.generation.fetch_add(1,Ordering::AcqRel)+1;s.pending=Some(Request{full_resolution,submitted:Instant::now(),pick:true,p:Arc::new(Project::default()),sequence:Some(SequenceKey{indexed:false,journal,revision,hash,proxies:None,draft:Some(draft),solo:None}),shot:0,frame,mode,generation,epoch:s.epoch,prefetch:false});s.result=None;s.clear=false;self.shared.wake.notify_all();Ok(())}
 pub fn request_scene_draft(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,edit:commands::Edit,mode:Mode,full_resolution:bool)->Result<()>{if mode==Mode::Proof||!matches!(&edit,commands::Edit::SetSceneProgram{..}){return Err(err("Invalid resident scene draft mode"))}let draft=serde_json::to_string(&edit)?;let mut s=self.shared.state.lock().unwrap();let generation=self.shared.generation.fetch_add(1,Ordering::AcqRel)+1;s.pending=Some(Request{full_resolution,submitted:Instant::now(),pick:true,p:Arc::new(Project::default()),sequence:Some(SequenceKey{indexed:false,journal,revision,hash,proxies:None,draft:Some(draft),solo:None}),shot:0,frame,mode,generation,epoch:s.epoch,prefetch:false});s.result=None;s.clear=false;self.shared.wake.notify_all();Ok(())}
 /// One transient SDR edit. A change in clip layers requires rebuilding
 /// the composition instead of patching the resident title-only scene.
 pub fn request_clip_draft(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,
     edit:&commands::Edit,mode:Mode,full_resolution:bool)->Result<()> {
  if !matches!(mode,Mode::Fast|Mode::GpuPreview)||!matches!(edit,
      commands::Edit::SetMotion{..}|commands::Edit::SetColorProgram{..}|commands::Edit::SetTimelineColor{..}|commands::Edit::SetTransition{..}){
   return Err(err("Expected clip transform, SDR color or transition"))
  }
  let draft=Some(serde_json::to_string(edit)?);
  let mut s=self.shared.state.lock().unwrap();
  let generation=self.shared.generation.fetch_add(1,Ordering::AcqRel)+1;
  let sequence=Some(SequenceKey{indexed:false,journal,revision,hash,proxies:None,draft,solo:None});
  s.pending=Some(Request{full_resolution,submitted:Instant::now(),pick:false,
       p:Arc::new(Project::default()),sequence,shot:0,frame,mode,generation,epoch:s.epoch,prefetch:false});
  s.result=None;s.clear=false;self.shared.wake.notify_all();Ok(())
 }
 pub fn take(&self)->Option<Result<Frame>>{self.shared.state.lock().unwrap().result.take()}
 /// Wait for the current generation without polling; never accept an obsolete result.
 pub(crate) fn wait_until(&self,deadline:Instant)->Result<Frame>{let mut q=self.shared.state.lock().map_err(|_|err("Preview worker state poisoned"))?;let generation=self.shared.generation.load(Ordering::Acquire);loop{if q.stop||self.shared.generation.load(Ordering::Acquire)!=generation{return Err(err("Preview request superseded"))}if let Some(v)=q.result.take(){return v}let left=deadline.saturating_duration_since(Instant::now());if left.is_zero(){return Err(err("Preview worker deadline"))}q=self.shared.wake.wait_timeout(q,left).map_err(|_|err("Preview worker state poisoned"))?.0;}}
 pub fn clear(&self){let mut s=self.shared.state.lock().unwrap();self.shared.generation.fetch_add(1,Ordering::AcqRel);s.pending=None;s.prefetch=None;s.result=None;s.cache.clear();s.cache_bytes=0;s.epoch=s.epoch.wrapping_add(1);s.clear=true;self.shared.wake.notify_all();}
 /// Prefetch predictivo: renderiza el fotograma probable siguiente
 /// cuando el worker está libre y lo guarda en caché acotada; una
 /// petición real siempre tiene prioridad y lo cancela (generación).
 pub fn prefetch_indexed(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,mode:Mode,full_resolution:bool,indexed:bool){let mut s=self.shared.state.lock().unwrap();let generation=self.shared.generation.load(Ordering::Acquire);s.prefetch=Some(Request{full_resolution,submitted:Instant::now(),pick:true,p:Arc::new(Project::default()),sequence:Some(SequenceKey{indexed,journal,revision,hash,proxies:None,draft:None,solo:None}),shot:0,frame,mode,generation,epoch:s.epoch,prefetch:true});self.shared.wake.notify_all();}
 /// (aciertos, fotogramas en caché, bytes) de la caché de vista.
 pub fn cache_stats(&self)->(u64,usize,usize){let s=self.shared.state.lock().unwrap();(s.cache_hits,s.cache.len(),s.cache_bytes)}
}
impl Drop for Session{fn drop(&mut self){let mut s=self.shared.state.lock().unwrap();self.shared.generation.fetch_add(1,Ordering::AcqRel);s.stop=true;s.pending=None;self.shared.wake.notify_all();}}
fn next(s:&Shared)->Option<Request>{let mut q=s.state.lock().unwrap();while !q.stop&&!q.clear&&q.pending.is_none()&&q.prefetch.is_none(){q=s.wake.wait(q).unwrap();}if q.stop{return None}q.clear=false;q.pending.take().or_else(||q.prefetch.take())}
fn stopped(s:&Shared)->bool{s.state.lock().unwrap().stop}
fn cache_key(r:&Request)->String{match &r.sequence{Some(k)=>format!("{}|{:?}|{}|{}|{}|{}|{}|{}|{:?}|{:?}|{:?}",r.epoch,r.mode,r.full_resolution,r.pick,r.frame,k.journal.display(),k.revision,k.hash,k.indexed,k.draft,k.solo),None=>format!("{}|{:?}|{}|{}|{}|{}|{:p}",r.epoch,r.mode,r.full_resolution,r.pick,r.frame,r.shot,Arc::as_ptr(&r.p))}}
const CACHE_MAX_FRAMES:usize=4;const CACHE_MAX_BYTES:usize=96*1024*1024;
fn cache_hit(s:&Shared,r:&Request)->Option<Frame>{if r.prefetch||r.sequence.as_ref().is_some_and(|k|k.draft.is_some()){return None}let mut q=s.state.lock().unwrap();let key=cache_key(r);let hit=q.cache.iter().rev().find(|(k,_)|*k==key).map(|(_,f)|f.clone());if hit.is_some(){q.cache_hits+=1;}hit}
fn publish(s:&Shared,r:&Request,v:Result<Frame>){let mut q=s.state.lock().unwrap();if q.stop{return}if let Ok(f)=&v{let key=cache_key(r);if let Some(pos)=q.cache.iter().position(|(k,_)|*k==key){let (_,old)=q.cache.remove(pos);q.cache_bytes-=old.rgb.len();}q.cache_bytes+=f.rgb.len();q.cache.push((key,f.clone()));while q.cache.len()>CACHE_MAX_FRAMES||q.cache_bytes>CACHE_MAX_BYTES{let (_,old)=q.cache.remove(0);q.cache_bytes-=old.rgb.len();}}if !r.prefetch&&s.generation.load(Ordering::Acquire)==r.generation{q.result=Some(v);s.wake.notify_all();}}
fn same(a:&Request,b:&Request)->bool{a.full_resolution==b.full_resolution&&a.epoch==b.epoch&&a.mode==b.mode&&a.pick==b.pick&&match (&a.sequence,&b.sequence){(Some(x),Some(y))=>x==y,(None,None)=>Arc::ptr_eq(&a.p,&b.p)&&a.shot==b.shot,_=>false}}
fn prepare(r:&Request)->Result<(douno_core::Project,Style,bool,Vec<graphic_pick::Binding>)>{if let Some(k)=&r.sequence{let(mut t,mut style,assume,groups)=if let Some(track)=&k.solo{sequence::prepare_video_solo(&k.journal,k.revision,&k.hash,track)?}else if let Some(draft)=&k.draft{let edit:commands::Edit=serde_json::from_str(draft)?;if r.pick{sequence::prepare_graphic_draft(&k.journal,k.revision,&k.hash,&edit)?}else{sequence::prepare_clip_draft(&k.journal,k.revision,&k.hash,&edit)?}}else if r.mode==Mode::HdrPq10{{let(t,s,a)=sequence::prepare_hdr_monitor(&k.journal,k.revision,&k.hash)?;(t,s,a,vec![])}}else if r.pick{sequence::prepare_visual_preview(&k.journal,k.revision,&k.hash)?}else{let(t,s,a)=sequence::prepare_preview(&k.journal,k.revision,&k.hash)?;(t,s,a,vec![])};if let Some(proxies)=&k.proxies{if r.mode!=Mode::Fast{return Err(err("Compressed proxies are fast-preview only"))}proxies.apply(&mut t)?;}if r.mode==Mode::GpuPreview{if !cfg!(feature="gpu"){return Err(err("Compile with gpu feature"))}style.render.provider=linear::tiles::Provider::Auto;}return Ok((t,style,assume,groups))}if r.mode==Mode::HdrPq10{return Err(err("HDR requires verified journal"))}validate(&r.p)?;if r.p.video_backend!=VideoBackend::Native{return Err(err("Select Rust / PTS compositor"))}let shot=r.p.shots.get(r.shot).ok_or_else(||err("Invalid shot"))?;let(w,h)=dimensions(&r.p.profile)?;let(t,mut style)=connector::prepare(&r.p,shot,w,h)?;if r.mode==Mode::GpuPreview{if !cfg!(feature="gpu"){return Err(err("Compile with gpu feature"))}style.render.provider=linear::tiles::Provider::Auto;}Ok((t,style,r.p.assume_sdr,vec![]))}
enum Render<'a>{Fast(linear::Engine<'a>),Proof(linear::proof::Reference<'a>)}
impl<'a> Render<'a>{fn new(p:&'a douno_core::Project,st:&'a Style,mode:Mode,assume:bool)->Result<Self>{let b=linear::budget_default();Ok(match mode{Mode::Proof=>Self::Proof(linear::proof::Reference::new(p,st,480,b,assume)?),Mode::Fast=>Self::Fast(linear::Engine::new(p,st,Some(480),b,assume)?),Mode::GpuPreview=>Self::Fast(linear::Engine::new_tiled(p,st,Some(480),b,assume)?),Mode::HdrPq10=>Self::Fast(linear::Engine::new_hdr_monitor(p,st,b,&linear::hdr_delivery::Settings::default())?)})}
 fn frame(&mut self,r:&Request,shared:&Shared)->Result<Frame>{let t=Instant::now();let cancel=||shared.generation.load(Ordering::Acquire)!=r.generation;let mut rgb=vec![];let(w,h,opens,backend,hardware_admission)=match self{Self::Fast(e)=>{if r.mode==Mode::HdrPq10{e.hdr_pq10(r.frame,&mut rgb,&cancel)?;}else{e.frame_bytes(r.frame,true,&mut rgb,&cancel)?;}(e.width,e.height,e.opens,e.report(1,t,if r.mode==Mode::HdrPq10{10}else{8},"none").provider.to_owned(),e.hardware_admissions().to_vec())},Self::Proof(e)=>{e.frame(r.frame,&mut rgb,&cancel)?;(e.width,e.height,e.decoder_opens(),"reference_cpu".into(),Vec::new())}};Ok(Frame{gpu_dispatches:None,gpu_fallbacks:None,estimated_engine_peak_bytes:None,engine_budget_bytes:None,queue_to_ready_ms:r.submitted.elapsed().as_millis(),graphics_stats:None,prepare_ms:0,pick:None,width:w as usize,height:h as usize,rgb,frame:r.frame,shot:r.shot,mode:r.mode,elapsed_ms:t.elapsed().as_millis(),decoder_opens:opens,backend,hardware_admission})}
 fn reset(&mut self){match self{Self::Fast(e)=>e.reset_decoders(),Self::Proof(e)=>e.reset_decoders()}}
}
fn resident(r:&Request)->bool{r.pick&&r.mode!=Mode::Proof&&r.sequence.as_ref().is_some_and(|k|k.proxies.is_none()&&k.solo.is_none())}
fn same_resident(a:&Request,b:&Request)->bool{resident(a)&&resident(b)&&a.full_resolution==b.full_resolution&&a.epoch==b.epoch&&a.mode==b.mode&&match(&a.sequence,&b.sequence){(Some(x),Some(y))=>x.indexed==y.indexed&&x.journal==y.journal&&x.revision==y.revision&&x.hash==y.hash,_=>false}}
fn run_resident(s:&Shared,first:Request)->Option<Request>{
 let start=Instant::now();let k=first.sequence.as_ref().unwrap();let (lease,p,mut base,assume,base_groups)=match sequence::GraphicLease::open(&k.journal,k.revision,&k.hash,first.mode==Mode::HdrPq10){Ok(x)=>x,Err(e)=>{publish(s,&first,Err(e));return None}};
 if first.mode==Mode::GpuPreview{if !cfg!(feature="gpu"){publish(s,&first,Err(err("Compile with gpu feature")));return None}base.render.provider=linear::tiles::Provider::Auto;}
 if k.indexed&&first.mode==Mode::Fast&&!first.full_resolution{base.render.proxy_dir=Some(sequence::proxy_root(&k.journal));}
 let b=linear::budget_default();let side=if first.full_resolution{None}else{Some(480)};let opened=match first.mode{Mode::Fast=>linear::Engine::new(&p,&base,side,b,assume),Mode::GpuPreview=>linear::Engine::new_tiled(&p,&base,side,b,assume),Mode::HdrPq10=>linear::Engine::new_hdr_monitor(&p,&base,b,&linear::hdr_delivery::Settings::default()),Mode::Proof=>unreachable!()};
 let mut engine=match opened{Ok(e)=>e,Err(e)=>{publish(s,&first,Err(e));return None}};if first.mode==Mode::Fast&&base.render.proxy_dir.is_none(){let configure=(||->Result<()>{if let Ok(policy)=std::env::var("DOUNO_GPU_DECODE"){if policy=="auto"||policy=="strict"{engine.enable_adaptive_d3d11(policy=="strict",&||s.generation.load(Ordering::Acquire)!=first.generation)?;}else if policy!="off"{return Err(err("DOUNO_GPU_DECODE must be off, auto or strict"))}}if std::env::var("DOUNO_CRAFT_TIMELINE").as_deref()==Ok("1"){engine.enable_craft_timeline_preview()?;}Ok(())})();if let Err(e)=configure{publish(s,&first,Err(e));return None}let _=engine.enable_graphic_residency();}
 let mut current=base;let mut groups=base_groups;let mut installed:Option<String>=None;let mut req=first;let mut initial=start.elapsed().as_millis();
 loop{if let Some(hit)=cache_hit(s,&req){publish(s,&req,Ok(hit));let r=next(s)?;if !same_resident(&req,&r){return Some(r)}req=r;continue}let started=Instant::now();let cancel=||s.generation.load(Ordering::Acquire)!=req.generation;let key=req.sequence.as_ref().unwrap();let result=(||->Result<Frame>{lease.check()?;if cancel(){return Err(err("Resident request superseded"))}if installed!=key.draft{let edit=key.draft.as_ref().map(|v|serde_json::from_str::<commands::Edit>(v)).transpose()?;let (mut st,next)=lease.draft(edit.as_ref())?;st.render.provider=current.render.provider;if serde_json::to_value(&current.scene_program)?!=serde_json::to_value(&st.scene_program)?{engine.replace_scene_program(st.scene_program.clone())?;}
 if serde_json::to_value((&current.motion,&current.graphic_mattes,&current.spatial_titles))?!=serde_json::to_value((&st.motion,&st.graphic_mattes,&st.spatial_titles))?{engine.replace_graphics(st.motion.clone(),st.graphic_mattes.clone(),st.spatial_titles.clone())?;}current=st;groups=next;installed=key.draft.clone();}let prepare_ms=initial+started.elapsed().as_millis();let render=Instant::now();let mut rgb=vec![];if req.mode==Mode::HdrPq10{engine.hdr_pq10(req.frame,&mut rgb,&cancel)?;}else{engine.frame_bytes(req.frame,true,&mut rgb,&cancel)?;}let(w,h)=(engine.width as usize,engine.height as usize);let pick=if groups.is_empty(){None}else{Some(Arc::new(graphic_pick::PickScene::build(&current,&groups,req.frame,w,h)?))};if cancel(){return Err(err("Resident frame superseded"))}lease.check()?;let report=engine.report(1,render,if req.mode==Mode::HdrPq10{10}else{8},"none");Ok(Frame{gpu_dispatches:Some(report.gpu_dispatches),gpu_fallbacks:Some(report.gpu_fallbacks),estimated_engine_peak_bytes:Some(engine.peak),engine_budget_bytes:Some(engine.budget),queue_to_ready_ms:req.submitted.elapsed().as_millis(),graphics_stats:Some(engine.graphics_stats()),prepare_ms,pick,width:w,height:h,rgb,frame:req.frame,shot:req.shot,mode:req.mode,elapsed_ms:render.elapsed().as_millis(),decoder_opens:engine.opens,backend:report.provider.to_owned(),hardware_admission:engine.hardware_admissions().to_vec()})})();initial=0;if result.is_err(){engine.reset_decoders();}publish(s,&req,result);let r=next(s)?;if !same_resident(&req,&r){return Some(r)}req=r;}
}
fn run(s:Arc<Shared>){let mut pending=None;while !stopped(&s){let Some(first)=pending.take().or_else(||next(&s))else{continue};if let Some(hit)=cache_hit(&s,&first){publish(&s,&first,Ok(hit));continue}if resident(&first){pending=run_resident(&s,first);continue}let(t,style,assume,groups)=match prepare(&first){Ok(v)=>v,Err(e)=>{publish(&s,&first,Err(e));continue}};let mut engine=match Render::new(&t,&style,first.mode,assume).and_then(|mut engine|{if first.mode==Mode::Fast&&first.sequence.as_ref().is_some_and(|k|k.proxies.is_none()&&k.draft.is_none()&&k.solo.is_none()){
 if let Ok(policy)=std::env::var("DOUNO_GPU_DECODE"){if policy=="auto"||policy=="strict"{if let Render::Fast(e)=&mut engine{e.enable_adaptive_d3d11(policy=="strict",&||s.generation.load(Ordering::Acquire)!=first.generation)?;}}else if policy!="off"{return Err(err("DOUNO_GPU_DECODE must be off, auto or strict"))}}
 }if first.mode==Mode::Fast&&first.sequence.as_ref().is_some_and(|k|k.proxies.is_none()&&k.draft.is_none()&&k.solo.is_none())&&std::env::var("DOUNO_CRAFT_TIMELINE").as_deref()==Ok("1"){
 if let Render::Fast(e)=&mut engine{e.enable_craft_timeline_preview()?;}
 }if first.sequence.as_ref().and_then(|k|k.proxies.as_ref()).is_some_and(|p|p.hardware()){match &mut engine{Render::Fast(e)=>e.enable_d3d11_preview()?,_=>return Err(err("Hardware proxy requires Fast preview"))}}Ok(engine)}){Ok(v)=>v,Err(e)=>{publish(&s,&first,Err(e));continue}};let mut req=first;loop{let result=engine.frame(&req,&s).and_then(|mut f|{if req.pick&&req.mode!=Mode::HdrPq10&&!groups.is_empty(){f.pick=Some(Arc::new(graphic_pick::PickScene::build(&style,&groups,req.frame,f.width,f.height)?));}Ok(f)});if result.is_err(){engine.reset();}publish(&s,&req,result);let Some(r)=next(&s)else{break};if !same(&req,&r){pending=Some(r);break}req=r;}}}

#[cfg(test)]mod cache_tests{use super::*;
 fn req(frame:u64,prefetch:bool)->Request{Request{full_resolution:false,submitted:Instant::now(),pick:true,p:Arc::new(Project::default()),sequence:Some(SequenceKey{indexed:false,journal:PathBuf::from("j"),revision:3,hash:"h".into(),proxies:None,draft:None,solo:None}),shot:0,frame,mode:Mode::Fast,generation:1,epoch:0,prefetch}}
 fn frame(frame:u64)->Frame{Frame{gpu_dispatches:None,gpu_fallbacks:None,estimated_engine_peak_bytes:None,engine_budget_bytes:None,queue_to_ready_ms:0,graphics_stats:None,prepare_ms:0,pick:None,width:2,height:2,rgb:vec![7;12],frame,shot:0,mode:Mode::Fast,elapsed_ms:0,decoder_opens:0,backend:"test".into(),hardware_admission:vec![]}}
 #[test]fn prefetch_llena_cache_y_real_acierta_sin_recalcular(){
  let shared=Shared{state:Mutex::new(State{pending:None,prefetch:None,result:None,clear:false,stop:false,epoch:0,cache:Vec::new(),cache_bytes:0,cache_hits:0}),wake:Condvar::new(),generation:AtomicU64::new(1)};
  // El prefetch no publica resultado visible, solo caché.
  publish(&shared,&req(10,true),Ok(frame(10)));
  assert!(shared.state.lock().unwrap().result.is_none());
  let hit=cache_hit(&shared,&req(10,false)).unwrap();
  assert_eq!(hit.frame,10);
  assert!(cache_hit(&shared,&req(11,false)).is_none());
  assert_eq!(shared.state.lock().unwrap().cache_hits,1);
  // Caché acotada: 4 fotogramas máximo.
  for f in 11..20{publish(&shared,&req(f,true),Ok(frame(f)));}
  let q=shared.state.lock().unwrap();
  assert_eq!(q.cache.len(),CACHE_MAX_FRAMES);
  assert!(q.cache_bytes<=CACHE_MAX_BYTES);
 }
}
#[cfg(test)]mod epoch_tests{use super::*;#[test]fn clear_epoch_forces_engine_replacement(){let p=Arc::new(Project::default());let request=|epoch|Request{full_resolution:false,submitted:Instant::now(),pick:false,p:p.clone(),sequence:None,shot:0,frame:0,mode:Mode::Fast,generation:1,epoch,prefetch:false};assert!(same(&request(0),&request(0)));assert!(!same(&request(0),&request(1)));}}

 /// Opt-in physical HDR surface adapter. Call from a UI worker, not the event loop.
 #[derive(Default)]pub struct NativeGraphicMonitor{monitor:native_hdr_monitor::Monitor}
 impl NativeGraphicMonitor{
  pub fn present(&mut self,journal:&Path,revision:u64,hash:&str,frame:u64,id:String,style:typography::kinetic::Style)->Result<Value>{self.monitor.present_graphic_draft(journal,revision,hash,frame,commands::Edit::SetTitleStyle{id,style},&||false)}
  pub fn clear(&mut self){self.monitor.clear();}
 }

 /// One in-flight HDR render and one replaceable pending draft. Never blocks egui.
 struct HdrDraftRequest{journal:PathBuf,revision:u64,hash:String,frame:u64,edit:commands::Edit}
 struct HdrDraftState{pending:Option<(u64,HdrDraftRequest)>,result:Option<Result<Value>>,clear:bool,stop:bool,working:bool}
 struct HdrDraftShared{state:Mutex<HdrDraftState>,wake:Condvar,generation:AtomicU64}
 pub struct AsyncNativeGraphic{shared:Arc<HdrDraftShared>}
 impl AsyncNativeGraphic{
  pub fn available()->bool{cfg!(windows)&&native_hdr_monitor::available()&&resident_hdr::requested()}
  pub fn new()->Self{let shared=Arc::new(HdrDraftShared{state:Mutex::new(HdrDraftState{pending:None,result:None,clear:false,stop:false,working:false}),wake:Condvar::new(),generation:AtomicU64::new(0)});let worker=shared.clone();std::thread::spawn(move||{
    let mut monitor=NativeGraphicMonitor::default();loop{let mut q=worker.state.lock().unwrap();while !q.stop&&!q.clear&&q.pending.is_none(){q=worker.wake.wait(q).unwrap();}if q.stop{break}let clear=std::mem::take(&mut q.clear);let request=q.pending.take();q.working=request.is_some()||clear;drop(q);if clear{monitor.clear();}let Some((g,r))=request else{worker.state.lock().unwrap().working=false;continue};
     let cancel=||worker.generation.load(Ordering::Acquire)!=g;if cancel(){worker.state.lock().unwrap().working=false;continue}let result=monitor.monitor.present_graphic_draft(&r.journal,r.revision,&r.hash,r.frame,r.edit,&cancel);let mut q=worker.state.lock().unwrap();q.working=false;if !q.stop&&!cancel(){q.result=Some(result);} }
    monitor.clear();
   });Self{shared}}
  pub fn request(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,id:String,style:typography::kinetic::Style){self.request_edit(journal,revision,hash,frame,commands::Edit::SetTitleStyle{id,style});}
  pub fn request_edit(&self,journal:PathBuf,revision:u64,hash:String,frame:u64,edit:commands::Edit){let mut q=self.shared.state.lock().unwrap();let g=self.shared.generation.fetch_add(1,Ordering::AcqRel)+1;q.pending=Some((g,HdrDraftRequest{journal,revision,hash,frame,edit}));q.result=None;self.shared.wake.notify_one();}
  pub fn pending(&self)->bool{let q=self.shared.state.lock().unwrap();q.working||q.pending.is_some()||q.clear||q.result.is_some()}
  pub fn take(&self)->Option<Result<Value>>{self.shared.state.lock().unwrap().result.take()}
  pub fn clear(&self){let mut q=self.shared.state.lock().unwrap();self.shared.generation.fetch_add(1,Ordering::AcqRel);q.pending=None;q.result=None;q.clear=true;self.shared.wake.notify_one();}
 }
 impl Drop for AsyncNativeGraphic{fn drop(&mut self){let mut q=self.shared.state.lock().unwrap();self.shared.generation.fetch_add(1,Ordering::AcqRel);q.stop=true;q.pending=None;self.shared.wake.notify_one();}}
