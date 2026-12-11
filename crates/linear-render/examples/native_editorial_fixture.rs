//! CPU Canvas oracle for ordered native/CPU/native GPU composition.
use douno_linear_render::{compositor::{Canvas,Image,Layer,Mask,Shape},hdr_pipeline,hdr_delivery::Settings};
fn params(l:&Layer)->[f32;14]{
 let mut m=[0.,0.,0.,1.,1.,0.,0.];
 if let Some(k)=&l.mask{m=[match k.shape{Shape::Rectangle=>1.,Shape::Ellipse=>2.},k.center[0],k.center[1],k.size[0],k.size[1],k.feather,if k.invert{1.}else{0.}];}
 [l.zoom,l.position[0],l.position[1],l.rotation_deg.to_radians(),l.opacity,2f32.powf(l.exposure_ev),if l.flip{1.}else{0.},m[0],m[1],m[2],m[3],m[4],m[5],m[6]]
}
fn raw(y:&[u16])->Vec<u8>{let mut v=Vec::new();for &c in y{let q=(f64::from(c)*65535./1023.).round()as u16;for x in [q,q,q,65535]{v.extend(x.to_le_bytes())}}v}
fn main(){
 let(w,h)=(8,6);let cfg=Settings::default();let tab=hdr_pipeline::tables(&cfg).1;
 println!("R13EDITOR1");
 for case in 0..3{
  let a:Vec<_>=(0..w*h).map(|i|(240+i*7)as u16).collect();
  let b:Vec<_>=(0..w*h).map(|i|(710-i*5)as u16).collect();
  let bottom=Layer::default();
  let top=Layer{opacity:0.65,zoom:0.8,position:[0.1,-0.08],rotation_deg:if case==0{0.}else{15.},flip:case!=0,exposure_ev:0.5,mask:Some(Mask{shape:if case==0{Shape::Rectangle}else{Shape::Ellipse},center:[0.48,0.52],size:[0.85,0.75],feather:0.35,invert:case==2}),..Default::default()};
  let mut canvas=Canvas::new(w,h).unwrap();
  let raw_a=raw(&a);let raw_b=raw(&b);
  canvas.layer(Image{raw:&raw_a,width:w,height:h,transfer:&tab},&bottom,0);
  let alpha=16384u16;let code=40000u16;let mut overlay=Vec::new();for _ in 0..w*h{for x in [code,code,code,alpha]{overlay.extend(x.to_le_bytes())}}
  canvas.layer(Image{raw:&overlay,width:w,height:h,transfer:&tab},&Layer::default(),0);
  canvas.layer(Image{raw:&raw_b,width:w,height:h,transfer:&tab},&top,0);
  for (l,ys) in [(&bottom,&a),(&top,&b)]{
   for f in params(l){print!("{f:.9} ")}for y in ys{print!("{y} ")}println!();
  }
  let a=alpha as f32/65535.;let c=tab[code as usize]*a;println!("{c:.9} {c:.9} {c:.9} {a:.9}");
  for p in canvas.linear_pixels(){print!("{} ",hdr_pipeline::pq10_word(p.rgb,&cfg))}println!();
 }
}
