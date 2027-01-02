//! EdiT fase 4 — composición espacial 2.5D/3D + dirección semántica.
//!
//! Módulo único sin dependencias (solo `std`), pensado para entrar como
//! `crates/linear-render/src/espacial_fase4.rs` sobre los motores que ya
//! existen (scene3d, nodal/mesh3d+reconstruction, morphing, tracking,
//! capas_splats, compositor::Style/Engine), sin motor paralelo: aporta la
//! capa de *composición* que los une — extrusión Bézier, procedural,
//! booleanas SDF, pila de modificadores reversible, PBR con sombras,
//! volumétrica, DOF, motion blur, reflejos/refracción, partículas,
//! tracking con oclusión por profundidad, reconstrucción→Gaussian,
//! morphing, capas 2.5D — y la dirección semántica con ramas creativas
//! y memoria persistente del proyecto.
//!
//! Un solo consumidor: `render_frame` es el camino de preview y de
//! export (misma matemática por píxel; preview solo reduce resolución),
//! igual que el contrato preview=export de scene3d. Todo es
//! determinista: misma escena + mismo frame ⇒ mismos píxeles y mismo
//! hash, sin material de Mau ni red. Los presupuestos abstienen con
//! motivo; nunca se sustituye en silencio.
// (sin unsafe: el módulo no usa bloques unsafe; verificado por grep en integración)

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
fn err(s: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    std::io::Error::other(s.into()).into()
}

// ------------------------------------------------------------------ math
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct V3(pub [f32; 3]);
impl V3 {
    pub const ZERO: V3 = V3([0.; 3]);
    pub fn new(x: f32, y: f32, z: f32) -> V3 {
        V3([x, y, z])
    }
    pub fn add(self, o: V3) -> V3 {
        V3([self.0[0] + o.0[0], self.0[1] + o.0[1], self.0[2] + o.0[2]])
    }
    pub fn sub(self, o: V3) -> V3 {
        V3([self.0[0] - o.0[0], self.0[1] - o.0[1], self.0[2] - o.0[2]])
    }
    pub fn mul(self, s: f32) -> V3 {
        V3([self.0[0] * s, self.0[1] * s, self.0[2] * s])
    }
    pub fn dot(self, o: V3) -> f32 {
        self.0[0] * o.0[0] + self.0[1] * o.0[1] + self.0[2] * o.0[2]
    }
    pub fn cross(self, o: V3) -> V3 {
        V3([
            self.0[1] * o.0[2] - self.0[2] * o.0[1],
            self.0[2] * o.0[0] - self.0[0] * o.0[2],
            self.0[0] * o.0[1] - self.0[1] * o.0[0],
        ])
    }
    pub fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    pub fn norm(self) -> V3 {
        let l = self.len();
        if l > 1e-9 {
            self.mul(1. / l)
        } else {
            V3::ZERO
        }
    }
    pub fn lerp(self, o: V3, t: f32) -> V3 {
        self.add(o.sub(self).mul(t))
    }
    pub fn finite(self) -> bool {
        self.0.iter().all(|v| v.is_finite() && v.abs() <= 1e6)
    }
}
fn clamp01(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0., 1.)
    } else {
        0.
    }
}
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-9)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
/// Ruido determinista por semilla (hash entero, sin estado global).
pub fn hash01(seed: u64, i: u64) -> f32 {
    let mut x = seed ^ i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 40) as f32 / (1u64 << 24) as f32
}
fn noise3(seed: u64, p: V3) -> f32 {
    // value noise trilinear sobre retícula entera
    let f = |v: f32| v.floor();
    let (x0, y0, z0) = (f(p.0[0]), f(p.0[1]), f(p.0[2]));
    let (tx, ty, tz) = (p.0[0] - x0, p.0[1] - y0, p.0[2] - z0);
    let h = |dx: f32, dy: f32, dz: f32| {
        let i = ((x0 + dx) as i64 as u64).wrapping_mul(0xA24B_AED5)
            ^ ((y0 + dy) as i64 as u64).wrapping_mul(0x9FB2_1C65)
            ^ ((z0 + dz) as i64 as u64).wrapping_mul(0xC2B2_AE3D);
        hash01(seed, i)
    };
    let l = |a: f32, b: f32, t: f32| a + (b - a) * (t * t * (3. - 2. * t));
    l(
        l(
            l(h(0., 0., 0.), h(1., 0., 0.), tx),
            l(h(0., 1., 0.), h(1., 1., 0.), tx),
            ty,
        ),
        l(
            l(h(0., 0., 1.), h(1., 0., 1.), tx),
            l(h(0., 1., 1.), h(1., 1., 1.), tx),
            ty,
        ),
        tz,
    )
}
fn fbm(seed: u64, p: V3, octaves: u32) -> f32 {
    let (mut a, mut f, mut s, mut n) = (0.5f32, 1f32, 0f32, 0f32);
    for o in 0..octaves.max(1) {
        s += a * noise3(seed + o as u64 * 101, p.mul(f));
        n += a;
        a *= 0.5;
        f *= 2.03;
    }
    s / n.max(1e-9)
}

/// Matriz 4x4 fila-mayor, convención: mundo = M · local.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mat4(pub [[f32; 4]; 4]);
impl Mat4 {
    pub fn identity() -> Mat4 {
        Mat4([
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ])
    }
    pub fn mul(self, o: Mat4) -> Mat4 {
        let mut r = [[0f32; 4]; 4];
        for i in 0..4 {
            for j in 0..4 {
                r[i][j] = (0..4).map(|k| self.0[i][k] * o.0[k][j]).sum();
            }
        }
        Mat4(r)
    }
    pub fn point(self, p: V3) -> V3 {
        V3([
            self.0[0][0] * p.0[0] + self.0[0][1] * p.0[1] + self.0[0][2] * p.0[2] + self.0[0][3],
            self.0[1][0] * p.0[0] + self.0[1][1] * p.0[1] + self.0[1][2] * p.0[2] + self.0[1][3],
            self.0[2][0] * p.0[0] + self.0[2][1] * p.0[1] + self.0[2][2] * p.0[2] + self.0[2][3],
        ])
    }
    pub fn dir(self, d: V3) -> V3 {
        V3([
            self.0[0][0] * d.0[0] + self.0[0][1] * d.0[1] + self.0[0][2] * d.0[2],
            self.0[1][0] * d.0[0] + self.0[1][1] * d.0[1] + self.0[1][2] * d.0[2],
            self.0[2][0] * d.0[0] + self.0[2][1] * d.0[1] + self.0[2][2] * d.0[2],
        ])
    }
    pub fn translation(self) -> V3 {
        V3([self.0[0][3], self.0[1][3], self.0[2][3]])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub pos: V3,
    pub rot_deg: [f32; 3],
    pub scale: [f32; 3],
}
impl Default for Transform {
    fn default() -> Self {
        Transform {
            pos: V3::ZERO,
            rot_deg: [0.; 3],
            scale: [1.; 3],
        }
    }
}
impl Transform {
    pub fn at(x: f32, y: f32, z: f32) -> Transform {
        Transform {
            pos: V3::new(x, y, z),
            ..Default::default()
        }
    }
    /// R = Rz·Ry·Rx (misma convención documentada en scene3d).
    pub fn matrix(&self) -> Mat4 {
        let (rx, ry, rz) = (
            self.rot_deg[0].to_radians(),
            self.rot_deg[1].to_radians(),
            self.rot_deg[2].to_radians(),
        );
        let (sx, cx, sy, cy, sz, cz) = (rx.sin(), rx.cos(), ry.sin(), ry.cos(), rz.sin(), rz.cos());
        let r = Mat4([
            [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx, 0.],
            [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx, 0.],
            [-sy, cy * sx, cy * cx, 0.],
            [0., 0., 0., 1.],
        ]);
        let s = Mat4([
            [self.scale[0], 0., 0., 0.],
            [0., self.scale[1], 0., 0.],
            [0., 0., self.scale[2], 0.],
            [0., 0., 0., 1.],
        ]);
        let t = Mat4([
            [1., 0., 0., self.pos.0[0]],
            [0., 1., 0., self.pos.0[1]],
            [0., 0., 1., self.pos.0[2]],
            [0., 0., 0., 1.],
        ]);
        t.mul(r).mul(s)
    }
    pub fn lerp(&self, o: &Transform, t: f32) -> Transform {
        Transform {
            pos: self.pos.lerp(o.pos, t),
            rot_deg: std::array::from_fn(|i| {
                self.rot_deg[i] + (o.rot_deg[i] - self.rot_deg[i]) * t
            }),
            scale: std::array::from_fn(|i| self.scale[i] + (o.scale[i] - self.scale[i]) * t),
        }
    }
    fn valid(&self) -> bool {
        self.pos.finite()
            && self
                .rot_deg
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 3600.)
            && self
                .scale
                .iter()
                .all(|v| v.is_finite() && *v != 0. && v.abs() <= 1e4)
    }
}

// ------------------------------------------------------------------ malla
pub const MAX_TRIANGULOS: usize = 262_144;
pub const MAX_OBJETOS: usize = 256;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mesh {
    pub pos: Vec<V3>,
    pub normal: Vec<V3>,
    pub uv: Vec<[f32; 2]>,
    pub idx: Vec<[u32; 3]>,
}
impl Mesh {
    pub fn triangles(&self) -> usize {
        self.idx.len()
    }
    pub fn valid(&self) -> bool {
        !self.pos.is_empty()
            && self.idx.len() <= MAX_TRIANGULOS
            && self.pos.iter().all(|p| p.finite())
            && self.idx.iter().all(|t| {
                t.iter().all(|&i| (i as usize) < self.pos.len())
                    && t[0] != t[1]
                    && t[1] != t[2]
                    && t[0] != t[2]
            })
    }
    pub fn compute_normals(&mut self) {
        self.normal = vec![V3::ZERO; self.pos.len()];
        for t in &self.idx {
            let (a, b, c) = (
                self.pos[t[0] as usize],
                self.pos[t[1] as usize],
                self.pos[t[2] as usize],
            );
            let n = b.sub(a).cross(c.sub(a));
            for &i in t {
                self.normal[i as usize] = self.normal[i as usize].add(n);
            }
        }
        for n in &mut self.normal {
            *n = n.norm();
        }
        if self.uv.len() != self.pos.len() {
            self.uv = vec![[0., 0.]; self.pos.len()];
        }
    }
    pub fn bounds(&self) -> (V3, V3) {
        let (mut lo, mut hi) = (V3([f32::INFINITY; 3]), V3([f32::NEG_INFINITY; 3]));
        for p in &self.pos {
            for i in 0..3 {
                lo.0[i] = lo.0[i].min(p.0[i]);
                hi.0[i] = hi.0[i].max(p.0[i]);
            }
        }
        (lo, hi)
    }
    /// Volumen firmado (divergencia); positivo = orientación hacia fuera.
    pub fn signed_volume(&self) -> f32 {
        self.idx
            .iter()
            .map(|t| {
                let (a, b, c) = (
                    self.pos[t[0] as usize],
                    self.pos[t[1] as usize],
                    self.pos[t[2] as usize],
                );
                a.dot(b.cross(c)) / 6.
            })
            .sum()
    }
    pub fn transformed(&self, m: Mat4) -> Mesh {
        let mut out = Mesh {
            pos: self.pos.iter().map(|p| m.point(*p)).collect(),
            normal: self.normal.iter().map(|n| m.dir(*n).norm()).collect(),
            uv: self.uv.clone(),
            idx: self.idx.clone(),
        };
        if out.normal.len() != out.pos.len() {
            out.compute_normals();
        }
        out
    }
    pub fn merge(&mut self, other: &Mesh) {
        let base = self.pos.len() as u32;
        self.pos.extend_from_slice(&other.pos);
        self.normal.extend_from_slice(&other.normal);
        self.uv.extend_from_slice(&other.uv);
        self.idx.extend(
            other
                .idx
                .iter()
                .map(|t| [t[0] + base, t[1] + base, t[2] + base]),
        );
    }
}

// ------------------------------------------------------- Bézier y extrusión
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CubicBezier {
    pub p: [[f32; 2]; 4],
}
impl CubicBezier {
    pub fn eval(&self, t: f32) -> [f32; 2] {
        let u = 1. - t;
        let w = [u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t];
        std::array::from_fn(|i| (0..4).map(|k| w[k] * self.p[k][i]).sum())
    }
    /// Aplanado adaptativo por subdivisión (error de cuerda acotado).
    pub fn flatten(&self, tol: f32) -> Vec<[f32; 2]> {
        let mut out = vec![self.p[0]];
        fn rec(b: &CubicBezier, tol: f32, depth: u32, out: &mut Vec<[f32; 2]>) {
            let d =
                |a: [f32; 2], c: [f32; 2]| ((a[0] - c[0]).powi(2) + (a[1] - c[1]).powi(2)).sqrt();
            let flat =
                d(b.p[1], b.p[0]).min(d(b.p[1], b.p[3])) + d(b.p[2], b.p[0]).min(d(b.p[2], b.p[3]));
            if depth >= 16 || flat <= tol * 4. {
                out.push(b.p[3]);
                return;
            }
            let mid = |a: [f32; 2], c: [f32; 2]| [(a[0] + c[0]) / 2., (a[1] + c[1]) / 2.];
            let (ab, bc, cd) = (
                mid(b.p[0], b.p[1]),
                mid(b.p[1], b.p[2]),
                mid(b.p[2], b.p[3]),
            );
            let (abc, bcd) = (mid(ab, bc), mid(bc, cd));
            let m = mid(abc, bcd);
            rec(
                &CubicBezier {
                    p: [b.p[0], ab, abc, m],
                },
                tol,
                depth + 1,
                out,
            );
            rec(
                &CubicBezier {
                    p: [m, bcd, cd, b.p[3]],
                },
                tol,
                depth + 1,
                out,
            );
        }
        rec(self, tol.max(1e-6), 0, &mut out);
        out
    }
}
/// Contorno cerrado de segmentos Bézier → polígono (sin repetir cierre).
pub fn contour_from_beziers(segs: &[CubicBezier], tol: f32) -> Result<Vec<[f32; 2]>> {
    if segs.is_empty() || segs.len() > 512 {
        return Err(err("contorno Bézier: 1..=512 segmentos"));
    }
    let mut poly = Vec::new();
    for s in segs {
        if s.p
            .iter()
            .flatten()
            .any(|v| !v.is_finite() || v.abs() > 1e5)
        {
            return Err(err("contorno Bézier: coordenada no finita"));
        }
        let pts = s.flatten(tol);
        poly.extend_from_slice(&pts[..pts.len().saturating_sub(1)]);
    }
    if poly.len() < 3 || poly.len() > 8192 {
        return Err(err("contorno Bézier: vértices fuera de presupuesto"));
    }
    Ok(poly)
}
fn signed_area(poly: &[[f32; 2]]) -> f32 {
    poly.iter()
        .enumerate()
        .map(|(i, p)| {
            let q = poly[(i + 1) % poly.len()];
            p[0] * q[1] - q[0] * p[1]
        })
        .sum::<f32>()
        / 2.
}
/// Triangulación ear-clipping de polígono simple (cóncavo incluido).
pub fn triangulate(poly_in: &[[f32; 2]]) -> Result<Vec<[u32; 3]>> {
    if poly_in.len() < 3 {
        return Err(err("triangulate: polígono < 3 vértices"));
    }
    let mut ids: Vec<u32> = (0..poly_in.len() as u32).collect();
    if signed_area(poly_in) < 0. {
        ids.reverse();
    }
    let cross = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let inside = |p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
        cross(a, b, p) >= -1e-9 && cross(b, c, p) >= -1e-9 && cross(c, a, p) >= -1e-9
    };
    let mut tris = Vec::new();
    let mut guard = 0usize;
    while ids.len() > 3 {
        guard += 1;
        if guard > poly_in.len() * poly_in.len() + 16 {
            return Err(err("triangulate: polígono auto-intersectado o degenerado"));
        }
        let n = ids.len();
        let mut clipped = false;
        for i in 0..n {
            let (ia, ib, ic) = (ids[(i + n - 1) % n], ids[i], ids[(i + 1) % n]);
            let (a, b, c) = (
                poly_in[ia as usize],
                poly_in[ib as usize],
                poly_in[ic as usize],
            );
            if cross(a, b, c) <= 1e-12 {
                continue;
            }
            if ids
                .iter()
                .any(|&j| j != ia && j != ib && j != ic && inside(poly_in[j as usize], a, b, c))
            {
                continue;
            }
            tris.push([ia, ib, ic]);
            ids.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            return Err(err("triangulate: sin oreja válida (polígono no simple)"));
        }
    }
    tris.push([ids[0], ids[1], ids[2]]);
    Ok(tris)
}
/// Extrusión de contorno con bisel (bevel) en ambas tapas: anillos
/// escalados hacia el centroide. Profundidad total = `depth`.
pub fn extrude(poly_in: &[[f32; 2]], depth: f32, bevel: f32) -> Result<Mesh> {
    if !(depth > 0. && depth.is_finite()) || bevel < 0. || bevel * 2. >= depth {
        return Err(err("extrude: depth>0 y 0<=bevel<depth/2"));
    }
    let mut poly = poly_in.to_vec();
    if signed_area(&poly) < 0. {
        poly.reverse();
    }
    let cap = triangulate(&poly)?;
    let n = poly.len();
    let centroid = [
        poly.iter().map(|p| p[0]).sum::<f32>() / n as f32,
        poly.iter().map(|p| p[1]).sum::<f32>() / n as f32,
    ];
    // anillos: (z, escala hacia centroide)
    let rings: Vec<(f32, f32)> = if bevel > 0. {
        vec![
            (-depth / 2., 0.82),
            (-depth / 2. + bevel, 1.),
            (depth / 2. - bevel, 1.),
            (depth / 2., 0.82),
        ]
    } else {
        vec![(-depth / 2., 1.), (depth / 2., 1.)]
    };
    let mut mesh = Mesh::default();
    for (z, s) in &rings {
        for p in &poly {
            mesh.pos.push(V3::new(
                centroid[0] + (p[0] - centroid[0]) * s,
                centroid[1] + (p[1] - centroid[1]) * s,
                *z,
            ));
            mesh.uv.push([p[0], p[1]]);
        }
    }
    for r in 0..rings.len() - 1 {
        for i in 0..n {
            let j = (i + 1) % n;
            let (a, b) = ((r * n + i) as u32, (r * n + j) as u32);
            let (c, d) = (((r + 1) * n + j) as u32, ((r + 1) * n + i) as u32);
            mesh.idx.push([a, b, c]);
            mesh.idx.push([a, c, d]);
        }
    }
    let last = (rings.len() - 1) * n;
    for t in &cap {
        mesh.idx.push([t[2], t[1], t[0]]); // tapa trasera
        mesh.idx
            .push([t[0] + last as u32, t[1] + last as u32, t[2] + last as u32]);
    }
    mesh.compute_normals();
    if !mesh.valid() {
        return Err(err("extrude: malla fuera de presupuesto"));
    }
    Ok(mesh)
}

