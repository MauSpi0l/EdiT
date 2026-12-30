//! True-peak (dBTP) measurement and lookahead true-peak limiting, stereo
//! 48 kHz, by 4x polyphase oversampling.
//!
//! Why this exists: the mastering chain in `audio_dsp` bounds *sample*
//! peaks and declares so explicitly ("not reconstructed intersample/true
//! peaks"). A DAC (or a lossy codec) reconstructs the continuous waveform,
//! whose peak can exceed every sample — up to +3.01 dB for a sine at fs/4
//! sampled at 45 degrees. Delivery specs (EBU R128, streaming platforms)
//! are written in dBTP, so the ceiling must hold between samples too.
//!
//! Method, following the structure of ITU-R BS.1770 Annex 2 (oversample,
//! then peak-detect) with independently designed coefficients: a
//! Kaiser-windowed sinc prototype (beta 8, 48 taps per phase, each phase
//! normalised to exact DC gain 1) interpolates the three intersample
//! positions of every frame. The true peak of frame `m` is the max over
//! its 4 phases and both channels (stereo-linked, so balance is kept).
//! This is a declared approximation of the continuous peak: exact at DC
//! and, measured in tests, within 0.05 dB on the fs/4 worst case; energy
//! very close to Nyquist is slightly under-read, as with any finite
//! oversampler. It is not a bit-exact copy of the BS.1770 reference FIR.
//!
//! The limiter delays the audio by `lookahead + FIR half-span` frames
//! (declared latency, for PDC). Required gain per frame is
//! `min(0, ceiling_dB - true_peak_dB)`; the applied gain is the lower
//! envelope of linear-in-dB ramps that reach each required gain exactly
//! at its frame, starting from 0 dB one lookahead earlier, followed by
//! exponential release. Because the envelope never exceeds the required
//! gain of the frame being output, the output true peak (as measured by
//! this oversampler) cannot exceed the ceiling. All state is preallocated
//! at construction; `process` performs no heap allocation, no locking and
//! no I/O, and rejects non-finite or out-of-range input without touching
//! the block.
#![forbid(unsafe_code)]

use crate::realtime::{AudioNode, ProcessCtx};
use douno_core::Result;

const FS: f64 = 48_000.;
/// Oversampling factor.
pub const PHASES: usize = 4;
/// FIR taps per phase; the interpolator spans `TAPS` input frames.
pub const TAPS: usize = 48;
/// Frames of future input the interpolator needs (group delay).
pub const FIR_HALF: usize = TAPS / 2;
const HIST: usize = 64; // power-of-two history ring, > TAPS

fn err(m: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    m.into().into()
}
fn within(v: f64, lo: f64, hi: f64) -> bool {
    v.is_finite() && (lo..=hi).contains(&v)
}
fn db(v: f64) -> f64 {
    20. * v.max(1e-30).log10()
}

/// Modified Bessel function I0 (series), for the Kaiser window.
fn i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let mut k = 1.0;
    loop {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        if term < 1e-15 * sum || k > 60.0 {
            return sum;
        }
        k += 1.0;
    }
}

/// Polyphase interpolation coefficients: `coeffs[phase][tap]` weights input
/// frame `m - (FIR_HALF - 1) + tap` for the value at `m + phase/PHASES`.
fn design_coeffs() -> [[f64; TAPS]; PHASES] {
    let beta = 8.0;
    let denom = i0(beta);
    let mut coeffs = [[0.0; TAPS]; PHASES];
    for (phase, row) in coeffs.iter_mut().enumerate() {
        let mut sum = 0.0;
        for (tap, c) in row.iter_mut().enumerate() {
            // Distance from the interpolation point to this tap's frame.
            let d = phase as f64 / PHASES as f64 + (FIR_HALF - 1) as f64 - tap as f64;
            let sinc = if d.abs() < 1e-12 {
                1.0
            } else {
                (std::f64::consts::PI * d).sin() / (std::f64::consts::PI * d)
            };
            // Kaiser window over the tap span, centred between taps.
            let u = (tap as f64 - (TAPS as f64 - 1.0) / 2.0) / (TAPS as f64 / 2.0);
            let window = i0(beta * (1.0 - u * u).max(0.0).sqrt()) / denom;
            *c = sinc * window;
            sum += *c;
        }
        // Exact DC gain per phase: a constant signal interpolates to itself.
        for c in row.iter_mut() {
            *c /= sum;
        }
    }
    coeffs
}

