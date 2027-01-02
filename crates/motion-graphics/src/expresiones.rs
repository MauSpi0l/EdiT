//! Motor de expresiones matemáticas sobre un grafo de propiedades.
//!
//! Hasta ahora una propiedad de Motion solo podía ser constante o claves
//! Bézier ([`Scalar`]), y las expresiones importadas de `.aep` se
//! abstenían nombradas («sin motor de expresiones AE»). Este módulo es
//! ese motor, determinista y sin IA: una expresión es texto aritmético
//! evaluado en función del tiempo y de otras propiedades del grafo.
//!
//! Lenguaje (todo numérico, `f64`):
//! - Literales (`2`, `0.5`, `1e-3`), constantes `pi`, `tau`, `e`.
//! - `tiempo`: cuadro local de evaluación. `valor`: valor base propio
//!   (el de sus claves) en ese tiempo, como el `value` de After Effects.
//! - Referencias a otras propiedades por nombre, con puntos incluidos
//!   (`titulo.x`, `camara.rotacion`). Referenciarse a sí mismo por
//!   nombre es un ciclo; para el valor propio está `valor`.
//! - Operadores `+ - * / % ^` (potencia asociativa a la derecha,
//!   `-2^2 = -4`) y menos unario; paréntesis.
//! - Funciones: `sin cos tan asin acos atan atan2 sqrt abs exp ln
//!   log10 piso techo redondea signo minimo maximo limita interpola
//!   suaviza oscila`. `limita(x, bajo, alto)`, `interpola(a, b, f)`,
//!   `suaviza(borde0, borde1, x)` (smoothstep) y
//!   `oscila(frecuencia, amplitud, semilla)`: ruido de valor suave y
//!   determinista en el tiempo (el `wiggle` clásico), acotado por
//!   `|amplitud|`, misma semilla ⇒ mismo movimiento en revisión y
//!   entrega.
//!
//! Seguridad: fuente, nodos y profundidad acotados; errores nombrados
//! con posición, sin pánicos; cualquier resultado intermedio no finito
//! (división por cero, `sqrt` de negativo…) es error, nunca un valor
//! silencioso. El grafo detecta ciclos y nombra el camino completo.
//!
//! Integración con la escena existente sin tocar su formato:
//! [`GrafoPropiedades::hornear`] muestrea una propiedad en cada cuadro
//! y devuelve un [`Scalar`] de claves que la escena ya sabe rasterizar;
//! en cuadros enteros el valor horneado es exacto, entre cuadros es la
//! interpolación lineal de claves (declarado, no oculto).

use crate::{Key, Scalar};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Límites duros del lenguaje: una expresión de editor, no un programa.
pub const MAX_FUENTE: usize = 4096;
pub const MAX_NODOS: usize = 512;
pub const MAX_PROFUNDIDAD: usize = 64;
pub const MAX_PROPIEDADES: usize = 1024;
/// Claves que admite `Scalar::valid` en una escena; hornear no lo supera.
pub const MAX_CUADROS_HORNEADOS: u64 = 4096;

#[derive(Clone, Debug, PartialEq)]
pub enum ErrorExpresion {
    Sintaxis {
        posicion: usize,
        mensaje: String,
    },
    ReferenciaDesconocida(String),
    /// Camino completo del ciclo, con el nombre repetido al final.
    Ciclo(Vec<String>),
    /// Resultado intermedio o final no finito (div/0, sqrt<0, overflow).
    NoFinito(String),
    /// Argumento fuera de dominio (p. ej. `limita` con bajo > alto).
    Dominio(String),
    Limite(String),
}

impl fmt::Display for ErrorExpresion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sintaxis { posicion, mensaje } => {
                write!(
                    f,
                    "expresión: sintaxis en el carácter {posicion}: {mensaje}"
                )
            }
            Self::ReferenciaDesconocida(n) => {
                write!(f, "expresión: propiedad desconocida «{n}»")
            }
            Self::Ciclo(camino) => {
                write!(f, "expresión: ciclo de propiedades {}", camino.join(" → "))
            }
            Self::NoFinito(que) => write!(f, "expresión: resultado no finito en {que}"),
            Self::Dominio(que) => write!(f, "expresión: fuera de dominio: {que}"),
            Self::Limite(que) => write!(f, "expresión: límite superado: {que}"),
        }
    }
}
impl std::error::Error for ErrorExpresion {}

type Resultado<T> = Result<T, ErrorExpresion>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Suma,
    Resta,
    Producto,
    Division,
    Modulo,
    Potencia,
}

