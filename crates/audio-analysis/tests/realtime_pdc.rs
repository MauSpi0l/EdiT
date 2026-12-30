//! Paquete 5 (arquitectura integral): audio por bloques, automatización por
//! muestra, buses con inserts/sends y PDC, multicanal 5.1 sin truncar y
//! loudness BS.1770 único. Oráculos analíticos, sin material externo.
use douno_audio_analysis::loudness::{ChannelLayout, LoudnessMeter, measure_interleaved};
use douno_audio_analysis::realtime::{
    AutomationCurve, AutomationPoint, BiquadNode, BusGraphBuilder, CurveShape, DelayNode, GainNode,
    HardwareCertification, SendTap,
};

fn impulse(frames: usize, channels: usize, at: usize, amp: f32) -> Vec<f32> {
    let mut x = vec![0f32; frames * channels];
    for c in 0..channels {
        x[at * channels + c] = amp;
    }
    x
}

/// Dos caminos paralelos al máster: A con insert de latencia 100, B sin
/// latencia. Con PDC el impulso debe llegar una sola vez, alineado a
/// muestra en 100 y con amplitud suma; sin PDC habría dos impulsos (0 y 100).
#[test]
fn pdc_alinea_impulso_a_muestra() {
    let mut b = BusGraphBuilder::new(48_000, 512);
    let a = b.add_bus("A", ChannelLayout::Stereo).unwrap();
    let c = b.add_bus("B", ChannelLayout::Stereo).unwrap();
    let m = b.add_bus("master", ChannelLayout::Stereo).unwrap();
    b.add_insert(a, Box::new(DelayNode::new(100, 2))).unwrap();
    b.add_send(a, m, 1.0, SendTap::PostFader).unwrap();
    b.add_send(c, m, 1.0, SendTap::PostFader).unwrap();
    b.set_master(m).unwrap();
    let mut g = b.compile().unwrap();
    assert_eq!(g.latency_samples(), 100);
    assert_eq!(g.compensation(c, m), Some(100));
    assert_eq!(g.compensation(a, m), Some(0));

    let x = impulse(512, 2, 0, 1.0);
    g.begin_block(512).unwrap();
    g.write_input(a, &x).unwrap();
    g.write_input(c, &x).unwrap();
    g.process(512, 0).unwrap();
    let out = g.output();
    for (i, frame) in out.chunks_exact(2).enumerate() {
        let expected = if i == 100 { 2.0 } else { 0.0 };
        assert_eq!(frame, [expected, expected], "muestra {i}");
    }
}

/// Buses anidados: la latencia se acumula por la cadena y el send
/// pre-insert no pasa por el insert del bus origen.
#[test]
fn buses_anidados_y_send_pre_insert() {
    let mut b = BusGraphBuilder::new(48_000, 256);
    let src = b.add_bus("src", ChannelLayout::Mono).unwrap();
    let mid = b.add_bus("mid", ChannelLayout::Mono).unwrap();
    let m = b.add_bus("master", ChannelLayout::Mono).unwrap();
    // src: insert de latencia 30; send pre-insert a master (sin esos 30)
    // y send post-fader a mid, que añade 12 más antes del máster.
    b.add_insert(src, Box::new(DelayNode::new(30, 1))).unwrap();
    b.add_insert(mid, Box::new(DelayNode::new(12, 1))).unwrap();
    b.add_send(src, mid, 1.0, SendTap::PostFader).unwrap();
    b.add_send(src, m, 0.5, SendTap::PreInsert).unwrap();
    b.add_send(mid, m, 1.0, SendTap::PostFader).unwrap();
    b.set_master(m).unwrap();
    let mut g = b.compile().unwrap();
    // Camino largo: 30+12=42. El pre-insert (0) se compensa con 42.
    assert_eq!(g.latency_samples(), 42);
    assert_eq!(g.compensation(src, m), Some(42));
    let x = impulse(256, 1, 0, 1.0);
    g.begin_block(256).unwrap();
    g.write_input(src, &x).unwrap();
    g.process(256, 0).unwrap();
    let out = g.output();
    assert_eq!(out[42], 1.5);
    assert!(out.iter().enumerate().all(|(i, v)| i == 42 || *v == 0.0));
}

