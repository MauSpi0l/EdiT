//! τ(t): the single proper-time authority of the Corriente Geodésica.
//!
//! One piecewise-linear playback-rate map `r(t)` and its exact integral
//! `τ(t) = ∫ r(t) dt`. Every speed model in EdiT (director `SpeedRamp`,
//! constant-rate retime, style-sidecar rate curves) is an admission policy
//! over this type, never a second integrator.
//!
//! Contract:
//! * The coordinate `t` is an integer in a declared reference frame
//!   ([`TauUnit::Samples48k`] on the exact 48 kHz editorial clock, or
//!   [`TauUnit::Frames`] in timeline-local frame coordinates). Knots are
//!   anchored to absolute boundaries of that frame; τ is relative to the
//!   first knot, so `τ(first) = 0`.
//! * Rates are admitted once as integers in nano-units (`1.0 == RATE_SCALE`).
//!   Permille rates are exact multiples, so the editorial path never
//!   quantizes. A floating-point sidecar rate is rounded to the nearest
//!   nano-unit at admission — that is the only rounding before evaluation,
//!   and it is bounded by `5e-10` of rate.
//! * Evaluation is exact rational arithmetic (`i128`): the integral of a
//!   linear segment is a quadratic evaluated without intermediate rounding.
//!   Callers round exactly once, at the end, with an explicit policy
//!   (floor for sampling, ceiling for source coverage).
//! * Signed rates are admitted (freeze `0`, reverse `< 0`) for style curves.
//!   Policies that need a monotone map (director, retime) restrict the rate
//!   range at admission; [`Tau::inverse_floor`] requires strictly positive
//!   rates and rejects anything else instead of guessing.
//! * No allocation beyond the knot table, no floating point in evaluation.
//!   `f64` appears only in [`Tau::bounds_f64`], a presentation/validation
//!   view of exact candidates, never as a sampling authority.

use crate::time::Rate;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Nano-units per unit rate: `RATE_SCALE` is exactly `1.0x`.
pub const RATE_SCALE: i64 = 1_000_000_000;
/// Admitted rate magnitude bound, matching the style-sidecar contract.
pub const MAX_RATE_NANO: i64 = 8 * RATE_SCALE;
/// Knot budget. Editorial ramps use far fewer; sidecars allow up to 4096.
pub const MAX_KNOTS: usize = 8192;
/// Coordinate span budget: two hours on the 48 kHz clock. Frame-domain
/// spans are far below this; the bound keeps every `i128` product exact.
pub const MAX_SPAN: u64 = 7200 * 48_000;
/// Current serialized spec version.
pub const SPEC_VERSION: u32 = 1;

/// Declared reference frame of the coordinate `t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TauUnit {
    /// Absolute 48 kHz sample boundaries of the editorial clock.
    Samples48k,
    /// Timeline-local frame coordinates (style sidecars).
    Frames,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TauError {
    /// Fewer than two knots, more than the budget, or non-increasing `at`.
    InvalidKnots,
    /// Rate outside `-8x..=8x`.
    RateOutOfRange,
    /// Coordinate span beyond the two-hour editorial budget.
    SpanTooLarge,
    /// Evaluation outside `[first, last]`.
    OutsideDomain,
    /// Inverse requested on a map that is not strictly increasing, or a
    /// target phase outside the map's range.
    NotInvertible,
    /// Exact arithmetic would overflow; rejected, never wrapped.
    Overflow,
    /// Serialized spec with an unknown version.
    UnsupportedSpecVersion,
}

impl fmt::Display for TauError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TauError::InvalidKnots => "invalid tau knots",
            TauError::RateOutOfRange => "tau rate outside -8x..=8x",
            TauError::SpanTooLarge => "tau span exceeds two-hour editorial budget",
            TauError::OutsideDomain => "tau evaluation outside domain",
            TauError::NotInvertible => "tau map is not strictly increasing over target",
            TauError::Overflow => "tau arithmetic overflow",
            TauError::UnsupportedSpecVersion => "unsupported tau spec version",
        })
    }
}
impl std::error::Error for TauError {}

