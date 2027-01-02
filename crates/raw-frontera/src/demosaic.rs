//! Demosaic propio de EdiT sobre el plano del sensor ya
//! normalizado (negro/blanco/balance aplicados por la frontera).
//!
//! - Bayer 2×2 RGB: Malvar-He-Cutler 5×5 (corrección de gradiente
//!   lineal publicada; implementación propia, bordes replicados).
//! - X-Trans 6×6 RGB: interpolación ponderada por distancia de los
//!   vecinos del mismo color en ventana 7×7, declarada como tal
//!   (calidad menor que un demosaic X-Trans dedicado; no se finge).
//! - Lineal RGB (3 componentes) y monocromo: paso declarado.
//! - RGBE/CYGM/Quad Bayer y patrones sin los tres colores:
//!   abstención nombrada «patron_no_cubierto».

use crate::{AbstencionRaw, ResultadoRaw};

/// Color de un fotosito del patrón.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorCfa {
    Rojo,
    Verde,
    Azul,
    /// Cuarto color (esmeralda, cian, magenta, amarillo…).
    Otro(char),
}

impl ColorCfa {
    pub fn desde_char(c: char) -> Self {
        match c {
            'R' => Self::Rojo,
            'G' => Self::Verde,
            'B' => Self::Azul,
            otro => Self::Otro(otro),
        }
    }
    fn canal(self) -> Option<usize> {
        match self {
            Self::Rojo => Some(0),
            Self::Verde => Some(1),
            Self::Azul => Some(2),
            Self::Otro(_) => None,
        }
    }
}

/// Patrón de color del sensor (Bayer 2×2, X-Trans 6×6…).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatronCfa {
    pub ancho: usize,
    pub alto: usize,
    /// Color por posición, fila a fila (`alto` × `ancho`).
    pub colores: Vec<ColorCfa>,
}

impl PatronCfa {
    pub fn nuevo(ancho: usize, alto: usize, colores: Vec<ColorCfa>) -> ResultadoRaw<Self> {
        if ancho == 0 || alto == 0 || colores.len() != ancho * alto {
            return Err(AbstencionRaw::nueva(
                "patron_no_cubierto",
                format!(
                    "patrón de sensor {ancho}×{alto} con {} colores: no casa",
                    colores.len()
                ),
                "declarar el patrón real de la cámara en la frontera",
            ));
        }
        Ok(Self {
            ancho,
            alto,
            colores,
        })
    }
    /// Patrón desde su nombre («RGGB», X-Trans de 36 letras…).
    pub fn desde_nombre(nombre: &str) -> ResultadoRaw<Self> {
        let (ancho, alto) = match nombre.len() {
            4 => (2, 2),
            36 => (6, 6),
            _ => {
                return Err(AbstencionRaw::nueva(
                    "patron_no_cubierto",
                    format!(
                        "patrón de sensor «{nombre}» ({} posiciones) fuera del demosaic propio",
                        nombre.len()
                    ),
                    "ampliar el demosaic propio a este patrón con medición, \
                     no interpolar a ciegas",
                ));
            }
        };
        Self::nuevo(
            ancho,
            alto,
            nombre.chars().map(ColorCfa::desde_char).collect(),
        )
    }
    pub fn color_en(&self, x: usize, y: usize) -> ColorCfa {
        self.colores[(y % self.alto) * self.ancho + (x % self.ancho)]
    }
    pub fn nombre(&self) -> String {
        if self.ancho == 6 && self.alto == 6 {
            "X-Trans 6×6".into()
        } else {
            self.colores
                .iter()
                .map(|c| match c {
                    ColorCfa::Rojo => 'R',
                    ColorCfa::Verde => 'G',
                    ColorCfa::Azul => 'B',
                    ColorCfa::Otro(o) => *o,
                })
                .collect()
        }
    }
    fn es_rgb(&self) -> bool {
        [ColorCfa::Rojo, ColorCfa::Verde, ColorCfa::Azul]
            .iter()
            .all(|c| self.colores.contains(c))
            && self.colores.iter().all(|c| c.canal().is_some())
    }
}