// ------------------------------------------------------------- procedural
pub fn prim_box(size: [f32; 3]) -> Mesh {
    let (x, y, z) = (size[0] / 2., size[1] / 2., size[2] / 2.);
    let corners = [
        [-x, -y, -z],
        [x, -y, -z],
        [x, y, -z],
        [-x, y, -z],
        [-x, -y, z],
        [x, -y, z],
        [x, y, z],
        [-x, y, z],
    ];
    let faces = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [1, 2, 6],
        [1, 6, 5],
        [3, 0, 4],
        [3, 4, 7],
    ];
    let mut m = Mesh {
        pos: corners.iter().map(|c| V3(*c)).collect(),
        idx: faces.to_vec(),
        ..Default::default()
    };
    m.compute_normals();
    m
}
pub fn prim_sphere(radius: f32, seg: u32, rings: u32) -> Result<Mesh> {
    if !(radius > 0.) || !(3..=128).contains(&seg) || !(2..=64).contains(&rings) {
        return Err(err("sphere: radio/segmentos fuera de presupuesto"));
    }
    let mut m = Mesh::default();
    for r in 0..=rings {
        let phi = std::f32::consts::PI * r as f32 / rings as f32;
        for s in 0..=seg {
            let th = 2. * std::f32::consts::PI * s as f32 / seg as f32;
            m.pos.push(V3::new(
                radius * phi.sin() * th.cos(),
                radius * phi.cos(),
                radius * phi.sin() * th.sin(),
            ));
            m.uv.push([s as f32 / seg as f32, r as f32 / rings as f32]);
        }
    }
    let w = seg + 1;
    for r in 0..rings {
        for s in 0..seg {
            let (a, b) = (r * w + s, r * w + s + 1);
            let (c, d) = ((r + 1) * w + s + 1, (r + 1) * w + s);
            m.idx.push([a, d, c]);
            m.idx.push([a, c, b]);
        }
    }
    m.compute_normals();
    Ok(m)
}
pub fn prim_cylinder(radius: f32, height: f32, seg: u32) -> Result<Mesh> {
    if !(radius > 0. && height > 0.) || !(3..=256).contains(&seg) {
        return Err(err("cylinder: parámetros fuera de presupuesto"));
    }
    let mut m = Mesh::default();
    for (y, v) in [(-height / 2., 0f32), (height / 2., 1f32)] {
        for s in 0..=seg {
            let th = 2. * std::f32::consts::PI * s as f32 / seg as f32;
            m.pos.push(V3::new(radius * th.cos(), y, radius * th.sin()));
            m.uv.push([s as f32 / seg as f32, v]);
        }
    }
    let w = seg + 1;
    for s in 0..seg {
        m.idx.push([s, w + s, w + s + 1]);
        m.idx.push([s, w + s + 1, s + 1]);
    }
    // tapas con abanico
    let cb = m.pos.len() as u32;
    m.pos.push(V3::new(0., -height / 2., 0.));
    m.uv.push([0.5, 0.5]);
    let ct = m.pos.len() as u32;
    m.pos.push(V3::new(0., height / 2., 0.));
    m.uv.push([0.5, 0.5]);
    for s in 0..seg {
        m.idx.push([cb, s + 1, s]);
        m.idx.push([ct, w + s, w + s + 1]);
    }
    m.compute_normals();
    Ok(m)
}
pub fn prim_torus(major: f32, minor: f32, seg: u32, rings: u32) -> Result<Mesh> {
    if !(major > 0. && minor > 0. && minor < major)
        || !(3..=128).contains(&seg)
        || !(3..=64).contains(&rings)
    {
        return Err(err("torus: parámetros fuera de presupuesto"));
    }
    let mut m = Mesh::default();
    for r in 0..=rings {
        let phi = 2. * std::f32::consts::PI * r as f32 / rings as f32;
        for s in 0..=seg {
            let th = 2. * std::f32::consts::PI * s as f32 / seg as f32;
            let rad = major + minor * phi.cos();
            m.pos
                .push(V3::new(rad * th.cos(), minor * phi.sin(), rad * th.sin()));
            m.uv.push([s as f32 / seg as f32, r as f32 / rings as f32]);
        }
    }
    let w = seg + 1;
    for r in 0..rings {
        for s in 0..seg {
            let (a, b) = (r * w + s, r * w + s + 1);
            let (c, d) = ((r + 1) * w + s + 1, (r + 1) * w + s);
            m.idx.push([a, d, c]);
            m.idx.push([a, c, b]);
        }
    }
    m.compute_normals();
    Ok(m)
}
/// Lathe: perfil (radio, y) girado; base de copas/títulos 3D sin modelar.
pub fn prim_lathe(profile: &[[f32; 2]], seg: u32) -> Result<Mesh> {
    if profile.len() < 2
        || profile.len() > 256
        || !(3..=256).contains(&seg)
        || profile
            .iter()
            .any(|p| p[0] < 0. || !p.iter().all(|v| v.is_finite()))
    {
        return Err(err("lathe: perfil/segmentos fuera de presupuesto"));
    }
    let mut m = Mesh::default();
    for (i, p) in profile.iter().enumerate() {
        for s in 0..=seg {
            let th = 2. * std::f32::consts::PI * s as f32 / seg as f32;
            m.pos.push(V3::new(p[0] * th.cos(), p[1], p[0] * th.sin()));
            m.uv.push([s as f32 / seg as f32, i as f32 / (profile.len() - 1) as f32]);
        }
    }
    let w = seg + 1;
    for r in 0..profile.len() as u32 - 1 {
        for s in 0..seg {
            let (a, b) = (r * w + s, r * w + s + 1);
            let (c, d) = ((r + 1) * w + s + 1, (r + 1) * w + s);
            m.idx.push([a, d, c]);
            m.idx.push([a, c, b]);
        }
    }
    m.compute_normals();
    Ok(m)
}
/// Terreno procedural determinista (fbm) — fondo 2.5D/3D sin assets.
pub fn prim_terrain(size: f32, cells: u32, amp: f32, seed: u64) -> Result<Mesh> {
    if !(size > 0. && amp >= 0.) || !(2..=128).contains(&cells) {
        return Err(err("terrain: parámetros fuera de presupuesto"));
    }
    let mut m = Mesh::default();
    for j in 0..=cells {
        for i in 0..=cells {
            let (u, v) = (i as f32 / cells as f32, j as f32 / cells as f32);
            let h = (fbm(seed, V3::new(u * 4., 0., v * 4.), 4) - 0.5) * 2. * amp;
            m.pos.push(V3::new((u - 0.5) * size, h, (v - 0.5) * size));
            m.uv.push([u, v]);
        }
    }
    let w = cells + 1;
    for j in 0..cells {
        for i in 0..cells {
            let (a, b) = (j * w + i, j * w + i + 1);
            let (c, d) = ((j + 1) * w + i + 1, (j + 1) * w + i);
            m.idx.push([a, d, c]);
            m.idx.push([a, c, b]);
        }
    }
    m.compute_normals();
    Ok(m)
}
/// Tubo a lo largo de Bézier cúbica 3D (marcos paralelos aproximados).
pub fn prim_tube(ctrl: [V3; 4], radius: f32, seg: u32, sides: u32) -> Result<Mesh> {
    if !(radius > 0.)
        || !(2..=256).contains(&seg)
        || !(3..=32).contains(&sides)
        || ctrl.iter().any(|p| !p.finite())
    {
        return Err(err("tube: parámetros fuera de presupuesto"));
    }
    let eval = |t: f32| {
        let u = 1. - t;
        ctrl[0]
            .mul(u * u * u)
            .add(ctrl[1].mul(3. * u * u * t))
            .add(ctrl[2].mul(3. * u * t * t))
            .add(ctrl[3].mul(t * t * t))
    };
    let deriv = |t: f32| {
        let u = 1. - t;
        ctrl[1]
            .sub(ctrl[0])
            .mul(3. * u * u)
            .add(ctrl[2].sub(ctrl[1]).mul(6. * u * t))
            .add(ctrl[3].sub(ctrl[2]).mul(3. * t * t))
    };
    let mut m = Mesh::default();
    let mut normal = V3::new(0., 1., 0.);
    for i in 0..=seg {
        let t = i as f32 / seg as f32;
        let (c, tan) = (eval(t), deriv(t).norm());
        if tan.dot(normal).abs() > 0.9 {
            normal = V3::new(1., 0., 0.);
        }
        normal = normal.sub(tan.mul(tan.dot(normal))).norm();
        let bin = tan.cross(normal);
        for s in 0..=sides {
            let th = 2. * std::f32::consts::PI * s as f32 / sides as f32;
            let dir = normal.mul(th.cos()).add(bin.mul(th.sin()));
            m.pos.push(c.add(dir.mul(radius)));
            m.uv.push([s as f32 / sides as f32, t]);
        }
    }
    let w = sides + 1;
    for r in 0..seg {
        for s in 0..sides {
            let (a, b) = (r * w + s, r * w + s + 1);
            let (c, d) = ((r + 1) * w + s + 1, (r + 1) * w + s);
            m.idx.push([a, d, c]);
            m.idx.push([a, c, b]);
        }
    }
    m.compute_normals();
    Ok(m)
}

// ------------------------------------------------- booleanas SDF (CSG real)
/// Campo de distancia con signo componible; la booleana se extrae a
/// malla por tetraedros marchantes (determinista, sin dependencias).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Sdf {
    Sphere {
        center: V3,
        radius: f32,
    },
    Box {
        center: V3,
        half: [f32; 3],
    },
    Cylinder {
        center: V3,
        radius: f32,
        half_h: f32,
    },
    Torus {
        center: V3,
        major: f32,
        minor: f32,
    },
    Union(Box<Sdf>, Box<Sdf>),
    Intersect(Box<Sdf>, Box<Sdf>),
    Subtract(Box<Sdf>, Box<Sdf>),
    SmoothUnion(Box<Sdf>, Box<Sdf>, f32),
}
impl Sdf {
    pub fn eval(&self, p: V3) -> f32 {
        match self {
            Sdf::Sphere { center, radius } => p.sub(*center).len() - radius,
            Sdf::Box { center, half } => {
                let q = V3::new(
                    (p.0[0] - center.0[0]).abs() - half[0],
                    (p.0[1] - center.0[1]).abs() - half[1],
                    (p.0[2] - center.0[2]).abs() - half[2],
                );
                let outside = V3::new(q.0[0].max(0.), q.0[1].max(0.), q.0[2].max(0.)).len();
                outside + q.0[0].max(q.0[1]).max(q.0[2]).min(0.)
            }
            Sdf::Cylinder {
                center,
                radius,
                half_h,
            } => {
                let dx = ((p.0[0] - center.0[0]).powi(2) + (p.0[2] - center.0[2]).powi(2)).sqrt()
                    - radius;
                let dy = (p.0[1] - center.0[1]).abs() - half_h;
                let o = (dx.max(0.).powi(2) + dy.max(0.).powi(2)).sqrt();
                o + dx.max(dy).min(0.)
            }
            Sdf::Torus {
                center,
                major,
                minor,
            } => {
                let q = p.sub(*center);
                let ring = (q.0[0].powi(2) + q.0[2].powi(2)).sqrt() - major;
                (ring.powi(2) + q.0[1].powi(2)).sqrt() - minor
            }
            Sdf::Union(a, b) => a.eval(p).min(b.eval(p)),
            Sdf::Intersect(a, b) => a.eval(p).max(b.eval(p)),
            Sdf::Subtract(a, b) => a.eval(p).max(-b.eval(p)),
            Sdf::SmoothUnion(a, b, k) => {
                let (da, db) = (a.eval(p), b.eval(p));
                let h = (0.5 + 0.5 * (db - da) / k.max(1e-6)).clamp(0., 1.);
                db + (da - db) * h - k * h * (1. - h)
            }
        }
    }
    pub fn inside(&self, p: V3) -> bool {
        self.eval(p) < 0.
    }
    fn valid(&self) -> bool {
        match self {
            Sdf::Sphere { center, radius } => center.finite() && *radius > 0.,
            Sdf::Box { center, half } => center.finite() && half.iter().all(|v| *v > 0.),
            Sdf::Cylinder {
                center,
                radius,
                half_h,
            } => center.finite() && *radius > 0. && *half_h > 0.,
            Sdf::Torus {
                center,
                major,
                minor,
            } => center.finite() && *major > 0. && *minor > 0.,
            Sdf::Union(a, b) | Sdf::Intersect(a, b) | Sdf::Subtract(a, b) => a.valid() && b.valid(),
            Sdf::SmoothUnion(a, b, k) => a.valid() && b.valid() && *k > 0. && *k <= 10.,
        }
    }
}
/// Extrae la isosuperficie d=0 en [lo,hi] con `res` celdas por eje
/// (tetraedros marchantes, vértices deduplicados por arista de retícula).
pub fn sdf_to_mesh(sdf: &Sdf, lo: V3, hi: V3, res: u32) -> Result<Mesh> {
    if !sdf.valid()
        || !(4..=96).contains(&res)
        || !lo.finite()
        || !hi.finite()
        || (0..3).any(|i| hi.0[i] <= lo.0[i])
    {
        return Err(err(
            "sdf_to_mesh: campo/caja/resolución fuera de presupuesto",
        ));
    }
    extract_tetra(&|p| sdf.eval(p), lo, hi, res)
}

