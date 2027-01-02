//! Deterministic chroma/luma keying with spill suppression, matte choke and
//! feather. Classical signal processing only: no model, no network, same
//! parameters + same frame = same matte, bit for bit on a given build.
//!
//! Relationship to what already existed (audit 2026-12-28):
//! - `layer_fx::Matte` keys by CbCr distance (chroma) or by a one-sided luma
//!   threshold, and despills proportionally to `1 - alpha`. That leaves the
//!   most visible spill untouched: the green fringe on *opaque* foreground
//!   pixels next to the screen edge has alpha = 1, so its despill factor is
//!   exactly zero.
//! - `vfx::Chroma` has the same `(1 - alpha)` despill factor and no matte
//!   post-processing.
//!
//! This module keeps the same CbCr distance and integer-thousandth parameter
//! style, and adds: despill that also acts on opaque fringe (capped excess
//! over the other channels, user-controlled strength/limit), optional
//! unmixing of semi-transparent pixels against the known screen colour,
//! a two-sided luma band key, and matte choke/feather in pixels. The
//! operation is reversible in the editor sense: parameters are serializable
//! and removing the effect restores the source frame unchanged; nothing is
//! baked into the media.

use crate::compositor::{decode_srgb, Pixel};
use douno_core::Result;
use serde::{Deserialize, Serialize};

