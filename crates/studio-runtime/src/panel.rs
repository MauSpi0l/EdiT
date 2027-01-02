//! Panel VFX · Motion Graphics experto (fase panel, 2026-12-28).
//!
//! Superficie del editor sobre lo que ya existe, sin rehacer la UI:
//! keying/despill, máscaras feather/trackeadas, tracking, estabilización,
//! transiciones, freeze/reverse, keyframes de título τ(t), limpieza de
//! audio, modos de fusión del compositor de clip (`SetMotion`) y capas de
//! ajuste de color (`SetTimelineColor`) ya entran por el journal con
//! motivos, digest de aprobación y undo/redo exactos. Este módulo añade
//! las tres piezas deterministas que faltaban, como clases nuevas del
//! mismo registro journalado (`primitivas`):
//!
//! - `solid`: sólido de color con blend, opacidad por keyframes y easing
//!   propio, compuesto en la escena motion del render/export.
//! - `motion_template`: plantilla motion compartible (precomp equivalente):
//!   capas forma/texto-vectorial con tiempos relativos, easing y
//!   expresiones opcionales, firmada por digest; se instancia en un frame
//!   y se compone igual en preview y export.
//! - `expression`: expresión matemática segura (sin código arbitrario, sin
//!   bucles, presupuestos duros) que gobierna un parámetro por frame en
//!   τ local; se muestrea determinista al preparar el render. O, en su
//!   lugar, un enlace pick-whip: el parámetro sigue al de otra pieza
//!   del panel (sólido o expresión) con factor y desplazamiento
//!   declarados, resuelto en cadena sin ciclos y validado contra el
//!   documento en cada transacción.
//!
//! Todo es reversible: quitar el registro o deshacer la transacción
//! restaura el documento exacto. Nada se hornea en el medio. Si algo no
//! valida (expresión fuera de cotas, digest alterado, rango imposible),
//! abstención con motivo: nunca se aplica otra cosa en silencio.
use super::{Result, commands, err, key, primitivas};
use douno_motion_graphics as motion;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Clases nuevas del panel; multi-instancia (varios sólidos/plantillas/
/// expresiones conviven, a diferencia de las propuestas de secuencia
/// únicas como corrientes o la pista de subtítulos).
pub const CLASES_PANEL: [&str; 17] = [
    "solid",
    "humo_titulo",
    "motion_template",
    "expression",
    "scene3d",
    "cuentagotas",
    "estilo_animado",
    "color_profesional",
    "plantilla_escena",
    // Paquete D: anuncio de mapa y anuncio de producto programables.
    "motion_mapa",
    "motion_anuncio",
    // Paquete 4: HTML declarativo y video 3D a profundidad.
    "composicion_html",
    "video_3d",
    // Paquete 5: morphing con malla y forma rápida sin modelar fuera.
    "morphing",
    "forma_rapida",
    // Paquete 2-3: grafo creativo conectado a parámetros reales.
    "grafo_creativo",
    // Fase 4: pieza imagen↔código↔web sincronizada (multi-instancia).
    "imagen_web",
];
const MAX_DURACION: u64 = 3600; // 2 min a 30 fps por pieza del panel
const MAX_CAPAS_PLANTILLA: usize = 64;

// ---------------------------------------------------------------- easing
/// Easing propio del panel. `geodesica` aproxima la curva hiperbólica
/// sinh(2t)/sinh(2) —frente que acelera hacia fuera, como la transición
/// geodésica— con error máximo medido 0.0038 frente a la curva exacta.
pub fn easing(nombre: &str) -> Option<[f32; 4]> {
    Some(match nombre {
        "lineal" => [0., 0., 1., 1.],
        "suave" => [0.42, 0., 0.58, 1.],
        "entrada" => [0.42, 0., 1., 1.],
        "salida" => [0., 0., 0.58, 1.],
        "geodesica" => [0.7, 0.35, 0.9, 0.8],
        "geodesica_inversa" => [0.1, 0.2, 0.3, 0.65],
        _ => return None,
    })
}
pub const EASINGS: [&str; 6] = [
    "lineal",
    "suave",
    "entrada",
    "salida",
    "geodesica",
    "geodesica_inversa",
];
/// Curva geodésica exacta sinh(2t)/sinh(2), t en [0,1].
pub fn ease_geodesica(t: f64) -> f64 {
    (2.0 * t.clamp(0., 1.)).sinh() / 2.0f64.sinh()
}

// ------------------------------------------------------------ expresiones
/// Expresión matemática segura: aritmética, funciones acotadas y ruido
/// determinista `wiggle`. Sin acceso a nada fuera de sus variables:
/// `frame` y `tau` (τ local en frames), `t` (segundos a 30 fps), `dur`
/// (frames) y `pi`. Presupuestos: 512 caracteres, 128 nodos, profundidad
/// 32; división por cero o resultado no finito = abstención, no un valor
/// inventado.
#[derive(Clone, Debug, PartialEq)]
enum Nodo {
    Num(f64),
    Var(&'static str),
    Neg(Box<Nodo>),
    Bin(char, Box<Nodo>, Box<Nodo>),
    Fn(&'static str, Vec<Nodo>),
}

pub struct ExpresionCompilada {
    raiz: Nodo,
    pub nodos: usize,
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    nodos: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i] == b' ' {
            self.i += 1;
        }
    }
    fn nodo(&mut self, n: Nodo) -> Result<Nodo> {
        self.nodos += 1;
        if self.nodos > 128 {
            return Err(err("Expresión: presupuesto de 128 nodos"));
        }
        Ok(n)
    }
    fn expr(&mut self, prof: usize) -> Result<Nodo> {
        if prof > 32 {
            return Err(err("Expresión: profundidad máxima 32"));
        }
        let mut a = self.termino(prof)?;
        loop {
            self.ws();
            match self.s.get(self.i) {
                Some(b @ (b'+' | b'-')) => {
                    let op = *b as char;
                    self.i += 1;
                    let b = self.termino(prof)?;
                    a = self.nodo(Nodo::Bin(op, Box::new(a), Box::new(b)))?;
                }
                _ => return Ok(a),
            }
        }
    }
    fn termino(&mut self, prof: usize) -> Result<Nodo> {
        let mut a = self.factor(prof)?;
        loop {
            self.ws();
            match self.s.get(self.i) {
                Some(b @ (b'*' | b'/' | b'%')) => {
                    let op = *b as char;
                    self.i += 1;
                    let b = self.factor(prof)?;
                    a = self.nodo(Nodo::Bin(op, Box::new(a), Box::new(b)))?;
                }
                _ => return Ok(a),
            }
        }
    }
    fn factor(&mut self, prof: usize) -> Result<Nodo> {
        let a = self.unario(prof)?;
        self.ws();
        if self.s.get(self.i) == Some(&b'^') {
            self.i += 1;
            let b = self.factor(prof + 1)?;
            return self.nodo(Nodo::Bin('^', Box::new(a), Box::new(b)));
        }
        Ok(a)
    }
    fn unario(&mut self, prof: usize) -> Result<Nodo> {
        self.ws();
        if self.s.get(self.i) == Some(&b'-') {
            self.i += 1;
            let a = self.unario(prof + 1)?;
            return self.nodo(Nodo::Neg(Box::new(a)));
        }
        self.atomo(prof)
    }
    fn atomo(&mut self, prof: usize) -> Result<Nodo> {
        self.ws();
        match self.s.get(self.i) {
            Some(b'(') => {
                self.i += 1;
                let a = self.expr(prof + 1)?;
                self.ws();
                if self.s.get(self.i) != Some(&b')') {
                    return Err(err("Expresión: falta )"));
                }
                self.i += 1;
                Ok(a)
            }
            Some(b) if b.is_ascii_digit() || *b == b'.' => {
                let ini = self.i;
                while self.i < self.s.len()
                    && (self.s[self.i].is_ascii_digit() || self.s[self.i] == b'.')
                {
                    self.i += 1;
                }
                let txt = std::str::from_utf8(&self.s[ini..self.i]).unwrap();
                let v: f64 = txt
                    .parse()
                    .map_err(|_| err(format!("Expresión: número inválido {txt}")))?;
                if !v.is_finite() || v.abs() > 1e6 {
                    return Err(err("Expresión: número fuera de cotas"));
                }
                self.nodo(Nodo::Num(v))
            }
            Some(b) if b.is_ascii_alphabetic() || *b == b'_' => {
                let ini = self.i;
                while self.i < self.s.len()
                    && (self.s[self.i].is_ascii_alphanumeric() || self.s[self.i] == b'_')
                {
                    self.i += 1;
                }
                let nombre = std::str::from_utf8(&self.s[ini..self.i]).unwrap();
                self.ws();
                if self.s.get(self.i) == Some(&b'(') {
                    self.i += 1;
                    let mut args = vec![self.expr(prof + 1)?];
                    loop {
                        self.ws();
                        if self.s.get(self.i) == Some(&b',') {
                            self.i += 1;
                            args.push(self.expr(prof + 1)?);
                        } else {
                            break;
                        }
                    }
                    self.ws();
                    if self.s.get(self.i) != Some(&b')') {
                        return Err(err("Expresión: falta ) en función"));
                    }
                    self.i += 1;
                    let (f, aridad): (&'static str, usize) = match nombre {
                        "sin" => ("sin", 1),
                        "cos" => ("cos", 1),
                        "abs" => ("abs", 1),
                        "sqrt" => ("sqrt", 1),
                        "min" => ("min", 2),
                        "max" => ("max", 2),
                        "clamp" => ("clamp", 3),
                        "lerp" => ("lerp", 3),
                        "smoothstep" => ("smoothstep", 3),
                        "wiggle" => ("wiggle", 3),
                        _ => return Err(err(format!("Expresión: función desconocida {nombre}"))),
                    };
                    if args.len() != aridad {
                        return Err(err(format!("Expresión: {f} exige {aridad} argumentos")));
                    }
                    self.nodo(Nodo::Fn(f, args))
                } else {
                    let v: &'static str = match nombre {
                        "frame" => "frame",
                        "tau" => "tau",
                        "t" => "t",
                        "dur" => "dur",
                        "pi" => "pi",
                        _ => return Err(err(format!("Expresión: variable desconocida {nombre}"))),
                    };
                    self.nodo(Nodo::Var(v))
                }
            }
            _ => Err(err("Expresión: carácter inesperado")),
        }
    }
}

pub fn compilar_expresion(texto: &str) -> Result<ExpresionCompilada> {
    if texto.is_empty() || texto.len() > 512 || texto.chars().any(char::is_control) {
        return Err(err("Expresión: 1..=512 caracteres sin controles"));
    }
    let mut p = Parser {
        s: texto.as_bytes(),
        i: 0,
        nodos: 0,
    };
    let raiz = p.expr(0)?;
    p.ws();
    if p.i != p.s.len() {
        return Err(err("Expresión: sobra texto al final"));
    }
    Ok(ExpresionCompilada {
        raiz,
        nodos: p.nodos,
    })
}

/// Ruido de valor determinista: hash entero de (semilla, celda), suavizado
/// cúbico entre celdas. Mismo resultado en cada máquina y corrida.
fn wiggle(freq: f64, amp: f64, seed: f64, t: f64) -> f64 {
    let celda = |k: i64| -> f64 {
        let mut h = (seed as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (k as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        h ^= h >> 29;
        h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= h >> 32;
        (h % 20001) as f64 / 10000.0 - 1.0
    };
    let x = t * freq;
    let k = x.floor() as i64;
    let f = x - k as f64;
    let s = f * f * (3. - 2. * f);
    amp * (celda(k) + (celda(k + 1) - celda(k)) * s)
}

impl ExpresionCompilada {
    /// Evalúa en el frame local `frame` de una pieza de `dur` frames.
    /// τ local = frame (la pieza vive en tiempo de secuencia; el τ del
    /// clip dueño ya gobierna los keyframes de título).
    pub fn eval(&self, frame: u64, dur: u64) -> Result<f64> {
        fn ev(n: &Nodo, frame: u64, dur: u64) -> Result<f64> {
            let v = match n {
                Nodo::Num(v) => *v,
                Nodo::Var("frame" | "tau") => frame as f64,
                Nodo::Var("t") => frame as f64 / 30.,
                Nodo::Var("dur") => dur as f64,
                Nodo::Var(_) => std::f64::consts::PI,
                Nodo::Neg(a) => -ev(a, frame, dur)?,
                Nodo::Bin(op, a, b) => {
                    let (a, b) = (ev(a, frame, dur)?, ev(b, frame, dur)?);
                    match op {
                        '+' => a + b,
                        '-' => a - b,
                        '*' => a * b,
                        '/' if b != 0. => a / b,
                        '%' if b != 0. => a % b,
                        '^' if a.abs() <= 1e4 && b.abs() <= 64. => a.powf(b),
                        _ => return Err(err("Expresión: operación fuera de cotas")),
                    }
                }
                Nodo::Fn(f, args) => {
                    let a: Vec<f64> = args
                        .iter()
                        .map(|x| ev(x, frame, dur))
                        .collect::<Result<_>>()?;
                    match *f {
                        "sin" => a[0].sin(),
                        "cos" => a[0].cos(),
                        "abs" => a[0].abs(),
                        "sqrt" if a[0] >= 0. => a[0].sqrt(),
                        "min" => a[0].min(a[1]),
                        "max" => a[0].max(a[1]),
                        "clamp" if a[1] <= a[2] => a[0].clamp(a[1], a[2]),
                        "lerp" => a[0] + (a[1] - a[0]) * a[2],
                        "smoothstep" if a[0] < a[1] => {
                            let x = ((a[2] - a[0]) / (a[1] - a[0])).clamp(0., 1.);
                            x * x * (3. - 2. * x)
                        }
                        "wiggle"
                            if (0. ..=100.).contains(&a[0])
                                && a[1].abs() <= 1e4
                                && a[2].abs() <= 1e6 =>
                        {
                            wiggle(a[0], a[1], a[2], frame as f64 / 30.)
                        }
                        _ => return Err(err(format!("Expresión: {f} fuera de cotas"))),
                    }
                }
            };
            if v.is_finite() && v.abs() <= 1e9 {
                Ok(v)
            } else {
                Err(err("Expresión: resultado no finito o fuera de cotas"))
            }
        }
        ev(&self.raiz, frame, dur)
    }
    /// Muestrea `dur` frames y acota a [lo, hi] (rango declarado del
    /// parámetro): el clamp es parte del contrato visible, no un arreglo.
    pub fn muestrear(&self, dur: u64, lo: f64, hi: f64) -> Result<Vec<f32>> {
        (0..dur)
            .map(|f| Ok(self.eval(f, dur)?.clamp(lo, hi) as f32))
            .collect()
    }
}

// ----------------------------------------------------------------- tipos
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ClaveMilli {
    /// Frame relativo al inicio de la pieza.
    pub frame: u64,
    pub valor_milli: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Solido {
    pub start: u64,
    pub end: u64,
    /// RGB lineal en milésimas 0..=1000.
    pub rgb_milli: [u16; 3],
    pub blend: String,
    pub easing: String,
    /// Opacidad 0..=1000 por keyframe relativo; al menos una clave.
    pub opacity_keys: Vec<ClaveMilli>,
}

/// Humo/título difuso Motion: capas de humo deterministas (ruido
/// fBm con semilla fija, sin IA) que entran deslizándose, se
/// asientan tras el título y se disuelven al salir. El texto se
/// quema con los títulos de entrega del panel; el humo es la
/// atmósfera difusa que lo envuelve, journalada y deshacible.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HumoTitulo {
    pub start: u64,
    pub end: u64,
    /// Texto del título que el humo envuelve (para el motivo y la
    /// revisión; el quemado es de los títulos de entrega).
    pub titulo: String,
    /// Color del humo, RGB lineal en milésimas 0..=1000.
    pub rgb_milli: [u16; 3],
    /// Densidad 50..=1000.
    pub densidad_milli: u16,
    /// Semilla del ruido: mismo humo en revisión y entrega.
    pub semilla: u32,
    /// Cuadros de entrada deslizante (1..=duración/2).
    pub entrada: u64,
    /// Cuadros de disolución de salida (1..=duración/2).
    pub salida: u64,
    /// Altura del centro en milésimas de alto (-500..=500).
    pub y_milli: i32,
    /// Ancho del banco de humo en milésimas de alto (200..=3000).
    pub ancho_milli: u32,
}

fn validar_humo(h: &HumoTitulo) -> Result<()> {
    let dur = h.end.saturating_sub(h.start);
    if h.start >= h.end
        || dur > MAX_DURACION
        || dur < 12
        || h.titulo.trim().is_empty()
        || h.titulo.chars().count() > 120
        || h.rgb_milli.iter().any(|v| *v > 1000)
        || !(50..=1000).contains(&h.densidad_milli)
        || h.entrada == 0
        || h.salida == 0
        || h.entrada + h.salida >= dur
        || !(-500..=500).contains(&h.y_milli)
        || !(200..=3000).contains(&h.ancho_milli)
    {
        return Err(err(
            "Humo de título fuera de cotas (duración ≥12, entrada+salida < duración, densidad/ancho/altura)",
        ));
    }
    Ok(())
}

/// Capas del humo: cinco bocanadas elípticas escalonadas que
/// entran deslizándose desde la izquierda con curva suave, se
/// expanden al asentarse y se disuelven en la salida. Todo es
/// función del registro: misma composición en revisión y entrega.
fn capas_humo(id: &str, h: &HumoTitulo) -> Vec<motion::Layer> {
    let dur = h.end - h.start;
    let rgb = h.rgb_milli.map(|v| v as f32 / 1000.);
    let densidad = h.densidad_milli as f32 / 1000.;
    let ancho = h.ancho_milli as f32 / 1000.;
    let y = h.y_milli as f32 / 1000.;
    let suave = easing("suave").unwrap();
    // (desfase x, desfase y, escala, peso de opacidad) por bocanada.
    let bocanadas = [
        (-0.30, 0.02, 0.72, 0.75),
        (-0.15, -0.03, 0.92, 0.95),
        (0.0, 0.0, 1.0, 1.0),
        (0.15, 0.03, 0.92, 0.95),
        (0.30, -0.02, 0.72, 0.75),
    ];
    bocanadas
        .iter()
        .enumerate()
        .map(|(i, (dx, dy, escala, peso))| {
            let retraso = (i as u64 * 3).min(h.entrada / 2);
            let entra = (h.entrada - retraso).max(1);
            let x_destino = dx * ancho;
            motion::Layer {
                id: format!("panel:{id}:humo{i}"),
                start: h.start,
                end: h.end,
                shape: motion::Shape::Ellipse,
                paint: motion::Paint::Humo {
                    rgb,
                    densidad,
                    semilla: h.semilla.wrapping_add(i as u32 * 7919),
                },
                x: motion::Scalar::Animated(vec![
                    motion::Key {
                        frame: 0,
                        value: x_destino - 0.55,
                        bezier: suave,
                    },
                    motion::Key {
                        frame: entra,
                        value: x_destino,
                        bezier: suave,
                    },
                    motion::Key {
                        frame: dur - 1,
                        value: x_destino + 0.08,
                        bezier: suave,
                    },
                ]),
                y: motion::Scalar::Animated(vec![
                    motion::Key {
                        frame: 0,
                        value: y + dy + 0.04,
                        bezier: suave,
                    },
                    motion::Key {
                        frame: entra,
                        value: y + dy,
                        bezier: suave,
                    },
                    motion::Key {
                        frame: dur - 1,
                        value: y + dy - 0.03,
                        bezier: suave,
                    },
                ]),
                width: motion::Scalar::Animated(vec![
                    motion::Key {
                        frame: 0,
                        value: ancho * escala * 0.7,
                        bezier: suave,
                    },
                    motion::Key {
                        frame: entra,
                        value: ancho * escala,
                        bezier: suave,
                    },
                    motion::Key {
                        frame: dur - 1,
                        value: ancho * escala * 1.18,
                        bezier: suave,
                    },
                ]),
                height: motion::Scalar::Constant(ancho * escala * 0.34),
                rotation: motion::Scalar::Constant(0.),
                opacity: motion::Scalar::Animated(vec![
                    motion::Key {
                        frame: 0,
                        value: 0.,
                        bezier: suave,
                    },
                    motion::Key {
                        frame: entra,
                        value: 0.85 * peso,
                        bezier: suave,
                    },
                    motion::Key {
                        frame: dur - h.salida,
                        value: 0.85 * peso,
                        bezier: suave,
                    },
                    motion::Key {
                        frame: dur - 1,
                        value: 0.,
                        bezier: suave,
                    },
                ]),
                blend: motion::Blend::Screen,
            }
        })
        .collect()
}

/// Parte medida de una plantilla de escena: pieza con posición,
/// tamaño y tiempo medidos, movible por el usuario cuando algo no
/// ajusta (como las plantillas de CapCut, con nuestra
/// instrumentación: cada ajuste queda journalado y deshacible).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ParteEscena {
    pub nombre: String,
    /// Inicio y duración relativos a la plantilla, en cuadros.
    pub inicio: u64,
    pub duracion: u64,
    /// Centro y tamaño en milésimas de cuadro.
    pub x_milli: i32,
    pub y_milli: i32,
    pub ancho_milli: u32,
    pub alto_milli: u32,
    pub rgb_milli: [u16; 3],
    pub blend: String,
    /// Si el usuario puede moverla al personalizar la plantilla.
    pub ajustable: bool,
}

/// Plantilla de escena ajustable y compartible: partes medidas,
/// factor de velocidad y ganancia de paleta del plan de adaptación.
/// Se comparte como archivo propio firmado por digest, sin cuenta
/// ni nube obligatoria; al importarla se personaliza moviendo sus
/// partes ajustables, con inventario de lo que se conserva.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PlantillaEscena {
    pub start: u64,
    pub end: u64,
    pub nombre: String,
    pub partes: Vec<ParteEscena>,
    /// Velocidad de la escena en milésimas (1000 = velocidad natural).
    pub factor_velocidad_milli: u32,
    /// Ganancia de paleta por canal en milésimas (1000 = sin cambio).
    pub ganancia_rgb_milli: [u32; 3],
}

