//! Deterministic dialogue cleanup primitives: de-click/de-crackle by
//! residual detection and interpolation, de-hum notch cascade, and a
//! band-split de-esser. Classical DSP only: no models, no network, every
//! parameter visible and every stage reversible by re-running from source.
//! Stereo 48 kHz, processed in place on a bounded excerpt.
#![forbid(unsafe_code)]
use serde::{Deserialize, Serialize};

const FS: f64 = 48_000.;
/// Excerpt bound shared with the loudness meter (30 s stereo).
pub const MAX_FRAMES: usize = 30 * 48000;

fn bad(s: &str) -> String {
    s.to_string()
}
fn check(x: &[[f32; 2]]) -> Result<(), String> {
    if x.is_empty() || x.len() > MAX_FRAMES {
        return Err(bad("cleanup excerpt must be 1..=30 s of stereo PCM"));
    }
    if x.iter().flatten().any(|v| !v.is_finite() || v.abs() > 16.) {
        return Err(bad("cleanup PCM nonfinite or out of range"));
    }
    Ok(())
}
fn within(v: f64, lo: f64, hi: f64) -> bool {
    v.is_finite() && (lo..=hi).contains(&v)
}

// ---------------------------------------------------------------- de-click
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Declick {
    /// Detection threshold in robust sigmas of the interpolation residual.
    pub threshold_sigma: f64,
    /// Absolute residual floor: clean programme below this is never touched.
    pub min_residual: f64,
    /// Longest damaged run repaired by interpolation (samples). Longer runs
    /// (sibilance, transients) are left alone and counted as skipped.
    pub max_run: usize,
}
impl Default for Declick {
    fn default() -> Self {
        Self { threshold_sigma: 10., min_residual: 0.01, max_run: 96 }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct DeclickReport {
    pub repaired_runs: usize,
    pub repaired_samples: usize,
    pub skipped_runs: usize,
    pub max_correction: f64,
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { 0.5 * (v[n / 2 - 1] + v[n / 2]) }
}

/// Detect samples that disagree with linear interpolation of their
/// neighbours far beyond the excerpt's own robust residual scale, then
/// replace each short damaged run with a cubic Hermite bridge between the
/// surviving boundary samples and their slopes. Samples that are not
/// flagged are bit-identical to the input.
fn declick_params(p: &Declick) -> Result<(), String> {
    if !within(p.threshold_sigma, 3., 40.)
        || !within(p.min_residual, 0.0001, 1.)
        || !(1..=4800).contains(&p.max_run)
    {
        return Err(bad("invalid de-click parameters"));
    }
    Ok(())
}
pub fn declick(x: &mut [[f32; 2]], p: &Declick) -> Result<DeclickReport, String> {
    check(x)?;
    declick_params(p)?;
    let mut report = DeclickReport::default();
    for ch in 0..2 {
        let n = x.len();
        if n < 5 {
            continue;
        }
        let src: Vec<f64> = x.iter().map(|f| f[ch] as f64).collect();
        let residual: Vec<f64> = (0..n)
            .map(|i| {
                if i == 0 || i + 1 == n {
                    0.
                } else {
                    src[i] - 0.5 * (src[i - 1] + src[i + 1])
                }
            })
            .collect();
        let mut sorted = residual.clone();
        let centre = median(&mut sorted);
        let mut deviations: Vec<f64> = residual.iter().map(|r| (r - centre).abs()).collect();
        let sigma = 1.4826 * median(&mut deviations);
        let threshold = (p.threshold_sigma * sigma).max(p.min_residual);
        let flagged: Vec<bool> = residual.iter().map(|r| r.abs() > threshold).collect();
        // Group flagged samples, bridging gaps of up to 2 clean samples so a
        // decaying click is repaired as one run.
        let mut i = 0;
        while i < n {
            if !flagged[i] {
                i += 1;
                continue;
            }
            let start = i;
            let mut end = i;
            let mut gap = 0;
            while end + 1 < n && gap <= 2 {
                end += 1;
                if flagged[end] {
                    gap = 0;
                } else {
                    gap += 1;
                }
            }
            end -= gap;
            let len = end + 1 - start;
            if len > p.max_run || start == 0 || end + 1 >= n {
                report.skipped_runs += 1;
                i = end + 1;
                continue;
            }
            // Cubic Hermite bridge over [start-1, end+1] using boundary
            // values and slopes. Short runs (impulses, crackle) are
            // restored near-exactly; longer bursts are bridged smoothly.
            let (x0, x1) = (src[start - 1], src[end + 1]);
            let m0 = if start >= 2 { src[start - 1] - src[start - 2] } else { 0. };
            let m1 = if end + 2 < n { src[end + 2] - src[end + 1] } else { 0. };
            let span = (len + 1) as f64;
            for k in start..=end {
                let t = (k + 1 - start) as f64 / span;
                let (t2, t3) = (t * t, t * t * t);
                let y = (2. * t3 - 3. * t2 + 1.) * x0
                    + (t3 - 2. * t2 + t) * span * m0
                    + (-2. * t3 + 3. * t2) * x1
                    + (t3 - t2) * span * m1;
                report.max_correction = report.max_correction.max((y - src[k]).abs());
                x[k][ch] = y as f32;
            }
            report.repaired_runs += 1;
            report.repaired_samples += len;
            i = end + 1;
        }
    }
    Ok(report)
}

// ------------------------------------------------------------------ de-hum
fn es_falso(v: &bool) -> bool {
    !*v
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Dehum {
    /// Mains fundamental: 50 or 60 Hz. With `auto` it is only the declared
    /// fallback label: the measured detection decides, and abstention means
    /// no notch at all (never a guessed frequency).
    pub mains_hz: f64,
    /// Notches at mains_hz * 1..=harmonics.
    pub harmonics: usize,
    /// Notch Q: higher is narrower and touches less programme.
    pub q: f64,
    /// Detect 50 vs 60 Hz from the material itself (see [`detectar_red`])
    /// instead of trusting `mains_hz`. Absent in payloads approved before
    /// this field existed, which therefore keep their exact semantics and
    /// serialization (`skip_serializing_if`).
    #[serde(skip_serializing_if = "es_falso")]
    pub auto: bool,
}
impl Default for Dehum {
    fn default() -> Self {
        Self {
            mains_hz: 50.,
            harmonics: 4,
            q: 24.,
            auto: false,
        }
    }
}

impl Dehum {
    /// Resolve `auto` against measured material. Returns the notch cascade
    /// to apply (`None` = abstention: no clear hum, apply nothing) and the
    /// detection evidence when `auto` was requested.
    pub fn resolver(
        &self,
        x: &[[f32; 2]],
    ) -> Result<(Option<Dehum>, Option<DeteccionRed>), String> {
        dehum_params(self)?;
        if !self.auto {
            return Ok((Some(*self), None));
        }
        let deteccion = detectar_red(x)?;
        let resuelto = deteccion.elegida.map(|hz| Dehum {
            mains_hz: hz,
            auto: false,
            ..*self
        });
        Ok((resuelto, Some(deteccion)))
    }
}

/// Measured evidence for one mains family (50 or 60 Hz): median tone level
/// over the quietest half of 0.5 s blocks (hum persists in pauses while
/// programme does not), its prominence over ±7 Hz sidebands, and the
/// harmonic levels that support the family score.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct EvidenciaRed {
    pub hz: f64,
    pub nivel_dbfs: f64,
    pub prominencia_db: f64,
    pub armonicos_dbfs: [f64; 4],
}

/// Outcome of [`detectar_red`]: the chosen mains frequency, or an
/// abstention (`elegida: None`) with the precise Spanish reason. The
/// evidence for both families always travels with the decision.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DeteccionRed {
    pub elegida: Option<f64>,
    pub motivo: String,
    pub evidencia: [EvidenciaRed; 2],
    pub bloques: usize,
}

const BLOQUE_RED: usize = 24_000; // 0.5 s: separa 50 de 60 Hz con Hann
/// Fundamental, 3 harmonics and ±7 Hz sidebands, per family.
const FRECUENCIAS_RED: [f64; 12] = [
    50., 100., 150., 200., 43., 57., // familia 50
    60., 120., 180., 240., 53., 67., // familia 60
];

fn tono_red(bloque: &[[f32; 2]], ventana: &[f64], hz: f64) -> f64 {
    // Goertzel con ventana Hann; devuelve A² media entre canales para un
    // seno de amplitud A (10·log10 = dBFS de amplitud).
    let w = 2. * std::f64::consts::PI * hz / FS;
    let c = 2. * w.cos();
    let (mut a, mut b) = ([0.; 2], [0.; 2]);
    for (p, &v) in bloque.iter().zip(ventana) {
        for ch in 0..2 {
            let q = p[ch] as f64 * v + c * a[ch] - b[ch];
            b[ch] = a[ch];
            a[ch] = q;
        }
    }
    let suma: f64 = (0..2)
        .map(|i| a[i] * a[i] + b[i] * b[i] - c * a[i] * b[i])
        .sum();
    (suma / 2. / (0.25 * (bloque.len() as f64).powi(2))).max(0.)
}

/// Streaming mains detector: feed blocks of any size, decide at the end.
/// State is one 13-number row per 0.5 s block plus the partial block, so
/// it is bounded by programme duration at 208 bytes per second.
pub struct DetectorRed {
    resto: Vec<[f32; 2]>,
    bloques: Vec<[f64; 13]>,
    ventana: Vec<f64>,
}

impl Default for DetectorRed {
    fn default() -> Self {
        Self::new()
    }
}

impl DetectorRed {
    pub fn new() -> Self {
        Self {
            resto: Vec::new(),
            bloques: Vec::new(),
            ventana: Vec::new(),
        }
    }
    pub fn state_bytes(&self) -> usize {
        self.bloques.len() * std::mem::size_of::<[f64; 13]>()
            + (self.resto.len() + self.ventana.len()) * 8
    }
    fn medir_bloque(&mut self, bloque: &[[f32; 2]]) {
        if self.ventana.len() != bloque.len() {
            let n = bloque.len() as f64;
            self.ventana = (0..bloque.len())
                .map(|i| 0.5 - 0.5 * (2. * std::f64::consts::PI * i as f64 / n).cos())
                .collect();
        }
        let mut fila = [0.; 13];
        for (i, hz) in FRECUENCIAS_RED.iter().enumerate() {
            fila[i] = tono_red(bloque, &self.ventana, *hz);
        }
        fila[12] = bloque
            .iter()
            .flat_map(|f| f.iter())
            .map(|v| (*v as f64).powi(2))
            .sum::<f64>()
            / (2 * bloque.len()) as f64;
        self.bloques.push(fila);
    }
    pub fn feed(&mut self, x: &[[f32; 2]]) -> Result<(), String> {
        check_block(x)?;
        let mut resto = std::mem::take(&mut self.resto);
        resto.extend_from_slice(x);
        let mut inicio = 0;
        while resto.len() - inicio >= BLOQUE_RED {
            let bloque: Vec<[f32; 2]> = resto[inicio..inicio + BLOQUE_RED].to_vec();
            self.medir_bloque(&bloque);
            inicio += BLOQUE_RED;
        }
        self.resto = resto[inicio..].to_vec();
        Ok(())
    }
    pub fn finish(mut self) -> DeteccionRed {
        // Un resto >= 0.2 s aún separa 50 de 60 Hz; menos que eso, no.
        if self.resto.len() >= 9_600 {
            let resto = std::mem::take(&mut self.resto);
            self.medir_bloque(&resto);
        }
        let vacia = |hz: f64| EvidenciaRed {
            hz,
            nivel_dbfs: -300.,
            prominencia_db: 0.,
            armonicos_dbfs: [-300.; 4],
        };
        if self.bloques.is_empty() {
            return DeteccionRed {
                elegida: None,
                motivo:
                    "abstención de-hum: material demasiado corto (<0,2 s) para separar 50 de 60 Hz"
                        .into(),
                evidencia: [vacia(50.), vacia(60.)],
                bloques: 0,
            };
        }
        // Mitad más silenciosa: el hum persiste en las pausas, el programa no.
        let mut orden: Vec<usize> = (0..self.bloques.len()).collect();
        orden.sort_by(|&a, &b| self.bloques[a][12].total_cmp(&self.bloques[b][12]));
        let tranquilos = &orden[..orden.len().div_ceil(2)];
        let mediana = |col: usize| {
            let mut v: Vec<f64> = tranquilos.iter().map(|&i| self.bloques[i][col]).collect();
            median(&mut v)
        };
        let db = |e: f64| 10. * e.max(1e-30).log10();
        let mut evidencia = [vacia(50.), vacia(60.)];
        let mut puntuacion = [0.; 2];
        for (familia, base) in [(0usize, 0usize), (1, 6)] {
            let armonicos: [f64; 4] = std::array::from_fn(|k| mediana(base + k));
            let laterales = mediana(base + 4).max(mediana(base + 5));
            evidencia[familia] = EvidenciaRed {
                hz: FRECUENCIAS_RED[base],
                nivel_dbfs: db(armonicos[0]),
                prominencia_db: db(armonicos[0]) - db(laterales),
                armonicos_dbfs: armonicos.map(db),
            };
            puntuacion[familia] = armonicos
                .iter()
                .zip([1., 0.5, 0.34, 0.25])
                .map(|(e, p)| e * p)
                .sum();
        }
        // Candidata: fundamental audible y estrecha (prominente sobre sus
        // laterales). Ganadora: además domina a la otra familia por >=6 dB
        // de puntuación armónica; si no, abstención neutra.
        let candidata = |e: &EvidenciaRed| e.nivel_dbfs >= -80. && e.prominencia_db >= 12.;
        let (e50, e60) = (evidencia[0], evidencia[1]);
        let margen_db = 10. * (puntuacion[0].max(1e-30) / puntuacion[1].max(1e-30)).log10();
        let (elegida, motivo) = match (candidata(&e50), candidata(&e60)) {
            (true, false) => (
                Some(50.),
                format!(
                    "hum de 50 Hz medido: fundamental {:.1} dBFS, prominencia {:.1} dB; 60 Hz no es candidata ({:.1} dBFS, prominencia {:.1} dB)",
                    e50.nivel_dbfs, e50.prominencia_db, e60.nivel_dbfs, e60.prominencia_db
                ),
            ),
            (false, true) => (
                Some(60.),
                format!(
                    "hum de 60 Hz medido: fundamental {:.1} dBFS, prominencia {:.1} dB; 50 Hz no es candidata ({:.1} dBFS, prominencia {:.1} dB)",
                    e60.nivel_dbfs, e60.prominencia_db, e50.nivel_dbfs, e50.prominencia_db
                ),
            ),
            (true, true) if margen_db >= 6. => (
                Some(50.),
                format!(
                    "hum de 50 Hz medido: domina a 60 Hz por {margen_db:.1} dB de puntuación armónica (fundamentales {:.1} frente a {:.1} dBFS)",
                    e50.nivel_dbfs, e60.nivel_dbfs
                ),
            ),
            (true, true) if margen_db <= -6. => (
                Some(60.),
                format!(
                    "hum de 60 Hz medido: domina a 50 Hz por {:.1} dB de puntuación armónica (fundamentales {:.1} frente a {:.1} dBFS)",
                    -margen_db, e60.nivel_dbfs, e50.nivel_dbfs
                ),
            ),
            (true, true) => (
                None,
                format!(
                    "abstención de-hum: ambas familias son candidatas y ninguna domina (margen {margen_db:.1} dB < 6 dB); no se adivina la red"
                ),
            ),
            (false, false) => (
                None,
                format!(
                    "abstención de-hum: sin hum claro (50 Hz: {:.1} dBFS, prominencia {:.1} dB; 60 Hz: {:.1} dBFS, prominencia {:.1} dB; se exige >= -80 dBFS y >= 12 dB)",
                    e50.nivel_dbfs, e50.prominencia_db, e60.nivel_dbfs, e60.prominencia_db
                ),
            ),
        };
        DeteccionRed {
            elegida,
            motivo,
            evidencia,
            bloques: self.bloques.len(),
        }
    }
}

/// Measure which mains family (50 or 60 Hz) hums in `x`, if any. Spectral
/// energy at both fundamentals and harmonics, median over the quietest
/// half of 0.5 s blocks, prominence against ±7 Hz sidebands. Abstains
/// (neutral: apply no notch) when neither family is clearly present or
/// both compete. A sustained musical bass note exactly on 50/60 Hz is
/// indistinguishable from hum by signal alone; that is the declared limit
/// (same philosophy as the evidence-only `audio_hum` diagnostic).
pub fn detectar_red(x: &[[f32; 2]]) -> Result<DeteccionRed, String> {
    check_block(x)?;
    let mut detector = DetectorRed::new();
    detector.feed(x)?;
    Ok(detector.finish())
}

#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}
impl Biquad {
    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self { b: [b[0] / a[0], b[1] / a[0], b[2] / a[0]], a: [a[1] / a[0], a[2] / a[0]], z: [[0.; 2]; 2] }
    }
    fn notch(hz: f64, q: f64) -> Self {
        let w = 2. * std::f64::consts::PI * hz / FS;
        let alpha = w.sin() / (2. * q);
        let c = w.cos();
        Self::new([1., -2. * c, 1.], [1. + alpha, -2. * c, 1. - alpha])
    }
    fn highpass(hz: f64, q: f64) -> Self {
        let w = 2. * std::f64::consts::PI * hz / FS;
        let alpha = w.sin() / (2. * q);
        let c = w.cos();
        Self::new(
            [(1. + c) / 2., -(1. + c), (1. + c) / 2.],
            [1. + alpha, -2. * c, 1. - alpha],
        )
    }
    fn lowpass(hz: f64, q: f64) -> Self {
        let w = 2. * std::f64::consts::PI * hz / FS;
        let alpha = w.sin() / (2. * q);
        let c = w.cos();
        Self::new(
            [(1. - c) / 2., 1. - c, (1. - c) / 2.],
            [1. + alpha, -2. * c, 1. - alpha],
        )
    }
    fn process(&mut self, mut x: [f64; 2]) -> [f64; 2] {
        for (ch, v) in x.iter_mut().enumerate() {
            let y = self.b[0] * *v + self.z[ch][0];
            let z1 = self.b[1] * *v - self.a[0] * y + self.z[ch][1];
            let z2 = self.b[2] * *v - self.a[1] * y;
            self.z[ch] = [
                if z1.abs() < 1e-24 { 0. } else { z1 },
                if z2.abs() < 1e-24 { 0. } else { z2 },
            ];
            *v = y;
        }
        x
    }
    fn snapshot(&self) -> [u64; 4] {
        [
            self.z[0][0].to_bits(),
            self.z[0][1].to_bits(),
            self.z[1][0].to_bits(),
            self.z[1][1].to_bits(),
        ]
    }
    fn restore(&mut self, bits: &[u64]) -> Result<(), String> {
        if bits.len() != 4 {
            return Err(bad("invalid biquad snapshot"));
        }
        let v: Vec<f64> = bits.iter().map(|b| f64::from_bits(*b)).collect();
        if v.iter().any(|x| !x.is_finite() || x.abs() > 1e15) {
            return Err(bad("non-finite biquad snapshot"));
        }
        self.z = [[v[0], v[1]], [v[2], v[3]]];
        Ok(())
    }
}