pub type TauResult<T> = Result<T, TauError>;

/// One admitted knot: coordinate and rate in nano-units.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TauKnot {
    pub at: u64,
    pub rate_nano: i64,
}

/// Versioned, serializable form of a τ map: an editorial decision that can
/// be persisted in a journal or sidecar and replayed bit-exactly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TauSpec {
    pub version: u32,
    pub unit: TauUnit,
    pub knots: Vec<TauKnot>,
}

/// Exact piecewise-linear rate map and its integral. See module docs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tau {
    unit: TauUnit,
    /// `(at, rate_nano, prefix)` where `prefix / (2 * RATE_SCALE)` is the
    /// exact phase at the knot. Prefixes telescope: splitting a segment at
    /// an interior knot with the interpolated rate preserves every phase.
    knots: Vec<(u64, i64, i128)>,
}

impl Tau {
    pub fn new(unit: TauUnit, knots: &[(u64, i64)]) -> TauResult<Self> {
        if !(2..=MAX_KNOTS).contains(&knots.len())
            || knots.windows(2).any(|w| w[0].0 >= w[1].0)
        {
            return Err(TauError::InvalidKnots);
        }
        if knots.iter().any(|k| k.1.abs() > MAX_RATE_NANO) {
            return Err(TauError::RateOutOfRange);
        }
        if knots[knots.len() - 1].0 - knots[0].0 > MAX_SPAN {
            return Err(TauError::SpanTooLarge);
        }
        let mut table = Vec::with_capacity(knots.len());
        let mut prefix: i128 = 0;
        for (i, &(at, rate)) in knots.iter().enumerate() {
            if i > 0 {
                let (prev_at, prev_rate, _) = table[i - 1];
                // Trapezoid: Δ·(r_a + r_b) in units of 1/(2·RATE_SCALE).
                prefix += i128::from(at - prev_at) * i128::from(prev_rate + rate);
            }
            table.push((at, rate, prefix));
        }
        Ok(Self { unit, knots: table })
    }

    /// Editorial admission: permille rates are exact nano multiples.
    pub fn from_permille(unit: TauUnit, knots: &[(u64, i32)]) -> TauResult<Self> {
        let admitted: Vec<(u64, i64)> =
            knots.iter().map(|&(at, p)| (at, i64::from(p) * 1_000_000)).collect();
        Self::new(unit, &admitted)
    }

    /// Constant-rate map over `[0, duration]` — the retime special case.
    pub fn constant(unit: TauUnit, duration: u64, rate_nano: i64) -> TauResult<Self> {
        if duration == 0 {
            return Err(TauError::InvalidKnots);
        }
        Self::new(unit, &[(0, rate_nano), (duration, rate_nano)])
    }

    /// Frame-anchored editorial map on the 48 kHz clock: knot coordinates
    /// are absolute sample boundaries relative to the first knot, floored
    /// once at admission exactly like the editorial clock itself.
    pub fn from_frame_knots(rate: Rate, knots: &[(u64, i32)]) -> TauResult<Self> {
        rate.validate().map_err(|_| TauError::InvalidKnots)?;
        if knots.is_empty() {
            return Err(TauError::InvalidKnots);
        }
        let boundary = |frame: u64| -> TauResult<u64> {
            let num = u128::from(frame) * 48_000 * u128::from(rate.den);
            u64::try_from(num / u128::from(rate.num)).map_err(|_| TauError::Overflow)
        };
        let origin = boundary(knots[0].0)?;
        let admitted: Vec<(u64, i32)> = knots
            .iter()
            .map(|&(frame, permille)| {
                boundary(frame)
                    .and_then(|b| b.checked_sub(origin).ok_or(TauError::InvalidKnots))
                    .map(|at| (at, permille))
            })
            .collect::<TauResult<_>>()?;
        Self::from_permille(TauUnit::Samples48k, &admitted)
    }

