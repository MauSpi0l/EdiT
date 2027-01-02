//! Audio por bloques en tiempo real: nodos con latencia/cola declaradas,
//! automatización por muestra, grafo de buses (DAG) con inserts y sends
//! compensados en latencia (PDC) y multicanal sin truncar.
//!
//! Contrato de la ruta caliente (`begin_block`/`write_input`/`process`/
//! `output`): sin asignación de memoria, sin Mutex, sin E/S y sin pánicos
//! por entrada válida; todo el estado (buffers por bus, líneas de retardo
//! de compensación, estado de inserts) se preasigna en `compile`. La
//! medición de asignaciones y coste por bloque vive en
//! `tests/realtime_callback.rs`. La certificación contra un dispositivo de
//! audio físico es NOT_MEASURED: no hay backend de dispositivo medido en
//! este entorno y no se inventa un verde.
//!
//! PDC: cada bus alinea a muestra todos los caminos que llegan a él
//! (sends pre/post-insert/post-fader y entrada externa) retardando los
//! caminos cortos hasta la latencia del camino más largo; la latencia
//! total del grafo es la del máster. Un impulso por dos caminos de distinta
//! latencia llega una sola vez, sumado y alineado (test de oráculo).
#![forbid(unsafe_code)]
use crate::loudness::ChannelLayout;
use douno_core::Result;

fn err(m: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    m.into().into()
}

// ---------------------------------------------------------------------------
// Automatización por muestra
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveShape {
    /// Mantiene el valor hasta el siguiente punto.
    Hold,
    /// Interpolación lineal entre puntos, exacta en cada muestra.
    Linear,
    /// Smoothstep (3t²-2t³) entre puntos: derivada cero en los extremos.
    Smooth,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutomationPoint {
    pub sample: u64,
    pub value: f64,
    /// Forma del segmento desde este punto hasta el siguiente.
    pub shape: CurveShape,
}

/// Curva de automatización evaluable por muestra absoluta. Antes del primer
/// punto vale el primero; después del último, el último.
#[derive(Clone, Debug, PartialEq)]
pub struct AutomationCurve {
    points: Vec<AutomationPoint>,
}

impl AutomationCurve {
    pub fn new(points: Vec<AutomationPoint>) -> Result<Self> {
        if points.is_empty() {
            return Err(err("Automation curve needs at least one point"));
        }
        if points.iter().any(|p| !p.value.is_finite()) {
            return Err(err("Automation value is not finite"));
        }
        if points.windows(2).any(|w| w[1].sample <= w[0].sample) {
            return Err(err("Automation points must be strictly increasing"));
        }
        Ok(Self { points })
    }
    pub fn constant(value: f64) -> Self {
        Self {
            points: vec![AutomationPoint {
                sample: 0,
                value,
                shape: CurveShape::Hold,
            }],
        }
    }
    pub fn is_constant(&self, value: f64) -> bool {
        self.points.iter().all(|p| p.value == value)
    }
    /// Valor exacto en la muestra absoluta `sample`. Sin asignación.
    pub fn value_at(&self, sample: u64) -> f64 {
        let idx = self.points.partition_point(|p| p.sample <= sample);
        if idx == 0 {
            return self.points[0].value;
        }
        let a = self.points[idx - 1];
        if idx == self.points.len() || a.shape == CurveShape::Hold {
            return a.value;
        }
        let b = self.points[idx];
        let t = (sample - a.sample) as f64 / (b.sample - a.sample) as f64;
        let t = match a.shape {
            CurveShape::Linear => t,
            CurveShape::Smooth => t * t * (3.0 - 2.0 * t),
            CurveShape::Hold => 0.0,
        };
        a.value + (b.value - a.value) * t
    }
}

// ---------------------------------------------------------------------------
// Nodos
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct ProcessCtx {
    /// Muestra absoluta del primer frame del bloque.
    pub start_sample: u64,
    pub channels: usize,
}

/// Nodo de audio por bloques. `process` trabaja en sitio sobre audio
/// entrelazado y no debe asignar memoria ni bloquear: es la ruta caliente.
/// `snapshot`/`restore` serializan el estado exacto (bits IEEE) fuera de
/// la ruta caliente; restaurar y continuar es bit-idéntico a no parar.
pub trait AudioNode: Send {
    fn name(&self) -> &'static str;
    fn channels(&self) -> usize;
    /// Latencia algorítmica declarada, en muestras (para PDC).
    fn latency_samples(&self) -> usize;
    /// Cola declarada: muestras que la salida sigue sonando tras silencio.
    fn tail_samples(&self) -> usize;
    fn process(&mut self, block: &mut [f32], ctx: &ProcessCtx);
    /// Enlaza nodos por frame (ganancia) a los canales del bus al insertar.
    fn bind_channels(&mut self, _channels: usize) {}
    fn snapshot(&self) -> Vec<u64>;
    fn restore(&mut self, state: &[u64]) -> Result<()>;
}

/// Ganancia con automatización por muestra (sin cuantizar a bloque).
pub struct GainNode {
    curve: AutomationCurve,
    channels: usize,
}
impl GainNode {
    pub fn new(curve: AutomationCurve) -> Self {
        Self { curve, channels: 0 }
    }
}
impl AudioNode for GainNode {
    fn name(&self) -> &'static str {
        "gain"
    }
    fn channels(&self) -> usize {
        self.channels
    }
    fn latency_samples(&self) -> usize {
        0
    }
    fn tail_samples(&self) -> usize {
        0
    }
    fn bind_channels(&mut self, channels: usize) {
        self.channels = channels;
    }
    fn process(&mut self, block: &mut [f32], ctx: &ProcessCtx) {
        if self.curve.is_constant(1.0) {
            return;
        }
        for (i, frame) in block.chunks_exact_mut(ctx.channels).enumerate() {
            let g = self.curve.value_at(ctx.start_sample + i as u64) as f32;
            for v in frame {
                *v *= g;
            }
        }
    }
    fn snapshot(&self) -> Vec<u64> {
        Vec::new()
    }
    fn restore(&mut self, state: &[u64]) -> Result<()> {
        if state.is_empty() {
            Ok(())
        } else {
            Err(err("Gain node snapshot must be empty"))
        }
    }
}