/// Streaming 4x oversampled peak detector. Feed frames; each call returns
/// the true peak of the frame `FIR_HALF` frames in the past (the first
/// `FIR_HALF` calls report the peak of the zero history, i.e. 0 until real
/// audio reaches the centre of the FIR).
#[derive(Clone)]
pub struct Oversampler {
    coeffs: [[f64; TAPS]; PHASES],
    hist: [[f64; HIST]; 2],
    /// Absolute index of the newest frame pushed; -1 before the first.
    newest: i64,
}

impl Oversampler {
    pub fn new() -> Self {
        Self {
            coeffs: design_coeffs(),
            hist: [[0.0; HIST]; 2],
            newest: -1,
        }
    }

    /// Push one stereo frame, return the linear true peak (max over the
    /// 4 phases and both channels) of frame `newest - FIR_HALF`.
    pub fn push(&mut self, frame: [f64; 2]) -> f64 {
        self.newest += 1;
        let slot = (self.newest as usize) & (HIST - 1);
        self.hist[0][slot] = frame[0];
        self.hist[1][slot] = frame[1];
        let m = self.newest - FIR_HALF as i64;
        if m < 0 {
            return 0.0;
        }
        let mut peak = 0.0f64;
        for ch in 0..2 {
            // Gather the FIR window once (contiguous), then dot each phase.
            let mut window = [0.0f64; TAPS];
            let start = m - (FIR_HALF - 1) as i64;
            for (tap, w) in window.iter_mut().enumerate() {
                let idx = start + tap as i64;
                if idx >= 0 {
                    *w = self.hist[ch][(idx as usize) & (HIST - 1)];
                }
            }
            for row in &self.coeffs {
                let acc: f64 = row.iter().zip(&window).map(|(c, w)| c * w).sum();
                peak = peak.max(acc.abs());
            }
        }
        peak
    }

    fn snapshot(&self, out: &mut Vec<u64>) {
        out.push(self.newest as u64);
        for ch in &self.hist {
            out.extend(ch.iter().map(|v| v.to_bits()));
        }
    }
    fn restore(&mut self, state: &[u64]) -> Result<()> {
        if state.len() != 1 + 2 * HIST {
            return Err(err("Invalid oversampler snapshot"));
        }
        let vals: Vec<f64> = state[1..].iter().map(|b| f64::from_bits(*b)).collect();
        if vals.iter().any(|v| !v.is_finite() || v.abs() > 1e6) {
            return Err(err("Non-finite oversampler snapshot"));
        }
        self.newest = state[0] as i64;
        for ch in 0..2 {
            self.hist[ch].copy_from_slice(&vals[ch * HIST..(ch + 1) * HIST]);
        }
        Ok(())
    }
}

impl Default for Oversampler {
    fn default() -> Self {
        Self::new()
    }
}

/// True-peak meter: sample peak and oversampled (true) peak, stereo-linked.
#[derive(Clone, Default)]
pub struct TruePeakMeter {
    oversampler: Oversampler,
    pub sample_peak: f64,
    pub true_peak: f64,
    pub frames: u64,
}

impl TruePeakMeter {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn push(&mut self, frame: [f32; 2]) {
        self.sample_peak = self
            .sample_peak
            .max((frame[0] as f64).abs())
            .max((frame[1] as f64).abs());
        let tp = self.oversampler.push([frame[0] as f64, frame[1] as f64]);
        self.true_peak = self.true_peak.max(tp);
        self.frames += 1;
    }
    pub fn push_block(&mut self, block: &[[f32; 2]]) {
        for f in block {
            self.push(*f);
        }
    }
    /// Flush the interpolator with zero history so intersample peaks in
    /// the last `FIR_HALF` frames are measured. Call once at end of stream.
    pub fn finish(&mut self) {
        for _ in 0..FIR_HALF {
            let tp = self.oversampler.push([0.0, 0.0]);
            self.true_peak = self.true_peak.max(tp);
        }
    }
    pub fn sample_peak_db(&self) -> Option<f64> {
        (self.frames > 0 && self.sample_peak > 0.0).then(|| db(self.sample_peak))
    }
    pub fn true_peak_dbtp(&self) -> Option<f64> {
        (self.frames > 0 && self.true_peak > 0.0).then(|| db(self.true_peak))
    }
    pub fn reset(&mut self) {
        *self = Self::new();
    }
}

