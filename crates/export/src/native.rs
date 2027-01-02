//! Compositor y mezclador de referencia en CPU, independientes de
//! códecs y de procesos externos: exporta Y4M + WAV sidecar sin
//! invocar FFmpeg. Perfil exacto y abstenciones en
//! `docs/MOTOR-NATIVO-Y-FFMPEG.md`.
//!
//! Audio: sin clips de audio el sidecar es la música tal cual
//! (recortada/rellenada, exacto). Con clips de audio se aplica la
//! misma receta declarada de la ruta FFmpeg (`render_interno`):
//! música ×0,9, ducking por sidechain (umbral 0,025, ratio 8,
//! ataque 15 ms, release 250 ms) y limitador con techo 0,95.
//! Diferencias declaradas frente a FFmpeg: detector de pico
//! instantáneo (FFmpeg `sidechaincompress` usa RMS por defecto) y
//! limitador de ataque instantáneo sin lookahead (FFmpeg
//! `alimiter latency=1`); la paridad se mide, no se finge. La
//! salida se escribe en flujo por bloques de 4096 muestras con
//! cabecera de total conocido; las entradas aún se materializan
//! (límite declarado en `Mezclador`).

use crate::loudness::{InformeLoudness, ObjetivoLoudness, normalizar_loudness};
use douno_color::{PreviewGrade, advanced::Lut3d};
use douno_core::*;
use douno_linear_render::{
    clip_fx, color_pro::scopes_qc, compositor, dissolve, keying::Keyer, layer_fx::Stabilizer,
    mask_fx::FeatherMask, residencia::Grafo, retime::Ramp, scene3d::Escena,
    tracked_mask::TrackedMask,
};
use douno_media_io::native::{self, Pcm, PerfilY4m, Y4m};
use douno_motion_graphics as motion;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::OpenOptions,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

/// Control compartido de una entrega en curso: cancelación
/// segura (se consulta entre cuadros/bloques de audio, nunca a
/// mitad de cuadro) y progreso real en cuadros. Lo crea la cola
/// por trabajo y lo comparten la superficie (progreso/cancelar)
/// y el motor; sin control, el render es el histórico.
#[derive(Debug, Clone, Default)]
pub struct ControlEntrega {
    cancelar: std::sync::Arc<std::sync::atomic::AtomicBool>,
    cuadros: std::sync::Arc<std::sync::atomic::AtomicU64>,
    total: std::sync::Arc<std::sync::atomic::AtomicU64>,
    etapa: std::sync::Arc<std::sync::Mutex<String>>,
}
/// Prefijo del error de cancelación: la cola lo distingue de un
/// fallo (trabajo cancelado, parcial retirado, reanudable).
pub const ENTREGA_CANCELADA: &str = "entrega cancelada por el operador";
impl ControlEntrega {
    pub fn nuevo() -> Self { Self::default() }
    /// Comparte una bandera externa (la de la cola/superficie).
    pub fn con_bandera(cancelar: std::sync::Arc<std::sync::atomic::AtomicBool>) -> Self {
        Self { cancelar, ..Self::default() }
    }
    pub fn bandera(&self) -> std::sync::Arc<std::sync::atomic::AtomicBool> { self.cancelar.clone() }
    pub fn cancelar(&self) { self.cancelar.store(true, std::sync::atomic::Ordering::SeqCst); }
    pub fn cancelado(&self) -> bool { self.cancelar.load(std::sync::atomic::Ordering::SeqCst) }
    pub fn fijar_total(&self, total: u64) { self.total.store(total, std::sync::atomic::Ordering::SeqCst); }
    pub fn avanzar(&self, cuadros: u64) { self.cuadros.store(cuadros, std::sync::atomic::Ordering::SeqCst); }
    pub fn fijar_etapa(&self, etapa: &str) {
        if let Ok(mut e) = self.etapa.lock() { *e = etapa.to_string(); }
    }
    /// (cuadros hechos, cuadros total, etapa) medidos del motor.
    pub fn progreso(&self) -> (u64, u64, String) {
        (self.cuadros.load(std::sync::atomic::Ordering::SeqCst),
         self.total.load(std::sync::atomic::Ordering::SeqCst),
         self.etapa.lock().map(|e| e.clone()).unwrap_or_default())
    }
    pub fn verificar(&self) -> Result<()> {
        if self.cancelado() {
            Err(format!("{ENTREGA_CANCELADA}: parcial retirado, trabajo reanudable desde el manifiesto").into())
        } else { Ok(()) }
    }
}

fn fit(sw: usize, sh: usize, dw: usize, dh: usize) -> (usize, usize) {
    if sw * dh > sh * dw {
        (dw, (sh * dw / sw).max(2) & !1)
    } else {
        ((sw * dh / sh).max(2) & !1, dh)
    }
}

fn plane(
    src: &[u8],
    dst: &mut [u8],
    sw: usize,
    sh: usize,
    dw: usize,
    dh: usize,
    fw: usize,
    fh: usize,
    black: u8,
) {
    dst.fill(black);
    let ox = (dw - fw) / 2;
    let oy = (dh - fh) / 2;
    for y in 0..fh {
        let sy = y * sh / fh;
        let row = (y + oy) * dw + ox;
        for x in 0..fw {
            dst[row + x] = src[sy * sw + x * sw / fw];
        }
    }
}

fn scale(src: &[u8], dst: &mut [u8], sw: usize, sh: usize, dw: usize, dh: usize) {
    let (sp, dp) = (sw * sh, dw * dh);
    let (fw, fh) = fit(sw, sh, dw, dh);
    plane(&src[..sp], &mut dst[..dp], sw, sh, dw, dh, fw, fh, 16);
    for i in 0..2 {
        let a = sp + i * sp / 4;
        let b = dp + i * dp / 4;
        plane(
            &src[a..a + sp / 4],
            &mut dst[b..b + dp / 4],
            sw / 2,
            sh / 2,
            dw / 2,
            dh / 2,
            fw / 2,
            fh / 2,
            128,
        );
    }
}

/// Clip de voz ya validado y decodificado, listo para mezclar.
struct Voz {
    /// Cuadro inicial del clip dueño en la línea de tiempo (para
    /// casar el retime τ de su segmento).
    inicio_cuadro: u64,
    /// Muestra inicial en la línea de tiempo.
    inicio: usize,
    /// Muestra inicial dentro de la fuente.
    fuente: usize,
    /// Duración en muestras (se rellena con silencio si la fuente
    /// es más corta, igual que `apad,atrim` en la ruta FFmpeg).
    duracion: usize,
    audio: FuenteAudio,
    /// Ganancia lineal ya resuelta de params (clip/track/bus voz,
    /// mute/solo incluidos: 0 = inaudible) y paneo -1..1.
    ganancia: f64,
    pan: f64,
    /// Colocación 5.1 resuelta: surround -1 frente..+1 atrás,
    /// centro/lfe ganancias 0..1 sobre la suma mono.
    surround: f64,
    centro: f64,
    lfe: f64,
}

/// Fuente de audio de la mezcla: WAV 48 kHz en flujo con memoria
/// acotada (`WavFlujo`, caché de bloque) o PCM materializado
/// (44,1 kHz resampleado, voz estirada por WSOLA, pruebas). Las
/// muestras son las mismas exactas en ambas rutas: la salida es
/// byte a byte la histórica.
enum FuenteAudio {
    Pcm(Pcm),
    Flujo(native::WavFlujo),
    /// Sin pista de música declarada (ruta vacía en el proyecto):
    /// silencio estéreo exacto, la mezcla la hacen las voces de
    /// los clips. Una ruta no vacía ilegible sigue siendo error.
    Silencio,
    /// PCM decodificado compartido entre clips del mismo asset
    /// (audio embebido de cámara): una decodificación por asset.
    Compartido(std::sync::Arc<Pcm>),
}

impl From<Pcm> for FuenteAudio {
    fn from(pcm: Pcm) -> Self {
        Self::Pcm(pcm)
    }
}

impl FuenteAudio {
    fn abrir(path: &Path) -> Result<Self> {
        if path.as_os_str().is_empty() {
            return Ok(Self::Silencio);
        }
        match native::WavFlujo::abrir(path)? {
            Some(flujo) => Ok(Self::Flujo(flujo)),
            None => Ok(Self::Pcm(native::read_wav48(path)?)),
        }
    }
    fn channels(&self) -> u16 {
        match self {
            Self::Pcm(pcm) => pcm.channels,
            Self::Flujo(flujo) => flujo.channels,
            Self::Silencio => 2,
            Self::Compartido(pcm) => pcm.channels,
        }
    }
    fn muestra(&mut self, frame: usize, canal: usize) -> Result<i16> {
        match self {
            Self::Pcm(pcm) => Ok(pcm
                .data
                .get(frame * pcm.channels as usize + canal)
                .copied()
                .unwrap_or(0)),
            Self::Flujo(flujo) => flujo.muestra(frame, canal),
            Self::Silencio => Ok(0),
            Self::Compartido(pcm) => Ok(pcm
                .data
                .get(frame * pcm.channels as usize + canal)
                .copied()
                .unwrap_or(0)),
        }
    }
    fn estereo_en(&mut self, muestra: usize) -> Result<(f64, f64)> {
        if self.channels() == 1 {
            let v = f64::from(self.muestra(muestra, 0)?) / 32768.0;
            Ok((v, v))
        } else {
            Ok((
                f64::from(self.muestra(muestra, 0)?) / 32768.0,
                f64::from(self.muestra(muestra, 1)?) / 32768.0,
            ))
        }
    }
    /// Materializa `muestras` cuadros conservando canales
    /// (base histórica de loudness sin voces).
    fn a_pcm(&mut self, muestras: usize) -> Result<Pcm> {
        let canales = self.channels();
        let mut data = Vec::with_capacity(muestras * canales as usize);
        for i in 0..muestras {
            for c in 0..canales as usize {
                data.push(self.muestra(i, c)?);
            }
        }
        Ok(Pcm {
            channels: canales,
            data,
        })
    }
    /// Materializa `muestras` cuadros estéreo desde el inicio
    /// (base de limpieza; relleno de silencio histórico).
    fn a_pcm_estereo(&mut self, muestras: usize) -> Result<Pcm> {
        let mut data = Vec::with_capacity(muestras * 2);
        for i in 0..muestras {
            let (l, r) = self.estereo_en(i)?;
            data.push((l * 32768.0).round().clamp(-32768.0, 32767.0) as i16);
            data.push((r * 32768.0).round().clamp(-32768.0, 32767.0) as i16);
        }
        Ok(Pcm { channels: 2, data })
    }
}

/// Lector de vídeo de un asset de la entrega: Y4M del perfil
/// nativo o material de cámara decodificado por el motor propio
/// (HEVC/H.264/ProRes… en la tabla medida) como YUV420 BT.709
/// limitado. Fuera de la tabla, abstención con motivo antes de
/// crear archivos: nunca se sustituye por otro motor en silencio.
enum LectorVideo {
    Y4m(Y4m),
    Camara(douno_media_io::camara::LectorCamara),
}

impl LectorVideo {
    fn ancho(&self) -> usize {
        match self {
            Self::Y4m(v) => v.width,
            Self::Camara(l) => l.ancho,
        }
    }
    fn alto(&self) -> usize {
        match self {
            Self::Y4m(v) => v.height,
            Self::Camara(l) => l.alto,
        }
    }
    fn duracion(&self) -> u64 {
        match self {
            Self::Y4m(v) => v.duration(),
            Self::Camara(l) => l.duracion_muestras,
        }
    }
    fn cuadro_en(&mut self, muestra: u64, buf: &mut Vec<u8>) -> Result<()> {
        match self {
            Self::Y4m(v) => v.frame_at(muestra, buf),
            Self::Camara(l) => l.cuadro_en(muestra, buf),
        }
    }
}

/// Coeficiente one-pole para una constante de tiempo en ms a 48 kHz.
fn coef(ms: f64) -> f64 {
    (-1.0 / (ms / 1000.0 * SR as f64)).exp()
}

/// Muestras por bloque en la salida nativa en flujo.
const BLOQUE_MEZCLA: usize = 4096;

/// Mezclador determinista voz + música con ducking y limitador,
/// con estado entre bloques: procesar por bloques de cualquier
/// tamaño da la misma salida muestra a muestra que procesar el
/// total de una vez (prueba `mezcla_en_flujo_identica_...`). La
/// memoria de la salida es O(bloque + voces activas), no O(total):
/// a 30 min la mezcla entera costaba 345,6 MB de PCM16 estéreo.
///
/// Entradas también en flujo: música y voces WAV 48 kHz se leen
/// con `WavFlujo` (caché de bloque ≤16 KiB por fuente, muestras
/// exactas). Límite restante declarado: 44,1 kHz sigue
/// materializado (el resampleo sinc necesita contexto) y la
/// limpieza/loudness materializan la mezcla final para medirla.
struct Mezclador {
    mezcla: MezclaConsumo,
    ataque: f64,
    release: f64,
    release_limitador: f64,
    ganancia_duck: f64,
    ganancia_limite: f64,
    /// Índices de voces ordenados por inicio (barrido de activas).
    orden: Vec<usize>,
    siguiente: usize,
    /// Voces activas, ordenadas por índice original para que la
    /// suma f64 sea en el mismo orden que el barrido histórico.
    activas: Vec<usize>,
    /// Muestra absoluta siguiente a procesar.
    posicion: usize,
    /// Cancelación entre bloques de audio (cola de entrega).
    control: Option<ControlEntrega>,
}

impl Mezclador {
    fn nuevo(voces: &[Voz]) -> Self {
        Self::con_mezcla(voces, &MezclaConsumo::default())
    }
    fn con_mezcla(voces: &[Voz], mezcla: &MezclaConsumo) -> Self {
        let mut orden: Vec<usize> = (0..voces.len()).collect();
        orden.sort_by_key(|&i| voces[i].inicio);
        Self {
            mezcla: mezcla.clone(),
            ataque: coef(15.0),
            release: coef(250.0),
            release_limitador: coef(50.0),
            ganancia_duck: 1.0,
            ganancia_limite: 1.0,
            orden,
            siguiente: 0,
            activas: Vec::new(),
            posicion: 0,
            control: None,
        }
    }

    /// Añade a `salida` las siguientes `muestras` muestras estéreo
    /// entrelazadas (L,R). No limpia `salida`: el llamador en flujo
    /// la vacía tras escribir cada bloque y reutiliza la capacidad.
    fn procesar(
        &mut self,
        musica: &mut FuenteAudio,
        voces: &mut [Voz],
        muestras: usize,
        salida: &mut Vec<i16>,
    ) -> Result<()> {
        const GANANCIA_MUSICA: f64 = 0.9;
        const UMBRAL: f64 = 0.025;
        const RATIO: f64 = 8.0;
        const TECHO: f64 = 0.95;
        if let Some(c) = &self.control { c.verificar()?; }
        salida.reserve(muestras * 2);
        for _ in 0..muestras {
            let i = self.posicion;
            // Barrido de voces activas: solo se recorren las
            // activas (antes O(total × voces); gate
            // mezcla_escala_voces). `activas` ordenada por índice
            // original: misma suma f64, salida idéntica.
            while self.siguiente < self.orden.len() && voces[self.orden[self.siguiente]].inicio <= i
            {
                let indice = self.orden[self.siguiente];
                let posicion = self.activas.partition_point(|&activa| activa < indice);
                self.activas.insert(posicion, indice);
                self.siguiente += 1;
            }
            self.activas
                .retain(|&indice| i < voces[indice].inicio + voces[indice].duracion);
            let (mut vl, mut vr) = (0.0f64, 0.0f64);
            for &indice in &self.activas {
                let voz = &mut voces[indice];
                let (l, r) = voz.audio.estereo_en(voz.fuente + (i - voz.inicio))?;
                let (gl, gr) = balance_pan(voz.pan);
                vl += l * voz.ganancia * gl;
                vr += r * voz.ganancia * gr;
            }
            // Sidechain: compresor sobre la música guiado por la voz.
            let nivel = vl.abs().max(vr.abs());
            let objetivo = if nivel > UMBRAL {
                (UMBRAL + (nivel - UMBRAL) / RATIO) / nivel
            } else {
                1.0
            };
            let c = if objetivo < self.ganancia_duck {
                self.ataque
            } else {
                self.release
            };
            self.ganancia_duck = objetivo + (self.ganancia_duck - objetivo) * c;
            let (ml, mr) = musica.estereo_en(i)?;
            let g = GANANCIA_MUSICA * self.ganancia_duck * self.mezcla.ganancia_musica();
            let (pl, pr) = balance_pan(self.mezcla.pan_musica());
            let (mut l, mut r) = (vl + ml * g * pl, vr + mr * g * pr);
            // Buses genéricos declarados de mezcla completa
            // (bus:<n> con alcance mezcla): su gain/pan/mute se
            // compone sobre la suma voces+música, antes del master.
            let (gc, pc) = self.mezcla.ajuste_mezcla_completa();
            let (cl, cr) = balance_pan(pc);
            l *= gc * cl;
            r *= gc * cr;
            // Master de params (gain/pan/mute) antes del limitador:
            // el techo sigue garantizado tras el ajuste.
            let gm = self.mezcla.ganancia_master();
            let (ql, qr) = balance_pan(self.mezcla.master.pan);
            l *= gm * ql;
            r *= gm * qr;
            // Limitador: ataque instantáneo (techo garantizado por
            // muestra), release suavizado para no modular.
            let pico = l.abs().max(r.abs());
            let objetivo_limite = if pico > TECHO { TECHO / pico } else { 1.0 };
            self.ganancia_limite = if objetivo_limite < self.ganancia_limite {
                objetivo_limite
            } else {
                objetivo_limite + (self.ganancia_limite - objetivo_limite) * self.release_limitador
            };
            l *= self.ganancia_limite;
            r *= self.ganancia_limite;
            for v in [l, r] {
                salida.push((v * 32767.0).round().clamp(-32768.0, 32767.0) as i16);
            }
            self.posicion += 1;
        }
        Ok(())
    }
}

/// Coloca una fuente estéreo en 5.1 (L R C LFE Ls Rs): pan
/// balance por par, surround potencia constante frente/atrás,
/// centro/LFE desde la suma mono con su ganancia.
fn colocar_51(dst: &mut [f64; 6], l: f64, r: f64, ganancia: f64, pan: f64,
              surround: f64, centro: f64, lfe: f64) {
    let (pl, pr) = balance_pan(pan);
    let theta = (surround.clamp(-1.0, 1.0) + 1.0) / 2.0 * std::f64::consts::FRAC_PI_2;
    let (frente, atras) = (theta.cos(), theta.sin());
    let mono = (l + r) / 2.0;
    dst[0] += l * ganancia * pl * frente;
    dst[1] += r * ganancia * pr * frente;
    dst[2] += mono * ganancia * centro;
    dst[3] += mono * ganancia * lfe;
    dst[4] += l * ganancia * pl * atras;
    dst[5] += r * ganancia * pr * atras;
}

impl Mezclador {
    /// Mezcla 5.1 de buses real: cada voz y la música se colocan
    /// con su surround/centro/lfe compuestos (clip/track/bus),
    /// ducking guiado por las voces, buses de mezcla completa y
    /// master como rotación frente/atrás + aportes centro/lfe,
    /// limitador de techo sobre los 6 canales. No es upmix.
    fn procesar_51(
        &mut self,
        musica: &mut FuenteAudio,
        voces: &mut [Voz],
        muestras: usize,
        salida: &mut Vec<i16>,
    ) -> Result<()> {
        const GANANCIA_MUSICA: f64 = 0.9;
        const UMBRAL: f64 = 0.025;
        const RATIO: f64 = 8.0;
        const TECHO: f64 = 0.95;
        if let Some(c) = &self.control { c.verificar()?; }
        salida.reserve(muestras * 6);
        let (m_surround, m_centro, m_lfe) = self.mezcla.musica_51();
        let (g_surround, g_centro, g_lfe) = self.mezcla.global_51();
        for _ in 0..muestras {
            let i = self.posicion;
            while self.siguiente < self.orden.len() && voces[self.orden[self.siguiente]].inicio <= i {
                let indice = self.orden[self.siguiente];
                let posicion = self.activas.partition_point(|&activa| activa < indice);
                self.activas.insert(posicion, indice);
                self.siguiente += 1;
            }
            self.activas.retain(|&indice| i < voces[indice].inicio + voces[indice].duracion);
            let mut bus = [0.0f64; 6];
            for &indice in &self.activas {
                let voz = &mut voces[indice];
                let (l, r) = voz.audio.estereo_en(voz.fuente + (i - voz.inicio))?;
                colocar_51(&mut bus, l, r, voz.ganancia, voz.pan,
                           voz.surround, voz.centro, voz.lfe);
            }
            let nivel = bus.iter().fold(0.0f64, |m, v| m.max(v.abs()));
            let objetivo = if nivel > UMBRAL {
                (UMBRAL + (nivel - UMBRAL) / RATIO) / nivel
            } else { 1.0 };
            let c = if objetivo < self.ganancia_duck { self.ataque } else { self.release };
            self.ganancia_duck = objetivo + (self.ganancia_duck - objetivo) * c;
            let (ml, mr) = musica.estereo_en(i)?;
            let g = GANANCIA_MUSICA * self.ganancia_duck * self.mezcla.ganancia_musica();
            colocar_51(&mut bus, ml, mr, g, self.mezcla.pan_musica(),
                       m_surround, m_centro, m_lfe);
            // Buses de mezcla completa + master: gain/pan por par
            // y rotación frente/atrás global (potencia constante).
            let (gc, pc) = self.mezcla.ajuste_mezcla_completa();
            let gm = self.mezcla.ganancia_master();
            let (cl, cr) = balance_pan(pc);
            let (ql, qr) = balance_pan(self.mezcla.master.pan);
            let mono_frente = (bus[0] + bus[1]) / 2.0;
            bus[2] += mono_frente * g_centro;
            bus[3] += mono_frente * g_lfe;
            let theta = (g_surround + 1.0) / 2.0 * std::f64::consts::FRAC_PI_2;
            let (cos, sin) = (theta.cos(), theta.sin());
            for (frente_i, atras_i, factor) in [(0usize, 4usize, cl * ql), (1, 5, cr * qr)] {
                let (f, a) = (bus[frente_i], bus[atras_i]);
                bus[frente_i] = (f * cos - a * sin) * gc * gm * factor;
                bus[atras_i] = (f * sin + a * cos) * gc * gm * factor;
            }
            bus[2] *= gc * gm;
            bus[3] *= gc * gm;
            let pico = bus.iter().fold(0.0f64, |m, v| m.max(v.abs()));
            let objetivo_limite = if pico > TECHO { TECHO / pico } else { 1.0 };
            self.ganancia_limite = if objetivo_limite < self.ganancia_limite {
                objetivo_limite
            } else {
                objetivo_limite + (self.ganancia_limite - objetivo_limite) * self.release_limitador
            };
            for v in bus {
                salida.push((v * self.ganancia_limite * 32767.0).round()
                    .clamp(-32768.0, 32767.0) as i16);
            }
            self.posicion += 1;
        }
        Ok(())
    }
}

/// Mezcla 5.1 de buses materializada (loudness/QC la miden).
fn mezclar_51_con(musica: &mut FuenteAudio, voces: &mut [Voz], total: usize,
                  mezcla: &MezclaConsumo, control: Option<&ControlEntrega>) -> Result<Pcm> {
    let mut mezclador = Mezclador::con_mezcla(voces, mezcla);
    mezclador.control = control.cloned();
    let mut data = Vec::with_capacity(total * 6);
    let mut restantes = total;
    while restantes > 0 {
        let n = restantes.min(BLOQUE_MEZCLA);
        mezclador.procesar_51(musica, voces, n, &mut data)?;
        restantes -= n;
    }
    Ok(Pcm { channels: 6, data })
}

/// Monitor 5.1 -> estéreo (downmix Lo/Ro ITU-R BS.775):
/// L' = L + 0,707·C + 0,707·Ls, R' = R + 0,707·C + 0,707·Rs;
/// LFE fuera del monitor (declarado). Para escuchar/mediar la
/// mezcla 5.1 en salida estéreo sin tocar la entrega.
pub fn monitor_51_a_estereo(pcm: &Pcm) -> Pcm {
    if pcm.channels != 6 { return Pcm { channels: pcm.channels, data: pcm.data.clone() }; }
    let mut data = Vec::with_capacity(pcm.frames() * 2);
    for i in 0..pcm.frames() {
        let c: Vec<f64> = (0..6).map(|k| f64::from(pcm.data[i * 6 + k]) / 32768.0).collect();
        for v in [c[0] + 0.7071 * c[2] + 0.7071 * c[4],
                  c[1] + 0.7071 * c[2] + 0.7071 * c[5]] {
            data.push((v.clamp(-0.95, 0.95) * 32767.0).round() as i16);
        }
    }
    Pcm { channels: 2, data }
}

/// Pico por canal en dBFS (suelo -120 declarado para silencio):
/// medidores del monitor 5.1/estéreo para superficie y recibo.
pub fn niveles_canales_db(pcm: &Pcm) -> Vec<f64> {
    let canales = pcm.channels.max(1) as usize;
    (0..canales).map(|k| {
        let pico = (0..pcm.frames())
            .map(|i| f64::from(pcm.data[i * canales + k]).abs() / 32768.0)
            .fold(0.0f64, f64::max);
        if pico > 0.0 { (20.0 * pico.log10()).max(-120.0) } else { -120.0 }
    }).collect()
}

/// Mezcla entera en RAM: referencia para pruebas y base de la
/// normalización loudness (que mide la mezcla final). La entrega
/// sin loudness usa [`escribir_mezcla_wav`] en flujo.
fn mezclar(musica: &mut FuenteAudio, voces: &mut [Voz], total: usize) -> Result<Pcm> {
    mezclar_con(musica, voces, total, &MezclaConsumo::default())
}
fn mezclar_con(musica: &mut FuenteAudio, voces: &mut [Voz], total: usize, mezcla: &MezclaConsumo) -> Result<Pcm> {
    let mut mezclador = Mezclador::con_mezcla(voces, mezcla);
    let mut data = Vec::with_capacity(total * 2);
    mezclador.procesar(musica, voces, total, &mut data)?;
    Ok(Pcm { channels: 2, data })
}

/// Cabecera WAV PCM16 de 44 B con el total ya conocido, byte a
/// byte la de `native::write_wav` (identidad probada en pruebas):
/// permite escribir en flujo sin materializar la salida ni
/// reescribir tamaños al final.
fn cabecera_wav(canales: u16, muestras: usize) -> Result<[u8; 44]> {
    if !matches!(canales, 1 | 2 | 6) {
        return Err("unsupported channel count".into());
    }
    let count = muestras
        .checked_mul(canales as usize)
        .ok_or("audio size overflow")?;
    let size = u32::try_from(count.checked_mul(2).ok_or("audio size overflow")?)?;
    let riff = size.checked_add(36).ok_or("RIFF overflow")?;
    let mut cabecera = [0u8; 44];
    cabecera[0..4].copy_from_slice(b"RIFF");
    cabecera[4..8].copy_from_slice(&riff.to_le_bytes());
    cabecera[8..16].copy_from_slice(b"WAVEfmt ");
    cabecera[16..20].copy_from_slice(&16u32.to_le_bytes());
    cabecera[20..22].copy_from_slice(&1u16.to_le_bytes());
    cabecera[22..24].copy_from_slice(&canales.to_le_bytes());
    cabecera[24..28].copy_from_slice(&(SR as u32).to_le_bytes());
    cabecera[28..32].copy_from_slice(&(SR as u32 * canales as u32 * 2).to_le_bytes());
    cabecera[32..34].copy_from_slice(&(canales * 2).to_le_bytes());
    cabecera[34..36].copy_from_slice(&16u16.to_le_bytes());
    cabecera[36..40].copy_from_slice(b"data");
    cabecera[40..44].copy_from_slice(&size.to_le_bytes());
    Ok(cabecera)
}

