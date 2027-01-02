//! Frame-exact time effects: freeze, reverse and rational-speed segments.
//!
//! Audit note (2026-12-28): `retime::Ramp` already integrates a piecewise-
//! linear *rate* curve analytically (rates -8..=8, so reverse and freeze
//! are representable as rates -1 and 0), but a rate ramp cannot express a
//! step: going from rate 1 to a freeze at an exact frame forces the rate to
//! decline linearly between keys, so the source position drifts instead of
//! holding the chosen frame, and segment boundaries are not frame-exact.
//!
//! This module is the segment primitive on top of that idea: an ordered,
//! serializable list of segments, each mapping output frames to source
//! frames with exact integer/rational arithmetic. It is deliberately
//! independent of the τ(t) proper-time map being built in parallel: a
//! `TimeMap` *is* a sampled τ — `source_time(frame)` gives the source-frame
//! coordinate τ for every output frame, and `tau_samples()` hands the whole
//! curve to whatever consumes τ(t) (retime sampling, transitions, audio
//! conform) without this module depending on that package's types. Removing
//! the map restores identity timing; nothing is baked into the media.

use crate::compositor::Pixel;
use douno_core::Result;
use serde::{Deserialize, Serialize};

/// One segment of output time. `frames` is always the output length.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeSegment {
    /// Play forward at 1x from `source_start`.
    Normal { source_start: i64, frames: u64 },
    /// Hold `source_frame` for `frames` output frames (freeze frame).
    Freeze { source_frame: i64, frames: u64 },
    /// Play backward: output frame 0 shows `source_start`, then
    /// `source_start - 1`, ... (reverse by segment).
    Reverse { source_start: i64, frames: u64 },
    /// Play at rational speed `num/den` (e.g. 1/2 slow motion, 2/1 fast)
    /// from `source_start`. Negative `num` plays backward at that speed.
    Speed {
        source_start: i64,
        frames: u64,
        num: i32,
        den: u32,
    },
}

impl TimeSegment {
    pub fn frames(&self) -> u64 {
        match *self {
            Self::Normal { frames, .. }
            | Self::Freeze { frames, .. }
            | Self::Reverse { frames, .. }
            | Self::Speed { frames, .. } => frames,
        }
    }

    /// Exact source-frame coordinate at segment-local output frame `f`
    /// (may be fractional only for `Speed`).
    fn source_at(&self, f: u64) -> f64 {
        match *self {
            Self::Normal { source_start, .. } => source_start as f64 + f as f64,
            Self::Freeze { source_frame, .. } => source_frame as f64,
            Self::Reverse { source_start, .. } => source_start as f64 - f as f64,
            Self::Speed {
                source_start,
                num,
                den,
                ..
            } => source_start as f64 + f as f64 * num as f64 / den as f64,
        }
    }

    fn source_range(&self) -> (f64, f64) {
        let last = self.frames().saturating_sub(1);
        let (a, b) = (self.source_at(0), self.source_at(last));
        (a.min(b), a.max(b))
    }

