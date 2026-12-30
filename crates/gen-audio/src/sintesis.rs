//! Motor de síntesis sonora: efectos cinematográficos, partículas sonoras,
//! sintetizadores y texturas. DSP nativo en Rust: aditiva, sustractiva,
//! granular, FM, wavetable, modelado físico y FFT/STFT propios.

use crate::{Envolvente, Nota, Pista, Rng, SR};

/// Instrumento de síntesis asignable a una pista editable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Instrumento {
    /// Suma de armónicos con amplitudes decrecientes (cuerdas, metales suaves).
    Aditiva { armonicos: u32, caida: f32 },
    /// Sierra filtrada por paso bajo resonante (sintetizador clásico).
    Sustractiva { corte_hz: f32, resonancia: f32 },
    /// FM de dos operadores (campanas, pianos eléctricos, texturas).
    Fm { indice: f32, relacion: f32 },
    /// Tabla de onda interpolada con barrido de posición.
    Wavetable { barrido: f32 },
    /// Cuerda pulsada por modelado físico Karplus-Strong.
    Cuerda { amortiguacion: f32 },
}

impl Instrumento {
    /// Renderiza una nota en `salida` sumando sobre lo existente, en la
    /// posición absoluta de la nota. Determinista por semilla de pista.
    pub fn render_nota(&self, nota: &Nota, env: &Envolvente, semilla: u64, salida: &mut [f32]) {
        let f0 = nota.frecuencia();
        let dur_s = nota.duracion as f32 / SR as f32;
        let total = nota.duracion as usize + (env.liberacion_s * SR as f32) as usize;
        let inicio = nota.inicio as usize;
        let mut rng = Rng::new(semilla ^ (nota.inicio << 1) ^ nota.midi as u64);
        // Estado de cuerda / filtro, inicializado una vez por nota.
        let periodo = ((SR as f32 / f0).round() as usize).max(2);
        let mut linea: Vec<f32> = (0..periodo).map(|_| rng.bipolar()).collect();
        let mut idx = 0usize;
        let (mut lp1, mut lp2) = (0.0f32, 0.0f32);
        let tabla = tabla_onda();
        for n in 0..total {
            let pos = inicio + n;
            if pos >= salida.len() {
                break;
            }
            let t = n as f32 / SR as f32;
            let fase = f0 * t;
            let muestra = match *self {
                Instrumento::Aditiva { armonicos, caida } => {
                    let mut s = 0.0f32;
                    let mut amp = 1.0f32;
                    for h in 1..=armonicos.max(1) {
                        s += amp * (std::f32::consts::TAU * fase * h as f32).sin();
                        amp *= caida.clamp(0.0, 0.99);
                    }
                    s * 0.5
                }
                Instrumento::Sustractiva {
                    corte_hz,
                    resonancia,
                } => {
                    let sierra = 2.0 * (fase - (fase + 0.5).floor());
                    let c = (std::f32::consts::TAU * corte_hz.clamp(40.0, 16_000.0) / SR as f32)
                        .min(1.0);
                    let q = resonancia.clamp(0.0, 0.95);
                    lp1 += c * (sierra - lp1 + q * (lp1 - lp2));
                    lp2 += c * (lp1 - lp2);
                    lp2 * 0.8
                }
                Instrumento::Fm { indice, relacion } => {
                    let modulador = (std::f32::consts::TAU * fase * relacion.max(0.01)).sin();
                    let indice_t = indice.max(0.0) * (-t * 2.0).exp();
                    (std::f32::consts::TAU * fase + indice_t * modulador).sin() * 0.7
                }
                Instrumento::Wavetable { barrido } => {
                    let pos_tabla = (fase.fract() * tabla.len() as f32) as usize % tabla.len();
                    let mezcla = (barrido.clamp(0.0, 1.0) * t / dur_s.max(0.01)).min(1.0);
                    let a = tabla[pos_tabla];
                    let b = tabla[(pos_tabla * 2) % tabla.len()];
                    (a * (1.0 - mezcla) + b * mezcla) * 0.7
                }
                Instrumento::Cuerda { amortiguacion } => {
                    let actual = linea[idx];
                    let siguiente = linea[(idx + 1) % periodo];
                    linea[idx] = amortiguacion.clamp(0.9, 0.999) * 0.5 * (actual + siguiente);
                    idx = (idx + 1) % periodo;
                    actual * 0.8
                }
            };
            salida[pos] += muestra * env.ganancia(t, dur_s) * nota.velocidad.clamp(0.0, 1.0);
        }
    }

