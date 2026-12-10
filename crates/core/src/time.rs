//! Tiempo racional editorial — PR-002 / P0-02 del Documento maestro de reingeniería.
//!
//! Reglas de diseño (todas vienen del documento maestro):
//! * La verdad de posicionamiento editorial es **entera** (`ticks: i64` sobre una tasa
//!   racional). `f32/f64` solo se usa para mostrar (`as_seconds_f64`), nunca para decidir.
//! * Toda conversión pasa por `i128`, con política de redondeo **explícita**.
//! * Sin pánicos: tasa inválida, desbordamiento y rango invertido devuelven `TimeError`.
//! * Intervalos **semiabiertos** `[start, end_exclusive)`: la frontera no se renderiza dos veces.
//! * Las fronteras de audio se derivan de la posición **absoluta**, no de redondear la
//!   duración de cada clip por separado (así no hay deriva acumulativa).
//!
use core::cmp::Ordering;
use core::fmt;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Errores y políticas
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeError {
    /// `num` o `den` es cero.
    InvalidRate { num: u32, den: u32 },
    /// El resultado no cabe en `i64` (o una operación intermedia se desbordó).
    Overflow,
    /// La conversión exacta no es posible (queda resto).
    Inexact,
    /// `end_exclusive` es anterior a `start`.
    InvalidRange,
    /// Se exigía un tiempo >= 0.
    NegativeTime,
}

impl fmt::Display for TimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TimeError::InvalidRate { num, den } => write!(f, "tasa invalida {num}/{den}"),
            TimeError::Overflow => write!(f, "desbordamiento en aritmetica de tiempo"),
            TimeError::Inexact => write!(f, "la conversion exacta no es representable"),
            TimeError::InvalidRange => write!(f, "rango invertido: fin anterior al inicio"),
            TimeError::NegativeTime => write!(f, "tiempo negativo no permitido aqui"),
        }
    }
}

impl std::error::Error for TimeError {}

/// Política de redondeo. Inicio, fin y "frame más cercano" **no son lo mismo**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rounding {
    /// Hacia -infinito. Es la política de fronteras de audio y de inicio de rango.
    Floor,
    /// Hacia +infinito. Útil para el fin de un rango que debe cubrir el original.
    Ceil,
    /// Al más cercano; los empates se resuelven alejándose de cero.
    Nearest,
}

// ---------------------------------------------------------------------------
// Tasa
// ---------------------------------------------------------------------------

/// Ticks por segundo = `num / den`. Ej.: 30000/1001 fps, 48000/1 Hz, 90000/1 (base PTS).
pub use crate::Rational as Rate;

impl Rate {
    pub const FPS_23_976: Rate = Rate {
        num: 24000,
        den: 1001,
    };
    pub const FPS_24: Rate = Rate { num: 24, den: 1 };
    pub const FPS_25: Rate = Rate { num: 25, den: 1 };
    pub const FPS_29_97: Rate = Rate {
        num: 30000,
        den: 1001,
    };
    pub const FPS_30: Rate = Rate { num: 30, den: 1 };
    pub const FPS_50: Rate = Rate { num: 50, den: 1 };
    pub const FPS_59_94: Rate = Rate {
        num: 60000,
        den: 1001,
    };
    pub const FPS_60: Rate = Rate { num: 60, den: 1 };
    pub const AUDIO_44K1: Rate = Rate { num: 44100, den: 1 };
    pub const AUDIO_48K: Rate = Rate { num: 48000, den: 1 };
    /// Base de tiempo habitual de MPEG-TS/PTS.
    pub const PTS_90K: Rate = Rate { num: 90000, den: 1 };

    pub fn new(num: u32, den: u32) -> Result<Rate, TimeError> {
        let r = Rate { num, den };
        r.validate()?;
        Ok(r)
    }

    pub fn validate(self) -> Result<(), TimeError> {
        if self.num == 0 || self.den == 0 {
            Err(TimeError::InvalidRate {
                num: self.num,
                den: self.den,
            })
        } else {
            Ok(())
        }
    }

