//! E2E de la escena 3D desde la superficie del editor (fase 3D).
//!
//! importar (fixture demo) → escena 3D animada journalada (cámara con
//! keyframes, jerarquía padre-hijo, expresión por canal, sombra
//! direccional, objeto OBJ importado) → motion (sólido) → audio
//! (limpieza) → subtítulos → composición y paridad preview/export
//! medida. Cada paso: preview con motivos, digest alterado rechaza,
//! commit, undo restaura el hash exacto, redo reaplica.
use douno_linear_render::scene3d::{
    Camara, ClaveCamara, ClaveLuz, ClaveObjeto, Escena, Geometria, Interpolacion, Luz, LuzTipo,
    Material, Objeto, TexturaImagen, Transform, importar_obj,
};
use douno_studio::{
    commands::{self, Action, Edit, Request},
    migration, panel, panel3d, primitivas, timeline_color,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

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
            "studio-escena3d-e2e-{}-{}",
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
    fn status(&self) -> commands::Status {
        commands::status(&self.journal()).unwrap()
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
        let antes = self.status();
        assert_eq!(antes.revision, rev);
        let preview = primitivas::preview(&self.journal(), &op).unwrap();
        assert!(!preview["motivos"].as_array().unwrap().is_empty());
        let approval = preview["approval_sha256"].as_str().unwrap().to_string();
        assert!(primitivas::commit(&self.journal(), op.clone(), &"0".repeat(64)).is_err());
        assert_eq!(self.status().revision, rev);
        let out = primitivas::commit(&self.journal(), op, &approval).unwrap();
        let receipt: commands::Receipt = serde_json::from_value(out["receipt"].clone()).unwrap();
        assert_eq!(receipt.revision, rev + 1);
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
        assert_eq!(self.status().document_sha256, antes.document_sha256);
        accion(rev + 2, &format!("redo-{rev}"), Action::Redo);
        assert_eq!(self.status().document_sha256, receipt.document_sha256);
        rev + 3
    }
}

fn objeto(id: &str, geometria: Option<Geometria>, pos: [f64; 3], base: [f32; 3]) -> Objeto {
    Objeto {
        id: id.into(),
        nombre: String::new(),
        padre: None,
        geometria,
        material: Material {
            base,
            ..Default::default()
        },
        transform: Transform {
            pos,
            ..Default::default()
        },
        claves: vec![],
        visible: true,
        proyecta_sombra: true,
        recibe_sombra: true,
    }
}

