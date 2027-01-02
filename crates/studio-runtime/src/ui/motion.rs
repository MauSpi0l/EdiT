//! Controles vivos: movimiento de interfaz interrumpible y reproducible.
//!
//! Módulo puro (sin egui, sin reloj, sin E/S): la GUI le pasa `dt`, tiempos
//! de gesto y rects de layout; aquí solo hay matemática determinista.
//! Sin dependencias nuevas: solo `serde` (ya presente en el crate) para que
//! las specs sean serializables e inspeccionables.
//!
//! Dos modos de ejecución, deliberadamente distintos:
//!
//! * **Live Physics** ([`LivePhysics`]): estado vivo que avanza con el `dt`
//!   real de cada frame. Interrumpir (retarget, agarrar, soltar con la
//!   velocidad del gesto) nunca produce salto: el spring se re-ancla en el
//!   `(valor, velocidad)` exactos del instante de la interrupción.
//! * **Deterministic Scrub** ([`DeterministicScrub`]): función pura del
//!   tiempo. `sample(t)` no depende del historial de muestreo ni del orden
//!   de las llamadas, así que el mismo `t` da el mismo resultado bit a bit
//!   en preview, en export y tras serializar/deserializar la spec. Es el
//!   modo para todo lo que deba reproducirse (journal, render, tests).
//!
//! El spring se evalúa con la solución cerrada del oscilador amortiguado
//! (subamortiguado / crítico / sobreamortiguado), no integrando paso a paso:
//! por eso interrumpir preserva la velocidad exactamente y el scrub es
//! reproducible sin importar cómo se trocee el tiempo.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

// ---------------------------------------------------------------- errores

#[derive(Clone, Debug, PartialEq)]
pub enum MotionError {
    /// Un campo debe ser finito (no NaN ni infinito).
    NonFinite(&'static str),
    /// Un campo debe ser > 0.
    NonPositive(&'static str),
    /// Un campo debe ser >= 0.
    Negative(&'static str),
    /// Eventos de scrub no ordenados por tiempo creciente.
    UnsortedEvents,
    /// Dos canales de una composición comparten nombre.
    DuplicateChannel(String),
    /// Nombre de canal vacío.
    EmptyChannelName,
    /// Fallo al (de)serializar una spec.
    Serialization(String),
}

impl fmt::Display for MotionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite(field) => write!(f, "{field} debe ser finito"),
            Self::NonPositive(field) => write!(f, "{field} debe ser > 0"),
            Self::Negative(field) => write!(f, "{field} debe ser >= 0"),
            Self::UnsortedEvents => write!(f, "eventos de scrub desordenados"),
            Self::DuplicateChannel(name) => write!(f, "canal duplicado: {name}"),
            Self::EmptyChannelName => write!(f, "nombre de canal vacío"),
            Self::Serialization(msg) => write!(f, "serialización: {msg}"),
        }
    }
}

impl std::error::Error for MotionError {}

pub type MotionResult<T> = Result<T, MotionError>;

fn finite(field: &'static str, value: f64) -> MotionResult<f64> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(MotionError::NonFinite(field))
    }
}

// ---------------------------------------------------------------- geometría

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn length(self) -> f64 {
        self.x.hypot(self.y)
    }

    fn validate(self, field: &'static str) -> MotionResult<()> {
        finite(field, self.x)?;
        finite(field, self.y)?;
        Ok(())
    }
}

impl std::ops::Add for Vec2 {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl std::ops::Sub for Vec2 {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl std::ops::Mul<f64> for Vec2 {
    type Output = Self;
    fn mul(self, rhs: f64) -> Self {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

/// Rect de layout en píxeles lógicos (el espacio que use la GUI).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn position(self) -> Vec2 {
        Vec2::new(self.x, self.y)
    }

    pub fn size(self) -> Vec2 {
        Vec2::new(self.width, self.height)
    }

