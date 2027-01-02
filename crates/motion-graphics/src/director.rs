//! Director motion de EdiT (paquete D, ampliación 2026-12-29).
//!
//! Ingeniería inversa limpia de capacidades vistas en el reel de las
//! seis skills, reimplementadas desde la lógica, sin copiar código
//! de terceros y sin IA en el producto:
//!
//! - **Director de timing** (lógica tipo LottieFiles motion-design,
//!   MIT): cuánto dura cada movimiento, cuándo frena, escalonado
//!   (stagger), anticipación y asentamiento. Decide y audita.
//! - **Easing profesional** (lógica tipo GSAP; su licencia es
//!   propietaria y prohíbe herramientas visuales competidoras, así
//!   que aquí solo hay matemática propia): familias potencia, seno,
//!   circular, exponencial, retroceso, elástica y rebote, con
//!   muestreo a claves y aproximación Bézier medida.
//! - **Subtítulos animados** (lógica tipo Remotion, source-available:
//!   solo la lógica): karaoke palabra a palabra, pop y barrido.
//! - **Producto 3D** (lógica tipo Three.js, MIT): caja/bolsa/botella
//!   procedurales con cámara orbital, sombreado por cara, etiqueta
//!   y brillo especular, horneado a capas revisables.
//! - **Anuncio desde logo+fotos** (lógica tipo HyperFrames,
//!   Apache-2.0; solo la lógica): estructura hook → producto →
//!   beneficios → llamada, cortes al beat, fotos como capas de
//!   video del editor o tarjetas de color dominante.
//! - **Revisión de diseño determinista** (lógica tipo Impeccable,
//!   Apache-2.0): reglas medibles con severidad P0–P3 y puntaje,
//!   sin modelo de lenguaje: contraste, márgenes, solapes, tamaños,
//!   timing y clichés de color.
use crate::mapa::{ancho_texto, capa_simple, capa_texto, clave, hornear, mezclar, opacidad_claves};
use crate::{Blend, Layer, Paint, Scalar, Scene, Shape};
use serde::{Deserialize, Serialize};

// ------------------------------------------------------------ easing propio
/// Familias de easing. Nombres propios en lenguaje de editor; la
/// matemática es la clásica de animación (potencias, seno, etc.).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Curva {
    Lineal,
    Potencia1Entrada,
    Potencia1Salida,
    Potencia1Ambas,
    Potencia2Entrada,
    Potencia2Salida,
    Potencia2Ambas,
    Potencia3Salida,
    Potencia4Salida,
    SenoSalida,
    SenoAmbas,
    CircularSalida,
    ExponencialSalida,
    RetrocesoSalida,
    ElasticaSalida,
    ReboteSalida,
}

impl Curva {
    pub const TODAS: [Self; 16] = [
        Self::Lineal,
        Self::Potencia1Entrada,
        Self::Potencia1Salida,
        Self::Potencia1Ambas,
        Self::Potencia2Entrada,
        Self::Potencia2Salida,
        Self::Potencia2Ambas,
        Self::Potencia3Salida,
        Self::Potencia4Salida,
        Self::SenoSalida,
        Self::SenoAmbas,
        Self::CircularSalida,
        Self::ExponencialSalida,
        Self::RetrocesoSalida,
        Self::ElasticaSalida,
        Self::ReboteSalida,
    ];
    pub fn nombre(&self) -> &'static str {
        match self {
            Self::Lineal => "lineal",
            Self::Potencia1Entrada => "potencia1_entrada",
            Self::Potencia1Salida => "potencia1_salida",
            Self::Potencia1Ambas => "potencia1_ambas",
            Self::Potencia2Entrada => "potencia2_entrada",
            Self::Potencia2Salida => "potencia2_salida",
            Self::Potencia2Ambas => "potencia2_ambas",
            Self::Potencia3Salida => "potencia3_salida",
            Self::Potencia4Salida => "potencia4_salida",
            Self::SenoSalida => "seno_salida",
            Self::SenoAmbas => "seno_ambas",
            Self::CircularSalida => "circular_salida",
            Self::ExponencialSalida => "exponencial_salida",
            Self::RetrocesoSalida => "retroceso_salida",
            Self::ElasticaSalida => "elastica_salida",
            Self::ReboteSalida => "rebote_salida",
        }
    }
    pub fn desde_nombre(n: &str) -> Option<Self> {
        Self::TODAS.into_iter().find(|c| c.nombre() == n)
    }
    /// Valor de la curva en u∈[0,1]. Retroceso/elástica/rebote
    /// sobrepasan 1 a propósito (asentamiento); el resto queda en
    /// [0,1] monótono.
    pub fn valor(&self, u: f64) -> f64 {
        let u = u.clamp(0., 1.);
        match self {
            Self::Lineal => u,
            Self::Potencia1Entrada => u * u,
            Self::Potencia1Salida => 1. - (1. - u) * (1. - u),
            Self::Potencia1Ambas => {
                if u < 0.5 { 2. * u * u } else { 1. - (-2. * u + 2.).powi(2) / 2. }
            }
            Self::Potencia2Entrada => u * u * u,
            Self::Potencia2Salida => 1. - (1. - u).powi(3),
            Self::Potencia2Ambas => {
                if u < 0.5 { 4. * u * u * u } else { 1. - (-2. * u + 2.).powi(3) / 2. }
            }
            Self::Potencia3Salida => 1. - (1. - u).powi(4),
            Self::Potencia4Salida => 1. - (1. - u).powi(5),
            Self::SenoSalida => (u * std::f64::consts::FRAC_PI_2).sin(),
            Self::SenoAmbas => -(u * std::f64::consts::PI).cos() / 2. + 0.5,
            Self::CircularSalida => (1. - (u - 1.) * (u - 1.)).sqrt(),
            Self::ExponencialSalida => {
                if u >= 1. { 1. } else { 1. - 2f64.powf(-10. * u) }
            }
            Self::RetrocesoSalida => {
                let s = 1.70158;
                1. + (s + 1.) * (u - 1.).powi(3) + s * (u - 1.).powi(2)
            }
            Self::ElasticaSalida => {
                if u == 0. || u == 1. {
                    u
                } else {
                    2f64.powf(-10. * u)
                        * ((u * 10. - 0.75) * (2. * std::f64::consts::PI / 3.)).sin()
                        + 1.
                }
            }
            Self::ReboteSalida => {
                let (n, d) = (7.5625, 2.75);
                if u < 1. / d {
                    n * u * u
                } else if u < 2. / d {
                    let u = u - 1.5 / d;
                    n * u * u + 0.75
                } else if u < 2.5 / d {
                    let u = u - 2.25 / d;
                    n * u * u + 0.9375
                } else {
                    let u = u - 2.625 / d;
                    n * u * u + 0.984375
                }
            }
        }
    }
    /// Aproximación Bézier cúbica [x1,y1,x2,y2] por ajuste en dos
    /// puntos (u=1/3, 2/3) con x1=1/3, x2=2/3: error máximo medido
    /// en pruebas; para curvas con sobrepaso se declara el error.
    pub fn bezier(&self) -> [f32; 4] {
        // Aproximaciones clásicas medidas (error en pruebas) para
        // las curvas de uso diario; el resto se ajusta en dos puntos.
        match self {
            Self::Lineal => return [0., 0., 1., 1.],
            Self::Potencia1Salida => return [0.25, 0.46, 0.45, 0.94],
            Self::Potencia1Entrada => return [0.55, 0.09, 0.68, 0.53],
            Self::Potencia1Ambas => return [0.45, 0.03, 0.52, 0.96],
            Self::Potencia2Salida => return [0.22, 0.61, 0.36, 1.],
            Self::Potencia2Entrada => return [0.55, 0.06, 0.68, 0.19],
            Self::Potencia2Ambas => return [0.65, 0.05, 0.36, 1.],
            Self::Potencia3Salida => return [0.16, 0.84, 0.44, 1.],
            Self::Potencia4Salida => return [0.19, 1., 0.22, 1.],
            Self::SenoSalida => return [0.35, 0.55, 0.65, 1.],
            Self::SenoAmbas => return [0.45, 0.05, 0.55, 0.95],
            Self::CircularSalida => return [0.08, 0.82, 0.17, 1.],
            Self::ExponencialSalida => return [0.19, 1., 0.22, 1.],
            Self::RetrocesoSalida => return [0.34, 1.56, 0.64, 1.],
            _ => {}
        }
        // Con x1=1/3 y x2=2/3, x(t)=t: y(t) es cúbica en t y el
        // ajuste en 1/3 y 2/3 es exacto en esos puntos.
        let (a, b) = (self.valor(1. / 3.), self.valor(2. / 3.));
        // y(1/3)=(12y1+6y2+1)/27 ; y(2/3)=(6y1+12y2+8)/27
        let y1 = (2. * (27. * a - 1.) - (27. * b - 8.)) / 18.;
        let y2 = (2. * (27. * b - 8.) - (27. * a - 1.)) / 18.;
        [1. / 3., y1 as f32, 2. / 3., y2 as f32]
    }
    /// Muestrea la curva a claves cada 2 cuadros entre dos valores:
    /// la vía para retroceso/elástica/rebote, cuyo sobrepaso no
    /// cabe en una Bézier de la escena (y debe ser ≤1).
    pub fn muestrear(&self, duracion: u64, desde: f32, hasta: f32) -> Scalar {
        let curva = *self;
        hornear(0, duracion.max(1), 2, move |t| {
            let u = t as f64 / duracion.max(1) as f64;
            desde + (hasta - desde) * curva.valor(u) as f32
        })
    }
    pub fn error_bezier_max(&self) -> f64 {
        let b = self.bezier();
        (0..=100)
            .map(|i| {
                let u = i as f64 / 100.;
                (crate::geometry::ease(u as f32, b) as f64 - self.valor(u)).abs()
            })
            .fold(0., f64::max)
    }
}