/// Escena de la pieza: órbita padre-hijo, toro metálico, suelo con
/// sombra, tetraedro OBJ, cámara en dolly con keyframes y expresión
/// wiggle en la altura del hijo.
fn pieza() -> panel3d::PiezaEscena3d {
    let mut orbita = objeto("orbita", None, [0.; 3], [0.; 3]);
    orbita.claves = vec![
        ClaveObjeto {
            frame: 0,
            pos: [0.; 3],
            rot_deg: [0.; 3],
            scale: [1.; 3],
            bezier: [0.42, 0., 0.58, 1.],
            modo: Interpolacion::Bezier,
        },
        ClaveObjeto {
            frame: 149,
            pos: [0.; 3],
            rot_deg: [0., 360., 0.],
            scale: [1.; 3],
            bezier: [0.42, 0., 0.58, 1.],
            modo: Interpolacion::Bezier,
        },
    ];
    let mut luna = objeto(
        "luna",
        Some(Geometria::Esfera {
            radio: 0.35,
            segmentos: 32,
            anillos: 24,
        }),
        [1.6, 0.3, 0.],
        [0.85, 0.8, 0.7],
    );
    luna.padre = Some("orbita".into());
    luna.material.roughness = 0.35;
    let mut toro = objeto(
        "toro",
        Some(Geometria::Toro {
            mayor: 0.7,
            menor: 0.28,
            segmentos: 48,
            anillos: 24,
        }),
        [0., 0., 0.],
        [0.65, 0.63, 0.96],
    );
    toro.material.metalness = 1.;
    toro.material.roughness = 0.2;
    toro.transform.rot_deg = [70., 0., 0.];
    // Tetra con poses hold: quieto hasta τ=75, salta y luego gira.
    let tetra_claves = vec![
        ClaveObjeto {
            frame: 0,
            pos: [-1.8, -0.2, -0.5],
            rot_deg: [0.; 3],
            scale: [0.5; 3],
            bezier: [0.42, 0., 0.58, 1.],
            modo: Interpolacion::Bezier,
        },
        ClaveObjeto {
            frame: 75,
            pos: [-1.8, 0.6, -0.5],
            rot_deg: [0., 90., 0.],
            scale: [0.5; 3],
            bezier: [0.42, 0., 0.58, 1.],
            modo: Interpolacion::Hold,
        },
        ClaveObjeto {
            frame: 149,
            pos: [-1.8, 0.6, -0.5],
            rot_deg: [0., 270., 0.],
            scale: [0.5; 3],
            bezier: [0., 0., 1., 1.],
            modo: Interpolacion::Lineal,
        },
    ];
    let tetra = importar_obj(
        "v 0 1 0\nv -1 -1 0.6\nv 1 -1 0.6\nv 0 -1 -1\nf 1 2 3\nf 1 4 2\nf 1 3 4\nf 2 4 3\n",
    )
    .unwrap();
    let mut tetra = objeto("tetra", Some(tetra), [-1.8, -0.2, -0.5], [0.9, 0.4, 0.2]);
    tetra.transform.scale = [0.5; 3];
    tetra.claves = tetra_claves;
    panel3d::PiezaEscena3d {
        start: 0,
        end: 150,
        escena: Escena {
            start: 0,
            end: 150,
            camara: Camara {
                pos: [0., 1.2, 7.],
                claves: vec![
                    ClaveCamara {
                        frame: 0,
                        pos: [0., 1.2, 7.],
                        target: [0.; 3],
                        fov_deg: 45.,
                        bezier: [0.42, 0., 0.58, 1.],
                        modo: Interpolacion::Bezier,
                    },
                    ClaveCamara {
                        frame: 149,
                        pos: [3.5, 2., 5.],
                        target: [0.; 3],
                        fov_deg: 38.,
                        bezier: [0.42, 0., 0.58, 1.],
                        modo: Interpolacion::Bezier,
                    },
                ],
                ..Default::default()
            },
            luces: vec![
                Luz {
                    id: "sol".into(),
                    tipo: LuzTipo::Direccional {
                        dir: [-0.5, -1., -0.4],
                        color: [1., 0.95, 0.9],
                        intensidad: 1.3,
                        sombra: true,
                    },
                    claves_intensidad: vec![],
                    // Sol animado: dirección y color cruzan la escena
                    // (la sombra se construye con la dir de cada τ).
                    claves: vec![
                        ClaveLuz {
                            frame: 0,
                            pos: None,
                            dir: Some([-0.5, -1., -0.4]),
                            color: Some([1., 0.95, 0.9]),
                            angulo_deg: None,
                            bezier: [0.42, 0., 0.58, 1.],
                            modo: Interpolacion::Bezier,
                        },
                        ClaveLuz {
                            frame: 149,
                            pos: None,
                            dir: Some([0.6, -1., -0.4]),
                            color: Some([0.85, 0.9, 1.]),
                            angulo_deg: None,
                            bezier: [0.42, 0., 0.58, 1.],
                            modo: Interpolacion::Bezier,
                        },
                    ],
                },
                Luz {
                    id: "relleno".into(),
                    tipo: LuzTipo::Puntual {
                        pos: [3., 2., 4.],
                        color: [0.5, 0.6, 1.],
                        intensidad: 8.,
                        alcance: 0.,
                    },
                    claves_intensidad: vec![],
                    claves: vec![
                        ClaveLuz {
                            frame: 0,
                            pos: Some([3., 2., 4.]),
                            dir: None,
                            color: None,
                            angulo_deg: None,
                            bezier: [0., 0., 1., 1.],
                            modo: Interpolacion::Lineal,
                        },
                        ClaveLuz {
                            frame: 149,
                            pos: Some([-3., 2.5, 4.]),
                            dir: None,
                            color: None,
                            angulo_deg: None,
                            bezier: [0., 0., 1., 1.],
                            modo: Interpolacion::Lineal,
                        },
                    ],
                },
                Luz {
                    id: "ambiente".into(),
                    tipo: LuzTipo::Ambiente {
                        color: [1.; 3],
                        intensidad: 0.08,
                    },
                    claves_intensidad: vec![],
                    claves: vec![],
                },
            ],
            objetos: vec![
                orbita,
                luna,
                toro,
                tetra,
                objeto(
                    "suelo",
                    Some(Geometria::Plano {
                        tamano: [12., 12.],
                        subdiv: 1,
                    }),
                    [0., -1.1, 0.],
                    [0.35; 3],
                ),
            ],
            muestras: 2,
            ..Default::default()
        },
        expresiones: vec![panel3d::ExpresionEscena {
            objeto: Some("luna".into()),
            canal: "pos.y".into(),
            expresion: "0.3 + wiggle(1.5, 0.25, 3)".into(),
            rango_milli: [-1000, 1000],
        }],
    }
}

