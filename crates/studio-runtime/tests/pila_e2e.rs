//! E2E pila de efectos + plantillas sin perder elementos: montar,
//! reordenar, duplicar, bypass, exportar plantilla, inventario de
//! impacto firmado y aplicar en los tres modos con undo hash exacto.
use douno_studio::{
    commands::{self, Action, Edit, Request},
    migration, panel, pila, primitivas,
};
use std::{
    collections::BTreeMap,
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
            "studio-pila-e2e-{}-{}",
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
    fn doc(&self) -> migration::Document {
        commands::view(&self.journal()).unwrap().document
    }
    fn ids(&self) -> Vec<String> {
        primitivas::read(&self.doc())
            .unwrap()
            .iter()
            .map(|r| r.id.clone())
            .collect()
    }
}

fn solido(rgb: [u16; 3], blend: &str) -> panel::Solido {
    panel::Solido {
        start: 0,
        end: 90,
        rgb_milli: rgb,
        blend: blend.into(),
        easing: "suave".into(),
        opacity_keys: vec![panel::ClaveMilli {
            frame: 0,
            valor_milli: 400,
        }],
    }
}

#[test]
fn e2e_pila_montar_reordenar_duplicar_bypass() {
    let f = Fixture::new();
    let mut rev = f.commit(
        0,
        "a",
        vec![panel::op_solido("sol:a", &solido([1000, 0, 0], "multiply")).unwrap()],
    );
    rev = f.commit(
        rev,
        "b",
        vec![panel::op_solido("sol:b", &solido([0, 0, 1000], "screen")).unwrap()],
    );
    assert_eq!(f.ids(), ["sol:a", "sol:b"]);
    // Reordenar es edición real: el orden de montaje cambia.
    rev = f.commit(
        rev,
        "mover",
        vec![Edit::MovePrimitive {
            id: "sol:b".into(),
            position: 0,
        }],
    );
    assert_eq!(f.ids(), ["sol:b", "sol:a"]);
    let capas = panel::capas_de_registros(&primitivas::read(&f.doc()).unwrap(), 360).unwrap();
    assert_eq!(capas[0].id, "panel:sol:b");
    // Duplicar encima del original.
    rev = f.commit(
        rev,
        "dup",
        vec![Edit::DuplicatePrimitive {
            id: "sol:a".into(),
            new_id: "sol:a2".into(),
        }],
    );
    assert_eq!(f.ids(), ["sol:b", "sol:a", "sol:a2"]);
    // Bypass: no compone, pero no se pierde.
    rev = f.commit(
        rev,
        "bypass",
        vec![Edit::SetPrimitiveEnabled {
            id: "sol:a".into(),
            enabled: false,
        }],
    );
    let registros = primitivas::read(&f.doc()).unwrap();
    assert_eq!(registros.len(), 3);
    let capas = panel::capas_de_registros(&registros, 360).unwrap();
    assert_eq!(capas.len(), 2, "el apagado no compone");
    let vista = pila::vista(&f.doc()).unwrap();
    assert_eq!(vista["presupuesto"]["efectos"], "3/64");
    // Encender de nuevo y undo exacto de la transacción.
    let antes = commands::status(&f.journal()).unwrap();
    rev = f.commit(
        rev,
        "on",
        vec![Edit::SetPrimitiveEnabled {
            id: "sol:a".into(),
            enabled: true,
        }],
    );
    commands::commit(
        &f.journal(),
        Request {
            expected_revision: rev,
            request_id: "undo".into(),
            change: Action::Undo,
        },
    )
    .unwrap();
    assert_eq!(
        commands::status(&f.journal()).unwrap().document_sha256,
        antes.document_sha256
    );
}

