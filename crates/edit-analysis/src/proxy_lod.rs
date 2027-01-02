//! Deterministic proxy/LOD policy: which proxy resolution to build for a
//! source, given a disk budget and a measured decode cost.
//!
//! Audit note (2026-12-28, base 4158b77): proxy *storage* exists
//! (`douno-linear-render::proxy`, side 32..=1280, disk budget enforced
//! while building) and a machine policy exists (`douno-performance`:
//! preview side, cache/proxy MiB, hysteresis governor). What was missing
//! is the per-source decision between them: given this source, this
//! budget and this measured decode speed, which side do we build —
//! decided *before* spending the build, with reasons, and never silently
//! over budget. Callers pass `preview_max_side`/`proxy_mib` from the
//! performance policy; this module turns them into a concrete plan.
//!
//! Rules, in order:
//! 1. Never upscale: candidate sides are the ladder capped at the
//!    source's long side and at `preview_max_side`.
//! 2. Estimated disk = frames × proxy pixels × `bytes_per_pixel`
//!    (measured compressed cost; caller supplies it, e.g. from a prior
//!    build receipt — raw RGBA64 would be 8.0, the in-repo proxy codec
//!    typically far less). Estimated decode = proxy megapixels ×
//!    `decode_ms_per_megapixel` (measured on the machine).
//! 3. Choose the largest side fitting both the disk budget and the
//!    per-frame decode target. If none fits, abstain with the smallest
//!    side's estimates in the reasons — the caller may raise the budget
//!    or accept a smaller ladder, but EdiT does not quietly exceed it.
//! 4. Dimensions preserve aspect, rounded to even (codec-friendly),
//!    minimum 2. The plan is a pure function of its inputs.

use crate::proposal::{Proposal, Reason};
use serde::{Deserialize, Serialize};

