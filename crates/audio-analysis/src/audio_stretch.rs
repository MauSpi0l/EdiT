//! Time-stretch de diálogo determinista (WSOLA clásico, sin IA).
//!
//! Cierra la abstención «τ no identidad» del plan de corrientes: la rampa
//! τ(t) del plan (tiempo de secuencia → tiempo de fuente, muestras a
//! 48 kHz) se aplica al audio del diálogo sin truncarlo ni repetirlo en
//! silencio. WSOLA (Verhelst & Roelands, 1993): granos de 1024 muestras
//! con ventana Hann, salto de síntesis de 256 y búsqueda por correlación
//! cruzada normalizada de la continuación natural del grano anterior
//! (tolerancia ±320 muestras, correlación sobre 192). DSP clásico: misma
//! entrada → misma salida bit a bit (orden de suma fijo, desempates
//! declarados, sin aleatoriedad ni flotantes dependientes de plataforma
//! más allá de IEEE-754 básico).
//!
//! Contrato:
//! * Rango seguro declarado: velocidad local ds/dt ∈ [0,5×, 2×] en cada
//!   tramo del mapa. Fuera de rango se abstiene con el motivo preciso
//!   (velocidad pedida y rango), nunca se recorta la rampa.
//! * τ identidad → salida bit a bit idéntica a la entrada.
//! * Longitud de salida exacta: la duración de secuencia del mapa.
//! * La búsqueda usa la mezcla mono; ambos canales comparten el mismo
//!   desplazamiento (la imagen estéreo no se deshace).
//! * Límites honestos: granos de ~21 ms; en material muy percusivo puede
//!   oírse duplicación de transitorios y en voces graves (periodo >
//!   tolerancia de búsqueda) la alineación de periodo es aproximada. La
//!   sincronía se mide en las pruebas con pulsos de verdad conocida.

use std::fmt;

/// Velocidad local mínima segura ds/dt (cámara lenta 0,5×), racional.
pub const VELOCIDAD_MIN: (u64, u64) = (1, 2);
/// Velocidad local máxima segura ds/dt (2×), racional.
pub const VELOCIDAD_MAX: (u64, u64) = (2, 1);
/// Grano WSOLA: 1024 muestras (~21,3 ms a 48 kHz).
pub const VENTANA: usize = 1024;
/// Salto de síntesis: 256 muestras (solape 75 %, COLA Hann exacto).
pub const SALTO: usize = 256;
/// Tolerancia de búsqueda de alineación, ± muestras.
pub const BUSQUEDA: i64 = 320;
/// Muestras de correlación por candidato (mezcla mono).
pub const CORRELACION: usize = 192;
/// Mínimo para estirar (fuente y salida): por debajo se abstiene.
pub const MIN_MUESTRAS: usize = 2048;
/// Máximo en memoria por clip (fuente y salida): ~22 min a 48 kHz.
pub const MAX_MUESTRAS: usize = 64_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Velocidad fuera del rango seguro declarado: abstención con motivo.
    FueraDeRango(String),
    /// Entrada o mapa inválidos (longitudes, muestras no finitas, …).
    Invalida(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::FueraDeRango(m) | Error::Invalida(m) => f.write_str(m),
        }
    }
}
impl std::error::Error for Error {}

/// Mapa τ de estiramiento: nodos `(t, s)` tiempo de secuencia → tiempo
/// de fuente, en muestras. Empieza en `(0, 0)`, estrictamente creciente
/// en ambos marcos y con velocidad local dentro del rango seguro.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapa {
    nodos: Vec<(u64, u64)>,
}

