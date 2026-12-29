//! Analizador de referencia sobre señal decodificada.
//!
//! Detecta cortes/escenas, clasifica transiciones inferibles por señal
//! (corte / disolvencia / fundido), resume paleta y color por plano, ritmo
//! de cortes frente a energía de audio, loudness/dinámica, aspecto,
//! cadencia y estilo de subtítulos por señal (sin OCR ni ASR).
//!
//! Límites honestos: es estadística de señal. Sin IA no hay semántica de
//! planos (no sabe qué se ve), y una disolvencia muy rápida o un paneo
//! violento pueden confundirse; los umbrales son configurables y el
//! resultado lleva la evidencia (diferencias por frame) para revisarlo.

use serde::{Deserialize, Serialize};

use crate::signal::{AudioSignal, PaletteEntry, Rational, Rgb, VideoSignal};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalyzeConfig {
    /// Diferencia media absoluta normalizada (0..=1) que marca corte duro.
    pub cut_threshold: f64,
    /// Paso mínimo por frame para considerar una transición gradual.
    pub gradual_step_min: f64,
    /// Cambio acumulado mínimo para aceptar disolvencia/fundido.
    pub gradual_total_min: f64,
    /// Luma media por debajo de la cual un mínimo local es fundido a negro.
    pub fade_black_luma: f64,
    /// Planos más cortos que esto se fusionan con el anterior (1 = off).
    pub min_shot_frames: usize,
    /// Colores por paleta (global y por plano).
    pub palette_size: usize,
}

