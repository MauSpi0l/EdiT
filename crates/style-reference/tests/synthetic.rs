//! Material sintético generado en el test: planos de colores y duraciones
//! conocidos; los valores esperados se calculan a mano, no desde el código.

use douno_style_reference::*;

pub const W: u32 = 64;
pub const H: u32 = 36;

pub fn solid(rgb: [u8; 3]) -> Vec<u8> {
    let mut v = Vec::with_capacity((W * H * 3) as usize);
    for _ in 0..W * H {
        v.extend_from_slice(&rgb);
    }
    v
}

pub fn blend(a: [u8; 3], b: [u8; 3], t: f64) -> Vec<u8> {
    solid([
        (a[0] as f64 + (b[0] as f64 - a[0] as f64) * t).round() as u8,
        (a[1] as f64 + (b[1] as f64 - a[1] as f64) * t).round() as u8,
        (a[2] as f64 + (b[2] as f64 - a[2] as f64) * t).round() as u8,
    ])
}

/// Construye frames desde planos (color, nº frames) con cortes duros.
pub fn shots_video(shots: &[([u8; 3], usize)]) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    for &(color, count) in shots {
        for _ in 0..count {
            frames.push(solid(color));
        }
    }
    frames
}

pub fn analyze_frames(frames: &[Vec<u8>], fps: u32, audio: Option<&AudioSignal>) -> ReferenceAnalysis {
    let fr: Vec<Frame> = frames.iter().map(|f| Frame { rgb: f }).collect();
    let video = VideoSignal {
        width: W,
        height: H,
        fps: Rational::new(fps, 1),
        frames: &fr,
    };
    analyze_reference(&video, audio, &AnalyzeConfig::default()).unwrap()
}

pub fn sine_pcm(seconds: f64, freq: f64, amp: f32, sr: u32, channels: u16) -> Vec<f32> {
    let n = (seconds * sr as f64) as usize;
    let mut pcm = Vec::with_capacity(n * channels as usize);
    for i in 0..n {
        let s = amp * (2.0 * std::f64::consts::PI * freq * i as f64 / sr as f64).sin() as f32;
        for _ in 0..channels {
            pcm.push(s);
        }
    }
    pcm
}

#[test]
fn cortes_duros_y_distribucion_de_duraciones() {
    // 25 fps: planos de 2 s, 1 s, 0.5 s, 2 s (50/25/12.5->13? usar exactos)
    // 50, 25, 25, 100 frames = 2, 1, 1, 4 s. Media 2, mediana 1.5, min 1 max 4.
    let frames = shots_video(&[
        ([200, 30, 30], 50),
        ([30, 30, 200], 25),
        ([30, 200, 30], 25),
        ([200, 200, 30], 100),
    ]);
    let a = analyze_frames(&frames, 25, None);
    assert_eq!(a.shots.len(), 4);
    assert_eq!(a.transitions.len(), 3);
    assert!(a.transitions.iter().all(|t| t.kind == TransitionKind::Cut));
    assert_eq!(a.transitions[0].boundary_frame, 50);
    assert_eq!(a.transitions[1].boundary_frame, 75);
    assert_eq!(a.transitions[2].boundary_frame, 100);
    assert_eq!(a.durations.count, 4);
    assert!((a.durations.mean_s - 2.0).abs() < 1e-9);
    assert!((a.durations.median_s - 1.5).abs() < 1e-9);
    assert!((a.durations.min_s - 1.0).abs() < 1e-9);
    assert!((a.durations.max_s - 4.0).abs() < 1e-9);
    // Histograma: [1,1,2,4] -> cubetas [0.5-1)=0,[1-2)=2,[2-4)=1,[4-8)=1
    assert_eq!(a.durations.histogram, [0, 0, 2, 1, 1, 0, 0]);
    assert_eq!(a.aspect, Rational::new(16, 9));
    assert!((a.duration_s - 8.0).abs() < 1e-9);
    assert!((a.rhythm.cuts_per_minute - 22.5).abs() < 1e-9);
    // Paleta global: el amarillo ocupa la mitad de frames.
    let top = a.global_palette[0];
    assert!(top.weight > 0.45 && top.weight < 0.55, "peso {top:?}");
    assert!(top.color.r > 0.7 && top.color.g > 0.7 && top.color.b < 0.2);
    // Plano 1 rojo: media y saturación conocidas.
    let s0 = &a.shots[0];
    assert!((s0.mean_color.r - 200.0 / 255.0).abs() < 0.01);
    assert!((s0.saturation_mean - (200.0 - 30.0) / 200.0).abs() < 0.01);
}

