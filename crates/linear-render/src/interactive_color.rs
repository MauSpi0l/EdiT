//! Interactive preview uses cached composed linear light; never a delivery
//! cache. Revision and source lease are enforced by the Studio caller.
use crate::{compositor::Canvas,scene_program::SceneProgram,gpu::Backend,tiles::Provider};
use douno_core::Result;
use serde::Serialize;
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Key{pub revision:u64,pub document:String,pub frame:u64,pub side:u32,pub source_contract:String}
#[derive(Default)]
pub struct Cache{key:Option<Key>,base:Option<Canvas>,work:Option<Canvas>,backend:Option<Backend>,base_display:Vec<u8>,last_program:Option<Vec<u8>>,last:Option<Preview>,hits:u64,misses:u64}
#[derive(Clone,Debug,Serialize)]
pub struct Preview{pub width:usize,pub height:usize,#[serde(skip_serializing)]pub before:Vec<u8>,#[serde(skip_serializing)]pub after:Vec<u8>,pub histogram:Vec<Vec<u64>>,pub outside:[u64;3],pub cache_hit:bool,pub result_hit:bool,pub retained_bytes:usize,pub prepare_us:u64,pub evaluate_us:u64,pub scopes_us:u64,pub provider:String,pub dispatches:u64}
impl Cache{
 pub fn matches(&self,k:&Key)->bool{self.key.as_ref()==Some(k)}
 pub fn clear(&mut self){*self=Self::default()}
 pub fn install(&mut self,k:Key,base:Canvas)->Result<()>{
  if base.w==0||base.h==0||base.w.max(base.h)>768{return Err("Interactive preview bounds".into())}
  let work=Canvas::new(base.w,base.h)?;
  base.rgb8_display(&mut self.base_display);self.key=Some(k);self.base=Some(base);self.work=Some(work);self.backend=None;self.last=None;self.last_program=None;self.hits=0;self.misses+=1;Ok(())
 }
 pub fn render(&mut self,k:&Key,program:&SceneProgram,gpu:bool)->Result<Preview>{
  if !self.matches(k){return Err("Interactive cache miss".into())}
  let start=std::time::Instant::now();let signature=serde_json::to_vec(&(program,gpu))?;
  if self.last_program.as_ref()==Some(&signature){if let Some(last)=&self.last{let mut q=last.clone();q.cache_hit=true;q.result_hit=true;q.prepare_us=0;q.evaluate_us=0;q.scopes_us=0;self.hits+=1;return Ok(q)}}
  let base=self.base.as_ref().ok_or("No interactive base")?;let work=self.work.as_mut().ok_or("No interactive work")?;
  let prepared=program.prepare(k.frame)?;
  if gpu&&self.backend.is_none(){self.backend=Some(Backend::new(Provider::Auto,base.w*base.h)?);}
  let prepare_us=start.elapsed().as_micros()as u64;let start=std::time::Instant::now();work.copy_linear_from(base)?;
  let (provider,dispatches)=if gpu{let b=self.backend.as_mut().unwrap();let old=b.dispatches;crate::tiles::apply_interactive_scene(work,&prepared,b)?;(if b.dispatches>old{b.label().into()}else{"cpu_reference_or_neutral".into()},b.dispatches-old)}else{work.apply_scene_program(&prepared)?;("cpu_reference".into(),0)};
  let evaluate_us=start.elapsed().as_micros()as u64;let start=std::time::Instant::now();let before=self.base_display.clone();let mut after=vec![];work.rgb8_display(&mut after);
  // Thread-local integer bins, deterministic reduction. No atomics per pixel.
  let n=work.linear_pixels().len();let threads=std::thread::available_parallelism().map_or(1,|v|v.get()).min(4);let chunk=n.div_ceil(threads).max(1);
  let (hist,outside)=std::thread::scope(|scope|{let jobs=work.linear_pixels().chunks(chunk).map(|part|scope.spawn(move||{let mut bins=[[0u64;256];3];let mut outside=[0u64;3];for p in part{let x=p.straight();for c in 0..3{if !(0.0..=1.).contains(&x[c]){outside[c]+=1}else{bins[c][(x[c]*255.).round()as usize]+=1}}}(bins,outside)})).collect::<Vec<_>>();let mut bins=[[0u64;256];3];let mut outside=[0u64;3];for job in jobs{let(b,o)=job.join().expect("scope worker");for c in 0..3{outside[c]+=o[c];for i in 0..256{bins[c][i]+=b[c][i]}}}(bins.map(|b|b.to_vec()).to_vec(),outside)});
  let q=Preview{width:base.w,height:base.h,before,after,histogram:hist,outside,cache_hit:self.hits>0,result_hit:false,retained_bytes:n*16*4+n*9+3*256*8+signature.len(),prepare_us,evaluate_us,scopes_us:start.elapsed().as_micros()as u64,provider,dispatches};
  self.hits+=1;self.last_program=Some(signature);self.last=Some(q.clone());Ok(q)
 }
}
#[cfg(test)]mod tests{use super::*;use crate::compositor::Pixel;#[test]fn exact_reuse_and_invalidation(){let mut c=Canvas::new(16,8).unwrap();c.pixels.fill(Pixel::from_straight([0.2,0.4,1.2],1.));let k=Key{revision:1,document:"a".into(),frame:0,side:192,source_contract:"native".into()};let mut cache=Cache::default();cache.install(k.clone(),c).unwrap();let p=SceneProgram::default();let a=cache.render(&k,&p,false).unwrap();assert_eq!(a.before,a.after);assert_eq!(a.outside,[0,0,128]);let b=cache.render(&k,&p,false).unwrap();assert!(b.result_hit);assert_eq!(a.after,b.after);let mut stale=k;stale.revision=2;assert!(cache.render(&stale,&p,false).is_err());}}

#[cfg(test)]mod latency_bench{
 use super::*;
 use crate::compositor::Pixel;
 use douno_color::authority::scene::primary::{Control,Influence,Primary,PrimaryStack};
 fn fixture()->(Key,Canvas){let mut c=Canvas::new(384,216).unwrap();for(i,p)in c.pixels.iter_mut().enumerate(){let x=i as f32/(384.*216.);*p=Pixel::from_straight([x*0.7,0.18,x*0.5],1.);}let k=Key{revision:0,document:"synthetic".into(),frame:0,side:384,source_contract:"synthetic".into()};(k,c)}
 fn program(i:usize)->SceneProgram{SceneProgram{primaries:PrimaryStack{controls:vec![Control{influence:Influence::All,strength:1.,operations:vec![Primary::Wheel{ev:(i as f32+1.)*0.002,tint:[0.015,0.,-0.015]}]}]},..Default::default()}}
 fn stats(mut a:Vec<f64>)->serde_json::Value{a.sort_by(f64::total_cmp);serde_json::json!({"n":a.len(),"p50_ms":a[a.len()/2],"p99_ms":a[((a.len()as f64*0.99).ceil()as usize).min(a.len())-1]})}
 #[test]fn interactive_cache_cpu_bench(){let(k,c)=fixture();let mut cache=Cache::default();cache.install(k.clone(),c).unwrap();let mut cold=vec![];let mut hot=vec![];let mut duplicate=vec![];let mut bytes=0;for i in 0..35{let p=program(i);let t=std::time::Instant::now();let a=cache.render(&k,&p,false).unwrap();let x=t.elapsed().as_secs_f64()*1000.;let t=std::time::Instant::now();let b=cache.render(&k,&p,false).unwrap();let y=t.elapsed().as_secs_f64()*1000.;assert_eq!(a.after,b.after);assert!(b.result_hit);let t=std::time::Instant::now();let(k2,c2)=fixture();let mut other=Cache::default();other.install(k2.clone(),c2).unwrap();let q=other.render(&k2,&p,false).unwrap();let z=t.elapsed().as_secs_f64()*1000.;assert_eq!(a.after,q.after);if i>=5{hot.push(x);duplicate.push(y);cold.push(z);}bytes=a.retained_bytes;}
 println!("CE2_INTERACTIVE_CPU_BENCH {}",serde_json::json!({"warm":stats(hot),"duplicate":stats(duplicate),"cold_synthetic_canvas":stats(cold),"retained_cpu_bytes_estimate":bytes,"resolution":[384,216],"scope":"synthetic CPU viewport only; not full video decode or hardware display"}));}
 #[cfg(feature="gpu")]
 #[test]
 #[ignore="requires physical integrated/discrete GPU; no software adapter substitution"]
 fn ce2_interactive_physical(){let(k,c)=fixture();let mut cache=Cache::default();cache.install(k.clone(),c).unwrap();let backend=Backend::new(Provider::Gpu,384*216).unwrap();let adapter=backend.physical_adapter().expect("physical adapter required");cache.backend=Some(backend);let mut cpu=vec![];let mut gpu=vec![];let mut max_code=0u8;for i in 0..65{let p=program(i);let t=std::time::Instant::now();let a=cache.render(&k,&p,false).unwrap();let ct=t.elapsed().as_secs_f64()*1000.;let t=std::time::Instant::now();let b=cache.render(&k,&p,true).unwrap();let gt=t.elapsed().as_secs_f64()*1000.;assert!(b.dispatches>0);for (x,y)in a.after.iter().zip(&b.after){max_code=max_code.max(x.abs_diff(*y));}assert!(max_code<=1);if i>=5{cpu.push(ct);gpu.push(gt);}}
 println!("CE2_INTERACTIVE_PHYSICAL {}",serde_json::json!({"adapter":adapter,"cpu":stats(cpu),"gpu_including_readback":stats(gpu),"max_rgb8_code_error":max_code,"scope":"physical adapter, cached synthetic viewport, no monitor or full timeline measurement"}));}
}
