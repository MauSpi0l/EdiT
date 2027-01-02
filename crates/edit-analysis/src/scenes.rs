//! Scene/cut detection by luma histogram + frame difference, with an
//! adaptive threshold and a measured reason per cut.
//!
//! Audit note (2026-12-28, base 4158b77): `douno-motion-analysis` already
//! flags scenes, but with a fixed mean-difference threshold (0.35) on
//! 96x54 luma, no histogram, no adaptation to material, and no reasons.
//! This module is the explainable version: it does not modify that crate.
//!
//! Score between consecutive frames, both terms in `0.0..=1.0`:
//! `0.65 * histogram_distance + 0.35 * mean_abs_diff`, where
//! histogram distance is the mean absolute CDF difference over normalised
//! luma histograms (a Wasserstein-style tonal transport cost). Plain
//! histogram intersection was rejected by measurement: with a narrow
//! tonal distribution, a 6-level fade step moves most mass across a bin
//! edge and scores like a cut; CDF distance scores it ~6/255, as it
//! should. The histogram term catches cuts between frames with
//! similar mean brightness but different tonal distribution; the
//! difference term catches spatial rearrangement with similar tones.
//!
//! Threshold is adaptive per sequence: `median + mad_multiplier *
//! 1.4826 * MAD` of the score series, floored at `min_threshold` and
//! capped at 0.85. Busy material raises its own bar; static material
//! keeps the floor so a hard cut is never normalised away. Candidates
//! above threshold are non-maximum-suppressed within
//! `min_scene_frames`, keeping the strongest score.
//!
//! Known limitation, stated plainly: gradual transitions (dissolves,
//! fades) spread their change over many frames and are intentionally
//! not reported as cuts. A cumulative-change detector is future work;
//! this one answers "where are the hard cuts" with precision/recall
//! measurable via [`evaluate`].

use crate::proposal::{Proposal, Reason};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug)]
pub struct LumaFrame<'a> {
    pub width: usize,
    pub height: usize,
    /// Row-major luma, `width * height` bytes.
    pub luma: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneConfig {
    /// Floor for the adaptive threshold.
    pub min_threshold: f64,
    /// How many robust sigmas (1.4826*MAD) above the median a score
    /// must sit to count as a cut.
    pub mad_multiplier: f64,
    /// Minimum frames between accepted cuts (non-maximum suppression).
    pub min_scene_frames: usize,
    /// Luma histogram bins, 4..=256.
    pub histogram_bins: usize,
}

