//! Subtítulos: frases temporizadas a cues legibles.
//!
//! El texto nunca se reescribe: solo se parte por palabras y se temporiza
//! respetando CPS, duración mínima/máxima y ancho del destino. Lo que no
//! cabe se declara excepción ordenada por impacto. El tipo de salida se
//! convierte a `studio_tools::Cue` para `captions::sidecar` existente.

use serde::{Deserialize, Serialize};

use crate::{Capa, CorrienteId, Excepcion};

/// Palabra con su tiempo (de la alineación local existente).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Palabra {
    pub texto: String,
    pub inicio: u64,
    pub fin: u64,
}

/// Frase de diálogo con palabras temporizadas (muestras a 48 kHz).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Frase {
    pub palabras: Vec<Palabra>,
}

/// Reglas de legibilidad; el ancho lo fija el destino (Entrega compone).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReglasCue {
    pub max_caracteres_linea: usize,
    pub max_lineas: usize,
    pub max_cps: f64,
    pub duracion_min: u64,
    pub duracion_max: u64,
}

impl Default for ReglasCue {
    fn default() -> Self {
        Self {
            max_caracteres_linea: 42,
            max_lineas: 2,
            max_cps: 20.0,
            duracion_min: 48_000,     // 1 s
            duracion_max: 48_000 * 7, // 7 s
        }
    }
}

/// Cue propuesto, listo para convertir al formato de entrega.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CuePropuesto {
    pub inicio: u64,
    pub fin: u64,
    pub lineas: Vec<String>,
    pub cps: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InversaSubtitulos {
    pub cues_previos: usize,
}

fn partir_lineas(texto: &str, ancho: usize, max_lineas: usize) -> Vec<String> {
    let mut lineas = Vec::new();
    let mut actual = String::new();
    for palabra in texto.split_whitespace() {
        if !actual.is_empty() && actual.chars().count() + 1 + palabra.chars().count() > ancho {
            lineas.push(std::mem::take(&mut actual));
            if lineas.len() == max_lineas {
                // Lo que sobra se pega a la última línea y el CPS/ancho lo
                // declarará la excepción: nunca se pierde texto.
                actual = lineas.pop().unwrap();
                actual.push(' ');
                actual.push_str(palabra);
                continue;
            }
        }
        if !actual.is_empty() {
            actual.push(' ');
        }
        actual.push_str(palabra);
    }
    if !actual.is_empty() {
        lineas.push(actual);
    }
    lineas
}

