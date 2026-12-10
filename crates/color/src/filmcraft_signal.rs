//! Upstream MIT adaptation: https://github.com/storytold/filmcraft/blob/f48aad3fa0dbcf6eb4c7a78ceb76128d814a74cc/crates/color/src/lib.rs
//! Source blob: e3ca8935f9b8c7972c9a4fde575e76b7a069eb43.
//! EdiT changes: explicit validation, separate API; no default renderer change.
/*
MIT License

Copyright (c) 2026 ArtCraft Team and the FilmCraft contributors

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

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Matrix { Bt601, Bt709, Bt2020Ncl }
impl Matrix { pub fn kr_kb(self)->(f32,f32){match self{Self::Bt601=>(0.299,0.114),Self::Bt709=>(0.2126,0.0722),Self::Bt2020Ncl=>(0.2627,0.0593)}} }
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum Range { Limited, Full }
/// Convert normalised Y'CbCr (Y in 0..1, Cb/Cr in -0.5..0.5) to non-linear R'G'B'.
#[inline]
pub fn ycbcr_to_rgb(y: f32, cb: f32, cr: f32, m: Matrix) -> [f32; 3] {
    let (kr, kb) = m.kr_kb();
    let kg = 1.0 - kr - kb;
    let r = y + 2.0 * (1.0 - kr) * cr;
    let b = y + 2.0 * (1.0 - kb) * cb;
    let g = (y - kr * r - kb * b) / kg;
    [r, g, b]
}

/// Convert non-linear R'G'B' to normalised Y'CbCr.
#[inline]
pub fn rgb_to_ycbcr(r: f32, g: f32, b: f32, m: Matrix) -> [f32; 3] {
    let (kr, kb) = m.kr_kb();
    let kg = 1.0 - kr - kb;
    let y = kr * r + kg * g + kb * b;
    [y, (b - y) / (2.0 * (1.0 - kb)), (r - y) / (2.0 * (1.0 - kr))]
}
/// Normalise an integer code value to (Y 0..1, C -0.5..0.5) given bit depth and range.
#[inline]
fn normalize_y(v: u32, bits: u32, range: Range) -> f32 {
    let scale = (1u32 << (bits - 8)) as f32;
    match range {
        Range::Limited => (v as f32 - 16.0 * scale) / (219.0 * scale),
        Range::Full => v as f32 / ((1u32 << bits) - 1) as f32,
    }
}
#[inline]
fn normalize_c(v: u32, bits: u32, range: Range) -> f32 {
    let scale = (1u32 << (bits - 8)) as f32;
    match range {
        Range::Limited => (v as f32 - 128.0 * scale) / (224.0 * scale),
        Range::Full => (v as f32 - (1u32 << (bits - 1)) as f32) / ((1u32 << bits) - 1) as f32,
    }
}
/// SMPTE ST 2084 EOTF, output normalised to 10 000 nits = 1.0.
fn pq_eotf(e: f32) -> f32 {
    let (m1, m2) = (0.159_301_76_f32, 78.84375_f32);
    let (c1, c2, c3) = (0.835_937_5_f32, 18.851_563_f32, 18.6875_f32);
    let p = e.max(0.0).powf(1.0 / m2);
    ((p - c1).max(0.0) / (c2 - c3 * p)).powf(1.0 / m1)
}
fn pq_inverse_eotf(y: f32) -> f32 {
    let (m1, m2) = (0.159_301_76_f32, 78.84375_f32);
    let (c1, c2, c3) = (0.835_937_5_f32, 18.851_563_f32, 18.6875_f32);
    let p = y.max(0.0).powf(m1);
    ((c1 + c2 * p) / (1.0 + c3 * p)).powf(m2)
}
fn hlg_oetf(l: f32) -> f32 {
    let (a, b, c) = (0.178_832_77_f32, 0.284_668_92_f32, 0.559_910_7_f32);
    if l <= 1.0 / 12.0 { (3.0 * l.max(0.0)).sqrt() } else { a * (12.0 * l - b).ln() + c }
}
fn hlg_inverse_oetf(e: f32) -> f32 {
    let (a, b, c) = (0.178_832_77_f32, 0.284_668_92_f32, 0.559_910_7_f32);
    if e <= 0.5 { e * e / 3.0 } else { (((e - c) / a).exp() + b) / 12.0 }
}
/// RGB (0..1) → HSL (h in 0..1).
fn rgb_to_hsl(r: f32, g: f32, b: f32) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if (max - min).abs() < 1e-7 {
        return [0.0, 0.0, l];
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h / 6.0, s, l]
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    if s <= 0.0 {
        return [l, l, l];
    }
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let f = |mut t: f32| {
        t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    [f(h + 1.0 / 3.0), f(h), f(h - 1.0 / 3.0)]
}
/// Explicit encoded YCbCr -> encoded RGB. Preserves headroom, no implicit transfer or gamut.
pub fn decode_codes(y:u32,cb:u32,cr:u32,bits:u32,range:Range,matrix:Matrix)->Option<[f32;3]>{
    if !(8..=16).contains(&bits){return None}
    let max=(1u32<<bits)-1;
    if [y,cb,cr].iter().any(|v|*v>max){return None}
    Some(ycbcr_to_rgb(normalize_y(y,bits,range),normalize_c(cb,bits,range),normalize_c(cr,bits,range),matrix))
}
/// PQ is absolute nits, HLG is scene-relative. Do not interchange the units.
pub fn pq_to_nits(v:f32)->Option<f32>{(0.0..=1.0).contains(&v).then(||pq_eotf(v)*10_000.0)}
pub fn nits_to_pq(v:f32)->Option<f32>{(0.0..=10_000.0).contains(&v).then(||pq_inverse_eotf(v/10_000.0))}
pub fn hlg_to_scene(v:f32)->Option<f32>{(0.0..=1.0).contains(&v).then(||hlg_inverse_oetf(v))}
pub fn scene_to_hlg(v:f32)->Option<f32>{(0.0..=1.0).contains(&v).then(||hlg_oetf(v))}
pub fn to_hsl(rgb:[f32;3])->Option<[f32;3]>{rgb.iter().all(|v|(0.0..=1.0).contains(v)).then(||rgb_to_hsl(rgb[0],rgb[1],rgb[2]))}
pub fn from_hsl(hsl:[f32;3])->Option<[f32;3]>{hsl.iter().all(|v|(0.0..=1.0).contains(v)).then(||hsl_to_rgb(hsl[0],hsl[1],hsl[2]))}
#[cfg(test)]
mod tests{
 use super::*;
 #[test]fn code_levels(){for bits in [8,10,12,16]{let k=1<<(bits-8);for m in [Matrix::Bt601,Matrix::Bt709,Matrix::Bt2020Ncl]{assert_eq!(decode_codes(16*k,128*k,128*k,bits,Range::Limited,m),Some([0.;3]));for v in decode_codes(235*k,128*k,128*k,bits,Range::Limited,m).unwrap(){assert!((v-1.).abs()<1e-6)}}}assert!(decode_codes(0,0,0,7,Range::Full,Matrix::Bt709).is_none());assert!(decode_codes(256,0,0,8,Range::Full,Matrix::Bt709).is_none());}
 #[test]fn roundtrip(){for m in [Matrix::Bt601,Matrix::Bt709,Matrix::Bt2020Ncl]{let x=[0.8,0.3,0.1];let y=rgb_to_ycbcr(x[0],x[1],x[2],m);let z=ycbcr_to_rgb(y[0],y[1],y[2],m);for i in 0..3{assert!((z[i]-x[i]).abs()<1e-6)}}}
 #[test]fn hdr_units(){for n in [0.,100.,203.,1000.,4000.,10000.]{let q=nits_to_pq(n).unwrap();let back=pq_to_nits(q).unwrap();assert!((back-n).abs()<n*0.001+0.01)}for s in [0.,0.02,0.18,0.5,1.]{assert!((hlg_to_scene(scene_to_hlg(s).unwrap()).unwrap()-s).abs()<1e-5)}assert!(pq_to_nits(f32::NAN).is_none());}
 #[test]fn hue_roundtrip(){let a=[0.2,0.6,0.9];let b=from_hsl(to_hsl(a).unwrap()).unwrap();for i in 0..3{assert!((a[i]-b[i]).abs()<1e-5)}}
}
