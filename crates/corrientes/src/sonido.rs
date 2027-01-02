//! Sonido: limpieza paramétrica y loudness hacia el objetivo de entrega.
//!
//! La medición BS.1770 vive en `studio-runtime::audio_loudness::measure`;
//! este puerto tipado ([`MedicionAudio`]) es lo que el paquete de audio
//! rellena. Aquí solo se decide la ganancia: determinista, acotada por el
//! techo de pico de entrega y reversible (ganancia inversa exacta).

use serde::{Deserialize, Serialize};

use crate::{Capa, CorrienteId, Excepcion};

/// Medición de entrada (puerto del paquete de audio).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MedicionAudio {
    /// Loudness integrado medido; `None` si el material no se pudo medir.
    pub integrado_lufs: Option<f64>,
    /// Pico de muestra declarado, dBFS (≤ 0 en material normal).
    pub pico_dbfs: f64,
    /// DC medio por canal, para la limpieza paramétrica.
    pub dc: [f64; 2],
}

/// Ajuste de sonido propuesto.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AjusteSonido {
    pub ganancia_db: f64,
    /// Corrección de DC a restar por canal.
    pub quitar_dc: [f64; 2],
    /// Loudness resultante estimado tras la ganancia.
    pub lufs_resultante: Option<f64>,
    /// true si el techo de pico limitó la ganancia pedida.
    pub limitado_por_techo: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct InversaSonido {
    pub ganancia_previa_db: f64,
}

/// Propone la ganancia que lleva el loudness al objetivo sin empujar el
/// pico sobre `techo_dbfs`. Sin medición no hay ganancia: excepción.
pub fn proponer(
    medicion: &MedicionAudio,
    objetivo_lufs: f64,
    techo_dbfs: f64,
    ganancia_previa_db: f64,
) -> (Capa<AjusteSonido, InversaSonido>, Vec<Excepcion>) {
    let mut excepciones = Vec::new();
    let (ganancia_db, limitado) = match medicion.integrado_lufs {
        Some(lufs) if lufs.is_finite() => {
            let pedida = objetivo_lufs - lufs;
            let maxima = techo_dbfs - medicion.pico_dbfs;
            if pedida > maxima {
                excepciones.push(Excepcion {
                    corriente: CorrienteId::Sonido,
                    impacto: 8.0 + (pedida - maxima),
                    descripcion: format!(
                        "loudness pide {pedida:.1} dB pero el techo de pico permite {maxima:.1} dB; quedará {:.1} LU bajo el objetivo",
                        pedida - maxima
                    ),
                });
                (maxima, true)
            } else {
                (pedida, false)
            }
        }
        _ => {
            excepciones.push(Excepcion {
                corriente: CorrienteId::Sonido,
                impacto: 9.0,
                descripcion: "sin medición de loudness: no se propone ganancia".into(),
            });
            (0.0, false)
        }
    };
    let ajuste = AjusteSonido {
        ganancia_db,
        quitar_dc: medicion.dc,
        lufs_resultante: medicion.integrado_lufs.map(|l| l + ganancia_db),
        limitado_por_techo: limitado,
    };
    let error = ajuste
        .lufs_resultante
        .map(|l| (l - objetivo_lufs).abs())
        .unwrap_or(f64::INFINITY);
    (
        Capa {
            corriente: CorrienteId::Sonido,
            explicacion: format!(
                "ganancia {ganancia_db:.2} dB hacia {objetivo_lufs:.1} LUFS (techo {techo_dbfs:.1} dBFS{}), DC {:?} a retirar",
                if limitado { ", limitada por techo" } else { "" },
                medicion.dc
            ),
            metrica: error,
            datos: ajuste,
            inversa: InversaSonido { ganancia_previa_db },
        },
        excepciones,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ganancia_exacta_y_techo_manda() {
        let m = MedicionAudio {
            integrado_lufs: Some(-23.0),
            pico_dbfs: -12.0,
            dc: [0.001, -0.001],
        };
        let (capa, exc) = proponer(&m, -14.0, -1.0, 0.0);
        assert!(exc.is_empty());
        assert_eq!(capa.datos.ganancia_db, 9.0);
        assert_eq!(capa.metrica, 0.0);
        // Con pico alto, el techo limita y se declara la excepción.
        let m2 = MedicionAudio {
            pico_dbfs: -3.0,
            ..m
        };
        let (capa2, exc2) = proponer(&m2, -14.0, -1.0, 0.0);
        assert!(capa2.datos.limitado_por_techo);
        assert_eq!(capa2.datos.ganancia_db, 2.0);
        assert_eq!(exc2.len(), 1);
        // Sin medición: ganancia cero y excepción, nunca adivinada.
        let m3 = MedicionAudio {
            integrado_lufs: None,
            ..m
        };
        let (capa3, exc3) = proponer(&m3, -14.0, -1.0, 0.0);
        assert_eq!(capa3.datos.ganancia_db, 0.0);
        assert_eq!(exc3.len(), 1);
    }
}
