use std::path::PathBuf;
#[test]
#[ignore="requires separately built Craft provider and generated fixtures"]
fn craft_real_media(){
 let p=PathBuf::from(std::env::var_os("EDIT_CRAFT_FIXTURES").expect("fixtures"));
 let pcm=douno_media_io::audio_with(&p.join("source.flac"),true).unwrap();
 assert_eq!(pcm.len(),48000);assert!(pcm.iter().any(|x|x.abs()>0.01));
 let (w,h,rgba)=douno_media_io::craft_provider::preview_rgba8(&p.join("source.mp4"),3).unwrap();
 assert_eq!((w,h,rgba.len()),(64,48,64*48*4));
}
