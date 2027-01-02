//! Preset de entrega nativa + QC sobre el archivo producido, sin
//! FFmpeg: máster Y4M+WAV, MP4 máster (vídeo `raw ` RGB24 + audio
//! PCM `sowt`, ver `formatos`) o secuencia PNG + WAV. El preset
//! aporta el objetivo loudness propio si el journal no fijó otro
//! (el journal manda), y la entrega se abstiene antes de crear
//! archivos si la ruta/extensión no casa con el preset o ya
//! existe la salida. Tras producir, QC reparsea lo producido
//! (parser propio Y4M/WAV/MP4/PNG), mide loudness/true-peak sobre
//! el audio final y hashea cada archivo (SHA-256); si el QC no
//! casa con lo prometido, se retira la salida y se devuelve el
//! motivo, nunca se publica una entrega que no verifica.

use crate::formatos::{
    CueTextoMp4, InfoAudioMp4, InfoTextoMp4, InfoVideoMp4, MuxerMp4, escribir_png, leer_png,
    parsear_mp4, yuv420_a_rgb,
};
use crate::loudness::{MedicionLoudness, ObjetivoLoudness, medir_loudness};
use crate::native::{CueNativo, InformeNativo, OpcionesNativas, render_con};
use crate::render_plan::RenderPlan;
use douno_core::{Project, Result};
use douno_media_io::native::{self, Y4m};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{BufWriter, Read},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetNativo {
    /// Máster Y4M + WAV sidecar (salida `.y4m`).
    MasterY4mWav,
    /// MP4 máster sin comprimir (salida `.mp4`): RGB24 + PCM16.
    Mp4Pcm,
    /// Secuencia PNG + WAV en un directorio nuevo.
    PngWav,
    /// MP4 de distribución comprimido (salida `.mp4`): imagen y
    /// sonido comprimidos por el motor propio, archivo ligero
    /// para publicar/compartir (ver `douno_media_io::distribucion`
    /// para la tabla medida y sus límites declarados).
    Mp4Distribucion,
    /// MOV de distribución comprimido (salida `.mov`): mismos
    /// paquetes medidos, marca QuickTime.
    MovDistribucion,
    /// MKV de distribución comprimido (salida `.mkv`): imagen,
    /// sonido y subtítulos dentro del archivo.
    MkvDistribucion,
    /// GIF animado (salida `.gif`): paleta 256 declarada, sin
    /// sonido; distribución ligera, no máster.
    GifAnimado,
    /// MP4 HDR10 PQ (salida `.mp4`): HEVC Main10 BT.2020/PQ con
    /// metadata ST 2086/MaxCLL medida; el máster SDR se convierte
    /// en luz lineal con blanco de referencia 203 cd/m² declarado.
    Mp4Hdr10,
    /// WebM de distribución (salida `.webm`): VP9 + Opus propios.
    WebmDistribucion,
    /// MP4 HEVC de distribución (salida `.mp4`): HEVC Main 8-bit
    /// BT.709 + AAC, archivo más ligero que H.264 a igual calidad.
    Mp4Hevc,
    /// MP4 HEVC 10-bit SDR (salida `.mp4`): Main10 BT.709,
    /// profundidad de entrega 10 bits declarada.
    Mp4Hevc10,
    /// MP4 HLG (salida `.mp4`): HEVC Main10 BT.2020/HLG, blanco
    /// SDR de referencia 203 cd/m² sobre pico HLG de 1000.
    Mp4Hlg,
}

impl PresetNativo {
    pub fn desde_nombre(nombre: &str) -> Result<Self> {
        match nombre {
            "master_y4m_wav" => Ok(Self::MasterY4mWav),
            "mp4_pcm" => Ok(Self::Mp4Pcm),
            "png_wav" => Ok(Self::PngWav),
            "mp4_distribucion" => Ok(Self::Mp4Distribucion),
            "mov_distribucion" => Ok(Self::MovDistribucion),
            "mkv_distribucion" => Ok(Self::MkvDistribucion),
            "gif_animado" => Ok(Self::GifAnimado),
            "mp4_hdr10" => Ok(Self::Mp4Hdr10),
            "webm_distribucion" => Ok(Self::WebmDistribucion),
            "mp4_hevc" => Ok(Self::Mp4Hevc),
            "mp4_hevc10" => Ok(Self::Mp4Hevc10),
            "mp4_hlg" => Ok(Self::Mp4Hlg),
            otro => Err(format!(
                "abstención de motor: preset de entrega nativa desconocido {otro:?}; usa master_y4m_wav, mp4_pcm, png_wav, mp4_distribucion, mov_distribucion, mkv_distribucion, gif_animado, mp4_hdr10, webm_distribucion, mp4_hevc, mp4_hevc10 o mp4_hlg"
            )
            .into()),
        }
    }
    pub fn nombre(self) -> &'static str {
        match self {
            Self::MasterY4mWav => "master_y4m_wav",
            Self::Mp4Pcm => "mp4_pcm",
            Self::PngWav => "png_wav",
            Self::Mp4Distribucion => "mp4_distribucion",
            Self::MovDistribucion => "mov_distribucion",
            Self::MkvDistribucion => "mkv_distribucion",
            Self::GifAnimado => "gif_animado",
            Self::Mp4Hdr10 => "mp4_hdr10",
            Self::WebmDistribucion => "webm_distribucion",
            Self::Mp4Hevc => "mp4_hevc",
            Self::Mp4Hevc10 => "mp4_hevc10",
            Self::Mp4Hlg => "mp4_hlg",
        }
    }
    /// Nombre de producto para la superficie del editor: función
    /// profesional, sin jerga de motor (el detalle técnico vive en
    /// el inspector avanzado).
    pub fn nombre_producto(self) -> &'static str {
        match self {
            Self::MasterY4mWav => "Máster de archivo (Y4M + WAV)",
            Self::Mp4Pcm => "MP4 máster sin comprimir",
            Self::PngWav => "Secuencia de imágenes PNG + WAV",
            Self::Mp4Distribucion => "MP4 de distribución (comprimido)",
            Self::MovDistribucion => "MOV de distribución (comprimido)",
            Self::MkvDistribucion => "MKV de distribución (comprimido)",
            Self::GifAnimado => "GIF animado",
            Self::Mp4Hdr10 => "MP4 HDR10 (PQ)",
            Self::WebmDistribucion => "WebM de distribución (comprimido)",
            Self::Mp4Hevc => "MP4 HEVC de distribución (comprimido)",
            Self::Mp4Hevc10 => "MP4 HEVC 10 bits (SDR)",
            Self::Mp4Hlg => "MP4 HLG (HDR)",
        }
    }
    pub fn descripcion(self) -> &'static str {
        match self {
            Self::MasterY4mWav => "máster sin pérdida para archivo e intercambio, audio WAV aparte",
            Self::Mp4Pcm => {
                "un solo archivo MP4 sin comprimir: imagen y audio exactos, listo para archivo o revisión de máxima calidad"
            }
            Self::PngWav => {
                "un PNG por cuadro más el audio WAV, para composición y archivo cuadro a cuadro"
            }
            Self::Mp4Distribucion => {
                "un solo archivo ligero con imagen y sonido, listo para publicar o compartir"
            }
            Self::MovDistribucion => {
                "un solo archivo ligero MOV con imagen y sonido, para intercambio profesional"
            }
            Self::MkvDistribucion => {
                "un solo archivo ligero MKV con imagen, sonido y subtítulos dentro"
            }
            Self::GifAnimado => {
                "animación ligera en bucle para compartir; paleta de 256 colores y sin sonido, declarado"
            }
            Self::Mp4Hdr10 => {
                "HDR10 PQ BT.2020 10 bits con metadata de luminancia medida; blanco SDR de referencia 203 cd/m² declarado"
            }
            Self::WebmDistribucion => {
                "un solo archivo WebM ligero con imagen y sonido, listo para web"
            }
            Self::Mp4Hevc => {
                "un solo archivo MP4 HEVC ligero con imagen, sonido y subtítulos dentro, listo para publicar"
            }
            Self::Mp4Hevc10 => {
                "MP4 HEVC Main10 BT.709: entrega SDR de 10 bits con subtítulos dentro, para archivo y gradación posterior"
            }
            Self::Mp4Hlg => {
                "HDR HLG BT.2020 10 bits sin metadata PQ; blanco SDR de referencia 203 cd/m² sobre pico HLG de 1000, declarado"
            }
        }
    }
    /// Objetivo loudness del preset si el journal no fijó otro:
    /// −14 LUFS / −1 dBTP (entrega en línea), déficit ≤0,5 LU.
    pub fn loudness(self) -> ObjetivoLoudness {
        ObjetivoLoudness::nuevo(-14.0, -1.0)
    }
    pub const TODOS: [Self; 12] = [
        Self::MasterY4mWav,
        Self::Mp4Pcm,
        Self::PngWav,
        Self::Mp4Distribucion,
        Self::MovDistribucion,
        Self::MkvDistribucion,
        Self::GifAnimado,
        Self::Mp4Hdr10,
        Self::WebmDistribucion,
        Self::Mp4Hevc,
        Self::Mp4Hevc10,
        Self::Mp4Hlg,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivoQc {
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct QcEntrega {
    pub cuadros: u64,
    pub muestras: usize,
    pub duracion_s: f64,
    pub ancho: u32,
    pub alto: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    /// Loudness/true-peak medidos sobre el audio final producido.
    pub medicion: MedicionLoudness,
    /// QC de señal (negros/congelados/clipping/silencio/DC/
    /// discontinuidades/desfase A/V) sobre el máster Y4M+WAV
    /// del que deriva el preset, con umbrales declarados.
    pub senal: crate::qc_senal::InformeQcSenal,
    /// QC de señal sobre el archivo comprimido RE-DECODIFICADO
    /// con el decoder propio (píxeles + audio del archivo final,
    /// no del máster). `None` en máster/PNG/GIF/MP4-PCM, donde el
    /// QC de señal ya es sobre lo producido o no hay compresión.
    pub senal_redecodificada: Option<crate::qc_senal::InformeQcSenal>,
    /// Canales de audio del archivo producido (2 o 6 = 5.1).
    pub canales_audio: u16,
    /// PTS VFR muxados (muestras 48 kHz) si la entrega fue VFR.
    pub pts_vfr: Option<Vec<u64>>,
    /// Pico por canal dBFS del audio final (re-decodificado en
    /// comprimidos): medidores 5.1/estéreo del recibo.
    pub niveles_canales_db: Vec<f64>,
    /// Cómo se hizo el 5.1 (mezcla de buses/upmix) si aplica.
    pub mezcla51: Option<String>,
    /// Detalle del reparseo (pistas MP4, PNG contados, …).
    pub detalle: String,
}

#[derive(Debug, Clone)]
pub struct InformeEntregaNativa {
    pub preset: PresetNativo,
    /// Identidad única de la entrega (revisión, documento,
    /// mezcla, preset, calidad): preview y export comparan
    /// este hash, no dos semánticas.
    pub plan: RenderPlan,
    pub informe: InformeNativo,
    pub archivos: Vec<ArchivoQc>,
    pub qc: QcEntrega,
}

pub(crate) fn sha256_archivo(path: &Path) -> Result<ArchivoQc> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65_536];
    let mut bytes = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        bytes += n as u64;
    }
    Ok(ArchivoQc {
        path: path.to_path_buf(),
        bytes,
        sha256: format!("{:x}", hasher.finalize()),
    })
}