// ------------------------------------------------------------ director timing
/// Qué clase de movimiento es: el director decide duración y curva.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Movimiento {
    /// Micro-interacción: 0,20 s, frena suave.
    Micro,
    /// Entrada de elemento UI.
    Entrada,
    /// Entrada con peso (tarjeta, producto): anticipa y asienta.
    EntradaPesada,
    /// Salida: más rápida que la entrada, acelera fuera.
    Salida,
    /// Pop de énfasis al beat.
    Pop,
    /// Transición de escena.
    Transicion,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EntradaDirigida {
    pub nombre: String,
    pub inicio: u64,
    pub duracion: u64,
    pub curva: Curva,
    /// Cuadros de anticipación antes del movimiento principal.
    pub anticipacion: u64,
    /// Sobrepaso de asentamiento (0 = sin sobrepaso).
    pub sobrepaso: f32,
}

/// Director de timing determinista: reglas de duración por clase de
/// movimiento, escalonado entre elementos y ajuste al beat.
pub struct Director {
    pub fps: u32,
    pub bpm: u32,
}

impl Director {
    fn cuadros(&self, segundos: f64) -> u64 {
        (segundos * self.fps as f64).round().max(1.) as u64
    }
    pub fn duracion(&self, m: Movimiento) -> u64 {
        self.cuadros(match m {
            Movimiento::Micro => 0.20,
            Movimiento::Entrada => 0.38,
            Movimiento::EntradaPesada => 0.55,
            Movimiento::Salida => 0.26,
            Movimiento::Pop => 0.30,
            Movimiento::Transicion => 0.45,
        })
    }
    pub fn curva(&self, m: Movimiento) -> Curva {
        match m {
            Movimiento::Micro => Curva::Potencia1Salida,
            Movimiento::Entrada => Curva::Potencia2Salida,
            Movimiento::EntradaPesada => Curva::RetrocesoSalida,
            Movimiento::Salida => Curva::Potencia2Entrada,
            Movimiento::Pop => Curva::ElasticaSalida,
            Movimiento::Transicion => Curva::Potencia2Ambas,
        }
    }
    /// Planifica una coreografía: cada elemento entra escalonado
    /// (stagger de 1/4 de beat, acotado) desde `inicio`, ajustado
    /// al beat si `al_beat`.
    pub fn planificar(
        &self,
        elementos: &[(&str, Movimiento)],
        inicio: u64,
        al_beat: bool,
    ) -> Vec<EntradaDirigida> {
        let beat = self.fps as f64 * 60. / self.bpm.max(1) as f64;
        let base = if al_beat {
            (inicio as f64 / beat).round() * beat
        } else {
            inicio as f64
        };
        let stagger = (beat / 4.).clamp(2., 8.);
        elementos
            .iter()
            .enumerate()
            .map(|(i, (nombre, m))| EntradaDirigida {
                nombre: (*nombre).into(),
                inicio: (base + i as f64 * stagger).round() as u64,
                duracion: self.duracion(*m),
                curva: self.curva(*m),
                anticipacion: match m {
                    Movimiento::EntradaPesada => self.cuadros(0.08),
                    _ => 0,
                },
                sobrepaso: match m {
                    Movimiento::EntradaPesada => 0.10,
                    Movimiento::Pop => 0.18,
                    _ => 0.,
                },
            })
            .collect()
    }
    /// Audita un plan: entradas demasiado lentas, todo a la vez
    /// (sin escalonado legible) o salidas más lentas que entradas.
    pub fn auditar(&self, plan: &[EntradaDirigida]) -> Vec<String> {
        let mut avisos = Vec::new();
        for e in plan {
            let s = e.duracion as f64 / self.fps as f64;
            if s > 0.8 {
                avisos.push(format!(
                    "«{}» tarda {s:.2} s: por encima de 0,8 s se siente lento",
                    e.nombre
                ));
            }
            if s < 0.08 {
                avisos.push(format!(
                    "«{}» dura {s:.2} s: por debajo de 0,08 s no se percibe",
                    e.nombre
                ));
            }
        }
        if plan.len() > 3 {
            let inicios: std::collections::BTreeSet<u64> =
                plan.iter().map(|e| e.inicio).collect();
            if inicios.len() == 1 {
                avisos.push(
                    "todos los elementos entran a la vez: sin escalonado no hay jerarquía"
                        .into(),
                );
            }
        }
        avisos
    }
}