impl Default for SceneConfig {
    fn default() -> Self {
        // Floor 0.15 ≈ a 38-level mean tonal shift: below it, exposure
        // breathing and fades live; hard cuts in the synthetic corpus
        // score 0.20+. Calibrated on synthetic material only — callers
        // with real corpora should re-measure with `evaluate`.
        Self {
            min_threshold: 0.15,
            mad_multiplier: 6.0,
            min_scene_frames: 12,
            histogram_bins: 32,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneCut {
    /// Index of the first frame of the new scene.
    pub frame_index: usize,
    pub score: f64,
    pub histogram_distance: f64,
    pub mean_abs_diff: f64,
    /// Adaptive threshold this cut cleared.
    pub threshold: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneReport {
    pub cuts: Vec<Proposal<SceneCut>>,
    pub frames: usize,
    pub threshold: f64,
    pub median_score: f64,
    pub mad_score: f64,
}

fn histogram(luma: &[u8], bins: usize) -> Vec<f64> {
    let mut hist = vec![0.0f64; bins];
    for &v in luma {
        hist[(v as usize * bins) / 256] += 1.0;
    }
    let n = luma.len() as f64;
    for h in &mut hist {
        *h /= n;
    }
    hist
}

fn median(values: &mut [f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    let n = values.len();
    if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) * 0.5
    }
}

/// Detect hard cuts. Abstains on invalid input; an empty cut list inside
/// a proposed report means "analysed, no cuts", which is a decision,
/// not an abstention.
pub fn detect_scenes(frames: &[LumaFrame<'_>], config: &SceneConfig) -> Proposal<SceneReport> {
    if !(4..=256).contains(&config.histogram_bins)
        || !config.min_threshold.is_finite()
        || !(0.0..=1.0).contains(&config.min_threshold)
        || !config.mad_multiplier.is_finite()
        || config.mad_multiplier <= 0.0
    {
        return Proposal::abstain(
            Reason::new(
                "invalid_config",
                "bins must be 4..=256, min_threshold in 0..=1, mad_multiplier > 0",
            ),
            vec![],
        );
    }
    if frames.len() < 2 {
        return Proposal::abstain(
            Reason::new(
                "too_few_frames",
                format!("need at least 2 frames, got {}", frames.len()),
            ),
            vec![],
        );
    }
    let (w, h) = (frames[0].width, frames[0].height);
    if w == 0
        || h == 0
        || frames
            .iter()
            .any(|f| f.width != w || f.height != h || f.luma.len() != w * h)
    {
        return Proposal::abstain(
            Reason::new(
                "frame_geometry_mismatch",
                "all frames must share width/height and carry width*height luma bytes",
            ),
            vec![],
        );
    }

    let bins = config.histogram_bins;
    // One pass per frame: histogram of the current frame and absolute
    // difference against the previous frame share the pixel loop.
    // (frame_index, score, histogram_distance, mean_abs_diff)
    let mut series: Vec<(usize, f64, f64, f64)> = Vec::with_capacity(frames.len() - 1);
    let mut prev_hist = histogram(frames[0].luma, bins);
    for i in 1..frames.len() {
        let mut hist = vec![0.0f64; bins];
        let mut diff_sum: u64 = 0;
        for (prev, cur) in frames[i - 1].luma.iter().zip(frames[i].luma) {
            hist[(*cur as usize * bins) / 256] += 1.0;
            diff_sum += prev.abs_diff(*cur) as u64;
        }
        let n = (w * h) as f64;
        for bin in &mut hist {
            *bin /= n;
        }
        // Mean |CDF difference|: tonal mass transport cost in 0..=1.
        let (mut cdf_a, mut cdf_b, mut cdf_area) = (0.0f64, 0.0f64, 0.0f64);
        for (a, b) in prev_hist.iter().zip(&hist) {
            cdf_a += a;
            cdf_b += b;
            cdf_area += (cdf_a - cdf_b).abs();
        }
        let hist_distance = (cdf_area / bins as f64).clamp(0.0, 1.0);
        let mean_abs_diff = diff_sum as f64 / n / 255.0;
        let score = 0.65 * hist_distance + 0.35 * mean_abs_diff;
        series.push((i, score, hist_distance, mean_abs_diff));
        prev_hist = hist;
    }

    let mut scores: Vec<f64> = series.iter().map(|s| s.1).collect();
    let median_score = median(&mut scores);
    let mut deviations: Vec<f64> = series.iter().map(|s| (s.1 - median_score).abs()).collect();
    let mad_score = median(&mut deviations);
    let threshold = (median_score + config.mad_multiplier * 1.4826 * mad_score)
        .clamp(config.min_threshold, 0.85);

    // Candidates above threshold, strongest first, suppressed near an
    // already-accepted cut.
    let mut candidates: Vec<&(usize, f64, f64, f64)> =
        series.iter().filter(|s| s.1 > threshold).collect();
    candidates.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut accepted: Vec<&(usize, f64, f64, f64)> = Vec::new();
    for cand in candidates {
        if accepted
            .iter()
            .all(|a| a.0.abs_diff(cand.0) >= config.min_scene_frames.max(1))
        {
            accepted.push(cand);
        }
    }
    accepted.sort_by_key(|c| c.0);

    let sigma = (1.4826 * mad_score).max(1e-9);
    let cuts: Vec<Proposal<SceneCut>> = accepted
        .iter()
        .map(|&&(frame_index, score, hist_distance, mean_abs_diff)| {
            let confidence =
                0.5 + 0.5 * ((score - threshold) / (1.0 - threshold).max(1e-9)).clamp(0.0, 1.0);
            Proposal::propose(
                SceneCut {
                    frame_index,
                    score,
                    histogram_distance: hist_distance,
                    mean_abs_diff,
                    threshold,
                },
                confidence,
                vec![
                    Reason::measured(
                        "histogram_distance",
                        format!("luma histogram distance {hist_distance:.3} ({bins} bins)"),
                        hist_distance,
                    ),
                    Reason::measured(
                        "mean_abs_diff",
                        format!("mean absolute luma difference {mean_abs_diff:.3}"),
                        mean_abs_diff,
                    ),
                    Reason::measured(
                        "adaptive_threshold",
                        format!(
                            "score {score:.3} clears threshold {threshold:.3} \
                             (median {median_score:.3}, {:.1} robust sigmas above it)",
                            (score - median_score) / sigma
                        ),
                        threshold,
                    ),
                ],
            )
        })
        .collect();

    let reasons = vec![
        Reason::measured(
            "adaptive_threshold",
            format!(
                "threshold {threshold:.3} from median {median_score:.3} + {} x 1.4826 x MAD {mad_score:.3}, floored at {:.3}",
                config.mad_multiplier, config.min_threshold
            ),
            threshold,
        ),
        Reason::measured(
            "frames_analysed",
            format!("{} frames, {} cuts proposed", frames.len(), cuts.len()),
            frames.len() as f64,
        ),
    ];
    let confidence = if cuts.is_empty() {
        0.9
    } else {
        cuts.iter().map(|c| c.confidence).sum::<f64>() / cuts.len() as f64
    };
    Proposal::propose(
        SceneReport {
            cuts,
            frames: frames.len(),
            threshold,
            median_score,
            mad_score,
        },
        confidence,
        reasons,
    )
}

/// Precision/recall of detected cut frame indices against ground truth,
/// with a ±`tolerance_frames` matching window. Greedy nearest matching,
/// each truth matched at most once.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrecisionRecall {
    pub true_positives: usize,
    pub false_positives: usize,
    pub false_negatives: usize,
    pub precision: f64,
    pub recall: f64,
}

pub fn evaluate(detected: &[usize], truth: &[usize], tolerance_frames: usize) -> PrecisionRecall {
    let mut used = vec![false; truth.len()];
    let mut tp = 0usize;
    for &d in detected {
        let mut best: Option<(usize, usize)> = None; // (truth index, distance)
        for (i, &t) in truth.iter().enumerate() {
            if used[i] {
                continue;
            }
            let dist = d.abs_diff(t);
            if dist <= tolerance_frames && best.is_none_or(|(_, bd)| dist < bd) {
                best = Some((i, dist));
            }
        }
        if let Some((i, _)) = best {
            used[i] = true;
            tp += 1;
        }
    }
    let fp = detected.len() - tp;
    let fn_ = truth.len() - tp;
    PrecisionRecall {
        true_positives: tp,
        false_positives: fp,
        false_negatives: fn_,
        precision: if detected.is_empty() {
            1.0
        } else {
            tp as f64 / detected.len() as f64
        },
        recall: if truth.is_empty() {
            1.0
        } else {
            tp as f64 / truth.len() as f64
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 96;
    const H: usize = 54;

    /// Synthetic scene: base level + spatial pattern + per-frame jitter.
    fn scene_frame(base: u8, pattern: u8, jitter: i16, seed: u32) -> Vec<u8> {
        let mut s = seed.max(1);
        (0..W * H)
            .map(|i| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                let noise = (s % 7) as i16 - 3;
                let grad = ((i % W) as i16 * pattern as i16) / W as i16;
                (base as i16 + grad + jitter + noise).clamp(0, 255) as u8
            })
            .collect()
    }

    fn frames(owned: &[Vec<u8>]) -> Vec<LumaFrame<'_>> {
        owned
            .iter()
            .map(|luma| LumaFrame {
                width: W,
                height: H,
                luma,
            })
            .collect()
    }

    #[test]
    fn synthetic_precision_recall_is_perfect() {
        let mut owned: Vec<Vec<u8>> = Vec::new();
        // Scene A dark, B bright, C mid-pattern, D dark-flat: hard cuts at 30/60/90.
        for (scene, (base, pattern)) in [(30u8, 10u8), (200, 20), (110, 90), (45, 0)]
            .iter()
            .enumerate()
        {
            for f in 0..30 {
                let jitter = ((f * 7 + scene * 3) % 5) as i16 - 2;
                owned.push(scene_frame(
                    *base,
                    *pattern,
                    jitter,
                    1000 + (scene * 100 + f) as u32,
                ));
            }
        }
        let report = detect_scenes(&frames(&owned), &SceneConfig::default())
            .payload
            .expect("must propose");
        let detected: Vec<usize> = report
            .cuts
            .iter()
            .map(|c| c.payload.as_ref().unwrap().frame_index)
            .collect();
        assert_eq!(detected, vec![30, 60, 90]);
        let pr = evaluate(&detected, &[30, 60, 90], 1);
        assert_eq!((pr.precision, pr.recall), (1.0, 1.0));
        // Every cut carries measured reasons.
        assert!(report
            .cuts
            .iter()
            .all(|c| c.reasons.len() == 3 && c.confidence > 0.5));
    }

    #[test]
    fn gradual_fade_is_not_a_cut() {
        let mut owned: Vec<Vec<u8>> = Vec::new();
        for f in 0..30 {
            owned.push(scene_frame(40, 10, 0, 2000 + f));
        }
        // 24-frame fade 40 -> 190: each step is small.
        for f in 1..=24 {
            let base = 40 + (150 * f / 24) as u8;
            owned.push(scene_frame(base, 10, 0, 2100 + f));
        }
        for f in 0..30 {
            owned.push(scene_frame(190, 10, 0, 2200 + f));
        }
        let report = detect_scenes(&frames(&owned), &SceneConfig::default())
            .payload
            .unwrap();
        assert!(
            report.cuts.is_empty(),
            "fade produced cuts: {:?}",
            report.cuts
        );
    }

    #[test]
    fn busy_material_raises_threshold_above_floor() {
        let mut owned: Vec<Vec<u8>> = Vec::new();
        // Strong per-frame jitter (busy camera), then one hard cut.
        for f in 0..60 {
            let jitter = ((f * 29 + 7) % 49) as i16 - 24;
            owned.push(scene_frame(100, 40, jitter, 3000 + f));
        }
        for f in 0..30 {
            owned.push(scene_frame(215, 5, 0, 3100 + f));
        }
        let report = detect_scenes(&frames(&owned), &SceneConfig::default())
            .payload
            .unwrap();
        assert!(
            report.threshold > SceneConfig::default().min_threshold,
            "threshold {}",
            report.threshold
        );
        let detected: Vec<usize> = report
            .cuts
            .iter()
            .map(|c| c.payload.as_ref().unwrap().frame_index)
            .collect();
        let pr = evaluate(&detected, &[60], 1);
        assert_eq!(pr.recall, 1.0, "detected {detected:?}");
    }

    #[test]
    fn identical_frames_propose_no_cuts() {
        let owned: Vec<Vec<u8>> = (0..50).map(|_| scene_frame(120, 30, 0, 42)).collect();
        let report = detect_scenes(&frames(&owned), &SceneConfig::default())
            .payload
            .unwrap();
        assert!(report.cuts.is_empty());
        assert_eq!(report.threshold, SceneConfig::default().min_threshold);
    }

    #[test]
    fn invalid_input_abstains() {
        let one = vec![scene_frame(10, 0, 0, 1)];
        assert_eq!(
            detect_scenes(&frames(&one), &SceneConfig::default())
                .abstention
                .unwrap()
                .code,
            "too_few_frames"
        );
        let bad = [vec![0u8; W * H], vec![0u8; 10]];
        let bad_frames: Vec<LumaFrame<'_>> = bad
            .iter()
            .map(|luma| LumaFrame {
                width: W,
                height: H,
                luma,
            })
            .collect();
        assert_eq!(
            detect_scenes(&bad_frames, &SceneConfig::default())
                .abstention
                .unwrap()
                .code,
            "frame_geometry_mismatch"
        );
    }

    #[test]
    fn evaluate_counts_fp_and_fn() {
        let pr = evaluate(&[10, 50, 90], &[11, 90, 130], 2);
        assert_eq!(
            (pr.true_positives, pr.false_positives, pr.false_negatives),
            (2, 1, 1)
        );
        assert!((pr.precision - 2.0 / 3.0).abs() < 1e-12);
        assert!((pr.recall - 2.0 / 3.0).abs() < 1e-12);
    }
}