    pub fn from_spec(spec: &TauSpec) -> TauResult<Self> {
        if spec.version != SPEC_VERSION {
            return Err(TauError::UnsupportedSpecVersion);
        }
        let knots: Vec<(u64, i64)> =
            spec.knots.iter().map(|k| (k.at, k.rate_nano)).collect();
        Self::new(spec.unit, &knots)
    }

    pub fn to_spec(&self) -> TauSpec {
        TauSpec {
            version: SPEC_VERSION,
            unit: self.unit,
            knots: self
                .knots
                .iter()
                .map(|&(at, rate_nano, _)| TauKnot { at, rate_nano })
                .collect(),
        }
    }

    pub fn unit(&self) -> TauUnit {
        self.unit
    }
    pub fn start(&self) -> u64 {
        self.knots[0].0
    }
    pub fn end(&self) -> u64 {
        self.knots[self.knots.len() - 1].0
    }
    pub fn span(&self) -> u64 {
        self.end() - self.start()
    }
    pub fn knots(&self) -> Vec<TauKnot> {
        self.to_spec().knots
    }
    pub fn is_strictly_positive(&self) -> bool {
        self.knots.iter().all(|k| k.1 > 0)
    }
    pub fn is_nonnegative(&self) -> bool {
        self.knots.iter().all(|k| k.1 >= 0)
    }

    fn segment(&self, at: u64) -> TauResult<usize> {
        if at < self.start() || at > self.end() {
            return Err(TauError::OutsideDomain);
        }
        Ok(self.knots.partition_point(|k| k.0 <= at) - 1)
    }

    /// Exact phase as an unreduced rational `(numerator, denominator)`,
    /// denominator positive. This is τ(at) with no rounding at all.
    pub fn phase_rational(&self, at: u64) -> TauResult<(i128, u128)> {
        let i = self.segment(at)?;
        let (a, ra, prefix) = self.knots[i];
        if i + 1 == self.knots.len() {
            return Ok((prefix, 2 * RATE_SCALE as u128));
        }
        let (b, rb, _) = self.knots[i + 1];
        let d = i128::from(b - a);
        let x = i128::from(at - a);
        // ∫ over the linear segment; positive even while decelerating.
        let num = prefix * d + x * (i128::from(ra) * (2 * d - x) + i128::from(rb) * x);
        let den = 2 * RATE_SCALE as u128 * (b - a) as u128;
        Ok((num, den))
    }

    /// Exact phase decomposed as `(whole, remainder, denominator)` with
    /// mathematical floor: `phase = whole + remainder/denominator`,
    /// `0 <= remainder < denominator`, also for negative phases.
    pub fn phase_at(&self, at: u64) -> TauResult<(i64, u64, u64)> {
        let (num, den) = self.phase_rational(at)?;
        let den_i = i128::try_from(den).map_err(|_| TauError::Overflow)?;
        let whole = i64::try_from(num.div_euclid(den_i)).map_err(|_| TauError::Overflow)?;
        let rem = u64::try_from(num.rem_euclid(den_i)).map_err(|_| TauError::Overflow)?;
        let den = u64::try_from(den).map_err(|_| TauError::Overflow)?;
        Ok((whole, rem, den))
    }

