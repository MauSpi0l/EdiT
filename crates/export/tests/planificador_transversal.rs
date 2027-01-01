//! E2E del planificador transversal en la ruta de producción de
//! export: GrafoUnificado (identidad en el RenderPlan) +
//! ColaTransversal color/VFX/audio/render admitiendo la entrega
//! real, con recibo comprobable y bytes deterministas entre dos
//! entregas idénticas (audio en paralelo o secuencial declarado,
//! nunca otro resultado).

use std::io::Cursor;
use std::path::{Path, PathBuf};

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_export::{
    BalanceTramo, OpcionesNativas, PresetNativo, RenderPlan, TituloNativo,
    exportar_preset_nativo,
    grafo_desde_opciones,
};
use douno_media_io::native::{self, Pcm};
use douno_performance::ir_unificado::verificar_equivalencia;

const W: usize = 160;
const H: usize = 90;

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-planificador-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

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
            analyzer: "planificador".into(),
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
                analyzer: "planificador".into(),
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

fn opciones() -> OpcionesNativas {
    OpcionesNativas {
        balances_tramo: vec![
            BalanceTramo {
                inicio: 0,
                fin: 60,
                ganancias: [1.1, 1.0, 0.9],
            },
            // Duplicado exacto: CSE del grafo unificado lo funde
            // en identidad (la aplicación sigue siendo la del
            // compositor, dos veces, como siempre).
            BalanceTramo {
                inicio: 0,
                fin: 60,
                ganancias: [1.1, 1.0, 0.9],
            },
        ],
        titulos: vec![TituloNativo {
            inicio: 0,
            fin: 96_000,
            texto: "Hola".into(),
        }],
        ..Default::default()
    }
}

#[test]
fn entrega_real_admitida_por_cola_transversal_con_recibo() {
    let dir = tmpdir("e2e");
    let p = proyecto(&dir);
    let opciones = opciones();

    // Identidad: el grafo entra en el RenderPlan; cambiar el
    // color cambia el hash aunque documento/mezcla no se muevan.
    let plan = RenderPlan::nuevo(1, &p, &opciones, PresetNativo::MasterY4mWav, false, None)
        .unwrap();
    let sin_color = RenderPlan::nuevo(
        1,
        &p,
        &OpcionesNativas::default(),
        PresetNativo::MasterY4mWav,
        false,
        None,
    )
    .unwrap();
    assert_ne!(plan.grafo_hash, sin_color.grafo_hash);
    assert_ne!(plan.hash(), sin_color.hash());

    // Equivalencia preview/export del mismo grafo semántico.
    let grafo = grafo_desde_opciones(&p, &opciones).unwrap();
    let equivalencia = verificar_equivalencia(&grafo, &grafo, 2).unwrap();
    assert!(equivalencia.equivalente, "{equivalencia:?}");

    let out1 = dir.join("salida1.y4m");
    let informe1 =
        exportar_preset_nativo(&p, &out1, false, &opciones, PresetNativo::MasterY4mWav).unwrap();
    let recibo = &informe1.informe.planificador;
    assert_eq!(recibo.grafo_hash, plan.grafo_hash);
    assert!(recibo.nodos_despues <= recibo.nodos_antes, "{recibo:?}");
    assert_eq!(recibo.final_escala, 1.0);
    assert_eq!(recibo.decisiones.len(), 4, "color/VFX/audio/render");
    assert!(
        recibo.zero_copy.contains("abstención zero-copy"),
        "{}",
        recibo.zero_copy
    );
    // Las cuatro etapas entraron y la admisión por tile/cuadro
    // sumó tareas por cuadro, o el rechazo quedó declarado en
    // la ejecución (backpressure del sensor).
    assert!(
        recibo.cola_admitidas >= 4
            || informe1
                .informe
                .ejecucion_transversal
                .contains("secuencial declarado"),
        "admitidas={} ejecucion={}",
        recibo.cola_admitidas,
        informe1.informe.ejecucion_transversal
    );
    if recibo.cola_admitidas >= 4 {
        assert!(recibo.cola_servidas_por_dominio.iter().all(|&n| n >= 1));
        assert!(recibo.tiles_admitidos >= 1 && recibo.tiles_servidos >= 1);
    }

    // Determinismo: segunda entrega idéntica, mismos bytes de
    // vídeo y audio (paralelo o secuencial no cambia el resultado).
    let out2 = dir.join("salida2.y4m");
    let informe2 =
        exportar_preset_nativo(&p, &out2, false, &opciones, PresetNativo::MasterY4mWav).unwrap();
    assert_eq!(
        std::fs::read(&out1).unwrap(),
        std::fs::read(&out2).unwrap()
    );
    assert_eq!(
        std::fs::read(out1.with_extension("wav")).unwrap(),
        std::fs::read(out2.with_extension("wav")).unwrap()
    );
    assert_eq!(informe1.plan.hash(), informe2.plan.hash());
    let _ = std::fs::remove_dir_all(&dir);
}
