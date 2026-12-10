use std::path::PathBuf;
#[test]
#[ignore="requires separately built Craft provider and generated fixtures"]
fn craft_real_media(){
 let p=PathBuf::from(std::env::var_os("EDIT_CRAFT_FIXTURES").expect("fixtures"));
 let pcm=douno_media_io::audio_with(&p.join("source.flac"),true).unwrap();
 assert_eq!(pcm.len(),48000);assert!(pcm.iter().any(|x|x.abs()>0.01));
 let (w,h,rgba)=douno_media_io::craft_provider::preview_rgba8(&p.join("source.mp4"),3).unwrap();
 assert_eq!((w,h,rgba.len()),(64,48,64*48*4));
 let video=p.join("source.mp4");let index=douno_media_io::vfr::inspect(&video).unwrap();let hash=douno_media_io::hash(&video).unwrap();
 let batch=douno_media_io::craft_channel::video(&video,&hash,&index,0,8,&||false).unwrap();assert_eq!(batch.frames.len(),8);assert_eq!(batch.frames[3].rgba,rgba);
 let audio=p.join("source.flac");let h=douno_media_io::hash(&audio).unwrap();let window=douno_media_io::craft_channel::audio(&audio,&h,1234,2048,&||false).unwrap();assert_eq!(window.pcm,&pcm[1234..3282]);
 assert!(douno_media_io::craft_channel::video(&video,&hash,&index,0,1,&||true).is_err());
}