    /// Fracción irreducible (60000/2002 → 30000/1001). No cambia el valor.
    pub fn reduced(self) -> Rate {
        let g = gcd(self.num, self.den);
        if g == 0 {
            self
        } else {
            Rate {
                num: self.num / g,
                den: self.den / g,
            }
        }
    }
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

// ---------------------------------------------------------------------------
// Aritmética entera comprobada
// ---------------------------------------------------------------------------

/// División entera con redondeo explícito. Precondición: `den > 0`.
fn round_div(num: i128, den: i128, mode: Rounding) -> i128 {
    debug_assert!(den > 0);
    let q = num.div_euclid(den); // con den > 0 equivale a floor
    let r = num.rem_euclid(den); // 0 <= r < den
    if r == 0 {
        return q;
    }
    match mode {
        Rounding::Floor => q,
        Rounding::Ceil => q + 1,
        Rounding::Nearest => {
            let twice = r * 2; // r < den <= 2^64 -> no desborda
            match twice.cmp(&den) {
                Ordering::Greater => q + 1,
                Ordering::Less => q,
                // Empate: alejarse de cero. Positivo -> q+1; negativo -> q (ya es el más negativo).
                Ordering::Equal => {
                    if num >= 0 {
                        q + 1
                    } else {
                        q
                    }
                }
            }
        }
    }
}

/// ticks(from) -> ticks(to):  ticks * from.den * to.num / (from.num * to.den)
fn convert_ticks(ticks: i64, from: Rate, to: Rate, mode: Rounding) -> Result<i64, TimeError> {
    from.validate()?;
    to.validate()?;
    if from == to {
        return Ok(ticks);
    }
    let num = (ticks as i128)
        .checked_mul(from.den as i128)
        .and_then(|v| v.checked_mul(to.num as i128))
        .ok_or(TimeError::Overflow)?;
    let den = (from.num as i128) * (to.den as i128); // < 2^64
    i64::try_from(round_div(num, den, mode)).map_err(|_| TimeError::Overflow)
}

// ---------------------------------------------------------------------------
// RationalTime
// ---------------------------------------------------------------------------

/// Instante o duración: `ticks` unidades de `rate_den/rate_num` segundos.
///
/// `PartialEq/Eq` son **estructurales** (mismos ticks y misma tasa). Para saber si dos
/// instantes en tasas distintas coinciden, usar [`RationalTime::same_instant`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawRationalTime")]
pub struct RationalTime {
    pub ticks: i64,
    pub rate_num: u32,
    pub rate_den: u32,
}

impl RationalTime {
    pub fn new(ticks: i64, rate: Rate) -> Result<Self, TimeError> {
        rate.validate()?;
        Ok(RationalTime {
            ticks,
            rate_num: rate.num,
            rate_den: rate.den,
        })
    }

    pub fn zero(rate: Rate) -> Result<Self, TimeError> {
        Self::new(0, rate)
    }

    pub fn rate(&self) -> Rate {
        Rate {
            num: self.rate_num,
            den: self.rate_den,
        }
    }

    pub fn is_negative(&self) -> bool {
        self.ticks < 0
    }

    /// Error si el tiempo es negativo (posiciones de línea de tiempo).
    pub fn non_negative(&self) -> Result<(), TimeError> {
        self.rate().validate()?;
        if self.ticks < 0 {
            Err(TimeError::NegativeTime)
        } else {
            Ok(())
        }
    }

    /// Convierte a otra tasa con la política indicada.
    ///
    /// frame → muestra a 29.97/48 kHz es exactamente `floor(frame*48000*1001/30000)`.
    pub fn convert(&self, target: Rate, rounding: Rounding) -> Result<RationalTime, TimeError> {
        let ticks = convert_ticks(self.ticks, self.rate(), target, rounding)?;
        Ok(RationalTime {
            ticks,
            rate_num: target.num,
            rate_den: target.den,
        })
    }

    /// Convierte solo si el resultado es exacto; si no, `Err(Inexact)`.
    pub fn convert_exact(&self, target: Rate) -> Result<RationalTime, TimeError> {
        let floor = self.convert(target, Rounding::Floor)?;
        let ceil = self.convert(target, Rounding::Ceil)?;
        if floor.ticks == ceil.ticks {
            Ok(floor)
        } else {
            Err(TimeError::Inexact)
        }
    }

    /// Compara dos instantes aunque estén en tasas distintas (producto cruzado en i128).
    pub fn cmp_instant(&self, other: &RationalTime) -> Result<Ordering, TimeError> {
        self.rate().validate()?;
        other.rate().validate()?;
        let lhs = (self.ticks as i128)
            .checked_mul(self.rate_den as i128)
            .and_then(|v| v.checked_mul(other.rate_num as i128))
            .ok_or(TimeError::Overflow)?;
        let rhs = (other.ticks as i128)
            .checked_mul(other.rate_den as i128)
            .and_then(|v| v.checked_mul(self.rate_num as i128))
            .ok_or(TimeError::Overflow)?;
        Ok(lhs.cmp(&rhs))
    }

