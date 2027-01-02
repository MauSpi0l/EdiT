//! Anuncio de mapa programable estilo EdiT (paquete D, 2026-12-29).
//!
//! Plantilla motion paramétrica determinista, sin IA y sin marcas ni
//! assets ajenos: pin propio, barra de búsqueda con tecleo, mapa
//! estilizado procedural (calles, manzanas, parque y río con semilla),
//! ruta luminosa que se dibuja, tarjetas UI flotantes con perspectiva
//! simulada (rotación, escorzo, sombra y parallax), cámara que hace
//! zoom y orbita, lema cinético y glow/neón por fusión aditiva. Los
//! cortes de fase se ajustan a la rejilla de beats del BPM declarado.
//!
//! Todo se hornea a capas [`Layer`] ordinarias de la escena motion:
//! la misma escena se compone en revisión y en entrega (paridad por
//! construcción) y entra al journal del editor como una clase más,
//! con motivos, digest y undo exactos. La cámara no es un estado de
//! render: sus claves quedan en las capas, revisables cuadro a cuadro.
//!
//! Texto: fuente vectorial propia de trazo único (sin archivo de
//! fuente ni glifos de terceros), mayúsculas/minúsculas, dígitos,
//! puntuación básica y acentos del español. Un carácter fuera de la
//! fuente se abstiene nombrándolo; nunca se sustituye en silencio.
use crate::{Blend, Key, Layer, Paint, Scalar, Scene, Shape};
use serde::{Deserialize, Serialize};

/// Parámetros del anuncio. Colores en luz lineal 0..=1 (como el resto
/// de la escena motion); tiempos en cuadros a `fps`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MapaMotion {
    /// Destino que se teclea en el buscador y al que llega la ruta.
    pub destino: String,
    /// Texto de reposo del buscador antes de teclear.
    pub buscador: String,
    /// Marca propia del intro (bajo el pin).
    pub marca: String,
    /// Lema cinético del cierre, palabra a palabra al ritmo.
    pub lema: String,
    /// Tarjetas flotantes (máx. 3), p. ej. «12 min · ruta directa».
    pub tarjetas: Vec<String>,
    pub fondo: [f32; 3],
    pub calle: [f32; 3],
    pub ruta: [f32; 3],
    pub acento: [f32; 3],
    pub texto: [f32; 3],
    /// Duración total en cuadros (360 = 12 s a 30 fps).
    pub duracion: u64,
    pub fps: u32,
    /// Ritmo de los cortes y pops, en pulsos por minuto.
    pub bpm: u32,
    /// Semilla del mapa procedural: mismo valor, mismo mapa.
    pub semilla: u32,
    /// Ancho del lienzo en unidades de alto (0.5625 = vertical 9:16).
    pub ancho: f32,
}

impl Default for MapaMotion {
    fn default() -> Self {
        Self {
            destino: "Casa de Karen".into(),
            buscador: "Search here".into(),
            marca: "EdiT".into(),
            lema: "Never miss a turn".into(),
            tarjetas: vec![
                "12 min directo".into(),
                "Tráfico fluido".into(),
                "Llegada 19:40".into(),
            ],
            // Paleta propia nocturna: tinta azul, calles pálidas,
            // ruta cian luminosa y acento coral del pin.
            fondo: [0.012, 0.02, 0.045],
            calle: [0.10, 0.15, 0.25],
            ruta: [0.05, 0.75, 0.95],
            acento: [0.98, 0.32, 0.22],
            texto: [0.92, 0.95, 1.0],
            duracion: 360,
            fps: 30,
            bpm: 120,
            semilla: 7,
            ancho: 0.5625,
        }
    }
}

/// Medición de control de calidad de la escena generada.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InformeMapa {
    pub capas: usize,
    /// Cuadros de corte de fase, ajustados a la rejilla de beats.
    pub cortes: Vec<u64>,
    pub cuadros_por_beat: f64,
    /// Peor desviación de un corte frente a su beat ideal, en ms.
    pub error_ritmo_max_ms: f64,
    pub caracteres_tecleados: usize,
    /// Contraste texto/fondo (razón WCAG sobre la paleta declarada).
    pub contraste_texto: f64,
    pub duracion_s: f64,
}

const EASE_SUAVE: [f32; 4] = [0.42, 0., 0.58, 1.];
const EASE_SALIDA: [f32; 4] = [0., 0., 0.58, 1.];
const EASE_LINEAL: [f32; 4] = [0., 0., 1., 1.];
/// Extensión del espacio de mapa que cubre cada capa de mapa.
const EXT_MAPA: f32 = 2.4;

pub(crate) fn clave(frame: u64, value: f32, bezier: [f32; 4]) -> Key {
    Key { frame, value, bezier }
}

/// Hornea una función del cuadro a claves cada `paso` cuadros.
pub(crate) fn hornear<F: Fn(u64) -> f32>(desde: u64, hasta: u64, paso: u64, f: F) -> Scalar {
    let mut claves = Vec::new();
    let mut t = desde;
    loop {
        claves.push(clave(t - desde, f(t), EASE_LINEAL));
        if t >= hasta {
            break;
        }
        t = (t + paso).min(hasta);
    }
    Scalar::Animated(claves)
}

fn suavizar(u: f64) -> f64 {
    let u = u.clamp(0., 1.);
    u * u * (3. - 2. * u)
}

/// Azar determinista por semilla (xorshift), sin estado global.
struct Azar(u32);
impl Azar {
    fn sig(&mut self) -> f32 {
        let mut x = self.0.max(1);
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x >> 8) as f32 / 16_777_216.
    }
    fn rango(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.sig()
    }
}

// ------------------------------------------------------------ fuente propia
/// Glifo de trazo único en rejilla 4×6 (x→, y↓), trazos separados
/// por `;`. Diseño propio para la plantilla; no es una fuente de
/// terceros ni reproduce logotipos.
fn glifo(c: char) -> Option<&'static str> {
    Some(match c {
        'A' => "0,6 2,0 4,6;1,4 3,4",
        'B' => "0,6 0,0 2.8,0 4,1.4 2.8,3 0,3;2.8,3 4,4.4 2.8,6 0,6",
        'C' => "3.9,0.9 2,0 0.3,1.8 0.3,4.2 2,6 3.9,5.1",
        'D' => "0,6 0,0 2.4,0 4,1.8 4,4.2 2.4,6 0,6",
        'E' => "4,0 0,0 0,6 4,6;0,3 3,3",
        'F' => "4,0 0,0 0,6;0,3 3,3",
        'G' => "4,1.2 2.2,0 0.4,1.6 0.4,4.4 2.2,6 4,6 4,3.6 2.4,3.6",
        'H' => "0,6 0,0;4,6 4,0;0,3 4,3",
        'I' => "1,0 3,0;2,0 2,6;1,6 3,6",
        'J' => "4,0 4,4.4 2.6,6 0.8,5.6 0.2,4",
        'K' => "0,6 0,0;4,0 0.6,3;1.6,2.2 4,6",
        'L' => "0,0 0,6 4,6",
        'M' => "0,6 0,0 2,3.6 4,0 4,6",
        'N' => "0,6 0,0 4,6 4,0",
        'O' => "2,0 3.8,1.4 3.8,4.6 2,6 0.2,4.6 0.2,1.4 2,0",
        'P' => "0,6 0,0 2.8,0 4,1.4 2.8,3 0,3",
        'Q' => "2,0 3.8,1.4 3.8,4.6 2,6 0.2,4.6 0.2,1.4 2,0;2.7,4.1 4.2,6.2",
        'R' => "0,6 0,0 2.8,0 4,1.4 2.8,3 0,3;2,3 4,6",
        'S' => "4,1.1 2.2,0 0.5,1.3 1,3 3.4,3.8 3.8,5 2,6 0.2,4.9",
        'T' => "0,0 4,0;2,0 2,6",
        'U' => "0,0 0,4.4 2,6 4,4.4 4,0",
        'V' => "0,0 2,6 4,0",
        'W' => "0,0 1,6 2,2.6 3,6 4,0",
        'X' => "0,0 4,6;4,0 0,6",
        'Y' => "0,0 2,2.8 4,0;2,2.8 2,6",
        'Z' => "0,0 4,0 0,6 4,6",
        '0' => "2,0 3.6,1.4 3.6,4.6 2,6 0.4,4.6 0.4,1.4 2,0",
        '1' => "1,1.6 2.6,0 2.6,6;1,6 4,6",
        '2' => "0.5,1.6 2,0 3.8,1.2 3.4,3 0,6 4,6",
        '3' => "0.5,1 2.6,0 3.8,1.5 2.6,3 0.9,3;2.6,3 3.8,4.5 2.6,6 0.5,5",
        '4' => "3,6 3,0 0,4.2 4,4.2",
        '5' => "4,0 0.5,0 0.5,2.8 3,2.8 4,4.2 3,6 0.5,5.4",
        '6' => "3.8,1.1 2,0 0.5,2.4 0.5,4.5 2,6 3.8,4.8 3.4,3.2 1.4,2.8 0.5,3.6",
        '7' => "0,0 4,0 1.8,6",
        '8' => "2,3 0.9,1.5 2,0 3.1,1.5 2,3 0.7,4.8 2,6 3.3,4.8 2,3",
        '9' => "0.2,4.9 2,6 3.5,3.6 3.5,1.5 2,0 0.2,1.2 0.6,2.8 2.6,3.2 3.5,2.4",
        '.' => "1.9,5.6 2.1,5.9",
        ',' => "2.3,5 1.8,6.3",
        '!' => "2,0 2,4;1.9,5.6 2.1,5.9",
        '?' => "0.5,1.3 2,0 3.8,1.2 2,3.1 2,4.1;1.9,5.6 2.1,5.9",
        '¡' => "1.9,0.1 2.1,0.4;2,2 2,6",
        '¿' => "1.9,0.1 2.1,0.4;2,2 2,2.9 3.8,4.8 2,6 0.5,4.7",
        '\'' => "2.1,0 1.8,1.3",
        '-' => "0.8,3 3.2,3",
        ':' => "1.9,1.6 2.1,1.9;1.9,4.6 2.1,4.9",
        '/' => "3.5,0 0.5,6",
        '+' => "2,1.4 2,4.6;0.7,3 3.3,3",
        '%' => "0.4,0.4 1.7,0.4 1.7,1.7 0.4,1.7 0.4,0.4;3.6,0 0.4,6;2.3,4.3 3.6,4.3 3.6,5.6 2.3,5.6 2.3,4.3",
        '·' => "1.9,2.9 2.1,3.2",
        '(' => "3,0 1.4,1.6 1.4,4.4 3,6",
        ')' => "1,0 2.6,1.6 2.6,4.4 1,6",
        _ => return None,
    })
}

