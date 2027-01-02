//! Invariante Iris: la paleta de la referencia como grade transferible.
//!
//! Se transfiere estilo (paleta mediana en RGB lineal + exposición), nunca
//! contenido. Usa las primitivas existentes de `douno-color`
//! (`reference_gain`, `Grade`); el paquete de color puede sustituir esta
//! propuesta conservando el tipo de salida [`GradePropuesto`].

use douno_color::{Grade, reference_gain};
use serde::{Deserialize, Serialize};

use crate::{Capa, CorrienteId, Excepcion};

/// Paleta resumida de un material o referencia: mediana en RGB lineal.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Paleta {
    pub mediana_lineal: [f32; 3],
}

/// Grade propuesto con su LUT derivada y la distancia de paleta medida.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradePropuesto {
    pub grade: Grade,
    /// LUT 17³ en RGB lineal generada desde el grade (orden B,G,R creciente).
    pub lut: Vec<[f32; 3]>,
    pub distancia_antes: f64,
    pub distancia_despues: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InversaIris {
    pub grade_previo: Grade,
}

fn distancia(a: [f32; 3], b: [f32; 3]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (*x as f64 - y as f64).powi(2))
        .sum::<f64>()
        .sqrt()
}

/// Propone el grade que lleva la paleta del material a la de la referencia.
/// Si la paleta ya coincide, el grade es la identidad (invariante Iris).
/// Si alguna mediana es inválida (negro/saturada), se declara excepción y
/// se propone identidad: nunca se inventa color.
pub fn proponer(
    material: &Paleta,
    referencia: &Paleta,
    grade_previo: Grade,
) -> (Capa<GradePropuesto, InversaIris>, Vec<Excepcion>) {
    let antes = distancia(material.mediana_lineal, referencia.mediana_lineal);
    let mut excepciones = Vec::new();
    let grade = match reference_gain(material.mediana_lineal, referencia.mediana_lineal) {
        Some(balance) => Grade {
            balance,
            ..Grade::default()
        },
        None => {
            excepciones.push(Excepcion {
                corriente: CorrienteId::Iris,
                impacto: 5.0,
                descripcion:
                    "paleta mediana inválida (negra o saturada); grade identidad propuesto".into(),
            });
            Grade::default()
        }
    };
    let despues = distancia(
        grade.apply(material.mediana_lineal),
        referencia.mediana_lineal,
    );
    // LUT 17³ derivada del grade: la misma transformación, lista para el
    // motor de color/export sin recalcular la propuesta.
    let mut lut = Vec::with_capacity(17 * 17 * 17);
    for b in 0..17 {
        for g in 0..17 {
            for r in 0..17 {
                lut.push(grade.apply([r as f32 / 16.0, g as f32 / 16.0, b as f32 / 16.0]));
            }
        }
    }
    (
        Capa {
            corriente: CorrienteId::Iris,
            explicacion: format!(
                "balance RGB {:?} hacia la paleta de referencia; distancia {:.4} → {:.4}",
                grade.balance, antes, despues
            ),
            metrica: despues,
            datos: GradePropuesto {
                grade,
                lut,
                distancia_antes: antes,
                distancia_despues: despues,
            },
            inversa: InversaIris { grade_previo },
        },
        excepciones,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identidad_si_paleta_ya_es_la_referencia() {
        let p = Paleta {
            mediana_lineal: [0.2, 0.3, 0.4],
        };
        let (capa, exc) = proponer(&p, &p, Grade::default());
        assert!(exc.is_empty());
        assert_eq!(capa.datos.grade.balance, [1.0; 3]);
        assert!(capa.datos.distancia_despues < 1e-6);
        assert_eq!(capa.datos.lut.len(), 4913);
    }

    #[test]
    fn acerca_la_paleta_y_declara_lo_invalido() {
        let mat = Paleta {
            mediana_lineal: [0.1, 0.2, 0.2],
        };
        let ref_ = Paleta {
            mediana_lineal: [0.2, 0.2, 0.1],
        };
        let (capa, _) = proponer(&mat, &ref_, Grade::default());
        assert!(capa.datos.distancia_despues < capa.datos.distancia_antes);
        let negra = Paleta {
            mediana_lineal: [0.0; 3],
        };
        let (capa, exc) = proponer(&negra, &ref_, Grade::default());
        assert_eq!(exc.len(), 1);
        assert_eq!(capa.datos.grade, Grade::default());
    }
}
