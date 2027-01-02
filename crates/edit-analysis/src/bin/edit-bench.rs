//! Own measurement harness for edit-analysis hot operations.
//! No criterion, no network: deterministic synthetic inputs, wall-clock
//! timing, median/p95 reported, numeric gates with `--gate`.
//!
//! Usage: `cargo run --release -p douno-edit-analysis --bin edit-bench [-- --gate]`
//! Gates are regression ceilings for a shared CI-class machine, not
//! product promises; see docs/EDIT-ANALYSIS-PERFORMANCE.md.

use douno_edit_analysis::multicam::{sync_pair, SyncConfig};
use douno_edit_analysis::proposal::{summarize, Proposal};
use douno_edit_analysis::proxy_lod::{downscale_luma_box, plan_proxy, ProxyRequest};
use douno_edit_analysis::scenes::{detect_scenes, evaluate, LumaFrame, SceneConfig};
use std::hint::black_box;
use std::time::Instant;

struct Measurement {
    name: &'static str,
    unit: &'static str,
    median_ms: f64,
    p95_ms: f64,
    gate_p95_ms: f64,
    detail: String,
}

/// Process CPU time in ms (Linux `/proc/self/stat`, utime+stime at
/// 100 ticks/s). CPU time, not wall time: on a shared machine wall time
/// mostly measures neighbours. Falls back to wall time elsewhere.
fn cpu_ms() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // Fields after the parenthesised comm: utime is field 14, stime 15.
    let after_comm = stat.rsplit(')').next()?;
    let fields: Vec<&str> = after_comm.split_whitespace().collect();
    let utime: f64 = fields.get(11)?.parse().ok()?;
    let stime: f64 = fields.get(12)?.parse().ok()?;
    Some((utime + stime) * 10.0)
}

fn measure(
    name: &'static str,
    unit: &'static str,
    iterations: usize,
    // Inner repetitions per sample, divided out: CPU-time resolution is
    // one tick (10 ms), so fast operations repeat to measure honestly.
    repeats: usize,
    gate_p95_ms: f64,
    detail: String,
    mut f: impl FnMut(),
) -> Measurement {
    f(); // warmup
    let mut times: Vec<f64> = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let cpu_start = cpu_ms();
        let wall_start = Instant::now();
        for _ in 0..repeats {
            f();
        }
        let elapsed = match (cpu_start, cpu_ms()) {
            (Some(a), Some(b)) if b >= a => b - a,
            _ => wall_start.elapsed().as_secs_f64() * 1000.0,
        };
        times.push(elapsed / repeats as f64);
    }
    times.sort_by(f64::total_cmp);
    let median_ms = times[times.len() / 2];
    let p95_ms = times[((times.len() as f64 * 0.95) as usize).min(times.len() - 1)];
    Measurement {
        name,
        unit,
        median_ms,
        p95_ms,
        gate_p95_ms,
        detail,
    }
}

fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed.max(1);
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s as f32 / u32::MAX as f32 - 0.5) * 0.8
        })
        .collect()
}

