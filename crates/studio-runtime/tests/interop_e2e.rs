//! E2E interop sin pérdida silenciosa: OBJ+MTL con inventario
//! firmado → journal → export OBJ/glTF ida y vuelta; JSON AE con
//! mapeo de expresiones; LUT .cube exacta; .aep abstención; .blend por SDNA propio.
use douno_linear_render::scene3d::{
    EnvolturaTextura, Escena, Geometria, Luz, LuzTipo, Material, Objeto, TexturaImagen, Transform,
};
use douno_studio::{
    commands::{self, Action, Request},
    interop, migration, panel, primitivas,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

const OBJ: &str = "\
mtllib escena.mtl
o Cubo
usemtl Rojo
v -0.5 -0.5 -0.5
v 0.5 -0.5 -0.5
v 0.5 0.5 -0.5
v -0.5 0.5 -0.5
v -0.5 -0.5 0.5
v 0.5 -0.5 0.5
v 0.5 0.5 0.5
v -0.5 0.5 0.5
vt 0 0
vt 1 0
vt 1 1
vt 0 1
vn 0 0 -1
vn 0 0 1
vn 0 1 0
vn 0 -1 0
vn 1 0 0
vn -1 0 0
f 1/1/1 2/2/1 3/3/1 4/4/1
f 5/1/2 8/4/2 7/3/2 6/2/2
f 4/1/3 3/2/3 7/3/3 8/4/3
f 1/1/4 5/2/4 6/3/4 2/4/4
f 2/1/5 6/2/5 7/3/5 3/4/5
f 1/1/6 4/4/6 8/3/6 5/2/6
";
const MTL: &str = "\
newmtl Rojo
Kd 0.8 0.1 0.1
Ns 200
d 0.9
Ke 0.01 0 0
map_Kd textura.png
illum 2
";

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
            "studio-interop-e2e-{}-{}",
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
}

#[test]
fn e2e_obj_mtl_inventario_journal_y_roundtrip() {
    let f = Fixture::new();
    let (objetos, inv) = interop::importar_obj_mtl(OBJ, Some(MTL)).unwrap();
    assert_eq!(objetos.len(), 1);
    assert_eq!(objetos[0].geometria.as_ref().unwrap().triangulos(), 12);
    assert!((objetos[0].material.base[0] - 0.8).abs() < 1e-6);
    assert!((objetos[0].material.opacidad - 0.9).abs() < 1e-6);
    // Textura e illum: abstención nombrada, no pérdida silenciosa.
    assert!(inv.abstiene.iter().any(|a| a.contains("map_Kd")), "{inv:?}");
    assert!(inv.transforma.iter().any(|t| t.contains("Ns")), "{inv:?}");
    // Sin aprobar el inventario exacto no entra.
    assert!(interop::op_importar_obj("esc:obj", OBJ, Some(MTL), 0, 90, &"0".repeat(64)).is_err());
    let op = interop::op_importar_obj("esc:obj", OBJ, Some(MTL), 0, 90, &inv.digest).unwrap();
    let preview = primitivas::preview(&f.journal(), &op).unwrap();
    assert!(
        preview["motivos"].to_string().contains("se abstiene"),
        "motivos con inventario: {}",
        preview["motivos"]
    );
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    let antes = commands::status(&f.journal()).unwrap();
    primitivas::commit(&f.journal(), op, &approval).unwrap();
    commands::commit(
        &f.journal(),
        Request {
            expected_revision: 1,
            request_id: "undo".into(),
            change: Action::Undo,
        },
    )
    .unwrap();
    assert_eq!(
        commands::status(&f.journal()).unwrap().document_sha256,
        antes.document_sha256
    );
    commands::commit(
        &f.journal(),
        Request {
            expected_revision: 2,
            request_id: "redo".into(),
            change: Action::Redo,
        },
    )
    .unwrap();

    // Export OBJ+MTL y reimportar: geometría y material vuelven.
    let escena = Escena {
        start: 0,
        end: 90,
        objetos: objetos.clone(),
        ..Default::default()
    };
    let (obj2, mtl2, inv2) = interop::exportar_obj_mtl(&escena).unwrap();
    assert!(!inv2.conserva.is_empty());
    let (vuelta, _) = interop::importar_obj_mtl(&obj2, Some(&mtl2)).unwrap();
    let (
        Geometria::Malla {
            posiciones: p1,
            indices: i1,
            ..
        },
        Geometria::Malla {
            posiciones: p2,
            indices: i2,
            ..
        },
    ) = (
        objetos[0].geometria.as_ref().unwrap(),
        vuelta[0].geometria.as_ref().unwrap(),
    )
    else {
        panic!("mallas")
    };
    assert_eq!(i1.len(), i2.len());
    assert_eq!(p1.len(), p2.len());
    for (a, b) in p1.iter().zip(p2) {
        for k in 0..3 {
            assert!((a[k] - b[k]).abs() < 1e-6, "posición round-trip");
        }
    }
    assert!((vuelta[0].material.base[0] - 0.8).abs() < 1e-5);
    assert!((vuelta[0].material.roughness - objetos[0].material.roughness).abs() < 0.02);
}

