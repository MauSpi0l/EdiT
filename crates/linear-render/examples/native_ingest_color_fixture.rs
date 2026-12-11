//! Deterministic independent CPU oracle for the Windows HLSL fixture.
use douno_color::{authority::*,craft_full::{ColorPipeline,ColorSpace,WorkingSpace},filmcraft_signal as yuv};
fn main(){
 println!("R12COLOR2");
 for (bits,mode) in [(8u8,0u32),(10,0),(10,1),(10,2)]{
  for full in [false,true]{
   let k=1u32<<(bits-8);let max=(1u32<<bits)-1;let mid=128*k;
   let (lo,hi)=if full{(0,max)}else{(16*k,235*k)};
   let matrix=if mode==0{Matrix::Bt709}else{Matrix::Bt2020Ncl};
   let range=if full{Range::Full}else{Range::Limited};
   let intent=match mode{0=>Intent::Legacy709Scene,1=>Intent::Managed(ColorSpace::Rec2100Pq),_=>Intent::Managed(ColorSpace::Rec2100Hlg)};
   let pipe=if mode==0{ColorPipeline::REC709}else{ColorPipeline{working:WorkingSpace::Rec2100Pq,auto_tone_map:false,..ColorPipeline::REC709}};
   let target=if mode==0{ColorSpace::Rec709}else{ColorSpace::Rec2100Pq};
   let s=Signal{matrix:Matrix::Rgb,range:Range::Full,layout:Layout::Rgb,bits,alpha:Alpha::Opaque,intent,chroma:None,peak_nits:None,route:Route::NativeHighDepth};
   let authority=Sandwich::prepare(s,pipe,target,203.).unwrap();
   // Explicit clamp matches the existing RGBA64 raster boundary; this fixture
   // checks code/transfer/gamut, not spatial chroma reconstruction.
   let oracle=|y,u,v|{
    let e=yuv::decode_codes(y,u,v,bits.into(),if range==Range::Full{yuv::Range::Full}else{yuv::Range::Limited},if matrix==Matrix::Bt709{yuv::Matrix::Bt709}else{yuv::Matrix::Bt2020Ncl}).unwrap().map(|x|x.clamp(0.,1.));
    let rgb=authority.rgb(e,1.).unwrap().rgb;
    if mode==0{douno_linear_render::hdr_pipeline::graphic(rgb,203.)}else{rgb}
   };
   for (a,z,u,v) in [(lo,hi,mid,mid),(lo+1,hi-1,mid,mid),((lo+hi)/2,(lo+hi)/2+1,mid+10*k,mid-20*k),(lo,hi,mid-48*k,mid+48*k)]{
    let x=oracle(a,u,v);let q=oracle(z,u,v);
    let cfg=douno_linear_render::hdr_delivery::Settings::default();
    let px=douno_linear_render::hdr_pipeline::pq10_word(x,&cfg);let pz=douno_linear_render::hdr_pipeline::pq10_word(q,&cfg);
    println!("{bits} {mode} {} {a} {z} {u} {v} {:.9} {:.9} {:.9} {:.9} {:.9} {:.9} {px} {pz}",u8::from(full),x[0],x[1],x[2],q[0],q[1],q[2]);
   }
  }
 }
}
