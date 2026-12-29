//! Productor CLI de la medición que consumen las corrientes:
//! `corrientes-medir VIDEO referencia|material SALIDA_JSON` decodifica un
//! vídeo real con el motor nuestro (FFmpeg solo excepción declarada) y mide de verdad lo que `primitivas-corrientes`
//! y `corrientes-flujo` hasta ahora recibían como JSON declarado
//! (docs/DEMO-CORRIENTES.md §2/§9: era el hueco nº 1 de la superficie).
//!
//! Qué se mide y cómo (todo determinista, sin IA, sin red):
//! - Vídeo muestreado a 5 fps, 64×36 RGB24 (precedente `gray_frames` de
//!   media-io): cortes/planos y transiciones con
//!   `douno_style_reference::analyze_reference`, paleta como mediana por
//!   canal sobre los píxeles muestreados convertida sRGB→lineal, energía
//!   visual por plano desde la diferencia media entre fotogramas.
//! - Audio estéreo 48 kHz en streaming: loudness BS.1770, pico y DC con
//!   `audio_loudness::StreamingMeter`; RMS por saltos de 20 ms para
//!   pausas, onsets y actividad acústica (mismo criterio que el proxy de
//!   `douno_voice_detect`: RMS ≥ 0,008, fusión de huecos ≤ 0,2 s,
//!   relleno 0,1 s; aquí aplicado a los saltos medidos en streaming).
//! - Candidatos de corte del material: rejilla de 0,5 s más los cortes
//!   detectados, con discontinuidad de audio, salto de movimiento,
//!   repetición (distancia de color medio al inicio del plano),
//!   confianza según origen y diálogo protegido por actividad acústica
//!   modulada (un tono continuo no protege: no es diálogo medible).
//!
//! Abstenciones con motivo en español, nunca valores inventados:
//! abstención total (JSON `estado:"abstencion"`, sin archivo, exit ≠ 0)
//! si no hay pista de vídeo, si el material no tiene pista de audio
//! (LUFS/pico/DC no se inventan), si la duración supera el tope
//! declarado de 1800 s o si el color es HDR (paleta lineal no medible
//! sin tone mapping declarado). Abstenciones parciales viajan en
//! `evidencia.abstenciones`: referencia sin audio (pausas no medibles),
//! vídeo plano sin cortes detectables (un solo plano), sin tempo
//! medible (distancia_beat a onsets o neutra constante), frases vacías (sin ASR:
//! la actividad protege candidatos pero no transcribe).
//!
//! La salida nunca sobrescribe `SALIDA_JSON`. El JSON producido es
//! exactamente el que consumen `primitivas-corrientes`/`corrientes-flujo`
//! más un bloque `evidencia` (fuente, sha256, método, abstenciones) que
//! el consumidor ignora al deserializar.
use super::*;
use douno_style_reference::signal::{Frame, Rational, VideoSignal};
use douno_style_reference::{AnalyzeConfig, analyze_reference};
use std::process::Stdio;
use std::sync::mpsc;

/// Ayuda en español del comando `corrientes-medir` (CLI de studio).
pub const AYUDA_MEDIR: &str = "\
corrientes-medir — medir un vídeo y producir referencia.json o material.json

Uso:
  douno-studio corrientes-medir VIDEO referencia SALIDA_JSON
  douno-studio corrientes-medir VIDEO material SALIDA_JSON
  douno-studio corrientes-medir --help

  VIDEO        vídeo a medir (cualquier contenedor que FFmpeg decodifique).
  referencia   produce {ritmo{duraciones_plano,pausas,energia},
               paleta{mediana_lineal},duracion} + evidencia: el estilo
               (estructura) que Respira/Iris transfieren, nunca contenido.
  material     produce {candidatos[{muestra,distancia_beat,
               discontinuidad_audio,salto_movimiento,repeticion,confianza,
               dialogo_protegido}],duracion,paleta,
               medicion{integrado_lufs,pico_dbfs,dc},frases} + evidencia.
  SALIDA_JSON  destino nuevo (nunca sobrescribe).

Mide de verdad, sin IA: vídeo a 5 fps 64×36 (cortes/planos y paleta
mediana lineal), audio estéreo 48 kHz en streaming (LUFS BS.1770, pico,
DC, pausas, beats/frases por flujo de transitorios + autocorrelación
de tempo + DP sobre saltos de 20 ms, actividad que protege el diálogo). Tiempos
en muestras a 48 kHz. Tope declarado: 1800 s.

Abstenciones con motivo y sin archivo si no hay pista de vídeo, si el
material no tiene audio (LUFS/pico/DC no se inventan), si supera el
tope o si el color es HDR. Las parciales (referencia sin audio, vídeo
plano sin cortes, sin tempo medible, frases sin transcribir) viajan en
evidencia.abstenciones del JSON producido.

Después: douno-studio primitivas-corrientes referencia.json material.json horizontal
o el flujo guiado: douno-studio corrientes-flujo JOURNAL referencia.json material.json horizontal
";

/// Muestreo de vídeo declarado: 5 fps (resolución de corte 0,2 s).
pub const FPS_MUESTREO: u64 = 5;
const ANCHO: u32 = 64;
const ALTO: u32 = 36;
/// Tope de duración declarado (precedente `-t 1800` de media-io).
pub const MAX_SEGUNDOS: f64 = 1800.;
/// Salto de análisis de audio: 20 ms, el de `douno_voice_detect`.
const SALTO: u64 = 960;
/// Umbral de actividad acústica de `douno_voice_detect`.
const UMBRAL_ACTIVIDAD: f32 = 0.008;

/// Audio ya medido en streaming (o sintético en pruebas).
#[derive(Clone, Debug)]
pub struct AudioMedido {
    pub muestras: u64,
    /// RMS por salto de 20 ms (960 muestras), mono mezclado.
    pub rms_saltos: Vec<f32>,
    pub integrado_lufs: Option<f64>,
    pub pico_dbfs: Option<f64>,
    pub dc: [f64; 2],
}

/// Señal decodificada lista para construir el JSON (núcleo puro).
#[derive(Clone, Debug)]
pub struct SenalMedida {
    /// Fotogramas RGB24 contiguos a [`FPS_MUESTREO`] fps, 64×36.
    pub frames_rgb: Vec<u8>,
    pub audio: Option<AudioMedido>,
    /// Duración total en muestras a 48 kHz (del contenedor).
    pub duracion_muestras: u64,
}

fn muestras_por_frame() -> u64 {
    48_000 / FPS_MUESTREO
}

struct Analisis {
    /// Inicios de plano en fotogramas muestreados (incluye 0).
    inicios_plano: Vec<usize>,
    /// Diferencia media por fotograma (índice 0 = 0).
    diffs: Vec<f64>,
    /// Color medio sRGB 0..=1 por fotograma.
    color_medio: Vec<[f64; 3]>,
    /// Mediana lineal por canal sobre píxeles muestreados.
    paleta_lineal: [f64; 3],
    frames: usize,
}

fn analizar(senal: &SenalMedida) -> std::result::Result<Analisis, Vec<String>> {
    let tam = (ANCHO * ALTO * 3) as usize;
    let frames = senal.frames_rgb.len() / tam;
    if frames == 0 {
        return Err(vec![
            "sin fotogramas de vídeo decodificables; no hay planos ni paleta que medir".into(),
        ]);
    }
    let refs: Vec<Frame> = senal
        .frames_rgb
        .chunks_exact(tam)
        .map(|rgb| Frame { rgb })
        .collect();
    let video = VideoSignal {
        width: ANCHO,
        height: ALTO,
        fps: Rational::new(FPS_MUESTREO as u32, 1),
        frames: &refs,
    };
    let analisis = analyze_reference(&video, None, &AnalyzeConfig::default())
        .map_err(|e| vec![format!("análisis de referencia imposible: {e}")])?;
    let mut color_medio = Vec::with_capacity(frames);
    let mut histograma = [[0u64; 256]; 3];
    for rgb in senal.frames_rgb.chunks_exact(tam) {
        let mut suma = [0u64; 3];
        for (i, px) in rgb.chunks_exact(3).enumerate() {
            for c in 0..3 {
                suma[c] += px[c] as u64;
                // Muestreo de píxeles determinista para la mediana.
                if i % 4 == 0 {
                    histograma[c][px[c] as usize] += 1;
                }
            }
        }
        let n = (rgb.len() / 3) as f64;
        color_medio.push([
            suma[0] as f64 / n / 255.,
            suma[1] as f64 / n / 255.,
            suma[2] as f64 / n / 255.,
        ]);
    }
    let lineal = |c: f64| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let mut paleta_lineal = [0.; 3];
    for c in 0..3 {
        let total: u64 = histograma[c].iter().sum();
        let mut acumulado = 0u64;
        let mut mediana = 0u8;
        for (valor, cuenta) in histograma[c].iter().enumerate() {
            acumulado += cuenta;
            if acumulado * 2 >= total {
                mediana = valor as u8;
                break;
            }
        }
        paleta_lineal[c] = lineal(mediana as f64 / 255.);
    }
    Ok(Analisis {
        inicios_plano: analisis.shots.iter().map(|s| s.start_frame).collect(),
        diffs: analisis.frame_diffs,
        color_medio,
        paleta_lineal,
        frames,
    })
}