#[test]
fn e2e_escena3d_animada_motion_audio_subtitulos() {
    let f = Fixture::new();
    let mut rev = 0;
    // 0) VFX: keying + despill sobre el clip rojo.
    rev = f.paso(
        rev,
        Edit::SetPrimitive {
            registro: primitivas::Registro::nuevo(
                "keying:red".into(),
                "keying".into(),
                Some("v:8cf4422ae61ce38038243bbb".into()),
                Some(f.source("v:8cf4422ae61ce38038243bbb")),
                serde_json::to_value(douno_linear_render::keying::Keyer::default()).unwrap(),
                vec!["keying croma con despill en fleco opaco".into()],
            )
            .unwrap(),
        },
    );
    // 1) Escena 3D animada journalada.
    rev = f.paso(rev, panel3d::op_escena3d("esc:orbita", &pieza()).unwrap());
    // 2) Motion: sólido screen con easing geodésico sobre la escena.
    rev = f.paso(
        rev,
        panel::op_solido(
            "sol:iris",
            &panel::Solido {
                start: 0,
                end: 150,
                rgb_milli: [200, 180, 500],
                blend: "screen".into(),
                easing: "geodesica".into(),
                opacity_keys: vec![
                    panel::ClaveMilli {
                        frame: 0,
                        valor_milli: 0,
                    },
                    panel::ClaveMilli {
                        frame: 30,
                        valor_milli: 250,
                    },
                ],
            },
        )
        .unwrap(),
    );
    // 3) Audio y 4) subtítulos, como el resto del panel.
    rev = f.paso(rev, primitivas::op_limpieza_dialogo().unwrap());
    let srt = "1\n00:00:00,500 --> 00:00:03,000\ndouno · BY MAUCHRYS\n";
    rev = f.paso(
        rev,
        primitivas::op_importar_subtitulos(srt, Some("srt")).unwrap(),
    );
    let _ = rev;

    let view = commands::view(&f.journal()).unwrap();
    let registros = primitivas::read(&view.document).unwrap();
    let escenas = panel3d::escenas_de_registros(&registros, FRAMES).unwrap();
    assert_eq!(escenas.len(), 1);
    let escena = &escenas[0];
    escena.validar().unwrap();
    // Expresión horneada: la luna tiene clave por frame.
    let luna = escena.objetos.iter().find(|o| o.id == "luna").unwrap();
    assert_eq!(luna.claves.len(), 150);
    // Luces animadas y hold sobrevivieron al journal (digest/undo ya
    // verificados en paso()): el sol cambia de dirección entre τ.
    assert_eq!(escena.luces[0].claves.len(), 2);
    let dir_x = |tau: u64| match escena.luces[0].tipo_en(tau) {
        LuzTipo::Direccional { dir, .. } => dir[0],
        _ => panic!("direccional"),
    };
    assert!(dir_x(0) < 0. && dir_x(149) > 0.);
    let tetra = escena.objetos.iter().find(|o| o.id == "tetra").unwrap();
    assert_eq!(tetra.claves[1].modo, Interpolacion::Hold);
    assert_eq!(tetra.transform_en(74).pos[1], -0.2, "hold antes del salto");
    assert_eq!(tetra.transform_en(75).pos[1], 0.6, "salto en la clave");

    // Animación real: frames 0/75/149 difieren de forma medible.
    let render = |frame: u64, w: usize, h: usize| escena.render(frame, w, h, &|| false).unwrap().0;
    let (a, b, c) = (
        render(0, 160, 90),
        render(75, 160, 90),
        render(149, 160, 90),
    );
    let mae = |x: &[douno_linear_render::compositor::Pixel],
               y: &[douno_linear_render::compositor::Pixel]| {
        x.iter()
            .zip(y)
            .map(|(p, q)| (p.rgb[0] - q.rgb[0]).abs() as f64)
            .sum::<f64>()
            / x.len() as f64
    };
    println!(
        "animación 3D MAE R: 0→75 {:.4} 75→149 {:.4}",
        mae(&a, &b),
        mae(&b, &c)
    );
    assert!(mae(&a, &b) > 0.005 && mae(&b, &c) > 0.005);
    // Cobertura: suelo+objetos ocupan buena parte del frame.
    let cubiertos = b.iter().filter(|p| p.a > 0.5).count();
    println!("cobertura frame 75: {cubiertos}/{}", b.len());
    assert!(cubiertos > b.len() / 3);

    // Paridad preview/export: 160×90 vs 640×360, MAE por canal.
    let grande = render(75, 640, 360);
    let mut suma = 0f64;
    let mut n = 0usize;
    for y in 0..90usize {
        for x in 0..160usize {
            let p = b[y * 160 + x];
            let q = grande[(y * 4 + 2) * 640 + x * 4 + 2];
            for canal in 0..3 {
                suma += (p.rgb[canal] - q.rgb[canal]).abs() as f64;
                n += 1;
            }
        }
    }
    let mae_paridad = suma / n as f64;
    println!("paridad preview/export 3D: MAE {mae_paridad:.6}");
    assert!(mae_paridad < 0.02, "MAE paridad {mae_paridad}");

    // Abstención: pieza fuera de la secuencia no compone.
    let mut fuera = pieza();
    fuera.start = 300;
    fuera.end = 450;
    let Edit::SetPrimitive { registro } = panel3d::op_escena3d("esc:fuera", &fuera).unwrap() else {
        unreachable!()
    };
    assert!(panel3d::escenas_de_registros(&[registro], FRAMES).is_err());
}

