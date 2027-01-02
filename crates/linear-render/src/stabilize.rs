//! Classical camera stabilization: global-motion estimation by grid NCC
//! with robust outlier rejection, gaussian trajectory smoothing, and
//! measurable jitter before/after. No model, deterministic, reversible
//! (corrections are data; the source frames are never modified).
//!
//! Audit note (2026-12-28): stabilization existed in pieces —
//! `tracking::camera_path` (integer-pixel grid votes, search radius 6),
//! a box-filter smoothing inline in studio-runtime's stabilizer command,
//! and `layer_fx::Stabilizer` as the offsets container the renderer
//! consumes. The gaps were: integer-only motion (visible 1 px steps in
//! the correction), no reusable/testable smoothing or jitter metric in
//! the render crate, and no confidence reporting. This module fills those
//! using sub-pixel NCC (`tracking::locate_subpixel`) and produces the
//! existing `layer_fx::Stabilizer` so the renderer path is unchanged.

use crate::compositor::Pixel;
use crate::layer_fx::Stabilizer;
use crate::tracking::locate_subpixel;
use douno_core::Result;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StabilizeParams {
    /// NCC patch radius in pixels (2..=24, as in `tracking::locate`).
    pub patch_radius: u8,
    /// Search radius in pixels per frame step (1..=32).
    pub search: u8,
    /// Grid of probe points [columns, rows].
    pub grid: [u8; 2],
    /// Gaussian smoothing sigma in frames, milli-frames (3000 = 3 frames).
    pub sigma_milli_frames: u32,
    /// Smoothing strength 0..=1000: 1000 = follow the smoothed path fully,
    /// 0 = keep the original camera path (identity, reversible).
    pub strength: u16,
}

impl Default for StabilizeParams {
    fn default() -> Self {
        Self {
            patch_radius: 6,
            search: 12,
            grid: [6, 4],
            sigma_milli_frames: 3000,
            strength: 1000,
        }
    }
}

