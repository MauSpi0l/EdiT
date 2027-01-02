//! Pipeline EdiT Voice listo para corpus real autorizado.
//!
//! Etapas ejecutables hoy, sin inventar corpus ni pesos:
//! 1. **Ingesta**: WAV (PCM16/24, float32) → mono f32, estadísticas
//!    y SHA-256 propio verificado contra el manifiesto de corpus
//!    autorizado ([`crate::corpus::ManifiestoCorpus`]: licencia y
//!    consentimiento por entrada; sin eso no se entrena).
//! 2. **Alineación**: fonemas del frontal G2P español contra la
//!    energía del audio, programación dinámica monotónica (cada
//!    fonema ≥1 trama de 10 ms), con confianza declarada.
//! 3. **Entrenamiento base**: modelo entrenable real y pequeño
//!    (duración media y energía por fonema, F0 mediano por
//!    autocorrelación) ajustado solo con entradas que pasan el
//!    manifiesto. Es la línea base medible del pipeline, **no** el
//!    modelo neuronal 15–40 M: ese sigue absteniendo nombrado
//!    hasta tener corpus autorizado suficiente y cómputo
//!    declarado ([`crate::corpus::plan_entrenamiento`]).
//! 4. **Pesos**: serialización con manifiesto (huella de corpus,
//!    licencia) y cuantización INT8/INT4 real del codec existente
//!    ([`crate::corpus::cuantizar`]); carga verifica huella y
//!    precisión antes de sintetizar. Sin manifiesto válido no hay
//!    carga: procedencia no opcional.
//! 5. **Síntesis y medición**: formantes con duraciones aprendidas
//!    mientras no exista el modelo neuronal; inteligibilidad
//!    WER/CER ([`crate::corpus::medir_inteligibilidad`]) y latencia
//!    medidas, nunca MOS inventado.

use crate::corpus::{
    EntradaCorpus, ManifiestoCorpus, PrecisionPeso, TensorCuantizado, cuantizar, descuantizar,
};
use crate::voz::{Fonema, SegmentoVoz, g2p_es, render_formante};
use serde::{Deserialize, Serialize};

// ------------------------------------------------------------ SHA-256
/// SHA-256 propio (sin dependencia nueva en este crate) para
/// verificar el audio ingerido contra `audio_sha256` del
/// manifiesto. Verificado contra vectores conocidos en tests.
pub fn sha256_hex(datos: &[u8]) -> String {
    let mut h = Sha256::new();
    h.actualizar(datos);
    h.finalizar_hex()
}

/// SHA-256 incremental propio: verificar archivos grandes
/// (modelo Kokoro ~92 MB) sin cargarlos enteros en memoria.
pub struct Sha256 {
    h: [u32; 8],
    bloque: [u8; 64],
    en_bloque: usize,
    total: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub fn new() -> Self {
        Self {
            h: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            bloque: [0; 64],
            en_bloque: 0,
            total: 0,
        }
    }

    pub fn actualizar(&mut self, mut datos: &[u8]) {
        self.total = self.total.wrapping_add(datos.len() as u64);
        if self.en_bloque > 0 {
            let falta = 64 - self.en_bloque;
            let toma = falta.min(datos.len());
            self.bloque[self.en_bloque..self.en_bloque + toma].copy_from_slice(&datos[..toma]);
            self.en_bloque += toma;
            datos = &datos[toma..];
            if self.en_bloque == 64 {
                let bloque = self.bloque;
                comprimir_sha256(&mut self.h, &bloque);
                self.en_bloque = 0;
            }
        }
        while datos.len() >= 64 {
            let (bloque, resto) = datos.split_at(64);
            comprimir_sha256(&mut self.h, bloque);
            datos = resto;
        }
        if !datos.is_empty() {
            self.bloque[..datos.len()].copy_from_slice(datos);
            self.en_bloque = datos.len();
        }
    }