fn extension_es(out: &Path, ext: &str) -> bool {
    out.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// Entrega con preset desde las opciones del journal/panel. Todo
/// lo validable se valida antes de crear archivos; la ruta
/// MP4/PNG renderiza a un staging Y4M+WAV hermano (mismo
/// compositor, misma paridad) y convierte en flujo cuadro a
/// cuadro, retirando el staging al cerrar o al fallar.
pub fn exportar_preset_nativo(
    p: &Project,
    out: &Path,
    draft: bool,
    opciones: &OpcionesNativas,
    preset: PresetNativo,
) -> Result<InformeEntregaNativa> {
    // Sin revisión de journal declarada: revisión 0 (base). El
    // llamador con journal usa `exportar_preset_nativo_con_revision`.
    exportar_preset_interno(p, out, draft, opciones, preset, None, 0)
}

/// Entrega con la revisión del journal en la identidad del
/// plan: es la ruta que debe usar el editor para que el hash
/// del plan ate documento, mezcla y revisión.
pub fn exportar_preset_nativo_con_revision(
    revision: u64,
    p: &Project,
    out: &Path,
    draft: bool,
    opciones: &OpcionesNativas,
    preset: PresetNativo,
) -> Result<InformeEntregaNativa> {
    exportar_preset_interno(p, out, draft, opciones, preset, None, revision)
}

fn exportar_preset_interno(
    p: &Project,
    out: &Path,
    draft: bool,
    opciones: &OpcionesNativas,
    preset: PresetNativo,
    bitrate: Option<BitrateFijo>,
    revision: u64,
) -> Result<InformeEntregaNativa> {
    // --- abstención antes de crear nada ---
    match preset {
        PresetNativo::MasterY4mWav if !extension_es(out, "y4m") => {
            return Err(format!(
                "abstención de motor: preset {} espera salida .y4m, no {}",
                preset.nombre(),
                out.display()
            )
            .into());
        }
        PresetNativo::MovDistribucion if !extension_es(out, "mov") => {
            return Err(format!(
                "abstención de motor: preset {} espera salida .mov, no {}",
                preset.nombre(),
                out.display()
            )
            .into());
        }
        PresetNativo::WebmDistribucion if !extension_es(out, "webm") => {
            return Err(format!(
                "abstención de motor: preset {} espera salida .webm, no {}",
                preset.nombre(),
                out.display()
            )
            .into());
        }
        PresetNativo::MkvDistribucion if !extension_es(out, "mkv") => {
            return Err(format!(
                "abstención de motor: preset {} espera salida .mkv, no {}",
                preset.nombre(),
                out.display()
            )
            .into());
        }
        PresetNativo::GifAnimado if !extension_es(out, "gif") => {
            return Err(format!(
                "abstención de motor: preset {} espera salida .gif, no {}",
                preset.nombre(),
                out.display()
            )
            .into());
        }
        PresetNativo::Mp4Pcm | PresetNativo::Mp4Distribucion | PresetNativo::Mp4Hdr10 | PresetNativo::Mp4Hevc | PresetNativo::Mp4Hevc10 | PresetNativo::Mp4Hlg if !extension_es(out, "mp4") => {
            return Err(format!(
                "abstención de motor: preset {} espera salida .mp4, no {}",
                preset.nombre(),
                out.display()
            )
            .into());
        }
        PresetNativo::PngWav if out.extension().is_some() => {
            return Err(format!(
                "abstención de motor: preset {} espera un directorio nuevo sin extensión, no {}",
                preset.nombre(),
                out.display()
            )
            .into());
        }
        _ => {}
    }
    if out.exists() {
        return Err(format!(
            "abstención de motor: la salida {} ya existe; elige una ruta nueva",
            out.display()
        )
        .into());
    }
    // 5.1 solo donde el WAV sidecar lo lleva entero; en
    // comprimidos/MP4-PCM/GIF los encoders medidos son mono/
    // estéreo: abstención nombrada, nunca bajada a estéreo.
    if opciones.canales_salida == 6
        && !matches!(preset, PresetNativo::MasterY4mWav | PresetNativo::PngWav | PresetNativo::Mp4Pcm)
    {
        return Err(format!(
            "abstención de motor: layout 5.1 no cabe en el preset {} (AAC/Opus medidos mono/estéreo); entrega master_y4m_wav, png_wav o mp4_pcm (PCM 5.1 con layout chan) con 5.1, o pide estéreo",
            preset.nombre()
        ).into());
    }
    if !matches!(opciones.canales_salida, 0 | 2 | 6) {
        return Err(format!(
            "abstención de motor: canales_salida {} sin ruta (2 o 6)",
            opciones.canales_salida
        ).into());
    }
    // VFR solo en distribución H.264 (crear_vfr); con bitrate fijo
    // no hay ruta medida combinada: abstención nombrada.
    if opciones.pts_vfr.is_some() {
        if !matches!(preset, PresetNativo::Mp4Distribucion | PresetNativo::MovDistribucion | PresetNativo::MkvDistribucion | PresetNativo::MasterY4mWav) {
            return Err(format!(
                "abstención de motor: VFR no cabe en el preset {} (mp4/mov/mkv de distribución muxan duraciones variables; master_y4m_wav lleva sidecar .vfr.json racional exacto); el resto es CFR declarado",
                preset.nombre()
            ).into());
        }
        if bitrate.is_some() {
            return Err(
                "abstención de motor: VFR con bitrate fijo no tiene ruta medida combinada; pide VFR sin bitrate o bitrate CFR"
                    .into(),
            );
        }
    }
    let mut opciones = opciones.clone();
    if opciones.loudness.is_none() {
        opciones.loudness = Some(preset.loudness());
    }
    // El plan se acuña con las opciones efectivas (loudness del
    // preset ya aplicado): la mezcla de la identidad es la que
    // se va a mezclar, no la pedida a medias.
    let plan = RenderPlan::nuevo(revision, p, &opciones, preset, draft, bitrate)?;
    let padre = out.parent().filter(|d| !d.as_os_str().is_empty());
    let stem = out
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "entrega".into());
    let staging = padre
        .map(|d| d.join(format!(".{stem}.staging-{}.y4m", std::process::id())))
        .unwrap_or_else(|| PathBuf::from(format!(".{stem}.staging-{}.y4m", std::process::id())));
    let staging_wav = staging.with_extension("wav");
    if preset != PresetNativo::MasterY4mWav && (staging.exists() || staging_wav.exists()) {
        return Err("abstención de motor: staging de entrega ya existe".into());
    }

    let resultado = entregar(p, out, draft, &opciones, preset, &staging, bitrate, plan);
    // El staging nunca sobrevive a la entrega, salga bien o mal.
    if preset != PresetNativo::MasterY4mWav {
        let _ = std::fs::remove_file(&staging);
        let _ = std::fs::remove_file(&staging_wav);
        for ext in ["srt", "vtt", "ttml"] {
            let _ = std::fs::remove_file(staging.with_extension(ext));
        }
    }
    resultado
}