impl Default for AnalyzeConfig {
    fn default() -> Self {
        Self {
            // 0.18: un corte que solo cambia un canal a fondo da MAD ~0.22;
            // un paso de disolvencia típico da ~0.02-0.07.
            cut_threshold: 0.18,
            gradual_step_min: 0.015,
            gradual_total_min: 0.20,
            fade_black_luma: 0.04,
            min_shot_frames: 1,
            palette_size: 5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    Cut,
    Dissolve,
    Fade,
}

/// Transición entre dos planos. `boundary_frame` es el primer frame del
/// plano entrante; en graduales es el punto medio del tramo.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Transition {
    pub kind: TransitionKind,
    pub start_frame: usize,
    pub end_frame: usize,
    pub boundary_frame: usize,
    /// Evidencia: diferencia media máxima del tramo (0..=1).
    pub peak_diff: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShotStats {
    pub start_frame: usize,
    pub end_frame: usize, // exclusivo
    pub duration_s: f64,
    pub mean_color: Rgb,
    pub palette: Vec<PaletteEntry>,
    pub luma_mean: f64,
    pub luma_std: f64,
    /// Percentiles de luma (histograma 256 cubetas): contraste del plano.
    pub luma_p05: f64,
    pub luma_p95: f64,
    pub saturation_mean: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DurationDistribution {
    pub count: usize,
    pub mean_s: f64,
    pub median_s: f64,
    pub p10_s: f64,
    pub p90_s: f64,
    pub min_s: f64,
    pub max_s: f64,
    /// Duraciones ordenadas: la distribución empírica completa, sin resumir
    /// de más; es lo que usa la métrica de similitud (Wasserstein/KS).
    pub sorted_s: Vec<f64>,
    /// Histograma con bordes fijos en segundos [0,.5,1,2,4,8,16,inf).
    pub histogram: [u32; 7],
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AudioStats {
    /// Loudness integrado aprox. BS.1770 (K-weighting + gating), LUFS.
    /// `None` si silencio / sin audio.
    pub integrated_lufs: Option<f64>,
    /// Rango de loudness aprox. (p95-p10 de corto plazo 3 s), LU.
    pub loudness_range_lu: Option<f64>,
    /// Pico de muestra en dBFS (no true-peak intermuestra).
    pub sample_peak_dbfs: Option<f64>,
    pub crest_factor_db: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RhythmStats {
    pub cuts_per_minute: f64,
    /// Energía RMS media ±100 ms alrededor de cortes / energía media total.
    /// >1: los cortes caen en momentos de más energía.
    pub cut_energy_ratio: Option<f64>,
    /// Fracción de cortes a <=80 ms de un pico local de energía (onset).
    pub cuts_on_energy_peak_fraction: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CadenceStats {
    /// Fracción de frames duplicados del anterior (diff ~0).
    pub duplicate_ratio: f64,
    /// fps efectivo tras quitar duplicados.
    pub effective_fps: f64,
    /// Patrón de repetición dominante, p.ej. "2-3" (telecine), "1" si nativo.
    pub pattern: String,
}

/// Estilo de subtítulos inferido por señal en la banda inferior:
/// posición/tamaño/contraste de píxeles tipo texto. Sin OCR: no lee nada.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SubtitleSignalStyle {
    /// Fracción de frames con señal tipo texto en banda inferior.
    pub presence_fraction: f64,
    /// Centro vertical del bloque, fracción de la altura (0 arriba).
    pub center_y_fraction: f64,
    /// Alto del bloque de texto, fracción de la altura.
    pub height_fraction: f64,
    /// Ancho del bloque, fracción del ancho.
    pub width_fraction: f64,
    /// Contraste aprox. (luma texto - luma fondo de banda) 0..=1.
    pub contrast: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReferenceAnalysis {
    pub width: u32,
    pub height: u32,
    pub aspect: Rational,
    pub fps: Rational,
    pub frame_count: usize,
    pub duration_s: f64,
    pub shots: Vec<ShotStats>,
    pub transitions: Vec<Transition>,
    pub durations: DurationDistribution,
    pub global_palette: Vec<PaletteEntry>,
    pub mean_color: Rgb,
    pub luma_mean: f64,
    pub luma_std: f64,
    pub saturation_mean: f64,
    pub audio: AudioStats,
    pub rhythm: RhythmStats,
    pub cadence: CadenceStats,
    pub subtitles: Option<SubtitleSignalStyle>,
    /// Evidencia revisable: diferencia media por frame (índice 0 = 0).
    pub frame_diffs: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AnalyzeError {
    EmptyVideo,
    BadFrameSize { frame: usize, expected: usize, got: usize },
    BadFps,
}

impl std::fmt::Display for AnalyzeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyVideo => write!(f, "vídeo sin frames"),
            Self::BadFrameSize { frame, expected, got } => {
                write!(f, "frame {frame}: {got} bytes, esperados {expected}")
            }
            Self::BadFps => write!(f, "fps inválido"),
        }
    }
}
impl std::error::Error for AnalyzeError {}

fn frame_diff(a: &[u8], b: &[u8]) -> f64 {
    if a.is_empty() {
        return 0.0;
    }
    let sum: u64 = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y) as u64).sum();
    sum as f64 / (a.len() as f64 * 255.0)
}

fn frame_mean_luma(rgb: &[u8]) -> f64 {
    if rgb.is_empty() {
        return 0.0;
    }
    let mut sum = 0.0;
    for px in rgb.chunks_exact(3) {
        sum += Rgb::new(px[0] as f64, px[1] as f64, px[2] as f64).luma();
    }
    sum / (rgb.len() / 3) as f64 / 255.0
}

/// Detecta transiciones a partir de diffs y lumas medias por frame.
fn detect_transitions(
    video: &VideoSignal,
    diffs: &[f64],
    lumas: &[f64],
    cfg: &AnalyzeConfig,
) -> Vec<Transition> {
    let n = video.frames.len();
    let mut out = Vec::new();
    let mut i = 1usize;
    while i < n {
        if diffs[i] >= cfg.cut_threshold {
            out.push(Transition {
                kind: TransitionKind::Cut,
                start_frame: i,
                end_frame: i,
                boundary_frame: i,
                peak_diff: diffs[i],
            });
            i += 1;
            continue;
        }
        if diffs[i] >= cfg.gradual_step_min {
            // Tramo gradual: pasos pequeños sostenidos.
            let start = i;
            let mut peak = diffs[i];
            while i < n && diffs[i] >= cfg.gradual_step_min && diffs[i] < cfg.cut_threshold {
                peak = peak.max(diffs[i]);
                i += 1;
            }
            let end = i - 1; // último frame con paso gradual
            if end > start {
                let total = frame_diff(
                    video.frames[start - 1].rgb,
                    video.frames[end].rgb,
                );
                let min_luma = lumas[start - 1..=end]
                    .iter()
                    .fold(f64::INFINITY, |a, &b| a.min(b));
                let ends_dark = lumas[end] <= cfg.fade_black_luma
                    || lumas[start - 1] <= cfg.fade_black_luma;
                if total >= cfg.gradual_total_min || (min_luma <= cfg.fade_black_luma && total >= cfg.gradual_total_min * 0.5) {
                    let kind = if min_luma <= cfg.fade_black_luma && (ends_dark || min_luma < lumas[start - 1].min(lumas[end]) * 0.5) {
                        TransitionKind::Fade
                    } else {
                        TransitionKind::Dissolve
                    };
                    out.push(Transition {
                        kind,
                        start_frame: start,
                        end_frame: end,
                        boundary_frame: (start + end) / 2 + 1,
                        peak_diff: peak,
                    });
                    continue;
                }
            }
            continue;
        }
        i += 1;
    }
    out
}

/// Paleta por cuantización 4 bits/canal sobre frames muestreados.
fn palette(frames: &[&[u8]], size: usize) -> Vec<PaletteEntry> {
    // 16^3 cubetas: suma RGB + conteo.
    let mut counts = vec![0u64; 4096];
    let mut sums = vec![[0u64; 3]; 4096];
    let mut total = 0u64;
    for rgb in frames {
        // Muestreo determinista: máximo ~4096 píxeles por frame.
        let px = rgb.len() / 3;
        let step = (px / 4096).max(1);
        let mut p = 0;
        while p < px {
            let (r, g, b) = (rgb[p * 3], rgb[p * 3 + 1], rgb[p * 3 + 2]);
            let idx = ((r as usize >> 4) << 8) | ((g as usize >> 4) << 4) | (b as usize >> 4);
            counts[idx] += 1;
            sums[idx][0] += r as u64;
            sums[idx][1] += g as u64;
            sums[idx][2] += b as u64;
            total += 1;
            p += step;
        }
    }
    if total == 0 {
        return Vec::new();
    }
    let mut idx: Vec<usize> = (0..4096).filter(|&i| counts[i] > 0).collect();
    idx.sort_by(|&a, &b| counts[b].cmp(&counts[a]).then(a.cmp(&b)));
    idx.truncate(size.max(1));
    idx.iter()
        .map(|&i| PaletteEntry {
            color: Rgb::new(
                sums[i][0] as f64 / counts[i] as f64 / 255.0,
                sums[i][1] as f64 / counts[i] as f64 / 255.0,
                sums[i][2] as f64 / counts[i] as f64 / 255.0,
            ),
            weight: counts[i] as f64 / total as f64,
        })
        .collect()
}

struct ColorAcc {
    n: f64,
    sum: [f64; 3],
    luma_sum: f64,
    luma_sq: f64,
    sat_sum: f64,
    luma_hist: [u64; 256],
}

impl ColorAcc {
    fn new() -> Self {
        Self {
            n: 0.0,
            sum: [0.0; 3],
            luma_sum: 0.0,
            luma_sq: 0.0,
            sat_sum: 0.0,
            luma_hist: [0; 256],
        }
    }
    fn add_frame(&mut self, rgb: &[u8]) {
        let px = rgb.len() / 3;
        let step = (px / 8192).max(1);
        let mut p = 0;
        while p < px {
            let c = Rgb::new(
                rgb[p * 3] as f64 / 255.0,
                rgb[p * 3 + 1] as f64 / 255.0,
                rgb[p * 3 + 2] as f64 / 255.0,
            );
            self.n += 1.0;
            self.sum[0] += c.r;
            self.sum[1] += c.g;
            self.sum[2] += c.b;
            let l = c.luma();
            self.luma_sum += l;
            self.luma_sq += l * l;
            self.sat_sum += c.saturation();
            self.luma_hist[((l * 255.0) as usize).min(255)] += 1;
            p += step;
        }
    }
    fn mean_color(&self) -> Rgb {
        if self.n == 0.0 {
            return Rgb::new(0.0, 0.0, 0.0);
        }
        Rgb::new(self.sum[0] / self.n, self.sum[1] / self.n, self.sum[2] / self.n)
    }
    fn luma_mean(&self) -> f64 {
        if self.n == 0.0 { 0.0 } else { self.luma_sum / self.n }
    }
    fn luma_std(&self) -> f64 {
        if self.n == 0.0 {
            return 0.0;
        }
        let m = self.luma_mean();
        (self.luma_sq / self.n - m * m).max(0.0).sqrt()
    }
    fn luma_percentile(&self, q: f64) -> f64 {
        if self.n == 0.0 {
            return 0.0;
        }
        let target = q * self.n;
        let mut acc = 0.0;
        for (i, &c) in self.luma_hist.iter().enumerate() {
            acc += c as f64;
            if acc >= target {
                return i as f64 / 255.0;
            }
        }
        1.0
    }
}

pub fn duration_distribution(mut durations: Vec<f64>) -> DurationDistribution {
    durations.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let count = durations.len();
    let quantile = |q: f64| -> f64 {
        if count == 0 {
            return 0.0;
        }
        let pos = q * (count - 1) as f64;
        let lo = pos.floor() as usize;
        let hi = (lo + 1).min(count - 1);
        durations[lo] + (durations[hi] - durations[lo]) * (pos - lo as f64)
    };
    let edges = [0.5, 1.0, 2.0, 4.0, 8.0, 16.0];
    let mut histogram = [0u32; 7];
    for &d in &durations {
        let bucket = edges.iter().filter(|&&e| d >= e).count();
        histogram[bucket] += 1;
    }
    DurationDistribution {
        count,
        mean_s: if count == 0 {
            0.0
        } else {
            durations.iter().sum::<f64>() / count as f64
        },
        median_s: quantile(0.5),
        p10_s: quantile(0.1),
        p90_s: quantile(0.9),
        min_s: durations.first().copied().unwrap_or(0.0),
        max_s: durations.last().copied().unwrap_or(0.0),
        sorted_s: durations,
        histogram,
    }
}

// --- Audio: loudness tipo BS.1770 simplificado pero con K-weighting ---

/// Biquad DF1.
#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn process(&mut self, input: f64) -> f64 {
        let out = self.b[0] * input + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x[1] = self.x[0];
        self.x[0] = input;
        self.y[1] = self.y[0];
        self.y[0] = out;
        out
    }
}