    /// Renderiza una pista completa a un buffer nuevo de `total` muestras.
    pub fn render_pista(&self, pista: &Pista, semilla: u64, total: usize) -> Vec<f32> {
        let mut salida = vec![0.0f32; total];
        for nota in &pista.notas {
            self.render_nota(nota, &pista.envolvente, semilla, &mut salida);
        }
        for v in salida.iter_mut() {
            *v *= pista.ganancia;
        }
        salida
    }
}

fn tabla_onda() -> Vec<f32> {
    (0..2048)
        .map(|i| {
            let f = i as f32 / 2048.0;
            (std::f32::consts::TAU * f).sin() * 0.7
                + (std::f32::consts::TAU * f * 3.0).sin() * 0.2
                + (std::f32::consts::TAU * f * 5.0).sin() * 0.1
        })
        .collect()
}

/// Síntesis granular: reordena granos de `fuente` con densidad, tamaño y
/// dispersión de altura controlados, determinista por semilla. Base de
/// partículas sonoras y texturas cinematográficas.
pub fn granular(
    fuente: &[f32],
    duracion_muestras: usize,
    grano_muestras: usize,
    granos_por_segundo: f32,
    dispersion_altura: f32,
    semilla: u64,
) -> Vec<f32> {
    let mut salida = vec![0.0f32; duracion_muestras];
    if fuente.is_empty() || grano_muestras == 0 || duracion_muestras == 0 {
        return salida;
    }
    let mut rng = Rng::new(semilla);
    let n_granos = ((duracion_muestras as f32 / SR as f32) * granos_por_segundo.max(0.0)) as usize;
    for _ in 0..n_granos {
        let destino = rng.bajo(duracion_muestras);
        let origen = rng.bajo(fuente.len().saturating_sub(grano_muestras).max(1));
        let altura = 1.0 + rng.bipolar() * dispersion_altura.clamp(0.0, 0.9);
        for i in 0..grano_muestras {
            let pos = destino + i;
            if pos >= salida.len() {
                break;
            }
            let ventana = (std::f32::consts::PI * i as f32 / grano_muestras as f32)
                .sin()
                .powi(2);
            let lectura = origen as f32 + i as f32 * altura;
            let j = lectura as usize;
            if j + 1 < fuente.len() {
                let frac = lectura - j as f32;
                salida[pos] += (fuente[j] * (1.0 - frac) + fuente[j + 1] * frac) * ventana * 0.3;
            }
        }
    }
    salida
}

/// FFT radix-2 propia (complejos como pares). `x.len()` debe ser potencia
/// de dos; si no, se rellena con ceros hasta la siguiente.
pub fn fft(x: &mut Vec<(f32, f32)>, inversa: bool) {
    let n = x.len().next_power_of_two().max(1);
    x.resize(n, (0.0, 0.0));
    // Reordenación por inversión de bits.
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = (i as u32).reverse_bits() >> (32 - bits);
        if (j as usize) > i {
            x.swap(i, j as usize);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = std::f32::consts::TAU / len as f32 * if inversa { 1.0 } else { -1.0 };
        let (wr, wi) = (ang.cos(), ang.sin());
        for base in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (ar, ai) = x[base + k];
                let (br, bi) = x[base + k + len / 2];
                let (tr, ti) = (br * cr - bi * ci, br * ci + bi * cr);
                x[base + k] = (ar + tr, ai + ti);
                x[base + k + len / 2] = (ar - tr, ai - ti);
                let (nr, ni) = (cr * wr - ci * wi, cr * wi + ci * wr);
                cr = nr;
                ci = ni;
            }
        }
        len *= 2;
    }
    if inversa {
        for v in x.iter_mut() {
            v.0 /= n as f32;
            v.1 /= n as f32;
        }
    }
}