/// Automatización por muestra: rampa lineal dentro de un bloque de 512,
/// exacta en cada muestra (no cuantizada a bloque), y curva smooth/hold.
#[test]
fn automatizacion_por_muestra_exacta() {
    let curve = AutomationCurve::new(vec![
        AutomationPoint {
            sample: 100,
            value: 0.0,
            shape: CurveShape::Linear,
        },
        AutomationPoint {
            sample: 200,
            value: 1.0,
            shape: CurveShape::Hold,
        },
        AutomationPoint {
            sample: 300,
            value: 0.25,
            shape: CurveShape::Smooth,
        },
        AutomationPoint {
            sample: 400,
            value: 0.75,
            shape: CurveShape::Linear,
        },
    ])
    .unwrap();
    assert_eq!(curve.value_at(0), 0.0);
    assert_eq!(curve.value_at(100), 0.0);
    assert_eq!(curve.value_at(150), 0.5);
    assert_eq!(curve.value_at(199), 0.99);
    assert_eq!(curve.value_at(200), 1.0);
    assert_eq!(curve.value_at(299), 1.0); // hold hasta 300
    assert_eq!(curve.value_at(350), 0.5); // smoothstep(0.5)=0.5 entre .25 y .75
    assert_eq!(curve.value_at(10_000), 0.75);

    // Como fader de bus sobre señal constante: la salida es la curva.
    let mut b = BusGraphBuilder::new(48_000, 512);
    let src = b.add_bus("src", ChannelLayout::Mono).unwrap();
    let m = b.add_bus("master", ChannelLayout::Mono).unwrap();
    b.set_fader(src, curve).unwrap();
    b.add_send(src, m, 1.0, SendTap::PostFader).unwrap();
    b.set_master(m).unwrap();
    let mut g = b.compile().unwrap();
    g.begin_block(512).unwrap();
    g.write_input(src, &vec![1.0f32; 512]).unwrap();
    g.process(512, 0).unwrap();
    let out = g.output();
    assert_eq!(out[150], 0.5);
    assert_eq!(out[250], 1.0);
    assert!((out[350] - 0.5).abs() < 1e-7);
    // Segundo bloque: la posición absoluta manda, no el bloque.
    g.begin_block(512).unwrap();
    g.write_input(src, &vec![1.0f32; 512]).unwrap();
    g.process(512, 512).unwrap();
    assert!(g.output().iter().all(|v| *v == 0.75));
}

/// Invariancia de tamaño de bloque: 1, 64 y 512 muestras dan salida
/// bit-idéntica con biquad + automatización + PDC.
#[test]
fn invariancia_tamano_de_bloque() {
    fn run(block: usize) -> Vec<f32> {
        let mut b = BusGraphBuilder::new(48_000, 512);
        let a = b.add_bus("A", ChannelLayout::Stereo).unwrap();
        let c = b.add_bus("B", ChannelLayout::Stereo).unwrap();
        let m = b.add_bus("master", ChannelLayout::Stereo).unwrap();
        b.add_insert(a, Box::new(DelayNode::new(37, 2))).unwrap();
        b.add_insert(
            a,
            Box::new(BiquadNode::peaking(1_000.0, 1.0, 6.0, 2, 48_000).unwrap()),
        )
        .unwrap();
        b.add_insert(
            c,
            Box::new(GainNode::new(
                AutomationCurve::new(vec![
                    AutomationPoint {
                        sample: 0,
                        value: 0.2,
                        shape: CurveShape::Linear,
                    },
                    AutomationPoint {
                        sample: 1_000,
                        value: 0.9,
                        shape: CurveShape::Linear,
                    },
                ])
                .unwrap(),
            )),
        )
        .unwrap();
        b.add_send(a, m, 1.0, SendTap::PostFader).unwrap();
        b.add_send(c, m, 1.0, SendTap::PostFader).unwrap();
        b.set_master(m).unwrap();
        let mut g = b.compile().unwrap();
        let total = 2048usize;
        let mut input = vec![0f32; total * 2];
        for i in 0..total {
            let v = ((i as f32) * 0.05).sin() * 0.5;
            input[i * 2] = v;
            input[i * 2 + 1] = -v;
        }
        let mut out = Vec::new();
        let mut at = 0usize;
        while at < total {
            let n = block.min(total - at);
            g.begin_block(n).unwrap();
            g.write_input(a, &input[at * 2..(at + n) * 2]).unwrap();
            g.write_input(c, &input[at * 2..(at + n) * 2]).unwrap();
            g.process(n, at as u64).unwrap();
            out.extend_from_slice(g.output());
            at += n;
        }
        out
    }
    let reference = run(512);
    assert_eq!(run(64), reference);
    assert_eq!(run(1), reference);
    assert_eq!(run(333), reference);
}

