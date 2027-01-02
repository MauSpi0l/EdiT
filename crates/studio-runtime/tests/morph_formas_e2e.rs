//! Paquete 5 E2E: morphing completo y formas sin perder tiempo
//! por el journal real (preview → digest → commit → undo hash
//! exacto → redo), opciones de entrega nativa, importación
//! OBJ/glTF/.blend con inventario y plantilla firmada.
use douno_linear_render::dissolve::{Kind, Spec};
use douno_linear_render::formas::{FormaSpec, ParametrosForma, PlantillaForma};
use douno_linear_render::morphing::{MascaraZona, Morph, ZonaMorph};
use douno_studio::{
    commands::{self, Action, Edit, Request},
    interop, migration, morph_formas, panel, primitivas,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

const RED: &str = "v:8cf4422ae61ce38038243bbb";
const BLUE: &str = "v:bfecacfbe2360231c1f4ce0f";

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
            "studio-morph-formas-{}-{}",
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
    fn aplicar_undo_redo(&self, rev: u64, op: Edit) {
        let before = commands::status(&self.journal()).unwrap();
        assert_eq!(before.revision, rev);
        let preview = primitivas::preview(&self.journal(), &op).unwrap();
        assert!(!preview["motivos"].as_array().unwrap().is_empty());
        let approval = preview["approval_sha256"].as_str().unwrap().to_string();
        assert!(primitivas::commit(&self.journal(), op.clone(), &"0".repeat(64)).is_err());
        let out = primitivas::commit(&self.journal(), op, &approval).unwrap();
        let receipt: commands::Receipt = serde_json::from_value(out["receipt"].clone()).unwrap();
        self.request(rev + 1, &format!("undo-{rev}"), Action::Undo)
            .unwrap();
        assert_eq!(
            commands::status(&self.journal()).unwrap().document_sha256,
            before.document_sha256,
            "undo no restaura el hash exacto"
        );
        self.request(rev + 2, &format!("redo-{rev}"), Action::Redo)
            .unwrap();
        assert_eq!(
            commands::status(&self.journal()).unwrap().document_sha256,
            receipt.document_sha256
        );
    }
}

fn morph_dos_zonas() -> Morph {
    let mut m = Morph::defecto();
    m.zonas[0].mascara = MascaraZona::Elipse {
        centro_milli: [500, 500],
        radios_milli: [420, 420],
    };
    let centro = m.zonas[0].malla.puntos.len() / 2;
    m.zonas[0].malla.puntos[centro].a_milli = [420, 500];
    m.zonas[0].malla.puntos[centro].b_milli = [580, 500];
    m.zonas.push(ZonaMorph {
        nombre: "fondo".into(),
        mascara: MascaraZona::Rect {
            rect_milli: [0, 700, 1000, 1000],
        },
        feather_milli: 80,
        invertida: false,
        peso_milli: 600,
        malla: douno_linear_render::morphing::MallaMorph::identidad([0, 700, 1000, 1000], 3, 2),
    });
    m.recorte.lados_milli = [40, 0, 40, 0];
    m.recorte.feather_milli = 60;
    m.easing = "geodesica".into();
    m.tau_milli = [100, 900];
    m
}

#[test]
fn morphing_y_forma_journal_entrega_y_catalogo() {
    let f = Fixture::new();
    f.request(
        0,
        "unlock",
        Action::Edit {
            ops: vec![Edit::SetLocked {
                id: BLUE.into(),
                locked: false,
            }],
        },
    )
    .unwrap();
    let pieza = morph_formas::PiezaMorphing {
        a: RED.into(),
        b: BLUE.into(),
        spec: Spec {
            kind: Kind::Morphing,
            duration: 10,
            ..Default::default()
        },
        morph: Box::new(morph_dos_zonas()),
    };
    let op = morph_formas::op_morphing("morph:red-blue", &pieza, Some(f.source(RED))).unwrap();
    f.aplicar_undo_redo(1, op);
    // El puente real es el morphing aprobado.
    let view = commands::view(&f.journal()).unwrap();
    let corte = douno_studio::transitions::cuts(&view.document)
        .unwrap()
        .get(RED)
        .cloned()
        .expect("puente morphing");
    assert_eq!(corte.spec.kind, Kind::Morphing);
    assert_eq!(corte.morph.as_deref(), Some(&morph_dos_zonas()));
    // La entrega nativa lo compone (no lo descarta en silencio).
    let frames = view.document.sequence.frames as u64;
    let opciones = primitivas::opciones_nativas_journal(&f.journal(), frames, None).unwrap();
    assert_eq!(opciones.transiciones.len(), 1);
    assert!(opciones.transiciones[0].morph.is_some());

    // Forma rápida desde biblioteca + plantilla firmada.
    let plantilla = PlantillaForma::nueva(
        "Estrella compartida",
        "Mau",
        FormaSpec::Biblioteca {
            nombre: "estrella".into(),
            parametros: ParametrosForma {
                detalle: 5,
                ..Default::default()
            },
        },
        [950, 750, 250],
    )
    .unwrap();
    let texto = plantilla.exportar().unwrap();
    let importada = PlantillaForma::importar(&texto).unwrap();
    let mut forma = morph_formas::PiezaForma::desde_plantilla(0, 90, &importada).unwrap();
    forma.giro_y_grados = 360;
    let op = morph_formas::op_forma("forma:estrella", &forma).unwrap();
    f.aplicar_undo_redo(4, op);
    let opciones = primitivas::opciones_nativas_journal(&f.journal(), frames, None).unwrap();
    assert_eq!(opciones.escenas3d.len(), 1, "la forma entra en la entrega");
    assert!(opciones.escenas3d[0].triangulos() > 20);

    // Catálogo: filas visibles para ambas clases, backend oculto.
    let catalogo = panel::catalogo();
    let operaciones = catalogo["operaciones"].as_array().unwrap();
    for clase in ["morphing", "forma_rapida"] {
        let fila = operaciones
            .iter()
            .find(|o| o["clase"] == clase)
            .unwrap_or_else(|| panic!("sin fila de catálogo para {clase}"));
        assert_eq!(fila["en_journal"], true);
        assert_eq!(fila["preview_digest_undo"], true);
    }
    // Quitar el morphing retira el puente en la misma transacción.
    f.aplicar_undo_redo(
        7,
        Edit::RemovePrimitive {
            id: "morph:red-blue".into(),
        },
    );
    let view = commands::view(&f.journal()).unwrap();
    assert!(
        douno_studio::transitions::cuts(&view.document)
            .unwrap()
            .is_empty()
    );
}

