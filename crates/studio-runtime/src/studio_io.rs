//! Explicit browser-selected local bytes. No RPC accepts arbitrary filesystem
//! paths. Uploads are streamed in bounded chunks to journal-local scratch.
use super::*;
use std::io::Write;
pub const MAX_FILE:u64=1024*1024*1024;
const MAX_STORE:u64=8*1024*1024*1024;
fn id_ok(id:&str)->bool{!id.is_empty()&&id.len()<=64&&id.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-')}
fn filename(name:&str,kind:media_ingestion::Kind)->Result<String>{
 // Only use extension and a safe ASCII display stem; never interpret a path.
 if name.is_empty()||name.len()>240||name.contains('/')||name.contains('\\')||name.chars().any(|c|c.is_control()){return Err(err("Invalid media filename"))}
 let p=Path::new(name);let ext=p.extension().and_then(|s|s.to_str()).unwrap_or("").to_ascii_lowercase();
 let allowed=match kind{media_ingestion::Kind::Image=>matches!(ext.as_str(),"png"|"jpg"|"jpeg"),media_ingestion::Kind::Video=>matches!(ext.as_str(),"mp4"|"mov"|"mkv"|"webm"|"avi"|"mxf"|"mpg"|"mpeg"|"mts"|"m2ts"),media_ingestion::Kind::Audio=>matches!(ext.as_str(),"wav"|"mp3"|"m4a"|"aac"|"flac"|"ogg"|"opus"|"aiff"|"aif")};
 if !allowed{return Err(err("Unsupported extension for selected media kind"))}
 let stem:String=p.file_stem().and_then(|s|s.to_str()).unwrap_or("media").chars().take(80).map(|c|if c.is_ascii_alphanumeric()||c=='-'||c=='_'{c}else{'_'}).collect();
 Ok(format!("media-{stem}.{ext}"))
}
fn directory(parent:&Path,name:&str)->Result<PathBuf>{
 let p=parent.join(name);match fs::create_dir(&p){Ok(())=>{},Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>{},Err(e)=>return Err(e.into())}
 if !fs::symlink_metadata(&p)?.file_type().is_dir()||fs::canonicalize(&p)?!=p{return Err(err("Managed directory must be a real local directory"))}Ok(p)
}
fn budget(root:&Path)->Result<u64>{
 let mut bytes=0u64;let mut n=0usize;for d in fs::read_dir(root)?{let d=d?;n+=1;if n>1024||!d.file_type()?.is_dir(){return Err(err("Managed source store has unexpected entries or exceeds count budget"))}
 for f in fs::read_dir(d.path())?{let f=f?;n+=1;if n>1024||!f.file_type()?.is_file(){return Err(err("Managed source store contains unexpected file"))}bytes=bytes.checked_add(f.metadata()?.len()).ok_or("Store size overflow")?;}}
 Ok(bytes)
}
fn stamp(j:&Path,rev:u64,digest:&str)->Result<()>{let s=commands::status(j)?;if s.revision!=rev||s.document_sha256!=digest{return Err(err("Stale Studio revision; reload"))}Ok(())}
struct Upload{file:File,path:PathBuf,_temp:Temp,id:String,name:String,kind:media_ingestion::Kind,size:u64,written:u64,image_frames:u64,rev:u64,digest:String}
#[derive(Default)]pub(crate) struct Session{active:Option<Upload>}
impl Session{
 pub fn begin(&mut self,j:&Path,rev:u64,digest:&str,id:String,name:String,kind:media_ingestion::Kind,size:u64,image_frames:u64)->Result<Value>{
  if self.active.is_some()||!id_ok(&id)||size==0||size>MAX_FILE||kind==media_ingestion::Kind::Image&&!(1..=1800).contains(&image_frames){return Err(err("Invalid upload or upload already active"))}
  stamp(j,rev,digest)?;let name=filename(&name,kind)?;let store=directory(j,"selected-media")?;if budget(&store)?.checked_add(size).is_none_or(|n|n>MAX_STORE){return Err(err("Managed source store exceeds 8 GiB budget"))}
  let temp=Temp::new(j)?;let path=temp.0.join(&name);let file=OpenOptions::new().write(true).create_new(true).open(&path)?;
  self.active=Some(Upload{_temp:temp,path,file,id,name,kind,size,written:0,image_frames,rev,digest:digest.into()});Ok(json!({"received":0,"size":size}))
 }
 pub fn chunk(&mut self,id:&str,offset:u64,data:&[u8])->Result<Value>{
  let u=self.active.as_mut().ok_or("No active upload")?;
  if id!=u.id||offset!=u.written||data.is_empty()||data.len()>1024*1024||offset.checked_add(data.len()as u64).is_none_or(|n|n>u.size){return Err(err("Unexpected upload chunk identity, offset or size"))}
  u.file.write_all(data)?;u.written+=data.len()as u64;Ok(json!({"received":u.written,"size":u.size}))
 }
 pub fn abort(&mut self,id:&str)->Result<Value>{if self.active.as_ref().is_some_and(|u|u.id!=id){return Err(err("Wrong upload identity"))}self.active=None;Ok(json!({"aborted":true}))}
 pub fn finish(&mut self,j:&Path,id:&str)->Result<Value>{
  let u=self.active.as_ref().ok_or("No active upload")?;if id!=u.id||u.written!=u.size{return Err(err("Incomplete or mismatched upload"))}stamp(j,u.rev,&u.digest)?;
  let u=self.active.take().unwrap();u.file.sync_all()?;drop(u.file);
  if fs::metadata(&u.path)?.len()!=u.size{return Err(err("Uploaded byte length mismatch"))}
  let sha=hash(&u.path)?;let store=directory(j,"selected-media")?;let folder=directory(&store,&sha)?;let target=folder.join(&u.name);
  if target.exists(){if !fs::symlink_metadata(&target)?.file_type().is_file()||hash(&target)?!=sha{return Err(err("Managed source identity collision"))}}else{fs::hard_link(&u.path,&target)?}
  let result=media_ingestion::ingest(j,&target,u.kind,u.image_frames,u.rev,u.id,&Runner::default());
  // Keep selected original even on failed qualification; never erase history or
  // another revision's dependency. The explicit store budget bounds accumulation.
  result
 }
}
pub(crate) fn deliver(j:&Path,rev:u64,digest:&str,id:&str,mut mix:sequence_audio::Mix)->Result<Value>{
 if !id_ok(id){return Err(err("Invalid delivery ID"))}stamp(j,rev,digest)?;
 if mix.expected_revision.is_some_and(|n|n!=rev)||mix.expected_document_sha256.as_deref().is_some_and(|s|s!=digest){return Err(err("Stale delivery mix"))}
 mix.expected_revision=Some(rev);mix.expected_document_sha256=Some(digest.into());
 let root=directory(j,"deliveries")?;let cache=directory(j,"delivery-cache")?;let blocks=directory(j,"delivery-blocks")?;let name=format!("revision-{rev}-{id}.mp4");let path=root.join(&name);
 let r=sequence::render_mixed(j,&path,&cache,&Runner::default(),256,&mix,&blocks,64)?;
 Ok(json!({"file":name,"directory":strpath(&root)?,"report":r}))
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn names_cannot_escape(){for n in ["../x.mp4","C:\\x.mp4","a/b.mp4","a\n.mp4","x.exe"]{assert!(filename(n,media_ingestion::Kind::Video).is_err());}assert_eq!(filename("my film.mp4",media_ingestion::Kind::Video).unwrap(),"media-my_film.mp4");assert!(!id_ok("../x"));}
}

pub(crate) fn audit_delivery(j:&Path,rev:u64,digest:&str,id:&str,sha:&str)->Result<Value>{
 if !id_ok(id)||sha.len()!=64||!sha.bytes().all(|b|b.is_ascii_hexdigit()){return Err(err("Invalid audit identity"))}
 stamp(j,rev,digest)?;let root=directory(j,"deliveries")?;let path=root.join(format!("revision-{rev}-{id}.mp4"));
 if !fs::symlink_metadata(&path)?.file_type().is_file()||fs::canonicalize(&path)?!=path{return Err(err("Managed delivery required"))}
 sequence::audit_color_delivery(j,&path,rev,digest,sha,&Runner::default())
}
