//! Entrega unificada por formato: una sola función entrega todos
//! los formatos del perfil con QC por formato, abstenciones
//! declaradas en el plan antes de crear archivos y recibo con
//! huellas. Sin FFmpeg.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_export::{
    CueNativo, EstadoFila, FormatoEntrega, FormatoSubtitulos, OpcionesNativas, entregar_todo,
    plan_entrega_unificada,
};
use douno_media_io::native::{self, Pcm};

const W: usize = 160;
const H: usize = 90;

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-entrega-unificada-{tag}-{}-{}",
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
            analyzer: "unificada".into(),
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
                analyzer: "unificada".into(),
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
        subtitulos_quemados: true,
        ..Default::default()
    }
}

#[test]
fn un_gesto_entrega_todos_los_formatos_con_qc_por_formato() {
    let dir = tmpdir("todo");
    let p = proyecto(&dir);
    let destino = dir.join("entrega");
    let opciones = opciones_con_cues();
    // Plan antes de crear nada: 11 formatos entregables (MP4/MOV/
    // MKV de distribución y GIF propios) y solo WebM declarado
    // como abstención.
    let plan = plan_entrega_unificada(&destino, &opciones).unwrap();
    assert_eq!(plan.entregables().count(), FormatoEntrega::TODOS.len());
    assert!(!destino.exists(), "el plan no crea archivos");
    let abstenciones = plan.abstenciones();
    for id in ["webm"] {
        assert!(
            abstenciones.iter().any(|(a, _, _)| a == id),
            "abstención declarada {id}"
        );
    }

    let informe = entregar_todo(&p, &destino, false, &opciones).unwrap();
    assert_eq!(informe.filas.len(), FormatoEntrega::TODOS.len());
    for fila in &informe.filas {
        println!(
            "{}: {:?} cuadros {:?} muestras {:?} cues {:?} archivos {} — {}",
            fila.formato.nombre_editor(),
            fila.estado,
            fila.cuadros,
            fila.muestras,
            fila.cues,
            fila.archivos.len(),
            fila.detalle
        );
        assert_eq!(fila.estado, EstadoFila::Entregar);
        assert!(!fila.archivos.is_empty(), "{}", fila.formato.id());
        assert!(
            fila.archivos
                .iter()
                .all(|a| a.sha256.len() == 64 && a.bytes > 0)
        );
        assert!(fila.archivos.iter().all(|a| a.path.exists()));
    }
    // Consistencia entre formatos: misma historia en todos.
    let con_imagen: Vec<_> = informe
        .filas
        .iter()
        .filter(|f| f.cuadros.is_some())
        .collect();
    assert_eq!(
        con_imagen.len(),
        7,
        "máster, MP4 máster, MP4/MOV/MKV distribución, GIF e imágenes"
    );
    assert!(con_imagen.iter().all(|f| f.cuadros == Some(60)));
    assert!(
        con_imagen
            .iter()
            .all(|f| (f.ancho, f.alto) == (Some(160), Some(90)))
    );
    let con_sonido: Vec<_> = informe
        .filas
        .iter()
        .filter(|f| f.muestras.is_some())
        .collect();
    assert_eq!(
        con_sonido.len(),
        7,
        "máster, MP4 máster, MP4/MOV/MKV distribución, imágenes y sonido solo (GIF sin sonido, declarado)"
    );
    assert!(con_sonido.iter().all(|f| f.muestras == Some(96_000)));
    let lufs: Vec<f64> = con_sonido
        .iter()
        .map(|f| f.medicion.as_ref().unwrap().integrada_lufs.unwrap())
        .collect();
    // Exactos entre formatos sin comprimir; la distribución mide
    // su volumen tras re-decodificar y casa dentro de 1 LU.
    for fila in &con_sonido {
        let l = fila.medicion.as_ref().unwrap().integrada_lufs.unwrap();
        if fila.formato.id().ends_with("_distribucion") {
            assert!(
                (l - lufs[0]).abs() <= 1.0,
                "distribución {l} vs máster {}",
                lufs[0]
            );
        } else {
            assert!((l - lufs[0]).abs() < 1e-9, "{lufs:?}");
        }
    }
    assert!(
        (lufs[0] + 14.0).abs() < 0.6,
        "volumen de entrega: {}",
        lufs[0]
    );
    // Subtítulos: 2 cues en cada formato, quemados en la imagen.
    let subs: Vec<_> = informe.filas.iter().filter(|f| f.cues.is_some()).collect();
    assert_eq!(subs.len(), 3);
    assert!(subs.iter().all(|f| f.cues == Some(2)));
    assert_eq!(informe.informe.subtitulos_quemados, 2);
    // Archivos en su sitio y recibo con QC + abstenciones.
    for nombre in [
        "master.y4m",
        "master.wav",
        "master.mp4",
        "distribucion.mp4",
        "distribucion.mov",
        "distribucion.mkv",
        "animacion.gif",
        "audio.wav",
        "subtitulos.srt",
        "subtitulos.vtt",
        "subtitulos.ttml",
        "entrega.json",
    ] {
        assert!(destino.join(nombre).is_file(), "{nombre}");
    }
    assert_eq!(
        std::fs::read_dir(destino.join("imagenes")).unwrap().count(),
        61,
        "60 imágenes + sonido"
    );
    let recibo = std::fs::read_to_string(destino.join("entrega.json")).unwrap();
    assert!(recibo.contains("entregado y verificado") && recibo.contains("mp4_distribucion"));
    assert_eq!(informe.recibo.sha256.len(), 64);
    // Repetir sobre la misma carpeta: abstención, sin tocar nada.
    assert!(entregar_todo(&p, &destino, false, &opciones).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn abstenciones_declaradas_antes_de_crear_archivos() {
    let dir = tmpdir("abstencion");
    let p = proyecto(&dir);
    // Sin pista de subtítulos: las tres filas se abstienen en el
    // plan y la entrega no crea archivos de subtítulos vacíos.
    let destino = dir.join("entrega");
    let opciones = OpcionesNativas::default();
    let plan = plan_entrega_unificada(&destino, &opciones).unwrap();
    assert_eq!(plan.entregables().count(), 8);
    assert!(!destino.exists());
    let informe = entregar_todo(&p, &destino, false, &opciones).unwrap();
    for fila in &informe.filas {
        if fila.formato.id().starts_with("subtitulos") {
            assert!(matches!(fila.estado, EstadoFila::Abstencion(_)), "{fila:?}");
            assert!(fila.archivos.is_empty());
        } else {
            assert_eq!(fila.estado, EstadoFila::Entregar);
        }
    }
    for ext in ["srt", "vtt", "ttml"] {
        assert!(!destino.join(format!("subtitulos.{ext}")).exists());
    }
    // Perfil de subtítulos parcial: solo SRT pedido; VTT/TTML se
    // abstienen declarándolo, la pista viaja en SRT.
    let destino2 = dir.join("entrega2");
    let mut opciones2 = opciones_con_cues();
    opciones2.formatos_subtitulos = vec![FormatoSubtitulos::Srt];
    opciones2.subtitulos_quemados = false;
    let informe2 = entregar_todo(&p, &destino2, false, &opciones2).unwrap();
    let estado = |id: &str| {
        informe2
            .filas
            .iter()
            .find(|f| f.formato.id() == id)
            .unwrap()
            .estado
            .clone()
    };
    assert_eq!(estado("subtitulos_srt"), EstadoFila::Entregar);
    assert!(matches!(
        estado("subtitulos_vtt"),
        EstadoFila::Abstencion(_)
    ));
    assert!(matches!(
        estado("subtitulos_ttml"),
        EstadoFila::Abstencion(_)
    ));
    assert!(destino2.join("subtitulos.srt").is_file());
    assert!(!destino2.join("subtitulos.vtt").exists());
    // Destino con extensión o contenedor inexistente: abstención
    // sin crear nada.
    assert!(plan_entrega_unificada(&dir.join("entrega.mp4"), &opciones).is_err());
    assert!(!dir.join("entrega.mp4").exists());
    assert!(plan_entrega_unificada(&dir.join("no-existe/entrega"), &opciones).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
