//! Algorithmic stereo reverb with RT60 derived from first principles, and
//! a Schroeder RT60 measurement to prove it. Stereo 48 kHz.
//!
//! Topology (Schroeder/Moorer family, independently implemented): eight
//! parallel damped feedback comb filters per channel feed four series
//! allpass diffusers; the right channel's delay lengths are offset by a
//! fixed spread so the two tails decorrelate. Comb and allpass lengths
//! are mutually prime-ish (scaled from the classic 44.1 kHz set) so modal
//! density is high and no single resonance dominates.
//!
//! RT60 is not a tuned "room size" knob: each comb's feedback gain is set
//! from the requested RT60 by `g = 10^(-3 * D / (fs * RT60))`, i.e. the
//! loop loses exactly 60 dB in RT60 seconds at frequencies where the
//! damping lowpass is transparent. `damping` moves the in-loop one-pole
//! lowpass down, so high frequencies decay faster than the nominal RT60
//! (as in real rooms); the broadband Schroeder decay measured in tests
//! tracks the requested RT60 and is reported, not assumed.
//!
//! `measure_rt60` implements the standard Schroeder backward-integration
//! energy decay curve with a T30 fit (-5..-35 dB, extrapolated x2). It is
//! validated in tests against synthetic exponential-decay noise of known
//! RT60 before it is trusted to judge the reverb itself.
//!
//! All delay lines are preallocated at construction; `process` performs
//! no heap allocation, no locking and no I/O. Denormals are flushed in
//! the feedback loops so a decaying tail cannot stall the audio thread.
//! This is an algorithmic room, not convolution with a measured impulse
//! response and not a physical certification of any real space.
#![forbid(unsafe_code)]

use crate::realtime::{AudioNode, ProcessCtx};
use douno_core::Result;

const FS: f64 = 48_000.;
// Classic mutually-prime delay lengths at 44.1 kHz, scaled to 48 kHz.
const COMB_44K: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS_44K: [usize; 4] = [556, 441, 341, 225];
const SPREAD_44K: usize = 23;
const ALLPASS_GAIN: f64 = 0.5;
const MAX_PRE_DELAY: usize = 9600; // 200 ms at 48 kHz

