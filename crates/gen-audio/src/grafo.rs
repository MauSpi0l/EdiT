//! Integración con el grafo audiovisual existente y composición
//! bidireccional: el video influye en la generación sonora y el sonido
//! puede dirigir montaje, animaciones, VFX y transiciones, bajo una sola
//! estructura matemática y el mismo reloj racional del timeline.
//!
//! Los nodos generativos son nodos nativos del grafo: comparten el
//! planificador adaptativo de CPU/GPU/RAM, producen pistas editables y se
//! registran en el journal como cualquier otra operación reversible. No
//! duplican mezcla, reproducción ni exportación.

use crate::musical::{Escena, ParametrosMusica};
use crate::voz::ControlesVoz;
use serde::{Deserialize, Serialize};

/// Nodo generativo del grafo audiovisual.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum NodoGen {
    Musical(ParametrosMusica),
    Sintesis {
        semilla: u64,
    },
    Voz {
        texto: String,
        controles: ControlesVoz,
    },
    Foley {
        semilla: u64,
    },
}

/// Rasgos del video por escena, del análisis de señal ya existente
/// (movimiento, cortes, intensidad cromática, ritmo narrativo, diálogo).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RasgosEscena {
    pub duracion_s: f32,
    pub movimiento: f32,
    pub intensidad_cromatica: f32,
    pub ritmo_narrativo: f32,
    pub hay_dialogo: bool,
}

impl RasgosEscena {
    /// Intensidad musical derivada: el diálogo baja la música (ducking
    /// compositivo, no solo de mezcla) y el movimiento la sube.
    pub fn intensidad_musical(&self) -> f32 {
        let base = 0.45 * self.movimiento.clamp(0.0, 1.0)
            + 0.25 * self.intensidad_cromatica.clamp(0.0, 1.0)
            + 0.30 * self.ritmo_narrativo.clamp(0.0, 1.0);
        if self.hay_dialogo { base * 0.45 } else { base }
    }

    pub fn a_escena_musical(&self) -> Escena {
        Escena {
            duracion_s: self.duracion_s,
            intensidad: self.intensidad_musical(),
        }
    }
}

/// Video → sonido: tempo sugerido desde el ritmo narrativo medio y
/// escenas musicales alineadas al montaje.
pub fn parametros_desde_video(
    rasgos: &[RasgosEscena],
    semilla: u64,
) -> (ParametrosMusica, Vec<Escena>) {
    let ritmo_medio = if rasgos.is_empty() {
        0.5
    } else {
        rasgos
            .iter()
            .map(|r| r.ritmo_narrativo.clamp(0.0, 1.0))
            .sum::<f32>()
            / rasgos.len() as f32
    };
    // 72 BPM reposo narrativo → 132 BPM clímax sostenido.
    let bpm = 72.0 + ritmo_medio * 60.0;
    (
        ParametrosMusica {
            semilla,
            bpm,
            ..ParametrosMusica::default()
        },
        rasgos.iter().map(|r| r.a_escena_musical()).collect(),
    )
}

/// Sonido → montaje: instantes de corte sugeridos en los beats fuertes,
/// en muestras del reloj racional, para que el sonido dirija el montaje.
pub fn cortes_desde_beats(beats_muestras: &[u64], cada_n_beats: usize) -> Vec<u64> {
    let n = cada_n_beats.max(1);
    beats_muestras.iter().step_by(n).copied().collect()
}

/// Sonido → animación/VFX: envolvente de energía por ventana para dirigir
/// parámetros (brillo, escala, partículas) sincronizados al audio.
pub fn envolvente_energia(audio: &[f32], ventana_muestras: usize) -> Vec<f32> {
    if ventana_muestras == 0 {
        return Vec::new();
    }
    audio
        .chunks(ventana_muestras)
        .map(|c| crate::rms(c))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialogo_baja_la_musica() {
        let sin = RasgosEscena {
            duracion_s: 5.0,
            movimiento: 0.8,
            intensidad_cromatica: 0.6,
            ritmo_narrativo: 0.7,
            hay_dialogo: false,
        };
        let con = RasgosEscena {
            hay_dialogo: true,
            ..sin
        };
        assert!(con.intensidad_musical() < sin.intensidad_musical());
    }

    #[test]
    fn tempo_desde_ritmo_narrativo() {
        let tranquilo = vec![RasgosEscena {
            duracion_s: 5.0,
            movimiento: 0.1,
            intensidad_cromatica: 0.2,
            ritmo_narrativo: 0.0,
            hay_dialogo: false,
        }];
        let intenso = vec![RasgosEscena {
            ritmo_narrativo: 1.0,
            ..tranquilo[0]
        }];
        assert!(
            parametros_desde_video(&intenso, 1).0.bpm > parametros_desde_video(&tranquilo, 1).0.bpm
        );
    }

    #[test]
    fn sonido_dirige_montaje_y_vfx() {
        let beats: Vec<u64> = (0..16).map(|i| i * 24_000).collect();
        assert_eq!(
            cortes_desde_beats(&beats, 4),
            vec![0, 96_000, 192_000, 288_000]
        );
        let audio = vec![0.5f32; 4_800];
        let env = envolvente_energia(&audio, 480);
        assert_eq!(env.len(), 10);
        assert!(env.iter().all(|v| (*v - 0.5).abs() < 1e-6));
    }
}