fn escribir_bloque_pcm16(w: &mut impl Write, bloque: &[i16], bytes: &mut Vec<u8>) -> Result<()> {
    bytes.clear();
    bytes.reserve(bloque.len() * 2);
    for v in bloque {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    w.write_all(bytes)?;
    Ok(())
}

/// Música sola materializada (limpieza/loudness) con el ajuste
/// de params aplicado antes de esas etapas: mismo orden declarado
/// mezcla -> limpieza -> loudness. Sin ajuste, PCM intacto.
fn aplicar_mezcla_musica_pcm(pcm: Pcm, mezcla: &MezclaConsumo) -> Pcm {
    if mezcla.es_defecto() {
        return pcm;
    }
    let (g, (pl, pr)) = mezcla.factores_musica_sola();
    let canales = pcm.channels.max(1) as usize;
    let mut data = Vec::with_capacity(pcm.frames() * 2);
    for i in 0..pcm.frames() {
        let l = f64::from(pcm.data[i * canales]) / 32768.0;
        let r = if canales > 1 {
            f64::from(pcm.data[i * canales + 1]) / 32768.0
        } else {
            l
        };
        for v in [l * g * pl, r * g * pr] {
            data.push((v.clamp(-0.95, 0.95) * 32767.0).round() as i16);
        }
    }
    Pcm { channels: 2, data }
}

/// Escribe la mezcla como WAV estéreo en flujo, en bloques de
/// `bloque` muestras: cabecera con total conocido y un solo bloque
/// PCM + uno de bytes reutilizados. Salida idéntica muestra a
/// muestra (y byte a byte) a `write_wav(mezclar(...))`.
fn escribir_mezcla_wav_con(
    w: &mut impl Write,
    musica: &mut FuenteAudio,
    voces: &mut [Voz],
    total: usize,
    bloque: usize,
    mezcla: &MezclaConsumo,
) -> Result<()> {
    if bloque == 0 {
        return Err("bloque de mezcla vacío".into());
    }
    w.write_all(&cabecera_wav(2, total)?)?;
    let mut mezclador = Mezclador::con_mezcla(voces, mezcla);
    let mut pcm: Vec<i16> = Vec::new();
    let mut bytes: Vec<u8> = Vec::new();
    let mut restantes = total;
    while restantes > 0 {
        let n = restantes.min(bloque);
        pcm.clear();
        mezclador.procesar(musica, voces, n, &mut pcm)?;
        escribir_bloque_pcm16(w, &pcm, &mut bytes)?;
        restantes -= n;
    }
    Ok(())
}

/// Sin voces: la música tal cual (recortada/rellenada con
/// silencio, exacto), también en flujo por bloques en vez de
/// entregar el PCM entero a `write_wav`.
fn escribir_mezcla_wav(
    w: &mut impl Write,
    musica: &mut FuenteAudio,
    voces: &mut [Voz],
    total: usize,
    bloque: usize,
) -> Result<()> {
    escribir_mezcla_wav_con(w, musica, voces, total, bloque, &MezclaConsumo::default())
}

fn escribir_musica_wav(
    w: &mut impl Write,
    musica: &mut FuenteAudio,
    total: usize,
    bloque: usize,
) -> Result<()> {
    escribir_musica_wav_con(w, musica, total, bloque, &MezclaConsumo::default())
}

fn escribir_musica_wav_con(
    w: &mut impl Write,
    musica: &mut FuenteAudio,
    total: usize,
    bloque: usize,
    mezcla: &MezclaConsumo,
) -> Result<()> {
    if bloque == 0 {
        return Err("bloque de mezcla vacío".into());
    }
    if !mezcla.es_defecto() {
        // Con ajuste de params la salida es estéreo con
        // música x bus enrutado x mezcla completa x master
        // (gain/pan/mute/solo) y limitador de techo 0,95, misma
        // ley que el mezclador con voces.
        w.write_all(&cabecera_wav(2, total)?)?;
        let (g, (pl, pr)) = mezcla.factores_musica_sola();
        let mut pcm: Vec<i16> = Vec::new();
        let mut bytes: Vec<u8> = Vec::new();
        let mut posicion = 0usize;
        while posicion < total {
            let n = (total - posicion).min(bloque);
            pcm.clear();
            for i in posicion..posicion + n {
                let (l, r) = musica.estereo_en(i)?;
                for v in [l * g * pl, r * g * pr] {
                    pcm.push((v.clamp(-0.95, 0.95) * 32767.0).round() as i16);
                }
            }
            escribir_bloque_pcm16(w, &pcm, &mut bytes)?;
            posicion += n;
        }
        return Ok(());
    }
    w.write_all(&cabecera_wav(musica.channels(), total)?)?;
    let canales = musica.channels() as usize;
    let mut pcm: Vec<i16> = Vec::new();
    let mut bytes: Vec<u8> = Vec::new();
    let mut posicion = 0usize;
    while posicion < total {
        let n = (total - posicion).min(bloque);
        pcm.clear();
        pcm.reserve(n * canales);
        for i in posicion..posicion + n {
            for c in 0..canales {
                pcm.push(musica.muestra(i, c)?);
            }
        }
        escribir_bloque_pcm16(w, &pcm, &mut bytes)?;
        posicion += n;
    }
    Ok(())
}

/// Clips que aportan audio según la misma regla de la ruta FFmpeg:
/// pista de audio, o clip con candidatos de voz solapando el rango
/// fuente. Fuera de perfil (audio no WAV PCM16 48 kHz, p. ej. voz
/// embebida en un Y4M o en un MP4) se abstiene con motivo antes de
/// crear ningún archivo: nunca se omite la voz en silencio.
fn voces_del_proyecto(p: &Project, mezcla: &MezclaConsumo) -> Result<Vec<Voz>> {
    let mut voces = Vec::new();
    // Audio embebido decodificado una vez por asset (varios clips
    // del mismo material comparten el PCM).
    let mut embebidos: BTreeMap<PathBuf, std::sync::Arc<Pcm>> = BTreeMap::new();
    for track in &p.tracks {
        for clip in &track.clips {
            let asset = p
                .assets
                .iter()
                .find(|a| a.id == clip.asset_id)
                .ok_or("asset missing")?;
            let duracion = p.profile.samples_at(clip.frames);
            let activo = asset.map.has_audio
                && (track.kind == TrackKind::Audio
                    || asset.map.voice_candidates.iter().any(|s| {
                        s.start < clip.source_start + duracion && s.end > clip.source_start
                    }));
            if !activo {
                continue;
            }
            let audio = if native::is_wav(&asset.path) {
                FuenteAudio::abrir(&asset.path).map_err(|e| {
                    format!(
                        "abstención de motor: audio del clip {} fuera del perfil nativo \
                         (WAV PCM16 44,1/48 kHz mono/estéreo): {e}",
                        clip.id
                    )
                })?
            } else {
                // Audio embebido de cámara (AAC/Opus/… en la tabla
                // medida) decodificado por el motor propio a 48 kHz.
                // Fuera de la tabla: abstención con el motivo del
                // decodificador, nunca voz omitida en silencio.
                if !embebidos.contains_key(&asset.path) {
                    let canales = douno_media_io::camara::audio48(&asset.path).map_err(|e| {
                        format!(
                            "abstención de motor: audio embebido del clip {} ({}) fuera de la tabla medida propia: {e}",
                            clip.id,
                            asset.path.display()
                        )
                    })?;
                    if canales.is_empty() || canales.len() > 2 {
                        return Err(format!(
                            "abstención de motor: audio embebido del clip {} con {} canales; la mezcla propia es mono/estéreo",
                            clip.id,
                            canales.len()
                        )
                        .into());
                    }
                    let n = canales[0].len();
                    let mut data = Vec::with_capacity(n * canales.len());
                    for i in 0..n {
                        for canal in &canales {
                            data.push(
                                (canal[i].clamp(-1., 1.) * 32767.)
                                    .round()
                                    .clamp(-32768., 32767.) as i16,
                            );
                        }
                    }
                    embebidos.insert(
                        asset.path.clone(),
                        std::sync::Arc::new(Pcm {
                            channels: canales.len() as u16,
                            data,
                        }),
                    );
                }
                FuenteAudio::Compartido(embebidos[&asset.path].clone())
            };
            let (ganancia, pan) = mezcla.ajuste_voz(clip.id, track.id);
            let (surround, centro, lfe) = mezcla.ajuste_voz_51(clip.id, track.id);
            voces.push(Voz {
                inicio_cuadro: clip.start_frame,
                inicio: usize::try_from(p.profile.samples_at(clip.start_frame))?,
                fuente: usize::try_from(clip.source_start)?,
                duracion: usize::try_from(duracion)?,
                audio,
                ganancia,
                pan,
                surround,
                centro,
                lfe,
            });
        }
    }
    Ok(voces)
}

// ------------------------------------------------------------ color
// Grade/look y LUT creativa en la salida nativa, mismo orden y mismo
// horneado que la ruta FFmpeg de entrega (`entrega.rs`): grade →
// cubo 33³ (`grade_cube`), después LUT `.cube` creativa. Aquí ambos
// se componen en un solo cubo 33³ muestreado tetraédricamente
// (`Lut3d::sample`, la misma interpolación por defecto de `lut3d`)
// sobre RGB obtenido del YUV420 de salida con la convención
// declarada del perfil nativo: BT.709 rango limitado (la etiqueta
// `C420jpeg` del Y4M no manda; ver docs/MOTOR-NATIVO-Y-FFMPEG.md).
// La ruta FFmpeg convierte YUV↔RGB con el defecto de swscale
// (BT.601 limitado sin etiquetas): la diferencia se mide en la
// prueba de paridad, no se finge igualdad. Croma: nearest al subir
// (como el escalado) y promedio 2×2 al bajar.

/// Cue de subtítulo para la entrega nativa: tiempos en muestras a
/// 48 kHz sobre la línea de tiempo (la misma unidad que la pista
/// del documento en el journal), líneas de texto plano.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CueNativo {
    pub inicio: u64,
    pub fin: u64,
    pub lineas: Vec<String>,
}

/// Formato de sidecar de subtítulos generado por el motor propio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatoSubtitulos {
    Srt,
    Vtt,
    Ttml,
}
impl FormatoSubtitulos {
    /// Enumeración canónica para el inventario del editor.
    pub const TODOS: [Self; 3] = [Self::Srt, Self::Vtt, Self::Ttml];
    pub fn extension(self) -> &'static str {
        match self {
            Self::Srt => "srt",
            Self::Vtt => "vtt",
            Self::Ttml => "ttml",
        }
    }
    pub fn desde_nombre(nombre: &str) -> Result<Self> {
        match nombre.to_ascii_lowercase().as_str() {
            "srt" => Ok(Self::Srt),
            "vtt" | "webvtt" => Ok(Self::Vtt),
            "ttml" => Ok(Self::Ttml),
            otro => Err(format!(
                "abstención de motor: formato de subtítulos desconocido {otro:?}; usa srt, vtt o ttml"
            )
            .into()),
        }
    }
}

/// Título quemado en la salida nativa: texto (líneas separadas por
/// `\n`) activo en `[inicio, fin)` muestras a 48 kHz sobre la línea
/// de tiempo — un cuadro lo lleva si su muestra inicial cae en el
/// rango —, en barra baja semitransparente con glifos propios
/// deterministas (ver `glifo`). Declarativo: listo para que el
/// journal lo registre y lo deshaga como cualquier otra opción;
/// hoy no hay superficie de panel que lo emita.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TituloNativo {
    pub inicio: u64,
    pub fin: u64,
    pub texto: String,
}

/// Efecto VFX journalado sobre un rango de cuadros de la línea de
/// tiempo `[inicio, fin)`: keying/despill, máscara feather y/o
/// máscara trackeada, las mismas primitivas tipadas del journal
/// (`keying`, `feather_mask`, `tracked_mask`) sin lógica duplicada.
/// El alfa resultante (keyer × máscara) compone el cuadro sobre
/// negro limitado: la línea nativa es de una pista y el fondo
/// declarado es negro, nunca otro clip inventado. La máscara se
/// evalúa en cuadro local `t − inicio`, como en el compositor del
/// editor. La trackeada exige un paso por cuadro del rango y en un
/// frame perdido declarado se abstiene como en el editor: la capa
/// no se compone ese cuadro (alfa 0 sobre negro), nunca se aplica
/// en la posición vieja. Feather y trackeada en el mismo rango se
/// abstienen (el editor las declara en conflicto en la capa).
#[derive(Debug, Clone)]
pub struct EfectoNativo {
    pub inicio: u64,
    pub fin: u64,
    pub keyer: Option<Keyer>,
    pub mascara: Option<FeatherMask>,
    pub mascara_trackeada: Option<TrackedMask>,
}

/// Transición journalada (`transition`) entre los dos segmentos de
/// vídeo contiguos que se tocan en el cuadro `corte` de la línea de
/// tiempo, con la `Spec` exacta aprobada. Se compone con el mismo
/// `dissolve::compose` del editor en luz lineal premultiplicada y
/// con handles reales de fuente, como el puente del compositor:
/// antes del corte el entrante lee su material previo al inicio
/// programado y después el saliente lee su cola; nunca se congela
/// un cuadro para fingir el handle (eso es el fundido cruzado de
/// entrega, otra opción). La ventana
/// `[corte − head, corte + tail)` debe caber en los dos segmentos y
/// no solapar otra transición, y los handles deben existir en la
/// fuente: si no, abstención nombrando el corte antes de crear
/// archivos. El menú entero (33/33) compone con la misma semántica
/// del puente del editor: `Slit`/`Echo` leen los cuadros vecinos
/// reales clampados al segmento, `Flow` estima el flujo entre los
/// cuadros del corte y deforma la mezcla, y `Ramp` remuestrea la
/// ventana con el retime del puente. Los extremos de la ventana
/// son el saliente/entrante byte a byte (el `compose` del editor
/// también los copia exactos en luz lineal; aquí se evita además
/// la ida y vuelta YUV).
#[derive(Debug, Clone)]
pub struct TransicionNativa {
    pub corte: u64,
    pub spec: dissolve::Spec,
    /// Malla de morphing cuando `spec.kind == Morphing`.
    pub morph: Option<Box<douno_linear_render::morphing::Morph>>,
}

/// Estabilización journalada (`stabilization`) del segmento que
/// ocupa `[inicio, fin)`: un offset inverso de UV por cuadro local
/// (ppm) y zoom compartido, la misma geometría del compositor
/// (`layer_fx::Stabilizer`): `uv' = (uv − ½)·(10⁶/zoom) + ½ +
/// offset`, muestreo bilineal en luz lineal y fuera de `[0,1)` el
/// fondo negro declarado. El rango debe casar un segmento exacto
/// y `offsets.len() == fin − inicio` (el `Stabilizer` acota a 120
/// cuadros); si el montaje parte el clip en segmentos, se abstiene
/// nombrando el rango en vez de aplicar a un trozo. Un cuadro con
/// offset cero y zoom 1 es identidad exacta y no se remuestrea.
#[derive(Debug, Clone)]
pub struct EstabilizacionNativa {
    pub inicio: u64,
    pub fin: u64,
    pub offsets: Vec<[i32; 2]>,
    pub zoom_ppm: u32,
}

/// Retime τ journalado (`freeze_reverse`) del segmento que empieza
/// en el cuadro `inicio` de la línea de tiempo: la duración de
/// salida es la del segmento (cuadros programados) y la fuente se
/// muestrea en τ(t) con la rampa exacta del editor
/// (`linear::retime::sample`). El audio de la voz de ese segmento
/// se estira con WSOLA consumiendo τ(fin) de fuente; velocidad
/// media fuera de [0,5×, 2×] o freeze/reverse con voz se abstiene
/// antes de crear archivos (el vídeo sí admite freeze/reverse).
#[derive(Debug, Clone)]
pub struct RetimeNativo {
    pub inicio: u64,
    pub ramp: Ramp,
}

/// Limpieza de audio en la mezcla final, antes de loudness: las
/// mismas etapas y orden de la cadena del editor
/// (`audio_cleanup::clean`): de-click → de-hum (auto resuelto
/// midiendo, abstención sin notch declarada) → reducción espectral
/// con perfil de ruido → de-esser → gate/EQ/compresor/limitador.
/// La normalización LUFS de la cadena es aquí `loudness`, la etapa
/// siguiente declarada. Sin perfil, pedir reducción espectral se
/// abstiene: no se inventa el perfil.
#[derive(Debug, Clone, Default)]
pub struct LimpiezaNativa {
    pub declick: Option<douno_audio_analysis::cleanup::Declick>,
    pub dehum: Option<douno_audio_analysis::cleanup::Dehum>,
    pub reduccion_ruido_db: Option<f64>,
    /// Perfil de solo ruido estéreo 48 kHz (0,25–10 s).
    pub perfil_ruido: Option<Vec<[f32; 2]>>,
    pub deesser: Option<douno_audio_analysis::cleanup::Deesser>,
    pub dsp: douno_audio_analysis::audio_dsp::Settings,
}
impl LimpiezaNativa {
    /// Perfil por defecto medido (el `limpieza=true` de params):
    /// las mismas etapas del preset de diálogo del editor
    /// (`Cleanup::dialogue`) resueltas midiendo el material —
    /// de-click con umbrales del histograma del programa, de-hum
    /// auto (detecta 50/60 Hz y se abstiene sin notch si no hay
    /// hum claro, declarado en las etapas), de-esser y DSP de
    /// diálogo (gate/EQ/compresor/limitador) — sin reducción
    /// espectral: esa exige un perfil de solo ruido real y no se
    /// inventa (params `reduccion_ruido_db` + `perfil_ruido`).
    /// Tampoco normaliza loudness: eso es el param `lufs`.
    pub fn perfil_defecto() -> Self {
        let mut dsp = douno_audio_analysis::audio_dsp::Settings::dialogue_preset();
        dsp.dialogue.quiet_db = 10.0;
        Self {
            declick: Some(douno_audio_analysis::cleanup::Declick::default()),
            dehum: Some(douno_audio_analysis::cleanup::Dehum {
                auto: true,
                ..Default::default()
            }),
            reduccion_ruido_db: None,
            perfil_ruido: None,
            deesser: Some(douno_audio_analysis::cleanup::Deesser::default()),
            dsp,
        }
    }
    /// Perfil suave (`limpieza="suave"`): solo las etapas que se
    /// resuelven midiendo y no colorean — de-click + de-hum auto.
    pub fn perfil_suave() -> Self {
        Self {
            declick: Some(douno_audio_analysis::cleanup::Declick::default()),
            dehum: Some(douno_audio_analysis::cleanup::Dehum {
                auto: true,
                ..Default::default()
            }),
            ..Default::default()
        }
    }
}

/// Opciones de la entrega nativa más allá del proyecto: color,
/// subtítulos, fundido cruzado y títulos quemados. Sin opciones,
/// la salida es byte a byte la histórica.
///
/// Orden de composición de vídeo declarado: segmento con su
/// estabilización por clip → transición journalada o fundido
/// cruzado de entrega (pedir ambos se abstiene: doble transición)
/// → efectos VFX (keying/máscara/trackeada sobre negro) → color
/// grade/LUT →
/// capas motion (sólido/plantilla/expresión con blend, sin pasar
/// por el grade) → escenas 3D (source-over en luz lineal, mismo
/// render que el preview) → títulos quemados. Orden de audio declarado:
/// mezcla voz+música (con τ/WSOLA por segmento) → limpieza →
/// loudness.
/// Ajuste de mezcla resuelto desde `Project.params`
/// (audio/mezcla gain_db/pan/mute/solo por proyecto/clip/track/bus).
/// Ley de paneo balance: pan 0 = identidad exacta, pan -1 silencia
/// el derecho y viceversa (declarado, sin -3 dB oculto).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AjusteMezcla {
    pub gain_db: f64,
    pub pan: f64,
    pub mute: bool,
    pub solo: bool,
    /// Colocación 5.1: -1 frente (defecto) .. +1 atrás, ley de
    /// potencia constante frente/traseros. Solo toca muestras
    /// en layout 5.1 con mezcla de buses; en estéreo no cambia
    /// nada (declarado en el recibo del consumidor).
    pub surround: f64,
    /// Ganancia 0..1 al canal central desde la suma mono.
    pub centro: f64,
    /// Ganancia 0..1 al LFE desde la suma mono (sin filtrar,
    /// declarado: el corte de graves es del sistema de escucha).
    pub lfe: f64,
}
impl Default for AjusteMezcla {
    fn default() -> Self {
        Self { gain_db: 0.0, pan: 0.0, mute: false, solo: false,
               surround: -1.0, centro: 0.0, lfe: 0.0 }
    }
}
impl AjusteMezcla {
    pub fn es_defecto(&self) -> bool {
        self.gain_db == 0.0 && self.pan == 0.0 && !self.mute && !self.solo
    }
    /// ¿Pide colocación 5.1 distinta del frente pelado?
    pub fn tiene_51(&self) -> bool {
        self.surround > -1.0 || self.centro > 0.0 || self.lfe > 0.0
    }
    fn ganancia(&self) -> f64 {
        if self.mute { 0.0 } else { 10f64.powf(self.gain_db / 20.0) }
    }
}
pub(crate) fn balance_pan(pan: f64) -> (f64, f64) {
    let pan = pan.clamp(-1.0, 1.0);
    if pan <= 0.0 { (1.0, 1.0 + pan) } else { (1.0 - pan, 1.0) }
}

/// Mezcla completa consumida por el render nativo. `voces` es el
/// bus de clips (bus:voz), `musica` el bus de música (bus:musica)
/// y `master` el proyecto. Buses genéricos `bus:<nombre>`: su
/// ajuste (gain/pan/mute/solo) se compone sobre cada fuente
/// enrutada a ese nombre — clip (`ruta_clip`, manda sobre la de
/// su pista), pista (`ruta_track`) o la música (`ruta_musica`) —
/// y sobre la suma completa si el bus se declara de mezcla
/// completa (`buses_mezcla_completa`, alcance declarado; su solo
/// no silencia nada porque contiene toda la mezcla). Un bus sin
/// fuentes enrutadas ni alcance completo no toca ninguna muestra
/// (declarado en el recibo del consumidor, nunca aplicado a todo
/// en silencio). Enrutar una voz a `musica` compone el ajuste de
/// música sobre ella y la música a `voz` el de voces; enrutar a
/// `master`/`voz` (voz) o `master`/`musica` (música) es la ruta
/// que ya lleva la cadena, sin doble conteo. Solo: si alguna
/// fuente o bus enrutado tiene solo, las demás callan; mute gana
/// a solo en la misma fuente.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MezclaConsumo {
    pub master: AjusteMezcla,
    pub musica: AjusteMezcla,
    pub voces: AjusteMezcla,
    pub por_clip: BTreeMap<u64, AjusteMezcla>,
    pub por_track: BTreeMap<u64, AjusteMezcla>,
    /// Ajustes de buses genéricos por nombre normalizado
    /// (minúsculas), sin los canónicos voz/musica/master.
    pub buses: BTreeMap<String, AjusteMezcla>,
    /// Bus asignado por clip (param `bus=<nombre>` del clip).
    pub ruta_clip: BTreeMap<u64, String>,
    /// Bus asignado por pista (param `bus=<nombre>` de la pista).
    pub ruta_track: BTreeMap<u64, String>,
    /// Bus asignado a la música (param `bus=<nombre>` de música).
    pub ruta_musica: Option<String>,
    /// Buses genéricos declarados de mezcla completa.
    pub buses_mezcla_completa: BTreeSet<String>,
}
impl MezclaConsumo {
    /// ¿El bus genérico llega a alguna muestra? Solo si tiene
    /// fuentes enrutadas o alcance de mezcla completa.
    fn bus_activo(&self, nombre: &str) -> bool {
        self.buses_mezcla_completa.contains(nombre)
            || self.ruta_musica.as_deref() == Some(nombre)
            || self.ruta_clip.values().any(|r| r == nombre)
            || self.ruta_track.values().any(|r| r == nombre)
    }
    pub fn es_defecto(&self) -> bool {
        // Solo en master no silencia nada (contiene la mezcla):
        // no cuenta como ajuste que cambie muestras.
        let master = AjusteMezcla {
            solo: false,
            ..self.master
        };
        master.es_defecto()
            && self.musica.es_defecto()
            && self.voces.es_defecto()
            && self.por_clip.values().all(|a| a.es_defecto())
            && self.por_track.values().all(|a| a.es_defecto())
            && self.buses.iter().all(|(nombre, a)| {
                // Bus inactivo o solo-solo de mezcla completa:
                // ninguna muestra cambia, salida histórica intacta.
                !self.bus_activo(nombre)
                    || (self.buses_mezcla_completa.contains(nombre)
                        && AjusteMezcla { solo: false, ..*a }.es_defecto())
                    || a.es_defecto()
            })
    }
    fn hay_solo(&self) -> bool {
        self.musica.solo
            || self.voces.solo
            || self.por_clip.values().any(|a| a.solo)
            || self.por_track.values().any(|a| a.solo)
            || self.buses.iter().any(|(nombre, a)| {
                a.solo && !self.buses_mezcla_completa.contains(nombre) && self.bus_activo(nombre)
            })
    }
    /// Ajuste extra que aporta enrutar una voz al bus `nombre`:
    /// `voz`/`master` ya van en su cadena (sin doble conteo),
    /// `musica` compone el bus de música, otro nombre el genérico.
    fn bus_extra_voz(&self, nombre: Option<&str>) -> AjusteMezcla {
        match nombre {
            None | Some("voz" | "voice" | "dialogo" | "master") => AjusteMezcla::default(),
            Some("musica" | "música" | "music") => self.musica,
            Some(n) => self.bus_generico(n),
        }
    }
    /// Ajuste extra que aporta enrutar la música al bus `nombre`.
    fn bus_extra_musica(&self) -> AjusteMezcla {
        match self.ruta_musica.as_deref() {
            None | Some("musica" | "música" | "music" | "master") => AjusteMezcla::default(),
            Some("voz" | "voice" | "dialogo") => self.voces,
            Some(n) => self.bus_generico(n),
        }
    }
    /// Ajuste genérico con el solo enmascarado si el bus es de
    /// mezcla completa: su solo no silencia ni rescata fuentes.
    fn bus_generico(&self, nombre: &str) -> AjusteMezcla {
        let a = self.buses.get(nombre).copied().unwrap_or_default();
        if self.buses_mezcla_completa.contains(nombre) {
            AjusteMezcla { solo: false, ..a }
        } else {
            a
        }
    }
    pub(crate) fn ganancia_musica(&self) -> f64 {
        let bus = self.bus_extra_musica();
        let solo_propio = self.musica.solo || bus.solo;
        if (self.hay_solo() && !solo_propio) || self.musica.mute || bus.mute {
            0.0
        } else {
            10f64.powf((self.musica.gain_db + bus.gain_db) / 20.0)
        }
    }
    pub(crate) fn pan_musica(&self) -> f64 {
        (self.musica.pan + self.bus_extra_musica().pan).clamp(-1.0, 1.0)
    }
    pub(crate) fn ganancia_master(&self) -> f64 {
        self.master.ganancia()
    }
    /// (ganancia lineal, pan) compuestos de los buses declarados
    /// de mezcla completa, sobre la suma voces+música. Su solo
    /// no entra: contienen toda la mezcla.
    pub(crate) fn ajuste_mezcla_completa(&self) -> (f64, f64) {
        let mut gain_db = 0.0;
        let mut pan = 0.0;
        for nombre in &self.buses_mezcla_completa {
            let a = self.buses.get(nombre).copied().unwrap_or_default();
            if a.mute {
                return (0.0, 0.0);
            }
            gain_db += a.gain_db;
            pan += a.pan;
        }
        (10f64.powf(gain_db / 20.0), pan.clamp(-1.0, 1.0))
    }
    /// Factores de la ruta música-sola (sin voces): la misma ley
    /// del mezclador — música x bus enrutado x mezcla completa x
    /// master, paneos como producto de balances.
    pub(crate) fn factores_musica_sola(&self) -> (f64, (f64, f64)) {
        let (gc, pc) = self.ajuste_mezcla_completa();
        let g = self.ganancia_musica() * gc * self.ganancia_master();
        let (pl, pr) = balance_pan(self.pan_musica());
        let (cl, cr) = balance_pan(pc);
        let (ql, qr) = balance_pan(self.master.pan);
        (g, (pl * cl * ql, pr * cr * qr))
    }
    /// ¿Alguna fuente/bus pide colocación 5.1? Entonces la
    /// entrega 5.1 es mezcla de buses real, no upmix.
    pub fn tiene_51(&self) -> bool {
        self.master.tiene_51() || self.musica.tiene_51() || self.voces.tiene_51()
            || self.por_clip.values().any(|a| a.tiene_51())
            || self.por_track.values().any(|a| a.tiene_51())
            || self.buses.iter().any(|(n, a)| a.tiene_51() && self.bus_activo(n))
    }
    /// Composición 5.1 de una cadena: surround suma offsets
    /// desde el frente acotado a atrás; centro/lfe manda el
    /// mayor (no se apilan ganancias de canal).
    fn componer_51(cadena: &[AjusteMezcla]) -> (f64, f64, f64) {
        let offset: f64 = cadena.iter().map(|a| a.surround + 1.0).sum();
        ((-1.0 + offset).clamp(-1.0, 1.0),
         cadena.iter().map(|a| a.centro).fold(0.0, f64::max),
         cadena.iter().map(|a| a.lfe).fold(0.0, f64::max))
    }
    pub(crate) fn ajuste_voz_51(&self, clip: u64, track: u64) -> (f64, f64, f64) {
        let c = self.por_clip.get(&clip).copied().unwrap_or_default();
        let t = self.por_track.get(&track).copied().unwrap_or_default();
        let ruta = self.ruta_clip.get(&clip).or_else(|| self.ruta_track.get(&track));
        let bus = self.bus_extra_voz(ruta.map(String::as_str));
        Self::componer_51(&[self.voces, bus, t, c])
    }
    pub(crate) fn musica_51(&self) -> (f64, f64, f64) {
        Self::componer_51(&[self.musica, self.bus_extra_musica()])
    }
    /// Colocación global (buses de mezcla completa + master):
    /// rotación frente/traseros y aportes centro/lfe sobre la suma.
    pub(crate) fn global_51(&self) -> (f64, f64, f64) {
        let mut cadena: Vec<AjusteMezcla> = self.buses_mezcla_completa.iter()
            .map(|n| self.buses.get(n).copied().unwrap_or_default()).collect();
        cadena.push(self.master);
        Self::componer_51(&cadena)
    }
    /// (ganancia lineal, pan) de la voz de un clip: compone
    /// bus voces x bus enrutado (clip manda sobre pista) x track
    /// x clip; pan suma acotado a -1..1.
    pub(crate) fn ajuste_voz(&self, clip: u64, track: u64) -> (f64, f64) {
        let c = self.por_clip.get(&clip).copied().unwrap_or_default();
        let t = self.por_track.get(&track).copied().unwrap_or_default();
        let ruta = self
            .ruta_clip
            .get(&clip)
            .or_else(|| self.ruta_track.get(&track));
        let bus = self.bus_extra_voz(ruta.map(String::as_str));
        let solo_propio = self.voces.solo || c.solo || t.solo || bus.solo;
        if (self.hay_solo() && !solo_propio) || self.voces.mute || c.mute || t.mute || bus.mute {
            return (0.0, 0.0);
        }
        let g = 10f64.powf((self.voces.gain_db + bus.gain_db + t.gain_db + c.gain_db) / 20.0);
        (
            g,
            (self.voces.pan + bus.pan + t.pan + c.pan).clamp(-1.0, 1.0),
        )
    }
}

/// Opacidad motion consumida: constante global, por tramo de clip
/// y keyframes (frame absoluto, valor 0..1, interpolación lineal,
/// extremos constantes). Se compone sobre negro limitado, misma
/// semántica declarada que los efectos VFX de una pista.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpacidadConsumo {
    pub global: Option<f32>,
    pub tramos: Vec<(u64, u64, f32)>,
    pub keyframes: Vec<(u64, f32)>,
}
impl OpacidadConsumo {
    pub fn es_defecto(&self) -> bool {
        self.global.is_none() && self.tramos.is_empty() && self.keyframes.is_empty()
    }
    pub fn en(&self, t: u64) -> f32 {
        let mut o = self.global.unwrap_or(1.0);
        for (inicio, fin, v) in &self.tramos {
            if *inicio <= t && t < *fin {
                o *= v;
            }
        }
        if !self.keyframes.is_empty() {
            let kf = &self.keyframes;
            let v = if t <= kf[0].0 {
                kf[0].1
            } else if t >= kf[kf.len() - 1].0 {
                kf[kf.len() - 1].1
            } else {
                let i = kf.partition_point(|k| k.0 <= t);
                let (a, b) = (kf[i - 1], kf[i]);
                a.1 + (b.1 - a.1) * ((t - a.0) as f32 / (b.0 - a.0) as f32)
            };
            o *= v;
        }
        o.clamp(0.0, 1.0)
    }
}

/// Grano VFX consumido (fx:grano): ruido determinista por
/// (semilla del proyecto, cuadro, píxel) sumado a la luma con
/// amplitud `cantidad` 0..1 sobre el rango limitado. Mismo cuadro
/// = mismo grano en preview y export.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GranoConsumo {
    pub cantidad: f32,
    pub semilla: u64,
    pub inicio: u64,
    pub fin: u64,
}

/// Efecto de pila de clip consumido de params (`fx:<nombre>` /
/// `node:<id>` con tipo de la pila): el mismo `clip_fx::Fx` del
/// editor (desenfoque, viñeta, nitidez, glitch…) aplicado con el
/// mismo `Scratch` del puente, en luz lineal premultiplicada,
/// sobre su rango `[inicio, fin)`. Datamosh no entra aquí: exige
/// el historial temporal de la fuente (`mosh::History` del
/// puente) y se abstiene nombrado en el consumidor, no se simula.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FxClipConsumo {
    pub inicio: u64,
    pub fin: u64,
    pub fx: clip_fx::Fx,
}

