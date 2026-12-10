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
