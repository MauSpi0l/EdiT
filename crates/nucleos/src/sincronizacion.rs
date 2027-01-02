//! Núcleo 6 — sincronización: reloj racional exacto, mapa τ(t) por tramos
//! y remuestreo polifásico racional. La idea Geodésica: el tiempo propio de
//! cada corriente es una función τ(t) declarada, y los relojes (fps
//! 24000/1001, 48000 Hz…) se convierten sin error de coma flotante.

fn mcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.abs()
}

/// Reloj racional: un tick dura `num/den` segundos, reducido. Conversiones
/// entre relojes en aritmética entera exacta (i128) con redondeo al más
/// cercano declarado — 24000/1001 fps no deriva nunca.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelojRacional {
    pub num: i64,
    pub den: i64,
}

impl RelojRacional {
    pub fn nuevo(num: i64, den: i64) -> Option<Self> {
        if num <= 0 || den <= 0 {
            return None;
        }
        let g = mcd(num as i128, den as i128) as i64;
        Some(Self {
            num: num / g,
            den: den / g,
        })
    }
    /// Reloj de muestreo: tick = 1/hz segundos.
    pub fn muestreo(hz: u32) -> Self {
        Self::nuevo(1, hz as i64).unwrap()
    }
    /// Reloj de cuadros: tick = den/num segundos para fps num/den.
    pub fn cuadros(fps_num: u32, fps_den: u32) -> Self {
        Self::nuevo(fps_den as i64, fps_num as i64).unwrap()
    }
    pub fn segundos(&self, ticks: i64) -> f64 {
        ticks as f64 * self.num as f64 / self.den as f64
    }
    /// Ticks de este reloj → ticks de `destino`, exacto con redondeo al
    /// entero más cercano (mitades hacia arriba en magnitud).
    pub fn convertir(&self, ticks: i64, destino: &RelojRacional) -> i64 {
        // segundos = ticks·num/den; ticks_destino = segundos·den_d/num_d.
        let numerador = ticks as i128 * self.num as i128 * destino.den as i128;
        let denominador = self.den as i128 * destino.num as i128;
        let cociente = numerador / denominador;
        let resto = numerador % denominador;
        let ajuste = if 2 * resto.abs() >= denominador {
            numerador.signum()
        } else {
            0
        };
        (cociente + ajuste) as i64
    }
}

/// Mapa de tiempo propio τ(t) lineal por tramos sobre nudos (t, τ)
/// crecientes en t. Fuera del dominio se extrapola con la pendiente del
/// tramo extremo (declarado; el llamador editorial impone sus cotas).
#[derive(Clone, Debug, PartialEq)]
pub struct Tau {
    nudos: Vec<(f64, f64)>,
}

impl Tau {
    pub fn nuevo(nudos: Vec<(f64, f64)>) -> Option<Self> {
        if nudos.len() < 2
            || nudos
                .iter()
                .any(|(t, tau)| !t.is_finite() || !tau.is_finite())
            || nudos.windows(2).any(|w| w[1].0 <= w[0].0)
        {
            return None;
        }
        Some(Self { nudos })
    }
    pub fn identidad(desde: f64, hasta: f64) -> Self {
        Self {
            nudos: vec![(desde, desde), (hasta, hasta)],
        }
    }
    fn tramo(&self, t: f64) -> usize {
        self.nudos
            .partition_point(|&(nt, _)| nt <= t)
            .saturating_sub(1)
            .min(self.nudos.len() - 2)
    }
    /// τ(t): interpolación lineal, extrapolación con pendiente extrema.
    pub fn evaluar(&self, t: f64) -> f64 {
        let i = self.tramo(t);
        let (t0, tau0) = self.nudos[i];
        let (t1, tau1) = self.nudos[i + 1];
        tau0 + (tau1 - tau0) * (t - t0) / (t1 - t0)
    }
    /// dτ/dt en t: la velocidad local del tiempo propio (1 = tiempo real,
    /// 0 = congelado, <0 = rebobinado).
    pub fn derivada(&self, t: f64) -> f64 {
        let i = self.tramo(t);
        let (t0, tau0) = self.nudos[i];
        let (t1, tau1) = self.nudos[i + 1];
        (tau1 - tau0) / (t1 - t0)
    }
    /// Inversa t(τ) si τ es estrictamente creciente en los nudos; si no,
    /// `None` declarado (un τ con rebobinado no tiene inversa global).
    pub fn inversa(&self, tau: f64) -> Option<f64> {
        if self.nudos.windows(2).any(|w| w[1].1 <= w[0].1) {
            return None;
        }
        let invertidos: Vec<(f64, f64)> = self.nudos.iter().map(|&(t, ta)| (ta, t)).collect();
        Some(Tau { nudos: invertidos }.evaluar(tau))
    }
    pub fn nudos(&self) -> &[(f64, f64)] {
        &self.nudos
    }
}

