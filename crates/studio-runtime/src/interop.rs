//! Interop sin pérdida silenciosa (bloque final 2026-12-28).
//!
//! Blender por formatos abiertos (OBJ+MTL con inventario, glTF 2.0
//! ida/vuelta en el subconjunto declarado) y After Effects por
//! formatos abiertos (JSON de keyframes/expresiones con mapeo
//! documentado, LUT `.cube`, plantilla firmada de la pila). Todo
//! importar/exportar produce primero un inventario
//! conserva/transforma/abstiene firmado por digest: la persona
//! aprueba el inventario exacto o no se toca el journal. `.aep` y
//! `.ffx` se leen con el lector nativo RIFX (ver `aep`); `.blend`
//! entra por el parser SDNA propio (`blend`), con Geometry Nodes,
//! modificadores, shaders y física como abstención nombrada.

use super::{Result, commands, err, key, panel, panel3d, primitivas};
use douno_linear_render::scene3d::{
    self, EnvolturaTextura, Escena, Geometria, Material, Objeto, TexturaImagen, Transform,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

mod blend;
pub use blend::importar_blend;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Inventario {
    pub conserva: Vec<String>,
    pub transforma: Vec<String>,
    pub abstiene: Vec<String>,
    pub digest: String,
}

impl Inventario {
    pub fn firmar_publico(self) -> Result<Self> {
        self.firmar()
    }
    pub(crate) fn firmar(mut self) -> Result<Self> {
        self.digest = key(&(
            "edit-interop-inventario-v1",
            &self.conserva,
            &self.transforma,
            &self.abstiene,
        ))?;
        Ok(self)
    }
    pub fn motivos(&self, cabecera: &str) -> Vec<String> {
        let mut m = vec![format!(
            "{cabecera}: conserva {}, transforma {}, se abstiene {} (inventario {})",
            self.conserva.len(),
            self.transforma.len(),
            self.abstiene.len(),
            &self.digest[..12.min(self.digest.len())]
        )];
        for t in &self.transforma {
            m.push(format!("transforma: {t}"));
        }
        for a in &self.abstiene {
            m.push(format!("se abstiene: {a}"));
        }
        m.truncate(32);
        m
    }
}

/// Formatos sin ruta de forma abierta: abstención declarada en
/// la superficie, con la alternativa, antes de intentar nada.
/// `.aep`/`.ffx`/`.blend`/OBJ/glTF sí tienen ruta (lector nativo
/// e inventario) y devuelven `None`. AAF/FCPXML son de línea de
/// tiempo, no de forma: su ruta acotada con inventario vive en
/// `timeline_interchange`, y aquí se nombran en vez de caer en un
/// «extensión no reconocida» genérico (paquete D 2026-12-30).
pub fn abstencion_formato(nombre: &str) -> Option<String> {
    let n = nombre.to_lowercase();
    let motivo = if n.ends_with(".aaf") {
        "AAF es línea de tiempo de Avid, no forma 3D: semántica acotada          verificable en timeline_interchange::semantica_aaf          (CompositionMob/slots/clips/tiempos con inventario), sin          certificación Avid afirmada"
    } else if n.ends_with(".fcpxml") {
        "FCPXML es línea de tiempo de Final Cut, no forma 3D: lector/escritor          acotado con inventario en timeline_interchange (leer_fcpxml/export_fcpxml)"
    } else if n.ends_with(".prproj") {
        "proyecto de Premiere (.prproj) sin ruta abierta medida: exporta FCP7 XML,          FCPXML, OTIO o EDL desde Premiere y entra por intercambio con inventario"
    } else if n.ends_with(".drp") {
        "proyecto de DaVinci Resolve (.drp) sin ruta abierta medida: exporta          FCPXML, OTIO o EDL desde Resolve y entra por intercambio con inventario"
    } else if n.ends_with(".veg") {
        "proyecto de VEGAS (.veg) sin ruta abierta medida: exporta EDL u OTIO          y entra por intercambio con inventario"
    } else {
        return None;
    };
    Some(format!("abstención de formato «{nombre}»: {motivo}"))
}

/// Alcance real declarado por formato de intercambio, para la
/// superficie: qué conserva, qué transforma y de qué se abstiene
/// cada ruta, sin prometer equivalencia con el programa dueño.
pub fn alcance_interop() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        (
            ".aep",
            "lector RIFX nativo: composiciones, capas, propiedades, keyframes, efectos, máscaras, texto, cámara y marcadores inventariados",
            "expresiones clasificadas contra el motor propio y las no recreables abstienen nombradas; render no idéntico al dueño",
        ),
        (
            ".ffx",
            "lector RIFX nativo de preset con inventario de parámetros",
            "efectos sin equivalente en EdiT abstienen nombrados, sin aplicar en silencio",
        ),
        (
            ".blend",
            "parser SDNA propio: objetos, mallas y materiales inventariados",
            "Geometry Nodes, modificadores, shaders y física abstienen nombrados; evaluación completa es Blender/GPL",
        ),
        (
            ".fcpxml",
            "lector/escritor acotado con roundtrip probado: vídeo/audio conectado, huecos, lanes, roles y tiempos racionales, con inventario firmado",
            "títulos, transiciones y efectos fuera del alcance acotado: abstención nombrada, importación en Final Cut no certificada",
        ),
        (
            ".aaf",
            "semántica acotada: CompositionMob, TimelineMobSlots, Sequence, SourceClip/Filler con tiempos racionales exactos e inventario",
            "efectos/transiciones/esencia/diccionario abstienen nombrados; certificación Avid no afirmada",
        ),
        (
            "OBJ+MTL / glTF",
            "ida y vuelta en el subconjunto declarado con inventario",
            "lo fuera del subconjunto abstiene nombrado en el inventario",
        ),
    ]
}

// ------------------------------------------------------------ OBJ+MTL
#[derive(Default, Clone)]
struct MaterialMtl {
    kd: Option<[f32; 3]>,
    ns: Option<f32>,
    opacidad: Option<f32>,
    ke: Option<[f32; 3]>,
    /// (clave, archivo citado, opciones MTL declaradas).
    textura_difusa: Option<(String, String, Vec<String>)>,
    textura_normal: Option<(String, String, Vec<String>)>,
    textura_altura: Option<(String, String, Vec<String>)>,
    texturas_sin_ranura: Vec<String>,
    otros: Vec<String>,
}

/// Nombre de archivo de una clave map_*: consume las opciones
/// MTL conocidas (con su aridad) y el resto es el archivo, que
/// puede llevar espacios. Opción desconocida: se declara y el
/// archivo es el último token.
fn archivo_mapa(p: &[&str]) -> (String, Vec<String>) {
    let aridad = |op: &str| -> Option<usize> {
        match op {
            "-s" | "-o" | "-t" => Some(3),
            "-mm" => Some(2),
            "-bm" | "-texres" | "-clamp" | "-blendu" | "-blendv" | "-imfchan" | "-type"
            | "-cc" | "-value" => Some(1),
            _ => None,
        }
    };
    let mut opciones = Vec::new();
    let mut i = 1;
    while i < p.len() && p[i].starts_with('-') {
        match aridad(p[i]) {
            Some(n) if i + n < p.len() => {
                opciones.push(p[i..=i + n].join(" "));
                i += n + 1;
            }
            _ => {
                opciones.push(format!("{} (opción no reconocida)", p[i]));
                return (p[p.len() - 1].to_string(), opciones);
            }
        }
    }
    (p[i..].join(" "), opciones)
}

fn parsear_mtl(texto: &str) -> Result<BTreeMap<String, MaterialMtl>> {
    if texto.len() > 1024 * 1024 {
        return Err(err("MTL: presupuesto 1 MiB"));
    }
    let mut materiales: BTreeMap<String, MaterialMtl> = BTreeMap::new();
    let mut actual: Option<String> = None;
    let nums = |p: &[&str], n: usize, linea: usize| -> Result<Vec<f32>> {
        if p.len() < n + 1 {
            return Err(err(format!("MTL línea {}: faltan valores", linea + 1)));
        }
        p[1..=n]
            .iter()
            .map(|s| {
                s.parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| err(format!("MTL línea {}: número inválido {s}", linea + 1)))
            })
            .collect()
    };
    for (linea, cruda) in texto.lines().enumerate() {
        let l = cruda.split('#').next().unwrap_or("").trim();
        if l.is_empty() {
            continue;
        }
        let p: Vec<&str> = l.split_whitespace().collect();
        match p[0] {
            "newmtl" => {
                let nombre = p.get(1).copied().unwrap_or("sin_nombre").to_string();
                materiales.entry(nombre.clone()).or_default();
                actual = Some(nombre);
            }
            clave => {
                let Some(nombre) = &actual else {
                    return Err(err(format!(
                        "MTL línea {}: {clave} antes de newmtl",
                        linea + 1
                    )));
                };
                let m = materiales.get_mut(nombre).unwrap();
                match clave {
                    "Kd" => {
                        let v = nums(&p, 3, linea)?;
                        m.kd = Some([v[0], v[1], v[2]]);
                    }
                    "Ke" => {
                        let v = nums(&p, 3, linea)?;
                        m.ke = Some([v[0], v[1], v[2]]);
                    }
                    "Ns" => m.ns = Some(nums(&p, 1, linea)?[0]),
                    "d" => m.opacidad = Some(nums(&p, 1, linea)?[0]),
                    "Tr" => m.opacidad = Some(1.0 - nums(&p, 1, linea)?[0]),
                    "map_Kd" => {
                        let (archivo, opciones) = archivo_mapa(&p);
                        m.textura_difusa = Some((clave.into(), archivo, opciones));
                    }
                    "norm" => {
                        let (archivo, opciones) = archivo_mapa(&p);
                        m.textura_normal = Some((clave.into(), archivo, opciones));
                    }
                    "map_Bump" | "bump" => {
                        let (archivo, opciones) = archivo_mapa(&p);
                        m.textura_altura = Some((clave.into(), archivo, opciones));
                    }
                    "map_Ks" | "map_Ka" | "map_Ke" | "map_d" | "map_Ns" | "disp" | "decal"
                    | "refl" => {
                        let (archivo, _) = archivo_mapa(&p);
                        m.texturas_sin_ranura.push(format!("{clave} {archivo}"));
                    }
                    otro => m.otros.push(otro.to_string()),
                }
            }
        }
    }
    Ok(materiales)
}

/// Importa OBJ (grupos `o`/`g`, `usemtl`) + MTL opcional como
/// objetos de escena con inventario. La geometría de cada grupo pasa
/// por el lector OBJ existente (índices negativos, abanico, normales
/// suaves); el material se mapea declarado.
pub fn importar_obj_mtl(obj: &str, mtl: Option<&str>) -> Result<(Vec<Objeto>, Inventario)> {
    importar_obj_mtl_con_texturas(obj, mtl, &BTreeMap::new())
}

