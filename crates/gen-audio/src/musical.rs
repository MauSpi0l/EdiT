//! Motor de generación musical: bandas sonoras originales, música
//! ambiental y composiciones adaptadas al montaje.
//!
//! Composición algorítmica con teoría musical (escalas, progresiones,
//! conducción de voces simple) y optimización probabilística sembrada.
//! La estructura se reorganiza según la duración de cada escena: al
//! alargar o acortar una escena se añaden o retiran compases completos con
//! transiciones armónicas válidas, no se acelera ni ralentiza el audio.
//! El resultado son pistas editables (notas, envolventes) y exportable a
//! MIDI estándar.

use crate::{Nota, Pista, Rng, SR};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Modo {
    Mayor,
    MenorNatural,
    Dorico,
    Mixolidio,
}

impl Modo {
    pub fn intervalos(&self) -> [i32; 7] {
        match self {
            Modo::Mayor => [0, 2, 4, 5, 7, 9, 11],
            Modo::MenorNatural => [0, 2, 3, 5, 7, 8, 10],
            Modo::Dorico => [0, 2, 3, 5, 7, 9, 10],
            Modo::Mixolidio => [0, 2, 4, 5, 7, 9, 10],
        }
    }
}

/// Escena del montaje a la que la música debe adaptarse.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Escena {
    pub duracion_s: f32,
    /// Intensidad narrativa 0..1 (del análisis de movimiento/color/cortes).
    pub intensidad: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParametrosMusica {
    pub semilla: u64,
    pub bpm: f32,
    /// Nota raíz MIDI de la tonalidad (60 = do central).
    pub raiz_midi: u8,
    pub modo: Modo,
    pub compas_pulsos: u32,
}

impl Default for ParametrosMusica {
    fn default() -> Self {
        Self {
            semilla: 1,
            bpm: 96.0,
            raiz_midi: 57,
            modo: Modo::MenorNatural,
            compas_pulsos: 4,
        }
    }
}

/// Sección musical alineada a una escena: compases completos que cubren la
/// escena sin estirar el tiempo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seccion {
    pub escena: usize,
    pub inicio: u64,
    pub compases: u32,
    /// Grados (0..6) de la progresión por compás.
    pub progresion: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Composicion {
    pub parametros: ParametrosMusica,
    pub secciones: Vec<Seccion>,
    pub pistas: Vec<Pista>,
    pub duracion_muestras: u64,
}

fn grado_a_midi(raiz: u8, modo: Modo, grado: i32, octava: i32) -> u8 {
    let intervalos = modo.intervalos();
    let g = grado.rem_euclid(7) as usize;
    let octavas_extra = grado.div_euclid(7);
    (raiz as i32 + intervalos[g] + 12 * (octava + octavas_extra)).clamp(0, 127) as u8
}

/// Progresiones por intensidad: reposo, avance y clímax. Grados diatónicos.
fn progresion_para(intensidad: f32, compases: u32, rng: &mut Rng) -> Vec<u8> {
    let plantillas: &[&[u8]] = if intensidad < 0.35 {
        &[&[0, 5, 3, 4], &[0, 3, 0, 4]]
    } else if intensidad < 0.7 {
        &[&[0, 4, 5, 3], &[5, 3, 0, 4]]
    } else {
        &[&[0, 6, 5, 4], &[0, 4, 6, 5]]
    };
    let base = plantillas[rng.bajo(plantillas.len())];
    (0..compases)
        .map(|i| base[i as usize % base.len()])
        .collect()
}