/// Descompone en (glifo base, acento): á→A+´, ñ→N+~, ü→U+¨.
fn descomponer(c: char) -> Option<(char, Option<&'static str>)> {
    let (base, acento) = match c {
        'á' | 'Á' => ('A', Some("1.4,-0.9 2.8,-1.5")),
        'é' | 'É' => ('E', Some("1.4,-0.9 2.8,-1.5")),
        'í' | 'Í' => ('I', Some("1.4,-0.9 2.8,-1.5")),
        'ó' | 'Ó' => ('O', Some("1.4,-0.9 2.8,-1.5")),
        'ú' | 'Ú' => ('U', Some("1.4,-0.9 2.8,-1.5")),
        'ü' | 'Ü' => ('U', Some("1,-1.1 1.3,-1.1;2.8,-1.1 3.1,-1.1")),
        'ñ' | 'Ñ' => ('N', Some("0.6,-1 1.6,-1.5 2.6,-1 3.6,-1.5")),
        _ => (c.to_uppercase().next()?, None),
    };
    glifo(base).map(|_| (base, acento))
}

fn trazos(c: char) -> Option<Vec<Vec<[f32; 2]>>> {
    let (base, acento) = descomponer(c)?;
    let mut salida: Vec<Vec<[f32; 2]>> = glifo(base)?
        .split(';')
        .map(|trazo| {
            trazo
                .split_whitespace()
                .filter_map(|p| {
                    let (x, y) = p.split_once(',')?;
                    Some([x.parse().ok()?, y.parse().ok()?])
                })
                .collect()
        })
        .collect();
    if let Some(a) = acento {
        for trazo in a.split(';') {
            salida.push(
                trazo
                    .split_whitespace()
                    .filter_map(|p| {
                        let (x, y) = p.split_once(',')?;
                        Some([x.parse().ok()?, y.parse().ok()?])
                    })
                    .collect(),
            );
        }
    }
    // Minúscula: caja baja (72 % de alto, apoyada en la línea base).
    if c.is_lowercase() && !matches!(c, 'á' | 'é' | 'í' | 'ó' | 'ú' | 'ü' | 'ñ') {
        for trazo in &mut salida {
            for p in trazo {
                p[1] = 6. - (6. - p[1]) * 0.72;
            }
        }
    }
    Some(salida)
}

/// Ancho de avance por carácter, en unidades de alto de letra.
const AVANCE: f32 = 0.82;
/// Avance por carácter (para componer texto fuera del módulo).
pub const AVANCE_PUB: f32 = AVANCE;

pub fn ancho_texto(texto: &str, alto: f32) -> f32 {
    texto.chars().count() as f32 * AVANCE * alto
}

/// Capa de texto de trazo centrado en (x, y); `alto` = alto de letra
/// en unidades de alto de lienzo. Abstención si un carácter no está
/// en la fuente propia.
#[allow(clippy::too_many_arguments)]
pub fn capa_texto(
    id: &str,
    texto: &str,
    x: Scalar,
    y: Scalar,
    alto: f32,
    rgb: [f32; 3],
    grosor: f32,
    start: u64,
    end: u64,
    opacity: Scalar,
    blend: Blend,
) -> Result<Layer, String> {
    let ancho = ancho_texto(texto, alto).max(alto * 0.1);
    let mut contornos = Vec::new();
    for (i, c) in texto.chars().enumerate() {
        if c == ' ' {
            continue;
        }
        let Some(trazos) = trazos(c) else {
            return Err(format!(
                "Anuncio de mapa: el carácter «{c}» no está en la fuente propia; cámbialo o quítalo"
            ));
        };
        // Glifo 4×6 → caja de letra: ancho 4/6·alto, centrado en su avance.
        let x0 = i as f32 * AVANCE * alto + (AVANCE - 4. / 6.) * alto / 2.;
        for trazo in trazos {
            let mut puntos: Vec<[f32; 2]> = trazo
                .iter()
                .map(|p| {
                    [
                        (x0 + p[0] / 6. * alto) / ancho - 0.5,
                        (p[1] + 1.6) / 8. - 0.5, // aire para acentos/descendentes
                    ]
                })
                .collect();
            // La escena exige contornos de ≥3 puntos: el trazo de dos
            // lleva su punto medio (misma geometría).
            if puntos.len() == 2 {
                let medio = [
                    (puntos[0][0] + puntos[1][0]) / 2.,
                    (puntos[0][1] + puntos[1][1]) / 2.,
                ];
                puntos.insert(1, medio);
            }
            contornos.push(puntos);
        }
    }
    if contornos.is_empty() {
        contornos.push(vec![[-0.01, 0.], [0., 0.], [0.01, 0.]]);
    }
    Ok(Layer {
        id: id.into(),
        start,
        end,
        shape: Shape::WindingStroke { contours: contornos, width: grosor },
        paint: Paint::Solid { rgb },
        x: sanear(x),
        // Compensa el aire de acentos: el centro visual es la letra.
        y: match y {
            Scalar::Constant(v) => Scalar::Constant(v - alto * 0.1),
            Scalar::Animated(claves) => Scalar::Animated(
                claves
                    .into_iter()
                    .map(|k| Key { value: k.value - alto * 0.1, ..k })
                    .collect(),
            ),
        },
        width: Scalar::Constant(ancho),
        height: Scalar::Constant(alto * 8. / 6.),
        rotation: Scalar::Constant(0.),
        opacity: sanear(opacity),
        blend,
    })
}

// ------------------------------------------------------------ cámara
/// Cámara determinista: zoom, centro (espacio de mapa) y rotación.
/// Los puntos de control caen en los cortes de fase; entre ellos se
/// interpola con suavizado, la órbita añade rotación y balanceo
/// durante las tarjetas y cada corte lleva un golpe de zoom breve.
struct Camara {
    puntos: Vec<(u64, f64, [f64; 2], f64)>, // cuadro, zoom, centro, rot°
    cortes: Vec<u64>,
    orbita: (u64, u64),
}

