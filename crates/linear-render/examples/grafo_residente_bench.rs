//! Medición del grafo residente: CPU nodo a nodo contra programa
//! fusionado (una pasada) y, si hay adaptador, despacho GPU residente.
//! Uso: cargo run --release -p douno-linear-render [--features gpu]
//!        --example grafo_residente_bench
use douno_linear_render::compositor::{Blend, Pixel};
use douno_linear_render::residencia::{Grafo, Look, Matriz, Nodo, Rango, Senal, Transferencia};
use std::time::Instant;

fn senal() -> Senal {
    Senal {
        bits: 10,
        matriz: Matriz::Bt709,
        rango: Rango::Limitado,
        transferencia: Transferencia::Bt709,
    }
}

fn grafo() -> Grafo {
    Grafo {
        entrada: senal(),
        salida: senal(),
        nodos: vec![
            Nodo::Exposicion { ev: 0.4 },
            Nodo::Look {
                look: Look {
                    exposicion_ev: 0.1,
                    contraste: 1.08,
                    saturacion: 1.12,
                    tinte: [1.02, 1.0, 0.97],
                },
            },
            Nodo::Mezcla {
                color: [0.2, 0.1, 0.05],
                alfa: 0.15,
                modo: Blend::Overlay,
            },
            Nodo::Exposicion { ev: -0.2 },
            Nodo::Aces { exposicion_ev: 0.3 },
            Nodo::Look {
                look: Look {
                    exposicion_ev: 0.0,
                    contraste: 0.95,
                    saturacion: 0.9,
                    tinte: [1.0; 3],
                },
            },
            Nodo::Mezcla {
                color: [0.05, 0.05, 0.1],
                alfa: 0.1,
                modo: Blend::Screen,
            },
            Nodo::Exposicion { ev: 0.15 },
        ],
    }
}

fn mediana(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn main() {
    let (w, h) = (1920usize, 1080usize);
    let base: Vec<Pixel> = (0..w * h)
        .map(|i| {
            Pixel::from_straight(
                [
                    (i % 251) as f32 / 251.0,
                    (i % 173) as f32 / 173.0,
                    (i % 97) as f32 / 97.0,
                ],
                1.0,
            )
        })
        .collect();
    let g = grafo();
    let mut tiempos = Vec::new();
    let mut referencia = base.clone();
    for i in 0..15 {
        let mut px = base.clone();
        let (mut gw, mut gh) = (w, h);
        let t = Instant::now();
        g.ejecutar_cpu(&mut px, &mut gw, &mut gh).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        if i >= 3 {
            tiempos.push(ms);
        }
        referencia = px;
    }
    println!(
        "cpu_nodo_a_nodo nodos={} pixeles={} mediana_ms={:.3}",
        g.nodos.len(),
        w * h,
        mediana(tiempos)
    );
    // CPU fusionada: un programa, una pasada (ruta universal).
    {
        let mut backend = douno_linear_render::gpu::Backend::cpu();
        let mut tiempos = Vec::new();
        let mut max_error = 0f32;
        for i in 0..15 {
            let mut px = base.clone();
            let (mut gw, mut gh) = (w, h);
            let t = Instant::now();
            let informe = g
                .ejecutar_residente(&mut px, &mut gw, &mut gh, &mut backend)
                .unwrap();
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            if i >= 3 {
                tiempos.push(ms);
            }
            if i == 0 {
                println!("cpu_fusionada informe={informe:?}");
                for (a, c) in px.iter().zip(&referencia) {
                    for k in 0..3 {
                        max_error = max_error.max((a.rgb[k] - c.rgb[k]).abs());
                    }
                }
            }
        }
        println!(
            "cpu_fusionada mediana_ms={:.3} max_abs_error={max_error:e}",
            mediana(tiempos)
        );
    }
    std::hint::black_box(&referencia);
    #[cfg(feature = "gpu")]
    {
        use douno_linear_render::gpu::Backend;
        use douno_linear_render::tiles::Provider;
        match Backend::new(Provider::Auto, w * h) {
            Ok(mut b) => {
                println!(
                    "adaptador_fisico={:?} habilitado={}",
                    b.physical_adapter(),
                    b.enabled()
                );
                if b.enabled() {
                    let mut tiempos = Vec::new();
                    let mut max_error = 0f32;
                    for i in 0..15 {
                        let mut px = base.clone();
                        let (mut gw, mut gh) = (w, h);
                        let antes = b.dispatches;
                        let t = Instant::now();
                        let informe = g
                            .ejecutar_residente(&mut px, &mut gw, &mut gh, &mut b)
                            .unwrap();
                        let ms = t.elapsed().as_secs_f64() * 1000.0;
                        if i >= 3 {
                            tiempos.push(ms);
                        }
                        if i == 0 {
                            println!(
                                "gpu_residente despachos={} envios={} informe={informe:?}",
                                b.dispatches - antes,
                                b.submits
                            );
                            for (a, c) in px.iter().zip(&referencia) {
                                for k in 0..3 {
                                    max_error = max_error.max((a.rgb[k] - c.rgb[k]).abs());
                                }
                            }
                        }
                    }
                    println!(
                        "gpu_residente mediana_ms={:.3} max_abs_error={max_error:e}",
                        mediana(tiempos)
                    );
                }
            }
            Err(e) => println!("sin adaptador: {e}"),
        }
    }
}
