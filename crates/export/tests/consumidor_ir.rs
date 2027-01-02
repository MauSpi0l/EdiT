//! E2E fase 4: el sistema IR creativo journalado
//! (`ir|proyecto|sistema`) se ejecuta en el consumidor común de
//! preview y export — señales que modulan opacidad Motion, capas
//! web, grafo VFX y canal paralelo lineal/no lineal — con recibo
//! por nodo y digest en el informe. Sin material de Mau: sintético.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, ParamValue, Project, Rational, SCHEMA, Track,
    TrackKind,
};
use douno_export::{aplicar_preview_rgb8, consumir_params, render_con_params};
use douno_media_io::native::{self, Pcm};
use douno_nucleos::grafo_creativo::{Curva, Dominio, Escala, GrafoCreativo, Nodo};
use douno_nucleos::ir_creativa::{
    CanalParalelo, DominioCreativo, Enlace, EtapaLineal, EtapaNoLineal, PuntoCanal,
    SistemaCreativo, VERSION_IR, grafo_simple, nodo_motion, nodo_senales, nodo_vfx, nodo_web,
};
use douno_nucleos::vfx_nodal::{GrafoVfx, NodoVfx, OperacionVfx, TipoPuerto};

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-ir-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn proyecto(dir: &Path, params: BTreeMap<String, ParamValue>) -> Project {
    let (w, h, frames) = (128usize, 72usize, 60usize);
    let mut bytes = format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for _ in 0..frames {
        bytes.extend(b"FRAME\n");
        bytes.extend(vec![100u8; w * h]);
        bytes.extend(vec![128u8; w * h / 4]);
        bytes.extend(vec![128u8; w * h / 4]);
    }
    let video = dir.join("clip.y4m");
    std::fs::write(&video, bytes).unwrap();
    let music = dir.join("musica.wav");
    let mut buf = Cursor::new(Vec::new());
    native::write_wav(
        &mut buf,
        &Pcm {
            channels: 2,
            data: vec![4000; 96_000 * 2],
        },
        96_000,
    )
    .unwrap();
    std::fs::write(&music, buf.into_inner()).unwrap();
    let mapa = ClipMap {
        schema: SCHEMA,
        hash: String::new(),
        analyzer: "ir".into(),
        duration: 96_000,
        motion: vec![],
        scene_candidates: vec![],
        voice_candidates: vec![],
        has_audio: false,
    };
    Project {
        schema: SCHEMA,
        seed: 7,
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
            analyzer: "ir".into(),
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
            id: "video".into(),
            path: video,
            map: mapa,
        }],
        tracks: vec![Track {
            id: 1,
            kind: TrackKind::Video,
            clips: vec![Clip {
                id: 101,
                asset_id: "video".into(),
                start_frame: 0,
                frames: 60,
                source_start: 0,
                locked: false,
            }],
        }],
        commands: vec![],
        notes: vec![],
        params,
    }
}

fn sistema() -> SistemaCreativo {
    // Señales: ritmo alpha 0.5 -> opacidad alpha.
    let mut g = GrafoCreativo::nuevo();
    g.agregar_nodo(
        Nodo::nuevo(
            "ritmo",
            "Ritmo",
            Dominio::Montaje,
            "alpha",
            0.0,
            1.0,
            0.5,
            Escala::Lineal,
        )
        .unwrap(),
    )
    .unwrap();
    g.agregar_nodo(
        Nodo::nuevo(
            "opacidad",
            "Opacidad",
            Dominio::Mascara,
            "alpha",
            0.0,
            1.0,
            0.0,
            Escala::Lineal,
        )
        .unwrap(),
    )
    .unwrap();
    g.conectar("ritmo", "opacidad", Curva::Lineal, 1.0).unwrap();
    let senales = nodo_senales("sen", &g, vec![], 60, (30, 1)).unwrap();
    // Motion: rectángulo rojo a pantalla completa.
    let escena = douno_motion_graphics::Scene {
        layers: vec![douno_motion_graphics::Layer {
            id: "rojo".into(),
            start: 0,
            end: 60,
            shape: douno_motion_graphics::Shape::RoundedRect { radius: 0.0 },
            paint: douno_motion_graphics::Paint::Solid {
                rgb: [1.0, 0.0, 0.0],
            },
            x: douno_motion_graphics::Scalar::Constant(0.0),
            y: douno_motion_graphics::Scalar::Constant(0.0),
            width: douno_motion_graphics::Scalar::Constant(2.0),
            height: douno_motion_graphics::Scalar::Constant(1.0),
            rotation: douno_motion_graphics::Scalar::Constant(0.0),
            opacity: douno_motion_graphics::Scalar::Constant(1.0),
            blend: douno_motion_graphics::Blend::Normal,
        }],
        ..Default::default()
    };
    let motion = nodo_motion("capas", serde_json::to_string(&escena).unwrap());
    let web = nodo_web(
        "web",
        "<svg width=\"128\" height=\"72\"><rect x=\"0\" y=\"0\" width=\"64\" height=\"72\" fill=\"#00ff00\"/></svg>".into(),
    );
    let vfx = nodo_vfx(
        "fx",
        &GrafoVfx {
            nodos: vec![
                NodoVfx {
                    id: "in".into(),
                    operacion: OperacionVfx::Entrada {
                        nombre: "imagen".into(),
                        tipo: TipoPuerto::Imagen,
                    },
                    entradas: vec![],
                },
                NodoVfx {
                    id: "g".into(),
                    operacion: OperacionVfx::Ganancia {
                        ganancia: 0.9,
                        desplazamiento: 0.0,
                    },
                    entradas: vec!["in".into()],
                },
            ],
        },
        "g",
    )
    .unwrap();
    SistemaCreativo {
        version: VERSION_IR,
        grafos: vec![
            grafo_simple("senales", DominioCreativo::Senales, senales),
            grafo_simple("motion", DominioCreativo::Motion, motion),
            grafo_simple("web", DominioCreativo::Web, web),
            grafo_simple("vfx", DominioCreativo::Vfx, vfx),
        ],
        enlaces: vec![Enlace {
            desde_grafo: "senales".into(),
            desde_nodo: "sen".into(),
            desde_puerto: "opacidad".into(),
            hacia_grafo: "motion".into(),
            hacia_nodo: "capas".into(),
            hacia_puerto: "opacidad".into(),
        }],
        canal: Some(CanalParalelo {
            lineal: vec![EtapaLineal::Ganancia {
                rgb: [1.1, 1.0, 0.9],
            }],
            no_lineal: vec![EtapaNoLineal::Gamma { gamma: 1.05 }],
            peso_lineal: 0.5,
            punto: PuntoCanal::TrasComposicion,
        }),
    }
}

