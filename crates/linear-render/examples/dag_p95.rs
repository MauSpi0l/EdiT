//! Medición p95 del DAG único: specs+invalidación y render
//! preview (incremental ROI) vs export (cuadro entero) sobre
//! corpus sintético 320x180. Uso:
//! `cargo run --locked --release -p douno-linear-render --example dag_p95`
use douno_linear_render::compositor::Pixel;
use douno_linear_render::nodal::incremental::{Options, Rect, Session};
use douno_linear_render::nodal::{self, Graph, invalidate, required_regions};
use douno_linear_render::tiles::Provider;
use std::collections::BTreeMap;
use std::time::Instant;

fn p95(mut samples: Vec<f64>) -> (f64, f64) {
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = samples[samples.len() / 2];
    let idx = ((samples.len() as f64) * 0.95).ceil() as usize - 1;
    (median, samples[idx.min(samples.len() - 1)])
}

fn main() {
    let g: Graph = serde_json::from_value(serde_json::json!({
        "schema":1,"width":320,"height":180,"domain":"linear709","output":"out",
        "nodes":[
            {"id":"src","op":"source","source":"a"},
            {"id":"bg","op":"solid","rgb":[0.1,0.2,0.3],"alpha":1.0},
            {"id":"shift","op":"translate","input":"src","offset":[0.037,-0.081]},
            {"id":"shape","op":"shape","mask":{"shape":"ellipse","center":[0.5,0.5],"size":[0.8,0.6],"feather":0.2}},
            {"id":"mix","op":"mix","a":"shift","b":"bg","weight":0.25},
            {"id":"out","op":"merge","background":"bg","foreground":"mix","mask":"shape","opacity":0.6}
        ]
    }))
    .unwrap();
    let sources = BTreeMap::from([(
        "a".to_string(),
        (0..320 * 180)
            .map(|i| Pixel::from_straight([i as f32 / 1000.0, (i % 97) as f32 / 97.0, 0.3], 0.7))
            .collect::<Vec<_>>(),
    )]);
    let roi = Rect {
        x: 100,
        y: 60,
        w: 64,
        h: 64,
    };
    let reps = 30;

    let mut spec_us = Vec::new();
    for _ in 0..reps {
        let t = Instant::now();
        let specs = g.node_specs(0).unwrap();
        let inv = invalidate(&specs, &["src"], roi, g.width, g.height).unwrap();
        let needed = required_regions(&specs, "out", roi, g.width, g.height);
        std::hint::black_box((inv.dirty.len(), needed.len()));
        spec_us.push(t.elapsed().as_secs_f64() * 1e6);
    }
    let (med, p) = p95(spec_us);
    println!("specs+invalidate+required_regions: mediana {med:.1} us, p95 {p:.1} us ({reps} reps)");

    let mut session = Session::new(Options {
        tile: 64,
        workers: 2,
        cache_bytes: 16 * 1024 * 1024,
        pixel_budget_bytes: 256 * 1024 * 1024,
        provider: Provider::Cpu,
    })
    .unwrap();
    let full = Rect {
        x: 0,
        y: 0,
        w: g.width,
        h: g.height,
    };
    // Calentamiento (caché fría fuera de la medición).
    let _ = session.render(&g, 0, full, &sources, &|| false).unwrap();
    let _ = nodal::render(&g, 0, &sources, 256 * 1024 * 1024, &|| false).unwrap();

    let mut preview_ms = Vec::new();
    for frame in 0..reps {
        let t = Instant::now();
        let (px, _) = session
            .render(&g, frame as u64, full, &sources, &|| false)
            .unwrap();
        std::hint::black_box(px.len());
        preview_ms.push(t.elapsed().as_secs_f64() * 1e3);
    }
    let (med, p) = p95(preview_ms);
    println!("preview incremental 320x180: mediana {med:.3} ms, p95 {p:.3} ms ({reps} reps)");

    let mut export_ms = Vec::new();
    for frame in 0..reps {
        let t = Instant::now();
        let (px, _) =
            nodal::render(&g, frame as u64, &sources, 256 * 1024 * 1024, &|| false).unwrap();
        std::hint::black_box(px.len());
        export_ms.push(t.elapsed().as_secs_f64() * 1e3);
    }
    let (med, p) = p95(export_ms);
    println!("export cuadro entero 320x180: mediana {med:.3} ms, p95 {p:.3} ms ({reps} reps)");
}