impl StabilizeParams {
    pub fn valid(&self) -> bool {
        (2..=24).contains(&self.patch_radius)
            && (1..=32).contains(&self.search)
            && self.grid.iter().all(|v| (1..=16).contains(v))
            && self.sigma_milli_frames <= 60_000
            && self.strength <= 1000
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ShiftEstimate {
    /// Content displacement from frame A to frame B, in pixels (sub-pixel).
    pub dx: f64,
    pub dy: f64,
    pub inliers: usize,
    pub votes: usize,
    /// inliers / votes, 0..=1.
    pub confidence: f64,
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    if n % 2 == 1 {
        values[n / 2]
    } else {
        0.5 * (values[n / 2 - 1] + values[n / 2])
    }
}

/// Estimate the global translational shift between two grayscale frames.
/// Probe patches on a grid are matched by sub-pixel NCC; the median
/// displacement seeds a MAD-based inlier set so independently moving
/// foreground patches cannot drag the camera estimate.
pub fn estimate_global_shift(
    a: &[u8],
    b: &[u8],
    w: usize,
    h: usize,
    params: &StabilizeParams,
) -> Result<ShiftEstimate> {
    if !params.valid() || w.checked_mul(h) != Some(a.len()) || a.len() != b.len() {
        return Err("invalid stabilization parameters or geometry".into());
    }
    let r = params.patch_radius as usize;
    let margin = r + params.search as usize + 1;
    if w <= 2 * margin || h <= 2 * margin {
        return Err("frame too small for patch + search margin".into());
    }
    let mut votes: Vec<[f64; 2]> = Vec::new();
    for gy in 0..params.grid[1] as usize {
        for gx in 0..params.grid[0] as usize {
            let x = margin + (w - 2 * margin) * (2 * gx + 1) / (2 * params.grid[0] as usize);
            let y = margin + (h - 2 * margin) * (2 * gy + 1) / (2 * params.grid[1] as usize);
            if let Ok(hit) = locate_subpixel(a, b, w, h, x, y, r, params.search as usize) {
                if hit.accepted {
                    votes.push([hit.x - x as f64, hit.y - y as f64]);
                }
            }
        }
    }
    if votes.len() < 4 {
        return Err("not enough reliable patches for global motion".into());
    }
    let center = [
        median(&mut votes.iter().map(|v| v[0]).collect::<Vec<_>>()),
        median(&mut votes.iter().map(|v| v[1]).collect::<Vec<_>>()),
    ];
    let mut deviations: Vec<f64> = votes
        .iter()
        .map(|v| (v[0] - center[0]).hypot(v[1] - center[1]))
        .collect();
    let mad = median(&mut deviations);
    let threshold = (3. * 1.4826 * mad).max(1.0);
    let inliers: Vec<[f64; 2]> = votes
        .iter()
        .copied()
        .filter(|v| (v[0] - center[0]).hypot(v[1] - center[1]) <= threshold)
        .collect();
    if inliers.len() * 2 <= votes.len() {
        return Err("ambiguous global motion: inliers are not a majority".into());
    }
    let n = inliers.len() as f64;
    Ok(ShiftEstimate {
        dx: inliers.iter().map(|v| v[0]).sum::<f64>() / n,
        dy: inliers.iter().map(|v| v[1]).sum::<f64>() / n,
        inliers: inliers.len(),
        votes: votes.len(),
        confidence: inliers.len() as f64 / votes.len() as f64,
    })
}

/// Cumulative camera path (pixels, first frame at origin) from consecutive
/// global-shift estimates.
pub fn estimate_path(
    frames: &[Vec<u8>],
    w: usize,
    h: usize,
    params: &StabilizeParams,
) -> Result<Vec<[f64; 2]>> {
    if frames.len() < 2 {
        return Err("stabilization needs at least two frames".into());
    }
    let mut path = vec![[0., 0.]];
    for pair in frames.windows(2) {
        let s = estimate_global_shift(&pair[0], &pair[1], w, h, params)?;
        let last = *path.last().unwrap();
        path.push([last[0] + s.dx, last[1] + s.dy]);
    }
    Ok(path)
}

/// Gaussian-smoothed target trajectory. `strength` blends between the
/// original path (0) and the fully smoothed path (1); intentional pans
/// survive because a linear ramp is a fixed point of symmetric smoothing
/// (away from the edges, where the kernel renormalizes).
pub fn smooth_path(path: &[[f64; 2]], params: &StabilizeParams) -> Vec<[f64; 2]> {
    let sigma = params.sigma_milli_frames as f64 / 1000.;
    let strength = params.strength as f64 / 1000.;
    if sigma <= 0. || strength == 0. || path.len() < 3 {
        return path.to_vec();
    }
    let radius = (3. * sigma).ceil() as isize;
    let kernel: Vec<f64> = (-radius..=radius)
        .map(|i| (-(i as f64).powi(2) / (2. * sigma * sigma)).exp())
        .collect();
    path.iter()
        .enumerate()
        .map(|(i, p)| {
            let (mut sum, mut wsum) = ([0., 0.], 0.);
            for (k, weight) in kernel.iter().enumerate() {
                let j = i as isize + k as isize - radius;
                if j >= 0 && (j as usize) < path.len() {
                    sum[0] += weight * path[j as usize][0];
                    sum[1] += weight * path[j as usize][1];
                    wsum += weight;
                }
            }
            [
                p[0] + strength * (sum[0] / wsum - p[0]),
                p[1] + strength * (sum[1] / wsum - p[1]),
            ]
        })
        .collect()
}

/// Per-frame correction to apply to the frame content, in pixels:
/// `smoothed - original`.
pub fn corrections(path: &[[f64; 2]], smoothed: &[[f64; 2]]) -> Vec<[f64; 2]> {
    path.iter()
        .zip(smoothed)
        .map(|(p, s)| [s[0] - p[0], s[1] - p[1]])
        .collect()
}

/// Jitter: RMS magnitude of the path's second difference (acceleration),
/// in pixels/frame². Zero for a perfect constant-velocity pan; this is
/// the before/after number stabilization must reduce.
pub fn jitter_rms(path: &[[f64; 2]]) -> f64 {
    if path.len() < 3 {
        return 0.;
    }
    let sum: f64 = path
        .windows(3)
        .map(|t| {
            let ax = t[2][0] - 2. * t[1][0] + t[0][0];
            let ay = t[2][1] - 2. * t[1][1] + t[0][1];
            ax * ax + ay * ay
        })
        .sum();
    (sum / (path.len() - 2) as f64).sqrt()
}

/// Zoom factor needed so corrected frames never show empty borders:
/// `1 / (1 - 2 * max_margin_fraction)`.
pub fn required_zoom(corrections: &[[f64; 2]], w: usize, h: usize) -> f64 {
    let margin = corrections
        .iter()
        .map(|c| (c[0].abs() / w as f64).max(c[1].abs() / h as f64))
        .fold(0., f64::max);
    if margin >= 0.5 {
        f64::INFINITY
    } else {
        1. / (1. - 2. * margin)
    }
}

/// Convert a path + smoothed target into the renderer's existing
/// `layer_fx::Stabilizer` (inverse source UV offsets in millionths).
/// Bounded by that type's contract (<=120 frames, zoom <= 2x).
pub fn to_stabilizer(
    path: &[[f64; 2]],
    smoothed: &[[f64; 2]],
    w: usize,
    h: usize,
    start_sample: u64,
) -> Result<Stabilizer> {
    if path.len() != smoothed.len() || path.is_empty() || w == 0 || h == 0 {
        return Err("invalid stabilization path".into());
    }
    let corr = corrections(path, smoothed);
    let zoom = required_zoom(&corr, w, h);
    if !zoom.is_finite() || zoom > 2. {
        return Err("stabilization crop requires >2x zoom".into());
    }
    let offsets: Vec<[i32; 2]> = path
        .iter()
        .zip(smoothed)
        .map(|(p, s)| {
            [
                ((p[0] - s[0]) / w as f64 * 1e6).round() as i32,
                ((p[1] - s[1]) / h as f64 * 1e6).round() as i32,
            ]
        })
        .collect();
    let stabilizer = Stabilizer {
        start_sample,
        offsets,
        zoom_ppm: (zoom * 1e6).ceil() as u32,
    };
    if stabilizer.valid() {
        Ok(stabilizer)
    } else {
        Err("stabilization exceeds renderer bounds".into())
    }
}

/// Shift frame content by `(dx, dy)` pixels with bilinear sampling and
/// edge clamping — the pixel primitive behind a correction.
pub fn apply_shift(frame: &[Pixel], w: usize, h: usize, dx: f64, dy: f64) -> Result<Vec<Pixel>> {
    if w == 0 || h == 0 || w.checked_mul(h) != Some(frame.len()) {
        return Err("invalid frame geometry".into());
    }
    let sample = |x: f64, y: f64| -> Pixel {
        let x = x.clamp(0., (w - 1) as f64);
        let y = y.clamp(0., (h - 1) as f64);
        let (i, j) = (x.floor() as usize, y.floor() as usize);
        let (fx, fy) = ((x - i as f64) as f32, (y - j as f64) as f32);
        let row = |yy: usize| frame[yy * w + i].mix(frame[yy * w + (i + 1).min(w - 1)], fx);
        row(j).mix(row((j + 1).min(h - 1)), fy)
    };
    let mut out = Vec::with_capacity(frame.len());
    for y in 0..h {
        for x in 0..w {
            out.push(sample(x as f64 - dx, y as f64 - dy));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic smooth texture: value noise on a 4 px grid, sampled
    /// bilinearly, so sub-pixel shifts have a well-defined ground truth.
    fn texture(x: f64, y: f64) -> u8 {
        let hash = |i: i64, j: i64| -> f64 {
            let mut n = (i as u32).wrapping_mul(0x9e3779b9) ^ (j as u32).wrapping_mul(0x85ebca6b);
            n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
            n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
            ((n ^ (n >> 16)) % 251) as f64
        };
        let (gx, gy) = (x / 4., y / 4.);
        let (i, j) = (gx.floor() as i64, gy.floor() as i64);
        let (fx, fy) = (gx - i as f64, gy - j as f64);
        let top = hash(i, j) * (1. - fx) + hash(i + 1, j) * fx;
        let bottom = hash(i, j + 1) * (1. - fx) + hash(i + 1, j + 1) * fx;
        (top * (1. - fy) + bottom * fy).round() as u8
    }

    fn frame_at(w: usize, h: usize, ox: f64, oy: f64) -> Vec<u8> {
        (0..w * h)
            .map(|i| texture((i % w) as f64 + ox, (i / w) as f64 + oy))
            .collect()
    }

    #[test]
    fn global_shift_subpixel_exactness() {
        let (w, h) = (128, 96);
        let a = frame_at(w, h, 40., 40.);
        // Content moves by (+3.4, -2.3): frame B samples the world offset
        // by (-3.4, +2.3) relative to A.
        let b = frame_at(w, h, 40. - 3.4, 40. + 2.3);
        let est = estimate_global_shift(&a, &b, w, h, &StabilizeParams::default()).unwrap();
        eprintln!(
            "STABILIZE shift truth=(3.4,-2.3) est=({:.3},{:.3}) inliers={}/{} conf={:.2}",
            est.dx, est.dy, est.inliers, est.votes, est.confidence
        );
        assert!((est.dx - 3.4).abs() < 0.35, "dx {}", est.dx);
        assert!((est.dy + 2.3).abs() < 0.35, "dy {}", est.dy);
        assert!(est.confidence > 0.8);
        // Flat frames are rejected, not hallucinated.
        assert!(estimate_global_shift(
            &vec![0; w * h],
            &vec![0; w * h],
            w,
            h,
            &StabilizeParams::default()
        )
        .is_err());
    }

    #[test]
    fn moving_foreground_is_rejected_as_outlier() {
        let (w, h) = (128, 96);
        let a = frame_at(w, h, 40., 40.);
        let mut b = frame_at(w, h, 40. - 2., 40.); // camera: content +2 x
                                                   // A foreground block moves the other way in B.
        for y in 30..60 {
            for x in 50..85 {
                b[y * w + x] = texture(x as f64 + 40. + 6., y as f64 + 40.);
            }
        }
        let est = estimate_global_shift(&a, &b, w, h, &StabilizeParams::default()).unwrap();
        eprintln!(
            "STABILIZE outlier scene est=({:.3},{:.3}) inliers={}/{}",
            est.dx, est.dy, est.inliers, est.votes
        );
        assert!(
            (est.dx - 2.).abs() < 0.4,
            "camera shift must win: {}",
            est.dx
        );
    }

    /// Synthetic handheld shot: constant pan + alternating jitter, known
    /// ground truth. Measures shift-estimation error and jitter RMS
    /// before/after smoothing.
    #[test]
    fn jitter_reduction_measured() {
        let (w, h) = (128, 96);
        let n = 24;
        // True content path: pan 0.8 px/frame + jitter +-1.6 px alternating
        // (plus a smaller vertical component).
        let truth: Vec<[f64; 2]> = (0..n)
            .map(|i| {
                let j = if i % 2 == 0 { 1.6 } else { -1.6 };
                [0.8 * i as f64 + j, 0.3 * i as f64 - j * 0.5]
            })
            .collect();
        let frames: Vec<Vec<u8>> = truth
            .iter()
            .map(|p| frame_at(w, h, 60. - p[0], 60. - p[1]))
            .collect();
        let params = StabilizeParams::default();
        let path = estimate_path(&frames, w, h, &params).unwrap();
        // Align estimated path to truth at frame 0 for error measurement.
        let offset = [truth[0][0] - path[0][0], truth[0][1] - path[0][1]];
        let err_rms = (path
            .iter()
            .zip(&truth)
            .map(|(p, t)| (p[0] + offset[0] - t[0]).powi(2) + (p[1] + offset[1] - t[1]).powi(2))
            .sum::<f64>()
            / n as f64)
            .sqrt();
        let smoothed = smooth_path(&path, &params);
        let (j_before, j_after) = (jitter_rms(&path), jitter_rms(&smoothed));
        let corr = corrections(&path, &smoothed);
        let zoom = required_zoom(&corr, w, h);
        eprintln!(
            "STABILIZE path_err_rms={err_rms:.3}px jitter_rms {j_before:.3} -> {j_after:.3} px/f^2 zoom={zoom:.3}"
        );
        assert!(err_rms < 0.6, "path error {err_rms}");
        assert!(j_after < j_before * 0.35, "jitter {j_before} -> {j_after}");
        assert!(zoom > 1. && zoom < 1.2);
        // Conversion to the renderer's Stabilizer contract.
        let stab = to_stabilizer(&path, &smoothed, w, h, 0).unwrap();
        assert_eq!(stab.offsets.len(), n);
        assert!(stab.valid());
        // Strength 0 is the identity (reversible off switch).
        let off = StabilizeParams {
            strength: 0,
            ..params
        };
        assert_eq!(smooth_path(&path, &off), path);
        assert_eq!(jitter_rms(&[[0., 0.], [1., 0.], [2., 0.], [3., 0.]]), 0.);
    }

    #[test]
    fn apply_shift_exact() {
        let frame: Vec<Pixel> = (0..4)
            .map(|i| Pixel::from_straight([i as f32 / 3., 0., 0.], 1.))
            .collect();
        // Integer shift right by 1: content moves, left edge clamps.
        let moved = apply_shift(&frame, 4, 1, 1., 0.).unwrap();
        assert_eq!(moved[0], frame[0]);
        assert_eq!(moved[1], frame[0]);
        assert_eq!(moved[2], frame[1]);
        assert_eq!(moved[3], frame[2]);
        // Half-pixel shift is the exact midpoint blend.
        let half = apply_shift(&frame, 4, 1, 0.5, 0.).unwrap();
        assert!((half[2].rgb[0] - 0.5).abs() < 1e-6);
        assert_eq!(apply_shift(&frame, 4, 1, 0., 0.).unwrap(), frame);
    }

    #[test]
    fn params_serialize() {
        let p = StabilizeParams::default();
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<StabilizeParams>(&json).unwrap(), p);
        assert!(p.valid());
    }
}