#[test]
fn disolvencia_y_fundido_se_clasifican() {
    // Rojo 25f, disolvencia 10f a azul, azul 25f, fundido a negro 10f,
    // negro 5f, fundido desde negro 10f a verde, verde 25f. 25 fps.
    let mut frames = shots_video(&[([220, 20, 20], 25)]);
    for i in 1..=10 {
        frames.push(blend([220, 20, 20], [20, 20, 220], i as f64 / 11.0));
    }
    frames.extend(shots_video(&[([20, 20, 220], 25)]));
    for i in 1..=10 {
        frames.push(blend([20, 20, 220], [0, 0, 0], i as f64 / 11.0));
    }
    frames.extend(shots_video(&[([0, 0, 0], 5)]));
    for i in 1..=10 {
        frames.push(blend([0, 0, 0], [20, 220, 20], i as f64 / 11.0));
    }
    frames.extend(shots_video(&[([20, 220, 20], 25)]));
    let a = analyze_frames(&frames, 25, None);
    let kinds: Vec<TransitionKind> = a.transitions.iter().map(|t| t.kind).collect();
    assert_eq!(
        kinds,
        vec![
            TransitionKind::Dissolve,
            TransitionKind::Fade,
            TransitionKind::Fade
        ],
        "transiciones: {:?}",
        a.transitions
    );
    assert_eq!(a.shots.len(), 4);
}

#[test]
fn loudness_seno_conocido() {
    // Seno 1 kHz, amplitud 0.5, estéreo, 4 s a 48 kHz.
    // Sin K-weighting: LUFS = -0.691 + 10log10(2 * 0.5^2/2) = -0.691 -6.02
    // = -6.71. El shelf K a 1 kHz añade ~+0.7 dB aprox; tolerancia 1.2 LU.
    let pcm = sine_pcm(4.0, 1000.0, 0.5, 48000, 2);
    let audio = AudioSignal {
        sample_rate: 48000,
        channels: 2,
        pcm: &pcm,
    };
    let stats = analyze_audio(Some(&audio));
    let lufs = stats.integrated_lufs.expect("lufs");
    assert!((lufs - (-6.0)).abs() < 1.2, "LUFS {lufs}");
    // Pico: 20log10(0.5) = -6.02 dBFS. Crest de seno: 3.01 dB.
    assert!((stats.sample_peak_dbfs.unwrap() + 6.02).abs() < 0.1);
    assert!((stats.crest_factor_db.unwrap() - 3.01).abs() < 0.1);
    // Tono constante: LRA ~0.
    assert!(stats.loudness_range_lu.unwrap() < 1.0);
    // Silencio -> None, sin inventar.
    let silence = vec![0.0f32; 48000];
    let s = analyze_audio(Some(&AudioSignal {
        sample_rate: 48000,
        channels: 1,
        pcm: &silence,
    }));
    assert!(s.integrated_lufs.is_none());
}