fn scaled(n: usize) -> usize {
    ((n as f64 * FS / 44_100.0).round() as usize).max(1)
}
fn err(m: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    m.into().into()
}
fn within(v: f64, lo: f64, hi: f64) -> bool {
    v.is_finite() && (lo..=hi).contains(&v)
}
fn flush(v: f64) -> f64 {
    if v.abs() < 1e-20 { 0.0 } else { v }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReverbParams {
    /// Nominal RT60 in seconds, 0.1..=12 (low-frequency decay; damping
    /// shortens the high-frequency decay).
    pub rt60_s: f64,
    /// In-loop high-frequency absorption, 0..=1. 0 = frequency-flat
    /// decay at the nominal RT60; 1 = dark, fast HF decay.
    pub damping: f64,
    /// Pre-delay before the wet path, 0..=200 ms. Also the declared
    /// latency of the node adapter.
    pub pre_delay_ms: f64,
    /// Dry gain 0..=1 (1 = unity).
    pub dry: f64,
    /// Wet gain 0..=1.
    pub wet: f64,
    /// Stereo width of the wet return, 0 (mono) ..= 1 (full decorrelation).
    pub width: f64,
}

impl Default for ReverbParams {
    fn default() -> Self {
        Self {
            rt60_s: 1.8,
            damping: 0.35,
            pre_delay_ms: 12.0,
            dry: 1.0,
            wet: 0.25,
            width: 1.0,
        }
    }
}

struct Comb {
    ring: Vec<f64>,
    pos: usize,
    feedback: f64,
    damp: f64,
    lp: f64,
}

impl Comb {
    fn new(delay: usize, rt60_s: f64, damping: f64) -> Self {
        // 60 dB of decay in rt60_s: each loop of `delay` samples must
        // multiply amplitude by 10^(-3 * delay / (fs * rt60)).
        let feedback = 10f64.powf(-3.0 * delay as f64 / (FS * rt60_s)).min(0.985);
        Self {
            ring: vec![0.0; delay],
            pos: 0,
            feedback,
            // Map 0..=1 onto the one-pole coefficient; keep some HF even
            // at maximum damping so the tail never turns to pure rumble.
            damp: damping * 0.72,
            lp: 0.0,
        }
    }
    #[inline]
    fn process(&mut self, input: f64) -> f64 {
        let out = self.ring[self.pos];
        self.lp = flush(out * (1.0 - self.damp) + self.lp * self.damp);
        self.ring[self.pos] = flush(input + self.lp * self.feedback);
        self.pos = (self.pos + 1) % self.ring.len();
        out
    }
}

struct Allpass {
    ring: Vec<f64>,
    pos: usize,
}

impl Allpass {
    fn new(delay: usize) -> Self {
        Self {
            ring: vec![0.0; delay],
            pos: 0,
        }
    }
    #[inline]
    fn process(&mut self, input: f64) -> f64 {
        let buffered = self.ring[self.pos];
        let out = buffered - input;
        self.ring[self.pos] = flush(input + buffered * ALLPASS_GAIN);
        self.pos = (self.pos + 1) % self.ring.len();
        out
    }
}

struct Channel {
    combs: Vec<Comb>,
    allpasses: Vec<Allpass>,
}

impl Channel {
    fn new(spread: usize, rt60_s: f64, damping: f64) -> Self {
        Self {
            combs: COMB_44K
                .iter()
                .map(|&d| Comb::new(scaled(d) + spread, rt60_s, damping))
                .collect(),
            allpasses: ALLPASS_44K
                .iter()
                .map(|&d| Allpass::new(scaled(d) + spread))
                .collect(),
        }
    }
    #[inline]
    fn process(&mut self, input: f64) -> f64 {
        let mut sum = 0.0;
        for comb in &mut self.combs {
            sum += comb.process(input);
        }
        // Mean of the parallel combs: keeps wet level roughly independent
        // of comb count; energy build-up is governed by RT60 alone.
        let mut v = sum / self.combs.len() as f64;
        for ap in &mut self.allpasses {
            v = ap.process(v);
        }
        v
    }
}

/// Stereo algorithmic reverb. In-place blocks of any size; block
/// partitioning does not change the output (per-frame state).
pub struct Reverb {
    params: ReverbParams,
    channels: [Channel; 2],
    pre_delay: Vec<[f64; 2]>,
    pre_pos: usize,
    pre_len: usize,
}

impl Reverb {
    pub fn new(params: ReverbParams) -> std::result::Result<Self, String> {
        if !within(params.rt60_s, 0.1, 12.)
            || !within(params.damping, 0., 1.)
            || !within(params.pre_delay_ms, 0., 200.)
            || !within(params.dry, 0., 1.)
            || !within(params.wet, 0., 1.)
            || !within(params.width, 0., 1.)
        {
            return Err("invalid reverb parameters".into());
        }
        let pre_len = (params.pre_delay_ms * FS / 1000.0).round() as usize;
        Ok(Self {
            params,
            channels: [
                Channel::new(0, params.rt60_s, params.damping),
                Channel::new(scaled(SPREAD_44K), params.rt60_s, params.damping),
            ],
            pre_delay: vec![[0.0; 2]; MAX_PRE_DELAY],
            pre_pos: 0,
            pre_len,
        })
    }

    pub fn params(&self) -> ReverbParams {
        self.params
    }
    /// Declared latency: the pre-delay (dry path is not delayed, so as an
    /// insert the node latency is 0; the wet onset is `pre_delay` late).
    pub fn pre_delay_samples(&self) -> usize {
        self.pre_len
    }
    /// Frames until the tail decays 60 dB after input stops.
    pub fn tail_samples(&self) -> usize {
        self.pre_len + (self.params.rt60_s * FS).ceil() as usize
    }

    pub fn process(&mut self, block: &mut [[f32; 2]]) -> std::result::Result<(), String> {
        if block
            .iter()
            .flatten()
            .any(|v| !v.is_finite() || v.abs() > 16.)
        {
            return Err("reverb PCM nonfinite or out of range".into());
        }
        let wet1 = self.params.wet * (0.5 + self.params.width / 2.0);
        let wet2 = self.params.wet * (0.5 - self.params.width / 2.0);
        for frame in block.iter_mut() {
            let input = [frame[0] as f64, frame[1] as f64];
            // Pre-delay ring (fixed capacity, read offset = pre_len).
            self.pre_delay[self.pre_pos] = input;
            let read = (self.pre_pos + MAX_PRE_DELAY - self.pre_len) % MAX_PRE_DELAY;
            let delayed = if self.pre_len == 0 {
                input
            } else {
                self.pre_delay[read]
            };
            self.pre_pos = (self.pre_pos + 1) % MAX_PRE_DELAY;
            // Each channel is excited by its own side; the spread lengths
            // decorrelate the tails even for mono input.
            let wet_l = self.channels[0].process(delayed[0]);
            let wet_r = self.channels[1].process(delayed[1]);
            frame[0] = (input[0] * self.params.dry + wet_l * wet1 + wet_r * wet2) as f32;
            frame[1] = (input[1] * self.params.dry + wet_r * wet1 + wet_l * wet2) as f32;
        }
        Ok(())
    }

    pub fn snapshot(&self) -> Vec<u64> {
        let mut out = Vec::new();
        out.push(self.pre_pos as u64);
        out.extend(self.pre_delay.iter().flatten().map(|v| v.to_bits()));
        for ch in &self.channels {
            for comb in &ch.combs {
                out.push(comb.pos as u64);
                out.push(comb.lp.to_bits());
                out.extend(comb.ring.iter().map(|v| v.to_bits()));
            }
            for ap in &ch.allpasses {
                out.push(ap.pos as u64);
                out.extend(ap.ring.iter().map(|v| v.to_bits()));
            }
        }
        out
    }

    pub fn restore(&mut self, state: &[u64]) -> Result<()> {
        if state.len() != self.snapshot_len() {
            return Err(err("Invalid reverb snapshot"));
        }
        if state[0] as usize >= MAX_PRE_DELAY {
            return Err(err("Invalid reverb pre-delay position"));
        }
        // Validate sample values by walking the layout (positions are
        // stored as small integers, not f64 bits, and are skipped).
        let mut idx = 1usize;
        let check = |idx: &mut usize, n: usize| -> Result<()> {
            for bits in &state[*idx..*idx + n] {
                let v = f64::from_bits(*bits);
                if !v.is_finite() || v.abs() > 1e6 {
                    return Err(err("Non-finite reverb snapshot"));
                }
            }
            *idx += n;
            Ok(())
        };
        check(&mut idx, 2 * MAX_PRE_DELAY)?;
        for ch in &self.channels {
            for comb in &ch.combs {
                idx += 1; // pos
                check(&mut idx, 1 + comb.ring.len())?;
            }
            for ap in &ch.allpasses {
                idx += 1; // pos
                check(&mut idx, ap.ring.len())?;
            }
        }
        // Apply.
        let mut at = 0usize;
        self.pre_pos = state[at] as usize;
        at += 1;
        for pair in self.pre_delay.iter_mut() {
            *pair = [f64::from_bits(state[at]), f64::from_bits(state[at + 1])];
            at += 2;
        }
        for ch in &mut self.channels {
            for comb in &mut ch.combs {
                comb.pos = (state[at] as usize) % comb.ring.len();
                at += 1;
                comb.lp = f64::from_bits(state[at]);
                at += 1;
                for v in comb.ring.iter_mut() {
                    *v = f64::from_bits(state[at]);
                    at += 1;
                }
            }
            for ap in &mut ch.allpasses {
                ap.pos = (state[at] as usize) % ap.ring.len();
                at += 1;
                for v in ap.ring.iter_mut() {
                    *v = f64::from_bits(state[at]);
                    at += 1;
                }
            }
        }
        Ok(())
    }

    fn snapshot_len(&self) -> usize {
        let mut n = 1 + 2 * MAX_PRE_DELAY;
        for ch in &self.channels {
            for comb in &ch.combs {
                n += 2 + comb.ring.len();
            }
            for ap in &ch.allpasses {
                n += 1 + ap.ring.len();
            }
        }
        n
    }
}

/// Adapter onto the realtime bus graph. Dry path has zero latency; the
/// declared tail is the RT60 decay so the graph keeps rendering the room
/// after the input stops. Non-finite samples are sanitised to 0 (the
/// graph contract has no error channel; the core API rejects them).
pub struct ReverbNode {
    reverb: Reverb,
}

impl ReverbNode {
    pub fn new(params: ReverbParams) -> std::result::Result<Self, String> {
        Ok(Self {
            reverb: Reverb::new(params)?,
        })
    }
}

impl AudioNode for ReverbNode {
    fn name(&self) -> &'static str {
        "reverb"
    }
    fn channels(&self) -> usize {
        2
    }
    fn latency_samples(&self) -> usize {
        0
    }
    fn tail_samples(&self) -> usize {
        self.reverb.tail_samples()
    }
    fn process(&mut self, block: &mut [f32], ctx: &ProcessCtx) {
        if ctx.channels != 2 {
            return;
        }
        for frame in block.chunks_exact_mut(2) {
            let mut f = [
                if frame[0].is_finite() {
                    frame[0].clamp(-16., 16.)
                } else {
                    0.
                },
                if frame[1].is_finite() {
                    frame[1].clamp(-16., 16.)
                } else {
                    0.
                },
            ];
            let _ = self.reverb.process(std::slice::from_mut(&mut f));
            frame[0] = f[0];
            frame[1] = f[1];
        }
    }
    fn snapshot(&self) -> Vec<u64> {
        self.reverb.snapshot()
    }
    fn restore(&mut self, state: &[u64]) -> Result<()> {
        self.reverb.restore(state)
    }
}