/// STFT: magnitudes por trama con ventana de Hann. Es la representación
/// que comparten síntesis granular, restauración y el vocoder iSTFTNet de
/// EdiT Voice.
pub fn stft_magnitudes(x: &[f32], ventana: usize, salto: usize) -> Vec<Vec<f32>> {
    if ventana == 0 || salto == 0 || x.len() < ventana {
        return Vec::new();
    }
    let mut tramas = Vec::new();
    let mut inicio = 0;
    while inicio + ventana <= x.len() {
        let mut buf: Vec<(f32, f32)> = (0..ventana)
            .map(|i| {
                let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (ventana - 1) as f32).cos();
                (x[inicio + i] * w, 0.0)
            })
            .collect();
        fft(&mut buf, false);
        tramas.push(
            buf[..ventana / 2 + 1]
                .iter()
                .map(|c| c.0.hypot(c.1))
                .collect(),
        );
        inicio += salto;
    }
    tramas
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rms;

    fn nota_prueba() -> Nota {
        Nota {
            inicio: 0,
            duracion: SR as u64 / 2,
            midi: 69,
            velocidad: 0.9,
        }
    }

    #[test]
    fn todos_los_instrumentos_suenan_y_son_deterministas() {
        let instrumentos = [
            Instrumento::Aditiva {
                armonicos: 8,
                caida: 0.6,
            },
            Instrumento::Sustractiva {
                corte_hz: 2_000.0,
                resonancia: 0.4,
            },
            Instrumento::Fm {
                indice: 3.0,
                relacion: 2.0,
            },
            Instrumento::Wavetable { barrido: 0.8 },
            Instrumento::Cuerda {
                amortiguacion: 0.996,
            },
        ];
        for inst in instrumentos {
            let mut pista = Pista::new("prueba");
            pista.notas.push(nota_prueba());
            let a = inst.render_pista(&pista, 7, SR as usize);
            let b = inst.render_pista(&pista, 7, SR as usize);
            assert_eq!(a, b, "{inst:?} no determinista");
            assert!(rms(&a) > 0.01, "{inst:?} silencioso: rms {}", rms(&a));
            assert!(a.iter().all(|v| v.is_finite() && v.abs() <= 2.0));
        }
    }

    #[test]
    fn fft_ida_y_vuelta() {
        let original: Vec<(f32, f32)> = (0..256).map(|i| ((i as f32 * 0.1).sin(), 0.0)).collect();
        let mut x = original.clone();
        fft(&mut x, false);
        fft(&mut x, true);
        for (a, b) in original.iter().zip(&x) {
            assert!((a.0 - b.0).abs() < 1e-4 && b.1.abs() < 1e-4);
        }
    }

    #[test]
    fn stft_detecta_tono() {
        let x: Vec<f32> = (0..SR as usize)
            .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / SR as f32).sin() * 0.5)
            .collect();
        let tramas = stft_magnitudes(&x, 2048, 512);
        assert!(!tramas.is_empty());
        let mag = &tramas[tramas.len() / 2];
        let pico = mag
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        let hz = pico as f32 * SR as f32 / 2048.0;
        assert!((hz - 440.0).abs() < 30.0, "pico en {hz} Hz");
    }

    #[test]
    fn granular_determinista_y_acotado() {
        let fuente: Vec<f32> = (0..SR as usize)
            .map(|i| (i as f32 * 0.05).sin() * 0.5)
            .collect();
        let a = granular(&fuente, SR as usize, 2048, 40.0, 0.2, 3);
        let b = granular(&fuente, SR as usize, 2048, 40.0, 0.2, 3);
        assert_eq!(a, b);
        assert!(rms(&a) > 0.001);
        assert!(
            granular(&[], 100, 10, 10.0, 0.0, 1)
                .iter()
                .all(|v| *v == 0.0)
        );
    }
}
