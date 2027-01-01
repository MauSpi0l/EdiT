//! Velocidad/τ en la salida nativa: rampa `freeze_reverse`
//! muestreada exacta en vídeo y voz estirada con WSOLA a duración
//! exacta declarada en el informe. Abstenciones previas sin
//! archivos (fuera de fuente, velocidad de audio fuera de rango).

use std::io::Cursor;
use std::path::{Path, PathBuf};

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_export::{OpcionesNativas, RetimeNativo, render_nativo_con};
use douno_linear_render::retime::{Ramp, RateKey};
use douno_media_io::native::{self, Pcm};

const W: usize = 160;
const H: usize = 90;

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-motor-tau-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Y4M de 90 cuadros, luma = 16 + índice (distinguible por cuadro).
fn clip_gradiente(dir: &Path) -> PathBuf {
    let mut bytes = format!("YUV4MPEG2 W{W} H{H} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for i in 0..90u8 {
        bytes.extend(b"FRAME\n");
        bytes.extend(vec![16 + i; W * H]);
        bytes.extend(vec![128; W * H / 4]);
        bytes.extend(vec![128; W * H / 4]);
    }
    let path = dir.join("gradiente.y4m");
    std::fs::write(&path, bytes).unwrap();
    path
}

fn wav_seno(dir: &Path, nombre: &str, muestras: usize, hz: f64, amp: f64) -> PathBuf {
    let data: Vec<i16> = (0..muestras)
        .map(|i| {
            (amp * 32767.0 * (2.0 * std::f64::consts::PI * hz * i as f64 / 48_000.0).sin())
                .round() as i16
        })
        .collect();
    let mut wav = Cursor::new(Vec::new());
    native::write_wav(&mut wav, &Pcm { channels: 1, data }, muestras).unwrap();
    let path = dir.join(nombre);
    std::fs::write(&path, wav.into_inner()).unwrap();
    path
}

/// Un clip de vídeo de 30 cuadros (fuente de 90) + música silencio
/// y, opcional, pista de voz WAV de 2 s alineada al clip.
fn proyecto(dir: &Path, con_voz: bool) -> Project {
    let video = clip_gradiente(dir);
    let music = wav_seno(dir, "musica.wav", 96_000, 0.0, 0.0);
    let voz = wav_seno(dir, "voz.wav", 96_000, 220.0, 0.5);
    let asset = |id: &str, path: PathBuf, duration: u64, has_audio: bool| Asset {
        id: id.into(),
        path,
        map: ClipMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "tau".into(),
            duration,
            motion: vec![],
            scene_candidates: vec![],
            voice_candidates: vec![],
            has_audio,
        },
    };
    let mut tracks = vec![Track {
        id: 1,
        kind: TrackKind::Video,
        clips: vec![Clip {
            id: 1,
            asset_id: "v".into(),
            start_frame: 0,
            frames: 30,
            source_start: 0,
            locked: false,
        }],
    }];
    if con_voz {
        tracks.push(Track {
            id: 2,
            kind: TrackKind::Audio,
            clips: vec![Clip {
                id: 2,
                asset_id: "voz".into(),
                start_frame: 0,
                frames: 30,
                source_start: 0,
                locked: false,
            }],
        });
    }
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
            analyzer: "tau".into(),
            sample_rate: 48_000,
            duration: 96_000,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![
            asset("v", video, 144_000, false),
            asset("voz", voz, 96_000, true),
        ],
        tracks,
        commands: vec![],
        notes: vec![],
        params: Default::default(),
    }
}

fn lumas(path: &Path) -> Vec<u8> {
    let bytes = std::fs::read(path).unwrap();
    let cabecera = bytes.iter().position(|&b| b == b'\n').unwrap() + 1;
    let tam = W * H * 3 / 2;
    let mut salida = Vec::new();
    let mut pos = cabecera;
    while pos < bytes.len() {
        pos += 6;
        salida.push(bytes[pos]);
        pos += tam;
    }
    salida
}

fn rampa(rate: f64) -> Ramp {
    Ramp {
        keys: vec![RateKey { frame: 0, rate }],
    }
}