// ------------------------------------------------------------ RT60 measure

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rt60Report {
    /// Extrapolated RT60 (T30 x 2), seconds.
    pub rt60_s: f64,
    /// Measured -5..-35 dB decay time, seconds.
    pub t30_s: f64,
    /// Deepest decay the curve reached, negative dB.
    pub decay_range_db: f64,
}

/// Schroeder backward-integration RT60 measurement (T30) of a mono impulse
/// response. Returns `None` when the response does not decay at least
/// 35 dB within its length — an honest refusal instead of extrapolation
/// from noise floor.
pub fn measure_rt60(ir: &[f32], sample_rate: f64) -> Option<Rt60Report> {
    if ir.len() < 16 || !sample_rate.is_finite() || sample_rate <= 0.0 {
        return None;
    }
    if ir.iter().any(|v| !v.is_finite()) {
        return None;
    }
    // Energy decay curve: cumulative energy from the end.
    let mut edc = vec![0.0f64; ir.len()];
    let mut acc = 0.0;
    for i in (0..ir.len()).rev() {
        acc += (ir[i] as f64).powi(2);
        edc[i] = acc;
    }
    if acc <= 0.0 {
        return None;
    }
    let db_at = |i: usize| 10.0 * (edc[i] / acc).max(1e-30).log10();
    let crossing = |target_db: f64| -> Option<f64> {
        // First index where the curve falls to target_db, interpolated.
        let mut prev = db_at(0);
        for i in 1..ir.len() {
            let cur = db_at(i);
            if cur <= target_db {
                let frac = if prev > cur {
                    (prev - target_db) / (prev - cur)
                } else {
                    0.0
                };
                return Some((i as f64 - 1.0 + frac) / sample_rate);
            }
            prev = cur;
        }
        None
    };
    // Truncation guard: a response that has not decayed (e.g. constant
    // level cut off at the end) still crosses -35 dB in backward
    // integration purely because the integral runs out of samples.
    // Require the last tenth to already sit below -35 dB.
    if db_at(ir.len() * 9 / 10) > -35.0 {
        return None;
    }
    let t5 = crossing(-5.0)?;
    let t35 = crossing(-35.0)?;
    if t35 <= t5 {
        return None;
    }
    let t30 = t35 - t5;
    Some(Rt60Report {
        rt60_s: 2.0 * t30,
        t30_s: t30,
        decay_range_db: db_at(ir.len() - 1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn impulse_response(params: ReverbParams, seconds: f64) -> Vec<[f32; 2]> {
        let n = (seconds * FS) as usize;
        let mut x = vec![[0.0f32; 2]; n];
        x[0] = [1.0, 1.0];
        let mut rev = Reverb::new(params).unwrap();
        rev.process(&mut x).unwrap();
        x
    }

    fn channel(x: &[[f32; 2]], ch: usize) -> Vec<f32> {
        x.iter().map(|f| f[ch]).collect()
    }

    #[test]
    fn rt60_meter_matches_synthetic_oracle() {
        // Noise under an exact exponential envelope with known RT60:
        // amplitude 10^(-3 t / RT60) is -60 dB at t = RT60 by definition.
        for rt60 in [0.4, 1.0, 2.5] {
            let n = (FS * rt60 * 1.6) as usize;
            let mut seed = 0x9e37_79b9u32;
            let ir: Vec<f32> = (0..n)
                .map(|i| {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let noise = (seed >> 9) as f64 / (1 << 23) as f64 - 1.0;
                    let env = 10f64.powf(-3.0 * (i as f64 / FS) / rt60);
                    (noise * env) as f32
                })
                .collect();
            let m = measure_rt60(&ir, FS).expect("decay must be measurable");
            println!("medidor RT60 oraculo {rt60:.1}s: medido {:.3}s", m.rt60_s);
            assert!(
                (m.rt60_s / rt60 - 1.0).abs() < 0.06,
                "oracle RT60 {rt60}: measured {:.3}",
                m.rt60_s
            );
        }
        // No decay -> honest refusal.
        assert!(measure_rt60(&vec![0.5f32; 48000], FS).is_none());
        assert!(measure_rt60(&[], FS).is_none());
        assert!(measure_rt60(&[f32::NAN; 100], FS).is_none());
    }

    #[test]
    fn reverb_decay_tracks_requested_rt60() {
        // Damping 0: broadband decay must match the requested RT60 tightly
        // (the comb gains are derived from it). Damping > 0 absorbs HF in
        // the loop, so the broadband T30 legitimately shortens; bound it.
        for (rt60, damp, tol) in [
            (0.6, 0.0, 0.05),
            (1.8, 0.0, 0.05),
            (3.6, 0.0, 0.05),
            (1.8, 0.35, 0.25),
        ] {
            let params = ReverbParams {
                rt60_s: rt60,
                damping: damp,
                pre_delay_ms: 0.0,
                dry: 0.0,
                wet: 1.0,
                width: 1.0,
            };
            let ir = impulse_response(params, rt60 * 1.7);
            for ch in 0..2 {
                let m = measure_rt60(&channel(&ir, ch), FS)
                    .unwrap_or_else(|| panic!("RT60 {rt60} ch{ch}: no measurable decay"));
                println!(
                    "reverb RT60 pedido {rt60:.1}s ch{ch}: medido {:.3}s",
                    m.rt60_s
                );
                assert!(
                    (m.rt60_s / rt60 - 1.0).abs() < tol,
                    "requested RT60 {rt60} ch{ch}: measured {:.3}",
                    m.rt60_s
                );
            }
        }
    }

    #[test]
    fn damping_shortens_high_frequency_decay() {
        // Split the IR with a one-pole highpass (difference) as an HF
        // proxy: heavy damping must measurably shorten its decay while
        // the broadband RT60 stays in family.
        let base = ReverbParams {
            rt60_s: 2.4,
            damping: 0.0,
            pre_delay_ms: 0.0,
            dry: 0.0,
            wet: 1.0,
            width: 1.0,
        };
        let bright = impulse_response(base, 4.0);
        let dark = impulse_response(
            ReverbParams {
                damping: 0.9,
                ..base
            },
            4.0,
        );
        let hf = |x: &[[f32; 2]]| -> Vec<f32> {
            let c = channel(x, 0);
            c.windows(2).map(|w| w[1] - w[0]).collect()
        };
        let b = measure_rt60(&hf(&bright), FS).unwrap().rt60_s;
        let d = measure_rt60(&hf(&dark), FS).unwrap().rt60_s;
        assert!(d < b * 0.75, "HF RT60 bright {b:.2} dark {d:.2}");
    }

    #[test]
    fn wet_zero_is_bit_exact_and_invalid_rejected() {
        let src: Vec<[f32; 2]> = (0..4800)
            .map(|i| {
                let v = (i as f32 * 0.01).sin() * 0.5;
                [v, -v]
            })
            .collect();
        let mut x = src.clone();
        let mut rev = Reverb::new(ReverbParams {
            wet: 0.0,
            ..Default::default()
        })
        .unwrap();
        rev.process(&mut x).unwrap();
        assert_eq!(x, src);
        assert!(
            Reverb::new(ReverbParams {
                rt60_s: 0.01,
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            Reverb::new(ReverbParams {
                damping: 1.5,
                ..Default::default()
            })
            .is_err()
        );
        let mut bad = vec![[f32::INFINITY, 0.0]];
        assert!(rev.process(&mut bad).is_err());
        assert_eq!(bad[0][0], f32::INFINITY, "rejected block must be untouched");
    }

    #[test]
    fn tail_decays_below_minus_120db_and_stays_finite() {
        // Hot burst, then silence: output must decay to numerical zero
        // (denormal flush) and never blow up, even at maximum RT60.
        let mut rev = Reverb::new(ReverbParams {
            rt60_s: 12.0,
            damping: 0.0,
            wet: 1.0,
            dry: 0.0,
            ..Default::default()
        })
        .unwrap();
        let mut burst = vec![[1.0f32; 2]; 4800];
        rev.process(&mut burst).unwrap();
        assert!(
            burst
                .iter()
                .flatten()
                .all(|v| v.is_finite() && v.abs() < 16.)
        );
        // Decay to numerical zero at a moderate RT60: 6 s of silence is
        // 4 x RT60, i.e. beyond -240 dB of nominal decay.
        let mut rev = Reverb::new(ReverbParams {
            rt60_s: 1.5,
            damping: 0.0,
            wet: 1.0,
            dry: 0.0,
            ..Default::default()
        })
        .unwrap();
        // Noise burst (a DC burst would charge the combs' DC resonance,
        // which is not programme material).
        let mut seed = 0x2545_f491u32;
        let mut burst: Vec<[f32; 2]> = (0..4800)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let v = ((seed >> 9) as f32 / (1 << 23) as f32 - 1.0) * 0.9;
                [v, v]
            })
            .collect();
        rev.process(&mut burst).unwrap();
        let mut tail = vec![[0.0f32; 2]; 48000 * 6];
        rev.process(&mut tail).unwrap();
        let last = &tail[tail.len() - 48000..];
        let peak = last.iter().flatten().fold(0.0f32, |a, v| a.max(v.abs()));
        assert!(peak < 1e-6, "tail peak after 4xRT60: {peak:e}");
    }

    #[test]
    fn stereo_tails_decorrelate() {
        let params = ReverbParams {
            rt60_s: 1.8,
            damping: 0.3,
            pre_delay_ms: 0.0,
            dry: 0.0,
            wet: 1.0,
            width: 1.0,
        };
        let ir = impulse_response(params, 2.0);
        let (l, r) = (channel(&ir, 0), channel(&ir, 1));
        let skip = 4800; // past the sparse early reflections
        let (mut ll, mut rr, mut lr) = (0.0f64, 0.0f64, 0.0f64);
        for i in skip..l.len() {
            ll += (l[i] as f64).powi(2);
            rr += (r[i] as f64).powi(2);
            lr += l[i] as f64 * r[i] as f64;
        }
        let corr = lr / (ll * rr).sqrt();
        assert!(corr.abs() < 0.35, "L/R tail correlation {corr:.3}");
        // Width 0 must collapse the wet return to mono.
        let mono = impulse_response(
            ReverbParams {
                width: 0.0,
                ..params
            },
            0.5,
        );
        assert!(mono.iter().all(|f| f[0] == f[1]));
    }

    #[test]
    fn pre_delay_offsets_wet_onset() {
        let params = ReverbParams {
            pre_delay_ms: 50.0,
            dry: 0.0,
            wet: 1.0,
            ..Default::default()
        };
        let ir = impulse_response(params, 0.5);
        let onset = ir
            .iter()
            .position(|f| f[0].abs() > 1e-9 || f[1].abs() > 1e-9)
            .unwrap();
        // Wet cannot appear before the pre-delay; first comb return adds
        // at most the longest comb length after it.
        assert!(onset >= 2400, "wet onset at {onset}, pre-delay is 2400");
        assert!(onset < 2400 + 2000, "wet onset too late: {onset}");
    }

    #[test]
    fn block_partition_and_snapshot_are_bit_exact() {
        let src: Vec<[f32; 2]> = (0..20000)
            .map(|i| {
                let v = ((i as f64 * 0.11).sin() * 0.4) as f32;
                [v, v * 0.7]
            })
            .collect();
        let mut whole = src.clone();
        Reverb::new(ReverbParams::default())
            .unwrap()
            .process(&mut whole)
            .unwrap();

        let mut part = src.clone();
        let mut rev = Reverb::new(ReverbParams::default()).unwrap();
        let mut at = 0;
        for n in [1usize, 13, 512, 7, 4096] {
            rev.process(&mut part[at..at + n]).unwrap();
            at += n;
        }
        let snap = rev.snapshot();
        let mut restored = Reverb::new(ReverbParams::default()).unwrap();
        restored.restore(&snap).unwrap();
        restored.process(&mut part[at..]).unwrap();
        assert_eq!(whole, part);
        assert!(restored.restore(&[0; 8]).is_err());
    }
}