    pub fn same_instant(&self, other: &RationalTime) -> Result<bool, TimeError> {
        Ok(self.cmp_instant(other)? == Ordering::Equal)
    }

    /// Suma; el resultado queda en la tasa de `self`. `other` se convierte con `rounding`.
    pub fn checked_add(
        &self,
        other: RationalTime,
        rounding: Rounding,
    ) -> Result<RationalTime, TimeError> {
        self.rate().validate()?;
        let rhs = other.convert(self.rate(), rounding)?;
        let ticks = self
            .ticks
            .checked_add(rhs.ticks)
            .ok_or(TimeError::Overflow)?;
        Ok(RationalTime { ticks, ..*self })
    }

    pub fn checked_sub(
        &self,
        other: RationalTime,
        rounding: Rounding,
    ) -> Result<RationalTime, TimeError> {
        self.rate().validate()?;
        let rhs = other.convert(self.rate(), rounding)?;
        let ticks = self
            .ticks
            .checked_sub(rhs.ticks)
            .ok_or(TimeError::Overflow)?;
        Ok(RationalTime { ticks, ..*self })
    }

    pub fn checked_neg(&self) -> Result<RationalTime, TimeError> {
        let ticks = self.ticks.checked_neg().ok_or(TimeError::Overflow)?;
        Ok(RationalTime { ticks, ..*self })
    }

    /// **Solo para mostrar en UI/logs.** Nunca usar para posicionar ni comparar.
    pub fn as_seconds_f64(&self) -> f64 {
        self.ticks as f64 * self.rate_den as f64 / self.rate_num as f64
    }
}

// ---------------------------------------------------------------------------
// TimeRange
// ---------------------------------------------------------------------------

/// Intervalo semiabierto `[start, end_exclusive)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawTimeRange")]
pub struct TimeRange {
    pub start: RationalTime,
    pub end_exclusive: RationalTime,
}

impl TimeRange {
    /// Rechaza rangos invertidos. Un rango vacío (`start == end`) es válido.
    pub fn new(start: RationalTime, end_exclusive: RationalTime) -> Result<Self, TimeError> {
        if start.cmp_instant(&end_exclusive)? == Ordering::Greater {
            return Err(TimeError::InvalidRange);
        }
        Ok(TimeRange {
            start,
            end_exclusive,
        })
    }

    /// Como `new`, pero además exige `start >= 0` (posiciones de secuencia).
    pub fn new_timeline(
        start: RationalTime,
        end_exclusive: RationalTime,
    ) -> Result<Self, TimeError> {
        start.non_negative()?;
        Self::new(start, end_exclusive)
    }

    pub fn from_start_duration(
        start: RationalTime,
        duration: RationalTime,
        rounding: Rounding,
    ) -> Result<Self, TimeError> {
        if duration.is_negative() {
            return Err(TimeError::NegativeTime);
        }
        let end = start.checked_add(duration, rounding)?;
        Self::new(start, end)
    }

    /// Duración en la tasa de `start`. Si las tasas difieren, el fin se redondea con `rounding`.
    pub fn duration(&self, rounding: Rounding) -> Result<RationalTime, TimeError> {
        let end = self.end_exclusive.convert(self.start.rate(), rounding)?;
        let ticks = end
            .ticks
            .checked_sub(self.start.ticks)
            .ok_or(TimeError::Overflow)?;
        Ok(RationalTime {
            ticks,
            ..self.start
        })
    }

    pub fn is_empty(&self) -> Result<bool, TimeError> {
        Ok(self.start.cmp_instant(&self.end_exclusive)? == Ordering::Equal)
    }

    /// `start <= t < end_exclusive`.
    pub fn contains(&self, t: &RationalTime) -> Result<bool, TimeError> {
        Ok(self.start.cmp_instant(t)? != Ordering::Greater
            && t.cmp_instant(&self.end_exclusive)? == Ordering::Less)
    }

    /// Dos rangos contiguos (`a.end == b.start`) **no** se solapan; un rango vacío tampoco.
    pub fn overlaps(&self, other: &TimeRange) -> Result<bool, TimeError> {
        if self.is_empty()? || other.is_empty()? {
            return Ok(false);
        }
        Ok(
            self.start.cmp_instant(&other.end_exclusive)? == Ordering::Less
                && other.start.cmp_instant(&self.end_exclusive)? == Ordering::Less,
        )
    }