#[test]
fn e2e_gltf_ida_y_vuelta_con_animacion() {
    let (mut objetos, _) = interop::importar_obj_mtl(OBJ, Some(MTL)).unwrap();
    objetos[0].material.metalness = 0.85;
    objetos[0].transform.pos = [1.0, 2.0, 3.0];
    objetos[0].transform.rot_deg = [10.0, 30.0, 5.0];
    objetos[0].claves = vec![
        douno_linear_render::scene3d::ClaveObjeto {
            frame: 0,
            pos: [0.0, 0.0, 0.0],
            rot_deg: [0.0, 0.0, 0.0],
            scale: [1.0; 3],
            bezier: [0.0, 0.0, 1.0, 1.0],
            modo: douno_linear_render::scene3d::Interpolacion::Lineal,
        },
        douno_linear_render::scene3d::ClaveObjeto {
            frame: 30,
            pos: [1.0, 0.5, 0.0],
            rot_deg: [0.0, 80.0, 0.0],
            scale: [2.0; 3],
            bezier: [0.0, 0.0, 1.0, 1.0],
            modo: douno_linear_render::scene3d::Interpolacion::Lineal,
        },
    ];
    let escena = Escena {
        start: 0,
        end: 90,
        objetos,
        ..Default::default()
    };
    let (gltf, inv) = interop::exportar_gltf(&escena, 30.0).unwrap();
    assert!(
        inv.conserva.iter().any(|c| c.contains("animación")),
        "{inv:?}"
    );
    let (vuelta, inv2) = interop::importar_gltf(&gltf, 30.0).unwrap();
    assert_eq!(vuelta.len(), 1);
    assert!((vuelta[0].material.metalness - 0.85).abs() < 1e-6);
    assert!(
        (vuelta[0].material.base[0] - 0.8).abs() < 0.01,
        "base sRGB ida/vuelta"
    );
    assert_eq!(vuelta[0].transform.pos, [1.0, 2.0, 3.0]);
    for k in 0..3 {
        assert!(
            (vuelta[0].transform.rot_deg[k] - [10.0, 30.0, 5.0][k]).abs() < 0.01,
            "rotación round-trip: {:?}",
            vuelta[0].transform.rot_deg
        );
    }
    assert_eq!(vuelta[0].claves.len(), 2);
    assert_eq!(vuelta[0].claves[1].frame, 30);
    assert!((vuelta[0].claves[1].pos[0] - 1.0).abs() < 1e-6);
    assert!((vuelta[0].claves[1].rot_deg[1] - 80.0).abs() < 0.01);
    assert!(!inv2.conserva.is_empty());
    // Primitiva sin malla: abstención, no exportación a medias.
    let mut prim = escena.clone();
    prim.objetos[0].geometria = Some(Geometria::Esfera {
        radio: 1.0,
        segmentos: 16,
        anillos: 8,
    });
    assert!(interop::exportar_gltf(&prim, 30.0).is_err());
    assert!(interop::exportar_obj_mtl(&prim).is_err());
}

