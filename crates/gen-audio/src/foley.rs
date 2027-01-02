//! Motor de Foley procedural: pasos, impactos, viento, lluvia, ambientes
//! y sonidos asociados a objetos. Modelado físico simplificado y ruido
//! filtrado determinista por semilla; funciona sin conexión y en equipos
//! de 2–4 GB por renderizado segmentado.

use crate::{Rng, SR, normalizar_pico};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Superficie {
    Madera,
    Concreto,
    Grava,
    Tierra,
}

/// Un paso: golpe grave filtrado + transitorio de superficie. La grava
/// añade crujidos granulares; la madera, resonancia tonal breve.
pub fn paso(superficie: Superficie, semilla: u64) -> Vec<f32> {
    let dur = (SR as f32 * 0.28) as usize;
    let mut rng = Rng::new(semilla);
    let (f_golpe, corte, resonancia) = match superficie {
        Superficie::Madera => (95.0, 900.0, 0.6),
        Superficie::Concreto => (70.0, 2_400.0, 0.15),
        Superficie::Grava => (60.0, 3_500.0, 0.05),
        Superficie::Tierra => (55.0, 500.0, 0.1),
    };
    let mut salida = vec![0.0f32; dur];
    let mut lp = 0.0f32;
    let c = (std::f32::consts::TAU * corte / SR as f32).min(1.0);
    for (i, v) in salida.iter_mut().enumerate() {
        let t = i as f32 / SR as f32;
        let golpe = (std::f32::consts::TAU * f_golpe * t).sin() * (-t * 28.0).exp();
        lp += c * (rng.bipolar() - lp);
        let ruido = lp * (-t * 45.0).exp();
        let tono = if resonancia > 0.3 {
            (std::f32::consts::TAU * 210.0 * t).sin() * (-t * 18.0).exp() * resonancia
        } else {
            0.0
        };
        *v = golpe * 0.9 + ruido * 0.7 + tono * 0.4;
    }
    if superficie == Superficie::Grava {
        // Crujidos: impulsos cortos aleatorios tras el golpe.
        for _ in 0..26 {
            let pos = rng.bajo(dur / 2);
            let amp = 0.15 + rng.f32() * 0.3;
            for k in 0..90 {
                if pos + k < dur {
                    salida[pos + k] += rng.bipolar() * amp * (1.0 - k as f32 / 90.0);
                }
            }
        }
    }
    normalizar_pico(&mut salida, 0.85);
    salida
}

/// Secuencia de pasos a cadencia dada, alternando pies (variación de
/// semilla y leve diferencia de nivel), sincronizable a objetos en escena.
pub fn pasos(
    superficie: Superficie,
    cantidad: usize,
    pasos_por_minuto: f32,
    semilla: u64,
) -> Vec<f32> {
    let intervalo = (SR as f32 * 60.0 / pasos_por_minuto.clamp(20.0, 240.0)) as usize;
    let uno = paso(superficie, semilla);
    let total = intervalo * cantidad + uno.len();
    let mut salida = vec![0.0f32; total];
    for i in 0..cantidad {
        let p = paso(superficie, semilla.wrapping_add(i as u64 * 7919));
        let ganancia = if i % 2 == 0 { 1.0 } else { 0.92 };
        for (k, v) in p.iter().enumerate() {
            salida[i * intervalo + k] += v * ganancia;
        }
    }
    salida
}

/// Impacto cinematográfico: sub-grave con caída de altura + cuerpo de
/// ruido; `masa` 0..1 controla profundidad y duración.
pub fn impacto(masa: f32, semilla: u64) -> Vec<f32> {
    let masa = masa.clamp(0.0, 1.0);
    let dur_s = 0.5 + masa * 1.8;
    let dur = (SR as f32 * dur_s) as usize;
    let mut rng = Rng::new(semilla);
    let mut salida = vec![0.0f32; dur];
    let mut fase = 0.0f32;
    let mut lp = 0.0f32;
    for (i, v) in salida.iter_mut().enumerate() {
        let t = i as f32 / SR as f32;
        let f = 30.0 + 90.0 * (-t * (3.0 - masa * 1.8)).exp();
        fase += std::f32::consts::TAU * f / SR as f32;
        let sub = fase.sin() * (-t * (2.2 - masa * 1.2)).exp();
        lp += 0.08 * (rng.bipolar() - lp);
        let cuerpo = lp * (-t * 6.0).exp();
        *v = sub * 0.95 + cuerpo * 0.8;
    }
    normalizar_pico(&mut salida, 0.95);
    salida
}

