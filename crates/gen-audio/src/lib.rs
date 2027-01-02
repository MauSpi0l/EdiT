//! Quinto dominio creativo de EdiT: generación de audio.
//!
//! Cuatro motores especializados sobre la ingeniería sonora ya construida
//! (mezcla, buses, LUFS y exportación viven en `douno-audio-analysis` y no
//! se duplican aquí):
//!
//! - [`musical`]: bandas sonoras y composición adaptada al montaje.
//! - [`sintesis`]: síntesis aditiva, sustractiva, granular, FM, wavetable,
//!   modelado físico (Karplus-Strong) y FFT/STFT propios.
//! - [`voz`]: EdiT Voice, arquitectura neuronal propia y compacta
//!   (15–40 M de parámetros como objetivo experimental) con fundamentos de
//!   StyleTTS 2, VITS e iSTFTNet, especializada en español latinoamericano.
//! - [`foley`]: Foley procedural determinista.
//!
//! Contrato común: nodos del grafo audiovisual ([`grafo`]), reloj racional
//! del timeline (muestras exactas a 48 kHz), pistas independientes y
//! editables, semillas deterministas con versionado de parámetros,
//! renderizado segmentado según presupuesto de memoria y abstención
//! declarada cuando falta un modelo neuronal autorizado. Lo procedural
//! funciona sin conexión y con recursos modestos; lo neuronal es opcional,
//! cuantizado y de carga diferida.

pub mod corpus;
pub mod foley;
pub mod g2p_kokoro;
pub mod grafo;
pub mod kokoro;
pub mod musical;
pub mod pipeline_voz;
pub mod sintesis;
pub mod voz;

use serde::{Deserialize, Serialize};

/// Frecuencia de muestreo del reloj racional de EdiT.
pub const SR: u32 = 48_000;

/// Versión del esquema de parámetros de generación. Cambiarla exige
/// migración explícita; un proyecto viejo nunca se reinterpreta en silencio.
pub const ESQUEMA_GENERACION: u32 = 1;

/// Generador determinista (SplitMix64 + xoshiro256** reducido). Misma
/// semilla y misma versión de parámetros ⇒ mismo audio, bit a bit.
#[derive(Clone, Debug)]
pub struct Rng {
    estado: [u64; 4],
}

impl Rng {
    pub fn new(semilla: u64) -> Self {
        let mut z = semilla.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut siguiente = || {
            z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut x = z;
            x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            x ^ (x >> 31)
        };
        Self {
            estado: [siguiente(), siguiente(), siguiente(), siguiente()],
        }
    }

    pub fn u64(&mut self) -> u64 {
        let resultado = (self.estado[1].wrapping_mul(5))
            .rotate_left(7)
            .wrapping_mul(9);
        let t = self.estado[1] << 17;
        self.estado[2] ^= self.estado[0];
        self.estado[3] ^= self.estado[1];
        self.estado[1] ^= self.estado[2];
        self.estado[0] ^= self.estado[3];
        self.estado[2] ^= t;
        self.estado[3] = self.estado[3].rotate_left(45);
        resultado
    }

    /// Uniforme en [0, 1).
    pub fn f32(&mut self) -> f32 {
        (self.u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Uniforme en [-1, 1).
    pub fn bipolar(&mut self) -> f32 {
        self.f32() * 2.0 - 1.0
    }

    /// Entero en [0, n). `n == 0` devuelve 0 sin pánico.
    pub fn bajo(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.u64() % n as u64) as usize
        }
    }
}

/// Envolvente ADSR editable por pista o nota.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Envolvente {
    pub ataque_s: f32,
    pub decaimiento_s: f32,
    pub sosten: f32,
    pub liberacion_s: f32,
}

impl Default for Envolvente {
    fn default() -> Self {
        Self {
            ataque_s: 0.01,
            decaimiento_s: 0.12,
            sosten: 0.7,
            liberacion_s: 0.25,
        }
    }
}

impl Envolvente {
    /// Ganancia en el instante `t_s` de una nota de duración `dur_s`.
    pub fn ganancia(&self, t_s: f32, dur_s: f32) -> f32 {
        if t_s < 0.0 || t_s > dur_s + self.liberacion_s {
            return 0.0;
        }
        if t_s < self.ataque_s {
            return if self.ataque_s > 0.0 {
                t_s / self.ataque_s
            } else {
                1.0
            };
        }
        let t2 = t_s - self.ataque_s;
        if t2 < self.decaimiento_s {
            let k = if self.decaimiento_s > 0.0 {
                t2 / self.decaimiento_s
            } else {
                1.0
            };
            return 1.0 + (self.sosten - 1.0) * k;
        }
        if t_s <= dur_s {
            return self.sosten;
        }
        let k = if self.liberacion_s > 0.0 {
            (t_s - dur_s) / self.liberacion_s
        } else {
            1.0
        };
        self.sosten * (1.0 - k).max(0.0)
    }
}

/// Nota editable: posición y duración en muestras exactas del reloj
/// racional, altura MIDI y velocidad.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Nota {
    pub inicio: u64,
    pub duracion: u64,
    pub midi: u8,
    pub velocidad: f32,
}