/// Decodifica una textura entregada (PNG propio o JPEG propio)
/// a TexturaImagen; otro formato se abstiene nombrado.
fn textura_entregada(
    nombre: &str,
    datos: &[u8],
    inv: &mut Inventario,
    contexto: &str,
) -> Option<TexturaImagen> {
    if datos.starts_with(&[0xFF, 0xD8]) {
        match douno_media_io::jpeg::jpeg_decodificar_rgb(datos) {
            Ok(j) => {
                let mut rgba = Vec::with_capacity(j.rgb.len() / 3 * 4);
                for px in j.rgb.chunks_exact(3) {
                    rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
                for nota in &j.notas {
                    inv.transforma.push(format!("{contexto}: JPEG {nota}"));
                }
                match TexturaImagen::desde_rgba(nombre, j.ancho, j.alto, &rgba) {
                    Ok(t) => Some(t),
                    Err(e) => {
                        inv.abstiene.push(format!("{contexto} no entra: {e}"));
                        None
                    }
                }
            }
            Err(e) => {
                inv.abstiene.push(format!("{contexto} no entra: {e}"));
                None
            }
        }
    } else {
        match textura_desde_png(nombre, datos) {
            Ok((t, notas)) => {
                for nota in notas {
                    inv.transforma.push(format!("{contexto}: {nota}"));
                }
                Some(t)
            }
            Err(e) => {
                inv.abstiene.push(format!(
                    "{contexto} no entra ({e}); entrégala en PNG o JPEG"
                ));
                None
            }
        }
    }
}

/// Mapa de altura → normal tangente por Sobel determinista
/// (transformación declarada; la fuerza -bm escala el gradiente).
fn altura_a_normal(t: &TexturaImagen, fuerza: f32) -> Result<TexturaImagen> {
    let rgba = t.rgba()?;
    let (w, h) = (t.ancho as usize, t.alto as usize);
    let lum = |x: usize, y: usize| -> f32 {
        let i = (y.min(h - 1) * w + x.min(w - 1)) * 4;
        (0.2126 * f32::from(rgba[i]) + 0.7152 * f32::from(rgba[i + 1])
            + 0.0722 * f32::from(rgba[i + 2]))
            / 255.0
    };
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let dx = (lum(x + 1, y) - lum(x.saturating_sub(1), y)) * fuerza;
            let dy = (lum(x, y + 1) - lum(x, y.saturating_sub(1))) * fuerza;
            let n = [-dx, dy, 1.0f32];
            let len = (n[0] * n[0] + n[1] * n[1] + 1.0).sqrt();
            for c in n {
                out.push(((c / len * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8);
            }
            out.push(255);
        }
    }
    TexturaImagen::desde_rgba(&t.nombre, t.ancho, t.alto, &out)
}

/// Como `importar_obj_mtl`, entregando además las imágenes
/// citadas en el MTL (nombre citado o basename → bytes PNG/JPEG):
/// map_Kd entra como textura de color, norm como relieve y
/// map_Bump/bump como relieve derivado por Sobel declarado.
/// Opciones MTL (-s/-o/-bm…) se declaran en el inventario; las
/// que el material no representa no se aplican en silencio.
pub fn importar_obj_mtl_con_texturas(
    obj: &str,
    mtl: Option<&str>,
    texturas: &BTreeMap<String, Vec<u8>>,
) -> Result<(Vec<Objeto>, Inventario)> {
    if obj.len() > 4 * 1024 * 1024 {
        return Err(err("OBJ: presupuesto 4 MiB"));
    }
    let materiales = match mtl {
        Some(t) => parsear_mtl(t)?,
        None => BTreeMap::new(),
    };
    let mut inv = Inventario::default();
    // Separar cabecera (v/vt/vn) y caras por (objeto, material).
    let mut cabecera = String::new();
    let mut grupos: Vec<(String, Option<String>, Vec<String>)> = Vec::new();
    let mut objeto_actual = "objeto".to_string();
    let mut material_actual: Option<String> = None;
    let mut mtllib: Vec<String> = Vec::new();
    for cruda in obj.lines() {
        let l = cruda.trim();
        let mut partes = l.split_whitespace();
        match partes.next() {
            Some("v" | "vt" | "vn") => {
                cabecera.push_str(l);
                cabecera.push('\n');
            }
            Some("o" | "g") => {
                objeto_actual = partes.next().unwrap_or("objeto").to_string();
            }
            Some("usemtl") => {
                material_actual = partes.next().map(str::to_string);
            }
            Some("mtllib") => {
                if let Some(n) = partes.next() {
                    mtllib.push(n.to_string());
                }
            }
            Some("f") => {
                let clave = (objeto_actual.clone(), material_actual.clone());
                match grupos
                    .iter_mut()
                    .find(|(o, m, _)| (o, m) == (&clave.0, &clave.1))
                {
                    Some((_, _, caras)) => caras.push(l.to_string()),
                    None => grupos.push((clave.0, clave.1, vec![l.to_string()])),
                }
            }
            _ => {}
        }
    }
    if grupos.is_empty() {
        return Err(err("OBJ sin caras: nada que importar"));
    }
    if !mtllib.is_empty() && mtl.is_none() {
        inv.abstiene.push(format!(
            "mtllib {} citado pero no entregado: los materiales entran por defecto, declarado",
            mtllib.join(", ")
        ));
    }
    let mut objetos = Vec::new();
    for (i, (nombre, material_nombre, caras)) in grupos.iter().enumerate() {
        let sub = format!("{cabecera}{}\n", caras.join("\n"));
        let geometria = scene3d::importar_obj(&sub)?;
        inv.conserva.push(format!(
            "objeto «{nombre}»: {} triángulos con posiciones/normales/UV exactos",
            geometria.triangulos()
        ));
        let mut material = Material::default();
        match material_nombre {
            None => inv
                .transforma
                .push(format!("objeto «{nombre}» sin material: gris por defecto")),
            Some(mn) => match materiales.get(mn) {
                None => inv.abstiene.push(format!(
                    "material «{mn}» de «{nombre}» no está en el MTL entregado: entra por defecto, declarado"
                )),
                Some(m) => {
                    if let Some(kd) = m.kd {
                        material.base = kd.map(|v| v.clamp(0.0, 1.0));
                        inv.conserva
                            .push(format!("material «{mn}»: color difuso Kd exacto"));
                    }
                    if let Some(ns) = m.ns {
                        // Aproximación declarada Phong→PBR.
                        material.roughness = (2.0 / (ns.max(0.0) + 2.0)).sqrt().clamp(0.02, 1.0);
                        inv.transforma.push(format!(
                            "material «{mn}»: brillo Ns {ns:.0} → rugosidad {:.3} (aproximación declarada)",
                            material.roughness
                        ));
                    }
                    if let Some(d) = m.opacidad {
                        material.opacidad = d.clamp(0.0, 1.0);
                        inv.conserva
                            .push(format!("material «{mn}»: opacidad {d:.3} exacta"));
                    }
                    if let Some(ke) = m.ke {
                        material.emisivo = ke;
                        inv.conserva
                            .push(format!("material «{mn}»: emisivo Ke exacto"));
                    }
                    let buscar = |archivo: &str| -> Option<&Vec<u8>> {
                        texturas.get(archivo).or_else(|| {
                            let base = archivo.rsplit(['/', '\\']).next().unwrap_or(archivo);
                            texturas.get(base)
                        })
                    };
                    let mut ranura = |clave: &str,
                                      archivo: &str,
                                      opciones: &[String],
                                      inv: &mut Inventario|
                     -> Option<TexturaImagen> {
                        for op in opciones {
                            inv.transforma.push(format!(
                                "material «{mn}»: opción MTL {op} de {clave} no se aplica (sin equivalente en el material), declarado"
                            ));
                        }
                        match buscar(archivo) {
                            None => {
                                inv.abstiene.push(format!(
                                    "material «{mn}»: textura {clave} {archivo} citada en el MTL pero la imagen no se entregó con el OBJ; entrégala en PNG/JPEG y se muestrea en el material; el color difuso sí entra"
                                ));
                                None
                            }
                            Some(datos) => textura_entregada(
                                archivo,
                                datos,
                                inv,
                                &format!("material «{mn}»: textura {clave} {archivo}"),
                            ),
                        }
                    };
                    if let Some((clave, archivo, opciones)) = &m.textura_difusa {
                        if let Some(t) = ranura(clave, archivo, opciones, &mut inv) {
                            inv.conserva.push(format!(
                                "material «{mn}»: textura map_Kd «{archivo}» {}×{} entregada y muestreada",
                                t.ancho, t.alto
                            ));
                            material.textura = Some(t);
                        }
                    }
                    if let Some((clave, archivo, opciones)) = &m.textura_normal {
                        if let Some(t) = ranura(clave, archivo, opciones, &mut inv) {
                            inv.conserva.push(format!(
                                "material «{mn}»: relieve norm «{archivo}» {}×{} entregado",
                                t.ancho, t.alto
                            ));
                            material.textura_normal = Some(t);
                        }
                    }
                    if let Some((clave, archivo, opciones)) = &m.textura_altura {
                        let fuerza = opciones
                            .iter()
                            .find_map(|o| o.strip_prefix("-bm "))
                            .and_then(|v| v.parse::<f32>().ok())
                            .unwrap_or(1.0);
                        if material.textura_normal.is_some() {
                            inv.abstiene.push(format!(
                                "material «{mn}»: {clave} {archivo} no entra porque ya hay relieve norm, declarado"
                            ));
                        } else if let Some(t) = ranura(clave, archivo, opciones, &mut inv) {
                            match altura_a_normal(&t, fuerza) {
                                Ok(n) => {
                                    inv.transforma.push(format!(
                                        "material «{mn}»: altura {clave} «{archivo}» → relieve por Sobel determinista (fuerza {fuerza}), declarado"
                                    ));
                                    material.textura_normal = Some(n);
                                }
                                Err(e) => inv.abstiene.push(format!(
                                    "material «{mn}»: altura {clave} {archivo} no entra: {e}"
                                )),
                            }
                        }
                    }
                    for t in &m.texturas_sin_ranura {
                        inv.abstiene.push(format!(
                            "material «{mn}»: textura {t} sin ranura en el material (especular/alfa/emisivo), declarado"
                        ));
                    }
                    if !m.otros.is_empty() {
                        inv.abstiene.push(format!(
                            "material «{mn}»: claves MTL sin equivalente ({}) no entran, declarado",
                            m.otros.join(", ")
                        ));
                    }
                }
            },
        }
        objetos.push(Objeto {
            id: format!("obj:{}:{}", nombre, i),
            nombre: nombre.clone(),
            padre: None,
            geometria: Some(geometria),
            material,
            transform: Transform::default(),
            claves: vec![],
            visible: true,
            proyecta_sombra: true,
            recibe_sombra: true,
        });
    }
    Ok((objetos, inv.firmar()?))
}

/// Operación del editor: importar OBJ+MTL como pieza 3D journalada,
/// solo con el inventario firmado aprobado.
pub fn op_importar_obj(
    id: &str,
    obj: &str,
    mtl: Option<&str>,
    start: u64,
    end: u64,
    inventario_digest: &str,
) -> Result<commands::Edit> {
    op_importar_obj_con_texturas(id, obj, mtl, &BTreeMap::new(), start, end, inventario_digest)
}

/// Como `op_importar_obj`, con las imágenes del MTL entregadas.
#[allow(clippy::too_many_arguments)]
pub fn op_importar_obj_con_texturas(
    id: &str,
    obj: &str,
    mtl: Option<&str>,
    texturas: &BTreeMap<String, Vec<u8>>,
    start: u64,
    end: u64,
    inventario_digest: &str,
) -> Result<commands::Edit> {
    let (objetos, inv) = importar_obj_mtl_con_texturas(obj, mtl, texturas)?;
    if inv.digest != inventario_digest {
        return Err(err(
            "Interop: el inventario cambió desde la revisión; aprueba qué se conserva, transforma y abstiene antes de importar",
        ));
    }
    let pieza = panel3d::PiezaEscena3d {
        start,
        end,
        escena: Escena {
            start: 0,
            end: end - start,
            objetos,
            ..Default::default()
        },
        expresiones: vec![],
    };
    panel3d::validar_pieza(&pieza)?;
    let payload = serde_json::to_value(&pieza)?;
    let mut motivos = inv.motivos("importar de Blender (OBJ+MTL)");
    motivos.extend(panel3d::motivos_de(&payload));
    motivos.truncate(32);
    Ok(commands::Edit::SetPrimitive {
        registro: primitivas::Registro::nuevo(
            id.into(),
            "scene3d".into(),
            None,
            None,
            payload,
            motivos,
        )?,
    })
}


// ------------------------------------------------- importar forma (P5)
/// Operación del editor: importar glTF como pieza 3D journalada,
/// solo con el inventario firmado aprobado (como OBJ).
pub fn op_importar_gltf(
    id: &str,
    texto: &str,
    fps: f64,
    start: u64,
    end: u64,
    inventario_digest: &str,
) -> Result<commands::Edit> {
    let (objetos, inv) = importar_gltf(texto, fps)?;
    op_importar_objetos(id, objetos, &inv, "importar glTF", start, end, inventario_digest)
}

/// Operación del editor: importar `.blend` (lector SDNA propio,
/// ver `blend`) como pieza 3D journalada con inventario aprobado.
pub fn op_importar_blend(
    id: &str,
    datos: &[u8],
    start: u64,
    end: u64,
    inventario_digest: &str,
) -> Result<commands::Edit> {
    let (escena, inv) = blend::importar_blend(datos, 30.)?;
    let objetos = escena.objetos;
    op_importar_objetos(id, objetos, &inv, "importar de Blender (.blend)", start, end, inventario_digest)
}

fn op_importar_objetos(
    id: &str,
    objetos: Vec<Objeto>,
    inv: &Inventario,
    cabecera: &str,
    start: u64,
    end: u64,
    inventario_digest: &str,
) -> Result<commands::Edit> {
    if inv.digest != inventario_digest {
        return Err(err(
            "Interop: el inventario cambió desde la revisión; aprueba qué se conserva, transforma y abstiene antes de importar",
        ));
    }
    if start >= end {
        return Err(err("Interop: intervalo de importación vacío"));
    }
    let pieza = panel3d::PiezaEscena3d {
        start,
        end,
        escena: Escena {
            start: 0,
            end: end - start,
            objetos,
            ..Default::default()
        },
        expresiones: vec![],
    };
    panel3d::validar_pieza(&pieza)?;
    let payload = serde_json::to_value(&pieza)?;
    let mut motivos = inv.motivos(cabecera);
    motivos.extend(panel3d::motivos_de(&payload));
    motivos.truncate(32);
    Ok(commands::Edit::SetPrimitive {
        registro: primitivas::Registro::nuevo(
            id.into(),
            "scene3d".into(),
            None,
            None,
            payload,
            motivos,
        )?,
    })
}

/// Importación unificada de forma por extensión (OBJ/glTF/.blend):
/// devuelve objetos e inventario firmado para revisión previa.
/// Formato propietario sin ruta: abstención declarada.
pub fn importar_forma(nombre: &str, datos: &[u8]) -> Result<(Vec<Objeto>, Inventario)> {
    if let Some(motivo) = abstencion_formato(nombre) {
        return Err(err(motivo));
    }
    let n = nombre.to_lowercase();
    if n.ends_with(".blend") {
        blend::importar_blend(datos, 30.).map(|(escena, inv)| (escena.objetos, inv))
    } else if n.ends_with(".gltf") {
        let texto = std::str::from_utf8(datos)
            .map_err(|_| err("glTF: el archivo no es texto UTF-8"))?;
        importar_gltf(texto, 30.)
    } else if n.ends_with(".obj") {
        let texto = std::str::from_utf8(datos)
            .map_err(|_| err("OBJ: el archivo no es texto UTF-8"))?;
        importar_obj_mtl(texto, None)
    } else {
        Err(err(format!(
            "forma «{nombre}»: extensión no reconocida; entra OBJ, glTF o .blend con inventario"
        )))
    }
}

fn rotar(rot_deg: [f64; 3], p: [f64; 3]) -> [f64; 3] {
    // R = Rz·Ry·Rx, la convención documentada de la escena.
    let (x, y, z) = (
        rot_deg[0].to_radians(),
        rot_deg[1].to_radians(),
        rot_deg[2].to_radians(),
    );
    let p = [
        p[0],
        x.cos() * p[1] - x.sin() * p[2],
        x.sin() * p[1] + x.cos() * p[2],
    ];
    let p = [
        y.cos() * p[0] + y.sin() * p[2],
        p[1],
        -y.sin() * p[0] + y.cos() * p[2],
    ];
    [
        z.cos() * p[0] - z.sin() * p[1],
        z.sin() * p[0] + z.cos() * p[1],
        p[2],
    ]
}

fn mundo(escena: &Escena, o: &Objeto, p: [f64; 3], profundidad: usize) -> Result<[f64; 3]> {
    if profundidad > 32 {
        return Err(err("Interop: jerarquía 3D demasiado profunda o cíclica"));
    }
    let t = &o.transform;
    let escalado = [p[0] * t.scale[0], p[1] * t.scale[1], p[2] * t.scale[2]];
    let rotado = rotar(t.rot_deg, escalado);
    let local = [
        rotado[0] + t.pos[0],
        rotado[1] + t.pos[1],
        rotado[2] + t.pos[2],
    ];
    match &o.padre {
        None => Ok(local),
        Some(padre) => {
            let padre = escena
                .objetos
                .iter()
                .find(|x| &x.id == padre)
                .ok_or_else(|| err(format!("Interop: padre desconocido {padre}")))?;
            mundo(escena, padre, local, profundidad + 1)
        }
    }
}

/// Exporta la escena a OBJ+MTL horneando la transformada de mundo
/// (declarado). Primitivas sin malla: abstención nombrándolas, sin
/// exportación parcial silenciosa.
pub fn exportar_obj_mtl(escena: &Escena) -> Result<(String, String, Inventario)> {
    let (obj, mtl, _archivos, inv) = exportar_obj_mtl_impl(escena, false)?;
    Ok((obj, mtl, inv))
}

/// Como `exportar_obj_mtl`, entregando además los PNG de las
/// texturas (map_Kd y norm citados en el MTL): ida y vuelta con
/// `importar_obj_mtl_con_texturas` sin perder píxeles.
pub fn exportar_obj_mtl_con_texturas(
    escena: &Escena,
) -> Result<(String, String, Vec<(String, Vec<u8>)>, Inventario)> {
    exportar_obj_mtl_impl(escena, true)
}

fn exportar_obj_mtl_impl(
    escena: &Escena,
    entregar_texturas: bool,
) -> Result<(String, String, Vec<(String, Vec<u8>)>, Inventario)> {
    let mut inv = Inventario::default();
    let primitivas: Vec<&str> = escena
        .objetos
        .iter()
        .filter(|o| matches!(&o.geometria, Some(g) if !matches!(g, Geometria::Malla { .. })))
        .map(|o| o.id.as_str())
        .collect();
    if !primitivas.is_empty() {
        return Err(err(format!(
            "Interop: {} son primitivas sin malla y OBJ no las representa; conviértelas a malla o expórtalas por glTF cuando exista su teselado declarado",
            primitivas.join(", ")
        )));
    }
    let mut obj = String::from("# EdiT · douno — exportado con inventario\nmtllib escena.mtl\n");
    let mut mtl = String::new();
    let mut archivos: Vec<(String, Vec<u8>)> = Vec::new();
    let mut base = 0usize;
    for o in &escena.objetos {
        let Some(Geometria::Malla {
            posiciones,
            normales,
            uv,
            indices,
        }) = &o.geometria
        else {
            inv.abstiene.push(format!(
                "objeto «{}» vacío/grupo: su transformada ya va horneada en los hijos",
                o.id
            ));
            continue;
        };
        let nombre = if o.nombre.is_empty() {
            &o.id
        } else {
            &o.nombre
        };
        let mat = format!("mat_{}", o.id.replace(':', "_"));
        mtl.push_str(&format!(
            "newmtl {mat}\nKd {:.6} {:.6} {:.6}\nKe {:.6} {:.6} {:.6}\nd {:.6}\nNs {:.3}\n",
            o.material.base[0],
            o.material.base[1],
            o.material.base[2],
            o.material.emisivo[0],
            o.material.emisivo[1],
            o.material.emisivo[2],
            o.material.opacidad,
            (2.0 / (o.material.roughness.max(0.02).powi(2))) - 2.0
        ));
        obj.push_str(&format!("o {nombre}\nusemtl {mat}\n"));
        for p in posiciones {
            let w = mundo(escena, o, *p, 0)?;
            obj.push_str(&format!("v {:.9} {:.9} {:.9}\n", w[0], w[1], w[2]));
        }
        for t in uv {
            obj.push_str(&format!("vt {:.9} {:.9}\n", t[0], t[1]));
        }
        for n in normales {
            obj.push_str(&format!("vn {:.9} {:.9} {:.9}\n", n[0], n[1], n[2]));
        }
        for tri in indices {
            let f: Vec<String> = tri
                .iter()
                .map(|i| {
                    let v = base + *i as usize + 1;
                    if uv.is_empty() {
                        format!("{v}//{v}")
                    } else {
                        format!("{v}/{v}/{v}")
                    }
                })
                .collect();
            obj.push_str(&format!("f {}\n", f.join(" ")));
        }
        base += posiciones.len();
        inv.conserva.push(format!(
            "objeto «{nombre}»: {} triángulos, material y UV exactos",
            indices.len()
        ));
        if o.transform != Transform::default() || o.padre.is_some() {
            inv.transforma.push(format!(
                "objeto «{nombre}»: transformada y jerarquía horneadas en las posiciones (OBJ no guarda transformadas)"
            ));
        }
        if !o.claves.is_empty() {
            inv.abstiene.push(format!(
                "objeto «{nombre}»: {} claves de animación no viajan en OBJ; sale la pose base",
                o.claves.len()
            ));
        }
        if o.material.metalness > 0.0 || o.material.checker.is_some() || o.material.doble_cara {
            inv.abstiene.push(format!(
                "material de «{nombre}»: metalness/checker/doble cara sin equivalente MTL clásico, declarado"
            ));
        }
        for (ranura, textura) in [
            ("map_Kd", &o.material.textura),
            ("norm", &o.material.textura_normal),
        ] {
            let Some(t) = textura else { continue };
            if entregar_texturas {
                let base = if t.nombre.is_empty() {
                    format!("{mat}_{ranura}")
                } else {
                    t.nombre
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or(&t.nombre)
                        .trim_end_matches(".png")
                        .trim_end_matches(".jpg")
                        .trim_end_matches(".jpeg")
                        .to_string()
                };
                let archivo = format!("{base}.png");
                let png = png_codificar_rgba(t.ancho, t.alto, &t.rgba()?)?;
                mtl.push_str(&format!("{ranura} {archivo}\n"));
                if !archivos.iter().any(|(n, _)| n == &archivo) {
                    archivos.push((archivo.clone(), png));
                }
                inv.conserva.push(format!(
                    "material de «{nombre}»: textura {ranura} «{archivo}» {}×{} entregada en PNG",
                    t.ancho, t.alto
                ));
                if t.envoltura_s != EnvolturaTextura::Repetir
                    || t.envoltura_t != EnvolturaTextura::Repetir
                    || t.desplazamiento_uv != [0., 0.]
                    || t.escala_uv != [1., 1.]
                    || t.rotacion_uv_deg != 0.
                {
                    inv.abstiene.push(format!(
                        "material de «{nombre}»: envoltura/transformación UV de {ranura} sin equivalente MTL clásico, declarado; los píxeles sí viajan"
                    ));
                }
            } else {
                inv.abstiene.push(format!(
                    "material de «{nombre}»: textura «{}» {}×{} no viaja en OBJ+MTL sin entregar archivos; usa la exportación con texturas o glTF embebido, declarado",
                    t.nombre, t.ancho, t.alto
                ));
            }
        }
    }
    inv.transforma
        .push("rugosidad → Ns con la inversa de la aproximación declarada".into());
    Ok((obj, mtl, archivos, inv.firmar()?))
}

// ---------------------------------------------------------------- glTF
fn base64_codificar(datos: &[u8]) -> String {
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

fn base64_decodificar(texto: &str) -> Result<Vec<u8>> {
    let valor = |c: u8| -> Result<u32> {
        Ok(match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a' + 26) as u32,
            b'0'..=b'9' => (c - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(err("glTF: base64 inválido en el buffer")),
        })
    };
    let limpio: Vec<u8> = texto.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    if !limpio.len().is_multiple_of(4) {
        return Err(err("glTF: base64 con longitud inválida"));
    }
    let mut out = Vec::new();
    for c in limpio.chunks(4) {
        let relleno = c.iter().filter(|x| **x == b'=').count();
        let v: Vec<u32> = c
            .iter()
            .map(|x| if *x == b'=' { Ok(0) } else { valor(*x) })
            .collect::<Result<_>>()?;
        let n = (v[0] << 18) | (v[1] << 12) | (v[2] << 6) | v[3];
        out.push((n >> 16) as u8);
        if relleno < 2 {
            out.push((n >> 8) as u8);
        }
        if relleno < 1 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

// ------------------------------------------------------------- PNG propio
// PNG de texturas: encoder RGBA8 zlib stored propio; el decoder
// con inflate completo es el compartido de `douno_media_io::png`
// (una sola implementación para motor, QC e interop). Adam7 se
// abstiene nombrado.
pub fn png_codificar_rgba(ancho: u32, alto: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    douno_media_io::png::codificar(ancho, alto, rgba, 4)
}

/// PNG decodificado: el decoder vive una sola vez en
/// `douno_media_io::png` (motor, QC de entrega e interop comparten
/// el mismo inflate completo; antes había dos copias).
pub type PngTextura = douno_media_io::png::PngRgba;

pub fn png_decodificar_rgba(datos: &[u8]) -> Result<PngTextura> {
    douno_media_io::png::png_decodificar_rgba(datos)
}

/// Textura lista para el material desde un PNG entregado (superficie
/// del editor): filas tal cual, derechas en las primitivas.
pub fn textura_desde_png(nombre: &str, datos: &[u8]) -> Result<(TexturaImagen, Vec<String>)> {
    let png = png_decodificar_rgba(datos)?;
    Ok((
        TexturaImagen::desde_rgba(nombre, png.ancho, png.alto, &png.rgba)?,
        png.notas,
    ))
}

/// Invierte las filas RGBA: la frontera glTF (su UV tiene el origen
/// arriba; la escena, v=1 arriba). Exacta y reversible.
fn invertir_filas(rgba: &[u8], ancho: u32, alto: u32) -> Vec<u8> {
    let fila = ancho as usize * 4;
    let mut out = Vec::with_capacity(rgba.len());
    for y in (0..alto as usize).rev() {
        out.extend_from_slice(&rgba[y * fila..(y + 1) * fila]);
    }
    out
}

fn lineal_a_srgb(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}
fn srgb_a_lineal(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn euler_a_cuat(rot_deg: [f64; 3]) -> [f64; 4] {
    // R = Rz·Ry·Rx → q = qz * qy * qx (x,y,z,w).
    let q = |eje: usize, grados: f64| {
        let mitad = grados.to_radians() / 2.0;
        let mut c = [0.0, 0.0, 0.0, mitad.cos()];
        c[eje] = mitad.sin();
        c
    };
    let mul = |a: [f64; 4], b: [f64; 4]| {
        [
            a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
            a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
            a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
            a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
        ]
    };
    mul(q(2, rot_deg[2]), mul(q(1, rot_deg[1]), q(0, rot_deg[0])))
}

fn cuat_a_euler(q: [f64; 4]) -> [f64; 3] {
    let [x, y, z, w] = q;
    let r = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ];
    // R = Rz·Ry·Rx: r[2][0] = -sin(y).
    let sy = (-r[2][0]).clamp(-1.0, 1.0);
    let ey = sy.asin();
    let (ex, ez) = if ey.cos().abs() > 1e-6 {
        (r[2][1].atan2(r[2][2]), r[1][0].atan2(r[0][0]))
    } else {
        (r[1][2].atan2(r[1][1]), 0.0)
    };
    [ex.to_degrees(), ey.to_degrees(), ez.to_degrees()]
}

fn codigo_envoltura(e: EnvolturaTextura) -> u32 {
    match e {
        EnvolturaTextura::Repetir => 10497,
        EnvolturaTextura::Borde => 33071,
        EnvolturaTextura::Espejo => 33648,
    }
}
fn envoltura_de_codigo(c: u64) -> Option<EnvolturaTextura> {
    match c {
        10497 => Some(EnvolturaTextura::Repetir),
        33071 => Some(EnvolturaTextura::Borde),
        33648 => Some(EnvolturaTextura::Espejo),
        _ => None,
    }
}


/// Embebe texturas en el glTF de salida con deduplicación por
/// imagen/sampler: la misma ruta para color base y relieve, así
/// ambas ranuras comparten PNG, envoltura y transformación UV.
#[derive(Default)]
struct EmbebedorTexturas {
    imagen_de: BTreeMap<String, usize>,
    sampler_de: BTreeMap<(u32, u32), usize>,
    textura_de: BTreeMap<(usize, usize), usize>,
    usa_transform_uv: bool,
}
impl EmbebedorTexturas {
    #[allow(clippy::too_many_arguments)]
    fn referencia(
        &mut self,
        buffer: &mut Vec<u8>,
        views: &mut Vec<Value>,
        images: &mut Vec<Value>,
        textures: &mut Vec<Value>,
        samplers_tex: &mut Vec<Value>,
        t: &TexturaImagen,
        nombre_defecto: String,
    ) -> Result<Value> {
        t.validar()?;
        let rgba = t.rgba()?;
        let clave_imagen = format!("{}x{}:{}", t.ancho, t.alto, t.rgba_srgb_b64);
        let imagen = match self.imagen_de.get(&clave_imagen) {
            Some(&i) => i,
            None => {
                // Filas invertidas en la frontera: el UV glTF tiene
                // el origen arriba y el de la escena v=1 arriba;
                // reversible exacto. En el relieve no se toca
                // ningún canal: al no invertirse la coordenada v
                // (solo la imagen), el vector muestreado en cada
                // UV es el mismo y la tangente/bitangente también.
                let png =
                    png_codificar_rgba(t.ancho, t.alto, &invertir_filas(&rgba, t.ancho, t.alto))?;
                while !buffer.len().is_multiple_of(4) {
                    buffer.push(0);
                }
                let offset = buffer.len();
                buffer.extend_from_slice(&png);
                views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":png.len()}));
                images.push(json!({
                    "name": if t.nombre.is_empty() { nombre_defecto } else { t.nombre.clone() },
                    "mimeType": "image/png",
                    "bufferView": views.len() - 1
                }));
                self.imagen_de.insert(clave_imagen, images.len() - 1);
                images.len() - 1
            }
        };
        let clave_sampler = (
            codigo_envoltura(t.envoltura_s),
            codigo_envoltura(t.envoltura_t),
        );
        let sampler = match self.sampler_de.get(&clave_sampler) {
            Some(&i) => i,
            None => {
                samplers_tex.push(json!({
                    "magFilter": 9729,
                    "minFilter": 9729,
                    "wrapS": clave_sampler.0,
                    "wrapT": clave_sampler.1
                }));
                self.sampler_de.insert(clave_sampler, samplers_tex.len() - 1);
                samplers_tex.len() - 1
            }
        };
        let textura = match self.textura_de.get(&(imagen, sampler)) {
            Some(&i) => i,
            None => {
                textures.push(json!({"source": imagen, "sampler": sampler}));
                self.textura_de.insert((imagen, sampler), textures.len() - 1);
                textures.len() - 1
            }
        };
        let mut referencia = json!({"index": textura, "texCoord": 0});
        if t.desplazamiento_uv != [0., 0.] || t.escala_uv != [1., 1.] || t.rotacion_uv_deg != 0. {
            self.usa_transform_uv = true;
            referencia["extensions"] = json!({
                "KHR_texture_transform": {
                    "offset": t.desplazamiento_uv,
                    "rotation": t.rotacion_uv_deg.to_radians(),
                    "scale": t.escala_uv
                }
            });
        }
        Ok(referencia)
    }
}

/// Exporta glTF 2.0 (JSON + buffer base64) en el subconjunto
/// declarado: mallas, materiales PBR con textura de color base y
/// relieve (`normalTexture` con su fuerza, PNG embebido en el
/// buffer, sampler con envoltura y KHR_texture_transform),
/// jerarquía TRS y animación de canales
/// lineal/hold. Primitivas sin malla se abstienen nombradas.
pub fn exportar_gltf(escena: &Escena, fps: f64) -> Result<(String, Inventario)> {
    if !(fps > 0.0 && fps.is_finite()) {
        return Err(err("glTF: fps inválido"));
    }
    let mut inv = Inventario::default();
    let mut buffer: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut meshes = Vec::new();
    let mut materials = Vec::new();
    let mut images = Vec::new();
    let mut textures = Vec::new();
    let mut samplers_tex = Vec::new();
    // Deduplicación: misma imagen/sampler/textura una sola vez.
    let mut embebedor = EmbebedorTexturas::default();
    let mut nodes = Vec::new();
    let mut indice_nodo: BTreeMap<&str, usize> = BTreeMap::new();
    let mut hijos: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, o) in escena.objetos.iter().enumerate() {
        indice_nodo.insert(o.id.as_str(), i);
        if let Some(p) = &o.padre {
            hijos.entry(p.as_str()).or_default().push(i);
        }
    }
    let push_accessor = |buffer: &mut Vec<u8>,
                         views: &mut Vec<Value>,
                         accessors: &mut Vec<Value>,
                         datos: &[u8],
                         tipo: &str,
                         componente: u32,
                         cuenta: usize,
                         minmax: Option<(Vec<f64>, Vec<f64>)>| {
        while !buffer.len().is_multiple_of(4) {
            buffer.push(0);
        }
        let offset = buffer.len();
        buffer.extend_from_slice(datos);
        views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":datos.len()}));
        let mut a = json!({"bufferView":views.len()-1,"componentType":componente,"count":cuenta,"type":tipo});
        if let Some((min, max)) = minmax {
            a["min"] = json!(min);
            a["max"] = json!(max);
        }
        accessors.push(a);
        accessors.len() - 1
    };
    for o in &escena.objetos {
        let mut nodo = json!({
            "name": if o.nombre.is_empty() { o.id.clone() } else { o.nombre.clone() },
            "translation": o.transform.pos,
            "rotation": euler_a_cuat(o.transform.rot_deg),
            "scale": o.transform.scale,
        });
        if let Some(h) = hijos.get(o.id.as_str()) {
            nodo["children"] = json!(h);
        }
        match &o.geometria {
            None => {
                inv.conserva
                    .push(format!("nodo vacío «{}» con su transformada", o.id));
                if let Some(t) = &o.material.textura {
                    inv.abstiene.push(format!(
                        "nodo vacío «{}»: su textura «{}» no viaja (sin malla no hay material glTF), declarado",
                        o.id, t.nombre
                    ));
                }
                if let Some(t) = &o.material.textura_normal {
                    inv.abstiene.push(format!(
                        "nodo vacío «{}»: su relieve «{}» no viaja (sin malla no hay material glTF), declarado",
                        o.id, t.nombre
                    ));
                }
            }
            Some(Geometria::Malla {
                posiciones,
                normales,
                uv,
                indices,
            }) => {
                let f32s = |v: &[[f64; 3]]| -> Vec<u8> {
                    v.iter()
                        .flat_map(|p| p.iter().flat_map(|x| (*x as f32).to_le_bytes()))
                        .collect()
                };
                let minmax = |v: &[[f64; 3]]| {
                    let mut min = [f64::MAX; 3];
                    let mut max = [f64::MIN; 3];
                    for p in v {
                        for i in 0..3 {
                            min[i] = min[i].min(p[i]);
                            max[i] = max[i].max(p[i]);
                        }
                    }
                    (min.to_vec(), max.to_vec())
                };
                let pos = push_accessor(
                    &mut buffer,
                    &mut views,
                    &mut accessors,
                    &f32s(posiciones),
                    "VEC3",
                    5126,
                    posiciones.len(),
                    Some(minmax(posiciones)),
                );
                let nor = push_accessor(
                    &mut buffer,
                    &mut views,
                    &mut accessors,
                    &f32s(normales),
                    "VEC3",
                    5126,
                    normales.len(),
                    None,
                );
                let mut atributos = json!({"POSITION": pos, "NORMAL": nor});
                if !uv.is_empty() {
                    let datos: Vec<u8> = uv
                        .iter()
                        .flat_map(|p| p.iter().flat_map(|x| (*x as f32).to_le_bytes()))
                        .collect();
                    let t = push_accessor(
                        &mut buffer,
                        &mut views,
                        &mut accessors,
                        &datos,
                        "VEC2",
                        5126,
                        uv.len(),
                        None,
                    );
                    atributos["TEXCOORD_0"] = json!(t);
                }
                let idx_datos: Vec<u8> = indices
                    .iter()
                    .flat_map(|t| t.iter().flat_map(|i| i.to_le_bytes()))
                    .collect();
                let idx = push_accessor(
                    &mut buffer,
                    &mut views,
                    &mut accessors,
                    &idx_datos,
                    "SCALAR",
                    5125,
                    indices.len() * 3,
                    None,
                );
                let mut pbr = json!({
                    "baseColorFactor": [
                        lineal_a_srgb(o.material.base[0]),
                        lineal_a_srgb(o.material.base[1]),
                        lineal_a_srgb(o.material.base[2]),
                        o.material.opacidad
                    ],
                    "metallicFactor": o.material.metalness,
                    "roughnessFactor": o.material.roughness
                });
                let mut alfa_blend = o.material.opacidad < 1.;
                if let Some(t) = &o.material.textura {
                    t.validar()?;
                    if uv.is_empty() {
                        return Err(err(format!(
                            "Interop: «{}» tiene textura pero su malla no trae UV; no se exporta a medias",
                            o.id
                        )));
                    }
                    let rgba = t.rgba()?;
                    alfa_blend |= rgba.chunks_exact(4).any(|p| p[3] < 255);
                    pbr["baseColorTexture"] = embebedor.referencia(
                        &mut buffer,
                        &mut views,
                        &mut images,
                        &mut textures,
                        &mut samplers_tex,
                        t,
                        format!("textura_{}", o.id),
                    )?;
                    inv.conserva.push(format!(
                        "textura de «{}»: «{}» {}×{} PNG embebido con envoltura {:?}/{:?} (filas invertidas en la frontera glTF, reversible)",
                        o.id, t.nombre, t.ancho, t.alto, t.envoltura_s, t.envoltura_t
                    ));
                }
                // Relieve: ranura normalTexture del material con su
                // fuerza (scale); misma ruta embebida que el color.
                let mut referencia_normal: Option<Value> = None;
                if let Some(t) = &o.material.textura_normal {
                    t.validar()?;
                    if uv.is_empty() {
                        return Err(err(format!(
                            "Interop: «{}» tiene relieve pero su malla no trae UV; no se exporta a medias",
                            o.id
                        )));
                    }
                    if !o.material.fuerza_normal.is_finite()
                        || !(0. ..=8.).contains(&o.material.fuerza_normal)
                    {
                        return Err(err(format!(
                            "Interop: fuerza de relieve de «{}» fuera de cotas 0..=8; no se exporta a medias",
                            o.id
                        )));
                    }
                    let mut referencia = embebedor.referencia(
                        &mut buffer,
                        &mut views,
                        &mut images,
                        &mut textures,
                        &mut samplers_tex,
                        t,
                        format!("relieve_{}", o.id),
                    )?;
                    if o.material.fuerza_normal != 1. {
                        referencia["scale"] = json!(o.material.fuerza_normal);
                    }
                    referencia_normal = Some(referencia);
                    inv.conserva.push(format!(
                        "relieve de «{}»: «{}» {}×{} PNG embebido (normalTexture, fuerza {}, envoltura {:?}/{:?}; filas invertidas en la frontera glTF, reversible, sin tocar canales)",
                        o.id,
                        t.nombre,
                        t.ancho,
                        t.alto,
                        o.material.fuerza_normal,
                        t.envoltura_s,
                        t.envoltura_t
                    ));
                }
                let mut material = json!({
                    "name": format!("mat_{}", o.id),
                    "pbrMetallicRoughness": pbr,
                    "emissiveFactor": o.material.emisivo,
                    "doubleSided": o.material.doble_cara
                });
                if let Some(referencia) = referencia_normal {
                    material["normalTexture"] = referencia;
                }
                if alfa_blend {
                    material["alphaMode"] = json!("BLEND");
                }
                materials.push(material);
                meshes.push(json!({"name": o.id, "primitives": [{
                    "attributes": atributos, "indices": idx, "material": materials.len() - 1
                }]}));
                nodo["mesh"] = json!(meshes.len() - 1);
                inv.conserva.push(format!(
                    "objeto «{}»: malla, material PBR (metalness/roughness exactos) y jerarquía",
                    o.id
                ));
                if o.material.checker.is_some() {
                    inv.abstiene.push(format!(
                        "material de «{}»: checker procedural sin equivalente glTF, declarado",
                        o.id
                    ));
                }
            }
            Some(g) => {
                return Err(err(format!(
                    "Interop: «{}» es primitiva {} sin malla; glTF no la representa sin teselar y no se exporta a medias",
                    o.id,
                    g.nombre()
                )));
            }
        }
        nodes.push(nodo);
    }
    inv.transforma
        .push("color base lineal → factor sRGB de glTF (ida y vuelta medida)".into());
    // Animación de canales desde claves de objeto.
    let mut samplers = Vec::new();
    let mut channels = Vec::new();
    for o in &escena.objetos {
        if o.claves.is_empty() {
            continue;
        }
        let nodo = indice_nodo[o.id.as_str()];
        let tiempos: Vec<u8> = o
            .claves
            .iter()
            .flat_map(|c| ((c.frame as f64 / fps) as f32).to_le_bytes())
            .collect();
        let tmin = o.claves.first().unwrap().frame as f64 / fps;
        let tmax = o.claves.last().unwrap().frame as f64 / fps;
        let tiempo = push_accessor(
            &mut buffer,
            &mut views,
            &mut accessors,
            &tiempos,
            "SCALAR",
            5126,
            o.claves.len(),
            Some((vec![tmin], vec![tmax])),
        );
        let hold = o
            .claves
            .iter()
            .all(|c| c.modo == scene3d::Interpolacion::Hold);
        if o.claves
            .iter()
            .any(|c| c.modo == scene3d::Interpolacion::Bezier)
        {
            inv.transforma.push(format!(
                "animación de «{}»: easing bezier → interpolación lineal glTF entre claves (declarado; añade claves para más fidelidad)",
                o.id
            ));
        }
        for (canal, tipo, valores) in [
            (
                "translation",
                "VEC3",
                o.claves
                    .iter()
                    .flat_map(|c| c.pos.iter().flat_map(|x| (*x as f32).to_le_bytes()))
                    .collect::<Vec<u8>>(),
            ),
            (
                "rotation",
                "VEC4",
                o.claves
                    .iter()
                    .flat_map(|c| {
                        euler_a_cuat(c.rot_deg)
                            .iter()
                            .flat_map(|x| (*x as f32).to_le_bytes())
                            .collect::<Vec<u8>>()
                    })
                    .collect::<Vec<u8>>(),
            ),
            (
                "scale",
                "VEC3",
                o.claves
                    .iter()
                    .flat_map(|c| c.scale.iter().flat_map(|x| (*x as f32).to_le_bytes()))
                    .collect::<Vec<u8>>(),
            ),
        ] {
            let salida = push_accessor(
                &mut buffer,
                &mut views,
                &mut accessors,
                &valores,
                tipo,
                5126,
                o.claves.len(),
                None,
            );
            samplers.push(json!({
                "input": tiempo, "output": salida,
                "interpolation": if hold { "STEP" } else { "LINEAR" }
            }));
            channels.push(json!({
                "sampler": samplers.len() - 1,
                "target": {"node": nodo, "path": canal}
            }));
        }
        inv.conserva.push(format!(
            "animación de «{}»: {} claves TRS a {fps} fps",
            o.id,
            o.claves.len()
        ));
    }
    let raices: Vec<usize> = escena
        .objetos
        .iter()
        .enumerate()
        .filter(|(_, o)| o.padre.is_none())
        .map(|(i, _)| i)
        .collect();
    let mut doc = json!({
        "asset": {"version": "2.0", "generator": "EdiT · douno"},
        "scene": 0,
        "scenes": [{"nodes": raices}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "buffers": [{
            "uri": format!("data:application/octet-stream;base64,{}", base64_codificar(&buffer)),
            "byteLength": buffer.len()
        }],
        "bufferViews": views,
        "accessors": accessors
    });
    if !channels.is_empty() {
        doc["animations"] = json!([{"name": "edit", "samplers": samplers, "channels": channels}]);
    }
    if !images.is_empty() {
        doc["images"] = json!(images);
        doc["textures"] = json!(textures);
        doc["samplers"] = json!(samplers_tex);
    }
    if embebedor.usa_transform_uv {
        doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
    }
    Ok((serde_json::to_string_pretty(&doc)?, inv.firmar()?))
}

/// Importa la textura de color base referenciada por un material
/// glTF: imagen PNG embebida (bufferView o data URI), sampler con
/// envoltura y KHR_texture_transform. Lo que no entra (JPEG, URI
/// externa, otro canal UV, filtros nearest/mipmaps) se abstiene o
/// transforma nombrado en el inventario, nunca en silencio.
/// Devuelve la textura y el índice de imagen usado.
fn importar_textura_gltf(
    doc: &Value,
    buffer: &[u8],
    referencia: &Value,
    objeto: &str,
    ranura: &str,
    inv: &mut Inventario,
) -> Result<Option<(TexturaImagen, usize)>> {
    let transform = &referencia["extensions"]["KHR_texture_transform"];
    let tex_coord = transform["texCoord"]
        .as_u64()
        .or_else(|| referencia["texCoord"].as_u64())
        .unwrap_or(0);
    if tex_coord != 0 {
        inv.abstiene.push(format!(
            "textura de «{objeto}»: usa TEXCOORD_{tex_coord} y solo entra el canal 0, declarado; el factor de color sí entra"
        ));
        return Ok(None);
    }
    let Some(indice_textura) = referencia["index"].as_u64() else {
        inv.abstiene.push(format!(
            "textura de «{objeto}»: referencia sin índice, declarada"
        ));
        return Ok(None);
    };
    let textura = &doc["textures"][indice_textura as usize];
    let Some(indice_imagen) = textura["source"].as_u64() else {
        inv.abstiene.push(format!(
            "textura de «{objeto}»: sin imagen fuente (extensión no soportada), declarada"
        ));
        return Ok(None);
    };
    let imagen = &doc["images"][indice_imagen as usize];
    let nombre = imagen["name"].as_str().unwrap_or("textura").to_string();
    let mime = imagen["mimeType"].as_str().unwrap_or("");
    let bytes: Vec<u8> = if let Some(vista) = imagen["bufferView"].as_u64() {
        let v = &doc["bufferViews"][vista as usize];
        if v["buffer"].as_u64().unwrap_or(0) != 0 {
            inv.abstiene.push(format!(
                "textura «{nombre}» de «{objeto}»: imagen en un buffer que no es el embebido, declarada"
            ));
            return Ok(None);
        }
        let inicio = v["byteOffset"].as_u64().unwrap_or(0) as usize;
        let largo = v["byteLength"].as_u64().unwrap_or(0) as usize;
        match buffer.get(inicio..inicio + largo) {
            Some(b) => b.to_vec(),
            None => {
                return Err(err(format!(
                    "glTF: imagen «{nombre}» fuera del buffer embebido"
                )));
            }
        }
    } else if let Some(uri) = imagen["uri"].as_str() {
        match uri.split_once("base64,") {
            Some((cabecera, b64)) if cabecera.starts_with("data:") => base64_decodificar(b64)?,
            _ => {
                inv.abstiene.push(format!(
                    "textura «{nombre}» de «{objeto}»: URI externa «{uri}» no se lee en silencio; embébela en el glTF"
                ));
                return Ok(None);
            }
        }
    } else {
        inv.abstiene.push(format!(
            "textura «{nombre}» de «{objeto}»: sin bufferView ni URI, declarada"
        ));
        return Ok(None);
    };
    let _ = mime;
    // PNG o JPEG, ambos con decodificador propio.
    let (ancho_img, alto_img, rgba_img) = if bytes.starts_with(&[0xFF, 0xD8]) {
        match douno_media_io::jpeg::jpeg_decodificar_rgb(&bytes) {
            Ok(j) => {
                for nota in &j.notas {
                    inv.transforma
                        .push(format!("textura «{nombre}» de «{objeto}»: JPEG {nota}"));
                }
                let mut rgba = Vec::with_capacity(j.rgb.len() / 3 * 4);
                for px in j.rgb.chunks_exact(3) {
                    rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
                (j.ancho, j.alto, rgba)
            }
            Err(e) => {
                inv.abstiene
                    .push(format!("textura «{nombre}» de «{objeto}» no entra: {e}"));
                return Ok(None);
            }
        }
    } else {
        match png_decodificar_rgba(&bytes) {
            Ok(p) => {
                for nota in &p.notas {
                    inv.transforma
                        .push(format!("textura «{nombre}» de «{objeto}»: {nota}"));
                }
                (p.ancho, p.alto, p.rgba)
            }
            Err(e) => {
                inv.abstiene
                    .push(format!("textura «{nombre}» de «{objeto}» no entra: {e}"));
                return Ok(None);
            }
        }
    };
    // Sampler: envoltura exacta; filtrado bilineal propio declarado
    // si el glTF pide nearest o mipmaps.
    let (mut envoltura_s, mut envoltura_t) = (EnvolturaTextura::Repetir, EnvolturaTextura::Repetir);
    if let Some(sampler) = textura["sampler"].as_u64() {
        let smp = &doc["samplers"][sampler as usize];
        for (clave, destino) in [("wrapS", &mut envoltura_s), ("wrapT", &mut envoltura_t)] {
            if let Some(codigo) = smp[clave].as_u64() {
                match envoltura_de_codigo(codigo) {
                    Some(e) => *destino = e,
                    None => inv.abstiene.push(format!(
                        "textura «{nombre}» de «{objeto}»: {clave} {codigo} desconocido, entra repetir declarado"
                    )),
                }
            }
        }
        let mag = smp["magFilter"].as_u64().unwrap_or(9729);
        let min = smp["minFilter"].as_u64().unwrap_or(9729);
        if mag == 9728 || min == 9728 {
            inv.transforma.push(format!(
                "textura «{nombre}» de «{objeto}»: filtrado nearest → bilineal propio, declarado"
            ));
        } else if (9984..=9987).contains(&min) {
            inv.transforma.push(format!(
                "textura «{nombre}» de «{objeto}»: mipmaps → bilineal sin mipmaps (SSAA compensa), declarado"
            ));
        }
    }
    let mut t = TexturaImagen::desde_rgba(
        &nombre,
        ancho_img,
        alto_img,
        &invertir_filas(&rgba_img, ancho_img, alto_img),
    )?;
    t.envoltura_s = envoltura_s;
    t.envoltura_t = envoltura_t;
    if transform.is_object() {
        let par = |clave: &str, defecto: [f64; 2]| -> [f64; 2] {
            transform[clave]
                .as_array()
                .map(|a| {
                    [
                        a[0].as_f64().unwrap_or(defecto[0]),
                        a[1].as_f64().unwrap_or(defecto[1]),
                    ]
                })
                .unwrap_or(defecto)
        };
        t.desplazamiento_uv = par("offset", [0., 0.]);
        t.escala_uv = par("scale", [1., 1.]);
        t.rotacion_uv_deg = transform["rotation"].as_f64().unwrap_or(0.).to_degrees();
        t.validar()?;
        inv.conserva.push(format!(
            "textura «{nombre}» de «{objeto}»: transformación UV (desplazamiento/escala/rotación) exacta"
        ));
    }
    inv.conserva.push(format!(
        "{ranura} de «{objeto}»: «{nombre}» {}×{} embebido, envoltura {:?}/{:?} (filas invertidas en la frontera glTF, reversible)",
        ancho_img, alto_img, envoltura_s, envoltura_t
    ));
    Ok(Some((t, indice_imagen as usize)))
}

/// Importa glTF 2.0 en el subconjunto declarado: mallas, PBR con
/// textura de color base y relieve (`normalTexture` con su
/// fuerza) PNG embebidos, jerarquía y animación TRS.
/// Skinning, morphs, cámaras, JPEG y demás ranuras de textura se
/// abstienen nombrados en el inventario.
pub fn importar_gltf(texto: &str, fps: f64) -> Result<(Vec<Objeto>, Inventario)> {
    if texto.len() > 16 * 1024 * 1024 {
        return Err(err("glTF: presupuesto 16 MiB"));
    }
    let doc: Value = serde_json::from_str(texto)?;
    if doc["asset"]["version"].as_str() != Some("2.0") {
        return Err(err("glTF: solo versión 2.0 en la ruta abierta"));
    }
    let mut inv = Inventario::default();
    let uri = doc["buffers"][0]["uri"]
        .as_str()
        .ok_or("glTF sin buffer embebido: la ruta abierta pide .gltf con buffer base64")?;
    let b64 = uri
        .split_once("base64,")
        .map(|(_, b)| b)
        .ok_or("glTF: buffer externo no se lee en silencio; embébelo en base64")?;
    let buffer = base64_decodificar(b64)?;
    // Accesores glTF completos: componentTypes 5120-5126,
    // normalized, byteStride entrelazado, sin bufferView (ceros)
    // y sparse con override exacto.
    fn leer_accesor(doc: &Value, buffer: &[u8], accesor: usize) -> Result<Vec<f64>> {
        let a = &doc["accessors"][accesor];
        let cuenta = a["count"].as_u64().unwrap_or(0) as usize;
        let componentes = match a["type"].as_str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            Some("MAT4") => 16,
            _ => return Err(err("glTF: tipo de accesor no soportado")),
        };
        let tipo = a["componentType"].as_u64().unwrap_or(0);
        let tam = match tipo {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return Err(err("glTF: componentType no soportado en la ruta abierta")),
        };
        let normalizado = a["normalized"].as_bool().unwrap_or(false);
        let mut out = vec![0.0f64; cuenta * componentes];
        if let Some(vista_idx) = a["bufferView"].as_u64() {
            let vista = &doc["bufferViews"][vista_idx as usize];
            if vista["buffer"].as_u64().unwrap_or(0) != 0 {
                return Err(err("glTF: accesor en un buffer que no es el embebido"));
            }
            let base = vista["byteOffset"].as_u64().unwrap_or(0) as usize
                + a["byteOffset"].as_u64().unwrap_or(0) as usize;
            let stride = vista["byteStride"]
                .as_u64()
                .map(|v| v as usize)
                .unwrap_or(componentes * tam);
            for i in 0..cuenta {
                for c in 0..componentes {
                    let p = base + i * stride + c * tam;
                    let b = buffer
                        .get(p..p + tam)
                        .ok_or("glTF: accesor fuera del buffer")?;
                    out[i * componentes + c] = match tipo {
                        5120 => {
                            let v = b[0] as i8 as f64;
                            if normalizado { (v / 127.0).max(-1.0) } else { v }
                        }
                        5121 => {
                            let v = b[0] as f64;
                            if normalizado { v / 255.0 } else { v }
                        }
                        5122 => {
                            let v = i16::from_le_bytes([b[0], b[1]]) as f64;
                            if normalizado { (v / 32767.0).max(-1.0) } else { v }
                        }
                        5123 => {
                            let v = u16::from_le_bytes([b[0], b[1]]) as f64;
                            if normalizado { v / 65535.0 } else { v }
                        }
                        5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
                        _ => f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
                    };
                }
            }
        }
        if a["sparse"].is_object() {
            let sparse = &a["sparse"];
            let n = sparse["count"].as_u64().unwrap_or(0) as usize;
            let leer_parte = |parte: &Value, tipo_parte: u64, comps: usize| -> Result<Vec<f64>> {
                let vista = &doc["bufferViews"][parte["bufferView"].as_u64().unwrap_or(0) as usize];
                let base = vista["byteOffset"].as_u64().unwrap_or(0) as usize
                    + parte["byteOffset"].as_u64().unwrap_or(0) as usize;
                let tam_p = match tipo_parte {
                    5121 => 1,
                    5123 => 2,
                    5125 => 4,
                    5126 => 4,
                    5120 => 1,
                    5122 => 2,
                    _ => return Err(err("glTF: sparse con componentType no soportado")),
                };
                let mut v = Vec::with_capacity(n * comps);
                for i in 0..n * comps {
                    let p = base + i * tam_p;
                    let b = buffer.get(p..p + tam_p).ok_or("glTF: sparse fuera del buffer")?;
                    v.push(match tipo_parte {
                        5120 => b[0] as i8 as f64,
                        5121 => b[0] as f64,
                        5122 => i16::from_le_bytes([b[0], b[1]]) as f64,
                        5123 => u16::from_le_bytes([b[0], b[1]]) as f64,
                        5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
                        _ => f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64,
                    });
                }
                Ok(v)
            };
            let indices = leer_parte(
                &sparse["indices"],
                sparse["indices"]["componentType"].as_u64().unwrap_or(0),
                1,
            )?;
            let valores = leer_parte(&sparse["values"], tipo, componentes)?;
            for (k, &idx) in indices.iter().enumerate() {
                let idx = idx as usize;
                if idx >= cuenta {
                    return Err(err("glTF: índice sparse fuera de rango"));
                }
                for c in 0..componentes {
                    let mut v = valores[k * componentes + c];
                    if normalizado {
                        v = match tipo {
                            5120 => (v / 127.0).max(-1.0),
                            5121 => v / 255.0,
                            5122 => (v / 32767.0).max(-1.0),
                            5123 => v / 65535.0,
                            _ => v,
                        };
                    }
                    out[idx * componentes + c] = v;
                }
            }
        }
        Ok(out)
    }
    let leer = |accesor: usize| leer_accesor(&doc, &buffer, accesor);
    for clave in ["skins", "cameras"] {
        if doc[clave].as_array().is_some_and(|a| !a.is_empty()) {
            inv.abstiene.push(format!(
                "glTF trae {clave}: no entra en esta ruta (declarado); geometría/material/jerarquía sí"
            ));
        }
    }
    if let Some(requeridas) = doc["extensionsRequired"].as_array() {
        for ext in requeridas.iter().filter_map(|e| e.as_str()) {
            if ext != "KHR_texture_transform" {
                inv.abstiene.push(format!(
                    "glTF requiere la extensión {ext}: no entra en esta ruta, declarado; el subconjunto abierto sí"
                ));
            }
        }
    }
    let mut imagenes_usadas: std::collections::BTreeSet<usize> = Default::default();
    let nodos = doc["nodes"].as_array().cloned().unwrap_or_default();
    let mut padre_de: BTreeMap<usize, usize> = BTreeMap::new();
    for (i, n) in nodos.iter().enumerate() {
        if let Some(hijos) = n["children"].as_array() {
            for h in hijos {
                padre_de.insert(h.as_u64().unwrap_or(0) as usize, i);
            }
        }
    }
    let id_de = |i: usize, n: &Value| -> String {
        let nombre = n["name"].as_str().unwrap_or("nodo");
        format!("gltf:{nombre}:{i}")
    };
    let mut objetos: Vec<Objeto> = Vec::new();
    let mut mapa_nodo_objeto: Vec<usize> = Vec::new();
    for (i, n) in nodos.iter().enumerate() {
        mapa_nodo_objeto.push(objetos.len());
        if n.get("skin").is_some()
            || n["mesh"].is_number()
                && doc["meshes"][n["mesh"].as_u64().unwrap_or(0) as usize]["primitives"][0]
                    .get("targets")
                    .is_some()
        {
            inv.abstiene.push(format!(
                "nodo {i}: skinning/morphs no entran; la malla base sí, declarada"
            ));
        }
        let v3 = |clave: &str, defecto: [f64; 3]| -> [f64; 3] {
            n[clave]
                .as_array()
                .map(|a| {
                    [
                        a[0].as_f64().unwrap_or(defecto[0]),
                        a[1].as_f64().unwrap_or(defecto[1]),
                        a[2].as_f64().unwrap_or(defecto[2]),
                    ]
                })
                .unwrap_or(defecto)
        };
        let rot = n["rotation"]
            .as_array()
            .map(|a| {
                cuat_a_euler([
                    a[0].as_f64().unwrap_or(0.0),
                    a[1].as_f64().unwrap_or(0.0),
                    a[2].as_f64().unwrap_or(0.0),
                    a[3].as_f64().unwrap_or(1.0),
                ])
            })
            .unwrap_or([0.0; 3]);
        // Matriz de nodo (column-major glTF): descomposición TRS
        // exacta si no hay cizalla; con cizalla se abstiene
        // nombrado en vez de aproximar en silencio.
        let transform_nodo = if let Some(m) = n["matrix"].as_array() {
            if m.len() != 16 {
                return Err(err(format!("glTF nodo {i}: matriz sin 16 valores")));
            }
            let v: Vec<f64> = m.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect();
            let col = |c: usize| [v[c * 4], v[c * 4 + 1], v[c * 4 + 2]];
            let mut escala = [0.0f64; 3];
            let mut ejes = [[0.0f64; 3]; 3];
            for c in 0..3 {
                escala[c] = (col(c)[0].powi(2) + col(c)[1].powi(2) + col(c)[2].powi(2)).sqrt();
                if escala[c] < 1e-12 {
                    return Err(err(format!(
                        "glTF nodo {i}: matriz con escala cero, abstención declarada"
                    )));
                }
                ejes[c] = col(c).map(|x| x / escala[c]);
            }
            let punto = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            if punto(ejes[0], ejes[1]).abs() > 1e-6
                || punto(ejes[0], ejes[2]).abs() > 1e-6
                || punto(ejes[1], ejes[2]).abs() > 1e-6
            {
                return Err(err(format!(
                    "glTF nodo {i}: matriz con cizalla sin equivalente TRS exacto, abstención declarada"
                )));
            }
            // Determinante negativo: espejo en el eje X.
            let cruz = [
                ejes[1][1] * ejes[2][2] - ejes[1][2] * ejes[2][1],
                ejes[1][2] * ejes[2][0] - ejes[1][0] * ejes[2][2],
                ejes[1][0] * ejes[2][1] - ejes[1][1] * ejes[2][0],
            ];
            if punto(ejes[0], cruz) < 0.0 {
                escala[0] = -escala[0];
                ejes[0] = ejes[0].map(|x| -x);
            }
            // R (filas) desde ejes columna → cuaternión → Euler.
            let r = [
                [ejes[0][0], ejes[1][0], ejes[2][0]],
                [ejes[0][1], ejes[1][1], ejes[2][1]],
                [ejes[0][2], ejes[1][2], ejes[2][2]],
            ];
            let traza = r[0][0] + r[1][1] + r[2][2];
            let q = if traza > 0.0 {
                let s_ = (traza + 1.0).sqrt() * 2.0;
                [
                    (r[2][1] - r[1][2]) / s_,
                    (r[0][2] - r[2][0]) / s_,
                    (r[1][0] - r[0][1]) / s_,
                    s_ / 4.0,
                ]
            } else if r[0][0] > r[1][1] && r[0][0] > r[2][2] {
                let s_ = (1.0 + r[0][0] - r[1][1] - r[2][2]).sqrt() * 2.0;
                [
                    s_ / 4.0,
                    (r[0][1] + r[1][0]) / s_,
                    (r[0][2] + r[2][0]) / s_,
                    (r[2][1] - r[1][2]) / s_,
                ]
            } else if r[1][1] > r[2][2] {
                let s_ = (1.0 + r[1][1] - r[0][0] - r[2][2]).sqrt() * 2.0;
                [
                    (r[0][1] + r[1][0]) / s_,
                    s_ / 4.0,
                    (r[1][2] + r[2][1]) / s_,
                    (r[0][2] - r[2][0]) / s_,
                ]
            } else {
                let s_ = (1.0 + r[2][2] - r[0][0] - r[1][1]).sqrt() * 2.0;
                [
                    (r[0][2] + r[2][0]) / s_,
                    (r[1][2] + r[2][1]) / s_,
                    s_ / 4.0,
                    (r[1][0] - r[0][1]) / s_,
                ]
            };
            inv.transforma.push(format!(
                "nodo {i}: matriz descompuesta en TRS exacto (sin cizalla)"
            ));
            Transform {
                pos: [v[12], v[13], v[14]],
                rot_deg: cuat_a_euler(q),
                scale: escala,
            }
        } else {
            Transform {
                pos: v3("translation", [0.0; 3]),
                rot_deg: rot,
                scale: v3("scale", [1.0; 3]),
            }
        };
        let mut objeto = Objeto {
            id: id_de(i, n),
            nombre: n["name"].as_str().unwrap_or("").into(),
            padre: padre_de.get(&i).map(|p| id_de(*p, &nodos[*p])),
            geometria: None,
            material: Material::default(),
            transform: transform_nodo,
            claves: vec![],
            visible: true,
            proyecta_sombra: true,
            recibe_sombra: true,
        };
        let mut extras: Vec<Objeto> = Vec::new();
        if let Some(mesh) = n["mesh"].as_u64() {
          let primitivas = doc["meshes"][mesh as usize]["primitives"]
              .as_array()
              .cloned()
              .unwrap_or_default();
          if primitivas.len() > 1 {
              inv.transforma.push(format!(
                  "nodo {i}: malla con {} primitivas; cada una entra como objeto hijo con su material",
                  primitivas.len()
              ));
          }
          for (pi, prim) in primitivas.iter().enumerate() {
            let destino: &mut Objeto = if pi == 0 {
                &mut objeto
            } else {
                extras.push(Objeto {
                    id: format!("{}:p{pi}", objeto.id),
                    nombre: objeto.nombre.clone(),
                    padre: Some(objeto.id.clone()),
                    geometria: None,
                    material: Material::default(),
                    transform: Transform::default(),
                    claves: vec![],
                    visible: true,
                    proyecta_sombra: true,
                    recibe_sombra: true,
                });
                extras.last_mut().unwrap()
            };
            if prim.get("targets").is_some() {
                inv.abstiene.push(format!(
                    "nodo {i} primitiva {pi}: morph targets no entran; la malla base sí, declarada"
                ));
            }
            for atributo in prim["attributes"].as_object().map(|o| o.keys().collect::<Vec<_>>()).unwrap_or_default() {
                if !matches!(atributo.as_str(), "POSITION" | "NORMAL" | "TEXCOORD_0" | "TANGENT") {
                    inv.abstiene.push(format!(
                        "nodo {i} primitiva {pi}: atributo {atributo} sin equivalente, declarado"
                    ));
                }
            }
            let pos = leer(prim["attributes"]["POSITION"].as_u64().unwrap_or(0) as usize)?;
            let nor = prim["attributes"]["NORMAL"]
                .as_u64()
                .map(|a| leer(a as usize))
                .transpose()?
                .unwrap_or_default();
            let uvv = prim["attributes"]["TEXCOORD_0"]
                .as_u64()
                .map(|a| leer(a as usize))
                .transpose()?
                .unwrap_or_default();
            let posiciones: Vec<[f64; 3]> =
                pos.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
            // Índices: sin accessor, secuenciales (glTF); mode
            // strip/fan se convierte a triángulos exacto.
            let secuencia: Vec<u32> = match prim["indices"].as_u64() {
                Some(a) => leer(a as usize)?.iter().map(|v| *v as u32).collect(),
                None => (0..posiciones.len() as u32).collect(),
            };
            let mode = prim["mode"].as_u64().unwrap_or(4);
            let indices: Vec<[u32; 3]> = match mode {
                4 => secuencia
                    .chunks_exact(3)
                    .map(|c| [c[0], c[1], c[2]])
                    .collect(),
                5 => secuencia
                    .windows(3)
                    .enumerate()
                    .map(|(k, c)| {
                        if k % 2 == 0 {
                            [c[0], c[1], c[2]]
                        } else {
                            [c[1], c[0], c[2]]
                        }
                    })
                    .collect(),
                6 => (1..secuencia.len().saturating_sub(1))
                    .map(|k| [secuencia[0], secuencia[k], secuencia[k + 1]])
                    .collect(),
                otro => {
                    inv.abstiene.push(format!(
                        "nodo {i} primitiva {pi}: mode {otro} (puntos/líneas) sin equivalente de malla, declarado"
                    ));
                    Vec::new()
                }
            };
            let normales: Vec<[f64; 3]> = if nor.len() == pos.len() && !nor.is_empty() {
                nor.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect()
            } else {
                // Sin NORMAL: normales suaves por área, declaradas.
                let mut acum = vec![[0.0f64; 3]; posiciones.len()];
                for tri in &indices {
                    let (a, b, c) = (
                        posiciones[tri[0] as usize],
                        posiciones[tri[1] as usize],
                        posiciones[tri[2] as usize],
                    );
                    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                    let nrm = [
                        u[1] * v[2] - u[2] * v[1],
                        u[2] * v[0] - u[0] * v[2],
                        u[0] * v[1] - u[1] * v[0],
                    ];
                    for &idx in tri {
                        for k in 0..3 {
                            acum[idx as usize][k] += nrm[k];
                        }
                    }
                }
                inv.transforma.push(format!(
                    "nodo {i} primitiva {pi}: sin NORMAL; normales suaves calculadas por área, declarado"
                ));
                acum.iter()
                    .map(|nrm| {
                        let len = (nrm[0].powi(2) + nrm[1].powi(2) + nrm[2].powi(2)).sqrt();
                        if len > 1e-12 {
                            [nrm[0] / len, nrm[1] / len, nrm[2] / len]
                        } else {
                            [0.0, 1.0, 0.0]
                        }
                    })
                    .collect()
            };
            let uv: Vec<[f64; 2]> = uvv.chunks_exact(2).map(|c| [c[0], c[1]]).collect();
            inv.conserva.push(format!(
                "nodo «{}»: {} triángulos con posiciones/normales/UV",
                destino.id,
                indices.len()
            ));
            let sin_uv = uv.is_empty();
            if !indices.is_empty() {
                destino.geometria = Some(Geometria::Malla {
                    posiciones,
                    normales,
                    uv,
                    indices,
                });
            }
            if let Some(mat) = prim["material"].as_u64() {
                let m = &doc["materials"][mat as usize];
                let pbr = &m["pbrMetallicRoughness"];
                if let Some(f) = pbr["baseColorFactor"].as_array() {
                    destino.material.base = [
                        srgb_a_lineal(f[0].as_f64().unwrap_or(1.0) as f32),
                        srgb_a_lineal(f[1].as_f64().unwrap_or(1.0) as f32),
                        srgb_a_lineal(f[2].as_f64().unwrap_or(1.0) as f32),
                    ];
                    destino.material.opacidad = f[3].as_f64().unwrap_or(1.0) as f32;
                }
                destino.material.metalness = pbr["metallicFactor"].as_f64().unwrap_or(0.0) as f32;
                destino.material.roughness = pbr["roughnessFactor"].as_f64().unwrap_or(0.5) as f32;
                if let Some(e) = m["emissiveFactor"].as_array() {
                    destino.material.emisivo = [
                        e[0].as_f64().unwrap_or(0.0) as f32,
                        e[1].as_f64().unwrap_or(0.0) as f32,
                        e[2].as_f64().unwrap_or(0.0) as f32,
                    ];
                }
                destino.material.doble_cara = m["doubleSided"].as_bool().unwrap_or(false);
                inv.conserva.push(format!(
                    "material de «{}»: PBR metálico-rugoso exacto",
                    destino.id
                ));
                // Textura de color base y demás ranuras: la primera
                // entra; el resto se abstiene nombrado.
                if pbr["baseColorTexture"].is_object() {
                    if sin_uv {
                        inv.abstiene.push(format!(
                            "textura de «{}»: la malla no trae TEXCOORD_0 y no se muestrea en silencio, declarado",
                            destino.id
                        ));
                    } else if let Some((textura, imagen)) = importar_textura_gltf(
                        &doc,
                        &buffer,
                        &pbr["baseColorTexture"],
                        &destino.id.clone(),
                        "textura",
                        &mut inv,
                    )? {
                        destino.material.textura = Some(textura);
                        imagenes_usadas.insert(imagen);
                    }
                }
                // Relieve: misma ruta embebida que el color base,
                // con su fuerza (scale). Fuerza fuera de cotas o
                // malla sin UV: abstención nombrada, no entra a
                // medias ni se recorta en silencio.
                if m["normalTexture"].is_object() {
                    let fuerza = m["normalTexture"]["scale"].as_f64().unwrap_or(1.0);
                    if sin_uv {
                        inv.abstiene.push(format!(
                            "relieve de «{}»: la malla no trae TEXCOORD_0 y no se muestrea en silencio, declarado",
                            destino.id
                        ));
                    } else if !fuerza.is_finite() || !(0.0..=8.0).contains(&fuerza) {
                        inv.abstiene.push(format!(
                            "relieve de «{}»: fuerza (scale) {fuerza} fuera de cotas 0..=8, declarado; el resto del material sí entra",
                            destino.id
                        ));
                    } else if let Some((textura, imagen)) = importar_textura_gltf(
                        &doc,
                        &buffer,
                        &m["normalTexture"],
                        &destino.id.clone(),
                        "relieve",
                        &mut inv,
                    )? {
                        destino.material.textura_normal = Some(textura);
                        destino.material.fuerza_normal = fuerza as f32;
                        imagenes_usadas.insert(imagen);
                        inv.conserva.push(format!(
                            "relieve de «{}»: fuerza {fuerza} exacta (normalTexture)",
                            destino.id
                        ));
                    }
                }
                for (ranura, donde) in [
                    ("metallicRoughnessTexture", pbr),
                    ("occlusionTexture", m),
                    ("emissiveTexture", m),
                ] {
                    if donde[ranura].is_object() {
                        inv.abstiene.push(format!(
                            "material de «{}»: {ranura} no entra todavía (color base y relieve sí), declarado",
                            destino.id
                        ));
                    }
                }
                match m["alphaMode"].as_str() {
                    Some("MASK") => inv.abstiene.push(format!(
                        "material de «{}»: alphaMode MASK (corte por alfa {}) entra como mezcla, declarado",
                        destino.id,
                        m["alphaCutoff"].as_f64().unwrap_or(0.5)
                    )),
                    Some("BLEND") | Some("OPAQUE") | None => {}
                    Some(otro) => inv.abstiene.push(format!(
                        "material de «{}»: alphaMode {otro} desconocido, declarado",
                        destino.id
                    )),
                }
            }
        }
        }
        objetos.push(objeto);
        objetos.extend(extras);
    }
    if let Some(imagenes) = doc["images"].as_array() {
        for (i, imagen) in imagenes.iter().enumerate() {
            if !imagenes_usadas.contains(&i) {
                inv.abstiene.push(format!(
                    "imagen «{}» del glTF no la usa ninguna ranura importada: no entra, declarado",
                    imagen["name"].as_str().unwrap_or("sin nombre")
                ));
            }
        }
    }
    // Animación TRS lineal/hold.
    if let Some(anims) = doc["animations"].as_array() {
        for anim in anims {
            let samplers = anim["samplers"].as_array().cloned().unwrap_or_default();
            let mut por_nodo: BTreeMap<usize, BTreeMap<String, (Vec<f64>, Vec<f64>, bool)>> =
                BTreeMap::new();
            for canal in anim["channels"].as_array().cloned().unwrap_or_default() {
                let s = &samplers[canal["sampler"].as_u64().unwrap_or(0) as usize];
                let interp = s["interpolation"].as_str().unwrap_or("LINEAR");
                if interp == "CUBICSPLINE" {
                    inv.abstiene.push(
                        "canal de animación CUBICSPLINE no entra; lineal/hold sí, declarado".into(),
                    );
                    continue;
                }
                let nodo = canal["target"]["node"].as_u64().unwrap_or(0) as usize;
                let path = canal["target"]["path"].as_str().unwrap_or("").to_string();
                let tiempos = leer(s["input"].as_u64().unwrap_or(0) as usize)?;
                let valores = leer(s["output"].as_u64().unwrap_or(0) as usize)?;
                por_nodo
                    .entry(nodo)
                    .or_default()
                    .insert(path, (tiempos, valores, interp == "STEP"));
            }
            for (nodo, canales) in por_nodo {
                let Some((tiempos, _, hold)) = canales.values().next() else {
                    continue;
                };
                let mut claves = Vec::new();
                for (k, t) in tiempos.iter().enumerate() {
                    let frame = (t * fps).round();
                    if (frame / fps - t).abs() > 0.5 / fps {
                        return Err(err(
                            "glTF: clave de animación fuera de la rejilla de frames; no se redondea en silencio",
                        ));
                    }
                    let mut clave = scene3d::ClaveObjeto {
                        frame: frame as u64,
                        pos: objetos[mapa_nodo_objeto[nodo]].transform.pos,
                        rot_deg: objetos[mapa_nodo_objeto[nodo]].transform.rot_deg,
                        scale: objetos[mapa_nodo_objeto[nodo]].transform.scale,
                        bezier: [0.0, 0.0, 1.0, 1.0],
                        modo: if *hold {
                            scene3d::Interpolacion::Hold
                        } else {
                            scene3d::Interpolacion::Lineal
                        },
                    };
                    for (path, (_, valores, _)) in &canales {
                        match path.as_str() {
                            "translation" => {
                                clave.pos = [valores[k * 3], valores[k * 3 + 1], valores[k * 3 + 2]]
                            }
                            "scale" => {
                                clave.scale =
                                    [valores[k * 3], valores[k * 3 + 1], valores[k * 3 + 2]]
                            }
                            "rotation" => {
                                clave.rot_deg = cuat_a_euler([
                                    valores[k * 4],
                                    valores[k * 4 + 1],
                                    valores[k * 4 + 2],
                                    valores[k * 4 + 3],
                                ])
                            }
                            otro => {
                                inv.abstiene.push(format!(
                                    "canal de animación «{otro}» sin equivalente, declarado"
                                ));
                            }
                        }
                    }
                    claves.push(clave);
                }
                inv.conserva.push(format!(
                    "animación de «{}»: {} claves TRS",
                    objetos[mapa_nodo_objeto[nodo]].id,
                    claves.len()
                ));
                objetos[mapa_nodo_objeto[nodo]].claves = claves;
            }
        }
    }
    inv.transforma
        .push("rotación cuaternión glTF → Euler XYZ de la escena (ida y vuelta medida)".into());
    Ok((objetos, inv.firmar()?))
}

// ------------------------------------------------- After Effects abierto
/// JSON de keyframes/expresiones (esquema propio versionado, el que
/// un script de AE puede emitir): capas sólido con claves de
/// opacidad y expresión opcional mapeada.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CapaAe {
    pub nombre: String,
    pub inicio: u64,
    pub fin: u64,
    pub color_rgb_milli: [u16; 3],
    #[serde(default = "blend_normal")]
    pub blend: String,
    pub opacidad_claves: Vec<panel::ClaveMilli>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expresion_opacidad: Option<String>,
}
fn blend_normal() -> String {
    "normal".into()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DocumentoAe {
    pub version: u32,
    pub capas: Vec<CapaAe>,
}

/// Mapeo de expresiones AE → expresión segura del panel. Solo el
/// subconjunto exacto; el resto se abstiene nombrando la expresión.
pub fn mapear_expresion_ae(expr: &str) -> std::result::Result<String, String> {
    let e = expr.trim().trim_end_matches(';').trim();
    if e.contains("value")
        || e.contains("thisComp.layer")
        || e.contains("thisLayer")
        || e.contains("random")
        || e.contains("loopIn")
        || e.contains("loopOut")
        || e.contains("seedRandom")
        || e.contains("posterizeTime")
    {
        return Err(format!(
            "expresión AE «{expr}»: referencias entre capas/value/aleatorio/loop sin mapeo exacto (solo el pick-whip de opacidad thisComp.layer(\"Nombre\").transform.opacity entra como enlace), declarado"
        ));
    }
    let candidata = transformar_ae(e).ok_or_else(|| {
        format!("expresión AE «{expr}» sin mapeo exacto al lenguaje seguro del panel, declarada")
    })?;
    match panel::compilar_expresion(&candidata) {
        Ok(_) => Ok(candidata),
        Err(_) => Err(format!(
            "expresión AE «{expr}» sin mapeo exacto al lenguaje seguro del panel, declarada"
        )),
    }
}

/// Argumentos de una llamada AE separados por comas de nivel
/// superior; None si los paréntesis no cierran.
fn argumentos_ae(inner: &str) -> Option<Vec<String>> {
    let mut args = Vec::new();
    let mut nivel = 0i32;
    let mut actual = String::new();
    for c in inner.chars() {
        match c {
            '(' => {
                nivel += 1;
                actual.push(c);
            }
            ')' => {
                nivel -= 1;
                if nivel < 0 {
                    return None;
                }
                actual.push(c);
            }
            ',' if nivel == 0 => {
                args.push(actual.trim().to_string());
                actual = String::new();
            }
            _ => actual.push(c),
        }
    }
    if nivel != 0 {
        return None;
    }
    if !actual.trim().is_empty() || !args.is_empty() {
        args.push(actual.trim().to_string());
    }
    Some(args)
}

/// Transformación sintáctica AE → panel solo donde es exacta:
/// time→t, Math.*→función del panel, Math.PI→pi,
/// linear/ease de 5 argumentos → lerp+clamp/smoothstep,
/// degreesToRadians/radiansToDegrees, timeToFrames/framesToTime
/// (el panel vive a 30 fps: t = frame/30),
/// thisComp.frameDuration→1/30, thisComp.duration→dur/30 y
/// wiggle(freq, amp) → 0.5 + wiggle(freq, amp, 7) declarado.
fn transformar_ae(e: &str) -> Option<String> {
    let e = e.trim();
    // Llamada completa nombre(args) con paréntesis equilibrados.
    let llamada = |nombre: &str| -> Option<Vec<String>> {
        let inner = e.strip_prefix(nombre)?.strip_prefix('(')?.strip_suffix(')')?;
        // El cierre debe ser el de la llamada, no uno interior.
        let mut nivel = 0i32;
        for (i, c) in inner.char_indices() {
            match c {
                '(' => nivel += 1,
                ')' => {
                    nivel -= 1;
                    if nivel < 0 || (nivel == 0 && i + 1 < inner.len()) {
                        return None;
                    }
                }
                _ => {}
            }
        }
        argumentos_ae(inner)
    };
    let args_transformados = |args: &[String]| -> Option<Vec<String>> {
        args.iter().map(|a| transformar_ae(a)).collect()
    };
    if let Some(args) = llamada("wiggle") {
        if args.len() == 2 {
            let a = args_transformados(&args)?;
            return Some(format!("0.5 + wiggle({}, {}, 7)", a[0], a[1]));
        }
        return None;
    }
    if let Some(args) = llamada("linear") {
        if args.len() == 5 {
            let a = args_transformados(&args)?;
            return Some(format!(
                "lerp({}, {}, clamp(({} - ({})) / (({}) - ({})), 0, 1))",
                a[3], a[4], a[0], a[1], a[2], a[1]
            ));
        }
        return None;
    }
    if let Some(args) = llamada("ease") {
        if args.len() == 5 {
            // ease AE = Hermite cúbica con tangentes cero =
            // smoothstep del panel, solo con tMin < tMax.
            if let (Ok(min), Ok(max)) = (args[1].parse::<f64>(), args[2].parse::<f64>()) {
                if min >= max {
                    return None;
                }
            }
            let a = args_transformados(&args)?;
            return Some(format!(
                "lerp({}, {}, smoothstep({}, {}, {}))",
                a[3], a[4], a[1], a[2], a[0]
            ));
        }
        return None;
    }
    if let Some(args) = llamada("degreesToRadians") {
        if args.len() == 1 {
            let a = args_transformados(&args)?;
            return Some(format!("(({} * pi) / 180)", a[0]));
        }
        return None;
    }
    if let Some(args) = llamada("radiansToDegrees") {
        if args.len() == 1 {
            let a = args_transformados(&args)?;
            return Some(format!("(({} * 180) / pi)", a[0]));
        }
        return None;
    }
    if let Some(args) = llamada("timeToFrames") {
        return match args.len() {
            0 => Some("frame".into()),
            1 if args[0] == "time" => Some("frame".into()),
            1 => Some(format!("({} * 30)", transformar_ae(&args[0])?)),
            _ => None,
        };
    }
    if let Some(args) = llamada("framesToTime") {
        return match args.len() {
            1 => Some(format!("({} / 30)", transformar_ae(&args[0])?)),
            _ => None,
        };
    }
    // Resto: sustituciones por token, sin tocar identificadores
    // que contengan el nombre (p. ej. `timeout` no es `time`).
    let mut out = String::new();
    let bytes = e.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let ini = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.') {
                i += 1;
            }
            let token = &e[ini..i];
            // Llamadas AE especiales también dentro de una
            // expresión mayor: se reescribe la llamada completa.
            if matches!(
                token,
                "wiggle"
                    | "linear"
                    | "ease"
                    | "degreesToRadians"
                    | "radiansToDegrees"
                    | "timeToFrames"
                    | "framesToTime"
            ) && bytes.get(i) == Some(&b'(')
            {
                let mut nivel = 0i32;
                let mut j = i;
                while j < bytes.len() {
                    match bytes[j] {
                        b'(' => nivel += 1,
                        b')' => {
                            nivel -= 1;
                            if nivel == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
                if j >= bytes.len() {
                    return None;
                }
                out.push_str(&transformar_ae(&e[ini..=j])?);
                i = j + 1;
                continue;
            }
            out.push_str(match token {
                "time" => "t",
                "Math.PI" => "pi",
                "Math.sin" => "sin",
                "Math.cos" => "cos",
                "Math.abs" => "abs",
                "Math.sqrt" => "sqrt",
                "Math.min" => "min",
                "Math.max" => "max",
                "thisComp.frameDuration" => "(1 / 30)",
                "thisComp.duration" => "(dur / 30)",
                otro => otro,
            });
        } else {
            out.push(bytes[i] as char);
            i += 1;
        }
    }
    Some(out)
}


/// Pick-whip AE de opacidad: `thisComp.layer("Nombre").transform.opacity`
/// (o `.opacity`, comillas simples o dobles) → nombre de la capa
/// origen. Cualquier otra referencia entre capas no mapea.
fn pick_whip_ae(expr: &str) -> Option<String> {
    let e = expr.trim().trim_end_matches(';').trim();
    let resto = e.strip_prefix("thisComp.layer(")?;
    let (comilla, resto) = resto.split_at(1);
    if comilla != "\"" && comilla != "'" {
        return None;
    }
    let (nombre, resto) = resto.split_once(comilla)?;
    if nombre.is_empty() || nombre.chars().count() > 80 {
        return None;
    }
    let resto = resto.strip_prefix(')')?;
    if resto == ".transform.opacity" || resto == ".opacity" {
        Some(nombre.to_string())
    } else {
        None
    }
}

/// Importa el JSON AE como sólidos/expresiones del panel con
/// inventario. El pick-whip de opacidad entre capas entra como
/// enlace del panel; la expresión no mapeable no se pierde en
/// silencio: queda en abstiene y la capa entra sin ella solo si el
/// inventario firmado se aprueba.
pub fn importar_ae_json(texto: &str) -> Result<(Vec<commands::Edit>, Inventario)> {
    if texto.len() > 1024 * 1024 {
        return Err(err("JSON AE: presupuesto 1 MiB"));
    }
    let doc: DocumentoAe = serde_json::from_str(texto)?;
    if doc.version != 1 || doc.capas.is_empty() || doc.capas.len() > 64 {
        return Err(err("JSON AE: versión o número de capas fuera de cotas"));
    }
    let mut inv = Inventario::default();
    let mut ops = Vec::new();
    for (i, capa) in doc.capas.iter().enumerate() {
        let solido = panel::Solido {
            start: capa.inicio,
            end: capa.fin,
            rgb_milli: capa.color_rgb_milli,
            blend: capa.blend.clone(),
            easing: "suave".into(),
            opacity_keys: capa.opacidad_claves.clone(),
        };
        ops.push(panel::op_solido(
            &format!("ae:{}:{}", capa.nombre, i),
            &solido,
        )?);
        inv.conserva.push(format!(
            "capa «{}»: sólido {}..{} con {} claves de opacidad exactas",
            capa.nombre,
            capa.inicio,
            capa.fin,
            capa.opacidad_claves.len()
        ));
        inv.transforma.push(format!(
            "capa «{}»: easing de claves → suave del panel (el JSON abierto no trae influencia AE)",
            capa.nombre
        ));
        if let Some(expr) = &capa.expresion_opacidad {
            if let Some(nombre_origen) = pick_whip_ae(expr) {
                // Origen único por nombre; ambiguo o ausente se
                // abstiene nombrado, no se enlaza a otra capa.
                let origenes: Vec<usize> = doc
                    .capas
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.nombre == nombre_origen)
                    .map(|(j, _)| j)
                    .collect();
                match origenes.as_slice() {
                    [j] if *j != i => {
                        let pieza = panel::PiezaExpresion {
                            start: capa.inicio,
                            end: capa.fin,
                            forma: panel::FormaBase {
                                shape: douno_motion_graphics::Shape::RoundedRect { radius: 0.0 },
                                paint: douno_motion_graphics::Paint::Solid {
                                    rgb: capa.color_rgb_milli.map(|v| v as f32 / 1000.0),
                                },
                                x_milli: 0,
                                y_milli: 0,
                                width_milli: 4000,
                                height_milli: 4000,
                                rotation_milli: 0,
                                opacity_milli: 500,
                                blend: capa.blend.clone(),
                            },
                            expresion: None,
                            enlace: Some(panel::EnlacePickWhip {
                                parametro: "opacity".into(),
                                registro_origen: format!("ae:{nombre_origen}:{j}"),
                                parametro_origen: "opacity".into(),
                                factor_milli: 1000,
                                desplazamiento_milli: 0,
                                rango_milli: [0, 1000],
                            }),
                        };
                        ops.push(panel::op_pick_whip(
                            &format!("ae-enlace:{}:{}", capa.nombre, i),
                            &pieza,
                        )?);
                        inv.transforma.push(format!(
                            "enlace de «{}»: opacidad sigue a la de «{nombre_origen}» (pick-whip AE, misma escala normalizada del JSON abierto)",
                            capa.nombre
                        ));
                    }
                    _ => inv.abstiene.push(format!(
                        "enlace de «{}»: la capa origen «{nombre_origen}» no existe o es ambigua en el JSON, declarado",
                        capa.nombre
                    )),
                }
                continue;
            }
            match mapear_expresion_ae(expr) {
                Ok(mapeada) => {
                    let pieza = panel::PiezaExpresion {
                        start: capa.inicio,
                        end: capa.fin,
                        forma: panel::FormaBase {
                            shape: douno_motion_graphics::Shape::RoundedRect { radius: 0.0 },
                            paint: douno_motion_graphics::Paint::Solid {
                                rgb: capa.color_rgb_milli.map(|v| v as f32 / 1000.0),
                            },
                            x_milli: 0,
                            y_milli: 0,
                            width_milli: 4000,
                            height_milli: 4000,
                            rotation_milli: 0,
                            opacity_milli: 500,
                            blend: capa.blend.clone(),
                        },
                        expresion: Some(panel::ExpresionCapa {
                            parametro: "opacity".into(),
                            expresion: mapeada.clone(),
                            rango_milli: [0, 1000],
                        }),
                        enlace: None,
                    };
                    ops.push(panel::op_expresion(
                        &format!("ae-expr:{}:{}", capa.nombre, i),
                        &pieza,
                    )?);
                    inv.transforma.push(format!(
                        "expresión de «{}»: «{expr}» → «{mapeada}» (mapeo documentado)",
                        capa.nombre
                    ));
                }
                Err(motivo) => inv.abstiene.push(motivo),
            }
        }
    }
    Ok((ops, inv.firmar()?))
}

/// Exporta sólidos del journal al JSON AE abierto.
pub fn exportar_ae_json(registros: &[primitivas::Registro]) -> Result<(String, Inventario)> {
    let mut inv = Inventario::default();
    let mut capas = Vec::new();
    for r in registros.iter().filter(|r| r.enabled) {
        match r.clase.as_str() {
            "solid" => {
                let s: panel::Solido = serde_json::from_value(r.payload.clone())?;
                capas.push(CapaAe {
                    nombre: r.id.clone(),
                    inicio: s.start,
                    fin: s.end,
                    color_rgb_milli: s.rgb_milli,
                    blend: s.blend.clone(),
                    opacidad_claves: s.opacity_keys.clone(),
                    expresion_opacidad: None,
                });
                inv.conserva
                    .push(format!("sólido «{}» con claves exactas", r.id));
                if s.easing != "suave" {
                    inv.transforma.push(format!(
                        "sólido «{}»: easing {} no viaja en el JSON abierto",
                        r.id, s.easing
                    ));
                }
            }
            otra => inv.abstiene.push(format!(
                "«{}» ({otra}) no viaja en el JSON AE de sólidos; usa la plantilla firmada de la pila para todo el montaje",
                r.id
            )),
        }
    }
    if capas.is_empty() {
        return Err(err("JSON AE: no hay sólidos que exportar"));
    }
    let doc = DocumentoAe { version: 1, capas };
    Ok((serde_json::to_string_pretty(&doc)?, inv.firmar()?))
}

/// LUT `.cube` ida y vuelta exacta (parser/escritor existentes),
/// con inventario.
pub fn lut_cube_ida_y_vuelta(texto: &str) -> Result<(String, Inventario)> {
    let lut = douno_color::advanced::Lut3d::parse(texto).map_err(err)?;
    let salida = lut.to_cube();
    let vuelta = douno_color::advanced::Lut3d::parse(&salida).map_err(err)?;
    if vuelta.size != lut.size || vuelta.data != lut.data {
        return Err(err("LUT .cube: la ida y vuelta no fue exacta"));
    }
    let mut inv = Inventario::default();
    inv.conserva.push(format!(
        "LUT {}³ con dominio exacto, ida y vuelta bit a bit",
        lut.size
    ));
    Ok((salida, inv.firmar()?))
}

#[cfg(test)]
mod tests_abstencion_alcance {
    use super::*;

    #[test]
    fn abstencion_nombrada_y_rutas_abiertas() {
        // Con ruta nativa e inventario: no abstienen aquí.
        for nombre in ["proyecto.aep", "preset.ffx", "escena.blend", "malla.obj", "escena.gltf"] {
            assert!(abstencion_formato(nombre).is_none(), "{nombre}");
        }
        // Línea de tiempo ajena: nombrada con su ruta alternativa.
        let aaf = abstencion_formato("montaje.aaf").unwrap();
        assert!(aaf.contains("semantica_aaf"), "{aaf}");
        let fcpxml = abstencion_formato("montaje.fcpxml").unwrap();
        assert!(fcpxml.contains("leer_fcpxml"), "{fcpxml}");
        assert!(abstencion_formato("proyecto.prproj").is_some());
        assert!(abstencion_formato("proyecto.drp").is_some());
        // importar_forma propaga la abstención, no un genérico.
        let err = importar_forma("montaje.aaf", b"").unwrap_err().to_string();
        assert!(err.contains("AAF"), "{err}");
    }

    #[test]
    fn alcance_declara_los_seis_formatos() {
        let alcance = alcance_interop();
        assert_eq!(alcance.len(), 6);
        for (formato, conserva, abstiene) in &alcance {
            assert!(!conserva.is_empty() && !abstiene.is_empty(), "{formato}");
        }
        assert!(alcance.iter().any(|(f, _, _)| *f == ".aaf"));
        assert!(alcance.iter().any(|(f, _, _)| *f == ".fcpxml"));
    }
}
