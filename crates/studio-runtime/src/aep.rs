//! Lector nativo Rust de proyectos `.aep` y presets `.ffx` de
//! After Effects (contenedor RIFX big-endian), sin IA y sin código
//! de terceros en el producto.
//!
//! Especificación viva: py-aep (Fortiche Production, MIT), su
//! documentación de formato `docs/file_format.md` y el corpus de
//! muestras que describe; reimplementado aquí desde las tablas de
//! chunks, sin copiar código Python. Atribución en THIRD_PARTY.md.
//! El `.ffx` (form `FaFX`) reutiliza el mismo vocabulario de
//! propiedades: rutas `LIST:tdsp` y cargas `LIST:sspc`/`LIST:tdbs`
//! dentro de `LIST:besc`, verificadas contra presets reales.
//!
//! Contrato de superficie (backend oculto): importar produce
//! primero un inventario conserva/transforma/abstiene firmado; la
//! persona aprueba ese digest exacto o no se toca el journal. Las
//! expresiones y los efectos de terceros se abstienen nombrados;
//! nada se pierde en silencio: lo no compuesto queda nombrado en
//! el inventario y conservado en el modelo tipado.

use super::{Result, commands, err, interop::Inventario, panel};
use douno_motion_graphics as motion;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_CHUNKS: usize = 2_000_000;
const MAX_PROFUNDIDAD: usize = 64;
const MAX_ITEMS: usize = 4096;
const MAX_CAPAS: usize = 1024;
const MAX_PROPIEDADES: usize = 200_000;
const MAX_CLAVES: usize = 100_000;
/// El panel vive a 30 fps: toda composición importada se re-muestrea
/// a esa rejilla (transformación declarada en el inventario).
pub const FPS_PANEL: f64 = 30.0;

// ------------------------------------------------------------ chunks
#[derive(Clone, Copy)]
struct Chunk<'a> {
    tag: [u8; 4],
    body: &'a [u8],
}

impl Chunk<'_> {
    fn nombre(&self) -> String {
        String::from_utf8_lossy(&self.tag).into_owned()
    }
    fn es(&self, tag: &str) -> bool {
        &self.tag == tag.as_bytes()
    }
    /// Tipo de lista si es `LIST` (los 4 primeros bytes del cuerpo).
    fn tipo_lista(&self) -> Option<String> {
        if self.es("LIST") && self.body.len() >= 4 {
            Some(String::from_utf8_lossy(&self.body[..4]).into_owned())
        } else {
            None
        }
    }
    fn es_lista(&self, tipo: &str) -> bool {
        self.tipo_lista().as_deref() == Some(tipo)
    }
    fn hijos(&self, contador: &mut usize) -> Result<Vec<Chunk<'_>>> {
        if self.es_lista("btdk") {
            return Ok(Vec::new()); // cuerpo COS crudo, no chunks
        }
        let inicio = if self.es("LIST") { 4 } else { 0 };
        parsear_chunks(&self.body[inicio.min(self.body.len())..], contador)
    }
}

fn parsear_chunks<'a>(datos: &'a [u8], contador: &mut usize) -> Result<Vec<Chunk<'a>>> {
    let mut salida = Vec::new();
    let mut i = 0usize;
    while i + 8 <= datos.len() {
        let tag: [u8; 4] = datos[i..i + 4].try_into().unwrap();
        let size = u32::from_be_bytes(datos[i + 4..i + 8].try_into().unwrap()) as usize;
        let inicio = i + 8;
        let fin = inicio
            .checked_add(size)
            .filter(|f| *f <= datos.len())
            .ok_or_else(|| {
                err(format!(
                    "RIFX: chunk {} declara {size} bytes fuera del contenedor",
                    String::from_utf8_lossy(&tag)
                ))
            })?;
        *contador += 1;
        if *contador > MAX_CHUNKS {
            return Err(err("RIFX: presupuesto de chunks excedido"));
        }
        salida.push(Chunk {
            tag,
            body: &datos[inicio..fin],
        });
        i = fin + (size & 1);
    }
    if i < datos.len() && datos[i..].iter().any(|b| *b != 0) {
        return Err(err("RIFX: bytes sueltos al final de una lista de chunks"));
    }
    Ok(salida)
}

struct Raiz<'a> {
    forma: String,
    hijos: Vec<Chunk<'a>>,
    xmp: bool,
}

fn raiz_rifx(datos: &[u8]) -> Result<Raiz<'_>> {
    if datos.len() > MAX_BYTES {
        return Err(err("RIFX: presupuesto 64 MiB por archivo"));
    }
    if datos.len() < 12 || &datos[0..4] != b"RIFX" {
        return Err(err(
            "No es un archivo RIFX de After Effects (.aep/.ffx): falta la firma RIFX",
        ));
    }
    let size = u32::from_be_bytes(datos[4..8].try_into().unwrap()) as usize;
    let fin = 8usize
        .checked_add(size)
        .filter(|f| *f <= datos.len())
        .ok_or_else(|| err("RIFX: el tamaño declarado excede el archivo"))?;
    let forma = String::from_utf8_lossy(&datos[8..12]).into_owned();
    let mut contador = 0usize;
    let hijos = parsear_chunks(&datos[12..fin], &mut contador)?;
    let cola = &datos[fin..];
    let xmp = cola.windows(7).any(|w| w == b"xpacket");
    Ok(Raiz { forma, hijos, xmp })
}

// ------------------------------------------------------- primitivas BE
fn u16be(b: &[u8], o: usize) -> u16 {
    b.get(o..o + 2)
        .map(|s| u16::from_be_bytes(s.try_into().unwrap()))
        .unwrap_or(0)
}
fn i16be(b: &[u8], o: usize) -> i16 {
    u16be(b, o) as i16
}
fn u32be(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4)
        .map(|s| u32::from_be_bytes(s.try_into().unwrap()))
        .unwrap_or(0)
}
fn i32be(b: &[u8], o: usize) -> i32 {
    u32be(b, o) as i32
}
fn u32le(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4)
        .map(|s| u32::from_le_bytes(s.try_into().unwrap()))
        .unwrap_or(0)
}
fn f32be(b: &[u8], o: usize) -> f64 {
    b.get(o..o + 4)
        .map(|s| f32::from_be_bytes(s.try_into().unwrap()) as f64)
        .unwrap_or(0.0)
}
fn f64be(b: &[u8], o: usize) -> f64 {
    b.get(o..o + 8)
        .map(|s| f64::from_be_bytes(s.try_into().unwrap()))
        .unwrap_or(0.0)
}
fn f64le(b: &[u8], o: usize) -> f64 {
    b.get(o..o + 8)
        .map(|s| f64::from_le_bytes(s.try_into().unwrap()))
        .unwrap_or(0.0)
}
fn fijo1616(b: &[u8], o: usize) -> f64 {
    i32be(b, o) as f64 / 65536.0
}
fn racional(num: i64, den: u32) -> f64 {
    if den == 0 {
        0.0
    } else {
        num as f64 / den as f64
    }
}
fn texto_nul(b: &[u8]) -> String {
    let fin = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..fin]).into_owned()
}
/// Cadena de un wrapper (`tdsn`/`fnam`/`pdnm`): en `.aep` envuelve
/// un chunk `Utf8`; en `.ffx` el cuerpo es texto NUL-terminado.
fn cadena_wrapper(c: &Chunk) -> String {
    let mut contador = 0usize;
    if let Ok(hijos) = parsear_chunks(c.body, &mut contador)
        && hijos.len() == 1
        && hijos[0].es("Utf8")
    {
        return String::from_utf8_lossy(hijos[0].body).into_owned();
    }
    texto_nul(c.body)
}
fn nombre_visible(nombre: &str, match_name: &str) -> String {
    if nombre.is_empty() || nombre == "-_0_/-" {
        match_name.to_string()
    } else {
        nombre.to_string()
    }
}

// ------------------------------------------------------------- modelo
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ProyectoAe {
    /// Versión de archivo `head` (major, minor); 97.x = AE 2026.
    pub version_archivo: [u16; 2],
    pub items: Vec<ItemAe>,
    /// Match names de efectos usados (`LIST:Pefl`).
    pub efectos_usados: Vec<String>,
    pub paquete_xmp: bool,
    /// Tags de raíz no interpretados, nombrados (nunca en silencio).
    pub chunks_raiz_sin_interpretar: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "tipo", rename_all = "snake_case", deny_unknown_fields)]
pub enum ItemAe {
    Carpeta {
        id: u32,
        nombre: String,
        hijos: Vec<ItemAe>,
    },
    Composicion(ComposicionAe),
    Footage(FootageAe),
}