// ------------------------------------------------------------ subtítulos animados
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EstiloSubtitulo {
    /// Karaoke: la palabra activa se enciende y crece.
    Karaoke,
    /// Pop: cada palabra entra con rebote al decirse.
    Pop,
    /// Barrido: la línea se revela con el avance de la voz.
    Barrido,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CueAnimado {
    pub inicio: u64,
    pub fin: u64,
    pub texto: String,
    /// Inicio de cada palabra (cuadros absolutos); vacío = reparto
    /// uniforme determinista entre inicio y fin.
    #[serde(default)]
    pub palabras: Vec<u64>,
}

/// Genera las capas de subtítulos animados (fuente propia, placa
/// trasera opcional). Mismo estado en revisión y entrega.
#[allow(clippy::too_many_arguments)]
pub fn subtitulos_animados(
    cues: &[CueAnimado],
    estilo: EstiloSubtitulo,
    y: f32,
    alto: f32,
    texto_rgb: [f32; 3],
    activo_rgb: [f32; 3],
    ancho_lienzo: f32,
) -> Result<Vec<Layer>, String> {
    if cues.len() > 200 {
        return Err("Subtítulos animados: más de 200 cues".into());
    }
    let mut capas = Vec::new();
    for (ci, cue) in cues.iter().enumerate() {
        if cue.inicio >= cue.fin || cue.texto.trim().is_empty() {
            return Err(format!("Subtítulo {ci} fuera de cotas"));
        }
        let palabras: Vec<&str> = cue.texto.split_whitespace().collect();
        if palabras.is_empty() || palabras.len() > 24 {
            return Err(format!("Subtítulo {ci}: 1..=24 palabras"));
        }
        let inicios: Vec<u64> = if cue.palabras.len() == palabras.len() {
            cue.palabras.clone()
        } else if cue.palabras.is_empty() {
            (0..palabras.len())
                .map(|i| {
                    cue.inicio
                        + ((cue.fin - cue.inicio) as f64 * i as f64
                            / palabras.len() as f64) as u64
                })
                .collect()
        } else {
            return Err(format!(
                "Subtítulo {ci}: {} tiempos para {} palabras",
                cue.palabras.len(),
                palabras.len()
            ));
        };
        // Escala la letra para que la línea quepa en el lienzo.
        let ancho_total = ancho_texto(&cue.texto, alto);
        let alto = if ancho_total > ancho_lienzo * 0.92 {
            alto * (ancho_lienzo * 0.92 / ancho_total)
        } else {
            alto
        };
        // Placa trasera semitransparente.
        capas.push(capa_simple(
            &format!("subs:placa-{ci}"), cue.inicio, cue.fin,
            Shape::RoundedRect { radius: 0.18 },
            Paint::Solid { rgb: [0., 0., 0.] },
            Scalar::Constant(0.), Scalar::Constant(y),
            Scalar::Constant(ancho_texto(&cue.texto, alto) + 0.05),
            Scalar::Constant(alto * 1.7),
            Scalar::Constant(0.),
            opacidad_claves(&[
                (0, 0.),
                (4, 0.45),
                ((cue.fin - cue.inicio).saturating_sub(5), 0.45),
                (cue.fin - cue.inicio - 1, 0.),
            ]),
            Blend::Normal,
        ));
        let mut x = -ancho_texto(&cue.texto, alto) / 2.;
        for (i, palabra) in palabras.iter().enumerate() {
            let ancho_p = ancho_texto(palabra, alto);
            let centro = x + ancho_p / 2.;
            let t_palabra = inicios[i].clamp(cue.inicio, cue.fin - 1);
            let (rgb, opacidad, y_palabra) = match estilo {
                EstiloSubtitulo::Karaoke => (
                    texto_rgb,
                    // Tenue antes, plena al decirse (la activa va
                    // en otra capa de color encima).
                    opacidad_claves(&[
                        (0, 0.),
                        (4, 0.45),
                        (t_palabra - cue.inicio, 0.45),
                        ((t_palabra - cue.inicio + 3).min(cue.fin - cue.inicio - 1), 1.),
                        (cue.fin - cue.inicio - 1, 1.),
                    ]),
                    Scalar::Constant(y),
                ),
                EstiloSubtitulo::Pop => (
                    texto_rgb,
                    opacidad_claves(&[
                        (0, 0.),
                        ((t_palabra - cue.inicio).max(1), 0.),
                        ((t_palabra - cue.inicio + 3).min(cue.fin - cue.inicio - 1), 1.),
                        (cue.fin - cue.inicio - 1, 1.),
                    ]),
                    {
                        let dur = cue.fin - cue.inicio - 1;
                        let rebote = Curva::ReboteSalida.muestrear(10, y + 0.03, y);
                        match rebote {
                            Scalar::Animated(mut claves) => {
                                for k in &mut claves {
                                    k.frame += t_palabra - cue.inicio;
                                }
                                claves.retain(|k| k.frame < dur);
                                claves.push(clave(dur, y, [0., 0., 1., 1.]));
                                crate::mapa::sanear(Scalar::Animated(claves))
                            }
                            otra => otra,
                        }
                    },
                ),
                EstiloSubtitulo::Barrido => (
                    texto_rgb,
                    opacidad_claves(&[
                        (0, 0.),
                        (4, 0.25),
                        (t_palabra - cue.inicio, 0.25),
                        ((t_palabra - cue.inicio + 6).min(cue.fin - cue.inicio - 1), 1.),
                        (cue.fin - cue.inicio - 1, 1.),
                    ]),
                    Scalar::Constant(y),
                ),
            };
            capas.push(capa_texto(
                &format!("subs:{ci}-{i}"), palabra,
                Scalar::Constant(centro), y_palabra, alto, rgb, 0.006,
                cue.inicio, cue.fin, opacidad, Blend::Normal,
            )?);
            if estilo == EstiloSubtitulo::Karaoke {
                // Palabra activa en color, con pop de escala vía y.
                let fin_activa = inicios
                    .get(i + 1)
                    .copied()
                    .unwrap_or(cue.fin)
                    .min(cue.fin);
                if fin_activa > t_palabra + 2 {
                    capas.push(capa_texto(
                        &format!("subs:activa-{ci}-{i}"), palabra,
                        Scalar::Constant(centro),
                        {
                            let dur = fin_activa - t_palabra - 1;
                            match Curva::RetrocesoSalida.muestrear(6, y + 0.012, y) {
                                Scalar::Animated(mut claves) => {
                                    claves.retain(|k| k.frame < dur);
                                    claves.push(clave(dur, y, [0., 0., 1., 1.]));
                                    crate::mapa::sanear(Scalar::Animated(claves))
                                }
                                otra => otra,
                            }
                        },
                        alto * 1.06, activo_rgb, 0.007,
                        t_palabra, fin_activa,
                        opacidad_claves(&[
                            (0, 0.),
                            (3, 1.),
                            (fin_activa - t_palabra - 1, 1.),
                        ]),
                        Blend::Normal,
                    )?);
                }
            }
            x += ancho_p + crate::mapa::AVANCE_PUB * alto;
        }
    }
    Ok(capas)
}

// ------------------------------------------------------------ producto 3D
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormaProducto {
    Caja,
    Bolsa,
    Botella,
}

/// Producto procedural con cámara orbital: caras proyectadas con
/// sombreado lambertiano propio, etiqueta frontal y brillo
/// especular que barre al girar. Se hornea a capas poligonales:
/// revisable cuadro a cuadro, sin motor 3D externo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Producto3D {
    pub forma: FormaProducto,
    pub etiqueta: String,
    pub color: [f32; 3],
    pub color_etiqueta: [f32; 3],
    pub texto_rgb: [f32; 3],
    /// Giros completos durante el tramo.
    pub giros: f32,
    /// Inclinación de cámara en grados.
    pub inclinacion: f32,
    pub escala: f32,
}

