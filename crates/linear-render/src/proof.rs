//! Reference preview: compose at delivery dimensions, then area-downsample linear light.
use crate::{Engine,compositor::{Style,encode_srgb}};
use douno_core::{Project,Result};
use std::{io::Write,path::Path};

/// Reusable proof session; raw and display buffers are reused across requests.
pub struct Reference<'a>{engine:Engine<'a>,pub width:u32,pub height:u32,raw:Vec<u8>,table:Vec<f32>}
impl<'a> Reference<'a>{
 pub fn new(p:&'a Project,s:&'a Style,side:u32,budget:u64,assume:bool)->Result<Self>{
  if !(2..=1280).contains(&side){return Err("invalid preview side".into())}
  let (width,height)=crate::dimensions(p,Some(side));
  let extra=width as u64*height as u64*3+65536*4;
  let engine=Engine::new_tiled(p,s,None,budget.checked_sub(extra).ok_or("proof preview exceeds budget")?,assume)?;
  Ok(Self{engine,width,height,raw:vec![],table:crate::compositor::transfer_table(douno_color::Transfer::Bt709)})
 }
 pub fn frame(&mut self,f:u64,out:&mut Vec<u8>,cancel:&dyn Fn()->bool)->Result<()> {
  self.engine.frame_bytes(f,false,&mut self.raw,cancel)?;
  let(w,h)=(self.engine.width as usize,self.engine.height as usize);let(dw,dh)=(self.width as usize,self.height as usize);
  out.resize(dw*dh*3,0);
  for y in 0..dh{if cancel(){return Err("proof cancelled".into())}let ya=y as f64*h as f64/dh as f64;let yb=(y+1)as f64*h as f64/dh as f64;let y0=ya.floor()as usize;let y1=(yb.ceil()as usize).min(h);
   for x in 0..dw{let xa=x as f64*w as f64/dw as f64;let xb=(x+1)as f64*w as f64/dw as f64;let x0=xa.floor()as usize;let x1=(xb.ceil()as usize).min(w);let mut sum=[0f64;3];for yy in y0..y1{for xx in x0..x1{let weight=(yb.min((yy+1)as f64)-ya.max(yy as f64))*(xb.min((xx+1)as f64)-xa.max(xx as f64));let j=(yy*w+xx)*6;for c in 0..3{let q=u16::from_le_bytes([self.raw[j+2*c],self.raw[j+2*c+1]])as usize;sum[c]+=self.table[q]as f64*weight;}}}let n=(yb-ya)*(xb-xa);for c in 0..3{out[(y*dw+x)*3+c]=(encode_srgb((sum[c]/n)as f32)*255.).round()as u8;}}
  }Ok(())
 }
 pub fn media_providers(&self)->Vec<&'static str>{self.engine.media_providers()}
 pub fn decoder_opens(&self)->u64{self.engine.opens}
 pub fn reset_decoders(&mut self){self.engine.reset_decoders();}
 pub fn verify_sources(&self)->Result<()>{self.engine.verify_sources()}
}
pub fn frame(p:&Project,s:&Style,f:u64,side:u32,budget:u64,assume:bool,path:&Path)->Result<serde_json::Value>{let mut e=Reference::new(p,s,side,budget,assume)?;let mut out=vec![];e.frame(f,&mut out,&||false)?;e.verify_sources()?;let (w,h)=(p.profile.width,p.profile.height);let(dw,dh)=(e.width,e.height);let mut file=std::fs::OpenOptions::new().create_new(true).write(true).open(path)?;write!(file,"P6\n{dw} {dh}\n255\n")?;file.write_all(&out)?;Ok(serde_json::json!({"frame":f,"reference":[w,h],"preview":[dw,dh],"media_providers":e.media_providers(),"color_authority":e.engine.color_receipts(),"policy":"same render before encode; linear-light area resampling; no proxy; display ICC not applied"}))}