/// Compone adaptándose a las escenas. Determinista por semilla y
/// parámetros versionados; cambiar la duración de una escena reorganiza
/// compases y progresión conservando tonalidad, tempo y motivo melódico.
pub fn componer(escenas: &[Escena], p: &ParametrosMusica) -> Composicion {
    let bpm = p.bpm.clamp(30.0, 240.0);
    let muestras_pulso = (SR as f32 * 60.0 / bpm) as u64;
    let pulsos = p.compas_pulsos.max(1) as u64;
    let muestras_compas = muestras_pulso * pulsos;
    let mut rng = Rng::new(p.semilla);
    // Motivo melódico semilla: grados relativos reutilizados entre escenas
    // para identidad temática aunque la estructura cambie.
    let motivo: Vec<i32> = (0..8).map(|_| rng.bajo(7) as i32).collect();

    let mut secciones = Vec::new();
    let mut armonia = Pista::new("Armonía");
    let mut bajo = Pista::new("Bajo");
    let mut melodia = Pista::new("Melodía");
    let mut pulso = Pista::new("Pulso");
    let mut cursor: u64 = 0;

    for (i, escena) in escenas.iter().enumerate() {
        let dur = if escena.duracion_s.is_finite() {
            escena.duracion_s.max(0.1)
        } else {
            0.1
        };
        let compases = ((dur * SR as f32) / muestras_compas as f32)
            .round()
            .max(1.0) as u32;
        let intensidad = escena.intensidad.clamp(0.0, 1.0);
        let progresion = progresion_para(intensidad, compases, &mut rng);
        secciones.push(Seccion {
            escena: i,
            inicio: cursor,
            compases,
            progresion: progresion.clone(),
        });

        for (c, grado) in progresion.iter().enumerate() {
            let inicio_compas = cursor + c as u64 * muestras_compas;
            // Armonía: tríada diatónica sostenida por compás.
            for salto in [0i32, 2, 4] {
                armonia.notas.push(Nota {
                    inicio: inicio_compas,
                    duracion: muestras_compas,
                    midi: grado_a_midi(p.raiz_midi, p.modo, *grado as i32 + salto, 0),
                    velocidad: 0.35 + 0.3 * intensidad,
                });
            }
            // Bajo: raíz en pulsos fuertes, quinta de paso si hay intensidad.
            bajo.notas.push(Nota {
                inicio: inicio_compas,
                duracion: muestras_pulso * 2,
                midi: grado_a_midi(p.raiz_midi, p.modo, *grado as i32, -1),
                velocidad: 0.8,
            });
            if intensidad > 0.45 && pulsos >= 4 {
                bajo.notas.push(Nota {
                    inicio: inicio_compas + muestras_pulso * 2,
                    duracion: muestras_pulso,
                    midi: grado_a_midi(p.raiz_midi, p.modo, *grado as i32 + 4, -1),
                    velocidad: 0.6,
                });
            }
            // Melodía: motivo temático transpuesto al grado del compás,
            // densidad según intensidad (optimización probabilística
            // sembrada: cada corchea suena con p = 0,35 + 0,6·intensidad).
            let corcheas = pulsos * 2;
            for k in 0..corcheas {
                if rng.f32() < 0.35 + 0.6 * intensidad {
                    let grado_nota =
                        *grado as i32 + motivo[(c as u64 * corcheas + k) as usize % motivo.len()];
                    melodia.notas.push(Nota {
                        inicio: inicio_compas + k * muestras_pulso / 2,
                        duracion: muestras_pulso / 2,
                        midi: grado_a_midi(p.raiz_midi, p.modo, grado_nota, 1),
                        velocidad: 0.55 + 0.4 * intensidad,
                    });
                }
            }
            // Pulso: percusión tonal grave en cada pulso si hay energía.
            if intensidad > 0.25 {
                for k in 0..pulsos {
                    pulso.notas.push(Nota {
                        inicio: inicio_compas + k * muestras_pulso,
                        duracion: muestras_pulso / 4,
                        midi: grado_a_midi(p.raiz_midi, p.modo, *grado as i32, -2),
                        velocidad: if k == 0 { 0.9 } else { 0.5 },
                    });
                }
            }
        }
        cursor += compases as u64 * muestras_compas;
    }

    Composicion {
        parametros: *p,
        secciones,
        pistas: vec![armonia, bajo, melodia, pulso],
        duracion_muestras: cursor,
    }
}