pub fn validar_plantilla_escena(p: &PlantillaEscena) -> Result<()> {
    if p.start >= p.end
        || p.end - p.start > MAX_DURACION
        || p.nombre.trim().is_empty()
        || p.nombre.chars().count() > 80
        || p.partes.is_empty()
        || p.partes.len() > MAX_CAPAS_PLANTILLA
        || !(100..=8000).contains(&p.factor_velocidad_milli)
        || p.ganancia_rgb_milli
            .iter()
            .any(|g| !(250..=4000).contains(g))
    {
        return Err(err("Plantilla de escena fuera de cotas"));
    }
    let mut nombres = std::collections::BTreeSet::new();
    for parte in &p.partes {
        if parte.nombre.trim().is_empty()
            || parte.nombre.chars().count() > 60
            || !nombres.insert(parte.nombre.clone())
            || parte.duracion == 0
            || parte.inicio + parte.duracion > p.end - p.start
            || !(-1000..=1000).contains(&parte.x_milli)
            || !(-1000..=1000).contains(&parte.y_milli)
            || !(10..=4000).contains(&parte.ancho_milli)
            || !(10..=4000).contains(&parte.alto_milli)
            || parte.rgb_milli.iter().any(|v| *v > 1000)
            || motion::Blend::desde_nombre(&parte.blend).is_none()
        {
            return Err(err(format!(
                "Parte de escena «{}» fuera de cotas o duplicada",
                parte.nombre
            )));
        }
    }
    Ok(())
}

impl PlantillaEscena {
    /// Mueve una parte ajustable en milésimas de cuadro. Parte no
    /// ajustable o fuera de cotas = abstención nombrándola; nunca
    /// se recorta el movimiento en silencio.
    pub fn mover_parte(&mut self, nombre: &str, dx_milli: i32, dy_milli: i32) -> Result<()> {
        let parte = self
            .partes
            .iter_mut()
            .find(|p| p.nombre == nombre)
            .ok_or_else(|| err(format!("La plantilla no tiene una parte «{nombre}»")))?;
        if !parte.ajustable {
            return Err(err(format!(
                "La parte «{nombre}» está fija en esta plantilla; elige una parte ajustable"
            )));
        }
        let (nx, ny) = (parte.x_milli + dx_milli, parte.y_milli + dy_milli);
        if !(-1000..=1000).contains(&nx) || !(-1000..=1000).contains(&ny) {
            return Err(err(format!(
                "Mover «{nombre}» a ({nx}, {ny}) sale del cuadro medido; reduce el desplazamiento"
            )));
        }
        parte.x_milli = nx;
        parte.y_milli = ny;
        Ok(())
    }

    /// Inventario al aplicar/compartir: qué se conserva, qué se
    /// transforma y qué se abstiene. Nada se pierde en silencio.
    pub fn inventario(&self) -> Value {
        json!({
            "conserva": self.partes.iter().map(|p| p.nombre.clone()).collect::<Vec<_>>(),
            "transforma": [
                format!("velocidad ×{:.2}", self.factor_velocidad_milli as f64 / 1000.0),
                format!("paleta ganancia {:?}/1000", self.ganancia_rgb_milli),
            ],
            "abstiene": [],
            "partes_ajustables": self.partes.iter().filter(|p| p.ajustable).map(|p| p.nombre.clone()).collect::<Vec<_>>(),
        })
    }
}

/// Archivo compartible de plantilla de escena entre usuarios de
/// EdiT: JSON propio versionado y firmado por digest. Compartir =
/// mandar el archivo; importar verifica el digest exacto y deja
/// personalizar las partes ajustables antes de aplicar.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ArchivoPlantillaEscena {
    pub formato: String,
    pub version: u32,
    pub autor: String,
    pub plantilla: PlantillaEscena,
    pub digest: String,
}

impl ArchivoPlantillaEscena {
    pub fn nuevo(autor: String, plantilla: PlantillaEscena) -> Result<Self> {
        let mut a = Self {
            formato: "edit-plantilla-escena".into(),
            version: 1,
            autor,
            plantilla,
            digest: String::new(),
        };
        a.digest = a.digest_calculado()?;
        a.validar()?;
        Ok(a)
    }
    fn digest_calculado(&self) -> Result<String> {
        key(&(
            "edit-plantilla-escena-v1",
            &self.autor,
            self.version,
            &self.plantilla,
        ))
    }
    pub fn validar(&self) -> Result<()> {
        if self.formato != "edit-plantilla-escena"
            || self.version != 1
            || self.autor.trim().is_empty()
            || self.autor.chars().count() > 80
        {
            return Err(err(
                "Archivo de plantilla de escena no reconocido o fuera de cotas",
            ));
        }
        validar_plantilla_escena(&self.plantilla)?;
        if self.digest != self.digest_calculado()? {
            return Err(err(
                "Digest de plantilla de escena alterado: importa el archivo exacto o refírmalo al personalizar",
            ));
        }
        Ok(())
    }
    pub fn exportar(&self) -> Result<String> {
        self.validar()?;
        Ok(serde_json::to_string_pretty(self)?)
    }
    pub fn importar(texto: &str) -> Result<Self> {
        if texto.len() > 512 * 1024 {
            return Err(err("Plantilla de escena: presupuesto 512 KiB"));
        }
        let a: Self = serde_json::from_str(texto)?;
        a.validar()?;
        Ok(a)
    }
    /// Personaliza al importar: mueve partes ajustables y refirma
    /// con el nuevo autor, dejando inventario de lo conservado.
    pub fn personalizar(
        mut self,
        autor: String,
        ajustes: &[(&str, i32, i32)],
    ) -> Result<(Self, Value)> {
        for (nombre, dx, dy) in ajustes {
            self.plantilla.mover_parte(nombre, *dx, *dy)?;
        }
        let inventario = self.plantilla.inventario();
        self.autor = autor;
        self.digest = self.digest_calculado()?;
        self.validar()?;
        Ok((self, inventario))
    }
}

/// Estilo animado programable: un elemento que se mete y se anima
/// por programa determinista (entrada/salida con easing propio,
/// pulso de ritmo opcional y seguimiento de la trayectoria
/// predicha del sujeto). Sin IA: mismo programa y mismo cuadro →
/// mismo estado, en preview y en entrega. Journalado con motivos
/// y digest como el resto del panel; deshacer restaura exacto.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EstiloAnimado {
    pub start: u64,
    pub end: u64,
    /// Nombre visible del elemento (título, forma, marca…).
    pub elemento: String,
    /// RGB lineal en milésimas 0..=1000.
    pub rgb_milli: [u16; 3],
    pub blend: String,
    pub easing: String,
    /// Cuadros de entrada y de salida del programa.
    pub entrada: u64,
    pub salida: u64,
    /// Desplazamiento de entrada en milésimas de cuadro [-1000,1000].
    pub desde_milli: [i32; 2],
    /// Escala inicial y final en milésimas [100, 4000].
    pub escala_milli: [u32; 2],
    /// Pulso de ritmo en BPM (0 = sin pulso); amplitud en milésimas.
    pub ritmo_bpm: u32,
    pub pulso_milli: u32,
    /// Seguir la trayectoria predicha del sujeto (tracking).
    pub sigue_sujeto: bool,
}

/// Estado evaluado del programa en un cuadro relativo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EstadoEstilo {
    pub desplazamiento: [f64; 2],
    pub escala: f64,
    pub opacidad: f64,
}

impl EstiloAnimado {
    /// Evalúa el programa en el cuadro relativo `rel` (0 = start).
    /// Determinista y sin estado: preview y entrega coinciden.
    pub fn evaluar(&self, rel: u64) -> EstadoEstilo {
        let dur = (self.end - self.start).max(1) as f64;
        let t_in = if self.entrada == 0 {
            1.0
        } else {
            (rel as f64 / self.entrada as f64).clamp(0.0, 1.0)
        };
        let t_out = if self.salida == 0 {
            1.0
        } else {
            (((self.end - self.start).saturating_sub(rel)) as f64 / self.salida as f64)
                .clamp(0.0, 1.0)
        };
        let curva = |t: f64| {
            if self.easing == "geodesica" {
                ease_geodesica(t)
            } else {
                // Suave por defecto para el resto de easings del panel:
                // la forma exacta por bezier vive en la escena motion.
                t * t * (3.0 - 2.0 * t)
            }
        };
        let entrada = curva(t_in);
        let salida = curva(t_out);
        let pulso = if self.ritmo_bpm > 0 {
            // 30 fps de referencia del panel: fase por cuadro.
            let fase = rel as f64 * self.ritmo_bpm as f64 / 1800.0;
            1.0 + (self.pulso_milli as f64 / 1000.0) * (fase * std::f64::consts::TAU).sin()
        } else {
            1.0
        };
        let _ = dur;
        EstadoEstilo {
            desplazamiento: [
                self.desde_milli[0] as f64 / 1000.0 * (1.0 - entrada),
                self.desde_milli[1] as f64 / 1000.0 * (1.0 - entrada),
            ],
            escala: (self.escala_milli[0] as f64
                + (self.escala_milli[1] as f64 - self.escala_milli[0] as f64) * entrada)
                / 1000.0
                * pulso,
            opacidad: entrada.min(salida),
        }
    }
}

fn validar_estilo_animado(e: &EstiloAnimado) -> Result<()> {
    if e.sigue_sujeto {
        // Declarado, no fingido: el payload no trae trayectoria
        // del sujeto; conectar predicción es el siguiente cierre.
        return Err(err(
            "Estilo animado con seguimiento del sujeto: aún no aporta trayectoria en esta capa; se abstiene en vez de inventarla",
        ));
    }
    if e.start >= e.end
        || e.end - e.start > MAX_DURACION
        || e.elemento.is_empty()
        || e.elemento.chars().count() > 80
        || e.rgb_milli.iter().any(|v| *v > 1000)
        || motion::Blend::desde_nombre(&e.blend).is_none()
        || easing(&e.easing).is_none()
        || e.entrada > e.end - e.start
        || e.salida > e.end - e.start
        || e.desde_milli.iter().any(|v| !(-1000..=1000).contains(v))
        || e.escala_milli.iter().any(|v| !(100..=4000).contains(v))
        || e.ritmo_bpm > 300
        || e.pulso_milli > 500
    {
        return Err(err("Estilo animado fuera de cotas (programa/ritmo/escala)"));
    }
    Ok(())
}