/// Escritor .blend sintético mínimo con SDNA real: un objeto Cube
/// con malla tetraedro (Object/Mesh/MVert/MLoop/MPoly/ID).
fn blend_sintetico() -> Vec<u8> {
    // Tipos y estructuras del subconjunto que lee el importador.
    let tipos = [
        "char", "short", "int", "float", "void", "ID", "Object", "Mesh", "MVert", "MLoop", "MPoly",
    ];
    let tamanos: [u16; 11] = [1, 2, 4, 4, 0, 66, 0, 0, 24, 8, 16];
    // (tipo, campos[(tipo, nombre)])
    let estructuras: Vec<(usize, Vec<(usize, &str)>)> = vec![
        (5, vec![(0, "name[66]")]), // ID
        (
            6,
            vec![
                (5, "id"),
                (1, "type"),
                (2, "pad"),
                (4, "*data"),
                (3, "loc[3]"),
                (3, "rot[3]"),
                (3, "size[3]"),
            ],
        ), // Object
        (
            7,
            vec![
                (5, "id"),
                (0, "pad[2]"),
                (2, "totvert"),
                (2, "totloop"),
                (2, "totpoly"),
                (4, "*mvert"),
                (4, "*mloop"),
                (4, "*mpoly"),
            ],
        ), // Mesh
        (
            8,
            vec![
                (3, "co[3]"),
                (1, "no[3]"),
                (0, "flag"),
                (0, "bweight"),
                (0, "pad2[4]"),
            ],
        ), // MVert 24
        (9, vec![(2, "v"), (2, "e")]), // MLoop
        (
            10,
            vec![
                (2, "loopstart"),
                (2, "totloop"),
                (1, "mat_nr"),
                (0, "flag"),
                (0, "pad[5]"),
            ],
        ), // MPoly 16
    ];
    let mut nombres: Vec<String> = Vec::new();
    for (_, campos) in &estructuras {
        for (_, n) in campos {
            if !nombres.iter().any(|x| x == n) {
                nombres.push(n.to_string());
            }
        }
    }
    let mut dna = b"SDNA".to_vec();
    let seccion_cadenas = |dna: &mut Vec<u8>, etiqueta: &[u8; 4], cadenas: &[String]| {
        dna.extend(etiqueta);
        dna.extend((cadenas.len() as u32).to_le_bytes());
        for c in cadenas {
            dna.extend(c.as_bytes());
            dna.push(0);
        }
        while dna.len() % 4 != 0 {
            dna.push(0);
        }
    };
    seccion_cadenas(&mut dna, b"NAME", &nombres);
    seccion_cadenas(
        &mut dna,
        b"TYPE",
        &tipos.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
    );
    dna.extend(b"TLEN");
    for t in tamanos {
        dna.extend(t.to_le_bytes());
    }
    while dna.len() % 4 != 0 {
        dna.push(0);
    }
    dna.extend(b"STRC");
    dna.extend((estructuras.len() as u32).to_le_bytes());
    for (tipo, campos) in &estructuras {
        dna.extend((*tipo as u16).to_le_bytes());
        dna.extend((campos.len() as u16).to_le_bytes());
        for (ct, nombre) in campos {
            dna.extend((*ct as u16).to_le_bytes());
            dna.extend((nombres.iter().position(|n| n == nombre).unwrap() as u16).to_le_bytes());
        }
    }

    let bloque = |codigo: &[u8; 4], datos: &[u8], direccion: u64, sdna: u32, cuenta: u32| {
        let mut b = Vec::new();
        b.extend(codigo);
        b.extend((datos.len() as u32).to_le_bytes());
        b.extend(direccion.to_le_bytes());
        b.extend(sdna.to_le_bytes());
        b.extend(cuenta.to_le_bytes());
        b.extend(datos);
        b
    };
    let id = |nombre: &str| {
        let mut v = vec![0u8; 66];
        v[..nombre.len()].copy_from_slice(nombre.as_bytes());
        v
    };
    // MVert: 4 vértices tetraedro.
    let mut mvert = Vec::new();
    for co in [[0f32, 0., 1.], [1., 0., 0.], [0., 1., 0.], [0., 0., 0.]] {
        for v in co {
            mvert.extend(v.to_le_bytes());
        }
        mvert.extend([0u8; 12]);
    }
    // MLoop: 4 caras × 3.
    let caras = [[0u32, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]];
    let mut mloop = Vec::new();
    for cara in caras {
        for v in cara {
            mloop.extend(v.to_le_bytes());
            mloop.extend(0u32.to_le_bytes());
        }
    }
    let mut mpoly = Vec::new();
    for i in 0..4 {
        mpoly.extend((i * 3i32).to_le_bytes());
        mpoly.extend(3i32.to_le_bytes());
        mpoly.extend([0u8; 8]);
    }
    // Mesh: id + totvert/totloop/totpoly + punteros (alineados a 8:
    // tras id(66) el offset de totvert se alinea a 68).
    let mut mesh = id("MECube");
    mesh.extend([0u8; 2]);
    mesh.extend(4i32.to_le_bytes());
    mesh.extend(12i32.to_le_bytes());
    mesh.extend(4i32.to_le_bytes());
    mesh.extend(0x2000u64.to_le_bytes()); // mvert (offset 80)
    mesh.extend(0x3000u64.to_le_bytes()); // mloop
    mesh.extend(0x4000u64.to_le_bytes()); // mpoly
    // Object: id + type + pad + *data + loc/rot/size.
    let mut objeto = id("OBCube");
    objeto.extend(1i16.to_le_bytes());
    objeto.extend(0i32.to_le_bytes());
    objeto.extend(0x1000u64.to_le_bytes()); // data → Mesh (offset 72)
    for v in [0.5f32, 0., 0.] {
        objeto.extend(v.to_le_bytes());
    }
    for v in [0f32; 3] {
        objeto.extend(v.to_le_bytes());
    }
    for v in [1f32; 3] {
        objeto.extend(v.to_le_bytes());
    }

    let mut salida = b"BLENDER-v305".to_vec();
    salida.extend(bloque(b"OB\0\0", &objeto, 0x5000, 1, 1));
    salida.extend(bloque(b"ME\0\0", &mesh, 0x1000, 2, 1));
    salida.extend(bloque(b"DATA", &mvert, 0x2000, 3, 4));
    salida.extend(bloque(b"DATA", &mloop, 0x3000, 4, 12));
    salida.extend(bloque(b"DATA", &mpoly, 0x4000, 5, 4));
    salida.extend(bloque(b"MA\0\0", &[0u8; 16], 0x6000, 0, 1));
    salida.extend(bloque(b"DNA1", &dna, 0x7000, 0, 1));
    salida.extend(bloque(b"ENDB", &[], 0, 0, 0));
    salida
}

