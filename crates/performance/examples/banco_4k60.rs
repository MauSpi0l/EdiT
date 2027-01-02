//! Banco reproducible 4K60 (paquete A): matriz afín fusionada sobre
//! planos FP32 (escalar / SIMD 1 hilo / SIMD paralelo) y LUT 33³
//! tetraédrica en paralelo, con entrada determinista por semilla,
//! checksum de salida, percentiles p50/p95/p99 y veredicto contra
//! 16,667 ms. GPU y consumo: NOT_MEASURED (sin hardware/sensor).
//!
//! Uso: cargo run --release -p douno-performance --example banco_4k60 -- [repeticiones] [hilos]

use douno_color::advanced::Lut3d;
use douno_nucleos::color::Matriz3x3;
use douno_nucleos::ejecucion::{
    aplicar_matriz_planos, aplicar_matriz_planos_escalar, aplicar_matriz_planos_paralelo,
    avx2_disponible,
};
use douno_performance::ejecutor::PoolBuferes;
use douno_performance::ir::{
    ClaseIr, GrafoIr, NodoIr, OpIr, PredictorCostos, shader_especializado,
};
use douno_performance::telemetria::{
    ConfigBanco, GeneradorDeterminista, InformeBanco, MuestraFotograma, Telemetria, checksum_f32,
    cpu_proceso_ms, rss_bytes,
};
use std::time::Instant;

const ANCHO: u32 = 3840;
const ALTO: u32 = 2160;
const SEMILLA: u64 = 0xED17_2026_1230;