/// Tramos de actividad acústica (muestras) con el criterio de
/// `douno_voice_detect` sobre los saltos RMS medidos: umbral 0,008,
/// fusión de huecos ≤ 0,2 s y relleno 0,1 s por lado. Devuelve también
/// si el tramo está modulado (diálogo medible) o es tono continuo.
fn tramos_actividad(audio: &AudioMedido) -> Vec<(u64, u64, bool)> {
    let mut tramos: Vec<(u64, u64)> = Vec::new();
    for (i, rms) in audio.rms_saltos.iter().enumerate() {
        if *rms < UMBRAL_ACTIVIDAD {
            continue;
        }
        let inicio = (i as u64 * SALTO).saturating_sub(4_800);
        let fin = ((i as u64 + 1) * SALTO + 4_800).min(audio.muestras);
        if let Some(ultimo) = tramos.last_mut()
            && inicio <= ultimo.1 + 9_600
        {
            ultimo.1 = ultimo.1.max(fin);
            continue;
        }
        tramos.push((inicio, fin));
    }
    tramos
        .into_iter()
        .map(|(inicio, fin)| {
            let desde = (inicio / SALTO) as usize;
            let hasta = ((fin / SALTO) as usize).min(audio.rms_saltos.len());
            let saltos = &audio.rms_saltos[desde.min(hasta)..hasta];
            let modulado = if saltos.len() < 5 {
                true
            } else {
                let media = saltos.iter().sum::<f32>() / saltos.len() as f32;
                let varianza =
                    saltos.iter().map(|r| (r - media).powi(2)).sum::<f32>() / saltos.len() as f32;
                media > 0. && varianza.sqrt() / media >= 0.15
            };
            (inicio, fin, modulado)
        })
        .collect()
}

/// Pausas interiores medidas: silencio (RMS < umbral) de ≥ 0,25 s entre
/// actividad, en muestras. Las de cabecera/cola no son pausas expresivas.
fn pausas_medidas(audio: &AudioMedido) -> Vec<u64> {
    let mut pausas = Vec::new();
    let mut silencio_desde: Option<usize> = None;
    let mut hubo_actividad = false;
    for (i, rms) in audio.rms_saltos.iter().enumerate() {
        if *rms >= UMBRAL_ACTIVIDAD {
            if hubo_actividad && let Some(desde) = silencio_desde {
                let duracion = (i - desde) as u64 * SALTO;
                if duracion >= 12_000 {
                    pausas.push(duracion);
                }
            }
            hubo_actividad = true;
            silencio_desde = None;
        } else if silencio_desde.is_none() {
            silencio_desde = Some(i);
        }
    }
    pausas
}

/// Ritmo medido sobre la envolvente RMS en streaming (saltos de
/// 20 ms): beats y frases en muestras a 48 kHz, tempo y confianza
/// de la autocorrelación. Sin IA: flujo de transitorios,
/// autocorrelación de tempo y programación dinámica, la misma
/// familia de método que `douno_audio_analysis` aplica a la señal
/// completa, aquí sobre la envolvente que la medición ya produce
/// en streaming (la memoria no crece con la duración).
#[derive(Clone, Debug, PartialEq)]
pub struct RitmoMedido {
    pub bpm: f64,
    /// Autocorrelación normalizada en el periodo elegido, 0..=1.
    pub confianza: f64,
    pub beats: Vec<u64>,
    /// Inicios de frase/compás: cada 4 beats desde la fase de
    /// mayor acento (jerarquía beat → compás/frase → sección).
    pub frases: Vec<u64>,
    /// Inicios de sección: frases donde la energía media cambia
    /// de régimen (ratio ≥1,8× o ≤0,55× frente a la frase
    /// anterior), con al menos 2 frases entre secciones. Es la
    /// frontera editorial fuerte (estrofa→estribillo) medida, no
    /// una etiqueta de emoción inventada.
    pub secciones: Vec<u64>,
}