impl Op {
    fn nombre(self) -> &'static str {
        match self {
            Self::Suma => "suma",
            Self::Resta => "resta",
            Self::Producto => "producto",
            Self::Division => "división",
            Self::Modulo => "módulo",
            Self::Potencia => "potencia",
        }
    }
    fn aplicar(self, a: f64, b: f64) -> f64 {
        match self {
            Self::Suma => a + b,
            Self::Resta => a - b,
            Self::Producto => a * b,
            Self::Division => a / b,
            Self::Modulo => a % b,
            Self::Potencia => a.powf(b),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Funcion {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Sqrt,
    Abs,
    Exp,
    Ln,
    Log10,
    Piso,
    Techo,
    Redondea,
    Signo,
    Minimo,
    Maximo,
    Limita,
    Interpola,
    Suaviza,
    Oscila,
}

impl Funcion {
    fn desde_nombre(nombre: &str) -> Option<(Self, usize, usize)> {
        // (función, argumentos mínimos, máximos)
        Some(match nombre {
            "sin" => (Self::Sin, 1, 1),
            "cos" => (Self::Cos, 1, 1),
            "tan" => (Self::Tan, 1, 1),
            "asin" => (Self::Asin, 1, 1),
            "acos" => (Self::Acos, 1, 1),
            "atan" => (Self::Atan, 1, 1),
            "atan2" => (Self::Atan2, 2, 2),
            "sqrt" => (Self::Sqrt, 1, 1),
            "abs" => (Self::Abs, 1, 1),
            "exp" => (Self::Exp, 1, 1),
            "ln" => (Self::Ln, 1, 1),
            "log10" => (Self::Log10, 1, 1),
            "piso" => (Self::Piso, 1, 1),
            "techo" => (Self::Techo, 1, 1),
            "redondea" => (Self::Redondea, 1, 1),
            "signo" => (Self::Signo, 1, 1),
            "minimo" => (Self::Minimo, 2, 8),
            "maximo" => (Self::Maximo, 2, 8),
            "limita" => (Self::Limita, 3, 3),
            "interpola" => (Self::Interpola, 3, 3),
            "suaviza" => (Self::Suaviza, 3, 3),
            "oscila" => (Self::Oscila, 3, 3),
            _ => return None,
        })
    }
    fn nombre(self) -> &'static str {
        match self {
            Self::Sin => "sin",
            Self::Cos => "cos",
            Self::Tan => "tan",
            Self::Asin => "asin",
            Self::Acos => "acos",
            Self::Atan => "atan",
            Self::Atan2 => "atan2",
            Self::Sqrt => "sqrt",
            Self::Abs => "abs",
            Self::Exp => "exp",
            Self::Ln => "ln",
            Self::Log10 => "log10",
            Self::Piso => "piso",
            Self::Techo => "techo",
            Self::Redondea => "redondea",
            Self::Signo => "signo",
            Self::Minimo => "minimo",
            Self::Maximo => "maximo",
            Self::Limita => "limita",
            Self::Interpola => "interpola",
            Self::Suaviza => "suaviza",
            Self::Oscila => "oscila",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Nodo {
    Numero(f64),
    Tiempo,
    Valor,
    Referencia(String),
    Neg(Box<Nodo>),
    Bin(Op, Box<Nodo>, Box<Nodo>),
    Llamada(Funcion, Vec<Nodo>),
}

/// Expresión ya analizada: se analiza una vez y se evalúa por cuadro.
#[derive(Clone, Debug, PartialEq)]
pub struct Expresion {
    raiz: Nodo,
    referencias: BTreeSet<String>,
}

struct Analizador<'a> {
    fuente: &'a [u8],
    pos: usize,
    nodos: usize,
    referencias: BTreeSet<String>,
}

impl<'a> Analizador<'a> {
    fn error<T>(&self, mensaje: &str) -> Resultado<T> {
        Err(ErrorExpresion::Sintaxis {
            posicion: self.pos,
            mensaje: mensaje.into(),
        })
    }
    fn nodo(&mut self) -> Resultado<()> {
        self.nodos += 1;
        if self.nodos > MAX_NODOS {
            return Err(ErrorExpresion::Limite(format!("más de {MAX_NODOS} nodos")));
        }
        Ok(())
    }
    fn saltar_espacios(&mut self) {
        while self.pos < self.fuente.len() && self.fuente[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }
    fn mirar(&mut self) -> Option<u8> {
        self.saltar_espacios();
        self.fuente.get(self.pos).copied()
    }
    fn consumir(&mut self, b: u8) -> bool {
        if self.mirar() == Some(b) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expresion(&mut self, profundidad: usize) -> Resultado<Nodo> {
        if profundidad > MAX_PROFUNDIDAD {
            return Err(ErrorExpresion::Limite(format!(
                "anidamiento mayor que {MAX_PROFUNDIDAD}"
            )));
        }
        let mut izquierda = self.termino(profundidad)?;
        loop {
            let op = if self.consumir(b'+') {
                Op::Suma
            } else if self.consumir(b'-') {
                Op::Resta
            } else {
                return Ok(izquierda);
            };
            let derecha = self.termino(profundidad)?;
            self.nodo()?;
            izquierda = Nodo::Bin(op, Box::new(izquierda), Box::new(derecha));
        }
    }

    fn termino(&mut self, profundidad: usize) -> Resultado<Nodo> {
        let mut izquierda = self.unario(profundidad)?;
        loop {
            let op = if self.consumir(b'*') {
                Op::Producto
            } else if self.consumir(b'/') {
                Op::Division
            } else if self.consumir(b'%') {
                Op::Modulo
            } else {
                return Ok(izquierda);
            };
            let derecha = self.unario(profundidad)?;
            self.nodo()?;
            izquierda = Nodo::Bin(op, Box::new(izquierda), Box::new(derecha));
        }
    }

    fn unario(&mut self, profundidad: usize) -> Resultado<Nodo> {
        if profundidad > MAX_PROFUNDIDAD {
            return Err(ErrorExpresion::Limite(format!(
                "anidamiento mayor que {MAX_PROFUNDIDAD}"
            )));
        }
        if self.consumir(b'-') {
            let dentro = self.unario(profundidad + 1)?;
            self.nodo()?;
            return Ok(Nodo::Neg(Box::new(dentro)));
        }
        if self.consumir(b'+') {
            return self.unario(profundidad + 1);
        }
        self.potencia(profundidad)
    }

    fn potencia(&mut self, profundidad: usize) -> Resultado<Nodo> {
        let base = self.primario(profundidad)?;
        if self.consumir(b'^') {
            // Asociativa a la derecha; el exponente admite signo (2^-3).
            let exponente = self.unario(profundidad + 1)?;
            self.nodo()?;
            return Ok(Nodo::Bin(Op::Potencia, Box::new(base), Box::new(exponente)));
        }
        Ok(base)
    }

    fn primario(&mut self, profundidad: usize) -> Resultado<Nodo> {
        self.nodo()?;
        match self.mirar() {
            None => self.error("fin inesperado de la expresión"),
            Some(b'(') => {
                self.pos += 1;
                let dentro = self.expresion(profundidad + 1)?;
                if !self.consumir(b')') {
                    return self.error("falta «)»");
                }
                Ok(dentro)
            }
            Some(b) if b.is_ascii_digit() || b == b'.' => self.numero(),
            Some(b) if b.is_ascii_alphabetic() || b == b'_' => self.nombre(profundidad),
            Some(_) => self.error("carácter no válido"),
        }
    }

    fn numero(&mut self) -> Resultado<Nodo> {
        let inicio = self.pos;
        let mut vio_digito = false;
        while self.pos < self.fuente.len() && self.fuente[self.pos].is_ascii_digit() {
            self.pos += 1;
            vio_digito = true;
        }
        // Punto decimal solo si sigue un dígito: «1.x» no es un número.
        if self.pos + 1 < self.fuente.len()
            && self.fuente[self.pos] == b'.'
            && self.fuente[self.pos + 1].is_ascii_digit()
        {
            self.pos += 1;
            while self.pos < self.fuente.len() && self.fuente[self.pos].is_ascii_digit() {
                self.pos += 1;
                vio_digito = true;
            }
        }
        if !vio_digito {
            return self.error("número sin dígitos");
        }
        if self.pos < self.fuente.len() && matches!(self.fuente[self.pos], b'e' | b'E') {
            let mut fin = self.pos + 1;
            if fin < self.fuente.len() && matches!(self.fuente[fin], b'+' | b'-') {
                fin += 1;
            }
            if fin < self.fuente.len() && self.fuente[fin].is_ascii_digit() {
                self.pos = fin;
                while self.pos < self.fuente.len() && self.fuente[self.pos].is_ascii_digit() {
                    self.pos += 1;
                }
            }
        }
        let texto = std::str::from_utf8(&self.fuente[inicio..self.pos]).map_err(|_| {
            ErrorExpresion::Sintaxis {
                posicion: inicio,
                mensaje: "número no válido".into(),
            }
        })?;
        match texto.parse::<f64>() {
            Ok(v) if v.is_finite() => Ok(Nodo::Numero(v)),
            _ => Err(ErrorExpresion::Sintaxis {
                posicion: inicio,
                mensaje: format!("número fuera de rango «{texto}»"),
            }),
        }
    }

    fn nombre(&mut self, profundidad: usize) -> Resultado<Nodo> {
        let inicio = self.pos;
        while self.pos < self.fuente.len() {
            let b = self.fuente[self.pos];
            if b.is_ascii_alphanumeric() || b == b'_' || b == b'.' {
                self.pos += 1;
            } else {
                break;
            }
        }
        let nombre = std::str::from_utf8(&self.fuente[inicio..self.pos])
            .unwrap_or("")
            .to_string();
        if nombre.ends_with('.') || nombre.contains("..") {
            return Err(ErrorExpresion::Sintaxis {
                posicion: inicio,
                mensaje: format!("nombre de propiedad mal formado «{nombre}»"),
            });
        }
        if self.mirar() == Some(b'(') {
            let Some((funcion, min, max)) = Funcion::desde_nombre(&nombre) else {
                return Err(ErrorExpresion::Sintaxis {
                    posicion: inicio,
                    mensaje: format!("función desconocida «{nombre}»"),
                });
            };
            self.pos += 1; // «(»
            let mut args = Vec::new();
            if !self.consumir(b')') {
                loop {
                    args.push(self.expresion(profundidad + 1)?);
                    if self.consumir(b',') {
                        continue;
                    }
                    if self.consumir(b')') {
                        break;
                    }
                    return self.error("se esperaba «,» o «)» en la llamada");
                }
            }
            if args.len() < min || args.len() > max {
                return Err(ErrorExpresion::Sintaxis {
                    posicion: inicio,
                    mensaje: format!(
                        "«{}» espera {min}..={max} argumentos y recibió {}",
                        funcion.nombre(),
                        args.len()
                    ),
                });
            }
            return Ok(Nodo::Llamada(funcion, args));
        }
        Ok(match nombre.as_str() {
            "tiempo" => Nodo::Tiempo,
            "valor" => Nodo::Valor,
            "pi" => Nodo::Numero(std::f64::consts::PI),
            "tau" => Nodo::Numero(std::f64::consts::TAU),
            "e" => Nodo::Numero(std::f64::consts::E),
            _ => {
                self.referencias.insert(nombre.clone());
                Nodo::Referencia(nombre)
            }
        })
    }
}

impl Expresion {
    pub fn analizar(fuente: &str) -> Resultado<Self> {
        if fuente.len() > MAX_FUENTE {
            return Err(ErrorExpresion::Limite(format!(
                "fuente de más de {MAX_FUENTE} bytes"
            )));
        }
        if !fuente.is_ascii() {
            return Err(ErrorExpresion::Sintaxis {
                posicion: fuente.bytes().position(|b| !b.is_ascii()).unwrap_or(0),
                mensaje: "solo se admite texto ASCII en expresiones".into(),
            });
        }
        let mut analizador = Analizador {
            fuente: fuente.as_bytes(),
            pos: 0,
            nodos: 0,
            referencias: BTreeSet::new(),
        };
        let raiz = analizador.expresion(0)?;
        if analizador.mirar().is_some() {
            return analizador.error("sobra texto tras la expresión");
        }
        Ok(Self {
            raiz,
            referencias: analizador.referencias,
        })
    }

    /// Propiedades de las que depende, en orden estable.
    pub fn referencias(&self) -> &BTreeSet<String> {
        &self.referencias
    }

    /// Evalúa con un resolvedor de referencias (el grafo aporta el suyo
    /// con detección de ciclos y memoización).
    pub fn evaluar(
        &self,
        tiempo: f64,
        valor: f64,
        resolver: &dyn Fn(&str) -> Resultado<f64>,
    ) -> Resultado<f64> {
        if !tiempo.is_finite() || !valor.is_finite() {
            return Err(ErrorExpresion::NoFinito("tiempo/valor de entrada".into()));
        }
        evaluar_nodo(&self.raiz, tiempo, valor, resolver)
    }
}

fn finito(v: f64, que: &str) -> Resultado<f64> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(ErrorExpresion::NoFinito(que.into()))
    }
}

fn evaluar_nodo(
    nodo: &Nodo,
    tiempo: f64,
    valor: f64,
    resolver: &dyn Fn(&str) -> Resultado<f64>,
) -> Resultado<f64> {
    match nodo {
        Nodo::Numero(v) => Ok(*v),
        Nodo::Tiempo => Ok(tiempo),
        Nodo::Valor => Ok(valor),
        Nodo::Referencia(nombre) => finito(resolver(nombre)?, &format!("referencia «{nombre}»")),
        Nodo::Neg(dentro) => Ok(-evaluar_nodo(dentro, tiempo, valor, resolver)?),
        Nodo::Bin(op, a, b) => {
            let a = evaluar_nodo(a, tiempo, valor, resolver)?;
            let b = evaluar_nodo(b, tiempo, valor, resolver)?;
            finito(op.aplicar(a, b), op.nombre())
        }
        Nodo::Llamada(funcion, args) => {
            let mut valores = Vec::with_capacity(args.len());
            for arg in args {
                valores.push(evaluar_nodo(arg, tiempo, valor, resolver)?);
            }
            aplicar_funcion(*funcion, &valores, tiempo)
        }
    }
}

fn aplicar_funcion(funcion: Funcion, a: &[f64], tiempo: f64) -> Resultado<f64> {
    let v = match funcion {
        Funcion::Sin => a[0].sin(),
        Funcion::Cos => a[0].cos(),
        Funcion::Tan => a[0].tan(),
        Funcion::Asin => a[0].asin(),
        Funcion::Acos => a[0].acos(),
        Funcion::Atan => a[0].atan(),
        Funcion::Atan2 => a[0].atan2(a[1]),
        Funcion::Sqrt => a[0].sqrt(),
        Funcion::Abs => a[0].abs(),
        Funcion::Exp => a[0].exp(),
        Funcion::Ln => a[0].ln(),
        Funcion::Log10 => a[0].log10(),
        Funcion::Piso => a[0].floor(),
        Funcion::Techo => a[0].ceil(),
        Funcion::Redondea => a[0].round(),
        Funcion::Signo => {
            if a[0] > 0. {
                1.
            } else if a[0] < 0. {
                -1.
            } else {
                0.
            }
        }
        Funcion::Minimo => a.iter().copied().fold(f64::INFINITY, f64::min),
        Funcion::Maximo => a.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        Funcion::Limita => {
            if a[1] > a[2] {
                return Err(ErrorExpresion::Dominio(format!(
                    "limita con bajo {} mayor que alto {}",
                    a[1], a[2]
                )));
            }
            a[0].clamp(a[1], a[2])
        }
        Funcion::Interpola => a[0] + (a[1] - a[0]) * a[2],
        Funcion::Suaviza => {
            if a[0] == a[1] {
                if a[2] < a[0] { 0. } else { 1. }
            } else {
                let t = ((a[2] - a[0]) / (a[1] - a[0])).clamp(0., 1.);
                t * t * (3. - 2. * t)
            }
        }
        Funcion::Oscila => oscila(a[0], a[1], a[2], tiempo)?,
    };
    finito(v, funcion.nombre())
}

/// Ruido de valor 1D suave sobre el tiempo: hash entero determinista
/// (splitmix64) interpolado con smoothstep entre enteros. Continuo,
/// acotado por `|amplitud|` y función pura de (frecuencia, amplitud,
/// semilla, tiempo): revisión y entrega coinciden bit a bit.
fn oscila(frecuencia: f64, amplitud: f64, semilla: f64, tiempo: f64) -> Resultado<f64> {
    if semilla.fract() != 0. || semilla.abs() > 9_007_199_254_740_992. {
        return Err(ErrorExpresion::Dominio(format!(
            "semilla de oscila no entera: {semilla}"
        )));
    }
    let x = finito(frecuencia * tiempo, "oscila")?;
    let entero = x.floor();
    let f = x - entero;
    let suavizado = f * f * (3. - 2. * f);
    let semilla = semilla as i64 as u64;
    let a = ruido_en(semilla, entero as i64);
    let b = ruido_en(semilla, entero as i64 + 1);
    Ok(amplitud * (a + (b - a) * suavizado))
}

fn ruido_en(semilla: u64, indice: i64) -> f64 {
    let mut z = semilla ^ (indice as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    // 53 bits a [-1, 1).
    (z >> 11) as f64 / (1u64 << 53) as f64 * 2. - 1.
}

/// Una propiedad del grafo: valor base (constante o claves) y expresión
/// opcional que lo transforma o lo sustituye.
#[derive(Clone, Debug)]
pub struct Propiedad {
    pub base: Scalar,
    pub expresion: Option<Expresion>,
}

/// Grafo de propiedades con dependencias entre sí. Evaluar una
/// propiedad evalúa antes sus dependencias (con memoización por
/// llamada) y cualquier ciclo se nombra con su camino completo.
#[derive(Clone, Debug, Default)]
pub struct GrafoPropiedades {
    propiedades: BTreeMap<String, Propiedad>,
}

const RESERVADOS: [&str; 5] = ["tiempo", "valor", "pi", "tau", "e"];

impl GrafoPropiedades {
    pub fn nuevo() -> Self {
        Self::default()
    }

    pub fn insertar(
        &mut self,
        nombre: &str,
        base: Scalar,
        expresion: Option<&str>,
    ) -> Resultado<()> {
        if nombre.is_empty() || nombre.len() > 128 || RESERVADOS.contains(&nombre) {
            return Err(ErrorExpresion::Dominio(format!(
                "nombre de propiedad no válido «{nombre}»"
            )));
        }
        if self.propiedades.contains_key(nombre) {
            return Err(ErrorExpresion::Dominio(format!(
                "propiedad duplicada «{nombre}»"
            )));
        }
        if self.propiedades.len() >= MAX_PROPIEDADES {
            return Err(ErrorExpresion::Limite(format!(
                "más de {MAX_PROPIEDADES} propiedades"
            )));
        }
        let expresion = expresion.map(Expresion::analizar).transpose()?;
        self.propiedades
            .insert(nombre.to_string(), Propiedad { base, expresion });
        Ok(())
    }

    pub fn nombres(&self) -> impl Iterator<Item = &str> {
        self.propiedades.keys().map(String::as_str)
    }

    /// Valor de una propiedad en `tiempo` (cuadros, admite fracciones
    /// para el muestreo temporal del obturador).
    pub fn evaluar(&self, nombre: &str, tiempo: f64) -> Resultado<f64> {
        if !tiempo.is_finite() {
            return Err(ErrorExpresion::NoFinito("tiempo de entrada".into()));
        }
        let mut memo = BTreeMap::new();
        let mut camino = Vec::new();
        self.evaluar_interno(nombre, tiempo, &mut memo, &mut camino)
    }

    /// Todas las propiedades en `tiempo`, en orden estable de nombre.
    /// Si una falla, el error nombra esa propiedad o su ciclo.
    pub fn evaluar_todas(&self, tiempo: f64) -> Resultado<BTreeMap<String, f64>> {
        if !tiempo.is_finite() {
            return Err(ErrorExpresion::NoFinito("tiempo de entrada".into()));
        }
        let mut memo = BTreeMap::new();
        for nombre in self.propiedades.keys() {
            let mut camino = Vec::new();
            self.evaluar_interno(nombre, tiempo, &mut memo, &mut camino)?;
        }
        Ok(memo)
    }

    fn evaluar_interno(
        &self,
        nombre: &str,
        tiempo: f64,
        memo: &mut BTreeMap<String, f64>,
        camino: &mut Vec<String>,
    ) -> Resultado<f64> {
        if let Some(v) = memo.get(nombre) {
            return Ok(*v);
        }
        if let Some(inicio) = camino.iter().position(|n| n == nombre) {
            let mut ciclo = camino[inicio..].to_vec();
            ciclo.push(nombre.to_string());
            return Err(ErrorExpresion::Ciclo(ciclo));
        }
        let propiedad = self
            .propiedades
            .get(nombre)
            .ok_or_else(|| ErrorExpresion::ReferenciaDesconocida(nombre.to_string()))?;
        let valor_base = propiedad.base.at(tiempo) as f64;
        let resultado = match &propiedad.expresion {
            None => finito(valor_base, &format!("base de «{nombre}»"))?,
            Some(expresion) => {
                camino.push(nombre.to_string());
                // El resolvedor necesita el memo y el camino mutables;
                // se evalúa recorriendo el AST con una clausura que los
                // captura por referencia mutable vía RefCell local.
                let estado = std::cell::RefCell::new((memo, camino));
                let resuelto = expresion.evaluar(tiempo, valor_base, &|referencia| {
                    let mut estado = estado.borrow_mut();
                    let (memo, camino) = &mut *estado;
                    self.evaluar_interno(referencia, tiempo, memo, camino)
                });
                let (memo, camino) = estado.into_inner();
                camino.pop();
                let valor = resuelto?;
                memo.insert(nombre.to_string(), valor);
                return Ok(valor);
            }
        };
        memo.insert(nombre.to_string(), resultado);
        Ok(resultado)
    }

    /// Muestrea la propiedad en cada cuadro de `[inicio, fin)` y la
    /// devuelve como claves lineales que la escena ya rasteriza. En
    /// cuadros enteros coincide exactamente con [`Self::evaluar`]
    /// (salvo el redondeo a `f32` propio de [`Scalar`]); entre cuadros
    /// interpola linealmente, declarado frente a la curva real.
    pub fn hornear(&self, nombre: &str, inicio: u64, fin: u64) -> Resultado<Scalar> {
        let cuadros = fin.saturating_sub(inicio);
        if cuadros == 0 || cuadros > MAX_CUADROS_HORNEADOS {
            return Err(ErrorExpresion::Limite(format!(
                "hornear {cuadros} cuadros (válido 1..={MAX_CUADROS_HORNEADOS})"
            )));
        }
        let mut claves = Vec::with_capacity(cuadros as usize);
        for cuadro in inicio..fin {
            let v = self.evaluar(nombre, cuadro as f64)?;
            if v.abs() > f32::MAX as f64 {
                return Err(ErrorExpresion::NoFinito(format!(
                    "horneado de «{nombre}» fuera de f32 en el cuadro {cuadro}: {v}"
                )));
            }
            claves.push(Key {
                frame: cuadro - inicio,
                value: v as f32,
                bezier: [0., 0., 1., 1.],
            });
        }
        Ok(Scalar::Animated(claves))
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn eval(fuente: &str, tiempo: f64, valor: f64) -> Resultado<f64> {
        Expresion::analizar(fuente)?.evaluar(tiempo, valor, &|n| {
            Err(ErrorExpresion::ReferenciaDesconocida(n.into()))
        })
    }

    #[test]
    fn aritmetica_precedencia_y_potencia() {
        // Oráculo calculado a mano.
        assert_eq!(eval("2 + 3 * 4", 0., 0.).unwrap(), 14.);
        assert_eq!(eval("(2 + 3) * 4", 0., 0.).unwrap(), 20.);
        assert_eq!(eval("2^3^2", 0., 0.).unwrap(), 512.); // derecha: 2^(3^2)
        assert_eq!(eval("-2^2", 0., 0.).unwrap(), -4.);
        assert_eq!(eval("2^-2", 0., 0.).unwrap(), 0.25);
        assert_eq!(eval("10 % 3", 0., 0.).unwrap(), 1.);
        assert_eq!(eval("1e2 + .5", 0., 0.).unwrap(), 100.5);
        assert!((eval("sin(pi / 2)", 0., 0.).unwrap() - 1.).abs() < 1e-15);
        assert_eq!(eval("tiempo * 2 + valor", 10., 3.).unwrap(), 23.);
    }

    #[test]
    fn funciones_contra_oraculo_analitico() {
        assert_eq!(eval("limita(5, 0, 1)", 0., 0.).unwrap(), 1.);
        assert_eq!(eval("limita(-5, 0, 1)", 0., 0.).unwrap(), 0.);
        assert_eq!(eval("interpola(10, 20, 0.25)", 0., 0.).unwrap(), 12.5);
        // smoothstep: 0 en el borde, 0.5 en el centro, 1 al final,
        // derivada nula en los bordes (valor a 1e-6 del borde ~ 3e-12).
        assert_eq!(eval("suaviza(0, 10, 0)", 0., 0.).unwrap(), 0.);
        assert_eq!(eval("suaviza(0, 10, 5)", 0., 0.).unwrap(), 0.5);
        assert_eq!(eval("suaviza(0, 10, 10)", 0., 0.).unwrap(), 1.);
        assert!(eval("suaviza(0, 10, 0.00001)", 0., 0.).unwrap() < 1e-11);
        assert_eq!(eval("minimo(3, 1, 2)", 0., 0.).unwrap(), 1.);
        assert_eq!(eval("maximo(3, 1, 2)", 0., 0.).unwrap(), 3.);
        assert_eq!(
            eval("piso(-1.5) + techo(-1.5) + signo(-7)", 0., 0.).unwrap(),
            -4.
        );
        assert!((eval("atan2(1, 1)", 0., 0.).unwrap() - std::f64::consts::FRAC_PI_4).abs() < 1e-15);
    }

    #[test]
    fn oscila_determinista_acotada_y_continua() {
        let f = |t: f64| eval("oscila(0.5, 2, 7)", t, 0.).unwrap();
        // Determinista bit a bit y acotada por la amplitud en 2000 muestras.
        for i in 0..2000 {
            let t = i as f64 * 0.37;
            assert_eq!(f(t), f(t));
            assert!(f(t).abs() <= 2., "t={t} v={}", f(t));
        }
        // Continua: pasos de 1e-4 cuadros no saltan. Pendiente acotada
        // por amplitud·|b−a|·max|derivada smoothstep|·frecuencia
        // = 2·2·1.5·0.5 = 3 por cuadro ⇒ 3e-4 por paso.
        for i in 0..1000 {
            let t = i as f64 * 0.11;
            assert!((f(t + 1e-4) - f(t)).abs() < 3.1e-4, "salto en t={t}");
        }
        // Frecuencia cero: constante en el tiempo. Semillas distintas
        // dan movimientos distintos (medido, no supuesto).
        assert_eq!(
            eval("oscila(0, 2, 7)", 0., 0.).unwrap(),
            eval("oscila(0, 2, 7)", 500., 0.).unwrap()
        );
        let difieren = (0..50).any(|i| {
            eval("oscila(0.5, 1, 7)", i as f64, 0.).unwrap()
                != eval("oscila(0.5, 1, 8)", i as f64, 0.).unwrap()
        });
        assert!(difieren);
        assert!(matches!(
            eval("oscila(1, 1, 1.5)", 0., 0.),
            Err(ErrorExpresion::Dominio(_))
        ));
    }

    #[test]
    fn errores_nombrados_sin_panico() {
        for fuente in [
            "",
            "2 +",
            "(2",
            "2 2",
            "inventada(1)",
            "sin(1, 2)",
            "a..b",
            "2 $ 3",
        ] {
            assert!(
                matches!(
                    Expresion::analizar(fuente),
                    Err(ErrorExpresion::Sintaxis { .. })
                ),
                "«{fuente}» debía ser error de sintaxis"
            );
        }
        // No finitos: error nombrado, nunca inf/NaN silencioso.
        for fuente in ["1/0", "0/0", "sqrt(-1)", "ln(0)", "exp(10000)", "(-1)^0.5"] {
            assert!(
                matches!(eval(fuente, 0., 0.), Err(ErrorExpresion::NoFinito(_))),
                "«{fuente}» debía ser no finito"
            );
        }
        assert!(matches!(
            eval("limita(0, 2, 1)", 0., 0.),
            Err(ErrorExpresion::Dominio(_))
        ));
        assert!(matches!(
            eval("no_existe + 1", 0., 0.),
            Err(ErrorExpresion::ReferenciaDesconocida(_))
        ));
        // Límites: fuente enorme y anidamiento profundo sin desbordar pila.
        assert!(matches!(
            Expresion::analizar(&"1+".repeat(3000)),
            Err(ErrorExpresion::Limite(_))
        ));
        let profundo = format!("{}1{}", "(".repeat(500), ")".repeat(500));
        assert!(matches!(
            Expresion::analizar(&profundo),
            Err(ErrorExpresion::Limite(_))
        ));
        let menos = format!("{}1", "-".repeat(500));
        assert!(matches!(
            Expresion::analizar(&menos),
            Err(ErrorExpresion::Limite(_))
        ));
    }

    #[test]
    fn grafo_dependencias_ciclos_y_horneado() {
        let mut grafo = GrafoPropiedades::nuevo();
        // titulo.x sigue a camara.x con retardo procedural y oscilación.
        grafo
            .insertar(
                "camara.x",
                Scalar::Constant(0.25),
                Some("valor + tiempo * 0.01"),
            )
            .unwrap();
        grafo
            .insertar(
                "titulo.x",
                Scalar::Constant(0.),
                Some("camara.x + 0.1 * sin(tiempo * tau / 24)"),
            )
            .unwrap();
        grafo
            .insertar(
                "titulo.opacidad",
                Scalar::Constant(1.),
                Some("limita(valor - tiempo / 100, 0, 1)"),
            )
            .unwrap();
        // Oráculo: t=6 → camara 0.31; sin(6*tau/24)=sin(pi/2)=1 → 0.41.
        assert!((grafo.evaluar("camara.x", 6.).unwrap() - 0.31).abs() < 1e-12);
        assert!((grafo.evaluar("titulo.x", 6.).unwrap() - 0.41).abs() < 1e-12);
        assert!((grafo.evaluar("titulo.opacidad", 30.).unwrap() - 0.7).abs() < 1e-12);
        let todas = grafo.evaluar_todas(6.).unwrap();
        assert_eq!(todas.len(), 3);
        // Horneado: exacto en cuadros enteros contra la evaluación directa.
        let horneado = grafo.hornear("titulo.x", 0, 48).unwrap();
        for cuadro in 0..48u64 {
            let directo = grafo.evaluar("titulo.x", cuadro as f64).unwrap();
            assert!(
                (horneado.at(cuadro as f64) as f64 - directo).abs() < 1e-6,
                "cuadro {cuadro}"
            );
        }
        assert!(grafo.hornear("titulo.x", 0, 0).is_err());
        assert!(
            grafo
                .hornear("titulo.x", 0, MAX_CUADROS_HORNEADOS + 1)
                .is_err()
        );

        // Ciclo a → b → a nombrado con su camino; autorreferencia también.
        let mut ciclico = GrafoPropiedades::nuevo();
        ciclico
            .insertar("a", Scalar::Constant(0.), Some("b + 1"))
            .unwrap();
        ciclico
            .insertar("b", Scalar::Constant(0.), Some("a + 1"))
            .unwrap();
        match ciclico.evaluar("a", 0.) {
            Err(ErrorExpresion::Ciclo(camino)) => {
                assert_eq!(camino, ["a", "b", "a"]);
            }
            otro => panic!("se esperaba ciclo, llegó {otro:?}"),
        }
        let mut propio = GrafoPropiedades::nuevo();
        propio
            .insertar("x", Scalar::Constant(1.), Some("x + 1"))
            .unwrap();
        assert!(matches!(
            propio.evaluar("x", 0.),
            Err(ErrorExpresion::Ciclo(_))
        ));
        // Referencia desconocida y duplicados/reservados nombrados.
        let mut roto = GrafoPropiedades::nuevo();
        roto.insertar("y", Scalar::Constant(0.), Some("fantasma * 2"))
            .unwrap();
        assert!(matches!(
            roto.evaluar("y", 0.),
            Err(ErrorExpresion::ReferenciaDesconocida(n)) if n == "fantasma"
        ));
        assert!(roto.insertar("y", Scalar::Constant(0.), None).is_err());
        assert!(roto.insertar("tiempo", Scalar::Constant(0.), None).is_err());
    }

    #[test]
    fn referencias_declaradas_y_valor_base_con_claves() {
        let expresion = Expresion::analizar("a.x * 2 + b + tiempo").unwrap();
        let refs: Vec<&str> = expresion.referencias().iter().map(String::as_str).collect();
        assert_eq!(refs, ["a.x", "b"]);
        // `valor` lee las claves base en el tiempo pedido.
        let mut grafo = GrafoPropiedades::nuevo();
        let claves = Scalar::Animated(vec![
            Key {
                frame: 0,
                value: 0.,
                bezier: [0., 0., 1., 1.],
            },
            Key {
                frame: 10,
                value: 1.,
                bezier: [0., 0., 1., 1.],
            },
        ]);
        grafo
            .insertar("capa.x", claves, Some("valor * valor"))
            .unwrap();
        assert!((grafo.evaluar("capa.x", 5.).unwrap() - 0.25).abs() < 1e-6);
    }
}
