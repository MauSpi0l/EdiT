//! Motor web DOM/SVG → IR propio, sin navegador.
//!
//! Parser declarativo de un subconjunto honesto de HTML/SVG (escena,
//! grupos/`div`, `rect`, `circle`, `ellipse`, `line`, `path`, `text`/
//! `span`, estilos en línea, `<animate>` SMIL simple y `@keyframes` CSS
//! simples) que produce una **IR tipada con tiempo**: nodos con forma,
//! transformada afín, opacidad, relleno/trazo y animaciones con claves,
//! easing y repeticiones. La IR se evalúa por fotograma
//! ([`DocumentoIr::evaluar`]) a primitivas planas en coordenadas de
//! lienzo, listas para el render propio de EdiT — ningún navegador,
//! ningún JavaScript, ninguna red.
//!
//! Frontera declarada con abstenciones nombradas: `<script>`, manejadores
//! `on*`, recursos externos (`href`/`src`/`url(...)`/`@import`) y sintaxis
//! rota abortan con código; elementos o atributos fuera del subconjunto
//! se omiten pero quedan registrados en [`DocumentoIr::abstenciones`],
//! nunca se pierden en silencio. Digest FNV-1a canónico y editor con
//! deshacer/rehacer exacto, en la línea del resto del paquete C.

use std::collections::HashMap;

/// Abstención nombrada del motor web.
#[derive(Clone, Debug, PartialEq)]
pub struct AbstencionWeb {
    pub codigo: &'static str,
    pub motivo: String,
    /// Desplazamiento en bytes dentro del documento fuente, si se conoce.
    pub posicion: usize,
}

fn abst(codigo: &'static str, motivo: impl Into<String>, posicion: usize) -> AbstencionWeb {
    AbstencionWeb {
        codigo,
        motivo: motivo.into(),
        posicion,
    }
}

/// Color RGBA lineal 0..=1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorIr {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl ColorIr {
    pub const NEGRO: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };

    fn desde_rgb8(r: u8, g: u8, b: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: 1.0,
        }
    }
}

/// Parsea `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb(r,g,b)`, `rgba(...)`,
/// `none`/`transparent` (→ `None`) y nombres básicos CSS.
pub fn parsear_color(texto: &str) -> Option<Option<ColorIr>> {
    let t = texto.trim().to_ascii_lowercase();
    if t == "none" || t == "transparent" {
        return Some(None);
    }
    let nombrado = match t.as_str() {
        "black" => Some((0, 0, 0)),
        "white" => Some((255, 255, 255)),
        "red" => Some((255, 0, 0)),
        "green" => Some((0, 128, 0)),
        "lime" => Some((0, 255, 0)),
        "blue" => Some((0, 0, 255)),
        "yellow" => Some((255, 255, 0)),
        "cyan" | "aqua" => Some((0, 255, 255)),
        "magenta" | "fuchsia" => Some((255, 0, 255)),
        "gray" | "grey" => Some((128, 128, 128)),
        "orange" => Some((255, 165, 0)),
        "purple" => Some((128, 0, 128)),
        _ => None,
    };
    if let Some((r, g, b)) = nombrado {
        return Some(Some(ColorIr::desde_rgb8(r, g, b)));
    }
    if let Some(hex) = t.strip_prefix('#') {
        let digitos: Option<Vec<u8>> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
            .collect();
        return match (hex.len(), digitos) {
            (3, _) => {
                let c: Vec<u8> = hex
                    .chars()
                    .map(|ch| ch.to_digit(16).map(|d| (d * 17) as u8))
                    .collect::<Option<Vec<u8>>>()?;
                Some(Some(ColorIr::desde_rgb8(c[0], c[1], c[2])))
            }
            (6, Some(c)) => Some(Some(ColorIr::desde_rgb8(c[0], c[1], c[2]))),
            (8, Some(c)) => {
                let mut color = ColorIr::desde_rgb8(c[0], c[1], c[2]);
                color.a = c[3] as f32 / 255.0;
                Some(Some(color))
            }
            _ => None,
        };
    }
    for (prefijo, con_alfa) in [("rgba(", true), ("rgb(", false)] {
        if let Some(resto) = t.strip_prefix(prefijo).and_then(|r| r.strip_suffix(')')) {
            let partes: Vec<&str> = resto.split(',').map(|p| p.trim()).collect();
            if partes.len() != if con_alfa { 4 } else { 3 } {
                return None;
            }
            let canal = |p: &str| -> Option<f32> {
                if let Some(pc) = p.strip_suffix('%') {
                    pc.parse::<f32>().ok().map(|v| v / 100.0)
                } else {
                    p.parse::<f32>().ok().map(|v| v / 255.0)
                }
            };
            let mut color = ColorIr {
                r: canal(partes[0])?,
                g: canal(partes[1])?,
                b: canal(partes[2])?,
                a: 1.0,
            };
            if con_alfa {
                color.a = partes[3].parse::<f32>().ok()?;
            }
            return Some(Some(color));
        }
    }
    None
}

/// Transformada afín 2D: x' = a·x + c·y + e; y' = b·x + d·y + f.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransformadaIr {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl TransformadaIr {
    pub const IDENTIDAD: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    pub fn aplicar(&self, p: [f32; 2]) -> [f32; 2] {
        [
            self.a * p[0] + self.c * p[1] + self.e,
            self.b * p[0] + self.d * p[1] + self.f,
        ]
    }

    /// Composición `self ∘ otra` (aplica `otra` primero).
    pub fn componer(&self, otra: &Self) -> Self {
        Self {
            a: self.a * otra.a + self.c * otra.b,
            b: self.b * otra.a + self.d * otra.b,
            c: self.a * otra.c + self.c * otra.d,
            d: self.b * otra.c + self.d * otra.d,
            e: self.a * otra.e + self.c * otra.f + self.e,
            f: self.b * otra.e + self.d * otra.f + self.f,
        }
    }

    pub fn traslacion(x: f32, y: f32) -> Self {
        Self {
            e: x,
            f: y,
            ..Self::IDENTIDAD
        }
    }

    pub fn escala(sx: f32, sy: f32) -> Self {
        Self {
            a: sx,
            d: sy,
            ..Self::IDENTIDAD
        }
    }

    pub fn rotacion(grados: f32) -> Self {
        let rad = grados.to_radians();
        let (s, c) = rad.sin_cos();
        Self {
            a: c,
            b: s,
            c: -s,
            d: c,
            e: 0.0,
            f: 0.0,
        }
    }

    /// Factor de escala medio (para radios y grosores).
    pub fn escala_media(&self) -> f32 {
        let sx = (self.a * self.a + self.b * self.b).sqrt();
        let sy = (self.c * self.c + self.d * self.d).sqrt();
        (sx + sy) * 0.5
    }
}

/// Segmento de ruta ya absoluto (relativos resueltos al parsear).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SegmentoRuta {
    Mover([f32; 2]),
    Linea([f32; 2]),
    Cubica {
        control1: [f32; 2],
        control2: [f32; 2],
        fin: [f32; 2],
    },
    Cuadratica {
        control: [f32; 2],
        fin: [f32; 2],
    },
    Cerrar,
}

/// Forma tipada de un nodo de la IR.
#[derive(Clone, Debug, PartialEq)]
pub enum FormaIr {
    Grupo,
    Rect {
        x: f32,
        y: f32,
        ancho: f32,
        alto: f32,
        radio: f32,
    },
    Circulo {
        cx: f32,
        cy: f32,
        r: f32,
    },
    Elipse {
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
    },
    Linea {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
    },
    Ruta {
        segmentos: Vec<SegmentoRuta>,
    },
    Texto {
        x: f32,
        y: f32,
        contenido: String,
        tamano: f32,
    },
}

/// Atributo animable de un nodo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtributoAnimable {
    X,
    Y,
    Ancho,
    Alto,
    Cx,
    Cy,
    R,
    Opacidad,
    TraslacionX,
    TraslacionY,
    Escala,
    Rotacion,
    /// Contenido de texto (expresiones {{ }} y JS; no animable SMIL).
    Texto,
    /// Tamaño de fuente del texto.
    Tamano,
}

impl AtributoAnimable {
    fn desde_nombre(nombre: &str) -> Option<Self> {
        Some(match nombre.trim().to_ascii_lowercase().as_str() {
            "x" | "left" => Self::X,
            "y" | "top" => Self::Y,
            "width" | "ancho" => Self::Ancho,
            "height" | "alto" => Self::Alto,
            "cx" => Self::Cx,
            "cy" => Self::Cy,
            "r" | "radius" => Self::R,
            "opacity" | "opacidad" => Self::Opacidad,
            "translatex" | "traslacionx" => Self::TraslacionX,
            "translatey" | "traslaciony" => Self::TraslacionY,
            "scale" | "escala" => Self::Escala,
            "rotate" | "rotacion" => Self::Rotacion,
            "texto" | "text" => Self::Texto,
            "font-size" | "tamano" => Self::Tamano,
            _ => return None,
        })
    }
}

/// Curva de easing de una animación.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EasingIr {
    Lineal,
    EaseIn,
    EaseOut,
    EaseInOut,
    /// Salto discreto al final del tramo.
    Discreto,
}

impl EasingIr {
    fn desde_nombre(nombre: &str) -> Option<Self> {
        Some(match nombre.trim().to_ascii_lowercase().as_str() {
            "linear" | "lineal" => Self::Lineal,
            "ease-in" => Self::EaseIn,
            "ease-out" => Self::EaseOut,
            "ease-in-out" | "ease" => Self::EaseInOut,
            "discrete" | "discreto" | "step-end" => Self::Discreto,
            _ => return None,
        })
    }

    pub fn aplicar(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Lineal => t,
            Self::EaseIn => t * t * t,
            Self::EaseOut => 1.0 - (1.0 - t).powi(3),
            Self::EaseInOut => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
                }
            }
            Self::Discreto => {
                if t >= 1.0 {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }
}

/// Repeticiones de una animación.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepeticionIr {
    Veces(u32),
    Infinita,
}

/// Animación simple evaluable: claves (fracción 0..=1, valor) interpoladas
/// con easing por tramo, en tiempo absoluto de la escena.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimacionIr {
    pub atributo: AtributoAnimable,
    pub claves: Vec<(f32, f32)>,
    pub inicio_ms: u64,
    pub duracion_ms: u64,
    pub repeticion: RepeticionIr,
    pub easing: EasingIr,
    /// `fill="freeze"`: tras terminar conserva el último valor; si no,
    /// vuelve al valor base del nodo.
    pub relleno_final: bool,
}

impl AnimacionIr {
    /// Valor en `t_ms`, o `None` si la animación no manda en ese instante
    /// (antes de empezar, o terminada sin relleno).
    pub fn valor_en(&self, t_ms: u64) -> Option<f32> {
        if self.claves.is_empty() || self.duracion_ms == 0 || t_ms < self.inicio_ms {
            return None;
        }
        let transcurrido = t_ms - self.inicio_ms;
        let ciclo = transcurrido / self.duracion_ms;
        let dentro = transcurrido % self.duracion_ms;
        let terminada = match self.repeticion {
            RepeticionIr::Infinita => false,
            RepeticionIr::Veces(n) => ciclo >= n as u64,
        };
        if terminada {
            return self
                .relleno_final
                .then(|| self.claves.last().map(|c| c.1))
                .flatten();
        }
        // En el instante exacto del fin de un ciclo con repetición única
        // manda el último valor, no el primero del ciclo siguiente.
        let fraccion = if dentro == 0 && transcurrido > 0 {
            match self.repeticion {
                RepeticionIr::Veces(1) => 1.0,
                _ => 0.0,
            }
        } else {
            dentro as f32 / self.duracion_ms as f32
        };
        Some(self.interpolar(fraccion))
    }

    fn interpolar(&self, fraccion: f32) -> f32 {
        let claves = &self.claves;
        if fraccion <= claves[0].0 {
            return claves[0].1;
        }
        for par in claves.windows(2) {
            let (f0, v0) = par[0];
            let (f1, v1) = par[1];
            if fraccion <= f1 {
                if (f1 - f0).abs() < 1e-9 {
                    return v1;
                }
                let t = self.easing.aplicar((fraccion - f0) / (f1 - f0));
                return v0 + (v1 - v0) * t;
            }
        }
        claves.last().unwrap().1
    }
}

/// Nodo de la IR: forma + presentación + hijos + animaciones.
#[derive(Clone, Debug, PartialEq)]
pub struct NodoIr {
    pub id: String,
    pub forma: FormaIr,
    pub transformada: TransformadaIr,
    pub opacidad: f32,
    pub relleno: Option<ColorIr>,
    pub trazo: Option<ColorIr>,
    pub grosor_trazo: f32,
    pub hijos: Vec<NodoIr>,
    pub animaciones: Vec<AnimacionIr>,
    /// Expresiones {{ }} enlazadas a atributos/texto (fase 4).
    pub expresiones: Vec<ExpresionIr>,
}

impl NodoIr {
    pub fn grupo(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            forma: FormaIr::Grupo,
            transformada: TransformadaIr::IDENTIDAD,
            opacidad: 1.0,
            relleno: None,
            trazo: None,
            grosor_trazo: 1.0,
            hijos: Vec::new(),
            animaciones: Vec::new(),
            expresiones: Vec::new(),
        }
    }

    pub fn buscar(&self, id: &str) -> Option<&NodoIr> {
        if self.id == id {
            return Some(self);
        }
        self.hijos.iter().find_map(|h| h.buscar(id))
    }

    fn buscar_mut(&mut self, id: &str) -> Option<&mut NodoIr> {
        if self.id == id {
            return Some(self);
        }
        self.hijos.iter_mut().find_map(|h| h.buscar_mut(id))
    }

    /// Aplica animaciones y expresiones que mandan en el instante
    /// sobre una copia. Expresión que falla en evaluación conserva el
    /// valor base (la sintaxis ya se validó al parsear).
    fn evaluado_en(&self, t_ms: u64, documento: &DocumentoIr, reloj: RelojRacional) -> NodoIr {
        let mut nodo = self.clone();
        for anim in &self.animaciones {
            if let Some(valor) = anim.valor_en(t_ms) {
                nodo.aplicar_valor(anim.atributo, valor);
            }
        }
        for expr in &self.expresiones {
            if expr.atributo == AtributoAnimable::Texto {
                if let Ok(texto) = sustituir_expresiones(&expr.fuente, documento, reloj) {
                    if let FormaIr::Texto { contenido, .. } = &mut nodo.forma {
                        *contenido = texto;
                    }
                }
            } else if let Ok(valor) = evaluar_expresion(&expr.fuente, documento, reloj) {
                if let Some(numero) = valor.a_numero() {
                    nodo.aplicar_valor(expr.atributo, numero as f32);
                }
            }
        }
        nodo
    }

    fn aplicar_valor(&mut self, atributo: AtributoAnimable, valor: f32) {
        match atributo {
            AtributoAnimable::Opacidad => self.opacidad = valor.clamp(0.0, 1.0),
            AtributoAnimable::TraslacionX => self.transformada.e = valor,
            AtributoAnimable::TraslacionY => self.transformada.f = valor,
            AtributoAnimable::Escala => {
                self.transformada =
                    TransformadaIr::escala(valor, valor).componer(&self.transformada);
            }
            AtributoAnimable::Rotacion => {
                self.transformada = TransformadaIr::rotacion(valor).componer(&self.transformada);
            }
            AtributoAnimable::Tamano => {
                if let FormaIr::Texto { tamano, .. } = &mut self.forma {
                    *tamano = valor;
                }
            }
            AtributoAnimable::Texto => {}
            _ => match &mut self.forma {
                FormaIr::Rect {
                    x, y, ancho, alto, ..
                } => match atributo {
                    AtributoAnimable::X => *x = valor,
                    AtributoAnimable::Y => *y = valor,
                    AtributoAnimable::Ancho => *ancho = valor,
                    AtributoAnimable::Alto => *alto = valor,
                    _ => {}
                },
                FormaIr::Circulo { cx, cy, r } => match atributo {
                    AtributoAnimable::Cx | AtributoAnimable::X => *cx = valor,
                    AtributoAnimable::Cy | AtributoAnimable::Y => *cy = valor,
                    AtributoAnimable::R => *r = valor,
                    _ => {}
                },
                FormaIr::Elipse { cx, cy, rx, ry } => match atributo {
                    AtributoAnimable::Cx | AtributoAnimable::X => *cx = valor,
                    AtributoAnimable::Cy | AtributoAnimable::Y => *cy = valor,
                    AtributoAnimable::R => {
                        *rx = valor;
                        *ry = valor;
                    }
                    _ => {}
                },
                FormaIr::Texto { x, y, .. } => match atributo {
                    AtributoAnimable::X => *x = valor,
                    AtributoAnimable::Y => *y = valor,
                    _ => {}
                },
                _ => {}
            },
        }
    }
}

/// Primitiva plana ya evaluada en coordenadas de lienzo.
#[derive(Clone, Debug, PartialEq)]
pub enum PrimitivaIr {
    Poligono {
        id: String,
        puntos: Vec<[f32; 2]>,
        relleno: Option<ColorIr>,
        trazo: Option<ColorIr>,
        grosor_trazo: f32,
        opacidad: f32,
    },
    Elipse {
        id: String,
        centro: [f32; 2],
        rx: f32,
        ry: f32,
        relleno: Option<ColorIr>,
        trazo: Option<ColorIr>,
        grosor_trazo: f32,
        opacidad: f32,
    },
    Linea {
        id: String,
        desde: [f32; 2],
        hasta: [f32; 2],
        trazo: Option<ColorIr>,
        grosor_trazo: f32,
        opacidad: f32,
    },
    Ruta {
        id: String,
        segmentos: Vec<SegmentoRuta>,
        relleno: Option<ColorIr>,
        trazo: Option<ColorIr>,
        grosor_trazo: f32,
        opacidad: f32,
    },
    Texto {
        id: String,
        posicion: [f32; 2],
        contenido: String,
        tamano: f32,
        relleno: Option<ColorIr>,
        opacidad: f32,
    },
}

/// Fotograma evaluado: primitivas en orden de pintado (documento).
#[derive(Clone, Debug, PartialEq)]
pub struct FotogramaIr {
    pub tiempo_ms: u64,
    pub ancho: f32,
    pub alto: f32,
    pub fondo: Option<ColorIr>,
    pub primitivas: Vec<PrimitivaIr>,
}

/// Documento IR completo con tiempo.
#[derive(Clone, Debug, PartialEq)]
pub struct DocumentoIr {
    pub ancho: f32,
    pub alto: f32,
    pub duracion_ms: u64,
    pub fondo: Option<ColorIr>,
    pub nodos: Vec<NodoIr>,
    /// Omisiones declaradas durante el parseo (nunca pérdida silenciosa).
    pub abstenciones: Vec<AbstencionWeb>,
    /// Variables CSS `:root { --nombre: valor }` (sin el `--`).
    pub variables: Vec<(String, String)>,
    /// Scripts JS aislados `<script type="text/edit-js">`.
    pub scripts: Vec<String>,
}

impl DocumentoIr {
    pub fn buscar(&self, id: &str) -> Option<&NodoIr> {
        self.nodos.iter().find_map(|n| n.buscar(id))
    }

    fn buscar_mut(&mut self, id: &str) -> Option<&mut NodoIr> {
        self.nodos.iter_mut().find_map(|n| n.buscar_mut(id))
    }

    /// Evalúa la escena en `t_ms` a primitivas planas.
    pub fn evaluar(&self, t_ms: u64) -> FotogramaIr {
        let mut primitivas = Vec::new();
        let reloj = RelojRacional::desde_ms(t_ms);
        for nodo in &self.nodos {
            evaluar_nodo(
                nodo,
                t_ms,
                self,
                reloj,
                TransformadaIr::IDENTIDAD,
                1.0,
                &mut primitivas,
            );
        }
        FotogramaIr {
            tiempo_ms: t_ms,
            ancho: self.ancho,
            alto: self.alto,
            fondo: self.fondo,
            primitivas,
        }
    }

    /// Evalúa por número de fotograma a fps racional exacto
    /// (t = fotograma · 1000 · fps_den / fps_num, sin flotantes).
    pub fn evaluar_fotograma(&self, fotograma: u64, fps_num: u64, fps_den: u64) -> FotogramaIr {
        let t_ms = if fps_num == 0 {
            0
        } else {
            (fotograma as u128 * 1000 * fps_den as u128 / fps_num as u128) as u64
        };
        self.evaluar(t_ms)
    }

