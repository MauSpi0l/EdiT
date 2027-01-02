//! E2E señales/escenas (prioridad Mau 2026-12-28 20:29 + compartir
//! plantillas 20:31): plantilla de escena ajustable y compartible
//! desde la superficie del editor —archivo firmado, personalización
//! con inventario, journal con digest/undo exacto, capas compuestas
//! en su sitio medido y menú sencillo por modelados—.
use douno_studio::{
    commands::{self, Action, Edit, Request},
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
            "studio-senales-e2e-{}-{}",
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
}

fn plantilla() -> panel::PlantillaEscena {
    panel::PlantillaEscena {
        start: 0,
        end: 90,
        nombre: "Intro producto".into(),
        partes: vec![
            panel::ParteEscena {
                nombre: "titulo".into(),
                inicio: 0,
                duracion: 90,
                x_milli: 0,
                y_milli: 320,
                ancho_milli: 600,
                alto_milli: 140,
                rgb_milli: [900, 850, 800],
                blend: "normal".into(),
                ajustable: true,
            },
            panel::ParteEscena {
                nombre: "marca".into(),
                inicio: 30,
                duracion: 60,
                x_milli: 350,
                y_milli: -350,
                ancho_milli: 180,
                alto_milli: 180,
                rgb_milli: [600, 500, 1000],
                blend: "screen".into(),
                ajustable: false,
            },
        ],
        factor_velocidad_milli: 1500,
        ganancia_rgb_milli: [1100, 1000, 950],
    }
}

#[test]
fn plantilla_compartida_personalizada_y_journalada() {
    // Compartir: archivo propio firmado, sin cuenta ni nube.
    let archivo = panel::ArchivoPlantillaEscena::nuevo("Mau".into(), plantilla()).unwrap();
    let texto = archivo.exportar().unwrap();
    let importada = panel::ArchivoPlantillaEscena::importar(&texto).unwrap();
    assert_eq!(importada, archivo);
    // Archivo alterado: digest rechaza.
    let alterado = texto.replace("Intro producto", "Intro alterada");
    assert!(panel::ArchivoPlantillaEscena::importar(&alterado).is_err());

    // Personalizar al importar: mover la parte ajustable, con
    // inventario conserva/transforma/abstiene.
    let (personal, inventario) = importada
        .personalizar("Otro usuario".into(), &[("titulo", -120, 40)])
        .unwrap();
    assert_eq!(inventario["conserva"].as_array().unwrap().len(), 2);
    assert_eq!(inventario["abstiene"].as_array().unwrap().len(), 0);
    assert_eq!(personal.plantilla.partes[0].x_milli, -120);
    // Parte fija no se mueve en silencio.
    let mut copia = personal.plantilla.clone();
    assert!(copia.mover_parte("marca", 10, 0).is_err());
    assert!(copia.mover_parte("titulo", -5000, 0).is_err());

    // Desde el editor: preview con motivos, digest alterado
    // rechaza, commit, undo restaura el hash exacto, redo reaplica.
    let fx = Fixture::new();
    let antes = commands::status(&fx.journal()).unwrap();
    let op: Edit = panel::op_plantilla_escena("escena-intro", &personal.plantilla).unwrap();
    let preview = primitivas::preview(&fx.journal(), &op).unwrap();
    assert!(!preview["motivos"].as_array().unwrap().is_empty());
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    assert!(primitivas::commit(&fx.journal(), op.clone(), &"0".repeat(64)).is_err());
    primitivas::commit(&fx.journal(), op, &approval).unwrap();
    let despues = commands::status(&fx.journal()).unwrap();
    assert_eq!(despues.revision, antes.revision + 1);
    assert_ne!(despues.document_sha256, antes.document_sha256);

    // Las partes componen en su sitio medido.
    let view = commands::view(&fx.journal()).unwrap();
    let registros = primitivas::read(&view.document).unwrap();
    let capas = panel::capas_de_registros(&registros, 360).unwrap();
    let titulo = capas.iter().find(|c| c.id.contains("titulo")).unwrap();
    assert_eq!(titulo.x.at(0.0), -0.12);
    assert_eq!(capas.len(), 2);

    let undo = commands::commit(
        &fx.journal(),
        Request {
            expected_revision: despues.revision,
            request_id: "senales-undo".into(),
            change: Action::Undo,
        },
    )
    .unwrap();
    assert_eq!(undo.document_sha256, antes.document_sha256);
    let redo = commands::commit(
        &fx.journal(),
        Request {
            expected_revision: undo.revision,
            request_id: "senales-redo".into(),
            change: Action::Redo,
        },
    )
    .unwrap();
    assert_eq!(redo.document_sha256, despues.document_sha256);
}

#[test]
fn menu_sencillo_por_modelados() {
    let catalogo = panel::catalogo();
    let modelados = catalogo["modelados"].as_array().unwrap();
    assert_eq!(modelados.len(), 8);
    assert!(modelados
        .iter()
        .any(|m| m["nombre"] == "Anuncios"
            && m["piezas"].as_array().unwrap().iter().any(|p| p == "Anuncio de mapa")
            && m["piezas"].as_array().unwrap().iter().any(|p| p == "Anuncio de producto")));
    for m in modelados {
        let piezas = m["piezas"].as_array().unwrap();
        assert!(!piezas.is_empty() && piezas.len() <= 5, "modelado infinito: {m}");
    }
    assert!(modelados
        .iter()
        .any(|m| m["nombre"] == "Escenas"
            && m["piezas"].as_array().unwrap().iter().any(|p| p == "Compartir plantillas")));
    // La clase nueva tiene fila visible en el catálogo.
    assert!(catalogo["operaciones"]
        .as_array()
        .unwrap()
        .iter()
        .any(|o| o["clase"] == "plantilla_escena"));
}