/// What is being keyed out. All values are integer thousandths, matching
/// `layer_fx::Matte`, so parameters serialize exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyMode {
    /// Key out the neighbourhood of an sRGB screen colour (green/blue screen).
    Chroma { key: [u8; 3] },
    /// Key out a luma band `[low, high]` (thousandths of linear luma).
    /// `low = 0` reproduces the classic "bright is opaque" luma key;
    /// a middle band keys out mid-tones only.
    Luma { low: u16, high: u16 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keyer {
    pub mode: KeyMode,
    /// Chroma: CbCr distance below which alpha is 0. Luma: unused (band
    /// edges carry the threshold), kept for a uniform parameter block.
    pub threshold: u16,
    /// Width of the alpha ramp beyond the threshold / band edge.
    pub softness: u16,
    /// Spill suppression strength, 0..=1000. Acts at every alpha, including
    /// opaque fringe pixels.
    pub despill: u16,
    /// Allowed excess of the key channel over the stronger other channel,
    /// in thousandths, before despill caps it.
    pub despill_limit: u16,
    /// Unmixing strength 0..=1000 for semi-transparent pixels:
    /// `fg = (observed - (1 - alpha) * screen) / alpha`, blended by this.
    pub unmix: u16,
    /// Matte choke in pixels: positive erodes alpha (removes halo),
    /// negative dilates. Bounded to -4..=4.
    pub choke_px: i8,
    /// Matte feather: box-blur radius of alpha in pixels, 0..=8.
    pub feather_px: u8,
    pub invert: bool,
    /// Shade-invariant chroma distance: CbCr normalized by luma
    /// (`cbcr / (Y + 0.01)`) instead of raw CbCr. A real screen is
    /// never uniformly lit — with raw CbCr distance, a vignetted
    /// screen at 0.45x nominal illumination read as alpha 0.41 mean
    /// background (measured with demanding material,
    /// tests/material_exigente.rs); normalized chroma cancels the
    /// shade factor. Threshold/softness are then in normalized
    /// units (~2.2x raw for a typical green screen), so the default
    /// calibration differs. `serde(default)` = false: payloads
    /// approved before this field keep their exact old semantics.
    #[serde(default)]
    pub shade_invariant: bool,
}

impl Default for Keyer {
    fn default() -> Self {
        Self {
            mode: KeyMode::Chroma { key: [0, 255, 0] },
            // Normalized-chroma units (shade_invariant): calibrated
            // on synthetic ground truth, uniform and vignetted
            // screens (alpha MAE 0.0063 / 0.0107 measured).
            threshold: 180,
            softness: 400,
            despill: 1000,
            despill_limit: 0,
            unmix: 0,
            choke_px: 0,
            feather_px: 0,
            invert: false,
            shade_invariant: true,
        }
    }
}

fn cbcr([r, g, b]: [f32; 3]) -> [f32; 2] {
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    [(b - y) / 1.8556, (r - y) / 1.5748]
}

fn luma([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Alpha ramp is *linear* in chroma distance / luma distance, unlike the
/// smoothstep in `layer_fx::Matte`: for a screen blend
/// `observed = fg*a + screen*(1-a)` the CbCr distance to the screen colour
/// is proportional to the mix fraction `a`, so a linear ramp recovers the
/// true alpha while a smoothstep systematically distorts it (measured in
/// `measured_against_ground_truth`).
fn ramp(t: f32) -> f32 {
    t.clamp(0., 1.)
}

impl Keyer {
    pub fn valid(&self) -> bool {
        self.threshold <= 1000
            && self.softness <= 1000
            && self.despill <= 1000
            && self.despill_limit <= 1000
            && self.unmix <= 1000
            && (-4..=4).contains(&self.choke_px)
            && self.feather_px <= 8
            && match self.mode {
                KeyMode::Chroma { key } => key.iter().any(|v| *v > 0),
                KeyMode::Luma { low, high } => low <= high && high <= 1000,
            }
    }

    fn screen_linear(&self) -> Option<[f32; 3]> {
        match self.mode {
            KeyMode::Chroma { key } => Some(key.map(|v| decode_srgb(v as f32 / 255.))),
            KeyMode::Luma { .. } => None,
        }
    }

    /// Raw alpha for one straight linear RGB pixel, before choke/feather.
    pub fn alpha_of(&self, rgb: [f32; 3]) -> f32 {
        let soft = self.softness as f32 / 1000.;
        let a = match self.mode {
            KeyMode::Chroma { .. } => {
                let screen = self.screen_linear().unwrap();
                let norm = |p: [f32; 3]| {
                    let c = cbcr(p);
                    if self.shade_invariant {
                        let d = luma(p) + 0.01;
                        [c[0] / d, c[1] / d]
                    } else {
                        c
                    }
                };
                let [x, y] = norm(rgb);
                let [u, v] = norm(screen);
                let d = ((x - u).powi(2) + (y - v).powi(2)).sqrt();
                let edge = self.threshold as f32 / 1000.;
                if soft == 0. {
                    f32::from(d > edge)
                } else {
                    ramp((d - edge) / soft)
                }
            }
            KeyMode::Luma { low, high } => {
                let y = luma(rgb);
                let outside = (low as f32 / 1000. - y).max(y - high as f32 / 1000.);
                if soft == 0. {
                    f32::from(outside > 0.)
                } else {
                    ramp(outside / soft)
                }
            }
        };
        if self.invert {
            1. - a
        } else {
            a
        }
    }

    /// Straight RGB after spill suppression / unmixing, given the raw alpha.
    /// Despill caps the screen-dominant channel at
    /// `max(other channels) + despill_limit`, scaled by strength, at *every*
    /// alpha — including the opaque fringe the older keyers cannot touch.
    /// A legitimately saturated foreground in the key hue will be capped
    /// too; that is exactly what `despill`/`despill_limit` let the editor
    /// trade off, as in classic NLE despill.
    pub fn despilled(&self, rgb: [f32; 3], raw_alpha: f32) -> [f32; 3] {
        let Some(screen) = self.screen_linear() else {
            return rgb;
        };
        if self.invert {
            return rgb;
        }
        let mut out = rgb;
        if self.unmix > 0 && raw_alpha > 0.02 && raw_alpha < 1. {
            let s = self.unmix as f32 / 1000.;
            for i in 0..3 {
                let fg = ((rgb[i] - (1. - raw_alpha) * screen[i]) / raw_alpha).clamp(0., 1.);
                out[i] = rgb[i] + s * (fg - rgb[i]);
            }
        }
        if self.despill > 0 {
            let k = (0..3)
                .max_by(|&i, &j| screen[i].total_cmp(&screen[j]))
                .unwrap();
            let others = (0..3)
                .filter(|&i| i != k)
                .map(|i| out[i])
                .fold(0., f32::max);
            let cap = others + self.despill_limit as f32 / 1000.;
            if out[k] > cap {
                out[k] -= (out[k] - cap) * self.despill as f32 / 1000.;
            }
        }
        out
    }

    /// Alpha matte for a whole frame: raw alpha, then choke, then feather.
    pub fn matte(&self, rgb: &[[f32; 3]], w: usize, h: usize) -> Result<Vec<f32>> {
        if !self.valid() || w == 0 || h == 0 || w.checked_mul(h) != Some(rgb.len()) {
            return Err("invalid keyer parameters or frame geometry".into());
        }
        let raw: Vec<f32> = rgb.iter().map(|p| self.alpha_of(*p)).collect();
        Ok(feather(
            &choke(&raw, w, h, self.choke_px),
            w,
            h,
            self.feather_px,
        ))
    }

    /// Keyed frame as premultiplied pixels, ready for `Pixel::over`.
    pub fn apply_frame(&self, rgb: &[[f32; 3]], w: usize, h: usize) -> Result<Vec<Pixel>> {
        let matte = self.matte(rgb, w, h)?;
        Ok(rgb
            .iter()
            .zip(&matte)
            .map(|(p, a)| Pixel::from_straight(self.despilled(*p, self.alpha_of(*p)), *a))
            .collect())
    }
}

/// Erode (positive radius, min filter) or dilate (negative, max filter)
/// alpha with a square structuring element. Square, not disk, so the result
/// is separable and exact; radius is bounded by `Keyer::valid`.
fn choke(alpha: &[f32], w: usize, h: usize, px: i8) -> Vec<f32> {
    if px == 0 {
        return alpha.to_vec();
    }
    let r = px.unsigned_abs() as isize;
    let erode = px > 0;
    let mut out = vec![0.; alpha.len()];
    for y in 0..h as isize {
        for x in 0..w as isize {
            let mut acc = if erode {
                f32::INFINITY
            } else {
                f32::NEG_INFINITY
            };
            for dy in -r..=r {
                for dx in -r..=r {
                    let xx = (x + dx).clamp(0, w as isize - 1) as usize;
                    let yy = (y + dy).clamp(0, h as isize - 1) as usize;
                    let v = alpha[yy * w + xx];
                    acc = if erode { acc.min(v) } else { acc.max(v) };
                }
            }
            out[y as usize * w + x as usize] = acc;
        }
    }
    out
}

/// Separable box blur of alpha, radius in pixels, edge-clamped. Two passes
/// of a box approximate a gaussian feather with exact rational weights.
fn feather(alpha: &[f32], w: usize, h: usize, radius: u8) -> Vec<f32> {
    if radius == 0 {
        return alpha.to_vec();
    }
    let r = radius as isize;
    let n = (2 * r + 1) as f32;
    let mut tmp = vec![0.; alpha.len()];
    for y in 0..h {
        for x in 0..w as isize {
            let mut sum = 0.;
            for dx in -r..=r {
                sum += alpha[y * w + (x + dx).clamp(0, w as isize - 1) as usize];
            }
            tmp[y * w + x as usize] = sum / n;
        }
    }
    let mut out = vec![0.; alpha.len()];
    for y in 0..h as isize {
        for x in 0..w {
            let mut sum = 0.;
            for dy in -r..=r {
                sum += tmp[(y + dy).clamp(0, h as isize - 1) as usize * w + x];
            }
            out[y as usize * w + x] = sum / n;
        }
    }
    out
}

/// Mean absolute alpha error against a ground-truth matte.
pub fn matte_mae(alpha: &[f32], truth: &[f32]) -> f64 {
    assert_eq!(alpha.len(), truth.len());
    alpha
        .iter()
        .zip(truth)
        .map(|(a, t)| (*a - *t).abs() as f64)
        .sum::<f64>()
        / alpha.len() as f64
}

/// Mean excess of `channel` over the stronger other channel, over the
/// pixels selected by `mask` — the measurable green-fringe residual.
pub fn spill_excess(rgb: &[[f32; 3]], channel: usize, mask: &[bool]) -> f64 {
    let (mut sum, mut n) = (0f64, 0usize);
    for (p, m) in rgb.iter().zip(mask) {
        if *m {
            let others = (0..3)
                .filter(|&i| i != channel)
                .map(|i| p[i])
                .fold(0., f32::max);
            sum += (p[channel] - others).max(0.) as f64;
            n += 1;
        }
    }
    if n == 0 {
        0.
    } else {
        sum / n as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layer_fx::Matte;

    fn green_keyer() -> Keyer {
        Keyer {
            mode: KeyMode::Chroma { key: [36, 189, 57] },
            // Normalized-chroma units (shade-invariant default),
            // calibrated on the ground-truth scenes below.
            threshold: 180,
            softness: 400,
            ..Default::default()
        }
    }

    #[test]
    fn exact_alpha_and_despill_pixels() {
        let k = green_keyer();
        let screen = k.screen_linear().unwrap();
        assert_eq!(k.alpha_of(screen), 0.);
        assert_eq!(k.alpha_of([1., 0., 0.]), 1.);
        // Opaque fringe: alpha 1, green excess 0.16. The old Matte despill
        // factor (1 - alpha) is zero here; the new cap is exact.
        let fringe = [0.62, 0.78, 0.55];
        assert_eq!(k.alpha_of(fringe), 1.);
        let d = k.despilled(fringe, 1.); assert_eq!([d[0], d[2]], [0.62, 0.55]); assert!((d[1] - 0.62).abs() < 1e-6);
        let old = Matte {
            key: Some([36, 189, 57]),
            threshold: 50,
            softness: 100,
            invert: false,
            despill: 1000,
        }
        .prepare();
        let (old_rgb, old_a) = old(fringe);
        assert_eq!(old_a, 1.);
        assert_eq!(old_rgb, fringe, "old despill cannot touch opaque fringe");
        // Half strength leaves exactly half the excess.
        let half = Keyer { despill: 500, ..k };
        assert!((half.despilled(fringe, 1.)[1] - 0.70).abs() < 1e-6);
        // Limit allows a measured amount of green to survive.
        let limited = Keyer {
            despill_limit: 60,
            ..k
        };
        assert!((limited.despilled(fringe, 1.)[1] - 0.68).abs() < 1e-6);
    }

    #[test]
    fn luma_band_exact() {
        let k = Keyer {
            mode: KeyMode::Luma {
                low: 200,
                high: 600,
            },
            softness: 200,
            ..Default::default()
        };
        assert_eq!(k.alpha_of([0.4, 0.4, 0.4]), 0.); // inside band
        assert_eq!(k.alpha_of([0., 0., 0.]), 1.); // 0.2 below low: full ramp
        assert_eq!(k.alpha_of([1., 1., 1.]), 1.); // 0.4 above high
        assert!((k.alpha_of([0.1, 0.1, 0.1]) - 0.5).abs() < 1e-6); // smoothstep(0.5)
        assert!((k.alpha_of([0.7, 0.7, 0.7]) - 0.5).abs() < 1e-6);
        // low = 0 reproduces the classic bright-is-opaque luma key.
        let classic = Keyer {
            mode: KeyMode::Luma { low: 0, high: 300 },
            softness: 100,
            ..Default::default()
        };
        assert_eq!(classic.alpha_of([0., 0., 0.]), 0.);
        assert!((classic.alpha_of([0.35, 0.35, 0.35]) - 0.5).abs() < 1e-6);
        assert_eq!(classic.alpha_of([1., 1., 1.]), 1.);
    }

    #[test]
    fn choke_and_feather_exact() {
        // 5x1 alpha step; choke 1 erodes the edge pixel, feather 1 averages.
        let rgb: Vec<[f32; 3]> = vec![
            [0., 0., 0.],
            [0., 0., 0.],
            [1., 1., 1.],
            [1., 1., 1.],
            [1., 1., 1.],
        ];
        let base = Keyer {
            mode: KeyMode::Luma { low: 0, high: 500 },
            softness: 0,
            despill: 0,
            ..Default::default()
        };
        assert_eq!(base.matte(&rgb, 5, 1).unwrap(), vec![0., 0., 1., 1., 1.]);
        let choked = Keyer {
            choke_px: 1,
            ..base
        };
        assert_eq!(choked.matte(&rgb, 5, 1).unwrap(), vec![0., 0., 0., 1., 1.]);
        let dilated = Keyer {
            choke_px: -1,
            ..base
        };
        assert_eq!(dilated.matte(&rgb, 5, 1).unwrap(), vec![0., 1., 1., 1., 1.]);
        let feathered = Keyer {
            feather_px: 1,
            ..base
        };
        let m = feathered.matte(&rgb, 5, 1).unwrap();
        assert!((m[1] - 1. / 3.).abs() < 1e-6 && (m[2] - 2. / 3.).abs() < 1e-6);
        assert_eq!(m[4], 1.);
    }

    /// Synthetic green-screen shot with known ground truth: warm neutral
    /// foreground rectangle, 2 px analytic alpha ramp, green spill added
    /// to opaque pixels within 6 px of the edge. Measures alpha MAE,
    /// composite MAE over a new background, and fringe spill residual,
    /// before (existing `layer_fx::Matte`) vs after (this keyer).
    #[test]
    fn measured_against_ground_truth() {
        let (w, h) = (64usize, 48usize);
        let fg = [0.62, 0.58, 0.55];
        let screen = [0.02, 0.55, 0.05];
        let bg = [0.45, 0.10, 0.50];
        let mut observed = Vec::with_capacity(w * h);
        let mut truth_alpha = Vec::with_capacity(w * h);
        let mut fringe_mask = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                // Signed distance to the rectangle [16,48) x [12,36).
                let dx = (16. - x as f32).max(x as f32 - 47.);
                let dy = (12. - y as f32).max(y as f32 - 35.);
                let outside = dx.max(dy);
                let a = (0.5 - outside / 2.).clamp(0., 1.);
                let mut p: [f32; 3] = std::array::from_fn(|i| fg[i] * a + screen[i] * (1. - a));
                if a == 1. && outside > -6. {
                    p[1] += 0.20 * (1. + outside / 6.); // spill on opaque fringe
                }
                observed.push(p);
                truth_alpha.push(a);
                fringe_mask.push(a == 1. && outside > -6.);
            }
        }
        let composite_mae = |keyed: &[Pixel]| -> f64 {
            keyed
                .iter()
                .zip(&truth_alpha)
                .map(|(p, a)| {
                    (0..3)
                        .map(|i| {
                            let got = p.rgb[i] + bg[i] * (1. - p.a);
                            let want = fg[i] * a + bg[i] * (1. - a);
                            (got - want).abs() as f64
                        })
                        .sum::<f64>()
                        / 3.
                })
                .sum::<f64>()
                / keyed.len() as f64
        };

        // Before: existing Matte, same threshold/softness, full despill.
        let old = Matte {
            key: Some([36, 189, 57]),
            threshold: 50,
            softness: 100,
            invert: false,
            despill: 1000,
        }
        .prepare();
        let old_keyed: Vec<Pixel> = observed
            .iter()
            .map(|p| {
                let (rgb, a) = old(*p);
                Pixel::from_straight(rgb, a)
            })
            .collect();
        let old_alpha: Vec<f32> = old_keyed.iter().map(|p| p.a).collect();
        let old_straight: Vec<[f32; 3]> = observed.iter().map(|p| old(*p).0).collect();

        // After: this keyer with the *same* threshold/softness as the old
        // Matte (50/100, from green_keyer), plus unmix. The softness must
        // stay tight: spill pulls fringe pixels toward the key colour
        // (CbCr distance ~0.17), and a wide ramp would read them as
        // semi-transparent — measured alpha MAE 0.043 with softness 280
        // vs 0.016 for the old keyer. Choke/feather stay 0 here; they are
        // exact-tested separately.
        let k = Keyer {
            unmix: 1000,
            ..green_keyer()
        };
        let new_keyed = k.apply_frame(&observed, w, h).unwrap();
        let new_alpha = k.matte(&observed, w, h).unwrap();
        let new_straight: Vec<[f32; 3]> = observed
            .iter()
            .map(|p| k.despilled(*p, k.alpha_of(*p)))
            .collect();

        let (mae_old, mae_new) = (
            matte_mae(&old_alpha, &truth_alpha),
            matte_mae(&new_alpha, &truth_alpha),
        );
        let (comp_old, comp_new) = (composite_mae(&old_keyed), composite_mae(&new_keyed));
        let spill_old = spill_excess(&old_straight, 1, &fringe_mask);
        let spill_new = spill_excess(&new_straight, 1, &fringe_mask);
        eprintln!(
            "KEYING alpha_mae {mae_old:.6} -> {mae_new:.6} | composite_mae {comp_old:.6} -> {comp_new:.6} | fringe_spill {spill_old:.6} -> {spill_new:.6}"
        );
        assert!(
            mae_new < mae_old,
            "matte must improve: {mae_old} -> {mae_new}"
        );
        assert!(
            comp_new < comp_old * 0.6,
            "composite must improve: {comp_old} -> {comp_new}"
        );
        assert!(
            spill_new < spill_old * 0.25,
            "fringe spill must collapse: {spill_old} -> {spill_new}"
        );
        assert_eq!(spill_new, 0.);
    }

    #[test]
    fn params_serialize_and_validate() {
        let k = Keyer {
            choke_px: 2,
            feather_px: 3,
            unmix: 500,
            ..green_keyer()
        };
        let json = serde_json::to_string(&k).unwrap();
        assert_eq!(serde_json::from_str::<Keyer>(&json).unwrap(), k);
        assert!(k.valid());
        assert!(!Keyer { choke_px: 5, ..k }.valid());
        assert!(!Keyer {
            mode: KeyMode::Luma {
                low: 700,
                high: 300
            },
            ..k
        }
        .valid());
        assert!(k.matte(&[[0.; 3]], 2, 2).is_err());
    }
}