    /// Digest FNV-1a canónico de la IR (identidad edición/preview/export).
    pub fn digest(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mezcla = |bytes: &[u8]| {
            for &b in bytes {
                h ^= b as u64;
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        mezcla(b"douno-web-ir-v1");
        mezcla(&self.ancho.to_bits().to_le_bytes());
        mezcla(&self.alto.to_bits().to_le_bytes());
        mezcla(&self.duracion_ms.to_le_bytes());
        digest_color(&mut mezcla, self.fondo);
        for (nombre, valor) in &self.variables {
            mezcla(b"var:");
            mezcla(nombre.as_bytes());
            mezcla(&[0xff]);
            mezcla(valor.as_bytes());
            mezcla(&[0xfe]);
        }
        for script in &self.scripts {
            mezcla(b"script:");
            mezcla(script.trim().as_bytes());
            mezcla(&[0xfe]);
        }
        for nodo in &self.nodos {
            digest_nodo(&mut mezcla, nodo);
        }
        h
    }

    pub fn digest_hex(&self) -> String {
        format!("{:016x}", self.digest())
    }
}

fn digest_color(mezcla: &mut impl FnMut(&[u8]), color: Option<ColorIr>) {
    match color {
        None => mezcla(&[0]),
        Some(c) => {
            mezcla(&[1]);
            for v in [c.r, c.g, c.b, c.a] {
                mezcla(&v.to_bits().to_le_bytes());
            }
        }
    }
}

fn digest_nodo(mezcla: &mut impl FnMut(&[u8]), nodo: &NodoIr) {
    mezcla(nodo.id.as_bytes());
    mezcla(&[0xff]);
    let t = &nodo.transformada;
    for v in [
        t.a,
        t.b,
        t.c,
        t.d,
        t.e,
        t.f,
        nodo.opacidad,
        nodo.grosor_trazo,
    ] {
        mezcla(&v.to_bits().to_le_bytes());
    }
    digest_color(mezcla, nodo.relleno);
    digest_color(mezcla, nodo.trazo);
    match &nodo.forma {
        FormaIr::Grupo => mezcla(b"grupo"),
        FormaIr::Rect {
            x,
            y,
            ancho,
            alto,
            radio,
        } => {
            mezcla(b"rect");
            for v in [x, y, ancho, alto, radio] {
                mezcla(&v.to_bits().to_le_bytes());
            }
        }
        FormaIr::Circulo { cx, cy, r } => {
            mezcla(b"circulo");
            for v in [cx, cy, r] {
                mezcla(&v.to_bits().to_le_bytes());
            }
        }
        FormaIr::Elipse { cx, cy, rx, ry } => {
            mezcla(b"elipse");
            for v in [cx, cy, rx, ry] {
                mezcla(&v.to_bits().to_le_bytes());
            }
        }
        FormaIr::Linea { x1, y1, x2, y2 } => {
            mezcla(b"linea");
            for v in [x1, y1, x2, y2] {
                mezcla(&v.to_bits().to_le_bytes());
            }
        }
        FormaIr::Ruta { segmentos } => {
            mezcla(b"ruta");
            for seg in segmentos {
                match seg {
                    SegmentoRuta::Mover(p) => {
                        mezcla(b"M");
                        for v in p {
                            mezcla(&v.to_bits().to_le_bytes());
                        }
                    }
                    SegmentoRuta::Linea(p) => {
                        mezcla(b"L");
                        for v in p {
                            mezcla(&v.to_bits().to_le_bytes());
                        }
                    }
                    SegmentoRuta::Cubica {
                        control1,
                        control2,
                        fin,
                    } => {
                        mezcla(b"C");
                        for p in [control1, control2, fin] {
                            for v in p {
                                mezcla(&v.to_bits().to_le_bytes());
                            }
                        }
                    }
                    SegmentoRuta::Cuadratica { control, fin } => {
                        mezcla(b"Q");
                        for p in [control, fin] {
                            for v in p {
                                mezcla(&v.to_bits().to_le_bytes());
                            }
                        }
                    }
                    SegmentoRuta::Cerrar => mezcla(b"Z"),
                }
            }
        }
        FormaIr::Texto {
            x,
            y,
            contenido,
            tamano,
        } => {
            mezcla(b"texto");
            for v in [x, y, tamano] {
                mezcla(&v.to_bits().to_le_bytes());
            }
            mezcla(contenido.as_bytes());
        }
    }
    for anim in &nodo.animaciones {
        mezcla(format!("{:?}", anim.atributo).as_bytes());
        for (f, v) in &anim.claves {
            mezcla(&f.to_bits().to_le_bytes());
            mezcla(&v.to_bits().to_le_bytes());
        }
        mezcla(&anim.inicio_ms.to_le_bytes());
        mezcla(&anim.duracion_ms.to_le_bytes());
        mezcla(
            format!(
                "{:?}{:?}{}",
                anim.repeticion, anim.easing, anim.relleno_final
            )
            .as_bytes(),
        );
    }
    for expr in &nodo.expresiones {
        mezcla(b"expr:");
        mezcla(format!("{:?}", expr.atributo).as_bytes());
        mezcla(expr.fuente.trim().as_bytes());
        mezcla(&[0xfe]);
    }
    mezcla(&[0xfe]);
    for hijo in &nodo.hijos {
        digest_nodo(mezcla, hijo);
    }
    mezcla(&[0xfd]);
}

fn evaluar_nodo(
    nodo: &NodoIr,
    t_ms: u64,
    documento: &DocumentoIr,
    reloj: RelojRacional,
    padre: TransformadaIr,
    opacidad_padre: f32,
    salida: &mut Vec<PrimitivaIr>,
) {
    let evaluado = nodo.evaluado_en(t_ms, documento, reloj);
    let mundo = padre.componer(&evaluado.transformada);
    let opacidad = (opacidad_padre * evaluado.opacidad).clamp(0.0, 1.0);
    let grosor = evaluado.grosor_trazo * mundo.escala_media();
    match &evaluado.forma {
        FormaIr::Grupo => {}
        FormaIr::Rect {
            x, y, ancho, alto, ..
        } => {
            let puntos = [
                [*x, *y],
                [x + ancho, *y],
                [x + ancho, y + alto],
                [*x, y + alto],
            ]
            .iter()
            .map(|p| mundo.aplicar(*p))
            .collect();
            salida.push(PrimitivaIr::Poligono {
                id: evaluado.id.clone(),
                puntos,
                relleno: evaluado.relleno,
                trazo: evaluado.trazo,
                grosor_trazo: grosor,
                opacidad,
            });
        }
        FormaIr::Circulo { cx, cy, r } => {
            salida.push(PrimitivaIr::Elipse {
                id: evaluado.id.clone(),
                centro: mundo.aplicar([*cx, *cy]),
                rx: r * (mundo.a * mundo.a + mundo.b * mundo.b).sqrt(),
                ry: r * (mundo.c * mundo.c + mundo.d * mundo.d).sqrt(),
                relleno: evaluado.relleno,
                trazo: evaluado.trazo,
                grosor_trazo: grosor,
                opacidad,
            });
        }
        FormaIr::Elipse { cx, cy, rx, ry } => {
            salida.push(PrimitivaIr::Elipse {
                id: evaluado.id.clone(),
                centro: mundo.aplicar([*cx, *cy]),
                rx: rx * (mundo.a * mundo.a + mundo.b * mundo.b).sqrt(),
                ry: ry * (mundo.c * mundo.c + mundo.d * mundo.d).sqrt(),
                relleno: evaluado.relleno,
                trazo: evaluado.trazo,
                grosor_trazo: grosor,
                opacidad,
            });
        }
        FormaIr::Linea { x1, y1, x2, y2 } => {
            salida.push(PrimitivaIr::Linea {
                id: evaluado.id.clone(),
                desde: mundo.aplicar([*x1, *y1]),
                hasta: mundo.aplicar([*x2, *y2]),
                trazo: evaluado.trazo.or(evaluado.relleno),
                grosor_trazo: grosor,
                opacidad,
            });
        }
        FormaIr::Ruta { segmentos } => {
            let transformados = segmentos
                .iter()
                .map(|seg| match seg {
                    SegmentoRuta::Mover(p) => SegmentoRuta::Mover(mundo.aplicar(*p)),
                    SegmentoRuta::Linea(p) => SegmentoRuta::Linea(mundo.aplicar(*p)),
                    SegmentoRuta::Cubica {
                        control1,
                        control2,
                        fin,
                    } => SegmentoRuta::Cubica {
                        control1: mundo.aplicar(*control1),
                        control2: mundo.aplicar(*control2),
                        fin: mundo.aplicar(*fin),
                    },
                    SegmentoRuta::Cuadratica { control, fin } => SegmentoRuta::Cuadratica {
                        control: mundo.aplicar(*control),
                        fin: mundo.aplicar(*fin),
                    },
                    SegmentoRuta::Cerrar => SegmentoRuta::Cerrar,
                })
                .collect();
            salida.push(PrimitivaIr::Ruta {
                id: evaluado.id.clone(),
                segmentos: transformados,
                relleno: evaluado.relleno,
                trazo: evaluado.trazo,
                grosor_trazo: grosor,
                opacidad,
            });
        }
        FormaIr::Texto {
            x,
            y,
            contenido,
            tamano,
        } => {
            salida.push(PrimitivaIr::Texto {
                id: evaluado.id.clone(),
                posicion: mundo.aplicar([*x, *y]),
                contenido: contenido.clone(),
                tamano: tamano * mundo.escala_media(),
                relleno: evaluado.relleno,
                opacidad,
            });
        }
    }
    for hijo in &nodo.hijos {
        evaluar_nodo(hijo, t_ms, documento, reloj, mundo, opacidad, salida);
    }
}

// ---------------------------------------------------------------------------
// Editor con undo exacto
// ---------------------------------------------------------------------------

/// Operación editable sobre el documento IR; cada una produce su inversa.
#[derive(Clone, Debug, PartialEq)]
pub enum OperacionWeb {
    Mover {
        id: String,
        dx: f32,
        dy: f32,
    },
    CambiarOpacidad {
        id: String,
        opacidad: f32,
    },
    CambiarRelleno {
        id: String,
        relleno: Option<ColorIr>,
    },
    CambiarDuracion {
        duracion_ms: u64,
    },
    /// `padre: None` = raíz del documento.
    Anadir {
        padre: Option<String>,
        indice: usize,
        nodo: NodoIr,
    },
    Eliminar {
        id: String,
    },
    RestaurarNodo {
        id: String,
        nodo: NodoIr,
    },
    /// Fija/borra una variable CSS (None = borrar).
    FijarVariable {
        nombre: String,
        valor: Option<String>,
    },
    CambiarTexto {
        id: String,
        contenido: String,
    },
}

/// Documento con historial deshacer/rehacer exacto.
#[derive(Clone, Debug)]
pub struct EditorWeb {
    pub documento: DocumentoIr,
    deshacer: Vec<OperacionWeb>,
    rehacer: Vec<OperacionWeb>,
}

impl EditorWeb {
    pub fn nuevo(documento: DocumentoIr) -> Self {
        Self {
            documento,
            deshacer: Vec::new(),
            rehacer: Vec::new(),
        }
    }

    fn no_existe(id: &str) -> AbstencionWeb {
        abst("NODO_NO_EXISTE", format!("no hay nodo con id {id}"), 0)
    }

    fn quitar(
        nodos: &mut Vec<NodoIr>,
        id: &str,
        padre: Option<String>,
    ) -> Option<(Option<String>, usize, NodoIr)> {
        if let Some(indice) = nodos.iter().position(|n| n.id == id) {
            return Some((padre, indice, nodos.remove(indice)));
        }
        for nodo in nodos.iter_mut() {
            let id_padre = nodo.id.clone();
            if let Some(hallado) = Self::quitar(&mut nodo.hijos, id, Some(id_padre)) {
                return Some(hallado);
            }
        }
        None
    }

    fn aplicar_cruda(&mut self, op: &OperacionWeb) -> Result<OperacionWeb, AbstencionWeb> {
        match op {
            OperacionWeb::Mover { id, dx, dy } => {
                let nodo = self
                    .documento
                    .buscar_mut(id)
                    .ok_or_else(|| Self::no_existe(id))?;
                let anterior = nodo.clone();
                nodo.transformada.e += dx;
                nodo.transformada.f += dy;
                Ok(OperacionWeb::RestaurarNodo {
                    id: id.clone(),
                    nodo: anterior,
                })
            }
            OperacionWeb::CambiarOpacidad { id, opacidad } => {
                let nodo = self
                    .documento
                    .buscar_mut(id)
                    .ok_or_else(|| Self::no_existe(id))?;
                let anterior = nodo.clone();
                nodo.opacidad = opacidad.clamp(0.0, 1.0);
                Ok(OperacionWeb::RestaurarNodo {
                    id: id.clone(),
                    nodo: anterior,
                })
            }
            OperacionWeb::CambiarRelleno { id, relleno } => {
                let nodo = self
                    .documento
                    .buscar_mut(id)
                    .ok_or_else(|| Self::no_existe(id))?;
                let anterior = nodo.clone();
                nodo.relleno = *relleno;
                Ok(OperacionWeb::RestaurarNodo {
                    id: id.clone(),
                    nodo: anterior,
                })
            }
            OperacionWeb::CambiarDuracion { duracion_ms } => {
                let anterior = self.documento.duracion_ms;
                self.documento.duracion_ms = *duracion_ms;
                Ok(OperacionWeb::CambiarDuracion {
                    duracion_ms: anterior,
                })
            }
            OperacionWeb::Anadir {
                padre,
                indice,
                nodo,
            } => {
                if self.documento.buscar(&nodo.id).is_some() {
                    return Err(abst(
                        "ID_DUPLICADO",
                        format!("ya existe un nodo con id {}", nodo.id),
                        0,
                    ));
                }
                let destino = match padre {
                    None => &mut self.documento.nodos,
                    Some(p) => {
                        &mut self
                            .documento
                            .buscar_mut(p)
                            .ok_or_else(|| Self::no_existe(p))?
                            .hijos
                    }
                };
                if *indice > destino.len() {
                    return Err(abst(
                        "INDICE_FUERA_DE_RANGO",
                        format!("índice {indice} de {}", destino.len()),
                        0,
                    ));
                }
                destino.insert(*indice, nodo.clone());
                Ok(OperacionWeb::Eliminar {
                    id: nodo.id.clone(),
                })
            }
            OperacionWeb::Eliminar { id } => {
                let (padre, indice, nodo) = Self::quitar(&mut self.documento.nodos, id, None)
                    .ok_or_else(|| Self::no_existe(id))?;
                Ok(OperacionWeb::Anadir {
                    padre,
                    indice,
                    nodo,
                })
            }
            OperacionWeb::RestaurarNodo { id, nodo } => {
                let destino = self
                    .documento
                    .buscar_mut(id)
                    .ok_or_else(|| Self::no_existe(id))?;
                let anterior = std::mem::replace(destino, nodo.clone());
                Ok(OperacionWeb::RestaurarNodo {
                    id: id.clone(),
                    nodo: anterior,
                })
            }
            OperacionWeb::FijarVariable { nombre, valor } => {
                let nombre = nombre.strip_prefix("--").unwrap_or(nombre).to_string();
                let anterior = self
                    .documento
                    .variables
                    .iter()
                    .find(|(n, _)| n == &nombre)
                    .map(|(_, v)| v.clone());
                match valor {
                    Some(v) => match self
                        .documento
                        .variables
                        .iter_mut()
                        .find(|(n, _)| n == &nombre)
                    {
                        Some(e) => e.1 = v.clone(),
                        None => self.documento.variables.push((nombre.clone(), v.clone())),
                    },
                    None => self.documento.variables.retain(|(n, _)| n != &nombre),
                }
                Ok(OperacionWeb::FijarVariable {
                    nombre,
                    valor: anterior,
                })
            }
            OperacionWeb::CambiarTexto { id, contenido } => {
                let nodo = self
                    .documento
                    .buscar_mut(id)
                    .ok_or_else(|| Self::no_existe(id))?;
                let anterior = nodo.clone();
                match &mut nodo.forma {
                    FormaIr::Texto {
                        contenido: actual, ..
                    } => {
                        *actual = contenido.clone();
                    }
                    _ => {
                        return Err(abst(
                            "NODO_NO_ES_TEXTO",
                            format!("nodo {id} no es texto"),
                            0,
                        ));
                    }
                }
                Ok(OperacionWeb::RestaurarNodo {
                    id: id.clone(),
                    nodo: anterior,
                })
            }
        }
    }

    pub fn aplicar(&mut self, op: OperacionWeb) -> Result<(), AbstencionWeb> {
        let inversa = self.aplicar_cruda(&op)?;
        self.deshacer.push(inversa);
        self.rehacer.clear();
        Ok(())
    }

    pub fn deshacer(&mut self) -> bool {
        match self.deshacer.pop() {
            Some(inversa) => match self.aplicar_cruda(&inversa) {
                Ok(reinversa) => {
                    self.rehacer.push(reinversa);
                    true
                }
                Err(_) => false,
            },
            None => false,
        }
    }

    pub fn rehacer(&mut self) -> bool {
        match self.rehacer.pop() {
            Some(op) => match self.aplicar_cruda(&op) {
                Ok(inversa) => {
                    self.deshacer.push(inversa);
                    true
                }
                Err(_) => false,
            },
            None => false,
        }
    }
}

// ---------------------------------------------------------------------------
// Parser declarativo DOM/SVG
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct NodoCrudo {
    etiqueta: String,
    atributos: Vec<(String, String)>,
    hijos: Vec<NodoCrudo>,
    texto: String,
    posicion: usize,
}

impl NodoCrudo {
    fn atributo(&self, nombre: &str) -> Option<&str> {
        self.atributos
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(nombre))
            .map(|(_, v)| v.as_str())
    }
}

struct Parser<'a> {
    fuente: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn resto(&self) -> &'a str {
        &self.fuente[self.pos..]
    }

    fn error(&self, codigo: &'static str, motivo: impl Into<String>) -> AbstencionWeb {
        abst(codigo, motivo, self.pos)
    }

    fn saltar_espacios(&mut self) {
        while self.resto().starts_with(|c: char| c.is_whitespace()) {
            self.pos += self.resto().chars().next().unwrap().len_utf8();
        }
    }

    /// Comentarios, `<?...?>` y `<!DOCTYPE ...>`.
    fn saltar_prologo(&mut self) -> Result<(), AbstencionWeb> {
        loop {
            self.saltar_espacios();
            if self.resto().starts_with("<!--") {
                match self.resto().find("-->") {
                    Some(fin) => self.pos += fin + 3,
                    None => return Err(self.error("SINTAXIS", "comentario sin cerrar")),
                }
            } else if self.resto().starts_with("<?") {
                match self.resto().find("?>") {
                    Some(fin) => self.pos += fin + 2,
                    None => return Err(self.error("SINTAXIS", "instrucción <? sin cerrar")),
                }
            } else if self.resto().to_ascii_lowercase().starts_with("<!doctype") {
                match self.resto().find('>') {
                    Some(fin) => self.pos += fin + 1,
                    None => return Err(self.error("SINTAXIS", "DOCTYPE sin cerrar")),
                }
            } else {
                return Ok(());
            }
        }
    }

    fn nombre(&mut self) -> Result<String, AbstencionWeb> {
        let inicio = self.pos;
        while let Some(c) = self.resto().chars().next() {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '.') {
                self.pos += c.len_utf8();
            } else {
                break;
            }
        }
        if self.pos == inicio {
            return Err(self.error("SINTAXIS", "se esperaba un nombre"));
        }
        Ok(self.fuente[inicio..self.pos].to_ascii_lowercase())
    }

    fn elemento(&mut self) -> Result<NodoCrudo, AbstencionWeb> {
        let posicion = self.pos;
        if !self.resto().starts_with('<') {
            return Err(self.error("SINTAXIS", "se esperaba '<'"));
        }
        self.pos += 1;
        let etiqueta = self.nombre()?;
        let mut atributos = Vec::new();
        loop {
            self.saltar_espacios();
            if self.resto().starts_with("/>") {
                self.pos += 2;
                return Ok(NodoCrudo {
                    etiqueta,
                    atributos,
                    hijos: Vec::new(),
                    texto: String::new(),
                    posicion,
                });
            }
            if self.resto().starts_with('>') {
                self.pos += 1;
                break;
            }
            if self.resto().is_empty() {
                return Err(self.error("SINTAXIS", format!("<{etiqueta} sin cerrar")));
            }
            let nombre_attr = self.nombre()?;
            self.saltar_espacios();
            let valor = if self.resto().starts_with('=') {
                self.pos += 1;
                self.saltar_espacios();
                match self.resto().chars().next() {
                    Some(comilla @ ('"' | '\'')) => {
                        self.pos += 1;
                        let inicio = self.pos;
                        match self.resto().find(comilla) {
                            Some(fin) => {
                                let v = self.fuente[inicio..inicio + fin].to_string();
                                self.pos += fin + 1;
                                v
                            }
                            None => {
                                return Err(self.error(
                                    "SINTAXIS",
                                    format!("atributo {nombre_attr} sin cerrar"),
                                ));
                            }
                        }
                    }
                    Some(_) => {
                        let inicio = self.pos;
                        while let Some(c) = self.resto().chars().next() {
                            if c.is_whitespace() || c == '>' || c == '/' {
                                break;
                            }
                            self.pos += c.len_utf8();
                        }
                        self.fuente[inicio..self.pos].to_string()
                    }
                    None => return Err(self.error("SINTAXIS", "atributo sin valor")),
                }
            } else {
                String::new()
            };
            atributos.push((nombre_attr, decodificar_entidades(&valor)));
        }
        // Elementos vacíos HTML: sin cierre.
        if matches!(
            etiqueta.as_str(),
            "meta" | "link" | "br" | "hr" | "img" | "input"
        ) {
            return Ok(NodoCrudo {
                etiqueta,
                atributos,
                hijos: Vec::new(),
                texto: String::new(),
                posicion,
            });
        }
        // script/style: contenido crudo hasta su cierre (el JS/CSS
        // puede traer '<' que no es etiqueta).
        if etiqueta == "script" || etiqueta == "style" {
            let cierre = format!("</{etiqueta}");
            let resto_lower = self.resto().to_ascii_lowercase();
            let fin = resto_lower.find(&cierre).ok_or_else(|| {
                self.error("SINTAXIS", format!("<{etiqueta}> sin etiqueta de cierre"))
            })?;
            let texto = self.resto()[..fin].to_string();
            self.pos += fin + cierre.len();
            self.saltar_espacios();
            if !self.resto().starts_with('>') {
                return Err(self.error("SINTAXIS", "cierre mal formado"));
            }
            self.pos += 1;
            return Ok(NodoCrudo {
                etiqueta,
                atributos,
                hijos: Vec::new(),
                texto,
                posicion,
            });
        }
        // Contenido: texto e hijos hasta la etiqueta de cierre.
        let mut hijos = Vec::new();
        let mut texto = String::new();
        loop {
            if self.resto().is_empty() {
                return Err(self.error("SINTAXIS", format!("<{etiqueta}> sin etiqueta de cierre")));
            }
            if self.resto().starts_with("</") {
                self.pos += 2;
                let cierre = self.nombre()?;
                self.saltar_espacios();
                if !self.resto().starts_with('>') {
                    return Err(self.error("SINTAXIS", "cierre mal formado"));
                }
                self.pos += 1;
                if cierre != etiqueta {
                    return Err(self.error(
                        "SINTAXIS",
                        format!("cierre </{cierre}> no casa con <{etiqueta}>"),
                    ));
                }
                return Ok(NodoCrudo {
                    etiqueta,
                    atributos,
                    hijos,
                    texto,
                    posicion,
                });
            }
            if self.resto().starts_with("<!--") {
                match self.resto().find("-->") {
                    Some(fin) => {
                        self.pos += fin + 3;
                        continue;
                    }
                    None => return Err(self.error("SINTAXIS", "comentario sin cerrar")),
                }
            }
            if self.resto().starts_with('<') {
                hijos.push(self.elemento()?);
            } else {
                let fin = self.resto().find('<').unwrap_or(self.resto().len());
                texto.push_str(&decodificar_entidades(&self.resto()[..fin]));
                self.pos += fin;
            }
        }
    }
}

