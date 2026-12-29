//! E2E editor → salida nativa: primitivas journaladas (keying,
//! sólido motion, limpieza, entrega_nativa con fundido/título/
//! loudness) con preview/digest/undo exacto por paso, puente
//! `opciones_nativas` y QC del Y4M+WAV producido por
//! `render_con` sin FFmpeg.

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_studio::{
    audio_cleanup,
    commands::{self, Action, Edit, Request},
    migration, panel, primitivas,
};
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

const RED: &str = "v:8cf4422ae61ce38038243bbb";
const FRAMES: u64 = 360;

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Fixture {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "studio-entrega-nativa-e2e-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo");
        for f in [
            "red.mp4",
            "blue.mp4",
            "green.mp4",
            "music.wav",
            "production.studio.json",
        ] {
            fs::copy(demo.join(f), p.join(f)).unwrap();
        }
        migration::migrate(&p.join("production.studio.json"), &p.join("v2.json")).unwrap();
        commands::init(&p.join("v2.json"), &p.join("journal")).unwrap();
        Self(p)
    }
    fn journal(&self) -> PathBuf {
        self.0.join("journal")
    }
    fn source(&self, id: &str) -> String {
        let view = commands::view(&self.journal()).unwrap();
        let item = view
            .document
            .sequence
            .tracks
            .iter()
            .flat_map(|t| &t.items)
            .find(|i| i.id == id)
            .unwrap();
        let douno_core::project_v2::Source::Media(sha) = &item.source else {
            panic!("media")
        };
        sha.clone()
    }
    /// Preview con motivos → digest alterado rechaza → commit →
    /// undo restaura hash exacto → redo. Avanza 3 revisiones.
    fn paso(&self, rev: u64, op: Edit) -> u64 {
        let antes = commands::status(&self.journal()).unwrap();
        assert_eq!(antes.revision, rev);
        let preview = primitivas::preview(&self.journal(), &op).unwrap();
        assert!(
            !preview["motivos"].as_array().unwrap().is_empty(),
            "paso sin motivos"
        );
        let approval = preview["approval_sha256"].as_str().unwrap().to_string();
        assert!(primitivas::commit(&self.journal(), op.clone(), &"0".repeat(64)).is_err());
        let out = primitivas::commit(&self.journal(), op, &approval).unwrap();
        let receipt: commands::Receipt = serde_json::from_value(out["receipt"].clone()).unwrap();
        let accion = |r: u64, id: &str, change: Action| {
            commands::commit(
                &self.journal(),
                Request {
                    expected_revision: r,
                    request_id: id.into(),
                    change,
                },
            )
            .unwrap()
        };
        accion(rev + 1, &format!("undo-{rev}"), Action::Undo);
        assert_eq!(
            commands::status(&self.journal()).unwrap().document_sha256,
            antes.document_sha256,
            "undo exacto"
        );
        accion(rev + 2, &format!("redo-{rev}"), Action::Redo);
        assert_eq!(
            commands::status(&self.journal()).unwrap().document_sha256,
            receipt.document_sha256
        );
        rev + 3
    }
}