impl Camara {
    fn estado(&self, t: u64) -> (f64, [f64; 2], f64) {
        let p = &self.puntos;
        let (mut zoom, mut centro, mut rot) = (p[0].1, p[0].2, p[0].3);
        for par in p.windows(2) {
            let (a, b) = (par[0], par[1]);
            if t >= b.0 {
                (zoom, centro, rot) = (b.1, b.2, b.3);
            } else if t >= a.0 {
                let u = suavizar((t - a.0) as f64 / (b.0 - a.0).max(1) as f64);
                zoom = a.1 + (b.1 - a.1) * u;
                centro = [
                    a.2[0] + (b.2[0] - a.2[0]) * u,
                    a.2[1] + (b.2[1] - a.2[1]) * u,
                ];
                rot = a.3 + (b.3 - a.3) * u;
                break;
            }
        }
        // Órbita: media vuelta suave de ida y vuelta con balanceo.
        let (o0, o1) = self.orbita;
        if t > o0 && t < o1 {
            let u = (t - o0) as f64 / (o1 - o0) as f64;
            rot += 7. * (u * std::f64::consts::TAU).sin();
            centro[0] += 0.05 * (u * std::f64::consts::TAU).cos();
        }
        // Golpe de zoom al corte (cortes rápidos que se sienten).
        for &c in &self.cortes {
            if t >= c && t - c < 10 {
                zoom *= 1. + 0.055 * (-((t - c) as f64) / 3.5).exp();
            }
        }
        (zoom, centro, rot)
    }
    /// Transforma de capa de mapa completo: centro y tamaño en lienzo.
    fn capa_mapa(&self, t: u64) -> (f32, f32, f32, f32) {
        let (zoom, centro, rot) = self.estado(t);
        (
            (-centro[0] * zoom) as f32,
            (-centro[1] * zoom) as f32,
            (EXT_MAPA as f64 * zoom) as f32,
            rot as f32,
        )
    }
    /// Punto de mapa → lienzo (para pin, origen y viajero).
    fn punto(&self, t: u64, p: [f64; 2]) -> [f32; 2] {
        let (zoom, centro, rot) = self.estado(t);
        let (s, c) = rot.to_radians().sin_cos();
        let d = [(p[0] - centro[0]) * zoom, (p[1] - centro[1]) * zoom];
        [(c * d[0] - s * d[1]) as f32, (s * d[0] + c * d[1]) as f32]
    }
}

// ------------------------------------------------------------ geometría
fn contorno_mapa(puntos: &[[f32; 2]]) -> Vec<[f32; 2]> {
    puntos.iter().map(|p| [p[0] / EXT_MAPA, p[1] / EXT_MAPA]).collect()
}

/// Pin propio: gota con hueco circular (contorno inverso), punta en
/// el origen de la capa. No reproduce ningún pin de terceros.
pub(crate) fn forma_pin() -> Shape {
    // Gota: arco circular superior y lados tangentes a la punta
    // (0, 0.5); hueco circular con enrollamiento contrario.
    let mut gota = Vec::new();
    for i in 0..=20 {
        let a = std::f64::consts::PI * (1.08 - 1.16 * i as f64 / 20.);
        gota.push([(0.34 * a.cos()) as f32, (-0.10 - 0.34 * a.sin()) as f32]);
    }
    gota.push([0., 0.5]);
    let area = |c: &[[f32; 2]]| -> f32 {
        c.iter()
            .zip(c.iter().cycle().skip(1))
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum()
    };
    let mut hueco: Vec<[f32; 2]> = (0..18)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / 18.;
            [(0.145 * a.cos()) as f32, (-0.10 + 0.145 * a.sin()) as f32]
        })
        .collect();
    if area(&gota) * area(&hueco) > 0. {
        hueco.reverse();
    }
    Shape::WindingPath { contours: vec![gota, hueco] }
}

