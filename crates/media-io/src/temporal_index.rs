//! Content-addressed temporal index reuse. Preview-only consumers opt in;
//! proof/export continue to probe originals. Local cache is trusted application data.
use crate::vfr::Index;
use douno_core::Result;
use serde::{Serialize,Deserialize};
use sha2::{Digest,Sha256};
use std::{collections::VecDeque,fs::{self,File,OpenOptions},io::{Read,Write},path::{Path,PathBuf},process::Command,sync::{Mutex,OnceLock,atomic::{AtomicU64,Ordering}}};
const LIMIT:usize=16*1024*1024;
const DISK_LIMIT:usize=8*1024*1024;
const SLOTS:usize=32;
static CACHE:OnceLock<Mutex<VecDeque<(String,Index,usize)>>>=OnceLock::new();
static HIT:AtomicU64=AtomicU64::new(0);static DISK_HIT:AtomicU64=AtomicU64::new(0);static PROBE:AtomicU64=AtomicU64::new(0);static SERIAL:AtomicU64=AtomicU64::new(0);
#[derive(Clone,Copy,Debug,Serialize)]pub struct Stats{pub memory_hits:u64,pub disk_hits:u64,pub probes:u64}
pub fn stats()->Stats{Stats{memory_hits:HIT.load(Ordering::Relaxed),disk_hits:DISK_HIT.load(Ordering::Relaxed),probes:PROBE.load(Ordering::Relaxed)}}
#[derive(Serialize,Deserialize)]struct Record{schema:u32,key:String,index:Index,digest:String}
fn digest(data:&[u8])->String{format!("{:x}",Sha256::digest(data))}
fn key(sha:&str)->Result<String>{
 let exe=std::env::var_os("DOUNO_FFPROBE").unwrap_or_else(||"ffprobe".into());
 let version=crate::checked(Command::new(&exe).arg("-version"))?;
 if version.stdout.len()>65536{return Err("provider version too large".into())}
 Ok(digest(&serde_json::to_vec(&(1,sha,exe.to_string_lossy(),digest(&version.stdout)))?))
}
fn valid(index:&Index)->Result<()>{
 index.validate()?;if index.pts.len()>216000||index.width!=2||index.height!=2||!index.source.is_empty()||!index.rgb_hash.is_empty(){return Err("unexpected temporal index contract".into())}Ok(())
}
fn slot(root:&Path,key:&str)->PathBuf{root.join(format!("index-{:02}.json",usize::from_str_radix(&key[..2],16).unwrap_or(0)%SLOTS))}
fn read(root:&Path,key:&str)->Result<Index>{
 let p=slot(root,key);if !fs::symlink_metadata(&p)?.file_type().is_file(){return Err("not a regular cache record".into())}
 let mut raw=Vec::new();File::open(p)?.take(DISK_LIMIT as u64+1).read_to_end(&mut raw)?;
 if raw.len()>DISK_LIMIT{return Err("temporal cache record exceeds limit".into())}
 let r:Record=serde_json::from_slice(&raw)?;
 if r.schema!=1||r.key!=key||digest(&serde_json::to_vec(&r.index)?)!=r.digest{return Err("temporal cache identity mismatch".into())}
 valid(&r.index)?;Ok(r.index)
}
fn save(root:&Path,key:&str,index:&Index)->Result<()>{
 fs::create_dir_all(root)?;
 let r=Record{schema:1,key:key.into(),index:index.clone(),digest:digest(&serde_json::to_vec(index)?)};
 let raw=serde_json::to_vec(&r)?;if raw.len()>DISK_LIMIT{return Ok(())}
 let dest=slot(root,key);let lock=dest.with_extension("lock");
 // Cross-process single writer per fixed slot; a stale lock merely disables caching.
 fs::create_dir(&lock)?;
 struct Guard(PathBuf);impl Drop for Guard{fn drop(&mut self){let _=fs::remove_dir(&self.0);}}
 let _g=Guard(lock);
 let tmp=root.join(format!(".index-{}-{}.tmp",std::process::id(),SERIAL.fetch_add(1,Ordering::Relaxed)));
 struct Temp(PathBuf);impl Drop for Temp{fn drop(&mut self){let _=fs::remove_file(&self.0);}}
 let mut f=OpenOptions::new().create_new(true).write(true).open(&tmp)?;let _t=Temp(tmp.clone());f.write_all(&raw)?;f.sync_all()?;drop(f);
 if let Ok(m)=fs::symlink_metadata(&dest){if !m.file_type().is_file(){return Err("unexpected cache slot type".into())}fs::remove_file(&dest)?;}
 fs::rename(&tmp,dest)?;Ok(())
}
fn remember(key:String,index:&Index){
 let size=index.pts.capacity().saturating_mul(8)+index.key_ordinals.capacity().saturating_mul(std::mem::size_of::<usize>())+1024;
 if size>LIMIT{return}
 let Ok(mut cache)=CACHE.get_or_init(||Mutex::new(VecDeque::new())).lock()else{return};
 cache.retain(|(k,_,_)|k!=&key);
 while cache.len()>=32||cache.iter().map(|(_,_,n)|*n).sum::<usize>()+size>LIMIT{cache.pop_front();}
 cache.push_back((key,index.clone(),size));
}
/// Verify original bytes even on cache hits; never use path/mtime alone.
pub fn inspect(path:&Path,sha:&str,cancel:&dyn Fn()->bool)->Result<Index>{
 let lease=crate::verified_lease::VerifiedMediaLease::open(path,sha,cancel)?;
 let key=key(sha)?;
 let cached={let mut c=CACHE.get_or_init(||Mutex::new(VecDeque::new())).lock().map_err(|_|"temporal cache poisoned")?;if let Some(i)=c.iter().position(|(k,_,_)|k==&key){let e=c.remove(i).unwrap();let v=e.1.clone();c.push_back(e);Some(v)}else{None}};
 if let Some(index)=cached{lease.verify(cancel)?;HIT.fetch_add(1,Ordering::Relaxed);return Ok(index)}
 let root=std::env::var_os("DOUNO_TEMPORAL_INDEX_DIR").map(PathBuf::from);
 if let Some(index)=root.as_ref().and_then(|r|read(r,&key).ok()){lease.verify(cancel)?;remember(key,&index);DISK_HIT.fetch_add(1,Ordering::Relaxed);return Ok(index)}
 let index=crate::vfr::inspect(path)?;valid(&index)?;lease.verify(cancel)?;PROBE.fetch_add(1,Ordering::Relaxed);
 if let Some(root)=root{let _=save(&root,&key,&index);}
 remember(key,&index);Ok(index)
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn corrupted_record_is_refused(){let dir=std::env::temp_dir().join(format!("edit-index-test-{}",std::process::id()));fs::create_dir(&dir).unwrap();let key="11".repeat(32);let index=Index{version:1,source:String::new(),width:2,height:2,num:1,den:24,pts:vec![0,1,2],key_ordinals:vec![0],end:3,rgb_hash:String::new(),transfer:"bt709".into(),primaries:"bt709".into(),matrix:"bt709".into(),range:"tv".into()};save(&dir,&key,&index).unwrap();assert_eq!(read(&dir,&key).unwrap().pts,index.pts);fs::write(slot(&dir,&key),b"corrupt").unwrap();assert!(read(&dir,&key).is_err());fs::remove_dir_all(dir).unwrap();}
}