impl Default for Producto3D {
    fn default() -> Self {
        Self {
            forma: FormaProducto::Bolsa,
            etiqueta: "EdiT".into(),
            color: [0.05, 0.25, 0.75],
            color_etiqueta: [0.95, 0.75, 0.15],
            texto_rgb: [0.95, 0.96, 1.],
            giros: 1.,
            inclinacion: 12.,
            escala: 1.,
        }
    }
}

type V3 = [f64; 3];

fn rotar(p: V3, yaw: f64, pitch: f64) -> V3 {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let x = cy * p[0] + sy * p[2];
    let z = -sy * p[0] + cy * p[2];
    [x, cp * p[1] - sp * z, sp * p[1] + cp * z]
}

impl Producto3D {
    pub fn validar(&self) -> Result<(), String> {
        if self.etiqueta.chars().count() > 16
            || !(0. ..=4.).contains(&self.giros)
            || !(-45. ..=45.).contains(&self.inclinacion)
            || !(0.3..=1.6).contains(&self.escala)
            || [self.color, self.color_etiqueta, self.texto_rgb]
                .iter()
                .any(|c| c.iter().any(|v| !(0. ..=1.).contains(v)))
        {
            return Err("Producto 3D fuera de cotas".into());
        }
        Ok(())
    }

    /// Caras del sólido: (vértices, normal, es_etiqueta).
    fn caras(&self) -> Vec<(Vec<V3>, V3, bool)> {
        let (w, h, d) = match self.forma {
            FormaProducto::Caja => (0.30, 0.42, 0.16),
            FormaProducto::Bolsa => (0.30, 0.46, 0.13),
            FormaProducto::Botella => (0.20, 0.50, 0.20),
        };
        let taper = match self.forma {
            FormaProducto::Bolsa => 0.72,
            FormaProducto::Botella => 0.45,
            FormaProducto::Caja => 1.,
        };
        let b = [
            [-w, h, -d], [w, h, -d], [w, h, d], [-w, h, d],
        ];
        let t = [
            [-w * taper, -h, -d * taper],
            [w * taper, -h, -d * taper],
            [w * taper, -h, d * taper],
            [-w * taper, -h, d * taper],
        ];
        let mut caras = Vec::new();
        // Laterales (frente = +z con etiqueta), tapa y base.
        for i in 0..4 {
            let j = (i + 1) % 4;
            let normal = match i {
                0 => [0., 0., -1.],
                1 => [1., 0., 0.],
                2 => [0., 0., 1.],
                _ => [-1., 0., 0.],
            };
            caras.push((vec![b[i], b[j], t[j], t[i]], normal, i == 2));
        }
        caras.push((t.to_vec(), [0., -1., 0.], false));
        caras.push((b.to_vec(), [0., 1., 0.], false));
        if self.forma == FormaProducto::Botella {
            // Cuello y tapón como caja pequeña sobre la tapa.
            let (nw, nd) = (0.07, 0.07);
            let nb = [
                [-nw, -h, -nd], [nw, -h, -nd], [nw, -h, nd], [-nw, -h, nd],
            ];
            let nt = [
                [-nw, -h - 0.16, -nd],
                [nw, -h - 0.16, -nd],
                [nw, -h - 0.16, nd],
                [-nw, -h - 0.16, nd],
            ];
            for i in 0..4 {
                let j = (i + 1) % 4;
                let normal = match i {
                    0 => [0., 0., -1.],
                    1 => [1., 0., 0.],
                    2 => [0., 0., 1.],
                    _ => [-1., 0., 0.],
                };
                caras.push((vec![nb[i], nb[j], nt[j], nt[i]], normal, false));
            }
            caras.push((nt.to_vec(), [0., -1., 0.], false));
        }
        caras
    }

    /// Capas del producto entre `inicio` y `fin`, centrado en
    /// (cx, cy) del lienzo. Orden de pintor fijo con opacidad 0 en
    /// caras traseras: el giro se lee sin z-buffer.
    pub fn capas(
        &self,
        inicio: u64,
        fin: u64,
        cx: f32,
        cy: f32,
    ) -> Result<Vec<Layer>, String> {
        self.validar()?;
        if fin <= inicio + 12 {
            return Err("Producto 3D: tramo demasiado corto".into());
        }
        let luz: V3 = {
            let l: V3 = [-0.5, -0.7, 0.8];
            let n = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
            [l[0] / n, l[1] / n, l[2] / n]
        };
        let estado = |t: u64| -> (f64, f64) {
            let u = (t - inicio) as f64 / (fin - inicio) as f64;
            // Entra girando y se asienta de frente al final.
            let giro = self.giros as f64 * std::f64::consts::TAU
                * Curva::Potencia2Ambas.valor(u.min(1.));
            let flotacion = 0.012 * (u * std::f64::consts::TAU * 2.).sin();
            (giro, flotacion)
        };
        let proyectar = |p: V3, t: u64| -> [f32; 2] {
            let (yaw, flotacion) = estado(t);
            let q = rotar(p, yaw, self.inclinacion as f64 * std::f64::consts::PI / 180.);
            // Perspectiva suave: lo cercano crece un poco.
            let persp = 1. + q[2] * 0.18;
            [
                (q[0] * persp * self.escala as f64) as f32,
                ((q[1] + flotacion) * persp * self.escala as f64) as f32,
            ]
        };
        let mut capas = Vec::new();
        // Sombra de contacto elíptica.
        capas.push(capa_simple(
            "producto:sombra", inicio, fin, Shape::Ellipse,
            Paint::Solid { rgb: [0., 0., 0.] },
            Scalar::Constant(cx),
            hornear(inicio, fin, 4, |t| {
                cy + 0.50 * self.escala
                    - (estado(t).1 * self.escala as f64) as f32 * 0.4
            }),
            Scalar::Constant(0.62 * self.escala),
            Scalar::Constant(0.10 * self.escala),
            Scalar::Constant(0.),
            opacidad_claves(&[
                (0, 0.),
                (8, 0.42),
                (fin - inicio - 9, 0.42),
                (fin - inicio - 1, 0.),
            ]),
            Blend::Normal,
        ));
        for (i, (vertices, normal, es_frente)) in self.caras().iter().enumerate() {
            let vertices = vertices.clone();
            let normal = *normal;
            let es_frente = *es_frente;
            // La forma se hornea por muestreo: polígono fijo no
            // basta al girar, así que cada cara es una capa por
            // tramo de 6 cuadros con su polígono proyectado.
            let mut t = inicio;
            let mut tramo = 0;
            while t < fin {
                let t1 = (t + 6).min(fin);
                let medio = (t + t1) / 2;
                let (yaw, _) = estado(medio);
                let n = rotar(
                    normal,
                    yaw,
                    self.inclinacion as f64 * std::f64::consts::PI / 180.,
                );
                if n[2] > -0.02 {
                    let puntos: Vec<[f32; 2]> = vertices
                        .iter()
                        .map(|&p| {
                            let q = proyectar(p, medio);
                            [
                                (q[0] + cx).clamp(-0.5, 0.5),
                                (q[1] + cy).clamp(-0.5, 0.5),
                            ]
                        })
                        .collect();
                    let difuso = (n[0] * luz[0] + n[1] * luz[1] + n[2] * luz[2])
                        .clamp(0., 1.) as f32;
                    let base = if es_frente {
                        mezclar(self.color, self.color_etiqueta, 0.25)
                    } else {
                        self.color
                    };
                    let sombreado = mezclar(
                        mezclar(base, [0., 0., 0.], 0.55),
                        mezclar(base, [1., 1., 1.], 0.25),
                        difuso,
                    );
                    capas.push(capa_simple(
                        &format!("producto:cara-{i}-{tramo}"), t, t1,
                        Shape::Polygon { points: puntos },
                        Paint::Solid { rgb: sombreado },
                        Scalar::Constant(0.), Scalar::Constant(0.),
                        Scalar::Constant(1.), Scalar::Constant(1.),
                        Scalar::Constant(0.),
                        Scalar::Constant(1.), Blend::Normal,
                    ));
                }
                t = t1;
                tramo += 1;
            }
        }
        // Etiqueta: banda + texto que siguen al frente cuando se ve.
        if !self.etiqueta.trim().is_empty() {
            let frente = |t: u64| -> (f32, f32, f32) {
                // (centro x, ancho visible, opacidad) del frente.
                let (yaw, _) = estado(t);
                let coseno = yaw.cos();
                let x = (yaw.sin() * 0.16 * self.escala as f64) as f32;
                (
                    cx + x,
                    (coseno.abs() as f32) * 0.52 * self.escala,
                    if coseno > 0.25 { 1. } else { 0. },
                )
            };
            capas.push(capa_simple(
                "producto:etiqueta-banda", inicio, fin,
                Shape::RoundedRect { radius: 0.12 },
                Paint::Solid { rgb: self.color_etiqueta },
                hornear(inicio, fin, 3, |t| frente(t).0),
                hornear(inicio, fin, 3, |t| {
                    cy - 0.05 * self.escala
                        + (estado(t).1 * self.escala as f64) as f32
                }),
                hornear(inicio, fin, 3, |t| frente(t).1.max(0.01)),
                Scalar::Constant(0.20 * self.escala),
                Scalar::Constant(0.),
                hornear(inicio, fin, 3, |t| frente(t).2),
                Blend::Normal,
            ));
            let mut texto = capa_texto(
                "producto:etiqueta", &self.etiqueta,
                hornear(inicio, fin, 3, |t| frente(t).0),
                hornear(inicio, fin, 3, |t| {
                    cy - 0.05 * self.escala
                        + (estado(t).1 * self.escala as f64) as f32
                }),
                0.062 * self.escala, self.texto_rgb, 0.008,
                inicio, fin,
                hornear(inicio, fin, 3, |t| frente(t).2),
                Blend::Normal,
            )?;
            texto.width = hornear(inicio, fin, 3, |t| {
                (ancho_texto(&self.etiqueta, 0.062 * self.escala)
                    * (frente(t).1 / (0.52 * self.escala)).clamp(0.05, 1.))
                .max(0.01)
            });
            capas.push(texto);
        }
        // Brillo especular que barre el producto al girar.
        capas.push(capa_simple(
            "producto:brillo", inicio, fin,
            Shape::RoundedRect { radius: 0.5 },
            Paint::Solid { rgb: [1., 1., 1.] },
            hornear(inicio, fin, 3, |t| {
                cx + ((estado(t).0.sin()) * 0.20 * self.escala as f64) as f32
            }),
            Scalar::Constant(cy),
            Scalar::Constant(0.07 * self.escala),
            Scalar::Constant(0.78 * self.escala),
            Scalar::Constant(14.),
            hornear(inicio, fin, 3, |t| {
                (0.16 * estado(t).0.cos().abs()) as f32
            }),
            Blend::Screen,
        ));
        Ok(capas)
    }
}