fn imprimir(informe: &InformeBanco) {
    println!("{}", serde_json::to_string(informe).unwrap());
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let repeticiones: usize = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(30);
    let hilos: usize = args.get(2).and_then(|a| a.parse().ok()).unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map(|v| v.get())
            .unwrap_or(1)
            .min(4)
    });
    let pixeles = (ANCHO * ALTO) as usize;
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
    println!(
        "{{\"banco\":\"4K60\",\"ancho\":{ANCHO},\"alto\":{ALTO},\"pixeles\":{pixeles},\"repeticiones\":{repeticiones},\"hilos\":{hilos},\"avx2\":{},\"plazo_ms\":16.667,\"gpu\":\"NOT_MEASURED\",\"consumo\":\"NOT_MEASURED\"}}",
        avx2_disponible()
    );

    // Planos reutilizados desde el pool de búferes (zero-copy entre reps).
    let pool = PoolBuferes::nuevo(512 * 1024 * 1024);
    let mut telemetria = Telemetria::nueva();
    let escenarios: [(&str, usize); 3] = [
        ("matriz_planos_escalar_1hilo", 1),
        ("matriz_planos_simd_1hilo", 1),
        ("matriz_planos_simd_paralelo", hilos),
    ];
    for (nombre, hilos_escenario) in escenarios {
        let mut muestras = Vec::with_capacity(repeticiones);
        let mut checksum = 0u64;
        for rep in 0..repeticiones + 3 {
            let mut r = pool.obtener(pixeles);
            let mut g = pool.obtener(pixeles);
            let mut b = pool.obtener(pixeles);
            let mut generador = GeneradorDeterminista::nuevo(SEMILLA);
            generador.llenar(&mut r);
            generador.llenar(&mut g);
            generador.llenar(&mut b);
            let inicio = Instant::now();
            match nombre {
                "matriz_planos_escalar_1hilo" => {
                    aplicar_matriz_planos_escalar(&mut r, &mut g, &mut b, &filas)
                }
                "matriz_planos_simd_1hilo" => {
                    aplicar_matriz_planos(&mut r, &mut g, &mut b, matriz, ganancia, desplazamiento)
                }
                _ => aplicar_matriz_planos_paralelo(
                    &mut r,
                    &mut g,
                    &mut b,
                    matriz,
                    ganancia,
                    desplazamiento,
                    hilos_escenario,
                ),
            }
            let ms = inicio.elapsed().as_secs_f64() * 1000.0;
            checksum = checksum_f32(&r) ^ checksum_f32(&g) ^ checksum_f32(&b);
            if rep >= 3 {
                muestras.push(ms);
                telemetria.registrar(MuestraFotograma {
                    cpu_ms: ms,
                    gpu_ms: None,
                    bytes_movidos: (pixeles * 4 * 3 * 2) as u64,
                });
            }
        }
        let config = ConfigBanco {
            semilla: SEMILLA,
            ancho: ANCHO,
            alto: ALTO,
            repeticiones,
            hilos: hilos_escenario,
        };
        imprimir(&InformeBanco::nuevo(config, nombre, &muestras, checksum).unwrap());
    }
    println!(
        "{{\"pool_buferes\":{}}}",
        serde_json::to_string(&pool.estadisticas()).unwrap()
    );

    // LUT 33^3 tetraédrica en paralelo sobre píxeles RGB.
    let n = 33usize;
    let lut = Lut3d {
        size: n,
        min: [0.0; 3],
        max: [1.0; 3],
        data: (0..n * n * n)
            .map(|i| {
                let (r, g, b) = (
                    (i % n) as f32 / (n - 1) as f32,
                    ((i / n) % n) as f32 / (n - 1) as f32,
                    (i / (n * n)) as f32 / (n - 1) as f32,
                );
                [r * r, g, b * (1.0 - r * 0.5)]
            })
            .collect(),
    };
    let reps_lut = repeticiones.min(15);
    let mut muestras = Vec::with_capacity(reps_lut);
    let mut checksum = 0u64;
    for rep in 0..reps_lut + 2 {
        let mut generador = GeneradorDeterminista::nuevo(SEMILLA);
        let mut pix: Vec<[f32; 3]> = (0..pixeles)
            .map(|_| {
                [
                    generador.siguiente_f32(),
                    generador.siguiente_f32(),
                    generador.siguiente_f32(),
                ]
            })
            .collect();
        let inicio = Instant::now();
        lut.aplicar_lote(&mut pix, hilos);
        let ms = inicio.elapsed().as_secs_f64() * 1000.0;
        checksum = pix.iter().fold(0u64, |acc, p| acc ^ checksum_f32(p));
        if rep >= 2 {
            muestras.push(ms);
        }
    }
    let config = ConfigBanco {
        semilla: SEMILLA,
        ancho: ANCHO,
        alto: ALTO,
        repeticiones: reps_lut,
        hilos,
    };
    imprimir(
        &InformeBanco::nuevo(config, "lut33_tetraedrica_paralelo", &muestras, checksum).unwrap(),
    );

    // IR: optimización + shader especializado + plan predictivo.
    let grafo = GrafoIr {
        nodos: vec![
            NodoIr {
                nombre: "fuente".into(),
                op: OpIr::Fuente,
                entradas: vec![],
            },
            NodoIr {
                nombre: "g1".into(),
                op: OpIr::Ganancia([1.0; 3]),
                entradas: vec![0],
            },
            NodoIr {
                nombre: "matriz".into(),
                op: OpIr::Matriz {
                    matriz: matriz.0,
                    desplazamiento,
                },
                entradas: vec![1],
            },
            NodoIr {
                nombre: "lut".into(),
                op: OpIr::Lut {
                    tamano: 33,
                    huella: 7,
                },
                entradas: vec![2],
            },
            NodoIr {
                nombre: "salida".into(),
                op: OpIr::Salida,
                entradas: vec![3],
            },
        ],
        salida: 4,
    };
    let (optimizado, informe) = grafo.optimizar().unwrap();
    let kernel = optimizado
        .kernels()
        .into_iter()
        .find(|k| k.clase == ClaseIr::Puntual)
        .unwrap();
    let (shader, clave) = shader_especializado(&optimizado, &kernel).unwrap();
    let mut predictor = PredictorCostos::default();
    predictor.observar(ClaseIr::Puntual, 2_000_000.0, pixeles as u64);
    let plan = predictor
        .predecir_plan(&optimizado, pixeles as u64, hilos)
        .unwrap();
    println!(
        "{{\"ir\":{},\"shader_bytes\":{},\"shader_clave\":\"{clave:016x}\",\"plan_predictivo_makespan_ms\":{:.3},\"plan_cota_ms\":{:.3}}}",
        serde_json::to_string(&informe).unwrap(),
        shader.len(),
        plan.makespan_ns as f64 / 1e6,
        plan.cota_inferior_ns as f64 / 1e6
    );
    println!(
        "{{\"telemetria\":{},\"rss_bytes\":{:?},\"cpu_proceso_ms\":{:?}}}",
        serde_json::to_string(&telemetria.resumen(1000.0 / 60.0)).unwrap(),
        rss_bytes(),
        cpu_proceso_ms()
    );
}