    fn valid(&self) -> bool {
        self.frames() > 0
            && match *self {
                Self::Speed { num, den, .. } => {
                    den > 0 && den <= 1000 && num != 0 && num.unsigned_abs() <= 8000
                }
                _ => true,
            }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeMap {
    pub segments: Vec<TimeSegment>,
}

impl TimeMap {
    pub fn valid(&self) -> bool {
        !self.segments.is_empty()
            && self.segments.len() <= 4096
            && self.segments.iter().all(|s| s.valid())
    }

    pub fn total_frames(&self) -> u64 {
        self.segments.iter().map(|s| s.frames()).sum()
    }

    /// Source-frame coordinate τ for an output frame. Exact integer for
    /// Normal/Freeze/Reverse; rational for Speed.
    pub fn source_time(&self, frame: u64) -> Result<f64> {
        if !self.valid() {
            return Err("invalid time map".into());
        }
        let mut rest = frame;
        for seg in &self.segments {
            if rest < seg.frames() {
                return Ok(seg.source_at(rest));
            }
            rest -= seg.frames();
        }
        Err("output frame outside time map".into())
    }

    /// The whole τ curve, one source-frame coordinate per output frame —
    /// the hand-off point for the τ(t) package / retime sampling.
    pub fn tau_samples(&self) -> Result<Vec<f64>> {
        (0..self.total_frames())
            .map(|f| self.source_time(f))
            .collect()
    }

    /// Nearest source frame to show (what a frame-exact renderer picks).
    pub fn source_frame_nearest(&self, frame: u64) -> Result<i64> {
        Ok(self.source_time(frame)?.round() as i64)
    }

    /// Validate every referenced source frame lies in `[0, source_frames)`.
    pub fn validate_source(&self, source_frames: i64) -> Result<()> {
        if !self.valid() || source_frames <= 0 {
            return Err("invalid time map or source length".into());
        }
        for seg in &self.segments {
            let (lo, hi) = seg.source_range();
            if lo < 0. || hi > (source_frames - 1) as f64 {
                return Err("time segment references frames outside the source".into());
            }
        }
        Ok(())
    }

    /// Freeze-frame constructor: play normally, hold one frame, continue.
    /// `at` is the source frame where the freeze begins; playback resumes
    /// from that same frame, so no source frame is skipped or repeated
    /// outside the hold itself.
    pub fn freeze_at(source_start: i64, at: i64, hold_frames: u64, tail_frames: u64) -> Self {
        let head = (at - source_start).max(0) as u64;
        Self {
            segments: vec![
                TimeSegment::Normal {
                    source_start,
                    frames: head.max(1),
                },
                TimeSegment::Freeze {
                    source_frame: at,
                    frames: hold_frames,
                },
                TimeSegment::Normal {
                    source_start: at,
                    frames: tail_frames,
                },
            ],
        }
    }

    /// Reverse constructor: play `frames` source frames backward from
    /// `source_end` (inclusive), the classic reverse-segment effect.
    pub fn reverse(source_end: i64, frames: u64) -> Self {
        Self {
            segments: vec![TimeSegment::Reverse {
                source_start: source_end,
                frames,
            }],
        }
    }
}

/// Frame blending for fractional source time (slow motion): linear mix of
/// two premultiplied frames. `frac` 0 = `a`, 1 = `b`, exact at both ends.
pub fn blend_frames(a: &[Pixel], b: &[Pixel], frac: f32) -> Result<Vec<Pixel>> {
    if a.len() != b.len() || !(0.0..=1.).contains(&frac) {
        return Err("invalid frame blend".into());
    }
    Ok(a.iter().zip(b).map(|(p, q)| p.mix(*q, frac)).collect())
}

/// Sample a frame sequence through a time map with frame blending:
/// output frame `f` shows the blend at τ(f) between its neighbouring
/// source frames. This is the pixel-level primitive; the timeline/τ
/// integration only has to supply source frames by index.
pub fn render_through<'a>(
    map: &TimeMap,
    source: impl Fn(i64) -> Result<&'a [Pixel]>,
) -> Result<Vec<Vec<Pixel>>> {
    let mut out = Vec::with_capacity(map.total_frames() as usize);
    for f in 0..map.total_frames() {
        let tau = map.source_time(f)?;
        let lo = tau.floor() as i64;
        let frac = (tau - lo as f64) as f32;
        if frac == 0. {
            out.push(source(lo)?.to_vec());
        } else {
            out.push(blend_frames(source(lo)?, source(lo + 1)?, frac)?);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freeze_is_frame_exact() {
        // Play 0..10, freeze frame 10 for 5, resume 10...
        let map = TimeMap::freeze_at(0, 10, 5, 4);
        assert_eq!(map.total_frames(), 10 + 5 + 4);
        let tau = map.tau_samples().unwrap();
        assert_eq!(
            tau,
            vec![
                0., 1., 2., 3., 4., 5., 6., 7., 8., 9., // head
                10., 10., 10., 10., 10., // freeze: exact hold, no drift
                10., 11., 12., 13., // resume
            ]
        );
        // A rate ramp cannot do this: rate 1 -> 0 between keys drifts.
        // (Documented in module header; the exact hold above is the proof.)
    }

    #[test]
    fn reverse_segment_exact() {
        let map = TimeMap {
            segments: vec![
                TimeSegment::Normal {
                    source_start: 0,
                    frames: 3,
                },
                TimeSegment::Reverse {
                    source_start: 10,
                    frames: 4,
                },
                TimeSegment::Normal {
                    source_start: 7,
                    frames: 2,
                },
            ],
        };
        assert_eq!(
            map.tau_samples().unwrap(),
            vec![0., 1., 2., 10., 9., 8., 7., 7., 8.]
        );
        assert_eq!(
            TimeMap::reverse(5, 6).tau_samples().unwrap(),
            vec![5., 4., 3., 2., 1., 0.]
        );
    }

    #[test]
    fn rational_speed_and_blend_exact() {
        let slow = TimeMap {
            segments: vec![TimeSegment::Speed {
                source_start: 0,
                frames: 5,
                num: 1,
                den: 2,
            }],
        };
        assert_eq!(slow.tau_samples().unwrap(), vec![0., 0.5, 1., 1.5, 2.]);
        let fast = TimeMap {
            segments: vec![TimeSegment::Speed {
                source_start: 0,
                frames: 3,
                num: 2,
                den: 1,
            }],
        };
        assert_eq!(fast.tau_samples().unwrap(), vec![0., 2., 4.]);
        // Blend endpoints and midpoint are exact in premultiplied space.
        let a = vec![Pixel::from_straight([1., 0., 0.], 1.)];
        let b = vec![Pixel::from_straight([0., 0., 1.], 1.)];
        assert_eq!(blend_frames(&a, &b, 0.).unwrap(), a);
        assert_eq!(blend_frames(&a, &b, 1.).unwrap(), b);
        assert_eq!(
            blend_frames(&a, &b, 0.5).unwrap()[0],
            Pixel {
                rgb: [0.5, 0., 0.5],
                a: 1.
            }
        );
        assert!(blend_frames(&a, &b, 1.5).is_err());
    }

    #[test]
    fn render_through_freeze_reverse_slow() {
        // Source frames are solid colours encoding their index.
        let source: Vec<Vec<Pixel>> = (0..8)
            .map(|i| vec![Pixel::from_straight([i as f32 / 7., 0., 0.], 1.)])
            .collect();
        let map = TimeMap {
            segments: vec![
                TimeSegment::Freeze {
                    source_frame: 3,
                    frames: 2,
                },
                TimeSegment::Reverse {
                    source_start: 5,
                    frames: 3,
                },
                TimeSegment::Speed {
                    source_start: 0,
                    frames: 3,
                    num: 1,
                    den: 2,
                },
            ],
        };
        map.validate_source(8).unwrap();
        let out = render_through(&map, |i| {
            source
                .get(i as usize)
                .map(|f| f.as_slice())
                .ok_or_else(|| "source frame missing".into())
        })
        .unwrap();
        let reds: Vec<f32> = out.iter().map(|f| f[0].rgb[0]).collect();
        // Freeze 3,3; reverse 5,4,3; slow 0, 0.5 (blend of 0 and 1), 1.
        let expect = [3., 3., 5., 4., 3., 0., 0.5, 1.].map(|i| i / 7.);
        for (got, want) in reds.iter().zip(expect) {
            assert!((got - want).abs() < 1e-6, "{got} vs {want}");
        }
        eprintln!("TIME tau={:?}", map.tau_samples().unwrap());
    }

    #[test]
    fn validation_and_serialization() {
        let map = TimeMap::freeze_at(0, 10, 5, 4);
        let json = serde_json::to_string(&map).unwrap();
        assert_eq!(serde_json::from_str::<TimeMap>(&json).unwrap(), map);
        assert!(map.validate_source(14).is_ok());
        assert!(map.validate_source(13).is_err()); // references frame 13
        assert!(TimeMap::reverse(3, 10).validate_source(100).is_err()); // goes below 0
        assert!(map.source_time(19).is_err());
        assert!(!TimeMap { segments: vec![] }.valid());
        assert!(!TimeMap {
            segments: vec![TimeSegment::Speed {
                source_start: 0,
                frames: 4,
                num: 0,
                den: 1
            }]
        }
        .valid());
    }
}