/// Bitrate fijo pedido para la entrega comprimida (imagen +
/// sonido, kbps), como lo fijan los perfiles de destino de
/// `douno_corrientes::presets`. Perfil declarado de esta
/// superficie: imagen 200..=50 000 kbps, sonido 48..=320 kbps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BitrateFijo {
    pub video_kbps: u32,
    pub audio_kbps: u32,
}

/// Tolerancia QC declarada para un bitrate fijo ya honrado:
/// el medido sobre el archivo producido debe caer dentro de
/// ±10 % del pedido (el control de tasa por GOP no clava el
/// promedio al bit; fingir exactitud sería humo).
pub const TOLERANCIA_BITRATE_FIJO: f64 = 0.10;

impl BitrateFijo {
    pub fn validar(self) -> Result<Self> {
        if !(200..=50_000).contains(&self.video_kbps) || !(48..=320).contains(&self.audio_kbps) {
            return Err(format!(
                "abstención de motor: bitrate fijo {}/{} kbps fuera del perfil declarado (imagen 200..=50000, sonido 48..=320)",
                self.video_kbps, self.audio_kbps
            )
            .into());
        }
        Ok(self)
    }
    /// ¿El bitrate medido sobre lo producido honra el pedido
    /// dentro de la tolerancia declarada?
    pub fn honrado_por(self, kbps_video_medido: f64, kbps_audio_medido: f64) -> bool {
        let dentro = |medido: f64, pedido: u32| {
            medido.is_finite()
                && (medido - f64::from(pedido)).abs() <= f64::from(pedido) * TOLERANCIA_BITRATE_FIJO
        };
        dentro(kbps_video_medido, self.video_kbps) && dentro(kbps_audio_medido, self.audio_kbps)
    }
}

/// Entrega con preset y bitrate fijo pedido, sin FFmpeg: el
/// control de tasa constante del encoder propio honra el pedido
/// y el QC verifica el kbps medido sobre lo producido dentro de
/// ±10 % declarado ([`BitrateFijo::honrado_por`]); si no casa, la
/// entrega se retira y se dice. Presets sin compresión se
/// abstienen nombrando dónde sí aplica. `None` = entrega normal.
pub fn exportar_preset_nativo_con_bitrate(
    p: &Project,
    out: &Path,
    draft: bool,
    opciones: &OpcionesNativas,
    preset: PresetNativo,
    bitrate: Option<BitrateFijo>,
) -> Result<InformeEntregaNativa> {
    if let Some(bitrate) = bitrate {
        let bitrate = bitrate.validar()?;
        if !matches!(preset, PresetNativo::Mp4Distribucion | PresetNativo::MovDistribucion | PresetNativo::MkvDistribucion) {
            return Err(format!(
                "abstención de motor: el preset {} no comprime; un bitrate fijo de {}/{} kbps no tiene dónde aplicarse (pide un preset de distribución comprimido)",
                preset.nombre(),
                bitrate.video_kbps,
                bitrate.audio_kbps
            )
            .into());
        }
        return exportar_preset_interno(p, out, draft, opciones, preset, Some(bitrate), 0);
    }
    exportar_preset_nativo(p, out, draft, opciones, preset)
}

/// Cues del documento a cues de la pista `tx3g`: misma unidad
/// (muestras a 48 kHz = timescale de la pista), cero redondeo.
pub(crate) fn cues_texto_mp4(cues: &[CueNativo]) -> Vec<CueTextoMp4> {
    cues.iter()
        .map(|c| CueTextoMp4 {
            inicio: c.inicio,
            fin: c.fin,
            lineas: c.lineas.clone(),
        })
        .collect()
}

/// QC de la pista de subtítulos dentro del MP4 producido: la
/// pista `text`/`tx3g` existe y sus cues releídos son cue a cue
/// los del documento (inicio, fin y texto exactos).
pub(crate) fn verificar_pista_texto(
    parseado: &crate::formatos::InformeMp4,
    cues: &[CueNativo],
    muestras: usize,
) -> Result<()> {
    let pista = parseado
        .pistas
        .iter()
        .find(|p| p.handler == "text" && p.codec == "tx3g")
        .ok_or_else(|| format!("QC de entrega: MP4 sin pista de subtítulos tx3g: {parseado:?}"))?;
    if pista.timescale != 48_000 || pista.duracion != muestras as u64 {
        return Err(format!(
            "QC de entrega: pista tx3g timescale {} duración {} ≠ 48000/{muestras}",
            pista.timescale, pista.duracion
        )
        .into());
    }
    if pista.cues_texto.len() != cues.len()
        || pista.cues_texto.iter().zip(cues).any(|(leido, cue)| {
            leido.inicio != cue.inicio
                || leido.fin != cue.fin
                || leido.texto != cue.lineas.join("\n")
        })
    {
        return Err(format!(
            "QC de entrega: cues tx3g releídos no casan cue a cue: {:?} vs {cues:?}",
            pista.cues_texto
        )
        .into());
    }
    Ok(())
}