    pub fn center(self) -> Vec2 {
        Vec2::new(self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    /// Interpolación lineal componente a componente. Los extremos son
    /// exactos bit a bit (`p == 0` devuelve `self`, `p == 1` devuelve
    /// `other`), condición necesaria para que FLIP no tiemble al asentarse.
    /// `p` puede salir de `[0, 1]` (overshoot de un spring subamortiguado).
    pub fn lerp(self, other: Self, p: f64) -> Self {
        if p == 0.0 {
            return self;
        }
        if p == 1.0 {
            return other;
        }
        Self::new(
            self.x + (other.x - self.x) * p,
            self.y + (other.y - self.y) * p,
            self.width + (other.width - self.width) * p,
            self.height + (other.height - self.height) * p,
        )
    }

    fn validate(self) -> MotionResult<()> {
        finite("rect.x", self.x)?;
        finite("rect.y", self.y)?;
        finite("rect.width", self.width)?;
        finite("rect.height", self.height)?;
        if self.width < 0.0 {
            return Err(MotionError::Negative("rect.width"));
        }
        if self.height < 0.0 {
            return Err(MotionError::Negative("rect.height"));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- spring

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DampingRegime {
    /// ζ < 1: oscila y sobrepasa el objetivo.
    Underdamped,
    /// ζ = 1: llega lo antes posible sin sobrepasar.
    CriticallyDamped,
    /// ζ > 1: llega sin sobrepasar, más lento que el crítico.
    Overdamped,
}

/// Parámetros físicos del spring: `m·x'' = -k·(x - objetivo) - c·x'`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpringParams {
    pub stiffness: f64,
    pub damping: f64,
    pub mass: f64,
}

impl SpringParams {
    pub fn new(stiffness: f64, damping: f64, mass: f64) -> MotionResult<Self> {
        let params = Self {
            stiffness,
            damping,
            mass,
        };
        params.validate()?;
        Ok(params)
    }

    /// Parametrización de diseño: `response_secs` es el periodo natural
    /// (tiempo característico de respuesta) y `damping_ratio` es ζ
    /// (1 = crítico, < 1 rebota). Masa 1.
    pub fn from_response(response_secs: f64, damping_ratio: f64) -> MotionResult<Self> {
        finite("response_secs", response_secs)?;
        finite("damping_ratio", damping_ratio)?;
        if response_secs <= 0.0 {
            return Err(MotionError::NonPositive("response_secs"));
        }
        if damping_ratio < 0.0 {
            return Err(MotionError::Negative("damping_ratio"));
        }
        let omega = std::f64::consts::TAU / response_secs;
        Self::new(omega * omega, 2.0 * damping_ratio * omega, 1.0)
    }

    pub fn with_damping_ratio(stiffness: f64, damping_ratio: f64, mass: f64) -> MotionResult<Self> {
        finite("stiffness", stiffness)?;
        finite("damping_ratio", damping_ratio)?;
        finite("mass", mass)?;
        if stiffness <= 0.0 {
            return Err(MotionError::NonPositive("stiffness"));
        }
        if mass <= 0.0 {
            return Err(MotionError::NonPositive("mass"));
        }
        if damping_ratio < 0.0 {
            return Err(MotionError::Negative("damping_ratio"));
        }
        Ok(Self {
            stiffness,
            damping: 2.0 * damping_ratio * (stiffness * mass).sqrt(),
            mass,
        })
    }

    /// Suave, sin rebote: paneles que se abren/cierran.
    pub fn gentle() -> Self {
        Self::from_response(0.55, 1.0).expect("preset válido")
    }

    /// Rápido con un toque de vida: controles, toggles, selección.
    pub fn snappy() -> Self {
        Self::from_response(0.35, 0.85).expect("preset válido")
    }

    /// Rebote visible: arrastrar y soltar, elementos que "aterrizan".
    pub fn bouncy() -> Self {
        Self::from_response(0.5, 0.55).expect("preset válido")
    }

    pub fn validate(&self) -> MotionResult<()> {
        finite("stiffness", self.stiffness)?;
        finite("damping", self.damping)?;
        finite("mass", self.mass)?;
        if self.stiffness <= 0.0 {
            return Err(MotionError::NonPositive("stiffness"));
        }
        if self.mass <= 0.0 {
            return Err(MotionError::NonPositive("mass"));
        }
        if self.damping < 0.0 {
            return Err(MotionError::Negative("damping"));
        }
        Ok(())
    }

    /// Frecuencia angular natural ω = √(k/m), rad/s.
    pub fn omega(&self) -> f64 {
        (self.stiffness / self.mass).sqrt()
    }

    /// Razón de amortiguamiento ζ = c / (2√(k·m)).
    pub fn damping_ratio(&self) -> f64 {
        self.damping / (2.0 * (self.stiffness * self.mass).sqrt())
    }

    pub fn regime(&self) -> DampingRegime {
        let zeta = self.damping_ratio();
        if (zeta - 1.0).abs() < 1e-9 {
            DampingRegime::CriticallyDamped
        } else if zeta < 1.0 {
            DampingRegime::Underdamped
        } else {
            DampingRegime::Overdamped
        }
    }

    /// Fracción de sobrepaso del primer pico (0 si no oscila).
    pub fn overshoot_ratio(&self) -> f64 {
        let zeta = self.damping_ratio();
        if zeta >= 1.0 {
            0.0
        } else {
            (-std::f64::consts::PI * zeta / (1.0 - zeta * zeta).sqrt()).exp()
        }
    }

    /// Estimación del tiempo hasta que la envolvente cae bajo `epsilon`
    /// partiendo de `distance` con velocidad inicial `velocity`.
    /// `None` si ζ = 0 (oscila para siempre, nunca se asienta).
    pub fn estimated_settle_secs(&self, distance: f64, velocity: f64, epsilon: f64) -> Option<f64> {
        let zeta = self.damping_ratio();
        if zeta == 0.0 || epsilon <= 0.0 {
            return None;
        }
        let omega = self.omega();
        // Polo dominante (el que decae más lento) según el régimen.
        let rate = if zeta > 1.0 {
            omega * (zeta - (zeta * zeta - 1.0).sqrt())
        } else {
            zeta * omega
        };
        let amplitude = distance.abs() + velocity.abs() / omega;
        if amplitude <= epsilon {
            return Some(0.0);
        }
        Some((amplitude / epsilon).ln() / rate)
    }
}

/// Solución cerrada del oscilador amortiguado anclado en
/// `(anchor_value, anchor_velocity)` en `t = 0`, evaluada en `elapsed`.
/// Función pura: mismos argumentos, mismo resultado bit a bit.
fn eval_spring(
    params: &SpringParams,
    anchor_value: f64,
    anchor_velocity: f64,
    target: f64,
    elapsed: f64,
) -> (f64, f64) {
    if elapsed == 0.0 {
        return (anchor_value, anchor_velocity);
    }
    let omega = params.omega();
    let zeta = params.damping_ratio();
    let y0 = anchor_value - target;
    let v0 = anchor_velocity;
    let (y, v) = match params.regime() {
        DampingRegime::Underdamped => {
            let a = zeta * omega;
            let wd = omega * (1.0 - zeta * zeta).sqrt();
            let b = (v0 + a * y0) / wd;
            let decay = (-a * elapsed).exp();
            let (sin, cos) = (wd * elapsed).sin_cos();
            (
                decay * (y0 * cos + b * sin),
                decay * (-a * (y0 * cos + b * sin) + (-y0 * wd * sin + b * wd * cos)),
            )
        }
        DampingRegime::CriticallyDamped => {
            let decay = (-omega * elapsed).exp();
            let drift = v0 + omega * y0;
            (
                decay * (y0 + drift * elapsed),
                decay * (v0 - omega * drift * elapsed),
            )
        }
        DampingRegime::Overdamped => {
            let root = (zeta * zeta - 1.0).sqrt();
            let r1 = -omega * (zeta - root);
            let r2 = -omega * (zeta + root);
            let a = (v0 - r2 * y0) / (r1 - r2);
            let b = y0 - a;
            let e1 = (r1 * elapsed).exp();
            let e2 = (r2 * elapsed).exp();
            (a * e1 + b * e2, a * r1 * e1 + b * r2 * e2)
        }
    };
    (target + y, v)
}

/// Muestra instantánea de un canal de movimiento.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub value: f64,
    pub velocity: f64,
    /// Asentado: valor clavado en el objetivo y velocidad 0 exactos.
    pub settled: bool,
}

const DEFAULT_SETTLE_EPSILON: f64 = 1e-3;

/// Spring vivo e interrumpible.
///
/// Invariante central: [`Spring::retarget`] (y `set_value`/`release`) solo
/// cambia el ancla y el objetivo; `value` y `velocity` quedan intactos bit a
/// bit, así que interrumpir a mitad de vuelo no salta ni frena en seco.
#[derive(Clone, Debug)]
pub struct Spring {
    params: SpringParams,
    target: f64,
    anchor_value: f64,
    anchor_velocity: f64,
    elapsed: f64,
    value: f64,
    velocity: f64,
    settled: bool,
    settle_epsilon: f64,
}

impl Spring {
    pub fn new(params: SpringParams, from: f64, target: f64) -> MotionResult<Self> {
        Self::with_velocity(params, from, 0.0, target)
    }

    pub fn with_velocity(
        params: SpringParams,
        from: f64,
        velocity: f64,
        target: f64,
    ) -> MotionResult<Self> {
        params.validate()?;
        finite("from", from)?;
        finite("velocity", velocity)?;
        finite("target", target)?;
        let mut spring = Self {
            params,
            target,
            anchor_value: from,
            anchor_velocity: velocity,
            elapsed: 0.0,
            value: from,
            velocity,
            settled: false,
            settle_epsilon: DEFAULT_SETTLE_EPSILON,
        };
        spring.refresh_settled();
        Ok(spring)
    }

    /// Umbral de asentamiento: se asienta cuando |valor − objetivo| y
    /// |velocidad| bajan de `epsilon` (en las unidades del canal; para
    /// píxeles, 0.01 es subpíxel).
    pub fn with_settle_epsilon(mut self, epsilon: f64) -> MotionResult<Self> {
        finite("settle_epsilon", epsilon)?;
        if epsilon <= 0.0 {
            return Err(MotionError::NonPositive("settle_epsilon"));
        }
        self.settle_epsilon = epsilon;
        self.refresh_settled();
        Ok(self)
    }

    pub fn params(&self) -> SpringParams {
        self.params
    }

    pub fn value(&self) -> f64 {
        self.value
    }

    pub fn velocity(&self) -> f64 {
        self.velocity
    }

    pub fn target(&self) -> f64 {
        self.target
    }

    pub fn is_settled(&self) -> bool {
        self.settled
    }

    pub fn sample(&self) -> Sample {
        Sample {
            value: self.value,
            velocity: self.velocity,
            settled: self.settled,
        }
    }

    fn refresh_settled(&mut self) {
        if (self.value - self.target).abs() <= self.settle_epsilon
            && self.velocity.abs() <= self.settle_epsilon
        {
            self.value = self.target;
            self.velocity = 0.0;
            self.anchor_value = self.target;
            self.anchor_velocity = 0.0;
            self.elapsed = 0.0;
            self.settled = true;
        } else {
            self.settled = false;
        }
    }

    /// Avanza `dt` segundos (el dt real del frame). `dt <= 0` o no finito
    /// no mueve nada. Como la evaluación es analítica desde el ancla, un
    /// `dt` grande (frame perdido) no desestabiliza el spring.
    pub fn advance(&mut self, dt: f64) -> Sample {
        if self.settled || !dt.is_finite() || dt <= 0.0 {
            return self.sample();
        }
        self.elapsed += dt;
        let (value, velocity) = eval_spring(
            &self.params,
            self.anchor_value,
            self.anchor_velocity,
            self.target,
            self.elapsed,
        );
        self.value = value;
        self.velocity = velocity;
        self.refresh_settled();
        self.sample()
    }

    /// Interrupción: nuevo objetivo conservando valor y velocidad exactos.
    pub fn retarget(&mut self, target: f64) -> MotionResult<()> {
        finite("target", target)?;
        self.anchor_value = self.value;
        self.anchor_velocity = self.velocity;
        self.elapsed = 0.0;
        self.target = target;
        self.refresh_settled();
        Ok(())
    }

    /// Interrupción cambiando también la física (p. ej. de `gentle` a
    /// `bouncy` al soltar), conservando valor y velocidad exactos.
    pub fn retarget_with_params(&mut self, params: SpringParams, target: f64) -> MotionResult<()> {
        params.validate()?;
        self.params = params;
        self.retarget(target)
    }

    /// El usuario agarra el control y lo arrastra: el valor sigue al dedo
    /// y la velocidad queda registrada para soltar sin salto.
    pub fn set_value(&mut self, value: f64, velocity: f64) -> MotionResult<()> {
        finite("value", value)?;
        finite("velocity", velocity)?;
        self.value = value;
        self.velocity = velocity;
        self.anchor_value = value;
        self.anchor_velocity = velocity;
        self.elapsed = 0.0;
        self.target = value;
        self.refresh_settled();
        Ok(())
    }

    /// Suelta con la velocidad del gesto hacia `target`.
    pub fn release(&mut self, velocity: f64, target: f64) -> MotionResult<()> {
        finite("velocity", velocity)?;
        finite("target", target)?;
        self.velocity = velocity;
        self.anchor_value = self.value;
        self.anchor_velocity = velocity;
        self.elapsed = 0.0;
        self.target = target;
        self.refresh_settled();
        Ok(())
    }
}

// ---------------------------------------------------------------- gesto

/// Velocidad de gesto por regresión lineal sobre una ventana reciente.
///
/// La regresión (frente a la diferencia finita entre las dos últimas
/// muestras) reparte el ruido del digitalizador entre todas las muestras
/// de la ventana; con movimiento rectilíneo uniforme devuelve la velocidad
/// exacta. Determinista: mismas muestras, misma velocidad bit a bit.
#[derive(Clone, Debug)]
pub struct GestureTracker {
    window_secs: f64,
    samples: Vec<(f64, Vec2)>,
}

const GESTURE_MAX_SAMPLES: usize = 128;

impl GestureTracker {
    /// `window_secs`: cuánto pasado cuenta para la velocidad (0.08–0.12 s
    /// es lo habitual para soltar con inercia).
    pub fn new(window_secs: f64) -> MotionResult<Self> {
        finite("window_secs", window_secs)?;
        if window_secs <= 0.0 {
            return Err(MotionError::NonPositive("window_secs"));
        }
        Ok(Self {
            window_secs,
            samples: Vec::new(),
        })
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }

    pub fn sample_count(&self) -> usize {
        self.samples.len()
    }

    pub fn position(&self) -> Option<Vec2> {
        self.samples.last().map(|(_, pos)| *pos)
    }

    /// Registra una muestra. Devuelve `false` (y no registra) si el tiempo
    /// no crece estrictamente o algo no es finito: un reloj que retrocede
    /// no debe envenenar la velocidad.
    pub fn push(&mut self, time: f64, position: Vec2) -> bool {
        if !time.is_finite() || position.validate("gesture.position").is_err() {
            return false;
        }
        if let Some((last_time, _)) = self.samples.last() {
            if time <= *last_time {
                return false;
            }
        }
        self.samples.push((time, position));
        let cutoff = time - self.window_secs;
        self.samples.retain(|(t, _)| *t >= cutoff);
        if self.samples.len() > GESTURE_MAX_SAMPLES {
            let excess = self.samples.len() - GESTURE_MAX_SAMPLES;
            self.samples.drain(..excess);
        }
        true
    }

    /// Velocidad en el instante de la última muestra (unidades/s).
    pub fn velocity(&self) -> Vec2 {
        match self.samples.last() {
            Some((last_time, _)) => self.velocity_at(*last_time),
            None => Vec2::ZERO,
        }
    }

    /// Velocidad estimada en `now`. Si el dedo lleva parado más que la
    /// ventana, la velocidad es 0: soltar tras una pausa no lanza.
    pub fn velocity_at(&self, now: f64) -> Vec2 {
        let cutoff = now - self.window_secs;
        let window: Vec<&(f64, Vec2)> = self
            .samples
            .iter()
            .filter(|(t, _)| *t >= cutoff && *t <= now)
            .collect();
        if window.len() < 2 {
            return Vec2::ZERO;
        }
        let n = window.len() as f64;
        let mean_t = window.iter().map(|(t, _)| t).sum::<f64>() / n;
        let mean_p = window.iter().fold(Vec2::ZERO, |acc, (_, p)| acc + *p) * (1.0 / n);
        let mut denom = 0.0;
        let mut numer = Vec2::ZERO;
        for (t, p) in &window {
            let dt = t - mean_t;
            denom += dt * dt;
            numer = numer + (*p - mean_p) * dt;
        }
        if denom == 0.0 {
            return Vec2::ZERO;
        }
        numer * (1.0 / denom)
    }

    /// Dónde aterrizaría el gesto si siguiera con decaimiento exponencial
    /// de tasa `decay_rate` (1/s): posición + velocidad / decay_rate.
    /// Es la proyección clásica para decidir el snap al soltar.
    pub fn projected_position(&self, decay_rate: f64) -> Option<Vec2> {
        let position = self.position()?;
        if !decay_rate.is_finite() || decay_rate <= 0.0 {
            return Some(position);
        }
        Some(position + self.velocity() * (1.0 / decay_rate))
    }
}

/// Candidato de snap más cercano a `projected`. Empates: gana el primero
/// declarado, para que el resultado sea estable entre frames.
pub fn snap_target(projected: f64, candidates: &[f64]) -> Option<f64> {
    let mut best: Option<f64> = None;
    for &candidate in candidates {
        if !candidate.is_finite() {
            continue;
        }
        match best {
            None => best = Some(candidate),
            Some(current) if (candidate - projected).abs() < (current - projected).abs() => {
                best = Some(candidate);
            }
            _ => {}
        }
    }
    best
}

/// Objetivo al soltar en 1D: proyecta con decaimiento y ajusta al snap
/// más cercano; sin candidatos, aterriza en la proyección.
pub fn fling_target(value: f64, velocity: f64, decay_rate: f64, candidates: &[f64]) -> f64 {
    let projected = if decay_rate.is_finite() && decay_rate > 0.0 {
        value + velocity / decay_rate
    } else {
        value
    };
    snap_target(projected, candidates).unwrap_or(projected)
}

// ---------------------------------------------------------------- FLIP

/// Transformación de inversión FLIP: se aplica sobre el elemento ya
/// colocado en su rect final (`last`) para que parezca estar en el
/// intermedio. Origen en la esquina superior izquierda del rect final.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlipTransform {
    pub translate: Vec2,
    pub scale: Vec2,
}

/// FLIP (First, Last, Invert, Play) como geometría pura: dados el rect
/// inicial y el final, produce el rect renderizado y la transformada de
/// inversión para cualquier progreso `p` (0 = first, 1 = last; `p` puede
/// sobrepasar por el overshoot de un spring).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Flip {
    pub first: Rect,
    pub last: Rect,
}

impl Flip {
    pub fn new(first: Rect, last: Rect) -> MotionResult<Self> {
        first.validate()?;
        last.validate()?;
        Ok(Self { first, last })
    }

