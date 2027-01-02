//! Paquete C · estabilidad + HCI + certificación de EdiT.
//!
//! Todo medido localmente con material sintético determinista: propiedades,
//! fuzz de formatos, diferencial, regresión visual SSIM/PSNR (VMAF con
//! abstención nombrada sin libvmaf), latencias p95/p99, fugas, recuperación
//! transaccional, resistencia 8 h multipista heterogéneo, virtualización de
//! timeline, UI incremental, OTIO completo, plugins extensibles, plan de
//! certificación GPU NOT_MEASURED sin hardware y equivalencia
//! edición/preview/export. Y [`web_ir`]: motor web DOM/SVG→IR propio sin
//! navegador, IR tipada con tiempo evaluable por fotograma, digest/undo y
//! abstenciones nombradas. Y la evolución UX por Branch by
//! Abstraction: Luma/DOUNO tras una interfaz única, registro de
//! capacidades por espacio y evaluación medible de cambios de lugar
//! (mejorar o no mover, nunca en silencio).
pub mod bancos;
pub mod calidad;
pub mod certificacion;
pub mod curvas;
pub mod diario;
pub mod equivalencia;
pub mod eventos;
pub mod fase6;
pub mod fuzz;
pub mod metricas;
pub mod modelo;
pub mod otio;
pub mod plugins;
pub mod racional;
pub mod resistencia;
pub mod rng;
pub mod timeline_semantico;
pub mod ui;
pub mod ux_abstraccion;
pub mod wasm_plugin;
pub mod web_capas;
pub mod web_ir;

use std::fmt;

#[derive(Clone, Debug)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for Error {}

pub type Resultado<T> = Result<T, Error>;

fn resumen_json(r: &metricas::Resumen) -> serde_json::Value {
    serde_json::json!({
        "n": r.n, "min": r.min, "p50": r.p50, "p95": r.p95,
        "p99": r.p99, "max": r.max, "media": r.media
    })
}

