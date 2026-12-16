//! Direct, opt-in Windows MF source reader with D3D11 surface ownership.
//! No FFmpeg process. Hardware acceleration requested, never certified merely
//! by the presence of a DXGI buffer. Callbacks must finish before sample release.
use douno_core::Result;
use crate::{native_surface::Format,verified_lease::VerifiedMediaLease};
use std::{path::Path,os::windows::ffi::OsStrExt,rc::Rc,marker::PhantomData};
use windows::{core::{Interface,PCWSTR},Win32::{
 Foundation::HMODULE,
 Graphics::{Direct3D::{D3D_DRIVER_TYPE_HARDWARE,D3D_FEATURE_LEVEL},Direct3D11::*,Dxgi::{IDXGIAdapter,Common::*}},
 Media::MediaFoundation::*,
 System::Com::{CoInitializeEx,CoUninitialize,COINIT_MULTITHREADED},
}};
struct Runtime{_thread:PhantomData<Rc<()>>}
impl Runtime{
 fn start()->Result<Self>{unsafe{
  CoInitializeEx(None,COINIT_MULTITHREADED).ok()?;
  if let Err(e)=MFStartup(MF_VERSION,MFSTARTUP_FULL){CoUninitialize();return Err(e.into());}
 }Ok(Self{_thread:PhantomData})}
}
impl Drop for Runtime{fn drop(&mut self){unsafe{let _=MFShutdown();CoUninitialize();}}}
pub struct Surface<'a>{
 texture:&'a ID3D11Texture2D,
 pub subresource:u32,pub pts_100ns:i64,pub width:u32,pub height:u32,pub format:Format,
}
impl Surface<'_>{
 /// Borrowed surface; submit and synchronize GPU work before callback returns.
 /// Do not retain a cloned COM texture beyond the lifetime of the MF sample.
 pub fn texture(&self)->&ID3D11Texture2D{self.texture}
}
pub struct Session{
 reader:IMFSourceReader,device:ID3D11Device,_manager:IMFDXGIDeviceManager,
 _context:ID3D11DeviceContext,lease:VerifiedMediaLease,
 width:u32,height:u32,format:Format,last:Option<i64>,ended:bool,failed:bool,
 // Runtime is declared last: release all MF objects before shutdown.
 _runtime:Runtime,
}
const VIDEO:u32=MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
impl Session{
 /// Restricted to verified, local MP4 AVC/HEVC with a single admitted video track.
 /// No implicit 10-to-8-bit conversion and no CPU buffer fallback.
 pub fn open(path:&Path,sha:&str,cancel:&dyn Fn()->bool)->Result<Self>{
  if cancel(){return Err("MF open cancelled".into());}
  let path=path.canonicalize()?;
  let lease=VerifiedMediaLease::open(&path,sha,cancel)?;
  if !lease.uses_share_denial(){return Err("Native MF requires a protected source lease".into());}
  let tracks=crate::native_tracks::inspect(&path)?;
  let mut videos=tracks.iter().filter(|t|&t.handler==b"vide");
  let t=videos.next().ok_or("Missing MF video track")?;
  if videos.next().is_some(){return Err("Multiple video tracks unsupported".into());}
  let bank=t.parameter_bank()?.ok_or("Expected AVC/HEVC parameter sets")?;
  let s=bank.sequences.first().ok_or("Missing SPS")?;
  if s.chroma!=1||s.luma_bits!=s.chroma_bits||s.progressive_only==Some(false)||s.width%2!=0||s.height%2!=0||s.width>8192||s.height>8192||bank.sequences.iter().any(|v|v.width!=s.width||v.height!=s.height||v.luma_bits!=s.luma_bits||v.chroma!=1||v.chroma_bits!=s.chroma_bits||v.progressive_only==Some(false)){return Err("Unsupported MF picture contract".into());}
  let format=match s.luma_bits{8=>Format::Nv12,10 if matches!(&t.codec,b"hvc1"|b"hev1")=>Format::P010,_=>return Err("Unsupported MF bit depth".into())};
  let runtime=Runtime::start()?;
  let mut device=None;let mut context=None;let mut level=D3D_FEATURE_LEVEL(0);
  unsafe{
   D3D11CreateDevice(None::<&IDXGIAdapter>,D3D_DRIVER_TYPE_HARDWARE,HMODULE::default(),
    D3D11_CREATE_DEVICE_BGRA_SUPPORT|D3D11_CREATE_DEVICE_VIDEO_SUPPORT,None,D3D11_SDK_VERSION,Some(&mut device),Some(&mut level),Some(&mut context))?;
   let device=device.ok_or("Missing D3D11 device")?;let context=context.ok_or("Missing D3D11 context")?;
   let multithread:ID3D11Multithread=context.cast()?;
   let _=multithread.SetMultithreadProtected(true);
   let mut token=0;let mut manager=None;MFCreateDXGIDeviceManager(&mut token,&mut manager)?;
   let manager=manager.ok_or("Missing DXGI manager")?;
   manager.ResetDevice(&device,token)?;
   let mut attrs=None;MFCreateAttributes(&mut attrs,5)?;let attrs=attrs.ok_or("Missing MF attributes")?;
   attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER,&manager)?;
   attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,1)?;
   attrs.SetUINT32(&MF_SOURCE_READER_DISABLE_DXVA,0)?;
   attrs.SetUINT32(&MF_READWRITE_D3D_OPTIONAL,0)?;
   let mut wide:Vec<u16>=path.as_os_str().encode_wide().collect();if wide.contains(&0){return Err("Invalid path".into());}wide.push(0);
   let reader=MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()),&attrs)?;
   reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32,false)?;
   reader.SetStreamSelection(VIDEO,true)?;
   let ty=MFCreateMediaType()?;
   ty.SetGUID(&MF_MT_MAJOR_TYPE,&MFMediaType_Video)?;
   ty.SetGUID(&MF_MT_SUBTYPE,if format==Format::Nv12{&MFVideoFormat_NV12}else{&MFVideoFormat_P010})?;
   reader.SetCurrentMediaType(VIDEO,None,&ty)?;
   let actual=reader.GetCurrentMediaType(VIDEO)?;
   let size=actual.GetUINT64(&MF_MT_FRAME_SIZE)?;
   let (width,height)=((size>>32)as u32,size as u32);
   let subtype=actual.GetGUID(&MF_MT_SUBTYPE)?;
   if width!=s.width||height!=s.height||subtype!=if format==Format::Nv12{MFVideoFormat_NV12}else{MFVideoFormat_P010}{return Err("MF negotiated different picture contract".into());}
   lease.verify(cancel)?;
   Ok(Self{reader,device,_manager:manager,_context:context,lease,width,height,format,last:None,ended:false,failed:false,_runtime:runtime})
  }
 }
 pub fn device(&self)->&ID3D11Device{&self.device}
 pub fn verify_source(&self,cancel:&dyn Fn()->bool)->Result<()>{self.lease.verify(cancel)}
 /// Pull at most one sample. The source is sequential. A format change,
 /// nonmonotonic timestamp, CPU sample or consumer failure poisons the session.
 pub fn next(&mut self,cancel:&dyn Fn()->bool,consume:impl FnOnce(Surface<'_>)->Result<()>)->Result<bool>{
  if self.failed{return Err("MF session failed".into());}
  if self.ended{return Ok(false);}
  let result=self.next_inner(cancel,consume);
  if result.is_err(){self.failed=true;}
  result
 }
 fn next_inner(&mut self,cancel:&dyn Fn()->bool,consume:impl FnOnce(Surface<'_>)->Result<()>)->Result<bool>{
  for _ in 0..64{
   if cancel(){return Err("MF decode cancelled".into());}
   let(mut flags,mut pts,mut sample)=(0u32,0i64,None);
   unsafe{
    self.reader.ReadSample(VIDEO,0,None,Some(&mut flags),Some(&mut pts),Some(&mut sample))?;
    let invalid=(MF_SOURCE_READERF_ERROR.0|MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0|MF_SOURCE_READERF_NATIVEMEDIATYPECHANGED.0)as u32;
    if flags&invalid!=0{return Err("MF stream error or type changed".into());}
    let eos=flags&MF_SOURCE_READERF_ENDOFSTREAM.0 as u32!=0;
    let Some(sample)=sample else{if eos{self.ended=true;return Ok(false);}continue;};
    if self.last.is_some_and(|v|pts<=v)||sample.GetBufferCount()?!=1{return Err("Unexpected MF sample identity".into());}
    let buffer=sample.GetBufferByIndex(0)?;let dxgi:IMFDXGIBuffer=buffer.cast()?;
    let mut raw=std::ptr::null_mut();dxgi.GetResource(&ID3D11Texture2D::IID,&mut raw)?;
    if raw.is_null(){return Err("Missing DXGI resource".into());}
    let texture=ID3D11Texture2D::from_raw(raw);
    let mut desc=D3D11_TEXTURE2D_DESC::default();texture.GetDesc(&mut desc);
    let expected=if self.format==Format::Nv12{DXGI_FORMAT_NV12}else{DXGI_FORMAT_P010};
    let subresource=dxgi.GetSubresourceIndex()?;
    if desc.Format!=expected||desc.Width<self.width||desc.Height<self.height||desc.MipLevels!=1||subresource>=desc.ArraySize{return Err("Invalid DXGI surface contract".into());}
    // Keep sample alive throughout callback: decoder owns and may recycle it.
    consume(Surface{texture:&texture,subresource,pts_100ns:pts,width:self.width,height:self.height,format:self.format})?;
    self.last=Some(pts);self.ended=eos;return Ok(true);
   }
  }
  Err("MF produced no picture within read budget".into())
 }
}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 #[ignore = "requires physical Windows GPU and explicitly supplied encoded sources"]
 fn native_mf_physical_surfaces(){
  for (var,expected) in [("EDIT_MF_AVC",Format::Nv12),("EDIT_MF_HEVC10",Format::P010)]{
   let p=std::path::PathBuf::from(std::env::var_os(var).expect("Supply actual source"));
   let sha=crate::hash(&p).unwrap();let mut s=Session::open(&p,&sha,&||false).unwrap();
   let mut n=0;
   for _ in 0..60{
    if !s.next(&||false,|frame|{
     assert_eq!(frame.format,expected);assert!(frame.width>0&&frame.height>0);
     n+=1;Ok(())
    }).unwrap(){break;}
   }
   assert!(n>=30,"Expected at least 30 actual DXGI surfaces");
   s.verify_source(&||false).unwrap();
  }
 }
}