    pub fn rendered(&self, progress: f64) -> Rect {
        self.first.lerp(self.last, progress)
    }

    /// Inversión: translate/scale que, aplicados al elemento en `last`,
    /// lo dejan exactamente en `rendered(progress)`. Con tamaño final 0
    /// en un eje la escala de ese eje es 1 (un elemento de tamaño 0 no
    /// puede escalar a nada; `rendered` sigue dando el rect correcto).
    pub fn invert(&self, progress: f64) -> FlipTransform {
        let rendered = self.rendered(progress);
        FlipTransform {
            translate: rendered.position() - self.last.position(),
            scale: Vec2::new(
                if self.last.width > 0.0 {
                    rendered.width / self.last.width
                } else {
                    1.0
                },
                if self.last.height > 0.0 {
                    rendered.height / self.last.height
                } else {
                    1.0
                },
            ),
        }
    }
}

/// Resultado de comparar dos layouts por id: qué elementos hacen FLIP,
/// cuáles entran (solo en el layout final) y cuáles salen (solo en el
/// inicial). Orden determinista por id (BTreeMap).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayoutDiff {
    pub flips: Vec<(String, Flip)>,
    pub entering: Vec<String>,
    pub exiting: Vec<String>,
}

pub fn diff_layouts(
    first: &BTreeMap<String, Rect>,
    last: &BTreeMap<String, Rect>,
) -> MotionResult<LayoutDiff> {
    let mut diff = LayoutDiff::default();
    for (id, first_rect) in first {
        match last.get(id) {
            Some(last_rect) => diff
                .flips
                .push((id.clone(), Flip::new(*first_rect, *last_rect)?)),
            None => diff.exiting.push(id.clone()),
        }
    }
    for id in last.keys() {
        if !first.contains_key(id) {
            diff.entering.push(id.clone());
        }
    }
    Ok(diff)
}

/// Velocidad actual de un [`FlipSpring`], por componente.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlipVelocity {
    pub position: Vec2,
    pub size: Vec2,
}

/// FLIP vivo: un spring por componente del rect (x, y, ancho, alto).
/// Interrumpir con un nuevo layout destino conserva la velocidad de cada
/// componente exactamente — el elemento no frena ni salta aunque el layout
/// cambie a mitad de la animación.
#[derive(Clone, Debug)]
pub struct FlipSpring {
    flip: Flip,
    x: Spring,
    y: Spring,
    width: Spring,
    height: Spring,
}

impl FlipSpring {
    pub fn new(params: SpringParams, first: Rect, last: Rect) -> MotionResult<Self> {
        let flip = Flip::new(first, last)?;
        Ok(Self {
            flip,
            x: Spring::new(params, first.x, last.x)?,
            y: Spring::new(params, first.y, last.y)?,
            width: Spring::new(params, first.width, last.width)?,
            height: Spring::new(params, first.height, last.height)?,
        })
    }

