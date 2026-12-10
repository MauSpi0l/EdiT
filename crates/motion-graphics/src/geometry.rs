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
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn timing() { assert_eq!(ease(0.,[0.42,0.,0.58,1.]),0.);assert_eq!(ease(1.,[0.42,0.,0.58,1.]),1.);for i in 0..101 {let t=i as f32/100.;assert!((ease(t,[0.,0.,1.,1.])-t).abs()<1e-6);}}
    #[test] fn shapes() {assert!(rounded_box([0.,0.],0.1)<0.);assert!(rounded_box([0.5,0.5],0.1)>0.);assert_eq!(ellipse([0.5,0.]),0.);assert_eq!(segment([0.,1.],[0.,0.],[1.,0.]),1.);}
    #[test] fn rotation() {let q=local([0.,1.],[0.,0.],[2.,1.],90.);assert!((q[0]-0.5).abs()<1e-6&&q[1].abs()<1e-6);}
    #[test] fn alpha() {assert_eq!(over([0.5,0.,0.,0.5],[0.,0.,1.,1.]),[0.5,0.,0.5,1.]);}
}
