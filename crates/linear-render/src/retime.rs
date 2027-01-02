//! Style-sidecar rate curves, evaluated by the single τ(t) authority
//! (`douno_core::tau::Tau`) in timeline-local frame coordinates.
//!
//! The serialized form is unchanged (`keys: [{frame, rate}]`, rates in
//! `-8..=8`, freeze and reverse admitted). Admission rounds each `f64`
//! rate once to the nearest nano-unit; from there the integral is exact
//! rational arithmetic and sampling rounds exactly once (floor) when the
//! frame-domain phase is converted to 48 kHz source samples. There is no
//! second floating-point integrator in this crate.
use douno_core::tau::{Tau, TauUnit, RATE_SCALE};
use douno_core::{Clip, OutputProfile, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct RateKey {
    pub frame: u64,
    pub rate: f64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ramp {
    pub keys: Vec<RateKey>,
}

/// Two hours at 60 fps: the editorial frame budget for a sidecar curve.
const MAX_FRAME: u64 = 7200 * 60;

impl Ramp {
    pub fn validate(&self) -> Result<()> {
        if self.keys.is_empty()
            || self.keys.len() > 4096
            || self.keys[0].frame != 0
            || self.keys.windows(2).any(|x| x[0].frame >= x[1].frame)
            || self.keys[self.keys.len() - 1].frame > MAX_FRAME
            || self
                .keys
                .iter()
                .any(|x| !x.rate.is_finite() || !(-8.0..=8.0).contains(&x.rate))
        {
            return Err(
                "invalid rate curve: first key 0, strictly increasing frames, rates -8..8".into(),
            );
        }
        Ok(())
    }

    /// Admit the curve into τ, extending the final rate constantly to
    /// `through` when the caller evaluates past the last key (the sidecar
    /// contract has always extrapolated the last rate).
    fn tau(&self, through: u64) -> Result<Tau> {
        self.validate()?;
        let mut knots: Vec<(u64, i64)> = self
            .keys
            .iter()
            .map(|k| (k.frame, (k.rate * RATE_SCALE as f64).round() as i64))
            .collect();
        let last = knots[knots.len() - 1];
        let end = through.max(last.0).max(1);
        if end > last.0 {
            knots.push((end, last.1));
        }
        Ok(Tau::new(TauUnit::Frames, &knots)?)
    }

    /// Exact integral in frames at a (possibly fractional) local frame.
    /// The coordinate is quantized once to micro-frames; the integral
    /// itself is the exact τ phase. Returns NaN for an invalid curve or
    /// a coordinate outside the editorial budget — call `validate` first.
    pub fn integral(&self, f: f64) -> f64 {
        if !f.is_finite() || f > MAX_FRAME as f64 {
            return f64::NAN;
        }
        if f <= 0. {
            return if self.validate().is_ok() { 0. } else { f64::NAN };
        }
        let through = f.ceil() as u64;
        let Ok(tau) = self.tau(through) else { return f64::NAN };
        let micro = (f * 1_000_000.).round() as u64;
        match tau.phase_at_rational(micro, 1_000_000) {
            Ok((whole, rem, den)) => whole as f64 + rem as f64 / den as f64,
            Err(_) => f64::NAN,
        }
    }

    /// Phase bounds in frames over `[0, last]`, including interior
    /// extrema where the rate crosses zero. Presentation/validation view
    /// of exact τ candidates; sampling uses `sample`, never this.
    pub fn bounds(&self, last: u64) -> (f64, f64) {
        let Ok(tau) = self.tau(last) else { return (f64::NAN, f64::NAN) };
        tau.bounds_f64_through(last).unwrap_or((f64::NAN, f64::NAN))
    }
}

/// Source sample for local frame `f`: exact τ phase in frames converted
/// to 48 kHz samples with one final floor. Without a ramp, the neutral
/// absolute-boundary mapping of the editorial clock.
pub fn sample(p: &OutputProfile, c: &Clip, r: Option<&Ramp>, f: u64) -> Result<u64> {
    if f >= c.frames {
        return Err("retime outside clip".into());
    }
    if let Some(r) = r {
        let tau = r.tau(f)?;
        let (whole, rem, den) = tau.phase_at(f)?;
        // floor(phase_frames * 48000 * fps.den / fps.num), exact.
        let phase_num = i128::from(whole) * i128::from(den) + i128::from(rem);
        let num = phase_num * 48_000 * i128::from(p.fps.den);
        let den = i128::from(den) * i128::from(p.fps.num);
        let offset = num.div_euclid(den);
        let at = i128::from(c.source_start) + offset;
        if at < 0 || at >= i128::from(u64::MAX) {
            return Err("retime outside source".into());
        }
        Ok(at as u64)
    } else {
        let frame = c.start_frame.checked_add(f).ok_or("timeline frame overflow")?;
        let at = p.checked_samples_at(frame)?;
        let origin = p.checked_samples_at(c.start_frame)?;
        c.source_start
            .checked_add((at - origin).try_into()?)
            .ok_or_else(|| "source time overflow".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use douno_core::Rational;

    fn profile(num: u32, den: u32) -> OutputProfile {
        OutputProfile { width: 1920, height: 1080, fps: Rational { num, den } }
    }
    fn clip(frames: u64, source_start: u64) -> Clip {
        Clip { id: 1, asset_id: "a".into(), start_frame: 0, frames, source_start, locked: false }
    }

    #[test]
    fn ramp_area() {
        let r = Ramp { keys: vec![RateKey { frame: 0, rate: 1. }, RateKey { frame: 10, rate: 3. }] };
        assert_eq!(r.integral(5.), 7.5);
        assert_eq!(r.integral(10.), 20.);
        assert_eq!(r.integral(20.), 50.);
    }

    #[test]
    fn reversal_extremum() {
        let r = Ramp { keys: vec![RateKey { frame: 0, rate: 2. }, RateKey { frame: 10, rate: -2. }] };
        assert_eq!(r.bounds(10), (0., 5.));
        assert_eq!(r.integral(5.), 5.);
        assert_eq!(r.integral(10.), 0.);
    }

    #[test]
    fn sample_exact_ntsc_one_floor() {
        // Neutral 1x curve at 29.97: frame 30 is exactly 48048 samples,
        // frame 1 floors 1601.6 once. No f64 in the path.
        let r = Ramp { keys: vec![RateKey { frame: 0, rate: 1. }, RateKey { frame: 30, rate: 1. }] };
        let p = profile(30000, 1001);
        let c = clip(31, 1000);
        assert_eq!(sample(&p, &c, Some(&r), 30).unwrap(), 49_048);
        assert_eq!(sample(&p, &c, Some(&r), 1).unwrap(), 2_601);
        // 2x constant: frame 15 consumes the same 48048 samples.
        let fast = Ramp { keys: vec![RateKey { frame: 0, rate: 2. }] };
        assert_eq!(sample(&p, &c, Some(&fast), 15).unwrap(), 49_048);
    }

    #[test]
    fn freeze_and_reverse_sampling() {
        let p = profile(30, 1);
        let c = clip(60, 48_000);
        let freeze = Ramp { keys: vec![RateKey { frame: 0, rate: 0. }] };
        assert_eq!(sample(&p, &c, Some(&freeze), 59).unwrap(), 48_000);
        // Reverse from a later source point walks backwards exactly.
        let reverse = Ramp { keys: vec![RateKey { frame: 0, rate: -1. }] };
        assert_eq!(sample(&p, &c, Some(&reverse), 30).unwrap(), 0);
        assert!(sample(&p, &c, Some(&reverse), 31).is_err());
        assert!(sample(&p, &c, Some(&freeze), 60).is_err());
    }

    #[test]
    fn sidecar_json_unchanged_and_validated() {
        let r: Ramp = serde_json::from_str(r#"{"keys":[{"frame":0,"rate":0.65},{"frame":10,"rate":0.65}]}"#).unwrap();
        r.validate().unwrap();
        assert!((r.integral(10.) - 6.5).abs() < 1e-9);
        let bad = Ramp { keys: vec![RateKey { frame: 0, rate: 9. }] };
        assert!(bad.validate().is_err());
        assert!(bad.integral(1.).is_nan());
    }
}