#[derive(Debug, Clone, Default)]
pub struct OpcionesNativas {
    /// Grade/look (se hornea a cubo 33³, como en studio/entrega).
    pub grade: Option<PreviewGrade>,
    /// LUT creativa `.cube`, aplicada tras el grade.
    pub lut_cube: Option<PathBuf>,
    /// Cues de la pista del documento (muestras a 48 kHz).
    pub subtitulos: Vec<CueNativo>,
    /// Sidecars a generar; vacío con cues = los tres (srt/vtt/ttml).
    pub formatos_subtitulos: Vec<FormatoSubtitulos>,
    /// Fundido cruzado de N cuadros en cada frontera entre
    /// segmentos de video consecutivos (0 = sin fundido). La
    /// ventana de N cuadros se centra en el corte sin cambiar la
    /// duración: el peso del entrante en el cuadro j de la ventana
    /// es (j+1)/(N+1); antes del corte el entrante se congela en
    /// su primer cuadro y después el saliente en su último, así
    /// nunca se lee fuente fuera del segmento programado.
    pub fundido_cruzado_cuadros: u64,
    /// Títulos quemados sobre el video (tras fundido y color).
    pub titulos: Vec<TituloNativo>,
    /// Normalización loudness propia (BS.1770 + true-peak) sobre la
    /// mezcla final: ganancia lineal a objetivo LUFS con techo
    /// dBTP, abstención si el silencio/gate o el déficit declarado
    /// lo impiden. `None` = audio histórico sin tocar.
    pub loudness: Option<ObjetivoLoudness>,
    /// Capas motion del panel (sólido/plantilla/expresión ya
    /// resueltas a capas por el journal, `panel::capas_de_registros`):
    /// se componen con su blend en luz lineal sobre el cuadro.
    pub capas_motion: Vec<motion::Layer>,
    /// Efectos VFX por rango (keying/máscara/trackeada journalados).
    pub efectos: Vec<EfectoNativo>,
    /// Transiciones journaladas por corte, con handles reales.
    pub transiciones: Vec<TransicionNativa>,
    /// Estabilizaciones journaladas por segmento exacto.
    pub estabilizaciones: Vec<EstabilizacionNativa>,
    /// Retimes τ por segmento (freeze/reverse journalados).
    pub retimes: Vec<RetimeNativo>,
    /// Limpieza de audio sobre la mezcla final, antes de loudness.
    pub limpieza: Option<LimpiezaNativa>,
    /// Quema los cues de `subtitulos` como títulos en su ventana
    /// temporal (misma barra baja y fuente bitmap que los
    /// títulos), además de los sidecars pedidos. Solapes con
    /// títulos o entre cues y caracteres fuera del repertorio:
    /// abstención nombrando el cue, antes de crear archivos.
    pub subtitulos_quemados: bool,
    /// Escenas 3D del panel ya resueltas por el journal
    /// (`panel3d::escenas_de_registros`, expresiones horneadas):
    /// se renderizan con el mismo motor del preview y componen
    /// source-over en luz lineal sobre el cuadro.
    pub escenas3d: Vec<Escena>,
    /// Perfil de imagen de la salida Y4M. Defecto = base histórico
    /// (byte a byte el de siempre); extendido expande el fotograma
    /// canónico con la conversión declarada de
    /// `native::expandir_desde_canonico` (10-bit exacto `v<<2`,
    /// 4:2:2 replica filas de croma: no inventa detalle).
    pub perfil_salida: PerfilY4m,
    /// Grafos de color profesional journalados (primarias/curvas/
    /// secundaria/look del grafo residente), aplicados en orden
    /// tras grade/LUT y antes de motion, con scopes QC medidos
    /// sobre el cuadro producido. Señal distinta del perfil de
    /// trabajo (709 limitado 8-bit) = abstención antes de crear
    /// archivos.
    pub grafos_color: Vec<Grafo>,
    /// Color por plano/tramo: balances diagonales RGB journalados
    /// (capa de ajuste o cuentagotas de un tramo) aplicados solo
    /// en su ventana de cuadros, tras grade/LUT y antes de motion.
    /// Varios tramos solapados componen multiplicando ganancias.
    pub balances_tramo: Vec<BalanceTramo>,
    /// Matrices 3×3 por tramo (balance temperatura/tint Bradford
    /// por clip consumido de params): se componen en orden en luz
    /// lineal tras los balances diagonales y antes de capas/grafos.
    /// Vacío = camino histórico byte a byte.
    pub matrices_tramo: Vec<MatrizTramo>,
    /// Capas de color de la pila del editor (matriz no diagonal,
    /// exposición/saturación/máscara/qualifier, tramo parcial):
    /// se aplican en luz lineal con la misma pila del compositor
    /// (`looks::apply_stack`), tras grade/LUT y balances, antes de
    /// grafos de color y motion. Solo los cuadros dentro del
    /// intervalo de cada capa se tocan.
    pub capas_color: Vec<douno_linear_render::looks::ColorLayer>,
    /// Pipeline de color journalado (trim HDR→SDR, reducción
    /// temporal+bilateral, FP16/FP32, scopes y ΔE2000 medidos en
    /// salida): etapa final tras escenas 3D, mismo motor que el
    /// render de secuencia. `None` = sin pipeline declarado.
    pub pipeline_color: Option<douno_linear_render::pipeline_color::PipelineColorRender>,
    /// Efectos plugin WASM journalados, en orden de pila: aislados,
    /// fuel acotado, cuadro intacto si hay trap (abstención nombrada).
    pub plugins_wasm: Vec<douno_linear_render::capas_secuencia::CapaPluginWasm>,
    /// Capas de splats con cámara interpolada por cuadro (sin
    /// hornear a un ángulo), ordenadas por profundidad.
    pub capas_splats: Vec<douno_linear_render::capas_secuencia::CapaSplats>,
    /// Composiciones espaciales fase 4 (2.5D/3D PBR, volumétrica,
    /// dirección semántica, ramas/memoria): etapa final tras
    /// escenas 3D, mismo `render_frame` que preview.
    pub composiciones: Vec<douno_linear_render::espacial_fase4::ComposicionEspacial>,
    /// Mezcla consumida de params (gain/pan/mute/solo master,
    /// música, voces, por clip/track). Defecto = mezcla histórica
    /// byte a byte.
    pub mezcla: MezclaConsumo,
    /// Opacidad motion consumida de params (global/tramo/keyframes).
    pub opacidad: OpacidadConsumo,
    /// Grano VFX consumido de params (fx:grano por clip/proyecto).
    pub grano: Vec<GranoConsumo>,
    /// Pila de efectos de clip consumida de params (fx:/node:
    /// desenfoque, viñeta, nitidez…), en orden de pila.
    pub fx_clip: Vec<FxClipConsumo>,
    /// Precomposiciones Motion nombradas + qué capa instancia cuál
    /// (params motion|proyecto|precomp:<id> y layer:<id>:precomp):
    /// la escena motion del render las lleva y `prepare` expande.
    pub precomposiciones: std::collections::BTreeMap<String, motion::Scene>,
    pub precomp_de: std::collections::BTreeMap<String, motion::PrecompRef>,
    /// Grafo VFX nodal tipado journalado (vfx|proyecto|grafo) con
    /// su nodo salida: se ejecuta por canal RGB lineal tras la
    /// pila fx y antes de color/motion, entrada externa «imagen».
    /// Grafos VFX encadenados en orden (principal, relight,
    /// occlude, nodos IR): cada uno con su salida y serie de
    /// opacidad por fotograma absoluto si un enlace escalar IR lo
    /// modula (mezcla salida/entrada por ese factor).
    pub grafos_vfx: Vec<(
        douno_nucleos::vfx_nodal::GrafoVfx,
        String,
        Option<Vec<f32>>,
    )>,
    /// Canal paralelo lineal/no lineal complementario de la IR
    /// creativa (`ir|proyecto|sistema`): se aplica en luz lineal en
    /// su punto declarado, fuera del grafo. La misma opción consume
    /// preview (`aplicar_preview_rgb8`), paridad por construcción.
    pub canal_paralelo: Option<douno_nucleos::ir_creativa::CanalParalelo>,
    /// Digest del sistema IR creativo consumido (identidad en el
    /// RenderPlan; `None` = sin sistema journalado).
    pub ir_digest: Option<String>,
    /// Motor solicitado journalado (engine.select): identidad del
    /// plan + recibo; la ruta que no cubra abstiene sin fallback.
    pub motor_solicitado: Option<String>,
    /// Canales de audio de salida: 0/2 = estéreo histórico, 6 =
    /// 5.1 (L R C LFE Ls Rs) por upmix declarado de la mezcla
    /// estéreo final; otro valor abstiene antes de crear archivos.
    pub canales_salida: u16,
    /// PTS VFR por cuadro en muestras 48 kHz (export|proyecto|vfr):
    /// la entrega comprimida muxa duraciones variables reales; el
    /// máster Y4M sigue CFR declarado en el recibo.
    pub pts_vfr: Option<Vec<u64>>,
    /// Los mismos PTS VFR como racionales reducidos (segundos
    /// num/den exactos, sin resampleo silencioso): viajan al
    /// sidecar del máster y al recibo QC.
    pub pts_vfr_racional: Option<Vec<(u64, u64)>>,
    /// Control de cancelación/progreso de la cola (None =
    /// entrega directa histórica).
    pub control: Option<ControlEntrega>,
    /// Recibo de consumo de params ECAP fusionados en esta
    /// entrega (I-03): qué aplicó/abstuvo la autoridad params al
    /// unirse a la del journal. Viaja al informe de entrega
    /// nativa igual que en el puente; None = sin params.
    pub recibo_params: Option<crate::consumidor::ReciboConsumo>,
}

/// Balance diagonal de color de un tramo de la secuencia.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BalanceTramo {
    pub inicio: u64,
    pub fin: u64,
    pub ganancias: [f32; 3],
}

/// Matriz de color 3×3 de un tramo (temperatura/tint Bradford por
/// clip): no diagonal, por eso no cabe en `BalanceTramo`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MatrizTramo {
    pub inicio: u64,
    pub fin: u64,
    pub matriz: [[f32; 3]; 3],
}

/// Lo que la entrega nativa publicó, para el informe del llamador.
#[derive(Debug, Clone)]
pub struct InformeNativo {
    pub cuadros: u64,
    pub muestras: usize,
    /// Descripción del color aplicado (`None` = sin tocar).
    pub color: Option<String>,
    /// Sidecars de subtítulos escritos junto a la salida.
    pub sidecars_subtitulos: Vec<PathBuf>,
    /// Transiciones compuestas: fronteras con fundido cruzado de
    /// entrega más transiciones journaladas (nunca ambas a la vez).
    pub transiciones: usize,
    /// Estabilizaciones por segmento compuestas en la salida.
    pub estabilizaciones: usize,
    /// Títulos quemados en la salida.
    pub titulos_quemados: usize,
    /// Informe loudness medido antes/después (`None` = sin
    /// normalización pedida).
    pub loudness: Option<InformeLoudness>,
    /// Capas motion compuestas en la salida.
    pub capas_motion: usize,
    /// Efectos VFX (keying/máscara) aplicados por rango.
    pub efectos_vfx: usize,
    /// Retimes τ aplicados, con duración de salida y fuente
    /// consumida exactas por segmento.
    pub retimes: Vec<String>,
    /// Etapas de limpieza aplicadas sobre la mezcla final
    /// (`None` = sin limpieza pedida).
    pub limpieza: Option<Vec<String>>,
    /// Cues de subtítulos quemados en la salida (0 = no pedidos).
    pub subtitulos_quemados: usize,
    /// Escenas 3D compuestas en la salida.
    pub escenas3d: usize,
    /// Canales de audio escritos en el WAV (2 estéreo, 6 = 5.1).
    pub canales_audio: u16,
    /// Cómo se hizo el 5.1: mezcla de buses real o upmix
    /// declarado (`None` en estéreo).
    pub mezcla51: Option<String>,
    /// Nodos del grafo VFX ejecutados por cuadro (0 = sin grafo).
    pub nodos_vfx: usize,
    /// Canal paralelo IR aplicado por cuadro (false = sin canal).
    pub canal_paralelo: bool,
    /// Digest del sistema IR creativo consumido, si lo hubo.
    pub ir_digest: Option<String>,
    /// Informe del pipeline de color del último cuadro (trim/scopes/
    /// ΔE2000 en salida), si hay pipeline journalado.
    pub pipeline_color: Option<douno_linear_render::pipeline_color::InformePipeline>,
    /// Informes de plugins WASM del último cuadro aplicado.
    pub plugins_wasm: Vec<douno_linear_render::capas_secuencia::InformeCapaWasm>,
    /// Informes de capas de splats del último cuadro aplicado.
    pub capas_splats: Vec<douno_linear_render::capas_secuencia::InformeCapaSplats>,
    /// Informes de composiciones espaciales del último cuadro.
    pub composiciones: Vec<douno_linear_render::espacial_fase4::InformeEspacial>,
    /// Perfil de imagen escrito en la salida (nombre canónico).
    pub perfil_salida: &'static str,
    /// Recibo del planificador transversal que admitió esta
    /// entrega (grafo unificado optimizado, sensor físico,
    /// Roofline/Pareto/SIMD, cola color/VFX/audio/render).
    pub planificador: douno_performance::produccion::ReciboProduccion,
    /// Cómo se ejecutó la cola: audio en paralelo al vídeo o
    /// secuencial declarado (backpressure/hilos), nunca en silencio.
    pub ejecucion_transversal: String,
}

/// Compone grade + LUT creativa en un solo cubo. Abstención con
/// motivo si el grade es inválido o el `.cube` no parsea: se valida
/// todo antes de crear archivos.
fn lut_compuesta(opciones: &OpcionesNativas) -> Result<Option<(Lut3d, String)>> {
    let grade = match &opciones.grade {
        Some(g) => {
            let texto = douno_color::advanced::grade_cube(g, 33).ok_or(
                "abstención de motor: grade/look fuera de cotas; no se aplica color a medias",
            )?;
            Some(Lut3d::parse(&texto).map_err(|e| format!("grade horneado inválido: {e}"))?)
        }
        None => None,
    };
    let creativa = match &opciones.lut_cube {
        Some(path) => {
            let texto = std::fs::read_to_string(path).map_err(|e| {
                format!(
                    "abstención de motor: LUT creativa {} ilegible: {e}",
                    path.display()
                )
            })?;
            Some(Lut3d::parse(&texto).map_err(|e| {
                format!(
                    "abstención de motor: LUT creativa {} fuera del perfil .cube: {e}",
                    path.display()
                )
            })?)
        }
        None => None,
    };
    Ok(match (grade, creativa) {
        (None, None) => None,
        (Some(g), None) => Some((g, "grade 33³".into())),
        (None, Some(c)) => {
            let n = c.size;
            Some((c, format!("LUT creativa {n}³")))
        }
        (Some(g), Some(c)) => {
            // Composición exacta en los nodos del cubo del grade:
            // salida = creativa(grade(nodo)); entre nodos interpola
            // tetraédricamente el cubo compuesto (error medido en
            // pruebas contra aplicar los dos en serie).
            let n = g.size;
            let data = g.data.iter().map(|&x| c.sample(x)).collect();
            Some((
                Lut3d {
                    size: n,
                    min: g.min,
                    max: g.max,
                    data,
                },
                format!("grade 33³ + LUT creativa {}³ compuestas", c.size),
            ))
        }
    })
}

/// Aplica la LUT a un cuadro YUV420 (709 limitado) en sitio.
fn aplicar_lut(frame: &mut [u8], w: usize, h: usize, lut: &Lut3d, croma: &mut Vec<f32>) {
    let (cw, ch) = (w / 2, h / 2);
    croma.clear();
    croma.resize(cw * ch * 2, 0.0);
    let (y_plane, uv) = frame.split_at_mut(w * h);
    for yy in 0..h {
        for xx in 0..w {
            let i = yy * w + xx;
            let ci = (yy / 2) * cw + xx / 2;
            let y = (f32::from(y_plane[i]) - 16.0) / 219.0;
            let cb = (f32::from(uv[ci]) - 128.0) / 224.0;
            let cr = (f32::from(uv[cw * ch + ci]) - 128.0) / 224.0;
            let rgb = [
                y + 1.5748 * cr,
                y - 0.1873 * cb - 0.4681 * cr,
                y + 1.8556 * cb,
            ];
            let [r, g, b] = lut.sample(rgb);
            let yl = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            y_plane[i] = (16.0 + 219.0 * yl).round().clamp(0.0, 255.0) as u8;
            croma[ci * 2] += (b - yl) / 1.8556;
            croma[ci * 2 + 1] += (r - yl) / 1.5748;
        }
    }
    for ci in 0..cw * ch {
        uv[ci] = (128.0 + 224.0 * croma[ci * 2] / 4.0)
            .round()
            .clamp(0.0, 255.0) as u8;
        uv[cw * ch + ci] = (128.0 + 224.0 * croma[ci * 2 + 1] / 4.0)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
}

/// Aplica los grafos de color profesional a un cuadro YUV420
/// (709 limitado): pan inferior una vez (normalizar por la señal
/// declarada), relleno residente en CPU universal tras el
/// planificador (sin GPU física se abstiene de esa ruta y corre
/// CPU, declarado en el informe), pan superior una vez con
/// dither ordenado. Devuelve la descripción con scopes QC del
/// cuadro producido (instrumentación propia codificada).
/// Balance diagonal por tramo (color por plano): ganancias RGB
/// de los tramos que cubren el cuadro, compuestas multiplicando.
fn aplicar_balances_tramo(
    frame: &mut [u8],
    w: usize,
    h: usize,
    t: u64,
    tramos: &[BalanceTramo],
    croma: &mut Vec<f32>,
) {
    let mut ganancias = [1.0f32; 3];
    let mut activo = false;
    for tramo in tramos {
        if tramo.inicio <= t && t < tramo.fin {
            activo = true;
            for i in 0..3 {
                ganancias[i] *= tramo.ganancias[i];
            }
        }
    }
    if !activo {
        return;
    }
    let (cw, ch) = (w / 2, h / 2);
    // Planos RGB lineales en el búfer reutilizable: la ganancia
    // diagonal se aplica por plano con el kernel SIMD elegido
    // por latencia medida (escalar/AVX2/AVX-512 según CPU, sin
    // clamp: la luz lineal puede superar 1). Misma aritmética
    // por píxel que la ruta escalar histórica, bit a bit.
    let n = w * h;
    croma.clear();
    croma.resize(n * 3 + cw * ch * 2, 0.0);
    let (planos, acum) = croma.split_at_mut(n * 3);
    let (y_plane, uv) = frame.split_at_mut(n);
    for yy in 0..h {
        for xx in 0..w {
            let i = yy * w + xx;
            let ci = (yy / 2) * cw + xx / 2;
            let y = (f32::from(y_plane[i]) - 16.0) / 219.0;
            let cb = (f32::from(uv[ci]) - 128.0) / 224.0;
            let cr = (f32::from(uv[cw * ch + ci]) - 128.0) / 224.0;
            planos[i] = y + 1.5748 * cr;
            planos[n + i] = y - 0.1873 * cb - 0.4681 * cr;
            planos[2 * n + i] = y + 1.8556 * cb;
        }
    }
    for canal in 0..3 {
        douno_performance::produccion::aplicar_ganancia_pixeles(
            &mut planos[canal * n..(canal + 1) * n],
            ganancias[canal],
            0.0,
            false,
        );
    }
    for yy in 0..h {
        for xx in 0..w {
            let i = yy * w + xx;
            let ci = (yy / 2) * cw + xx / 2;
            let (r, g, b) = (planos[i], planos[n + i], planos[2 * n + i]);
            let yl = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            y_plane[i] = (16.0 + 219.0 * yl).round().clamp(0.0, 255.0) as u8;
            acum[ci * 2] += (b - yl) / 1.8556;
            acum[ci * 2 + 1] += (r - yl) / 1.5748;
        }
    }
    let croma = acum;
    for ci in 0..cw * ch {
        uv[ci] = (128.0 + 224.0 * croma[ci * 2] / 4.0)
            .round()
            .clamp(0.0, 255.0) as u8;
        uv[cw * ch + ci] = (128.0 + 224.0 * croma[ci * 2 + 1] / 4.0)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
}

/// Matrices por tramo sobre un cuadro YUV420 en luz lineal, en
/// orden de pila; sin tramo activo no se toca un byte.
fn aplicar_matrices_tramo(
    frame: &mut [u8],
    w: usize,
    h: usize,
    t: u64,
    tramos: &[MatrizTramo],
    croma: &mut Vec<f32>,
) {
    let activas: Vec<&MatrizTramo> = tramos
        .iter()
        .filter(|m| m.inicio <= t && t < m.fin)
        .collect();
    if activas.is_empty() {
        return;
    }
    let mut pixels = yuv_a_lineal(frame, w, h);
    for px in pixels.iter_mut() {
        for m in &activas {
            *px = douno_color::aplicar_matriz(&m.matriz, *px);
        }
    }
    lineal_a_yuv(&pixels, frame, w, h, croma);
}

/// Pila de capas de color del editor sobre un cuadro YUV420, en
/// luz lineal y con coordenadas centradas en píxel, igual que el
/// compositor. Sin capa activa en el cuadro no se toca un byte.
fn aplicar_capas_color(
    frame: &mut [u8],
    w: usize,
    h: usize,
    t: u64,
    capas: &[douno_linear_render::looks::ColorLayer],
    croma: &mut Vec<f32>,
) -> bool {
    let activas = douno_linear_render::looks::active(capas, t);
    if activas.is_empty() {
        return false;
    }
    let mut pixels = yuv_a_lineal(frame, w, h);
    for yy in 0..h {
        for xx in 0..w {
            let i = yy * w + xx;
            pixels[i] = douno_linear_render::looks::apply_stack(
                pixels[i],
                &activas,
                (xx as f32 + 0.5) / w as f32,
                (yy as f32 + 0.5) / h as f32,
            );
        }
    }
    lineal_a_yuv(&pixels, frame, w, h, croma);
    true
}

fn aplicar_grafos_color(frame: &mut [u8], w: usize, h: usize, grafos: &[Grafo]) -> Result<String> {
    use douno_linear_render::residencia::{Matriz, Rango, Transferencia};

    let (cw, ch) = (w / 2, h / 2);
    let mut descripcion = Vec::new();
    for grafo in grafos {
        grafo
            .validar()
            .map_err(|e| format!("abstención de motor: {e}"))?;
        let perfil = |s: &douno_linear_render::residencia::Senal| {
            s.bits == 8
                && s.matriz == Matriz::Bt709
                && s.rango == Rango::Limitado
                && s.transferencia == Transferencia::Bt709
        };
        if !perfil(&grafo.entrada) || !perfil(&grafo.salida) {
            return Err(
                "abstención de motor: color profesional con señal distinta del perfil de trabajo (709 limitado 8-bit); no se convierte a ciegas"
                    .into(),
            );
        }
        let mut planificador = douno_linear_render::residencia::planificador_por_defecto();
        let plan = grafo
            .compilar(w, h, &mut planificador)
            .map_err(|e| format!("abstención de motor: {e}"))?;
        let _ = &plan;
        let mut pixeles: Vec<compositor::Pixel> = Vec::with_capacity(w * h);
        for yy in 0..h {
            for xx in 0..w {
                let i = yy * w + xx;
                let ci = (yy / 2) * cw + xx / 2;
                let lineal = grafo
                    .entrada
                    .normalizar([
                        u32::from(frame[i]),
                        u32::from(frame[w * h + ci]),
                        u32::from(frame[w * h + cw * ch + ci]),
                    ])
                    .map_err(|e| format!("abstención de motor: {e}"))?;
                pixeles.push(compositor::Pixel {
                    rgb: lineal,
                    a: 1.0,
                });
            }
        }
        let (mut gw, mut gh) = (w, h);
        // Grafo completo residente: Roofline medido decide CPU/GPU;
        // sin adaptador real, abstención nombrada y CPU fusionada.
        let informe = douno_linear_render::gpu::con_backend_residente(w * h, |backend| {
            grafo
                .ejecutar_residente(&mut pixeles, &mut gw, &mut gh, backend)
                .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })
        })
        .map_err(|e| format!("abstención de motor: {e}"))?;
        if (gw, gh) != (w, h) {
            return Err(
                "abstención de motor: el grafo de color cambia la geometría de la secuencia; el escalado va en el conform, no en el color"
                    .into(),
            );
        }
        let scopes = scopes_qc(&pixeles, "entrega");
        // Pan superior: codificar por píxel y promediar croma 2×2.
        let mut croma = vec![[0f64; 2]; cw * ch];
        for yy in 0..h {
            for xx in 0..w {
                let i = yy * w + xx;
                let ci = (yy / 2) * cw + xx / 2;
                let codigo = grafo
                    .salida
                    .codificar(pixeles[i].rgb, xx, yy)
                    .map_err(|e| format!("abstención de motor: {e}"))?;
                frame[i] = codigo[0] as u8;
                croma[ci][0] += f64::from(codigo[1]) / 4.0;
                croma[ci][1] += f64::from(codigo[2]) / 4.0;
            }
        }
        for ci in 0..cw * ch {
            frame[w * h + ci] = croma[ci][0].round().clamp(0.0, 255.0) as u8;
            frame[w * h + cw * ch + ci] = croma[ci][1].round().clamp(0.0, 255.0) as u8;
        }
        descripcion.push(format!(
            "color profesional {} nodos, {} pasadas, ruta {:?} ({}), scopes luma {:.3}..{:.3} media {:.3}, recorte luces {:.3}, legal {}",
            grafo.nodos.len(),
            plan.pasadas,
            informe.ruta,
            informe.motivo,
            scopes.luma_min,
            scopes.luma_max,
            scopes.luma_media,
            scopes.recorte_luces,
            scopes.legal
        ));
    }
    Ok(descripcion.join("; "))
}

// -------------------------------------------------------- subtítulos
// Sidecars generados por el motor propio desde los cues del
// documento. Misma regla que la exportación del journal: tiempos
// alineados al milisegundo exacto (muestras % 48 == 0); el cue que
// no lo esté se rechaza nombrándolo, nunca se redondea en silencio.

fn marca_ms(muestras: u64, separador: char) -> String {
    let ms = muestras / 48;
    format!(
        "{:02}:{:02}:{:02}{separador}{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

/// Valida los cues contra la duración de la línea de tiempo y
/// devuelve los formatos efectivos. Abstención antes de crear
/// archivos si algo no es representable sin pérdida.
fn validar_cues(
    opciones: &OpcionesNativas,
    muestras_timeline: u64,
) -> Result<Vec<FormatoSubtitulos>> {
    if opciones.subtitulos.is_empty() {
        if !opciones.formatos_subtitulos.is_empty() {
            return Err(
                "abstención de motor: se pidieron sidecars de subtítulos sin cues; \
                 no se publica un sidecar vacío fingiendo la pista"
                    .into(),
            );
        }
        return Ok(Vec::new());
    }
    let mut formatos: Vec<FormatoSubtitulos> = Vec::new();
    for f in &opciones.formatos_subtitulos {
        if !formatos.contains(f) {
            formatos.push(*f);
        }
    }
    if formatos.is_empty() {
        formatos = vec![
            FormatoSubtitulos::Srt,
            FormatoSubtitulos::Vtt,
            FormatoSubtitulos::Ttml,
        ];
    }
    let mut anterior: Option<&CueNativo> = None;
    for (i, cue) in opciones.subtitulos.iter().enumerate() {
        let mal = |motivo: String| -> Box<dyn std::error::Error + Send + Sync> {
            format!("abstención de motor: cue {i} de subtítulos {motivo}").into()
        };
        if cue.fin <= cue.inicio {
            return Err(mal(format!("con fin {} ≤ inicio {}", cue.fin, cue.inicio)));
        }
        if cue.fin > muestras_timeline {
            return Err(mal(format!(
                "termina en la muestra {} fuera de la línea de tiempo ({muestras_timeline}); no se recorta en silencio",
                cue.fin
            )));
        }
        if cue.inicio % 48 != 0 || cue.fin % 48 != 0 {
            return Err(mal(format!(
                "[{}, {}) no alineado al milisegundo; SRT/VTT/TTML no lo representan sin redondear",
                cue.inicio, cue.fin
            )));
        }
        if let Some(prev) = anterior
            && cue.inicio < prev.fin
        {
            return Err(mal(format!(
                "solapa el cue anterior (inicio {} < fin {}); la pista del documento no solapa",
                cue.inicio, prev.fin
            )));
        }
        if cue.lineas.is_empty() || cue.lineas.iter().any(|l| l.trim().is_empty()) {
            return Err(mal("sin texto".into()));
        }
        for linea in &cue.lineas {
            if linea.chars().any(|c| c.is_control()) {
                return Err(mal("con caracteres de control".into()));
            }
            if formatos.contains(&FormatoSubtitulos::Vtt) && linea.contains("-->") {
                return Err(mal("con «-->», no representable en WebVTT".into()));
            }
        }
        anterior = Some(cue);
    }
    Ok(formatos)
}

fn escapar_xml(texto: &str) -> String {
    texto
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Serializa los cues en el formato pedido. Determinista: mismos
/// cues → mismos bytes.
pub fn escribir_subtitulos(cues: &[CueNativo], formato: FormatoSubtitulos) -> String {
    let mut out = String::new();
    match formato {
        FormatoSubtitulos::Srt => {
            for (i, cue) in cues.iter().enumerate() {
                out.push_str(&format!(
                    "{}\n{} --> {}\n{}\n\n",
                    i + 1,
                    marca_ms(cue.inicio, ','),
                    marca_ms(cue.fin, ','),
                    cue.lineas
                        .iter()
                        .map(|l| escapar_xml(l))
                        .collect::<Vec<_>>()
                        .join("\n")
                ));
            }
        }
        FormatoSubtitulos::Vtt => {
            out.push_str("WEBVTT\n\n");
            for cue in cues {
                out.push_str(&format!(
                    "{} --> {}\n{}\n\n",
                    marca_ms(cue.inicio, '.'),
                    marca_ms(cue.fin, '.'),
                    cue.lineas
                        .iter()
                        .map(|l| escapar_xml(l))
                        .collect::<Vec<_>>()
                        .join("\n")
                ));
            }
        }
        FormatoSubtitulos::Ttml => {
            out.push_str(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                 <tt xmlns=\"http://www.w3.org/ns/ttml\" xml:lang=\"es\">\n\
                 <body><div>\n",
            );
            for cue in cues {
                out.push_str(&format!(
                    "<p begin=\"{}\" end=\"{}\">{}</p>\n",
                    marca_ms(cue.inicio, '.'),
                    marca_ms(cue.fin, '.'),
                    cue.lineas
                        .iter()
                        .map(|l| escapar_xml(l))
                        .collect::<Vec<_>>()
                        .join("<br/>")
                ));
            }
            out.push_str("</div></body>\n</tt>\n");
        }
    }
    out
}

/// Lee cues de un SRT (texto plano; el estilo no se finge: las
/// etiquetas se conservan como texto y la validación de la entrega
/// decide). Para la superficie CLI `--subtitulos`.
pub fn parse_srt_cues(raw: &str) -> Result<Vec<CueNativo>> {
    fn marca(texto: &str) -> Result<u64> {
        let texto = texto.trim();
        let (hms, ms) = texto
            .split_once(',')
            .ok_or_else(|| format!("marca SRT sin milisegundos: {texto:?}"))?;
        let partes: Vec<&str> = hms.split(':').collect();
        if partes.len() != 3 || ms.len() != 3 {
            return Err(format!("marca SRT inválida: {texto:?}").into());
        }
        let h: u64 = partes[0].parse()?;
        let m: u64 = partes[1].parse()?;
        let s: u64 = partes[2].parse()?;
        let ms: u64 = ms.parse()?;
        if m >= 60 || s >= 60 || ms >= 1000 {
            return Err(format!("marca SRT fuera de rango: {texto:?}").into());
        }
        Ok(((h * 3600 + m * 60 + s) * 1000 + ms) * 48)
    }
    let mut cues = Vec::new();
    for bloque in raw.replace("\r\n", "\n").split("\n\n") {
        let bloque = bloque.trim_matches('\n');
        if bloque.trim().is_empty() {
            continue;
        }
        let mut lineas = bloque.lines();
        let primera = lineas.next().unwrap_or("");
        // Número de cue opcional.
        let tiempos = if primera.contains("-->") {
            primera
        } else {
            lineas.next().ok_or("bloque SRT sin tiempos")?
        };
        let (inicio, fin) = tiempos
            .split_once("-->")
            .ok_or_else(|| format!("bloque SRT sin flecha de tiempos: {tiempos:?}"))?;
        // Entidades que escribe el propio motor (y el editor):
        // &amp; se decodifica al final para no doble-decodificar.
        let texto: Vec<String> = lineas
            .map(|l| {
                l.replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&amp;", "&")
            })
            .collect();
        if texto.is_empty() {
            return Err("cue SRT sin texto".into());
        }
        cues.push(CueNativo {
            inicio: marca(inicio)?,
            fin: marca(fin.split_whitespace().next().unwrap_or(""))?,
            lineas: texto,
        });
    }
    if cues.is_empty() {
        return Err("SRT sin cues".into());
    }
    Ok(cues)
}

// ------------------------------------------- fundido cruzado y títulos
// Transiciones y títulos quemados del motor propio, sin
// dependencias nuevas: mezcla entera determinista de cuadros YUV420
// ya compuestos y fuente bitmap 5×9 propia (5×7 de cuerpo + 2 filas
// de diacríticos). No se reutiliza motion-graphics/linear-render:
// sus títulos exigen contornos vectoriales ya dados por el
// documento y acoplarlos aquí arrastraría su grafo entero para una
// barra de texto; la opción declarativa es la misma forma que
// consumiría el journal.

/// Mezcla de un cuadro de la ventana de fundido: segmentos e
/// índices (con congelado en el borde) y posición j en la ventana.
#[derive(Debug)]
struct MezclaFundido {
    seg_saliente: usize,
    cuadro_saliente: u64,
    seg_entrante: usize,
    cuadro_entrante: u64,
    j: u64,
}

/// Valida el fundido contra el programa de video y devuelve el plan
/// por cuadro de línea de tiempo. Abstención antes de crear
/// archivos: fundido pedido sin fronteras entre segmentos de video
/// consecutivos, o más largo que alguno de los dos segmentos de una
/// frontera (la ventana centrada consumiría cuadros del corte
/// vecino). Con N ≤ duración de cada segmento, las ventanas de
/// fronteras adyacentes nunca se solapan.
fn validar_fundido(
    opciones: &OpcionesNativas,
    segments: &[douno_timeline::VideoSegment],
) -> Result<(BTreeMap<u64, MezclaFundido>, usize)> {
    let n = opciones.fundido_cruzado_cuadros;
    let mut plan = BTreeMap::new();
    if n == 0 {
        return Ok((plan, 0));
    }
    let mut fronteras = 0usize;
    for (i, par) in segments.windows(2).enumerate() {
        let (saliente, entrante) = (&par[0], &par[1]);
        if saliente.clip.is_none() || entrante.clip.is_none() {
            continue; // hueco negro: no es frontera entre videos
        }
        let menor = saliente.frames.min(entrante.frames);
        if n > menor {
            return Err(format!(
                "abstención de motor: fundido cruzado de {n} cuadros más largo que un segmento \
                 de la frontera en el cuadro {} (saliente {} cuadros, entrante {}); acorta el \
                 fundido o alarga los segmentos",
                entrante.start, saliente.frames, entrante.frames
            )
            .into());
        }
        fronteras += 1;
        let corte = entrante.start;
        let inicio_ventana = corte - n / 2;
        for j in 0..n {
            let t = inicio_ventana + j;
            plan.insert(
                t,
                MezclaFundido {
                    seg_saliente: i,
                    cuadro_saliente: if t < corte {
                        t - saliente.start
                    } else {
                        saliente.frames - 1
                    },
                    seg_entrante: i + 1,
                    cuadro_entrante: t.saturating_sub(corte),
                    j,
                },
            );
        }
    }
    if fronteras == 0 {
        return Err(
            "abstención de motor: fundido cruzado pedido sin fronteras entre segmentos de \
             video consecutivos; no se finge una transición que no ocurre"
                .into(),
        );
    }
    Ok((plan, fronteras))
}

/// Mezcla entera exacta del cuadro j de una ventana de N:
/// saliente×(N−j)/(N+1) + entrante×(j+1)/(N+1), redondeo al más
/// cercano. Con N impar el cuadro medio (j=(N−1)/2) es el promedio
/// exacto de ambos (salvo el medio LSB si la suma es impar).
fn mezclar_cuadros(saliente: &[u8], entrante: &[u8], j: u64, n: u64, dst: &mut [u8]) {
    let (w_sal, w_ent, denom) = ((n - j) as u32, (j + 1) as u32, (n + 1) as u32);
    for ((d, s), e) in dst.iter_mut().zip(saliente).zip(entrante) {
        *d = ((u32::from(*s) * w_sal + u32::from(*e) * w_ent + denom / 2) / denom) as u8;
    }
}

/// Nombre visible de un tipo de transición, del menú del editor.
fn nombre_transicion(kind: dissolve::Kind) -> &'static str {
    dissolve::MENU
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, nombre)| *nombre)
        .unwrap_or("transición")
}

