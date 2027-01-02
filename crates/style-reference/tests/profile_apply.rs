//! Perfil (ida y vuelta exacta, validación, digest), aplicador geodésico
//! reversible/aprobable y métrica de similitud antes/después con material
//! sintético de valores conocidos.

use douno_style_reference::*;

const W: u32 = 64;
const H: u32 = 36;

fn solid(rgb: [u8; 3]) -> Vec<u8> {
    let mut v = Vec::with_capacity((W * H * 3) as usize);
    for _ in 0..W * H {
        v.extend_from_slice(&rgb);
    }
    v
}

fn shots_video(shots: &[([u8; 3], usize)]) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    for &(color, count) in shots {
        for _ in 0..count {
            frames.push(solid(color));
        }
    }
    frames
}

fn analyze_frames(frames: &[Vec<u8>], fps: u32, pcm: Option<&[f32]>) -> ReferenceAnalysis {
    let fr: Vec<Frame> = frames.iter().map(|f| Frame { rgb: f }).collect();
    let video = VideoSignal {
        width: W,
        height: H,
        fps: Rational::new(fps, 1),
        frames: &fr,
    };
    let audio = pcm.map(|p| AudioSignal {
        sample_rate: 48000,
        channels: 2,
        pcm: p,
    });
    analyze_reference(&video, audio.as_ref(), &AnalyzeConfig::default()).unwrap()
}

fn sine(seconds: f64, amp: f32) -> Vec<f32> {
    let sr = 48000usize;
    let n = (seconds * sr as f64) as usize;
    let mut pcm = Vec::with_capacity(n * 2);
    for i in 0..n {
        let s = amp * (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / sr as f64).sin() as f32;
        pcm.push(s);
        pcm.push(s);
    }
    pcm
}

/// Referencia: ritmo rápido 1/1/2/1/1/2 s, paleta cálida, audio fuerte.
fn reference_profile() -> StyleProfile {
    // Cálidos pero con saltos de luz grandes entre planos (MAD > 0.18).
    let frames = shots_video(&[
        ([240, 180, 90], 25),
        ([160, 60, 20], 25),
        ([250, 200, 120], 50),
        ([180, 90, 30], 25),
        ([235, 150, 70], 25),
        ([150, 50, 15], 50),
    ]); // 8 s a 25 fps
    let pcm = sine(8.0, 0.5);
    let a = analyze_frames(&frames, 25, Some(&pcm));
    StyleProfile::from_analysis("ritmo cálido rápido", &a)
}

/// Material propio: planos largos fríos, audio flojo.
fn own_material() -> (ReferenceAnalysis, Vec<SourceClip>) {
    let frames = shots_video(&[
        ([20, 40, 120], 100),   // 4 s
        ([90, 160, 230], 75),   // 3 s
        ([30, 60, 170], 100),   // 4 s
        ([120, 190, 240], 75),  // 3 s
        ([25, 50, 140], 100),   // 4 s
        ([100, 170, 220], 75),  // 3 s
    ]); // 21 s
    let pcm = sine(21.0, 0.05);
    let a = analyze_frames(&frames, 25, Some(&pcm));
    let clips = SourceClip::from_analysis(&a, "propio");
    (a, clips)
}

#[test]
fn perfil_ida_y_vuelta_exacta_y_digest() {
    let profile = reference_profile();
    let json = profile.to_json().unwrap();
    assert!(json.contains("\"edit.style-profile\""));
    let back = StyleProfile::from_json(&json).unwrap();
    assert_eq!(profile, back, "ida y vuelta exacta");
    assert_eq!(profile.digest(), back.digest());
    assert_eq!(profile.digest().len(), 64);
    // Cambiar un número cambia el digest.
    let mut other = profile.clone();
    other.rhythm.cuts_per_minute += 1.0;
    assert_ne!(profile.digest(), other.digest());
    // Secuencia rítmica conocida: 1,1,2,1,1,2.
    assert_eq!(profile.shot_duration_sequence_s, vec![1.0, 1.0, 2.0, 1.0, 1.0, 2.0]);
}

