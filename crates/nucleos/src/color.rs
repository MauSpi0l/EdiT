//! Núcleo 3 — color y composición: Porter-Duff premultiplicado FP32,
//! matriz 3×3, LUT tetraédrica, OKLab y transferencias PQ/HLG.
//!
//! Convención: RGBA premultiplicado en FP32 lineal salvo que la función
//! declare otra cosa (PQ/HLG operan sobre señal codificada 0..=1, OKLab
//! sobre RGB lineal sRGB/709 D65). Sin clamp oculto: los valores fuera de
//! [0,1] viajan (HDR y gamut ancho no se recortan en el núcleo).

#![allow(clippy::excessive_precision)] // constantes OKLab/PQ con precisión publicada

/// RGBA premultiplicado FP32: `r,g,b` ya multiplicados por `a`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const TRANSPARENTE: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };
    /// Desde RGB recto (straight) y alfa.
    pub fn desde_recto(rgb: [f32; 3], a: f32) -> Self {
        Self {
            r: rgb[0] * a,
            g: rgb[1] * a,
            b: rgb[2] * a,
            a,
        }
    }
    /// A RGB recto; alfa 0 → negro declarado (sin dividir por cero).
    pub fn a_recto(self) -> [f32; 3] {
        if self.a == 0.0 {
            [0.0; 3]
        } else {
            [self.r / self.a, self.g / self.a, self.b / self.a]
        }
    }
    fn escala(self, k: f32) -> Self {
        Self {
            r: self.r * k,
            g: self.g * k,
            b: self.b * k,
            a: self.a * k,
        }
    }
    fn suma(self, o: Self) -> Self {
        Self {
            r: self.r + o.r,
            g: self.g + o.g,
            b: self.b + o.b,
            a: self.a + o.a,
        }
    }
}

/// Operadores Porter-Duff (factores Fa, Fb sobre premultiplicado).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operador {
    /// src sobre dst: Fa=1, Fb=1−αs.
    Over,
    /// src dentro de dst: Fa=αd, Fb=0.
    In,
    /// src fuera de dst: Fa=1−αd, Fb=0.
    Out,
    /// src sobre dst recortado a dst: Fa=αd, Fb=1−αs.
    Atop,
    /// XOR: Fa=1−αd, Fb=1−αs.
    Xor,
    /// Suma (plus): Fa=1, Fb=1.
    Plus,
}

/// Compone `src` con `dst` según el operador: `src·Fa + dst·Fb`.
pub fn porter_duff(src: Rgba, dst: Rgba, op: Operador) -> Rgba {
    let (fa, fb) = match op {
        Operador::Over => (1.0, 1.0 - src.a),
        Operador::In => (dst.a, 0.0),
        Operador::Out => (1.0 - dst.a, 0.0),
        Operador::Atop => (dst.a, 1.0 - src.a),
        Operador::Xor => (1.0 - dst.a, 1.0 - src.a),
        Operador::Plus => (1.0, 1.0),
    };
    src.escala(fa).suma(dst.escala(fb))
}

/// Matriz 3×3 por filas sobre RGB (primarios, balance, rotación de tono…).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matriz3x3(pub [[f32; 3]; 3]);

