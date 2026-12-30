//! Formas sin perder tiempo (paquete 5): la forma que no existe se
//! crea en el editor, sin salir a modelar a otro programa.
//!
//! - Biblioteca procedural de primitivas y formas (cápsula, pirámide,
//!   prisma, estrella, corazón, flecha, engranaje, cubo redondeado…)
//!   con parámetros y variación determinista por semilla.
//! - Modelado rápido desde silueta: contorno dibujado → extrusión con
//!   bisel, triangulación por recorte de orejas propia.
//! - Modelado rápido desde foto, determinista y sin IA: máscara por
//!   alfa o por distancia al fondo de las esquinas → contorno por
//!   marching squares → simplificación Douglas-Peucker → extrusión;
//!   o relieve por luminancia como campo de alturas.
//! - Plantillas compartibles firmadas por digest SHA-256: lo que se
//!   comparte es lo que se instancia; archivo alterado, abstención.
//!
//! Todo genera `scene3d::Geometria::Malla` con normales y UV propias
//! y entra por la misma escena 3D journalada (preview = entrega,
//! undo exacto). Inventario conserva/transforma/abstiene por forma:
//! nada se pierde en silencio.

use crate::scene3d::Geometria;
use douno_core::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Parámetros de una forma de biblioteca, en milésimas.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ParametrosForma {
    /// Tamaño [ancho, alto, profundidad] en milésimas de unidad.
    pub tamano_milli: [i32; 3],
    /// Detalle: segmentos/anillos según la forma (3..128).
    pub detalle: u16,
    /// Variación procedural determinista (rugosidad), 0..500.
    pub variacion_milli: u16,
    pub semilla: u32,
}

impl Default for ParametrosForma {
    fn default() -> Self {
        Self {
            tamano_milli: [1000, 1000, 1000],
            detalle: 32,
            variacion_milli: 0,
            semilla: 1,
        }
    }
}

/// Origen de una forma rápida. El payload viaja en el journal: la
/// geometría se regenera determinista al componer, no se hornea.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "origen", rename_all = "snake_case", deny_unknown_fields)]
pub enum FormaSpec {
    Biblioteca {
        nombre: String,
        #[serde(default)]
        parametros: ParametrosForma,
    },
    /// Contorno cerrado en milésimas del cuadro [-500..500] centrado.
    Silueta {
        contorno_milli: Vec<[i32; 2]>,
        profundidad_milli: i32,
        bisel_milli: u16,
    },
    /// Foto → silueta extruida. La máscara viaja como carreras RLE
    /// (inicio, longitud) sobre ancho×alto: autocontenida y acotada.
    FotoSilueta {
        ancho: u16,
        alto: u16,
        carreras: Vec<[u32; 2]>,
        profundidad_milli: i32,
        bisel_milli: u16,
        /// Simplificación del contorno en milésimas.
        simplifica_milli: u16,
    },
    /// Foto → relieve: campo de alturas por luminancia (muestras
    /// 0..255 en rejilla cols×rows ya reducida determinista).
    FotoRelieve {
        cols: u16,
        rows: u16,
        alturas: Vec<u8>,
        profundidad_milli: i32,
    },
    /// Malla importada (OBJ/glTF/.blend ya convertida con inventario
    /// por interop): posiciones/normales/UV/índices horneados en el
    /// journal como en `scene3d`, con su origen declarado.
    Importada {
        fuente: String,
        posiciones_milli: Vec<[i32; 3]>,
        indices: Vec<[u32; 3]>,
    },
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct FormaCatalogo {
    pub nombre: &'static str,
    pub etiqueta: &'static str,
    pub descripcion: &'static str,
}

pub const CATALOGO_FORMAS: &[FormaCatalogo] = &[
    FormaCatalogo {
        nombre: "cubo_redondeado",
        etiqueta: "Cubo redondeado",
        descripcion: "caja con esquinas suaves para producto y tarjetas 3D",
    },
    FormaCatalogo {
        nombre: "esfera",
        etiqueta: "Esfera",
        descripcion: "esfera subdividida con variación opcional",
    },
    FormaCatalogo {
        nombre: "capsula",
        etiqueta: "Cápsula",
        descripcion: "cilindro con tapas esféricas",
    },
    FormaCatalogo {
        nombre: "cilindro",
        etiqueta: "Cilindro",
        descripcion: "cilindro con tapas",
    },
    FormaCatalogo {
        nombre: "cono",
        etiqueta: "Cono",
        descripcion: "cono con tapa",
    },
    FormaCatalogo {
        nombre: "toro",
        etiqueta: "Toro",
        descripcion: "anillo toroidal",
    },
    FormaCatalogo {
        nombre: "piramide",
        etiqueta: "Pirámide",
        descripcion: "pirámide de base poligonal (detalle = lados)",
    },
    FormaCatalogo {
        nombre: "prisma",
        etiqueta: "Prisma",
        descripcion: "prisma triangular extruido",
    },
    FormaCatalogo {
        nombre: "estrella",
        etiqueta: "Estrella",
        descripcion: "estrella extruida con bisel (detalle = puntas)",
    },
    FormaCatalogo {
        nombre: "corazon",
        etiqueta: "Corazón",
        descripcion: "corazón extruido con bisel",
    },
    FormaCatalogo {
        nombre: "flecha",
        etiqueta: "Flecha",
        descripcion: "flecha extruida con bisel",
    },
    FormaCatalogo {
        nombre: "engranaje",
        etiqueta: "Engranaje",
        descripcion: "engranaje extruido (detalle = dientes)",
    },
    FormaCatalogo {
        nombre: "gota",
        etiqueta: "Gota",
        descripcion: "gota de revolución",
    },
    FormaCatalogo {
        nombre: "helice",
        etiqueta: "Hélice",
        descripcion: "superficie helicoidal extruida en espiral",
    },
];

fn err(m: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    m.into().into()
}

impl FormaSpec {
    pub fn validar(&self) -> Result<()> {
        match self {
            Self::Biblioteca { nombre, parametros } => {
                if !CATALOGO_FORMAS.iter().any(|f| f.nombre == nombre) {
                    return Err(err(format!(
                        "Forma: «{nombre}» no está en la biblioteca ({} formas: {})",
                        CATALOGO_FORMAS.len(),
                        CATALOGO_FORMAS
                            .iter()
                            .map(|f| f.nombre)
                            .collect::<Vec<_>>()
                            .join(", ")
                    )));
                }
                if parametros
                    .tamano_milli
                    .iter()
                    .any(|v| !(10..=20000).contains(v))
                    || !(3..=128).contains(&parametros.detalle)
                    || parametros.variacion_milli > 500
                {
                    return Err(err("Forma: parámetros de biblioteca fuera de cotas"));
                }
            }
            Self::Silueta {
                contorno_milli,
                profundidad_milli,
                bisel_milli,
            } => {
                validar_contorno(contorno_milli)?;
                if !(10..=5000).contains(profundidad_milli) || *bisel_milli > 400 {
                    return Err(err("Forma: profundidad/bisel de silueta fuera de cotas"));
                }
            }
            Self::FotoSilueta {
                ancho,
                alto,
                carreras,
                profundidad_milli,
                bisel_milli,
                simplifica_milli,
            } => {
                if !(8..=512).contains(ancho)
                    || !(8..=512).contains(alto)
                    || carreras.is_empty()
                    || carreras.len() > 65536
                    || !(10..=5000).contains(profundidad_milli)
                    || *bisel_milli > 400
                    || *simplifica_milli > 200
                {
                    return Err(err("Forma: foto-silueta fuera de cotas"));
                }
                let total = *ancho as u32 * *alto as u32;
                let mut previo = 0u32;
                for [inicio, len] in carreras {
                    if *len == 0 || inicio + len > total || *inicio < previo {
                        return Err(err("Forma: carreras de máscara inválidas"));
                    }
                    previo = inicio + len;
                }
            }
            Self::FotoRelieve {
                cols,
                rows,
                alturas,
                profundidad_milli,
            } => {
                if !(2..=128).contains(cols)
                    || !(2..=128).contains(rows)
                    || alturas.len() != *cols as usize * *rows as usize
                    || !(10..=5000).contains(profundidad_milli)
                {
                    return Err(err("Forma: foto-relieve fuera de cotas"));
                }
            }
            Self::Importada {
                fuente,
                posiciones_milli,
                indices,
            } => {
                if fuente.trim().is_empty()
                    || fuente.chars().count() > 128
                    || posiciones_milli.len() < 3
                    || posiciones_milli.len() > 200_000
                    || indices.is_empty()
                    || indices.len() > 400_000
                    || posiciones_milli
                        .iter()
                        .flatten()
                        .any(|v| !(-1_000_000..=1_000_000).contains(v))
                    || indices
                        .iter()
                        .flatten()
                        .any(|i| *i as usize >= posiciones_milli.len())
                {
                    return Err(err("Forma: malla importada fuera de cotas"));
                }
            }
        }
        Ok(())
    }