/// Línea de retardo pura: su latencia declarada es el retardo, así que el
/// PDC alinea los demás caminos contra él (modelo de un insert con
/// lookahead). Estado preasignado; proceso sin asignación.
pub struct DelayNode {
    delay: usize,
    channels: usize,
    ring: Vec<f32>,
    pos: usize,
}
impl DelayNode {
    pub fn new(delay: usize, channels: usize) -> Self {
        Self {
            delay,
            channels,
            ring: vec![0.0; delay * channels],
            pos: 0,
        }
    }
}
impl AudioNode for DelayNode {
    fn name(&self) -> &'static str {
        "delay"
    }
    fn channels(&self) -> usize {
        self.channels
    }
    fn latency_samples(&self) -> usize {
        self.delay
    }
    fn tail_samples(&self) -> usize {
        self.delay
    }
    fn process(&mut self, block: &mut [f32], ctx: &ProcessCtx) {
        if self.delay == 0 {
            return;
        }
        for frame in block.chunks_exact_mut(ctx.channels) {
            let at = self.pos * self.channels;
            for (c, v) in frame.iter_mut().enumerate() {
                std::mem::swap(v, &mut self.ring[at + c]);
            }
            self.pos = (self.pos + 1) % self.delay;
        }
    }
    fn snapshot(&self) -> Vec<u64> {
        let mut out = Vec::with_capacity(1 + self.ring.len());
        out.push(self.pos as u64);
        out.extend(self.ring.iter().map(|v| v.to_bits() as u64));
        out
    }
    fn restore(&mut self, state: &[u64]) -> Result<()> {
        if state.len() != 1 + self.ring.len() || state[0] as usize >= self.delay.max(1) {
            return Err(err("Invalid delay snapshot"));
        }
        self.pos = state[0] as usize;
        for (dst, bits) in self.ring.iter_mut().zip(&state[1..]) {
            *dst = f32::from_bits(*bits as u32);
            if !dst.is_finite() {
                return Err(err("Non-finite delay snapshot"));
            }
        }
        Ok(())
    }
}

