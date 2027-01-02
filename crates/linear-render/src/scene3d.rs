//! Escena 3D propia en Rust (fase 3D, 2026-12-28): el núcleo tipo
//! Blender del editor, determinista y sin IA ni dependencias nuevas.
//!
//! Qué es: escena completa serializable (cámara perspectiva/ortográfica
//! con keyframes, luces ambiente/direccional/puntual/spot con sombras
//! direccionales PCF, primitivas subdivididas e importación OBJ,
//! materiales PBR simplificado GGX con metalness/roughness/opacidad/
//! emisivo/checker procedural, textura de imagen y mapa de relieve
//! (tangente/bitangente desde UV, RGB crudo sin sRGB) (RGBA sRGB en el
//! documento, muestreo bilineal con envoltura declarada por eje), jerarquía padre-hijo, animación por
//! keyframes con easing bezier en frames locales τ) y rasterizador CPU
//! de referencia: clipping near/far en espacio de vista, interpolación
//! perspectiva-correcta, z-buffer, transparentes ordenados, SSAA 1/2/4
//! y render por región bit-idéntico al frame completo (preview=export
//! por construcción: misma preparación, misma matemática por píxel).
//!
//! Qué no es (honesto, ver docs/ESCENA-3D.md): no hay modelado
//! esculpido, rigging, simulaciones, GI ni path tracing; el sombreado
//! es GGX directo + ambiente, y las sombras son shadow maps
//! direccionales. Todo lo que no valida o supera presupuesto se
//! abstiene con motivo; nunca se sustituye por otra cosa en silencio.
#![forbid(unsafe_code)]
use crate::compositor::Pixel;
use douno_core::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_OBJETOS: usize = 256;
pub const MAX_LUCES: usize = 32;
pub const MAX_TRIANGULOS: usize = 262_144;
pub const MAX_CLAVES: usize = 4096;
pub const MAX_PROFUNDIDAD: usize = 32;
/// Presupuesto de trabajo del rasterizador (píxeles testeados por
/// región), el mismo orden que `nodal::mesh3d`.
pub const MAX_TESTEADOS: u64 = 268_435_456;
/// Presupuesto de texturas de imagen: por textura y por escena
/// (píxeles RGBA8; el journal las lleva en base64 autocontenido).
pub const MAX_PIXELES_TEXTURA: usize = 4_194_304;
pub const MAX_PIXELES_TEXTURAS_ESCENA: usize = 16_777_216;
pub const MAX_LADO_TEXTURA: u32 = 4096;

fn err(s: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    std::io::Error::other(s.into()).into()
}
fn uno() -> f64 {
    1.
}
fn escala_uno() -> [f64; 3] {
    [1., 1., 1.]
}
fn arriba() -> [f64; 3] {
    [0., 1., 0.]
}
fn fov_defecto() -> f64 {
    50.
}
fn cerca_defecto() -> f64 {
    0.1
}
fn lejos_defecto() -> f64 {
    100.
}
fn verdadero() -> bool {
    true
}
fn bezier_suave() -> [f32; 4] {
    [0.42, 0., 0.58, 1.]
}
fn res_sombra_defecto() -> usize {
    1024
}
fn muestras_defecto() -> u8 {
    1
}

// ------------------------------------------------------------------ tipos
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    #[serde(default)]
    pub pos: [f64; 3],
    /// Euler XYZ en grados; R = Rz·Ry·Rx (documentado y testeado).
    #[serde(default)]
    pub rot_deg: [f64; 3],
    #[serde(default = "escala_uno")]
    pub scale: [f64; 3],
}
impl Default for Transform {
    fn default() -> Self {
        Self {
            pos: [0.; 3],
            rot_deg: [0.; 3],
            scale: [1.; 3],
        }
    }
}

