//! Interop sin pérdida silenciosa (bloque final 2026-12-28).
//!
//! Blender por formatos abiertos (OBJ+MTL con inventario, glTF 2.0
//! ida/vuelta en el subconjunto declarado) y After Effects por
//! formatos abiertos (JSON de keyframes/expresiones con mapeo
//! documentado, LUT `.cube`, plantilla firmada de la pila). Todo
//! importar/exportar produce primero un inventario
//! conserva/transforma/abstiene firmado por digest: la persona
//! aprueba el inventario exacto o no se toca el journal. `.aep`,
//! `.ffx` y `.blend` son abstención declarada con la ruta abierta.

use super::{Result, commands, err, key, panel, panel3d, primitivas};
use douno_linear_render::scene3d::{
    self, EnvolturaTextura, Escena, Geometria, Material, Objeto, TexturaImagen, Transform,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Inventario {
    pub conserva: Vec<String>,
    pub transforma: Vec<String>,
    pub abstiene: Vec<String>,
    pub digest: String,
}

impl Inventario {
    fn firmar(mut self) -> Result<Self> {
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

/// Formatos propietarios sin ruta abierta: abstención declarada en
/// la superficie, con la alternativa, antes de intentar nada.
pub fn abstencion_formato(nombre: &str) -> Option<String> {
    let n = nombre.to_lowercase();
    if n.ends_with(".aep") || n.ends_with(".ffx") {
        Some(
            "After Effects .aep/.ffx es binario propietario y no se abre aquí; exporta desde AE el JSON de keyframes/expresiones, la LUT .cube o la plantilla, y entra por la ruta abierta con inventario"
                .into(),
        )
    } else if n.ends_with(".blend") {
        Some(
            ".blend es el formato interno de Blender y no se lee ni se escribe; exporta OBJ+MTL o glTF desde Blender y entra por la ruta abierta con inventario"
                .into(),
        )
    } else {
        None
    }
}

// ------------------------------------------------------------ OBJ+MTL
#[derive(Default, Clone)]
struct MaterialMtl {
    kd: Option<[f32; 3]>,
    ns: Option<f32>,
    opacidad: Option<f32>,
    ke: Option<[f32; 3]>,
    textura: Option<String>,
    otros: Vec<String>,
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
                    "map_Kd" | "map_Ks" | "map_Bump" | "bump" | "norm" => {
                        m.textura = Some(format!("{clave} {}", p.get(1).copied().unwrap_or("")));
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
                    if let Some(t) = &m.textura {
                        inv.abstiene.push(format!(
                            "material «{mn}»: textura {t} citada en el MTL pero la imagen no se entregó con el OBJ; entrégala en PNG o por glTF embebido y se muestrea en el material; el color difuso sí entra"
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
    let (objetos, inv) = importar_obj_mtl(obj, mtl)?;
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
        if let Some(t) = &o.material.textura {
            inv.abstiene.push(format!(
                "material de «{nombre}»: textura «{}» {}×{} no viaja en OBJ+MTL (sería un archivo suelto); expórtala por glTF embebido, declarado",
                t.nombre, t.ancho, t.alto
            ));
        }
    }
    inv.transforma
        .push("rugosidad → Ns con la inversa de la aproximación declarada".into());
    Ok((obj, mtl, inv.firmar()?))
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
// Códec PNG de texturas sin dependencias: encoder RGBA8 con zlib
// stored (píxeles exactos, determinista) y decoder con inflate
// completo (bloques stored/fijos/dinámicos, los cinco filtros,
// gris/RGB/paleta/gris+alfa/RGBA a 8 y 16 bit, tRNS). Entrelazado
// Adam7 se abstiene nombrado. Es el puente de imagen de glTF: un
// PNG comprimido de Blender entra de verdad, no de mentira.
fn crc32_png(datos: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in datos {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (0u32).wrapping_sub(crc & 1));
        }
    }
    !crc
}
fn adler32_png(datos: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in datos {
        a = (a + u32::from(x)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

pub fn png_codificar_rgba(ancho: u32, alto: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    if ancho == 0 || alto == 0 || rgba.len() != ancho as usize * alto as usize * 4 {
        return Err(err("PNG textura: RGBA que no casa con ancho×alto×4"));
    }
    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let chunk = |out: &mut Vec<u8>, tipo: &[u8; 4], datos: &[u8]| {
        out.extend_from_slice(&(datos.len() as u32).to_be_bytes());
        out.extend_from_slice(tipo);
        out.extend_from_slice(datos);
        let mut crc_datos = Vec::with_capacity(4 + datos.len());
        crc_datos.extend_from_slice(tipo);
        crc_datos.extend_from_slice(datos);
        out.extend_from_slice(&crc32_png(&crc_datos).to_be_bytes());
    };
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&ancho.to_be_bytes());
    ihdr.extend_from_slice(&alto.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    let fila = ancho as usize * 4;
    let mut crudo = Vec::with_capacity((fila + 1) * alto as usize);
    for y in 0..alto as usize {
        crudo.push(0);
        crudo.extend_from_slice(&rgba[y * fila..(y + 1) * fila]);
    }
    let mut zlib = vec![0x78, 0x01];
    let mut resto = &crudo[..];
    loop {
        let n = resto.len().min(65_535);
        zlib.push(u8::from(n == resto.len()));
        zlib.extend_from_slice(&(n as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(n as u16)).to_le_bytes());
        zlib.extend_from_slice(&resto[..n]);
        resto = &resto[n..];
        if resto.is_empty() {
            break;
        }
    }
    zlib.extend_from_slice(&adler32_png(&crudo).to_be_bytes());
    chunk(&mut out, b"IDAT", &zlib);
    chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

struct LectorBits<'a> {
    datos: &'a [u8],
    pos: usize,
    bit: u32,
}
impl LectorBits<'_> {
    fn bits(&mut self, n: u32) -> Result<u32> {
        let mut v = 0u32;
        for i in 0..n {
            if self.pos >= self.datos.len() {
                return Err(err("PNG textura: DEFLATE truncado"));
            }
            v |= u32::from((self.datos[self.pos] >> self.bit) & 1) << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.pos += 1;
            }
        }
        Ok(v)
    }
    fn alinear(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.pos += 1;
        }
    }
}

struct Huffman {
    conteos: [u16; 16],
    simbolos: Vec<u16>,
}
impl Huffman {
    fn nuevo(longitudes: &[u8]) -> Result<Self> {
        let mut conteos = [0u16; 16];
        for &l in longitudes {
            if l > 15 {
                return Err(err("PNG textura: longitud Huffman inválida"));
            }
            conteos[l as usize] += 1;
        }
        conteos[0] = 0;
        // Sobredeterminado = corrupto; incompleto solo se tolera con
        // un único símbolo (caso de distancias de un solo código).
        let mut libre = 1i32;
        for &cuenta in &conteos[1..16] {
            libre <<= 1;
            libre -= i32::from(cuenta);
            if libre < 0 {
                return Err(err("PNG textura: código Huffman sobredeterminado"));
            }
        }
        let mut desplazamientos = [0usize; 16];
        for len in 1..15 {
            desplazamientos[len + 1] = desplazamientos[len] + conteos[len] as usize;
        }
        let total: usize = conteos.iter().map(|c| *c as usize).sum();
        let mut simbolos = vec![0u16; total];
        for (simbolo, &l) in longitudes.iter().enumerate() {
            if l != 0 {
                simbolos[desplazamientos[l as usize]] = simbolo as u16;
                desplazamientos[l as usize] += 1;
            }
        }
        Ok(Self { conteos, simbolos })
    }
    fn decodificar(&self, lector: &mut LectorBits) -> Result<u16> {
        // Algoritmo canónico de puff (zlib): código acumulado por
        // longitud creciente.
        let (mut codigo, mut primero, mut indice) = (0i32, 0i32, 0usize);
        for len in 1..16 {
            codigo |= lector.bits(1)? as i32;
            let cuenta = i32::from(self.conteos[len]);
            if codigo - primero < cuenta {
                return self
                    .simbolos
                    .get(indice + (codigo - primero) as usize)
                    .copied()
                    .ok_or_else(|| err("PNG textura: símbolo Huffman fuera de tabla"));
            }
            indice += cuenta as usize;
            primero = (primero + cuenta) << 1;
            codigo <<= 1;
        }
        Err(err("PNG textura: código Huffman inválido"))
    }
}

const LONG_BASE: [usize; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LONG_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

fn inflar(zlib: &[u8], esperado: usize) -> Result<Vec<u8>> {
    if zlib.len() < 6
        || zlib[0] & 0x0F != 8
        || (u16::from(zlib[0]) << 8 | u16::from(zlib[1])) % 31 != 0
    {
        return Err(err("PNG textura: cabecera zlib inválida"));
    }
    if zlib[1] & 0x20 != 0 {
        return Err(err(
            "PNG textura: zlib con diccionario predefinido no entra",
        ));
    }
    let mut lector = LectorBits {
        datos: &zlib[2..],
        pos: 0,
        bit: 0,
    };
    let mut out: Vec<u8> = Vec::with_capacity(esperado);
    loop {
        let ultimo = lector.bits(1)?;
        match lector.bits(2)? {
            0 => {
                lector.alinear();
                let d = lector.datos;
                if lector.pos + 4 > d.len() {
                    return Err(err("PNG textura: bloque stored truncado"));
                }
                let n = u16::from_le_bytes(d[lector.pos..lector.pos + 2].try_into().unwrap());
                let n_inv =
                    u16::from_le_bytes(d[lector.pos + 2..lector.pos + 4].try_into().unwrap());
                if n != !n_inv || lector.pos + 4 + n as usize > d.len() {
                    return Err(err("PNG textura: bloque stored corrupto"));
                }
                out.extend_from_slice(&d[lector.pos + 4..lector.pos + 4 + n as usize]);
                lector.pos += 4 + n as usize;
            }
            tipo @ (1 | 2) => {
                let (lit, dist) = if tipo == 1 {
                    let mut longitudes = [8u8; 288];
                    longitudes[144..256].fill(9);
                    longitudes[256..280].fill(7);
                    (Huffman::nuevo(&longitudes)?, Huffman::nuevo(&[5u8; 32])?)
                } else {
                    let hlit = lector.bits(5)? as usize + 257;
                    let hdist = lector.bits(5)? as usize + 1;
                    let hclen = lector.bits(4)? as usize + 4;
                    const ORDEN: [usize; 19] = [
                        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                    ];
                    let mut long_codigo = [0u8; 19];
                    for &i in &ORDEN[..hclen] {
                        long_codigo[i] = lector.bits(3)? as u8;
                    }
                    let codigo = Huffman::nuevo(&long_codigo)?;
                    let mut longitudes = vec![0u8; hlit + hdist];
                    let mut i = 0;
                    while i < longitudes.len() {
                        match codigo.decodificar(&mut lector)? {
                            s @ 0..=15 => {
                                longitudes[i] = s as u8;
                                i += 1;
                            }
                            16 => {
                                if i == 0 {
                                    return Err(err("PNG textura: repetición sin anterior"));
                                }
                                let anterior = longitudes[i - 1];
                                let repite = 3 + lector.bits(2)? as usize;
                                if i + repite > longitudes.len() {
                                    return Err(err("PNG textura: longitudes desbordadas"));
                                }
                                longitudes[i..i + repite].fill(anterior);
                                i += repite;
                            }
                            17 => {
                                let repite = 3 + lector.bits(3)? as usize;
                                if i + repite > longitudes.len() {
                                    return Err(err("PNG textura: longitudes desbordadas"));
                                }
                                i += repite;
                            }
                            18 => {
                                let repite = 11 + lector.bits(7)? as usize;
                                if i + repite > longitudes.len() {
                                    return Err(err("PNG textura: longitudes desbordadas"));
                                }
                                i += repite;
                            }
                            _ => return Err(err("PNG textura: símbolo de longitud inválido")),
                        }
                    }
                    if longitudes[256] == 0 {
                        return Err(err("PNG textura: sin código de fin de bloque"));
                    }
                    (
                        Huffman::nuevo(&longitudes[..hlit])?,
                        Huffman::nuevo(&longitudes[hlit..])?,
                    )
                };
                loop {
                    let simbolo = lit.decodificar(&mut lector)?;
                    match simbolo {
                        0..=255 => out.push(simbolo as u8),
                        256 => break,
                        257..=285 => {
                            let i = (simbolo - 257) as usize;
                            let longitud = LONG_BASE[i] + lector.bits(LONG_EXTRA[i])? as usize;
                            let d = dist.decodificar(&mut lector)? as usize;
                            if d > 29 {
                                return Err(err("PNG textura: distancia inválida"));
                            }
                            let distancia = DIST_BASE[d] + lector.bits(DIST_EXTRA[d])? as usize;
                            if distancia > out.len() {
                                return Err(err("PNG textura: distancia tras el inicio"));
                            }
                            let inicio = out.len() - distancia;
                            for k in 0..longitud {
                                let b = out[inicio + k];
                                out.push(b);
                            }
                        }
                        _ => return Err(err("PNG textura: símbolo literal inválido")),
                    }
                    if out.len() > esperado {
                        return Err(err("PNG textura: datos descomprimidos de más"));
                    }
                }
            }
            _ => return Err(err("PNG textura: tipo de bloque DEFLATE reservado")),
        }
        if out.len() > esperado {
            return Err(err("PNG textura: datos descomprimidos de más"));
        }
        if ultimo == 1 {
            break;
        }
    }
    lector.alinear();
    let resto = &lector.datos[lector.pos..];
    if resto.len() != 4 || u32::from_be_bytes(resto.try_into().unwrap()) != adler32_png(&out) {
        return Err(err("PNG textura: adler32 no casa"));
    }
    if out.len() != esperado {
        return Err(err(
            "PNG textura: tamaño descomprimido que no casa con IHDR",
        ));
    }
    Ok(out)
}

/// PNG decodificado a RGBA8 sRGB con notas de transformación
/// declarada (16→8 bit, perfil ICC ignorado, etc.).
pub struct PngTextura {
    pub ancho: u32,
    pub alto: u32,
    pub rgba: Vec<u8>,
    pub notas: Vec<String>,
}

pub fn png_decodificar_rgba(datos: &[u8]) -> Result<PngTextura> {
    if datos.len() > 64 * 1024 * 1024 {
        return Err(err("PNG textura: presupuesto 64 MiB"));
    }
    if datos.len() < 8 || datos[..8] != [137, 80, 78, 71, 13, 10, 26, 10] {
        return Err(err("PNG textura: no es un PNG (firma)"));
    }
    let (mut ancho, mut alto, mut profundidad, mut tipo_color) = (0u32, 0u32, 0u8, 255u8);
    let (mut paleta, mut trns, mut idat) = (Vec::new(), Vec::new(), Vec::new());
    let mut notas = Vec::new();
    let mut pos = 8usize;
    let mut visto_iend = false;
    while pos + 12 <= datos.len() {
        let len = u32::from_be_bytes(datos[pos..pos + 4].try_into().unwrap()) as usize;
        let tipo: [u8; 4] = datos[pos + 4..pos + 8].try_into().unwrap();
        let fin = pos + 12 + len;
        if fin > datos.len() {
            return Err(err("PNG textura: chunk truncado"));
        }
        let cuerpo = &datos[pos + 8..pos + 8 + len];
        let crc = u32::from_be_bytes(datos[pos + 8 + len..fin].try_into().unwrap());
        let mut crc_datos = Vec::with_capacity(4 + len);
        crc_datos.extend_from_slice(&tipo);
        crc_datos.extend_from_slice(cuerpo);
        if crc32_png(&crc_datos) != crc {
            return Err(err(format!(
                "PNG textura: CRC incorrecto en {}",
                String::from_utf8_lossy(&tipo)
            )));
        }
        match &tipo {
            b"IHDR" => {
                if len != 13 {
                    return Err(err("PNG textura: IHDR inválido"));
                }
                ancho = u32::from_be_bytes(cuerpo[0..4].try_into().unwrap());
                alto = u32::from_be_bytes(cuerpo[4..8].try_into().unwrap());
                profundidad = cuerpo[8];
                tipo_color = cuerpo[9];
                if cuerpo[12] != 0 {
                    return Err(err(
                        "PNG textura entrelazado (Adam7): no entra todavía, declarado; expórtalo sin entrelazar",
                    ));
                }
                if !matches!(profundidad, 8 | 16) || !matches!(tipo_color, 0 | 2 | 3 | 4 | 6) {
                    return Err(err(format!(
                        "PNG textura: profundidad {profundidad} / tipo de color {tipo_color} fuera de perfil (8/16 bit, gris/RGB/paleta/gris+alfa/RGBA)"
                    )));
                }
                if tipo_color == 3 && profundidad != 8 {
                    return Err(err("PNG textura: paleta solo a 8 bit en esta ruta"));
                }
                if ancho == 0
                    || alto == 0
                    || ancho > scene3d::MAX_LADO_TEXTURA
                    || alto > scene3d::MAX_LADO_TEXTURA
                    || ancho as usize * alto as usize > scene3d::MAX_PIXELES_TEXTURA
                {
                    return Err(err(format!(
                        "PNG textura {ancho}×{alto} fuera del presupuesto de textura"
                    )));
                }
            }
            b"PLTE" => paleta = cuerpo.to_vec(),
            b"tRNS" => trns = cuerpo.to_vec(),
            b"IDAT" => idat.extend_from_slice(cuerpo),
            b"iCCP" => notas.push(
                "perfil ICC del PNG ignorado: la textura se interpreta sRGB, como manda el color base"
                    .into(),
            ),
            b"IEND" => {
                visto_iend = true;
                break;
            }
            _ => {}
        }
        pos = fin;
    }
    if ancho == 0 || !visto_iend || idat.is_empty() {
        return Err(err("PNG textura: incompleto (IHDR/IDAT/IEND)"));
    }
    let canales = match tipo_color {
        0 | 3 => 1,
        4 => 2,
        2 => 3,
        _ => 4,
    };
    let bytes_muestra = (profundidad / 8) as usize;
    let bpp = canales * bytes_muestra;
    let fila = ancho as usize * bpp;
    let crudo = inflar(&idat, (fila + 1) * alto as usize)?;
    // Deshacer filtros.
    let mut pix = vec![0u8; fila * alto as usize];
    for y in 0..alto as usize {
        let filtro = crudo[y * (fila + 1)];
        let src = &crudo[y * (fila + 1) + 1..(y + 1) * (fila + 1)];
        let (antes, destino) = pix.split_at_mut(y * fila);
        let previa: &[u8] = if y == 0 {
            &[]
        } else {
            &antes[(y - 1) * fila..]
        };
        for x in 0..fila {
            let izq = if x >= bpp { destino[x - bpp] } else { 0 };
            let arr = if y == 0 { 0 } else { previa[x] };
            let arr_izq = if y == 0 || x < bpp {
                0
            } else {
                previa[x - bpp]
            };
            let pred = match filtro {
                0 => 0,
                1 => izq,
                2 => arr,
                3 => ((u16::from(izq) + u16::from(arr)) / 2) as u8,
                4 => {
                    let p = i32::from(izq) + i32::from(arr) - i32::from(arr_izq);
                    let (pa, pb, pc) = (
                        (p - i32::from(izq)).abs(),
                        (p - i32::from(arr)).abs(),
                        (p - i32::from(arr_izq)).abs(),
                    );
                    if pa <= pb && pa <= pc {
                        izq
                    } else if pb <= pc {
                        arr
                    } else {
                        arr_izq
                    }
                }
                otro => return Err(err(format!("PNG textura: filtro {otro} desconocido"))),
            };
            destino[x] = src[x].wrapping_add(pred);
        }
    }
    if profundidad == 16 {
        notas.push("PNG de 16 bit → 8 bit por canal (byte alto), declarado".into());
    }
    // Muestra (canal) de un píxel como u16 y su byte alto.
    let muestra = |datos: &[u8], canal: usize| -> u16 {
        let i = canal * bytes_muestra;
        if bytes_muestra == 2 {
            u16::from_be_bytes([datos[i], datos[i + 1]])
        } else {
            u16::from(datos[i])
        }
    };
    let byte = |v: u16| -> u8 {
        if profundidad == 16 {
            (v >> 8) as u8
        } else {
            v as u8
        }
    };
    let mut rgba = Vec::with_capacity(ancho as usize * alto as usize * 4);
    for datos in pix.chunks_exact(bpp) {
        let p: [u8; 4] = match tipo_color {
            0 => {
                let g = muestra(datos, 0);
                let transparente = trns.len() >= 2 && g == u16::from_be_bytes([trns[0], trns[1]]);
                [
                    byte(g),
                    byte(g),
                    byte(g),
                    if transparente { 0 } else { 255 },
                ]
            }
            3 => {
                let indice = datos[0] as usize;
                if indice * 3 + 2 >= paleta.len() {
                    return Err(err("PNG textura: índice de paleta fuera de PLTE"));
                }
                [
                    paleta[indice * 3],
                    paleta[indice * 3 + 1],
                    paleta[indice * 3 + 2],
                    trns.get(indice).copied().unwrap_or(255),
                ]
            }
            4 => {
                let g = byte(muestra(datos, 0));
                [g, g, g, byte(muestra(datos, 1))]
            }
            2 => {
                let rgb = [muestra(datos, 0), muestra(datos, 1), muestra(datos, 2)];
                let transparente = trns.len() >= 6
                    && (0..3).all(|c| rgb[c] == u16::from_be_bytes([trns[c * 2], trns[c * 2 + 1]]));
                [
                    byte(rgb[0]),
                    byte(rgb[1]),
                    byte(rgb[2]),
                    if transparente { 0 } else { 255 },
                ]
            }
            _ => [
                byte(muestra(datos, 0)),
                byte(muestra(datos, 1)),
                byte(muestra(datos, 2)),
                byte(muestra(datos, 3)),
            ],
        };
        rgba.extend_from_slice(&p);
    }
    Ok(PngTextura {
        ancho,
        alto,
        rgba,
        notas,
    })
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
            Some((cabecera, b64)) if cabecera.starts_with("data:") => {
                if cabecera.contains("image/jpeg") {
                    inv.abstiene.push(format!(
                        "textura «{nombre}» de «{objeto}»: JPEG no se decodifica todavía, declarado; expórtala en PNG"
                    ));
                    return Ok(None);
                }
                base64_decodificar(b64)?
            }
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
    if mime == "image/jpeg" || bytes.starts_with(&[0xFF, 0xD8]) {
        inv.abstiene.push(format!(
            "textura «{nombre}» de «{objeto}»: JPEG no se decodifica todavía, declarado; expórtala en PNG"
        ));
        return Ok(None);
    }
    let png = match png_decodificar_rgba(&bytes) {
        Ok(p) => p,
        Err(e) => {
            inv.abstiene
                .push(format!("textura «{nombre}» de «{objeto}» no entra: {e}"));
            return Ok(None);
        }
    };
    for nota in &png.notas {
        inv.transforma
            .push(format!("textura «{nombre}» de «{objeto}»: {nota}"));
    }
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
        png.ancho,
        png.alto,
        &invertir_filas(&png.rgba, png.ancho, png.alto),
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
        "{ranura} de «{objeto}»: «{nombre}» {}×{} PNG embebido, envoltura {:?}/{:?} (filas invertidas en la frontera glTF, reversible)",
        png.ancho, png.alto, envoltura_s, envoltura_t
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
    let leer = |accesor: usize| -> Result<Vec<f64>> {
        let a = &doc["accessors"][accesor];
        let vista = &doc["bufferViews"][a["bufferView"].as_u64().unwrap_or(0) as usize];
        let offset = vista["byteOffset"].as_u64().unwrap_or(0) as usize
            + a["byteOffset"].as_u64().unwrap_or(0) as usize;
        let cuenta = a["count"].as_u64().unwrap_or(0) as usize;
        let componentes = match a["type"].as_str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            _ => return Err(err("glTF: tipo de accesor no soportado")),
        };
        let mut out = Vec::with_capacity(cuenta * componentes);
        match a["componentType"].as_u64() {
            Some(5126) => {
                for i in 0..cuenta * componentes {
                    let p = offset + i * 4;
                    let bytes: [u8; 4] = buffer
                        .get(p..p + 4)
                        .ok_or("glTF: accesor fuera del buffer")?
                        .try_into()
                        .unwrap();
                    out.push(f32::from_le_bytes(bytes) as f64);
                }
            }
            Some(5125) => {
                for i in 0..cuenta * componentes {
                    let p = offset + i * 4;
                    let bytes: [u8; 4] = buffer
                        .get(p..p + 4)
                        .ok_or("glTF: accesor fuera del buffer")?
                        .try_into()
                        .unwrap();
                    out.push(u32::from_le_bytes(bytes) as f64);
                }
            }
            Some(5123) => {
                for i in 0..cuenta * componentes {
                    let p = offset + i * 2;
                    let bytes: [u8; 2] = buffer
                        .get(p..p + 2)
                        .ok_or("glTF: accesor fuera del buffer")?
                        .try_into()
                        .unwrap();
                    out.push(u16::from_le_bytes(bytes) as f64);
                }
            }
            _ => return Err(err("glTF: componentType no soportado en la ruta abierta")),
        }
        Ok(out)
    };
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
    let mut objetos = Vec::new();
    for (i, n) in nodos.iter().enumerate() {
        if n.get("matrix").is_some() {
            return Err(err(format!(
                "glTF nodo {i} con matriz en vez de TRS: se abstiene en vez de descomponer en silencio"
            )));
        }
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
        let mut objeto = Objeto {
            id: id_de(i, n),
            nombre: n["name"].as_str().unwrap_or("").into(),
            padre: padre_de.get(&i).map(|p| id_de(*p, &nodos[*p])),
            geometria: None,
            material: Material::default(),
            transform: Transform {
                pos: v3("translation", [0.0; 3]),
                rot_deg: rot,
                scale: v3("scale", [1.0; 3]),
            },
            claves: vec![],
            visible: true,
            proyecta_sombra: true,
            recibe_sombra: true,
        };
        if let Some(mesh) = n["mesh"].as_u64() {
            let prim = &doc["meshes"][mesh as usize]["primitives"][0];
            if doc["meshes"][mesh as usize]["primitives"]
                .as_array()
                .is_some_and(|p| p.len() > 1)
            {
                inv.abstiene.push(format!(
                    "nodo {i}: malla con varias primitivas; entra la primera, declarado"
                ));
            }
            let pos = leer(prim["attributes"]["POSITION"].as_u64().unwrap_or(0) as usize)?;
            let nor = leer(prim["attributes"]["NORMAL"].as_u64().unwrap_or(0) as usize)
                .unwrap_or_default();
            let uvv = prim["attributes"]["TEXCOORD_0"]
                .as_u64()
                .map(|a| leer(a as usize))
                .transpose()?
                .unwrap_or_default();
            let idx = leer(prim["indices"].as_u64().unwrap_or(0) as usize)?;
            let posiciones: Vec<[f64; 3]> =
                pos.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
            let normales: Vec<[f64; 3]> = if nor.len() == pos.len() {
                nor.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect()
            } else {
                vec![[0.0, 1.0, 0.0]; posiciones.len()]
            };
            let uv: Vec<[f64; 2]> = uvv.chunks_exact(2).map(|c| [c[0], c[1]]).collect();
            let indices: Vec<[u32; 3]> = idx
                .chunks_exact(3)
                .map(|c| [c[0] as u32, c[1] as u32, c[2] as u32])
                .collect();
            inv.conserva.push(format!(
                "nodo «{}»: {} triángulos con posiciones/normales/UV",
                objeto.id,
                indices.len()
            ));
            let sin_uv = uv.is_empty();
            objeto.geometria = Some(Geometria::Malla {
                posiciones,
                normales,
                uv,
                indices,
            });
            if let Some(mat) = prim["material"].as_u64() {
                let m = &doc["materials"][mat as usize];
                let pbr = &m["pbrMetallicRoughness"];
                if let Some(f) = pbr["baseColorFactor"].as_array() {
                    objeto.material.base = [
                        srgb_a_lineal(f[0].as_f64().unwrap_or(1.0) as f32),
                        srgb_a_lineal(f[1].as_f64().unwrap_or(1.0) as f32),
                        srgb_a_lineal(f[2].as_f64().unwrap_or(1.0) as f32),
                    ];
                    objeto.material.opacidad = f[3].as_f64().unwrap_or(1.0) as f32;
                }
                objeto.material.metalness = pbr["metallicFactor"].as_f64().unwrap_or(0.0) as f32;
                objeto.material.roughness = pbr["roughnessFactor"].as_f64().unwrap_or(0.5) as f32;
                if let Some(e) = m["emissiveFactor"].as_array() {
                    objeto.material.emisivo = [
                        e[0].as_f64().unwrap_or(0.0) as f32,
                        e[1].as_f64().unwrap_or(0.0) as f32,
                        e[2].as_f64().unwrap_or(0.0) as f32,
                    ];
                }
                objeto.material.doble_cara = m["doubleSided"].as_bool().unwrap_or(false);
                inv.conserva.push(format!(
                    "material de «{}»: PBR metálico-rugoso exacto",
                    objeto.id
                ));
                // Textura de color base y demás ranuras: la primera
                // entra; el resto se abstiene nombrado.
                if pbr["baseColorTexture"].is_object() {
                    if sin_uv {
                        inv.abstiene.push(format!(
                            "textura de «{}»: la malla no trae TEXCOORD_0 y no se muestrea en silencio, declarado",
                            objeto.id
                        ));
                    } else if let Some((textura, imagen)) = importar_textura_gltf(
                        &doc,
                        &buffer,
                        &pbr["baseColorTexture"],
                        &objeto.id.clone(),
                        "textura",
                        &mut inv,
                    )? {
                        objeto.material.textura = Some(textura);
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
                            objeto.id
                        ));
                    } else if !fuerza.is_finite() || !(0.0..=8.0).contains(&fuerza) {
                        inv.abstiene.push(format!(
                            "relieve de «{}»: fuerza (scale) {fuerza} fuera de cotas 0..=8, declarado; el resto del material sí entra",
                            objeto.id
                        ));
                    } else if let Some((textura, imagen)) = importar_textura_gltf(
                        &doc,
                        &buffer,
                        &m["normalTexture"],
                        &objeto.id.clone(),
                        "relieve",
                        &mut inv,
                    )? {
                        objeto.material.textura_normal = Some(textura);
                        objeto.material.fuerza_normal = fuerza as f32;
                        imagenes_usadas.insert(imagen);
                        inv.conserva.push(format!(
                            "relieve de «{}»: fuerza {fuerza} exacta (normalTexture)",
                            objeto.id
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
                            objeto.id
                        ));
                    }
                }
                match m["alphaMode"].as_str() {
                    Some("MASK") => inv.abstiene.push(format!(
                        "material de «{}»: alphaMode MASK (corte por alfa {}) entra como mezcla, declarado",
                        objeto.id,
                        m["alphaCutoff"].as_f64().unwrap_or(0.5)
                    )),
                    Some("BLEND") | Some("OPAQUE") | None => {}
                    Some(otro) => inv.abstiene.push(format!(
                        "material de «{}»: alphaMode {otro} desconocido, declarado",
                        objeto.id
                    )),
                }
            }
        }
        objetos.push(objeto);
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
                        pos: objetos[nodo].transform.pos,
                        rot_deg: objetos[nodo].transform.rot_deg,
                        scale: objetos[nodo].transform.scale,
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
                    objetos[nodo].id,
                    claves.len()
                ));
                objetos[nodo].claves = claves;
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
    // wiggle(freq, amp) de AE → wiggle(freq, amp, semilla) del panel.
    if let Some(inner) = e.strip_prefix("wiggle(").and_then(|s| s.strip_suffix(')')) {
        let args: Vec<&str> = inner.split(',').map(str::trim).collect();
        if args.len() == 2
            && args
                .iter()
                .all(|a| a.parse::<f64>().is_ok_and(|v| v.is_finite()))
        {
            return Ok(format!("0.5 + wiggle({}, {}, 7)", args[0], args[1]));
        }
        return Err(format!(
            "expresión AE «{expr}»: wiggle solo mapea con freq/amp numéricos"
        ));
    }
    // time de AE (segundos) → t del panel; value no tiene equivalente.
    if e == "time" {
        return Ok("t".into());
    }
    if e.contains("value") || e.contains("thisComp") || e.contains("thisLayer") {
        return Err(format!(
            "expresión AE «{expr}»: referencias entre capas/value sin mapeo exacto (solo el pick-whip de opacidad thisComp.layer(\"Nombre\").transform.opacity entra como enlace), declarado"
        ));
    }
    // Aritmética con time/frame/pi: mismo lenguaje seguro.
    let candidata = e.replace("time", "t");
    match panel::compilar_expresion(&candidata) {
        Ok(_) => Ok(candidata),
        Err(_) => Err(format!(
            "expresión AE «{expr}» sin mapeo exacto al lenguaje seguro del panel, declarada"
        )),
    }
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