/// Claves ordenadas y sin duplicados (gana la última): las
/// coreografías calculadas pueden pisar el mismo cuadro.
pub(crate) fn sanear(escalar: Scalar) -> Scalar {
    match escalar {
        Scalar::Animated(mut claves) => {
            claves.sort_by_key(|k| k.frame);
            claves.dedup_by(|a, b| {
                if a.frame == b.frame {
                    b.value = a.value;
                    b.bezier = a.bezier;
                    true
                } else {
                    false
                }
            });
            Scalar::Animated(claves)
        }
        otra => otra,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn capa_simple(
    id: &str,
    start: u64,
    end: u64,
    shape: Shape,
    paint: Paint,
    x: Scalar,
    y: Scalar,
    w: Scalar,
    h: Scalar,
    rotation: Scalar,
    opacity: Scalar,
    blend: Blend,
) -> Layer {
    Layer {
        id: id.into(),
        start,
        end,
        shape,
        paint,
        x: sanear(x),
        y: sanear(y),
        width: sanear(w),
        height: sanear(h),
        rotation: sanear(rotation),
        opacity: sanear(opacity),
        blend,
    }
}

pub(crate) fn opacidad_claves(claves: &[(u64, f32)]) -> Scalar {
    Scalar::Animated(
        claves.iter().map(|&(f, v)| clave(f, v, EASE_SUAVE)).collect(),
    )
}

pub(crate) fn mezclar(a: [f32; 3], b: [f32; 3], u: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * u)
}

fn luminancia(rgb: [f32; 3]) -> f64 {
    0.2126 * rgb[0] as f64 + 0.7152 * rgb[1] as f64 + 0.0722 * rgb[2] as f64
}

impl MapaMotion {
    pub fn validar(&self) -> Result<(), String> {
        let texto_ok = |s: &str, max: usize| {
            !s.trim().is_empty()
                && s.chars().count() <= max
                && !s.chars().any(char::is_control)
        };
        if !texto_ok(&self.destino, 24)
            || !texto_ok(&self.buscador, 24)
            || !texto_ok(&self.marca, 16)
            || !texto_ok(&self.lema, 40)
            || self.tarjetas.len() > 3
            || self.tarjetas.iter().any(|t| !texto_ok(t, 30))
        {
            return Err(
                "Anuncio de mapa: textos fuera de cotas (destino/buscador ≤24, marca ≤16, lema ≤40, ≤3 tarjetas de ≤30)"
                    .into(),
            );
        }
        for (nombre, s) in [
            ("destino", &self.destino),
            ("buscador", &self.buscador),
            ("marca", &self.marca),
            ("lema", &self.lema),
        ] {
            for c in s.chars() {
                if c != ' ' && trazos(c).is_none() {
                    return Err(format!(
                        "Anuncio de mapa: el carácter «{c}» de {nombre} no está en la fuente propia"
                    ));
                }
            }
        }
        for t in &self.tarjetas {
            for c in t.chars() {
                if c != ' ' && trazos(c).is_none() {
                    return Err(format!(
                        "Anuncio de mapa: el carácter «{c}» de una tarjeta no está en la fuente propia"
                    ));
                }
            }
        }
        let color_ok = |c: [f32; 3]| c.iter().all(|v| v.is_finite() && (0. ..=1.).contains(v));
        if ![self.fondo, self.calle, self.ruta, self.acento, self.texto]
            .iter()
            .all(|&c| color_ok(c))
        {
            return Err("Anuncio de mapa: colores fuera de 0..=1".into());
        }
        if !(90..=1800).contains(&self.duracion)
            || self.duracion < 6 * self.fps as u64
            || self.duracion > 60 * self.fps as u64
            || !(12..=60).contains(&self.fps)
            || !(40..=220).contains(&self.bpm)
            || !(0.4..=2.2).contains(&self.ancho)
        {
            return Err(
                "Anuncio de mapa fuera de cotas (duración 6..=60 s, fps 12..=60, BPM 40..=220, ancho 0.4..=2.2)"
                    .into(),
            );
        }
        Ok(())
    }

    /// Cortes de fase ajustados a la rejilla de beats.
    fn cortes(&self) -> (Vec<u64>, f64, f64) {
        let beat = self.fps as f64 * 60. / self.bpm as f64;
        let mut error_max = 0f64;
        let cortes = [0.10, 0.30, 0.50, 0.72]
            .iter()
            .map(|f| {
                let ideal = f * self.duracion as f64;
                let ajustado = (ideal / beat).round() * beat;
                error_max = error_max.max((ajustado - ideal).abs() / self.fps as f64 * 1000.);
                (ajustado.round() as u64).clamp(12, self.duracion - 24)
            })
            .collect();
        (cortes, beat, error_max)
    }

    /// Genera la escena completa y su informe de QC. Determinista:
    /// mismos parámetros, mismas capas bit a bit.
    pub fn generar(&self) -> Result<(Scene, InformeMapa), String> {
        self.validar()?;
        let d = self.duracion;
        let (cortes, beat, error_ritmo) = self.cortes();
        let (c1, c2, c3, c4) = (cortes[0], cortes[1], cortes[2], cortes[3]);
        let origen = [-0.52f64, 0.48];
        let destino_p = [0.36f64, -0.30];
        let camara = Camara {
            puntos: vec![
                (0, 0.52, [0., 0.08], 0.),
                (c1, 0.60, [-0.08, 0.10], 0.),
                (c2, 0.72, [-0.18, 0.16], 0.),
                (c3, 1.62, destino_p, 0.),
                (c4, 1.12, [-0.05, 0.05], 0.),
                (d, 1.34, destino_p, 0.),
            ],
            cortes: cortes.clone(),
            orbita: (c3, c4),
        };
        let mut capas: Vec<Layer> = Vec::new();
        let mut azar = Azar(self.semilla ^ 0x9E3779B9);

        // Fondo con degradado propio (tinta → tinta profunda).
        capas.push(capa_simple(
            "mapa:fondo", 0, d,
            Shape::RoundedRect { radius: 0. },
            Paint::Linear {
                from: mezclar(self.fondo, self.calle, 0.35),
                to: self.fondo,
                angle: 115.,
            },
            Scalar::Constant(0.), Scalar::Constant(0.),
            Scalar::Constant(2.6), Scalar::Constant(2.6),
            Scalar::Constant(0.), Scalar::Constant(1.), Blend::Normal,
        ));

        // ---- mapa procedural (sigue a la cámara) ----
        let capa_de_mapa = |id: &str,
                            shape: Shape,
                            paint: Paint,
                            opacity: Scalar,
                            blend: Blend|
         -> Layer {
            let cam = &camara;
            capa_simple(
                id, 0, d, shape, paint,
                hornear(0, d, 3, |t| cam.capa_mapa(t).0),
                hornear(0, d, 3, |t| cam.capa_mapa(t).1),
                hornear(0, d, 3, |t| cam.capa_mapa(t).2),
                hornear(0, d, 3, |t| cam.capa_mapa(t).2),
                hornear(0, d, 3, |t| cam.capa_mapa(t).3),
                opacity, blend,
            )
        };
        // Parque y río: manchas suaves bajo las calles.
        let parque = mezclar(self.fondo, [0.05, 0.32, 0.14], 0.55);
        capas.push(capa_de_mapa(
            "mapa:parque",
            Shape::WindingPath {
                contours: vec![contorno_mapa(&[
                    [-0.95, -0.75], [-0.35, -0.95], [-0.15, -0.45],
                    [-0.45, -0.15], [-0.95, -0.25],
                ])],
            },
            Paint::Solid { rgb: parque },
            Scalar::Constant(0.8), Blend::Normal,
        ));
        let rio = mezclar(self.fondo, [0.04, 0.22, 0.42], 0.7);
        capas.push(capa_de_mapa(
            "mapa:rio",
            Shape::WindingStroke {
                contours: vec![contorno_mapa(&[
                    [-1.15, 0.95], [-0.6, 0.72], [-0.1, 0.88],
                    [0.45, 0.66], [1.15, 0.9],
                ])],
                width: 0.04,
            },
            Paint::Solid { rgb: rio },
            Scalar::Constant(0.85), Blend::Normal,
        ));
        // Manzanas: bloques entre calles, tono apenas levantado.
        let mut manzanas = Vec::new();
        for gx in 0..6 {
            for gy in 0..7 {
                if azar.sig() < 0.22 {
                    continue;
                }
                let x = -0.92 + gx as f32 * 0.34 + azar.rango(-0.02, 0.02);
                let y = -1.02 + gy as f32 * 0.32 + azar.rango(-0.02, 0.02);
                let (w, h) = (azar.rango(0.16, 0.24), azar.rango(0.14, 0.22));
                manzanas.push(contorno_mapa(&[
                    [x, y], [x + w, y], [x + w, y + h], [x, y + h],
                ]));
            }
        }
        manzanas.truncate(60);
        capas.push(capa_de_mapa(
            "mapa:manzanas",
            Shape::WindingPath { contours: manzanas },
            Paint::Solid { rgb: mezclar(self.fondo, self.calle, 0.8) },
            Scalar::Constant(0.75), Blend::Normal,
        ));
        // Calles menores: rejilla con jitter de semilla + diagonales.
        let mut menores: Vec<Vec<[f32; 2]>> = Vec::new();
        for i in 0..7 {
            let x = -1.02 + i as f32 * 0.34;
            let j = azar.rango(-0.05, 0.05);
            menores.push(contorno_mapa(&[
                [x + j, -1.18], [x - j, -0.3], [x + j * 0.5, 0.45], [x, 1.18],
            ]));
            let y = -1.05 + i as f32 * 0.34;
            let j = azar.rango(-0.05, 0.05);
            menores.push(contorno_mapa(&[
                [-1.18, y + j], [-0.35, y - j], [0.4, y + j * 0.5], [1.18, y],
            ]));
        }
        menores.push(contorno_mapa(&[[-1.18, -1.1], [0.1, 0.05], [1.18, 0.75]]));
        menores.push(contorno_mapa(&[[-1.18, 0.55], [-0.2, -0.35], [0.7, -1.18]]));
        capas.push(capa_de_mapa(
            "mapa:calles",
            Shape::WindingStroke { contours: menores, width: 0.010 },
            Paint::Solid { rgb: self.calle },
            Scalar::Constant(0.9), Blend::Normal,
        ));
        // Avenidas: dos ejes anchos y un anillo, más luminosos.
        let avenida = mezclar(self.calle, self.texto, 0.35);
        let mut anillo = Vec::new();
        for i in 0..10 {
            let a = std::f64::consts::TAU * i as f64 / 10.;
            anillo.push([(0.78 * a.cos()) as f32, (0.85 * a.sin()) as f32]);
        }
        anillo.push(anillo[0]);
        capas.push(capa_de_mapa(
            "mapa:avenidas",
            Shape::WindingStroke {
                contours: vec![
                    contorno_mapa(&[[-1.18, -0.12], [0., -0.12], [1.18, -0.12]]),
                    contorno_mapa(&[[0.08, -1.18], [0.08, 0.], [0.08, 1.18]]),
                    contorno_mapa(&anillo),
                ],
                width: 0.020,
            },
            Paint::Solid { rgb: avenida },
            Scalar::Constant(0.95), Blend::Normal,
        ));

        // ---- ruta luminosa que se dibuja segmento a segmento ----
        let ruta_pts: Vec<[f64; 2]> = vec![
            origen,
            [-0.52, 0.05],
            [-0.18, 0.05],
            [-0.18, -0.12],
            [0.08, -0.12],
            [0.08, -0.30],
            destino_p,
        ];
        // Subdivide a tramos de arco parecido para el dibujo progresivo.
        let mut tramos: Vec<([f64; 2], [f64; 2])> = Vec::new();
        for par in ruta_pts.windows(2) {
            let (a, b) = (par[0], par[1]);
            let largo = (b[0] - a[0]).hypot(b[1] - a[1]);
            let n = ((largo / 0.16).ceil() as usize).max(1);
            for i in 0..n {
                let u0 = i as f64 / n as f64;
                let u1 = (i + 1) as f64 / n as f64;
                tramos.push((
                    [a[0] + (b[0] - a[0]) * u0, a[1] + (b[1] - a[1]) * u0],
                    [a[0] + (b[0] - a[0]) * u1, a[1] + (b[1] - a[1]) * u1],
                ));
            }
        }
        let dibujo0 = c2 + (c3 - c2) / 6;
        let dibujo1 = c3 - (c3 - c2) / 8;
        for (i, (a, b)) in tramos.iter().enumerate() {
            let aparece = dibujo0
                + ((dibujo1 - dibujo0) as f64 * i as f64 / tramos.len() as f64) as u64;
            for (sufijo, grosor, alfa, blend) in [
                ("glow", 0.055f32, 0.35f32, Blend::Add),
                ("core", 0.020f32, 1.0f32, Blend::Normal),
            ] {
                let cam = &camara;
                let (a, b) = (*a, *b);
                // Segmento en lienzo: centro, largo y ángulo por cuadro.
                let seg = |t: u64| {
                    let pa = cam.punto(t, a);
                    let pb = cam.punto(t, b);
                    let medio = [(pa[0] + pb[0]) / 2., (pa[1] + pb[1]) / 2.];
                    let largo = (pb[0] - pa[0]).hypot(pb[1] - pa[1]).max(0.001);
                    let ang = (pb[1] - pa[1]).atan2(pb[0] - pa[0]).to_degrees();
                    (medio, largo, ang)
                };
                capas.push(capa_simple(
                    &format!("mapa:ruta-{sufijo}-{i}"),
                    aparece, d,
                    Shape::Line { width: grosor },
                    Paint::Solid { rgb: self.ruta },
                    hornear(aparece, d, 3, |t| seg(t).0[0]),
                    hornear(aparece, d, 3, |t| seg(t).0[1]),
                    hornear(aparece, d, 3, |t| seg(t).1),
                    Scalar::Constant(1.),
                    hornear(aparece, d, 3, |t| seg(t).2),
                    opacidad_claves(&[(0, 0.), (4, alfa), (d - aparece - 1, alfa)]),
                    blend,
                ));
            }
        }
        // Viajero: punto luminoso que recorre la ruta ya dibujada.
        {
            let cam = &camara;
            let total: f64 = tramos
                .iter()
                .map(|(a, b)| (b[0] - a[0]).hypot(b[1] - a[1]))
                .sum();
            let posicion = |t: u64| -> [f32; 2] {
                let u = if t < dibujo1 {
                    (t.saturating_sub(dibujo0)) as f64
                        / (dibujo1 - dibujo0).max(1) as f64
                } else {
                    // Tras llegar, pulsa sobre el destino.
                    1.0
                };
                let mut resto = u.clamp(0., 1.) * total;
                for (a, b) in &tramos {
                    let largo = (b[0] - a[0]).hypot(b[1] - a[1]);
                    if resto <= largo {
                        let f = if largo > 0. { resto / largo } else { 0. };
                        return cam.punto(
                            t,
                            [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f],
                        );
                    }
                    resto -= largo;
                }
                cam.punto(t, destino_p)
            };
            for (sufijo, tam, alfa, blend) in [
                ("glow", 0.11f32, 0.5f32, Blend::Add),
                ("core", 0.045f32, 1.0f32, Blend::Normal),
            ] {
                capas.push(capa_simple(
                    &format!("mapa:viajero-{sufijo}"),
                    dibujo0, d,
                    Shape::Ellipse,
                    Paint::Solid { rgb: mezclar(self.ruta, self.texto, 0.4) },
                    hornear(dibujo0, d, 3, |t| posicion(t)[0]),
                    hornear(dibujo0, d, 3, |t| posicion(t)[1]),
                    Scalar::Constant(tam), Scalar::Constant(tam),
                    Scalar::Constant(0.),
                    Scalar::Constant(alfa), blend,
                ));
            }
        }
        // Origen: punto con anillo.
        {
            let cam = &camara;
            capas.push(capa_simple(
                "mapa:origen", c2, d, Shape::Ellipse,
                Paint::Solid { rgb: self.texto },
                hornear(c2, d, 3, |t| cam.punto(t, origen)[0]),
                hornear(c2, d, 3, |t| cam.punto(t, origen)[1]),
                Scalar::Constant(0.05), Scalar::Constant(0.05),
                Scalar::Constant(0.), Scalar::Constant(1.), Blend::Normal,
            ));
        }
        // Pin de destino: cae al llegar la ruta, con glow y anillos.
        {
            let cam = &camara;
            let cae = dibujo1;
            let base = |t: u64| cam.punto(t, destino_p);
            // Glow neón tras el pin (pulso al ritmo).
            capas.push(capa_simple(
                "mapa:pin-glow", cae, d, Shape::Ellipse,
                Paint::Solid { rgb: self.acento },
                hornear(cae, d, 3, |t| base(t)[0]),
                hornear(cae, d, 3, |t| base(t)[1] - 0.07),
                hornear(cae, d, 3, |t| {
                    0.21 + 0.035 * ((t as f64 / beat) * std::f64::consts::TAU).sin() as f32
                }),
                hornear(cae, d, 3, |t| {
                    0.21 + 0.035 * ((t as f64 / beat) * std::f64::consts::TAU).sin() as f32
                }),
                Scalar::Constant(0.),
                opacidad_claves(&[(0, 0.), (6, 0.22), (d - cae - 1, 0.22)]),
                Blend::Add,
            ));
            // Anillos que se expanden en cada beat tras la caída.
            for k in 0..3u64 {
                let t0 = cae + (k as f64 * beat) as u64;
                if t0 + 20 >= d {
                    break;
                }
                capas.push(capa_simple(
                    &format!("mapa:pin-anillo-{k}"), t0, t0 + 22,
                    Shape::WindingStroke {
                        contours: vec![(0..20)
                            .map(|i| {
                                let a = std::f64::consts::TAU * i as f64 / 20.;
                                [(0.5 * a.cos()) as f32, (0.5 * a.sin()) as f32]
                            })
                            .collect()],
                        width: 0.012,
                    },
                    Paint::Solid { rgb: self.acento },
                    hornear(t0, t0 + 22, 3, |t| base(t)[0]),
                    hornear(t0, t0 + 22, 3, |t| base(t)[1]),
                    Scalar::Animated(vec![
                        clave(0, 0.08, EASE_SALIDA),
                        clave(21, 0.34, EASE_SALIDA),
                    ]),
                    Scalar::Animated(vec![
                        clave(0, 0.05, EASE_SALIDA),
                        clave(21, 0.20, EASE_SALIDA),
                    ]),
                    Scalar::Constant(0.),
                    opacidad_claves(&[(0, 0.85), (21, 0.)]),
                    Blend::Screen,
                ));
            }
            // Cuerpo del pin con caída y rebote.
            let rebote = |t: u64| -> f32 {
                let u = (t - cae) as f64;
                if u >= 18. {
                    0.
                } else {
                    let f = u / 18.;
                    (-0.22 * (1. - f) * (1. - f) + 0.03 * (f * 9.).sin() * (1. - f))
                        as f32
                }
            };
            capas.push(capa_simple(
                "mapa:pin", cae, d, forma_pin(),
                Paint::Linear {
                    from: mezclar(self.acento, self.texto, 0.25),
                    to: self.acento,
                    angle: 100.,
                },
                hornear(cae, d, 3, |t| base(t)[0]),
                hornear(cae, d, 3, |t| base(t)[1] - 0.085 + rebote(t)),
                Scalar::Animated(vec![
                    clave(0, 0.13, EASE_SALIDA),
                    clave(10, 0.185, EASE_SALIDA),
                    clave(18, 0.17, EASE_SUAVE),
                    clave(d - cae - 1, 0.17, EASE_SUAVE),
                ]),
                Scalar::Animated(vec![
                    clave(0, 0.15, EASE_SALIDA),
                    clave(10, 0.215, EASE_SALIDA),
                    clave(18, 0.20, EASE_SUAVE),
                    clave(d - cae - 1, 0.20, EASE_SUAVE),
                ]),
                Scalar::Constant(0.),
                Scalar::Constant(1.), Blend::Normal,
            ));
        }

        // ---- intro: velo oscuro, pin-logo que cae y marca ----
        capas.push(capa_simple(
            "mapa:velo", 0, c2,
            Shape::RoundedRect { radius: 0. },
            Paint::Solid { rgb: self.fondo },
            Scalar::Constant(0.), Scalar::Constant(0.),
            Scalar::Constant(2.6), Scalar::Constant(2.6),
            Scalar::Constant(0.),
            opacidad_claves(&[
                (0, 0.72),
                (c1 - 1, 0.55),
                (c2 - 1, 0.0),
            ]),
            Blend::Normal,
        ));
        {
            // Caída con rebote y pop en el primer beat.
            let caida = (beat * 1.5) as u64;
            capas.push(capa_simple(
                "mapa:logo-glow", 0, c1 + 12, Shape::Ellipse,
                Paint::Solid { rgb: self.acento },
                Scalar::Constant(0.),
                Scalar::Animated(vec![
                    clave(0, -0.55, EASE_SALIDA),
                    clave(caida, -0.16, EASE_SALIDA),
                    clave(c1 + 11, -0.16, EASE_SUAVE),
                ]),
                Scalar::Animated(vec![
                    clave(0, 0.2, EASE_SALIDA),
                    clave(caida, 0.40, EASE_SALIDA),
                    clave(c1 + 11, 0.40, EASE_SUAVE),
                ]),
                Scalar::Animated(vec![
                    clave(0, 0.2, EASE_SALIDA),
                    clave(caida, 0.40, EASE_SALIDA),
                    clave(c1 + 11, 0.40, EASE_SUAVE),
                ]),
                Scalar::Constant(0.),
                opacidad_claves(&[(0, 0.), (caida, 0.35), (c1 + 11, 0.)]),
                Blend::Add,
            ));
            capas.push(capa_simple(
                "mapa:logo-pin", 0, c1 + 12, forma_pin(),
                Paint::Linear {
                    from: mezclar(self.acento, self.texto, 0.3),
                    to: self.acento,
                    angle: 100.,
                },
                Scalar::Constant(0.),
                Scalar::Animated(vec![
                    clave(0, -0.62, EASE_SALIDA),
                    clave(caida, -0.16, EASE_SALIDA),
                    clave(caida + 6, -0.13, EASE_SUAVE),
                    clave(caida + 12, -0.16, EASE_SUAVE),
                    clave(c1 + 11, -0.30, EASE_SUAVE),
                ]),
                Scalar::Animated(vec![
                    clave(0, 0.30, EASE_SALIDA),
                    clave(caida, 0.36, EASE_SALIDA),
                    clave(c1 + 11, 0.30, EASE_SUAVE),
                ]),
                Scalar::Animated(vec![
                    clave(0, 0.35, EASE_SALIDA),
                    clave(caida, 0.42, EASE_SALIDA),
                    clave(c1 + 11, 0.35, EASE_SUAVE),
                ]),
                Scalar::Constant(0.),
                opacidad_claves(&[(0, 1.), (c1 - 1, 1.), (c1 + 11, 0.)]),
                Blend::Normal,
            ));
            capas.push(capa_texto(
                "mapa:logo-marca", &self.marca,
                Scalar::Constant(0.),
                Scalar::Animated(vec![
                    clave(0, 0.22, EASE_SALIDA),
                    clave(caida + 8, 0.14, EASE_SALIDA),
                    clave(c1 + 11, 0.08, EASE_SUAVE),
                ]),
                0.085, self.texto, 0.011, 0, c1 + 12,
                opacidad_claves(&[(0, 0.), (caida + 8, 1.), (c1 + 11, 0.)]),
                Blend::Normal,
            )?);
        }

        // ---- buscador con tecleo ----
        {
            let ancho_barra = (self.ancho * 0.96).min(1.02);
            let y_barra = -0.36f32;
            let entra = c1;
            let sale = c3 + (c4 - c3) / 3;
            let y_anim = |extra: f32| {
                Scalar::Animated(vec![
                    clave(0, y_barra - 0.16 + extra, EASE_SALIDA),
                    clave(12, y_barra + extra, EASE_SALIDA),
                    clave(sale - entra - 13, y_barra + extra, EASE_SUAVE),
                    clave(sale - entra - 1, y_barra - 0.16 + extra, EASE_SUAVE),
                ])
            };
            let op_barra = opacidad_claves(&[
                (0, 0.),
                (10, 1.),
                (sale - entra - 11, 1.),
                (sale - entra - 1, 0.),
            ]);
            // Sombra y cuerpo de la barra.
            capas.push(capa_simple(
                "mapa:buscador-sombra", entra, sale,
                Shape::RoundedRect { radius: 0.42 },
                Paint::Solid { rgb: [0., 0., 0.] },
                Scalar::Constant(0.012), y_anim(0.016),
                Scalar::Constant(ancho_barra), Scalar::Constant(0.105),
                Scalar::Constant(0.),
                opacidad_claves(&[
                    (0, 0.),
                    (10, 0.45),
                    (sale - entra - 11, 0.45),
                    (sale - entra - 1, 0.),
                ]),
                Blend::Normal,
            ));
            capas.push(capa_simple(
                "mapa:buscador", entra, sale,
                Shape::RoundedRect { radius: 0.42 },
                Paint::Linear {
                    from: mezclar(self.fondo, self.texto, 0.16),
                    to: mezclar(self.fondo, self.texto, 0.07),
                    angle: 90.,
                },
                Scalar::Constant(0.), y_anim(0.),
                Scalar::Constant(ancho_barra), Scalar::Constant(0.105),
                Scalar::Constant(0.), op_barra.clone(), Blend::Normal,
            ));
            // Lupa propia: círculo + mango, en acento.
            let x_lupa = -ancho_barra / 2. + 0.055;
            capas.push(capa_simple(
                "mapa:buscador-lupa", entra, sale,
                Shape::WindingStroke {
                    contours: vec![
                        (0..18)
                            .map(|i| {
                                let a = std::f64::consts::TAU * i as f64 / 18.;
                                [
                                    (-0.08 + 0.30 * a.cos()) as f32,
                                    (-0.08 + 0.30 * a.sin()) as f32,
                                ]
                            })
                            .collect(),
                        vec![[0.14, 0.14], [0.28, 0.28], [0.42, 0.42]],
                    ],
                    width: 0.008,
                },
                Paint::Solid { rgb: self.acento },
                Scalar::Constant(x_lupa), y_anim(0.),
                Scalar::Constant(0.075), Scalar::Constant(0.075),
                Scalar::Constant(0.), op_barra.clone(), Blend::Normal,
            ));
            // Texto: reposo → tecleo carácter a carácter → destino.
            // La letra se escala para que el destino quepa entre
            // la lupa y el botón (medido por la revisión de diseño).
            let disponible = ancho_barra - 0.105 - 0.115;
            let alto_letra = (disponible
                / (self.destino.chars().count().max(1) as f32 * AVANCE))
                .min(0.042);
            let x_texto0 = -ancho_barra / 2. + 0.105;
            let tecleo0 = entra + 16;
            let por_caracter = ((c2 - tecleo0) as f64
                / (self.destino.chars().count() as f64 + 2.))
                .max(2.);
            let tecleo_fin =
                tecleo0 + (por_caracter * self.destino.chars().count() as f64) as u64;
            capas.push(capa_texto(
                "mapa:buscador-reposo", &self.buscador,
                Scalar::Constant(
                    x_texto0 + ancho_texto(&self.buscador, alto_letra) / 2.,
                ),
                y_anim(0.), alto_letra,
                mezclar(self.texto, self.fondo, 0.45), 0.005,
                entra, tecleo0 + 4,
                opacidad_claves(&[
                    (0, 0.),
                    (10, 0.85),
                    (tecleo0 - entra, 0.85),
                    (tecleo0 - entra + 3, 0.),
                ]),
                Blend::Normal,
            )?);
            for (i, c) in self.destino.chars().enumerate() {
                let aparece = tecleo0 + (por_caracter * i as f64) as u64;
                let x = x_texto0 + (i as f32 + 0.5) * AVANCE * alto_letra;
                capas.push(capa_texto(
                    &format!("mapa:tecleo-{i}"),
                    &c.to_string(),
                    Scalar::Constant(x), y_anim(0.), alto_letra,
                    self.texto, 0.0055, aparece, sale,
                    opacidad_claves(&[
                        (0, 0.),
                        (2, 1.),
                        (sale - aparece - 11, 1.),
                        (sale - aparece - 1, 0.),
                    ]),
                    Blend::Normal,
                )?);
            }
            // Cursor que avanza y parpadea al ritmo.
            let x_cursor = |t: u64| -> f32 {
                let n = if t <= tecleo0 {
                    0.
                } else {
                    (((t - tecleo0) as f64 / por_caracter) as f32)
                        .min(self.destino.chars().count() as f32)
                };
                x_texto0 + n * AVANCE * alto_letra + 0.012
            };
            capas.push(capa_simple(
                "mapa:buscador-cursor", entra, sale,
                Shape::RoundedRect { radius: 0.3 },
                Paint::Solid { rgb: self.ruta },
                hornear(entra, sale, 2, x_cursor),
                y_anim(0.),
                Scalar::Constant(0.006), Scalar::Constant(0.052),
                Scalar::Constant(0.),
                hornear(entra, sale, 2, |t| {
                    let parpadeo =
                        if ((t as f64 / beat) % 1.) < 0.55 { 1. } else { 0.15 };
                    let borde = if t < entra + 10 || t > sale - 11 {
                        0.
                    } else {
                        1.
                    };
                    parpadeo * borde
                }),
                Blend::Screen,
            ));
            // Botón «Ir» que se enciende al terminar de teclear.
            let x_boton = ancho_barra / 2. - 0.062;
            capas.push(capa_simple(
                "mapa:buscador-boton", entra, sale,
                Shape::RoundedRect { radius: 0.45 },
                Paint::Solid { rgb: self.acento },
                Scalar::Constant(x_boton), y_anim(0.),
                Scalar::Animated(vec![
                    clave(0, 0.10, EASE_SUAVE),
                    clave(tecleo_fin - entra, 0.10, EASE_SUAVE),
                    clave(tecleo_fin - entra + 5, 0.115, EASE_SALIDA),
                    clave(tecleo_fin - entra + 11, 0.10, EASE_SUAVE),
                    clave(sale - entra - 1, 0.10, EASE_SUAVE),
                ]),
                Scalar::Constant(0.072),
                Scalar::Constant(0.),
                opacidad_claves(&[
                    (0, 0.),
                    (10, 0.35),
                    (tecleo_fin - entra, 0.35),
                    (tecleo_fin - entra + 5, 1.),
                    (sale - entra - 11, 1.),
                    (sale - entra - 1, 0.),
                ]),
                Blend::Normal,
            ));
            capas.push(capa_texto(
                "mapa:buscador-ir", "Ir",
                Scalar::Constant(x_boton), y_anim(0.), 0.036,
                self.texto, 0.005, entra, sale,
                op_barra, Blend::Normal,
            )?);
        }

        // ---- tarjetas UI flotantes con perspectiva simulada ----
        // Entran en beats sucesivos, orbitan con escorzo (ancho·cos),
        // rotación, sombra desplazada y flotación con parallax: la
        // lectura 3D es determinista y queda en claves revisables.
        for (i, tarjeta) in self.tarjetas.iter().enumerate() {
            let entra = c3 + (i as f64 * beat) as u64;
            let sale = (c4 + (beat * 1.5) as u64).min(d - 6);
            if entra + 24 >= sale {
                break;
            }
            let lado = if i % 2 == 0 { -1. } else { 1. };
            let x_base = lado * self.ancho * 0.12;
            let y_base = -0.24 + i as f32 * 0.21;
            let ancho_t = (self.ancho * 0.74).min(0.52);
            let fase = i as f64 * 1.7;
            let estado = |t: u64| -> (f32, f32, f32, f32, f32) {
                // (x, y, escorzo, rotación, opacidad)
                let u_in = suavizar((t.saturating_sub(entra)) as f64 / 14.);
                let u_out = suavizar((sale.saturating_sub(t)) as f64 / 12.);
                let presencia = u_in.min(u_out) as f32;
                let orbita = ((t as f64 / beat) * 0.9 + fase).sin();
                let x = x_base + lado * 0.22 * (1. - presencia)
                    + (0.018 * orbita) as f32;
                let y = y_base
                    + (0.014 * ((t as f64 / beat) * 1.3 + fase).cos()) as f32
                    - 0.05 * (1. - presencia);
                let escorzo = (0.86 + 0.14 * orbita.abs()) as f32;
                let rot = (lado as f64 * 5. * orbita) as f32 * presencia;
                (x, y, escorzo, rot, presencia)
            };
            let dur_t = sale - entra;
            // Sombra desplazada (profundidad).
            capas.push(capa_simple(
                &format!("mapa:tarjeta-{i}-sombra"), entra, sale,
                Shape::RoundedRect { radius: 0.16 },
                Paint::Solid { rgb: [0., 0., 0.] },
                hornear(entra, sale, 3, |t| estado(t).0 + 0.018),
                hornear(entra, sale, 3, |t| estado(t).1 + 0.024),
                hornear(entra, sale, 3, |t| ancho_t * estado(t).2),
                Scalar::Constant(0.125),
                hornear(entra, sale, 3, |t| estado(t).3),
                hornear(entra, sale, 3, |t| estado(t).4 * 0.5),
                Blend::Normal,
            ));
            // Cuerpo con borde luminoso (glow fino en Screen).
            capas.push(capa_simple(
                &format!("mapa:tarjeta-{i}-borde"), entra, sale,
                Shape::RoundedRect { radius: 0.16 },
                Paint::Solid { rgb: self.ruta },
                hornear(entra, sale, 3, |t| estado(t).0),
                hornear(entra, sale, 3, |t| estado(t).1),
                hornear(entra, sale, 3, |t| ancho_t * estado(t).2 + 0.008),
                Scalar::Constant(0.133),
                hornear(entra, sale, 3, |t| estado(t).3),
                hornear(entra, sale, 3, |t| estado(t).4 * 0.55),
                Blend::Screen,
            ));
            capas.push(capa_simple(
                &format!("mapa:tarjeta-{i}"), entra, sale,
                Shape::RoundedRect { radius: 0.16 },
                Paint::Linear {
                    from: mezclar(self.fondo, self.texto, 0.20),
                    to: mezclar(self.fondo, self.texto, 0.09),
                    angle: 100.,
                },
                hornear(entra, sale, 3, |t| estado(t).0),
                hornear(entra, sale, 3, |t| estado(t).1),
                hornear(entra, sale, 3, |t| ancho_t * estado(t).2),
                Scalar::Constant(0.125),
                hornear(entra, sale, 3, |t| estado(t).3),
                hornear(entra, sale, 3, |t| estado(t).4),
                Blend::Normal,
            ));
            // Icono propio según orden: pin, ruta, reloj.
            let icono = match i {
                0 => forma_pin(),
                1 => Shape::WindingStroke {
                    contours: vec![vec![
                        [-0.4, 0.35], [-0.4, -0.1], [0.05, -0.1],
                        [0.05, -0.35], [0.4, -0.35],
                    ]],
                    width: 0.02,
                },
                _ => Shape::WindingStroke {
                    contours: vec![
                        (0..18)
                            .map(|k| {
                                let a = std::f64::consts::TAU * k as f64 / 18.;
                                [(0.42 * a.cos()) as f32, (0.42 * a.sin()) as f32]
                            })
                            .collect(),
                        vec![[0., 0.], [0., -0.15], [0., -0.3]],
                        vec![[0., 0.], [0.11, 0.05], [0.22, 0.1]],
                    ],
                    width: 0.02,
                },
            };
            capas.push(capa_simple(
                &format!("mapa:tarjeta-{i}-icono"), entra, sale, icono,
                Paint::Solid { rgb: self.acento },
                hornear(entra, sale, 3, |t| {
                    estado(t).0 - ancho_t * estado(t).2 / 2. + 0.055
                }),
                hornear(entra, sale, 3, |t| estado(t).1),
                Scalar::Constant(0.07), Scalar::Constant(0.085),
                hornear(entra, sale, 3, |t| estado(t).3),
                hornear(entra, sale, 3, |t| estado(t).4),
                Blend::Normal,
            ));
            // Texto de la tarjeta (sigue posición y rotación).
            let alto_t = 0.038f32;
            let ancho_texto_t = ancho_texto(tarjeta, alto_t)
                .min(ancho_t - 0.17);
            let alto_ajustado = alto_t * (ancho_texto_t
                / ancho_texto(tarjeta, alto_t).max(0.001));
            let mut texto_capa = capa_texto(
                &format!("mapa:tarjeta-{i}-texto"), tarjeta,
                hornear(entra, sale, 3, |t| estado(t).0 + 0.045),
                hornear(entra, sale, 3, |t| estado(t).1),
                alto_ajustado, self.texto, 0.0045, entra, sale,
                hornear(entra, sale, 3, |t| estado(t).4),
                Blend::Normal,
            )?;
            texto_capa.rotation = hornear(entra, sale, 3, |t| estado(t).3);
            let _ = dur_t;
            capas.push(texto_capa);
        }

        // ---- lema cinético: palabra por beat, con glow neón ----
        {
            let palabras: Vec<&str> = self.lema.split_whitespace().collect();
            let alto_lema = 0.072f32;
            // Ancho total con espacios; si no cabe, escala la letra.
            let ancho_total = ancho_texto(&self.lema, alto_lema);
            let alto = if ancho_total > self.ancho * 0.92 {
                alto_lema * (self.ancho * 0.92 / ancho_total)
            } else {
                alto_lema
            };
            let mut x = -ancho_texto(&self.lema, alto) / 2.;
            for (i, palabra) in palabras.iter().enumerate() {
                let ancho_p = ancho_texto(palabra, alto);
                let entra = c4 + (i as f64 * beat) as u64;
                if entra + 8 >= d {
                    break;
                }
                let centro = x + ancho_p / 2.;
                // Glow: copia de trazo grueso aditiva detrás.
                capas.push(capa_texto(
                    &format!("mapa:lema-glow-{i}"), palabra,
                    Scalar::Constant(centro),
                    Scalar::Animated(vec![
                        clave(0, 0.40, EASE_SALIDA),
                        clave(8, 0.34, EASE_SALIDA),
                        clave(d - entra - 1, 0.34, EASE_SUAVE),
                    ]),
                    alto, self.ruta, 0.016, entra, d,
                    opacidad_claves(&[
                        (0, 0.),
                        (6, 0.55),
                        (d - entra - 1, 0.55),
                    ]),
                    Blend::Add,
                )?);
                capas.push(capa_texto(
                    &format!("mapa:lema-{i}"), palabra,
                    Scalar::Constant(centro),
                    Scalar::Animated(vec![
                        clave(0, 0.40, EASE_SALIDA),
                        clave(8, 0.34, EASE_SALIDA),
                        clave(d - entra - 1, 0.34, EASE_SUAVE),
                    ]),
                    alto, self.texto, 0.0085, entra, d,
                    opacidad_claves(&[(0, 0.), (5, 1.), (d - entra - 1, 1.)]),
                    Blend::Normal,
                )?);
                x += ancho_p + AVANCE * alto;
            }
        }

        // Destellos de corte: un velo luminoso breve en cada corte.
        for (i, &c) in cortes.iter().enumerate() {
            capas.push(capa_simple(
                &format!("mapa:corte-{i}"), c, (c + 6).min(d),
                Shape::RoundedRect { radius: 0. },
                Paint::Solid { rgb: self.texto },
                Scalar::Constant(0.), Scalar::Constant(0.),
                Scalar::Constant(2.6), Scalar::Constant(2.6),
                Scalar::Constant(0.),
                opacidad_claves(&[(0, 0.16), (5, 0.)]),
                Blend::Screen,
            ));
        }

        let escena = Scene { layers: capas, shutter: 0., temporal_samples: 1, ..Default::default() };
        escena.validate().map_err(|e| format!("Anuncio de mapa: {e}"))?;
        let (lt, lf) = (luminancia(self.texto), luminancia(self.fondo));
        let contraste = (lt.max(lf) + 0.05) / (lt.min(lf) + 0.05);
        Ok((
            escena.clone(),
            InformeMapa {
                capas: escena.layers.len(),
                cortes,
                cuadros_por_beat: beat,
                error_ritmo_max_ms: error_ritmo,
                caracteres_tecleados: self.destino.chars().count(),
                contraste_texto: contraste,
                duracion_s: d as f64 / self.fps as f64,
            },
        ))
    }
}

/// Muestra un cuadro a RGB8 (aproximación gamma 1/2.2 declarada,
/// solo para QC/muestra; la entrega compone en luz lineal).
pub fn muestrear(escena: &Scene, cuadro: u64, w: usize, h: usize) -> Vec<u8> {
    let preparado = escena.prepare(cuadro);
    let mut salida = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let p = preparado.pixel(x, y, w, h, [0., 0., 0., 1.]);
            for c in 0..3 {
                salida[(y * w + x) * 3 + c] =
                    (p[c].clamp(0., 1.).powf(1. / 2.2) * 255.).round() as u8;
            }
        }
    }
    salida
}