/// Cuadro máster YUV420 BT.709 limitado 8-bit → planos
/// YUV420p10 PQ BT.2020 limitado, en luz lineal: RGB709 →
/// lineal (EOTF sRGB declarada) → primarias 2020 → escala
/// blanco de referencia 203 cd/m² → PQ por canal → YCbCr 2020.
/// Sin inventar rango: el blanco SDR queda en 203, no en 10000.
pub(crate) fn cuadro_sdr_a_hdr10(frame: &[u8], ancho: usize, alto: usize) -> (Vec<u16>, Vec<u16>, Vec<u16>, f64, f64) {
    let (y0, resto) = frame.split_at(ancho * alto);
    let (u0, v0) = resto.split_at(ancho * alto / 4);
    let pq = |nits: f64| -> f64 {
        let y = (nits / 10_000.0).clamp(0.0, 1.0);
        let (m1, m2) = (2610.0 / 16384.0, 2523.0 / 4096.0 * 128.0);
        let (c1, c2, c3) = (3424.0 / 4096.0, 2413.0 / 4096.0 * 32.0, 2392.0 / 4096.0 * 32.0);
        let ym = y.powf(m1);
        ((c1 + c2 * ym) / (1.0 + c3 * ym)).powf(m2)
    };
    let lineal = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    let (mut maxcll, mut suma_lum) = (0.0f64, 0.0f64);
    let mut rp = vec![0.0f64; ancho * alto];
    let mut gp = vec![0.0f64; ancho * alto];
    let mut bp = vec![0.0f64; ancho * alto];
    for fila in 0..alto {
        for col in 0..ancho {
            let i = fila * ancho + col;
            let yy = (f64::from(y0[i]) - 16.0) / 219.0;
            let uu = (f64::from(u0[(fila / 2) * (ancho / 2) + col / 2]) - 128.0) / 224.0;
            let vv = (f64::from(v0[(fila / 2) * (ancho / 2) + col / 2]) - 128.0) / 224.0;
            let r = (yy + 1.5748 * vv).clamp(0.0, 1.0);
            let b = (yy + 1.8556 * uu).clamp(0.0, 1.0);
            let g = ((yy - 0.2126 * r - 0.0722 * b) / 0.7152).clamp(0.0, 1.0);
            let (rl, gl, bl) = (lineal(r), lineal(g), lineal(b));
            // RGB709 lineal -> RGB2020 lineal (matriz declarada).
            let r2 = 0.6274 * rl + 0.3293 * gl + 0.0433 * bl;
            let g2 = 0.0691 * rl + 0.9195 * gl + 0.0114 * bl;
            let b2 = 0.0164 * rl + 0.0880 * gl + 0.8956 * bl;
            let lum = (0.2627 * r2 + 0.6780 * g2 + 0.0593 * b2) * 203.0;
            suma_lum += lum;
            maxcll = maxcll.max(r2.max(g2).max(b2) * 203.0);
            rp[i] = pq(r2 * 203.0);
            gp[i] = pq(g2 * 203.0);
            bp[i] = pq(b2 * 203.0);
        }
    }
    let mut y = vec![0u16; ancho * alto];
    for i in 0..ancho * alto {
        let yy = 0.2627 * rp[i] + 0.6780 * gp[i] + 0.0593 * bp[i];
        y[i] = (64.0 + 876.0 * yy).round().clamp(64.0, 940.0) as u16;
    }
    let mut u = vec![0u16; ancho * alto / 4];
    let mut v = vec![0u16; ancho * alto / 4];
    for fila in 0..alto / 2 {
        for col in 0..ancho / 2 {
            let (mut rs, mut gs, mut bs) = (0.0, 0.0, 0.0);
            for df in 0..2 { for dc in 0..2 {
                let i = (2 * fila + df) * ancho + 2 * col + dc;
                rs += rp[i]; gs += gp[i]; bs += bp[i];
            }}
            let (r, g, b) = (rs / 4.0, gs / 4.0, bs / 4.0);
            let yy = 0.2627 * r + 0.6780 * g + 0.0593 * b;
            let cb = (b - yy) / 1.8814;
            let cr = (r - yy) / 1.4746;
            u[fila * (ancho / 2) + col] = (512.0 + 896.0 * cb).round().clamp(64.0, 960.0) as u16;
            v[fila * (ancho / 2) + col] = (512.0 + 896.0 * cr).round().clamp(64.0, 960.0) as u16;
        }
    }
    (y, u, v, maxcll, suma_lum / (ancho * alto).max(1) as f64)
}



/// Cuadro máster SDR BT.709 8-bit → planos YUV420p10 BT.2020/HLG
/// limitado, en luz lineal: RGB709 → lineal → primarias 2020 →
/// escena HLG con blanco SDR de referencia 203 cd/m² sobre el
/// pico HLG de 1000 (escena = lineal × 203/1000) → OETF HLG
/// (BT.2100) por canal → YCbCr 2020. Sin inventar rango ni
/// metadata PQ: HLG es relativo a escena.
pub(crate) fn cuadro_sdr_a_hlg(
    frame: &[u8],
    ancho: usize,
    alto: usize,
) -> (Vec<u16>, Vec<u16>, Vec<u16>) {
    let (y0, resto) = frame.split_at(ancho * alto);
    let (u0, v0) = resto.split_at(ancho * alto / 4);
    let oetf = |escena: f64| -> f64 {
        let e = escena.clamp(0.0, 1.0);
        if e <= 1.0 / 12.0 {
            (3.0 * e).sqrt()
        } else {
            0.17883277 * (12.0 * e - 0.28466892).ln() + 0.55991073
        }
    };
    let lineal = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    let mut rp = vec![0.0f64; ancho * alto];
    let mut gp = vec![0.0f64; ancho * alto];
    let mut bp = vec![0.0f64; ancho * alto];
    for fila in 0..alto {
        for col in 0..ancho {
            let i = fila * ancho + col;
            let yy = (f64::from(y0[i]) - 16.0) / 219.0;
            let uu = (f64::from(u0[(fila / 2) * (ancho / 2) + col / 2]) - 128.0) / 224.0;
            let vv = (f64::from(v0[(fila / 2) * (ancho / 2) + col / 2]) - 128.0) / 224.0;
            let r = (yy + 1.5748 * vv).clamp(0.0, 1.0);
            let b = (yy + 1.8556 * uu).clamp(0.0, 1.0);
            let g = ((yy - 0.2126 * r - 0.0722 * b) / 0.7152).clamp(0.0, 1.0);
            let (rl, gl, bl) = (lineal(r), lineal(g), lineal(b));
            let escala = 203.0 / 1000.0;
            rp[i] = oetf((0.6274 * rl + 0.3293 * gl + 0.0433 * bl) * escala);
            gp[i] = oetf((0.0691 * rl + 0.9195 * gl + 0.0114 * bl) * escala);
            bp[i] = oetf((0.0164 * rl + 0.0880 * gl + 0.8956 * bl) * escala);
        }
    }
    let mut y = vec![0u16; ancho * alto];
    for i in 0..ancho * alto {
        let yy = 0.2627 * rp[i] + 0.6780 * gp[i] + 0.0593 * bp[i];
        y[i] = (64.0 + 876.0 * yy).round().clamp(64.0, 940.0) as u16;
    }
    let mut u = vec![0u16; ancho * alto / 4];
    let mut v = vec![0u16; ancho * alto / 4];
    for fila in 0..alto / 2 {
        for col in 0..ancho / 2 {
            let (mut rs, mut gs, mut bs) = (0.0, 0.0, 0.0);
            for df in 0..2 {
                for dc in 0..2 {
                    let i = (2 * fila + df) * ancho + 2 * col + dc;
                    rs += rp[i];
                    gs += gp[i];
                    bs += bp[i];
                }
            }
            let (r, g, b) = (rs / 4.0, gs / 4.0, bs / 4.0);
            let yy = 0.2627 * r + 0.6780 * g + 0.0593 * b;
            u[fila * (ancho / 2) + col] =
                (512.0 + 896.0 * (b - yy) / 1.8814).round().clamp(64.0, 960.0) as u16;
            v[fila * (ancho / 2) + col] =
                (512.0 + 896.0 * (r - yy) / 1.4746).round().clamp(64.0, 960.0) as u16;
        }
    }
    (y, u, v)
}