/// Exporta las pistas a MIDI estándar (formato 1, 480 ticks por negra).
/// Secuenciación MIDI real: la composición sigue editable fuera de EdiT.
pub fn exportar_midi(comp: &Composicion) -> Vec<u8> {
    const TPQ: u32 = 480;
    let bpm = comp.parametros.bpm.clamp(30.0, 240.0);
    let muestras_por_tick = SR as f64 * 60.0 / bpm as f64 / TPQ as f64;
    let a_tick = |muestra: u64| (muestra as f64 / muestras_por_tick).round() as u32;

    fn vlq(mut v: u32, out: &mut Vec<u8>) {
        let mut pila = vec![(v & 0x7F) as u8];
        v >>= 7;
        while v > 0 {
            pila.push(((v & 0x7F) | 0x80) as u8);
            v >>= 7;
        }
        out.extend(pila.iter().rev());
    }

    let mut salida = Vec::new();
    salida.extend_from_slice(b"MThd");
    salida.extend_from_slice(&6u32.to_be_bytes());
    salida.extend_from_slice(&1u16.to_be_bytes()); // formato 1
    salida.extend_from_slice(&((comp.pistas.len() + 1) as u16).to_be_bytes());
    salida.extend_from_slice(&(TPQ as u16).to_be_bytes());

    // Pista de tempo.
    let mut tempo = Vec::new();
    let us_por_negra = (60_000_000.0 / bpm) as u32;
    tempo.extend_from_slice(&[0x00, 0xFF, 0x51, 0x03]);
    tempo.extend_from_slice(&us_por_negra.to_be_bytes()[1..]);
    tempo.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);
    salida.extend_from_slice(b"MTrk");
    salida.extend_from_slice(&(tempo.len() as u32).to_be_bytes());
    salida.extend_from_slice(&tempo);

    for (canal, pista) in comp.pistas.iter().enumerate() {
        let canal = (canal % 16) as u8;
        // Eventos (tick, es_on, midi, velocidad); off antes que on en empate.
        let mut eventos: Vec<(u32, bool, u8, u8)> = Vec::new();
        for nota in &pista.notas {
            eventos.push((
                a_tick(nota.inicio),
                true,
                nota.midi,
                (nota.velocidad.clamp(0.0, 1.0) * 127.0) as u8,
            ));
            eventos.push((a_tick(nota.inicio + nota.duracion), false, nota.midi, 0));
        }
        eventos.sort_by_key(|e| (e.0, e.1));
        let mut datos = Vec::new();
        let mut ultimo = 0u32;
        for (tick, on, midi, vel) in eventos {
            vlq(tick.saturating_sub(ultimo), &mut datos);
            ultimo = tick;
            datos.push(if on { 0x90 | canal } else { 0x80 | canal });
            datos.push(midi);
            datos.push(vel);
        }
        datos.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);
        salida.extend_from_slice(b"MTrk");
        salida.extend_from_slice(&(datos.len() as u32).to_be_bytes());
        salida.extend_from_slice(&datos);
    }
    salida
}

#[cfg(test)]
mod tests {
    use super::*;

    fn escenas() -> Vec<Escena> {
        vec![
            Escena {
                duracion_s: 8.0,
                intensidad: 0.2,
            },
            Escena {
                duracion_s: 12.0,
                intensidad: 0.9,
            },
            Escena {
                duracion_s: 6.0,
                intensidad: 0.4,
            },
        ]
    }

    #[test]
    fn compone_pistas_editables_deterministas() {
        let p = ParametrosMusica::default();
        let a = componer(&escenas(), &p);
        let b = componer(&escenas(), &p);
        assert_eq!(a, b);
        assert_eq!(a.pistas.len(), 4);
        assert!(a.pistas.iter().all(|t| !t.notas.is_empty()));
        // Cobertura total cercana a la suma de escenas (compases completos).
        let total_s = a.duracion_muestras as f32 / SR as f32;
        assert!((total_s - 26.0).abs() < 2.6, "duración {total_s}");
    }

    #[test]
    fn cambiar_duracion_reorganiza_sin_estirar() {
        let p = ParametrosMusica::default();
        let corta = componer(
            &[Escena {
                duracion_s: 5.0,
                intensidad: 0.5,
            }],
            &p,
        );
        let larga = componer(
            &[Escena {
                duracion_s: 10.0,
                intensidad: 0.5,
            }],
            &p,
        );
        assert!(larga.secciones[0].compases > corta.secciones[0].compases);
        // Mismo tempo: la duración por compás no cambia.
        let mc = corta.duracion_muestras / corta.secciones[0].compases as u64;
        let ml = larga.duracion_muestras / larga.secciones[0].compases as u64;
        assert_eq!(mc, ml);
    }

    #[test]
    fn notas_dentro_de_la_escala() {
        let p = ParametrosMusica::default();
        let comp = componer(&escenas(), &p);
        let intervalos = p.modo.intervalos();
        for pista in &comp.pistas {
            for nota in &pista.notas {
                let clase = (nota.midi as i32 - p.raiz_midi as i32).rem_euclid(12);
                assert!(
                    intervalos.contains(&clase),
                    "nota {} fuera de escala",
                    nota.midi
                );
            }
        }
    }

    #[test]
    fn midi_valido() {
        let comp = componer(&escenas(), &ParametrosMusica::default());
        let midi = exportar_midi(&comp);
        assert_eq!(&midi[0..4], b"MThd");
        assert!(midi.windows(4).filter(|w| *w == b"MTrk").count() == 5);
    }
}
