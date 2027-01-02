//! Banco reproducible HDR PQ/HLG + trim/scopes/ΔE en render.
//!
//! Aquí no hay display HDR físico: el banco mide el pipeline con
//! patrones deterministas (neutros y primarios Rec.2020 en cd/m²,
//! ida y vuelta PQ/HLG cuantizada a 10 bits, trim HDR→SDR, scopes y
//! ΔE2000 en la salida, FP16 contra FP32 y equivalencia
//! preview/export) y deja el harness de certificación física listo:
//! con mediciones reales de colorímetro sobre hardware HDR evalúa
//! umbrales; sin mediciones declara `NOT_MEASURED`. Nunca finge
//! certificación física desde la VM.

use super::*;
use douno_linear_render::pipeline_color::{PipelineColorRender, ReduccionConfig, TrimConfig};

/// Patrones del banco: neutros por luminancia y primarios/
/// secundarios Rec.2020, en cd/m² absolutos.
pub fn patrones() -> Vec<[f64; 3]> {
    let mut salida = Vec::new();
    for nits in [
        0.0, 1.0, 10.0, 50.0, 80.0, 100.0, 203.0, 400.0, 1000.0, 4000.0, 10000.0,
    ] {
        salida.push([nits; 3]);
    }
    for base in [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 1.0],
        [1.0, 0.0, 1.0],
    ] {
        for nits in [100.0, 1000.0] {
            salida.push(base.map(|v| v * nits));
        }
    }
    salida
}

fn cuantizar10(v: f64) -> f64 {
    (v.clamp(0.0, 1.0) * 1023.0).round() / 1023.0
}

/// Ida y vuelta PQ (ST 2084) cuantizada a 10 bits por canal:
/// error máximo en cd/m² y relativo sobre el patrón.
pub fn ida_vuelta_pq(patrones: &[[f64; 3]]) -> (f64, f64) {
    let (mut max_abs, mut max_rel) = (0f64, 0f64);
    for px in patrones {
        for &nits in px {
            let vuelta = douno_linear_render::hdr::pq_decode(cuantizar10(
                douno_linear_render::hdr::pq_encode(nits),
            ));
            max_abs = max_abs.max((vuelta - nits).abs());
            if nits > 0.0 {
                max_rel = max_rel.max((vuelta - nits).abs() / nits);
            }
        }
    }
    (max_abs, max_rel)
}

/// Ida y vuelta HLG (BT.2100, pico nominal 1000 cd/m²) cuantizada a
/// 10 bits. Sobre el pico nominal la escena se acota a 1.0 y se
/// cuenta aparte: HLG no representa 4000/10000 cd/m² absolutos.
pub fn ida_vuelta_hlg(patrones: &[[f64; 3]]) -> (f64, f64, usize) {
    let (mut max_abs, mut max_rel, mut sobre_pico) = (0f64, 0f64, 0usize);
    for px in patrones {
        for &nits in px {
            if nits > 1000.0 {
                sobre_pico += 1;
                continue;
            }
            let escena = (nits / 1000.0) as f32;
            let senal = cuantizar10(douno_nucleos::color::hlg_oetf(escena) as f64);
            let vuelta = douno_nucleos::color::hlg_inversa_oetf(senal as f32) as f64 * 1000.0;
            max_abs = max_abs.max((vuelta - nits).abs());
            if nits > 0.0 {
                max_rel = max_rel.max((vuelta - nits).abs() / nits);
            }
        }
    }
    (max_abs, max_rel, sobre_pico)
}

fn cuadro_patrones() -> (Vec<[f64; 3]>, usize) {
    // Cuadro 32×16: cada patrón ocupa una banda, con ruido
    // determinista ±2% para que la reducción tenga algo que medir.
    let base = patrones();
    let ancho = 32usize;
    let alto = 16usize;
    let mut cuadro = Vec::with_capacity(ancho * alto);
    for y in 0..alto {
        for x in 0..ancho {
            let patron = base[(y * base.len() / alto).min(base.len() - 1)];
            let ruido = 1.0 + (((x * 37 + y * 91) % 5) as f64 - 2.0) * 0.01;
            cuadro.push(patron.map(|v| v * ruido));
        }
    }
    (cuadro, ancho)
}