/// Snapshot/restore del grafo: continuar tras restaurar es bit-idéntico
/// a procesar sin interrupción (estado de inserts y líneas PDC incluido).
#[test]
fn snapshot_restore_bit_identico() {
    fn build() -> douno_audio_analysis::realtime::BusGraph {
        let mut b = BusGraphBuilder::new(48_000, 512);
        let a = b.add_bus("A", ChannelLayout::Stereo).unwrap();
        let c = b.add_bus("B", ChannelLayout::Stereo).unwrap();
        let m = b.add_bus("master", ChannelLayout::Stereo).unwrap();
        b.add_insert(a, Box::new(DelayNode::new(50, 2))).unwrap();
        b.add_insert(c, Box::new(BiquadNode::highpass(80.0, 2, 48_000).unwrap()))
            .unwrap();
        b.add_send(a, m, 1.0, SendTap::PostFader).unwrap();
        b.add_send(c, m, 1.0, SendTap::PostFader).unwrap();
        b.set_master(m).unwrap();
        b.compile().unwrap()
    }
    let input: Vec<f32> = (0..1024 * 2)
        .map(|i| ((i as f32) * 0.11).sin() * 0.4)
        .collect();
    let feed = |g: &mut douno_audio_analysis::realtime::BusGraph, from: usize| -> Vec<f32> {
        // buses 0 y 1 son las entradas A y B en orden de creación
        g.begin_block(512).unwrap();
        g.write_input(
            douno_audio_analysis::realtime::BusId(0),
            &input[from * 2..(from + 512) * 2],
        )
        .unwrap();
        g.write_input(
            douno_audio_analysis::realtime::BusId(1),
            &input[from * 2..(from + 512) * 2],
        )
        .unwrap();
        g.process(512, from as u64).unwrap();
        g.output().to_vec()
    };
    let mut g = build();
    let _ = feed(&mut g, 0);
    let snap = g.snapshot();
    let expected = feed(&mut g, 512);
    let mut g2 = build();
    let _ = feed(&mut g2, 0);
    g2.restore(&snap).unwrap();
    assert_eq!(feed(&mut g2, 512), expected);
    // Snapshot corrupto/truncado: rechazo nombrado, sin pánico.
    assert!(g2.restore(&snap[..snap.len() - 1]).is_err());
    assert!(g2.restore(&[]).is_err());
}

