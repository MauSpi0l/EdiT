//! Banco 10× de las capacidades nuevas (segunda ola, paquete 3), siguiendo
//! el patrón de `edit-bench`: entradas sintéticas deterministas, tiempo de
//! CPU (no de pared: en máquina compartida el de pared mide vecinos),
//! mediana/p95 y gates numéricos con `--gate`.
//!
//! Capacidades medidas a 1× y 10×:
//! - limpieza de audio por bloques (`Cleanup::dialogue`, 3 s → 30 s);
//! - análisis de referencia (60 → 600 frames 160×90 a 10 fps);
//! - propuesta de corrientes (`proponer_todo`, 1 min → 10 min sintéticos);
//! - tracking NCC subpíxel (30 → 300 frames 320×180).
//!
//! Gates declarados: ratio p95(10×)/p95(1×) ≤ 15 por capacidad (lineal
//! sería 10; el margen absorbe ruido de máquina compartida, no un cambio
//! de complejidad) y techos absolutos p95 a 10× como regresión, no como
//! promesa de producto.
//!
//! Uso: `cargo run --release -j2 -p douno-export --example bench_10x -- --gate`

use std::hint::black_box;
use std::time::Instant;

use douno_corrientes::entrega::Destino;
use douno_corrientes::flujo::{Estado, proponer_todo, sintetico};
use douno_corrientes::geodesica::Pesos;
use douno_linear_render::tracking::{TrackParams, track_sequence};
use douno_studio::Runner;
use douno_studio::audio_cleanup::{Cleanup, clean};
use douno_style_reference::{
    AnalyzeConfig, AudioSignal, Frame, Rational, VideoSignal, analyze_reference,
};

const GATE_RATIO: f64 = 15.0;

struct Medicion {
    capacidad: &'static str,
    unidad_1x: &'static str,
    mediana_1x: f64,
    p95_1x: f64,
    mediana_10x: f64,
    p95_10x: f64,
    techo_10x_ms: f64,
    detalle: String,
}

impl Medicion {
    fn ratio(&self) -> f64 {
        if self.p95_1x > 0.0 {
            self.p95_10x / self.p95_1x
        } else {
            f64::INFINITY
        }
    }
    fn pasa(&self) -> bool {
        self.ratio() <= GATE_RATIO && self.p95_10x <= self.techo_10x_ms
    }
}

/// Tiempo de CPU del proceso en ms (Linux `/proc/self/stat`, 100 ticks/s),
/// como en edit-bench; cae a tiempo de pared fuera de Linux.
fn cpu_ms() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let after_comm = stat.rsplit(')').next()?;
    let fields: Vec<&str> = after_comm.split_whitespace().collect();
    let utime: f64 = fields.get(11)?.parse().ok()?;
    let stime: f64 = fields.get(12)?.parse().ok()?;
    Some((utime + stime) * 10.0)
}

/// Mediana y p95 en ms por ejecución; `repeats` repeticiones internas por
/// muestra porque la resolución del tiempo de CPU es un tick (10 ms).
fn medir(iteraciones: usize, repeats: usize, mut f: impl FnMut()) -> (f64, f64) {
    f(); // calentamiento
    let mut tiempos = Vec::with_capacity(iteraciones);
    for _ in 0..iteraciones {
        let cpu0 = cpu_ms();
        let pared0 = Instant::now();
        for _ in 0..repeats {
            f();
        }
        let ms = match (cpu0, cpu_ms()) {
            (Some(a), Some(b)) if b >= a => b - a,
            _ => pared0.elapsed().as_secs_f64() * 1000.0,
        };
        tiempos.push(ms / repeats as f64);
    }
    tiempos.sort_by(f64::total_cmp);
    let mediana = tiempos[tiempos.len() / 2];
    let p95 = tiempos[((tiempos.len() as f64 * 0.95) as usize).min(tiempos.len() - 1)];
    (mediana, p95)
}

/// PCM estéreo sintético: ráfagas tipo voz + hum 50 Hz + ruido determinista.
fn pcm_sintetico(segundos: usize) -> Vec<[f32; 2]> {
    let mut s: u32 = 42;
    let mut ruido = move || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s as f32 / u32::MAX as f32 - 0.5) * 0.02
    };
    (0..segundos * 48_000)
        .map(|i| {
            let t = i as f64 / 48_000.0;
            let rafaga = if t < 1.0 || (t - 1.0) % 2.25 >= 1.5 {
                0.0
            } else {
                0.35
            };
            let voz = rafaga * (2.0 * std::f64::consts::PI * 180.0 * t).sin();
            let hum = 0.03 * (2.0 * std::f64::consts::PI * 50.0 * t).sin();
            let v = (voz + hum) as f32 + ruido();
            [v, v]
        })
        .collect()
}