fn pipeline_banco(precision: &str) -> PipelineColorRender {
    PipelineColorRender {
        trim: Some(TrimConfig {
            blanco_sdr_nits: 100.0,
            rodilla_nits: 80.0,
            pico_contenido_nits: 1000.0,
        }),
        reduccion: Some(ReduccionConfig::default()),
        ocio: None,
        precision: Some(precision.into()),
        presupuesto_delta_e: Some(1.0),
    }
}

/// Mediciones reales de un display HDR con colorímetro, para el
/// harness de certificación física. Sin esto no hay certificación.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MedicionesDisplay {
    pub display: String,
    pub pico_medido_nits: f64,
    pub blanco_medido_nits: f64,
    pub delta_e_max_medido: f64,
    pub instrumento: String,
}

/// Evalúa la certificación física: `None` = NOT_MEASURED (aquí, en
/// la VM, sin display HDR). Con mediciones, umbrales declarados.
pub fn certificacion_fisica(mediciones: Option<&MedicionesDisplay>) -> Value {
    let requisitos = json!([
        "display HDR físico (PQ/HLG) conectado y en modo HDR",
        "colorímetro/espectro con calibración vigente",
        "patrones del banco presentados a pantalla completa sin escalado",
        "medición de pico, blanco difuso y ΔE2000 por parche"
    ]);
    match mediciones {
        None => json!({
            "estado": "NOT_MEASURED",
            "motivo": "sin display HDR físico ni mediciones de colorímetro en este entorno; el banco mide el pipeline con patrones, no certifica pantalla",
            "requisitos": requisitos,
            "harness": "banco-hdr MEDICIONES_JSON con {display,pico_medido_nits,blanco_medido_nits,delta_e_max_medido,instrumento}"
        }),
        Some(m) => {
            let pasa = m.pico_medido_nits >= 400.0
                && (80.0..=300.0).contains(&m.blanco_medido_nits)
                && m.delta_e_max_medido <= 3.0
                && !m.display.trim().is_empty()
                && !m.instrumento.trim().is_empty();
            json!({
                "estado": if pasa { "MEDIDO_EN_HARDWARE" } else { "MEDIDO_FUERA_DE_UMBRAL" },
                "display": m.display,
                "instrumento": m.instrumento,
                "pico_medido_nits": m.pico_medido_nits,
                "blanco_medido_nits": m.blanco_medido_nits,
                "delta_e_max_medido": m.delta_e_max_medido,
                "umbrales": {"pico_min_nits": 400.0, "blanco_nits": [80.0, 300.0], "delta_e_max": 3.0},
                "requisitos": requisitos
            })
        }
    }
}

