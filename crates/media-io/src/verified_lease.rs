//! A verified local source. Only Windows share-denial is treated as a lease;
//! other systems keep strict SHA-256 checks rather than trusting stat metadata.
use douno_core::Result;
use std::{fs::File,io::Read,path::{Path,PathBuf}};
use sha2::{Digest,Sha256};
pub struct VerifiedMediaLease{path:PathBuf,sha:String,
 #[cfg(windows)] handle:same_file::Handle,
 #[cfg(windows)] protected:bool,
}
fn digest(mut f:File,cancel:&dyn Fn()->bool)->Result<String>{let mut h=Sha256::new();let mut b=vec![0u8;1024*1024];loop{if cancel(){return Err("lease cancelled".into())}let n=f.read(&mut b)?;if n==0{break}h.update(&b[..n]);}Ok(format!("{:x}",h.finalize()))}
impl VerifiedMediaLease{
 pub fn open(path:&Path,sha:&str,cancel:&dyn Fn()->bool)->Result<Self>{
  let path=path.canonicalize()?;
  #[cfg(windows)]{
   use std::os::windows::fs::OpenOptionsExt;
   // FILE_SHARE_READ: deny new writers and delete/rename access while held.
   let (file,protected)=match std::fs::OpenOptions::new().read(true).share_mode(1).open(&path){Ok(f)=>(f,true),Err(_)=>(File::open(&path)?,false)};
   if !file.metadata()?.is_file()||digest(file.try_clone()?,cancel)?!=sha{return Err("lease source hash mismatch".into())}
   let handle=same_file::Handle::from_file(file)?;
   let lease=Self{path,sha:sha.into(),handle,protected};lease.verify(cancel)?;Ok(lease)
  }
  #[cfg(not(windows))]{if digest(File::open(&path)?,cancel)?!=sha{return Err("lease source hash mismatch".into())}Ok(Self{path,sha:sha.into()})}
 }
 pub fn verify(&self,cancel:&dyn Fn()->bool)->Result<()>{
  if cancel(){return Err("lease cancelled".into())}
  #[cfg(windows)]{if self.protected{
   if same_file::Handle::from_path(&self.path)?!=self.handle{return Err("leased path identity changed".into())}
   return Ok(())
  }}
  if digest(File::open(&self.path)?,cancel)?!=self.sha{return Err("leased source changed".into())}Ok(())
 }
 pub fn uses_share_denial(&self)->bool{#[cfg(windows)]{return self.protected}#[cfg(not(windows))]{false}}
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn lease_detects_mutation_or_prevents_it(){let path=std::env::temp_dir().join(format!("edit-lease-test-{}",std::process::id()));std::fs::write(&path,b"original").unwrap();let sha=crate::hash(&path).unwrap();let lease=VerifiedMediaLease::open(&path,&sha,&||false).unwrap();assert!(lease.verify(&||false).is_ok());assert!(lease.verify(&||true).is_err());if lease.uses_share_denial(){assert!(std::fs::write(&path,b"changed").is_err());assert!(lease.verify(&||false).is_ok());}else{std::fs::write(&path,b"changed").unwrap();assert!(lease.verify(&||false).is_err());}drop(lease);std::fs::remove_file(path).unwrap();}
}
