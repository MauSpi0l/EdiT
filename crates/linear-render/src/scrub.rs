//! Persistent latest-request-wins frame session. A request supersedes pending work.
use crate::{Engine,compositor::Style};
use douno_core::{Project,Result};
use serde::Deserialize;
use std::{io::{BufRead,Write},path::Path,sync::{Mutex,Condvar,atomic::{AtomicU64,Ordering}},time::Instant};
#[derive(Clone,Copy,Deserialize)]struct Request{frame:u64,#[serde(default)]id:u64}
struct State{pending:Option<(u64,Request)>,closed:bool}
struct Queue{state:Mutex<State>,wake:Condvar,generation:AtomicU64}
impl Queue{
 fn new()->Self{Self{state:Mutex::new(State{pending:None,closed:false}),wake:Condvar::new(),generation:AtomicU64::new(0)}}
 fn submit(&self,r:Request){let mut s=self.state.lock().unwrap();let g=self.generation.fetch_add(1,Ordering::AcqRel)+1;s.pending=Some((g,r));self.wake.notify_one();}
 fn close(&self){let mut s=self.state.lock().unwrap();s.closed=true;self.wake.notify_all();}
 fn next(&self)->Option<(u64,Request)>{let mut s=self.state.lock().unwrap();loop{if let Some(r)=s.pending.take(){return Some(r)}if s.closed{return None}s=self.wake.wait(s).unwrap();}}
 fn current(&self,g:u64)->bool{self.generation.load(Ordering::Acquire)==g}
}
fn emit(v:serde_json::Value)->Result<()> {let stdout=std::io::stdout();let mut out=stdout.lock();writeln!(out,"{v}")?;out.flush()?;Ok(())}
pub fn run(p:&Project,style:&Style,side:u32,budget:u64,assume:bool,out:&Path)->Result<()> {
 let mut engine=if style.render.provider!=crate::tiles::Provider::Cpu{Engine::new_tiled(p,style,Some(side),budget,assume)?}else{Engine::new(p,style,Some(side),budget,assume)?};std::fs::create_dir(out)?;let q=Queue::new();let(w,h)=(engine.width,engine.height);emit(serde_json::json!({"type":"ready","width":w,"height":h,"frames":engine.end}))?;
 // Engine stays on worker; user input is read on the calling thread. No unbounded queue.
 std::thread::scope(|scope|->Result<()>{let worker=scope.spawn(||->Result<()>{let mut rgb=Vec::new();let mut last=None;let mut policy=douno_performance::detect();policy.preview_max_side=side;let mut governor=douno_performance::Governor::new(policy);while let Some((g,r))=q.next(){let started=Instant::now();let result=engine.frame_bytes(r.frame,true,&mut rgb,&||!q.current(g));match result{Ok(())=>{if !q.current(g){continue}let path=out.join(format!("frame-{g}.ppm"));let mut file=std::fs::OpenOptions::new().create_new(true).write(true).open(&path)?;write!(file,"P6\n{w} {h}\n255\n")?;file.write_all(&rgb)?;drop(file);let gate=q.state.lock().unwrap();if !q.current(g){drop(gate);let _=std::fs::remove_file(path);continue}let elapsed=started.elapsed().as_secs_f64()*1000.;governor.observe(elapsed,1000./p.profile.fps.num as f64);emit(serde_json::json!({"type":"frame","id":r.id,"generation":g,"frame":r.frame,"path":path,"elapsed_ms":elapsed,"recommended_preview_side":governor.policy.preview_max_side,"smoothed_latency_ms":governor.ewma_ms,"cache_hits":engine.cache.hits,"cache_bytes":engine.cache.used(),"cache_evictions":engine.cache.evictions}))?;drop(gate);if let Some(old)=last.replace(path){let _=std::fs::remove_file(old);}},Err(e)=>{engine.reset_decoders();if q.current(g){emit(serde_json::json!({"type":"error","id":r.id,"generation":g,"error":e.to_string()}))?;}}}}Ok(())});let input=std::io::stdin();let mut err=None;for line in input.lock().lines(){match line{Ok(l)=>{if l.trim().is_empty(){continue}if l.trim()=="quit"{break}match serde_json::from_str::<Request>(&l){Ok(r)=>q.submit(r),Err(e)=>eprintln!("invalid request: {e}")}},Err(e)=>{err=Some(e);break}}}q.close();worker.join().map_err(|_|"scrub worker panicked")??;if let Some(e)=err{return Err(e.into())}Ok(())})
}
#[cfg(test)]mod tests{use super::*;#[test]fn replaces_pending(){let q=Queue::new();q.submit(Request{frame:1,id:1});q.submit(Request{frame:9,id:2});let(g,r)=q.next().unwrap();assert_eq!(r.frame,9);assert!(!q.current(g-1));assert!(q.current(g));q.close();assert!(q.next().is_none());}}
