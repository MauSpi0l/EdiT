use std::path::PathBuf;
#[test]
#[ignore="requires native Craft executable and generated media"]
fn craft_compositor_channel(){
 let p=PathBuf::from(std::env::var_os("EDIT_CRAFT_FIXTURES").unwrap()).join("source.mp4");
 let index=douno_media_io::vfr::inspect(&p).unwrap();let sha=douno_media_io::hash(&p).unwrap();
 let preview=douno_linear_render::craft_preview::Preview::new().unwrap();
 let batch=preview.request(&p,&sha,&index,0,8,&||false).unwrap();
 for frame in batch.frames{let rgb=preview.composite(batch.width,batch.height,&frame.rgba).unwrap();assert_eq!(rgb.len(),64*48*3);assert!(rgb.iter().any(|&x|x>0));}
}

#[test]
#[ignore="requires native Craft executable and generated media"]
fn craft_audio_transport(){
 let p=PathBuf::from(std::env::var_os("EDIT_CRAFT_FIXTURES").unwrap()).join("source.flac");
 let sha=douno_media_io::hash(&p).unwrap();let mut q=douno_linear_render::audio_queue::AudioQueue::new(2048);
 let plan=q.plan(7,1234,3282,2048).unwrap();
 let frames=douno_linear_render::craft_preview::prepare_audio(&p,&sha,plan,&||false).unwrap();
 assert!(!q.commit_frames(plan,8,1234,&frames));
 assert!(q.commit_frames(plan,7,1234,&frames));assert_eq!(q.len(),2048);
 assert!(frames.iter().all(|f|f[0]==f[1]));assert!(frames.iter().any(|f|f[0].abs()>0.01));
}

#[test]
#[ignore="requires provider and aligned source"]
fn consolidated_source_preview(){
 let p=PathBuf::from(std::env::var_os("EDIT_CRAFT_FIXTURES").unwrap()).join("source-av.mp4");
 let index=douno_media_io::vfr::inspect(&p).unwrap();let sha=douno_media_io::hash(&p).unwrap();
 let preview=douno_linear_render::craft_preview::Preview::new().unwrap();
 let a=preview.paired(&p,&sha,&index,2,8,false,&||false).unwrap();let b=preview.paired(&p,&sha,&index,2,8,true,&||false).unwrap();
 assert_eq!((a.width,a.height,a.rgb.len(),a.stereo.len(),a.audio_start),(64,48,8,16000,4000));
 assert_eq!(a.rgb,b.rgb);assert_eq!(a.pts,b.pts);assert_eq!(a.stereo,b.stereo);
 assert!(a.rgb.iter().all(|f|f.len()==64*48*3));assert!(a.stereo.iter().any(|x|x[0].abs()>0.01));
 let mut queue=douno_linear_render::audio_queue::AudioQueue::new(16000);let plan=queue.plan(11,a.audio_start,a.audio_start+16000,16000).unwrap();
 assert!(!queue.commit_frames(plan,12,a.audio_start,&a.stereo));assert!(queue.commit_frames(plan,11,a.audio_start,&a.stereo));
}

#[test]
#[ignore="requires provider and generated video"]
fn persistent_preview_matches_reference(){
 use douno_linear_render::craft_preview::{Preview,PersistentPreview};
 let path=PathBuf::from(std::env::var_os("EDIT_CRAFT_FIXTURES").unwrap()).join("source.mp4");
 let sha=douno_media_io::hash(&path).unwrap();let index=douno_media_io::vfr::inspect(&path).unwrap();
 let legacy=Preview::new().unwrap();let mut persistent=PersistentPreview::open(&path,&sha,&||false).unwrap();
 let mut last_packets=0;
 for (n,(start,count)) in [(0,4),(4,4),(5,2),(8,4),(0,2),(2,2)].into_iter().enumerate(){
  let reference=legacy.request(&path,&sha,&index,start,count,&||false).unwrap();
  let expected=reference.frames.iter().map(|f|legacy.composite(reference.width,reference.height,&f.rgba).unwrap()).collect::<Vec<_>>();
  let actual=persistent.frames(start,count,&||false).unwrap();
  assert_eq!(actual.rgb,expected);assert_eq!(actual.pts,reference.frames.iter().map(|f|f.pts).collect::<Vec<_>>());
  assert_eq!(actual.request_id,(n+1)as u64);
  assert_eq!(actual.decoder_opens,if n<4{1}else{2});
  if n==2{assert_eq!(actual.packets_decoded,last_packets,"cache hit must not decode another packet");}
  last_packets=actual.packets_decoded;
 }
 assert!(persistent.frames(4,1,&||true).is_err());assert!(persistent.frames(4,1,&||false).is_err());
}

#[test]
#[ignore="requires provider and generated video"]
fn mapped_preview_matches_pipe_and_rejects_stale(){
 use douno_linear_render::craft_preview::PersistentPreview;
 let path=PathBuf::from(std::env::var_os("EDIT_CRAFT_FIXTURES").unwrap()).join("source.mp4");
 let sha=douno_media_io::hash(&path).unwrap();
 let mut pipe=PersistentPreview::open(&path,&sha,&||false).unwrap();
 let mut mapped=PersistentPreview::open_shared(&path,&sha,&||false).unwrap();
 for(start,count)in [(0,4),(4,4),(5,2),(8,4),(0,2),(2,2)]{
  let a=pipe.frames(start,count,&||false).unwrap();let b=mapped.frames(start,count,&||false).unwrap();
  assert_eq!(a.rgb,b.rgb);assert_eq!(a.pts,b.pts);assert_eq!(a.decoder_opens,b.decoder_opens);assert_eq!(a.packets_decoded,b.packets_decoded);
  assert_eq!(a.pipe_payload_bytes,b.mapped_payload_bytes);assert!(a.pipe_payload_bytes>0);assert_eq!(b.pipe_payload_bytes,0);
  assert_eq!(a.mapped_payload_bytes,0);
 }
 assert!(mapped.frames(4,1,&||true).is_err());assert!(mapped.frames(4,1,&||false).is_err());
}

#[test]
#[ignore="requires provider and generated video"]
fn mapped_lease_rejects_source_mutation(){
 use std::{fs,io::Write};
 let original=PathBuf::from(std::env::var_os("EDIT_CRAFT_FIXTURES").unwrap()).join("source.mp4");
 let path=original.with_file_name(format!("mutating-{}.mp4",std::process::id()));
 fs::copy(&original,&path).unwrap();
 struct Cleanup(PathBuf);impl Drop for Cleanup{fn drop(&mut self){let _=fs::remove_file(&self.0);}}
 let _guard=Cleanup(path.clone());
 let sha=douno_media_io::hash(&path).unwrap();
 let mut session=douno_media_io::craft_session::Session::open_shared(&path,&sha,&||false).unwrap();
 let failed=session.with_batch(0,1,&||false,|view,stats|{
  assert_eq!(view.frames().count(),1);assert_eq!(stats.pipe_payload_bytes,0);
  // Source identity changes after decoding, before publication.
  let mut f=fs::OpenOptions::new().append(true).open(&path)?;f.write_all(b"changed")?;f.sync_all()?;Ok(42u32)
 });
 assert!(failed.is_err());assert!(session.batch(1,1,&||false).is_err());
}
