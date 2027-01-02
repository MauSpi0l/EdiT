//! Polygon masks with feather measured in *output pixels*.
//!
//! Audit note (2026-12-28): masks already existed — `compositor::Mask`,
//! `vfx::Roto`/`BezierMask`, `layer_fx::PathMask` with Add/Subtract/Intersect
//! — but their feather is in normalized frame units. On a 16:9 frame a
//! normalized feather of 0.04 is 76.8 px horizontally and 43.2 px vertically
//! at 1920x1080: the same mask edge is softer on the sides than on the top,
//! and the softness changes with resolution. `Roto::hard_coverage_pixels`
//! fixed the units but only for a fixed 1 px anti-aliased edge.
//!
//! This module keeps the existing animated `Roto` keyframes as the shape
//! source and evaluates coverage from the signed distance to the polygon in
//! raster pixels, so feather/expand mean the same physical distance on
//! every side, at every aspect and resolution. Parameters are serializable
//! integers (milli-pixels); removing the mask restores the unmasked frame.

use crate::vfx::Roto;
use douno_core::Result;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatherMask {
    /// Animated polygon (existing roto keyframes). Its normalized
    /// `feather` field is superseded by `feather_milli_px` here.
    pub shape: Roto,
    /// Total alpha transition width across the edge, in milli-pixels.
    /// 0 = 1 px anti-aliased hard edge (same convention as
    /// `Roto::hard_coverage_pixels`).
    pub feather_milli_px: u32,
    /// Edge expansion in milli-pixels: positive grows the mask.
    pub expand_milli_px: i32,
    pub opacity: u16,
}

impl FeatherMask {
    pub fn valid(&self) -> bool {
        self.shape.valid()
            && self.feather_milli_px <= 256_000
            && self.expand_milli_px.unsigned_abs() <= 256_000
            && self.opacity <= 1000
    }

    /// Signed distance in pixels from raster point `p` (pixel coordinates,
    /// centres at integer + 0.5 by caller convention) to the polygon at
    /// `frame`. Positive inside.
    pub fn signed_distance_px(&self, frame: u64, p: [f32; 2], size: [usize; 2]) -> f32 {
        let pts = self.shape.at(frame);
        signed_distance(&pts, p, size)
    }

    /// Coverage 0..=1 (before opacity) at a normalized point.
    pub fn coverage(&self, frame: u64, uv: [f32; 2], size: [usize; 2]) -> f32 {
        let p = [uv[0] * size[0] as f32, uv[1] * size[1] as f32];
        self.coverage_px(frame, p, size)
    }

    /// Coverage 0..=1 (before opacity) at a raster point.
    pub fn coverage_px(&self, frame: u64, p: [f32; 2], size: [usize; 2]) -> f32 {
        let d = self.signed_distance_px(frame, p, size) + self.expand_milli_px as f32 / 1000.;
        let width = (self.feather_milli_px as f32 / 1000.).max(1.);
        let t = (0.5 + d / width).clamp(0., 1.);
        let a = t * t * (3. - 2. * t);
        if self.shape.invert {
            1. - a
        } else {
            a
        }
    }

    /// Rasterize the mask alpha (opacity applied) for one frame.
    pub fn rasterize(&self, frame: u64, w: usize, h: usize) -> Result<Vec<f32>> {
        if !self.valid() || w == 0 || h == 0 || w.checked_mul(h).is_none() {
            return Err("invalid feather mask or geometry".into());
        }
        let pts = self.shape.at(frame);
        let width = (self.feather_milli_px as f32 / 1000.).max(1.);
        let expand = self.expand_milli_px as f32 / 1000.;
        let opacity = self.opacity as f32 / 1000.;
        let mut out = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let d = signed_distance(&pts, [x as f32 + 0.5, y as f32 + 0.5], [w, h]) + expand;
                let t = (0.5 + d / width).clamp(0., 1.);
                let mut a = t * t * (3. - 2. * t);
                if self.shape.invert {
                    a = 1. - a;
                }
                out.push(a * opacity);
            }
        }
        Ok(out)
    }
}

