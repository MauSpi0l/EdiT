//! Compare against the last actually installed texture, not the worker's last result.
const TILE:usize=64;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub struct Region{pub x:usize,pub y:usize,pub w:usize,pub h:usize}
#[derive(Debug,PartialEq,Eq)]pub enum Upload{Full,Regions(Vec<Region>)}
pub fn plan(old:&[u8],new:&[u8],w:usize,h:usize)->Upload{
 let Some(n)=w.checked_mul(h).and_then(|v|v.checked_mul(3))else{return Upload::Full};if w==0||h==0||old.len()!=n||new.len()!=n{return Upload::Full}
 let mut regions=vec![];let mut area=0;
 for y in (0..h).step_by(TILE){let rh=TILE.min(h-y);let mut run:Option<Region>=None;
  for x in (0..w).step_by(TILE){let rw=TILE.min(w-x);let changed=(y..y+rh).any(|j|{let a=(j*w+x)*3;old[a..a+rw*3]!=new[a..a+rw*3]});
   if changed{area+=rw*rh;if let Some(r)=&mut run{r.w+=rw;}else{run=Some(Region{x,y,w:rw,h:rh});}}else if let Some(r)=run.take(){regions.push(r);}
  }if let Some(r)=run.take(){regions.push(r);}
  if regions.len()>64||area>w*h/2{return Upload::Full}
 }Upload::Regions(regions)
}
pub fn pack(src:&[u8],w:usize,r:Region,out:&mut Vec<u8>){out.clear();for y in r.y..r.y+r.h{let a=(y*w+r.x)*3;out.extend_from_slice(&src[a..a+r.w*3]);}}
#[cfg(test)]mod tests{use super::*;
 #[test]fn exact_partial_reconstruction_and_noop(){let(w,h)=(257,129);let a=vec![3;w*h*3];let mut b=a.clone();for(y,x)in [(0,0),(65,66),(128,256)]{b[(y*w+x)*3]=99;}let Upload::Regions(r)=plan(&a,&b,w,h)else{panic!("expected regional upload")};let mut restored=a.clone();let mut tmp=vec![];for r in r{pack(&b,w,r,&mut tmp);for j in 0..r.h{let k=((r.y+j)*w+r.x)*3;restored[k..k+r.w*3].copy_from_slice(&tmp[j*r.w*3..(j+1)*r.w*3]);}}assert_eq!(restored,b);assert_eq!(plan(&b,&b,w,h),Upload::Regions(vec![]));assert_eq!(plan(&a,&vec![0;a.len()],w,h),Upload::Full);}
}