#[test]
fn perfil_validacion_rechaza_basura() {
    let profile = reference_profile();
    let mut bad = profile.clone();
    bad.version = 99;
    assert!(matches!(
        StyleProfile::from_json(&bad.to_json().unwrap()),
        Err(ProfileError::UnsupportedVersion(99))
    ));
    let mut bad = profile.clone();
    bad.transitions.cut_fraction = 0.5;
    bad.transitions.dissolve_fraction = 0.5;
    bad.transitions.fade_fraction = 0.5; // suma 1.5
    assert!(matches!(
        StyleProfile::from_json(&bad.to_json().unwrap()),
        Err(ProfileError::Invalid(_))
    ));
    assert!(StyleProfile::from_json("{no json").is_err());
    let mut bad = profile;
    bad.schema = "otro".to_string();
    assert!(matches!(
        StyleProfile::from_json(&bad.to_json().unwrap()),
        Err(ProfileError::BadSchema(_))
    ));
}

#[test]
fn similitud_valores_independientes() {
    // Wasserstein entre {1,1,2,2} y {2,2,2,2}: CDF difieren 0.5 en [1,2)
    // => W1 = 0.5. KS = 0.5.
    assert!((wasserstein1(&[1.0, 1.0, 2.0, 2.0], &[2.0, 2.0, 2.0, 2.0]) - 0.5).abs() < 1e-9);
    assert!((ks_statistic(&[1.0, 1.0, 2.0, 2.0], &[2.0, 2.0, 2.0, 2.0]) - 0.5).abs() < 1e-9);
    assert_eq!(wasserstein1(&[1.0, 2.0], &[1.0, 2.0]), 0.0);
    // Paleta idéntica: distancia 0. Rojo vs azul puros: ΔE grande (>100).
    let red = vec![PaletteEntry { color: Rgb::new(1.0, 0.0, 0.0), weight: 1.0 }];
    let blue = vec![PaletteEntry { color: Rgb::new(0.0, 0.0, 1.0), weight: 1.0 }];
    assert!(palette_distance(&red, &red) < 1e-9);
    assert!(palette_distance(&red, &blue) > 100.0);
}