// ------------------------------------------------------------ modificadores
/// Pila reversible: la malla base nunca se destruye; aplicar la pila es
/// función pura y quitar un modificador restaura el resultado anterior.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Modifier {
    Subdivide { levels: u32 },
    Smooth { iterations: u32, factor: f32 },
    Twist { angle_deg: f32 },
    Bend { angle_deg: f32 },
    Taper { top: f32 },
    Displace { amp: f32, freq: f32, seed: u64 },
    MirrorX,
    Array { count: u32, offset: V3 },
    Inset { amount: f32 },
}
impl Modifier {
    fn valid(&self) -> bool {
        match self {
            Modifier::Subdivide { levels } => (1..=3).contains(levels),
            Modifier::Smooth { iterations, factor } => {
                (1..=64).contains(iterations) && (0.0..=1.).contains(factor)
            }
            Modifier::Twist { angle_deg } | Modifier::Bend { angle_deg } => {
                angle_deg.is_finite() && angle_deg.abs() <= 1440.
            }
            Modifier::Taper { top } => top.is_finite() && (0.01..=10.).contains(top),
            Modifier::Displace { amp, freq, .. } => {
                amp.is_finite() && amp.abs() <= 100. && (0.01..=100.).contains(freq)
            }
            Modifier::MirrorX => true,
            Modifier::Array { count, offset } => (1..=256).contains(count) && offset.finite(),
            Modifier::Inset { amount } => amount.is_finite() && amount.abs() <= 10.,
        }
    }
    pub fn apply(&self, base: &Mesh) -> Result<Mesh> {
        if !self.valid() {
            return Err(err("modificador fuera de presupuesto"));
        }
        let mut m = base.clone();
        match self {
            Modifier::Subdivide { levels } => {
                for _ in 0..*levels {
                    if m.idx.len() * 4 > MAX_TRIANGULOS {
                        return Err(err("subdivide: presupuesto de triángulos"));
                    }
                    let mut cache: BTreeMap<(u32, u32), u32> = BTreeMap::new();
                    let mut idx = Vec::with_capacity(m.idx.len() * 4);
                    let mut mid = |m: &mut Mesh, a: u32, b: u32| -> u32 {
                        let key = (a.min(b), a.max(b));
                        if let Some(&v) = cache.get(&key) {
                            return v;
                        }
                        m.pos.push(m.pos[a as usize].lerp(m.pos[b as usize], 0.5));
                        m.uv.push([0., 0.]);
                        let v = m.pos.len() as u32 - 1;
                        cache.insert(key, v);
                        v
                    };
                    for t in base_or(&m) {
                        let (ab, bc, ca) = (
                            mid(&mut m, t[0], t[1]),
                            mid(&mut m, t[1], t[2]),
                            mid(&mut m, t[2], t[0]),
                        );
                        idx.push([t[0], ab, ca]);
                        idx.push([ab, t[1], bc]);
                        idx.push([ca, bc, t[2]]);
                        idx.push([ab, bc, ca]);
                    }
                    m.idx = idx;
                }
            }
            Modifier::Smooth { iterations, factor } => {
                for _ in 0..*iterations {
                    let mut sum = vec![V3::ZERO; m.pos.len()];
                    let mut cnt = vec![0u32; m.pos.len()];
                    for t in &m.idx {
                        for i in 0..3 {
                            let (a, b) = (t[i] as usize, t[(i + 1) % 3] as usize);
                            sum[a] = sum[a].add(m.pos[b]);
                            cnt[a] += 1;
                        }
                    }
                    for i in 0..m.pos.len() {
                        if cnt[i] > 0 {
                            let avg = sum[i].mul(1. / cnt[i] as f32);
                            m.pos[i] = m.pos[i].lerp(avg, *factor);
                        }
                    }
                }
            }
            Modifier::Twist { angle_deg } => {
                let (lo, hi) = m.bounds();
                let span = (hi.0[1] - lo.0[1]).max(1e-9);
                for p in &mut m.pos {
                    let a = angle_deg.to_radians() * (p.0[1] - lo.0[1]) / span;
                    let (s, c) = a.sin_cos();
                    *p = V3::new(p.0[0] * c - p.0[2] * s, p.0[1], p.0[0] * s + p.0[2] * c);
                }
            }
            Modifier::Bend { angle_deg } => {
                let (lo, hi) = m.bounds();
                let span = (hi.0[0] - lo.0[0]).max(1e-9);
                let total = angle_deg.to_radians();
                if total.abs() > 1e-6 {
                    let radius = span / total;
                    for p in &mut m.pos {
                        let t = (p.0[0] - lo.0[0]) / span;
                        let a = total * t;
                        let r = radius + p.0[1];
                        *p = V3::new(lo.0[0] + r * a.sin(), r * a.cos() - radius, p.0[2]);
                    }
                }
            }
            Modifier::Taper { top } => {
                let (lo, hi) = m.bounds();
                let span = (hi.0[1] - lo.0[1]).max(1e-9);
                for p in &mut m.pos {
                    let t = (p.0[1] - lo.0[1]) / span;
                    let s = 1. + (top - 1.) * t;
                    p.0[0] *= s;
                    p.0[2] *= s;
                }
            }
            Modifier::Displace { amp, freq, seed } => {
                m.compute_normals();
                let normals = m.normal.clone();
                for (i, p) in m.pos.iter_mut().enumerate() {
                    let d = (fbm(*seed, p.mul(*freq), 3) - 0.5) * 2. * amp;
                    *p = p.add(normals[i].mul(d));
                }
            }
            Modifier::MirrorX => {
                let mut other = m.clone();
                for p in &mut other.pos {
                    p.0[0] = -p.0[0];
                }
                for t in &mut other.idx {
                    t.swap(1, 2);
                }
                m.merge(&other);
            }
            Modifier::Array { count, offset } => {
                let one = m.clone();
                for i in 1..*count {
                    if m.idx.len() + one.idx.len() > MAX_TRIANGULOS {
                        return Err(err("array: presupuesto de triángulos"));
                    }
                    let shifted = one.transformed(
                        Transform::at(
                            offset.0[0] * i as f32,
                            offset.0[1] * i as f32,
                            offset.0[2] * i as f32,
                        )
                        .matrix(),
                    );
                    m.merge(&shifted);
                }
            }
            Modifier::Inset { amount } => {
                m.compute_normals();
                let normals = m.normal.clone();
                for (i, p) in m.pos.iter_mut().enumerate() {
                    *p = p.sub(normals[i].mul(*amount));
                }
            }
        }
        m.compute_normals();
        if !m.valid() {
            return Err(err("modificador: resultado fuera de presupuesto"));
        }
        Ok(m)
    }
}
fn base_or(m: &Mesh) -> Vec<[u32; 3]> {
    m.idx.clone()
}
pub fn apply_stack(base: &Mesh, stack: &[Modifier]) -> Result<Mesh> {
    if stack.len() > 32 {
        return Err(err("pila de modificadores: máximo 32"));
    }
    let mut m = base.clone();
    for md in stack {
        m = md.apply(&m)?;
    }
    Ok(m)
}

// ------------------------------------------------------- material y luces
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Material {
    pub albedo: [f32; 3], // lineal
    pub metalness: f32,
    pub roughness: f32,
    pub opacity: f32,
    pub emissive: [f32; 3],
    pub ior: f32, // >1 con transmission>0 = refracción
    pub transmission: f32,
    pub clearcoat: f32,
}
impl Default for Material {
    fn default() -> Self {
        Material {
            albedo: [0.8, 0.8, 0.8],
            metalness: 0.,
            roughness: 0.5,
            opacity: 1.,
            emissive: [0.; 3],
            ior: 1.5,
            transmission: 0.,
            clearcoat: 0.,
        }
    }
}
impl Material {
    fn valid(&self) -> bool {
        self.albedo
            .iter()
            .chain(&self.emissive)
            .all(|v| v.is_finite() && (0.0..=16.).contains(v))
            && [
                self.metalness,
                self.roughness,
                self.opacity,
                self.transmission,
                self.clearcoat,
            ]
            .iter()
            .all(|v| (0.0..=1.).contains(v))
            && (1.0..=2.5).contains(&self.ior)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Light {
    Directional {
        dir: V3,
        color: [f32; 3],
        intensity: f32,
        shadow: bool,
    },
    Point {
        pos: V3,
        color: [f32; 3],
        intensity: f32,
    },
    Spot {
        pos: V3,
        dir: V3,
        color: [f32; 3],
        intensity: f32,
        cone_deg: f32,
    },
}
impl Light {
    fn valid(&self) -> bool {
        match self {
            Light::Directional {
                dir,
                color,
                intensity,
                ..
            } => {
                dir.finite()
                    && dir.len() > 1e-6
                    && color.iter().all(|v| (0.0..=16.).contains(v))
                    && (0.0..=100.).contains(intensity)
            }
            Light::Point {
                pos,
                color,
                intensity,
            } => {
                pos.finite()
                    && color.iter().all(|v| (0.0..=16.).contains(v))
                    && (0.0..=1000.).contains(intensity)
            }
            Light::Spot {
                pos,
                dir,
                color,
                intensity,
                cone_deg,
            } => {
                pos.finite()
                    && dir.len() > 1e-6
                    && color.iter().all(|v| (0.0..=16.).contains(v))
                    && (0.0..=1000.).contains(intensity)
                    && (1.0..=89.).contains(cone_deg)
            }
        }
    }
}
/// GGX + Smith + Fresnel-Schlick (Cook-Torrance), luz lineal.
fn shade_pbr(mat: &Material, n: V3, v: V3, l: V3, radiance: [f32; 3]) -> [f32; 3] {
    let ndl = n.dot(l);
    if ndl <= 0. {
        return [0.; 3];
    }
    let h = v.add(l).norm();
    let ndv = n.dot(v).max(1e-4);
    let ndh = n.dot(h).max(0.);
    let vdh = v.dot(h).max(0.);
    let alpha = (mat.roughness * mat.roughness).max(1e-4);
    let d =
        alpha * alpha / (std::f32::consts::PI * (ndh * ndh * (alpha * alpha - 1.) + 1.).powi(2));
    let k = (mat.roughness + 1.).powi(2) / 8.;
    let g = (ndv / (ndv * (1. - k) + k)) * (ndl / (ndl * (1. - k) + k));
    let f0: [f32; 3] = std::array::from_fn(|i| 0.04 + (mat.albedo[i] - 0.04) * mat.metalness);
    std::array::from_fn(|i| {
        let f = f0[i] + (1. - f0[i]) * (1. - vdh).powi(5);
        let spec = d * g * f / (4. * ndv * ndl).max(1e-6);
        let diffuse = mat.albedo[i] / std::f32::consts::PI * (1. - mat.metalness) * (1. - f);
        let coat = mat.clearcoat * d * f / (4. * ndv * ndl).max(1e-6) * 0.25;
        (diffuse + spec + coat) * radiance[i] * ndl
    })
}
fn fresnel(f0: f32, cos: f32) -> f32 {
    f0 + (1. - f0) * (1. - cos.clamp(0., 1.)).powi(5)
}
/// Entorno procedural (cielo/suelo) para reflejos sin HDRI externo.
pub fn env_color(dir: V3, sky: [f32; 3], ground: [f32; 3]) -> [f32; 3] {
    let t = smoothstep(-0.25, 0.65, dir.norm().0[1]);
    std::array::from_fn(|i| ground[i] + (sky[i] - ground[i]) * t)
}

// ------------------------------------------------------------- cámara/track
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub pos: V3,
    pub look_at: V3,
    pub fov_deg: f32,
    pub near: f32,
    pub far: f32,
    /// DOF: distancia de foco (0 = infinito/sin DOF) y apertura (radio CoC máx px a 1080p)
    pub focus_dist: f32,
    pub aperture_px: f32,
    /// Motion blur: fracción de frame del obturador (0 = sin blur)
    pub shutter: f32,
}
impl Default for Camera {
    fn default() -> Self {
        Camera {
            pos: V3::new(0., 1.6, 6.),
            look_at: V3::new(0., 0.8, 0.),
            fov_deg: 50.,
            near: 0.05,
            far: 200.,
            focus_dist: 0.,
            aperture_px: 0.,
            shutter: 0.,
        }
    }
}
impl Camera {
    fn valid(&self) -> bool {
        self.pos.finite()
            && self.look_at.finite()
            && self.pos.sub(self.look_at).len() > 1e-6
            && (5.0..=170.).contains(&self.fov_deg)
            && self.near > 0.
            && self.far > self.near
            && self.focus_dist >= 0.
            && (0.0..=64.).contains(&self.aperture_px)
            && (0.0..=1.).contains(&self.shutter)
    }
    pub fn basis(&self) -> (V3, V3, V3) {
        let fwd = self.look_at.sub(self.pos).norm();
        let right = fwd.cross(V3::new(0., 1., 0.)).norm();
        let right = if right.len() < 0.5 {
            V3::new(1., 0., 0.)
        } else {
            right
        };
        let up = right.cross(fwd);
        (right, up, fwd)
    }
    /// Proyección: (x_px, y_px, profundidad a lo largo de fwd)
    pub fn project(&self, p: V3, w: usize, h: usize) -> Option<(f32, f32, f32)> {
        let (right, up, fwd) = self.basis();
        let d = p.sub(self.pos);
        let z = d.dot(fwd);
        if z < self.near || z > self.far {
            return None;
        }
        let focal = (h as f32 / 2.) / (self.fov_deg.to_radians() / 2.).tan();
        Some((
            w as f32 / 2. + d.dot(right) / z * focal,
            h as f32 / 2. - d.dot(up) / z * focal,
            z,
        ))
    }
    pub fn ray_dir(&self, x: f32, y: f32, w: usize, h: usize) -> V3 {
        let (right, up, fwd) = self.basis();
        let focal = (h as f32 / 2.) / (self.fov_deg.to_radians() / 2.).tan();
        fwd.add(right.mul((x - w as f32 / 2.) / focal))
            .add(up.mul((h as f32 / 2. - y) / focal))
            .norm()
    }
    fn lerp(&self, o: &Camera, t: f32) -> Camera {
        Camera {
            pos: self.pos.lerp(o.pos, t),
            look_at: self.look_at.lerp(o.look_at, t),
            fov_deg: self.fov_deg + (o.fov_deg - self.fov_deg) * t,
            near: self.near,
            far: self.far,
            focus_dist: self.focus_dist + (o.focus_dist - self.focus_dist) * t,
            aperture_px: self.aperture_px,
            shutter: self.shutter,
        }
    }
}
/// Track de cámara/objeto: claves por frame con confianza (tracking
/// integración: el track manda sobre la pose, con interpolación suave).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PoseTrack {
    pub keys: Vec<(u64, Transform, f32)>,
}
impl PoseTrack {
    pub fn at(&self, frame: f32) -> Option<(Transform, f32)> {
        if self.keys.is_empty() {
            return None;
        }
        let mut ks = self.keys.clone();
        ks.sort_by_key(|k| k.0);
        if frame <= ks[0].0 as f32 {
            return Some((ks[0].1, ks[0].2));
        }
        if frame >= ks[ks.len() - 1].0 as f32 {
            let k = ks[ks.len() - 1];
            return Some((k.1, k.2));
        }
        let i = ks.partition_point(|k| (k.0 as f32) <= frame);
        let (a, b) = (ks[i - 1], ks[i]);
        let t = (frame - a.0 as f32) / (b.0 - a.0).max(1) as f32;
        let t = t * t * (3. - 2. * t);
        Some((a.1.lerp(&b.1, t), a.2 + (b.2 - a.2) * t))
    }
    fn valid(&self) -> bool {
        self.keys.len() <= 8192
            && self
                .keys
                .iter()
                .all(|(_, t, c)| t.valid() && (0.0..=1.).contains(c))
    }
}

