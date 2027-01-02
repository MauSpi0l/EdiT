//! Integer clip controls shared by journal and renderer. No intermediate frame.
use super::compositor::{Blend, Ease};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Matte {
    pub key: Option<[u8; 3]>,
    pub threshold: u16,
    pub softness: u16,
    pub invert: bool,
    pub despill: u16,
}
impl Matte {
    fn cbcr([r, g, b]: [f32; 3]) -> [f32; 2] {
        let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        [(b - y) / 1.8556, (r - y) / 1.5748]
    }
    pub fn prepare(self) -> impl Fn([f32; 3]) -> ([f32; 3], f32) {
        let target = self
            .key
            .map(|c| c.map(|x| super::compositor::decode_srgb(x as f32 / 255.)));
        let chroma = target.map(Self::cbcr);
        let edge = self.threshold as f32 / 1000.;
        let width = self.softness as f32 / 1000.;
        move |mut rgb| {
            let d = if let Some([a, b]) = chroma {
                let [x, y] = Self::cbcr(rgb);
                ((x - a).powi(2) + (y - b).powi(2)).sqrt()
            } else {
                0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
            };
            let t = if width == 0. {
                f32::from(d > edge)
            } else {
                ((d - edge) / width).clamp(0., 1.)
            };
            let a = t * t * (3. - 2. * t);
            if let Some(c) = target {
                if self.despill > 0 && !self.invert {
                    for i in 0..3 {
                        let j = (i + 1) % 3;
                        let k = (i + 2) % 3;
                        if c[i] > c[j].max(c[k]) {
                            rgb[i] -= (rgb[i] - rgb[j].max(rgb[k])).max(0.)
                                * (1. - a)
                                * self.despill as f32
                                / 1000.;
                        }
                    }
                }
            }
            (rgb, if self.invert { 1. - a } else { a })
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lens {
    pub radial: [i32; 3],
    pub tangent: [i32; 2],
    pub zoom: u16,
    pub vignette: i16,
}
impl Lens {
    pub fn map(self, u: f32, v: f32) -> (f32, f32, f32) {
        let [x, y] = [u, v].map(|c| (2. * c - 1.) * 1000. / self.zoom as f32);
        let [p, q] = self.tangent.map(|c| c as f32 / 10000.);
        let [a, b, c] = self.radial.map(|c| c as f32 / 10000.);
        let r = x * x + y * y;
        let k = 1. + r * (a + r * (b + r * c));
        (
            0.5 + 0.5 * (x * k + 2. * p * x * y + q * (r + 2. * x * x)),
            0.5 + 0.5 * (y * k + p * (r + 2. * y * y) + 2. * q * x * y),
            (1. + r * self.vignette as f32 / 1000.).max(0.),
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Optics {
    pub anchor: [i32; 2],
    pub matte: Option<Matte>,
    pub lens: Option<Lens>,
    pub blend: Blend,
    pub gamma: bool,
    pub lut_strength: u16,
}
impl Default for Optics {
    fn default() -> Self {
        Self {
            anchor: [500000; 2],
            matte: None,
            lens: None,
            blend: Blend::Normal,
            gamma: false,
            lut_strength: 1000,
        }
    }
}
impl Optics {
    pub fn neutral(&self) -> bool {
        self == &Self::default()
    }
    pub fn valid(&self) -> bool {
        self.lut_strength <= 1000
            && self.anchor.iter().all(|v| (0..=1000000).contains(v))
            && self
                .matte
                .is_none_or(|m| m.threshold <= 1000 && m.softness <= 1000 && m.despill <= 1000)
            && self.lens.is_none_or(|l| {
                (1000..=4000).contains(&l.zoom)
                    && l.vignette.unsigned_abs() <= 1000
                    && l.radial
                        .iter()
                        .chain(&l.tangent)
                        .all(|v| v.unsigned_abs() <= 10000)
            })
    }
}
pub fn progress(e: Ease, t: f32) -> f32 {
    match e {
        Ease::Linear => t,
        Ease::Smooth => t * t * (3. - 2. * t),
        Ease::Hold => 0.,
        Ease::Bezier(p) => {
            let [a, b, c, d] = p.map(|x| x as f64 / 1e6);
            crate::filmcraft_keyframe::cubic_bezier_y_for_x(a, b, c, d, t as f64) as f32
        }
        Ease::Elastic => {
            if t == 0. || t == 1. {
                t
            } else {
                1. + 2f32.powf(-10. * t) * ((10. * t - 0.75) * std::f32::consts::TAU / 3.).sin()
            }
        }
        Ease::Bounce => {
            let (offset, base) = if t < 1. / 2.75 {
                (0., 0.)
            } else if t < 2. / 2.75 {
                (1.5, 0.75)
            } else if t < 2.5 / 2.75 {
                (2.25, 0.9375)
            } else {
                (2.625, 0.984375)
            };
            7.5625 * (t - offset / 2.75).powi(2) + base
        }
    }
}
fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}
fn span(c: [f32; 3]) -> (f32, f32) {
    (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]))
}
fn sat(c: [f32; 3], s: [f32; 3]) -> [f32; 3] {
    let (a, b) = span(c);
    let (x, y) = span(s);
    if a == b {
        [0.; 3]
    } else {
        c.map(|v| (v - a) * (y - x) / (b - a))
    }
}
fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let delta = l - lum(c);
    let c = c.map(|v| v + delta);
    let (a, b) = span(c);
    let mut scale = 1f32;
    if a < 0. && a < l {
        scale = scale.min(l / (l - a))
    }
    if b > 1. && b > l {
        scale = scale.min((1. - l) / (b - l))
    }
    c.map(|v| l + (v - l) * scale)
}
pub fn blend(mode: Blend, s: [f32; 3], d: [f32; 3]) -> [f32; 3] {
    match mode {
        Blend::Hue => set_lum(sat(s, d), lum(d)),
        Blend::Saturation => set_lum(sat(d, s), lum(d)),
        Blend::Color => set_lum(s, lum(d)),
        Blend::Luminosity => set_lum(d, lum(s)),
        _ => std::array::from_fn(|i| {
            let (a, b) = (s[i], d[i]);
            match mode {
                Blend::Multiply => a * b,
                Blend::Screen => 1. - (1. - a) * (1. - b),
                Blend::Overlay => {
                    if b <= 0.5 {
                        2. * a * b
                    } else {
                        1. - 2. * (1. - a) * (1. - b)
                    }
                }
                Blend::Add => (a + b).min(1.),
                Blend::Difference => (a - b).abs(),
                Blend::Darken => a.min(b),
                Blend::Lighten => a.max(b),
                _ => a,
            }
        }),
    }
}
pub fn zero_offsets(v: &[u64; 5]) -> bool {
    *v == [0; 5]
}

/// Inverse source UV offset per local frame (millionths). Zoom is shared across the cut.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stabilizer {
    pub start_sample: u64,
    pub offsets: Vec<[i32; 2]>,
    pub zoom_ppm: u32,
}
impl Stabilizer {
    pub fn valid(&self) -> bool {
        (1..=120).contains(&self.offsets.len())
            && (1000000..=2000000).contains(&self.zoom_ppm)
            && self
                .offsets
                .iter()
                .flatten()
                .all(|v| v.unsigned_abs() <= 250000)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::compositor::{bt709_table, Canvas, Image, Layer, Pixel};
    #[test]
    fn single_sample_anchor_key_and_lens() {
        let table = bt709_table();
        let raw = [255, 0, 0, 255, 0, 255, 0, 255];
        let mut l = Layer::default();
        let render = |l: &Layer| {
            let mut c = Canvas::new(2, 1).unwrap();
            c.layer(
                Image {
                    raw: &raw,
                    width: 2,
                    height: 1,
                    transfer: &table,
                },
                l,
                0,
            );
            c.linear_pixels().to_vec()
        };
        let base = render(&l);
        l.optics.lens = Some(Lens {
            radial: [0; 3],
            tangent: [0; 2],
            zoom: 1000,
            vignette: 0,
        });
        assert_eq!(base, render(&l));
        l.optics.matte = Some(Matte {
            key: Some([0, 255, 0]),
            threshold: 50,
            softness: 10,
            invert: false,
            despill: 1000,
        });
        let keyed = render(&l);
        assert_eq!(keyed[0], base[0]);
        assert_eq!(keyed[1].rgb, [0.; 3]);
        l.optics.matte = None;
        l.optics.anchor = [0, 500000];
        let shifted = render(&l);
        assert_eq!(shifted[1], base[0]);
    }
    #[test]
    fn premultiplied_alpha_and_luma() {
        let p = Pixel::from_straight([0.8, 0.2, 0.3], 0.5);
        let d = Pixel::from_straight([0.2, 0.6, 0.3], 0.5);
        for m in [
            Blend::Hue,
            Blend::Color,
            Blend::Saturation,
            Blend::Luminosity,
            Blend::Difference,
            Blend::Darken,
            Blend::Lighten,
        ] {
            let q = p.over(d, m);
            assert_eq!(q.a, 0.75);
            assert!(q.rgb.iter().all(|v| *v >= 0. && *v <= q.a));
            assert_eq!(p.over(Pixel::default(), m), p);
        }
        let k = Matte {
            key: None,
            threshold: 300,
            softness: 100,
            invert: false,
            despill: 0,
        }
        .prepare();
        assert_eq!(k([1., 0., 0.]).1, 0.);
        assert_eq!(k([0., 1., 0.]).1, 1.);
    }
    #[test]
    fn motion_blend_paridad_con_compositor_de_plano() {
        // Paridad medida: el blend de Motion Graphics
        // (douno_motion_graphics::geometry::blend_over) contra la
        // referencia del plano (Pixel::over → layer_fx::blend), los
        // 12 modos sobre rejilla de colores y alfas. Tolerancia
        // declarada: 1e-6 por canal premultiplicado (la matemática
        // es la misma; solo difiere el orden de la división straight).
        use douno_motion_graphics::{geometry::blend_over, Blend as MotionBlend};
        let pares = [
            (MotionBlend::Normal, Blend::Normal),
            (MotionBlend::Multiply, Blend::Multiply),
            (MotionBlend::Screen, Blend::Screen),
            (MotionBlend::Overlay, Blend::Overlay),
            (MotionBlend::Add, Blend::Add),
            (MotionBlend::Difference, Blend::Difference),
            (MotionBlend::Darken, Blend::Darken),
            (MotionBlend::Lighten, Blend::Lighten),
            (MotionBlend::Hue, Blend::Hue),
            (MotionBlend::Saturation, Blend::Saturation),
            (MotionBlend::Color, Blend::Color),
            (MotionBlend::Luminosity, Blend::Luminosity),
        ];
        assert_eq!(pares.len(), MotionBlend::TODOS.len());
        let colores = [
            [1., 0., 0.],
            [0.25, 0.5, 0.75],
            [0.8, 0.2, 0.3],
            [0.2, 0.6, 0.3],
            [0., 0., 0.],
            [1., 1., 1.],
            [0.5, 0.5, 0.5],
            [0.05, 0.95, 0.45],
        ];
        let mut max = 0f32;
        for (motion, plano) in pares {
            for s in colores {
                for d in colores {
                    for (sa, da) in [(1., 1.), (0.5, 1.), (1., 0.5), (0.35, 0.65), (0.5, 0.)] {
                        let src = [s[0] * sa, s[1] * sa, s[2] * sa, sa];
                        let dst = [d[0] * da, d[1] * da, d[2] * da, da];
                        let got = blend_over(motion, src, dst);
                        let want = Pixel::from_straight(s, sa).over(Pixel::from_straight(d, da), plano);
                        for i in 0..3 {
                            max = max.max((got[i] - want.rgb[i]).abs());
                            assert!(
                                (got[i] - want.rgb[i]).abs() < 1e-6,
                                "{motion:?} s={s:?}/{sa} d={d:?}/{da} canal {i}: {got:?} vs {:?}",
                                want.rgb
                            );
                        }
                        assert!((got[3] - want.a).abs() < 1e-6, "{motion:?} alfa");
                    }
                }
            }
        }
        println!("paridad blend motion/plano: error máximo {max:.3e} (tolerancia 1e-6)");
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Combine {
    Add,
    Subtract,
    Intersect,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PathMask {
    pub path: crate::vfx::Roto,
    pub expand: i16,
    pub opacity: u16,
    pub mode: Combine,
    pub local: bool,
}
impl PathMask {
    pub fn valid(&self) -> bool {
        self.path.valid() && self.opacity <= 1000 && self.expand.unsigned_abs() <= 250
    }
    pub fn prepare(&self, f: u64) -> ActivePath<'_> {
        let pts = self.path.at(f);
        let pad = self.path.feather * 0.5 + self.expand.max(0) as f32 / 1000.;
        let mut bounds = [1., 1., 0., 0.];
        for p in &pts {
            for j in 0..2 {
                bounds[j] = f32::min(bounds[j], p[j] - pad);
                bounds[j + 2] = f32::max(bounds[j + 2], p[j] + pad);
            }
        }
        ActivePath {
            mask: self,
            pts,
            bounds,
        }
    }
}
pub struct ActivePath<'a> {
    mask: &'a PathMask,
    pts: Vec<[f32; 2]>,
    bounds: [f32; 4],
}
impl ActivePath<'_> {
    fn coverage(&self, u: f32, v: f32) -> f32 {
        let [x, y, r, b] = self.bounds;
        let m = self.mask;
        let a = if u < x || v < y || u > r || v > b {
            0.
        } else {
            let mut inside = false;
            let mut dist = f32::INFINITY;
            for (a, b) in self.pts.iter().zip(self.pts.iter().cycle().skip(1)) {
                let dx = b[0] - a[0];
                let dy = b[1] - a[1];
                let x = u - a[0];
                let y = v - a[1];
                if (a[1] > v) != (b[1] > v) && x < dx * y / dy {
                    inside = !inside;
                }
                if m.expand != 0 || m.path.feather > 0. {
                    let t = ((x * dx + y * dy) / (dx * dx + dy * dy).max(1e-12)).clamp(0., 1.);
                    dist = dist.min((x - t * dx).powi(2) + (y - t * dy).powi(2));
                }
            }
            let d = if inside { dist.sqrt() } else { -dist.sqrt() } + m.expand as f32 / 1000.;
            if m.path.feather == 0. {
                f32::from(d >= 0.)
            } else {
                let t = (0.5 + d / m.path.feather).clamp(0., 1.);
                t * t * (3. - 2. * t)
            }
        };
        (if m.path.invert { 1. - a } else { a }) * m.opacity as f32 / 1000.
    }
}
pub fn coverage(paths: &[ActivePath<'_>], u: f32, v: f32) -> [f32; 2] {
    let mut out = [None, None];
    for p in paths {
        let slot = &mut out[p.mask.local as usize];
        let a = p.coverage(u, v);
        *slot = Some(match p.mask.mode {
            Combine::Add => 1. - (1. - slot.unwrap_or(0.)) * (1. - a),
            Combine::Subtract => slot.unwrap_or(1.) * (1. - a),
            Combine::Intersect => slot.unwrap_or(1.) * a,
        });
    }
    out.map(|v| v.unwrap_or(1.))
}

#[test]
fn cropped_tiles_match_full_frame_and_reference() {
    use crate::compositor::{bt709_table, Canvas, Image, Layer};
    let raw = [255u8; 8 * 4 * 4];
    let lut = bt709_table();
    let draw = |c: &mut Canvas, l: &Layer| {
        c.layer(
            Image {
                raw: &raw,
                width: 8,
                height: 4,
                transfer: &lut,
            },
            l,
            0,
        )
    };
    let (w, h) = (128, 64);
    for (angle, anchor) in [
        (0., [500000; 2]),
        (37., [100000, 800000]),
        (-721., [0, 1000000]),
    ] {
        let mut l = Layer {
            rotation_deg: angle,
            position: [0.31, -0.13],
            zoom: 0.25,
            ..Default::default()
        };
        l.optics.anchor = anchor;
        let mut full = Canvas::new(w, h).unwrap();
        draw(&mut full, &l);
        let (s, c) = angle.to_radians().sin_cos();
        for y in 0..h {
            for x in 0..w {
                let dx = x as f32 + 0.5 - w as f32 * (0.5 + l.position[0]);
                let dy = y as f32 + 0.5 - h as f32 * (0.5 + l.position[1]);
                let u = (c * dx + s * dy) / 32. + anchor[0] as f32 / 1e6;
                let v = (-s * dx + c * dy) / 16. + anchor[1] as f32 / 1e6;
                assert_eq!(
                    full.pixels[y * w + x].rgb[0] > 0.5,
                    (0.0..1.).contains(&u) && (0.0..1.).contains(&v)
                );
            }
        }
        for oy in (0..h).step_by(16) {
            for ox in (0..w).step_by(16) {
                let mut tile = Canvas::region(w, h, ox, oy, 16, 16).unwrap();
                draw(&mut tile, &l);
                for y in 0..16 {
                    let i = (oy + y) * w + ox;
                    assert_eq!(&tile.pixels[y * 16..y * 16 + 16], &full.pixels[i..i + 16]);
                }
            }
        }
    }
}
#[test]
fn lut_intensity_is_linear_after_graph() {
    use crate::{color_program::Prepared, graph::Graph};
    let graph = Graph {
        nodes: vec![],
        output: 0,
    };
    let lut = douno_color::advanced::Lut3d {
        size: 2,
        min: [0.; 3],
        max: [1.; 3],
        data: vec![[0.; 3]; 8],
    };
    let p = Prepared::Sdr {
        graph: graph.prepare(0),
        lut: Some(&lut),
    };
    for (strength, want) in [(0., 0.5), (0.5, 0.25), (1., 0.)] {
        assert_eq!(p.apply_lut_strength([0.5; 3], 0., 0., strength), [want; 3]);
    }
}