#[test]
fn e2e_ae_json_expresiones_lut_y_abstenciones() {
    // Abstención declarada con ruta abierta.
    assert!(interop::abstencion_formato("escena.gltf").is_none());
    // .aep/.ffx ya entran por el lector nativo (ver aep_ffx_e2e).
    assert!(interop::abstencion_formato("proyecto.aep").is_none());
    assert!(interop::abstencion_formato("preset.ffx").is_none());
    // .blend ya entra por el parser SDNA propio, no se abstiene entero.
    assert!(interop::abstencion_formato("escena.blend").is_none());

    let json = r#"{
      "version": 1,
      "capas": [
        {"nombre":"Fondo","inicio":0,"fin":90,"color_rgb_milli":[650,630,960],
         "blend":"screen",
         "opacidad_claves":[{"frame":0,"valor_milli":0},{"frame":89,"valor_milli":850}],
         "expresion_opacidad":"wiggle(2, 0.15)"},
        {"nombre":"Rara","inicio":0,"fin":90,"color_rgb_milli":[1000,0,0],
         "opacidad_claves":[{"frame":0,"valor_milli":500}],
         "expresion_opacidad":"thisComp.layer('Fondo').opacity"},
        {"nombre":"Perdida","inicio":0,"fin":90,"color_rgb_milli":[0,1000,0],
         "opacidad_claves":[{"frame":0,"valor_milli":500}],
         "expresion_opacidad":"thisComp.layer(\"Nope\").transform.opacity"}
      ]
    }"#;
    let (ops, inv) = interop::importar_ae_json(json).unwrap();
    // Fondo sólido + expresión mapeada; Rara sólido + enlace
    // pick-whip a Fondo; Perdida sólido sin enlace (origen
    // inexistente, abstención nombrada en el inventario).
    assert_eq!(ops.len(), 5, "{inv:?}");
    assert!(
        inv.transforma
            .iter()
            .any(|t| t.contains("enlace de «Rara»") && t.contains("«Fondo»")),
        "{inv:?}"
    );
    assert!(
        inv.abstiene
            .iter()
            .any(|a| a.contains("«Nope»") && a.contains("no existe")),
        "{inv:?}"
    );
    // El enlace importado resuelve contra los sólidos importados:
    // la opacidad de Rara sigue a la de Fondo cuadro a cuadro.
    let registros: Vec<primitivas::Registro> = ops
        .iter()
        .map(|op| {
            let douno_studio::commands::Edit::SetPrimitive { registro } = op else {
                panic!("op de primitiva")
            };
            registro.clone()
        })
        .collect();
    panel::validar_enlaces(&registros).unwrap();
    let capas = panel::capas_de_registros(&registros, 90).unwrap();
    let fondo = capas.iter().find(|c| c.id == "panel:ae:Fondo:0").unwrap();
    let rara = capas.iter().find(|c| c.id == "panel:ae-enlace:Rara:1").unwrap();
    for frame in [0., 30., 89.] {
        assert!(
            (rara.opacity.at(frame) - fondo.opacity.at(frame)).abs() < 1e-6,
            "cuadro {frame}: rara {} vs fondo {}",
            rara.opacity.at(frame),
            fondo.opacity.at(frame)
        );
    }
    assert!(
        inv.transforma.iter().any(|t| t.contains("wiggle")),
        "{inv:?}"
    );

    // Exportar sólidos al JSON AE y reimportar.
    let registro = primitivas::Registro::nuevo(
        "sol:1".into(),
        "solid".into(),
        None,
        None,
        serde_json::to_value(panel::Solido {
            start: 0,
            end: 90,
            rgb_milli: [650, 630, 960],
            blend: "screen".into(),
            easing: "suave".into(),
            opacity_keys: vec![panel::ClaveMilli {
                frame: 0,
                valor_milli: 850,
            }],
        })
        .unwrap(),
        vec!["sólido".into()],
    )
    .unwrap();
    let (ae, _) = interop::exportar_ae_json(&[registro]).unwrap();
    let (ops2, _) = interop::importar_ae_json(&ae).unwrap();
    assert_eq!(ops2.len(), 1);

    // LUT .cube ida y vuelta exacta.
    let mut cube = String::from("LUT_3D_SIZE 2\n");
    for b in 0..2 {
        for g in 0..2 {
            for r in 0..2 {
                cube.push_str(&format!("{r} {g} {b}\n"));
            }
        }
    }
    let (salida, inv) = interop::lut_cube_ida_y_vuelta(&cube).unwrap();
    assert!(inv.conserva[0].contains("bit a bit"));
    assert!(salida.contains("LUT_3D_SIZE 2"));
}