#[test]
fn ir_cooperativo_preview_y_export_con_recibo() {
    let dir = tmpdir("coop");
    let s = sistema();
    s.validar().unwrap();
    let mut params = BTreeMap::new();
    params.insert(
        "ir|proyecto|sistema".to_string(),
        ParamValue::Text {
            v: s.a_json().unwrap(),
        },
    );
    let p = proyecto(&dir, params);
    let consumo = consumir_params(&p);
    assert!(
        consumo
            .recibo
            .aplicados
            .iter()
            .any(|a| a.contains("IR creativa:")),
        "{:?}",
        consumo.recibo
    );
    assert!(consumo.opciones.canal_paralelo.is_some());
    assert_eq!(
        consumo.opciones.ir_digest.as_deref(),
        Some(s.digest_sha256().as_str())
    );
    assert!(!consumo.opciones.grafos_vfx.is_empty());
    // Motion + web producen capas; la opacidad Motion va horneada
    // por la serie de señales (0.5).
    assert!(
        consumo.opciones.capas_motion.len() >= 2,
        "{:?}",
        consumo.opciones.capas_motion.len()
    );
    let rojo = consumo
        .opciones
        .capas_motion
        .iter()
        .find(|c| c.id == "rojo")
        .expect("capa motion");
    assert!(
        (rojo.opacity.at(0.0) - 0.5).abs() < 1e-6,
        "{:?}",
        rojo.opacity
    );

    // Preview: el cuadro cambia y el rojo domina a la derecha
    // (la mitad izquierda lleva además el rect web verde).
    let mut rgb = vec![128u8; 128 * 72 * 3];
    let recibo = aplicar_preview_rgb8(&p, &mut rgb, 0).unwrap();
    assert!(
        recibo
            .aplicados
            .iter()
            .any(|a| a.contains("canal paralelo"))
    );
    let derecha = (36 * 128 + 100) * 3;
    assert!(
        rgb[derecha] > rgb[derecha + 2],
        "rojo debe dominar: {:?}",
        &rgb[derecha..derecha + 3]
    );
    assert_ne!(rgb[derecha], 128);

    // Export: render real con canal e IR en el informe, y bytes
    // distintos del render sin IR.
    let out_ir = dir.join("con_ir.y4m");
    let (informe, _) = render_con_params(&p, &out_ir, false).unwrap();
    assert!(informe.canal_paralelo);
    assert_eq!(
        informe.ir_digest.as_deref(),
        Some(s.digest_sha256().as_str())
    );
    assert!(informe.nodos_vfx >= 2);
    let p_sin = proyecto(&dir, BTreeMap::new());
    let out_sin = dir.join("sin_ir.y4m");
    render_con_params(&p_sin, &out_sin, false).unwrap();
    assert_ne!(
        std::fs::read(&out_ir).unwrap(),
        std::fs::read(&out_sin).unwrap(),
        "la IR debe cambiar los píxeles exportados"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn ir_invalido_abstiene_nombrado_sin_aplicar() {
    let dir = tmpdir("invalido");
    let mut params = BTreeMap::new();
    params.insert(
        "ir|proyecto|sistema".to_string(),
        ParamValue::Text {
            v: "{\"version\":1,\"grafos\":[]}".into(),
        },
    );
    let p = proyecto(&dir, params);
    let consumo = consumir_params(&p);
    assert!(
        consumo
            .recibo
            .abstenciones
            .iter()
            .any(|a| a.contains("IR creativa")),
        "{:?}",
        consumo.recibo
    );
    assert!(consumo.opciones.canal_paralelo.is_none());
    assert!(consumo.opciones.ir_digest.is_none());
    std::fs::remove_dir_all(&dir).ok();
}
