//! T10 bounded inverse affine + local residual regression.
//! Independently implemented. Point pairs must already pass bidirectional
//! matching. Local residual field is not a neural flow or depth estimate.
use crate::surface_tracking::{Point,Transform};
#[derive(Clone,Copy,Debug)]pub struct Affine{pub a:[[f64;2];2],pub t:[f64;2]}
impl Affine{fn map(self,p:[f64;2])->[f64;2]{std::array::from_fn(|i|self.a[i][0]*p[0]+self.a[i][1]*p[1]+self.t[i])}
fn det(self)->f64{self.a[0][0]*self.a[1][1]-self.a[0][1]*self.a[1][0]}}
fn fit(ps:&[Point],skip:Option<usize>)->Option<Affine>{
 let mut weights=vec![1.;ps.len()];if let Some(i)=skip{weights[i]=0.}
 let mut result=None;
 for _ in 0..3{
 let n: f64=weights.iter().sum();if n<4.{return None}
 let(mut x,mut y)=([0.;2],[0.;2]);for(p,&w)in ps.iter().zip(&weights){for k in 0..2{x[k]+=w*p.after[k]/n;y[k]+=w*p.before[k]/n}}
 let(mut xx,mut xy,mut yy)=(0.,0.,0.);let(mut u,mut v)=([0.;2],[0.;2]);
 for(p,&w)in ps.iter().zip(&weights){let a=p.after[0]-x[0];let b=p.after[1]-x[1];xx+=w*a*a;xy+=w*a*b;yy+=w*b*b;for k in 0..2{u[k]+=w*a*(p.before[k]-y[k]);v[k]+=w*b*(p.before[k]-y[k]);}}
 let d=xx*yy-xy*xy;if d<0.015*(xx+yy).powi(2)||d<1.{return None}
 let a=std::array::from_fn(|k|[(yy*u[k]-xy*v[k])/d,(xx*v[k]-xy*u[k])/d]);
 let f=Affine{a,t:std::array::from_fn(|k|y[k]-a[k][0]*x[0]-a[k][1]*x[1])};
 if !(0.55..=1.8).contains(&f.det())||a.iter().flatten().any(|v|!v.is_finite()||v.abs()>1.5){return None}
 for(i,p)in ps.iter().enumerate(){if skip==Some(i){continue}let z=f.map(p.after);let e=(z[0]-p.before[0]).hypot(z[1]-p.before[1]);weights[i]=1f64.min(1.5/e.max(1e-9));}
 result=Some(f)
 }result
}
fn local(f:Affine,ps:&[Point],p:[f64;2],skip:Option<usize>)->[f64;2]{
 let mut z=f.map(p);let(mut s,mut r)=(0.,[0.;2]);
 for(i,q)in ps.iter().enumerate(){if skip==Some(i){continue}let v=f.map(q.after);let e=[q.before[0]-v[0],q.before[1]-v[1]];
 if e[0].hypot(e[1])>3.{continue}let d=(p[0]-q.after[0]).powi(2)+(p[1]-q.after[1]).powi(2);let w=1./(d+16.);s+=w;for k in 0..2{r[k]+=w*e[k]}}
 if s>0.{for k in 0..2{z[k]+=(r[k]/s).clamp(-2.,2.)}}z
}
fn error(p:[f64;2],q:[f64;2])->f64{(p[0]-q[0]).hypot(p[1]-q[1])}
pub struct Deformation{pub mask:Vec<u8>,pub affine_loo:f64,pub local_loo:f64,pub model:&'static str}
pub fn recover(mask:&[u8],w:usize,h:usize,ps:&[Point],rigid:Option<Transform>)->Option<Deformation>{
 if ps.len()<6||ps.len()>24||w<16||h<16||w>384||h>384||mask.len()!=w*h{return None}
 let f=fit(ps,None)?;let(mut ea,mut el,mut er)=(0.,0.,0.);
 for(i,p)in ps.iter().enumerate(){let a=fit(ps,Some(i))?;ea+=error(a.map(p.after),p.before);el+=error(local(a,ps,p.after,Some(i)),p.before);
 if let Some(t)=rigid{let x=p.after[0]-t.tx;let y=p.after[1]-t.ty;let d=t.a*t.a+t.b*t.b;er+=error([(t.a*x+t.b*y)/d,(-t.b*x+t.a*y)/d],p.before)}}
 let n=ps.len()as f64;ea/=n;el/=n;er/=n;
 if ea>1.8||rigid.is_some()&&ea>=0.80*er{return None}
 let use_local=el<0.85*ea&&el<1.4;
 // Sample the inverse field on a bounded grid; interpolate between nodes.
 // Reject foldovers and extreme local changes before rasterizing.
 let step=8;let nx=(w-1).div_ceil(step)+1;let ny=(h-1).div_ceil(step)+1;
 let map=|p|if use_local{local(f,ps,p,None)}else{f.map(p)};
 let grid:Vec<_>=(0..ny).flat_map(|y|(0..nx).map(move|x|[x as f64*step as f64,y as f64*step as f64])).map(map).collect();
 for y in 0..ny-1{for x in 0..nx-1{let a=grid[y*nx+x];let b=grid[y*nx+x+1];let c=grid[(y+1)*nx+x];let d=grid[(y+1)*nx+x+1];
 let cross=|p:[f64;2],q:[f64;2],r:[f64;2]|((q[0]-p[0])*(r[1]-p[1])-(q[1]-p[1])*(r[0]-p[0]))/64.;
 if !(0.45..=2.0).contains(&cross(a,b,c))||!(0.45..=2.0).contains(&cross(d,c,b)){return None}
 }}
 let mut out=vec![0;w*h];for y in 0..h{for x in 0..w{let i=x/step;let j=y/step;let u=(x%step)as f64/step as f64;let v=(y%step)as f64/step as f64;
 let a=grid[j*nx+i];let b=grid[j*nx+(i+1).min(nx-1)];let c=grid[(j+1).min(ny-1)*nx+i];let d=grid[(j+1).min(ny-1)*nx+(i+1).min(nx-1)];
 let p:[f64;2]=std::array::from_fn(|k|((1.-u)*(1.-v)*a[k]+u*(1.-v)*b[k]+(1.-u)*v*c[k]+u*v*d[k]).round());
 if p[0]>=0.&&p[1]>=0.&&p[0]<w as f64&&p[1]<h as f64{out[y*w+x]=mask[p[1]as usize*w+p[0]as usize]}
 }}
 let orig=mask.iter().map(|&v|v as usize).sum::<usize>()as f64;let count=out.iter().map(|&v|v as usize).sum::<usize>()as f64;
 if !(0.70..=1.30).contains(&(count*f.det()/orig.max(1.))){return None}
 Some(Deformation{mask:out,affine_loo:ea,local_loo:el,model:if use_local{"local_residual"}else{"affine"}})
}
#[cfg(test)]mod tests{use super::*;
#[test]fn shear_recovery(){let(w,h)=(96,80);let mut m=vec![0;w*h];for y in 16..64{for x in 16..64{m[y*w+x]=1}}
 let ps:Vec<_>=(0..16).map(|i|{let p=[20.+(i%4)as f64*12.,20.+(i/4)as f64*12.];Point{before:p,after:[p[0]+0.15*p[1]+2.,p[1]+1.],error:0.}}).collect();
 let a=recover(&m,w,h,&ps,None).unwrap();assert!(a.affine_loo<1e-8);let mut tp=0;let mut un=0;for y in 0..h{for x in 0..w{let yy=y as f64-1.;let xx=(x as f64-0.15*yy-2.).round();let g=yy>=16.&&yy<64.&&xx>=16.&&xx<64.;let v=a.mask[y*w+x]!=0;tp+=usize::from(g&&v);un+=usize::from(g||v)}}assert!(tp as f64/un as f64>0.98)}
#[test]fn rejects_collinear(){let p:Vec<_>=(0..8).map(|i|Point{before:[i as f64,1.],after:[i as f64+1.,1.],error:0.}).collect();assert!(recover(&vec![1;32*32],32,32,&p,None).is_none())}
}
