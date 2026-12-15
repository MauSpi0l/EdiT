//! Sparse block correspondences, bidirectional consistency and interpolated dense warp.
use crate::{compositor::Pixel, dissolve::sample, tracking::locate};
use douno_core::Result;
#[derive(Default)]
pub struct MotionGrid {
    pub key: Option<(u64, u64, u64)>,
    cols: usize,
    rows: usize,
    v: Vec<[f32; 3]>,
}
impl MotionGrid {
    pub fn estimate(
        &mut self,
        key: (u64, u64, u64),
        a: &[Pixel],
        b: &[Pixel],
        w: usize,
        h: usize,
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        self.key = None;
        let scale = (w.max(h) as f32 / 144.).max(1.);
        let (nx, ny) = ((w as f32 / scale) as usize, (h as f32 / scale) as usize);
        self.v.clear();
        if nx.min(ny) < 16 {
            self.key = Some(key);
            return Ok(());
        }
        let gray = |p: &[Pixel]| {
            (0..nx * ny)
                .map(|j| {
                    let rgb = p[(j / nx * h / ny) * w + (j % nx * w / nx)].rgb;
                    ((0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2])
                        .max(0.)
                        .sqrt()
                        * 255.) as u8
                })
                .collect::<Vec<_>>()
        };
        let (ga, gb) = (gray(a), gray(b));
        self.cols = nx / 8;
        self.rows = ny / 8;
        let mut good = 0;
        for j in 0..self.rows {
            if cancel() {
                return Err("Analysis cancelled".into());
            }
            for i in 0..self.cols {
                let (x, y) = (
                    (2 * i + 1) * nx / (2 * self.cols),
                    (2 * j + 1) * ny / (2 * self.rows),
                );
                let f = locate(&ga, &gb, nx, ny, x, y, 3, 6)?;
                let mut shift = [0.; 3];
                if f.accepted {
                    let back = locate(&gb, &ga, nx, ny, f.x, f.y, 3, 6)?;
                    if back.accepted && back.x.abs_diff(x) + back.y.abs_diff(y) <= 1 {
                        shift = [
                            (f.x as f32 - x as f32) / nx as f32,
                            (f.y as f32 - y as f32) / ny as f32,
                            1.,
                        ];
                        good += 1;
                    }
                }
                self.v.push(shift);
            }
        }
        if good * 4 < self.v.len() {
            self.v.clear();
        }
        self.key = Some(key);
        Ok(())
    }
    /// Interpolate a verified adjacent source pair. Low-confidence motion uses
    /// nearest-frame fallback rather than ghosting across a potential scene cut.
    pub fn interpolate(&mut self,key:(u64,u64,u64),a:&[Pixel],b:&[Pixel],
        w:usize,h:usize,fraction:f32,out:&mut [Pixel],cancel:&dyn Fn()->bool)->Result<bool>{
        let n=w.checked_mul(h).ok_or("Picture size overflow")?;
        if w==0||h==0||n>16_777_216||a.len()!=n||b.len()!=n||out.len()!=n
            ||!fraction.is_finite()||!(0.0..=1.0).contains(&fraction){
            return Err("Invalid interpolation input".into());
        }
        if cancel(){return Err("Interpolation cancelled".into());}
        out.copy_from_slice(if fraction<0.5{a}else{b});
        if fraction==0.||fraction==1.{return Ok(false);}
        if self.key!=Some(key){self.estimate(key,a,b,w,h,cancel)?;}
        if self.v.is_empty(){return Ok(false);}
        for (i,p) in out.iter_mut().enumerate(){
            if i%w==0&&cancel(){return Err("Interpolation cancelled".into());}
            *p=a[i].mix(b[i],fraction);
        }
        self.warp(a,b,w,h,fraction,out,cancel)?;
        Ok(true)
    }
    pub(super) fn advect(
        &self,
        a: &[Pixel],
        b: &[Pixel],
        w: usize,
        h: usize,
        refresh: f32,
        out: &mut [Pixel],
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        if self.v.is_empty() {
            for (p, q) in out.iter_mut().zip(b) {
                *p = p.mix(*q, refresh);
            }
            return Ok(());
        }
        self.remap(a, b, w, h, 1., Some(refresh), out, cancel)
    }
    pub fn warp(
        &self,
        a: &[Pixel],
        b: &[Pixel],
        w: usize,
        h: usize,
        e: f32,
        out: &mut [Pixel],
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        if self.v.is_empty() || e <= 0. || e >= 1. {
            return Ok(());
        }
        self.remap(a, b, w, h, e, None, out, cancel)
    }
    fn remap(
        &self,
        a: &[Pixel],
        b: &[Pixel],
        w: usize,
        h: usize,
        e: f32,
        refresh: Option<f32>,
        out: &mut [Pixel],
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        for (y, row) in out.chunks_mut(w).enumerate() {
            if cancel() {
                return Err("Morph cancelled".into());
            }
            for (x, d) in row.iter_mut().enumerate() {
                let u = (x as f32 + 0.5) / w as f32;
                let v = (y as f32 + 0.5) / h as f32;
                let xx = (u * self.cols as f32 - 0.5).clamp(0., (self.cols - 1) as f32);
                let yy = (v * self.rows as f32 - 0.5).clamp(0., (self.rows - 1) as f32);
                let i = xx as usize;
                let j = yy as usize;
                let at = |i: usize, j: usize| {
                    self.v[j.min(self.rows - 1) * self.cols + i.min(self.cols - 1)]
                };
                let interp = |k: usize| {
                    let line = |j| at(i, j)[k] * (1. - xx.fract()) + at(i + 1, j)[k] * xx.fract();
                    line(j) * (1. - yy.fract()) + line(j + 1) * yy.fract()
                };
                let (dx, dy, c) = (interp(0), interp(1), interp(2));
                if let Some(rate) = refresh {
                    let energy = (dx * w as f32).hypot(dy * h as f32);
                    let p = if c > 0. {
                        sample(a, w, h, u - dx * c, v - dy * c)
                    } else {
                        a[y * w + x]
                    };
                    *d = p.mix(b[y * w + x], rate / (1. + energy * c));
                    continue;
                }
                if c <= 0. {
                    continue;
                }
                let left = sample(a, w, h, u - e * dx, v - e * dy);
                let right = sample(b, w, h, u + (1. - e) * dx, v + (1. - e) * dy);
                *d = d.mix(left.mix(right, e), c);
            }
        }
        Ok(())
    }
}
#[test]
fn resolve_and_reject() {
    let (w, h) = (80, 64);
    let mut a = vec![Pixel::default(); w * h];
    let mut b = a.clone();
    for y in 0..h {
        for x in 0..w - 2 {
            let p = Pixel::from_straight([crate::dissolve::hash(3, x as i32, y as i32); 3], 1.);
            a[y * w + x] = p;
            b[y * w + x + 2] = p;
        }
    }
    let mut m = MotionGrid::default();
    m.estimate((1, 2, 4), &a, &b, w, h, &|| false).unwrap();
    assert!(m.v.iter().any(|v| v[0] == 2. / w as f32));
    b.fill(Pixel::default());
    m.estimate((1, 3, 4), &a, &b, w, h, &|| false).unwrap();
    assert!(m.v.is_empty());
}

#[test]
fn interpolation_contract(){
    let mut m=MotionGrid::default();
    let a=vec![Pixel::from_straight([0.2;3],1.);64*64];
    let b=vec![Pixel::from_straight([0.8;3],1.);64*64];
    let mut out=a.clone();
    assert!(!m.interpolate((1,2,3),&a,&b,64,64,1.,&mut out,&||false).unwrap());
    assert_eq!(out[0].rgb,b[0].rgb);
    assert!(m.interpolate((1,2,3),&a,&b,64,64,f32::NAN,&mut out,&||false).is_err());
    assert!(m.interpolate((1,2,3),&a,&b,64,64,0.5,&mut out,&||true).is_err());
}