/// Frames RGB24 160×90 con cortes cada 20 frames y gradiente móvil.
fn frames_referencia(n: usize) -> Vec<Vec<u8>> {
    (0..n)
        .map(|f| {
            let plano = ((f / 20) % 6) as u8;
            let base: [u8; 3] = if plano.is_multiple_of(2) { [200, 40, 40] } else { [40, 40, 200] };
            let mut frame = Vec::with_capacity(160 * 90 * 3);
            for y in 0..90usize {
                for x in 0..160usize {
                    let g = (x % 160) as u8 / 4;
                    frame.extend_from_slice(&[
                        base[0].saturating_add(g),
                        base[1].saturating_add((y / 3) as u8),
                        base[2],
                    ]);
                }
            }
            frame
        })
        .collect()
}

/// Frames grises 320×180 con un parche texturizado que se mueve 1 px/frame.
fn frames_tracking(n: usize) -> Vec<Vec<u8>> {
    (0..n)
        .map(|f| {
            let mut frame = vec![30u8; 320 * 180];
            let (cx, cy) = (40 + f / 2, 90usize); // 0,5 px/frame, sin saltos
            for dy in -10isize..=10 {
                for dx in -10isize..=10 {
                    let x = (cx as isize + dx) as usize;
                    let y = (cy as isize + dy) as usize;
                    let h = (dx * 73 + dy * 149 + dx * dy * 31).rem_euclid(110);
                    frame[y * 320 + x] = 110 + h as u8;
                }
            }
            frame
        })
        .collect()
}

