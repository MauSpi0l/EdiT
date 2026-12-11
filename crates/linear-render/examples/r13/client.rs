//! R13 opt-in host for the actual native HDR presenter. No pixel payloads.
use super::{Request,PlanFile};
use douno_core::Result;
use serde_json::{json,Value};
use std::{io::{Read,Write},path::Path,process::{Command,Stdio},sync::mpsc,time::{Duration,Instant}};
fn packet(out:&mut impl Write,tag:&[u8;4],id:u64,payload:&[u8])->Result<()>{
 let len=u32::try_from(payload.len())?;out.write_all(tag)?;out.write_all(&len.to_le_bytes())?;out.write_all(&id.to_le_bytes())?;out.write_all(payload)?;out.flush()?;Ok(())
}
fn ack(input:&mut impl Read,tag:&[u8;4],id:Option<u64>)->Result<()>{
 let mut b=[0u8;4];input.read_exact(&mut b)?;if &b!=tag{return Err("unified acknowledgement tag mismatch".into())}
 if let Some(id)=id{if get_u64(input)?!=id{return Err("unified acknowledgement identity mismatch".into())}}
 Ok(())
}
fn get_u64(input:&mut impl Read)->Result<u64>{let mut b=[0;8];input.read_exact(&mut b)?;Ok(u64::from_le_bytes(b))}
fn open_payload(source:u32,bits:u8,path:&str,plan:&str)->Result<Vec<u8>>{
 if source>=2||!matches!(bits,8|10)||path.is_empty()||plan.is_empty()||path.len()>32768||plan.len()>32768||path.contains('\0')||plan.contains('\0'){return Err("invalid native source payload".into())}
 let mut v=Vec::with_capacity(12+path.len()+plan.len());for x in [source,bits.into(),u32::try_from(path.len())?]{v.extend(x.to_le_bytes())}
 v.extend(path.as_bytes());v.extend(plan.as_bytes());Ok(v)
}
fn receipt(input:&mut impl Read,id:u64,expected:i64,bits:u8)->Result<Value>{
 ack(input,b"NRDY",Some(id))?;
 let pts=get_u64(input)? as i64;let bytes=get_u64(input)?;let opens=get_u64(input)?;
 let mut a=[0u32;8];for x in &mut a{let mut v=[0;4];input.read_exact(&mut v)?;*x=u32::from_le_bytes(v);}
 let max=(1u32<<bits)-1;
 if pts.abs_diff(expected)>1||bytes==0||bytes>768*1024*1024||opens!=1||a[0]!=0||a[3]>3||a.iter().any(|&v|v>max)||[(1,2),(4,5),(6,7)].iter().any(|&(x,y)|a[x]>a[y]){return Err("unified native receipt integrity".into())}
 Ok(json!({"editorial_frame":id,"pts_100ns":pts,"logical_gpu_bytes":bytes,"native_decoder_opens":opens,"yuv_audit":a,"pixel_pipe_bytes":0}))
}
pub(super) fn run(helper:&Path,source:&Path,plan_path:&Path,requests:&[Request],mode:u32,full:bool,bits:u8,w:u64,h:u64,show:bool,cancel:&dyn Fn()->bool)->Result<Value>{
 if !cfg!(windows)||cancel(){return Err("unified presenter requires Windows".into())}
 let mut file=std::fs::OpenOptions::new().write(true).create_new(true).open(plan_path)?;
 let _guard=PlanFile(plan_path.to_owned());
 writeln!(file,"R12P2 {} {} {} 0",mode,u8::from(full),requests.len())?;
 for q in requests{writeln!(file,"{} {} {}",q.ordinal,u8::from(q.seek),q.pts)?;}file.sync_all()?;drop(file);
 let plan_path=plan_path.canonicalize()?;
 let payload=open_payload(0,bits,source.to_str().ok_or("source path encoding")?,plan_path.to_str().ok_or("plan path encoding")?)?;
 let mut cmd=Command::new(helper);cmd.arg("--unified").arg(w.to_string()).arg(h.to_string()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
 #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
 let mut child=cmd.spawn()?;
 let (Some(mut out),Some(mut input))=(child.stdin.take(),child.stdout.take())else{let _=child.kill();let _=child.wait();return Err("unified private pipes absent".into())};
 let requests=requests.to_vec();let (tx,rx)=mpsc::sync_channel(1);
 let thread=std::thread::spawn(move||{
  let result=(||->Result<Value>{
   ack(&mut input,b"OKAY",None)?;packet(&mut out,b"NSET",0,&payload)?;ack(&mut input,b"NACK",Some(0))?;
   let mut rows=Vec::new();
   for (step,q) in requests.iter().enumerate(){
    let id=step as u64+1;let mut p=[0u8;12];p[4..8].copy_from_slice(&(step as u32).to_le_bytes());
    let t=Instant::now();packet(&mut out,b"NGET",id,&p)?;
    let mut row=receipt(&mut input,id,q.pts,bits)?;row["ordinal"]=json!(q.ordinal);row["prepare_us"]=json!(t.elapsed().as_micros());
    if show{packet(&mut out,b"SHOW",id,&0u32.to_le_bytes())?;ack(&mut input,b"DONE",Some(id))?;row["present_ack"]=json!(true);}
    rows.push(row);
   }
   packet(&mut out,b"NCLS",u64::MAX,&0u32.to_le_bytes())?;ack(&mut input,b"NEND",Some(u64::MAX))?;drop(out);
   Ok(json!({"provider":"presenter_owned_native_d3d11","physical":"NOT_MEASURED","scope":"single-source equal-size native preparation; optional Present acknowledgement, not physical display","frames":rows}))
  })();
  let _=tx.send(result);
 });
 let started=Instant::now();let result=loop{
  if cancel()||started.elapsed()>Duration::from_secs(90){break Err("unified presenter deadline/cancel".into())}
  match rx.recv_timeout(Duration::from_millis(20)){
   Ok(r)=>break r,Err(mpsc::RecvTimeoutError::Timeout)=>{},Err(_)=>break Err("unified presenter pipe closed".into())
  }
 };
 if result.is_ok(){
  loop{match child.try_wait(){Ok(Some(status)) if status.success()=>{let _=thread.join();return result},Ok(Some(_))|Err(_)=>break,Ok(None)=>{if cancel()||started.elapsed()>Duration::from_secs(90){break}std::thread::sleep(Duration::from_millis(5));}}}
 }
 let _=child.kill();let _=child.wait();if thread.is_finished(){let _=thread.join();}
 match result{Err(e)=>Err(e),Ok(_)=>Err("unified presenter failed to close".into())}
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn packet_roundtrip(){let mut v=Vec::new();packet(&mut v,b"NGET",17,&[0;12]).unwrap();assert_eq!(&v[..4],b"NGET");assert_eq!(&v[4..8],&12u32.to_le_bytes());assert_eq!(&v[8..16],&17u64.to_le_bytes());let mut a=&b"NRDY\x11\0\0\0\0\0\0\0"[..];assert!(ack(&mut a,b"NRDY",Some(17)).is_ok());assert!(open_payload(2,10,"x","y").is_err());assert!(open_payload(0,10,"x\0","y").is_err());}
 #[test]fn receipt_rejects_stale_and_corrupt(){let mut v=b"NRDY".to_vec();for x in [9u64,100,1024,1]{v.extend(x.to_le_bytes())}for x in [0u32,64,940,3,512,512,512,512]{v.extend(x.to_le_bytes())}assert!(receipt(&mut v.as_slice(),9,100,10).is_ok());assert!(receipt(&mut v.as_slice(),8,100,10).is_err());v[36]=1;assert!(receipt(&mut v.as_slice(),9,100,10).is_err());}
}