#[test]
fn aplicador_antes_despues_mejora_similitud() {
    let profile = reference_profile();
    let (own, clips) = own_material();

    let before = compare(
        &profile,
        &CandidateStats {
            shot_durations_s: own.shots.iter().map(|s| s.duration_s).collect(),
            palette: own.global_palette.clone(),
            audio: own.audio,
        },
    );

    // Objetivo 8 s (como la referencia) con 6 clips propios largos.
    let cfg = ApplyConfig {
        target_duration_s: Some(8.0),
        ..ApplyConfig::default()
    };
    let proposal = propose(&profile, &clips, &own.audio, own.mean_color, own.luma_std, &cfg)
        .unwrap();

    // Geodésica: 6 huecos (1,1,2,1,1,2), 6 clips, ninguno saltado,
    // duraciones usadas = huecos exactos (todos los clips sobran).
    assert_eq!(proposal.segments.len(), 6);
    assert!(proposal.skipped_clip_ids.is_empty());
    let used: Vec<f64> = proposal
        .segments
        .iter()
        .map(|s| s.source_out_s - s.source_in_s)
        .collect();
    assert_eq!(used, vec![1.0, 1.0, 2.0, 1.0, 1.0, 2.0]);
    // Coste de duración cero (recorte exacto); coste visible por corte.
    assert!(proposal.segments.iter().all(|s| s.cost.duration < 1e-9));
    assert!(proposal.segments.iter().all(|s| !s.reason.is_empty()));
    assert!(proposal.total_cost > 0.0); // queda el coste de color

    // Color después: paleta propia pasada por la LUT.
    let palette_after: Vec<PaletteEntry> = own
        .global_palette
        .iter()
        .map(|p| PaletteEntry {
            color: proposal.color.lut.apply(p.color, proposal.color.intensity),
            weight: p.weight,
        })
        .collect();
    // Audio después: ganancia aplicada al LUFS propio.
    let audio_after = AudioStats {
        integrated_lufs: own
            .audio
            .integrated_lufs
            .map(|l| l + proposal.audio.gain_db),
        ..own.audio
    };
    let after = compare(
        &profile,
        &CandidateStats {
            shot_durations_s: used,
            palette: palette_after,
            audio: audio_after,
        },
    );

    println!(
        "SIMILITUD antes: score {:.4} W1 {:.3}s KS {:.3} dE {:.1} dLUFS {:?}",
        before.score, before.duration_wasserstein_s, before.duration_ks,
        before.palette_delta_e, before.lufs_diff
    );
    println!(
        "SIMILITUD despues: score {:.4} W1 {:.3}s KS {:.3} dE {:.1} dLUFS {:?}",
        after.score, after.duration_wasserstein_s, after.duration_ks,
        after.palette_delta_e, after.lufs_diff
    );

    assert!(after.score > before.score, "después debe acercarse");
    assert!(after.duration_wasserstein_s < 1e-9, "ritmo exacto tras aplicar");
    assert!(after.palette_delta_e < before.palette_delta_e);
    // Ganancia: referencia amp .5, propio amp .05 => +20 dB teóricos,
    // limitado por techo de pico (-1 - (-26)) = +25: no limita.
    assert!(
        (proposal.audio.gain_db - 20.0).abs() < 1.0,
        "ganancia {}",
        proposal.audio.gain_db
    );
    assert!(after.lufs_diff.unwrap() < 1.0);
}

#[test]
fn propuesta_reversible_y_aprobable_por_digest() {
    let profile = reference_profile();
    let (own, clips) = own_material();
    let proposal = propose(
        &profile,
        &clips,
        &own.audio,
        own.mean_color,
        own.luma_std,
        &ApplyConfig::default(),
    )
    .unwrap();
    // Revertir devuelve el orden original intacto.
    assert_eq!(
        proposal.revert(),
        clips.iter().map(|c| c.id.clone()).collect::<Vec<_>>()
    );
    // Digest equivocado: no se aprueba.
    let digest = proposal.digest.clone();
    assert!(matches!(
        proposal.clone().approve("0000"),
        Err(ApplyError::DigestMismatch { .. })
    ));
    // Digest exacto: aprobado; y sigue siendo reversible.
    let approved = proposal.approve(&digest).unwrap();
    assert_eq!(approved.revert().len(), clips.len());
    // Material vacío: error claro.
    assert_eq!(
        propose(&profile, &[], &own.audio, own.mean_color, own.luma_std, &ApplyConfig::default())
            .unwrap_err(),
        ApplyError::EmptyMaterial
    );
}

#[test]
fn lut_cube_y_aplicacion() {
    // Fuente gris medio, objetivo cálido: el gris debe calentarse.
    let lut = Lut3d::from_stats(
        17,
        Rgb::new(0.5, 0.5, 0.5),
        0.1,
        Rgb::new(0.8, 0.5, 0.2),
        0.1,
    );
    let out = lut.apply(Rgb::new(0.5, 0.5, 0.5), 1.0);
    assert!((out.r - 0.8).abs() < 0.02 && (out.b - 0.2).abs() < 0.02, "{out:?}");
    // Intensidad 0 = identidad.
    let id = lut.apply(Rgb::new(0.3, 0.6, 0.9), 0.0);
    assert!((id.r - 0.3).abs() < 1e-9);
    let cube = lut.to_cube("prueba");
    assert!(cube.contains("LUT_3D_SIZE 17"));
    assert_eq!(cube.lines().count(), 2 + 17 * 17 * 17);
}
