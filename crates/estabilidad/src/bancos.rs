//! Bancos reproducibles: semilla fija, calentamiento, p50/p95/p99 y
//! checksum del trabajo realizado. Dos ejecuciones deben dar checksums
//! idénticos; los tiempos se reportan, no se comparan contra un ideal.
use crate::calidad::{self, Frame};
use crate::curvas::{self, Punto};
use crate::metricas;
use crate::modelo::TICKS_POR_SEGUNDO;
use crate::rng::Rng;
use crate::{otio, resistencia, wasm_plugin};

pub const SEMILLA: u64 = 20261230;

fn banco(r: &metricas::Resumen) -> serde_json::Value {
    serde_json::json!({
        "n": r.n, "p50_us": r.p50, "p95_us": r.p95, "p99_us": r.p99, "max_us": r.max
    })
}

pub fn ejecutar() -> serde_json::Value {
    // Viewport sobre el proyecto de 8 h.
    let proyecto = resistencia::generar_8h(SEMILLA);
    let indice = proyecto.indice();
    let mut rng = Rng::new(SEMILLA);
    let mut checksum_viewport: u64 = 0;
    let lat_viewport = metricas::medir(500, || {
        let pista = rng.below(14) as u16;
        let inicio = rng.rango_i64(0, resistencia::DURACION_8H_TICKS);
        let visibles = indice.viewport(&proyecto, pista, inicio, inicio + TICKS_POR_SEGUNDO * 60);
        checksum_viewport =
            checksum_viewport.wrapping_add(visibles.iter().fold(0u64, |a, id| a.wrapping_add(*id)));
    });

    // SSIM 1080p.
    let a = Frame::patron(1920, 1080, SEMILLA);
    let b = crate::equivalencia::evaluar(&a, &[crate::equivalencia::OpRender::Ganancia(1.02)]);
    let mut checksum_ssim: u64 = 0;
    let lat_ssim = metricas::medir(30, || {
        let s = calidad::ssim_ventanas(&a, &b, 8);
        checksum_ssim = checksum_ssim.wrapping_add((s * 1e12) as u64);
    });

    // OTIO ida y vuelta del proyecto de 8 h (n pequeño: es trabajo grande).
    let mut checksum_otio: u64 = 0;
    let lat_otio = metricas::medir(5, || {
        let texto = serde_json::to_string(&otio::exportar(&proyecto)).unwrap_or_default();
        if let Ok(vuelta) = otio::importar_bytes(texto.as_bytes()) {
            checksum_otio = checksum_otio.wrapping_add(vuelta.hash_documento());
        }
    });

    // Bézier + IK.
    let control = [
        Punto::new(0.0, 0.0),
        Punto::new(1.0, 2.0),
        Punto::new(3.0, 2.0),
        Punto::new(4.0, 0.0),
    ];
    let mut checksum_curvas: u64 = 0;
    let lat_curvas = metricas::medir(200, || {
        let mut suma = 0.0;
        for i in 0..100 {
            let p = curvas::bezier_cubica(control, i as f64 / 99.0);
            let (codo, mano) = curvas::ik_dos_huesos(Punto::new(0.0, 0.0), 1.2, 1.2, p, true);
            suma += codo.x + mano.y;
        }
        checksum_curvas = checksum_curvas.wrapping_add((suma * 1e9) as u64);
    });

    // Plugin WASM inversor sobre un frame 640×360.
    let plugin = wasm_plugin::PluginWasm::cargar(&wasm_plugin::modulo_inversor_ejemplo())
        .expect("módulo de ejemplo válido");
    let frame = Frame::patron(640, 360, SEMILLA);
    let mut checksum_wasm: u64 = 0;
    let lat_wasm = metricas::medir(50, || {
        let mut datos = frame.luma.clone();
        if let Ok(informe) = plugin.procesar(&mut datos, 100_000_000) {
            checksum_wasm = checksum_wasm
                .wrapping_add(informe.instrucciones)
                .wrapping_add(datos.iter().map(|&v| v as u64).sum::<u64>());
        }
    });

    serde_json::json!({
        "semilla": SEMILLA,
        "entorno": {
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "rss_bytes": metricas::rss_bytes()
        },
        "bancos": {
            "viewport_8h": banco(&lat_viewport),
            "ssim_1080p": banco(&lat_ssim),
            "otio_8h": banco(&lat_otio),
            "bezier_ik": banco(&lat_curvas),
            "wasm_inversor": banco(&lat_wasm)
        },
        "checksums": {
            "viewport_8h": format!("{checksum_viewport:016x}"),
            "ssim_1080p": format!("{checksum_ssim:016x}"),
            "otio_8h": format!("{checksum_otio:016x}"),
            "bezier_ik": format!("{checksum_curvas:016x}"),
            "wasm_inversor": format!("{checksum_wasm:016x}")
        }
    })
}