    pub fn flip(&self) -> Flip {
        self.flip
    }

    pub fn rendered(&self) -> Rect {
        Rect::new(
            self.x.value(),
            self.y.value(),
            self.width.value(),
            self.height.value(),
        )
    }

    pub fn velocity(&self) -> FlipVelocity {
        FlipVelocity {
            position: Vec2::new(self.x.velocity(), self.y.velocity()),
            size: Vec2::new(self.width.velocity(), self.height.velocity()),
        }
    }

    pub fn is_settled(&self) -> bool {
        self.x.is_settled()
            && self.y.is_settled()
            && self.width.is_settled()
            && self.height.is_settled()
    }

    /// Transformada de inversión respecto al rect final actual.
    pub fn transform(&self) -> FlipTransform {
        let rendered = self.rendered();
        FlipTransform {
            translate: rendered.position() - self.flip.last.position(),
            scale: Vec2::new(
                if self.flip.last.width > 0.0 {
                    rendered.width / self.flip.last.width
                } else {
                    1.0
                },
                if self.flip.last.height > 0.0 {
                    rendered.height / self.flip.last.height
                } else {
                    1.0
                },
            ),
        }
    }

    pub fn advance(&mut self, dt: f64) -> Rect {
        self.x.advance(dt);
        self.y.advance(dt);
        self.width.advance(dt);
        self.height.advance(dt);
        self.rendered()
    }

    /// Nuevo layout destino a mitad de vuelo, sin salto ni pérdida de
    /// velocidad en ningún componente.
    pub fn retarget(&mut self, new_last: Rect) -> MotionResult<()> {
        new_last.validate()?;
        self.flip = Flip {
            first: self.rendered(),
            last: new_last,
        };
        self.x.retarget(new_last.x)?;
        self.y.retarget(new_last.y)?;
        self.width.retarget(new_last.width)?;
        self.height.retarget(new_last.height)?;
        Ok(())
    }
}

// ---------------------------------------------------------------- modos

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MotionMode {
    /// Física viva: avanza con el dt real, interrumpible por el usuario.
    Live,
    /// Scrub determinista: función pura del tiempo, reproducible bit a bit.
    DeterministicScrub,
}

/// Retarget programado dentro de un scrub (tiempo relativo al inicio,
/// tras el delay). En ese instante el spring se re-ancla con el valor y la
/// velocidad analíticos exactos: interrumpir también dentro del scrub.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScrubEvent {
    pub at: f64,
    pub target: f64,
}

/// Scrub determinista: `sample(t)` es una función pura de la spec y de `t`.
/// No hay estado mutable: muestrear en cualquier orden, repetir, clonar o
/// pasar por JSON da exactamente los mismos bits. Antes del delay (o con
/// `t < delay`) el canal espera en `from` con velocidad 0.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeterministicScrub {
    pub params: SpringParams,
    pub from: f64,
    pub initial_velocity: f64,
    pub target: f64,
    pub delay: f64,
    pub events: Vec<ScrubEvent>,
    pub settle_epsilon: f64,
}

impl DeterministicScrub {
    pub fn new(
        params: SpringParams,
        from: f64,
        initial_velocity: f64,
        target: f64,
    ) -> MotionResult<Self> {
        let scrub = Self {
            params,
            from,
            initial_velocity,
            target,
            delay: 0.0,
            events: Vec::new(),
            settle_epsilon: DEFAULT_SETTLE_EPSILON,
        };
        scrub.validate()?;
        Ok(scrub)
    }

    pub fn validate(&self) -> MotionResult<()> {
        self.params.validate()?;
        finite("from", self.from)?;
        finite("initial_velocity", self.initial_velocity)?;
        finite("target", self.target)?;
        finite("delay", self.delay)?;
        finite("settle_epsilon", self.settle_epsilon)?;
        if self.delay < 0.0 {
            return Err(MotionError::Negative("delay"));
        }
        if self.settle_epsilon <= 0.0 {
            return Err(MotionError::NonPositive("settle_epsilon"));
        }
        let mut previous = 0.0;
        for event in &self.events {
            finite("event.at", event.at)?;
            finite("event.target", event.target)?;
            if event.at < 0.0 {
                return Err(MotionError::Negative("event.at"));
            }
            if event.at < previous {
                return Err(MotionError::UnsortedEvents);
            }
            previous = event.at;
        }
        Ok(())
    }