    /// Intersección no vacía, o `None`. Conserva la tasa del operando que aporta cada borde.
    pub fn intersection(&self, other: &TimeRange) -> Result<Option<TimeRange>, TimeError> {
        let start = if self.start.cmp_instant(&other.start)? == Ordering::Less {
            other.start
        } else {
            self.start
        };
        let end = if self.end_exclusive.cmp_instant(&other.end_exclusive)? == Ordering::Greater {
            other.end_exclusive
        } else {
            self.end_exclusive
        };
        if start.cmp_instant(&end)? == Ordering::Less {
            Ok(Some(TimeRange {
                start,
                end_exclusive: end,
            }))
        } else {
            Ok(None)
        }
    }

    /// Convierte el rango a otra tasa con política independiente para inicio y fin.
    /// Si el redondeo invierte el rango (ej. Ceil/Floor en un rango muy corto) → `InvalidRange`.
    pub fn to_rate(
        &self,
        target: Rate,
        start_rounding: Rounding,
        end_rounding: Rounding,
    ) -> Result<TimeRange, TimeError> {
        let start = self.start.convert(target, start_rounding)?;
        let end = self.end_exclusive.convert(target, end_rounding)?;
        Self::new(start, end)
    }

    /// Cobertura mínima en la tasa destino: inicio `Floor`, fin `Ceil`.
    pub fn to_rate_covering(&self, target: Rate) -> Result<TimeRange, TimeError> {
        self.to_rate(target, Rounding::Floor, Rounding::Ceil)
    }

    /// Fronteras de audio `[primera_muestra, fin_exclusivo)` con `Floor` en ambos extremos.
    ///
    /// Como cada frontera se calcula desde su posición absoluta, dos clips contiguos
    /// comparten exactamente la misma muestra de corte y la suma de sus duraciones
    /// es igual a la del tramo completo: **sin deriva acumulativa**.
    pub fn sample_span(&self, sample_rate: u32) -> Result<(i64, i64), TimeError> {
        let target = Rate::new(sample_rate, 1)?;
        let r = self.to_rate(target, Rounding::Floor, Rounding::Floor)?;
        Ok((r.start.ticks, r.end_exclusive.ticks))
    }
}

// ---------------------------------------------------------------------------
// Pruebas
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn t(ticks: i64, rate: Rate) -> RationalTime {
        RationalTime::new(ticks, rate).unwrap()
    }

    /// Generador determinista (xorshift64*) para pruebas tipo propiedad sin dependencias.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.0 = x;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    // ---- tasas inválidas ------------------------------------------------

    #[test]
    fn invalid_rates_are_rejected_not_panicking() {
        assert_eq!(
            Rate::new(0, 1),
            Err(TimeError::InvalidRate { num: 0, den: 1 })
        );
        assert_eq!(
            Rate::new(30, 0),
            Err(TimeError::InvalidRate { num: 30, den: 0 })
        );
        let bad = RationalTime {
            ticks: 5,
            rate_num: 0,
            rate_den: 1,
        };
        assert!(bad.convert(Rate::AUDIO_48K, Rounding::Floor).is_err());
        assert!(t(5, Rate::FPS_30)
            .convert(Rate { num: 1, den: 0 }, Rounding::Floor)
            .is_err());
        assert!(bad.cmp_instant(&t(1, Rate::FPS_30)).is_err());
        assert!(bad.non_negative().is_err());
    }

    // ---- fórmula del documento -----------------------------------------

    #[test]
    fn frame_to_sample_matches_document_formula_2997() {
        // Documento: floor(frame * 48000 * 1001 / 30000) a 30000/1001 fps.
        for f in 0..200_000i64 {
            let got = t(f, Rate::FPS_29_97)
                .convert(Rate::AUDIO_48K, Rounding::Floor)
                .unwrap()
                .ticks;
            let want = (f as i128 * 48000 * 1001 / 30000) as i64;
            assert_eq!(got, want, "frame {f}");
        }
    }

    // ---- exactitud según tasa ------------------------------------------

