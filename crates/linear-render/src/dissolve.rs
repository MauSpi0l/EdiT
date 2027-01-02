//! Cut-local, linear-light premultiplied transitions. All spatial units are normalized.
use crate::compositor::{Ease, Pixel};
use douno_core::Result;
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    Start,
    Center,
    End,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Dissolve,
    Wipe,
    Push,
    Slide,
    Black,
    Ink,
    Metaballs,
    Melt,
    Fog,
    Frost,
    Rain,
    Paper,
    Burn,
    Shatter,
    Drop,
    Hex,
    Dust,
    Hole,
    Eclipse,
    Planet,
    Bokeh,
    Strips,
    Pane,
    Shock,
    Drum,
    Droste,
    Slit,
    Echo,
    Ramp,
    Flow,
    /// Morphing completo con malla deformable, zonas con
    /// máscara/feather, recorte y correspondencia de puntos
    /// (ver `morphing`): el puente compone la malla; sin payload
    /// de morphing se abstiene en el plan, no disuelve en silencio.
    Morphing,
    /// Reveal ordered by the outgoing frame's luminance (dark first,
    /// or bright first with `mirror`).
    LumaWipe,
    /// Reveal front travelling at constant proper velocity along
    /// geodesics of the hyperbolic (Poincaré disk) metric centred on
    /// `center`: the front accelerates toward the frame edges.
    Geodesic,
}
use Kind::*;
pub const MENU: &[(Kind, &str)] = &[
    (Dissolve, "Disolución"),
    (Wipe, "Cortinilla"),
    (Push, "Empuje"),
    (Slide, "Deslizamiento"),
    (Black, "Paso por negro"),
    (Ink, "Tinta en agua"),
    (Metaballs, "Metabolas"),
    (Melt, "Derretimiento"),
    (Fog, "Niebla"),
    (Frost, "Escarcha"),
    (Rain, "Gotas en cristal"),
    (Paper, "Papel rasgado"),
    (Burn, "Quemado"),
    (Shatter, "Cristal roto"),
    (Drop, "Mosaico en caída"),
    (Hex, "Panal"),
    (Dust, "Ceniza"),
    (Hole, "Lente gravitacional"),
    (Eclipse, "Eclipse"),
    (Planet, "Mini planeta"),
    (Bokeh, "Cambio de foco"),
    (Strips, "Persiana lenticular"),
    (Pane, "Cristal esmerilado"),
    (Shock, "Onda de choque"),
    (Drum, "Tambor"),
    (Droste, "Zoom recursivo"),
    (Slit, "Rebanado temporal"),
    (Echo, "Estela"),
    (Ramp, "Rampa temporal"),
    (Flow, "Morfosis"),
    (Morphing, "Morphing con malla"),
    (LumaWipe, "Barrido por luminancia"),
    (Geodesic, "Barrido geodésico"),
];
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Spec {
    pub kind: Kind,
    pub duration: u32,
    pub align: Align,
    pub ease: Ease,
    pub width: u16,
    pub seed: u32,
    pub center: [u16; 2],
    pub count: u16,
    pub reverse: bool,
    pub mirror: bool,
    pub power: u16,
    pub correlated: bool,
}
impl Default for Spec {
    fn default() -> Self {
        Self {
            kind: Dissolve,
            duration: 10,
            align: Align::Center,
            ease: Ease::Smooth,
            width: 100,
            seed: 1,
            center: [500; 2],
            count: 12,
            reverse: false,
            mirror: false,
            power: 500,
            correlated: false,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Requirements {
    pub neighbors: [u16; 2],
    pub analysis: bool,
    pub retime: bool,
    pub seed: bool,
    pub density: bool,
    pub softness: bool,
    pub intensity: bool,
    pub center: bool,
    pub mirror: bool,
}
impl Spec {
    pub fn requirements(self) -> Requirements {
        let k = self.kind;
        let taps = self.count.clamp(2, 8);
        Requirements {
            neighbors: match k {
                Slit => [taps, taps],
                Echo => [taps, 0],
                _ => [0; 2],
            },
            analysis: k == Flow,
            retime: k == Ramp,
            seed: matches!(
                k,
                Ink | Burn | Paper | Melt | Frost | Dust | Metaballs | Fog | Rain | Shatter | Drop
            ),
            density: matches!(
                k,
                Ink | Burn
                    | Paper
                    | Melt
                    | Frost
                    | Dust
                    | Metaballs
                    | Fog
                    | Rain
                    | Shatter
                    | Drop
                    | Hex
                    | Shock
                    | Strips
                    | Slit
                    | Echo
            ),
            softness: matches!(
                k,
                Wipe | Ink | Paper | Burn | Metaballs | Shock | Pane | Slit | LumaWipe | Geodesic | Morphing
            ),
            intensity: matches!(
                k,
                Melt | Hole
                    | Strips
                    | Shock
                    | Droste
                    | Fog
                    | Frost
                    | Bokeh
                    | Pane
                    | Dust
                    | Echo
                    | Slit
            ),
            center: matches!(
                k,
                Burn | Hole | Eclipse | Planet | Shock | Droste | Shatter | Hex | Geodesic
            ),
            mirror: matches!(
                k,
                Wipe | Push
                    | Slide
                    | Ink
                    | Paper
                    | Burn
                    | Melt
                    | Eclipse
                    | Strips
                    | Fog
                    | Frost
                    | Pane
                    | Drop
                    | Hex
                    | Dust
                    | Slit
                    | LumaWipe
                    | Geodesic
            ),
        }
    }
    pub fn valid(self) -> bool {
        (2..=600).contains(&self.duration)
            && self.width <= 1000
            && self.power <= 1000
            && self.center.iter().all(|x| *x <= 1000)
            && (2..=48).contains(&self.count)
            && !matches!(self.ease, Ease::Hold)
            && !matches!(self.ease,Ease::Bezier(h) if h.iter().any(|x|*x>1000000))
    }
    /// A needs tail samples after cut, B needs head samples before cut.
    pub fn handles(self) -> (u64, u64) {
        let n = self.duration as u64;
        let pre = match self.align {
            Align::Start => 0,
            Align::End => n,
            Align::Center => n / 2,
        };
        (n - pre, pre)
    }
    pub fn progress(self, i: u64) -> f32 {
        if i == 0 {
            return 0.;
        }
        if i >= self.duration.saturating_sub(1) as u64 {
            return 1.;
        }
        crate::layer_fx::progress(self.ease, i as f32 / (self.duration - 1) as f32).clamp(0., 1.)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bridge {
    pub a: u64,
    pub b: u64,
    pub start: u64,
    pub spec: Spec,
    /// Payload de morphing cuando `spec.kind == Morphing`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub morph: Option<Box<crate::morphing::Morph>>,
}
impl Bridge {
    pub fn active(&self, id: u64, f: u64) -> bool {
        (self.a == id || self.b == id)
            && f >= self.start
            && f - self.start < u64::from(self.spec.duration)
    }
}
pub(crate) fn hash(seed: u32, x: i32, y: i32) -> f32 {
    let mut n = seed ^ (x as u32).wrapping_mul(0x9e3779b9) ^ (y as u32).wrapping_mul(0x85ebca6b);
    n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
    n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
    (n ^ (n >> 16)) as f32 / u32::MAX as f32
}
pub(crate) fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
pub(crate) fn noise(seed: u32, x: f32, y: f32) -> f32 {
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let (u, v) = (smooth(x - x.floor()), smooth(y - y.floor()));
    let row = |j| hash(seed, i, j) * (1. - u) + hash(seed, i + 1, j) * u;
    row(j) * (1. - v) + row(j + 1) * v
}
pub(crate) fn sample(p: &[Pixel], w: usize, h: usize, u: f32, v: f32) -> Pixel {
    let x = (u * w as f32 - 0.5).clamp(0., (w - 1) as f32);
    let y = (v * h as f32 - 0.5).clamp(0., (h - 1) as f32);
    let i = x as usize;
    let j = y as usize;
    let row = |y: usize| p[y * w + i].mix(p[y * w + (i + 1).min(w - 1)], x - i as f32);
    row(j).mix(row((j + 1).min(h - 1)), y - j as f32)
}
pub(crate) fn shade(mut p: Pixel, k: f32, glow: [f32; 3]) -> Pixel {
    for (v, g) in p.rgb.iter_mut().zip(glow) {
        *v = *v * k + p.a * g;
    }
    p
}
pub(crate) fn cell(seed: u32, x: f32, y: f32) -> (f32, f32, f32, f32) {
    let mut best = (10., 10., 0., 0.);
    for j in y.floor() as i32 - 1..=y.floor() as i32 + 1 {
        for i in x.floor() as i32 - 1..=x.floor() as i32 + 1 {
            let a = i as f32 + hash(seed, i, j);
            let b = j as f32 + hash(!seed, i, j);
            let d = (x - a).hypot(y - b);
            if d < best.0 {
                best = (d, best.0, a, b)
            } else if d < best.1 {
                best.1 = d
            }
        }
    }
    best
}
fn field(s: Spec, u: f32, v: f32) -> f32 {
    let [cx, cy] = s.center.map(|x| x as f32 / 1000.);
    let n = s.count as f32;
    let seed = s.seed;
    let fractal = |x, y| {
        noise(seed, x, y) * 0.55
            + noise(!seed, 2.4 * x, 2.4 * y) * 0.3
            + noise(seed, 6.7 * x, 6.7 * y) * 0.15
    };
    let x = u * n;
    let y = v * n;
    match s.kind {
        Ink => {
            let a = x + 2. * noise(!seed, x, y);
            let b = y + 2. * noise(seed, y, x);
            0.6 * cell(seed, x * 0.32, y * 0.32).0 + 0.4 * fractal(a, b)
        }
        Burn => 0.7 * fractal(x, y) + 0.3 * (u - cx).hypot(v - cy),
        Paper => u + (fractal(y, 0.) - 0.5) * 0.32,
        Frost => {
            let (a, b, ..) = cell(seed, x, y);
            1.7 * u.min(1. - u).min(v.min(1. - v)) + 0.15 * (b - a)
        }
        Melt => noise(seed, x, 0.) * 0.55,
        Dust => 0.6 * u + 0.4 * fractal(x, y),
        _ => u,
    }
    .clamp(0., 1.)
}
#[derive(Default)]
pub struct Fields {
    key: Option<(Kind, u32, u16, [u16; 2], usize, usize)>,
    data: Vec<u16>,
}
impl Fields {
    fn prepare(&mut self, s: Spec, w: usize, h: usize, cancel: &dyn Fn() -> bool) -> Result<()> {
        if !matches!(s.kind, Ink | Burn | Paper | Frost | Melt | Dust) {
            return Ok(());
        }
        let key = (s.kind, s.seed, s.count, s.center, w, h);
        if self.key == Some(key) {
            return Ok(());
        }
        self.key = None;
        self.data.resize(w * h, 0);
        for y in 0..h {
            if cancel() {
                return Err("Transition cancelled".into());
            }
            for x in 0..w {
                self.data[y * w + x] =
                    (field(s, (x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32) * 65535.)
                        .round() as u16;
            }
        }
        self.key = Some(key);
        Ok(())
    }
}
/// Straight-light Rec.709 luma of a premultiplied pixel, clamped to 0..=1.
/// Transparent pixels read as black (they reveal first in a luma wipe).
pub fn pixel_luma(p: Pixel) -> f32 {
    if p.a <= 1e-8 {
        return 0.;
    }
    let s = p.straight();
    (0.2126 * s[0] + 0.7152 * s[1] + 0.0722 * s[2]).clamp(0., 1.)
}

/// Normalized geodesic distance from `center` in the Poincaré disk model,
/// in aspect-corrected frame coordinates. This is the τ coordinate of the
/// Corriente Geodésica sweep: the reveal front is the level set
/// `geodesic_field = progress`, so it travels at constant proper velocity
/// along geodesics and accelerates (in frame coordinates) toward the
/// edges, where hyperbolic distance grows without bound. 0 at the centre,
/// 1 at the farthest corner.
pub fn geodesic_field(u: f32, v: f32, center: [f32; 2], ratio: f32) -> f32 {
    // Aspect-corrected coordinates, scaled so every frame point lies
    // strictly inside the unit disk (factor 1.05 of the corner radius).
    let scale = 1.05 * (0.25 * ratio * ratio + 0.25).sqrt();
    let disk = |u: f32, v: f32| [(u - 0.5) * ratio / scale, (v - 0.5) / scale];
    let c = disk(center[0], center[1]);
    let dist = |p: [f32; 2]| {
        let d2 = (p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2);
        let denom = (1. - (p[0].powi(2) + p[1].powi(2))).max(1e-6)
            * (1. - (c[0].powi(2) + c[1].powi(2))).max(1e-6);
        (1. + 2. * d2 / denom).acosh()
    };
    let max = [(0., 0.), (1., 0.), (0., 1.), (1., 1.)]
        .iter()
        .map(|&(cu, cv)| dist(disk(cu, cv)))
        .fold(0., f32::max);
    if max <= 0. {
        0.
    } else {
        (dist(disk(u, v)) / max).clamp(0., 1.)
    }
}

pub fn compose(
    s: Spec,
    i: u64,
    w: usize,
    h: usize,
    a: &[Pixel],
    b: &[Pixel],
    out: &mut [Pixel],
    cache: &mut Fields,
    cancel: &dyn Fn() -> bool,
) -> Result<()> {
    if !s.valid()
        || w == 0
        || h == 0
        || w.checked_mul(h) != Some(a.len())
        || a.len() != b.len()
        || out.len() != a.len()
    {
        return Err("Invalid transition geometry or parameters".into());
    }
    let t = s.progress(i);
    if t == 0. || t == 1. {
        out.copy_from_slice(if t == 0. { a } else { b });
        return Ok(());
    }
    let (a, b, e) = if s.reverse { (b, a, 1. - t) } else { (a, b, t) };
    cache.prepare(s, w, h, cancel)?;
    let [cx, cy] = s.center.map(|x| x as f32 / 1000.);
    let power = s.power as f32 / 1000.;
    let n = s.count as f32;
    let width = s.width as f32 / 1000.;
    let front = |r: f32| {
        if width == 0. {
            f32::from(e >= r)
        } else {
            smooth((e * (1. + width) - r) / width)
        }
    };
    let dir = if s.mirror { -1. } else { 1. };
    let pi = std::f32::consts::PI;
    let ratio = w as f32 / h as f32;
    let maxr = (cx.max(1. - cx) * ratio).hypot(cy.max(1. - cy));
    // Frame constants. Never evaluate the particle trajectories or disk taps per pixel.
    let mut centers = [[0.; 2]; 48];
    if s.kind == Metaballs {
        for (i, c) in centers[..s.count as usize].iter_mut().enumerate() {
            let k = i as i32;
            *c = [
                hash(s.seed, k, 1) + 0.08 * (e * 5. + k as f32).sin(),
                hash(s.seed, k, 2) + 0.08 * (e * 4. + k as f32).cos(),
            ];
        }
    }
    let mut disk = [[0.; 2]; 16];
    if matches!(s.kind, Fog | Frost | Bokeh | Pane) {
        let radius = (0.001 + 0.06 * power)
            * if s.kind == Pane {
                1.
            } else {
                1. - (2. * e - 1.).abs()
            };
        for (i, xy) in disk.iter_mut().enumerate() {
            let d = radius * ((i as f32 + 0.5) / 16.).sqrt();
            let (sn, cs) = (i as f32 * 2.399963).sin_cos();
            *xy = [cs * d / ratio, sn * d];
        }
    }
    let black = Pixel {
        rgb: [0.; 3],
        a: 1.,
    };
    for y in 0..h {
        if cancel() {
            return Err("Transition cancelled".into());
        }
        for x in 0..w {
            let j = y * w + x;
            let u = (x as f32 + 0.5) / w as f32;
            let v = (y as f32 + 0.5) / h as f32;
            let z = if s.mirror { 1. - u } else { u };
            let r = || cache.data[y * w + if s.mirror { w - 1 - x } else { x }] as f32 / 65535.;
            let sa = |x, y| sample(a, w, h, x, y);
            let sb = |x, y| sample(b, w, h, x, y);
            let dx = u - cx;
            let dy = v - cy;
            let rad = || (dx * ratio).hypot(dy) / maxr;
            let mix = |m| a[j].mix(b[j], m);
            out[j] = match s.kind {
                Dissolve => mix(e),
                Wipe => mix(front(z)),
                Push | Slide => {
                    if z < e {
                        sb(u + (1. - e) * dir, v)
                    } else if s.kind == Push {
                        sa(u - e * dir, v)
                    } else {
                        a[j]
                    }
                }
                Black => {
                    if e < 0.5 {
                        a[j].mix(black, 2. * e)
                    } else {
                        black.mix(b[j], 2. * e - 1.)
                    }
                }
                Ink | Paper | Burn => {
                    let m = front(r());
                    let band = 4. * m * (1. - m);
                    match s.kind {
                        Ink => shade(mix(m), 1. - 0.8 * band, [0.; 3]),
                        Paper => {
                            shade(mix(m), 1. - 0.4 * band, [smooth((m - 0.35) * 5.) * band; 3])
                        }
                        _ => shade(
                            mix(m),
                            1. - band,
                            [band * 2.8, band * (1. - m) * 1.6, band * (1. - m).powi(4)],
                        ),
                    }
                }
                Melt => {
                    let q = ((e - r()) / 0.45).clamp(0., 1.);
                    let d = q * q;
                    if v < d {
                        b[j]
                    } else {
                        sa(u, (v - d) / (1. + q * power))
                    }
                }
                Metaballs => {
                    let mut f = 0.;
                    for &[x, y] in &centers[..s.count as usize] {
                        f += 1. / ((u - x).powi(2) + (v - y).powi(2) + 0.00001);
                    }
                    mix(smooth((f * e.powi(4) / n - 0.35) / (0.02 + width)))
                }
                Hole | Eclipse => {
                    let q = 1. - (2. * e - 1.).abs();
                    let x = if s.kind == Hole {
                        dx
                    } else {
                        dx - (2. * e - 1.) * dir
                    };
                    let d = (x * ratio).hypot(dy) / maxr;
                    let l = 1. + power * q / (d * d + 0.02);
                    let p = if s.kind == Hole {
                        if e < 0.5 {
                            sa(cx + dx * l, cy + dy * l)
                        } else {
                            sb(cx + dx * l, cy + dy * l)
                        }
                    } else {
                        mix(f32::from(e >= 0.5))
                    };
                    let edge = d - 1.1 * q;
                    shade(
                        black.mix(p, smooth(edge * 90.)),
                        1. - 0.85 * q,
                        [1.6, 0.95, 0.45].map(|v| v * q * (-edge.abs() * 65.).exp()),
                    )
                }
                Planet => {
                    let d = rad() / (1. - e);
                    let k = smooth(e * 3.);
                    let theta = (dy.atan2(dx * ratio) / pi).abs();
                    sa(u + k * (theta - u), v + k * (d - v)).mix(b[j], smooth((d - 0.97) * 34.))
                }
                Strips => {
                    let f = (z * n).fract();
                    let (p, c) = if f < 1. - e {
                        let l = f / (1. - e);
                        (sa(u + dir * (l - f) / n, v), l)
                    } else {
                        let l = (f - 1. + e) / e;
                        (sb(u + dir * (l - f) / n, v), l)
                    };
                    shade(p, 1., [0.25 * power * (pi * c).sin() * (pi * e).sin(); 3])
                }
                Shock => {
                    let d = rad() - e;
                    let band = (-(d / (width + 0.005)).powi(2)).exp();
                    let k = 1. + band * power * 0.3 * (d * n * 6.).sin();
                    let p = sa(cx + k * dx, cy + k * dy)
                        .mix(sb(cx + k * dx, cy + k * dy), front(rad()));
                    shade(p, 1., [0.15 * band; 3])
                }
                Drum => {
                    let angle = (2. * v - 1.).asin() / pi + e;
                    let k = smooth(e.min(1. - e) / 0.15);
                    let t = (angle + 0.5).fract();
                    let p = if angle < 0.5 { sa(u, t) } else { sb(u, t) };
                    mix(e).mix(
                        shade(
                            p,
                            0.55 + 0.45 * (1. - (2. * v - 1.).powi(2)).sqrt(),
                            [0.; 3],
                        ),
                        k,
                    )
                }
                Droste => {
                    let scale = 0.12 + power * 0.25;
                    let mut k = scale.powf(-e);
                    let mut depth = 0;
                    while (dx * k).abs().max((dy * k).abs()) < scale * 0.5 && depth < 8 {
                        k /= scale;
                        depth += 1
                    }
                    let p = if depth % 2 == 0 {
                        sa(cx + k * dx, cy + k * dy)
                    } else {
                        sb(cx + k * dx, cy + k * dy)
                    };
                    a[j].mix(p, smooth(e / 0.1))
                        .mix(b[j], smooth((e - 0.85) / 0.15))
                }
                Fog | Frost | Bokeh | Pane => {
                    let q = 1. - (2. * e - 1.).abs();
                    let k = smooth((e - 0.46) / 0.08);
                    let pane = (z - e * (1. + width) + width) / (width + 0.001);
                    let strength = match s.kind {
                        Fog => smooth(2.6 * q - noise(s.seed, z * n - e, v * n)),
                        Frost => smooth((q - r()) * 12.),
                        Pane => smooth(15. * pane) * smooth(15. * (1. - pane)),
                        _ => 1.,
                    };
                    let base = if s.kind == Pane {
                        mix(smooth(1. - pane))
                    } else {
                        mix(k)
                    };
                    if strength == 0. {
                        base
                    } else {
                        let mut avg = Pixel::default();
                        let mut weight = 0.;
                        let amount = if s.kind == Pane { smooth(1. - pane) } else { k };
                        for &[x, y] in &disk {
                            let xx = u + x;
                            let yy = v + y;
                            let p = if amount == 0. {
                                sa(xx, yy)
                            } else if amount == 1. {
                                sb(xx, yy)
                            } else {
                                sa(xx, yy).mix(sb(xx, yy), amount)
                            };
                            let gain = if s.kind == Bokeh {
                                1. + 5.
                                    * smooth(
                                        (0.2126 * p.rgb[0] + 0.7152 * p.rgb[1] + 0.0722 * p.rgb[2]
                                            - 0.8)
                                            * 5.,
                                    )
                            } else {
                                1.
                            };
                            weight += gain;
                            avg = avg.mix(p, gain / weight);
                        }
                        let veil = match s.kind {
                            Frost => 0.12,
                            Fog => 0.25,
                            Pane => 0.08,
                            _ => 0.,
                        };
                        base.mix(shade(avg, 1. - veil, [veil; 3]), strength)
                    }
                }
                Rain => {
                    let (d, _, a0, b0) = cell(s.seed, u * n * ratio, v * n + e);
                    let q = smooth(
                        (e - hash(!s.seed, a0.floor() as i32, b0.floor() as i32) * 0.6) * 3.,
                    );
                    let r = 0.45 * q;
                    let x = a0 / (n * ratio);
                    let y = (b0 - e) / n;
                    let lens = sb(x - (u - x) * 1.8, y - (v - y) * 1.8);
                    let glint =
                        smooth(1. - ((u - x + 0.08 / n) * ratio).hypot(v - y + 0.08 / n) * n * 10.)
                            * q;
                    shade(a[j], 1. - 0.15 * e, [0.15 * e; 3])
                        .mix(
                            shade(lens, 1. - 0.4 * smooth((d - r + 0.1) * 10.), [glint; 3]),
                            smooth((r - d) * 35.),
                        )
                        .mix(b[j], smooth((e - 0.85) / 0.15))
                }
                Shatter => {
                    let mut p = b[j];
                    for offset in 0..8 {
                        let q = (e - offset as f32 * 0.07).max(0.);
                        let tx = cx + dx / (1. + q);
                        let ty = v - q * q * 1.7;
                        if !(0.0..1.).contains(&ty) {
                            continue;
                        }
                        let (d, d2, x, y) = cell(s.seed, tx * n * ratio, ty * n);
                        let delay = ((((x / (n * ratio) - cx) * ratio).hypot(y / n - cy) / maxr
                            * 7.)
                            .floor() as usize)
                            .min(7);
                        if delay == offset {
                            p = shade(
                                sa(tx, ty),
                                1. - smooth((0.04 - (d2 - d)) * 25.) * smooth(e * 10.),
                                [0.; 3],
                            );
                        }
                    }
                    p.mix(b[j], smooth((e - 0.87) / 0.13))
                }
                Drop => {
                    let mut p = a[j];
                    let col = (z * n * ratio) as i32;
                    for row in 0..s.count as i32 {
                        let delay = hash(s.seed, col, row) * 0.55;
                        let q = ((e - delay) / 0.45).clamp(0., 1.);
                        let yy = v + 1. - crate::layer_fx::progress(Ease::Bounce, q);
                        if (yy * n).floor() as i32 == row {
                            p = sb(u, yy);
                        }
                    }
                    p
                }
                Hex => {
                    let x = z * n * ratio;
                    let y = v * n;
                    let mut center = (0., 0.);
                    let mut d = 10.;
                    for j in (y / 0.866).round() as i32 - 1..=(y / 0.866).round() as i32 + 1 {
                        let offset = (j & 1) as f32 * 0.5;
                        let xx = (x - offset).round() + offset;
                        let yy = j as f32 * 0.866;
                        let dist = (x - xx).hypot(y - yy);
                        if dist < d {
                            d = dist;
                            center = (xx, yy);
                        }
                    }
                    let t = smooth(
                        (e - 0.65
                            * ((center.0 / n - cx * ratio).hypot(center.1 / n - cy) / maxr)
                                .min(1.))
                            / 0.35,
                    );
                    let k = (t * pi).cos();
                    let yy = (y - center.1) / k.abs().max(0.001);
                    let xx = (x - center.0).abs();
                    if xx * 0.5 + yy.abs() * 0.866 > 0.5 {
                        black
                    } else {
                        let vy = (center.1 + yy) / n;
                        shade(
                            if k >= 0. { sa(u, vy) } else { sb(u, vy) },
                            0.35 + 0.65 * k.abs(),
                            [0.; 3],
                        )
                    }
                }
                Dust => {
                    let mut p = b[j];
                    for k in 0..8 {
                        let q = k as f32 / 8.;
                        let x = u - dir * q * q * power;
                        let y = v + q * 0.12;
                        if !(0.0..1.).contains(&x) || y >= 1. {
                            continue;
                        }
                        let d = cache.data[((y * h as f32) as usize).min(h - 1) * w
                            + (((if s.mirror { 1. - x } else { x }) * w as f32) as usize)
                                .min(w - 1)] as f32
                            / 65535.;
                        let age = ((e - d * 0.65) / 0.35).clamp(0., 1.);
                        if (q - age).abs() < 0.064 {
                            p = p.mix(sa(x, y), 1. - age);
                        }
                    }
                    p
                }
                Ramp => mix(smooth((e - 0.44) / 0.12)),
                Slit => mix(front(z)),
                Echo | Flow | Morphing => mix(e),
                LumaWipe => {
                    let y = pixel_luma(a[j]);
                    mix(front(if s.mirror { 1. - y } else { y }))
                }
                Geodesic => {
                    let d = geodesic_field(u, v, [cx, cy], ratio);
                    mix(front(if s.mirror { 1. - d } else { d }))
                }
            };
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn endpoints_determinism() {
        let a = vec![Pixel::from_straight([1.5, 0.1, 0.2], 0.7); 143];
        let b = vec![Pixel::from_straight([0.2, 1., 0.], 1.); 143];
        let mut cache = Fields::default();
        for &(kind, _) in MENU {
            for reverse in [true, false] {
                let s = Spec {
                    kind,
                    reverse,
                    ..Default::default()
                };
                let mut out = a.clone();
                for (i, expected) in [(0, &a), (9, &b)] {
                    compose(s, i, 13, 11, &a, &b, &mut out, &mut cache, &|| false).unwrap();
                    assert_eq!(&out, expected);
                }
                compose(s, 4, 13, 11, &a, &b, &mut out, &mut cache, &|| false).unwrap();
                let first = out.clone();
                compose(
                    s,
                    4,
                    13,
                    11,
                    &a,
                    &b,
                    &mut out,
                    &mut Fields::default(),
                    &|| false,
                )
                .unwrap();
                assert_eq!(out, first);
                assert!(out.iter().flat_map(|p| p.rgb).all(f32::is_finite));
            }
        }
    }
}

#[cfg(test)]
mod luma_geodesic_tests {
    use super::*;

    fn spec(kind: Kind) -> Spec {
        Spec {
            kind,
            duration: 11,
            width: 0,
            ease: Ease::Linear,
            ..Default::default()
        }
    }

    #[test]
    fn luma_wipe_reveals_dark_first_exact() {
        // Outgoing: black | gray | white columns. Incoming: solid red.
        let a: Vec<Pixel> = [0., 0.5, 1.]
            .iter()
            .map(|y| Pixel::from_straight([*y; 3], 1.))
            .collect();
        let b = vec![Pixel::from_straight([1., 0., 0.], 1.); 3];
        let mut out = vec![Pixel::default(); 3];
        let mut cache = Fields::default();
        // Progress 0.3 (frame 3 of 11, linear): only black (luma 0) revealed.
        compose(spec(LumaWipe), 3, 3, 1, &a, &b, &mut out, &mut cache, &|| false).unwrap();
        assert_eq!(out[0], b[0]);
        assert_eq!(out[1], a[1]);
        assert_eq!(out[2], a[2]);
        // Progress 0.6: black and gray revealed, white not yet.
        compose(spec(LumaWipe), 6, 3, 1, &a, &b, &mut out, &mut cache, &|| false).unwrap();
        assert_eq!(out[1], b[1]);
        assert_eq!(out[2], a[2]);
        // Mirror reveals bright first.
        let mirrored = Spec { mirror: true, ..spec(LumaWipe) };
        compose(mirrored, 3, 3, 1, &a, &b, &mut out, &mut cache, &|| false).unwrap();
        assert_eq!(out[2], b[2]);
        assert_eq!(out[0], a[0]);
        // Softness: width 200 (0.2), progress 0.5, gray luma 0.5 sits at
        // smooth((0.5*1.2-0.5)/0.2)=smooth(0.5)=0.5 exactly.
        let soft = Spec { width: 200, ..spec(LumaWipe) };
        compose(soft, 5, 3, 1, &a, &b, &mut out, &mut cache, &|| false).unwrap();
        assert!((out[1].rgb[0] - 0.75).abs() < 1e-6 && (out[1].rgb[1] - 0.25).abs() < 1e-6);
        // Monotonic coverage: revealed fraction never decreases with time
        // on a luma gradient.
        let grad: Vec<Pixel> = (0..64)
            .map(|i| Pixel::from_straight([i as f32 / 63.; 3], 1.))
            .collect();
        let red = vec![Pixel::from_straight([1., 0., 0.], 1.); 64];
        let mut prev = 0usize;
        for frame in 0..11 {
            let mut o = vec![Pixel::default(); 64];
            compose(spec(LumaWipe), frame, 64, 1, &grad, &red, &mut o, &mut cache, &|| false)
                .unwrap();
            let revealed = o.iter().filter(|p| **p == red[0]).count();
            assert!(revealed >= prev, "frame {frame}: {revealed} < {prev}");
            prev = revealed;
        }
        assert_eq!(prev, 64);
    }

    #[test]
    fn geodesic_field_properties_measured() {
        let ratio = 16. / 9.;
        let center = [0.5, 0.5];
        assert_eq!(geodesic_field(0.5, 0.5, center, ratio), 0.);
        // Farthest corner is exactly 1 (all corners equal from centre).
        for (u, v) in [(0., 0.), (1., 0.), (0., 1.), (1., 1.)] {
            assert!((geodesic_field(u, v, center, ratio) - 1.).abs() < 1e-6);
        }
        // Symmetry left/right and monotonicity along a ray to the corner.
        let mut prev = 0.;
        for i in 0..=10 {
            let t = i as f32 / 10.;
            let d = geodesic_field(0.5 + 0.5 * t, 0.5 + 0.5 * t, center, ratio);
            let mirrored = geodesic_field(0.5 - 0.5 * t, 0.5 + 0.5 * t, center, ratio);
            assert!((d - mirrored).abs() < 1e-6);
            assert!(d >= prev, "not monotonic at {t}");
            prev = d;
        }
        // Proper-time signature: at half the frame distance to the corner,
        // the geodesic field is well below the Euclidean fraction 0.5 —
        // the front covers the outer half faster in frame coordinates.
        let half = geodesic_field(0.75, 0.75, center, ratio);
        eprintln!("GEODESIC field at half-distance to corner = {half:.4} (euclidean 0.5)");
        assert!(half < 0.42, "geodesic field {half} should lag euclidean");
        // Reveal order in compose: centre first, corners last.
        let a = vec![Pixel::from_straight([0., 0., 0.], 1.); 9];
        let b = vec![Pixel::from_straight([1., 1., 1.], 1.); 9];
        let mut out = vec![Pixel::default(); 9];
        let mut cache = Fields::default();
        compose(spec(Geodesic), 2, 3, 3, &a, &b, &mut out, &mut cache, &|| false).unwrap();
        assert_eq!(out[4], b[4], "centre revealed first");
        assert_eq!(out[0], a[0], "corner not yet");
        // Corner pixel centre has field ~0.40, so by progress 0.5 it is in.
        compose(spec(Geodesic), 5, 3, 3, &a, &b, &mut out, &mut cache, &|| false).unwrap();
        assert_eq!(out[0], b[0]);
        compose(spec(Geodesic), 10, 3, 3, &a, &b, &mut out, &mut cache, &|| false).unwrap();
        assert_eq!(out, b);
        // Requirements advertise the controls these kinds actually use.
        assert!(spec(LumaWipe).requirements().softness);
        assert!(spec(LumaWipe).requirements().mirror);
        assert!(spec(Geodesic).requirements().center);
        assert!(spec(Geodesic).requirements().softness);
    }
}
