//! Regla única de normalización de loudness de EdiT.
//!
//! Una sola ganancia lineal para todo el material: el menor de (delta de
//! loudness hacia el objetivo, margen de true-peak hasta el techo). Nada se
//! limita ni se remodela; cuando el techo manda, el déficit se declara en
//! `limited_by_true_peak` y en `predicted_lufs` en vez de esconderse.
//!
//! Vivía en `douno-studio::audio_loudness`; se extrae a core para que los
//! presets de entrega (`douno-corrientes`) y el medidor apliquen exactamente
//! la misma regla sin depender del runtime de estudio. Sin IA: aritmética
//! determinista sobre mediciones BS.1770 ya hechas por quien llama.

use serde::{Deserialize, Serialize};

/// Plan de normalización lineal predicho antes de aplicar ganancia alguna.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NormalizationPlan {
    pub gain_db: f64,
    pub predicted_lufs: f64,
    pub predicted_true_peak_dbtp: f64,
    pub limited_by_true_peak: bool,
}

/// Ganancia según la regla única. `None` si algún valor no es finito o si
/// objetivo/techo salen del rango declarado (-70..=0 LUFS, -24..=0 dBTP):
/// abstención explícita, nunca una ganancia inventada.
pub fn normalization_gain(
    integrated_lufs: f64,
    true_peak_dbtp: f64,
    target_lufs: f64,
    ceiling_dbtp: f64,
) -> Option<NormalizationPlan> {
    if ![integrated_lufs, true_peak_dbtp, target_lufs, ceiling_dbtp]
        .iter()
        .all(|v| v.is_finite())
        || !(-70.0..=0.).contains(&target_lufs)
        || !(-24.0..=0.).contains(&ceiling_dbtp)
    {
        return None;
    }
    let by_loudness = target_lufs - integrated_lufs;
    let by_peak = ceiling_dbtp - true_peak_dbtp;
    let gain_db = by_loudness.min(by_peak);
    Some(NormalizationPlan {
        gain_db,
        predicted_lufs: integrated_lufs + gain_db,
        predicted_true_peak_dbtp: true_peak_dbtp + gain_db,
        limited_by_true_peak: by_peak < by_loudness,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loudness_manda_cuando_hay_margen() {
        let p = normalization_gain(-23.0, -12.0, -14.0, -1.0).unwrap();
        assert_eq!(p.gain_db, 9.0);
        assert_eq!(p.predicted_lufs, -14.0);
        assert_eq!(p.predicted_true_peak_dbtp, -3.0);
        assert!(!p.limited_by_true_peak);
    }

    #[test]
    fn techo_manda_y_declara_deficit() {
        // Subir 9 dB pondría el true-peak en +5: el techo recorta a +4.
        let p = normalization_gain(-23.0, -5.0, -14.0, -1.0).unwrap();
        assert_eq!(p.gain_db, 4.0);
        assert_eq!(p.predicted_lufs, -19.0);
        assert_eq!(p.predicted_true_peak_dbtp, -1.0);
        assert!(p.limited_by_true_peak);
    }

    #[test]
    fn bajar_tambien_es_lineal() {
        let p = normalization_gain(-9.0, -0.5, -16.0, -1.5).unwrap();
        assert_eq!(p.gain_db, -7.0);
        assert_eq!(p.predicted_lufs, -16.0);
        assert!(!p.limited_by_true_peak);
    }

    #[test]
    fn abstencion_fuera_de_rango() {
        assert!(normalization_gain(f64::NAN, -3.0, -14.0, -1.0).is_none());
        assert!(normalization_gain(-20.0, f64::INFINITY, -14.0, -1.0).is_none());
        assert!(normalization_gain(-20.0, -3.0, 1.0, -1.0).is_none());
        assert!(normalization_gain(-20.0, -3.0, -14.0, -30.0).is_none());
    }
}