/// Filtros K de BS.1770 parametrizados por fs (fórmulas de la spec / libebur128).
fn k_weighting(fs: f64) -> (Biquad, Biquad) {
    // Etapa 1: shelf.
    let f0 = 1681.974450955533;
    let g = 3.999843853973347;
    let q = 0.7071752369554196;
    let k = (std::f64::consts::PI * f0 / fs).tan();
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = Biquad {
        b: [
            (vh + vb * k / q + k * k) / a0,
            2.0 * (k * k - vh) / a0,
            (vh - vb * k / q + k * k) / a0,
        ],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        x: [0.0; 2],
        y: [0.0; 2],
    };
    // Etapa 2: pasa-altos.
    let f0 = 38.13547087602444;
    let q = 0.5003270373238773;
    let k = (std::f64::consts::PI * f0 / fs).tan();
    let a0 = 1.0 + k / q + k * k;
    let hp = Biquad {
        b: [1.0 / a0, -2.0 / a0, 1.0 / a0],
        a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
        x: [0.0; 2],
        y: [0.0; 2],
    };
    (shelf, hp)
}

/// Energía K-ponderada por muestra (suma de canales, pesos 1.0 L/R/C;
/// surround 1.41 no se distingue: se documenta como aproximación).
fn k_weighted_energy(audio: &AudioSignal) -> Vec<f64> {
    let ch = audio.channels.max(1) as usize;
    let frames = audio.pcm.len() / ch;
    let mut filters: Vec<(Biquad, Biquad)> = (0..ch)
        .map(|_| k_weighting(audio.sample_rate as f64))
        .collect();
    let mut energy = Vec::with_capacity(frames);
    for f in 0..frames {
        let mut sum = 0.0;
        for (c, (shelf, hp)) in filters.iter_mut().enumerate() {
            let x = audio.pcm[f * ch + c] as f64;
            let y = hp.process(shelf.process(x));
            sum += y * y;
        }
        energy.push(sum);
    }
    energy
}