/// QC de señal sobre el archivo comprimido ya producido,
/// re-decodificado con el decoder propio cuadro a cuadro
/// (YUV420 BT.709 limitado) + audio re-decodificado entrelazado.
/// Es la medición de lo que se publica, distinta del máster.
fn qc_senal_redecodificada(
    out: &Path,
    ancho: u32,
    alto: u32,
    fps_num: u32,
    fps_den: u32,
    audio_dec: &[Vec<f32>],
) -> Result<crate::qc_senal::InformeQcSenal> {
    let canales = audio_dec.len().max(1) as u16;
    let mut analizador = crate::qc_senal::AnalizadorQcSenal::nuevo(
        ancho as usize,
        alto as usize,
        fps_num,
        fps_den,
        canales,
        crate::qc_senal::UmbralesQcSenal::default(),
    );
    douno_media_io::camara::decodificar_yuv420(out, &mut |_, _, w, h, frame| {
        if (w, h) != (ancho as usize, alto as usize) {
            return Err(format!(
                "QC re-decodificado: geometría {w}x{h} ≠ {ancho}x{alto}"
            ).into());
        }
        analizador.cuadro_yuv420(frame);
        Ok(())
    })?;
    let muestras = audio_dec.first().map(|c| c.len()).unwrap_or(0);
    let mut data = Vec::with_capacity(muestras * audio_dec.len());
    for i in 0..muestras {
        for canal in audio_dec {
            data.push((canal[i].clamp(-1.0, 1.0) * 32767.0) as i16);
        }
    }
    analizador.audio_pcm(&data);
    Ok(analizador.cerrar())
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 { let r = a % b; a = b; b = r; }
    a.max(1)
}
fn json_pair(n: u64, d: u64) -> serde_json::Value { serde_json::json!([n, d]) }