#[test]
fn e2e_plantilla_pila_impacto_y_modos() {
    let f = Fixture::new();
    let mut rev = f.commit(
        0,
        "a",
        vec![panel::op_solido("sol:a", &solido([1000, 0, 0], "multiply")).unwrap()],
    );
    rev = f.commit(
        rev,
        "entrega",
        vec![
            primitivas::op_entrega_nativa(&primitivas::EntregaNativa {
                fundido_cruzado_cuadros: 9,
                ..Default::default()
            })
            .unwrap(),
        ],
    );
    // Exportar → importar verificado (round-trip de la plantilla).
    let plantilla = pila::exportar_pila(&f.doc(), "Mi pila", None).unwrap();
    let plantilla = pila::PlantillaPila::importar(&plantilla.exportar().unwrap()).unwrap();
    assert_eq!(plantilla.elementos.len(), 2);

    // Añadir: la clase única en conflicto se abstiene nombrándola.
    let e = pila::inventario_impacto(&f.doc(), &plantilla, "anadir", "copia", &BTreeMap::new())
        .unwrap_err();
    assert!(e.to_string().contains("no sustituye en silencio"), "{e}");

    // Fusionar por defecto conserva la entrega y añade el sólido
    // remapeado; inventario firmado y undo hash exacto.
    let impacto =
        pila::inventario_impacto(&f.doc(), &plantilla, "fusionar", "copia", &BTreeMap::new())
            .unwrap();
    assert_eq!(impacto.entran.len(), 1, "{impacto:?}");
    assert_eq!(impacto.conservados.len(), 1);
    assert!(impacto.salen.is_empty());
    // Digest de impacto alterado: no se aplica nada.
    assert!(
        pila::ops_aplicar_plantilla(
            &f.doc(),
            &plantilla,
            "fusionar",
            "copia",
            &BTreeMap::new(),
            &"0".repeat(64)
        )
        .is_err()
    );
    let ops = pila::ops_aplicar_plantilla(
        &f.doc(),
        &plantilla,
        "fusionar",
        "copia",
        &BTreeMap::new(),
        &impacto.digest,
    )
    .unwrap();
    let antes = commands::status(&f.journal()).unwrap();
    rev = f.commit(rev, "aplicar", ops);
    assert_eq!(f.ids().len(), 3);
    assert!(f.ids().contains(&"copia:sol:a".to_string()));
    // Nada se perdió: el original y la entrega siguen.
    assert!(f.ids().contains(&"sol:a".to_string()));
    commands::commit(
        &f.journal(),
        Request {
            expected_revision: rev,
            request_id: "undo".into(),
            change: Action::Undo,
        },
    )
    .unwrap();
    assert_eq!(
        commands::status(&f.journal()).unwrap().document_sha256,
        antes.document_sha256,
        "deshacer la plantilla restaura el hash exacto"
    );
    commands::commit(
        &f.journal(),
        Request {
            expected_revision: rev + 1,
            request_id: "redo".into(),
            change: Action::Redo,
        },
    )
    .unwrap();
    rev += 2;

    // Sustituir: la entrega sale declarada en el inventario y entra
    // la de la plantilla remapeada.
    let impacto =
        pila::inventario_impacto(&f.doc(), &plantilla, "sustituir", "otra", &BTreeMap::new())
            .unwrap();
    assert_eq!(impacto.salen.len(), 1, "{impacto:?}");
    assert!(impacto.salen[0].contains("entrega_nativa"));
    let ops = pila::ops_aplicar_plantilla(
        &f.doc(),
        &plantilla,
        "sustituir",
        "otra",
        &BTreeMap::new(),
        &impacto.digest,
    )
    .unwrap();
    let _ = f.commit(rev, "sustituir", ops);
    let ids = f.ids();
    assert!(ids.iter().any(|i| i.starts_with("otra:")), "{ids:?}");
    // Round-trip: exportar la pila resultante conserva payloads.
    let reexportada = pila::exportar_pila(&f.doc(), "Mi pila", None).unwrap();
    let payloads: Vec<_> = reexportada
        .elementos
        .iter()
        .map(|e| (e.clase.clone(), e.payload.clone()))
        .collect();
    for e in &plantilla.elementos {
        assert!(
            payloads.contains(&(e.clase.clone(), e.payload.clone())),
            "payload perdido en round-trip: {}",
            e.clase
        );
    }
    // Catálogo sin jerga en la superficie de la pila.
    let catalogo = panel::catalogo();
    let entrada = catalogo["operaciones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["clase"] == "pila_efectos")
        .expect("pila en el catálogo");
    let texto = format!(
        "{} {} {}",
        entrada["nombre"].as_str().unwrap(),
        entrada["parametros"].as_str().unwrap(),
        entrada["abstencion"].as_str().unwrap()
    )
    .to_lowercase();
    for jerga in ["ffmpeg", "backend", "journal", "digest"] {
        assert!(!texto.contains(jerga), "jerga {jerga}");
    }
}
