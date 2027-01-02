//! Limpieza de audio en el export nativo: la cadena del editor
//! sobre la mezcla final antes de loudness, con hum medido
//! antes/después sobre el archivo producido y abstención previa
//! (reducción espectral sin perfil) sin crear archivos.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use douno_audio_analysis::cleanup::{Declick, Dehum};
use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_export::{LimpiezaNativa, ObjetivoLoudness, OpcionesNativas, render_nativo_con};
use douno_media_io::native::{self, Pcm};

const W: usize = 160;
const H: usize = 90;

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-motor-limpieza-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Vídeo constante 2 s; música = tono 220 Hz (0,3) + hum 50 Hz
/// (0,2) + un click en la muestra 50 000.
fn proyecto(dir: &Path) -> Project {
    let mut bytes = format!("YUV4MPEG2 W{W} H{H} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for _ in 0..60 {
        bytes.extend(b"FRAME\n");
        bytes.extend(vec![100; W * H]);
        bytes.extend(vec![128; W * H / 4]);
        bytes.extend(vec![128; W * H / 4]);
    }
    let video = dir.join("v.y4m");
    std::fs::write(&video, bytes).unwrap();
    let data: Vec<i16> = (0..96_000)
        .map(|i| {
            let t = i as f64 / 48_000.0;
            let mut v = 0.3 * (2.0 * std::f64::consts::PI * 220.0 * t).sin()
                + 0.2 * (2.0 * std::f64::consts::PI * 50.0 * t).sin();
            if i == 50_000 {
                v += 0.9;
            }
            (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
        })
        .collect();
    let mut wav = Cursor::new(Vec::new());
    native::write_wav(
        &mut wav,
        &Pcm {
            channels: 2,
            data: data.iter().flat_map(|&v| [v, v]).collect(),
        },
        96_000,
    )
    .unwrap();
    let music = dir.join("musica.wav");
    std::fs::write(&music, wav.into_inner()).unwrap();
    Project {
        schema: SCHEMA,
        seed: 1,
        tone: "prueba".into(),
        profile: OutputProfile {
            width: W as u32,
            height: H as u32,
            fps: Rational { num: 30, den: 1 },
        },
        music,
        music_map: MusicMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "limpieza".into(),
            sample_rate: 48_000,
            duration: 96_000,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![Asset {
            id: "v".into(),
            path: video,
            map: ClipMap {
                schema: SCHEMA,
                hash: String::new(),
                analyzer: "limpieza".into(),
                duration: 96_000,
                motion: vec![],
                scene_candidates: vec![],
                voice_candidates: vec![],
                has_audio: false,
            },
        }],
        tracks: vec![Track {
            id: 1,
            kind: TrackKind::Video,
            clips: vec![Clip {
                id: 1,
                asset_id: "v".into(),
                start_frame: 0,
                frames: 60,
                source_start: 0,
                locked: false,
            }],
        }],
        commands: vec![],
        notes: vec![],
        params: Default::default(),
    }
}

/// Amplitud estimada de un tono (Goertzel) sobre el canal L.
fn amplitud(pcm: &Pcm, hz: f64) -> f64 {
    let mono: Vec<f64> = pcm
        .data
        .iter()
        .step_by(pcm.channels as usize)
        .map(|&v| f64::from(v) / 32768.0)
        .collect();
    let w = 2.0 * std::f64::consts::PI * hz / 48_000.0;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, v) in mono.iter().enumerate() {
        re += v * (w * i as f64).cos();
        im -= v * (w * i as f64).sin();
    }
    2.0 * (re * re + im * im).sqrt() / mono.len() as f64
}

fn limpieza() -> LimpiezaNativa {
    LimpiezaNativa {
        declick: Some(Declick::default()),
        dehum: Some(Dehum {
            auto: true,
            ..Dehum::default()
        }),
        ..Default::default()
    }
}

#[test]
fn limpieza_en_mezcla_final_antes_de_loudness() {
    let dir = tmpdir("cadena");
    let p = proyecto(&dir);

    let base = dir.join("base.y4m");
    render_nativo_con(&p, &base, false, &OpcionesNativas::default()).unwrap();
    let base_pcm = native::read_wav48(&base.with_extension("wav")).unwrap();
    let hum_antes = amplitud(&base_pcm, 50.0);
    let tono_antes = amplitud(&base_pcm, 220.0);

    let limpio = dir.join("limpio.y4m");
    let informe = render_nativo_con(
        &p,
        &limpio,
        false,
        &OpcionesNativas {
            limpieza: Some(limpieza()),
            loudness: Some(ObjetivoLoudness::nuevo(-16.0, -1.5)),
            ..Default::default()
        },
    )
    .unwrap();
    println!("etapas: {:?}", informe.limpieza);
    assert_eq!(
        informe.limpieza.as_deref(),
        Some(&["declick".to_string(), "dehum_auto_50hz_x4".to_string()][..])
    );
    assert!(informe.loudness.is_some(), "loudness tras limpieza");
    let pcm = native::read_wav48(&limpio.with_extension("wav")).unwrap();
    assert_eq!(pcm.data.len() / 2, 96_000, "duración exacta");
    let hum_despues = amplitud(&pcm, 50.0);
    let tono_despues = amplitud(&pcm, 220.0);
    println!(
        "hum 50 Hz {hum_antes:.3} → {hum_despues:.3}; tono 220 Hz {tono_antes:.3} → {tono_despues:.3} (con ganancia loudness)"
    );
    // El hum cae al menos 20 dB relativos al tono conservado.
    assert!(
        hum_despues / tono_despues < (hum_antes / tono_antes) / 10.0,
        "hum relativo no cayó: {} vs {}",
        hum_despues / tono_despues,
        hum_antes / tono_antes
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn limpieza_abstenciones_sin_crear_archivos() {
    let dir = tmpdir("abstencion");
    let p = proyecto(&dir);
    let casos: Vec<(&str, OpcionesNativas)> = vec![
        (
            "espectral-sin-perfil",
            OpcionesNativas {
                limpieza: Some(LimpiezaNativa {
                    reduccion_ruido_db: Some(12.0),
                    ..Default::default()
                }),
                ..Default::default()
            },
        ),
        (
            "perfil-corto",
            OpcionesNativas {
                limpieza: Some(LimpiezaNativa {
                    reduccion_ruido_db: Some(12.0),
                    perfil_ruido: Some(vec![[0.0, 0.0]; 100]),
                    ..Default::default()
                }),
                ..Default::default()
            },
        ),
    ];
    for (tag, opciones) in casos {
        let out = dir.join(format!("{tag}.y4m"));
        let err = render_nativo_con(&p, &out, false, &opciones).unwrap_err();
        assert!(err.to_string().contains("abstención de motor"), "{tag}: {err}");
        assert!(!out.exists() && !out.with_extension("wav").exists(), "{tag}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