/// Plano del sensor normalizado: una muestra por fotosito en
/// 0..=1 (negro restado, blanco y balance aplicados), o RGB lineal
/// entrelazado, o gris monocromo.
#[derive(Debug, Clone, PartialEq)]
pub enum PlanoSensor {
    Cfa {
        ancho: u32,
        alto: u32,
        patron: PatronCfa,
        muestras: Vec<f32>,
    },
    LinealRgb {
        ancho: u32,
        alto: u32,
        muestras: Vec<f32>,
    },
    Gris {
        ancho: u32,
        alto: u32,
        muestras: Vec<f32>,
    },
}

impl PlanoSensor {
    pub fn geometria(&self) -> (u32, u32) {
        match self {
            Self::Cfa { ancho, alto, .. }
            | Self::LinealRgb { ancho, alto, .. }
            | Self::Gris { ancho, alto, .. } => (*ancho, *alto),
        }
    }
}

/// Resultado del demosaic propio: RGB16 lineal + cómo se hizo.
#[derive(Debug, Clone, PartialEq)]
pub struct Demosaic {
    pub ancho: u32,
    pub alto: u32,
    pub rgb16: Vec<u16>,
    pub metodo: String,
    pub patron: String,
}

fn a_u16(v: f32) -> u16 {
    (v.clamp(0.0, 1.0) * 65535.0).round() as u16
}

fn muestra(m: &[f32], w: usize, h: usize, x: i64, y: i64) -> f32 {
    // Espejo sin repetir el borde: conserva la paridad del patrón
    // (replicar el borde metería fotositos del color equivocado).
    fn espejo(v: i64, n: usize) -> usize {
        let n = n as i64;
        if n <= 1 {
            return 0;
        }
        let mut v = v;
        while v < 0 || v >= n {
            if v < 0 {
                v = -v;
            }
            if v >= n {
                v = 2 * n - 2 - v;
            }
        }
        v as usize
    }
    m[espejo(y, h) * w + espejo(x, w)]
}

/// Núcleos Malvar-He-Cutler 5×5 (÷8). G en R/B, R/B en G (dos
/// orientaciones) y R en B / B en R.
const K_G_EN_RB: [[f32; 5]; 5] = [
    [0., 0., -1., 0., 0.],
    [0., 0., 2., 0., 0.],
    [-1., 2., 4., 2., -1.],
    [0., 0., 2., 0., 0.],
    [0., 0., -1., 0., 0.],
];
const K_RB_EN_G_H: [[f32; 5]; 5] = [
    [0., 0., 0.5, 0., 0.],
    [0., -1., 0., -1., 0.],
    [-1., 4., 5., 4., -1.],
    [0., -1., 0., -1., 0.],
    [0., 0., 0.5, 0., 0.],
];
const K_RB_EN_G_V: [[f32; 5]; 5] = [
    [0., 0., -1., 0., 0.],
    [0., -1., 4., -1., 0.],
    [0.5, 0., 5., 0., 0.5],
    [0., -1., 4., -1., 0.],
    [0., 0., -1., 0., 0.],
];
const K_R_EN_B: [[f32; 5]; 5] = [
    [0., 0., -1.5, 0., 0.],
    [0., 2., 0., 2., 0.],
    [-1.5, 0., 6., 0., -1.5],
    [0., 2., 0., 2., 0.],
    [0., 0., -1.5, 0., 0.],
];

fn aplicar(m: &[f32], w: usize, h: usize, x: usize, y: usize, k: &[[f32; 5]; 5]) -> f32 {
    let mut suma = 0f32;
    for (dy, fila) in k.iter().enumerate() {
        for (dx, peso) in fila.iter().enumerate() {
            if *peso != 0.0 {
                suma += peso * muestra(m, w, h, x as i64 + dx as i64 - 2, y as i64 + dy as i64 - 2);
            }
        }
    }
    suma / 8.0
}

