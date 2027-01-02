//! Partículas deterministas (SoA, semilla explícita, paso fijo) y BRDF
//! PBR puro (Cook-Torrance GGX + Lambert) medible sin escena.
//! La escena 3D consume estos núcleos; aquí se prueban aislados:
//! determinismo bit a bit y conservación de energía (furnace).

/// RNG xoshiro256** con semilla: misma semilla → misma secuencia, siempre.
pub struct Azar {
    s: [u64; 4],
}

impl Azar {
    pub fn nuevo(semilla: u64) -> Self {
        let mut z = semilla.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut s = [0u64; 4];
        for v in &mut s {
            z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut x = z;
            x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            *v = x ^ (x >> 31);
        }
        Self { s }
    }
    pub fn siguiente_u64(&mut self) -> u64 {
        let r = (self.s[1].wrapping_mul(5)).rotate_left(7).wrapping_mul(9);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        r
    }
    /// Uniforme [0, 1).
    pub fn unidad(&mut self) -> f32 {
        (self.siguiente_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn rango(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unidad()
    }
}

/// Sistema de partículas SoA con capacidad fija: sin asignaciones tras
/// crear (pool reutilizado, muertas compactadas por swap-remove).
pub struct Particulas {
    pub posicion: Vec<[f32; 3]>,
    pub velocidad: Vec<[f32; 3]>,
    pub edad: Vec<f32>,
    pub vida: Vec<f32>,
    capacidad: usize,
    azar: Azar,
    acumulador_emision: f32,
    pub gravedad: [f32; 3],
    pub arrastre: f32,    // 1/s
    pub turbulencia: f32, // amplitud del campo senoidal determinista
    tiempo: f32,
}

impl Particulas {
    pub fn nuevo(capacidad: usize, semilla: u64) -> Self {
        Self {
            posicion: Vec::with_capacity(capacidad),
            velocidad: Vec::with_capacity(capacidad),
            edad: Vec::with_capacity(capacidad),
            vida: Vec::with_capacity(capacidad),
            capacidad,
            azar: Azar::nuevo(semilla),
            acumulador_emision: 0.0,
            gravedad: [0.0, -9.81, 0.0],
            arrastre: 0.0,
            turbulencia: 0.0,
            tiempo: 0.0,
        }
    }

    pub fn vivas(&self) -> usize {
        self.posicion.len()
    }

    /// Emite a ritmo `por_segundo` desde `origen` con velocidad base ±
    /// dispersión esférica y vida en [vida_min, vida_max]. Devuelve cuántas
    /// nacieron (acotado por capacidad: nunca asigna de más).
    pub fn emitir(
        &mut self,
        dt: f32,
        por_segundo: f32,
        origen: [f32; 3],
        velocidad: [f32; 3],
        dispersion: f32,
        vida: (f32, f32),
    ) -> usize {
        self.acumulador_emision += por_segundo * dt;
        let mut nacidas = 0;
        while self.acumulador_emision >= 1.0 && self.posicion.len() < self.capacidad {
            self.acumulador_emision -= 1.0;
            // Dirección uniforme en esfera (z uniforme + azimut).
            let z = self.azar.rango(-1.0, 1.0);
            let az = self.azar.rango(0.0, std::f32::consts::TAU);
            let r = (1.0 - z * z).max(0.0).sqrt();
            let dir = [r * az.cos(), r * az.sin(), z];
            let mag = dispersion * self.azar.unidad();
            self.posicion.push(origen);
            self.velocidad.push([
                velocidad[0] + dir[0] * mag,
                velocidad[1] + dir[1] * mag,
                velocidad[2] + dir[2] * mag,
            ]);
            self.edad.push(0.0);
            self.vida.push(self.azar.rango(vida.0, vida.1).max(1e-4));
            nacidas += 1;
        }
        if self.posicion.len() >= self.capacidad {
            self.acumulador_emision = self.acumulador_emision.min(1.0);
        }
        nacidas
    }

    /// Paso semi-implícito (Euler simpléctico): estable con arrastre y
    /// determinista para dt fijo. Turbulencia: campo senoidal sin
    /// divergencia aproximada, función solo de (posición, tiempo).
    pub fn paso(&mut self, dt: f32) {
        self.tiempo += dt;
        let decaimiento = (-self.arrastre * dt).exp();
        let t = self.tiempo;
        let mut i = 0;
        while i < self.posicion.len() {
            self.edad[i] += dt;
            if self.edad[i] >= self.vida[i] {
                self.posicion.swap_remove(i);
                self.velocidad.swap_remove(i);
                self.edad.swap_remove(i);
                self.vida.swap_remove(i);
                continue;
            }
            let p = self.posicion[i];
            let turb = if self.turbulencia > 0.0 {
                let a = self.turbulencia;
                [
                    a * (p[1] * 1.7 + t * 0.9).sin(),
                    a * (p[2] * 1.3 + t * 1.1).sin(),
                    a * (p[0] * 1.9 + t * 0.7).sin(),
                ]
            } else {
                [0.0; 3]
            };
            for c in 0..3 {
                self.velocidad[i][c] =
                    (self.velocidad[i][c] + (self.gravedad[c] + turb[c]) * dt) * decaimiento;
                self.posicion[i][c] += self.velocidad[i][c] * dt;
            }
            i += 1;
        }
    }

    /// Alfa por partícula: entrada/salida suave (sin² de la fracción de vida).
    pub fn alfa(&self, i: usize) -> f32 {
        let f = (self.edad[i] / self.vida[i]).clamp(0.0, 1.0);
        (std::f32::consts::PI * f).sin().powi(2)
    }

    /// Huella FNV-1a de posiciones: determinismo comprobable bit a bit.
    pub fn huella(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for p in &self.posicion {
            for v in p {
                for b in v.to_bits().to_le_bytes() {
                    h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
                }
            }
        }
        h
    }
}

// ---- PBR: Cook-Torrance GGX + Lambert, luz lineal ----

/// Distribución GGX (Trowbridge-Reitz). `alfa` = roughness².
pub fn ggx_d(n_dot_h: f32, rugosidad: f32) -> f32 {
    let a = rugosidad.clamp(0.03, 1.0).powi(2);
    let a2 = a * a;
    let d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    a2 / (std::f32::consts::PI * d * d)
}

/// Geometría Smith con Schlick-GGX (k = alfa/2, iluminación directa).
pub fn smith_g(n_dot_v: f32, n_dot_l: f32, rugosidad: f32) -> f32 {
    let a = rugosidad.clamp(0.03, 1.0).powi(2);
    let k = a * 0.5;
    let g1 = |x: f32| x / (x * (1.0 - k) + k);
    g1(n_dot_v.max(0.0)) * g1(n_dot_l.max(0.0))
}

/// Fresnel-Schlick.
pub fn fresnel_schlick(cos_theta: f32, f0: [f32; 3]) -> [f32; 3] {
    let m = (1.0 - cos_theta.clamp(0.0, 1.0)).powi(5);
    std::array::from_fn(|c| f0[c] + (1.0 - f0[c]) * m)
}

/// BRDF completo (por canal): difuso Lambert atenuado por (1−F)(1−metal)
/// + especular GGX. Vectores unitarios; n·l ≤ 0 o n·v ≤ 0 → negro.
pub fn brdf_pbr(
    n: [f32; 3],
    v: [f32; 3],
    l: [f32; 3],
    albedo: [f32; 3],
    metalico: f32,
    rugosidad: f32,
) -> [f32; 3] {
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (ndl, ndv) = (dot(n, l), dot(n, v));
    if ndl <= 0.0 || ndv <= 0.0 {
        return [0.0; 3];
    }
    let h = {
        let s = [v[0] + l[0], v[1] + l[1], v[2] + l[2]];
        let len = dot(s, s).sqrt().max(1e-9);
        [s[0] / len, s[1] / len, s[2] / len]
    };
    let f0 = std::array::from_fn(|c| 0.04 + (albedo[c] - 0.04) * metalico.clamp(0.0, 1.0));
    let f = fresnel_schlick(dot(h, v).max(0.0), f0);
    let d = ggx_d(dot(n, h).max(0.0), rugosidad);
    let g = smith_g(ndv, ndl, rugosidad);
    std::array::from_fn(|c| {
        let especular = d * g * f[c] / (4.0 * ndv * ndl).max(1e-9);
        let difuso =
            (1.0 - f[c]) * (1.0 - metalico.clamp(0.0, 1.0)) * albedo[c] / std::f32::consts::PI;
        difuso + especular
    })
}

/// Reflectancia hemisférica direccional por integración numérica
/// (Gauss-Legendre en θ × uniforme en φ): la prueba furnace. Para un
/// material pasivo debe ser ≤ 1 (+ tolerancia de integración).
pub fn reflectancia_hemisferica(
    v: [f32; 3],
    albedo: [f32; 3],
    metalico: f32,
    rugosidad: f32,
) -> [f32; 3] {
    let n = [0.0, 0.0, 1.0];
    let (nt, np) = (64usize, 128usize);
    let mut suma = [0.0f64; 3];
    for i in 0..nt {
        // μ = cos θ uniforme en (0,1]: dω = dφ dμ.
        let mu = (i as f64 + 0.5) / nt as f64;
        let sen = (1.0 - mu * mu).sqrt();
        for j in 0..np {
            let phi = std::f64::consts::TAU * (j as f64 + 0.5) / np as f64;
            let l = [
                (sen * phi.cos()) as f32,
                (sen * phi.sin()) as f32,
                mu as f32,
            ];
            let f = brdf_pbr(n, v, l, albedo, metalico, rugosidad);
            for c in 0..3 {
                suma[c] += f[c] as f64 * mu;
            }
        }
    }
    let escala = std::f64::consts::TAU / (nt * np) as f64;
    std::array::from_fn(|c| (suma[c] * escala) as f32)
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::time::Instant;

    #[test]
    fn particulas_deterministas_y_acotadas() {
        let correr = |semilla: u64| {
            let mut p = Particulas::nuevo(4096, semilla);
            p.arrastre = 0.4;
            p.turbulencia = 1.5;
            let dt = 1.0 / 60.0;
            for _ in 0..240 {
                p.emitir(dt, 900.0, [0.0, 0.0, 0.0], [0.0, 4.0, 0.0], 1.2, (0.5, 2.0));
                p.paso(dt);
            }
            (p.vivas(), p.huella())
        };
        let t = Instant::now();
        let (vivas, huella) = correr(42);
        let ms = t.elapsed().as_secs_f64() * 1e3;
        assert_eq!(correr(42), (vivas, huella), "misma semilla, misma huella");
        assert_ne!(correr(43).1, huella);
        assert!(vivas > 0 && vivas <= 4096);
        println!(
            "partículas: {vivas} vivas tras 240 pasos, huella {huella:#x}, {ms:.1} ms/corrida"
        );
        // Capacidad dura: emitir de más no asigna ni supera el pool.
        let mut p = Particulas::nuevo(100, 7);
        p.emitir(1.0, 100_000.0, [0.0; 3], [0.0; 3], 1.0, (10.0, 10.0));
        assert_eq!(p.vivas(), 100);
        // Sin gravedad ni arrastre: movimiento rectilíneo exacto.
        let mut q = Particulas::nuevo(10, 1);
        q.gravedad = [0.0; 3];
        q.emitir(1.0, 1.0, [0.0; 3], [1.0, 0.0, 0.0], 0.0, (100.0, 100.0));
        for _ in 0..60 {
            q.paso(1.0 / 60.0);
        }
        assert!((q.posicion[0][0] - 1.0).abs() < 1e-5, "{:?}", q.posicion[0]);
    }

    #[test]
    fn pbr_conserva_energia_y_responde_a_rugosidad() {
        // rug < 0.2 metálico: lóbulo más estrecho que la rejilla 64x128
        // (subestima R, no crea energía); se prueba desde 0.25.
        for (metal, rug) in [(0.0, 0.1), (0.0, 0.9), (1.0, 0.25), (1.0, 0.5), (0.5, 0.3)] {
            let r = reflectancia_hemisferica([0.0, 0.0, 1.0], [1.0, 1.0, 1.0], metal, rug);
            println!("furnace metal={metal} rug={rug}: R={r:?}");
            for c in 0..3 {
                assert!(
                    r[c] <= 1.02,
                    "crea energía: metal={metal} rug={rug} R={}",
                    r[c]
                );
                assert!(r[c] > 0.0);
            }
        }
        // Rugosidad dispersa: pico especular menor y más ancho.
        let n = [0.0, 0.0, 1.0];
        let pico = |rug: f32| brdf_pbr(n, n, n, [1.0; 3], 0.0, rug)[0];
        assert!(
            pico(0.1) > pico(0.9) * 5.0,
            "{} vs {}",
            pico(0.1),
            pico(0.9)
        );
        // Metal tiñe el especular con el albedo; dieléctrico no.
        let oro = brdf_pbr(n, n, n, [1.0, 0.71, 0.29], 1.0, 0.25);
        assert!(oro[0] > oro[1] && oro[1] > oro[2], "{oro:?}");
        // Detrás de la superficie: negro.
        assert_eq!(
            brdf_pbr(n, n, [0.0, 0.0, -1.0], [1.0; 3], 0.0, 0.5),
            [0.0; 3]
        );
    }
}