impl Matriz3x3 {
    pub const IDENTIDAD: Self = Self([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    pub fn aplicar(&self, rgb: [f32; 3]) -> [f32; 3] {
        self.0
            .map(|f| f[0] * rgb[0] + f[1] * rgb[1] + f[2] * rgb[2])
    }
    pub fn transpuesta(&self) -> Self {
        let m = self.0;
        Self([
            [m[0][0], m[1][0], m[2][0]],
            [m[0][1], m[1][1], m[2][1]],
            [m[0][2], m[1][2], m[2][2]],
        ])
    }
    pub fn determinante(&self) -> f32 {
        let m = self.0;
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    }
    /// Inversa por adjugado; `None` si es singular o no finita
    /// (abstención nombrada, nunca una inversa inventada).
    pub fn inversa(&self) -> Option<Self> {
        let m = self.0;
        if m.iter().flatten().any(|v| !v.is_finite()) {
            return None;
        }
        let det = self.determinante();
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let inv_det = 1.0 / det;
        Some(Self([
            [
                (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * inv_det,
                (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * inv_det,
                (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * inv_det,
            ],
            [
                (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * inv_det,
                (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * inv_det,
                (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * inv_det,
            ],
            [
                (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * inv_det,
                (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * inv_det,
                (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * inv_det,
            ],
        ]))
    }
    /// Composición: `self ∘ otra` (primero `otra`, después `self`).
    pub fn componer(&self, otra: &Self) -> Self {
        let mut out = [[0.0f32; 3]; 3];
        for (i, fila) in out.iter_mut().enumerate() {
            for (j, celda) in fila.iter_mut().enumerate() {
                *celda = (0..3).map(|k| self.0[i][k] * otra.0[k][j]).sum();
            }
        }
        Self(out)
    }
}

/// Muestreo tetraédrico de LUT 3D: `datos` con índice `r + g·n + b·n²`
/// (orden .cube), `x` normalizado 0..=1 por canal (clamp a la rejilla).
/// Interpola dentro del tetraedro según el orden de fracciones — la misma
/// geometría que usa `douno-color::Lut3d::sample`, que delega aquí.
pub fn lut_tetraedrica(datos: &[[f32; 3]], tamano: usize, x: [f32; 3]) -> [f32; 3] {
    assert!(tamano >= 2 && datos.len() == tamano * tamano * tamano);
    let n = tamano;
    let mut q = [0usize; 3];
    let mut f = [0.0f32; 3];
    for i in 0..3 {
        let v = x[i].clamp(0.0, 1.0) * (n - 1) as f32;
        q[i] = (v.floor() as usize).min(n - 2);
        f[i] = v - q[i] as f32;
    }
    let mut ejes = [0usize, 1, 2];
    for (a, b) in [(0, 1), (1, 2), (0, 1)] {
        if f[ejes[a]] < f[ejes[b]] {
            ejes.swap(a, b);
        }
    }
    let en = |p: [usize; 3]| datos[p[0] + p[1] * n + p[2] * n * n];
    let mut p = q;
    let mut previo = en(p);
    let mut out = previo;
    for eje in ejes {
        p[eje] += 1;
        let siguiente = en(p);
        for c in 0..3 {
            out[c] += f[eje] * (siguiente[c] - previo[c]);
        }
        previo = siguiente;
    }
    out
}

/// OKLab (Ottosson) desde RGB lineal sRGB/709 D65. Raíces cúbicas con signo:
/// valores negativos (fuera de gamut) no se recortan.
pub fn oklab_desde_lineal(rgb: [f32; 3]) -> [f32; 3] {
    let l = 0.4122214708 * rgb[0] + 0.5363325363 * rgb[1] + 0.0514459929 * rgb[2];
    let m = 0.2119034982 * rgb[0] + 0.6806995451 * rgb[1] + 0.1073969566 * rgb[2];
    let s = 0.0883024619 * rgb[0] + 0.2817188376 * rgb[1] + 0.6299787005 * rgb[2];
    let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

/// Inversa de [`oklab_desde_lineal`].
pub fn lineal_desde_oklab(lab: [f32; 3]) -> [f32; 3] {
    let l = lab[0] + 0.3963377774 * lab[1] + 0.2158037573 * lab[2];
    let m = lab[0] - 0.1055613458 * lab[1] - 0.0638541728 * lab[2];
    let s = lab[0] - 0.0894841775 * lab[1] - 1.2914855480 * lab[2];
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ]
}

/// PQ EOTF (SMPTE ST 2084): señal 0..=1 → luminancia absoluta cd/m².
pub fn pq_eotf(v: f32) -> f32 {
    let m1: f32 = 2610.0 / 16384.0;
    let m2: f32 = 2523.0 / 32.0;
    let c1: f32 = 3424.0 / 4096.0;
    let c2: f32 = 2413.0 / 128.0;
    let c3: f32 = 2392.0 / 128.0;
    let p = v.clamp(0.0, 1.0).powf(1.0 / m2);
    10000.0 * ((p - c1).max(0.0) / (c2 - c3 * p).max(1e-6)).powf(1.0 / m1)
}

/// PQ inversa (OETF): cd/m² → señal 0..=1.
pub fn pq_oetf(nits: f32) -> f32 {
    let m1: f64 = 2610.0 / 16384.0;
    let m2: f64 = 2523.0 / 32.0;
    let c1: f64 = 3424.0 / 4096.0;
    let c2: f64 = 2413.0 / 128.0;
    let c3: f64 = 2392.0 / 128.0;
    let y = (nits.clamp(0.0, 10000.0) as f64 / 10000.0).powf(m1);
    ((c1 + c2 * y) / (1.0 + c3 * y)).powf(m2) as f32
}

/// HLG OETF (BT.2100): luz de escena lineal (1.0 = pico nominal) → señal.
pub fn hlg_oetf(escena: f32) -> f32 {
    let e = escena.max(0.0);
    if e <= 1.0 / 12.0 {
        (3.0 * e).sqrt()
    } else {
        0.17883277 * (12.0 * e - 0.28466892).ln() + 0.55991073
    }
}

/// HLG inversa OETF: señal 0..=1 → luz de escena lineal.
pub fn hlg_inversa_oetf(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.5 {
        v * v / 3.0
    } else {
        (((v - 0.55991073) / 0.17883277).exp() + 0.28466892) / 12.0
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn porter_duff_valores_conocidos() {
        let rojo50 = Rgba::desde_recto([1.0, 0.0, 0.0], 0.5);
        let azul = Rgba::desde_recto([0.0, 0.0, 1.0], 1.0);
        let over = porter_duff(rojo50, azul, Operador::Over);
        assert_eq!(
            over,
            Rgba {
                r: 0.5,
                g: 0.0,
                b: 0.5,
                a: 1.0
            }
        );
        // Over con src opaco = src; con src transparente = dst.
        assert_eq!(porter_duff(azul, rojo50, Operador::Over), azul);
        assert_eq!(porter_duff(Rgba::TRANSPARENTE, azul, Operador::Over), azul);
        // In: recorta a la alfa de dst.
        let dentro = porter_duff(azul, rojo50, Operador::In);
        assert!((dentro.a - 0.5).abs() < 1e-6 && (dentro.b - 0.5).abs() < 1e-6);
        // Xor de opacos = transparente.
        assert_eq!(porter_duff(azul, azul, Operador::Xor), Rgba::TRANSPARENTE);
        // Premultiplicado ida y vuelta.
        assert_eq!(rojo50.a_recto(), [1.0, 0.0, 0.0]);
    }

    #[test]
    fn matriz_composicion() {
        let escala = Matriz3x3([[2.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 4.0]]);
        let permuta = Matriz3x3([[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]]);
        let compuesta = escala.componer(&permuta);
        let x = [0.1, 0.2, 0.3];
        assert_eq!(compuesta.aplicar(x), escala.aplicar(permuta.aplicar(x)));
        assert_eq!(Matriz3x3::IDENTIDAD.aplicar(x), x);
    }

    #[test]
    fn matriz_inversa_transpuesta_determinante() {
        let m = Matriz3x3([
            [0.4124, 0.3576, 0.1805],
            [0.2126, 0.7152, 0.0722],
            [0.0193, 0.1192, 0.9505],
        ]);
        let inv = m.inversa().unwrap();
        let producto = m.componer(&inv);
        for i in 0..3 {
            for j in 0..3 {
                let esperado = if i == j { 1.0 } else { 0.0 };
                assert!((producto.0[i][j] - esperado).abs() < 1e-5);
            }
        }
        assert_eq!(m.transpuesta().transpuesta(), m);
        assert!((Matriz3x3::IDENTIDAD.determinante() - 1.0).abs() < 1e-7);
        // Singular (filas dependientes) y no finita: abstención.
        assert!(
            Matriz3x3([[1.0, 2.0, 3.0], [2.0, 4.0, 6.0], [0.0, 1.0, 0.0]])
                .inversa()
                .is_none()
        );
        assert!(
            Matriz3x3([[f32::NAN, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]])
                .inversa()
                .is_none()
        );
    }

    #[test]
    fn lut_identidad_y_esquina() {
        let n = 4;
        let datos: Vec<[f32; 3]> = (0..n * n * n)
            .map(|i| {
                [
                    (i % n) as f32 / (n - 1) as f32,
                    ((i / n) % n) as f32 / (n - 1) as f32,
                    (i / (n * n)) as f32 / (n - 1) as f32,
                ]
            })
            .collect();
        for x in [
            [0.2, 0.7, 0.3],
            [1.0, 0.0, 1.0],
            [0.83, 0.11, 0.57],
            [0.0, 0.0, 0.0],
        ] {
            let y = lut_tetraedrica(&datos, n, x);
            assert!((0..3).all(|i| (x[i] - y[i]).abs() < 1e-6), "{x:?} -> {y:?}");
        }
    }

    #[test]
    fn oklab_blanco_y_ida_y_vuelta() {
        let blanco = oklab_desde_lineal([1.0, 1.0, 1.0]);
        assert!((blanco[0] - 1.0).abs() < 1e-4, "L={}", blanco[0]);
        assert!(blanco[1].abs() < 1e-4 && blanco[2].abs() < 1e-4);
        for rgb in [[0.2, 0.4, 0.6], [1.0, 0.0, 0.0], [0.01, 0.5, 2.0]] {
            let vuelta = lineal_desde_oklab(oklab_desde_lineal(rgb));
            assert!((0..3).all(|i| (rgb[i] - vuelta[i]).abs() < 1e-5), "{rgb:?}");
        }
    }

    #[test]
    fn pq_hlg_valores_conocidos() {
        assert!((pq_eotf(1.0) - 10000.0).abs() < 1.0);
        assert_eq!(pq_eotf(0.0), 0.0);
        // 1000 cd/m² ≈ señal 0.7518 (tabla ST 2084).
        assert!((pq_oetf(1000.0) - 0.7518).abs() < 0.001);
        assert!((pq_eotf(pq_oetf(203.0)) - 203.0).abs() < 0.5);
        assert!((hlg_inversa_oetf(1.0) - 1.0).abs() < 0.0001);
        assert!((hlg_inversa_oetf(0.5) - 1.0 / 12.0).abs() < 1e-6);
        assert!((hlg_oetf(hlg_inversa_oetf(0.75)) - 0.75).abs() < 1e-5);
    }
}
