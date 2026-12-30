//! Álgebra proyectiva y cuaterniones (f64): la única implementación
//! compartida para composición 3D, colocación proyectiva y tracking.
//! Determinista, sin asignaciones en las operaciones.

/// Cuaternión unitario de rotación, orden (w, x, y, z).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cuaternion {
    pub w: f64,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Cuaternion {
    pub const IDENTIDAD: Self = Self {
        w: 1.0,
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    pub fn eje_angulo(eje: [f64; 3], angulo_rad: f64) -> Option<Self> {
        let n = (eje[0] * eje[0] + eje[1] * eje[1] + eje[2] * eje[2]).sqrt();
        if n < 1e-15 || !angulo_rad.is_finite() {
            return None;
        }
        let s = (angulo_rad * 0.5).sin() / n;
        Some(Self {
            w: (angulo_rad * 0.5).cos(),
            x: eje[0] * s,
            y: eje[1] * s,
            z: eje[2] * s,
        })
    }

    pub fn norma2(self) -> f64 {
        self.w * self.w + self.x * self.x + self.y * self.y + self.z * self.z
    }

    pub fn normalizado(self) -> Option<Self> {
        let n = self.norma2().sqrt();
        (n > 1e-15).then(|| Self {
            w: self.w / n,
            x: self.x / n,
            y: self.y / n,
            z: self.z / n,
        })
    }

    pub fn conjugado(self) -> Self {
        Self {
            w: self.w,
            x: -self.x,
            y: -self.y,
            z: -self.z,
        }
    }

    /// Inverso exacto (no asume unitario): conj / |q|².
    pub fn inverso(self) -> Option<Self> {
        let n2 = self.norma2();
        (n2 > 1e-30).then(|| {
            let c = self.conjugado();
            Self {
                w: c.w / n2,
                x: c.x / n2,
                y: c.y / n2,
                z: c.z / n2,
            }
        })
    }

    /// Producto de Hamilton: aplica `otro` primero, luego `self`
    /// (misma convención que matrices columna: R = R_self · R_otro).
    pub fn mul(self, o: Self) -> Self {
        Self {
            w: self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
            x: self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            y: self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            z: self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
        }
    }

    pub fn rotar(self, v: [f64; 3]) -> [f64; 3] {
        // v' = v + 2·(qv × (qv × v + w·v)); válido para q unitario.
        let qv = [self.x, self.y, self.z];
        let cruz = |a: [f64; 3], b: [f64; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let t = cruz(qv, v);
        let interior = [
            t[0] + self.w * v[0],
            t[1] + self.w * v[1],
            t[2] + self.w * v[2],
        ];
        let u = cruz(qv, interior);
        [v[0] + 2.0 * u[0], v[1] + 2.0 * u[1], v[2] + 2.0 * u[2]]
    }

    pub fn matriz3(self) -> [[f64; 3]; 3] {
        let Self { w, x, y, z } = self;
        [
            [
                1.0 - 2.0 * (y * y + z * z),
                2.0 * (x * y - z * w),
                2.0 * (x * z + y * w),
            ],
            [
                2.0 * (x * y + z * w),
                1.0 - 2.0 * (x * x + z * z),
                2.0 * (y * z - x * w),
            ],
            [
                2.0 * (x * z - y * w),
                2.0 * (y * z + x * w),
                1.0 - 2.0 * (x * x + y * y),
            ],
        ]
    }

    /// Desde matriz de rotación (método de Shepperd, rama mayor).
    pub fn desde_matriz3(m: [[f64; 3]; 3]) -> Self {
        let traza = m[0][0] + m[1][1] + m[2][2];
        let q = if traza > m[0][0] && traza > m[1][1] && traza > m[2][2] {
            let s = (1.0 + traza).max(0.0).sqrt() * 2.0;
            Self {
                w: 0.25 * s,
                x: (m[2][1] - m[1][2]) / s,
                y: (m[0][2] - m[2][0]) / s,
                z: (m[1][0] - m[0][1]) / s,
            }
        } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
            let s = (1.0 + m[0][0] - m[1][1] - m[2][2]).max(0.0).sqrt() * 2.0;
            Self {
                w: (m[2][1] - m[1][2]) / s,
                x: 0.25 * s,
                y: (m[0][1] + m[1][0]) / s,
                z: (m[0][2] + m[2][0]) / s,
            }
        } else if m[1][1] > m[2][2] {
            let s = (1.0 + m[1][1] - m[0][0] - m[2][2]).max(0.0).sqrt() * 2.0;
            Self {
                w: (m[0][2] - m[2][0]) / s,
                x: (m[0][1] + m[1][0]) / s,
                y: 0.25 * s,
                z: (m[1][2] + m[2][1]) / s,
            }
        } else {
            let s = (1.0 + m[2][2] - m[0][0] - m[1][1]).max(0.0).sqrt() * 2.0;
            Self {
                w: (m[1][0] - m[0][1]) / s,
                x: (m[0][2] + m[2][0]) / s,
                y: (m[1][2] + m[2][1]) / s,
                z: 0.25 * s,
            }
        };
        q.normalizado().unwrap_or(Self::IDENTIDAD)
    }

    /// SLERP por el arco corto; nlerp cuando el ángulo es diminuto.
    pub fn slerp(self, otro: Self, t: f64) -> Self {
        let t = t.clamp(0.0, 1.0);
        let mut b = otro;
        let mut dot = self.w * b.w + self.x * b.x + self.y * b.y + self.z * b.z;
        if dot < 0.0 {
            b = Self {
                w: -b.w,
                x: -b.x,
                y: -b.y,
                z: -b.z,
            };
            dot = -dot;
        }
        if dot > 0.9995 {
            return Self {
                w: self.w + t * (b.w - self.w),
                x: self.x + t * (b.x - self.x),
                y: self.y + t * (b.y - self.y),
                z: self.z + t * (b.z - self.z),
            }
            .normalizado()
            .unwrap_or(Self::IDENTIDAD);
        }
        let theta = dot.clamp(-1.0, 1.0).acos();
        let sen = theta.sin();
        let (a, c) = (((1.0 - t) * theta).sin() / sen, (t * theta).sin() / sen);
        Self {
            w: a * self.w + c * b.w,
            x: a * self.x + c * b.x,
            y: a * self.y + c * b.y,
            z: a * self.z + c * b.z,
        }
    }

    /// Ángulo (rad, [0, π]) de la rotación relativa a identidad.
    pub fn angulo(self) -> f64 {
        2.0 * self.w.abs().clamp(0.0, 1.0).acos()
    }
}

/// Homografía 3×3 salvo escala: p' ≃ H·p en coordenadas homogéneas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Homografia(pub [[f64; 3]; 3]);

impl Homografia {
    pub const IDENTIDAD: Self = Self([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);

    pub fn aplicar(self, p: [f64; 2]) -> Option<[f64; 2]> {
        let h = self.0;
        let w = h[2][0] * p[0] + h[2][1] * p[1] + h[2][2];
        if w.abs() < 1e-15 {
            return None; // punto en la línea de horizonte: abstención
        }
        Some([
            (h[0][0] * p[0] + h[0][1] * p[1] + h[0][2]) / w,
            (h[1][0] * p[0] + h[1][1] * p[1] + h[1][2]) / w,
        ])
    }

    /// Composición: aplica `otro` primero (H = H_self · H_otro).
    pub fn componer(self, o: Self) -> Self {
        let mut r = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                r[i][j] =
                    self.0[i][0] * o.0[0][j] + self.0[i][1] * o.0[1][j] + self.0[i][2] * o.0[2][j];
            }
        }
        Self(r)
    }

    pub fn determinante(self) -> f64 {
        let h = self.0;
        h[0][0] * (h[1][1] * h[2][2] - h[1][2] * h[2][1])
            - h[0][1] * (h[1][0] * h[2][2] - h[1][2] * h[2][0])
            + h[0][2] * (h[1][0] * h[2][1] - h[1][1] * h[2][0])
    }

    pub fn inversa(self) -> Option<Self> {
        let h = self.0;
        let det = self.determinante();
        if det.abs() < 1e-18 {
            return None;
        }
        let cof = |i: usize, j: usize| {
            let (r, c): (Vec<usize>, Vec<usize>) = (
                (0..3).filter(|&k| k != i).collect(),
                (0..3).filter(|&k| k != j).collect(),
            );
            let menor = h[r[0]][c[0]] * h[r[1]][c[1]] - h[r[0]][c[1]] * h[r[1]][c[0]];
            if (i + j) % 2 == 0 { menor } else { -menor }
        };
        let mut inv = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                inv[j][i] = cof(i, j) / det;
            }
        }
        Some(Self(inv))
    }

    /// Escala canónica: H[2][2] = 1 si es posible; si no, norma Frobenius 1.
    pub fn normalizada(self) -> Self {
        let s = if self.0[2][2].abs() > 1e-15 {
            self.0[2][2]
        } else {
            self.0.iter().flatten().map(|v| v * v).sum::<f64>().sqrt()
        };
        if s.abs() < 1e-30 {
            return self;
        }
        let mut r = self.0;
        for fila in &mut r {
            for v in fila {
                *v /= s;
            }
        }
        Self(r)
    }

    /// DLT exacto desde 4 correspondencias (sistema 8×8, Gauss con pivote
    /// parcial, H[2][2]=1). Degenerada (3 colineales) → `None`, sin inventar.
    pub fn desde_4_puntos(origen: [[f64; 2]; 4], destino: [[f64; 2]; 4]) -> Option<Self> {
        let mut a = [[0.0f64; 9]; 8]; // 8 ecuaciones, 8 incógnitas + término
        for k in 0..4 {
            let (x, y) = (origen[k][0], origen[k][1]);
            let (u, v) = (destino[k][0], destino[k][1]);
            a[2 * k] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
            a[2 * k + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
        }
        for col in 0..8 {
            let piv = (col..8).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
            if a[piv][col].abs() < 1e-12 {
                return None;
            }
            a.swap(col, piv);
            let pivote = a[col];
            for fila in a.iter_mut().skip(col + 1) {
                let f = fila[col] / pivote[col];
                if f != 0.0 {
                    for c in col..9 {
                        fila[c] -= f * pivote[c];
                    }
                }
            }
        }
        let mut sol = [0.0f64; 8];
        for i in (0..8).rev() {
            let mut s = a[i][8];
            for c in i + 1..8 {
                s -= a[i][c] * sol[c];
            }
            sol[i] = s / a[i][i];
        }
        Some(Self([
            [sol[0], sol[1], sol[2]],
            [sol[3], sol[4], sol[5]],
            [sol[6], sol[7], 1.0],
        ]))
    }

    /// Error de reproyección RMS sobre correspondencias (píxeles).
    pub fn error_rms(self, origen: &[[f64; 2]], destino: &[[f64; 2]]) -> Option<f64> {
        if origen.is_empty() || origen.len() != destino.len() {
            return None;
        }
        let mut suma = 0.0;
        for (o, d) in origen.iter().zip(destino) {
            let p = self.aplicar(*o)?;
            suma += (p[0] - d[0]).powi(2) + (p[1] - d[1]).powi(2);
        }
        Some((suma / origen.len() as f64).sqrt())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn cuaternion_rotaciones_y_slerp() {
        let qz = Cuaternion::eje_angulo([0.0, 0.0, 2.0], std::f64::consts::FRAC_PI_2).unwrap();
        let v = qz.rotar([1.0, 0.0, 0.0]);
        assert!(
            v[0].abs() < 1e-12 && (v[1] - 1.0).abs() < 1e-12 && v[2].abs() < 1e-12,
            "{v:?}"
        );
        // Composición = matriz producto; ida y vuelta matriz↔cuaternión.
        let qx = Cuaternion::eje_angulo([1.0, 0.0, 0.0], 0.7).unwrap();
        let qc = qz.mul(qx);
        let m = qc.matriz3();
        let q2 = Cuaternion::desde_matriz3(m);
        assert!((qc.angulo() - q2.angulo()).abs() < 1e-12);
        let p = [0.3, -1.2, 2.0];
        let (a, b) = (qc.rotar(p), q2.rotar(p));
        for i in 0..3 {
            assert!((a[i] - b[i]).abs() < 1e-12);
        }
        // Inverso deshace; norma preservada.
        let qi = qc.inverso().unwrap();
        let id = qc.mul(qi);
        assert!((id.w - 1.0).abs() < 1e-12 && id.x.abs() < 1e-12);
        // SLERP: mitad de 90° = 45°, velocidad angular constante.
        let mitad = Cuaternion::IDENTIDAD.slerp(qz, 0.5);
        assert!((mitad.angulo() - std::f64::consts::FRAC_PI_4).abs() < 1e-12);
        let cuarto = Cuaternion::IDENTIDAD.slerp(qz, 0.25);
        assert!((cuarto.angulo() * 2.0 - mitad.angulo()).abs() < 1e-12);
        // Arco corto: -q es la misma rotación, slerp no da la vuelta larga.
        let neg = Cuaternion {
            w: -qz.w,
            x: -qz.x,
            y: -qz.y,
            z: -qz.z,
        };
        assert!(
            (Cuaternion::IDENTIDAD.slerp(neg, 0.5).angulo() - std::f64::consts::FRAC_PI_4).abs()
                < 1e-12
        );
        assert!(Cuaternion::eje_angulo([0.0; 3], 1.0).is_none());
    }

    #[test]
    fn homografia_dlt_composicion_e_inversa() {
        let origen = [[0.0, 0.0], [100.0, 0.0], [100.0, 80.0], [0.0, 80.0]];
        let destino = [[10.0, 5.0], [120.0, 15.0], [105.0, 95.0], [5.0, 85.0]];
        let h = Homografia::desde_4_puntos(origen, destino).unwrap();
        let rms = h.error_rms(&origen, &destino).unwrap();
        println!("DLT RMS = {rms:.3e} px");
        assert!(rms < 1e-9);
        let inv = h.inversa().unwrap();
        let id = h.componer(inv).normalizada();
        for i in 0..3 {
            for j in 0..3 {
                let esperado = if i == j { 1.0 } else { 0.0 };
                assert!(
                    (id.0[i][j] - esperado).abs() < 1e-9,
                    "id[{i}][{j}]={}",
                    id.0[i][j]
                );
            }
        }
        // Composición asociativa sobre puntos.
        let g = Homografia([[1.0, 0.1, 3.0], [0.0, 1.0, -2.0], [0.0005, 0.0, 1.0]]);
        let p = [37.0, 41.0];
        let a = h.componer(g).aplicar(p).unwrap();
        let b = h.aplicar(g.aplicar(p).unwrap()).unwrap();
        assert!((a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9);
        // Degenerada: 3 colineales en origen → abstención.
        let mal = [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [0.0, 1.0]];
        assert!(Homografia::desde_4_puntos(mal, destino).is_none());
    }
}