/// Informe completo medido en esta máquina (lo imprime el binario
/// `estabilidad-cert`). Sin videos, sin red, sin hardware inventado.
pub fn informe_completo() -> serde_json::Value {
    use modelo::TICKS_POR_SEGUNDO;
    use std::time::Instant;

    let rss_antes = metricas::rss_bytes();
    let t0 = Instant::now();
    let proyecto = resistencia::generar_8h(20261230);
    let generar_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let indice = proyecto.indice();
    let mut rng = rng::Rng::new(99);

    let lat_viewport = metricas::medir(2000, || {
        let pista = rng.below(14) as u16;
        let inicio = rng.rango_i64(0, resistencia::DURACION_8H_TICKS);
        let v = indice.viewport(&proyecto, pista, inicio, inicio + TICKS_POR_SEGUNDO * 60);
        std::hint::black_box(v.len());
    });
    let rss_resistencia = metricas::rss_bytes();
    let vivos_resistencia = metricas::bytes_vivos();
    let visibles = indice
        .viewport(&proyecto, 0, 0, TICKS_POR_SEGUNDO * 60)
        .len();

    let mut editor = modelo::Editor::nuevo(proyecto.clone());
    let ids: Vec<u64> = proyecto.clips.iter().step_by(997).map(|c| c.id).collect();
    let mut k = 0usize;
    let lat_op = metricas::medir(1000, || {
        let id = ids[k % ids.len()];
        k += 1;
        if let Some(c) = editor.proyecto.clip(id).cloned() {
            let _ = editor.mover(id, c.inicio + TICKS_POR_SEGUNDO);
            let _ = editor.deshacer();
        }
    });

    // UI incremental: mover un clip visible sobre la ventana de 60 s.
    let filas_antes = ui::filas_con_indice(&proyecto, &indice, 0, TICKS_POR_SEGUNDO * 60);
    let lat_ui = metricas::medir(1000, || {
        let filas = ui::filas_con_indice(&proyecto, &indice, 0, TICKS_POR_SEGUNDO * 60);
        let cambios = ui::diff(&filas_antes, &filas);
        std::hint::black_box(cambios.len());
    });

    // OTIO completo del proyecto de 8 h: ida y vuelta exacta.
    let t_otio = Instant::now();
    let valor_otio = otio::exportar(&proyecto);
    let texto_otio = serde_json::to_string(&valor_otio).unwrap_or_default();
    let vuelta = otio::importar_bytes(texto_otio.as_bytes());
    let otio_ms = t_otio.elapsed().as_secs_f64() * 1000.0;
    let otio_exacto = vuelta
        .as_ref()
        .map(|p| p.hash_documento() == proyecto.hash_documento())
        .unwrap_or(false);

    // Regresión visual y equivalencia preview/export.
    let referencia = calidad::Frame::patron(640, 360, 2024);
    let degradado = equivalencia::evaluar(&referencia, &[equivalencia::OpRender::Ganancia(0.9)]);
    let visual = calidad::evaluar_regresion(&referencia, &degradado, 0.999);
    let vmaf = calidad::vmaf(&referencia, &referencia);
    let lat_ssim = {
        let grande = calidad::Frame::patron(1920, 1080, 5);
        let grande_b = equivalencia::evaluar(&grande, &[equivalencia::OpRender::Ganancia(1.02)]);
        metricas::medir(50, || {
            std::hint::black_box(calidad::ssim_ventanas(&grande, &grande_b, 8));
        })
    };
    let ops = vec![
        equivalencia::OpRender::Ganancia(1.08),
        equivalencia::OpRender::Gamma(0.92),
        equivalencia::OpRender::Vineta(0.25),
        equivalencia::OpRender::Titulo {
            x: 0.1,
            y: 0.78,
            ancho: 0.8,
            alto: 0.12,
            valor: 235,
        },
    ];
    let equiv = equivalencia::verificar(&proyecto, &referencia, &ops, 4);

    // Fuzz breve dentro del informe (la campaña larga vive en los tests).
    let corpus = vec![texto_otio.as_bytes()[..texto_otio.len().min(200_000)].to_vec()];
    let fuzz_otio = fuzz::campana(1, &corpus, 1000, |b| otio::importar_bytes(b).map(|_| ()));

    // Fugas en proceso limpio: repetir viewport tras calentar no debe
    // hacer crecer la memoria viva (contador de asignaciones del binario).
    for _ in 0..1000 {
        let v = indice.viewport(&proyecto, 0, 0, TICKS_POR_SEGUNDO * 60);
        std::hint::black_box(v.len());
    }
    let vivos_antes = metricas::bytes_vivos();
    for _ in 0..20_000 {
        let pista = rng.below(14) as u16;
        let inicio = rng.rango_i64(0, resistencia::DURACION_8H_TICKS);
        let v = indice.viewport(&proyecto, pista, inicio, inicio + TICKS_POR_SEGUNDO * 60);
        std::hint::black_box(v.len());
    }
    let fuga_viewport = metricas::bytes_vivos() as i64 - vivos_antes as i64;

    let planes = certificacion::planes_gpu();
    let plan_json = |vendor: &str| {
        let plan = planes.iter().find(|p| p.vendor == vendor).unwrap();
        serde_json::json!({
            "api": plan.api,
            "estado": plan.estado.nombre(),
            "motivo": plan.motivo,
            "requisitos": plan.requisitos,
            "pasos": plan.pasos,
            "criterios": plan.criterios
        })
    };

    serde_json::json!({
        "paquete": "C estabilidad+HCI+certificacion",
        "resistencia_8h": {
            "pistas": proyecto.pistas.len(),
            "clips": proyecto.clips.len(),
            "duracion_s": proyecto.duracion_total() as f64 / TICKS_POR_SEGUNDO as f64,
            "generar_ms": generar_ms,
            "visibles_60s_pista0": visibles,
            "rss_antes_bytes": rss_antes,
            "rss_despues_bytes": rss_resistencia,
            "bytes_vivos_contador": vivos_resistencia
        },
        "latencias_us": {
            "viewport_8h": resumen_json(&lat_viewport),
            "operacion_mover_deshacer_8h": resumen_json(&lat_op),
            "ui_filas_diff_60s": resumen_json(&lat_ui),
            "ssim_ventanas_1080p": resumen_json(&lat_ssim)
        },
        "otio": {
            "bytes": texto_otio.len(),
            "ida_y_vuelta_ms": otio_ms,
            "exacto": otio_exacto,
            "alcance": "video+audio+huecos+marcadores+transiciones, rate 48000 exacto"
        },
        "regresion_visual": {
            "ssim": visual.ssim,
            "ssim_ventanas": visual.ssim_ventanas,
            "psnr_db": visual.psnr,
            "mae": visual.mae,
            "umbral": 0.999,
            "pasa": visual.pasa
        },
        "vmaf": match &vmaf {
            Ok(v) => serde_json::json!({"estado": "MEDIDO", "valor": v}),
            Err(a) => serde_json::json!({
                "estado": "NOT_MEASURED", "codigo": a.codigo, "motivo": a.motivo
            }),
        },
        "equivalencia": {
            "hash_edicion": format!("{:016x}", equiv.hash_edicion),
            "hash_preview": format!("{:016x}", equiv.hash_preview),
            "hash_export": format!("{:016x}", equiv.hash_export),
            "exacto_misma_resolucion": equiv.exacto_misma_resolucion,
            "ssim_preview_vs_export": equiv.ssim_preview_vs_export,
            "mae_preview_vs_export": equiv.mae_preview_vs_export,
            "factor_preview": 4
        },
        "fugas": {
            "viewport_20k_crecimiento_bytes": fuga_viewport
        },
        "fuzz_otio": {
            "iteraciones": fuzz_otio.iteraciones,
            "ok": fuzz_otio.ok,
            "errores": fuzz_otio.errores,
            "panicos": fuzz_otio.panicos
        },
        "gpu": {
            "hay_gpu": certificacion::hay_gpu(),
            "nvidia": plan_json("NVIDIA"),
            "amd": plan_json("AMD"),
            "intel": plan_json("Intel"),
            "apple": plan_json("Apple")
        }
    })
}