    pub fn finalizar_hex(mut self) -> String {
        let bits = self.total.wrapping_mul(8);
        self.actualizar(&[0x80]);
        while self.en_bloque != 56 {
            self.actualizar(&[0]);
        }
        // Longitud sin contar el relleno: actualizar() sumó a total,
        // pero bits ya quedó fijado antes del relleno.
        let len = bits.to_be_bytes();
        // Evita que actualizar vuelva a tocar en_bloque tras cerrar:
        // en_bloque==56 y entran 8 bytes exactos -> un bloque final.
        self.actualizar(&len);
        self.h.iter().map(|v| format!("{v:08x}")).collect()
    }
}

fn comprimir_sha256(h: &mut [u32; 8], bloque: &[u8]) {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = u32::from_be_bytes(bloque[i * 4..i * 4 + 4].try_into().unwrap());
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
        (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = hh
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    for (i, v) in [a, b, c, d, e, f, g, hh].iter().enumerate() {
        h[i] = h[i].wrapping_add(*v);
    }
}

// ------------------------------------------------------------ ingesta
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AudioIngerido {
    pub muestras_mono: Vec<f32>,
    pub frecuencia_muestreo: u32,
    pub canales_origen: u16,
    pub rms: f32,
    pub pico: f32,
    /// Fracción de tramas de 10 ms bajo -50 dBFS.
    pub fraccion_silencio: f32,
    pub sha256: String,
}

/// Ingesta WAV acotada: PCM16/24 y float32, mezcla a mono por
/// promedio de canales (declarado, no oculto). Otros formatos
/// abstienen nombrados.
pub fn ingerir_wav(datos: &[u8]) -> Result<AudioIngerido, String> {
    if datos.len() > 512 * 1024 * 1024 {
        return Err("ingesta: WAV fuera de presupuesto (512 MiB)".into());
    }
    if datos.len() < 44 || &datos[0..4] != b"RIFF" || &datos[8..12] != b"WAVE" {
        return Err("ingesta: no es un WAV RIFF; abstención nombrada".into());
    }
    let u16le = |d: &[u8], o: usize| u16::from_le_bytes([d[o], d[o + 1]]);
    let u32le = |d: &[u8], o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
    let (mut formato, mut canales, mut sr, mut bits) = (0u16, 0u16, 0u32, 0u16);
    let mut audio: Option<&[u8]> = None;
    let mut at = 12usize;
    while at + 8 <= datos.len() {
        let id = &datos[at..at + 4];
        let n = u32le(datos, at + 4) as usize;
        let cuerpo = datos
            .get(at + 8..at + 8 + n)
            .ok_or("ingesta: chunk WAV truncado")?;
        match id {
            b"fmt " => {
                if cuerpo.len() < 16 {
                    return Err("ingesta: fmt truncado".into());
                }
                formato = u16le(cuerpo, 0);
                canales = u16le(cuerpo, 2);
                sr = u32le(cuerpo, 4);
                bits = u16le(cuerpo, 14);
            }
            b"data" => audio = Some(cuerpo),
            _ => {}
        }
        at += 8 + n + (n % 2);
    }
    let audio = audio.ok_or("ingesta: WAV sin chunk data")?;
    if canales == 0 || canales > 8 || !(8_000..=192_000).contains(&sr) {
        return Err(format!(
            "ingesta: canales {canales} o frecuencia {sr} fuera de perfil"
        ));
    }
    let bytes_muestra = match (formato, bits) {
        (1, 16) => 2,
        (1, 24) => 3,
        (3, 32) => 4,
        _ => {
            return Err(format!(
                "ingesta: formato WAV {formato}/{bits} bits no soportado (PCM16/24 o float32); abstención nombrada"
            ));
        }
    };
    let trama = bytes_muestra * canales as usize;
    if audio.len() % trama != 0 {
        return Err("ingesta: data no múltiplo de la trama".into());
    }
    let mut mono = Vec::with_capacity(audio.len() / trama);
    for cuadro in audio.chunks_exact(trama) {
        let mut suma = 0.0f32;
        for canal in 0..canales as usize {
            let m = &cuadro[canal * bytes_muestra..(canal + 1) * bytes_muestra];
            suma += match (formato, bits) {
                (1, 16) => i16::from_le_bytes(m.try_into().unwrap()) as f32 / 32768.0,
                (1, 24) => {
                    let v = i32::from_le_bytes([0, m[0], m[1], m[2]]) >> 8;
                    v as f32 / 8_388_608.0
                }
                _ => f32::from_le_bytes(m.try_into().unwrap()),
            };
        }
        let v = suma / canales as f32;
        if !v.is_finite() {
            return Err("ingesta: muestra no finita".into());
        }
        mono.push(v.clamp(-1.0, 1.0));
    }
    if mono.is_empty() {
        return Err("ingesta: audio vacío".into());
    }
    let rms = (mono.iter().map(|v| v * v).sum::<f32>() / mono.len() as f32).sqrt();
    let pico = mono.iter().fold(0.0f32, |a, v| a.max(v.abs()));
    let trama10 = (sr / 100).max(1) as usize;
    let tramas: Vec<&[f32]> = mono.chunks(trama10).collect();
    let silenciosas = tramas
        .iter()
        .filter(|t| (t.iter().map(|v| v * v).sum::<f32>() / t.len() as f32).sqrt() < 0.0032)
        .count();
    Ok(AudioIngerido {
        fraccion_silencio: silenciosas as f32 / tramas.len().max(1) as f32,
        muestras_mono: mono,
        frecuencia_muestreo: sr,
        canales_origen: canales,
        rms,
        pico,
        sha256: sha256_hex(datos),
    })
}

/// Verifica una entrada del manifiesto contra el WAV ingerido:
/// hash exacto, frecuencia y duración declaradas. Sin coincidencia
/// no entra al entrenamiento (procedencia, no confianza).
pub fn verificar_entrada(entrada: &EntradaCorpus, audio: &AudioIngerido) -> Result<(), String> {
    if entrada.audio_sha256 != audio.sha256 {
        return Err(format!(
            "entrada «{}»: SHA-256 del audio no coincide con el manifiesto",
            entrada.id
        ));
    }
    if entrada.frecuencia_muestreo != audio.frecuencia_muestreo {
        return Err(format!(
            "entrada «{}»: frecuencia {} ≠ {} del WAV",
            entrada.id, entrada.frecuencia_muestreo, audio.frecuencia_muestreo
        ));
    }
    if entrada.duracion_muestras != audio.muestras_mono.len() as u64 {
        return Err(format!(
            "entrada «{}»: duración declarada {} ≠ {} muestras ingeridas",
            entrada.id,
            entrada.duracion_muestras,
            audio.muestras_mono.len()
        ));
    }
    Ok(())
}

// ------------------------------------------------------------ alineación
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SegmentoAlineado {
    pub fonema: Fonema,
    pub inicio_muestra: u64,
    pub fin_muestra: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Alineacion {
    pub segmentos: Vec<SegmentoAlineado>,
    /// 0..=1: separación energía/silencio conseguida; baja =
    /// alineación dudosa, se declara y la entrada puede excluirse.
    pub confianza: f32,
}

/// Alineación monotónica fonema-audio por DP sobre energía en
/// tramas de 10 ms: vocales/sonoras prefieren energía alta,
/// silencio prefiere energía baja, el resto es neutro con coste
/// por desviarse de la duración base del fonema.
pub fn alinear(texto: &str, audio: &AudioIngerido) -> Result<Alineacion, String> {
    let fonemas: Vec<Fonema> = g2p_es(texto).into_iter().map(|(f, _)| f).collect();
    if fonemas.is_empty() {
        return Err("alineación: texto sin fonemas".into());
    }
    let trama = (audio.frecuencia_muestreo / 100).max(1) as usize;
    let energias: Vec<f32> = audio
        .muestras_mono
        .chunks(trama)
        .map(|t| (t.iter().map(|v| v * v).sum::<f32>() / t.len() as f32).sqrt())
        .collect();
    let (n, m) = (fonemas.len(), energias.len());
    if m < n {
        return Err(format!(
            "alineación: {m} tramas para {n} fonemas; audio demasiado corto"
        ));
    }
    if n > 10_000 || m > 360_000 {
        return Err("alineación: fuera de presupuesto (texto/audio)".into());
    }
    let max_e = energias.iter().fold(0.0f32, |a, v| a.max(*v)).max(1e-6);
    let coste = |f: Fonema, trama_i: usize| -> f32 {
        let e = energias[trama_i] / max_e;
        match f {
            Fonema::Silencio => e * 2.0,
            f if f.es_vocal() => (1.0 - e) * 1.5,
            _ => (0.5 - e).abs() * 0.5,
        }
    };
    // DP: dp[i][j] = coste mínimo de i fonemas en j tramas.
    let inf = f32::INFINITY;
    let mut dp = vec![vec![inf; m + 1]; n + 1];
    let mut desde = vec![vec![0usize; m + 1]; n + 1];
    dp[0][0] = 0.0;
    for i in 1..=n {
        let base_tramas = (fonemas[i - 1].duracion_base_ms() / 10.0).max(1.0);
        for j in i..=(m - (n - i)) {
            // El fonema i ocupa tramas k..j (k<j, ≥1 trama).
            let mut mejor = inf;
            let mut mejor_k = i - 1;
            let mut acumulado = 0.0f32;
            for k in (i - 1..j).rev() {
                acumulado += coste(fonemas[i - 1], k);
                if dp[i - 1][k].is_infinite() {
                    continue;
                }
                let dur = (j - k) as f32;
                let desvio = ((dur - base_tramas) / base_tramas).powi(2) * 0.25;
                let total = dp[i - 1][k] + acumulado + desvio;
                if total < mejor {
                    mejor = total;
                    mejor_k = k;
                }
            }
            dp[i][j] = mejor;
            desde[i][j] = mejor_k;
        }
    }
    if dp[n][m].is_infinite() {
        return Err("alineación: sin camino monotónico".into());
    }
    let mut cortes = vec![0usize; n + 1];
    cortes[n] = m;
    let mut j = m;
    for i in (1..=n).rev() {
        j = desde[i][j];
        cortes[i - 1] = j;
    }
    let segmentos: Vec<SegmentoAlineado> = fonemas
        .iter()
        .enumerate()
        .map(|(i, f)| SegmentoAlineado {
            fonema: *f,
            inicio_muestra: (cortes[i] * trama) as u64,
            fin_muestra: ((cortes[i + 1] * trama) as u64).min(audio.muestras_mono.len() as u64),
        })
        .collect();
    let confianza = (1.0 - dp[n][m] / (m as f32 * 1.5)).clamp(0.0, 1.0);
    Ok(Alineacion {
        segmentos,
        confianza,
    })
}

/// F0 mediano por autocorrelación en tramas sonoras (50–400 Hz).
/// `None` si no hay periodicidad clara: no se inventa un tono.
pub fn f0_mediano(audio: &AudioIngerido) -> Option<f32> {
    let sr = audio.frecuencia_muestreo as usize;
    let ventana = sr / 25; // 40 ms
    if audio.muestras_mono.len() < ventana * 2 {
        return None;
    }
    let (min_lag, max_lag) = (sr / 400, sr / 50);
    let mut estimaciones = Vec::new();
    for inicio in (0..audio.muestras_mono.len() - ventana).step_by(ventana) {
        let t = &audio.muestras_mono[inicio..inicio + ventana];
        let energia: f32 = t.iter().map(|v| v * v).sum();
        if energia / (ventana as f32) < 0.001 {
            continue;
        }
        let (mut mejor_lag, mut mejor) = (0usize, 0.0f32);
        for lag in min_lag..=max_lag.min(ventana / 2) {
            let corr: f32 = t[..ventana - lag]
                .iter()
                .zip(&t[lag..])
                .map(|(a, b)| a * b)
                .sum::<f32>()
                / energia;
            if corr > mejor {
                mejor = corr;
                mejor_lag = lag;
            }
        }
        if mejor > 0.5 && mejor_lag > 0 {
            estimaciones.push(sr as f32 / mejor_lag as f32);
        }
    }
    if estimaciones.is_empty() {
        return None;
    }
    estimaciones.sort_by(|a, b| a.total_cmp(b));
    Some(estimaciones[estimaciones.len() / 2])
}

// ------------------------------------------------------------ entrenamiento base
pub const FONEMAS: [Fonema; 25] = [
    Fonema::A,
    Fonema::E,
    Fonema::I,
    Fonema::O,
    Fonema::U,
    Fonema::P,
    Fonema::B,
    Fonema::T,
    Fonema::D,
    Fonema::K,
    Fonema::G,
    Fonema::F,
    Fonema::S,
    Fonema::X,
    Fonema::M,
    Fonema::N,
    Fonema::Ny,
    Fonema::L,
    Fonema::R,
    Fonema::Rr,
    Fonema::Ch,
    Fonema::Y,
    Fonema::W,
    Fonema::Silencio,
    Fonema::A,
];

fn indice_fonema(f: Fonema) -> usize {
    FONEMAS[..24].iter().position(|x| *x == f).unwrap_or(23)
}

/// Modelo base entrenado: duración (ms) y energía media por
/// fonema + F0 mediano del corpus. Línea base medible del
/// pipeline; no es el modelo neuronal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModeloBaseVoz {
    pub duracion_ms: [f32; 24],
    pub energia: [f32; 24],
    pub conteo: [u32; 24],
    pub f0_mediano_hz: f32,
    pub entradas_usadas: usize,
    pub entradas_excluidas: usize,
}

/// Entrena el modelo base solo con entradas del manifiesto que
/// verifican hash/duración y alinean con confianza ≥0,35. El
/// manifiesto completo debe validar (licencia/consentimiento);
/// si no, abstención con todos los motivos.
pub fn entrenar_base(
    manifiesto: &ManifiestoCorpus,
    audios: &[(String, AudioIngerido)],
) -> Result<ModeloBaseVoz, Vec<String>> {
    manifiesto.validar()?;
    let mut suma_dur = [0.0f64; 24];
    let mut suma_energia = [0.0f64; 24];
    let mut conteo = [0u32; 24];
    let mut f0s = Vec::new();
    let (mut usadas, mut excluidas) = (0usize, 0usize);
    for entrada in &manifiesto.entradas {
        let Some((_, audio)) = audios.iter().find(|(id, _)| id == &entrada.id) else {
            excluidas += 1;
            continue;
        };
        if verificar_entrada(entrada, audio).is_err() {
            excluidas += 1;
            continue;
        }
        let Ok(alineacion) = alinear(&entrada.texto, audio) else {
            excluidas += 1;
            continue;
        };
        if alineacion.confianza < 0.35 {
            excluidas += 1;
            continue;
        }
        usadas += 1;
        if let Some(f0) = f0_mediano(audio) {
            f0s.push(f0);
        }
        for seg in &alineacion.segmentos {
            let i = indice_fonema(seg.fonema);
            let muestras = seg.fin_muestra.saturating_sub(seg.inicio_muestra) as f64;
            suma_dur[i] += muestras * 1000.0 / audio.frecuencia_muestreo as f64;
            let trozo = &audio.muestras_mono[seg.inicio_muestra as usize..seg.fin_muestra as usize];
            if !trozo.is_empty() {
                suma_energia[i] +=
                    (trozo.iter().map(|v| v * v).sum::<f32>() / trozo.len() as f32).sqrt() as f64;
            }
            conteo[i] += 1;
        }
    }
    if usadas == 0 {
        return Err(vec![
            "entrenamiento base: ninguna entrada verificó y alineó; no se finge un modelo".into(),
        ]);
    }
    let mut duracion_ms = [0.0f32; 24];
    let mut energia = [0.0f32; 24];
    for i in 0..24 {
        if conteo[i] > 0 {
            duracion_ms[i] = (suma_dur[i] / conteo[i] as f64) as f32;
            energia[i] = (suma_energia[i] / conteo[i] as f64) as f32;
        } else {
            // Sin datos del fonema: duración base del frontal,
            // declarado por conteo 0, no aprendido en silencio.
            duracion_ms[i] = FONEMAS[i].duracion_base_ms();
        }
    }
    f0s.sort_by(|a, b| a.total_cmp(b));
    Ok(ModeloBaseVoz {
        duracion_ms,
        energia,
        conteo,
        f0_mediano_hz: if f0s.is_empty() {
            120.0
        } else {
            f0s[f0s.len() / 2]
        },
        entradas_usadas: usadas,
        entradas_excluidas: excluidas,
    })
}

// ------------------------------------------------------------ pesos
/// Paquete de pesos del modelo base con procedencia: huella del
/// corpus autorizado y precisión de cuantización. Sin huella
/// válida no carga.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaquetePesosVoz {
    pub nombre: String,
    pub huella_corpus: String,
    pub licencia_corpus: String,
    pub precision: PrecisionPeso,
    /// Un tensor por campo: mezclar duraciones (~100 ms), energías
    /// (~0,3) y F0 en un grupo arruinaría la escala INT4.
    pub tensor_duracion: TensorCuantizado,
    pub tensor_energia: TensorCuantizado,
    pub f0_mediano_hz: f32,
    pub conteo: [u32; 24],
    pub entradas_usadas: usize,
}

