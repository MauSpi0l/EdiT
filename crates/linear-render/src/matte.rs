//! Bounded closed-form matting, independent Rust implementation of Levin et al.
//! Known trimap constraints are eliminated, 5x5 sparse stencil, shifted IC(0) PCG with Jacobi fallback.
//! Numerical convergence is not semantic confidence or a proof of true alpha.
use serde::{Deserialize,Serialize};
pub use douno_color::Transfer;
#[derive(Deserialize)]#[serde(deny_unknown_fields)]
pub struct Request{pub width:usize,pub height:usize,pub transfer:douno_color::Transfer,pub rgb16:Vec<[u16;3]>,pub trimap:Vec<u8>}
#[derive(Serialize,Debug)]
pub struct Estimate{pub width:usize,pub height:usize,pub alpha16:Vec<u16>,pub iterations:usize,pub relative_residual:f64,pub unknown_count:usize,pub preconditioner:&'static str,pub scope:&'static str}
fn dot(a:&[f64],b:&[f64])->f64{a.iter().zip(b).map(|(a,b)|a*b).sum()}
fn inverse(a:[[f64;3];3])->Option<[[f64;3];3]>{
 // Cholesky solves for the three unit vectors, no determinant cancellation.
 let mut l=[[0.;3];3];for i in 0..3{for j in 0..=i{let s=a[i][j]-(0..j).map(|k|l[i][k]*l[j][k]).sum::<f64>();if i==j{if s<=0.||!s.is_finite(){return None}l[i][j]=s.sqrt()}else{l[i][j]=s/l[j][j]}}}
 let mut out=[[0.;3];3];for j in 0..3{let mut v=[0.;3];for i in 0..3{v[i]=((if i==j{1.0}else{0.0})-(0..i).map(|k|l[i][k]*v[k]).sum::<f64>())/l[i][i]}for i in (0..3).rev(){out[i][j]=(v[i]-(i+1..3).map(|k|l[k][i]*out[k][j]).sum::<f64>())/l[i][i]}}Some(out)
}
pub fn solve(q:&Request)->Result<Estimate,&'static str>{solve_with_preconditioner(q,"ic0")}
/// Explicit experimental solver selection, preserving all numerical gates.
pub fn solve_with_preconditioner(q:&Request,mode:&str)->Result<Estimate,&'static str>{solve_profile(q,mode,false)}
/// Opt-in stricter residual and larger raster; never changes default allocation limits.
pub fn solve_high_precision(q:&Request)->Result<Estimate,&'static str>{solve_profile(q,"ic0",true)}
fn solve_profile(q:&Request,mode:&str,large:bool)->Result<Estimate,&'static str>{
 if !matches!(mode,"ic0"|"jacobi"|"two_level"){return Err("unknown preconditioner")}
 let(w,h)=(q.width,q.height);let n=w.checked_mul(h).ok_or("raster overflow")?;
 if w.min(h)<3||w.max(h)>(if large{384}else{192})||q.rgb16.len()!=n||q.trimap.len()!=n||q.trimap.iter().any(|v|!matches!(v,0|128|255)){return Err("invalid matte raster")}
 let pix:Vec<[f64;3]>=q.rgb16.iter().map(|p|p.map(|v|q.transfer.decode(v as f32/65535.)as f64)).collect();
 solve_pixels(q,&pix,mode,large)
}
/// Managed RGB decoding with explicit source and working primaries. No HDR
/// display rendering or foreground reconstruction is implied by this estimate.
pub fn solve_managed(q:&Request,signal:douno_color::signal::SignalSpec)->Result<Estimate,&'static str>{
 let(w,h)=(q.width,q.height);let n=w.checked_mul(h).ok_or("raster overflow")?;
 if w.min(h)<3||w.max(h)>192||q.rgb16.len()!=n||q.trimap.len()!=n||q.trimap.iter().any(|v|!matches!(v,0|128|255)){return Err("invalid matte raster")}
 let transform=signal.prepare().ok_or("invalid color transform")?;
 let pix:Vec<_>=q.rgb16.iter().map(|p|transform.apply(p.map(|v|v as f64/65535.)).ok_or("invalid managed RGB")).collect::<Result<_,_>>()?;
 solve_pixels(q,&pix,"ic0",false)
}
fn solve_pixels(q:&Request,pix:&[[f64;3]],mode:&str,large:bool)->Result<Estimate,&'static str>{
 let(w,h)=(q.width,q.height);let n=w*h;
 let mut means=[[0.;3];2];let mut count=[0usize;2];let mut unknown=vec![];let mut index=vec![usize::MAX;n];
 for(i,&t)in q.trimap.iter().enumerate(){if t==128{index[i]=unknown.len();unknown.push(i)}else{let k=usize::from(t==255);count[k]+=1;for j in 0..3{means[k][j]+=pix[i][j]}}}
 if count.contains(&0)||unknown.len()>(if large{32768}else{8192}){return Err("trimap evidence or unknown pixel budget")}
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
 let diag:Vec<f64>=rows.iter().map(|r|r[12]).collect();
 let tol=if large{1e-8}else{1e-6};let max_iter=if large{600}else{300};
 let factor=if mode=="ic0"{[0.,0.001,0.01,0.1].into_iter().find_map(|shift|Ic0::factor(&offsets,&columns,&values,&diag,shift))}else{None};
 let coarse=if mode=="two_level"{TwoLevel::factor(&unknown,w,h,&offsets,&columns,&values)}else{None};
 // Recompute the true residual after each attempted solve. Never publish a failed estimate.
 let trial=if mode=="ic0"&&factor.is_some(){pcg(&rhs,&mul,&diag,factor.as_ref(),None,tol,max_iter).map(|(x,i,r)|(x,i,r,"ic0"))}
 else if mode=="two_level"&&coarse.is_some(){pcg(&rhs,&mul,&diag,None,coarse.as_ref(),tol,max_iter).map(|(x,i,r)|(x,i,r,"two_level"))}
 else{Err("requested preconditioner unavailable")};
 let (x,iterations,residual,preconditioner)=match trial{Ok(v)=>v,Err(_)=>{let(x,i,r)=pcg(&rhs,&mul,&diag,None,None,tol,max_iter)?;(x,i,r,if mode=="jacobi"{"jacobi"}else{"jacobi_fallback"})}};
 let alpha16=q.trimap.iter().enumerate().map(|(i,&t)|if t==128{(x[index[i]].clamp(0.,1.)*65535.).round()as u16}else{u16::from(t)*257}).collect();
 Ok(Estimate{width:w,height:h,alpha16,iterations,relative_residual:residual,unknown_count:m,preconditioner,scope:"trimap-conditioned numerical estimate; not validated semantic alpha or journal-ready"})
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn linear_ramp(){let(w,h)=(24,12);let mut q=Request{width:w,height:h,transfer:douno_color::Transfer::Linear,rgb16:vec![],trimap:vec![]};for _ in 0..h{for x in 0..w{let a=((x as f64-3.)/17.).clamp(0.,1.);q.rgb16.push([(a*40000.+5000.).round()as u16,10000,20000]);q.trimap.push(if x<=3{0}else if x>=20{255}else{128});}}let r=solve(&q).unwrap();assert!(r.relative_residual<=1e-6);let mae=r.alpha16.iter().enumerate().map(|(i,v)|(*v as f64/65535.-((i%w)as f64-3.).clamp(0.,17.)/17.).abs()).sum::<f64>()/(w*h)as f64;assert!(mae<0.02);q.rgb16.fill([10000;3]);assert!(solve(&q).is_err());}
}

 // Independent incomplete Cholesky on the exact CSR sparsity pattern; no fill-in.
 // Ordered lower rows make the sparse intersections deterministic.
 struct Ic0{lower:Vec<Vec<(usize,f64)>>,d:Vec<f64>}
 impl Ic0{
  fn factor(off:&[usize],col:&[usize],val:&[f64],diag:&[f64],shift:f64)->Option<Self>{
   let n=diag.len();let mut lower:Vec<Vec<(usize,f64)>>=Vec::with_capacity(n);let mut d:Vec<f64>=Vec::with_capacity(n);
   for i in 0..n{let mut row:Vec<(usize,f64)>=Vec::new();
    for k in off[i]..off[i+1]{let j=col[k];if j>=i{continue}
     let mut sum=val[k];let mut a=0;let mut b=0;
     while a<row.len()&&b<lower[j].len(){let (x,v)=row[a];let(y,u)=lower[j][b];if x==y{sum-=v*u;a+=1;b+=1}else if x<y{a+=1}else{b+=1}}
     let z=sum/d[j];if !z.is_finite(){return None}row.push((j,z));
    }
    let pivot=diag[i]*(1.+shift)-row.iter().map(|p|p.1*p.1).sum::<f64>();
    if !pivot.is_finite()||pivot<=1e-12*diag[i].max(1.){return None}
    d.push(pivot.sqrt());lower.push(row);
   }Some(Self{lower,d})
  }
  fn apply(&self,r:&[f64],z:&mut[f64]){
   for i in 0..r.len(){z[i]=(r[i]-self.lower[i].iter().map(|&(j,v)|v*z[j]).sum::<f64>())/self.d[i];}
   for i in (0..r.len()).rev(){z[i]/=self.d[i];let zi=z[i];for &(j,v) in &self.lower[i]{z[j]-=v*zi;}}
  }
 }
 fn pcg(rhs:&[f64],mul:&impl Fn(&[f64],&mut[f64]),diag:&[f64],ic:Option<&Ic0>,coarse:Option<&TwoLevel>,tol:f64,max_iter:usize)->Result<(Vec<f64>,usize,f64),&'static str>{
  let m=rhs.len();let mut x=vec![0.5;m];let mut product=vec![0.;m];mul(&x,&mut product);
  let mut r:Vec<_>=rhs.iter().zip(&product).map(|(b,a)|b-a).collect();let denom=dot(rhs,rhs).sqrt().max(1.);
  let pre=|r:&[f64],z:&mut[f64]|{if let Some(f)=ic{f.apply(r,z)}else{for i in 0..m{z[i]=r[i]/diag[i]}if let Some(c)=coarse{c.add(r,z)}}};
  let mut z=vec![0.;m];pre(&r,&mut z);let mut p=z.clone();let mut rz=dot(&r,&z);let mut iterations=0;
  while dot(&r,&r).sqrt()/denom>tol&&iterations<max_iter{
   mul(&p,&mut product);let d=dot(&p,&product);if d<=0.||!d.is_finite()||rz<=0.||!rz.is_finite(){return Err("nonpositive PCG step")}
   let a=rz/d;for i in 0..m{x[i]+=a*p[i];r[i]-=a*product[i];}
   iterations+=1;if dot(&r,&r).sqrt()/denom<=tol{break}
   pre(&r,&mut z);let next=dot(&r,&z);if !next.is_finite()||next<=0.{return Err("invalid preconditioned residual")}let beta=next/rz;for i in 0..m{p[i]=z[i]+beta*p[i]}rz=next;
  }
  mul(&x,&mut product);let residual=rhs.iter().zip(&product).map(|(b,a)|(b-a).powi(2)).sum::<f64>().sqrt()/denom;
  if !residual.is_finite()||residual>tol||x.iter().any(|v|!v.is_finite()){return Err("matte solver did not converge within budget")}
  Ok((x,iterations,residual))
 }
 #[cfg(test)]mod ic_tests{use super::*;#[test]fn exact_tridiagonal_factor_and_solve(){let off=[0,2,5,7];let col=[0,1,0,1,2,1,2];let val=[4.,-1.,-1.,4.,-1.,-1.,3.];let diag=[4.,4.,3.];let ic=Ic0::factor(&off,&col,&val,&diag,0.).unwrap();let b=[1.,2.,3.];let mul=|v:&[f64],out:&mut[f64]|{for i in 0..3{out[i]=(off[i]..off[i+1]).map(|k|val[k]*v[col[k]]).sum()}};let(_,n,r)=pcg(&b,&mul,&diag,Some(&ic),None,1e-6,300).unwrap();assert_eq!(n,1);assert!(r<1e-12);assert!(Ic0::factor(&[0,1],&[0],&[-1.],&[-1.],0.).is_none());}}

 // Two-level additive Galerkin preconditioner: D^-1 + P (P^T A P)^-1 P^T.
 // This is a bounded two-grid prototype, not a recursive V-cycle. The coarse
 // factor is built once, and the coarse scratch vector is reused at every step.
 struct TwoLevel{ids:Vec<usize>,n:usize,l:Vec<f64>,scratch:std::cell::RefCell<Vec<f64>>}
 impl TwoLevel{
  fn factor(unknown:&[usize],w:usize,h:usize,off:&[usize],col:&[usize],val:&[f64])->Option<Self>{
   if unknown.is_empty(){return None}
   let mut tile=2;while w.div_ceil(tile)*h.div_ceil(tile)>128{tile+=1}
   let stride=w.div_ceil(tile);let mut groups=std::collections::BTreeMap::new();
   let ids:Vec<usize>=unknown.iter().map(|&p|{let key=(p/w/tile)*stride+(p%w/tile);let next=groups.len();*groups.entry(key).or_insert(next)}).collect();
   let n=groups.len();let mut a=vec![0.;n*n];
   for i in 0..ids.len(){for k in off[i]..off[i+1]{a[ids[i]*n+ids[col[k]]]+=val[k]}}
   let mut l=vec![0.;n*n];for i in 0..n{for j in 0..=i{
    let v=0.5*(a[i*n+j]+a[j*n+i])-(0..j).map(|k|l[i*n+k]*l[j*n+k]).sum::<f64>();
    if i==j{if !v.is_finite()||v<=1e-12{return None}l[i*n+i]=v.sqrt()}else{l[i*n+j]=v/l[j*n+j]}
   }}
   Some(Self{ids,n,l,scratch:std::cell::RefCell::new(vec![0.;n])})
  }
  fn add(&self,r:&[f64],z:&mut[f64]){
   let n=self.n;let mut c=self.scratch.borrow_mut();c.fill(0.);
   for (i,&g) in self.ids.iter().enumerate(){c[g]+=r[i]}
   for i in 0..n{c[i]=(c[i]-(0..i).map(|j|self.l[i*n+j]*c[j]).sum::<f64>())/self.l[i*n+i]}
   for i in (0..n).rev(){c[i]=(c[i]-(i+1..n).map(|j|self.l[j*n+i]*c[j]).sum::<f64>())/self.l[i*n+i]}
   for (i,&g) in self.ids.iter().enumerate(){z[i]+=c[g]}
  }
 }
 #[cfg(test)]mod two_level_tests{use super::*;#[test]fn coarse_correction_remains_positive(){let a=TwoLevel::factor(&[0,1,4],4,4,&[0,2,5,7],&[0,1,0,1,2,1,2],&[4.,-1.,-1.,4.,-1.,-1.,3.]).unwrap();let r=[1.,-2.,3.];let mut z=[0.;3];a.add(&r,&mut z);assert!(dot(&r,&z)>0.);}}