    #[test]
    fn integer_and_ntsc_rates_exactness_at_48k() {
        // 24/25/30/60 y 23.976 dan muestras enteras por frame; 29.97 y 59.94 no.
        let spf = |fps: Rate| t(1, fps).convert_exact(Rate::AUDIO_48K).map(|x| x.ticks);
        assert_eq!(spf(Rate::FPS_24), Ok(2000));
        assert_eq!(spf(Rate::FPS_25), Ok(1920));
        assert_eq!(spf(Rate::FPS_30), Ok(1600));
        assert_eq!(spf(Rate::FPS_60), Ok(800));
        assert_eq!(spf(Rate::FPS_23_976), Ok(2002));
        assert_eq!(spf(Rate::FPS_29_97), Err(TimeError::Inexact)); // 1601.6
        assert_eq!(spf(Rate::FPS_59_94), Err(TimeError::Inexact)); // 800.8
                                                                   // Pero 30000 frames a 29.97 son 1001 s exactos.
        assert_eq!(
            t(30000, Rate::FPS_29_97)
                .convert_exact(Rate::AUDIO_48K)
                .unwrap()
                .ticks,
            48_048_000
        );
    }

    // ---- política de redondeo ------------------------------------------

    #[test]
    fn rounding_modes_positive_and_negative() {
        // 1 frame @ 29.97 = 1601.6 muestras
        let one = t(1, Rate::FPS_29_97);
        assert_eq!(
            one.convert(Rate::AUDIO_48K, Rounding::Floor).unwrap().ticks,
            1601
        );
        assert_eq!(
            one.convert(Rate::AUDIO_48K, Rounding::Ceil).unwrap().ticks,
            1602
        );
        assert_eq!(
            one.convert(Rate::AUDIO_48K, Rounding::Nearest)
                .unwrap()
                .ticks,
            1602
        );
        // Negativo: -1601.6
        let neg = t(-1, Rate::FPS_29_97);
        assert_eq!(
            neg.convert(Rate::AUDIO_48K, Rounding::Floor).unwrap().ticks,
            -1602
        );
        assert_eq!(
            neg.convert(Rate::AUDIO_48K, Rounding::Ceil).unwrap().ticks,
            -1601
        );
        assert_eq!(
            neg.convert(Rate::AUDIO_48K, Rounding::Nearest)
                .unwrap()
                .ticks,
            -1602
        );
        // Empates exactos (x.5) se alejan de cero: 1 tick @ 1/2 Hz -> 0.5 @ 1 Hz
        let half = Rate { num: 2, den: 1 };
        let one_hz = Rate { num: 1, den: 1 };
        assert_eq!(
            t(1, half).convert(one_hz, Rounding::Nearest).unwrap().ticks,
            1
        );
        assert_eq!(
            t(-1, half)
                .convert(one_hz, Rounding::Nearest)
                .unwrap()
                .ticks,
            -1
        );
        assert_eq!(
            t(3, half).convert(one_hz, Rounding::Nearest).unwrap().ticks,
            2
        );
        assert_eq!(
            t(-3, half)
                .convert(one_hz, Rounding::Nearest)
                .unwrap()
                .ticks,
            -2
        );
    }

    #[test]
    fn roundtrip_frame_sample_frame_is_lossless() {
        // frame -> muestra (Floor) -> frame (Ceil) recupera el frame; con Nearest/Nearest también.
        for fps in [
            Rate::FPS_23_976,
            Rate::FPS_24,
            Rate::FPS_29_97,
            Rate::FPS_30,
            Rate::FPS_59_94,
        ] {
            for f in (0..100_000i64).step_by(7) {
                let s = t(f, fps).convert(Rate::AUDIO_48K, Rounding::Floor).unwrap();
                assert_eq!(
                    s.convert(fps, Rounding::Ceil).unwrap().ticks,
                    f,
                    "floor/ceil {fps:?} {f}"
                );
                let s = t(f, fps)
                    .convert(Rate::AUDIO_48K, Rounding::Nearest)
                    .unwrap();
                assert_eq!(
                    s.convert(fps, Rounding::Nearest).unwrap().ticks,
                    f,
                    "nearest {fps:?} {f}"
                );
            }
        }
    }

    // ---- comparación entre tasas ---------------------------------------

    #[test]
    fn instants_compare_across_rates() {
        let a = t(24000, Rate::FPS_23_976); // 1001 s
        let b = t(30000, Rate::FPS_29_97); // 1001 s
        assert!(a.same_instant(&b).unwrap());
        assert_eq!(
            t(1, Rate::FPS_23_976)
                .cmp_instant(&t(1, Rate::FPS_29_97))
                .unwrap(),
            Ordering::Greater
        );
        // Tasa sin reducir representa el mismo valor.
        let unreduced = Rate {
            num: 60000,
            den: 2002,
        };
        assert_eq!(unreduced.reduced(), Rate::FPS_29_97);
        assert!(t(30000, unreduced).same_instant(&b).unwrap());
        // Igualdad estructural NO es igualdad de instante (documentado).
        assert_ne!(a, b);
    }

