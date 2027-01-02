//! Cierre de rechazos de exportación sin FFmpeg: subtítulos
//! dentro del MP4 máster propio (`tx3g`/`mov_text`, QC cue a
//! cue releyendo el archivo) y bitrate fijo como superficie
//! tipada con abstención declarada mientras la ruta comprimida
//! no exponga el control de tasa del encoder.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_export::formatos::parsear_mp4;
use douno_export::{
    BitrateFijo, CueNativo, FormatoSubtitulos, OpcionesNativas, PresetNativo,
    exportar_preset_nativo, exportar_preset_nativo_con_bitrate,
};
use douno_media_io::native::{self, Pcm};

const W: usize = 160;
const H: usize = 90;

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-mov-text-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Proyecto 160×90@30, 60 cuadros (2 s), música tono 220 Hz.
fn proyecto(dir: &Path) -> Project {
    let mut bytes = format!("YUV4MPEG2 W{W} H{H} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for i in 0..60u8 {
        bytes.extend(b"FRAME\n");
        let mut semilla = 0x1234_5678u32 ^ u32::from(i).wrapping_mul(0x9e37_79b9);
        let luma: Vec<u8> = (0..W * H)
            .map(|_| {
                semilla ^= semilla << 13;
                semilla ^= semilla >> 17;
                semilla ^= semilla << 5;
                40 + (semilla % 180) as u8
            })
            .collect();
        bytes.extend(luma);
        bytes.extend(vec![90; W * H / 4]);
        bytes.extend(vec![170; W * H / 4]);
    }
    let a = dir.join("a.y4m");
    std::fs::write(&a, bytes).unwrap();
    let data: Vec<i16> = (0..96_000)
        .flat_map(|i| {
            let v =
                (0.25 * (2.0 * std::f64::consts::PI * 220.0 * i as f64 / 48_000.0).sin() * 32767.0)
                    .round() as i16;
            [v, v]
        })
        .collect();
    let mut wav = Cursor::new(Vec::new());
    native::write_wav(&mut wav, &Pcm { channels: 2, data }, 96_000).unwrap();
    let music = dir.join("musica.wav");
    std::fs::write(&music, wav.into_inner()).unwrap();
    Project {
        schema: SCHEMA,
        seed: 1,
        tone: "test".into(),
        profile: OutputProfile {
            width: W as u32,
            height: H as u32,
            fps: Rational { num: 30, den: 1 },
        },
        music,
        music_map: MusicMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "mov_text".into(),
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
            id: "a".into(),
            path: a,
            map: ClipMap {
                schema: SCHEMA,
                hash: String::new(),
                analyzer: "mov_text".into(),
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
                asset_id: "a".into(),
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

/// Cues con hueco inicial y hueco entre cues, alineados a ms.
fn opciones_con_cues() -> OpcionesNativas {
    OpcionesNativas {
        subtitulos: vec![
            CueNativo {
                inicio: 12_000,
                fin: 48_000,
                lineas: vec!["Hola ñandú".into()],
            },
            CueNativo {
                inicio: 60_000,
                fin: 96_000,
                lineas: vec!["Segunda línea".into(), "¡sí!".into()],
            },
        ],
        formatos_subtitulos: vec![FormatoSubtitulos::Srt],
        ..Default::default()
    }
}

#[test]
fn mp4_master_lleva_subtitulos_dentro_verificados() {
    let dir = tmpdir("master");
    let p = proyecto(&dir);
    let out = dir.join("entrega.mp4");
    let informe =
        exportar_preset_nativo(&p, &out, false, &opciones_con_cues(), PresetNativo::Mp4Pcm)
            .unwrap();
    println!("detalle: {}", informe.qc.detalle);
    assert!(
        informe
            .qc
            .detalle
            .contains("text tx3g 2 cues dentro del archivo"),
        "{}",
        informe.qc.detalle
    );
    // Relectura independiente del archivo producido.
    let parseado = parsear_mp4(&out).unwrap();
    assert_eq!(parseado.pistas.len(), 3);
    let t = &parseado.pistas[2];
    assert_eq!((t.handler.as_str(), t.codec.as_str()), ("text", "tx3g"));
    assert_eq!((t.timescale, t.duracion), (48_000, 96_000));
    assert_eq!(t.cues_texto.len(), 2);
    assert_eq!(
        (
            t.cues_texto[0].inicio,
            t.cues_texto[0].fin,
            t.cues_texto[0].texto.as_str()
        ),
        (12_000, 48_000, "Hola ñandú")
    );
    assert_eq!(
        (
            t.cues_texto[1].inicio,
            t.cues_texto[1].fin,
            t.cues_texto[1].texto.as_str()
        ),
        (60_000, 96_000, "Segunda línea\n¡sí!")
    );
    // El sidecar pedido sigue viajando aparte: nada se pierde.
    assert!(dir.join("entrega.srt").exists());
    assert_eq!(informe.archivos.len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mp4_master_sin_cues_no_inventa_pista_de_texto() {
    let dir = tmpdir("sin-cues");
    let p = proyecto(&dir);
    let out = dir.join("entrega.mp4");
    exportar_preset_nativo(
        &p,
        &out,
        false,
        &OpcionesNativas::default(),
        PresetNativo::Mp4Pcm,
    )
    .unwrap();
    let parseado = parsear_mp4(&out).unwrap();
    assert_eq!(parseado.pistas.len(), 2);
    assert!(parseado.pistas.iter().all(|p| p.codec != "tx3g"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn distribucion_lleva_subtitulos_dentro_y_aparte() {
    let dir = tmpdir("distribucion");
    let p = proyecto(&dir);
    let out = dir.join("entrega.mp4");
    let informe = exportar_preset_nativo(
        &p,
        &out,
        false,
        &opciones_con_cues(),
        PresetNativo::Mp4Distribucion,
    )
    .unwrap();
    println!("detalle: {}", informe.qc.detalle);
    assert!(
        informe
            .qc
            .detalle
            .contains("subtítulos (2 cues) dentro del archivo como pista de texto"),
        "{}",
        informe.qc.detalle
    );
    assert!(dir.join("entrega.srt").exists(), "sidecar presente");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bitrate_fijo_honrado_y_abstenciones() {
    let dir = tmpdir("bitrate");
    let p = proyecto(&dir);
    let pedido = BitrateFijo {
        video_kbps: 400,
        audio_kbps: 128,
    };
    // En la ruta comprimida: entrega con control de tasa propio
    // y QC ±10 % sobre el kbps medido en lo producido.
    let out = dir.join("fijo.mp4");
    let informe = exportar_preset_nativo_con_bitrate(
        &p,
        &out,
        false,
        &OpcionesNativas::default(),
        PresetNativo::Mp4Distribucion,
        Some(pedido),
    )
    .unwrap();
    println!("bitrate fijo: {}", informe.qc.detalle);
    assert!(out.exists());
    // En un preset que no comprime: abstención con el motivo.
    let err = exportar_preset_nativo_con_bitrate(
        &p,
        &dir.join("master.mp4"),
        false,
        &OpcionesNativas::default(),
        PresetNativo::Mp4Pcm,
        Some(pedido),
    )
    .unwrap_err();
    assert!(err.to_string().contains("no comprime"), "{err}");
    assert!(!dir.join("master.mp4").exists());
    // Fuera del perfil declarado: abstención de perfil.
    for malo in [
        BitrateFijo {
            video_kbps: 0,
            audio_kbps: 160,
        },
        BitrateFijo {
            video_kbps: 8000,
            audio_kbps: 16,
        },
        BitrateFijo {
            video_kbps: 999_999,
            audio_kbps: 160,
        },
    ] {
        let err = exportar_preset_nativo_con_bitrate(
            &p,
            &dir.join("x.mp4"),
            false,
            &OpcionesNativas::default(),
            PresetNativo::Mp4Distribucion,
            Some(malo),
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("fuera del perfil declarado"),
            "{err}"
        );
        assert!(!dir.join("x.mp4").exists());
    }
    // Sin bitrate pedido es la entrega de siempre.
    let out = dir.join("normal.mp4");
    let informe = exportar_preset_nativo_con_bitrate(
        &p,
        &out,
        false,
        &OpcionesNativas::default(),
        PresetNativo::Mp4Pcm,
        None,
    )
    .unwrap();
    assert_eq!(informe.qc.cuadros, 60);
    // Contrato QC del bitrate ya honrado: ±10 % declarado.
    assert!(pedido.honrado_por(410.0, 130.0));
    assert!(pedido.honrado_por(365.0, 140.0));
    assert!(!pedido.honrado_por(300.0, 128.0));
    assert!(!pedido.honrado_por(400.0, 96.0));
    assert!(!pedido.honrado_por(f64::NAN, 128.0));
    let _ = std::fs::remove_dir_all(&dir);
}