    /// Muestra pura en el tiempo absoluto `time` (segundos desde el inicio
    /// de la composición; el delay se descuenta dentro).
    pub fn sample(&self, time: f64) -> Sample {
        let local = time - self.delay;
        if !local.is_finite() || local < 0.0 {
            return Sample {
                value: self.from,
                velocity: 0.0,
                settled: false,
            };
        }
        // Pliega los eventos ya vencidos re-anclando analíticamente; el
        // ancla final evalúa el resto. Sin estado entre llamadas.
        let mut anchor_value = self.from;
        let mut anchor_velocity = self.initial_velocity;
        let mut anchor_time = 0.0;
        let mut target = self.target;
        for event in &self.events {
            if event.at > local {
                break;
            }
            let (value, velocity) = eval_spring(
                &self.params,
                anchor_value,
                anchor_velocity,
                target,
                event.at - anchor_time,
            );
            anchor_value = value;
            anchor_velocity = velocity;
            anchor_time = event.at;
            target = event.target;
        }
        let (value, velocity) = eval_spring(
            &self.params,
            anchor_value,
            anchor_velocity,
            target,
            local - anchor_time,
        );
        if (value - target).abs() <= self.settle_epsilon && velocity.abs() <= self.settle_epsilon {
            Sample {
                value: target,
                velocity: 0.0,
                settled: true,
            }
        } else {
            Sample {
                value,
                velocity,
                settled: false,
            }
        }
    }
}

/// Física viva de un canal 1D con gesto: avanzar con dt real, arrastrar
/// siguiendo al dedo y soltar con la velocidad medida (con snap opcional).
#[derive(Clone, Debug)]
pub struct LivePhysics {
    spring: Spring,
    gesture: GestureTracker,
    pending_delay: f64,
}

impl LivePhysics {
    pub fn new(params: SpringParams, from: f64, target: f64) -> MotionResult<Self> {
        Ok(Self {
            spring: Spring::new(params, from, target)?,
            gesture: GestureTracker::new(0.1)?,
            pending_delay: 0.0,
        })
    }

    pub fn mode(&self) -> MotionMode {
        MotionMode::Live
    }

    pub fn sample(&self) -> Sample {
        self.spring.sample()
    }

    pub fn value(&self) -> f64 {
        self.spring.value()
    }

    pub fn velocity(&self) -> f64 {
        self.spring.velocity()
    }

    pub fn is_settled(&self) -> bool {
        self.spring.is_settled() && self.pending_delay <= 0.0
    }

    /// Espera antes de empezar a moverse (stagger en vivo). Agarrar el
    /// control cancela la espera.
    pub fn set_delay(&mut self, delay: f64) -> MotionResult<()> {
        finite("delay", delay)?;
        if delay < 0.0 {
            return Err(MotionError::Negative("delay"));
        }
        self.pending_delay = delay;
        Ok(())
    }

    pub fn advance(&mut self, dt: f64) -> Sample {
        if !dt.is_finite() || dt <= 0.0 {
            return self.spring.sample();
        }
        if self.pending_delay > 0.0 {
            if dt < self.pending_delay {
                self.pending_delay -= dt;
                return self.spring.sample();
            }
            let rest = dt - self.pending_delay;
            self.pending_delay = 0.0;
            return self.spring.advance(rest);
        }
        self.spring.advance(dt)
    }

    /// Interrupción programática: nuevo objetivo, velocidad preservada.
    pub fn retarget(&mut self, target: f64) -> MotionResult<()> {
        self.pending_delay = 0.0;
        self.spring.retarget(target)
    }

    /// Arrastre: el valor sigue al dedo en el instante `time`; la
    /// velocidad del gesto se va midiendo para el momento de soltar.
    pub fn drag_to(&mut self, time: f64, value: f64) -> MotionResult<()> {
        finite("value", value)?;
        self.pending_delay = 0.0;
        self.gesture.push(time, Vec2::new(value, 0.0));
        let velocity = self.gesture.velocity().x;
        self.spring.set_value(value, velocity)
    }

    /// Suelta: la velocidad medida del gesto entra en el spring y el
    /// objetivo es el snap más cercano a la proyección con decaimiento
    /// (sin candidatos, la propia proyección). Devuelve el objetivo.
    pub fn release(&mut self, decay_rate: f64, candidates: &[f64]) -> MotionResult<f64> {
        let velocity = self.gesture.velocity().x;
        let target = fling_target(self.spring.value(), velocity, decay_rate, candidates);
        self.spring.release(velocity, target)?;
        self.gesture.clear();
        Ok(target)
    }

    /// Suelta hacia un objetivo fijo conservando la velocidad del gesto.
    pub fn release_to(&mut self, target: f64) -> MotionResult<()> {
        let velocity = self.gesture.velocity().x;
        self.spring.release(velocity, target)?;
        self.gesture.clear();
        Ok(())
    }
}

// ---------------------------------------------------------------- specs

/// Spec declarativa de un canal: todo lo necesario para ejecutarlo en vivo
/// o en scrub, serializarlo e inspeccionarlo sin ejecutarlo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionSpec {
    pub name: String,
    pub mode: MotionMode,
    pub spring: SpringParams,
    pub from: f64,
    pub to: f64,
    #[serde(default)]
    pub initial_velocity: f64,
    #[serde(default)]
    pub delay: f64,
    #[serde(default)]
    pub events: Vec<ScrubEvent>,
    /// FLIP asociado (el canal anima el progreso 0→1 entre estos rects).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flip: Option<Flip>,
    #[serde(default = "default_settle_epsilon")]
    pub settle_epsilon: f64,
}

fn default_settle_epsilon() -> f64 {
    DEFAULT_SETTLE_EPSILON
}

impl MotionSpec {
    pub fn new(name: impl Into<String>, spring: SpringParams, from: f64, to: f64) -> Self {
        Self {
            name: name.into(),
            mode: MotionMode::Live,
            spring,
            from,
            to,
            initial_velocity: 0.0,
            delay: 0.0,
            events: Vec::new(),
            flip: None,
            settle_epsilon: DEFAULT_SETTLE_EPSILON,
        }
    }

    pub fn with_mode(mut self, mode: MotionMode) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_delay(mut self, delay: f64) -> Self {
        self.delay = delay;
        self
    }

    pub fn with_initial_velocity(mut self, velocity: f64) -> Self {
        self.initial_velocity = velocity;
        self
    }

    pub fn with_events(mut self, events: Vec<ScrubEvent>) -> Self {
        self.events = events;
        self
    }

    pub fn with_flip(mut self, flip: Flip) -> Self {
        self.flip = Some(flip);
        self
    }

    pub fn with_settle_epsilon(mut self, epsilon: f64) -> Self {
        self.settle_epsilon = epsilon;
        self
    }

    pub fn validate(&self) -> MotionResult<()> {
        if self.name.is_empty() {
            return Err(MotionError::EmptyChannelName);
        }
        self.to_scrub().map(|_| ())
    }

    /// El mismo canal como scrub determinista (preview/export/tests),
    /// sea cual sea su modo declarado.
    pub fn to_scrub(&self) -> MotionResult<DeterministicScrub> {
        let scrub = DeterministicScrub {
            params: self.spring,
            from: self.from,
            initial_velocity: self.initial_velocity,
            target: self.to,
            delay: self.delay,
            events: self.events.clone(),
            settle_epsilon: self.settle_epsilon,
        };
        scrub.validate()?;
        if let Some(flip) = &self.flip {
            flip.first.validate()?;
            flip.last.validate()?;
        }
        Ok(scrub)
    }

    /// El mismo canal como física viva lista para la GUI.
    pub fn to_live(&self) -> MotionResult<LivePhysics> {
        self.validate()?;
        let spring = Spring::with_velocity(self.spring, self.from, self.initial_velocity, self.to)?
            .with_settle_epsilon(self.settle_epsilon)?;
        let mut live = LivePhysics {
            spring,
            gesture: GestureTracker::new(0.1)?,
            pending_delay: 0.0,
        };
        live.set_delay(self.delay)?;
        Ok(live)
    }

