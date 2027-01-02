//! Pipeline de color de secuencia ejecutable en el render de cuadros.
//!
//! Es el mismo pipeline que el inspector medía sobre un cuadro HDR
//! Rec.2020 en cd/m² (reducción temporal+bilateral en luz lineal,
//! cuantización FP16 real/FP32 por etapa, trim HDR→SDR, scopes
//! profesionales sobre la salida y validación ACES/OCIO con ΔE2000),
//! ahora como etapa final del compositor: preview, proof y entrega
//! pasan por `Engine::frame` y por tanto por esta misma función, con
//! el mismo estado temporal secuencial. Sin pipeline declarado no se
//! inventa ninguno; con pipeline, la entrega HDR PQ se abstiene
//! nombrándolo en la preparación (el trim produce SDR: aplicarlo a un
//! máster PQ en silencio sería cambiar el máster).
//!
//! Dominio en el render de secuencia SDR: el lienzo compuesto es luz
//! lineal Rec.709 premultiplicada sobre negro (alfa final 1 en la
//! práctica); se convierte a Rec.2020 y se escala al blanco SDR
//! declarado en cd/m² antes de la misma ejecución del inspector, y la
//! salida lineal SDR vuelve al lienzo conservando el alfa. Declarado:
//! el lienzo SDR ya viene acotado por las etapas anteriores, así que
//! el trim actúa sobre el rango compuesto (rodilla/compresión de
//! gamut medidos en el informe), no recupera HDR que la composición
//! SDR no traía; el banco HDR (`banco_hdr` en studio) mide el
//! pipeline con patrones PQ/HLG de rango completo.

use crate::compositor::{Pixel, encode_srgb};
use douno_color::ciencia::{
    BLANCO_D65_XYZ, delta_e_2000, matriz_entre_primarios, matriz_primarios_a_xyz, xyz_a_lab,
};
use douno_color::craft_full::spaces::mul_vec;
use douno_core::Result;
use serde::{Deserialize, Serialize};