impl Mapa {
    pub fn nuevo(nodos: Vec<(u64, u64)>) -> Result<Self, Error> {
        if nodos.len() < 2 || nodos[0] != (0, 0) {
            return Err(Error::Invalida(
                "mapa τ de estiramiento: se exigen ≥2 nodos desde (0, 0)".into(),
            ));
        }
        if nodos.len() > 8192 {
            return Err(Error::Invalida(
                "mapa τ de estiramiento: más de 8192 nodos".into(),
            ));
        }
        for w in nodos.windows(2) {
            let (dt, ds) = (w[1].0 as u128 - w[0].0 as u128, w[1].1 as u128 - w[0].1 as u128);
            if w[1].0 <= w[0].0 || w[1].1 <= w[0].1 {
                return Err(Error::Invalida(
                    "mapa τ de estiramiento no estrictamente creciente".into(),
                ));
            }
            // 1/2 ≤ ds/dt ≤ 2, comparado en enteros exactos.
            if 2 * ds < dt || ds > 2 * dt {
                return Err(Error::FueraDeRango(format!(
                    "τ pide velocidad {:.3}× en el tramo [{}, {}) y el rango seguro del time-stretch WSOLA es [0,5×, 2×]; no se trunca el diálogo en silencio",
                    ds as f64 / dt as f64,
                    w[0].0,
                    w[1].0
                )));
            }
        }
        Ok(Self { nodos })
    }

    /// Mapa constante: `salida` muestras de secuencia recorren `fuente`.
    pub fn constante(salida: u64, fuente: u64) -> Result<Self, Error> {
        Self::nuevo(vec![(0, 0), (salida, fuente)])
    }

    pub fn nodos(&self) -> &[(u64, u64)] {
        &self.nodos
    }
    pub fn duracion_salida(&self) -> u64 {
        self.nodos[self.nodos.len() - 1].0
    }
    pub fn duracion_fuente(&self) -> u64 {
        self.nodos[self.nodos.len() - 1].1
    }
    pub fn es_identidad(&self) -> bool {
        self.nodos.iter().all(|&(t, s)| t == s)
    }
    /// Velocidad media ds/dt de todo el mapa.
    pub fn velocidad_media(&self) -> f64 {
        self.duracion_fuente() as f64 / self.duracion_salida().max(1) as f64
    }

    /// τ(t) exacto como f64 (interpolación racional del tramo; el error
    /// frente al racional es < 10⁻⁷ muestras en el presupuesto de 2 h).
    pub fn fuente_en(&self, t: u64) -> f64 {
        let i = self
            .nodos
            .partition_point(|n| n.0 <= t)
            .saturating_sub(1)
            .min(self.nodos.len() - 2);
        let (a, b) = (self.nodos[i], self.nodos[i + 1]);
        if t >= b.0 && i + 2 == self.nodos.len() {
            return b.1 as f64;
        }
        a.1 as f64 + (t - a.0) as f64 * (b.1 - a.1) as f64 / (b.0 - a.0) as f64
    }

    /// Recorte local `[a, z)` del mapa de secuencia: mapa nuevo con
    /// origen `(0, 0)`, salida `z − a` y fuente
    /// `redondear(τ(z) − τ(a))`. Los nodos interiores a menos de
    /// [`MIN_MUESTRAS`] de un borde o de otro nodo conservado se funden
    /// (su efecto es menor que un grano y el redondeo a muestra entera
    /// podría sacar un tramo diminuto del rango seguro). El redondeo de
    /// la fuente consumida es ≤ ½ muestra, declarado.
    pub fn recorte(&self, a: u64, z: u64) -> Result<Self, Error> {
        if a >= z || z > self.duracion_salida() {
            return Err(Error::Invalida(format!(
                "recorte τ [{a}, {z}) fuera del dominio [0, {}]",
                self.duracion_salida()
            )));
        }
        let base = self.fuente_en(a);
        let mut nodos = vec![(0, 0)];
        for &(t, _) in &self.nodos {
            if t > a && t < z {
                let local = t - a;
                if local >= MIN_MUESTRAS as u64
                    && z - t >= MIN_MUESTRAS as u64
                    && local - nodos[nodos.len() - 1].0 >= MIN_MUESTRAS as u64
                {
                    nodos.push((local, (self.fuente_en(t) - base).round() as u64));
                }
            }
        }
        nodos.push((z - a, (self.fuente_en(z) - base).round() as u64));
        Self::nuevo(nodos)
    }
}

