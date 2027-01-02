//! Independent normalized geometry and animation primitives; no dependencies.
/// Cubic Bezier timing curve, inverting x by bisection. x controls must be in [0,1].
pub fn ease(t: f32, controls: [f32; 4]) -> f32 {
    let t = t.clamp(0., 1.);
    if t == 0. || t == 1. { return t; }
    let curve = |u: f32, a: f32, b: f32| { let v = 1. - u; 3.*v*v*u*a + 3.*v*u*u*b + u*u*u };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..24 { let u = (lo+hi)*0.5; if curve(u, controls[0], controls[2]) < t { lo=u; } else { hi=u; } }
    curve((lo+hi)*0.5, controls[1], controls[3])
}
/// Inverse 2-D transform, with all coordinates expressed in canvas-height units.
pub fn local(p: [f32;2], center: [f32;2], size: [f32;2], degrees: f32) -> [f32;2] {
    let (s,c)=degrees.to_radians().sin_cos(); let x=p[0]-center[0]; let y=p[1]-center[1];
    [(c*x+s*y)/size[0],(-s*x+c*y)/size[1]]
}
/// Signed distance to a rounded rectangle with half extents 0.5.
pub fn rounded_box(p: [f32;2], radius: f32) -> f32 {
    let r=radius.clamp(0.,0.5); let q=[p[0].abs()-0.5+r,p[1].abs()-0.5+r];
    q[0].max(0.).hypot(q[1].max(0.))+q[0].max(q[1]).min(0.)-r
}
pub fn ellipse(p: [f32;2]) -> f32 { p[0].hypot(p[1])-0.5 }
/// Distance to a closed segment, including the degenerate point case.
pub fn segment(p:[f32;2], a:[f32;2], b:[f32;2]) -> f32 {
    let d=[b[0]-a[0],b[1]-a[1]]; let q=[p[0]-a[0],p[1]-a[1]];
    let n=d[0]*d[0]+d[1]*d[1]; let t=if n>0. { ((q[0]*d[0]+q[1]*d[1])/n).clamp(0.,1.) } else {0.};
    (q[0]-t*d[0]).hypot(q[1]-t*d[1])
}
/// Premultiplied linear RGBA source-over.
pub fn over(src:[f32;4], dst:[f32;4])->[f32;4] { std::array::from_fn(|i|src[i]+dst[i]*(1.-src[3])) }
// Tono/saturación/color/luminosidad: misma matemática que el blend
// del plano (linear-render layer_fx::blend, W3C HSL con lum
// 0.3/0.59/0.11 y recorte de ClipColor vía set_lum). Copiada exacta
// porque motion-graphics no puede depender de linear-render (la
// dependencia va al revés); la paridad se mide en linear-render
// contra Pixel::over.
fn lum(c:[f32;3])->f32{0.3*c[0]+0.59*c[1]+0.11*c[2]}
fn span(c:[f32;3])->(f32,f32){(c[0].min(c[1]).min(c[2]),c[0].max(c[1]).max(c[2]))}
fn sat(c:[f32;3],s:[f32;3])->[f32;3]{let(a,b)=span(c);let(x,y)=span(s);if a==b{[0.;3]}else{c.map(|v|(v-a)*(y-x)/(b-a))}}
fn set_lum(c:[f32;3],l:f32)->[f32;3]{let delta=l-lum(c);let c=c.map(|v|v+delta);let(a,b)=span(c);let mut scale=1f32;if a<0.&&a<l{scale=scale.min(l/(l-a))}if b>1.&&b>l{scale=scale.min((1.-l)/(b-l))}c.map(|v|l+(v-l)*scale)}
/// W3C blend of premultiplied src over dst; Normal is exactly `over`.
/// Same algebra as the clip compositor (linear-render Pixel::over).
pub fn blend_over(mode:crate::Blend,src:[f32;4],dst:[f32;4])->[f32;4]{
 if src[3]<=0.{return dst}
 if mode==crate::Blend::Normal{return over(src,dst)}
 let s:[f32;3]=std::array::from_fn(|i|src[i]/src[3]);
 let d=if dst[3]>0.{std::array::from_fn(|i|dst[i]/dst[3])}else{[0.;3]};
 let b:[f32;3]=match mode{
  crate::Blend::Hue=>set_lum(sat(s,d),lum(d)),
  crate::Blend::Saturation=>set_lum(sat(d,s),lum(d)),
  crate::Blend::Color=>set_lum(s,lum(d)),
  crate::Blend::Luminosity=>set_lum(d,lum(s)),
  _=>std::array::from_fn(|i|{let(a,c)=(s[i],d[i]);match mode{
   crate::Blend::Multiply=>a*c,
   crate::Blend::Screen=>1.-(1.-a)*(1.-c),
   crate::Blend::Overlay=>if c<=0.5{2.*a*c}else{1.-2.*(1.-a)*(1.-c)},
   crate::Blend::Add=>(a+c).min(1.),
   crate::Blend::Difference=>(a-c).abs(),
   crate::Blend::Darken=>a.min(c),
   crate::Blend::Lighten=>a.max(c),
   _=>a,
  }}),
 };
 let mut out=[0.;4];
 for i in 0..3{out[i]=(1.-dst[3])*src[i]+(1.-src[3])*dst[i]+src[3]*dst[3]*b[i];}
 out[3]=src[3]+dst[3]*(1.-src[3]);
 out
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn timing() { assert_eq!(ease(0.,[0.42,0.,0.58,1.]),0.);assert_eq!(ease(1.,[0.42,0.,0.58,1.]),1.);for i in 0..101 {let t=i as f32/100.;assert!((ease(t,[0.,0.,1.,1.])-t).abs()<1e-6);}}
    #[test] fn shapes() {assert!(rounded_box([0.,0.],0.1)<0.);assert!(rounded_box([0.5,0.5],0.1)>0.);assert_eq!(ellipse([0.5,0.]),0.);assert_eq!(segment([0.,1.],[0.,0.],[1.,0.]),1.);}
    #[test] fn rotation() {let q=local([0.,1.],[0.,0.],[2.,1.],90.);assert!((q[0]-0.5).abs()<1e-6&&q[1].abs()<1e-6);}
    #[test] fn alpha() {assert_eq!(over([0.5,0.,0.,0.5],[0.,0.,1.,1.]),[0.5,0.,0.5,1.]);}
}