/// Biquad RBJ por canal (peaking / highpass), estado f64 por canal.
/// Latencia 0; cola estimada por el radio de polo hasta -120 dB.
pub struct BiquadNode {
    coeffs: [f64; 5], // b0 b1 b2 a1 a2 (a0 normalizado)
    state: Vec<[f64; 2]>,
    tail: usize,
}
impl BiquadNode {
    fn build(coeffs: [f64; 5], channels: usize, sample_rate: u32) -> Self {
        let radius = coeffs[4].abs().sqrt();
        let tail = if radius > 0.0 && radius < 1.0 {
            ((1e-6f64).ln() / radius.ln()).ceil() as usize
        } else {
            0
        }
        .min(sample_rate as usize * 2);
        Self {
            coeffs,
            state: vec![[0.0; 2]; channels],
            tail,
        }
    }
    pub fn peaking(hz: f64, q: f64, db: f64, channels: usize, sample_rate: u32) -> Result<Self> {
        if !(20.0..=20_000.0).contains(&hz)
            || !(0.25..=12.0).contains(&q)
            || !(-24.0..=24.0).contains(&db)
            || channels == 0
        {
            return Err(err("Invalid peaking parameters"));
        }
        if db == 0.0 {
            return Ok(Self::build([1., 0., 0., 0., 0.], channels, sample_rate));
        }
        let w = 2. * std::f64::consts::PI * hz / sample_rate as f64;
        let (c, alpha) = (w.cos(), w.sin() / (2. * q));
        let a = 10f64.powf(db / 40.);
        let a0 = 1. + alpha / a;
        Ok(Self::build(
            [
                (1. + alpha * a) / a0,
                -2. * c / a0,
                (1. - alpha * a) / a0,
                -2. * c / a0,
                (1. - alpha / a) / a0,
            ],
            channels,
            sample_rate,
        ))
    }
    pub fn highpass(hz: f64, channels: usize, sample_rate: u32) -> Result<Self> {
        if !(10.0..=1_000.0).contains(&hz) || channels == 0 {
            return Err(err("Invalid highpass parameters"));
        }
        let w = 2. * std::f64::consts::PI * hz / sample_rate as f64;
        let (c, alpha) = (w.cos(), w.sin() / std::f64::consts::SQRT_2);
        let a0 = 1. + alpha;
        Ok(Self::build(
            [
                (1. + c) / 2. / a0,
                -(1. + c) / a0,
                (1. + c) / 2. / a0,
                -2. * c / a0,
                (1. - alpha) / a0,
            ],
            channels,
            sample_rate,
        ))
    }
}
impl AudioNode for BiquadNode {
    fn name(&self) -> &'static str {
        "biquad"
    }
    fn channels(&self) -> usize {
        self.state.len()
    }
    fn latency_samples(&self) -> usize {
        0
    }
    fn tail_samples(&self) -> usize {
        self.tail
    }
    fn process(&mut self, block: &mut [f32], ctx: &ProcessCtx) {
        let [b0, b1, b2, a1, a2] = self.coeffs;
        for frame in block.chunks_exact_mut(ctx.channels) {
            for (c, v) in frame.iter_mut().enumerate() {
                let x = *v as f64;
                let z = &mut self.state[c];
                let y = b0 * x + z[0];
                z[0] = b1 * x - a1 * y + z[1];
                z[1] = b2 * x - a2 * y;
                if z[0].abs() < 1e-24 {
                    z[0] = 0.;
                }
                if z[1].abs() < 1e-24 {
                    z[1] = 0.;
                }
                *v = y as f32;
            }
        }
    }
    fn snapshot(&self) -> Vec<u64> {
        self.state
            .iter()
            .flat_map(|z| z.iter().map(|v| v.to_bits()))
            .collect()
    }
    fn restore(&mut self, state: &[u64]) -> Result<()> {
        if state.len() != self.state.len() * 2 {
            return Err(err("Invalid biquad snapshot"));
        }
        for (z, pair) in self.state.iter_mut().zip(state.chunks_exact(2)) {
            *z = [f64::from_bits(pair[0]), f64::from_bits(pair[1])];
            if z.iter().any(|v| !v.is_finite() || v.abs() > 1e15) {
                return Err(err("Non-finite biquad snapshot"));
            }
        }
        Ok(())
    }
}


// ---------------------------------------------------------------------------
// EQ / compresor / puerta como nodos de bus (apartado 5). Antes solo
// vivían en la cadena `audio_dsp::Chain` de pista; como inserts del
// grafo de buses no existían. Detector enlazado entre canales (el
// máximo manda), estado serializable bit a bit como el resto.
// ---------------------------------------------------------------------------

/// EQ paramétrico: cadena de bandas peaking RBJ existentes.
pub struct EqNode { bandas: Vec<BiquadNode>, canales: usize }
impl EqNode {
    pub fn new(bandas: &[(f64, f64, f64)], channels: usize, sample_rate: u32) -> Result<Self> {
        if bandas.is_empty() || bandas.len() > 8 || channels == 0 {
            return Err(err("EQ: 1..=8 bandas y canales > 0"));
        }
        let mut v = Vec::with_capacity(bandas.len());
        for &(hz, q, db) in bandas { v.push(BiquadNode::peaking(hz, q, db, channels, sample_rate)?); }
        Ok(Self { bandas: v, canales: channels })
    }
}
impl AudioNode for EqNode {
    fn name(&self) -> &'static str { "eq" }
    fn channels(&self) -> usize { self.canales }
    fn latency_samples(&self) -> usize { 0 }
    fn tail_samples(&self) -> usize { self.bandas.iter().map(|b| b.tail_samples()).max().unwrap_or(0) }
    fn process(&mut self, block: &mut [f32], ctx: &ProcessCtx) {
        for b in &mut self.bandas { b.process(block, ctx); }
    }
    fn snapshot(&self) -> Vec<u64> { self.bandas.iter().flat_map(|b| b.snapshot()).collect() }
    fn restore(&mut self, state: &[u64]) -> Result<()> {
        let por = self.canales * 2;
        if state.len() != por * self.bandas.len() { return Err(err("Invalid EQ snapshot")); }
        for (b, trozo) in self.bandas.iter_mut().zip(state.chunks_exact(por)) { b.restore(trozo)?; }
        Ok(())
    }
}

fn coef_ms(ms: f64, sample_rate: u32) -> f64 {
    if ms <= 0.0 { 0.0 } else { (-1.0 / (ms * 0.001 * sample_rate as f64)).exp() }
}

