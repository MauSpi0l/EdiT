//! Native storage adapters for decoded NV12/P010 surfaces, not a GPU decoder.
//! Explicit row pitch and bit packing; no RGB conversion or tone mapping.
use douno_core::Result;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub enum Format{Nv12,P010}
#[derive(Debug)]pub struct Planes{pub y:Vec<u16>,pub u:Vec<u16>,pub v:Vec<u16>,pub bits:u8}
pub fn unpack(format:Format,width:usize,height:usize,y:&[u8],yp:usize,uv:&[u8],uvp:usize)->Result<Planes>{
 if width==0||height==0||width>8192||height>8192||!width.is_multiple_of(2)||!height.is_multiple_of(2){return Err("Unsupported 420 surface geometry".into());}
 let b=if format==Format::Nv12{1}else{2};let row=width*b;
 if yp<row||uvp<row||yp.checked_mul(height).is_none_or(|n|n>y.len())||uvp.checked_mul(height/2).is_none_or(|n|n>uv.len()){return Err("Invalid surface pitch or extent".into());}
 let sample=|x:&[u8],p:usize|->Result<u16>{if b==1{Ok(u16::from(x[p]))}else{let v=u16::from_le_bytes([x[p],x[p+1]]);if v&63!=0{return Err("P010 padding bits not zero".into());}Ok(v>>6)}};
 let n=width*height;let mut out=Planes{y:Vec::with_capacity(n),u:Vec::with_capacity(n/4),v:Vec::with_capacity(n/4),bits:if b==1{8}else{10}};
 for j in 0..height{for i in 0..width{out.y.push(sample(y,j*yp+i*b)?);}}
 for j in 0..height/2{for i in 0..width/2{out.u.push(sample(uv,j*uvp+i*2*b)?);out.v.push(sample(uv,j*uvp+(i*2+1)*b)?);}}
 Ok(out)
}
#[test]fn surface_packing(){
 let p=unpack(Format::Nv12,2,2,&[16,235,0,0,20,30,0,0],4,&[128,129,0,0],4).unwrap();
 assert_eq!(p.y,[16,235,20,30]);assert_eq!(p.u,[128]);assert_eq!(p.v,[129]);
 let y=[0,16,0,235,0,0,0,255];let uv=[0,128,64,128];
 let p=unpack(Format::P010,2,2,&y,4,&uv,4).unwrap();assert_eq!(p.y,[64,940,0,1020]);assert_eq!(p.u,[512]);assert_eq!(p.v,[513]);
 assert!(unpack(Format::P010,2,2,&[1;8],4,&uv,4).is_err());
}