/// Detector de beats/frases. `None` = sin tempo medible (tono
/// continuo, silencio, material sin periodicidad): el llamador se
/// abstiene de inventar beats y cae a onsets o a distancia neutra,
/// declarado. Periodo buscado: 40–200 BPM (15–75 saltos de 20 ms).
fn ritmo_medido(audio: &AudioMedido) -> Option<RitmoMedido> {
    let rms = &audio.rms_saltos;
    if rms.len() < 150 {
        return None; // < 3 s: no hay tempo que medir con evidencia
    }
    // Flujo de transitorios: subida logarítmica de RMS por salto,
    // acotada para que un golpe aislado no mande sobre el patrón.
    let mut flujo = vec![0f64; rms.len()];
    for i in 1..rms.len() {
        let antes = (rms[i - 1] as f64).max(1e-5);
        let ahora = (rms[i] as f64).max(1e-5);
        flujo[i] = (ahora / antes).ln().clamp(0., 3.);
        if rms[i] < 0.004 {
            flujo[i] = 0.; // subida dentro del ruido no es transitorio
        }
    }
    let flujo_max = flujo.iter().copied().fold(0., f64::max);
    let energia: f64 = flujo.iter().map(|f| f * f).sum();
    if flujo_max < 0.35 || energia <= 0. {
        return None;
    }
    // Autocorrelación del flujo por periodo candidato, con prior
    // suave hacia 120 BPM que resuelve la ambigüedad de octava
    // (el doble/mitad de periodo también correlaciona).
    let mut mejor: Option<(usize, f64, f64)> = None;
    for lag in 15..=75usize {
        let corr: f64 = (lag..flujo.len())
            .map(|i| flujo[i] * flujo[i - lag])
            .sum::<f64>()
            / energia;
        let bpm = 3_000. / lag as f64;
        let prior = (-0.5 * ((bpm / 120.).ln() / 0.6).powi(2)).exp();
        let puntuacion = corr * (0.55 + 0.45 * prior);
        if mejor.is_none_or(|(_, p, _)| puntuacion > p) {
            mejor = Some((lag, puntuacion, corr));
        }
    }
    let (lag, _puntuacion, confianza) = mejor?;
    if confianza < 0.18 {
        return None;
    }
    // DP de beats: recompensa = flujo normalizado en el salto,
    // coste por desviarse del periodo (ventana ±25 %).
    let d_min = (lag * 3 / 4).max(1);
    let d_max = lag * 5 / 4;
    let mut score = vec![f64::NEG_INFINITY; flujo.len()];
    let mut back: Vec<Option<usize>> = vec![None; flujo.len()];
    for i in 0..flujo.len() {
        let recompensa = flujo[i] / flujo_max;
        let mut mejor_score = recompensa;
        let mut mejor_prev = None;
        for d in d_min..=d_max {
            if i < d || !score[i - d].is_finite() {
                continue;
            }
            let desvio = (d as f64 - lag as f64) / lag as f64;
            let candidato = score[i - d] - 2. * desvio * desvio + recompensa;
            if candidato > mejor_score {
                mejor_score = candidato;
                mejor_prev = Some(i - d);
            }
        }
        score[i] = mejor_score;
        back[i] = mejor_prev;
    }
    // Cierre en el último tramo (la rejilla llega hasta el final
    // audible, no se queda en el máximo histórico).
    let desde = flujo.len().saturating_sub(2 * lag);
    let mut i = (desde..flujo.len())
        .max_by(|a, b| score[*a].total_cmp(&score[*b]))
        .unwrap_or(flujo.len() - 1);
    let mut saltos_beat = Vec::new();
    loop {
        saltos_beat.push(i);
        match back[i] {
            Some(prev) => i = prev,
            None => break,
        }
    }
    saltos_beat.reverse();
    // Fuera beats sin señal alrededor (rejilla extrapolada en
    // silencio de cabecera/cola no es un beat medido).
    saltos_beat.retain(|&s| {
        let a = s.saturating_sub(2);
        let b = (s + 3).min(rms.len());
        rms[a..b].iter().any(|r| *r >= UMBRAL_ACTIVIDAD)
    });
    if saltos_beat.len() < 4 {
        return None;
    }
    let beats: Vec<u64> = saltos_beat.iter().map(|s| *s as u64 * SALTO).collect();
    let mut intervalos: Vec<u64> = beats.windows(2).map(|w| w[1] - w[0]).collect();
    intervalos.sort_unstable();
    let mediana = intervalos[intervalos.len() / 2] as f64;
    if mediana <= 0. {
        return None;
    }
    let bpm = 60. * 48_000. / mediana;
    // Frases: fase de mayor acento cada 4 beats. El acento se mide
    // por nivel RMS en el beat, no por flujo: el flujo acotado
    // satura y un golpe acentuado y uno normal dan el mismo salto
    // logarítmico desde el silencio.
    let frases = if saltos_beat.len() >= 8 {
        let fase = (0..4)
            .max_by(|a, b| {
                let suma = |p: usize| {
                    saltos_beat
                        .iter()
                        .skip(p)
                        .step_by(4)
                        .map(|s| rms[*s] as f64)
                        .sum::<f64>()
                };
                suma(*a).total_cmp(&suma(*b))
            })
            .unwrap_or(0);
        let frases: Vec<u64> = beats.iter().skip(fase).step_by(4).copied().collect();
        if frases.len() >= 2 {
            frases
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    // Secciones: cambio de régimen de energía entre frases.
    let energia_frase = |desde: u64, hasta: u64| -> f64 {
        let a = (desde / SALTO) as usize;
        let b = ((hasta / SALTO) as usize).min(rms.len());
        if a >= b {
            return 0.;
        }
        (rms[a..b]
            .iter()
            .map(|r| (*r as f64).powi(2))
            .sum::<f64>()
            / (b - a) as f64)
            .sqrt()
    };
    let mut secciones = Vec::new();
    if frases.len() >= 4 {
        let energias: Vec<f64> = frases
            .windows(2)
            .map(|v| energia_frase(v[0], v[1]))
            .collect();
        let mut ultima = 0usize;
        for i in 1..energias.len() {
            let (antes, ahora) = (energias[i - 1], energias[i]);
            if antes > 0.004
                && ahora > 0.004
                && (ahora / antes >= 1.8 || ahora / antes <= 0.55)
                && i - ultima >= 2
            {
                secciones.push(frases[i]);
                ultima = i;
            }
        }
    }
    Some(RitmoMedido {
        bpm,
        confianza: confianza.clamp(0., 1.),
        beats,
        frases,
        secciones,
    })
}

/// Onsets medidos: saltos de RMS de ≥ +6 dB sobre el salto anterior con
/// nivel apreciable, separación mínima 0,25 s. Respaldo declarado
/// cuando no hay tempo medible: distancia al onset más cercano.
fn onsets_medidos(audio: &AudioMedido) -> Vec<u64> {
    let mut onsets = Vec::new();
    for i in 1..audio.rms_saltos.len() {
        // Referencia: mínimo de los 3 saltos previos (el ataque puede
        // repartirse entre dos saltos por el códec).
        let antes = audio.rms_saltos[i.saturating_sub(3)..i]
            .iter()
            .copied()
            .fold(f32::INFINITY, f32::min);
        let ahora = audio.rms_saltos[i];
        if ahora >= 0.012 && ahora >= antes * 2. {
            let muestra = i as u64 * SALTO;
            if onsets.last().is_none_or(|u: &u64| muestra - u >= 12_000) {
                onsets.push(muestra);
            }
        }
    }
    onsets
}

fn rms_en(audio: &AudioMedido, desde: u64, hasta: u64) -> f64 {
    let a = (desde / SALTO) as usize;
    let b = ((hasta / SALTO) as usize).min(audio.rms_saltos.len());
    if a >= b {
        return 0.;
    }
    let saltos = &audio.rms_saltos[a..b];
    (saltos.iter().map(|r| (*r as f64).powi(2)).sum::<f64>() / saltos.len() as f64).sqrt()
}

/// Construye el JSON de referencia desde la señal medida. `Err(motivos)`
/// es abstención total; las parciales viajan en el segundo valor.
pub fn construir_referencia(
    senal: &SenalMedida,
) -> std::result::Result<(Value, Vec<String>), Vec<String>> {
    let analisis = analizar(senal)?;
    let mut abstenciones = Vec::new();
    let por_frame = muestras_por_frame();
    let mut inicios: Vec<u64> = analisis
        .inicios_plano
        .iter()
        .map(|f| *f as u64 * por_frame)
        .collect();
    inicios.retain(|i| *i < senal.duracion_muestras);
    if inicios.is_empty() || inicios[0] != 0 {
        inicios.insert(0, 0);
    }
    if inicios.len() == 1 {
        abstenciones.push(
            "vídeo plano sin cortes detectables a 5 fps: un solo plano; el ritmo derivado será ese plano único"
                .into(),
        );
    }
    let mut duraciones = Vec::new();
    let mut energia = Vec::new();
    for (k, inicio) in inicios.iter().enumerate() {
        let fin = inicios
            .get(k + 1)
            .copied()
            .unwrap_or(senal.duracion_muestras);
        duraciones.push(fin - inicio);
        let f_desde = (*inicio / por_frame) as usize;
        let f_hasta = ((fin / por_frame) as usize).min(analisis.frames);
        let visual = if f_hasta > f_desde + 1 {
            let diffs = &analisis.diffs[f_desde + 1..f_hasta];
            (diffs.iter().sum::<f64>() / diffs.len() as f64 / 0.2).clamp(0., 1.)
        } else {
            0.
        };
        let e = match &senal.audio {
            Some(audio) => {
                let sonora = (rms_en(audio, *inicio, fin) / 0.25).clamp(0., 1.);
                (0.5 * visual + 0.5 * sonora).clamp(0., 1.)
            }
            None => visual,
        };
        energia.push(e);
    }
    let pausas = match &senal.audio {
        Some(audio) => pausas_medidas(audio),
        None => {
            abstenciones.push(
                "sin pista de audio: pausas no medibles (lista vacía) y energía solo visual; no se inventa ritmo sonoro"
                    .into(),
            );
            Vec::new()
        }
    };
    if analisis.paleta_lineal.iter().all(|v| *v <= 0.) {
        abstenciones.push(
            "paleta mediana negra: Iris no podrá derivar balance y se abstendrá; la mediana medida es 0"
                .into(),
        );
    }
    Ok((
        json!({
            "ritmo": {
                "duraciones_plano": duraciones,
                "pausas": pausas,
                "energia": energia,
            },
            "paleta": { "mediana_lineal": analisis.paleta_lineal },
            "duracion": senal.duracion_muestras,
        }),
        abstenciones,
    ))
}

/// Construye el JSON de material desde la señal medida.
pub fn construir_material(
    senal: &SenalMedida,
) -> std::result::Result<(Value, Vec<String>), Vec<String>> {
    let Some(audio) = &senal.audio else {
        return Err(vec![
            "el material no tiene pista de audio; LUFS, pico y DC no se inventan y Sonido no podría decidir ganancia"
                .into(),
        ]);
    };
    let analisis = analizar(senal)?;
    let mut abstenciones = Vec::new();
    let por_frame = muestras_por_frame();
    let duracion = senal.duracion_muestras;
    let tramos = tramos_actividad(audio);
    let ritmo = ritmo_medido(audio);
    let onsets = onsets_medidos(audio);
    match (&ritmo, onsets.is_empty()) {
        (Some(r), _) if r.frases.is_empty() => abstenciones.push(format!(
            "tempo medido {:.1} BPM (confianza {:.2}, {} beats) sin frases medibles (hacen falta 8 beats con acento cada 4): candidatos en beat, sin candidatos de frase",
            r.bpm,
            r.confianza,
            r.beats.len()
        )),
        (None, false) => abstenciones.push(
            "sin tempo medible (autocorrelación de transitorios bajo umbral): distancia_beat al onset más cercano, sin beats ni frases inventados"
                .into(),
        ),
        (None, true) => abstenciones.push(
            "sin tempo ni onsets medibles: distancia_beat constante neutra de 48000 para todos los candidatos; el término beat no discrimina"
                .into(),
        ),
        _ => {}
    }
    abstenciones.push(
        "frases vacías: sin transcripción (sin IA); la actividad acústica modulada protege candidatos pero no produce texto"
            .into(),
    );
    if analisis.inicios_plano.len() <= 1 {
        abstenciones.push(
            "vídeo plano sin cortes detectables a 5 fps: candidatos solo de rejilla de 0,5 s"
                .into(),
        );
    }
    // Candidatos: rejilla de 0,5 s + beats + inicios de frase +
    // cortes detectados. Fusionados a menos de 0,1 s gana la clase
    // mayor (corte > frase > beat > rejilla) y el candidato queda
    // en la muestra exacta de la clase ganadora: un candidato de
    // beat/frase está sobre el beat medido (distancia 0), no cerca.
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Clase {
        Rejilla,
        Beat,
        Frase,
        Seccion,
        Corte,
    }
    let mut puntos: Vec<(u64, Clase)> = Vec::new();
    let mut agregar = |puntos: &mut Vec<(u64, Clase)>, muestra: u64, clase: Clase| {
        if muestra == 0 || muestra >= duracion {
            return;
        }
        if let Some(existente) = puntos.iter_mut().find(|(p, _)| p.abs_diff(muestra) < 4_800) {
            if clase > existente.1 {
                *existente = (muestra, clase);
            }
            return;
        }
        puntos.push((muestra, clase));
    };
    let mut m = 24_000u64;
    while m < duracion {
        agregar(&mut puntos, m, Clase::Rejilla);
        m += 24_000;
    }
    if let Some(r) = &ritmo {
        for beat in &r.beats {
            agregar(&mut puntos, *beat, Clase::Beat);
        }
        for frase in &r.frases {
            agregar(&mut puntos, *frase, Clase::Frase);
        }
        for seccion in &r.secciones {
            agregar(&mut puntos, *seccion, Clase::Seccion);
        }
    }
    for inicio in &analisis.inicios_plano {
        agregar(&mut puntos, *inicio as u64 * por_frame, Clase::Corte);
    }
    puntos.sort_by_key(|(p, _)| *p);
    let referencias_beat: &[u64] = match &ritmo {
        Some(r) => &r.beats,
        None => &onsets,
    };
    let candidatos: Vec<Value> = puntos
        .iter()
        .map(|(muestra, clase)| {
            let frame = ((*muestra / por_frame) as usize).min(analisis.frames - 1);
            let salto = (analisis.diffs.get(frame).copied().unwrap_or(0.) / 0.5).clamp(0., 1.);
            let antes = rms_en(audio, muestra.saturating_sub(4_800), *muestra);
            let despues = rms_en(audio, *muestra, muestra + 4_800);
            let discontinuidad = ((despues - antes).abs() / (antes + despues + 1e-6)).clamp(0., 1.);
            // Repetición: parecido de color medio con el inicio del plano
            // actual (1 = misma toma, 0 = plano nuevo). En el propio corte
            // se compara con el fotograma anterior: es el plano saliente.
            let inicio_plano = analisis
                .inicios_plano
                .iter()
                .rev()
                .find(|f| **f <= frame)
                .copied()
                .unwrap_or(0);
            let referencia = if frame > inicio_plano {
                inicio_plano
            } else {
                frame.saturating_sub(1)
            };
            let (a, b) = (
                analisis.color_medio[frame],
                analisis.color_medio[referencia],
            );
            let distancia_color =
                ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
            let repeticion = (1. - (distancia_color / 0.5).clamp(0., 1.)).clamp(0., 1.);
            let confianza = match clase {
                Clase::Corte => 0.6 + 0.4 * salto,
                Clase::Seccion => 0.9,
                Clase::Frase => 0.8,
                Clase::Beat => 0.65,
                Clase::Rejilla => 0.5,
            };
            let distancia_beat = if referencias_beat.is_empty() {
                48_000
            } else {
                referencias_beat
                    .iter()
                    .map(|o| o.abs_diff(*muestra))
                    .min()
                    .unwrap_or(48_000)
                    .min(48_000)
            };
            // Diálogo protegido: interior de un tramo de actividad
            // modulada, lejos de sus bordes (cortar en la pausa es el
            // objetivo; un tono continuo no protege).
            let dialogo_protegido = tramos.iter().any(|(inicio, fin, modulado)| {
                *modulado && *muestra > inicio + 7_200 && *muestra + 7_200 < *fin
            });
            json!({
                "muestra": muestra,
                "distancia_beat": distancia_beat,
                "discontinuidad_audio": discontinuidad,
                "salto_movimiento": salto,
                "repeticion": repeticion,
                "confianza": confianza,
                "dialogo_protegido": dialogo_protegido,
            })
        })
        .collect();
    if candidatos.is_empty() {
        return Err(vec![format!(
            "material de {duracion} muestras sin candidatos interiores (menos de 0,5 s útiles); la Geodésica no tendría dónde cortar"
        )]);
    }
    let pico_dbfs = match audio.pico_dbfs {
        Some(p) => p,
        None => {
            abstenciones.push(
                "audio en silencio medido: pico_dbfs en el suelo de representación declarado (-120 dBFS) y LUFS nulo; Sonido se abstendrá de ganar"
                    .into(),
            );
            -120.
        }
    };
    Ok((
        json!({
            "candidatos": candidatos,
            "duracion": duracion,
            "paleta": { "mediana_lineal": analisis.paleta_lineal },
            "medicion": {
                "integrado_lufs": audio.integrado_lufs,
                "pico_dbfs": pico_dbfs,
                "dc": audio.dc,
            },
            "frases": [],
            // Evidencia de ritmo (el consumidor de corrientes lo
            // ignora al deserializar; distancia_beat ya lo lleva
            // aplicado a cada candidato). null = sin tempo medible.
            "ritmo_medido": ritmo.as_ref().map(|r| json!({
                "bpm": r.bpm,
                "confianza": r.confianza,
                "beats": r.beats,
                "compases": r.frases,
                "frases": r.frases,
                "secciones": r.secciones,
                "resolucion_muestras": SALTO,
            })),
        }),
        abstenciones,
    ))
}

// ---------------------------------------------------------- decodificación

struct Sonda {
    duracion_s: f64,
    tiene_audio: bool,
    transferencia: String,
    ancho: u64,
    alto: u64,
}

/// Sonda desde el probe nativo completo (Y4M/WAV y material de
/// cámara en la tabla medida, p. ej. HEVC+AAC): las pistas que el
/// probe midió se respetan tal cual — declarar «sin audio» un
/// material cuyo probe vio la pista AAC era abstenerse mintiendo.
/// Solo cabecera o sin vídeo: `None` y manda la excepción ffprobe.
fn sonda_desde_probe(n: &douno_media_io::motor::ProbeNativo) -> Option<Sonda> {
    if n.solo_cabecera || !n.tiene_video {
        return None;
    }
    Some(Sonda {
        duracion_s: n.duracion_muestras as f64 / 48_000.,
        tiene_audio: n.tiene_audio,
        transferencia: "unknown".into(),
        ancho: n.ancho.unwrap_or(0) as u64,
        alto: n.alto.unwrap_or(0) as u64,
    })
}

fn sondear(video: &Path) -> Result<Sonda> {
    // Motor nuestro por defecto: el material en perfil se sondea
    // nativo sin ffprobe (transferencia desconocida declarada,
    // paleta asume sRGB/BT.709 como hasta ahora).
    if let Ok(n) = douno_media_io::motor::probe_nativo(video)
        && let Some(sonda) = sonda_desde_probe(&n)
    {
        return Ok(sonda);
    }
    // Excepción declarada: ffprobe para el resto (MP4/H.264…).
    let salida = douno_media_io::checked_timeout(
        Command::new(std::env::var_os("DOUNO_FFPROBE").unwrap_or_else(|| "ffprobe".into()))
            .args([
                "-v",
                "error",
                "-show_streams",
                "-show_format",
                "-of",
                "json",
            ])
            .arg(video),
        Duration::from_secs(120),
    )?;
    let v: Value = serde_json::from_slice(&salida.stdout)?;
    let streams = v["streams"]
        .as_array()
        .ok_or_else(|| err("ffprobe sin streams"))?;
    let Some(pista_video) = streams.iter().find(|s| s["codec_type"] == "video") else {
        return Err(err("sin pista de vídeo; no hay planos ni paleta que medir"));
    };
    let duracion_s = pista_video["duration"]
        .as_str()
        .or_else(|| v["format"]["duration"].as_str())
        .and_then(|d| d.parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.)
        .ok_or_else(|| err("duración no medible en el contenedor"))?;
    Ok(Sonda {
        duracion_s,
        tiene_audio: streams.iter().any(|s| s["codec_type"] == "audio"),
        transferencia: pista_video["color_transfer"]
            .as_str()
            .unwrap_or("unknown")
            .to_string(),
        ancho: pista_video["width"].as_u64().unwrap_or(0),
        alto: pista_video["height"].as_u64().unwrap_or(0),
    })
}

/// Decodifica con FFmpeg en streaming: argumentos separados, timeout con
/// muerte del proceso, stderr como cola acotada. `consumir` recibe los
/// bytes de stdout por trozos; la memoria no crece con la duración.
fn decodificar(mut cmd: Command, mut consumir: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let timeout = douno_media_io::checked_timeout_default();
    let mut hijo = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| err(format!("no se pudo lanzar FFmpeg: {e}")))?;
    let mut stdout = hijo.stdout.take().ok_or_else(|| err("FFmpeg sin stdout"))?;
    let mut stderr = hijo.stderr.take().ok_or_else(|| err("FFmpeg sin stderr"))?;
    let hilo_err = std::thread::spawn(move || {
        let mut cola: Vec<u8> = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match stderr.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    cola.extend_from_slice(&buf[..n]);
                    if cola.len() > 65_536 {
                        cola.drain(..cola.len() - 65_536);
                    }
                }
            }
        }
        cola
    });
    let (tx, rx) = mpsc::channel::<std::io::Result<Vec<u8>>>();
    let hilo_out = std::thread::spawn(move || {
        let mut buf = vec![0u8; 65_536];
        loop {
            match stdout.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if tx.send(Ok(buf[..n].to_vec())).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                    break;
                }
            }
        }
    });
    let comienzo = std::time::Instant::now();
    let mut resultado: Result<()> = Ok(());
    loop {
        let restante = timeout.saturating_sub(comienzo.elapsed());
        match rx.recv_timeout(restante) {
            Ok(Ok(trozo)) => {
                if let Err(e) = consumir(&trozo) {
                    resultado = Err(e);
                    break;
                }
            }
            Ok(Err(e)) => {
                resultado = Err(err(format!("lectura de FFmpeg falló: {e}")));
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                resultado = Err(err(format!(
                    "FFmpeg superó el timeout de {} s decodificando",
                    timeout.as_secs()
                )));
                break;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if resultado.is_err() {
        let _ = hijo.kill();
    }
    let estado = hijo.wait()?;
    let _ = hilo_out.join();
    let cola = hilo_err.join().unwrap_or_default();
    resultado?;
    if !estado.success() {
        return Err(err(format!(
            "FFmpeg falló decodificando: {}",
            String::from_utf8_lossy(&cola).trim()
        )));
    }
    Ok(())
}

fn decodificar_video(video: &Path) -> Result<Vec<u8>> {
    // Reenrutado por el contrato: Y4M nativo; resto, excepción FFmpeg.
    let decision = douno_media_io::motor::decidir(
        douno_media_io::motor::Operacion::VideoRgb,
        video,
        douno_media_io::motor::Solicitud::Auto,
    )
    .map_err(|a| err(a.motivo))?;
    if decision.motor == douno_media_io::motor::Motor::Nativo {
        let (frames, _) = douno_media_io::motor::video_rgb(
            video,
            douno_media_io::motor::Solicitud::Solo(douno_media_io::motor::Motor::Nativo),
            ANCHO as usize,
            ALTO as usize,
            FPS_MUESTREO,
        )?;
        if frames.len() / (ANCHO * ALTO * 3) as usize
            > MAX_SEGUNDOS as usize * FPS_MUESTREO as usize + 2
        {
            return Err(err(format!(
                "el vídeo supera el tope declarado de {MAX_SEGUNDOS:.0} s"
            )));
        }
        return Ok(frames);
    }
    let vf = format!("fps={FPS_MUESTREO},scale={ANCHO}:{ALTO},format=rgb24");
    let mut cmd = douno_media_io::ffmpeg();
    cmd.args(["-v", "error", "-nostdin", "-i"])
        .arg(video)
        .args([
            "-map", "0:v:0", "-an", "-sn", "-dn", "-vf", &vf, "-threads", "1", "-f", "rawvideo",
            "pipe:1",
        ]);
    let tam = (ANCHO * ALTO * 3) as usize;
    let max_bytes = tam * (MAX_SEGUNDOS as usize * FPS_MUESTREO as usize + 2);
    let mut frames = Vec::new();
    decodificar(cmd, |trozo| {
        if frames.len() + trozo.len() > max_bytes {
            return Err(err(format!(
                "el vídeo supera el tope declarado de {MAX_SEGUNDOS:.0} s"
            )));
        }
        frames.extend_from_slice(trozo);
        Ok(())
    })?;
    frames.truncate(frames.len() / tam * tam);
    Ok(frames)
}

/// Acumulador de medición de audio compartido por la ruta nativa
/// (WAV exacto) y la excepción FFmpeg en streaming: mismo medidor,
/// mismos saltos RMS, para que el motor no cambie la medición.
struct AcumuladorAudio {
    medidor: audio_loudness::StreamingMeter,
    rms_saltos: Vec<f32>,
    bloque: Vec<[f32; 2]>,
    muestras: u64,
    suma_salto: f64,
    en_salto: u64,
}
impl AcumuladorAudio {
    fn new() -> Self {
        Self {
            medidor: audio_loudness::StreamingMeter::new(),
            rms_saltos: Vec::new(),
            bloque: Vec::with_capacity(48_000),
            muestras: 0,
            suma_salto: 0.,
            en_salto: 0,
        }
    }
    fn push(&mut self, f: [f32; 2]) -> Result<()> {
        if !f[0].is_finite() || !f[1].is_finite() {
            return Err(err("audio decodificado no finito"));
        }
        self.bloque.push(f);
        let mono = (f[0] as f64 + f[1] as f64) / 2.;
        self.suma_salto += mono * mono;
        self.en_salto += 1;
        if self.en_salto == SALTO {
            self.rms_saltos
                .push((self.suma_salto / SALTO as f64).sqrt() as f32);
            self.suma_salto = 0.;
            self.en_salto = 0;
        }
        if self.bloque.len() == 48_000 {
            self.medidor.feed(&self.bloque)?;
            self.muestras += self.bloque.len() as u64;
            self.bloque.clear();
            if self.muestras > (MAX_SEGUNDOS as u64 + 2) * 48_000 {
                return Err(err(format!(
                    "el audio supera el tope declarado de {MAX_SEGUNDOS:.0} s"
                )));
            }
        }
        Ok(())
    }
    fn finish(mut self) -> Result<AudioMedido> {
        if !self.bloque.is_empty() {
            self.medidor.feed(&self.bloque)?;
            self.muestras += self.bloque.len() as u64;
        }
        if self.en_salto > 0 {
            self.rms_saltos
                .push((self.suma_salto / self.en_salto as f64).sqrt() as f32);
        }
        let meter = self.medidor.finish();
        Ok(AudioMedido {
            muestras: self.muestras,
            rms_saltos: self.rms_saltos,
            integrado_lufs: meter.integrated_lufs,
            pico_dbfs: meter.sample_peak_dbfs,
            dc: [meter.left_dc, meter.right_dc],
        })
    }
}

fn decodificar_audio(video: &Path) -> Result<AudioMedido> {
    // Reenrutado por el contrato: WAV PCM nativo exacto; resto
    // (AAC/MP4…), excepción declarada FFmpeg en streaming.
    let decision = douno_media_io::motor::decidir(
        douno_media_io::motor::Operacion::AudioEstereo48,
        video,
        douno_media_io::motor::Solicitud::Auto,
    )
    .map_err(|a| err(a.motivo))?;
    if decision.motor == douno_media_io::motor::Motor::Nativo {
        let (muestras, _) = douno_media_io::motor::audio_estereo48(
            video,
            douno_media_io::motor::Solicitud::Solo(douno_media_io::motor::Motor::Nativo),
        )?;
        if muestras.len() as u64 > (MAX_SEGUNDOS as u64 + 2) * 48_000 {
            return Err(err(format!(
                "el audio supera el tope declarado de {MAX_SEGUNDOS:.0} s"
            )));
        }
        let mut acc = AcumuladorAudio::new();
        for f in &muestras {
            acc.push(*f)?;
        }
        return acc.finish();
    }
    let mut cmd = douno_media_io::ffmpeg();
    cmd.args(["-v", "error", "-nostdin", "-i"])
        .arg(video)
        .args([
            "-map", "0:a:0", "-vn", "-ac", "2", "-ar", "48000", "-f", "f32le", "pipe:1",
        ]);
    let mut acc = AcumuladorAudio::new();
    let mut resto: Vec<u8> = Vec::new();
    decodificar(cmd, |trozo| {
        resto.extend_from_slice(trozo);
        let completos = resto.len() / 8 * 8;
        for c in resto[..completos].chunks_exact(8) {
            acc.push([
                f32::from_le_bytes(c[..4].try_into().unwrap()),
                f32::from_le_bytes(c[4..].try_into().unwrap()),
            ])?;
        }
        resto.drain(..completos);
        Ok(())
    })?;
    acc.finish()
}

/// Comando `corrientes-medir`: mide `video` como `referencia` o
/// `material` y escribe el JSON en `salida` (nunca sobrescribe).
/// Devuelve el JSON completo; si es abstención total devuelve
/// `estado:"abstencion"` con motivos y no crea archivo (el CLI sale con
/// error, como `corrientes-exportar`).
pub fn medir(video: &Path, tipo: &str, salida: &Path) -> Result<Value> {
    if !matches!(tipo, "referencia" | "material") {
        return Err(err("corrientes-medir: tipo referencia o material"));
    }
    if salida.exists() {
        return Err(err(format!(
            "corrientes-medir: {} ya existe; nunca sobrescribe salidas",
            salida.display()
        )));
    }
    let sha256 = douno_media_io::hash(video)?;
    let evidencia_base = |abstenciones: Vec<String>| {
        json!({
            "fuente": video.display().to_string(),
            "sha256": sha256,
            "tipo": tipo,
            "metodo": {
                "video": format!("motor nuestro por defecto (Y4M nativo rgb24; resto excepción FFmpeg fps={FPS_MUESTREO} scale={ANCHO}x{ALTO} rgb24); cortes/planos con analyze_reference (style-reference); paleta mediana por canal sRGB->lineal sobre píxeles muestreados"),
                "audio": "motor nuestro por defecto (WAV PCM nativo exacto; resto excepción FFmpeg estéreo 48 kHz en streaming); LUFS/pico/DC con StreamingMeter BS.1770; RMS por saltos de 20 ms para pausas/onsets/actividad (criterio voice-detect)",
                "candidatos": "rejilla 0,5 s + beats/frases medidos + cortes detectados (fusión <0,1 s: corte>frase>beat>rejilla, candidato en la muestra exacta ganadora); confianza 0,5 rejilla, 0,65 beat, 0,8 frase, 0,6+0,4·salto en corte; distancia_beat al beat medido (sin tempo: al onset; sin onsets: neutra declarada); diálogo protegido = interior de actividad modulada",
                "resolucion_corte_muestras": muestras_por_frame(),
                "tope_segundos": MAX_SEGUNDOS,
            },
            "abstenciones": abstenciones,
        })
    };
    let abstencion = |motivos: Vec<String>| {
        json!({
            "estado": "abstencion",
            "publicado": false,
            "motivos_abstencion": motivos,
            "evidencia": evidencia_base(Vec::new()),
        })
    };
    let sonda = match sondear(video) {
        Ok(s) => s,
        Err(e) => return Ok(abstencion(vec![e.to_string()])),
    };
    if sonda.duracion_s > MAX_SEGUNDOS {
        return Ok(abstencion(vec![format!(
            "duración medida {:.1} s supera el tope declarado de {MAX_SEGUNDOS:.0} s; mide un extracto",
            sonda.duracion_s
        )]));
    }
    if matches!(sonda.transferencia.as_str(), "smpte2084" | "arib-std-b67") {
        return Ok(abstencion(vec![format!(
            "transferencia HDR ({}) ; la paleta mediana lineal no es medible sin tone mapping declarado",
            sonda.transferencia
        )]));
    }
    if tipo == "material" && !sonda.tiene_audio {
        return Ok(abstencion(vec![
            "el material no tiene pista de audio; LUFS, pico y DC no se inventan".into(),
        ]));
    }
    let frames_rgb = match decodificar_video(video) {
        Ok(f) => f,
        Err(e) => return Ok(abstencion(vec![e.to_string()])),
    };
    let audio = if sonda.tiene_audio {
        match decodificar_audio(video) {
            Ok(a) => Some(a),
            Err(e) => return Ok(abstencion(vec![e.to_string()])),
        }
    } else {
        None
    };
    // La duración declarada es la muestreada de vídeo, no la del
    // contenedor: el priming/padding AAC infla la del contenedor
    // (6,037 s medidos en un sintético de 6,000 s) y los planos
    // saldrían con una cola que ningún fotograma respalda.
    let fotogramas = frames_rgb.len() / (ANCHO * ALTO * 3) as usize;
    let muestreada = fotogramas as u64 * muestras_por_frame();
    let del_contenedor = (sonda.duracion_s * 48_000.).round() as u64;
    let duracion_muestras = if muestreada > 0 {
        del_contenedor.min(muestreada)
    } else {
        del_contenedor
    };
    let senal = SenalMedida {
        frames_rgb,
        audio,
        duracion_muestras,
    };
    let construido = if tipo == "referencia" {
        construir_referencia(&senal)
    } else {
        construir_material(&senal)
    };
    let (mut documento, mut abstenciones) = match construido {
        Ok(v) => v,
        Err(motivos) => return Ok(abstencion(motivos)),
    };
    if del_contenedor > duracion_muestras {
        abstenciones.push(format!(
            "el contenedor declara {del_contenedor} muestras y el vídeo muestreado a {FPS_MUESTREO} fps cubre {duracion_muestras}; se declara la duración muestreada (el exceso suele ser priming/padding de audio, no planos)"
        ));
    }
    if sonda.transferencia == "unknown" || sonda.transferencia == "unspecified" {
        abstenciones.push(
            "color sin metadatos de transferencia: paleta medida asumiendo sRGB/BT.709 en la conversión de FFmpeg a rgb24"
                .into(),
        );
    }
    let mut evidencia = evidencia_base(abstenciones);
    evidencia["mediciones"] = json!({
        "duracion_s": sonda.duracion_s,
        "geometria_fuente": [sonda.ancho, sonda.alto],
        "transferencia_color": sonda.transferencia,
        "tiene_audio": sonda.tiene_audio,
        "fotogramas_muestreados": senal.frames_rgb.len() / (ANCHO * ALTO * 3) as usize,
        "muestras_audio": senal.audio.as_ref().map(|a| a.muestras),
    });
    documento["evidencia"] = evidencia;
    // Escritura create_new: si apareció entre la comprobación y ahora,
    // error en vez de sobrescribir.
    let texto = serde_json::to_string_pretty(&documento)?;
    let mut archivo = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(salida)
        .map_err(|e| {
            err(format!(
                "corrientes-medir: no se pudo crear {} sin sobrescribir: {e}",
                salida.display()
            ))
        })?;
    archivo.write_all(texto.as_bytes())?;
    archivo.write_all(b"\n")?;
    let mut salida_json = documento;
    salida_json["estado"] = json!("medido");
    salida_json["salida"] = json!(salida.display().to_string());
    Ok(salida_json)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Planos sólidos de colores/duraciones conocidos a 5 fps.
    fn frames_planos(planos: &[([u8; 3], usize)]) -> Vec<u8> {
        let mut frames = Vec::new();
        for (color, n) in planos {
            for _ in 0..*n {
                for _ in 0..(ANCHO * ALTO) {
                    frames.extend_from_slice(color);
                }
            }
        }
        frames
    }

    /// Audio medido sintético: ráfagas con pausas (RMS por salto).
    fn audio_rafagas(segundos: usize) -> AudioMedido {
        let saltos = segundos * 50;
        let rms_saltos = (0..saltos)
            .map(|i| {
                let t = i as f64 * 0.02;
                if t % 1.5 < 1.0 {
                    0.15 + 0.05 * (t * 7.).sin() as f32
                } else {
                    0.001
                }
            })
            .collect();
        AudioMedido {
            muestras: segundos as u64 * 48_000,
            rms_saltos,
            integrado_lufs: Some(-21.),
            pico_dbfs: Some(-9.),
            dc: [0.001, -0.001],
        }
    }

    fn senal_demo() -> SenalMedida {
        // 6 s: plano rojo 2 s, verde 1 s, azul 3 s.
        SenalMedida {
            frames_rgb: frames_planos(&[
                ([200, 30, 30], 10),
                ([30, 200, 30], 5),
                ([30, 30, 200], 15),
            ]),
            audio: Some(audio_rafagas(6)),
            duracion_muestras: 6 * 48_000,
        }
    }

    #[test]
    fn referencia_mide_planos_pausas_energia_y_paleta() {
        let (doc, abstenciones) = construir_referencia(&senal_demo()).unwrap();
        assert_eq!(
            doc["ritmo"]["duraciones_plano"],
            json!([96_000, 48_000, 144_000])
        );
        assert_eq!(doc["ritmo"]["energia"].as_array().unwrap().len(), 3);
        let pausas = doc["ritmo"]["pausas"].as_array().unwrap();
        assert!(!pausas.is_empty(), "pausas de 0,5 s medidas: {pausas:?}");
        assert!(pausas.iter().all(|p| p.as_u64().unwrap() >= 12_000));
        // Mediana inferior por canal con verdad conocida: en cada canal
        // el valor 30 ocupa >= la mitad de los fotogramas (R: 20/30,
        // G: 25/30, B: 15/30 exactos) -> lineal(30/255) ~= 0.0130.
        let paleta = doc["paleta"]["mediana_lineal"].as_array().unwrap();
        for canal in paleta {
            assert!(
                (canal.as_f64().unwrap() - 0.01298).abs() < 0.0001,
                "{paleta:?}"
            );
        }
        assert_eq!(doc["duracion"], 288_000);
        assert!(abstenciones.is_empty(), "{abstenciones:?}");
    }

    #[test]
    fn material_mide_candidatos_proteccion_y_medicion() {
        let (doc, abstenciones) = construir_material(&senal_demo()).unwrap();
        let candidatos = doc["candidatos"].as_array().unwrap();
        assert!(
            candidatos.len() >= 11,
            "rejilla 0,5 s en 6 s: {}",
            candidatos.len()
        );
        // El corte detectado a 2 s viaja con confianza alta.
        let corte = candidatos
            .iter()
            .find(|c| c["muestra"] == 96_000)
            .expect("candidato en el corte de 2 s");
        assert!(corte["confianza"].as_f64().unwrap() > 0.8, "{corte}");
        assert!(corte["salto_movimiento"].as_f64().unwrap() > 0.5, "{corte}");
        assert!(corte["repeticion"].as_f64().unwrap() < 0.5, "{corte}");
        // Diálogo protegido dentro de ráfaga, libre al inicio de la
        // pausa (1,0 s, punto de rejilla).
        let en_pausa = candidatos.iter().find(|c| c["muestra"] == 48_000).unwrap();
        assert_eq!(en_pausa["dialogo_protegido"], false, "{en_pausa}");
        assert!(candidatos.iter().any(|c| c["dialogo_protegido"] == true));
        // Onset medido al volver la ráfaga (1,5 s): distancia_beat 0 ahí.
        let onset = candidatos.iter().find(|c| c["muestra"] == 72_000).unwrap();
        assert_eq!(onset["distancia_beat"], 0, "{onset}");
        assert_eq!(doc["medicion"]["integrado_lufs"], -21.);
        assert_eq!(doc["medicion"]["pico_dbfs"], -9.);
        assert_eq!(doc["frases"], json!([]));
        assert!(abstenciones.iter().any(|a| a.contains("frases vacías")));
    }

    /// Click track con verdad conocida: golpes cada 0,5 s (120 BPM)
    /// desde 0,5 s, acento cada 4 golpes (frase de 2 s), 12 s.
    fn senal_clicks() -> SenalMedida {
        let saltos = 12 * 50;
        let mut rms_saltos = vec![0.002f32; saltos];
        for golpe in 1..24usize {
            let salto = golpe * 25;
            rms_saltos[salto] = if golpe % 4 == 1 { 0.45 } else { 0.3 };
            rms_saltos[salto + 1] = 0.08;
        }
        SenalMedida {
            frames_rgb: frames_planos(&[([120, 120, 120], 60)]),
            audio: Some(AudioMedido {
                muestras: 12 * 48_000,
                rms_saltos,
                integrado_lufs: Some(-18.),
                pico_dbfs: Some(-6.),
                dc: [0., 0.],
            }),
            duracion_muestras: 12 * 48_000,
        }
    }

    #[test]
    fn beats_y_frases_medidos_con_verdad_conocida() {
        let senal = senal_clicks();
        let ritmo = ritmo_medido(senal.audio.as_ref().unwrap())
            .expect("click track de 120 BPM tiene tempo medible");
        assert!((ritmo.bpm - 120.).abs() <= 2., "bpm {}", ritmo.bpm);
        assert!(ritmo.confianza >= 0.18, "confianza {}", ritmo.confianza);
        // Cada beat medido cae a ≤1 salto (20 ms) de un golpe real.
        assert!(ritmo.beats.len() >= 20, "beats {:?}", ritmo.beats);
        for beat in &ritmo.beats {
            let resto = beat % 24_000;
            let error_ms = resto.min(24_000 - resto) as f64 / 48.;
            assert!(error_ms <= 20., "beat {beat} a {error_ms:.1} ms del golpe");
        }
        // Frases cada 2 s desde el acento (0,5 s, 2,5 s, …).
        assert!(ritmo.frases.len() >= 4, "frases {:?}", ritmo.frases);
        for frase in &ritmo.frases {
            let resto = (frase + 72_000) % 96_000;
            let error_ms = resto.min(96_000 - resto) as f64 / 48.;
            assert!(
                error_ms <= 20.,
                "frase {frase} a {error_ms:.1} ms del acento"
            );
        }
        // Candidatos sobre el beat exacto y de frase con confianza.
        let (doc, _abstenciones) = construir_material(&senal).unwrap();
        assert_eq!(
            doc["ritmo_medido"]["beats"].as_array().unwrap().len(),
            ritmo.beats.len()
        );
        let candidatos = doc["candidatos"].as_array().unwrap();
        let en_frase = candidatos
            .iter()
            .find(|c| c["muestra"] == ritmo.frases[1])
            .expect("candidato en inicio de frase");
        assert_eq!(en_frase["distancia_beat"], 0, "{en_frase}");
        assert_eq!(en_frase["confianza"], 0.8, "{en_frase}");
        assert!(
            candidatos
                .iter()
                .filter(|c| c["distancia_beat"] == 0)
                .count()
                >= 20,
            "candidatos alineados al beat"
        );
    }

    #[test]
    fn seccion_por_cambio_de_energia_entre_frases() {
        // Click 120 BPM con acento cada 4; energía baja los
        // primeros 6 s y alta después: la sección cae en la frase
        // de 6,5 s (acento), no en cualquier beat.
        let saltos = 12 * 50;
        let mut rms_saltos = vec![0.002f32; saltos];
        for golpe in 1..24usize {
            let salto = golpe * 25;
            let base = if golpe < 13 { 0.12 } else { 0.42 };
            rms_saltos[salto] = if golpe % 4 == 1 { base * 1.4 } else { base };
            rms_saltos[salto + 1] = base * 0.27;
        }
        let audio = AudioMedido {
            muestras: 12 * 48_000,
            rms_saltos,
            integrado_lufs: Some(-18.),
            pico_dbfs: Some(-6.),
            dc: [0., 0.],
        };
        let ritmo = ritmo_medido(&audio).expect("tempo medible");
        assert_eq!(ritmo.secciones.len(), 1, "secciones {:?}", ritmo.secciones);
        let error_ms = ritmo.secciones[0].abs_diff(13 * 24_000) as f64 / 48.;
        assert!(error_ms <= 40., "sección a {error_ms:.1} ms de 6,5 s");
        // Sin cambio de régimen no se inventan secciones.
        let plano = ritmo_medido(senal_clicks().audio.as_ref().unwrap()).unwrap();
        assert!(plano.secciones.is_empty(), "{:?}", plano.secciones);
    }

    #[test]
    fn cortes_propuestos_alineados_al_beat_en_ms() {
        // Referencia de planos de 2 s (la frase) sobre el click
        // track: los cortes que propone la Geodésica caen sobre
        // beats medidos, error en ms acotado por el salto de 20 ms.
        let (material, _) = construir_material(&senal_clicks()).unwrap();
        let referencia = json!({
            "ritmo": {
                "duraciones_plano": [96_000, 96_000, 96_000],
                "pausas": [],
                "energia": [0.5, 0.5, 0.5],
            },
            "paleta": { "mediana_lineal": [0.2, 0.2, 0.2] },
            "duracion": 12 * 48_000,
        });
        let op = crate::primitivas::op_corrientes(&referencia, &material, "horizontal")
            .expect("propuesta de corrientes sobre material con beats");
        let crate::commands::Edit::SetPrimitive { registro } = op else {
            panic!("op de corrientes")
        };
        let cortes = registro.payload["geodesica"]["datos"]["cortes"]
            .as_array()
            .expect("cortes propuestos")
            .clone();
        assert!(!cortes.is_empty(), "sin cortes: {}", registro.payload);
        let beats: Vec<u64> = material["ritmo_medido"]["beats"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b.as_u64().unwrap())
            .collect();
        for corte in &cortes {
            let corte = corte["muestra"].as_u64().unwrap();
            let error_ms = beats.iter().map(|b| b.abs_diff(corte)).min().unwrap() as f64 / 48.;
            assert!(
                error_ms <= 40.,
                "corte {corte} a {error_ms:.1} ms del beat más cercano"
            );
        }
    }

    #[test]
    fn tono_continuo_sin_tempo_no_inventa_beats() {
        let mut senal = senal_clicks();
        senal.audio = Some(AudioMedido {
            rms_saltos: vec![0.2; 600],
            ..senal.audio.take().unwrap()
        });
        assert!(ritmo_medido(senal.audio.as_ref().unwrap()).is_none());
        let (doc, abstenciones) = construir_material(&senal).unwrap();
        assert!(doc["ritmo_medido"].is_null(), "{doc}");
        assert!(
            abstenciones
                .iter()
                .any(|a| a.contains("sin tempo ni onsets")),
            "{abstenciones:?}"
        );
        assert!(
            doc["candidatos"]
                .as_array()
                .unwrap()
                .iter()
                .all(|c| c["distancia_beat"] == 48_000)
        );
    }

    #[test]
    fn json_producido_alimenta_primitivas_corrientes() {
        // Material con tono continuo quieto: sin protección, camino viable.
        let mut material_senal = senal_demo();
        material_senal.audio = Some(AudioMedido {
            rms_saltos: vec![0.004; 300],
            ..audio_rafagas(6)
        });
        let (referencia, _) = construir_referencia(&senal_demo()).unwrap();
        let (material, _) = construir_material(&material_senal).unwrap();
        let op = crate::primitivas::op_corrientes(&referencia, &material, "horizontal")
            .expect("primitivas-corrientes consume el JSON medido sin error");
        let texto = serde_json::to_string(&op).unwrap();
        assert!(texto.contains("corrientes:un-clic"), "{texto}");
    }

    #[test]
    fn abstenciones_con_motivo_sin_inventar() {
        // Material sin audio: abstención total.
        let mut sin_audio = senal_demo();
        sin_audio.audio = None;
        let motivos = construir_material(&sin_audio).unwrap_err();
        assert!(
            motivos[0].contains("no tiene pista de audio"),
            "{motivos:?}"
        );
        // Referencia sin audio: se emite, pausas vacías declaradas.
        let (doc, abstenciones) = construir_referencia(&sin_audio).unwrap();
        assert_eq!(doc["ritmo"]["pausas"], json!([]));
        assert!(
            abstenciones
                .iter()
                .any(|a| a.contains("sin pista de audio"))
        );
        // Vídeo plano: un solo plano, declarado.
        let plano = SenalMedida {
            frames_rgb: frames_planos(&[([120, 120, 120], 25)]),
            audio: Some(audio_rafagas(5)),
            duracion_muestras: 5 * 48_000,
        };
        let (doc, abstenciones) = construir_referencia(&plano).unwrap();
        assert_eq!(doc["ritmo"]["duraciones_plano"], json!([240_000]));
        assert!(
            abstenciones
                .iter()
                .any(|a| a.contains("sin cortes detectables"))
        );
        // Sin fotogramas: abstención total.
        let vacia = SenalMedida {
            frames_rgb: Vec::new(),
            audio: None,
            duracion_muestras: 0,
        };
        assert!(construir_referencia(&vacia).is_err());
    }

    #[test]
    fn sonda_nativa_respeta_la_pista_de_audio_medida() {
        // Regresión: HEVC+AAC en la tabla medida sondea nativo con
        // tiene_audio=true; la sonda lo descartaba y corrientes-medir
        // se abstenía diciendo «no tiene pista de audio».
        let probe = douno_media_io::motor::ProbeNativo {
            formato: "mp4",
            duracion_muestras: 4 * 48_000,
            tiene_audio: true,
            tiene_video: true,
            ancho: Some(320),
            alto: Some(180),
            fps_num: None,
            fps_den: None,
            cuadros: Some(120),
            canales: None,
            solo_cabecera: false,
            reconocimiento: None,
        };
        let sonda = sonda_desde_probe(&probe).expect("probe completo con vídeo");
        assert!(sonda.tiene_audio, "la pista AAC medida no se niega");
        assert_eq!(sonda.duracion_s, 4.);
        assert_eq!((sonda.ancho, sonda.alto), (320, 180));
        // Y4M sin audio sigue sin audio: no se inventa pista.
        let mut sin_audio = probe.clone();
        sin_audio.tiene_audio = false;
        assert!(!sonda_desde_probe(&sin_audio).unwrap().tiene_audio);
        // Solo cabecera: no afirma pistas, manda ffprobe.
        let mut cabecera = probe.clone();
        cabecera.solo_cabecera = true;
        assert!(sonda_desde_probe(&cabecera).is_none());
        // Sin vídeo no hay planos ni paleta que medir por esta ruta.
        let mut solo_audio = probe;
        solo_audio.tiene_video = false;
        assert!(sonda_desde_probe(&solo_audio).is_none());
    }

    /// E2E con FFmpeg real: planos de colores/duraciones conocidos y
    /// ráfagas de audio; el JSON alimenta primitivas-corrientes y la
    /// salida nunca se sobrescribe. Ignorada por defecto (exige ffmpeg
    /// en el PATH, como el resto de E2E de superficie).
    #[test]
    #[ignore = "exige ffmpeg/ffprobe en el PATH"]
    fn e2e_ffmpeg_mide_video_sintetico_con_verdad_conocida() {
        let dir = std::env::temp_dir().join(format!("corrientes-medir-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let video = dir.join("sintetico.mp4");
        let estado = Command::new("ffmpeg")
            .args(["-v", "error", "-nostdin", "-y"])
            .args(["-f", "lavfi", "-i", "color=c=0xC84028:s=320x180:r=30:d=2"])
            .args(["-f", "lavfi", "-i", "color=c=0x28C864:s=320x180:r=30:d=1"])
            .args(["-f", "lavfi", "-i", "color=c=0x2840C8:s=320x180:r=30:d=3"])
            .args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=6"])
            .args([
                "-filter_complex",
                "[0:v][1:v][2:v]concat=n=3:v=1:a=0[v];[3:a]volume=0.3:enable='lt(mod(t,1.5),1)',volume=0:enable='gte(mod(t,1.5),1)',aformat=channel_layouts=stereo[a]",
                "-map", "[v]", "-map", "[a]", "-c:v", "libx264", "-preset", "ultrafast",
                "-c:a", "aac",
            ])
            .arg(&video)
            .status()
            .unwrap();
        assert!(estado.success());
        let salida_ref = dir.join("referencia.json");
        let doc = medir(&video, "referencia", &salida_ref).unwrap();
        assert_eq!(doc["estado"], "medido", "{doc}");
        assert_eq!(
            doc["ritmo"]["duraciones_plano"],
            json!([96_000, 48_000, 144_000]),
            "{doc}"
        );
        assert!(doc["evidencia"]["sha256"].as_str().unwrap().len() == 64);
        // Nunca sobrescribe.
        assert!(medir(&video, "referencia", &salida_ref).is_err());
        let salida_mat = dir.join("material.json");
        let mat = medir(&video, "material", &salida_mat).unwrap();
        assert_eq!(mat["estado"], "medido", "{mat}");
        assert!(mat["medicion"]["integrado_lufs"].as_f64().is_some());
        assert!(!mat["candidatos"].as_array().unwrap().is_empty());
        // El par producido alimenta primitivas-corrientes sin error.
        let referencia: Value =
            serde_json::from_str(&fs::read_to_string(&salida_ref).unwrap()).unwrap();
        let material: Value =
            serde_json::from_str(&fs::read_to_string(&salida_mat).unwrap()).unwrap();
        crate::primitivas::op_corrientes(&referencia, &material, "horizontal")
            .expect("el JSON medido de un vídeo real alimenta las corrientes");
        // Regresión HEVC+AAC: el probe nativo ve la pista AAC y
        // corrientes-medir ya no se abstiene negándola; mide de
        // verdad (LUFS presente, candidatos, tiene_audio=true).
        let hevc = dir.join("hevc-aac.mp4");
        let estado = Command::new("ffmpeg")
            .args(["-v", "error", "-nostdin", "-y"])
            .args(["-f", "lavfi", "-i", "color=c=0xC84028:s=320x180:r=30:d=2"])
            .args(["-f", "lavfi", "-i", "color=c=0x2840C8:s=320x180:r=30:d=2"])
            .args([
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=4",
            ])
            .args([
                "-filter_complex",
                "[0:v][1:v]concat=n=2:v=1:a=0[v];[2:a]volume=0.3,aformat=channel_layouts=stereo[a]",
                "-map",
                "[v]",
                "-map",
                "[a]",
                "-c:v",
                "libx265",
                "-preset",
                "ultrafast",
                "-x265-params",
                "log-level=none",
                "-c:a",
                "aac",
            ])
            .arg(&hevc)
            .status()
            .unwrap();
        assert!(estado.success());
        let salida_hevc = dir.join("material-hevc.json");
        let mat_hevc = medir(&hevc, "material", &salida_hevc).unwrap();
        assert_eq!(mat_hevc["estado"], "medido", "{mat_hevc}");
        assert_eq!(
            mat_hevc["evidencia"]["mediciones"]["tiene_audio"], true,
            "{mat_hevc}"
        );
        assert!(mat_hevc["medicion"]["integrado_lufs"].as_f64().is_some());
        assert!(!mat_hevc["candidatos"].as_array().unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