impl Nota {
    pub fn frecuencia(&self) -> f32 {
        440.0 * 2f32.powf((self.midi as f32 - 69.0) / 12.0)
    }
}

/// Pista independiente y completamente editable del resultado generado.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pista {
    pub nombre: String,
    pub notas: Vec<Nota>,
    pub envolvente: Envolvente,
    pub ganancia: f32,
}

impl Pista {
    pub fn new(nombre: &str) -> Self {
        Self {
            nombre: nombre.into(),
            notas: Vec::new(),
            envolvente: Envolvente::default(),
            ganancia: 1.0,
        }
    }
    /// Fin en muestras de la última nota (con liberación incluida).
    pub fn fin(&self) -> u64 {
        let lib = (self.envolvente.liberacion_s * SR as f32) as u64;
        self.notas
            .iter()
            .map(|n| n.inicio + n.duracion + lib)
            .max()
            .unwrap_or(0)
    }
}

/// Presupuesto de audio: memoria para renderizado segmentado. En 2–4 GB se
/// prioriza síntesis procedural por segmentos pequeños; en 16 GB caben
/// modelos generativos locales cuantizados. Más memoria = más velocidad y
/// modelos más complejos, nunca menos capacidades básicas.
/// (No es `adaptativo::PresupuestoRam` ni
/// `planificador::PresupuestoRuta` de performance: paquete D.)
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PresupuestoAudio {
    pub ram_gb: f32,
    pub segmento_muestras: usize,
    pub modelos_neuronales: bool,
}

impl PresupuestoAudio {
    pub fn desde_ram(ram_gb: f32) -> Self {
        let ram = if ram_gb.is_finite() && ram_gb > 0.0 {
            ram_gb
        } else {
            4.0
        };
        let segmento = if ram < 4.0 {
            SR as usize / 2 // 0,5 s por segmento en equipos mínimos
        } else if ram < 8.0 {
            SR as usize
        } else if ram < 16.0 {
            SR as usize * 2
        } else {
            SR as usize * 4
        };
        Self {
            ram_gb: ram,
            segmento_muestras: segmento,
            modelos_neuronales: ram >= 8.0,
        }
    }
}

/// Renderiza `total` muestras por segmentos del presupuesto, llamando a
/// `render(inicio, buffer)` por tramo. El resultado es idéntico al
/// renderizado de una sola pasada si `render` es función pura de la
/// posición absoluta (contrato de todos los motores de este crate).
pub fn render_segmentado<F: FnMut(u64, &mut [f32])>(
    total: usize,
    presupuesto: &PresupuestoAudio,
    mut render: F,
) -> Vec<f32> {
    let mut salida = vec![0.0f32; total];
    let paso = presupuesto.segmento_muestras.max(1);
    let mut inicio = 0usize;
    while inicio < total {
        let fin = (inicio + paso).min(total);
        render(inicio as u64, &mut salida[inicio..fin]);
        inicio = fin;
    }
    salida
}

/// Normaliza al pico objetivo sin recortar; silencio queda en silencio.
pub fn normalizar_pico(x: &mut [f32], pico: f32) {
    let max = x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
    if max > 1e-9 && pico > 0.0 {
        let g = pico / max;
        for v in x.iter_mut() {
            *v *= g;
        }
    }
}

pub fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rng_determinista_por_semilla() {
        let mut a = Rng::new(42);
        let mut b = Rng::new(42);
        for _ in 0..1000 {
            assert_eq!(a.u64(), b.u64());
        }
        let mut c = Rng::new(43);
        assert_ne!(Rng::new(42).u64(), c.u64());
    }

    #[test]
    fn envolvente_adsr_extremos() {
        let e = Envolvente::default();
        assert_eq!(e.ganancia(-1.0, 1.0), 0.0);
        assert!((e.ganancia(e.ataque_s, 1.0) - 1.0).abs() < 1e-6);
        assert!((e.ganancia(0.5, 1.0) - e.sosten).abs() < 1e-6);
        assert_eq!(e.ganancia(2.0, 1.0), 0.0);
    }

    #[test]
    fn presupuesto_por_ram() {
        assert_eq!(
            PresupuestoAudio::desde_ram(2.0).segmento_muestras,
            SR as usize / 2
        );
        assert!(!PresupuestoAudio::desde_ram(4.0).modelos_neuronales);
        assert!(PresupuestoAudio::desde_ram(16.0).modelos_neuronales);
        assert_eq!(PresupuestoAudio::desde_ram(f32::NAN).ram_gb, 4.0);
    }

    #[test]
    fn segmentado_identico_a_una_pasada() {
        let total = SR as usize * 3 + 17;
        let render = |inicio: u64, buf: &mut [f32]| {
            for (i, v) in buf.iter_mut().enumerate() {
                *v = ((inicio as usize + i) as f32 * 0.001).sin();
            }
        };
        let a = render_segmentado(total, &PresupuestoAudio::desde_ram(2.0), render);
        let b = render_segmentado(total, &PresupuestoAudio::desde_ram(32.0), render);
        assert_eq!(a, b);
    }
}