/// Temporiza las frases en cues. Una frase larga se parte por palabras en
/// varios cues que heredan los tiempos reales de sus palabras.
pub fn proponer(
    frases: &[Frase],
    reglas: &ReglasCue,
    cues_previos: usize,
) -> (Capa<Vec<CuePropuesto>, InversaSubtitulos>, Vec<Excepcion>) {
    let capacidad = reglas.max_caracteres_linea * reglas.max_lineas;
    let mut cues = Vec::new();
    let mut excepciones = Vec::new();
    for frase in frases {
        if frase.palabras.is_empty() {
            continue;
        }
        // Agrupa palabras hasta llenar la capacidad del cue.
        let mut grupo: Vec<&Palabra> = Vec::new();
        let mut caracteres = 0usize;
        let cerrar = |grupo: &mut Vec<&Palabra>,
                      cues: &mut Vec<CuePropuesto>,
                      excepciones: &mut Vec<Excepcion>| {
            if grupo.is_empty() {
                return;
            }
            let texto = grupo
                .iter()
                .map(|p| p.texto.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            let inicio = grupo.first().unwrap().inicio;
            let fin_natural = grupo.last().unwrap().fin;
            // Duración: al menos el mínimo legible y lo que pida el CPS.
            let por_cps = (texto.chars().count() as f64 / reglas.max_cps * 48_000.0).ceil() as u64;
            let fin = fin_natural
                .max(inicio + reglas.duracion_min)
                .max(inicio + por_cps)
                .min(inicio + reglas.duracion_max);
            let segundos = (fin - inicio) as f64 / 48_000.0;
            let cps = texto.chars().count() as f64 / segundos.max(0.001);
            let lineas = partir_lineas(&texto, reglas.max_caracteres_linea, reglas.max_lineas);
            if cps > reglas.max_cps + 1e-9
                || lineas
                    .iter()
                    .any(|l| l.chars().count() > reglas.max_caracteres_linea)
            {
                excepciones.push(Excepcion {
                    corriente: CorrienteId::Subtitulos,
                    impacto: 4.0 + (cps - reglas.max_cps).max(0.0),
                    descripcion: format!(
                        "cue en la muestra {inicio} a {cps:.1} CPS (máximo {:.0}): «{}»",
                        reglas.max_cps,
                        texto.chars().take(40).collect::<String>()
                    ),
                });
            }
            cues.push(CuePropuesto {
                inicio,
                fin,
                lineas,
                cps,
            });
            grupo.clear();
        };
        for palabra in &frase.palabras {
            let suma = palabra.texto.chars().count() + usize::from(!grupo.is_empty());
            if !grupo.is_empty() && caracteres + suma > capacidad {
                cerrar(&mut grupo, &mut cues, &mut excepciones);
                caracteres = 0;
            }
            caracteres += palabra.texto.chars().count() + usize::from(!grupo.is_empty());
            grupo.push(palabra);
        }
        cerrar(&mut grupo, &mut cues, &mut excepciones);
    }
    // Sin solapes: cada cue termina antes de que empiece el siguiente.
    for i in 0..cues.len().saturating_sub(1) {
        if cues[i].fin > cues[i + 1].inicio {
            cues[i].fin = cues[i + 1].inicio;
            let segundos = (cues[i].fin - cues[i].inicio) as f64 / 48_000.0;
            let texto: usize = cues[i].lineas.iter().map(|l| l.chars().count()).sum();
            cues[i].cps = texto as f64 / segundos.max(0.001);
        }
    }
    let cps_max = cues.iter().map(|c| c.cps).fold(0.0, f64::max);
    (
        Capa {
            corriente: CorrienteId::Subtitulos,
            explicacion: format!(
                "{} cues, CPS máximo {cps_max:.1} (límite {:.0}), ancho {}×{}",
                cues.len(),
                reglas.max_cps,
                reglas.max_caracteres_linea,
                reglas.max_lineas
            ),
            metrica: cps_max,
            datos: cues,
            inversa: InversaSubtitulos { cues_previos },
        },
        excepciones,
    )
}

/// SRT determinista desde los cues (la entrega puede usar `captions::sidecar`
/// para VTT/TTML; este formato basta para revisar la propuesta).
pub fn a_srt(cues: &[CuePropuesto]) -> String {
    fn marca(muestra: u64) -> String {
        let ms = muestra * 1000 / 48_000;
        format!(
            "{:02}:{:02}:{:02},{:03}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1000 % 60,
            ms % 1000
        )
    }
    let mut out = String::new();
    for (i, cue) in cues.iter().enumerate() {
        out += &format!(
            "{}\n{} --> {}\n{}\n\n",
            i + 1,
            marca(cue.inicio),
            marca(cue.fin),
            cue.lineas.join("\n")
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frase(texto: &str, inicio: u64, por_palabra: u64) -> Frase {
        Frase {
            palabras: texto
                .split_whitespace()
                .enumerate()
                .map(|(i, p)| Palabra {
                    texto: p.into(),
                    inicio: inicio + i as u64 * por_palabra,
                    fin: inicio + (i as u64 + 1) * por_palabra,
                })
                .collect(),
        }
    }

    #[test]
    fn cues_legibles_y_texto_intacto() {
        let frases = vec![
            frase("el montaje que respira protege la frase", 0, 12_000),
            frase(
                "y la geodésica encuentra el camino de menor coste editorial siempre",
                96_000,
                12_000,
            ),
        ];
        let (capa, exc) = proponer(&frases, &ReglasCue::default(), 0);
        assert!(exc.is_empty(), "{exc:?}");
        assert!(capa.datos.iter().all(|c| c.cps <= 20.0));
        assert!(capa.datos.windows(2).all(|w| w[0].fin <= w[1].inicio));
        let texto: String = capa
            .datos
            .iter()
            .flat_map(|c| &c.lineas)
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(texto.contains("geodésica"));
        assert!(a_srt(&capa.datos).contains("00:00:00,000 -->"));
    }

    #[test]
    fn frase_imposible_se_declara() {
        // Una palabra más ancha que la línea: no cabe y se declara.
        let frases = vec![frase(&"x".repeat(100), 0, 48_000)];
        let (_, exc) = proponer(&frases, &ReglasCue::default(), 0);
        assert!(!exc.is_empty());
    }
}
