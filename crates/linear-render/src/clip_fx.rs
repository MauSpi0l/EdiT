//! Bounded SDR post-transform stack. Pixels stay linear premultiplied between passes.
use crate::{
    compositor::Pixel,
    dissolve::{cell, hash, noise, sample, shade, smooth},
};
use douno_core::Result;
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Kind {
    Blur,
    Sharpen,
    Vignette,
    Grain,
    Bloom,
    Shadow,
    Outline,
    Mosaic,
    Mirror,
    Kaleido,
    Aberration,
    Tilt,
    Barrel,
    Flare,
    Rays,
    Leak,
    Rain,
    Snow,
    Ash,
    Wave,
    Heat,
    Displace,
    Swirl,
    Pinch,
    Glass,
    Mosh,
    Glitch,
    Vhs,
    Crt,
    Oil,
    Watercolor,
    Comic,
    Sketch,
    Ascii,
    Neon,
    Solid,
    Gradient,
    Bars,
}
use Kind::*;
pub const MENU: &[(Kind, &str)] = &[
    (Blur, "Desenfoque"),
    (Sharpen, "Nitidez"),
    (Vignette, "Viñeta"),
    (Grain, "Grano"),
    (Bloom, "Resplandor"),
    (Shadow, "Sombra"),
    (Outline, "Contorno"),
    (Mosaic, "Pixelado"),
    (Mirror, "Espejo"),
    (Kaleido, "Caleidoscopio"),
    (Aberration, "Aberración"),
    (Tilt, "Miniatura"),
    (Barrel, "Barril"),
    (Flare, "Destello"),
    (Rays, "Rayos"),
    (Leak, "Fuga de luz"),
    (Rain, "Lluvia"),
    (Snow, "Nieve"),
    (Ash, "Ceniza"),
    (Wave, "Ondas"),
    (Heat, "Calor"),
    (Displace, "Desplazamiento"),
    (Swirl, "Remolino"),
    (Pinch, "Pellizco"),
    (Glass, "Vitral"),
    (Mosh, "Datamosh"),
    (Glitch, "Glitch"),
    (Vhs, "VHS"),
    (Crt, "CRT"),
    (Oil, "Óleo"),
    (Watercolor, "Acuarela"),
    (Comic, "Cómic"),
    (Sketch, "Lápiz"),
    (Ascii, "Trama ASCII"),
    (Neon, "Neón"),
    (Solid, "Color sólido"),
    (Gradient, "Degradado"),
    (Bars, "Barras"),
];
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Range {
    All,
    Lights,
    Darks,
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Edge {
    Clamp,
    Mirror,
    Transparent,
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Fx {
    pub kind: Kind,
    pub enabled: bool,
    pub mix: u16,
    pub radius: u16,
    pub amount: i16,
    pub center: [u16; 2],
    pub seed: u32,
    pub color: [u8; 3],
    pub range: Range,
    pub edge: Edge,
    pub mask: bool,
}
impl Default for Fx {
    fn default() -> Self {
        Self {
            kind: Blur,
            enabled: true,
            mix: 1000,
            radius: 12,
            amount: 500,
            center: [500; 2],
            seed: 42,
            color: [255, 184, 96],
            range: Range::All,
            edge: Edge::Clamp,
            mask: false,
        }
    }
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Cost {
    Point,
    Neighborhood,
    Map,
    Multi,
    Temporal,
    Analysis,
}
#[derive(Debug)]
pub struct Descriptor {
    pub cost: Cost,
    pub roi: usize,
    pub neighbors: [usize; 2],
    pub perceptual: bool,
    pub post_transform: bool,
    pub grid: bool,
}
pub fn valid_stack(stack: &[Fx]) -> bool {
    stack.len() <= 16
        && stack
            .iter()
            .enumerate()
            .all(|(i, f)| f.valid() && (i == 0 || f.kind != Mosh))
}
impl Fx {
    pub fn valid(&self) -> bool {
        self.mix <= 1000
            && self.radius <= 250
            && self.amount.unsigned_abs() <= 1000
            && self.center.iter().all(|x| *x <= 1000)
    }
    pub fn active(&self) -> bool {
        self.enabled && self.mix != 0
    }
    pub fn descriptor(&self, h: usize) -> Descriptor {
        let cost = match self.kind {
            Mosh => Cost::Temporal,
            Blur | Sharpen | Bloom | Tilt | Sketch | Shadow | Outline => Cost::Multi,
            Mirror | Kaleido | Barrel | Swirl | Pinch | Wave | Heat | Displace => Cost::Map,
            Vignette | Grain | Flare | Leak | Rain | Snow | Ash | Solid | Gradient | Bars => {
                Cost::Point
            }
            _ => Cost::Neighborhood,
        };
        let r = (self.radius as usize * h).div_ceil(1000);
        Descriptor {
            cost,
            roi: match cost {
                Cost::Point => 0,
                Cost::Multi => 4 * r + 2,
                _ => h.max(r),
            },
            neighbors: [usize::from(self.kind == Mosh), 0],
            perceptual: matches!(self.kind, Sharpen | Grain),
            post_transform: true,
            grid: matches!(self.kind, Crt | Grain | Vhs),
        }
    }
    pub(super) fn weight(self, l: f32, u: f32, v: f32) -> f32 {
        let tonal = match self.range {
            Range::All => 1.,
            Range::Lights => smooth((l - 0.35) / 0.4),
            Range::Darks => 1. - smooth((l - 0.15) / 0.5),
        };
        let mask = if self.mask {
            let [x, y] = self.center.map(|v| v as f32 / 1000.);
            1. - smooth(((u - x).hypot(v - y) - 0.18) / 0.1)
        } else {
            1.
        };
        tonal * mask * self.mix as f32 / 1000.
    }
}
pub(super) fn lum(p: Pixel) -> f32 {
    let [r, g, b] = p.straight();
    r * 0.2126 + g * 0.7152 + b * 0.0722
}
fn average(p: &[Pixel]) -> Pixel {
    let mut q = Pixel::default();
    for (i, v) in p.iter().enumerate() {
        q = q.mix(*v, 1. / (i + 1) as f32)
    }
    q
}
fn address(x: i32, len: usize, b: Edge) -> Option<usize> {
    let m = len as i32;
    match b {
        Edge::Transparent if x < 0 || x >= m => None,
        Edge::Mirror => {
            let k = x.rem_euclid(2 * m);
            Some(k.min(2 * m - 1 - k) as usize)
        }
        _ => Some(x.clamp(0, m - 1) as usize),
    }
}
fn fold(x: f32) -> f32 {
    1. - (x.rem_euclid(2.) - 1.).abs()
}
fn fetch(p: &[Pixel], w: usize, h: usize, x: f32, y: f32, b: Edge) -> Pixel {
    match b {
        Edge::Transparent if !(0.0..=1.).contains(&x) || !(0.0..=1.).contains(&y) => {
            Pixel::default()
        }
        Edge::Mirror => sample(p, w, h, fold(x), fold(y)),
        _ => sample(p, w, h, x, y),
    }
}
fn mapped(s: Fx, u: f32, v: f32, ratio: f32, t: f32) -> [f32; 2] {
    let [cx, cy] = s.center.map(|v| v as f32 / 1000.);
    let (x, y) = ((u - cx) * ratio, v - cy);
    let a = s.amount as f32 / 1000.;
    let d = x.hypot(y);
    let scale = (s.radius as f32 * 0.01).max(0.01);
    let q = (1. - d / (scale + 0.25)).max(0.).powi(2);
    let (x, y) = match s.kind {
        Mirror => (-x.abs(), y),
        Kaleido => {
            let angle = PI / (s.radius.clamp(2, 32) as f32);
            let r = fold((y.atan2(x) + a * PI) / angle) * angle;
            (d * r.cos(), d * r.sin())
        }
        Barrel => {
            let k = 1. + a * d * d;
            (x * k, y * k)
        }
        Wave => (
            x + 0.018 * a * (y * 40. - t * 4.).sin(),
            y + 0.03 * a * (x * 32. + t * 3.).sin(),
        ),
        Heat => (
            x,
            y + a * 0.06 * v * (noise(s.seed, x * 9., y * 7. + t) - 0.5),
        ),
        Swirl => {
            let (sn, cs) = (q * a * TAU).sin_cos();
            (x * cs - y * sn, x * sn + y * cs)
        }
        Pinch => (x * (1. - a * q), y * (1. - a * q)),
        _ => (x, y),
    };
    [cx + x / ratio, cy + y]
}
fn point(
    s: Fx,
    color: [f32; 3],
    p: Pixel,
    u: f32,
    v: f32,
    ratio: f32,
    frame: u64,
    t: f32,
) -> Pixel {
    let [cx, cy] = s.center.map(|x| x as f32 / 1000.);
    let x = (u - cx) * ratio;
    let y = v - cy;
    let a = s.amount as f32 / 1000.;
    let seed = s.seed;

    match s.kind {
        Vignette => shade(
            p,
            (-3. * a * smooth((x.hypot(y) - s.radius as f32 / 1000.) / 0.65)).exp2(),
            [0.; 3],
        ),
        Grain => {
            let l = lum(p).clamp(0., 1.);
            let k = 24000. / s.radius.max(1) as f32;
            let n =
                (noise(seed ^ frame as u32, u * k * ratio, v * k) - 0.5) * a * 0.28 * l * (1. - l);
            Pixel::from_straight(
                p.straight().map(|z| (z.max(0.).sqrt() + n).max(0.).powi(2)),
                p.a,
            )
        }
        Flare => {
            let mut z = (-x.hypot(y) * 16.).exp() + 0.4 * (-y.abs() * 180.).exp();
            for k in [-0.8, -0.4, 0.2, 0.55] {
                let d = ((u - 0.5 - (cx - 0.5) * k) * ratio).hypot(v - 0.5 - (cy - 0.5) * k);
                z += 0.22 * (-(d - 0.045).abs() * 150.).exp();
            }
            shade(p, 1., color.map(|v| v * a.abs() * z))
        }
        Leak => {
            let d = (u - 0.2 * (t * 1.2).sin()).hypot((v - 0.5) * 0.4);
            shade(
                p,
                1.,
                color.map(|k| k * a.abs() * (-d * d * 9.).exp() * (0.7 + 0.3 * (t * 4.).sin())),
            )
        }
        Rain | Snow | Ash => {
            let mut f = 0.;
            for k in 0..3 {
                let size = 14. + k as f32 * 9.;
                let yy = v * size
                    - t * (if s.kind == Ash {
                        -1.
                    } else if s.kind == Rain {
                        14.
                    } else {
                        2.
                    }) * (1. + k as f32 * 0.4);
                let xx = u * ratio * size - 0.1 * yy - t * a;
                let i = xx.floor() as i32;
                let j = yy.floor() as i32;
                let dx = xx - i as f32 - 0.2 - 0.6 * hash(seed, i, j);
                let dy = yy - j as f32 - 0.2 - 0.6 * hash(!seed, i, j);
                f += smooth(
                    1. - (dx * if s.kind == Rain { 42. } else { 10. })
                        .hypot(dy * if s.kind == Rain { 4. } else { 10. }),
                );
            }
            shade(
                p,
                1.,
                if s.kind == Ash {
                    color.map(|c| c * f * a.abs())
                } else {
                    [f * a.abs(); 3]
                },
            )
        }
        Solid => Pixel::from_straight(color, 1.),
        Gradient => Pixel::from_straight(color.map(|c| c * (1. - v)), 1.),
        Bars => {
            let k = 7 - (u * 8.) as u8;
            Pixel::from_straight([4, 2, 1].map(|b| f32::from(k & b != 0)), 1.)
        }
        _ => p,
    }
}
#[derive(Default)]
pub struct Scratch {
    tmp: Vec<Pixel>,
    result: Vec<Pixel>,
}
fn blur_pass(
    src: &[Pixel],
    dst: &mut [Pixel],
    w: usize,
    h: usize,
    r: usize,
    vertical: bool,
    edge: Edge,
    gauss: bool,
    cancel: &dyn Fn() -> bool,
) -> Result<()> {
    let (lines, n, stride, step) = if vertical { (w, h, 1, w) } else { (h, w, w, 1) };
    let mut kernel = Vec::new();
    if gauss {
        let sigma = (r as f32 / 3.).max(0.5);
        kernel = (-(r as i32)..=r as i32)
            .map(|k| (-0.5 * (k as f32 / sigma).powi(2)).exp())
            .collect();
        let sum = kernel.iter().sum::<f32>();
        for k in &mut kernel {
            *k /= sum;
        }
    }
    for y in 0..lines {
        if cancel() {
            return Err("Blur cancelled".into());
        }
        let get =
            |x: i32| address(x, n, edge).map_or(Pixel::default(), |k| src[y * stride + k * step]);
        let mut sum = [0f64; 4];
        let add = |sum: &mut [f64; 4], p: Pixel, k: f64| {
            for (c, v) in p.rgb.into_iter().chain([p.a]).enumerate() {
                sum[c] += k * v as f64;
            }
        };
        if !gauss {
            for i in -(r as i32)..=r as i32 {
                add(&mut sum, get(i), 1.);
            }
        }
        for x in 0..n {
            let mut p = Pixel::default();
            if gauss {
                for (j, &k) in kernel.iter().enumerate() {
                    let q = get(x as i32 + j as i32 - r as i32);
                    p.a += q.a * k;
                    for c in 0..3 {
                        p.rgb[c] += q.rgb[c] * k;
                    }
                }
            } else {
                let d = (2 * r + 1) as f64;
                p = Pixel {
                    rgb: std::array::from_fn(|i| (sum[i] / d) as f32),
                    a: (sum[3] / d) as f32,
                };
                add(&mut sum, get(x as i32 - r as i32), -1.);
                add(&mut sum, get((x + r + 1) as i32), 1.);
            }
            dst[y * stride + x * step] = p;
        }
    }
    Ok(())
}
fn neighborhood(s: Fx, p: &[Pixel], w: usize, h: usize, u: f32, v: f32, frame: u64) -> Pixel {
    let a = s.amount as f32 / 1000.;
    let r = s.radius as f32 / 1000.;
    let dx = 1. / w as f32;
    let dy = 1. / h as f32;
    let [cx, cy] = s.center.map(|x| x as f32 / 1000.);
    let ratio = w as f32 / h as f32;
    let x = u - cx;
    let y = v - cy;
    let get = |x, y| fetch(p, w, h, x, y, s.edge);
    let q = get(u, v);
    let l = lum(q);
    let edge = || {
        let at = |i: f32, j: f32| lum(get(u + i * dx, v + j * dy));
        let d = |i: f32| at(i, -1.) + 2. * at(i, 0.) + at(i, 1.);
        let e = |i: f32| at(-1., i) + 2. * at(0., i) + at(1., i);
        (d(1.) - d(-1.)).hypot(e(1.) - e(-1.))
    };
    match s.kind {
        Aberration => {
            let k = a * r * 4. * ((x * ratio).powi(2) + y * y);
            let mut rgb = q.straight();
            rgb[0] = get(u + x * k, v + y * k).straight()[0];
            rgb[2] = get(u - x * k, v - y * k).straight()[2];
            Pixel::from_straight(rgb, q.a)
        }
        Rays => {
            let mut light = 0.;
            for i in 0..32 {
                let d = (i as f32 + 0.5) / 32.;
                light += (lum(get(u - x * d, v - y * d)) - 0.55).max(0.) * (1. - d);
            }
            shade(q, 1., [light * a.abs() / 8.; 3])
        }
        Glass => {
            let n = 1. / r.max(0.005);
            let (d, b, sx, sy) = cell(s.seed, u * n * ratio, v * n);
            shade(get(sx / n / ratio, sy / n), smooth((b - d) * 20.), [0.; 3])
        }
        Glitch => {
            let t = (frame / 3) as i32;
            let k = hash(s.seed, (v / r.max(0.02)) as i32, t);
            if k > 0.7 {
                get(fold(u + (k - 0.8) * a), v)
            } else {
                q
            }
        }
        Vhs => {
            let line = (v * 320.).floor();
            let n = hash(s.seed, line as i32, frame as i32) - 0.5;
            let x = u + n * (0.003 + 0.04 * smooth((v - 0.92) * 20.));
            let y = (line + 0.5) / 320.;
            let c = average(&[get(x - 0.005, y), get(x - 0.003, y), get(x, y)]);
            let k = lum(get(x, y));
            let lc = lum(c);
            Pixel::from_straight(
                c.straight()
                    .map(|b| (k + 0.72 * (b - lc) + 0.02 + n * a * 0.08).max(0.)),
                q.a,
            )
        }
        Crt => {
            let k = 1. + 0.1 * (x * x + y * y);
            let row = (v * 240.).fract() - 0.5;
            let mut z = get(cx + x * k, cy + y * k);
            for c in 0..3 {
                z.rgb[c] *= if (u * w as f32) as usize % 3 == c {
                    1.4
                } else {
                    0.8
                };
                z.rgb[c] *= (-row * row * 4. / (0.5 + l)).exp();
            }
            z
        }
        Oil | Watercolor => {
            let mut best = f32::MAX;
            let mut chosen = q;
            for (i, j) in [(1., 1.), (-1., 1.), (1., -1.), (-1., -1.)] {
                let mut colors = [q; 9];
                let mut mean = 0.;
                let mut sq = 0.;
                for k in 0..9 {
                    let val = get(
                        u + r * i * (k % 3) as f32 / ratio / 2.,
                        v + r * j * (k / 3) as f32 / 2.,
                    );
                    colors[k] = val;
                    let y = lum(val);
                    mean += y;
                    sq += y * y;
                }
                let variance = sq - mean * mean / 9.;
                if variance < best {
                    best = variance;
                    chosen = average(&colors);
                }
            }
            if s.kind == Oil {
                chosen
            } else {
                let paper = 0.91 + 0.09 * hash(s.seed, (u * 1200.) as i32, (v * 900.) as i32);
                Pixel::from_straight(
                    chosen.straight().map(|c| {
                        paper
                            * (0.08 + 0.92 * (c * 10.).round() / 10.)
                            * (1. - 0.6 * smooth(edge()))
                    }),
                    q.a,
                )
            }
        }
        Comic => {
            let k = (l * 4.).round() / 4.;
            shade(
                q,
                k / l.max(0.01) * (1. - smooth((edge() - 0.2) * 4.)),
                [0.; 3],
            )
        }
        Neon => {
            let k = smooth((edge() - 0.1) * 3.);
            shade(q, 0.05 + k * 1.8, [0.1 * k, k * 0.6, k * 1.2])
        }
        _ => q,
    }
}
fn cells(p: &[Pixel], out: &mut [Pixel], w: usize, h: usize, step: usize, ascii: bool) {
    // Five 3x5 glyphs ordered by measured ink coverage, from space to solid.
    const GLYPHS: [u16; 6] = [
        0,
        0b010,
        0b000_010_000_010_000,
        0b000_000_111_000_000,
        0b010_010_111_010_010,
        32767,
    ];
    let sy = if ascii { step * 2 } else { step };
    for y in (0..h).step_by(sy) {
        for x in (0..w).step_by(step) {
            let mut avg = Pixel::default();
            let mut n = 0;
            for j in y..(y + sy).min(h) {
                for i in x..(x + step).min(w) {
                    n += 1;
                    avg = avg.mix(p[j * w + i], 1. / n as f32);
                }
            }
            let glyph = GLYPHS[(lum(avg).clamp(0., 1.).sqrt() * 5.).round() as usize];
            for j in y..(y + sy).min(h) {
                for i in x..(x + step).min(w) {
                    let bit = 14 - ((j - y) * 5 / sy * 3 + (i - x) * 3 / step);
                    out[j * w + i] = if !ascii || glyph & (1 << bit) != 0 {
                        avg
                    } else {
                        Pixel {
                            rgb: [0.; 3],
                            a: avg.a,
                        }
                    };
                }
            }
        }
    }
}
impl Scratch {
    pub fn apply(
        &mut self,
        fx: &[Fx],
        p: &mut Vec<Pixel>,
        w: usize,
        h: usize,
        frame: u64,
        t: f32,
        cancel: &dyn Fn() -> bool,
    ) -> Result<()> {
        if w == 0
            || h == 0
            || w.checked_mul(h) != Some(p.len())
            || fx.len() > 16
            || fx.iter().any(|s| !s.valid())
        {
            return Err("Invalid effect stack".into());
        }
        if !fx.iter().any(|f| f.active()) {
            return Ok(());
        }
        let mut colors = [[0.; 3]; 16];
        for (dst, f) in colors.iter_mut().zip(fx) {
            *dst = f
                .color
                .map(|c| crate::compositor::decode_srgb(c as f32 / 255.));
        }
        let ratio = w as f32 / h as f32;
        let mut i = 0;
        while i < fx.len() {
            let s = fx[i];
            i += 1;
            if !s.active() {
                continue;
            }
            if s.kind == Mosh {
                return Err("Datamosh requires a clip source".into());
            }
            let cost = s.descriptor(h).cost;
            if cost == Cost::Point {
                let begin = i - 1;
                while i < fx.len() && fx[i].descriptor(h).cost == Cost::Point {
                    i += 1;
                }
                for (y, row) in p.chunks_mut(w).enumerate() {
                    if cancel() {
                        return Err("Point effects cancelled".into());
                    }
                    for (x, z) in row.iter_mut().enumerate() {
                        let u = (x as f32 + 0.5) / w as f32;
                        let v = (y as f32 + 0.5) / h as f32;
                        for (&f, &color) in fx[begin..i].iter().zip(&colors[begin..i]) {
                            if f.active() {
                                let k = f.weight(lum(*z), u, v);
                                *z = z.mix(point(f, color, *z, u, v, ratio, frame, t), k);
                            }
                        }
                    }
                }
                continue;
            }
            self.result.resize(w * h, Pixel::default());
            let r = (s.radius as usize * h).div_ceil(1000).max(1);
            let k = s.amount as f32 / 1000.;
            let begin = i - 1;
            if cost == Cost::Map {
                while i < fx.len() && fx[i].descriptor(h).cost == Cost::Map {
                    i += 1;
                }
            }
            let block = matches!(s.kind, Mosaic | Ascii);
            if block {
                cells(
                    p,
                    &mut self.result,
                    w,
                    h,
                    r.max(if s.kind == Ascii { 3 } else { 1 }),
                    s.kind == Ascii,
                );
            }
            if cost == Cost::Multi {
                self.tmp.resize(w * h, Pixel::default());
                if s.kind == Bloom {
                    for (q, z) in p.iter().zip(&mut self.result) {
                        let l = lum(*q);
                        *z = q.opacity(smooth((l - 0.55) * 4.));
                    }
                }
                let radius = if r <= 4 { r * 3 } else { r };
                for pass in 0..if r <= 4 { 1 } else { 3 } {
                    let src = if pass == 0 && s.kind != Bloom {
                        p.as_slice()
                    } else {
                        &self.result
                    };
                    blur_pass(
                        src,
                        &mut self.tmp,
                        w,
                        h,
                        radius,
                        false,
                        s.edge,
                        r <= 4,
                        cancel,
                    )?;
                    blur_pass(
                        &self.tmp,
                        &mut self.result,
                        w,
                        h,
                        radius,
                        true,
                        s.edge,
                        r <= 4,
                        cancel,
                    )?;
                }
                if s.kind == Shadow {
                    self.tmp.copy_from_slice(&self.result);
                }
            }
            for y in 0..h {
                if cancel() {
                    return Err("Clip effect cancelled".into());
                }
                for x in 0..w {
                    let j = y * w + x;
                    let u = (x as f32 + 0.5) / w as f32;
                    let v = (y as f32 + 0.5) / h as f32;
                    let original = p[j];
                    let l = lum(original);
                    let soft = self.result[j];
                    let q = match s.kind {
                        Blur | Mosaic | Ascii => soft,
                        Sharpen => {
                            let a = l.max(0.).sqrt();
                            let d = a - lum(soft).max(0.).sqrt();
                            let target = (a
                                + (d * k * 2.).clamp(-0.1, 0.1) * smooth((d.abs() - 0.008) * 120.))
                            .max(0.)
                            .powi(2);
                            shade(original, if l > 1e-6 { target / l } else { 1. }, [0.; 3])
                        }
                        Bloom => Pixel {
                            rgb: std::array::from_fn(|c| original.rgb[c] + soft.rgb[c] * k.abs()),
                            a: original.a.max(soft.a * k.abs()),
                        },
                        Tilt => original.mix(
                            soft,
                            smooth(((v - s.center[1] as f32 / 1000.).abs() - 0.08) * 4.),
                        ),
                        Shadow | Outline => {
                            let alpha = if s.kind == Shadow {
                                fetch(
                                    &self.tmp,
                                    w,
                                    h,
                                    u - r as f32 / w as f32,
                                    v - r as f32 / h as f32,
                                    Edge::Transparent,
                                )
                                .a
                            } else {
                                ((soft.a - original.a) * 4.).clamp(0., 1.)
                            };
                            original.over(
                                Pixel::from_straight(colors[begin], alpha * k.abs()),
                                crate::compositor::Blend::Normal,
                            )
                        }
                        Sketch => {
                            let a = (l / lum(soft).max(0.0001)).clamp(0., 1.);
                            Pixel::from_straight([a; 3], original.a)
                        }
                        _ if cost == Cost::Map => {
                            let mut uv = [u, v];
                            let mut edge = s.edge;
                            for &g in fx[begin..i].iter().rev() {
                                if !g.active() {
                                    continue;
                                }
                                let z = if g.kind == Displace {
                                    let [red, green, _] = original.straight();
                                    let k = g.radius as f32 * g.amount as f32 * 1e-6;
                                    [uv[0] + (red - 0.5) * k / ratio, uv[1] + (green - 0.5) * k]
                                } else {
                                    mapped(g, uv[0], uv[1], ratio, t)
                                };
                                let weight = g.weight(l, u, v);
                                for c in 0..2 {
                                    uv[c] += (z[c] - uv[c]) * weight;
                                }
                                edge = g.edge;
                            }
                            fetch(p, w, h, uv[0], uv[1], edge)
                        }
                        _ => neighborhood(s, p, w, h, u, v, frame),
                    };
                    self.result[j] = if cost == Cost::Map {
                        q
                    } else {
                        original.mix(q, s.weight(l, u, v))
                    };
                }
            }
            std::mem::swap(p, &mut self.result);
        }
        Ok(())
    }
}
#[test]
fn all_filters_seek_and_zero() {
    let src: Vec<_> = (0..256)
        .map(|i| Pixel::from_straight([hash(3, i, 1), hash(4, i, 2), 0.2], 0.8))
        .collect();
    let mut ws = Scratch::default();
    for &(kind, _) in MENU {
        if kind == Mosh {
            continue;
        }
        let mut f = Fx {
            kind,
            ..Default::default()
        };
        let mut a = src.clone();
        ws.apply(&[f], &mut a, 16, 16, 19, 0.8, &|| false).unwrap();
        if kind == Displace {
            assert_ne!(a, src);
        }
        assert!(a
            .iter()
            .all(|p| p.a.is_finite() && p.rgb.iter().all(|v| v.is_finite())));
        let mut b = src.clone();
        Scratch::default()
            .apply(&[f], &mut b, 16, 16, 19, 0.8, &|| false)
            .unwrap();
        assert_eq!(a, b);
        f.mix = 0;
        ws.apply(&[f], &mut b, 16, 16, 50, 1.2, &|| false).unwrap();
        assert_eq!(a, b);
    }
}
