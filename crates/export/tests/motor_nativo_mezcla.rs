//! Mezcla de pistas en la salida nativa (Y4M + WAV sidecar) sin
//! FFmpeg: pista de audio WAV + música con ducking y limitador,
//! abstención declarada fuera de perfil sin crear archivos.
//! No requiere FFmpeg.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Span, Track,
    TrackKind,
};
use douno_export::{Backend, render_with};
use douno_media_io::native::{self, Pcm, Y4m};

fn tmpdir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-motor-mezcla-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn escribir_wav(dir: &Path, nombre: &str, canales: u16, data: Vec<i16>) -> PathBuf {
    let muestras = data.len() / canales as usize;
    let mut bytes = Cursor::new(Vec::new());
    native::write_wav(
        &mut bytes,
        &Pcm {
            channels: canales,
            data,
        },
        muestras,
    )
    .unwrap();
    let path = dir.join(nombre);
    std::fs::write(&path, bytes.into_inner()).unwrap();
    path
}

fn seno(muestras: usize, hz: f64, amplitud: f64) -> Vec<i16> {
    (0..muestras)
        .map(|i| {
            ((2.0 * std::f64::consts::PI * hz * i as f64 / 48_000.0).sin() * amplitud * 32767.0)
                .round() as i16
        })
        .collect()
}

fn mapa(duracion: u64, has_audio: bool, voz: Vec<Span>) -> ClipMap {
    ClipMap {
        schema: SCHEMA,
        hash: String::new(),
        analyzer: "mezcla".into(),
        duration: duracion,
        motion: vec![],
        scene_candidates: vec![],
        voice_candidates: voz,
        has_audio,
    }
}

/// Proyecto 320×180 a 30 fps (el timeline compatible exige fps
/// entero), 120 cuadros = 4 s:
/// video Y4M, pista de audio con voz entre el cuadro 30 y el 90, y
/// música estéreo constante de fondo.
fn proyecto(dir: &Path, voz_path: PathBuf, voz_has_audio: bool) -> Project {
    let (w, h, frames) = (320usize, 180usize, 120usize);
    let mut bytes = format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for _ in 0..frames {
        bytes.extend(b"FRAME\n");
        bytes.extend(std::iter::repeat_n(90u8, w * h));
        bytes.extend(std::iter::repeat_n(128u8, w * h / 2));
    }
    let clip = dir.join("clip.y4m");
    std::fs::write(&clip, bytes).unwrap();
    let duracion_y4m = 192_000;
    let musica_data: Vec<i16> = seno(192_000, 220.0, 0.4)
        .into_iter()
        .flat_map(|v| [v, v])
        .collect();
    let music = escribir_wav(dir, "musica.wav", 2, musica_data);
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
            analyzer: "mezcla".into(),
            sample_rate: 48_000,
            duration: 192_000,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![
            Asset {
                id: "clip".into(),
                path: clip,
                map: mapa(duracion_y4m, false, vec![]),
            },
            Asset {
                id: "voz".into(),
                path: voz_path,
                map: mapa(96_000, voz_has_audio, vec![]),
            },
        ],
        tracks: vec![
            Track {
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
            },
            Track {
                id: 2,
                kind: TrackKind::Audio,
                clips: vec![Clip {
                    id: 2,
                    asset_id: "voz".into(),
                    start_frame: 30,
                    frames: 60,
                    source_start: 0,
                    locked: false,
                }],
            },
        ],
        commands: vec![],
        notes: vec![],
        params: Default::default(),
    }
}

fn rms_mono(mono: &[f32], desde: usize, hasta: usize) -> f64 {
    let tramo = &mono[desde..hasta];
    (tramo.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / tramo.len() as f64).sqrt()
}

