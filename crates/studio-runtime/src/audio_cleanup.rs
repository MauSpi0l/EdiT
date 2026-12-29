//! One-click deterministic dialogue cleanup: a visible, ordered chain of
//! classical DSP stages over a bounded stereo excerpt. Every stage can be
//! switched off or retuned; the report states what ran and the loudness /
//! true-peak before and after. No models, no network: de-click, de-hum,
//! calibrated spectral noise reduction, de-esser, gate/EQ/compressor/
//! limiter, then linear normalization to a loudness target under a
//! true-peak ceiling.
use super::*;
use douno_audio_analysis::cleanup::{
    self, Declick, DeclickReport, Deesser, DeesserReport, Dehum, DeteccionRed, DetectorRed,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Cleanup {
    pub declick: Option<Declick>,
    pub dehum: Option<Dehum>,
    /// Spectral (Wiener) noise reduction depth. Requires a noise-only
    /// profile excerpt; without one the stage refuses instead of guessing.
    pub noise_reduction_db: Option<f64>,
    pub deesser: Option<Deesser>,
    /// Gate/expander, parametric EQ, compressor and limiter settings.
    pub dsp: audio_dsp::Settings,
    /// Final integrated loudness target; `None` skips normalization.
    pub target_lufs: Option<f64>,
    pub ceiling_dbtp: f64,
}

impl Default for Cleanup {
    fn default() -> Self {
        Self {
            declick: None,
            dehum: None,
            noise_reduction_db: None,
            deesser: None,
            dsp: audio_dsp::Settings::default(),
            target_lufs: None,
            ceiling_dbtp: -1.5,
        }
    }
}

impl Cleanup {
    /// The one-click dialogue preset. All values are ordinary parameters
    /// the user can inspect and change; nothing adapts behind the scenes.
    ///
    /// Default change (quinta ola): the de-hum stage is now `auto` — it
    /// measures 50 vs 60 Hz on the material and abstains (no notch) when
    /// there is no clear hum, instead of always notching 50 Hz. On 50 Hz
    /// material the detection still chooses 50 Hz. Payloads approved
    /// before this change carry no `auto` field and keep their exact
    /// semantics (fixed `mains_hz`); only newly created presets differ,
    /// and their payload/motivos declare it.
    pub fn dialogue() -> Self {
        let mut dsp = audio_dsp::Settings::dialogue_preset();
        dsp.dialogue.quiet_db = 10.;
        Self {
            declick: Some(Declick::default()),
            dehum: Some(Dehum { auto: true, ..Dehum::default() }),
            noise_reduction_db: Some(12.),
            deesser: Some(Deesser::default()),
            dsp,
            target_lufs: Some(-16.),
            ceiling_dbtp: -1.5,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CleanupReport {
    pub stages: Vec<String>,
    pub before: audio_loudness::Meter,
    pub after: audio_loudness::Meter,
    /// Measured 50/60 detection when the de-hum stage was `auto`.
    pub dehum: Option<DeteccionRed>,
    pub declick: Option<DeclickReport>,
    pub deesser: Option<DeesserReport>,
    pub normalization: Option<audio_loudness::Normalization>,
}

fn to_bytes(x: &[[f32; 2]]) -> Vec<u8> {
    x.iter().flat_map(|f| f.iter().flat_map(|v| v.to_le_bytes())).collect()
}
fn from_bytes(b: &[u8]) -> Vec<[f32; 2]> {
    b.chunks_exact(8)
        .map(|c| {
            [
                f32::from_le_bytes(c[..4].try_into().unwrap()),
                f32::from_le_bytes(c[4..].try_into().unwrap()),
            ]
        })
        .collect()
}

fn etapa_dehum(declarado: &Dehum, resuelto: Option<&Dehum>) -> String {
    match (declarado.auto, resuelto) {
        (true, Some(d)) => format!("dehum_auto_{}hz_x{}", d.mains_hz, d.harmonics),
        (true, None) => "dehum_auto_abstencion".to_string(),
        (false, Some(d)) => format!("dehum_{}hz_x{}", d.mains_hz, d.harmonics),
        (false, None) => "dehum_abstencion".to_string(),
    }
}

/// Clean one excerpt (at most 30 s stereo 48 kHz). `noise` is the optional
/// noise-only profile (0.25-10 s) required by the spectral stage. The input
/// is never modified; re-running with different parameters from the same
/// source is the undo path.
pub fn clean(
    x: &[[f32; 2]],
    noise: Option<&[[f32; 2]]>,
    p: &Cleanup,
    r: &Runner,
) -> Result<(Vec<[f32; 2]>, CleanupReport)> {
    if x.is_empty() || x.len() > cleanup::MAX_FRAMES {
        return Err(err("cleanup excerpt must be 1..=30 s of stereo PCM"));
    }
    if p.noise_reduction_db.is_some_and(|db| !(0.0..=24.).contains(&db)) {
        return Err(err("noise reduction must be 0..24 dB"));
    }
    let before = audio_loudness::measure(x, r)?;
    let mut y = x.to_vec();
    let mut stages = Vec::new();
    let mut declick_report = None;
    let mut deesser_report = None;
    if let Some(d) = &p.declick {
        r.check()?;
        declick_report = Some(cleanup::declick(&mut y, d)?);
        stages.push("declick".to_string());
    }
    let mut dehum_deteccion = None;
    if let Some(d) = &p.dehum {
        r.check()?;
        // `auto` se resuelve midiendo la fuente; la abstención no aplica
        // notch y queda declarada en stages + informe con su evidencia.
        let (resuelto, deteccion) = d.resolver(x)?;
        dehum_deteccion = deteccion;
        match resuelto {
            Some(d) => {
                cleanup::dehum(&mut y, &d)?;
                stages.push(etapa_dehum(p.dehum.as_ref().unwrap(), Some(&d)));
            }
            None => stages.push("dehum_auto_abstencion".to_string()),
        }
    }
    if let Some(db) = p.noise_reduction_db {
        r.check()?;
        let profile =
            noise.ok_or_else(|| err("spectral noise reduction needs a noise-only profile"))?;
        let mut out = Vec::with_capacity(y.len() * 8);
        let report = douno_audio_analysis::dialogue::restore(
            &to_bytes(&y)[..],
            &to_bytes(profile)[..],
            &mut out,
            io::sink(),
            douno_audio_analysis::dialogue::Settings { reduction_db: db as f32, echo: None },
            &|| r.check().is_err(),
        )?;
        if report.samples_per_channel != y.len() as u64 || out.len() != y.len() * 8 {
            return Err(err("spectral stage changed the excerpt length"));
        }
        y = from_bytes(&out);
        stages.push(format!("spectral_noise_reduction_{db}db"));
    }
    if let Some(d) = &p.deesser {
        r.check()?;
        deesser_report = Some(cleanup::deess(&mut y, d)?);
        stages.push("deesser".to_string());
    }
    if p.dsp.active() {
        r.check()?;
        let mut chain = audio_dsp::Chain::new(&p.dsp)?;
        let mut report = audio_dsp::Report::default();
        for frame in y.iter_mut() {
            let v = chain.process([frame[0] as f64, frame[1] as f64], &mut report, true)?;
            *frame = [v[0] as f32, v[1] as f32];
        }
        stages.push("gate_eq_compressor_limiter".to_string());
    }
    let mut normalization = None;
    if let Some(target) = p.target_lufs {
        r.check()?;
        let meter = audio_loudness::measure(&y, r)?;
        let (Some(integrated), Some(peak)) = (meter.integrated_lufs, meter.true_peak_dbtp)
        else {
            return Err(err("excerpt too quiet to normalize to a loudness target"));
        };
        let plan = audio_loudness::normalization_gain(integrated, peak, target, p.ceiling_dbtp)
            .ok_or_else(|| err("loudness target or true-peak ceiling out of range"))?;
        let gain = 10f64.powf(plan.gain_db / 20.) as f32;
        for frame in y.iter_mut() {
            frame[0] *= gain;
            frame[1] *= gain;
        }
        normalization = Some(plan);
        stages.push("normalize_lufs_true_peak".to_string());
    }
    let after = audio_loudness::measure(&y, r)?;
    Ok((
        y,
        CleanupReport {
            stages,
            before,
            after,
            dehum: dehum_deteccion,
            declick: declick_report,
            deesser: deesser_report,
            normalization,
        },
    ))
}

/// Report of a streaming cleanup run. `bounded_state_bytes` is the
/// measured peak of the pipeline's own buffers (delay lines, histograms,
/// spectral windows, meters, block scratch): it depends on the block
/// size and parameters, never on programme duration.
#[derive(Clone, Debug, Serialize)]
pub struct CleanupStreamReport {
    pub frames: u64,
    pub passes: usize,
    pub stages: Vec<String>,
    pub before: audio_loudness::Meter,
    pub after: audio_loudness::Meter,
    /// Measured 50/60 detection when the de-hum stage was `auto`.
    pub dehum: Option<DeteccionRed>,
    pub declick: Option<DeclickReport>,
    pub deesser: Option<DeesserReport>,
    pub normalization: Option<audio_loudness::Normalization>,
    pub declick_thresholds: Option<[f64; 2]>,
    pub declick_mantissa_bits: Option<u32>,
    pub bounded_state_bytes: usize,
}

/// Longest programme accepted by the streaming path (the sequence
/// timebase bound, 2 h at 48 kHz).
pub const MAX_STREAM_FRAMES: u64 = 48000 * 7200;
const MAX_BLOCK_FRAMES: usize = 1 << 20;

struct Pipeline {
    declicker: Option<cleanup::Declicker>,
    dehum: Option<cleanup::DehumStream>,
    spectral: Option<douno_audio_analysis::dialogue::RestoreStream>,
    deesser: Option<cleanup::DeesserStream>,
    dsp: Option<audio_dsp::Chain>,
    dsp_report: audio_dsp::Report,
    gain: f32,
}
impl Pipeline {
    fn new(
        p: &Cleanup,
        noise: Option<&[[f32; 2]]>,
        thresholds: Option<[f64; 2]>,
        gain: f32,
    ) -> Result<Self> {
        Ok(Self {
            declicker: match (&p.declick, thresholds) {
                (Some(d), Some(t)) => Some(cleanup::Declicker::new(d, t)?),
                _ => None,
            },
            dehum: p.dehum.as_ref().map(cleanup::DehumStream::new).transpose()?,
            spectral: match p.noise_reduction_db {
                Some(db) => {
                    let profile = noise
                        .ok_or_else(|| err("spectral noise reduction needs a noise-only profile"))?;
                    Some(douno_audio_analysis::dialogue::RestoreStream::new(
                        profile,
                        douno_audio_analysis::dialogue::Settings {
                            reduction_db: db as f32,
                            echo: None,
                        },
                    )?)
                }
                None => None,
            },
            deesser: p.deesser.as_ref().map(cleanup::DeesserStream::new).transpose()?,
            dsp: if p.dsp.active() {
                Some(audio_dsp::Chain::new(&p.dsp)?)
            } else {
                None
            },
            dsp_report: audio_dsp::Report::default(),
            gain,
        })
    }
    fn tail(&mut self, mut cur: Vec<[f32; 2]>, out: &mut Vec<[f32; 2]>) -> Result<()> {
        if let Some(d) = &mut self.deesser {
            d.process(&mut cur)?;
        }
        if let Some(chain) = &mut self.dsp {
            for frame in cur.iter_mut() {
                let v = chain.process([frame[0] as f64, frame[1] as f64], &mut self.dsp_report, true)?;
                *frame = [v[0] as f32, v[1] as f32];
            }
        }
        if self.gain != 1. {
            for frame in cur.iter_mut() {
                frame[0] *= self.gain;
                frame[1] *= self.gain;
            }
        }
        out.extend_from_slice(&cur);
        Ok(())
    }
    fn push(&mut self, input: &[[f32; 2]], out: &mut Vec<[f32; 2]>) -> Result<()> {
        let mut cur: Vec<[f32; 2]> = Vec::new();
        match &mut self.declicker {
            Some(d) => d.push(input, &mut cur)?,
            None => cur.extend_from_slice(input),
        }
        if let Some(d) = &mut self.dehum {
            d.process(&mut cur)?;
        }
        if let Some(s) = &mut self.spectral {
            let (mut next, mut removed) = (Vec::new(), Vec::new());
            s.push(&cur, &mut next, &mut removed)?;
            cur = next;
        }
        self.tail(cur, out)
    }
    fn finish(&mut self, out: &mut Vec<[f32; 2]>) -> Result<Option<DeclickReport>> {
        let mut cur: Vec<[f32; 2]> = Vec::new();
        let declick_report = match self.declicker.take() {
            Some(d) => Some(d.finish(&mut cur)),
            None => None,
        };
        if let Some(d) = &mut self.dehum {
            d.process(&mut cur)?;
        }
        if let Some(s) = self.spectral.take() {
            let (mut next, mut removed) = (Vec::new(), Vec::new());
            let mut stream = s;
            stream.push(&cur, &mut next, &mut removed)?;
            stream.finish(&mut next, &mut removed)?;
            cur = next;
        }
        self.tail(cur, out)?;
        Ok(declick_report)
    }
    fn state_bytes(&self) -> usize {
        self.declicker.as_ref().map_or(0, |d| d.state_bytes())
            + self.dehum.as_ref().map_or(0, |d| d.state_bytes())
            + self.spectral.as_ref().map_or(0, |s| s.state_bytes())
            + self.deesser.as_ref().map_or(0, |d| d.state_bytes())
            + std::mem::size_of::<Self>()
    }
}

/// Clean a programme of any length up to [`MAX_STREAM_FRAMES`] in blocks,
/// with memory bounded by block size and stage state, never duration.
///
/// `source` is a factory: it is called once per pass and must yield the
/// same frames each time (a file or generator that can be re-read).
/// Passes: de-click statistics (only when de-click is enabled), then a
/// processing pass; loudness normalization adds a second processing
/// pass that applies the measured gain, because the gain is a property
/// of the whole programme. The sink receives output only during the
/// final pass; if a later block fails validation the sink may already
/// hold a prefix, which the caller must discard.
///
/// Equivalence with the excerpt path [`clean`] on material that fits
/// both: de-hum, spectral reduction, de-esser and gate/EQ/compressor/
/// limiter are bit-exact for any block partitioning. De-click uses a
/// histogram estimate of the robust threshold (relative error below
/// 0.1 % at the reported mantissa bits; flagging can differ only for
/// residuals inside that band). Integrated loudness comes from the
/// streaming meter (error below 0.02 LU), so a normalization gain can
/// differ from the excerpt path by that much. The before/after report
/// is measured in streaming on every pass, so it covers the whole
/// programme however long it is.
pub fn clean_stream<F, I, S>(
    mut source: F,
    noise: Option<&[[f32; 2]]>,
    p: &Cleanup,
    r: &Runner,
    mut sink: S,
) -> Result<CleanupStreamReport>
where
    F: FnMut() -> Result<I>,
    I: Iterator<Item = Result<Vec<[f32; 2]>>>,
    S: FnMut(&[[f32; 2]]) -> Result<()>,
{
    if p.noise_reduction_db.is_some_and(|db| !(0.0..=24.).contains(&db)) {
        return Err(err("noise reduction must be 0..24 dB"));
    }
    if p.noise_reduction_db.is_some() && noise.is_none() {
        return Err(err("spectral noise reduction needs a noise-only profile"));
    }
    // De-hum `auto` se resuelve midiendo el programa en la primera pasada
    // (fusionada con la de estadísticas de de-click si la hay; si no, una
    // pasada de detección propia). Hasta resolver, la etapa va desactivada
    // en la copia de trabajo: transmitir sin resolver es error, no un 50 Hz
    // adivinado. La abstención deja la etapa fuera y se declara.
    let dehum_auto = p.dehum.as_ref().is_some_and(|d| d.auto);
    let mut p_resuelto = p.clone();
    if dehum_auto {
        p_resuelto.dehum = None;
    }
    let mut detector_red = dehum_auto.then(DetectorRed::new);
    let mut dehum_deteccion: Option<DeteccionRed> = None;
    // Validate stage parameters before consuming the source.
    let _ = Pipeline::new(&p_resuelto, noise, p.declick.as_ref().map(|_| [0., 0.]), 1.)?;
    let mut passes = 0usize;
    let mut bounded_state = 0usize;
    let mut max_block = 0usize;

    let mut check_block = |block: &Vec<[f32; 2]>| -> Result<()> {
        if block.len() > MAX_BLOCK_FRAMES {
            return Err(err("streaming block exceeds frame budget"));
        }
        max_block = max_block.max(block.len());
        Ok(())
    };

    // Pass 1 (de-click only): residual statistics + before meter.
    let mut thresholds = None;
    let mut mantissa_bits = None;
    let mut before = None;
    let mut expected_frames: Option<u64> = None;
    if let Some(d) = &p.declick {
        passes += 1;
        let mut stats = cleanup::DeclickStats::new(d)?;
        let mut meter = audio_loudness::StreamingMeter::new();
        let mut frames = 0u64;
        for block in source()? {
            r.check()?;
            let block = block?;
            check_block(&block)?;
            frames += block.len() as u64;
            if frames > MAX_STREAM_FRAMES {
                return Err(err("streaming programme exceeds 2 h bound"));
            }
            stats.feed(&block)?;
            meter.feed(&block)?;
            if let Some(detector) = &mut detector_red {
                detector.feed(&block)?;
            }
        }
        if frames == 0 {
            return Err(err("streaming programme is empty"));
        }
        bounded_state = bounded_state.max(
            stats.state_bytes()
                + meter.state_bytes()
                + detector_red.as_ref().map_or(0, DetectorRed::state_bytes),
        );
        let (t, bits, _bins) = stats.finish(d);
        thresholds = Some(t);
        mantissa_bits = Some(bits);
        before = Some(meter.finish());
        expected_frames = Some(frames);
    }

    if detector_red.is_some() && before.is_none() {
        passes += 1;
        let mut meter = audio_loudness::StreamingMeter::new();
        let mut frames = 0u64;
        for block in source()? {
            r.check()?;
            let block = block?;
            check_block(&block)?;
            frames += block.len() as u64;
            if frames > MAX_STREAM_FRAMES {
                return Err(err("streaming programme exceeds 2 h bound"));
            }
            meter.feed(&block)?;
            detector_red.as_mut().unwrap().feed(&block)?;
        }
        if frames == 0 {
            return Err(err("streaming programme is empty"));
        }
        bounded_state = bounded_state.max(
            meter.state_bytes() + detector_red.as_ref().map_or(0, DetectorRed::state_bytes),
        );
        before = Some(meter.finish());
        expected_frames = Some(frames);
    }
    if let Some(detector) = detector_red.take() {
        let deteccion = detector.finish();
        if let (Some(hz), Some(declarado)) = (deteccion.elegida, &p.dehum) {
            p_resuelto.dehum = Some(Dehum { mains_hz: hz, auto: false, ..*declarado });
        }
        dehum_deteccion = Some(deteccion);
    }

    let mut run_pass = |source: &mut F,
                        sink: &mut S,
                        gain: f32,
                        write: bool,
                        measure_before: bool|
     -> Result<(
        u64,
        Option<audio_loudness::Meter>,
        audio_loudness::Meter,
        Option<DeclickReport>,
        Option<DeesserReport>,
        usize,
    )> {
        let mut pipeline = Pipeline::new(&p_resuelto, noise, thresholds, gain)?;
        let mut before_meter = measure_before.then(audio_loudness::StreamingMeter::new);
        let mut after_meter = audio_loudness::StreamingMeter::new();
        let state = pipeline.state_bytes()
            + after_meter.state_bytes()
            + before_meter.as_ref().map_or(0, |m| m.state_bytes());
        let (mut frames_in, mut frames_out) = (0u64, 0u64);
        let mut out: Vec<[f32; 2]> = Vec::new();
        for block in source()? {
            r.check()?;
            let block = block?;
            check_block(&block)?;
            frames_in += block.len() as u64;
            if frames_in > MAX_STREAM_FRAMES {
                return Err(err("streaming programme exceeds 2 h bound"));
            }
            if let Some(m) = &mut before_meter {
                m.feed(&block)?;
            }
            out.clear();
            pipeline.push(&block, &mut out)?;
            frames_out += out.len() as u64;
            after_meter.feed(&out)?;
            if write && !out.is_empty() {
                sink(&out)?;
            }
        }
        out.clear();
        let declick_report = pipeline.finish(&mut out)?;
        frames_out += out.len() as u64;
        after_meter.feed(&out)?;
        if write && !out.is_empty() {
            sink(&out)?;
        }
        if frames_in == 0 {
            return Err(err("streaming programme is empty"));
        }
        if frames_out != frames_in {
            return Err(err("streaming pipeline changed the programme length"));
        }
        let deesser_report = pipeline.deesser.as_ref().map(|d| d.report);
        Ok((
            frames_in,
            before_meter.map(|m| m.finish()),
            after_meter.finish(),
            declick_report,
            deesser_report,
            state,
        ))
    };

    passes += 1;
    let (frames, before_pass, processed, mut declick_report, mut deesser_report, state) =
        run_pass(&mut source, &mut sink, 1., p.target_lufs.is_none(), before.is_none())?;
    bounded_state = bounded_state.max(state);
    if expected_frames.is_some_and(|n| n != frames) {
        return Err(err("streaming source changed between passes"));
    }
    if before.is_none() {
        before = before_pass;
    }
    let (after, normalization) = if let Some(target) = p.target_lufs {
        let (Some(integrated), Some(peak)) =
            (processed.integrated_lufs, processed.true_peak_dbtp)
        else {
            return Err(err("programme too quiet to normalize to a loudness target"));
        };
        let plan = audio_loudness::normalization_gain(integrated, peak, target, p.ceiling_dbtp)
            .ok_or_else(|| err("loudness target or true-peak ceiling out of range"))?;
        let gain = 10f64.powf(plan.gain_db / 20.) as f32;
        passes += 1;
        let (frames2, _, after, declick2, deesser2, state) =
            run_pass(&mut source, &mut sink, gain, true, false)?;
        bounded_state = bounded_state.max(state);
        if frames2 != frames {
            return Err(err("streaming source changed between passes"));
        }
        declick_report = declick2;
        deesser_report = deesser2;
        (after, Some(plan))
    } else {
        (processed, None)
    };

    let mut stages = Vec::new();
    if p.declick.is_some() {
        stages.push("declick".to_string());
    }
    if let Some(d) = &p.dehum {
        stages.push(etapa_dehum(d, p_resuelto.dehum.as_ref()));
    }
    if let Some(db) = p.noise_reduction_db {
        stages.push(format!("spectral_noise_reduction_{db}db"));
    }
    if p.deesser.is_some() {
        stages.push("deesser".to_string());
    }
    if p.dsp.active() {
        stages.push("gate_eq_compressor_limiter".to_string());
    }
    if normalization.is_some() {
        stages.push("normalize_lufs_true_peak".to_string());
    }
    Ok(CleanupStreamReport {
        frames,
        passes,
        stages,
        before: before.expect("before meter measured in some pass"),
        after,
        dehum: dehum_deteccion,
        declick: declick_report,
        deesser: deesser_report,
        normalization,
        declick_thresholds: thresholds,
        declick_mantissa_bits: mantissa_bits,
        bounded_state_bytes: bounded_state + max_block * 8 * 3,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn noise(n: usize, seed: u32, amp: f64) -> Vec<f64> {
        let mut s = seed.max(1);
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                (s as f64 / u32::MAX as f64 * 2. - 1.) * amp
            })
            .collect()
    }
    fn snr_db(clean: &[[f32; 2]], x: &[[f32; 2]]) -> f64 {
        let (mut signal, mut error) = (0f64, 0f64);
        for (a, b) in clean.iter().zip(x) {
            for ch in 0..2 {
                signal += (a[ch] as f64).powi(2);
                error += ((b[ch] - a[ch]) as f64).powi(2);
            }
        }
        10. * (signal / error.max(1e-18)).log10()
    }
    #[test]
    fn cleanup_chain_improves_snr_and_lands_on_target() {
        let n = 4 * 48000;
        let mut clean = vec![[0f32; 2]; n];
        for (i, f) in clean.iter_mut().enumerate() {
            let t = i as f64 / 48000.;
            let phase = t % 1.0;
            let v = if phase < 0.55 {
                (1..=12)
                    .map(|k| 0.16 / k as f64 * (2. * std::f64::consts::PI * 180. * k as f64 * t).sin())
                    .sum::<f64>()
            } else if phase < 0.7 {
                0.22 * (2. * std::f64::consts::PI * 7600. * t).sin()
                    + 0.14 * (2. * std::f64::consts::PI * 8900. * t).sin()
            } else {
                0.
            };
            *f = [v as f32, v as f32];
        }
        let hiss = noise(n, 12345, 0.045);
        let mut damaged = clean.clone();
        for (i, f) in damaged.iter_mut().enumerate() {
            let t = i as f64 / 48000.;
            let hum: f64 =
                (1..=4).map(|k| 0.03 * (2. * std::f64::consts::PI * 50. * k as f64 * t).sin()).sum();
            let v = f[0] as f64 + hiss[i] + hum;
            *f = [v as f32, v as f32];
        }
        for at in [20000usize, 90000, 150000] {
            damaged[at] = [damaged[at][0] + 0.9, damaged[at][1] + 0.9];
        }
        let profile: Vec<[f32; 2]> =
            noise(48000, 777, 0.045).into_iter().map(|v| [v as f32, v as f32]).collect();
        let r = Runner::default();
        let snr_before = snr_db(&clean, &damaged);
        // Restoration stages only (de-click + de-hum + spectral NR): this is
        // the configuration whose job is recovering the clean signal, so
        // sample-wise SNR against the known clean reference is the metric.
        let restore_only = Cleanup {
            declick: Some(Declick::default()),
            dehum: Some(Dehum::default()),
            noise_reduction_db: Some(12.),
            ..Cleanup::default()
        };
        let (restored, restore_report) =
            super::clean(&damaged, Some(&profile), &restore_only, &r).unwrap();
        let snr_restored = snr_db(&clean, &restored);
        println!(
            "restoration SNR {snr_before:.2} -> {snr_restored:.2} dB; stages {:?}",
            restore_report.stages
        );
        assert!(
            snr_restored > snr_before + 3.,
            "SNR {snr_before:.2} -> {snr_restored:.2} dB"
        );
        // Full one-click preset additionally de-esses, gates, EQs and
        // compresses by design, so it is judged on delivery metrics:
        // loudness on target, true peak under ceiling, stages reported.
        let (out, report) = super::clean(&damaged, Some(&profile), &Cleanup::dialogue(), &r).unwrap();
        println!(
            "cleanup LUFS {:?} -> {:?}; TP {:?} -> {:?}; stages {:?}",
            report.before.integrated_lufs,
            report.after.integrated_lufs,
            report.before.true_peak_dbtp,
            report.after.true_peak_dbtp,
            report.stages
        );
        assert!(report.declick.unwrap().repaired_runs >= 3);
        assert!(report.deesser.unwrap().max_reduction_db > 3.);
        let lufs = report.after.integrated_lufs.unwrap();
        assert!((lufs + 16.).abs() < 0.3, "final {lufs} LUFS");
        assert!(report.after.true_peak_dbtp.unwrap() <= -1.45);
        assert_eq!(out.len(), n);
    }
    #[test]
    fn cleanup_bypass_is_exact_and_missing_profile_refuses() {
        let r = Runner::default();
        let x: Vec<[f32; 2]> = (0..48000)
            .map(|i| {
                let v = (0.2 * (2. * std::f64::consts::PI * 440. * i as f64 / 48000.).sin()) as f32;
                [v, -v]
            })
            .collect();
        let (out, report) = super::clean(&x, None, &Cleanup::default(), &r).unwrap();
        assert_eq!(out, x);
        assert!(report.stages.is_empty() && report.normalization.is_none());
        let mut p = Cleanup::default();
        p.noise_reduction_db = Some(12.);
        assert!(super::clean(&x, None, &p, &r).is_err());
        p.noise_reduction_db = None;
        p.target_lufs = Some(-16.);
        assert!(super::clean(&vec![[0.; 2]; 48000], None, &p, &r).is_err());
        let json = serde_json::to_value(Cleanup::dialogue()).unwrap();
        assert_eq!(json["target_lufs"], -16.);
        assert_eq!(json["ceiling_dbtp"], -1.5);
        assert_eq!(json["dehum"]["mains_hz"], 50.);
    }    fn synthetic(seconds: usize) -> (Vec<[f32; 2]>, Vec<[f32; 2]>, Vec<[f32; 2]>) {
        let n = seconds * 48000;
        let mut clean = vec![[0f32; 2]; n];
        for (i, f) in clean.iter_mut().enumerate() {
            let t = i as f64 / 48000.;
            let phase = t % 1.0;
            let v = if phase < 0.55 {
                (1..=12)
                    .map(|k| 0.16 / k as f64 * (2. * std::f64::consts::PI * 180. * k as f64 * t).sin())
                    .sum::<f64>()
            } else if phase < 0.7 {
                0.22 * (2. * std::f64::consts::PI * 7600. * t).sin()
                    + 0.14 * (2. * std::f64::consts::PI * 8900. * t).sin()
            } else {
                0.
            };
            *f = [v as f32, v as f32];
        }
        let hiss = noise(n, 12345, 0.045);
        let mut damaged = clean.clone();
        for (i, f) in damaged.iter_mut().enumerate() {
            let t = i as f64 / 48000.;
            let hum: f64 =
                (1..=4).map(|k| 0.03 * (2. * std::f64::consts::PI * 50. * k as f64 * t).sin()).sum();
            let v = f[0] as f64 + hiss[i] + hum;
            *f = [v as f32, v as f32];
        }
        for at in [20000usize, 90000, 150000] {
            if at < n {
                damaged[at] = [damaged[at][0] + 0.9, damaged[at][1] + 0.9];
            }
        }
        let profile: Vec<[f32; 2]> =
            noise(48000, 777, 0.045).into_iter().map(|v| [v as f32, v as f32]).collect();
        (clean, damaged, profile)
    }
    fn stream_collect(
        x: &[[f32; 2]],
        chunk: usize,
        profile: Option<&[[f32; 2]]>,
        p: &Cleanup,
    ) -> Result<(Vec<[f32; 2]>, CleanupStreamReport)> {
        let r = Runner::default();
        let mut out: Vec<[f32; 2]> = Vec::new();
        let report = clean_stream(
            || {
                Ok(x.chunks(chunk)
                    .map(|c| Ok(c.to_vec()))
                    .collect::<Vec<_>>()
                    .into_iter())
            },
            profile,
            p,
            &r,
            |block| {
                out.extend_from_slice(block);
                Ok(())
            },
        )?;
        Ok((out, report))
    }
    #[test]
    fn clean_stream_equivalence_with_excerpt() {
        let (_clean, damaged, profile) = synthetic(8);
        let r = Runner::default();
        // Without de-click and normalization every stage is bit-exact.
        let mut no_declick = Cleanup::dialogue();
        no_declick.declick = None;
        no_declick.target_lufs = None;
        let (whole, _) = super::clean(&damaged, Some(&profile), &no_declick, &r).unwrap();
        for chunk in [512usize, 4093, 48000] {
            let (out, report) =
                stream_collect(&damaged, chunk, Some(&profile), &no_declick).unwrap();
            assert_eq!(out, whole, "chunk {chunk}");
            assert_eq!(report.frames, damaged.len() as u64);
            // De-hum auto del preset: pasada de detección 50/60 + procesado
            // (sin de-click no hay pasada de estadísticas donde fusionarla).
            assert_eq!(report.passes, 2);
            assert_eq!(report.dehum.as_ref().unwrap().elegida, Some(50.));
        }
        // Full preset: de-click threshold estimate + streaming loudness
        // gain are the only declared approximations.
        let (whole, whole_report) =
            super::clean(&damaged, Some(&profile), &Cleanup::dialogue(), &r).unwrap();
        let (out, report) =
            stream_collect(&damaged, 4093, Some(&profile), &Cleanup::dialogue()).unwrap();
        let max_diff = out
            .iter()
            .zip(&whole)
            .flat_map(|(a, b)| [(a[0] - b[0]).abs(), (a[1] - b[1]).abs()])
            .fold(0f32, f32::max);
        println!(
            "clean_stream full preset max_diff {max_diff:.3e}; LUFS {:?} vs {:?}; TP {:?} vs {:?}; thresholds {:?} bits {:?}; state {}",
            report.after.integrated_lufs,
            whole_report.after.integrated_lufs,
            report.after.true_peak_dbtp,
            whole_report.after.true_peak_dbtp,
            report.declick_thresholds,
            report.declick_mantissa_bits,
            report.bounded_state_bytes
        );
        assert_eq!(report.passes, 3);
        assert!(max_diff <= 0.01, "max diff {max_diff}");
        assert!(
            (report.after.integrated_lufs.unwrap()
                - whole_report.after.integrated_lufs.unwrap())
            .abs()
                < 0.05
        );
        assert!(
            (report.before.integrated_lufs.unwrap()
                - whole_report.before.integrated_lufs.unwrap())
            .abs()
                < 0.02
        );
        assert!(report.after.true_peak_dbtp.unwrap() <= -1.45);
        assert_eq!(report.declick.unwrap().repaired_runs, whole_report.declick.unwrap().repaired_runs);
    }
    #[test]
    fn clean_stream_120_seconds_bounded() {
        // Generated block by block from the sample index: neither the
        // test nor the pipeline ever holds the programme.
        fn frame_at(i: u64) -> ([f32; 2], [f32; 2]) {
            // One-second clean/hum table: the pattern is periodic, so
            // regenerating 120 s per pass stays cheap.
            static TABLE: std::sync::OnceLock<Vec<(f64, f64)>> = std::sync::OnceLock::new();
            let table = TABLE.get_or_init(|| {
                (0..48000)
                    .map(|j| {
                        let t = j as f64 / 48000.;
                        let phase = t % 1.0;
                        let v = if phase < 0.55 {
                            (1..=12)
                                .map(|k| {
                                    0.16 / k as f64
                                        * (2. * std::f64::consts::PI * 180. * k as f64 * t).sin()
                                })
                                .sum::<f64>()
                        } else if phase < 0.7 {
                            0.22 * (2. * std::f64::consts::PI * 7600. * t).sin()
                                + 0.14 * (2. * std::f64::consts::PI * 8900. * t).sin()
                        } else {
                            0.
                        };
                        let hum: f64 = (1..=4)
                            .map(|k| 0.03 * (2. * std::f64::consts::PI * 50. * k as f64 * t).sin())
                            .sum();
                        (v, hum)
                    })
                    .collect()
            });
            let (v, hum) = table[(i % 48000) as usize];
            let mut z = i.wrapping_add(0x9E3779B97F4A7C15);
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
            let hiss = ((z ^ (z >> 31)) as f64 / u64::MAX as f64 * 2. - 1.) * 0.045;
            let mut damaged = v + hiss + hum;
            if i % (17 * 48000) == 20000 {
                damaged += 0.9;
            }
            ([v as f32, v as f32], [damaged as f32, damaged as f32])
        }
        let total: u64 = 120 * 48000;
        let profile: Vec<[f32; 2]> =
            noise(48000, 777, 0.045).into_iter().map(|v| [v as f32, v as f32]).collect();
        // SNR before, streamed.
        let (mut signal, mut error) = (0f64, 0f64);
        for i in 0..total {
            let (c, d) = frame_at(i);
            signal += (c[0] as f64).powi(2);
            error += ((d[0] - c[0]) as f64).powi(2);
        }
        let snr_before = 10. * (signal / error).log10();
        let r = Runner::default();
        let (mut at, mut signal_out, mut error_out) = (0u64, 0f64, 0f64);
        let report = clean_stream(
            || {
                Ok((0..total).step_by(48000).map(move |start| {
                    Ok((start..(start + 48000).min(total))
                        .map(|i| frame_at(i).1)
                        .collect::<Vec<_>>())
                }))
            },
            Some(&profile),
            &Cleanup::dialogue(),
            &r,
            |block| {
                for f in block {
                    let (c, _) = frame_at(at);
                    signal_out += (c[0] as f64).powi(2);
                    error_out += ((f[0] - c[0]) as f64).powi(2);
                    at += 1;
                }
                Ok(())
            },
        )
        .unwrap();
        // The preset de-esses/EQs/compresses by design, so SNR against
        // the clean reference is judged on the restoration configuration
        // in the excerpt tests; here the delivery metrics and bounds are
        // what must hold at 120 s. The raw error energy is still printed.
        println!(
            "120s stream: frames {} passes {} LUFS {:?} -> {:?} TP {:?} -> {:?} state {} bytes; SNR before {snr_before:.2} dB, preset error/signal {:.2} dB",
            report.frames,
            report.passes,
            report.before.integrated_lufs,
            report.after.integrated_lufs,
            report.before.true_peak_dbtp,
            report.after.true_peak_dbtp,
            report.bounded_state_bytes,
            10. * (signal_out / error_out.max(1e-18)).log10()
        );
        assert_eq!(report.frames, total);
        assert_eq!(at, total);
        assert_eq!(report.passes, 3);
        assert!((report.after.integrated_lufs.unwrap() + 16.).abs() < 0.3);
        assert!(report.after.true_peak_dbtp.unwrap() <= -1.45);
        assert!(report.declick.unwrap().repaired_runs >= 7);
        assert!(
            report.bounded_state_bytes < 8 * 1024 * 1024,
            "state {}",
            report.bounded_state_bytes
        );
        // Restoration-only configuration at 120 s: SNR must improve.
        let restore_only = Cleanup {
            declick: Some(Declick::default()),
            dehum: Some(Dehum::default()),
            noise_reduction_db: Some(12.),
            ..Cleanup::default()
        };
        let (mut at, mut signal_out, mut error_out) = (0u64, 0f64, 0f64);
        let report = clean_stream(
            || {
                Ok((0..total).step_by(48000).map(move |start| {
                    Ok((start..(start + 48000).min(total))
                        .map(|i| frame_at(i).1)
                        .collect::<Vec<_>>())
                }))
            },
            Some(&profile),
            &restore_only,
            &r,
            |block| {
                for f in block {
                    let (c, _) = frame_at(at);
                    signal_out += (c[0] as f64).powi(2);
                    error_out += ((f[0] - c[0]) as f64).powi(2);
                    at += 1;
                }
                Ok(())
            },
        )
        .unwrap();
        let snr_after = 10. * (signal_out / error_out.max(1e-18)).log10();
        println!("120s restoration SNR {snr_before:.2} -> {snr_after:.2} dB; state {}", report.bounded_state_bytes);
        assert_eq!(at, total);
        assert!(snr_after > snr_before + 3., "SNR {snr_before:.2} -> {snr_after:.2}");
    }
    #[test]
    fn clean_stream_rejects_bad_sources() {
        let r = Runner::default();
        let p = Cleanup::dialogue();
        // Empty programme.
        assert!(clean_stream(
            || Ok(std::iter::empty::<Result<Vec<[f32; 2]>>>()),
            Some(&vec![[0.; 2]; 48000]),
            &p,
            &r,
            |_| Ok(())
        )
        .is_err());
        // Missing noise profile fails before consuming the source.
        let consumed = std::cell::Cell::new(false);
        assert!(clean_stream(
            || {
                consumed.set(true);
                Ok(std::iter::empty::<Result<Vec<[f32; 2]>>>())
            },
            None,
            &p,
            &r,
            |_| Ok(())
        )
        .is_err());
        assert!(!consumed.get());
        // Source that changes length between passes.
        let calls = std::cell::Cell::new(0usize);
        let profile = vec![[0.; 2]; 48000];
        assert!(clean_stream(
            || {
                let n = calls.get();
                calls.set(n + 1);
                let frames = if n == 0 { 96000 } else { 48000 };
                Ok(std::iter::once(Ok(vec![[0.1f32, 0.1]; frames])))
            },
            Some(&profile),
            &p,
            &r,
            |_| Ok(())
        )
        .is_err());
        // Invalid sample mid-stream.
        let mut bad = vec![[0.1f32, 0.1]; 96000];
        bad[50000] = [f32::NAN, 0.];
        assert!(stream_collect(&bad, 48000, Some(&profile), &p).is_err());
    }

    #[test]
    fn dehum_auto_en_cadena_elige_red_y_se_abstiene_sin_hum() {
        let r = Runner::default();
        let tono_db = |x: &[[f32; 2]], hz: f64| {
            let (mut re, mut im) = (0f64, 0f64);
            for (i, f) in x.iter().enumerate() {
                let w = 2. * std::f64::consts::PI * hz * i as f64 / 48000.;
                re += f[0] as f64 * w.cos();
                im -= f[0] as f64 * w.sin();
            }
            20. * (2. * (re * re + im * im).sqrt() / x.len() as f64)
                .max(1e-12)
                .log10()
        };
        let material = |red: f64| -> Vec<[f32; 2]> {
            (0..6 * 48000)
                .map(|i| {
                    let t = i as f64 / 48000.;
                    let voz = if t % 1.5 < 1.0 {
                        0.15 * (2. * std::f64::consts::PI * 220. * t).sin()
                    } else {
                        0.
                    };
                    let hum = if red > 0. {
                        [(1., 0.04), (2., 0.02), (3., 0.012), (4., 0.008)]
                            .iter()
                            .map(|(k, a)| a * (2. * std::f64::consts::PI * red * k * t).sin())
                            .sum::<f64>()
                    } else {
                        0.
                    };
                    let v = (voz + hum) as f32;
                    [v, v]
                })
                .collect()
        };
        let solo_dehum_auto = Cleanup {
            dehum: Some(Dehum {
                auto: true,
                ..Dehum::default()
            }),
            ..Cleanup::default()
        };
        for red in [50., 60.] {
            let x = material(red);
            let (out, report) = clean(&x, None, &solo_dehum_auto, &r).unwrap();
            assert_eq!(report.stages, [format!("dehum_auto_{red}hz_x4")]);
            assert_eq!(report.dehum.as_ref().unwrap().elegida, Some(red));
            let antes = tono_db(&x[144000..], red);
            let despues = tono_db(&out[144000..], red);
            assert!(
                antes - despues > 35.,
                "{red} Hz: {antes:.1} -> {despues:.1} dBFS"
            );
            // La misma resolución por streaming, bloques no alineados.
            let (out_s, report_s) = stream_collect(&x, 10000, None, &solo_dehum_auto).unwrap();
            assert_eq!(report_s.stages, report.stages);
            assert_eq!(report_s.dehum.as_ref().unwrap().elegida, Some(red));
            assert_eq!(out_s, out, "streaming y extracto coinciden bit a bit");
        }
        // Sin hum: abstención declarada y señal intacta (sin daño medible).
        let x = material(0.);
        let (out, report) = clean(&x, None, &solo_dehum_auto, &r).unwrap();
        assert_eq!(report.stages, ["dehum_auto_abstencion"]);
        assert_eq!(report.dehum.as_ref().unwrap().elegida, None);
        assert_eq!(out, x);
        // El preset de diálogo declara auto; el payload antiguo no.
        let json = serde_json::to_value(Cleanup::dialogue()).unwrap();
        assert_eq!(json["dehum"]["auto"], true);
        assert_eq!(json["dehum"]["mains_hz"], 50.);
        // Payload aprobado antes de `auto`: parsea y serializa idéntico,
        // con su semántica fija de 60 Hz intacta.
        let viejo: Dehum =
            serde_json::from_str(r#"{"mains_hz":60.0,"harmonics":4,"q":24.0}"#).unwrap();
        assert!(!viejo.auto && viejo.mains_hz == 60.);
        assert_eq!(
            serde_json::to_string(&viejo).unwrap(),
            r#"{"mains_hz":60.0,"harmonics":4,"q":24.0}"#
        );
    }
}