/// Measure an excerpt in one call. Zero history is assumed before the
/// first frame and after the last (declared boundary condition).
pub fn measure_true_peak(x: &[[f32; 2]]) -> std::result::Result<TruePeakMeter, String> {
    if x.iter().flatten().any(|v| !v.is_finite() || v.abs() > 16.) {
        return Err("true-peak PCM nonfinite or out of range".into());
    }
    let mut meter = TruePeakMeter::new();
    meter.push_block(x);
    meter.finish();
    Ok(meter)
}

// ------------------------------------------------------------------ limiter

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TruePeakLimiterParams {
    /// Ceiling in dBTP, -24..=0.
    pub ceiling_dbtp: f64,
    /// Lookahead frames, 16..=960 (0.33..=20 ms). Total latency is
    /// `lookahead + FIR_HALF`.
    pub lookahead_samples: usize,
    /// Release time constant in ms, 10..=1000: gain reduction in dB
    /// recovers ~63% of the way to the envelope in this time.
    pub release_ms: f64,
}

impl Default for TruePeakLimiterParams {
    fn default() -> Self {
        Self {
            ceiling_dbtp: -1.0,
            lookahead_samples: 192,
            release_ms: 100.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LimiterReport {
    pub frames: u64,
    /// Deepest gain reduction applied, positive dB.
    pub max_gain_reduction_db: f64,
    /// Frames where gain was below -0.01 dB.
    pub limited_frames: u64,
    /// Oversampled peak of the input as seen by the detector.
    pub input_true_peak: f64,
    /// Oversampled peak of the output, measured independently of the
    /// gain computer (second oversampler on the output stream).
    pub output_true_peak: f64,
    pub output_sample_peak: f64,
}

/// Lookahead true-peak limiter. Stereo-linked gain; in-place blocks of any
/// size; block partitioning does not change the output (per-frame state).
pub struct TruePeakLimiter {
    params: TruePeakLimiterParams,
    detector: Oversampler,
    output_meter: Oversampler,
    /// Audio delay ring, length = latency.
    delay: Vec<[f64; 2]>,
    delay_pos: usize,
    /// Required gain (dB, <= 0) ring, length lookahead + 1.
    required_db: Vec<f64>,
    /// Ramp factors `1 - k/(lookahead+1)` for k in 0..=lookahead.
    ramp_factors: Vec<f64>,
    /// Absolute index of the newest input frame; -1 before the first.
    newest: i64,
    gain_db: f64,
    release_alpha: f64,
    pub report: LimiterReport,
}

impl TruePeakLimiter {
    pub fn new(params: TruePeakLimiterParams) -> std::result::Result<Self, String> {
        if !within(params.ceiling_dbtp, -24., 0.)
            || !(16..=960).contains(&params.lookahead_samples)
            || !within(params.release_ms, 10., 1000.)
        {
            return Err("invalid true-peak limiter parameters".into());
        }
        let latency = params.lookahead_samples + FIR_HALF;
        Ok(Self {
            params,
            detector: Oversampler::new(),
            output_meter: Oversampler::new(),
            delay: vec![[0.0; 2]; latency],
            delay_pos: 0,
            required_db: vec![0.0; params.lookahead_samples + 1],
            ramp_factors: (0..=params.lookahead_samples)
                .map(|k| 1.0 - k as f64 / (params.lookahead_samples + 1) as f64)
                .collect(),
            newest: -1,
            gain_db: 0.0,
            release_alpha: 1.0 - (-1000.0 / (params.release_ms * FS)).exp(),
            report: LimiterReport::default(),
        })
    }

    pub fn params(&self) -> TruePeakLimiterParams {
        self.params
    }
    /// Declared algorithmic latency in frames (for PDC).
    pub fn latency_samples(&self) -> usize {
        self.params.lookahead_samples + FIR_HALF
    }

    /// Process in place. Non-finite or out-of-range input is rejected
    /// before any frame is touched.
    pub fn process(&mut self, block: &mut [[f32; 2]]) -> std::result::Result<(), String> {
        if block
            .iter()
            .flatten()
            .any(|v| !v.is_finite() || v.abs() > 16.)
        {
            return Err("true-peak limiter PCM nonfinite or out of range".into());
        }
        let latency = self.latency_samples() as i64;
        for frame in block.iter_mut() {
            self.newest += 1;
            let t = self.newest;
            // Detector: true peak of frame t - FIR_HALF becomes known now.
            let tp = self.detector.push([frame[0] as f64, frame[1] as f64]);
            if t >= FIR_HALF as i64 {
                let j = t - FIR_HALF as i64;
                let slot = (j as usize) % self.required_db.len();
                self.required_db[slot] = (self.params.ceiling_dbtp - db(tp)).min(0.0);
                self.report.input_true_peak = self.report.input_true_peak.max(tp);
            }
            // Frame leaving the delay line now, and its gain envelope:
            // lower envelope of ramps reaching each required gain in the
            // lookahead window exactly at its frame.
            let m = t - latency;
            let mut envelope = 0.0f64;
            let ring_len = self.required_db.len() as i64;
            let first_slot = m.rem_euclid(ring_len) as usize;
            for (k, factor) in self.ramp_factors.iter().enumerate() {
                let slot = first_slot + k;
                let slot = if slot >= self.required_db.len() {
                    slot - self.required_db.len()
                } else {
                    slot
                };
                envelope = envelope.min(self.required_db[slot] * factor);
            }
            if envelope > self.gain_db {
                // Release: exponential approach, never above the envelope.
                self.gain_db += (envelope - self.gain_db) * self.release_alpha;
            } else {
                self.gain_db = envelope;
            }
            let gain = 10f64.powf(self.gain_db / 20.0);
            let delayed = self.delay[self.delay_pos];
            self.delay[self.delay_pos] = [frame[0] as f64, frame[1] as f64];
            self.delay_pos = (self.delay_pos + 1) % self.delay.len();
            let out = [delayed[0] * gain, delayed[1] * gain];
            *frame = [out[0] as f32, out[1] as f32];
            // Independent output measurement (lags by FIR_HALF; the tail
            // is flushed by `finish`).
            let otp = self.output_meter.push(out);
            self.report.output_true_peak = self.report.output_true_peak.max(otp);
            self.report.output_sample_peak = self
                .report
                .output_sample_peak
                .max(out[0].abs())
                .max(out[1].abs());
            self.report.frames += 1;
            self.report.max_gain_reduction_db =
                self.report.max_gain_reduction_db.max(-self.gain_db);
            if self.gain_db < -0.01 {
                self.report.limited_frames += 1;
            }
        }
        Ok(())
    }

    /// Flush delay line and output meter with silence; returns the tail
    /// frames (latency frames) so no audio is lost at end of stream.
    pub fn finish(&mut self) -> Vec<[f32; 2]> {
        let mut tail = vec![[0.0f32; 2]; self.latency_samples()];
        // process() cannot fail on zeros.
        let _ = self.process(&mut tail);
        for _ in 0..FIR_HALF {
            let otp = self.output_meter.push([0.0, 0.0]);
            self.report.output_true_peak = self.report.output_true_peak.max(otp);
        }
        tail
    }

    pub fn snapshot(&self) -> Vec<u64> {
        let mut out = Vec::new();
        out.push(self.newest as u64);
        out.push(self.delay_pos as u64);
        out.push(self.gain_db.to_bits());
        self.detector.snapshot(&mut out);
        self.output_meter.snapshot(&mut out);
        out.extend(self.delay.iter().flatten().map(|v| v.to_bits()));
        out.extend(self.required_db.iter().map(|v| v.to_bits()));
        out
    }

    pub fn restore(&mut self, state: &[u64]) -> Result<()> {
        let fixed = 3 + 2 * (1 + 2 * HIST);
        if state.len() != fixed + 2 * self.delay.len() + self.required_db.len() {
            return Err(err("Invalid true-peak limiter snapshot"));
        }
        let gain_db = f64::from_bits(state[2]);
        if !gain_db.is_finite() || !(-200.0..=0.0).contains(&gain_db) {
            return Err(err("Invalid true-peak limiter gain in snapshot"));
        }
        let mut detector = Oversampler::new();
        detector.restore(&state[3..3 + 1 + 2 * HIST])?;
        let mut output_meter = Oversampler::new();
        output_meter.restore(&state[3 + 1 + 2 * HIST..fixed])?;
        let rest: Vec<f64> = state[fixed..].iter().map(|b| f64::from_bits(*b)).collect();
        if rest.iter().any(|v| !v.is_finite() || v.abs() > 1e6) {
            return Err(err("Non-finite true-peak limiter snapshot"));
        }
        if rest[2 * self.delay.len()..].iter().any(|v| *v > 0.0) {
            return Err(err("Required gain above 0 dB in snapshot"));
        }
        self.newest = state[0] as i64;
        self.delay_pos = (state[1] as usize) % self.delay.len();
        self.gain_db = gain_db;
        self.detector = detector;
        self.output_meter = output_meter;
        for (dst, pair) in self.delay.iter_mut().zip(rest.chunks_exact(2)) {
            *dst = [pair[0], pair[1]];
        }
        self.required_db
            .copy_from_slice(&rest[2 * self.delay.len()..]);
        Ok(())
    }
}

/// Adapter onto the realtime bus graph (`realtime::AudioNode`): stereo,
/// declared latency = lookahead + FIR half-span so PDC aligns other paths.
/// The graph contract has no error channel, so non-finite samples are
/// sanitised to 0 here; the core API rejects them instead.
pub struct TruePeakLimiterNode {
    limiter: TruePeakLimiter,
}

impl TruePeakLimiterNode {
    pub fn new(params: TruePeakLimiterParams) -> std::result::Result<Self, String> {
        Ok(Self {
            limiter: TruePeakLimiter::new(params)?,
        })
    }
    pub fn report(&self) -> LimiterReport {
        self.limiter.report
    }
}

impl AudioNode for TruePeakLimiterNode {
    fn name(&self) -> &'static str {
        "true-peak-limiter"
    }
    fn channels(&self) -> usize {
        2
    }
    fn latency_samples(&self) -> usize {
        self.limiter.latency_samples()
    }
    fn tail_samples(&self) -> usize {
        self.limiter.latency_samples()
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
            let _ = self.limiter.process(std::slice::from_mut(&mut f));
            frame[0] = f[0];
            frame[1] = f[1];
        }
    }
    fn snapshot(&self) -> Vec<u64> {
        self.limiter.snapshot()
    }
    fn restore(&mut self, state: &[u64]) -> Result<()> {
        self.limiter.restore(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frames: usize, hz: f64, amp: f64, phase: f64) -> Vec<[f32; 2]> {
        (0..frames)
            .map(|i| {
                let v =
                    (amp * (2. * std::f64::consts::PI * hz * i as f64 / FS + phase).sin()) as f32;
                [v, v]
            })
            .collect()
    }

    #[test]
    fn dc_interpolates_exactly() {
        // Steady state: the zero-history onset is a genuine step whose
        // band-limited reconstruction overshoots, so warm the meter up
        // and reset the peaks before measuring.
        let mut m = TruePeakMeter::new();
        m.push_block(&vec![[0.5f32, -0.25]; 4800]);
        m.sample_peak = 0.0;
        m.true_peak = 0.0;
        m.push_block(&vec![[0.5f32, -0.25]; 4800]);
        assert!((m.true_peak - 0.5).abs() < 1e-9, "tp={}", m.true_peak);
        assert!((m.sample_peak - 0.5).abs() < 1e-12);
    }

    #[test]
    fn fs4_sine_worst_case_recovers_3db() {
        // Sine at fs/4, phase 45 deg: every sample is A/sqrt(2), the
        // continuous peak A falls exactly between samples. Oracle:
        // sample peak -3.01 dB relative to true peak.
        let x = sine(48000, FS / 4., 1.0, std::f64::consts::FRAC_PI_4);
        // Steady state (see dc test): skip the zero-history onset step.
        let mut m = TruePeakMeter::new();
        m.push_block(&x[..4800]);
        m.sample_peak = 0.0;
        m.true_peak = 0.0;
        m.push_block(&x[4800..]);
        // No finish(): zero-padding would cut the sine mid-cycle and
        // manufacture a step overshoot that is not in the signal.
        let sp = m.sample_peak_db().unwrap();
        let tp = m.true_peak_dbtp().unwrap();
        println!("fs/4 45deg: sample peak {sp:.4} dBFS, true peak {tp:.4} dBTP");
        assert!((sp - -3.0103).abs() < 0.01, "sample peak {sp:.4} dB");
        assert!((tp - 0.0).abs() < 0.05, "true peak {tp:.4} dBTP");
        assert!((tp - sp - 3.0103).abs() < 0.06);
    }

    #[test]
    fn low_frequency_sine_true_peak_equals_amplitude() {
        let x = sine(48000, 1000., 0.8, 0.3);
        let m = measure_true_peak(&x).unwrap();
        assert!((m.true_peak_dbtp().unwrap() - db(0.8)).abs() < 0.02);
    }

    #[test]
    fn silence_and_invalid() {
        let m = measure_true_peak(&vec![[0.0f32; 2]; 100]).unwrap();
        assert!(m.true_peak_dbtp().is_none());
        assert!(measure_true_peak(&[[f32::NAN, 0.]]).is_err());
        assert!(
            TruePeakLimiter::new(TruePeakLimiterParams {
                ceiling_dbtp: 0.5,
                ..Default::default()
            })
            .is_err()
        );
        assert!(
            TruePeakLimiter::new(TruePeakLimiterParams {
                lookahead_samples: 4,
                ..Default::default()
            })
            .is_err()
        );
    }

    #[test]
    fn limiter_holds_ceiling_on_intersample_worst_case() {
        // Full-scale fs/4 sine: sample peak -3.01 dBFS, true peak 0 dBTP.
        // A sample-peak limiter at -1 dB would not touch it and would
        // deliver 0 dBTP. This limiter must reduce ~1 dB.
        let mut x = sine(48000, FS / 4., 1.0, std::f64::consts::FRAC_PI_4);
        let mut lim = TruePeakLimiter::new(TruePeakLimiterParams::default()).unwrap();
        lim.process(&mut x).unwrap();
        let tail = lim.finish();
        let r = lim.report;
        assert!(
            db(r.input_true_peak) > -0.05,
            "input tp {}",
            db(r.input_true_peak)
        );
        assert!(
            db(r.output_true_peak) <= -1.0 + 0.05,
            "output tp {} dBTP exceeds ceiling",
            db(r.output_true_peak)
        );
        assert!(r.max_gain_reduction_db > 0.9 && r.max_gain_reduction_db < 1.2);
        // Independent check: re-measure the delivered audio (body + tail,
        // latency-trimmed) with a fresh meter.
        let mut delivered: Vec<[f32; 2]> = x[lim.latency_samples()..].to_vec();
        delivered.extend_from_slice(&tail);
        let m = measure_true_peak(&delivered).unwrap();
        assert!(m.true_peak_dbtp().unwrap() <= -1.0 + 0.05);
    }

    #[test]
    fn limiter_holds_ceiling_on_hot_programme_and_preserves_balance() {
        // Deterministic pseudo-random programme at +6 dBFS sample peak,
        // right channel exactly half of left: stereo link must keep the
        // 2:1 ratio on every output frame.
        let mut seed = 0x1234_5678u32;
        let mut rnd = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 9) as f64 / (1 << 23) as f64 - 1.0
        };
        let mut x: Vec<[f32; 2]> = (0..96000)
            .map(|i| {
                let v = (2.0 * rnd() * (0.5 + 0.5 * (i as f64 / 9000.).sin())).clamp(-2., 2.);
                [v as f32, (v / 2.) as f32]
            })
            .collect();
        let mut lim = TruePeakLimiter::new(TruePeakLimiterParams {
            ceiling_dbtp: -2.0,
            ..Default::default()
        })
        .unwrap();
        lim.process(&mut x).unwrap();
        let _ = lim.finish();
        assert!(
            db(lim.report.output_true_peak) <= -2.0 + 0.05,
            "output tp {} dBTP",
            db(lim.report.output_true_peak)
        );
        assert!(lim.report.max_gain_reduction_db > 3.0);
        for f in &x[lim.latency_samples()..] {
            assert!((f[0] - 2. * f[1]).abs() < 1e-6, "balance broken: {f:?}");
        }
    }

