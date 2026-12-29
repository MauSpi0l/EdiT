//! Batería E2E del panel VFX · Motion (fase panel, 2026-12-28).
//!
//! Desde la superficie del editor (journal + preview/digest/commit):
//! importar (fixture demo) → VFX (keying) → Motion (sólido con blend,
//! plantilla compartible, expresión segura) → color (capa de ajuste) →
//! audio (limpieza) → subtítulos → composición/paridad preview-export.
//! Cada paso: preview con motivos, digest alterado rechaza, commit,
//! undo restaura el hash exacto, redo reaplica. La prueba con FFmpeg
//! (proof real del render) es gate ignorada documentada.
use douno_motion_graphics as motion;
use douno_studio::{
    commands::{self, Action, Edit, Request},
    migration, panel, primitivas, timeline_color,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

const RED: &str = "v:8cf4422ae61ce38038243bbb";
const FRAMES: u64 = 360; // 150 + 90 + 120 del fixture demo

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
            "studio-panel-e2e-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo");
        for f in ["red.mp4", "blue.mp4", "green.mp4", "music.wav", "production.studio.json"] {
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
    /// Paso completo del editor: preview → digest → commit → undo exacto
    /// → redo. Devuelve la revisión siguiente (avanza 3).
    fn paso(&self, rev: u64, op: Edit) -> u64 {
        let antes = self.status();
        assert_eq!(antes.revision, rev);
        let preview = primitivas::preview(&self.journal(), &op).unwrap();
        let motivos = preview["motivos"].as_array().unwrap();
        assert!(!motivos.is_empty(), "paso sin motivos visibles");
        let approval = preview["approval_sha256"].as_str().unwrap().to_string();
        assert!(
            primitivas::commit(&self.journal(), op.clone(), &"0".repeat(64)).is_err(),
            "digest alterado debió rechazar"
        );
        assert_eq!(self.status().revision, rev, "rechazo sin publicar");
        let out = primitivas::commit(&self.journal(), op, &approval).unwrap();
        let receipt: commands::Receipt =
            serde_json::from_value(out["receipt"].clone()).unwrap();
        assert_eq!(receipt.revision, rev + 1);
        let undo = |r: u64, id: &str, change: Action| {
            commands::commit(
                &self.journal(),
                Request { expected_revision: r, request_id: id.into(), change },
            )
            .unwrap()
        };
        undo(rev + 1, &format!("undo-{rev}"), Action::Undo);
        assert_eq!(
            self.status().document_sha256, antes.document_sha256,
            "undo no restaura el hash exacto"
        );
        undo(rev + 2, &format!("redo-{rev}"), Action::Redo);
        assert_eq!(self.status().document_sha256, receipt.document_sha256);
        rev + 3
    }
}

fn plantilla_iris() -> panel::Plantilla {
    let capa = |id: &str, y: f32, rgb: [f32; 3], blend: motion::Blend| motion::Layer {
        id: id.into(),
        start: 0,
        end: 90,
        shape: motion::Shape::RoundedRect { radius: 0.15 },
        paint: motion::Paint::Solid { rgb },
        x: motion::Scalar::Constant(0.),
        y: motion::Scalar::Constant(y),
        width: motion::Scalar::Constant(0.42),
        height: motion::Scalar::Constant(0.018),
        rotation: motion::Scalar::Constant(0.),
        opacity: motion::Scalar::Constant(0.85),
        blend,
    };
    panel::Plantilla::nueva(
        "Iris inferior".into(),
        90,
        vec![
            panel::CapaPlantilla {
                capa: capa("barra", 0.38, [0.65, 0.63, 0.96], motion::Blend::Screen),
                expresion: Some(panel::ExpresionCapa {
                    parametro: "x".into(),
                    expresion: "-0.28 + 0.56*smoothstep(0, 89, frame)".into(),
                    rango_milli: [-400, 400],
                }),
            },
            panel::CapaPlantilla {
                capa: capa("eco", 0.42, [0.2, 0.2, 0.4], motion::Blend::Multiply),
                expresion: None,
            },
        ],
    )
    .unwrap()
}

