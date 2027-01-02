//! E2E paquete 3: importar foto RAW desde la superficie del
//! editor (journal con motivos → digest → commit → undo/redo con
//! hash exacto), catálogo con inventario RAW derivado y RAW de
//! cine que se abstiene nombrando su SDK sin entrar al journal.

use douno_studio::{
    commands::{self, Action, Edit, Request},
    migration, panel, primitivas, raw_editor,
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
            "studio-raw-e2e-{}-{}",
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
    fn paso(&self, rev: u64, op: Edit) -> u64 {
        let antes = commands::status(&self.journal()).unwrap();
        assert_eq!(antes.revision, rev);
        let preview = primitivas::preview(&self.journal(), &op).unwrap();
        assert!(!preview["motivos"].as_array().unwrap().is_empty());
        let approval = preview["approval_sha256"].as_str().unwrap().to_string();
        assert!(
            primitivas::commit(&self.journal(), op.clone(), &"0".repeat(64)).is_err(),
            "digest alterado debió rechazar"
        );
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
        assert_eq!(
            commands::status(&self.journal()).unwrap().document_sha256,
            antes.document_sha256,
            "undo no restaura el hash exacto"
        );
        accion(rev + 2, &format!("redo-{rev}"), Action::Redo);
        assert_eq!(
            commands::status(&self.journal()).unwrap().document_sha256,
            receipt.document_sha256
        );
        rev + 3
    }
}

#[test]
fn e2e_raw_foto_journalado_y_cine_abstiene() {
    let f = Fixture::new();
    let dng = f.0.join("foto.dng");
    fs::write(&dng, douno_raw_frontera::fixture_dng_sintetico(64, 48)).unwrap();

    // Inspección de superficie: reconocido, foto, estado visible.
    let vista = raw_editor::inspeccionar(&dng);
    assert_eq!(vista["reconocido"], true);
    assert_eq!(vista["formato"], "dng");
    assert_eq!(vista["familia"], "foto");

    // Importación journalada completa con undo/redo exactos.
    let rev = f.paso(0, raw_editor::op_importar_raw("raw:foto", &dng).unwrap());
    assert_eq!(rev, 3);
    let view = commands::view(&f.journal()).unwrap();
    let registros = primitivas::read(&view.document).unwrap();
    let raw = registros
        .iter()
        .find(|r| r.clase == "raw_frontera")
        .unwrap();
    let registro: raw_editor::RegistroRaw = serde_json::from_value(raw.payload.clone()).unwrap();
    assert_eq!(registro.formato, "dng");
    assert_eq!((registro.ancho, registro.alto), (64, 48));
    assert!(registro.inventario.verificar());
    assert_eq!(registro.fuente_sha256.len(), 64);

    // RAW de cine: inspección con SDK y abstención al importar,
    // sin registro fingido en el journal.
    let braw = f.0.join("clip.braw");
    let mut bytes = Vec::new();
    bytes.extend(8u32.to_be_bytes());
    bytes.extend(b"wide");
    bytes.extend(0u32.to_be_bytes());
    bytes.extend(b"mdat");
    bytes.extend([0u8; 64]);
    bytes.extend(b"bmdf");
    fs::write(&braw, bytes).unwrap();
    let vista = raw_editor::inspeccionar(&braw);
    assert_eq!(vista["formato"], "braw");
    assert_eq!(vista["familia"], "cine");
    assert_eq!(vista["sdk"]["variable"], "EDIT_BRAW_SDK_DIR");
    let e = raw_editor::op_importar_raw("raw:clip", &braw).unwrap_err();
    assert!(e.to_string().contains("Blackmagic"), "{e}");
    assert_eq!(commands::status(&f.journal()).unwrap().revision, rev);

    // Catálogo: fila RAW en el journal e inventario derivado con
    // los diez formatos y licencias exactas.
    let catalogo = panel::catalogo();
    let fila = catalogo["operaciones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["clase"] == "raw_frontera")
        .expect("fila RAW en el catálogo");
    assert_eq!(fila["en_journal"], true);
    let formatos = catalogo["raw"]["formatos"].as_array().unwrap();
    assert_eq!(formatos.len(), 10);
    let licencias = catalogo["raw"]["licencias"].as_array().unwrap();
    assert!(
        licencias
            .iter()
            .any(|l| l["licencia"] == "LGPL-2.1"
                && l["componente"].as_str().unwrap().contains("rawler")),
        "{licencias:?}"
    );
    assert!(
        licencias
            .iter()
            .any(|l| l["licencia"].as_str().unwrap().contains("CDDL-1.0")),
        "LibRaw declarado como no incorporado"
    );
}