    /// Inspección sin ejecutar: régimen, overshoot, tiempo estimado de
    /// asentamiento y resumen legible para paneles de diseño/debug.
    pub fn inspect(&self) -> MotionInspection {
        let estimated = self.spring.estimated_settle_secs(
            self.to - self.from,
            self.initial_velocity,
            self.settle_epsilon,
        );
        let regime = self.spring.regime();
        let summary = format!(
            "{} [{:?}] {:.3}→{:.3} ω={:.2} ζ={:.2} {:?} overshoot={:.1}% settle≈{} delay={:.3}s eventos={}{}",
            self.name,
            self.mode,
            self.from,
            self.to,
            self.spring.omega(),
            self.spring.damping_ratio(),
            regime,
            self.spring.overshoot_ratio() * 100.0,
            estimated
                .map(|secs| format!("{secs:.2}s"))
                .unwrap_or_else(|| "∞".to_string()),
            self.delay,
            self.events.len(),
            if self.flip.is_some() { " flip" } else { "" },
        );
        MotionInspection {
            name: self.name.clone(),
            mode: self.mode,
            omega: self.spring.omega(),
            damping_ratio: self.spring.damping_ratio(),
            regime,
            overshoot_ratio: self.spring.overshoot_ratio(),
            estimated_settle_secs: estimated,
            from: self.from,
            to: self.to,
            delay: self.delay,
            event_count: self.events.len(),
            has_flip: self.flip.is_some(),
            summary,
        }
    }

    pub fn to_json(&self) -> MotionResult<String> {
        serde_json::to_string(self).map_err(|error| MotionError::Serialization(error.to_string()))
    }

    pub fn from_json(json: &str) -> MotionResult<Self> {
        let spec: Self = serde_json::from_str(json)
            .map_err(|error| MotionError::Serialization(error.to_string()))?;
        spec.validate()?;
        Ok(spec)
    }
}

/// Resultado de inspeccionar una spec sin ejecutarla.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionInspection {
    pub name: String,
    pub mode: MotionMode,
    pub omega: f64,
    pub damping_ratio: f64,
    pub regime: DampingRegime,
    pub overshoot_ratio: f64,
    pub estimated_settle_secs: Option<f64>,
    pub from: f64,
    pub to: f64,
    pub delay: f64,
    pub event_count: usize,
    pub has_flip: bool,
    pub summary: String,
}

/// Muestra de un canal dentro de una composición.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChannelSample {
    pub name: String,
    pub sample: Sample,
}

/// Composición declarativa: canales con nombre (cada uno con su delay,
/// eventos y FLIP opcional). Se declara una vez, se serializa entera, se
/// inspecciona sin ejecutar y se muestrea en scrub de forma determinista
/// en el orden declarado.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Composition {
    pub channels: Vec<MotionSpec>,
}

impl Composition {
    pub fn new(channels: Vec<MotionSpec>) -> MotionResult<Self> {
        let composition = Self { channels };
        composition.validate()?;
        Ok(composition)
    }

    /// Stagger: cada canal arranca `step_secs` después del anterior
    /// (se suma al delay que ya trajera).
    pub fn staggered(mut channels: Vec<MotionSpec>, step_secs: f64) -> MotionResult<Self> {
        finite("step_secs", step_secs)?;
        if step_secs < 0.0 {
            return Err(MotionError::Negative("step_secs"));
        }
        for (index, channel) in channels.iter_mut().enumerate() {
            channel.delay += index as f64 * step_secs;
        }
        Self::new(channels)
    }

    pub fn validate(&self) -> MotionResult<()> {
        let mut seen = std::collections::HashSet::new();
        for channel in &self.channels {
            channel.validate()?;
            if !seen.insert(channel.name.as_str()) {
                return Err(MotionError::DuplicateChannel(channel.name.clone()));
            }
        }
        Ok(())
    }

    /// Scrub determinista de toda la composición en `time`: función pura,
    /// mismo resultado bit a bit en cualquier orden de llamadas.
    pub fn sample_scrub(&self, time: f64) -> MotionResult<Vec<ChannelSample>> {
        self.channels
            .iter()
            .map(|channel| {
                Ok(ChannelSample {
                    name: channel.name.clone(),
                    sample: channel.to_scrub()?.sample(time),
                })
            })
            .collect()
    }

    pub fn inspect(&self) -> Vec<MotionInspection> {
        self.channels.iter().map(MotionSpec::inspect).collect()
    }

    pub fn to_json(&self) -> MotionResult<String> {
        serde_json::to_string(self).map_err(|error| MotionError::Serialization(error.to_string()))
    }

