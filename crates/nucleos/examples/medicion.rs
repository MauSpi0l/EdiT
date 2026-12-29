//! Medición antes/después de los núcleos: cada pareja compara la forma
//! ingenua (antes) con el núcleo compartido (después), mismo resultado.
//! `cargo run --release -p douno-nucleos --example medicion`

use douno_nucleos::audio::Fft;
use douno_nucleos::cache::{CacheMovimiento, clave_movimiento};
use douno_nucleos::color::Matriz3x3;
use douno_nucleos::ejecucion::{
    OpPuntual, avx2_disponible, escalar_mult, escalar_mult_escalar, fusionar_puntual,
    fusionar_puntual_baldosas, mapa_paralelo, medir,
};
use douno_nucleos::video::{Plano, convolucion_separable, lucas_kanade};
use std::hint::black_box;

fn fila(nombre: &str, antes_ms: f64, despues_ms: f64) {
    println!(
        "{nombre:<46} antes {antes_ms:9.3} ms   después {despues_ms:9.3} ms   ×{:.1}",
        antes_ms / despues_ms
    );
}

fn main() {
    println!("AVX2 disponible: {}", avx2_disponible());

    // DFT ingenua O(n²) vs FFT Cooley-Tukey O(n log n), n=4096.
    let n = 4096;
    let x: Vec<(f32, f32)> = (0..n).map(|i| ((i as f32 * 0.37).sin(), 0.0)).collect();
    let (antes, _) = medir(3, || {
        let mut out = vec![(0.0f32, 0.0f32); n];
        for (k, o) in out.iter_mut().enumerate() {
            for (j, v) in x.iter().enumerate() {
                let a = -std::f32::consts::TAU * (j * k) as f32 / n as f32;
                o.0 += v.0 * a.cos();
                o.1 += v.0 * a.sin();
            }
        }
        black_box(out)
    });
    let fft = Fft::new(n);
    let (despues, _) = medir(50, || {
        let mut y = x.clone();
        fft.forward(&mut y);
        black_box(y)
    });
    fila(
        "DFT ingenua vs FFT (4096)",
        antes.as_secs_f64() * 1e3,
        despues.as_secs_f64() * 1e3,
    );

    // Convolución 2D directa 15×15 vs separable, plano 1024×576.
    let plano = Plano::nuevo(
        1024,
        576,
        (0..1024 * 576)
            .map(|i| ((i * 31) % 251) as f32 / 251.0)
            .collect(),
    )
    .unwrap();
    let k: Vec<f32> = (0..15)
        .map(|i| (-((i as f32 - 7.0) / 4.0).powi(2)).exp())
        .collect();
    let suma: f32 = k.iter().sum();
    let k: Vec<f32> = k.iter().map(|v| v / suma).collect();
    let (antes, _) = medir(3, || {
        let mut out = Plano::ceros(1024, 576);
        for y in 0..576i64 {
            for x in 0..1024i64 {
                let mut s = 0.0;
                for j in 0..15i64 {
                    for i in 0..15i64 {
                        let cx = (x + i - 7).clamp(0, 1023) as usize;
                        let cy = (y + j - 7).clamp(0, 575) as usize;
                        s += k[i as usize] * k[j as usize] * plano.en(cx, cy);
                    }
                }
                out.datos[y as usize * 1024 + x as usize] = s;
            }
        }
        black_box(out)
    });
    let (despues, _) = medir(10, || black_box(convolucion_separable(&plano, &k, &k)));
    fila(
        "conv 2D 15×15 vs separable 1024×576",
        antes.as_secs_f64() * 1e3,
        despues.as_secs_f64() * 1e3,
    );

    // Cadena puntual: 4 pasadas vs fusión 1 pasada vs fusión+tiling+robo.
    let ops = [
        OpPuntual::Ganancia([1.2, 0.9, 1.0, 1.0]),
        OpPuntual::Matriz(Matriz3x3([
            [0.9, 0.1, 0.0],
            [0.0, 1.0, 0.1],
            [0.1, 0.0, 0.9],
        ])),
        OpPuntual::Desplazamiento([0.01, 0.0, -0.01, 0.0]),
        OpPuntual::Mezcla {
            color: [0.1, 0.1, 0.1, 1.0],
            t: 0.05,
        },
    ];
    let base: Vec<f32> = (0..1920 * 1080 * 4)
        .map(|i| ((i * 37) % 101) as f32 / 100.0)
        .collect();
    let (antes, _) = medir(5, || {
        let mut buf = base.clone();
        for op in &ops {
            fusionar_puntual(&mut buf, std::slice::from_ref(op));
        }
        black_box(buf)
    });
    let (fusion, _) = medir(5, || {
        let mut buf = base.clone();
        fusionar_puntual(&mut buf, &ops);
        black_box(buf)
    });
    fila(
        "puntual 4 pasadas vs fusión 1080p",
        antes.as_secs_f64() * 1e3,
        fusion.as_secs_f64() * 1e3,
    );
    let (paralelo, _) = medir(5, || {
        let mut buf = base.clone();
        fusionar_puntual_baldosas(&mut buf, 1920, 1080, &ops, 0);
        black_box(buf)
    });
    fila(
        "fusión vs fusión+tiling+work-stealing",
        fusion.as_secs_f64() * 1e3,
        paralelo.as_secs_f64() * 1e3,
    );

    // Escalar vs AVX2 (o fallback declarado).
    let datos: Vec<f32> = (0..4_000_000).map(|i| i as f32 * 1e-6).collect();
    let (antes, _) = medir(10, || {
        let mut d = datos.clone();
        escalar_mult_escalar(&mut d, 1.7);
        black_box(d)
    });
    let (despues, _) = medir(10, || {
        let mut d = datos.clone();
        escalar_mult(&mut d, 1.7);
        black_box(d)
    });
    fila(
        "escalar_mult escalar vs AVX2/fallback",
        antes.as_secs_f64() * 1e3,
        despues.as_secs_f64() * 1e3,
    );

    // Lucas-Kanade recalculado vs caché compartida por contenido.
    let previo = Plano::nuevo(
        640,
        360,
        (0..640 * 360)
            .map(|i| ((i % 640) as f32 * 0.05).sin() * ((i / 640) as f32 * 0.04).cos())
            .collect(),
    )
    .unwrap();
    let actual = Plano::nuevo(
        640,
        360,
        (0..640 * 360)
            .map(|i| (((i % 640) as f32 - 1.0) * 0.05).sin() * ((i / 640) as f32 * 0.04).cos())
            .collect(),
    )
    .unwrap();
    let (antes, _) = medir(5, || black_box(lucas_kanade(&previo, &actual, 4)));
    let cache: CacheMovimiento = douno_nucleos::cache::CacheCompartida::nueva(8);
    let clave = clave_movimiento(&previo, &actual, 4);
    let _ = cache.obtener_o_calcular(clave, || lucas_kanade(&previo, &actual, 4));
    let (despues, _) = medir(50, || {
        black_box(cache.obtener_o_calcular(clave, || lucas_kanade(&previo, &actual, 4)))
    });
    fila(
        "Lucas-Kanade 640×360 vs caché compartida",
        antes.as_secs_f64() * 1e3,
        despues.as_secs_f64() * 1e3,
    );
    println!(
        "caché (aciertos, fallos, entradas): {:?}",
        cache.estadisticas()
    );

    // Work stealing con carga desbalanceada vs secuencial.
    let trabajo = |i: usize| -> u64 {
        let vueltas = if i < 8 { 2_000_000 } else { 10_000 };
        let mut acc = i as u64;
        for k in 0..vueltas {
            acc = acc.wrapping_add(k).rotate_left(1);
        }
        acc
    };
    let (antes, _) = medir(3, || black_box((0..128).map(&trabajo).collect::<Vec<_>>()));
    let (despues, _) = medir(3, || black_box(mapa_paralelo(128, 0, trabajo)));
    fila(
        "desbalanceado secuencial vs work-stealing",
        antes.as_secs_f64() * 1e3,
        despues.as_secs_f64() * 1e3,
    );
}