fn main() {
    let gate = std::env::args().any(|a| a == "--gate");
    let runner = Runner::default();
    let mut resultados = Vec::new();

    // --- Limpieza por bloques: 3 s -> 30 s (máximo del excerpt). ---
    let pcm_1x = pcm_sintetico(3);
    let pcm_10x = pcm_sintetico(30);
    let limpieza = Cleanup::dialogue();
    let (salida, informe) = clean(&pcm_1x, Some(&pcm_1x[..36_000]), &limpieza, &runner).unwrap();
    assert_eq!(salida.len(), pcm_1x.len());
    let detalle = format!(
        "LUFS {:.2} -> {:.2}, {} etapas",
        informe.before.integrated_lufs.unwrap_or(f64::NAN),
        informe.after.integrated_lufs.unwrap_or(f64::NAN),
        informe.stages.len()
    );
    let (m1, p1) = medir(5, 1, || {
        black_box(
            clean(
                black_box(&pcm_1x),
                Some(&pcm_1x[..36_000]),
                &limpieza,
                &runner,
            )
            .unwrap(),
        );
    });
    let (m10, p10) = medir(3, 1, || {
        black_box(
            clean(
                black_box(&pcm_10x),
                Some(&pcm_10x[..36_000]),
                &limpieza,
                &runner,
            )
            .unwrap(),
        );
    });
    resultados.push(Medicion {
        capacidad: "limpieza_bloques",
        unidad_1x: "3 s -> 30 s estéreo 48 kHz",
        mediana_1x: m1,
        p95_1x: p1,
        mediana_10x: m10,
        p95_10x: p10,
        techo_10x_ms: 20_000.0,
        detalle,
    });

    // --- Análisis de referencia: 60 -> 600 frames. ---
    let frames_1x = frames_referencia(60);
    let frames_10x = frames_referencia(600);
    let analizar = |frames: &[Vec<u8>]| {
        let fr: Vec<Frame> = frames.iter().map(|f| Frame { rgb: f }).collect();
        let video = VideoSignal {
            width: 160,
            height: 90,
            fps: Rational::new(10, 1),
            frames: &fr,
        };
        let pcm: Vec<f32> = vec![0.05; 48_000];
        let audio = AudioSignal {
            sample_rate: 48_000,
            channels: 1,
            pcm: &pcm,
        };
        analyze_reference(&video, Some(&audio), &AnalyzeConfig::default()).unwrap()
    };
    let analisis = analizar(&frames_10x);
    let detalle = format!("{} planos en 600 frames", analisis.shots.len());
    let (m1, p1) = medir(7, 5, || {
        black_box(analizar(black_box(&frames_1x)));
    });
    let (m10, p10) = medir(7, 1, || {
        black_box(analizar(black_box(&frames_10x)));
    });
    resultados.push(Medicion {
        capacidad: "analisis_referencia",
        unidad_1x: "60 -> 600 frames 160x90",
        mediana_1x: m1,
        p95_1x: p1,
        mediana_10x: m10,
        p95_10x: p10,
        techo_10x_ms: 5_000.0,
        detalle,
    });

    // --- Propuesta de corrientes: 1 min -> 10 min sintéticos. ---
    let (ref_1x, mat_1x) = sintetico(1);
    let (ref_10x, mat_10x) = sintetico(10);
    let proponer = |r: &_, m: &_| {
        proponer_todo(
            r,
            m,
            Destino::Horizontal,
            &Pesos::default(),
            &Estado::default(),
        )
        .unwrap()
    };
    let propuesta = proponer(&ref_10x, &mat_10x);
    let detalle = format!(
        "{} cortes, DPM {:.3} a 10x",
        propuesta.geodesica.datos.cortes.len(),
        propuesta.dpm.dpm
    );
    let (m1, p1) = medir(7, 1000, || {
        black_box(proponer(black_box(&ref_1x), black_box(&mat_1x)));
    });
    let (m10, p10) = medir(7, 100, || {
        black_box(proponer(black_box(&ref_10x), black_box(&mat_10x)));
    });
    resultados.push(Medicion {
        capacidad: "propuesta_corrientes",
        unidad_1x: "1 min -> 10 min sintéticos",
        mediana_1x: m1,
        p95_1x: p1,
        mediana_10x: m10,
        p95_10x: p10,
        techo_10x_ms: 1_000.0,
        detalle,
    });

    // --- Tracking NCC subpíxel: 30 -> 300 frames. ---
    let track_1x = frames_tracking(30);
    let track_10x = frames_tracking(300);
    let params = TrackParams::default();
    let pasos = track_sequence(&track_10x, 320, 180, [40.0, 90.0], &params).unwrap();
    let aceptados = pasos.iter().filter(|p| p.accepted).count();
    let detalle = format!("{aceptados}/{} pasos aceptados a 10x", pasos.len());
    let (m1, p1) = medir(7, 20, || {
        black_box(track_sequence(black_box(&track_1x), 320, 180, [40.0, 90.0], &params).unwrap());
    });
    let (m10, p10) = medir(7, 2, || {
        black_box(track_sequence(black_box(&track_10x), 320, 180, [40.0, 90.0], &params).unwrap());
    });
    resultados.push(Medicion {
        capacidad: "tracking_ncc",
        unidad_1x: "30 -> 300 frames 320x180",
        mediana_1x: m1,
        p95_1x: p1,
        mediana_10x: m10,
        p95_10x: p10,
        techo_10x_ms: 5_000.0,
        detalle,
    });

    println!(
        "{:<22} {:<28} {:>10} {:>10} {:>10} {:>10} {:>7} {:>9}  detalle",
        "capacidad",
        "unidad 1x->10x",
        "med 1x ms",
        "p95 1x",
        "med 10x",
        "p95 10x",
        "ratio",
        "techo"
    );
    let mut fallos = 0;
    for r in &resultados {
        let estado = if r.pasa() {
            "ok"
        } else {
            fallos += 1;
            "OVER GATE"
        };
        println!(
            "{:<22} {:<28} {:>10.2} {:>10.2} {:>10.2} {:>10.2} {:>6.2}x {:>9.0}  [{}] {}",
            r.capacidad,
            r.unidad_1x,
            r.mediana_1x,
            r.p95_1x,
            r.mediana_10x,
            r.p95_10x,
            r.ratio(),
            r.techo_10x_ms,
            estado,
            r.detalle
        );
    }
    println!(
        "gate de escalado declarado: ratio p95(10x)/p95(1x) <= {GATE_RATIO:.0}x por capacidad"
    );
    if gate && fallos > 0 {
        eprintln!("bench_10x: {fallos} capacidad(es) sobre el gate");
        std::process::exit(1);
    }
}