    /// Exact phase at a rational coordinate `at_num / at_den`, for callers
    /// whose coordinate is not an integer (style-curve presentation).
    /// Checked arithmetic: large denominators on long sample-domain spans
    /// are rejected with [`TauError::Overflow`] instead of wrapping.
    pub fn phase_at_rational(&self, at_num: u64, at_den: u64) -> TauResult<(i64, u128, u128)> {
        if at_den == 0 {
            return Err(TauError::InvalidKnots);
        }
        let q = i128::from(at_den);
        // Locate the segment by cross-multiplication, no floating point.
        let scaled = |at: u64| u128::from(at) * u128::from(at_den);
        if u128::from(at_num) < scaled(self.start()) || u128::from(at_num) > scaled(self.end())
        {
            return Err(TauError::OutsideDomain);
        }
        let i = self
            .knots
            .partition_point(|k| scaled(k.0) <= u128::from(at_num))
            - 1;
        let (a, ra, prefix) = self.knots[i];
        if i + 1 == self.knots.len() {
            let den = 2 * RATE_SCALE as u128;
            let whole =
                i64::try_from(prefix.div_euclid(den as i128)).map_err(|_| TauError::Overflow)?;
            let rem = prefix.rem_euclid(den as i128) as u128;
            return Ok((whole, rem, den));
        }
        let (b, rb, _) = self.knots[i + 1];
        let d = i128::from(b - a);
        // x = p/q is the offset into the segment.
        let p = i128::from(at_num) - i128::from(a) * q;
        let mul = |a: i128, b: i128| a.checked_mul(b).ok_or(TauError::Overflow);
        let num = mul(mul(mul(prefix, d)?, q)?, q)?
            + mul(mul(mul(i128::from(ra), 2 * d)?, p)?, q)?
            + mul(mul(i128::from(rb - ra), p)?, p)?;
        let den = 2 * RATE_SCALE as u128 * (b - a) as u128 * (at_den as u128).pow(2);
        let den_i = i128::try_from(den).map_err(|_| TauError::Overflow)?;
        let whole = i64::try_from(num.div_euclid(den_i)).map_err(|_| TauError::Overflow)?;
        let rem = num.rem_euclid(den_i) as u128;
        Ok((whole, rem, den))
    }

    /// Exact instantaneous rate r(at) in nano-units as `(numerator,
    /// denominator)`. At the final knot this is the last admitted rate.
    pub fn rate_at(&self, at: u64) -> TauResult<(i64, u64)> {
        let i = self.segment(at)?;
        let (a, ra, _) = self.knots[i];
        if i + 1 == self.knots.len() {
            return Ok((ra, 1));
        }
        let (b, rb, _) = self.knots[i + 1];
        let d = (b - a) as i128;
        let x = i128::from(at - a);
        let num = i128::from(ra) * (d - x) + i128::from(rb) * x;
        Ok((
            i64::try_from(num).map_err(|_| TauError::Overflow)?,
            b - a,
        ))
    }

    /// Conservative exclusive coverage: ceiling of the exact phase, the
    /// single final rounding a source reservation is allowed to make.
    pub fn coverage_ceil(&self, at: u64) -> TauResult<i64> {
        let (whole, rem, _) = self.phase_at(at)?;
        whole.checked_add(i64::from(rem != 0)).ok_or(TauError::Overflow)
    }

    /// Source units consumed by the whole map, ceiling-rounded once.
    pub fn consumed_ceil(&self) -> TauResult<i64> {
        self.coverage_ceil(self.end())
    }

    /// Exact integer phase bounds `(floor of minimum, ceiling of maximum)`
    /// over `[start, through]`, including interior extrema where the rate
    /// crosses zero. Conservative by less than one unit on each side.
    pub fn bounds_samples_through(&self, through: u64) -> TauResult<(i64, i64)> {
        let mut lo = i64::MAX;
        let mut hi = i64::MIN;
        for (num, den) in self.bound_candidates(through)? {
            let den_i = i128::try_from(den).map_err(|_| TauError::Overflow)?;
            let floor = i64::try_from(num.div_euclid(den_i)).map_err(|_| TauError::Overflow)?;
            let ceil = floor + i64::from(num.rem_euclid(den_i) != 0);
            lo = lo.min(floor);
            hi = hi.max(ceil);
        }
        Ok((lo, hi))
    }