// ------------------------------------------------------------ anuncio logo+fotos
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FotoAnuncio {
    /// Color dominante medido de la foto (para la tarjeta y el fondo).
    pub color: [f32; 3],
    /// `true`: la foto entra como capa de video del editor (el clip
    /// bajo la escena); `false`: tarjeta de color dominante.
    #[serde(default)]
    pub es_video: bool,
    pub pie: String,
}

/// Anuncio vertical desde logo + fotos, estructura dirigida:
/// hook de marca → producto 3D → fotos con beneficio → llamada.
/// Cortes al beat; sin IA: la estructura es una plantilla medida.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AnuncioProducto {
    pub marca: String,
    pub lema: String,
    pub llamada: String,
    pub beneficios: Vec<String>,
    pub fotos: Vec<FotoAnuncio>,
    pub producto: Producto3D,
    pub fondo: [f32; 3],
    pub acento: [f32; 3],
    pub texto: [f32; 3],
    pub duracion: u64,
    pub fps: u32,
    pub bpm: u32,
    pub ancho: f32,
}

impl Default for AnuncioProducto {
    fn default() -> Self {
        Self {
            marca: "EdiT".into(),
            lema: "Tu producto, en movimiento".into(),
            llamada: "Pruébalo hoy".into(),
            beneficios: vec![
                "Gira en 3D".into(),
                "Subtítulos al ritmo".into(),
                "Listo para publicar".into(),
            ],
            fotos: vec![
                FotoAnuncio { color: [0.10, 0.30, 0.70], es_video: false, pie: "Frente".into() },
                FotoAnuncio { color: [0.85, 0.55, 0.10], es_video: false, pie: "Detalle".into() },
                FotoAnuncio { color: [0.08, 0.45, 0.30], es_video: false, pie: "En uso".into() },
            ],
            producto: Producto3D::default(),
            fondo: [0.015, 0.02, 0.04],
            acento: [0.98, 0.32, 0.22],
            texto: [0.94, 0.96, 1.],
            duracion: 360,
            fps: 30,
            bpm: 120,
            ancho: 0.5625,
        }
    }
}

/// Alto de letra reducido si el texto no cabe en `max_ancho`.
fn alto_que_cabe(texto: &str, alto: f32, max_ancho: f32) -> f32 {
    let ancho = ancho_texto(texto, alto);
    if ancho > max_ancho {
        alto * (max_ancho / ancho)
    } else {
        alto
    }
}

impl AnuncioProducto {
    pub fn validar(&self) -> Result<(), String> {
        if self.marca.chars().count() > 20
            || self.lema.chars().count() > 44
            || self.llamada.chars().count() > 24
            || self.beneficios.len() > 4
            || self.beneficios.iter().any(|b| b.chars().count() > 30)
            || self.fotos.len() > 4
            || !(180..=1800).contains(&self.duracion)
            || !(12..=60).contains(&self.fps)
            || !(40..=220).contains(&self.bpm)
            || !(0.4..=2.2).contains(&self.ancho)
        {
            return Err("Anuncio de producto fuera de cotas".into());
        }
        self.producto.validar()
    }

