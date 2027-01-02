//! Multicamera synchronisation by audio: envelope coarse search plus
//! sample-exact PCM refinement, returned as a reviewable proposal.
//!
//! Audit note (2026-12-28, base 4158b77): `douno-audio-analysis::sync`
//! already does multi-anchor FFT correlation at 8 kHz with drift fitting,
//! and the CLI uses it for two-file alignment. What was missing is the
//! multicamera-facing contract: align N cameras against one reference at
//! native sample rate, with per-camera confidence and abstention instead
//! of a status string. This module complements `sync` (use it when drift
//! over minutes matters); it does not replace it.
//!
//! Offset convention (same as `sync`): `offset_samples = target_index -
//! reference_index` for the same acoustic event. A positive offset means
//! the event appears later in the target camera, so the target clip must
//! be shifted earlier by that many samples on the timeline.
//!
//! Method, deterministic and bounded:
//! 1. If the direct PCM search fits the work budget, normalised cross
//!    correlation (NCC) runs over the full lag range.
//! 2. Otherwise an RMS-envelope correlation (hop `envelope_hop`) finds a
//!    coarse lag, then PCM NCC refines within ±2 hops on the
//!    highest-energy reference segment. The envelope stage only narrows
//!    the search; the reported offset always comes from PCM, so it is
//!    exact in samples when proposed.
//! 3. Abstention, never a guess, on: silence/low variance, non-finite
//!    input, too little overlap, peak score below `min_score`, margin
//!    over the second peak below `min_margin` (periodic/ambiguous audio),
//!    or a peak at the edge of the search range (true offset may lie
//!    outside it).
//!
//! Confidence heuristic: `score * (0.5 + 0.5 * min(margin / 0.30, 1))`.
//! It is a ranking score, not a calibrated probability.

use crate::proposal::{Proposal, Reason};
use serde::{Deserialize, Serialize};