/// Compresor con detector de pico enlazado, rodilla suave y makeup.
pub struct CompressorNode {
    umbral_db: f64, ratio: f64, rodilla_db: f64, makeup: f64,
    ataque: f64, liberacion: f64, canales: usize,
    reduccion_db: f64, // estado: GR suavizada (<=0)
}
impl CompressorNode {
    pub fn new(umbral_db: f64, ratio: f64, rodilla_db: f64, ataque_ms: f64,
               liberacion_ms: f64, makeup_db: f64, channels: usize, sample_rate: u32) -> Result<Self> {
        if !(-60.0..=0.0).contains(&umbral_db) || !(1.0..=20.0).contains(&ratio)
            || !(0.0..=24.0).contains(&rodilla_db) || !(0.0..=500.0).contains(&ataque_ms)
            || !(1.0..=2000.0).contains(&liberacion_ms) || !(-12.0..=24.0).contains(&makeup_db)
            || channels == 0 {
            return Err(err("Compresor: parámetros fuera de rango declarado"));
        }
        Ok(Self { umbral_db, ratio, rodilla_db, makeup: 10f64.powf(makeup_db / 20.),
            ataque: coef_ms(ataque_ms, sample_rate), liberacion: coef_ms(liberacion_ms, sample_rate),
            canales: channels, reduccion_db: 0.0 })
    }
    /// Reducción objetivo (dB, <=0) para un nivel de entrada en dBFS.
    fn objetivo(&self, nivel_db: f64) -> f64 {
        let sobre = nivel_db - self.umbral_db;
        let pendiente = 1.0 / self.ratio - 1.0;
        if self.rodilla_db > 0.0 && sobre.abs() < self.rodilla_db / 2.0 {
            pendiente * (sobre + self.rodilla_db / 2.0).powi(2) / (2.0 * self.rodilla_db)
        } else if sobre > 0.0 { pendiente * sobre } else { 0.0 }
    }
}
impl AudioNode for CompressorNode {
    fn name(&self) -> &'static str { "compresor" }
    fn channels(&self) -> usize { self.canales }
    fn latency_samples(&self) -> usize { 0 }
    fn tail_samples(&self) -> usize { 0 }
    fn process(&mut self, block: &mut [f32], ctx: &ProcessCtx) {
        for frame in block.chunks_exact_mut(ctx.channels) {
            let pico = frame.iter().map(|v| v.abs() as f64).fold(0.0, f64::max);
            let nivel = 20.0 * pico.max(1e-12).log10();
            let meta = self.objetivo(nivel);
            // Ataque cuando la reducción crece, liberación cuando cede.
            let c = if meta < self.reduccion_db { self.ataque } else { self.liberacion };
            self.reduccion_db = meta + c * (self.reduccion_db - meta);
            let g = (10f64.powf(self.reduccion_db / 20.) * self.makeup) as f32;
            for v in frame.iter_mut() { *v *= g; }
        }
    }
    fn snapshot(&self) -> Vec<u64> { vec![self.reduccion_db.to_bits()] }
    fn restore(&mut self, state: &[u64]) -> Result<()> {
        if state.len() != 1 { return Err(err("Invalid compressor snapshot")); }
        let v = f64::from_bits(state[0]);
        if !v.is_finite() || v > 0.0 { return Err(err("Non-finite compressor snapshot")); }
        self.reduccion_db = v; Ok(())
    }
}