/// Mezcla de un cuadro de la ventana de una transición journalada:
/// segmentos del par e índice dentro de la ventana aprobada.
#[derive(Debug)]
struct MezclaTransicion {
    seg_saliente: usize,
    seg_entrante: usize,
    indice: u64,
    spec: dissolve::Spec,
    morph: Option<Box<douno_linear_render::morphing::Morph>>,
    /// Corte e inicio de ventana: `Flow` estima entre los cuadros
    /// del corte y `Ramp` remuestrea desde el inicio, como el puente.
    corte: u64,
    inicio: u64,
}

/// Muestra de fuente (ticks) del cuadro de línea de tiempo `t` en
/// un segmento, extrapolando lineal fuera del rango programado:
/// es el handle real del puente del editor (dentro del rango con
/// τ manda `retime::sample`, no esta fórmula).
fn muestra_handle(p: &Project, seg: &douno_timeline::VideoSegment, t: u64) -> Option<i128> {
    let clip = seg.clip.as_ref()?;
    Some(
        clip.source_start as i128 + p.profile.samples_at(t) as i128
            - p.profile.samples_at(seg.start) as i128,
    )
}

/// Valida las transiciones journaladas contra el programa y las
/// fuentes y devuelve el plan por cuadro. Abstención antes de
/// crear archivos, nombrando corte y tipo: corte sin frontera de
/// segmentos contiguos, ventana que se sale de los segmentos o
/// solapa otra, handle que la fuente no tiene, o fundido de
/// entrega pedido a la vez. Los vecinos de `Slit`/`Echo` se
/// clampan al segmento y el remuestreo de `Ramp` cae dentro de la
/// ventana, así que los handles validados aquí cubren también
/// esas lecturas; `Flow` solo lee los dos cuadros del corte.
fn validar_transiciones(
    p: &Project,
    opciones: &OpcionesNativas,
    segments: &[douno_timeline::VideoSegment],
    readers: &BTreeMap<String, LectorVideo>,
) -> Result<BTreeMap<u64, MezclaTransicion>> {
    let mut plan = BTreeMap::new();
    if opciones.transiciones.is_empty() {
        return Ok(plan);
    }
    if opciones.fundido_cruzado_cuadros > 0 {
        return Err(
            "abstención de motor: fundido cruzado de entrega y transición journalada a la vez \
             serían doble transición en la misma frontera; deja uno"
                .into(),
        );
    }
    for transicion in &opciones.transiciones {
        let (corte, spec) = (transicion.corte, transicion.spec);
        if spec.kind == dissolve::Kind::Morphing {
            match &transicion.morph {
                Some(m) => m.validar().map_err(|e| {
                    format!("abstención de motor: morphing en el corte {corte}: {e}")
                })?,
                None => {
                    return Err(format!(
                        "abstención de motor: morphing en el corte {corte} sin malla aprobada; no se disuelve en silencio"
                    )
                    .into());
                }
            }
        }
        if !spec.valid() {
            return Err(format!(
                "abstención de motor: transición en el corte {corte} fuera de cotas"
            )
            .into());
        }
        let Some(i) = segments.windows(2).position(|par| {
            par[0].start + par[0].frames == corte
                && par[1].start == corte
                && par[0].clip.is_some()
                && par[1].clip.is_some()
        }) else {
            return Err(format!(
                "abstención de motor: transición en el corte {corte} sin dos segmentos de \
                 vídeo contiguos que se toquen ahí; no se aplica a otra frontera"
            )
            .into());
        };
        let (saliente, entrante) = (&segments[i], &segments[i + 1]);
        let (tail, head) = spec.handles();
        let inicio = corte.checked_sub(head).filter(|v| *v >= saliente.start);
        let fin = corte + tail;
        let Some(inicio) = inicio.filter(|_| fin <= entrante.start + entrante.frames) else {
            return Err(format!(
                "abstención de motor: la ventana de {} cuadros de la transición «{}» en el \
                 corte {corte} se sale de los segmentos (saliente {}..{}, entrante {}..{}); \
                 acorta la transición o alarga los clips",
                spec.duration,
                nombre_transicion(spec.kind),
                saliente.start,
                saliente.start + saliente.frames,
                entrante.start,
                entrante.start + entrante.frames
            )
            .into());
        };
        // Handles reales: cada cuadro fuera del rango programado
        // debe existir en su fuente, como exige el plan del editor.
        for (seg, desde, hasta, lado) in [
            (entrante, inicio, corte, "entrante (material previo)"),
            (saliente, corte, fin, "saliente (cola)"),
        ] {
            let clip = seg.clip.as_ref().expect("frontera validada");
            let duracion = readers
                .get(&clip.asset_id)
                .map(|r| r.duracion() as i128)
                .ok_or("reader missing")?;
            for t in desde..hasta {
                let muestra = muestra_handle(p, seg, t).expect("clip presente");
                if muestra < 0 || muestra >= duracion {
                    return Err(format!(
                        "abstención de motor: la transición «{}» en el corte {corte} pide el \
                         handle {lado} del cuadro {t} (muestra {muestra}) y la fuente dura \
                         {duracion} muestras; material insuficiente, reduce la duración o \
                         cambia la alineación",
                        nombre_transicion(spec.kind)
                    )
                    .into());
                }
            }
        }
        for indice in 0..u64::from(spec.duration) {
            let t = inicio + indice;
            if plan
                .insert(
                    t,
                    MezclaTransicion {
                        seg_saliente: i,
                        seg_entrante: i + 1,
                        indice,
                        spec,
                        morph: transicion.morph.clone(),
                        corte,
                        inicio,
                    },
                )
                .is_some()
            {
                return Err(format!(
                    "abstención de motor: la transición en el corte {corte} solapa otra \
                     transición en el cuadro {t}; separa los cortes o acorta las ventanas"
                )
                .into());
            }
        }
    }
    Ok(plan)
}

/// Valida las estabilizaciones contra el programa: cada una casa
/// un segmento exacto con clip, sin duplicados, con la geometría
/// del `Stabilizer` del editor. Devuelve el mapa por cuadro
/// inicial del segmento.
fn validar_estabilizaciones<'a>(
    opciones: &'a OpcionesNativas,
    segments: &[douno_timeline::VideoSegment],
) -> Result<BTreeMap<u64, &'a EstabilizacionNativa>> {
    let mut mapa = BTreeMap::new();
    for estab in &opciones.estabilizaciones {
        let geometria = Stabilizer {
            start_sample: 0,
            offsets: estab.offsets.clone(),
            zoom_ppm: estab.zoom_ppm,
        };
        if estab.inicio >= estab.fin
            || estab.offsets.len() as u64 != estab.fin - estab.inicio
            || !geometria.valid()
        {
            return Err(format!(
                "abstención de motor: estabilización [{}, {}) fuera de cotas (un offset por \
                 cuadro, zoom 1–2×, offsets ≤0,25 del cuadro, ≤120 cuadros)",
                estab.inicio, estab.fin
            )
            .into());
        }
        let casa = segments.iter().any(|s| {
            s.start == estab.inicio && s.start + s.frames == estab.fin && s.clip.is_some()
        });
        if !casa {
            return Err(format!(
                "abstención de motor: la estabilización [{}, {}) no casa un segmento exacto \
                 del programa; no se aplica a un trozo del clip en silencio",
                estab.inicio, estab.fin
            )
            .into());
        }
        if mapa.insert(estab.inicio, estab).is_some() {
            return Err(format!(
                "abstención de motor: dos estabilizaciones sobre el segmento en {}",
                estab.inicio
            )
            .into());
        }
    }
    Ok(mapa)
}

/// Aplica la estabilización del cuadro local `local` (ya clampado
/// al rango del clip, como el puente del editor hace con los
/// handles) sobre el cuadro YUV en luz lineal, con la fórmula y el
/// muestreo bilineal del compositor. Identidad exacta: intacto.
fn aplicar_estabilizacion(
    frame: &mut [u8],
    w: usize,
    h: usize,
    estab: &EstabilizacionNativa,
    local: u64,
    croma: &mut Vec<f32>,
) {
    let offset = estab.offsets.get(local as usize).copied().unwrap_or([0; 2]);
    if offset == [0; 2] && estab.zoom_ppm == 1_000_000 {
        return;
    }
    let escala = 1e6 / estab.zoom_ppm as f32;
    let [ox, oy] = offset.map(|v| v as f32 / 1e6);
    let pixels = yuv_a_lineal(frame, w, h);
    let mut out = vec![[0.0f32; 3]; w * h];
    for y in 0..h {
        let v = (y as f32 + 0.5) / h as f32;
        let sv = (v - 0.5) * escala + 0.5 + oy;
        for x in 0..w {
            let u = (x as f32 + 0.5) / w as f32;
            let su = (u - 0.5) * escala + 0.5 + ox;
            if !(0.0..1.0).contains(&su) || !(0.0..1.0).contains(&sv) {
                continue; // fondo negro declarado, como el compositor
            }
            let gx = (su * w as f32 - 0.5).clamp(0., (w - 1) as f32);
            let gy = (sv * h as f32 - 0.5).clamp(0., (h - 1) as f32);
            let (x0, y0) = (gx.floor() as usize, gy.floor() as usize);
            let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
            let (fx, fy) = (gx - x0 as f32, gy - y0 as f32);
            for c in 0..3 {
                let arriba = pixels[y0 * w + x0][c] * (1. - fx) + pixels[y0 * w + x1][c] * fx;
                let abajo = pixels[y1 * w + x0][c] * (1. - fx) + pixels[y1 * w + x1][c] * fx;
                out[y * w + x][c] = arriba * (1. - fy) + abajo * fy;
            }
        }
    }
    lineal_a_yuv(&out, frame, w, h, croma);
}