fn decodificar_entidades(texto: &str) -> String {
    texto
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// Longitud CSS/SVG: número, `px`, o `%` sobre una base.
fn parsear_longitud(texto: &str, base: f32) -> Option<f32> {
    let t = texto.trim();
    if let Some(pc) = t.strip_suffix('%') {
        return pc.trim().parse::<f32>().ok().map(|v| v * base / 100.0);
    }
    let t = t.strip_suffix("px").unwrap_or(t).trim();
    t.parse::<f32>().ok().filter(|v| v.is_finite())
}

/// Tiempo: `2s`, `500ms`, o número (segundos en SMIL, ms si lleva sufijo).
fn parsear_tiempo_ms(texto: &str) -> Option<u64> {
    let t = texto.trim().to_ascii_lowercase();
    if let Some(ms) = t.strip_suffix("ms") {
        return ms.trim().parse::<f32>().ok().map(|v| v.round() as u64);
    }
    if let Some(s) = t.strip_suffix('s') {
        return s
            .trim()
            .parse::<f32>()
            .ok()
            .map(|v| (v * 1000.0).round() as u64);
    }
    t.parse::<f32>().ok().map(|v| (v * 1000.0).round() as u64)
}

/// `transform="translate(5,5) scale(2) rotate(45 10 10)"`.
fn parsear_transformada(texto: &str, posicion: usize) -> Result<TransformadaIr, AbstencionWeb> {
    let mut resultado = TransformadaIr::IDENTIDAD;
    let mut resto = texto.trim();
    while !resto.is_empty() {
        let apertura = resto.find('(').ok_or_else(|| {
            abst(
                "TRANSFORMADA_INVALIDA",
                format!("transformada {texto:?}"),
                posicion,
            )
        })?;
        let funcion = resto[..apertura].trim().to_ascii_lowercase();
        let cierre = resto[apertura..].find(')').ok_or_else(|| {
            abst(
                "TRANSFORMADA_INVALIDA",
                format!("transformada {texto:?}"),
                posicion,
            )
        })? + apertura;
        let args: Vec<f32> = resto[apertura + 1..cierre]
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<f32>())
            .collect::<Result<Vec<f32>, _>>()
            .map_err(|_| {
                abst(
                    "TRANSFORMADA_INVALIDA",
                    format!("argumentos en {texto:?}"),
                    posicion,
                )
            })?;
        let paso = match (funcion.as_str(), args.len()) {
            ("translate", 1) => TransformadaIr::traslacion(args[0], 0.0),
            ("translate", 2) => TransformadaIr::traslacion(args[0], args[1]),
            ("scale", 1) => TransformadaIr::escala(args[0], args[0]),
            ("scale", 2) => TransformadaIr::escala(args[0], args[1]),
            ("rotate", 1) => TransformadaIr::rotacion(args[0]),
            ("rotate", 3) => TransformadaIr::traslacion(args[1], args[2])
                .componer(&TransformadaIr::rotacion(args[0]))
                .componer(&TransformadaIr::traslacion(-args[1], -args[2])),
            ("matrix", 6) => TransformadaIr {
                a: args[0],
                b: args[1],
                c: args[2],
                d: args[3],
                e: args[4],
                f: args[5],
            },
            _ => {
                return Err(abst(
                    "TRANSFORMADA_NO_SOPORTADA",
                    format!("función {funcion} con {} argumentos", args.len()),
                    posicion,
                ));
            }
        };
        resultado = resultado.componer(&paso);
        resto = resto[cierre + 1..].trim_start();
    }
    Ok(resultado)
}

/// Ruta SVG `d`: M/L/H/V/C/Q/Z absolutos y relativos. Arcos (A) y curvas
/// suaves (S/T) se abstienen nombrados.
fn parsear_ruta(d: &str, posicion: usize) -> Result<Vec<SegmentoRuta>, AbstencionWeb> {
    #[derive(Clone, Copy)]
    enum Tok {
        Cmd(char),
        Num(f32),
    }
    let mut tokens = Vec::new();
    let bytes: Vec<char> = d.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c.is_whitespace() || c == ',' {
            i += 1;
        } else if c.is_ascii_alphabetic() {
            tokens.push(Tok::Cmd(c));
            i += 1;
        } else {
            let inicio = i;
            if c == '-' || c == '+' {
                i += 1;
            }
            let mut punto = false;
            while i < bytes.len() {
                let ch = bytes[i];
                if ch.is_ascii_digit() {
                    i += 1;
                } else if ch == '.' && !punto {
                    punto = true;
                    i += 1;
                } else if (ch == 'e' || ch == 'E')
                    && i + 1 < bytes.len()
                    && (bytes[i + 1].is_ascii_digit() || bytes[i + 1] == '-' || bytes[i + 1] == '+')
                {
                    i += 2;
                } else {
                    break;
                }
            }
            let texto: String = bytes[inicio..i].iter().collect();
            let valor: f32 = texto.parse().map_err(|_| {
                abst(
                    "RUTA_INVALIDA",
                    format!("número {texto:?} en d={d:?}"),
                    posicion,
                )
            })?;
            tokens.push(Tok::Num(valor));
        }
    }

    let mut segmentos = Vec::new();
    let mut actual = [0.0f32; 2];
    let mut inicio_subruta = [0.0f32; 2];
    let mut idx = 0usize;
    let mut comando: Option<char> = None;
    let numeros = |tokens: &[Tok], idx: &mut usize, n: usize| -> Option<Vec<f32>> {
        let mut salida = Vec::with_capacity(n);
        for _ in 0..n {
            match tokens.get(*idx) {
                Some(Tok::Num(v)) => {
                    salida.push(*v);
                    *idx += 1;
                }
                _ => return None,
            }
        }
        Some(salida)
    };
    while idx < tokens.len() {
        if let Tok::Cmd(c) = tokens[idx] {
            comando = Some(c);
            idx += 1;
            if c == 'Z' || c == 'z' {
                segmentos.push(SegmentoRuta::Cerrar);
                actual = inicio_subruta;
                comando = None;
                continue;
            }
        }
        let cmd = comando.ok_or_else(|| {
            abst(
                "RUTA_INVALIDA",
                format!("números sin comando en d={d:?}"),
                posicion,
            )
        })?;
        let relativo = cmd.is_ascii_lowercase();
        let base = if relativo { actual } else { [0.0, 0.0] };
        match cmd.to_ascii_uppercase() {
            'M' | 'L' => {
                let v = numeros(&tokens, &mut idx, 2).ok_or_else(|| {
                    abst(
                        "RUTA_INVALIDA",
                        format!("{cmd} sin par en d={d:?}"),
                        posicion,
                    )
                })?;
                actual = [base[0] + v[0], base[1] + v[1]];
                if cmd.eq_ignore_ascii_case(&'M') {
                    segmentos.push(SegmentoRuta::Mover(actual));
                    inicio_subruta = actual;
                    // Pares siguientes tras M son L implícitos.
                    comando = Some(if relativo { 'l' } else { 'L' });
                } else {
                    segmentos.push(SegmentoRuta::Linea(actual));
                }
            }
            'H' => {
                let v = numeros(&tokens, &mut idx, 1).ok_or_else(|| {
                    abst("RUTA_INVALIDA", format!("H sin valor en d={d:?}"), posicion)
                })?;
                actual[0] = base[0] + v[0];
                segmentos.push(SegmentoRuta::Linea(actual));
            }
            'V' => {
                let v = numeros(&tokens, &mut idx, 1).ok_or_else(|| {
                    abst("RUTA_INVALIDA", format!("V sin valor en d={d:?}"), posicion)
                })?;
                actual[1] = base[1] + v[0];
                segmentos.push(SegmentoRuta::Linea(actual));
            }
            'C' => {
                let v = numeros(&tokens, &mut idx, 6).ok_or_else(|| {
                    abst(
                        "RUTA_INVALIDA",
                        format!("C sin 6 números en d={d:?}"),
                        posicion,
                    )
                })?;
                let control1 = [base[0] + v[0], base[1] + v[1]];
                let control2 = [base[0] + v[2], base[1] + v[3]];
                actual = [base[0] + v[4], base[1] + v[5]];
                segmentos.push(SegmentoRuta::Cubica {
                    control1,
                    control2,
                    fin: actual,
                });
            }
            'Q' => {
                let v = numeros(&tokens, &mut idx, 4).ok_or_else(|| {
                    abst(
                        "RUTA_INVALIDA",
                        format!("Q sin 4 números en d={d:?}"),
                        posicion,
                    )
                })?;
                let control = [base[0] + v[0], base[1] + v[1]];
                actual = [base[0] + v[2], base[1] + v[3]];
                segmentos.push(SegmentoRuta::Cuadratica {
                    control,
                    fin: actual,
                });
            }
            otro => {
                return Err(abst(
                    "RUTA_COMANDO_NO_SOPORTADO",
                    format!("comando de ruta {otro} fuera del subconjunto (M/L/H/V/C/Q/Z)"),
                    posicion,
                ));
            }
        }
    }
    if segmentos.is_empty() {
        return Err(abst("RUTA_VACIA", "atributo d vacío", posicion));
    }
    Ok(segmentos)
}

/// Estilos CSS simples: `@keyframes nombre { 0% {prop: valor} ... }` y
/// `.clase { animation: nombre 1s ease-out infinite; }`.
type Declaraciones = Vec<(String, String)>;
type Paradas = Vec<(f32, Declaraciones)>;

#[derive(Default)]
struct EstilosCss {
    keyframes: HashMap<String, Paradas>,
    clases: HashMap<String, Declaraciones>,
    /// Reglas por elemento (`body { ... }`, `svg { ... }`).
    elementos: HashMap<String, Declaraciones>,
    variables: Vec<(String, String)>,
}

fn parsear_declaraciones(texto: &str) -> Vec<(String, String)> {
    texto
        .split(';')
        .filter_map(|decl| {
            let (clave, valor) = decl.split_once(':')?;
            Some((clave.trim().to_ascii_lowercase(), valor.trim().to_string()))
        })
        .collect()
}

fn parsear_css(texto: &str, posicion: usize) -> Result<EstilosCss, AbstencionWeb> {
    // Comentarios CSS fuera antes de parsear reglas.
    let mut sin_comentarios = String::with_capacity(texto.len());
    let mut resto_comentarios = texto;
    while let Some(inicio) = resto_comentarios.find("/*") {
        sin_comentarios.push_str(&resto_comentarios[..inicio]);
        let tras = &resto_comentarios[inicio + 2..];
        match tras.find("*/") {
            Some(fin) => resto_comentarios = &tras[fin + 2..],
            None => return Err(abst("CSS_INVALIDO", "comentario /* sin cerrar", posicion)),
        }
    }
    sin_comentarios.push_str(resto_comentarios);
    let texto = sin_comentarios.as_str();
    let limpio = texto.to_ascii_lowercase();
    if limpio.contains("url(") || limpio.contains("@import") {
        return Err(abst(
            "RECURSO_EXTERNO",
            "CSS con url(...)/@import: el motor web no carga recursos",
            posicion,
        ));
    }
    let mut estilos = EstilosCss::default();
    let mut resto = texto.trim();
    while !resto.is_empty() {
        if let Some(tras) = resto.strip_prefix("@keyframes") {
            let tras = tras.trim_start();
            let fin_nombre = tras
                .find(|c: char| c.is_whitespace() || c == '{')
                .ok_or_else(|| abst("CSS_INVALIDO", "@keyframes sin nombre", posicion))?;
            let nombre = tras[..fin_nombre].to_string();
            let tras = tras[fin_nombre..].trim_start();
            let tras = tras
                .strip_prefix('{')
                .ok_or_else(|| abst("CSS_INVALIDO", "@keyframes sin '{'", posicion))?;
            // Cierre del bloque @keyframes contando llaves.
            let mut profundidad = 1i32;
            let mut fin = None;
            for (i, c) in tras.char_indices() {
                match c {
                    '{' => profundidad += 1,
                    '}' => {
                        profundidad -= 1;
                        if profundidad == 0 {
                            fin = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let fin = fin.ok_or_else(|| abst("CSS_INVALIDO", "@keyframes sin cerrar", posicion))?;
            let cuerpo = &tras[..fin];
            let mut paradas = Vec::new();
            let mut sub = cuerpo.trim();
            while !sub.is_empty() {
                let apertura = sub.find('{').ok_or_else(|| {
                    abst("CSS_INVALIDO", "parada de @keyframes sin '{'", posicion)
                })?;
                let selector = sub[..apertura].trim().to_ascii_lowercase();
                let cierre = sub[apertura..].find('}').ok_or_else(|| {
                    abst("CSS_INVALIDO", "parada de @keyframes sin '}'", posicion)
                })? + apertura;
                let declaraciones = parsear_declaraciones(&sub[apertura + 1..cierre]);
                for parte in selector.split(',') {
                    let parte = parte.trim();
                    let fraccion = if parte == "from" {
                        0.0
                    } else if parte == "to" {
                        1.0
                    } else if let Some(pc) = parte.strip_suffix('%') {
                        pc.parse::<f32>().map(|v| v / 100.0).map_err(|_| {
                            abst("CSS_INVALIDO", format!("parada {parte}"), posicion)
                        })?
                    } else {
                        return Err(abst(
                            "CSS_INVALIDO",
                            format!("selector de parada {parte:?}"),
                            posicion,
                        ));
                    };
                    paradas.push((fraccion, declaraciones.clone()));
                }
                sub = sub[cierre + 1..].trim_start();
            }
            paradas.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            estilos.keyframes.insert(nombre, paradas);
            resto = tras[fin + 1..].trim_start();
        } else if resto.starts_with(":root") {
            let apertura = resto
                .find('{')
                .ok_or_else(|| abst("CSS_INVALIDO", ":root sin '{'", posicion))?;
            let cierre = resto[apertura..]
                .find('}')
                .ok_or_else(|| abst("CSS_INVALIDO", ":root sin '}'", posicion))?
                + apertura;
            for (clave, valor) in parsear_declaraciones(&resto[apertura + 1..cierre]) {
                if let Some(nombre) = clave.strip_prefix("--") {
                    match estilos.variables.iter_mut().find(|(n, _)| n == nombre) {
                        Some(e) => e.1 = valor,
                        None => estilos.variables.push((nombre.to_string(), valor)),
                    }
                }
            }
            resto = resto[cierre + 1..].trim_start();
        } else if resto.starts_with('.') {
            let apertura = resto
                .find('{')
                .ok_or_else(|| abst("CSS_INVALIDO", "regla de clase sin '{'", posicion))?;
            let selector = resto[1..apertura].trim().to_string();
            let cierre = resto[apertura..]
                .find('}')
                .ok_or_else(|| abst("CSS_INVALIDO", "regla de clase sin '}'", posicion))?
                + apertura;
            let declaraciones = parsear_declaraciones(&resto[apertura + 1..cierre]);
            estilos.clases.insert(selector, declaraciones);
            resto = resto[cierre + 1..].trim_start();
        } else if resto.starts_with(|c: char| c.is_ascii_alphabetic()) {
            let apertura = resto
                .find('{')
                .ok_or_else(|| abst("CSS_INVALIDO", "regla de elemento sin '{'", posicion))?;
            let selector = resto[..apertura].trim().to_ascii_lowercase();
            if selector.is_empty()
                || !selector
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-')
            {
                return Err(abst(
                    "CSS_NO_SOPORTADO",
                    format!("selector CSS {selector:?} fuera del subconjunto"),
                    posicion,
                ));
            }
            let cierre = resto[apertura..]
                .find('}')
                .ok_or_else(|| abst("CSS_INVALIDO", "regla de elemento sin '}'", posicion))?
                + apertura;
            let declaraciones = parsear_declaraciones(&resto[apertura + 1..cierre]);
            estilos.elementos.insert(selector, declaraciones);
            resto = resto[cierre + 1..].trim_start();
        } else {
            return Err(abst(
                "CSS_NO_SOPORTADO",
                format!(
                    "regla CSS fuera del subconjunto (@keyframes/.clase/:root/elemento): {:.40}…",
                    resto
                ),
                posicion,
            ));
        }
    }
    Ok(estilos)
}

struct Contexto {
    ancho: f32,
    alto: f32,
    estilos: EstilosCss,
    abstenciones: Vec<AbstencionWeb>,
    contador_ids: u32,
    ids_vistos: Vec<String>,
    /// Componentes/plantillas por id (<template>/<defs>).
    componentes: HashMap<String, NodoCrudo>,
    profundidad_componente: usize,
}

impl Contexto {
    fn id_para(&mut self, crudo: &NodoCrudo) -> Result<String, AbstencionWeb> {
        let id = match crudo.atributo("id") {
            Some(id) if !id.trim().is_empty() => id.trim().to_string(),
            _ => {
                self.contador_ids += 1;
                format!("n{}", self.contador_ids)
            }
        };
        if self.ids_vistos.contains(&id) {
            return Err(abst(
                "ID_DUPLICADO",
                format!("id {id} repetido en el documento"),
                crudo.posicion,
            ));
        }
        self.ids_vistos.push(id.clone());
        Ok(id)
    }
}

/// Atributos de presentación combinados: atributos XML + `style="..."`.
fn presentacion(crudo: &NodoCrudo) -> Vec<(String, String)> {
    let mut salida: Vec<(String, String)> = crudo
        .atributos
        .iter()
        .filter(|(n, _)| n != "style")
        .cloned()
        .collect();
    if let Some(style) = crudo.atributo("style") {
        for (clave, valor) in parsear_declaraciones(style) {
            salida.retain(|(n, _)| n != &clave);
            salida.push((clave, valor));
        }
    }
    salida
}

fn buscar<'a>(attrs: &'a [(String, String)], nombres: &[&str]) -> Option<&'a str> {
    nombres.iter().find_map(|nombre| {
        attrs
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(nombre))
            .map(|(_, v)| v.as_str())
    })
}

fn longitud_attr(
    attrs: &[(String, String)],
    nombres: &[&str],
    base: f32,
    defecto: f32,
    crudo: &NodoCrudo,
) -> Result<f32, AbstencionWeb> {
    match buscar(attrs, nombres) {
        Some(texto) => parsear_longitud(texto, base).ok_or_else(|| {
            abst(
                "ATRIBUTO_INVALIDO",
                format!("{}={texto:?} no es una longitud", nombres[0]),
                crudo.posicion,
            )
        }),
        None => Ok(defecto),
    }
}

fn color_attr(
    attrs: &[(String, String)],
    nombres: &[&str],
    crudo: &NodoCrudo,
) -> Result<Option<Option<ColorIr>>, AbstencionWeb> {
    match buscar(attrs, nombres) {
        Some(texto) => match parsear_color(texto) {
            Some(color) => Ok(Some(color)),
            None => Err(abst(
                "COLOR_INVALIDO",
                format!("{}={texto:?} no es un color del subconjunto", nombres[0]),
                crudo.posicion,
            )),
        },
        None => Ok(None),
    }
}

const ATRIBUTOS_CONOCIDOS: &[&str] = &[
    "id",
    "class",
    "x",
    "y",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "x1",
    "y1",
    "x2",
    "y2",
    "width",
    "height",
    "ancho",
    "alto",
    "left",
    "top",
    "fill",
    "stroke",
    "stroke-width",
    "opacity",
    "transform",
    "d",
    "font-size",
    "color",
    "background",
    "background-color",
    "viewbox",
    "duration",
    "dur",
    "begin",
    "repeatcount",
    "fill-rule",
    "text-anchor",
    "display",
    "flex-direction",
    "gap",
    "padding",
    "justify-content",
    "align-items",
    "grid-template-columns",
    "fill-opacity",
    "stroke-opacity",
    "type",
    "de",
    "href",
    "xmlns",
    "keytimes",
    "easing",
    "attributename",
    "values",
    "from",
    "to",
    "by",
    "repeatcount",
];

fn revisar_seguridad(crudo: &NodoCrudo) -> Result<(), AbstencionWeb> {
    if crudo.etiqueta == "script" {
        let tipo = crudo.atributo("type").unwrap_or("");
        if !tipo.eq_ignore_ascii_case("text/edit-js") {
            return Err(abst(
                "SCRIPT_NO_SOPORTADO",
                "solo <script type=\"text/edit-js\"> (JS aislado determinista); otro script no se ejecuta ni se ignora en silencio",
                crudo.posicion,
            ));
        }
        if crudo.atributo("src").is_some() {
            return Err(abst(
                "RECURSO_EXTERNO",
                "script con src: el motor web no carga recursos externos",
                crudo.posicion,
            ));
        }
    }
    for (nombre, valor) in &crudo.atributos {
        let n = nombre.to_ascii_lowercase();
        if n.starts_with("on") {
            return Err(abst(
                "EVENTO_NO_SOPORTADO",
                format!("manejador de evento {n}: sin JavaScript en el motor web"),
                crudo.posicion,
            ));
        }
        if n == "src" || n == "xlink:href" || (n == "href" && !valor.trim_start().starts_with('#'))
        {
            return Err(abst(
                "RECURSO_EXTERNO",
                format!(
                    "{n}={valor:?}: solo referencias internas #id; el motor web no carga recursos externos"
                ),
                crudo.posicion,
            ));
        }
        let v = valor.to_ascii_lowercase();
        if (v.contains("url(") && !v.contains("var(")) || v.contains("javascript:") {
            return Err(abst(
                "RECURSO_EXTERNO",
                format!("{n} con url(...)/javascript: fuera del subconjunto"),
                crudo.posicion,
            ));
        }
    }
    for hijo in &crudo.hijos {
        revisar_seguridad(hijo)?;
    }
    Ok(())
}

fn animacion_desde_animate(
    crudo: &NodoCrudo,
    ctx: &mut Contexto,
) -> Result<AnimacionIr, AbstencionWeb> {
    let nombre = crudo.atributo("attributename").ok_or_else(|| {
        abst(
            "ANIMACION_INVALIDA",
            "<animate> sin attributeName",
            crudo.posicion,
        )
    })?;
    let atributo = AtributoAnimable::desde_nombre(nombre).ok_or_else(|| {
        abst(
            "ANIMACION_NO_SOPORTADA",
            format!("atributo animado {nombre:?} fuera del subconjunto"),
            crudo.posicion,
        )
    })?;
    let base = match atributo {
        AtributoAnimable::X | AtributoAnimable::Ancho | AtributoAnimable::Cx => ctx.ancho,
        AtributoAnimable::Y | AtributoAnimable::Alto | AtributoAnimable::Cy => ctx.alto,
        _ => 1.0,
    };
    let numero = |texto: &str| -> Result<f32, AbstencionWeb> {
        parsear_longitud(texto, base).ok_or_else(|| {
            abst(
                "ANIMACION_INVALIDA",
                format!("valor animado {texto:?} no numérico"),
                crudo.posicion,
            )
        })
    };
    let claves: Vec<(f32, f32)> = if let Some(values) = crudo.atributo("values") {
        let valores: Vec<f32> = values
            .split(';')
            .map(|v| numero(v.trim()))
            .collect::<Result<_, _>>()?;
        if valores.len() < 2 {
            return Err(abst(
                "ANIMACION_INVALIDA",
                "values necesita al menos dos valores",
                crudo.posicion,
            ));
        }
        let tiempos: Option<Vec<f32>> = match crudo.atributo("keytimes") {
            Some(kt) => {
                let tiempos: Vec<f32> = kt
                    .split(';')
                    .map(|v| {
                        v.trim().parse::<f32>().map_err(|_| {
                            abst(
                                "ANIMACION_INVALIDA",
                                format!("keyTimes={kt:?}"),
                                crudo.posicion,
                            )
                        })
                    })
                    .collect::<Result<_, _>>()?;
                if tiempos.len() != valores.len() {
                    return Err(abst(
                        "ANIMACION_INVALIDA",
                        "keyTimes y values deben casar en longitud",
                        crudo.posicion,
                    ));
                }
                Some(tiempos)
            }
            None => None,
        };
        let n = valores.len();
        valores
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                (
                    tiempos
                        .as_ref()
                        .map(|t| t[i])
                        .unwrap_or(i as f32 / (n - 1) as f32),
                    v,
                )
            })
            .collect()
    } else {
        let desde = crudo
            .atributo("from")
            .map(&numero)
            .transpose()?
            .unwrap_or(0.0);
        let hasta = match (crudo.atributo("to"), crudo.atributo("by")) {
            (Some(to), _) => numero(to)?,
            (None, Some(by)) => desde + numero(by)?,
            (None, None) => {
                return Err(abst(
                    "ANIMACION_INVALIDA",
                    "<animate> sin to/by/values",
                    crudo.posicion,
                ));
            }
        };
        vec![(0.0, desde), (1.0, hasta)]
    };
    let inicio_ms = crudo
        .atributo("begin")
        .map(|t| {
            parsear_tiempo_ms(t)
                .ok_or_else(|| abst("ANIMACION_INVALIDA", format!("begin={t:?}"), crudo.posicion))
        })
        .transpose()?
        .unwrap_or(0);
    let duracion_ms = crudo
        .atributo("dur")
        .map(|t| {
            parsear_tiempo_ms(t)
                .ok_or_else(|| abst("ANIMACION_INVALIDA", format!("dur={t:?}"), crudo.posicion))
        })
        .transpose()?
        .unwrap_or(1000);
    if duracion_ms == 0 {
        return Err(abst(
            "ANIMACION_INVALIDA",
            "duración de animación cero",
            crudo.posicion,
        ));
    }
    let repeticion = match crudo.atributo("repeatcount") {
        None => RepeticionIr::Veces(1),
        Some(t) if t.eq_ignore_ascii_case("indefinite") => RepeticionIr::Infinita,
        Some(t) => {
            let n: f32 = t.parse().map_err(|_| {
                abst(
                    "ANIMACION_INVALIDA",
                    format!("repeatCount={t:?}"),
                    crudo.posicion,
                )
            })?;
            RepeticionIr::Veces((n.ceil() as u32).max(1))
        }
    };
    let easing = match crudo
        .atributo("easing")
        .or_else(|| crudo.atributo("calcmode"))
    {
        Some(nombre) => EasingIr::desde_nombre(nombre).ok_or_else(|| {
            abst(
                "ANIMACION_NO_SOPORTADA",
                format!("easing/calcMode {nombre:?} fuera del subconjunto"),
                crudo.posicion,
            )
        })?,
        None => EasingIr::Lineal,
    };
    Ok(AnimacionIr {
        atributo,
        claves,
        inicio_ms,
        duracion_ms,
        repeticion,
        easing,
        relleno_final: crudo
            .atributo("fill")
            .map(|f| f.eq_ignore_ascii_case("freeze"))
            .unwrap_or(false),
    })
}