/// Candidate long sides, largest first. Matches the side range the
/// existing proxy builder accepts (32..=1280).
pub const SIDE_LADDER: [u32; 8] = [1280, 960, 640, 480, 320, 240, 160, 96];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProxyRequest {
    pub source_width: u32,
    pub source_height: u32,
    pub frames: u64,
    /// Disk budget for this source's proxy, bytes.
    pub disk_budget_bytes: u64,
    /// Preview side cap from the machine policy.
    pub preview_max_side: u32,
    /// Measured compressed bytes per proxy pixel per frame.
    pub bytes_per_pixel: f64,
    /// Measured decode cost, milliseconds per megapixel.
    pub decode_ms_per_megapixel: f64,
    /// Per-frame decode target, milliseconds (e.g. 33.3 for 30 fps).
    pub target_frame_ms: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProxyPlan {
    pub side: u32,
    pub width: u32,
    pub height: u32,
    pub estimated_disk_bytes: u64,
    pub estimated_decode_ms: f64,
    /// True when the source already fits the preview cap: no proxy
    /// downscale needed, plan dimensions equal the source.
    pub native: bool,
}

fn even_at_least_2(v: f64) -> u32 {
    let rounded = (v / 2.0).round() as u32 * 2;
    rounded.max(2)
}

fn dimensions(source_w: u32, source_h: u32, side: u32) -> (u32, u32) {
    let long = source_w.max(source_h) as f64;
    let scale = (side as f64 / long).min(1.0);
    (
        even_at_least_2(source_w as f64 * scale).min(source_w.max(2)),
        even_at_least_2(source_h as f64 * scale).min(source_h.max(2)),
    )
}

fn estimate(request: &ProxyRequest, side: u32) -> ProxyPlan {
    let (width, height) = dimensions(request.source_width, request.source_height, side);
    let pixels = width as f64 * height as f64;
    ProxyPlan {
        side,
        width,
        height,
        estimated_disk_bytes: (pixels * request.frames as f64 * request.bytes_per_pixel) as u64,
        estimated_decode_ms: pixels / 1_000_000.0 * request.decode_ms_per_megapixel,
        native: width >= request.source_width && height >= request.source_height,
    }
}

/// Decide the proxy plan for one source, or abstain with estimates.
pub fn plan_proxy(request: &ProxyRequest) -> Proposal<ProxyPlan> {
    let finite = [
        request.bytes_per_pixel,
        request.decode_ms_per_megapixel,
        request.target_frame_ms,
    ]
    .iter()
    .all(|v| v.is_finite() && *v > 0.0);
    if request.source_width == 0
        || request.source_height == 0
        || request.frames == 0
        || request.preview_max_side == 0
        || !finite
    {
        return Proposal::abstain(
            Reason::new(
                "invalid_request",
                "source dimensions, frames, preview cap and measured costs must all be positive",
            ),
            vec![],
        );
    }
    let cap = request
        .preview_max_side
        .min(request.source_width.max(request.source_height));
    let mut reasons = vec![Reason::measured(
        "side_cap",
        format!(
            "side capped at {cap} (preview cap {}, source long side {})",
            request.preview_max_side,
            request.source_width.max(request.source_height)
        ),
        cap as f64,
    )];
    // Candidates: ladder entries at or below the cap, plus the cap itself
    // when it is not on the ladder (e.g. a 800px preview policy).
    let mut candidates: Vec<u32> = SIDE_LADDER.iter().copied().filter(|&s| s <= cap).collect();
    if candidates.first() != Some(&cap) {
        candidates.insert(0, cap);
    }
    let mut smallest: Option<ProxyPlan> = None;
    for side in candidates {
        let plan = estimate(request, side);
        smallest = Some(plan);
        let fits_disk = plan.estimated_disk_bytes <= request.disk_budget_bytes;
        let fits_decode = plan.estimated_decode_ms <= request.target_frame_ms;
        if fits_disk && fits_decode {
            reasons.push(Reason::measured(
                "estimated_disk_bytes",
                format!(
                    "{}x{} x {} frames x {:.3} B/px = {} bytes of {} budget",
                    plan.width,
                    plan.height,
                    request.frames,
                    request.bytes_per_pixel,
                    plan.estimated_disk_bytes,
                    request.disk_budget_bytes
                ),
                plan.estimated_disk_bytes as f64,
            ));
            reasons.push(Reason::measured(
                "estimated_decode_ms",
                format!(
                    "{:.2} ms/frame estimated vs {:.2} ms target",
                    plan.estimated_decode_ms, request.target_frame_ms
                ),
                plan.estimated_decode_ms,
            ));
            // Confidence: headroom on the tighter constraint. A plan that
            // barely fits is more likely to be invalidated by estimation
            // error than one with slack.
            let disk_headroom =
                1.0 - plan.estimated_disk_bytes as f64 / request.disk_budget_bytes.max(1) as f64;
            let decode_headroom = 1.0 - plan.estimated_decode_ms / request.target_frame_ms;
            let confidence = 0.55 + 0.45 * disk_headroom.min(decode_headroom).clamp(0.0, 1.0);
            return Proposal::propose(plan, confidence, reasons);
        }
    }
    let plan = smallest.expect("ladder always yields a candidate");
    reasons.push(Reason::measured(
        "smallest_estimate_disk_bytes",
        format!(
            "even side {} ({}x{}) estimates {} bytes vs {} budget",
            plan.side,
            plan.width,
            plan.height,
            plan.estimated_disk_bytes,
            request.disk_budget_bytes
        ),
        plan.estimated_disk_bytes as f64,
    ));
    reasons.push(Reason::measured(
        "smallest_estimate_decode_ms",
        format!(
            "even side {} estimates {:.2} ms/frame vs {:.2} ms target",
            plan.side, plan.estimated_decode_ms, request.target_frame_ms
        ),
        plan.estimated_decode_ms,
    ));
    Proposal::abstain(
        Reason::new(
            "budget_exceeded",
            "no ladder side fits the disk budget and decode target; raise the budget, \
             lower the preview cap, or accept native-resolution scrubbing",
        ),
        reasons,
    )
}

/// Box-filter downscale of a luma frame to `dst_w x dst_h` (both smaller
/// than the source). The deterministic primitive a proxy builder needs;
/// integer accumulation, round-to-nearest, no floating point, so the
/// same source always yields the same proxy bytes.
pub fn downscale_luma_box(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
) -> Option<Vec<u8>> {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 || dst_w > src_w || dst_h > src_h {
        return None;
    }
    if src.len() != src_w.checked_mul(src_h)? {
        return None;
    }
    let mut dst = vec![0u8; dst_w * dst_h];
    for dy in 0..dst_h {
        let y0 = dy * src_h / dst_h;
        let y1 = ((dy + 1) * src_h / dst_h).max(y0 + 1);
        for dx in 0..dst_w {
            let x0 = dx * src_w / dst_w;
            let x1 = ((dx + 1) * src_w / dst_w).max(x0 + 1);
            let mut sum: u64 = 0;
            for y in y0..y1 {
                for x in x0..x1 {
                    sum += src[y * src_w + x] as u64;
                }
            }
            let count = ((y1 - y0) * (x1 - x0)) as u64;
            dst[dy * dst_w + dx] = ((sum + count / 2) / count) as u8;
        }
    }
    Some(dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> ProxyRequest {
        ProxyRequest {
            source_width: 3840,
            source_height: 2160,
            frames: 30 * 60 * 10, // 10 min at 30 fps
            disk_budget_bytes: 8 * 1024 * 1024 * 1024,
            preview_max_side: 960,
            bytes_per_pixel: 0.5,
            decode_ms_per_megapixel: 8.0,
            target_frame_ms: 33.3,
        }
    }

    #[test]
    fn roomy_budget_picks_preview_cap() {
        let plan = plan_proxy(&request()).payload.expect("must propose");
        assert_eq!((plan.side, plan.width, plan.height), (960, 960, 540));
        assert!(!plan.native);
    }

    #[test]
    fn tight_disk_budget_steps_down_the_ladder() {
        let mut req = request();
        req.disk_budget_bytes = 200 * 1024 * 1024;
        let plan = plan_proxy(&req).payload.unwrap();
        assert!(plan.estimated_disk_bytes <= req.disk_budget_bytes);
        assert!(plan.side < 960, "side {}", plan.side);
        // Largest fitting: the next ladder step up must not fit.
        let idx = SIDE_LADDER.iter().position(|&s| s == plan.side).unwrap();
        if idx > 0 {
            let bigger = estimate(&req, SIDE_LADDER[idx - 1]);
            assert!(bigger.estimated_disk_bytes > req.disk_budget_bytes);
        }
    }

    #[test]
    fn slow_decode_steps_down_even_with_disk_to_spare() {
        let mut req = request();
        req.decode_ms_per_megapixel = 200.0; // very slow machine
        let plan = plan_proxy(&req).payload.unwrap();
        assert!(plan.estimated_decode_ms <= req.target_frame_ms);
        assert!(plan.side <= 640, "side {}", plan.side);
    }

    #[test]
    fn impossible_budget_abstains_with_estimates() {
        let mut req = request();
        req.disk_budget_bytes = 1024;
        let p = plan_proxy(&req);
        assert_eq!(p.abstention.as_ref().unwrap().code, "budget_exceeded");
        assert!(p
            .reasons
            .iter()
            .any(|r| r.code == "smallest_estimate_disk_bytes"));
    }

    #[test]
    fn small_source_is_native_never_upscaled() {
        let mut req = request();
        req.source_width = 640;
        req.source_height = 360;
        let plan = plan_proxy(&req).payload.unwrap();
        assert_eq!((plan.width, plan.height), (640, 360));
        assert!(plan.native);
    }

    #[test]
    fn portrait_aspect_and_even_dimensions() {
        let mut req = request();
        req.source_width = 2160;
        req.source_height = 3840;
        req.preview_max_side = 480;
        let plan = plan_proxy(&req).payload.unwrap();
        assert_eq!(plan.height, 480);
        assert_eq!(plan.width % 2, 0);
        assert!((plan.width as f64 / plan.height as f64 - 2160.0 / 3840.0).abs() < 0.01);
    }

    #[test]
    fn plan_is_deterministic() {
        assert_eq!(plan_proxy(&request()), plan_proxy(&request()));
    }

    #[test]
    fn downscale_box_exact_values() {
        // 4x4 -> 2x2, each output the rounded mean of its 2x2 block.
        let src: Vec<u8> = (0..16).collect();
        let dst = downscale_luma_box(&src, 4, 4, 2, 2).unwrap();
        assert_eq!(dst, vec![3, 5, 11, 13]); // (0+1+4+5+2)/4=3, etc.
        assert!(downscale_luma_box(&src, 4, 4, 8, 2).is_none());
        assert!(downscale_luma_box(&src[..15], 4, 4, 2, 2).is_none());
    }
}