pub fn empaquetar_pesos(
    modelo: &ModeloBaseVoz,
    manifiesto: &ManifiestoCorpus,
    precision: PrecisionPeso,
) -> Result<PaquetePesosVoz, Vec<String>> {
    manifiesto.validar()?;
    let tensor_duracion = cuantizar(&modelo.duracion_ms, precision).map_err(|e| vec![e])?;
    let tensor_energia = cuantizar(&modelo.energia, precision).map_err(|e| vec![e])?;
    Ok(PaquetePesosVoz {
        nombre: manifiesto.nombre.clone(),
        huella_corpus: manifiesto.huella(),
        licencia_corpus: format!(
            "{:?}",
            manifiesto
                .entradas
                .first()
                .map(|e| e.licencia)
                .unwrap_or(crate::corpus::LicenciaCorpus::Desconocida)
        ),
        precision,
        tensor_duracion,
        tensor_energia,
        f0_mediano_hz: modelo.f0_mediano_hz,
        conteo: modelo.conteo,
        entradas_usadas: modelo.entradas_usadas,
    })
}

/// Carga verificando procedencia contra el manifiesto esperado:
/// huella distinta = abstención, nunca reinterpretación.
pub fn cargar_pesos(
    paquete: &PaquetePesosVoz,
    manifiesto_esperado: &ManifiestoCorpus,
) -> Result<ModeloBaseVoz, String> {
    if paquete.huella_corpus != manifiesto_esperado.huella() {
        return Err(
            "carga de pesos: huella de corpus no coincide con el manifiesto autorizado; abstención"
                .into(),
        );
    }
    let duraciones = descuantizar(&paquete.tensor_duracion);
    let energias = descuantizar(&paquete.tensor_energia);
    if duraciones.len() != 24
        || energias.len() != 24
        || duraciones.iter().chain(&energias).any(|v| !v.is_finite())
        || !paquete.f0_mediano_hz.is_finite()
    {
        return Err("carga de pesos: tensor con forma inválida".into());
    }
    let mut duracion_ms = [0.0f32; 24];
    let mut energia = [0.0f32; 24];
    duracion_ms.copy_from_slice(&duraciones);
    energia.copy_from_slice(&energias);
    Ok(ModeloBaseVoz {
        duracion_ms,
        energia,
        conteo: paquete.conteo,
        f0_mediano_hz: paquete.f0_mediano_hz,
        entradas_usadas: paquete.entradas_usadas,
        entradas_excluidas: 0,
    })
}