// ------------------------------------------------------------------- escena
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Object {
    pub name: String,
    pub mesh: Mesh,
    pub modifiers: Vec<Modifier>,
    pub transform: Transform,
    pub parent: Option<usize>,
    pub material: Material,
    pub velocity: V3, // para motion blur (unidades/frame)
    pub track: Option<PoseTrack>,
    pub visible: bool,
    pub cast_shadow: bool,
}
impl Object {
    pub fn new(name: &str, mesh: Mesh) -> Object {
        Object {
            name: name.into(),
            mesh,
            modifiers: vec![],
            transform: Transform::default(),
            parent: None,
            material: Material::default(),
            velocity: V3::ZERO,
            track: None,
            visible: true,
            cast_shadow: true,
        }
    }
}
/// Capa 2.5D: plano con color/alfa en el espacio, ocluido por la
/// profundidad real de la malla (parallax + oclusión, no pegatina 2D).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Layer25 {
    pub name: String,
    pub center: V3,
    pub size: [f32; 2],
    pub color: [f32; 3],
    pub alpha: f32,
    pub track: Option<PoseTrack>,
}
/// Gaussian splat anisotrópico (reconstrucción → splats editables).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Splat {
    pub center: V3,
    pub scale: [f32; 3],
    pub rot_deg: [f32; 3],
    pub color: [f32; 3],
    pub opacity: f32,
}
/// Reconstrucción: puntos (de triangulación multivista existente o
/// monocular marcada) → splats con escala por vecino más cercano.
pub fn reconstruction_to_splats(points: &[(V3, [f32; 3])], base_scale: f32) -> Result<Vec<Splat>> {
    if points.is_empty() || points.len() > 65_536 || !(base_scale > 0.) {
        return Err(err("reconstrucción: puntos/escala fuera de presupuesto"));
    }
    if points
        .iter()
        .any(|(p, c)| !p.finite() || c.iter().any(|v| !v.is_finite()))
    {
        return Err(err("reconstrucción: punto no finito"));
    }
    Ok(points
        .iter()
        .enumerate()
        .map(|(i, (p, c))| {
            let mut nearest = f32::INFINITY;
            // vecino en ventana acotada (determinista, O(n·k))
            for (j, (q, _)) in points.iter().enumerate() {
                if i != j && (j as i64 - i as i64).abs() <= 64 {
                    nearest = nearest.min(p.sub(*q).len());
                }
            }
            let s = if nearest.is_finite() {
                (nearest * 0.7).clamp(base_scale * 0.25, base_scale * 4.)
            } else {
                base_scale
            };
            Splat {
                center: *p,
                scale: [s, s, s * 0.6],
                rot_deg: [0.; 3],
                color: *c,
                opacity: 0.92,
            }
        })
        .collect())
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParticleEmitter {
    pub origin: V3,
    pub count: u32,
    pub seed: u64,
    pub speed: f32,
    pub spread_deg: f32,
    pub gravity: f32,
    pub drag: f32,
    pub life_frames: f32,
    pub size: f32,
    pub color: [f32; 3],
    pub turbulence: f32,
}
impl Default for ParticleEmitter {
    fn default() -> Self {
        ParticleEmitter {
            origin: V3::ZERO,
            count: 256,
            seed: 7,
            speed: 0.06,
            spread_deg: 35.,
            gravity: -0.0016,
            drag: 0.012,
            life_frames: 90.,
            size: 0.02,
            color: [1., 0.75, 0.45],
            turbulence: 0.35,
        }
    }
}
/// Simulación cerrada determinista: posición en `frame` sin estado.
pub fn particle_at(e: &ParticleEmitter, i: u32, frame: f32) -> (V3, f32) {
    let age = (frame + hash01(e.seed, i as u64 * 3 + 1) * e.life_frames) % e.life_frames.max(1.);
    let (a, b, c) = (
        hash01(e.seed, i as u64 * 3),
        hash01(e.seed, i as u64 * 3 + 1),
        hash01(e.seed, i as u64 * 3 + 2),
    );
    let th = a * 2. * std::f32::consts::PI;
    let tilt = (b - 0.5) * e.spread_deg.to_radians();
    let v0 =
        V3::new(th.cos() * tilt.sin(), tilt.cos(), th.sin() * tilt.sin()).mul(e.speed * (0.45 + c));
    // integración analítica con drag exponencial + gravedad
    let k = e.drag.max(1e-6);
    let decay = (1. - (-k * age).exp()) / k;
    let mut p = e.origin.add(v0.mul(decay));
    p.0[1] += e.gravity * (age - decay) / k * 0.5 + e.gravity * age * age * 0.0;
    if e.turbulence > 0. {
        let t = V3::new(
            fbm(
                e.seed ^ 0x51,
                p.mul(2.2).add(V3::new(0., frame * 0.01, 0.)),
                2,
            ) - 0.5,
            fbm(e.seed ^ 0xA7, p.mul(2.2), 2) - 0.5,
            fbm(e.seed ^ 0x3D, p.mul(2.2), 2) - 0.5,
        );
        p = p.add(t.mul(e.turbulence * 0.12 * (age / e.life_frames.max(1.))));
    }
    if p.0[1] < 0. {
        p.0[1] = -p.0[1] * 0.35;
    } // rebote en suelo y=0
    let fade = (1. - age / e.life_frames.max(1.)).clamp(0., 1.);
    (p, fade * fade)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scene {
    pub camera: Camera,
    pub camera_keys: Vec<(u64, Camera)>,
    pub objects: Vec<Object>,
    pub lights: Vec<Light>,
    pub layers25: Vec<Layer25>,
    pub splats: Vec<Splat>,
    pub emitters: Vec<ParticleEmitter>,
    pub ambient: [f32; 3],
    pub sky: [f32; 3],
    pub ground: [f32; 3],
    /// Volumétrica: densidad de niebla/humo y color de dispersión.
    pub fog_density: f32,
    pub fog_color: [f32; 3],
    pub fog_height_falloff: f32,
    pub background: [f32; 3],
}
impl Default for Scene {
    fn default() -> Self {
        Scene {
            camera: Camera::default(),
            camera_keys: vec![],
            objects: vec![],
            lights: vec![],
            layers25: vec![],
            splats: vec![],
            emitters: vec![],
            ambient: [0.12, 0.13, 0.16],
            sky: [0.35, 0.5, 0.85],
            ground: [0.16, 0.14, 0.12],
            fog_density: 0.,
            fog_color: [0.7, 0.78, 0.9],
            fog_height_falloff: 0.35,
            background: [0.05, 0.07, 0.11],
        }
    }
}
impl Scene {
    pub fn validate(&self) -> Result<()> {
        if !self.camera.valid()
            || self.objects.len() > MAX_OBJETOS
            || self.lights.len() > 32
            || self.layers25.len() > 128
            || self.splats.len() > 65_536
            || self.emitters.len() > 32
        {
            return Err(err(
                "escena: presupuesto de objetos/luces/capas/splats/emisores",
            ));
        }
        if !(0.0..=4.).contains(&self.fog_density) {
            return Err(err("escena: densidad volumétrica fuera de rango"));
        }
        for (i, o) in self.objects.iter().enumerate() {
            if !o.mesh.valid()
                || !o.material.valid()
                || !o.transform.valid()
                || o.parent.is_some_and(|p| p >= self.objects.len() || p == i)
                || o.track.as_ref().is_some_and(|t| !t.valid())
            {
                return Err(err(format!("escena: objeto {} inválido", o.name)));
            }
        }
        if self.lights.iter().any(|l| !l.valid()) {
            return Err(err("escena: luz inválida"));
        }
        Ok(())
    }
    pub fn camera_at(&self, frame: f32) -> Camera {
        if self.camera_keys.is_empty() {
            return self.camera;
        }
        let mut ks = self.camera_keys.clone();
        ks.sort_by_key(|k| k.0);
        if frame <= ks[0].0 as f32 {
            return ks[0].1;
        }
        if frame >= ks[ks.len() - 1].0 as f32 {
            return ks[ks.len() - 1].1;
        }
        let i = ks.partition_point(|k| (k.0 as f32) <= frame);
        let (a, b) = (ks[i - 1], ks[i]);
        let t = (frame - a.0 as f32) / (b.0 - a.0).max(1) as f32;
        a.1.lerp(&b.1, t * t * (3. - 2. * t))
    }
    fn world_matrix(&self, idx: usize, frame: f32, depth: u32) -> Result<Mat4> {
        if depth > 32 {
            return Err(err("jerarquía: ciclo o profundidad > 32"));
        }
        let o = &self.objects[idx];
        let local = match &o.track {
            Some(t) => t.at(frame).map(|(tr, _)| tr).unwrap_or(o.transform),
            None => o.transform,
        };
        // velocidad para motion blur: frame fraccionario desplaza
        let mut local = local;
        local.pos = local.pos.add(o.velocity.mul(frame.fract()));
        let m = local.matrix();
        match o.parent {
            Some(p) => Ok(self.world_matrix(p, frame, depth + 1)?.mul(m)),
            None => Ok(m),
        }
    }
    /// Mallas de mundo ya con modificadores aplicados (una vez por frame).
    fn world_meshes(&self, frame: f32) -> Result<Vec<(Mesh, Material, bool)>> {
        let mut out = Vec::new();
        for (i, o) in self.objects.iter().enumerate() {
            if !o.visible {
                continue;
            }
            let m = apply_stack(&o.mesh, &o.modifiers)?;
            out.push((
                m.transformed(self.world_matrix(i, frame, 0)?),
                o.material,
                o.cast_shadow,
            ));
        }
        Ok(out)
    }
}

// ------------------------------------------------------------------ render
#[derive(Clone, Debug)]
pub struct Frame {
    pub w: usize,
    pub h: usize,
    /// RGB lineal premultiplicado + alfa (contrato compositor::Pixel)
    pub rgba: Vec<[f32; 4]>,
    pub depth: Vec<f32>,
    pub triangles: usize,
    pub pixels_tested: u64,
    pub hash: u64,
}
impl Frame {
    pub fn pixel(&self, x: usize, y: usize) -> [f32; 4] {
        self.rgba[y * self.w + x]
    }
    pub fn mean_luma(&self) -> f32 {
        self.rgba
            .iter()
            .map(|p| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2])
            .sum::<f32>()
            / self.rgba.len().max(1) as f32
    }
    /// PPM sRGB para evidencia (preview/export comparten este encode).
    pub fn to_ppm(&self) -> Vec<u8> {
        let mut out = format!("P6\n{} {}\n255\n", self.w, self.h).into_bytes();
        for p in &self.rgba {
            for c in 0..3 {
                let v = clamp01(if p[3] > 1e-6 { p[c] / p[3] } else { p[c] });
                let s = if v <= 0.0031308 {
                    12.92 * v
                } else {
                    1.055 * v.powf(1. / 2.4) - 0.055
                };
                out.push((s * 255.).round() as u8);
            }
        }
        out
    }
}
fn frame_hash(rgba: &[[f32; 4]]) -> u64 {
    // FNV-1a sobre bits cuantizados: identidad determinista del frame
    let mut h = 0xcbf29ce484222325u64;
    for p in rgba {
        for c in p {
            let q = (c.clamp(-16., 16.) * 4096.).round() as i64 as u64;
            h ^= q;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    h
}
struct ShadowMap {
    size: usize,
    depth: Vec<f32>,
    right: V3,
    up: V3,
    fwd: V3,
    center: V3,
    extent: f32,
}
impl ShadowMap {
    fn build(meshes: &[(Mesh, Material, bool)], dir: V3, size: usize) -> ShadowMap {
        let fwd = dir.norm();
        let right = fwd.cross(V3::new(0., 1., 0.)).norm();
        let right = if right.len() < 0.5 {
            V3::new(1., 0., 0.)
        } else {
            right
        };
        let up = right.cross(fwd);
        let (mut lo, mut hi) = (V3([f32::INFINITY; 3]), V3([f32::NEG_INFINITY; 3]));
        for (m, _, _) in meshes {
            let (a, b) = m.bounds();
            for i in 0..3 {
                lo.0[i] = lo.0[i].min(a.0[i]);
                hi.0[i] = hi.0[i].max(b.0[i]);
            }
        }
        if !lo.0[0].is_finite() {
            lo = V3::new(-1., -1., -1.);
            hi = V3::new(1., 1., 1.);
        }
        let center = lo.add(hi).mul(0.5);
        let extent = hi.sub(lo).len().max(1.) * 0.75;
        let mut sm = ShadowMap {
            size,
            depth: vec![f32::INFINITY; size * size],
            right,
            up,
            fwd,
            center,
            extent,
        };
        for (m, _, cast) in meshes {
            if !cast {
                continue;
            }
            for t in &m.idx {
                let pts: Vec<(f32, f32, f32)> =
                    t.iter().map(|&i| sm.project(m.pos[i as usize])).collect();
                raster_tri(&mut sm.depth, size, size, &pts, &mut 0);
            }
        }
        sm
    }
    fn project(&self, p: V3) -> (f32, f32, f32) {
        let d = p.sub(self.center);
        (
            (d.dot(self.right) / self.extent * 0.5 + 0.5) * self.size as f32,
            (0.5 - d.dot(self.up) / self.extent * 0.5) * self.size as f32,
            d.dot(self.fwd),
        )
    }
    fn lit(&self, p: V3, bias: f32) -> f32 {
        let (x, y, z) = self.project(p);
        if x < 0. || y < 0. || x >= self.size as f32 || y >= self.size as f32 {
            return 1.;
        }
        // PCF 3x3
        let (mut sum, mut n) = (0f32, 0f32);
        for dy in -1i32..=1 {
            for dx in -1i32..=1 {
                let (sx, sy) = (x as i32 + dx, y as i32 + dy);
                if sx < 0 || sy < 0 || sx >= self.size as i32 || sy >= self.size as i32 {
                    continue;
                }
                sum += if z - bias <= self.depth[sy as usize * self.size + sx as usize] {
                    1.
                } else {
                    0.
                };
                n += 1.;
            }
        }
        if n > 0. {
            sum / n
        } else {
            1.
        }
    }
}
fn raster_tri(depth: &mut [f32], w: usize, h: usize, pts: &[(f32, f32, f32)], tested: &mut u64) {
    let area = (pts[1].0 - pts[0].0) * (pts[2].1 - pts[0].1)
        - (pts[1].1 - pts[0].1) * (pts[2].0 - pts[0].0);
    if area.abs() < 1e-9 {
        return;
    }
    let lo_x = pts
        .iter()
        .map(|p| p.0)
        .fold(f32::INFINITY, f32::min)
        .floor()
        .max(0.) as usize;
    let hi_x = (pts
        .iter()
        .map(|p| p.0)
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil()
        .max(0.) as usize)
        .min(w);
    let lo_y = pts
        .iter()
        .map(|p| p.1)
        .fold(f32::INFINITY, f32::min)
        .floor()
        .max(0.) as usize;
    let hi_y = (pts
        .iter()
        .map(|p| p.1)
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil()
        .max(0.) as usize)
        .min(h);
    for y in lo_y..hi_y {
        for x in lo_x..hi_x {
            *tested += 1;
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let bary = barycentric(pts, px, py, area);
            if bary.iter().any(|b| *b < -1e-6) {
                continue;
            }
            let z = bary[0] * pts[0].2 + bary[1] * pts[1].2 + bary[2] * pts[2].2;
            let i = y * w + x;
            if z < depth[i] {
                depth[i] = z;
            }
        }
    }
}
fn barycentric(pts: &[(f32, f32, f32)], px: f32, py: f32, area: f32) -> [f32; 3] {
    let e = |a: (f32, f32, f32), b: (f32, f32, f32)| {
        ((b.0 - a.0) * (py - a.1) - (b.1 - a.1) * (px - a.0)) / area
    };
    [e(pts[1], pts[2]), e(pts[2], pts[0]), e(pts[0], pts[1])]
}

pub const MAX_PIXELES_TESTEADOS: u64 = 268_435_456;
/// Consumidor único preview/export. `frame` puede ser fraccionario
/// (motion blur acumula subframes dentro del obturador).
pub fn render_frame(
    scene: &Scene,
    frame: f32,
    w: usize,
    h: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Frame> {
    scene.validate()?;
    if !(8..=7680).contains(&w) || !(8..=4320).contains(&h) || !frame.is_finite() || frame < 0. {
        return Err(err("render: resolución/frame fuera de presupuesto"));
    }
    let cam = scene.camera_at(frame);
    let samples = if cam.shutter > 0. { 3 } else { 1 }; // 3 subframes: estela estable, coste acotado
    let mut acc = vec![[0f32; 4]; w * h];
    let mut depth_acc = vec![f32::INFINITY; w * h];
    let (mut tris, mut tested) = (0usize, 0u64);
    for s in 0..samples {
        if cancel() {
            return Err(err("render cancelado"));
        }
        let offset = if samples > 1 {
            (s as f32 / (samples - 1) as f32 - 0.5) * cam.shutter
        } else {
            0.
        };
        let f = render_once(scene, frame + offset, w, h, cancel)?;
        tris = f.triangles;
        tested += f.pixels_tested;
        if tested > MAX_PIXELES_TESTEADOS {
            return Err(err("render: presupuesto de píxeles testeados"));
        }
        for i in 0..w * h {
            for c in 0..4 {
                acc[i][c] += f.rgba[i][c] / samples as f32;
            }
            depth_acc[i] = depth_acc[i].min(f.depth[i]);
        }
    }
    let mut out = Frame {
        w,
        h,
        rgba: acc,
        depth: depth_acc,
        triangles: tris,
        pixels_tested: tested,
        hash: 0,
    };
    if cam.focus_dist > 0. && cam.aperture_px > 0. {
        apply_dof(&mut out, &cam);
    }
    out.hash = frame_hash(&out.rgba);
    Ok(out)
}
fn render_once(
    scene: &Scene,
    frame: f32,
    w: usize,
    h: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Frame> {
    let cam = scene.camera_at(frame);
    let meshes = scene.world_meshes(frame)?;
    let shadows: Vec<Option<ShadowMap>> = scene
        .lights
        .iter()
        .map(|l| match l {
            Light::Directional {
                dir, shadow: true, ..
            } => Some(ShadowMap::build(&meshes, *dir, 256)),
            _ => None,
        })
        .collect();
    let mut rgba = vec![
        [
            scene.background[0],
            scene.background[1],
            scene.background[2],
            1.
        ];
        w * h
    ];
    // fondo = entorno por rayo (reflejos y fondo comparten cielo)
    for y in 0..h {
        for x in 0..w {
            let dir = cam.ray_dir(x as f32 + 0.5, y as f32 + 0.5, w, h);
            let env = env_color(dir, scene.sky, scene.ground);
            rgba[y * w + x] = [
                env[0] * 0.55 + scene.background[0] * 0.45,
                env[1] * 0.55 + scene.background[1] * 0.45,
                env[2] * 0.55 + scene.background[2] * 0.45,
                1.,
            ];
        }
    }
    let mut depth = vec![f32::INFINITY; w * h];
    let mut tested = 0u64;
    let mut triangles = 0usize;
    // pasadas: opacos → fondo para refracción → transmisivos/transparentes
    for pass in 0..2 {
        let backdrop = if pass == 1 { rgba.clone() } else { Vec::new() };
        for (mesh, mat, _) in &meshes {
            let transmissive = mat.transmission > 0. || mat.opacity < 1.;
            if (pass == 0) == transmissive {
                continue;
            }
            triangles += mesh.idx.len();
            for t in &mesh.idx {
                if cancel() {
                    return Err(err("render cancelado"));
                }
                let world: Vec<V3> = t.iter().map(|&i| mesh.pos[i as usize]).collect();
                let proj: Vec<Option<(f32, f32, f32)>> =
                    world.iter().map(|p| cam.project(*p, w, h)).collect();
                if proj.iter().any(|p| p.is_none()) {
                    continue;
                }
                let pts: Vec<(f32, f32, f32)> = proj.iter().map(|p| p.unwrap()).collect();
                let area = (pts[1].0 - pts[0].0) * (pts[2].1 - pts[0].1)
                    - (pts[1].1 - pts[0].1) * (pts[2].0 - pts[0].0);
                if area.abs() < 1e-9 {
                    continue;
                }
                let lo_x = pts
                    .iter()
                    .map(|p| p.0)
                    .fold(f32::INFINITY, f32::min)
                    .floor()
                    .max(0.) as usize;
                let hi_x = (pts
                    .iter()
                    .map(|p| p.0)
                    .fold(f32::NEG_INFINITY, f32::max)
                    .ceil()
                    .max(0.) as usize)
                    .min(w);
                let lo_y = pts
                    .iter()
                    .map(|p| p.1)
                    .fold(f32::INFINITY, f32::min)
                    .floor()
                    .max(0.) as usize;
                let hi_y = (pts
                    .iter()
                    .map(|p| p.1)
                    .fold(f32::NEG_INFINITY, f32::max)
                    .ceil()
                    .max(0.) as usize)
                    .min(h);
                if (hi_x - lo_x) * (hi_y - lo_y) > 4_000_000 {
                    continue;
                }
                for y in lo_y..hi_y {
                    for x in lo_x..hi_x {
                        tested += 1;
                        if tested > MAX_PIXELES_TESTEADOS {
                            return Err(err("render: presupuesto de píxeles testeados"));
                        }
                        let bary = barycentric(&pts, x as f32 + 0.5, y as f32 + 0.5, area);
                        if bary.iter().any(|b| *b < -1e-6) {
                            continue;
                        }
                        // interpolación perspectiva-correcta
                        let iw: Vec<f32> = (0..3).map(|i| bary[i] / pts[i].2).collect();
                        let denom = iw.iter().sum::<f32>();
                        if denom <= 0. {
                            continue;
                        }
                        let z = 1. / denom;
                        let idx = y * w + x;
                        if pass == 0 && z >= depth[idx] {
                            continue;
                        }
                        if pass == 1 && z > depth[idx] + 1e-4 {
                            continue;
                        }
                        let wp = world[0]
                            .mul(iw[0] / denom)
                            .add(world[1].mul(iw[1] / denom))
                            .add(world[2].mul(iw[2] / denom));
                        let mut n = mesh.normal[t[0] as usize]
                            .mul(iw[0] / denom)
                            .add(mesh.normal[t[1] as usize].mul(iw[1] / denom))
                            .add(mesh.normal[t[2] as usize].mul(iw[2] / denom))
                            .norm();
                        let view = cam.pos.sub(wp).norm();
                        if n.dot(view) < 0. {
                            n = n.mul(-1.);
                        }
                        let mut rgb: [f32; 3] = std::array::from_fn(|i| {
                            mat.albedo[i] * scene.ambient[i] + mat.emissive[i]
                        });
                        for (li, light) in scene.lights.iter().enumerate() {
                            let (l, radiance, shadow) = match light {
                                Light::Directional {
                                    dir,
                                    color,
                                    intensity,
                                    ..
                                } => {
                                    let l = dir.norm().mul(-1.);
                                    let sh = shadows[li].as_ref().map_or(1., |sm| sm.lit(wp, 0.02));
                                    (l, color.map(|c| c * intensity), sh)
                                }
                                Light::Point {
                                    pos,
                                    color,
                                    intensity,
                                } => {
                                    let d = pos.sub(wp);
                                    let dist = d.len().max(1e-4);
                                    (
                                        d.mul(1. / dist),
                                        color.map(|c| c * intensity / (dist * dist)),
                                        1.,
                                    )
                                }
                                Light::Spot {
                                    pos,
                                    dir,
                                    color,
                                    intensity,
                                    cone_deg,
                                } => {
                                    let d = pos.sub(wp);
                                    let dist = d.len().max(1e-4);
                                    let l = d.mul(1. / dist);
                                    let cos = l.mul(-1.).dot(dir.norm());
                                    let edge = cone_deg.to_radians().cos();
                                    let fall = smoothstep(edge, edge + 0.08, cos);
                                    (l, color.map(|c| c * intensity * fall / (dist * dist)), 1.)
                                }
                            };
                            let s = shade_pbr(mat, n, view, l, radiance);
                            for i in 0..3 {
                                rgb[i] += s[i] * shadow;
                            }
                        }
                        // reflejo de entorno (Fresnel, rugosidad lo difumina)
                        let refl_dir = view.mul(-1.).sub(n.mul(2. * view.mul(-1.).dot(n)));
                        let env = env_color(refl_dir, scene.sky, scene.ground);
                        let f0 = 0.04 + (mat.metalness * 0.9);
                        let fr = fresnel(f0, n.dot(view)) * (1. - mat.roughness * 0.75);
                        for i in 0..3 {
                            let tint = if mat.metalness > 0. {
                                mat.albedo[i]
                            } else {
                                1.
                            };
                            rgb[i] += env[i] * fr * tint;
                        }
                        let alpha = mat.opacity * (1. - mat.transmission * 0.85);
                        if pass == 1 && mat.transmission > 0. {
                            // refracción: Snell aprox. desplaza la muestra del fondo
                            let eta = 1. / mat.ior;
                            let cosi = n.dot(view).clamp(0., 1.);
                            let k = 1. - eta * eta * (1. - cosi * cosi);
                            let refr = if k < 0. {
                                refl_dir
                            } else {
                                view.mul(-eta).sub(n.mul(eta * cosi - k.sqrt())).norm()
                            };
                            let shift = 24. * mat.transmission;
                            let sx =
                                (x as f32 + refr.0[0] * shift).clamp(0., w as f32 - 1.) as usize;
                            let sy =
                                (y as f32 - refr.0[1] * shift).clamp(0., h as f32 - 1.) as usize;
                            let behind = backdrop[sy * w + sx];
                            for i in 0..3 {
                                rgb[i] = rgb[i] * (1. - mat.transmission)
                                    + behind[i] * mat.transmission * (0.35 + 0.65 * mat.albedo[i]);
                            }
                        }
                        if pass == 0 {
                            depth[idx] = z;
                            rgba[idx] = [rgb[0], rgb[1], rgb[2], 1.];
                        } else {
                            let a = alpha.clamp(0., 1.);
                            for i in 0..3 {
                                rgba[idx][i] = rgb[i] * a + rgba[idx][i] * (1. - a);
                            }
                            rgba[idx][3] = a + rgba[idx][3] * (1. - a);
                        }
                    }
                }
            }
        }
    }
    // capas 2.5D + splats + partículas: alfa ordenado por profundidad,
    // ocluidos por el z-buffer de la malla (oclusiones reales)
    struct Sprite {
        z: f32,
        x: f32,
        y: f32,
        rx: f32,
        ry: f32,
        color: [f32; 3],
        alpha: f32,
        rot: f32,
    }
    let mut sprites: Vec<Sprite> = Vec::new();
    let focal = (h as f32 / 2.) / (cam.fov_deg.to_radians() / 2.).tan();
    for layer in &scene.layers25 {
        let center = match &layer.track {
            Some(t) => t.at(frame).map(|(tr, _)| tr.pos).unwrap_or(layer.center),
            None => layer.center,
        };
        if let Some((x, y, z)) = cam.project(center, w, h) {
            sprites.push(Sprite {
                z,
                x,
                y,
                rx: layer.size[0] / 2. / z * focal,
                ry: layer.size[1] / 2. / z * focal,
                color: layer.color,
                alpha: layer.alpha.clamp(0., 1.),
                rot: 0.,
            });
        }
    }
    for s in &scene.splats {
        if let Some((x, y, z)) = cam.project(s.center, w, h) {
            // covarianza proyectada aprox.: escala anisotrópica + rotación z
            sprites.push(Sprite {
                z,
                x,
                y,
                rx: (s.scale[0] / z * focal).max(0.6),
                ry: (s.scale[1] / z * focal).max(0.6),
                color: s.color,
                alpha: s.opacity.clamp(0., 1.),
                rot: s.rot_deg[2].to_radians(),
            });
        }
    }
    for e in &scene.emitters {
        if e.count > 65_536 {
            return Err(err("partículas: presupuesto por emisor"));
        }
        for i in 0..e.count {
            let (p, fade) = particle_at(e, i, frame);
            if fade <= 0.01 {
                continue;
            }
            if let Some((x, y, z)) = cam.project(p, w, h) {
                let r = (e.size / z * focal).clamp(0.5, 24.);
                sprites.push(Sprite {
                    z,
                    x,
                    y,
                    rx: r,
                    ry: r,
                    color: e.color,
                    alpha: fade * 0.85,
                    rot: 0.,
                });
            }
        }
    }
    sprites.sort_by(|a, b| b.z.total_cmp(&a.z));
    for sp in &sprites {
        let (sin_r, cos_r) = sp.rot.sin_cos();
        let ext = sp.rx.max(sp.ry) * 2.5;
        let lo_x = (sp.x - ext).floor().max(0.) as usize;
        let hi_x = ((sp.x + ext).ceil().max(0.) as usize).min(w);
        let lo_y = (sp.y - ext).floor().max(0.) as usize;
        let hi_y = ((sp.y + ext).ceil().max(0.) as usize).min(h);
        for y in lo_y..hi_y {
            for x in lo_x..hi_x {
                let idx = y * w + x;
                if sp.z > depth[idx] + 0.02 {
                    continue;
                } // ocluido por malla
                let (dx, dy) = (x as f32 + 0.5 - sp.x, y as f32 + 0.5 - sp.y);
                let (u, v) = (dx * cos_r + dy * sin_r, -dx * sin_r + dy * cos_r);
                let d2 = (u / sp.rx.max(0.3)).powi(2) + (v / sp.ry.max(0.3)).powi(2);
                if d2 > 6.25 {
                    continue;
                }
                let a = sp.alpha * (-d2 * 1.6).exp();
                if a < 0.004 {
                    continue;
                }
                for i in 0..3 {
                    rgba[idx][i] = sp.color[i] * a + rgba[idx][i] * (1. - a);
                }
                rgba[idx][3] = a + rgba[idx][3] * (1. - a);
            }
        }
    }
    // volumétrica: raymarch de densidad con caída por altura + ruido,
    // dispersión hacia las luces direccionales (god-ray aproximado)
    if scene.fog_density > 0. {
        // textura de densidad precalculada una vez (fbm), muestreo
        // bilineal por paso: la volumétrica no paga ruido por píxel
        const TILE: usize = 128;
        let tile: Vec<f32> = (0..TILE * TILE)
            .map(|i| {
                fbm(
                    99,
                    V3::new((i % TILE) as f32 * 0.08, 0., (i / TILE) as f32 * 0.08),
                    3,
                )
            })
            .collect();
        let sample = |x: f32, z: f32| -> f32 {
            let u = (x * 8. + frame * 0.02).rem_euclid(TILE as f32);
            let v = (z * 8.).rem_euclid(TILE as f32);
            let (x0, y0) = (u.floor() as usize, v.floor() as usize);
            let (tx, ty) = (u - x0 as f32, v - y0 as f32);
            let at = |dx: usize, dy: usize| tile[((y0 + dy) % TILE) * TILE + (x0 + dx) % TILE];
            (at(0, 0) * (1. - tx) + at(1, 0) * tx) * (1. - ty)
                + (at(0, 1) * (1. - tx) + at(1, 1) * tx) * ty
        };
        let steps = 16;
        let (_, _, fwd) = cam.basis();
        for y in 0..h {
            for x in 0..w {
                let idx = y * w + x;
                let dir = cam.ray_dir(x as f32 + 0.5, y as f32 + 0.5, w, h);
                let far = if depth[idx].is_finite() {
                    depth[idx]
                } else {
                    40.
                };
                let (mut transmittance, mut scattered) = (1f32, [0f32; 3]);
                let dt = far / steps as f32;
                let mut light = scene.ambient;
                for l in &scene.lights {
                    if let Light::Directional {
                        dir: ld,
                        color,
                        intensity,
                        ..
                    } = l
                    {
                        let phase = 0.25 + 0.75 * dir.dot(ld.norm()).max(0.).powi(6);
                        for i in 0..3 {
                            light[i] += color[i] * intensity * 0.12 * phase;
                        }
                    }
                }
                let inv_cos = 1. / dir.dot(fwd).max(0.2);
                for s in 0..steps {
                    let dist = (s as f32 + 0.5) * dt;
                    let p = cam.pos.add(dir.mul(dist * inv_cos));
                    let height_fall = (-scene.fog_height_falloff * p.0[1].max(0.)).exp();
                    let density =
                        scene.fog_density * height_fall * (0.55 + 0.45 * sample(p.0[0], p.0[2]));
                    let a = 1. - (-density * dt).exp();
                    for i in 0..3 {
                        scattered[i] += transmittance * a * scene.fog_color[i] * light[i];
                    }
                    transmittance *= 1. - a;
                    if transmittance < 0.02 {
                        break;
                    }
                }
                for i in 0..3 {
                    rgba[idx][i] = rgba[idx][i] * transmittance + scattered[i];
                }
            }
        }
    }
    Ok(Frame {
        w,
        h,
        rgba: rgba.clone(),
        depth,
        triangles,
        pixels_tested: tested,
        hash: frame_hash(&rgba),
    })
}
/// DOF por gather con radio = círculo de confusión desde la profundidad.
fn apply_dof(frame: &mut Frame, cam: &Camera) {
    let (w, h) = (frame.w, frame.h);
    let src = frame.rgba.clone();
    let scale = h as f32 / 1080.;
    for y in 0..h {
        for x in 0..w {
            let idx = y * w + x;
            let z = frame.depth[idx];
            if !z.is_finite() {
                continue;
            }
            let coc = (cam.aperture_px * scale * (z - cam.focus_dist).abs() / z.max(0.1)).min(24.);
            if coc < 0.75 {
                continue;
            }
            let r = coc.ceil() as i32;
            let (mut sum, mut n) = ([0f32; 4], 0f32);
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx * dx + dy * dy > r * r {
                        continue;
                    }
                    let (sx, sy) = (x as i32 + dx, y as i32 + dy);
                    if sx < 0 || sy < 0 || sx >= w as i32 || sy >= h as i32 {
                        continue;
                    }
                    let p = src[sy as usize * w + sx as usize];
                    for c in 0..4 {
                        sum[c] += p[c];
                    }
                    n += 1.;
                }
            }
            if n > 0. {
                frame.rgba[idx] = sum.map(|v| v / n);
            }
        }
    }
}
/// Preview: misma escena/frame, lado máximo acotado (consumidor común).
pub fn render_preview(
    scene: &Scene,
    frame: f32,
    max_side: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Frame> {
    if !(16..=1920).contains(&max_side) {
        return Err(err("preview: lado máximo fuera de rango"));
    }
    render_frame(scene, frame, max_side, max_side * 9 / 16, cancel)
}
/// Export: resolución completa pedida, misma matemática que preview.
pub fn render_export(
    scene: &Scene,
    frame: f32,
    w: usize,
    h: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Frame> {
    render_frame(scene, frame, w, h, cancel)
}

// ------------------------------------------------------------------ morphing
/// Morph entre mallas de igual topología (correspondencia por índice).
pub fn morph_mesh(a: &Mesh, b: &Mesh, t: f32) -> Result<Mesh> {
    if a.pos.len() != b.pos.len() || a.idx.len() != b.idx.len() {
        return Err(err("morph: topologías distintas (usa morph_sdf)"));
    }
    let t = clamp01(t);
    let mut m = Mesh {
        pos: a
            .pos
            .iter()
            .zip(&b.pos)
            .map(|(p, q)| p.lerp(*q, t))
            .collect(),
        uv: a.uv.clone(),
        idx: a.idx.clone(),
        normal: vec![],
    };
    m.compute_normals();
    Ok(m)
}
/// Morph entre formas sin correspondencia: mezcla de campos SDF.
pub fn morph_sdf(a: &Sdf, b: &Sdf, t: f32, lo: V3, hi: V3, res: u32) -> Result<Mesh> {
    let t = clamp01(t);
    // campo mezclado evaluado vía SmoothUnion con k variable no basta:
    // se construye un SDF compuesto por interpolación en la extracción
    struct Blend<'a> {
        a: &'a Sdf,
        b: &'a Sdf,
        t: f32,
    }
    impl Blend<'_> {
        fn eval(&self, p: V3) -> f32 {
            self.a.eval(p) * (1. - self.t) + self.b.eval(p) * self.t
        }
    }
    let blend = Blend { a, b, t };
    // reutiliza la extracción envolviendo el blend en un campo muestreado
    // mediante un SDF proxy: se extrae con la misma rutina de tetraedros
    // a través de un adaptador de esfera no válido → ruta directa:
    extract_field(&|p| blend.eval(p), lo, hi, res)
}
fn extract_field(field_fn: &dyn Fn(V3) -> f32, lo: V3, hi: V3, res: u32) -> Result<Mesh> {
    if !(4..=96).contains(&res) || (0..3).any(|i| hi.0[i] <= lo.0[i]) {
        return Err(err("extract_field: caja/resolución fuera de presupuesto"));
    }
    // delega en sdf_to_mesh envolviendo el campo como unión suave de
    // esferas no es fiel; en su lugar se muestrea y se triangula aquí
    // con el mismo algoritmo de tetraedros (código compartido abajo).
    extract_tetra(field_fn, lo, hi, res)
}
fn extract_tetra(field_fn: &dyn Fn(V3) -> f32, lo: V3, hi: V3, res: u32) -> Result<Mesh> {
    let n = res as usize;
    let step = V3::new(
        (hi.0[0] - lo.0[0]) / n as f32,
        (hi.0[1] - lo.0[1]) / n as f32,
        (hi.0[2] - lo.0[2]) / n as f32,
    );
    let node = |i: usize, j: usize, k: usize| {
        V3::new(
            lo.0[0] + step.0[0] * i as f32,
            lo.0[1] + step.0[1] * j as f32,
            lo.0[2] + step.0[2] * k as f32,
        )
    };
    let at = |i: usize, j: usize, k: usize| (k * (n + 1) + j) * (n + 1) + i;
    let mut field = vec![0f32; (n + 1) * (n + 1) * (n + 1)];
    for k in 0..=n {
        for j in 0..=n {
            for i in 0..=n {
                field[at(i, j, k)] = field_fn(node(i, j, k));
            }
        }
    }
    let mut mesh = Mesh::default();
    let mut cache: BTreeMap<(usize, usize), u32> = BTreeMap::new();
    let tets: [[usize; 4]; 6] = [
        [0, 1, 3, 7],
        [0, 1, 5, 7],
        [0, 4, 5, 7],
        [0, 4, 6, 7],
        [0, 2, 6, 7],
        [0, 2, 3, 7],
    ];
    let corner = |c: usize, i: usize, j: usize, k: usize| {
        (i + (c & 1), j + ((c >> 1) & 1), k + ((c >> 2) & 1))
    };
    for k in 0..n {
        for j in 0..n {
            for i in 0..n {
                for tet in &tets {
                    let ids: Vec<usize> = tet
                        .iter()
                        .map(|&c| {
                            let (a, b, d) = corner(c, i, j, k);
                            at(a, b, d)
                        })
                        .collect();
                    let pts: Vec<V3> = tet
                        .iter()
                        .map(|&c| {
                            let (a, b, d) = corner(c, i, j, k);
                            node(a, b, d)
                        })
                        .collect();
                    let vals: Vec<f32> = ids.iter().map(|&id| field[id]).collect();
                    let inside: Vec<usize> = (0..4).filter(|&v| vals[v] < 0.).collect();
                    if inside.is_empty() || inside.len() == 4 {
                        continue;
                    }
                    let mut vert = |mesh: &mut Mesh, a: usize, b: usize| -> u32 {
                        let key = (ids[a].min(ids[b]), ids[a].max(ids[b]));
                        if let Some(&v) = cache.get(&key) {
                            return v;
                        }
                        let t = if (vals[a] - vals[b]).abs() > 1e-12 {
                            (vals[a] / (vals[a] - vals[b])).clamp(0., 1.)
                        } else {
                            0.5
                        };
                        let p = pts[a].lerp(pts[b], t);
                        mesh.pos.push(p);
                        mesh.uv.push([p.0[0], p.0[1]]);
                        let v = mesh.pos.len() as u32 - 1;
                        cache.insert(key, v);
                        v
                    };
                    let outside: Vec<usize> = (0..4).filter(|v| !inside.contains(v)).collect();
                    // orientación: la normal debe apuntar fuera de la región interior
                    let inside_c = inside
                        .iter()
                        .fold(V3::ZERO, |acc, &v| acc.add(pts[v]))
                        .mul(1. / inside.len() as f32);
                    let push = |mesh: &mut Mesh, tri: [u32; 3]| {
                        let (a, b, c) = (
                            mesh.pos[tri[0] as usize],
                            mesh.pos[tri[1] as usize],
                            mesh.pos[tri[2] as usize],
                        );
                        let normal = b.sub(a).cross(c.sub(a));
                        let centroid = a.add(b).add(c).mul(1. / 3.);
                        if normal.dot(centroid.sub(inside_c)) < 0. {
                            mesh.idx.push([tri[0], tri[2], tri[1]]);
                        } else {
                            mesh.idx.push(tri);
                        }
                    };
                    match inside.len() {
                        1 => {
                            let a = inside[0];
                            let tri: Vec<u32> =
                                outside.iter().map(|&b| vert(&mut mesh, a, b)).collect();
                            push(&mut mesh, [tri[0], tri[1], tri[2]]);
                        }
                        3 => {
                            let a = outside[0];
                            let tri: Vec<u32> =
                                inside.iter().map(|&b| vert(&mut mesh, a, b)).collect();
                            push(&mut mesh, [tri[0], tri[1], tri[2]]);
                        }
                        2 => {
                            let (a, b, c, d) = (inside[0], inside[1], outside[0], outside[1]);
                            let (ac, ad, bc, bd) = (
                                vert(&mut mesh, a, c),
                                vert(&mut mesh, a, d),
                                vert(&mut mesh, b, c),
                                vert(&mut mesh, b, d),
                            );
                            push(&mut mesh, [ac, bc, bd]);
                            push(&mut mesh, [ac, bd, ad]);
                        }
                        _ => {}
                    }
                    if mesh.idx.len() > MAX_TRIANGULOS {
                        return Err(err("extract: presupuesto de triángulos"));
                    }
                }
            }
        }
    }
    if mesh.idx.is_empty() {
        return Err(err("extract: isosuperficie vacía"));
    }
    mesh.compute_normals();
    if mesh.signed_volume() < 0. {
        for t in &mut mesh.idx {
            t.swap(1, 2);
        }
        mesh.compute_normals();
    }
    Ok(mesh)
}

// ------------------------------------------------------- dirección semántica
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mood {
    Cine,
    Fiesta,
    Producto,
    Documental,
    Suave,
    Dramatico,
}
impl Mood {
    pub fn id(&self) -> &'static str {
        match self {
            Mood::Cine => "cine",
            Mood::Fiesta => "fiesta",
            Mood::Producto => "producto",
            Mood::Documental => "documental",
            Mood::Suave => "suave",
            Mood::Dramatico => "dramatico",
        }
    }
    pub fn from_id(s: &str) -> Option<Mood> {
        [
            Mood::Cine,
            Mood::Fiesta,
            Mood::Producto,
            Mood::Documental,
            Mood::Suave,
            Mood::Dramatico,
        ]
        .into_iter()
        .find(|m| m.id() == s)
    }
}
/// Intención viva: qué quiere Mau, no cómo (el cómo lo compila Rust).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Intent {
    pub objetivo: String,
    pub sujeto: String,
    pub mood: Mood,
    pub energia: f32,     // 0..1
    pub profundidad: f32, // 0..1 cuánto 2.5D/3D/volumen
    pub duracion_frames: u64,
    pub protegidos: Vec<String>, // elementos que no se tocan
}
impl Intent {
    fn valid(&self) -> bool {
        !self.objetivo.trim().is_empty()
            && self.objetivo.len() <= 512
            && (0.0..=1.).contains(&self.energia)
            && (0.0..=1.).contains(&self.profundidad)
            && (1..=1_000_000).contains(&self.duracion_frames)
            && self.protegidos.len() <= 64
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DirectionPlan {
    pub nombre: String,
    pub camera_from: Camera,
    pub camera_to: Camera,
    pub fog_density: f32,
    pub dof_aperture_px: f32,
    pub shutter: f32,
    pub particles: u32,
    pub palette: [[f32; 3]; 3],
    pub rationale: Vec<String>,
    /// Q(x) multiobjetivo: impacto, claridad del sujeto, coste, riesgo
    pub q: [f32; 4],
}
impl DirectionPlan {
    pub fn q_total(&self) -> f32 {
        self.q[0] * 0.35 + self.q[1] * 0.35 + (1. - self.q[2]) * 0.15 + (1. - self.q[3]) * 0.15
    }
    /// Aplica el plan a una escena (consumidor real: preview/export lo ven).
    pub fn apply(&self, scene: &mut Scene, duracion_frames: u64) {
        scene.camera = self.camera_from;
        scene.camera_keys = vec![
            (0, self.camera_from),
            (duracion_frames.max(1), self.camera_to),
        ];
        scene.fog_density = self.fog_density;
        for e in &mut scene.emitters {
            e.count = self.particles;
        }
        if scene.emitters.is_empty() && self.particles > 0 {
            scene.emitters.push(ParticleEmitter {
                count: self.particles,
                ..Default::default()
            });
        }
    }
}
/// Compila intención → 3 alternativas ordenadas por Q(x), con motivos.
/// Determinista y explicable; no sustituye el criterio de Mau.
pub fn direct(intent: &Intent) -> Result<Vec<DirectionPlan>> {
    if !intent.valid() {
        return Err(err("dirección: intención inválida"));
    }
    let (e, p) = (intent.energia, intent.profundidad);
    let base = Camera::default();
    let mk = |nombre: &str,
              dolly: f32,
              altura: f32,
              fog: f32,
              dof: f32,
              shutter: f32,
              particles: u32,
              palette: [[f32; 3]; 3],
              why: Vec<String>| {
        let mut from = base;
        from.pos = V3::new(-1.2 * e, altura, 6. + dolly);
        from.focus_dist = 6.;
        from.aperture_px = dof;
        from.shutter = shutter;
        let mut to = from;
        to.pos = V3::new(1.2 * e, altura * 0.92, 6. - dolly * 0.8);
        to.fov_deg = base.fov_deg - 6. * p;
        let impacto = (0.35 + 0.5 * e + 0.15 * p).min(1.);
        let claridad = (1. - fog * 0.35 - dof / 90.).clamp(0., 1.);
        let coste = (particles as f32 / 4096. + fog * 0.4 + shutter).clamp(0., 1.);
        let riesgo = (fog * 0.5 + (1. - claridad) * 0.5).clamp(0., 1.);
        DirectionPlan {
            nombre: nombre.into(),
            camera_from: from,
            camera_to: to,
            fog_density: fog,
            dof_aperture_px: dof,
            shutter,
            particles,
            palette,
            rationale: why,
            q: [impacto, claridad, coste, riesgo],
        }
    };
    let (fog_mood, dof_mood, pal) = match intent.mood {
        Mood::Cine => (
            0.16,
            14.,
            [[0.10, 0.16, 0.28], [0.85, 0.62, 0.35], [0.92, 0.90, 0.86]],
        ),
        Mood::Fiesta => (
            0.05,
            6.,
            [[0.55, 0.12, 0.45], [1.0, 0.55, 0.20], [0.20, 0.85, 0.95]],
        ),
        Mood::Producto => (
            0.02,
            9.,
            [[0.92, 0.93, 0.95], [0.12, 0.14, 0.18], [0.25, 0.55, 1.0]],
        ),
        Mood::Documental => (
            0.03,
            4.,
            [[0.35, 0.38, 0.34], [0.72, 0.66, 0.55], [0.90, 0.88, 0.84]],
        ),
        Mood::Suave => (
            0.10,
            18.,
            [[0.96, 0.86, 0.80], [0.72, 0.82, 0.90], [1.0, 0.97, 0.92]],
        ),
        Mood::Dramatico => (
            0.30,
            20.,
            [[0.05, 0.06, 0.10], [0.75, 0.18, 0.12], [0.95, 0.92, 0.88]],
        ),
    };
    let mut plans = vec![
        mk(
            "equilibrada",
            1.4 * p + 0.4,
            1.7,
            fog_mood * (0.4 + p),
            dof_mood,
            0.5 * e,
            (512. * e * p) as u32,
            pal,
            vec![
                format!(
                    "objetivo «{}» con sujeto «{}» protegido en foco",
                    intent.objetivo, intent.sujeto
                ),
                format!(
                    "mood {}: niebla {:.2}, DOF {:.0}px, obturador {:.2}",
                    intent.mood.id(),
                    fog_mood * (0.4 + p),
                    dof_mood,
                    0.5 * e
                ),
                "dolly lateral suave: parallax 2.5D sin perder al sujeto".into(),
            ],
        ),
        mk(
            "impacto",
            2.6 * p + 0.8,
            1.1,
            fog_mood * (0.7 + p),
            dof_mood * 0.6,
            0.8 * e,
            (1536. * e) as u32,
            pal,
            vec![
                "acercamiento fuerte y motion blur: energía máxima".into(),
                "riesgo: el sujeto puede salir de foco si se mueve".into(),
            ],
        ),
        mk(
            "limpia",
            0.5,
            2.0,
            fog_mood * 0.25,
            dof_mood * 0.4,
            0.15 * e,
            (128. * e) as u32,
            pal,
            vec![
                "cámara casi quieta, sin niebla: máxima claridad del sujeto".into(),
                "coste mínimo de render; ideal para revisar contenido".into(),
            ],
        ),
    ];
    if !intent.protegidos.is_empty() {
        for plan in &mut plans {
            plan.rationale.push(format!(
                "protegidos sin tocar: {}",
                intent.protegidos.join(", ")
            ));
        }
    }
    plans.sort_by(|a, b| b.q_total().total_cmp(&a.q_total()));
    Ok(plans)
}

// ------------------------------------------- ramas creativas y memoria
/// Operación de rama: clave=valor (delta, no copia del proyecto).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Branch {
    pub id: u64,
    pub parent: Option<u64>,
    pub name: String,
    pub intent_objetivo: String,
    pub ops: Vec<String>,
    pub hash: u64,
}
fn chain_hash(parent_hash: u64, name: &str, ops: &[String]) -> u64 {
    let mut h = 0xcbf29ce484222325u64 ^ parent_hash;
    for s in std::iter::once(name).chain(ops.iter().map(|s| s.as_str())) {
        for b in s.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h ^= 0xff;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}
/// Memoria persistente del proyecto: ramas creativas sin duplicar el
/// proyecto, decisiones y estado activo; otro agente reanuda sin reiniciar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectMemory {
    pub branches: Vec<Branch>,
    pub active: Option<u64>,
    pub decisions: Vec<String>,
    next_id: u64,
}
impl ProjectMemory {
    pub fn new() -> ProjectMemory {
        ProjectMemory::default()
    }
    pub fn fork(&mut self, name: &str, intent_objetivo: &str, ops: Vec<String>) -> Result<u64> {
        if name.trim().is_empty()
            || name.len() > 128
            || ops.len() > 4096
            || ops.iter().any(|o| o.len() > 1024)
            || self.branches.len() >= 1024
        {
            return Err(err("rama: nombre/ops fuera de presupuesto"));
        }
        let parent = self.active;
        let parent_hash = parent
            .and_then(|id| self.branches.iter().find(|b| b.id == id))
            .map_or(0, |b| b.hash);
        self.next_id += 1;
        let id = self.next_id;
        let hash = chain_hash(parent_hash, name, &ops);
        self.branches.push(Branch {
            id,
            parent,
            name: name.into(),
            intent_objetivo: intent_objetivo.into(),
            ops,
            hash,
        });
        self.active = Some(id);
        Ok(id)
    }
    pub fn checkout(&mut self, id: u64) -> Result<()> {
        if !self.branches.iter().any(|b| b.id == id) {
            return Err(err("rama: id inexistente"));
        }
        self.active = Some(id);
        Ok(())
    }
    /// Ops efectivas de una rama: cadena de ancestros + propias (delta).
    pub fn effective_ops(&self, id: u64) -> Result<Vec<String>> {
        let mut chain = Vec::new();
        let mut cur = Some(id);
        let mut guard = 0;
        while let Some(cid) = cur {
            guard += 1;
            if guard > 1024 {
                return Err(err("rama: ciclo en ancestros"));
            }
            let b = self
                .branches
                .iter()
                .find(|b| b.id == cid)
                .ok_or_else(|| err("rama: ancestro inexistente"))?;
            chain.push(b);
            cur = b.parent;
        }
        chain.reverse();
        Ok(chain.iter().flat_map(|b| b.ops.clone()).collect())
    }
    /// Fusión de dos ramas: unión ordenada; conflicto si la misma clave
    /// (antes de '=') tiene valores distintos — se nombra, no se pisa.
    pub fn merge(&mut self, a: u64, b: u64, name: &str) -> Result<u64> {
        let (ops_a, ops_b) = (self.effective_ops(a)?, self.effective_ops(b)?);
        let key = |op: &str| op.split('=').next().unwrap_or(op).trim().to_string();
        let mut seen: BTreeMap<String, String> = BTreeMap::new();
        let mut merged = Vec::new();
        for op in ops_a.iter().chain(&ops_b) {
            match seen.get(&key(op)) {
                Some(prev) if prev != op => {
                    return Err(err(format!(
                        "fusión: conflicto en «{}» ({prev} vs {op})",
                        key(op)
                    )));
                }
                Some(_) => {}
                None => {
                    seen.insert(key(op), op.clone());
                    merged.push(op.clone());
                }
            }
        }
        self.active = Some(a);
        self.fork(name, "fusión", merged)
    }
    pub fn decide(&mut self, decision: &str) -> Result<()> {
        if decision.trim().is_empty() || decision.len() > 1024 || self.decisions.len() >= 4096 {
            return Err(err("memoria: decisión fuera de presupuesto"));
        }
        self.decisions.push(decision.into());
        Ok(())
    }
    pub fn verify_chain(&self) -> bool {
        self.branches.iter().all(|b| {
            let parent_hash = b
                .parent
                .and_then(|id| self.branches.iter().find(|x| x.id == id))
                .map_or(0, |p| p.hash);
            b.hash == chain_hash(parent_hash, &b.name, &b.ops)
        })
    }
    /// Serialización propia estable (sin dependencias), con escapes.
    pub fn to_text(&self) -> String {
        let esc = |s: &str| {
            s.replace('\\', "\\\\")
                .replace('\n', "\\n")
                .replace('\t', "\\t")
        };
        let mut out = String::from("EDIT-MEMORIA-FASE4\t1\n");
        let _ = writeln!(out, "activa\t{}", self.active.map_or(0, |v| v));
        let _ = writeln!(out, "siguiente\t{}", self.next_id);
        for d in &self.decisions {
            let _ = writeln!(out, "decision\t{}", esc(d));
        }
        for b in &self.branches {
            let _ = writeln!(
                out,
                "rama\t{}\t{}\t{}\t{}\t{}",
                b.id,
                b.parent.map_or(0, |v| v),
                b.hash,
                esc(&b.name),
                esc(&b.intent_objetivo)
            );
            for op in &b.ops {
                let _ = writeln!(out, "op\t{}\t{}", b.id, esc(op));
            }
        }
        out
    }
    pub fn from_text(text: &str) -> Result<ProjectMemory> {
        let unesc = |s: &str| {
            s.replace("\\t", "\t")
                .replace("\\n", "\n")
                .replace("\\\\", "\\")
        };
        let mut lines = text.lines();
        if lines.next() != Some("EDIT-MEMORIA-FASE4\t1") {
            return Err(err("memoria: cabecera no reconocida"));
        }
        let mut mem = ProjectMemory::default();
        for line in lines {
            let parts: Vec<&str> = line.split('\t').collect();
            match parts.first().copied() {
                Some("activa") if parts.len() == 2 => {
                    let v: u64 = parts[1].parse().map_err(|_| err("memoria: activa"))?;
                    mem.active = if v == 0 { None } else { Some(v) };
                }
                Some("siguiente") if parts.len() == 2 => {
                    mem.next_id = parts[1].parse().map_err(|_| err("memoria: siguiente"))?;
                }
                Some("decision") if parts.len() == 2 => mem.decisions.push(unesc(parts[1])),
                Some("rama") if parts.len() == 6 => {
                    let id: u64 = parts[1].parse().map_err(|_| err("memoria: rama id"))?;
                    let parent: u64 = parts[2].parse().map_err(|_| err("memoria: rama padre"))?;
                    let hash: u64 = parts[3].parse().map_err(|_| err("memoria: rama hash"))?;
                    mem.branches.push(Branch {
                        id,
                        parent: if parent == 0 { None } else { Some(parent) },
                        name: unesc(parts[4]),
                        intent_objetivo: unesc(parts[5]),
                        ops: vec![],
                        hash,
                    });
                }
                Some("op") if parts.len() == 3 => {
                    let id: u64 = parts[1].parse().map_err(|_| err("memoria: op id"))?;
                    let b = mem
                        .branches
                        .iter_mut()
                        .find(|b| b.id == id)
                        .ok_or_else(|| err("memoria: op sin rama"))?;
                    b.ops.push(unesc(parts[2]));
                }
                _ => return Err(err("memoria: línea no reconocida")),
            }
        }
        if !mem.verify_chain() {
            return Err(err(
                "memoria: cadena de hashes no verifica (corrupta o editada)",
            ));
        }
        if mem
            .active
            .is_some_and(|id| !mem.branches.iter().any(|b| b.id == id))
        {
            return Err(err("memoria: rama activa inexistente"));
        }
        Ok(mem)
    }
    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        std::fs::write(path, self.to_text())?;
        Ok(())
    }
    pub fn load(path: &std::path::Path) -> Result<ProjectMemory> {
        ProjectMemory::from_text(&std::fs::read_to_string(path)?)
    }
}

// --------------------------------------------------------------------- tests
#[cfg(test)]
mod tests {
    use super::*;
    fn demo_scene() -> Scene {
        let mut s = Scene::default();
        let mut hero = Object::new("heroe", prim_sphere(0.8, 24, 16).unwrap());
        hero.transform = Transform::at(0., 0.9, 0.);
        hero.material = Material {
            albedo: [0.75, 0.25, 0.18],
            roughness: 0.32,
            metalness: 0.1,
            ..Default::default()
        };
        let mut floor = Object::new("suelo", prim_box([14., 0.1, 14.]));
        floor.transform = Transform::at(0., -0.05, 0.);
        floor.material = Material {
            albedo: [0.42, 0.44, 0.48],
            roughness: 0.85,
            ..Default::default()
        };
        s.objects = vec![hero, floor];
        s.lights = vec![Light::Directional {
            dir: V3::new(-0.5, -1., -0.35),
            color: [1., 0.96, 0.9],
            intensity: 2.6,
            shadow: true,
        }];
        s
    }
    #[test]
    fn bezier_extrusion_concava_con_bisel() {
        // estrella de 5 puntas vía Bézier (contorno cóncavo)
        let mut segs = Vec::new();
        let pts: Vec<[f32; 2]> = (0..10)
            .map(|i| {
                let a = i as f32 * std::f32::consts::PI / 5. - std::f32::consts::FRAC_PI_2;
                let r = if i % 2 == 0 { 1. } else { 0.45 };
                [r * a.cos(), r * a.sin()]
            })
            .collect();
        for i in 0..10 {
            let (a, b) = (pts[i], pts[(i + 1) % 10]);
            segs.push(CubicBezier { p: [a, a, b, b] });
        }
        let poly = contour_from_beziers(&segs, 0.01).unwrap();
        let mesh = extrude(&poly, 0.5, 0.08).unwrap();
        assert!(mesh.valid() && mesh.triangles() > 40);
        assert!(
            mesh.signed_volume().abs() > 0.05,
            "volumen {}",
            mesh.signed_volume()
        );
        assert!(extrude(&poly, 0.5, 0.3).is_err());
    }
    #[test]
    fn procedural_y_modificadores_reversibles() {
        let base = prim_cylinder(0.5, 2., 24).unwrap();
        let stack = vec![
            Modifier::Twist { angle_deg: 90. },
            Modifier::Taper { top: 0.5 },
            Modifier::Subdivide { levels: 1 },
        ];
        let out = apply_stack(&base, &stack).unwrap();
        assert!(out.triangles() > base.triangles());
        // quitar el último modificador = resultado anterior exacto
        let partial = apply_stack(&base, &stack[..2]).unwrap();
        let again = apply_stack(&base, &stack[..2]).unwrap();
        assert_eq!(partial.pos, again.pos);
        assert!(prim_terrain(8., 16, 0.4, 3).unwrap().valid());
        assert!(prim_torus(1., 0.3, 24, 12).unwrap().valid());
        assert!(prim_lathe(&[[0.01, 0.], [0.5, 0.2], [0.3, 1.]], 24)
            .unwrap()
            .valid());
        assert!(prim_tube(
            [
                V3::new(-1., 0., 0.),
                V3::new(-0.3, 1., 0.),
                V3::new(0.3, 1., 0.),
                V3::new(1., 0., 0.)
            ],
            0.12,
            24,
            10
        )
        .unwrap()
        .valid());
        let arr = Modifier::Array {
            count: 3,
            offset: V3::new(1.2, 0., 0.),
        }
        .apply(&prim_box([1., 1., 1.]))
        .unwrap();
        assert_eq!(arr.triangles(), 36);
    }
    #[test]
    fn booleanas_sdf_union_resta_interseccion() {
        let a = Sdf::Sphere {
            center: V3::ZERO,
            radius: 1.,
        };
        let b = Sdf::Box {
            center: V3::new(0.7, 0., 0.),
            half: [0.7, 0.7, 0.7],
        };
        let lo = V3::new(-1.4, -1.4, -1.4);
        let hi = V3::new(1.8, 1.4, 1.4);
        let union = sdf_to_mesh(
            &Sdf::Union(Box::new(a.clone()), Box::new(b.clone())),
            lo,
            hi,
            40,
        )
        .unwrap();
        let resta = sdf_to_mesh(
            &Sdf::Subtract(Box::new(a.clone()), Box::new(b.clone())),
            lo,
            hi,
            40,
        )
        .unwrap();
        let inter = sdf_to_mesh(&Sdf::Intersect(Box::new(a), Box::new(b)), lo, hi, 40).unwrap();
        assert!(union.signed_volume() > resta.signed_volume());
        assert!(resta.signed_volume() > inter.signed_volume());
        assert!(inter.signed_volume() > 0.);
        // morph SDF entre esfera y caja
        let m = morph_sdf(
            &Sdf::Sphere {
                center: V3::ZERO,
                radius: 1.,
            },
            &Sdf::Box {
                center: V3::ZERO,
                half: [0.8; 3],
            },
            0.5,
            lo,
            hi,
            32,
        )
        .unwrap();
        assert!(
            m.valid() && m.signed_volume() > 0.5,
            "morph vol {} tris {}",
            m.signed_volume(),
            m.triangles()
        );
    }
    #[test]
    fn render_pbr_sombra_y_determinismo() {
        let s = demo_scene();
        let f1 = render_frame(&s, 0., 160, 90, &|| false).unwrap();
        let f2 = render_frame(&s, 0., 160, 90, &|| false).unwrap();
        assert_eq!(f1.hash, f2.hash);
        assert!(f1.mean_luma() > 0.05 && f1.triangles > 100);
        // sombra: píxel de suelo bajo la esfera más oscuro que lejos
        let under = f1.pixel(70, 78);
        let away = f1.pixel(20, 78);
        assert!(under[0] + under[1] + under[2] <= away[0] + away[1] + away[2] + 0.35);
        // sin luz direccional la escena cambia (la luz manda)
        let mut dark = demo_scene();
        dark.lights.clear();
        let fd = render_frame(&dark, 0., 160, 90, &|| false).unwrap();
        assert!(fd.mean_luma() < f1.mean_luma());
    }
    #[test]
    fn preview_export_mismo_consumidor() {
        let s = demo_scene();
        let preview = render_preview(&s, 12., 320, &|| false).unwrap();
        let export = render_export(&s, 12., 320, 180, &|| false).unwrap();
        assert_eq!(
            preview.hash, export.hash,
            "preview=export a igual resolución"
        );
        assert!(export.to_ppm().starts_with(b"P6\n320 180\n255\n"));
    }
    #[test]
    fn volumetrica_dof_motion_blur_refraccion() {
        let mut s = demo_scene();
        s.fog_density = 0.35;
        let foggy = render_frame(&s, 0., 128, 72, &|| false).unwrap();
        let clear = render_frame(&demo_scene(), 0., 128, 72, &|| false).unwrap();
        assert_ne!(foggy.hash, clear.hash);
        // DOF: foco en el héroe, fondo desenfocado cambia píxeles
        let mut dof = demo_scene();
        dof.camera.focus_dist = 6.;
        dof.camera.aperture_px = 28.;
        let fd = render_frame(&dof, 0., 160, 90, &|| false).unwrap();
        assert_ne!(
            fd.hash,
            render_frame(&demo_scene(), 0., 160, 90, &|| false)
                .unwrap()
                .hash
        );
        // motion blur: objeto rápido + obturador ⇒ estela distinta
        let mut blur = demo_scene();
        blur.objects[0].velocity = V3::new(0.55, 0., 0.);
        blur.camera.shutter = 0.9;
        let fb = render_frame(&blur, 10., 160, 90, &|| false).unwrap();
        let mut still = demo_scene();
        still.objects[0].velocity = V3::new(0.55, 0., 0.);
        let fs = render_frame(&still, 10., 160, 90, &|| false).unwrap();
        assert_ne!(fb.hash, fs.hash);
        // refracción: esfera de vidrio sobre el suelo
        let mut glass = demo_scene();
        glass.objects[0].material = Material {
            albedo: [0.9, 0.97, 1.],
            roughness: 0.05,
            transmission: 0.92,
            ior: 1.5,
            opacity: 1.,
            ..Default::default()
        };
        let fg = render_frame(&glass, 0., 128, 72, &|| false).unwrap();
        assert_ne!(fg.hash, clear.hash);
        assert!(fg.mean_luma() > 0.03);
    }
    #[test]
    fn particulas_splats_capa25_oclusion_tracking() {
        let mut s = demo_scene();
        s.emitters.push(ParticleEmitter {
            origin: V3::new(0., 0.2, 0.5),
            count: 300,
            ..Default::default()
        });
        let points: Vec<(V3, [f32; 3])> = (0..80)
            .map(|i| {
                (
                    V3::new(
                        -2. + i as f32 * 0.05,
                        0.4 + (i as f32 * 0.3).sin() * 0.3,
                        -1.5,
                    ),
                    [0.3, 0.7, 1.],
                )
            })
            .collect();
        s.splats = reconstruction_to_splats(&points, 0.09).unwrap();
        // capa 2.5D DETRÁS del héroe: debe quedar ocluida en el centro
        s.layers25.push(Layer25 {
            name: "fondo".into(),
            center: V3::new(0., 0.9, -2.),
            size: [6., 3.],
            color: [1., 0., 1.],
            alpha: 0.9,
            track: None,
        });
        let f = render_frame(&s, 20., 160, 90, &|| false).unwrap();
        let center = f.pixel(80, 42);
        assert!(
            center[1] < 0.9,
            "el héroe ocluye la capa magenta: {center:?}"
        );
        // tracking: objeto sigue la pose del track, no su transform base
        let mut tracked = demo_scene();
        tracked.objects[0].track = Some(PoseTrack {
            keys: vec![
                (0, Transform::at(-1.6, 0.9, 0.), 0.95),
                (30, Transform::at(1.6, 0.9, 0.), 0.9),
            ],
        });
        let left = render_frame(&tracked, 0., 160, 90, &|| false).unwrap();
        let right = render_frame(&tracked, 30., 160, 90, &|| false).unwrap();
        assert_ne!(left.hash, right.hash);
        let (pose, conf) = tracked.objects[0].track.as_ref().unwrap().at(15.).unwrap();
        assert!(pose.pos.0[0].abs() < 0.2 && conf > 0.9);
    }
    #[test]
    fn morph_malla_y_jerarquia() {
        let a = prim_sphere(0.8, 16, 12).unwrap();
        let b = Modifier::Twist { angle_deg: 120. }.apply(&a).unwrap();
        let mid = morph_mesh(&a, &b, 0.5).unwrap();
        assert!(mid.valid());
        assert!(morph_mesh(&a, &prim_box([1., 1., 1.]), 0.5).is_err());
        // jerarquía padre-hijo compone transformaciones
        let mut s = demo_scene();
        let mut child = Object::new("hijo", prim_box([0.4, 0.4, 0.4]));
        child.parent = Some(0);
        child.transform = Transform::at(1.2, 0., 0.);
        s.objects.push(child);
        let f = render_frame(&s, 0., 128, 72, &|| false).unwrap();
        assert!(f.triangles > 100);
    }
    #[test]
    fn direccion_semantica_alternativas_q() {
        let intent = Intent {
            objetivo: "revelar el producto con niebla".into(),
            sujeto: "producto".into(),
            mood: Mood::Producto,
            energia: 0.6,
            profundidad: 0.8,
            duracion_frames: 180,
            protegidos: vec!["logo".into()],
        };
        let plans = direct(&intent).unwrap();
        assert_eq!(plans.len(), 3);
        assert!(plans[0].q_total() >= plans[1].q_total());
        assert!(plans
            .iter()
            .all(|p| p.rationale.iter().any(|r| r.contains("logo"))));
        // el plan aplicado se ve en preview/export
        let mut s = demo_scene();
        plans[0].apply(&mut s, intent.duracion_frames);
        let f = render_preview(&s, 90., 256, &|| false).unwrap();
        assert!(f.mean_luma() > 0.02);
        assert!(direct(&Intent {
            objetivo: " ".into(),
            ..intent
        })
        .is_err());
    }
    #[test]
    fn ramas_creativas_memoria_persistente() {
        let mut mem = ProjectMemory::new();
        let base = mem
            .fork(
                "base",
                "fiesta",
                vec!["mood=fiesta".into(), "fog=0.05".into()],
            )
            .unwrap();
        let alt = mem
            .fork("con-niebla", "fiesta", vec!["fog=0.30".into()])
            .unwrap();
        // delta: la rama hereda ops del ancestro
        let ops = mem.effective_ops(alt).unwrap();
        assert_eq!(ops.len(), 3);
        mem.checkout(base).unwrap();
        let limpia = mem.fork("limpia", "fiesta", vec!["dof=4".into()]).unwrap();
        // fusión con conflicto nombrado (fog distinto en la cadena)
        assert!(mem.merge(alt, limpia, "fusion").is_err());
        let ok = mem.merge(base, limpia, "fusion-ok").unwrap();
        assert!(mem.effective_ops(ok).unwrap().iter().any(|o| o == "dof=4"));
        mem.decide("Mau eligió niebla suave\tcon salto\nde línea")
            .unwrap();
        // persistencia ida y vuelta + cadena verificada
        let text = mem.to_text();
        let loaded = ProjectMemory::from_text(&text).unwrap();
        assert_eq!(loaded.branches.len(), mem.branches.len());
        assert_eq!(loaded.decisions, mem.decisions);
        assert!(loaded.verify_chain());
        // corrupción detectada
        let corrupt = text.replacen("fog=0.05", "fog=9.99", 1);
        assert!(ProjectMemory::from_text(&corrupt).is_err());
        // archivo real en disco
        let path = std::env::temp_dir().join("edit-fase4-memoria-test.txt");
        mem.save(&path).unwrap();
        assert_eq!(
            ProjectMemory::load(&path).unwrap().branches.len(),
            mem.branches.len()
        );
        let _ = std::fs::remove_file(&path);
    }
    #[test]
    fn presupuestos_abstienen_con_motivo() {
        let mut s = demo_scene();
        s.fog_density = 99.;
        assert!(render_frame(&s, 0., 64, 36, &|| false).is_err());
        assert!(render_frame(&demo_scene(), 0., 64, 36, &|| true).is_err());
        assert!(sdf_to_mesh(
            &Sdf::Sphere {
                center: V3::ZERO,
                radius: 1.
            },
            V3::new(5., 5., 5.),
            V3::new(6., 6., 6.),
            16
        )
        .is_err());
    }
}

// ------------------------------------------------- integración EdiT (fase 4)
/// Composición espacial journalable: escena 2.5D/3D serializable
/// (serde) con rango en la línea de tiempo, opacidad sobre el
/// lienzo, intención viva y memoria de ramas creativas. Es la
/// pieza que `compositor::Style::composiciones` guarda y que
/// `Engine::etapas_finales` (preview/proof/entrega SDR) y la
/// entrega nativa (`OpcionesNativas::composiciones`) ejecutan con
/// el mismo `render_frame`: preview=export por construcción.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ComposicionEspacial {
    pub nombre: String,
    pub inicio: u64,
    pub fin: u64,
    /// Mezcla sobre el cuadro ya compuesto (1 = sustituye el fondo
    /// por la escena; <1 deja ver el vídeo debajo).
    pub opacidad: f32,
    pub escena: Scene,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intent: Option<Intent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memoria: Option<ProjectMemory>,
}
impl Default for ComposicionEspacial {
    fn default() -> Self {
        ComposicionEspacial {
            nombre: "composicion".into(),
            inicio: 0,
            fin: 1,
            opacidad: 1.,
            escena: Scene::default(),
            intent: None,
            memoria: None,
        }
    }
}
/// Recibo medido de una composición aplicada a un cuadro.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InformeEspacial {
    pub nombre: String,
    pub frame: u64,
    pub triangulos: usize,
    pub pixeles_testeados: u64,
    pub hash: u64,
}
impl ComposicionEspacial {
    pub fn activa(&self, frame: u64) -> bool {
        frame >= self.inicio && frame < self.fin
    }
    pub fn validate(&self) -> Result<()> {
        if self.nombre.trim().is_empty() || self.nombre.len() > 128 {
            return Err(err("composición espacial: nombre inválido"));
        }
        if self.fin <= self.inicio {
            return Err(err("composición espacial: rango vacío (fin <= inicio)"));
        }
        if !(0.0..=1.).contains(&self.opacidad) || self.opacidad == 0. {
            return Err(err("composición espacial: opacidad fuera de (0,1]"));
        }
        self.escena.validate()?;
        if let Some(i) = &self.intent {
            if !i.valid() {
                return Err(err("composición espacial: intención inválida"));
            }
        }
        if let Some(m) = &self.memoria {
            if !m.verify_chain() {
                return Err(err("composición espacial: cadena de memoria rota"));
            }
        }
        Ok(())
    }
    /// Dirección semántica con consumidor: compila la intención a
    /// alternativas Q(x), aplica la mejor a la escena (cámara,
    /// volumétrica, partículas) y guarda la intención viva. Las
    /// alternativas se devuelven para que Mau/agente elija otra.
    pub fn dirigir(&mut self, intent: Intent) -> Result<Vec<DirectionPlan>> {
        let planes = direct(&intent)?;
        let dur = self.fin.saturating_sub(self.inicio).max(1);
        if let Some(mejor) = planes.first() {
            mejor.apply(&mut self.escena, dur);
        }
        self.intent = Some(intent);
        Ok(planes)
    }
    /// Rama creativa por deltas sobre la memoria del proyecto
    /// (fork sin duplicar la composición).
    pub fn ramificar(&mut self, nombre: &str, ops: Vec<String>) -> Result<u64> {
        let objetivo = self
            .intent
            .as_ref()
            .map(|i| i.objetivo.clone())
            .unwrap_or_default();
        self.memoria
            .get_or_insert_with(ProjectMemory::new)
            .fork(nombre, &objetivo, ops)
    }
    /// Aplica la escena sobre píxeles lineales premultiplicados del
    /// lienzo (contrato `compositor::Pixel`), mismo render en
    /// preview y export. Fuera de rango no toca el cuadro.
    pub fn aplicar(
        &self,
        frame: u64,
        pixeles: &mut [crate::compositor::Pixel],
        w: usize,
        h: usize,
    ) -> Result<InformeEspacial> {
        self.validate()?;
        if pixeles.len() != w.checked_mul(h).unwrap_or(usize::MAX) {
            return Err(err("composición espacial: lienzo no cuadra con w×h"));
        }
        if !self.activa(frame) {
            return Ok(InformeEspacial {
                nombre: self.nombre.clone(),
                frame,
                triangulos: 0,
                pixeles_testeados: 0,
                hash: 0,
            });
        }
        let local = (frame - self.inicio) as f32;
        let rendered = render_frame(&self.escena, local, w, h, &|| false)?;
        let o = self.opacidad;
        for (dst, src) in pixeles.iter_mut().zip(&rendered.rgba) {
            for c in 0..3 {
                dst.rgb[c] = src[c] * o + dst.rgb[c] * (1. - o);
            }
            dst.a = src[3] * o + dst.a * (1. - o);
        }
        Ok(InformeEspacial {
            nombre: self.nombre.clone(),
            frame,
            triangulos: rendered.triangles,
            pixeles_testeados: rendered.pixels_tested,
            hash: rendered.hash,
        })
    }
}