/// Puerta de ruido con histéresis, hold y rango (atenuación máxima).
pub struct GateNode {
    abre_db: f64, cierra_db: f64, ataque: f64, liberacion: f64,
    hold_muestras: usize, suelo: f64, canales: usize,
    ganancia: f64, abierta: bool, hold_restante: usize,
}
impl GateNode {
    pub fn new(umbral_db: f64, histeresis_db: f64, ataque_ms: f64, hold_ms: f64,
               liberacion_ms: f64, rango_db: f64, channels: usize, sample_rate: u32) -> Result<Self> {
        if !(-80.0..=0.0).contains(&umbral_db) || !(0.0..=12.0).contains(&histeresis_db)
            || !(0.0..=100.0).contains(&ataque_ms) || !(0.0..=1000.0).contains(&hold_ms)
            || !(1.0..=2000.0).contains(&liberacion_ms) || !(-80.0..=0.0).contains(&rango_db)
            || channels == 0 {
            return Err(err("Puerta: parámetros fuera de rango declarado"));
        }
        Ok(Self { abre_db: umbral_db, cierra_db: umbral_db - histeresis_db,
            ataque: coef_ms(ataque_ms, sample_rate), liberacion: coef_ms(liberacion_ms, sample_rate),
            hold_muestras: (hold_ms * 0.001 * sample_rate as f64) as usize,
            suelo: 10f64.powf(rango_db / 20.), canales: channels,
            ganancia: 10f64.powf(rango_db / 20.), abierta: false, hold_restante: 0 })
    }
}
impl AudioNode for GateNode {
    fn name(&self) -> &'static str { "puerta" }
    fn channels(&self) -> usize { self.canales }
    fn latency_samples(&self) -> usize { 0 }
    fn tail_samples(&self) -> usize { 0 }
    fn process(&mut self, block: &mut [f32], ctx: &ProcessCtx) {
        for frame in block.chunks_exact_mut(ctx.channels) {
            let pico = frame.iter().map(|v| v.abs() as f64).fold(0.0, f64::max);
            let nivel = 20.0 * pico.max(1e-12).log10();
            if nivel >= self.abre_db { self.abierta = true; self.hold_restante = self.hold_muestras; }
            else if self.abierta {
                if self.hold_restante > 0 { self.hold_restante -= 1; }
                else if nivel < self.cierra_db { self.abierta = false; }
            }
            let (meta, c) = if self.abierta { (1.0, self.ataque) } else { (self.suelo, self.liberacion) };
            self.ganancia = meta + c * (self.ganancia - meta);
            let g = self.ganancia as f32;
            for v in frame.iter_mut() { *v *= g; }
        }
    }
    fn snapshot(&self) -> Vec<u64> {
        vec![self.ganancia.to_bits(), self.abierta as u64, self.hold_restante as u64]
    }
    fn restore(&mut self, state: &[u64]) -> Result<()> {
        if state.len() != 3 { return Err(err("Invalid gate snapshot")); }
        let g = f64::from_bits(state[0]);
        if !g.is_finite() || !(0.0..=1.0).contains(&g) { return Err(err("Non-finite gate snapshot")); }
        self.ganancia = g; self.abierta = state[1] != 0;
        self.hold_restante = state[2] as usize; Ok(())
    }
}