/// Grafo de color profesional journalado: primarias, curvas,
/// cualificador/ventana y looks componibles del grafo residente,
/// con scopes como QC en la entrega. La señal de entrada/salida
/// debe ser la del perfil de trabajo (709 limitado 8-bit): otra
/// señal se abstiene nombrándola, no se convierte a ciegas.
pub fn validar_color_profesional(g: &douno_linear_render::residencia::Grafo) -> Result<()> {
    use douno_linear_render::residencia::{Matriz, Rango, Transferencia};
    g.validar().map_err(err)?;
    let perfil = |s: &douno_linear_render::residencia::Senal| {
        s.bits == 8
            && s.matriz == Matriz::Bt709
            && s.rango == Rango::Limitado
            && s.transferencia == Transferencia::Bt709
    };
    if !perfil(&g.entrada) || !perfil(&g.salida) {
        return Err(err(
            "Color profesional: la señal declarada no es la del perfil de trabajo (709 limitado 8-bit); se abstiene en vez de convertir a ciegas",
        ));
    }
    if g.nodos.is_empty() {
        return Err(err("Color profesional sin nodos: nada que aplicar"));
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ExpresionCapa {
    pub parametro: String,
    pub expresion: String,
    pub rango_milli: [i32; 2],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CapaPlantilla {
    /// Capa motion con tiempos relativos a la plantilla (start/end y
    /// keyframes de sus Scalar son locales a la capa, como siempre).
    pub capa: motion::Layer,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expresion: Option<ExpresionCapa>,
}

/// Plantilla motion compartible: JSON versionado firmado por digest.
/// Compartir = copiar el JSON; importar verifica el digest exacto.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Plantilla {
    pub nombre: String,
    pub version: u32,
    pub duracion: u64,
    pub capas: Vec<CapaPlantilla>,
    pub digest: String,
}

impl Plantilla {
    pub fn nueva(nombre: String, duracion: u64, capas: Vec<CapaPlantilla>) -> Result<Self> {
        let mut p = Self {
            nombre,
            version: 1,
            duracion,
            capas,
            digest: String::new(),
        };
        p.digest = p.digest_calculado()?;
        p.validar()?;
        Ok(p)
    }
    pub fn digest_calculado(&self) -> Result<String> {
        key(&(
            "edit-motion-template-v1",
            &self.nombre,
            self.version,
            self.duracion,
            &self.capas,
        ))
    }
    pub fn validar(&self) -> Result<()> {
        if self.version != 1
            || self.nombre.trim().is_empty()
            || self.nombre.chars().count() > 80
            || self.nombre.chars().any(char::is_control)
            || self.duracion == 0
            || self.duracion > MAX_DURACION
            || self.capas.is_empty()
            || self.capas.len() > MAX_CAPAS_PLANTILLA
        {
            return Err(err("Plantilla motion fuera de cotas"));
        }
        if self.digest != self.digest_calculado()? {
            return Err(err(
                "Digest de plantilla alterado: importa la plantilla exacta o refírmala",
            ));
        }
        let escena = motion::Scene {
            layers: self.capas.iter().map(|c| c.capa.clone()).collect(),
            ..Default::default()
        };
        escena.validate().map_err(err)?;
        for c in &self.capas {
            if c.capa.end > self.duracion {
                return Err(err("Capa de plantilla fuera de su duración"));
            }
            if let Some(e) = &c.expresion {
                validar_expresion_capa(e, c.capa.end - c.capa.start)?;
            }
        }
        Ok(())
    }
    /// JSON compartible (con digest) y su lectura verificada.
    pub fn exportar(&self) -> Result<String> {
        self.validar()?;
        Ok(serde_json::to_string_pretty(self)?)
    }
    pub fn importar(texto: &str) -> Result<Self> {
        if texto.len() > 512 * 1024 {
            return Err(err("Plantilla motion: presupuesto 512 KiB"));
        }
        let p: Self = serde_json::from_str(texto)?;
        p.validar()?;
        Ok(p)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct InstanciaPlantilla {
    pub start: u64,
    pub plantilla: Plantilla,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FormaBase {
    pub shape: motion::Shape,
    pub paint: motion::Paint,
    pub x_milli: i32,
    pub y_milli: i32,
    pub width_milli: i32,
    pub height_milli: i32,
    pub rotation_milli: i32,
    pub opacity_milli: i32,
    pub blend: String,
}

/// Enlace pick-whip: un parámetro de esta pieza sigue al parámetro
/// de otra pieza del panel, cuadro a cuadro en tiempo de secuencia:
/// `destino = origen · factor + desplazamiento` (milésimas). El
/// origen es un registro `solid` o `expression` (las plantillas
/// tienen varias capas y no son un origen único: se abstiene
/// nombrado). Fuera de su tramo, el origen mantiene el valor de su
/// borde, como en After Effects. Cadenas sí (A sigue a B sigue a
/// C); ciclos y auto-enlace se abstienen al aprobar, no al
/// entregar. El valor resuelto debe caber en `rango_milli` en
/// todos los cuadros o la transacción se abstiene nombrando el
/// cuadro: nunca se recorta en silencio.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EnlacePickWhip {
    /// Parámetro gobernado en esta pieza.
    pub parametro: String,
    /// Id del registro origen en el journal.
    pub registro_origen: String,
    /// Parámetro que se sigue en el origen.
    pub parametro_origen: String,
    pub factor_milli: i32,
    pub desplazamiento_milli: i32,
    pub rango_milli: [i32; 2],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PiezaExpresion {
    pub start: u64,
    pub end: u64,
    pub forma: FormaBase,
    /// Exactamente uno de `expresion` (fórmula) o `enlace`
    /// (pick-whip). Los payloads antiguos traen solo `expresion` y
    /// serializan bit-idénticos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expresion: Option<ExpresionCapa>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enlace: Option<EnlacePickWhip>,
}

/// Nombre del parámetro en lenguaje de editor (superficie
/// principal); el nombre canónico queda en el detalle técnico.
pub fn etiqueta_parametro(p: &str) -> &'static str {
    match p {
        "opacity" => "opacidad",
        "x" => "posición horizontal",
        "y" => "posición vertical",
        "width" => "ancho",
        "height" => "alto",
        "rotation" => "rotación",
        _ => "parámetro",
    }
}

/// Cotas del parámetro gobernado, en milésimas (las de la escena motion).
fn cotas_parametro(p: &str) -> Option<[i32; 2]> {
    Some(match p {
        "opacity" => [0, 1000],
        "x" | "y" => [-4000, 4000],
        "width" | "height" => [1, 8000],
        "rotation" => [-3_600_000, 3_600_000],
        _ => return None,
    })
}

fn validar_expresion_capa(e: &ExpresionCapa, dur: u64) -> Result<()> {
    let cotas = cotas_parametro(&e.parametro).ok_or_else(|| {
        err(format!(
            "Parámetro de expresión desconocido: {}",
            e.parametro
        ))
    })?;
    if e.rango_milli[0] > e.rango_milli[1]
        || e.rango_milli[0] < cotas[0]
        || e.rango_milli[1] > cotas[1]
    {
        return Err(err(format!(
            "Rango de {} fuera de cotas {:?}",
            e.parametro, cotas
        )));
    }
    // Muestreo completo en validación: una expresión que explota en el
    // frame 900 se abstiene al aprobar, no a mitad del export.
    compilar_expresion(&e.expresion)?.muestrear(
        dur,
        e.rango_milli[0] as f64 / 1000.,
        e.rango_milli[1] as f64 / 1000.,
    )?;
    Ok(())
}

fn aplicar_expresion(capa: &mut motion::Layer, e: &ExpresionCapa) -> Result<()> {
    let dur = capa.end - capa.start;
    let valores = compilar_expresion(&e.expresion)?.muestrear(
        dur,
        e.rango_milli[0] as f64 / 1000.,
        e.rango_milli[1] as f64 / 1000.,
    )?;
    let scalar = motion::Scalar::Animated(
        valores
            .into_iter()
            .enumerate()
            .map(|(f, value)| motion::Key {
                frame: f as u64,
                value,
                bezier: [0., 0., 1., 1.],
            })
            .collect(),
    );
    asignar_parametro(capa, &e.parametro, scalar)
}

fn asignar_parametro(
    capa: &mut motion::Layer,
    parametro: &str,
    scalar: motion::Scalar,
) -> Result<()> {
    match parametro {
        "opacity" => capa.opacity = scalar,
        "x" => capa.x = scalar,
        "y" => capa.y = scalar,
        "width" => capa.width = scalar,
        "height" => capa.height = scalar,
        "rotation" => capa.rotation = scalar,
        _ => return Err(err("Parámetro de expresión desconocido")),
    }
    Ok(())
}

fn scalar_de<'a>(capa: &'a motion::Layer, parametro: &str) -> Option<&'a motion::Scalar> {
    Some(match parametro {
        "opacity" => &capa.opacity,
        "x" => &capa.x,
        "y" => &capa.y,
        "width" => &capa.width,
        "height" => &capa.height,
        "rotation" => &capa.rotation,
        _ => return None,
    })
}

/// Validación local del enlace (sin documento): parámetros
/// conocidos, rango dentro de cotas y factor/desplazamiento
/// acotados. La parte cruzada (origen existe, sin ciclos, valores
/// en rango cuadro a cuadro) la hace `validar_enlaces` contra el
/// documento en cada transacción.
fn validar_enlace_local(e: &EnlacePickWhip) -> Result<()> {
    let cotas = cotas_parametro(&e.parametro)
        .ok_or_else(|| err(format!("Parámetro de enlace desconocido: {}", e.parametro)))?;
    if cotas_parametro(&e.parametro_origen).is_none() {
        return Err(err(format!(
            "Parámetro de origen de enlace desconocido: {}",
            e.parametro_origen
        )));
    }
    if e.registro_origen.trim().is_empty() || e.registro_origen.chars().count() > 128 {
        return Err(err("Enlace sin registro origen válido"));
    }
    if e.rango_milli[0] > e.rango_milli[1]
        || e.rango_milli[0] < cotas[0]
        || e.rango_milli[1] > cotas[1]
        || !(-1_000_000..=1_000_000).contains(&e.factor_milli)
        || !(-3_600_000..=3_600_000).contains(&e.desplazamiento_milli)
    {
        return Err(err(format!(
            "Enlace de {} fuera de cotas (rango {:?}, factor {}, desplazamiento {})",
            e.parametro, e.rango_milli, e.factor_milli, e.desplazamiento_milli
        )));
    }
    Ok(())
}

// ------------------------------------------------------------- validación
pub fn validar_payload(clase: &str, payload: &Value) -> Result<()> {
    match clase {
        "solid" => {
            let s: Solido = serde_json::from_value(payload.clone())?;
            validar_solido(&s)
        }
        "humo_titulo" => {
            let h: HumoTitulo = serde_json::from_value(payload.clone())?;
            validar_humo(&h)
        }
        "motion_template" => {
            let i: InstanciaPlantilla = serde_json::from_value(payload.clone())?;
            if i.start > MAX_DURACION * 60 {
                return Err(err("Instancia de plantilla fuera de la secuencia"));
            }
            i.plantilla.validar()
        }
        "expression" => {
            let p: PiezaExpresion = serde_json::from_value(payload.clone())?;
            validar_pieza(&p)
        }
        "scene3d" => super::panel3d::validar_payload(payload),
        "cuentagotas" => super::cuentagotas::validar_payload(payload),
        "estilo_animado" => {
            let e: EstiloAnimado = serde_json::from_value(payload.clone())?;
            validar_estilo_animado(&e)
        }
        "color_profesional" => {
            let g: douno_linear_render::residencia::Grafo =
                serde_json::from_value(payload.clone())?;
            validar_color_profesional(&g)
        }
        "plantilla_escena" => {
            let p: PlantillaEscena = serde_json::from_value(payload.clone())?;
            validar_plantilla_escena(&p)
        }
        "motion_mapa" => {
            let a: AnuncioMapa = serde_json::from_value(payload.clone())?;
            validar_anuncio_mapa(&a)
        }
        "motion_anuncio" => {
            let a: AnuncioProductoPanel = serde_json::from_value(payload.clone())?;
            validar_anuncio_producto(&a)
        }
        "composicion_html" => {
            let c: ComposicionHtmlPanel = serde_json::from_value(payload.clone())?;
            validar_composicion_html(&c)
        }
        "video_3d" => {
            let v: Video3dPanel = serde_json::from_value(payload.clone())?;
            validar_video_3d(&v)
        }
        "morphing" => {
            let p: super::morph_formas::PiezaMorphing =
                serde_json::from_value(payload.clone())?;
            super::morph_formas::validar_morphing(&p)
        }
        "forma_rapida" => super::morph_formas::validar_forma(payload),
        "grafo_creativo" => super::grafo_web3d::validar_payload(payload),
        "imagen_web" => super::imagen_web::validar_payload(payload),
        "comp_espacial" => super::comp_espacial::validar_payload(payload),
        "splats" => super::superficie_splats::validar_payload(payload),
        "plugin_wasm" => super::plugin_wasm_journal::validar_payload(payload),
        _ => Err(err(format!("Clase de panel desconocida: {clase}"))),
    }
}

fn validar_solido(s: &Solido) -> Result<()> {
    if s.start >= s.end
        || s.end - s.start > MAX_DURACION
        || s.rgb_milli.iter().any(|v| *v > 1000)
        || motion::Blend::desde_nombre(&s.blend).is_none()
        || easing(&s.easing).is_none()
        || s.opacity_keys.is_empty()
        || s.opacity_keys.len() > 256
        || s.opacity_keys.windows(2).any(|p| p[0].frame >= p[1].frame)
        || s.opacity_keys
            .iter()
            .any(|k| k.frame >= s.end - s.start || !(0..=1000).contains(&k.valor_milli))
    {
        return Err(err("Sólido fuera de cotas (blend/easing/claves)"));
    }
    Ok(())
}

fn validar_pieza(p: &PiezaExpresion) -> Result<()> {
    if p.start >= p.end || p.end - p.start > MAX_DURACION {
        return Err(err("Pieza de expresión fuera de cotas"));
    }
    if motion::Blend::desde_nombre(&p.forma.blend).is_none() {
        return Err(err("Blend de expresión desconocido"));
    }
    match (&p.expresion, &p.enlace) {
        (Some(e), None) => validar_expresion_capa(e, p.end - p.start)?,
        (None, Some(enlace)) => validar_enlace_local(enlace)?,
        _ => {
            return Err(err(
                "La pieza lleva exactamente una fórmula o un enlace, no ambos ni ninguno",
            ));
        }
    }
    let capa = capa_de_pieza("validacion", p)?;
    motion::Scene {
        layers: vec![capa],
        ..Default::default()
    }
    .validate()
    .map_err(err)?;
    Ok(())
}

fn capa_de_pieza(id: &str, p: &PiezaExpresion) -> Result<motion::Layer> {
    let f = &p.forma;
    let mut capa = motion::Layer {
        id: id.into(),
        start: p.start,
        end: p.end,
        shape: f.shape.clone(),
        paint: f.paint.clone(),
        x: motion::Scalar::Constant(f.x_milli as f32 / 1000.),
        y: motion::Scalar::Constant(f.y_milli as f32 / 1000.),
        width: motion::Scalar::Constant(f.width_milli as f32 / 1000.),
        height: motion::Scalar::Constant(f.height_milli as f32 / 1000.),
        rotation: motion::Scalar::Constant(f.rotation_milli as f32 / 1000.),
        opacity: motion::Scalar::Constant(f.opacity_milli as f32 / 1000.),
        blend: motion::Blend::desde_nombre(&f.blend).ok_or_else(|| err("Blend desconocido"))?,
    };
    if let Some(e) = &p.expresion {
        aplicar_expresion(&mut capa, e)?;
    }
    // Con enlace, el parámetro queda en su valor base hasta que
    // `capas_de_registros` lo resuelve contra el origen; la
    // validación local de la pieza no inventa el valor enlazado.
    Ok(capa)
}

// -------------------------------------------------------------- consumo
/// Capas motion que los registros del panel aportan a la secuencia.
/// Lo consume `sequence::prepare` (preview y export comparten la misma
/// preparación: paridad por construcción, medida en las pruebas).
/// Registro fuera de la duración total = abstención, no recorte silencioso.
pub fn capas_de_registros(
    registros: &[primitivas::Registro],
    frames: u64,
) -> Result<Vec<motion::Layer>> {
    let mut capas: Vec<motion::Layer> = Vec::new();
    // Orígenes posibles de enlace (una sola capa: sólido o
    // expresión) y enlaces por resolver en segunda pasada, para
    // que el orden de los registros no mande sobre el resultado.
    let mut indice_origen: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    let mut enlaces: Vec<(String, usize, PiezaExpresion)> = Vec::new();
    for r in registros.iter().filter(|r| r.enabled) {
        match r.clase.as_str() {
            "solid" => {
                let s: Solido = serde_json::from_value(r.payload.clone())?;
                validar_solido(&s)?;
                if s.end > frames {
                    return Err(err(format!(
                        "Sólido {} fuera de la secuencia ({} > {} frames)",
                        r.id, s.end, frames
                    )));
                }
                let bezier = easing(&s.easing).unwrap();
                capas.push(motion::Layer {
                    id: format!("panel:{}", r.id),
                    start: s.start,
                    end: s.end,
                    shape: motion::Shape::RoundedRect { radius: 0. },
                    paint: motion::Paint::Solid {
                        rgb: s.rgb_milli.map(|v| v as f32 / 1000.),
                    },
                    x: motion::Scalar::Constant(0.),
                    y: motion::Scalar::Constant(0.),
                    // Cubre cualquier aspecto hasta 4:1 en unidades de alto.
                    width: motion::Scalar::Constant(4.),
                    height: motion::Scalar::Constant(4.),
                    rotation: motion::Scalar::Constant(0.),
                    opacity: motion::Scalar::Animated(
                        s.opacity_keys
                            .iter()
                            .map(|k| motion::Key {
                                frame: k.frame,
                                value: k.valor_milli as f32 / 1000.,
                                bezier,
                            })
                            .collect(),
                    ),
                    blend: motion::Blend::desde_nombre(&s.blend).unwrap(),
                });
                indice_origen.insert(r.id.clone(), capas.len() - 1);
            }
            "humo_titulo" => {
                let h: HumoTitulo = serde_json::from_value(r.payload.clone())?;
                validar_humo(&h)?;
                if h.end > frames {
                    return Err(err(format!(
                        "Humo de título {} fuera de la secuencia ({} > {} frames)",
                        r.id, h.end, frames
                    )));
                }
                capas.extend(capas_humo(&r.id, &h));
            }
            "motion_template" => {
                let i: InstanciaPlantilla = serde_json::from_value(r.payload.clone())?;
                i.plantilla.validar()?;
                let fin = i
                    .start
                    .checked_add(i.plantilla.duracion)
                    .ok_or_else(|| err("Plantilla: desbordamiento de frames"))?;
                if fin > frames {
                    return Err(err(format!(
                        "Plantilla {} fuera de la secuencia ({} > {} frames)",
                        r.id, fin, frames
                    )));
                }
                for c in &i.plantilla.capas {
                    let mut capa = c.capa.clone();
                    if let Some(e) = &c.expresion {
                        aplicar_expresion(&mut capa, e)?;
                    }
                    capa.id = format!("panel:{}:{}", r.id, capa.id);
                    capa.start += i.start;
                    capa.end += i.start;
                    capas.push(capa);
                }
            }
            "expression" => {
                let p: PiezaExpresion = serde_json::from_value(r.payload.clone())?;
                validar_pieza(&p)?;
                if p.end > frames {
                    return Err(err(format!(
                        "Expresión {} fuera de la secuencia ({} > {} frames)",
                        r.id, p.end, frames
                    )));
                }
                capas.push(capa_de_pieza(&format!("panel:{}", r.id), &p)?);
                indice_origen.insert(r.id.clone(), capas.len() - 1);
                if p.enlace.is_some() {
                    enlaces.push((r.id.clone(), capas.len() - 1, p));
                }
            }
            "estilo_animado" => {
                let e: EstiloAnimado = serde_json::from_value(r.payload.clone())?;
                validar_estilo_animado(&e)?;
                if e.end > frames {
                    return Err(err(format!(
                        "Estilo animado {} fuera de la secuencia ({} > {} frames)",
                        r.id, e.end, frames
                    )));
                }
                // El programa se muestrea cuadro a cuadro a claves
                // motion: mismo estado en revisión y entrega por
                // construcción (la capa es la instrumentación del
                // estilo, journalada y deshacible).
                let dur = e.end - e.start;
                let claves = |f: &dyn Fn(EstadoEstilo) -> f64| {
                    motion::Scalar::Animated(
                        (0..dur)
                            .map(|rel| motion::Key {
                                frame: rel,
                                value: f(e.evaluar(rel)) as f32,
                                bezier: [0., 0., 1., 1.],
                            })
                            .collect(),
                    )
                };
                capas.push(motion::Layer {
                    id: format!("panel:{}", r.id),
                    start: e.start,
                    end: e.end,
                    shape: motion::Shape::RoundedRect { radius: 0.03 },
                    paint: motion::Paint::Solid {
                        rgb: e.rgb_milli.map(|v| v as f32 / 1000.),
                    },
                    x: claves(&|st| st.desplazamiento[0]),
                    y: claves(&|st| 0.32 + st.desplazamiento[1]),
                    width: claves(&|st| 0.42 * st.escala),
                    height: claves(&|st| 0.12 * st.escala),
                    rotation: motion::Scalar::Constant(0.),
                    opacity: claves(&|st| st.opacidad),
                    blend: motion::Blend::desde_nombre(&e.blend).unwrap(),
                });
                indice_origen.insert(r.id.clone(), capas.len() - 1);
            }
            "plantilla_escena" => {
                let p: PlantillaEscena = serde_json::from_value(r.payload.clone())?;
                validar_plantilla_escena(&p)?;
                if p.end > frames {
                    return Err(err(format!(
                        "Plantilla de escena {} fuera de la secuencia ({} > {} frames)",
                        r.id, p.end, frames
                    )));
                }
                // Cada parte medida compone como capa en su sitio
                // medido: moverla en la plantilla la mueve aquí,
                // igual en revisión y entrega.
                for parte in &p.partes {
                    capas.push(motion::Layer {
                        id: format!("panel:{}:{}", r.id, parte.nombre),
                        start: p.start + parte.inicio,
                        end: p.start + parte.inicio + parte.duracion,
                        shape: motion::Shape::RoundedRect { radius: 0.03 },
                        paint: motion::Paint::Solid {
                            rgb: parte.rgb_milli.map(|v| v as f32 / 1000.),
                        },
                        x: motion::Scalar::Constant(parte.x_milli as f32 / 1000.),
                        y: motion::Scalar::Constant(parte.y_milli as f32 / 1000.),
                        width: motion::Scalar::Constant(parte.ancho_milli as f32 / 1000.),
                        height: motion::Scalar::Constant(parte.alto_milli as f32 / 1000.),
                        rotation: motion::Scalar::Constant(0.),
                        opacity: motion::Scalar::Constant(1.),
                        blend: motion::Blend::desde_nombre(&parte.blend).unwrap(),
                    });
                }
            }
            "motion_mapa" => {
                let a: AnuncioMapa = serde_json::from_value(r.payload.clone())?;
                validar_anuncio_mapa(&a)?;
                let fin = a
                    .start
                    .checked_add(a.escena.duracion)
                    .ok_or_else(|| err("Anuncio de mapa: desbordamiento de frames"))?;
                if fin > frames {
                    return Err(err(format!(
                        "Anuncio de mapa {} fuera de la secuencia ({fin} > {frames} frames)",
                        r.id
                    )));
                }
                let (escena, _) = a.escena.generar().map_err(err)?;
                for mut capa in escena.layers {
                    capa.id = format!("panel:{}:{}", r.id, capa.id);
                    capa.start += a.start;
                    capa.end += a.start;
                    capas.push(capa);
                }
            }
            "motion_anuncio" => {
                let a: AnuncioProductoPanel = serde_json::from_value(r.payload.clone())?;
                validar_anuncio_producto(&a)?;
                let fin = a
                    .start
                    .checked_add(a.anuncio.duracion)
                    .ok_or_else(|| err("Anuncio de producto: desbordamiento de frames"))?;
                if fin > frames {
                    return Err(err(format!(
                        "Anuncio de producto {} fuera de la secuencia ({fin} > {frames} frames)",
                        r.id
                    )));
                }
                let (escena, _) = a.anuncio.generar().map_err(err)?;
                for mut capa in escena.layers {
                    capa.id = format!("panel:{}:{}", r.id, capa.id);
                    capa.start += a.start;
                    capa.end += a.start;
                    capas.push(capa);
                }
            }
            "composicion_html" => {
                let c: ComposicionHtmlPanel = serde_json::from_value(r.payload.clone())?;
                let comp = compilar_html_panel(&c)?;
                let fin = c
                    .start
                    .checked_add(comp.duracion_frames)
                    .ok_or_else(|| err("Composición HTML: desbordamiento de frames"))?;
                if fin > frames {
                    return Err(err(format!(
                        "Composición HTML {} fuera de la secuencia ({fin} > {frames} frames)",
                        r.id
                    )));
                }
                for mut capa in comp.escena.layers {
                    capa.id = format!("panel:{}:{}", r.id, capa.id);
                    capa.start += c.start;
                    capa.end += c.start;
                    capas.push(capa);
                }
            }
            "grafo_creativo" => {
                let p: super::grafo_web3d::PiezaGrafo =
                    serde_json::from_value(r.payload.clone())?;
                capas.extend(super::grafo_web3d::capas_de_pieza(&p, &r.id, frames)?);
            }
            "imagen_web" => {
                let p: super::imagen_web::PiezaImagenWeb =
                    serde_json::from_value(r.payload.clone())?;
                capas.extend(super::imagen_web::capas_de_pieza(&p, &r.id, frames)?);
            }
            _ => {}
        }
    }
    resolver_enlaces(registros, &indice_origen, &enlaces, &mut capas)?;
    Ok(capas)
}

/// Segunda pasada del pick-whip: resuelve cada enlace contra la
/// capa origen ya construida (cadenas en orden de dependencia, con
/// detección de ciclos). El valor se muestrea cuadro a cuadro en
/// tiempo de secuencia y debe caber en el rango declarado: fuera
/// de rango se abstiene nombrando pieza, cuadro y valor.
fn resolver_enlaces(
    registros: &[primitivas::Registro],
    indice_origen: &std::collections::BTreeMap<String, usize>,
    enlaces: &[(String, usize, PiezaExpresion)],
    capas: &mut [motion::Layer],
) -> Result<()> {
    if enlaces.is_empty() {
        return Ok(());
    }
    let por_id: std::collections::BTreeMap<&str, &primitivas::Registro> =
        registros.iter().map(|r| (r.id.as_str(), r)).collect();
    let enlace_de: std::collections::BTreeMap<&str, &(String, usize, PiezaExpresion)> =
        enlaces.iter().map(|e| (e.0.as_str(), e)).collect();
    fn resolver(
        id: &str,
        por_id: &std::collections::BTreeMap<&str, &primitivas::Registro>,
        indice_origen: &std::collections::BTreeMap<String, usize>,
        enlace_de: &std::collections::BTreeMap<&str, &(String, usize, PiezaExpresion)>,
        capas: &mut [motion::Layer],
        resueltos: &mut std::collections::BTreeSet<String>,
        cadena: &mut Vec<String>,
    ) -> Result<()> {
        if resueltos.contains(id) {
            return Ok(());
        }
        if cadena.iter().any(|c| c == id) {
            return Err(err(format!(
                "Enlace en ciclo: {} → {id}; rompe el ciclo quitando un enlace",
                cadena.join(" → ")
            )));
        }
        let Some((_, indice_capa, pieza)) = enlace_de.get(id) else {
            return Ok(());
        };
        let (indice_capa, pieza) = (*indice_capa, pieza.clone());
        let enlace = pieza.enlace.as_ref().unwrap();
        if enlace.registro_origen == id {
            return Err(err(format!(
                "La pieza «{id}» se enlaza a sí misma; elige otra pieza como origen"
            )));
        }
        // El origen se resuelve antes si también es un enlace.
        cadena.push(id.to_string());
        let previo = resolver(
            &enlace.registro_origen,
            por_id,
            indice_origen,
            enlace_de,
            capas,
            resueltos,
            cadena,
        );
        cadena.pop();
        previo?;
        let Some(&indice_origen_capa) = indice_origen.get(&enlace.registro_origen) else {
            return Err(err(match por_id.get(enlace.registro_origen.as_str()) {
                None => format!(
                    "La pieza «{id}» sigue a «{}», que no existe en el documento; crea primero el origen o quita el enlace",
                    enlace.registro_origen
                ),
                Some(r) if !r.enabled => format!(
                    "La pieza «{id}» sigue a «{}», que está apagada; enciéndela o quita el enlace",
                    enlace.registro_origen
                ),
                Some(r) => format!(
                    "La pieza «{id}» sigue a «{}» ({}), que no es una pieza única de sólido o expresión; elige una de esas como origen",
                    enlace.registro_origen, r.clase
                ),
            }));
        };
        let (scalar_origen, inicio_origen) = {
            let capa_origen = &capas[indice_origen_capa];
            (
                scalar_de(capa_origen, &enlace.parametro_origen)
                    .ok_or_else(|| err("Parámetro de origen de enlace desconocido"))?
                    .clone(),
                capa_origen.start,
            )
        };
        let factor = enlace.factor_milli as f64 / 1000.;
        let desplazamiento = enlace.desplazamiento_milli as f64 / 1000.;
        let (minimo, maximo) = (
            enlace.rango_milli[0] as f64 / 1000.,
            enlace.rango_milli[1] as f64 / 1000.,
        );
        let mut claves = Vec::with_capacity((pieza.end - pieza.start) as usize);
        for frame in pieza.start..pieza.end {
            // Tiempo de secuencia: fuera de su tramo el origen
            // mantiene el valor de su borde (Scalar::at acota).
            let origen = f64::from(scalar_origen.at(frame as f64 - inicio_origen as f64));
            let valor = origen * factor + desplazamiento;
            if !valor.is_finite() || valor < minimo - 1e-6 || valor > maximo + 1e-6 {
                return Err(err(format!(
                    "El enlace de «{id}» se sale de su rango en el cuadro {frame}: {} = {valor:.3} fuera de [{minimo:.3}, {maximo:.3}]; ajusta factor, desplazamiento o rango",
                    etiqueta_parametro(&enlace.parametro)
                )));
            }
            claves.push(motion::Key {
                frame: frame - pieza.start,
                value: valor as f32,
                bezier: [0., 0., 1., 1.],
            });
        }
        asignar_parametro(
            &mut capas[indice_capa],
            &enlace.parametro,
            motion::Scalar::Animated(claves),
        )?;
        resueltos.insert(id.to_string());
        Ok(())
    }
    let mut resueltos = std::collections::BTreeSet::new();
    for (id, _, _) in enlaces {
        resolver(
            id,
            &por_id,
            indice_origen,
            &enlace_de,
            capas,
            &mut resueltos,
            &mut Vec::new(),
        )?;
    }
    Ok(())
}

/// Validación cruzada de enlaces contra el documento completo:
/// corre en cada transacción (`primitivas::validate_all`), así un
/// enlace a un origen inexistente/apagado, un ciclo o un valor
/// fuera de rango se abstienen al aprobar, no a mitad de la
/// entrega. Sin enlaces activos no cuesta nada.
pub fn validar_enlaces(registros: &[primitivas::Registro]) -> Result<()> {
    let hay_enlace = registros
        .iter()
        .filter(|r| r.enabled && r.clase == "expression")
        .any(|r| {
            serde_json::from_value::<PiezaExpresion>(r.payload.clone())
                .is_ok_and(|p| p.enlace.is_some())
        });
    if !hay_enlace {
        return Ok(());
    }
    capas_de_registros(registros, u64::MAX / 2).map(|_| ())
}

// ------------------------------------------------------------ motivos/op
pub fn motivos_de(clase: &str, payload: &Value) -> Vec<String> {
    match clase {
        "solid" => serde_json::from_value::<Solido>(payload.clone()).map_or(vec![], |s| {
            vec![format!(
                "sólido rgb{:?}/1000 blend {} frames {}..{} opacidad {} claves easing {}",
                s.rgb_milli,
                s.blend,
                s.start,
                s.end,
                s.opacity_keys.len(),
                s.easing
            )]
        }),
        "humo_titulo" => {
            serde_json::from_value::<HumoTitulo>(payload.clone()).map_or(vec![], |h| {
                vec![format!(
                    "humo difuso tras el título «{}»: entra deslizándose en {} cuadros, se disuelve en {}, densidad {}/1000, cuadros {}..{} (el texto se quema con los títulos de entrega)",
                    h.titulo, h.entrada, h.salida, h.densidad_milli, h.start, h.end
                )]
            })
        }
        "motion_template" => {
            serde_json::from_value::<InstanciaPlantilla>(payload.clone()).map_or(vec![], |i| {
                vec![format!(
                    "plantilla «{}» v{} {} capas {} frames desde {} digest {}…",
                    i.plantilla.nombre,
                    i.plantilla.version,
                    i.plantilla.capas.len(),
                    i.plantilla.duracion,
                    i.start,
                    &i.plantilla.digest[..12.min(i.plantilla.digest.len())]
                )]
            })
        }
        "expression" => {
            serde_json::from_value::<PiezaExpresion>(payload.clone()).map_or(vec![], |p| {
                if let Some(enlace) = &p.enlace {
                    vec![format!(
                        "enlace: la {} sigue a la {} de «{}» (×{} {:+}), acotada a {:?}/1000, cuadros {}..{}",
                        etiqueta_parametro(&enlace.parametro),
                        etiqueta_parametro(&enlace.parametro_origen),
                        enlace.registro_origen,
                        enlace.factor_milli as f64 / 1000.,
                        enlace.desplazamiento_milli as f64 / 1000.,
                        enlace.rango_milli,
                        p.start,
                        p.end
                    )]
                } else if let Some(e) = &p.expresion {
                    vec![format!(
                        "expresión {} = {} acotada a {:?}/1000 frames {}..{}",
                        e.parametro, e.expresion, e.rango_milli, p.start, p.end
                    )]
                } else {
                    vec![]
                }
            })
        }
        "scene3d" => super::panel3d::motivos_de(payload),
        "cuentagotas" => super::cuentagotas::motivos_de(payload),
        "estilo_animado" => {
            serde_json::from_value::<EstiloAnimado>(payload.clone()).map_or(vec![], |e| {
                let mut m = vec![format!(
                    "estilo animado «{}»: entra en {} cuadros con curva {}, sale en {}, cuadros {}..{}",
                    e.elemento, e.entrada, e.easing, e.salida, e.start, e.end
                )];
                if e.ritmo_bpm > 0 {
                    m.push(format!(
                        "pulso de ritmo a {} BPM (amplitud {}/1000), determinista por cuadro",
                        e.ritmo_bpm, e.pulso_milli
                    ));
                }
                if e.sigue_sujeto {
                    m.push(
                        "seguimiento del sujeto pedido: se abstiene declarado hasta conectar la trayectoria predicha"
                            .into(),
                    );
                }
                m
            })
        }
        "color_profesional" => {
            serde_json::from_value::<douno_linear_render::residencia::Grafo>(payload.clone())
                .map_or(vec![], |g| {
                    vec![format!(
                        "color profesional: {} nodos componibles (primarias/curvas/secundaria/look) en el grafo de la entrega, con scopes de control de calidad sobre lo producido",
                        g.nodos.len()
                    )]
                })
        }
        "plantilla_escena" => {
            serde_json::from_value::<PlantillaEscena>(payload.clone()).map_or(vec![], |p| {
                vec![format!(
                    "plantilla de escena «{}»: {} partes medidas ({} ajustables), velocidad ×{:.2}, cuadros {}..{}",
                    p.nombre,
                    p.partes.len(),
                    p.partes.iter().filter(|x| x.ajustable).count(),
                    p.factor_velocidad_milli as f64 / 1000.0,
                    p.start,
                    p.end
                )]
            })
        }
        "motion_mapa" => {
            serde_json::from_value::<AnuncioMapa>(payload.clone()).map_or(vec![], |a| {
                let informe = a.escena.generar().map(|(_, i)| i).ok();
                vec![
                    format!(
                        "anuncio de mapa hacia «{}»: buscador que teclea, ruta luminosa, tarjetas flotantes y lema «{}», {:.0} s a {} BPM desde el cuadro {}",
                        a.escena.destino,
                        a.escena.lema,
                        a.escena.duracion as f64 / a.escena.fps as f64,
                        a.escena.bpm,
                        a.start
                    ),
                    informe.map_or_else(
                        || "sin informe de calidad".into(),
                        |i| format!(
                            "{} capas, cortes en los cuadros {:?} al ritmo (error máx. {:.0} ms), contraste de texto {:.1}:1",
                            i.capas, i.cortes, i.error_ritmo_max_ms, i.contraste_texto
                        ),
                    ),
                ]
            })
        }
        "motion_anuncio" => {
            serde_json::from_value::<AnuncioProductoPanel>(payload.clone()).map_or(vec![], |a| {
                let revision = a.anuncio.generar().ok().map(|(escena, _)| {
                    motion::director::revisar_diseno(&escena, a.anuncio.ancho, a.anuncio.fps)
                });
                vec![
                    format!(
                        "anuncio de «{}» desde logo y {} fotos: producto 3D que gira, beneficios y llamada «{}», {:.0} s a {} BPM desde el cuadro {}",
                        a.anuncio.marca,
                        a.anuncio.fotos.len(),
                        a.anuncio.llamada,
                        a.anuncio.duracion as f64 / a.anuncio.fps as f64,
                        a.anuncio.bpm,
                        a.start
                    ),
                    revision.map_or_else(
                        || "sin revisión de diseño".into(),
                        |r| format!(
                            "revisión de diseño determinista: {}/100 con {} hallazgos",
                            r.puntaje,
                            r.hallazgos.len()
                        ),
                    ),
                ]
            })
        }
        "composicion_html" => {
            serde_json::from_value::<ComposicionHtmlPanel>(payload.clone()).map_or(vec![], |c| {
                match compilar_html_panel(&c) {
                    Ok(comp) => {
                        let i = comp.informe();
                        vec![
                            format!(
                                "composición HTML {}x{} a {} fps: {} elementos, {} capas, {:.1} s desde el cuadro {} (seek por fotograma, igual en revisión y entrega)",
                                i.ancho, i.alto, i.fps, i.elementos, i.capas,
                                i.duracion_frames as f64 / i.fps as f64, c.start
                            ),
                            format!(
                                "inventario: {} transformaciones declaradas, 0 abstenciones; contraste mínimo {:.1}:1; factor HDR máximo {:.2}",
                                i.transformaciones, i.contraste_min, i.factor_hdr_max
                            ),
                        ]
                    }
                    Err(e) => vec![format!("composición HTML no compilable: {e}")],
                }
            })
        }
        "video_3d" => {
            serde_json::from_value::<Video3dPanel>(payload.clone()).map_or(vec![], |v| {
                match v.video.generar() {
                    Ok((_, i)) => vec![
                        format!(
                            "video 3D «{}»: producto procedural con cámara orbital de {:.0} grados, {} tarjetas UI 3D, {:.1} s desde el cuadro {}",
                            v.video.etiqueta, i.orbita_deg, i.tarjetas, i.duracion_s, v.start
                        ),
                        format!(
                            "{} objetos, {} triángulos, {} claves de animación; materiales físicos y sombras del motor propio; factor HDR {:.2}",
                            i.objetos, i.triangulos, i.claves_totales, i.factor_hdr
                        ),
                    ],
                    Err(e) => vec![format!("video 3D no generable: {e}")],
                }
            })
        }
        "morphing" => super::morph_formas::motivos_morphing(payload),
        "forma_rapida" => super::morph_formas::motivos_forma(payload),
        "splats" => serde_json::from_value::<super::superficie_splats::PiezaSplats>(payload.clone())
            .map_or(vec![], |p| super::superficie_splats::motivos_de(&p)),
        "plugin_wasm" => serde_json::from_value::<super::plugin_wasm_journal::PiezaPluginWasm>(payload.clone())
            .map_or(vec![], |p| super::plugin_wasm_journal::motivos_de(&p)),
        "grafo_creativo" => serde_json::from_value::<super::grafo_web3d::PiezaGrafo>(payload.clone())
            .map_or(vec![], |p| super::grafo_web3d::motivos_de(&p)),
        "imagen_web" => serde_json::from_value::<super::imagen_web::PiezaImagenWeb>(payload.clone())
            .map_or(vec![], |p| super::imagen_web::motivos_de(&p)),
        "comp_espacial" => serde_json::from_value::<
            douno_linear_render::espacial_fase4::ComposicionEspacial,
        >(payload.clone())
        .map_or(vec![], |p| super::comp_espacial::motivos_de(&p)),
        _ => vec![],
    }
}

pub(crate) fn op_registro(id: &str, clase: &str, payload: Value) -> Result<commands::Edit> {
    validar_payload(clase, &payload)?;
    let motivos = motivos_de(clase, &payload);
    if motivos.is_empty() {
        return Err(err("Panel: sin motivos visibles no entra al journal"));
    }
    Ok(commands::Edit::SetPrimitive {
        registro: primitivas::Registro::nuevo(
            id.into(),
            clase.into(),
            None,
            None,
            payload,
            motivos,
        )?,
    })
}

pub fn op_estilo_animado(id: &str, e: &EstiloAnimado) -> Result<commands::Edit> {
    op_registro(id, "estilo_animado", serde_json::to_value(e)?)
}
pub fn op_color_profesional(
    id: &str,
    g: &douno_linear_render::residencia::Grafo,
) -> Result<commands::Edit> {
    op_registro(id, "color_profesional", serde_json::to_value(g)?)
}
pub fn op_plantilla_escena(id: &str, p: &PlantillaEscena) -> Result<commands::Edit> {
    op_registro(id, "plantilla_escena", serde_json::to_value(p)?)
}
pub fn op_solido(id: &str, s: &Solido) -> Result<commands::Edit> {
    op_registro(id, "solid", serde_json::to_value(s)?)
}
pub fn op_humo_titulo(id: &str, h: &HumoTitulo) -> Result<commands::Edit> {
    op_registro(id, "humo_titulo", serde_json::to_value(h)?)
}
pub fn op_plantilla(id: &str, i: &InstanciaPlantilla) -> Result<commands::Edit> {
    op_registro(id, "motion_template", serde_json::to_value(i)?)
}
pub fn op_expresion(id: &str, p: &PiezaExpresion) -> Result<commands::Edit> {
    op_registro(id, "expression", serde_json::to_value(p)?)
}

/// Enlaza una pieza a otra desde el panel (pick-whip): la pieza
/// destino lleva `enlace` y ninguna fórmula. La validación cruzada
/// contra el documento corre al aprobar (`validar_enlaces`).
pub fn op_pick_whip(id: &str, p: &PiezaExpresion) -> Result<commands::Edit> {
    if p.enlace.is_none() || p.expresion.is_some() {
        return Err(err(
            "El enlace lleva destino y origen, sin fórmula: usa la expresión para fórmulas",
        ));
    }
    op_registro(id, "expression", serde_json::to_value(p)?)
}

// ------------------------------------------------- anuncio de mapa/producto
/// Anuncio de mapa programable (paquete D): pin propio, buscador
/// con tecleo, mapa procedural, ruta luminosa, tarjetas flotantes,
/// cámara orbital y lema al ritmo. Parámetros journalados; la
/// escena se genera determinista al componer, igual en revisión y
/// entrega, y deshacer restaura el documento exacto.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AnuncioMapa {
    pub start: u64,
    pub escena: motion::mapa::MapaMotion,
}

/// Anuncio de producto desde logo+fotos (paquete D): hook de marca,
/// producto 3D procedural orbitando, fotos con beneficio y llamada,
/// con director de timing y revisión de diseño determinista.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AnuncioProductoPanel {
    pub start: u64,
    pub anuncio: motion::director::AnuncioProducto,
}