/// Multiply-add budget for the direct PCM path. Above it, the envelope
/// stage narrows the search first.
const DIRECT_WORK_LIMIT: u64 = 96_000_000;
/// Second-peak exclusion radius in samples: peaks closer than this to the
/// best lag are the same peak's shoulder, not a rival alignment.
const EXCLUSION_SAMPLES: i64 = 64;
/// Reference segment length used for PCM refinement after envelope search.
const REFINE_SEGMENT: usize = 16_384;
/// Variance floor (per sample) below which audio counts as silence.
const MIN_VARIANCE: f64 = 1e-10;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncConfig {
    /// Largest absolute offset searched, in samples.
    pub max_lag_samples: usize,
    /// Minimum overlapping samples required at the winning lag.
    pub min_overlap_samples: usize,
    /// Minimum |NCC| peak to propose (0.0..=1.0).
    pub min_score: f64,
    /// Minimum margin over the best rival peak outside the exclusion radius.
    pub min_margin: f64,
    /// Envelope hop in samples for the wide-search stage.
    pub envelope_hop: usize,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            max_lag_samples: 48_000,
            min_overlap_samples: 2_048,
            min_score: 0.50,
            min_margin: 0.08,
            envelope_hop: 128,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraSync {
    /// `target_index - reference_index` for the same event, in samples.
    pub offset_samples: i64,
    /// |NCC| at the winning lag, 0.0..=1.0.
    pub score: f64,
    /// Score margin over the best rival peak.
    pub margin: f64,
    /// +1 same polarity, -1 inverted polarity (still synchronised).
    pub polarity: i8,
    /// Overlapping samples compared at the winning lag.
    pub overlap_samples: usize,
    /// `"pcm_direct"` or `"envelope+pcm"`.
    pub method: String,
}

struct Peak {
    lag: i64,
    score: f64,
    signed: f64,
    margin: f64,
    overlap: usize,
}

fn prefix_sums(x: &[f32]) -> (Vec<f64>, Vec<f64>) {
    let mut sum = Vec::with_capacity(x.len() + 1);
    let mut sq = Vec::with_capacity(x.len() + 1);
    sum.push(0.0);
    sq.push(0.0);
    for &v in x {
        let v = v as f64;
        sum.push(sum.last().unwrap() + v);
        sq.push(sq.last().unwrap() + v * v);
    }
    (sum, sq)
}

fn variance(x: &[f32]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    let mean = x.iter().map(|&v| v as f64).sum::<f64>() / x.len() as f64;
    x.iter().map(|&v| (v as f64 - mean).powi(2)).sum::<f64>() / x.len() as f64
}

/// NCC peak search over lags `lag_lo..=lag_hi`, comparing
/// `reference[ref_start..ref_end]` against the target shifted by each lag.
/// Lags whose overlap falls below `min_overlap` are skipped.
#[allow(clippy::too_many_arguments)]
fn pcm_peak(
    reference: &[f32],
    target: &[f32],
    ref_start: usize,
    ref_end: usize,
    lag_lo: i64,
    lag_hi: i64,
    min_overlap: usize,
    exclusion: i64,
) -> Option<Peak> {
    let (ref_sum, ref_sq) = prefix_sums(reference);
    let (tgt_sum, tgt_sq) = prefix_sums(target);
    let mut scores: Vec<(i64, f64, f64, usize)> = Vec::new(); // lag, |ncc|, signed, overlap
    for lag in lag_lo..=lag_hi {
        // Reference indices i with i+lag inside target and i in range.
        let lo = ref_start.max((-lag).max(0) as usize);
        let hi = ref_end.min((target.len() as i64 - lag).max(0) as usize);
        if hi <= lo || hi - lo < min_overlap {
            continue;
        }
        let n = (hi - lo) as f64;
        let tlo = (lo as i64 + lag) as usize;
        let thi = (hi as i64 + lag) as usize;
        let sr = ref_sum[hi] - ref_sum[lo];
        let st = tgt_sum[thi] - tgt_sum[tlo];
        let vr = (ref_sq[hi] - ref_sq[lo]) - sr * sr / n;
        let vt = (tgt_sq[thi] - tgt_sq[tlo]) - st * st / n;
        if vr <= MIN_VARIANCE * n || vt <= MIN_VARIANCE * n {
            scores.push((lag, 0.0, 0.0, hi - lo));
            continue;
        }
        // Four accumulation lanes: f64 reduction cannot auto-vectorise,
        // lanes expose instruction-level parallelism without giving up
        // f64 precision (summation order is fixed, so still deterministic).
        let r = &reference[lo..hi];
        let t = &target[tlo..thi];
        let mut lanes = [0.0f64; 4];
        let mut r_chunks = r.chunks_exact(4);
        let mut t_chunks = t.chunks_exact(4);
        for (a, b) in r_chunks.by_ref().zip(t_chunks.by_ref()) {
            for k in 0..4 {
                lanes[k] += a[k] as f64 * b[k] as f64;
            }
        }
        let mut dot = lanes[0] + lanes[1] + lanes[2] + lanes[3];
        for (a, b) in r_chunks.remainder().iter().zip(t_chunks.remainder()) {
            dot += *a as f64 * *b as f64;
        }
        let cov = dot - sr * st / n;
        let signed = (cov / (vr * vt).sqrt()).clamp(-1.0, 1.0);
        scores.push((lag, signed.abs(), signed, hi - lo));
    }
    let &(lag, score, signed, overlap) = scores
        .iter()
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))?;
    let second = scores
        .iter()
        .filter(|(l, ..)| (l - lag).abs() > exclusion)
        .map(|&(_, s, ..)| s)
        .fold(0.0f64, f64::max);
    Some(Peak {
        lag,
        score,
        signed,
        margin: score - second,
        overlap,
    })
}

/// RMS envelope, one value per non-overlapping hop.
fn envelope(x: &[f32], hop: usize) -> Vec<f32> {
    x.chunks(hop)
        .filter(|c| c.len() == hop)
        .map(|c| (c.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / hop as f64).sqrt() as f32)
        .collect()
}

fn abstain(code: &str, detail: String, reasons: Vec<Reason>) -> Proposal<CameraSync> {
    Proposal::abstain(Reason::new(code, detail), reasons)
}

