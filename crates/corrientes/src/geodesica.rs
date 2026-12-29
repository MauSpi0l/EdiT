//! Corriente Geodésica: camino de cortes de menor coste editorial.
//!
//! Programación dinámica exacta sobre el grafo de candidatos (doctrina
//! §5.6). Los pesos son visibles y cada corte elegido lleva su coste
//! desglosado por término; el diálogo protegido es coste infinito: el DP
//! lo rodea, nunca lo atraviesa. Desempate determinista.

use serde::{Deserialize, Serialize};

use crate::respira::RitmoObjetivo;
use crate::{Capa, CorrienteId, Excepcion};

/// Candidato a punto de corte en el material, con las señales que el
/// análisis ya produce (beats de `MusicMap`, movimiento de `ClipMap`,
/// voz protegida). Todas las distancias en muestras a 48 kHz.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Candidato {
    pub muestra: u64,
    /// Distancia al beat más cercano (0 = sobre el beat).
    pub distancia_beat: u64,
    /// Discontinuidad de audio si se corta aquí, 0..=1 (click/ambiente).
    pub discontinuidad_audio: f64,
    /// Salto de movimiento/encuadre si se corta aquí, 0..=1.
    pub salto_movimiento: f64,
    /// Repetición de toma: 0 = toma nueva, 1 = misma toma que el plano previo.
    pub repeticion: f64,
    /// Confianza del análisis en este candidato, 0..=1.
    pub confianza: f64,
    /// true si cortar aquí atraviesa diálogo protegido: coste infinito.
    pub dialogo_protegido: bool,
}

/// Pesos visibles del coste editorial (doctrina §5.6). La persona puede
/// verlos y calibrarlos; el sistema no «aprende» en secreto.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Pesos {
    pub beat: f64,
    pub audio: f64,
    pub movimiento: f64,
    pub repeticion: f64,
    /// Penalización por desviarse de la duración de plano del ritmo objetivo.
    pub ritmo: f64,
    /// Coste fijo por corte: evita cortar por cortar.
    pub por_corte: f64,
}

impl Default for Pesos {
    fn default() -> Self {
        Self {
            beat: 1.0,
            audio: 2.0,
            movimiento: 0.5,
            repeticion: 1.5,
            ritmo: 1.0,
            por_corte: 0.25,
        }
    }
}

/// Desglose del coste de un corte elegido: la explicación es el desglose.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Desglose {
    pub beat: f64,
    pub audio: f64,
    pub movimiento: f64,
    pub repeticion: f64,
    pub ritmo: f64,
    pub por_corte: f64,
}

impl Desglose {
    pub fn total(&self) -> f64 {
        self.beat + self.audio + self.movimiento + self.repeticion + self.ritmo + self.por_corte
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CorteElegido {
    pub muestra: u64,
    pub desglose: Desglose,
    pub confianza: f64,
}

/// Plan de cortes: salida tipada de la Geodésica.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanCortes {
    pub inicio: u64,
    pub fin: u64,
    pub cortes: Vec<CorteElegido>,
    pub coste_total: f64,
    /// Transiciones DP evaluadas: evidencia de complejidad medida.
    pub transiciones: u64,
}

impl PlanCortes {
    /// Duraciones de plano resultantes, en muestras.
    pub fn duraciones(&self) -> Vec<u64> {
        let mut puntos = vec![self.inicio];
        puntos.extend(self.cortes.iter().map(|c| c.muestra));
        puntos.push(self.fin);
        puntos.windows(2).map(|w| w[1] - w[0]).collect()
    }
}

/// Inversa de la capa: los cortes que había antes de aplicar el plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InversaCortes {
    pub cortes_previos: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorGeodesica {
    SinCandidatos,
    /// Ningún camino respeta duración mínima/máxima y diálogo protegido.
    SinCamino,
    PesosInvalidos,
}

impl std::fmt::Display for ErrorGeodesica {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SinCandidatos => write!(f, "sin candidatos de corte"),
            Self::SinCamino => write!(f, "ningún camino de cortes respeta las restricciones"),
            Self::PesosInvalidos => write!(f, "pesos de coste inválidos"),
        }
    }
}
impl std::error::Error for ErrorGeodesica {}