fn main() {
    let gate_mode = std::env::args().any(|a| a == "--gate");
    let mut results: Vec<Measurement> = Vec::new();

    // --- Multicam direct PCM: 10k samples, ±4000 lag search. ---
    let base = noise(30_000, 12345);
    let reference = &base[2_000..12_000];
    let target = &base[267..12_267];
    let cfg = SyncConfig {
        max_lag_samples: 4_000,
        ..SyncConfig::default()
    };
    let sync = sync_pair(reference, target, &cfg)
        .payload
        .expect("bench sync must propose");
    assert_eq!(
        sync.offset_samples, 1_733,
        "bench sync offset must be exact"
    );
    results.push(measure(
        "multicam_direct_pcm",
        "pair (10k samples, ±4000 lag)",
        15,
        1,
        100.0,
        format!(
            "offset {} samples, error 0, score {:.4}",
            sync.offset_samples, sync.score
        ),
        || {
            black_box(sync_pair(black_box(reference), black_box(target), &cfg));
        },
    ));

    // --- Multicam envelope+PCM: 200k samples, ±96000 lag search. ---
    let carrier = noise(400_000, 2026);
    let am: Vec<f32> = carrier
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let burst = if (i / 9_600) % 3 == 0 { 1.0 } else { 0.05 };
            let swell = 0.5 + 0.5 * (i as f32 * std::f32::consts::TAU / 57_600.0).sin();
            v * burst * swell
        })
        .collect();
    let reference = &am[100_000..300_000];
    let target = &am[100_000 - 54_321..300_000 - 54_321];
    let cfg = SyncConfig {
        max_lag_samples: 96_000,
        ..SyncConfig::default()
    };
    let sync = sync_pair(reference, target, &cfg)
        .payload
        .expect("bench envelope sync must propose");
    assert_eq!(
        sync.offset_samples, 54_321,
        "bench envelope offset must be exact"
    );
    results.push(measure(
        "multicam_envelope_pcm",
        "pair (200k samples, ±96000 lag)",
        15,
        1,
        100.0,
        format!(
            "offset {} samples, error 0, method {}",
            sync.offset_samples, sync.method
        ),
        || {
            black_box(sync_pair(black_box(reference), black_box(target), &cfg));
        },
    ));

    // --- Scene detection, small frames (analysis resolution). ---
    let (w, h) = (96usize, 54usize);
    let mut owned: Vec<Vec<u8>> = Vec::new();
    for (scene, base_level) in [30u8, 200, 110, 45].iter().enumerate() {
        for f in 0..150 {
            let jitter = ((f * 7 + scene * 3) % 5) as i16 - 2;
            owned.push(
                (0..w * h)
                    .map(|i| {
                        (*base_level as i16 + ((i % w) as i16 * 30) / w as i16 + jitter)
                            .clamp(0, 255) as u8
                    })
                    .collect(),
            );
        }
    }
    let frames: Vec<LumaFrame<'_>> = owned
        .iter()
        .map(|luma| LumaFrame {
            width: w,
            height: h,
            luma,
        })
        .collect();
    let report = detect_scenes(&frames, &SceneConfig::default())
        .payload
        .unwrap();
    let detected: Vec<usize> = report
        .cuts
        .iter()
        .map(|c| c.payload.as_ref().unwrap().frame_index)
        .collect();
    let pr = evaluate(&detected, &[150, 300, 450], 1);
    results.push(measure(
        "scenes_96x54",
        "600 frames",
        15,
        10,
        40.0,
        format!(
            "cuts {:?}, precision {:.3}, recall {:.3}, threshold {:.3}",
            detected, pr.precision, pr.recall, report.threshold
        ),
        || {
            black_box(detect_scenes(black_box(&frames), &SceneConfig::default()));
        },
    ));

    // --- Scene detection, 1080p luma. ---
    let (w, h) = (1920usize, 1080usize);
    let mut owned: Vec<Vec<u8>> = Vec::new();
    for base_level in [40u8, 190] {
        for _ in 0..15 {
            owned.push(
                (0..w * h)
                    .map(|i| (base_level as usize + (i % w) * 20 / w).min(255) as u8)
                    .collect(),
            );
        }
    }
    let frames: Vec<LumaFrame<'_>> = owned
        .iter()
        .map(|luma| LumaFrame {
            width: w,
            height: h,
            luma,
        })
        .collect();
    let report = detect_scenes(&frames, &SceneConfig::default())
        .payload
        .unwrap();
    let detected: Vec<usize> = report
        .cuts
        .iter()
        .map(|c| c.payload.as_ref().unwrap().frame_index)
        .collect();
    results.push(measure(
        "scenes_1920x1080",
        "30 frames",
        7,
        1,
        1_000.0,
        format!("cuts {:?} (truth [15])", detected),
        || {
            black_box(detect_scenes(black_box(&frames), &SceneConfig::default()));
        },
    ));
    drop(frames);
    drop(owned);

    // --- Proxy plan + downscale primitive. ---
    let request = ProxyRequest {
        source_width: 3840,
        source_height: 2160,
        frames: 18_000,
        disk_budget_bytes: 8 * 1024 * 1024 * 1024,
        preview_max_side: 960,
        bytes_per_pixel: 0.5,
        decode_ms_per_megapixel: 8.0,
        target_frame_ms: 33.3,
    };
    let plan = plan_proxy(&request).payload.unwrap();
    results.push(measure(
        "proxy_plan",
        "10000 plans",
        15,
        10,
        30.0,
        format!("plan {}x{} side {}", plan.width, plan.height, plan.side),
        || {
            for _ in 0..10_000 {
                black_box(plan_proxy(black_box(&request)));
            }
        },
    ));

    let src: Vec<u8> = (0..3840 * 2160).map(|i| (i % 251) as u8).collect();
    results.push(measure(
        "downscale_4k_to_960x540",
        "frame",
        15,
        10,
        40.0,
        "box filter, integer accumulation".into(),
        || {
            black_box(downscale_luma_box(black_box(&src), 3840, 2160, 960, 540));
        },
    ));

    // --- Proposal batch summary (review burden / DPM accounting). ---
    let batch: Vec<Proposal<i64>> = (0..10_000)
        .map(|i| {
            if i % 10 == 0 {
                Proposal::abstain(
                    douno_edit_analysis::proposal::Reason::new("silence", "bench"),
                    vec![],
                )
            } else {
                Proposal::propose(i, 0.9, vec![])
            }
        })
        .collect();
    let summary = summarize(batch.iter(), 0.5);
    results.push(measure(
        "proposal_summarize",
        "10000 proposals",
        15,
        100,
        10.0,
        format!("review_items {} of {}", summary.review_items, summary.total),
        || {
            black_box(summarize(black_box(batch.iter()), 0.5));
        },
    ));

    println!(
        "{:<26} {:<34} {:>10} {:>10} {:>10}  detail",
        "operation", "unit", "median ms", "p95 ms", "gate ms"
    );
    let mut failures = 0;
    for r in &results {
        let status = if r.p95_ms <= r.gate_p95_ms {
            "ok"
        } else {
            failures += 1;
            "OVER GATE"
        };
        println!(
            "{:<26} {:<34} {:>10.3} {:>10.3} {:>10.1}  [{}] {}",
            r.name, r.unit, r.median_ms, r.p95_ms, r.gate_p95_ms, status, r.detail
        );
    }
    if gate_mode && failures > 0 {
        eprintln!("edit-bench: {failures} operation(s) over gate");
        std::process::exit(1);
    }
}