fn block_loudness(energy: &[f64], block: usize, hop: usize) -> Vec<f64> {
    if energy.len() < block || block == 0 {
        if energy.is_empty() {
            return Vec::new();
        }
        let mean = energy.iter().sum::<f64>() / energy.len() as f64;
        return vec![-0.691 + 10.0 * mean.max(1e-12).log10()];
    }
    let mut out = Vec::new();
    let mut start = 0;
    while start + block <= energy.len() {
        let mean = energy[start..start + block].iter().sum::<f64>() / block as f64;
        out.push(-0.691 + 10.0 * mean.max(1e-12).log10());
        start += hop.max(1);
    }
    out
}

pub fn analyze_audio(audio: Option<&AudioSignal>) -> AudioStats {
    let none = AudioStats {
        integrated_lufs: None,
        loudness_range_lu: None,
        sample_peak_dbfs: None,
        crest_factor_db: None,
    };
    let Some(audio) = audio else { return none };
    if audio.pcm.is_empty() || audio.sample_rate == 0 || audio.channels == 0 {
        return none;
    }
    let peak = audio.pcm.iter().fold(0.0f32, |a, &b| a.max(b.abs())) as f64;
    if peak <= 0.0 {
        return none;
    }
    let energy = k_weighted_energy(audio);
    let fs = audio.sample_rate as usize;
    // Integrado: bloques 400 ms, salto 100 ms, gate absoluto -70 y relativo -10.
    let blocks = block_loudness(&energy, fs * 2 / 5, fs / 10);
    let gated: Vec<f64> = blocks.iter().copied().filter(|&l| l > -70.0).collect();
    let integrated = if gated.is_empty() {
        None
    } else {
        let mean_e = gated.iter().map(|l| 10f64.powf((l + 0.691) / 10.0)).sum::<f64>()
            / gated.len() as f64;
        let ungated = -0.691 + 10.0 * mean_e.log10();
        let rel: Vec<f64> = gated.iter().copied().filter(|&l| l > ungated - 10.0).collect();
        if rel.is_empty() {
            Some(ungated)
        } else {
            let e = rel.iter().map(|l| 10f64.powf((l + 0.691) / 10.0)).sum::<f64>()
                / rel.len() as f64;
            Some(-0.691 + 10.0 * e.log10())
        }
    };
    // LRA aprox: corto plazo 3 s, gate -70 / relativo -20, p95-p10.
    let st = block_loudness(&energy, fs * 3, fs / 10);
    let lra = {
        let g: Vec<f64> = st.iter().copied().filter(|&l| l > -70.0).collect();
        if g.len() < 2 {
            None
        } else {
            let mean_e = g.iter().map(|l| 10f64.powf((l + 0.691) / 10.0)).sum::<f64>()
                / g.len() as f64;
            let ungated = -0.691 + 10.0 * mean_e.log10();
            let mut rel: Vec<f64> =
                g.iter().copied().filter(|&l| l > ungated - 20.0).collect();
            if rel.len() < 2 {
                None
            } else {
                rel.sort_by(|a, b| a.partial_cmp(b).unwrap());
                let q = |p: f64| rel[((rel.len() - 1) as f64 * p).round() as usize];
                Some((q(0.95) - q(0.10)).max(0.0))
            }
        }
    };
    let rms = (audio.pcm.iter().map(|&x| (x as f64).powi(2)).sum::<f64>()
        / audio.pcm.len() as f64)
        .sqrt();
    AudioStats {
        integrated_lufs: integrated,
        loudness_range_lu: lra,
        sample_peak_dbfs: Some(20.0 * peak.log10()),
        crest_factor_db: if rms > 0.0 {
            Some(20.0 * (peak / rms).log10())
        } else {
            None
        },
    }
}