    pub fn bounds_samples(&self) -> (i64, i64) {
        // `end` is always inside the domain.
        self.bounds_samples_through(self.end()).expect("tau bounds")
    }

    /// Presentation/validation view of the exact bound candidates.
    /// Never use this to sample media; use [`Tau::phase_at`].
    pub fn bounds_f64_through(&self, through: u64) -> TauResult<(f64, f64)> {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for (num, den) in self.bound_candidates(through)? {
            let v = num as f64 / den as f64;
            lo = lo.min(v);
            hi = hi.max(v);
        }
        Ok((lo, hi))
    }

    pub fn bounds_f64(&self) -> (f64, f64) {
        self.bounds_f64_through(self.end()).expect("tau bounds")
    }

    /// Exact phase candidates for extrema over `[start, through]`: every
    /// knot phase in range, the phase at `through`, and each interior
    /// zero-crossing extremum `[prefix·(r_a−r_b) + r_a²·d] / [2S·(r_a−r_b)]`.
    fn bound_candidates(&self, through: u64) -> TauResult<Vec<(i128, u128)>> {
        if through < self.start() || through > self.end() {
            return Err(TauError::OutsideDomain);
        }
        let mut out = Vec::new();
        for w in self.knots.windows(2) {
            let (a, ra, prefix) = w[0];
            let (b, rb, _) = w[1];
            if a > through {
                break;
            }
            out.push((prefix, 2 * RATE_SCALE as u128));
            if ra != 0 && rb != 0 && (ra < 0) != (rb < 0) {
                // Zero crossing at a + d·r_a/(r_a−r_b); include it only
                // when it lies at or before `through` (exact comparison).
                let d = i128::from(b - a);
                let cross_num = i128::from(a) * i128::from(ra - rb) + d * i128::from(ra);
                let cross_den = i128::from(ra - rb);
                let inside = if cross_den > 0 {
                    cross_num <= i128::from(through) * cross_den
                } else {
                    cross_num >= i128::from(through) * cross_den
                };
                if inside {
                    let num = prefix * i128::from(ra - rb)
                        + i128::from(ra) * i128::from(ra) * d;
                    let den = 2 * RATE_SCALE as i128 * i128::from(ra - rb);
                    out.push(if den > 0 {
                        (num, den as u128)
                    } else {
                        (-num, (-den) as u128)
                    });
                }
            }
        }
        out.push(self.phase_rational(through)?);
        Ok(out)
    }