/// Glifo bitmap propio 5×9 (bit 4 = columna izquierda): cuerpo 5×7
/// en las filas 2..9 y diacrítico en las filas 0..2. `None` fuera
/// del repertorio declarado (latino básico + español): la
/// validación se abstiene nombrando el carácter, nunca lo sustituye
/// por un cuadro silencioso.
fn glifo(c: char) -> Option<[u8; 9]> {
    const AGUDO: [u8; 2] = [0b00010, 0b00100];
    const GRAVE: [u8; 2] = [0b01000, 0b00100];
    const CIRCUNFLEJO: [u8; 2] = [0b00100, 0b01010];
    const DIERESIS: [u8; 2] = [0b01010, 0b00000];
    const TILDE: [u8; 2] = [0b01001, 0b10010];
    let (base, acento) = match c {
        'á' => ('a', AGUDO),
        'à' => ('a', GRAVE),
        'â' => ('a', CIRCUNFLEJO),
        'ä' => ('a', DIERESIS),
        'é' => ('e', AGUDO),
        'è' => ('e', GRAVE),
        'ê' => ('e', CIRCUNFLEJO),
        'ë' => ('e', DIERESIS),
        'í' => ('i', AGUDO),
        'ì' => ('i', GRAVE),
        'î' => ('i', CIRCUNFLEJO),
        'ï' => ('i', DIERESIS),
        'ó' => ('o', AGUDO),
        'ò' => ('o', GRAVE),
        'ô' => ('o', CIRCUNFLEJO),
        'ö' => ('o', DIERESIS),
        'ú' => ('u', AGUDO),
        'ù' => ('u', GRAVE),
        'û' => ('u', CIRCUNFLEJO),
        'ü' => ('u', DIERESIS),
        'ý' => ('y', AGUDO),
        'ÿ' => ('y', DIERESIS),
        'ñ' => ('n', TILDE),
        'Á' => ('A', AGUDO),
        'À' => ('A', GRAVE),
        'Â' => ('A', CIRCUNFLEJO),
        'Ä' => ('A', DIERESIS),
        'É' => ('E', AGUDO),
        'È' => ('E', GRAVE),
        'Ê' => ('E', CIRCUNFLEJO),
        'Ë' => ('E', DIERESIS),
        'Í' => ('I', AGUDO),
        'Ì' => ('I', GRAVE),
        'Î' => ('I', CIRCUNFLEJO),
        'Ï' => ('I', DIERESIS),
        'Ó' => ('O', AGUDO),
        'Ò' => ('O', GRAVE),
        'Ô' => ('O', CIRCUNFLEJO),
        'Ö' => ('O', DIERESIS),
        'Ú' => ('U', AGUDO),
        'Ù' => ('U', GRAVE),
        'Û' => ('U', CIRCUNFLEJO),
        'Ü' => ('U', DIERESIS),
        'Ý' => ('Y', AGUDO),
        'Ñ' => ('N', TILDE),
        otro => (otro, [0, 0]),
    };
    let cuerpo: [u8; 7] = match base {
        ' ' => [0, 0, 0, 0, 0, 0, 0],
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010,
        ],
        'X' => [
            0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b01010, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        'a' => [0, 0, 0b01110, 0b00001, 0b01111, 0b10001, 0b01111],
        'b' => [
            0b10000, 0b10000, 0b10110, 0b11001, 0b10001, 0b10001, 0b11110,
        ],
        'c' => [0, 0, 0b01110, 0b10000, 0b10000, 0b10001, 0b01110],
        'd' => [
            0b00001, 0b00001, 0b01101, 0b10011, 0b10001, 0b10001, 0b01111,
        ],
        'e' => [0, 0, 0b01110, 0b10001, 0b11111, 0b10000, 0b01110],
        'f' => [
            0b00110, 0b01001, 0b01000, 0b11110, 0b01000, 0b01000, 0b01000,
        ],
        'g' => [0, 0b01111, 0b10001, 0b10001, 0b01111, 0b00001, 0b01110],
        'h' => [
            0b10000, 0b10000, 0b10110, 0b11001, 0b10001, 0b10001, 0b10001,
        ],
        'i' => [0b00100, 0, 0b01100, 0b00100, 0b00100, 0b00100, 0b01110],
        'j' => [0b00010, 0, 0b00110, 0b00010, 0b00010, 0b10010, 0b01100],
        'k' => [
            0b10000, 0b10000, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010,
        ],
        'l' => [
            0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'm' => [0, 0, 0b11010, 0b10101, 0b10101, 0b10101, 0b10101],
        'n' => [0, 0, 0b10110, 0b11001, 0b10001, 0b10001, 0b10001],
        'o' => [0, 0, 0b01110, 0b10001, 0b10001, 0b10001, 0b01110],
        'p' => [0, 0, 0b11110, 0b10001, 0b11110, 0b10000, 0b10000],
        'q' => [0, 0, 0b01101, 0b10011, 0b01111, 0b00001, 0b00001],
        'r' => [0, 0, 0b10110, 0b11001, 0b10000, 0b10000, 0b10000],
        's' => [0, 0, 0b01111, 0b10000, 0b01110, 0b00001, 0b11110],
        't' => [
            0b01000, 0b01000, 0b11100, 0b01000, 0b01000, 0b01001, 0b00110,
        ],
        'u' => [0, 0, 0b10001, 0b10001, 0b10001, 0b10011, 0b01101],
        'v' => [0, 0, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'w' => [0, 0, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010],
        'x' => [0, 0, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001],
        'y' => [0, 0, 0b10001, 0b10001, 0b01111, 0b00001, 0b01110],
        'z' => [0, 0, 0b11111, 0b00010, 0b00100, 0b01000, 0b11111],
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
        '3' => [
            0b11111, 0b00010, 0b00100, 0b00010, 0b00001, 0b10001, 0b01110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
        '.' => [0, 0, 0, 0, 0, 0b01100, 0b01100],
        ',' => [0, 0, 0, 0, 0b01100, 0b00100, 0b01000],
        ':' => [0, 0b01100, 0b01100, 0, 0b01100, 0b01100, 0],
        ';' => [0, 0b01100, 0b01100, 0, 0b01100, 0b00100, 0b01000],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0, 0b00100],
        '?' => [0b01110, 0b10001, 0b00001, 0b00110, 0b00100, 0, 0b00100],
        '¡' => [0b00100, 0, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        '¿' => [0b00100, 0, 0b00100, 0b01100, 0b10000, 0b10001, 0b01110],
        '-' => [0, 0, 0, 0b01110, 0, 0, 0],
        '—' => [0, 0, 0, 0b11111, 0, 0, 0],
        '\'' => [0b00100, 0b00100, 0b01000, 0, 0, 0, 0],
        '"' => [0b01010, 0b01010, 0b01010, 0, 0, 0, 0],
        '(' => [
            0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010,
        ],
        ')' => [
            0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000,
        ],
        '/' => [
            0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000,
        ],
        '%' => [
            0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011,
        ],
        '&' => [
            0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101,
        ],
        '+' => [0, 0b00100, 0b00100, 0b01110, 0b00100, 0b00100, 0],
        '=' => [0, 0, 0b11111, 0, 0b11111, 0, 0],
        '*' => [0, 0b10101, 0b01110, 0b11111, 0b01110, 0b10101, 0],
        '#' => [
            0b01010, 0b01010, 0b11111, 0b01010, 0b11111, 0b01010, 0b01010,
        ],
        '@' => [
            0b01110, 0b10001, 0b10111, 0b10101, 0b10110, 0b10000, 0b01110,
        ],
        '$' => [
            0b00100, 0b01111, 0b10100, 0b01110, 0b00101, 0b11110, 0b00100,
        ],
        '_' => [0, 0, 0, 0, 0, 0, 0b11111],
        '<' => [
            0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010,
        ],
        '>' => [
            0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000,
        ],
        '|' => [
            0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        '·' => [0, 0, 0, 0b00100, 0, 0, 0],
        '«' => [0, 0, 0b01010, 0b10100, 0b01010, 0, 0],
        '»' => [0, 0, 0b01010, 0b00101, 0b01010, 0, 0],
        _ => return None,
    };
    let mut filas = [0u8; 9];
    filas[0] = acento[0];
    filas[1] = acento[1];
    filas[2..].copy_from_slice(&cuerpo);
    Some(filas)
}

/// Ancho en píxeles de una línea a una escala (avance 6, glifo 5).
fn ancho_linea(linea: &str, escala: usize) -> usize {
    let caracteres = linea.chars().count();
    if caracteres == 0 {
        0
    } else {
        caracteres * 6 * escala - escala
    }
}

/// Título validado y maquetado para un tamaño de cuadro concreto.
#[derive(Debug)]
struct TituloListo {
    inicio: u64,
    fin: u64,
    lineas: Vec<String>,
    escala: usize,
    /// Zona de la barra [y0, y1), alineada a filas pares para que
    /// el croma 420 no se salga de la zona.
    zona: (usize, usize),
}

/// Valida los títulos contra la línea de tiempo y el cuadro de
/// salida, y los maqueta (escala entera según alto, reducida hasta
/// que la línea más larga quepa; si ni a escala 1 cabe, abstención:
/// nunca se recorta texto en silencio).
fn validar_titulos(
    opciones: &OpcionesNativas,
    muestras_timeline: u64,
    w: usize,
    h: usize,
) -> Result<Vec<TituloListo>> {
    // Títulos + cues quemados comparten barra baja: una sola
    // validación (solapes entre ambos incluidos). Los cues ya
    // pasaron `validar_cues`; aquí se nombran como cue al fallar
    // el repertorio de glifos o el ancho.
    let mut todos: Vec<TituloNativo> = opciones.titulos.clone();
    if opciones.subtitulos_quemados {
        if opciones.subtitulos.is_empty() {
            return Err(
                "abstención de motor: subtítulos quemados pedidos sin cues;                  no se finge una pista quemada vacía"
                    .into(),
            );
        }
        for (i, cue) in opciones.subtitulos.iter().enumerate() {
            for linea in &cue.lineas {
                for c in linea.chars() {
                    if glifo(c).is_none() {
                        return Err(format!(
                            "abstención de motor: cue {i} de subtítulos con el carácter {c:?} \
                             fuera del repertorio de glifos del motor (latino básico y \
                             español); quemarlo exigiría sustituirlo en silencio — usa \
                             sidecars o cambia el texto"
                        )
                        .into());
                    }
                }
            }
            todos.push(TituloNativo {
                inicio: cue.inicio,
                fin: cue.fin,
                texto: cue.lineas.join("\n"),
            });
        }
    }
    let mut listos = Vec::new();
    for (i, titulo) in todos.iter().enumerate() {
        let mal = |motivo: String| -> Box<dyn std::error::Error + Send + Sync> {
            format!("abstención de motor: título {i} {motivo}").into()
        };
        if titulo.fin <= titulo.inicio {
            return Err(mal(format!(
                "con fin {} ≤ inicio {}",
                titulo.fin, titulo.inicio
            )));
        }
        if titulo.fin > muestras_timeline {
            return Err(mal(format!(
                "termina en la muestra {} fuera de la línea de tiempo ({muestras_timeline}); \
                 no se recorta en silencio",
                titulo.fin
            )));
        }
        let lineas: Vec<String> = titulo.texto.split('\n').map(str::to_string).collect();
        if lineas.iter().any(|l| l.trim().is_empty()) {
            return Err(mal("sin texto en alguna línea".into()));
        }
        for linea in &lineas {
            for c in linea.chars() {
                if glifo(c).is_none() {
                    return Err(mal(format!(
                        "con el carácter {c:?} fuera del repertorio de glifos del motor \
                         (latino básico y español); no se sustituye en silencio"
                    )));
                }
            }
        }
        let margen = (w / 20).max(4);
        let mut escala = (h / 90).max(1);
        while escala > 1
            && lineas
                .iter()
                .any(|l| ancho_linea(l, escala) > w - 2 * margen)
        {
            escala -= 1;
        }
        if lineas
            .iter()
            .any(|l| ancho_linea(l, escala) > w - 2 * margen)
        {
            return Err(mal(format!(
                "no cabe en el ancho de salida {w} ni a escala mínima; acorta el texto o \
                 pártelo en líneas con \\n"
            )));
        }
        // Barra baja: relleno 2·escala arriba/abajo, interlínea
        // 2·escala, margen inferior h/16 (par).
        let alto_barra = lineas.len() * 9 * escala + (lineas.len() - 1) * 2 * escala + 4 * escala;
        let margen_inferior = ((h / 16).max(4)) & !1;
        if alto_barra + margen_inferior >= h {
            return Err(mal(format!(
                "con {} líneas no cabe en el alto de salida {h}",
                lineas.len()
            )));
        }
        let y1 = h - margen_inferior;
        let y0 = (y1 - alto_barra) & !1;
        listos.push(TituloListo {
            inicio: titulo.inicio,
            fin: titulo.fin,
            lineas,
            escala,
            zona: (y0, y1),
        });
    }
    // Misma zona baja para todos: dos títulos solapados en el
    // tiempo se taparían; abstención nombrando el solape.
    let mut orden: Vec<usize> = (0..listos.len()).collect();
    orden.sort_by_key(|&i| listos[i].inicio);
    for par in orden.windows(2) {
        let (a, b) = (&listos[par[0]], &listos[par[1]]);
        if b.inicio < a.fin {
            return Err(format!(
                "abstención de motor: títulos {} y {} solapados en el tiempo ([{}, {}) y \
                 [{}, {})) comparten la barra baja; no se tapan en silencio",
                par[0], par[1], a.inicio, a.fin, b.inicio, b.fin
            )
            .into());
        }
    }
    Ok(listos)
}

/// Quema un título en un cuadro YUV420: barra semitransparente
/// (negro limitado Y=16, croma neutro, alfa 160/255) solo en su
/// zona, glifos blancos (Y=235, croma neutro) centrados. Fuera de
/// la zona el cuadro no se toca, byte a byte.
fn quemar_titulo(frame: &mut [u8], w: usize, h: usize, titulo: &TituloListo) {
    let (y0, y1) = titulo.zona;
    let mezcla = |valor: u8, destino: u32| -> u8 {
        ((u32::from(valor) * 95 + destino * 160 + 127) / 255) as u8
    };
    for y in y0..y1 {
        for x in 0..w {
            let i = y * w + x;
            frame[i] = mezcla(frame[i], 16);
        }
    }
    let (cw, ch) = (w / 2, h / 2);
    for cy in y0 / 2..y1 / 2 {
        for cx in 0..cw {
            let i = w * h + cy * cw + cx;
            frame[i] = mezcla(frame[i], 128);
            frame[i + cw * ch] = mezcla(frame[i + cw * ch], 128);
        }
    }
    let e = titulo.escala;
    for (li, linea) in titulo.lineas.iter().enumerate() {
        let x0 = (w - ancho_linea(linea, e)) / 2;
        let y_base = y0 + 2 * e + li * 11 * e;
        for (ci, c) in linea.chars().enumerate() {
            let filas = glifo(c).expect("título validado");
            for (fy, fila) in filas.iter().enumerate() {
                for fx in 0..5 {
                    if fila & (1 << (4 - fx)) == 0 {
                        continue;
                    }
                    for dy in 0..e {
                        for dx in 0..e {
                            let x = x0 + ci * 6 * e + fx * e + dx;
                            let y = y_base + fy * e + dy;
                            frame[y * w + x] = 235;
                            let ci_croma = w * h + (y / 2) * cw + x / 2;
                            frame[ci_croma] = 128;
                            frame[ci_croma + cw * ch] = 128;
                        }
                    }
                }
            }
        }
    }
}

// ------------------------------------------- VFX y motion en salida
// Las primitivas journaladas llegan a la salida Y4M reusando su
// código exacto: `Keyer::matte/despilled`, `FeatherMask::rasterize`
// y la escena motion (`Prepared::pixel` con blend) trabajan en luz
// lineal; el cuadro YUV420 (709 limitado, convención del perfil)
// se convierte a RGB lineal y de vuelta solo cuando hay efecto o
// capa activa en ese cuadro. Sin opciones el camino histórico no
// se toca, byte a byte.

fn yuv_a_lineal(frame: &[u8], w: usize, h: usize) -> Vec<[f32; 3]> {
    let (cw, ch) = (w / 2, h / 2);
    let (y_plane, uv) = frame.split_at(w * h);
    let mut out = Vec::with_capacity(w * h);
    for yy in 0..h {
        for xx in 0..w {
            let i = yy * w + xx;
            let ci = (yy / 2) * cw + xx / 2;
            let y = (f32::from(y_plane[i]) - 16.0) / 219.0;
            let cb = (f32::from(uv[ci]) - 128.0) / 224.0;
            let cr = (f32::from(uv[cw * ch + ci]) - 128.0) / 224.0;
            let rgb = [
                y + 1.5748 * cr,
                y - 0.1873 * cb - 0.4681 * cr,
                y + 1.8556 * cb,
            ];
            out.push(rgb.map(|v| compositor::decode_srgb(v.clamp(0.0, 1.0))));
        }
    }
    out
}

fn lineal_a_yuv(pixels: &[[f32; 3]], frame: &mut [u8], w: usize, h: usize, croma: &mut Vec<f32>) {
    let (cw, ch) = (w / 2, h / 2);
    croma.clear();
    croma.resize(cw * ch * 2, 0.0);
    let (y_plane, uv) = frame.split_at_mut(w * h);
    for yy in 0..h {
        for xx in 0..w {
            let i = yy * w + xx;
            let ci = (yy / 2) * cw + xx / 2;
            let [r, g, b] = pixels[i].map(compositor::encode_srgb);
            let yl = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            y_plane[i] = (16.0 + 219.0 * yl).round().clamp(0.0, 255.0) as u8;
            croma[ci * 2] += (b - yl) / 1.8556;
            croma[ci * 2 + 1] += (r - yl) / 1.5748;
        }
    }
    for ci in 0..cw * ch {
        uv[ci] = (128.0 + 224.0 * croma[ci * 2] / 4.0)
            .round()
            .clamp(0.0, 255.0) as u8;
        uv[cw * ch + ci] = (128.0 + 224.0 * croma[ci * 2 + 1] / 4.0)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
}

/// Valida efectos y capas motion antes de crear archivos: rangos
/// dentro de la línea de tiempo, primitivas dentro de cotas y
/// escena motion válida. Devuelve la escena lista para componer.
fn validar_vfx_motion(opciones: &OpcionesNativas, cuadros: u64) -> Result<Option<motion::Scene>> {
    douno_linear_render::looks::validate_stack(&opciones.capas_color).map_err(|e| {
        format!("abstención de motor: pila de capas de color inválida: {e}")
    })?;
    for capa in &opciones.capas_color {
        if capa.start_frame >= cuadros || capa.end_frame.is_some_and(|fin| fin > cuadros) {
            return Err(format!(
                "abstención de motor: capa de color «{}» con intervalo [{}, {}) fuera de la línea de tiempo ({cuadros} cuadros); no se recorta en silencio",
                capa.name,
                capa.start_frame,
                capa.end_frame.unwrap_or(cuadros)
            )
            .into());
        }
    }
    for (i, efecto) in opciones.efectos.iter().enumerate() {
        if efecto.inicio >= efecto.fin || efecto.fin > cuadros {
            return Err(format!(
                "abstención de motor: efecto VFX {i} con rango [{}, {}) fuera de la línea \
                 de tiempo ({cuadros} cuadros); no se recorta en silencio",
                efecto.inicio, efecto.fin
            )
            .into());
        }
        if efecto.keyer.is_none() && efecto.mascara.is_none() && efecto.mascara_trackeada.is_none()
        {
            return Err(format!(
                "abstención de motor: efecto VFX {i} sin keying ni máscara; no se finge"
            )
            .into());
        }
        if efecto.keyer.is_some_and(|k| !k.valid()) {
            return Err(
                format!("abstención de motor: keying del efecto {i} fuera de cotas").into(),
            );
        }
        if efecto.mascara.as_ref().is_some_and(|m| !m.valid()) {
            return Err(
                format!("abstención de motor: máscara del efecto {i} fuera de cotas").into(),
            );
        }
        if let Some(trackeada) = &efecto.mascara_trackeada {
            if efecto.mascara.is_some() {
                return Err(format!(
                    "abstención de motor: efecto VFX {i} con máscara feather y trackeada a la \
                     vez; el editor las declara en conflicto en la capa, deja una"
                )
                .into());
            }
            if !trackeada.valid() || trackeada.steps.len() as u64 != efecto.fin - efecto.inicio {
                return Err(format!(
                    "abstención de motor: máscara trackeada del efecto {i} fuera de cotas o sin \
                     un paso por cuadro del rango [{}, {})",
                    efecto.inicio, efecto.fin
                )
                .into());
            }
        }
    }
    for (i, fx) in opciones.fx_clip.iter().enumerate() {
        if fx.inicio >= fx.fin || fx.fin > cuadros {
            return Err(format!(
                "abstención de motor: efecto de pila {i} con rango [{}, {}) fuera de la línea \
                 de tiempo ({cuadros} cuadros); no se recorta en silencio",
                fx.inicio, fx.fin
            )
            .into());
        }
        if !fx.fx.valid() || fx.fx.kind == clip_fx::Kind::Mosh {
            return Err(format!(
                "abstención de motor: efecto de pila {i} fuera de cotas o datamosh sin \
                 historial temporal de fuente; no se finge"
            )
            .into());
        }
    }
    if opciones.capas_motion.is_empty() {
        if !opciones.precomp_de.is_empty() {
            return Err("abstención de motor: precomp sin capa que la instancie (layer:<id>:precomp)".into());
        }
        return Ok(None);
    }
    for capa in &opciones.capas_motion {
        if capa.end > cuadros {
            return Err(format!(
                "abstención de motor: capa motion {} termina en {} fuera de la línea de \
                 tiempo ({cuadros} cuadros); no se recorta en silencio",
                capa.id, capa.end
            )
            .into());
        }
    }
    let escena = motion::Scene {
        layers: opciones.capas_motion.clone(),
        shutter: 0.0,
        temporal_samples: 1,
        precomposiciones: opciones.precomposiciones.iter()
            .map(|(id, s)| (id.clone(), Box::new(s.clone()))).collect(),
        precomp_de: opciones.precomp_de.clone(),
            ..Default::default()
    };
    escena
        .validate()
        .map_err(|e| format!("abstención de motor: escena motion del panel inválida: {e}"))?;
    Ok(Some(escena))
}

/// Aplica los efectos activos en el cuadro `t`: alfa = matte del
/// keyer × cobertura de la máscara, despill del keyer, composición
/// sobre negro. Sin efecto activo el cuadro no se toca.
fn aplicar_efectos(
    frame: &mut [u8],
    w: usize,
    h: usize,
    t: u64,
    efectos: &[EfectoNativo],
    croma: &mut Vec<f32>,
) -> Result<()> {
    let activos: Vec<&EfectoNativo> = efectos
        .iter()
        .filter(|e| e.inicio <= t && t < e.fin)
        .collect();
    if activos.is_empty() {
        return Ok(());
    }
    let mut pixels = yuv_a_lineal(frame, w, h);
    for efecto in activos {
        let mut alfa = vec![1.0f32; w * h];
        if let Some(keyer) = &efecto.keyer {
            let matte = keyer.matte(&pixels, w, h)?;
            for pixel in pixels.iter_mut() {
                *pixel = keyer.despilled(*pixel, keyer.alpha_of(*pixel));
            }
            for (a, m) in alfa.iter_mut().zip(&matte) {
                *a *= m;
            }
        }
        if let Some(mascara) = &efecto.mascara {
            let cobertura = mascara.rasterize(t - efecto.inicio, w, h)?;
            for (a, c) in alfa.iter_mut().zip(&cobertura) {
                *a *= c;
            }
        }
        if let Some(trackeada) = &efecto.mascara_trackeada {
            // Frame perdido declarado: abstención del editor, la
            // capa no se compone ese cuadro (alfa 0 sobre negro).
            match trackeada.rasterize(t - efecto.inicio, w, h)? {
                Some(cobertura) => {
                    for (a, c) in alfa.iter_mut().zip(&cobertura) {
                        *a *= c;
                    }
                }
                None => alfa.fill(0.0),
            }
        }
        for (pixel, a) in pixels.iter_mut().zip(&alfa) {
            *pixel = pixel.map(|v| v * a);
        }
    }
    lineal_a_yuv(&pixels, frame, w, h, croma);
    Ok(())
}

/// Aplica la pila de efectos de clip activa en `t` con el mismo
/// `clip_fx::Scratch` del puente del editor, en luz lineal
/// premultiplicada (alfa 1: el cuadro nativo es opaco). Sin
/// efecto activo el cuadro no se toca, byte a byte.
#[allow(clippy::too_many_arguments)]
fn aplicar_fx_clip(
    frame: &mut [u8],
    w: usize,
    h: usize,
    t: u64,
    segundos: f32,
    fx_clip: &[FxClipConsumo],
    scratch: &mut clip_fx::Scratch,
    croma: &mut Vec<f32>,
) -> Result<()> {
    let activos: Vec<clip_fx::Fx> = fx_clip
        .iter()
        .filter(|f| f.inicio <= t && t < f.fin && f.fx.active())
        .map(|f| f.fx)
        .collect();
    if activos.is_empty() {
        return Ok(());
    }
    let mut pixeles: Vec<compositor::Pixel> = yuv_a_lineal(frame, w, h)
        .into_iter()
        .map(|rgb| compositor::Pixel { rgb, a: 1.0 })
        .collect();
    // La pila del editor admite 16 por pasada; una pila de params
    // más larga se aplica en pasadas sucesivas en el mismo orden.
    for pasada in activos.chunks(16) {
        scratch.apply(pasada, &mut pixeles, w, h, t, segundos, &|| false)?;
    }
    let lineal: Vec<[f32; 3]> = pixeles.iter().map(|p| p.rgb).collect();
    lineal_a_yuv(&lineal, frame, w, h, croma);
    Ok(())
}

/// Upmix estéreo -> 5.1 declarado (L R C LFE Ls Rs): L/R intactos,
/// centro = suma mono -3 dB, surrounds = L/R -6 dB, LFE = suma
/// mono -6 dB sin filtrar (declarado: no es mezcla 5.1 de buses,
/// es la ley de entrega cuando el journal pide layout 5.1 sin
/// colocación surround/centro/lfe; con colocación manda
/// `Mezclador::procesar_51`, mezcla de buses real).
pub fn pcm_a_51(pcm: &Pcm) -> Pcm {
    let canales = pcm.channels.max(1) as usize;
    let mut data = Vec::with_capacity(pcm.frames() * 6);
    for i in 0..pcm.frames() {
        let l = f64::from(pcm.data[i * canales]) / 32768.0;
        let r = if canales > 1 { f64::from(pcm.data[i * canales + 1]) / 32768.0 } else { l };
        let mono = (l + r) / 2.0;
        for v in [l, r, mono * 0.7071, mono * 0.5, l * 0.5, r * 0.5] {
            data.push((v.clamp(-0.95, 0.95) * 32767.0).round() as i16);
        }
    }
    Pcm { channels: 6, data }
}

/// Ejecuta el grafo VFX nodal tipado sobre el cuadro, canal a
/// canal en RGB lineal (la entrada externa «imagen» es cada
/// canal; la salida declarada debe ser imagen). Un error del
/// grafo abstiene la entrega nombrando el nodo, sin cuadro a medias
/// publicado (el render entero se retira por la ruta de error).
fn aplicar_grafo_vfx(
    frame: &mut [u8],
    w: usize,
    h: usize,
    grafo: &douno_nucleos::vfx_nodal::GrafoVfx,
    salida: &str,
    opacidad: f32,
    croma: &mut Vec<f32>,
) -> Result<()> {
    use douno_nucleos::video::Plano;
    use douno_nucleos::vfx_nodal::ValorVfx;
    let originales = yuv_a_lineal(frame, w, h);
    let mut pixels = originales.clone();
    // Derivadas (Sobel/profundidad) una sola vez por cuadro y
    // solo si el grafo las pide (antes: 3x por cuadro, siempre).
    let derivadas = crate::consumidor::entradas_derivadas_si_pide(grafo, &originales, w, h);
    for canal in 0..3 {
        let plano = Plano {
            ancho: w,
            alto: h,
            datos: originales.iter().map(|p| p[canal]).collect(),
        };
        let mut entradas = vec![("imagen".to_string(), ValorVfx::Imagen(plano))];
        entradas.extend(derivadas.iter().cloned());
        let resultados = grafo
            .ejecutar(&entradas)
            .map_err(|e| format!("abstención de motor: grafo VFX: {e}"))?;
        let Some((_, ValorVfx::Imagen(salida_plano))) =
            resultados.iter().find(|(id, _)| id == salida)
        else {
            return Err(format!(
                "abstención de motor: grafo VFX sin salida imagen «{salida}»"
            )
            .into());
        };
        if salida_plano.datos.len() != w * h {
            return Err("abstención de motor: grafo VFX cambia la geometría del cuadro".into());
        }
        for (i, (pixel, v)) in pixels.iter_mut().zip(&salida_plano.datos).enumerate() {
            pixel[canal] = originales[i][canal] * (1.0 - opacidad) + *v * opacidad;
        }
    }
    lineal_a_yuv(&pixels, frame, w, h, croma);
    Ok(())
}

/// Canal paralelo lineal/no lineal de la IR creativa sobre el
/// cuadro YUV, en luz lineal con la misma conversión que VFX/motion
/// (preview aplica el mismo canal sobre su lineal: paridad).
fn aplicar_canal_paralelo(
    frame: &mut [u8],
    w: usize,
    h: usize,
    canal: &douno_nucleos::ir_creativa::CanalParalelo,
    croma: &mut Vec<f32>,
) {
    let mut pixels = yuv_a_lineal(frame, w, h);
    canal.aplicar_sobre(&mut pixels);
    lineal_a_yuv(&pixels, frame, w, h, croma);
}

/// Compone las capas motion activas en `t` con su blend, en luz
/// lineal sobre el cuadro actual. Escena vacía en `t`: intacto.
fn aplicar_motion(
    frame: &mut [u8],
    w: usize,
    h: usize,
    t: u64,
    escena: &motion::Scene,
    croma: &mut Vec<f32>,
) {
    let preparada = escena.prepare(t);
    if preparada.is_empty() {
        return;
    }
    let mut pixels = yuv_a_lineal(frame, w, h);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let bg = [pixels[i][0], pixels[i][1], pixels[i][2], 1.0];
            let out = preparada.pixel(x, y, w, h, bg);
            pixels[i] = [out[0], out[1], out[2]];
        }
    }
    lineal_a_yuv(&pixels, frame, w, h, croma);
}

/// Valida escenas 3D antes de crear archivos: presupuesto, rango
/// dentro de la línea de tiempo y escena válida.
fn validar_escenas3d(opciones: &OpcionesNativas, cuadros: u64) -> Result<()> {
    if opciones.escenas3d.len() > 8 {
        return Err("abstención de motor: presupuesto de escenas 3D simultáneas: 8".into());
    }
    for (i, escena) in opciones.escenas3d.iter().enumerate() {
        if escena.start >= escena.end || escena.end > cuadros {
            return Err(format!(
                "abstención de motor: escena 3D {i} con rango [{}, {}) fuera de la línea de tiempo ({cuadros} cuadros); no se recorta en silencio",
                escena.start, escena.end
            )
            .into());
        }
        escena
            .validar()
            .map_err(|e| format!("abstención de motor: escena 3D {i} inválida: {e}"))?;
    }
    Ok(())
}

/// Valida las etapas finales (pipeline/WASM/splats) antes de crear
/// archivos: módulo inválido o rango fuera abstiene nombrado.
fn validar_etapas_finales(opciones: &OpcionesNativas, cuadros: u64) -> Result<()> {
    if let Some(p) = &opciones.pipeline_color {
        p.validate().map_err(|e| format!("abstención de motor: pipeline de color: {e}"))?;
    }
    if opciones.plugins_wasm.len() > 8 || opciones.capas_splats.len() > 8 || opciones.composiciones.len() > 8 {
        return Err("abstención de motor: presupuesto de plugins WASM/capas de splats/composiciones: 8".into());
    }
    for comp in &opciones.composiciones {
        comp.validate().map_err(|e| format!("abstención de motor: {e}"))?;
        if comp.fin > cuadros {
            return Err(format!(
                "abstención de motor: composición «{}» fuera de la línea de tiempo ({} > {cuadros})",
                comp.nombre, comp.fin
            ).into());
        }
    }
    for capa in &opciones.plugins_wasm {
        capa.validate().map_err(|e| format!("abstención de motor: {e}"))?;
        if capa.end > cuadros {
            return Err(format!(
                "abstención de motor: plugin «{}» fuera de la línea de tiempo ({} > {cuadros})",
                capa.nombre, capa.end
            ).into());
        }
    }
    for capa in &opciones.capas_splats {
        capa.validate().map_err(|e| format!("abstención de motor: {e}"))?;
        if capa.end > cuadros {
            return Err(format!(
                "abstención de motor: splats fuera de la línea de tiempo ({} > {cuadros})",
                capa.end
            ).into());
        }
    }
    Ok(())
}

/// Etapas finales sobre el cuadro YUV: splats por cuadro → plugin
/// WASM → pipeline de color, en luz lineal con el mismo motor del
/// render de secuencia. Sin etapas activas el cuadro no se toca.
#[allow(clippy::too_many_arguments)]
fn aplicar_etapas_finales(
    frame: &mut [u8], w: usize, h: usize, t: u64,
    opciones: &OpcionesNativas,
    plugins: &[douno_estabilidad::wasm_plugin::PluginWasm],
    estado_pipeline: &mut douno_color::reduccion_ruido::EstadoTemporal,
    validacion_pipeline: &mut Option<douno_linear_render::pipeline_color::ValidacionPipeline>,
    informe_pipeline: &mut Option<douno_linear_render::pipeline_color::InformePipeline>,
    informes_wasm: &mut Vec<douno_linear_render::capas_secuencia::InformeCapaWasm>,
    informes_splats: &mut Vec<douno_linear_render::capas_secuencia::InformeCapaSplats>,
    informes_espaciales: &mut Vec<douno_linear_render::espacial_fase4::InformeEspacial>,
    croma: &mut Vec<f32>,
) -> Result<()> {
    // Sin etapas activas el cuadro YUV no se toca: la ida y
    // vuelta YUV→lineal→YUV no es identidad y rompería la
    // paridad sin-opciones byte a byte.
    let hay_etapas = opciones.composiciones.iter().any(|c| c.activa(t))
        || opciones.capas_splats.iter().any(|c| c.activa(t))
        || opciones
            .plugins_wasm
            .iter()
            .zip(plugins)
            .any(|(c, _)| c.activa(t))
        || opciones.pipeline_color.is_some();
    if !hay_etapas {
        informes_espaciales.clear();
        informes_splats.clear();
        informes_wasm.clear();
        return Ok(());
    }
    let mut lineal = yuv_a_lineal(frame, w, h);
    aplicar_etapas_finales_lineal(
        &mut lineal, w, h, t, opciones, plugins, estado_pipeline,
        validacion_pipeline, informe_pipeline, informes_wasm, informes_splats,
        informes_espaciales,
    )?;
    lineal_a_yuv(&lineal, frame, w, h, croma);
    Ok(())
}

/// Etapas finales sobre lienzo lineal (I-04): la MISMA función
/// para export (desde YUV) y preview RGB8 (desde su lineal), en
/// el orden único composición espacial → splats → WASM →
/// pipeline de color. Sin etapas activas el lienzo no se toca.
#[allow(clippy::too_many_arguments)]
pub(crate) fn aplicar_etapas_finales_lineal(
    lineal: &mut [[f32; 3]], w: usize, h: usize, t: u64,
    opciones: &OpcionesNativas,
    plugins: &[douno_estabilidad::wasm_plugin::PluginWasm],
    estado_pipeline: &mut douno_color::reduccion_ruido::EstadoTemporal,
    validacion_pipeline: &mut Option<douno_linear_render::pipeline_color::ValidacionPipeline>,
    informe_pipeline: &mut Option<douno_linear_render::pipeline_color::InformePipeline>,
    informes_wasm: &mut Vec<douno_linear_render::capas_secuencia::InformeCapaWasm>,
    informes_splats: &mut Vec<douno_linear_render::capas_secuencia::InformeCapaSplats>,
    informes_espaciales: &mut Vec<douno_linear_render::espacial_fase4::InformeEspacial>,
) -> Result<()> {
    let comp_activas: Vec<_> = opciones.composiciones.iter().filter(|c| c.activa(t)).collect();
    let splats_activos: Vec<_> = opciones.capas_splats.iter().filter(|c| c.activa(t)).collect();
    let wasm_activos: Vec<_> = opciones.plugins_wasm.iter().zip(plugins).filter(|(c, _)| c.activa(t)).collect();
    if comp_activas.is_empty() && splats_activos.is_empty() && wasm_activos.is_empty() && opciones.pipeline_color.is_none() {
        return Ok(());
    }
    let mut pixeles: Vec<compositor::Pixel> = lineal.iter()
        .map(|rgb| compositor::Pixel { rgb: *rgb, a: 1.0 }).collect();
    informes_espaciales.clear();
    for comp in comp_activas { informes_espaciales.push(comp.aplicar(t, &mut pixeles, w, h)?); }
    informes_splats.clear();
    for capa in splats_activos { informes_splats.push(capa.aplicar(t, &mut pixeles, w, h)?); }
    informes_wasm.clear();
    for (capa, plugin) in wasm_activos { informes_wasm.push(capa.aplicar(plugin, &mut pixeles)?); }
    if let Some(pipeline) = &opciones.pipeline_color {
        if validacion_pipeline.is_none() { *validacion_pipeline = Some(pipeline.validacion()?); }
        *informe_pipeline = Some(pipeline.ejecutar_sobre_lienzo(
            &mut pixeles, w, estado_pipeline, validacion_pipeline.as_ref())?);
    }
    for (destino, p) in lineal.iter_mut().zip(&pixeles) {
        *destino = p.rgb;
    }
    Ok(())
}

/// Compone las escenas 3D activas en `t` source-over en luz lineal,
/// con el mismo render del preview (paridad por construcción).
/// Sin escena activa el cuadro no se toca.
fn aplicar_escenas3d(
    frame: &mut [u8],
    w: usize,
    h: usize,
    t: u64,
    escenas: &[Escena],
    croma: &mut Vec<f32>,
) -> Result<()> {
    let activas: Vec<&Escena> = escenas
        .iter()
        .filter(|e| e.start <= t && t < e.end)
        .collect();
    if activas.is_empty() {
        return Ok(());
    }
    let mut pixels = yuv_a_lineal(frame, w, h);
    for escena in activas {
        let (render, _, _) = escena.render(t, w, h, &|| false)?;
        // Serie de opacidad IR: alfa global por fotograma absoluto.
        let factor = escena
            .opacidad_serie
            .get(t as usize)
            .copied()
            .unwrap_or(1.0)
            .clamp(0.0, 1.0);
        for (pixel, s) in pixels.iter_mut().zip(&render) {
            let a = s.a * factor;
            if a > 0.0 {
                // Pixel premultiplicado: source-over exacto.
                for i in 0..3 {
                    pixel[i] = s.rgb[i] * factor + pixel[i] * (1.0 - a);
                }
            }
        }
    }
    lineal_a_yuv(&pixels, frame, w, h, croma);
    Ok(())
}

/// Retime validado contra el programa: rampa, cuadros del
/// segmento y fuente consumida en muestras (τ(fin) exacto).
struct RetimeListo {
    ramp: Ramp,
    cuadros: u64,
    fuente_muestras: i64,
}

/// Valida los retimes antes de crear archivos: cada uno casa un
/// segmento de vídeo por su cuadro inicial, sin duplicados y con
/// rampa dentro de cotas. Freeze/reverse de vídeo es válido; el
/// audio decide aparte (WSOLA exige velocidad media en rango).
fn validar_retimes(
    p: &Project,
    opciones: &OpcionesNativas,
    segments: &[douno_timeline::VideoSegment],
) -> Result<BTreeMap<u64, RetimeListo>> {
    let mut listos = BTreeMap::new();
    for retime in &opciones.retimes {
        retime.ramp.validate().map_err(|e| {
            format!(
                "abstención de motor: rampa τ del segmento en {} inválida: {e}",
                retime.inicio
            )
        })?;
        let seg = segments
            .iter()
            .find(|s| s.start == retime.inicio && s.clip.is_some())
            .ok_or_else(|| {
                format!(
                    "abstención de motor: retime τ en el cuadro {} sin segmento de vídeo \
                     que empiece ahí; no se aplica a otro segmento",
                    retime.inicio
                )
            })?;
        // Todo el muestreo τ se prevalida contra la fuente: un
        // cuadro fuera de rango abstiene antes de crear archivos,
        // no a mitad del render.
        let clip = seg.clip.as_ref().expect("segmento con clip");
        let asset = p
            .assets
            .iter()
            .find(|a| a.id == clip.asset_id)
            .ok_or("asset missing")?;
        for i in 0..seg.frames {
            let s = douno_linear_render::retime::sample(&p.profile, clip, Some(&retime.ramp), i)
                .map_err(|e| {
                    format!(
                        "abstención de motor: τ del segmento en {} fuera de la fuente en el \
                     cuadro local {i}: {e}",
                        retime.inicio
                    )
                })?;
            if s >= asset.map.duration {
                return Err(format!(
                    "abstención de motor: τ del segmento en {} muestrea la muestra {s} \
                     fuera de la fuente ({} muestras) en el cuadro local {i}; acorta la \
                     rampa o el segmento",
                    retime.inicio, asset.map.duration
                )
                .into());
            }
        }
        // τ(fin) en cuadros → muestras exactas del perfil.
        let integral = retime.ramp.integral(seg.frames as f64);
        if !integral.is_finite() {
            return Err(format!(
                "abstención de motor: τ del segmento en {} no integrable en {} cuadros",
                retime.inicio, seg.frames
            )
            .into());
        }
        let fuente = (integral * SR as f64 * f64::from(p.profile.fps.den)
            / f64::from(p.profile.fps.num))
        .round() as i64;
        if listos
            .insert(
                retime.inicio,
                RetimeListo {
                    ramp: retime.ramp.clone(),
                    cuadros: seg.frames,
                    fuente_muestras: fuente,
                },
            )
            .is_some()
        {
            return Err(format!(
                "abstención de motor: retime τ duplicado en el cuadro {}",
                retime.inicio
            )
            .into());
        }
    }
    Ok(listos)
}

/// Estira con WSOLA la voz de cada segmento con retime: salida
/// exacta = duración del segmento en muestras, fuente consumida =
/// τ(fin) (relleno de silencio si la fuente es más corta, como
/// `apad` histórico). Velocidad media fuera de [0,5×, 2×],
/// freeze o reverse con voz: abstención con motivo, antes de
/// crear archivos. Devuelve la descripción por retime para el
/// informe (duración resultante exacta declarada).
fn aplicar_retime_audio(
    p: &Project,
    retimes: &BTreeMap<u64, RetimeListo>,
    voces: &mut [Voz],
) -> Result<Vec<String>> {
    use douno_audio_analysis::audio_stretch::{Mapa, estirar};
    let mut descripcion = Vec::new();
    for (inicio, listo) in retimes {
        let salida_muestras = p.profile.samples_at(listo.cuadros);
        let mut con_voz = false;
        for voz in voces.iter_mut().filter(|v| v.inicio_cuadro == *inicio) {
            con_voz = true;
            if listo.fuente_muestras <= 0 {
                return Err(format!(
                    "abstención de motor: τ del segmento en {inicio} es freeze/reverse \
                     (fuente consumida {} muestras) y el segmento lleva voz: el \
                     time-stretch WSOLA no congela ni invierte diálogo; separa la voz \
                     o quita el retime",
                    listo.fuente_muestras
                )
                .into());
            }
            let fuente = listo.fuente_muestras as u64;
            let mapa = Mapa::constante(voz.duracion as u64, fuente).map_err(|e| {
                format!(
                    "abstención de motor: τ del segmento en {inicio} fuera del rango \
                     seguro de audio: {e}"
                )
            })?;
            let mut entrada = Vec::with_capacity(fuente as usize);
            for i in 0..fuente as usize {
                let (l, r) = voz.audio.estereo_en(voz.fuente + i)?;
                entrada.push([l as f32, r as f32]);
            }
            let estirada = estirar(&entrada, &mapa).map_err(|e| {
                format!("abstención de motor: time-stretch del segmento en {inicio}: {e}")
            })?;
            debug_assert_eq!(estirada.len(), voz.duracion);
            voz.audio = FuenteAudio::Pcm(Pcm {
                channels: 2,
                data: estirada
                    .iter()
                    .flat_map(|f| f.map(|v| (v * 32767.0).round().clamp(-32768.0, 32767.0) as i16))
                    .collect(),
            });
            voz.fuente = 0;
        }
        descripcion.push(format!(
            "segmento@{inicio}: salida {} cuadros/{salida_muestras} muestras, fuente \
             consumida {} muestras (velocidad media {:.3}×){}",
            listo.cuadros,
            listo.fuente_muestras,
            listo.fuente_muestras as f64 / salida_muestras.max(1) as f64,
            if con_voz {
                ", audio WSOLA"
            } else {
                ", sin voz"
            }
        ));
    }
    Ok(descripcion)
}

/// Aplica la cadena de limpieza del editor sobre la mezcla final
/// (estéreo f32), en el orden declarado y con las primitivas en
/// flujo de `douno-audio-analysis` (las mismas de
/// `audio_cleanup::clean_stream`): de-click (estadística histograma
/// + Declicker) → de-hum (auto resuelto midiendo con DetectorRed;
/// abstención sin notch declarada en las etapas) → reducción
/// espectral con perfil → de-esser → gate/EQ/compresor/limitador.
/// Sin cota de 30 s del excerpt: bloques de 1 s, estado acotado.
/// Devuelve el PCM limpio y las etapas aplicadas. Todo error es
/// abstención antes de crear archivos.
fn aplicar_limpieza(
    base: &Pcm,
    muestras: usize,
    limpieza: &LimpiezaNativa,
) -> Result<(Pcm, Vec<String>)> {
    use douno_audio_analysis::{audio_dsp, cleanup, dialogue};
    let abstencion = |e: String| -> Box<dyn std::error::Error + Send + Sync> {
        format!("abstención de motor: limpieza de audio en la mezcla final: {e}").into()
    };
    if let Some(db) = limpieza.reduccion_ruido_db {
        if !(0.0..=24.0).contains(&db) {
            return Err(abstencion(format!(
                "reducción espectral {db} dB fuera de 0..=24"
            )));
        }
        match &limpieza.perfil_ruido {
            None => {
                return Err(abstencion(
                    "la reducción espectral exige un perfil de solo ruido; no se inventa".into(),
                ));
            }
            Some(perfil) if !(12_000..=480_000).contains(&perfil.len()) => {
                return Err(abstencion(format!(
                    "perfil de ruido de {} muestras fuera de la cota 0,25–10 s",
                    perfil.len()
                )));
            }
            _ => {}
        }
    }
    limpieza
        .dsp
        .validate()
        .map_err(|e| abstencion(e.to_string()))?;

    let x: Vec<[f32; 2]> = (0..muestras)
        .map(|i| {
            [
                f64::from(base.data.get(i * 2).copied().unwrap_or(0)) as f32 / 32768.0,
                f64::from(base.data.get(i * 2 + 1).copied().unwrap_or(0)) as f32 / 32768.0,
            ]
        })
        .collect();
    let mut etapas: Vec<String> = Vec::new();

    // De-hum auto se resuelve midiendo el programa entero.
    let dehum_resuelto = match &limpieza.dehum {
        Some(d) if d.auto => {
            let mut detector = cleanup::DetectorRed::new();
            for bloque in x.chunks(48_000) {
                detector
                    .feed(bloque)
                    .map_err(|e| abstencion(e.to_string()))?;
            }
            let deteccion = detector.finish();
            let resuelto = deteccion.elegida.map(|hz| cleanup::Dehum {
                mains_hz: hz,
                auto: false,
                ..*d
            });
            match &resuelto {
                Some(r) => etapas.push(format!("dehum_auto_{}hz_x{}", r.mains_hz, r.harmonics)),
                None => etapas.push("dehum_auto_abstencion".into()),
            }
            resuelto
        }
        Some(d) => {
            etapas.push(format!("dehum_{}hz_x{}", d.mains_hz, d.harmonics));
            Some(*d)
        }
        None => None,
    };

    let mut declicker = match &limpieza.declick {
        Some(d) => {
            let mut stats = cleanup::DeclickStats::new(d).map_err(|e| abstencion(e.to_string()))?;
            for bloque in x.chunks(48_000) {
                stats.feed(bloque).map_err(|e| abstencion(e.to_string()))?;
            }
            let (umbrales, _, _) = stats.finish(d);
            etapas.push("declick".into());
            Some(cleanup::Declicker::new(d, umbrales).map_err(|e| abstencion(e.to_string()))?)
        }
        None => None,
    };
    let mut dehum = dehum_resuelto
        .as_ref()
        .map(cleanup::DehumStream::new)
        .transpose()
        .map_err(|e| abstencion(e.to_string()))?;
    let mut espectral = match limpieza.reduccion_ruido_db {
        Some(db) => {
            etapas.push(format!("reduccion_espectral_{db}db"));
            Some(
                dialogue::RestoreStream::new(
                    limpieza.perfil_ruido.as_deref().expect("perfil validado"),
                    dialogue::Settings {
                        reduction_db: db as f32,
                        echo: None,
                    },
                )
                .map_err(|e| abstencion(e.to_string()))?,
            )
        }
        None => None,
    };
    let mut deesser = limpieza
        .deesser
        .as_ref()
        .map(cleanup::DeesserStream::new)
        .transpose()
        .map_err(|e| abstencion(e.to_string()))?;
    if deesser.is_some() {
        etapas.push("deesser".into());
    }
    let mut cadena_dsp = if limpieza.dsp.active() {
        etapas.push("gate_eq_compresor_limitador".into());
        Some(audio_dsp::Chain::new(&limpieza.dsp).map_err(|e| abstencion(e.to_string()))?)
    } else {
        None
    };
    let mut informe_dsp = audio_dsp::Report::default();

    // Orden de etapas en el informe = orden de la cadena, no de
    // construcción: declick → dehum → espectral → deesser → dsp.
    etapas.sort_by_key(|e| {
        if e == "declick" {
            0
        } else if e.starts_with("dehum") {
            1
        } else if e.starts_with("reduccion") {
            2
        } else if e == "deesser" {
            3
        } else {
            4
        }
    });

    let mut salida: Vec<[f32; 2]> = Vec::with_capacity(muestras);
    let mut cola = |cur: Vec<[f32; 2]>,
                    deesser: &mut Option<cleanup::DeesserStream>,
                    cadena_dsp: &mut Option<audio_dsp::Chain>,
                    informe_dsp: &mut audio_dsp::Report,
                    salida: &mut Vec<[f32; 2]>|
     -> Result<()> {
        let mut cur = cur;
        if let Some(d) = deesser {
            d.process(&mut cur).map_err(|e| abstencion(e.to_string()))?;
        }
        if let Some(cadena) = cadena_dsp {
            for frame in cur.iter_mut() {
                let v = cadena
                    .process([frame[0] as f64, frame[1] as f64], informe_dsp, true)
                    .map_err(|e| abstencion(e.to_string()))?;
                *frame = [v[0] as f32, v[1] as f32];
            }
        }
        salida.extend_from_slice(&cur);
        Ok(())
    };
    for bloque in x.chunks(48_000) {
        let mut cur: Vec<[f32; 2]> = Vec::new();
        match &mut declicker {
            Some(d) => d
                .push(bloque, &mut cur)
                .map_err(|e| abstencion(e.to_string()))?,
            None => cur.extend_from_slice(bloque),
        }
        if let Some(d) = &mut dehum {
            d.process(&mut cur).map_err(|e| abstencion(e.to_string()))?;
        }
        if let Some(s) = &mut espectral {
            let (mut next, mut removed) = (Vec::new(), Vec::new());
            s.push(&cur, &mut next, &mut removed)
                .map_err(|e| abstencion(e.to_string()))?;
            cur = next;
        }
        cola(
            cur,
            &mut deesser,
            &mut cadena_dsp,
            &mut informe_dsp,
            &mut salida,
        )?;
    }
    // Drenaje de las etapas con latencia, en orden de cadena.
    let mut cur: Vec<[f32; 2]> = Vec::new();
    if let Some(d) = declicker.take() {
        d.finish(&mut cur);
    }
    if let Some(d) = &mut dehum {
        d.process(&mut cur).map_err(|e| abstencion(e.to_string()))?;
    }
    if let Some(mut s) = espectral.take() {
        let (mut next, mut removed) = (Vec::new(), Vec::new());
        s.push(&cur, &mut next, &mut removed)
            .map_err(|e| abstencion(e.to_string()))?;
        s.finish(&mut next, &mut removed)
            .map_err(|e| abstencion(e.to_string()))?;
        cur = next;
    }
    cola(
        cur,
        &mut deesser,
        &mut cadena_dsp,
        &mut informe_dsp,
        &mut salida,
    )?;
    if salida.len() != muestras {
        return Err(abstencion(format!(
            "la cadena produjo {} muestras y la mezcla tiene {muestras}; no se entrega otra duración",
            salida.len()
        )));
    }
    if salida.iter().flatten().any(|v| !v.is_finite()) {
        return Err(abstencion("la cadena produjo muestras no finitas".into()));
    }
    Ok((
        Pcm {
            channels: 2,
            data: salida
                .iter()
                .flat_map(|f| f.map(|v| (v * 32767.0).round().clamp(-32768.0, 32767.0) as i16))
                .collect(),
        },
        etapas,
    ))
}

/// Compone el cuadro `i` de un segmento (clip escalado o negro) en
/// `dst`, igual que el bucle histórico de `render_con`. Con rampa
/// τ, la fuente se muestrea en τ(i) exacto (`retime::sample`, la
/// misma autoridad del editor); sin rampa, el muestreo histórico.
#[allow(clippy::too_many_arguments)]
fn cuadro_segmento(
    p: &Project,
    seg: &douno_timeline::VideoSegment,
    i: u64,
    ramp: Option<&Ramp>,
    readers: &mut BTreeMap<String, LectorVideo>,
    src: &mut Vec<u8>,
    dst: &mut [u8],
    w: usize,
    h: usize,
) -> Result<()> {
    if let Some(c) = &seg.clip {
        let r = readers.get_mut(&c.asset_id).ok_or("reader missing")?;
        let s = match ramp {
            Some(ramp) => douno_linear_render::retime::sample(&p.profile, c, Some(ramp), i)
                .map_err(|e| {
                    format!(
                        "abstención de motor: τ del segmento en {} muestrea fuera de la \
                         fuente en el cuadro local {i}: {e}",
                        seg.start
                    )
                })?,
            None => c
                .source_start
                .checked_add(p.profile.samples_at(i))
                .ok_or("source overflow")?,
        };
        r.cuadro_en(s, src)?;
        scale(src, dst, r.ancho(), r.alto(), w, h);
    } else {
        dst[..w * h].fill(16);
        dst[w * h..].fill(128);
    }
    Ok(())
}

/// Compone el cuadro de línea de tiempo `t` de un segmento,
/// incluidos los handles de una transición: dentro del rango
/// programado manda `cuadro_segmento` (con τ si lo hay); fuera, la
/// muestra lineal extrapolada del puente del editor, ya validada
/// contra la duración de la fuente en `validar_transiciones`.
#[allow(clippy::too_many_arguments)]
fn cuadro_en_timeline(
    p: &Project,
    seg: &douno_timeline::VideoSegment,
    t: u64,
    ramp: Option<&Ramp>,
    readers: &mut BTreeMap<String, LectorVideo>,
    src: &mut Vec<u8>,
    dst: &mut [u8],
    w: usize,
    h: usize,
) -> Result<()> {
    if seg.start <= t && t < seg.start + seg.frames {
        return cuadro_segmento(p, seg, t - seg.start, ramp, readers, src, dst, w, h);
    }
    let clip = seg.clip.as_ref().ok_or("handle sin clip")?;
    let muestra = muestra_handle(p, seg, t).ok_or("handle sin clip")?;
    let muestra = u64::try_from(muestra)
        .map_err(|_| "abstención de motor: handle de transición antes del inicio de la fuente")?;
    let r = readers.get_mut(&clip.asset_id).ok_or("reader missing")?;
    r.cuadro_en(muestra, src)?;
    scale(src, dst, r.ancho(), r.alto(), w, h);
    Ok(())
}

/// Cuadro local clampado al rango del clip, como el puente del
/// editor evalúa la capa en los handles (offset/máscara del borde).
fn local_clampado(seg: &douno_timeline::VideoSegment, t: u64) -> u64 {
    t.saturating_sub(seg.start)
        .min(seg.frames.saturating_sub(1))
}

/// Opacidad sobre negro limitado YUV420: luma y croma se acercan
/// a negro (16/128) con el factor; opacidad 1 = identidad exacta.
fn aplicar_opacidad(frame: &mut [u8], w: usize, h: usize, opacidad: f32) {
    let o = opacidad.clamp(0.0, 1.0);
    if o >= 1.0 {
        return;
    }
    for y in &mut frame[..w * h] {
        *y = (16.0 + (f32::from(*y) - 16.0) * o).round().clamp(0.0, 255.0) as u8;
    }
    for c in &mut frame[w * h..] {
        *c = (128.0 + (f32::from(*c) - 128.0) * o).round().clamp(0.0, 255.0) as u8;
    }
}

/// Grano determinista: hash entero (splitmix64) de
/// (semilla, cuadro, píxel) -> [-1,1) x amplitud sobre luma.
/// Sin estado: preview y export del mismo cuadro coinciden.
fn aplicar_grano(frame: &mut [u8], w: usize, h: usize, t: u64, grano: GranoConsumo) {
    let amplitud = grano.cantidad.clamp(0.0, 1.0) * 32.0;
    for (i, y) in frame[..w * h].iter_mut().enumerate() {
        let mut z = grano
            .semilla
            .wrapping_add(t.wrapping_mul(0x9E37_79B9_7F4A_7C15))
            .wrapping_add((i as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9));
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        let ruido = (z >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0;
        *y = (f32::from(*y) + ruido * amplitud).round().clamp(0.0, 255.0) as u8;
    }
}

pub fn render(p: &Project, out: &Path, draft: bool) -> Result<()> {
    render_con(p, out, draft, &OpcionesNativas::default()).map(|_| ())
}

/// Entrega nativa completa: Y4M + WAV sidecar con mezcla, color
/// (grade/LUT) y sidecars de subtítulos, sin invocar FFmpeg. Todo
/// se valida antes de crear archivos: una abstención no deja
/// salida parcial.
/// Render nativo con limpieza segura: si algo falla o la cola
/// cancela tras crear archivos, se retiran solo los creados por
/// esta llamada (salida, WAV y sidecars que no existían antes);
/// nunca se borra un archivo preexistente ni queda parcial
/// engañoso que bloquee reanudar.
pub fn render_con(
    p: &Project,
    out: &Path,
    draft: bool,
    opciones: &OpcionesNativas,
) -> Result<InformeNativo> {
    let candidatos: Vec<PathBuf> = ["wav", "srt", "vtt", "ttml"]
        .iter().map(|e| out.with_extension(e)).chain([out.to_path_buf()]).collect();
    let preexistentes: Vec<bool> = candidatos.iter().map(|c| c.exists()).collect();
    let resultado = render_con_interno(p, out, draft, opciones);
    if resultado.is_err() {
        for (path, antes) in candidatos.iter().zip(&preexistentes) {
            if !antes && path.is_file() {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    resultado
}

fn render_con_interno(
    p: &Project,
    out: &Path,
    draft: bool,
    opciones: &OpcionesNativas,
) -> Result<InformeNativo> {
    // Compositor nativo racional: perfil válido completo
    // (24/25/30/50/60 y NTSC 23.976/29.97/59.94), no solo el
    // subconjunto compatible legacy 24/30/60. El tope de duración
    // de esta entrega lo sigue poniendo `samples` abajo (1800 s).
    // Puerta engine.select (I-12): esta ruta ejecuta nativo-cpu;
    // pedir ffmpeg/craft/gpu abstiene nombrado antes de crear
    // archivos, nunca entrega por otra ruta en silencio.
    match opciones.motor_solicitado.as_deref() {
        None | Some("auto" | "nativo" | "cpu") => {}
        Some(m) => {
            return Err(format!(
                "abstención de motor: engine.select «{m}» no tiene enrutado real en la ruta nativa (ruta ejecutada: nativo-cpu); elige auto|nativo|cpu o la ruta {m} con su propio recibo"
            )
            .into());
        }
    }
    douno_timeline::validate_native(p)?;
    let segments = douno_timeline::video_schedule_native(p)?;
    let last = segments.last().ok_or("empty timeline")?;
    let end = last.start + last.frames;
    if let Some(c) = &opciones.control {
        c.fijar_total(end);
        c.fijar_etapa("render");
        c.verificar()?;
    }
    let mut readers = BTreeMap::new();
    for s in &segments {
        if let Some(c) = &s.clip
            && !readers.contains_key(&c.asset_id)
        {
            let a = p
                .assets
                .iter()
                .find(|a| a.id == c.asset_id)
                .ok_or("asset missing")?;
            let lector = if native::is_y4m(&a.path) {
                let v = Y4m::open(&a.path)?;
                if v.duration() != a.map.duration {
                    return Err("source duration changed".into());
                }
                LectorVideo::Y4m(v)
            } else {
                // Material de cámara (HEVC/H.264/ProRes…): lector
                // propio secuencial. La duración del mapa viene del
                // journal (cuadros del montaje); el contenedor puede
                // declarar priming de más, pero nunca menos material
                // del que el mapa promete (tolerancia 1 s de cola).
                let lector = douno_media_io::camara::LectorCamara::abrir(&a.path).map_err(|e| {
                    format!(
                        "abstención de motor: asset {} ({}) fuera de la tabla medida propia: {e}",
                        a.id,
                        a.path.display()
                    )
                })?;
                if lector.cuadros == 0 || a.map.duration > lector.duracion_muestras + SR {
                    return Err(format!(
                        "abstención de motor: la fuente {} dura {} muestras y el mapa promete {}; no se entrega material que no está",
                        a.path.display(),
                        lector.duracion_muestras,
                        a.map.duration
                    )
                    .into());
                }
                LectorVideo::Camara(lector)
            };
            readers.insert(c.asset_id.clone(), lector);
        }
    }
    // Todo el audio se valida y decodifica antes de crear archivos:
    // una abstención no deja salida parcial.
    let mut musica = FuenteAudio::abrir(&p.music)?;
    let mut voces = voces_del_proyecto(p, &opciones.mezcla)?;
    let samples = usize::try_from(p.profile.samples_at(end))?;
    if samples > SR as usize * 1800 {
        return Err("native export duration limit".into());
    }
    // Misma regla de calidad que acuña el RenderPlan: preview
    // (borrador) y export no pueden divergir en dimensiones.
    let calidad = crate::render_plan::Calidad::desde_perfil(&p.profile, draft);
    let (w, h) = (calidad.ancho as usize, calidad.alto as usize);
    // Color, subtítulos, fundido y títulos también se validan
    // antes de crear nada.
    let lut = lut_compuesta(opciones)?;
    // Color profesional validado antes de crear archivos.
    for grafo in &opciones.grafos_color {
        grafo
            .validar()
            .map_err(|e| format!("abstención de motor: {e}"))?;
    }
    let formatos = validar_cues(opciones, samples as u64)?;
    let (plan_fundido, fronteras_fundido) = validar_fundido(opciones, &segments)?;
    let plan_transicion = validar_transiciones(p, opciones, &segments, &readers)?;
    let estabilizaciones = validar_estabilizaciones(opciones, &segments)?;
    let transiciones = fronteras_fundido + opciones.transiciones.len();
    let titulos = validar_titulos(opciones, samples as u64, w, h)?;
    let escena_motion = validar_vfx_motion(opciones, end)?;
    validar_escenas3d(opciones, end)?;
    if !matches!(opciones.canales_salida, 0 | 2 | 6) {
        return Err(format!(
            "abstención de motor: canales_salida {} sin ruta (2 estéreo o 6 = 5.1)",
            opciones.canales_salida
        ).into());
    }
    if let Some(pts) = &opciones.pts_vfr {
        if pts.len() as u64 != end || pts.first() != Some(&0)
            || !pts.windows(2).all(|w| w[1] > w[0])
            || pts.last().is_some_and(|&u| u >= samples as u64)
        {
            return Err(format!(
                "abstención de motor: VFR exige un PTS por cuadro ({end}), primero 0, \
                 crecientes y dentro de la duración ({samples} muestras); recibidos {}",
                pts.len()
            ).into());
        }
    }
    for (grafo, salida, _) in &opciones.grafos_vfx {
        use douno_nucleos::vfx_nodal::{OperacionVfx, TipoPuerto};
        grafo.validar().map_err(|e| format!("abstención de motor: grafo VFX: {e}"))?;
        let nodo_salida = grafo.nodos.iter().find(|n| &n.id == salida)
            .ok_or_else(|| format!("abstención de motor: grafo VFX sin salida «{salida}»"))?;
        if nodo_salida.operacion.firma().1 != TipoPuerto::Imagen {
            return Err(format!("abstención de motor: salida VFX «{salida}» no es imagen").into());
        }
        for nodo in &grafo.nodos {
            if let OperacionVfx::Entrada { nombre, tipo } = &nodo.operacion {
                let alimentada = (nombre == "imagen" && *tipo == TipoPuerto::Imagen)
                    || (nombre == "normal_derivada" && *tipo == TipoPuerto::Normal)
                    || (nombre == "profundidad_derivada" && *tipo == TipoPuerto::Profundidad);
                if !alimentada {
                    return Err(format!(
                        "abstención de motor: grafo VFX pide entrada {nombre}:{tipo:?} sin insumo real; se alimentan imagen + normal_derivada/profundidad_derivada"
                    ).into());
                }
            }
        }
    }
    validar_etapas_finales(opciones, end)?;
    let retimes = validar_retimes(p, opciones, &segments)?;
    let descripcion_retimes = aplicar_retime_audio(p, &retimes, &mut voces)?;
    let sidecars: Vec<PathBuf> = formatos
        .iter()
        .map(|f| out.with_extension(f.extension()))
        .collect();
    let audio = out.with_extension("wav");
    if out.exists() || audio.exists() || sidecars.iter().any(|s| s.exists()) {
        return Err(
            "output, WAV sidecar or subtitle sidecar already exists; choose a new path".into(),
        );
    }
    // Orden de audio declarado: mezcla → limpieza → loudness. Con
    // limpieza o loudness la mezcla final se materializa y todo se
    // resuelve antes de crear archivos (abstención sin salida
    // parcial); sin opciones, el audio en flujo es byte a byte el
    // histórico.
    let mut etapas_limpieza: Option<Vec<String>> = None;
    // 5.1 de buses real si alguna fuente/bus coloca; si no,
    // upmix declarado histórico. Limpieza (cadena estéreo) con
    // mezcla 5.1 real abstiene nombrada: no se baja a estéreo.
    let mezcla51_real = opciones.canales_salida == 6 && opciones.mezcla.tiene_51();
    if mezcla51_real && opciones.limpieza.is_some() {
        return Err(
            "abstención de motor: limpieza de mezcla final es cadena estéreo y no representa la mezcla 5.1 de buses; entrega 5.1 sin limpieza o estéreo con limpieza"
                .into(),
        );
    }
    let audio_procesado: Option<(Pcm, Option<InformeLoudness>)> =
        if opciones.limpieza.is_some() || opciones.loudness.is_some()
            || opciones.canales_salida == 6
        {
            let base = if mezcla51_real {
                mezclar_51_con(&mut musica, &mut voces, samples, &opciones.mezcla,
                               opciones.control.as_ref())?
            } else if voces.is_empty() {
                let pcm = if opciones.limpieza.is_some() {
                    musica.a_pcm_estereo(samples)?
                } else {
                    musica.a_pcm(samples)?
                };
                aplicar_mezcla_musica_pcm(pcm, &opciones.mezcla)
            } else {
                mezclar_con(&mut musica, &mut voces, samples, &opciones.mezcla)?
            };
            let base = match &opciones.limpieza {
                Some(limpieza) => {
                    let (limpio, etapas) = aplicar_limpieza(&base, samples, limpieza)?;
                    etapas_limpieza = Some(etapas);
                    limpio
                }
                None => base,
            };
            Some(match &opciones.loudness {
                Some(objetivo) => {
                    let (pcm, informe) = normalizar_loudness(&base, samples, objetivo)?;
                    (pcm, Some(informe))
                }
                None => (base, None),
            })
        } else {
            None
        };

    // Planificador transversal de producción: el mismo grafo
    // unificado que acuña la identidad del RenderPlan, optimizado
    // (CSE/fusión), con sensor físico, Roofline por etapa y una
    // sola cola color/VFX/audio/render con presupuestos RAM/VRAM.
    // La admisión decide la ejecución real: si las cuatro etapas
    // caben y hay hilos, el audio se escribe en paralelo al bucle
    // de cuadros (archivos independientes, bytes idénticos); si la
    // cola aplica backpressure, se ejecuta secuencial declarado.
    let grafo_entrega = crate::render_plan::grafo_desde_opciones(p, opciones)?;
    let mib = |bytes: u64| (bytes.div_ceil(1024 * 1024)).max(1);
    let cuadro_mib = mib((w * h * 3 / 2) as u64);
    let plazo_cuadro = (1_000_000_000u64 * u64::from(p.profile.fps.den.max(1)))
        / u64::from(p.profile.fps.num.max(1));
    use douno_performance::fisico::{ClaseTarea, Dominio as DominioTarea};
    use douno_performance::planificador::ClaseOp;
    use douno_performance::produccion::{EntradaPlan, EtapaProduccion, PlanProduccion};
    let etapa = |nombre: &str,
                 dominio: DominioTarea,
                 clase_op: ClaseOp,
                 operaciones: u32,
                 ram_mib: u64|
     -> EtapaProduccion {
        EtapaProduccion {
            nombre: nombre.into(),
            dominio,
            clase: if draft {
                ClaseTarea::Preview
            } else {
                ClaseTarea::Fondo
            },
            clase_op,
            pixeles: (w * h) as u64,
            operaciones,
            bytes_subida: (w * h * 16) as u64,
            bytes_bajada: (w * h * 16) as u64,
            ram_mib,
            vram_mib: 0,
            plazo_ns: Some(plazo_cuadro),
        }
    };
    let etapas = vec![
        etapa(
            "audio_mezcla",
            DominioTarea::Audio,
            ClaseOp::Salida,
            2,
            mib((samples * 4) as u64),
        ),
        etapa(
            "color",
            DominioTarea::Color,
            ClaseOp::PuntualLineal,
            4 + opciones.capas_color.len() as u32 + opciones.grafos_color.len() as u32,
            cuadro_mib * 4,
        ),
        etapa(
            "vfx_motion",
            DominioTarea::Vfx,
            ClaseOp::VecindadLineal,
            2 + opciones.efectos.len() as u32 + opciones.capas_motion.len() as u32,
            cuadro_mib * 4,
        ),
        etapa(
            "render_compositor",
            DominioTarea::Render,
            ClaseOp::Salida,
            3,
            cuadro_mib * 4,
        ),
    ];
    let mut entrada_plan = EntradaPlan::produccion(w as u32, h as u32);
    // Capacidad para los tiles de un cuadro por etapa de vídeo
    // (tile mínimo 256) + audio: la cota real es RAM/VRAM.
    entrada_plan.capacidad_cola = ((w.div_ceil(256) * h.div_ceil(256)) * 3 + 8).max(64);
    let mut plan_produccion = PlanProduccion::construir(grafo_entrega, etapas.clone(), entrada_plan)
    .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> {
        format!("abstención de motor: planificador transversal: {e}").into()
    })?;
    // Admisión inicial: audio como unidad de entrega y sonda de
    // tiles del cuadro 0 (color/VFX/render) para decidir el
    // paralelismo con evidencia; después cada cuadro del bucle
    // admite sus tiles de verdad (ver abajo), no solo la entrega.
    let mut orden_cola: Vec<String> = Vec::new();
    let mut rechazo_cola: Option<String> = None;
    if let Err(motivo) = plan_produccion.admitir(&etapas[0], 0, 0) {
        rechazo_cola = Some(motivo);
    }
    if rechazo_cola.is_none() {
        for e in &etapas[1..] {
            if let Err(motivo) =
                plan_produccion.admitir_tiles(e, 0, w as u32, h as u32, 0, 1, 0)
            {
                rechazo_cola = Some(motivo);
                break;
            }
        }
    }
    if rechazo_cola.is_none() {
        let mut dominios_vistos: Vec<DominioTarea> = Vec::new();
        while let Some(tarea) = plan_produccion.siguiente(0) {
            if !dominios_vistos.contains(&tarea.dominio) {
                dominios_vistos.push(tarea.dominio);
                orden_cola.push(
                    etapas
                        .iter()
                        .find(|e| e.dominio == tarea.dominio)
                        .map_or("?".into(), |e| e.nombre.clone()),
                );
            }
        }
    } else {
        plan_produccion.cancelar_generacion(0);
        plan_produccion.cancelar_generacion(1);
    }
    let recibo_plan = plan_produccion.recibo();
    let audio_paralelo = rechazo_cola.is_none() && recibo_plan.hilos >= 2;
    let mut ejecucion_transversal = if audio_paralelo {
        format!(
            "cola transversal [{}]: audio en paralelo al vídeo ({} hilos, arena {} MiB)",
            orden_cola.join(" → "),
            recibo_plan.hilos,
            recibo_plan.arena_mib
        )
    } else if let Some(motivo) = &rechazo_cola {
        format!("secuencial declarado: {motivo}")
    } else {
        "secuencial declarado: presupuesto de 1 hilo".into()
    };
    let mut f = BufWriter::new(OpenOptions::new().write(true).create_new(true).open(out)?);
    let a = BufWriter::new(
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&audio)?,
    );
    writeln!(
        f,
        "YUV4MPEG2 W{w} H{h} F{}:{} Ip A1:1 {}",
        p.profile.fps.num,
        p.profile.fps.den,
        opciones.perfil_salida.etiqueta()
    )?;
    let mut src = Vec::new();
    let mut dst = vec![0; w * h * 3 / 2];
    let mut descripcion_color: Option<String> = None;
    // Búfer de expansión solo si la salida es perfil extendido:
    // en base se escribe `dst` tal cual, byte a byte histórico.
    let mut expandido: Vec<u8> = Vec::new();
    // Búferes del fundido solo si hay ventana que mezclar: sin
    // opciones el camino es el histórico, byte a byte.
    let mut buf_saliente = vec![0; w * h * 3 / 2];
    let mut buf_entrante = vec![0; w * h * 3 / 2];
    let mut croma: Vec<f32> = Vec::new();
    // Campos de ruido de las transiciones journaladas, cacheados
    // entre cuadros como en el puente del editor.
    let mut campos_transicion = dissolve::Fields::default();
    // Vecino de Slit/Echo y flujo de Flow, como el puente del editor.
    let mut buf_vecino = vec![0; w * h * 3 / 2];
    let mut flujo_transicion = douno_linear_render::MotionGrid::default();
    // Scratch de la pila de efectos de clip (fx:/node: de params),
    // reutilizado entre cuadros como en el puente del editor.
    let mut scratch_fx = clip_fx::Scratch::default();
    // Audio admitido por la cola transversal: en paralelo al
    // vídeo si el plan lo admitió (mismos bytes, archivos
    // independientes); si no, secuencial tras el bucle.
    let (audio_pcm, informe_loudness) = match audio_procesado {
        // Upmix 5.1 tras mezcla/limpieza/loudness (ley declarada
        // en pcm_a_51); el loudness se midió sobre el estéreo.
        Some((pcm, informe)) => (
            Some(if opciones.canales_salida == 6 && !mezcla51_real {
                pcm_a_51(&pcm)
            } else { pcm }),
            informe,
        ),
        None => (None, None),
    };
    let mut estado_audio = Some((musica, voces, audio_pcm, a));
    let hilo_audio = if audio_paralelo {
        let (mut musica_h, mut voces_h, pcm_h, mut a_h) = estado_audio.take().unwrap();
        let mezcla_h = opciones.mezcla.clone();
        Some(std::thread::spawn(move || -> Result<()> {
            if let Some(pcm) = &pcm_h {
                native::write_wav(&mut a_h, pcm, samples)?;
            } else if voces_h.is_empty() {
                escribir_musica_wav_con(&mut a_h, &mut musica_h, samples, BLOQUE_MEZCLA, &mezcla_h)?;
            } else {
                escribir_mezcla_wav_con(&mut a_h, &mut musica_h, &mut voces_h, samples, BLOQUE_MEZCLA, &mezcla_h)?;
            }
            a_h.flush()?;
            Ok(())
        }))
    } else {
        None
    };
    // Closure para unir el hilo de audio también si el vídeo
    // falla: ningún hilo queda escribiendo tras el error.
    // Admisión por cuadro/tile durante el bucle: cada cuadro
    // admite los tiles de color/VFX/render y los drena al
    // ejecutarlo; si un cuadro sufre backpressure se declara
    // secuencial desde ahí (contado en el recibo final), sin
    // perder el cuadro ni bajar calidad.
    let mut admision_cuadros_activa = rechazo_cola.is_none();
    let mut rechazo_cuadro: Option<String> = None;
    let plugins_compilados: Vec<_> = opciones.plugins_wasm.iter()
        .map(|c| c.cargar()).collect::<Result<Vec<_>>>()?;
    let mut estado_pipeline = douno_color::reduccion_ruido::EstadoTemporal::new();
    let mut validacion_pipeline = None;
    let mut informe_pipeline = None;
    let mut informes_wasm = Vec::new();
    let mut informes_splats = Vec::new();
    let mut informes_espaciales = Vec::new();
    let resultado_video = (|| -> Result<()> {
    for (si, seg) in segments.iter().enumerate() {
        for i in 0..seg.frames {
            let t = seg.start + i;
            if let Some(c) = &opciones.control {
                c.verificar()?;
                c.avanzar(t);
            }
            if admision_cuadros_activa {
                let generacion = t + 2;
                for e in &etapas[1..] {
                    if let Err(motivo) = plan_produccion.admitir_tiles(
                        e,
                        t,
                        w as u32,
                        h as u32,
                        0,
                        generacion,
                        0,
                    ) {
                        rechazo_cuadro = Some(format!("cuadro {t}: {motivo}"));
                        admision_cuadros_activa = false;
                        plan_produccion.cancelar_generacion(generacion);
                        break;
                    }
                }
                if admision_cuadros_activa {
                    plan_produccion.drenar(0);
                }
            }
            // Estabilización por clip sobre cada lado antes de
            // mezclar, como la capa del editor dentro del puente.
            let estabilizar = |buf: &mut [u8],
                               seg: &douno_timeline::VideoSegment,
                               tiempo: u64,
                               croma: &mut Vec<f32>| {
                if let Some(estab) = estabilizaciones.get(&seg.start) {
                    aplicar_estabilizacion(buf, w, h, estab, local_clampado(seg, tiempo), croma);
                }
            };
            if let Some(mezcla) = plan_transicion.get(&t) {
                debug_assert!(mezcla.seg_saliente == si || mezcla.seg_entrante == si);
                let saliente = &segments[mezcla.seg_saliente];
                let entrante = &segments[mezcla.seg_entrante];
                // Ramp remuestrea la ventana como el puente: el
                // saliente desacelera y el entrante acelera.
                let (ta, tb) = if mezcla.spec.kind == dissolve::Kind::Ramp {
                    let len = f64::from(mezcla.spec.duration - 1);
                    let u = mezcla.indice as f64 / len;
                    (
                        mezcla.inicio + ((u - u * u * 0.5) * len).round() as u64,
                        mezcla.inicio + ((0.5 + u * u * 0.5) * len).round() as u64,
                    )
                } else {
                    (t, t)
                };
                cuadro_en_timeline(
                    p,
                    saliente,
                    ta,
                    retimes.get(&saliente.start).map(|r| &r.ramp),
                    &mut readers,
                    &mut src,
                    &mut buf_saliente,
                    w,
                    h,
                )?;
                cuadro_en_timeline(
                    p,
                    entrante,
                    tb,
                    retimes.get(&entrante.start).map(|r| &r.ramp),
                    &mut readers,
                    &mut src,
                    &mut buf_entrante,
                    w,
                    h,
                )?;
                estabilizar(&mut buf_saliente, saliente, ta, &mut croma);
                estabilizar(&mut buf_entrante, entrante, tb, &mut croma);
                if mezcla.indice == 0 {
                    dst.copy_from_slice(&buf_saliente);
                } else if mezcla.indice + 1 == u64::from(mezcla.spec.duration) {
                    dst.copy_from_slice(&buf_entrante);
                } else {
                    let a_lineal = |buf: &[u8]| -> Vec<compositor::Pixel> {
                        yuv_a_lineal(buf, w, h)
                            .into_iter()
                            .map(|rgb| compositor::Pixel { rgb, a: 1.0 })
                            .collect()
                    };
                    let mut a = a_lineal(&buf_saliente);
                    let mut b = a_lineal(&buf_entrante);
                    // Flow: flujo estimado una vez entre los cuadros
                    // del corte (saliente corte-1, entrante corte).
                    if mezcla.spec.kind == dissolve::Kind::Flow {
                        let clave = (
                            mezcla.seg_saliente as u64,
                            mezcla.seg_entrante as u64,
                            mezcla.inicio,
                        );
                        if flujo_transicion.key != Some(clave) {
                            cuadro_en_timeline(
                                p,
                                saliente,
                                mezcla.corte - 1,
                                retimes.get(&saliente.start).map(|r| &r.ramp),
                                &mut readers,
                                &mut src,
                                &mut buf_vecino,
                                w,
                                h,
                            )?;
                            estabilizar(&mut buf_vecino, saliente, mezcla.corte - 1, &mut croma);
                            let fa = a_lineal(&buf_vecino);
                            cuadro_en_timeline(
                                p,
                                entrante,
                                mezcla.corte,
                                retimes.get(&entrante.start).map(|r| &r.ramp),
                                &mut readers,
                                &mut src,
                                &mut buf_vecino,
                                w,
                                h,
                            )?;
                            estabilizar(&mut buf_vecino, entrante, mezcla.corte, &mut croma);
                            let fb = a_lineal(&buf_vecino);
                            flujo_transicion.estimate(clave, &fa, &fb, w, h, &|| false)?;
                        }
                    }
                    // Slit/Echo: vecinos reales clampados al segmento,
                    // misma mezcla por columna/peso que el puente.
                    if matches!(
                        mezcla.spec.kind,
                        dissolve::Kind::Slit | dissolve::Kind::Echo
                    ) {
                        let e = mezcla.spec.progress(mezcla.indice);
                        let taps = u64::from(mezcla.spec.requirements().neighbors[0]);
                        if mezcla.spec.kind == dissolve::Kind::Slit {
                            for lado in 0..2 {
                                let (seg_lado, destino) = if lado == 0 {
                                    (saliente, &mut a)
                                } else {
                                    (entrante, &mut b)
                                };
                                for k in 1..=taps {
                                    let at = if lado == 1 {
                                        (t + k).min(seg_lado.start + seg_lado.frames - 1)
                                    } else {
                                        t.saturating_sub(k).max(seg_lado.start)
                                    };
                                    cuadro_en_timeline(
                                        p,
                                        seg_lado,
                                        at,
                                        retimes.get(&seg_lado.start).map(|r| &r.ramp),
                                        &mut readers,
                                        &mut src,
                                        &mut buf_vecino,
                                        w,
                                        h,
                                    )?;
                                    estabilizar(&mut buf_vecino, seg_lado, at, &mut croma);
                                    let vecino = a_lineal(&buf_vecino);
                                    for x in 0..w {
                                        let mut u = (x as f32 + 0.5) / w as f32;
                                        if mezcla.spec.mirror ^ mezcla.spec.reverse {
                                            u = 1. - u;
                                        }
                                        let delay =
                                            (u - e).abs() * taps as f32 * mezcla.spec.power as f32
                                                / 1000.
                                                * (std::f32::consts::PI * e).sin();
                                        let peso = (delay - (k - 1) as f32).clamp(0., 1.);
                                        if peso > 0. {
                                            for j in (x..w * h).step_by(w) {
                                                destino[j] = destino[j].mix(vecino[j], peso);
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            let mut suma = 1.;
                            for k in 1..=taps {
                                let at = t.saturating_sub(k).max(saliente.start);
                                cuadro_en_timeline(
                                    p,
                                    saliente,
                                    at,
                                    retimes.get(&saliente.start).map(|r| &r.ramp),
                                    &mut readers,
                                    &mut src,
                                    &mut buf_vecino,
                                    w,
                                    h,
                                )?;
                                estabilizar(&mut buf_vecino, saliente, at, &mut croma);
                                let vecino = a_lineal(&buf_vecino);
                                let peso = (0.35 + mezcla.spec.power as f32 * 0.0006)
                                    .powi(k as i32)
                                    * (std::f32::consts::PI * e).sin();
                                suma += peso;
                                for (px, q) in a.iter_mut().zip(&vecino) {
                                    *px = px.mix(*q, peso / suma);
                                }
                            }
                        }
                    }
                    let mut mezcla_px = vec![compositor::Pixel::default(); w * h];
                    if mezcla.spec.kind == dissolve::Kind::Morphing {
                        let morph = mezcla.morph.as_deref().ok_or(
                            "abstención de motor: morphing sin malla aprobada",
                        )?;
                        let progreso = if mezcla.spec.duration > 1 {
                            mezcla.indice as f32 / (mezcla.spec.duration - 1) as f32
                        } else {
                            1.
                        };
                        let (saliente, entrante, progreso) = if mezcla.spec.reverse {
                            (&b, &a, 1. - progreso)
                        } else {
                            (&a, &b, progreso)
                        };
                        douno_linear_render::morphing::componer_morph(
                            morph,
                            progreso,
                            w,
                            h,
                            saliente,
                            entrante,
                            &mut mezcla_px,
                            &|| false,
                        )?;
                    } else {
                        dissolve::compose(
                            mezcla.spec,
                            mezcla.indice,
                            w,
                            h,
                            &a,
                            &b,
                            &mut mezcla_px,
                            &mut campos_transicion,
                            &|| false,
                        )?;
                    }
                    if mezcla.spec.kind == dissolve::Kind::Flow {
                        flujo_transicion.warp(
                            &a,
                            &b,
                            w,
                            h,
                            mezcla.spec.progress(mezcla.indice),
                            &mut mezcla_px,
                            &|| false,
                        )?;
                    }
                    let rgb: Vec<[f32; 3]> = mezcla_px.iter().map(|px| px.rgb).collect();
                    lineal_a_yuv(&rgb, &mut dst, w, h, &mut croma);
                }
            } else if let Some(mezcla) = plan_fundido.get(&t) {
                debug_assert!(mezcla.seg_saliente == si || mezcla.seg_entrante == si);
                cuadro_segmento(
                    p,
                    &segments[mezcla.seg_saliente],
                    mezcla.cuadro_saliente,
                    retimes
                        .get(&segments[mezcla.seg_saliente].start)
                        .map(|r| &r.ramp),
                    &mut readers,
                    &mut src,
                    &mut buf_saliente,
                    w,
                    h,
                )?;
                cuadro_segmento(
                    p,
                    &segments[mezcla.seg_entrante],
                    mezcla.cuadro_entrante,
                    retimes
                        .get(&segments[mezcla.seg_entrante].start)
                        .map(|r| &r.ramp),
                    &mut readers,
                    &mut src,
                    &mut buf_entrante,
                    w,
                    h,
                )?;
                estabilizar(
                    &mut buf_saliente,
                    &segments[mezcla.seg_saliente],
                    t,
                    &mut croma,
                );
                estabilizar(
                    &mut buf_entrante,
                    &segments[mezcla.seg_entrante],
                    t,
                    &mut croma,
                );
                mezclar_cuadros(
                    &buf_saliente,
                    &buf_entrante,
                    mezcla.j,
                    opciones.fundido_cruzado_cuadros,
                    &mut dst,
                );
            } else {
                cuadro_segmento(
                    p,
                    seg,
                    i,
                    retimes.get(&seg.start).map(|r| &r.ramp),
                    &mut readers,
                    &mut src,
                    &mut dst,
                    w,
                    h,
                )?;
                estabilizar(&mut dst, seg, t, &mut croma);
            }
            // Orden declarado: segmento/estabilización/transición
            // → VFX
            // (keying/máscara sobre negro) → color → motion
            // (blend, sin grade) → título quemado.
            if !opciones.efectos.is_empty() {
                aplicar_efectos(&mut dst, w, h, t, &opciones.efectos, &mut croma)?;
            }
            if !opciones.fx_clip.is_empty() {
                let segundos =
                    t as f32 * p.profile.fps.den as f32 / p.profile.fps.num.max(1) as f32;
                aplicar_fx_clip(
                    &mut dst,
                    w,
                    h,
                    t,
                    segundos,
                    &opciones.fx_clip,
                    &mut scratch_fx,
                    &mut croma,
                )?;
            }
            for (grafo, salida, serie) in &opciones.grafos_vfx {
                let opacidad = serie
                    .as_ref()
                    .and_then(|s| s.get(t as usize).copied())
                    .unwrap_or(1.0)
                    .clamp(0.0, 1.0);
                aplicar_grafo_vfx(&mut dst, w, h, grafo, salida, opacidad, &mut croma)?;
            }
            if let Some((lut, _)) = &lut {
                aplicar_lut(&mut dst, w, h, lut, &mut croma);
            }
            if !opciones.balances_tramo.is_empty() {
                aplicar_balances_tramo(&mut dst, w, h, t, &opciones.balances_tramo, &mut croma);
                if descripcion_color.is_none() {
                    descripcion_color = Some(format!(
                        "color por tramo: {} balance(s) diagonal(es) journalado(s)",
                        opciones.balances_tramo.len()
                    ));
                }
            }
            if !opciones.matrices_tramo.is_empty() {
                aplicar_matrices_tramo(&mut dst, w, h, t, &opciones.matrices_tramo, &mut croma);
                if descripcion_color.is_none() {
                    descripcion_color = Some(format!(
                        "temperatura/tint Bradford por tramo: {} matriz(ces) 3x3 journalada(s)",
                        opciones.matrices_tramo.len()
                    ));
                }
            }
            if !opciones.capas_color.is_empty()
                && aplicar_capas_color(&mut dst, w, h, t, &opciones.capas_color, &mut croma)
                && descripcion_color.is_none()
            {
                descripcion_color = Some(format!(
                    "capas de color del editor: {} capa(s) en su tramo, pila en luz lineal",
                    opciones.capas_color.len()
                ));
            }
            if !opciones.grafos_color.is_empty() {
                let descripcion = aplicar_grafos_color(&mut dst, w, h, &opciones.grafos_color)?;
                if descripcion_color.is_none() {
                    descripcion_color = Some(descripcion);
                }
            }
            if let Some(canal) = &opciones.canal_paralelo {
                if canal.punto == douno_nucleos::ir_creativa::PuntoCanal::AntesComposicion {
                    aplicar_canal_paralelo(&mut dst, w, h, canal, &mut croma);
                }
            }
            if let Some(escena) = &escena_motion {
                aplicar_motion(&mut dst, w, h, t, escena, &mut croma);
            }
            if !opciones.escenas3d.is_empty() {
                aplicar_escenas3d(&mut dst, w, h, t, &opciones.escenas3d, &mut croma)?;
            }
            aplicar_etapas_finales(&mut dst, w, h, t, opciones, &plugins_compilados,
                &mut estado_pipeline, &mut validacion_pipeline, &mut informe_pipeline,
                &mut informes_wasm, &mut informes_splats, &mut informes_espaciales, &mut croma)?;
            if let Some(canal) = &opciones.canal_paralelo {
                if canal.punto == douno_nucleos::ir_creativa::PuntoCanal::TrasComposicion {
                    aplicar_canal_paralelo(&mut dst, w, h, canal, &mut croma);
                }
            }
            // Opacidad motion y grano VFX consumidos de params,
            // tras color/motion/3D y antes de títulos (el título
            // no se atenúa con la opacidad del clip).
            if !opciones.opacidad.es_defecto() {
                aplicar_opacidad(&mut dst, w, h, opciones.opacidad.en(t));
            }
            for grano in &opciones.grano {
                if grano.inicio <= t && t < grano.fin && grano.cantidad > 0.0 {
                    aplicar_grano(&mut dst, w, h, t, *grano);
                }
            }
            if !titulos.is_empty() {
                let muestra = p.profile.samples_at(t);
                for titulo in &titulos {
                    if titulo.inicio <= muestra && muestra < titulo.fin {
                        quemar_titulo(&mut dst, w, h, titulo);
                    }
                }
            }
            f.write_all(b"FRAME\n")?;
            if opciones.perfil_salida.es_extendido() {
                native::expandir_desde_canonico(
                    opciones.perfil_salida,
                    w,
                    h,
                    &dst,
                    &mut expandido,
                )?;
                f.write_all(&expandido)?;
            } else {
                f.write_all(&dst)?;
            }
        }
    }
    f.flush()?;
    if let Some(c) = &opciones.control { c.avanzar(end); c.fijar_etapa("audio"); }
    Ok(())
    })();
    if let Some(hilo) = hilo_audio {
        let resultado_audio = hilo
            .join()
            .map_err(|_| -> Box<dyn std::error::Error + Send + Sync> {
                "hilo de audio de la entrega entró en pánico".into()
            })?;
        resultado_video?;
        resultado_audio?;
    } else {
        resultado_video?;
        // Audio en flujo por bloques: la salida no se materializa
        // entera (ver `Mezclador` para el límite restante).
        let (mut musica, mut voces, audio_pcm, mut a) = estado_audio.take().unwrap();
        if let Some(pcm) = &audio_pcm {
            native::write_wav(&mut a, pcm, samples)?;
        } else if voces.is_empty() {
            escribir_musica_wav_con(&mut a, &mut musica, samples, BLOQUE_MEZCLA, &opciones.mezcla)?;
        } else {
            escribir_mezcla_wav_con(&mut a, &mut musica, &mut voces, samples, BLOQUE_MEZCLA, &opciones.mezcla)?;
        }
        a.flush()?;
    }
    // Recibo final con la admisión por cuadro/tile ya ejecutada.
    let recibo_plan = plan_produccion.recibo();
    ejecucion_transversal.push_str(&format!(
        "; admisión por tiles: {} cuadros, {} tiles admitidos, {} servidos, \
         {} rechazadas{}; adaptador: {}; SIMD {:?} (p95 {:?} ms)",
        recibo_plan.cuadros_admitidos,
        recibo_plan.tiles_admitidos,
        recibo_plan.tiles_servidos,
        recibo_plan.cola_rechazadas,
        rechazo_cuadro
            .as_ref()
            .map_or(String::new(), |m| format!("; secuencial declarado desde {m}")),
        recibo_plan.adaptador_gpu,
        recibo_plan.simd_elegida,
        recibo_plan.simd_p95_ms,
    ));
    println!("Native audio sidecar: {}", audio.display());
    for (formato, path) in formatos.iter().zip(&sidecars) {
        let mut s = BufWriter::new(OpenOptions::new().write(true).create_new(true).open(path)?);
        s.write_all(escribir_subtitulos(&opciones.subtitulos, *formato).as_bytes())?;
        s.flush()?;
        println!("Native subtitle sidecar: {}", path.display());
    }
    Ok(InformeNativo {
        cuadros: end,
        muestras: samples,
        color: match (lut.map(|(_, descripcion)| descripcion), descripcion_color) {
            (Some(a), Some(b)) => Some(format!("{a}; {b}")),
            (a, b) => a.or(b),
        },
        sidecars_subtitulos: sidecars,
        transiciones,
        estabilizaciones: opciones.estabilizaciones.len(),
        titulos_quemados: titulos.len(),
        loudness: informe_loudness,
        capas_motion: opciones.capas_motion.len(),
        efectos_vfx: opciones.efectos.len() + opciones.fx_clip.len(),
        retimes: descripcion_retimes,
        limpieza: etapas_limpieza,
        escenas3d: opciones.escenas3d.len(),
        canales_audio: if opciones.canales_salida == 6 { 6 } else { 2 },
        mezcla51: if opciones.canales_salida == 6 {
            Some(if mezcla51_real {
                "mezcla 5.1 de buses real (surround/centro/lfe por fuente y bus, monitor Lo/Ro disponible)".into()
            } else {
                "upmix 5.1 declarado de la mezcla estéreo final (sin colocación de buses pedida)".into()
            })
        } else { None },
        nodos_vfx: opciones.grafos_vfx.iter().map(|(g, _, _)| g.nodos.len()).sum(),
        canal_paralelo: opciones.canal_paralelo.is_some(),
        ir_digest: opciones.ir_digest.clone(),
        pipeline_color: informe_pipeline,
        plugins_wasm: informes_wasm,
        capas_splats: informes_splats,
        composiciones: informes_espaciales,
        subtitulos_quemados: if opciones.subtitulos_quemados {
            opciones.subtitulos.len()
        } else {
            0
        },
        perfil_salida: opciones.perfil_salida.nombre(),
        planificador: recibo_plan,
        ejecucion_transversal,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn etapas_finales_pipeline_wasm_splats_en_entrega() {
        let (w, h) = (32usize, 16usize);
        let mut frame = vec![128u8; w * h * 3 / 2];
        frame[..w * h].fill(200);
        let original = frame.clone();
        let opciones = OpcionesNativas {
            pipeline_color: Some(douno_linear_render::pipeline_color::PipelineColorRender {
                trim: Some(douno_linear_render::pipeline_color::TrimConfig::default()),
                precision: Some("fp16".into()),
                ..Default::default()
            }),
            plugins_wasm: vec![douno_linear_render::capas_secuencia::CapaPluginWasm {
                start: 0, end: 60, nombre: "inversor".into(),
                modulo_hex: douno_linear_render::capas_secuencia::codificar_hex(
                    &douno_estabilidad::wasm_plugin::modulo_inversor_ejemplo()),
                fuel_por_byte: 64,
            }],
            capas_splats: vec![douno_linear_render::capas_secuencia::CapaSplats {
                start: 0, end: 60, opacidad: 1.0,
                splats: vec![douno_linear_render::capas_secuencia::SplatDatos {
                    posicion: [0.0, 0.0, 0.0],
                    covarianza: [0.04, 0.0, 0.0, 0.04, 0.0, 0.01],
                    color: [1.0, 0.2, 0.1], opacidad: 0.95,
                }],
                orbita_grados: [-40.0, 40.0],
                inclinacion_grados: [0.0, 10.0],
                distancia: [2.2, 1.8],
            }],
            composiciones: vec![{
                use douno_linear_render::espacial_fase4::*;
                let mut escena = Scene::default();
                escena.objects.push(Object::new("cubo", prim_box([1.4, 1.4, 1.4])));
                escena.lights.push(Light::Directional {
                    dir: V3::new(-0.5, -1.0, -0.4), color: [1.0, 0.95, 0.9],
                    intensity: 2.2, shadow: true,
                });
                ComposicionEspacial { nombre: "espacial".into(), inicio: 0, fin: 60,
                    opacidad: 0.85, escena, intent: None, memoria: None }
            }],
            ..Default::default()
        };
        validar_etapas_finales(&opciones, 60).unwrap();
        let plugins: Vec<_> = opciones.plugins_wasm.iter().map(|c| c.cargar().unwrap()).collect();
        let mut estado = douno_color::reduccion_ruido::EstadoTemporal::new();
        let mut validacion = None;
        let mut informe_pipeline = None;
        let mut informes_wasm = Vec::new();
        let mut informes_splats = Vec::new();
        let mut informes_espaciales = Vec::new();
        let mut croma = Vec::new();
        aplicar_etapas_finales(&mut frame, w, h, 30, &opciones, &plugins, &mut estado,
            &mut validacion, &mut informe_pipeline, &mut informes_wasm,
            &mut informes_splats, &mut informes_espaciales, &mut croma).unwrap();
        assert_eq!(informes_espaciales.len(), 1);
        assert!(informes_espaciales[0].triangulos > 0 && informes_espaciales[0].hash != 0);
        assert_ne!(frame, original);
        assert!(informe_pipeline.unwrap().trim.is_some());
        assert_eq!(informes_wasm.len(), 1);
        assert_eq!(informes_splats.len(), 1);
        assert!(informes_splats[0].orbita_grados.abs() < 5.0);
        let mut malas = opciones.clone();
        malas.plugins_wasm[0].modulo_hex = "00ff".into();
        assert!(validar_etapas_finales(&malas, 60).is_err());
    }

    #[test]
    fn scale_identity() {
        let x = vec![16, 20, 30, 40, 110, 140];
        let mut y = vec![0; 6];
        scale(&x, &mut y, 2, 2, 2, 2);
        assert_eq!(x, y);
    }

    #[test]
    fn letterbox() {
        let x = vec![200; 8 * 2 * 3 / 2];
        let mut y = vec![0; 8 * 8 * 3 / 2];
        scale(&x, &mut y, 8, 2, 8, 8);
        assert!(y[..16].iter().all(|&v| v == 16));
        assert!(y[24..40].iter().all(|&v| v == 200));
    }

    fn constante(canales: u16, valor: i16, muestras: usize) -> Pcm {
        Pcm {
            channels: canales,
            data: vec![valor; muestras * canales as usize],
        }
    }

    fn rms(pcm: &Pcm, desde: usize, hasta: usize) -> f64 {
        let mut suma = 0.0;
        let mut n = 0usize;
        for i in desde..hasta {
            for c in 0..2 {
                let v = f64::from(pcm.data[i * 2 + c]) / 32768.0;
                suma += v * v;
                n += 1;
            }
        }
        (suma / n as f64).sqrt()
    }

    #[test]
    fn mezcla_sin_voz_es_musica_por_09() {
        let mut musica = FuenteAudio::from(constante(2, 16384, 4800)); // 0,5
        let mezcla = mezclar(&mut musica, &mut [], 4800).unwrap();
        assert_eq!(mezcla.channels, 2);
        assert!(mezcla.data.iter().all(|&v| (v - 14746).abs() <= 1));
    }

    #[test]
    fn ducking_baja_la_musica_bajo_la_voz_y_se_recupera() {
        // Música constante 0,5; voz constante 0,5 entre 0,5 s y 1,5 s.
        let total = 144_000;
        let mut musica = FuenteAudio::from(constante(2, 16384, total));
        let voz = Voz {
            inicio_cuadro: 0,
            inicio: 24_000,
            fuente: 0,
            duracion: 48_000,
            audio: constante(1, 16384, 48_000).into(),
            ganancia: 1.0,
            pan: 0.0,
        surround: -1.0, centro: 0.0, lfe: 0.0,
        };
        let mezcla = mezclar(&mut musica, &mut [voz], total).unwrap();
        let antes = rms(&mezcla, 12_000, 23_000);
        let durante = rms(&mezcla, 60_000, 71_000);
        let despues = rms(&mezcla, 132_000, 143_000);
        // Antes: solo música ×0,9 = 0,45.
        assert!((antes - 0.45).abs() < 0.01, "antes={antes}");
        // Durante: voz 0,5 + música atenuada. Objetivo del
        // compresor: (0,025 + 0,475/8)/0,5 = 0,169 → música
        // 0,45·0,169 ≈ 0,076; total ≈ 0,576, muy por debajo de la
        // suma sin ducking (0,95).
        assert!((0.54..0.62).contains(&durante), "durante={durante}");
        // Release 250 ms: 1,25 s después (5τ) recuperada.
        assert!(despues > 0.42, "despues={despues}");
    }

    #[test]
    fn limitador_garantiza_techo_095() {
        // Voz + música a fondo: la suma cruda llega a ~1,9.
        let total = 48_000;
        let mut musica = FuenteAudio::from(constante(2, 32767, total));
        let voz = Voz {
            inicio_cuadro: 0,
            inicio: 0,
            fuente: 0,
            duracion: total,
            audio: constante(2, 32767, total).into(),
            ganancia: 1.0,
            pan: 0.0,
        surround: -1.0, centro: 0.0, lfe: 0.0,
        };
        let mezcla = mezclar(&mut musica, &mut [voz], total).unwrap();
        let pico = mezcla.data.iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!(pico <= (0.95 * 32767.0) as u16 + 1, "pico={pico}");
    }

    /// Banco de escala de la mezcla: mismo total (10 s) con 1 voz
    /// larga frente a 64 voces secuenciales sin solape (diálogo
    /// típico). Gate numérica: el coste no debe crecer con el número
    /// de voces inactivas; ratio < 2,5 (antes del barrido de voces
    /// activas era O(muestras × voces)). Ignorada por cara en debug;
    /// ejecutar aparte: `cargo test -p douno-export mezcla_escala -- --ignored --nocapture`.
    #[test]
    #[ignore = "banco de escala: ejecutar aparte con --ignored"]
    fn mezcla_escala_voces() {
        use std::time::Instant;
        let total = 480_000usize; // 10 s
        let mut musica = FuenteAudio::from(constante(2, 8192, total));
        let mut una = vec![Voz {
            inicio_cuadro: 0,
            inicio: 0,
            fuente: 0,
            duracion: total,
            audio: constante(1, 16384, total).into(),
            ganancia: 1.0,
            pan: 0.0,
        surround: -1.0, centro: 0.0, lfe: 0.0,
        }];
        let mut muchas: Vec<Voz> = (0..64)
            .map(|i| Voz {
                inicio_cuadro: 0,
                inicio: i * (total / 64),
                fuente: 0,
                duracion: total / 64,
                audio: constante(1, 16384, total / 64).into(),
                ganancia: 1.0,
                pan: 0.0,
            surround: -1.0, centro: 0.0, lfe: 0.0,
            })
            .collect();
        let mut medir = |voces: &mut [Voz]| {
            let mut mejor = f64::INFINITY;
            let mut salida = Vec::new();
            for _ in 0..3 {
                let inicio = Instant::now();
                salida = mezclar(&mut musica, voces, total).unwrap().data;
                mejor = mejor.min(inicio.elapsed().as_secs_f64() * 1000.0);
            }
            (mejor, salida)
        };
        let (ms_una, salida_una) = medir(&mut una);
        let (ms_muchas, salida_muchas) = medir(&mut muchas);
        println!(
            "mezcla 10 s: 1 voz {ms_una:.2} ms, 64 voces secuenciales {ms_muchas:.2} ms, ratio {:.2}",
            ms_muchas / ms_una
        );
        // Misma señal de voz en ambos casos: salida idéntica muestra
        // a muestra (la equivalencia que el barrido debe preservar).
        assert_eq!(salida_una, salida_muchas);
        assert!(
            ms_muchas / ms_una < 2.5,
            "ratio {:.2} >= 2,5: el coste crece con voces inactivas",
            ms_muchas / ms_una
        );
    }

    #[test]
    fn colocacion_relleno_y_recorte() {
        // Voz mono corta colocada con offset de fuente; fuera de su
        // ventana solo suena la música (silencio) → salida cero.
        let total = 4800;
        let mut musica = FuenteAudio::from(constante(2, 0, total));
        let voz = Voz {
            inicio_cuadro: 0,
            inicio: 1000,
            fuente: 500,
            duracion: 2000,
            audio: constante(1, 16384, 1000).into(), // fuente más corta que la duración
            ganancia: 1.0,
            pan: 0.0,
        surround: -1.0, centro: 0.0, lfe: 0.0,
        };
        let mezcla = mezclar(&mut musica, &mut [voz], total).unwrap();
        assert!(mezcla.data[..2000].iter().all(|&v| v == 0));
        // Mono duplicado a estéreo, valor 0,5 exacto.
        assert_eq!(mezcla.data[2000], 16384);
        assert_eq!(mezcla.data[2001], 16384);
        // La fuente se agota en 1000+500: relleno de silencio.
        assert!(mezcla.data[3000..].iter().all(|&v| v == 0));
    }

    /// Señal determinista pseudoaleatoria acotada a ±amplitud.
    fn senal(muestras: usize, canales: u16, amplitud: i32, semilla: u32) -> Pcm {
        let mut estado = semilla;
        let data = (0..muestras * canales as usize)
            .map(|_| {
                estado = estado.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (((estado >> 9) % (2 * amplitud as u32 + 1)) as i32 - amplitud) as i16
            })
            .collect();
        Pcm {
            channels: canales,
            data,
        }
    }

    #[test]
    fn mezcla_en_flujo_identica_por_bloques_y_en_wav() {
        // Voces solapadas y desordenadas por inicio (el barrido de
        // activas debe conservar el orden de suma), mono y estéreo,
        // con offset de fuente y duración mayor que la fuente
        // (relleno). Amplitudes altas: ducking y limitador activos
        // a la vez, y su estado cruza cada frontera de bloque.
        let total = 20_011usize; // no múltiplo de ningún bloque
        let mut musica = FuenteAudio::from(senal(total, 2, 20_000, 7));
        let mut voces = vec![
            Voz {
                inicio_cuadro: 0,
                inicio: 9_000,
                fuente: 300,
                duracion: 9_500,
                audio: senal(8_000, 2, 26_000, 11).into(),
                ganancia: 1.0,
                pan: 0.0,
            surround: -1.0, centro: 0.0, lfe: 0.0,
            },
            Voz {
                inicio_cuadro: 0,
                inicio: 1_234,
                fuente: 0,
                duracion: 12_000,
                audio: senal(12_000, 1, 26_000, 13).into(),
                ganancia: 1.0,
                pan: 0.0,
            surround: -1.0, centro: 0.0, lfe: 0.0,
            },
            Voz {
                inicio_cuadro: 0,
                inicio: 5_000,
                fuente: 999,
                duracion: 4_000,
                audio: senal(2_000, 1, 30_000, 17).into(),
                ganancia: 1.0,
                pan: 0.0,
            surround: -1.0, centro: 0.0, lfe: 0.0,
            },
            Voz {
                inicio_cuadro: 0,
                inicio: 19_500,
                fuente: 0,
                duracion: 2_000,
                audio: senal(2_000, 2, 26_000, 19).into(),
                ganancia: 1.0,
                pan: 0.0,
            surround: -1.0, centro: 0.0, lfe: 0.0,
            },
        ];
        let referencia = mezclar(&mut musica, &mut voces, total).unwrap();
        // El limitador realmente mordió (techo 0,95 ≈ 31129) y la
        // mezcla no es trivial.
        let pico = referencia
            .data
            .iter()
            .map(|v| v.unsigned_abs())
            .max()
            .unwrap();
        assert!((30_000..=31_130).contains(&pico), "pico={pico}");
        let mut wav_referencia = Vec::new();
        native::write_wav(&mut wav_referencia, &referencia, total).unwrap();

        for bloque in [1usize, 3, 7, 1_024, 4_096, total, total + 5_000] {
            // Bloque a bloque con el mezclador con estado.
            let mut mezclador = Mezclador::nuevo(&voces);
            let mut salida = Vec::new();
            let mut trozo = Vec::new();
            let mut restantes = total;
            while restantes > 0 {
                let n = restantes.min(bloque);
                trozo.clear();
                mezclador
                    .procesar(&mut musica, &mut voces, n, &mut trozo)
                    .unwrap();
                assert_eq!(trozo.len(), n * 2, "bloque={bloque}");
                salida.extend_from_slice(&trozo);
                restantes -= n;
            }
            assert_eq!(salida, referencia.data, "bloque={bloque}");
            // Y el WAV en flujo, byte a byte contra write_wav.
            let mut wav = Vec::new();
            escribir_mezcla_wav(&mut wav, &mut musica, &mut voces, total, bloque).unwrap();
            assert_eq!(wav, wav_referencia, "wav bloque={bloque}");
        }
        assert!(escribir_mezcla_wav(&mut Vec::new(), &mut musica, &mut voces, total, 0).is_err());

        // Sin voces: música mono corta rellenada y estéreo
        // recortada, idénticas a write_wav por bloques impares.
        for (musica_pcm, total) in [
            (senal(1_000, 1, 20_000, 23), 2_501usize),
            (senal(3_000, 2, 20_000, 29), 1_999),
        ] {
            let mut esperado = Vec::new();
            native::write_wav(&mut esperado, &musica_pcm, total).unwrap();
            let mut wav = Vec::new();
            let mut musica = FuenteAudio::from(musica_pcm);
            escribir_musica_wav(&mut wav, &mut musica, total, 7).unwrap();
            assert_eq!(wav, esperado);
        }
    }

    fn lut_identidad(n: usize) -> Lut3d {
        let mut data = Vec::new();
        for b in 0..n {
            for g in 0..n {
                for r in 0..n {
                    data.push([
                        r as f32 / (n - 1) as f32,
                        g as f32 / (n - 1) as f32,
                        b as f32 / (n - 1) as f32,
                    ]);
                }
            }
        }
        Lut3d {
            size: n,
            min: [0.0; 3],
            max: [1.0; 3],
            data,
        }
    }

    /// Cuadro 64×36 derivado de un gradiente RGB en gama (fuera de
    /// gama el cubo recorta al dominio, como lut3d: eso no es error
    /// de ida y vuelta, es la semántica de la LUT).
    fn cuadro() -> Vec<u8> {
        let (w, h) = (64usize, 36usize);
        let mut f = vec![0u8; w * h * 3 / 2];
        let mut croma = vec![0.0f32; w * h / 4 * 2];
        for y in 0..h {
            for x in 0..w {
                let (r, g, b) = (x as f32 / (w - 1) as f32, y as f32 / (h - 1) as f32, 0.5);
                let yl = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                f[y * w + x] = (16.0 + 219.0 * yl).round() as u8;
                let ci = (y / 2) * (w / 2) + x / 2;
                croma[ci * 2] += (b - yl) / 1.8556;
                croma[ci * 2 + 1] += (r - yl) / 1.5748;
            }
        }
        for ci in 0..w * h / 4 {
            f[w * h + ci] = (128.0 + 224.0 * croma[ci * 2] / 4.0).round() as u8;
            f[w * h + w * h / 4 + ci] = (128.0 + 224.0 * croma[ci * 2 + 1] / 4.0).round() as u8;
        }
        f
    }

    #[test]
    fn lut_identidad_ida_y_vuelta_casi_exacta() {
        let original = cuadro();
        let mut f = original.clone();
        let mut croma = Vec::new();
        aplicar_lut(&mut f, 64, 36, &lut_identidad(33), &mut croma);
        let mae = f
            .iter()
            .zip(&original)
            .map(|(a, b)| f64::from(a.abs_diff(*b)))
            .sum::<f64>()
            / f.len() as f64;
        let max = f
            .iter()
            .zip(&original)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        println!("LUT identidad 709: MAE={mae:.4}/255 máx={max}");
        assert!(mae < 0.6, "MAE={mae}");
        assert!(max <= 2, "máx={max}");
    }

    #[test]
    fn lut_intercambio_rb_contra_referencia_matematica() {
        // Cubo 2³ que intercambia R↔B: gris neutro no cambia; un
        // píxel con croma conocido debe dar el YUV709 analítico.
        let mut data = Vec::new();
        for b in 0..2 {
            for g in 0..2 {
                for r in 0..2 {
                    data.push([b as f32, g as f32, r as f32]);
                }
            }
        }
        let lut = Lut3d {
            size: 2,
            min: [0.0; 3],
            max: [1.0; 3],
            data,
        };
        // 4×2: Y=100, U=90, V=180 en todo el cuadro.
        let mut f = vec![0u8; 4 * 2 * 3 / 2];
        f[..8].fill(100);
        f[8] = 90;
        f[9] = 90;
        f[10] = 180;
        f[11] = 180;
        let mut croma = Vec::new();
        aplicar_lut(&mut f, 4, 2, &lut, &mut croma);
        // Referencia: Y'=(100-16)/219, Cb=(90-128)/224, Cr=(180-128)/224
        let y = 84.0f32 / 219.0;
        let cb = -38.0f32 / 224.0;
        let cr = 52.0f32 / 224.0;
        let (r, g, b) = (
            y + 1.5748 * cr,
            y - 0.1873 * cb - 0.4681 * cr,
            y + 1.8556 * cb,
        );
        let (r2, g2, b2) = (b, g, r); // intercambio
        let yl = 0.2126 * r2 + 0.7152 * g2 + 0.0722 * b2;
        let esperado_y = (16.0 + 219.0 * yl).round() as i32;
        let esperado_u = (128.0 + 224.0 * (b2 - yl) / 1.8556).round() as i32;
        let esperado_v = (128.0 + 224.0 * (r2 - yl) / 1.5748).round() as i32;
        assert!(
            (i32::from(f[0]) - esperado_y).abs() <= 1,
            "{} vs {esperado_y}",
            f[0]
        );
        assert!(
            (i32::from(f[8]) - esperado_u).abs() <= 1,
            "{} vs {esperado_u}",
            f[8]
        );
        assert!(
            (i32::from(f[10]) - esperado_v).abs() <= 1,
            "{} vs {esperado_v}",
            f[10]
        );
    }

    #[test]
    fn balance_por_tramo_solo_en_su_ventana() {
        // Gris neutro Y=128, croma neutro: ganancia roja 2x en
        // cuadros 10..20 tiñe solo dentro de la ventana.
        let (w, h) = (16, 16);
        let base = {
            let mut f = vec![128u8; w * h * 3 / 2];
            f[w * h..].fill(128);
            f
        };
        let tramos = [BalanceTramo {
            inicio: 10,
            fin: 20,
            ganancias: [2.0, 1.0, 1.0],
        }];
        let mut croma = Vec::new();
        let mut fuera = base.clone();
        aplicar_balances_tramo(&mut fuera, w, h, 5, &tramos, &mut croma);
        assert_eq!(fuera, base, "fuera del tramo no se toca");
        let mut dentro = base.clone();
        aplicar_balances_tramo(&mut dentro, w, h, 15, &tramos, &mut croma);
        assert_ne!(dentro, base);
        assert!(dentro[w * h + w * h / 4] > 128, "Cr sube con ganancia roja");
    }

    #[test]
    fn composicion_grade_mas_lut_contra_serie() {
        let grade = PreviewGrade {
            grade: douno_color::Grade {
                exposure_ev: 0.5,
                saturation: 1.3,
                ..Default::default()
            },
            ..Default::default()
        };
        // LUT creativa cálida 17³: R×1,1, B×0,9 con clamp.
        let n = 17usize;
        let mut texto = format!("LUT_3D_SIZE {n}\n");
        for b in 0..n {
            for g in 0..n {
                for r in 0..n {
                    texto.push_str(&format!(
                        "{:.6} {:.6} {:.6}\n",
                        (r as f32 / 16.0 * 1.1).min(1.0),
                        g as f32 / 16.0,
                        b as f32 / 16.0 * 0.9
                    ));
                }
            }
        }
        let dir = std::env::temp_dir().join(format!("edit-lut-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("calida.cube");
        std::fs::write(&path, &texto).unwrap();
        let opciones = OpcionesNativas {
            grade: Some(grade.clone()),
            lut_cube: Some(path),
            ..Default::default()
        };
        let (compuesta, descripcion) = lut_compuesta(&opciones).unwrap().unwrap();
        assert!(descripcion.contains("compuestas"), "{descripcion}");
        // Serie: grade horneado y creativa por separado.
        let g = Lut3d::parse(&douno_color::advanced::grade_cube(&grade, 33).unwrap()).unwrap();
        let c = Lut3d::parse(&texto).unwrap();
        let mut max = 0.0f32;
        let mut suma = 0.0f64;
        let mut cuenta = 0usize;
        for ri in 0..=8 {
            for gi in 0..=8 {
                for bi in 0..=8 {
                    let x = [ri as f32 / 8.0, gi as f32 / 8.0, bi as f32 / 8.0];
                    let serie = c.sample(g.sample(x));
                    let comp = compuesta.sample(x);
                    for i in 0..3 {
                        max = max.max((serie[i] - comp[i]).abs());
                        suma += f64::from((serie[i] - comp[i]).abs());
                        cuenta += 1;
                    }
                }
            }
        }
        let mae = suma / cuenta as f64;
        println!("composición vs serie: MAE={mae:.6} máx={max:.6} (0..1)");
        assert!(mae < 0.002 && max < 0.01, "MAE={mae} máx={max}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn abstenciones_de_color() {
        let invalido = PreviewGrade {
            grade: douno_color::Grade {
                exposure_ev: 99.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let opciones = OpcionesNativas {
            grade: Some(invalido),
            ..Default::default()
        };
        let err = lut_compuesta(&opciones).unwrap_err();
        assert!(err.to_string().contains("abstención de motor"), "{err}");
        let opciones = OpcionesNativas {
            lut_cube: Some(PathBuf::from("/no/existe.cube")),
            ..Default::default()
        };
        assert!(lut_compuesta(&opciones).is_err());
    }

    fn cues() -> Vec<CueNativo> {
        vec![
            CueNativo {
                inicio: 48_000,
                fin: 96_000,
                lineas: vec!["Hola <mundo> & compañía".into()],
            },
            CueNativo {
                inicio: 120_000,
                fin: 168_000,
                lineas: vec!["Segunda línea".into(), "con dos renglones".into()],
            },
        ]
    }

    #[test]
    fn sidecars_srt_vtt_ttml_y_reimporte_srt() {
        let cues = cues();
        let srt = escribir_subtitulos(&cues, FormatoSubtitulos::Srt);
        assert!(srt.contains("00:00:01,000 --> 00:00:02,000"), "{srt}");
        assert_eq!(parse_srt_cues(&srt).unwrap(), cues);
        let vtt = escribir_subtitulos(&cues, FormatoSubtitulos::Vtt);
        assert!(
            vtt.starts_with("WEBVTT\n\n00:00:01.000 --> 00:00:02.000"),
            "{vtt}"
        );
        assert!(vtt.contains("Hola &lt;mundo&gt; &amp; compañía"), "{vtt}");
        let ttml = escribir_subtitulos(&cues, FormatoSubtitulos::Ttml);
        assert!(
            ttml.contains("<p begin=\"00:00:01.000\" end=\"00:00:02.000\">"),
            "{ttml}"
        );
        assert!(
            ttml.contains("Segunda línea<br/>con dos renglones"),
            "{ttml}"
        );
    }

    #[test]
    fn abstenciones_de_cues() {
        let base = OpcionesNativas {
            subtitulos: cues(),
            ..Default::default()
        };
        // Válidos en 4 s; los tres formatos por defecto.
        assert_eq!(validar_cues(&base, 192_000).unwrap().len(), 3);
        // Fuera de la línea de tiempo.
        assert!(validar_cues(&base, 100_000).is_err());
        // No alineado al milisegundo.
        let mut mal = base.clone();
        mal.subtitulos[0].inicio += 1;
        let err = validar_cues(&mal, 192_000).unwrap_err();
        assert!(err.to_string().contains("milisegundo"), "{err}");
        // Solape.
        let mut mal = base.clone();
        mal.subtitulos[1].inicio = 90_000;
        assert!(validar_cues(&mal, 192_000).is_err());
        // Formatos sin cues.
        let mal = OpcionesNativas {
            formatos_subtitulos: vec![FormatoSubtitulos::Srt],
            ..Default::default()
        };
        assert!(validar_cues(&mal, 192_000).is_err());
        // «-->» solo invalida si se pide VTT.
        let mut flecha = base.clone();
        flecha.subtitulos[0].lineas = vec!["a --> b".into()];
        assert!(validar_cues(&flecha, 192_000).is_err());
        flecha.formatos_subtitulos = vec![FormatoSubtitulos::Srt];
        assert!(validar_cues(&flecha, 192_000).is_ok());
    }
    fn segmento(start: u64, frames: u64, con_clip: bool) -> douno_timeline::VideoSegment {
        douno_timeline::VideoSegment {
            start,
            frames,
            clip: con_clip.then(|| Clip {
                id: start + 1,
                asset_id: "a".into(),
                start_frame: start,
                frames,
                source_start: 0,
                locked: false,
            }),
        }
    }

    #[test]
    fn fundido_cuadro_medio_es_promedio_exacto() {
        // Saliente constante (Y=60,U=90,V=170), entrante
        // (Y=180,U=170,V=90), ventana N=9: el cuadro medio j=4 es
        // el promedio exacto (120,130,130); los extremos de la
        // ventana pesan 1/10 y 9/10 del entrante.
        let saliente = [60u8, 90, 170].repeat(100);
        let entrante = [180u8, 170, 90].repeat(100);
        let mut dst = vec![0u8; 300];
        mezclar_cuadros(&saliente, &entrante, 4, 9, &mut dst);
        assert!(
            dst.chunks(3).all(|c| c == [120, 130, 130]),
            "{:?}",
            &dst[..3]
        );
        mezclar_cuadros(&saliente, &entrante, 0, 9, &mut dst);
        assert_eq!(&dst[..3], &[72, 98, 162]); // 0,9·sal + 0,1·ent
        mezclar_cuadros(&saliente, &entrante, 8, 9, &mut dst);
        assert_eq!(&dst[..3], &[168, 162, 98]); // 0,1·sal + 0,9·ent
        // Monotonía de la rampa en Y.
        let mut anterior = 0u8;
        for j in 0..9 {
            mezclar_cuadros(&saliente, &entrante, j, 9, &mut dst);
            assert!(dst[0] > anterior, "j={j}");
            anterior = dst[0];
        }
    }

    #[test]
    fn fundido_plan_centrado_y_abstenciones() {
        let segmentos = vec![segmento(0, 30, true), segmento(30, 30, true)];
        let opciones = OpcionesNativas {
            fundido_cruzado_cuadros: 9,
            ..Default::default()
        };
        let (plan, fronteras) = validar_fundido(&opciones, &segmentos).unwrap();
        assert_eq!(fronteras, 1);
        // Ventana centrada en el corte 30: cuadros 26..35.
        assert_eq!(
            plan.keys().copied().collect::<Vec<_>>(),
            (26..35).collect::<Vec<_>>()
        );
        // Antes del corte el entrante se congela en su cuadro 0;
        // desde el corte el saliente se congela en su último (29).
        assert_eq!(
            (plan[&26].cuadro_saliente, plan[&26].cuadro_entrante),
            (26, 0)
        );
        assert_eq!(
            (plan[&30].cuadro_saliente, plan[&30].cuadro_entrante),
            (29, 0)
        );
        assert_eq!(
            (plan[&34].cuadro_saliente, plan[&34].cuadro_entrante),
            (29, 4)
        );
        // Sin fundido: plan vacío.
        let (plan, fronteras) = validar_fundido(&OpcionesNativas::default(), &segmentos).unwrap();
        assert!(plan.is_empty() && fronteras == 0);
        // Más largo que un segmento: abstención con motivo.
        let opciones = OpcionesNativas {
            fundido_cruzado_cuadros: 31,
            ..Default::default()
        };
        let err = validar_fundido(&opciones, &segmentos).unwrap_err();
        assert!(
            err.to_string().contains("más largo que un segmento"),
            "{err}"
        );
        // Sin fronteras (un segmento, o hueco negro): abstención.
        let opciones = OpcionesNativas {
            fundido_cruzado_cuadros: 9,
            ..Default::default()
        };
        assert!(validar_fundido(&opciones, &[segmento(0, 60, true)]).is_err());
        let con_hueco = vec![
            segmento(0, 30, true),
            segmento(30, 10, false),
            segmento(40, 30, true),
        ];
        assert!(validar_fundido(&opciones, &con_hueco).is_err());
    }

    #[test]
    fn glifos_repertorio_y_diacriticos() {
        for c in "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789áéíóúñü¡¿ÁÉÍÓÚÑÜ.,:;!?-—'\"()/%&+=*#@$<>|·«» ".chars() {
            assert!(glifo(c).is_some(), "{c:?}");
        }
        for c in ['€', '→', '🎬', '\t'] {
            assert!(glifo(c).is_none(), "{c:?}");
        }
        // El diacrítico vive en las filas 0..2 y el cuerpo coincide
        // con la base; glifos distintos no colisionan.
        let a = glifo('a').unwrap();
        let a_aguda = glifo('á').unwrap();
        assert_eq!(a[2..], a_aguda[2..]);
        assert!(a_aguda[0] != 0 && a[0] == 0);
        assert_ne!(glifo('A'), glifo('B'));
        assert_ne!(glifo('n'), glifo('ñ'));
        assert!(glifo(' ').unwrap().iter().all(|&f| f == 0));
    }

    #[test]
    fn titulo_solo_altera_su_zona() {
        let (w, h) = (320usize, 180usize);
        let mut frame = vec![0u8; w * h * 3 / 2];
        frame[..w * h].fill(100);
        frame[w * h..w * h + w * h / 4].fill(90);
        frame[w * h + w * h / 4..].fill(170);
        let original = frame.clone();
        let opciones = OpcionesNativas {
            titulos: vec![TituloNativo {
                inicio: 0,
                fin: 48_000,
                texto: "Hola ñandú ¡sí!".into(),
            }],
            ..Default::default()
        };
        let titulos = validar_titulos(&opciones, 96_000, w, h).unwrap();
        let (y0, y1) = titulos[0].zona;
        assert!(y0 > h / 2 && y1 <= h, "zona baja: {y0}..{y1}");
        quemar_titulo(&mut frame, w, h, &titulos[0]);
        // Fuera de la zona: byte a byte idéntico (luma y croma).
        assert_eq!(frame[..y0 * w], original[..y0 * w]);
        assert_eq!(frame[y1 * w..w * h], original[y1 * w..w * h]);
        let croma =
            |f: &[u8], cy: usize| f[w * h + cy * (w / 2)..w * h + (cy + 1) * (w / 2)].to_vec();
        for cy in 0..y0 / 2 {
            assert_eq!(croma(&frame, cy), croma(&original, cy));
        }
        // Dentro: barra oscurecida hacia 16 y glifos blancos reales.
        let blancos = frame[y0 * w..y1 * w].iter().filter(|&&v| v == 235).count();
        let barra = frame[y0 * w + 2]; // esquina de la barra, sin glifo
        println!(
            "título 320×180: zona {y0}..{y1}, píxeles de glifo {blancos}, barra Y={barra} (antes 100)"
        );
        assert!(blancos > 200, "glifos quemados: {blancos}");
        assert_eq!(barra, ((100 * 95 + 16 * 160 + 127) / 255) as u8);
        // Determinista: quemar de nuevo sobre el original da lo mismo.
        let mut otra = original.clone();
        quemar_titulo(&mut otra, w, h, &titulos[0]);
        assert_eq!(frame, otra);
    }

    #[test]
    fn abstenciones_de_titulos() {
        let base = |texto: &str, inicio: u64, fin: u64| OpcionesNativas {
            titulos: vec![TituloNativo {
                inicio,
                fin,
                texto: texto.into(),
            }],
            ..Default::default()
        };
        assert!(validar_titulos(&base("Hola", 0, 48_000), 96_000, 320, 180).is_ok());
        // Fuera de la línea de tiempo.
        let err = validar_titulos(&base("Hola", 0, 96_001), 96_000, 320, 180).unwrap_err();
        assert!(
            err.to_string().contains("fuera de la línea de tiempo"),
            "{err}"
        );
        // Fin ≤ inicio, texto vacío, carácter fuera de repertorio.
        assert!(validar_titulos(&base("Hola", 48_000, 48_000), 96_000, 320, 180).is_err());
        assert!(validar_titulos(&base("  ", 0, 48_000), 96_000, 320, 180).is_err());
        let err = validar_titulos(&base("Precio €5", 0, 48_000), 96_000, 320, 180).unwrap_err();
        assert!(err.to_string().contains('€'), "{err}");
        // No cabe ni a escala 1 en un cuadro estrecho.
        assert!(
            validar_titulos(
                &base("Un título larguísimo que no cabe", 0, 48_000),
                96_000,
                64,
                36
            )
            .is_err()
        );
        // Solape en el tiempo.
        let mut opciones = base("Uno", 0, 48_000);
        opciones.titulos.push(TituloNativo {
            inicio: 24_000,
            fin: 72_000,
            texto: "Dos".into(),
        });
        assert!(validar_titulos(&opciones, 96_000, 320, 180).is_err());
        // Multilínea válida y escala reducida para que quepa.
        let titulos =
            validar_titulos(&base("Línea uno\nLínea dos", 0, 48_000), 96_000, 320, 180).unwrap();
        assert_eq!(titulos[0].lineas.len(), 2);
    }

    fn proyecto_minimo() -> Project {
        Project {
            schema: SCHEMA,
            seed: 1,
            tone: "test".into(),
            profile: OutputProfile {
                width: 160,
                height: 90,
                fps: Rational { num: 30, den: 1 },
            },
            music: PathBuf::new(),
            music_map: MusicMap {
                schema: SCHEMA,
                hash: String::new(),
                analyzer: "test".into(),
                sample_rate: 48_000,
                duration: 0,
                bpm: None,
                confidence: 0.0,
                meter_candidate: None,
                beats: vec![],
                energy: vec![],
                sections: vec![],
            },
            assets: vec![],
            tracks: vec![],
            commands: vec![],
            notes: vec![],
        params: Default::default(),
    }
    }

    fn spec(kind: dissolve::Kind, duration: u32) -> dissolve::Spec {
        dissolve::Spec {
            kind,
            duration,
            ..Default::default()
        }
    }

    #[test]
    fn transicion_plan_y_abstenciones() {
        let p = proyecto_minimo();
        // Dos segmentos de 30 con handles de fuente de sobra: el
        // reader dura 90 cuadros (144 000 muestras a 30 fps).
        let dir = std::env::temp_dir().join(format!("edit-native-trans-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut bytes = b"YUV4MPEG2 W160 H90 F30:1 Ip A1:1 C420jpeg\n".to_vec();
        for _ in 0..90 {
            bytes.extend(b"FRAME\n");
            bytes.extend(vec![100u8; 160 * 90 * 3 / 2]);
        }
        let path = dir.join("a.y4m");
        std::fs::write(&path, bytes).unwrap();
        let mut readers = BTreeMap::new();
        readers.insert("a".to_string(), LectorVideo::Y4m(Y4m::open(&path).unwrap()));
        let mut segmentos = vec![segmento(0, 30, true), segmento(30, 30, true)];
        // Saliente con cola (fuente desde 0, dura 90) y entrante con
        // material previo (fuente desde el cuadro 30).
        segmentos[1].clip.as_mut().unwrap().source_start = 48_000;
        let opciones = |spec: dissolve::Spec| OpcionesNativas {
            transiciones: vec![TransicionNativa {
                corte: 30,
                morph: (spec.kind == dissolve::Kind::Morphing)
                    .then(|| Box::new(douno_linear_render::morphing::Morph::defecto())),
                spec,
            }],
            ..Default::default()
        };
        // Dissolve 11 centrada: ventana 25..36, índices 0..11.
        let plan = validar_transiciones(
            &p,
            &opciones(spec(dissolve::Kind::Dissolve, 11)),
            &segmentos,
            &readers,
        )
        .unwrap();
        assert_eq!(
            plan.keys().copied().collect::<Vec<_>>(),
            (25..36).collect::<Vec<_>>()
        );
        assert_eq!(plan[&25].indice, 0);
        assert_eq!(plan[&35].indice, 10);
        // Menú entero 33/33: también los que exigen vecinos,
        // análisis de flujo o retime de ventana validan su plan.
        for (kind, nombre) in dissolve::MENU {
            let plan = validar_transiciones(&p, &opciones(spec(*kind, 11)), &segmentos, &readers)
                .unwrap_or_else(|e| panic!("{nombre}: {e}"));
            assert_eq!(plan.len(), 11, "{nombre}");
            assert_eq!(plan[&30].corte, 30, "{nombre}");
            assert_eq!(plan[&30].inicio, 25, "{nombre}");
        }
        // Ventana más larga que los segmentos: abstención.
        let err = validar_transiciones(
            &p,
            &opciones(spec(dissolve::Kind::Wipe, 61)),
            &segmentos,
            &readers,
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("se sale de los segmentos"),
            "{err}"
        );
        // Corte sin frontera contigua: abstención.
        let mut opciones_corte = opciones(spec(dissolve::Kind::Dissolve, 11));
        opciones_corte.transiciones[0].corte = 31;
        let err = validar_transiciones(&p, &opciones_corte, &segmentos, &readers).unwrap_err();
        assert!(err.to_string().contains("sin dos segmentos"), "{err}");
        // Fundido de entrega a la vez: doble transición, abstención.
        let mut opciones_doble = opciones(spec(dissolve::Kind::Dissolve, 11));
        opciones_doble.fundido_cruzado_cuadros = 9;
        let err = validar_transiciones(&p, &opciones_doble, &segmentos, &readers).unwrap_err();
        assert!(err.to_string().contains("doble transición"), "{err}");
        // Sin handle previo del entrante (fuente desde 0):
        // abstención de material insuficiente, no congelado.
        segmentos[1].clip.as_mut().unwrap().source_start = 0;
        let err = validar_transiciones(
            &p,
            &opciones(spec(dissolve::Kind::Dissolve, 11)),
            &segmentos,
            &readers,
        )
        .unwrap_err();
        assert!(err.to_string().contains("material insuficiente"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn estabilizacion_plan_identidad_y_desplazamiento() {
        let segmentos = vec![segmento(0, 30, true), segmento(30, 30, true)];
        let estab =
            |inicio: u64, fin: u64, offsets: Vec<[i32; 2]>, zoom_ppm: u32| OpcionesNativas {
                estabilizaciones: vec![EstabilizacionNativa {
                    inicio,
                    fin,
                    offsets,
                    zoom_ppm,
                }],
                ..Default::default()
            };
        // Casa el segmento exacto.
        assert!(
            validar_estabilizaciones(&estab(30, 60, vec![[0; 2]; 30], 1_050_000), &segmentos)
                .is_ok()
        );
        // Rango que no casa segmento / offsets que no cubren: abstención.
        assert!(
            validar_estabilizaciones(&estab(0, 60, vec![[0; 2]; 60], 1_050_000), &segmentos)
                .is_err()
        );
        assert!(
            validar_estabilizaciones(&estab(0, 30, vec![[0; 2]; 29], 1_050_000), &segmentos)
                .is_err()
        );
        assert!(
            validar_estabilizaciones(&estab(0, 30, vec![[0; 2]; 30], 900_000), &segmentos).is_err()
        );
        // Identidad exacta: el cuadro no se toca byte a byte.
        let (w, h) = (16usize, 8usize);
        let mut frame: Vec<u8> = (0..w * h * 3 / 2).map(|i| (i % 251) as u8).collect();
        let original = frame.clone();
        let identidad = EstabilizacionNativa {
            inicio: 0,
            fin: 1,
            offsets: vec![[0; 2]],
            zoom_ppm: 1_000_000,
        };
        aplicar_estabilizacion(&mut frame, w, h, &identidad, 0, &mut Vec::new());
        assert_eq!(frame, original);
        // Offset +0,25 en x: se muestrea a la derecha, la imagen se
        // desplaza a la izquierda; el cuarto derecho queda negro.
        let mut frame = vec![128u8; w * h * 3 / 2];
        frame[..w * h].fill(200);
        let desplazada = EstabilizacionNativa {
            offsets: vec![[250_000, 0]],
            ..identidad
        };
        aplicar_estabilizacion(&mut frame, w, h, &desplazada, 0, &mut Vec::new());
        assert!(frame[0] > 190, "izquierda conserva imagen: {}", frame[0]);
        assert!(frame[w - 1] <= 17, "derecha negra: {}", frame[w - 1]);
    }
    #[test]
    fn grafo_color_profesional_aplica_con_scopes_y_abstiene() {
        use douno_linear_render::residencia::{Matriz, Nodo, Rango, Senal, Transferencia};
        let senal = Senal {
            bits: 8,
            matriz: Matriz::Bt709,
            rango: Rango::Limitado,
            transferencia: Transferencia::Bt709,
        };
        let grafo = Grafo {
            entrada: senal,
            nodos: vec![Nodo::Exposicion { ev: 1.0 }],
            salida: senal,
        };
        // Gris medio 100 -> exposición +1 EV sube la luma.
        let mut frame = vec![100u8; 16 * 16];
        frame.extend(vec![128u8; 16 * 16 / 2]);
        let desc = aplicar_grafos_color(&mut frame, 16, 16, &[grafo.clone()]).unwrap();
        assert!(frame[0] > 100, "luma tras +1EV: {}", frame[0]);
        assert!(
            desc.contains("scopes") && desc.contains("pasadas"),
            "{desc}"
        );
        // Señal distinta: abstención nombrada, sin convertir a ciegas.
        let mut mal = grafo;
        mal.entrada.bits = 10;
        let mut frame2 = vec![100u8; 16 * 16 * 3 / 2];
        assert!(aplicar_grafos_color(&mut frame2, 16, 16, &[mal]).is_err());
    }
}