/// Envolvente RMS por ventana (para ritmo corte/energía).
fn energy_envelope(audio: &AudioSignal, window_s: f64) -> Vec<f64> {
    let ch = audio.channels.max(1) as usize;
    let win = ((audio.sample_rate as f64 * window_s) as usize).max(1);
    let frames = audio.pcm.len() / ch;
    let mut out = Vec::new();
    let mut start = 0;
    while start < frames {
        let end = (start + win).min(frames);
        let mut sum = 0.0;
        for f in start..end {
            for c in 0..ch {
                sum += (audio.pcm[f * ch + c] as f64).powi(2);
            }
        }
        out.push((sum / ((end - start) * ch) as f64).sqrt());
        start = end;
    }
    out
}

fn rhythm(
    transitions: &[Transition],
    fps: f64,
    duration_s: f64,
    audio: Option<&AudioSignal>,
) -> RhythmStats {
    let cuts_per_minute = if duration_s > 0.0 {
        transitions.len() as f64 / duration_s * 60.0
    } else {
        0.0
    };
    let (mut ratio, mut on_peak) = (None, None);
    if let Some(audio) = audio
        && !transitions.is_empty() && audio.sample_rate > 0 {
            let env = energy_envelope(audio, 0.01); // ventanas de 10 ms
            if !env.is_empty() {
                let mean = env.iter().sum::<f64>() / env.len() as f64;
                if mean > 0.0 {
                    let mut cut_sum = 0.0;
                    let mut hits = 0usize;
                    // Picos locales de energía (onsets aprox).
                    let mut peaks: Vec<f64> = Vec::new();
                    for i in 1..env.len().saturating_sub(1) {
                        if env[i] > env[i - 1] && env[i] >= env[i + 1] && env[i] > mean {
                            peaks.push(i as f64 * 0.01);
                        }
                    }
                    for t in transitions {
                        let tc = t.boundary_frame as f64 / fps;
                        let lo = ((tc - 0.1).max(0.0) / 0.01) as usize;
                        let hi = (((tc + 0.1) / 0.01) as usize).min(env.len());
                        if hi > lo {
                            cut_sum += env[lo..hi].iter().sum::<f64>() / (hi - lo) as f64;
                        }
                        if peaks.iter().any(|&p| (p - tc).abs() <= 0.08) {
                            hits += 1;
                        }
                    }
                    ratio = Some(cut_sum / transitions.len() as f64 / mean);
                    on_peak = Some(hits as f64 / transitions.len() as f64);
                }
            }
        }
    RhythmStats {
        cuts_per_minute,
        cut_energy_ratio: ratio,
        cuts_on_energy_peak_fraction: on_peak,
    }
}

