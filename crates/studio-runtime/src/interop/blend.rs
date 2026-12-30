//! Importación `.blend` propia (parser SDNA en Rust, sin código de
//! Blender): objetos, mallas clásicas, materiales y animación por
//! curvas entran a la escena 3D con inventario
//! conserva/transforma/abstiene firmado, como OBJ/glTF.
//!
//! El formato `.blend` es un volcado de structs con su propio
//! esquema (SDNA) dentro del archivo: aquí se lee ese esquema y se
//! resuelven los punteros por dirección antigua, sin ejecutar nada
//! del archivo. Lo que la escena no representa se abstiene
//! nombrado: Geometry Nodes, modificadores, shaders/nodos de
//! material, física, constraints, partículas, pelo, armaduras,
//! curvas/superficies/metaballs/texto y mallas guardadas solo como
//! atributos modernos sin la ruta clásica de vértices/caras.
//! Archivo comprimido (gzip/zstd) se abstiene con la ruta: guardar
//! sin comprimir en Blender o exportar glTF/OBJ.

use super::{Inventario, Result, commands, err as err_caja, panel3d, primitivas};

fn err<T>(m: impl Into<String>) -> Result<T> {
    Err(err_caja(m))
}
use douno_linear_render::scene3d::{
    ClaveObjeto, Escena, Geometria, Luz, LuzTipo, Material, Objeto, Transform,
};
use std::collections::BTreeMap;

/// Presupuesto de archivo `.blend` sin comprimir.
const MAX_BYTES: usize = 256 * 1024 * 1024;
const MAX_BLOQUES: usize = 2_000_000;
const MAX_OBJETOS: usize = 100_000;
const MAX_TRIANGULOS: usize = 4_000_000;

#[derive(Clone, Debug)]
struct Campo {
    tipo: String,
    nombre: String,
    /// Dimensiones de array del nombre (`vec[3][3]` → [3, 3]).
    dims: Vec<usize>,
    es_puntero: bool,
    desplazamiento: usize,
    tamano: usize,
}

#[derive(Clone, Debug)]
struct TipoStruct {
    nombre: String,
    campos: Vec<Campo>,
    tamano: usize,
}

#[derive(Clone, Debug)]
struct Bloque {
    codigo: [u8; 4],
    datos: std::ops::Range<usize>,
    direccion: u64,
    sdna: usize,
    cantidad: usize,
}

struct Blend<'a> {
    datos: &'a [u8],
    puntero: usize,
    grande: bool,
    structs: Vec<TipoStruct>,
    bloques: Vec<Bloque>,
    por_direccion: BTreeMap<u64, usize>,
    version: String,
}

impl<'a> Blend<'a> {
    fn u16(&self, b: &[u8]) -> u16 {
        let a: [u8; 2] = b[..2].try_into().unwrap_or([0; 2]);
        if self.grande {
            u16::from_be_bytes(a)
        } else {
            u16::from_le_bytes(a)
        }
    }
    fn u32(&self, b: &[u8]) -> u32 {
        let a: [u8; 4] = b[..4].try_into().unwrap_or([0; 4]);
        if self.grande {
            u32::from_be_bytes(a)
        } else {
            u32::from_le_bytes(a)
        }
    }
    fn i32(&self, b: &[u8]) -> i32 {
        self.u32(b) as i32
    }
    fn i16(&self, b: &[u8]) -> i16 {
        self.u16(b) as i16
    }
    fn f32(&self, b: &[u8]) -> f32 {
        f32::from_bits(self.u32(b))
    }
    fn direccion(&self, b: &[u8]) -> u64 {
        let mut v = 0u64;
        if self.grande {
            for &x in &b[..self.puntero] {
                v = (v << 8) | u64::from(x);
            }
        } else {
            for &x in b[..self.puntero].iter().rev() {
                v = (v << 8) | u64::from(x);
            }
        }
        v
    }