/// Cascade of RBJ notches at the mains fundamental and its harmonics,
/// three per harmonic spanning a declared ±1.6 % drift band (real mains
/// and generators wander; a single Q=24 notch measured only 7.3 dB of
/// rejection under ±0.8 Hz fundamental drift). The zeros sit on the unit
/// circle, so a steady hum tone at an exact harmonic is rejected to the
/// numerical floor while programme a few hertz away is essentially
/// untouched at the default Q.
fn dehum_params(p: &Dehum) -> Result<(), String> {
    if !matches!(p.mains_hz, 50. | 60.) || !(1..=8).contains(&p.harmonics) || !within(p.q, 4., 60.)
    {
        return Err(bad("invalid de-hum parameters"));
    }
    Ok(())
}
pub fn dehum(x: &mut [[f32; 2]], p: &Dehum) -> Result<(), String> {
    check(x)?;
    // `auto` se resuelve midiendo el propio extracto; la abstención deja
    // la señal bit a bit intacta (neutro), nunca aplica la otra red.
    let (resuelto, _evidencia) = p.resolver(x)?;
    match resuelto {
        Some(d) => DehumStream::new(&d)?.process(x),
        None => Ok(()),
    }
}

// ---------------------------------------------------------------- de-esser
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Deesser {
    /// Crossover into the sibilance band.
    pub freq_hz: f64,
    /// High-band peak envelope above which reduction starts, dBFS.
    pub threshold_db: f64,
    /// Compression ratio applied to the high band only.
    pub ratio: f64,
    pub max_reduction_db: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
}
impl Default for Deesser {
    fn default() -> Self {
        Self {
            freq_hz: 5500.,
            threshold_db: -25.,
            ratio: 5.,
            max_reduction_db: 12.,
            attack_ms: 1.,
            release_ms: 60.,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct DeesserReport {
    pub max_reduction_db: f64,
    pub reduced_frames: usize,
}

/// Split-band de-esser: Linkwitz-Riley crossover, stereo-linked peak
/// envelope on the high band, gain reduction applied to the high band only
/// and recombined. Below threshold the two bands sum back to the input
/// (all-pass), so vowels pass unchanged.
fn deesser_params(p: &Deesser) -> Result<(), String> {
    if !within(p.freq_hz, 3000., 12000.)
        || !within(p.threshold_db, -60., 0.)
        || !within(p.ratio, 1., 20.)
        || !within(p.max_reduction_db, 0., 24.)
        || !within(p.attack_ms, 0.1, 50.)
        || !within(p.release_ms, 5., 1000.)
    {
        return Err(bad("invalid de-esser parameters"));
    }
    Ok(())
}
pub fn deess(x: &mut [[f32; 2]], p: &Deesser) -> Result<DeesserReport, String> {
    check(x)?;
    let mut stream = DeesserStream::new(p)?;
    stream.process(x)?;
    Ok(stream.report)
}

// ------------------------------------------------------------- streaming
// Block streaming for material longer than the 30 s excerpt bound.
// State is O(block + max_run + histogram cap), never O(duration):
// - de-hum / de-esser carry their exact per-sample state across blocks,
//   so any block partitioning is bit-identical to the excerpt functions.
// - de-click needs the excerpt-wide robust threshold. `DeclickStats`
//   accumulates a quantized residual histogram (12 mantissa bits,
//   coarsening by 4 bits whenever distinct bins would exceed the cap),
//   so the streaming threshold approximates the exact median/MAD
//   threshold with a declared relative error below 0.1 % at the initial
//   quantization (reported per run); flagging can therefore differ only
//   for residuals within that band of the threshold. Given the same
//   threshold, `Declicker`'s fixed delay line (max_run + 16 frames)
//   reproduces the excerpt run grouping and Hermite repair bit-exactly,
//   for any block partitioning.

fn check_block(x: &[[f32; 2]]) -> Result<(), String> {
    if x.iter().flatten().any(|v| !v.is_finite() || v.abs() > 16.) {
        return Err(bad("cleanup PCM nonfinite or out of range"));
    }
    Ok(())
}

pub struct DehumStream {
    filters: Vec<Biquad>,
}
impl DehumStream {
    pub fn new(p: &Dehum) -> Result<Self, String> {
        dehum_params(p)?;
        if p.auto {
            // Transmitir exige la frecuencia ya decidida: quien transmite
            // hace antes una pasada de detección (DetectorRed) y resuelve.
            return Err(bad(
                "de-hum auto sin resolver: detecta la red antes de transmitir",
            ));
        }
        // Banda de deriva declarada: la red real y los generadores no
        // clavan 50/60 Hz exactos (medido con material exigente: con un
        // notch único Q=24, una deriva de ±0,8 Hz en el fundamental
        // dejaba el rechazo en 7,3 dB). Tres notches por armónico en
        // f·(1−1,6 %), f y f·(1+1,6 %) cubren la deriva proporcional
        // del armónico sin ensanchar el notch central: a frecuencia
        // exacta el rechazo sigue siendo el del cero en el círculo
        // unidad, y el programa a unos hercios del armónico apenas se
        // toca (verificado en tests/material_exigente.rs).
        const DERIVA: f64 = 0.016;
        Ok(Self {
            filters: (1..=p.harmonics)
                .flat_map(|k| {
                    let f = p.mains_hz * k as f64;
                    // Side notches narrower (Q×1.5): they only guard
                    // the drift extremes, so they should touch less
                    // programme than the central notch.
                    [
                        (f * (1. - DERIVA), p.q * 1.5),
                        (f, p.q),
                        (f * (1. + DERIVA), p.q * 1.5),
                    ]
                    .into_iter()
                    .map(move |(hz, q)| Biquad::notch(hz, q))
                })
                .collect(),
        })
    }
    pub fn process(&mut self, x: &mut [[f32; 2]]) -> Result<(), String> {
        check_block(x)?;
        for frame in x.iter_mut() {
            let mut v = [frame[0] as f64, frame[1] as f64];
            for f in &mut self.filters {
                v = f.process(v);
            }
            *frame = [v[0] as f32, v[1] as f32];
        }
        Ok(())
    }
    pub fn state_bytes(&self) -> usize {
        self.filters.len() * std::mem::size_of::<Biquad>()
    }
    /// Estado exacto (bits IEEE) para snapshot/restore del grafo
    /// realtime: restaurar y continuar es bit-idéntico a no parar.
    pub fn snapshot(&self) -> Vec<u64> {
        self.filters.iter().flat_map(|f| f.snapshot()).collect()
    }
    pub fn restore(&mut self, state: &[u64]) -> Result<(), String> {
        if state.len() != self.filters.len() * 4 {
            return Err(bad("invalid de-hum snapshot"));
        }
        for (f, bits) in self.filters.iter_mut().zip(state.chunks_exact(4)) {
            f.restore(bits)?;
        }
        Ok(())
    }
}

pub struct DeesserStream {
    low: [Biquad; 2],
    high: [Biquad; 2],
    threshold: f64,
    floor: f64,
    ratio: f64,
    attack: f64,
    release: f64,
    envelope: f64,
    gain: f64,
    pub report: DeesserReport,
}
impl DeesserStream {
    pub fn new(p: &Deesser) -> Result<Self, String> {
        deesser_params(p)?;
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let smooth = |ms: f64| (-1000. / (ms * FS)).exp();
        Ok(Self {
            low: [Biquad::lowpass(p.freq_hz, q), Biquad::lowpass(p.freq_hz, q)],
            high: [Biquad::highpass(p.freq_hz, q), Biquad::highpass(p.freq_hz, q)],
            threshold: 10f64.powf(p.threshold_db / 20.),
            floor: 10f64.powf(-p.max_reduction_db / 20.),
            ratio: p.ratio,
            attack: smooth(p.attack_ms),
            release: smooth(p.release_ms),
            envelope: 0.,
            gain: 1.,
            report: DeesserReport::default(),
        })
    }
    pub fn process(&mut self, x: &mut [[f32; 2]]) -> Result<(), String> {
        check_block(x)?;
        for frame in x.iter_mut() {
            let v = [frame[0] as f64, frame[1] as f64];
            let mut lo = v;
            let mut hi = v;
            for f in &mut self.low {
                lo = f.process(lo);
            }
            for f in &mut self.high {
                hi = f.process(hi);
            }
            let peak = hi[0].abs().max(hi[1].abs());
            let c = if peak > self.envelope { self.attack } else { self.release };
            self.envelope = peak + c * (self.envelope - peak);
            let target = if self.envelope > self.threshold {
                (self.threshold / self.envelope).powf(1. - 1. / self.ratio).max(self.floor)
            } else {
                1.
            };
            let c = if target < self.gain { self.attack } else { self.release };
            self.gain = target + c * (self.gain - target);
            if self.gain < 0.999 {
                self.report.reduced_frames += 1;
                self.report.max_reduction_db =
                    self.report.max_reduction_db.max(-20. * self.gain.log10());
            }
            *frame = [(lo[0] + hi[0] * self.gain) as f32, (lo[1] + hi[1] * self.gain) as f32];
        }
        Ok(())
    }
    pub fn state_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
    }
    pub fn snapshot(&self) -> Vec<u64> {
        let mut out: Vec<u64> = self
            .low
            .iter()
            .chain(self.high.iter())
            .flat_map(|f| f.snapshot())
            .collect();
        out.push(self.envelope.to_bits());
        out.push(self.gain.to_bits());
        out.push(self.report.max_reduction_db.to_bits());
        out.push(self.report.reduced_frames as u64);
        out
    }
    pub fn restore(&mut self, state: &[u64]) -> Result<(), String> {
        if state.len() != 20 {
            return Err(bad("invalid de-esser snapshot"));
        }
        for (f, bits) in self
            .low
            .iter_mut()
            .chain(self.high.iter_mut())
            .zip(state[..16].chunks_exact(4))
        {
            f.restore(bits)?;
        }
        let (env, gain, max_red) = (
            f64::from_bits(state[16]),
            f64::from_bits(state[17]),
            f64::from_bits(state[18]),
        );
        if !env.is_finite() || !gain.is_finite() || !max_red.is_finite() || env < 0.0 || !(0.0..=1.0).contains(&gain) {
            return Err(bad("non-finite de-esser snapshot"));
        }
        self.envelope = env;
        self.gain = gain;
        self.report.max_reduction_db = max_red;
        self.report.reduced_frames = state[19] as usize;
        Ok(())
    }
}

/// Distinct-bin cap per channel for the de-click residual histogram.
pub const DECLICK_HISTOGRAM_CAP: usize = 1 << 17;
const HISTOGRAM_BLOCK: usize = 1 << 16;

fn ordered_bits(v: f64) -> u64 {
    let b = (v + 0.).to_bits(); // normalizes -0.0 to +0.0
    if b >> 63 == 1 { !b } else { b | (1 << 63) }
}
fn bin_representative(key: u64, shift: u32) -> f64 {
    let ordered = (key << shift).saturating_add(1u64 << (shift - 1));
    let bits = if ordered >> 63 == 1 { ordered & !(1 << 63) } else { !ordered };
    f64::from_bits(bits)
}

#[derive(Default)]
struct ResidualHistogram {
    shift: u32,
    bins: Vec<(u64, u64)>, // sorted (key, count)
    block: Vec<u64>,
    total: u64,
}
impl ResidualHistogram {
    fn new() -> Self {
        Self { shift: 40, bins: Vec::new(), block: Vec::with_capacity(HISTOGRAM_BLOCK), total: 0 }
    }
    fn push(&mut self, v: f64) {
        self.block.push(ordered_bits(v) >> self.shift);
        self.total += 1;
        if self.block.len() == HISTOGRAM_BLOCK {
            self.flush();
        }
    }
    fn flush(&mut self) {
        if self.block.is_empty() {
            return;
        }
        self.block.sort_unstable();
        let mut merged: Vec<(u64, u64)> = Vec::with_capacity(self.bins.len() + 1024);
        let mut i = 0;
        let mut j = 0;
        while j < self.block.len() {
            let key = self.block[j];
            let mut count = 0u64;
            while j < self.block.len() && self.block[j] == key {
                count += 1;
                j += 1;
            }
            while i < self.bins.len() && self.bins[i].0 < key {
                merged.push(self.bins[i]);
                i += 1;
            }
            if i < self.bins.len() && self.bins[i].0 == key {
                count += self.bins[i].1;
                i += 1;
            }
            merged.push((key, count));
        }
        merged.extend_from_slice(&self.bins[i..]);
        self.bins = merged;
        self.block.clear();
        while self.bins.len() > DECLICK_HISTOGRAM_CAP {
            self.shift += 4;
            let mut coarser: Vec<(u64, u64)> = Vec::with_capacity(self.bins.len() / 2);
            for (key, count) in self.bins.drain(..) {
                let key = key >> 4;
                match coarser.last_mut() {
                    Some((k, c)) if *k == key => *c += count,
                    _ => coarser.push((key, count)),
                }
            }
            self.bins = coarser;
        }
    }
    fn median_of(&self, values: &[(f64, u64)]) -> f64 {
        // values sorted ascending, counts sum to total.
        let pick = |rank: u64| {
            let mut acc = 0u64;
            for (v, c) in values {
                acc += c;
                if rank < acc {
                    return *v;
                }
            }
            values.last().map_or(0., |(v, _)| *v)
        };
        let n = self.total;
        0.5 * (pick((n - 1) / 2) + pick(n / 2))
    }
    fn threshold(&mut self, p: &Declick) -> f64 {
        self.flush();
        if self.total == 0 {
            return p.min_residual;
        }
        let reps: Vec<(f64, u64)> =
            self.bins.iter().map(|(k, c)| (bin_representative(*k, self.shift), *c)).collect();
        let centre = self.median_of(&reps);
        let mut deviations: Vec<(f64, u64)> =
            reps.iter().map(|(v, c)| ((v - centre).abs(), *c)).collect();
        deviations.sort_by(|a, b| a.0.total_cmp(&b.0));
        let sigma = 1.4826 * self.median_of(&deviations);
        (p.threshold_sigma * sigma).max(p.min_residual)
    }
    fn state_bytes(&self) -> usize {
        self.bins.capacity() * 16 + self.block.capacity() * 8
    }
}

/// First pass of streaming de-click: residual statistics in bounded
/// memory. Feed every frame once, then read the per-channel thresholds.
pub struct DeclickStats {
    histograms: [ResidualHistogram; 2],
    prev: [[f64; 2]; 2], // last two frames, oldest first
    frames: u64,
}
impl DeclickStats {
    pub fn new(p: &Declick) -> Result<Self, String> {
        declick_params(p)?;
        Ok(Self {
            histograms: [ResidualHistogram::new(), ResidualHistogram::new()],
            prev: [[0.; 2]; 2],
            frames: 0,
        })
    }
    pub fn feed(&mut self, x: &[[f32; 2]]) -> Result<(), String> {
        check_block(x)?;
        for frame in x {
            let cur = [frame[0] as f64, frame[1] as f64];
            if self.frames == 0 {
                for h in &mut self.histograms {
                    h.push(0.); // residual[0] = 0, as in the excerpt path
                }
            } else if self.frames >= 2 {
                for ch in 0..2 {
                    let r = self.prev[1][ch] - 0.5 * (self.prev[0][ch] + cur[ch]);
                    self.histograms[ch].push(r);
                }
            }
            self.prev[0] = self.prev[1];
            self.prev[1] = cur;
            self.frames += 1;
        }
        Ok(())
    }
    /// Returns (thresholds per channel, mantissa bits retained, bins used).
    pub fn finish(mut self, p: &Declick) -> ([f64; 2], u32, usize) {
        if self.frames >= 2 {
            for h in &mut self.histograms {
                h.push(0.); // residual[n-1] = 0
            }
        }
        let thresholds = [self.histograms[0].threshold(p), self.histograms[1].threshold(p)];
        let bits = 52 - self.histograms[0].shift.max(self.histograms[1].shift);
        let bins = self.histograms[0].bins.len() + self.histograms[1].bins.len();
        (thresholds, bits, bins)
    }
    pub fn state_bytes(&self) -> usize {
        self.histograms.iter().map(|h| h.state_bytes()).sum::<usize>()
            + std::mem::size_of::<Self>()
    }
}

/// Second pass of streaming de-click: fixed delay line of
/// `max_run + 16` frames. Push blocks in, pull finalized frames out;
/// `finish` flushes the tail. Output length always equals input length.
pub struct Declicker {
    params: Declick,
    thresholds: [f64; 2],
    pending: std::collections::VecDeque<[f32; 2]>,
    flagged: std::collections::VecDeque<[bool; 2]>,
    base: u64,          // absolute index of pending.front()
    received: u64,      // total frames pushed
    flagged_up_to: u64, // flagged known for indices < flagged_up_to
    history: [[f32; 2]; 2], // original frames base-2, base-1
    decided: [u64; 2],  // per channel: indices < decided are final
    in_skipped_run: [bool; 2],
    last_flagged: [i64; 2],
    pub report: DeclickReport,
}
impl Declicker {
    pub fn new(p: &Declick, thresholds: [f64; 2]) -> Result<Self, String> {
        declick_params(p)?;
        if thresholds.iter().any(|t| !t.is_finite() || *t < 0.) {
            return Err(bad("invalid de-click threshold"));
        }
        Ok(Self {
            params: *p,
            thresholds,
            pending: std::collections::VecDeque::with_capacity(p.max_run + 32),
            flagged: std::collections::VecDeque::with_capacity(p.max_run + 32),
            base: 0,
            received: 0,
            flagged_up_to: 0,
            history: [[0.; 2]; 2],
            decided: [0; 2],
            in_skipped_run: [false; 2],
            last_flagged: [-4; 2],
            report: DeclickReport::default(),
        })
    }
    fn delay(&self) -> usize {
        self.params.max_run + 16
    }
    fn src(&self, index: u64, ch: usize) -> f64 {
        if index + 2 == self.base {
            self.history[0][ch] as f64
        } else if index + 1 == self.base {
            self.history[1][ch] as f64
        } else {
            self.pending[(index - self.base) as usize][ch] as f64
        }
    }
    fn is_flagged(&self, index: u64, ch: usize) -> bool {
        index < self.flagged_up_to
            && self.flagged.get((index - self.base) as usize).is_some_and(|f| f[ch])
    }
    pub fn push(&mut self, x: &[[f32; 2]], out: &mut Vec<[f32; 2]>) -> Result<(), String> {
        check_block(x)?;
        for frame in x {
            self.pending.push_back(*frame);
            self.received += 1;
            // residual[i] is known once frame i+1 has arrived.
            while self.flagged_up_to + 1 < self.received {
                let i = self.flagged_up_to;
                let f = if i == 0 {
                    [false; 2]
                } else {
                    let mut f = [false; 2];
                    for ch in 0..2 {
                        let r = self.src(i, ch) - 0.5 * (self.src(i - 1, ch) + self.src(i + 1, ch));
                        f[ch] = r.abs() > self.thresholds[ch];
                    }
                    f
                };
                // flagged deque is aligned with pending from base; indices
                // already emitted were popped from both.
                let at = (i - self.base) as usize;
                while self.flagged.len() <= at {
                    self.flagged.push_back([false; 2]);
                }
                self.flagged[at] = f;
                self.flagged_up_to += 1;
            }
            if self.pending.len() > self.delay() {
                self.emit_one(out, false);
            }
        }
        Ok(())
    }
    fn decide_channel(&mut self, ch: usize, eof: bool) {
        let i = self.base;
        if self.decided[ch] > i {
            return;
        }
        if self.received < 5 {
            // Excerpt path skips channels shorter than 5 frames entirely.
            self.decided[ch] = i + 1;
            return;
        }
        if !self.is_flagged(i, ch) {
            if self.in_skipped_run[ch] && i as i64 - self.last_flagged[ch] > 3 {
                self.in_skipped_run[ch] = false;
            }
            self.decided[ch] = i + 1;
            return;
        }
        self.last_flagged[ch] = i as i64;
        if self.in_skipped_run[ch] {
            self.decided[ch] = i + 1;
            return;
        }
        // Run start at i: scan the chain (gaps of up to 2 clean samples).
        let limit = if eof { self.received } else { self.flagged_up_to };
        let mut last = i;
        let mut gap = 0u64;
        let mut j = i + 1;
        let mut ended = false;
        while j < limit {
            if self.is_flagged(j, ch) {
                last = j;
                gap = 0;
                if last + 1 - i > self.params.max_run as u64 {
                    break;
                }
            } else {
                gap += 1;
                if gap > 2 {
                    ended = true;
                    break;
                }
            }
            j += 1;
        }
        if eof && j >= limit {
            ended = true;
        }
        let len = last + 1 - i;
        if !ended || len > self.params.max_run as u64 {
            // Over-long run: skipped whole, as in the excerpt path. The
            // state absorbs the rest of the chain sample by sample.
            self.report.skipped_runs += 1;
            self.in_skipped_run[ch] = true;
            self.decided[ch] = i + 1;
            return;
        }
        if i == 0 || last + 1 >= self.received && eof {
            self.report.skipped_runs += 1;
            self.in_skipped_run[ch] = true;
            self.decided[ch] = i + 1;
            return;
        }
        // Cubic Hermite bridge, identical arithmetic to the excerpt path.
        let (x0, x1) = (self.src(i - 1, ch), self.src(last + 1, ch));
        let m0 = if i >= 2 { self.src(i - 1, ch) - self.src(i - 2, ch) } else { 0. };
        let m1 = if last + 2 < self.received {
            self.src(last + 2, ch) - self.src(last + 1, ch)
        } else {
            0.
        };
        let span = (len + 1) as f64;
        for k in i..=last {
            let t = (k + 1 - i) as f64 / span;
            let (t2, t3) = (t * t, t * t * t);
            let y = (2. * t3 - 3. * t2 + 1.) * x0
                + (t3 - 2. * t2 + t) * span * m0
                + (-2. * t3 + 3. * t2) * x1
                + (t3 - t2) * span * m1;
            let at = (k - self.base) as usize;
            self.report.max_correction =
                self.report.max_correction.max((y - self.pending[at][ch] as f64).abs());
            self.pending[at][ch] = y as f32;
        }
        self.report.repaired_runs += 1;
        self.report.repaired_samples += len as usize;
        self.last_flagged[ch] = last as i64;
        self.decided[ch] = last + 1;
    }
    fn emit_one(&mut self, out: &mut Vec<[f32; 2]>, eof: bool) {
        self.decide_channel(0, eof);
        self.decide_channel(1, eof);
        let frame = self.pending.pop_front().expect("emit from non-empty delay line");
        // History must hold originals; a repaired frame is never read back
        // as a bridge boundary (boundaries are unflagged neighbours), and
        // residuals were computed from originals before any repair.
        self.history[0] = self.history[1];
        self.history[1] = frame;
        if !self.flagged.is_empty() {
            self.flagged.pop_front();
        }
        self.base += 1;
        out.push(frame);
    }
    pub fn finish(mut self, out: &mut Vec<[f32; 2]>) -> DeclickReport {
        // residual[n-1] = 0: the last frame is never flagged.
        if self.received > 0 && self.flagged_up_to < self.received {
            let i = self.flagged_up_to;
            let at = (i - self.base) as usize;
            while self.flagged.len() <= at {
                self.flagged.push_back([false; 2]);
            }
            self.flagged[at] = [false; 2];
            self.flagged_up_to = self.received;
        }
        while !self.pending.is_empty() {
            self.emit_one(out, true);
        }
        self.report
    }
    pub fn state_bytes(&self) -> usize {
        self.pending.capacity() * 8 + self.flagged.capacity() * 2 + std::mem::size_of::<Self>()
    }
    pub fn pending_frames(&self) -> usize {
        self.pending.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sine(hz: f64, amp: f64, n: usize) -> Vec<[f32; 2]> {
        (0..n)
            .map(|i| {
                let v = (amp * (2. * std::f64::consts::PI * hz * i as f64 / FS).sin()) as f32;
                [v, v]
            })
            .collect()
    }
    fn rms(x: &[[f32; 2]]) -> f64 {
        (x.iter().flat_map(|f| f.iter()).map(|v| (*v as f64).powi(2)).sum::<f64>()
            / (2 * x.len()) as f64)
            .sqrt()
    }
    fn goertzel_db(x: &[[f32; 2]], hz: f64) -> f64 {
        // Amplitude of one exact frequency, dBFS, left channel.
        let (mut re, mut im) = (0f64, 0f64);
        for (i, f) in x.iter().enumerate() {
            let w = 2. * std::f64::consts::PI * hz * i as f64 / FS;
            re += f[0] as f64 * w.cos();
            im -= f[0] as f64 * w.sin();
        }
        let amp = 2. * (re * re + im * im).sqrt() / x.len() as f64;
        20. * amp.max(1e-12).log10()
    }
    #[test]
    fn declick_removes_impulses_and_leaves_clean_signal_bit_identical() {
        // Clean programme: harmonic stack plus a steady tone.
        let mut clean = sine(997., 0.2, 48000);
        for (i, f) in clean.iter_mut().enumerate() {
            let v: f64 = (1..=12)
                .map(|k| 0.12 / k as f64 * (2. * std::f64::consts::PI * 180. * k as f64 * i as f64 / FS).sin())
                .sum();
            f[0] += v as f32;
            f[1] += v as f32;
        }
        let mut x = clean.clone();
        let report = declick(&mut x, &Declick::default()).unwrap();
        assert_eq!(x, clean, "clean signal must be untouched: {report:?}");
        // Add three clicks: single impulse, decaying burst, crackle pair.
        let mut damaged = clean.clone();
        damaged[10000][0] += 0.9;
        damaged[10000][1] += 0.9;
        for k in 0..24 {
            let v = (0.8 * (-(k as f64) / 5.).exp() * if k % 2 == 0 { 1. } else { -1. }) as f32;
            damaged[20000 + k][0] += v;
            damaged[20000 + k][1] += v;
        }
        damaged[30000][0] -= 0.7;
        damaged[30400][1] += 0.6;
        let err_before: f64 = damaged
            .iter()
            .zip(&clean)
            .flat_map(|(a, b)| [(a[0] - b[0]) as f64, (a[1] - b[1]) as f64])
            .map(|d| d * d)
            .sum();
        let report = declick(&mut damaged, &Declick::default()).unwrap();
        let err_after: f64 = damaged
            .iter()
            .zip(&clean)
            .flat_map(|(a, b)| [(a[0] - b[0]) as f64, (a[1] - b[1]) as f64])
            .map(|d| d * d)
            .sum();
        assert!(report.repaired_runs >= 3, "{report:?}");
        let improvement = 10. * (err_before / err_after.max(1e-18)).log10();
        assert!(improvement > 15., "click error energy down {improvement:.1} dB");
        // Single-sample impulses are restored near-exactly.
        for at in [10000usize, 30000, 30400] {
            assert!(
                (damaged[at][0] - clean[at][0]).abs() < 0.02
                    && (damaged[at][1] - clean[at][1]).abs() < 0.02,
                "impulse at {at}: {:?} vs {:?}",
                damaged[at],
                clean[at]
            );
        }
        // Outside the repaired neighbourhoods the signal is bit-identical.
        for i in 0..48000usize {
            let near = [10000, 20012, 30000, 30400].iter().any(|c| i.abs_diff(*c) < 200);
            if !near {
                assert_eq!(damaged[i], clean[i], "sample {i}");
            }
        }
        assert!(declick(&mut clean.clone(), &Declick { threshold_sigma: 0., ..Default::default() }).is_err());
    }
    #[test]
    fn dehum_rejects_mains_harmonics_and_keeps_programme() {
        for mains in [50., 60.] {
            let mut x = sine(997., 0.1, 96000);
            for k in 1..=4 {
                for (i, f) in x.iter_mut().enumerate() {
                    let v = (0.05
                        * (2. * std::f64::consts::PI * mains * k as f64 * i as f64 / FS).sin())
                        as f32;
                    f[0] += v;
                    f[1] += v;
                }
            }
            let before: Vec<f64> = (1..=4).map(|k| goertzel_db(&x[48000..], mains * k as f64)).collect();
            dehum(&mut x, &Dehum { mains_hz: mains, ..Default::default() }).unwrap();
            for k in 1..=4 {
                let after = goertzel_db(&x[48000..], mains * k as f64);
                assert!(
                    before[k - 1] - after > 35.,
                    "{mains} Hz harmonic {k}: {:.1} -> {:.1} dBFS",
                    before[k - 1],
                    after
                );
            }
            let programme = goertzel_db(&x[48000..], 997.);
            assert!((programme + 20.).abs() < 0.15, "997 Hz at {programme:.2} dBFS");
        }
        assert!(dehum(&mut sine(997., 0.1, 4800), &Dehum { mains_hz: 55., ..Default::default() }).is_err());
    }
    /// Diálogo sintético (ráfagas armónicas con pausas) + hum de la familia
    /// dada (0 = sin hum). Verdad conocida para detección y rechazo.
    fn dialogo_con_hum(red: f64) -> Vec<[f32; 2]> {
        (0..6 * 48000)
            .map(|i| {
                let t = i as f64 / FS;
                let voz = if t % 1.5 < 1.0 {
                    (1..=6)
                        .map(|k| {
                            0.12 / k as f64
                                * (2. * std::f64::consts::PI * 220. * k as f64 * t).sin()
                        })
                        .sum::<f64>()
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
    }
    #[test]
    fn deteccion_auto_elige_50_y_60_y_rechaza_ambos() {
        for red in [50., 60.] {
            let mut x = dialogo_con_hum(red);
            let deteccion = detectar_red(&x).unwrap();
            assert_eq!(deteccion.elegida, Some(red), "{}", deteccion.motivo);
            // Rechazo medido antes/después con auto (sin declarar la red):
            // fundamental y armónicos caen >35 dB en la segunda mitad.
            let antes: Vec<f64> = (1..=4)
                .map(|k| goertzel_db(&x[144000..], red * k as f64))
                .collect();
            dehum(
                &mut x,
                &Dehum {
                    auto: true,
                    ..Default::default()
                },
            )
            .unwrap();
            for k in 1..=4 {
                let despues = goertzel_db(&x[144000..], red * k as f64);
                assert!(
                    antes[k - 1] - despues > 35.,
                    "{red} Hz armónico {k}: {:.1} -> {despues:.1} dBFS",
                    antes[k - 1]
                );
            }
            eprintln!(
                "de-hum auto {red} Hz: fundamental {:.1} -> {:.1} dBFS (rechazo {:.1} dB)",
                antes[0],
                goertzel_db(&x[144000..], red),
                antes[0] - goertzel_db(&x[144000..], red)
            );
            // El diálogo (220 Hz) sobrevive al notch auto.
            let voz = goertzel_db(&x[144000..], 220.);
            assert!(voz > -25., "voz tras de-hum auto {red} Hz: {voz:.1} dBFS");
        }
    }
    #[test]
    fn sin_hum_la_deteccion_se_abstiene_y_no_dana() {
        let x = dialogo_con_hum(0.);
        let deteccion = detectar_red(&x).unwrap();
        assert_eq!(deteccion.elegida, None, "{}", deteccion.motivo);
        let mut y = x.clone();
        dehum(
            &mut y,
            &Dehum {
                auto: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(y, x, "abstención neutra: bit a bit intacto");
        // Un grave musical sostenido entre ambas redes tampoco es hum.
        let grave = sine(55., 0.1, 6 * 48000);
        assert_eq!(detectar_red(&grave).unwrap().elegida, None);
        // Transmitir sin resolver es error, nunca adivina 50 Hz.
        assert!(DehumStream::new(&Dehum { auto: true, ..Default::default() }).is_err());
    }
    #[test]
    fn deesser_reduces_sibilance_band_and_keeps_vowel() {
        // Vowel-like harmonic stack, then the same plus a loud 8 kHz
        // sibilant tone; measure each half separately after settling.
        let mut x = Vec::with_capacity(96000);
        for i in 0..96000 {
            let vowel: f64 = (1..=10)
                .map(|k| 0.15 / k as f64 * (2. * std::f64::consts::PI * 200. * k as f64 * i as f64 / FS).sin())
                .sum();
            let sib = if i >= 48000 {
                0.3 * (2. * std::f64::consts::PI * 8000. * i as f64 / FS).sin()
            } else {
                0.
            };
            x.push([(vowel + sib) as f32, (vowel + sib) as f32]);
        }
        let vowel_before = rms(&x[24000..48000]);
        let sib_before = goertzel_db(&x[72000..], 8000.);
        let report = deess(&mut x, &Deesser::default()).unwrap();
        let vowel_after = rms(&x[24000..48000]);
        let sib_after = goertzel_db(&x[72000..], 8000.);
        assert!(
            sib_before - sib_after > 6.,
            "sibilance {sib_before:.1} -> {sib_after:.1} dBFS"
        );
        assert!(
            (20. * (vowel_after / vowel_before).log10()).abs() < 0.5,
            "vowel changed {:.2} dB",
            20. * (vowel_after / vowel_before).log10()
        );
        assert!(report.max_reduction_db > 6. && report.reduced_frames > 0);
        // Below-threshold high band passes essentially unchanged.
        let mut quiet = sine(8000., 0.005, 48000);
        let before = rms(&quiet[24000..]);
        deess(&mut quiet, &Deesser::default()).unwrap();
        let after = rms(&quiet[24000..]);
        assert!((20. * (after / before).log10()).abs() < 0.2);
        assert!(deess(&mut quiet, &Deesser { ratio: 0.5, ..Default::default() }).is_err());
    }    fn damaged_dialogue(n: usize) -> Vec<[f32; 2]> {
        let mut x = vec![[0f32; 2]; n];
        let mut s = 987_654_321u32;
        for (i, f) in x.iter_mut().enumerate() {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            let hiss = (s as f64 / u32::MAX as f64 * 2. - 1.) * 0.03;
            let t = i as f64 / FS;
            let v: f64 = (1..=8)
                .map(|k| 0.14 / k as f64 * (2. * std::f64::consts::PI * 170. * k as f64 * t).sin())
                .sum::<f64>()
                + hiss
                + 0.03 * (2. * std::f64::consts::PI * 50. * t).sin()
                + if i % 48000 > 40000 {
                    0.12 * (2. * std::f64::consts::PI * 8200. * t).sin()
                } else {
                    0.
                };
            *f = [v as f32, (v * 0.9) as f32];
        }
        for at in [1000usize, 50000, 50010, 123456] {
            if at < n {
                x[at][0] += 0.9;
                x[at][1] -= 0.8;
            }
        }
        x
    }
    fn exact_threshold(x: &[[f32; 2]], ch: usize, p: &Declick) -> f64 {
        let n = x.len();
        let residual: Vec<f64> = (0..n)
            .map(|i| {
                if i == 0 || i + 1 == n {
                    0.
                } else {
                    x[i][ch] as f64 - 0.5 * (x[i - 1][ch] as f64 + x[i + 1][ch] as f64)
                }
            })
            .collect();
        let mut sorted = residual.clone();
        let centre = median(&mut sorted);
        let mut deviations: Vec<f64> = residual.iter().map(|r| (r - centre).abs()).collect();
        let sigma = 1.4826 * median(&mut deviations);
        (p.threshold_sigma * sigma).max(p.min_residual)
    }
    #[test]
    fn streaming_dehum_deesser_bit_exact_any_partition() {
        let x = damaged_dialogue(96000);
        let mut whole = x.clone();
        dehum(&mut whole, &Dehum::default()).unwrap();
        let report_whole = deess(&mut whole, &Deesser::default()).unwrap();
        for chunk in [1usize, 7, 512, 4093, 48000] {
            let mut y = x.clone();
            let mut hum = DehumStream::new(&Dehum::default()).unwrap();
            let mut ess = DeesserStream::new(&Deesser::default()).unwrap();
            for block in y.chunks_mut(chunk) {
                hum.process(block).unwrap();
                ess.process(block).unwrap();
            }
            assert_eq!(y, whole, "chunk {chunk}");
            assert_eq!(ess.report, report_whole, "chunk {chunk}");
        }
    }
    #[test]
    fn streaming_declick_threshold_and_output_equivalence() {
        let x = damaged_dialogue(192000);
        let p = Declick::default();
        let mut stats = DeclickStats::new(&p).unwrap();
        for block in x.chunks(4093) {
            stats.feed(block).unwrap();
        }
        let state = stats.state_bytes();
        let (thresholds, bits, bins) = stats.finish(&p);
        for ch in 0..2 {
            let exact = exact_threshold(&x, ch, &p);
            let rel = (thresholds[ch] - exact).abs() / exact;
            println!(
                "declick ch{ch} threshold stream {:.6} exact {:.6} rel {:.2e} bits {bits} bins {bins} stats_state {state}",
                thresholds[ch], exact, rel
            );
            assert!(rel < 0.001, "threshold rel error {rel}");
        }
        assert_eq!(bits, 12);
        assert!(bins <= 2 * DECLICK_HISTOGRAM_CAP);
        let mut whole = x.clone();
        let whole_report = declick(&mut whole, &p).unwrap();
        for chunk in [1usize, 7, 512, 4093, 48000] {
            let mut declicker = Declicker::new(&p, thresholds).unwrap();
            let mut out = Vec::new();
            for block in x.chunks(chunk) {
                declicker.push(block, &mut out).unwrap();
                assert!(declicker.pending_frames() <= p.max_run + 16);
            }
            let report = declicker.finish(&mut out);
            assert_eq!(out.len(), x.len());
            let max_diff = out
                .iter()
                .zip(&whole)
                .flat_map(|(a, b)| [(a[0] - b[0]).abs(), (a[1] - b[1]).abs()])
                .fold(0f32, f32::max);
            println!("declick stream chunk {chunk} max_diff {max_diff:.3e} report {report:?}");
            assert!(max_diff <= 0.001, "chunk {chunk} max diff {max_diff}");
            assert_eq!(report.repaired_runs, whole_report.repaired_runs);
        }
        // Given the exact threshold the delay line is bit-exact.
        let exact = [exact_threshold(&x, 0, &p), exact_threshold(&x, 1, &p)];
        let mut declicker = Declicker::new(&p, exact).unwrap();
        let mut out = Vec::new();
        for block in x.chunks(4093) {
            declicker.push(block, &mut out).unwrap();
        }
        let report = declicker.finish(&mut out);
        assert_eq!(out, whole);
        assert_eq!(report, whole_report);
    }
    #[test]
    fn streaming_declick_edge_cases() {
        let p = Declick::default();
        // Shorter than 5 frames: passthrough, as the excerpt path.
        let x = vec![[0.5f32, -0.5], [9., 9.], [0., 0.]];
        let mut d = Declicker::new(&p, [0.01, 0.01]).unwrap();
        let mut out = Vec::new();
        d.push(&x, &mut out).unwrap();
        let report = d.finish(&mut out);
        assert_eq!(out, x);
        assert_eq!(report, DeclickReport::default());
        // Click at the very end and an over-long damaged run are skipped,
        // not repaired, matching excerpt semantics.
        let mut x = sine(440., 0.1, 4800);
        x[4798][0] += 0.9;
        for (k, f) in x[1000..1400].iter_mut().enumerate() {
            let v = if k % 2 == 0 { 0.9 } else { -0.9 };
            f[0] += v;
            f[1] += v;
        }
        let mut whole = x.clone();
        let whole_report = declick(&mut whole, &p).unwrap();
        let exact = [exact_threshold(&x, 0, &p), exact_threshold(&x, 1, &p)];
        let mut d = Declicker::new(&p, exact).unwrap();
        let mut out = Vec::new();
        for block in x.chunks(333) {
            d.push(block, &mut out).unwrap();
        }
        let report = d.finish(&mut out);
        assert_eq!(out, whole);
        assert_eq!(report, whole_report);
        assert!(report.skipped_runs >= 1, "{report:?}");
        // Invalid input is rejected per block.
        let mut d = Declicker::new(&p, [0.01, 0.01]).unwrap();
        assert!(d.push(&[[f32::NAN, 0.]], &mut Vec::new()).is_err());
        assert!(DeclickStats::new(&Declick { max_run: 0, ..p }).is_err());
    }

}