#[test]
fn ritmo_cortes_sobre_energia() {
    // Cortes cada 1 s; audio con ráfagas justo en los cortes (t=1,2,3).
    let frames = shots_video(&[
        ([200, 30, 30], 25),
        ([30, 30, 200], 25),
        ([30, 200, 30], 25),
        ([200, 200, 30], 25),
    ]);
    let sr = 48000u32;
    let mut pcm = vec![0.0f32; sr as usize * 4];
    for cut in [1.0f64, 2.0, 3.0] {
        let start = (cut * sr as f64) as usize;
        for i in 0..(sr as usize / 10) {
            // ráfaga 100 ms desde el corte
            pcm[start + i] = 0.8 * ((i as f64) * 0.3).sin() as f32;
        }
    }
    let audio = AudioSignal {
        sample_rate: sr,
        channels: 1,
        pcm: &pcm,
    };
    let a = analyze_frames(&frames, 25, Some(&audio));
    let ratio = a.rhythm.cut_energy_ratio.expect("ratio");
    assert!(ratio > 1.5, "cut_energy_ratio {ratio}");
}

#[test]
fn cadencia_telecine_2_3() {
    // Patrón 2-3: cada frame único se repite 2,3,2,3... colores distintos.
    let mut frames = Vec::new();
    let colors = [
        [200, 30, 30],
        [30, 200, 30],
        [30, 30, 200],
        [200, 200, 30],
        [200, 30, 200],
        [30, 200, 200],
        [120, 60, 200],
        [200, 120, 60],
    ];
    for (i, c) in colors.iter().enumerate() {
        let reps = if i % 2 == 0 { 2 } else { 3 };
        for _ in 0..reps {
            frames.push(solid(*c));
        }
    }
    let a = analyze_frames(&frames, 30, None);
    assert_eq!(a.cadence.pattern, "2-3", "{:?}", a.cadence);
    // 20 frames, 8 únicos: duplicados 12/19.
    assert!((a.cadence.duplicate_ratio - 12.0 / 19.0).abs() < 0.01);
    assert!((a.cadence.effective_fps - 30.0 * 7.0 / 19.0).abs() < 0.1);
}

#[test]
fn subtitulos_por_senal_posicion_y_contraste() {
    // Fondo oscuro azulado; bloque blanco centrado filas 29..32 de 36
    // (centro y ~0.85), ancho mitad. Sin OCR: solo geometría/contraste.
    let mut frames = Vec::new();
    for _ in 0..50 {
        let mut f = solid([20, 20, 60]);
        for y in 29..32usize {
            for x in 16..48usize {
                let i = (y * W as usize + x) * 3;
                f[i] = 245;
                f[i + 1] = 245;
                f[i + 2] = 245;
            }
        }
        frames.push(f);
    }
    let a = analyze_frames(&frames, 25, None);
    let sub = a.subtitles.expect("subtítulos por señal");
    assert!((sub.center_y_fraction - 30.0 / 36.0).abs() < 0.03, "{sub:?}");
    assert!((sub.height_fraction - 3.0 / 36.0).abs() < 0.02);
    assert!((sub.width_fraction - 0.5).abs() < 0.03);
    assert!(sub.contrast > 0.7);
    assert!(sub.presence_fraction > 0.9);
    // Sin bloque blanco: None.
    let plain = shots_video(&[([20, 20, 60], 50)]);
    assert!(analyze_frames(&plain, 25, None).subtitles.is_none());
}

#[test]
fn errores_de_senal() {
    let fr: Vec<Frame> = Vec::new();
    let video = VideoSignal {
        width: W,
        height: H,
        fps: Rational::new(25, 1),
        frames: &fr,
    };
    assert_eq!(
        analyze_reference(&video, None, &AnalyzeConfig::default()).unwrap_err(),
        AnalyzeError::EmptyVideo
    );
    let bad = vec![0u8; 10];
    let fr = vec![Frame { rgb: &bad }];
    let video = VideoSignal {
        width: W,
        height: H,
        fps: Rational::new(25, 1),
        frames: &fr,
    };
    assert!(matches!(
        analyze_reference(&video, None, &AnalyzeConfig::default()),
        Err(AnalyzeError::BadFrameSize { .. })
    ));
}