    // ---- PTS y VFR -----------------------------------------------------

    #[test]
    fn pts_90k_to_frames_29_97_and_vfr_monotonic() {
        // 3003 ticks de 1/90000 s == 1 frame exacto a 29.97.
        let pts = t(3003, Rate::PTS_90K);
        assert_eq!(pts.convert_exact(Rate::FPS_29_97).unwrap().ticks, 1);
        assert_eq!(
            t(3003 * 1000, Rate::PTS_90K)
                .convert_exact(Rate::FPS_29_97)
                .unwrap()
                .ticks,
            1000
        );

        // Secuencia VFR irregular (saltos y duplicados de PTS): frames Floor no decrecen.
        let vfr = [
            0i64, 2999, 3003, 3004, 6006, 6007, 9000, 9009, 21021, 21022, 90000, 90001,
        ];
        let mut prev = i64::MIN;
        for p in vfr {
            let f = t(p, Rate::PTS_90K)
                .convert(Rate::FPS_29_97, Rounding::Floor)
                .unwrap()
                .ticks;
            assert!(f >= prev, "pts {p} retrocede: {f} < {prev}");
            prev = f;
        }
        // 2999 está antes del frame 1 (3003) -> Floor 0, Nearest 1.
        assert_eq!(
            t(2999, Rate::PTS_90K)
                .convert(Rate::FPS_29_97, Rounding::Floor)
                .unwrap()
                .ticks,
            0
        );
        assert_eq!(
            t(2999, Rate::PTS_90K)
                .convert(Rate::FPS_29_97, Rounding::Nearest)
                .unwrap()
                .ticks,
            1
        );
    }

    // ---- límites y desbordamientos -------------------------------------

    #[test]
    fn overflow_is_error_not_panic() {
        // i64::MAX segundos -> muestras a 48 kHz no cabe en i64.
        let big = t(i64::MAX, Rate { num: 1, den: 1 });
        assert_eq!(
            big.convert(Rate::AUDIO_48K, Rounding::Floor),
            Err(TimeError::Overflow)
        );
        // Tasas extremas: intermedios en i128, resultado fuera de i64.
        let max = u32::MAX;
        let ext = RationalTime {
            ticks: i64::MAX,
            rate_num: max,
            rate_den: max,
        };
        assert_eq!(
            ext.convert(Rate { num: max, den: 1 }, Rounding::Floor),
            Err(TimeError::Overflow)
        );
        // Comparación con extremos no desborda i128.
        let lo = RationalTime {
            ticks: i64::MIN,
            rate_num: max,
            rate_den: max,
        };
        assert!(lo.cmp_instant(&ext).is_ok());
        assert_eq!(lo.cmp_instant(&ext).unwrap(), Ordering::Less);
        // Negación de i64::MIN y sumas/restas en el borde.
        assert_eq!(
            t(i64::MIN, Rate::FPS_30).checked_neg(),
            Err(TimeError::Overflow)
        );
        assert_eq!(
            t(i64::MAX, Rate::FPS_30).checked_add(t(1, Rate::FPS_30), Rounding::Floor),
            Err(TimeError::Overflow)
        );
        assert_eq!(
            t(i64::MIN, Rate::FPS_30).checked_sub(t(1, Rate::FPS_30), Rounding::Floor),
            Err(TimeError::Overflow)
        );
    }

    #[test]
    fn add_sub_same_and_cross_rate() {
        let a = t(10, Rate::FPS_30);
        assert_eq!(
            a.checked_add(t(5, Rate::FPS_30), Rounding::Floor)
                .unwrap()
                .ticks,
            15
        );
        assert_eq!(
            a.checked_sub(t(15, Rate::FPS_30), Rounding::Floor)
                .unwrap()
                .ticks,
            -5
        );
        // 1 s a 48 kHz = 30 frames a 30 fps (exacto)
        assert_eq!(
            a.checked_add(t(48000, Rate::AUDIO_48K), Rounding::Floor)
                .unwrap()
                .ticks,
            40
        );
        // 1601 muestras = 29.98 frames... a 30 fps: 1601*30/48000 = 1.00063 -> Floor 1, Ceil 2
        assert_eq!(
            a.checked_add(t(1601, Rate::AUDIO_48K), Rounding::Floor)
                .unwrap()
                .ticks,
            11
        );
        assert_eq!(
            a.checked_add(t(1601, Rate::AUDIO_48K), Rounding::Ceil)
                .unwrap()
                .ticks,
            12
        );
    }

