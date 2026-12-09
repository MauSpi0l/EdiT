//! Native bounded point/surface correspondence and mask warp.
//! Translation search of textured patches + bidirectional check + robust
//! similarity fit. No claim of full pyramidal KLT or neural segmentation.
use serde::Serialize;
pub type P=[f64;2];
#[derive(Clone,Copy,Debug,Serialize)]pub struct Transform{pub a:f64,pub b:f64,pub tx:f64,pub ty:f64}
impl Transform{
 pub fn map(&self,p:P)->P{[self.a*p[0]-self.b*p[1]+self.tx,self.b*p[0]+self.a*p[1]+self.ty]}
 fn inverse(&self,p:P)->P{let x=p[0]-self.tx;let y=p[1]-self.ty;let d=self.a*self.a+self.b*self.b;[(self.a*x+self.b*y)/d,(-self.b*x+self.a*y)/d]}
}
#[derive(Clone,Debug,Serialize)]pub struct Point{pub before:P,pub after:P,pub error:f64}
#[derive(Clone,Debug,Serialize)]pub struct Surface{pub points:Vec<Point>,pub selected:usize,pub inliers:usize,pub transform:Option<Transform>,pub mask:Option<Vec<u8>>,pub state:&'static str,pub tested_patches:u64}
fn valid(w:usize,h:usize,a:&[u8])->bool{(16..=384).contains(&w)&&(16..=384).contains(&h)&&a.len()==w*h}
const R:usize=2;
fn sample(a:&[u8],w:usize,x:usize,y:usize)->[i32;25]{let mut p=[0;25];let mut k=0;for j in y-R..=y+R{for i in x-R..=x+R{p[k]=a[j*w+i]as i32;k+=1}}p}
fn texture(a:&[i32;25])->i32{let s:i32=a.iter().sum();let ss:i32=a.iter().map(|x|x*x).sum();25*ss-s*s}
fn best(a:&[u8],b:&[u8],w:usize,h:usize,x:usize,y:usize,radius:usize,tests:&mut u64)->Option<([usize;2],f64)>{
 let p=sample(a,w,x,y);if texture(&p)<25*25*36{return None}
 let mean=p.iter().sum::<i32>();let mut best=(i64::MAX,0,0);let mut second=i64::MAX;
 for yy in y.saturating_sub(radius).max(R)..=(y+radius).min(h-R-1){for xx in x.saturating_sub(radius).max(R)..=(x+radius).min(w-R-1){
 *tests+=1;let q=sample(b,w,xx,yy);let delta=mean-q.iter().sum::<i32>();
 // Mean-centered SSD avoids sensitivity to small constant luminance shifts.
 let mut e=0i64;for k in 0..25{let d=25*(p[k]-q[k])-delta;e+=(d as i64)*(d as i64);if e>second{break}}
 if e<best.0{second=best.0;best=(e,xx,yy)}else if e<second{second=e}
 }}
 let mse=best.0 as f64/(25.*625.);
 if mse>225.||best.0==second||(second!=i64::MAX&&best.0 as f64>0.80*second as f64){return None}
 Some(([best.1,best.2],mse.sqrt()))
}
// Small-object fallback; preserve the same ambiguity and photometric checks.
fn small_sample(a:&[u8],w:usize,x:usize,y:usize)->[i32;9]{std::array::from_fn(|k|a[(y+k/3-1)*w+x+k%3-1]as i32)}
fn small_texture(p:&[i32;9])->i32{9*p.iter().map(|x|x*x).sum::<i32>()-p.iter().sum::<i32>().pow(2)}
fn small_best(a:&[u8],b:&[u8],w:usize,h:usize,x:usize,y:usize,radius:usize,tests:&mut u64)->Option<([usize;2],f64)>{
 let p=small_sample(a,w,x,y);if small_texture(&p)<81*64{return None}
 let mean=p.iter().sum::<i32>();let mut best=(i64::MAX,0,0);let mut second=i64::MAX;
 for yy in y.saturating_sub(radius).max(1)..=(y+radius).min(h-2){for xx in x.saturating_sub(radius).max(1)..=(x+radius).min(w-2){
 *tests+=1;let q=small_sample(b,w,xx,yy);let delta=mean-q.iter().sum::<i32>();
 let mut e=0i64;for k in 0..9{let d=9*(p[k]-q[k])-delta;e+=(d as i64)*(d as i64);if e>second{break}}
 if e<best.0{second=best.0;best=(e,xx,yy)}else if e<second{second=e}
 }}
 let mse=best.0 as f64/729.;
 if mse>144.||best.0==second||(second!=i64::MAX&&best.0 as f64>0.65*second as f64){return None}Some(([best.1,best.2],mse.sqrt()))
}
fn pair(a:&Point,b:&Point)->Option<Transform>{
 let x=b.before[0]-a.before[0];let y=b.before[1]-a.before[1];let u=b.after[0]-a.after[0];let v=b.after[1]-a.after[1];let d=x*x+y*y;if d<25.{return None}
 let aa=(x*u+y*v)/d;let bb=(x*v-y*u)/d;let t=Transform{a:aa,b:bb,tx:a.after[0]-aa*a.before[0]+bb*a.before[1],ty:a.after[1]-bb*a.before[0]-aa*a.before[1]};let s=aa.hypot(bb);if !(0.80..=1.25).contains(&s)||bb.abs()>0.30{return None}Some(t)
}
fn residual(t:Transform,p:&Point)->f64{let q=t.map(p.before);(q[0]-p.after[0]).hypot(q[1]-p.after[1])}
fn fit(points:&[Point])->Option<(Transform,usize)>{
 if points.len()<6{return None}
 let mut best=None;let mut score=(0usize,f64::INFINITY);
 // <= 24 points, <= 276 hypotheses. Also evaluate median translation.
 let mut dx:Vec<_>=points.iter().map(|p|p.after[0]-p.before[0]).collect();let mut dy:Vec<_>=points.iter().map(|p|p.after[1]-p.before[1]).collect();
 dx.sort_by(f64::total_cmp);dy.sort_by(f64::total_cmp);let m=dx.len()/2;
 let mut candidates=vec![Transform{a:1.,b:0.,tx:dx[m],ty:dy[m]}];
 for i in 0..points.len(){for j in i+1..points.len(){if let Some(t)=pair(&points[i],&points[j]){candidates.push(t)}}}
 for t in candidates{let(mut n,mut e)=(0,0.);for p in points{let r=residual(t,p);if r<=1.5{n+=1;e+=r*r}}
 if n>score.0||(n==score.0&&e<score.1-1e-9){score=(n,e);best=Some(t)}}
 if score.0<6||score.0*100<65*points.len(){return None}
 let t=best?;let inliers:Vec<_>=points.iter().filter(|p|residual(t,p)<=1.5).collect();
 // Least squares refinement over inliers; fallback to selected hypothesis.
 let n=inliers.len()as f64;let mut a=[0.;2];let mut b=[0.;2];for p in &inliers{for k in 0..2{a[k]+=p.before[k]/n;b[k]+=p.after[k]/n}}
 let(mut d,mut u,mut v)=(0.,0.,0.);for p in &inliers{let x=p.before[0]-a[0];let y=p.before[1]-a[1];let xx=p.after[0]-b[0];let yy=p.after[1]-b[1];d+=x*x+y*y;u+=x*xx+y*yy;v+=x*yy-y*xx}
 if d<25.{return None}
 let aa=u/d;let bb=v/d;let q=Transform{a:aa,b:bb,tx:b[0]-aa*a[0]+bb*a[1],ty:b[1]-bb*a[0]-aa*a[1]};
 let k=points.iter().filter(|p|residual(q,p)<=1.5).count();let s=aa.hypot(bb);
 if k>=score.0&&(0.80..=1.25).contains(&s)&&bb.abs()<=0.30{Some((q,k))}else{Some((t,score.0))}
}
pub fn warp(mask:&[u8],w:usize,h:usize,t:Transform)->Result<Vec<u8>,String>{
 if !valid(w,h,mask)||mask.iter().any(|&v|v>1)||![t.a,t.b,t.tx,t.ty].iter().all(|v|v.is_finite())||!(0.80..=1.25).contains(&t.a.hypot(t.b)){return Err("warp contract".into())}
 let mut out=vec![0;mask.len()];for y in 0..h{for x in 0..w{let p=t.inverse([x as f64,y as f64]);let i=p[0].round();let j=p[1].round();if i>=0.&&j>=0.&&i<w as f64&&j<h as f64{out[y*w+x]=mask[j as usize*w+i as usize]}}}Ok(out)
}
#[derive(Clone)]pub struct Anchor{w:usize,h:usize,gray:Vec<u8>,mask:Vec<u8>,points:Vec<(usize,usize)>,original:usize,small:bool}
impl Anchor{
 pub fn prepare(a:&[u8],mask:&[u8],w:usize,h:usize)->Result<Self,String>{
 if !valid(w,h,a)||!valid(w,h,mask)||mask.iter().any(|&v|v>1){return Err("anchor contract".into())}
 let original=mask.iter().map(|&v|v as usize).sum::<usize>();if original==0{return Err("empty seed".into())}
 // Integral sums of intensity and square intensity, exact O(1) patch
 // texture instead of computing 25 samples at each candidate.
 let stride=w+1;let mut sum=vec![0u64;stride*(h+1)];let mut sq=sum.clone();
 for y in 0..h{let(mut a0,mut a1)=(0u64,0u64);for x in 0..w{let v=a[y*w+x]as u64;a0+=v;a1+=v*v;let i=(y+1)*stride+x+1;sum[i]=sum[i-stride]+a0;sq[i]=sq[i-stride]+a1}}
 let rect=|p:&[u64],x:usize,y:usize|{let l=x-R;let r=x+R+1;let t=y-R;let b=y+R+1;p[b*stride+r]+p[t*stride+l]-p[b*stride+l]-p[t*stride+r]};
 let mut points=vec![];
 for gy in 0..4{for gx in 0..6{let mut bestp=None;let mut strength=0;
 for y in (gy*h/4).max(R)..((gy+1)*h/4).min(h-R){for x in (gx*w/6).max(R)..((gx+1)*w/6).min(w-R){
 if mask[y*w+x]==0||mask[(y-R)*w+x-R]==0||mask[(y+R)*w+x+R]==0||mask[(y-R)*w+x+R]==0||mask[(y+R)*w+x-R]==0{continue}
 // Do not select patches that cross thin holes in the seed.
 if (y-R..=y+R).any(|j|(x-R..=x+R).any(|i|mask[j*w+i]==0)){continue}
 let v=rect(&sum,x,y);let q=25*rect(&sq,x,y)-v*v;if q>strength{strength=q;bestp=Some((x,y))}
 }}
 if let Some(p)=bestp{if strength>=25*25*36{points.push(p)}}
 }}
 Ok(Self{w,h,gray:a.to_vec(),mask:mask.to_vec(),points,original,small:false})
 }
 /// Local object-space point budget. Global frame tiles can leave small
 /// people with only one point. Restrict selection to the verified mask.
 pub fn prepare_dense(a:&[u8],mask:&[u8],w:usize,h:usize)->Result<Self,String>{
 let mut anchor=Self::prepare(a,mask,w,h)?;
 if anchor.points.len()>=12{return Ok(anchor)}
 let(mut l,mut t,mut r,mut b)=(w,h,0,0);for(i,&v)in mask.iter().enumerate(){if v!=0{l=l.min(i%w);t=t.min(i/w);r=r.max(i%w+1);b=b.max(i/w+1)}}
 let mut chosen=vec![];
 for radius in [2usize,1]{
 let mut candidates=vec![];
 for gy in 0..6{for gx in 0..4{
 let mut bestp=None;let mut score=0;
 for y in (t+gy*(b-t)/6).max(radius)..(t+(gy+1)*(b-t)/6).min(h-radius){
 for x in (l+gx*(r-l)/4).max(radius)..(l+(gx+1)*(r-l)/4).min(w-radius){
 if mask[y*w+x]==0||(y-radius..=y+radius).any(|j|(x-radius..=x+radius).any(|i|mask[j*w+i]==0)){continue}
 let v=if radius==2{let p=sample(a,w,x,y);texture(&p)/625}else{small_texture(&small_sample(a,w,x,y))/81};
 if v>score{score=v;bestp=Some((x,y))}
 }}
 if let Some((x,y))=bestp{if score>=if radius==2{36}else{64}{candidates.push((score,x,y))}}
 }}
 candidates.sort_unstable_by(|a,b|b.cmp(a));let mut points=Vec::<(usize,usize)>::new();
 for(_,x,y)in candidates{if points.iter().all(|&(u,v)|x.abs_diff(u).max(y.abs_diff(v))>=radius*2){points.push((x,y))}}
 if points.len()>chosen.len(){chosen=points;anchor.small=radius==1;}
 if chosen.len()>=12{break}
 }
 if chosen.len()>anchor.points.len(){anchor.points=chosen}else{anchor.small=false}
 Ok(anchor)
 }
 pub fn propagate_adaptive(&self,b:&[u8],radius:usize)->Result<(Surface,&'static str),String>{
 let mut s=self.propagate(b,radius)?;
 if s.points.len()>=6&&s.points.len()*100>=s.selected*50{
 if let Some(d)=crate::surface_deform::recover(&self.mask,self.w,self.h,&s.points,s.transform){
 s.mask=Some(d.mask);s.state="deformable_estimate";s.inliers=s.points.len();return Ok((s,d.model))
 }}
 Ok((s,"similarity"))
 }
 pub fn propagate(&self,b:&[u8],radius:usize)->Result<Surface,String>{
 let(w,h)=(self.w,self.h);let(a,mask)=(self.gray.as_slice(),self.mask.as_slice());let original=self.original;
 if !valid(w,h,b)||!(1..=12).contains(&radius){return Err("surface contract".into())}
 let mut points=vec![];let mut tests=0;let selected=self.points.len();
 let matcher=if self.small{small_best}else{best};
 for &(x,y) in &self.points{if let Some((p,e))=matcher(a,b,w,h,x,y,radius,&mut tests){if let Some((q,_))=matcher(b,a,w,h,p[0],p[1],radius,&mut tests){if x.abs_diff(q[0])<=1&&y.abs_diff(q[1])<=1{points.push(Point{before:[x as f64,y as f64],after:[p[0]as f64,p[1]as f64],error:e})}}}}
 let mut out=Surface{points,selected,inliers:0,transform:None,mask:None,state:"refresh_required",tested_patches:tests};
 if out.points.len()*100<selected*65{return Ok(out)}
 if let Some((t,n))=fit(&out.points){
 // Require 2D spread: reject collinear or concentrated support.
 let pts:Vec<_>=out.points.iter().filter(|p|residual(t,p)<=1.5).collect();let mut x0=f64::INFINITY;let mut x1=0f64;let mut y0=f64::INFINITY;let mut y1=0f64;
 for p in pts{x0=x0.min(p.before[0]);x1=x1.max(p.before[0]);y0=y0.min(p.before[1]);y1=y1.max(p.before[1]);}
 if x1-x0<5.||y1-y0<5.{return Ok(out)}
 let m=warp(mask,w,h,t)?;let count=m.iter().map(|&v|v as usize).sum::<usize>();
 let expected=original as f64*(t.a*t.a+t.b*t.b);
 if (count as f64)<0.85*expected||(count as f64)>1.15*expected{return Ok(out)}
 out.inliers=n;out.transform=Some(t);out.mask=Some(m);out.state="propagated_estimate";
 }Ok(out)
 }
}
pub fn track(a:&[u8],b:&[u8],mask:&[u8],w:usize,h:usize,radius:usize)->Result<Surface,String>{Anchor::prepare(a,mask,w,h)?.propagate(b,radius)}
#[cfg(test)]mod tests{use super::*;
 fn fixture()->(Vec<u8>,Vec<u8>,Vec<u8>,Vec<u8>){let(w,h)=(96,80);let(mut a,mut b,mut m,mut n)=(vec![0;w*h],vec![0;w*h],vec![0;w*h],vec![0;w*h]);let mut s=123u32;for y in 12..65{for x in 12..80{s=s.wrapping_mul(1664525).wrapping_add(1013904223);let p=(s>>24)as u8;a[y*w+x]=p;b[(y+3)*w+x+2]=p;m[y*w+x]=1;n[(y+3)*w+x+2]=1;}}(a,b,m,n)}
 #[test]fn translation_mask(){let(a,b,m,n)=fixture();let q=track(&a,&b,&m,96,80,5).unwrap();assert_eq!(q.mask.unwrap(),n);assert!(q.inliers>=6)}
 #[test]fn local_density_small_object(){let(w,h)=(192,144);let(mut a,mut b,mut m)=(vec![0;w*h],vec![0;w*h],vec![0;w*h]);let mut s=123u32;
 for y in 40..75{for x in 70..84{s=s.wrapping_mul(1664525).wrapping_add(1013904223);let p=(s>>24)as u8;a[y*w+x]=p;b[(y+1)*w+x+2]=p;m[y*w+x]=1;}}
 let old=Anchor::prepare(&a,&m,w,h).unwrap();let new=Anchor::prepare_dense(&a,&m,w,h).unwrap();assert!(new.points.len()>=6&&new.points.len()>old.points.len());
 let (r,_)=new.propagate_adaptive(&b,5).unwrap();assert!(r.mask.is_some());}
 #[test]fn textureless_requires_refresh(){let a=vec![0;96*80];let m=vec![1;96*80];assert!(track(&a,&a,&m,96,80,5).unwrap().mask.is_none())}
 #[test]fn invalid_mask(){let a=vec![0;96*80];let m=vec![2;96*80];assert!(track(&a,&a,&m,96,80,5).is_err())}
 #[test]fn similarity_fit(){let t=Transform{a:1.02,b:0.1,tx:2.,ty:-1.};let ps:Vec<_>=(0..12).map(|i|{let p=[(i%4)as f64*10.,(i/4)as f64*12.];Point{before:p,after:t.map(p),error:0.}}).collect();let(q,n)=fit(&ps).unwrap();assert_eq!(n,12);assert!((q.b-t.b).abs()<1e-9);}
}