fn coste_corte(c: &Candidato, duracion_plano: u64, ritmo: &RitmoObjetivo, p: &Pesos) -> Desglose {
    // Distancia al beat normalizada por la duración objetivo de plano.
    let beat = p.beat * (c.distancia_beat as f64 / ritmo.duracion_mediana.max(1) as f64);
    let ratio = (duracion_plano as f64 / ritmo.duracion_mediana.max(1) as f64)
        .ln()
        .abs();
    Desglose {
        beat,
        audio: p.audio * c.discontinuidad_audio.clamp(0.0, 1.0),
        movimiento: p.movimiento * c.salto_movimiento.clamp(0.0, 1.0),
        repeticion: p.repeticion * c.repeticion.clamp(0.0, 1.0),
        ritmo: p.ritmo * ratio,
        por_corte: p.por_corte,
    }
}

/// Planifica el camino óptimo de cortes entre `inicio` y `fin`.
///
/// Restricciones duras: duración de plano dentro de
/// `[ritmo.duracion_min, ritmo.duracion_max]` y ningún corte sobre diálogo
/// protegido. El coste de un corte se cobra al cerrar el plano que lo
/// precede, así el término de ritmo conoce la duración real del plano.
pub fn planificar(
    candidatos: &[Candidato],
    inicio: u64,
    fin: u64,
    ritmo: &RitmoObjetivo,
    pesos: &Pesos,
    cortes_previos: Vec<u64>,
) -> Result<(Capa<PlanCortes, InversaCortes>, Vec<Excepcion>), ErrorGeodesica> {
    if candidatos.is_empty() || fin <= inicio {
        return Err(ErrorGeodesica::SinCandidatos);
    }
    if [
        pesos.beat,
        pesos.audio,
        pesos.movimiento,
        pesos.repeticion,
        pesos.ritmo,
        pesos.por_corte,
    ]
    .iter()
    .any(|w| !w.is_finite() || *w < 0.0)
    {
        return Err(ErrorGeodesica::PesosInvalidos);
    }
    // Nodos: inicio, candidatos interiores ordenados y únicos, fin.
    let mut nodos: Vec<Option<Candidato>> = vec![None];
    let mut interiores: Vec<Candidato> = candidatos
        .iter()
        .copied()
        .filter(|c| c.muestra > inicio && c.muestra < fin)
        .collect();
    interiores.sort_by_key(|c| c.muestra);
    interiores.dedup_by_key(|c| c.muestra);
    nodos.extend(interiores.into_iter().map(Some));
    nodos.push(None);
    let pos: Vec<u64> = nodos
        .iter()
        .enumerate()
        .map(|(i, n)| match n {
            Some(c) => c.muestra,
            None if i == 0 => inicio,
            None => fin,
        })
        .collect();
    let n = nodos.len();
    // DP hacia adelante con ventana: desde cada nodo solo se salta a planos
    // de duración ≤ max, así las transiciones crecen ~lineales con n.
    let mut mejor = vec![f64::INFINITY; n];
    let mut padre = vec![usize::MAX; n];
    let mut desglose_en = vec![None::<Desglose>; n];
    mejor[0] = 0.0;
    let mut transiciones = 0u64;
    for j in 1..n {
        // i recorre hacia atrás hasta superar la duración máxima: ventana k.
        let mut i = j;
        while i > 0 {
            i -= 1;
            let duracion = pos[j] - pos[i];
            if duracion > ritmo.duracion_max {
                break;
            }
            transiciones += 1;
            if duracion < ritmo.duracion_min || !mejor[i].is_finite() {
                continue;
            }
            // El corte en j (si es interior) no puede atravesar diálogo.
            let (coste, desglose) = match &nodos[j] {
                Some(c) if c.dialogo_protegido => continue,
                Some(c) => {
                    let d = coste_corte(c, duracion, ritmo, pesos);
                    (d.total(), Some(d))
                }
                None => {
                    // Cerrar en fin: solo penaliza desviarse del ritmo.
                    let ratio = (duracion as f64 / ritmo.duracion_mediana.max(1) as f64)
                        .ln()
                        .abs();
                    (pesos.ritmo * ratio, None)
                }
            };
            let total = mejor[i] + coste;
            // Desempate determinista: a igual coste gana el padre menor
            // (camino lexicográficamente menor al reconstruir).
            if total < mejor[j] - 1e-12 || ((total - mejor[j]).abs() <= 1e-12 && i < padre[j]) {
                mejor[j] = total;
                padre[j] = i;
                desglose_en[j] = desglose;
            }
        }
    }
    if !mejor[n - 1].is_finite() {
        return Err(ErrorGeodesica::SinCamino);
    }
    let mut cortes = Vec::new();
    let mut j = n - 1;
    while j > 0 {
        if let Some(c) = &nodos[j] {
            cortes.push(CorteElegido {
                muestra: c.muestra,
                desglose: desglose_en[j].expect("corte interior con desglose"),
                confianza: c.confianza,
            });
        }
        j = padre[j];
    }
    cortes.reverse();
    let excepciones = cortes
        .iter()
        .filter(|c| c.confianza < 0.6)
        .map(|c| Excepcion {
            corriente: CorrienteId::Geodesica,
            // Impacto: coste de equivocarse ≈ coste del corte × desconfianza.
            impacto: 10.0 * (1.0 - c.confianza) + c.desglose.total(),
            descripcion: format!(
                "corte en la muestra {} con confianza {:.2}; coste desglosado {:.3}",
                c.muestra,
                c.confianza,
                c.desglose.total()
            ),
        })
        .collect();
    let plan = PlanCortes {
        inicio,
        fin,
        cortes,
        coste_total: mejor[n - 1],
        transiciones,
    };
    let capa = Capa {
        corriente: CorrienteId::Geodesica,
        explicacion: format!(
            "{} cortes, coste editorial total {:.3} (óptimo DP exacto, {} transiciones)",
            plan.cortes.len(),
            plan.coste_total,
            plan.transiciones
        ),
        metrica: plan.coste_total,
        datos: plan,
        inversa: InversaCortes { cortes_previos },
    };
    Ok((capa, excepciones))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ritmo() -> RitmoObjetivo {
        RitmoObjetivo {
            duracion_mediana: 48_000,
            duracion_min: 24_000,
            duracion_max: 96_000,
            pausa_minima: 12_000,
            energia_media: 0.5,
            planos_referencia: 8,
        }
    }
    fn cand(muestra: u64, protegido: bool) -> Candidato {
        Candidato {
            muestra,
            distancia_beat: 0,
            discontinuidad_audio: 0.0,
            salto_movimiento: 0.0,
            repeticion: 0.0,
            confianza: 0.95,
            dialogo_protegido: protegido,
        }
    }

    #[test]
    fn optimo_exacto_y_dialogo_intocable() {
        // Candidatos cada 0.5 s durante 4 s; el de 2 s está protegido.
        let cs: Vec<_> = (1..8).map(|k| cand(k * 24_000, k == 4)).collect();
        let (capa, _) = planificar(&cs, 0, 192_000, &ritmo(), &Pesos::default(), vec![]).unwrap();
        assert!(capa.datos.cortes.iter().all(|c| c.muestra != 96_000));
        for d in capa.datos.duraciones() {
            assert!((24_000..=96_000).contains(&d));
        }
        // Con coste cero salvo ritmo/por_corte, el óptimo usa planos de 1 s
        // salvo donde el diálogo obliga a desviarse.
        assert!(capa.datos.coste_total > 0.0);
        // Determinismo: repetir da el mismo plan bit a bit.
        let (otra, _) = planificar(&cs, 0, 192_000, &ritmo(), &Pesos::default(), vec![]).unwrap();
        assert_eq!(capa.datos, otra.datos);
    }

    #[test]
    fn sin_camino_se_declara() {
        // Un único candidato protegido y hueco mayor que el plano máximo.
        let cs = vec![cand(48_000, true)];
        assert_eq!(
            planificar(&cs, 0, 480_000, &ritmo(), &Pesos::default(), vec![]).unwrap_err(),
            ErrorGeodesica::SinCamino
        );
    }

    #[test]
    fn ventana_acota_transiciones_a_escala() {
        // 10× candidatos con la misma ventana: transiciones ~10×, no 100×.
        let mk = |n: u64| -> Vec<Candidato> { (1..n).map(|k| cand(k * 12_000, false)).collect() };
        let (a, _) = planificar(
            &mk(100),
            0,
            100 * 12_000,
            &ritmo(),
            &Pesos::default(),
            vec![],
        )
        .unwrap();
        let (b, _) = planificar(
            &mk(1000),
            0,
            1000 * 12_000,
            &ritmo(),
            &Pesos::default(),
            vec![],
        )
        .unwrap();
        let ratio = b.datos.transiciones as f64 / a.datos.transiciones as f64;
        assert!(ratio < 15.0, "ratio de transiciones {ratio}");
    }
}