fn demosaic_bayer(ancho: u32, alto: u32, patron: &PatronCfa, m: &[f32]) -> ResultadoRaw<Demosaic> {
    let (w, h) = (ancho as usize, alto as usize);
    // Bayer RGB válido: verde en diagonal, rojo y azul en la otra.
    let c00 = patron.color_en(0, 0);
    let c11 = patron.color_en(1, 1);
    let c01 = patron.color_en(1, 0);
    let c10 = patron.color_en(0, 1);
    let verde_diagonal = (c00 == ColorCfa::Verde && c11 == ColorCfa::Verde)
        || (c01 == ColorCfa::Verde && c10 == ColorCfa::Verde);
    if !verde_diagonal {
        return Err(AbstencionRaw::nueva(
            "patron_no_cubierto",
            format!(
                "patrón Bayer «{}» sin verde en diagonal: fuera del demosaic propio",
                patron.nombre()
            ),
            "ampliar el demosaic propio a este patrón con medición",
        ));
    }
    let mut rgb16 = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let centro = patron.color_en(x, y);
            let mut px = [0f32; 3];
            px[centro.canal().expect("RGB comprobado")] = m[y * w + x];
            for canal in 0..3 {
                if Some(canal) == centro.canal() {
                    continue;
                }
                let nucleo = if canal == 1 {
                    &K_G_EN_RB
                } else if centro == ColorCfa::Verde {
                    // ¿El color buscado está en horizontal o vertical?
                    let buscado = [ColorCfa::Rojo, ColorCfa::Verde, ColorCfa::Azul][canal];
                    if patron.color_en(x + 1, y) == buscado {
                        &K_RB_EN_G_H
                    } else {
                        &K_RB_EN_G_V
                    }
                } else {
                    &K_R_EN_B
                };
                px[canal] = aplicar(m, w, h, x, y, nucleo);
            }
            rgb16.extend(px.iter().map(|v| a_u16(*v)));
        }
    }
    Ok(Demosaic {
        ancho,
        alto,
        rgb16,
        metodo: "Bayer Malvar-He-Cutler 5×5".into(),
        patron: patron.nombre(),
    })
}

fn demosaic_xtrans(ancho: u32, alto: u32, patron: &PatronCfa, m: &[f32]) -> ResultadoRaw<Demosaic> {
    let (w, h) = (ancho as usize, alto as usize);
    let mut rgb16 = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let centro = patron.color_en(x, y);
            let mut px = [0f32; 3];
            for canal in 0..3 {
                if centro.canal() == Some(canal) {
                    px[canal] = m[y * w + x];
                    continue;
                }
                // Vecinos del mismo color en 7×7, peso 1/(1+d²).
                let buscado = [ColorCfa::Rojo, ColorCfa::Verde, ColorCfa::Azul][canal];
                let (mut suma, mut peso_total) = (0f32, 0f32);
                for dy in -3i64..=3 {
                    for dx in -3i64..=3 {
                        let nx = x as i64 + dx;
                        let ny = y as i64 + dy;
                        if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                            continue;
                        }
                        if patron.color_en(nx as usize, ny as usize) != buscado {
                            continue;
                        }
                        let peso = 1.0 / (1.0 + (dx * dx + dy * dy) as f32);
                        suma += peso * m[ny as usize * w + nx as usize];
                        peso_total += peso;
                    }
                }
                if peso_total == 0.0 {
                    return Err(AbstencionRaw::nueva(
                        "patron_no_cubierto",
                        "X-Trans sin vecino del color buscado en ventana 7×7",
                        "ampliar la ventana del demosaic X-Trans propio con medición",
                    ));
                }
                px[canal] = suma / peso_total;
            }
            rgb16.extend(px.iter().map(|v| a_u16(*v)));
        }
    }
    Ok(Demosaic {
        ancho,
        alto,
        rgb16,
        metodo: "X-Trans ponderado por distancia 7×7".into(),
        patron: patron.nombre(),
    })
}