/// Viento: ruido rosa aproximado con modulación lenta de amplitud y corte.
pub fn viento(duracion_s: f32, fuerza: f32, semilla: u64) -> Vec<f32> {
    let dur = (SR as f32 * duracion_s.clamp(0.1, 600.0)) as usize;
    let fuerza = fuerza.clamp(0.0, 1.0);
    let mut rng = Rng::new(semilla);
    let mut salida = vec![0.0f32; dur];
    let (mut b0, mut b1, mut b2) = (0.0f32, 0.0f32, 0.0f32);
    let mut lp = 0.0f32;
    for (i, v) in salida.iter_mut().enumerate() {
        let t = i as f32 / SR as f32;
        let blanco = rng.bipolar();
        // Filtro de Paul Kellet para ruido rosa aproximado.
        b0 = 0.99765 * b0 + blanco * 0.0990460;
        b1 = 0.96300 * b1 + blanco * 0.2965164;
        b2 = 0.57000 * b2 + blanco * 1.0526913;
        let rosa = (b0 + b1 + b2 + blanco * 0.1848) * 0.25;
        let rafaga = 0.55
            + 0.45
                * (std::f32::consts::TAU * 0.07 * t).sin()
                * (std::f32::consts::TAU * 0.013 * t + 1.7).sin();
        let corte = 0.02 + fuerza * 0.25 * rafaga.max(0.05);
        lp += corte * (rosa - lp);
        *v = lp * (0.25 + fuerza * 0.75) * rafaga.max(0.1);
    }
    normalizar_pico(&mut salida, 0.8);
    salida
}

/// Lluvia: lecho de ruido filtrado + gotas individuales (impulsos con
/// resonancia breve) cuya densidad sigue `intensidad`.
pub fn lluvia(duracion_s: f32, intensidad: f32, semilla: u64) -> Vec<f32> {
    let dur = (SR as f32 * duracion_s.clamp(0.1, 600.0)) as usize;
    let intensidad = intensidad.clamp(0.0, 1.0);
    let mut rng = Rng::new(semilla);
    let mut salida = vec![0.0f32; dur];
    let (mut lp, mut hp_prev, mut hp) = (0.0f32, 0.0f32, 0.0f32);
    for v in salida.iter_mut() {
        let blanco = rng.bipolar();
        lp += 0.35 * (blanco - lp);
        hp = 0.92 * (hp + lp - hp_prev);
        hp_prev = lp;
        *v = hp * (0.25 + intensidad * 0.75);
    }
    let gotas = (duracion_s * (30.0 + intensidad * 420.0)) as usize;
    for _ in 0..gotas {
        let pos = rng.bajo(dur.saturating_sub(600).max(1));
        let f = 1_800.0 + rng.f32() * 2_600.0;
        let amp = 0.05 + rng.f32() * 0.16;
        for k in 0..480 {
            let t = k as f32 / SR as f32;
            salida[pos + k] += (std::f32::consts::TAU * f * t).sin() * (-t * 160.0).exp() * amp;
        }
    }
    normalizar_pico(&mut salida, 0.8);
    salida
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rms;

    #[test]
    fn foley_determinista_y_audible() {
        for superficie in [
            Superficie::Madera,
            Superficie::Concreto,
            Superficie::Grava,
            Superficie::Tierra,
        ] {
            let a = paso(superficie, 5);
            assert_eq!(a, paso(superficie, 5));
            assert!(rms(&a) > 0.02, "{superficie:?} rms {}", rms(&a));
        }
        assert_eq!(impacto(0.8, 2), impacto(0.8, 2));
        assert!(rms(&impacto(0.8, 2)) > 0.05);
        assert!(rms(&viento(2.0, 0.7, 3)) > 0.02);
        assert!(rms(&lluvia(2.0, 0.6, 4)) > 0.01);
    }

    #[test]
    fn pasos_a_cadencia_exacta() {
        let x = pasos(Superficie::Concreto, 4, 120.0, 9);
        // 120 pasos/min = un paso cada 0,5 s; 4 pasos + cola de uno.
        let esperado = SR as usize / 2 * 4 + (SR as f32 * 0.28) as usize;
        assert_eq!(x.len(), esperado);
    }

    #[test]
    fn lluvia_mas_intensa_mas_energia() {
        let suave = rms(&lluvia(2.0, 0.1, 11));
        let fuerte = rms(&lluvia(2.0, 1.0, 11));
        assert!(fuerte > suave, "{fuerte} vs {suave}");
    }
}
