//! Paridad de exportación nativo (Y4M+WAV, sin FFmpeg) contra FFmpeg
//! (MP4 MPEG-4/AAC) sobre el mismo proyecto sintético: cuadros,
//! geometría, duración, luma de un fotograma y audio. La ruta nativa
//! es exacta por construcción; la de FFmpeg es con pérdida, así que
//! la paridad se mide con umbrales declarados, no se finge igualdad.
//!
//! Requiere ffmpeg/ffprobe: `#[ignore]`. Ejecutar:
//! `cargo test -p douno-export --test motor_paridad_export -- --ignored --nocapture`

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_export::{Backend, render_with};
use douno_media_io::native::{self, Pcm, Y4m};

fn tmpdir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-motor-export-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn paridad_export_nativo_vs_ffmpeg() {
    let dir = tmpdir();
    let (w, h, frames) = (320usize, 180usize, 60usize); // 2 s a 30 fps

    // Material: Y4M degradado + WAV seno estéreo, perfil nativo exacto.
    let mut bytes = format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for f in 0..frames {
        bytes.extend(b"FRAME\n");
        for y in 0..h {
            for x in 0..w {
                bytes.push((30 + x * 120 / w + y * 60 / h + f / 2) as u8); // degradado suave, sin salto de envolvente
            }
        }
        bytes.extend(std::iter::repeat_n(128u8, w * h / 2));
    }
    let clip = dir.join("clip.y4m");
    std::fs::write(&clip, bytes).unwrap();
    let mut data = Vec::with_capacity(96_000 * 2);
    for i in 0..96_000 {
        let v = (2.0 * std::f64::consts::PI * 440.0 * i as f64 / 48_000.0).sin() * 0.4;
        data.push((v * 32767.0).round() as i16);
        data.push((v * 32767.0).round() as i16);
    }
    let mut wav = Cursor::new(Vec::new());
    native::write_wav(&mut wav, &Pcm { channels: 2, data }, 96_000).unwrap();
    let music = dir.join("musica.wav");
    std::fs::write(&music, wav.into_inner()).unwrap();

    let project = Project {
        schema: SCHEMA,
        seed: 1,
        tone: "prueba".into(),
        profile: OutputProfile {
            width: w as u32,
            height: h as u32,
            fps: Rational { num: 30, den: 1 },
        },
        music: music.clone(),
        music_map: MusicMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "paridad".into(),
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
            id: "clip".into(),
            path: clip,
            map: ClipMap {
                schema: SCHEMA,
                hash: String::new(),
                analyzer: "paridad".into(),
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
    };

    // Ruta nativa: Y4M + WAV sidecar, sin proceso externo.
    let out_nativo = dir.join("salida.y4m");
    render_with(&project, &out_nativo, false, Backend::Native, "mpeg4").unwrap();
    let mut v = Y4m::open(&out_nativo).unwrap();
    assert_eq!((v.width, v.height, v.frame_count()), (w, h, frames));
    assert_eq!(v.duration(), 96_000);
    let mut cuadro_nativo = Vec::new();
    v.read_ordinal(30, &mut cuadro_nativo).unwrap();
    let sidecar = native::read_wav(&dir.join("salida.wav")).unwrap();
    assert_eq!(sidecar.frames(), 96_000);
    let mono_nativo = sidecar.mono();

    // Ruta FFmpeg: mismo proyecto a MP4 MPEG-4/AAC.
    let out_ffmpeg = dir.join("salida.mp4");
    render_with(&project, &out_ffmpeg, false, Backend::External, "mpeg4").unwrap();
    let mut cmd =
        Command::new(std::env::var_os("DOUNO_FFPROBE").unwrap_or_else(|| "ffprobe".into()));
    cmd.args([
        "-v",
        "error",
        "-count_frames",
        "-show_streams",
        "-show_format",
        "-of",
        "json",
    ])
    .arg(&out_ffmpeg);
    let probe = douno_media_io::checked_timeout(&mut cmd, Duration::from_secs(60)).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
    let streams = json["streams"].as_array().unwrap();
    let video = streams.iter().find(|s| s["codec_type"] == "video").unwrap();
    let audio = streams.iter().find(|s| s["codec_type"] == "audio").unwrap();
    let cuadros_ffmpeg: u64 = video["nb_read_frames"].as_str().unwrap().parse().unwrap();
    let duracion_ffmpeg: f64 = json["format"]["duration"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    println!(
        "PARIDAD export: nativo {frames} cuadros/96000 muestras; ffmpeg {cuadros_ffmpeg} cuadros, \
         duración {duracion_ffmpeg:.4} s, video {}x{} {}, audio {}",
        video["width"], video["height"], video["codec_name"], audio["codec_name"]
    );
    assert_eq!(cuadros_ffmpeg, frames as u64);
    assert_eq!(video["width"].as_u64(), Some(w as u64));
    assert_eq!(video["height"].as_u64(), Some(h as u64));
    assert!((duracion_ffmpeg - 2.0).abs() <= 0.05);

    // Luma del cuadro 30: nativo exacto contra decodificado MPEG-4.
    let mut cmd = douno_media_io::ffmpeg();
    cmd.args(["-v", "error", "-nostdin", "-i"])
        .arg(&out_ffmpeg)
        .args([
            "-vf",
            "select='eq(n\\,30)',format=gray",
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ]);
    let gris = douno_media_io::checked_timeout(&mut cmd, Duration::from_secs(60)).unwrap();
    assert_eq!(gris.stdout.len(), w * h);
    let mae_luma: f64 = cuadro_nativo[..w * h]
        .iter()
        .zip(&gris.stdout)
        .map(|(a, b)| f64::from(a.abs_diff(*b)))
        .sum::<f64>()
        / (w * h) as f64;
    println!("PARIDAD export luma cuadro30: MAE={mae_luma:.3} (sobre 255, MPEG-4 q3)");
    assert!(mae_luma <= 8.0, "mae_luma={mae_luma}");

    // Audio: sidecar exacto contra AAC decodificado. La ruta FFmpeg
    // aplica volume=0.9 a la música y limitador; se mide correlación
    // y razón RMS en vez de fingir igualdad de muestras.
    let mono_ffmpeg = douno_media_io::motor::audio_mono48(
        &out_ffmpeg,
        douno_media_io::motor::Solicitud::Solo(douno_media_io::motor::Motor::Ffmpeg),
    )
    .unwrap();
    let n = mono_nativo.len().min(mono_ffmpeg.len());
    // AAC introduce priming (~1024 muestras): alinea por correlación
    // en una ventana declarada antes de medir.
    let mut mejor = (0usize, f64::MIN);
    for desfase in 0..2048usize {
        let m = 48_000usize.min(n - desfase);
        let dot: f64 = mono_nativo[..m]
            .iter()
            .zip(&mono_ffmpeg[desfase..desfase + m])
            .map(|(a, b)| f64::from(*a) * f64::from(*b))
            .sum();
        if dot > mejor.1 {
            mejor = (desfase, dot);
        }
    }
    let desfase = mejor.0;
    let m = 48_000usize.min(n - desfase);
    let (mut sa, mut sb, mut sab) = (0f64, 0f64, 0f64);
    for i in 0..m {
        let (a, b) = (
            f64::from(mono_nativo[i]),
            f64::from(mono_ffmpeg[desfase + i]),
        );
        sa += a * a;
        sb += b * b;
        sab += a * b;
    }
    let correlacion = sab / (sa.sqrt() * sb.sqrt());
    let razon_rms = (sb / sa).sqrt();
    println!(
        "PARIDAD export audio: muestras_ffmpeg={} priming_alineado={desfase} \
         correlación={correlacion:.5} razón_RMS={razon_rms:.4} (nominal 0.9*sqrt(2)=1.273: volume × downmix FFmpeg)",
        mono_ffmpeg.len()
    );
    assert!(correlacion > 0.98, "correlación={correlacion}");
    // Nominal: volume=0.9 en la ruta FFmpeg y downmix (L+R)/sqrt(2)
    // al decodificar a mono frente al promedio nativo: 0.9*sqrt(2)
    // = 1.273; AAC/limitador mueven lo medido unos puntos.
    assert!((1.15..=1.45).contains(&razon_rms), "razón_RMS={razon_rms}");

    // Contrato vigente: nativo→.mp4 es el máster sin comprimir
    // propio (preset mp4_pcm); Craft→export se abstiene con motivo
    // y sin archivo creado.
    let prohibido = dir.join("no-debe-existir.mp4");
    assert_eq!(Backend::select(&prohibido, "nativo").unwrap(), Backend::Native);
    assert!(
        Backend::select(&prohibido, "craft")
            .unwrap_err()
            .to_string()
            .contains("no tiene contrato de")
    );
    assert!(!prohibido.exists());
    let _ = Path::new(&dir);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Paridad de la mezcla nativa (voz + música con ducking) contra la
/// ruta FFmpeg sobre el mismo proyecto: RMS por ventana (solo
/// música / con voz / recuperación) y correlación alineada. Las
/// convenciones difieren de forma declarada (downmix √2, detector
/// RMS vs pico, AAC), así que se miden razones, no igualdad.
#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn paridad_mezcla_nativa_vs_ffmpeg() {
    use douno_core::{Span, TrackKind};
    let dir = tmpdir();
    let (w, h, frames) = (320usize, 180usize, 120usize); // 4 s a 30 fps
    let mut bytes = format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for _ in 0..frames {
        bytes.extend(b"FRAME\n");
        bytes.extend(std::iter::repeat_n(90u8, w * h));
        bytes.extend(std::iter::repeat_n(128u8, w * h / 2));
    }
    let clip = dir.join("clip.y4m");
    std::fs::write(&clip, bytes).unwrap();
    let seno = |n: usize, hz: f64, amp: f64| -> Vec<i16> {
        (0..n)
            .map(|i| {
                ((2.0 * std::f64::consts::PI * hz * i as f64 / 48_000.0).sin() * amp * 32767.0)
                    .round() as i16
            })
            .collect()
    };
    let escribir = |nombre: &str, canales: u16, data: Vec<i16>| {
        let muestras = data.len() / canales as usize;
        let mut buf = Cursor::new(Vec::new());
        native::write_wav(
            &mut buf,
            &Pcm {
                channels: canales,
                data,
            },
            muestras,
        )
        .unwrap();
        let path = dir.join(nombre);
        std::fs::write(&path, buf.into_inner()).unwrap();
        path
    };
    let music = escribir(
        "musica.wav",
        2,
        seno(192_000, 220.0, 0.4)
            .into_iter()
            .flat_map(|v| [v, v])
            .collect(),
    );
    let voz = escribir("voz.wav", 1, seno(96_000, 880.0, 0.5));
    let mapa = |duration: u64, has_audio: bool| ClipMap {
        schema: SCHEMA,
        hash: String::new(),
        analyzer: "paridad-mezcla".into(),
        duration,
        motion: vec![],
        scene_candidates: vec![],
        voice_candidates: vec![] as Vec<Span>,
        has_audio,
    };
    let project = Project {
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
            analyzer: "paridad-mezcla".into(),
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
                map: mapa(192_000, false),
            },
            Asset {
                id: "voz".into(),
                path: voz,
                map: mapa(96_000, true),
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
    };

    let out_nativo = dir.join("salida.y4m");
    render_with(&project, &out_nativo, false, Backend::Native, "mpeg4").unwrap();
    let mono_nativo = native::read_wav(&dir.join("salida.wav")).unwrap().mono();
    assert_eq!(mono_nativo.len(), 192_000);

    let out_ffmpeg = dir.join("salida.mp4");
    render_with(&project, &out_ffmpeg, false, Backend::External, "mpeg4").unwrap();
    let mono_ffmpeg = douno_media_io::motor::audio_mono48(
        &out_ffmpeg,
        douno_media_io::motor::Solicitud::Solo(douno_media_io::motor::Motor::Ffmpeg),
    )
    .unwrap();

    // Alinea el priming AAC por correlación en la ventana con voz.
    let mut mejor = (0usize, f64::MIN);
    for desfase in 0..2048usize {
        let dot: f64 = mono_nativo[60_000..108_000]
            .iter()
            .zip(&mono_ffmpeg[60_000 + desfase..108_000 + desfase])
            .map(|(a, b)| f64::from(*a) * f64::from(*b))
            .sum();
        if dot > mejor.1 {
            mejor = (desfase, dot);
        }
    }
    let desfase = mejor.0;
    let rms = |mono: &[f32], desde: usize, hasta: usize| -> f64 {
        let tramo = &mono[desde..hasta];
        (tramo.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / tramo.len() as f64).sqrt()
    };
    // Ventanas: solo música 0,25–0,75 s, con voz 1,75–2,25 s,
    // recuperación 3,5–3,9 s (FFmpeg desplazada por el priming).
    let ventanas = [(12_000, 36_000), (84_000, 108_000), (168_000, 187_200)];
    let nativo: Vec<f64> = ventanas
        .iter()
        .map(|&(a, b)| rms(&mono_nativo, a, b))
        .collect();
    let ffmpeg: Vec<f64> = ventanas
        .iter()
        .map(|&(a, b)| rms(&mono_ffmpeg, a + desfase, b + desfase))
        .collect();
    println!(
        "PARIDAD mezcla: priming={desfase} RMS nativo={nativo:.4?} ffmpeg={ffmpeg:.4?} \
         razones={:.4?}",
        ffmpeg
            .iter()
            .zip(&nativo)
            .map(|(f, n)| f / n)
            .collect::<Vec<_>>()
    );
    // Razones por ventana según la convención de cada fuente:
    // música estéreo L=R se infla √2 en el downmix de FFmpeg
    // (solo/recuperación ≈1,49–1,58 con AAC/limitador), mientras
    // la voz mono duplicada a estéreo y vuelta a mono conserva su
    // nivel en ambas rutas (con_voz ≈1,05). No hay un único factor.
    for (i, (f, n)) in ffmpeg.iter().zip(&nativo).enumerate() {
        let razon = f / n;
        if i == 1 {
            assert!((0.95..=1.15).contains(&razon), "razón con voz={razon}");
        } else {
            assert!((1.35..=1.70).contains(&razon), "razón solo música={razon}");
        }
    }
    // Atenuación residual de la música bajo la voz, despejada por
    // energía: sqrt(total² − voz²)/solo_música, con voz RMS
    // 0,5/√2 en ambas convenciones. El detector de pico nativo
    // atenúa más que el RMS de FFmpeg con los mismos parámetros:
    // diferencia medida y declarada, no igualdad fingida.
    let voz_rms = 0.5 / std::f64::consts::SQRT_2;
    let residual = |v: &[f64]| (v[1].powi(2) - voz_rms.powi(2)).max(0.0).sqrt() / v[0];
    let (res_nativo, res_ffmpeg) = (residual(&nativo), residual(&ffmpeg));
    println!(
        "PARIDAD mezcla residual música bajo voz: nativo={res_nativo:.4} ffmpeg={res_ffmpeg:.4}"
    );
    assert!(res_nativo < 0.30, "residual nativo={res_nativo}");
    assert!(res_ffmpeg < 0.45, "residual ffmpeg={res_ffmpeg}");
    assert!(res_nativo < res_ffmpeg);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Paridad de color nativo (LUT .cube sobre 709 limitado declarado)
/// contra FFmpeg `lut3d` (convierte YUV↔RGB con el defecto swscale
/// BT.601 limitado sin etiquetas): misma LUT, mismo cuadro; la
/// diferencia de matriz se mide y se declara, no se finge igualdad.
/// Y resampleo propio 44,1→48 contra `aresample=48000`.
#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn paridad_color_y_resampleo_nativo_vs_ffmpeg() {
    use douno_export::{OpcionesNativas, render_nativo_con};
    let dir = tmpdir();
    let (w, h, frames) = (320usize, 180usize, 30usize);
    let mut bytes = format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for _ in 0..frames {
        bytes.extend(b"FRAME\n");
        for y in 0..h {
            for x in 0..w {
                bytes.push((30 + x * 180 / w + y * 20 / h) as u8);
            }
        }
        for i in 0..w * h / 4 {
            bytes.push((90 + (i % 11) * 6) as u8);
        }
        for i in 0..w * h / 4 {
            bytes.push((165 - (i % 9) * 7) as u8);
        }
    }
    let clip = dir.join("clip.y4m");
    std::fs::write(&clip, bytes).unwrap();
    let mut wav = Cursor::new(Vec::new());
    native::write_wav(
        &mut wav,
        &Pcm {
            channels: 2,
            data: vec![4000; 48_000 * 2],
        },
        48_000,
    )
    .unwrap();
    let music = dir.join("musica.wav");
    std::fs::write(&music, wav.into_inner()).unwrap();
    // LUT cálida 17³.
    let n = 17usize;
    let mut texto = format!("LUT_3D_SIZE {n}\n");
    for b in 0..n {
        for g in 0..n {
            for r in 0..n {
                texto.push_str(&format!(
                    "{:.6} {:.6} {:.6}\n",
                    (r as f32 / 16.0 * 1.1).min(1.0),
                    g as f32 / 16.0,
                    b as f32 / 16.0 * 0.9
                ));
            }
        }
    }
    let lut = dir.join("calida.cube");
    std::fs::write(&lut, texto).unwrap();
    let mapa = ClipMap {
        schema: SCHEMA,
        hash: String::new(),
        analyzer: "paridad-color".into(),
        duration: 48_000,
        motion: vec![],
        scene_candidates: vec![],
        voice_candidates: vec![],
        has_audio: false,
    };
    let project = Project {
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
            analyzer: "paridad-color".into(),
            sample_rate: 48_000,
            duration: 48_000,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![Asset {
            id: "clip".into(),
            path: clip.clone(),
            map: mapa,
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
    };
    let out = dir.join("nativo.y4m");
    render_nativo_con(
        &project,
        &out,
        false,
        &OpcionesNativas {
            lut_cube: Some(lut.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    let mut v = Y4m::open(&out).unwrap();
    let mut cuadro_nativo = Vec::new();
    v.read_ordinal(0, &mut cuadro_nativo).unwrap();

    let raw = dir.join("ffmpeg.raw");
    let estado = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(&clip)
        .args([
            "-vf",
            &format!("lut3d=file='{}'", lut.display()),
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&raw)
        .status()
        .unwrap();
    assert!(estado.success());
    let cuadro_ffmpeg = std::fs::read(&raw).unwrap();
    assert_eq!(cuadro_nativo.len(), cuadro_ffmpeg.len());
    let mae = cuadro_nativo
        .iter()
        .zip(&cuadro_ffmpeg)
        .map(|(a, b)| f64::from(a.abs_diff(*b)))
        .sum::<f64>()
        / cuadro_nativo.len() as f64;
    let max = cuadro_nativo
        .iter()
        .zip(&cuadro_ffmpeg)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    println!("PARIDAD color LUT nativo(709) vs FFmpeg lut3d(601 defecto): MAE={mae:.3}/255 máx={max}");
    assert!(mae < 6.0, "MAE={mae}");

    // Resampleo: seno 440 Hz + 5 kHz a 44,1 kHz.
    let frames44 = 44_100usize;
    let mut bytes = Vec::new();
    let data_len = (frames44 * 2) as u32;
    bytes.extend(b"RIFF");
    bytes.extend((36 + data_len).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(44_100u32.to_le_bytes());
    bytes.extend((44_100u32 * 2).to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data_len.to_le_bytes());
    for i in 0..frames44 {
        let t = i as f64 / 44_100.0;
        let v = ((2.0 * std::f64::consts::PI * 440.0 * t).sin() * 0.4
            + (2.0 * std::f64::consts::PI * 5_000.0 * t).sin() * 0.2)
            * 32767.0;
        bytes.extend((v.round() as i16).to_le_bytes());
    }
    let wav44 = dir.join("tono44100.wav");
    std::fs::write(&wav44, bytes).unwrap();
    let nativo = native::read_wav48(&wav44).unwrap();
    assert_eq!(nativo.frames(), 48_000);
    let wav_ffmpeg = dir.join("tono48000.wav");
    let estado = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(&wav44)
        .args(["-af", "aresample=48000", "-c:a", "pcm_s16le"])
        .arg(&wav_ffmpeg)
        .status()
        .unwrap();
    assert!(estado.success());
    let ffmpeg = native::read_wav(&wav_ffmpeg).unwrap();
    // Alineación por correlación en ±64 muestras (delay de swr).
    let (mut mejor, mut mejor_dif) = (0i64, f64::INFINITY);
    for desplazamiento in -64i64..=64 {
        let (mut suma, mut cuenta) = (0.0f64, 0usize);
        for i in 4_800..43_200 {
            let j = i as i64 + desplazamiento;
            if j >= 0 && (j as usize) < ffmpeg.frames() {
                suma += (f64::from(nativo.data[i]) - f64::from(ffmpeg.data[j as usize])).abs();
                cuenta += 1;
            }
        }
        let mae = suma / cuenta as f64;
        if mae < mejor_dif {
            mejor_dif = mae;
            mejor = desplazamiento;
        }
    }
    println!(
        "PARIDAD resampleo 44,1→48 nativo vs FFmpeg aresample: MAE={mejor_dif:.3} LSB con desplazamiento {mejor} muestras; longitudes {} vs {}",
        nativo.frames(),
        ffmpeg.frames()
    );
    assert!(mejor_dif < 64.0, "MAE={mejor_dif} LSB");
    std::fs::remove_dir_all(dir).unwrap();
}