/// 5.1 sin truncar: cada canal conserva su amplitud por el grafo y el
/// loudness pondera L/R/C=1, Ls/Rs=1.41, LFE excluido (BS.1770).
#[test]
fn multicanal_51_sin_truncar_y_loudness_ponderado() {
    let layout = ChannelLayout::Surround51;
    assert_eq!(layout.channels(), 6);
    let mut b = BusGraphBuilder::new(48_000, 512);
    let src = b.add_bus("src", layout).unwrap();
    let m = b.add_bus("master", layout).unwrap();
    b.add_insert(
        src,
        Box::new(BiquadNode::peaking(1_000.0, 1.0, 0.0, 6, 48_000).unwrap()),
    )
    .unwrap();
    b.add_send(src, m, 1.0, SendTap::PostFader).unwrap();
    b.set_master(m).unwrap();
    let mut g = b.compile().unwrap();
    let amps = [0.1f32, 0.2, 0.3, 0.4, 0.5, 0.6];
    let mut x = vec![0f32; 512 * 6];
    for f in 0..512 {
        x[f * 6..f * 6 + 6].copy_from_slice(&amps);
    }
    g.begin_block(512).unwrap();
    g.write_input(src, &x).unwrap();
    g.process(512, 0).unwrap();
    // Peaking a 0 dB es identidad: los 6 canales llegan intactos.
    assert_eq!(g.output(), &x[..]);

    // Tono 997 Hz amplitud 0.1 en todos los canales, 3 s.
    // Estéreo conocido: -20 LUFS. 5.1: peso total 1+1+1+0+1.41+1.41=5.82
    // frente a 2 => -20 + 10*log10(5.82/2) = -15.36 LUFS. Si se truncara
    // a estéreo leería -20; si el LFE contara, -14.65.
    let tone = |channels: usize| -> Vec<f32> {
        let mut v = Vec::with_capacity(3 * 48_000 * channels);
        for i in 0..3 * 48_000 {
            let s = (0.1 * (2.0 * std::f64::consts::PI * 997.0 * i as f64 / 48_000.0).sin()) as f32;
            v.extend(std::iter::repeat_n(s, channels));
        }
        v
    };
    let stereo = measure_interleaved(&tone(2), ChannelLayout::Stereo).unwrap();
    assert!(
        (stereo.integrated_lufs.unwrap() + 20.0).abs() < 0.15,
        "{stereo:?}"
    );
    let surround = measure_interleaved(&tone(6), layout).unwrap();
    let got = surround.integrated_lufs.unwrap();
    assert!(
        (got + 15.36).abs() < 0.15,
        "5.1 {got} LUFS, esperado -15.36"
    );
    // Solo LFE: excluido de BS.1770 => sin loudness integrado.
    let mut lfe = vec![0f32; 3 * 48_000 * 6];
    for i in 0..3 * 48_000 {
        lfe[i * 6 + 3] =
            (0.5 * (2.0 * std::f64::consts::PI * 60.0 * i as f64 / 48_000.0).sin()) as f32;
    }
    assert!(
        measure_interleaved(&lfe, layout)
            .unwrap()
            .integrated_lufs
            .is_none()
    );
    // Streaming por bloques = medida de una pasada, bit a bit.
    let x = tone(6);
    let mut meter = LoudnessMeter::new(layout);
    for chunk in x.chunks(4093 * 6) {
        meter.feed(chunk).unwrap();
    }
    assert_eq!(meter.finish(), surround);
    // Longitud no múltiplo de canales: rechazo, no truncado.
    assert!(measure_interleaved(&[0.1, 0.2, 0.3], layout).is_err());
}

/// Errores de grafo: ciclo, canales incompatibles, bloque demasiado
/// grande y curva inválida se rechazan sin pánico.
#[test]
fn errores_de_grafo_fail_closed() {
    let mut b = BusGraphBuilder::new(48_000, 512);
    let a = b.add_bus("A", ChannelLayout::Stereo).unwrap();
    let c = b.add_bus("B", ChannelLayout::Surround51).unwrap();
    assert!(b.add_send(a, c, 1.0, SendTap::PostFader).is_err()); // 2ch -> 6ch
    assert!(b.add_send(a, a, 1.0, SendTap::PostFader).is_err()); // auto-send
    let m = b.add_bus("master", ChannelLayout::Stereo).unwrap();
    b.add_send(a, m, 1.0, SendTap::PostFader).unwrap();
    b.add_send(m, a, 1.0, SendTap::PostFader).unwrap(); // ciclo A<->master
    b.set_master(m).unwrap();
    assert!(b.compile().is_err());

    let mut b = BusGraphBuilder::new(48_000, 128);
    let a = b.add_bus("A", ChannelLayout::Mono).unwrap();
    b.set_master(a).unwrap();
    let mut g = b.compile().unwrap();
    assert!(g.begin_block(129).is_err());
    assert!(g.begin_block(0).is_err());
    g.begin_block(128).unwrap();
    assert!(g.write_input(a, &[0.0; 64]).is_err());
    assert!(AutomationCurve::new(vec![]).is_err());
    assert!(
        AutomationCurve::new(vec![
            AutomationPoint {
                sample: 10,
                value: 0.0,
                shape: CurveShape::Linear
            },
            AutomationPoint {
                sample: 10,
                value: 1.0,
                shape: CurveShape::Linear
            },
        ])
        .is_err()
    );
    assert!(
        AutomationCurve::new(vec![AutomationPoint {
            sample: 0,
            value: f64::NAN,
            shape: CurveShape::Linear,
        }])
        .is_err()
    );
}

/// Certificación de hardware: sin dispositivo en este entorno se declara
/// NOT_MEASURED, nunca un verde inventado.
#[test]
fn hardware_not_measured_sin_dispositivo() {
    let cert = HardwareCertification::current();
    assert_eq!(cert.status(), "NOT_MEASURED");
}