// ------------------------------------------------------------ síntesis + medición
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SintesisMedida {
    pub muestras: Vec<f32>,
    pub frecuencia_muestreo: u32,
    pub latencia_ms: f64,
    /// Duración de audio por segundo de cómputo (>1 = más rápido
    /// que tiempo real en esta máquina; medido, no prometido).
    pub factor_tiempo_real: f64,
}

/// Sintetiza con formantes y duraciones/F0 aprendidos (mientras
/// el modelo neuronal abstiene) y mide la latencia real.
pub fn sintetizar_base(modelo: &ModeloBaseVoz, texto: &str, semilla: u64) -> SintesisMedida {
    let inicio = std::time::Instant::now();
    let mut segmentos = Vec::new();
    let mut cursor = 0u64;
    for (fonema, tonica) in g2p_es(texto) {
        let i = indice_fonema(fonema);
        let ms = if modelo.conteo[i] > 0 {
            modelo.duracion_ms[i]
        } else {
            fonema.duracion_base_ms()
        }
        .clamp(10.0, 600.0);
        let duracion = (ms * crate::SR as f32 / 1000.0) as u64;
        segmentos.push(SegmentoVoz {
            fonema,
            inicio: cursor,
            duracion,
            f0: modelo.f0_mediano_hz * if tonica { 1.12 } else { 1.0 },
            enfasis: if tonica { 1.2 } else { 1.0 },
        });
        cursor += duracion;
    }
    let muestras = render_formante(&segmentos, semilla);
    let latencia_ms = inicio.elapsed().as_secs_f64() * 1000.0;
    let segundos_audio = muestras.len() as f64 / crate::SR as f64;
    SintesisMedida {
        muestras,
        frecuencia_muestreo: crate::SR,
        latencia_ms,
        factor_tiempo_real: if latencia_ms > 0.0 {
            segundos_audio / (latencia_ms / 1000.0)
        } else {
            0.0
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::corpus::{Consentimiento, LicenciaCorpus};

    fn wav_pcm16(muestras: &[f32], sr: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let datos: Vec<u8> = muestras
            .iter()
            .flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
            .collect();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + datos.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&sr.to_le_bytes());
        out.extend_from_slice(&(sr * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(datos.len() as u32).to_le_bytes());
        out.extend_from_slice(&datos);
        out
    }

    #[test]
    fn sha256_vectores_conocidos() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    fn corpus_sintetico() -> (ManifiestoCorpus, Vec<(String, AudioIngerido)>) {
        // Corpus sintético consentido para probar el pipeline:
        // tono con envolvente por sílaba, texto declarado. No es
        // corpus real ni se presenta como tal.
        let sr = crate::SR;
        let textos = [
            ("hablante-a", "hola mundo"),
            ("hablante-b", "la casa roja"),
            ("hablante-c", "buenas tardes"),
        ];
        let mut entradas = Vec::new();
        let mut audios = Vec::new();
        for (i, (hablante, texto)) in textos.iter().enumerate() {
            let n_fonemas = g2p_es(texto).len();
            let muestras: Vec<f32> = (0..sr as usize)
                .map(|n| {
                    let t = n as f32 / sr as f32;
                    let silaba = ((n * n_fonemas) / sr as usize) as f32;
                    let envolvente = 0.4 + 0.3 * (silaba * 1.7).sin().abs();
                    envolvente * (std::f32::consts::TAU * (110.0 + i as f32 * 20.0) * t).sin()
                })
                .collect();
            let wav = wav_pcm16(&muestras, sr);
            let audio = ingerir_wav(&wav).unwrap();
            entradas.push(EntradaCorpus {
                id: format!("entrada-{i}"),
                hablante: hablante.to_string(),
                texto: texto.to_string(),
                audio_sha256: audio.sha256.clone(),
                duracion_muestras: audio.muestras_mono.len() as u64,
                frecuencia_muestreo: sr,
                idioma: "es".into(),
                licencia: LicenciaCorpus::PropiaAutorizada,
                consentimiento: Consentimiento {
                    grabacion: true,
                    entrenamiento: true,
                    clonacion: false,
                    uso_comercial: true,
                },
            });
            audios.push((format!("entrada-{i}"), audio));
        }
        (
            ManifiestoCorpus {
                nombre: "corpus-sintetico-pipeline".into(),
                version: 1,
                uso_comercial: true,
                entradas,
            },
            audios,
        )
    }

    #[test]
    fn pipeline_completo_corpus_a_pesos_a_sintesis() {
        let (manifiesto, audios) = corpus_sintetico();
        // Ingesta + verificación + alineación.
        for entrada in &manifiesto.entradas {
            let audio = &audios.iter().find(|(id, _)| id == &entrada.id).unwrap().1;
            verificar_entrada(entrada, audio).unwrap();
            let alineacion = alinear(&entrada.texto, audio).unwrap();
            assert_eq!(alineacion.segmentos.len(), g2p_es(&entrada.texto).len());
            assert!(alineacion.confianza > 0.35, "{}", alineacion.confianza);
            // Monotónica y contigua.
            for par in alineacion.segmentos.windows(2) {
                assert_eq!(par[0].fin_muestra, par[1].inicio_muestra);
            }
        }
        assert!(f0_mediano(&audios[0].1).is_some());
        // Entrenamiento base.
        let modelo = entrenar_base(&manifiesto, &audios).unwrap();
        assert_eq!(modelo.entradas_usadas, 3);
        assert!(modelo.f0_mediano_hz > 80.0 && modelo.f0_mediano_hz < 200.0);
        // Pesos INT8 e INT4 con procedencia.
        for precision in [PrecisionPeso::Int8, PrecisionPeso::Int4] {
            let paquete = empaquetar_pesos(&modelo, &manifiesto, precision).unwrap();
            let cargado = cargar_pesos(&paquete, &manifiesto).unwrap();
            // Error medido del codec, no tolerancia inventada:
            // lo cargado debe estar dentro del max_abs medido.
            let error =
                crate::corpus::error_cuantizacion(&modelo.duracion_ms, &paquete.tensor_duracion);
            assert!(error.max_abs > 0.0 || precision == PrecisionPeso::Fp16);
            for i in 0..24 {
                assert!(
                    (cargado.duracion_ms[i] - modelo.duracion_ms[i]).abs() as f64
                        <= error.max_abs + 1e-6,
                    "{precision:?} fonema {i}"
                );
            }
            // Huella ajena: abstención.
            let mut otro = manifiesto.clone();
            otro.entradas[0].audio_sha256 = "f".repeat(64);
            assert!(cargar_pesos(&paquete, &otro).is_err());
        }
        // Síntesis medida.
        let sintesis = sintetizar_base(&modelo, "hola, esto es EdiT", 7);
        assert!(!sintesis.muestras.is_empty());
        assert!(sintesis.latencia_ms >= 0.0);
        assert!(sintesis.factor_tiempo_real > 0.0);
    }

    #[test]
    fn sin_consentimiento_no_entrena() {
        let (mut manifiesto, audios) = corpus_sintetico();
        manifiesto.entradas[0].consentimiento.entrenamiento = false;
        assert!(entrenar_base(&manifiesto, &audios).is_err());
        let (mut manifiesto2, audios2) = corpus_sintetico();
        manifiesto2.entradas[0].licencia = LicenciaCorpus::Desconocida;
        assert!(entrenar_base(&manifiesto2, &audios2).is_err());
    }

    #[test]
    fn ingesta_rechaza_no_wav_y_hash_distinto() {
        assert!(ingerir_wav(b"no es wav").is_err());
        let (manifiesto, audios) = corpus_sintetico();
        let mut entrada = manifiesto.entradas[0].clone();
        entrada.audio_sha256 = "0".repeat(64);
        assert!(verificar_entrada(&entrada, &audios[0].1).is_err());
    }
}