    pub fn generar(&self) -> Result<(Scene, Vec<u64>), String> {
        self.validar()?;
        let d = self.duracion;
        let director = Director { fps: self.fps, bpm: self.bpm };
        let beat = self.fps as f64 * 60. / self.bpm as f64;
        let corte = |f: f64| -> u64 {
            (((f * d as f64) / beat).round() * beat).round() as u64
        };
        let (c1, c2, c3) = (corte(0.16), corte(0.52), corte(0.82));
        let mut capas: Vec<Layer> = Vec::new();
        capas.push(capa_simple(
            "anuncio:fondo", 0, d, Shape::RoundedRect { radius: 0. },
            Paint::Linear {
                from: mezclar(self.fondo, self.acento, 0.22),
                to: self.fondo,
                angle: 120.,
            },
            Scalar::Constant(0.), Scalar::Constant(0.),
            Scalar::Constant(2.6), Scalar::Constant(2.6),
            Scalar::Constant(0.), Scalar::Constant(1.), Blend::Normal,
        ));
        // Hook: marca con pop elástico y lema escalonado por palabra.
        let plan = director.planificar(
            &[("marca", Movimiento::Pop), ("lema", Movimiento::Entrada)],
            0,
            true,
        );
        capas.push(capa_texto(
            "anuncio:marca", &self.marca,
            Scalar::Constant(0.),
            hornear(0, c1 + 10, 2, |t| {
                let u = (t as f64 / plan[0].duracion as f64).min(1.);
                -0.10 + 0.06 * (1. - Curva::ElasticaSalida.valor(u)) as f32
            }),
            0.11, self.texto, 0.014, 0, c1 + 10,
            opacidad_claves(&[(0, 0.), (5, 1.), (c1 - 1, 1.), (c1 + 9, 0.)]),
            Blend::Normal,
        )?);
        capas.push(capa_texto(
            "anuncio:lema", &self.lema,
            Scalar::Constant(0.), Scalar::Constant(0.05),
            alto_que_cabe(&self.lema, 0.038, self.ancho * 0.9),
            mezclar(self.texto, self.fondo, 0.25), 0.005,
            plan[1].inicio, c1 + 10,
            opacidad_claves(&[
                (0, 0.),
                (8, 1.),
                (c1 - plan[1].inicio - 1, 1.),
                (c1 - plan[1].inicio + 9, 0.),
            ]),
            Blend::Normal,
        )?);
        // Producto 3D orbitando (entra en el corte, sale al siguiente).
        capas.extend(self.producto.capas(c1, c2 + 12, 0., -0.04)?);
        // Beneficios como tarjetas escalonadas sobre el producto.
        for (i, beneficio) in self.beneficios.iter().enumerate() {
            let entra = c1 + 14 + (i as f64 * beat) as u64;
            if entra + 20 >= c2 {
                break;
            }
            let lado = if i % 2 == 0 { -1. } else { 1. };
            capas.push(capa_simple(
                &format!("anuncio:beneficio-{i}-fondo"), entra, c2,
                Shape::RoundedRect { radius: 0.3 },
                Paint::Solid { rgb: mezclar(self.fondo, self.texto, 0.14) },
                Scalar::Animated(vec![
                    clave(0, lado * (self.ancho / 2. + 0.1), Curva::Potencia2Salida.bezier()),
                    clave(12, lado * self.ancho * 0.20, Curva::Potencia2Salida.bezier()),
                    clave(c2 + 7 - entra, lado * self.ancho * 0.20, [0., 0., 1., 1.]),
                ]),
                Scalar::Constant(0.30 + i as f32 * 0.085),
                Scalar::Constant(self.ancho * 0.52),
                Scalar::Constant(0.068),
                Scalar::Constant(0.),
                opacidad_claves(&[
                    (0, 0.),
                    (8, 0.95),
                    (c2 - entra - 1, 0.95),
                    (c2 + 7 - entra, 0.),
                ]),
                Blend::Normal,
            ));
            capas.push(capa_texto(
                &format!("anuncio:beneficio-{i}"), beneficio,
                Scalar::Animated(vec![
                    clave(0, lado * (self.ancho / 2. + 0.1), Curva::Potencia2Salida.bezier()),
                    clave(12, lado * self.ancho * 0.20, Curva::Potencia2Salida.bezier()),
                    clave(c2 + 7 - entra, lado * self.ancho * 0.20, [0., 0., 1., 1.]),
                ]),
                Scalar::Constant(0.30 + i as f32 * 0.085),
                alto_que_cabe(beneficio, 0.030, self.ancho * 0.46),
                self.texto, 0.004, entra, c2,
                opacidad_claves(&[
                    (0, 0.),
                    (8, 1.),
                    (c2 - entra - 6, 1.),
                    (c2 - entra - 1, 0.),
                ]),
                Blend::Normal,
            )?);
        }
        // Fotos: tarjetas con Ken Burns (zoom lento) y pie.
        let n_fotos = self.fotos.len().max(1) as u64;
        for (i, foto) in self.fotos.iter().enumerate() {
            let entra = c2 + (c3 - c2) * i as u64 / n_fotos;
            let sale = c2 + (c3 - c2) * (i as u64 + 1) / n_fotos;
            if sale <= entra + 10 {
                continue;
            }
            let paint = if foto.es_video {
                Paint::Video
            } else {
                Paint::Linear {
                    from: mezclar(foto.color, self.texto, 0.25),
                    to: mezclar(foto.color, [0., 0., 0.], 0.35),
                    angle: 115.,
                }
            };
            capas.push(capa_simple(
                &format!("anuncio:foto-{i}"), entra, sale,
                Shape::RoundedRect { radius: 0.06 },
                paint,
                Scalar::Constant(0.), Scalar::Constant(-0.06),
                hornear(entra, sale, 4, |t| {
                    let u = (t - entra) as f32 / (sale - entra) as f32;
                    self.ancho * 0.86 * (1. + 0.10 * u)
                }),
                hornear(entra, sale, 4, |t| {
                    let u = (t - entra) as f32 / (sale - entra) as f32;
                    0.62 * (1. + 0.10 * u)
                }),
                Scalar::Constant(0.),
                opacidad_claves(&[
                    (0, 0.),
                    (6, 1.),
                    (sale - entra - 7, 1.),
                    (sale - entra - 1, 0.),
                ]),
                Blend::Normal,
            ));
            if !foto.pie.trim().is_empty() {
                capas.push(capa_texto(
                    &format!("anuncio:foto-{i}-pie"), &foto.pie,
                    Scalar::Constant(0.), Scalar::Constant(0.32),
                    0.036, self.texto, 0.005, entra, sale,
                    opacidad_claves(&[
                        (0, 0.),
                        (8, 1.),
                        (sale - entra - 7, 1.),
                        (sale - entra - 1, 0.),
                    ]),
                    Blend::Normal,
                )?);
            }
        }
        // Cierre: marca + botón de llamada con pulso al beat.
        capas.push(capa_texto(
            "anuncio:cierre-marca", &self.marca,
            Scalar::Constant(0.), Scalar::Constant(-0.16),
            0.09, self.texto, 0.012, c3, d,
            opacidad_claves(&[(0, 0.), (8, 1.), (d - c3 - 1, 1.)]),
            Blend::Normal,
        )?);
        capas.push(capa_simple(
            "anuncio:llamada-boton", c3, d,
            Shape::RoundedRect { radius: 0.45 },
            Paint::Solid { rgb: self.acento },
            Scalar::Constant(0.), Scalar::Constant(0.08),
            hornear(c3, d, 3, |t| {
                self.ancho * 0.62
                    * (1. + 0.03 * ((t as f64 / beat) * std::f64::consts::TAU).sin() as f32)
            }),
            Scalar::Constant(0.095),
            Scalar::Constant(0.),
            opacidad_claves(&[(0, 0.), (8, 1.), (d - c3 - 1, 1.)]),
            Blend::Normal,
        ));
        capas.push(capa_texto(
            "anuncio:llamada", &self.llamada,
            Scalar::Constant(0.), Scalar::Constant(0.08),
            0.040, self.texto, 0.0055, c3, d,
            opacidad_claves(&[(0, 0.), (8, 1.), (d - c3 - 1, 1.)]),
            Blend::Normal,
        )?);
        let escena = Scene { layers: capas, shutter: 0., temporal_samples: 1, ..Default::default() };
        escena.validate().map_err(|e| format!("Anuncio de producto: {e}"))?;
        Ok((escena, vec![c1, c2, c3]))
    }
}