/// Huella FNV-1a de un buffer muestreado, para paridad revisión/entrega.
pub fn huella(buffer: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in buffer {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn escena() -> (Scene, InformeMapa) {
        MapaMotion::default().generar().unwrap()
    }

    #[test]
    fn determinista_y_cortes_al_ritmo() {
        let (a, informe) = escena();
        let (b, _) = escena();
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap(),
            "misma plantilla, mismas capas"
        );
        assert!(informe.capas > 60 && informe.capas <= 256, "{informe:?}");
        assert_eq!(informe.cortes.len(), 4);
        // 120 BPM a 30 fps = beat de 15 cuadros: cortes en la rejilla.
        assert!((informe.cuadros_por_beat - 15.).abs() < 1e-9);
        for &c in &informe.cortes {
            assert_eq!(c % 15, 0, "corte {c} fuera de la rejilla de beats");
        }
        assert!(informe.error_ritmo_max_ms <= 250., "{informe:?}");
        assert_eq!(informe.duracion_s, 12.);
        assert!(informe.contraste_texto > 7., "contraste {informe:?}");
        // Otra semilla = otro mapa; otro destino = otro tecleo.
        let mut otro = MapaMotion::default();
        otro.semilla = 99;
        let (c, _) = otro.generar().unwrap();
        assert_ne!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&c).unwrap()
        );
    }

    #[test]
    fn fases_visibles_y_tecleo_progresivo() {
        let (escena, informe) = escena();
        let (c1, c2, c3, c4) = (
            informe.cortes[0],
            informe.cortes[1],
            informe.cortes[2],
            informe.cortes[3],
        );
        let (w, h) = (180usize, 320usize);
        let muestra = |f: u64| muestrear(&escena, f, w, h);
        let energia = |buf: &[u8]| -> u64 { buf.iter().map(|&b| b as u64).sum() };
        // Cada fase compone algo distinto y no vacío.
        let fases = [
            muestra(c1 / 2),
            muestra((c1 + c2) / 2),
            muestra((c2 + c3) / 2),
            muestra((c3 + c4) / 2),
            muestra(359),
        ];
        for (i, f) in fases.iter().enumerate() {
            assert!(energia(f) > 100_000, "fase {i} vacía");
        }
        for par in fases.windows(2) {
            assert_ne!(huella(&par[0]), huella(&par[1]), "fases idénticas");
        }
        // Tecleo: las capas de carácter aparecen en orden creciente.
        let inicios: Vec<u64> = escena
            .layers
            .iter()
            .filter(|l| l.id.starts_with("mapa:tecleo-"))
            .map(|l| l.start)
            .collect();
        assert_eq!(inicios.len(), informe.caracteres_tecleados);
        assert!(inicios.windows(2).all(|p| p[0] < p[1]));
        assert!(inicios[0] > c1 && *inicios.last().unwrap() < c2);
        // Ruta: los tramos aparecen tras el buscador y antes del zoom final.
        let ruta: Vec<u64> = escena
            .layers
            .iter()
            .filter(|l| l.id.starts_with("mapa:ruta-core-"))
            .map(|l| l.start)
            .collect();
        assert!(ruta.len() >= 10);
        assert!(ruta.iter().all(|&s| s > c2 && s < c3));
        // Tarjetas y lema presentes en su fase.
        assert_eq!(
            escena
                .layers
                .iter()
                .filter(|l| l.id.starts_with("mapa:tarjeta-") && l.id.ends_with("-texto"))
                .count(),
            3
        );
        assert_eq!(
            escena
                .layers
                .iter()
                .filter(|l| l.id.starts_with("mapa:lema-") && !l.id.contains("glow"))
                .count(),
            4,
            "«Never miss a turn» palabra a palabra"
        );
        // Paridad revisión/entrega: mismo cuadro, misma huella.
        assert_eq!(huella(&muestra(200)), huella(&muestra(200)));
    }

    #[test]
    fn abstenciones_nombradas() {
        let mut m = MapaMotion::default();
        m.destino = "Casa 🏠".into();
        assert!(m.generar().unwrap_err().contains('🏠'));
        let mut m = MapaMotion::default();
        m.bpm = 999;
        assert!(m.generar().is_err());
        let mut m = MapaMotion::default();
        m.tarjetas = vec!["a".into(), "b".into(), "c".into(), "d".into()];
        assert!(m.generar().is_err());
        let mut m = MapaMotion::default();
        m.ruta = [2., 0., 0.];
        assert!(m.generar().is_err());
        // Acentos y ñ del español sí entran.
        let mut m = MapaMotion::default();
        m.destino = "Niño Jesús, café".into();
        m.lema = "¡No te pierdas!".into();
        assert!(m.generar().is_ok());
    }

    #[test]
    fn fuente_propia_cubre_el_texto_del_anuncio() {
        for c in "Search here Never miss a turn EdiT 0123456789 ·:¡!¿?".chars() {
            assert!(c == ' ' || trazos(c).is_some(), "sin glifo: {c}");
        }
        assert!(ancho_texto("Never", 0.07) > ancho_texto("No", 0.07));
    }
}