    /// Genera la geometría y el inventario (conserva/transforma/
    /// abstiene) de esta forma. Determinista.
    pub fn generar(&self) -> Result<(Geometria, InventarioForma)> {
        self.validar()?;
        match self {
            Self::Biblioteca { nombre, parametros } => {
                let g = forma_biblioteca(nombre, parametros)?;
                Ok((
                    g,
                    InventarioForma {
                        conserva: vec![format!(
                            "forma «{nombre}» de la biblioteca procedural con sus parámetros"
                        )],
                        transforma: vec![
                            "parámetros en milésimas regenerados deterministas al componer; la variación por semilla desplaza vértices sobre su normal".into(),
                        ],
                        abstiene: vec![],
                    },
                ))
            }
            Self::Silueta {
                contorno_milli,
                profundidad_milli,
                bisel_milli,
            } => {
                let contorno: Vec<[f64; 2]> = contorno_milli
                    .iter()
                    .map(|p| [p[0] as f64 / 1000., p[1] as f64 / 1000.])
                    .collect();
                let g = extruir(&contorno, *profundidad_milli as f64 / 1000., *bisel_milli)?;
                Ok((
                    g,
                    InventarioForma {
                        conserva: vec![format!(
                            "silueta de {} vértices tal cual se dibujó",
                            contorno_milli.len()
                        )],
                        transforma: vec![format!(
                            "extrusión de {profundidad_milli}/1000 con bisel {bisel_milli}/1000; normales y UV planares generadas"
                        )],
                        abstiene: vec![
                            "la silueta es plana: sin foto ni segunda vista no se inventa volumen interior".into(),
                        ],
                    },
                ))
            }
            Self::FotoSilueta {
                ancho,
                alto,
                carreras,
                profundidad_milli,
                bisel_milli,
                simplifica_milli,
            } => {
                let mascara = mascara_de_carreras(*ancho, *alto, carreras);
                let contorno_px = contorno_marching_squares(&mascara, *ancho, *alto)?;
                let simplificado = simplificar(
                    &contorno_px,
                    *simplifica_milli as f64 / 1000. * (*ancho).max(*alto) as f64,
                );
                if simplificado.len() < 3 {
                    return Err(err(
                        "Forma: la silueta de la foto se simplifica a nada; baja la simplificación o elige otra foto",
                    ));
                }
                // Normaliza a [-0.5,0.5] conservando aspecto, Y hacia arriba.
                let (w, h) = (*ancho as f64, *alto as f64);
                let escala = 1. / w.max(h);
                let contorno: Vec<[f64; 2]> = simplificado
                    .iter()
                    .map(|p| [(p[0] - w / 2.) * escala, (h / 2. - p[1]) * escala])
                    .collect();
                let g = extruir(&contorno, *profundidad_milli as f64 / 1000., *bisel_milli)?;
                Ok((
                    g,
                    InventarioForma {
                        conserva: vec![format!(
                            "silueta medida de la foto ({} vértices tras simplificar de {})",
                            contorno.len(),
                            contorno_px.len()
                        )],
                        transforma: vec![
                            "máscara determinista sin IA (alfa o distancia al fondo), contorno marching-squares y extrusión con bisel".into(),
                        ],
                        abstiene: vec![
                            "solo el contorno exterior mayor: huecos y piezas separadas no entran; la foto no da la cara trasera".into(),
                        ],
                    },
                ))
            }
            Self::FotoRelieve {
                cols,
                rows,
                alturas,
                profundidad_milli,
            } => {
                let g = relieve(*cols, *rows, alturas, *profundidad_milli as f64 / 1000.);
                Ok((
                    g,
                    InventarioForma {
                        conserva: vec![format!(
                            "relieve por luminancia en rejilla {cols}×{rows}"
                        )],
                        transforma: vec![
                            "luminancia → altura determinista; la rejilla ya viene reducida de la foto".into(),
                        ],
                        abstiene: vec![
                            "el relieve no separa sujeto de fondo: todo el cuadro es superficie".into(),
                        ],
                    },
                ))
            }
            Self::Importada {
                fuente,
                posiciones_milli,
                indices,
            } => {
                let posiciones: Vec<[f64; 3]> = posiciones_milli
                    .iter()
                    .map(|p| p.map(|v| v as f64 / 1000.))
                    .collect();
                let normales = normales_de_malla(&posiciones, indices);
                let uv = uv_planar(&posiciones);
                Ok((
                    Geometria::Malla {
                        posiciones,
                        normales,
                        uv,
                        indices: indices.clone(),
                    },
                    InventarioForma {
                        conserva: vec![format!(
                            "malla importada de {fuente}: {} vértices, {} triángulos",
                            posiciones_milli.len(),
                            indices.len()
                        )],
                        transforma: vec![
                            "posiciones en milésimas en el journal; normales recalculadas por área y UV planar si el origen no las traía".into(),
                        ],
                        abstiene: vec![],
                    },
                ))
            }
        }
    }