fn cadence(diffs: &[f64], fps: f64) -> CadenceStats {
    if diffs.len() <= 1 {
        return CadenceStats {
            duplicate_ratio: 0.0,
            effective_fps: fps,
            pattern: "1".to_string(),
        };
    }
    let dup = diffs[1..].iter().filter(|&&d| d < 0.001).count();
    let ratio = dup as f64 / (diffs.len() - 1) as f64;
    // Rachas de frames idénticos: longitudes de cada frame único.
    let mut runs: Vec<usize> = Vec::new();
    let mut run = 1usize;
    for &d in &diffs[1..] {
        if d < 0.001 {
            run += 1;
        } else {
            runs.push(run);
            run = 1;
        }
    }
    runs.push(run);
    // Patrón dominante: par (a,b) alternante más frecuente si cubre >60%.
    let pattern = if ratio < 0.02 {
        "1".to_string()
    } else {
        let mut best = (0usize, 0usize, 0usize);
        for a in 1..=4usize {
            for b in 1..=4usize {
                if a == b {
                    continue;
                }
                let hits = runs
                    .windows(2)
                    .filter(|w| (w[0] == a && w[1] == b) || (w[0] == b && w[1] == a))
                    .count();
                if hits > best.0 {
                    best = (hits, a.min(b), a.max(b));
                }
            }
        }
        if runs.len() > 2 && best.0 as f64 > 0.6 * (runs.len() - 1) as f64 {
            format!("{}-{}", best.1, best.2)
        } else {
            let mean_run = runs.iter().sum::<usize>() as f64 / runs.len() as f64;
            format!("~{mean_run:.1}")
        }
    };
    CadenceStats {
        duplicate_ratio: ratio,
        effective_fps: fps * (1.0 - ratio),
        pattern,
    }
}

