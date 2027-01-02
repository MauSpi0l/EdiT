//! Loudness propio en la entrega nativa: `render_con` con
//! `OpcionesNativas.loudness` normaliza la mezcla final a objetivo
//! LUFS con techo true-peak (ganancia lineal BS.1770, sin FFmpeg)
//! y se abstiene antes de crear archivos si el material es
//! silencio. La medición fina vive en `douno_export::loudness`.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_export::{ObjetivoLoudness, OpcionesNativas, render_nativo_con};
use douno_media_io::native::{self, Pcm};

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-motor-loudness-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Proyecto 320×180 a 30 fps, 90 cuadros = 3 s, música dada.
fn proyecto(dir: &Path, musica: Pcm) -> Project {
    let (w, h, frames) = (320usize, 180usize, 90usize);
    let mut bytes = format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for _ in 0..frames {
        bytes.extend(b"FRAME\n");
        bytes.extend(vec![100u8; w * h]);
        bytes.extend(vec![128u8; w * h / 2]);
    }
    let clip = dir.join("clip.y4m");
    std::fs::write(&clip, bytes).unwrap();
    let mut wav = Cursor::new(Vec::new());
    native::write_wav(&mut wav, &musica, 144_000).unwrap();
    let music = dir.join("musica.wav");
    std::fs::write(&music, wav.into_inner()).unwrap();
    Project {
        schema: SCHEMA,
        seed: 1,
        tone: "prueba".into(),
        profile: OutputProfile {
            width: w as u32,
            height: h as u32,
            fps: Rational { num: 30, den: 1 },
        },
        music,
        music_map: MusicMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "loudness".into(),
            sample_rate: 48_000,
            duration: 144_000,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![Asset {
            id: "clip".into(),
            path: clip,
            map: ClipMap {
                schema: SCHEMA,
                hash: String::new(),
                analyzer: "loudness".into(),
                duration: 144_000,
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
                asset_id: "clip".into(),
                start_frame: 0,
                frames: frames as u64,
                source_start: 0,
                locked: false,
            }],
        }],
        commands: vec![],
        notes: vec![],
        params: Default::default(),
    }
}

fn tono(amp: f64) -> Pcm {
    let mut data = Vec::with_capacity(144_000 * 2);
    for i in 0..144_000usize {
        let v = amp * (2.0 * std::f64::consts::PI * 997.0 * i as f64 / 48000.0).sin();
        let s = (v * 32767.0).round() as i16;
        data.push(s);
        data.push(s);
    }
    Pcm { channels: 2, data }
}

#[test]
fn render_nativo_normaliza_a_objetivo() {
    // Música a −26,02 LUFS (seno 997 Hz, amplitud 0,05) → −16 LUFS.
    let dir = tmpdir("objetivo");
    let p = proyecto(&dir, tono(0.05));
    let out = dir.join("salida.y4m");
    let opciones = OpcionesNativas {
        loudness: Some(ObjetivoLoudness::nuevo(-16.0, -1.5)),
        ..Default::default()
    };
    let informe = render_nativo_con(&p, &out, false, &opciones).unwrap();
    let loudness = informe.loudness.expect("informe loudness");
    println!("render loudness: {loudness:?}");
    assert!((loudness.antes.integrada_lufs.unwrap() + 26.02).abs() < 0.5);
    assert!((loudness.despues.integrada_lufs.unwrap() + 16.0).abs() < 0.5);
    assert!(loudness.despues.true_peak_dbtp.unwrap() <= -1.5);
    assert!(!loudness.limitado_por_techo);
    assert!(out.exists() && dir.join("salida.wav").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn render_nativo_silencio_se_abstiene_sin_archivos() {
    let dir = tmpdir("silencio");
    let p = proyecto(
        &dir,
        Pcm {
            channels: 2,
            data: vec![0; 144_000 * 2],
        },
    );
    let out = dir.join("salida.y4m");
    let opciones = OpcionesNativas {
        loudness: Some(ObjetivoLoudness::nuevo(-16.0, -1.5)),
        ..Default::default()
    };
    let err = render_nativo_con(&p, &out, false, &opciones).unwrap_err();
    println!("abstención silencio: {err}");
    assert!(err.to_string().contains("abstención de motor"), "{err}");
    assert!(!out.exists() && !dir.join("salida.wav").exists());
    std::fs::remove_dir_all(dir).unwrap();
}