#[test]
fn e2e_gltf_textura_base_color_ida_y_vuelta_y_png_comprimido() {
    // PNG comprimido de verdad (zlib dinámico + filtros Sub/Up/
    // Paeth/Average, generado fuera): el decoder propio lo infla.
    let png_comprimido: [u8; 96] = [
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 8, 0, 0, 0, 4, 8, 6,
        0, 0, 0, 179, 205, 126, 240, 0, 0, 0, 39, 73, 68, 65, 84, 120, 218, 99, 100, 96, 104, 248,
        47, 199, 192, 192, 128, 11, 51, 49, 216, 0, 73, 60, 152, 5, 204, 192, 3, 152, 25, 42, 28,
        26, 248, 129, 102, 225, 194, 0, 3, 179, 6, 235, 162, 205, 201, 179, 0, 0, 0, 0, 73, 69, 78,
        68, 174, 66, 96, 130,
    ];
    let decodificado = interop::png_decodificar_rgba(&png_comprimido).unwrap();
    assert_eq!((decodificado.ancho, decodificado.alto), (8, 4));
    // Píxel (x=3,y=2) del gradiente: (90, 120, 128, 255).
    assert_eq!(
        &decodificado.rgba[(2 * 8 + 3) * 4..][..4],
        &[90, 120, 128, 255]
    );
    // Encoder propio → decoder: exacto.
    let re_png = interop::png_codificar_rgba(8, 4, &decodificado.rgba).unwrap();
    assert_eq!(
        interop::png_decodificar_rgba(&re_png).unwrap().rgba,
        decodificado.rgba
    );
    assert!(interop::png_decodificar_rgba(&[0xFF, 0xD8, 0xFF]).is_err());

    // Escena con cartel texturizado: envoltura mixta, transform UV,
    // alfa en un texel.
    let mut textura = TexturaImagen::desde_rgba(
        "cartel",
        2,
        2,
        &[
            255, 0, 0, 255, 0, 255, 0, 255, //
            0, 0, 255, 255, 255, 255, 0, 128,
        ],
    )
    .unwrap();
    textura.envoltura_s = EnvolturaTextura::Borde;
    textura.envoltura_t = EnvolturaTextura::Espejo;
    textura.escala_uv = [2., 1.];
    textura.desplazamiento_uv = [0.25, 0.];
    textura.rotacion_uv_deg = 30.;
    // Relieve 2×2 con vectores variados y fuerza distinta de 1:
    // ida y vuelta glTF sin perder píxeles ni fuerza.
    let relieve = TexturaImagen::desde_rgba(
        "relieve-cartel",
        2,
        2,
        &[
            128, 128, 255, 255, 0, 128, 255, 255, //
            255, 0, 128, 255, 64, 192, 220, 255,
        ],
    )
    .unwrap();
    let objeto = Objeto {
        id: "cartel".into(),
        nombre: "Cartel".into(),
        padre: None,
        geometria: Some(Geometria::Malla {
            posiciones: vec![[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
            normales: vec![[0., 0., 1.]; 4],
            uv: vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]],
            indices: vec![[0, 1, 2], [0, 2, 3]],
        }),
        material: Material {
            base: [1.; 3],
            textura: Some(textura.clone()),
            textura_normal: Some(relieve.clone()),
            fuerza_normal: 1.5,
            ..Default::default()
        },
        transform: Transform::default(),
        claves: vec![],
        visible: true,
        proyecta_sombra: true,
        recibe_sombra: true,
    };
    let ambiente = Luz {
        id: "amb".into(),
        tipo: LuzTipo::Ambiente {
            color: [1.; 3],
            intensidad: 1.,
        },
        claves_intensidad: vec![],
        claves: vec![],
    };
    let escena = Escena {
        start: 0,
        end: 90,
        luces: vec![ambiente.clone()],
        objetos: vec![objeto],
        ..Default::default()
    };
    let (gltf, inv) = interop::exportar_gltf(&escena, 30.).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&gltf).unwrap();
    assert_eq!(doc["images"][0]["mimeType"], "image/png");
    assert_eq!(doc["samplers"][0]["wrapS"], 33071);
    assert_eq!(doc["samplers"][0]["wrapT"], 33648);
    assert_eq!(doc["materials"][0]["alphaMode"], "BLEND");
    assert!(doc["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"]
        ["KHR_texture_transform"]
        .is_object());
    assert_eq!(doc["extensionsUsed"][0], "KHR_texture_transform");
    assert!(
        inv.conserva
            .iter()
            .any(|c| c.contains("textura de «cartel»")),
        "{inv:?}"
    );
    // Relieve exportado como normalTexture con su fuerza.
    assert_eq!(doc["materials"][0]["normalTexture"]["scale"], 1.5);
    assert!(
        inv.conserva
            .iter()
            .any(|c| c.contains("relieve de «cartel»") && c.contains("fuerza 1.5")),
        "{inv:?}"
    );

    let (objetos, inv) = interop::importar_gltf(&gltf, 30.).unwrap();
    assert_eq!(objetos.len(), 1);
    let vuelta = objetos[0].material.textura.clone().unwrap();
    assert_eq!(vuelta.nombre, "cartel");
    assert_eq!(
        vuelta.rgba().unwrap(),
        textura.rgba().unwrap(),
        "píxeles exactos"
    );
    assert_eq!(vuelta.envoltura_s, EnvolturaTextura::Borde);
    assert_eq!(vuelta.envoltura_t, EnvolturaTextura::Espejo);
    assert_eq!(vuelta.escala_uv, [2., 1.]);
    assert_eq!(vuelta.desplazamiento_uv, [0.25, 0.]);
    assert!((vuelta.rotacion_uv_deg - 30.).abs() < 1e-9);
    assert!(
        inv.conserva.iter().any(|c| c.contains("textura de")),
        "{inv:?}"
    );
    let relieve_vuelta = objetos[0].material.textura_normal.clone().unwrap();
    assert_eq!(relieve_vuelta.nombre, "relieve-cartel");
    assert_eq!(
        relieve_vuelta.rgba().unwrap(),
        relieve.rgba().unwrap(),
        "píxeles de relieve exactos"
    );
    assert_eq!(objetos[0].material.fuerza_normal, 1.5);
    assert!(
        inv.conserva
            .iter()
            .any(|c| c.contains("relieve de") && c.contains("fuerza 1.5 exacta")),
        "{inv:?}"
    );

    // Render antes/después de la ida y vuelta: mismos píxeles.
    let escena_vuelta = Escena {
        start: 0,
        end: 90,
        luces: vec![ambiente],
        objetos,
        ..Default::default()
    };
    let (a, _, _) = escena.render(0, 64, 64, &|| false).unwrap();
    let (b, _, _) = escena_vuelta.render(0, 64, 64, &|| false).unwrap();
    let max_dif = a
        .iter()
        .zip(&b)
        .map(|(x, y)| {
            (0..3)
                .map(|c| (x.rgb[c] - y.rgb[c]).abs())
                .fold((x.a - y.a).abs(), f32::max)
        })
        .fold(0f32, f32::max);
    println!("glTF textura ida/vuelta: dif. máx. de píxel {max_dif}");
    assert!(max_dif < 1e-4, "{max_dif}");

    // Abstenciones nombradas: URI externa, ranura no soportada y
    // fuerza de relieve fuera de cotas.
    let mut doc_ext = doc.clone();
    doc_ext["images"][0] = serde_json::json!({"name": "fuera", "uri": "texturas/cartel.png"});
    let (objetos, inv) =
        interop::importar_gltf(&serde_json::to_string(&doc_ext).unwrap(), 30.).unwrap();
    assert!(objetos[0].material.textura.is_none());
    assert!(
        inv.abstiene.iter().any(|a| a.contains("URI externa")),
        "{inv:?}"
    );
    let mut doc_ranura = doc.clone();
    doc_ranura["materials"][0]["pbrMetallicRoughness"]["metallicRoughnessTexture"] =
        serde_json::json!({"index": 0});
    let (_, inv) =
        interop::importar_gltf(&serde_json::to_string(&doc_ranura).unwrap(), 30.).unwrap();
    assert!(
        inv.abstiene
            .iter()
            .any(|a| a.contains("metallicRoughnessTexture")),
        "{inv:?}"
    );
    let mut doc_fuerza = doc.clone();
    doc_fuerza["materials"][0]["normalTexture"]["scale"] = serde_json::json!(99.0);
    let (objetos, inv) =
        interop::importar_gltf(&serde_json::to_string(&doc_fuerza).unwrap(), 30.).unwrap();
    assert!(objetos[0].material.textura_normal.is_none());
    assert!(
        inv.abstiene
            .iter()
            .any(|a| a.contains("fuerza (scale) 99")),
        "{inv:?}"
    );
    // JPEG embebido: abstención nombrada, no decodificado a medias.
    let mut doc_jpeg = doc;
    doc_jpeg["images"][0] = serde_json::json!({
        "name": "foto",
        "mimeType": "image/jpeg",
        "uri": "data:image/jpeg;base64,/9j/4AAQ"
    });
    let (objetos, inv) =
        interop::importar_gltf(&serde_json::to_string(&doc_jpeg).unwrap(), 30.).unwrap();
    assert!(objetos[0].material.textura.is_none());
    assert!(inv.abstiene.iter().any(|a| a.contains("JPEG")), "{inv:?}");
}