impl ItemAe {
    pub fn id(&self) -> u32 {
        match self {
            ItemAe::Carpeta { id, .. } => *id,
            ItemAe::Composicion(c) => c.id,
            ItemAe::Footage(f) => f.id,
        }
    }
    pub fn nombre(&self) -> &str {
        match self {
            ItemAe::Carpeta { nombre, .. } => nombre,
            ItemAe::Composicion(c) => &c.nombre,
            ItemAe::Footage(f) => &f.nombre,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ComposicionAe {
    pub id: u32,
    pub nombre: String,
    pub ancho: u32,
    pub alto: u32,
    pub fps: f64,
    pub duracion_s: f64,
    pub fondo_rgb: [u8; 3],
    pub renderer: String,
    pub capas: Vec<CapaAe>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FootageAe {
    pub id: u32,
    pub nombre: String,
    /// Ruta absoluta guardada (`LIST:Als2`), si es archivo.
    pub ruta: Option<String>,
    pub ancho: u32,
    pub alto: u32,
    pub duracion_s: f64,
    pub fps: f64,
    /// Código fourcc del importador (`Soli`, `png!`, ...).
    pub codigo_formato: String,
    pub es_solido: bool,
    pub color_solido_rgb: Option<[f64; 3]>,
    pub falta: bool,
    pub usa_proxy: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CapaAe {
    pub id: u32,
    pub nombre: String,
    /// av | luz | camara | texto | forma | modelo3d | malla
    pub tipo: String,
    pub fuente_id: Option<u32>,
    pub inicio_s: f64,
    /// Entrada/salida en tiempo de capa (sin estirar).
    pub entrada_s: f64,
    pub salida_s: f64,
    pub estiramiento_pct: f64,
    pub habilitada: bool,
    pub es_3d: bool,
    pub ajuste: bool,
    pub nulo: bool,
    pub guia: bool,
    pub blend: String,
    pub blend_codigo: u8,
    pub padre_id: Option<u32>,
    /// 0 ninguno, 1 alfa, 2 alfa invertido, 3 luma, 4 luma invertido.
    pub matte_tipo: u8,
    pub matte_id: Option<u32>,
    pub propiedades: PropiedadAe,
    pub efectos: Vec<EfectoAe>,
    pub mascaras: Vec<MascaraAe>,
    pub texto: Option<TextoAe>,
    pub formas: Vec<FormaAe>,
    pub camara: Option<CamaraAe>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "clase", rename_all = "snake_case", deny_unknown_fields)]
pub enum PropiedadAe {
    Grupo {
        match_name: String,
        nombre: String,
        habilitado: bool,
        hijos: Vec<PropiedadAe>,
    },
    Flujo(FlujoAe),
    Efecto(Box<EfectoAe>),
    Mascara(Box<MascaraAe>),
    Texto {
        match_name: String,
        flujo: Box<FlujoAe>,
        texto: TextoAe,
    },
    Ruta {
        match_name: String,
        flujo: Box<FlujoAe>,
        rutas: Vec<RutaAe>,
    },
    Orientacion {
        match_name: String,
        flujo: Box<FlujoAe>,
        /// Ángulos XYZ por clave (1 si estático).
        valores: Vec<[f64; 3]>,
    },
    Marcadores {
        match_name: String,
        flujo: Box<FlujoAe>,
        marcadores: Vec<MarcadorAe>,
    },
    Gradiente {
        match_name: String,
        flujo: Box<FlujoAe>,
        /// XML de paradas por clave (1 si estático), tal cual.
        valores_xml: Vec<String>,
    },
    /// Cuerpo no interpretado: nombrado con sus tags, nunca perdido
    /// en silencio.
    SinInterpretar {
        match_name: String,
        tags: Vec<String>,
    },
}

impl PropiedadAe {
    pub fn match_name(&self) -> &str {
        match self {
            PropiedadAe::Grupo { match_name, .. }
            | PropiedadAe::Texto { match_name, .. }
            | PropiedadAe::Ruta { match_name, .. }
            | PropiedadAe::Orientacion { match_name, .. }
            | PropiedadAe::Marcadores { match_name, .. }
            | PropiedadAe::Gradiente { match_name, .. }
            | PropiedadAe::SinInterpretar { match_name, .. } => match_name,
            PropiedadAe::Flujo(f) => &f.match_name,
            PropiedadAe::Efecto(e) => &e.match_name,
            PropiedadAe::Mascara(m) => &m.match_name,
        }
    }
    pub fn hijos(&self) -> &[PropiedadAe] {
        match self {
            PropiedadAe::Grupo { hijos, .. } => hijos,
            _ => &[],
        }
    }
    pub fn buscar(&self, match_name: &str) -> Option<&PropiedadAe> {
        if self.match_name() == match_name {
            return Some(self);
        }
        self.hijos().iter().find_map(|h| h.buscar(match_name))
    }
    pub fn flujo(&self) -> Option<&FlujoAe> {
        match self {
            PropiedadAe::Flujo(f) => Some(f),
            PropiedadAe::Texto { flujo, .. }
            | PropiedadAe::Ruta { flujo, .. }
            | PropiedadAe::Orientacion { flujo, .. }
            | PropiedadAe::Marcadores { flujo, .. }
            | PropiedadAe::Gradiente { flujo, .. } => Some(flujo),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FlujoAe {
    pub match_name: String,
    pub nombre: String,
    pub habilitado: bool,
    pub oculto: bool,
    pub dimensiones: u16,
    /// Unidades de tiempo por segundo de la capa (`tdb4` 0x0C).
    pub base_tiempo: u32,
    /// Valor estático en unidades guardadas AE (opacidad/escala en
    /// fracción, color ARGB 0..255); vacío si animado o sin valor.
    pub valor: Vec<f64>,
    pub claves: Vec<ClaveAe>,
    pub expresion: Option<String>,
    pub expresion_habilitada: bool,
    pub minimo: Option<f64>,
    pub maximo: Option<f64>,
    pub capa_ref: Option<i32>,
    pub mascara_ref: Option<i32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ClaveAe {
    /// Tiempo de capa en segundos.
    pub tiempo_s: f64,
    pub valor: Vec<f64>,
    /// lineal | bezier | hold
    pub interp_entrada: String,
    pub interp_salida: String,
    pub velocidad_entrada: Vec<f64>,
    pub influencia_entrada: Vec<f64>,
    pub velocidad_salida: Vec<f64>,
    pub influencia_salida: Vec<f64>,
    pub tangente_entrada: Vec<f64>,
    pub tangente_salida: Vec<f64>,
    pub espacial_continua: bool,
    pub auto_bezier: bool,
    pub roving: bool,
    pub etiqueta: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EfectoAe {
    pub match_name: String,
    pub nombre_display: String,
    pub nombre_instancia: String,
    /// propio (ADBE) | incluido (CC) | tercero
    pub origen: String,
    pub parametros: Vec<PropiedadAe>,
    pub definiciones: Vec<DefinicionParamAe>,
    /// Bytes de estado opaco del plugin (`sdat`), conservados como
    /// tamaño: no se interpretan ni se ejecutan.
    pub datos_secuencia_bytes: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DefinicionParamAe {
    pub match_name: String,
    pub nombre: String,
    pub tipo_control: u32,
    pub defecto: Vec<f64>,
    pub minimo: Option<f64>,
    pub maximo: Option<f64>,
    pub opciones: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MascaraAe {
    pub match_name: String,
    pub nombre: String,
    pub id: u32,
    /// 0 ninguno, 1 sumar, 2 restar, 3 intersecar, 4 aclarar,
    /// 5 oscurecer, 6 diferencia.
    pub modo: u32,
    pub invertida: bool,
    pub propiedades: Vec<PropiedadAe>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RutaAe {
    pub cerrada: bool,
    /// Vértices denormalizados (espacio de la propiedad).
    pub vertices: Vec<[f64; 2]>,
    pub tangentes_entrada: Vec<[f64; 2]>,
    pub tangentes_salida: Vec<[f64; 2]>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TextoAe {
    pub documentos: Vec<DocumentoTextoAe>,
    /// Tiempos de capa de cada documento si hay claves.
    pub claves_s: Vec<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DocumentoTextoAe {
    pub texto: String,
    pub fuente: Option<String>,
    pub tamano: Option<f64>,
    pub tracking: Option<f64>,
    /// ARGB 0..1 del primer run.
    pub color_relleno: Option<[f64; 4]>,
    /// Caja de párrafo [izq, arr, der, abj] si es texto de caja.
    pub caja: Option<[f64; 4]>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MarcadorAe {
    pub tiempo_s: f64,
    pub duracion_s: f64,
    pub comentario: String,
    pub etiqueta: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FormaAe {
    pub nombre: String,
    pub ruta: Option<RutaAe>,
    /// Rectángulo/elipse paramétricos: [ancho, alto] y centro.
    pub tamano: Option<[f64; 2]>,
    pub centro: Option<[f64; 2]>,
    pub es_elipse: bool,
    /// ARGB 0..255 del relleno, si hay.
    pub relleno_argb: Option<[f64; 4]>,
    pub trazo_argb: Option<[f64; 4]>,
    pub trazo_ancho: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CamaraAe {
    pub zoom: Option<f64>,
    pub profundidad_campo: Option<f64>,
    pub distancia_foco: Option<f64>,
    pub apertura: Option<f64>,
    pub nivel_desenfoque: Option<f64>,
    pub angulo_vision: Option<f64>,
}

/// Preset `.ffx`: propiedades guardadas con su ruta completa.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PresetAe {
    pub version_archivo: [u32; 4],
    /// Base de tiempo del preset (`beso`), unidades por segundo.
    pub base_tiempo: u32,
    pub entradas: Vec<EntradaPresetAe>,
    pub paquete_xmp: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EntradaPresetAe {
    /// Ruta de match names, p. ej. [Transform, Opacity] o
    /// [Effect Parade, ADBE Slider Control].
    pub ruta: Vec<String>,
    pub nombre: String,
    pub propiedad: PropiedadAe,
}

// -------------------------------------------------- árbol de propiedades
struct Contadores {
    chunks: usize,
    propiedades: usize,
}

fn interp_nombre(v: u8) -> String {
    match v {
        1 => "lineal",
        2 => "bezier",
        3 => "hold",
        otro => return format!("desconocida-{otro}"),
    }
    .into()
}

/// Parsea un `LIST:tdbs`: banderas, nombre, `tdb4`, valor o claves,
/// expresión y referencias.
fn parsear_flujo(match_name: &str, lista: &Chunk, c: &mut Contadores) -> Result<FlujoAe> {
    let hijos = lista.hijos(&mut c.chunks)?;
    let mut flujo = FlujoAe {
        match_name: match_name.into(),
        nombre: match_name.into(),
        habilitado: true,
        oculto: false,
        dimensiones: 1,
        base_tiempo: 0,
        valor: Vec::new(),
        claves: Vec::new(),
        expresion: None,
        expresion_habilitada: true,
        minimo: None,
        maximo: None,
        capa_ref: None,
        mascara_ref: None,
    };
    let mut dims = 1usize;
    let mut banderas_flujo = 0u16;
    let mut sin_valor = false;
    for h in &hijos {
        match h.nombre().as_str() {
            "tdsb" => {
                let f = u32be(h.body, 0);
                flujo.habilitado = f & 1 != 0;
                flujo.oculto = f & 2 != 0;
            }
            "tdsn" => flujo.nombre = nombre_visible(&cadena_wrapper(h), match_name),
            "tdb4" => {
                if h.body.len() < 124 {
                    return Err(err(format!(
                        "tdb4 de «{match_name}» truncado ({} bytes)",
                        h.body.len()
                    )));
                }
                dims = (u16be(h.body, 2) as usize).clamp(1, 4);
                flujo.dimensiones = dims as u16;
                banderas_flujo = u16be(h.body, 4);
                flujo.base_tiempo = u32be(h.body, 0x0C);
                sin_valor = u16be(h.body, 0x38) & 1 != 0;
                flujo.expresion_habilitada = h.body.get(0x77).is_none_or(|b| b & 1 == 0);
            }
            "cdat" => {
                if sin_valor {
                    // Orientación: 3 ángulos f64 LE; el resto, 4 bytes.
                    if h.body.len() == 24 {
                        flujo.valor = (0..3).map(|i| f64le(h.body, i * 8)).collect();
                    }
                } else {
                    flujo.valor = (0..dims).map(|i| f64be(h.body, i * 8)).collect();
                }
            }
            "LIST" if h.es_lista("list") => {
                flujo.claves =
                    parsear_claves(h, dims, banderas_flujo, sin_valor, flujo.base_tiempo, c)?;
            }
            "Utf8" => {
                flujo.expresion = Some(String::from_utf8_lossy(h.body).into_owned());
            }
            "expr" => {
                flujo.expresion = Some(texto_nul(h.body));
            }
            "tdum" => flujo.minimo = Some(f64be(h.body, 0)),
            "tduM" => flujo.maximo = Some(f64be(h.body, 0)),
            "tdpi" => flujo.capa_ref = Some(i32be(h.body, 0)),
            "tdli" => flujo.mascara_ref = Some(i32be(h.body, 0)),
            _ => {}
        }
    }
    Ok(flujo)
}

fn parsear_claves(
    lista: &Chunk,
    dims: usize,
    banderas: u16,
    sin_valor: bool,
    base_tiempo: u32,
    c: &mut Contadores,
) -> Result<Vec<ClaveAe>> {
    let hijos = lista.hijos(&mut c.chunks)?;
    let cab = hijos
        .iter()
        .find(|h| h.es("lhd3"))
        .ok_or_else(|| err("LIST:list de claves sin lhd3"))?;
    let cuenta = u32be(cab.body, 8) as usize;
    let tamano = u32be(cab.body, 0x10) as usize;
    if cuenta > MAX_CLAVES || tamano == 0 {
        return Err(err(format!(
            "Lista de claves fuera de cotas: {cuenta} claves de {tamano} bytes"
        )));
    }
    let datos = hijos.iter().find(|h| h.es("ldat"));
    let mut claves = Vec::with_capacity(cuenta);
    let Some(datos) = datos else {
        if cuenta == 0 {
            return Ok(claves);
        }
        return Err(err("Lista de claves sin ldat"));
    };
    if datos.body.len() < cuenta.saturating_mul(tamano) {
        return Err(err("ldat más corto que cuenta × tamaño de clave"));
    }
    let unica_ease = banderas & 2 != 0;
    for i in 0..cuenta {
        let item = &datos.body[i * tamano..(i + 1) * tamano];
        let tiempo_crudo = i32be(item, 0);
        let tiempo_s = if tiempo_crudo == i32::MIN || base_tiempo == 0 {
            0.0
        } else {
            tiempo_crudo as f64 / base_tiempo as f64
        };
        let banderas_clave = u16be(item, 6);
        let mut clave = ClaveAe {
            tiempo_s,
            valor: Vec::new(),
            interp_entrada: interp_nombre(item.get(4).copied().unwrap_or(0)),
            interp_salida: interp_nombre(item.get(5).copied().unwrap_or(0)),
            velocidad_entrada: Vec::new(),
            influencia_entrada: Vec::new(),
            velocidad_salida: Vec::new(),
            influencia_salida: Vec::new(),
            tangente_entrada: Vec::new(),
            tangente_salida: Vec::new(),
            espacial_continua: false,
            auto_bezier: banderas_clave & 0x10 != 0,
            roving: banderas_clave & 0x20 != 0,
            etiqueta: (banderas_clave >> 6) & 0x1F,
        };
        if unica_ease {
            let espacial = u32be(item, 8);
            clave.espacial_continua = espacial & 1 != 0;
            clave.velocidad_entrada = vec![f64be(item, 0x18)];
            clave.influencia_entrada = vec![f64be(item, 0x20)];
            clave.velocidad_salida = vec![f64be(item, 0x28)];
            clave.influencia_salida = vec![f64be(item, 0x30)];
            if !sin_valor {
                clave.valor = (0..dims).map(|d| f64be(item, 0x38 + d * 8)).collect();
                clave.tangente_entrada = (0..dims)
                    .map(|d| f64be(item, 0x38 + (dims + d) * 8))
                    .collect();
                clave.tangente_salida = (0..dims)
                    .map(|d| f64be(item, 0x38 + (2 * dims + d) * 8))
                    .collect();
            } else if tamano >= 80 && dims == 1 {
                // Orientación: ángulos f64 LE en el bloque de valor.
                clave.valor = (0..3).map(|d| f64le(item, 0x38 + d * 8)).collect();
            }
        } else if !sin_valor {
            let bloque = |desplaz: usize| -> Vec<f64> {
                (0..dims)
                    .map(|d| f64be(item, 8 + (desplaz + d) * 8))
                    .collect()
            };
            clave.valor = bloque(0);
            clave.velocidad_entrada = bloque(dims);
            clave.influencia_entrada = bloque(2 * dims);
            clave.velocidad_salida = bloque(3 * dims);
            clave.influencia_salida = bloque(4 * dims);
        }
        claves.push(clave);
    }
    Ok(claves)
}

fn parsear_ruta(lista_shap: &Chunk, c: &mut Contadores) -> Result<RutaAe> {
    let hijos = lista_shap.hijos(&mut c.chunks)?;
    let mut caja = [0.0f64; 4];
    let mut cerrada = true;
    let mut puntos: Vec<[f64; 2]> = Vec::new();
    for h in &hijos {
        if h.es("shph") {
            cerrada = h.body.get(3).is_none_or(|f| f & 0x08 == 0);
            caja = [
                f32be(h.body, 4),
                f32be(h.body, 8),
                f32be(h.body, 12),
                f32be(h.body, 16),
            ];
        } else if h.es_lista("list") {
            let sub = h.hijos(&mut c.chunks)?;
            if let Some(ldat) = sub.iter().find(|s| s.es("ldat")) {
                for par in ldat.body.chunks_exact(8) {
                    let nx = f32be(par, 0);
                    let ny = f32be(par, 4);
                    puntos.push([
                        caja[0] + nx * (caja[2] - caja[0]),
                        caja[1] + ny * (caja[3] - caja[1]),
                    ]);
                }
            }
        }
    }
    // Grupos de 3 por vértice: vértice, control saliente, control
    // entrante del siguiente (el último envuelve al vértice 0).
    let n = puntos.len() / 3;
    let mut ruta = RutaAe {
        cerrada,
        vertices: Vec::with_capacity(n),
        tangentes_entrada: Vec::with_capacity(n),
        tangentes_salida: Vec::with_capacity(n),
    };
    for i in 0..n {
        let v = puntos[3 * i];
        let saliente = puntos[3 * i + 1];
        let entrante = puntos[(3 * i + puntos.len() - 1) % puntos.len()];
        ruta.vertices.push(v);
        ruta.tangentes_salida
            .push([saliente[0] - v[0], saliente[1] - v[1]]);
        ruta.tangentes_entrada
            .push([entrante[0] - v[0], entrante[1] - v[1]]);
    }
    Ok(ruta)
}

/// Cuerpo de una propiedad dentro de un grupo: uno o varios chunks
/// entre su `tdmn` y el siguiente.
fn parsear_cuerpo(
    match_name: &str,
    cuerpo: &[Chunk],
    c: &mut Contadores,
    profundidad: usize,
) -> Result<PropiedadAe> {
    c.propiedades += 1;
    if c.propiedades > MAX_PROPIEDADES || profundidad > MAX_PROFUNDIDAD {
        return Err(err("Árbol de propiedades fuera de cotas"));
    }
    let primero = cuerpo.first();
    let sin_interpretar = |cuerpo: &[Chunk]| PropiedadAe::SinInterpretar {
        match_name: match_name.into(),
        tags: cuerpo
            .iter()
            .map(|h| match h.tipo_lista() {
                Some(t) => format!("LIST:{t}"),
                None => h.nombre(),
            })
            .collect(),
    };
    let Some(primero) = primero else {
        return Ok(sin_interpretar(cuerpo));
    };
    if primero.es("mkif") {
        // Máscara: mkif + grupo de propiedades.
        let grupo = cuerpo.iter().find(|h| h.es_lista("tdgp"));
        let (nombre, propiedades) = match grupo {
            Some(g) => {
                let g = parsear_grupo(match_name, g, c, profundidad + 1)?;
                match g {
                    PropiedadAe::Grupo { nombre, hijos, .. } => (nombre, hijos),
                    _ => (match_name.into(), Vec::new()),
                }
            }
            None => (match_name.into(), Vec::new()),
        };
        return Ok(PropiedadAe::Mascara(Box::new(MascaraAe {
            match_name: match_name.into(),
            nombre,
            id: u32be(primero.body, 8),
            modo: u32be(primero.body, 4),
            invertida: primero.body.first().is_some_and(|b| *b != 0),
            propiedades,
        })));
    }
    if primero.es("blsv") {
        // Source Alternate: blsv + blsi + tdbs opcional.
        if let Some(flujo) = cuerpo.iter().find(|h| h.es_lista("tdbs")) {
            return Ok(PropiedadAe::Flujo(parsear_flujo(match_name, flujo, c)?));
        }
        return Ok(sin_interpretar(cuerpo));
    }
    match primero.tipo_lista().as_deref() {
        Some("tdgp") => parsear_grupo(match_name, primero, c, profundidad),
        Some("tdbs") => Ok(PropiedadAe::Flujo(parsear_flujo(match_name, primero, c)?)),
        Some("sspc") => Ok(PropiedadAe::Efecto(Box::new(parsear_efecto(
            match_name,
            primero,
            c,
            profundidad,
        )?))),
        Some("om-s") => {
            let hijos = primero.hijos(&mut c.chunks)?;
            let flujo = hijos
                .iter()
                .find(|h| h.es_lista("tdbs"))
                .map(|f| parsear_flujo(match_name, f, c))
                .transpose()?
                .ok_or_else(|| err(format!("Ruta «{match_name}» sin flujo")))?;
            let mut rutas = Vec::new();
            if let Some(omks) = hijos.iter().find(|h| h.es_lista("omks")) {
                for shap in omks
                    .hijos(&mut c.chunks)?
                    .iter()
                    .filter(|h| h.es_lista("shap"))
                {
                    rutas.push(parsear_ruta(shap, c)?);
                }
            }
            Ok(PropiedadAe::Ruta {
                match_name: match_name.into(),
                flujo: Box::new(flujo),
                rutas,
            })
        }
        Some("otst") => {
            let hijos = primero.hijos(&mut c.chunks)?;
            let flujo = hijos
                .iter()
                .find(|h| h.es_lista("tdbs"))
                .map(|f| parsear_flujo(match_name, f, c))
                .transpose()?
                .ok_or_else(|| err("Orientación sin flujo"))?;
            let mut valores = Vec::new();
            if let Some(otky) = hijos.iter().find(|h| h.es_lista("otky")) {
                for otda in otky.hijos(&mut c.chunks)?.iter().filter(|h| h.es("otda")) {
                    valores.push([
                        f64be(otda.body, 0),
                        f64be(otda.body, 8),
                        f64be(otda.body, 16),
                    ]);
                }
            }
            Ok(PropiedadAe::Orientacion {
                match_name: match_name.into(),
                flujo: Box::new(flujo),
                valores,
            })
        }
        Some("btds") => {
            let hijos = primero.hijos(&mut c.chunks)?;
            let flujo = hijos
                .iter()
                .find(|h| h.es_lista("tdbs"))
                .map(|f| parsear_flujo(match_name, f, c))
                .transpose()?
                .ok_or_else(|| err("Texto sin flujo"))?;
            let btdk = hijos
                .iter()
                .find(|h| h.es_lista("btdk"))
                .ok_or_else(|| err("Texto sin documentos (btdk)"))?;
            let claves_s: Vec<f64> = flujo.claves.iter().map(|k| k.tiempo_s).collect();
            let texto = parsear_texto_cos(&btdk.body[4.min(btdk.body.len())..], claves_s)?;
            Ok(PropiedadAe::Texto {
                match_name: match_name.into(),
                flujo: Box::new(flujo),
                texto,
            })
        }
        Some("mrst") => {
            let hijos = primero.hijos(&mut c.chunks)?;
            let flujo = hijos
                .iter()
                .find(|h| h.es_lista("tdbs"))
                .map(|f| parsear_flujo(match_name, f, c))
                .transpose()?
                .ok_or_else(|| err("Marcadores sin flujo"))?;
            let mut marcadores = Vec::new();
            if let Some(mrky) = hijos.iter().find(|h| h.es_lista("mrky")) {
                for (i, nmrd) in mrky
                    .hijos(&mut c.chunks)?
                    .iter()
                    .filter(|h| h.es_lista("Nmrd"))
                    .enumerate()
                {
                    let sub = nmrd.hijos(&mut c.chunks)?;
                    let cab = sub.iter().find(|h| h.es("NmHd"));
                    let comentario = sub
                        .iter()
                        .find(|h| h.es("Utf8"))
                        .map(|h| String::from_utf8_lossy(h.body).into_owned())
                        .unwrap_or_default();
                    marcadores.push(MarcadorAe {
                        tiempo_s: flujo.claves.get(i).map(|k| k.tiempo_s).unwrap_or(0.0),
                        duracion_s: cab
                            .map(|h| {
                                let den = u32be(h.body, 12);
                                racional(u32be(h.body, 8) as i64, if den == 0 { 600 } else { den })
                            })
                            .unwrap_or(0.0),
                        comentario,
                        etiqueta: cab.map(|h| u32le(h.body, 16)).unwrap_or(0),
                    });
                }
            }
            Ok(PropiedadAe::Marcadores {
                match_name: match_name.into(),
                flujo: Box::new(flujo),
                marcadores,
            })
        }
        Some("GCst") => {
            let hijos = primero.hijos(&mut c.chunks)?;
            let flujo = hijos
                .iter()
                .find(|h| h.es_lista("tdbs"))
                .map(|f| parsear_flujo(match_name, f, c))
                .transpose()?
                .ok_or_else(|| err("Gradiente sin flujo"))?;
            let mut valores_xml = Vec::new();
            if let Some(gcky) = hijos.iter().find(|h| h.es_lista("GCky")) {
                for u in gcky.hijos(&mut c.chunks)?.iter().filter(|h| h.es("Utf8")) {
                    valores_xml.push(String::from_utf8_lossy(u.body).into_owned());
                }
            }
            Ok(PropiedadAe::Gradiente {
                match_name: match_name.into(),
                flujo: Box::new(flujo),
                valores_xml,
            })
        }
        _ => Ok(sin_interpretar(cuerpo)),
    }
}

fn parsear_grupo(
    match_name: &str,
    lista: &Chunk,
    c: &mut Contadores,
    profundidad: usize,
) -> Result<PropiedadAe> {
    let hijos = lista.hijos(&mut c.chunks)?;
    let mut habilitado = true;
    let mut nombre = String::new();
    let mut propiedades: Vec<PropiedadAe> = Vec::new();
    let mut i = 0usize;
    while i < hijos.len() {
        let h = &hijos[i];
        if h.es("tdsb") {
            habilitado = u32be(h.body, 0) & 1 != 0;
            i += 1;
        } else if h.es("tdsn") {
            nombre = cadena_wrapper(h);
            i += 1;
        } else if h.es("tdmn") {
            let hijo_nombre = texto_nul(h.body);
            let inicio = i + 1;
            let mut fin = inicio;
            while fin < hijos.len() && !hijos[fin].es("tdmn") {
                fin += 1;
            }
            if hijo_nombre != "ADBE Group End" {
                propiedades.push(parsear_cuerpo(
                    &hijo_nombre,
                    &hijos[inicio..fin],
                    c,
                    profundidad + 1,
                )?);
            }
            i = fin;
        } else {
            i += 1;
        }
    }
    Ok(PropiedadAe::Grupo {
        match_name: match_name.into(),
        nombre: nombre_visible(&nombre, match_name),
        habilitado,
        hijos: propiedades,
    })
}

fn origen_efecto(match_name: &str) -> String {
    if match_name.starts_with("ADBE ") || match_name.starts_with("Pseudo/") {
        "propio"
    } else if match_name.starts_with("CC ") {
        "incluido"
    } else {
        "tercero"
    }
    .into()
}

fn parsear_definicion(match_name: &str, pard: &Chunk, pdnm: Option<&Chunk>) -> DefinicionParamAe {
    let b = pard.body;
    let tipo = u32be(b, 0x0C);
    let nombre = texto_nul(&b[0x10.min(b.len())..0x30.min(b.len())]);
    let (defecto, minimo, maximo) = match tipo {
        0 => (vec![i32be(b, 0x80) as f64], None, None),
        1 => (
            vec![i32be(b, 0x8C) as f64],
            Some(i32be(b, 0x7C) as f64),
            Some(i32be(b, 0x80) as f64),
        ),
        2 => (
            vec![fijo1616(b, 0x8C)],
            Some(fijo1616(b, 0x7C)),
            Some(fijo1616(b, 0x80)),
        ),
        3 => (
            vec![fijo1616(b, 0x3C)],
            Some(fijo1616(b, 0x40)),
            Some(fijo1616(b, 0x44)),
        ),
        4 => (
            vec![b.get(0x3C).copied().unwrap_or(0) as f64],
            Some(0.0),
            Some(1.0),
        ),
        5 => (
            (0..4)
                .map(|i| b.get(0x3C + i).copied().unwrap_or(0) as f64)
                .collect(),
            None,
            None,
        ),
        6 => (vec![fijo1616(b, 0x44), fijo1616(b, 0x48)], None, None),
        7 => (
            vec![i16be(b, 0x3E) as f64],
            Some(1.0),
            Some(i16be(b, 0x3C) as f64),
        ),
        10 => (
            vec![f32be(b, 0x78)],
            Some(f32be(b, 0x68)),
            Some(f32be(b, 0x6C)),
        ),
        12 => (vec![i32be(b, 0x40) as f64], None, None),
        18 => (
            vec![f64be(b, 0x50), f64be(b, 0x58), f64be(b, 0x60)],
            None,
            None,
        ),
        _ => (Vec::new(), None, None),
    };
    let opciones = pdnm
        .map(|p| cadena_wrapper(p))
        .filter(|s| tipo == 7)
        .map(|s| s.split('|').map(|o| o.to_string()).collect())
        .unwrap_or_default();
    DefinicionParamAe {
        match_name: match_name.into(),
        nombre,
        tipo_control: tipo,
        defecto,
        minimo: minimo.filter(|v| v.is_finite()),
        maximo: maximo.filter(|v| v.is_finite()),
        opciones,
    }
}

fn parsear_efecto(
    match_name: &str,
    lista: &Chunk,
    c: &mut Contadores,
    profundidad: usize,
) -> Result<EfectoAe> {
    let hijos = lista.hijos(&mut c.chunks)?;
    let mut efecto = EfectoAe {
        match_name: match_name.into(),
        nombre_display: match_name.into(),
        nombre_instancia: match_name.into(),
        origen: origen_efecto(match_name),
        parametros: Vec::new(),
        definiciones: Vec::new(),
        datos_secuencia_bytes: 0,
    };
    for h in &hijos {
        if h.es("fnam") {
            efecto.nombre_display = cadena_wrapper(h);
        } else if h.es_lista("parT") {
            let sub = h.hijos(&mut c.chunks)?;
            let mut i = 0usize;
            while i < sub.len() {
                if sub[i].es("tdmn") && i + 1 < sub.len() && sub[i + 1].es("pard") {
                    let nombre = texto_nul(sub[i].body);
                    let pdnm = sub.get(i + 2).filter(|p| p.es("pdnm"));
                    efecto
                        .definiciones
                        .push(parsear_definicion(&nombre, &sub[i + 1], pdnm));
                    i += 2;
                } else {
                    i += 1;
                }
            }
        } else if h.es_lista("tdgp") {
            let grupo = parsear_grupo(match_name, h, c, profundidad + 1)?;
            if let PropiedadAe::Grupo { nombre, hijos, .. } = grupo {
                efecto.nombre_instancia = nombre_visible(&nombre, &efecto.nombre_display);
                efecto.parametros = hijos;
            }
        } else if h.es("sdat") {
            efecto.datos_secuencia_bytes = h.body.len();
        }
    }
    Ok(efecto)
}

// ------------------------------------------------------ texto (COS/PDF)
#[derive(Clone, Debug, PartialEq)]
enum Cos {
    Dict(Vec<(String, Cos)>),
    Lista(Vec<Cos>),
    Nombre(String),
    Numero(f64),
    Booleano(bool),
    Cadena(Vec<u8>),
}

impl Cos {
    fn get(&self, clave: &str) -> Option<&Cos> {
        match self {
            Cos::Dict(pares) => pares.iter().find(|(k, _)| k == clave).map(|(_, v)| v),
            _ => None,
        }
    }
    fn ruta(&self, claves: &[&str]) -> Option<&Cos> {
        let mut actual = self;
        for clave in claves {
            actual = actual.get(clave)?;
        }
        Some(actual)
    }
    fn numero(&self) -> Option<f64> {
        match self {
            Cos::Numero(n) => Some(*n),
            _ => None,
        }
    }
    fn cadena_texto(&self) -> Option<String> {
        match self {
            Cos::Cadena(bytes) => Some(decodificar_cadena_cos(bytes)),
            _ => None,
        }
    }
}

fn decodificar_cadena_cos(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let unidades: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|p| u16::from_be_bytes([p[0], p[1]]))
            .collect();
        String::from_utf16_lossy(&unidades)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

struct CosParser<'a> {
    datos: &'a [u8],
    i: usize,
    profundidad: usize,
}

impl CosParser<'_> {
    fn saltar(&mut self) {
        while self.i < self.datos.len() && self.datos[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn valor(&mut self) -> Result<Cos> {
        self.saltar();
        self.profundidad += 1;
        if self.profundidad > 128 {
            return Err(err("Texto COS: anidamiento fuera de cotas"));
        }
        let resultado = self.valor_interno();
        self.profundidad -= 1;
        resultado
    }
    fn valor_interno(&mut self) -> Result<Cos> {
        let resto = &self.datos[self.i.min(self.datos.len())..];
        if resto.starts_with(b"<<") {
            self.i += 2;
            let mut pares = Vec::new();
            loop {
                self.saltar();
                if self.datos[self.i.min(self.datos.len())..].starts_with(b">>") {
                    self.i += 2;
                    break;
                }
                let clave = match self.valor()? {
                    Cos::Nombre(n) => n,
                    _ => return Err(err("Texto COS: clave de diccionario no es nombre")),
                };
                let valor = self.valor()?;
                pares.push((clave, valor));
                if pares.len() > 4096 {
                    return Err(err("Texto COS: diccionario fuera de cotas"));
                }
            }
            Ok(Cos::Dict(pares))
        } else if resto.starts_with(b"[") {
            self.i += 1;
            let mut items = Vec::new();
            loop {
                self.saltar();
                if self.datos.get(self.i) == Some(&b']') {
                    self.i += 1;
                    break;
                }
                items.push(self.valor()?);
                if items.len() > 100_000 {
                    return Err(err("Texto COS: lista fuera de cotas"));
                }
            }
            Ok(Cos::Lista(items))
        } else if resto.starts_with(b"/") {
            let inicio = self.i + 1;
            let mut fin = inicio;
            while fin < self.datos.len()
                && !self.datos[fin].is_ascii_whitespace()
                && !b"<>[]()/%".contains(&self.datos[fin])
            {
                fin += 1;
            }
            let nombre = String::from_utf8_lossy(&self.datos[inicio..fin]).into_owned();
            self.i = fin;
            Ok(Cos::Nombre(nombre))
        } else if resto.starts_with(b"(") {
            self.i += 1;
            let mut bytes = Vec::new();
            let mut nivel = 1usize;
            while self.i < self.datos.len() {
                let b = self.datos[self.i];
                self.i += 1;
                match b {
                    b'\\' if self.i < self.datos.len() => {
                        bytes.push(self.datos[self.i]);
                        self.i += 1;
                    }
                    b'(' => {
                        nivel += 1;
                        bytes.push(b);
                    }
                    b')' => {
                        nivel -= 1;
                        if nivel == 0 {
                            break;
                        }
                        bytes.push(b);
                    }
                    _ => bytes.push(b),
                }
            }
            if nivel != 0 {
                return Err(err("Texto COS: cadena sin cerrar"));
            }
            Ok(Cos::Cadena(bytes))
        } else {
            let inicio = self.i;
            while self.i < self.datos.len()
                && !self.datos[self.i].is_ascii_whitespace()
                && !b"<>[]()/%".contains(&self.datos[self.i])
            {
                self.i += 1;
            }
            let token = String::from_utf8_lossy(&self.datos[inicio..self.i]).into_owned();
            match token.as_str() {
                "true" => Ok(Cos::Booleano(true)),
                "false" => Ok(Cos::Booleano(false)),
                "" => Err(err("Texto COS: fin inesperado")),
                _ => token
                    .parse::<f64>()
                    .map(Cos::Numero)
                    .map_err(|_| err(format!("Texto COS: token no reconocido «{token}»"))),
            }
        }
    }
}

fn parsear_texto_cos(cuerpo: &[u8], claves_s: Vec<f64>) -> Result<TextoAe> {
    // El nivel superior es un diccionario sin delimitadores.
    let mut parser = CosParser {
        datos: cuerpo,
        i: 0,
        profundidad: 0,
    };
    let mut pares = Vec::new();
    loop {
        parser.saltar();
        if parser.i >= cuerpo.len() {
            break;
        }
        let clave = match parser.valor()? {
            Cos::Nombre(n) => n,
            _ => return Err(err("Texto COS: nivel superior no es diccionario")),
        };
        let valor = parser.valor()?;
        pares.push((clave, valor));
    }
    let raiz = Cos::Dict(pares);
    // Tabla de fuentes /0/1/0: array de << /0 << /0 (nombre) ... >> >>
    let mut fuentes: Vec<String> = Vec::new();
    if let Some(Cos::Lista(lista)) = raiz.ruta(&["0", "1", "0"]) {
        for fuente in lista {
            let nombre = fuente
                .ruta(&["0", "0", "0"])
                .or_else(|| fuente.ruta(&["0", "0"]))
                .and_then(|n| n.cadena_texto())
                .unwrap_or_default();
            fuentes.push(nombre);
        }
    }
    // Caja de párrafo /0/8/0/0/1/0: 32 reales (16 puntos).
    let caja = raiz
        .ruta(&["0", "8", "0"])
        .and_then(|marcos| match marcos {
            Cos::Lista(l) => l.first().cloned(),
            _ => None,
        })
        .and_then(|marco| marco.ruta(&["0", "1", "0"]).cloned())
        .and_then(|puntos| match puntos {
            Cos::Lista(numeros) if numeros.len() >= 32 => {
                let v: Vec<f64> = numeros.iter().filter_map(|n| n.numero()).collect();
                if v.len() < 32 {
                    return None;
                }
                let xs: Vec<f64> = v.iter().step_by(2).copied().collect();
                let ys: Vec<f64> = v.iter().skip(1).step_by(2).copied().collect();
                Some([
                    xs.iter().copied().fold(f64::INFINITY, f64::min),
                    ys.iter().copied().fold(f64::INFINITY, f64::min),
                    xs.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                    ys.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                ])
            }
            _ => None,
        });
    let mut documentos = Vec::new();
    if let Some(Cos::Lista(docs)) = raiz.ruta(&["1", "1"]) {
        for doc in docs {
            let texto_crudo = doc
                .ruta(&["0", "0"])
                .and_then(|t| t.cadena_texto())
                .unwrap_or_default();
            // CR final obligatorio que ExtendScript no muestra.
            let texto = texto_crudo
                .strip_suffix('\r')
                .unwrap_or(&texto_crudo)
                .replace('\r', "\n");
            // Primer run de caracteres: /0/6/0[0]/0/6 estilo.
            let estilo = doc
                .ruta(&["0", "6", "0"])
                .and_then(|runs| match runs {
                    Cos::Lista(l) => l.first().cloned(),
                    _ => None,
                })
                .and_then(|run| {
                    run.ruta(&["0", "0", "6"])
                        .or_else(|| run.ruta(&["0", "6"]))
                        .cloned()
                });
            let (fuente, tamano, tracking, color) = match &estilo {
                Some(e) => {
                    let indice = e.get("0").and_then(|n| n.numero()).unwrap_or(-1.0) as i64;
                    let fuente = usize::try_from(indice)
                        .ok()
                        .and_then(|i| fuentes.get(i).cloned());
                    let color = e.ruta(&["53", "0", "1"]).and_then(|c| match c {
                        Cos::Lista(componentes) if componentes.len() >= 4 => Some([
                            componentes[0].numero().unwrap_or(1.0),
                            componentes[1].numero().unwrap_or(0.0),
                            componentes[2].numero().unwrap_or(0.0),
                            componentes[3].numero().unwrap_or(0.0),
                        ]),
                        _ => None,
                    });
                    (
                        fuente,
                        e.get("1").and_then(|n| n.numero()),
                        e.get("8").and_then(|n| n.numero()),
                        color,
                    )
                }
                None => (None, None, None, None),
            };
            documentos.push(DocumentoTextoAe {
                texto,
                fuente,
                tamano,
                tracking,
                color_relleno: color,
                caja,
            });
        }
    }
    if documentos.is_empty() {
        return Err(err("Texto COS sin documentos"));
    }
    Ok(TextoAe {
        documentos,
        claves_s,
    })
}

// ------------------------------------------------- items y composiciones
fn blend_nombre(codigo: u8) -> String {
    match codigo {
        0 | 2 => "normal",
        3 => "disolver",
        4 => "sumar",
        5 => "multiplicar",
        6 => "pantalla",
        7 => "superponer",
        8 => "luz suave",
        9 => "luz fuerte",
        10 => "oscurecer",
        11 => "aclarar",
        12 => "diferencia clasica",
        13 => "tono",
        14 => "saturacion",
        15 => "color",
        16 => "luminosidad",
        17 => "plantilla alfa",
        18 => "plantilla luma",
        19 => "silueta alfa",
        20 => "silueta luma",
        21 => "premultiplicado luminiscente",
        22 => "suma alfa",
        23 => "sobreexposicion clasica",
        24 => "subexposicion clasica",
        25 => "exclusion",
        26 => "diferencia",
        27 => "sobreexposicion de color",
        28 => "subexposicion de color",
        29 => "sobreexposicion lineal",
        30 => "subexposicion lineal",
        31 => "luz lineal",
        32 => "luz viva",
        33 => "luz puntual",
        34 => "mezcla fuerte",
        35 => "color mas claro",
        36 => "color mas oscuro",
        37 => "restar",
        38 => "dividir",
        otro => return format!("desconocido-{otro}"),
    }
    .into()
}

fn tipo_capa(codigo: u8) -> String {
    match codigo {
        0 => "av",
        1 => "luz",
        2 => "camara",
        3 => "texto",
        4 => "forma",
        5 => "modelo3d",
        7 => "malla",
        otro => return format!("desconocida-{otro}"),
    }
    .into()
}

/// Resúmenes derivados del árbol: efectos, máscaras, texto, formas
/// y cámara, para que el modelo nombre cada pieza sin obligar a
/// recorrer el árbol genérico.
fn derivar(capa: &mut CapaAe) {
    fn recoger_efectos(p: &PropiedadAe, salida: &mut Vec<EfectoAe>) {
        match p {
            PropiedadAe::Efecto(e) => salida.push((**e).clone()),
            PropiedadAe::Grupo { hijos, .. } => {
                for h in hijos {
                    recoger_efectos(h, salida);
                }
            }
            _ => {}
        }
    }
    fn recoger_mascaras(p: &PropiedadAe, salida: &mut Vec<MascaraAe>) {
        match p {
            PropiedadAe::Mascara(m) => salida.push((**m).clone()),
            PropiedadAe::Grupo { hijos, .. } => {
                for h in hijos {
                    recoger_mascaras(h, salida);
                }
            }
            _ => {}
        }
    }
    recoger_efectos(&capa.propiedades, &mut capa.efectos);
    recoger_mascaras(&capa.propiedades, &mut capa.mascaras);
    if let Some(PropiedadAe::Texto { texto, .. }) = capa.propiedades.buscar("ADBE Text Document") {
        capa.texto = Some(texto.clone());
    }
    if capa.tipo == "camara"
        && let Some(grupo) = capa.propiedades.buscar("ADBE Camera Options Group")
    {
        let valor = |nombre: &str| -> Option<f64> {
            grupo
                .buscar(nombre)
                .and_then(|p| p.flujo())
                .and_then(|f| f.valor.first().copied())
        };
        capa.camara = Some(CamaraAe {
            zoom: valor("ADBE Camera Zoom"),
            profundidad_campo: valor("ADBE Camera Depth of Field"),
            distancia_foco: valor("ADBE Camera Focus Distance"),
            apertura: valor("ADBE Camera Aperture"),
            nivel_desenfoque: valor("ADBE Camera Blur Level"),
            angulo_vision: valor("ADBE Camera Angle of View"),
        });
    }
    if capa.tipo == "forma" {
        capa.formas = derivar_formas(&capa.propiedades);
    }
}

fn derivar_formas(raiz: &PropiedadAe) -> Vec<FormaAe> {
    let mut formas = Vec::new();
    fn color_de(grupo: &PropiedadAe, match_name: &str) -> Option<[f64; 4]> {
        let flujo = grupo.buscar(match_name)?.flujo()?;
        if flujo.valor.len() >= 4 {
            Some([
                flujo.valor[0],
                flujo.valor[1],
                flujo.valor[2],
                flujo.valor[3],
            ])
        } else {
            None
        }
    }
    fn caminar(p: &PropiedadAe, formas: &mut Vec<FormaAe>) {
        if let PropiedadAe::Grupo { nombre, hijos, .. } = p {
            // Grupo vectorial con ruta/rectángulo/elipse propios.
            let ruta = hijos.iter().find_map(|h| match h {
                PropiedadAe::Ruta {
                    match_name, rutas, ..
                } if match_name == "ADBE Vector Shape" => rutas.first().cloned(),
                _ => None,
            });
            let tamano_rect = p
                .buscar("ADBE Vector Rect Size")
                .and_then(|s| s.flujo())
                .and_then(|f| {
                    if f.valor.len() >= 2 {
                        Some([f.valor[0], f.valor[1]])
                    } else {
                        None
                    }
                });
            let tamano_elipse = p
                .buscar("ADBE Vector Ellipse Size")
                .and_then(|s| s.flujo())
                .and_then(|f| {
                    if f.valor.len() >= 2 {
                        Some([f.valor[0], f.valor[1]])
                    } else {
                        None
                    }
                });
            let parametrica = hijos.iter().any(|h| {
                matches!(
                    h.match_name(),
                    "ADBE Vector Shape - Rect" | "ADBE Vector Shape - Ellipse"
                )
            });
            if ruta.is_some() || tamano_rect.is_some() || tamano_elipse.is_some() || parametrica {
                let centro = p
                    .buscar("ADBE Vector Rect Position")
                    .or_else(|| p.buscar("ADBE Vector Ellipse Position"))
                    .and_then(|s| s.flujo())
                    .and_then(|f| {
                        if f.valor.len() >= 2 {
                            Some([f.valor[0], f.valor[1]])
                        } else {
                            None
                        }
                    });
                formas.push(FormaAe {
                    nombre: nombre.clone(),
                    ruta,
                    tamano: tamano_rect.or(tamano_elipse),
                    centro,
                    es_elipse: tamano_elipse.is_some()
                        || hijos
                            .iter()
                            .any(|h| h.match_name() == "ADBE Vector Shape - Ellipse"),
                    relleno_argb: color_de(p, "ADBE Vector Fill Color"),
                    trazo_argb: color_de(p, "ADBE Vector Stroke Color"),
                    trazo_ancho: p
                        .buscar("ADBE Vector Stroke Width")
                        .and_then(|s| s.flujo())
                        .and_then(|f| f.valor.first().copied()),
                });
                return;
            }
            for h in hijos {
                caminar(h, formas);
            }
        }
    }
    caminar(raiz, &mut formas);
    formas
}

fn parsear_capa(lista: &Chunk, c: &mut Contadores) -> Result<CapaAe> {
    let hijos = lista.hijos(&mut c.chunks)?;
    let ldta = hijos
        .iter()
        .find(|h| h.es("ldta"))
        .ok_or_else(|| err("Capa sin ldta"))?;
    let b = ldta.body;
    if b.len() < 160 {
        return Err(err(format!("ldta truncado ({} bytes)", b.len())));
    }
    let nombre = hijos
        .iter()
        .find(|h| h.es("Utf8"))
        .map(|h| String::from_utf8_lossy(h.body).into_owned())
        .unwrap_or_default();
    let grupo = hijos
        .iter()
        .find(|h| h.es_lista("tdgp"))
        .ok_or_else(|| err("Capa sin grupo raíz de propiedades"))?;
    let propiedades = parsear_grupo("", grupo, c, 0)?;
    let banderas_a = b.get(0x25).copied().unwrap_or(0);
    let banderas_b = b.get(0x26).copied().unwrap_or(0);
    let banderas_c = b.get(0x27).copied().unwrap_or(0);
    let fuente = u32be(b, 0x28);
    let padre = u32be(b, 0x84);
    let matte_id = if b.len() >= 164 { u32be(b, 0xA0) } else { 0 };
    let mut capa = CapaAe {
        id: u32be(b, 0),
        nombre,
        tipo: tipo_capa(b.get(0x83).copied().unwrap_or(0)),
        fuente_id: (fuente != 0 && fuente != u32::MAX).then_some(fuente),
        inicio_s: racional(i32be(b, 0x0C) as i64, u32be(b, 0x10)),
        entrada_s: racional(i32be(b, 0x14) as i64, u32be(b, 0x18)),
        salida_s: racional(i32be(b, 0x1C) as i64, u32be(b, 0x20)),
        estiramiento_pct: {
            let den = u32be(b, 0x6C);
            if den == 0 {
                100.0
            } else {
                100.0 * i32be(b, 0x08) as f64 / den as f64
            }
        },
        habilitada: banderas_c & 1 != 0,
        es_3d: banderas_b & 4 != 0,
        ajuste: banderas_b & 2 != 0,
        nulo: banderas_b & 0x80 != 0,
        guia: banderas_a & 2 != 0,
        blend: blend_nombre(b.get(0x63).copied().unwrap_or(2)),
        blend_codigo: b.get(0x63).copied().unwrap_or(2),
        padre_id: (padre != 0).then_some(padre),
        matte_tipo: b.get(0x6B).copied().unwrap_or(0),
        matte_id: (matte_id != 0).then_some(matte_id),
        propiedades,
        efectos: Vec::new(),
        mascaras: Vec::new(),
        texto: None,
        formas: Vec::new(),
        camara: None,
    };
    derivar(&mut capa);
    Ok(capa)
}

fn parsear_footage(
    id: u32,
    nombre_item: &str,
    usa_proxy: bool,
    hijos: &[Chunk],
    c: &mut Contadores,
) -> Result<FootageAe> {
    let pin = hijos
        .iter()
        .find(|h| h.es_lista("Pin "))
        .ok_or_else(|| err(format!("Footage {id} sin fuente (LIST:Pin)")))?;
    let sub = pin.hijos(&mut c.chunks)?;
    let sspc = sub
        .iter()
        .find(|h| h.es("sspc"))
        .ok_or_else(|| err("Footage sin sspc"))?;
    let b = sspc.body;
    let codigo = texto_nul(&b[0x16.min(b.len())..0x1A.min(b.len())]);
    let es_solido = codigo == "Soli";
    let opti = sub.iter().find(|h| h.es("opti"));
    let (nombre_solido, color) = match (es_solido, opti) {
        (true, Some(o)) if o.body.len() >= 0x1A => (
            Some(texto_nul(&o.body[0x1A.min(o.body.len())..])),
            Some([
                f32be(o.body, 0x0E),
                f32be(o.body, 0x12),
                f32be(o.body, 0x16),
            ]),
        ),
        _ => (None, None),
    };
    let ruta = sub
        .iter()
        .find(|h| h.es_lista("Als2"))
        .and_then(|als| als.hijos(&mut c.chunks).ok())
        .and_then(|hijos| {
            hijos
                .iter()
                .find(|h| h.es("alas"))
                .map(|a| String::from_utf8_lossy(a.body).into_owned())
        })
        .and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok())
        .and_then(|v| {
            v.get("fullpath")
                .and_then(|p| p.as_str())
                .map(|p| p.to_string())
        });
    let nombre = if !nombre_item.is_empty() {
        nombre_item.to_string()
    } else if let Some(n) = nombre_solido {
        n
    } else if let Some(r) = &ruta {
        r.rsplit(['/', '\\']).next().unwrap_or(r).to_string()
    } else {
        format!("footage-{id}")
    };
    Ok(FootageAe {
        id,
        nombre,
        ruta,
        ancho: u32be(b, 0x1E),
        alto: u32be(b, 0x22),
        duracion_s: racional(u32be(b, 0x26) as i64, u32be(b, 0x2A)),
        fps: fijo1616(b, 0x3A),
        codigo_formato: codigo,
        es_solido,
        color_solido_rgb: color,
        falta: u32be(b, 0x70) & 1 != 0,
        usa_proxy,
    })
}

fn parsear_item(lista: &Chunk, c: &mut Contadores, profundidad: usize) -> Result<ItemAe> {
    if profundidad > MAX_PROFUNDIDAD {
        return Err(err("Árbol de items fuera de cotas"));
    }
    let hijos = lista.hijos(&mut c.chunks)?;
    let idta = hijos
        .iter()
        .find(|h| h.es("idta"))
        .ok_or_else(|| err("Item sin idta"))?;
    let tipo = u16be(idta.body, 0);
    let id = u32be(idta.body, 0x10);
    let usa_proxy = idta.body.get(0x16).is_some_and(|b| b & 1 != 0);
    let nombre = hijos
        .iter()
        .find(|h| h.es("Utf8"))
        .map(|h| String::from_utf8_lossy(h.body).into_owned())
        .unwrap_or_default();
    match tipo {
        1 => {
            let mut items = Vec::new();
            if let Some(sfdr) = hijos.iter().find(|h| h.es_lista("Sfdr")) {
                for h in sfdr.hijos(&mut c.chunks)? {
                    if h.es_lista("Item") {
                        items.push(parsear_item(&h, c, profundidad + 1)?);
                    }
                }
            }
            Ok(ItemAe::Carpeta {
                id,
                nombre,
                hijos: items,
            })
        }
        4 => {
            let cdta = hijos
                .iter()
                .find(|h| h.es("cdta"))
                .ok_or_else(|| err(format!("Composición «{nombre}» sin cdta")))?;
            let b = cdta.body;
            if b.len() < 204 {
                return Err(err(format!("cdta truncado ({} bytes)", b.len())));
            }
            let renderer = hijos
                .iter()
                .find(|h| h.es_lista("PRin"))
                .and_then(|prin| prin.hijos(&mut c.chunks).ok())
                .and_then(|sub| {
                    sub.iter()
                        .find(|h| h.es("prin"))
                        .map(|p| texto_nul(&p.body[4.min(p.body.len())..0x34.min(p.body.len())]))
                })
                .unwrap_or_default();
            let mut capas = Vec::new();
            for h in &hijos {
                if h.es_lista("Layr") {
                    if capas.len() >= MAX_CAPAS {
                        return Err(err("Composición con demasiadas capas"));
                    }
                    capas.push(parsear_capa(h, c)?);
                }
            }
            Ok(ItemAe::Composicion(ComposicionAe {
                id,
                nombre,
                ancho: u16be(b, 0x8C) as u32,
                alto: u16be(b, 0x8E) as u32,
                fps: fijo1616(b, 0x9C),
                duracion_s: racional(u32be(b, 0x2C) as i64, u32be(b, 0x30)),
                fondo_rgb: [
                    b.get(0x34).copied().unwrap_or(0),
                    b.get(0x35).copied().unwrap_or(0),
                    b.get(0x36).copied().unwrap_or(0),
                ],
                renderer,
                capas,
            }))
        }
        7 => Ok(ItemAe::Footage(parsear_footage(
            id, &nombre, usa_proxy, &hijos, c,
        )?)),
        otro => Err(err(format!("Tipo de item AE desconocido: {otro}"))),
    }
}

/// Lee un proyecto `.aep` completo al modelo tipado.
pub fn leer_aep(datos: &[u8]) -> Result<ProyectoAe> {
    let raiz = raiz_rifx(datos)?;
    if raiz.forma != "Egg!" {
        return Err(err(format!(
            "RIFX con forma «{}»: no es un proyecto .aep (Egg!); un preset .ffx entra por leer_ffx",
            raiz.forma
        )));
    }
    let mut c = Contadores {
        chunks: 0,
        propiedades: 0,
    };
    let mut proyecto = ProyectoAe {
        paquete_xmp: raiz.xmp,
        ..Default::default()
    };
    for h in &raiz.hijos {
        match h.nombre().as_str() {
            "head" => {
                proyecto.version_archivo = [u16be(h.body, 0), u16be(h.body, 2)];
            }
            "LIST" if h.es_lista("Pefl") => {
                for sub in h.hijos(&mut c.chunks)? {
                    if sub.es("pjef") {
                        proyecto.efectos_usados.push(texto_nul(sub.body));
                    }
                }
            }
            "LIST" if h.es_lista("Fold") => {
                let mut cuenta = 0usize;
                for sub in h.hijos(&mut c.chunks)? {
                    if sub.es_lista("Item") {
                        cuenta += 1;
                        if cuenta > MAX_ITEMS {
                            return Err(err("Proyecto con demasiados items"));
                        }
                        proyecto.items.push(parsear_item(&sub, &mut c, 0)?);
                    }
                }
            }
            otro => {
                let tag = match h.tipo_lista() {
                    Some(t) => format!("LIST:{t}"),
                    None => otro.to_string(),
                };
                if !proyecto.chunks_raiz_sin_interpretar.contains(&tag) {
                    proyecto.chunks_raiz_sin_interpretar.push(tag);
                }
            }
        }
    }
    // Nombre de capa vacío = nombre de su fuente (AE no lo guarda).
    let mut nombres: BTreeMap<u32, String> = BTreeMap::new();
    fn recoger_nombres(items: &[ItemAe], nombres: &mut BTreeMap<u32, String>) {
        for item in items {
            nombres.insert(item.id(), item.nombre().to_string());
            if let ItemAe::Carpeta { hijos, .. } = item {
                recoger_nombres(hijos, nombres);
            }
        }
    }
    recoger_nombres(&proyecto.items, &mut nombres);
    fn resolver(items: &mut [ItemAe], nombres: &BTreeMap<u32, String>) {
        for item in items {
            match item {
                ItemAe::Carpeta { hijos, .. } => resolver(hijos, nombres),
                ItemAe::Composicion(comp) => {
                    for capa in &mut comp.capas {
                        if capa.nombre.is_empty()
                            && let Some(fuente) = capa.fuente_id
                            && let Some(nombre) = nombres.get(&fuente)
                        {
                            capa.nombre = nombre.clone();
                        }
                    }
                }
                ItemAe::Footage(_) => {}
            }
        }
    }
    resolver(&mut proyecto.items, &nombres);
    Ok(proyecto)
}

/// Lee un preset `.ffx` (`FaFX`): rutas `tdsp` + cargas en orden.
pub fn leer_ffx(datos: &[u8]) -> Result<PresetAe> {
    let raiz = raiz_rifx(datos)?;
    if raiz.forma != "FaFX" {
        return Err(err(format!(
            "RIFX con forma «{}»: no es un preset .ffx (FaFX); un proyecto .aep entra por leer_aep",
            raiz.forma
        )));
    }
    let mut c = Contadores {
        chunks: 0,
        propiedades: 0,
    };
    let mut preset = PresetAe {
        version_archivo: [0; 4],
        base_tiempo: 0,
        entradas: Vec::new(),
        paquete_xmp: raiz.xmp,
    };
    let mut rutas: Vec<(Vec<String>, String)> = Vec::new();
    let mut cargas: Vec<Chunk> = Vec::new();
    for h in &raiz.hijos {
        if h.es("head") {
            preset.version_archivo = [
                u32be(h.body, 0),
                u32be(h.body, 4),
                u32be(h.body, 8),
                u32be(h.body, 12),
            ];
        } else if h.es_lista("besc") {
            let hijos = h.hijos(&mut c.chunks)?;
            let mut i = 0usize;
            while i < hijos.len() {
                let hijo = &hijos[i];
                if hijo.es("beso") {
                    // beso: base de tiempo en 0x0C (verificado en
                    // presets reales: 30720 = 30 fps × 1024).
                    preset.base_tiempo = u32be(hijo.body, 0x0C);
                    i += 1;
                } else if hijo.es_lista("tdsp") {
                    let mut ruta = Vec::new();
                    for sub in hijo.hijos(&mut c.chunks)? {
                        if sub.es_lista("tdsi") {
                            for parte in sub.hijos(&mut c.chunks)? {
                                if parte.es("tdmn") {
                                    ruta.push(texto_nul(parte.body));
                                }
                            }
                        }
                    }
                    let nombre = hijos
                        .get(i + 1)
                        .filter(|n| n.es("tdsn"))
                        .map(|n| cadena_wrapper(n))
                        .unwrap_or_default();
                    if ruta.last().map(|r| r.as_str()) != Some("ADBE End of path sentinel") {
                        rutas.push((ruta, nombre));
                    }
                    i += if hijos.get(i + 1).is_some_and(|n| n.es("tdsn")) {
                        2
                    } else {
                        1
                    };
                } else if hijo.es_lista("sspc") || hijo.es_lista("tdbs") || hijo.es_lista("tdgp") {
                    cargas.push(*hijo);
                    i += 1;
                } else {
                    i += 1;
                }
            }
        }
    }
    if rutas.len() != cargas.len() {
        return Err(err(format!(
            "Preset .ffx inconsistente: {} rutas guardadas y {} cargas",
            rutas.len(),
            cargas.len()
        )));
    }
    for ((ruta, nombre), carga) in rutas.into_iter().zip(cargas.iter()) {
        let match_name = ruta.last().cloned().unwrap_or_default();
        let propiedad = parsear_cuerpo(&match_name, std::slice::from_ref(carga), &mut c, 0)?;
        preset.entradas.push(EntradaPresetAe {
            ruta,
            nombre,
            propiedad,
        });
    }
    Ok(preset)
}

// ---------------------------------------------------------- inventario
fn contar_claves(p: &PropiedadAe) -> usize {
    let propias = p.flujo().map(|f| f.claves.len()).unwrap_or(0);
    let mut total = propias + p.hijos().iter().map(contar_claves).sum::<usize>();
    if let PropiedadAe::Efecto(e) = p {
        total += e.parametros.iter().map(contar_claves).sum::<usize>();
    }
    if let PropiedadAe::Mascara(m) = p {
        total += m.propiedades.iter().map(contar_claves).sum::<usize>();
    }
    total
}

/// Clasifica una expresión AE contra el motor propio de
/// expresiones (`motion::expresiones`): la abstención deja de ser
/// genérica y nombra el motivo concreto por propiedad. Nunca se
/// ejecuta a ciegas: la semántica AE (`value`, `time` en segundos,
/// vectores, `thisComp`) no es equivalente a la del panel (cuadro
/// local, escalar), y ejecutarla «parecida» movería la animación
/// sin decirlo. El valor guardado se conserva siempre.
pub(crate) fn clasificar_expresion_ae(expr: &str, habilitada: bool) -> String {
    if !habilitada {
        return "desactivada en el origen; se conserva sin ejecutar".into();
    }
    match motion::expresiones::Expresion::analizar(expr.trim()) {
        Ok(analizada) if analizada.referencias().is_empty() => {
            "dentro del subconjunto aritmético propio, pero la semántica AE \
             (value/time en segundos) no equivale a la del panel (cuadro local): \
             no se ejecuta a ciegas; el valor guardado se conserva y puede \
             recrearse como expresión del panel"
                .into()
        }
        Ok(analizada) => format!(
            "depende de propiedades sin enlace equivalente ({}) y la semántica AE \
             no equivale a la del panel: no se ejecuta; el valor guardado se conserva",
            analizada
                .referencias()
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Err(e) => format!(
            "fuera del subconjunto propio ({e}): no se ejecuta; el valor guardado se conserva"
        ),
    }
}

fn recoger_expresiones(p: &PropiedadAe, ruta: &str, salida: &mut Vec<String>) {
    if let Some(f) = p.flujo()
        && let Some(expr) = &f.expresion
    {
        let primera = expr.lines().next().unwrap_or("").trim();
        salida.push(format!(
            "expresión en {ruta} «{}»: «{primera}» {}",
            f.match_name,
            clasificar_expresion_ae(expr, f.expresion_habilitada)
        ));
    }
    for h in p.hijos() {
        recoger_expresiones(h, ruta, salida);
    }
    if let PropiedadAe::Efecto(e) = p {
        for param in &e.parametros {
            recoger_expresiones(param, ruta, salida);
        }
    }
    if let PropiedadAe::Mascara(m) = p {
        for param in &m.propiedades {
            recoger_expresiones(param, ruta, salida);
        }
    }
}

fn blend_motion(blend: &str) -> Option<motion::Blend> {
    Some(match blend {
        "normal" => motion::Blend::Normal,
        "multiplicar" => motion::Blend::Multiply,
        "pantalla" => motion::Blend::Screen,
        "superponer" => motion::Blend::Overlay,
        "sumar" => motion::Blend::Add,
        "diferencia" => motion::Blend::Difference,
        "oscurecer" => motion::Blend::Darken,
        "aclarar" => motion::Blend::Lighten,
        "tono" => motion::Blend::Hue,
        "saturacion" => motion::Blend::Saturation,
        "color" => motion::Blend::Color,
        "luminosidad" => motion::Blend::Luminosity,
        _ => return None,
    })
}

fn inventario_capa(comp: &ComposicionAe, capa: &CapaAe, inv: &mut Inventario) {
    let claves = contar_claves(&capa.propiedades);
    inv.conserva.push(format!(
        "«{}» / capa «{}» ({}): {}..{} s, {} claves, blend {}",
        comp.nombre,
        capa.nombre,
        capa.tipo,
        capa.inicio_s + capa.entrada_s * capa.estiramiento_pct / 100.0,
        capa.inicio_s + capa.salida_s * capa.estiramiento_pct / 100.0,
        claves,
        capa.blend
    ));
    recoger_expresiones(
        &capa.propiedades,
        &format!("«{}»/«{}»", comp.nombre, capa.nombre),
        &mut inv.abstiene,
    );
    for efecto in &capa.efectos {
        match efecto.origen.as_str() {
            "tercero" => inv.abstiene.push(format!(
                "efecto de terceros «{}» ({}) en «{}»: parámetros conservados en el modelo, no se compone sin su plugin",
                efecto.nombre_display, efecto.match_name, capa.nombre
            )),
            "incluido" => inv.abstiene.push(format!(
                "efecto incluido «{}» ({}) en «{}»: parámetros conservados, sin equivalente componible declarado",
                efecto.nombre_display, efecto.match_name, capa.nombre
            )),
            _ if efecto.match_name == "ADBE Fill" => inv.transforma.push(format!(
                "efecto «{}» en «{}»: su color pasa a ser el relleno de la capa",
                efecto.nombre_display, capa.nombre
            )),
            _ => inv.abstiene.push(format!(
                "efecto «{}» ({}) en «{}»: parámetros conservados en el modelo, no se compone todavía",
                efecto.nombre_display, efecto.match_name, capa.nombre
            )),
        }
        if efecto.datos_secuencia_bytes > 0 {
            inv.abstiene.push(format!(
                "estado opaco de «{}» en «{}»: {} bytes del plugin no se interpretan ni se ejecutan",
                efecto.nombre_display, capa.nombre, efecto.datos_secuencia_bytes
            ));
        }
    }
    if let Some(texto) = &capa.texto {
        for doc in &texto.documentos {
            inv.conserva.push(format!(
                "texto «{}»: «{}» fuente {} tamaño {}",
                capa.nombre,
                doc.texto.replace('\n', " / "),
                doc.fuente.as_deref().unwrap_or("sin fuente"),
                doc.tamano.unwrap_or(0.0)
            ));
        }
        inv.abstiene.push(format!(
            "texto «{}»: conservado con fuente y estilo; no se compone como título sin la fuente entregada",
            capa.nombre
        ));
    }
    for forma in &capa.formas {
        inv.conserva.push(format!(
            "forma «{}» en «{}»: {}",
            forma.nombre,
            capa.nombre,
            match &forma.ruta {
                Some(r) => format!(
                    "ruta de {} vértices{}",
                    r.vertices.len(),
                    if r.cerrada { " cerrada" } else { " abierta" }
                ),
                None if forma.es_elipse => "elipse paramétrica".into(),
                None => "rectángulo paramétrico".into(),
            }
        ));
    }
    if let Some(camara) = &capa.camara {
        let opt = |v: Option<f64>| {
            v.map(|n| n.to_string())
                .unwrap_or_else(|| "por defecto AE (no guardado)".into())
        };
        inv.conserva.push(format!(
            "cámara «{}»: zoom {} foco {} apertura {}",
            capa.nombre,
            opt(camara.zoom),
            opt(camara.distancia_foco),
            opt(camara.apertura)
        ));
        inv.abstiene.push(format!(
            "cámara «{}»: conservada; la composición del panel es 2D y no la aplica",
            capa.nombre
        ));
    }
    for mascara in &capa.mascaras {
        inv.abstiene.push(format!(
            "máscara «{}» (modo {}) en «{}»: conservada en el modelo, no se aplica al componer",
            mascara.nombre, mascara.modo, capa.nombre
        ));
    }
    if capa.padre_id.is_some() {
        inv.abstiene.push(format!(
            "capa «{}»: su padre (id {}) no se aplica al componer; entra con su transformada local",
            capa.nombre,
            capa.padre_id.unwrap()
        ));
    }
    if capa.matte_tipo != 0 {
        inv.abstiene.push(format!(
            "capa «{}»: track matte tipo {} conservado, no aplicado al componer",
            capa.nombre, capa.matte_tipo
        ));
    }
    if capa.es_3d {
        inv.abstiene.push(format!(
            "capa «{}»: es 3D; entra proyectada en 2D con su transformada XY",
            capa.nombre
        ));
    }
    if !capa.habilitada {
        inv.abstiene.push(format!(
            "capa «{}»: está apagada en AE; se conserva y no se compone",
            capa.nombre
        ));
    }
    if blend_motion(&capa.blend).is_none() {
        inv.abstiene.push(format!(
            "capa «{}»: blend «{}» sin equivalente en el panel; la capa no se compone",
            capa.nombre, capa.blend
        ));
    }
}

fn inventario_items(items: &[ItemAe], inv: &mut Inventario) {
    for item in items {
        match item {
            ItemAe::Carpeta { nombre, hijos, .. } => {
                inv.conserva
                    .push(format!("carpeta «{nombre}» con {} items", hijos.len()));
                inventario_items(hijos, inv);
            }
            ItemAe::Composicion(comp) => {
                inv.conserva.push(format!(
                    "composición «{}»: {}×{} a {} fps, {} s, {} capas, renderer {}",
                    comp.nombre,
                    comp.ancho,
                    comp.alto,
                    comp.fps,
                    comp.duracion_s,
                    comp.capas.len(),
                    comp.renderer
                ));
                if (comp.fps - FPS_PANEL).abs() > 0.001 {
                    inv.transforma.push(format!(
                        "composición «{}»: {} fps → rejilla del panel de {} fps (tiempos en segundos conservados)",
                        comp.nombre, comp.fps, FPS_PANEL
                    ));
                }
                if comp.renderer != "ADBE Escher" && !comp.renderer.is_empty() {
                    inv.abstiene.push(format!(
                        "composición «{}»: renderer 3D «{}» no se aplica; entra en 2D",
                        comp.nombre, comp.renderer
                    ));
                }
                for capa in &comp.capas {
                    inventario_capa(comp, capa, inv);
                }
            }
            ItemAe::Footage(f) => {
                if f.es_solido {
                    inv.conserva.push(format!(
                        "sólido «{}»: {}×{} color {:?}",
                        f.nombre, f.ancho, f.alto, f.color_solido_rgb
                    ));
                } else {
                    inv.conserva.push(format!(
                        "footage «{}»: {}×{} {} s, ruta {}",
                        f.nombre,
                        f.ancho,
                        f.alto,
                        f.duracion_s,
                        f.ruta.as_deref().unwrap_or("sin ruta")
                    ));
                    inv.abstiene.push(format!(
                        "footage «{}»: el archivo no viaja dentro del .aep; entrégalo como medio y se enlaza por su ruta guardada{}",
                        f.nombre,
                        if f.falta { " (AE ya lo marcaba perdido)" } else { "" }
                    ));
                }
            }
        }
    }
}

fn acotar_inventario(inv: &mut Inventario) {
    for lista in [&mut inv.conserva, &mut inv.transforma, &mut inv.abstiene] {
        if lista.len() > 512 {
            let resto = lista.len() - 511;
            lista.truncate(511);
            lista.push(format!("… y {resto} entradas más del mismo inventario"));
        }
    }
}

/// Analiza un `.aep`: modelo tipado + inventario firmado, sin tocar
/// el journal.
pub fn analizar_aep(datos: &[u8]) -> Result<(ProyectoAe, Inventario)> {
    let proyecto = leer_aep(datos)?;
    let mut inv = Inventario::default();
    inv.conserva.push(format!(
        "proyecto AE versión de archivo {}.{}: {} items raíz, efectos usados {}",
        proyecto.version_archivo[0],
        proyecto.version_archivo[1],
        proyecto.items.len(),
        proyecto.efectos_usados.join(", ")
    ));
    inventario_items(&proyecto.items, &mut inv);
    if !proyecto.chunks_raiz_sin_interpretar.is_empty() {
        inv.abstiene.push(format!(
            "chunks de proyecto no interpretados ({}): estado de panel/cola de render, no afectan a las composiciones",
            proyecto.chunks_raiz_sin_interpretar.join(", ")
        ));
    }
    inv.transforma.push(
        "unidades: píxeles de composición → unidades de alto del panel; opacidad/escala fracción AE → fracción del panel; color AE → lineal"
            .into(),
    );
    acotar_inventario(&mut inv);
    Ok((proyecto, inv.firmar_publico()?))
}

/// Analiza un `.ffx`: preset tipado + inventario firmado.
pub fn analizar_ffx(datos: &[u8]) -> Result<(PresetAe, Inventario)> {
    let preset = leer_ffx(datos)?;
    let mut inv = Inventario::default();
    inv.conserva.push(format!(
        "preset .ffx: {} propiedades guardadas, base de tiempo {}",
        preset.entradas.len(),
        preset.base_tiempo
    ));
    for entrada in &preset.entradas {
        let ruta = entrada.ruta.join(" / ");
        inv.conserva.push(format!(
            "preset «{}» ({ruta}): {} claves",
            entrada.nombre,
            contar_claves(&entrada.propiedad)
        ));
        recoger_expresiones(
            &entrada.propiedad,
            &format!("preset «{}»", entrada.nombre),
            &mut inv.abstiene,
        );
        if let PropiedadAe::Efecto(e) = &entrada.propiedad {
            if e.origen == "tercero" {
                inv.abstiene.push(format!(
                    "efecto de terceros «{}» ({}) en el preset: parámetros conservados, no se compone sin su plugin",
                    e.nombre_display, e.match_name
                ));
            } else {
                inv.abstiene.push(format!(
                    "efecto «{}» ({}) en el preset: parámetros conservados, no se compone todavía",
                    e.nombre_display, e.match_name
                ));
            }
        }
    }
    inv.transforma.push(
        "preset sin capa destino: se aplica a una pieza de referencia del panel (posición supuesta en composición 1920×1080)"
            .into(),
    );
    acotar_inventario(&mut inv);
    Ok((preset, inv.firmar_publico()?))
}

// ------------------------------------------------------------------ QC
/// QC del modelo: ids únicos, fuentes existentes, claves ordenadas
/// y valores finitos. Devuelve los problemas nombrados.
pub fn qc_proyecto(proyecto: &ProyectoAe) -> Vec<String> {
    let mut problemas = Vec::new();
    let mut ids: BTreeMap<u32, String> = BTreeMap::new();
    fn registrar(
        ids: &mut BTreeMap<u32, String>,
        id: u32,
        nombre: &str,
        problemas: &mut Vec<String>,
    ) {
        if let Some(previo) = ids.insert(id, nombre.to_string()) {
            problemas.push(format!("id {id} repetido: «{previo}» y «{nombre}»"));
        }
    }
    fn qc_flujo(f: &FlujoAe, donde: &str, problemas: &mut Vec<String>) {
        if f.valor.iter().any(|v| !v.is_finite()) {
            problemas.push(format!("{donde}: valor no finito en «{}»", f.match_name));
        }
        for par in f.claves.windows(2) {
            if par[0].tiempo_s > par[1].tiempo_s {
                problemas.push(format!(
                    "{donde}: claves desordenadas en «{}»",
                    f.match_name
                ));
                break;
            }
        }
        if f.claves
            .iter()
            .any(|k| k.valor.iter().any(|v| !v.is_finite()))
        {
            problemas.push(format!("{donde}: clave no finita en «{}»", f.match_name));
        }
    }
    fn qc_propiedad(p: &PropiedadAe, donde: &str, problemas: &mut Vec<String>) {
        if let Some(f) = p.flujo() {
            qc_flujo(f, donde, problemas);
        }
        for h in p.hijos() {
            qc_propiedad(h, donde, problemas);
        }
        if let PropiedadAe::Efecto(e) = p {
            for param in &e.parametros {
                qc_propiedad(param, donde, problemas);
            }
        }
    }
    fn caminar(items: &[ItemAe], ids: &mut BTreeMap<u32, String>, problemas: &mut Vec<String>) {
        for item in items {
            registrar(ids, item.id(), item.nombre(), problemas);
            match item {
                ItemAe::Carpeta { hijos, .. } => caminar(hijos, ids, problemas),
                ItemAe::Composicion(comp) => {
                    if comp.ancho == 0 || comp.alto == 0 || comp.fps <= 0.0 {
                        problemas.push(format!(
                            "composición «{}» con tamaño o fps inválido",
                            comp.nombre
                        ));
                    }
                    for capa in &comp.capas {
                        registrar(ids, capa.id, &capa.nombre, problemas);
                        qc_propiedad(
                            &capa.propiedades,
                            &format!("«{}»/«{}»", comp.nombre, capa.nombre),
                            problemas,
                        );
                    }
                }
                ItemAe::Footage(_) => {}
            }
        }
    }
    caminar(&proyecto.items, &mut ids, &mut problemas);
    // Fuentes de capa existentes.
    fn fuentes(items: &[ItemAe], ids: &BTreeMap<u32, String>, problemas: &mut Vec<String>) {
        for item in items {
            match item {
                ItemAe::Carpeta { hijos, .. } => fuentes(hijos, ids, problemas),
                ItemAe::Composicion(comp) => {
                    for capa in &comp.capas {
                        if let Some(fuente) = capa.fuente_id
                            && !ids.contains_key(&fuente)
                        {
                            problemas.push(format!(
                                "capa «{}» cita una fuente inexistente (id {fuente})",
                                capa.nombre
                            ));
                        }
                    }
                }
                ItemAe::Footage(_) => {}
            }
        }
    }
    fuentes(&proyecto.items, &ids, &mut problemas);
    problemas
}

// ------------------------------------------------------------ conversión
/// Evalúa un flujo en tiempo de capa (hold/lineal/bezier temporal
/// con velocidad e influencia, como AE).
fn evaluar(f: &FlujoAe, t: f64, dim: usize) -> f64 {
    let valor_de = |v: &[f64]| v.get(dim).copied().unwrap_or(0.0);
    if f.claves.is_empty() {
        return valor_de(&f.valor);
    }
    if t <= f.claves[0].tiempo_s {
        return valor_de(&f.claves[0].valor);
    }
    let ultimo = f.claves.len() - 1;
    if t >= f.claves[ultimo].tiempo_s {
        return valor_de(&f.claves[ultimo].valor);
    }
    let i = f.claves.partition_point(|k| k.tiempo_s <= t) - 1;
    let (a, b) = (&f.claves[i], &f.claves[i + 1]);
    let (va, vb) = (valor_de(&a.valor), valor_de(&b.valor));
    if a.interp_salida == "hold" {
        return va;
    }
    let dt = b.tiempo_s - a.tiempo_s;
    if dt <= 0.0 {
        return vb;
    }
    let u = (t - a.tiempo_s) / dt;
    if a.interp_salida == "lineal" && b.interp_entrada == "lineal" {
        return va + (vb - va) * u;
    }
    // Bezier temporal: controles (t, v) con velocidad/influencia.
    let ease_dim = |v: &[f64]| {
        v.get(dim)
            .copied()
            .unwrap_or_else(|| v.first().copied().unwrap_or(0.0))
    };
    let io = ease_dim(&a.influencia_salida).clamp(0.0, 1.0);
    let ii = ease_dim(&b.influencia_entrada).clamp(0.0, 1.0);
    let so = if a.interp_salida == "lineal" {
        (vb - va) / dt
    } else {
        ease_dim(&a.velocidad_salida)
    };
    let si = if b.interp_entrada == "lineal" {
        (vb - va) / dt
    } else {
        ease_dim(&b.velocidad_entrada)
    };
    let io = if a.interp_salida == "lineal" {
        1.0 / 6.0
    } else {
        io
    };
    let ii = if b.interp_entrada == "lineal" {
        1.0 / 6.0
    } else {
        ii
    };
    let p = [
        (0.0, va),
        (io, va + dt * io * so),
        (1.0 - ii, vb - dt * ii * si),
        (1.0, vb),
    ];
    // Invertir x(u) por bisección (x monótona con influencias en [0,1]).
    let curva = |s: f64, c: [f64; 4]| {
        let r = 1.0 - s;
        3.0 * r * r * s * c[0] + 3.0 * r * s * s * c[1] + s * s * s * c[2] + 0.0 * c[3]
    };
    let _ = curva;
    let bez = |s: f64, v: [f64; 4]| {
        let r = 1.0 - s;
        r * r * r * v[0] + 3.0 * r * r * s * v[1] + 3.0 * r * s * s * v[2] + s * s * s * v[3]
    };
    let xs = [p[0].0, p[1].0, p[2].0, p[3].0];
    let ys = [p[0].1, p[1].1, p[2].1, p[3].1];
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.0;
        if bez(mid, xs) < u {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bez((lo + hi) / 2.0, ys)
}

fn flujo_de<'a>(capa: &'a CapaAe, match_name: &str) -> Option<&'a FlujoAe> {
    capa.propiedades.buscar(match_name).and_then(|p| p.flujo())
}

fn srgb_a_lineal(v: f64) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.04045 {
        (v / 12.92) as f32
    } else {
        ((v + 0.055) / 1.055).powf(2.4) as f32
    }
}

fn color_lineal_rgb(rgb: [f64; 3]) -> [f32; 3] {
    rgb.map(srgb_a_lineal)
}

struct ContextoComp<'a> {
    comp: &'a ComposicionAe,
    footage: &'a BTreeMap<u32, &'a FootageAe>,
    comps: &'a BTreeMap<u32, &'a ComposicionAe>,
}

fn aplanar_ruta(ruta: &RutaAe) -> Vec<[f64; 2]> {
    // Aplana cada segmento cúbico (vértice → siguiente) en 8 pasos.
    let n = ruta.vertices.len();
    let mut puntos = Vec::new();
    if n == 0 {
        return puntos;
    }
    let segmentos = if ruta.cerrada { n } else { n - 1 };
    for i in 0..segmentos {
        let a = ruta.vertices[i];
        let b = ruta.vertices[(i + 1) % n];
        let c1 = [
            a[0] + ruta.tangentes_salida[i][0],
            a[1] + ruta.tangentes_salida[i][1],
        ];
        let c2 = [
            b[0] + ruta.tangentes_entrada[(i + 1) % n][0],
            b[1] + ruta.tangentes_entrada[(i + 1) % n][1],
        ];
        for paso in 0..8 {
            let t = paso as f64 / 8.0;
            let r = 1.0 - t;
            puntos.push([
                r * r * r * a[0]
                    + 3.0 * r * r * t * c1[0]
                    + 3.0 * r * t * t * c2[0]
                    + t * t * t * b[0],
                r * r * r * a[1]
                    + 3.0 * r * r * t * c1[1]
                    + 3.0 * r * t * t * c2[1]
                    + t * t * t * b[1],
            ]);
        }
    }
    if !ruta.cerrada {
        puntos.push(ruta.vertices[n - 1]);
    }
    puntos
}

/// Convierte una capa componible a capa motion; `None` = se abstiene
/// (ya nombrado en el inventario).
fn convertir_capa(ctx: &ContextoComp, capa: &CapaAe) -> Option<motion::Layer> {
    if !capa.habilitada || capa.guia || capa.nulo || capa.ajuste {
        return None;
    }
    let blend = blend_motion(&capa.blend)?;
    let comp = ctx.comp;
    let alto = comp.alto.max(1) as f64;
    let dur_comp = (comp.duracion_s * FPS_PANEL).round() as u64;
    let estiramiento = capa.estiramiento_pct / 100.0;
    if estiramiento == 0.0 {
        return None;
    }
    let inicio_s = capa.inicio_s + capa.entrada_s * estiramiento;
    let fin_s = capa.inicio_s + capa.salida_s * estiramiento;
    let (inicio_s, fin_s) = if inicio_s <= fin_s {
        (inicio_s, fin_s)
    } else {
        (fin_s, inicio_s)
    };
    let start = (inicio_s * FPS_PANEL).round().clamp(0.0, dur_comp as f64) as u64;
    let end = (fin_s * FPS_PANEL).round().clamp(0.0, dur_comp as f64) as u64;
    if end <= start {
        return None;
    }
    // Fuente y pintura.
    let (forma, pintura, fuente_ancho, fuente_alto, centro_fuente) = if capa.tipo == "forma" {
        let forma = capa.formas.first()?;
        let relleno = forma.relleno_argb.map(|c| motion::Paint::Solid {
            rgb: color_lineal_rgb([c[1] / 255.0, c[2] / 255.0, c[3] / 255.0]),
        });
        if let Some(ruta) = &forma.ruta {
            let puntos = aplanar_ruta(ruta);
            if puntos.len() < 3 {
                return None;
            }
            let min_x = puntos.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
            let max_x = puntos
                .iter()
                .map(|p| p[0])
                .fold(f64::NEG_INFINITY, f64::max);
            let min_y = puntos.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
            let max_y = puntos
                .iter()
                .map(|p| p[1])
                .fold(f64::NEG_INFINITY, f64::max);
            let (w, h) = ((max_x - min_x).max(1.0), (max_y - min_y).max(1.0));
            let contorno: Vec<[f32; 2]> = puntos
                .iter()
                .map(|p| {
                    [
                        ((p[0] - min_x) / w - 0.5) as f32,
                        ((p[1] - min_y) / h - 0.5) as f32,
                    ]
                })
                .collect();
            let pintura = match (relleno, forma.trazo_argb, forma.trazo_ancho) {
                (Some(p), _, _) => p,
                (None, Some(c), _) => motion::Paint::Solid {
                    rgb: color_lineal_rgb([c[1] / 255.0, c[2] / 255.0, c[3] / 255.0]),
                },
                _ => return None,
            };
            let shape = if forma.relleno_argb.is_some() {
                motion::Shape::WindingPath {
                    contours: vec![contorno],
                }
            } else {
                motion::Shape::WindingStroke {
                    contours: vec![contorno],
                    width: (forma.trazo_ancho.unwrap_or(1.0) / alto) as f32,
                }
            };
            (
                shape,
                pintura,
                w,
                h,
                [(min_x + max_x) / 2.0, (min_y + max_y) / 2.0],
            )
        } else {
            let tamano = forma.tamano?;
            let centro = forma.centro.unwrap_or([0.0, 0.0]);
            let pintura = relleno?;
            (
                if forma.es_elipse {
                    motion::Shape::Ellipse
                } else {
                    motion::Shape::RoundedRect { radius: 0.0 }
                },
                pintura,
                tamano[0].max(1.0),
                tamano[1].max(1.0),
                centro,
            )
        }
    } else if capa.tipo == "av" {
        let fuente_id = capa.fuente_id?;
        if ctx.comps.contains_key(&fuente_id) {
            return None; // composición anidada: entra como su propia pieza
        }
        let footage = ctx.footage.get(&fuente_id)?;
        if !footage.es_solido {
            return None;
        }
        let rgb = footage.color_solido_rgb.unwrap_or([0.0; 3]);
        let w = if footage.ancho > 0 {
            footage.ancho as f64
        } else {
            comp.ancho as f64
        };
        let h = if footage.alto > 0 {
            footage.alto as f64
        } else {
            comp.alto as f64
        };
        (
            motion::Shape::RoundedRect { radius: 0.0 },
            motion::Paint::Solid {
                rgb: color_lineal_rgb(rgb),
            },
            w,
            h,
            [w / 2.0, h / 2.0],
        )
    } else {
        return None;
    };
    // Efecto Fill estático sustituye la pintura.
    let mut pintura = pintura;
    for efecto in &capa.efectos {
        if efecto.match_name == "ADBE Fill"
            && let Some(color) = efecto
                .parametros
                .iter()
                .find_map(|p| p.flujo())
                .filter(|f| f.dimensiones == 4 && f.valor.len() >= 4)
        {
            pintura = motion::Paint::Solid {
                rgb: color_lineal_rgb([
                    color.valor[1] / 255.0,
                    color.valor[2] / 255.0,
                    color.valor[3] / 255.0,
                ]),
            };
        }
    }
    // Transformada muestreada a la rejilla del panel.
    let posicion = flujo_de(capa, "ADBE Position");
    let posicion_x = flujo_de(capa, "ADBE Position_0");
    let posicion_y = flujo_de(capa, "ADBE Position_1");
    let ancla = flujo_de(capa, "ADBE Anchor Point");
    let escala = flujo_de(capa, "ADBE Scale");
    let rotacion = flujo_de(capa, "ADBE Rotate Z").or_else(|| flujo_de(capa, "ADBE Rotation"));
    let opacidad = flujo_de(capa, "ADBE Opacity");
    let animada = [
        posicion, posicion_x, posicion_y, ancla, escala, rotacion, opacidad,
    ]
    .into_iter()
    .flatten()
    .any(|f| !f.claves.is_empty());
    let muestrear = |frame: u64| -> [f64; 6] {
        // Tiempo de capa del cuadro (centro del cuadro del panel).
        let t_comp = (start + frame) as f64 / FPS_PANEL;
        let t_capa = (t_comp - capa.inicio_s) / estiramiento;
        let pos = match (posicion, posicion_x, posicion_y) {
            (Some(p), _, _) => [evaluar(p, t_capa, 0), evaluar(p, t_capa, 1)],
            (None, Some(px), Some(py)) => [evaluar(px, t_capa, 0), evaluar(py, t_capa, 0)],
            _ => [comp.ancho as f64 / 2.0, comp.alto as f64 / 2.0],
        };
        let anc = ancla
            .map(|a| [evaluar(a, t_capa, 0), evaluar(a, t_capa, 1)])
            .unwrap_or(centro_fuente);
        let esc = escala
            .map(|e| [evaluar(e, t_capa, 0), evaluar(e, t_capa, 1)])
            .unwrap_or([1.0, 1.0]);
        let rot = rotacion.map(|r| evaluar(r, t_capa, 0)).unwrap_or(0.0);
        let opa = opacidad.map(|o| evaluar(o, t_capa, 0)).unwrap_or(1.0);
        // Centro de la fuente en composición: posición del ancla más
        // el desplazamiento centro−ancla escalado (sin rotación del
        // desplazamiento: la rotación motion gira sobre el centro).
        let centro_x = pos[0] + (centro_fuente[0] - anc[0]) * esc[0];
        let centro_y = pos[1] + (centro_fuente[1] - anc[1]) * esc[1];
        [
            (centro_x - comp.ancho as f64 / 2.0) / alto,
            (centro_y - comp.alto as f64 / 2.0) / alto,
            (fuente_ancho * esc[0].abs() / alto).max(0.001),
            (fuente_alto * esc[1].abs() / alto).max(0.001),
            rot,
            opa.clamp(0.0, 1.0),
        ]
    };
    let dur = end - start;
    let escalares: [motion::Scalar; 6] = if animada {
        let muestras: Vec<[f64; 6]> = (0..dur).map(muestrear).collect();
        std::array::from_fn(|i| {
            motion::Scalar::Animated(
                muestras
                    .iter()
                    .enumerate()
                    .map(|(frame, m)| motion::Key {
                        frame: frame as u64,
                        value: m[i] as f32,
                        bezier: [0.0, 0.0, 1.0, 1.0],
                    })
                    .collect(),
            )
        })
    } else {
        let m = muestrear(0);
        std::array::from_fn(|i| motion::Scalar::Constant(m[i] as f32))
    };
    let [x, y, width, height, rotation, opacity] = escalares;
    Some(motion::Layer {
        id: format!("ae:{}:{}", comp.id, capa.id),
        start,
        end,
        shape: forma,
        paint: pintura,
        x,
        y,
        width,
        height,
        rotation,
        opacity,
        blend,
    })
}

fn recoger_items<'a>(
    items: &'a [ItemAe],
    comps: &mut Vec<&'a ComposicionAe>,
    footage: &mut BTreeMap<u32, &'a FootageAe>,
    comp_por_id: &mut BTreeMap<u32, &'a ComposicionAe>,
) {
    for item in items {
        match item {
            ItemAe::Carpeta { hijos, .. } => recoger_items(hijos, comps, footage, comp_por_id),
            ItemAe::Composicion(comp) => {
                comps.push(comp);
                comp_por_id.insert(comp.id, comp);
            }
            ItemAe::Footage(f) => {
                footage.insert(f.id, f);
            }
        }
    }
}

/// Operaciones del editor para importar un `.aep`: una plantilla
/// motion journalada por composición con capas componibles, solo
/// con el inventario firmado aprobado y QC limpio.
pub fn op_importar_aep(
    id_prefijo: &str,
    datos: &[u8],
    inventario_digest: &str,
    start: u64,
) -> Result<Vec<commands::Edit>> {
    let (proyecto, inv) = analizar_aep(datos)?;
    if inv.digest != inventario_digest {
        return Err(err(
            "Importar .aep: el inventario cambió desde la revisión; aprueba qué se conserva, transforma y abstiene antes de importar",
        ));
    }
    let problemas = qc_proyecto(&proyecto);
    if !problemas.is_empty() {
        return Err(err(format!(
            "Importar .aep: QC no limpio: {}",
            problemas.join("; ")
        )));
    }
    let mut comps = Vec::new();
    let mut footage = BTreeMap::new();
    let mut comp_por_id = BTreeMap::new();
    recoger_items(&proyecto.items, &mut comps, &mut footage, &mut comp_por_id);
    let mut ops = Vec::new();
    for comp in comps {
        let duracion = ((comp.duracion_s * FPS_PANEL).round() as u64).clamp(1, 3600);
        let ctx = ContextoComp {
            comp,
            footage: &footage,
            comps: &comp_por_id,
        };
        // AE lista de arriba abajo; motion compone en orden (la
        // última queda encima): se invierte.
        let capas: Vec<panel::CapaPlantilla> = comp
            .capas
            .iter()
            .rev()
            .filter_map(|capa| convertir_capa(&ctx, capa))
            .map(|capa| panel::CapaPlantilla {
                capa,
                expresion: None,
            })
            .collect();
        if capas.is_empty() {
            continue;
        }
        let plantilla = panel::Plantilla::nueva(
            format!("AE {}", comp.nombre).chars().take(80).collect(),
            duracion,
            capas,
        )?;
        ops.push(panel::op_plantilla(
            &format!("{id_prefijo}:{}", comp.id),
            &panel::InstanciaPlantilla { start, plantilla },
        )?);
    }
    if ops.is_empty() {
        return Err(err(
            "Importar .aep: ninguna composición tiene capas componibles (sólidos o formas); el modelo y el inventario nombran qué se abstiene",
        ));
    }
    Ok(ops)
}

/// Operación del editor para importar un `.ffx`: plantilla motion
/// con la transformada guardada sobre una pieza de referencia.
pub fn op_importar_ffx(
    id: &str,
    datos: &[u8],
    inventario_digest: &str,
    start: u64,
) -> Result<commands::Edit> {
    let (preset, inv) = analizar_ffx(datos)?;
    if inv.digest != inventario_digest {
        return Err(err(
            "Importar .ffx: el inventario cambió desde la revisión; aprueba qué se conserva, transforma y abstiene antes de importar",
        ));
    }
    let buscar = |match_name: &str| -> Option<&FlujoAe> {
        preset
            .entradas
            .iter()
            .find(|e| e.ruta.last().map(|r| r.as_str()) == Some(match_name))
            .and_then(|e| e.propiedad.flujo())
    };
    let posicion = buscar("ADBE Position");
    let escala = buscar("ADBE Scale");
    let rotacion = buscar("ADBE Rotate Z").or_else(|| buscar("ADBE Rotation"));
    let opacidad = buscar("ADBE Opacity");
    let fin_claves = preset
        .entradas
        .iter()
        .flat_map(|e| {
            let mut tiempos = Vec::new();
            fn tiempos_de(p: &PropiedadAe, salida: &mut Vec<f64>) {
                if let Some(f) = p.flujo() {
                    salida.extend(f.claves.iter().map(|k| k.tiempo_s));
                }
                for h in p.hijos() {
                    tiempos_de(h, salida);
                }
            }
            tiempos_de(&e.propiedad, &mut tiempos);
            tiempos
        })
        .fold(0.0f64, f64::max);
    let duracion = if fin_claves > 0.0 {
        ((fin_claves * FPS_PANEL).ceil() as u64 + 1).clamp(1, 3600)
    } else {
        90
    };
    // Composición supuesta 1920×1080 (declarado en el inventario).
    let muestrear = |frame: u64| -> [f64; 6] {
        let t = frame as f64 / FPS_PANEL;
        let pos = posicion
            .map(|p| [evaluar(p, t, 0), evaluar(p, t, 1)])
            .unwrap_or([960.0, 540.0]);
        let esc = escala
            .map(|e| [evaluar(e, t, 0), evaluar(e, t, 1)])
            .unwrap_or([1.0, 1.0]);
        [
            (pos[0] - 960.0) / 1080.0,
            (pos[1] - 540.0) / 1080.0,
            (0.8 * esc[0].abs()).max(0.001),
            (0.45 * esc[1].abs()).max(0.001),
            rotacion.map(|r| evaluar(r, t, 0)).unwrap_or(0.0),
            opacidad
                .map(|o| evaluar(o, t, 0))
                .unwrap_or(1.0)
                .clamp(0.0, 1.0),
        ]
    };
    let animada = [posicion, escala, rotacion, opacidad]
        .into_iter()
        .flatten()
        .any(|f| !f.claves.is_empty());
    let escalares: [motion::Scalar; 6] = if animada {
        let muestras: Vec<[f64; 6]> = (0..duracion).map(muestrear).collect();
        std::array::from_fn(|i| {
            motion::Scalar::Animated(
                muestras
                    .iter()
                    .enumerate()
                    .map(|(frame, m)| motion::Key {
                        frame: frame as u64,
                        value: m[i] as f32,
                        bezier: [0.0, 0.0, 1.0, 1.0],
                    })
                    .collect(),
            )
        })
    } else {
        let m = muestrear(0);
        std::array::from_fn(|i| motion::Scalar::Constant(m[i] as f32))
    };
    let [x, y, width, height, rotation, opacity] = escalares;
    let capa = motion::Layer {
        id: format!("ffx:{id}"),
        start: 0,
        end: duracion,
        shape: motion::Shape::RoundedRect { radius: 0.05 },
        paint: motion::Paint::Solid {
            rgb: [1.0, 1.0, 1.0],
        },
        x,
        y,
        width,
        height,
        rotation,
        opacity,
        blend: motion::Blend::Normal,
    };
    let plantilla = panel::Plantilla::nueva(
        "Preset AE".into(),
        duracion,
        vec![panel::CapaPlantilla {
            capa,
            expresion: None,
        }],
    )?;
    panel::op_plantilla(id, &panel::InstanciaPlantilla { start, plantilla })
}

#[cfg(test)]
mod tests_expresiones_ae {
    use super::clasificar_expresion_ae;

    #[test]
    fn clasificacion_nombra_el_motivo_concreto() {
        // Subconjunto aritmético: abstención por semántica, no genérica.
        let m = clasificar_expresion_ae("0.5 + 0.5*sin(pi*tiempo)", true);
        assert!(m.contains("subconjunto aritmético"), "{m}");
        // Referencias a otras propiedades: nombradas.
        let m = clasificar_expresion_ae("titulo.x * 2", true);
        assert!(m.contains("titulo.x"), "{m}");
        // JS de AE fuera del subconjunto: error nombrado con posición.
        let m = clasificar_expresion_ae("wiggle(2, 30); value", true);
        assert!(m.contains("fuera del subconjunto"), "{m}");
        // Desactivada en el origen: se dice.
        let m = clasificar_expresion_ae("value", false);
        assert!(m.contains("desactivada"), "{m}");
    }
}