#[test]
fn escena3d_multi_instancia_y_quitar_reversible() {
    let f = Fixture::new();
    let mut rev = f.paso(0, panel3d::op_escena3d("esc:1", &pieza()).unwrap());
    let mut segunda = pieza();
    segunda.start = 150;
    segunda.end = 300;
    rev = f.paso(rev, panel3d::op_escena3d("esc:2", &segunda).unwrap());
    let lista = primitivas::list(&f.journal()).unwrap();
    assert_eq!(lista["primitivas"].as_array().unwrap().len(), 2);
    rev = f.paso(rev, Edit::RemovePrimitive { id: "esc:1".into() });
    let _ = rev;
    let lista = primitivas::list(&f.journal()).unwrap();
    assert_eq!(lista["primitivas"].as_array().unwrap().len(), 1);
}

/// Gate FFmpeg: proof real del render con la escena compuesta sobre
/// el vídeo; undo restaura el proof exacto byte a byte.
#[test]
#[ignore = "requiere ffmpeg"]
fn e2e_escena3d_proof_render_ffmpeg() {
    let f = Fixture::new();
    let r = douno_studio::Runner::default();
    let antes = f.0.join("antes.ppm");
    douno_studio::sequence::proof(&f.journal(), 75, 160, &antes, &r).unwrap();
    let rev = f.paso(0, panel3d::op_escena3d("esc:proof", &pieza()).unwrap());
    let despues = f.0.join("despues.ppm");
    douno_studio::sequence::proof(&f.journal(), 75, 160, &despues, &r).unwrap();
    assert_ne!(fs::read(&antes).unwrap(), fs::read(&despues).unwrap());
    commands::commit(
        &f.journal(),
        Request {
            expected_revision: rev,
            request_id: "undo-proof".into(),
            change: Action::Undo,
        },
    )
    .unwrap();
    let restaurado = f.0.join("restaurado.ppm");
    douno_studio::sequence::proof(&f.journal(), 75, 160, &restaurado, &r).unwrap();
    assert_eq!(fs::read(&antes).unwrap(), fs::read(&restaurado).unwrap());
}