#[test]
fn e2e_obj_mtl_texturas_entregadas_ida_y_vuelta() {
    // F4: map_Kd con opciones MTL y ruta, norm y map_Bump
    // entregados en PNG; map_Ks sin ranura se abstiene nombrado.
    let png = interop::png_codificar_rgba(
        2,
        2,
        &[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 0, 128],
    )
    .unwrap();
    let mtl = "\
newmtl Rojo
Kd 0.8 0.1 0.1
map_Kd -s 2 2 1 texturas/textura.png
norm relieve.png
map_Ks especular.png
";
    let mut entregadas = std::collections::BTreeMap::new();
    entregadas.insert("textura.png".to_string(), png.clone());
    entregadas.insert("relieve.png".to_string(), png.clone());
    let (objetos, inv) =
        interop::importar_obj_mtl_con_texturas(OBJ, Some(mtl), &entregadas).unwrap();
    let textura = objetos[0].material.textura.clone().unwrap();
    assert_eq!((textura.ancho, textura.alto), (2, 2));
    assert!(objetos[0].material.textura_normal.is_some());
    assert!(
        inv.conserva.iter().any(|c| c.contains("map_Kd")),
        "{inv:?}"
    );
    assert!(
        inv.transforma.iter().any(|t| t.contains("-s 2 2 1")),
        "{inv:?}"
    );
    assert!(
        inv.abstiene.iter().any(|a| a.contains("map_Ks")),
        "{inv:?}"
    );
    // Op journalada con texturas: digest exacto o no entra.
    assert!(interop::op_importar_obj_con_texturas(
        "esc:obj",
        OBJ,
        Some(mtl),
        &entregadas,
        0,
        90,
        &"0".repeat(64)
    )
    .is_err());
    interop::op_importar_obj_con_texturas("esc:obj", OBJ, Some(mtl), &entregadas, 0, 90, &inv.digest)
        .unwrap();
    // Exportar entregando PNG y reimportar: píxeles exactos.
    let escena = Escena {
        start: 0,
        end: 90,
        objetos,
        ..Default::default()
    };
    let (obj2, mtl2, archivos, inv2) = interop::exportar_obj_mtl_con_texturas(&escena).unwrap();
    assert_eq!(archivos.len(), 2, "{inv2:?}");
    assert!(mtl2.contains("map_Kd"), "{mtl2}");
    assert!(mtl2.contains("norm"), "{mtl2}");
    let mapa: std::collections::BTreeMap<String, Vec<u8>> = archivos.into_iter().collect();
    let (vuelta, _) = interop::importar_obj_mtl_con_texturas(&obj2, Some(&mtl2), &mapa).unwrap();
    assert_eq!(
        vuelta[0].material.textura.as_ref().unwrap().rgba().unwrap(),
        textura.rgba().unwrap()
    );
    assert!(vuelta[0].material.textura_normal.is_some());
    // Altura map_Bump → relieve Sobel declarado.
    let mtl_bump = "newmtl Rojo\nKd 1 1 1\nmap_Bump -bm 2 altura.png\n";
    let mut ent2 = std::collections::BTreeMap::new();
    ent2.insert("altura.png".to_string(), png);
    let (objetos, inv) = interop::importar_obj_mtl_con_texturas(OBJ, Some(mtl_bump), &ent2).unwrap();
    assert!(objetos[0].material.textura_normal.is_some());
    assert!(
        inv.transforma.iter().any(|t| t.contains("Sobel")),
        "{inv:?}"
    );
}

