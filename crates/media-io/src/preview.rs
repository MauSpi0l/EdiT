//! Preview-only media. Project originals and final export remain untouched.
use douno_core::{Asset,Result,SR};
use std::{collections::{HashMap,VecDeque},fs,io::Write,path::{Path,PathBuf},sync::Arc,time::SystemTime};
use serde_json::{json,Value};
const PROXY_VERSION:u32=1;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Spec {pub width:u32,pub height:u32,pub fps:u32}
impl Spec {
 pub fn validate(self)->Result<()> {if self.width<2||self.height<2||self.width>1280||self.height>1280||!self.width.is_multiple_of(2)||!self.height.is_multiple_of(2)||![24,30,60].contains(&self.fps){return Err("invalid preview profile".into())}Ok(())}
 pub fn bytes(self)->usize{self.width as usize*self.height as usize*3}
}
fn valid_hash(s:&str)->bool{s.len()==64&&s.bytes().all(|b|b.is_ascii_hexdigit())}
fn key(a:&Asset,s:Spec)->Result<String>{s.validate()?;if !valid_hash(&a.id){return Err("invalid source hash".into())}Ok(format!("p{PROXY_VERSION}-{}-{}x{}-{}",a.id,s.width,s.height,s.fps))}
fn filter(s:Spec)->String{format!("scale={}:{}:force_original_aspect_ratio=decrease:force_divisible_by=2,pad={}:{}:(ow-iw)/2:(oh-ih)/2,setsar=1",s.width,s.height,s.width,s.height)}
fn check_source(a:&Asset)->Result<()> {if super::hash(&a.path)?!=a.id{return Err(format!("source changed: {}",a.path.display()).into())}Ok(())}
fn stamp(p:&Path)->Result<(u64,SystemTime)>{let m=fs::metadata(p)?;Ok((m.len(),m.modified()?))}
struct DirGuard(PathBuf);impl Drop for DirGuard{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
fn cache_bytes(root:&Path)->Result<u64>{let mut total=0u64;for e in fs::read_dir(root)?{let e=e?;if e.file_type()?.is_dir()&&e.file_name().to_string_lossy().starts_with("p1-"){for f in fs::read_dir(e.path())?{let f=f?;if f.file_type()?.is_file(){total=total.checked_add(f.metadata()?.len()).ok_or("cache size overflow")?;}}}}Ok(total)}
fn proxy_path(root:&Path,a:&Asset,s:Spec)->Result<PathBuf>{Ok(root.join(key(a,s)?).join("video.y4m"))}
fn load_proxy(root:&Path,a:&Asset,s:Spec)->Result<Option<PathBuf>>{
 let path=proxy_path(root,a,s)?;if !path.parent().ok_or("missing proxy parent")?.exists(){return Ok(None)}
 let v:Value=serde_json::from_slice(&fs::read(path.with_file_name("manifest.json"))?)?;
 if v["source"].as_str()!=Some(a.id.as_str())||v["version"].as_u64()!=Some(PROXY_VERSION as u64)||v["width"].as_u64()!=Some(s.width as u64)||v["height"].as_u64()!=Some(s.height as u64)||v["fps"].as_u64()!=Some(s.fps as u64)||v["duration_samples"].as_u64()!=Some(a.map.duration)||v["bytes"].as_u64()!=Some(fs::metadata(&path)?.len()) {return Err("invalid proxy manifest; remove this cache entry and regenerate".into())}
 let h=super::hash(&path)?;if v["hash"].as_str()!=Some(h.as_str()){return Err("proxy checksum mismatch".into())}Ok(Some(path))
}
/// Proxy nativo Y4M→Y4M: remuestreo temporal por `frame_at`,
/// escala vecino-más-cercano con letterbox (negro limitado Y=16,
/// croma 128). Preview-only: no es la ruta de color del export;
/// la paridad que importa aquí es geometría/fps/duración, que
/// `build_proxy` verifica igual que en la ruta FFmpeg.
fn build_proxy_nativo(a:&Asset,s:Spec,out:&Path)->Result<()>{
 let mut v=super::native::Y4m::open(&a.path)?;
 let (w,h)=(s.width as usize,s.height as usize);
 let frames=((a.map.duration as u128*s.fps as u128).div_ceil(SR as u128)).max(1) as u64;
 let (fw,fh)=if v.width*h>v.height*w{(w,(v.height*w/v.width).max(1)&!1)}else{((v.width*h/v.height).max(1)&!1,h)};
 let mut f=std::io::BufWriter::new(fs::File::create(out)?);
 write!(f,"YUV4MPEG2 W{w} H{h} F{}:1 Ip A1:1 C420jpeg\n",s.fps)?;
 let mut src=Vec::new();
 for i in 0..frames{
  let sample=(i as u128*SR as u128/s.fps as u128)as u64;
  v.frame_at(sample.min(v.duration().saturating_sub(1)),&mut src)?;
  let mut y=vec![16u8;w*h];let mut u=vec![128u8;w*h/4];let mut vv=vec![128u8;w*h/4];
  let p=v.width*v.height;
  for row in 0..fh{let sy=row*v.height/fh;for col in 0..fw{let sx=col*v.width/fw;
   y[(row+(h-fh)/2)*w+col+(w-fw)/2]=src[sy*v.width+sx];}}
  for row in 0..fh/2{let sy=row*(v.height/2)/(fh/2).max(1);for col in 0..fw/2{let sx=col*(v.width/2)/(fw/2).max(1);
   let d=(row+(h-fh)/4)*(w/2)+col+(w-fw)/4;
   u[d]=src[p+sy*(v.width/2)+sx];vv[d]=src[p+p/4+sy*(v.width/2)+sx];}}
  f.write_all(b"FRAME\n")?;f.write_all(&y)?;f.write_all(&u)?;f.write_all(&vv)?;
 }
 f.flush()?;Ok(())
}
/// Proxy de foto (PNG/JPEG decodificada en casa): el mismo cuadro
/// repetido a la duración del asset, letterbox con negro limitado.
/// Conversión RGB rango completo -> YUV420 limitado BT.601.
fn build_proxy_foto(a:&Asset,s:Spec,out:&Path)->Result<()>{
 let foto=super::motor::foto_nativa(&a.path).ok_or("proxy de foto sin foto")??;
 let (w,h)=(s.width as usize,s.height as usize);
 let (sw,sh)=(foto.ancho as usize,foto.alto as usize);
 let frames=((a.map.duration as u128*s.fps as u128).div_ceil(SR as u128)).max(1) as u64;
 let (fw,fh)=if sw*h>sh*w{(w,(sh*w/sw).max(2)&!1)}else{((sw*h/sh).max(2)&!1,h)};
 let mut y=vec![16u8;w*h];let mut u=vec![128u8;w*h/4];let mut v=vec![128u8;w*h/4];
 for row in 0..fh{for col in 0..fw{
  let i=((row*sh/fh)*sw+col*sw/fw)*3;
  let (r,g,b)=(i32::from(foto.rgb[i]),i32::from(foto.rgb[i+1]),i32::from(foto.rgb[i+2]));
  y[(row+(h-fh)/2)*w+col+(w-fw)/2]=((66*r+129*g+25*b+128>>8)+16).clamp(16,235) as u8;
 }}
 for row in 0..fh/2{for col in 0..fw/2{
  let i=(((2*row+1)*sh/fh)*sw+(2*col+1)*sw/fw)*3;
  let (r,g,b)=(i32::from(foto.rgb[i]),i32::from(foto.rgb[i+1]),i32::from(foto.rgb[i+2]));
  let d=(row+(h-fh)/4)*(w/2)+col+(w-fw)/4;
  u[d]=((-38*r-74*g+112*b+128>>8)+128).clamp(16,240) as u8;
  v[d]=((112*r-94*g-18*b+128>>8)+128).clamp(16,240) as u8;
 }}
 let mut f=std::io::BufWriter::new(fs::File::create(out)?);
 write!(f,"YUV4MPEG2 W{w} H{h} F{}:1 Ip A1:1 C420jpeg\n",s.fps)?;
 for _ in 0..frames{f.write_all(b"FRAME\n")?;f.write_all(&y)?;f.write_all(&u)?;f.write_all(&v)?;}
 f.flush()?;Ok(())
}
/// Generate an indexed, uncompressed, low-resolution proxy. Motor
/// nuestro por defecto: Y4M en perfil se proxea nativo sin FFmpeg;
/// otro material es excepción declarada del contrato
/// (`motor::Operacion::ProxyPreview`) y lo decodifica FFmpeg.
/// A global writer directory prevents competing writers from exceeding the budget.
pub fn build_proxy(root:&Path,a:&Asset,s:Spec,budget:u64)->Result<PathBuf>{
 s.validate()?;if a.map.duration==0||a.map.duration>=SR*1800{return Err("unsupported proxy source duration".into())}check_source(a)?;fs::create_dir_all(root)?;
 let lock=root.join("writer.lock");fs::create_dir(&lock).map_err(|e|format!("proxy cache locked ({e}); remove stale writer.lock only after verifying no active writer"))?;let _guard=DirGuard(lock);
 if let Some(p)=load_proxy(root,a,s)?{return Ok(p)}
 let frames=(a.map.duration as u128 * s.fps as u128).div_ceil(SR as u128)+2;
 let estimate=frames*(s.width as u128*s.height as u128*3/2+6)+65536;
 let used=cache_bytes(root)?;if estimate+used as u128>budget as u128{return Err("proxy would exceed cache budget; increase --disk-mib or remove unused cache entries".into())}
 let stage=root.join("writer.lock").join("staging");fs::create_dir(&stage)?;let out=stage.join("video.y4m");
 let decision=super::motor::decidir(super::motor::Operacion::ProxyPreview,&a.path,super::motor::Solicitud::Auto)?;
 if decision.motor==super::motor::Motor::Nativo{if super::native::is_y4m(&a.path){build_proxy_nativo(a,s,&out)?;}else if super::motor::foto_nativa(&a.path).is_some(){build_proxy_foto(a,s,&out)?;}else{super::camara::proxy_y4m(&a.path,s.width as usize,s.height as usize,s.fps,a.map.duration,&out)?;}}else{
 let vf=format!("fps={},{},format=yuv420p,setparams=chroma_location=center:range=limited",s.fps,filter(s).replace(":force_original_aspect_ratio",":out_range=tv:out_h_chr_pos=128:out_v_chr_pos=128:force_original_aspect_ratio"));
 super::checked(super::ffmpeg().args(["-v","error","-nostdin","-n","-i"]).arg(&a.path).args(["-map","0:v:0","-an","-sn","-dn","-vf",&vf,"-threads","1","-chroma_sample_location","center","-f","yuv4mpegpipe"]).arg(&out))?;
 }
 let reader=super::native::Y4m::open(&out)?;
 if reader.width!=s.width as usize||reader.height!=s.height as usize||reader.fps_num!=s.fps as u64||reader.fps_den!=1||reader.duration().abs_diff(a.map.duration)>SR*2/s.fps as u64{return Err("proxy time/profile mismatch".into())}drop(reader);
 check_source(a)?;let bytes=fs::metadata(&out)?.len();let h=super::hash(&out)?;
 let manifest=serde_json::to_vec_pretty(&json!({"version":PROXY_VERSION,"source":a.id,"width":s.width,"height":s.height,"fps":s.fps,"duration_samples":a.map.duration,"bytes":bytes,"hash":h}))?;
 if used as u128+bytes as u128+manifest.len() as u128>budget as u128{return Err("proxy exceeds disk budget".into())}
 fs::OpenOptions::new().write(true).open(&out)?.sync_all()?;let mut f=fs::File::create(stage.join("manifest.json"))?;f.write_all(&manifest)?;f.sync_all()?;drop(f);
 let dest=root.join(key(a,s)?);fs::rename(&stage,&dest)?;Ok(dest.join("video.y4m"))
}
#[derive(Default,Debug,Clone,Copy)]pub struct Stats{pub hits:u64,pub misses:u64,pub evictions:u64,pub bytes:usize}
struct Cache {max:usize,items:HashMap<(String,u64),Arc<Vec<u8>>>,order:VecDeque<(String,u64)>,stats:Stats}
impl Cache{
 fn new(max:usize)->Self{Self{max,items:HashMap::new(),order:VecDeque::new(),stats:Stats::default()}}
 fn get(&mut self,k:&(String,u64))->Option<Arc<Vec<u8>>>{if let Some(v)=self.items.get(k).cloned(){self.stats.hits+=1;self.order.retain(|x|x!=k);self.order.push_back(k.clone());Some(v)}else{self.stats.misses+=1;None}}
 fn put(&mut self,k:(String,u64),v:Arc<Vec<u8>>){if v.len()>self.max{return}if let Some(old)=self.items.remove(&k){self.stats.bytes-=old.len();self.order.retain(|x|x!=&k);}while self.stats.bytes>self.max-v.len(){if let Some(old)=self.order.pop_front(){if let Some(v)=self.items.remove(&old){self.stats.bytes-=v.len();self.stats.evictions+=1;}}else{break}}self.stats.bytes+=v.len();self.order.push_back(k.clone());self.items.insert(k,v);}
}
struct Source { original:PathBuf,original_stamp:(u64,SystemTime), media:PathBuf, media_stamp:(u64,SystemTime), is_proxy:bool }
pub struct Preview {spec:Spec,root:Option<PathBuf>,cache:Cache,sources:HashMap<String,Source>,reader:Option<(String,super::native::Y4m)>}
impl Preview{
 pub fn new(spec:Spec,root:Option<PathBuf>,memory:usize)->Result<Self>{spec.validate()?;Ok(Self{spec,root,cache:Cache::new(memory),sources:HashMap::new(),reader:None})}
 pub fn stats(&self)->Stats{self.cache.stats}
 pub fn frame(&mut self,a:&Asset,sample:u64)->Result<Arc<Vec<u8>>>{
  if sample>=a.map.duration{return Err("preview time outside source".into())}
  if !self.sources.contains_key(&a.id){let before=stamp(&a.path)?;check_source(a)?;let proxy=match &self.root{Some(r)=>load_proxy(r,a,self.spec)?,None=>None};let is_proxy=proxy.is_some();let media=proxy.unwrap_or_else(||a.path.clone());let media_stamp=stamp(&media)?;if before!=stamp(&a.path)?{return Err("source changed during open".into())}self.sources.insert(a.id.clone(),Source{original:a.path.clone(),original_stamp:before,media,media_stamp,is_proxy});}
  let source=self.sources.get(&a.id).ok_or("source unavailable")?;
  if source.original!=a.path||stamp(&source.original)?!=source.original_stamp||stamp(&source.media)?!=source.media_stamp{return Err("media changed during preview; reopen session".into())}
  let k=(a.id.clone(),sample);if let Some(frame)=self.cache.get(&k){return Ok(frame)}
  let rgb=if super::native::is_y4m(&source.media){
   if self.reader.as_ref().map(|(id,_)|id)!=Some(&a.id){self.reader=Some((a.id.clone(),super::native::Y4m::open(&source.media)?));}
   let (_,r)=self.reader.as_mut().ok_or("missing reader")?;let mut yuv=Vec::new();let t=if source.is_proxy{sample.min(r.duration().saturating_sub(1))}else{sample};r.frame_at(t,&mut yuv)?;rgb_fit(&yuv,r.width,r.height,self.spec)
  }else{
   let secs=format!("{:.9}",sample as f64/SR as f64);let vf=format!("{},format=rgb24",filter(self.spec));
   let o=super::checked(super::ffmpeg().args(["-v","error","-nostdin","-ss",&secs,"-i"]).arg(&source.media).args(["-map","0:v:0","-an","-frames:v","1","-vf",&vf,"-threads","1","-f","rawvideo","pipe:1"]))?;
   if o.stdout.len()!=self.spec.bytes(){return Err("no complete preview frame at requested time".into())}o.stdout
  };
  let v=Arc::new(rgb);self.cache.put(k,v.clone());Ok(v)
 }
}
// Limited-range BT.601 approximation for the reference preview, not color-managed output.
fn rgb_fit(src:&[u8],sw:usize,sh:usize,s:Spec)->Vec<u8>{let(w,h)=(s.width as usize,s.height as usize);let(fw,fh)=if sw*h>sh*w{(w,(sh*w/sw).max(1))}else{((sw*h/sh).max(1),h)};let mut out=vec![0;s.bytes()];let p=sw*sh;
 for y in 0..fh{let sy=y*sh/fh;for x in 0..fw{let sx=x*sw/fw;let c=(src[sy*sw+sx] as i32-16).max(0);let u=src[p+sy/2*(sw/2)+sx/2] as i32-128;let v=src[p+p/4+sy/2*(sw/2)+sx/2] as i32-128;let i=((y+(h-fh)/2)*w+x+(w-fw)/2)*3;out[i]=((298*c+409*v+128)>>8).clamp(0,255) as u8;out[i+1]=((298*c-100*u-208*v+128)>>8).clamp(0,255) as u8;out[i+2]=((298*c+516*u+128)>>8).clamp(0,255) as u8;}}out}
#[cfg(test)]mod tests{use super::*;#[test]fn lru(){let mut c=Cache::new(4);let a=("a".into(),0);let b=("b".into(),0);let d=("d".into(),0);c.put(a.clone(),Arc::new(vec![1;2]));c.put(b.clone(),Arc::new(vec![2;2]));assert!(c.get(&a).is_some());c.put(d,Arc::new(vec![3;2]));assert!(c.get(&b).is_none());assert_eq!(c.stats.bytes,4);assert_eq!(c.stats.evictions,1);}#[test]fn reference_black_white(){let s=Spec{width:2,height:2,fps:30};assert_eq!(rgb_fit(&[16,235,16,235,128,128],2,2,s),vec![0,0,0,255,255,255,0,0,0,255,255,255]);}}
#[cfg(test)]mod integration_tests{
 use super::*;use douno_core::{ClipMap,SCHEMA};
 #[test]fn native_preview_reuses_frame(){
  let path=std::env::temp_dir().join(format!("preview-{}-{}.y4m",std::process::id(),SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
  let mut bytes=b"YUV4MPEG2 W2 H2 F30:1 Ip A1:1 C420jpeg\nFRAME\n".to_vec();bytes.extend([16,16,16,16,128,128]);bytes.extend(b"FRAME\n");bytes.extend([235,235,235,235,128,128]);fs::write(&path,bytes).unwrap();let hash=super::super::hash(&path).unwrap();
  let a=Asset{id:hash.clone(),path:path.clone(),map:ClipMap{schema:SCHEMA,hash,analyzer:"test".into(),duration:3200,motion:vec![],scene_candidates:vec![],voice_candidates:vec![],has_audio:false}};
  // Proxy nativo sin FFmpeg: Y4M en perfil no invoca el proveedor.
  let root=std::env::temp_dir().join(format!("preview-proxy-{}-{}",std::process::id(),SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
  let proxy=build_proxy(&root,&a,Spec{width:2,height:2,fps:30},1<<20).unwrap();
  let r=super::super::native::Y4m::open(&proxy).unwrap();
  assert_eq!((r.width,r.height,r.frame_count()),(2,2,2));
  drop(r);fs::remove_dir_all(&root).unwrap();
  let mut p=Preview::new(Spec{width:2,height:2,fps:30},None,24).unwrap();let x=p.frame(&a,0).unwrap();let y=p.frame(&a,1600).unwrap();let z=p.frame(&a,0).unwrap();assert!(x.iter().all(|&v|v==0));assert!(y.iter().all(|&v|v==255));assert!(Arc::ptr_eq(&x,&z));assert_eq!(p.stats().hits,1);assert_eq!(p.stats().misses,2);drop(p);fs::remove_file(path).unwrap();
 }
}
