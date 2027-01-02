//! Montaje que Respira: ritmo, pausas y energía de la referencia.
//!
//! De la referencia se extrae solo estructura (duraciones de plano, pausas
//! protegidas, energía), nunca contenido (doctrina: estilo por referencia).
//! El ritmo objetivo acota a la Geodésica: es la primera composición.

use serde::{Deserialize, Serialize};

use crate::{Capa, CorrienteId};

/// Estructura rítmica de una referencia analizada. Muestras a 48 kHz.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReferenciaRitmo {
    pub duraciones_plano: Vec<u64>,
    /// Pausas expresivas/de diálogo que el montaje debe proteger.
    pub pausas: Vec<u64>,
    /// Energía por plano, 0..=1 (de `Energy` de douno-core).
    pub energia: Vec<f64>,
}

/// Ritmo objetivo tipado: salida de Respira, entrada de Geodésica.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RitmoObjetivo {
    pub duracion_mediana: u64,
    pub duracion_min: u64,
    pub duracion_max: u64,
    /// Pausa mínima que ningún corte automático debe comerse.
    pub pausa_minima: u64,
    pub energia_media: f64,
    pub planos_referencia: usize,
}

/// Inversa de la capa: el ritmo que había antes (o ninguno).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InversaRitmo {
    pub ritmo_previo: Option<RitmoObjetivo>,
}

fn cuantil(ordenados: &[u64], q: f64) -> u64 {
    if ordenados.is_empty() {
        return 0;
    }
    let idx = ((ordenados.len() - 1) as f64 * q).round() as usize;
    ordenados[idx]
}

/// Deriva el ritmo objetivo de la referencia con cuantiles robustos:
/// mediana como centro, p10/p90 como límites de plano (con suelo/techo
/// absolutos para que una referencia extrema no produzca planos imposibles).
pub fn derivar(
    referencia: &ReferenciaRitmo,
    ritmo_previo: Option<RitmoObjetivo>,
) -> Option<Capa<RitmoObjetivo, InversaRitmo>> {
    if referencia.duraciones_plano.is_empty() {
        return None;
    }
    let mut d = referencia.duraciones_plano.clone();
    d.sort_unstable();
    let mediana = cuantil(&d, 0.5).max(1);
    // Límites: cuantiles de la referencia, acotados a [0.25×, 4×] la mediana
    // y a [0.2 s, 30 s] absolutos.
    let min = cuantil(&d, 0.1)
        .clamp(mediana / 4, mediana)
        .clamp(9_600, 1_440_000);
    let max = cuantil(&d, 0.9)
        .clamp(mediana, mediana.saturating_mul(4))
        .clamp(min, 1_440_000);
    let mut pausas = referencia.pausas.clone();
    pausas.sort_unstable();
    let pausa_minima = if pausas.is_empty() {
        0
    } else {
        cuantil(&pausas, 0.25)
    };
    let energia_media = if referencia.energia.is_empty() {
        0.0
    } else {
        referencia.energia.iter().sum::<f64>() / referencia.energia.len() as f64
    };
    let ritmo = RitmoObjetivo {
        duracion_mediana: mediana,
        duracion_min: min,
        duracion_max: max,
        pausa_minima,
        energia_media,
        planos_referencia: d.len(),
    };
    Some(Capa {
        corriente: CorrienteId::Respira,
        explicacion: format!(
            "ritmo de {} planos: mediana {:.2} s, planos entre {:.2} y {:.2} s, pausa protegida ≥ {:.2} s",
            ritmo.planos_referencia,
            mediana as f64 / 48_000.0,
            min as f64 / 48_000.0,
            max as f64 / 48_000.0,
            pausa_minima as f64 / 48_000.0
        ),
        // Métrica: dispersión del ritmo de referencia (log-ratio p90/p10);
        // cuanto menor, más regular es el montaje que respira.
        metrica: (cuantil(&d, 0.9) as f64 / cuantil(&d, 0.1).max(1) as f64).ln(),
        datos: ritmo,
        inversa: InversaRitmo { ritmo_previo },
    })
}

/// Desviación de ritmo de un plan frente al objetivo: media de
/// |ln(duración/mediana)|. Es la métrica que Respira declara.
pub fn desviacion(duraciones: &[u64], ritmo: &RitmoObjetivo) -> f64 {
    if duraciones.is_empty() {
        return f64::INFINITY;
    }
    duraciones
        .iter()
        .map(|d| {
            (*d as f64 / ritmo.duracion_mediana.max(1) as f64)
                .ln()
                .abs()
        })
        .sum::<f64>()
        / duraciones.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuantiles_y_pausa_protegida() {
        let r = ReferenciaRitmo {
            duraciones_plano: vec![24_000, 48_000, 48_000, 72_000, 96_000],
            pausas: vec![12_000, 24_000, 36_000],
            energia: vec![0.2, 0.6, 1.0],
        };
        let capa = derivar(&r, None).unwrap();
        assert_eq!(capa.datos.duracion_mediana, 48_000);
        assert!(capa.datos.duracion_min <= 48_000 && capa.datos.duracion_max >= 48_000);
        assert_eq!(capa.datos.pausa_minima, 24_000);
        assert!((capa.datos.energia_media - 0.6).abs() < 1e-9);
        assert_eq!(desviacion(&[48_000, 48_000], &capa.datos), 0.0);
        assert!(
            derivar(
                &ReferenciaRitmo {
                    duraciones_plano: vec![],
                    pausas: vec![],
                    energia: vec![]
                },
                None
            )
            .is_none()
        );
    }
}
