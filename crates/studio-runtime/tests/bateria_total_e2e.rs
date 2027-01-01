//! Batería total final desde el editor (bloque 15:00–16:00): todas
//! las capacidades en un journal —VFX, motion, plantilla, expresión,
//! 3D, cuentagotas, pila, interop OBJ/AE, limpieza, subtítulos
//! quemados y entrega con preset+QC— con preview/digest/undo hash
//! exacto por paso; y corrientes aplicado componiendo en el puente
//! de salida (procedencia + capa Iris), sin abstención falsa.
use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_linear_render::scene3d::{Escena, Geometria, Luz, LuzTipo, Material, Objeto, Transform};
use douno_motion_graphics as motion;
use douno_studio::{
    audio_cleanup,
    commands::{self, Action, Edit, Request},
    cuentagotas, interop, migration, panel, panel3d, pila, primitivas,
};
use std::{
    collections::BTreeMap,
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

const RED: &str = "v:8cf4422ae61ce38038243bbb";
const BLUE: &str = "v:bfecacfbe2360231c1f4ce0f";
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
            "studio-bateria-total-{}-{}",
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
            "undo hash exacto"
        );
        accion(rev + 2, &format!("redo-{rev}"), Action::Redo);
        assert_eq!(
            commands::status(&self.journal()).unwrap().document_sha256,
            receipt.document_sha256
        );
        rev + 3
    }
    fn commit(&self, rev: u64, id: &str, ops: Vec<Edit>) -> u64 {
        commands::commit(
            &self.journal(),
            Request {
                expected_revision: rev,
                request_id: id.into(),
                change: Action::Edit { ops },
            },
        )
        .unwrap();
        rev + 1
    }
}

fn proyecto(dir: &Path) -> Project {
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
            ((0.3 * (2.0 * std::f64::consts::PI * 220.0 * t).sin()
                + 0.15 * (2.0 * std::f64::consts::PI * 50.0 * t).sin())
                * 32767.0) as i16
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
        params: Default::default(),
    }
}