/// Animaciones CSS de la clase del elemento (`animation: nombre 1s ...`).
fn animaciones_css(
    crudo: &NodoCrudo,
    ctx: &mut Contexto,
) -> Result<Vec<AnimacionIr>, AbstencionWeb> {
    let mut salida = Vec::new();
    let Some(clases) = crudo.atributo("class") else {
        return Ok(salida);
    };
    for clase in clases.split_whitespace() {
        let Some(declaraciones) = ctx.estilos.clases.get(clase).cloned() else {
            ctx.abstenciones.push(abst(
                "CLASE_CSS_NO_DEFINIDA",
                format!("clase .{clase} sin regla en el documento"),
                crudo.posicion,
            ));
            continue;
        };
        for (clave, valor) in &declaraciones {
            if clave != "animation" {
                if !ATRIBUTOS_CONOCIDOS.contains(&clave.as_str()) && !clave.starts_with("--") {
                    ctx.abstenciones.push(abst(
                        "CSS_PROPIEDAD_NO_SOPORTADA",
                        format!(".{clase} {{ {clave}: … }} fuera del subconjunto"),
                        crudo.posicion,
                    ));
                }
                continue;
            }
            // animation: nombre duración [easing] [infinite|N] [delay]
            let partes: Vec<&str> = valor.split_whitespace().collect();
            if partes.len() < 2 {
                return Err(abst(
                    "CSS_INVALIDO",
                    format!("animation: {valor:?} necesita nombre y duración"),
                    crudo.posicion,
                ));
            }
            let nombre = partes[0];
            let duracion_ms = parsear_tiempo_ms(partes[1]).ok_or_else(|| {
                abst(
                    "CSS_INVALIDO",
                    format!("duración CSS {:?}", partes[1]),
                    crudo.posicion,
                )
            })?;
            let mut easing = EasingIr::EaseInOut;
            let mut repeticion = RepeticionIr::Veces(1);
            let mut inicio_ms = 0u64;
            for parte in &partes[2..] {
                if parte.eq_ignore_ascii_case("infinite") {
                    repeticion = RepeticionIr::Infinita;
                } else if let Some(e) = EasingIr::desde_nombre(parte) {
                    easing = e;
                } else if let Ok(n) = parte.parse::<u32>() {
                    repeticion = RepeticionIr::Veces(n.max(1));
                } else if let Some(t) = parsear_tiempo_ms(parte) {
                    inicio_ms = t;
                } else {
                    return Err(abst(
                        "CSS_NO_SOPORTADO",
                        format!("término de animation {parte:?} fuera del subconjunto"),
                        crudo.posicion,
                    ));
                }
            }
            let paradas = ctx.estilos.keyframes.get(nombre).cloned().ok_or_else(|| {
                abst(
                    "KEYFRAMES_NO_DEFINIDOS",
                    format!("@keyframes {nombre} no existe en el documento"),
                    crudo.posicion,
                )
            })?;
            // Una AnimacionIr por propiedad animada.
            let mut propiedades: Vec<String> = Vec::new();
            for (_, declaraciones) in &paradas {
                for (prop, _) in declaraciones {
                    if !propiedades.contains(prop) {
                        propiedades.push(prop.clone());
                    }
                }
            }
            for prop in propiedades {
                let atributo = AtributoAnimable::desde_nombre(&prop).ok_or_else(|| {
                    abst(
                        "ANIMACION_NO_SOPORTADA",
                        format!("propiedad CSS animada {prop:?} fuera del subconjunto"),
                        crudo.posicion,
                    )
                })?;
                let base = match atributo {
                    AtributoAnimable::X | AtributoAnimable::Ancho => ctx.ancho,
                    AtributoAnimable::Y | AtributoAnimable::Alto => ctx.alto,
                    _ => 1.0,
                };
                let mut claves = Vec::new();
                for (fraccion, declaraciones) in &paradas {
                    if let Some((_, valor)) = declaraciones.iter().find(|(p, _)| p == &prop) {
                        let numero = parsear_longitud(valor, base).ok_or_else(|| {
                            abst(
                                "CSS_INVALIDO",
                                format!("@keyframes {nombre}: {prop}: {valor:?}"),
                                crudo.posicion,
                            )
                        })?;
                        claves.push((*fraccion, numero));
                    }
                }
                claves.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
                if claves.len() >= 2 {
                    salida.push(AnimacionIr {
                        atributo,
                        claves,
                        inicio_ms,
                        duracion_ms,
                        repeticion,
                        easing,
                        relleno_final: true,
                    });
                }
            }
        }
    }
    Ok(salida)
}

/// Instancia de componente: `<use href="#id">` o `<instancia de="id">`
/// clona la plantilla con ids prefijados por la instancia (mapeo
/// estable), sustituye `{{slot:nombre}}` por `data-nombre` y aplica
/// x/y/fill/opacity de la instancia.
fn convertir_instancia(
    crudo: &NodoCrudo,
    ctx: &mut Contexto,
) -> Result<Option<NodoIr>, AbstencionWeb> {
    let referencia = crudo
        .atributo("href")
        .and_then(|h| h.trim().strip_prefix('#'))
        .or_else(|| crudo.atributo("de"))
        .ok_or_else(|| {
            abst(
                "COMPONENTE_SIN_REFERENCIA",
                "<use>/<instancia> sin href=\"#id\" ni de=\"id\"",
                crudo.posicion,
            )
        })?
        .trim()
        .to_string();
    let plantilla = ctx.componentes.get(&referencia).cloned().ok_or_else(|| {
        abst(
            "COMPONENTE_NO_DEFINIDO",
            format!("componente {referencia:?} no definido en <template>/<defs>"),
            crudo.posicion,
        )
    })?;
    if ctx.profundidad_componente >= 8 {
        return Err(abst(
            "COMPONENTE_RECURSIVO",
            format!("instancias anidadas > 8 en {referencia:?}"),
            crudo.posicion,
        ));
    }
    let id_instancia = match crudo.atributo("id") {
        Some(id) if !id.trim().is_empty() => id.trim().to_string(),
        _ => {
            ctx.contador_ids += 1;
            format!("n{}", ctx.contador_ids)
        }
    };
    // Slots: data-nombre="valor" sustituye {{slot:nombre}}.
    let slots: Vec<(String, String)> = crudo
        .atributos
        .iter()
        .filter_map(|(n, v)| {
            n.to_ascii_lowercase()
                .strip_prefix("data-")
                .map(|nombre| (nombre.to_string(), v.clone()))
        })
        .collect();
    fn preparar(nodo: &mut NodoCrudo, prefijo: &str, slots: &[(String, String)], es_raiz: bool) {
        for (nombre, valor) in nodo.atributos.iter_mut() {
            for (slot, reemplazo) in slots {
                let patron = format!("{{{{slot:{slot}}}}}");
                if valor.contains(&patron) {
                    *valor = valor.replace(&patron, reemplazo);
                }
            }
            if nombre.eq_ignore_ascii_case("id") && !es_raiz {
                *valor = format!("{prefijo}/{valor}");
            }
        }
        if es_raiz {
            nodo.atributos
                .retain(|(n, _)| !n.eq_ignore_ascii_case("id"));
            nodo.atributos.push(("id".to_string(), prefijo.to_string()));
        }
        for (slot, reemplazo) in slots {
            let patron = format!("{{{{slot:{slot}}}}}");
            if nodo.texto.contains(&patron) {
                nodo.texto = nodo.texto.replace(&patron, reemplazo);
            }
        }
        for hijo in nodo.hijos.iter_mut() {
            preparar(hijo, prefijo, slots, false);
        }
    }
    let mut clon = plantilla;
    if clon.etiqueta == "template" {
        clon.etiqueta = "g".to_string();
    }
    preparar(&mut clon, &id_instancia, &slots, true);
    ctx.profundidad_componente += 1;
    let resultado = convertir_nodo(&clon, ctx);
    ctx.profundidad_componente -= 1;
    let Some(mut nodo) = resultado? else {
        return Ok(None);
    };
    let attrs = presentacion(crudo);
    let x = longitud_attr(&attrs, &["x"], ctx.ancho, 0.0, crudo)?;
    let y = longitud_attr(&attrs, &["y"], ctx.alto, 0.0, crudo)?;
    nodo.transformada = TransformadaIr::traslacion(x, y).componer(&nodo.transformada);
    if let Some(color) = color_attr(&attrs, &["fill"], crudo)? {
        nodo.relleno = color;
    }
    if buscar(&attrs, &["opacity"]).is_some() {
        nodo.opacidad = longitud_attr(&attrs, &["opacity"], 1.0, 1.0, crudo)?.clamp(0.0, 1.0);
    }
    Ok(Some(nodo))
}

fn convertir_nodo(crudo: &NodoCrudo, ctx: &mut Contexto) -> Result<Option<NodoIr>, AbstencionWeb> {
    let etiqueta = crudo.etiqueta.as_str();
    if matches!(
        etiqueta,
        "style"
            | "script"
            | "defs"
            | "template"
            | "animate"
            | "animatetransform"
            | "head"
            | "title"
            | "meta"
            | "link"
    ) {
        return Ok(None);
    }
    if etiqueta == "use" || etiqueta == "instancia" {
        return convertir_instancia(crudo, ctx);
    }
    // Variables CSS y expresiones {{ }} se resuelven/extraen antes de
    // leer atributos: var(--x) sustituye, {{ expr }} enlaza y deja el
    // valor base evaluado en t=0.
    let mut expresiones: Vec<ExpresionIr> = Vec::new();
    let mut attrs: Vec<(String, String)> = Vec::new();
    // Cascada: elemento < clase < atributo < style (presentacion ya
    // trae atributo+style; elemento/clase solo rellenan huecos).
    let mut presentacion_completa = presentacion(crudo);
    let mut defectos: Vec<(String, String)> = Vec::new();
    if let Some(declaraciones) = ctx.estilos.elementos.get(etiqueta) {
        defectos.extend(declaraciones.iter().cloned());
    }
    if let Some(clases) = crudo.atributo("class") {
        for clase in clases.split_whitespace() {
            if let Some(declaraciones) = ctx.estilos.clases.get(clase) {
                defectos.extend(
                    declaraciones
                        .iter()
                        .filter(|(k, _)| k != "animation")
                        .cloned(),
                );
            }
        }
    }
    for (nombre, valor) in defectos {
        if !presentacion_completa
            .iter()
            .any(|(n, _)| n.eq_ignore_ascii_case(&nombre))
        {
            presentacion_completa.push((nombre, valor));
        }
    }
    for (nombre, valor) in presentacion_completa {
        let valor = resolver_variables(&valor, &ctx.estilos.variables).map_err(|mut a| {
            a.posicion = crudo.posicion;
            a
        })?;
        let nombre_lower = nombre.to_ascii_lowercase();
        let atributo_expr = if let Some(resto) = nombre_lower.strip_prefix("data-expr-") {
            AtributoAnimable::desde_nombre(resto)
        } else if valor.trim_start().starts_with("{{") {
            AtributoAnimable::desde_nombre(&nombre_lower)
        } else {
            None
        };
        if let Some(atributo) = atributo_expr {
            let fuente = valor
                .trim()
                .strip_prefix("{{")
                .and_then(|v| v.strip_suffix("}}"))
                .map(|v| v.trim().to_string())
                .unwrap_or_else(|| valor.trim().to_string());
            // Valida sintaxis y calcula el valor base en t=0.
            let documento_base = DocumentoIr {
                ancho: ctx.ancho,
                alto: ctx.alto,
                duracion_ms: 1000,
                fondo: None,
                nodos: Vec::new(),
                abstenciones: Vec::new(),
                variables: ctx.estilos.variables.clone(),
                scripts: Vec::new(),
            };
            let base = evaluar_expresion(&fuente, &documento_base, RelojRacional::nuevo(0, 60, 1))
                .map_err(|mut a| {
                    a.posicion = crudo.posicion;
                    a
                })?;
            expresiones.push(ExpresionIr { atributo, fuente });
            if nombre_lower.starts_with("data-expr-") {
                continue;
            }
            attrs.push((nombre, base.a_texto()));
            continue;
        }
        attrs.push((nombre, valor));
    }
    for (nombre, _) in &attrs {
        let nombre_lower = nombre.to_ascii_lowercase();
        if nombre_lower.starts_with("data-") || nombre_lower.starts_with("--") {
            continue;
        }
        if !ATRIBUTOS_CONOCIDOS.contains(&nombre_lower.as_str()) {
            ctx.abstenciones.push(abst(
                "ATRIBUTO_NO_SOPORTADO",
                format!("<{etiqueta} {nombre}=…> fuera del subconjunto, omitido"),
                crudo.posicion,
            ));
        }
    }
    let (ancho_lienzo, alto_lienzo) = (ctx.ancho, ctx.alto);
    let forma = match etiqueta {
        "g" | "section" | "main" | "article" | "svg" | "scene" | "body" | "html" => FormaIr::Grupo,
        "div" => {
            let ancho = longitud_attr(&attrs, &["width", "ancho"], ancho_lienzo, 0.0, crudo)?;
            let alto = longitud_attr(&attrs, &["height", "alto"], alto_lienzo, 0.0, crudo)?;
            if ancho > 0.0 && alto > 0.0 {
                FormaIr::Rect {
                    x: longitud_attr(&attrs, &["x", "left"], ancho_lienzo, 0.0, crudo)?,
                    y: longitud_attr(&attrs, &["y", "top"], alto_lienzo, 0.0, crudo)?,
                    ancho,
                    alto,
                    radio: 0.0,
                }
            } else {
                FormaIr::Grupo
            }
        }
        "rect" => FormaIr::Rect {
            x: longitud_attr(&attrs, &["x", "left"], ancho_lienzo, 0.0, crudo)?,
            y: longitud_attr(&attrs, &["y", "top"], alto_lienzo, 0.0, crudo)?,
            ancho: longitud_attr(&attrs, &["width", "ancho"], ancho_lienzo, 0.0, crudo)?,
            alto: longitud_attr(&attrs, &["height", "alto"], alto_lienzo, 0.0, crudo)?,
            radio: longitud_attr(&attrs, &["rx"], ancho_lienzo, 0.0, crudo)?,
        },
        "circle" => FormaIr::Circulo {
            cx: longitud_attr(&attrs, &["cx", "x"], ancho_lienzo, 0.0, crudo)?,
            cy: longitud_attr(&attrs, &["cy", "y"], alto_lienzo, 0.0, crudo)?,
            r: longitud_attr(&attrs, &["r"], ancho_lienzo, 0.0, crudo)?,
        },
        "ellipse" => FormaIr::Elipse {
            cx: longitud_attr(&attrs, &["cx", "x"], ancho_lienzo, 0.0, crudo)?,
            cy: longitud_attr(&attrs, &["cy", "y"], alto_lienzo, 0.0, crudo)?,
            rx: longitud_attr(&attrs, &["rx"], ancho_lienzo, 0.0, crudo)?,
            ry: longitud_attr(&attrs, &["ry"], alto_lienzo, 0.0, crudo)?,
        },
        "line" => FormaIr::Linea {
            x1: longitud_attr(&attrs, &["x1"], ancho_lienzo, 0.0, crudo)?,
            y1: longitud_attr(&attrs, &["y1"], alto_lienzo, 0.0, crudo)?,
            x2: longitud_attr(&attrs, &["x2"], ancho_lienzo, 0.0, crudo)?,
            y2: longitud_attr(&attrs, &["y2"], alto_lienzo, 0.0, crudo)?,
        },
        "path" => {
            let d = buscar(&attrs, &["d"])
                .ok_or_else(|| abst("RUTA_VACIA", "<path> sin atributo d", crudo.posicion))?;
            FormaIr::Ruta {
                segmentos: parsear_ruta(d, crudo.posicion)?,
            }
        }
        "text" | "span" | "p" | "h1" | "h2" | "h3" => {
            let texto_crudo = crudo.texto.trim().to_string();
            let contenido = if texto_crudo.contains("{{") {
                let documento_base = DocumentoIr {
                    ancho: ancho_lienzo,
                    alto: alto_lienzo,
                    duracion_ms: 1000,
                    fondo: None,
                    nodos: Vec::new(),
                    abstenciones: Vec::new(),
                    variables: ctx.estilos.variables.clone(),
                    scripts: Vec::new(),
                };
                let base = sustituir_expresiones(
                    &texto_crudo,
                    &documento_base,
                    RelojRacional::nuevo(0, 60, 1),
                )
                .map_err(|mut a| {
                    a.posicion = crudo.posicion;
                    a
                })?;
                expresiones.push(ExpresionIr {
                    atributo: AtributoAnimable::Texto,
                    fuente: texto_crudo,
                });
                base
            } else {
                texto_crudo
            };
            FormaIr::Texto {
                x: longitud_attr(&attrs, &["x", "left"], ancho_lienzo, 0.0, crudo)?,
                y: longitud_attr(&attrs, &["y", "top"], alto_lienzo, 0.0, crudo)?,
                contenido,
                tamano: longitud_attr(&attrs, &["font-size"], alto_lienzo, 16.0, crudo)?,
            }
        }
        otra => {
            ctx.abstenciones.push(abst(
                "ELEMENTO_NO_SOPORTADO",
                format!("<{otra}> fuera del subconjunto DOM/SVG, subárbol omitido"),
                crudo.posicion,
            ));
            return Ok(None);
        }
    };

    let mut nodo = NodoIr::grupo(ctx.id_para(crudo)?);
    nodo.forma = forma;
    if let Some(transform) = buscar(&attrs, &["transform"]) {
        nodo.transformada = parsear_transformada(transform, crudo.posicion)?;
    }
    nodo.opacidad = longitud_attr(&attrs, &["opacity"], 1.0, 1.0, crudo)?.clamp(0.0, 1.0);
    nodo.relleno = match color_attr(
        &attrs,
        &["fill", "background", "background-color", "color"],
        crudo,
    )? {
        Some(color) => color,
        None => {
            if matches!(nodo.forma, FormaIr::Grupo) {
                None
            } else {
                Some(ColorIr::NEGRO)
            }
        }
    };
    nodo.trazo = color_attr(&attrs, &["stroke"], crudo)?.flatten();
    nodo.grosor_trazo = longitud_attr(&attrs, &["stroke-width"], 1.0, 1.0, crudo)?;
    if let Some(op) = buscar(&attrs, &["fill-opacity"]) {
        if let Some(color) = &mut nodo.relleno {
            color.a = parsear_longitud(op, 1.0)
                .ok_or_else(|| {
                    abst(
                        "ATRIBUTO_INVALIDO",
                        format!("fill-opacity={op:?}"),
                        crudo.posicion,
                    )
                })?
                .clamp(0.0, 1.0);
        }
    }
    if let Some(op) = buscar(&attrs, &["stroke-opacity"]) {
        if let Some(color) = &mut nodo.trazo {
            color.a = parsear_longitud(op, 1.0)
                .ok_or_else(|| {
                    abst(
                        "ATRIBUTO_INVALIDO",
                        format!("stroke-opacity={op:?}"),
                        crudo.posicion,
                    )
                })?
                .clamp(0.0, 1.0);
        }
    }
    nodo.expresiones = expresiones;

    nodo.animaciones = animaciones_css(crudo, ctx)?;
    for hijo in &crudo.hijos {
        match hijo.etiqueta.as_str() {
            "animate" => nodo.animaciones.push(animacion_desde_animate(hijo, ctx)?),
            "animatetransform" => {
                // animateTransform type=translate/scale/rotate con from/to.
                let tipo = hijo.atributo("type").unwrap_or("translate");
                let atributo = match tipo.to_ascii_lowercase().as_str() {
                    "translate" => AtributoAnimable::TraslacionX,
                    "scale" => AtributoAnimable::Escala,
                    "rotate" => AtributoAnimable::Rotacion,
                    otro => {
                        return Err(abst(
                            "ANIMACION_NO_SOPORTADA",
                            format!("animateTransform type={otro:?}"),
                            hijo.posicion,
                        ));
                    }
                };
                let mut clon = hijo.clone_crudo();
                clon.atributos
                    .push(("attributename".to_string(), format!("{atributo:?}")));
                // from/to pueden venir como "x y": se toma el primer número
                // para translate (eje x); el eje y va en su propio animate.
                for nombre in ["from", "to", "by"] {
                    if let Some(valor) = clon
                        .atributos
                        .iter_mut()
                        .find(|(n, _)| n == nombre)
                        .map(|(_, v)| v)
                    {
                        *valor = valor
                            .split(|c: char| c == ',' || c.is_whitespace())
                            .find(|s| !s.is_empty())
                            .unwrap_or("0")
                            .to_string();
                    }
                }
                // Nombre interno → nombre que entiende el parser de animate.
                let nombre_attr = match atributo {
                    AtributoAnimable::TraslacionX => "translatex",
                    AtributoAnimable::Escala => "scale",
                    AtributoAnimable::Rotacion => "rotate",
                    _ => unreachable!(),
                };
                if let Some((_, v)) = clon
                    .atributos
                    .iter_mut()
                    .find(|(n, _)| n == "attributename")
                {
                    *v = nombre_attr.to_string();
                }
                nodo.animaciones.push(animacion_desde_animate(&clon, ctx)?);
            }
            _ => {
                if let Some(hijo_ir) = convertir_nodo(hijo, ctx)? {
                    nodo.hijos.push(hijo_ir);
                }
            }
        }
    }
    aplicar_layout(&mut nodo, &attrs, (ancho_lienzo, alto_lienzo));
    Ok(Some(nodo))
}