    /// τ⁻¹ as an exact floor: the largest coordinate whose phase is at or
    /// below `phase_num / phase_den`. Requires strictly positive rates —
    /// a freeze or reversal has no single-valued inverse and is rejected.
    /// The target denominator is capped so comparison stays exact in i128.
    pub fn inverse_floor(&self, phase_num: i128, phase_den: u128) -> TauResult<u64> {
        if !self.is_strictly_positive() || phase_den == 0 || phase_den > 1_000_000_000_000_000_000
        {
            return Err(TauError::NotInvertible);
        }
        let target_whole = phase_num.div_euclid(phase_den as i128);
        let target_rem = phase_num.rem_euclid(phase_den as i128) as u128;
        let phase_le_target = |at: u64| -> TauResult<bool> {
            let (whole, rem, den) = self.phase_at(at)?;
            Ok(match i128::from(whole).cmp(&target_whole) {
                std::cmp::Ordering::Less => true,
                std::cmp::Ordering::Greater => false,
                // rem/den <= target_rem/phase_den, cross-multiplied exact.
                std::cmp::Ordering::Equal => {
                    u128::from(rem) * phase_den <= target_rem * u128::from(den)
                }
            })
        };
        if phase_num < 0 || !phase_le_target(self.start())? {
            return Err(TauError::NotInvertible);
        }
        if phase_le_target(self.end())? {
            // Target at or beyond the total phase: only exact equality is
            // invertible; anything beyond is outside the map.
            let (whole, rem, den) = self.phase_at(self.end())?;
            let equal = i128::from(whole) == target_whole
                && u128::from(rem) * phase_den == target_rem * u128::from(den);
            return if equal { Ok(self.end()) } else { Err(TauError::NotInvertible) };
        }
        let (mut lo, mut hi) = (self.start(), self.end());
        while lo + 1 < hi {
            let mid = lo + (hi - lo) / 2;
            if phase_le_target(mid)? {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Ok(lo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn permille(knots: &[(u64, i32)]) -> Tau {
        Tau::from_permille(TauUnit::Samples48k, knots).unwrap()
    }

    #[test]
    fn acceleration_deceleration_exact() {
        // 1s at 30fps-equivalent samples, rate 1x -> 2x: mean 1.5x.
        let up = permille(&[(0, 1000), (48_000, 2000)]);
        assert_eq!(up.phase_at(24_000).unwrap(), (30_000, 0, 2_000_000_000 * 48_000));
        assert_eq!(up.consumed_ceil().unwrap(), 72_000);
        let down = permille(&[(0, 2000), (48_000, 1000)]);
        assert_eq!(down.phase_at(24_000).unwrap().0, 42_000);
        assert_eq!(down.consumed_ceil().unwrap(), 72_000);
        // Derivative r(t) at the midpoint is exactly 1.5x.
        let (num, den) = up.rate_at(24_000).unwrap();
        assert_eq!(num, 3 * RATE_SCALE / 2 * den as i64);
        assert_eq!(up.rate_at(48_000).unwrap(), (2 * RATE_SCALE, 1));
    }

    #[test]
    fn freeze_and_reversal_bounds() {
        // Frame-domain style curve: 2x -> -2x over 10 frames.
        let tau = Tau::from_permille(TauUnit::Frames, &[(0, 2000), (10, -2000)]).unwrap();
        assert_eq!(tau.phase_at(5).unwrap().0, 5);
        assert_eq!(tau.phase_at(10).unwrap().0, 0);
        assert_eq!(tau.bounds_samples(), (0, 5));
        assert_eq!(tau.bounds_f64(), (0.0, 5.0));
        assert!(!tau.is_nonnegative());
        assert!(tau.inverse_floor(5, 1).is_err());
        let freeze = Tau::from_permille(TauUnit::Frames, &[(0, 0), (10, 0)]).unwrap();
        assert_eq!(freeze.consumed_ceil().unwrap(), 0);
        assert!(freeze.inverse_floor(0, 1).is_err());
    }

    #[test]
    fn ntsc_frame_knots_anchor_to_absolute_boundaries() {
        let flat = Tau::from_frame_knots(Rate::FPS_29_97, &[(0, 1000), (30, 1000)]).unwrap();
        assert_eq!(flat.end(), 48_048);
        assert_eq!(flat.consumed_ceil().unwrap(), 48_048);
        // Fractional coverage: no per-segment rounding, one ceiling.
        let bump = Tau::from_frame_knots(Rate::FPS_29_97, &[(1, 1000), (2, 1001), (3, 1000)])
            .unwrap();
        let n = bump.end();
        assert_eq!(n, 3203);
        assert_eq!(bump.consumed_ceil().unwrap(), (n * 2001).div_ceil(2000) as i64);
    }

    #[test]
    fn telescoping_split_preserves_phase() {
        // Splitting at an interior point with the interpolated rate
        // (1.25x at the midpoint of 1x -> 1.5x) changes nothing.
        let whole = permille(&[(0, 1000), (96_000, 1500)]);
        let split = permille(&[(0, 1000), (48_000, 1250), (96_000, 1500)]);
        for at in [0, 12_345, 48_000, 71_999, 96_000] {
            let (a_num, a_den) = whole.phase_rational(at).unwrap();
            let (b_num, b_den) = split.phase_rational(at).unwrap();
            assert_eq!(a_num * b_den as i128, b_num * a_den as i128, "at {at}");
        }
        assert_eq!(whole.consumed_ceil().unwrap(), 120_000);
    }

    #[test]
    fn ten_minute_invariants() {
        // 10 minutes at 30 fps, rate alternating 1x/1.5x every minute.
        let knots: Vec<(u64, i32)> = (0..=10)
            .map(|m| (m * 1800, if m % 2 == 0 { 1000 } else { 1500 }))
            .collect();
        let tau = Tau::from_frame_knots(Rate::FPS_30, &knots).unwrap();
        assert_eq!(tau.end(), 28_800_000);
        // Independent trapezoid expectation, computed from first principles.
        let mut expected: i128 = 0;
        for w in knots.windows(2) {
            let span = i128::from((w[1].0 - w[0].0) * 1600);
            expected += span * i128::from(w[0].1 + w[1].1) / 2000;
        }
        assert_eq!(i128::from(tau.consumed_ceil().unwrap()), expected);
        // Monotone phase and inverse∘direct = identity at minute marks.
        let mut previous = -1;
        for m in 0..=10u64 {
            let at = m * 2_880_000;
            let (whole, rem, den) = tau.phase_at(at).unwrap();
            assert!(whole > previous || m == 0);
            previous = whole;
            let num = i128::from(whole) * i128::from(den) + i128::from(rem);
            assert_eq!(tau.inverse_floor(num, u128::from(den)).unwrap(), at);
        }
        // Inverse of a phase between samples floors, never overshoots.
        let (whole, _, _) = tau.phase_at(1_000_000).unwrap();
        let back = tau.inverse_floor(i128::from(whole), 1).unwrap();
        assert!(back <= 1_000_000);
        assert!(tau.phase_at(back).unwrap().0 <= whole);
        assert!(tau.inverse_floor(expected + 1, 1).is_err());
    }

    #[test]
    fn spec_roundtrip_and_rejection() {
        let tau = permille(&[(1600, 500), (48_000, 2000), (96_000, 1000)]);
        let spec = tau.to_spec();
        let json = serde_json::to_string(&spec).unwrap();
        let back: TauSpec = serde_json::from_str(&json).unwrap();
        assert_eq!(Tau::from_spec(&back).unwrap(), tau);
        let mut future = spec.clone();
        future.version = SPEC_VERSION + 1;
        assert_eq!(Tau::from_spec(&future), Err(TauError::UnsupportedSpecVersion));
        assert_eq!(
            Tau::new(TauUnit::Frames, &[(0, MAX_RATE_NANO + 1), (1, 0)]),
            Err(TauError::RateOutOfRange)
        );
        assert_eq!(
            Tau::new(TauUnit::Frames, &[(0, 0), (MAX_SPAN + 1, 0)]),
            Err(TauError::SpanTooLarge)
        );
        assert_eq!(
            Tau::new(TauUnit::Frames, &[(5, 0), (5, 0)]),
            Err(TauError::InvalidKnots)
        );
        assert_eq!(tau.phase_at(1599), Err(TauError::OutsideDomain));
        assert_eq!(tau.phase_at(96_001), Err(TauError::OutsideDomain));
    }

    #[test]
    fn rational_coordinate_matches_integer() {
        let tau = Tau::from_permille(TauUnit::Frames, &[(0, 1000), (10, 3000)]).unwrap();
        // Integral to 5 frames: mean rate 1.5x over 5 = 7.5 frames.
        let (whole, rem, den) = tau.phase_at_rational(5_000_000, 1_000_000).unwrap();
        assert_eq!(whole, 7);
        assert_eq!(rem * 2, den);
        let (whole, rem, den) = tau.phase_at(5).unwrap();
        assert_eq!((whole, rem as u128 * 2), (7, den as u128));
        assert!(tau.phase_at_rational(11, 1).is_err());
    }
}
