//! Dominio de color en el tipo (paquete 1, arquitectura integral 2026-12-29).
//!
//! `Domain { gamut, units, alpha, precision }` es el contrato único que
//! impide mezclar las tres convenciones de unidades que hoy conviven sin
//! tipo: lineal relativo (1.0 = blanco de referencia sin declarar),
//! absoluto PQ (1.0 = 10.000 nits) y blanco de referencia 203 nits
//! (1.0 = 203 nits, convención del puente HDR actual).
//!
//! Dos niveles, mismo contrato:
//! * Estático: [`Luminance<U>`] con marcador de unidad; sumar unidades
//!   distintas no compila y convertir es un método explícito.
//! * Dinámico (buffers/nodos): [`TaggedRgb`] lleva su [`Domain`]; operar
//!   entre dominios distintos devuelve abstención nombrada y la única vía
//!   de cambio es `convert_units` / `premultiply` explícitos.
//!
//! Relativo → absoluto exige declarar el blanco de referencia en nits;
//! sin él, [`DomainError::ReferenceWhiteUndeclared`]. Nunca se asume 203
//! en silencio.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::marker::PhantomData;
use std::ops::Add;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gamut {
    Rec709,
    Rec2020,
    P3D65,
    AcesAp0,
    AcesAp1,
}

/// Convención de unidades de un valor lineal. Es parte del tipo/dominio,
/// no un comentario: dos valores de unidades distintas no se operan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Units {
    /// 1.0 = blanco de referencia (sin valor absoluto declarado).
    RelativeLinear,
    /// 1.0 = 10.000 nits (lineal absoluto PQ/BT.2100).
    Absolute10000,
    /// 1.0 = 203 nits (blanco de referencia HDR, BT.2408).
    ReferenceWhite203,
}

impl Units {
    /// Nits por unidad, si la convención es absoluta.
    pub fn nits_per_unit(self) -> Option<f64> {
        match self {
            Units::RelativeLinear => None,
            Units::Absolute10000 => Some(10_000.0),
            Units::ReferenceWhite203 => Some(203.0),
        }
    }

    /// Factor multiplicativo explícito `from -> to`. Relativo↔absoluto
    /// requiere `reference_white_nits` declarado; sin él se abstiene.
    pub fn conversion_factor(
        from: Units,
        to: Units,
        reference_white_nits: Option<f64>,
    ) -> Result<f64, DomainError> {
        if from == to {
            return Ok(1.0);
        }
        let nits = |u: Units| -> Result<f64, DomainError> {
            match u.nits_per_unit() {
                Some(n) => Ok(n),
                None => match reference_white_nits {
                    Some(w) if w.is_finite() && w > 0.0 => Ok(w),
                    _ => Err(DomainError::ReferenceWhiteUndeclared),
                },
            }
        };
        Ok(nits(from)? / nits(to)?)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlphaMode {
    Opaque,
    Straight,
    Premultiplied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Precision {
    F32,
    F16,
    U16,
    U10,
    U8,
}

/// Contrato de dominio de un buffer/nodo: gama, unidades, alfa y precisión
/// viajan juntos y se comparan antes de operar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Domain {
    pub gamut: Gamut,
    pub units: Units,
    pub alpha: AlphaMode,
    pub precision: Precision,
}

impl Domain {
    pub const REC709_RELATIVE: Domain = Domain {
        gamut: Gamut::Rec709,
        units: Units::RelativeLinear,
        alpha: AlphaMode::Premultiplied,
        precision: Precision::F32,
    };
    pub const REC2020_PQ_10000: Domain = Domain {
        gamut: Gamut::Rec2020,
        units: Units::Absolute10000,
        alpha: AlphaMode::Premultiplied,
        precision: Precision::F32,
    };
    pub const REC2020_REF203: Domain = Domain {
        gamut: Gamut::Rec2020,
        units: Units::ReferenceWhite203,
        alpha: AlphaMode::Premultiplied,
        precision: Precision::F32,
    };

    /// Operar (mezclar/sumar) exige mismo dominio completo. La conversión
    /// entre dominios es un nodo/paso explícito, nunca implícita aquí.
    pub fn require_same(self, other: Domain) -> Result<(), DomainError> {
        if self == other {
            Ok(())
        } else {
            Err(DomainError::DomainMismatch {
                expected: self,
                found: other,
            })
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum DomainError {
    DomainMismatch {
        expected: Domain,
        found: Domain,
    },
    /// Relativo→absoluto (o al revés) sin blanco de referencia declarado.
    ReferenceWhiteUndeclared,
    UnpremultiplyZeroAlpha,
    InvalidAlpha(f32),
}

impl fmt::Display for DomainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "dominio de color: {self:?}")
    }
}
impl std::error::Error for DomainError {}

/// Valor RGB lineal con su dominio adjunto (nivel dinámico: buffers y
/// nodos cuyo dominio se conoce en tiempo de ejecución).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TaggedRgb {
    pub rgb: [f32; 3],
    pub alpha: f32,
    pub domain: Domain,
}

impl TaggedRgb {
    pub fn add(&self, other: &TaggedRgb) -> Result<TaggedRgb, DomainError> {
        self.domain.require_same(other.domain)?;
        Ok(TaggedRgb {
            rgb: [
                self.rgb[0] + other.rgb[0],
                self.rgb[1] + other.rgb[1],
                self.rgb[2] + other.rgb[2],
            ],
            alpha: self.alpha + other.alpha,
            domain: self.domain,
        })
    }