    fn parsear(datos: &'a [u8]) -> Result<Self> {
        if datos.len() > MAX_BYTES {
            return err(".blend: presupuesto 256 MiB sin comprimir");
        }
        if datos.starts_with(&[0x1f, 0x8b]) || datos.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
            return err(
                ".blend comprimido (gzip/zstd) se abstiene: guarda sin comprimir en Blender o exporta glTF/OBJ por la ruta abierta",
            );
        }
        if datos.len() < 12 || &datos[..7] != b"BLENDER" {
            return err(".blend: no es un archivo Blender (falta la cabecera BLENDER)");
        }
        let puntero = match datos[7] {
            b'-' => 8,
            b'_' => 4,
            _ => return err(".blend: tamaño de puntero desconocido en la cabecera"),
        };
        let grande = match datos[8] {
            b'v' => false,
            b'V' => true,
            _ => return err(".blend: orden de bytes desconocido en la cabecera"),
        };
        let version = String::from_utf8_lossy(&datos[9..12]).into_owned();
        let mut b = Blend {
            datos,
            puntero,
            grande,
            structs: Vec::new(),
            bloques: Vec::new(),
            por_direccion: BTreeMap::new(),
            version,
        };
        // Bloques: código(4) tamaño(4) dirección(puntero) sdna(4) cantidad(4).
        let cab = 16 + puntero;
        let mut pos = 12;
        loop {
            if pos + cab > datos.len() {
                return err(".blend: bloque truncado");
            }
            let codigo: [u8; 4] = datos[pos..pos + 4].try_into().unwrap_or([0; 4]);
            let tamano = b.u32(&datos[pos + 4..]) as usize;
            let direccion = b.direccion(&datos[pos + 8..]);
            let sdna = b.u32(&datos[pos + 8 + puntero..]) as usize;
            let cantidad = b.u32(&datos[pos + 12 + puntero..]) as usize;
            let inicio = pos + cab;
            let fin = inicio
                .checked_add(tamano)
                .filter(|f| *f <= datos.len())
                .ok_or_else(|| err_caja(".blend: bloque fuera del archivo"))?;
            if b.bloques.len() >= MAX_BLOQUES {
                return err(".blend: demasiados bloques");
            }
            if direccion != 0 {
                b.por_direccion.insert(direccion, b.bloques.len());
            }
            b.bloques.push(Bloque {
                codigo,
                datos: inicio..fin,
                direccion,
                sdna,
                cantidad,
            });
            pos = fin;
            if &codigo == b"ENDB" {
                break;
            }
        }
        b.leer_sdna()?;
        Ok(b)
    }

    fn leer_sdna(&mut self) -> Result<()> {
        let bloque = self
            .bloques
            .iter()
            .find(|x| &x.codigo == b"DNA1")
            .ok_or_else(|| err_caja(".blend: falta el esquema SDNA (DNA1)"))?
            .clone();
        let d = &self.datos[bloque.datos.clone()];
        let mut pos = 0usize;
        let leer = |d: &'a [u8], pos: &mut usize, n: usize| -> Result<&'a [u8]> {
            let s = d
                .get(*pos..*pos + n)
                .ok_or_else(|| err_caja(".blend: SDNA truncado"))?;
            *pos += n;
            Ok(s)
        };
        if leer(d, &mut pos, 4)? != b"SDNA" {
            return err(".blend: SDNA sin marca");
        }
        // NAME: nombres de campos.
        if leer(d, &mut pos, 4)? != b"NAME" {
            return err(".blend: SDNA sin NAME");
        }
        let n_nombres = self.u32(leer(d, &mut pos, 4)?) as usize;
        let mut nombres = Vec::with_capacity(n_nombres.min(1_000_000));
        for _ in 0..n_nombres {
            let ini = pos;
            while pos < d.len() && d[pos] != 0 {
                pos += 1;
            }
            if pos >= d.len() {
                return err(".blend: nombre SDNA sin terminar");
            }
            nombres.push(String::from_utf8_lossy(&d[ini..pos]).into_owned());
            pos += 1;
        }
        pos = (pos + 3) & !3;
        // TYPE: nombres de tipos.
        if leer(d, &mut pos, 4)? != b"TYPE" {
            return err(".blend: SDNA sin TYPE");
        }
        let n_tipos = self.u32(leer(d, &mut pos, 4)?) as usize;
        let mut tipos = Vec::with_capacity(n_tipos.min(100_000));
        for _ in 0..n_tipos {
            let ini = pos;
            while pos < d.len() && d[pos] != 0 {
                pos += 1;
            }
            if pos >= d.len() {
                return err(".blend: tipo SDNA sin terminar");
            }
            tipos.push(String::from_utf8_lossy(&d[ini..pos]).into_owned());
            pos += 1;
        }
        pos = (pos + 3) & !3;
        // TLEN: tamaño de cada tipo.
        if leer(d, &mut pos, 4)? != b"TLEN" {
            return err(".blend: SDNA sin TLEN");
        }
        let mut tamanos = Vec::with_capacity(n_tipos);
        for _ in 0..n_tipos {
            tamanos.push(self.u16(leer(d, &mut pos, 2)?) as usize);
        }
        pos = (pos + 3) & !3;
        // STRC: structs con sus campos (tipo, nombre) por índice.
        if leer(d, &mut pos, 4)? != b"STRC" {
            return err(".blend: SDNA sin STRC");
        }
        let n_structs = self.u32(leer(d, &mut pos, 4)?) as usize;
        for _ in 0..n_structs {
            let tipo_idx = self.u16(leer(d, &mut pos, 2)?) as usize;
            let n_campos = self.u16(leer(d, &mut pos, 2)?) as usize;
            let nombre_struct = tipos
                .get(tipo_idx)
                .cloned()
                .ok_or_else(|| err_caja(".blend: struct SDNA fuera de rango"))?;
            let mut campos = Vec::with_capacity(n_campos);
            let mut desplazamiento = 0usize;
            for _ in 0..n_campos {
                let t = self.u16(leer(d, &mut pos, 2)?) as usize;
                let n = self.u16(leer(d, &mut pos, 2)?) as usize;
                let tipo = tipos
                    .get(t)
                    .cloned()
                    .ok_or_else(|| err_caja(".blend: tipo de campo fuera de rango"))?;
                let bruto = nombres
                    .get(n)
                    .cloned()
                    .ok_or_else(|| err_caja(".blend: nombre de campo fuera de rango"))?;
                let (nombre, dims, es_puntero) = analizar_nombre(&bruto);
                let base = if es_puntero {
                    self.puntero
                } else {
                    *tamanos.get(t).unwrap_or(&0)
                };
                let tamano = base * dims.iter().product::<usize>().max(1);
                campos.push(Campo {
                    tipo,
                    nombre,
                    dims,
                    es_puntero,
                    desplazamiento,
                    tamano,
                });
                desplazamiento += tamano;
            }
            self.structs.push(TipoStruct {
                nombre: nombre_struct,
                campos,
                tamano: desplazamiento,
            });
        }
        Ok(())
    }

    /// Bytes de la instancia `i` de un bloque según su struct SDNA.
    fn instancia(&self, bloque: &Bloque, i: usize) -> Option<(&TipoStruct, &'a [u8])> {
        let st = self.structs.get(bloque.sdna)?;
        if st.tamano == 0 || i >= bloque.cantidad {
            return None;
        }
        let ini = bloque.datos.start + i * st.tamano;
        self.datos.get(ini..ini + st.tamano).map(|s| (st, s))
    }

    fn campo<'s>(
        &self,
        st: &'s TipoStruct,
        datos: &'a [u8],
        nombre: &str,
    ) -> Option<(&'s Campo, &'a [u8])> {
        let c = st.campos.iter().find(|c| c.nombre == nombre)?;
        datos
            .get(c.desplazamiento..c.desplazamiento + c.tamano)
            .map(|s| (c, s))
    }

    fn f32s(&self, st: &TipoStruct, datos: &'a [u8], nombre: &str) -> Option<Vec<f32>> {
        let (_, s) = self.campo(st, datos, nombre)?;
        Some(s.chunks_exact(4).map(|c| self.f32(c)).collect())
    }
    fn i32_campo(&self, st: &TipoStruct, datos: &'a [u8], nombre: &str) -> Option<i32> {
        let (_, s) = self.campo(st, datos, nombre)?;
        (s.len() >= 4).then(|| self.i32(s))
    }
    fn i16_campo(&self, st: &TipoStruct, datos: &'a [u8], nombre: &str) -> Option<i16> {
        let (_, s) = self.campo(st, datos, nombre)?;
        (s.len() >= 2).then(|| self.i16(s))
    }
    fn puntero_campo(&self, st: &TipoStruct, datos: &'a [u8], nombre: &str) -> Option<u64> {
        let (c, s) = self.campo(st, datos, nombre)?;
        c.es_puntero.then(|| self.direccion(s))
    }
    /// Primer puntero de una ListBase embebida (`modifiers`, `curves`…).
    fn lista_primero(&self, st: &TipoStruct, datos: &'a [u8], nombre: &str) -> Option<u64> {
        let (_, s) = self.campo(st, datos, nombre)?;
        (s.len() >= self.puntero).then(|| self.direccion(s))
    }
    fn texto_campo(&self, st: &TipoStruct, datos: &'a [u8], nombre: &str) -> Option<String> {
        let (_, s) = self.campo(st, datos, nombre)?;
        let fin = s.iter().position(|&x| x == 0).unwrap_or(s.len());
        Some(String::from_utf8_lossy(&s[..fin]).into_owned())
    }
    /// Nombre ID (`id.name`, con prefijo de tipo de 2 letras: OB/ME/MA…).
    fn nombre_id(&self, st: &TipoStruct, datos: &'a [u8]) -> String {
        let Some((c, _)) = self.campo(st, datos, "id") else {
            return String::new();
        };
        let id_st = self.structs.iter().find(|s| s.nombre == c.tipo);
        let Some(id_st) = id_st else {
            return String::new();
        };
        let Some((_, id_datos)) = self.campo(st, datos, "id") else {
            return String::new();
        };
        let bruto = self
            .texto_campo(id_st, id_datos, "name")
            .unwrap_or_default();
        bruto.get(2..).unwrap_or(&bruto).to_string()
    }

    fn bloque_en(&self, direccion: u64) -> Option<&Bloque> {
        if direccion == 0 {
            return None;
        }
        self.por_direccion
            .get(&direccion)
            .map(|&i| &self.bloques[i])
    }
    fn struct_de(&self, bloque: &Bloque) -> Option<&TipoStruct> {
        self.structs.get(bloque.sdna)
    }
    /// Cadena enlazada por campo `next` desde una dirección.
    fn cadena(&self, mut direccion: u64, tope: usize) -> Vec<&Bloque> {
        let mut out = Vec::new();
        while direccion != 0 && out.len() < tope {
            let Some(bloque) = self.bloque_en(direccion) else {
                break;
            };
            out.push(bloque);
            let Some((st, datos)) = self.instancia(bloque, 0) else {
                break;
            };
            direccion = self.puntero_campo(st, datos, "next").unwrap_or(0);
        }
        out
    }
    /// Texto de un bloque DATA de chars apuntado por dirección.
    fn texto_en(&self, direccion: u64) -> Option<String> {
        let bloque = self.bloque_en(direccion)?;
        let s = &self.datos[bloque.datos.clone()];
        let fin = s.iter().position(|&x| x == 0).unwrap_or(s.len());
        Some(String::from_utf8_lossy(&s[..fin]).into_owned())
    }
}

/// `*next` → (next, [], puntero); `loc[3]` → (loc, [3], no);
/// `(*func)()` → (func, [], puntero de función).
fn analizar_nombre(bruto: &str) -> (String, Vec<usize>, bool) {
    let es_puntero = bruto.contains('*');
    let mut nombre = String::new();
    let mut dims = Vec::new();
    let mut resto = bruto;
    while let Some(ini) = resto.find('[') {
        if nombre.is_empty() {
            nombre = resto[..ini].to_string();
        }
        let Some(fin) = resto[ini..].find(']') else {
            break;
        };
        if let Ok(n) = resto[ini + 1..ini + fin].parse::<usize>() {
            dims.push(n);
        }
        resto = &resto[ini + fin + 1..];
    }
    if nombre.is_empty() {
        nombre = resto.to_string();
    }
    let nombre = nombre
        .trim_start_matches('*')
        .trim_start_matches('(')
        .trim_end_matches(')')
        .to_string();
    (nombre, dims, es_puntero)
}