#[test]
fn bateria_total_un_journal_entrega_preset_qc() {
    let f = Fixture::new();
    let mut rev = 0;
    // VFX: keying.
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
    // Motion: sólido + plantilla + expresión.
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
    let plantilla = panel::Plantilla::nueva(
        "Iris".into(),
        90,
        vec![panel::CapaPlantilla {
            capa: motion::Layer {
                id: "barra".into(),
                start: 0,
                end: 90,
                shape: motion::Shape::RoundedRect { radius: 0.15 },
                paint: motion::Paint::Solid {
                    rgb: [0.65, 0.63, 0.96],
                },
                x: motion::Scalar::Constant(0.),
                y: motion::Scalar::Constant(0.38),
                width: motion::Scalar::Constant(0.42),
                height: motion::Scalar::Constant(0.018),
                rotation: motion::Scalar::Constant(0.),
                opacity: motion::Scalar::Constant(0.85),
                blend: motion::Blend::Screen,
            },
            expresion: None,
        }],
    )
    .unwrap();
    rev = f.paso(
        rev,
        panel::op_plantilla(
            "tpl:iris",
            &panel::InstanciaPlantilla {
                start: 150,
                plantilla,
            },
        )
        .unwrap(),
    );
    rev = f.paso(
        rev,
        panel::op_expresion(
            "expr:pulso",
            &panel::PiezaExpresion {
                start: 240,
                end: 360,
                forma: panel::FormaBase {
                    shape: motion::Shape::Ellipse,
                    paint: motion::Paint::Solid { rgb: [1., 1., 1.] },
                    x_milli: 600,
                    y_milli: -350,
                    width_milli: 80,
                    height_milli: 80,
                    rotation_milli: 0,
                    opacity_milli: 800,
                    blend: "screen".into(),
                },
                expresion: Some(panel::ExpresionCapa {
                    parametro: "opacity".into(),
                    expresion: "0.8 + wiggle(2, 0.15, 7)".into(),
                    rango_milli: [0, 1000],
                }),
                enlace: None,
            },
        )
        .unwrap(),
    );
    // 3D: esfera ligera con expresión de rotación.
    rev = f.paso(
        rev,
        panel3d::op_escena3d(
            "esc:esfera",
            &panel3d::PiezaEscena3d {
                start: 0,
                end: FRAMES,
                escena: Escena {
                    start: 0,
                    end: FRAMES,
                    muestras: 1,
                    res_sombra: 0,
                    luces: vec![Luz {
                        id: "sol".into(),
                        tipo: LuzTipo::Direccional {
                            dir: [-0.5, -1.0, -0.4],
                            color: [1.0; 3],
                            intensidad: 1.2,
                            sombra: false,
                        },
                        claves_intensidad: vec![],
                        claves: vec![],
                    }],
                    objetos: vec![Objeto {
                        id: "esfera".into(),
                        nombre: String::new(),
                        padre: None,
                        geometria: Some(Geometria::Esfera {
                            radio: 0.8,
                            segmentos: 16,
                            anillos: 8,
                        }),
                        material: Material {
                            base: [0.65, 0.63, 0.96],
                            metalness: 0.9,
                            roughness: 0.25,
                            ..Default::default()
                        },
                        transform: Transform::default(),
                        claves: vec![],
                        visible: true,
                        proyecta_sombra: false,
                        recibe_sombra: false,
                    }],
                    ..Default::default()
                },
                expresiones: vec![panel3d::ExpresionEscena {
                    objeto: Some("esfera".into()),
                    canal: "rot.y".into(),
                    expresion: "frame * 2".into(),
                    rango_milli: [0, 720_000],
                }],
            },
        )
        .unwrap(),
    );
    // Cuentagotas: neutralizar parche cálido → capa de color.
    let cuadro: Vec<u8> = [180u8, 140, 100]
        .iter()
        .copied()
        .cycle()
        .take(160 * 90 * 3)
        .collect();
    let muestra = cuentagotas::muestrear(&cuadro, 160, 90, 500_000, 500_000, 4).unwrap();
    let correccion = cuentagotas::proponer(
        muestra,
        "a".repeat(64),
        12,
        [500_000, 500_000],
        4,
        "neutralizar",
        None,
        0,
        FRAMES,
    )
    .unwrap();
    rev = f.paso(
        rev,
        cuentagotas::op_cuentagotas("cuenta:neutro", &correccion).unwrap(),
    );
    // Interop: OBJ de Blender con inventario + JSON de AE.
    let obj =
        "o Cubo\nusemtl Rojo\nv -0.5 -0.5 0\nv 0.5 -0.5 0\nv 0.5 0.5 0\nv -0.5 0.5 0\nf 1 2 3 4\n";
    let mtl = "newmtl Rojo\nKd 0.8 0.1 0.1\nNs 100\n";
    let (_, inv) = interop::importar_obj_mtl(obj, Some(mtl)).unwrap();
    rev = f.paso(
        rev,
        interop::op_importar_obj("esc:obj", obj, Some(mtl), 0, FRAMES, &inv.digest).unwrap(),
    );
    let (ops_ae, _) = interop::importar_ae_json(
        r#"{"version":1,"capas":[{"nombre":"Fondo","inicio":0,"fin":90,"color_rgb_milli":[650,630,960],"blend":"screen","opacidad_claves":[{"frame":0,"valor_milli":300}],"expresion_opacidad":"wiggle(2, 0.1)"}]}"#,
    ).unwrap();
    for op in ops_ae {
        rev = f.paso(rev, op);
    }
    // Pila: reordenar + bypass encendido de nuevo + plantilla de pila.
    rev = f.commit(
        rev,
        "pila-mover",
        vec![Edit::MovePrimitive {
            id: "sol:iris".into(),
            position: 0,
        }],
    );
    rev = f.commit(
        rev,
        "pila-bypass",
        vec![Edit::SetPrimitiveEnabled {
            id: "expr:pulso".into(),
            enabled: false,
        }],
    );
    rev = f.commit(
        rev,
        "pila-on",
        vec![Edit::SetPrimitiveEnabled {
            id: "expr:pulso".into(),
            enabled: true,
        }],
    );
    let doc = commands::view(&f.journal()).unwrap().document;
    let plantilla_pila =
        pila::exportar_pila(&doc, "Batería", Some(&["sol:iris".to_string()])).unwrap();
    let impacto =
        pila::inventario_impacto(&doc, &plantilla_pila, "anadir", "copia", &BTreeMap::new())
            .unwrap();
    let ops = pila::ops_aplicar_plantilla(
        &doc,
        &plantilla_pila,
        "anadir",
        "copia",
        &BTreeMap::new(),
        &impacto.digest,
    )
    .unwrap();
    rev = f.commit(rev, "pila-plantilla", ops);
    // Audio: limpieza; subtítulos + quemados; entrega preset.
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
    rev = f.paso(rev, primitivas::op_importar_subtitulos(
        "1\n00:00:00,000 --> 00:00:02,000\nHola ñandú\n\n2\n00:00:02,000 --> 00:00:04,000\nSegunda línea\n",
        Some("srt"),
    ).unwrap());
    rev = f.paso(
        rev,
        primitivas::op_entrega_nativa(&primitivas::EntregaNativa {
            fundido_cruzado_cuadros: 9,
            titulos: vec![primitivas::TituloEntrega {
                inicio: 240_000,
                fin: 288_000,
                texto: "Hola".into(),
            }],
            loudness: None,
            subtitulos_quemados: true,
            preset: Some("mp4_pcm".into()),
            entrega_unificada: false,
        })
        .unwrap(),
    );
    let _ = rev;

    // Puente + entrega con QC sobre el archivo producido.
    let view = commands::view(&f.journal()).unwrap();
    let registros = primitivas::read(&view.document).unwrap();
    println!("batería: {} registros en un journal", registros.len());
    assert!(registros.len() >= 12);
    let opciones = primitivas::opciones_nativas_journal(&f.journal(), FRAMES, None).unwrap();
    assert_eq!(opciones.efectos.len(), 1);
    assert!(
        opciones.capas_motion.len() >= 5,
        "motion+plantilla+expresión+AE+pila: {}",
        opciones.capas_motion.len()
    );
    assert_eq!(opciones.escenas3d.len(), 2, "esfera + OBJ importado");
    assert!(opciones.grade.is_some(), "balance del cuentagotas");
    assert!(opciones.limpieza.is_some() && opciones.subtitulos_quemados);
    let preset = douno_export::PresetNativo::desde_nombre(
        &primitivas::preset_entrega_nativa(&view.document)
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    let p = proyecto(&f.0);
    let out = f.0.join("entrega.mp4");
    let informe = douno_export::exportar_preset_nativo(&p, &out, false, &opciones, preset).unwrap();
    println!(
        "batería QC: {} cuadros {} muestras LUFS {:?} escenas3d {} capas {} efectos {}",
        informe.qc.cuadros,
        informe.qc.muestras,
        informe.qc.medicion.integrada_lufs,
        informe.informe.escenas3d,
        informe.informe.capas_motion,
        informe.informe.efectos_vfx
    );
    assert_eq!((informe.qc.cuadros, informe.qc.muestras), (360, 576_000));
    assert_eq!(informe.informe.escenas3d, 2);
    assert_eq!(informe.informe.subtitulos_quemados, 2);
    let lufs = informe.qc.medicion.integrada_lufs.unwrap();
    assert!((lufs + 14.0).abs() < 0.6, "loudness preset: {lufs}");
    assert!(informe.archivos.iter().all(|a| a.sha256.len() == 64));
    for ext in ["srt", "vtt", "ttml"] {
        assert!(out.with_extension(ext).exists(), "sidecar {ext}");
    }
}

#[test]
fn bateria_corrientes_aplicado_compone_en_puente() {
    let f = Fixture::new();
    // Preparar como el flujo guiado: sin títulos, BLUE desbloqueado.
    let view = commands::view(&f.journal()).unwrap();
    let titulos: Vec<String> = view
        .document
        .sequence
        .tracks
        .iter()
        .filter(|t| t.role == douno_core::project_v2::Role::Graphics)
        .flat_map(|t| t.items.iter().map(|i| i.id.clone()))
        .collect();
    let mut rev = 0;
    if !titulos.is_empty() {
        rev = f.commit(
            rev,
            "titulos",
            titulos
                .into_iter()
                .map(|id| Edit::DeleteTitle { id })
                .collect(),
        );
    }
    rev = f.commit(
        rev,
        "blue",
        vec![Edit::SetLocked {
            id: BLUE.into(),
            locked: false,
        }],
    );
    let duracion = 360 * 1600u64;
    let referencia = serde_json::to_value(douno_corrientes::flujo::Referencia {
        ritmo: douno_corrientes::respira::ReferenciaRitmo {
            duraciones_plano: vec![96000; 6],
            pausas: vec![12000],
            energia: vec![0.5; 6],
        },
        paleta: douno_corrientes::iris::Paleta {
            mediana_lineal: [0.30, 0.22, 0.16],
        },
        duracion,
    })
    .unwrap();
    let material = serde_json::to_value(douno_corrientes::flujo::Material {
        candidatos: (1..duracion / 24000)
            .map(|k| douno_corrientes::geodesica::Candidato {
                muestra: k * 24000,
                distancia_beat: 0,
                discontinuidad_audio: 0.1,
                salto_movimiento: 0.1,
                repeticion: 0.0,
                confianza: 0.95,
                dialogo_protegido: false,
            })
            .collect(),
        duracion,
        paleta: douno_corrientes::iris::Paleta {
            mediana_lineal: [0.18, 0.20, 0.24],
        },
        medicion: douno_corrientes::sonido::MedicionAudio {
            integrado_lufs: Some(-21.0),
            pico_dbfs: -9.0,
            dc: [0.0, 0.0],
        },
        frases: vec![],
    })
    .unwrap();
    let salida =
        primitivas::flujo_guiado(&f.journal(), &referencia, &material, "horizontal", None).unwrap();
    assert_eq!(salida["califica"], true, "{salida}");
    let op: Edit = serde_json::from_value(salida["op"].clone()).unwrap();
    let approval = salida["approval_sha256"].as_str().unwrap().to_string();
    primitivas::commit_aplicar(&f.journal(), op, &approval).unwrap();
    let _ = rev;
    // El puente ya no se abstiene: procedencia + Iris diagonal + τ.
    let view = commands::view(&f.journal()).unwrap();
    let frames = view.document.sequence.frames as u64;
    let opciones = primitivas::opciones_nativas_journal(&f.journal(), frames, None).unwrap();
    assert!(opciones.grade.is_some(), "capa Iris compone como balance");
    println!(
        "corrientes puente: frames {frames} retimes {} balance {:?}",
        opciones.retimes.len(),
        opciones.grade.as_ref().map(|g| g.grade.balance)
    );
}