    // ---- rangos --------------------------------------------------------

    #[test]
    fn invalid_and_negative_ranges() {
        let r = TimeRange::new(t(10, Rate::FPS_30), t(5, Rate::FPS_30));
        assert_eq!(r, Err(TimeError::InvalidRange));
        // Rango vacío válido.
        let e = TimeRange::new(t(5, Rate::FPS_30), t(5, Rate::FPS_30)).unwrap();
        assert!(e.is_empty().unwrap());
        // Posición de secuencia negativa rechazada.
        assert_eq!(
            TimeRange::new_timeline(t(-1, Rate::FPS_30), t(5, Rate::FPS_30)),
            Err(TimeError::NegativeTime)
        );
        // Duración negativa rechazada.
        assert_eq!(
            TimeRange::from_start_duration(
                t(0, Rate::FPS_30),
                t(-3, Rate::FPS_30),
                Rounding::Floor
            ),
            Err(TimeError::NegativeTime)
        );
        // Comparación entre tasas distintas también detecta inversión.
        assert_eq!(
            TimeRange::new(t(48000, Rate::AUDIO_48K), t(29, Rate::FPS_30)),
            Err(TimeError::InvalidRange)
        );
    }

    #[test]
    fn half_open_semantics_and_overlap() {
        let r = |a: i64, b: i64| TimeRange::new(t(a, Rate::FPS_30), t(b, Rate::FPS_30)).unwrap();
        let a = r(0, 10);
        assert!(a.contains(&t(0, Rate::FPS_30)).unwrap());
        assert!(a.contains(&t(9, Rate::FPS_30)).unwrap());
        assert!(
            !a.contains(&t(10, Rate::FPS_30)).unwrap(),
            "el fin es exclusivo"
        );
        // Contiguos no se solapan (la frontera no se renderiza dos veces).
        assert!(!a.overlaps(&r(10, 20)).unwrap());
        assert!(!r(10, 20).overlaps(&a).unwrap());
        // Solape real.
        assert!(a.overlaps(&r(9, 20)).unwrap());
        // Un rango vacío nunca se solapa, ni dentro de otro.
        assert!(!r(5, 5).overlaps(&a).unwrap());
        assert!(!a.overlaps(&r(5, 5)).unwrap());
        // Intersección.
        let i = a.intersection(&r(6, 20)).unwrap().unwrap();
        assert_eq!((i.start.ticks, i.end_exclusive.ticks), (6, 10));
        assert!(a.intersection(&r(10, 20)).unwrap().is_none());
        // Solape entre rangos de tasas distintas: [0,30)@30fps = [0,1s) y [24,48)@24fps = [1s,2s)
        let x = TimeRange::new(t(0, Rate::FPS_30), t(30, Rate::FPS_30)).unwrap();
        let y = TimeRange::new(t(24, Rate::FPS_24), t(48, Rate::FPS_24)).unwrap();
        assert!(!x.overlaps(&y).unwrap());
    }

    #[test]
    fn range_conversion_policies() {
        // [1,2) frames @ 29.97 = [1601.6, 3203.2) muestras
        let r = TimeRange::new(t(1, Rate::FPS_29_97), t(2, Rate::FPS_29_97)).unwrap();
        let (s, e) = r.sample_span(48000).unwrap();
        assert_eq!((s, e), (1601, 3203)); // Floor/Floor
        let cov = r.to_rate_covering(Rate::AUDIO_48K).unwrap();
        assert_eq!((cov.start.ticks, cov.end_exclusive.ticks), (1601, 3204)); // cubre el original
                                                                              // Ceil/Floor sobre un rango muy corto invierte -> error explícito, no rango silencioso.
        let tiny = TimeRange::new(t(1, Rate::FPS_29_97), t(1, Rate::FPS_29_97)).unwrap();
        assert!(tiny
            .to_rate(Rate::AUDIO_48K, Rounding::Ceil, Rounding::Floor)
            .is_err());
        // Duración en tasa de inicio.
        assert_eq!(r.duration(Rounding::Floor).unwrap().ticks, 1);
    }

    // ---- la prueba central: sin deriva acumulativa ----------------------