/// Señal tipo subtítulo: píxeles muy claros en banda inferior (último 30%)
/// agrupados en filas concentradas, sobre fondo más oscuro.
fn subtitle_signal(video: &VideoSignal) -> Option<SubtitleSignalStyle> {
    let (w, h) = (video.width as usize, video.height as usize);
    if w == 0 || h < 8 || video.frames.is_empty() {
        return None;
    }
    let band_top = h * 70 / 100;
    let mut present = 0usize;
    let (mut cy_sum, mut height_sum, mut width_sum, mut contrast_sum) = (0.0, 0.0, 0.0, 0.0);
    // Muestreo determinista de hasta 120 frames.
    let step = (video.frames.len() / 120).max(1);
    let mut sampled = 0usize;
    let mut fi = 0;
    while fi < video.frames.len() {
        sampled += 1;
        let rgb = video.frames[fi].rgb;
        let mut row_bright = vec![0usize; h];
        let (mut min_x, mut max_x) = (w, 0usize);
        let mut bright = 0usize;
        let mut band_luma_sum = 0.0;
        let mut band_px = 0usize;
        for (y, row) in row_bright.iter_mut().enumerate().skip(band_top) {
            for x in 0..w {
                let i = (y * w + x) * 3;
                let l = Rgb::new(rgb[i] as f64, rgb[i + 1] as f64, rgb[i + 2] as f64).luma() / 255.0;
                band_luma_sum += l;
                band_px += 1;
                if l > 0.82 {
                    *row += 1;
                    bright += 1;
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                }
            }
        }
        let band_px_f = band_px as f64;
        let frac = bright as f64 / band_px_f;
        // Texto: algo de blanco, ni nada ni banda entera blanca.
        if (0.0005..=0.25).contains(&frac) {
            let rows: Vec<usize> = (band_top..h)
                .filter(|&y| row_bright[y] as f64 > 0.005 * w as f64)
                .collect();
            if let (Some(&top), Some(&bottom)) = (rows.first(), rows.last()) {
                let block_h = bottom + 1 - top;
                // Bloque concentrado: no ocupa toda la banda.
                if block_h as f64 <= 0.22 * h as f64 {
                    present += 1;
                    cy_sum += (top + bottom) as f64 / 2.0 / h as f64;
                    height_sum += block_h as f64 / h as f64;
                    width_sum += (max_x + 1 - min_x) as f64 / w as f64;
                    let bg = (band_luma_sum - bright as f64 * 0.95) / (band_px_f - bright as f64).max(1.0);
                    contrast_sum += (0.95 - bg).clamp(0.0, 1.0);
                }
            }
        }
        fi += step;
    }
    if present == 0 || (present as f64) < 0.1 * sampled as f64 {
        return None;
    }
    let n = present as f64;
    Some(SubtitleSignalStyle {
        presence_fraction: present as f64 / sampled as f64,
        center_y_fraction: cy_sum / n,
        height_fraction: height_sum / n,
        width_fraction: width_sum / n,
        contrast: contrast_sum / n,
    })
}

