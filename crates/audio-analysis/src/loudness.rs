//! Loudness BS.1770 único y reutilizable, multicanal sin truncar.
//!
//! Autoridad canónica del medidor en este crate: K-weighting (shelf + RLB,
//! coeficientes publicados ITU-R BS.1770-5 a 48 kHz), bloques de 400 ms con
//! salto de 100 ms, doble puerta (-70 LUFS absoluta, -10 LU relativa) y
//! loudness range EBU Tech 3342. Pesos por canal BS.1770: frontales 1.0,
//! surrounds 1.41, LFE excluido. Ningún canal se descarta en silencio: una
//! entrada cuya longitud no es múltiplo del layout se rechaza.
//!
//! Frontera declarada: `studio-runtime` conserva hoy su medidor estéreo
//! histórico (mismos coeficientes y puertas); migrarlo a esta autoridad es
//! trabajo de integración fuera de la propiedad de este paquete. Sin
//! reclamación de conformidad EBU: no se ha medido contra el corpus oficial.
#![forbid(unsafe_code)]
use douno_core::Result;
use serde::Serialize;

fn err(m: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    m.into().into()
}

const HOP: usize = 4800; // 100 ms a 48 kHz
const SHELF: [f64; 5] = [
    1.53512485958697,
    -2.69169618940638,
    1.19839281085285,
    -1.69065929318241,
    0.73248077421585,
];
const RLB: [f64; 5] = [1., -2., 1., -1.99004745483398, 0.99007225036621];

/// Layout de canales con pesos BS.1770. El orden 5.1 es L R C LFE Ls Rs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ChannelLayout {
    Mono,
    Stereo,
    Surround51,
}

