//! E2E lector .aep/.ffx: RIFX sintético construido aquí (sin
//! archivos de terceros) → modelo tipado → inventario firmado →
//! journal con undo/redo → capas motion que componen de verdad.
use douno_studio::{
    aep,
    commands::{self, Action, Request},
    interop, migration, panel, primitivas,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

// ------------------------------------------------------- constructor RIFX
fn chunk(tag: &str, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(tag.as_bytes());
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
    out
}
fn lista(tipo: &str, hijos: &[Vec<u8>]) -> Vec<u8> {
    let mut body = tipo.as_bytes().to_vec();
    for h in hijos {
        body.extend_from_slice(h);
    }
    chunk("LIST", &body)
}
fn utf8(s: &str) -> Vec<u8> {
    chunk("Utf8", s.as_bytes())
}
fn tdmn(nombre: &str) -> Vec<u8> {
    let mut body = vec![0u8; 40];
    body[..nombre.len()].copy_from_slice(nombre.as_bytes());
    chunk("tdmn", &body)
}
fn tdsn(nombre: &str) -> Vec<u8> {
    chunk("tdsn", &utf8(nombre))
}
fn tdsb(flags: u32) -> Vec<u8> {
    chunk("tdsb", &flags.to_be_bytes())
}
fn tdb4(dims: u16, banderas: u16, base_tiempo: u32, sin_valor: bool) -> Vec<u8> {
    let mut body = vec![0u8; 124];
    body[0..2].copy_from_slice(&0xDB99u16.to_be_bytes());
    body[2..4].copy_from_slice(&dims.to_be_bytes());
    body[4..6].copy_from_slice(&banderas.to_be_bytes());
    body[0x0C..0x10].copy_from_slice(&base_tiempo.to_be_bytes());
    if sin_valor {
        body[0x38..0x3A].copy_from_slice(&1u16.to_be_bytes());
    }
    chunk("tdb4", &body)
}
const BASE: u32 = 24576; // 24 fps × 1024
fn flujo_estatico(nombre: &str, valores: &[f64]) -> Vec<u8> {
    let dims = valores.len() as u16;
    let unica = dims > 1;
    let mut cdat = Vec::new();
    for v in valores {
        cdat.extend_from_slice(&v.to_be_bytes());
    }
    let relleno = if unica { dims as usize * 2 } else { 4 };
    for _ in 0..relleno {
        cdat.extend_from_slice(&0f64.to_be_bytes());
    }
    lista(
        "tdbs",
        &[
            tdsb(1),
            tdsn("-_0_/-"),
            tdb4(dims, if unica { 0x0F } else { 0x01 }, BASE, false),
            chunk("cdat", &cdat),
        ],
    )
    .into_iter()
    .collect::<Vec<_>>()
    .tap_nombre(nombre)
}
trait TapNombre {
    fn tap_nombre(self, _nombre: &str) -> Vec<u8>;
}
impl TapNombre for Vec<u8> {
    fn tap_nombre(self, _nombre: &str) -> Vec<u8> {
        self
    }
}
fn flujo_claves(nombre: &str, claves: &[(f64, f64)], expresion: Option<&str>) -> Vec<u8> {
    // 1D sin ease única: items de 48 bytes.
    let mut lhd3 = vec![0u8; 52];
    lhd3[0..4].copy_from_slice(&0x00D00BEEu32.to_be_bytes());
    lhd3[8..12].copy_from_slice(&(claves.len() as u32).to_be_bytes());
    lhd3[12..16].copy_from_slice(&1u32.to_be_bytes());
    lhd3[16..20].copy_from_slice(&48u32.to_be_bytes());
    lhd3[20..24].copy_from_slice(&4u32.to_be_bytes());
    lhd3[24..28].copy_from_slice(&1u32.to_be_bytes());
    lhd3[28..32].copy_from_slice(&4u32.to_be_bytes());
    let mut ldat = Vec::new();
    for (t, v) in claves {
        ldat.extend_from_slice(&((*t * BASE as f64) as i32).to_be_bytes());
        ldat.push(2); // bezier entrada
        ldat.push(2); // bezier salida
        ldat.extend_from_slice(&0u16.to_be_bytes());
        for valor in [*v, 0.0, 1.0 / 3.0, 0.0, 1.0 / 3.0] {
            ldat.extend_from_slice(&valor.to_be_bytes());
        }
    }
    let mut hijos = vec![
        tdsb(1),
        tdsn("-_0_/-"),
        tdb4(1, 0x00, BASE, false),
        lista("list", &[chunk("lhd3", &lhd3), chunk("ldat", &ldat)]),
    ];
    if let Some(expr) = expresion {
        hijos.push(utf8(expr));
    }
    let _ = nombre;
    lista("tdbs", &hijos)
}
fn grupo(nombre: &str, hijos: Vec<(String, Vec<u8>)>) -> Vec<u8> {
    let mut partes = vec![tdsb(1), tdsn(nombre)];
    for (match_name, cuerpo) in hijos {
        partes.push(tdmn(&match_name));
        partes.push(cuerpo);
    }
    partes.push(tdmn("ADBE Group End"));
    lista("tdgp", &partes)
}
fn transformada(pos: [f64; 2], opacidad_claves: &[(f64, f64)]) -> Vec<u8> {
    transformada_ancla(pos, [960.0, 540.0], opacidad_claves)
}
fn transformada_ancla(pos: [f64; 2], ancla: [f64; 2], opacidad_claves: &[(f64, f64)]) -> Vec<u8> {
    grupo(
        "-_0_/-",
        vec![
            ("ADBE Anchor Point".into(), flujo_estatico("Anchor", &ancla)),
            ("ADBE Position".into(), flujo_estatico("Position", &pos)),
            ("ADBE Scale".into(), flujo_estatico("Scale", &[1.0, 1.0])),
            ("ADBE Rotate Z".into(), flujo_estatico("Rotation", &[0.0])),
            (
                "ADBE Opacity".into(),
                flujo_claves("Opacity", opacidad_claves, None),
            ),
        ],
    )
}
fn efecto(match_name: &str, display: &str) -> Vec<u8> {
    let mut pard = vec![0u8; 148];
    pard[0x0C..0x10].copy_from_slice(&10u32.to_be_bytes()); // float slider
    pard[0x10..0x10 + 6].copy_from_slice(b"Amount");
    pard[0x78..0x7C].copy_from_slice(&5f32.to_be_bytes());
    let definiciones = lista(
        "parT",
        &[
            chunk("parn", &1u32.to_be_bytes()),
            tdmn(&format!("{match_name}-0001")),
            chunk("pard", &pard),
        ],
    );
    let valores = grupo(
        "-_0_/-",
        vec![(
            format!("{match_name}-0001"),
            flujo_estatico("Amount", &[12.5]),
        )],
    );
    lista(
        "sspc",
        &[
            chunk("fnam", &utf8(display)),
            definiciones,
            valores,
            chunk("pgui", &[0u8; 16]),
        ],
    )
}
fn ldta(id: u32, tipo: u8, fuente: u32, blend: u8) -> Vec<u8> {
    let mut body = vec![0u8; 164];
    body[0..4].copy_from_slice(&id.to_be_bytes());
    body[4..6].copy_from_slice(&2u16.to_be_bytes());
    // stretch 1/1, inicio 0/600, entrada 0, salida 4 s
    body[8..12].copy_from_slice(&1i32.to_be_bytes());
    body[0x10..0x14].copy_from_slice(&600u32.to_be_bytes());
    body[0x18..0x1C].copy_from_slice(&BASE.to_be_bytes());
    body[0x1C..0x20].copy_from_slice(&(4 * BASE as i32).to_be_bytes());
    body[0x20..0x24].copy_from_slice(&BASE.to_be_bytes());
    body[0x27] = 0x07;
    body[0x28..0x2C].copy_from_slice(&fuente.to_be_bytes());
    body[0x63] = blend;
    body[0x6C..0x70].copy_from_slice(&1u32.to_be_bytes());
    body[0x83] = tipo;
    chunk("ldta", &body)
}
fn capa(id: u32, nombre: &str, tipo: u8, fuente: u32, blend: u8, raiz: Vec<u8>) -> Vec<u8> {
    lista("Layr", &[ldta(id, tipo, fuente, blend), utf8(nombre), raiz])
}
fn idta(tipo: u16, id: u32) -> Vec<u8> {
    let mut body = vec![0u8; 84];
    body[0..2].copy_from_slice(&tipo.to_be_bytes());
    body[0x10..0x14].copy_from_slice(&id.to_be_bytes());
    body[0x17] = 0x20;
    chunk("idta", &body)
}
fn item_solido() -> Vec<u8> {
    let mut sspc = vec![0u8; 222];
    sspc[0x16..0x1A].copy_from_slice(b"Soli");
    sspc[0x1E..0x22].copy_from_slice(&1920u32.to_be_bytes());
    sspc[0x22..0x26].copy_from_slice(&1080u32.to_be_bytes());
    let mut opti = vec![0u8; 282];
    opti[0..4].copy_from_slice(b"Soli");
    opti[0x0E..0x12].copy_from_slice(&0.2f32.to_be_bytes());
    opti[0x12..0x16].copy_from_slice(&0.4f32.to_be_bytes());
    opti[0x16..0x1A].copy_from_slice(&0.9f32.to_be_bytes());
    opti[0x1A..0x1A + 5].copy_from_slice(b"Fondo");
    let pin = lista(
        "Pin ",
        &[
            chunk("sspc", &sspc),
            utf8(""),
            chunk("opti", &opti),
            chunk("pgui", &[0u8; 16]),
            utf8(""),
        ],
    );
    lista("Item", &[idta(7, 10), utf8(""), pin])
}
fn item_texto_cos() -> Vec<u8> {
    // Capa de texto con documento COS mínimo pero fiel en forma.
    let cos = " /98 << /0 13 >> /0 << /1 << /0 [ << /0 << /99 /CoolTypeFont /0 << /0 (MyriadPro-Regular) /2 0 >> >> >> ] >> >> /1 << /1 [ << /0 << /0 (\u{feff}\u{0048}\u{006f}\u{006c}\u{0061}\u{000d}) /6 << /0 [ << /0 << /0 << /0 () /5 0 /6 << /0 0 /1 48.0 /8 25.0 /53 << /99 /SimplePaint /0 << /0 1 /1 [ 1.0 1.0 0.0 0.0 ] >> >> >> >> >> /1 5 >> ] >> >> >> ] >>";
    // La cadena COS lleva bytes UTF-16BE crudos tras el BOM.
    let mut cuerpo = Vec::new();
    let marcador = "(\u{feff}";
    let (antes, despues) = cos.split_once(marcador).unwrap();
    cuerpo.extend_from_slice(antes.as_bytes());
    cuerpo.push(b'(');
    cuerpo.extend_from_slice(&[0xFE, 0xFF]);
    for unidad in "Hola\r".encode_utf16() {
        cuerpo.extend_from_slice(&unidad.to_be_bytes());
    }
    let resto =
        despues.trim_start_matches(['\u{0048}', '\u{006f}', '\u{006c}', '\u{0061}', '\u{000d}']);
    cuerpo.extend_from_slice(resto.as_bytes());
    let mut btdk_body = b"btdk".to_vec();
    btdk_body.extend_from_slice(&cuerpo);
    let btds = lista(
        "btds",
        &[
            lista(
                "tdbs",
                &[
                    tdsb(1),
                    tdsn("-_0_/-"),
                    tdb4(1, 0x01, BASE, true),
                    chunk("cdat", &[0u8; 4]),
                ],
            ),
            chunk("LIST", &btdk_body),
        ],
    );
    let raiz = grupo(
        "",
        vec![
            (
                "ADBE Text Properties".into(),
                grupo("-_0_/-", vec![("ADBE Text Document".into(), btds)]),
            ),
            (
                "ADBE Transform Group".into(),
                transformada([960.0, 540.0], &[(0.0, 1.0)]),
            ),
        ],
    );
    capa(21, "Titulo", 3, 0, 2, raiz)
}
fn aep_sintetico() -> Vec<u8> {
    // Capa sólido con efecto propio + efecto de terceros + expresión.
    let opacidad_expr = flujo_claves("Opacity", &[(0.0, 0.0), (2.0, 1.0)], Some("wiggle(2, 10)"));
    let raiz_solido = grupo(
        "",
        vec![
            (
                "ADBE Effect Parade".into(),
                grupo(
                    "-_0_/-",
                    vec![
                        (
                            "ADBE Gaussian Blur 2".into(),
                            efecto("ADBE Gaussian Blur 2", "Gaussian Blur"),
                        ),
                        (
                            "S_BlurMoCurves".into(),
                            efecto("S_BlurMoCurves", "S_BlurMoCurves"),
                        ),
                    ],
                ),
            ),
            (
                "ADBE Transform Group".into(),
                grupo(
                    "-_0_/-",
                    vec![
                        (
                            "ADBE Anchor Point".into(),
                            flujo_estatico("Anchor", &[960.0, 540.0]),
                        ),
                        (
                            "ADBE Position".into(),
                            flujo_estatico("Position", &[960.0, 540.0]),
                        ),
                        ("ADBE Scale".into(), flujo_estatico("Scale", &[1.0, 1.0])),
                        ("ADBE Opacity".into(), opacidad_expr),
                    ],
                ),
            ),
        ],
    );
    // Capa forma: rectángulo con relleno.
    let forma_raiz = grupo(
        "",
        vec![
            (
                "ADBE Root Vectors Group".into(),
                grupo(
                    "-_0_/-",
                    vec![(
                        "ADBE Vector Group".into(),
                        grupo(
                            "Group 1",
                            vec![(
                                "ADBE Vectors Group".into(),
                                grupo(
                                    "-_0_/-",
                                    vec![
                                        (
                                            "ADBE Vector Shape - Rect".into(),
                                            grupo(
                                                "Rectangle Path 1",
                                                vec![
                                                    (
                                                        "ADBE Vector Rect Size".into(),
                                                        flujo_estatico("Size", &[400.0, 200.0]),
                                                    ),
                                                    (
                                                        "ADBE Vector Rect Position".into(),
                                                        flujo_estatico("Position", &[0.0, 0.0]),
                                                    ),
                                                ],
                                            ),
                                        ),
                                        (
                                            "ADBE Vector Graphic - Fill".into(),
                                            grupo(
                                                "Fill 1",
                                                vec![(
                                                    "ADBE Vector Fill Color".into(),
                                                    flujo_estatico(
                                                        "Color",
                                                        &[255.0, 255.0, 0.0, 0.0],
                                                    ),
                                                )],
                                            ),
                                        ),
                                    ],
                                ),
                            )],
                        ),
                    )],
                ),
            ),
            (
                "ADBE Transform Group".into(),
                transformada_ancla([960.0, 300.0], [0.0, 0.0], &[(0.0, 1.0)]),
            ),
        ],
    );
    // Cámara con opciones.
    let camara_raiz = grupo(
        "",
        vec![
            (
                "ADBE Camera Options Group".into(),
                grupo(
                    "-_0_/-",
                    vec![
                        ("ADBE Camera Zoom".into(), flujo_estatico("Zoom", &[1500.0])),
                        (
                            "ADBE Camera Focus Distance".into(),
                            flujo_estatico("Focus", &[1200.0]),
                        ),
                        (
                            "ADBE Camera Aperture".into(),
                            flujo_estatico("Aperture", &[25.0]),
                        ),
                    ],
                ),
            ),
            (
                "ADBE Transform Group".into(),
                transformada([960.0, 540.0], &[(0.0, 1.0)]),
            ),
        ],
    );
    let mut cdta = vec![0u8; 204];
    cdta[0x08..0x0C].copy_from_slice(&BASE.to_be_bytes());
    cdta[0x2C..0x30].copy_from_slice(&(4 * BASE).to_be_bytes());
    cdta[0x30..0x34].copy_from_slice(&BASE.to_be_bytes());
    cdta[0x8C..0x8E].copy_from_slice(&1920u16.to_be_bytes());
    cdta[0x8E..0x90].copy_from_slice(&1080u16.to_be_bytes());
    cdta[0x90..0x94].copy_from_slice(&1u32.to_be_bytes());
    cdta[0x94..0x98].copy_from_slice(&1u32.to_be_bytes());
    cdta[0x9C..0xA0].copy_from_slice(&(24u32 << 16).to_be_bytes());
    let mut prin = vec![0u8; 104];
    prin[4..4 + 11].copy_from_slice(b"ADBE Escher");
    let comp = lista(
        "Item",
        &[
            idta(4, 1),
            utf8("Principal"),
            chunk("cdta", &cdta),
            chunk("cdrp", &[0]),
            lista("PRin", &[chunk("prin", &prin), chunk("prda", &[0u8; 12])]),
            // Orden AE: la primera capa es la de arriba.
            capa(22, "Forma", 4, 0, 2, forma_raiz),
            item_texto_cos(),
            capa(23, "Camara 1", 2, 0, 0, camara_raiz),
            capa(20, "Fondo", 0, 10, 2, raiz_solido),
        ],
    );
    let mut head = vec![0u8; 20];
    head[0..2].copy_from_slice(&97u16.to_be_bytes());
    head[2..4].copy_from_slice(&7u16.to_be_bytes());
    let fold = lista("Fold", &[chunk("fdta", &[0u8; 14]), item_solido(), comp]);
    let mut cuerpo = b"Egg!".to_vec();
    cuerpo.extend_from_slice(&chunk("head", &head));
    cuerpo.extend_from_slice(&fold);
    let mut out = b"RIFX".to_vec();
    out.extend_from_slice(&(cuerpo.len() as u32).to_be_bytes());
    out.extend_from_slice(&cuerpo);
    out.extend_from_slice(b"<?xpacket begin=\"\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>");
    out
}

fn ffx_sintetico() -> Vec<u8> {
    // FaFX: head 16 + LIST:besc(beso, rutas tdsp, cargas).
    let ruta = |partes: &[&str], nombre: &str| -> Vec<Vec<u8>> {
        let mut hijos = vec![
            chunk("tdot", &(-1i32).to_be_bytes()),
            chunk("tdpl", &0u32.to_be_bytes()),
        ];
        for parte in partes {
            hijos.push(lista(
                "tdsi",
                &[chunk("tdix", &0u32.to_be_bytes()), tdmn(parte)],
            ));
        }
        let mut nombre_body = nombre.as_bytes().to_vec();
        nombre_body.push(0);
        vec![lista("tdsp", &hijos), chunk("tdsn", &nombre_body)]
    };
    let mut beso = vec![0u8; 56];
    beso[0x0C..0x10].copy_from_slice(&30720u32.to_be_bytes());
    let mut besc_hijos = vec![chunk("beso", &beso)];
    besc_hijos.extend(ruta(&["ADBE Transform Group", "ADBE Opacity"], "Opacity"));
    besc_hijos.extend(ruta(&["ADBE End of path sentinel"], ""));
    besc_hijos.push(flujo_claves(
        "Opacity",
        &[(0.0, 0.0), (1.0, 1.0)],
        Some("time * 50"),
    ));
    let besc = lista("besc", &besc_hijos);
    let mut cuerpo = b"FaFX".to_vec();
    cuerpo.extend_from_slice(&chunk("head", &[0u8; 16]));
    cuerpo.extend_from_slice(&besc);
    let mut out = b"RIFX".to_vec();
    out.extend_from_slice(&(cuerpo.len() as u32).to_be_bytes());
    out.extend_from_slice(&cuerpo);
    out
}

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
            "studio-aep-e2e-{}-{}",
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
fn e2e_aep_modelo_inventario_journal_undo_y_composicion() {
    let datos = aep_sintetico();
    let (proyecto, inv) = aep::analizar_aep(&datos).unwrap();
    assert_eq!(proyecto.version_archivo, [97, 7]);
    assert!(proyecto.paquete_xmp);
    assert_eq!(aep::qc_proyecto(&proyecto), Vec::<String>::new());
    // Inventario: conserva comp/capas/texto/cámara; abstiene
    // expresión, efecto de terceros y composición de texto/cámara.
    assert!(
        inv.conserva.iter().any(|c| c.contains("Principal")),
        "{inv:?}"
    );
    assert!(inv.conserva.iter().any(|c| c.contains("Hola")), "{inv:?}");
    assert!(inv.abstiene.iter().any(|a| a.contains("wiggle")), "{inv:?}");
    assert!(
        inv.abstiene.iter().any(|a| a.contains("terceros")),
        "{inv:?}"
    );
    assert!(inv.transforma.iter().any(|t| t.contains("fps")), "{inv:?}");
    // Modelo: efectos con definiciones, texto, forma y cámara.
    let comp = proyecto
        .items
        .iter()
        .find_map(|i| match i {
            aep::ItemAe::Composicion(c) => Some(c),
            _ => None,
        })
        .unwrap();
    assert_eq!((comp.ancho, comp.alto), (1920, 1080));
    assert_eq!(comp.capas.len(), 4);
    let fondo = &comp.capas[3];
    assert_eq!(fondo.efectos.len(), 2);
    assert_eq!(fondo.efectos[1].origen, "tercero");
    assert_eq!(fondo.efectos[0].definiciones[0].defecto, vec![5.0]);
    let forma = &comp.capas[0];
    assert_eq!(forma.formas.len(), 1);
    assert_eq!(forma.formas[0].tamano, Some([400.0, 200.0]));
    let texto = comp.capas[1].texto.as_ref().unwrap();
    assert_eq!(texto.documentos[0].texto, "Hola");
    assert_eq!(
        texto.documentos[0].fuente.as_deref(),
        Some("MyriadPro-Regular")
    );
    assert_eq!(texto.documentos[0].tamano, Some(48.0));
    let camara = comp.capas[2].camara.as_ref().unwrap();
    assert_eq!(camara.zoom, Some(1500.0));
    // Sin aprobar el inventario exacto no entra.
    assert!(aep::op_importar_aep("ae", &datos, &"0".repeat(64), 0).is_err());
    let ops = aep::op_importar_aep("ae", &datos, &inv.digest, 0).unwrap();
    assert_eq!(ops.len(), 1);
    // Journal: preview con motivos, commit, undo exacto, redo.
    let f = Fixture::new();
    let antes = commands::status(&f.journal()).unwrap();
    let preview = primitivas::preview(&f.journal(), &ops[0]).unwrap();
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    primitivas::commit(&f.journal(), ops[0].clone(), &approval).unwrap();
    commands::commit(
        &f.journal(),
        Request {
            expected_revision: 1,
            request_id: "undo-aep".into(),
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
            request_id: "redo-aep".into(),
            change: Action::Redo,
        },
    )
    .unwrap();
    // Composición real: las capas del registro pintan píxeles.
    let registros: Vec<primitivas::Registro> = ops
        .iter()
        .map(|op| {
            let commands::Edit::SetPrimitive { registro } = op else {
                panic!("op de primitiva")
            };
            registro.clone()
        })
        .collect();
    let capas = panel::capas_de_registros(&registros, 120).unwrap();
    assert_eq!(capas.len(), 2, "sólido + forma componibles");
    let escena = douno_motion_graphics::Scene {
        layers: capas,
        ..Default::default()
    };
    escena.validate().unwrap();
    // Frame 90 (3 s): opacidad del fondo ya en 1; centro azulado.
    let preparada = escena.prepare(90);
    let pixel = preparada.pixel(32, 32, 64, 64, [0.0, 0.0, 0.0, 1.0]);
    assert!(pixel[2] > pixel[0], "fondo azul del sólido: {pixel:?}");
    // La forma roja (arriba) pinta en su zona.
    let pixel_forma = preparada.pixel(32, 18, 64, 64, [0.0, 0.0, 0.0, 1.0]);
    assert!(
        pixel_forma[0] > 0.5,
        "forma roja compuesta: {pixel_forma:?}"
    );
}

#[test]
fn e2e_ffx_preset_inventario_y_op() {
    let datos = ffx_sintetico();
    let (preset, inv) = aep::analizar_ffx(&datos).unwrap();
    assert_eq!(preset.entradas.len(), 1);
    assert_eq!(preset.base_tiempo, 30720);
    assert_eq!(
        preset.entradas[0].ruta,
        vec!["ADBE Transform Group", "ADBE Opacity"]
    );
    assert!(
        inv.abstiene.iter().any(|a| a.contains("expresión")),
        "{inv:?}"
    );
    assert!(aep::op_importar_ffx("preset", &datos, &"0".repeat(64), 0).is_err());
    let op = aep::op_importar_ffx("preset", &datos, &inv.digest, 0).unwrap();
    let f = Fixture::new();
    let preview = primitivas::preview(&f.journal(), &op).unwrap();
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    let registros = match &op {
        commands::Edit::SetPrimitive { registro } => vec![registro.clone()],
        _ => panic!("op de primitiva"),
    };
    primitivas::commit(&f.journal(), op, &approval).unwrap();
    let capas = panel::capas_de_registros(&registros, 90).unwrap();
    assert_eq!(capas.len(), 1);
    assert!(capas[0].opacity.at(0.0) < 0.01);
    assert!(capas[0].opacity.at(29.0) > 0.9);
}

#[test]
fn e2e_rifx_rechazos_nombrados() {
    assert!(aep::leer_aep(b"no es rifx").is_err());
    assert!(aep::leer_ffx(&aep_sintetico()).is_err());
    assert!(aep::leer_aep(&ffx_sintetico()).is_err());
    // .aep/.ffx/.blend ya no son abstención de formato: entran con inventario.
    assert!(interop::abstencion_formato("proyecto.aep").is_none());
    assert!(interop::abstencion_formato("preset.ffx").is_none());
    assert!(interop::abstencion_formato("escena.blend").is_none());
}
