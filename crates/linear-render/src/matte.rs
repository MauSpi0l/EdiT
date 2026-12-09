//! Bounded closed-form matting, independent Rust implementation of Levin et al.
//! Known trimap constraints are eliminated, 5x5 sparse stencil, Jacobi PCG.
//! Numerical convergence is not semantic confidence or a proof of true alpha.
use serde::{Deserialize,Serialize};
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
pub struct Request{pub width:usize,pub height:usize,pub transfer:douno_color::Transfer,pub rgb16:Vec<[u16;3]>,pub trimap:Vec<u8>}
#[derive(Serialize,Debug)]
pub struct Estimate{pub width:usize,pub height:usize,pub alpha16:Vec<u16>,pub iterations:usize,pub relative_residual:f64,pub unknown_count:usize,pub scope:&'static str}
fn dot(a:&[f64],b:&[f64])->f64{a.iter().zip(b).map(|(a,b)|a*b).sum()}
fn inverse(a:[[f64;3];3])->Option<[[f64;3];3]>{
 // Cholesky solves for the three unit vectors, no determinant cancellation.
 let mut l=[[0.;3];3];for i in 0..3{for j in 0..=i{let s=a[i][j]-(0..j).map(|k|l[i][k]*l[j][k]).sum::<f64>();if i==j{if s<=0.||!s.is_finite(){return None}l[i][j]=s.sqrt()}else{l[i][j]=s/l[j][j]}}}
 let mut out=[[0.;3];3];for j in 0..3{let mut v=[0.;3];for i in 0..3{v[i]=((if i==j{1.0}else{0.0})-(0..i).map(|k|l[i][k]*v[k]).sum::<f64>())/l[i][i]}for i in (0..3).rev(){out[i][j]=(v[i]-(i+1..3).map(|k|l[k][i]*out[k][j]).sum::<f64>())/l[i][i]}}Some(out)
}
pub fn solve(q:&Request)->Result<Estimate,&'static str>{
 let(w,h)=(q.width,q.height);let n=w.checked_mul(h).ok_or("raster overflow")?;
 if w.min(h)<3||w.max(h)>192||q.rgb16.len()!=n||q.trimap.len()!=n||q.trimap.iter().any(|v|!matches!(v,0|128|255)){return Err("invalid matte raster")}
 let pix:Vec<[f64;3]>=q.rgb16.iter().map(|p|p.map(|v|q.transfer.decode(v as f32/65535.)as f64)).collect();
 solve_pixels(q,&pix)
}
/// Managed RGB decoding with explicit source and working primaries. No HDR
/// display rendering or foreground reconstruction is implied by this estimate.
pub fn solve_managed(q:&Request,signal:douno_color::signal::SignalSpec)->Result<Estimate,&'static str>{
 let(w,h)=(q.width,q.height);let n=w.checked_mul(h).ok_or("raster overflow")?;
 if w.min(h)<3||w.max(h)>192||q.rgb16.len()!=n||q.trimap.len()!=n||q.trimap.iter().any(|v|!matches!(v,0|128|255)){return Err("invalid matte raster")}
 let transform=signal.prepare().ok_or("invalid color transform")?;
 let pix:Vec<_>=q.rgb16.iter().map(|p|transform.apply(p.map(|v|v as f64/65535.)).ok_or("invalid managed RGB")).collect::<Result<_,_>>()?;
 solve_pixels(q,&pix)
}
fn solve_pixels(q:&Request,pix:&[[f64;3]])->Result<Estimate,&'static str>{
 let(w,h)=(q.width,q.height);let n=w*h;
 let mut means=[[0.;3];2];let mut count=[0usize;2];let mut unknown=vec![];let mut index=vec![usize::MAX;n];
 for(i,&t)in q.trimap.iter().enumerate(){if t==128{index[i]=unknown.len();unknown.push(i)}else{let k=usize::from(t==255);count[k]+=1;for j in 0..3{means[k][j]+=pix[i][j]}}}
 if count.contains(&0)||unknown.len()>8192{return Err("trimap evidence or unknown pixel budget")}
 for k in 0..2{for j in 0..3{means[k][j]/=count[k]as f64}}
 if (0..3).map(|j|(means[0][j]-means[1][j]).powi(2)).sum::<f64>()<0.001{return Err("foreground/background not sufficiently distinguished")}
 let m=unknown.len();let mut rows=vec![[0f64;25];m];let mut rhs=vec![0.;m];
 for y in 1..h-1{for x in 1..w-1{let ids:[usize;9]=std::array::from_fn(|k|(y-1+k/3)*w+x-1+k%3);if ids.iter().all(|&i|index[i]==usize::MAX){continue}
 let mean:[f64;3]=std::array::from_fn(|j|ids.iter().map(|&i|pix[i][j]).sum::<f64>()/9.);
 let centered:[[f64;3];9]=std::array::from_fn(|k|std::array::from_fn(|j|pix[ids[k]][j]-mean[j]));
 let covariance:[[f64;3];3]=std::array::from_fn(|i|std::array::from_fn(|j|(centered.iter().map(|v|v[i]*v[j]).sum::<f64>()+if i==j{1e-6}else{0.})/9.));
 let inv=inverse(covariance).ok_or("nonpositive covariance")?;
 for i in 0..9{let row=index[ids[i]];if row==usize::MAX{continue}let v:[f64;3]=std::array::from_fn(|j|dot(&inv[j],&centered[i]));
 for j in 0..9{let val=(if i==j{1.0}else{0.0})-(1.+dot(&v,&centered[j]))/9.;if index[ids[j]]==usize::MAX{if q.trimap[ids[j]]==255{rhs[row]-=val}}else{let dx=(j%3)as isize-(i%3)as isize+2;let dy=(j/3)as isize-(i/3)as isize+2;rows[row][(dy*5+dx)as usize]+=val}}
 }}}
 let neighbors:Vec<[usize;25]>=unknown.iter().map(|&p|std::array::from_fn(|k|{let x=(p%w)as isize+(k%5)as isize-2;let y=(p/w)as isize+(k/5)as isize-2;if x<0||y<0||x>=w as isize||y>=h as isize{usize::MAX}else{index[y as usize*w+x as usize]}})).collect();
 // Pack valid entries once; reuse the product buffer across all PCG iterations.
 let mut offsets=Vec::with_capacity(m+1);let mut columns=Vec::with_capacity(m*25);let mut values=Vec::with_capacity(m*25);offsets.push(0);
 for (row,ns) in rows.iter().zip(&neighbors){for (&a,&i) in row.iter().zip(ns){if i!=usize::MAX&&a!=0.{columns.push(i);values.push(a)}}offsets.push(values.len());}
 let mul=|v:&[f64],out:&mut [f64]|{for (i,o) in out.iter_mut().enumerate(){*o=(offsets[i]..offsets[i+1]).map(|k|values[k]*v[columns[k]]).sum();}};
 if rows.iter().any(|r|r[12]<=1e-12||!r[12].is_finite()){return Err("unconstrained stencil")}
 let mut x=vec![0.5;m];let mut product=vec![0.;m];mul(&x,&mut product);let mut r:Vec<_>=rhs.iter().zip(&product).map(|(b,a)|b-a).collect();let denom=dot(&rhs,&rhs).sqrt().max(1.);let mut z:Vec<_>=r.iter().zip(&rows).map(|(v,a)|v/a[12]).collect();let mut p=z.clone();let mut rz=dot(&r,&z);let mut iterations=0;
 while dot(&r,&r).sqrt()/denom>1e-6&&iterations<300{mul(&p,&mut product);let d=dot(&p,&product);if d<=0.||!d.is_finite(){return Err("nonpositive PCG step")}let a=rz/d;for i in 0..m{x[i]+=a*p[i];r[i]-=a*product[i];z[i]=r[i]/rows[i][12]}let next=dot(&r,&z);let beta=next/rz;for i in 0..m{p[i]=z[i]+beta*p[i]}rz=next;iterations+=1;}
 mul(&x,&mut product);let residual=rhs.iter().zip(&product).map(|(b,a)|(b-a).powi(2)).sum::<f64>().sqrt()/denom;
 if !residual.is_finite()||residual>1e-6||x.iter().any(|v|!v.is_finite()){return Err("matte solver did not converge within budget")}
 let alpha16=q.trimap.iter().enumerate().map(|(i,&t)|if t==128{(x[index[i]].clamp(0.,1.)*65535.).round()as u16}else{u16::from(t)*257}).collect();
 Ok(Estimate{width:w,height:h,alpha16,iterations,relative_residual:residual,unknown_count:m,scope:"trimap-conditioned numerical estimate; not validated semantic alpha or journal-ready"})
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn linear_ramp(){let(w,h)=(24,12);let mut q=Request{width:w,height:h,transfer:douno_color::Transfer::Linear,rgb16:vec![],trimap:vec![]};for _ in 0..h{for x in 0..w{let a=((x as f64-3.)/17.).clamp(0.,1.);q.rgb16.push([(a*40000.+5000.).round()as u16,10000,20000]);q.trimap.push(if x<=3{0}else if x>=20{255}else{128});}}let r=solve(&q).unwrap();assert!(r.relative_residual<=1e-6);let mae=r.alpha16.iter().enumerate().map(|(i,v)|(*v as f64/65535.-((i%w)as f64-3.).clamp(0.,17.)/17.).abs()).sum::<f64>()/(w*h)as f64;assert!(mae<0.02);q.rgb16.fill([10000;3]);assert!(solve(&q).is_err());}
}