pub fn analyze_reference(
    video: &VideoSignal,
    audio: Option<&AudioSignal>,
    cfg: &AnalyzeConfig,
) -> Result<ReferenceAnalysis, AnalyzeError> {
    if video.frames.is_empty() {
        return Err(AnalyzeError::EmptyVideo);
    }
    if video.fps.num == 0 || video.fps.den == 0 {
        return Err(AnalyzeError::BadFps);
    }
    let expected = video.width as usize * video.height as usize * 3;
    for (i, f) in video.frames.iter().enumerate() {
        if f.rgb.len() != expected {
            return Err(AnalyzeError::BadFrameSize {
                frame: i,
                expected,
                got: f.rgb.len(),
            });
        }
    }
    let fps = video.fps.as_f64();
    let n = video.frames.len();
    let mut diffs = vec![0.0; n];
    let mut lumas = vec![0.0; n];
    for i in 0..n {
        lumas[i] = frame_mean_luma(video.frames[i].rgb);
        if i > 0 {
            diffs[i] = frame_diff(video.frames[i - 1].rgb, video.frames[i].rgb);
        }
    }
    let mut transitions = detect_transitions(video, &diffs, &lumas, cfg);
    // Fusionar planos demasiado cortos (destellos) con el anterior.
    if cfg.min_shot_frames > 1 {
        let mut kept = Vec::new();
        let mut last_boundary = 0usize;
        for t in transitions {
            if t.boundary_frame.saturating_sub(last_boundary) >= cfg.min_shot_frames
                && n - t.boundary_frame >= cfg.min_shot_frames
            {
                last_boundary = t.boundary_frame;
                kept.push(t);
            }
        }
        transitions = kept;
    }
    let mut boundaries: Vec<usize> = vec![0];
    boundaries.extend(transitions.iter().map(|t| t.boundary_frame));
    boundaries.push(n);
    boundaries.sort_unstable();
    boundaries.dedup();

    let mut shots = Vec::new();
    let mut global = ColorAcc::new();
    for w in boundaries.windows(2) {
        let (start, end) = (w[0], w[1]);
        if end <= start {
            continue;
        }
        let mut acc = ColorAcc::new();
        // Muestreo de frames del plano para color (máx 60, determinista).
        let step = ((end - start) / 60).max(1);
        let mut sampled_frames: Vec<&[u8]> = Vec::new();
        let mut i = start;
        while i < end {
            acc.add_frame(video.frames[i].rgb);
            global.add_frame(video.frames[i].rgb);
            sampled_frames.push(video.frames[i].rgb);
            i += step;
        }
        shots.push(ShotStats {
            start_frame: start,
            end_frame: end,
            duration_s: (end - start) as f64 / fps,
            mean_color: acc.mean_color(),
            palette: palette(&sampled_frames, cfg.palette_size),
            luma_mean: acc.luma_mean(),
            luma_std: acc.luma_std(),
            luma_p05: acc.luma_percentile(0.05),
            luma_p95: acc.luma_percentile(0.95),
            saturation_mean: if acc.n == 0.0 { 0.0 } else { acc.sat_sum / acc.n },
        });
    }
    let all_sampled: Vec<&[u8]> = {
        let step = (n / 240).max(1);
        (0..n).step_by(step).map(|i| video.frames[i].rgb).collect()
    };
    let durations = duration_distribution(shots.iter().map(|s| s.duration_s).collect());
    Ok(ReferenceAnalysis {
        width: video.width,
        height: video.height,
        aspect: video.aspect(),
        fps: video.fps,
        frame_count: n,
        duration_s: video.duration_s(),
        rhythm: rhythm(&transitions, fps, video.duration_s(), audio),
        cadence: cadence(&diffs, fps),
        subtitles: subtitle_signal(video),
        audio: analyze_audio(audio),
        shots,
        transitions,
        durations,
        global_palette: palette(&all_sampled, cfg.palette_size),
        mean_color: global.mean_color(),
        luma_mean: global.luma_mean(),
        luma_std: global.luma_std(),
        saturation_mean: if global.n == 0.0 {
            0.0
        } else {
            global.sat_sum / global.n
        },
        frame_diffs: diffs,
    })
}