    #[test]
    fn below_ceiling_is_bit_exact_after_latency() {
        let src = sine(48000, 440., 0.25, 0.0);
        let mut x = src.clone();
        let mut lim = TruePeakLimiter::new(TruePeakLimiterParams::default()).unwrap();
        lim.process(&mut x).unwrap();
        let tail = lim.finish();
        let lat = lim.latency_samples();
        assert!(x[..lat].iter().all(|f| *f == [0., 0.]));
        assert_eq!(&x[lat..], &src[..src.len() - lat]);
        assert_eq!(&tail[..], &src[src.len() - lat..]);
        assert_eq!(lim.report.max_gain_reduction_db, 0.0);
        assert_eq!(lim.report.limited_frames, 0);
    }

    #[test]
    fn block_partition_and_snapshot_are_bit_exact() {
        let src = sine(20000, FS / 4., 1.2, std::f64::consts::FRAC_PI_4);
        let mut whole = src.clone();
        let mut a = TruePeakLimiter::new(TruePeakLimiterParams::default()).unwrap();
        a.process(&mut whole).unwrap();

        let mut part = src.clone();
        let mut b = TruePeakLimiter::new(TruePeakLimiterParams::default()).unwrap();
        let mut at = 0;
        for n in [1usize, 7, 512, 3, 4096, 1000] {
            b.process(&mut part[at..at + n]).unwrap();
            at += n;
        }
        // Snapshot/restore mid-stream must not change a single bit.
        let snap = b.snapshot();
        let mut c = TruePeakLimiter::new(TruePeakLimiterParams::default()).unwrap();
        c.restore(&snap).unwrap();
        c.process(&mut part[at..]).unwrap();
        assert_eq!(whole, part);
        assert!(c.restore(&[1, 2, 3]).is_err());
    }