const PRIMARIOS_709: [[f64; 2]; 3] = [[0.640, 0.330], [0.300, 0.600], [0.150, 0.060]];
const PRIMARIOS_2020: [[f64; 2]; 3] = [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]];
const D65: [f64; 2] = [0.3127, 0.3290];

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct TrimConfig {
    pub blanco_sdr_nits: f64,
    pub rodilla_nits: f64,
    pub pico_contenido_nits: f64,
}
impl Default for TrimConfig {
    fn default() -> Self {
        Self {
            blanco_sdr_nits: 100.0,
            rodilla_nits: 80.0,
            pico_contenido_nits: 1000.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct ReduccionConfig {
    pub fuerza_temporal: f32,
    pub umbral_movimiento: f32,
    pub radio_espacial: usize,
    pub sigma_espacial: f32,
    pub sigma_rango: f32,
}
impl Default for ReduccionConfig {
    fn default() -> Self {
        let p = douno_color::reduccion_ruido::ParamsRuido::default();
        Self {
            fuerza_temporal: p.fuerza_temporal,
            umbral_movimiento: p.umbral_movimiento,
            radio_espacial: p.radio_espacial,
            sigma_espacial: p.sigma_espacial,
            sigma_rango: p.sigma_rango,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OcioConfig {
    pub config_yaml: String,
    pub src: String,
    pub dst: String,
}

/// Configuración ejecutable del pipeline (misma forma JSON que el
/// journal de studio: la conversión es identidad de campos).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct PipelineColorRender {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trim: Option<TrimConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reduccion: Option<ReduccionConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ocio: Option<OcioConfig>,
    /// "fp16" (binary16 real por etapa) o "fp32". Defecto fp32.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub precision: Option<String>,
    /// Presupuesto ΔE2000 máximo por etapa ACES/OCIO. Defecto 1.0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub presupuesto_delta_e: Option<f64>,
}

impl PipelineColorRender {
    fn params_trim(&self) -> douno_color::hdr_sdr::ParametrosTrim {
        let t = self.trim.unwrap_or_default();
        douno_color::hdr_sdr::ParametrosTrim {
            blanco_sdr_nits: t.blanco_sdr_nits,
            rodilla_nits: t.rodilla_nits,
            pico_contenido_nits: t.pico_contenido_nits,
        }
    }
    fn precision(&self) -> Result<douno_color::validacion_evolucion::Precision> {
        use douno_color::validacion_evolucion::Precision;
        match self.precision.as_deref() {
            None | Some("fp32") => Ok(Precision::F32),
            Some("fp16") => Ok(Precision::Fp16),
            Some(otro) => {
                Err(format!("Precisión de pipeline no soportada: {otro} (fp16|fp32)").into())
            }
        }
    }
    pub fn validate(&self) -> Result<()> {
        self.params_trim()
            .validar()
            .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
        self.precision()?;
        if let Some(r) = &self.reduccion {
            let p = douno_color::reduccion_ruido::ParamsRuido {
                fuerza_temporal: r.fuerza_temporal,
                umbral_movimiento: r.umbral_movimiento,
                radio_espacial: r.radio_espacial,
                sigma_espacial: r.sigma_espacial,
                sigma_rango: r.sigma_rango,
            };
            if !p.valida() {
                return Err("Parámetros de reducción de ruido fuera de rango".into());
            }
        }
        if let Some(o) = &self.ocio {
            if o.config_yaml.len() > 256 * 1024 || o.src.is_empty() || o.dst.is_empty() {
                return Err("Config OCIO fuera de presupuesto o sin espacios".into());
            }
            let config = douno_color::ciencia::parse_config_ocio(&o.config_yaml)
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            if config.espacio(&o.src).is_none() || config.espacio(&o.dst).is_none() {
                return Err("Espacio OCIO src/dst desconocido en la config".into());
            }
        }
        if let Some(p) = self.presupuesto_delta_e {
            if !p.is_finite() || p <= 0.0 {
                return Err("Presupuesto ΔE2000 debe ser finito y positivo".into());
            }
        }
        Ok(())
    }

    /// Validación ACES/OCIO + equivalencia preview/export sobre la
    /// carta de referencia: no depende del cuadro, el Engine la
    /// calcula una vez y la reutiliza en cada informe.
    pub fn validacion(&self) -> Result<ValidacionPipeline> {
        let precision = self.precision()?;
        let ocio = self
            .ocio
            .as_ref()
            .map(|o| {
                let config = douno_color::ciencia::parse_config_ocio(&o.config_yaml)
                    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>((
                    config,
                    douno_color::ciencia::TransformacionOcio::Espacio {
                        src: o.src.clone(),
                        dst: o.dst.clone(),
                    },
                ))
            })
            .transpose()?;
        let presupuesto = douno_color::validacion_evolucion::PresupuestoError {
            max_por_etapa: self.presupuesto_delta_e.unwrap_or(1.0),
            ..Default::default()
        };
        let carta = douno_color::validacion_evolucion::carta_referencia();
        let sin_resolver = |_: &str| None;
        let aces_ocio = douno_color::validacion_evolucion::validar_pipeline_aces_ocio(
            &carta,
            precision,
            ocio.as_ref().map(|(c, t)| (c, t)),
            &sin_resolver,
            &presupuesto,
        )
        .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.to_string().into() })?;
        let equivalencia = douno_color::validacion_evolucion::equivalencia_preview_export(
            &carta,
            ocio.as_ref().map(|(c, t)| (c, t)),
            &sin_resolver,
            presupuesto.max_por_etapa,
        )
        .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.to_string().into() })?;
        Ok(ValidacionPipeline {
            aces_ocio,
            equivalencia_preview_export: equivalencia,
        })
    }

    /// Ejecuta el pipeline sobre un cuadro HDR Rec.2020 lineal en
    /// cd/m² y devuelve la salida lineal (SDR 709 con trim, o HDR
    /// normalizado preservado sin trim) más el informe medido.
    /// `estado` es el estado temporal de la reducción entre cuadros
    /// (continuidad secuencial; reiniciarlo declara un corte).
    pub fn ejecutar(
        &self,
        pixeles_2020_nits: &[[f64; 3]],
        ancho: usize,
        estado: &mut douno_color::reduccion_ruido::EstadoTemporal,
        validacion: Option<&ValidacionPipeline>,
    ) -> Result<(Vec<[f32; 3]>, InformePipeline)> {
        if ancho == 0
            || pixeles_2020_nits.is_empty()
            || !pixeles_2020_nits.len().is_multiple_of(ancho)
        {
            return Err("Geometría de cuadro inválida para el pipeline de color".into());
        }
        let trim_params = self.params_trim();
        // Luz lineal normalizada al blanco SDR: HDR > blanco sigue > 1.
        let mut lineal: Vec<[f32; 3]> = pixeles_2020_nits
            .iter()
            .map(|px| px.map(|v| (v / trim_params.blanco_sdr_nits) as f32))
            .collect();
        if lineal.iter().flatten().any(|v| !v.is_finite()) {
            return Err("Píxel HDR no finito; no se recorta en silencio".into());
        }
        let sigma_antes = self
            .reduccion
            .as_ref()
            .and_then(|_| douno_color::reduccion_ruido::estimar_sigma_ruido(&lineal, ancho));
        if let Some(r) = &self.reduccion {
            let params = douno_color::reduccion_ruido::ParamsRuido {
                fuerza_temporal: r.fuerza_temporal,
                umbral_movimiento: r.umbral_movimiento,
                radio_espacial: r.radio_espacial,
                sigma_espacial: r.sigma_espacial,
                sigma_rango: r.sigma_rango,
            };
            if !douno_color::reduccion_ruido::reducir(&mut lineal, ancho, &params, estado) {
                return Err("Reducción temporal+bilateral rechazó el cuadro".into());
            }
        }
        let sigma_despues = self
            .reduccion
            .as_ref()
            .and_then(|_| douno_color::reduccion_ruido::estimar_sigma_ruido(&lineal, ancho));
        // Cuantización de la ruta declarada (FP16 real / FP32), medida.
        let precision = self.precision()?;
        let mut error_max = 0f64;
        if precision == douno_color::validacion_evolucion::Precision::Fp16 {
            for px in &mut lineal {
                for v in px.iter_mut() {
                    let q = douno_color::half::F16::from_f32(*v).to_f32();
                    error_max = error_max.max((*v as f64 - q as f64).abs());
                    *v = q;
                }
            }
        }
        // Trim HDR→SDR sobre los nits ya reducidos/cuantizados, o HDR
        // normalizado preservado si no hay trim declarado.
        let (salida, informe_trim, hdr_preservado) = if self.trim.is_some() {
            let nits: Vec<[f64; 3]> = lineal
                .iter()
                .map(|px| px.map(|v| v as f64 * trim_params.blanco_sdr_nits))
                .collect();
            let (sdr, informe) = douno_color::hdr_sdr::trim_hdr_a_sdr(&nits, &trim_params)
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
            (
                sdr.iter()
                    .map(|px| px.map(|v| v as f32))
                    .collect::<Vec<_>>(),
                Some(informe),
                false,
            )
        } else {
            (lineal.clone(), None, true)
        };
        // ΔE2000 medido en la salida: entrada 2020 (normalizada al
        // blanco) contra salida, muestreo acotado y determinista.
        let (delta_e_salida_medio, delta_e_salida_max, delta_e_muestras) =
            delta_e_salida(pixeles_2020_nits, &salida, trim_params.blanco_sdr_nits);
        // Scopes profesionales sobre señal sRGB de la salida lineal.
        let senal: Vec<[f32; 3]> = salida.iter().map(|px| px.map(encode_srgb)).collect();
        let scopes = douno_color::scopes_pro::medir_scopes(
            &senal,
            ancho,
            &douno_color::scopes_pro::ConfigScopes::default(),
        )
        .ok_or("Scopes rechazaron el cuadro")?;
        let validacion = match validacion {
            Some(v) => v.clone(),
            None => self.validacion()?,
        };
        Ok((
            salida,
            InformePipeline {
                precision: match precision {
                    douno_color::validacion_evolucion::Precision::Fp16 => "fp16".into(),
                    _ => "fp32".into(),
                },
                hdr_preservado,
                trim: informe_trim,
                reduccion_sigma_antes: sigma_antes,
                reduccion_sigma_despues: sigma_despues,
                error_cuantizacion_max: error_max,
                delta_e_salida_medio,
                delta_e_salida_max,
                delta_e_muestras,
                scopes,
                aces_ocio: validacion.aces_ocio,
                equivalencia_preview_export: validacion.equivalencia_preview_export,
                continuidad: "secuencial".into(),
            },
        ))
    }

    /// Etapa final del render de secuencia: lienzo lineal Rec.709
    /// premultiplicado → pipeline → lienzo. El alfa se conserva.
    pub fn ejecutar_sobre_lienzo(
        &self,
        pixeles: &mut [Pixel],
        ancho: usize,
        estado: &mut douno_color::reduccion_ruido::EstadoTemporal,
        validacion: Option<&ValidacionPipeline>,
    ) -> Result<InformePipeline> {
        let blanco = self.params_trim().blanco_sdr_nits;
        let a2020 = matriz_entre_primarios(PRIMARIOS_709, D65, PRIMARIOS_2020, D65);
        let entrada: Vec<[f64; 3]> = pixeles
            .iter()
            .map(|p| {
                let rgb = mul_vec(&a2020, p.rgb.map(|v| v as f64));
                rgb.map(|v| v * blanco)
            })
            .collect();
        let (salida, informe) = self.ejecutar(&entrada, ancho, estado, validacion)?;
        for (p, s) in pixeles.iter_mut().zip(&salida) {
            p.rgb = *s;
        }
        Ok(informe)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ValidacionPipeline {
    pub aces_ocio: douno_color::validacion_evolucion::InformeValidacion,
    pub equivalencia_preview_export: douno_color::validacion_evolucion::InformeEquivalencia,
}

/// Informe medido por cuadro: nada asumido. Los scopes van sobre
/// señal sRGB codificada desde la salida lineal (dominio declarado
/// de `medir_scopes`).
#[derive(Clone, Debug, Serialize)]
pub struct InformePipeline {
    pub precision: String,
    pub hdr_preservado: bool,
    pub trim: Option<douno_color::hdr_sdr::InformeTrim>,
    pub reduccion_sigma_antes: Option<f64>,
    pub reduccion_sigma_despues: Option<f64>,
    pub error_cuantizacion_max: f64,
    /// ΔE2000 entrada→salida medido sobre el cuadro producido.
    pub delta_e_salida_medio: f64,
    pub delta_e_salida_max: f64,
    pub delta_e_muestras: usize,
    pub scopes: douno_color::scopes_pro::ScopesPro,
    pub aces_ocio: douno_color::validacion_evolucion::InformeValidacion,
    pub equivalencia_preview_export: douno_color::validacion_evolucion::InformeEquivalencia,
    /// "secuencial" o "reinicio_por_salto" (el Engine lo declara
    /// cuando el acceso no es el cuadro siguiente: la reducción
    /// temporal reinicia y se dice, no se finge continuidad).
    pub continuidad: String,
}

fn delta_e_salida(
    entrada_nits: &[[f64; 3]],
    salida: &[[f32; 3]],
    blanco: f64,
) -> (f64, f64, usize) {
    let a_xyz_2020 = matriz_primarios_a_xyz(PRIMARIOS_2020, D65);
    let a_xyz_709 = matriz_primarios_a_xyz(PRIMARIOS_709, D65);
    let paso = (entrada_nits.len() / 4096).max(1);
    let (mut suma, mut maximo, mut muestras) = (0f64, 0f64, 0usize);
    for (e, s) in entrada_nits.iter().zip(salida).step_by(paso) {
        let lab_e = xyz_a_lab(mul_vec(&a_xyz_2020, e.map(|v| v / blanco)), BLANCO_D65_XYZ);
        let lab_s = xyz_a_lab(mul_vec(&a_xyz_709, s.map(|v| v as f64)), BLANCO_D65_XYZ);
        let d = delta_e_2000(lab_e, lab_s);
        if d.is_finite() {
            suma += d;
            maximo = maximo.max(d);
            muestras += 1;
        }
    }
    if muestras == 0 {
        (0.0, 0.0, 0)
    } else {
        (suma / muestras as f64, maximo, muestras)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pipeline_completo() -> PipelineColorRender {
        PipelineColorRender {
            trim: Some(TrimConfig::default()),
            reduccion: Some(ReduccionConfig::default()),
            ocio: None,
            precision: Some("fp16".into()),
            presupuesto_delta_e: Some(1.0),
        }
    }

    #[test]
    fn lienzo_709_pasa_por_trim_scopes_y_delta_e() {
        let p = pipeline_completo();
        p.validate().unwrap();
        let mut lienzo: Vec<Pixel> = (0..64)
            .map(|i| Pixel {
                rgb: if i % 8 < 4 {
                    [0.9, 0.2, 0.1]
                } else {
                    [0.05, 0.05, 0.2]
                },
                a: 1.0,
            })
            .collect();
        let mut estado = douno_color::reduccion_ruido::EstadoTemporal::new();
        let informe = p
            .ejecutar_sobre_lienzo(&mut lienzo, 8, &mut estado, None)
            .unwrap();
        assert_eq!(informe.precision, "fp16");
        assert!(!informe.hdr_preservado);
        assert!(informe.trim.is_some());
        assert_eq!(informe.scopes.estadisticas.pixeles, 64);
        assert!(informe.delta_e_muestras > 0 && informe.delta_e_salida_max.is_finite());
        assert!(
            lienzo
                .iter()
                .all(|px| px.a == 1.0 && px.rgb.iter().all(|v| v.is_finite()))
        );
        // Determinista con estado reiniciado: mismo cuadro, mismo resultado.
        let mut otro: Vec<Pixel> = (0..64)
            .map(|i| Pixel {
                rgb: if i % 8 < 4 {
                    [0.9, 0.2, 0.1]
                } else {
                    [0.05, 0.05, 0.2]
                },
                a: 1.0,
            })
            .collect();
        let mut estado2 = douno_color::reduccion_ruido::EstadoTemporal::new();
        p.ejecutar_sobre_lienzo(&mut otro, 8, &mut estado2, None)
            .unwrap();
        assert_eq!(
            lienzo.iter().map(|px| px.rgb).collect::<Vec<_>>(),
            otro.iter().map(|px| px.rgb).collect::<Vec<_>>()
        );
    }

    #[test]
    fn sin_trim_preserva_hdr_y_precision_invalida_abstiene() {
        let p = PipelineColorRender {
            precision: Some("fp64".into()),
            ..Default::default()
        };
        assert!(p.validate().is_err());
        let p = PipelineColorRender::default();
        let cuadro: Vec<[f64; 3]> = vec![[800.0, 400.0, 100.0]; 16];
        let mut estado = douno_color::reduccion_ruido::EstadoTemporal::new();
        let (salida, informe) = p.ejecutar(&cuadro, 4, &mut estado, None).unwrap();
        assert!(
            informe.hdr_preservado && salida[0][0] > 1.0,
            "HDR > blanco sigue > 1"
        );
    }
}
