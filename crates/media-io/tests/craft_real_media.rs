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

#[test]
#[ignore="requires separate provider and real media fixture"]
fn paired_native_av(){
 let p=PathBuf::from(std::env::var_os("EDIT_CRAFT_FIXTURES").unwrap()).join("source-av.mp4");
 let idx=douno_media_io::vfr::inspect(&p).unwrap();let sha=douno_media_io::hash(&p).unwrap();
 let serial=douno_media_io::craft_channel::paired(&p,&sha,&idx,2,8,false,&||false).unwrap();
 let parallel=douno_media_io::craft_channel::paired(&p,&sha,&idx,2,8,true,&||false).unwrap();
 assert_eq!(serial.audio.start,4000);assert_eq!(serial.audio.frames,16000);assert_eq!(serial.audio.pcm,parallel.audio.pcm);
 assert_eq!(serial.video.frames.len(),8);for(a,b)in serial.video.frames.iter().zip(&parallel.video.frames){assert_eq!(a.pts,b.pts);assert_eq!(a.rgba,b.rgba);}
 assert!(douno_media_io::craft_channel::paired(&p,&sha,&idx,2,8,true,&||true).is_err());
 println!("paired A/V serial_us={} parallel_us={} samples={} frames={}",serial.elapsed_us,parallel.elapsed_us,serial.audio.frames,serial.video.frames.len());
}
