//! Ruta caliente de los nodos nuevos (limitador true-peak con lookahead y
//! reverb algorítmica) dentro del grafo de buses real: cero asignaciones
//! en el callback y latencia declarada compensada por PDC. Sin
//! dispositivo de audio en este entorno: certificación de hardware
//! NOT_MEASURED, como en realtime_callback.rs.
use douno_audio_analysis::loudness::ChannelLayout;
use douno_audio_analysis::realtime::{BusGraphBuilder, SendTap};
use douno_audio_analysis::reverb::{ReverbNode, ReverbParams};
use douno_audio_analysis::true_peak::{TruePeakLimiterNode, TruePeakLimiterParams};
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
fn nodos_true_peak_y_reverb_sin_asignacion_en_grafo() {
    let mut b = BusGraphBuilder::new(48_000, 512);
    let master = b.add_bus("master", ChannelLayout::Stereo).unwrap();
    let voz = b.add_bus("voz", ChannelLayout::Stereo).unwrap();
    let musica = b.add_bus("musica", ChannelLayout::Stereo).unwrap();
    // Voz: reverb (latencia 0, cola RT60) -> limitador true-peak
    // (lookahead 192 + FIR 24 = 216 de latencia declarada).
    b.add_insert(
        voz,
        Box::new(ReverbNode::new(ReverbParams::default()).unwrap()),
    )
    .unwrap();
    b.add_insert(
        voz,
        Box::new(TruePeakLimiterNode::new(TruePeakLimiterParams::default()).unwrap()),
    )
    .unwrap();
    b.add_send(voz, master, 1.0, SendTap::PostFader).unwrap();
    b.add_send(musica, master, 1.0, SendTap::PostFader).unwrap();
    b.set_master(master).unwrap();
    let mut g = b.compile().unwrap();
    // PDC: el camino de música se retarda hasta la latencia del limitador.
    assert_eq!(g.latency_samples(), 216);

    let block: Vec<f32> = (0..512 * 2)
        .map(|i| ((i as f32) * 0.05).sin() * 0.9)
        .collect();
    let run = |g: &mut douno_audio_analysis::realtime::BusGraph, at: u64| {
        g.begin_block(512).unwrap();
        g.write_input(voz, &block).unwrap();
        g.write_input(musica, &block).unwrap();
        g.process(512, at).unwrap();
        std::hint::black_box(g.output());
    };
    for i in 0..50 {
        run(&mut g, i * 512);
    }
    ALLOCATIONS.store(0, Ordering::Relaxed);
    COUNTING.store(true, Ordering::Relaxed);
    let t0 = std::time::Instant::now();
    for i in 0..500u64 {
        run(&mut g, 25_600 + i * 512);
    }
    let elapsed_us = t0.elapsed().as_nanos() as f64 / 1_000.0;
    COUNTING.store(false, Ordering::Relaxed);
    let allocations = ALLOCATIONS.load(Ordering::Relaxed);
    let per_block_us = elapsed_us / 500.0;
    let period_us = 512.0 / 48_000.0 * 1e6;
    println!(
        "callback 512f/48kHz reverb+limitador-TP+PDC: asignaciones={allocations} \
         media={per_block_us:.1}us periodo_bloque={period_us:.0}us \
         carga_media={:.2}%",
        per_block_us / period_us * 100.0
    );
    assert_eq!(allocations, 0, "la ruta caliente no debe asignar");
    // Presupuesto de coste como en realtime_callback.rs: en release la
    // media debe quedar muy por debajo del periodo; en debug con CPU
    // compartida el número refleja el entorno y se reporta sin maquillar
    // (medido en release al cerrar el paquete: ~4.4% del periodo).
    if !cfg!(debug_assertions) {
        assert!(
            per_block_us < period_us * 0.25,
            "media {per_block_us}us vs periodo {period_us}us"
        );
    }
}
