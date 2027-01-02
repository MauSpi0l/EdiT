//! Paquete 2-3 E2E: grafo creativo por el journal real
//! (panel-op → commit → replay → undo hash exacto → redo), capa
//! horneada en la composición de entrega y abstenciones nombradas
//! (ciclo, enlace no tipado, digest alterado).
use douno_nucleos::grafo_creativo::{ClaveSenal, InterpolacionSenal, PistaSenal, plantilla};
use douno_studio::{
    commands::{self, Action, Edit, Request},
    grafo_web3d::{CapaDestino, DestinoReal, EnlaceReal, PiezaGrafo},
    migration, panel, primitivas,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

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
            "studio-grafo-web3d-{}-{}",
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
    fn request(
        &self,
        rev: u64,
        id: &str,
        change: Action,
    ) -> douno_studio::Result<commands::Receipt> {
        commands::commit(
            &self.journal(),
            Request {
                expected_revision: rev,
                request_id: id.into(),
                change,
            },
        )
    }
}

fn pieza_tracking() -> PiezaGrafo {
    PiezaGrafo {
        inicio: 0,
        fin: 60,
        tasa_num: 30_000,
        tasa_den: 1001,
        grafo: plantilla("tracking_mascara_luz_espacial")
            .unwrap()
            .persistir(),
        pistas: vec![
            PistaSenal {
                nodo: "tracking_x".into(),
                tasa_num: 30_000,
                tasa_den: 1001,
                interpolacion: InterpolacionSenal::Lineal,
                claves: vec![
                    ClaveSenal {
                        ticks: 0,
                        valor: -0.8,
                    },
                    ClaveSenal {
                        ticks: 59,
                        valor: 0.8,
                    },
                ],
            },
            PistaSenal {
                nodo: "tracking_confianza".into(),
                tasa_num: 30_000,
                tasa_den: 1001,
                interpolacion: InterpolacionSenal::Lineal,
                claves: vec![
                    ClaveSenal {
                        ticks: 0,
                        valor: 0.2,
                    },
                    ClaveSenal {
                        ticks: 59,
                        valor: 1.0,
                    },
                ],
            },
        ],
        enlaces: vec![
            EnlaceReal {
                nodo: "mascara_x".into(),
                destino: DestinoReal::MascaraX,
            },
            EnlaceReal {
                nodo: "mascara_opacidad".into(),
                destino: DestinoReal::MascaraOpacidad,
            },
            EnlaceReal {
                nodo: "espacializacion_pan".into(),
                destino: DestinoReal::PanEspacial,
            },
        ],
        capa: Some(CapaDestino {
            shape: douno_motion_graphics::Shape::RoundedRect { radius: 0.2 },
            paint: douno_motion_graphics::Paint::Solid {
                rgb: [0.9, 0.3, 0.2],
            },
            x: 0.0,
            y: 0.3,
            width: 0.5,
            height: 0.12,
            opacity: 1.0,
        }),
    }
}

#[test]
fn grafo_creativo_journal_commit_replay_undo_redo() {
    let f = Fixture::new();
    let antes = commands::view(&f.journal()).unwrap().status;
    let op = douno_studio::grafo_web3d::op_grafo("grafo-1", &pieza_tracking()).unwrap();
    let recibo = f
        .request(
            antes.revision,
            "req-grafo-1",
            Action::Edit { ops: vec![op] },
        )
        .unwrap();
    assert_ne!(recibo.document_sha256, antes.document_sha256);
    // Replay: el registro persiste y valida desde el journal.
    let vista = commands::view(&f.journal()).unwrap();
    let registros = primitivas::read(&vista.document).unwrap();
    let registro = registros
        .iter()
        .find(|r| r.clase == "grafo_creativo")
        .expect("registro grafo_creativo");
    assert!(registro.motivos.iter().any(|m| m.contains("huella")));
    // La capa horneada entra en la composición (preview = entrega).
    let capas = panel::capas_de_registros(&registros, 60).unwrap();
    assert_eq!(capas.len(), 1);
    assert!((capas[0].x.at(0.0) + 0.4).abs() < 0.01);
    assert!((capas[0].x.at(59.0) - 0.4).abs() < 0.01);
    // Undo restaura el hash exacto; redo reaplica.
    f.request(recibo.revision, "req-undo", Action::Undo)
        .unwrap();
    let tras_undo = commands::view(&f.journal()).unwrap().status;
    assert_eq!(tras_undo.document_sha256, antes.document_sha256);
    f.request(tras_undo.revision, "req-redo", Action::Redo)
        .unwrap();
    let tras_redo = commands::view(&f.journal()).unwrap().status;
    assert_eq!(tras_redo.document_sha256, recibo.document_sha256);
}

#[test]
fn grafo_creativo_abstenciones_nombradas_no_entran() {
    let f = Fixture::new();
    let antes = commands::view(&f.journal()).unwrap().status;
    // Enlace no tipado: tracking_x (-1..1) no dirige la opacidad.
    let mut mala = pieza_tracking();
    mala.enlaces[1].nodo = "tracking_x".into();
    assert!(douno_studio::grafo_web3d::op_grafo("malo", &mala).is_err());
    // Ciclo en el grafo persistido: no se aprueba.
    let mut ciclica = pieza_tracking();
    ciclica
        .grafo
        .aristas
        .push(douno_nucleos::grafo_creativo::Arista {
            desde: "mascara_x".into(),
            hacia: "tracking_x".into(),
            curva: douno_nucleos::grafo_creativo::Curva::Lineal,
            ganancia: 0.5,
            desplazamiento: 0.0,
        });
    assert!(douno_studio::grafo_web3d::op_grafo("ciclico", &ciclica).is_err());
    // Digest alterado a mano en el registro: el journal rechaza.
    let op = douno_studio::grafo_web3d::op_grafo("grafo-1", &pieza_tracking()).unwrap();
    let Edit::SetPrimitive { mut registro } = op else {
        panic!("SetPrimitive")
    };
    registro.payload["fin"] = serde_json::json!(61);
    let resultado = f.request(
        antes.revision,
        "req-alterado",
        Action::Edit {
            ops: vec![Edit::SetPrimitive { registro }],
        },
    );
    assert!(resultado.is_err(), "digest alterado debe rechazar");
    let despues = commands::view(&f.journal()).unwrap().status;
    assert_eq!(despues.document_sha256, antes.document_sha256);
}
