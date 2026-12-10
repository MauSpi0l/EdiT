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
