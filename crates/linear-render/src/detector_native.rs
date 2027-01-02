//! T04 independent CPU tensor preparation and bounded raw-head decode.
//! Standalone std-only cdylib or native Rust module. No ONNX weights changed.
//! RGB -> BGR CHW float32, top-left letterbox; bilinear candidate is not
//! assumed bit-identical to OpenCV INTER_LINEAR. Gate on paired evidence.
const SIDE:usize=416;
const PLANE:usize=SIDE*SIDE;
pub const TENSOR:usize=3*PLANE;
pub const HEAD:usize=3549*85;
pub const OUT:usize=24*6;
fn dims(w:usize,h:usize)->bool{(3..=768).contains(&w)&&(3..=768).contains(&h)}
fn ratio(w:usize,h:usize)->f64{(SIDE as f64/w as f64).min(SIDE as f64/h as f64)}
/// Exact packing from an already resized BGR u8 raster. Only resizing may
/// remain external in the compatibility route. No interleaved letterbox.
pub fn pack_bgr(bgr:&[u8],w:usize,h:usize,out:&mut[f32])->Result<(),&'static str>{
 if w==0||h==0||w>SIDE||h>SIDE||bgr.len()!=w*h*3||out.len()!=TENSOR{return Err("pack shape")}
 out.fill(114.);let (b,rest)=out.split_at_mut(PLANE);let(g,r)=rest.split_at_mut(PLANE);
 for (y,row) in bgr.chunks_exact(w*3).enumerate(){for(x,p)in row.chunks_exact(3).enumerate(){let i=y*SIDE+x;b[i]=p[0]as f32;g[i]=p[1]as f32;r[i]=p[2]as f32;}}Ok(())
}
fn axis(src:usize,dst:usize)->Vec<(usize,usize,u32)>{
 (0..dst).map(|i|{let p=((i as f64+0.5)*src as f64/dst as f64-0.5).clamp(0.,(src-1)as f64);
 let a=p.floor()as usize;let b=(a+1).min(src-1);(a,b,((p-a as f64)*2048.).round()as u32)}).collect()
}
pub fn prepare(rgb:&[u8],w:usize,h:usize,out:&mut[f32])->Result<f64,&'static str>{
 if !dims(w,h)||rgb.len()!=w*h*3||out.len()!=TENSOR{return Err("shape")}
 let r=ratio(w,h);let nw=((w as f64*r)as usize).max(1);let nh=((h as f64*r)as usize).max(1);
 if nw>SIDE||nh>SIDE{return Err("letterbox")}
 out.fill(114.);let xs=axis(w,nw);let ys=axis(h,nh);
 let (b,rest)=out.split_at_mut(PLANE);let(g,red)=rest.split_at_mut(PLANE);
 for (y,&(y0,y1,fy)) in ys.iter().enumerate(){for (x,&(x0,x1,fx)) in xs.iter().enumerate(){
 let a=(y0*w+x0)*3;let c=(y0*w+x1)*3;let d=(y1*w+x0)*3;let e=(y1*w+x1)*3;
 let sample=|k:usize|{let t=rgb[a+k]as u32*(2048-fx)+rgb[c+k]as u32*fx;let v=rgb[d+k]as u32*(2048-fx)+rgb[e+k]as u32*fx;
 ((t*(2048-fy)+v*fy+(1<<21))>>22)as f32};
 let i=y*SIDE+x;b[i]=sample(2);g[i]=sample(1);red[i]=sample(0);
 }}Ok(r)
}
/// T05 staged fixed-point interpolation. Match legacy u8 resize's
/// two-stage truncation on the verified CPU path; do not assume parity
/// across other OpenCV versions or hardware. T04 prepare remains intact.
pub fn prepare_staged(rgb:&[u8],w:usize,h:usize,out:&mut[f32])->Result<f64,&'static str>{
 if !dims(w,h)||rgb.len()!=w*h*3||out.len()!=TENSOR{return Err("shape")}
 let r=ratio(w,h);let nw=((w as f64*r)as usize).max(1);let nh=((h as f64*r)as usize).max(1);
 if nw>SIDE||nh>SIDE{return Err("letterbox")}
 let axis2=|s:usize,d:usize|->Vec<(usize,usize,u32,u32)>{
 (0..d).map(|i|{let p=((i as f64+0.5)*s as f64/d as f64-0.5)as f32;let j=p.floor()as isize;let f=p-j as f32;
 (j.clamp(0,s as isize-1)as usize,(j+1).clamp(0,s as isize-1)as usize,((1.-f)*2048.).round_ties_even()as u32,(f*2048.).round_ties_even()as u32)}).collect()};
 let xs=axis2(w,nw);let ys=axis2(h,nh);
 let (b,rest)=out.split_at_mut(PLANE);let(g,red)=rest.split_at_mut(PLANE);
 for plane in [&mut *b,&mut *g,&mut *red]{plane[nh*SIDE..].fill(114.);for row in plane[..nh*SIDE].chunks_exact_mut(SIDE){row[nw..].fill(114.);}}
 let(mut a,mut c)=(vec![[0u32;3];nw],vec![[0u32;3];nw]);let(mut ia,mut ic)=(usize::MAX,usize::MAX);
 let horizontal=|row:usize,dst:&mut[[u32;3]]|{for(x,&(l,h,al,ah))in xs.iter().enumerate(){let p=(row*w+l)*3;let q=(row*w+h)*3;
 for k in 0..3{dst[x][k]=(rgb[p+k]as u32*al+rgb[q+k]as u32*ah)>>4;}}};
 for(y,&(y0,y1,bl,bh))in ys.iter().enumerate(){
 if ia!=y0{if ic==y0{std::mem::swap(&mut a,&mut c);std::mem::swap(&mut ia,&mut ic)}else{horizontal(y0,&mut a);ia=y0;}}
 if ic!=y1{if ia==y1{c.copy_from_slice(&a)}else{horizontal(y1,&mut c)}ic=y1;}
 for x in 0..nw{let calc=|k:usize|((((a[x][k]*bl)>>16)+((c[x][k]*bh)>>16)+2)>>2)as f32;let i=y*SIDE+x;
 b[i]=calc(2);g[i]=calc(1);red[i]=calc(0);}
 }Ok(r)
}
#[derive(Clone,Copy,Debug)]
pub struct Candidate{pub bbox:[f64;4],pub class_id:usize,pub confidence:f64}
fn iou(a:[f64;4],b:[f64;4])->f64{
 let q=((a[0]+a[2]).min(b[0]+b[2])-a[0].max(b[0])).max(0.)*((a[1]+a[3]).min(b[1]+b[3])-a[1].max(b[1])).max(0.);
 q/(a[2]*a[3]+b[2]*b[3]-q).max(1e-9)
}
fn grid(i:usize)->(f64,f64,f64){
 let(k,n,s)=if i<2704{(i,52,8)}else if i<3380{(i-2704,26,16)}else{(i-3380,13,32)};
 ((k%n)as f64,(k/n)as f64,s as f64)
}
fn valid_probabilities_scalar(a:&[f32])->bool{a.iter().all(|v|v.is_finite()&&*v>=0.&&(*v as f64)<=1.00001)}
fn valid_probabilities(a:&[f32])->bool{
 #[cfg(target_arch="x86_64")]{
 use std::arch::x86_64::*;
 // Largest f32 not exceeding the original f64 probability ceiling.
 let mut limit=1.00001f32;if (limit as f64)>1.00001{limit=f32::from_bits(limit.to_bits()-1)}
 let mut c=a.chunks_exact(4);
 // SSE2 is baseline on x86_64. Ordered comparisons reject NaN and infinity.
 unsafe{let lo=_mm_setzero_ps();let hi=_mm_set1_ps(limit);
 for v in &mut c{let x=_mm_loadu_ps(v.as_ptr());if _mm_movemask_ps(_mm_and_ps(_mm_cmpge_ps(x,lo),_mm_cmple_ps(x,hi)))!=15{return false}}}
 return valid_probabilities_scalar(c.remainder());
 }
 #[cfg(not(target_arch="x86_64"))]{valid_probabilities_scalar(a)}
}
pub fn decode(raw:&[f32],w:usize,h:usize,r:f64,threshold:f64)->Result<Vec<Candidate>,&'static str>{
 if !dims(w,h)||raw.len()!=HEAD||!r.is_finite()||(r-ratio(w,h)).abs()>1e-12||!(0.10..=1.).contains(&threshold){return Err("shape or threshold")}
 let mut ranked=Vec::with_capacity(512);
 for(i,row)in raw.chunks_exact(85).enumerate(){
 if row[..4].iter().any(|v|!v.is_finite())||!valid_probabilities(&row[4..]){return Err("raw head")}
 // Validate every value, but skip class argmax and exponentials when
 // objectness times the maximum possible class score cannot pass.
 let obj=row[4]as f64;if obj*1.00001<threshold{continue}
 let mut cls=0;let mut best=row[5];for(k,&v)in row[6..].iter().enumerate(){if v>best{cls=k+1;best=v}}
 let score=obj*best as f64;if score>=threshold{ranked.push((score,i,cls))}
 }
 ranked.sort_unstable_by(|a,b|b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
 let mut result:Vec<Candidate>=Vec::with_capacity(24);
 for(score,i,cls)in ranked.into_iter().take(512){let p=&raw[i*85..i*85+4];let(gx,gy,s)=grid(i);
 let x=(p[0]as f64+gx)*s/r;let y=(p[1]as f64+gy)*s/r;let bw=(p[2]as f64).clamp(-20.,12.).exp()*s/r;let bh=(p[3]as f64).clamp(-20.,12.).exp()*s/r;
 let a=(x-bw/2.).clamp(0.,w as f64);let b=(y-bh/2.).clamp(0.,h as f64);let c=(x+bw/2.).clamp(0.,w as f64);let d=(y+bh/2.).clamp(0.,h as f64);
 if c-a<1.||d-b<1.{continue}
 let bbox=[a/w as f64,b/h as f64,(c-a)/w as f64,(d-b)/h as f64];
 if result.iter().any(|q|q.class_id==cls&&iou(q.bbox,bbox)>=0.45){continue}
 result.push(Candidate{bbox,class_id:cls,confidence:score});if result.len()==24{break}
 }Ok(result)
}
// FFI contract: caller owns non-overlapping, aligned buffers of specified
// lengths for duration of call. No raw pointers retained. Status negative on
// invalid inputs. Only trusted in-process callers, not a sandbox boundary.
#[unsafe(no_mangle)]pub extern "C" fn edit_detector_abi()->u32{2}
#[unsafe(no_mangle)]pub unsafe extern "C" fn edit_prepare_staged(rgb:*const u8,len:usize,w:usize,h:usize,out:*mut f32,n:usize)->i32{
 if !dims(w,h)||len!=w*h*3||n!=TENSOR||rgb.is_null()||out.is_null()||(out as usize)%4!=0{return -1}
 let a=unsafe{std::slice::from_raw_parts(rgb,len)};let b=unsafe{std::slice::from_raw_parts_mut(out,n)};
 if prepare_staged(a,w,h,b).is_ok(){0}else{-2}
}
#[unsafe(no_mangle)]pub unsafe extern "C" fn edit_pack(bgr:*const u8,len:usize,w:usize,h:usize,out:*mut f32,n:usize)->i32{
 if w==0||h==0||w>SIDE||h>SIDE||len!=w*h*3||n!=TENSOR||bgr.is_null()||out.is_null()||(out as usize)%4!=0{return -1}
 let a=unsafe{std::slice::from_raw_parts(bgr,len)};let b=unsafe{std::slice::from_raw_parts_mut(out,n)};
 if pack_bgr(a,w,h,b).is_ok(){0}else{-2}
}
#[unsafe(no_mangle)]pub unsafe extern "C" fn edit_prepare(rgb:*const u8,len:usize,w:usize,h:usize,out:*mut f32,n:usize)->i32{
 if !dims(w,h)||len!=w*h*3||n!=TENSOR||rgb.is_null()||out.is_null()||(out as usize)%4!=0{return -1}
 let a=unsafe{std::slice::from_raw_parts(rgb,len)};let b=unsafe{std::slice::from_raw_parts_mut(out,n)};
 if prepare(a,w,h,b).is_ok(){0}else{-2}
}
#[unsafe(no_mangle)]pub unsafe extern "C" fn edit_decode(raw:*const f32,len:usize,w:usize,h:usize,r:f64,t:f64,out:*mut f64,n:usize)->i32{
 if len!=HEAD||n!=OUT||raw.is_null()||out.is_null()||(raw as usize)%4!=0||(out as usize)%8!=0{return -1}
 let a=unsafe{std::slice::from_raw_parts(raw,len)};let b=unsafe{std::slice::from_raw_parts_mut(out,n)};
 match decode(a,w,h,r,t){Ok(q)=>{for(i,c)in q.iter().enumerate(){b[i*6..i*6+4].copy_from_slice(&c.bbox);b[i*6+4]=c.class_id as f64;b[i*6+5]=c.confidence}q.len()as i32},Err(_)=>-2}
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn channel_order_and_padding(){let rgb=[10,20,30].repeat(3*6);let mut x=vec![0.;TENSOR];assert!(prepare(&rgb,6,3,&mut x).is_ok());assert_eq!([x[0],x[PLANE],x[2*PLANE]],[30.,20.,10.]);assert_eq!(x[PLANE-1],114.);}
 #[test]fn pack_exact(){let a=[7,8,9,10,11,12];let mut o=vec![0.;TENSOR];pack_bgr(&a,2,1,&mut o).unwrap();assert_eq!(&o[..3],&[7.,10.,114.]);assert_eq!(&o[PLANE..PLANE+3],&[8.,11.,114.]);assert_eq!(&o[2*PLANE..2*PLANE+3],&[9.,12.,114.]);}
 #[test]fn dimensions(){assert!(prepare(&[],usize::MAX,5,&mut[]).is_err());assert!(decode(&[],4,4,104.,0.1).is_err());}
 #[test]fn decode_valid_and_reject_invalid(){let mut a=vec![0.;HEAD];let i=10*52+10;let p=&mut a[i*85..(i+1)*85];p[2]=2.;p[3]=2.;p[4]=0.9;p[5]=0.8;
 let q=decode(&a,192,144,ratio(192,144),0.1).unwrap();assert_eq!(q.len(),1);assert_eq!(q[0].class_id,0);assert!((q[0].confidence-0.72).abs()<1e-6);
 a[HEAD-1]=f32::NAN;assert!(decode(&a,192,144,ratio(192,144),0.1).is_err());}
 #[test]fn probability_simd_matches_scalar(){let mut a=vec![0.5;81];for i in 0..81{for v in [f32::NAN,f32::INFINITY,f32::NEG_INFINITY,-0.001,-0.,0.,1.,1.00001,f32::from_bits(1.00001f32.to_bits()-1)]{a[i]=v;assert_eq!(valid_probabilities(&a),valid_probabilities_scalar(&a));a[i]=0.5}}}
 #[test]fn staged_constant_and_padding(){let mut x=vec![f32::NAN;TENSOR];prepare_staged(&[17,91,223].repeat(192*144),192,144,&mut x).unwrap();assert_eq!([x[0],x[PLANE],x[2*PLANE]],[223.,91.,17.]);assert_eq!(x[PLANE-1],114.);assert!(x.iter().all(|v|v.is_finite()));}
 #[test]fn grid_boundaries(){assert_eq!(grid(2703),(51.,51.,8.));assert_eq!(grid(2704),(0.,0.,16.));assert_eq!(grid(3380),(0.,0.,32.));assert_eq!(grid(3548),(12.,12.,32.));}
}