    pub fn etiqueta(&self) -> String {
        match self {
            Self::Biblioteca { nombre, .. } => CATALOGO_FORMAS
                .iter()
                .find(|f| f.nombre == nombre)
                .map(|f| f.etiqueta.to_string())
                .unwrap_or_else(|| nombre.clone()),
            Self::Silueta { .. } => "Forma desde silueta".into(),
            Self::FotoSilueta { .. } => "Forma desde foto (silueta)".into(),
            Self::FotoRelieve { .. } => "Relieve desde foto".into(),
            Self::Importada { fuente, .. } => format!("Modelo importado ({fuente})"),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct InventarioForma {
    pub conserva: Vec<String>,
    pub transforma: Vec<String>,
    pub abstiene: Vec<String>,
}

fn validar_contorno(c: &[[i32; 2]]) -> Result<()> {
    if !(3..=512).contains(&c.len()) || c.iter().flatten().any(|v| !(-2000..=2000).contains(v)) {
        return Err(err("Forma: contorno fuera de cotas (3..512 vértices)"));
    }
    // Autointersección primero: un lazo tiene área neta ~0 y el
    // motivo útil es el cruce, no la degeneración.
    let seg = |a: [i32; 2], b: [i32; 2], c: [i32; 2], d: [i32; 2]| {
        let cruz = |o: [i32; 2], p: [i32; 2], q: [i32; 2]| {
            (p[0] - o[0]) as i64 * (q[1] - o[1]) as i64
                - (p[1] - o[1]) as i64 * (q[0] - o[0]) as i64
        };
        cruz(a, b, c).signum() != cruz(a, b, d).signum()
            && cruz(c, d, a).signum() != cruz(c, d, b).signum()
    };
    for i in 0..c.len() {
        for j in i + 2..c.len() {
            if i == 0 && j == c.len() - 1 {
                continue;
            }
            if seg(c[i], c[(i + 1) % c.len()], c[j], c[(j + 1) % c.len()]) {
                return Err(err(format!(
                    "Forma: la silueta se cruza consigo misma entre los vértices {i} y {j}; redibújala sin cruces"
                )));
            }
        }
    }
    let mut area = 0f64;
    for i in 0..c.len() {
        let p = c[i];
        let q = c[(i + 1) % c.len()];
        area += p[0] as f64 * q[1] as f64 - q[0] as f64 * p[1] as f64;
    }
    if area.abs() < 200. {
        return Err(err("Forma: silueta degenerada (área casi cero)"));
    }
    Ok(())
}

// ------------------------------------------------------------ malla base
struct Constructor {
    posiciones: Vec<[f64; 3]>,
    indices: Vec<[u32; 3]>,
}
impl Constructor {
    fn nuevo() -> Self {
        Self {
            posiciones: vec![],
            indices: vec![],
        }
    }
    fn vertice(&mut self, p: [f64; 3]) -> u32 {
        self.posiciones.push(p);
        self.posiciones.len() as u32 - 1
    }
    fn tri(&mut self, a: u32, b: u32, c: u32) {
        self.indices.push([a, b, c]);
    }
    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.tri(a, b, c);
        self.tri(a, c, d);
    }
    fn terminar(self) -> Geometria {
        let normales = normales_de_malla(&self.posiciones, &self.indices);
        let uv = uv_planar(&self.posiciones);
        Geometria::Malla {
            posiciones: self.posiciones,
            normales,
            uv,
            indices: self.indices,
        }
    }
}

pub fn normales_de_malla(pos: &[[f64; 3]], indices: &[[u32; 3]]) -> Vec<[f64; 3]> {
    let mut n = vec![[0f64; 3]; pos.len()];
    for t in indices {
        let (a, b, c) = (pos[t[0] as usize], pos[t[1] as usize], pos[t[2] as usize]);
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cruz = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        for i in t {
            for k in 0..3 {
                n[*i as usize][k] += cruz[k];
            }
        }
    }
    for v in &mut n {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if l > 0. {
            *v = [v[0] / l, v[1] / l, v[2] / l];
        } else {
            *v = [0., 1., 0.];
        }
    }
    n
}

fn uv_planar(pos: &[[f64; 3]]) -> Vec<[f64; 2]> {
    if pos.is_empty() {
        return vec![];
    }
    let (mut min, mut max) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in pos {
        for k in 0..2 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    pos.iter()
        .map(|p| {
            [
                if max[0] > min[0] {
                    (p[0] - min[0]) / (max[0] - min[0])
                } else {
                    0.
                },
                if max[1] > min[1] {
                    (p[1] - min[1]) / (max[1] - min[1])
                } else {
                    0.
                },
            ]
        })
        .collect()
}

fn hash_semilla(semilla: u32, i: usize) -> f64 {
    let mut n = semilla ^ (i as u32).wrapping_mul(0x9e3779b9);
    n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
    n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
    ((n ^ (n >> 16)) as f64 / u32::MAX as f64) * 2. - 1.
}

fn aplicar_variacion(g: Geometria, variacion_milli: u16, semilla: u32) -> Geometria {
    if variacion_milli == 0 {
        return g;
    }
    let Geometria::Malla {
        mut posiciones,
        normales,
        uv,
        indices,
    } = g
    else {
        return g;
    };
    let amp = variacion_milli as f64 / 1000. * 0.1;
    for (i, p) in posiciones.iter_mut().enumerate() {
        let d = hash_semilla(semilla, i) * amp;
        for k in 0..3 {
            p[k] += normales[i][k] * d;
        }
    }
    let normales = normales_de_malla(&posiciones, &indices);
    Geometria::Malla {
        posiciones,
        normales,
        uv,
        indices,
    }
}

// ------------------------------------------------------- biblioteca
fn forma_biblioteca(nombre: &str, par: &ParametrosForma) -> Result<Geometria> {
    let t = par.tamano_milli.map(|v| v as f64 / 1000.);
    let detalle = par.detalle as usize;
    let g = match nombre {
        "esfera" => revolucion(detalle, detalle / 2 + 2, |u| {
            let a = u * std::f64::consts::PI;
            [a.sin() * t[0] / 2., a.cos() * t[1] / 2.]
        }),
        "capsula" => revolucion(detalle, detalle, |u| {
            // Perfil cápsula: hemisferio + cilindro + hemisferio.
            let r = t[0] / 2.;
            let mitad_cil = (t[1] / 2. - r).max(0.);
            let y = (0.5 - u) * t[1];
            let radio = if y.abs() <= mitad_cil {
                r
            } else {
                let d = y.abs() - mitad_cil;
                (r * r - d * d).max(0.).sqrt()
            };
            [radio, y]
        }),
        "gota" => revolucion(detalle, detalle, |u| {
            let a = u * std::f64::consts::PI;
            let radio = a.sin() * (1. - 0.55 * u) * t[0] / 2.;
            [radio.max(0.001), (0.5 - u) * t[1]]
        }),
        "cilindro" => {
            let mut c = Constructor::nuevo();
            anillo_con_tapas(&mut c, detalle, t[0] / 2., t[0] / 2., t[1]);
            c.terminar()
        }
        "cono" => {
            let mut c = Constructor::nuevo();
            anillo_con_tapas(&mut c, detalle, 0.001, t[0] / 2., t[1]);
            c.terminar()
        }
        "toro" => {
            let mayor = t[0] / 2.;
            let menor = (t[1] / 4.).min(mayor * 0.9);
            let mut c = Constructor::nuevo();
            let anillos = detalle;
            let tubos = (detalle / 2).max(6);
            let mut ids = Vec::new();
            for i in 0..anillos {
                let a = i as f64 / anillos as f64 * std::f64::consts::TAU;
                let mut fila = Vec::new();
                for j in 0..tubos {
                    let b = j as f64 / tubos as f64 * std::f64::consts::TAU;
                    let r = mayor + menor * b.cos();
                    fila.push(c.vertice([r * a.cos(), menor * b.sin(), r * a.sin()]));
                }
                ids.push(fila);
            }
            for i in 0..anillos {
                for j in 0..tubos {
                    c.quad(
                        ids[i][j],
                        ids[(i + 1) % anillos][j],
                        ids[(i + 1) % anillos][(j + 1) % tubos],
                        ids[i][(j + 1) % tubos],
                    );
                }
            }
            c.terminar()
        }
        "cubo_redondeado" => cubo_redondeado(t, detalle.clamp(2, 24)),
        "piramide" => {
            let lados = detalle.clamp(3, 64);
            let mut c = Constructor::nuevo();
            let base: Vec<u32> = (0..lados)
                .map(|i| {
                    let a = i as f64 / lados as f64 * std::f64::consts::TAU;
                    c.vertice([a.cos() * t[0] / 2., -t[1] / 2., a.sin() * t[2] / 2.])
                })
                .collect();
            let punta = c.vertice([0., t[1] / 2., 0.]);
            let centro = c.vertice([0., -t[1] / 2., 0.]);
            for i in 0..lados {
                c.tri(base[i], base[(i + 1) % lados], punta);
                c.tri(base[(i + 1) % lados], base[i], centro);
            }
            c.terminar()
        }
        "prisma" => extruir(
            &[
                [-t[0] / 2., -t[1] / 2.],
                [t[0] / 2., -t[1] / 2.],
                [0., t[1] / 2.],
            ],
            t[2],
            0,
        )?,
        "estrella" => {
            let puntas = detalle.clamp(3, 32);
            let mut contorno = Vec::new();
            for i in 0..puntas * 2 {
                let a = i as f64 / (puntas * 2) as f64 * std::f64::consts::TAU
                    + std::f64::consts::FRAC_PI_2;
                let r = if i % 2 == 0 { 0.5 } else { 0.22 };
                contorno.push([a.cos() * r * t[0], a.sin() * r * t[1]]);
            }
            extruir(&contorno, t[2], 60)?
        }
        "corazon" => {
            let mut contorno = Vec::new();
            for i in 0..64 {
                let a = i as f64 / 64. * std::f64::consts::TAU;
                // Curva paramétrica clásica del corazón.
                let x = 16. * a.sin().powi(3);
                let y = 13. * a.cos() - 5. * (2. * a).cos() - 2. * (3. * a).cos() - (4. * a).cos();
                contorno.push([x / 34. * t[0], y / 34. * t[1]]);
            }
            extruir(&contorno, t[2], 80)?
        }
        "flecha" => {
            let (w, h) = (t[0] / 2., t[1] / 2.);
            let contorno = [
                [-w, -h * 0.35],
                [w * 0.2, -h * 0.35],
                [w * 0.2, -h],
                [w, 0.],
                [w * 0.2, h],
                [w * 0.2, h * 0.35],
                [-w, h * 0.35],
            ];
            extruir(&contorno, t[2], 40)?
        }
        "engranaje" => {
            let dientes = detalle.clamp(4, 48);
            let mut contorno = Vec::new();
            for i in 0..dientes {
                let paso = std::f64::consts::TAU / dientes as f64;
                for (fraccion, r) in [
                    (0., 0.42),
                    (0.25, 0.42),
                    (0.35, 0.5),
                    (0.65, 0.5),
                    (0.75, 0.42),
                ] {
                    let a = i as f64 * paso + fraccion * paso;
                    contorno.push([a.cos() * r * t[0], a.sin() * r * t[1]]);
                }
            }
            extruir(&contorno, t[2], 30)?
        }
        "helice" => {
            let vueltas = 3;
            let pasos = detalle.clamp(12, 128) * vueltas;
            let mut c = Constructor::nuevo();
            let mut ids = Vec::new();
            for i in 0..=pasos {
                let u = i as f64 / pasos as f64;
                let a = u * vueltas as f64 * std::f64::consts::TAU;
                let y = (u - 0.5) * t[1];
                let (dirx, dirz) = (a.cos(), a.sin());
                let interior = c.vertice([dirx * t[0] * 0.12, y, dirz * t[2] * 0.12]);
                let exterior = c.vertice([dirx * t[0] / 2., y, dirz * t[2] / 2.]);
                ids.push((interior, exterior));
            }
            for i in 0..pasos {
                c.quad(ids[i].0, ids[i].1, ids[i + 1].1, ids[i + 1].0);
                // Cara trasera para que se vea por ambos lados.
                c.quad(ids[i].1, ids[i].0, ids[i + 1].0, ids[i + 1].1);
            }
            c.terminar()
        }
        _ => return Err(err(format!("Forma: «{nombre}» no está en la biblioteca"))),
    };
    // Escala Z de las de revolución/anillo a la profundidad pedida.
    let g = escalar_z(g, t);
    Ok(aplicar_variacion(g, par.variacion_milli, par.semilla))
}

fn escalar_z(g: Geometria, t: [f64; 3]) -> Geometria {
    let Geometria::Malla {
        mut posiciones,
        uv,
        indices,
        ..
    } = g
    else {
        return g;
    };
    if t[0] > 0. && (t[2] - t[0]).abs() > 1e-9 {
        let f = t[2] / t[0];
        for p in &mut posiciones {
            p[2] *= f;
        }
    }
    let normales = normales_de_malla(&posiciones, &indices);
    Geometria::Malla {
        posiciones,
        normales,
        uv,
        indices,
    }
}

/// Superficie de revolución: perfil (radio, y) para u en 0..1.
fn revolucion(segmentos: usize, anillos: usize, perfil: impl Fn(f64) -> [f64; 2]) -> Geometria {
    let mut c = Constructor::nuevo();
    let mut ids = Vec::new();
    for j in 0..=anillos {
        let [radio, y] = perfil(j as f64 / anillos as f64);
        let mut fila = Vec::new();
        for i in 0..segmentos {
            let a = i as f64 / segmentos as f64 * std::f64::consts::TAU;
            fila.push(c.vertice([radio * a.cos(), y, radio * a.sin()]));
        }
        ids.push(fila);
    }
    for j in 0..anillos {
        for i in 0..segmentos {
            c.quad(
                ids[j][i],
                ids[j + 1][i],
                ids[j + 1][(i + 1) % segmentos],
                ids[j][(i + 1) % segmentos],
            );
        }
    }
    c.terminar()
}

fn anillo_con_tapas(c: &mut Constructor, segmentos: usize, r_sup: f64, r_inf: f64, alto: f64) {
    let sup: Vec<u32> = (0..segmentos)
        .map(|i| {
            let a = i as f64 / segmentos as f64 * std::f64::consts::TAU;
            c.vertice([r_sup * a.cos(), alto / 2., r_sup * a.sin()])
        })
        .collect();
    let inf: Vec<u32> = (0..segmentos)
        .map(|i| {
            let a = i as f64 / segmentos as f64 * std::f64::consts::TAU;
            c.vertice([r_inf * a.cos(), -alto / 2., r_inf * a.sin()])
        })
        .collect();
    let cs = c.vertice([0., alto / 2., 0.]);
    let ci = c.vertice([0., -alto / 2., 0.]);
    for i in 0..segmentos {
        let n = (i + 1) % segmentos;
        c.quad(inf[i], sup[i], sup[n], inf[n]);
        c.tri(sup[i], cs, sup[n]);
        c.tri(inf[n], ci, inf[i]);
    }
}

fn cubo_redondeado(t: [f64; 3], detalle: usize) -> Geometria {
    // Esfera subdividida proyectada a caja con radio de esquina:
    // punto = clamp(p, caja interior) + normal·r.
    let r = t.iter().cloned().fold(f64::MAX, f64::min) * 0.22;
    let interior = [
        (t[0] / 2. - r).max(0.001),
        (t[1] / 2. - r).max(0.001),
        (t[2] / 2. - r).max(0.001),
    ];
    let base = revolucion(detalle * 2, detalle, |u| {
        let a = u * std::f64::consts::PI;
        [a.sin(), a.cos()]
    });
    let Geometria::Malla {
        posiciones,
        uv,
        indices,
        ..
    } = base
    else {
        unreachable!()
    };
    let posiciones: Vec<[f64; 3]> = posiciones
        .iter()
        .map(|p| {
            let l = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt().max(1e-9);
            let n = [p[0] / l, p[1] / l, p[2] / l];
            [
                n[0].clamp(-1., 1.) * interior[0] + n[0] * r,
                n[1].clamp(-1., 1.) * interior[1] + n[1] * r,
                n[2].clamp(-1., 1.) * interior[2] + n[2] * r,
            ]
        })
        .collect();
    let normales = normales_de_malla(&posiciones, &indices);
    Geometria::Malla {
        posiciones,
        normales,
        uv,
        indices,
    }
}

// ------------------------------------------------------- extrusión
/// Extruye un contorno simple (sentido cualquiera) con bisel:
/// anillos frontal/trasero encogidos hacia el centroide.
pub fn extruir(contorno: &[[f64; 2]], profundidad: f64, bisel_milli: u16) -> Result<Geometria> {
    if contorno.len() < 3 {
        return Err(err("Forma: contorno de menos de 3 vértices"));
    }
    let mut puntos = contorno.to_vec();
    // Orienta CCW para que las caras miren hacia fuera.
    let mut area = 0f64;
    for i in 0..puntos.len() {
        let p = puntos[i];
        let q = puntos[(i + 1) % puntos.len()];
        area += p[0] * q[1] - q[0] * p[1];
    }
    if area < 0. {
        puntos.reverse();
    }
    let centro = [
        puntos.iter().map(|p| p[0]).sum::<f64>() / puntos.len() as f64,
        puntos.iter().map(|p| p[1]).sum::<f64>() / puntos.len() as f64,
    ];
    let bisel = (bisel_milli as f64 / 1000.).min(profundidad / 2.);
    let encoge = |p: [f64; 2], f: f64| {
        [
            centro[0] + (p[0] - centro[0]) * f,
            centro[1] + (p[1] - centro[1]) * f,
        ]
    };
    // Anillos: trasero biselado, trasero, frontal, frontal biselado.
    let anillos: Vec<(Vec<[f64; 2]>, f64)> = if bisel > 0.001 {
        vec![
            (
                puntos.iter().map(|p| encoge(*p, 0.88)).collect(),
                -profundidad / 2.,
            ),
            (puntos.clone(), -profundidad / 2. + bisel),
            (puntos.clone(), profundidad / 2. - bisel),
            (
                puntos.iter().map(|p| encoge(*p, 0.88)).collect(),
                profundidad / 2.,
            ),
        ]
    } else {
        vec![
            (puntos.clone(), -profundidad / 2.),
            (puntos.clone(), profundidad / 2.),
        ]
    };
    let mut c = Constructor::nuevo();
    let mut ids: Vec<Vec<u32>> = Vec::new();
    for (anillo, z) in &anillos {
        ids.push(anillo.iter().map(|p| c.vertice([p[0], p[1], *z])).collect());
    }
    let n = puntos.len();
    for a in 0..ids.len() - 1 {
        for i in 0..n {
            let j = (i + 1) % n;
            c.quad(ids[a][i], ids[a][j], ids[a + 1][j], ids[a + 1][i]);
        }
    }
    // Tapas por recorte de orejas sobre el anillo extremo.
    let frente = triangular(&anillos[anillos.len() - 1].0)?;
    for t in &frente {
        c.tri(
            ids[ids.len() - 1][t[0]],
            ids[ids.len() - 1][t[1]],
            ids[ids.len() - 1][t[2]],
        );
    }
    let trasera = triangular(&anillos[0].0)?;
    for t in &trasera {
        c.tri(ids[0][t[2]], ids[0][t[1]], ids[0][t[0]]);
    }
    Ok(c.terminar())
}

/// Triangulación por recorte de orejas de un polígono simple CCW.
fn triangular(p: &[[f64; 2]]) -> Result<Vec<[usize; 3]>> {
    let n = p.len();
    let mut resto: Vec<usize> = (0..n).collect();
    let mut tris = Vec::new();
    let cruz = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let dentro = |q: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        cruz(a, b, q) > 1e-12 && cruz(b, c, q) > 1e-12 && cruz(c, a, q) > 1e-12
    };
    let mut guardia = 0usize;
    while resto.len() > 3 {
        guardia += 1;
        if guardia > n * n * 4 {
            return Err(err(
                "Forma: no se pudo triangular la silueta (¿contorno con cruces?)",
            ));
        }
        let m = resto.len();
        let mut recortada = false;
        for i in 0..m {
            let (ia, ib, ic) = (resto[(i + m - 1) % m], resto[i], resto[(i + 1) % m]);
            let (a, b, cc) = (p[ia], p[ib], p[ic]);
            if cruz(a, b, cc) <= 1e-12 {
                continue; // reflexiva o degenerada
            }
            if resto
                .iter()
                .any(|&k| k != ia && k != ib && k != ic && dentro(p[k], a, b, cc))
            {
                continue;
            }
            tris.push([ia, ib, ic]);
            resto.remove(i);
            recortada = true;
            break;
        }
        if !recortada {
            return Err(err(
                "Forma: no se pudo triangular la silueta (¿contorno con cruces?)",
            ));
        }
    }
    tris.push([resto[0], resto[1], resto[2]]);
    Ok(tris)
}

fn relieve(cols: u16, rows: u16, alturas: &[u8], profundidad: f64) -> Geometria {
    let (cols, rows) = (cols as usize, rows as usize);
    let mut c = Constructor::nuevo();
    let mut ids = Vec::new();
    for j in 0..rows {
        let mut fila = Vec::new();
        for i in 0..cols {
            let x = i as f64 / (cols - 1) as f64 - 0.5;
            let y = 0.5 - j as f64 / (rows - 1) as f64;
            let z = alturas[j * cols + i] as f64 / 255. * profundidad;
            fila.push(c.vertice([x, y, z]));
        }
        ids.push(fila);
    }
    for j in 0..rows - 1 {
        for i in 0..cols - 1 {
            c.quad(ids[j][i], ids[j][i + 1], ids[j + 1][i + 1], ids[j + 1][i]);
            c.quad(ids[j][i + 1], ids[j][i], ids[j + 1][i], ids[j + 1][i + 1]);
        }
    }
    c.terminar()
}

// ------------------------------------------------------- foto → forma
/// Máscara determinista desde una foto RGBA sin IA: si hay alfa
/// útil manda el alfa; si no, distancia de color al fondo medido
/// en las esquinas. Devuelve carreras RLE para el journal.
pub fn mascara_desde_foto(
    rgba: &[u8],
    ancho: usize,
    alto: usize,
    umbral_milli: u16,
) -> Result<Vec<[u32; 2]>> {
    if ancho == 0 || alto == 0 || rgba.len() != ancho * alto * 4 || ancho > 4096 || alto > 4096 {
        return Err(err("Forma: foto con geometría inválida"));
    }
    let umbral = umbral_milli as f64 / 1000.;
    let alfa_util = rgba.chunks_exact(4).any(|p| p[3] < 250);
    // Fondo: mediana de las cuatro esquinas (determinista).
    let esquinas = [0, ancho - 1, (alto - 1) * ancho, alto * ancho - 1];
    let mut fondo = [0f64; 3];
    for k in 0..3 {
        let mut v: Vec<u8> = esquinas.iter().map(|i| rgba[i * 4 + k]).collect();
        v.sort_unstable();
        fondo[k] = (v[1] as f64 + v[2] as f64) / 2.;
    }
    let mut carreras: Vec<[u32; 2]> = Vec::new();
    let mut inicio: Option<u32> = None;
    for i in 0..ancho * alto {
        let p = &rgba[i * 4..i * 4 + 4];
        let dentro = if alfa_util {
            p[3] as f64 / 255. > umbral.max(0.05)
        } else {
            let d = ((p[0] as f64 - fondo[0]).powi(2)
                + (p[1] as f64 - fondo[1]).powi(2)
                + (p[2] as f64 - fondo[2]).powi(2))
            .sqrt()
                / 441.7;
            d > umbral.max(0.03)
        };
        match (dentro, inicio) {
            (true, None) => inicio = Some(i as u32),
            (false, Some(s)) => {
                carreras.push([s, i as u32 - s]);
                inicio = None;
            }
            _ => {}
        }
    }
    if let Some(s) = inicio {
        carreras.push([s, (ancho * alto) as u32 - s]);
    }
    let cobertura: u32 = carreras.iter().map(|c| c[1]).sum();
    if cobertura < 16 || cobertura as usize > ancho * alto * 98 / 100 {
        return Err(err(format!(
            "Forma: la foto no separa sujeto de fondo (cobertura {cobertura}/{} píxeles); ajusta el umbral o usa una foto con fondo claro",
            ancho * alto
        )));
    }
    Ok(carreras)
}

/// Reduce una foto a rejilla de alturas por luminancia media
/// determinista (para FotoRelieve).
pub fn relieve_desde_foto(
    rgba: &[u8],
    ancho: usize,
    alto: usize,
    cols: u16,
    rows: u16,
) -> Result<Vec<u8>> {
    if ancho == 0 || alto == 0 || rgba.len() != ancho * alto * 4 {
        return Err(err("Forma: foto con geometría inválida"));
    }
    let mut salida = Vec::with_capacity(cols as usize * rows as usize);
    for j in 0..rows as usize {
        for i in 0..cols as usize {
            let (x0, x1) = (
                i * ancho / cols as usize,
                ((i + 1) * ancho / cols as usize).max(i * ancho / cols as usize + 1),
            );
            let (y0, y1) = (
                j * alto / rows as usize,
                ((j + 1) * alto / rows as usize).max(j * alto / rows as usize + 1),
            );
            let (mut suma, mut cuenta) = (0f64, 0usize);
            for y in y0..y1.min(alto) {
                for x in x0..x1.min(ancho) {
                    let p = &rgba[(y * ancho + x) * 4..];
                    suma += 0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64;
                    cuenta += 1;
                }
            }
            salida.push((suma / cuenta.max(1) as f64).round() as u8);
        }
    }
    Ok(salida)
}

fn mascara_de_carreras(ancho: u16, alto: u16, carreras: &[[u32; 2]]) -> Vec<bool> {
    let mut m = vec![false; ancho as usize * alto as usize];
    for [inicio, len] in carreras {
        for i in *inicio..inicio + len {
            m[i as usize] = true;
        }
    }
    m
}

/// Contorno exterior mayor por marching squares sobre la máscara
/// (componente conexa mayor primero: piezas separadas se declaran
/// en el inventario, no se mezclan).
fn contorno_marching_squares(mascara: &[bool], ancho: u16, alto: u16) -> Result<Vec<[f64; 2]>> {
    let (w, h) = (ancho as usize, alto as usize);
    // Componente mayor por inundación.
    let mut etiqueta = vec![0u32; w * h];
    let (mut mejor, mut mejor_n) = (0u32, 0usize);
    let mut actual = 0u32;
    for s in 0..w * h {
        if !mascara[s] || etiqueta[s] != 0 {
            continue;
        }
        actual += 1;
        let mut pila = vec![s];
        etiqueta[s] = actual;
        let mut n = 0usize;
        while let Some(i) = pila.pop() {
            n += 1;
            let (x, y) = (i % w, i / w);
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx < w && ny < h {
                    let j = ny * w + nx;
                    if mascara[j] && etiqueta[j] == 0 {
                        etiqueta[j] = actual;
                        pila.push(j);
                    }
                }
            }
        }
        if n > mejor_n {
            mejor_n = n;
            mejor = actual;
        }
    }
    if mejor_n < 16 {
        return Err(err("Forma: la silueta de la foto es demasiado pequeña"));
    }
    let dentro = |x: i32, y: i32| -> bool {
        x >= 0
            && y >= 0
            && (x as usize) < w
            && (y as usize) < h
            && etiqueta[y as usize * w + x as usize] == mejor
    };
    // Traza el borde siguiendo aristas de celda (marching squares
    // simplificado: camino de frontera de Moore sobre píxeles).
    let inicio = (0..w * h).find(|i| etiqueta[*i] == mejor).unwrap();
    let (sx, sy) = ((inicio % w) as i32, (inicio / w) as i32);
    let dirs: [(i32, i32); 8] = [
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
        (0, -1),
        (1, -1),
    ];
    let mut contorno = vec![[sx as f64, sy as f64]];
    let (mut x, mut y) = (sx, sy);
    let mut dir = 0usize; // venimos del oeste
    for _ in 0..(w * h * 4) {
        let mut encontrado = false;
        for k in 0..8 {
            let d = (dir + 6 + k) % 8; // gira buscando borde
            let (nx, ny) = (x + dirs[d].0, y + dirs[d].1);
            if dentro(nx, ny) {
                x = nx;
                y = ny;
                dir = d;
                encontrado = true;
                break;
            }
        }
        if !encontrado || (x == sx && y == sy) {
            break;
        }
        contorno.push([x as f64, y as f64]);
    }
    if contorno.len() < 8 {
        return Err(err("Forma: contorno de foto degenerado"));
    }
    Ok(contorno)
}

/// Douglas-Peucker cerrado.
fn simplificar(puntos: &[[f64; 2]], epsilon: f64) -> Vec<[f64; 2]> {
    if puntos.len() <= 4 || epsilon <= 0. {
        return puntos.to_vec();
    }
    fn dp(p: &[[f64; 2]], eps: f64, conservar: &mut [bool], a: usize, b: usize) {
        if b <= a + 1 {
            return;
        }
        let (pa, pb) = (p[a], p[b]);
        let ab = [pb[0] - pa[0], pb[1] - pa[1]];
        let len = ab[0].hypot(ab[1]).max(1e-9);
        let (mut peor, mut dist) = (a, 0f64);
        for i in a + 1..b {
            let d = ((p[i][0] - pa[0]) * ab[1] - (p[i][1] - pa[1]) * ab[0]).abs() / len;
            if d > dist {
                dist = d;
                peor = i;
            }
        }
        if dist > eps {
            conservar[peor] = true;
            dp(p, eps, conservar, a, peor);
            dp(p, eps, conservar, peor, b);
        }
    }
    let mut conservar = vec![false; puntos.len()];
    conservar[0] = true;
    conservar[puntos.len() - 1] = true;
    dp(puntos, epsilon, &mut conservar, 0, puntos.len() - 1);
    puntos
        .iter()
        .zip(&conservar)
        .filter(|(_, c)| **c)
        .map(|(p, _)| *p)
        .collect()
}

// ------------------------------------------------------- plantilla firmada
/// Plantilla de forma compartible entre usuarios de EdiT, firmada
/// por digest: importar verifica el digest exacto o se abstiene.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlantillaForma {
    pub formato: String,
    pub nombre: String,
    pub autor: String,
    pub forma: FormaSpec,
    pub rgb_milli: [u16; 3],
    pub digest: String,
}

impl PlantillaForma {
    pub fn nueva(nombre: &str, autor: &str, forma: FormaSpec, rgb_milli: [u16; 3]) -> Result<Self> {
        let mut p = Self {
            formato: "edit-forma-v1".into(),
            nombre: nombre.into(),
            autor: autor.into(),
            forma,
            rgb_milli,
            digest: String::new(),
        };
        p.validar_campos()?;
        p.digest = p.calcular_digest()?;
        Ok(p)
    }
    fn validar_campos(&self) -> Result<()> {
        if self.formato != "edit-forma-v1"
            || self.nombre.trim().is_empty()
            || self.nombre.chars().count() > 128
            || self.autor.chars().count() > 128
            || self.rgb_milli.iter().any(|v| *v > 1000)
        {
            return Err(err("Plantilla de forma: campos fuera de cotas"));
        }
        self.forma.validar()
    }
    fn calcular_digest(&self) -> Result<String> {
        let cuerpo = serde_json::json!({
            "formato": self.formato,
            "nombre": self.nombre,
            "autor": self.autor,
            "forma": self.forma,
            "rgb_milli": self.rgb_milli,
        });
        let texto = serde_json::to_string(&cuerpo).map_err(|e| err(e.to_string()))?;
        let mut h = Sha256::new();
        h.update(b"edit-forma-v1\0");
        h.update(texto.as_bytes());
        Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }
    pub fn verificar(&self) -> Result<()> {
        self.validar_campos()?;
        if self.digest != self.calcular_digest()? {
            return Err(err(
                "Plantilla de forma alterada: el digest no casa con el contenido; no se importa otra cosa en silencio",
            ));
        }
        Ok(())
    }
    pub fn exportar(&self) -> Result<String> {
        self.verificar()?;
        serde_json::to_string_pretty(self).map_err(|e| err(e.to_string()))
    }
    pub fn importar(texto: &str) -> Result<Self> {
        if texto.len() > 4 * 1024 * 1024 {
            return Err(err("Plantilla de forma: presupuesto 4 MiB"));
        }
        let p: Self = serde_json::from_str(texto)
            .map_err(|e| err(format!("Plantilla de forma ilegible: {e}")))?;
        p.verificar()?;
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn triangulos(g: &Geometria) -> usize {
        g.triangulos()
    }

    #[test]
    fn biblioteca_completa_genera() {
        for f in CATALOGO_FORMAS {
            let spec = FormaSpec::Biblioteca {
                nombre: f.nombre.into(),
                parametros: ParametrosForma::default(),
            };
            let (g, inv) = spec.generar().unwrap();
            assert!(triangulos(&g) >= 4, "{} sin triángulos", f.nombre);
            assert!(!inv.conserva.is_empty());
            if let Geometria::Malla {
                posiciones,
                normales,
                indices,
                ..
            } = &g
            {
                assert_eq!(posiciones.len(), normales.len());
                assert!(
                    indices
                        .iter()
                        .flatten()
                        .all(|i| (*i as usize) < posiciones.len())
                );
                assert!(posiciones.iter().flatten().all(|v| v.is_finite()));
            } else {
                panic!("la biblioteca genera malla");
            }
        }
        let desconocida = FormaSpec::Biblioteca {
            nombre: "dragon".into(),
            parametros: ParametrosForma::default(),
        };
        assert!(desconocida.generar().is_err());
    }

    #[test]
    fn variacion_determinista_por_semilla() {
        let spec = |semilla| FormaSpec::Biblioteca {
            nombre: "esfera".into(),
            parametros: ParametrosForma {
                variacion_milli: 200,
                semilla,
                ..Default::default()
            },
        };
        let (a, _) = spec(3).generar().unwrap();
        let (b, _) = spec(3).generar().unwrap();
        let (c, _) = spec(4).generar().unwrap();
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn silueta_extruida_y_cruce_abstiene() {
        let spec = FormaSpec::Silueta {
            contorno_milli: vec![
                [-400, -400],
                [400, -400],
                [400, 100],
                [100, 100],
                [100, 400],
                [-400, 400],
            ],
            profundidad_milli: 300,
            bisel_milli: 50,
        };
        let (g, inv) = spec.generar().unwrap();
        assert!(triangulos(&g) > 20);
        assert!(!inv.abstiene.is_empty());
        let cruzada = FormaSpec::Silueta {
            contorno_milli: vec![[-400, -400], [400, 400], [400, -400], [-400, 400]],
            profundidad_milli: 300,
            bisel_milli: 0,
        };
        assert!(cruzada.generar().unwrap_err().to_string().contains("cruza"));
    }

    #[test]
    fn foto_a_silueta_sin_ia() {
        // Foto sintética: disco blanco sobre fondo negro.
        let (w, h) = (64usize, 64usize);
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let d = ((x as f64 - 32.).powi(2) + (y as f64 - 32.).powi(2)).sqrt();
                let v = if d < 20. { 240 } else { 10 };
                let i = (y * w + x) * 4;
                rgba[i..i + 4].copy_from_slice(&[v, v, v, 255]);
            }
        }
        let carreras = mascara_desde_foto(&rgba, w, h, 200).unwrap();
        let spec = FormaSpec::FotoSilueta {
            ancho: w as u16,
            alto: h as u16,
            carreras,
            profundidad_milli: 250,
            bisel_milli: 40,
            simplifica_milli: 20,
        };
        let (g, inv) = spec.generar().unwrap();
        assert!(triangulos(&g) > 30, "{}", triangulos(&g));
        assert!(inv.conserva[0].contains("silueta medida"));
        // Foto plana: no separa, se abstiene.
        let plana = vec![128u8; w * h * 4];
        assert!(mascara_desde_foto(&plana, w, h, 200).is_err());
        // Relieve desde la misma foto.
        let alturas = relieve_desde_foto(&rgba, w, h, 16, 16).unwrap();
        let relieve = FormaSpec::FotoRelieve {
            cols: 16,
            rows: 16,
            alturas,
            profundidad_milli: 400,
        };
        let (g2, _) = relieve.generar().unwrap();
        assert!(triangulos(&g2) > 100);
    }

    #[test]
    fn plantilla_firmada_ida_y_vuelta_y_alterada() {
        let p = PlantillaForma::nueva(
            "Estrella de Mau",
            "Mau",
            FormaSpec::Biblioteca {
                nombre: "estrella".into(),
                parametros: ParametrosForma {
                    detalle: 5,
                    ..Default::default()
                },
            },
            [900, 700, 200],
        )
        .unwrap();
        let texto = p.exportar().unwrap();
        let vuelta = PlantillaForma::importar(&texto).unwrap();
        assert_eq!(p, vuelta);
        let alterada = texto.replace("Estrella de Mau", "Estrella de otro");
        assert!(PlantillaForma::importar(&alterada).is_err());
    }
}