/// Batería total en un solo journal: VFX (keying) + 3D animada +
/// Motion (sólido) + color (capa de ajuste) + audio (limpieza) +
/// subtítulos, cada paso con preview/digest/commit/undo/redo del
/// harness `paso`, y QC de composición sin FFmpeg: todas las clases
/// coexisten, la escena 3D y las capas Motion componen contra la
/// secuencia completa y el hash final es estable al releer.
#[test]
fn bateria_total_vfx_3d_motion_color_audio_subtitulos() {
    let f = Fixture::new();
    let mut rev = 0;
    rev = f.paso(
        rev,
        Edit::SetPrimitive {
            registro: primitivas::Registro::nuevo(
                "keying:red".into(),
                "keying".into(),
                Some("v:8cf4422ae61ce38038243bbb".into()),
                Some(f.source("v:8cf4422ae61ce38038243bbb")),
                serde_json::to_value(douno_linear_render::keying::Keyer::default()).unwrap(),
                vec!["keying croma con despill en fleco opaco".into()],
            )
            .unwrap(),
        },
    );
    rev = f.paso(rev, panel3d::op_escena3d("esc:orbita", &pieza()).unwrap());
    rev = f.paso(
        rev,
        panel::op_solido(
            "sol:iris",
            &panel::Solido {
                start: 0,
                end: 150,
                rgb_milli: [200, 180, 500],
                blend: "screen".into(),
                easing: "geodesica".into(),
                opacity_keys: vec![
                    panel::ClaveMilli {
                        frame: 0,
                        valor_milli: 0,
                    },
                    panel::ClaveMilli {
                        frame: 30,
                        valor_milli: 250,
                    },
                    panel::ClaveMilli {
                        frame: 149,
                        valor_milli: 250,
                    },
                ],
            },
        )
        .unwrap(),
    );
    rev = f.paso(
        rev,
        Edit::SetTimelineColor {
            adjustment: timeline_color::Adjustment {
                id: "color:bateria".into(),
                name: "Iris suave".into(),
                start: 0,
                end: FRAMES,
                enabled: true,
                grade: douno_linear_render::color_program::VisualGrade {
                    saturation_ppm: 1_100_000,
                    ..Default::default()
                },
            },
        },
    );
    rev = f.paso(rev, primitivas::op_limpieza_dialogo().unwrap());
    let srt = "1\n00:00:00,500 --> 00:00:03,000\ndouno · BY MAUCHRYS\n\n\
               2\n00:00:04,000 --> 00:00:07,000\nBatería total\n";
    rev = f.paso(
        rev,
        primitivas::op_importar_subtitulos(srt, Some("srt")).unwrap(),
    );
    let _ = rev;

    // QC de composición: las seis clases coexisten en el journal.
    let lista = primitivas::list(&f.journal()).unwrap();
    let clases: Vec<&str> = lista["primitivas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["clase"].as_str().unwrap())
        .collect();
    for esperada in [
        "keying",
        "scene3d",
        "solid",
        "audio_cleanup",
        "subtitle_track",
    ] {
        assert!(clases.contains(&esperada), "falta {esperada} en {clases:?}");
    }
    let view = commands::view(&f.journal()).unwrap();
    let registros = primitivas::read(&view.document).unwrap();
    let escenas = panel3d::escenas_de_registros(&registros, FRAMES).unwrap();
    assert_eq!(escenas.len(), 1);
    escenas[0].validar().unwrap();
    let capas = panel::capas_de_registros(&registros, FRAMES).unwrap();
    assert_eq!(capas.len(), 1, "sólido Motion compone con la 3D");
    let ajustes = timeline_color::read(&view.document).unwrap();
    assert_eq!(ajustes.len(), 1);
    assert_eq!(ajustes[0].id, "color:bateria");

    // La escena compuesta anima y cubre el frame (QC medido).
    let frame = escenas[0].render(75, 160, 90, &|| false).unwrap().0;
    let cubiertos = frame.iter().filter(|p| p.a > 0.5).count();
    println!(
        "batería total cobertura frame 75: {cubiertos}/{}",
        frame.len()
    );
    assert!(cubiertos > frame.len() / 3);

    // Hash estable al releer el journal (sin deriva de serialización).
    let hash = f.status().document_sha256;
    assert_eq!(
        commands::status(&f.journal()).unwrap().document_sha256,
        hash
    );
}

#[test]
fn escena3d_textura_y_gizmo_en_el_journal_con_undo() {
    let f = Fixture::new();
    let mut pieza = pieza();
    let toro = pieza
        .escena
        .objetos
        .iter_mut()
        .find(|o| o.id == "toro")
        .unwrap();
    toro.material.textura = Some(
        TexturaImagen::desde_rgba(
            "piel",
            2,
            2,
            &[
                255, 0, 0, 255, 0, 255, 0, 255, //
                0, 0, 255, 255, 255, 255, 255, 255,
            ],
        )
        .unwrap(),
    );
    // Selección en el viewport sobre la pieza preparada.
    let centro = panel3d::viewport_centro(&pieza, "toro", 45, 320, 180)
        .unwrap()
        .unwrap();
    let sel =
        panel3d::viewport_seleccionar(&pieza, 45, 320, 180, centro[0] as usize, centro[1] as usize)
            .unwrap()
            .expect("el centro del toro selecciona algo");
    println!("viewport e2e: centro {centro:?} selección {sel:?}");
    // Pieza texturizada al journal y arrastre del gizmo sobre el
    // mismo registro: preview/motivos/digest/undo/redo exactos en
    // cada paso (Fixture::paso).
    let rev = f.paso(0, panel3d::op_escena3d("esc:1", &pieza).unwrap());
    let arrastre = panel3d::ArrastreGizmo {
        objeto: "toro".into(),
        modo: panel3d::ModoGizmo::Mover,
        eje: Some(0),
        frame: 45,
        desde: centro,
        hasta: [centro[0] + 30., centro[1]],
        ancho: 320,
        alto: 180,
        ajuste: Some(0.25),
    };
    let rev = f.paso(rev, panel3d::op_gizmo("esc:1", &pieza, &arrastre).unwrap());
    let _ = rev;
    let lista = primitivas::list(&f.journal()).unwrap();
    let registros = lista["primitivas"].as_array().unwrap();
    assert_eq!(registros.len(), 1, "el gizmo sustituye el mismo registro");
    let payload: panel3d::PiezaEscena3d =
        serde_json::from_value(registros[0]["payload"].clone()).unwrap();
    let toro = payload
        .escena
        .objetos
        .iter()
        .find(|o| o.id == "toro")
        .unwrap();
    assert_eq!(
        toro.material.textura.as_ref().unwrap().nombre,
        "piel",
        "la textura sobrevive al journal"
    );
    assert!(
        toro.claves.iter().any(|c| c.frame == 45),
        "clave del gizmo en τ=45: {:?}",
        toro.claves
    );
    assert!(
        registros[0]["motivos"][0]
            .as_str()
            .unwrap()
            .contains("mover «toro» en X"),
        "{:?}",
        registros[0]["motivos"]
    );
}

#[test]
fn escena3d_relieve_en_el_journal_preview_igual_a_salida() {
    // Relieve (normal map) desde el editor: motivos en lenguaje de
    // editor, digest/undo/redo exactos (Fixture::paso), el payload
    // sobrevive al journal y el render de la escena resuelta
    // compone el relieve igual en región (preview) y frame
    // completo (salida), distinto de la misma escena sin relieve.
    let f = Fixture::new();
    let mut pieza = pieza();
    let toro = pieza
        .escena
        .objetos
        .iter_mut()
        .find(|o| o.id == "toro")
        .unwrap();
    toro.material.textura_normal = Some(
        TexturaImagen::desde_rgba(
            "relieve-toro",
            2,
            2,
            &[
                0, 128, 255, 255, 255, 128, 255, 255, //
                128, 0, 255, 255, 128, 255, 128, 255,
            ],
        )
        .unwrap(),
    );
    toro.material.fuerza_normal = 2.;
    let rev = f.paso(0, panel3d::op_escena3d("esc:relieve", &pieza).unwrap());
    let _ = rev;
    let lista = primitivas::list(&f.journal()).unwrap();
    let registros = lista["primitivas"].as_array().unwrap();
    assert_eq!(registros.len(), 1);
    assert!(
        registros[0]["motivos"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m
                .as_str()
                .unwrap()
                .contains("relieve de superficie en 1 objeto(s): «relieve-toro» 2×2 en toro (fuerza 2)")),
        "{:?}",
        registros[0]["motivos"]
    );
    let payload: panel3d::PiezaEscena3d =
        serde_json::from_value(registros[0]["payload"].clone()).unwrap();
    let toro = payload
        .escena
        .objetos
        .iter()
        .find(|o| o.id == "toro")
        .unwrap();
    assert_eq!(
        toro.material.textura_normal.as_ref().unwrap().nombre,
        "relieve-toro"
    );
    assert_eq!(toro.material.fuerza_normal, 2.);

    // Escena resuelta del journal: relieve compuesto, región=frame.
    let view = commands::view(&f.journal()).unwrap();
    let registros = primitivas::read(&view.document).unwrap();
    let escenas = panel3d::escenas_de_registros(&registros, FRAMES).unwrap();
    assert_eq!(escenas.len(), 1);
    let escena = &escenas[0];
    let (completo, _, _) = escena.render(45, 160, 90, &|| false).unwrap();
    let preparada = escena.preparar(45, 160, 90).unwrap();
    let (region, _) = preparada
        .render_region(
            douno_linear_render::scene3d::Region {
                x: 32,
                y: 18,
                w: 64,
                h: 36,
            },
            &|| false,
        )
        .unwrap();
    for y in 0..36 {
        for x in 0..64 {
            assert_eq!(region[y * 64 + x], completo[(18 + y) * 160 + 32 + x]);
        }
    }
    // Sin relieve, la misma escena resuelta pinta distinto: el
    // relieve llega de verdad al píxel, no es un adorno del payload.
    let mut sin_relieve = escena.clone();
    for o in &mut sin_relieve.objetos {
        o.material.textura_normal = None;
    }
    let (sin, _, _) = sin_relieve.render(45, 160, 90, &|| false).unwrap();
    let distintos = completo
        .iter()
        .zip(&sin)
        .filter(|(a, b)| a.rgb != b.rgb)
        .count();
    println!("relieve e2e: {distintos} píxeles distintos de {} sin relieve", completo.len());
    assert!(distintos > 50, "el relieve apenas cambia el render: {distintos}");
}