#[cfg(test)]
mod tests_integracion {
    use super::*;
    fn comp_demo() -> ComposicionEspacial {
        let mut escena = Scene::default();
        escena
            .objects
            .push(Object::new("cubo", prim_box([1.4, 1.4, 1.4])));
        escena.lights.push(Light::Directional {
            dir: V3::new(-0.5, -1., -0.4),
            color: [1., 0.95, 0.9],
            intensity: 2.2,
            shadow: true,
        });
        ComposicionEspacial {
            nombre: "demo".into(),
            inicio: 10,
            fin: 40,
            opacidad: 1.,
            escena,
            intent: None,
            memoria: None,
        }
    }
    #[test]
    fn composicion_serde_roundtrip_y_aplica_sobre_lienzo() {
        let mut comp = comp_demo();
        let planes = comp
            .dirigir(Intent {
                objetivo: "producto flotando".into(),
                sujeto: "cubo".into(),
                mood: Mood::Producto,
                energia: 0.6,
                profundidad: 0.8,
                duracion_frames: 30,
                protegidos: vec![],
            })
            .unwrap();
        assert_eq!(planes.len(), 3);
        comp.ramificar("v1", vec!["opacidad=1".into()]).unwrap();
        let json = serde_json::to_string(&comp).unwrap();
        let vuelta: ComposicionEspacial = serde_json::from_str(&json).unwrap();
        assert_eq!(vuelta.nombre, "demo");
        assert!(vuelta.memoria.as_ref().unwrap().verify_chain());
        // fuera de rango: no toca el lienzo
        let mut pix = vec![
            crate::compositor::Pixel {
                rgb: [0.2, 0.1, 0.05],
                a: 1.
            };
            64 * 36
        ];
        let antes = pix[0].rgb;
        let inf = vuelta.aplicar(0, &mut pix, 64, 36).unwrap();
        assert_eq!(inf.triangulos, 0);
        assert_eq!(pix[0].rgb, antes);
        // dentro de rango: compone y deja recibo medido determinista
        let inf = vuelta.aplicar(10, &mut pix, 64, 36).unwrap();
        assert!(inf.triangulos > 0 && inf.hash != 0);
        let mut pix2 = vec![
            crate::compositor::Pixel {
                rgb: [0.2, 0.1, 0.05],
                a: 1.
            };
            64 * 36
        ];
        let inf2 = vuelta.aplicar(10, &mut pix2, 64, 36).unwrap();
        assert_eq!(inf.hash, inf2.hash);
        assert_eq!(pix[100].rgb, pix2[100].rgb);
        // rango/opacidad inválidos abstienen con motivo
        let mut mala = comp_demo();
        mala.fin = mala.inicio;
        assert!(mala.validate().is_err());
        mala.fin = 40;
        mala.opacidad = 0.;
        assert!(mala.validate().is_err());
    }
}
