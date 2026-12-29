//! Upstream MIT adaptation: https://github.com/storytold/craft-libs/blob/3509e578ce1c5aa2e133346212502dadf204711b/crates/time/src/lib.rs
//! Source blob: c7776db055468d8cb2d17a40ebc29fdd545f34d5.
//! EdiT changes: explicit validation, separate API; no default renderer change.
/*
MIT License

Copyright (c) 2026 ArtCraft Team and the craft-libs contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
*/

use crate::time::Rate;
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Fields{pub negative:bool,pub hours:u64,pub minutes:u8,pub seconds:u8,pub frames:u8}
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Error{UnsupportedRate,InvalidFields,Overflow}
fn params(rate:Rate,df:bool)->Result<(i128,i128),Error>{
 let r=rate.reduced();
 let base=match (r.num,r.den){(24000,1001)=>24,(30000,1001)=>30,(60000,1001)=>60,(120000,1001)=>120,(24|25|30|48|50|60|120,1)=>r.num,_=>return Err(Error::UnsupportedRate)};
 if df && !matches!((r.num,r.den),(30000,1001)|(60000,1001)|(120000,1001)){return Err(Error::UnsupportedRate)}
 Ok((i128::from(base),if df{i128::from(base/15)}else{0}))
}
/// Adapted from craft-time frames_to_fields; i128 and strict rate checks.
pub fn frames_to_fields(frame:i64,rate:Rate,df:bool)->Result<Fields,Error>{
 let (base,drop)=params(rate,df)?;
 let mut n=i128::from(frame).abs();
 if drop!=0{
  let per_min=base*60-drop;let per_10=per_min*10+drop;
  let d=n/per_10;let m=n%per_10;
  n+=drop*9*d;if m>drop{n+=drop*((m-drop)/per_min);}
 }
 Ok(Fields{negative:frame<0,hours:(n/(base*3600)) as u64,minutes:((n/(base*60))%60) as u8,seconds:((n/base)%60) as u8,frames:(n%base) as u8})
}
/// Adapted inverse with rejection of nonexistent drop-frame labels and overflow.
pub fn fields_to_frames(f:Fields,rate:Rate,df:bool)->Result<i64,Error>{
 let(base,drop)=params(rate,df)?;
 if f.minutes>=60||f.seconds>=60||i128::from(f.frames)>=base||(drop!=0&&!f.minutes.is_multiple_of(10)&&f.seconds==0&&i128::from(f.frames)<drop){return Err(Error::InvalidFields)}
 let minutes=i128::from(f.hours)*60+i128::from(f.minutes);
 let n=(minutes*60+i128::from(f.seconds))*base+i128::from(f.frames)-drop*(minutes-minutes/10);
 i64::try_from(if f.negative{-n}else{n}).map_err(|_|Error::Overflow)
}
pub fn format_frame(frame:i64,rate:Rate,df:bool)->Result<String,Error>{
 let f=frames_to_fields(frame,rate,df)?;let(base,_)=params(rate,df)?;let width=if base>=100{3}else{2};let sep=if df{';'}else{':'};
 Ok(format!("{}{:02}:{:02}:{:02}{sep}{:0width$}",if f.negative{"-"}else{""},f.hours,f.minutes,f.seconds,f.frames))
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn broadcast_boundaries(){let r=Rate::FPS_29_97;assert_eq!(format_frame(1799,r,true).unwrap(),"00:00:59;29");assert_eq!(format_frame(1800,r,true).unwrap(),"00:01:00;02");assert_eq!(format_frame(17982,r,true).unwrap(),"00:10:00;00");assert_eq!(format_frame(107892,r,true).unwrap(),"01:00:00;00");}
 #[test]fn signed_roundtrip(){for r in [Rate::FPS_29_97,Rate::FPS_59_94,Rate{num:120000,den:1001}]{for n in [i64::MIN,-107892,-1800,-1,0,1,1799,1800,17982,107892,i64::MAX]{assert_eq!(fields_to_frames(frames_to_fields(n,r,true).unwrap(),r,true).unwrap(),n);}}}
 #[test]fn rejects_bad_label(){let r=Rate::FPS_29_97;assert_eq!(fields_to_frames(Fields{negative:false,hours:0,minutes:1,seconds:0,frames:0},r,true),Err(Error::InvalidFields));assert_eq!(format_frame(0,Rate::FPS_24,true),Err(Error::UnsupportedRate));}
}
