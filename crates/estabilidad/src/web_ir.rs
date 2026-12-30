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

    /// Aplica las animaciones que mandan en `t_ms` sobre una copia.
    fn evaluado_en(&self, t_ms: u64) -> NodoIr {
        let mut nodo = self.clone();
        for anim in &self.animaciones {
            if let Some(valor) = anim.valor_en(t_ms) {
                nodo.aplicar_valor(anim.atributo, valor);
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
        for nodo in &self.nodos {
            evaluar_nodo(nodo, t_ms, TransformadaIr::IDENTIDAD, 1.0, &mut primitivas);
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
    mezcla(&[0xfe]);
    for hijo in &nodo.hijos {
        digest_nodo(mezcla, hijo);
    }
    mezcla(&[0xfd]);
}

fn evaluar_nodo(
    nodo: &NodoIr,
    t_ms: u64,
    padre: TransformadaIr,
    opacidad_padre: f32,
    salida: &mut Vec<PrimitivaIr>,
) {
    let evaluado = nodo.evaluado_en(t_ms);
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
        evaluar_nodo(hijo, t_ms, mundo, opacidad, salida);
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

#[derive(Debug)]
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
        } else {
            return Err(abst(
                "CSS_NO_SOPORTADO",
                format!(
                    "regla CSS fuera del subconjunto (@keyframes/.clase): {:.40}…",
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
];

fn revisar_seguridad(crudo: &NodoCrudo) -> Result<(), AbstencionWeb> {
    if crudo.etiqueta == "script" {
        return Err(abst(
            "SCRIPT_NO_SOPORTADO",
            "el motor web es declarativo: <script> no se ejecuta ni se ignora en silencio",
            crudo.posicion,
        ));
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
        if n == "href" || n == "src" || n == "xlink:href" {
            return Err(abst(
                "RECURSO_EXTERNO",
                format!("{n}={valor:?}: el motor web no carga recursos externos"),
                crudo.posicion,
            ));
        }
        let v = valor.to_ascii_lowercase();
        if v.contains("url(") || v.contains("javascript:") {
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
        let n = valores.len();
        valores
            .into_iter()
            .enumerate()
            .map(|(i, v)| (i as f32 / (n - 1) as f32, v))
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
                ctx.abstenciones.push(abst(
                    "CSS_PROPIEDAD_NO_SOPORTADA",
                    format!(".{clase} {{ {clave}: … }} fuera del subconjunto"),
                    crudo.posicion,
                ));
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

fn convertir_nodo(crudo: &NodoCrudo, ctx: &mut Contexto) -> Result<Option<NodoIr>, AbstencionWeb> {
    let etiqueta = crudo.etiqueta.as_str();
    if etiqueta == "style" || etiqueta == "animate" || etiqueta == "animatetransform" {
        return Ok(None);
    }
    let attrs = presentacion(crudo);
    for (nombre, _) in &attrs {
        if !ATRIBUTOS_CONOCIDOS.contains(&nombre.to_ascii_lowercase().as_str()) {
            ctx.abstenciones.push(abst(
                "ATRIBUTO_NO_SOPORTADO",
                format!("<{etiqueta} {nombre}=…> fuera del subconjunto, omitido"),
                crudo.posicion,
            ));
        }
    }
    let (ancho_lienzo, alto_lienzo) = (ctx.ancho, ctx.alto);
    let forma = match etiqueta {
        "g" | "section" | "main" | "article" => FormaIr::Grupo,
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
        "text" | "span" | "p" | "h1" | "h2" | "h3" => FormaIr::Texto {
            x: longitud_attr(&attrs, &["x", "left"], ancho_lienzo, 0.0, crudo)?,
            y: longitud_attr(&attrs, &["y", "top"], alto_lienzo, 0.0, crudo)?,
            contenido: crudo.texto.trim().to_string(),
            tamano: longitud_attr(&attrs, &["font-size"], alto_lienzo, 16.0, crudo)?,
        },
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

fn recoger_estilos(crudo: &NodoCrudo, estilos: &mut EstilosCss) -> Result<(), AbstencionWeb> {
    if crudo.etiqueta == "style" {
        let parsed = parsear_css(&crudo.texto, crudo.posicion)?;
        estilos.keyframes.extend(parsed.keyframes);
        estilos.clases.extend(parsed.clases);
    }
    for hijo in &crudo.hijos {
        recoger_estilos(hijo, estilos)?;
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

    let attrs = presentacion(&raiz);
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

    let mut estilos = EstilosCss::default();
    recoger_estilos(&raiz, &mut estilos)?;
    let mut ctx = Contexto {
        ancho,
        alto,
        estilos,
        abstenciones: Vec::new(),
        contador_ids: 0,
        ids_vistos: Vec::new(),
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
              <rect id="r" width="10" height="10" data-invento="3"/>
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