#[test]
fn tau_video_exacto_y_freeze() {
    let dir = tmpdir("video");
    let p = proyecto(&dir, false);

    let base = dir.join("base.y4m");
    render_nativo_con(&p, &base, false, &OpcionesNativas::default()).unwrap();
    assert_eq!(lumas(&base), (0..30).map(|i| 16 + i).collect::<Vec<_>>());

    // 2×: cuadro de salida i = fuente 2i, duración intacta.
    let doble = dir.join("doble.y4m");
    let informe = render_nativo_con(
        &p,
        &doble,
        false,
        &OpcionesNativas {
            retimes: vec![RetimeNativo {
                inicio: 0,
                ramp: rampa(2.0),
            }],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!((informe.cuadros, informe.muestras), (30, 48_000));
    assert_eq!(lumas(&doble), (0..30).map(|i| 16 + 2 * i).collect::<Vec<_>>());
    println!("informe τ: {:?}", informe.retimes);
    assert!(informe.retimes[0].contains("salida 30 cuadros/48000 muestras"));
    assert!(informe.retimes[0].contains("fuente consumida 96000 muestras"));

    // Freeze (rate 0) sin voz: todo el segmento es el cuadro 0.
    let freeze = dir.join("freeze.y4m");
    render_nativo_con(
        &p,
        &freeze,
        false,
        &OpcionesNativas {
            retimes: vec![RetimeNativo {
                inicio: 0,
                ramp: rampa(0.0),
            }],
            ..Default::default()
        },
    )
    .unwrap();
    assert!(lumas(&freeze).iter().all(|&y| y == 16));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tau_audio_wsola_duracion_y_tono() {
    let dir = tmpdir("audio");
    let p = proyecto(&dir, true);
    let out = dir.join("wsola.y4m");
    let informe = render_nativo_con(
        &p,
        &out,
        false,
        &OpcionesNativas {
            retimes: vec![RetimeNativo {
                inicio: 0,
                ramp: rampa(2.0),
            }],
            ..Default::default()
        },
    )
    .unwrap();
    assert!(informe.retimes[0].contains("audio WSOLA"));
    // QC del WAV producido: 48 000 muestras exactas, voz presente
    // con tono conservado (cruces por cero ≈ 220 Hz, no 440).
    let pcm = native::read_wav48(&out.with_extension("wav")).unwrap();
    assert_eq!(pcm.channels, 2);
    assert_eq!(pcm.data.len() / 2, 48_000);
    let mono: Vec<i16> = pcm.data.iter().step_by(2).copied().collect();
    let rms = (mono.iter().map(|&v| (f64::from(v) / 32768.0).powi(2)).sum::<f64>()
        / mono.len() as f64)
        .sqrt();
    let cruces = mono
        .windows(2)
        .filter(|par| (par[0] < 0) != (par[1] < 0))
        .count();
    let hz = cruces as f64 / 2.0;
    println!("WSOLA 2×: RMS {rms:.3}, tono estimado {hz:.0} Hz (fuente 220)");
    assert!(rms > 0.2, "voz estirada presente");
    assert!((hz - 220.0).abs() < 25.0, "tono conservado: {hz}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tau_abstenciones_sin_crear_archivos() {
    let dir = tmpdir("abstencion");
    // 4× con voz: vídeo cabe en la fuente (120 > 90 no: muestrea
    // fuera) — se usa 2,5× para aislar el rango WSOLA: fuente
    // vídeo 75 cuadros ≤ 90, audio 2,5× fuera de [0,5, 2].
    let p = proyecto(&dir, true);
    let casos: Vec<(&str, OpcionesNativas)> = vec![
        (
            "audio-fuera-rango",
            OpcionesNativas {
                retimes: vec![RetimeNativo {
                    inicio: 0,
                    ramp: rampa(2.5),
                }],
                ..Default::default()
            },
        ),
        (
            "freeze-con-voz",
            OpcionesNativas {
                retimes: vec![RetimeNativo {
                    inicio: 0,
                    ramp: rampa(0.0),
                }],
                ..Default::default()
            },
        ),
        (
            "sin-segmento",
            OpcionesNativas {
                retimes: vec![RetimeNativo {
                    inicio: 15,
                    ramp: rampa(2.0),
                }],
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
    // Vídeo fuera de fuente: 4× sin voz muestrea el cuadro 116 de 90.
    let p2 = proyecto(&dir, false);
    let out = dir.join("fuera-fuente.y4m");
    let err = render_nativo_con(
        &p2,
        &out,
        false,
        &OpcionesNativas {
            retimes: vec![RetimeNativo {
                inicio: 0,
                ramp: rampa(4.0),
            }],
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(err.to_string().contains("fuera de la fuente"), "{err}");
    assert!(!out.exists() && !out.with_extension("wav").exists());
    std::fs::remove_dir_all(dir).unwrap();
}