// ---------------------------------------------------------------------------
// Grafo de buses con PDC
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BusId(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendTap {
    /// Antes de los inserts del bus origen.
    PreInsert,
    /// Tras los inserts, antes del fader.
    PostInsert,
    /// Tras inserts y fader (el send sigue la automatización del fader).
    PostFader,
}

struct BusDef {
    name: String,
    layout: ChannelLayout,
    inserts: Vec<Box<dyn AudioNode>>,
    fader: Option<AutomationCurve>,
}
struct SendDef {
    from: usize,
    to: usize,
    gain: f64,
    tap: SendTap,
}

pub struct BusGraphBuilder {
    sample_rate: u32,
    max_block: usize,
    buses: Vec<BusDef>,
    sends: Vec<SendDef>,
    master: Option<usize>,
}

impl BusGraphBuilder {
    pub fn new(sample_rate: u32, max_block: usize) -> Self {
        Self {
            sample_rate,
            max_block,
            buses: Vec::new(),
            sends: Vec::new(),
            master: None,
        }
    }
    pub fn add_bus(&mut self, name: &str, layout: ChannelLayout) -> Result<BusId> {
        if self.buses.iter().any(|b| b.name == name) {
            return Err(err(format!("Duplicate bus name {name}")));
        }
        self.buses.push(BusDef {
            name: name.to_string(),
            layout,
            inserts: Vec::new(),
            fader: None,
        });
        Ok(BusId(self.buses.len() - 1))
    }
    fn bus_mut(&mut self, id: BusId) -> Result<&mut BusDef> {
        self.buses
            .get_mut(id.0)
            .ok_or_else(|| err(format!("Unknown bus {}", id.0)))
    }
    pub fn add_insert(&mut self, bus: BusId, mut node: Box<dyn AudioNode>) -> Result<()> {
        let channels = self
            .buses
            .get(bus.0)
            .ok_or_else(|| err(format!("Unknown bus {}", bus.0)))?
            .layout
            .channels();
        if node.channels() == 0 {
            node.bind_channels(channels);
        }
        if node.channels() != channels {
            return Err(err(format!(
                "Insert {} has {} channels, bus has {channels}",
                node.name(),
                node.channels()
            )));
        }
        self.bus_mut(bus)?.inserts.push(node);
        Ok(())
    }
    pub fn set_fader(&mut self, bus: BusId, curve: AutomationCurve) -> Result<()> {
        self.bus_mut(bus)?.fader = Some(curve);
        Ok(())
    }
    pub fn add_send(&mut self, from: BusId, to: BusId, gain: f64, tap: SendTap) -> Result<()> {
        if from == to {
            return Err(err("A bus cannot send to itself"));
        }
        if !gain.is_finite() {
            return Err(err("Send gain is not finite"));
        }
        let from_channels = self
            .buses
            .get(from.0)
            .ok_or_else(|| err(format!("Unknown bus {}", from.0)))?
            .layout
            .channels();
        let to_channels = self
            .buses
            .get(to.0)
            .ok_or_else(|| err(format!("Unknown bus {}", to.0)))?
            .layout
            .channels();
        if from_channels != to_channels {
            return Err(err(format!(
                "Send channel mismatch: {from_channels} -> {to_channels} (no silent truncation)"
            )));
        }
        self.sends.push(SendDef {
            from: from.0,
            to: to.0,
            gain,
            tap,
        });
        Ok(())
    }
    pub fn set_master(&mut self, bus: BusId) -> Result<()> {
        if bus.0 >= self.buses.len() {
            return Err(err(format!("Unknown bus {}", bus.0)));
        }
        self.master = Some(bus.0);
        Ok(())
    }

    /// Compila el DAG: orden topológico (ciclo = rechazo), latencias por
    /// camino, compensación PDC por send y por entrada externa, y
    /// preasignación de todos los buffers de la ruta caliente.
    pub fn compile(self) -> Result<BusGraph> {
        if !(8_000..=192_000).contains(&self.sample_rate) {
            return Err(err("Invalid sample rate"));
        }
        if self.max_block == 0 || self.max_block > 65_536 {
            return Err(err("Invalid max block"));
        }
        let master = self.master.ok_or_else(|| err("No master bus set"))?;
        let n = self.buses.len();
        // Orden topológico de Kahn sobre los sends.
        let mut indegree = vec![0usize; n];
        for s in &self.sends {
            indegree[s.to] += 1;
        }
        let mut order = Vec::with_capacity(n);
        let mut ready: Vec<usize> = (0..n).filter(|i| indegree[*i] == 0).collect();
        while let Some(bus) = ready.pop() {
            order.push(bus);
            for s in self.sends.iter().filter(|s| s.from == bus) {
                indegree[s.to] -= 1;
                if indegree[s.to] == 0 {
                    ready.push(s.to);
                }
            }
        }
        if order.len() != n {
            return Err(err(
                "Bus graph has a cycle; feedback buses are not supported",
            ));
        }
        // Latencias y colas por camino, en orden topológico.
        let insert_latency: Vec<usize> = self
            .buses
            .iter()
            .map(|b| b.inserts.iter().map(|i| i.latency_samples()).sum())
            .collect();
        let insert_tail: Vec<usize> = self
            .buses
            .iter()
            .map(|b| b.inserts.iter().map(|i| i.tail_samples()).sum())
            .collect();
        let mut in_latency = vec![0usize; n];
        let mut total_latency = vec![0usize; n];
        let mut in_tail = vec![0usize; n];
        let mut total_tail = vec![0usize; n];
        let tap_latency = |s: &SendDef, in_latency: &[usize], total_latency: &[usize]| match s.tap {
            SendTap::PreInsert => in_latency[s.from],
            SendTap::PostInsert | SendTap::PostFader => total_latency[s.from],
        };
        for &bus in &order {
            let incoming: Vec<&SendDef> = self.sends.iter().filter(|s| s.to == bus).collect();
            in_latency[bus] = incoming
                .iter()
                .map(|s| tap_latency(s, &in_latency, &total_latency))
                .max()
                .unwrap_or(0);
            total_latency[bus] = in_latency[bus] + insert_latency[bus];
            in_tail[bus] = incoming
                .iter()
                .map(|s| {
                    let comp = in_latency[bus] - tap_latency(s, &in_latency, &total_latency);
                    let source_tail = match s.tap {
                        SendTap::PreInsert => in_tail[s.from],
                        SendTap::PostInsert | SendTap::PostFader => total_tail[s.from],
                    };
                    comp + source_tail
                })
                .max()
                .unwrap_or(0)
                .max(in_latency[bus]); // la entrada externa compensada también deja cola
            total_tail[bus] = in_tail[bus] + insert_tail[bus];
        }
        let max_channels = self
            .buses
            .iter()
            .map(|b| b.layout.channels())
            .max()
            .unwrap_or(0);
        let sends = self
            .sends
            .iter()
            .map(|s| {
                let comp = in_latency[s.to] - tap_latency(s, &in_latency, &total_latency);
                SendEdge {
                    from: s.from,
                    to: s.to,
                    gain: s.gain as f32,
                    tap: s.tap,
                    compensation: comp,
                    delay: DelayLine::new(comp, self.buses[s.to].layout.channels()),
                }
            })
            .collect();
        let buses = self
            .buses
            .into_iter()
            .enumerate()
            .map(|(i, def)| {
                let channels = def.layout.channels();
                Bus {
                    name: def.name,
                    layout: def.layout,
                    inserts: def.inserts,
                    fader: def.fader.unwrap_or_else(|| AutomationCurve::constant(1.0)),
                    buf: vec![0.0; self.max_block * channels],
                    pre: vec![0.0; self.max_block * channels],
                    post: vec![0.0; self.max_block * channels],
                    input: vec![0.0; self.max_block * channels],
                    input_delay: DelayLine::new(in_latency[i], channels),
                    latency: total_latency[i],
                    tail: total_tail[i],
                }
            })
            .collect();
        Ok(BusGraph {
            sample_rate: self.sample_rate,
            max_block: self.max_block,
            buses,
            sends,
            order,
            master,
            frames: 0,
            scratch: vec![0.0; self.max_block * max_channels],
        })
    }
}

/// Retardo de compensación con estado preasignado (ruta caliente).
struct DelayLine {
    delay: usize,
    channels: usize,
    ring: Vec<f32>,
    pos: usize,
}
impl DelayLine {
    fn new(delay: usize, channels: usize) -> Self {
        Self {
            delay,
            channels,
            ring: vec![0.0; delay * channels],
            pos: 0,
        }
    }
    /// Suma `src * gain` retardado sobre `dst`. Sin asignación.
    fn add_into(&mut self, src: &[f32], dst: &mut [f32], gain: f32) {
        if self.delay == 0 {
            for (d, s) in dst.iter_mut().zip(src) {
                *d += s * gain;
            }
            return;
        }
        for (src_frame, dst_frame) in src
            .chunks_exact(self.channels)
            .zip(dst.chunks_exact_mut(self.channels))
        {
            let at = self.pos * self.channels;
            for c in 0..self.channels {
                dst_frame[c] += self.ring[at + c] * gain;
                self.ring[at + c] = src_frame[c];
            }
            self.pos = (self.pos + 1) % self.delay;
        }
    }
    fn snapshot(&self, out: &mut Vec<u64>) {
        out.push(self.pos as u64);
        out.extend(self.ring.iter().map(|v| v.to_bits() as u64));
    }
    fn restore(&mut self, state: &mut std::slice::Iter<'_, u64>) -> Result<()> {
        let pos = *state
            .next()
            .ok_or_else(|| err("Truncated graph snapshot"))? as usize;
        if pos >= self.delay.max(1) {
            return Err(err("Invalid graph snapshot position"));
        }
        self.pos = pos;
        for dst in &mut self.ring {
            let bits = *state
                .next()
                .ok_or_else(|| err("Truncated graph snapshot"))?;
            *dst = f32::from_bits(bits as u32);
            if !dst.is_finite() {
                return Err(err("Non-finite graph snapshot"));
            }
        }
        Ok(())
    }
}

struct Bus {
    name: String,
    layout: ChannelLayout,
    inserts: Vec<Box<dyn AudioNode>>,
    fader: AutomationCurve,
    buf: Vec<f32>,
    pre: Vec<f32>,
    /// Tras inserts, antes del fader (tap PostInsert).
    post: Vec<f32>,
    input: Vec<f32>,
    input_delay: DelayLine,
    latency: usize,
    tail: usize,
}
struct SendEdge {
    from: usize,
    to: usize,
    gain: f32,
    tap: SendTap,
    compensation: usize,
    delay: DelayLine,
}

/// Grafo compilado y listo para el callback por bloques.
pub struct BusGraph {
    sample_rate: u32,
    max_block: usize,
    buses: Vec<Bus>,
    sends: Vec<SendEdge>,
    order: Vec<usize>,
    master: usize,
    frames: usize,
    scratch: Vec<f32>,
}

impl BusGraph {
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    /// Latencia total del grafo (la del máster, con PDC aplicado).
    pub fn latency_samples(&self) -> usize {
        self.buses[self.master].latency
    }
    pub fn tail_samples(&self) -> usize {
        self.buses[self.master].tail
    }
    pub fn bus_latency(&self, bus: BusId) -> Option<usize> {
        self.buses.get(bus.0).map(|b| b.latency)
    }
    pub fn bus_name(&self, bus: BusId) -> Option<&str> {
        self.buses.get(bus.0).map(|b| b.name.as_str())
    }
    /// Compensación PDC aplicada a un send, en muestras.
    pub fn compensation(&self, from: BusId, to: BusId) -> Option<usize> {
        self.sends
            .iter()
            .find(|s| s.from == from.0 && s.to == to.0)
            .map(|s| s.compensation)
    }

    /// Abre un bloque de `frames` muestras: limpia los buffers. Sin asignación.
    pub fn begin_block(&mut self, frames: usize) -> Result<()> {
        if frames == 0 || frames > self.max_block {
            return Err(err(format!(
                "Block of {frames} frames outside 1..={}",
                self.max_block
            )));
        }
        self.frames = frames;
        for bus in &mut self.buses {
            let n = frames * bus.layout.channels();
            bus.buf[..n].fill(0.0);
            bus.pre[..n].fill(0.0);
            bus.post[..n].fill(0.0);
            bus.input[..n].fill(0.0);
        }
        Ok(())
    }
    /// Suma entrada externa entrelazada a un bus para el bloque abierto.
    pub fn write_input(&mut self, bus: BusId, interleaved: &[f32]) -> Result<()> {
        let target = self
            .buses
            .get_mut(bus.0)
            .ok_or_else(|| err(format!("Unknown bus {}", bus.0)))?;
        let n = self.frames * target.layout.channels();
        if interleaved.len() != n {
            return Err(err(format!(
                "Input for bus {} has {} samples, expected {n}",
                target.name,
                interleaved.len()
            )));
        }
        for (dst, src) in target.input[..n].iter_mut().zip(interleaved) {
            *dst += src;
        }
        Ok(())
    }

    /// Procesa el bloque abierto en orden topológico. Ruta caliente: sin
    /// asignación, sin Mutex, sin E/S. `start_sample` es la muestra
    /// absoluta del primer frame (la automatización depende de ella, no
    /// del troceado en bloques: invariancia de tamaño de bloque).
    pub fn process(&mut self, frames: usize, start_sample: u64) -> Result<()> {
        if frames != self.frames {
            return Err(err("process frames must match begin_block"));
        }
        for &bus_idx in &self.order {
            let channels = self.buses[bus_idx].layout.channels();
            let n = frames * channels;
            // Entrada externa, compensada hasta la latencia de llegada.
            self.scratch[..n].copy_from_slice(&self.buses[bus_idx].input[..n]);
            let (scratch, buses) = (&self.scratch, &mut self.buses);
            let Bus {
                input_delay, buf, ..
            } = &mut buses[bus_idx];
            input_delay.add_into(&scratch[..n], &mut buf[..n], 1.0);
            // Sends entrantes, cada uno con su compensación PDC.
            for send_idx in 0..self.sends.len() {
                if self.sends[send_idx].to != bus_idx {
                    continue;
                }
                let (from, tap, gain) = {
                    let s = &self.sends[send_idx];
                    (s.from, s.tap, s.gain)
                };
                match tap {
                    SendTap::PreInsert => {
                        self.scratch[..n].copy_from_slice(&self.buses[from].pre[..n])
                    }
                    SendTap::PostInsert => {
                        self.scratch[..n].copy_from_slice(&self.buses[from].post[..n])
                    }
                    SendTap::PostFader => {
                        self.scratch[..n].copy_from_slice(&self.buses[from].buf[..n])
                    }
                }
                let (scratch, sends, buses) = (&self.scratch, &mut self.sends, &mut self.buses);
                sends[send_idx]
                    .delay
                    .add_into(&scratch[..n], &mut buses[bus_idx].buf[..n], gain);
            }
            let bus = &mut self.buses[bus_idx];
            bus.pre[..n].copy_from_slice(&bus.buf[..n]);
            let ctx = ProcessCtx {
                start_sample,
                channels,
            };
            for insert in &mut bus.inserts {
                insert.process(&mut bus.buf[..n], &ctx);
            }
            bus.post[..n].copy_from_slice(&bus.buf[..n]);
            if !bus.fader.is_constant(1.0) {
                for (i, frame) in bus.buf[..n].chunks_exact_mut(channels).enumerate() {
                    let g = bus.fader.value_at(start_sample + i as u64) as f32;
                    for v in frame {
                        *v *= g;
                    }
                }
            }
        }
        Ok(())
    }

    /// Salida del máster para el bloque procesado, entrelazada.
    pub fn output(&self) -> &[f32] {
        let master = &self.buses[self.master];
        &master.buf[..self.frames * master.layout.channels()]
    }

    /// Estado exacto completo (inserts y líneas de compensación), fuera de
    /// la ruta caliente. Restaurar y continuar es bit-idéntico.
    pub fn snapshot(&self) -> Vec<u64> {
        let mut out = Vec::new();
        for bus in &self.buses {
            bus.input_delay.snapshot(&mut out);
            for insert in &bus.inserts {
                let state = insert.snapshot();
                out.push(state.len() as u64);
                out.extend(state);
            }
        }
        for send in &self.sends {
            send.delay.snapshot(&mut out);
        }
        out
    }
    pub fn restore(&mut self, state: &[u64]) -> Result<()> {
        let mut iter = state.iter();
        for bus in &mut self.buses {
            bus.input_delay.restore(&mut iter)?;
            for insert in &mut bus.inserts {
                let len = *iter.next().ok_or_else(|| err("Truncated graph snapshot"))? as usize;
                let words: Vec<u64> = iter.by_ref().take(len).copied().collect();
                if words.len() != len {
                    return Err(err("Truncated graph snapshot"));
                }
                insert.restore(&words)?;
            }
        }
        for send in &mut self.sends {
            send.delay.restore(&mut iter)?;
        }
        if iter.next().is_some() {
            return Err(err("Graph snapshot has trailing words"));
        }
        Ok(())
    }
}

/// Certificación contra dispositivo físico. Sin backend de dispositivo
/// medido en este entorno se declara NOT_MEASURED; jamás un verde inventado.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HardwareCertification {
    NotMeasured { reason: &'static str },
}
impl HardwareCertification {
    pub fn current() -> Self {
        Self::NotMeasured {
            reason: "no audio device backend measured in this environment",
        }
    }
    pub fn status(&self) -> &'static str {
        match self {
            Self::NotMeasured { .. } => "NOT_MEASURED",
        }
    }
}