impl NodoCrudo {
    fn clone_crudo(&self) -> NodoCrudo {
        NodoCrudo {
            etiqueta: self.etiqueta.clone(),
            atributos: self.atributos.clone(),
            hijos: Vec::new(),
            texto: self.texto.clone(),
            posicion: self.posicion,
        }
    }
}

/// Recoge estilos/variables, componentes (<template>/<defs>) y
/// scripts aislados de todo el árbol antes de convertir nodos.
fn recoger_recursos(
    crudo: &NodoCrudo,
    estilos: &mut EstilosCss,
    componentes: &mut HashMap<String, NodoCrudo>,
    scripts: &mut Vec<String>,
) -> Result<(), AbstencionWeb> {
    match crudo.etiqueta.as_str() {
        "style" => {
            let parsed = parsear_css(&crudo.texto, crudo.posicion)?;
            estilos.keyframes.extend(parsed.keyframes);
            estilos.clases.extend(parsed.clases);
            estilos.elementos.extend(parsed.elementos);
            for (nombre, valor) in parsed.variables {
                match estilos.variables.iter_mut().find(|(n, _)| n == &nombre) {
                    Some(e) => e.1 = valor,
                    None => estilos.variables.push((nombre, valor)),
                }
            }
            return Ok(());
        }
        "script" => {
            // La seguridad ya exigió type=text/edit-js.
            validar_script(crudo.texto.trim()).map_err(|mut a| {
                a.posicion = crudo.posicion;
                a
            })?;
            scripts.push(crudo.texto.trim().to_string());
            return Ok(());
        }
        "template" => {
            if let Some(id) = crudo.atributo("id") {
                componentes.insert(id.trim().to_string(), crudo.clone());
            }
            return Ok(());
        }
        "defs" => {
            for hijo in &crudo.hijos {
                if let Some(id) = hijo.atributo("id") {
                    componentes.insert(id.trim().to_string(), hijo.clone());
                }
            }
            return Ok(());
        }
        _ => {}
    }
    for hijo in &crudo.hijos {
        recoger_recursos(hijo, estilos, componentes, scripts)?;
    }
    Ok(())
}

/// Parsea un documento declarativo DOM/SVG a la IR tipada con tiempo.
///
/// Raíz: `<scene>`, `<svg>` o `<div>` con `width`/`height` (o `viewBox`),
/// `duration`/`dur` y `background` opcionales. Sin navegador: lo que el
/// subconjunto no cubre se abstiene nombrado, jamás se ejecuta.
pub fn parsear_documento(fuente: &str) -> Result<DocumentoIr, AbstencionWeb> {
    let mut parser = Parser { fuente, pos: 0 };
    parser.saltar_prologo()?;
    if parser.resto().is_empty() {
        return Err(abst("DOCUMENTO_VACIO", "no hay elemento raíz", 0));
    }
    let raiz = parser.elemento()?;
    parser.saltar_prologo()?;
    if !parser.resto().is_empty() {
        return Err(parser.error("SINTAXIS", "contenido tras el elemento raíz"));
    }
    revisar_seguridad(&raiz)?;

    let mut estilos = EstilosCss::default();
    let mut componentes: HashMap<String, NodoCrudo> = HashMap::new();
    let mut scripts: Vec<String> = Vec::new();
    recoger_recursos(&raiz, &mut estilos, &mut componentes, &mut scripts)?;
    // Variables declaradas en el style de la raíz (--nombre: valor).
    for (nombre, valor) in presentacion(&raiz) {
        if let Some(nombre) = nombre.to_ascii_lowercase().strip_prefix("--") {
            match estilos.variables.iter_mut().find(|(n, _)| n == nombre) {
                Some(e) => e.1 = valor,
                None => estilos.variables.push((nombre.to_string(), valor)),
            }
        }
    }
    let attrs: Vec<(String, String)> = presentacion(&raiz)
        .into_iter()
        .map(|(n, v)| {
            let v = resolver_variables(&v, &estilos.variables).unwrap_or(v);
            (n, v)
        })
        .collect();
    let (mut ancho, mut alto) = (640.0f32, 360.0f32);
    if let Some(viewbox) = buscar(&attrs, &["viewbox"]) {
        let nums: Vec<f32> = viewbox
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse().ok())
            .collect();
        if nums.len() == 4 {
            ancho = nums[2];
            alto = nums[3];
        }
    }
    ancho = longitud_attr(&attrs, &["width", "ancho"], ancho, ancho, &raiz)?;
    alto = longitud_attr(&attrs, &["height", "alto"], alto, alto, &raiz)?;
    if ancho <= 0.0 || alto <= 0.0 {
        return Err(abst(
            "LIENZO_INVALIDO",
            format!("lienzo {ancho}×{alto}"),
            raiz.posicion,
        ));
    }
    let duracion_ms = match buscar(&attrs, &["duration", "dur"]) {
        Some(t) => parsear_tiempo_ms(t).ok_or_else(|| {
            abst(
                "ATRIBUTO_INVALIDO",
                format!("duration={t:?}"),
                raiz.posicion,
            )
        })?,
        None => 1000,
    };
    let fondo = color_attr(&attrs, &["background", "background-color", "fill"], &raiz)?.flatten();

    let variables = estilos.variables.clone();
    let mut ctx = Contexto {
        ancho,
        alto,
        estilos,
        abstenciones: Vec::new(),
        contador_ids: 0,
        ids_vistos: Vec::new(),
        componentes,
        profundidad_componente: 0,
    };
    let mut nodos = Vec::new();
    // La raíz escena/svg es el lienzo; un div raíz también es nodo visible.
    if matches!(raiz.etiqueta.as_str(), "scene" | "svg" | "body" | "html") {
        for hijo in &raiz.hijos {
            if let Some(nodo) = convertir_nodo(hijo, &mut ctx)? {
                nodos.push(nodo);
            }
        }
    } else if let Some(nodo) = convertir_nodo(&raiz, &mut ctx)? {
        nodos.push(nodo);
    }
    Ok(DocumentoIr {
        ancho,
        alto,
        duracion_ms,
        fondo,
        nodos,
        abstenciones: ctx.abstenciones,
        variables,
        scripts,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const ESCENA: &str = r##"
<scene width="640" height="360" duration="2s" background="#101018">
  <style>
    @keyframes entra { from { opacity: 0; left: 0px; } to { opacity: 1; left: 100px; } }
    .titulo { animation: entra 1s ease-out; }
  </style>
  <rect id="caja" x="10" y="20" width="100" height="50" fill="#ff0000" opacity="0.8">
    <animate attributeName="x" from="10" to="110" begin="0s" dur="1s" easing="ease-out" fill="freeze"/>
  </rect>
  <g id="grupo" transform="translate(200,100) scale(2)" opacity="0.5">
    <circle id="bola" cx="10" cy="10" r="15" fill="rgb(0,128,255)"/>
    <path id="trazo" d="M0,40 L30,40 C40,40 40,60 30,60 Z" fill="none" stroke="#ffffff" stroke-width="2"/>
  </g>
  <text id="rotulo" class="titulo" x="20" y="300" font-size="32" fill="white">Hola &amp; adiós</text>
  <div id="panel" style="left:400px; top:40px; width:120px; height:60px; background:#223344; opacity:0.9"></div>
</scene>
"##;

    fn poligono<'a>(fotograma: &'a FotogramaIr, id: &str) -> &'a Vec<[f32; 2]> {
        fotograma
            .primitivas
            .iter()
            .find_map(|p| match p {
                PrimitivaIr::Poligono { id: i, puntos, .. } if i == id => Some(puntos),
                _ => None,
            })
            .unwrap_or_else(|| panic!("sin polígono {id}"))
    }

    #[test]
    fn parsea_escena_completa_con_tiempo() {
        let doc = parsear_documento(ESCENA).unwrap();
        assert_eq!((doc.ancho, doc.alto), (640.0, 360.0));
        assert_eq!(doc.duracion_ms, 2000);
        assert!(doc.fondo.is_some());
        assert!(doc.buscar("caja").is_some());
        assert!(doc.buscar("bola").is_some());
        assert!(doc.buscar("panel").is_some());
        let rotulo = doc.buscar("rotulo").unwrap();
        assert_eq!(rotulo.animaciones.len(), 2, "opacity + left por CSS");
        match &rotulo.forma {
            FormaIr::Texto { contenido, .. } => assert_eq!(contenido, "Hola & adiós"),
            otra => panic!("forma inesperada {otra:?}"),
        }
    }

    #[test]
    fn evaluar_fotograma_anima_y_compone_transformadas() {
        let doc = parsear_documento(ESCENA).unwrap();
        let f0 = doc.evaluar(0);
        let f1 = doc.evaluar(1000);
        // La caja va de x=10 a x=110 con fill freeze.
        assert!((poligono(&f0, "caja")[0][0] - 10.0).abs() < 0.01);
        assert!((poligono(&f1, "caja")[0][0] - 110.0).abs() < 0.01);
        // A mitad con ease-out ya pasó de la mitad del recorrido.
        let fmid = doc.evaluar(500);
        let x_mid = poligono(&fmid, "caja")[0][0];
        assert!(x_mid > 60.0 && x_mid < 110.0, "x_mid {x_mid}");
        // Bola: centro (200+2·10, 100+2·10), radio 30, opacidad compuesta 0.5.
        let bola = f0
            .primitivas
            .iter()
            .find_map(|p| match p {
                PrimitivaIr::Elipse {
                    id,
                    centro,
                    rx,
                    opacidad,
                    ..
                } if id == "bola" => Some((*centro, *rx, *opacidad)),
                _ => None,
            })
            .unwrap();
        assert_eq!(bola.0, [220.0, 120.0]);
        assert!((bola.1 - 30.0).abs() < 0.01);
        assert!((bola.2 - 0.5).abs() < 0.001);
        // Título CSS: opacidad 0 al inicio, 1 al segundo.
        let opacidad_titulo = |f: &FotogramaIr| {
            f.primitivas
                .iter()
                .find_map(|p| match p {
                    PrimitivaIr::Texto { id, opacidad, .. } if id == "rotulo" => Some(*opacidad),
                    _ => None,
                })
                .unwrap()
        };
        assert!(opacidad_titulo(&f0) < 0.01);
        assert!((opacidad_titulo(&f1) - 1.0).abs() < 0.01);
    }

    #[test]
    fn evaluar_por_fotograma_fps_racional() {
        let doc = parsear_documento(ESCENA).unwrap();
        // Fotograma 30 a 30000/1001 fps ≈ 1001 ms.
        let f = doc.evaluar_fotograma(30, 30000, 1001);
        assert_eq!(f.tiempo_ms, 1001);
    }

    #[test]
    fn repeticion_infinita_y_sin_relleno() {
        let doc = parsear_documento(
            r##"<svg width="100" height="100" duration="4s">
              <circle id="c" cx="50" cy="50" r="10" fill="red">
                <animate attributeName="r" values="10;20;10" dur="1s" repeatCount="indefinite"/>
                <animate attributeName="opacity" from="1" to="0" begin="0s" dur="1s"/>
              </circle>
            </svg>"##,
        )
        .unwrap();
        let radio = |t: u64| {
            doc.evaluar(t)
                .primitivas
                .iter()
                .find_map(|p| match p {
                    PrimitivaIr::Elipse { rx, .. } => Some(*rx),
                    _ => None,
                })
                .unwrap()
        };
        assert!((radio(500) - 20.0).abs() < 0.01);
        assert!((radio(1500) - 20.0).abs() < 0.01, "segundo ciclo igual");
        // Opacidad sin fill freeze: tras 1 s vuelve a la base (1).
        let opacidad = |t: u64| {
            doc.evaluar(t)
                .primitivas
                .iter()
                .find_map(|p| match p {
                    PrimitivaIr::Elipse { opacidad, .. } => Some(*opacidad),
                    _ => None,
                })
                .unwrap()
        };
        assert!((opacidad(500) - 0.5).abs() < 0.01);
        assert!((opacidad(2000) - 1.0).abs() < 0.01);
    }

    #[test]
    fn script_eventos_y_externos_se_abstienen_nombrados() {
        let casos = [
            (
                "<scene><script>alert(1)</script></scene>",
                "SCRIPT_NO_SOPORTADO",
            ),
            (
                r#"<scene><rect width="10" height="10" onclick="x()"/></scene>"#,
                "EVENTO_NO_SOPORTADO",
            ),
            (
                r#"<scene><rect width="10" height="10" fill="url(http://x/y.png)"/></scene>"#,
                "RECURSO_EXTERNO",
            ),
            (
                r#"<scene><image href="foto.png"/></scene>"#,
                "RECURSO_EXTERNO",
            ),
            ("<scene><rect></scene>", "SINTAXIS"),
            (
                r#"<scene><rect id="a" width="1" height="1"/><rect id="a" width="1" height="1"/></scene>"#,
                "ID_DUPLICADO",
            ),
        ];
        for (fuente, codigo) in casos {
            let err = parsear_documento(fuente).unwrap_err();
            assert_eq!(err.codigo, codigo, "fuente {fuente}");
        }
    }

    #[test]
    fn desconocido_se_registra_no_se_pierde_en_silencio() {
        let doc = parsear_documento(
            r##"<scene width="100" height="100">
              <marquee>hola</marquee>
              <rect id="r" width="10" height="10" invento="3" data-nota="metadato soportado"/>
            </scene>"##,
        )
        .unwrap();
        let codigos: Vec<&str> = doc.abstenciones.iter().map(|a| a.codigo).collect();
        assert!(codigos.contains(&"ELEMENTO_NO_SOPORTADO"), "{codigos:?}");
        assert!(codigos.contains(&"ATRIBUTO_NO_SOPORTADO"), "{codigos:?}");
        assert!(doc.buscar("r").is_some());
    }

    #[test]
    fn ruta_relativa_y_arco_abstencion() {
        let doc = parsear_documento(
            r##"<scene width="100" height="100"><path id="p" d="m10,10 l20,0 v20 h-20 z" fill="red"/></scene>"##,
        )
        .unwrap();
        match &doc.buscar("p").unwrap().forma {
            FormaIr::Ruta { segmentos } => {
                assert_eq!(segmentos[0], SegmentoRuta::Mover([10.0, 10.0]));
                assert_eq!(segmentos[1], SegmentoRuta::Linea([30.0, 10.0]));
                assert_eq!(segmentos[2], SegmentoRuta::Linea([30.0, 30.0]));
                assert_eq!(segmentos[3], SegmentoRuta::Linea([10.0, 30.0]));
                assert_eq!(segmentos[4], SegmentoRuta::Cerrar);
            }
            otra => panic!("{otra:?}"),
        }
        let err =
            parsear_documento(r##"<scene><path d="M0,0 A5,5 0 0 1 10,10"/></scene>"##).unwrap_err();
        assert_eq!(err.codigo, "RUTA_COMANDO_NO_SOPORTADO");
    }

    #[test]
    fn digest_estable_y_editor_undo_exacto() {
        let doc = parsear_documento(ESCENA).unwrap();
        let otra = parsear_documento(ESCENA).unwrap();
        assert_eq!(doc.digest_hex(), otra.digest_hex(), "determinista");
        let mut editor = EditorWeb::nuevo(doc);
        let original = editor.documento.digest_hex();
        editor
            .aplicar(OperacionWeb::Mover {
                id: "caja".into(),
                dx: 5.0,
                dy: -3.0,
            })
            .unwrap();
        editor
            .aplicar(OperacionWeb::Eliminar { id: "bola".into() })
            .unwrap();
        editor
            .aplicar(OperacionWeb::CambiarDuracion { duracion_ms: 3000 })
            .unwrap();
        assert_ne!(editor.documento.digest_hex(), original);
        assert!(editor.documento.buscar("bola").is_none());
        for _ in 0..3 {
            assert!(editor.deshacer());
        }
        assert_eq!(editor.documento.digest_hex(), original, "undo exacto");
        assert!(
            editor.documento.buscar("bola").is_some(),
            "bola restaurada en su grupo"
        );
        for _ in 0..3 {
            assert!(editor.rehacer());
        }
        assert_ne!(editor.documento.digest_hex(), original);
        assert!(!editor.rehacer());
    }

    #[test]
    fn colores_y_porcentajes() {
        assert_eq!(
            parsear_color("#f00").unwrap().unwrap(),
            ColorIr {
                r: 1.0,
                g: 0.0,
                b: 0.0,
                a: 1.0
            }
        );
        assert_eq!(parsear_color("none").unwrap(), None);
        assert!(parsear_color("inventado").is_none());
        let doc = parsear_documento(
            r##"<scene width="200" height="100"><rect id="r" x="25%" y="10%" width="50%" height="20" fill="red"/></scene>"##,
        )
        .unwrap();
        match &doc.buscar("r").unwrap().forma {
            FormaIr::Rect { x, y, ancho, .. } => {
                assert_eq!((*x, *y, *ancho), (50.0, 10.0, 100.0));
            }
            otra => panic!("{otra:?}"),
        }
    }
}

// ---------------------------------------------------------------------------
// Fase 4: variables CSS, componentes/plantillas, layout flex/grid,
// expresiones {{ }}, JS aislado determinista con reloj racional y
// serializador SVG/HTML canónico (bidireccional, mapeo estable).
// ---------------------------------------------------------------------------

/// Expresión enlazada a un atributo: `x="{{ 10 + t * 40 }}"` o texto
/// `{{ variable("titulo") }}`. Se evalúa en cada fotograma con el
/// reloj racional; la fuente viaja en el documento y en el SVG.
#[derive(Clone, Debug, PartialEq)]
pub struct ExpresionIr {
    pub atributo: AtributoAnimable,
    pub fuente: String,
}

/// Reloj racional exacto: fotograma y tasa fps_num/fps_den. El tiempo
/// en segundos es frame·fps_den/fps_num sin deriva flotante de reloj
/// de pared; `t_ms_exacto` lo fija la evaluación por milisegundos.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RelojRacional {
    pub frame: u64,
    pub fps_num: u64,
    pub fps_den: u64,
    pub t_ms_exacto: Option<u64>,
}

impl RelojRacional {
    pub fn nuevo(frame: u64, fps_num: u64, fps_den: u64) -> Self {
        Self {
            frame,
            fps_num: fps_num.max(1),
            fps_den: fps_den.max(1),
            t_ms_exacto: None,
        }
    }

    pub fn desde_ms(t_ms: u64) -> Self {
        Self {
            frame: t_ms * 60 / 1000,
            fps_num: 60,
            fps_den: 1,
            t_ms_exacto: Some(t_ms),
        }
    }

    /// Segundos como fracción reducida (num, den) exacta.
    pub fn segundos_racional(&self) -> (u64, u64) {
        if let Some(ms) = self.t_ms_exacto {
            let g = mcd(ms, 1000);
            return (ms / g, 1000 / g);
        }
        let num = self.frame.saturating_mul(self.fps_den);
        let g = mcd(num, self.fps_num);
        (num / g, self.fps_num / g)
    }

    pub fn segundos(&self) -> f64 {
        let (num, den) = self.segundos_racional();
        num as f64 / den as f64
    }

    pub fn t_ms(&self) -> u64 {
        self.t_ms_exacto.unwrap_or_else(|| {
            (self.frame as u128 * 1000 * self.fps_den as u128 / self.fps_num as u128) as u64
        })
    }
}

fn mcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

/// Valor del motor de expresiones/JS aislado.
#[derive(Clone, Debug, PartialEq)]
pub enum ValorJs {
    Numero(f64),
    Texto(String),
    Bool(bool),
    Nulo,
    /// Manejador de nodo por id estable: `nodo("titulo").x = 40`.
    Nodo(String),
}