/// Align one camera's audio against the reference camera's audio.
/// Both are mono PCM at the same sample rate (caller's contract).
pub fn sync_pair(reference: &[f32], target: &[f32], config: &SyncConfig) -> Proposal<CameraSync> {
    if config.max_lag_samples == 0 || config.envelope_hop == 0 || config.min_overlap_samples == 0 {
        return abstain(
            "invalid_config",
            "max_lag, envelope_hop and min_overlap must be > 0".into(),
            vec![],
        );
    }
    if reference.iter().chain(target).any(|v| !v.is_finite()) {
        return abstain(
            "non_finite_input",
            "audio contains NaN or infinite samples".into(),
            vec![],
        );
    }
    if reference.len() < config.min_overlap_samples || target.len() < config.min_overlap_samples {
        return abstain(
            "too_short",
            format!(
                "need at least {} samples per camera, got {} and {}",
                config.min_overlap_samples,
                reference.len(),
                target.len()
            ),
            vec![],
        );
    }
    let (var_ref, var_tgt) = (variance(reference), variance(target));
    if var_ref < MIN_VARIANCE || var_tgt < MIN_VARIANCE {
        return abstain(
            "silence",
            format!("no measurable dynamics to correlate (variance ref {var_ref:.3e}, target {var_tgt:.3e})"),
            vec![Reason::measured("variance_reference", "reference variance per sample", var_ref)],
        );
    }

    let max_lag = config.max_lag_samples as i64;
    let work = (2 * config.max_lag_samples as u64 + 1) * reference.len().min(target.len()) as u64;
    let (peak, method, mut reasons) = if work <= DIRECT_WORK_LIMIT {
        let peak = pcm_peak(
            reference,
            target,
            0,
            reference.len(),
            -max_lag,
            max_lag,
            config.min_overlap_samples,
            EXCLUSION_SAMPLES,
        );
        (peak, "pcm_direct", Vec::new())
    } else {
        // Wide search: envelope first, then exact PCM refinement.
        let hop = config.envelope_hop;
        let env_ref = envelope(reference, hop);
        let env_tgt = envelope(target, hop);
        if variance(&env_ref) < MIN_VARIANCE || variance(&env_tgt) < MIN_VARIANCE {
            return abstain(
                "envelope_flat",
                "search range too wide for direct PCM and the RMS envelope has no dynamics; \
                 narrow max_lag_samples or use multi-anchor sync"
                    .into(),
                vec![],
            );
        }
        let env_lag = (config.max_lag_samples / hop + 1) as i64;
        let env_min_overlap = (config.min_overlap_samples / hop).max(16);
        let Some(coarse) = pcm_peak(
            &env_ref,
            &env_tgt,
            0,
            env_ref.len(),
            -env_lag,
            env_lag,
            env_min_overlap,
            2,
        ) else {
            return abstain(
                "envelope_no_overlap",
                "envelope search found no overlapping lag".into(),
                vec![],
            );
        };
        let coarse_lag = coarse.lag * hop as i64;
        let reasons = vec![
            Reason::measured(
                "envelope_peak",
                format!(
                    "envelope NCC {:.3} at coarse lag {coarse_lag} samples (hop {hop})",
                    coarse.score
                ),
                coarse.score,
            ),
            Reason::measured(
                "envelope_margin",
                "envelope margin over rival peak",
                coarse.margin,
            ),
        ];
        if coarse.score < 0.30 {
            return abstain(
                "envelope_weak",
                format!(
                    "envelope peak {:.3} below 0.30; dynamics do not match over this range",
                    coarse.score
                ),
                reasons,
            );
        }
        // Refine on the highest-energy reference segment inside the overlap
        // implied by the coarse lag, so silent intros do not decide.
        let (seg_start, seg_end) = refine_segment(reference, target.len(), coarse_lag);
        let refine_radius = 2 * hop as i64;
        let peak = pcm_peak(
            reference,
            target,
            seg_start,
            seg_end,
            (coarse_lag - refine_radius).max(-max_lag),
            (coarse_lag + refine_radius).min(max_lag),
            config.min_overlap_samples.min(seg_end - seg_start),
            EXCLUSION_SAMPLES,
        );
        (peak, "envelope+pcm", reasons)
    };

    let Some(peak) = peak else {
        return abstain(
            "no_overlap",
            format!(
                "no lag in ±{} samples leaves {} overlapping samples",
                config.max_lag_samples, config.min_overlap_samples
            ),
            reasons,
        );
    };
    reasons.push(Reason::measured(
        "ncc_peak",
        format!(
            "PCM NCC {:.4} at offset {} samples via {method}",
            peak.score, peak.lag
        ),
        peak.score,
    ));
    reasons.push(Reason::measured(
        "margin",
        "margin over best rival peak",
        peak.margin,
    ));
    reasons.push(Reason::measured(
        "overlap_samples",
        format!("{} overlapping samples compared", peak.overlap),
        peak.overlap as f64,
    ));

    if peak.lag.abs() >= max_lag {
        return abstain(
            "edge_of_search",
            format!(
                "best lag {} sits at the ±{} search edge; true offset may lie outside",
                peak.lag, max_lag
            ),
            reasons,
        );
    }
    if peak.score < config.min_score {
        return abstain(
            "low_score",
            format!(
                "peak NCC {:.3} below minimum {:.3}; cameras may not share this audio",
                peak.score, config.min_score
            ),
            reasons,
        );
    }
    if peak.margin < config.min_margin {
        return abstain(
            "ambiguous",
            format!(
                "margin {:.3} below minimum {:.3}; periodic or repeated audio admits rival alignments",
                peak.margin, config.min_margin
            ),
            reasons,
        );
    }
    let confidence = peak.score * (0.5 + 0.5 * (peak.margin / 0.30).min(1.0));
    Proposal::propose(
        CameraSync {
            offset_samples: peak.lag,
            score: peak.score,
            margin: peak.margin,
            polarity: if peak.signed < 0.0 { -1 } else { 1 },
            overlap_samples: peak.overlap,
            method: method.into(),
        },
        confidence,
        reasons,
    )
}

