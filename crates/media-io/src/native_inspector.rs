//! Bounded ISO BMFF header inspection; no decoder or external process.
use douno_core::Result;
use std::{io::{Read,Seek,SeekFrom},path::Path};
#[derive(Debug,PartialEq,Eq)]
pub struct MovieHeader{pub timescale:u32,pub duration:u64,pub tracks:u32}
fn scan<R:Read+Seek>(r:&mut R,start:u64,end:u64,depth:u8,budget:&mut u32,header:&mut Option<MovieHeader>,tracks:&mut u32)->Result<()>{
    let mut p=start;
    while p<end{
        if *budget==0||end-p<8{return Err("Invalid box budget or header".into());}
        *budget-=1;r.seek(SeekFrom::Start(p))?;
        let mut b=[0u8;8];r.read_exact(&mut b)?;
        let short=u32::from_be_bytes(b[..4].try_into()?);
        let mut h=8u64;
        let size=match short{0=>end-p,1=>{let mut x=[0;8];r.read_exact(&mut x)?;h=16;u64::from_be_bytes(x)},n=>u64::from(n)};
        if size<h||size>end-p{return Err("Invalid box extent".into());}
        let kind=&b[4..];
        if depth==0&&kind==b"moov"{scan(r,p+h,p+size,1,budget,header,tracks)?;}
        if depth==1&&kind==b"trak"{*tracks+=1;if *tracks>32{return Err("Track budget".into());}}
        if depth==1&&kind==b"mvhd"{
            if header.is_some()||size-h<20{return Err("Invalid movie header".into());}
            let mut x=[0;32];let n=(size-h).min(32) as usize;r.read_exact(&mut x[..n])?;
            let (scale,duration)=match x[0]{
                0=>(u32::from_be_bytes(x[12..16].try_into()?),u64::from(u32::from_be_bytes(x[16..20].try_into()?))),
                1 if n>=32=>(u32::from_be_bytes(x[20..24].try_into()?),u64::from_be_bytes(x[24..32].try_into()?)),
                _=>return Err("Unsupported movie header version".into())
            };
            if scale==0||duration==0||duration==u64::MAX||(x[0]==0&&duration==u32::MAX as u64){return Err("Unknown movie duration".into());}
            *header=Some(MovieHeader{timescale:scale,duration,tracks:0});
        }
        p+=size;
    }
    Ok(())
}
pub fn inspect(path:&Path)->Result<MovieHeader>{
    let mut f=std::fs::File::open(path)?;let m=f.metadata()?;
    if !m.is_file(){return Err("Not a regular file".into());}
    let mut header=None;let mut tracks=0;let mut budget=65536;
    scan(&mut f,0,m.len(),0,&mut budget,&mut header,&mut tracks)?;
    let mut h=header.ok_or("Missing movie header")?;
    if tracks==0{return Err("Missing tracks".into());}
    h.tracks=tracks;Ok(h)
}
#[cfg(test)]mod tests{
 use super::*;
 fn atom(k:&[u8;4],body:&[u8])->Vec<u8>{let mut b=((body.len()+8)as u32).to_be_bytes().to_vec();b.extend(k);b.extend(body);b}
 #[test]fn header(){let mut x=[0;20];x[12..16].copy_from_slice(&1000u32.to_be_bytes());x[16..20].copy_from_slice(&2500u32.to_be_bytes());let mut body=atom(b"mvhd",&x);body.extend(atom(b"trak",&[]));let bytes=atom(b"moov",&body);let mut r=std::io::Cursor::new(&bytes);let mut h=None;let mut t=0;scan(&mut r,0,bytes.len()as u64,0,&mut 100,&mut h,&mut t).unwrap();assert_eq!(h.unwrap().duration,2500);assert_eq!(t,1);}
}