impl ChannelLayout {
    pub fn channels(self) -> usize {
        match self {
            Self::Mono => 1,
            Self::Stereo => 2,
            Self::Surround51 => 6,
        }
    }
    /// Pesos de energía BS.1770 por canal (LFE = 0, excluido).
    pub fn weights(self) -> &'static [f64] {
        match self {
            Self::Mono => &[1.0],
            Self::Stereo => &[1.0, 1.0],
            Self::Surround51 => &[1.0, 1.0, 1.0, 0.0, 1.41, 1.41],
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Mono => "mono",
            Self::Stereo => "stereo",
            Self::Surround51 => "5.1",
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Filter {
    z: [f64; 2],
}
impl Filter {
    fn step(&mut self, x: f64, c: [f64; 5]) -> f64 {
        let y = c[0] * x + self.z[0];
        self.z = [c[1] * x - c[3] * y + self.z[1], c[2] * x - c[4] * y];
        y
    }
}

fn lu(e: f64) -> f64 {
    -0.691 + 10. * e.max(1e-30).log10()
}
fn mean(x: &[f64]) -> Option<f64> {
    if x.is_empty() {
        None
    } else {
        Some(x.iter().sum::<f64>() / x.len() as f64)
    }
}
fn gate(blocks: &[f64]) -> (Option<f64>, usize, usize, Option<f64>) {
    let abs: Vec<_> = blocks.iter().copied().filter(|v| lu(*v) > -70.).collect();
    let Some(avg) = mean(&abs) else {
        return (None, 0, 0, None);
    };
    let relative = lu(avg) - 10.;
    let selected: Vec<_> = abs.iter().copied().filter(|v| lu(*v) > relative).collect();
    (
        mean(&selected).map(lu),
        abs.len(),
        selected.len(),
        Some(relative),
    )
}
/// EBU Tech 3342: short-term 3 s, puerta absoluta -70, relativa -20 LU,
/// percentil 95 menos percentil 10.
fn loudness_range(hops: &[f64]) -> Option<f64> {
    let mut values: Vec<f64> = hops
        .windows(30)
        .map(|w| w.iter().sum::<f64>() / 30.)
        .filter(|e| lu(*e) > -70.)
        .collect();
    if values.len() < 2 {
        return None;
    }
    let threshold = lu(mean(&values)?) - 20.;
    values.retain(|e| lu(*e) > threshold);
    if values.len() < 2 {
        return None;
    }
    let mut loud: Vec<f64> = values.iter().map(|e| lu(*e)).collect();
    loud.sort_by(f64::total_cmp);
    let percentile = |q: f64| {
        let k = q * (loud.len() - 1) as f64;
        let i = k.floor() as usize;
        let j = k.ceil() as usize;
        loud[i] + (loud[j] - loud[i]) * (k - i as f64)
    };
    Some(percentile(0.95) - percentile(0.10))
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LoudnessReport {
    pub layout: ChannelLayout,
    pub frames: u64,
    pub integrated_lufs: Option<f64>,
    pub momentary_max_lufs: Option<f64>,
    pub short_term_max_lufs: Option<f64>,
    pub loudness_range_lu: Option<f64>,
    pub absolute_gate_blocks: usize,
    pub relative_gate_blocks: usize,
    pub complete_blocks: usize,
    pub relative_gate_lufs: Option<f64>,
}

/// Medidor en streaming por bloques: el resultado es bit-idéntico sea cual
/// sea el troceado de `feed` (el estado es por muestra, no por bloque).
pub struct LoudnessMeter {
    layout: ChannelLayout,
    filters: Vec<[Filter; 2]>,
    segment: f64,
    in_hop: usize,
    frames: u64,
    hops: Vec<f64>,
}

impl LoudnessMeter {
    pub fn new(layout: ChannelLayout) -> Self {
        Self {
            layout,
            filters: vec![[Filter::default(); 2]; layout.channels()],
            segment: 0.,
            in_hop: 0,
            frames: 0,
            hops: Vec::new(),
        }
    }
    pub fn layout(&self) -> ChannelLayout {
        self.layout
    }
    pub fn frames(&self) -> u64 {
        self.frames
    }
    /// Alimenta audio entrelazado. Rechaza longitudes no múltiplo del
    /// layout y muestras no finitas o fuera de rango, sin truncar canales.
    pub fn feed(&mut self, interleaved: &[f32]) -> Result<()> {
        let channels = self.layout.channels();
        if interleaved.len() % channels != 0 {
            return Err(err(format!(
                "Loudness input {} samples is not a multiple of {} channels ({})",
                interleaved.len(),
                channels,
                self.layout.name()
            )));
        }
        if interleaved.iter().any(|v| !v.is_finite() || v.abs() > 16.) {
            return Err(err("Invalid loudness sample"));
        }
        let weights = self.layout.weights();
        for frame in interleaved.chunks_exact(channels) {
            for (ch, v) in frame.iter().enumerate() {
                if weights[ch] == 0. {
                    continue; // LFE: excluido por BS.1770, nunca truncado a otro canal
                }
                let y = self.filters[ch][0].step(*v as f64, SHELF);
                let y = self.filters[ch][1].step(y, RLB);
                self.segment += weights[ch] * y * y;
            }
            self.frames += 1;
            self.in_hop += 1;
            if self.in_hop == HOP {
                self.hops.push(self.segment / HOP as f64);
                self.segment = 0.;
                self.in_hop = 0;
            }
        }
        Ok(())
    }
    pub fn finish(self) -> LoudnessReport {
        let blocks: Vec<_> = self
            .hops
            .windows(4)
            .map(|w| w.iter().sum::<f64>() / 4.)
            .collect();
        let (integrated, abs, rel, threshold) = gate(&blocks);
        let max_lu = |e: Option<f64>| e.filter(|v| *v > 1e-20).map(lu);
        LoudnessReport {
            layout: self.layout,
            frames: self.frames,
            integrated_lufs: integrated,
            momentary_max_lufs: max_lu(blocks.iter().copied().max_by(f64::total_cmp)),
            short_term_max_lufs: max_lu(
                self.hops
                    .windows(30)
                    .map(|w| w.iter().sum::<f64>() / 30.)
                    .max_by(f64::total_cmp),
            ),
            loudness_range_lu: loudness_range(&self.hops),
            absolute_gate_blocks: abs,
            relative_gate_blocks: rel,
            complete_blocks: blocks.len(),
            relative_gate_lufs: threshold,
        }
    }
}

/// Medida de una pasada sobre audio entrelazado, reutilizando el mismo
/// medidor en streaming (una sola implementación, un solo resultado).
pub fn measure_interleaved(interleaved: &[f32], layout: ChannelLayout) -> Result<LoudnessReport> {
    let mut meter = LoudnessMeter::new(layout);
    meter.feed(interleaved)?;
    Ok(meter.finish())
}