pub fn validar_anuncio_mapa(a: &AnuncioMapa) -> Result<()> {
    a.escena.validar().map_err(err)?;
    // Genera una vez para abstener al aprobar, no al entregar.
    a.escena.generar().map_err(err)?;
    Ok(())
}

pub fn validar_anuncio_producto(a: &AnuncioProductoPanel) -> Result<()> {
    a.anuncio.validar().map_err(err)?;
    a.anuncio.generar().map_err(err)?;
    Ok(())
}

pub fn op_mapa(id: &str, a: &AnuncioMapa) -> Result<commands::Edit> {
    op_registro(id, "motion_mapa", serde_json::to_value(a)?)
}

pub fn op_anuncio(id: &str, a: &AnuncioProductoPanel) -> Result<commands::Edit> {
    op_registro(id, "motion_anuncio", serde_json::to_value(a)?)
}

/// Composición HTML declarativa (paquete 4): el journal guarda el
/// HTML/CSS; la timeline determinista se compila al componer con
/// parser propio (sin Chromium ni JavaScript). Si el inventario
/// trae abstenciones, se abstiene nombrándolas: nada se pierde en
/// silencio. Plantillas anuncio/mapa en `motion::html`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ComposicionHtmlPanel {
    pub start: u64,
    pub html: String,
    #[serde(default = "ancho_html_defecto")]
    pub ancho: u32,
    #[serde(default = "alto_html_defecto")]
    pub alto: u32,
    #[serde(default = "fps_html_defecto")]
    pub fps: u32,
    #[serde(default = "duracion_html_defecto")]
    pub duracion_s: f64,
}
fn ancho_html_defecto() -> u32 {
    1080
}
fn alto_html_defecto() -> u32 {
    1920
}
fn fps_html_defecto() -> u32 {
    30
}
fn duracion_html_defecto() -> f64 {
    10.
}