/// Blender es Z-arriba; la escena EdiT, Y-arriba: (x, y, z) de
/// Blender → (x, z, -y) aquí, rotación propia de -90° en X.
fn a_escena(p: [f64; 3]) -> [f64; 3] {
    [p[0], p[2], -p[1]]
}

fn srgb_a_lineal(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Material desde el bloque MA: color difuso heredado (r/g/b) o
/// `diffuse_color` moderno; nodos de shader se abstienen nombrados.
fn material_de(b: &Blend, bloque: &Bloque, inv: &mut Inventario, objeto: &str) -> Material {
    let mut m = Material::default();
    let Some((st, datos)) = b.instancia(bloque, 0) else {
        return m;
    };
    let nombre = b.nombre_id(st, datos);
    if let Some(c) = b.f32s(st, datos, "diffuse_color").filter(|c| c.len() >= 3) {
        // diffuse_color ya viaja en lineal en Blender moderno.
        m.base = [c[0], c[1], c[2]];
        if c.len() >= 4 {
            m.opacidad = c[3].clamp(0.0, 1.0);
        }
    } else if let (Some(r), Some(g), Some(bl)) = (
        b.f32s(st, datos, "r"),
        b.f32s(st, datos, "g"),
        b.f32s(st, datos, "b"),
    ) {
        m.base = [
            srgb_a_lineal(r[0]),
            srgb_a_lineal(g[0]),
            srgb_a_lineal(bl[0]),
        ];
        inv.transforma.push(format!(
            "material «{nombre}» de «{objeto}»: color difuso heredado sRGB → lineal"
        ));
    }
    if let Some(v) = b
        .f32s(st, datos, "metallic")
        .and_then(|v| v.first().copied())
    {
        m.metalness = v.clamp(0.0, 1.0);
    }
    if let Some(v) = b
        .f32s(st, datos, "roughness")
        .and_then(|v| v.first().copied())
    {
        m.roughness = v.clamp(0.0, 1.0);
    }
    if b.puntero_campo(st, datos, "nodetree")
        .is_some_and(|p| p != 0)
    {
        inv.abstiene.push(format!(
            "material «{nombre}» de «{objeto}»: árbol de nodos/shader no se evalúa; entra su color difuso declarado"
        ));
    }
    m
}

/// Malla clásica (mvert/mloop/mpoly) → triángulos con normales de
/// cara y UV del primer mapa si existe. `None` con abstención
/// nombrada si la malla no trae la ruta clásica.
fn malla_de(b: &Blend, bloque: &Bloque, inv: &mut Inventario, objeto: &str) -> Option<Geometria> {
    let (st, datos) = b.instancia(bloque, 0)?;
    let nombre = b.nombre_id(st, datos);
    let totvert = b.i32_campo(st, datos, "totvert").unwrap_or(0);
    let totpoly = b.i32_campo(st, datos, "totpoly").unwrap_or(0);
    let bloque_vert = b
        .puntero_campo(st, datos, "mvert")
        .and_then(|p| b.bloque_en(p));
    let bloque_loop = b
        .puntero_campo(st, datos, "mloop")
        .and_then(|p| b.bloque_en(p));
    let bloque_poly = b
        .puntero_campo(st, datos, "mpoly")
        .and_then(|p| b.bloque_en(p));
    let (Some(bv), Some(bl), Some(bp)) = (bloque_vert, bloque_loop, bloque_poly) else {
        inv.abstiene.push(format!(
            "malla «{nombre}» de «{objeto}»: sin vértices/caras clásicos (atributos modernos); exporta glTF/OBJ desde Blender para esa malla"
        ));
        return None;
    };
    if totvert <= 0 || totpoly <= 0 {
        inv.abstiene.push(format!(
            "malla «{nombre}» de «{objeto}»: vacía o sin caras; no entra geometría"
        ));
        return None;
    }
    let mut posiciones: Vec<[f64; 3]> = Vec::with_capacity(totvert as usize);
    for i in 0..totvert as usize {
        let (vst, vd) = b.instancia(bv, i)?;
        let co = b.f32s(vst, vd, "co")?;
        if co.len() < 3 || !co.iter().all(|v| v.is_finite()) {
            inv.abstiene.push(format!(
                "malla «{nombre}» de «{objeto}»: vértice {i} ilegible; malla entera se abstiene"
            ));
            return None;
        }
        posiciones.push(a_escena([
            f64::from(co[0]),
            f64::from(co[1]),
            f64::from(co[2]),
        ]));
    }
    // UV del primer mapa (mloopuv) si acompaña a los loops.
    let uv_por_loop: Vec<[f64; 2]> = b
        .puntero_campo(st, datos, "mloopuv")
        .and_then(|p| b.bloque_en(p))
        .map(|bu| {
            (0..bl.cantidad)
                .filter_map(|i| {
                    let (ust, ud) = b.instancia(bu, i)?;
                    let uv = b.f32s(ust, ud, "uv")?;
                    (uv.len() >= 2).then(|| [f64::from(uv[0]), f64::from(uv[1])])
                })
                .collect()
        })
        .unwrap_or_default();
    let vert_de_loop = |i: usize| -> Option<usize> {
        let (lst, ld) = b.instancia(bl, i)?;
        let v = b.i32_campo(lst, ld, "v")? as usize;
        (v < posiciones.len()).then_some(v)
    };
    // Triangulación en abanico por cara, con vértices duplicados por
    // esquina para normales de cara exactas (transforma declarado).
    let mut pos_out: Vec<[f64; 3]> = Vec::new();
    let mut nor_out: Vec<[f64; 3]> = Vec::new();
    let mut uv_out: Vec<[f64; 2]> = Vec::new();
    let mut indices: Vec<[u32; 3]> = Vec::new();
    for p in 0..totpoly as usize {
        let (pst, pd) = b.instancia(bp, p)?;
        let loopstart = b.i32_campo(pst, pd, "loopstart").unwrap_or(-1);
        let totloop = b.i32_campo(pst, pd, "totloop").unwrap_or(0);
        if loopstart < 0 || totloop < 3 {
            continue;
        }
        let esquinas: Vec<usize> = (0..totloop as usize)
            .filter_map(|k| vert_de_loop(loopstart as usize + k))
            .collect();
        if esquinas.len() != totloop as usize {
            inv.abstiene.push(format!(
                "malla «{nombre}» de «{objeto}»: cara {p} con vértice fuera de rango; malla entera se abstiene"
            ));
            return None;
        }
        if indices.len() + esquinas.len() > MAX_TRIANGULOS {
            inv.abstiene.push(format!(
                "malla «{nombre}» de «{objeto}»: supera el presupuesto de {MAX_TRIANGULOS} triángulos"
            ));
            return None;
        }
        for k in 1..esquinas.len() - 1 {
            let tri = [esquinas[0], esquinas[k], esquinas[k + 1]];
            let (a, c, d) = (posiciones[tri[0]], posiciones[tri[1]], posiciones[tri[2]]);
            let u = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let v = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let normal = if len > 0.0 {
                [n[0] / len, n[1] / len, n[2] / len]
            } else {
                [0.0, 1.0, 0.0]
            };
            let base = pos_out.len() as u32;
            for (j, &vi) in tri.iter().enumerate() {
                pos_out.push(posiciones[vi]);
                nor_out.push(normal);
                let loop_idx = loopstart as usize + [0, k, k + 1][j];
                uv_out.push(uv_por_loop.get(loop_idx).copied().unwrap_or([0.0, 0.0]));
            }
            indices.push([base, base + 1, base + 2]);
        }
    }
    if indices.is_empty() {
        inv.abstiene.push(format!(
            "malla «{nombre}» de «{objeto}»: ninguna cara triangulable; no entra geometría"
        ));
        return None;
    }
    inv.transforma.push(format!(
        "malla «{nombre}» de «{objeto}»: {} vértices y {} caras → {} triángulos con normales de cara, Z-arriba → Y-arriba{}",
        posiciones.len(),
        totpoly,
        indices.len(),
        if uv_por_loop.is_empty() { ", sin UV" } else { ", UV del primer mapa" }
    ));
    Some(Geometria::Malla {
        posiciones: pos_out,
        normales: nor_out,
        uv: uv_out,
        indices,
    })
}

/// Animación de objeto desde AnimData→Action→FCurve: location,
/// rotation_euler y scale por eje; otra ruta se abstiene nombrada.
/// Devuelve claves en frames de escena (τ local, desde el frame 1).
fn animacion_de(
    b: &Blend,
    st: &TipoStruct,
    datos: &[u8],
    base: &Transform,
    fps: f64,
    inv: &mut Inventario,
    objeto: &str,
) -> Vec<ClaveObjeto> {
    let Some(adt_dir) = b.puntero_campo(st, datos, "adt").filter(|p| *p != 0) else {
        return Vec::new();
    };
    let Some(adt) = b.bloque_en(adt_dir) else {
        return Vec::new();
    };
    let Some((ast, ad)) = b.instancia(adt, 0) else {
        return Vec::new();
    };
    let Some(accion_dir) = b.puntero_campo(ast, ad, "action").filter(|p| *p != 0) else {
        return Vec::new();
    };
    let Some(accion) = b.bloque_en(accion_dir) else {
        return Vec::new();
    };
    let Some((cst, cd)) = b.instancia(accion, 0) else {
        return Vec::new();
    };
    let Some(primera) = b.lista_primero(cst, cd, "curves").filter(|p| *p != 0) else {
        return Vec::new();
    };
    // (frame, canal, eje, valor) con canal 0=loc 1=rot 2=scale.
    let mut puntos: Vec<(f64, usize, usize, f64)> = Vec::new();
    for curva in b.cadena(primera, 4096) {
        let Some((fst, fd)) = b.instancia(curva, 0) else {
            continue;
        };
        let ruta = b
            .puntero_campo(fst, fd, "rna_path")
            .and_then(|p| b.texto_en(p))
            .unwrap_or_default();
        let eje = b.i32_campo(fst, fd, "array_index").unwrap_or(0);
        let canal = match ruta.as_str() {
            "location" => 0,
            "rotation_euler" => 1,
            "scale" => 2,
            otra => {
                inv.abstiene.push(format!(
                    "animación de «{objeto}»: curva «{otra}» no se representa en la escena; se abstiene"
                ));
                continue;
            }
        };
        if !(0..3).contains(&eje) {
            continue;
        }
        let totvert = b.i32_campo(fst, fd, "totvert").unwrap_or(0).max(0) as usize;
        let Some(bezt) = b
            .puntero_campo(fst, fd, "bezt")
            .and_then(|p| b.bloque_en(p))
        else {
            continue;
        };
        for i in 0..totvert.min(bezt.cantidad) {
            let Some((bst, bd)) = b.instancia(bezt, i) else {
                continue;
            };
            // BezTriple.vec[3][3]: vec[1] es el punto clave (frame, valor).
            let Some(vec) = b.f32s(bst, bd, "vec") else {
                continue;
            };
            if vec.len() >= 5 && vec[3].is_finite() && vec[4].is_finite() {
                puntos.push((f64::from(vec[3]), canal, eje as usize, f64::from(vec[4])));
            }
        }
    }
    if puntos.is_empty() {
        return Vec::new();
    }
    let mut frames: Vec<f64> = puntos.iter().map(|p| p.0).collect();
    frames.sort_by(|a, c| a.partial_cmp(c).unwrap_or(std::cmp::Ordering::Equal));
    frames.dedup();
    let valor = |frame: f64, canal: usize, eje: usize, defecto: f64| -> f64 {
        // Último punto en o antes del frame; si no, el primero.
        let mut elegido = None;
        for &(f, c, e, v) in &puntos {
            if c == canal && e == eje && f <= frame + 1e-9 {
                elegido = Some(v);
            }
        }
        elegido.unwrap_or_else(|| {
            puntos
                .iter()
                .find(|p| p.1 == canal && p.2 == eje)
                .map_or(defecto, |p| p.3)
        })
    };
    let mut claves = Vec::new();
    for frame in frames {
        let loc = [
            valor(frame, 0, 0, base.pos[0]),
            valor(frame, 0, 1, base.pos[1]),
            valor(frame, 0, 2, base.pos[2]),
        ];
        let rot = [
            valor(frame, 1, 0, 0.0).to_degrees(),
            valor(frame, 1, 1, 0.0).to_degrees(),
            valor(frame, 1, 2, 0.0).to_degrees(),
        ];
        let scale = [
            valor(frame, 2, 0, base.scale[0]),
            valor(frame, 2, 1, base.scale[1]),
            valor(frame, 2, 2, base.scale[2]),
        ];
        claves.push(ClaveObjeto {
            frame: ((frame - 1.0).max(0.0)).round() as u64,
            pos: a_escena(loc),
            // Euler XYZ de Blender reexpresado en ejes de escena:
            // X→X, Y→-Z, Z→Y (declarado; exacto por eje).
            rot_deg: [rot[0], rot[2], -rot[1]],
            scale: [scale[0], scale[2], scale[1]],
            bezier: [0.42, 0.0, 0.58, 1.0],
            modo: Default::default(),
        });
    }
    inv.transforma.push(format!(
        "animación de «{objeto}»: {} claves de locación/rotación/escala a {fps} fps, frame 1 = τ 0, ejes Z-arriba → Y-arriba",
        claves.len()
    ));
    claves
}

/// Nombre legible de un modificador por su struct SDNA.
fn nombre_modificador(struct_nombre: &str) -> String {
    match struct_nombre {
        "NodesModifierData" => "Geometry Nodes".into(),
        "SubsurfModifierData" => "subdivisión (Subdivision Surface)".into(),
        "MirrorModifierData" => "espejo (Mirror)".into(),
        "ArrayModifierData" => "array".into(),
        "BooleanModifierData" => "booleana".into(),
        "ArmatureModifierData" => "armadura (Armature)".into(),
        "ClothModifierData" => "tela (Cloth)".into(),
        "ParticleSystemModifierData" => "partículas".into(),
        otro => otro.trim_end_matches("ModifierData").to_string(),
    }
}

/// Importa un `.blend` sin comprimir: objetos (malla/vacío), cámara
/// y luces como escena; inventario firmado conserva/transforma/
/// abstiene. `fps` solo declara la cadencia de la animación.
pub fn importar_blend(datos: &[u8], fps: f64) -> Result<(Escena, Inventario)> {
    let b = Blend::parsear(datos)?;
    let mut inv = Inventario::default();
    inv.conserva.push(format!(
        "archivo .blend versión {} leído por su esquema SDNA propio ({} bloques), sin ejecutar nada del archivo",
        b.version,
        b.bloques.len()
    ));
    let objetos_bloque: Vec<&Bloque> = b
        .bloques
        .iter()
        .filter(|x| &x.codigo == b"OB\0\0")
        .collect();
    if objetos_bloque.len() > MAX_OBJETOS {
        return err(".blend: demasiados objetos");
    }
    // Dirección antigua → id de escena, para padres.
    let mut id_por_direccion: BTreeMap<u64, String> = BTreeMap::new();
    for (i, bloque) in objetos_bloque.iter().enumerate() {
        if let Some((st, d)) = b.instancia(bloque, 0) {
            let nombre = b.nombre_id(st, d);
            let id = if nombre.is_empty() {
                format!("blend-{i}")
            } else {
                nombre
            };
            id_por_direccion.insert(bloque.direccion, id);
        }
    }
    let mut escena = Escena::default();
    let mut hay_camara = false;
    for bloque in &objetos_bloque {
        let Some((st, d)) = b.instancia(bloque, 0) else {
            continue;
        };
        let nombre = id_por_direccion
            .get(&bloque.direccion)
            .cloned()
            .unwrap_or_default();
        let tipo = b.i16_campo(st, d, "type").unwrap_or(0);
        let loc = b.f32s(st, d, "loc").unwrap_or_else(|| vec![0.0; 3]);
        let rot = b.f32s(st, d, "rot").unwrap_or_else(|| vec![0.0; 3]);
        let size = b.f32s(st, d, "size").unwrap_or_else(|| vec![1.0; 3]);
        let transform = Transform {
            pos: a_escena([
                f64::from(loc.first().copied().unwrap_or(0.0)),
                f64::from(loc.get(1).copied().unwrap_or(0.0)),
                f64::from(loc.get(2).copied().unwrap_or(0.0)),
            ]),
            rot_deg: [
                f64::from(rot.first().copied().unwrap_or(0.0)).to_degrees(),
                f64::from(rot.get(2).copied().unwrap_or(0.0)).to_degrees(),
                -f64::from(rot.get(1).copied().unwrap_or(0.0)).to_degrees(),
            ],
            scale: [
                f64::from(size.first().copied().unwrap_or(1.0)),
                f64::from(size.get(2).copied().unwrap_or(1.0)),
                f64::from(size.get(1).copied().unwrap_or(1.0)),
            ],
        };
        // Abstenciones nombradas por objeto: modificadores (incl.
        // Geometry Nodes), constraints y física no se evalúan.
        if let Some(primero) = b.lista_primero(st, d, "modifiers").filter(|p| *p != 0) {
            for modificador in b.cadena(primero, 256) {
                let struct_nombre = b
                    .struct_de(modificador)
                    .map(|s| s.nombre.as_str())
                    .unwrap_or("?");
                inv.abstiene.push(format!(
                    "«{nombre}»: modificador {} no se evalúa; entra la malla base sin aplicar",
                    nombre_modificador(struct_nombre)
                ));
            }
        }
        if b.lista_primero(st, d, "constraints")
            .is_some_and(|p| p != 0)
        {
            inv.abstiene.push(format!(
                "«{nombre}»: constraints no se evalúan; entra su transformada guardada"
            ));
        }
        if b.puntero_campo(st, d, "rigidbody_object")
            .is_some_and(|p| p != 0)
            || b.puntero_campo(st, d, "softbody").is_some_and(|p| p != 0)
        {
            inv.abstiene.push(format!(
                "«{nombre}»: física (rigid/soft body) no se simula; entra la malla base"
            ));
        }
        let padre = b
            .puntero_campo(st, d, "parent")
            .filter(|p| *p != 0)
            .and_then(|p| id_por_direccion.get(&p).cloned());
        let datos_bloque = b.puntero_campo(st, d, "data").and_then(|p| b.bloque_en(p));
        match tipo {
            1 => {
                // Malla.
                let geometria = datos_bloque.and_then(|mb| malla_de(&b, mb, &mut inv, &nombre));
                let material = datos_bloque
                    .and_then(|mb| {
                        let (mst, md) = b.instancia(mb, 0)?;
                        let totcol = b.i16_campo(mst, md, "totcol").unwrap_or(0);
                        if totcol > 1 {
                            inv.abstiene.push(format!(
                                "«{nombre}»: {totcol} ranuras de material; entra la primera, el resto se abstiene"
                            ));
                        }
                        let arreglo = b.puntero_campo(mst, md, "mat").and_then(|p| b.bloque_en(p))?;
                        let s = &b.datos[arreglo.datos.clone()];
                        if s.len() < b.puntero {
                            return None;
                        }
                        let dir = b.direccion(s);
                        b.bloque_en(dir)
                    })
                    .map(|mb| material_de(&b, mb, &mut inv, &nombre))
                    .unwrap_or_default();
                let claves = animacion_de(&b, st, d, &transform, fps, &mut inv, &nombre);
                inv.conserva.push(format!(
                    "objeto «{nombre}»: transformada{}",
                    if claves.is_empty() {
                        ""
                    } else {
                        " y animación"
                    }
                ));
                escena.objetos.push(Objeto {
                    id: nombre.clone(),
                    nombre,
                    padre,
                    geometria,
                    material,
                    transform,
                    claves,
                    visible: true,
                    proyecta_sombra: true,
                    recibe_sombra: true,
                });
            }
            0 => {
                // Vacío/grupo: solo transformada.
                let claves = animacion_de(&b, st, d, &transform, fps, &mut inv, &nombre);
                inv.conserva
                    .push(format!("vacío «{nombre}»: transformada y jerarquía"));
                escena.objetos.push(Objeto {
                    id: nombre.clone(),
                    nombre,
                    padre,
                    geometria: None,
                    material: Material::default(),
                    transform,
                    claves,
                    visible: true,
                    proyecta_sombra: false,
                    recibe_sombra: false,
                });
            }
            10 => {
                // Cámara: posición y FOV desde lens/sensor; el
                // objetivo se deriva de su rotación guardada.
                if hay_camara {
                    inv.abstiene.push(format!(
                        "cámara «{nombre}»: segunda cámara se abstiene; entra la primera"
                    ));
                    continue;
                }
                hay_camara = true;
                let mut fov = 50.0f64;
                if let Some(cb) = datos_bloque {
                    if let Some((cst, cd)) = b.instancia(cb, 0) {
                        let lens = b.f32s(cst, cd, "lens").and_then(|v| v.first().copied());
                        let sensor = b
                            .f32s(cst, cd, "sensor_x")
                            .and_then(|v| v.first().copied())
                            .unwrap_or(36.0);
                        if let Some(lens) = lens.filter(|l| *l > 0.0) {
                            fov = (2.0 * (f64::from(sensor) / (2.0 * f64::from(lens))).atan())
                                .to_degrees();
                        }
                    }
                }
                escena.camara.pos = transform.pos;
                escena.camara.fov_deg = fov.clamp(5.0, 170.0);
                // Dirección -Z local de cámara Blender en ejes escena.
                let (rx, ry, rz) = (
                    f64::from(rot.first().copied().unwrap_or(0.0)),
                    f64::from(rot.get(1).copied().unwrap_or(0.0)),
                    f64::from(rot.get(2).copied().unwrap_or(0.0)),
                );
                let dir_blender = [-(rz.sin() * rx.cos() + 0.0), rz.cos() * rx.cos(), rx.sin()];
                let _ = ry;
                let dir = a_escena(dir_blender);
                escena.camara.target = [
                    transform.pos[0] + dir[0],
                    transform.pos[1] + dir[1],
                    transform.pos[2] + dir[2],
                ];
                inv.transforma.push(format!(
                    "cámara «{nombre}»: posición y FOV {fov:.1}° desde lens/sensor; objetivo derivado de la rotación guardada"
                ));
            }
            11 => {
                // Luz: tipo/energía/color del bloque LA.
                let (mut clase, mut energia, mut color) = (0i16, 1.0f32, [1.0f32; 3]);
                if let Some(lb) = datos_bloque {
                    if let Some((lst, ld)) = b.instancia(lb, 0) {
                        clase = b.i16_campo(lst, ld, "type").unwrap_or(0);
                        energia = b
                            .f32s(lst, ld, "energy")
                            .and_then(|v| v.first().copied())
                            .unwrap_or(1.0);
                        if let Some(c) = b.f32s(lst, ld, "r") {
                            color[0] = c.first().copied().unwrap_or(1.0);
                        }
                        if let Some(c) = b.f32s(lst, ld, "g") {
                            color[1] = c.first().copied().unwrap_or(1.0);
                        }
                        if let Some(c) = b.f32s(lst, ld, "b") {
                            color[2] = c.first().copied().unwrap_or(1.0);
                        }
                    }
                }
                let tipo_luz = match clase {
                    1 => LuzTipo::Direccional {
                        dir: [0.0, -1.0, 0.0],
                        color,
                        intensidad: energia,
                        sombra: true,
                    },
                    _ => LuzTipo::Puntual {
                        pos: transform.pos,
                        color,
                        intensidad: energia,
                        alcance: 0.0,
                    },
                };
                if clase != 0 && clase != 1 {
                    inv.abstiene.push(format!(
                        "luz «{nombre}»: tipo Blender {clase} (spot/área) entra como puntual declarada"
                    ));
                }
                inv.conserva
                    .push(format!("luz «{nombre}»: posición, color y energía"));
                escena.luces.push(Luz {
                    id: nombre,
                    tipo: tipo_luz,
                    claves_intensidad: Vec::new(),
                    claves: Vec::new(),
                });
            }
            otro => {
                let que = match otro {
                    2 => "curva",
                    3 => "superficie",
                    4 => "fuente/texto",
                    5 => "metaball",
                    25 => "armadura",
                    _ => "objeto de tipo no representado",
                };
                inv.abstiene.push(format!(
                    "«{nombre}»: {que} (tipo Blender {otro}) no entra en la escena; conviértelo a malla en Blender o exporta glTF"
                ));
            }
        }
    }
    let materiales = b.bloques.iter().filter(|x| &x.codigo == b"MA\0\0").count();
    if materiales > 0 {
        inv.abstiene.push(format!(
            "materiales: {materiales} bloque(s) en el archivo; entra el color difuso de la primera ranura enlazada y los shaders no se evalúan"
        ));
    }
    if escena.objetos.is_empty() && escena.luces.is_empty() {
        inv.abstiene
            .push("ningún objeto representable en el .blend; no se crea pieza".into());
    }
    Ok((escena, inv.firmar()?))
}

/// Como `op_importar_obj`: exige el digest del inventario aprobado
/// y produce la edición journaled (undo exacto por el journal).
pub fn op_importar_blend(
    id: &str,
    datos: &[u8],
    fps: f64,
    start: u64,
    end: u64,
    inventario_digest: &str,
) -> Result<commands::Edit> {
    if end <= start {
        return err("Interop: intervalo vacío para importar .blend");
    }
    let (mut escena, inv) = importar_blend(datos, fps)?;
    if inv.digest != inventario_digest {
        return err(
            "Interop: el inventario cambió desde la revisión; aprueba qué se conserva, transforma y abstiene antes de importar",
        );
    }
    escena.start = 0;
    escena.end = end - start;
    let pieza = panel3d::PiezaEscena3d {
        start,
        end,
        escena,
        expresiones: vec![],
    };
    panel3d::validar_pieza(&pieza)?;
    let payload = serde_json::to_value(&pieza)?;
    let mut motivos = inv.motivos("importar de Blender (.blend)");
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Constructor de `.blend` sintético mínimo (64 bits, LE) con el
    /// mismo esquema SDNA que lee el parser: prueba sin Blender.
    struct Constructor {
        structs: Vec<(&'static str, Vec<(&'static str, &'static str)>)>,
        bloques: Vec<([u8; 4], usize, usize, Vec<u8>, u64)>,
        siguiente_dir: u64,
    }

    impl Constructor {
        fn nuevo() -> Self {
            let structs = vec![
                ("ID", vec![("char", "name[66]")]),
                ("ListBase", vec![("void", "*first"), ("void", "*last")]),
                (
                    "Object",
                    vec![
                        ("ID", "id"),
                        ("short", "type"),
                        ("float", "loc[3]"),
                        ("float", "rot[3]"),
                        ("float", "size[3]"),
                        ("Object", "*parent"),
                        ("void", "*data"),
                        ("ListBase", "modifiers"),
                        ("ListBase", "constraints"),
                        ("AnimData", "*adt"),
                        ("void", "*rigidbody_object"),
                        ("void", "*softbody"),
                    ],
                ),
                (
                    "Mesh",
                    vec![
                        ("ID", "id"),
                        ("int", "totvert"),
                        ("int", "totpoly"),
                        ("short", "totcol"),
                        ("MVert", "*mvert"),
                        ("MLoop", "*mloop"),
                        ("MPoly", "*mpoly"),
                        ("MLoopUV", "*mloopuv"),
                        ("Material", "**mat"),
                    ],
                ),
                (
                    "MVert",
                    vec![("float", "co[3]"), ("short", "no[3]"), ("char", "flag")],
                ),
                ("MLoop", vec![("int", "v"), ("int", "e")]),
                (
                    "MPoly",
                    vec![
                        ("int", "loopstart"),
                        ("int", "totloop"),
                        ("short", "mat_nr"),
                    ],
                ),
                ("MLoopUV", vec![("float", "uv[2]"), ("int", "flag")]),
                (
                    "Material",
                    vec![
                        ("ID", "id"),
                        ("float", "diffuse_color[4]"),
                        ("float", "metallic"),
                        ("float", "roughness"),
                        ("void", "*nodetree"),
                    ],
                ),
                (
                    "ModifierData",
                    vec![
                        ("ModifierData", "*next"),
                        ("char", "name[64]"),
                        ("int", "type"),
                    ],
                ),
                (
                    "NodesModifierData",
                    vec![("ModifierData", "modifier"), ("void", "*node_group")],
                ),
                ("AnimData", vec![("bAction", "*action")]),
                ("bAction", vec![("ID", "id"), ("ListBase", "curves")]),
                (
                    "FCurve",
                    vec![
                        ("FCurve", "*next"),
                        ("char", "*rna_path"),
                        ("int", "array_index"),
                        ("BezTriple", "*bezt"),
                        ("int", "totvert"),
                    ],
                ),
                ("BezTriple", vec![("float", "vec[3][3]"), ("float", "alfa")]),
                (
                    "Camera",
                    vec![("ID", "id"), ("float", "lens"), ("float", "sensor_x")],
                ),
                (
                    "Lamp",
                    vec![
                        ("ID", "id"),
                        ("short", "type"),
                        ("float", "energy"),
                        ("float", "r"),
                        ("float", "g"),
                        ("float", "b"),
                    ],
                ),
            ];
            Self {
                structs,
                bloques: Vec::new(),
                siguiente_dir: 0x10000,
            }
        }

        fn tamano_tipo<'t>(&self, tipo: &'t str, vistos: &mut Vec<&'t str>) -> usize {
            match tipo {
                "char" => 1,
                "short" => 2,
                "int" | "float" => 4,
                "void" => 0,
                otro => {
                    if vistos.contains(&otro) {
                        return 0;
                    }
                    vistos.push(otro);
                    let campos = &self.structs.iter().find(|(n, _)| *n == otro).unwrap().1;
                    campos
                        .iter()
                        .map(|(t, nombre)| self.tamano_campo(t, nombre, vistos))
                        .sum()
                }
            }
        }
        fn tamano_campo<'t>(
            &self,
            tipo: &'t str,
            nombre: &str,
            vistos: &mut Vec<&'t str>,
        ) -> usize {
            if nombre.contains('*') {
                return 8;
            }
            let (_, dims, _) = analizar_nombre(nombre);
            self.tamano_tipo(tipo, vistos) * dims.iter().product::<usize>().max(1)
        }
        fn desplazamiento(&self, struct_nombre: &str, campo: &str) -> usize {
            let campos = &self
                .structs
                .iter()
                .find(|(n, _)| *n == struct_nombre)
                .unwrap()
                .1;
            let mut pos = 0;
            for (t, nombre) in campos {
                let (limpio, _, _) = analizar_nombre(nombre);
                if limpio == campo {
                    return pos;
                }
                pos += self.tamano_campo(t, nombre, &mut Vec::new());
            }
            panic!("campo {campo} no está en {struct_nombre}");
        }
        fn instancia(&self, struct_nombre: &str) -> Vec<u8> {
            vec![0u8; self.tamano_tipo(struct_nombre, &mut Vec::new())]
        }
        fn poner_id(&self, datos: &mut [u8], struct_nombre: &str, nombre: &str) {
            let base = self.desplazamiento(struct_nombre, "id");
            datos[base..base + nombre.len()].copy_from_slice(nombre.as_bytes());
        }
        fn poner_f32(&self, d: &mut [u8], s: &str, campo: &str, indice: usize, v: f32) {
            let pos = self.desplazamiento(s, campo) + indice * 4;
            d[pos..pos + 4].copy_from_slice(&v.to_le_bytes());
        }
        fn poner_i32(&self, d: &mut [u8], s: &str, campo: &str, v: i32) {
            let pos = self.desplazamiento(s, campo);
            d[pos..pos + 4].copy_from_slice(&v.to_le_bytes());
        }
        fn poner_i16(&self, d: &mut [u8], s: &str, campo: &str, v: i16) {
            let pos = self.desplazamiento(s, campo);
            d[pos..pos + 2].copy_from_slice(&v.to_le_bytes());
        }
        fn poner_ptr(&self, d: &mut [u8], s: &str, campo: &str, v: u64) {
            let pos = self.desplazamiento(s, campo);
            d[pos..pos + 8].copy_from_slice(&v.to_le_bytes());
        }
        fn bloque(
            &mut self,
            codigo: &[u8; 4],
            struct_nombre: &str,
            cantidad: usize,
            datos: Vec<u8>,
        ) -> u64 {
            let sdna = self
                .structs
                .iter()
                .position(|(n, _)| *n == struct_nombre)
                .unwrap();
            let dir = self.siguiente_dir;
            self.siguiente_dir += 0x1000;
            self.bloques.push((*codigo, sdna, cantidad, datos, dir));
            dir
        }
        fn datos_crudos(&mut self, datos: Vec<u8>) -> u64 {
            // DATA sin struct relevante: sdna 0 (ID), cantidad 1.
            let dir = self.siguiente_dir;
            self.siguiente_dir += 0x1000;
            self.bloques.push((*b"DATA", 0, 1, datos, dir));
            dir
        }
        fn terminar(mut self) -> Vec<u8> {
            // SDNA.
            let mut nombres: Vec<String> = Vec::new();
            let mut tipos: Vec<String> = Vec::new();
            for (nombre, campos) in &self.structs {
                if !tipos.contains(&nombre.to_string()) {
                    tipos.push(nombre.to_string());
                }
                for (t, n) in campos {
                    if !tipos.contains(&t.to_string()) {
                        tipos.push(t.to_string());
                    }
                    if !nombres.contains(&n.to_string()) {
                        nombres.push(n.to_string());
                    }
                }
            }
            let mut sdna = Vec::new();
            sdna.extend_from_slice(b"SDNA");
            sdna.extend_from_slice(b"NAME");
            sdna.extend_from_slice(&(nombres.len() as u32).to_le_bytes());
            for n in &nombres {
                sdna.extend_from_slice(n.as_bytes());
                sdna.push(0);
            }
            while sdna.len() % 4 != 0 {
                sdna.push(0);
            }
            sdna.extend_from_slice(b"TYPE");
            sdna.extend_from_slice(&(tipos.len() as u32).to_le_bytes());
            for t in &tipos {
                sdna.extend_from_slice(t.as_bytes());
                sdna.push(0);
            }
            while sdna.len() % 4 != 0 {
                sdna.push(0);
            }
            sdna.extend_from_slice(b"TLEN");
            for t in &tipos {
                let tam = self.tamano_tipo(t, &mut Vec::new());
                sdna.extend_from_slice(&(tam as u16).to_le_bytes());
            }
            while sdna.len() % 4 != 0 {
                sdna.push(0);
            }
            sdna.extend_from_slice(b"STRC");
            sdna.extend_from_slice(&(self.structs.len() as u32).to_le_bytes());
            for (nombre, campos) in &self.structs {
                let ti = tipos.iter().position(|t| t == nombre).unwrap();
                sdna.extend_from_slice(&(ti as u16).to_le_bytes());
                sdna.extend_from_slice(&(campos.len() as u16).to_le_bytes());
                for (t, n) in campos {
                    let ti = tipos.iter().position(|x| x == t).unwrap();
                    let ni = nombres.iter().position(|x| x == n).unwrap();
                    sdna.extend_from_slice(&(ti as u16).to_le_bytes());
                    sdna.extend_from_slice(&(ni as u16).to_le_bytes());
                }
            }
            let dir_sdna = self.siguiente_dir;
            self.bloques.push((*b"DNA1", 0, 1, sdna, dir_sdna));
            self.bloques.push((*b"ENDB", 0, 1, Vec::new(), 0));
            let mut out = Vec::new();
            out.extend_from_slice(b"BLENDER-v405");
            for (codigo, sdna_idx, cantidad, datos, dir) in &self.bloques {
                out.extend_from_slice(codigo);
                out.extend_from_slice(&(datos.len() as u32).to_le_bytes());
                out.extend_from_slice(&dir.to_le_bytes());
                out.extend_from_slice(&(*sdna_idx as u32).to_le_bytes());
                out.extend_from_slice(&(*cantidad as u32).to_le_bytes());
                out.extend_from_slice(datos);
            }
            out
        }
    }

    fn blend_sintetico() -> Vec<u8> {
        let mut c = Constructor::nuevo();
        // Tetraedro: 4 vértices, 4 caras triangulares, UV.
        let verts = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ];
        let mut mv = Vec::new();
        for v in verts {
            let mut d = c.instancia("MVert");
            for (i, x) in v.iter().enumerate() {
                c.poner_f32(&mut d, "MVert", "co", i, *x);
            }
            mv.extend_from_slice(&d);
        }
        let dir_mv = c.bloque(b"DATA", "MVert", 4, mv);
        let caras = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
        let mut ml = Vec::new();
        let mut muv = Vec::new();
        for cara in caras {
            for (k, v) in cara.iter().enumerate() {
                let mut d = c.instancia("MLoop");
                c.poner_i32(&mut d, "MLoop", "v", *v);
                ml.extend_from_slice(&d);
                let mut u = c.instancia("MLoopUV");
                c.poner_f32(&mut u, "MLoopUV", "uv", 0, k as f32 * 0.5);
                c.poner_f32(&mut u, "MLoopUV", "uv", 1, 0.25);
                muv.extend_from_slice(&u);
            }
        }
        let dir_ml = c.bloque(b"DATA", "MLoop", 12, ml);
        let dir_muv = c.bloque(b"DATA", "MLoopUV", 12, muv);
        let mut mp = Vec::new();
        for i in 0..4 {
            let mut d = c.instancia("MPoly");
            c.poner_i32(&mut d, "MPoly", "loopstart", i * 3);
            c.poner_i32(&mut d, "MPoly", "totloop", 3);
            mp.extend_from_slice(&d);
        }
        let dir_mp = c.bloque(b"DATA", "MPoly", 4, mp);
        // Material con nodos: entra color difuso, shader se abstiene.
        let dir_nodos = c.datos_crudos(vec![1, 2, 3, 4]);
        let mut mat = c.instancia("Material");
        c.poner_id(&mut mat, "Material", "MARojo");
        c.poner_f32(&mut mat, "Material", "diffuse_color", 0, 1.0);
        c.poner_f32(&mut mat, "Material", "diffuse_color", 3, 1.0);
        c.poner_f32(&mut mat, "Material", "metallic", 0, 0.5);
        c.poner_f32(&mut mat, "Material", "roughness", 0, 0.25);
        c.poner_ptr(&mut mat, "Material", "nodetree", dir_nodos);
        let dir_mat = c.bloque(b"MA\0\0", "Material", 1, mat);
        let dir_arreglo_mat = c.datos_crudos(dir_mat.to_le_bytes().to_vec());
        let mut mesh = c.instancia("Mesh");
        c.poner_id(&mut mesh, "Mesh", "METetra");
        c.poner_i32(&mut mesh, "Mesh", "totvert", 4);
        c.poner_i32(&mut mesh, "Mesh", "totpoly", 4);
        c.poner_i16(&mut mesh, "Mesh", "totcol", 1);
        c.poner_ptr(&mut mesh, "Mesh", "mvert", dir_mv);
        c.poner_ptr(&mut mesh, "Mesh", "mloop", dir_ml);
        c.poner_ptr(&mut mesh, "Mesh", "mpoly", dir_mp);
        c.poner_ptr(&mut mesh, "Mesh", "mloopuv", dir_muv);
        c.poner_ptr(&mut mesh, "Mesh", "mat", dir_arreglo_mat);
        let dir_mesh = c.bloque(b"ME\0\0", "Mesh", 1, mesh);
        // Animación: location.x frame 1→1, frame 25→5; hide_render abstiene.
        let mut bezt = Vec::new();
        for (frame, valor) in [(1.0f32, 1.0f32), (25.0, 5.0)] {
            let mut d = c.instancia("BezTriple");
            c.poner_f32(&mut d, "BezTriple", "vec", 3, frame);
            c.poner_f32(&mut d, "BezTriple", "vec", 4, valor);
            bezt.extend_from_slice(&d);
        }
        let dir_bezt = c.bloque(b"DATA", "BezTriple", 2, bezt);
        let dir_ruta = c.datos_crudos(b"location\0".to_vec());
        let dir_ruta2 = c.datos_crudos(b"hide_render\0".to_vec());
        let mut curva2 = c.instancia("FCurve");
        c.poner_ptr(&mut curva2, "FCurve", "rna_path", dir_ruta2);
        let dir_curva2 = c.bloque(b"DATA", "FCurve", 1, curva2);
        let mut curva = c.instancia("FCurve");
        c.poner_ptr(&mut curva, "FCurve", "next", dir_curva2);
        c.poner_ptr(&mut curva, "FCurve", "rna_path", dir_ruta);
        c.poner_ptr(&mut curva, "FCurve", "bezt", dir_bezt);
        c.poner_i32(&mut curva, "FCurve", "totvert", 2);
        let dir_curva = c.bloque(b"DATA", "FCurve", 1, curva);
        let mut accion = c.instancia("bAction");
        c.poner_id(&mut accion, "bAction", "ACMov");
        c.poner_ptr(&mut accion, "bAction", "curves", dir_curva);
        let dir_accion = c.bloque(b"AC\0\0", "bAction", 1, accion);
        let mut adt = c.instancia("AnimData");
        c.poner_ptr(&mut adt, "AnimData", "action", dir_accion);
        let dir_adt = c.bloque(b"DATA", "AnimData", 1, adt);
        // Geometry Nodes: abstención nombrada.
        let modificador = c.instancia("NodesModifierData");
        let dir_mod = c.bloque(b"DATA", "NodesModifierData", 1, modificador);
        // Vacío padre.
        let mut vacio = c.instancia("Object");
        c.poner_id(&mut vacio, "Object", "OBGrupo");
        c.poner_i16(&mut vacio, "Object", "type", 0);
        for i in 0..3 {
            c.poner_f32(&mut vacio, "Object", "size", i, 1.0);
        }
        let dir_vacio = c.bloque(b"OB\0\0", "Object", 1, vacio);
        // Objeto malla.
        let mut obj = c.instancia("Object");
        c.poner_id(&mut obj, "Object", "OBTetra");
        c.poner_i16(&mut obj, "Object", "type", 1);
        c.poner_f32(&mut obj, "Object", "loc", 0, 1.0);
        c.poner_f32(&mut obj, "Object", "loc", 1, 2.0);
        c.poner_f32(&mut obj, "Object", "loc", 2, 3.0);
        for i in 0..3 {
            c.poner_f32(&mut obj, "Object", "size", i, 1.0);
        }
        c.poner_ptr(&mut obj, "Object", "parent", dir_vacio);
        c.poner_ptr(&mut obj, "Object", "data", dir_mesh);
        c.poner_ptr(&mut obj, "Object", "modifiers", dir_mod);
        c.poner_ptr(&mut obj, "Object", "adt", dir_adt);
        c.bloque(b"OB\0\0", "Object", 1, obj);
        // Cámara y luz.
        let mut cam = c.instancia("Camera");
        c.poner_id(&mut cam, "Camera", "CACam");
        c.poner_f32(&mut cam, "Camera", "lens", 0, 50.0);
        c.poner_f32(&mut cam, "Camera", "sensor_x", 0, 36.0);
        let dir_cam = c.bloque(b"CA\0\0", "Camera", 1, cam);
        let mut obj_cam = c.instancia("Object");
        c.poner_id(&mut obj_cam, "Object", "OBCamara");
        c.poner_i16(&mut obj_cam, "Object", "type", 10);
        c.poner_f32(&mut obj_cam, "Object", "loc", 1, -6.0);
        c.poner_f32(&mut obj_cam, "Object", "loc", 2, 2.0);
        for i in 0..3 {
            c.poner_f32(&mut obj_cam, "Object", "size", i, 1.0);
        }
        c.poner_ptr(&mut obj_cam, "Object", "data", dir_cam);
        c.bloque(b"OB\0\0", "Object", 1, obj_cam);
        let mut lamp = c.instancia("Lamp");
        c.poner_id(&mut lamp, "Lamp", "LALuz");
        c.poner_f32(&mut lamp, "Lamp", "energy", 0, 800.0);
        c.poner_f32(&mut lamp, "Lamp", "r", 0, 1.0);
        c.poner_f32(&mut lamp, "Lamp", "g", 0, 0.9);
        c.poner_f32(&mut lamp, "Lamp", "b", 0, 0.8);
        let dir_lamp = c.bloque(b"LA\0\0", "Lamp", 1, lamp);
        let mut obj_luz = c.instancia("Object");
        c.poner_id(&mut obj_luz, "Object", "OBLuz");
        c.poner_i16(&mut obj_luz, "Object", "type", 11);
        c.poner_f32(&mut obj_luz, "Object", "loc", 2, 5.0);
        for i in 0..3 {
            c.poner_f32(&mut obj_luz, "Object", "size", i, 1.0);
        }
        c.poner_ptr(&mut obj_luz, "Object", "data", dir_lamp);
        c.bloque(b"OB\0\0", "Object", 1, obj_luz);
        // Curva: abstención nombrada.
        let mut curva_obj = c.instancia("Object");
        c.poner_id(&mut curva_obj, "Object", "OBCurva");
        c.poner_i16(&mut curva_obj, "Object", "type", 2);
        for i in 0..3 {
            c.poner_f32(&mut curva_obj, "Object", "size", i, 1.0);
        }
        c.bloque(b"OB\0\0", "Object", 1, curva_obj);
        c.terminar()
    }

    #[test]
    fn blend_objetos_malla_material_animacion_e_inventario() {
        let datos = blend_sintetico();
        let (escena, inv) = importar_blend(&datos, 24.0).unwrap();
        assert_eq!(escena.objetos.len(), 2, "{inv:?}");
        let tetra = escena.objetos.iter().find(|o| o.id == "Tetra").unwrap();
        assert_eq!(tetra.padre.as_deref(), Some("Grupo"));
        assert_eq!(tetra.transform.pos, [1.0, 3.0, -2.0]);
        let geo = tetra.geometria.as_ref().unwrap();
        assert_eq!(geo.triangulos(), 4);
        assert_eq!(tetra.material.base, [1.0, 0.0, 0.0]);
        assert!((tetra.material.metalness - 0.5).abs() < 1e-6);
        assert!((tetra.material.roughness - 0.25).abs() < 1e-6);
        assert_eq!(tetra.claves.len(), 2);
        assert_eq!(tetra.claves[0].frame, 0);
        assert_eq!(tetra.claves[0].pos[0], 1.0);
        assert_eq!(tetra.claves[1].frame, 24);
        assert_eq!(tetra.claves[1].pos[0], 5.0);
        assert_eq!(escena.camara.pos, [0.0, 2.0, 6.0]);
        assert!(
            (escena.camara.fov_deg - 39.6).abs() < 0.2,
            "{}",
            escena.camara.fov_deg
        );
        assert_eq!(escena.luces.len(), 1);
        for esperado in ["Geometry Nodes", "nodos/shader", "hide_render", "curva"] {
            assert!(
                inv.abstiene.iter().any(|a| a.contains(esperado)),
                "falta abstención «{esperado}»: {:?}",
                inv.abstiene
            );
        }
        assert!(inv.transforma.iter().any(|t| t.contains("triángulos")));
        assert!(inv.conserva.iter().any(|t| t.contains("SDNA")));
        // Sin aprobar el inventario exacto no entra al journal.
        assert!(op_importar_blend("esc:blend", &datos, 24.0, 0, 48, &"0".repeat(64)).is_err());
        assert!(op_importar_blend("esc:blend", &datos, 24.0, 0, 48, &inv.digest).is_ok());
    }

    #[test]
    fn blend_rechazos_nombrados() {
        assert!(importar_blend(b"no es blend", 24.0).is_err());
        let gzip = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let e = importar_blend(&gzip, 24.0).unwrap_err();
        assert!(e.to_string().contains("comprimido"), "{e}");
        let mut truncado = blend_sintetico();
        truncado.truncate(truncado.len() / 2);
        assert!(importar_blend(&truncado, 24.0).is_err());
    }
}