#[test]
fn e2e_panel_importar_vfx_motion_color_audio_subtitulos() {
    let f = Fixture::new();
    let mut rev = 0;

    // 1) VFX: keying + despill sobre el clip rojo (pantalla sintética).
    rev = f.paso(
        rev,
        Edit::SetPrimitive {
            registro: primitivas::Registro::nuevo(
                "keying:red".into(),
                "keying".into(),
                Some(RED.into()),
                Some(f.source(RED)),
                serde_json::to_value(douno_linear_render::keying::Keyer::default()).unwrap(),
                vec!["keying croma con despill en fleco opaco".into()],
            )
            .unwrap(),
        },
    );

    // 2) Motion: sólido multiply con keyframes y easing geodésico.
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
                opacity_keys: vec![
                    panel::ClaveMilli { frame: 0, valor_milli: 0 },
                    panel::ClaveMilli { frame: 30, valor_milli: 400 },
                    panel::ClaveMilli { frame: 149, valor_milli: 400 },
                ],
            },
        )
        .unwrap(),
    );

    // 3) Motion: plantilla compartible (exportar → importar verificado).
    let plantilla = panel::Plantilla::importar(&plantilla_iris().exportar().unwrap()).unwrap();
    rev = f.paso(
        rev,
        panel::op_plantilla(
            "tpl:iris",
            &panel::InstanciaPlantilla { start: 150, plantilla },
        )
        .unwrap(),
    );

    // 4) Motion: expresión segura (wiggle determinista en opacidad).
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

    // 5) Color: capa de ajuste (superficie existente del panel Color).
    rev = f.paso(
        rev,
        Edit::SetTimelineColor {
            adjustment: timeline_color::Adjustment {
                id: "color:panel".into(),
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

    // 6) Audio: limpieza de diálogo journalada.
    rev = f.paso(rev, primitivas::op_limpieza_dialogo().unwrap());

    // 7) Subtítulos: pista SRT importada sin pérdida silenciosa.
    let srt = "1\n00:00:00,500 --> 00:00:03,000\ndouno · BY MAUCHRYS\n\n\
               2\n00:00:04,000 --> 00:00:07,000\nPanel VFX · Motion Graphics\n";
    rev = f.paso(rev, primitivas::op_importar_subtitulos(srt, Some("srt")).unwrap());
    let _ = rev;

    // Composición: las tres piezas del panel entran en la escena motion
    // que consumen preview y export (misma preparación en sequence).
    let lista = primitivas::list(&f.journal()).unwrap();
    let clases: Vec<&str> = lista["primitivas"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["clase"].as_str().unwrap())
        .collect();
    for esperada in ["keying", "solid", "motion_template", "expression", "audio_cleanup", "subtitle_track"] {
        assert!(clases.contains(&esperada), "falta {esperada} en {clases:?}");
    }
    let view = commands::view(&f.journal()).unwrap();
    let registros = primitivas::read(&view.document).unwrap();
    let capas = panel::capas_de_registros(&registros, FRAMES).unwrap();
    assert_eq!(capas.len(), 4, "sólido + 2 de plantilla + expresión");
    let escena = motion::Scene { layers: capas, ..Default::default() };
    escena.validate().unwrap();

    // Paridad preview/export medida: misma escena, dos resoluciones
    // (preview 160×90, export 640×360); MAE por canal sobre fondo fijo.
    let fondo = [0.25, 0.5, 0.75, 1.];
    let mut mae = 0f64;
    let mut n = 0usize;
    for frame in [15u64, 75, 195, 300] {
        let preview = escena.prepare(frame);
        let export = escena.prepare(frame);
        for y in 0..90usize {
            for x in 0..160usize {
                let a = preview.pixel(x, y, 160, 90, fondo);
                // Centro del bloque 4×4 equivalente en export.
                let b = export.pixel(x * 4 + 2, y * 4 + 2, 640, 360, fondo);
                for c in 0..3 {
                    mae += (a[c] - b[c]).abs() as f64;
                    n += 1;
                }
            }
        }
    }
    mae /= n as f64;
    println!("paridad preview/export panel: MAE {mae:.6} (160×90 vs 640×360)");
    assert!(mae < 0.02, "MAE de paridad {mae}");

    // El sólido multiply tiñe de verdad: frame 75, centro, opacidad 0.4.
    let p = escena.prepare(75).pixel(80, 45, 160, 90, fondo);
    assert!(p[1] < fondo[1] && p[2] < fondo[2], "multiply sin efecto: {p:?}");

    // Abstenciones del panel sin publicar nada.
    let antes = f.status();
    let fuera = panel::op_solido(
        "sol:fuera",
        &panel::Solido {
            start: 300,
            end: 400,
            rgb_milli: [0, 0, 0],
            blend: "normal".into(),
            easing: "suave".into(),
            opacity_keys: vec![panel::ClaveMilli { frame: 0, valor_milli: 500 }],
        },
    )
    .unwrap();
    // El registro valida; la composición contra la secuencia se abstiene.
    let Edit::SetPrimitive { registro } = fuera else { unreachable!() };
    assert!(panel::capas_de_registros(&[registro], FRAMES).is_err());
    assert_eq!(f.status().revision, antes.revision);
}

#[test]
fn panel_multi_instancia_y_quitar_reversible() {
    let f = Fixture::new();
    let solido = |start: u64| {
        panel::op_solido(
            &format!("sol:{start}"),
            &panel::Solido {
                start,
                end: start + 60,
                rgb_milli: [1000, 0, 0],
                blend: "screen".into(),
                easing: "suave".into(),
                opacity_keys: vec![panel::ClaveMilli { frame: 0, valor_milli: 300 }],
            },
        )
        .unwrap()
    };
    let mut rev = f.paso(0, solido(0));
    rev = f.paso(rev, solido(60));
    let lista = primitivas::list(&f.journal()).unwrap();
    assert_eq!(lista["primitivas"].as_array().unwrap().len(), 2, "dos sólidos conviven");
    rev = f.paso(rev, Edit::RemovePrimitive { id: "sol:0".into() });
    let _ = rev;
    let lista = primitivas::list(&f.journal()).unwrap();
    assert_eq!(lista["primitivas"].as_array().unwrap().len(), 1);
}

/// Gate FFmpeg: proof real del render (misma preparación que export)
/// antes/después del panel; undo restaura el proof exacto byte a byte.
/// La ruta con preset (corrientes-exportar) se abstiene con motivos si
/// hay primitivas del panel: no las representa, usa sequence-render.
#[test]
#[ignore = "requiere ffmpeg"]
fn e2e_panel_proof_render_ffmpeg() {
    let f = Fixture::new();
    let r = douno_studio::Runner::default();
    let antes = f.0.join("antes.ppm");
    douno_studio::sequence::proof(&f.journal(), 75, 160, &antes, &r).unwrap();
    let rev = f.paso(
        0,
        panel::op_solido(
            "sol:proof",
            &panel::Solido {
                start: 0,
                end: 150,
                rgb_milli: [650, 630, 960],
                blend: "multiply".into(),
                easing: "geodesica".into(),
                opacity_keys: vec![
                    panel::ClaveMilli { frame: 0, valor_milli: 600 },
                    panel::ClaveMilli { frame: 149, valor_milli: 600 },
                ],
            },
        )
        .unwrap(),
    );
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

#[test]
fn enlace_pick_whip_en_el_journal_con_undo_y_abstenciones() {
    // Pick-whip desde el editor: un sólido cuya opacidad sube y
    // una pieza cuya rotación la sigue ×360°. Preview con motivos
    // en lenguaje de editor, digest/undo/redo exactos por paso, y
    // las abstenciones cruzadas al aprobar: enlace a un origen que
    // no existe y quitar el origen con el enlace vivo.
    let f = Fixture::new();
    let mut rev = f.paso(
        0,
        panel::op_solido(
            "sol:base",
            &panel::Solido {
                start: 0,
                end: 120,
                rgb_milli: [900, 900, 900],
                blend: "normal".into(),
                easing: "lineal".into(),
                opacity_keys: vec![
                    panel::ClaveMilli { frame: 0, valor_milli: 0 },
                    panel::ClaveMilli { frame: 119, valor_milli: 1000 },
                ],
            },
        )
        .unwrap(),
    );
    let pieza = panel::PiezaExpresion {
        start: 0,
        end: 120,
        forma: panel::FormaBase {
            shape: motion::Shape::Ellipse,
            paint: motion::Paint::Solid { rgb: [1., 0.5, 0.] },
            x_milli: 0,
            y_milli: 0,
            width_milli: 200,
            height_milli: 200,
            rotation_milli: 0,
            opacity_milli: 1000,
            blend: "normal".into(),
        },
        expresion: None,
        enlace: Some(panel::EnlacePickWhip {
            parametro: "rotation".into(),
            registro_origen: "sol:base".into(),
            parametro_origen: "opacity".into(),
            factor_milli: 360_000,
            desplazamiento_milli: 0,
            rango_milli: [0, 360_000],
        }),
    };
    // Motivos visibles en lenguaje de editor antes de aprobar.
    let op = panel::op_pick_whip("expr:giro", &pieza).unwrap();
    let preview = primitivas::preview(&f.journal(), &op).unwrap();
    assert!(
        preview["motivos"].as_array().unwrap().iter().any(|m| {
            m.as_str()
                .unwrap()
                .contains("enlace: la rotación sigue a la opacidad de «sol:base»")
        }),
        "{:?}",
        preview["motivos"]
    );
    rev = f.paso(rev, op);
    let _ = rev;

    // La capa resuelta gira siguiendo la opacidad del sólido.
    let view = commands::view(&f.journal()).unwrap();
    let registros = primitivas::read(&view.document).unwrap();
    let capas = panel::capas_de_registros(&registros, FRAMES).unwrap();
    let giro = capas.iter().find(|c| c.id == "panel:expr:giro").unwrap();
    assert!(giro.rotation.at(0.).abs() < 0.01, "{:?}", giro.rotation.at(0.));
    assert!(
        (giro.rotation.at(119.) - 360.).abs() < 0.5,
        "{:?}",
        giro.rotation.at(119.)
    );
    println!(
        "pick-whip e2e: rotación cuadro 0 = {:.2}°, cuadro 119 = {:.2}°",
        giro.rotation.at(0.),
        giro.rotation.at(119.)
    );

    // Enlace a un origen inexistente: la vista previa se abstiene
    // nombrándolo, sin publicar nada.
    let mut huerfana = pieza.clone();
    huerfana.enlace.as_mut().unwrap().registro_origen = "sol:fantasma".into();
    let op = panel::op_pick_whip("expr:huerfana", &huerfana).unwrap();
    let e = primitivas::preview(&f.journal(), &op)
        .unwrap_err()
        .to_string();
    assert!(e.contains("sol:fantasma") && e.contains("no existe"), "{e}");

    // Quitar el origen con el enlace vivo también se abstiene al
    // aprobar: el enlace nunca queda colgando en silencio.
    let e = primitivas::preview(
        &f.journal(),
        &Edit::RemovePrimitive { id: "sol:base".into() },
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("sol:base"), "{e}");
}