    pub fn from_json(json: &str) -> MotionResult<Self> {
        let composition: Self = serde_json::from_str(json)
            .map_err(|error| MotionError::Serialization(error.to_string()))?;
        composition.validate()?;
        Ok(composition)
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(sample: Sample) -> (u64, u64, bool) {
        (
            sample.value.to_bits(),
            sample.velocity.to_bits(),
            sample.settled,
        )
    }

    #[test]
    fn interrupcion_preserva_valor_y_velocidad_bit_a_bit() {
        let mut spring = Spring::new(SpringParams::snappy(), 0.0, 100.0).unwrap();
        // Avanza a mitad de vuelo, con velocidad claramente no nula.
        for _ in 0..7 {
            spring.advance(1.0 / 60.0);
        }
        let value_before = spring.value();
        let velocity_before = spring.velocity();
        assert!(
            velocity_before.abs() > 10.0,
            "debe ir en vuelo: {velocity_before}"
        );

        spring.retarget(-40.0).unwrap();
        assert_eq!(
            spring.value().to_bits(),
            value_before.to_bits(),
            "sin salto"
        );
        assert_eq!(
            spring.velocity().to_bits(),
            velocity_before.to_bits(),
            "sin pérdida de velocidad"
        );

        // El siguiente frame continúa desde ahí: desplazamiento ≈ v·dt,
        // no un teletransporte hacia el nuevo objetivo.
        let dt = 1.0 / 24_000.0;
        let moved = spring.advance(dt).value - value_before;
        assert!(
            (moved - velocity_before * dt).abs() < 0.001,
            "continuidad: moved={moved} esperado≈{}",
            velocity_before * dt
        );
    }

    #[test]
    fn interrupcion_con_nueva_fisica_tambien_preserva() {
        let mut spring = Spring::new(SpringParams::gentle(), 0.0, 1.0).unwrap();
        spring.advance(0.12);
        let (value, velocity) = (spring.value(), spring.velocity());
        spring
            .retarget_with_params(SpringParams::bouncy(), 0.25)
            .unwrap();
        assert_eq!(spring.value().to_bits(), value.to_bits());
        assert_eq!(spring.velocity().to_bits(), velocity.to_bits());
    }

    #[test]
    fn settle_clava_en_el_objetivo_y_se_queda() {
        for params in [
            SpringParams::gentle(),
            SpringParams::snappy(),
            SpringParams::bouncy(),
            SpringParams::with_damping_ratio(120.0, 2.5, 1.0).unwrap(),
        ] {
            let mut spring = Spring::new(params, 0.0, 42.0).unwrap();
            let mut settled_at = None;
            for frame in 0..600 {
                if spring.advance(1.0 / 60.0).settled {
                    settled_at = Some(frame);
                    break;
                }
            }
            assert!(settled_at.is_some(), "debe asentarse: {params:?}");
            assert_eq!(spring.value(), 42.0);
            assert_eq!(spring.velocity(), 0.0);
            // Asentado es estable: avanzar más no lo mueve.
            assert_eq!(
                bits(spring.advance(1.0)),
                (42.0f64.to_bits(), 0.0f64.to_bits(), true)
            );
        }
    }

    #[test]
    fn sin_amortiguamiento_no_se_asienta() {
        let params = SpringParams::from_response(0.5, 0.0).unwrap();
        assert_eq!(params.estimated_settle_secs(1.0, 0.0, 1e-3), None);
        let mut spring = Spring::new(params, 0.0, 1.0).unwrap();
        for _ in 0..600 {
            assert!(!spring.advance(1.0 / 60.0).settled);
        }
    }

    #[test]
    fn regimenes_sobrepaso_solo_si_subamortiguado() {
        let max_of = |params: SpringParams| {
            let mut spring = Spring::new(params, 0.0, 1.0).unwrap();
            let mut max = f64::MIN;
            for _ in 0..600 {
                max = max.max(spring.advance(1.0 / 240.0).value);
            }
            max
        };
        assert!(max_of(SpringParams::bouncy()) > 1.05, "ζ<1 sobrepasa");
        assert!(
            max_of(SpringParams::gentle()) <= 1.0 + 1e-9,
            "ζ=1 no sobrepasa"
        );
        let over = SpringParams::with_damping_ratio(100.0, 2.0, 1.0).unwrap();
        assert_eq!(over.regime(), DampingRegime::Overdamped);
        assert!(max_of(over) <= 1.0 + 1e-9, "ζ>1 no sobrepasa");
        assert!(SpringParams::bouncy().overshoot_ratio() > 0.05);
        assert_eq!(SpringParams::gentle().overshoot_ratio(), 0.0);
    }

    #[test]
    fn flip_extremos_exactos_y_punto_medio() {
        let first = Rect::new(10.0, 20.0, 100.0, 50.0);
        let last = Rect::new(210.0, 120.0, 200.0, 25.0);
        let flip = Flip::new(first, last).unwrap();

        assert_eq!(flip.rendered(0.0), first);
        assert_eq!(flip.rendered(1.0), last);
        assert_eq!(flip.rendered(0.5), Rect::new(110.0, 70.0, 150.0, 37.5));

        // La inversión aplicada sobre `last` reproduce el renderizado.
        for p in [0.0, 0.25, 0.5, 0.9, 1.0, 1.2] {
            let transform = flip.invert(p);
            let rendered = flip.rendered(p);
            assert_eq!(last.position() + transform.translate, rendered.position());
            assert!((last.width * transform.scale.x - rendered.width).abs() < 1e-9);
            assert!((last.height * transform.scale.y - rendered.height).abs() < 1e-9);
        }
        let at_start = flip.invert(0.0);
        assert_eq!(at_start.translate, Vec2::new(-200.0, -100.0));
        assert_eq!(at_start.scale, Vec2::new(0.5, 2.0));
        let at_end = flip.invert(1.0);
        assert_eq!(at_end.translate, Vec2::ZERO);
        assert_eq!(at_end.scale, Vec2::new(1.0, 1.0));
    }

    #[test]
    fn flip_spring_interrumpido_conserva_velocidad_por_componente() {
        let first = Rect::new(0.0, 0.0, 100.0, 40.0);
        let last = Rect::new(300.0, 80.0, 160.0, 40.0);
        let mut flip = FlipSpring::new(SpringParams::snappy(), first, last).unwrap();
        for _ in 0..6 {
            flip.advance(1.0 / 60.0);
        }
        let rendered_before = flip.rendered();
        let velocity_before = flip.velocity();
        assert!(velocity_before.position.x.abs() > 10.0);

        // El layout cambia a mitad de vuelo.
        flip.retarget(Rect::new(40.0, 200.0, 90.0, 90.0)).unwrap();
        assert_eq!(flip.rendered(), rendered_before, "sin salto de rect");
        assert_eq!(flip.velocity(), velocity_before, "sin pérdida de velocidad");

        for _ in 0..600 {
            flip.advance(1.0 / 60.0);
            if flip.is_settled() {
                break;
            }
        }
        assert!(flip.is_settled());
        assert_eq!(flip.rendered(), Rect::new(40.0, 200.0, 90.0, 90.0));
        assert_eq!(flip.transform().translate, Vec2::ZERO);
        assert_eq!(flip.transform().scale, Vec2::new(1.0, 1.0));
    }

    #[test]
    fn diff_de_layouts_entran_salen_y_hacen_flip_en_orden() {
        let first: BTreeMap<String, Rect> = [
            ("b".to_string(), Rect::new(0.0, 0.0, 10.0, 10.0)),
            ("a".to_string(), Rect::new(0.0, 20.0, 10.0, 10.0)),
            ("sale".to_string(), Rect::new(0.0, 40.0, 10.0, 10.0)),
        ]
        .into_iter()
        .collect();
        let last: BTreeMap<String, Rect> = [
            ("a".to_string(), Rect::new(50.0, 0.0, 20.0, 10.0)),
            ("b".to_string(), Rect::new(50.0, 20.0, 20.0, 10.0)),
            ("entra".to_string(), Rect::new(50.0, 40.0, 20.0, 10.0)),
        ]
        .into_iter()
        .collect();
        let diff = diff_layouts(&first, &last).unwrap();
        let ids: Vec<&str> = diff.flips.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(diff.entering, ["entra"]);
        assert_eq!(diff.exiting, ["sale"]);
        assert_eq!(diff.flips[0].1.rendered(0.0), first["a"]);
        assert_eq!(diff.flips[0].1.rendered(1.0), last["a"]);
    }

    #[test]
    fn gesto_velocidad_exacta_en_movimiento_uniforme() {
        let mut gesture = GestureTracker::new(0.1).unwrap();
        // 300 px/s en x, -120 px/s en y, muestras cada 8 ms.
        for i in 0..13 {
            let t = i as f64 * 0.008;
            assert!(gesture.push(t, Vec2::new(300.0 * t, 50.0 - 120.0 * t)));
        }
        let velocity = gesture.velocity();
        assert!((velocity.x - 300.0).abs() < 1e-6, "{velocity:?}");
        assert!((velocity.y + 120.0).abs() < 1e-6, "{velocity:?}");

        // Proyección con decaimiento: pos + v/decay.
        let projected = gesture.projected_position(4.0).unwrap();
        let position = gesture.position().unwrap();
        assert!((projected.x - (position.x + 75.0)).abs() < 1e-6);

        // Dedo parado más que la ventana: velocidad 0, no lanza.
        let last_t = 12.0 * 0.008;
        assert_eq!(gesture.velocity_at(last_t + 0.5), Vec2::ZERO);
        // Muestras fuera de orden o repetidas se rechazan.
        assert!(!gesture.push(last_t, Vec2::ZERO));
        assert!(!gesture.push(last_t - 1.0, Vec2::ZERO));
    }

    #[test]
    fn gesto_con_ruido_regresion_mejor_que_diferencia_finita() {
        // Velocidad real 200 px/s con ruido alterno de ±1 px.
        let mut gesture = GestureTracker::new(0.12).unwrap();
        let mut last_two = Vec::new();
        for i in 0..16 {
            let t = i as f64 * 0.008;
            let noise = if i % 2 == 0 { 1.0 } else { -1.0 };
            let x = 200.0 * t + noise;
            gesture.push(t, Vec2::new(x, 0.0));
            last_two.push((t, x));
        }
        let regression_error = (gesture.velocity().x - 200.0).abs();
        let (t1, x1) = last_two[last_two.len() - 2];
        let (t2, x2) = last_two[last_two.len() - 1];
        let finite_diff_error = ((x2 - x1) / (t2 - t1) - 200.0).abs();
        assert!(
            regression_error < finite_diff_error / 4.0,
            "regresión {regression_error} vs diferencia finita {finite_diff_error}"
        );
    }

    #[test]
    fn soltar_con_inercia_ajusta_al_snap_proyectado() {
        let mut live = LivePhysics::new(SpringParams::snappy(), 0.0, 0.0).unwrap();
        // Arrastre a 400 unidades/s durante 80 ms.
        for i in 0..=10 {
            let t = i as f64 * 0.008;
            live.drag_to(t, 400.0 * t).unwrap();
        }
        assert!((live.value() - 32.0).abs() < 1e-9);
        assert!((live.velocity() - 400.0).abs() < 1e-6);
        // Proyección: 32 + 400/5 = 112 → snap más cercano: 100.
        let target = live.release(5.0, &[0.0, 100.0, 200.0]).unwrap();
        assert_eq!(target, 100.0);
        assert!((live.velocity() - 400.0).abs() < 1e-6, "soltar no frena");
        for _ in 0..600 {
            if live.advance(1.0 / 60.0).settled {
                break;
            }
        }
        assert_eq!(live.value(), 100.0);
    }

    #[test]
    fn scrub_determinista_bit_exacto_en_cualquier_orden() {
        let spec = MotionSpec::new("panel", SpringParams::bouncy(), 0.0, 100.0)
            .with_mode(MotionMode::DeterministicScrub)
            .with_delay(0.2)
            .with_events(vec![
                ScrubEvent {
                    at: 0.3,
                    target: 20.0,
                },
                ScrubEvent {
                    at: 0.55,
                    target: 80.0,
                },
            ]);
        let scrub = spec.to_scrub().unwrap();
        let times = [0.0, 0.1, 0.2, 0.35, 0.5, 0.75, 0.9, 1.4, 3.0];

        let forward: Vec<_> = times.iter().map(|t| bits(scrub.sample(*t))).collect();
        // Orden inverso y repetido: mismos bits, sin estado entre llamadas.
        let mut reversed: Vec<_> = times.iter().rev().map(|t| bits(scrub.sample(*t))).collect();
        reversed.reverse();
        assert_eq!(forward, reversed);
        for (t, expected) in times.iter().zip(&forward) {
            assert_eq!(bits(scrub.sample(*t)), *expected);
        }
        // Tras serializar y deserializar la spec: mismos bits.
        let restored = MotionSpec::from_json(&spec.to_json().unwrap()).unwrap();
        assert_eq!(restored, spec);
        let restored_scrub = restored.to_scrub().unwrap();
        for (t, expected) in times.iter().zip(&forward) {
            assert_eq!(bits(restored_scrub.sample(*t)), *expected);
        }
        // Antes del delay espera en `from`; al final se asienta en el
        // objetivo del último evento.
        assert_eq!(scrub.sample(0.1).value, 0.0);
        assert_eq!(scrub.sample(0.1).velocity, 0.0);
        let end = scrub.sample(3.0);
        assert!(end.settled && end.value == 80.0 && end.velocity == 0.0);
    }

    #[test]
    fn scrub_con_evento_interrumpe_sin_salto() {
        // En el instante del evento, el valor es el del spring sin evento:
        // la interrupción programada tampoco salta.
        let plain = DeterministicScrub::new(SpringParams::snappy(), 0.0, 0.0, 100.0).unwrap();
        let mut interrupted = plain.clone();
        interrupted.events = vec![ScrubEvent {
            at: 0.15,
            target: -50.0,
        }];
        assert_eq!(
            interrupted.sample(0.15).value.to_bits(),
            plain.sample(0.15).value.to_bits()
        );
        assert_eq!(
            interrupted.sample(0.15).velocity.to_bits(),
            plain.sample(0.15).velocity.to_bits()
        );
        // Y después diverge hacia el nuevo objetivo.
        assert!(interrupted.sample(2.0).value < 0.0);
    }

    #[test]
    fn composicion_declarativa_stagger_inspect_y_json() {
        let flip = Flip::new(
            Rect::new(0.0, 0.0, 80.0, 24.0),
            Rect::new(120.0, 0.0, 80.0, 24.0),
        )
        .unwrap();
        let composition = Composition::staggered(
            vec![
                MotionSpec::new("opacidad", SpringParams::gentle(), 0.0, 1.0),
                MotionSpec::new("desplazamiento", SpringParams::snappy(), 0.0, 1.0).with_flip(flip),
                MotionSpec::new("escala", SpringParams::bouncy(), 0.9, 1.0),
            ],
            0.06,
        )
        .unwrap();

        // Stagger: a t=0.03 el primer canal ya se mueve, el tercero espera.
        let at_30ms = composition.sample_scrub(0.03).unwrap();
        assert!(at_30ms[0].sample.value > 0.0);
        assert_eq!(at_30ms[2].sample.value, 0.9);
        // Determinista bit a bit y en el orden declarado.
        let again = composition.sample_scrub(0.03).unwrap();
        for (a, b) in at_30ms.iter().zip(&again) {
            assert_eq!(a.name, b.name);
            assert_eq!(bits(a.sample), bits(b.sample));
        }
        // Todo asentado al final.
        for channel in composition.sample_scrub(5.0).unwrap() {
            assert!(channel.sample.settled, "{}", channel.name);
        }

        let inspection = composition.inspect();
        assert_eq!(inspection.len(), 3);
        assert_eq!(inspection[0].regime, DampingRegime::CriticallyDamped);
        assert_eq!(inspection[2].regime, DampingRegime::Underdamped);
        assert!(inspection[1].has_flip);
        assert!(inspection[0].estimated_settle_secs.is_some());
        assert!(inspection[0].summary.contains("opacidad"));

        let restored = Composition::from_json(&composition.to_json().unwrap()).unwrap();
        assert_eq!(restored, composition);

        // Nombres duplicados: error, no silencio.
        let duplicated = Composition::new(vec![
            MotionSpec::new("x", SpringParams::gentle(), 0.0, 1.0),
            MotionSpec::new("x", SpringParams::gentle(), 0.0, 1.0),
        ]);
        assert_eq!(
            duplicated.unwrap_err(),
            MotionError::DuplicateChannel("x".to_string())
        );
    }

    #[test]
    fn spec_a_live_respeta_delay_y_se_asienta() {
        let spec = MotionSpec::new("tarjeta", SpringParams::snappy(), 0.0, 10.0).with_delay(0.1);
        let mut live = spec.to_live().unwrap();
        assert_eq!(live.mode(), MotionMode::Live);
        live.advance(0.05);
        assert_eq!(live.value(), 0.0, "durante el delay no se mueve");
        for _ in 0..600 {
            if live.advance(1.0 / 60.0).settled {
                break;
            }
        }
        assert!(live.is_settled());
        assert_eq!(live.value(), 10.0);
    }

    #[test]
    fn parametros_invalidos_se_rechazan() {
        assert!(SpringParams::new(0.0, 10.0, 1.0).is_err());
        assert!(SpringParams::new(100.0, -1.0, 1.0).is_err());
        assert!(SpringParams::new(100.0, 10.0, 0.0).is_err());
        assert!(SpringParams::from_response(0.0, 1.0).is_err());
        assert!(SpringParams::from_response(0.5, f64::NAN).is_err());
        assert!(Spring::new(SpringParams::gentle(), f64::INFINITY, 1.0).is_err());
        assert!(
            Flip::new(
                Rect::new(0.0, 0.0, -5.0, 10.0),
                Rect::new(0.0, 0.0, 5.0, 10.0)
            )
            .is_err()
        );
        let mut scrub = DeterministicScrub::new(SpringParams::gentle(), 0.0, 0.0, 1.0).unwrap();
        scrub.events = vec![
            ScrubEvent {
                at: 0.5,
                target: 2.0,
            },
            ScrubEvent {
                at: 0.25,
                target: 3.0,
            },
        ];
        assert_eq!(scrub.validate(), Err(MotionError::UnsortedEvents));
        assert!(MotionSpec::from_json("{\"name\":1}").is_err());
    }
}