/// Remuestreo polifásico racional: salida/entrada = p/q (p. ej. 48000→44100
/// es p=147, q=160). Banco de p fases de un prototipo sinc×Blackman de 16
/// tomas por fase, corte en min(1, p/q)/2 ciclos/muestra de entrada para
/// no aliasar al bajar. Longitud de salida: ⌊(n−1)·p/q⌋+1.
pub fn remuestrear_polifasico(x: &[f32], p: usize, q: usize) -> Vec<f32> {
    assert!(p >= 1 && q >= 1);
    if x.is_empty() {
        return Vec::new();
    }
    const TOMAS: usize = 16; // por fase
    let corte = 0.5 * (p as f64 / q as f64).min(1.0); // ciclos/muestra entrada
    // Fase f: coeficientes para offset fraccionario f/p, tomas centradas.
    let fases: Vec<Vec<f32>> = (0..p)
        .map(|f| {
            let frac = f as f64 / p as f64;
            let mut coef: Vec<f32> = (0..TOMAS)
                .map(|k| {
                    // Distancia en muestras de entrada al centro.
                    let d = k as f64 - (TOMAS / 2 - 1) as f64 - frac;
                    let sinc = if d.abs() < 1e-12 {
                        2.0 * corte
                    } else {
                        (std::f64::consts::TAU * corte * d).sin() / (std::f64::consts::PI * d)
                    };
                    let u = (k as f64 + 0.5) / TOMAS as f64;
                    let blackman = 0.42 - 0.5 * (std::f64::consts::TAU * u).cos()
                        + 0.08 * (2.0 * std::f64::consts::TAU * u).cos();
                    (sinc * blackman) as f32
                })
                .collect();
            // Normaliza ganancia DC de cada fase a 1.
            let suma: f32 = coef.iter().sum();
            if suma.abs() > 1e-9 {
                coef.iter_mut().for_each(|c| *c /= suma);
            }
            coef
        })
        .collect();
    let salida = (x.len() - 1) * p / q + 1;
    (0..salida)
        .map(|n| {
            // Posición en entrada: n·q/p = entero + fase/p.
            let numerador = n * q;
            let centro = numerador / p;
            let fase = &fases[numerador % p];
            fase.iter()
                .enumerate()
                .map(|(k, &c)| {
                    let idx = centro as i64 + k as i64 - (TOMAS / 2 - 1) as i64;
                    let muestra = if idx < 0 || idx as usize >= x.len() {
                        0.0
                    } else {
                        x[idx as usize]
                    };
                    c * muestra
                })
                .sum()
        })
        .collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn reloj_exacto_23976() {
        let cine = RelojRacional::cuadros(24000, 1001);
        let audio = RelojRacional::muestreo(48000);
        // Un cuadro 23.976 = 1001/24000 s = 2002 muestras a 48 kHz exactas.
        assert_eq!(cine.convertir(1, &audio), 2002);
        assert_eq!(cine.convertir(24000, &audio), 24000 * 2002);
        // Una hora: 3600 s a 24000/1001 = 86313.68… cuadros; ida y vuelta
        // a muestras queda a menos de un cuadro (2002 muestras), sin deriva.
        let cuadros_hora = audio.convertir(3600 * 48000, &cine);
        assert_eq!(cuadros_hora, 86314);
        assert!((cine.convertir(cuadros_hora, &audio) - 3600 * 48000).abs() <= 2002);
        assert!((cine.segundos(24000) - 1001.0).abs() < 1e-9);
        assert_eq!(RelojRacional::nuevo(2, 4), RelojRacional::nuevo(1, 2));
        assert!(RelojRacional::nuevo(0, 1).is_none());
    }

    #[test]
    fn tau_evaluar_derivada_inversa() {
        // Cámara lenta 0.5× hasta t=10, luego 2×.
        let tau = Tau::nuevo(vec![(0.0, 0.0), (10.0, 5.0), (20.0, 25.0)]).unwrap();
        assert_eq!(tau.evaluar(0.0), 0.0);
        assert_eq!(tau.evaluar(10.0), 5.0);
        assert_eq!(tau.evaluar(15.0), 15.0);
        assert_eq!(tau.derivada(5.0), 0.5);
        assert_eq!(tau.derivada(15.0), 2.0);
        assert_eq!(tau.inversa(15.0), Some(15.0));
        assert_eq!(tau.inversa(2.5), Some(5.0));
        // Extrapolación declarada con pendiente extrema.
        assert_eq!(tau.evaluar(30.0), 45.0);
        // Rebobinado: sin inversa global.
        let rebobina = Tau::nuevo(vec![(0.0, 10.0), (10.0, 0.0)]).unwrap();
        assert_eq!(rebobina.derivada(5.0), -1.0);
        assert!(rebobina.inversa(5.0).is_none());
        assert!(Tau::nuevo(vec![(0.0, 0.0)]).is_none());
    }

    #[test]
    fn polifasico_dc_y_tono() {
        // DC se conserva en el interior al subir y al bajar.
        let dc = vec![0.7f32; 4800];
        let subida = remuestrear_polifasico(&dc, 2, 1);
        assert_eq!(subida.len(), 9599);
        assert!(subida[100..9500].iter().all(|&v| (v - 0.7).abs() < 1e-4));
        let bajada = remuestrear_polifasico(&dc, 147, 160);
        assert!(
            bajada[100..bajada.len() - 100]
                .iter()
                .all(|&v| (v - 0.7).abs() < 1e-4)
        );
        // Tono de 0.1 ciclos/muestra a 48k -> 44.1k: cruces coherentes.
        let tono: Vec<f32> = (0..48000)
            .map(|i| (std::f32::consts::TAU * 0.1 * i as f32).sin())
            .collect();
        let y = remuestrear_polifasico(&tono, 147, 160);
        assert_eq!(y.len(), 47999 * 147 / 160 + 1);
        let interior = &y[1000..y.len() - 1000];
        let cruces = interior
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count();
        // 4800 ciclos en 48000; el interior recortado pierde ~ (2000/44100)*4800.
        let esperado = 4800.0 * interior.len() as f64 / y.len() as f64;
        assert!(
            (cruces as f64 - esperado).abs() < 3.0,
            "{cruces} vs {esperado}"
        );
        let rms = (interior.iter().map(|v| v * v).sum::<f32>() / interior.len() as f32).sqrt();
        assert!(
            (rms - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.02,
            "rms {rms}"
        );
    }
}