/// Proyecto nativo sintético de 360 cuadros (2 clips de 180) que
/// casa la duración del documento demo; música tono+hum 12 s.
fn proyecto_nativo(dir: &Path) -> Project {
    let (w, h) = (160usize, 90usize);
    let clip = |nombre: &str, y: u8| {
        let mut bytes = format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
        for _ in 0..180 {
            bytes.extend(b"FRAME\n");
            bytes.extend(vec![y; w * h]);
            bytes.extend(vec![90; w * h / 4]);
            bytes.extend(vec![170; w * h / 4]);
        }
        let path = dir.join(nombre);
        fs::write(&path, bytes).unwrap();
        path
    };
    let a = clip("a.y4m", 60);
    let b = clip("b.y4m", 180);
    let data: Vec<i16> = (0..576_000)
        .map(|i| {
            let t = i as f64 / 48_000.0;
            let v = 0.3 * (2.0 * std::f64::consts::PI * 220.0 * t).sin()
                + 0.15 * (2.0 * std::f64::consts::PI * 50.0 * t).sin();
            (v * 32767.0).round() as i16
        })
        .collect();
    let mut wav = Cursor::new(Vec::new());
    douno_media_io::native::write_wav(
        &mut wav,
        &douno_media_io::native::Pcm {
            channels: 2,
            data: data.iter().flat_map(|&v| [v, v]).collect(),
        },
        576_000,
    )
    .unwrap();
    let music = dir.join("musica.wav");
    fs::write(&music, wav.into_inner()).unwrap();
    let asset = |id: &str, path: PathBuf| Asset {
        id: id.into(),
        path,
        map: ClipMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "e2e".into(),
            duration: 288_000,
            motion: vec![],
            scene_candidates: vec![],
            voice_candidates: vec![],
            has_audio: false,
        },
    };
    Project {
        schema: SCHEMA,
        seed: 1,
        tone: "e2e".into(),
        profile: OutputProfile {
            width: w as u32,
            height: h as u32,
            fps: Rational { num: 30, den: 1 },
        },
        music,
        music_map: MusicMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "e2e".into(),
            sample_rate: 48_000,
            duration: 576_000,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![asset("a", a), asset("b", b)],
        tracks: vec![Track {
            id: 1,
            kind: TrackKind::Video,
            clips: vec![
                Clip {
                    id: 1,
                    asset_id: "a".into(),
                    start_frame: 0,
                    frames: 180,
                    source_start: 0,
                    locked: false,
                },
                Clip {
                    id: 2,
                    asset_id: "b".into(),
                    start_frame: 180,
                    frames: 180,
                    source_start: 0,
                    locked: false,
                },
            ],
        }],
        commands: vec![],
        notes: vec![],
    }
}