    /// Única vía de cambio de unidades: explícita, conserva gama, alfa y
    /// precisión, y se abstiene si falta el blanco de referencia.
    pub fn convert_units(
        &self,
        to: Units,
        reference_white_nits: Option<f64>,
    ) -> Result<TaggedRgb, DomainError> {
        let factor = Units::conversion_factor(self.domain.units, to, reference_white_nits)?;
        Ok(TaggedRgb {
            rgb: self.rgb.map(|v| (f64::from(v) * factor) as f32),
            alpha: self.alpha,
            domain: Domain {
                units: to,
                ..self.domain
            },
        })
    }

    pub fn premultiply(&self) -> Result<TaggedRgb, DomainError> {
        if self.domain.alpha == AlphaMode::Premultiplied {
            return Ok(*self);
        }
        if !self.alpha.is_finite() || !(0.0..=1.0).contains(&self.alpha) {
            return Err(DomainError::InvalidAlpha(self.alpha));
        }
        Ok(TaggedRgb {
            rgb: self.rgb.map(|v| v * self.alpha),
            alpha: self.alpha,
            domain: Domain {
                alpha: AlphaMode::Premultiplied,
                ..self.domain
            },
        })
    }

    pub fn unpremultiply(&self) -> Result<TaggedRgb, DomainError> {
        if self.domain.alpha != AlphaMode::Premultiplied {
            return Ok(*self);
        }
        if self.alpha == 0.0 {
            return Err(DomainError::UnpremultiplyZeroAlpha);
        }
        if !self.alpha.is_finite() || !(0.0..=1.0).contains(&self.alpha) {
            return Err(DomainError::InvalidAlpha(self.alpha));
        }
        Ok(TaggedRgb {
            rgb: self.rgb.map(|v| v / self.alpha),
            alpha: self.alpha,
            domain: Domain {
                alpha: AlphaMode::Straight,
                ..self.domain
            },
        })
    }
}

// ---------------------------------------------------------------------------
// Nivel estático: la unidad es un parámetro de tipo.
// ---------------------------------------------------------------------------

/// Marcador de unidad en tiempo de compilación.
pub trait UnitMarker: Copy {
    const UNITS: Units;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelativeLinear;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Absolute10000;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReferenceWhite203;

impl UnitMarker for RelativeLinear {
    const UNITS: Units = Units::RelativeLinear;
}
impl UnitMarker for Absolute10000 {
    const UNITS: Units = Units::Absolute10000;
}
impl UnitMarker for ReferenceWhite203 {
    const UNITS: Units = Units::ReferenceWhite203;
}

/// Luminancia lineal tipada por unidad. Sumar unidades distintas no
/// compila:
///
/// ```compile_fail
/// use douno_core::domain::{Absolute10000, Luminance, RelativeLinear};
/// let _ = Luminance::<Absolute10000>::new(1.0) + Luminance::<RelativeLinear>::new(1.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Luminance<U: UnitMarker> {
    value: f64,
    marker: PhantomData<U>,
}

impl<U: UnitMarker> Luminance<U> {
    pub fn new(value: f64) -> Self {
        Luminance {
            value,
            marker: PhantomData,
        }
    }
    pub fn value(self) -> f64 {
        self.value
    }
    pub fn units(self) -> Units {
        U::UNITS
    }
    /// Conversión explícita entre unidades; relativo↔absoluto exige el
    /// blanco de referencia declarado en nits.
    pub fn convert<V: UnitMarker>(
        self,
        reference_white_nits: Option<f64>,
    ) -> Result<Luminance<V>, DomainError> {
        let factor = Units::conversion_factor(U::UNITS, V::UNITS, reference_white_nits)?;
        Ok(Luminance::new(self.value * factor))
    }
}

impl<U: UnitMarker> Add for Luminance<U> {
    type Output = Luminance<U>;
    fn add(self, rhs: Luminance<U>) -> Luminance<U> {
        Luminance::new(self.value + rhs.value)
    }
}