    #[test]
    fn audio_boundaries_tile_without_drift_2997() {
        // 1 hora a 29.97 ≈ 107 892 frames, cortada en clips de 1..=90 frames.
        let total: i64 = 107_892;
        let mut rng = Rng(0x00C0_FFEE_1234_5678);
        let mut cuts = vec![0i64];
        while *cuts.last().unwrap() < total {
            let next = (cuts.last().unwrap() + 1 + rng.below(90) as i64).min(total);
            cuts.push(next);
        }
        assert!(cuts.len() > 1000);

        let mut prev_end: Option<i64> = None;
        let mut sum_abs: i64 = 0; // fronteras absolutas
        let mut sum_naive_floor: i64 = 0; // redondear la duración de cada clip por separado
        for w in cuts.windows(2) {
            let range = TimeRange::new_timeline(t(w[0], Rate::FPS_29_97), t(w[1], Rate::FPS_29_97))
                .unwrap();
            let (s, e) = range.sample_span(48000).unwrap();
            if let Some(p) = prev_end {
                assert_eq!(
                    s, p,
                    "clips contiguos deben compartir la misma muestra de corte"
                );
            }
            prev_end = Some(e);
            sum_abs += e - s;
            // Ingenuo: duración del clip convertida sola (pierde la parte fraccionaria cada vez).
            let dur = t(w[1] - w[0], Rate::FPS_29_97)
                .convert(Rate::AUDIO_48K, Rounding::Floor)
                .unwrap()
                .ticks;
            sum_naive_floor += dur;
        }
        let exact_total = (total as i128 * 48000 * 1001 / 30000) as i64;
        assert_eq!(
            sum_abs, exact_total,
            "la suma por fronteras absolutas == tramo completo"
        );
        // Redondear cada clip por separado pierde ~0.4 muestras por clip (la parte fraccionaria
        // de len*1601.6 promedia 0.4): la deriva debe ser al menos clips/4 muestras.
        let clips = (cuts.len() - 1) as i64;
        assert!(
            exact_total - sum_naive_floor > clips / 4,
            "el enfoque ingenuo deberia derivar: {sum_naive_floor} vs {exact_total} ({clips} clips)"
        );
    }

    #[test]
    fn contiguity_holds_for_random_cuts_all_rates() {
        let mut rng = Rng(0xDEAD_BEEF_0BAD_F00D);
        for fps in [
            Rate::FPS_23_976,
            Rate::FPS_24,
            Rate::FPS_25,
            Rate::FPS_29_97,
            Rate::FPS_30,
            Rate::FPS_59_94,
            Rate::FPS_60,
        ] {
            for _ in 0..2000 {
                let a = rng.below(500_000) as i64;
                let b = a + 1 + rng.below(5000) as i64;
                let c = b + 1 + rng.below(5000) as i64;
                let ab = TimeRange::new(t(a, fps), t(b, fps))
                    .unwrap()
                    .sample_span(48000)
                    .unwrap();
                let bc = TimeRange::new(t(b, fps), t(c, fps))
                    .unwrap()
                    .sample_span(48000)
                    .unwrap();
                let ac = TimeRange::new(t(a, fps), t(c, fps))
                    .unwrap()
                    .sample_span(48000)
                    .unwrap();
                assert_eq!(ab.1, bc.0);
                assert_eq!((ab.1 - ab.0) + (bc.1 - bc.0), ac.1 - ac.0);
            }
        }
    }

    #[test]
    fn error_display_is_human_readable() {
        let msg = TimeError::InvalidRate { num: 0, den: 1 }.to_string();
        assert!(msg.contains("0/1"));
        let boxed: Box<dyn std::error::Error> = Box::new(TimeError::Overflow);
        assert!(!boxed.to_string().is_empty());
    }
}

#[derive(Deserialize)]
struct RawRationalTime {
    ticks: i64,
    rate_num: u32,
    rate_den: u32,
}
impl TryFrom<RawRationalTime> for RationalTime {
    type Error = TimeError;
    fn try_from(r: RawRationalTime) -> Result<Self, TimeError> {
        Self::new(r.ticks, Rate::new(r.rate_num, r.rate_den)?)
    }
}
#[derive(Deserialize)]
struct RawTimeRange {
    start: RationalTime,
    end_exclusive: RationalTime,
}
impl TryFrom<RawTimeRange> for TimeRange {
    type Error = TimeError;
    fn try_from(r: RawTimeRange) -> Result<Self, TimeError> {
        Self::new(r.start, r.end_exclusive)
    }
}