#[test]
fn e2e_gltf_ancho_multiprimitiva_tipos_matriz_y_jpeg() {
    // F5: dos primitivas, strip sin índices, TEXCOORD_0 u16
    // normalizado, posición/normal entrelazadas (byteStride),
    // sparse, nodo con matriz y textura JPEG embebida.
    fn b64(datos: &[u8]) -> String {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for c in datos.chunks(3) {
            let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
            out.push(T[(b[0] >> 2) as usize] as char);
            out.push(T[(((b[0] & 3) << 4) | (b[1] >> 4)) as usize] as char);
            out.push(if c.len() > 1 {
                T[(((b[1] & 15) << 2) | (b[2] >> 6)) as usize] as char
            } else {
                '='
            });
            out.push(if c.len() > 2 {
                T[(b[2] & 63) as usize] as char
            } else {
                '='
            });
        }
        out
    }
    let mut buffer: Vec<u8> = Vec::new();
    let mut vistas = Vec::new();
    let mut vista = |buffer: &mut Vec<u8>, datos: &[u8], stride: Option<usize>| {
        while !buffer.len().is_multiple_of(4) {
            buffer.push(0);
        }
        let offset = buffer.len();
        buffer.extend_from_slice(datos);
        let mut v = serde_json::json!({"buffer":0,"byteOffset":offset,"byteLength":datos.len()});
        if let Some(s) = stride {
            v["byteStride"] = serde_json::json!(s);
        }
        vistas.push(v);
        vistas.len() - 1
    };
    // Primitiva 0: quad strip 4 vértices pos+normal entrelazados.
    let mut entrelazado = Vec::new();
    for (x, y) in [(-1f32, -1f32), (1., -1.), (-1., 1.), (1., 1.)] {
        for v in [x, y, 0., 0., 0., 1.] {
            entrelazado.extend_from_slice(&v.to_le_bytes());
        }
    }
    let v_pos = vista(&mut buffer, &entrelazado, Some(24));
    let mut uv_bytes = Vec::new();
    for (u, v) in [(0u16, 0u16), (65535, 0), (0, 65535), (65535, 65535)] {
        uv_bytes.extend_from_slice(&u.to_le_bytes());
        uv_bytes.extend_from_slice(&v.to_le_bytes());
    }
    let v_uv = vista(&mut buffer, &uv_bytes, None);
    // Primitiva 1: triángulo sin NORMAL, índices u8, sparse en pos.
    let mut pos2 = Vec::new();
    for p in [[0f32, 0., 0.], [1., 0., 0.], [0., 1., 0.]] {
        for v in p {
            pos2.extend_from_slice(&v.to_le_bytes());
        }
    }
    let v_pos2 = vista(&mut buffer, &pos2, None);
    let v_idx = vista(&mut buffer, &[0u8, 1, 2], None);
    let v_sparse_idx = vista(&mut buffer, &[2u8], None);
    let mut sparse_val = Vec::new();
    for v in [0f32, 2., 0.] {
        sparse_val.extend_from_slice(&v.to_le_bytes());
    }
    let v_sparse_val = vista(&mut buffer, &sparse_val, None);
    let jpeg: [u8; 225] = [
        255, 216, 255, 224, 0, 16, 74, 70, 73, 70, 0, 1, 2, 0, 0, 1, 0, 1, 0, 0, 255, 254, 0,
        16, 76, 97, 118, 99, 54, 51, 46, 50, 52, 46, 49, 48, 48, 0, 255, 219, 0, 67, 0, 8, 4, 4,
        4, 4, 4, 5, 5, 5, 5, 5, 5, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 7, 7, 7, 8, 8, 8, 7,
        7, 7, 6, 6, 7, 7, 8, 8, 8, 8, 9, 9, 9, 8, 8, 8, 8, 9, 9, 10, 10, 10, 12, 12, 11, 11, 14,
        14, 14, 17, 17, 20, 255, 196, 0, 76, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        0, 6, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 6, 7, 16, 1, 0, 0, 0, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 17, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        255, 192, 0, 17, 8, 0, 4, 0, 4, 3, 1, 34, 0, 2, 17, 0, 3, 17, 0, 255, 218, 0, 12, 3, 1,
        0, 2, 17, 3, 17, 0, 63, 0, 139, 0, 77, 127, 127, 255, 217,
    ];
    let v_jpeg = vista(&mut buffer, &jpeg, None);
    let doc = serde_json::json!({
        "asset": {"version": "2.0"},
        "buffers": [{"uri": format!("data:application/octet-stream;base64,{}", b64(&buffer)), "byteLength": buffer.len()}],
        "bufferViews": vistas,
        "accessors": [
            {"bufferView": v_pos, "componentType": 5126, "count": 4, "type": "VEC3"},
            {"bufferView": v_pos, "byteOffset": 12, "componentType": 5126, "count": 4, "type": "VEC3"},
            {"bufferView": v_uv, "componentType": 5123, "normalized": true, "count": 4, "type": "VEC2"},
            {"bufferView": v_pos2, "componentType": 5126, "count": 3, "type": "VEC3",
             "sparse": {"count": 1,
                        "indices": {"bufferView": v_sparse_idx, "componentType": 5121},
                        "values": {"bufferView": v_sparse_val}}},
            {"bufferView": v_idx, "componentType": 5121, "count": 3, "type": "SCALAR"}
        ],
        "images": [{"name": "rojo", "mimeType": "image/jpeg", "bufferView": v_jpeg}],
        "textures": [{"source": 0}],
        "materials": [
            {"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}},
            {"pbrMetallicRoughness": {"baseColorFactor": [0.0, 1.0, 0.0, 1.0]}}
        ],
        "meshes": [{"primitives": [
            {"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2}, "mode": 5, "material": 0},
            {"attributes": {"POSITION": 3}, "indices": 4, "material": 1}
        ]}],
        "nodes": [{"name": "Cartel", "mesh": 0,
                   "matrix": [2,0,0,0, 0,2,0,0, 0,0,2,0, 1,2,3,1]}]
    });
    let (objetos, inv) = interop::importar_gltf(&doc.to_string(), 30.0).unwrap();
    assert_eq!(objetos.len(), 2, "{inv:?}");
    assert_eq!(objetos[0].transform.pos, [1.0, 2.0, 3.0]);
    assert_eq!(objetos[0].transform.scale, [2.0, 2.0, 2.0]);
    assert_eq!(objetos[1].padre.as_deref(), Some(objetos[0].id.as_str()));
    let Geometria::Malla { indices, uv, .. } = objetos[0].geometria.as_ref().unwrap() else {
        panic!("malla")
    };
    assert_eq!(indices.len(), 2, "strip → 2 triángulos");
    assert_eq!(uv[3], [1.0, 1.0], "u16 normalizado");
    let textura = objetos[0].material.textura.as_ref().unwrap();
    assert_eq!((textura.ancho, textura.alto), (4, 4), "JPEG embebido");
    let Geometria::Malla {
        posiciones,
        normales,
        ..
    } = objetos[1].geometria.as_ref().unwrap()
    else {
        panic!("malla")
    };
    assert_eq!(posiciones[2], [0.0, 2.0, 0.0], "sparse override");
    assert!((normales[0][2] - 1.0).abs() < 1e-9, "normal calculada");
    assert!(
        inv.transforma.iter().any(|t| t.contains("matriz")),
        "{inv:?}"
    );
}

#[test]
fn e2e_ae_mapeo_exacto_ampliado() {
    // F6: solo equivalencias exactas; el resto abstiene nombrado.
    for (ae, esperado) in [
        ("time", "t"),
        ("Math.sin(time * Math.PI)", "sin(t * pi)"),
        (
            "linear(time, 0, 2, 0.2, 0.8)",
            "lerp(0.2, 0.8, clamp((t - (0)) / ((2) - (0)), 0, 1))",
        ),
        (
            "ease(time, 0, 1, 0, 1)",
            "lerp(0, 1, smoothstep(0, 1, t))",
        ),
        ("degreesToRadians(180)", "((180 * pi) / 180)"),
        ("timeToFrames()", "frame"),
        ("framesToTime(frame)", "(frame / 30)"),
        ("0.5 + wiggle(2, 0.15)", "0.5 + 0.5 + wiggle(2, 0.15, 7)"),
        ("clamp(time, 0, 1)", "clamp(t, 0, 1)"),
    ] {
        assert_eq!(
            interop::mapear_expresion_ae(ae).unwrap(),
            esperado,
            "{ae}"
        );
    }
    for ae in [
        "value + 0.1",
        "random(0, 1)",
        "loopOut('cycle')",
        "ease(time, 1, 0, 0, 1)",
        "wiggle(2, 0.1, 3)",
        "thisLayer.transform.opacity",
        "posterizeTime(12)",
    ] {
        assert!(interop::mapear_expresion_ae(ae).is_err(), "{ae}");
    }
}
