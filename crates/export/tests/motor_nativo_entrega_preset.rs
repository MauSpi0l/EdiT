//! Preset de entrega nativa + QC y subtítulos quemados de cues,
//! sin FFmpeg: los tres presets (máster Y4M+WAV, MP4 PCM,
//! PNG+WAV) con loudness propio, reparseo del archivo producido,
//! hash, y abstención antes de crear archivos.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_export::formatos::{leer_png, parsear_mp4, yuv420_a_rgb};
use douno_export::{
    CueNativo, FormatoSubtitulos, OpcionesNativas, PresetNativo, exportar_preset_nativo,
    render_nativo_con,
};
use douno_media_io::native::{self, Pcm, Y4m};

const W: usize = 160;
const H: usize = 90;

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-entrega-preset-{tag}-{}-{}",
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
        bytes.extend(vec![60 + i; W * H]);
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
            analyzer: "preset".into(),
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
                analyzer: "preset".into(),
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

fn opciones_con_cues() -> OpcionesNativas {
    OpcionesNativas {
        subtitulos: vec![
            CueNativo {
                inicio: 0,
                fin: 48_000,
                lineas: vec!["Hola ñandú".into()],
            },
            CueNativo {
                inicio: 48_000,
                fin: 96_000,
                lineas: vec!["Segunda línea".into(), "¡sí!".into()],
            },
        ],
        formatos_subtitulos: vec![FormatoSubtitulos::Srt],
        subtitulos_quemados: true,
        ..Default::default()
    }
}

#[test]
fn preset_mp4_pcm_con_qc_y_cues_quemados() {
    let dir = tmpdir("mp4");
    let p = proyecto(&dir);
    let out = dir.join("entrega.mp4");
    let informe =
        exportar_preset_nativo(&p, &out, false, &opciones_con_cues(), PresetNativo::Mp4Pcm)
            .unwrap();
    println!(
        "preset {} qc: {} cuadros {} muestras {:.3} s LUFS {:?} TP {:?} detalle {}",
        informe.preset.nombre(),
        informe.qc.cuadros,
        informe.qc.muestras,
        informe.qc.duracion_s,
        informe.qc.medicion.integrada_lufs,
        informe.qc.medicion.true_peak_dbtp,
        informe.qc.detalle
    );
    assert_eq!((informe.qc.cuadros, informe.qc.muestras), (60, 96_000));
    assert_eq!(informe.informe.subtitulos_quemados, 2);
    // Loudness del preset (−14 LUFS) alcanzado y medido en QC.
    let lufs = informe.qc.medicion.integrada_lufs.unwrap();
    assert!((lufs + 14.0).abs() < 0.6, "LUFS {lufs}");
    assert!(informe.qc.medicion.true_peak_dbtp.unwrap() <= -0.9);
    // Archivos: mp4 + sidecar srt, con hash de 64 hex.
    assert_eq!(informe.archivos.len(), 2);
    assert!(
        informe
            .archivos
            .iter()
            .all(|a| a.sha256.len() == 64 && a.bytes > 0)
    );
    assert!(dir.join("entrega.srt").exists());
    // Sin staging residual.
    assert!(
        std::fs::read_dir(&dir).unwrap().all(|e| !e
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains("staging"))
    );
    // Reparseo independiente + glifos quemados en el cuadro 0:
    // píxeles blancos de la barra baja presentes en RGB.
    let parseado = parsear_mp4(&out).unwrap();
    assert_eq!(parseado.pistas[0].muestras, 60);
    let datos = std::fs::read(&out).unwrap();
    // Primer cuadro tras ftyp+mdat header: buscar blancos (235,235,235 aprox).
    let blancos = datos
        .windows(3)
        .filter(|w| w[0] > 230 && w[1] > 230 && w[2] > 230)
        .count();
    assert!(blancos > 100, "glifos quemados en MP4: {blancos}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preset_png_wav_y_master_con_qc() {
    let dir = tmpdir("png");
    let p = proyecto(&dir);
    let out = dir.join("secuencia");
    let informe =
        exportar_preset_nativo(&p, &out, false, &opciones_con_cues(), PresetNativo::PngWav)
            .unwrap();
    assert_eq!((informe.qc.cuadros, informe.qc.muestras), (60, 96_000));
    // 60 PNG + audio.wav + subtitulos.srt, todos hasheados.
    assert_eq!(informe.archivos.len(), 62);
    let png0 = std::fs::read(out.join("cuadro_000000.png")).unwrap();
    let (w, h, rgb) = leer_png(&png0).unwrap();
    assert_eq!((w, h), (160, 90));
    assert_eq!(rgb.len(), 160 * 90 * 3);
    // Píxeles exactos contra el render Y4M del mismo proyecto.
    let y4m_out = dir.join("master.y4m");
    let master = exportar_preset_nativo(
        &p,
        &y4m_out,
        false,
        &opciones_con_cues(),
        PresetNativo::MasterY4mWav,
    )
    .unwrap();
    assert_eq!(master.qc.cuadros, 60);
    let mut y4m = Y4m::open(&y4m_out).unwrap();
    let mut frame = Vec::new();
    y4m.read_ordinal(0, &mut frame).unwrap();
    assert_eq!(
        rgb,
        yuv420_a_rgb(&frame, W, H).unwrap(),
        "PNG = cuadro Y4M exacto"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn abstenciones_preset_y_cues_sin_crear_archivos() {
    let dir = tmpdir("abst");
    let p = proyecto(&dir);
    // Extensión que no casa con el preset.
    let err = exportar_preset_nativo(
        &p,
        &dir.join("x.y4m"),
        false,
        &OpcionesNativas::default(),
        PresetNativo::Mp4Pcm,
    )
    .unwrap_err();
    assert!(err.to_string().contains("espera salida .mp4"), "{err}");
    assert!(!dir.join("x.y4m").exists());
    // Salida existente.
    std::fs::write(dir.join("ya.mp4"), b"x").unwrap();
    assert!(
        exportar_preset_nativo(
            &p,
            &dir.join("ya.mp4"),
            false,
            &OpcionesNativas::default(),
            PresetNativo::Mp4Pcm
        )
        .is_err()
    );
    // Cue con carácter fuera de repertorio quemado: nombra el cue.
    let mut opciones = opciones_con_cues();
    opciones.subtitulos[1].lineas = vec!["Precio €5".into()];
    let err = render_nativo_con(&p, &dir.join("s.y4m"), false, &opciones).unwrap_err();
    assert!(
        err.to_string().contains("cue 1") && err.to_string().contains('€'),
        "{err}"
    );
    assert!(!dir.join("s.y4m").exists() && !dir.join("s.wav").exists());
    // Quemados sin cues.
    let opciones = OpcionesNativas {
        subtitulos_quemados: true,
        ..Default::default()
    };
    assert!(render_nativo_con(&p, &dir.join("t.y4m"), false, &opciones).is_err());
    assert!(!dir.join("t.y4m").exists());
    // Solape cue/título en la barra baja.
    let mut opciones = opciones_con_cues();
    opciones.titulos = vec![douno_export::TituloNativo {
        inicio: 0,
        fin: 48_000,
        texto: "Título".into(),
    }];
    assert!(render_nativo_con(&p, &dir.join("u.y4m"), false, &opciones).is_err());
    assert!(!dir.join("u.y4m").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
