//! Certificación adaptativa con telemetría real de ESTA máquina:
//! muestra real (vendor/SIMD/RAM total y libre/RSS/CPU), presupuesto
//! continuo 2..32 GiB, paridad escalar vs ruta SIMD ejecutada,
//! candidatos medidos (tile×hilos) y Pareto medido sin sensor de
//! energía (NOT_MEASURED), matriz Intel/AMD/Apple×Metal/Vulkan/DX12.
//!
//! Uso: cargo run --release -p douno-performance --example certificacion_adaptativa -- [repeticiones]
use douno_nucleos::color::Matriz3x3;
use douno_nucleos::ejecucion::{
    aplicar_matriz_planos, aplicar_matriz_planos_escalar, aplicar_matriz_planos_paralelo,
    avx2_disponible,
};
use douno_performance::adaptativo::{
    candidato_medido, matriz_certificacion, muestra_real, pareto_medido,
    presupuesto_desde_disponible, vendor_cpu,
};
use douno_performance::telemetria::{GeneradorDeterminista, checksum_f32};
use std::time::Instant;

const ANCHO: usize = 1920;
const ALTO: usize = 1080;
const SEMILLA: u64 = 0xED17_2026_1230;

fn planos() -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let n = ANCHO * ALTO;
    let mut generador = GeneradorDeterminista::nuevo(SEMILLA);
    let mut r = vec![0.0; n];
    let mut g = vec![0.0; n];
    let mut b = vec![0.0; n];
    generador.llenar(&mut r);
    generador.llenar(&mut g);
    generador.llenar(&mut b);
    (r, g, b)
}

fn main() {
    let repeticiones: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(15);
    let muestra = muestra_real();
    println!(
        "{}",
        serde_json::json!({
            "certificacion": "adaptativa", "vendor_cpu": vendor_cpu(),
            "avx2_ejecutable": avx2_disponible(), "muestra_real": muestra,
            "energia": "NOT_MEASURED", "gpu": "NOT_MEASURED",
        })
    );
    for gb in [2u64, 4, 6, 8, 12, 16, 24, 32] {
        println!(
            "{}",
            serde_json::json!({
                "ancla_gib_libres": gb,
                "presupuesto": presupuesto_desde_disponible(Some(gb * 1024), muestra.hardware.nucleos),
            })
        );
    }

    // Paridad: ruta SIMD ejecutada vs referencia escalar (dif. máx.).
    let matriz = Matriz3x3([[0.9, 0.1, 0.0], [0.0, 1.05, -0.05], [0.02, 0.0, 0.85]]);
    let ganancia = [1.1, 1.0, 0.95];
    let desplazamiento = [0.01, 0.0, -0.01];
    let filas: [[f32; 4]; 3] = std::array::from_fn(|i| {
        [
            matriz.0[i][0] * ganancia[i],
            matriz.0[i][1] * ganancia[i],
            matriz.0[i][2] * ganancia[i],
            desplazamiento[i] * ganancia[i],
        ]
    });
    let (mut r, mut g, mut b) = planos();
    let (mut r2, mut g2, mut b2) = planos();
    aplicar_matriz_planos(&mut r, &mut g, &mut b, matriz, ganancia, desplazamiento);
    aplicar_matriz_planos_escalar(&mut r2, &mut g2, &mut b2, &filas);
    let dif_max = r
        .iter()
        .zip(&r2)
        .chain(g.iter().zip(&g2))
        .chain(b.iter().zip(&b2))
        .map(|(a, c)| (a - c).abs())
        .fold(0.0f32, f32::max);
    println!(
        "{}",
        serde_json::json!({
            "paridad_kernel": if avx2_disponible() { "AVX2+FMA ejecutado" } else { "escalar ejecutado" },
            "dif_max_vs_escalar": dif_max,
            "checksum_simd": format!("{:016x}", checksum_f32(&r) ^ checksum_f32(&g) ^ checksum_f32(&b)),
            "avx512_neon_kernel": "NOT_MEASURED: detección sin kernel propio demostrado",
        })
    );

    // Candidatos medidos reales tile×hilos (memoria = planos FP32).
    let memoria_mib = (ANCHO * ALTO * 3 * 4) as f64 / 1_048_576.0;
    let mut candidatos = Vec::new();
    for tile in [256u32, 512, 1024] {
        for hilos in [1usize, 2, 4] {
            if hilos > muestra.hardware.nucleos.max(1) {
                continue;
            }
            let mut muestras_ms = Vec::new();
            let mut checksum = 0u64;
            for rep in 0..repeticiones + 2 {
                let (mut r, mut g, mut b) = planos();
                let inicio = Instant::now();
                // El tile acota el trozo por pasada; hilos reparte tiras.
                let trozo = (tile as usize * tile as usize).max(1);
                let mut offset = 0;
                while offset < r.len() {
                    let fin = (offset + trozo).min(r.len());
                    aplicar_matriz_planos_paralelo(
                        &mut r[offset..fin],
                        &mut g[offset..fin],
                        &mut b[offset..fin],
                        matriz,
                        ganancia,
                        desplazamiento,
                        hilos,
                    );
                    offset = fin;
                }
                let ms = inicio.elapsed().as_secs_f64() * 1000.0;
                checksum = checksum_f32(&r) ^ checksum_f32(&g) ^ checksum_f32(&b);
                if rep >= 2 {
                    muestras_ms.push(ms);
                }
            }
            let c = candidato_medido(
                tile,
                hilos,
                muestra.presupuesto.preview_escala,
                &muestras_ms,
                memoria_mib,
                None,
            )
            .unwrap();
            println!(
                "{}",
                serde_json::json!({
                    "candidato_medido": c,
                    "checksum": format!("{checksum:016x}"),
                    "energia": "NOT_MEASURED",
                })
            );
            candidatos.push(c);
        }
    }
    println!(
        "{}",
        serde_json::json!({
            "pareto_medido": pareto_medido(&candidatos, muestra.presupuesto.cache_mib as f64),
            "matriz": matriz_certificacion(),
        })
    );
}