#[test]
fn blend_gltf_obj_con_inventario() {
    let datos = blend_sintetico();
    let (objetos, inv) = interop::importar_forma("escena.blend", &datos).unwrap();
    assert_eq!(objetos.len(), 1);
    assert_eq!(objetos[0].nombre, "Cube");
    assert!(inv.transforma.iter().any(|c| c.contains("4 vértices")));
    assert!(inv.transforma.iter().any(|t| t.contains("Z-arriba")));
    assert!(inv.abstiene.iter().any(|a| a.contains("materiales")));
    // Inventario alterado: no importa.
    assert!(interop::op_importar_blend("esc:blend", &datos, 0, 90, &"0".repeat(64)).is_err());
    let op = interop::op_importar_blend("esc:blend", &datos, 0, 90, &inv.digest).unwrap();
    assert!(matches!(op, Edit::SetPrimitive { .. }));
    // No-blend: abstención con ruta.
    assert!(interop::importar_forma("escena.blend", b"no es blend").is_err());
    assert!(interop::importar_forma("proyecto.aep", b"x").is_err());

    // glTF mínimo con un triángulo, por la misma puerta.
    let gltf = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0, "name": "Tri"}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 6}
        ],
        "buffers": [{"byteLength": 42, "uri": "data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAAAAABAAIA"}]
    });
    let (objetos, inv) = interop::importar_forma("tri.gltf", gltf.to_string().as_bytes()).unwrap();
    assert_eq!(objetos.len(), 1);
    let op =
        interop::op_importar_gltf("esc:gltf", &gltf.to_string(), 30., 0, 90, &inv.digest).unwrap();
    assert!(matches!(op, Edit::SetPrimitive { .. }));

    // OBJ por la puerta unificada.
    let obj = "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
    let (objetos, _) = interop::importar_forma("tri.obj", obj.as_bytes()).unwrap();
    assert_eq!(objetos.len(), 1);
}