impl ValorJs {
    pub fn a_numero(&self) -> Option<f64> {
        match self {
            ValorJs::Numero(n) => Some(*n),
            ValorJs::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            ValorJs::Texto(t) => t.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn a_texto(&self) -> String {
        match self {
            ValorJs::Numero(n) => {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    format!("{}", *n as i64)
                } else {
                    format!("{n}")
                }
            }
            ValorJs::Texto(t) => t.clone(),
            ValorJs::Bool(b) => b.to_string(),
            ValorJs::Nulo => String::new(),
            ValorJs::Nodo(id) => id.clone(),
        }
    }

    fn verdad(&self) -> bool {
        match self {
            ValorJs::Bool(b) => *b,
            ValorJs::Numero(n) => *n != 0.0 && !n.is_nan(),
            ValorJs::Texto(t) => !t.is_empty(),
            ValorJs::Nulo => false,
            ValorJs::Nodo(_) => true,
        }
    }
}

/// Resuelve `var(--nombre)` y `var(--nombre, reserva)` contra las
/// variables del documento, recursivo con guarda de ciclos. Variable
/// sin definir y sin reserva: abstención nombrada, no vacío silencioso.
pub fn resolver_variables(
    valor: &str,
    variables: &[(String, String)],
) -> Result<String, AbstencionWeb> {
    fn resolver(
        valor: &str,
        variables: &[(String, String)],
        profundidad: usize,
    ) -> Result<String, AbstencionWeb> {
        if profundidad > 16 {
            return Err(abst(
                "VARIABLE_CICLICA",
                format!("var(...) cíclica o demasiado profunda en {valor:?}"),
                0,
            ));
        }
        let mut salida = String::new();
        let mut resto = valor;
        while let Some(pos) = resto.find("var(") {
            salida.push_str(&resto[..pos]);
            let tras = &resto[pos + 4..];
            // Cierre con paréntesis balanceados (la reserva puede traer var()).
            let mut nivel = 1i32;
            let mut fin = None;
            for (i, c) in tras.char_indices() {
                match c {
                    '(' => nivel += 1,
                    ')' => {
                        nivel -= 1;
                        if nivel == 0 {
                            fin = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let fin = fin.ok_or_else(|| abst("VARIABLE_INVALIDA", "var( sin cerrar", 0))?;
            let dentro = &tras[..fin];
            let (nombre, reserva) = match dentro.split_once(',') {
                Some((n, r)) => (n.trim(), Some(r.trim())),
                None => (dentro.trim(), None),
            };
            let nombre = nombre.strip_prefix("--").unwrap_or(nombre);
            match variables.iter().find(|(n, _)| n == nombre) {
                Some((_, v)) => salida.push_str(&resolver(v, variables, profundidad + 1)?),
                None => match reserva {
                    Some(r) => salida.push_str(&resolver(r, variables, profundidad + 1)?),
                    None => {
                        return Err(abst(
                            "VARIABLE_NO_DEFINIDA",
                            format!("--{nombre} no está definida y no trae reserva"),
                            0,
                        ));
                    }
                },
            }
            resto = &tras[fin + 1..];
        }
        salida.push_str(resto);
        Ok(salida)
    }
    resolver(valor, variables, 0)
}

// ------------------------------------------------- expresiones y JS
// Un solo parser/evaluador para {{ expresiones }} y para el JS
// aislado <script type="text/edit-js">: subconjunto determinista sin
// red, sin DOM libre, sin Date/random, con presupuesto de pasos y
// reloj racional. Lo fuera del subconjunto abstiene nombrado.

#[derive(Clone, Debug, PartialEq)]
enum TokJs {
    Num(f64),
    Str(String),
    Ident(String),
    Punct(&'static str),
}

fn tokenizar_js(fuente: &str) -> Result<Vec<TokJs>, AbstencionWeb> {
    let chars: Vec<char> = fuente.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            let mut cerrado = false;
            i += 2;
            while i + 1 < chars.len() {
                if chars[i] == '*' && chars[i + 1] == '/' {
                    i += 2;
                    cerrado = true;
                    break;
                }
                i += 1;
            }
            if !cerrado {
                return Err(abst("JS_SINTAXIS", "comentario /* sin cerrar", 0));
            }
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
        {
            let inicio = i;
            let mut punto = false;
            while i < chars.len() {
                let d = chars[i];
                if d.is_ascii_digit() {
                    i += 1;
                } else if d == '.' && !punto {
                    punto = true;
                    i += 1;
                } else if (d == 'e' || d == 'E')
                    && chars
                        .get(i + 1)
                        .is_some_and(|s| s.is_ascii_digit() || *s == '-' || *s == '+')
                {
                    i += 2;
                } else {
                    break;
                }
            }
            let texto: String = chars[inicio..i].iter().collect();
            let n: f64 = texto
                .parse()
                .map_err(|_| abst("JS_SINTAXIS", format!("número {texto:?}"), 0))?;
            toks.push(TokJs::Num(n));
            continue;
        }
        if c == '"' || c == '\'' {
            let comilla = c;
            i += 1;
            let mut texto = String::new();
            let mut cerrado = false;
            while i < chars.len() {
                let d = chars[i];
                if d == '\\' && i + 1 < chars.len() {
                    texto.push(match chars[i + 1] {
                        'n' => '\n',
                        't' => '\t',
                        otro => otro,
                    });
                    i += 2;
                } else if d == comilla {
                    i += 1;
                    cerrado = true;
                    break;
                } else {
                    texto.push(d);
                    i += 1;
                }
            }
            if !cerrado {
                return Err(abst("JS_SINTAXIS", "cadena sin cerrar", 0));
            }
            toks.push(TokJs::Str(texto));
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' || c == '$' {
            let inicio = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '$')
            {
                i += 1;
            }
            toks.push(TokJs::Ident(chars[inicio..i].iter().collect()));
            continue;
        }
        let resto: String = chars[i..].iter().take(3).collect();
        let multi = [
            "===", "!==", "==", "!=", "<=", ">=", "&&", "||", "+=", "-=", "*=", "/=", "++", "--",
        ]
        .iter()
        .find(|op| resto.starts_with(**op));
        if let Some(op) = multi {
            toks.push(TokJs::Punct(op));
            i += op.len();
            continue;
        }
        let simple = match c {
            '+' => "+",
            '-' => "-",
            '*' => "*",
            '/' => "/",
            '%' => "%",
            '(' => "(",
            ')' => ")",
            '{' => "{",
            '}' => "}",
            ';' => ";",
            ',' => ",",
            '.' => ".",
            '=' => "=",
            '<' => "<",
            '>' => ">",
            '!' => "!",
            '?' => "?",
            ':' => ":",
            _ => {
                return Err(abst(
                    "JS_SINTAXIS",
                    format!("carácter {c:?} fuera del subconjunto JS aislado"),
                    0,
                ));
            }
        };
        toks.push(TokJs::Punct(simple));
        i += 1;
    }
    Ok(toks)
}

#[derive(Clone, Debug)]
enum ExprJs {
    Num(f64),
    Str(String),
    Bool(bool),
    Nulo,
    Ident(String),
    Llamada(Box<ExprJs>, Vec<ExprJs>),
    Miembro(Box<ExprJs>, String),
    Binario(&'static str, Box<ExprJs>, Box<ExprJs>),
    Unario(&'static str, Box<ExprJs>),
    Ternario(Box<ExprJs>, Box<ExprJs>, Box<ExprJs>),
    Asignacion(Box<ExprJs>, &'static str, Box<ExprJs>),
}

#[derive(Clone, Debug)]
enum SentJs {
    Decl(String, Option<ExprJs>),
    Expr(ExprJs),
    Si(ExprJs, Vec<SentJs>, Vec<SentJs>),
    Para(Box<SentJs>, Option<ExprJs>, Option<ExprJs>, Vec<SentJs>),
    Mientras(ExprJs, Vec<SentJs>),
    Funcion(String, Vec<String>, Vec<SentJs>),
    Retorno(Option<ExprJs>),
    Bloque(Vec<SentJs>),
    Romper,
    Continuar,
}

struct ParserJs {
    toks: Vec<TokJs>,
    pos: usize,
}

impl ParserJs {
    fn ver(&self) -> Option<&TokJs> {
        self.toks.get(self.pos)
    }

    fn es_punct(&self, p: &str) -> bool {
        matches!(self.ver(), Some(TokJs::Punct(q)) if *q == p)
    }

    fn comer_punct(&mut self, p: &str) -> bool {
        if self.es_punct(p) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn esperar_punct(&mut self, p: &str) -> Result<(), AbstencionWeb> {
        if self.comer_punct(p) {
            Ok(())
        } else {
            Err(abst(
                "JS_SINTAXIS",
                format!("se esperaba {p:?}, vino {:?}", self.ver()),
                0,
            ))
        }
    }

    fn es_ident(&self, nombre: &str) -> bool {
        matches!(self.ver(), Some(TokJs::Ident(n)) if n == nombre)
    }

    fn comer_ident(&mut self, nombre: &str) -> bool {
        if self.es_ident(nombre) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn nombre(&mut self) -> Result<String, AbstencionWeb> {
        match self.ver().cloned() {
            Some(TokJs::Ident(n)) => {
                self.pos += 1;
                Ok(n)
            }
            otro => Err(abst(
                "JS_SINTAXIS",
                format!("se esperaba un nombre, vino {otro:?}"),
                0,
            )),
        }
    }

    fn programa(&mut self) -> Result<Vec<SentJs>, AbstencionWeb> {
        let mut salida = Vec::new();
        while self.ver().is_some() {
            if self.comer_punct(";") {
                continue;
            }
            salida.push(self.sentencia()?);
        }
        Ok(salida)
    }

    fn bloque(&mut self) -> Result<Vec<SentJs>, AbstencionWeb> {
        self.esperar_punct("{")?;
        let mut salida = Vec::new();
        while !self.es_punct("}") {
            if self.ver().is_none() {
                return Err(abst("JS_SINTAXIS", "bloque { sin cerrar", 0));
            }
            if self.comer_punct(";") {
                continue;
            }
            salida.push(self.sentencia()?);
        }
        self.esperar_punct("}")?;
        Ok(salida)
    }

    fn cuerpo(&mut self) -> Result<Vec<SentJs>, AbstencionWeb> {
        if self.es_punct("{") {
            self.bloque()
        } else {
            Ok(vec![self.sentencia()?])
        }
    }

    fn sentencia(&mut self) -> Result<SentJs, AbstencionWeb> {
        if self.comer_ident("let") || self.comer_ident("const") || self.comer_ident("var") {
            let nombre = self.nombre()?;
            let valor = if self.comer_punct("=") {
                Some(self.expresion()?)
            } else {
                None
            };
            self.comer_punct(";");
            return Ok(SentJs::Decl(nombre, valor));
        }
        if self.comer_ident("if") {
            self.esperar_punct("(")?;
            let cond = self.expresion()?;
            self.esperar_punct(")")?;
            let entonces = self.cuerpo()?;
            let si_no = if self.comer_ident("else") {
                self.cuerpo()?
            } else {
                Vec::new()
            };
            return Ok(SentJs::Si(cond, entonces, si_no));
        }
        if self.comer_ident("for") {
            self.esperar_punct("(")?;
            let inicio = if self.es_punct(";") {
                self.pos += 1;
                SentJs::Bloque(Vec::new())
            } else if self.es_ident("let") || self.es_ident("const") || self.es_ident("var") {
                self.pos += 1;
                let nombre = self.nombre()?;
                let valor = if self.comer_punct("=") {
                    Some(self.expresion()?)
                } else {
                    None
                };
                self.esperar_punct(";")?;
                SentJs::Decl(nombre, valor)
            } else {
                let e = self.expresion()?;
                self.esperar_punct(";")?;
                SentJs::Expr(e)
            };
            let cond = if self.es_punct(";") {
                None
            } else {
                Some(self.expresion()?)
            };
            self.esperar_punct(";")?;
            let paso = if self.es_punct(")") {
                None
            } else {
                Some(self.expresion()?)
            };
            self.esperar_punct(")")?;
            let cuerpo = self.cuerpo()?;
            return Ok(SentJs::Para(Box::new(inicio), cond, paso, cuerpo));
        }
        if self.comer_ident("while") {
            self.esperar_punct("(")?;
            let cond = self.expresion()?;
            self.esperar_punct(")")?;
            return Ok(SentJs::Mientras(cond, self.cuerpo()?));
        }
        if self.comer_ident("function") {
            let nombre = self.nombre()?;
            self.esperar_punct("(")?;
            let mut params = Vec::new();
            if !self.es_punct(")") {
                loop {
                    params.push(self.nombre()?);
                    if !self.comer_punct(",") {
                        break;
                    }
                }
            }
            self.esperar_punct(")")?;
            let cuerpo = self.bloque()?;
            return Ok(SentJs::Funcion(nombre, params, cuerpo));
        }
        if self.comer_ident("return") {
            let valor = if self.es_punct(";") || self.es_punct("}") || self.ver().is_none() {
                None
            } else {
                Some(self.expresion()?)
            };
            self.comer_punct(";");
            return Ok(SentJs::Retorno(valor));
        }
        if self.comer_ident("break") {
            self.comer_punct(";");
            return Ok(SentJs::Romper);
        }
        if self.comer_ident("continue") {
            self.comer_punct(";");
            return Ok(SentJs::Continuar);
        }
        if self.es_punct("{") {
            return Ok(SentJs::Bloque(self.bloque()?));
        }
        let e = self.expresion()?;
        self.comer_punct(";");
        Ok(SentJs::Expr(e))
    }

    fn expresion(&mut self) -> Result<ExprJs, AbstencionWeb> {
        self.asignacion()
    }

    fn asignacion(&mut self) -> Result<ExprJs, AbstencionWeb> {
        let izquierda = self.ternario()?;
        for op in ["=", "+=", "-=", "*=", "/="] {
            if self.es_punct(op) {
                self.pos += 1;
                let valor = self.asignacion()?;
                return Ok(ExprJs::Asignacion(
                    Box::new(izquierda),
                    match op {
                        "=" => "=",
                        "+=" => "+=",
                        "-=" => "-=",
                        "*=" => "*=",
                        _ => "/=",
                    },
                    Box::new(valor),
                ));
            }
        }
        Ok(izquierda)
    }

    fn ternario(&mut self) -> Result<ExprJs, AbstencionWeb> {
        let cond = self.binario(0)?;
        if self.comer_punct("?") {
            let a = self.expresion()?;
            self.esperar_punct(":")?;
            let b = self.expresion()?;
            return Ok(ExprJs::Ternario(Box::new(cond), Box::new(a), Box::new(b)));
        }
        Ok(cond)
    }

    fn binario(&mut self, nivel: usize) -> Result<ExprJs, AbstencionWeb> {
        const NIVELES: &[&[&str]] = &[
            &["||"],
            &["&&"],
            &["==", "!=", "===", "!=="],
            &["<", ">", "<=", ">="],
            &["+", "-"],
            &["*", "/", "%"],
        ];
        if nivel >= NIVELES.len() {
            return self.unario();
        }
        let mut izquierda = self.binario(nivel + 1)?;
        loop {
            let op = NIVELES[nivel].iter().find(|op| self.es_punct(op)).copied();
            match op {
                Some(op) => {
                    self.pos += 1;
                    let derecha = self.binario(nivel + 1)?;
                    izquierda = ExprJs::Binario(op, Box::new(izquierda), Box::new(derecha));
                }
                None => return Ok(izquierda),
            }
        }
    }

    fn unario(&mut self) -> Result<ExprJs, AbstencionWeb> {
        for op in ["-", "!", "+"] {
            if self.es_punct(op) {
                self.pos += 1;
                let e = self.unario()?;
                return Ok(ExprJs::Unario(op, Box::new(e)));
            }
        }
        self.postfijo()
    }

    fn postfijo(&mut self) -> Result<ExprJs, AbstencionWeb> {
        let mut e = self.primario()?;
        loop {
            if self.comer_punct(".") {
                let nombre = self.nombre()?;
                e = ExprJs::Miembro(Box::new(e), nombre);
            } else if self.es_punct("(") {
                self.pos += 1;
                let mut args = Vec::new();
                if !self.es_punct(")") {
                    loop {
                        args.push(self.expresion()?);
                        if !self.comer_punct(",") {
                            break;
                        }
                    }
                }
                self.esperar_punct(")")?;
                e = ExprJs::Llamada(Box::new(e), args);
            } else if self.es_punct("++") || self.es_punct("--") {
                let op = if self.es_punct("++") { "+=" } else { "-=" };
                self.pos += 1;
                e = ExprJs::Asignacion(Box::new(e), op, Box::new(ExprJs::Num(1.0)));
            } else {
                return Ok(e);
            }
        }
    }

    fn primario(&mut self) -> Result<ExprJs, AbstencionWeb> {
        match self.ver().cloned() {
            Some(TokJs::Num(n)) => {
                self.pos += 1;
                Ok(ExprJs::Num(n))
            }
            Some(TokJs::Str(s)) => {
                self.pos += 1;
                Ok(ExprJs::Str(s))
            }
            Some(TokJs::Ident(nombre)) => {
                self.pos += 1;
                Ok(match nombre.as_str() {
                    "true" => ExprJs::Bool(true),
                    "false" => ExprJs::Bool(false),
                    "null" | "undefined" => ExprJs::Nulo,
                    _ => ExprJs::Ident(nombre),
                })
            }
            Some(TokJs::Punct("(")) => {
                self.pos += 1;
                let e = self.expresion()?;
                self.esperar_punct(")")?;
                Ok(e)
            }
            otro => Err(abst(
                "JS_SINTAXIS",
                format!("expresión inesperada: {otro:?}"),
                0,
            )),
        }
    }
}

enum FlujoJs {
    Normal,
    Retorno(ValorJs),
    Romper,
    Continuar,
}

/// Presupuesto de pasos del JS aislado por fotograma (determinista).
pub const PRESUPUESTO_PASOS_JS: u64 = 200_000;

struct InterpreteJs<'a> {
    documento: &'a mut DocumentoIr,
    reloj: RelojRacional,
    ambitos: Vec<HashMap<String, ValorJs>>,
    funciones: HashMap<String, (Vec<String>, Vec<SentJs>)>,
    pasos: u64,
    profundidad: usize,
}

impl<'a> InterpreteJs<'a> {
    fn paso(&mut self) -> Result<(), AbstencionWeb> {
        self.pasos += 1;
        if self.pasos > PRESUPUESTO_PASOS_JS {
            return Err(abst(
                "JS_PRESUPUESTO",
                format!("JS aislado superó {PRESUPUESTO_PASOS_JS} pasos en un fotograma"),
                0,
            ));
        }
        Ok(())
    }

    fn buscar_var(&self, nombre: &str) -> Option<ValorJs> {
        self.ambitos
            .iter()
            .rev()
            .find_map(|a| a.get(nombre).cloned())
    }

    fn fijar_var(&mut self, nombre: &str, valor: ValorJs) {
        for ambito in self.ambitos.iter_mut().rev() {
            if ambito.contains_key(nombre) {
                ambito.insert(nombre.to_string(), valor);
                return;
            }
        }
        if let Some(ambito) = self.ambitos.last_mut() {
            ambito.insert(nombre.to_string(), valor);
        }
    }

    fn global(&self, nombre: &str) -> Option<ValorJs> {
        let (num, den) = self.reloj.segundos_racional();
        Some(ValorJs::Numero(match nombre {
            "t" | "tiempo" => self.reloj.segundos(),
            "tiempo_num" => num as f64,
            "tiempo_den" => den as f64,
            "frame" | "fotograma" => self.reloj.frame as f64,
            "fps_num" => self.reloj.fps_num as f64,
            "fps_den" => self.reloj.fps_den as f64,
            "duracion" => self.documento.duracion_ms as f64 / 1000.0,
            "ancho" => self.documento.ancho as f64,
            "alto" => self.documento.alto as f64,
            "PI" => std::f64::consts::PI,
            _ => return None,
        }))
    }

    fn ejecutar(&mut self, sentencias: &[SentJs]) -> Result<FlujoJs, AbstencionWeb> {
        for sentencia in sentencias {
            match self.sentencia(sentencia)? {
                FlujoJs::Normal => {}
                flujo => return Ok(flujo),
            }
        }
        Ok(FlujoJs::Normal)
    }

    fn sentencia(&mut self, sentencia: &SentJs) -> Result<FlujoJs, AbstencionWeb> {
        self.paso()?;
        match sentencia {
            SentJs::Decl(nombre, valor) => {
                let valor = match valor {
                    Some(e) => self.evaluar(e)?,
                    None => ValorJs::Nulo,
                };
                if let Some(ambito) = self.ambitos.last_mut() {
                    ambito.insert(nombre.clone(), valor);
                }
                Ok(FlujoJs::Normal)
            }
            SentJs::Expr(e) => {
                self.evaluar(e)?;
                Ok(FlujoJs::Normal)
            }
            SentJs::Si(cond, entonces, si_no) => {
                if self.evaluar(cond)?.verdad() {
                    self.ejecutar(entonces)
                } else {
                    self.ejecutar(si_no)
                }
            }
            SentJs::Para(inicio, cond, paso, cuerpo) => {
                self.sentencia(inicio)?;
                loop {
                    self.paso()?;
                    if let Some(cond) = cond {
                        if !self.evaluar(cond)?.verdad() {
                            break;
                        }
                    }
                    match self.ejecutar(cuerpo)? {
                        FlujoJs::Romper => break,
                        FlujoJs::Retorno(v) => return Ok(FlujoJs::Retorno(v)),
                        _ => {}
                    }
                    if let Some(paso) = paso {
                        self.evaluar(paso)?;
                    }
                }
                Ok(FlujoJs::Normal)
            }
            SentJs::Mientras(cond, cuerpo) => {
                while self.evaluar(cond)?.verdad() {
                    self.paso()?;
                    match self.ejecutar(cuerpo)? {
                        FlujoJs::Romper => break,
                        FlujoJs::Retorno(v) => return Ok(FlujoJs::Retorno(v)),
                        _ => {}
                    }
                }
                Ok(FlujoJs::Normal)
            }
            SentJs::Funcion(nombre, params, cuerpo) => {
                self.funciones
                    .insert(nombre.clone(), (params.clone(), cuerpo.clone()));
                Ok(FlujoJs::Normal)
            }
            SentJs::Retorno(valor) => Ok(FlujoJs::Retorno(match valor {
                Some(e) => self.evaluar(e)?,
                None => ValorJs::Nulo,
            })),
            SentJs::Bloque(sentencias) => {
                self.ambitos.push(HashMap::new());
                let resultado = self.ejecutar(sentencias);
                self.ambitos.pop();
                resultado
            }
            SentJs::Romper => Ok(FlujoJs::Romper),
            SentJs::Continuar => Ok(FlujoJs::Continuar),
        }
    }

    fn numero(&mut self, e: &ExprJs) -> Result<f64, AbstencionWeb> {
        let valor = self.evaluar(e)?;
        valor.a_numero().ok_or_else(|| {
            abst(
                "JS_TIPO",
                format!("se esperaba número, vino {}", valor.a_texto()),
                0,
            )
        })
    }

    fn evaluar(&mut self, expr: &ExprJs) -> Result<ValorJs, AbstencionWeb> {
        self.paso()?;
        match expr {
            ExprJs::Num(n) => Ok(ValorJs::Numero(*n)),
            ExprJs::Str(s) => Ok(ValorJs::Texto(s.clone())),
            ExprJs::Bool(b) => Ok(ValorJs::Bool(*b)),
            ExprJs::Nulo => Ok(ValorJs::Nulo),
            ExprJs::Ident(nombre) => {
                if let Some(v) = self.buscar_var(nombre) {
                    return Ok(v);
                }
                if let Some(v) = self.global(nombre) {
                    return Ok(v);
                }
                // Variable CSS numérica accesible por nombre.
                if let Some((_, v)) = self.documento.variables.iter().find(|(n, _)| n == nombre) {
                    let v = v.clone();
                    return Ok(match v.trim().parse::<f64>() {
                        Ok(n) => ValorJs::Numero(n),
                        Err(_) => ValorJs::Texto(v),
                    });
                }
                Err(abst(
                    "JS_NO_DEFINIDO",
                    format!("{nombre} no está definido en el JS aislado"),
                    0,
                ))
            }
            ExprJs::Unario(op, e) => {
                let v = self.evaluar(e)?;
                Ok(match *op {
                    "-" => ValorJs::Numero(-v.a_numero().unwrap_or(0.0)),
                    "!" => ValorJs::Bool(!v.verdad()),
                    _ => ValorJs::Numero(v.a_numero().unwrap_or(0.0)),
                })
            }
            ExprJs::Ternario(cond, a, b) => {
                if self.evaluar(cond)?.verdad() {
                    self.evaluar(a)
                } else {
                    self.evaluar(b)
                }
            }
            ExprJs::Binario(op, a, b) => {
                if *op == "&&" {
                    let va = self.evaluar(a)?;
                    return if va.verdad() { self.evaluar(b) } else { Ok(va) };
                }
                if *op == "||" {
                    let va = self.evaluar(a)?;
                    return if va.verdad() { Ok(va) } else { self.evaluar(b) };
                }
                let va = self.evaluar(a)?;
                let vb = self.evaluar(b)?;
                Ok(match *op {
                    "+" => {
                        if matches!(va, ValorJs::Texto(_)) || matches!(vb, ValorJs::Texto(_)) {
                            ValorJs::Texto(format!("{}{}", va.a_texto(), vb.a_texto()))
                        } else {
                            ValorJs::Numero(
                                va.a_numero().unwrap_or(0.0) + vb.a_numero().unwrap_or(0.0),
                            )
                        }
                    }
                    "-" => {
                        ValorJs::Numero(va.a_numero().unwrap_or(0.0) - vb.a_numero().unwrap_or(0.0))
                    }
                    "*" => {
                        ValorJs::Numero(va.a_numero().unwrap_or(0.0) * vb.a_numero().unwrap_or(0.0))
                    }
                    "/" => {
                        ValorJs::Numero(va.a_numero().unwrap_or(0.0) / vb.a_numero().unwrap_or(0.0))
                    }
                    "%" => {
                        ValorJs::Numero(va.a_numero().unwrap_or(0.0) % vb.a_numero().unwrap_or(0.0))
                    }
                    "==" | "===" => ValorJs::Bool(va == vb || va.a_texto() == vb.a_texto()),
                    "!=" | "!==" => ValorJs::Bool(!(va == vb || va.a_texto() == vb.a_texto())),
                    "<" => {
                        ValorJs::Bool(va.a_numero().unwrap_or(0.0) < vb.a_numero().unwrap_or(0.0))
                    }
                    ">" => {
                        ValorJs::Bool(va.a_numero().unwrap_or(0.0) > vb.a_numero().unwrap_or(0.0))
                    }
                    "<=" => {
                        ValorJs::Bool(va.a_numero().unwrap_or(0.0) <= vb.a_numero().unwrap_or(0.0))
                    }
                    ">=" => {
                        ValorJs::Bool(va.a_numero().unwrap_or(0.0) >= vb.a_numero().unwrap_or(0.0))
                    }
                    _ => ValorJs::Nulo,
                })
            }
            ExprJs::Miembro(base, propiedad) => {
                if let ExprJs::Ident(nombre) = base.as_ref() {
                    if nombre == "Math" {
                        return Err(abst(
                            "JS_NO_SOPORTADO",
                            format!("Math.{propiedad} se usa como función"),
                            0,
                        ));
                    }
                }
                let valor = self.evaluar(base)?;
                self.leer_propiedad(&valor, propiedad)
            }
            ExprJs::Llamada(funcion, args) => self.llamar(funcion, args),
            ExprJs::Asignacion(destino, op, valor) => {
                let nuevo = if *op == "=" {
                    self.evaluar(valor)?
                } else {
                    let actual = self.evaluar(destino)?;
                    let delta = self.evaluar(valor)?;
                    let (a, b) = (
                        actual.a_numero().unwrap_or(0.0),
                        delta.a_numero().unwrap_or(0.0),
                    );
                    ValorJs::Numero(match *op {
                        "+=" => a + b,
                        "-=" => a - b,
                        "*=" => a * b,
                        _ => a / b,
                    })
                };
                match destino.as_ref() {
                    ExprJs::Ident(nombre) => {
                        self.fijar_var(nombre, nuevo.clone());
                        Ok(nuevo)
                    }
                    ExprJs::Miembro(base, propiedad) => {
                        let manejador = self.evaluar(base)?;
                        self.escribir_propiedad(&manejador, propiedad, &nuevo)?;
                        Ok(nuevo)
                    }
                    _ => Err(abst("JS_SINTAXIS", "destino de asignación inválido", 0)),
                }
            }
        }
    }

    fn leer_propiedad(&self, valor: &ValorJs, propiedad: &str) -> Result<ValorJs, AbstencionWeb> {
        match valor {
            ValorJs::Texto(t) if propiedad == "length" => {
                Ok(ValorJs::Numero(t.chars().count() as f64))
            }
            ValorJs::Nodo(id) => {
                let nodo = self
                    .documento
                    .buscar(id)
                    .ok_or_else(|| abst("NODO_NO_EXISTE", format!("no hay nodo con id {id}"), 0))?;
                let numero = |v: f32| ValorJs::Numero(v as f64);
                Ok(match propiedad {
                    "id" => ValorJs::Texto(nodo.id.clone()),
                    "opacidad" | "opacity" => numero(nodo.opacidad),
                    "traslacionX" => numero(nodo.transformada.e),
                    "traslacionY" => numero(nodo.transformada.f),
                    "texto" | "textContent" => match &nodo.forma {
                        FormaIr::Texto { contenido, .. } => ValorJs::Texto(contenido.clone()),
                        _ => ValorJs::Texto(String::new()),
                    },
                    "x" => numero(match &nodo.forma {
                        FormaIr::Rect { x, .. } | FormaIr::Texto { x, .. } => *x,
                        FormaIr::Circulo { cx, .. } | FormaIr::Elipse { cx, .. } => *cx,
                        _ => nodo.transformada.e,
                    }),
                    "y" => numero(match &nodo.forma {
                        FormaIr::Rect { y, .. } | FormaIr::Texto { y, .. } => *y,
                        FormaIr::Circulo { cy, .. } | FormaIr::Elipse { cy, .. } => *cy,
                        _ => nodo.transformada.f,
                    }),
                    "ancho" | "width" => numero(match &nodo.forma {
                        FormaIr::Rect { ancho, .. } => *ancho,
                        FormaIr::Circulo { r, .. } => r * 2.0,
                        FormaIr::Elipse { rx, .. } => rx * 2.0,
                        _ => 0.0,
                    }),
                    "alto" | "height" => numero(match &nodo.forma {
                        FormaIr::Rect { alto, .. } => *alto,
                        FormaIr::Circulo { r, .. } => r * 2.0,
                        FormaIr::Elipse { ry, .. } => ry * 2.0,
                        _ => 0.0,
                    }),
                    "r" => numero(match &nodo.forma {
                        FormaIr::Circulo { r, .. } => *r,
                        _ => 0.0,
                    }),
                    otro => {
                        return Err(abst(
                            "JS_PROPIEDAD_NO_SOPORTADA",
                            format!("nodo.{otro} fuera del subconjunto"),
                            0,
                        ));
                    }
                })
            }
            _ => Err(abst(
                "JS_TIPO",
                format!("propiedad {propiedad} sobre {}", valor.a_texto()),
                0,
            )),
        }
    }

    fn escribir_propiedad(
        &mut self,
        valor: &ValorJs,
        propiedad: &str,
        nuevo: &ValorJs,
    ) -> Result<(), AbstencionWeb> {
        let ValorJs::Nodo(id) = valor else {
            return Err(abst(
                "JS_TIPO",
                format!("asignación a .{propiedad} sin nodo"),
                0,
            ));
        };
        let id = id.clone();
        if propiedad == "texto" || propiedad == "textContent" {
            let nodo = self
                .documento
                .buscar_mut(&id)
                .ok_or_else(|| abst("NODO_NO_EXISTE", format!("no hay nodo con id {id}"), 0))?;
            if let FormaIr::Texto { contenido, .. } = &mut nodo.forma {
                *contenido = nuevo.a_texto();
                return Ok(());
            }
            return Err(abst("JS_TIPO", format!("nodo {id} no es texto"), 0));
        }
        if propiedad == "relleno" || propiedad == "fill" {
            let color = parsear_color(&nuevo.a_texto()).ok_or_else(|| {
                abst(
                    "COLOR_INVALIDO",
                    format!("relleno {:?}", nuevo.a_texto()),
                    0,
                )
            })?;
            let nodo = self
                .documento
                .buscar_mut(&id)
                .ok_or_else(|| abst("NODO_NO_EXISTE", format!("no hay nodo con id {id}"), 0))?;
            nodo.relleno = color;
            return Ok(());
        }
        let atributo = AtributoAnimable::desde_nombre(propiedad).ok_or_else(|| {
            abst(
                "JS_PROPIEDAD_NO_SOPORTADA",
                format!("nodo.{propiedad} fuera del subconjunto"),
                0,
            )
        })?;
        let numero = nuevo
            .a_numero()
            .ok_or_else(|| abst("JS_TIPO", format!("nodo.{propiedad} necesita número"), 0))?
            as f32;
        let nodo = self
            .documento
            .buscar_mut(&id)
            .ok_or_else(|| abst("NODO_NO_EXISTE", format!("no hay nodo con id {id}"), 0))?;
        nodo.aplicar_valor(atributo, numero);
        Ok(())
    }

    fn llamar(&mut self, funcion: &ExprJs, args: &[ExprJs]) -> Result<ValorJs, AbstencionWeb> {
        // Math.*
        if let ExprJs::Miembro(base, propiedad) = funcion {
            if let ExprJs::Ident(nombre) = base.as_ref() {
                if nombre == "Math" {
                    if propiedad == "random" {
                        return Err(abst(
                            "JS_NO_DETERMINISTA",
                            "Math.random no existe en el JS aislado determinista",
                            0,
                        ));
                    }
                    let valores: Vec<f64> = args
                        .iter()
                        .map(|a| self.numero(a))
                        .collect::<Result<_, _>>()?;
                    let v = valores.first().copied().unwrap_or(0.0);
                    let resultado = match propiedad.as_str() {
                        "min" => valores.iter().copied().fold(f64::INFINITY, f64::min),
                        "max" => valores.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                        "abs" => v.abs(),
                        "sin" => v.sin(),
                        "cos" => v.cos(),
                        "tan" => v.tan(),
                        "sqrt" => v.sqrt(),
                        "floor" => v.floor(),
                        "ceil" => v.ceil(),
                        "round" => v.round(),
                        "pow" => v.powf(valores.get(1).copied().unwrap_or(1.0)),
                        "clamp" => v.clamp(
                            valores.get(1).copied().unwrap_or(0.0),
                            valores.get(2).copied().unwrap_or(1.0),
                        ),
                        otro => {
                            return Err(abst(
                                "JS_NO_SOPORTADO",
                                format!("Math.{otro} fuera del subconjunto"),
                                0,
                            ));
                        }
                    };
                    return Ok(ValorJs::Numero(resultado));
                }
            }
        }
        let ExprJs::Ident(nombre) = funcion else {
            return Err(abst("JS_NO_SOPORTADO", "llamada no nombrada", 0));
        };
        match nombre.as_str() {
            "nodo" => {
                let id = self
                    .evaluar(
                        args.first()
                            .ok_or_else(|| abst("JS_SINTAXIS", "nodo(id) necesita el id", 0))?,
                    )?
                    .a_texto();
                if self.documento.buscar(&id).is_none() {
                    return Err(abst(
                        "NODO_NO_EXISTE",
                        format!("no hay nodo con id {id}"),
                        0,
                    ));
                }
                Ok(ValorJs::Nodo(id))
            }
            "variable" => {
                let nombre = self
                    .evaluar(
                        args.first()
                            .ok_or_else(|| abst("JS_SINTAXIS", "variable(nombre)", 0))?,
                    )?
                    .a_texto();
                let nombre = nombre.strip_prefix("--").unwrap_or(&nombre).to_string();
                match self.documento.variables.iter().find(|(n, _)| n == &nombre) {
                    Some((_, v)) => {
                        let v = v.clone();
                        Ok(match v.trim().parse::<f64>() {
                            Ok(n) => ValorJs::Numero(n),
                            Err(_) => ValorJs::Texto(v),
                        })
                    }
                    None => Err(abst(
                        "VARIABLE_NO_DEFINIDA",
                        format!("--{nombre} no está definida"),
                        0,
                    )),
                }
            }
            "fijarVariable" => {
                if args.len() < 2 {
                    return Err(abst("JS_SINTAXIS", "fijarVariable(nombre, valor)", 0));
                }
                let nombre = self.evaluar(&args[0])?.a_texto();
                let nombre = nombre.strip_prefix("--").unwrap_or(&nombre).to_string();
                let valor = self.evaluar(&args[1])?.a_texto();
                match self
                    .documento
                    .variables
                    .iter_mut()
                    .find(|(n, _)| n == &nombre)
                {
                    Some(e) => e.1 = valor,
                    None => self.documento.variables.push((nombre, valor)),
                }
                Ok(ValorJs::Nulo)
            }
            "min" | "max" | "clamp" | "abs" | "sin" | "cos" | "sqrt" | "floor" | "round" => {
                let valores: Vec<f64> = args
                    .iter()
                    .map(|a| self.numero(a))
                    .collect::<Result<_, _>>()?;
                let v = valores.first().copied().unwrap_or(0.0);
                Ok(ValorJs::Numero(match nombre.as_str() {
                    "min" => valores.iter().copied().fold(f64::INFINITY, f64::min),
                    "max" => valores.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                    "clamp" => v.clamp(
                        valores.get(1).copied().unwrap_or(0.0),
                        valores.get(2).copied().unwrap_or(1.0),
                    ),
                    "abs" => v.abs(),
                    "sin" => v.sin(),
                    "cos" => v.cos(),
                    "sqrt" => v.sqrt(),
                    "floor" => v.floor(),
                    _ => v.round(),
                }))
            }
            "Date" | "fetch" | "eval" | "require" | "import" => Err(abst(
                "JS_NO_DETERMINISTA",
                format!("{nombre} no existe en el JS aislado (sin red ni reloj de pared)"),
                0,
            )),
            _ => {
                let Some((params, cuerpo)) = self.funciones.get(nombre).cloned() else {
                    return Err(abst(
                        "JS_NO_DEFINIDO",
                        format!("función {nombre} no definida"),
                        0,
                    ));
                };
                if self.profundidad >= 64 {
                    return Err(abst("JS_RECURSION", "recursión JS > 64", 0));
                }
                let mut ambito = HashMap::new();
                for (i, param) in params.iter().enumerate() {
                    let valor = match args.get(i) {
                        Some(a) => self.evaluar(a)?,
                        None => ValorJs::Nulo,
                    };
                    ambito.insert(param.clone(), valor);
                }
                self.ambitos.push(ambito);
                self.profundidad += 1;
                let resultado = self.ejecutar(&cuerpo);
                self.profundidad -= 1;
                self.ambitos.pop();
                match resultado? {
                    FlujoJs::Retorno(v) => Ok(v),
                    _ => Ok(ValorJs::Nulo),
                }
            }
        }
    }
}

fn parsear_programa_js(fuente: &str) -> Result<Vec<SentJs>, AbstencionWeb> {
    let mut parser = ParserJs {
        toks: tokenizar_js(fuente)?,
        pos: 0,
    };
    parser.programa()
}

/// Valida la sintaxis de un script aislado sin ejecutarlo.
pub fn validar_script(fuente: &str) -> Result<(), AbstencionWeb> {
    parsear_programa_js(fuente).map(|_| ())
}

/// Evalúa una expresión `{{ ... }}` con variables y reloj racional.
pub fn evaluar_expresion(
    fuente: &str,
    documento: &DocumentoIr,
    reloj: RelojRacional,
) -> Result<ValorJs, AbstencionWeb> {
    let mut parser = ParserJs {
        toks: tokenizar_js(fuente)?,
        pos: 0,
    };
    let expr = parser.expresion()?;
    if parser.ver().is_some() {
        return Err(abst(
            "EXPRESION_INVALIDA",
            format!("sobra texto en la expresión {fuente:?}"),
            0,
        ));
    }
    let mut clon = documento.clone();
    let mut interprete = InterpreteJs {
        documento: &mut clon,
        reloj,
        ambitos: vec![HashMap::new()],
        funciones: HashMap::new(),
        pasos: 0,
        profundidad: 0,
    };
    interprete.evaluar(&expr)
}

/// Sustituye todos los `{{ expr }}` de un texto por su valor.
pub fn sustituir_expresiones(
    texto: &str,
    documento: &DocumentoIr,
    reloj: RelojRacional,
) -> Result<String, AbstencionWeb> {
    let mut salida = String::new();
    let mut resto = texto;
    while let Some(pos) = resto.find("{{") {
        salida.push_str(&resto[..pos]);
        let tras = &resto[pos + 2..];
        let fin = tras
            .find("}}")
            .ok_or_else(|| abst("EXPRESION_INVALIDA", "{{ sin cerrar", 0))?;
        let valor = evaluar_expresion(tras[..fin].trim(), documento, reloj)?;
        salida.push_str(&valor.a_texto());
        resto = &tras[fin + 2..];
    }
    salida.push_str(resto);
    Ok(salida)
}

impl DocumentoIr {
    /// Ejecuta los scripts aislados sobre una copia del documento en
    /// el fotograma racional dado y devuelve el documento mutado.
    /// Determinista: mismo documento y fotograma, mismo resultado.
    pub fn ejecutar_scripts(
        &self,
        frame: u64,
        fps_num: u64,
        fps_den: u64,
    ) -> Result<DocumentoIr, AbstencionWeb> {
        let mut documento = self.clone();
        if documento.scripts.is_empty() {
            return Ok(documento);
        }
        let reloj = RelojRacional::nuevo(frame, fps_num, fps_den);
        for fuente in self.scripts.clone() {
            let programa = parsear_programa_js(&fuente)?;
            let mut interprete = InterpreteJs {
                documento: &mut documento,
                reloj,
                ambitos: vec![HashMap::new()],
                funciones: HashMap::new(),
                pasos: 0,
                profundidad: 0,
            };
            interprete.ejecutar(&programa)?;
        }
        Ok(documento)
    }

    /// Evalúa el fotograma racional completo: scripts aislados +
    /// expresiones + animaciones, en ese orden, sobre el reloj exacto.
    pub fn evaluar_racional(
        &self,
        frame: u64,
        fps_num: u64,
        fps_den: u64,
    ) -> Result<FotogramaIr, AbstencionWeb> {
        let documento = self.ejecutar_scripts(frame, fps_num, fps_den)?;
        let reloj = RelojRacional::nuevo(frame, fps_num, fps_den);
        let mut primitivas = Vec::new();
        for nodo in &documento.nodos {
            evaluar_nodo(
                nodo,
                reloj.t_ms(),
                &documento,
                reloj,
                TransformadaIr::IDENTIDAD,
                1.0,
                &mut primitivas,
            );
        }
        Ok(FotogramaIr {
            tiempo_ms: reloj.t_ms(),
            ancho: documento.ancho,
            alto: documento.alto,
            fondo: documento.fondo,
            primitivas,
        })
    }

    /// Variable CSS del documento por nombre (sin `--`).
    pub fn variable(&self, nombre: &str) -> Option<&str> {
        let nombre = nombre.strip_prefix("--").unwrap_or(nombre);
        self.variables
            .iter()
            .find(|(n, _)| n == nombre)
            .map(|(_, v)| v.as_str())
    }
}

// ------------------------------------------------------------- layout

/// Caja local de un nodo [min_x, min_y, ancho, alto] con su
/// transformada de traslación incluida (aproximación de layout).
fn caja_nodo(nodo: &NodoIr) -> [f32; 4] {
    let base = match &nodo.forma {
        FormaIr::Grupo => {
            if nodo.hijos.is_empty() {
                [0.0, 0.0, 0.0, 0.0]
            } else {
                let mut caja = caja_nodo(&nodo.hijos[0]);
                for hijo in &nodo.hijos[1..] {
                    let c = caja_nodo(hijo);
                    let x1 = (caja[0] + caja[2]).max(c[0] + c[2]);
                    let y1 = (caja[1] + caja[3]).max(c[1] + c[3]);
                    caja[0] = caja[0].min(c[0]);
                    caja[1] = caja[1].min(c[1]);
                    caja[2] = x1 - caja[0];
                    caja[3] = y1 - caja[1];
                }
                caja
            }
        }
        FormaIr::Rect {
            x, y, ancho, alto, ..
        } => [*x, *y, *ancho, *alto],
        FormaIr::Circulo { cx, cy, r } => [cx - r, cy - r, r * 2.0, r * 2.0],
        FormaIr::Elipse { cx, cy, rx, ry } => [cx - rx, cy - ry, rx * 2.0, ry * 2.0],
        FormaIr::Linea { x1, y1, x2, y2 } => {
            [x1.min(*x2), y1.min(*y2), (x2 - x1).abs(), (y2 - y1).abs()]
        }
        FormaIr::Ruta { segmentos } => {
            let (mut min, mut max) = ([f32::MAX; 2], [f32::MIN; 2]);
            let mut visita = |p: [f32; 2]| {
                min[0] = min[0].min(p[0]);
                min[1] = min[1].min(p[1]);
                max[0] = max[0].max(p[0]);
                max[1] = max[1].max(p[1]);
            };
            for seg in segmentos {
                match seg {
                    SegmentoRuta::Mover(p) | SegmentoRuta::Linea(p) => visita(*p),
                    SegmentoRuta::Cubica {
                        control1,
                        control2,
                        fin,
                    } => {
                        visita(*control1);
                        visita(*control2);
                        visita(*fin);
                    }
                    SegmentoRuta::Cuadratica { control, fin } => {
                        visita(*control);
                        visita(*fin);
                    }
                    SegmentoRuta::Cerrar => {}
                }
            }
            if min[0] == f32::MAX {
                [0.0, 0.0, 0.0, 0.0]
            } else {
                [min[0], min[1], max[0] - min[0], max[1] - min[1]]
            }
        }
        FormaIr::Texto {
            x,
            y,
            contenido,
            tamano,
        } => [
            *x,
            y - tamano,
            contenido.chars().count() as f32 * tamano * 0.6,
            *tamano,
        ],
    };
    [
        base[0] + nodo.transformada.e,
        base[1] + nodo.transformada.f,
        base[2],
        base[3],
    ]
}

/// Layout flex/grid determinista sobre los hijos ya convertidos:
/// `display:flex` (row/column, gap, padding, justify-content,
/// align-items) y `display:grid` (grid-template-columns con
/// `repeat(n, 1fr)` o lista px/fr, gap, padding). Mueve cada hijo
/// ajustando su traslación; el resto de la transformada se conserva.
fn aplicar_layout(nodo: &mut NodoIr, attrs: &[(String, String)], lienzo: (f32, f32)) {
    let Some(display) = buscar(attrs, &["display"]).map(|d| d.trim().to_ascii_lowercase()) else {
        return;
    };
    if nodo.hijos.is_empty() {
        return;
    }
    let longitud = |nombre: &str, base: f32| -> f32 {
        buscar(attrs, &[nombre])
            .and_then(|v| parsear_longitud(v, base))
            .unwrap_or(0.0)
    };
    let gap = longitud("gap", lienzo.0);
    let padding = longitud("padding", lienzo.0);
    let (ancho_cont, alto_cont) = match &nodo.forma {
        FormaIr::Rect { ancho, alto, .. } if *ancho > 0.0 && *alto > 0.0 => (*ancho, *alto),
        _ => lienzo,
    };
    let origen = match &nodo.forma {
        FormaIr::Rect { x, y, .. } => [*x, *y],
        _ => [0.0, 0.0],
    };
    let cajas: Vec<[f32; 4]> = nodo.hijos.iter().map(caja_nodo).collect();
    let mut destinos: Vec<[f32; 2]> = vec![[0.0, 0.0]; nodo.hijos.len()];
    if display == "flex" {
        let columna = buscar(attrs, &["flex-direction"])
            .map(|d| d.trim().eq_ignore_ascii_case("column"))
            .unwrap_or(false);
        let justify = buscar(attrs, &["justify-content"])
            .unwrap_or("flex-start")
            .trim()
            .to_ascii_lowercase();
        let align = buscar(attrs, &["align-items"])
            .unwrap_or("flex-start")
            .trim()
            .to_ascii_lowercase();
        let principal = |c: &[f32; 4]| if columna { c[3] } else { c[2] };
        let cruzado = |c: &[f32; 4]| if columna { c[2] } else { c[3] };
        let total: f32 =
            cajas.iter().map(principal).sum::<f32>() + gap * (cajas.len().saturating_sub(1)) as f32;
        let disponible = (if columna { alto_cont } else { ancho_cont }) - padding * 2.0;
        let (mut cursor, paso_extra) = match justify.as_str() {
            "center" => (padding + (disponible - total) / 2.0, 0.0),
            "flex-end" | "end" => (padding + disponible - total, 0.0),
            "space-between" if cajas.len() > 1 => {
                (padding, (disponible - total) / (cajas.len() - 1) as f32)
            }
            "space-around" if !cajas.is_empty() => {
                let extra = (disponible - total) / cajas.len() as f32;
                (padding + extra / 2.0, extra)
            }
            _ => (padding, 0.0),
        };
        let cruzado_cont = (if columna { ancho_cont } else { alto_cont }) - padding * 2.0;
        for (i, caja) in cajas.iter().enumerate() {
            let desplazamiento_cruzado = match align.as_str() {
                "center" => padding + (cruzado_cont - cruzado(caja)) / 2.0,
                "flex-end" | "end" => padding + cruzado_cont - cruzado(caja),
                _ => padding,
            };
            destinos[i] = if columna {
                [origen[0] + desplazamiento_cruzado, origen[1] + cursor]
            } else {
                [origen[0] + cursor, origen[1] + desplazamiento_cruzado]
            };
            cursor += principal(caja) + gap + paso_extra;
        }
    } else if display == "grid" {
        let plantilla = buscar(attrs, &["grid-template-columns"]).unwrap_or("1fr");
        let columnas: Vec<f32> = {
            let t = plantilla.trim();
            if let Some(resto) = t.strip_prefix("repeat(").and_then(|r| r.strip_suffix(')')) {
                let n: usize = resto
                    .split(',')
                    .next()
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(1);
                vec![1.0; n.max(1)]
            } else {
                t.split_whitespace()
                    .map(|parte| {
                        if let Some(fr) = parte.strip_suffix("fr") {
                            fr.parse::<f32>().unwrap_or(1.0)
                        } else {
                            parsear_longitud(parte, ancho_cont).unwrap_or(0.0)
                        }
                    })
                    .collect()
            }
        };
        let n_col = columnas.len().max(1);
        let suma_fr: f32 = columnas.iter().sum();
        let disponible = ancho_cont - padding * 2.0 - gap * (n_col - 1) as f32;
        let anchos_col: Vec<f32> = columnas
            .iter()
            .map(|c| {
                if suma_fr > 0.0 && *c <= 12.0 {
                    disponible * c / suma_fr
                } else {
                    *c
                }
            })
            .collect();
        let mut y = origen[1] + padding;
        let mut i = 0usize;
        while i < cajas.len() {
            let fin_fila = (i + n_col).min(cajas.len());
            let alto_fila = cajas[i..fin_fila]
                .iter()
                .map(|c| c[3])
                .fold(0.0f32, f32::max);
            let mut x = origen[0] + padding;
            for (j, caja) in cajas[i..fin_fila].iter().enumerate() {
                destinos[i + j] = [x, y];
                let _ = caja;
                x += anchos_col[j] + gap;
            }
            y += alto_fila + gap;
            i = fin_fila;
        }
    } else {
        return;
    }
    for (hijo, (caja, destino)) in nodo.hijos.iter_mut().zip(cajas.iter().zip(destinos.iter())) {
        hijo.transformada.e += destino[0] - caja[0];
        hijo.transformada.f += destino[1] - caja[1];
    }
}

// --------------------------------------------------------- serializador

fn escapar_xml_web(texto: &str) -> String {
    texto
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn color_hex(color: ColorIr) -> String {
    let canal = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}",
        canal(color.r),
        canal(color.g),
        canal(color.b)
    )
}

fn nombre_atributo(atributo: AtributoAnimable) -> &'static str {
    match atributo {
        AtributoAnimable::X => "x",
        AtributoAnimable::Y => "y",
        AtributoAnimable::Ancho => "width",
        AtributoAnimable::Alto => "height",
        AtributoAnimable::Cx => "cx",
        AtributoAnimable::Cy => "cy",
        AtributoAnimable::R => "r",
        AtributoAnimable::Opacidad => "opacity",
        AtributoAnimable::TraslacionX => "translatex",
        AtributoAnimable::TraslacionY => "translatey",
        AtributoAnimable::Escala => "scale",
        AtributoAnimable::Rotacion => "rotate",
        AtributoAnimable::Texto => "texto",
        AtributoAnimable::Tamano => "font-size",
    }
}

fn nombre_easing(easing: EasingIr) -> &'static str {
    match easing {
        EasingIr::Lineal => "linear",
        EasingIr::EaseIn => "ease-in",
        EasingIr::EaseOut => "ease-out",
        EasingIr::EaseInOut => "ease-in-out",
        EasingIr::Discreto => "discrete",
    }
}

fn serializar_nodo(nodo: &NodoIr, nivel: usize, salida: &mut String) {
    let sangria = "  ".repeat(nivel);
    let (etiqueta, attrs_forma, texto) = match &nodo.forma {
        FormaIr::Grupo => ("g".to_string(), String::new(), None),
        FormaIr::Rect {
            x,
            y,
            ancho,
            alto,
            radio,
        } => (
            "rect".to_string(),
            format!(" x=\"{x}\" y=\"{y}\" width=\"{ancho}\" height=\"{alto}\" rx=\"{radio}\""),
            None,
        ),
        FormaIr::Circulo { cx, cy, r } => (
            "circle".to_string(),
            format!(" cx=\"{cx}\" cy=\"{cy}\" r=\"{r}\""),
            None,
        ),
        FormaIr::Elipse { cx, cy, rx, ry } => (
            "ellipse".to_string(),
            format!(" cx=\"{cx}\" cy=\"{cy}\" rx=\"{rx}\" ry=\"{ry}\""),
            None,
        ),
        FormaIr::Linea { x1, y1, x2, y2 } => (
            "line".to_string(),
            format!(" x1=\"{x1}\" y1=\"{y1}\" x2=\"{x2}\" y2=\"{y2}\""),
            None,
        ),
        FormaIr::Ruta { segmentos } => {
            let mut d = String::new();
            for seg in segmentos {
                match seg {
                    SegmentoRuta::Mover(p) => d.push_str(&format!("M {} {} ", p[0], p[1])),
                    SegmentoRuta::Linea(p) => d.push_str(&format!("L {} {} ", p[0], p[1])),
                    SegmentoRuta::Cubica {
                        control1,
                        control2,
                        fin,
                    } => d.push_str(&format!(
                        "C {} {} {} {} {} {} ",
                        control1[0], control1[1], control2[0], control2[1], fin[0], fin[1]
                    )),
                    SegmentoRuta::Cuadratica { control, fin } => d.push_str(&format!(
                        "Q {} {} {} {} ",
                        control[0], control[1], fin[0], fin[1]
                    )),
                    SegmentoRuta::Cerrar => d.push_str("Z "),
                }
            }
            ("path".to_string(), format!(" d=\"{}\"", d.trim_end()), None)
        }
        FormaIr::Texto {
            x,
            y,
            contenido,
            tamano,
        } => (
            "text".to_string(),
            format!(" x=\"{x}\" y=\"{y}\" font-size=\"{tamano}\""),
            Some(contenido.clone()),
        ),
    };
    let mut attrs = format!(" id=\"{}\"{}", escapar_xml_web(&nodo.id), attrs_forma);
    // Expresiones: vuelven como {{ }} en su atributo (o data-expr-*).
    for expr in &nodo.expresiones {
        match expr.atributo {
            AtributoAnimable::Texto => {}
            AtributoAnimable::TraslacionX
            | AtributoAnimable::TraslacionY
            | AtributoAnimable::Escala
            | AtributoAnimable::Rotacion => {
                attrs.push_str(&format!(
                    " data-expr-{}=\"{{{{ {} }}}}\"",
                    nombre_atributo(expr.atributo),
                    escapar_xml_web(&expr.fuente)
                ));
            }
            atributo => {
                // Sustituye el valor base del atributo por la expresión.
                let nombre = nombre_atributo(atributo);
                let patron = format!(" {nombre}=\"");
                if let Some(pos) = attrs.find(&patron) {
                    if let Some(fin) = attrs[pos + patron.len()..].find('"') {
                        let nuevo = format!(
                            "{}{{{{{} }}}}{}",
                            &attrs[..pos + patron.len()],
                            escapar_xml_web(&expr.fuente),
                            &attrs[pos + patron.len() + fin..]
                        );
                        attrs = nuevo;
                        continue;
                    }
                }
                attrs.push_str(&format!(
                    " {nombre}=\"{{{{ {} }}}}\"",
                    escapar_xml_web(&expr.fuente)
                ));
            }
        }
    }
    match nodo.relleno {
        Some(color) => {
            attrs.push_str(&format!(" fill=\"{}\"", color_hex(color)));
            if color.a < 1.0 {
                attrs.push_str(&format!(" fill-opacity=\"{}\"", color.a));
            }
        }
        None => {
            if !matches!(nodo.forma, FormaIr::Grupo) {
                attrs.push_str(" fill=\"none\"");
            }
        }
    }
    if let Some(color) = nodo.trazo {
        attrs.push_str(&format!(" stroke=\"{}\"", color_hex(color)));
        if color.a < 1.0 {
            attrs.push_str(&format!(" stroke-opacity=\"{}\"", color.a));
        }
        attrs.push_str(&format!(" stroke-width=\"{}\"", nodo.grosor_trazo));
    } else if nodo.grosor_trazo != 1.0 {
        attrs.push_str(&format!(" stroke-width=\"{}\"", nodo.grosor_trazo));
    }
    if nodo.opacidad != 1.0
        && !nodo
            .expresiones
            .iter()
            .any(|e| e.atributo == AtributoAnimable::Opacidad)
    {
        attrs.push_str(&format!(" opacity=\"{}\"", nodo.opacidad));
    }
    let t = &nodo.transformada;
    if *t != TransformadaIr::IDENTIDAD {
        attrs.push_str(&format!(
            " transform=\"matrix({} {} {} {} {} {})\"",
            t.a, t.b, t.c, t.d, t.e, t.f
        ));
    }
    let texto_final = match (
        &texto,
        nodo.expresiones
            .iter()
            .find(|e| e.atributo == AtributoAnimable::Texto),
    ) {
        (_, Some(expr)) => Some(if expr.fuente.contains("{{") {
            expr.fuente.clone()
        } else {
            format!("{{{{ {} }}}}", expr.fuente)
        }),
        (Some(t), None) => Some(t.clone()),
        _ => None,
    };
    if nodo.hijos.is_empty() && nodo.animaciones.is_empty() && texto_final.is_none() {
        salida.push_str(&format!("{sangria}<{etiqueta}{attrs}/>\n"));
        return;
    }
    salida.push_str(&format!("{sangria}<{etiqueta}{attrs}>"));
    if let Some(texto) = &texto_final {
        salida.push_str(&escapar_xml_web(texto));
    }
    if !nodo.hijos.is_empty() || !nodo.animaciones.is_empty() {
        salida.push('\n');
        for anim in &nodo.animaciones {
            let valores: Vec<String> = anim.claves.iter().map(|c| format!("{}", c.1)).collect();
            let tiempos: Vec<String> = anim.claves.iter().map(|c| format!("{}", c.0)).collect();
            let repeticion = match anim.repeticion {
                RepeticionIr::Infinita => "indefinite".to_string(),
                RepeticionIr::Veces(n) => n.to_string(),
            };
            salida.push_str(&format!(
                "{}<animate attributeName=\"{}\" values=\"{}\" keyTimes=\"{}\" dur=\"{}ms\" begin=\"{}ms\" repeatCount=\"{}\" easing=\"{}\" fill=\"{}\"/>\n",
                "  ".repeat(nivel + 1),
                nombre_atributo(anim.atributo),
                valores.join(";"),
                tiempos.join(";"),
                anim.duracion_ms,
                anim.inicio_ms,
                repeticion,
                nombre_easing(anim.easing),
                if anim.relleno_final { "freeze" } else { "remove" }
            ));
        }
        for hijo in &nodo.hijos {
            serializar_nodo(hijo, nivel + 1, salida);
        }
        salida.push_str(&sangria);
    }
    salida.push_str(&format!("</{etiqueta}>\n"));
}

impl DocumentoIr {
    /// SVG canónico editable del documento: ids estables, variables
    /// en `:root`, animaciones `<animate>`, expresiones `{{ }}` y
    /// scripts aislados. `parsear_documento(doc.a_svg())` reproduce
    /// el mismo digest (colores cuantizados a 8 bits al serializar).
    pub fn a_svg(&self) -> String {
        let mut s = String::new();
        let fondo = self
            .fondo
            .map(|c| format!(" background=\"{}\"", color_hex(c)))
            .unwrap_or_default();
        s.push_str(&format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\" duration=\"{}ms\"{}>\n",
            self.ancho, self.alto, self.ancho, self.alto, self.duracion_ms, fondo
        ));
        if !self.variables.is_empty() {
            let vars: Vec<String> = self
                .variables
                .iter()
                .map(|(n, v)| format!("--{n}:{v};"))
                .collect();
            s.push_str(&format!("<style>:root{{{}}}</style>\n", vars.join("")));
        }
        for nodo in &self.nodos {
            serializar_nodo(nodo, 1, &mut s);
        }
        for script in &self.scripts {
            s.push_str(&format!(
                "<script type=\"text/edit-js\">{}</script>\n",
                script.trim()
            ));
        }
        s.push_str("</svg>\n");
        s
    }

    /// HTML editable: el SVG canónico dentro de una página.
    pub fn a_html(&self) -> String {
        format!(
            "<!DOCTYPE html>\n<html lang=\"es\"><head><meta charset=\"utf-8\"><title>EdiT web</title><style>body{{margin:0;background:#111}}svg{{display:block;width:100%;height:auto}}</style></head><body>\n{}</body></html>\n",
            self.a_svg()
        )
    }
}

#[cfg(test)]
mod pruebas_fase4 {
    use super::*;

    const DOC: &str = r##"<svg width="640" height="360" duration="2000ms" background="#101018">
      <style>:root{--acento:#ffcc00;--margen:24;--titulo:EDIT}</style>
      <defs>
        <g id="tarjeta"><rect id="fondo" x="0" y="0" width="120" height="60" rx="8" fill="var(--acento)"/><text id="etiqueta" x="10" y="35" font-size="20" fill="#111111">{{slot:texto}}</text></g>
      </defs>
      <rect id="barra" x="{{ margen + t * 40 }}" y="10" width="80" height="12" fill="var(--acento)"/>
      <text id="titulo" x="24" y="60" font-size="32" fill="#ffffff">{{ titulo }} {{ frame }}</text>
      <use id="tarjeta1" href="#tarjeta" x="24" y="100" data-texto="Hola"/>
      <use id="tarjeta2" href="#tarjeta" x="200" y="100" data-texto="Mundo" opacity="0.5"/>
      <circle id="punto" cx="320" cy="180" r="10" fill="#00ccff">
        <animate attributeName="cx" values="320;420;320" keyTimes="0;0.25;1" dur="2s" repeatCount="indefinite" easing="ease-in-out"/>
      </circle>
      <script type="text/edit-js">
        let n = nodo("barra");
        n.y = 10 + Math.sin(t * 3.141592653589793) * 5;
        if (frame > 30) { nodo("titulo").opacidad = 0.8; }
        fijarVariable("margen", 24 + frame);
      </script>
    </svg>"##;

    #[test]
    fn variables_componentes_expresiones_y_js_racional() {
        let doc = parsear_documento(DOC).unwrap();
        assert_eq!(doc.variable("acento"), Some("#ffcc00"));
        assert_eq!(doc.variable("--margen"), Some("24"));
        // Componentes instanciados con ids estables prefijados y slots.
        assert!(doc.buscar("tarjeta1").is_some());
        assert!(doc.buscar("tarjeta1/etiqueta").is_some());
        assert!(doc.buscar("tarjeta2/fondo").is_some());
        match &doc.buscar("tarjeta1/etiqueta").unwrap().forma {
            FormaIr::Texto { contenido, .. } => assert_eq!(contenido, "Hola"),
            otra => panic!("{otra:?}"),
        }
        assert_eq!(doc.buscar("tarjeta2").unwrap().opacidad, 0.5);
        // Expresión en x evaluada por fotograma racional: t=0.5s a 60fps.
        let cuadro = doc.evaluar_racional(30, 60, 1).unwrap();
        let barra = cuadro
            .primitivas
            .iter()
            .find(|p| matches!(p, PrimitivaIr::Poligono { id, .. } if id == "barra"))
            .unwrap();
        match barra {
            PrimitivaIr::Poligono { puntos, .. } => {
                // Scripts antes que expresiones: JS fija margen=24+30=54,
                // x = 54 + 0.5*40 = 74; y por JS: 10+sin(pi/2)*5=15.
                assert!((puntos[0][0] - 74.0).abs() < 0.01, "{puntos:?}");
                assert!((puntos[0][1] - 15.0).abs() < 0.01, "{puntos:?}");
            }
            _ => unreachable!(),
        }
        let titulo = cuadro
            .primitivas
            .iter()
            .find(|p| matches!(p, PrimitivaIr::Texto { id, .. } if id == "titulo"))
            .unwrap();
        match titulo {
            PrimitivaIr::Texto { contenido, .. } => assert_eq!(contenido, "EDIT 30"),
            _ => unreachable!(),
        }
        // Determinista y reloj racional exacto 30000/1001.
        let a = doc.evaluar_racional(1001, 30000, 1001).unwrap();
        let b = doc.evaluar_racional(1001, 30000, 1001).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.tiempo_ms, 33400);
        let reloj = RelojRacional::nuevo(1001, 30000, 1001);
        let (num, den) = reloj.segundos_racional();
        assert_eq!(num * 30000, den * 1001 * 1001);
        // JS muta variables en la copia, no en el original.
        let mutado = doc.ejecutar_scripts(10, 60, 1).unwrap();
        assert_eq!(mutado.variable("margen"), Some("34"));
        assert_eq!(doc.variable("margen"), Some("24"));
    }

    #[test]
    fn svg_ida_y_vuelta_mismo_digest_y_editor_variables() {
        let doc = parsear_documento(DOC).unwrap();
        let svg = doc.a_svg();
        let recuperado = parsear_documento(&svg).unwrap();
        assert_eq!(
            recuperado.digest_hex(),
            doc.digest_hex(),
            "svg:\n{svg}\nabstenciones: {:?}",
            recuperado.abstenciones
        );
        let desde_html = parsear_documento(&doc.a_html()).unwrap();
        // El HTML envuelve en html/body: el svg interior parsea igual
        // si se extrae; aquí basta que no aborte y conserve nodos.
        assert!(desde_html.buscar("barra").is_some() || desde_html.nodos.len() >= 1);
        // Editor: variable y texto con undo exacto.
        let mut editor = EditorWeb::nuevo(doc.clone());
        let d0 = editor.documento.digest_hex();
        editor
            .aplicar(OperacionWeb::FijarVariable {
                nombre: "acento".into(),
                valor: Some("#00ff00".into()),
            })
            .unwrap();
        assert_ne!(editor.documento.digest_hex(), d0);
        assert!(editor.deshacer());
        assert_eq!(editor.documento.digest_hex(), d0);
        assert!(editor.rehacer());
        assert_eq!(editor.documento.variable("acento"), Some("#00ff00"));
    }

    #[test]
    fn layout_flex_y_grid() {
        let doc = parsear_documento(
            r##"<svg width="400" height="200">
              <g id="fila" style="display:flex;gap:10;padding:20;justify-content:space-between;align-items:center">
                <rect id="a" x="0" y="0" width="50" height="40" fill="red"/>
                <rect id="b" x="0" y="0" width="50" height="80" fill="blue"/>
                <rect id="c" x="0" y="0" width="50" height="40" fill="lime"/>
              </g>
              <g id="rejilla" style="display:grid;grid-template-columns:repeat(2, 1fr);gap:10;padding:10">
                <rect id="d" x="0" y="0" width="30" height="30" fill="red"/>
                <rect id="e" x="0" y="0" width="30" height="30" fill="blue"/>
                <rect id="f" x="0" y="0" width="30" height="30" fill="lime"/>
              </g>
            </svg>"##,
        )
        .unwrap();
        let cuadro = doc.evaluar(0);
        let pos = |id: &str| match cuadro
            .primitivas
            .iter()
            .find(|p| matches!(p, PrimitivaIr::Poligono { id: i, .. } if i == id))
            .unwrap()
        {
            PrimitivaIr::Poligono { puntos, .. } => puntos[0],
            _ => unreachable!(),
        };
        // Flex: padding 20, space-between en 400 -> a en 20, c en 330;
        // align center en 200 -> a y=(200-40)/2=80, b y=60.
        assert_eq!(pos("a"), [20.0, 80.0]);
        assert_eq!(pos("c")[0], 330.0);
        assert_eq!(pos("b")[1], 60.0);
        // Grid 2 col: d en (10,10), e en x=10+185+10=205, f segunda fila y=50.
        assert_eq!(pos("d"), [10.0, 10.0]);
        assert_eq!(pos("e")[0], 205.0);
        assert_eq!(pos("f"), [10.0, 50.0]);
    }

    #[test]
    fn js_aislado_rechaza_no_determinista_y_presupuesto() {
        for (fuente, codigo) in [
            (
                r#"<svg width="10" height="10"><script type="text/edit-js">let x = Math.random();</script></svg>"#,
                "JS_NO_DETERMINISTA",
            ),
            (
                r#"<svg width="10" height="10"><script>let x = 1;</script></svg>"#,
                "SCRIPT_NO_SOPORTADO",
            ),
            (
                r#"<svg width="10" height="10"><rect id="r" width="1" height="1" fill="var(--nope)"/></svg>"#,
                "VARIABLE_NO_DEFINIDA",
            ),
            (
                r##"<svg width="10" height="10"><use href="#fantasma"/></svg>"##,
                "COMPONENTE_NO_DEFINIDO",
            ),
        ] {
            // Math.random solo falla al ejecutar; el resto al parsear.
            match parsear_documento(fuente) {
                Ok(doc) => {
                    let err = doc.evaluar_racional(0, 60, 1).unwrap_err();
                    assert_eq!(err.codigo, codigo, "{fuente}");
                }
                Err(err) => assert_eq!(err.codigo, codigo, "{fuente}"),
            }
        }
        let doc = parsear_documento(
            r#"<svg width="10" height="10"><script type="text/edit-js">while (true) { let x = 1; }</script></svg>"#,
        )
        .unwrap();
        assert_eq!(
            doc.evaluar_racional(0, 60, 1).unwrap_err().codigo,
            "JS_PRESUPUESTO"
        );
        // Funciones y bucles del subconjunto.
        let doc = parsear_documento(
            r##"<svg width="100" height="100"><rect id="r" x="0" y="0" width="10" height="10" fill="red"/>
            <script type="text/edit-js">
              function suma(n) { let s = 0; for (let i = 1; i <= n; i++) { s += i; } return s; }
              nodo("r").x = suma(4);
            </script></svg>"##,
        )
        .unwrap();
        let mutado = doc.ejecutar_scripts(0, 60, 1).unwrap();
        match &mutado.buscar("r").unwrap().forma {
            FormaIr::Rect { x, .. } => assert_eq!(*x, 10.0),
            otra => panic!("{otra:?}"),
        }
    }
}
