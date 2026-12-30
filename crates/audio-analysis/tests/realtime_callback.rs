//! Medición de la ruta caliente: el callback por bloques no asigna memoria
//! (contador global de asignaciones) y su coste por bloque se mide contra
//! el periodo real del bloque. Sin dispositivo de audio en este entorno:
//! la certificación de hardware queda NOT_MEASURED (ver realtime_pdc.rs).
use douno_audio_analysis::loudness::ChannelLayout;
use douno_audio_analysis::realtime::{
    AutomationCurve, AutomationPoint, BiquadNode, BusGraphBuilder, CurveShape, DelayNode, SendTap,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

struct Counting;
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

#[test]
fn callback_sin_asignacion_y_coste_por_bloque() {
    // Grafo representativo: 4 buses estéreo con inserts (delay con
    // latencia + biquad), sends con compensación PDC y fader automatizado.
    let mut b = BusGraphBuilder::new(48_000, 512);
    let master = b.add_bus("master", ChannelLayout::Stereo).unwrap();
    let mut inputs = Vec::new();
    for i in 0..4 {
        let bus = b
            .add_bus(&format!("bus{i}"), ChannelLayout::Stereo)
            .unwrap();
        b.add_insert(bus, Box::new(DelayNode::new(64 * i, 2)))
            .unwrap();
        b.add_insert(
            bus,
            Box::new(BiquadNode::peaking(2_000.0, 0.9, 3.0, 2, 48_000).unwrap()),
        )
        .unwrap();
        b.set_fader(
            bus,
            AutomationCurve::new(vec![
                AutomationPoint {
                    sample: 0,
                    value: 0.8,
                    shape: CurveShape::Linear,
                },
                AutomationPoint {
                    sample: 480_000,
                    value: 1.0,
                    shape: CurveShape::Linear,
                },
            ])
            .unwrap(),
        )
        .unwrap();
        b.add_send(bus, master, 0.5, SendTap::PostFader).unwrap();
        inputs.push(bus);
    }
    b.set_master(master).unwrap();
    let mut g = b.compile().unwrap();
    assert_eq!(g.latency_samples(), 192);

    let block: Vec<f32> = (0..512 * 2)
        .map(|i| ((i as f32) * 0.03).sin() * 0.3)
        .collect();
    let run = |g: &mut douno_audio_analysis::realtime::BusGraph, at: u64| {
        g.begin_block(512).unwrap();
        for bus in &inputs {
            g.write_input(*bus, &block).unwrap();
        }
        g.process(512, at).unwrap();
        std::hint::black_box(g.output());
    };
    // Calentamiento fuera de medición.
    for i in 0..50 {
        run(&mut g, i * 512);
    }
    let mut times_us = Vec::with_capacity(500);
    // Calienta también Instant y el Vec: la ventana medida es solo callback.
    for _ in 0..10 {
        let t0 = std::time::Instant::now();
        times_us.push(t0.elapsed().as_nanos() as f64 / 1_000.0);
    }
    times_us.clear();
    ALLOCATIONS.store(0, Ordering::Relaxed);
    COUNTING.store(true, Ordering::Relaxed);
    for i in 0..500u64 {
        let t0 = std::time::Instant::now();
        run(&mut g, 25_600 + i * 512);
        times_us.push(t0.elapsed().as_nanos() as f64 / 1_000.0);
    }
    COUNTING.store(false, Ordering::Relaxed);
    let allocations = ALLOCATIONS.load(Ordering::Relaxed);
    times_us.sort_by(f64::total_cmp);
    let median = times_us[times_us.len() / 2];
    let p95 = times_us[(times_us.len() as f64 * 0.95) as usize];
    let period_us = 512.0 / 48_000.0 * 1e6;
    println!(
        "callback 512f/48kHz grafo 4 buses+PDC: asignaciones={allocations} \
         mediana={median:.1}us p95={p95:.1}us periodo_bloque={period_us:.0}us \
         carga_p95={:.2}%",
        p95 / period_us * 100.0
    );
    assert_eq!(allocations, 0, "la ruta caliente no debe asignar");
    // Presupuesto medido en esta máquina (no certificación de hardware):
    // mediana por debajo del 25% del periodo siempre; en release también
    // el p95. En debug con CPU compartida el p95 refleja la contención del
    // entorno, no el coste del callback, y se reporta sin maquillar.
    assert!(
        median < period_us * 0.25,
        "mediana {median}us vs periodo {period_us}us"
    );
    if !cfg!(debug_assertions) {
        assert!(
            p95 < period_us * 0.25,
            "p95 {p95}us vs periodo {period_us}us"
        );
    }
}