fn entregar(
    p: &Project,
    out: &Path,
    draft: bool,
    opciones: &OpcionesNativas,
    preset: PresetNativo,
    staging: &Path,
    bitrate: Option<BitrateFijo>,
    plan: RenderPlan,
) -> Result<InformeEntregaNativa> {
    // Archivos finales creados, para retirarlos si el QC no casa.
    // La salida (y sidecars del máster) se registran antes de
    // crear nada: un fallo/cancelación a mitad los retira todos
    // (la existencia previa ya abstuvo en el llamador).
    // Solo `out`: su existencia previa ya abstuvo; los sidecars
    // del máster los limpia el propio render si los creó él, y
    // el .vfr.json se registra al crearlo (nunca se borra un
    // archivo preexistente).
    let mut creados: Vec<PathBuf> = vec![out.to_path_buf()];
    let intento = (|| -> Result<InformeEntregaNativa> {
        let destino_render = if preset == PresetNativo::MasterY4mWav {
            out.to_path_buf()
        } else {
            staging.to_path_buf()
        };
        let informe = render_con(p, &destino_render, draft, opciones)?;
        let wav_render = destino_render.with_extension("wav");
        let pcm = native::read_wav48_canales(&wav_render)?;
        let muestras = pcm.data.len() / pcm.channels as usize;
        if muestras != informe.muestras {
            return Err(format!(
                "QC de entrega: WAV con {muestras} muestras ≠ {} prometidas",
                informe.muestras
            )
            .into());
        }
        let mut medicion = medir_loudness(&pcm, muestras);
        let mut y4m = Y4m::open(&destino_render)?;
        let (ancho, alto) = (y4m.width as u32, y4m.height as u32);
        if y4m.frame_count() as u64 != informe.cuadros {
            return Err(format!(
                "QC de entrega: Y4M con {} cuadros ≠ {} prometidos",
                y4m.frame_count(),
                informe.cuadros
            )
            .into());
        }
        let (fps_num, fps_den) = (y4m.fps_num as u32, y4m.fps_den as u32);
        // QC de señal en flujo sobre el máster producido: cada
        // cuadro YUV420 y el PCM final, umbrales declarados.
        let senal = {
            let mut analizador = crate::qc_senal::AnalizadorQcSenal::nuevo(
                ancho as usize,
                alto as usize,
                fps_num,
                fps_den,
                pcm.channels,
                crate::qc_senal::UmbralesQcSenal::default(),
            );
            let mut frame = Vec::new();
            for i in 0..y4m.frame_count() {
                y4m.read_ordinal(i, &mut frame)?;
                analizador.cuadro_yuv420(&frame);
            }
            analizador.audio_pcm(&pcm.data);
            analizador.cerrar()
        };
        let mut niveles_canales_db = crate::native::niveles_canales_db(&pcm);
        let mut detalle: String;
        let mut senal_redecodificada: Option<crate::qc_senal::InformeQcSenal> = None;
        match preset {
            PresetNativo::MasterY4mWav => {
                creados.push(wav_render.clone());
                creados.extend(informe.sidecars_subtitulos.iter().cloned());
                detalle = format!(
                    "Y4M {ancho}×{alto} {} cuadros + WAV {} muestras {} canales reparseados{}",
                    informe.cuadros, muestras, pcm.channels,
                    informe.mezcla51.as_deref().map(|m| format!(" ({m})")).unwrap_or_default()
                );
                if let Some(pts) = &opciones.pts_vfr {
                    // VFR en máster: Y4M no lleva timestamps; el
                    // sidecar racional exacto sí, y el QC lo
                    // reparsea contra lo pedido (sin resampleo).
                    let racional: Vec<(u64, u64)> = opciones.pts_vfr_racional.clone()
                        .unwrap_or_else(|| pts.iter().map(|&x| {
                            let g = gcd(x, 48_000); (x / g, 48_000 / g)
                        }).collect());
                    let doc = serde_json::json!({
                        "version": 1, "base": "segundos racionales exactos por cuadro",
                        "cuadros": pts.len(), "muestras_total": muestras,
                        "pts_muestras48k": pts,
                        "pts_racional": racional.iter().map(|(n, d)| json_pair(*n, *d)).collect::<Vec<_>>(),
                        "duraciones_muestras48k": pts.windows(2).map(|w| w[1] - w[0])
                            .chain([muestras as u64 - pts.last().copied().unwrap_or(0)])
                            .collect::<Vec<_>>(),
                    });
                    let sidecar = out.with_extension("vfr.json");
                    creados.push(sidecar.clone());
                    let mut f = std::fs::OpenOptions::new().write(true).create_new(true)
                        .open(&sidecar)?;
                    use std::io::Write;
                    f.write_all(serde_json::to_string_pretty(&doc)?.as_bytes())?;
                    f.flush()?;
                    let leido: serde_json::Value =
                        serde_json::from_slice(&std::fs::read(&sidecar)?)?;
                    let pts_leidos: Vec<u64> = leido["pts_muestras48k"].as_array()
                        .map(|a| a.iter().filter_map(|v| v.as_u64()).collect())
                        .unwrap_or_default();
                    if pts_leidos != *pts {
                        return Err("QC VFR: sidecar .vfr.json reparseado no casa con los PTS pedidos".into());
                    }
                    detalle.push_str(&format!(
                        "; VFR {} PTS racionales exactos en sidecar .vfr.json reparseado (Y4M sin timestamps, declarado)",
                        pts.len()));
                }
            }
            PresetNativo::Mp4Pcm => {
                // Con cues en la secuencia, la pista de subtítulos
                // viaja DENTRO del MP4 (tx3g/mov_text propio),
                // además de los sidecars pedidos: nada se pierde
                // y nada se sustituye en silencio.
                let con_texto = !opciones.subtitulos.is_empty();
                let mut mux = MuxerMp4::crear_con_texto(
                    out,
                    Some(InfoVideoMp4 {
                        ancho,
                        alto,
                        fps_num,
                        fps_den,
                    }),
                    Some(InfoAudioMp4 {
                        canales: pcm.channels,
                        sample_rate: 48_000,
                    }),
                    con_texto.then_some(InfoTextoMp4 {
                        ancho,
                        alto,
                        timescale: 48_000,
                    }),
                )?;
                creados.push(out.to_path_buf());
                let mut frame = Vec::new();
                for i in 0..y4m.frame_count() {
                    if let Some(c) = &opciones.control {
                        c.verificar()?; c.fijar_etapa("codificando"); c.avanzar(i as u64);
                    }
                    y4m.read_ordinal(i, &mut frame)?;
                    let rgb = yuv420_a_rgb(&frame, ancho as usize, alto as usize)?;
                    mux.escribir_cuadro_rgb(&rgb)?;
                }
                mux.escribir_audio(&pcm.data)?;
                if con_texto {
                    mux.escribir_cues_texto(
                        &cues_texto_mp4(&opciones.subtitulos),
                        muestras as u64,
                    )?;
                }
                let (cuadros, muestras_mp4) = mux.finalizar()?;
                if cuadros != informe.cuadros || muestras_mp4 as usize != muestras {
                    return Err("QC de entrega: MP4 no casa con lo renderizado".into());
                }
                let parseado = parsear_mp4(out)?;
                let (v, a) = (&parseado.pistas[0], &parseado.pistas[1]);
                if v.codec != "raw "
                    || a.codec != "sowt"
                    || v.muestras != informe.cuadros
                    || a.duracion as usize != muestras
                    || (v.ancho, v.alto) != (ancho, alto)
                    || parseado.pistas.len() != if con_texto { 3 } else { 2 }
                {
                    return Err(format!("QC de entrega: reparseo MP4 no casa: {parseado:?}").into());
                }
                detalle = format!(
                    "MP4 reparseado: vide raw {}×{} {} cuadros @ {fps_num}/{fps_den}, soun sowt {} muestras {} canales",
                    v.ancho, v.alto, v.muestras, a.duracion, a.canales
                );
                if con_texto {
                    verificar_pista_texto(&parseado, &opciones.subtitulos, muestras)?;
                    detalle.push_str(&format!(
                        ", text tx3g {} cues dentro del archivo verificados cue a cue",
                        opciones.subtitulos.len()
                    ));
                }
                mover_sidecars(&informe, out, &mut creados)?;
            }
            PresetNativo::Mp4Distribucion | PresetNativo::MovDistribucion | PresetNativo::MkvDistribucion => {
                let mut cod = match &opciones.pts_vfr {
                    Some(_) => douno_media_io::distribucion::CodificadorDistribucion::crear_vfr(
                        ancho, alto, fps_num, fps_den,
                    )?,
                    None => douno_media_io::distribucion::CodificadorDistribucion::crear_con_bitrate(
                        ancho,
                        alto,
                        fps_num,
                        fps_den,
                        bitrate.map(|b| (b.video_kbps, b.audio_kbps)),
                    )?,
                };
                let mut frame = Vec::new();
                for i in 0..y4m.frame_count() {
                    if let Some(c) = &opciones.control {
                        c.verificar()?; c.fijar_etapa("codificando"); c.avanzar(i as u64);
                    }
                    y4m.read_ordinal(i, &mut frame)?;
                    match &opciones.pts_vfr {
                        Some(pts) => cod.cuadro_en(&frame, pts[i])?,
                        None => cod.cuadro(&frame)?,
                    }
                }
                let contenedor = match preset {
                    PresetNativo::MovDistribucion => {
                        douno_media_io::distribucion::ContenedorDistribucion::Mov
                    }
                    PresetNativo::MkvDistribucion => {
                        douno_media_io::distribucion::ContenedorDistribucion::Mkv
                    }
                    _ => douno_media_io::distribucion::ContenedorDistribucion::Mp4,
                };
                // Cues dentro del archivo en los tres contenedores:
                // pista propia en MKV, tx3g en MP4/MOV comprimidos.
                let cues_dentro: Vec<(f64, f64, String)> = opciones
                    .subtitulos
                    .iter()
                    .map(|c| {
                        (
                            c.inicio as f64 / 48_000.0,
                            c.fin as f64 / 48_000.0,
                            c.lineas.join("\n"),
                        )
                    })
                    .collect();
                let informe_cod =
                    cod.finalizar_en(contenedor, out, &pcm.data, pcm.channels, &cues_dentro)?;
                creados.push(out.to_path_buf());
                if informe_cod.cuadros != informe.cuadros {
                    return Err("QC de entrega: distribución no casa con lo renderizado".into());
                }
                if let Some(bitrate) = bitrate {
                    if !bitrate.honrado_por(informe_cod.kbps_video, informe_cod.kbps_audio) {
                        return Err(format!(
                            "QC de entrega: bitrate fijo pedido {}/{} kbps no honrado dentro de ±10 % (medido {:.0}/{:.0} kbps); entrega retirada",
                            bitrate.video_kbps,
                            bitrate.audio_kbps,
                            informe_cod.kbps_video,
                            informe_cod.kbps_audio
                        )
                        .into());
                    }
                }
                // QC con el probe/decoder propios sobre lo
                // producido: cuadros exactos decodificados,
                // geometría y muestras dentro de la tolerancia
                // declarada de priming/padding del códec.
                let (info, cuadros_dec, audio_dec) = douno_media_io::distribucion::verificar(out)?;
                let muestras_dec = audio_dec.first().map(|c| c.len()).unwrap_or(0);
                if info.contenedor
                    != match preset {
                        PresetNativo::MovDistribucion => "mov",
                        PresetNativo::MkvDistribucion => "mkv",
                        _ => "mp4",
                    }
                    || info.codec_video.as_deref() != Some("H264")
                    || info.codec_audio.as_deref() != Some("Aac")
                    || (info.ancho, info.alto) != (Some(ancho as usize), Some(alto as usize))
                    || cuadros_dec as u64 != informe.cuadros
                    || audio_dec.len() != pcm.channels as usize
                    || muestras_dec.abs_diff(muestras)
                        > douno_media_io::distribucion::TOLERANCIA_MUESTRAS_AUDIO
                {
                    return Err(format!(
                        "QC de entrega: reparseo de distribución no casa: {info:?} cuadros_dec={cuadros_dec} muestras_dec={muestras_dec} vs {}/{muestras}",
                        informe.cuadros
                    )
                    .into());
                }
                // Volumen medido sobre el sonido ya comprimido y
                // re-decodificado, no sobre el máster: lo que se
                // publica es lo que se mide.
                let mut data_dec = Vec::with_capacity(muestras_dec * audio_dec.len());
                for i in 0..muestras_dec {
                    for canal in &audio_dec {
                        data_dec.push((canal[i].clamp(-1.0, 1.0) * 32767.0) as i16);
                    }
                }
                niveles_canales_db = crate::native::niveles_canales_db(&native::Pcm {
                    channels: pcm.channels, data: data_dec.clone(),
                });
                medicion = medir_loudness(
                    &native::Pcm {
                        channels: pcm.channels,
                        data: data_dec,
                    },
                    muestras_dec,
                );
                // QC de señal sobre lo re-decodificado (píxeles
                // del archivo final), no solo sobre el máster.
                senal_redecodificada = Some(qc_senal_redecodificada(
                    out, ancho, alto, fps_num, fps_den, &audio_dec,
                )?);
                detalle = format!(
                    "archivo único comprimido verificado: {ancho}×{alto}, {} cuadros decodificados, {muestras_dec} muestras de sonido, {:.0} kbps imagen + {:.0} kbps sonido, {} bytes; QC de señal re-decodificado: {}",
                    informe.cuadros,
                    informe_cod.kbps_video,
                    informe_cod.kbps_audio,
                    informe_cod.bytes,
                    senal_redecodificada.as_ref().unwrap().resumen()
                );
                if let Some(pts) = &opciones.pts_vfr {
                    // Duraciones/PTS reparseados del contenedor
                    // producido contra los pedidos (muestras 48k).
                    let indice = douno_media_io::camara::indice_presentacion(out)
                        .map_err(|e| format!("QC VFR: índice de presentación ilegible: {e}"))?;
                    if indice.entradas.len() != pts.len() {
                        return Err(format!(
                            "QC VFR: {} entradas en el contenedor ≠ {} PTS pedidos",
                            indice.entradas.len(), pts.len()
                        ).into());
                    }
                    for (i, &pedido) in pts.iter().enumerate() {
                        let leido = indice.muestra48k(i).unwrap_or(-1);
                        // Tolerancia de 1 muestra por redondeo de
                        // base del contenedor (MKV ns, MP4 ticks).
                        if (leido - pedido as i64).abs() > 1 {
                            return Err(format!(
                                "QC VFR: PTS {i} reparseado {leido} ≠ pedido {pedido} muestras"
                            ).into());
                        }
                    }
                    detalle.push_str(&format!(
                        "; VFR {} PTS muxados y reparseados exactos (sin B-frames, declarado)",
                        pts.len()
                    ));
                }
                if !opciones.subtitulos.is_empty() {
                    if preset == PresetNativo::MkvDistribucion {
                        detalle.push_str(&format!(
                            "; subtítulos ({} cues) dentro del MKV como pista propia, además de los archivos aparte",
                            opciones.subtitulos.len()
                        ));
                    } else {
                        // QC cue a cue de la pista tx3g dentro del
                        // comprimido, releyendo el archivo producido.
                        let parseado = crate::formatos::parsear_mp4(out)?;
                        verificar_pista_texto(&parseado, &opciones.subtitulos, muestras)?;
                        detalle.push_str(&format!(
                            "; subtítulos ({} cues) dentro del archivo como pista de texto, verificados cue a cue, además de los archivos aparte",
                            opciones.subtitulos.len()
                        ));
                    }
                }
                mover_sidecars(&informe, out, &mut creados)?;
            }
            PresetNativo::WebmDistribucion => {
                let mut cod = douno_media_io::distribucion::CodificadorWebm::crear(
                    ancho, alto, fps_num, fps_den,
                )?;
                let mut frame = Vec::new();
                for i in 0..y4m.frame_count() {
                    if let Some(c) = &opciones.control {
                        c.verificar()?; c.fijar_etapa("codificando"); c.avanzar(i as u64);
                    }
                    y4m.read_ordinal(i, &mut frame)?;
                    cod.cuadro(&frame)?;
                }
                let informe_cod = cod.finalizar(out, &pcm.data, pcm.channels)?;
                creados.push(out.to_path_buf());
                if informe_cod.cuadros != informe.cuadros {
                    return Err("QC de entrega: WebM no casa con lo renderizado".into());
                }
                let (info, cuadros_dec, audio_dec) = douno_media_io::distribucion::verificar(out)?;
                let muestras_dec = audio_dec.first().map(|c| c.len()).unwrap_or(0);
                if info.contenedor != "webm"
                    || info.codec_video.as_deref() != Some("Vp9")
                    || info.codec_audio.as_deref() != Some("Opus")
                    || (info.ancho, info.alto) != (Some(ancho as usize), Some(alto as usize))
                    || cuadros_dec as u64 != informe.cuadros
                    || audio_dec.len() != pcm.channels as usize
                    || muestras_dec.abs_diff(muestras) > 4096
                {
                    return Err(format!(
                        "QC de entrega: reparseo WebM no casa: {info:?} cuadros_dec={cuadros_dec} muestras_dec={muestras_dec} vs {}/{muestras}",
                        informe.cuadros
                    ).into());
                }
                senal_redecodificada = Some(qc_senal_redecodificada(
                    out, ancho, alto, fps_num, fps_den, &audio_dec,
                )?);
                detalle = format!(
                    "WebM verificado re-decodificando: {ancho}×{alto}, {} cuadros, {muestras_dec} muestras de sonido, {:.0} kbps imagen + {:.0} kbps sonido, {} bytes; QC de señal re-decodificado: {}",
                    informe.cuadros, informe_cod.kbps_video, informe_cod.kbps_audio, informe_cod.bytes,
                    senal_redecodificada.as_ref().unwrap().resumen()
                );
                if !opciones.subtitulos.is_empty() {
                    detalle.push_str(&format!(
                        "; subtítulos ({} cues) como archivo aparte: dentro del archivo viajan en MKV y en el MP4 máster",
                        opciones.subtitulos.len()
                    ));
                }
                mover_sidecars(&informe, out, &mut creados)?;
            }
            PresetNativo::Mp4Hdr10 => {
                let mut cod = douno_media_io::distribucion::CodificadorHdr10::crear(
                    ancho, alto, fps_num, fps_den, 1000,
                )?;
                let mut frame = Vec::new();
                for i in 0..y4m.frame_count() {
                    if let Some(c) = &opciones.control {
                        c.verificar()?; c.fijar_etapa("codificando"); c.avanzar(i as u64);
                    }
                    y4m.read_ordinal(i, &mut frame)?;
                    let (y, u, v, cll, fall) = cuadro_sdr_a_hdr10(&frame, ancho as usize, alto as usize);
                    cod.declarar_luminancia(cll, fall);
                    cod.cuadro(&y, &u, &v)?;
                }
                let informe_hdr = cod.finalizar(out, &pcm.data, pcm.channels)?;
                creados.push(out.to_path_buf());
                if informe_hdr.cuadros != informe.cuadros {
                    return Err("QC de entrega: HDR10 no casa con lo renderizado".into());
                }
                detalle = douno_media_io::distribucion::verificar_hdr10(out, &informe_hdr)?;
                detalle.push_str("; conversión SDR→HDR en luz lineal, blanco 203 cd/m² declarado");
                match douno_media_io::distribucion::verificar(out) {
                    Ok((_, cuadros_dec, audio_dec)) if cuadros_dec as u64 == informe.cuadros => {
                        match qc_senal_redecodificada(out, ancho, alto, fps_num, fps_den, &audio_dec) {
                            Ok(qc) => {
                                detalle.push_str(&format!(
                                    "; QC de señal re-decodificado (proyección BT.709 declarada): {}",
                                    qc.resumen()
                                ));
                                senal_redecodificada = Some(qc);
                            }
                            Err(e) => detalle.push_str(&format!(
                                "; QC de señal re-decodificado abstiene nombrado: {e}"
                            )),
                        }
                    }
                    Ok((_, cuadros_dec, _)) => detalle.push_str(&format!(
                        "; QC de señal re-decodificado abstiene: {cuadros_dec} cuadros decodificados ≠ {}",
                        informe.cuadros
                    )),
                    Err(e) => detalle.push_str(&format!(
                        "; QC de señal re-decodificado abstiene nombrado: {e}"
                    )),
                }
                if !opciones.subtitulos.is_empty() {
                    detalle.push_str(&format!(
                        "; subtítulos ({} cues) como archivo aparte",
                        opciones.subtitulos.len()
                    ));
                }
                mover_sidecars(&informe, out, &mut creados)?;
            }
            PresetNativo::Mp4Hevc | PresetNativo::Mp4Hevc10 | PresetNativo::Mp4Hlg => {
                use douno_media_io::distribucion::SenalHevc;
                let senal = match preset {
                    PresetNativo::Mp4Hevc => SenalHevc::Sdr8,
                    PresetNativo::Mp4Hevc10 => SenalHevc::Sdr10,
                    _ => SenalHevc::Hlg,
                };
                let mut cod = douno_media_io::distribucion::CodificadorHevc::crear(
                    ancho, alto, fps_num, fps_den, senal,
                )?;
                let mut frame = Vec::new();
                for i in 0..y4m.frame_count() {
                    if let Some(c) = &opciones.control {
                        c.verificar()?; c.fijar_etapa("codificando"); c.avanzar(i as u64);
                    }
                    y4m.read_ordinal(i, &mut frame)?;
                    if senal == SenalHevc::Hlg {
                        let (y, u, v) =
                            cuadro_sdr_a_hlg(&frame, ancho as usize, alto as usize);
                        cod.cuadro_hlg(&y, &u, &v)?;
                    } else {
                        cod.cuadro_sdr(&frame)?;
                    }
                }
                let cues_dentro: Vec<(f64, f64, String)> = opciones
                    .subtitulos
                    .iter()
                    .map(|c| {
                        (
                            c.inicio as f64 / 48_000.0,
                            c.fin as f64 / 48_000.0,
                            c.lineas.join("\n"),
                        )
                    })
                    .collect();
                let informe_cod =
                    cod.finalizar(out, &pcm.data, pcm.channels, &cues_dentro)?;
                creados.push(out.to_path_buf());
                if informe_cod.cuadros != informe.cuadros {
                    return Err("QC de entrega: HEVC no casa con lo renderizado".into());
                }
                detalle = douno_media_io::distribucion::verificar_hevc(
                    out,
                    senal,
                    informe.cuadros,
                )?;
                detalle.push_str(&format!(
                    "; {:.0} kbps imagen + {:.0} kbps sonido, {} bytes",
                    informe_cod.kbps_video, informe_cod.kbps_audio, informe_cod.bytes
                ));
                match douno_media_io::distribucion::verificar(out) {
                    Ok((_, cuadros_dec, audio_dec)) if cuadros_dec as u64 == informe.cuadros => {
                        match qc_senal_redecodificada(out, ancho, alto, fps_num, fps_den, &audio_dec) {
                            Ok(qc) => {
                                detalle.push_str(&format!(
                                    "; QC de señal re-decodificado: {}",
                                    qc.resumen()
                                ));
                                senal_redecodificada = Some(qc);
                            }
                            Err(e) => detalle.push_str(&format!(
                                "; QC de señal re-decodificado abstiene nombrado: {e}"
                            )),
                        }
                    }
                    Ok((_, cuadros_dec, _)) => detalle.push_str(&format!(
                        "; QC de señal re-decodificado abstiene: {cuadros_dec} cuadros decodificados ≠ {}",
                        informe.cuadros
                    )),
                    Err(e) => detalle.push_str(&format!(
                        "; QC de señal re-decodificado abstiene nombrado: {e}"
                    )),
                }
                if senal == SenalHevc::Hlg {
                    detalle.push_str(
                        "; conversión SDR→HLG en luz lineal, blanco 203 cd/m² sobre pico 1000 declarado, sin metadata PQ",
                    );
                }
                if !opciones.subtitulos.is_empty() {
                    let parseado = crate::formatos::parsear_mp4(out)?;
                    verificar_pista_texto(&parseado, &opciones.subtitulos, muestras)?;
                    detalle.push_str(&format!(
                        "; subtítulos ({} cues) dentro del archivo como pista de texto, verificados cue a cue, además de los archivos aparte",
                        opciones.subtitulos.len()
                    ));
                }
                mover_sidecars(&informe, out, &mut creados)?;
            }
            PresetNativo::GifAnimado => {
                // Retardo en centésimas desde fps racional: si el
                // fps no cabe (retardo <2 cs), abstención declarada.
                let retardo = (100u64 * u64::from(fps_den) / u64::from(fps_num)) as u16;
                if retardo < 2 {
                    return Err(format!(
                        "abstención de motor: GIF a {fps_num}/{fps_den} fps pide retardo menor de 2 centésimas; baja la cadencia o entrega en otro formato"
                    )
                    .into());
                }
                let mut cuadros_rgb = Vec::with_capacity(y4m.frame_count());
                let mut frame = Vec::new();
                for i in 0..y4m.frame_count() {
                    if let Some(c) = &opciones.control {
                        c.verificar()?; c.fijar_etapa("codificando"); c.avanzar(i as u64);
                    }
                    y4m.read_ordinal(i, &mut frame)?;
                    cuadros_rgb.push(yuv420_a_rgb(&frame, ancho as usize, alto as usize)?);
                }
                {
                    let mut f = BufWriter::new(
                        std::fs::OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(out)?,
                    );
                    crate::formatos::escribir_gif(&mut f, &cuadros_rgb, ancho, alto, retardo)?;
                    use std::io::Write;
                    f.flush()?;
                }
                creados.push(out.to_path_buf());
                // QC releyendo lo producido con el decoder propio:
                // cuadros, geometría, retardos y píxeles
                // cuantizados exactos contra el render.
                let leido = crate::formatos::leer_gif(&std::fs::read(out)?)?;
                if (leido.ancho, leido.alto) != (ancho, alto)
                    || leido.cuadros.len() as u64 != informe.cuadros
                    || leido.retardos_cs.iter().any(|&r| r != retardo)
                {
                    return Err("QC de entrega: GIF releyido no casa con lo renderizado".into());
                }
                for (indices, rgb) in leido.cuadros.iter().zip(&cuadros_rgb) {
                    let esperado: Vec<u8> = rgb
                        .chunks_exact(3)
                        .map(|c| ((c[0] >> 5) << 5) | ((c[1] >> 5) << 2) | (c[2] >> 6))
                        .collect();
                    if *indices != esperado {
                        return Err(
                            "QC de entrega: píxeles GIF cuantizados no casan con el render".into(),
                        );
                    }
                }
                detalle = format!(
                    "GIF animado {ancho}×{alto}, {} cuadros releyidos exactos, retardo {retardo} cs, paleta 256 declarada; el sonido ({muestras} muestras) no viaja en GIF",
                    informe.cuadros
                );
                if !opciones.subtitulos.is_empty() {
                    detalle.push_str(&format!(
                        "; subtítulos ({} cues) como archivo aparte",
                        opciones.subtitulos.len()
                    ));
                }
                mover_sidecars(&informe, out, &mut creados)?;
            }
            PresetNativo::PngWav => {
                std::fs::create_dir(out)?;
                creados.push(out.to_path_buf());
                let mut frame = Vec::new();
                for i in 0..y4m.frame_count() {
                    if let Some(c) = &opciones.control {
                        c.verificar()?; c.fijar_etapa("codificando"); c.avanzar(i as u64);
                    }
                    y4m.read_ordinal(i, &mut frame)?;
                    let rgb = yuv420_a_rgb(&frame, ancho as usize, alto as usize)?;
                    let png = out.join(format!("cuadro_{i:06}.png"));
                    let mut f = BufWriter::new(
                        std::fs::OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(&png)?,
                    );
                    escribir_png(&mut f, &rgb, ancho, alto)?;
                    use std::io::Write;
                    f.flush()?;
                    creados.push(png);
                }
                // QC: primer y último PNG releyidos con el decoder
                // propio, píxeles contra el render.
                for i in [0, y4m.frame_count() - 1] {
                    let datos = std::fs::read(out.join(format!("cuadro_{i:06}.png")))?;
                    let (w, h, rgb) = leer_png(&datos)?;
                    y4m.read_ordinal(i, &mut frame)?;
                    let esperado = yuv420_a_rgb(&frame, ancho as usize, alto as usize)?;
                    if (w, h) != (ancho, alto) || rgb != esperado {
                        return Err(format!(
                            "QC de entrega: PNG {i} no casa con el cuadro renderizado"
                        )
                        .into());
                    }
                }
                let wav_final = out.join("audio.wav");
                std::fs::copy(&wav_render, &wav_final)?;
                creados.push(wav_final);
                for sidecar in &informe.sidecars_subtitulos {
                    let nombre = sidecar.file_name().expect("sidecar con nombre");
                    // El sidecar del staging lleva su stem; en el
                    // directorio final se nombra por extensión.
                    let ext = sidecar.extension().expect("sidecar con extensión");
                    let destino = out.join(format!("subtitulos.{}", ext.to_string_lossy()));
                    let _ = nombre;
                    std::fs::copy(sidecar, &destino)?;
                    creados.push(destino);
                }
                detalle = format!(
                    "{} PNG {ancho}×{alto} + WAV {muestras} muestras; primero/último releyidos exactos",
                    informe.cuadros
                );
            }
        }
        let mut vistos = std::collections::BTreeSet::new();
        let archivos = creados
            .iter()
            .filter(|path| path.is_file() && vistos.insert((*path).clone()))
            .map(|path| sha256_archivo(path))
            .collect::<Result<Vec<_>>>()?;
        Ok(InformeEntregaNativa {
            preset,
            plan,
            qc: QcEntrega {
                cuadros: informe.cuadros,
                muestras,
                duracion_s: muestras as f64 / 48_000.0,
                ancho,
                alto,
                fps_num,
                fps_den,
                medicion,
                senal,
                senal_redecodificada,
                canales_audio: pcm.channels,
                pts_vfr: opciones.pts_vfr.clone(),
                niveles_canales_db,
                mezcla51: informe.mezcla51.clone(),
                detalle,
            },
            informe,
            archivos,
        })
    })();
    if intento.is_err() {
        // Sin entrega a medias: retirar lo creado (directorio PNG
        // entero si lo creamos nosotros).
        for path in creados.iter().rev() {
            if path.is_dir() {
                let _ = std::fs::remove_dir_all(path);
            } else {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    intento
}

fn mover_sidecars(informe: &InformeNativo, out: &Path, creados: &mut Vec<PathBuf>) -> Result<()> {
    for sidecar in &informe.sidecars_subtitulos {
        let ext = sidecar.extension().expect("sidecar con extensión");
        let destino = out.with_extension(ext);
        if destino.exists() {
            return Err(format!(
                "abstención de motor: sidecar {} ya existe",
                destino.display()
            )
            .into());
        }
        std::fs::copy(sidecar, &destino)?;
        creados.push(destino);
    }
    Ok(())
}
