//! CPU Canvas oracle for ordered native/CPU/native GPU composition.
use douno_linear_render::{compositor::{Canvas,Image,Layer,Mask,Shape},hdr_pipeline,hdr_delivery::Settings};
fn params(l:&Layer)->[f32;14]{
 let mut m=[0.,0.,0.,1.,1.,0.,0.];
 if let Some(k)=&l.mask{m=[match k.shape{Shape::Rectangle=>1.,Shape::Ellipse=>2.},k.center[0],k.center[1],k.size[0],k.size[1],k.feather,if k.invert{1.}else{0.}];}
 [l.zoom,l.position[0],l.position[1],l.rotation_deg.to_radians(),l.opacity,2f32.powf(l.exposure_ev),if l.flip{1.}else{0.},m[0],m[1],m[2],m[3],m[4],m[5],m[6]]
}
fn raw(y:&[u16],uv:&[[u16;2]],w:usize,h:usize,left:bool)->Vec<u8>{
 let mut out=Vec::new();
 for (i,&l) in y.iter().enumerate(){
  let cx=((i%w)as f64-if left{0.}else{0.5})/2.;let cy=((i/w)as f64-0.5)/2.;
  let cx=cx.clamp(0.,(w/2-1)as f64);let cy=cy.clamp(0.,(h/2-1)as f64);
  let x=cx.floor()as usize;let z=cy.floor()as usize;let xx=(x+1).min(w/2-1);let zz=(z+1).min(h/2-1);
  let (a,b)=(cx-x as f64,cy-z as f64);
  let chroma=|c:usize|{let at=|x:usize,z:usize|uv[z*(w/2)+x][c]as f64;((1.-a)*at(x,z)+a*at(xx,z))*(1.-b)+((1.-a)*at(x,zz)+a*at(xx,zz))*b};
  let yy=l as f64/1023.;let cb=(chroma(0)-512.)/1023.;let cr=(chroma(1)-512.)/1023.;
  let r=yy+2.*(1.-0.2627)*cr;let b=yy+2.*(1.-0.0593)*cb;let g=(yy-0.2627*r-0.0593*b)/0.678;
  for q in [r,g,b].map(|q|(q.clamp(0.,1.)*65535.).round()as u16).into_iter().chain([65535]){out.extend(q.to_le_bytes())}
 }out
}
fn main(){
 let(w,h)=(8,6);let cfg=Settings::default();let tab=hdr_pipeline::tables(&cfg).1;
 println!("R13EDITOR2");
 for case in 0..3{
  let a:Vec<_>=(0..w*h).map(|i|(240+i*7)as u16).collect();
  let b:Vec<_>=(0..w*h).map(|i|(710-i*5)as u16).collect();
  let bottom=Layer::default();
  let top=Layer{opacity:0.65,zoom:0.8,position:[0.1,-0.08],rotation_deg:if case==0{0.}else{15.},flip:case!=0,exposure_ev:0.5,mask:Some(Mask{shape:if case==0{Shape::Rectangle}else{Shape::Ellipse},center:[0.48,0.52],size:[0.85,0.75],feather:0.35,invert:case==2}),..Default::default()};
  let mut canvas=Canvas::new(w,h).unwrap();
  let uv_a:Vec<_>=(0..w*h/4).map(|i|[480+i as u16*5,550-i as u16*4]).collect();
  let uv_b:Vec<_>=(0..w*h/4).map(|i|[570-i as u16*6,455+i as u16*7]).collect();
  let raw_a=raw(&a,&uv_a,w,h,true);let raw_b=raw(&b,&uv_b,w,h,false);
  canvas.layer(Image{raw:&raw_a,width:w,height:h,transfer:&tab},&bottom,0);
  let alpha=16384u16;let code=40000u16;let mut overlay=Vec::new();for _ in 0..w*h{for x in [code,code,code,alpha]{overlay.extend(x.to_le_bytes())}}
  canvas.layer(Image{raw:&overlay,width:w,height:h,transfer:&tab},&Layer::default(),0);
  canvas.layer(Image{raw:&raw_b,width:w,height:h,transfer:&tab},&top,0);
  for (l,ys,uv,mode) in [(&bottom,&a,&uv_a,2),(&top,&b,&uv_b,1)]{
   print!("{mode} ");for f in params(l){print!("{f:.9} ")}for y in ys{print!("{y} ")}for pair in uv{print!("{} {} ",pair[0],pair[1])}println!();
  }
  let a=alpha as f32/65535.;let c=tab[code as usize]*a;println!("{c:.9} {c:.9} {c:.9} {a:.9}");
  for p in canvas.linear_pixels(){print!("{} ",hdr_pipeline::pq10_word(p.rgb,&cfg))}println!();
 }
}