#[test]
fn mezcla_nativa_con_ducking() {
    let dir = tmpdir();
    let voz = escribir_wav(&dir, "voz.wav", 1, seno(96_000, 880.0, 0.5));
    let project = proyecto(&dir, voz, true);
    let out = dir.join("salida.y4m");
    render_with(&project, &out, false, Backend::Native, "mpeg4").unwrap();

    // Cabecera Y4M con fps racional num:den.
    let cabecera = std::fs::read(&out).unwrap();
    let primera_linea =
        String::from_utf8_lossy(&cabecera[..cabecera.iter().position(|&b| b == b'\n').unwrap()]);
    assert!(primera_linea.contains("F30:1"), "{primera_linea}");
    let v = Y4m::open(&out).unwrap();
    assert_eq!(v.frame_count(), 120);

    // Sidecar estéreo con la duración exacta del timeline:
    // 120 cuadros a 30 fps → 192000 muestras.
    let sidecar = native::read_wav(&dir.join("salida.wav")).unwrap();
    assert_eq!(sidecar.channels, 2);
    assert_eq!(sidecar.frames(), 192_000);
    let mono = sidecar.mono();
    // Ventanas: solo música (0,25–0,75 s), voz+música atenuada
    // (1,75–2,25 s), recuperación (3,5–3,9 s).
    let solo_musica = rms_mono(&mono, 12_000, 36_000);
    let con_voz = rms_mono(&mono, 84_000, 108_000);
    let recuperada = rms_mono(&mono, 168_000, 187_200);
    println!(
        "MEZCLA nativa RMS: solo_música={solo_musica:.4} con_voz={con_voz:.4} \
         recuperada={recuperada:.4}"
    );
    // Música 0,4 de amplitud ×0,9 → RMS ≈ 0,4·0,9/√2 = 0,2546.
    assert!((solo_musica - 0.2546).abs() < 0.01, "{solo_musica}");
    // Con voz 0,5 (RMS 0,3536) la música queda atenuada: el total
    // se acerca a la voz sola, no a la suma sin ducking
    // (√(0,3536²+0,2546²)=0,4357).
    assert!(con_voz > 0.34 && con_voz < 0.40, "{con_voz}");
    assert!((recuperada - solo_musica).abs() < 0.02, "{recuperada}");
    // Techo del limitador.
    let pico = sidecar.data.iter().map(|v| v.unsigned_abs()).max().unwrap();
    assert!(pico <= (0.95 * 32767.0) as u16 + 1, "pico={pico}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn abstencion_audio_fuera_de_perfil_sin_crear_archivos() {
    let dir = tmpdir();
    // Pista de audio apuntando a un Y4M (audio embebido inexistente):
    // abstención con motivo, sin Y4M ni sidecar creados.
    let falso = dir.join("voz.y4m");
    std::fs::write(&falso, b"YUV4MPEG2 W2 H2 F30:1 Ip A1:1 C420jpeg\n").unwrap();
    let project = proyecto(&dir, falso, true);
    let out = dir.join("salida.y4m");
    let err = render_with(&project, &out, false, Backend::Native, "mpeg4").unwrap_err();
    assert!(err.to_string().contains("abstención de motor"), "{err}");
    assert!(!out.exists());
    assert!(!dir.join("salida.wav").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sin_pista_de_audio_sidecar_exacto_como_antes() {
    let dir = tmpdir();
    let voz = escribir_wav(&dir, "voz.wav", 1, seno(96_000, 880.0, 0.5));
    let mut project = proyecto(&dir, voz, true);
    project.tracks.retain(|t| t.kind == TrackKind::Video);
    let out = dir.join("salida.y4m");
    render_with(&project, &out, false, Backend::Native, "mpeg4").unwrap();
    let sidecar = native::read_wav(&dir.join("salida.wav")).unwrap();
    let musica = native::read_wav(&project.music).unwrap();
    assert_eq!(sidecar.channels, musica.channels);
    assert_eq!(sidecar.data, musica.data[..sidecar.data.len()]);
    std::fs::remove_dir_all(dir).unwrap();
}