/// Modo de interpolación del segmento que *llega* a una clave, como
/// en el editor de curvas de Blender/AE: `bezier` (easing temporal
/// con la curva de la clave, el comportamiento histórico), `lineal`
/// (velocidad constante, ignora el bezier) y `hold` (mantiene el
/// valor anterior y salta en la clave: cortes y poses escalonadas de
/// motion graphics). Por defecto `bezier` y no se serializa, así que
/// los payloads/journal anteriores quedan bit-idénticos.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Interpolacion {
    #[default]
    Bezier,
    Lineal,
    Hold,
}
fn es_bezier(m: &Interpolacion) -> bool {
    *m == Interpolacion::Bezier
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ClaveObjeto {
    /// Frame local a la escena (τ de la pieza).
    pub frame: u64,
    #[serde(default)]
    pub pos: [f64; 3],
    #[serde(default)]
    pub rot_deg: [f64; 3],
    #[serde(default = "escala_uno")]
    pub scale: [f64; 3],
    /// Easing bezier del segmento que *llega* a esta clave.
    #[serde(default = "bezier_suave")]
    pub bezier: [f32; 4],
    #[serde(default, skip_serializing_if = "es_bezier")]
    pub modo: Interpolacion,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ClaveCamara {
    pub frame: u64,
    pub pos: [f64; 3],
    pub target: [f64; 3],
    #[serde(default = "fov_defecto")]
    pub fov_deg: f64,
    #[serde(default = "bezier_suave")]
    pub bezier: [f32; 4],
    #[serde(default, skip_serializing_if = "es_bezier")]
    pub modo: Interpolacion,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ClaveEscalar {
    pub frame: u64,
    pub valor: f64,
    #[serde(default = "bezier_suave")]
    pub bezier: [f32; 4],
    #[serde(default, skip_serializing_if = "es_bezier")]
    pub modo: Interpolacion,
}

/// Clave de luz: anima posición (puntual/spot), dirección
/// (direccional/spot), color (todas) y ángulo del cono (spot) en τ
/// local. Cada canal presente forma su propia pista: interpola solo
/// entre las claves que lo definen, con el bezier/modo de la clave
/// de llegada de ese canal; un canal sin claves conserva el valor
/// base de la luz. La intensidad sigue en `claves_intensidad`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ClaveLuz {
    pub frame: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angulo_deg: Option<f64>,
    #[serde(default = "bezier_suave")]
    pub bezier: [f32; 4],
    #[serde(default, skip_serializing_if = "es_bezier")]
    pub modo: Interpolacion,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Camara {
    #[serde(default = "camara_pos_defecto")]
    pub pos: [f64; 3],
    #[serde(default)]
    pub target: [f64; 3],
    #[serde(default = "arriba")]
    pub up: [f64; 3],
    #[serde(default = "fov_defecto")]
    pub fov_deg: f64,
    #[serde(default = "cerca_defecto")]
    pub near: f64,
    #[serde(default = "lejos_defecto")]
    pub far: f64,
    #[serde(default)]
    pub ortografica: bool,
    /// Alto del frustum ortográfico en unidades de mundo.
    #[serde(default = "uno")]
    pub orto_alto: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub claves: Vec<ClaveCamara>,
}
fn camara_pos_defecto() -> [f64; 3] {
    [0., 0., 6.]
}
impl Default for Camara {
    fn default() -> Self {
        Self {
            pos: camara_pos_defecto(),
            target: [0.; 3],
            up: arriba(),
            fov_deg: fov_defecto(),
            near: cerca_defecto(),
            far: lejos_defecto(),
            ortografica: false,
            orto_alto: 1.,
            claves: vec![],
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "tipo", rename_all = "snake_case", deny_unknown_fields)]
pub enum LuzTipo {
    Ambiente {
        #[serde(default = "blanco")]
        color: [f32; 3],
        #[serde(default = "uno_f32")]
        intensidad: f32,
    },
    Direccional {
        /// Dirección hacia la que viaja la luz.
        dir: [f64; 3],
        #[serde(default = "blanco")]
        color: [f32; 3],
        #[serde(default = "uno_f32")]
        intensidad: f32,
        #[serde(default)]
        sombra: bool,
    },
    Puntual {
        pos: [f64; 3],
        #[serde(default = "blanco")]
        color: [f32; 3],
        #[serde(default = "uno_f32")]
        intensidad: f32,
        /// 0 = sin corte (inverso cuadrado puro); >0 corte suave.
        #[serde(default)]
        alcance: f64,
    },
    Spot {
        pos: [f64; 3],
        dir: [f64; 3],
        #[serde(default = "blanco")]
        color: [f32; 3],
        #[serde(default = "uno_f32")]
        intensidad: f32,
        #[serde(default)]
        alcance: f64,
        #[serde(default = "angulo_spot")]
        angulo_deg: f64,
        /// 0..1 fracción del cono con caída suave.
        #[serde(default)]
        penumbra: f64,
    },
}
fn blanco() -> [f32; 3] {
    [1.; 3]
}
fn uno_f32() -> f32 {
    1.
}
fn angulo_spot() -> f64 {
    30.
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Luz {
    pub id: String,
    #[serde(flatten)]
    pub tipo: LuzTipo,
    /// Keyframes de multiplicador de intensidad en τ local.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub claves_intensidad: Vec<ClaveEscalar>,
    /// Keyframes de posición/dirección/color/ángulo en τ local.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub claves: Vec<ClaveLuz>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Checker {
    pub color2: [f32; 3],
    /// Celdas por unidad UV.
    #[serde(default = "uno")]
    pub escala: f64,
}

/// Envoltura UV fuera de [0,1]: repetir (tile), borde (clamp al
/// texel extremo) o espejo. Declarada por eje, como el sampler glTF.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EnvolturaTextura {
    #[default]
    Repetir,
    Borde,
    Espejo,
}
fn es_repetir(e: &EnvolturaTextura) -> bool {
    *e == EnvolturaTextura::Repetir
}
fn escala_uv_uno() -> [f64; 2] {
    [1., 1.]
}
fn es_escala_uv_uno(v: &[f64; 2]) -> bool {
    *v == [1., 1.]
}
fn es_cero2(v: &[f64; 2]) -> bool {
    *v == [0., 0.]
}

/// Textura de imagen del material (color base): píxeles RGBA8 sRGB
/// en base64 dentro del documento (journal autocontenido, sin
/// archivos externos que se pierdan). Convención UV de la escena:
/// `v = 1` es la primera fila de la imagen (la de arriba), así las
/// primitivas salen derechas; el intercambio glTF invierte las
/// filas en la frontera, declarado y reversible exacto. El color
/// muestreado (bilineal, decodificado a lineal por texel) multiplica
/// `Material::base` y su alfa multiplica la opacidad, como el
/// `baseColorTexture` de glTF. Transformación UV tipo
/// KHR_texture_transform: `uv' = desplazamiento + R(rotación)·(escala·uv)`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TexturaImagen {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub nombre: String,
    pub ancho: u32,
    pub alto: u32,
    /// RGBA8 sRGB, fila a fila desde arriba, en base64 estándar.
    pub rgba_srgb_b64: String,
    #[serde(default, skip_serializing_if = "es_repetir")]
    pub envoltura_s: EnvolturaTextura,
    #[serde(default, skip_serializing_if = "es_repetir")]
    pub envoltura_t: EnvolturaTextura,
    #[serde(default, skip_serializing_if = "es_cero2")]
    pub desplazamiento_uv: [f64; 2],
    #[serde(default = "escala_uv_uno", skip_serializing_if = "es_escala_uv_uno")]
    pub escala_uv: [f64; 2],
    #[serde(default, skip_serializing_if = "es_cero_f64")]
    pub rotacion_uv_deg: f64,
}
fn es_cero_f64(v: &f64) -> bool {
    *v == 0.
}

const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
fn b64_codificar(datos: &[u8]) -> String {
    let mut out = String::with_capacity(datos.len().div_ceil(3) * 4);
    for c in datos.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        out.push(B64[(b[0] >> 2) as usize] as char);
        out.push(B64[(((b[0] & 3) << 4) | (b[1] >> 4)) as usize] as char);
        out.push(if c.len() > 1 {
            B64[(((b[1] & 15) << 2) | (b[2] >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            B64[(b[2] & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}
fn b64_decodificar(texto: &str, esperado: usize) -> Result<Vec<u8>> {
    let bytes = texto.as_bytes();
    if bytes.len() != esperado.div_ceil(3) * 4 {
        return Err(err(
            "Textura: base64 con longitud que no casa con ancho×alto×4",
        ));
    }
    let valor = |c: u8| -> Result<u32> {
        Ok(match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a' + 26) as u32,
            b'0'..=b'9' => (c - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(err("Textura: base64 inválido")),
        })
    };
    let mut out = Vec::with_capacity(esperado);
    for (i, c) in bytes.chunks(4).enumerate() {
        let ultimo = (i + 1) * 4 == bytes.len();
        let relleno = c.iter().filter(|x| **x == b'=').count();
        if relleno > 0 && (!ultimo || relleno > 2 || c[..4 - relleno].contains(&b'=')) {
            return Err(err("Textura: relleno base64 inválido"));
        }
        let v: Vec<u32> = c
            .iter()
            .map(|x| if *x == b'=' { Ok(0) } else { valor(*x) })
            .collect::<Result<_>>()?;
        // Bits de relleno a cero: la forma canónica es la única que
        // entra, así el digest del journal no tiene variantes.
        if (relleno == 1 && v[2] & 3 != 0) || (relleno == 2 && v[1] & 15 != 0) {
            return Err(err("Textura: base64 no canónico"));
        }
        let n = (v[0] << 18) | (v[1] << 12) | (v[2] << 6) | v[3];
        out.push((n >> 16) as u8);
        if relleno < 2 {
            out.push((n >> 8) as u8);
        }
        if relleno < 1 {
            out.push(n as u8);
        }
    }
    if out.len() != esperado {
        return Err(err("Textura: píxeles que no casan con ancho×alto×4"));
    }
    Ok(out)
}

impl TexturaImagen {
    pub fn desde_rgba(nombre: &str, ancho: u32, alto: u32, rgba: &[u8]) -> Result<Self> {
        let t = Self {
            nombre: nombre.into(),
            ancho,
            alto,
            rgba_srgb_b64: b64_codificar(rgba),
            envoltura_s: EnvolturaTextura::Repetir,
            envoltura_t: EnvolturaTextura::Repetir,
            desplazamiento_uv: [0., 0.],
            escala_uv: [1., 1.],
            rotacion_uv_deg: 0.,
        };
        t.validar()?;
        if rgba.len() != ancho as usize * alto as usize * 4 {
            return Err(err("Textura: RGBA que no casa con ancho×alto×4"));
        }
        Ok(t)
    }
    pub fn pixeles(&self) -> usize {
        self.ancho as usize * self.alto as usize
    }
    /// Píxeles RGBA8 sRGB exactos (decodifica y verifica el base64).
    pub fn rgba(&self) -> Result<Vec<u8>> {
        b64_decodificar(&self.rgba_srgb_b64, self.pixeles() * 4)
    }
    pub fn validar(&self) -> Result<()> {
        if self.ancho == 0
            || self.alto == 0
            || self.ancho > MAX_LADO_TEXTURA
            || self.alto > MAX_LADO_TEXTURA
            || self.pixeles() > MAX_PIXELES_TEXTURA
            || self.nombre.chars().count() > 128
            || self.nombre.chars().any(char::is_control)
            || self
                .desplazamiento_uv
                .iter()
                .any(|v| !v.is_finite() || v.abs() > 1024.)
            || self
                .escala_uv
                .iter()
                .any(|v| !v.is_finite() || *v == 0. || v.abs() > 1024.)
            || !self.rotacion_uv_deg.is_finite()
            || self.rotacion_uv_deg.abs() > 36000.
        {
            return Err(err(format!(
                "Textura «{}» {}×{} fuera de cotas/presupuesto (máx. {MAX_LADO_TEXTURA} por lado, {MAX_PIXELES_TEXTURA} píxeles)",
                self.nombre, self.ancho, self.alto
            )));
        }
        self.rgba().map(|_| ())
    }
    /// Decodifica una vez para muestrear en el render (preview y
    /// salida comparten esta preparación: mismo píxel por construcción).
    pub fn decodificar(&self) -> Result<TexturaDecodificada> {
        self.validar()?;
        let rgba = self.rgba()?;
        let tiene_alfa = rgba.chunks_exact(4).any(|p| p[3] < 255);
        Ok(TexturaDecodificada {
            ancho: self.ancho,
            alto: self.alto,
            rgba,
            envoltura_s: self.envoltura_s,
            envoltura_t: self.envoltura_t,
            desplazamiento_uv: self.desplazamiento_uv,
            escala_uv: self.escala_uv,
            rotacion_uv_deg: self.rotacion_uv_deg,
            tiene_alfa,
            lineal: std::array::from_fn(|i| {
                let v = i as f32 / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            }),
        })
    }
}

/// Textura lista para muestrear: bilineal con centros de texel,
/// decodificación sRGB→lineal por texel antes de interpolar.
#[derive(Clone, Debug)]
pub struct TexturaDecodificada {
    pub ancho: u32,
    pub alto: u32,
    rgba: Vec<u8>,
    envoltura_s: EnvolturaTextura,
    envoltura_t: EnvolturaTextura,
    desplazamiento_uv: [f64; 2],
    escala_uv: [f64; 2],
    rotacion_uv_deg: f64,
    pub tiene_alfa: bool,
    lineal: [f32; 256],
}
impl TexturaDecodificada {
    fn indice(i: i64, n: u32, env: EnvolturaTextura) -> usize {
        let n = n as i64;
        match env {
            EnvolturaTextura::Repetir => i.rem_euclid(n) as usize,
            EnvolturaTextura::Borde => i.clamp(0, n - 1) as usize,
            EnvolturaTextura::Espejo => {
                let m = i.rem_euclid(2 * n);
                if m >= n {
                    (2 * n - 1 - m) as usize
                } else {
                    m as usize
                }
            }
        }
    }
    fn eje(u: f64, n: u32, env: EnvolturaTextura) -> (usize, usize, f64) {
        let x = u * n as f64 - 0.5;
        let i0 = x.floor();
        (
            Self::indice(i0 as i64, n, env),
            Self::indice(i0 as i64 + 1, n, env),
            x - i0,
        )
    }
    fn coordenadas(&self, uv: [f64; 2]) -> (usize, usize, f64, usize, usize, f64) {
        let (su, sv) = (uv[0] * self.escala_uv[0], uv[1] * self.escala_uv[1]);
        let (sen, cos) = self.rotacion_uv_deg.to_radians().sin_cos();
        let u = self.desplazamiento_uv[0] + cos * su - sen * sv;
        let v = self.desplazamiento_uv[1] + sen * su + cos * sv;
        let (x0, x1, fx) = Self::eje(u, self.ancho, self.envoltura_s);
        // v=1 = primera fila (arriba): la coordenada de fila es 1−v.
        let (y0, y1, fy) = Self::eje(1. - v, self.alto, self.envoltura_t);
        (x0, x1, fx, y0, y1, fy)
    }
    /// Muestra de relieve en UV de escena: vector tangente
    /// (x, y, z) en −1..1, bilineal sobre los bytes crudos — un
    /// mapa de relieve no es color y no se decodifica sRGB.
    pub fn muestrear_vector(&self, uv: [f64; 2]) -> [f64; 3] {
        let (x0, x1, fx, y0, y1, fy) = self.coordenadas(uv);
        let texel = |x: usize, y: usize| -> [f64; 3] {
            let p = &self.rgba[(y * self.ancho as usize + x) * 4..][..3];
            std::array::from_fn(|c| f64::from(p[c]) / 255. * 2. - 1.)
        };
        let (a, b, c, d) = (texel(x0, y0), texel(x1, y0), texel(x0, y1), texel(x1, y1));
        std::array::from_fn(|k| {
            (a[k] * (1. - fx) + b[k] * fx) * (1. - fy) + (c[k] * (1. - fx) + d[k] * fx) * fy
        })
    }
    /// Muestra en UV de escena: RGB lineal + alfa 0..1.
    pub fn muestrear(&self, uv: [f64; 2]) -> [f32; 4] {
        let (x0, x1, fx, y0, y1, fy) = self.coordenadas(uv);
        let texel = |x: usize, y: usize| -> [f64; 4] {
            let p = &self.rgba[(y * self.ancho as usize + x) * 4..][..4];
            [
                self.lineal[p[0] as usize] as f64,
                self.lineal[p[1] as usize] as f64,
                self.lineal[p[2] as usize] as f64,
                p[3] as f64 / 255.,
            ]
        };
        let (a, b, c, d) = (texel(x0, y0), texel(x1, y0), texel(x0, y1), texel(x1, y1));
        std::array::from_fn(|k| {
            ((a[k] * (1. - fx) + b[k] * fx) * (1. - fy) + (c[k] * (1. - fx) + d[k] * fx) * fy)
                as f32
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Material {
    /// Color base lineal (no sRGB): el compositor trabaja en lineal.
    #[serde(default = "gris")]
    pub base: [f32; 3],
    #[serde(default)]
    pub metalness: f32,
    #[serde(default = "rugosidad_defecto")]
    pub roughness: f32,
    #[serde(default = "uno_f32")]
    pub opacidad: f32,
    #[serde(default)]
    pub emisivo: [f32; 3],
    #[serde(default)]
    pub doble_cara: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checker: Option<Checker>,
    /// Imagen de color base; multiplica `base` (y su alfa, la
    /// opacidad). Sin textura el payload es bit-idéntico al histórico.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub textura: Option<TexturaImagen>,
    /// Mapa de relieve (normal map) en espacio tangente: RGB crudo
    /// (sin decodificar sRGB; el alfa se ignora), misma convención
    /// UV/envoltura/transformación que la textura de color. La
    /// tangente sale de las UV del triángulo y la bitangente de
    /// `N×T` con su signo de mano; triángulo con UV degenerada no
    /// perturba su normal (declarado, no inventa tangente).
    /// Sin mapa el payload es bit-idéntico al histórico.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub textura_normal: Option<TexturaImagen>,
    /// Fuerza del relieve (`normalScale` de glTF): escala x/y del
    /// vector muestreado antes de renormalizar. 1 = tal cual.
    #[serde(default = "uno_f32", skip_serializing_if = "es_uno_f32")]
    pub fuerza_normal: f32,
}
fn es_uno_f32(v: &f32) -> bool {
    *v == 1.
}
fn gris() -> [f32; 3] {
    [0.8; 3]
}
fn rugosidad_defecto() -> f32 {
    0.5
}
impl Default for Material {
    fn default() -> Self {
        Self {
            base: gris(),
            metalness: 0.,
            roughness: rugosidad_defecto(),
            opacidad: 1.,
            emisivo: [0.; 3],
            doble_cara: false,
            checker: None,
            textura: None,
            textura_normal: None,
            fuerza_normal: 1.,
        }
    }
}

/// Geometría: primitivas paramétricas subdivididas (generadas en Rust,
/// normales y UV propias) o malla importada (OBJ) ya horneada en el
/// documento para que el journal sea autocontenido.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "tipo", rename_all = "snake_case", deny_unknown_fields)]
pub enum Geometria {
    Cubo {
        #[serde(default = "uno3")]
        tamano: [f64; 3],
        #[serde(default = "subdiv_defecto")]
        subdiv: u32,
    },
    Esfera {
        #[serde(default = "uno")]
        radio: f64,
        #[serde(default = "segmentos_defecto")]
        segmentos: u32,
        #[serde(default = "anillos_defecto")]
        anillos: u32,
    },
    Cilindro {
        #[serde(default = "uno")]
        radio: f64,
        #[serde(default = "uno")]
        alto: f64,
        #[serde(default = "segmentos_defecto")]
        segmentos: u32,
        #[serde(default = "verdadero")]
        tapas: bool,
    },
    Cono {
        #[serde(default = "uno")]
        radio: f64,
        #[serde(default = "uno")]
        alto: f64,
        #[serde(default = "segmentos_defecto")]
        segmentos: u32,
        #[serde(default = "verdadero")]
        tapa: bool,
    },
    Toro {
        #[serde(default = "uno")]
        mayor: f64,
        #[serde(default = "menor_defecto")]
        menor: f64,
        #[serde(default = "segmentos_defecto")]
        segmentos: u32,
        #[serde(default = "anillos_defecto")]
        anillos: u32,
    },
    Plano {
        #[serde(default = "plano_defecto")]
        tamano: [f64; 2],
        #[serde(default = "subdiv_defecto")]
        subdiv: u32,
    },
    Malla {
        posiciones: Vec<[f64; 3]>,
        normales: Vec<[f64; 3]>,
        #[serde(default)]
        uv: Vec<[f64; 2]>,
        indices: Vec<[u32; 3]>,
    },
}
fn uno3() -> [f64; 3] {
    [1.; 3]
}
fn plano_defecto() -> [f64; 2] {
    [1., 1.]
}
fn subdiv_defecto() -> u32 {
    1
}
fn segmentos_defecto() -> u32 {
    32
}
fn anillos_defecto() -> u32 {
    16
}
fn menor_defecto() -> f64 {
    0.3
}

impl Geometria {
    /// Triángulos que generará, sin generarlos (presupuesto previo).
    pub fn triangulos(&self) -> usize {
        match self {
            Self::Cubo { subdiv, .. } => 12 * (*subdiv as usize).pow(2),
            Self::Esfera {
                segmentos, anillos, ..
            } => 2 * *segmentos as usize * *anillos as usize,
            Self::Cilindro {
                segmentos, tapas, ..
            } => 2 * *segmentos as usize + if *tapas { 2 * *segmentos as usize } else { 0 },
            Self::Cono {
                segmentos, tapa, ..
            } => 2 * *segmentos as usize + if *tapa { *segmentos as usize } else { 0 },
            Self::Toro {
                segmentos, anillos, ..
            } => 2 * *segmentos as usize * *anillos as usize,
            Self::Plano { subdiv, .. } => 2 * (*subdiv as usize).pow(2),
            Self::Malla { indices, .. } => indices.len(),
        }
    }
    /// Convierte cualquier primitiva a `Malla` con la misma
    /// teselación que pinta el render (sin cambiar la superficie):
    /// la puerta a selección/bisel/modificadores y a glTF.
    pub fn a_malla(&self) -> Self {
        if matches!(self, Self::Malla { .. }) {
            return self.clone();
        }
        let m = generar(self);
        Self::Malla {
            posiciones: m.posiciones,
            normales: m.normales,
            uv: m.uv,
            indices: m.indices,
        }
    }
    pub fn nombre(&self) -> &'static str {
        match self {
            Self::Cubo { .. } => "cubo",
            Self::Esfera { .. } => "esfera",
            Self::Cilindro { .. } => "cilindro",
            Self::Cono { .. } => "cono",
            Self::Toro { .. } => "toro",
            Self::Plano { .. } => "plano",
            Self::Malla { .. } => "malla_obj",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Objeto {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub nombre: String,
    /// Padre en la jerarquía; `None` = raíz. La transformada del hijo
    /// es local al padre (como en Blender).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padre: Option<String>,
    /// `None` = vacío/grupo (solo transformada, como el Empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometria: Option<Geometria>,
    #[serde(default)]
    pub material: Material,
    #[serde(default)]
    pub transform: Transform,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub claves: Vec<ClaveObjeto>,
    #[serde(default = "verdadero")]
    pub visible: bool,
    #[serde(default = "verdadero")]
    pub proyecta_sombra: bool,
    #[serde(default = "verdadero")]
    pub recibe_sombra: bool,
}

/// Escena 3D completa en un intervalo de la secuencia. La animación
/// vive en frames locales τ = frame − start.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Escena {
    #[serde(default)]
    pub start: u64,
    pub end: u64,
    #[serde(default)]
    pub camara: Camara,
    #[serde(default)]
    pub luces: Vec<Luz>,
    #[serde(default)]
    pub objetos: Vec<Objeto>,
    /// Fondo recto lineal RGBA; `None` = transparente (compone sobre
    /// el vídeo). Con fondo, la escena es opaca donde no hay objetos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fondo: Option<[f32; 4]>,
    /// Factor SSAA por eje: 1, 2 o 4.
    #[serde(default = "muestras_defecto")]
    pub muestras: u8,
    /// Resolución del shadow map direccional; 0 = sin sombras.
    #[serde(default = "res_sombra_defecto")]
    pub res_sombra: usize,
    /// Opacidad global de la pieza (fade de capa), 0..1.
    #[serde(default = "uno_f32")]
    pub opacidad: f32,
    /// Serie de opacidad por fotograma absoluto (enlace escalar
    /// IR): alfa global = opacidad * serie[t] al componer.
    /// Vacía = sin modulación.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub opacidad_serie: Vec<f32>,
}
impl Default for Escena {
    fn default() -> Self {
        Self {
            start: 0,
            end: 1,
            camara: Camara::default(),
            luces: vec![],
            objetos: vec![],
            fondo: None,
            muestras: 1,
            res_sombra: res_sombra_defecto(),
            opacidad: 1.,
            opacidad_serie: vec![],
        }
    }
}

// ------------------------------------------------------------- validación
fn finito3(v: [f64; 3], max: f64) -> bool {
    v.iter().all(|x| x.is_finite() && x.abs() <= max)
}
fn bezier_valido(b: [f32; 4]) -> bool {
    b.iter().all(|x| x.is_finite())
        && (0. ..=1.).contains(&b[0])
        && (0. ..=1.).contains(&b[2])
        && b[1].abs() <= 4.
        && b[3].abs() <= 4.
}
fn claves_ordenadas(frames: impl Iterator<Item = u64>, dur: u64) -> bool {
    let mut prev: Option<u64> = None;
    for f in frames {
        if f >= dur || prev.is_some_and(|p| f <= p) {
            return false;
        }
        prev = Some(f);
    }
    true
}
fn transform_valido(t: &Transform) -> bool {
    finito3(t.pos, 1e5)
        && finito3(t.rot_deg, 36000.)
        && t.scale
            .iter()
            .all(|s| s.is_finite() && *s != 0. && s.abs() <= 1e4)
}
fn color_valido(c: [f32; 3], max: f32) -> bool {
    c.iter().all(|v| v.is_finite() && (0. ..=max).contains(v))
}

impl Escena {
    pub fn duracion(&self) -> u64 {
        self.end.saturating_sub(self.start)
    }
    pub fn triangulos(&self) -> usize {
        self.objetos
            .iter()
            .filter_map(|o| o.geometria.as_ref())
            .map(|g| g.triangulos())
            .sum()
    }
    /// Validación completa con abstención motivada. Se ejecuta al
    /// aprobar el registro, al preparar preview/export y al validar
    /// el Style: una escena inválida no llega al rasterizador.
    pub fn validar(&self) -> Result<()> {
        let dur = self.duracion();
        if self.start >= self.end || dur > 54_000 {
            return Err(err("Escena 3D: intervalo fuera de cotas"));
        }
        if !matches!(self.muestras, 1 | 2 | 4)
            || !matches!(self.res_sombra, 0 | 256 | 512 | 1024 | 2048)
            || !(0. ..=1.).contains(&self.opacidad)
            || self.fondo.is_some_and(|f| {
                f[..3]
                    .iter()
                    .any(|v| !v.is_finite() || !(0. ..=64.).contains(v))
                    || !(0. ..=1.).contains(&f[3])
            })
        {
            return Err(err(
                "Escena 3D: muestras/sombra/opacidad/fondo fuera de cotas",
            ));
        }
        let c = &self.camara;
        if !finito3(c.pos, 1e5)
            || !finito3(c.target, 1e5)
            || !finito3(c.up, 1e3)
            || dist(c.pos, c.target) < 1e-9
            || norm(c.up) < 1e-9
            || !(1. ..=179.).contains(&c.fov_deg)
            || !(c.near.is_finite() && c.near > 0. && c.far > c.near && c.far <= 1e6)
            || !(c.orto_alto.is_finite() && c.orto_alto > 0. && c.orto_alto <= 1e5)
            || c.claves.len() > MAX_CLAVES
            || !claves_ordenadas(c.claves.iter().map(|k| k.frame), dur)
            || c.claves.iter().any(|k| {
                !finito3(k.pos, 1e5)
                    || !finito3(k.target, 1e5)
                    || dist(k.pos, k.target) < 1e-9
                    || !(1. ..=179.).contains(&k.fov_deg)
                    || !bezier_valido(k.bezier)
            })
        {
            return Err(err("Escena 3D: cámara fuera de cotas"));
        }
        if self.luces.len() > MAX_LUCES || self.objetos.len() > MAX_OBJETOS {
            return Err(err("Escena 3D: presupuesto de luces/objetos"));
        }
        let mut ids = std::collections::BTreeSet::new();
        for l in &self.luces {
            if l.id.is_empty() || l.id.len() > 64 || !ids.insert(l.id.clone()) {
                return Err(err("Escena 3D: id de luz inválido o duplicado"));
            }
            let ok = match &l.tipo {
                LuzTipo::Ambiente { color, intensidad } => {
                    color_valido(*color, 64.) && (0. ..=1000.).contains(intensidad)
                }
                LuzTipo::Direccional {
                    dir,
                    color,
                    intensidad,
                    ..
                } => {
                    norm(*dir) > 1e-9
                        && color_valido(*color, 64.)
                        && (0. ..=1000.).contains(intensidad)
                }
                LuzTipo::Puntual {
                    pos,
                    color,
                    intensidad,
                    alcance,
                } => {
                    finito3(*pos, 1e5)
                        && color_valido(*color, 64.)
                        && (0. ..=1e6).contains(intensidad)
                        && alcance.is_finite()
                        && (0. ..=1e5).contains(alcance)
                }
                LuzTipo::Spot {
                    pos,
                    dir,
                    color,
                    intensidad,
                    alcance,
                    angulo_deg,
                    penumbra,
                } => {
                    finito3(*pos, 1e5)
                        && norm(*dir) > 1e-9
                        && color_valido(*color, 64.)
                        && (0. ..=1e6).contains(intensidad)
                        && (0. ..=1e5).contains(alcance)
                        && (0.5..=89.).contains(angulo_deg)
                        && (0. ..=1.).contains(penumbra)
                }
            };
            let claves_luz_ok = l.claves.len() <= MAX_CLAVES
                && claves_ordenadas(l.claves.iter().map(|k| k.frame), dur)
                && l.claves.iter().all(|k| {
                    bezier_valido(k.bezier)
                        && k.pos.is_none_or(|v| {
                            finito3(v, 1e5)
                                && matches!(l.tipo, LuzTipo::Puntual { .. } | LuzTipo::Spot { .. })
                        })
                        && k.dir.is_none_or(|v| {
                            norm(v) > 1e-9
                                && matches!(
                                    l.tipo,
                                    LuzTipo::Direccional { .. } | LuzTipo::Spot { .. }
                                )
                        })
                        && k.color.is_none_or(|c| color_valido(c, 64.))
                        && k.angulo_deg.is_none_or(|a| {
                            (0.5..=89.).contains(&a) && matches!(l.tipo, LuzTipo::Spot { .. })
                        })
                        && (k.pos.is_some()
                            || k.dir.is_some()
                            || k.color.is_some()
                            || k.angulo_deg.is_some())
                });
            if !ok
                || !claves_luz_ok
                || l.claves_intensidad.len() > MAX_CLAVES
                || !claves_ordenadas(l.claves_intensidad.iter().map(|k| k.frame), dur)
                || l.claves_intensidad.iter().any(|k| {
                    !k.valor.is_finite()
                        || !(0. ..=100.).contains(&k.valor)
                        || !bezier_valido(k.bezier)
                })
            {
                return Err(err(format!("Escena 3D: luz {} fuera de cotas", l.id)));
            }
        }
        let mut objetos: BTreeMap<&str, &Objeto> = BTreeMap::new();
        for o in &self.objetos {
            if o.id.is_empty() || o.id.len() > 64 || objetos.insert(&o.id, o).is_some() {
                return Err(err("Escena 3D: id de objeto inválido o duplicado"));
            }
            if !transform_valido(&o.transform)
                || o.claves.len() > MAX_CLAVES
                || !claves_ordenadas(o.claves.iter().map(|k| k.frame), dur)
                || o.claves.iter().any(|k| {
                    !transform_valido(&Transform {
                        pos: k.pos,
                        rot_deg: k.rot_deg,
                        scale: k.scale,
                    }) || !bezier_valido(k.bezier)
                })
            {
                return Err(err(format!("Escena 3D: objeto {} fuera de cotas", o.id)));
            }
            let m = &o.material;
            if !color_valido(m.base, 64.)
                || !(0. ..=1.).contains(&m.metalness)
                || !(0. ..=1.).contains(&m.roughness)
                || !(0. ..=1.).contains(&m.opacidad)
                || !color_valido(m.emisivo, 65504.)
                || m.checker.is_some_and(|ch| {
                    !(color_valido(ch.color2, 64.)
                        && ch.escala.is_finite()
                        && (0. ..=1024.).contains(&ch.escala))
                })
            {
                return Err(err(format!(
                    "Escena 3D: material de {} fuera de cotas",
                    o.id
                )));
            }
            if !m.fuerza_normal.is_finite() || !(0. ..=8.).contains(&m.fuerza_normal) {
                return Err(err(format!(
                    "Escena 3D: fuerza de relieve de {} fuera de cotas 0..=8",
                    o.id
                )));
            }
            for (t, que) in [
                (m.textura.as_ref(), "textura"),
                (m.textura_normal.as_ref(), "mapa de relieve"),
            ] {
                if let Some(t) = t {
                    t.validar()
                        .map_err(|e| err(format!("Escena 3D: {}: {e}", o.id)))?;
                    // Sin UV no hay dónde muestrear: abstención nombrada
                    // en vez de pintar un texel único en silencio.
                    if let Some(Geometria::Malla { uv, .. }) = &o.geometria
                        && uv.is_empty()
                    {
                        return Err(err(format!(
                            "Escena 3D: {} tiene {que} «{}» pero su malla no trae UV; no se muestrea en silencio",
                            o.id, t.nombre
                        )));
                    }
                }
            }
            if let Some(g) = &o.geometria {
                validar_geometria(g).map_err(|e| err(format!("Escena 3D: {}: {e}", o.id)))?;
            }
        }
        let pixeles_textura: usize = self
            .objetos
            .iter()
            .flat_map(|o| {
                [
                    o.material.textura.as_ref(),
                    o.material.textura_normal.as_ref(),
                ]
            })
            .flatten()
            .map(|t| t.pixeles())
            .sum();
        if pixeles_textura > MAX_PIXELES_TEXTURAS_ESCENA {
            return Err(err(format!(
                "Escena 3D: {pixeles_textura} píxeles de textura supera el presupuesto {MAX_PIXELES_TEXTURAS_ESCENA}"
            )));
        }
        // Jerarquía: padre existente, sin ciclos, profundidad acotada.
        for o in &self.objetos {
            let mut actual = o;
            for _ in 0..MAX_PROFUNDIDAD {
                match &actual.padre {
                    None => break,
                    Some(p) => {
                        actual = objetos
                            .get(p.as_str())
                            .ok_or_else(|| err(format!("Escena 3D: padre {p} inexistente")))?;
                        if actual.id == o.id {
                            return Err(err(format!("Escena 3D: ciclo de jerarquía en {}", o.id)));
                        }
                    }
                }
            }
            if actual.padre.is_some() {
                return Err(err("Escena 3D: jerarquía demasiado profunda o cíclica"));
            }
        }
        if self.triangulos() > MAX_TRIANGULOS {
            return Err(err(format!(
                "Escena 3D: {} triángulos supera el presupuesto {MAX_TRIANGULOS}",
                self.triangulos()
            )));
        }
        Ok(())
    }
}

fn validar_geometria(g: &Geometria) -> Result<()> {
    let positivo = |v: f64| v.is_finite() && v > 0. && v <= 1e5;
    let ok = match g {
        Geometria::Cubo { tamano, subdiv } => {
            tamano.iter().all(|v| positivo(*v)) && (1..=64).contains(subdiv)
        }
        Geometria::Esfera {
            radio,
            segmentos,
            anillos,
        } => positivo(*radio) && (3..=512).contains(segmentos) && (2..=256).contains(anillos),
        Geometria::Cilindro {
            radio,
            alto,
            segmentos,
            ..
        }
        | Geometria::Cono {
            radio,
            alto,
            segmentos,
            ..
        } => positivo(*radio) && positivo(*alto) && (3..=512).contains(segmentos),
        Geometria::Toro {
            mayor,
            menor,
            segmentos,
            anillos,
        } => {
            positivo(*mayor)
                && positivo(*menor)
                && (3..=512).contains(segmentos)
                && (3..=256).contains(anillos)
        }
        Geometria::Plano { tamano, subdiv } => {
            tamano.iter().all(|v| positivo(*v)) && (1..=256).contains(subdiv)
        }
        Geometria::Malla {
            posiciones,
            normales,
            uv,
            indices,
        } => {
            !posiciones.is_empty()
                && posiciones.len() <= 1_000_000
                && normales.len() == posiciones.len()
                && (uv.is_empty() || uv.len() == posiciones.len())
                && !indices.is_empty()
                && posiciones.iter().all(|p| finito3(*p, 1e6))
                && normales
                    .iter()
                    .all(|n| finito3(*n, 1e3) && norm(*n) > 1e-12)
                && uv.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1e4)
                && indices.iter().all(|t| {
                    t.iter().all(|&i| (i as usize) < posiciones.len())
                        && t[0] != t[1]
                        && t[0] != t[2]
                        && t[1] != t[2]
                })
        }
    };
    if ok {
        Ok(())
    } else {
        Err(err("geometría fuera de cotas"))
    }
}

// ------------------------------------------------------------------- math
pub type V3 = [f64; 3];
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}
fn dist(a: V3, b: V3) -> f64 {
    norm(sub(a, b))
}
fn normalizar(a: V3) -> V3 {
    let n = norm(a);
    if n < 1e-15 { [0.; 3] } else { mul(a, 1. / n) }
}

/// Matriz 4×4 fila-mayor; punto: M·[p,1].
#[derive(Clone, Copy, Debug)]
struct Mat4([[f64; 4]; 4]);
impl Mat4 {
    fn identidad() -> Self {
        Self([
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ])
    }
    fn mul(&self, o: &Self) -> Self {
        let mut m = [[0.; 4]; 4];
        for (i, fila) in m.iter_mut().enumerate() {
            for (j, celda) in fila.iter_mut().enumerate() {
                *celda = (0..4).map(|k| self.0[i][k] * o.0[k][j]).sum();
            }
        }
        Self(m)
    }
    fn punto(&self, p: V3) -> V3 {
        std::array::from_fn(|i| {
            self.0[i][0] * p[0] + self.0[i][1] * p[1] + self.0[i][2] * p[2] + self.0[i][3]
        })
    }
    /// Normal con la inversa-transpuesta del 3×3 (cofactores / det).
    fn normal(&self, n: V3) -> V3 {
        let m = &self.0;
        let cof = [
            [
                m[1][1] * m[2][2] - m[1][2] * m[2][1],
                m[1][2] * m[2][0] - m[1][0] * m[2][2],
                m[1][0] * m[2][1] - m[1][1] * m[2][0],
            ],
            [
                m[0][2] * m[2][1] - m[0][1] * m[2][2],
                m[0][0] * m[2][2] - m[0][2] * m[2][0],
                m[0][1] * m[2][0] - m[0][0] * m[2][1],
            ],
            [
                m[0][1] * m[1][2] - m[0][2] * m[1][1],
                m[0][2] * m[1][0] - m[0][0] * m[1][2],
                m[0][0] * m[1][1] - m[0][1] * m[1][0],
            ],
        ];
        // (M^-1)^T = cofactores / det; el signo de det importa con
        // escalas negativas (espejo): sin él la normal se invierte.
        let det = m[0][0] * cof[0][0] + m[0][1] * cof[0][1] + m[0][2] * cof[0][2];
        if det.abs() < 1e-300 {
            return [0.; 3];
        }
        normalizar(std::array::from_fn(|i| {
            (cof[i][0] * n[0] + cof[i][1] * n[1] + cof[i][2] * n[2]) / det
        }))
    }
    fn de_transform(t: &Transform) -> Self {
        let (sx, cx) = t.rot_deg[0].to_radians().sin_cos();
        let (sy, cy) = t.rot_deg[1].to_radians().sin_cos();
        let (sz, cz) = t.rot_deg[2].to_radians().sin_cos();
        let rx = Self([
            [1., 0., 0., 0.],
            [0., cx, -sx, 0.],
            [0., sx, cx, 0.],
            [0., 0., 0., 1.],
        ]);
        let ry = Self([
            [cy, 0., sy, 0.],
            [0., 1., 0., 0.],
            [-sy, 0., cy, 0.],
            [0., 0., 0., 1.],
        ]);
        let rz = Self([
            [cz, -sz, 0., 0.],
            [sz, cz, 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ]);
        let s = Self([
            [t.scale[0], 0., 0., 0.],
            [0., t.scale[1], 0., 0.],
            [0., 0., t.scale[2], 0.],
            [0., 0., 0., 1.],
        ]);
        let mut m = rz.mul(&ry).mul(&rx).mul(&s);
        m.0[0][3] = t.pos[0];
        m.0[1][3] = t.pos[1];
        m.0[2][3] = t.pos[2];
        m
    }
    /// Vista look-at RH: la cámara mira hacia −Z en espacio de vista.
    fn vista(pos: V3, target: V3, up: V3) -> Self {
        let f = normalizar(sub(target, pos));
        let mut r = cross(f, up);
        if norm(r) < 1e-12 {
            // up paralelo a la vista: eje auxiliar determinista.
            r = cross(
                f,
                if f[1].abs() < 0.9 {
                    [0., 1., 0.]
                } else {
                    [1., 0., 0.]
                },
            );
        }
        let r = normalizar(r);
        let u = cross(r, f);
        Self([
            [r[0], r[1], r[2], -dot(r, pos)],
            [u[0], u[1], u[2], -dot(u, pos)],
            [-f[0], -f[1], -f[2], dot(f, pos)],
            [0., 0., 0., 1.],
        ])
    }
}

// ------------------------------------------------------------- evaluación
fn interpolar_claves<T: Copy>(
    frames: &[u64],
    tau: u64,
    valor: impl Fn(usize) -> T,
    mezcla: impl Fn(T, T, f64) -> T,
    bezier: impl Fn(usize) -> [f32; 4],
    modo: impl Fn(usize) -> Interpolacion,
) -> Option<T> {
    if frames.is_empty() {
        return None;
    }
    if tau <= frames[0] {
        return Some(valor(0));
    }
    let ultimo = frames.len() - 1;
    if tau >= frames[ultimo] {
        return Some(valor(ultimo));
    }
    let i = frames.partition_point(|&f| f <= tau);
    let (f0, f1) = (frames[i - 1], frames[i]);
    let t = (tau - f0) as f64 / (f1 - f0) as f64;
    let e = match modo(i) {
        // Hold: el valor anterior se mantiene hasta la clave (en
        // tau == f1 ya manda el segmento siguiente o el valor final).
        Interpolacion::Hold => return Some(valor(i - 1)),
        Interpolacion::Lineal => t,
        Interpolacion::Bezier => douno_motion_graphics::geometry::ease(t as f32, bezier(i)) as f64,
    };
    Some(mezcla(valor(i - 1), valor(i), e))
}
fn mezcla3(a: V3, b: V3, t: f64) -> V3 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

impl Objeto {
    /// Transformada local en τ: claves si las hay, si no la base.
    pub fn transform_en(&self, tau: u64) -> Transform {
        let frames: Vec<u64> = self.claves.iter().map(|k| k.frame).collect();
        interpolar_claves(
            &frames,
            tau,
            |i| Transform {
                pos: self.claves[i].pos,
                rot_deg: self.claves[i].rot_deg,
                scale: self.claves[i].scale,
            },
            |a, b, t| Transform {
                pos: mezcla3(a.pos, b.pos, t),
                rot_deg: mezcla3(a.rot_deg, b.rot_deg, t),
                scale: mezcla3(a.scale, b.scale, t),
            },
            |i| self.claves[i].bezier,
            |i| self.claves[i].modo,
        )
        .unwrap_or(self.transform)
    }
}

impl Camara {
    /// (pos, target, fov) en τ.
    pub fn en(&self, tau: u64) -> (V3, V3, f64) {
        let frames: Vec<u64> = self.claves.iter().map(|k| k.frame).collect();
        interpolar_claves(
            &frames,
            tau,
            |i| {
                (
                    self.claves[i].pos,
                    self.claves[i].target,
                    self.claves[i].fov_deg,
                )
            },
            |a, b, t| {
                (
                    mezcla3(a.0, b.0, t),
                    mezcla3(a.1, b.1, t),
                    a.2 + (b.2 - a.2) * t,
                )
            },
            |i| self.claves[i].bezier,
            |i| self.claves[i].modo,
        )
        .unwrap_or((self.pos, self.target, self.fov_deg))
    }
}

impl Luz {
    pub fn multiplicador(&self, tau: u64) -> f64 {
        let frames: Vec<u64> = self.claves_intensidad.iter().map(|k| k.frame).collect();
        interpolar_claves(
            &frames,
            tau,
            |i| self.claves_intensidad[i].valor,
            |a, b, t| a + (b - a) * t,
            |i| self.claves_intensidad[i].bezier,
            |i| self.claves_intensidad[i].modo,
        )
        .unwrap_or(1.)
    }

    /// Tipo de luz evaluado en τ: posición/dirección/color/ángulo
    /// interpolados por canal desde `claves`; sin claves de un canal
    /// se conserva el valor base. Público para el inspector/pruebas.
    pub fn tipo_en(&self, tau: u64) -> LuzTipo {
        fn pista<T: Copy>(
            claves: &[ClaveLuz],
            tau: u64,
            canal: impl Fn(&ClaveLuz) -> Option<T>,
            mezcla: impl Fn(T, T, f64) -> T,
        ) -> Option<T> {
            let puntos: Vec<(u64, T, [f32; 4], Interpolacion)> = claves
                .iter()
                .filter_map(|k| canal(k).map(|v| (k.frame, v, k.bezier, k.modo)))
                .collect();
            let frames: Vec<u64> = puntos.iter().map(|p| p.0).collect();
            interpolar_claves(
                &frames,
                tau,
                |i| puntos[i].1,
                mezcla,
                |i| puntos[i].2,
                |i| puntos[i].3,
            )
        }
        let pos = pista(&self.claves, tau, |k| k.pos, mezcla3);
        let dir = pista(&self.claves, tau, |k| k.dir, mezcla3);
        let color = pista(
            &self.claves,
            tau,
            |k| k.color,
            |a, b, t| {
                std::array::from_fn(|c| (a[c] as f64 + (b[c] as f64 - a[c] as f64) * t) as f32)
            },
        );
        let angulo = pista(
            &self.claves,
            tau,
            |k| k.angulo_deg,
            |a, b, t| a + (b - a) * t,
        );
        let mut tipo = self.tipo.clone();
        match &mut tipo {
            LuzTipo::Ambiente { color: c, .. } => {
                if let Some(v) = color {
                    *c = v;
                }
            }
            LuzTipo::Direccional {
                dir: d, color: c, ..
            } => {
                if let Some(v) = dir {
                    *d = v;
                }
                if let Some(v) = color {
                    *c = v;
                }
            }
            LuzTipo::Puntual {
                pos: p, color: c, ..
            } => {
                if let Some(v) = pos {
                    *p = v;
                }
                if let Some(v) = color {
                    *c = v;
                }
            }
            LuzTipo::Spot {
                pos: p,
                dir: d,
                color: c,
                angulo_deg,
                ..
            } => {
                if let Some(v) = pos {
                    *p = v;
                }
                if let Some(v) = dir {
                    *d = v;
                }
                if let Some(v) = color {
                    *c = v;
                }
                if let Some(v) = angulo {
                    *angulo_deg = v;
                }
            }
        }
        tipo
    }
}

impl Escena {
    /// Matrices de mundo por objeto en τ (jerarquía resuelta).
    /// Público para el inspector y las pruebas de jerarquía.
    pub fn matrices_mundo(&self, tau: u64) -> Result<BTreeMap<String, [[f64; 4]; 4]>> {
        let por_id: BTreeMap<&str, &Objeto> =
            self.objetos.iter().map(|o| (o.id.as_str(), o)).collect();
        fn resolver(
            o: &Objeto,
            tau: u64,
            por_id: &BTreeMap<&str, &Objeto>,
            memo: &mut BTreeMap<String, Mat4>,
            prof: usize,
        ) -> Result<Mat4> {
            if let Some(m) = memo.get(&o.id) {
                return Ok(*m);
            }
            if prof > MAX_PROFUNDIDAD {
                return Err(err("Escena 3D: jerarquía demasiado profunda o cíclica"));
            }
            let local = Mat4::de_transform(&o.transform_en(tau));
            let mundo = match &o.padre {
                None => local,
                Some(p) => {
                    let padre = por_id
                        .get(p.as_str())
                        .ok_or_else(|| err(format!("Escena 3D: padre {p} inexistente")))?;
                    resolver(padre, tau, por_id, memo, prof + 1)?.mul(&local)
                }
            };
            memo.insert(o.id.clone(), mundo);
            Ok(mundo)
        }
        let mut memo = BTreeMap::new();
        for o in &self.objetos {
            resolver(o, tau, &por_id, &mut memo, 0)?;
        }
        Ok(memo.into_iter().map(|(k, m)| (k, m.0)).collect())
    }
}

// ------------------------------------------------- viewport: selección
/// Impacto de selección en el viewport: el objeto visible más
/// cercano bajo el píxel, con punto/UV medidos sobre el triángulo.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Seleccion3d {
    pub objeto: String,
    /// Distancia desde la cámara al impacto (unidades de mundo).
    pub distancia: f64,
    pub punto_mundo: [f64; 3],
    pub uv: [f64; 2],
    /// Índice del triángulo dentro de la geometría del objeto.
    pub triangulo: usize,
}

impl Escena {
    fn base_camara(&self, tau: u64) -> (V3, V3, V3, V3, f64) {
        let (pos, target, fov) = self.camara.en(tau);
        let f = normalizar(sub(target, pos));
        let mut r = cross(f, self.camara.up);
        if norm(r) < 1e-12 {
            r = cross(
                f,
                if f[1].abs() < 0.9 {
                    [0., 1., 0.]
                } else {
                    [1., 0., 0.]
                },
            );
        }
        let r = normalizar(r);
        let u = cross(r, f);
        (pos, f, r, u, fov)
    }

    /// Rayo de cámara por el centro del píxel (x, y): la misma
    /// proyección del rasterizador, invertida. Perspectiva: origen
    /// en la cámara; ortográfica: origen en el plano de cámara.
    pub fn rayo_viewport(
        &self,
        frame: u64,
        w: usize,
        h: usize,
        x: usize,
        y: usize,
    ) -> Result<(V3, V3)> {
        if w == 0 || h == 0 || w > 16384 || h > 16384 || x >= w || y >= h {
            return Err(err("Viewport 3D: píxel o dimensiones fuera de cotas"));
        }
        if frame < self.start || frame >= self.end {
            return Err(err("Viewport 3D: frame fuera de la escena"));
        }
        let tau = frame - self.start;
        let (pos, f, r, u, fov) = self.base_camara(tau);
        let aspecto = w as f64 / h as f64;
        let ndc = [
            (x as f64 + 0.5) / w as f64 * 2. - 1.,
            1. - (y as f64 + 0.5) / h as f64 * 2.,
        ];
        if self.camara.ortografica {
            let alto = self.camara.orto_alto;
            let origen = add(
                pos,
                add(
                    mul(r, ndc[0] * alto / 2. * aspecto),
                    mul(u, ndc[1] * alto / 2.),
                ),
            );
            Ok((origen, f))
        } else {
            let tan = (fov.to_radians() / 2.).tan();
            let dir = normalizar(add(
                f,
                add(mul(r, ndc[0] * tan * aspecto), mul(u, ndc[1] * tan)),
            ));
            Ok((pos, dir))
        }
    }

    /// Punto de mundo → píxel (f64, puede caer fuera del frame) en
    /// el frame dado; `None` si queda tras la cámara en perspectiva.
    /// Es donde la interfaz dibuja el centro y los ejes del gizmo.
    pub fn proyectar_punto(
        &self,
        frame: u64,
        w: usize,
        h: usize,
        punto: V3,
    ) -> Result<Option<[f64; 2]>> {
        if w == 0 || h == 0 || frame < self.start || frame >= self.end {
            return Err(err("Viewport 3D: frame o dimensiones fuera de cotas"));
        }
        let tau = frame - self.start;
        let (pos, target, fov) = self.camara.en(tau);
        let vista = Mat4::vista(pos, target, self.camara.up);
        let v = vista.punto(punto);
        if !self.camara.ortografica && -v[2] <= 0. {
            return Ok(None);
        }
        let tan = (fov.to_radians() / 2.).tan();
        let orto = self.camara.ortografica.then_some(self.camara.orto_alto);
        let (nx, ny) = proyectar(v, tan, w as f64 / h as f64, orto);
        Ok(Some([
            (nx * 0.5 + 0.5) * w as f64,
            (0.5 - ny * 0.5) * h as f64,
        ]))
    }

    /// Selección por píxel: intersección rayo-triángulo
    /// (Möller–Trumbore) sobre la misma geometría/mundo que el
    /// render, con la misma visibilidad y descarte de cara trasera
    /// (salvo doble cara) y las mismas cotas near/far. Lo que se ve
    /// es lo que se selecciona; sin impacto, `None` declarado.
    pub fn seleccionar(
        &self,
        frame: u64,
        w: usize,
        h: usize,
        x: usize,
        y: usize,
    ) -> Result<Option<Seleccion3d>> {
        self.validar()?;
        let (origen, dir) = self.rayo_viewport(frame, w, h, x, y)?;
        let tau = frame - self.start;
        let matrices = self.matrices_mundo(tau)?;
        let (cam_pos, target, _) = self.camara.en(tau);
        let vista = Mat4::vista(cam_pos, target, self.camara.up);
        let mut mejor: Option<Seleccion3d> = None;
        for o in &self.objetos {
            let Some(g) = &o.geometria else { continue };
            if !o.visible {
                continue;
            }
            let malla = generar(g);
            let mundo = Mat4(matrices[&o.id]);
            let pos: Vec<V3> = malla.posiciones.iter().map(|p| mundo.punto(*p)).collect();
            for (ti, t) in malla.indices.iter().enumerate() {
                let (a, b, c) = (pos[t[0] as usize], pos[t[1] as usize], pos[t[2] as usize]);
                let (e1, e2) = (sub(b, a), sub(c, a));
                let p = cross(dir, e2);
                let det = dot(e1, p);
                if det.abs() < 1e-15 {
                    continue;
                }
                // Cara trasera como en el rasterizador: det > 0 es
                // frente (normal geométrica hacia la cámara).
                if det < 0. && !o.material.doble_cara {
                    continue;
                }
                let inv = 1. / det;
                let s = sub(origen, a);
                let u = dot(s, p) * inv;
                if !(0. ..=1.).contains(&u) {
                    continue;
                }
                let q = cross(s, e1);
                let v = dot(dir, q) * inv;
                if v < 0. || u + v > 1. {
                    continue;
                }
                let distancia = dot(e2, q) * inv;
                if distancia <= 0. {
                    continue;
                }
                let punto = add(origen, mul(dir, distancia));
                let profundidad = -vista.punto(punto)[2];
                if profundidad < self.camara.near || profundidad > self.camara.far {
                    continue;
                }
                if mejor.as_ref().is_some_and(|m| m.distancia <= distancia) {
                    continue;
                }
                let w0 = 1. - u - v;
                let uv = std::array::from_fn(|k| {
                    w0 * malla.uv[t[0] as usize][k]
                        + u * malla.uv[t[1] as usize][k]
                        + v * malla.uv[t[2] as usize][k]
                });
                mejor = Some(Seleccion3d {
                    objeto: o.id.clone(),
                    distancia,
                    punto_mundo: punto,
                    uv,
                    triangulo: ti,
                });
            }
        }
        Ok(mejor)
    }

    /// Posición de mundo del origen del objeto en τ (centro del gizmo).
    pub fn posicion_mundo(&self, id: &str, tau: u64) -> Result<V3> {
        let matrices = self.matrices_mundo(tau)?;
        let m = matrices
            .get(id)
            .ok_or_else(|| err(format!("Viewport 3D: objeto inexistente {id}")))?;
        Ok([m[0][3], m[1][3], m[2][3]])
    }

    /// Convierte un desplazamiento de mundo al espacio local del
    /// objeto (el de su `pos`/claves, local al padre): resuelve
    /// `padre_lineal · delta_local = delta_mundo`. Sin padre es la
    /// identidad. Así arrastrar en pantalla mueve en mundo aunque
    /// el padre esté rotado/escalado, y la clave escrita es local.
    pub fn delta_mundo_a_local(&self, id: &str, tau: u64, delta_mundo: V3) -> Result<V3> {
        let objeto = self
            .objetos
            .iter()
            .find(|o| o.id == id)
            .ok_or_else(|| err(format!("Viewport 3D: objeto inexistente {id}")))?;
        let Some(padre) = &objeto.padre else {
            return Ok(delta_mundo);
        };
        let matrices = self.matrices_mundo(tau)?;
        let m = &matrices[padre];
        // Inversa del 3×3 por cofactores (transpuesta / det).
        let cof = [
            [
                m[1][1] * m[2][2] - m[1][2] * m[2][1],
                m[1][2] * m[2][0] - m[1][0] * m[2][2],
                m[1][0] * m[2][1] - m[1][1] * m[2][0],
            ],
            [
                m[0][2] * m[2][1] - m[0][1] * m[2][2],
                m[0][0] * m[2][2] - m[0][2] * m[2][0],
                m[0][1] * m[2][0] - m[0][0] * m[2][1],
            ],
            [
                m[0][1] * m[1][2] - m[0][2] * m[1][1],
                m[0][2] * m[1][0] - m[0][0] * m[1][2],
                m[0][0] * m[1][1] - m[0][1] * m[1][0],
            ],
        ];
        let det = m[0][0] * cof[0][0] + m[0][1] * cof[0][1] + m[0][2] * cof[0][2];
        if det.abs() < 1e-300 {
            return Err(err("Viewport 3D: padre con transformada singular"));
        }
        // (M^-1) = cof^T / det
        Ok(std::array::from_fn(|i| {
            (cof[0][i] * delta_mundo[0] + cof[1][i] * delta_mundo[1] + cof[2][i] * delta_mundo[2])
                / det
        }))
    }
}

// -------------------------------------------------------------- geometría
struct MallaGenerada {
    posiciones: Vec<V3>,
    normales: Vec<V3>,
    uv: Vec<[f64; 2]>,
    indices: Vec<[u32; 3]>,
}
impl MallaGenerada {
    fn nueva() -> Self {
        Self {
            posiciones: vec![],
            normales: vec![],
            uv: vec![],
            indices: vec![],
        }
    }
    fn vertice(&mut self, p: V3, n: V3, uv: [f64; 2]) -> u32 {
        self.posiciones.push(p);
        self.normales.push(normalizar(n));
        self.uv.push(uv);
        (self.posiciones.len() - 1) as u32
    }
    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.push([a, b, c]);
        self.indices.push([a, c, d]);
    }
    /// Rejilla (nu+1)×(nv+1) con función de punto/normal/uv; el orden
    /// de índices sigue la orientación que dé la función (CCW fuera).
    fn rejilla(
        &mut self,
        nu: usize,
        nv: usize,
        mut f: impl FnMut(usize, usize) -> (V3, V3, [f64; 2]),
    ) {
        let base = self.posiciones.len() as u32;
        for j in 0..=nv {
            for i in 0..=nu {
                let (p, n, uv) = f(i, j);
                self.vertice(p, n, uv);
            }
        }
        let ancho = (nu + 1) as u32;
        for j in 0..nv as u32 {
            for i in 0..nu as u32 {
                let a = base + j * ancho + i;
                self.quad(a, a + 1, a + 1 + ancho, a + ancho);
            }
        }
    }
}

fn generar(g: &Geometria) -> MallaGenerada {
    let mut m = MallaGenerada::nueva();
    match g {
        Geometria::Cubo { tamano, subdiv } => {
            let n = *subdiv as usize;
            let h = [tamano[0] / 2., tamano[1] / 2., tamano[2] / 2.];
            // Seis caras con normal plana; (eje fijo, signo, u, v) con
            // u×v apuntando hacia fuera en cada cara.
            let caras: [(usize, f64, usize, usize); 6] = [
                (0, 1., 2, 1),
                (0, -1., 1, 2),
                (1, 1., 0, 2),
                (1, -1., 2, 0),
                (2, 1., 0, 1),
                (2, -1., 1, 0),
            ];
            for (eje, signo, eu, ev) in caras {
                m.rejilla(n, n, |i, j| {
                    let (u, v) = (i as f64 / n as f64, j as f64 / n as f64);
                    let mut p = [0.; 3];
                    p[eje] = signo * h[eje];
                    p[eu] = (u * 2. - 1.) * h[eu];
                    p[ev] = (v * 2. - 1.) * h[ev];
                    let mut normal = [0.; 3];
                    normal[eje] = signo;
                    (p, normal, [u, v])
                });
            }
        }
        Geometria::Esfera {
            radio,
            segmentos,
            anillos,
        } => {
            let (seg, ani) = (*segmentos as usize, *anillos as usize);
            m.rejilla(seg, ani, |i, j| {
                let lon = i as f64 / seg as f64 * std::f64::consts::TAU;
                let lat = j as f64 / ani as f64 * std::f64::consts::PI;
                let dir = [lat.sin() * lon.cos(), lat.cos(), lat.sin() * lon.sin()];
                (
                    mul(dir, *radio),
                    dir,
                    [i as f64 / seg as f64, 1. - j as f64 / ani as f64],
                )
            });
        }
        Geometria::Cilindro {
            radio,
            alto,
            segmentos,
            tapas,
        } => {
            let seg = *segmentos as usize;
            let hh = alto / 2.;
            m.rejilla(seg, 1, |i, j| {
                let a = i as f64 / seg as f64 * std::f64::consts::TAU;
                let dir = [a.cos(), 0., a.sin()];
                (
                    [
                        dir[0] * radio,
                        if j == 0 { -hh } else { hh },
                        dir[2] * radio,
                    ],
                    dir,
                    [i as f64 / seg as f64, j as f64],
                )
            });
            if *tapas {
                for (y, signo) in [(hh, 1.), (-hh, -1.)] {
                    let centro = m.vertice([0., y, 0.], [0., signo, 0.], [0.5, 0.5]);
                    let base = m.posiciones.len() as u32;
                    for i in 0..=seg {
                        let a = i as f64 / seg as f64 * std::f64::consts::TAU;
                        m.vertice(
                            [a.cos() * radio, y, a.sin() * radio],
                            [0., signo, 0.],
                            [0.5 + a.cos() / 2., 0.5 + a.sin() / 2.],
                        );
                    }
                    for i in 0..seg as u32 {
                        if signo > 0. {
                            m.indices.push([centro, base + i + 1, base + i]);
                        } else {
                            m.indices.push([centro, base + i, base + i + 1]);
                        }
                    }
                }
            }
        }
        Geometria::Cono {
            radio,
            alto,
            segmentos,
            tapa,
        } => {
            let seg = *segmentos as usize;
            let hh = alto / 2.;
            // Normal lateral exacta del cono: inclina según radio/alto.
            let inclinacion = (radio / alto).atan();
            m.rejilla(seg, 1, |i, j| {
                let a = i as f64 / seg as f64 * std::f64::consts::TAU;
                let (ca, sa) = (a.cos(), a.sin());
                let n = [
                    ca * inclinacion.cos(),
                    inclinacion.sin(),
                    sa * inclinacion.cos(),
                ];
                if j == 0 {
                    (
                        [ca * radio, -hh, sa * radio],
                        n,
                        [i as f64 / seg as f64, 0.],
                    )
                } else {
                    ([0., hh, 0.], n, [i as f64 / seg as f64, 1.])
                }
            });
            if *tapa {
                let centro = m.vertice([0., -hh, 0.], [0., -1., 0.], [0.5, 0.5]);
                let base = m.posiciones.len() as u32;
                for i in 0..=seg {
                    let a = i as f64 / seg as f64 * std::f64::consts::TAU;
                    m.vertice(
                        [a.cos() * radio, -hh, a.sin() * radio],
                        [0., -1., 0.],
                        [0.5 + a.cos() / 2., 0.5 + a.sin() / 2.],
                    );
                }
                for i in 0..seg as u32 {
                    m.indices.push([centro, base + i, base + i + 1]);
                }
            }
        }
        Geometria::Toro {
            mayor,
            menor,
            segmentos,
            anillos,
        } => {
            let (seg, ani) = (*segmentos as usize, *anillos as usize);
            m.rejilla(seg, ani, |i, j| {
                let u = i as f64 / seg as f64 * std::f64::consts::TAU;
                let v = j as f64 / ani as f64 * std::f64::consts::TAU;
                let centro = [mayor * u.cos(), 0., mayor * u.sin()];
                let dir = [v.cos() * u.cos(), v.sin(), v.cos() * u.sin()];
                (
                    add(centro, mul(dir, *menor)),
                    dir,
                    [i as f64 / seg as f64, j as f64 / ani as f64],
                )
            });
        }
        Geometria::Plano { tamano, subdiv } => {
            let n = *subdiv as usize;
            m.rejilla(n, n, |i, j| {
                let (u, v) = (i as f64 / n as f64, j as f64 / n as f64);
                (
                    [(u - 0.5) * tamano[0], 0., (0.5 - v) * tamano[1]],
                    [0., 1., 0.],
                    [u, v],
                )
            });
        }
        Geometria::Malla {
            posiciones,
            normales,
            uv,
            indices,
        } => {
            m.posiciones = posiciones.clone();
            m.normales = normales.iter().map(|n| normalizar(*n)).collect();
            m.uv = if uv.is_empty() {
                vec![[0., 0.]; posiciones.len()]
            } else {
                uv.clone()
            };
            m.indices = indices.clone();
        }
    }
    m
}

/// Importación OBJ (Wavefront) determinista: v/vt/vn/f con índices
/// negativos, polígonos triangulados en abanico, normales suaves
/// calculadas si faltan. `mtllib`/`usemtl`/`o`/`g`/`s` se ignoran
/// (el material lo pone el objeto); cualquier otra cosa malformada
/// se abstiene con línea. Presupuesto: 4 MiB de texto.
pub fn importar_obj(texto: &str) -> Result<Geometria> {
    if texto.len() > 4 * 1024 * 1024 {
        return Err(err("OBJ: presupuesto de 4 MiB"));
    }
    let (mut vs, mut vts, mut vns): (Vec<V3>, Vec<[f64; 2]>, Vec<V3>) = (vec![], vec![], vec![]);
    type VerticeObj = (usize, Option<usize>, Option<usize>);
    let mut caras: Vec<Vec<VerticeObj>> = vec![];
    let num = |s: &str, linea: usize| -> Result<f64> {
        s.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| err(format!("OBJ línea {}: número inválido {s}", linea + 1)))
    };
    for (linea, cruda) in texto.lines().enumerate() {
        let l = cruda.split('#').next().unwrap_or("").trim();
        if l.is_empty() {
            continue;
        }
        let partes: Vec<&str> = l.split_whitespace().collect();
        match partes[0] {
            "v" if partes.len() >= 4 => {
                vs.push([
                    num(partes[1], linea)?,
                    num(partes[2], linea)?,
                    num(partes[3], linea)?,
                ]);
            }
            "vt" if partes.len() >= 3 => {
                vts.push([num(partes[1], linea)?, num(partes[2], linea)?]);
            }
            "vn" if partes.len() >= 4 => {
                vns.push([
                    num(partes[1], linea)?,
                    num(partes[2], linea)?,
                    num(partes[3], linea)?,
                ]);
            }
            "f" if partes.len() >= 4 => {
                let mut cara = Vec::new();
                let indice = |s: &str, total: usize| -> Result<usize> {
                    let n: i64 = s.parse().map_err(|_| {
                        err(format!("OBJ línea {}: índice inválido {s}", linea + 1))
                    })?;
                    let i = if n > 0 { n - 1 } else { total as i64 + n };
                    if i < 0 || i as usize >= total {
                        return Err(err(format!(
                            "OBJ línea {}: índice fuera de rango {s}",
                            linea + 1
                        )));
                    }
                    Ok(i as usize)
                };
                for p in &partes[1..] {
                    let campos: Vec<&str> = p.split('/').collect();
                    if campos.is_empty() || campos.len() > 3 || campos[0].is_empty() {
                        return Err(err(format!(
                            "OBJ línea {}: vértice de cara inválido {p}",
                            linea + 1
                        )));
                    }
                    let v = indice(campos[0], vs.len())?;
                    let vt = match campos.get(1) {
                        Some(s) if !s.is_empty() => Some(indice(s, vts.len())?),
                        _ => None,
                    };
                    let vn = match campos.get(2) {
                        Some(s) if !s.is_empty() => Some(indice(s, vns.len())?),
                        _ => None,
                    };
                    cara.push((v, vt, vn));
                }
                caras.push(cara);
            }
            "mtllib" | "usemtl" | "o" | "g" | "s" => {}
            otro => {
                return Err(err(format!(
                    "OBJ línea {}: directiva no soportada {otro}",
                    linea + 1
                )));
            }
        }
        if vs.len() > 1_000_000 || caras.len() > MAX_TRIANGULOS {
            return Err(err("OBJ: presupuesto de vértices/caras"));
        }
    }
    if vs.is_empty() || caras.is_empty() {
        return Err(err("OBJ: sin vértices o sin caras"));
    }
    // Normales suaves calculadas si alguna cara no trae vn.
    let mut suaves = vec![[0.; 3]; vs.len()];
    let mut triangulos: Vec<[VerticeObj; 3]> = vec![];
    for cara in &caras {
        for i in 1..cara.len() - 1 {
            triangulos.push([cara[0], cara[i], cara[i + 1]]);
        }
    }
    if triangulos.len() > MAX_TRIANGULOS {
        return Err(err("OBJ: presupuesto de triángulos"));
    }
    for t in &triangulos {
        let (a, b, c) = (vs[t[0].0], vs[t[1].0], vs[t[2].0]);
        let n = cross(sub(b, a), sub(c, a));
        for v in t {
            suaves[v.0] = add(suaves[v.0], n);
        }
    }
    // Vértices partidos por tupla (v, vt, vn): la costura UV/normal se
    // conserva exacta, sin soldar lo que el archivo separó.
    let mut mapa: BTreeMap<(usize, Option<usize>, Option<usize>), u32> = BTreeMap::new();
    let (mut posiciones, mut normales, mut uv, mut indices) = (vec![], vec![], vec![], vec![]);
    for t in &triangulos {
        let mut idx = [0u32; 3];
        for (k, v) in t.iter().enumerate() {
            idx[k] = *mapa.entry(*v).or_insert_with(|| {
                posiciones.push(vs[v.0]);
                let n = v.2.map_or(suaves[v.0], |i| vns[i]);
                normales.push(if norm(n) < 1e-15 {
                    [0., 1., 0.]
                } else {
                    normalizar(n)
                });
                uv.push(v.1.map_or([0., 0.], |i| vts[i]));
                (posiciones.len() - 1) as u32
            });
        }
        if idx[0] == idx[1] || idx[0] == idx[2] || idx[1] == idx[2] {
            return Err(err("OBJ: triángulo degenerado tras triangular"));
        }
        indices.push(idx);
    }
    let g = Geometria::Malla {
        posiciones,
        normales,
        uv,
        indices,
    };
    validar_geometria(&g)?;
    Ok(g)
}

// ------------------------------------------------------- preparación/render
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Estadisticas {
    pub objetos_visibles: usize,
    pub triangulos_entrada: usize,
    pub triangulos_descartados_frustum: usize,
    pub triangulos_sombra: usize,
    pub luces: usize,
    pub mapas_sombra: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EstadisticasRender {
    pub pixeles_testeados: u64,
    pub pixeles_sombreados: u64,
    pub triangulos_dibujados: usize,
    pub triangulos_recortados: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

struct TriMundo {
    pos: [V3; 3],
    normal: [V3; 3],
    uv: [[f64; 2]; 3],
    /// Compartido por objeto (Arc: las bandas de render lo leen en
    /// hilos); la textura va decodificada una vez, no por triángulo.
    material: std::sync::Arc<Material>,
    textura: Option<std::sync::Arc<TexturaDecodificada>>,
    textura_normal: Option<std::sync::Arc<TexturaDecodificada>>,
    /// Tangente de mundo (dirección de +u) y signo de mano para la
    /// bitangente `signo·(N×T)`. Tangente cero = UV degenerada:
    /// ese triángulo no perturba su normal, declarado.
    tangente: V3,
    signo_tangente: f64,
    recibe_sombra: bool,
    proyecta_sombra: bool,
}
impl TriMundo {
    fn transparente(&self) -> bool {
        self.material.opacidad < 1. || self.textura.as_ref().is_some_and(|t| t.tiene_alfa)
    }
}

struct MapaSombra {
    res: usize,
    profundidad: Vec<f32>,
    vista: Mat4,
    min: [f64; 2],
    max: [f64; 2],
    cerca: f64,
    lejos: f64,
}
impl MapaSombra {
    /// Factor de luz 0..1 con PCF 3×3; fuera del mapa = iluminado.
    fn factor(&self, mundo: V3, sesgo: f64) -> f32 {
        let v = self.vista.punto(mundo);
        let u = (v[0] - self.min[0]) / (self.max[0] - self.min[0]);
        let w = (v[1] - self.min[1]) / (self.max[1] - self.min[1]);
        if !(0. ..=1.).contains(&u) || !(0. ..=1.).contains(&w) {
            return 1.;
        }
        let d = (-v[2] - self.cerca) / (self.lejos - self.cerca);
        if !(0. ..=1.).contains(&d) {
            return 1.;
        }
        let (cx, cy) = ((u * self.res as f64) as i64, (w * self.res as f64) as i64);
        let mut suma = 0f32;
        for dy in -1..=1i64 {
            for dx in -1..=1i64 {
                let x = (cx + dx).clamp(0, self.res as i64 - 1) as usize;
                let y = (cy + dy).clamp(0, self.res as i64 - 1) as usize;
                let guardada = self.profundidad[y * self.res + x] as f64;
                suma += if d - sesgo <= guardada { 1. } else { 0. };
            }
        }
        suma / 9.
    }
}

struct LuzEval {
    tipo: LuzTipo,
    multiplicador: f64,
    mapa: Option<usize>,
    /// Precomputados por frame con la misma expresión que `sombrear`
    /// evaluaba por píxel (valores bit-idénticos, sin repetir
    /// normalizaciones ni productos constantes en el bucle caliente):
    /// direccional = dirección hacia la luz; spot = dirección del
    /// cono normalizada; resto = cero.
    dir_luz: V3,
    /// color × intensidad × multiplicador por canal (misma asociación
    /// izquierda que el cálculo por píxel).
    irradiancia: [f64; 3],
}

/// Frame 3D preparado una vez (mundo, sombras) y rasterizable por
/// regiones: el resultado por píxel no depende de la región, así que
/// preview en teselas y export a frame completo coinciden bit a bit.
pub struct Preparada {
    activa: bool,
    w: usize,
    h: usize,
    vista: Mat4,
    cam_pos: V3,
    tan_mitad: f64,
    aspecto: f64,
    orto_alto: Option<f64>,
    cerca: f64,
    lejos: f64,
    tris: Vec<TriMundo>,
    /// Orden de dibujo (opacos, luego transparentes de lejos a cerca)
    /// resuelto una vez al preparar: no depende de la región, así que
    /// teselas y bandas paralelas no lo recalculan ni lo reordenan.
    orden: Vec<usize>,
    luces: Vec<LuzEval>,
    mapas: Vec<MapaSombra>,
    fondo: Option<[f32; 4]>,
    muestras: usize,
    opacidad: f32,
    limites: [f64; 4],
    pub estadisticas: Estadisticas,
}

impl Escena {
    pub fn preparar(&self, frame: u64, w: usize, h: usize) -> Result<Preparada> {
        self.validar()?;
        if w == 0 || h == 0 || w > 16384 || h > 16384 {
            return Err(err("Escena 3D: dimensiones fuera de cotas"));
        }
        let base = Preparada {
            activa: false,
            w,
            h,
            vista: Mat4::identidad(),
            cam_pos: [0.; 3],
            tan_mitad: 1.,
            aspecto: w as f64 / h as f64,
            orto_alto: None,
            cerca: self.camara.near,
            lejos: self.camara.far,
            tris: vec![],
            orden: vec![],
            luces: vec![],
            mapas: vec![],
            fondo: self.fondo,
            muestras: self.muestras as usize,
            opacidad: self.opacidad,
            limites: [0., 0., 0., 0.],
            estadisticas: Estadisticas::default(),
        };
        if frame < self.start || frame >= self.end {
            return Ok(base);
        }
        let tau = frame - self.start;
        let (cam_pos, target, fov) = self.camara.en(tau);
        let vista = Mat4::vista(cam_pos, target, self.camara.up);
        let tan_mitad = (fov.to_radians() / 2.).tan();
        let aspecto = w as f64 / h as f64;
        let orto_alto = self.camara.ortografica.then_some(self.camara.orto_alto);
        let matrices = self.matrices_mundo(tau)?;
        let mut stats = Estadisticas {
            luces: self.luces.len(),
            ..Default::default()
        };
        let mut tris: Vec<TriMundo> = Vec::new();
        let mut limites = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        let mut detras = false;
        for o in &self.objetos {
            let Some(g) = &o.geometria else { continue };
            if !o.visible {
                continue;
            }
            stats.objetos_visibles += 1;
            stats.triangulos_entrada += g.triangulos();
            let malla = generar(g);
            let mundo = Mat4(matrices[&o.id]);
            // Esfera envolvente de mundo para culling de frustum.
            let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for p in &malla.posiciones {
                for i in 0..3 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
            let centro_local = mul(add(lo, hi), 0.5);
            let radio_local = dist(lo, hi) / 2.;
            let escala_max = (0..3)
                .map(|c| norm([mundo.0[0][c], mundo.0[1][c], mundo.0[2][c]]))
                .fold(0f64, f64::max);
            let centro = mundo.punto(centro_local);
            let radio = radio_local * escala_max;
            let cv = vista.punto(centro);
            let profundidad = -cv[2];
            let (mitad_x, mitad_y) = match orto_alto {
                Some(alto) => (alto / 2. * aspecto, alto / 2.),
                None => (
                    tan_mitad * aspecto * profundidad.max(0.),
                    tan_mitad * profundidad.max(0.),
                ),
            };
            if profundidad + radio < self.camara.near
                || profundidad - radio > self.camara.far
                || cv[0].abs() > mitad_x + radio
                || cv[1].abs() > mitad_y + radio
            {
                stats.triangulos_descartados_frustum += g.triangulos();
                continue;
            }
            let material = std::sync::Arc::new(o.material.clone());
            let textura = match &o.material.textura {
                Some(t) => Some(std::sync::Arc::new(t.decodificar()?)),
                None => None,
            };
            let textura_normal = match &o.material.textura_normal {
                Some(t) => Some(std::sync::Arc::new(t.decodificar()?)),
                None => None,
            };
            for t in &malla.indices {
                let pos = t.map(|i| mundo.punto(malla.posiciones[i as usize]));
                let normal = t.map(|i| mundo.normal(malla.normales[i as usize]));
                for p in &pos {
                    let v = vista.punto(*p);
                    if -v[2] <= self.camara.near {
                        detras = true;
                    } else {
                        let (ndc_x, ndc_y) = proyectar(v, tan_mitad, aspecto, orto_alto);
                        let (sx, sy) = (
                            (ndc_x * 0.5 + 0.5) * w as f64,
                            (0.5 - ndc_y * 0.5) * h as f64,
                        );
                        limites[0] = limites[0].min(sx);
                        limites[1] = limites[1].min(sy);
                        limites[2] = limites[2].max(sx);
                        limites[3] = limites[3].max(sy);
                    }
                }
                let uv = t.map(|i| malla.uv[i as usize]);
                // Tangente desde las derivadas UV del triángulo en
                // mundo (Lengyel): T = (e1·dv2 − e2·dv1)/det, con
                // det = du1·dv2 − du2·dv1; el signo de det es la
                // mano del marco (UV espejada). Sin mapa de relieve
                // no se calcula: el camino histórico no paga nada.
                let (tangente, signo_tangente) = if textura_normal.is_some() {
                    let e1 = sub(pos[1], pos[0]);
                    let e2 = sub(pos[2], pos[0]);
                    let duv1 = [uv[1][0] - uv[0][0], uv[1][1] - uv[0][1]];
                    let duv2 = [uv[2][0] - uv[0][0], uv[2][1] - uv[0][1]];
                    let det = duv1[0] * duv2[1] - duv2[0] * duv1[1];
                    if det.abs() < 1e-12 {
                        ([0.; 3], 1.)
                    } else {
                        let t = mul(
                            sub(mul(e1, duv2[1]), mul(e2, duv1[1])),
                            1. / det,
                        );
                        if norm(t) < 1e-12 {
                            ([0.; 3], 1.)
                        } else {
                            (normalizar(t), det.signum())
                        }
                    }
                } else {
                    ([0.; 3], 1.)
                };
                tris.push(TriMundo {
                    pos,
                    normal,
                    uv,
                    material: material.clone(),
                    textura: textura.clone(),
                    textura_normal: textura_normal.clone(),
                    tangente,
                    signo_tangente,
                    recibe_sombra: o.recibe_sombra,
                    proyecta_sombra: o.proyecta_sombra,
                });
            }
        }
        if detras || tris.is_empty() && self.fondo.is_some() {
            limites = [0., 0., w as f64, h as f64];
        }
        // Shadow maps direccionales sobre los triángulos que quedan.
        let mut mapas: Vec<MapaSombra> = Vec::new();
        let mut luces: Vec<LuzEval> = Vec::new();
        for l in &self.luces {
            // Luz evaluada en τ (posición/dirección/color/ángulo
            // animados): la sombra se construye con la dirección de
            // este frame, no con la base.
            let tipo = l.tipo_en(tau);
            let mut mapa = None;
            if let LuzTipo::Direccional {
                dir, sombra: true, ..
            } = &tipo
                && norm(*dir) > 1e-9
                && self.res_sombra > 0
                && tris.iter().any(|t| t.proyecta_sombra)
            {
                mapa = Some(mapas.len());
                mapas.push(construir_sombra(&tris, *dir, self.res_sombra));
                stats.triangulos_sombra += tris.iter().filter(|t| t.proyecta_sombra).count();
            }
            let mult = l.multiplicador(tau);
            let (dir_luz, irradiancia) = match &tipo {
                LuzTipo::Ambiente { color, intensidad } => (
                    [0.; 3],
                    std::array::from_fn(|c| color[c] as f64 * *intensidad as f64 * mult),
                ),
                LuzTipo::Direccional {
                    dir,
                    color,
                    intensidad,
                    ..
                } => (
                    normalizar(mul(*dir, -1.)),
                    std::array::from_fn(|c| color[c] as f64 * *intensidad as f64 * mult),
                ),
                LuzTipo::Puntual {
                    color, intensidad, ..
                }
                | LuzTipo::Spot {
                    color, intensidad, ..
                } => (
                    match &tipo {
                        LuzTipo::Spot { dir, .. } => normalizar(*dir),
                        _ => [0.; 3],
                    },
                    std::array::from_fn(|c| color[c] as f64 * *intensidad as f64 * mult),
                ),
            };
            luces.push(LuzEval {
                tipo,
                multiplicador: mult,
                mapa,
                dir_luz,
                irradiancia,
            });
        }
        stats.mapas_sombra = mapas.len();
        // Orden de dibujo una sola vez (antes: sort por región/banda
        // con la profundidad del centroide recalculada en cada
        // comparación del comparador).
        let profundidad_tri: Vec<f64> = tris
            .iter()
            .map(|t| {
                let c = mul(add(add(t.pos[0], t.pos[1]), t.pos[2]), 1. / 3.);
                -vista.punto(c)[2]
            })
            .collect();
        let mut orden: Vec<usize> = (0..tris.len()).collect();
        orden.sort_by(|&a, &b| {
            let ta = tris[a].transparente();
            let tb = tris[b].transparente();
            ta.cmp(&tb).then_with(|| {
                if ta {
                    profundidad_tri[b]
                        .partial_cmp(&profundidad_tri[a])
                        .unwrap_or(std::cmp::Ordering::Equal)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
        });
        Ok(Preparada {
            activa: true,
            vista,
            cam_pos,
            tan_mitad,
            orto_alto,
            tris,
            orden,
            luces,
            mapas,
            limites,
            estadisticas: stats,
            ..base
        })
    }

    /// Render a frame completo (export y pruebas); el preview usa la
    /// misma `Preparada` por regiones con idéntico resultado.
    pub fn render(
        &self,
        frame: u64,
        w: usize,
        h: usize,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(Vec<Pixel>, Estadisticas, EstadisticasRender)> {
        let p = self.preparar(frame, w, h)?;
        let stats = p.estadisticas;
        let (pixeles, render) = p.render_region(Region { x: 0, y: 0, w, h }, cancel)?;
        Ok((pixeles, stats, render))
    }
}

fn proyectar(v: V3, tan_mitad: f64, aspecto: f64, orto_alto: Option<f64>) -> (f64, f64) {
    match orto_alto {
        Some(alto) => (v[0] / (alto / 2. * aspecto), v[1] / (alto / 2.)),
        None => {
            let d = -v[2];
            (v[0] / (d * tan_mitad * aspecto), v[1] / (d * tan_mitad))
        }
    }
}

fn construir_sombra(tris: &[TriMundo], dir: V3, res: usize) -> MapaSombra {
    let dir = normalizar(dir);
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for t in tris {
        for p in &t.pos {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
    }
    let centro = mul(add(lo, hi), 0.5);
    let radio = (dist(lo, hi) / 2.).max(0.5);
    let ojo = sub(centro, mul(dir, radio + 1.));
    let up = if dir[1].abs() < 0.9 {
        [0., 1., 0.]
    } else {
        [1., 0., 0.]
    };
    let vista = Mat4::vista(ojo, centro, up);
    let (mut min, mut max) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for t in tris {
        for p in &t.pos {
            let v = vista.punto(*p);
            for i in 0..2 {
                min[i] = min[i].min(v[i]);
                max[i] = max[i].max(v[i]);
            }
        }
    }
    for i in 0..2 {
        if max[i] - min[i] < 1e-9 {
            max[i] = min[i] + 1e-9;
        }
    }
    let (cerca, lejos) = (0.5, 2. * radio + 2.);
    let mut profundidad = vec![1f32; res * res];
    for t in tris.iter().filter(|t| t.proyecta_sombra) {
        let v: [V3; 3] = t.pos.map(|p| vista.punto(p));
        let s: [[f64; 2]; 3] = v.map(|p| {
            [
                (p[0] - min[0]) / (max[0] - min[0]) * res as f64,
                (p[1] - min[1]) / (max[1] - min[1]) * res as f64,
            ]
        });
        let area =
            (s[1][0] - s[0][0]) * (s[2][1] - s[0][1]) - (s[1][1] - s[0][1]) * (s[2][0] - s[0][0]);
        if area.abs() < 1e-12 {
            continue;
        }
        let x0 = s
            .iter()
            .map(|p| p[0])
            .fold(f64::INFINITY, f64::min)
            .floor()
            .max(0.) as usize;
        let x1 = s
            .iter()
            .map(|p| p[0])
            .fold(f64::NEG_INFINITY, f64::max)
            .ceil()
            .min(res as f64) as usize;
        let y0 = s
            .iter()
            .map(|p| p[1])
            .fold(f64::INFINITY, f64::min)
            .floor()
            .max(0.) as usize;
        let y1 = s
            .iter()
            .map(|p| p[1])
            .fold(f64::NEG_INFINITY, f64::max)
            .ceil()
            .min(res as f64) as usize;
        for y in y0..y1 {
            for x in x0..x1 {
                let p = [x as f64 + 0.5, y as f64 + 0.5];
                let q = baricentricas(s, p, area);
                if q.iter().any(|v| *v < -1e-12) {
                    continue;
                }
                let d =
                    (-(q[0] * v[0][2] + q[1] * v[1][2] + q[2] * v[2][2]) - cerca) / (lejos - cerca);
                let i = y * res + x;
                if (d as f32) < profundidad[i] {
                    profundidad[i] = d as f32;
                }
            }
        }
    }
    MapaSombra {
        res,
        profundidad,
        vista,
        min,
        max,
        cerca,
        lejos,
    }
}

fn baricentricas(s: [[f64; 2]; 3], p: [f64; 2], area: f64) -> [f64; 3] {
    let borde =
        |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    [
        borde(s[1], s[2]) / area,
        borde(s[2], s[0]) / area,
        borde(s[0], s[1]) / area,
    ]
}

#[derive(Clone, Copy)]
struct VerticeVista {
    vista: V3,
    mundo: V3,
    normal: V3,
    uv: [f64; 2],
}
impl VerticeVista {
    fn mezcla(&self, o: &Self, t: f64) -> Self {
        Self {
            vista: mezcla3(self.vista, o.vista, t),
            mundo: mezcla3(self.mundo, o.mundo, t),
            normal: mezcla3(self.normal, o.normal, t),
            uv: [
                self.uv[0] + (o.uv[0] - self.uv[0]) * t,
                self.uv[1] + (o.uv[1] - self.uv[1]) * t,
            ],
        }
    }
}

/// Recorte Sutherland–Hodgman contra un plano de vista: conserva
/// −z >= limite (cerca) o −z <= limite (lejos) interpolando atributos.
fn recortar(poli: Vec<VerticeVista>, limite: f64, cerca: bool) -> Vec<VerticeVista> {
    if poli.is_empty() {
        return poli;
    }
    let dentro = |v: &VerticeVista| {
        if cerca {
            -v.vista[2] >= limite
        } else {
            -v.vista[2] <= limite
        }
    };
    let mut salida = Vec::with_capacity(poli.len() + 1);
    for i in 0..poli.len() {
        let (a, b) = (poli[i], poli[(i + 1) % poli.len()]);
        let (da, db) = (dentro(&a), dentro(&b));
        if da {
            salida.push(a);
        }
        if da != db {
            let t = (-limite - a.vista[2]) / (b.vista[2] - a.vista[2]);
            salida.push(a.mezcla(&b, t.clamp(0., 1.)));
        }
    }
    salida
}

impl Preparada {
    pub fn activa(&self) -> bool {
        self.activa
    }
    pub fn intersecta(&self, x: usize, y: usize, w: usize, h: usize) -> bool {
        self.activa
            && self.limites[0] < (x + w) as f64
            && self.limites[1] < (y + h) as f64
            && self.limites[2] > x as f64
            && self.limites[3] > y as f64
    }

    /// Hilos de raster para regiones grandes: núcleos disponibles
    /// (tope 8), o `DOUNO_3D_HILOS=1..16` para fijarlo (pruebas de
    /// paridad y máquinas compartidas). Solo afecta al tiempo: el
    /// resultado por píxel es bit-idéntico con cualquier número de
    /// hilos porque cada banda es una región y la región ya era
    /// bit-idéntica al frame completo.
    pub fn hilos_render() -> usize {
        static HILOS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        *HILOS.get_or_init(|| {
            std::env::var("DOUNO_3D_HILOS")
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
                .map(|n| n.clamp(1, 16))
                .unwrap_or_else(|| {
                    std::thread::available_parallelism().map_or(1, |n| n.get().min(8))
                })
        })
    }

    pub fn render_region(
        &self,
        region: Region,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(Vec<Pixel>, EstadisticasRender)> {
        self.render_region_hilos(region, Self::hilos_render(), cancel)
    }

    /// Render de región repartido en bandas horizontales entre
    /// `hilos` hilos `std` (sin dependencias). Bandas disjuntas con
    /// buffer y z-buffer propios: píxeles bit-idénticos al render de
    /// un hilo y estadísticas exactas (testeados/sombreados suman;
    /// triángulos dibujados/recortados son por preparación, iguales
    /// en cada banda, y se toma el valor común). El presupuesto
    /// `MAX_TESTEADOS` se comparte entre bandas con un contador
    /// atómico por fila, así que el límite total no se multiplica
    /// por el número de hilos. La cancelación se comprueba antes y
    /// después de las bandas (el `cancel` del editor no es `Sync` y
    /// no puede viajar a los hilos): la latencia de cancelación
    /// queda acotada por una banda, menor que la región entera.
    /// Regiones pequeñas (< 256×256) van en un hilo: el preview por
    /// teselas con caché no paga arranque de hilos por tesela sucia
    /// pequeña, y una tesela de export de 256×256 sí se reparte.
    pub fn render_region_hilos(
        &self,
        region: Region,
        hilos: usize,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(Vec<Pixel>, EstadisticasRender)> {
        if region.w == 0
            || region.h == 0
            || region.x + region.w > self.w
            || region.y + region.h > self.h
        {
            return Err(err("Escena 3D: región fuera del frame"));
        }
        let hilos = hilos.clamp(1, 16).min(region.h);
        if hilos == 1 || !self.activa || region.w * region.h < 256 * 256 {
            return self.render_banda(region, cancel, None);
        }
        if cancel() {
            return Err(err("Escena 3D: cancelado"));
        }
        let presupuesto = std::sync::atomic::AtomicU64::new(0);
        let (base, resto) = (region.h / hilos, region.h % hilos);
        let mut bandas = Vec::with_capacity(hilos);
        let mut y = region.y;
        for i in 0..hilos {
            let alto = base + usize::from(i < resto);
            bandas.push(Region {
                y,
                h: alto,
                ..region
            });
            y += alto;
        }
        let resultados: Vec<Result<(Vec<Pixel>, EstadisticasRender)>> =
            std::thread::scope(|scope| {
                let handles: Vec<_> = bandas
                    .iter()
                    .map(|&banda| {
                        let presupuesto = &presupuesto;
                        scope.spawn(move || self.render_banda(banda, &|| false, Some(presupuesto)))
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|h| {
                        h.join()
                            .unwrap_or_else(|_| Err(err("Escena 3D: hilo de render caído")))
                    })
                    .collect()
            });
        if cancel() {
            return Err(err("Escena 3D: cancelado"));
        }
        let mut salida = Vec::with_capacity(region.w * region.h);
        let mut stats = EstadisticasRender::default();
        for resultado in resultados {
            let (pixeles, banda) = resultado?;
            salida.extend_from_slice(&pixeles);
            stats.pixeles_testeados += banda.pixeles_testeados;
            stats.pixeles_sombreados += banda.pixeles_sombreados;
            stats.triangulos_dibujados = stats.triangulos_dibujados.max(banda.triangulos_dibujados);
            stats.triangulos_recortados =
                stats.triangulos_recortados.max(banda.triangulos_recortados);
        }
        Ok((salida, stats))
    }

    fn render_banda(
        &self,
        region: Region,
        cancel: &dyn Fn() -> bool,
        presupuesto: Option<&std::sync::atomic::AtomicU64>,
    ) -> Result<(Vec<Pixel>, EstadisticasRender)> {
        let mut stats = EstadisticasRender::default();
        if region.w == 0
            || region.h == 0
            || region.x + region.w > self.w
            || region.y + region.h > self.h
        {
            return Err(err("Escena 3D: región fuera del frame"));
        }
        let n = region.w * region.h;
        if !self.activa {
            return Ok((vec![Pixel::default(); n], stats));
        }
        let ss = self.muestras;
        let (bw, bh) = (region.w * ss, region.h * ss);
        if bw.checked_mul(bh).is_none_or(|px| px > 64 * 1024 * 1024) {
            return Err(err(
                "Escena 3D: presupuesto de buffer SSAA; renderiza por teselas",
            ));
        }
        let fondo = self.fondo.map_or(Pixel::default(), |f| {
            Pixel::from_straight([f[0], f[1], f[2]], f[3])
        });
        let mut buffer = vec![fondo; bw * bh];
        let mut profundidad = vec![f64::INFINITY; bw * bh];
        // Orden resuelto al preparar (opacos, transparentes de lejos
        // a cerca): idéntico para cada tesela/banda.
        for &ti in &self.orden {
            if cancel() {
                return Err(err("Escena 3D: cancelado"));
            }
            let tri = &self.tris[ti];
            let poli: Vec<VerticeVista> = (0..3)
                .map(|i| VerticeVista {
                    vista: self.vista.punto(tri.pos[i]),
                    mundo: tri.pos[i],
                    normal: tri.normal[i],
                    uv: tri.uv[i],
                })
                .collect();
            // Cara trasera por normal geométrica en vista (antes del
            // recorte, que conserva la orientación).
            let gn = cross(
                sub(poli[1].vista, poli[0].vista),
                sub(poli[2].vista, poli[0].vista),
            );
            let frente = gn[2] > 0.;
            if !frente && !tri.material.doble_cara {
                continue;
            }
            let recortado = recortar(recortar(poli, self.cerca, true), self.lejos, false);
            if recortado.len() < 3 {
                continue;
            }
            if recortado.len() > 3 {
                stats.triangulos_recortados += 1;
            }
            stats.triangulos_dibujados += 1;
            for i in 1..recortado.len() - 1 {
                self.rasterizar(
                    [recortado[0], recortado[i], recortado[i + 1]],
                    tri,
                    frente,
                    region,
                    &mut buffer,
                    &mut profundidad,
                    &mut stats,
                    cancel,
                    presupuesto,
                )?;
            }
        }
        // Downsample SSAA (promedio premultiplicado) + opacidad de pieza.
        let mut salida = vec![Pixel::default(); n];
        let inv = 1. / (ss * ss) as f32;
        for y in 0..region.h {
            for x in 0..region.w {
                let mut acc = Pixel::default();
                for dy in 0..ss {
                    for dx in 0..ss {
                        let p = buffer[(y * ss + dy) * bw + x * ss + dx];
                        acc.rgb = std::array::from_fn(|c| acc.rgb[c] + p.rgb[c]);
                        acc.a += p.a;
                    }
                }
                salida[y * region.w + x] = Pixel {
                    rgb: acc.rgb.map(|v| v * inv),
                    a: acc.a * inv,
                }
                .opacity(self.opacidad);
            }
        }
        Ok((salida, stats))
    }

    #[allow(clippy::too_many_arguments)]
    fn rasterizar(
        &self,
        v: [VerticeVista; 3],
        tri: &TriMundo,
        frente: bool,
        region: Region,
        buffer: &mut [Pixel],
        profundidad: &mut [f64],
        stats: &mut EstadisticasRender,
        cancel: &dyn Fn() -> bool,
        presupuesto: Option<&std::sync::atomic::AtomicU64>,
    ) -> Result<()> {
        let ss = self.muestras as f64;
        let pantalla: [[f64; 2]; 3] = v.map(|p| {
            let (nx, ny) = proyectar(p.vista, self.tan_mitad, self.aspecto, self.orto_alto);
            [
                ((nx * 0.5 + 0.5) * self.w as f64 - region.x as f64) * ss,
                ((0.5 - ny * 0.5) * self.h as f64 - region.y as f64) * ss,
            ]
        });
        let area = (pantalla[1][0] - pantalla[0][0]) * (pantalla[2][1] - pantalla[0][1])
            - (pantalla[1][1] - pantalla[0][1]) * (pantalla[2][0] - pantalla[0][0]);
        if area.abs() < 1e-12
            || pantalla
                .iter()
                .flatten()
                .any(|c| !c.is_finite() || c.abs() > 1e9)
        {
            return Ok(());
        }
        let bw = region.w * self.muestras;
        let bh = region.h * self.muestras;
        let x0 = pantalla
            .iter()
            .map(|p| p[0])
            .fold(f64::INFINITY, f64::min)
            .floor()
            .clamp(0., bw as f64) as usize;
        let x1 = pantalla
            .iter()
            .map(|p| p[0])
            .fold(f64::NEG_INFINITY, f64::max)
            .ceil()
            .clamp(0., bw as f64) as usize;
        let y0 = pantalla
            .iter()
            .map(|p| p[1])
            .fold(f64::INFINITY, f64::min)
            .floor()
            .clamp(0., bh as f64) as usize;
        let y1 = pantalla
            .iter()
            .map(|p| p[1])
            .fold(f64::NEG_INFINITY, f64::max)
            .ceil()
            .clamp(0., bh as f64) as usize;
        let transparente = tri.transparente();
        for y in y0..y1 {
            if y % 32 == 0 && cancel() {
                return Err(err("Escena 3D: cancelado"));
            }
            // Presupuesto compartido entre bandas: se carga la fila
            // entera de una vez (el conteo local sigue por píxel y el
            // total final es exacto; solo cambia en qué píxel de la
            // fila salta la abstención cuando se supera).
            if let Some(presupuesto) = presupuesto
                && presupuesto.fetch_add((x1 - x0) as u64, std::sync::atomic::Ordering::Relaxed)
                    + (x1 - x0) as u64
                    > MAX_TESTEADOS
            {
                return Err(err("Escena 3D: presupuesto de trabajo del rasterizador"));
            }
            for x in x0..x1 {
                stats.pixeles_testeados += 1;
                if stats.pixeles_testeados > MAX_TESTEADOS {
                    return Err(err("Escena 3D: presupuesto de trabajo del rasterizador"));
                }
                let p = [x as f64 + 0.5, y as f64 + 0.5];
                let q = baricentricas(pantalla, p, area);
                if q.iter().any(|v| *v < -1e-12) {
                    continue;
                }
                // Interpolación perspectiva-correcta (orto: peso 1).
                let pesos: [f64; 3] = std::array::from_fn(|i| {
                    if self.orto_alto.is_some() {
                        q[i]
                    } else {
                        q[i] / (-v[i].vista[2])
                    }
                });
                let suma = pesos[0] + pesos[1] + pesos[2];
                if suma <= 0. {
                    continue;
                }
                // Interpolación desplegada (antes: cierres `dyn Fn`
                // por componente y píxel; en debug eso dominaba).
                // Mismas operaciones en el mismo orden: bit-idéntico.
                let d = (pesos[0] * -v[0].vista[2]
                    + pesos[1] * -v[1].vista[2]
                    + pesos[2] * -v[2].vista[2])
                    / suma;
                let i = y * bw + x;
                if d >= profundidad[i] {
                    continue;
                }
                let mundo = [
                    (pesos[0] * v[0].mundo[0]
                        + pesos[1] * v[1].mundo[0]
                        + pesos[2] * v[2].mundo[0])
                        / suma,
                    (pesos[0] * v[0].mundo[1]
                        + pesos[1] * v[1].mundo[1]
                        + pesos[2] * v[2].mundo[1])
                        / suma,
                    (pesos[0] * v[0].mundo[2]
                        + pesos[1] * v[1].mundo[2]
                        + pesos[2] * v[2].mundo[2])
                        / suma,
                ];
                let mut normal = normalizar([
                    (pesos[0] * v[0].normal[0]
                        + pesos[1] * v[1].normal[0]
                        + pesos[2] * v[2].normal[0])
                        / suma,
                    (pesos[0] * v[0].normal[1]
                        + pesos[1] * v[1].normal[1]
                        + pesos[2] * v[2].normal[1])
                        / suma,
                    (pesos[0] * v[0].normal[2]
                        + pesos[1] * v[1].normal[2]
                        + pesos[2] * v[2].normal[2])
                        / suma,
                ]);
                if !frente {
                    normal = mul(normal, -1.);
                }
                let uv = [
                    (pesos[0] * v[0].uv[0] + pesos[1] * v[1].uv[0] + pesos[2] * v[2].uv[0]) / suma,
                    (pesos[0] * v[0].uv[1] + pesos[1] * v[1].uv[1] + pesos[2] * v[2].uv[1]) / suma,
                ];
                let (color, alfa) = self.sombrear(tri, mundo, normal, uv);
                stats.pixeles_sombreados += 1;
                let fuente = Pixel::from_straight(color, alfa);
                if transparente {
                    buffer[i] = fuente.over(buffer[i], crate::compositor::Blend::Normal);
                } else {
                    profundidad[i] = d;
                    buffer[i] = fuente;
                }
            }
        }
        Ok(())
    }

    /// GGX directo (Cook-Torrance: D GGX, G Smith, F Schlick) +
    /// ambiente. Salida lineal recta, puede superar 1 (HDR de pieza).
    /// Devuelve (color lineal recto, alfa efectivo: opacidad del
    /// material × alfa de la textura muestreada).
    fn sombrear(&self, tri: &TriMundo, mundo: V3, normal: V3, uv: [f64; 2]) -> ([f32; 3], f32) {
        let m = &tri.material;
        let mut base = m.base;
        if let Some(ch) = &m.checker {
            let celda = (uv[0] * ch.escala).floor() as i64 + (uv[1] * ch.escala).floor() as i64;
            if celda.rem_euclid(2) == 1 {
                base = ch.color2;
            }
        }
        let mut alfa_efectivo = m.opacidad;
        if let Some(t) = &tri.textura {
            let muestra = t.muestrear(uv);
            base = std::array::from_fn(|c| base[c] * muestra[c]);
            alfa_efectivo *= muestra[3];
        }
        // Relieve: marco tangente ortonormalizado contra la normal
        // interpolada (Gram–Schmidt por píxel), bitangente con su
        // signo de mano. Sin mapa o con UV degenerada, la normal
        // histórica tal cual.
        let n = match &tri.textura_normal {
            Some(t) if norm(tri.tangente) > 0.5 => {
                let v = t.muestrear_vector(uv);
                let fuerza = f64::from(m.fuerza_normal);
                let tangente = normalizar(sub(
                    tri.tangente,
                    mul(normal, dot(normal, tri.tangente)),
                ));
                let bitangente = mul(cross(normal, tangente), tri.signo_tangente);
                let perturbada = add(
                    add(
                        mul(tangente, v[0] * fuerza),
                        mul(bitangente, v[1] * fuerza),
                    ),
                    mul(normal, v[2]),
                );
                if norm(perturbada) < 1e-12 {
                    normal
                } else {
                    normalizar(perturbada)
                }
            }
            _ => normal,
        };
        let vista = normalizar(sub(self.cam_pos, mundo));
        let ndv = dot(n, vista).clamp(0., 1.);
        let rugosidad = (m.roughness as f64).clamp(0.03, 1.);
        let alfa = rugosidad * rugosidad;
        let f0: [f64; 3] =
            std::array::from_fn(|c| 0.04 + (base[c] as f64 - 0.04) * m.metalness as f64);
        let mut salida = [
            m.emisivo[0] as f64,
            m.emisivo[1] as f64,
            m.emisivo[2] as f64,
        ];
        for luz in &self.luces {
            let mult = luz.multiplicador;
            if mult <= 0. {
                continue;
            }
            // (dirección a la luz, color×intensidad efectiva, sombra)
            // `luz.irradiancia`/`luz.dir_luz` traen precomputados por
            // frame los productos y normalizaciones constantes (misma
            // expresión y asociación: bit-idéntico por píxel).
            let (l, irradiancia, sombra): (V3, [f64; 3], f32) = match &luz.tipo {
                LuzTipo::Ambiente { color, intensidad } => {
                    for c in 0..3 {
                        salida[c] += base[c] as f64
                            * (1. - m.metalness as f64)
                            * color[c] as f64
                            * *intensidad as f64
                            * mult;
                    }
                    continue;
                }
                LuzTipo::Direccional { .. } => {
                    let l = luz.dir_luz;
                    let factor = match (luz.mapa, tri.recibe_sombra) {
                        (Some(i), true) => {
                            let sesgo = 0.0005 + 0.002 * (1. - dot(n, l).clamp(0., 1.));
                            self.mapas[i].factor(mundo, sesgo)
                        }
                        _ => 1.,
                    };
                    (l, luz.irradiancia, factor)
                }
                LuzTipo::Puntual { pos, alcance, .. } => {
                    let (l, att) = atenuacion(sub(*pos, mundo), *alcance);
                    (l, std::array::from_fn(|c| luz.irradiancia[c] * att), 1.)
                }
                LuzTipo::Spot {
                    pos,
                    alcance,
                    angulo_deg,
                    penumbra,
                    ..
                } => {
                    let (l, att) = atenuacion(sub(*pos, mundo), *alcance);
                    let coseno = dot(mul(l, -1.), luz.dir_luz);
                    let externo = angulo_deg.to_radians().cos();
                    let interno = (angulo_deg * (1. - penumbra)).to_radians().cos();
                    let cono = if interno > externo {
                        let t = ((coseno - externo) / (interno - externo)).clamp(0., 1.);
                        t * t * (3. - 2. * t)
                    } else if coseno >= externo {
                        1.
                    } else {
                        0.
                    };
                    (
                        l,
                        std::array::from_fn(|c| luz.irradiancia[c] * att * cono),
                        1.,
                    )
                }
            };
            let ndl = dot(n, l);
            if ndl <= 0. || sombra <= 0. {
                continue;
            }
            let h = normalizar(add(l, vista));
            let ndh = dot(n, h).clamp(0., 1.);
            let vdh = dot(vista, h).clamp(0., 1.);
            // D GGX
            let d_ggx = alfa * alfa
                / (std::f64::consts::PI * (ndh * ndh * (alfa * alfa - 1.) + 1.).powi(2));
            // G Smith (Schlick-GGX, k = alfa/2 directo)
            let k = alfa / 2.;
            let g1 = |x: f64| x / (x * (1. - k) + k);
            let g = g1(ndl) * g1(ndv.max(1e-6));
            for c in 0..3 {
                let f = f0[c] + (1. - f0[c]) * (1. - vdh).powi(5);
                // π plegado en la irradiancia (convención Blender:
                // sol de intensidad 1 ≈ albedo pleno de frente).
                let especular = std::f64::consts::PI * d_ggx * g * f / (4. * ndl * ndv.max(1e-6));
                let difuso = base[c] as f64 * (1. - m.metalness as f64);
                salida[c] += (difuso + especular) * irradiancia[c] * ndl * sombra as f64;
            }
        }
        (salida.map(|v| v.clamp(0., 65504.) as f32), alfa_efectivo)
    }
}

/// Inverso cuadrado con corte suave tipo Blender:
/// att = clamp(1−(d/alcance)^4)^2 / max(d², ε); alcance 0 = sin corte.
fn atenuacion(hacia_luz: V3, alcance: f64) -> (V3, f64) {
    let d = norm(hacia_luz);
    if d < 1e-12 {
        return ([0., 1., 0.], 0.);
    }
    let mut att = 1. / (d * d).max(1e-6);
    if alcance > 0. {
        let t = (d / alcance).powi(4);
        att *= (1. - t).clamp(0., 1.).powi(2);
    }
    (mul(hacia_luz, 1. / d), att)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn objeto(id: &str, geometria: Geometria, pos: V3) -> Objeto {
        Objeto {
            id: id.into(),
            nombre: String::new(),
            padre: None,
            geometria: Some(geometria),
            material: Material::default(),
            transform: Transform {
                pos,
                ..Default::default()
            },
            claves: vec![],
            visible: true,
            proyecta_sombra: true,
            recibe_sombra: true,
        }
    }
    fn sol(dir: V3, sombra: bool) -> Luz {
        Luz {
            id: "sol".into(),
            tipo: LuzTipo::Direccional {
                dir,
                color: [1.; 3],
                intensidad: 1.,
                sombra,
            },
            claves_intensidad: vec![],
            claves: vec![],
        }
    }
    fn escena(objetos: Vec<Objeto>) -> Escena {
        Escena {
            start: 0,
            end: 90,
            luces: vec![sol([-0.5, -0.8, -1.], false)],
            objetos,
            ..Default::default()
        }
    }
    fn centro(pixeles: &[Pixel], w: usize, h: usize) -> Pixel {
        pixeles[(h / 2) * w + w / 2]
    }

    #[test]
    fn primitivas_conteos_y_normales() {
        let casos = [
            (
                Geometria::Cubo {
                    tamano: [1.; 3],
                    subdiv: 4,
                },
                192,
            ),
            (
                Geometria::Esfera {
                    radio: 1.,
                    segmentos: 32,
                    anillos: 16,
                },
                1024,
            ),
            (
                Geometria::Cilindro {
                    radio: 1.,
                    alto: 2.,
                    segmentos: 24,
                    tapas: true,
                },
                96,
            ),
            (
                Geometria::Cono {
                    radio: 1.,
                    alto: 2.,
                    segmentos: 24,
                    tapa: true,
                },
                72,
            ),
            (
                Geometria::Toro {
                    mayor: 1.,
                    menor: 0.3,
                    segmentos: 32,
                    anillos: 16,
                },
                1024,
            ),
            (
                Geometria::Plano {
                    tamano: [2., 2.],
                    subdiv: 8,
                },
                128,
            ),
        ];
        for (g, esperado) in casos {
            assert_eq!(g.triangulos(), esperado, "{}", g.nombre());
            let m = generar(&g);
            assert_eq!(m.indices.len(), esperado, "{}", g.nombre());
            assert!(
                m.normales.iter().all(|n| (norm(*n) - 1.).abs() < 1e-9),
                "normales no unitarias en {}",
                g.nombre()
            );
            assert_eq!(m.uv.len(), m.posiciones.len());
        }
        // Esfera: todo vértice sobre el radio exacto.
        let m = generar(&Geometria::Esfera {
            radio: 2.,
            segmentos: 16,
            anillos: 8,
        });
        assert!(m.posiciones.iter().all(|p| (norm(*p) - 2.).abs() < 1e-9));
    }

    #[test]
    fn jerarquia_padre_hijo_y_animacion() {
        let mut padre = objeto(
            "padre",
            Geometria::Cubo {
                tamano: [1.; 3],
                subdiv: 1,
            },
            [0.; 3],
        );
        padre.transform.rot_deg = [0., 0., 90.];
        padre.geometria = None; // vacío/grupo
        let mut hijo = objeto(
            "hijo",
            Geometria::Esfera {
                radio: 0.5,
                segmentos: 8,
                anillos: 4,
            },
            [1., 0., 0.],
        );
        hijo.padre = Some("padre".into());
        let e = escena(vec![padre, hijo]);
        e.validar().unwrap();
        let m = e.matrices_mundo(0).unwrap();
        // Hijo en x=1 local, padre rotado 90° en Z: mundo (0,1,0).
        assert!((m["hijo"][0][3]).abs() < 1e-9 && (m["hijo"][1][3] - 1.).abs() < 1e-9);
        // Claves con easing lineal: mitad exacta en τ=45.
        let mut o = objeto(
            "a",
            Geometria::Cubo {
                tamano: [1.; 3],
                subdiv: 1,
            },
            [0.; 3],
        );
        o.claves = vec![
            ClaveObjeto {
                frame: 0,
                pos: [-2., 0., 0.],
                rot_deg: [0.; 3],
                scale: [1.; 3],
                bezier: [0., 0., 1., 1.],
                modo: Interpolacion::Bezier,
            },
            ClaveObjeto {
                frame: 90 - 1,
                pos: [2., 0., 0.],
                rot_deg: [0., 180., 0.],
                scale: [2.; 3],
                bezier: [0., 0., 1., 1.],
                modo: Interpolacion::Bezier,
            },
        ];
        // dur=90, claves en 0 y 89; en 89 valor final exacto.
        assert_eq!(o.transform_en(89).pos[0], 2.);
        assert!((o.transform_en(0).pos[0] + 2.).abs() < 1e-12);
        let mitad = o.transform_en(44).pos[0];
        assert!(mitad.abs() < 0.05, "mitad {mitad}");
        // Cámara con claves: interpola pos/target/fov.
        let mut e2 = escena(vec![]);
        e2.camara.claves = vec![
            ClaveCamara {
                frame: 0,
                pos: [0., 0., 6.],
                target: [0.; 3],
                fov_deg: 40.,
                bezier: [0., 0., 1., 1.],
                modo: Interpolacion::Bezier,
            },
            ClaveCamara {
                frame: 89,
                pos: [6., 0., 0.],
                target: [0.; 3],
                fov_deg: 60.,
                bezier: [0., 0., 1., 1.],
                modo: Interpolacion::Bezier,
            },
        ];
        let (pos, _, fov) = e2.camara.en(89);
        assert_eq!(pos, [6., 0., 0.]);
        assert_eq!(fov, 60.);
    }

    #[test]
    fn esfera_iluminada_y_determinista() {
        let e = escena(vec![objeto(
            "esfera",
            Geometria::Esfera {
                radio: 1.2,
                segmentos: 48,
                anillos: 32,
            },
            [0.; 3],
        )]);
        let (a, stats, render) = e.render(0, 160, 90, &|| false).unwrap();
        let (b, _, _) = e.render(0, 160, 90, &|| false).unwrap();
        assert_eq!(a, b, "render no determinista");
        assert_eq!(stats.triangulos_entrada, 48 * 32 * 2);
        let c = centro(&a, 160, 90);
        assert_eq!(c.a, 1.);
        assert!(c.rgb[0] > 0.3, "centro oscuro: {c:?}");
        // Esquina transparente (sin fondo compone sobre vídeo).
        assert_eq!(a[0].a, 0.);
        let cubiertos = a.iter().filter(|p| p.a > 0.5).count();
        println!(
            "esfera 160x90: cobertura {cubiertos} px, testeados {}, sombreados {}",
            render.pixeles_testeados, render.pixeles_sombreados
        );
        assert!(cubiertos > 900 && cubiertos < 2000);
    }

    #[test]
    fn sombra_direccional_oscurece_el_suelo() {
        let suelo = |id: &str| {
            let mut o = objeto(
                id,
                Geometria::Plano {
                    tamano: [6., 6.],
                    subdiv: 1,
                },
                [0., -1., 0.],
            );
            o.material.base = [0.9; 3];
            o
        };
        let cubo = objeto(
            "cubo",
            Geometria::Cubo {
                tamano: [2.; 3],
                subdiv: 1,
            },
            [0., 0.5, 0.],
        );
        let mut con = escena(vec![suelo("suelo"), cubo.clone()]);
        con.luces = vec![sol([0., -1., 0.], true)];
        con.camara.pos = [0., 4., 6.];
        let mut sin = con.clone();
        sin.luces = vec![sol([0., -1., 0.], false)];
        let (a, stats, _) = con.render(0, 160, 90, &|| false).unwrap();
        let (b, _, _) = sin.render(0, 160, 90, &|| false).unwrap();
        assert_eq!(stats.mapas_sombra, 1);
        assert!(stats.triangulos_sombra > 0);
        // Suma de luz del suelo: con sombra debe perder una fracción
        // medible pero no todo (PCF + sesgo, sin acne total).
        let suma = |v: &[Pixel]| v.iter().map(|p| p.rgb[0] as f64).sum::<f64>();
        let (sa, sb) = (suma(&a), suma(&b));
        println!("sombra: suma con {sa:.1} sin {sb:.1} ratio {:.3}", sa / sb);
        assert!(sa < sb * 0.97, "sombra sin efecto medible");
        assert!(sa > sb * 0.5, "sombra/acne excesivo");
    }

    #[test]
    fn pbr_metal_rugosidad_y_puntual_spot() {
        let esfera = |metal: f32, rug: f32| {
            let mut o = objeto(
                "e",
                Geometria::Esfera {
                    radio: 1.2,
                    segmentos: 48,
                    anillos: 32,
                },
                [0.; 3],
            );
            o.material.metalness = metal;
            o.material.roughness = rug;
            o.material.base = [0.9, 0.3, 0.2];
            o
        };
        let maximo = |e: &Escena| {
            e.render(0, 120, 90, &|| false)
                .unwrap()
                .0
                .iter()
                .map(|p| p.rgb[0])
                .fold(0f32, f32::max)
        };
        let dielectrico = maximo(&escena(vec![esfera(0., 0.15)]));
        let metal = maximo(&escena(vec![esfera(1., 0.15)]));
        let rugoso = maximo(&escena(vec![esfera(0., 0.95)]));
        println!("PBR max R: dieléctrico {dielectrico:.3} metal {metal:.3} rugoso {rugoso:.3}");
        assert!(metal > dielectrico, "metal sin especular tintado mayor");
        assert!(rugoso < dielectrico, "roughness no dispersa el brillo");
        // Puntual: atenuación inversa al cuadrado medida.
        let mut cerca = escena(vec![esfera(0., 0.6)]);
        cerca.luces = vec![Luz {
            id: "p".into(),
            tipo: LuzTipo::Puntual {
                pos: [0., 0., 3.],
                color: [1.; 3],
                intensidad: 9.,
                alcance: 0.,
            },
            claves_intensidad: vec![],
            claves: vec![],
        }];
        let mut lejos = cerca.clone();
        if let LuzTipo::Puntual { pos, .. } = &mut lejos.luces[0].tipo {
            *pos = [0., 0., 6.];
        }
        let (a, _, _) = cerca.render(0, 90, 90, &|| false).unwrap();
        let (b, _, _) = lejos.render(0, 90, 90, &|| false).unwrap();
        assert!(centro(&a, 90, 90).rgb[0] > centro(&b, 90, 90).rgb[0] * 1.5);
        // Spot apuntando fuera: escena negra salvo emisivo (ninguno).
        let mut spot = escena(vec![esfera(0., 0.6)]);
        spot.luces = vec![Luz {
            id: "s".into(),
            tipo: LuzTipo::Spot {
                pos: [0., 3., 3.],
                dir: [0., 1., 0.],
                color: [1.; 3],
                intensidad: 50.,
                alcance: 0.,
                angulo_deg: 20.,
                penumbra: 0.5,
            },
            claves_intensidad: vec![],
            claves: vec![],
        }];
        assert!(maximo(&spot) < 0.01, "spot fuera de cono iluminó");
    }

    #[test]
    fn transparencia_orden_y_recorte_cerca() {
        let plano = |id: &str, z: f64, rgb: [f32; 3]| {
            let mut o = objeto(
                id,
                Geometria::Plano {
                    tamano: [4., 4.],
                    subdiv: 1,
                },
                [0., 0., z],
            );
            o.transform.rot_deg = [90., 0., 0.];
            o.material.base = rgb;
            o.material.opacidad = 0.5;
            o.material.doble_cara = true;
            o
        };
        // Rojo delante de azul, ambos 50%: centro = mezcla ordenada.
        let mut e = escena(vec![
            plano("azul", -1., [0., 0., 1.]),
            plano("rojo", 1., [1., 0., 0.]),
        ]);
        e.luces = vec![Luz {
            id: "amb".into(),
            tipo: LuzTipo::Ambiente {
                color: [1.; 3],
                intensidad: 1.,
            },
            claves_intensidad: vec![],
            claves: vec![],
        }];
        let (a, _, _) = e.render(0, 64, 64, &|| false).unwrap();
        let c = centro(&a, 64, 64);
        assert!((c.a - 0.75).abs() < 0.01, "alfa compuesta {c:?}");
        assert!(c.rgb[0] > c.rgb[2], "orden transparente invertido: {c:?}");
        // Cubo cruzando el plano cercano: recorta, no se abstiene.
        let mut cerca = escena(vec![objeto(
            "cubo",
            Geometria::Cubo {
                tamano: [2.; 3],
                subdiv: 1,
            },
            [0., 0., 4.5],
        )]);
        cerca.objetos[0].transform.rot_deg = [10., 25., 0.];
        cerca.camara.pos = [0., 0., 6.];
        cerca.camara.near = 0.5;
        let (a, _, r) = cerca.render(0, 64, 64, &|| false).unwrap();
        assert!(a.iter().any(|p| p.a > 0.), "recorte near dejó frame vacío");
        println!(
            "near: dibujados {} recortados {}",
            r.triangulos_dibujados, r.triangulos_recortados
        );
    }

    #[test]
    fn paridad_teselas_y_ssaa() {
        let mut e = escena(vec![
            objeto(
                "esfera",
                Geometria::Esfera {
                    radio: 1.,
                    segmentos: 32,
                    anillos: 24,
                },
                [-0.8, 0., 0.],
            ),
            objeto(
                "toro",
                Geometria::Toro {
                    mayor: 0.7,
                    menor: 0.25,
                    segmentos: 32,
                    anillos: 16,
                },
                [1., 0., 0.],
            ),
        ]);
        e.objetos[1].transform.rot_deg = [30., 20., 0.];
        e.luces = vec![sol([-0.5, -1., -0.3], true)];
        let (completo, _, _) = e.render(10, 160, 90, &|| false).unwrap();
        let preparada = e.preparar(10, 160, 90).unwrap();
        let mut teselas = vec![Pixel::default(); 160 * 90];
        for ty in (0..90).step_by(32) {
            for tx in (0..160).step_by(32) {
                let (w, h) = (32.min(160 - tx), 32.min(90 - ty));
                let (region, _) = preparada
                    .render_region(Region { x: tx, y: ty, w, h }, &|| false)
                    .unwrap();
                for y in 0..h {
                    teselas[(ty + y) * 160 + tx..(ty + y) * 160 + tx + w]
                        .copy_from_slice(&region[y * w..(y + 1) * w]);
                }
            }
        }
        assert_eq!(completo, teselas, "teselas != frame completo");
        // SSAA 2: aparecen alfas intermedias de borde (antialias real).
        e.muestras = 2;
        let (suave, _, _) = e.render(10, 160, 90, &|| false).unwrap();
        let intermedias = suave.iter().filter(|p| p.a > 0.05 && p.a < 0.95).count();
        println!("SSAA2: {intermedias} píxeles de borde intermedios");
        assert!(intermedias > 20);
    }

    #[test]
    fn bandas_paralelas_bit_identicas_y_stats_exactas() {
        // Escena con sombra, transparente y SSAA2 a 640×360 (sobre el
        // umbral de paralelismo): 1/2/3/4/7 hilos deben dar píxeles
        // bit-idénticos y las mismas estadísticas exactas.
        let mut e = escena(vec![
            objeto(
                "esfera",
                Geometria::Esfera {
                    radio: 1.1,
                    segmentos: 48,
                    anillos: 32,
                },
                [-0.7, 0.1, 0.],
            ),
            objeto(
                "suelo",
                Geometria::Plano {
                    tamano: [10., 10.],
                    subdiv: 4,
                },
                [0., -1.1, 0.],
            ),
            objeto(
                "velo",
                Geometria::Plano {
                    tamano: [2.5, 2.5],
                    subdiv: 1,
                },
                [0.4, 0., 1.2],
            ),
        ]);
        e.objetos[2].material.opacidad = 0.4;
        e.objetos[2].material.doble_cara = true;
        e.luces = vec![sol([-0.5, -1., -0.3], true)];
        e.muestras = 2;
        let preparada = e.preparar(10, 640, 360).unwrap();
        let region = Region {
            x: 0,
            y: 0,
            w: 640,
            h: 360,
        };
        let (base, stats_base) = preparada.render_region_hilos(region, 1, &|| false).unwrap();
        println!("sombreados {}", stats_base.pixeles_sombreados);
        assert!(stats_base.pixeles_sombreados > 50_000);
        for hilos in [2usize, 3, 4, 7, 16] {
            let (pixeles, stats) = preparada
                .render_region_hilos(region, hilos, &|| false)
                .unwrap();
            assert_eq!(pixeles, base, "{hilos} hilos: píxeles difieren");
            assert_eq!(stats, stats_base, "{hilos} hilos: estadísticas difieren");
        }
        // Región parcial grande también (bandas con y != 0) y
        // cancelación previa en ruta paralela.
        let parcial = Region {
            x: 37,
            y: 53,
            w: 512,
            h: 256,
        };
        let (a, _) = preparada
            .render_region_hilos(parcial, 1, &|| false)
            .unwrap();
        let (b, _) = preparada
            .render_region_hilos(parcial, 4, &|| false)
            .unwrap();
        assert_eq!(a, b);
        assert!(preparada.render_region_hilos(region, 4, &|| true).is_err());
    }

    #[test]
    fn modos_hold_lineal_y_luces_animadas() {
        // Hold: mantiene y salta en la clave; lineal: velocidad
        // constante aunque el bezier diga otra cosa.
        let mut o = objeto(
            "a",
            Geometria::Cubo {
                tamano: [1.; 3],
                subdiv: 1,
            },
            [0.; 3],
        );
        let clave = |frame, x, modo| ClaveObjeto {
            frame,
            pos: [x, 0., 0.],
            rot_deg: [0.; 3],
            scale: [1.; 3],
            bezier: [0.42, 0., 0.58, 1.],
            modo,
        };
        o.claves = vec![
            clave(0, 0., Interpolacion::Bezier),
            clave(30, 3., Interpolacion::Hold),
            clave(60, 6., Interpolacion::Lineal),
        ];
        assert_eq!(o.transform_en(15).pos[0], 0., "hold mantiene");
        assert_eq!(o.transform_en(29).pos[0], 0.);
        assert_eq!(o.transform_en(30).pos[0], 3., "hold salta en la clave");
        assert_eq!(o.transform_en(45).pos[0], 4.5, "lineal exacto a mitad");
        // Compatibilidad de payload: sin modo/claves parsea y no se
        // serializan los campos nuevos por defecto (journal intacto).
        let viejo: ClaveObjeto =
            serde_json::from_str(r#"{"frame":0,"pos":[0,0,0],"rot_deg":[0,0,0],"scale":[1,1,1]}"#)
                .unwrap();
        assert_eq!(viejo.modo, Interpolacion::Bezier);
        assert!(!serde_json::to_string(&viejo).unwrap().contains("modo"));
        let hold = serde_json::to_string(&o.claves[1]).unwrap();
        assert!(hold.contains(r#""modo":"hold""#), "{hold}");

        // Luces animadas por canal: puntual se mueve y cambia color,
        // spot abre el cono, direccional gira y su sombra se mueve.
        let mut e = escena(vec![
            objeto(
                "esfera",
                Geometria::Esfera {
                    radio: 1.,
                    segmentos: 32,
                    anillos: 24,
                },
                [0., 0., 0.],
            ),
            objeto(
                "suelo",
                Geometria::Plano {
                    tamano: [10., 10.],
                    subdiv: 4,
                },
                [0., -1.1, 0.],
            ),
        ]);
        let clave_luz = |frame, pos, dir, color, angulo_deg| ClaveLuz {
            frame,
            pos,
            dir,
            color,
            angulo_deg,
            bezier: [0., 0., 1., 1.],
            modo: Interpolacion::Lineal,
        };
        let mut sol_animado = sol([-1., -1., -0.3], true);
        sol_animado.claves = vec![
            clave_luz(0, None, Some([-1., -1., -0.3]), Some([1., 0.9, 0.8]), None),
            clave_luz(89, None, Some([1., -1., -0.3]), Some([0.8, 0.9, 1.]), None),
        ];
        let puntual = Luz {
            id: "puntual".into(),
            tipo: LuzTipo::Puntual {
                pos: [-3., 2., 4.],
                color: [1., 0., 0.],
                intensidad: 8.,
                alcance: 0.,
            },
            claves_intensidad: vec![],
            claves: vec![
                clave_luz(0, Some([-3., 2., 4.]), None, Some([1., 0., 0.]), None),
                clave_luz(60, Some([3., 2., 4.]), None, Some([0., 0., 1.]), None),
            ],
        };
        let spot = Luz {
            id: "spot".into(),
            tipo: LuzTipo::Spot {
                pos: [0., 4., 3.],
                dir: [0., -1., -0.5],
                color: [1.; 3],
                intensidad: 20.,
                alcance: 0.,
                angulo_deg: 20.,
                penumbra: 0.5,
            },
            claves_intensidad: vec![],
            claves: vec![
                clave_luz(0, None, None, None, Some(20.)),
                clave_luz(60, None, None, None, Some(50.)),
            ],
        };
        // Evaluación por canal exacta a mitad de pista.
        let LuzTipo::Puntual { pos, color, .. } = puntual.tipo_en(30) else {
            panic!("puntual")
        };
        assert_eq!(pos, [0., 2., 4.]);
        assert_eq!(color, [0.5, 0., 0.5]);
        let LuzTipo::Spot { angulo_deg, .. } = spot.tipo_en(30) else {
            panic!("spot")
        };
        assert_eq!(angulo_deg, 35.);
        e.luces = vec![sol_animado, puntual, spot];
        e.validar().unwrap();
        let (a, _, _) = e.render(0, 160, 90, &|| false).unwrap();
        let (b, _, _) = e.render(89, 160, 90, &|| false).unwrap();
        let mae: f64 = a
            .iter()
            .zip(&b)
            .map(|(p, q)| (p.rgb[0] - q.rgb[0]).abs() as f64)
            .sum::<f64>()
            / a.len() as f64;
        println!("luces animadas MAE frame0/89: {mae:.5}");
        assert!(mae > 0.005, "la luz animada debe mover la imagen");
        // Abstenciones: canal que el tipo no tiene, clave vacía.
        let mut mala = e.clone();
        mala.luces[0].claves[0].pos = Some([0.; 3]);
        assert!(mala.validar().is_err(), "pos en direccional");
        let mut mala = e.clone();
        mala.luces[1].claves[0].pos = None;
        mala.luces[1].claves[0].color = None;
        assert!(mala.validar().is_err(), "clave de luz vacía");
        let mut mala = e.clone();
        mala.luces[1].claves[0].angulo_deg = Some(30.);
        assert!(mala.validar().is_err(), "ángulo en puntual");
    }

    #[test]
    fn obj_importacion_y_abstenciones() {
        let obj = "\
# cubo unidad
v -0.5 -0.5 -0.5
v 0.5 -0.5 -0.5
v 0.5 0.5 -0.5
v -0.5 0.5 -0.5
v -0.5 -0.5 0.5
v 0.5 -0.5 0.5
v 0.5 0.5 0.5
v -0.5 0.5 0.5
usemtl ignorado
f 1 2 3 4
f -4 -3 -2 -1
f 1 5 6 2
f 2 6 7 3
f 3 7 8 4
f 4 8 5 1
";
        let g = importar_obj(obj).unwrap();
        assert_eq!(g.triangulos(), 12);
        let e = escena(vec![objeto("obj", g, [0.; 3])]);
        e.validar().unwrap();
        let (a, _, _) = e.render(0, 64, 64, &|| false).unwrap();
        assert!(centro(&a, 64, 64).a > 0.9);
        for malo in [
            "v 0 0\nf 1 2 3\n",
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 9\n",
            "curva 1 2 3\n",
        ] {
            assert!(
                importar_obj(malo).is_err(),
                "OBJ debió abstenerse: {malo:?}"
            );
        }
    }

    #[test]
    fn validacion_abstenciones_y_culling() {
        // Ciclo de jerarquía.
        let mut a = objeto(
            "a",
            Geometria::Cubo {
                tamano: [1.; 3],
                subdiv: 1,
            },
            [0.; 3],
        );
        let mut b = objeto(
            "b",
            Geometria::Cubo {
                tamano: [1.; 3],
                subdiv: 1,
            },
            [0.; 3],
        );
        a.padre = Some("b".into());
        b.padre = Some("a".into());
        assert!(escena(vec![a, b]).validar().is_err());
        // Padre inexistente, material fuera, presupuesto de triángulos.
        let mut huerfano = objeto(
            "h",
            Geometria::Cubo {
                tamano: [1.; 3],
                subdiv: 1,
            },
            [0.; 3],
        );
        huerfano.padre = Some("nadie".into());
        assert!(escena(vec![huerfano]).validar().is_err());
        let mut mal = objeto(
            "m",
            Geometria::Esfera {
                radio: 1.,
                segmentos: 512,
                anillos: 256,
            },
            [0.; 3],
        );
        let otra = objeto(
            "m2",
            Geometria::Cubo {
                tamano: [1.; 3],
                subdiv: 1,
            },
            [3., 0., 0.],
        );
        assert!(
            escena(vec![mal.clone(), otra]).validar().is_err(),
            "presupuesto triángulos"
        );
        mal.geometria = Some(Geometria::Cubo {
            tamano: [1.; 3],
            subdiv: 1,
        });
        mal.material.metalness = 2.;
        assert!(escena(vec![mal]).validar().is_err());
        // Detrás de cámara: culling de frustum medido, frame vacío.
        let e = escena(vec![objeto(
            "detras",
            Geometria::Esfera {
                radio: 1.,
                segmentos: 16,
                anillos: 8,
            },
            [0., 0., 20.],
        )]);
        let (a, stats, _) = e.render(0, 64, 64, &|| false).unwrap();
        assert_eq!(stats.triangulos_descartados_frustum, 16 * 8 * 2);
        assert!(a.iter().all(|p| p.a == 0.));
        // Fuera del intervalo: inactiva, sin error.
        let p = e.preparar(500, 64, 64).unwrap();
        assert!(!p.activa());
    }

    #[test]
    fn ortografica_checker_fondo() {
        let mut o = objeto(
            "plano",
            Geometria::Plano {
                tamano: [2., 2.],
                subdiv: 1,
            },
            [0.; 3],
        );
        o.transform.rot_deg = [90., 0., 0.];
        o.material.doble_cara = true;
        o.material.base = [1., 0., 0.];
        o.material.checker = Some(Checker {
            color2: [0., 0., 1.],
            escala: 4.,
        });
        let mut e = escena(vec![o]);
        e.camara.ortografica = true;
        e.camara.orto_alto = 4.;
        e.fondo = Some([0.1, 0.1, 0.1, 1.]);
        e.luces = vec![Luz {
            id: "amb".into(),
            tipo: LuzTipo::Ambiente {
                color: [1.; 3],
                intensidad: 1.,
            },
            claves_intensidad: vec![],
            claves: vec![],
        }];
        let (a, _, _) = e.render(0, 80, 80, &|| false).unwrap();
        assert!(a.iter().all(|p| p.a == 1.), "fondo opaco");
        let rojos = a.iter().filter(|p| p.rgb[0] > 0.8).count();
        let azules = a.iter().filter(|p| p.rgb[2] > 0.8).count();
        println!("checker orto: rojos {rojos} azules {azules}");
        assert!(rojos > 200 && azules > 200);
        // Serialización ida y vuelta exacta (journal).
        let texto = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<Escena>(&texto).unwrap(), e);
    }

    fn textura_2x2() -> TexturaImagen {
        // Fila de arriba: rojo, verde. Abajo: azul, blanco.
        TexturaImagen::desde_rgba(
            "prueba",
            2,
            2,
            &[
                255, 0, 0, 255, 0, 255, 0, 255, //
                0, 0, 255, 255, 255, 255, 255, 128,
            ],
        )
        .unwrap()
    }

    #[test]
    fn textura_muestreo_bilineal_envoltura_y_transformacion() {
        let t = textura_2x2().decodificar().unwrap();
        // Centros de texel exactos (v=1 arriba).
        assert_eq!(t.muestrear([0.25, 0.75]), [1., 0., 0., 1.]);
        assert_eq!(t.muestrear([0.75, 0.75]), [0., 1., 0., 1.]);
        assert_eq!(t.muestrear([0.25, 0.25]), [0., 0., 1., 1.]);
        // Centro: media bilineal en lineal de los 4 texeles.
        let c = t.muestrear([0.5, 0.5]);
        assert!((c[0] - 0.5).abs() < 1e-6 && (c[1] - 0.5).abs() < 1e-6);
        assert!((c[2] - 0.5).abs() < 1e-6);
        assert!((c[3] - (1. + 1. + 1. + 128. / 255.) / 4.).abs() < 1e-6);
        // Repetir: u=1.25 ≡ 0.25. Borde: u=2 pega al texel derecho.
        assert_eq!(t.muestrear([1.25, 0.75]), [1., 0., 0., 1.]);
        let mut borde = textura_2x2();
        borde.envoltura_s = EnvolturaTextura::Borde;
        assert_eq!(
            borde.decodificar().unwrap().muestrear([2., 0.75]),
            [0., 1., 0., 1.]
        );
        // Espejo: u=1.25 refleja a la columna derecha (verde), no al rojo.
        let mut espejo = textura_2x2();
        espejo.envoltura_s = EnvolturaTextura::Espejo;
        assert_eq!(
            espejo.decodificar().unwrap().muestrear([1.25, 0.75]),
            [0., 1., 0., 1.]
        );
        // Transformación UV: escala 0.5 + desplazamiento lleva el
        // centro del plano al texel rojo (0.25, 0.75).
        let mut tr = textura_2x2();
        tr.escala_uv = [0.5, 0.5];
        tr.desplazamiento_uv = [0., 0.5];
        assert_eq!(
            tr.decodificar().unwrap().muestrear([0.5, 0.5]),
            [1., 0., 0., 1.]
        );
        // sRGB→lineal por texel: 128 sRGB ≈ 0.2158 lineal, no 0.502.
        let gris = TexturaImagen::desde_rgba("g", 1, 1, &[128, 128, 128, 255])
            .unwrap()
            .decodificar()
            .unwrap()
            .muestrear([0.5, 0.5]);
        assert!((gris[0] - 0.21586).abs() < 1e-4, "{gris:?}");
    }

    #[test]
    fn textura_en_render_alfa_y_region_igual_a_frame() {
        let mut o = objeto(
            "cartel",
            Geometria::Plano {
                tamano: [2., 2.],
                subdiv: 1,
            },
            [0.; 3],
        );
        o.transform.rot_deg = [90., 0., 0.];
        o.material.base = [0.5, 1., 1.];
        let mut mitades =
            TexturaImagen::desde_rgba("mitades", 2, 1, &[255, 0, 0, 255, 0, 0, 255, 0]).unwrap();
        // Cartel: borde, no repetir (repetir sangraría el azul
        // transparente por el canto izquierdo, medido en el test de
        // muestreo).
        mitades.envoltura_s = EnvolturaTextura::Borde;
        mitades.envoltura_t = EnvolturaTextura::Borde;
        o.material.textura = Some(mitades);
        let mut e = escena(vec![o]);
        e.luces = vec![Luz {
            id: "amb".into(),
            tipo: LuzTipo::Ambiente {
                color: [1.; 3],
                intensidad: 1.,
            },
            claves_intensidad: vec![],
            claves: vec![],
        }];
        let (a, _, _) = e.render(0, 80, 80, &|| false).unwrap();
        // Cuarto izquierdo: rojo × base 0.5, opaco. Cuarto derecho:
        // azul con alfa 0 → transparente (no pinta azul fantasma).
        let izq = a[40 * 80 + 32];
        let der = a[40 * 80 + 48];
        println!("textura render: izq {izq:?} der {der:?}");
        assert!((izq.rgb[0] - 0.5).abs() < 0.02 && izq.a > 0.99, "{izq:?}");
        assert!(der.a < 0.02, "{der:?}");
        // Preview por región = recorte del frame completo, bit a bit.
        let p = e.preparar(0, 80, 80).unwrap();
        let (region, _) = p
            .render_region(
                Region {
                    x: 16,
                    y: 20,
                    w: 32,
                    h: 24,
                },
                &|| false,
            )
            .unwrap();
        for y in 0..24 {
            for x in 0..32 {
                assert_eq!(region[y * 32 + x], a[(20 + y) * 80 + 16 + x]);
            }
        }
        // Ida y vuelta del journal con textura: exacta.
        let texto = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<Escena>(&texto).unwrap(), e);
    }

    #[test]
    fn relieve_plano_identidad_e_inclinacion_hacia_la_luz() {
        // Cartel de frente (normal +Z, tangente +X, bitangente +Y)
        // con sol desde la izquierda: inclinar el relieve hacia
        // −X acerca la normal a la luz y aclara; hacia +X oscurece.
        let cartel = |mapa: Option<[u8; 4]>, fuerza: f32| {
            let mut o = objeto(
                "cartel",
                Geometria::Plano {
                    tamano: [2., 2.],
                    subdiv: 1,
                },
                [0.; 3],
            );
            o.transform.rot_deg = [90., 0., 0.];
            o.material.base = [1.; 3];
            o.material.roughness = 1.;
            if let Some(texel) = mapa {
                o.material.textura_normal =
                    Some(TexturaImagen::desde_rgba("relieve", 1, 1, &texel).unwrap());
                o.material.fuerza_normal = fuerza;
            }
            let mut e = escena(vec![o]);
            e.luces = vec![sol([1., 0., -0.2], false)];
            e
        };
        let centro_de = |e: &Escena| {
            let (a, _, _) = e.render(0, 64, 64, &|| false).unwrap();
            centro(&a, 64, 64).rgb[0]
        };
        let sin = centro_de(&cartel(None, 1.));
        let plano = centro_de(&cartel(Some([128, 128, 255, 255]), 1.));
        let hacia = centro_de(&cartel(Some([0, 128, 255, 255]), 1.));
        let contra = centro_de(&cartel(Some([255, 128, 255, 255]), 1.));
        let fuerza0 = centro_de(&cartel(Some([0, 128, 255, 255]), 0.));
        println!(
            "relieve: sin {sin:.4} plano {plano:.4} hacia-luz {hacia:.4} contra {contra:.4} fuerza0 {fuerza0:.4}"
        );
        assert!((plano - sin).abs() < 0.01, "mapa plano ≈ identidad");
        assert!(hacia > sin + 0.1, "inclinar a la luz aclara");
        assert!(contra < sin - 0.05, "inclinar contra la luz oscurece");
        assert!((fuerza0 - sin).abs() < 1e-6, "fuerza 0 = sin relieve");
        // Preview por región = frame completo, bit a bit, con relieve.
        let e = cartel(Some([0, 255, 128, 255]), 1.5);
        let (a, _, _) = e.render(0, 64, 64, &|| false).unwrap();
        let p = e.preparar(0, 64, 64).unwrap();
        let (region, _) = p
            .render_region(
                Region {
                    x: 8,
                    y: 12,
                    w: 32,
                    h: 24,
                },
                &|| false,
            )
            .unwrap();
        for y in 0..24 {
            for x in 0..32 {
                assert_eq!(region[y * 32 + x], a[(12 + y) * 64 + 8 + x]);
            }
        }
        // Payload histórico sin relieve: ni una clave nueva, y el
        // JSON antiguo entra con los defectos.
        let texto = serde_json::to_string(&Material::default()).unwrap();
        assert!(!texto.contains("textura_normal") && !texto.contains("fuerza_normal"), "{texto}");
        let viejo: Material = serde_json::from_str("{}").unwrap();
        assert_eq!(viejo, Material::default());
        // Ida y vuelta del journal con relieve: exacta.
        let texto = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<Escena>(&texto).unwrap(), e);
    }

    #[test]
    fn relieve_validacion_sin_uv_y_fuerza() {
        let mut o = objeto(
            "malla",
            Geometria::Malla {
                posiciones: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                normales: vec![[0., 0., 1.]; 3],
                uv: vec![],
                indices: vec![[0, 1, 2]],
            },
            [0.; 3],
        );
        o.material.textura_normal =
            Some(TexturaImagen::desde_rgba("r", 1, 1, &[128, 128, 255, 255]).unwrap());
        let err = escena(vec![o.clone()]).validar().unwrap_err().to_string();
        assert!(err.contains("mapa de relieve") && err.contains("no trae UV"), "{err}");
        o.material.fuerza_normal = 9.;
        let err = escena(vec![o]).validar().unwrap_err().to_string();
        assert!(err.contains("fuerza de relieve"), "{err}");
        // Muestreo crudo: 128 → ≈0, 255 → 1, sin sRGB (128 sRGB
        // lineal sería 0.216; aquí el vector manda).
        let t = TexturaImagen::desde_rgba("r", 1, 1, &[128, 255, 0, 0])
            .unwrap()
            .decodificar()
            .unwrap();
        let v = t.muestrear_vector([0.5, 0.5]);
        assert!(v[0].abs() < 0.01 && v[1] == 1. && v[2] == -1., "{v:?}");
    }

    #[test]
    fn textura_validacion_presupuesto_sin_uv_y_base64() {
        // Malla sin UV + textura: abstención nombrada.
        let mut o = objeto(
            "malla",
            Geometria::Malla {
                posiciones: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                normales: vec![[0., 0., 1.]; 3],
                uv: vec![],
                indices: vec![[0, 1, 2]],
            },
            [0.; 3],
        );
        o.material.textura = Some(textura_2x2());
        let e = escena(vec![o]);
        let err = e.validar().unwrap_err().to_string();
        assert!(err.contains("no trae UV"), "{err}");
        // Presupuesto por textura y base64 corrupto/no canónico.
        let mut grande = textura_2x2();
        grande.ancho = 4096;
        grande.alto = 1025;
        assert!(grande.validar().is_err());
        let mut corrupta = textura_2x2();
        corrupta.rgba_srgb_b64 = "!!!!".into();
        assert!(corrupta.validar().is_err());
        assert!(TexturaImagen::desde_rgba("x", 2, 2, &[0; 3]).is_err());
    }

    #[test]
    fn seleccion_viewport_proyeccion_y_delta_local() {
        let cerca = objeto(
            "cerca",
            Geometria::Cubo {
                tamano: [2.; 3],
                subdiv: 1,
            },
            [0., 0., 0.],
        );
        let lejos = objeto(
            "lejos",
            Geometria::Cubo {
                tamano: [6.; 3],
                subdiv: 1,
            },
            [0., 0., -6.],
        );
        let mut oculto = objeto(
            "oculto",
            Geometria::Cubo {
                tamano: [4.; 3],
                subdiv: 1,
            },
            [0., 0., 2.],
        );
        oculto.visible = false;
        let e = escena(vec![lejos, cerca, oculto]);
        // Centro: gana el cubo cercano (cara z=1, cámara z=6 → ≈5),
        // no el oculto que está delante ni el grande de detrás.
        let sel = e.seleccionar(0, 100, 100, 50, 50).unwrap().unwrap();
        println!("selección: {sel:?}");
        assert_eq!(sel.objeto, "cerca");
        assert!((sel.distancia - 5.).abs() < 0.05, "{sel:?}");
        assert!((sel.uv[0] - 0.5).abs() < 0.05 && (sel.uv[1] - 0.5).abs() < 0.05);
        // Esquina: sin impacto declarado.
        assert!(e.seleccionar(0, 100, 100, 2, 2).unwrap().is_none());
        // Proyección del origen ≈ centro; tras la cámara → None.
        let px = e.proyectar_punto(0, 100, 100, [0.; 3]).unwrap().unwrap();
        assert!((px[0] - 50.).abs() < 1e-9 && (px[1] - 50.).abs() < 1e-9);
        assert!(
            e.proyectar_punto(0, 100, 100, [0., 0., 20.])
                .unwrap()
                .is_none()
        );
        // Ortográfica: mismo objeto, distancia desde el plano cámara.
        let mut orto = e.clone();
        orto.camara.ortografica = true;
        orto.camara.orto_alto = 8.;
        let sel = orto.seleccionar(0, 100, 100, 50, 50).unwrap().unwrap();
        assert_eq!(sel.objeto, "cerca");
        assert!((sel.distancia - 5.).abs() < 0.05);
        // Delta mundo→local con padre rotado 90° en Y: +X mundo es
        // +Z local del hijo.
        let mut padre = objeto(
            "padre",
            Geometria::Plano {
                tamano: [1., 1.],
                subdiv: 1,
            },
            [0.; 3],
        );
        padre.geometria = None;
        padre.transform.rot_deg = [0., 90., 0.];
        let mut hijo = objeto(
            "hijo",
            Geometria::Cubo {
                tamano: [1.; 3],
                subdiv: 1,
            },
            [1., 0., 0.],
        );
        hijo.padre = Some("padre".into());
        let e2 = escena(vec![padre, hijo]);
        let d = e2.delta_mundo_a_local("hijo", 0, [1., 0., 0.]).unwrap();
        assert!((d[2] - 1.).abs() < 1e-9 && d[0].abs() < 1e-9, "{d:?}");
        // Posición de mundo del hijo: padre Ry90 lleva (1,0,0)→(0,0,-1).
        let pos = e2.posicion_mundo("hijo", 0).unwrap();
        assert!((pos[2] + 1.).abs() < 1e-9 && pos[0].abs() < 1e-9, "{pos:?}");
    }
}