/// Highest-energy segment of `reference` (up to `REFINE_SEGMENT` samples)
/// that overlaps the target at `coarse_lag`.
fn refine_segment(reference: &[f32], target_len: usize, coarse_lag: i64) -> (usize, usize) {
    let lo = (-coarse_lag).max(0) as usize;
    let hi = reference
        .len()
        .min((target_len as i64 - coarse_lag).max(0) as usize);
    if hi <= lo {
        return (0, reference.len().min(REFINE_SEGMENT));
    }
    if hi - lo <= REFINE_SEGMENT {
        return (lo, hi);
    }
    let block = 4_096usize;
    let mut best_start = lo;
    let mut best_energy = f64::MIN;
    let mut start = lo;
    while start + block <= hi {
        let energy: f64 = reference[start..start + block]
            .iter()
            .map(|&v| (v as f64).powi(2))
            .sum();
        if energy > best_energy {
            best_energy = energy;
            best_start = start;
        }
        start += block;
    }
    let seg_start = best_start.min(hi - REFINE_SEGMENT);
    (seg_start, seg_start + REFINE_SEGMENT)
}

/// Align every camera against the reference; one proposal per camera, in
/// input order. A camera that cannot be aligned abstains individually —
/// it never blocks or contaminates the others.
pub fn sync_cameras(
    reference: &[f32],
    cameras: &[&[f32]],
    config: &SyncConfig,
) -> Vec<Proposal<CameraSync>> {
    cameras
        .iter()
        .map(|cam| sync_pair(reference, cam, config))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic xorshift noise in [-0.4, 0.4].
    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut s = seed.max(1);
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s as f32 / u32::MAX as f32 - 0.5) * 0.8
            })
            .collect()
    }

    fn config() -> SyncConfig {
        SyncConfig {
            max_lag_samples: 4_000,
            ..SyncConfig::default()
        }
    }

    #[test]
    fn exact_positive_offset() {
        let base = noise(30_000, 12345);
        let reference = &base[2_000..12_000];
        let target = &base[267..12_267]; // event appears 1733 samples later in target
        let p = sync_pair(reference, target, &config());
        let sync = p.payload.expect("must propose");
        assert_eq!(sync.offset_samples, 1_733);
        assert!(sync.score > 0.999, "score {}", sync.score);
        assert_eq!(sync.polarity, 1);
    }

    #[test]
    fn exact_negative_offset() {
        let base = noise(30_000, 999);
        let reference = &base[5_000..15_000];
        let target = &base[6_234..16_234]; // event appears 1234 samples earlier in target
        let p = sync_pair(reference, target, &config());
        assert_eq!(p.payload.unwrap().offset_samples, -1_234);
    }

    #[test]
    fn exact_under_gain_dc_polarity_and_noise() {
        let base = noise(30_000, 4242);
        let reference = &base[3_000..13_000];
        let hiss = noise(10_000, 777);
        let target: Vec<f32> = base[3_000 - 2_500..13_000 - 2_500]
            .iter()
            .zip(&hiss)
            .map(|(v, h)| -0.5 * v + 0.1 + 0.03 * h)
            .collect();
        let p = sync_pair(reference, &target, &config());
        let sync = p.payload.expect("must propose");
        assert_eq!(sync.offset_samples, 2_500);
        assert_eq!(sync.polarity, -1);
    }

    #[test]
    fn silence_abstains() {
        let p = sync_pair(&vec![0.0; 8_000], &noise(8_000, 1), &config());
        assert_eq!(p.abstention.unwrap().code, "silence");
    }

    #[test]
    fn periodic_audio_abstains_as_ambiguous() {
        let reference: Vec<f32> = (0..8_000)
            .map(|i| (i as f32 * std::f32::consts::TAU / 80.0).sin() * 0.5)
            .collect();
        let target: Vec<f32> = (0..8_000)
            .map(|i| ((i + 40) as f32 * std::f32::consts::TAU / 80.0).sin() * 0.5)
            .collect();
        let p = sync_pair(&reference, &target, &config());
        assert_eq!(p.abstention.unwrap().code, "ambiguous");
    }

    #[test]
    fn unrelated_audio_abstains_low_score() {
        let p = sync_pair(&noise(10_000, 111), &noise(10_000, 222), &config());
        assert_eq!(p.abstention.unwrap().code, "low_score");
    }

    #[test]
    fn offset_outside_search_abstains() {
        let base = noise(40_000, 31337);
        let reference = &base[10_000..20_000];
        let target = &base[10_000 - 6_000..20_000 - 6_000]; // true offset 6000 > max_lag 4000
        let p = sync_pair(reference, target, &config());
        assert!(p.payload.is_none(), "must abstain, got {:?}", p.payload);
    }

    #[test]
    fn envelope_stage_recovers_exact_offset_over_wide_search() {
        // Amplitude-modulated noise: dynamics for the envelope stage,
        // waveform detail for exact PCM refinement.
        let n = 400_000;
        let carrier = noise(n, 2026);
        let base: Vec<f32> = carrier
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let burst = if (i / 9_600) % 3 == 0 { 1.0 } else { 0.05 };
                let swell = 0.5 + 0.5 * (i as f32 * std::f32::consts::TAU / 57_600.0).sin();
                v * burst * swell
            })
            .collect();
        let reference = &base[100_000..300_000];
        let target = &base[100_000 - 54_321..300_000 - 54_321];
        let cfg = SyncConfig {
            max_lag_samples: 96_000,
            ..SyncConfig::default()
        };
        let p = sync_pair(reference, target, &cfg);
        let sync = p.payload.expect("must propose");
        assert_eq!(sync.offset_samples, 54_321);
        assert_eq!(sync.method, "envelope+pcm");
    }

    #[test]
    fn multicamera_batch_abstains_per_camera() {
        let base = noise(30_000, 555);
        let reference = &base[4_000..14_000];
        let cam_a = &base[4_000 - 900..14_000 - 900];
        let cam_b = noise(10_000, 666);
        let silence = vec![0.0f32; 10_000];
        let out = sync_cameras(reference, &[cam_a, &cam_b, &silence], &config());
        assert_eq!(out[0].payload.as_ref().unwrap().offset_samples, 900);
        assert!(out[1].payload.is_none());
        assert_eq!(out[2].abstention.as_ref().unwrap().code, "silence");
        let summary = crate::proposal::summarize(out.iter(), 0.5);
        assert_eq!(summary.review_items, 2);
    }
}