#[test]
fn e2e_journal_a_salida_nativa_con_qc() {
    let f = Fixture::new();
    let mut rev = 0;
    rev = f.paso(
        rev,
        Edit::SetPrimitive {
            registro: primitivas::Registro::nuevo(
                "keying:red".into(),
                "keying".into(),
                Some(RED.into()),
                Some(f.source(RED)),
                serde_json::to_value(douno_linear_render::keying::Keyer::default()).unwrap(),
                vec!["keying croma con despill".into()],
            )
            .unwrap(),
        },
    );
    rev = f.paso(
        rev,
        panel::op_solido(
            "sol:iris",
            &panel::Solido {
                start: 0,
                end: 150,
                rgb_milli: [650, 630, 960],
                blend: "multiply".into(),
                easing: "geodesica".into(),
                opacity_keys: vec![panel::ClaveMilli {
                    frame: 0,
                    valor_milli: 400,
                }],
            },
        )
        .unwrap(),
    );
    // Limpieza sin normalización propia: el loudness lo pide la
    // entrega (conflicto doble se abstiene en el puente).
    let limpieza = audio_cleanup::Cleanup {
        declick: Some(douno_audio_analysis::cleanup::Declick::default()),
        dehum: Some(douno_audio_analysis::cleanup::Dehum {
            auto: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let payload = serde_json::to_value(&limpieza).unwrap();
    rev = f.paso(
        rev,
        Edit::SetPrimitive {
            registro: primitivas::Registro::nuevo(
                "limpieza:dialogo".into(),
                "audio_cleanup".into(),
                None,
                None,
                payload.clone(),
                primitivas::motivos_de("audio_cleanup", &payload),
            )
            .unwrap(),
        },
    );
    rev = f.paso(
        rev,
        primitivas::op_entrega_nativa(&primitivas::EntregaNativa {
            fundido_cruzado_cuadros: 9,
            titulos: vec![primitivas::TituloEntrega {
                inicio: 0,
                fin: 48_000,
                texto: "Hola ñandú".into(),
            }],
            loudness: Some(primitivas::LoudnessEntrega {
                objetivo_lufs: -16.0,
                techo_dbtp: -1.5,
                deficit_maximo_lu: 0.5,
            }),
            subtitulos_quemados: false,
            preset: None,
            entrega_unificada: false,
        })
        .unwrap(),
    );
    let _ = rev;

    let view = commands::view(&f.journal()).unwrap();
    let opciones = primitivas::opciones_nativas(&view.document, FRAMES, None).unwrap();
    assert_eq!(opciones.efectos.len(), 1, "keying del journal");
    assert_eq!(opciones.capas_motion.len(), 1, "sólido del journal");
    assert_eq!(opciones.fundido_cruzado_cuadros, 9);
    assert_eq!(opciones.titulos.len(), 1);
    assert!(opciones.loudness.is_some() && opciones.limpieza.is_some());

    let p = proyecto_nativo(&f.0);
    let out = f.0.join("salida.y4m");
    let informe = douno_export::render_nativo_con(&p, &out, false, &opciones).unwrap();
    println!(
        "informe: cuadros {} muestras {} transiciones {} títulos {} capas {} efectos {} limpieza {:?}",
        informe.cuadros,
        informe.muestras,
        informe.transiciones,
        informe.titulos_quemados,
        informe.capas_motion,
        informe.efectos_vfx,
        informe.limpieza
    );
    assert_eq!((informe.cuadros, informe.muestras), (360, 576_000));
    assert_eq!(informe.transiciones, 1);
    assert_eq!(informe.titulos_quemados, 1);
    assert_eq!(informe.capas_motion, 1);
    assert_eq!(informe.efectos_vfx, 1);
    assert!(informe.loudness.is_some());
    assert_eq!(
        informe.limpieza.as_deref(),
        Some(&["declick".to_string(), "dehum_auto_50hz_x4".to_string()][..])
    );
    // QC del archivo: Y4M con 360 cuadros y WAV de 576 000 muestras.
    let y4m = douno_media_io::native::Y4m::open(&out).unwrap();
    assert_eq!(y4m.frame_count(), 360);
    let wav = douno_media_io::native::read_wav48(&out.with_extension("wav")).unwrap();
    assert_eq!(wav.data.len() / wav.channels as usize, 576_000);
}

/// E2E preset + cues quemados desde el editor: pista SRT
/// journalada + entrega_nativa {preset mp4_pcm, subtitulos
/// quemados} con preview/digest/undo exacto por paso; el puente
/// emite opciones y preset, y la entrega produce MP4 máster con
/// QC (cuadros/muestras/LUFS/hash) sin FFmpeg.
#[test]
fn e2e_preset_mp4_y_cues_quemados_desde_journal() {
    let f = Fixture::new();
    let srt = "1\n00:00:00,000 --> 00:00:02,000\nHola ñandú\n\n\
               2\n00:00:02,000 --> 00:00:04,000\nSegunda línea\n";
    let mut rev = f.paso(
        0,
        primitivas::op_importar_subtitulos(srt, Some("srt")).unwrap(),
    );
    rev = f.paso(
        rev,
        primitivas::op_entrega_nativa(&primitivas::EntregaNativa {
            fundido_cruzado_cuadros: 0,
            titulos: vec![],
            loudness: None,
            subtitulos_quemados: true,
            preset: Some("mp4_pcm".into()),
            entrega_unificada: false,
        })
        .unwrap(),
    );
    let _ = rev;
    let view = commands::view(&f.journal()).unwrap();
    // Catálogo del panel: la capacidad se ve en la interfaz.
    let catalogo = panel::catalogo().to_string();
    assert!(
        catalogo.contains("MP4 máster sin comprimir") && catalogo.contains("Entrega profesional")
    );
    let opciones = primitivas::opciones_nativas(&view.document, FRAMES, None).unwrap();
    assert_eq!(opciones.subtitulos.len(), 2, "cues del journal");
    assert!(opciones.subtitulos_quemados);
    let preset_nombre = primitivas::preset_entrega_nativa(&view.document)
        .unwrap()
        .expect("preset journalado");
    let preset = douno_export::PresetNativo::desde_nombre(&preset_nombre).unwrap();
    let p = proyecto_nativo(&f.0);
    let out = f.0.join("entrega.mp4");
    let informe = douno_export::exportar_preset_nativo(&p, &out, false, &opciones, preset).unwrap();
    println!(
        "E2E preset {}: {} cuadros {} muestras LUFS {:?} TP {:?} {}",
        informe.preset.nombre(),
        informe.qc.cuadros,
        informe.qc.muestras,
        informe.qc.medicion.integrada_lufs,
        informe.qc.medicion.true_peak_dbtp,
        informe.qc.detalle
    );
    assert_eq!((informe.qc.cuadros, informe.qc.muestras), (360, 576_000));
    assert_eq!(informe.informe.subtitulos_quemados, 2);
    let lufs = informe.qc.medicion.integrada_lufs.unwrap();
    assert!((lufs + 14.0).abs() < 0.6, "loudness del preset: {lufs}");
    assert!(informe.archivos.iter().all(|a| a.sha256.len() == 64));
    // Sidecars de la pista junto al MP4 (srt/vtt/ttml por defecto).
    for ext in ["srt", "vtt", "ttml"] {
        assert!(out.with_extension(ext).exists(), "sidecar {ext}");
    }
}

/// E2E preset de distribución desde el editor: entrega_nativa
/// {preset mp4_distribucion} journalada con preview/digest/undo
/// por paso; el puente resuelve el preset y la entrega produce
/// el MP4 comprimido propio con QC por re-decodificación
/// (cuadros exactos, volumen medido sobre lo producido), sin
/// FFmpeg y sin nombrar el backend en la superficie.
#[test]
fn e2e_preset_distribucion_desde_journal() {
    let f = Fixture::new();
    let rev = f.paso(
        0,
        primitivas::op_entrega_nativa(&primitivas::EntregaNativa {
            preset: Some("mp4_distribucion".into()),
            ..Default::default()
        })
        .unwrap(),
    );
    let _ = rev;
    let view = commands::view(&f.journal()).unwrap();
    let catalogo = panel::catalogo().to_string();
    assert!(catalogo.contains("MP4 de distribución (comprimido)"));
    let opciones = primitivas::opciones_nativas(&view.document, FRAMES, None).unwrap();
    let preset_nombre = primitivas::preset_entrega_nativa(&view.document)
        .unwrap()
        .expect("preset journalado");
    let preset = douno_export::PresetNativo::desde_nombre(&preset_nombre).unwrap();
    assert_eq!(preset, douno_export::PresetNativo::Mp4Distribucion);
    let p = proyecto_nativo(&f.0);
    let out = f.0.join("distribucion.mp4");
    let informe = douno_export::exportar_preset_nativo(&p, &out, false, &opciones, preset).unwrap();
    println!(
        "E2E distribución: {} cuadros {} muestras LUFS {:?} {}",
        informe.qc.cuadros,
        informe.qc.muestras,
        informe.qc.medicion.integrada_lufs,
        informe.qc.detalle
    );
    assert_eq!((informe.qc.cuadros, informe.qc.muestras), (360, 576_000));
    let lufs = informe.qc.medicion.integrada_lufs.unwrap();
    assert!(
        (lufs + 14.0).abs() < 1.0,
        "volumen de la distribución: {lufs}"
    );
    assert!(
        informe
            .archivos
            .iter()
            .all(|a| a.sha256.len() == 64 && a.path.exists())
    );
    // Re-decodificación independiente con el motor propio.
    let (info, cuadros, audio) = douno_media_io::distribucion::verificar(&out).unwrap();
    assert_eq!(cuadros, 360);
    assert_eq!(info.codec_video.as_deref(), Some("H264"));
    assert_eq!(info.codec_audio.as_deref(), Some("Aac"));
    assert!(
        audio[0].len().abs_diff(576_000) <= douno_media_io::distribucion::TOLERANCIA_MUESTRAS_AUDIO
    );
}

/// E2E entrega unificada desde el editor: pista de subtítulos
/// journalada + entrega_nativa {entrega_unificada, subtítulos
/// quemados} con preview/digest alterado rechazado/undo hash
/// exacto/redo por paso; una sola función entrega todos los
/// formatos del perfil con QC por formato y recibo, sin FFmpeg.
#[test]
fn e2e_entrega_unificada_desde_journal() {
    let f = Fixture::new();
    let srt = "1\n00:00:00,000 --> 00:00:02,000\nHola ñandú\n\n\
               2\n00:00:02,000 --> 00:00:04,000\nSegunda línea\n";
    let mut rev = f.paso(
        0,
        primitivas::op_importar_subtitulos(srt, Some("srt")).unwrap(),
    );
    // Entrega completa + preset suelto a la vez: abstención
    // declarada al construir la operación, sin journalar nada.
    assert!(
        primitivas::op_entrega_nativa(&primitivas::EntregaNativa {
            preset: Some("mp4_pcm".into()),
            entrega_unificada: true,
            ..Default::default()
        })
        .is_err()
    );
    rev = f.paso(
        rev,
        primitivas::op_entrega_nativa(&primitivas::EntregaNativa {
            fundido_cruzado_cuadros: 9,
            titulos: vec![],
            loudness: None,
            subtitulos_quemados: true,
            preset: None,
            entrega_unificada: true,
        })
        .unwrap(),
    );
    let _ = rev;
    let view = commands::view(&f.journal()).unwrap();
    // La función única se ve en el catálogo, en lenguaje de editor.
    let catalogo = panel::catalogo();
    let completa = &catalogo["entrega_profesional"]["entrega_completa"];
    assert_eq!(completa["titulo"], "Entregar todo");
    assert_eq!(
        completa["formatos"].as_array().unwrap().len(),
        douno_export::FormatoEntrega::TODOS.len()
    );
    assert!(primitivas::entrega_unificada_journalada(&view.document).unwrap());
    assert!(
        primitivas::preset_entrega_nativa(&view.document)
            .unwrap()
            .is_none()
    );
    let opciones = primitivas::opciones_nativas(&view.document, FRAMES, None).unwrap();
    assert_eq!(opciones.subtitulos.len(), 2, "cues del journal");
    assert!(opciones.subtitulos_quemados && opciones.fundido_cruzado_cuadros == 9);

    let p = proyecto_nativo(&f.0);
    let destino = f.0.join("entrega-completa");
    // Plan con abstenciones declaradas antes de crear archivos.
    let plan = douno_export::plan_entrega_unificada(&destino, &opciones).unwrap();
    assert_eq!(
        plan.entregables().count(),
        douno_export::FormatoEntrega::TODOS.len()
    );
    assert!(!destino.exists(), "el plan no crea archivos");
    // El MP4 de distribución ya se entrega (encoders propios):
    // no figura entre las abstenciones y sí entre los entregables.
    assert!(
        !plan
            .abstenciones()
            .iter()
            .any(|(id, _, _)| id == "mp4_distribucion")
    );
    assert!(
        plan.entregables()
            .any(|f| f.formato.id() == "mp4_distribucion")
    );

    let informe = douno_export::entregar_todo(&p, &destino, false, &opciones).unwrap();
    for fila in &informe.filas {
        println!(
            "E2E {}: cuadros {:?} muestras {:?} cues {:?} archivos {} — {}",
            fila.formato.nombre_editor(),
            fila.cuadros,
            fila.muestras,
            fila.cues,
            fila.archivos.len(),
            fila.detalle
        );
        assert_eq!(fila.estado, douno_export::EstadoFila::Entregar);
        assert!(
            fila.archivos
                .iter()
                .all(|a| a.sha256.len() == 64 && a.path.exists())
        );
    }
    let fila = |id: &str| informe.filas.iter().find(|x| x.formato.id() == id).unwrap();
    for id in ["master_archivo", "mp4_master", "imagenes_png"] {
        assert_eq!(fila(id).cuadros, Some(FRAMES), "{id}");
        assert_eq!(
            (fila(id).ancho, fila(id).alto),
            (Some(160), Some(90)),
            "{id}"
        );
    }
    for id in ["master_archivo", "mp4_master", "imagenes_png", "audio_solo"] {
        assert_eq!(fila(id).muestras, Some(576_000), "{id}");
        let lufs = fila(id).medicion.as_ref().unwrap().integrada_lufs.unwrap();
        assert!((lufs + 14.0).abs() < 0.6, "{id} volumen {lufs}");
    }
    for id in ["subtitulos_srt", "subtitulos_vtt", "subtitulos_ttml"] {
        assert_eq!(fila(id).cues, Some(2), "{id}");
    }
    assert_eq!(informe.informe.subtitulos_quemados, 2);
    assert_eq!(informe.informe.transiciones, 1, "fundido del journal");
    assert!(destino.join("entrega.json").is_file());
    assert_eq!(informe.recibo.sha256.len(), 64);
}