/// Informe completo del banco. Reproducible: mismos patrones, mismo
/// informe (salvo nada dependiente del reloj o del hardware).
pub fn informe(mediciones: Option<&MedicionesDisplay>) -> Result<Value> {
    let patrones = patrones();
    let (pq_abs, pq_rel) = ida_vuelta_pq(&patrones);
    let (hlg_abs, hlg_rel, hlg_sobre_pico) = ida_vuelta_hlg(&patrones);
    let (cuadro, ancho) = cuadro_patrones();
    let mut resultados = serde_json::Map::new();
    for precision in ["fp32", "fp16"] {
        let pipeline = pipeline_banco(precision);
        pipeline.validate()?;
        let mut estado = douno_color::reduccion_ruido::EstadoTemporal::new();
        let (salida, informe) = pipeline.ejecutar(&cuadro, ancho, &mut estado, None)?;
        // Segundo cuadro idéntico: continuidad temporal de la reducción.
        let (_, informe2) = pipeline.ejecutar(&cuadro, ancho, &mut estado, None)?;
        resultados.insert(
            precision.into(),
            json!({
                "salida_max": salida.iter().flatten().fold(0f32, |a, v| a.max(*v)),
                "trim": informe.trim,
                "reduccion_sigma_antes": informe.reduccion_sigma_antes,
                "reduccion_sigma_despues": informe.reduccion_sigma_despues,
                "error_cuantizacion_max": informe.error_cuantizacion_max,
                "delta_e_salida_medio": informe.delta_e_salida_medio,
                "delta_e_salida_max": informe.delta_e_salida_max,
                "scopes_pixeles": informe.scopes.estadisticas.pixeles,
                "aces_ocio_total_rss": informe.aces_ocio.total_rss,
                "equivalencia_preview_export_delta_e_max": informe.equivalencia_preview_export.delta_e_max,
                "segundo_cuadro_sigma_despues": informe2.reduccion_sigma_despues,
            }),
        );
    }
    // El mismo pipeline sobre el lienzo del render de secuencia.
    let pipeline = pipeline_banco("fp16");
    let mut lienzo: Vec<douno_linear_render::compositor::Pixel> = (0..ancho * 16)
        .map(|i| {
            let v = (i % ancho) as f32 / ancho as f32;
            douno_linear_render::compositor::Pixel {
                rgb: [v, v * 0.8, v * 0.6],
                a: 1.0,
            }
        })
        .collect();
    let mut estado = douno_color::reduccion_ruido::EstadoTemporal::new();
    let informe_lienzo = pipeline.ejecutar_sobre_lienzo(&mut lienzo, ancho, &mut estado, None)?;
    Ok(json!({
        "banco": "HDR PQ/HLG + trim/scopes/ΔE en render (patrones deterministas)",
        "patrones": patrones.len(),
        "pq_10bit": {"error_max_nits": pq_abs, "error_relativo_max": pq_rel},
        "hlg_10bit_pico_1000": {"error_max_nits": hlg_abs, "error_relativo_max": hlg_rel, "canales_sobre_pico_no_representables": hlg_sobre_pico},
        "pipeline": resultados,
        "render_lienzo_709": {
            "delta_e_salida_max": informe_lienzo.delta_e_salida_max,
            "scopes_pixeles": informe_lienzo.scopes.estadisticas.pixeles,
            "trim_max_cll_nits": informe_lienzo.trim.map(|t| t.max_cll_nits),
        },
        "certificacion_fisica": certificacion_fisica(mediciones),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banco_pq_hlg_trim_scopes_delta_e_reproducible() {
        let a = informe(None).unwrap();
        let b = informe(None).unwrap();
        assert_eq!(a, b, "banco reproducible");
        // PQ 10 bits: error relativo pequeño incluso a 10000 nits.
        assert!(a["pq_10bit"]["error_relativo_max"].as_f64().unwrap() < 0.02);
        assert!(
            a["hlg_10bit_pico_1000"]["error_relativo_max"]
                .as_f64()
                .unwrap()
                < 0.02
        );
        assert!(
            a["hlg_10bit_pico_1000"]["canales_sobre_pico_no_representables"]
                .as_u64()
                .unwrap()
                > 0
        );
        for precision in ["fp32", "fp16"] {
            let r = &a["pipeline"][precision];
            assert!(r["salida_max"].as_f64().unwrap() <= 1.0, "trim a SDR: {r}");
            assert_eq!(r["scopes_pixeles"], 512);
            assert!(r["delta_e_salida_max"].as_f64().unwrap().is_finite());
            assert!(
                r["equivalencia_preview_export_delta_e_max"]
                    .as_f64()
                    .unwrap()
                    <= 1.0
            );
            assert_eq!(r["trim"]["fuera_gamut_despues"], 0.0);
        }
        assert!(
            a["pipeline"]["fp16"]["error_cuantizacion_max"]
                .as_f64()
                .unwrap()
                > 0.0
        );
        assert_eq!(a["pipeline"]["fp32"]["error_cuantizacion_max"], 0.0);
        // Sin hardware: NOT_MEASURED, nunca certificación fingida.
        assert_eq!(a["certificacion_fisica"]["estado"], "NOT_MEASURED");
    }

    #[test]
    fn harness_fisico_solo_certifica_con_mediciones() {
        let buenas = MedicionesDisplay {
            display: "Monitor HDR de prueba".into(),
            pico_medido_nits: 1000.0,
            blanco_medido_nits: 203.0,
            delta_e_max_medido: 1.5,
            instrumento: "colorímetro de prueba".into(),
        };
        assert_eq!(
            certificacion_fisica(Some(&buenas))["estado"],
            "MEDIDO_EN_HARDWARE"
        );
        let malas = MedicionesDisplay {
            pico_medido_nits: 250.0,
            ..buenas
        };
        assert_eq!(
            certificacion_fisica(Some(&malas))["estado"],
            "MEDIDO_FUERA_DE_UMBRAL"
        );
    }
}