fn signed_distance(points: &[[f32; 2]], p: [f32; 2], size: [usize; 2]) -> f32 {
    let [w, h] = [size[0] as f32, size[1] as f32];
    let mut inside = false;
    let mut d2 = f32::INFINITY;
    for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
        let a = [a[0] * w, a[1] * h];
        let b = [b[0] * w, b[1] * h];
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
        let d = [b[0] - a[0], b[1] - a[1]];
        let q = [p[0] - a[0], p[1] - a[1]];
        let t =
            ((q[0] * d[0] + q[1] * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-12)).clamp(0., 1.);
        d2 = d2.min((q[0] - t * d[0]).powi(2) + (q[1] - t * d[1]).powi(2));
    }
    if inside {
        d2.sqrt()
    } else {
        -d2.sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfx::RotoKey;

    fn rect_mask(feather_milli_px: u32) -> FeatherMask {
        FeatherMask {
            shape: Roto {
                keys: vec![RotoKey {
                    frame: 0,
                    points: vec![[0.25, 0.25], [0.75, 0.25], [0.75, 0.75], [0.25, 0.75]],
                }],
                feather: 0.04,
                invert: false,
            },
            feather_milli_px,
            expand_milli_px: 0,
            opacity: 1000,
        }
    }

    #[test]
    fn exact_feather_ramp_in_pixels() {
        // 200x100 raster: rect edges at x=50..150, y=25..75 px.
        let m = rect_mask(4000);
        let size = [200, 100];
        assert_eq!(m.coverage_px(0, [50., 50.], size), 0.5); // on the edge
        assert!((m.coverage_px(0, [49., 50.], size) - 0.15625).abs() < 1e-6); // smoothstep(0.25)
        assert_eq!(m.coverage_px(0, [48., 50.], size), 0.); // 2 px out, width 4
        assert_eq!(m.coverage_px(0, [52., 50.], size), 1.); // 2 px in
        assert_eq!(m.coverage_px(0, [100., 50.], size), 1.);
        // Expand shifts the whole ramp by exactly its pixel amount.
        let grown = FeatherMask {
            expand_milli_px: 2000,
            ..rect_mask(4000)
        };
        assert_eq!(grown.coverage_px(0, [48., 50.], size), 0.5);
        // Zero feather = 1 px anti-aliased edge, matching hard_coverage_pixels.
        let hard = rect_mask(0);
        assert_eq!(hard.coverage_px(0, [50., 50.], size), 0.5);
        assert_eq!(hard.coverage_px(0, [50.5, 50.], size), 1.);
        assert_eq!(hard.coverage_px(0, [49.5, 50.], size), 0.);
    }

    /// The measured defect this fixes: with normalized feather, the same
    /// physical distance from a vertical vs horizontal edge gives different
    /// alpha on a 16:9 frame; with pixel feather it is identical.
    #[test]
    fn aspect_invariance_measured() {
        let size = [1920, 1080];
        let m = rect_mask(32000); // 32 px feather
                                  // Rect edges: x=480, y=270. Points 10 px outside each edge.
        let left = m.coverage_px(0, [470., 540.], size);
        let top = m.coverage_px(0, [960., 260.], size);
        assert_eq!(left, top);
        // smoothstep(0.5 - 10/32) = smoothstep(0.1875)
        assert!((left - 0.09228516).abs() < 1e-6);
        // Existing normalized feather (0.04) at the same physical points:
        // its transition reaches 38.4 px horizontally but only 21.6 px
        // vertically, so alpha differs by side.
        let pts = m.shape.at(0);
        let old_left = m.shape.coverage(&pts, [470. / 1920., 0.5]);
        let old_top = m.shape.coverage(&pts, [0.5, 260. / 1080.]);
        eprintln!(
            "MASK feather alpha 10px outside edge: pixel-feather left={left:.6} top={top:.6} | normalized-feather left={old_left:.6} top={old_top:.6}"
        );
        assert!(
            (old_left - old_top).abs() > 0.1,
            "normalized feather is anisotropic: {old_left} vs {old_top}"
        );
    }

    /// Area conservation: a symmetric feather ramp around a fractional edge
    /// preserves the analytic mask area far better than a hard threshold.
    #[test]
    fn area_error_measured() {
        // Rect with left edge at x=50.3 px in a 200x100 raster, feather 6 px.
        let mut m = rect_mask(6000);
        m.shape.keys[0].points = vec![
            [50.3 / 200., 0.25],
            [0.75, 0.25],
            [0.75, 0.75],
            [50.3 / 200., 0.75],
        ];
        let alpha = m.rasterize(0, 200, 100).unwrap();
        let area: f64 = alpha.iter().map(|a| *a as f64).sum();
        let truth = (150. - 50.3) * 50.;
        // Hard threshold at pixel centres, for comparison.
        let hard_area = (0..200 * 100)
            .filter(|i| {
                let (x, y) = ((i % 200) as f32 + 0.5, (i / 200) as f32 + 0.5);
                x > 50.3 && x < 150. && y > 25. && y < 75.
            })
            .count() as f64;
        eprintln!(
            "MASK area truth={truth:.2} feathered={area:.2} (err {:.2}) hard={hard_area:.2} (err {:.2})",
            (area - truth).abs(),
            (hard_area - truth).abs()
        );
        // Corner rounding costs a few px²; still under half the hard error.
        assert!(
            (area - truth).abs() < (hard_area - truth).abs() * 0.5,
            "feathered area err {} vs hard {}",
            (area - truth).abs(),
            (hard_area - truth).abs()
        );
    }

    #[test]
    fn animated_and_serializable() {
        let mut m = rect_mask(4000);
        m.shape.keys.push(RotoKey {
            frame: 10,
            points: vec![[0.35, 0.25], [0.85, 0.25], [0.85, 0.75], [0.35, 0.75]],
        });
        // Halfway, the left edge is at x=0.30*200=60 px.
        assert!((m.coverage_px(5, [60., 50.], [200, 100]) - 0.5).abs() < 1e-5);
        let json = serde_json::to_string(&m).unwrap();
        let back: FeatherMask = serde_json::from_str(&json).unwrap();
        assert_eq!(serde_json::to_string(&back).unwrap(), json);
        assert!(m.valid());
        assert!(!FeatherMask {
            opacity: 1001,
            ..m.clone()
        }
        .valid());
    }
}
