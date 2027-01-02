//! E2E paquete D Motion: anuncio de mapa y anuncio de producto
//! desde la superficie del editor (journal + preview/digest/commit,
//! undo/redo con hash exacto), composición paridad revisión/entrega
//! y abstenciones nombradas. Sin marcas ajenas: pin, fuente y
//! paleta propios; sin IA en el producto.
use douno_motion_graphics as motion;
use douno_studio::{
    commands::{self, Action, Edit, Request},
    migration, panel, primitivas,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

const FRAMES: u64 = 360; // fixture demo: 150 + 90 + 120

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
            "studio-panel-mapa-e2e-{}-{}",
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
    /// Paso completo del editor: preview con motivos → digest
    /// alterado rechaza → commit → undo hash exacto → redo.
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
        let accion = |r: u64, id: &str, change: Action| {
            commands::commit(
                &self.journal(),
                Request { expected_revision: r, request_id: id.into(), change },
            )
            .unwrap()
        };
        accion(rev + 1, &format!("undo-{rev}"), Action::Undo);
        assert_eq!(
            self.status().document_sha256, antes.document_sha256,
            "undo no restaura el hash exacto"
        );
        accion(rev + 2, &format!("redo-{rev}"), Action::Redo);
        assert_eq!(self.status().document_sha256, receipt.document_sha256);
        rev + 3
    }
    fn registros(&self) -> Vec<primitivas::Registro> {
        let view = commands::view(&self.journal()).unwrap();
        primitivas::read(&view.document).unwrap()
    }
}

#[test]
fn e2e_anuncio_mapa_y_producto_journalados() {
    let f = Fixture::new();
    let mut rev = 0;

    // Anuncio de mapa completo sobre la secuencia demo (360 cuadros).
    let mapa = panel::AnuncioMapa {
        start: 0,
        escena: motion::mapa::MapaMotion::default(),
    };
    rev = f.paso(rev, panel::op_mapa("mapa:karen", &mapa).unwrap());

    // Composición: las capas del registro componen igual dos veces
    // (paridad revisión/entrega por construcción, medida por huella).
    let registros = f.registros();
    let capas_a = panel::capas_de_registros(&registros, FRAMES).unwrap();
    let capas_b = panel::capas_de_registros(&registros, FRAMES).unwrap();
    assert!(capas_a.len() > 60, "{} capas", capas_a.len());
    let escena_a = motion::Scene { layers: capas_a, ..Default::default() };
    let escena_b = motion::Scene { layers: capas_b, ..Default::default() };
    escena_a.validate().unwrap();
    for cuadro in [20u64, 90, 170, 250, 355] {
        let a = motion::mapa::muestrear(&escena_a, cuadro, 90, 160);
        let b = motion::mapa::muestrear(&escena_b, cuadro, 90, 160);
        assert_eq!(
            motion::mapa::huella(&a),
            motion::mapa::huella(&b),
            "cuadro {cuadro} difiere entre composiciones"
        );
        assert!(a.iter().map(|&v| v as u64).sum::<u64>() > 10_000);
    }
    // Revisión de diseño determinista sobre lo compuesto.
    let revision = motion::director::revisar_diseno(&escena_a, 0.5625, 30);
    assert!(revision.puntaje >= 60, "{revision:?}");

    // Fuera de la secuencia se abstiene nombrando, no recorta.
    let mut fuera = mapa.clone();
    fuera.start = 60;
    let registro_fuera = primitivas::Registro::nuevo(
        "mapa:fuera".into(),
        "motion_mapa".into(),
        None,
        None,
        serde_json::to_value(&fuera).unwrap(),
        vec!["prueba".into()],
    )
    .unwrap();
    assert!(panel::capas_de_registros(&[registro_fuera], FRAMES).is_err());

    // Anuncio de producto desde logo+fotos, segunda instancia.
    let anuncio = panel::AnuncioProductoPanel {
        start: 0,
        anuncio: motion::director::AnuncioProducto::default(),
    };
    rev = f.paso(rev, panel::op_anuncio("anuncio:edit", &anuncio).unwrap());
    let _ = rev;

    // Ambas clases conviven (multi-instancia) y componen juntas.
    let registros = f.registros();
    assert_eq!(
        registros.iter().filter(|r| r.clase.starts_with("motion_")).count(),
        2
    );
    let capas = panel::capas_de_registros(&registros, FRAMES).unwrap();
    assert!(capas.len() > 150, "{} capas compuestas", capas.len());

    // Catálogo: filas visibles para ambas, sin jerga en superficie.
    let catalogo = panel::catalogo();
    let ops = catalogo["operaciones"].as_array().unwrap();
    for clase in ["motion_mapa", "motion_anuncio"] {
        let fila = ops.iter().find(|o| o["clase"] == clase).unwrap();
        assert_eq!(fila["en_journal"], true);
        assert!(!fila["nombre"].as_str().unwrap().is_empty());
    }
}

#[test]
fn e2e_html_y_video3d_journalados() {
    use douno_studio::panel3d;
    let f = Fixture::new();
    let mut rev = 0;

    // Composición HTML (plantilla anuncio) sobre la secuencia demo.
    let html = panel::ComposicionHtmlPanel {
        start: 0,
        html: motion::html::plantilla_anuncio_html("EdiT", &["Rapido", "Sin IA"], "Pruébalo"),
        ancho: 1080,
        alto: 1920,
        fps: 30,
        duracion_s: 10.,
    };
    rev = f.paso(
        rev,
        panel::op_composicion_html("html:anuncio", &html).unwrap(),
    );

    // Paridad: las capas componen igual dos veces, cuadro a cuadro.
    let registros = f.registros();
    let capas_a = panel::capas_de_registros(&registros, FRAMES).unwrap();
    let capas_b = panel::capas_de_registros(&registros, FRAMES).unwrap();
    assert!(capas_a.len() >= 6);
    let escena_a = motion::Scene {
        layers: capas_a,
        ..Default::default()
    };
    let escena_b = motion::Scene {
        layers: capas_b,
        ..Default::default()
    };
    for cuadro in [10u64, 90, 200, 299] {
        assert_eq!(
            motion::mapa::huella(&motion::mapa::muestrear(&escena_a, cuadro, 90, 160)),
            motion::mapa::huella(&motion::mapa::muestrear(&escena_b, cuadro, 90, 160)),
            "cuadro {cuadro}"
        );
    }

    // Video 3D programable: segunda clase, misma secuencia.
    let video = panel::Video3dPanel {
        start: 0,
        video: douno_linear_render::video3d::Video3d {
            duracion: 300,
            ..Default::default()
        },
    };
    rev = f.paso(rev, panel::op_video_3d("video3d:producto", &video).unwrap());
    let _ = rev;

    let registros = f.registros();
    assert_eq!(registros.len(), 2);
    let escenas = panel3d::escenas_de_registros(&registros, FRAMES).unwrap();
    assert_eq!(escenas.len(), 1);
    assert_eq!((escenas[0].start, escenas[0].end), (0, 300));
    // QC sobre fotograma renderizado por el motor propio.
    let qc = douno_linear_render::video3d::qc(&escenas[0], 150, 72, 128).unwrap();
    assert!(qc.cobertura > 0.05, "{qc:?}");

    // Catálogo: filas journaladas para ambas clases nuevas.
    let catalogo = panel::catalogo();
    let ops = catalogo["operaciones"].as_array().unwrap();
    for clase in ["composicion_html", "video_3d"] {
        let fila = ops.iter().find(|o| o["clase"] == clase).unwrap();
        assert_eq!(fila["en_journal"], true, "{clase}");
    }
}