/// Estira `x` (estéreo f32 a 48 kHz) según τ: la entrada debe durar
/// exactamente `mapa.duracion_fuente()` y la salida dura exactamente
/// `mapa.duracion_salida()`. Identidad → clon bit a bit.
pub fn estirar(x: &[[f32; 2]], mapa: &Mapa) -> Result<Vec<[f32; 2]>, Error> {
    if x.iter().flatten().any(|v| !v.is_finite()) {
        return Err(Error::Invalida(
            "time-stretch: muestras no finitas en la entrada".into(),
        ));
    }
    if x.len() as u64 != mapa.duracion_fuente() {
        return Err(Error::Invalida(format!(
            "time-stretch: la entrada dura {} muestras y τ consume {}",
            x.len(),
            mapa.duracion_fuente()
        )));
    }
    if mapa.es_identidad() {
        return Ok(x.to_vec());
    }
    let (fuente, salida) = (x.len(), mapa.duracion_salida() as usize);
    if fuente < MIN_MUESTRAS || salida < MIN_MUESTRAS {
        return Err(Error::Invalida(format!(
            "time-stretch: tramo de {fuente} → {salida} muestras por debajo del mínimo WSOLA de {MIN_MUESTRAS}; no se finge el estiramiento"
        )));
    }
    if fuente > MAX_MUESTRAS || salida > MAX_MUESTRAS {
        return Err(Error::Invalida(format!(
            "time-stretch: tramo de {fuente} → {salida} muestras supera el presupuesto en memoria de {MAX_MUESTRAS} por clip"
        )));
    }

    // Mezcla mono con relleno de ceros para correlacionar sin recortes
    // en los bordes, y su energía prefija para normalizar en O(1).
    const PAD: usize = 2048;
    let mut mono = vec![0f64; fuente + 2 * PAD];
    for (i, f) in x.iter().enumerate() {
        mono[PAD + i] = (f[0] as f64 + f[1] as f64) * 0.5;
    }
    let mut energia = vec![0f64; mono.len() + 1];
    for i in 0..mono.len() {
        energia[i + 1] = energia[i] + mono[i] * mono[i];
    }
    let energia_en = |desde: i64| -> f64 {
        let i = (desde + PAD as i64) as usize;
        energia[i + CORRELACION] - energia[i]
    };

    let ventana: Vec<f64> = (0..VENTANA)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / VENTANA as f64).cos())
        .collect();
    let mut acc = vec![[0f64; 2]; salida];
    let mut wsum = vec![0f64; salida];
    let mut prev_start: Option<i64> = None;
    let mut p = 0usize;
    while p < salida {
        let nominal = mapa.fuente_en(p as u64).round() as i64 - (VENTANA / 2) as i64;
        let start = match prev_start {
            None => nominal,
            Some(prev) => {
                // Referencia: continuación natural del grano anterior.
                let referencia = prev + SALTO as i64;
                let e_ref = energia_en(referencia);
                if e_ref < 1e-12 {
                    nominal // silencio: no hay periodo que alinear
                } else {
                    let puntua = |delta: i64| -> f64 {
                        let cand = nominal + delta;
                        let e_cand = energia_en(cand);
                        if e_cand < 1e-12 {
                            return -1.0;
                        }
                        let (ri, ci) = (
                            (referencia + PAD as i64) as usize,
                            (cand + PAD as i64) as usize,
                        );
                        let mut suma = 0f64;
                        for k in 0..CORRELACION {
                            suma += mono[ri + k] * mono[ci + k];
                        }
                        suma / (e_ref * e_cand).sqrt()
                    };
                    // Grueso paso 8 y refinado ±7: determinista, con
                    // desempate por menor |δ| y después menor δ.
                    let mut deltas: Vec<i64> = (-BUSQUEDA..=BUSQUEDA).step_by(8).collect();
                    deltas.sort_by_key(|d| (d.abs(), *d));
                    let mut mejor = 0i64;
                    let mut mejor_puntos = f64::NEG_INFINITY;
                    for d in deltas {
                        let s = puntua(d);
                        if s > mejor_puntos {
                            mejor_puntos = s;
                            mejor = d;
                        }
                    }
                    let mut finos: Vec<i64> = ((mejor - 7)..=(mejor + 7))
                        .filter(|d| d.abs() <= BUSQUEDA)
                        .collect();
                    finos.sort_by_key(|d| (d.abs(), *d));
                    for d in finos {
                        let s = puntua(d);
                        if s > mejor_puntos {
                            mejor_puntos = s;
                            mejor = d;
                        }
                    }
                    nominal + mejor
                }
            }
        };
        // Overlap-add del grano centrado en p (salida) y en τ(p) (fuente).
        for i in 0..VENTANA {
            let out = p as i64 - (VENTANA / 2) as i64 + i as i64;
            if out < 0 || out as usize >= salida {
                continue;
            }
            let src = start + i as i64;
            if src < 0 || src as usize >= fuente {
                continue;
            }
            let w = ventana[i];
            let f = x[src as usize];
            acc[out as usize][0] += w * f[0] as f64;
            acc[out as usize][1] += w * f[1] as f64;
            wsum[out as usize] += w;
        }
        prev_start = Some(start);
        p += SALTO;
    }
    Ok(acc
        .iter()
        .zip(&wsum)
        .map(|(a, w)| {
            if *w > 1e-6 {
                [(a[0] / w) as f32, (a[1] / w) as f32]
            } else {
                [0.0, 0.0]
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tono(n: usize, hz: f64, amp: f64) -> Vec<[f32; 2]> {
        (0..n)
            .map(|i| {
                let v = amp * (2.0 * std::f64::consts::PI * hz * i as f64 / 48000.0).sin();
                [v as f32, v as f32]
            })
            .collect()
    }

    fn rms(x: &[[f32; 2]], ch: usize) -> f64 {
        (x.iter().map(|f| (f[ch] as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    /// Frecuencia por cruces por cero ascendentes en el tramo central.
    fn frecuencia_zcr(x: &[[f32; 2]], ch: usize) -> f64 {
        let (a, b) = (x.len() / 4, 3 * x.len() / 4);
        let mut cruces = Vec::new();
        for i in a + 1..b {
            if x[i - 1][ch] < 0.0 && x[i][ch] >= 0.0 {
                cruces.push(i);
            }
        }
        (cruces.len() - 1) as f64 * 48000.0 / (cruces[cruces.len() - 1] - cruces[0]) as f64
    }

    /// Magnitud Goertzel normalizada (amplitud estimada del parcial).
    fn parcial(x: &[[f32; 2]], ch: usize, hz: f64) -> f64 {
        let (a, b) = (x.len() / 4, 3 * x.len() / 4);
        let (mut re, mut im) = (0f64, 0f64);
        for i in a..b {
            let fase = 2.0 * std::f64::consts::PI * hz * i as f64 / 48000.0;
            re += x[i][ch] as f64 * fase.cos();
            im -= x[i][ch] as f64 * fase.sin();
        }
        2.0 * (re * re + im * im).sqrt() / (b - a) as f64
    }

    #[test]
    fn identidad_bit_a_bit_y_determinismo() {
        // Señal pseudoaleatoria determinista (LCG), no trivial.
        let mut s = 12345u32;
        let x: Vec<[f32; 2]> = (0..48000)
            .map(|_| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                let v = s as f32 / u32::MAX as f32 * 2.0 - 1.0;
                [v, -v * 0.5]
            })
            .collect();
        let id = Mapa::nuevo(vec![(0, 0), (24000, 24000), (48000, 48000)]).unwrap();
        let y = estirar(&x, &id).unwrap();
        assert!(x.iter().zip(&y).all(|(a, b)| a[0].to_bits() == b[0].to_bits()
            && a[1].to_bits() == b[1].to_bits()));
        // Determinismo: dos estiramientos idénticos, bit a bit.
        let mapa = Mapa::constante(38400, 48000).unwrap();
        let (a, b) = (estirar(&x, &mapa).unwrap(), estirar(&x, &mapa).unwrap());
        assert_eq!(a.len(), 38400);
        assert!(a.iter().zip(&b).all(|(u, v)| u[0].to_bits() == v[0].to_bits()
            && u[1].to_bits() == v[1].to_bits()));
    }

    #[test]
    fn rango_seguro_y_abstenciones() {
        // Bordes del rango: admitidos.
        assert!(Mapa::constante(24000, 48000).is_ok(), "2× exacto");
        assert!(Mapa::constante(96000, 48000).is_ok(), "0,5× exacto");
        // Fuera de rango: abstención con la velocidad pedida en el motivo.
        for (salida, fuente, pedida) in [(19200u64, 48000u64, "2.500"), (120000, 48000, "0.400")] {
            match Mapa::constante(salida, fuente) {
                Err(Error::FueraDeRango(m)) => {
                    assert!(m.contains(pedida) && m.contains("[0,5×, 2×]"), "{m}")
                }
                otro => panic!("se esperaba abstención fuera de rango: {otro:?}"),
            }
        }
        // Un tramo fuera de rango contamina el mapa entero, con su tramo.
        let err = Mapa::nuevo(vec![(0, 0), (48000, 48000), (56000, 96000)]).unwrap_err();
        assert!(matches!(err, Error::FueraDeRango(ref m) if m.contains("[48000, 56000)")), "{err}");
        // Entradas inválidas: longitud, no finitas, demasiado corto.
        let mapa = Mapa::constante(24000, 48000).unwrap();
        assert!(estirar(&tono(1000, 440.0, 0.5), &mapa).is_err());
        let mut x = tono(48000, 440.0, 0.5);
        x[10] = [f32::NAN, 0.0];
        assert!(estirar(&x, &mapa).is_err());
        let corto = Mapa::constante(1000, 1500).unwrap();
        assert!(matches!(
            estirar(&tono(1500, 440.0, 0.5), &corto),
            Err(Error::Invalida(ref m)) if m.contains("mínimo WSOLA")
        ));
    }

    #[test]
    fn tono_conserva_tono_energia_y_thd() {
        // Verdad conocida: seno 440 Hz amplitud 0,5 → RMS 0,5/√2.
        let x = tono(48000, 440.0, 0.5);
        for (salida, nombre) in [(24000u64, "2×"), (32000, "1,5×"), (64000, "0,75×"), (96000, "0,5×")] {
            let y = estirar(&x, &Mapa::constante(salida, 48000).unwrap()).unwrap();
            assert_eq!(y.len() as u64, salida);
            let f = frecuencia_zcr(&y, 0);
            let esperado_rms = 0.5 / std::f64::consts::SQRT_2;
            let r = rms(&y[y.len() / 4..3 * y.len() / 4], 0);
            let fundamental = parcial(&y, 0, 440.0);
            let armonicos: f64 = [880.0, 1320.0, 1760.0, 2200.0]
                .iter()
                .map(|h| parcial(&y, 0, *h).powi(2))
                .sum::<f64>()
                .sqrt();
            let thd_db = 20.0 * (armonicos / fundamental).log10();
            println!("tono {nombre}: f={f:.2} Hz rms={r:.4} (esperado {esperado_rms:.4}) THD={thd_db:.1} dB");
            assert!((f - 440.0).abs() < 4.4, "{nombre}: tono {f} Hz, esperado 440±1 %");
            assert!((r / esperado_rms - 1.0).abs() < 0.05, "{nombre}: RMS {r}");
            assert!(thd_db < -20.0, "{nombre}: THD {thd_db:.1} dB");
        }
    }

    #[test]
    fn pulsos_sincronia_medida_en_muestras() {
        // Tren de pulsos cada 12000 muestras (verdad conocida exacta).
        let mut x = vec![[0f32; 2]; 96000];
        for k in 0..8 {
            x[k * 12000] = [0.9, 0.9];
            x[k * 12000 + 1] = [0.45, 0.45];
        }
        for (salida, velocidad) in [(64000u64, 1.5f64), (128000, 0.75), (48000, 2.0), (192000, 0.5)] {
            let y = estirar(&x, &Mapa::constante(salida, 96000).unwrap()).unwrap();
            // Picos locales > 0,15 separados ≥4000 muestras. A 2× el
            // pulso se reparte entre dos granos y su pico baja de 0,9 a
            // ~0,27: artefacto de transitorio medido, no oculto.
            let mut picos: Vec<usize> = Vec::new();
            for i in 0..y.len() - 1 {
                if y[i][0] > 0.15 && (i == 0 || y[i][0] >= y[i - 1][0]) && y[i][0] > y[i + 1][0]
                    && picos.last().is_none_or(|&p| i - p >= 4000)
                {
                    picos.push(i);
                }
            }
            assert_eq!(picos.len(), 8, "velocidad {velocidad}: picos {picos:?}");
            let mut error_max = 0i64;
            for (k, &p) in picos.iter().enumerate() {
                let esperado = (k as f64 * 12000.0 / velocidad).round() as i64;
                error_max = error_max.max((p as i64 - esperado).abs());
            }
            println!("pulsos {velocidad}×: error de alineación máximo {error_max} muestras");
            // Un grano WSOLA son 1024 muestras: la sincronía debe quedar
            // muy por debajo; el bound es medio grano.
            assert!(error_max <= 512, "{velocidad}×: error {error_max} muestras");
        }
    }

    /// Voz sintética formántica: armónicos de F0=120 Hz con envolvente
    /// de formantes (730/1090/2440 Hz) en sílabas con pausas conocidas.
    fn voz_formantica(n: usize) -> Vec<[f32; 2]> {
        (0..n)
            .map(|i| {
                let t = i as f64 / 48000.0;
                // Sílabas de 0,3 s cada 0,5 s, envolvente suave.
                let fase = t % 0.5;
                let env = if fase < 0.3 {
                    (std::f64::consts::PI * fase / 0.3).sin().powi(2)
                } else {
                    0.0
                };
                let v: f64 = (1..=40)
                    .map(|k| {
                        let f = 120.0 * k as f64;
                        let formante = [730.0, 1090.0, 2440.0]
                            .iter()
                            .map(|c| (-((f - c) / 220.0).powi(2)).exp())
                            .sum::<f64>();
                        (0.02 + formante) / k as f64
                            * (2.0 * std::f64::consts::PI * f * t).sin()
                    })
                    .sum();
                let v = (v * env * 0.35) as f32;
                [v, v]
            })
            .collect()
    }

    fn f0_autocorrelacion(x: &[[f32; 2]], desde: usize, hasta: usize) -> f64 {
        let seg = &x[desde..hasta];
        let mut mejor = (0usize, f64::NEG_INFINITY);
        for lag in 160..=800usize {
            // 60–300 Hz
            let (mut suma, mut energia) = (0f64, 0f64);
            for i in 0..seg.len() - lag {
                suma += seg[i][0] as f64 * seg[i + lag][0] as f64;
                energia += (seg[i][0] as f64).powi(2);
            }
            let r = suma / energia.max(1e-18);
            if r > mejor.1 {
                mejor = (lag, r);
            }
        }
        48000.0 / mejor.0 as f64
    }

    #[test]
    fn voz_formantica_f0_formantes_y_silabas() {
        let x = voz_formantica(96000); // 2 s, sílabas en 0, 0,5, 1,0, 1,5 s
        for (salida, velocidad) in [(76800u64, 1.25f64), (120000, 0.8)] {
            let y = estirar(&x, &Mapa::constante(salida, 96000).unwrap()).unwrap();
            // F0 en el centro de la segunda sílaba (fuente 0,65 s).
            let centro = (0.65 * 48000.0 / velocidad) as usize;
            let f0 = f0_autocorrelacion(&y, centro - 6000, centro + 6000);
            // Formante F1: parcial máximo en 500–1000 Hz (armónicos de 120).
            let f1 = (5..=8)
                .map(|k| (120.0 * k as f64, parcial(&y, 0, 120.0 * k as f64)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap()
                .0;
            // Inicios de sílaba por energía en ventanas de 480 muestras.
            let umbral = 0.25 * rms(&y, 0);
            let mut inicios = Vec::new();
            let mut dentro = false;
            for (w, bloque) in y.chunks(480).enumerate() {
                let activo = rms(bloque, 0) > umbral;
                if activo && !dentro {
                    inicios.push(w * 480);
                }
                dentro = activo;
            }
            println!(
                "voz {velocidad}×: F0={f0:.1} Hz F1≈{f1:.0} Hz inicios={inicios:?} rms={:.4} (fuente {:.4})",
                rms(&y, 0),
                rms(&x, 0)
            );
            assert!((f0 - 120.0).abs() < 6.0, "{velocidad}×: F0 {f0} Hz, esperado 120±5 %");
            assert!((600.0..=840.0).contains(&f1), "{velocidad}×: F1 {f1} Hz, esperado ≈730");
            assert_eq!(inicios.len(), 4, "{velocidad}×: sílabas {inicios:?}");
            for (k, &inicio) in inicios.iter().enumerate().skip(1) {
                let esperado = (k as f64 * 24000.0 / velocidad) as i64;
                let error = (inicio as i64 - esperado).abs();
                assert!(error <= 2400, "{velocidad}× sílaba {k}: error {error} muestras");
            }
            assert!(
                (rms(&y, 0) / rms(&x, 0) - 1.0).abs() < 0.10,
                "{velocidad}×: energía no conservada"
            );
        }
    }

    #[test]
    fn rampa_tau_variable_y_estereo() {
        // Rampa: 1 s a 1× y después 0,5 s de secuencia recorren 1 s de
        // fuente (2×). Pulso en la fuente 72000 → salida 60000 exactos.
        let mut x = tono(96000, 440.0, 0.3);
        for k in 0..8 {
            x[k * 12000][0] += 0.9;
            x[k * 12000][1] += 0.9;
        }
        let mapa = Mapa::nuevo(vec![(0, 0), (48000, 48000), (72000, 96000)]).unwrap();
        let y = estirar(&x, &mapa).unwrap();
        assert_eq!(y.len(), 72000);
        let f_primera = frecuencia_zcr(&y[..48000], 0);
        let f_segunda = frecuencia_zcr(&y[48000..], 0);
        println!("rampa: f1={f_primera:.1} Hz f2={f_segunda:.1} Hz");
        assert!((f_primera - 440.0).abs() < 22.0 && (f_segunda - 440.0).abs() < 22.0);
        // Estéreo: L 440 Hz, R 660 Hz, sin diafonía apreciable.
        let estereo: Vec<[f32; 2]> = (0..48000)
            .map(|i| {
                let t = i as f64 / 48000.0;
                [
                    (0.5 * (2.0 * std::f64::consts::PI * 440.0 * t).sin()) as f32,
                    (0.5 * (2.0 * std::f64::consts::PI * 660.0 * t).sin()) as f32,
                ]
            })
            .collect();
        let y = estirar(&estereo, &Mapa::constante(32000, 48000).unwrap()).unwrap();
        assert!((frecuencia_zcr(&y, 0) - 440.0).abs() < 4.4);
        assert!((frecuencia_zcr(&y, 1) - 660.0).abs() < 6.6);
        let diafonia = parcial(&y, 0, 660.0) / parcial(&y, 0, 440.0);
        println!("estéreo: diafonía L←660 = {:.1} dB", 20.0 * diafonia.log10());
        assert!(diafonia < 0.05, "diafonía {diafonia}");
        // Silencio y DC: sin artefactos inventados.
        let silencio = estirar(&vec![[0f32; 2]; 48000], &Mapa::constante(32000, 48000).unwrap())
            .unwrap();
        assert!(silencio.iter().all(|f| f[0] == 0.0 && f[1] == 0.0));
        let dc = estirar(&vec![[0.5f32; 2]; 48000], &Mapa::constante(32000, 48000).unwrap())
            .unwrap();
        assert!(dc[4000..28000].iter().all(|f| (f[0] - 0.5).abs() < 0.01));
    }

    #[test]
    fn rms_y_pico_se_conservan() {
        // El medidor BS.1770 vive en studio (depende de este crate);
        // aquí se mide RMS/pico: el stretch no debe mover el nivel.
        let x = voz_formantica(144000);
        let y = estirar(&x, &Mapa::constante(115200, 144000).unwrap()).unwrap();
        let rms = |v: &[[f32; 2]]| {
            (v.iter().flatten().map(|s| f64::from(*s).powi(2)).sum::<f64>()
                / (v.len() * 2) as f64)
                .sqrt()
        };
        let pico = |v: &[[f32; 2]]| v.iter().flatten().fold(0.0f32, |a, s| a.max(s.abs()));
        println!(
            "RMS {:.4} → {:.4}; pico {:.4} → {:.4}",
            rms(&x),
            rms(&y),
            pico(&x),
            pico(&y)
        );
        assert!((rms(&y) / rms(&x) - 1.0).abs() < 0.05);
        assert!(pico(&y) < pico(&x) * 1.15);
    }

    #[test]
    fn recorte_local_del_mapa() {
        let mapa = Mapa::nuevo(vec![(0, 0), (48000, 57600), (96000, 115200)]).unwrap();
        let local = mapa.recorte(16000, 64000).unwrap();
        assert_eq!(local.duracion_salida(), 48000);
        // τ(64000)−τ(16000) = 76800−19200 = 57600 exactos (velocidad 1,2).
        assert_eq!(local.duracion_fuente(), 57600);
        assert!(mapa.recorte(90000, 100000).is_err());
    }
}