pub fn compilar_html_panel(c: &ComposicionHtmlPanel) -> Result<motion::html::ComposicionHtml> {
    let comp =
        motion::html::compilar(&c.html, c.ancho, c.alto, c.fps, c.duracion_s).map_err(err)?;
    let abstenciones = comp.abstenciones();
    if !abstenciones.is_empty() {
        let lista: Vec<String> = abstenciones
            .iter()
            .take(6)
            .map(|e| format!("{}: {}", e.elemento, e.motivo))
            .collect();
        return Err(err(format!(
            "Composición HTML con {} abstenciones ({}); corrígelas o quítalas, no se sustituyen en silencio",
            abstenciones.len(),
            lista.join("; ")
        )));
    }
    Ok(comp)
}

pub fn validar_composicion_html(c: &ComposicionHtmlPanel) -> Result<()> {
    compilar_html_panel(c).map(|_| ())
}

pub fn op_composicion_html(id: &str, c: &ComposicionHtmlPanel) -> Result<commands::Edit> {
    op_registro(id, "composicion_html", serde_json::to_value(c)?)
}

/// Video 3D programable (paquete 4): parámetros journalados; la
/// escena del motor 3D propio se genera al componer (cámara
/// orbital, producto procedural PBR, tarjetas UI 3D, τ horneado).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Video3dPanel {
    pub start: u64,
    pub video: douno_linear_render::video3d::Video3d,
}

pub fn validar_video_3d(v: &Video3dPanel) -> Result<()> {
    v.video.generar().map_err(err)?;
    Ok(())
}

pub fn op_video_3d(id: &str, v: &Video3dPanel) -> Result<commands::Edit> {
    op_registro(id, "video_3d", serde_json::to_value(v)?)
}

