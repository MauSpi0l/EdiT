//! Color (grade/LUT) y subtítulos (sidecars SRT/VTT/TTML) en la
//! salida nativa Y4M+WAV sin FFmpeg, con abstención previa sin
//! crear archivos y prueba desde el journal del editor (pista de
//! subtítulos aprobada con digest, undo exacto, cues → entrega
//! nativa → reimporte). No requiere FFmpeg.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use douno_color::{Grade, PreviewGrade};
use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_export::{
    Backend, CueNativo, FormatoSubtitulos, OpcionesNativas, render_nativo_con, render_with,
};
use douno_media_io::native::{self, Pcm, Y4m};

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-motor-color-subs-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Proyecto 320×180 a 30 fps, 120 cuadros = 4 s, con gradiente de
/// luma y croma variado (para que el color se mida, no se afirme).
fn proyecto(dir: &Path) -> Project {
    let (w, h, frames) = (320usize, 180usize, 120usize);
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
            data: vec![4000; 192_000 * 2],
        },
        192_000,
    )
    .unwrap();
    let music = dir.join("musica.wav");
    std::fs::write(&music, wav.into_inner()).unwrap();
    let mapa = |duracion: u64| ClipMap {
        schema: SCHEMA,
        hash: String::new(),
        analyzer: "color-subs".into(),
        duration: duracion,
        motion: vec![],
        scene_candidates: vec![],
        voice_candidates: vec![],
        has_audio: false,
    };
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
            analyzer: "color-subs".into(),
            sample_rate: 48_000,
            duration: 192_000,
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
            map: mapa(192_000),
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

fn lut_calida(dir: &Path) -> PathBuf {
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
    let path = dir.join("calida.cube");
    std::fs::write(&path, texto).unwrap();
    path
}

fn cues() -> Vec<CueNativo> {
    vec![
        CueNativo {
            inicio: 48_000,
            fin: 96_000,
            lineas: vec!["Hola <mundo> & compañía".into()],
        },
        CueNativo {
            inicio: 120_000,
            fin: 168_000,
            lineas: vec!["Segunda línea".into(), "con dos renglones".into()],
        },
    ]
}

fn luma_media(path: &Path) -> f64 {
    let mut v = Y4m::open(path).unwrap();
    let mut frame = Vec::new();
    v.read_ordinal(60, &mut frame).unwrap();
    let y = &frame[..v.width * v.height];
    y.iter().map(|&b| f64::from(b)).sum::<f64>() / y.len() as f64
}