/// Demosaic propio completo, con abstenciones nombradas.
pub fn demosaic(plano: &PlanoSensor) -> ResultadoRaw<Demosaic> {
    match plano {
        PlanoSensor::LinealRgb {
            ancho,
            alto,
            muestras,
        } => {
            let esperado = (*ancho as usize) * (*alto as usize) * 3;
            if muestras.len() != esperado {
                return Err(geometria(*ancho, *alto, muestras.len(), esperado));
            }
            Ok(Demosaic {
                ancho: *ancho,
                alto: *alto,
                rgb16: muestras.iter().map(|v| a_u16(*v)).collect(),
                metodo: "lineal RGB sin demosaic (ya viene en tres canales)".into(),
                patron: "lineal RGB".into(),
            })
        }
        PlanoSensor::Gris {
            ancho,
            alto,
            muestras,
        } => {
            let esperado = (*ancho as usize) * (*alto as usize);
            if muestras.len() != esperado {
                return Err(geometria(*ancho, *alto, muestras.len(), esperado));
            }
            let mut rgb16 = Vec::with_capacity(esperado * 3);
            for v in muestras {
                let g = a_u16(*v);
                rgb16.extend([g, g, g]);
            }
            Ok(Demosaic {
                ancho: *ancho,
                alto: *alto,
                rgb16,
                metodo: "monocromo declarado como gris".into(),
                patron: "sin CFA (monocromo)".into(),
            })
        }
        PlanoSensor::Cfa {
            ancho,
            alto,
            patron,
            muestras,
        } => {
            let esperado = (*ancho as usize) * (*alto as usize);
            if muestras.len() != esperado {
                return Err(geometria(*ancho, *alto, muestras.len(), esperado));
            }
            if !patron.es_rgb() {
                return Err(AbstencionRaw::nueva(
                    "patron_no_cubierto",
                    format!(
                        "patrón de sensor «{}» con colores fuera de RGB \
                         (RGBE/CYGM o sin los tres colores): fuera del demosaic propio",
                        patron.nombre()
                    ),
                    "ampliar el demosaic propio a este patrón con medición de color",
                ));
            }
            match (patron.ancho, patron.alto) {
                (2, 2) => demosaic_bayer(*ancho, *alto, patron, muestras),
                (6, 6) => demosaic_xtrans(*ancho, *alto, patron, muestras),
                (pw, ph) => Err(AbstencionRaw::nueva(
                    "patron_no_cubierto",
                    format!(
                        "patrón de sensor {pw}×{ph} «{}» (p. ej. Quad Bayer) \
                         fuera del demosaic propio, que cubre Bayer 2×2 y X-Trans 6×6",
                        patron.nombre()
                    ),
                    "ampliar el demosaic propio a este patrón con medición; \
                     no se fusionan tomas ni se inventa resolución",
                )),
            }
        }
    }
}

fn geometria(ancho: u32, alto: u32, recibidas: usize, esperadas: usize) -> AbstencionRaw {
    AbstencionRaw::nueva(
        "geometria_invalida",
        format!("plano {ancho}×{alto} con {recibidas} muestras y se esperaban {esperadas}"),
        "revisar la decodificación del contenedor; no se rellena ni se recorta en silencio",
    )
}

/// Orientación EXIF aplicada en casa sobre el RGB16 (1..=8).
/// Devuelve (ancho, alto, rgb16) ya orientado.
pub fn orientar(ancho: u32, alto: u32, rgb16: &[u16], orientacion: u16) -> (u32, u32, Vec<u16>) {
    if !(2..=8).contains(&orientacion) {
        return (ancho, alto, rgb16.to_vec());
    }
    let (w, h) = (ancho as usize, alto as usize);
    let (nw, nh) = if orientacion >= 5 {
        (alto, ancho)
    } else {
        (ancho, alto)
    };
    let mut out = vec![0u16; rgb16.len()];
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = match orientacion {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (h - 1 - y, x),
                7 => (h - 1 - y, w - 1 - x),
                8 => (y, w - 1 - x),
                _ => (x, y),
            };
            let src = (y * w + x) * 3;
            let dst = (ny * nw as usize + nx) * 3;
            out[dst..dst + 3].copy_from_slice(&rgb16[src..src + 3]);
        }
    }
    (nw, nh, out)
}