// ------------------------------------------------------------ revisión de diseño
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Hallazgo {
    /// P0 bloqueante … P3 pulido.
    pub severidad: u8,
    pub regla: String,
    pub detalle: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InformeDiseno {
    /// 100 sin hallazgos; cada hallazgo resta según severidad.
    pub puntaje: i32,
    pub hallazgos: Vec<Hallazgo>,
}

fn luminancia(rgb: [f32; 3]) -> f64 {
    0.2126 * rgb[0] as f64 + 0.7152 * rgb[1] as f64 + 0.0722 * rgb[2] as f64
}

/// Revisión determinista de una escena motion: reglas medibles,
/// ordenadas por severidad. No opina: mide.
pub fn revisar_diseno(escena: &Scene, ancho_lienzo: f32, fps: u32) -> InformeDiseno {
    let mut hallazgos: Vec<Hallazgo> = Vec::new();
    let mut h = |severidad: u8, regla: &str, detalle: String| {
        hallazgos.push(Hallazgo {
            severidad,
            regla: regla.into(),
            detalle,
        });
    };
    // Fondo dominante: la capa grande más temprana.
    let fondo = escena
        .layers
        .iter()
        .filter(|l| l.width.at(0.) > 1.5)
        .find_map(|l| match &l.paint {
            Paint::Solid { rgb } => Some(*rgb),
            Paint::Linear { to, .. } => Some(*to),
            _ => None,
        })
        .unwrap_or([0., 0., 0.]);
    let mut textos: Vec<(&Layer, [f32; 4])> = Vec::new();
    for capa in &escena.layers {
        let medio = (capa.start + capa.end) / 2;
        let (x, y) = (capa.x.at((medio - capa.start) as f64), capa.y.at((medio - capa.start) as f64));
        let (w, hh) = (
            capa.width.at((medio - capa.start) as f64),
            capa.height.at((medio - capa.start) as f64),
        );
        // Cliché: degradado morado→azul genérico.
        if let Paint::Linear { from, to, .. } = &capa.paint {
            let morado = |c: [f32; 3]| c[2] > 0.5 && c[0] > 0.25 && c[1] < 0.35;
            let azul = |c: [f32; 3]| c[2] > 0.6 && c[0] < 0.25;
            if (morado(*from) && azul(*to)) || (azul(*from) && morado(*to)) {
                h(3, "degradado-cliche", format!(
                    "«{}» usa el degradado morado→azul genérico; elige una paleta con punto de vista",
                    capa.id
                ));
            }
        }
        let es_texto = matches!(capa.shape, Shape::WindingStroke { .. })
            && hh < 0.16
            && [
                "texto", "lema", "marca", "tecleo", "subs:", "beneficio-",
                "llamada", "-pie", "etiqueta", "reposo", "buscador-ir",
            ]
            .iter()
            .any(|k| capa.id.contains(k))
            && !capa.id.contains("glow");
        if es_texto && capa.opacity.at((medio - capa.start) as f64) > 0.5 {
            textos.push((capa, [x - w / 2., y - hh / 2., x + w / 2., y + hh / 2.]));
            // Alto de letra (la caja incluye aire de acentos).
            if hh * 6. / 8. < 0.024 {
                h(2, "texto-pequeno", format!(
                    "«{}» mide {:.3} de letra: por debajo de 0,024 no se lee en móvil",
                    capa.id,
                    hh * 6. / 8.
                ));
            }
            if x.abs() + w / 2. > ancho_lienzo / 2. - 0.02
                || y.abs() + hh / 2. > 0.48
            {
                h(1, "fuera-de-margen", format!(
                    "«{}» toca el borde del lienzo: deja margen seguro",
                    capa.id
                ));
            }
            if let Paint::Solid { rgb } = &capa.paint {
                let (lt, lf) = (luminancia(*rgb), luminancia(fondo));
                let contraste = (lt.max(lf) + 0.05) / (lt.min(lf) + 0.05);
                if contraste < 4.5 {
                    h(1, "contraste", format!(
                        "«{}» contrasta {contraste:.1}:1 con el fondo; el mínimo legible es 4,5:1",
                        capa.id
                    ));
                }
            }
        }
        // Entradas mecánicas: opacidad lineal de principio a fin.
        if let Scalar::Animated(claves) = &capa.opacity {
            if claves.len() >= 2
                && claves.first().unwrap().value < 0.1
                && claves.last().unwrap().value > 0.9
                && claves.windows(2).all(|p| p[1].value >= p[0].value)
                && claves.iter().all(|k| k.bezier == [0., 0., 1., 1.])
                && claves.last().unwrap().frame - claves[0].frame
                    > (0.5 * fps as f64) as u64
            {
                h(3, "easing-mecanico", format!(
                    "«{}» entra con easing lineal largo: se siente mecánico, usa una curva que frene",
                    capa.id
                ));
            }
        }
    }
    // Solape de textos simultáneos.
    for i in 0..textos.len() {
        for j in i + 1..textos.len() {
            let (a, ba) = textos[i];
            let (b, bb) = textos[j];
            let solape_tiempo =
                a.end.min(b.end).saturating_sub(a.start.max(b.start));
            if solape_tiempo > 6
                && ba[0] + 0.004 < bb[2]
                && bb[0] + 0.004 < ba[2]
                && ba[1] + 0.004 < bb[3]
                && bb[1] + 0.004 < ba[3]
            {
                h(2, "textos-solapados", format!(
                    "«{}» y «{}» se solapan en pantalla y en tiempo",
                    a.id, b.id
                ));
            }
        }
    }
    hallazgos.sort_by_key(|x| x.severidad);
    hallazgos.truncate(40);
    let resta: i32 = hallazgos
        .iter()
        .map(|x| match x.severidad {
            0 => 25,
            1 => 12,
            2 => 6,
            _ => 2,
        })
        .sum();
    InformeDiseno {
        puntaje: (100 - resta).max(0),
        hallazgos,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mapa::MapaMotion;

    #[test]
    fn curvas_profesionales_medidas() {
        for curva in Curva::TODAS {
            assert!(curva.valor(0.).abs() < 1e-9, "{curva:?} no parte de 0");
            assert!((curva.valor(1.) - 1.).abs() < 1e-6, "{curva:?} no llega a 1");
        }
        // Las de salida frenan: a mitad de tiempo ya van adelantadas.
        assert!(Curva::Potencia2Salida.valor(0.5) > 0.8);
        assert!(Curva::Potencia2Entrada.valor(0.5) < 0.2);
        // Retroceso y elástica sobrepasan (asentamiento), rebote no.
        assert!(Curva::RetrocesoSalida.valor(0.7) > 1.);
        assert!((0..=100).any(|i| Curva::ElasticaSalida.valor(i as f64 / 100.) > 1.05));
        assert!((0..=100).all(|i| Curva::ReboteSalida.valor(i as f64 / 100.) <= 1.));
        // Aproximación Bézier: error acotado y declarado por curva.
        for curva in [
            Curva::Potencia1Salida,
            Curva::Potencia2Salida,
            Curva::SenoSalida,
            Curva::Potencia2Ambas,
        ] {
            assert!(
                curva.error_bezier_max() < 0.03,
                "{curva:?} error {}",
                curva.error_bezier_max()
            );
        }
        assert_eq!(
            Curva::desde_nombre("potencia2_salida"),
            Some(Curva::Potencia2Salida)
        );
    }

    #[test]
    fn director_decide_y_audita() {
        let director = Director { fps: 30, bpm: 120 };
        // La micro-interacción dura 0,20 s como en el reel.
        assert_eq!(director.duracion(Movimiento::Micro), 6);
        assert!(director.duracion(Movimiento::Salida) < director.duracion(Movimiento::Entrada));
        let plan = director.planificar(
            &[
                ("logo", Movimiento::Pop),
                ("titulo", Movimiento::Entrada),
                ("tarjeta", Movimiento::EntradaPesada),
                ("boton", Movimiento::Entrada),
            ],
            3,
            true,
        );
        // Ajustado al beat (15 cuadros) y escalonado creciente.
        assert_eq!(plan[0].inicio % 15, 0);
        assert!(plan.windows(2).all(|p| p[0].inicio < p[1].inicio));
        assert!(plan[2].anticipacion > 0 && plan[2].sobrepaso > 0.);
        assert!(director.auditar(&plan).is_empty());
        // Plan malo: todo a la vez y lentísimo → avisos.
        let malo: Vec<EntradaDirigida> = (0..4)
            .map(|i| EntradaDirigida {
                nombre: format!("e{i}"),
                inicio: 0,
                duracion: 45,
                curva: Curva::Lineal,
                anticipacion: 0,
                sobrepaso: 0.,
            })
            .collect();
        let avisos = director.auditar(&malo);
        assert!(avisos.len() >= 2, "{avisos:?}");
    }

    #[test]
    fn subtitulos_karaoke_y_pop() {
        let cues = vec![
            CueAnimado {
                inicio: 0,
                fin: 60,
                texto: "Never miss a turn".into(),
                palabras: vec![0, 15, 30, 42],
            },
            CueAnimado {
                inicio: 60,
                fin: 110,
                texto: "Llega a tiempo".into(),
                palabras: vec![],
            },
        ];
        for estilo in [
            EstiloSubtitulo::Karaoke,
            EstiloSubtitulo::Pop,
            EstiloSubtitulo::Barrido,
        ] {
            let capas = subtitulos_animados(
                &cues, estilo, 0.34, 0.045, [0.95, 0.95, 1.], [1., 0.8, 0.1], 0.5625,
            )
            .unwrap();
            let escena = Scene { layers: capas, ..Default::default() };
            escena.validate().unwrap();
        }
        let capas = subtitulos_animados(
            &cues, EstiloSubtitulo::Karaoke, 0.34, 0.045,
            [0.95, 0.95, 1.], [1., 0.8, 0.1], 0.5625,
        )
        .unwrap();
        assert_eq!(
            capas.iter().filter(|l| l.id.starts_with("subs:activa-")).count(),
            7
        );
        // Tiempos que no casan con las palabras: abstención.
        let mut mal = cues.clone();
        mal[0].palabras = vec![0, 10];
        assert!(subtitulos_animados(
            &mal, EstiloSubtitulo::Pop, 0.3, 0.04, [1.; 3], [1.; 3], 0.5625
        )
        .is_err());
    }

    #[test]
    fn producto_3d_gira_y_se_asienta() {
        for forma in [FormaProducto::Caja, FormaProducto::Bolsa, FormaProducto::Botella] {
            let mut p = Producto3D::default();
            p.forma = forma;
            let capas = p.capas(0, 150, 0., -0.04).unwrap();
            assert!(capas.len() > 30, "{forma:?}: {} capas", capas.len());
            let escena = Scene { layers: capas, ..Default::default() };
            escena.validate().unwrap();
        }
        // Al final del giro el frente (etiqueta) está visible.
        let p = Producto3D::default();
        let capas = p.capas(0, 150, 0., -0.04).unwrap();
        let etiqueta = capas.iter().find(|l| l.id == "producto:etiqueta").unwrap();
        assert!(etiqueta.opacity.at(149.) > 0.9);
        // A mitad de giro (de espaldas) la etiqueta se oculta.
        let minima = (0..150)
            .map(|t| etiqueta.opacity.at(t as f64))
            .fold(1f32, f32::min);
        assert!(minima < 0.1);
    }

    #[test]
    fn anuncio_desde_logo_y_fotos() {
        let anuncio = AnuncioProducto::default();
        let (escena, cortes) = anuncio.generar().unwrap();
        assert_eq!(cortes.len(), 3);
        for &c in &cortes {
            assert_eq!(c % 15, 0, "corte {c} fuera del beat");
        }
        assert!(escena.layers.iter().any(|l| l.id == "anuncio:marca"));
        assert!(escena.layers.iter().any(|l| l.id.starts_with("producto:cara-")));
        assert_eq!(
            escena.layers.iter().filter(|l| l.id.starts_with("anuncio:foto-") && !l.id.contains("pie")).count(),
            3
        );
        assert!(escena.layers.iter().any(|l| l.id == "anuncio:llamada"));
        // Determinista.
        let (otra, _) = anuncio.generar().unwrap();
        assert_eq!(
            serde_json::to_string(&escena).unwrap(),
            serde_json::to_string(&otra).unwrap()
        );
        // Foto como capa de video del editor.
        let mut con_video = anuncio.clone();
        con_video.fotos[0].es_video = true;
        let (escena, _) = con_video.generar().unwrap();
        assert!(escena.layers.iter().any(|l| l.paint.uses_video()));
    }

    #[test]
    fn revision_de_diseno_determinista() {
        // La escena del anuncio y la del mapa pasan sin P0/P1 graves.
        let (anuncio, _) = AnuncioProducto::default().generar().unwrap();
        let informe = revisar_diseno(&anuncio, 0.5625, 30);
        assert!(
            informe.hallazgos.iter().all(|x| x.severidad >= 2),
            "{informe:?}"
        );
        let (mapa, _) = MapaMotion::default().generar().unwrap();
        let informe_mapa = revisar_diseno(&mapa, 0.5625, 30);
        assert!(informe_mapa.puntaje >= 60, "{informe_mapa:?}");
        // Escena con clichés: degradado morado→azul + texto ilegible.
        let mala = Scene {
            layers: vec![
                capa_simple(
                    "fondo", 0, 90, Shape::RoundedRect { radius: 0. },
                    Paint::Linear { from: [0.5, 0.1, 0.9], to: [0.1, 0.2, 0.95], angle: 90. },
                    Scalar::Constant(0.), Scalar::Constant(0.),
                    Scalar::Constant(2.6), Scalar::Constant(2.6),
                    Scalar::Constant(0.), Scalar::Constant(1.), Blend::Normal,
                ),
                capa_texto(
                    "texto-gris", "Hola",
                    Scalar::Constant(0.), Scalar::Constant(0.),
                    0.02, [0.3, 0.3, 0.35], 0.004, 0, 90,
                    Scalar::Constant(1.), Blend::Normal,
                )
                .unwrap(),
            ],
            ..Default::default()
        };
        let informe = revisar_diseno(&mala, 0.5625, 30);
        assert!(informe.puntaje < 90);
        assert!(informe.hallazgos.iter().any(|x| x.regla == "degradado-cliche"));
        assert!(informe.hallazgos.iter().any(|x| x.regla == "texto-pequeno"));
        // Determinista: mismo informe dos veces.
        assert_eq!(informe, revisar_diseno(&mala, 0.5625, 30));
    }
}