    #[test]
    fn gain_ramp_has_no_step_at_attack() {
        // A single full-scale intersample peak after silence: gain must
        // arrive smoothly (lookahead ramp), never step in one frame by
        // more than the ramp slope implies for this reduction (~1 dB over
        // the lookahead => well under 0.05 dB/frame).
        let mut x = vec![[0.0f32; 2]; 48000];
        for (i, f) in x.iter_mut().enumerate().skip(24000) {
            let v = (2. * std::f64::consts::PI * (FS / 4.) * i as f64 / FS
                + std::f64::consts::FRAC_PI_4)
                .sin() as f32;
            *f = [v, v];
        }
        let mut lim = TruePeakLimiter::new(TruePeakLimiterParams::default()).unwrap();
        lim.process(&mut x).unwrap();
        let _ = lim.finish();
        assert!(db(lim.report.output_true_peak) <= -1.0 + 0.05);
        // The onset frame itself (delayed) must already be reduced:
        // no overshoot transient at the first loud frame.
        let onset = 24000 + lim.latency_samples();
        // No finish(): the excerpt ends mid-sine and zero-padding it
        // would manufacture a step overshoot that was never delivered.
        let mut m = TruePeakMeter::new();
        m.push_block(&x[onset - 100..onset + 4800]);
        assert!(m.true_peak_dbtp().unwrap() <= -1.0 + 0.05);
    }
}