// -------------------------------------------------------------- catálogo
/// Catálogo del panel experto: qué se puede ejecutar desde la superficie
/// del editor, con qué parámetros, keyframes τ(t), preview/digest/undo y
/// cuándo se abstiene. Lo consumen la GUI (sección Panel VFX · Motion) y
/// el CLI `panel-catalogo`; las pruebas de contrato lo mantienen honesto
/// contra las clases reales del journal.
pub fn catalogo() -> Value {
    // Superficie principal en lenguaje de editor: nombre, parámetros
    // y abstención se leen sin jerga de backend. La clase del journal
    // y la superficie técnica viven en `detalle_avanzado` de cada
    // fila. Ámbito y pertenencia al journal se derivan de las
    // enumeraciones canónicas de `primitivas`, no se escriben a mano.
    let entrada = |clase: &str,
                   nombre: &str,
                   superficie: &str,
                   parametros: String,
                   tau: bool,
                   abstencion: &str| {
        let ambito = primitivas::ambito_de(clase);
        json!({
            "clase": clase, "nombre": nombre,
            "parametros": parametros, "keyframes_tau": tau,
            "preview_digest_undo": true, "abstencion": abstencion,
            "ambito": ambito.unwrap_or("superficie"),
            "en_journal": ambito.is_some(),
            "detalle_avanzado": {
                "clase_journal": if ambito.is_some() { json!(clase) } else { Value::Null },
                "superficie": superficie,
            },
        })
    };
    // Corrientes derivadas del registro canónico: nombres y métricas
    // salen del contrato; una corriente nueva aparece sin tocar esto.
    let corrientes = douno_corrientes::registro();
    let nombres_corrientes = corrientes
        .iter()
        .map(|d| d.nombre)
        .collect::<Vec<_>>()
        .join(", ");
    let subtitulos = douno_export::FormatoSubtitulos::TODOS
        .iter()
        .map(|f| f.extension().to_uppercase())
        .collect::<Vec<_>>()
        .join("/");
    // Fusiones motion derivadas de su enumeración canónica, en
    // lenguaje de editor: un modo nuevo aparece sin tocar el texto.
    let fusiones_motion = motion::Blend::TODOS
        .iter()
        .map(|b| b.etiqueta().to_lowercase())
        .collect::<Vec<_>>()
        .join(", ");
    json!({
        "panel": "Efectos · Motion Graphics · Color · Sonido · Entrega",
        "marca": "douno · BY MAUCHRYS",
        // Menú sencillo por modelados importantes: grupos cortos
        // con nombre visible, sin desplegables ni texto infinito.
        // Cada modelado abre su superficie; el detalle vive ahí.
        "modelados": [
            {"nombre": "Escenas", "piezas": ["Plantilla de escena", "Compartir plantillas", "Estilo por referencia", "Corrientes", "RAW de cámara y cine"]},
            {"nombre": "Color", "piezas": ["Color profesional", "Cuentagotas de escena", "Capas de ajuste", "Igualar cámaras"]},
            {"nombre": "Efectos", "piezas": ["Recorte por color", "Máscaras", "Seguimiento", "Transiciones", "Pila de efectos"]},
            {"nombre": "Movimiento", "piezas": ["Estilo animado", "Plantilla motion", "Expresiones y enlaces", "Escena 3D", "Composición por fotograma"]},
            {"nombre": "Anuncios", "piezas": ["Anuncio de mapa", "Anuncio de producto"]},
            {"nombre": "Sonido", "piezas": ["Limpieza de diálogo", "Volumen de la mezcla", "Subtítulos", "Transcribir voz a texto", "Alinear texto a la voz"]},
            {"nombre": "Generación sonora", "piezas": ["Generar banda sonora y Foley", "EdiT Voice: narración en español"]},
            {"nombre": "Entrega", "piezas": ["Entregar todo", "Presets con control de calidad", "Medición", "Importar flujo autorizado"]},
        ],
        "easing": EASINGS,
        "blend_motion": motion::Blend::TODOS.iter().map(|b| b.nombre()).collect::<Vec<_>>(),
        "motores": crate::panel_motor::OPCIONES,
        // Inventario derivado del contrato (P-INT-02): corrientes,
        // operaciones de material y formatos salen de sus
        // enumeraciones canónicas; la prueba de contrato exige fila
        // para cada clase del journal y cada capacidad de
        // formatos/motor, así el inventario no deriva en silencio.
        "corrientes": corrientes.iter().map(|d| json!({
            "nombre": d.nombre,
            "se_mide": d.metrica.nombre,
            "unidad": d.metrica.unidad,
            "promete": d.invariantes,
        })).collect::<Vec<_>>(),
        "raw": crate::raw_editor::inventario_frontera(),
        "operaciones_material": douno_media_io::motor::Operacion::TODAS.iter().map(|op| json!({
            "operacion": op.nombre(),
            "descripcion": op.descripcion_editor(),
        })).collect::<Vec<_>>(),
        "formatos": {
            "entregas": douno_export::PresetNativo::TODOS.iter().map(|preset| json!({
                "id": preset.nombre(),
                "nombre": preset.nombre_producto(),
                "descripcion": preset.descripcion(),
                "volumen_final_lufs": preset.loudness().objetivo_lufs,
                "techo_dbtp": preset.loudness().techo_dbtp,
            })).collect::<Vec<_>>(),
            "capacidades": douno_export::formatos::CAPACIDADES.iter().map(|c| json!({
                "id": c.id,
                "nombre": c.nombre_editor,
                "descripcion": c.descripcion,
                "abstencion": c.abstencion,
            })).collect::<Vec<_>>(),
            "subtitulos": douno_export::FormatoSubtitulos::TODOS.iter().map(|f| json!({
                "id": f.extension(),
                "nombre": format!("Subtítulos {}", f.extension().to_uppercase()),
                "descripcion": "ida y vuelta exacta: lo que entra es lo que sale, cue a cue",
            })).collect::<Vec<_>>(),
        },
        // Entrega como función profesional: derivada del contrato
        // de presets, no texto fijo; sin jerga de motor en la
        // superficie principal (detalle en `detalle_avanzado`).
        "entrega_profesional": {
            "titulo": "Entregar",
            "presets": douno_export::PresetNativo::TODOS.iter().map(|preset| json!({
                "nombre": preset.nombre_producto(),
                "descripcion": preset.descripcion(),
                "volumen_final_lufs": preset.loudness().objetivo_lufs,
                "techo_dbtp": preset.loudness().techo_dbtp,
                "control_calidad": "duración, cuadros, muestras, volumen y huella del archivo verificados tras entregar",
            })).collect::<Vec<_>>(),
            "subtitulos": format!("quemados en pantalla en su momento, o como archivos {subtitulos} junto a la entrega"),
            // Un solo gesto, todos los formatos del perfil: filas
            // derivadas de la enumeración canónica, con el control
            // de calidad de cada formato y las abstenciones
            // declaradas antes de crear archivos.
            "entrega_completa": {
                "titulo": "Entregar todo",
                "descripcion": "un solo gesto entrega todos los formatos del perfil en una carpeta nueva, cada uno verificado tras producirse; lo que no aplica se declara antes de crear archivos y nada se pierde en silencio",
                "formatos": douno_export::FormatoEntrega::TODOS.iter().map(|f| json!({
                    "id": f.id(),
                    "nombre": f.nombre_editor(),
                    "descripcion": f.descripcion(),
                    "destino": f.destino_relativo(),
                    "control_calidad": "geometría, duración, volumen y pico, subtítulos cue a cue y huella de cada archivo, verificados sobre lo producido",
                })).collect::<Vec<_>>(),
                "no_aplica": douno_export::FORMATOS_NO_APLICABLES.iter().map(|(id, nombre, motivo)| json!({
                    "id": id,
                    "nombre": nombre,
                    "motivo": motivo,
                })).collect::<Vec<_>>(),
                "recibo": "entrega.json en la carpeta, con el resultado de cada formato y la huella de cada archivo",
            },
        },
        "detalle_avanzado": {
            "clase_journal": "entrega_nativa",
            "clases_journal": primitivas::CLASES_CLIP.iter()
                .chain(primitivas::CLASES_GRAFICO.iter())
                .chain(primitivas::CLASES_SECUENCIA.iter())
                .collect::<Vec<_>>(),
            "presets": douno_export::PresetNativo::TODOS.iter().map(|p| p.nombre()).collect::<Vec<_>>(),
            "motor": "muxer ISO-BMFF propio raw RGB24 + sowt PCM16, PNG zlib stored, loudness BS.1770 propio; distribución H.264/AAC propia medida (preset mp4_distribucion)",
        },
        "operaciones": [
            entrada("corrientes","Corrientes: el montaje completo en un clic","primitivas-corrientes / corrientes-flujo",
                format!("las {} corrientes como un sistema que compone: {nombres_corrientes}. Una decisión aprueba la propuesta completa; las excepciones vienen ordenadas por impacto para corregir solo lo que importa", corrientes.len()),
                true,"si el material o la referencia no se pueden medir, la corriente afectada se abstiene nombrándola y el resto no se aplica a medias"),
            entrada("style_reference","Estilo por referencia","primitivas-estilo",
                "trae un vídeo de referencia y tu material toma su ritmo de planos, su paleta de color, su volumen y su formato como perfil de estilo compartible; nunca su contenido ni su música".into(),
                true,"sin referencia medible o con material que no casa con el perfil, se dice qué falta en vez de inventar un estilo"),
            entrada("keying","Recorte por color (keying)","primitivas-preview/commit","color de pantalla, umbral y suavidad del recorte, limpieza del borde teñido y contracción del matte".into(),false,"parámetros fuera de cotas o recorte duplicado en el plano"),
            entrada("feather_mask","Máscara con borde suave","primitivas-preview/commit","forma de la máscara con claves en el tiempo del plano y suavidad del borde en píxeles reales".into(),true,"conflicto con otra máscara del mismo plano"),
            entrada("tracked_mask","Máscara que sigue al sujeto","primitivas-mascara-trackeada","sigue el punto marcado cuadro a cuadro con evidencia; si se pierde, retiene la última posición y lo marca".into(),true,"sin evidencia o plano sin textura: se abstiene, no inventa posición"),
            entrada("tracking","Seguimiento de un punto","primitivas-preview/commit","marca un punto y lo sigue con precisión de fracción de píxel, con su evidencia guardada".into(),true,"marca o evidencia inválidas"),
            entrada("stabilization","Estabilización","primitivas-preview/commit","compensa el temblor cuadro a cuadro con zoom de seguridad y medición del temblor antes y después".into(),true,"la compensación no cubre el plano cuadro a cuadro"),
            entrada("transition","Transiciones entre planos","primitivas-preview/commit","33 formas de pasar de un plano al siguiente, incluidas las de luma, la geodésica y el morphing con malla".into(),false,"los planos ya no son vecinos como cuando se aprobó"),
            entrada("freeze_reverse","Congelar, invertir y velocidad","primitivas-preview/commit","curva de velocidad en el tiempo propio del plano: congelar, invertir y acelerar con la voz ajustada".into(),true,"diálogo vinculado sin ajuste de audio equivalente"),
            entrada("title_keyframes","Título animado","primitivas-preview/commit","posición, escala y opacidad del título con claves en el tiempo de su plano".into(),true,"claves fuera de la duración del título"),
            entrada("blend_clip","Modos de fusión del plano (12)","panel Motion del clip","Normal, multiplicar, pantalla, superponer, sumar, diferencia, oscurecer, aclarar, tono, saturación, color y luminosidad".into(),true,"con pila de efectos activa el plano debe quedar en Normal"),
            entrada("adjustment_layer","Capa de ajuste de color","panel Color","corrección de color por tramo, reordenable y duplicable, con look compartible".into(),true,"tramo fuera de la secuencia o máscara espacial no representable"),
            entrada("film_finish","Acabado de película","panel Color (acabado)","grano, brillo suave y halo de luces con semilla fija: el mismo acabado en cada revisión y entrega".into(),false,"valores fuera de cotas o brillo sin radio: se dice el límite en vez de recortar en silencio"),
            entrada("camera_groups","Igualar cámaras","panel Color (grupos de cámara)","agrupa las fuentes de cada cámara y les aplica una misma matriz de igualación; una fuente, un solo grupo".into(),false,"fuente fuera de la secuencia, plano bloqueado o calibración individual previa que se duplicaría"),
            entrada("cuentagotas","Cuentagotas de color de escena","panel Color: señalar el cuadro y elegir destino","muestra el color del punto (1 px, 3×3 o 9×9) y lo convierte en capa de color que neutraliza el parche o lo iguala a un color objetivo, o en color de elemento; la capa se reordena, duplica y apaga como las demás".into(),false,"parche recortado en luces/sombras, mezcla de colores o casi negro: no corrige a ciegas y lo dice; el color tal cual sí puede tomarse como color de elemento"),
            entrada("solid","Sólido con fusión y claves","panel-op solid",format!("color, {} modos de fusión ({fusiones_motion}) y opacidad con claves y curva de entrada/salida propia",motion::Blend::TODOS.len()),true,"fuera de la secuencia o claves fuera de cotas"),
            entrada("humo_titulo","Humo difuso de título","panel-op humo_titulo","capas de humo deterministas con semilla fija que entran deslizándose tras el título, se asientan y se disuelven; mismo humo en revisión y entrega, sin IA".into(),true,"fuera de la secuencia o entrada+salida que no caben en la duración"),
            entrada("motion_template","Plantilla motion compartible","panel-op motion_template","composición reutilizable de capas con tiempos relativos, curvas y expresiones; se comparte como archivo firmado y se instancia donde quieras".into(),true,"archivo alterado o instancia fuera de la secuencia"),
            entrada("expression","Expresión segura y enlace entre piezas","panel-op expression","un parámetro gobernado por una fórmula del cuadro y su tiempo, o enlazado a otro parámetro de otra pieza (sigue su opacidad, posición, tamaño o rotación con factor y desplazamiento); acotado y comprobado cuadro a cuadro antes de aprobar".into(),true,"la fórmula o el enlace se salen de cotas en algún cuadro, el origen no existe o hay un ciclo: se abstiene al aprobar, no a mitad de la entrega"),
            entrada("estilo_animado","Estilo animado programable","panel-op estilo_animado","un elemento que se mete y se anima por programa: entrada y salida con curva propia, pulso de ritmo; mismo estado en revisión y entrega (el seguimiento del sujeto se abstiene declarado hasta conectar su trayectoria)".into(),true,"programa fuera de cotas o seguimiento del sujeto pedido: se abstiene nombrándolo, nunca inventa trayectoria"),
            entrada("color_profesional","Color profesional (primarias, curvas y secundaria)","panel Color profesional","ruedas primarias, curvas de tono/saturación/luminosidad, cualificador por color y ventana con seguimiento, looks componibles en el mismo grafo de la entrega; scopes de control de calidad sobre el cuadro producido".into(),true,"señal declarada distinta del perfil de trabajo o nodo fuera de cotas: se abstiene nombrándolo, no convierte a ciegas"),
            entrada("plantilla_escena","Plantilla de escena ajustable y compartible","panel-op plantilla_escena","escena por partes medidas que puedes mover si algo no ajusta, con velocidad y paleta del plan de adaptación; se comparte entre usuarios como archivo propio firmado, sin cuenta ni nube, y al importarla la personalizas con inventario de lo que se conserva".into(),true,"parte fija, movimiento fuera del cuadro medido o archivo alterado: se abstiene nombrándolo, nunca se pierde un elemento en silencio"),
            entrada("motion_mapa","Anuncio de mapa","panel-op motion_mapa","pin propio, barra de búsqueda que teclea el destino, mapa estilizado que se genera solo, ruta luminosa que se dibuja, tarjetas flotantes, cámara que orbita y lema al ritmo de la música; cambias destino, textos, colores, duración y ritmo y se rehace entero, igual en revisión y entrega".into(),true,"destino o textos fuera de cotas, carácter sin glifo en la fuente propia o anuncio fuera de la secuencia: se abstiene nombrándolo"),
            entrada("motion_anuncio","Anuncio de producto desde logo y fotos","panel-op motion_anuncio","con tu marca, tus fotos y tres beneficios arma el anuncio vertical completo: entrada de logo, producto en 3D que gira con su etiqueta, fotos con movimiento y botón final, todo cortado al ritmo y revisado por reglas de diseño medibles antes de aprobar".into(),true,"textos o fotos fuera de cotas, producto imposible o anuncio fuera de la secuencia: se abstiene nombrándolo"),
            entrada("composicion_html","Composición desde HTML","panel-op composicion_html","escribe la composición como página declarativa (elementos con inicio, duración y pista; animaciones CSS) y EdiT la compila sin navegador a una timeline determinista: seek por fotograma exacto, plantillas de anuncio y de mapa listas, HDR por elemento sin recorte y el mismo cuadro en revisión y entrega".into(),true,"script, recurso externo o propiedad que no se puede honrar: se abstiene nombrándolo en el inventario, nunca se sustituye en silencio"),
            entrada("video_3d","Video 3D de producto","panel-op video_3d","producto procedural (caja, bolsa, botella, esfera o toro) con materiales físicos y etiqueta generada, cámara orbital, tarjetas de interfaz flotantes en 3D, pedestal con sombras y animación en tiempo propio; cambias forma, textos, colores y órbita y se rehace entero".into(),true,"textos, duración, cámara o material fuera de cotas, o pieza fuera de la secuencia: se abstiene nombrándolo"),
            entrada("morphing","Morphing entre planos","panel-op morphing","la forma del plano saliente se deforma hasta la del entrante con mallas por zona: correspondencia de puntos a mano o propuesta automática editable, máscara con borde suave por zona, recorte del área, interpolación en el tiempo propio con curva propia y seguimiento de los puntos durante el corte; fuera de las zonas solo disolución declarada".into(),true,"malla que se pliega, correspondencia sin evidencia o clips que ya no son vecinos: se abstiene nombrándolo, nunca disuelve en silencio"),
            entrada("forma_rapida","Forma rápida: la forma que no existe","panel-op forma_rapida","biblioteca procedural de formas (estrella, corazón, engranaje, cápsula…), modelado desde una silueta dibujada o desde una foto sin IA, importación OBJ/glTF/.blend con inventario y plantillas compartibles firmadas; la forma nace en el editor, gira si quieres y se compone igual en revisión y entrega".into(),true,"silueta que se cruza, foto que no separa sujeto de fondo, plantilla alterada o modelo fuera de presupuesto: se abstiene con el motivo y el inventario de lo que no entra"),
            entrada("grafo_creativo","Todo conectado: un gesto mueve a los demás","panel-op grafo_creativo","el sonido aviva las partículas y escala el título, el seguimiento arrastra máscara y luz, los fonemas posan los labios, el color tiñe la atmósfera y la física suena como Foley: acoplamientos con curva y ganancia sobre el reloj exacto de la secuencia, persistidos en el proyecto y deshacibles; lo visual compone en revisión y entrega igual".into(),true,"ciclo entre acoplamientos, enlace con unidad que no casa o señal sin medir: se abstiene nombrándolo, nunca convierte en silencio"),
            entrada("scene3d","Escena 3D (cámara, luces y materiales)","panel-op scene3d","objetos y modelos importados con materiales físicos, jerarquía padre-hijo, claves y expresiones por canal, sombras y suavizado de bordes".into(),true,"escena fuera de presupuesto, expresión que se sale de cotas o pieza fuera de la secuencia"),
            entrada("ingenieria_compositiva","Composición por fotograma, texto a la voz y flujo autorizado","ingenieria_compositiva: interpolar/resorte/secuencia, alinear_texto_voz, grafo tipado, manifiesto HLS/DASH","un elemento entra con resorte e interpolación por fotograma en su secuencia; la voz del video se transcribe a texto en español con proveedor local opcional y cues por programación dinámica con turnos para revisión; un texto ya transcrito se alinea a la voz medida palabra a palabra; las operaciones se ordenan como grafo tipado fusionando las puntuales en una pasada; un flujo propio o autorizado se importa eligiendo rendición con el motivo a la vista".into(),true,"sin voz medida no se inventan tiempos; grafo con ciclo o puertos mezclados se nombra; flujo protegido se rechaza y se ofrece importarlo como archivo por la vía oficial"),
            entrada("tipografia_cinetica","Tipografía cinética","panel de gráficos","texto animado por palabra y letra con curvas propias, compuesto igual en revisión y entrega".into(),true,"fuente o texto que no se puede componer tal cual: se nombra antes de aplicar"),
            entrada("nodal","Composición nodal","vista nodal del editor","compone por nodos con reconstrucción y cámara estimadas desde el material, con su recibo de medición".into(),false,"material sin evidencia suficiente para reconstruir: se abstiene en vez de inventar geometría"),
            entrada("multicamara","Multicámara sincronizada","organización: pistas sincronizadas","ángulos sincronizados por sonido, cortes entre cámaras revisables antes de aplicar".into(),false,"ángulos sin sincronía medible o cortes fuera del tramo revisado"),
            entrada("pila_efectos","Pila de efectos y plantillas","panel de efectos: montar, reordenar, duplicar, apagar sin borrar","el orden de la pila es el orden de montaje; aplicar una plantilla muestra antes qué entra, qué sale y qué se conserva, en modo añadir, sustituir o fusionar".into(),true,"efecto único en conflicto al añadir, presupuesto de efectos o inventario cambiado desde la revisión: no se aplica nada a medias ni se pierde un elemento en silencio"),
            entrada("interop","Blender y After Effects sin perder elementos","importar/exportar desde el editor con inventario previo","Blender por OBJ con materiales o glTF; After Effects por archivo de claves y expresiones, LUT de color y plantilla firmada; antes de tocar el montaje ves qué se conserva, qué se transforma y qué no entra".into(),true,"formatos propietarios de proyecto no se abren: se dice y se ofrece la ruta abierta; texturas, skinning o expresiones sin equivalente quedan nombrados en el inventario, nunca perdidos en silencio"),
            entrada("intercambio_timeline","Intercambio de montaje (OTIO/EDL)","Controles · Montaje: importar EDL con informe de fidelidad","cortes hacia y desde otros editores: el EDL entra al montaje como una sola edición deshacible con su informe de fidelidad (disoluciones conservadas como transición; wipe, key y efectos quedan nombrados antes de aplicar) y el OTIO trae los cortes de imagen".into(),false,"reel sin material registrado, tasa distinta de la secuencia, velocidad implícita o pérdidas no aceptadas: se abstiene nombrándolo y no se aplica nada a medias"),
            entrada("gen_audio","Generar banda sonora, ambiente y Foley","Controles · Sonido: escenas, tempo, modo y semilla","quinto dominio creativo: banda sonora que se adapta a las escenas y reorganiza sus compases si cambia una duración, síntesis y Foley procedural (pasos, impacto, viento, lluvia) con semilla fija; el audio generado entra en su pista editable y deshacible, sin conexión".into(),false,"duración, escenas o parámetros fuera de cotas: se abstiene nombrándolo, nunca recorta en silencio"),
            entrada("edit_voice","EdiT Voice: narración en español mexicano","Controles · Sonido: texto, voz, emoción centrada y R/rr","escribe el texto y elige voz (Citlali, Xóchitl, Rodrigo, Cuauhtémoc…), emoción centrada y peso de la R/rr pesada: narración mexicana con modismos mexas y sincronización por muestra, en su pista editable y deshacible".into(),false,"Kokoro abierto (57 perfiles EdiT mexicanos incl. graves/agudas naturales, o cualquier mezcla/emoción/acento, au.voice con historial): con el modelo Apache-2.0 ~116MB instalado suena Kokoro; sin modelo, respaldo por formantes declarado en el recibo, nunca otra voz en silencio"),
            entrada("motor","Cómo se procesa tu material","selector en el inspector","automático por defecto: trabaja el nuestro y la compatibilidad solo aparece donde aún no llegamos, declarada por material y operación".into(),false,"pedir una vía concreta que no cubre tu material se abstiene con el motivo; nunca se sustituye en silencio"),
            entrada("raw_frontera","RAW de cámara y cine","importar RAW / inspeccionar RAW","foto RAW de Canon, Nikon, Sony, Fujifilm y Panasonic (CR2/CR3, NEF, ARW, RAF, RW2 y DNG) decodificada en el editor con demosaic propio a RGB16 lineal, con inventario firmado y control de calidad; RAW de cine Blackmagic, RED y Canon se reconoce y se inventaría el SDK propietario que instales tú, sin copiarlo".into(),false,"cámara o modo nuevo no cubierto, patrón de sensor fuera del demosaic propio o RAW de cine sin tu SDK instalado: se abstiene nombrándolo y nunca usa la vista previa incrustada en silencio"),
            entrada("medicion","Medición del material y del cuadro","inspector: medición por material; scopes del cuadro compuesto","duración, tamaño, cuadros y canales de cada material; volumen y picos del sonido; histograma, forma de onda y vectorscopio del cuadro tal como se verá".into(),false,"material no localizado, solo cabecera legible o volumen bajo el suelo de medición: se dice qué no se midió"),
            entrada("audio_cleanup","Limpieza de diálogo","primitivas-limpieza-dialogo","quita clics, zumbido de red, sibilancia y ruido, con volumen final y techo de picos".into(),false,"sin medición no se adivina la ganancia"),
            entrada("mezcla","Volumen de la mezcla del plan","plan aplicado de corrientes/estilo","la ganancia de volumen que fijó el plan aprobado, aplicada sobre la mezcla y deshacible con su transacción".into(),false,"ganancia fuera de cotas o plan que ya no es el aprobado"),
            entrada("subtitle_track","Pista de subtítulos","primitivas-preview/commit",format!("subtítulos {subtitulos} con ida y vuelta exacta, cue a cue"),false,"lo no representable sin pérdida se rechaza nombrándolo"),
            entrada("web_relieve","Relieve 3D desde composición web","Controles · Relieve y 3D: composición, cuadro capturado y duración","captura un cuadro de tu composición declarativa y lo convierte en relieve editable con textura, en su tramo del montaje y deshacible; sin scripts ni recursos externos".into(),false,"cuadro o duración fuera de rango, o composición con valores fuera del rango SDR: se abstiene nombrándolo"),
            entrada("splats","Gaussian Splatting desde foto","Controles · Relieve y 3D: foto, detalle, órbita e inclinación","tu foto se convierte en splats gaussianos con profundidad estimada sin IA y se renderiza cuadro a cuadro con la cámara interpolada entre el encuadre inicial y el final que apruebas, ordenado por profundidad y componiendo igual en revisión y entrega; el dorso no se inventa".into(),false,"foto sin silueta medible, órbita fuera de cotas o más splats que el presupuesto: se abstiene nombrándolo y sugiere subir el detalle de rejilla"),
        entrada("imagen_web","Imagen ↔ código ↔ web ↔ video ↔ 3D","panel-op imagen_web / MCP img.pieza","tu imagen se vuelve código y SVG editables sincronizados a tres bandas (conflictos tipados, nunca sobrescritura silenciosa), con residuo raster híbrido, horneado cuadro a cuadro con reloj racional en revisión y entrega y silueta extruida PBR".into(),false,"ids código/SVG que no casan, rango fuera de la secuencia o SVG que el motor web no honra: se abstiene nombrándolo"),
        entrada("comp_espacial","Composición espacial 2.5D/3D","Controles · Relieve y 3D: escena, dirección semántica, ramas","escena 2.5D/3D con extrusión Bézier, procedural, booleanas, modificadores, PBR con sombras, volumétrica, DOF, motion blur, partículas, tracking, Gaussian y morphing, dirigida por intención con alternativas Q(x) y ramas creativas con memoria; mismo render en revisión y entrega".into(),false,"escena inválida, rango fuera de la secuencia o más de 8 composiciones: se abstiene nombrándolo"),
            entrada("planar_warp","Perspectiva plana nodal","vista nodal: nodo Perspectiva plana con inclinación, escala y giro","inclina el plano como si girara en el espacio con homografía exacta, enlazable al grafo creativo para que el sonido o el seguimiento muevan la perspectiva".into(),true,"inclinación, escala o giro fuera de cotas, o enlace con unidad que no casa: se abstiene nombrándolo"),
            entrada("plugin_wasm","Efecto plugin aislado","Controles · Efectos y vista nodal: archivo del efecto e interruptor","un efecto de terceros corre aislado sobre los píxeles del cuadro, sin acceso a tus archivos ni a la red, con presupuesto de cálculo acotado y resultado determinista; entra al montaje en su tramo, se compone igual en revisión y entrega y se deshace como cualquier efecto; si falla, el cuadro queda intacto".into(),false,"módulo con acceso al anfitrión, memoria o cálculo fuera de presupuesto, o fallo al ejecutar: se abstiene nombrándolo y no toca el cuadro"),
            entrada("entrega_nativa","Entrega profesional (fundido, títulos, subtítulos, volumen)","panel de entrega","fundido entre planos, títulos y subtítulos quemados en pantalla, volumen final medido, preset de entrega con control de calidad del archivo y Entregar todo: un solo gesto produce todos los formatos del perfil (máster, MP4 máster, imágenes, sonido solo y subtítulos), cada uno verificado; compone efectos, plantillas, velocidad, limpieza y subtítulos de la secuencia".into(),false,"si algo no se puede entregar tal cual (efecto aún no compuesto en la salida, subtítulo que se solapa o carácter no disponible, destino que no casa con el preset) se avisa nombrándolo antes de crear archivos y se sugiere la corrección; nunca se entrega otra cosa en silencio"),
        ],
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expresion_aritmetica_y_variables() {
        let e = compilar_expresion("0.5 + 0.5*sin(pi*t)").unwrap();
        assert!((e.eval(0, 90).unwrap() - 0.5).abs() < 1e-12);
        assert!((e.eval(15, 90).unwrap() - 1.0).abs() < 1e-9);
        let e = compilar_expresion("clamp(frame/dur, 0, 1)^2").unwrap();
        assert!((e.eval(45, 90).unwrap() - 0.25).abs() < 1e-12);
        let e = compilar_expresion("smoothstep(0, 30, tau) * lerp(0.2, 0.8, 0.5)").unwrap();
        assert!((e.eval(30, 90).unwrap() - 0.5).abs() < 1e-12);
    }

    #[test]
    fn expresion_abstenciones() {
        for mala in [
            "",
            "frame +",
            "sistema(frame)",
            "frame; rm",
            "1/0",
            "sqrt(-1)",
            "wiggle(1000, 1, 1)",
            &"1+".repeat(300),
            &"(".repeat(40),
        ] {
            let r = compilar_expresion(mala).and_then(|e| e.muestrear(30, 0., 1.));
            assert!(r.is_err(), "debió abstenerse: {mala:?}");
        }
        // Explota solo en un frame intermedio: el muestreo lo caza.
        let e = compilar_expresion("1/(frame-15)").unwrap();
        assert!(e.muestrear(30, 0., 1.).is_err());
    }

    #[test]
    fn wiggle_determinista_y_acotado() {
        let e = compilar_expresion("wiggle(2, 0.1, 7)").unwrap();
        let a = e.muestrear(90, -1., 1.).unwrap();
        let b = e.muestrear(90, -1., 1.).unwrap();
        assert_eq!(a, b);
        assert!(a.iter().all(|v| v.abs() <= 0.1001));
        assert!(a.iter().any(|v| v.abs() > 0.01), "wiggle plano: {a:?}");
    }

    #[test]
    fn easing_geodesica_aproxima_la_curva_exacta() {
        let bezier = easing("geodesica").unwrap();
        let mut max = 0f64;
        for i in 0..=100 {
            let t = i as f32 / 100.;
            let aprox = motion::geometry::ease(t, bezier) as f64;
            max = max.max((aprox - ease_geodesica(t as f64)).abs());
        }
        println!("easing geodesica: error máximo {max:.5}");
        assert!(max < 0.01, "error {max}");
        assert_eq!(ease_geodesica(0.), 0.);
        assert!((ease_geodesica(1.) - 1.).abs() < 1e-12);
        // Acelera hacia fuera: a mitad de camino va por debajo de lineal.
        assert!(ease_geodesica(0.5) < 0.35);
    }

    fn solido() -> Solido {
        Solido {
            start: 0,
            end: 60,
            rgb_milli: [1000, 0, 0],
            blend: "multiply".into(),
            easing: "geodesica".into(),
            opacity_keys: vec![
                ClaveMilli {
                    frame: 0,
                    valor_milli: 0,
                },
                ClaveMilli {
                    frame: 59,
                    valor_milli: 1000,
                },
            ],
        }
    }

    #[test]
    fn solido_capa_y_abstencion_fuera_de_secuencia() {
        let op = op_solido("sol:1", &solido()).unwrap();
        let commands::Edit::SetPrimitive { registro } = op else {
            panic!("op de panel")
        };
        let capas = capas_de_registros(&[registro.clone()], 90).unwrap();
        assert_eq!(capas.len(), 1);
        assert_eq!(capas[0].blend, motion::Blend::Multiply);
        assert!(capas_de_registros(&[registro], 30).is_err());
        let mut malo = solido();
        malo.blend = "inventado".into();
        assert!(op_solido("sol:2", &malo).is_err());
    }

    #[test]
    fn solido_fusion_tono_color_luminosidad_journal_a_salida() {
        // Journal → salida: los 4 modos nuevos entran por el registro
        // del panel, se componen en la escena motion y el píxel de
        // salida es el blend esperado (no Normal en silencio).
        let bg = [0.25, 0.5, 0.75, 1.];
        for (nombre, modo) in [
            ("hue", motion::Blend::Hue),
            ("saturation", motion::Blend::Saturation),
            ("color", motion::Blend::Color),
            ("luminosity", motion::Blend::Luminosity),
        ] {
            let mut s = solido();
            s.blend = nombre.into();
            s.opacity_keys = vec![ClaveMilli {
                frame: 0,
                valor_milli: 1000,
            }];
            let op = op_solido("sol:hsl", &s).unwrap();
            let commands::Edit::SetPrimitive { registro } = op else {
                panic!("op de panel")
            };
            let capas = capas_de_registros(&[registro], 90).unwrap();
            assert_eq!(capas[0].blend, modo, "{nombre}");
            let escena = motion::Scene {
                layers: capas,
                ..Default::default()
            };
            escena.validate().unwrap();
            let got = escena.prepare(0).pixel(4, 4, 9, 9, bg);
            let want = motion::geometry::blend_over(modo, [1., 0., 0., 1.], bg);
            for i in 0..4 {
                assert!(
                    (got[i] - want[i]).abs() < 1e-6,
                    "{nombre}[{i}] {got:?} vs {want:?}"
                );
            }
            assert_ne!(got, [1., 0., 0., 1.], "{nombre} no debe caer a Normal");
        }
    }

    #[test]
    fn plantilla_compartible_digest_y_expresion() {
        let capa = motion::Layer {
            id: "barra".into(),
            start: 0,
            end: 45,
            shape: motion::Shape::RoundedRect { radius: 0.15 },
            paint: motion::Paint::Solid {
                rgb: [0.65, 0.63, 0.96],
            },
            x: motion::Scalar::Constant(0.),
            y: motion::Scalar::Constant(0.38),
            width: motion::Scalar::Constant(0.42),
            height: motion::Scalar::Constant(0.018),
            rotation: motion::Scalar::Constant(0.),
            opacity: motion::Scalar::Constant(0.85),
            blend: motion::Blend::Screen,
        };
        let p = Plantilla::nueva(
            "Iris inferior".into(),
            45,
            vec![CapaPlantilla {
                capa,
                expresion: Some(ExpresionCapa {
                    parametro: "x".into(),
                    expresion: "-0.28 + 0.56*smoothstep(0, 44, frame)".into(),
                    rango_milli: [-400, 400],
                }),
            }],
        )
        .unwrap();
        let texto = p.exportar().unwrap();
        assert_eq!(Plantilla::importar(&texto).unwrap(), p);
        let alterada = texto.replace("0.85", "0.86");
        assert!(
            Plantilla::importar(&alterada).is_err(),
            "digest debe rechazar"
        );
        // Instancia desplazada con expresión muestreada en τ local.
        let op = op_plantilla(
            "tpl:1",
            &InstanciaPlantilla {
                start: 30,
                plantilla: p,
            },
        )
        .unwrap();
        let commands::Edit::SetPrimitive { registro } = op else {
            panic!("op de panel")
        };
        let capas = capas_de_registros(&[registro], 90).unwrap();
        assert_eq!((capas[0].start, capas[0].end), (30, 75));
        let motion::Scalar::Animated(k) = &capas[0].x else {
            panic!("x gobernada por expresión")
        };
        assert_eq!(k.len(), 45);
        assert!((k[0].value + 0.28).abs() < 1e-6);
        assert!((k[44].value - 0.28).abs() < 1e-6);
    }

    fn pieza_enlace(origen: &str, factor_milli: i32, rango_milli: [i32; 2]) -> PiezaExpresion {
        PiezaExpresion {
            start: 0,
            end: 60,
            forma: FormaBase {
                shape: motion::Shape::Ellipse,
                paint: motion::Paint::Solid { rgb: [1., 1., 1.] },
                x_milli: 0,
                y_milli: 0,
                width_milli: 100,
                height_milli: 100,
                rotation_milli: 0,
                opacity_milli: 1000,
                blend: "normal".into(),
            },
            expresion: None,
            enlace: Some(EnlacePickWhip {
                parametro: "rotation".into(),
                registro_origen: origen.into(),
                parametro_origen: "opacity".into(),
                factor_milli,
                desplazamiento_milli: 0,
                rango_milli,
            }),
        }
    }
    fn registro_de(op: commands::Edit) -> primitivas::Registro {
        let commands::Edit::SetPrimitive { registro } = op else {
            panic!("op de panel")
        };
        registro
    }

    #[test]
    fn enlace_pick_whip_sigue_al_origen_en_cadena() {
        // Sólido con opacidad 0→1 en 60 cuadros; la rotación de la
        // pieza enlazada lo sigue ×360°, y una tercera pieza sigue
        // a la segunda (cadena): su opacidad = rotación/360.
        let origen = registro_de(op_solido("sol:1", &solido()).unwrap());
        let enlazada = registro_de(
            op_pick_whip("expr:giro", &pieza_enlace("sol:1", 360_000, [0, 360_000])).unwrap(),
        );
        let mut tercera = pieza_enlace("expr:giro", 0, [0, 1000]);
        tercera.enlace = Some(EnlacePickWhip {
            parametro: "opacity".into(),
            registro_origen: "expr:giro".into(),
            parametro_origen: "rotation".into(),
            factor_milli: 2,
            desplazamiento_milli: 0,
            rango_milli: [0, 1000],
        });
        // factor 2/1000: opacidad eco = rotación × 0.002.
        let tercera = registro_de(op_pick_whip("expr:eco", &tercera).unwrap());
        // Orden inverso de registros: la resolución no depende de él.
        let registros = vec![tercera, enlazada, origen];
        validar_enlaces(&registros).unwrap();
        let capas = capas_de_registros(&registros, 90).unwrap();
        let giro = capas.iter().find(|c| c.id == "panel:expr:giro").unwrap();
        let eco = capas.iter().find(|c| c.id == "panel:expr:eco").unwrap();
        // Opacidad del sólido en el cuadro 59 = 1 → rotación 360.
        assert!(
            (giro.rotation.at(59.) - 360.).abs() < 0.01,
            "{:?}",
            giro.rotation.at(59.)
        );
        assert!(giro.rotation.at(0.).abs() < 0.01);
        // Cadena: opacidad eco = 360 × 0.002 = 0.72 en el cuadro 59.
        assert!(
            (eco.opacity.at(59.) - 0.72).abs() < 0.01,
            "{:?}",
            eco.opacity.at(59.)
        );
    }

    #[test]
    fn enlace_abstenciones_nombradas() {
        let origen = registro_de(op_solido("sol:1", &solido()).unwrap());
        // Fuera de rango en algún cuadro: se nombra pieza y cuadro.
        let fuera = registro_de(
            op_pick_whip("expr:giro", &pieza_enlace("sol:1", 360_000, [0, 180_000])).unwrap(),
        );
        let e = validar_enlaces(&[origen.clone(), fuera])
            .unwrap_err()
            .to_string();
        assert!(e.contains("expr:giro") && e.contains("cuadro"), "{e}");
        // Origen inexistente.
        let huerfana = registro_de(
            op_pick_whip("expr:giro", &pieza_enlace("no:existe", 1000, [0, 360_000])).unwrap(),
        );
        let e = validar_enlaces(&[huerfana]).unwrap_err().to_string();
        assert!(e.contains("no existe"), "{e}");
        // Auto-enlace.
        let auto = registro_de(
            op_pick_whip("expr:giro", &pieza_enlace("expr:giro", 1000, [0, 360_000])).unwrap(),
        );
        let e = validar_enlaces(&[auto]).unwrap_err().to_string();
        assert!(e.contains("sí misma"), "{e}");
        // Ciclo A→B→A.
        let a = registro_de(
            op_pick_whip("expr:a", &pieza_enlace("expr:b", 1000, [0, 360_000])).unwrap(),
        );
        let b = registro_de(
            op_pick_whip("expr:b", &pieza_enlace("expr:a", 1000, [0, 360_000])).unwrap(),
        );
        let e = validar_enlaces(&[a, b]).unwrap_err().to_string();
        assert!(e.contains("ciclo"), "{e}");
        // Origen apagado.
        let mut apagado = origen.clone();
        apagado.enabled = false;
        let enlazada = registro_de(
            op_pick_whip("expr:giro", &pieza_enlace("sol:1", 360_000, [0, 360_000])).unwrap(),
        );
        let e = validar_enlaces(&[apagado, enlazada])
            .unwrap_err()
            .to_string();
        assert!(e.contains("apagada"), "{e}");
        // Fórmula y enlace a la vez / ninguno: abstención local.
        let mut ambas = pieza_enlace("sol:1", 1000, [0, 360_000]);
        ambas.expresion = Some(ExpresionCapa {
            parametro: "opacity".into(),
            expresion: "0.5".into(),
            rango_milli: [0, 1000],
        });
        assert!(op_expresion("expr:x", &ambas).is_err());
        let mut ninguna = pieza_enlace("sol:1", 1000, [0, 360_000]);
        ninguna.enlace = None;
        assert!(op_expresion("expr:x", &ninguna).is_err());
        // Payload antiguo (solo fórmula) entra y serializa igual.
        let antigua: PiezaExpresion = serde_json::from_value(json!({
            "start": 0, "end": 60,
            "forma": {
                "shape": {"kind": "ellipse"},
                "paint": {"kind": "solid", "rgb": [1.0, 1.0, 1.0]},
                "x_milli": 0, "y_milli": 0, "width_milli": 100,
                "height_milli": 100, "rotation_milli": 0,
                "opacity_milli": 1000, "blend": "normal"
            },
            "expresion": {"parametro": "opacity", "expresion": "0.5", "rango_milli": [0, 1000]}
        }))
        .unwrap();
        assert!(antigua.enlace.is_none());
        let texto = serde_json::to_string(&antigua).unwrap();
        assert!(!texto.contains("enlace"), "{texto}");
    }

    #[test]
    fn superficie_entrega_sin_jerga_de_backend() {
        // Contrato de superficie (orden de Mau): la entrega se usa
        // como función profesional; motor/digest/plomería solo en
        // la sección avanzada declarada.
        let c = catalogo();
        let entrega = c["entrega_profesional"].to_string().to_lowercase();
        // Solo los campos que lee la persona (nombre/parámetros/
        // abstención); la clase y el contrato de aprobación son
        // detalle avanzado.
        let entrada = c["operaciones"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["clase"] == "entrega_nativa")
            .unwrap();
        let entrada_entrega = format!(
            "{} {} {}",
            entrada["nombre"].as_str().unwrap(),
            entrada["parametros"].as_str().unwrap(),
            entrada["abstencion"].as_str().unwrap()
        )
        .to_lowercase();
        for jerga in ["ffmpeg", "nativo", "digest", "backend", "sowt", "muxer"] {
            assert!(
                !entrega.contains(jerga),
                "jerga {jerga} en entrega_profesional"
            );
            assert!(
                !entrada_entrega.contains(jerga),
                "jerga {jerga} en la entrada de entrega"
            );
        }
        // Derivada del contrato: un preset por cada PresetNativo.
        let presets = c["entrega_profesional"]["presets"].as_array().unwrap();
        assert_eq!(presets.len(), douno_export::PresetNativo::TODOS.len());
        for (fila, preset) in presets.iter().zip(douno_export::PresetNativo::TODOS) {
            assert_eq!(fila["nombre"], preset.nombre_producto());
            assert_eq!(
                fila["volumen_final_lufs"].as_f64().unwrap(),
                preset.loudness().objetivo_lufs
            );
        }
        // Entregar todo: una fila por formato de la enumeración
        // canónica y abstenciones declaradas, sin jerga.
        let completa = &c["entrega_profesional"]["entrega_completa"];
        assert_eq!(completa["titulo"], "Entregar todo");
        let formatos = completa["formatos"].as_array().unwrap();
        assert_eq!(formatos.len(), douno_export::FormatoEntrega::TODOS.len());
        for (fila, formato) in formatos.iter().zip(douno_export::FormatoEntrega::TODOS) {
            assert_eq!(fila["id"], formato.id());
            assert_eq!(fila["nombre"], formato.nombre_editor());
        }
        let no_aplica = completa["no_aplica"].as_array().unwrap();
        assert_eq!(no_aplica.len(), douno_export::FORMATOS_NO_APLICABLES.len());
        assert!(
            no_aplica
                .iter()
                .all(|f| !f["motivo"].as_str().unwrap().is_empty())
        );
        // El detalle técnico existe, pero solo en avanzado.
        assert!(
            c["detalle_avanzado"]["motor"]
                .as_str()
                .unwrap()
                .contains("H.264/AAC propia")
        );
    }

    #[test]
    fn catalogo_contra_clases_reales() {
        // Contrato P-INT-02: el catálogo es el inventario completo y
        // derivado. Falla si una clase del journal no tiene fila, si
        // una capacidad de formatos/motor no tiene fila, o si la
        // superficie principal vuelve a hablar en jerga de backend.
        let c = catalogo();
        let ops = c["operaciones"].as_array().unwrap();
        let clases: Vec<&str> = ops.iter().map(|o| o["clase"].as_str().unwrap()).collect();
        let mut unicas = clases.clone();
        unicas.sort_unstable();
        unicas.dedup();
        assert_eq!(clases.len(), unicas.len(), "filas duplicadas: {clases:?}");
        // Toda clase del journal, de las enumeraciones canónicas.
        for clase in primitivas::CLASES_CLIP
            .iter()
            .chain(primitivas::CLASES_GRAFICO.iter())
            .chain(primitivas::CLASES_SECUENCIA.iter())
        {
            let fila = ops
                .iter()
                .find(|o| o["clase"] == *clase)
                .unwrap_or_else(|| panic!("clase del journal sin fila en catálogo: {clase}"));
            assert_eq!(fila["en_journal"], true, "{clase}");
            assert_eq!(
                fila["ambito"],
                primitivas::ambito_de(clase).unwrap(),
                "{clase}"
            );
            assert_eq!(fila["detalle_avanzado"]["clase_journal"], *clase);
        }
        for clase in CLASES_PANEL {
            assert!(clases.contains(&clase), "catálogo sin {clase}");
        }
        // Toda capacidad de formatos y de motor, de su enumeración.
        let capacidades = c["formatos"]["capacidades"].as_array().unwrap();
        for cap in douno_export::formatos::CAPACIDADES {
            assert!(
                capacidades.iter().any(|f| f["id"] == cap.id),
                "capacidad de formatos sin fila: {}",
                cap.id
            );
        }
        let entregas = c["formatos"]["entregas"].as_array().unwrap();
        for preset in douno_export::PresetNativo::TODOS {
            assert!(
                entregas.iter().any(|f| f["id"] == preset.nombre()),
                "preset sin fila: {}",
                preset.nombre()
            );
        }
        let subs = c["formatos"]["subtitulos"].as_array().unwrap();
        for formato in douno_export::FormatoSubtitulos::TODOS {
            assert!(
                subs.iter().any(|f| f["id"] == formato.extension()),
                "formato de subtítulos sin fila: {}",
                formato.extension()
            );
        }
        let operaciones_material = c["operaciones_material"].as_array().unwrap();
        for op in douno_media_io::motor::Operacion::TODAS {
            let fila = operaciones_material
                .iter()
                .find(|f| f["operacion"] == op.nombre())
                .unwrap_or_else(|| panic!("operación de motor sin fila: {}", op.nombre()));
            assert_eq!(fila["descripcion"], op.descripcion_editor());
        }
        // Corrientes derivadas del registro canónico, completas.
        let corrientes = c["corrientes"].as_array().unwrap();
        assert_eq!(corrientes.len(), douno_corrientes::registro().len());
        for d in douno_corrientes::registro() {
            assert!(
                corrientes.iter().any(|f| f["nombre"] == d.nombre),
                "corriente sin fila: {}",
                d.nombre
            );
        }
        // Blend derivado de su enumeración: los 12 modos, en orden, y
        // la fila del sólido los nombra en lenguaje de editor.
        let blend_motion: Vec<&str> = c["blend_motion"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b.as_str().unwrap())
            .collect();
        assert_eq!(
            blend_motion,
            motion::Blend::TODOS
                .iter()
                .map(|b| b.nombre())
                .collect::<Vec<_>>()
        );
        assert_eq!(blend_motion.len(), 12);
        let fila_solido = ops.iter().find(|o| o["clase"] == "solid").unwrap();
        let parametros = fila_solido["parametros"].as_str().unwrap();
        for b in motion::Blend::TODOS {
            assert!(
                parametros.contains(&b.etiqueta().to_lowercase()),
                "sólido sin etiqueta de fusión {}: {parametros}",
                b.etiqueta()
            );
        }
        // Superficie principal sin jerga de backend en ninguna fila;
        // el detalle técnico existe, pero solo en detalle_avanzado.
        for o in ops {
            assert_eq!(o["preview_digest_undo"], true);
            assert!(!o["abstencion"].as_str().unwrap().is_empty());
            assert!(
                !o["detalle_avanzado"]["superficie"]
                    .as_str()
                    .unwrap()
                    .is_empty(),
                "{} sin superficie técnica en avanzado",
                o["clase"]
            );
            let principal = format!(
                "{} {} {}",
                o["nombre"].as_str().unwrap(),
                o["parametros"].as_str().unwrap(),
                o["abstencion"].as_str().unwrap()
            )
            .to_lowercase();
            for jerga in [
                "ffmpeg",
                "backend",
                "digest",
                "journal",
                "primitivas-",
                "panel-op",
                "sha256",
                "sowt",
                "muxer",
                "setmotion",
                "settimelinecolor",
            ] {
                assert!(
                    !principal.contains(jerga),
                    "jerga {jerga} en la superficie principal de {}",
                    o["clase"]
                );
            }
        }
    }
    #[test]
    fn estilo_animado_programa_determinista_y_journalado() {
        let e = EstiloAnimado {
            start: 0,
            end: 90,
            elemento: "Título que respira".into(),
            rgb_milli: [900, 850, 800],
            blend: "normal".into(),
            easing: "geodesica".into(),
            entrada: 15,
            salida: 15,
            desde_milli: [0, 200],
            escala_milli: [800, 1000],
            ritmo_bpm: 120,
            pulso_milli: 50,
            sigue_sujeto: false,
        };
        validar_estilo_animado(&e).unwrap();
        // Con seguimiento pedido se abstiene declarado (sin trayectoria).
        let mut con_seguimiento = e.clone();
        con_seguimiento.sigue_sujeto = true;
        assert!(validar_estilo_animado(&con_seguimiento).is_err());
        // Entra desplazado y transparente; asentado a mitad; sale.
        assert_eq!(e.evaluar(0).opacidad, 0.0);
        assert!((e.evaluar(0).desplazamiento[1] - 0.2).abs() < 1e-9);
        assert!((e.evaluar(45).opacidad - 1.0).abs() < 1e-9);
        assert!(e.evaluar(89).opacidad < 0.2);
        // Determinista: mismo cuadro, mismo estado.
        assert_eq!(e.evaluar(30), e.evaluar(30));
        // Pulso: la escala oscila con el ritmo sin salirse de cotas.
        let escalas: Vec<f64> = (15..75).map(|f| e.evaluar(f).escala).collect();
        assert!(escalas.iter().cloned().fold(0.0f64, f64::max) > 1.0);
        // Entra al journal con motivos visibles.
        let payload = serde_json::to_value(&e).unwrap();
        validar_payload("estilo_animado", &payload).unwrap();
        assert!(!motivos_de("estilo_animado", &payload).is_empty());
        assert!(op_estilo_animado("estilo-1", &e).is_ok());
        // Compone en revisión y entrega: capa motion muestreada
        // del programa (opacidad del cuadro 45 = 1, fuera abstiene).
        let registro = registro_de(op_estilo_animado("estilo-1", &e).unwrap());
        let capas = capas_de_registros(&[registro.clone()], 90).unwrap();
        assert_eq!(capas.len(), 1);
        assert!((capas[0].opacity.at(45.) - 1.0).abs() < 1e-6);
        assert!(capas[0].opacity.at(0.).abs() < 1e-6);
        assert!(capas_de_registros(&[registro], 60).is_err());
        // Fuera de cotas se abstiene nombrando.
        let mut mal = e.clone();
        mal.ritmo_bpm = 999;
        assert!(validar_estilo_animado(&mal).is_err());
    }

    #[test]
    fn html_y_video3d_journalados_y_componen() {
        // HTML: plantilla anuncio compilada a capas motion con offset.
        let c = ComposicionHtmlPanel {
            start: 30,
            html: motion::html::plantilla_anuncio_html("EdiT", &["Rapido"], "Pruébalo"),
            ancho: 1080,
            alto: 1920,
            fps: 30,
            duracion_s: 10.,
        };
        let registro = registro_de(op_composicion_html("html-1", &c).unwrap());
        assert_eq!(registro.clase, "composicion_html");
        assert!(!registro.motivos.is_empty());
        let capas = capas_de_registros(&[registro.clone()], 330).unwrap();
        assert!(capas.len() >= 6 && capas.iter().all(|l| l.start >= 30));
        assert!(capas_de_registros(&[registro], 100).is_err());
        // Script = abstención nombrada al aprobar, no sustitución.
        let mut malo = c.clone();
        malo.html = "<div><script>x()</script></div>".into();
        assert!(op_composicion_html("html-2", &malo).is_err());
        // Video 3D: escena del motor propio por escenas_de_registros.
        let v = Video3dPanel {
            start: 10,
            video: douno_linear_render::video3d::Video3d {
                duracion: 90,
                ..Default::default()
            },
        };
        let registro = registro_de(op_video_3d("v3d-1", &v).unwrap());
        assert_eq!(registro.clase, "video_3d");
        let escenas = crate::panel3d::escenas_de_registros(&[registro.clone()], 100).unwrap();
        assert_eq!(escenas.len(), 1);
        assert_eq!((escenas[0].start, escenas[0].end), (10, 100));
        assert!(crate::panel3d::escenas_de_registros(&[registro], 50).is_err());
    }
}