#[test]
fn color_y_subtitulos_en_salida_nativa() {
    let dir = tmpdir("completo");
    let project = proyecto(&dir);

    // Sin opciones: byte a byte la salida histórica.
    let base = dir.join("base.y4m");
    render_with(&project, &base, false, Backend::Native, "mpeg4").unwrap();
    let base2 = dir.join("base2.y4m");
    render_nativo_con(&project, &base2, false, &OpcionesNativas::default()).unwrap();
    assert_eq!(
        std::fs::read(&base).unwrap(),
        std::fs::read(&base2).unwrap(),
        "sin opciones la salida cambió"
    );

    // Grade (+1 EV) + LUT cálida + cues → tres sidecars.
    let out = dir.join("salida.y4m");
    let informe = render_nativo_con(
        &project,
        &out,
        false,
        &OpcionesNativas {
            grade: Some(PreviewGrade {
                grade: Grade {
                    exposure_ev: 1.0,
                    ..Grade::default()
                },
                ..PreviewGrade::default()
            }),
            lut_cube: Some(lut_calida(&dir)),
            subtitulos: cues(),
            formatos_subtitulos: vec![],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(informe.cuadros, 120);
    assert_eq!(informe.muestras, 192_000);
    assert!(
        informe.color.as_deref().unwrap().contains("compuestas"),
        "{:?}",
        informe.color
    );
    assert_eq!(informe.sidecars_subtitulos.len(), 3);

    // El color se mide: +1 EV sube la luma media de forma clara.
    let (antes, despues) = (luma_media(&base), luma_media(&out));
    println!("COLOR nativo: luma media {antes:.2} → {despues:.2} (+1 EV + LUT cálida)");
    assert!(despues > antes + 20.0, "{antes} → {despues}");

    // Reimporte de cada sidecar con el parser del editor: mismos
    // tiempos (ms) y mismo texto plano.
    for formato in [
        FormatoSubtitulos::Srt,
        FormatoSubtitulos::Vtt,
        FormatoSubtitulos::Ttml,
    ] {
        let path = out.with_extension(formato.extension());
        let texto = std::fs::read_to_string(&path).unwrap();
        let doc = douno_studio::subtitles::parse_auto(&texto)
            .unwrap_or_else(|e| panic!("reimporte {}: {e}\n{texto}", formato.extension()));
        assert_eq!(doc.cues.len(), 2, "{}", formato.extension());
        assert_eq!(doc.cues[0].start_ms, 1000);
        assert_eq!(doc.cues[0].end_ms, 2000);
        assert_eq!(doc.cues[0].plain_text(), "Hola <mundo> & compañía");
        assert_eq!(doc.cues[1].start_ms, 2500);
        assert_eq!(doc.cues[1].end_ms, 3500);
        assert_eq!(
            doc.cues[1].plain_lines(),
            vec!["Segunda línea".to_string(), "con dos renglones".to_string()]
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn abstenciones_sin_crear_archivos() {
    let dir = tmpdir("abstencion");
    let project = proyecto(&dir);
    let casos: Vec<(&str, OpcionesNativas)> = vec![
        (
            "cue fuera de la línea de tiempo",
            OpcionesNativas {
                subtitulos: vec![CueNativo {
                    inicio: 190_000,
                    fin: 240_000,
                    lineas: vec!["tarde".into()],
                }],
                ..Default::default()
            },
        ),
        (
            "cue no alineado al milisegundo",
            OpcionesNativas {
                subtitulos: vec![CueNativo {
                    inicio: 48_001,
                    fin: 96_000,
                    lineas: vec!["impar".into()],
                }],
                ..Default::default()
            },
        ),
        (
            "LUT inválida",
            OpcionesNativas {
                lut_cube: Some({
                    let p = dir.join("mala.cube");
                    std::fs::write(&p, "LUT_3D_SIZE 2\n0 0 0\n").unwrap();
                    p
                }),
                ..Default::default()
            },
        ),
        (
            "grade fuera de cotas",
            OpcionesNativas {
                grade: Some(PreviewGrade {
                    grade: Grade {
                        exposure_ev: 99.0,
                        ..Grade::default()
                    },
                    ..PreviewGrade::default()
                }),
                ..Default::default()
            },
        ),
    ];
    for (i, (nombre, opciones)) in casos.iter().enumerate() {
        let out = dir.join(format!("caso{i}.y4m"));
        let err = render_nativo_con(&project, &out, false, opciones).unwrap_err();
        assert!(
            err.to_string().contains("abstención de motor"),
            "{nombre}: {err}"
        );
        for ext in ["y4m", "wav", "srt", "vtt", "ttml"] {
            assert!(
                !out.with_extension(ext).exists(),
                "{nombre}: se creó .{ext} en abstención"
            );
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Desde el editor: pista importada al journal con motivos+digest
/// (digest alterado no publica), undo exacto, redo, y los cues de
/// la pista alimentan la entrega nativa; el sidecar reimportado
/// devuelve los mismos cues.
#[test]
fn journal_pista_a_entrega_nativa_con_undo() {
    use douno_studio::{commands, migration, primitivas};

    let dir = tmpdir("journal");
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo");
    for name in [
        "red.mp4",
        "blue.mp4",
        "green.mp4",
        "music.wav",
        "production.studio.json",
    ] {
        std::fs::copy(demo.join(name), dir.join(name)).unwrap();
    }
    migration::migrate(&dir.join("production.studio.json"), &dir.join("v2.json")).unwrap();
    let journal = dir.join("journal");
    commands::init(&dir.join("v2.json"), &journal).unwrap();
    let antes = commands::status(&journal).unwrap();

    let srt = "1\n00:00:01,000 --> 00:00:02,000\nHola desde el journal\n\n\
               2\n00:00:02,500 --> 00:00:03,500\nSegunda línea\ncon dos renglones\n\n";
    let op = primitivas::op_importar_subtitulos(srt, Some("srt")).unwrap();
    let preview = primitivas::preview(&journal, &op).unwrap();
    assert!(!preview["motivos"].as_array().unwrap().is_empty());
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    assert!(primitivas::commit(&journal, op.clone(), &"0".repeat(64)).is_err());
    assert_eq!(
        commands::status(&journal).unwrap().revision,
        antes.revision,
        "digest alterado publicó algo"
    );
    primitivas::commit(&journal, op, &approval).unwrap();
    let view = commands::view(&journal).unwrap();
    let guardada = primitivas::pista_subtitulos(&view.document)
        .unwrap()
        .expect("pista tras commit");
    assert_eq!(guardada.pista.cues.len(), 2);
    let con_pista = commands::status(&journal).unwrap();

    // Undo exacto: hash del documento y pista fuera; redo la devuelve.
    commands::commit(
        &journal,
        commands::Request {
            expected_revision: con_pista.revision,
            request_id: "undo-pista".into(),
            change: commands::Action::Undo,
        },
    )
    .unwrap();
    let deshecho = commands::status(&journal).unwrap();
    assert_eq!(deshecho.document_sha256, antes.document_sha256);
    let view = commands::view(&journal).unwrap();
    assert!(
        primitivas::pista_subtitulos(&view.document)
            .unwrap()
            .is_none()
    );
    commands::commit(
        &journal,
        commands::Request {
            expected_revision: deshecho.revision,
            request_id: "redo-pista".into(),
            change: commands::Action::Redo,
        },
    )
    .unwrap();
    assert_eq!(
        commands::status(&journal).unwrap().document_sha256,
        con_pista.document_sha256
    );

    // Cues de la pista → entrega nativa (proyecto de 4 s los cubre).
    let cues: Vec<CueNativo> = guardada
        .pista
        .cues
        .iter()
        .map(|cue| CueNativo {
            inicio: cue.inicio,
            fin: cue.fin,
            lineas: cue
                .lineas
                .iter()
                .map(|linea| {
                    linea
                        .iter()
                        .map(|tramo| tramo.texto.as_str())
                        .collect::<String>()
                })
                .collect(),
        })
        .collect();
    let project = proyecto(&dir);
    let out = dir.join("journal.y4m");
    let informe = render_nativo_con(
        &project,
        &out,
        false,
        &OpcionesNativas {
            subtitulos: cues.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(informe.sidecars_subtitulos.len(), 3);
    // El SRT nativo reimporta a los mismos cues de la pista.
    let texto = std::fs::read_to_string(out.with_extension("srt")).unwrap();
    assert_eq!(douno_export::parse_srt_cues(&texto).unwrap(), cues);
    // Y coincide en cues con la exportación del propio journal.
    let del_journal = primitivas::exportar_subtitulos(&journal, "srt").unwrap();
    assert_eq!(
        douno_export::parse_srt_cues(&del_journal).unwrap(),
        cues,
        "sidecar nativo vs exportación del journal"
    );
    println!(
        "JOURNAL→NATIVO: pista digest {}…, undo/redo exactos, 3 sidecars reimportados",
        &guardada.digest[..12]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Música WAV PCM16 a 44,1 kHz: la entrega nativa la resamplea con
/// el resampleador propio (sinc Blackman) sin FFmpeg; el sidecar
/// sale a 48 kHz con la duración exacta y el nivel conservado.
#[test]
fn musica_44100_resampleada_en_salida_nativa() {
    let dir = tmpdir("44100");
    let mut project = proyecto(&dir);
    // WAV estéreo 44,1 kHz, seno 440 Hz amplitud 0,4, 4 s.
    let frames = 44_100 * 4usize;
    let mut bytes = Vec::new();
    let data_len = (frames * 2 * 2) as u32;
    bytes.extend(b"RIFF");
    bytes.extend((36 + data_len).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(2u16.to_le_bytes());
    bytes.extend(44_100u32.to_le_bytes());
    bytes.extend((44_100u32 * 4).to_le_bytes());
    bytes.extend(4u16.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data_len.to_le_bytes());
    for i in 0..frames {
        let v = ((2.0 * std::f64::consts::PI * 440.0 * i as f64 / 44_100.0).sin() * 0.4 * 32767.0)
            .round() as i16;
        bytes.extend(v.to_le_bytes());
        bytes.extend(v.to_le_bytes());
    }
    let musica = dir.join("musica44100.wav");
    std::fs::write(&musica, bytes).unwrap();
    project.music = musica;
    let out = dir.join("salida44100.y4m");
    render_with(&project, &out, false, Backend::Native, "mpeg4").unwrap();
    let sidecar = native::read_wav(&out.with_extension("wav")).unwrap();
    assert_eq!(sidecar.channels, 2);
    assert_eq!(sidecar.frames(), 192_000);
    let mono = sidecar.mono();
    let tramo = &mono[48_000..144_000];
    let rms = (tramo.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>() / tramo.len() as f64)
        .sqrt();
    println!("RESAMPLE entrega: RMS sidecar={rms:.4} (esperado 0,4/√2=0,2828)");
    assert!((rms - 0.2828).abs() < 0.005, "RMS={rms}");
    std::fs::remove_dir_all(dir).unwrap();
}
