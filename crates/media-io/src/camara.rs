//! Material de cámara (MP4/MOV/MKV/WebM/MXF/AVI/MPEG-TS/PS/Ogg)
//! decodificado por el motor propio sin FFmpeg.
//!
//! Códecs/contenedores: crates `craft-media`, `craft-video` y
//! `craft-audio` de FilmCraft/craft-libs (MIT OR Apache-2.0, pin en
//! `Cargo.toml`; avisos en `third_party/filmcraft/`), conformidad
//! medida contra FFmpeg el 2026-12-28: H.264/HEVC bit-exactos
//! 8/10-bit 4:2:0 y 4:2:2, ProRes ±1 LSB, AAC-LC, MKV, MXF MPEG-2.
//!
//! Reconocimiento universal 2026-12-28 (corpus FFmpeg 2 s/50 cuadros/
//! 96 000 muestras, gate `tests/codecs_universal.rs` con
//! `EDit_CODECS_DIR`): contenedores AVI, MPEG-TS, MPEG-PS y Ogg
//! además de MP4/MOV/MKV/WebM (por DocType EBML)/MXF; vídeo VP8,
//! VP9, AV1, DNxHD/DNxHR, MJPEG y FFV1 (solo intra con range coder:
//! inter y Golomb-Rice abstienen con motivo en `capacidad`); audio
//! Opus, MP3, MP2, AC-3, E-AC-3, ALAC, Vorbis, FLAC y PCM además de
//! AAC, en contenedor y suelto. Cuadros y muestras exactos contra
//! ffprobe/ffmpeg en todo el corpus (la cuantización de trama
//! MP2/AC-3/E-AC-3 y el padding MP3-en-AVI/AAC-en-TS coinciden con
//! lo que entrega FFmpeg). El formato se elige por contenido
//! (magic/demux), nunca por extensión. Sin symphonia (MPL): FLAC y
//! Vorbis-en-Matroska van por paquetes propios.
//!
//! Profesionalización 2026-12-28 (rechazos cerrados):
//! - **Memoria acotada**: el demux lee por rangos (`ByteSource`
//!   sobre `File`); ya no se carga el archivo entero a RAM. Cada
//!   muestra se lee con seek al decodificarla (unidades MPEG por
//!   `read_unit`, paquetes Ogg por rangos). Excepción declarada: la
//!   ruta de archivo de `audio48` usa `craft_audio::decode(&[u8])`.
//! - **VFR real**: cada muestra lleva PTS/duración normalizados a
//!   muestras de 48 kHz desde la escala del contenedor (timescale
//!   ISO-BMFF, timebase Matroska, edit rate MXF, scale/rate AVI,
//!   PTS 90 kHz MPEG con origen común A/V, granule Ogg). El muestreo
//!   gris/RGB/proxy elige el cuadro cuyo PTS cubre cada instante,
//!   no un índice CFR supuesto. MKV/MXF ya reportan duración real
//!   (antes 0: el tope de 1800 s no les aplicaba).
//! - **Seek**: `decodificar_desde` arranca en la muestra sync
//!   anterior al instante pedido; el muestreo disperso no decodifica
//!   desde cero cuando los instantes caen tras un keyframe.
//! - **Color por autoridad**: matriz/rango desde `colr` (MP4/MOV) o
//!   elemento Colour (MKV); si el contenedor no lo declara, se
//!   infiere por geometría y se declara la inferencia. La conversión
//!   YUV→RGB usa coeficientes 601/709/2020 y rango limitado/completo
//!   según esa autoridad (antes: 601 limitado fijo).
//!
//! Paquete C (2026-12-29) A10-A13, medido contra FFmpeg 9.1 con
//! la sonda `hash_cuadros_decodificados`/`primer_cuadro_planos`
//! (gate `tests/paquete_c_corpus.rs`):
//! - **A13 ProRes**: los 6 sabores (Proxy/LT/422/422 HQ/4444/4444
//!   XQ) decodifican 25/25 cuadros a planos 4:4:4 12-bit; contra
//!   FFmpeg `yuv444p12le` dif. máx. 12-bit: 4444/XQ ≤1 LSB,
//!   422/HQ ≤3, Proxy/LT luma ≤3 y croma ≤15 (filtro de subida
//!   4:2:2→4:4:4 distinto, declarado). El alfa 4444 se preserva
//!   (paquete D 2026-12-30): plano propio del decodificador
//!   expuesto en `primer_cuadro_alfa`, `video_rgba` y
//!   `LectorCamara::cuadro_con_alfa_en`, y contado en geometría,
//!   planos y hash de conformidad. La proyección canónica YUV420
//!   sigue siendo opaca y se declara como tal en `capacidad`:
//!   quien necesite el alfa usa la ruta con alfa, nunca se pierde
//!   en silencio.
//! - **A11 PCM-en-MOV**: s16be/s24le/s24be/s32le/f32le/u8 exactos
//!   (96 000 muestras, pico idéntico). DTS/TrueHD: reconocidos y
//!   nombrados, abstención declarada (sin decodificador propio ni
//!   licencia verificada; ver frontera legal en el parte).
//! - **A12**: AAC/AC-3 5.1 exactos (6 canales × 96 000); la mezcla
//!   baja a estéreo con downmix ITU declarado (antes se tomaban
//!   los 2 primeros canales en silencio). Priming: edit list y
//!   CodecDelay recortan exacto en el corpus (96 000/96 000).
//!   HE-AAC no medido: sin codificador de referencia en la máquina.
//! - **A10**: FFV1 completo por decodificador propio desde RFC 9043
//!   (`ffv1.rs`: v0/1/3, range/Golomb, inter con estado conservado,
//!   slices, RCT/alfa), bit-exacto contra FFmpeg por ser sin
//!   pérdida. DV 25/50 Mb/s (IEC 61834/SMPTE 314M) por el módulo
//!   `dv` de craft-video (misma licencia MIT OR Apache-2.0);
//!   contra FFmpeg en el corpus DV 625/50: 25/25 cuadros, dif.
//!   máx. luma 2 / croma 1 (redondeo IDCT, declarado).
//!   DVCPRO HD y VC-1 reconocidos y nombrados, abstención
//!   declarada.
//!
//! Paquete D frontera (2026-12-30): VC-1/DVCPRO HD/DTS/TrueHD y
//! HE-AAC (SBR/PS, AOT 5/29) abstienen nombrados con su razón de
//! derechos/conformidad (`razon_frontera`); no hay decodificador
//! propio ni licencia de patentes verificada ni corpus de
//! conformidad medido para ellos, así que no se finge decodificar
//! con el AAC-LC medido. El índice de presentación VFR se expone
//! journalable con PTS racionales de origen
//! (`indice_presentacion`), sin degradar a fps medio ni a float.
//!
//! Fuera de la tabla medida se abstiene con motivo; nunca sustituye
//! en silencio. La superficie no nombra esta plomería.

use craft_media::{ByteSource, CodecId};
use craft_video::frame::{ColorFamily, Plane, Samples, Subsampling, VideoFrame};
use douno_core::{Result, SR};
use std::io::Write;
use std::path::Path;

/// Tope declarado de duración para análisis nativo de cámara.
pub const MAX_SEGUNDOS: u64 = 1800;

#[derive(Debug, Clone)]
pub struct InfoCamara {
    pub contenedor: &'static str,
    pub codec_video: Option<String>,
    pub ancho: Option<usize>,
    pub alto: Option<usize>,
    pub cuadros: usize,
    /// Cadencia medida de la pista de vídeo (cuadros / duración de
    /// esa pista, sin el priming de audio del contenedor).
    pub fps_num: Option<u64>,
    pub fps_den: Option<u64>,
    pub duracion_muestras: u64,
    pub tiene_audio: bool,
    pub codec_audio: Option<String>,
    /// Sabor/variante declarada del vídeo (ProRes 422 HQ, 4444 con
    /// alfa, FFV1 inter/Golomb…) o nombre del códec fuera de tabla
    /// (DV, VC-1…): la abstención siempre dice qué es (A10-A13).
    pub detalle_video: Option<String>,
    /// Nombre del audio fuera de tabla (DTS, TrueHD…) si lo hay.
    pub detalle_audio: Option<String>,
    /// Autoridad de color declarada/inferida, en lenguaje de editor.
    pub color: String,
    /// La misma autoridad en datos (matriz/primarias/transferencia
    /// y fuente), para decidir SDR/HDR sin parsear la descripción.
    pub color_autoridad: ColorAutoridad,
    /// Señal HDR completa declarada (PQ/HLG BT.2020), si el
    /// contenedor la declara entera; `None` = SDR o señal
    /// incompleta (nunca se infiere HDR por geometría).
    pub hdr: Option<String>,
    /// true si los PTS no son uniformes (VFR detectado por señal).
    pub vfr: bool,
    /// true si el material declara canal alfa preservable
    /// (ProRes 4444/4444 XQ por fourcc; el plano real se lee con
    /// `primer_cuadro_alfa`/`video_rgba`).
    pub tiene_alfa: bool,
}

/// Autoridad de color del material (H.273).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColorAutoridad {
    /// MatrixCoefficients: 1=709, 5/6=601, 9=2020 NCL.
    pub matriz: u8,
    pub rango_completo: bool,
    pub primarias: Option<u8>,
    pub transferencia: Option<u8>,
    /// De dónde salió: "colr", "Colour MKV" o inferencia declarada.
    pub fuente: &'static str,
}

impl ColorAutoridad {
    fn inferida(alto: usize) -> Self {
        Self {
            matriz: if alto >= 720 { 1 } else { 6 },
            rango_completo: false,
            primarias: None,
            transferencia: None,
            fuente: "inferido por geometría (el contenedor no lo declara)",
        }
    }
    pub fn descripcion(&self) -> String {
        let m = match self.matriz {
            1 => "BT.709",
            9 => "BT.2020",
            _ => "BT.601",
        };
        let hdr = match (self.primarias, self.transferencia, self.matriz) {
            (Some(9), Some(16), 9) => " HDR PQ",
            (Some(9), Some(18), 9) => " HDR HLG",
            _ => "",
        };
        format!(
            "{m}{hdr} rango {} · {}",
            if self.rango_completo {
                "completo"
            } else {
                "limitado"
            },
            self.fuente
        )
    }
    /// Señal HDR completa y declarada (primarias 2020 +
    /// transferencia PQ/HLG + matriz 2020). Incompleta = None:
    /// la ruta HDR se abstiene nombrándolo, no adivina.
    pub fn senal_hdr(&self) -> Option<&'static str> {
        match (self.primarias, self.transferencia, self.matriz) {
            (Some(9), Some(16), 9) => Some("HDR PQ BT.2020"),
            (Some(9), Some(18), 9) => Some("HDR HLG BT.2020"),
            _ => None,
        }
    }
    /// YUV 8-bit → RGB con la matriz/rango de la autoridad.
    fn a_rgb(&self, y: u8, u: u8, v: u8) -> (u8, u8, u8) {
        let (kr, kb) = match self.matriz {
            1 => (0.2126f32, 0.0722f32),
            9 => (0.2627, 0.0593),
            _ => (0.299, 0.114),
        };
        let (yy, uu, vv) = if self.rango_completo {
            (
                f32::from(y) / 255.0,
                (f32::from(u) - 128.0) / 255.0,
                (f32::from(v) - 128.0) / 255.0,
            )
        } else {
            (
                (f32::from(y) - 16.0) / 219.0,
                (f32::from(u) - 128.0) / 224.0,
                (f32::from(v) - 128.0) / 224.0,
            )
        };
        let r = yy + 2.0 * (1.0 - kr) * vv;
        let b = yy + 2.0 * (1.0 - kb) * uu;
        let g = (yy - kr * r - kb * b) / (1.0 - kr - kb);
        let q = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
        (q(r), q(g), q(b))
    }
}

#[derive(Clone)]
struct Muestra {
    offset: u64,
    size: u32,
    /// PTS normalizado a muestras de 48 kHz.
    pts: i64,
    dur: u64,
    /// PTS/duración en ticks de origen del contenedor, para el
    /// índice racional journalable. Por defecto coinciden con la
    /// normalización 48 kHz (base 1/48000 de la pista).
    pts_ticks: i64,
    dur_ticks: u64,
    sync: bool,
    /// Rangos físicos cuando la muestra no es contigua (paquete Ogg
    /// que cruza páginas). Vacío: un solo rango `offset..offset+size`.
    /// En MPEG-TS/PS `offset` es el índice de unidad dentro de su
    /// pista y la lectura va por `mpegts::File::read_unit`.
    partes: Vec<(u64, u32)>,
}

impl Muestra {
    fn simple(offset: u64, size: u32, pts: i64, dur: u64, sync: bool) -> Self {
        Self {
            offset,
            size,
            pts,
            dur,
            pts_ticks: pts,
            dur_ticks: dur,
            sync,
            partes: Vec::new(),
        }
    }
    /// Declara los ticks de origen exactos de esta muestra.
    fn con_ticks(mut self, pts_ticks: i64, dur_ticks: u64) -> Self {
        self.pts_ticks = pts_ticks;
        self.dur_ticks = dur_ticks;
        self
    }
}

struct Pista {
    params: craft_media::CodecParams,
    muestras: Vec<Muestra>,
    es_video: bool,
    duracion_muestras: u64,
    color: Option<ColorAutoridad>,
    /// Muestras 48 kHz de priming/pre-skip que el contenedor declara
    /// no presentadas (CodecDelay MKV, edit inicial ISO-BMFF).
    salto_muestras: u64,
    /// Índice de stream en `Fuente::mpeg` (solo MPEG-TS/PS).
    mpeg: Option<usize>,
    /// Nombre del códec cuando `params.codec` es `Unknown` (DTS…),
    /// para que la abstención diga qué es.
    motivo: Option<String>,
    /// Base de tiempo de origen: segundos por tick = num/den.
    /// Por defecto 1/48000 (la normalización ya es el origen).
    base: (u64, u64),
}

impl Pista {
    fn nueva(
        params: craft_media::CodecParams,
        muestras: Vec<Muestra>,
        es_video: bool,
        color: Option<ColorAutoridad>,
    ) -> Self {
        let duracion_muestras = muestras
            .iter()
            .map(|m| m.pts.max(0) as u64 + m.dur)
            .max()
            .unwrap_or(0);
        Self {
            params,
            muestras,
            es_video,
            duracion_muestras,
            color,
            salto_muestras: 0,
            mpeg: None,
            motivo: None,
            base: (1, SR),
        }
    }
}

struct Fuente {
    contenedor: &'static str,
    pistas: Vec<Pista>,
    /// Demux MPEG-TS/PS retenido: sus unidades no son rangos
    /// contiguos del archivo y se leen con `read_unit`.
    mpeg: Option<Box<craft_media::mpegts::File>>,
}

/// Lee los bytes de una muestra (rango, partes Ogg o unidad MPEG).
fn leer_muestra(
    file: &std::fs::File,
    fuente: &Fuente,
    pista: &Pista,
    m: &Muestra,
    buf: &mut Vec<u8>,
) -> Result<()> {
    buf.clear();
    if let (Some(mpeg), Some(stream)) = (&fuente.mpeg, pista.mpeg) {
        *buf = mpeg
            .read_unit(file, stream, m.offset as usize)
            .map_err(|e| format!("unidad MPEG ilegible: {e:?}"))?;
        return Ok(());
    }
    if m.partes.is_empty() {
        buf.resize(m.size as usize, 0);
        file.read_at(m.offset, buf)
            .map_err(|e| format!("muestra fuera del archivo: {e}"))?;
    } else {
        for &(offset, size) in &m.partes {
            let desde = buf.len();
            buf.resize(desde + size as usize, 0);
            file.read_at(offset, &mut buf[desde..])
                .map_err(|e| format!("muestra fuera del archivo: {e}"))?;
        }
    }
    Ok(())
}

/// Escala ticks→muestras 48 kHz con aritmética entera exacta.
fn a_muestras(ticks: i64, num: u64, den: u64) -> i64 {
    // segundos = ticks * num/den ; muestras = segundos * SR.
    // División suelo (no truncamiento hacia cero): un PTS negativo
    // cae en la muestra que lo contiene, igual que uno positivo.
    let v = (i128::from(ticks) * i128::from(num) * i128::from(SR))
        .div_euclid(i128::from(den.max(1)));
    v.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

/// Lee la caja `colr` del moov (solo el moov, acotado) sin cargar
/// el archivo: escanea cajas de primer nivel con seek.
fn color_colr(file: &std::fs::File) -> Option<ColorAutoridad> {
    let total = file.len();
    let mut pos = 0u64;
    let mut cab = [0u8; 16];
    while pos + 8 <= total {
        file.read_at(pos, &mut cab[..8]).ok()?;
        let mut size = u64::from(u32::from_be_bytes(cab[..4].try_into().ok()?));
        let tipo: [u8; 4] = cab[4..8].try_into().ok()?;
        let mut header = 8u64;
        if size == 1 {
            file.read_at(pos + 8, &mut cab[8..16]).ok()?;
            size = u64::from_be_bytes(cab[8..16].try_into().ok()?);
            header = 16;
        } else if size == 0 {
            size = total - pos;
        }
        if size < header || pos + size > total {
            return None;
        }
        if &tipo == b"moov" {
            if size > 256 * 1024 * 1024 {
                return None; // moov desmedido: no se carga, se declara inferencia
            }
            let mut moov = vec![0u8; size as usize];
            file.read_at(pos, &mut moov).ok()?;
            return buscar_colr(&moov);
        }
        pos += size;
    }
    None
}

fn buscar_colr(moov: &[u8]) -> Option<ColorAutoridad> {
    // colr + tipo nclc/nclx + primarias u16 + transferencia u16 + matriz u16 [+ rango u8]
    for i in 0..moov.len().saturating_sub(19) {
        if &moov[i..i + 4] == b"colr" {
            let tipo = &moov[i + 4..i + 8];
            if tipo == b"nclc" || tipo == b"nclx" {
                let u16be = |j: usize| u16::from_be_bytes([moov[j], moov[j + 1]]);
                let primarias = u16be(i + 8);
                let transferencia = u16be(i + 10);
                let matriz = u16be(i + 12);
                let completo = tipo == b"nclx" && moov.get(i + 14).is_some_and(|b| b & 0x80 != 0);
                if matriz <= 255 {
                    return Some(ColorAutoridad {
                        matriz: matriz as u8,
                        rango_completo: completo,
                        primarias: u8::try_from(primarias).ok(),
                        transferencia: u8::try_from(transferencia).ok(),
                        fuente: "declarado en el contenedor (colr)",
                    });
                }
            }
        }
    }
    None
}

/// Lector de bits MSB para SPS.
struct Bits<'a> {
    datos: &'a [u8],
    pos: usize,
}
impl Bits<'_> {
    fn u(&mut self, n: usize) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            let byte = *self.datos.get(self.pos / 8)?;
            v = (v << 1) | u32::from((byte >> (7 - self.pos % 8)) & 1);
            self.pos += 1;
        }
        Some(v)
    }
    fn ue(&mut self) -> Option<u32> {
        let mut ceros = 0usize;
        while self.u(1)? == 0 {
            ceros += 1;
            if ceros > 31 {
                return None;
            }
        }
        Some((1u32 << ceros) - 1 + if ceros > 0 { self.u(ceros)? } else { 0 })
    }
    fn se(&mut self) -> Option<i32> {
        let v = self.ue()?;
        Some(if v % 2 == 1 {
            (v as i32 + 1) / 2
        } else {
            -(v as i32) / 2
        })
    }
}

/// Autoridad de color desde el VUI del SPS H.264 en avcC (donde
/// FFmpeg y las cámaras declaran matriz/rango cuando no hay colr).
fn color_sps_h264(extradata: &[u8]) -> Option<ColorAutoridad> {
    if extradata.len() < 8 || extradata[0] != 1 {
        return None;
    }
    let sps_len = usize::from(u16::from_be_bytes([extradata[6], extradata[7]]));
    let nal = extradata.get(8..8 + sps_len)?;
    if nal.first()? & 0x1f != 7 {
        return None;
    }
    // RBSP: quitar emulation prevention 00 00 03 -> 00 00.
    let mut rbsp = Vec::with_capacity(nal.len());
    let mut i = 1usize;
    while i < nal.len() {
        if i + 2 < nal.len() && nal[i] == 0 && nal[i + 1] == 0 && nal[i + 2] == 3 {
            rbsp.extend_from_slice(&[0, 0]);
            i += 3;
        } else {
            rbsp.push(nal[i]);
            i += 1;
        }
    }
    let mut b = Bits {
        datos: &rbsp,
        pos: 0,
    };
    let profile = b.u(8)?;
    b.u(16)?; // constraint + level
    b.ue()?; // sps id
    if matches!(
        profile,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        let chroma = b.ue()?;
        if chroma == 3 {
            b.u(1)?;
        }
        b.ue()?;
        b.ue()?; // bit depths
        b.u(1)?; // qpprime
        if b.u(1)? == 1 {
            return None;
        } // scaling matrices: abstención declarada
    }
    b.ue()?; // log2_max_frame_num-4
    match b.ue()? {
        // pic_order_cnt_type
        0 => {
            b.ue()?;
        }
        1 => {
            b.u(1)?;
            b.se()?;
            b.se()?;
            let n = b.ue()?;
            for _ in 0..n {
                b.se()?;
            }
        }
        _ => {}
    }
    b.ue()?; // max_num_ref_frames
    b.u(1)?; // gaps
    b.ue()?;
    b.ue()?; // width/height mbs
    if b.u(1)? == 0 {
        b.u(1)?;
    } // frame_mbs_only / mb_adaptive
    b.u(1)?; // direct_8x8
    if b.u(1)? == 1 {
        for _ in 0..4 {
            b.ue()?;
        }
    } // cropping
    if b.u(1)? == 0 {
        return None;
    } // sin VUI
    if b.u(1)? == 1 {
        // aspect ratio
        if b.u(8)? == 255 {
            b.u(16)?;
            b.u(16)?;
        }
    }
    if b.u(1)? == 1 {
        b.u(1)?;
    } // overscan
    if b.u(1)? == 0 {
        return None;
    } // sin video_signal_type
    b.u(3)?; // video_format
    let completo = b.u(1)? == 1;
    if b.u(1)? == 0 {
        return Some(ColorAutoridad {
            matriz: 2,
            rango_completo: completo,
            primarias: None,
            transferencia: None,
            fuente: "rango declarado en SPS VUI, matriz sin declarar",
        });
    }
    let primarias = b.u(8)? as u8;
    let transferencia = b.u(8)? as u8;
    let matriz = b.u(8)? as u8;
    Some(ColorAutoridad {
        matriz,
        rango_completo: completo,
        primarias: Some(primarias),
        transferencia: Some(transferencia),
        fuente: "declarado en el SPS (VUI)",
    })
}

fn abrir(path: &Path) -> std::result::Result<(std::fs::File, Fuente), String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if let Ok(movie) = craft_media::isobmff::open(&file) {
        let colr = color_colr(&file);
        let pistas = movie
            .tracks
            .iter()
            .map(|t| {
                let ts = u64::from(t.timescale.max(1));
                let muestras: Vec<Muestra> = t
                    .samples
                    .iter()
                    .map(|s| {
                        Muestra::simple(
                            s.offset,
                            s.size,
                            a_muestras(s.pts, 1, ts),
                            a_muestras(i64::from(s.duration), 1, ts).max(0) as u64,
                            s.is_sync,
                        )
                        .con_ticks(s.pts, u64::from(s.duration))
                    })
                    .collect();
                let color = colr.or_else(|| {
                    let params = t.codec_params();
                    if params.codec == CodecId::H264 {
                        color_sps_h264(&params.extradata)
                    } else {
                        None
                    }
                });
                let mut pista = Pista::nueva(
                    t.codec_params(),
                    muestras,
                    matches!(t.kind, craft_media::isobmff::TrackKind::Video),
                    color,
                );
                // Edit inicial con media_time > 0: priming no presentado.
                if let Some(e) = t.edits.iter().find(|e| e.media_time > 0) {
                    pista.salto_muestras = a_muestras(e.media_time, 1, ts).max(0) as u64;
                }
                pista.base = (1, ts);
                if pista.params.codec == CodecId::Unknown {
                    pista.motivo = nombre_fuera_tabla(pista.params.tag, None);
                }
                pista
            })
            .collect();
        return Ok((
            file,
            Fuente {
                contenedor: if movie.is_quicktime { "mov" } else { "mp4" },
                pistas,
                mpeg: None,
            },
        ));
    }
    if let Ok(f) = craft_media::matroska::open(&file) {
        let pistas = f
            .tracks
            .iter()
            .map(|t| {
                let params = t.codec_params();
                let (num, den) = t.timebase;
                let muestras: Vec<Muestra> = t
                    .samples
                    .iter()
                    .map(|s| {
                        Muestra::simple(
                            s.offset,
                            s.size,
                            a_muestras(s.pts, num, den),
                            a_muestras(s.duration as i64, num, den).max(0) as u64,
                            s.keyframe,
                        )
                        .con_ticks(s.pts, s.duration)
                    })
                    .collect();
                let color =
                    t.video
                        .as_ref()
                        .and_then(|v| v.color.as_ref())
                        .map(|c| ColorAutoridad {
                            matriz: c.matrix_coefficients.unwrap_or(2) as u8,
                            rango_completo: c.range == Some(2),
                            primarias: c.primaries.map(|p| p as u8),
                            transferencia: c.transfer_characteristics.map(|p| p as u8),
                            fuente: "declarado en el contenedor (Colour)",
                        });
                let es_video = t.kind == craft_media::matroska::TrackKind::Video;
                let mut pista = Pista::nueva(params, muestras, es_video, color);
                pista.base = (num, den);
                if pista.params.codec == CodecId::Unknown {
                    pista.motivo =
                        nombre_fuera_tabla(pista.params.tag, Some(&t.codec_id));
                }
                // CodecDelay: priming/pre-skip declarado no presentado.
                pista.salto_muestras =
                    (u128::from(t.codec_delay_ns) * u128::from(SR) / 1_000_000_000) as u64;
                pista
            })
            .collect();
        return Ok((
            file,
            Fuente {
                // DocType EBML manda: webm es el subconjunto, no otro demux.
                contenedor: if f.is_webm() { "webm" } else { "mkv" },
                pistas,
                mpeg: None,
            },
        ));
    }
    if let Ok(f) = craft_media::mxf::open(&file) {
        let pistas = f
            .tracks
            .iter()
            .map(|t| {
                let params = t.codec_params();
                // edit_rate = cuadros/segundo: segundos = pts * den/num
                let (num, den) = (
                    u64::try_from(t.edit_rate.den).unwrap_or(1).max(1),
                    u64::try_from(t.edit_rate.num).unwrap_or(1).max(1),
                );
                // Imagen en `samples` (edit units); sonido en
                // `chunks` contiguos con su primer sample frame.
                let rate = u64::from(params.sample_rate.unwrap_or(48_000).max(1));
                let muestras: Vec<Muestra> = if t.samples.is_empty() && !t.chunks.is_empty() {
                    t.chunks
                        .iter()
                        .map(|c| Muestra {
                            offset: c.offset,
                            size: u32::try_from(c.size).unwrap_or(u32::MAX),
                            pts: a_muestras(c.first_sample as i64, 1, rate),
                            dur: a_muestras(c.samples as i64, 1, rate).max(0) as u64,
                            pts_ticks: c.first_sample as i64,
                            dur_ticks: c.samples,
                            sync: true,
                            partes: Vec::new(),
                        })
                        .collect()
                } else {
                    t.samples
                        .iter()
                        .map(|s| {
                            Muestra::simple(
                                s.offset,
                                s.size,
                                a_muestras(s.pts, num, den),
                                a_muestras(1, num, den).max(0) as u64,
                                s.key,
                            )
                            .con_ticks(s.pts, 1)
                        })
                        .collect()
                };
                let es_video = t.kind == craft_media::mxf::TrackKind::Picture;
                let mut pista = Pista::nueva(params, muestras, es_video, None);
                pista.base = if t.samples.is_empty() && !t.chunks.is_empty() {
                    (1, rate)
                } else {
                    (num, den)
                };
                if pista.params.codec == CodecId::Unknown {
                    pista.motivo = nombre_fuera_tabla(pista.params.tag, None);
                }
                pista
            })
            .collect();
        return Ok((
            file,
            Fuente {
                contenedor: "mxf",
                pistas,
                mpeg: None,
            },
        ));
    }
    if let Ok(f) = craft_media::avi::open(&file) {
        use craft_media::avi::StreamKind;
        let pistas = f
            .streams
            .iter()
            .filter(|st| matches!(st.kind, StreamKind::Video | StreamKind::Audio))
            .map(|st| {
                // Segundos = unidades * scale/rate. Vídeo: un chunk por
                // unidad. Audio: los chunks reparten `length` unidades
                // en proporción a sus bytes (duración real del strh).
                let (scale, rate) = (u64::from(st.scale.max(1)), u64::from(st.rate.max(1)));
                let total_bytes: u64 = st.chunks.iter().map(|c| u64::from(c.size)).sum();
                let mut cum_bytes = 0u64;
                let muestras: Vec<Muestra> = st
                    .chunks
                    .iter()
                    .enumerate()
                    .map(|(i, c)| {
                        let pts = if st.kind == StreamKind::Video || total_bytes == 0 {
                            a_muestras(i64::from(st.start) + i as i64, scale, rate)
                        } else {
                            let unidades = i128::from(st.start) * i128::from(total_bytes)
                                + i128::from(st.length) * i128::from(cum_bytes);
                            let v = unidades * i128::from(scale) * i128::from(SR)
                                / (i128::from(total_bytes) * i128::from(rate));
                            v.clamp(0, i128::from(i64::MAX)) as i64
                        };
                        cum_bytes += u64::from(c.size);
                        let dur = if st.kind == StreamKind::Video {
                            a_muestras(1, scale, rate).max(0) as u64
                        } else if total_bytes > 0 {
                            let v = i128::from(st.length)
                                * i128::from(c.size)
                                * i128::from(scale)
                                * i128::from(SR)
                                / (i128::from(total_bytes) * i128::from(rate));
                            v.max(0) as u64
                        } else {
                            0
                        };
                        Muestra::simple(c.offset, c.size, pts, dur, c.key).con_ticks(
                            i64::from(st.start) + i as i64,
                            1,
                        )
                    })
                    .collect();
                let mut pista = Pista::nueva(
                    st.codec_params(),
                    muestras,
                    st.kind == StreamKind::Video,
                    None,
                );
                if st.kind == StreamKind::Video {
                    pista.base = (scale, rate);
                }
                if pista.params.codec == CodecId::Unknown {
                    pista.motivo =
                        nombre_fuera_tabla(Some(st.handler), None)
                            .or_else(|| nombre_fuera_tabla(pista.params.tag, None));
                }
                pista
            })
            .collect();
        return Ok((
            file,
            Fuente {
                contenedor: "avi",
                pistas,
                mpeg: None,
            },
        ));
    }
    if let Ok(f) = craft_media::mpegts::open(&file) {
        use craft_media::mpegts::{Format, Kind};
        // Origen común: el PTS (90 kHz) menor de las pistas A/V, para
        // que la línea de tiempo arranque ~0 conservando el sync A/V.
        let origen = f
            .streams
            .iter()
            .filter(|st| matches!(st.kind(), Kind::Video | Kind::Audio))
            .flat_map(|st| st.units.iter().filter_map(|u| u.pts))
            .min()
            .unwrap_or(0);
        let mut pistas = Vec::new();
        for (idx, st) in f.streams.iter().enumerate() {
            if !matches!(st.kind(), Kind::Video | Kind::Audio) || st.units.is_empty() {
                continue;
            }
            // Duración por unidad: paso mediano entre anclas PTS
            // dividido por las unidades que separan (un PES puede
            // llevar varias tramas AAC y solo la primera trae PTS).
            let anclas: Vec<(usize, i64)> = st
                .units
                .iter()
                .enumerate()
                .filter_map(|(i, u)| u.pts.map(|p| (i, p)))
                .collect();
            // Con PTS en todas las unidades (vídeo con B-frames) el
            // paso sale de los PTS ordenados; con anclas escasas
            // (audio en PES) se divide por las unidades que separan.
            let mut pasos: Vec<i64> = if anclas.len() == st.units.len() {
                let mut ordenados: Vec<i64> = anclas.iter().map(|a| a.1).collect();
                ordenados.sort_unstable();
                ordenados
                    .windows(2)
                    .map(|w| w[1] - w[0])
                    .filter(|d| *d > 0)
                    .collect()
            } else {
                anclas
                    .windows(2)
                    .filter_map(|w| {
                        let (di, dp) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
                        (di > 0 && dp > 0).then(|| dp / di as i64)
                    })
                    .collect()
            };
            pasos.sort_unstable();
            let delta = pasos.get(pasos.len() / 2).copied().unwrap_or(3600).max(1);
            let dur = a_muestras(delta, 1, 90_000).max(1) as u64;
            let mut ultimo = origen - delta;
            let muestras: Vec<Muestra> = st
                .units
                .iter()
                .enumerate()
                .map(|(i, u)| {
                    let pts90 = u.pts.unwrap_or_else(|| ultimo + delta);
                    ultimo = pts90;
                    Muestra::simple(
                        i as u64,
                        u.size,
                        a_muestras(pts90 - origen, 1, 90_000),
                        dur,
                        u.key,
                    )
                    .con_ticks(pts90 - origen, delta.max(0) as u64)
                })
                .collect();
            let mut params = st.codec_params();
            // MPEG audio: la capa va en la cabecera de trama, no en el
            // PMT (codec_id dice Mp2 siempre). Se refina por contenido.
            if st.codec == craft_media::mpegts::Codec::MpegAudio
                && let Ok(bytes) = f.read_unit(&file, idx, 0)
                && bytes.len() >= 2
                && bytes[0] == 0xFF
                && bytes[1] & 0xE0 == 0xE0
            {
                params.codec = match (bytes[1] >> 1) & 0x3 {
                    3 => CodecId::Mp1,
                    2 => CodecId::Mp2,
                    1 => CodecId::Mp3,
                    _ => params.codec,
                };
            }
            let mut pista = Pista::nueva(params, muestras, st.kind() == Kind::Video, None);
            pista.mpeg = Some(idx);
            pista.base = (1, 90_000);
            if pista.params.codec == CodecId::Unknown {
                pista.motivo = Some(st.codec.name());
            }
            pistas.push(pista);
        }
        let contenedor = match f.format {
            Format::Ts { .. } => "mpegts",
            Format::Ps { .. } => "mpegps",
        };
        return Ok((
            file,
            Fuente {
                contenedor,
                pistas,
                mpeg: Some(Box::new(f)),
            },
        ));
    }
    if let Ok(f) = craft_media::ogg::open(&file) {
        let pistas = f
            .streams
            .iter()
            .map(|st| {
                let params = st.codec_params();
                // Granule = posición final del último paquete de la
                // página. Opus cuenta a 48 kHz con pre-skip incluido;
                // Vorbis/FLAC a su frecuencia. Entre anclas de granule
                // el fin de cada paquete se interpola por índice
                // (sync aproximado declarado; el audio se decodifica
                // por la ruta de archivo que aplica pre-skip exacto).
                let rate = u64::from(params.sample_rate.unwrap_or(48_000).max(1));
                let preskip: i64 = if params.codec == CodecId::Opus && params.extradata.len() >= 12
                {
                    i64::from(u16::from_le_bytes([
                        params.extradata[10],
                        params.extradata[11],
                    ]))
                } else {
                    0
                };
                let a48 = |granule: i64| -> i64 {
                    if params.codec == CodecId::Opus {
                        (granule - preskip).max(0)
                    } else {
                        a_muestras(granule, 1, rate).max(0)
                    }
                };
                let n = st.packets.len();
                let mut fines = vec![0i64; n];
                let (mut desde, mut base) = (0usize, 0i64);
                for (i, pk) in st.packets.iter().enumerate() {
                    if let Some(g) = pk.granule {
                        let fin = a48(g);
                        let span = (i + 1 - desde) as i64;
                        for (k, slot) in fines.iter_mut().enumerate().take(i + 1).skip(desde) {
                            *slot = base + (fin - base) * (k + 1 - desde) as i64 / span.max(1);
                        }
                        desde = i + 1;
                        base = fin;
                    }
                }
                // Cola sin granule: 20 ms por paquete (estimación).
                for slot in fines.iter_mut().skip(desde) {
                    base += 960;
                    *slot = base;
                }
                let mut anterior = 0i64;
                let muestras: Vec<Muestra> = st
                    .packets
                    .iter()
                    .zip(&fines)
                    .map(|(pk, &fin)| {
                        let pts = anterior;
                        anterior = fin;
                        Muestra {
                            offset: pk.parts.first().map(|p| p.0).unwrap_or(0),
                            size: pk.size,
                            pts,
                            dur: (fin - pts).max(0) as u64,
                            pts_ticks: pts,
                            dur_ticks: (fin - pts).max(0) as u64,
                            // Audio: todo sync. Theora: bit 0x40 del
                            // primer byte marca inter-frame.
                            sync: params.codec != CodecId::Theora || pk.prefix[0] & 0x40 == 0,
                            partes: pk.parts.clone(),
                        }
                    })
                    .collect();
                let es_video = params.codec.is_video();
                let mut pista = Pista::nueva(params, muestras, es_video, None);
                if pista.params.codec == CodecId::Unknown {
                    pista.motivo = nombre_fuera_tabla(pista.params.tag, None);
                }
                pista
            })
            .collect();
        return Ok((
            file,
            Fuente {
                contenedor: "ogg",
                pistas,
                mpeg: None,
            },
        ));
    }
    Err("contenedor no reconocido como MP4/MOV/MKV/WebM/MXF/AVI/MPEG-TS/PS/Ogg".into())
}

/// Tabla medida de vídeo: solo entra lo que decodificó conforme
/// contra FFmpeg (cuadros exactos) en el corpus 2026-12-28.
fn video_medida(codec: CodecId) -> bool {
    matches!(
        codec,
        CodecId::H264
            | CodecId::Hevc
            | CodecId::ProRes
            | CodecId::Mpeg2Video
            | CodecId::Vp8
            | CodecId::Vp9
            | CodecId::Av1
            | CodecId::Dnxhd
            | CodecId::Mjpeg
            | CodecId::Ffv1
    )
}

/// DV en tabla medida: 25 Mb/s (dvsd/dvcp/dvpp/dvsl) y DVCPRO50
/// (dv5n/dv5p). DVCPRO HD (dvh5/dvh6) abstiene nombrado.
fn es_dv(pista: &Pista) -> bool {
    pista.es_video
        && matches!(
            pista.params.tag.as_ref().map(|t| t.as_slice()),
            Some(b"dvsd" | b"dvcp" | b"dvpp" | b"dv5n" | b"dv5p" | b"dvsl" | b"DVSD")
        )
}

fn pista_video_medida(pista: &Pista) -> bool {
    pista.es_video && (video_medida(pista.params.codec) || es_dv(pista))
}

/// Decodificador de vídeo de la tabla medida: craft para la tabla
/// histórica, propio para FFV1 (RFC 9043) y módulo DV de craft.
enum DecodificadorVideo {
    Craft(craft_video::TrackDecoder),
    Dv,
    Ffv1(Box<super::ffv1::DecodificadorFfv1>),
}

impl DecodificadorVideo {
    fn nuevo(pista: &Pista) -> std::result::Result<Self, String> {
        if es_dv(pista) {
            return Ok(Self::Dv);
        }
        if pista.params.codec == CodecId::Ffv1 {
            let dec = super::ffv1::DecodificadorFfv1::nuevo(
                pista.params.width.unwrap_or(0),
                pista.params.height.unwrap_or(0),
                &pista.params.extradata,
            )?;
            return Ok(Self::Ffv1(Box::new(dec)));
        }
        craft_video::TrackDecoder::new(&pista.params)
            .map(Self::Craft)
            .map_err(|e| format!("{e:?}"))
    }
    fn decodificar(&mut self, pkt: &[u8], pts: i64) -> Result<Vec<VideoFrame>> {
        match self {
            Self::Craft(dec) => dec
                .decode(pkt, pts)
                .map_err(|e| format!("decodificación de cámara: {e:?}").into()),
            Self::Dv => {
                let pic = craft_video::dv::decode(pkt)
                    .map_err(|e| format!("DV fuera de la tabla medida: {e:?}"))?;
                let (sub, cw, ch) = match pic.layout {
                    craft_video::dv::Layout::Yuv411 => {
                        (Subsampling { x: 2, y: 0 }, pic.width / 4, pic.height)
                    }
                    craft_video::dv::Layout::Yuv420 => {
                        (Subsampling::S420, pic.width / 2, pic.height / 2)
                    }
                    craft_video::dv::Layout::Yuv422 => {
                        (Subsampling::S422, pic.width / 2, pic.height)
                    }
                };
                let plano = |datos: Vec<u8>, w: usize, h: usize| {
                    Plane::packed(w as u32, h as u32, 8, Samples::U8(datos))
                        .map_err(|e| format!("DV plano: {e:?}"))
                };
                let mut frame = VideoFrame::new(
                    pic.width as u32,
                    pic.height as u32,
                    ColorFamily::YCbCr,
                    sub,
                    vec![
                        plano(pic.y, pic.width, pic.height)?,
                        plano(pic.cb, cw, ch)?,
                        plano(pic.cr, cw, ch)?,
                    ],
                    None,
                )
                .map_err(|e| format!("DV cuadro: {e:?}"))?;
                frame.sar = Some(pic.sample_aspect);
                Ok(vec![frame])
            }
            Self::Ffv1(dec) => Ok(vec![dec.decodificar(pkt)?]),
        }
    }
    fn vaciar(&mut self) -> Result<Vec<VideoFrame>> {
        match self {
            Self::Craft(dec) => dec
                .flush()
                .map_err(|e| format!("decodificación de cámara: {e:?}").into()),
            Self::Dv | Self::Ffv1(_) => Ok(Vec::new()),
        }
    }
}

/// Tabla medida de audio, misma regla que `video_medida`.
fn audio_medida(codec: CodecId) -> bool {
    matches!(
        codec,
        CodecId::Aac
            | CodecId::Opus
            | CodecId::Mp3
            | CodecId::Mp2
            | CodecId::Ac3
            | CodecId::Eac3
            | CodecId::Alac
            | CodecId::Vorbis
            | CodecId::Flac
            | CodecId::Pcm
    )
}

/// Nombre editorial de un códec fuera de la tabla medida, desde el
/// fourcc del contenedor o el CodecID Matroska. `None` si no se
/// reconoce: la abstención dirá el fourcc crudo, nunca «Unknown».
fn nombre_fuera_tabla(tag: Option<[u8; 4]>, codec_id: Option<&str>) -> Option<String> {
    let id = codec_id.unwrap_or("");
    let tag_s = tag.map(|t| String::from_utf8_lossy(&t).into_owned());
    let t = tag_s.as_deref().unwrap_or("");
    let nombre = match (id, t) {
        ("A_DTS", _) | (_, "dtsc" | "dtse" | "dtsh" | "dtsl" | "DTS " | "dts ") => {
            "DTS (DCA)"
        }
        ("A_TRUEHD", _) | (_, "mlpa" | "mlp " | "MLP ") => "Dolby TrueHD (MLP)",
        ("V_MS/VFW/FOURCC", "WVC1" | "WMV3" | "WMVA")
        | (_, "WVC1" | "wvc1" | "WMV3" | "wmv3" | "WMVA" | "vc-1" | "VC-1") => {
            "VC-1 (SMPTE 421M)"
        }
        (_, "dvh5" | "dvh6") => "DVCPRO HD (SMPTE 370M)",
        (_, "dvsd" | "dvcp" | "dvpp" | "dv5n" | "dv5p" | "dvsl" | "DVSD") => {
            "DV (IEC 61834/SMPTE 314M)"
        }
        ("A_MS/ACM", _) => "audio ACM de Windows",
        _ if id.starts_with("V_") || id.starts_with("A_") => return Some(id.to_string()),
        _ if !t.trim().is_empty() => return Some(format!("fourcc «{t}»")),
        _ => return None,
    };
    Some(nombre.to_string())
}

/// Razón de derechos/conformidad de la frontera: por qué un códec
/// reconocido no se decodifica. Sin decodificador propio, sin
/// licencia de patentes verificada y sin corpus de conformidad
/// medido contra referencia no se implementa a ciegas: abstención
/// nombrada con la razón, no un «Unknown» ni una sustitución.
pub fn razon_frontera(nombre: &str) -> Option<&'static str> {
    let n = nombre;
    if n.starts_with("VC-1") {
        Some(
            "VC-1 es SMPTE 421M con patentes de Microsoft y otros; no hay              decodificador propio ni licencia verificada ni corpus de              conformidad medido en EdiT",
        )
    } else if n.starts_with("DVCPRO HD") {
        Some(
            "DVCPRO HD (SMPTE 370M, Panasonic) no está en la tabla medida              DV 25/50; sin decodificador propio medido contra referencia              se abstiene nombrándolo",
        )
    } else if n.starts_with("DTS") {
        Some(
            "DTS (DCA) es propietario de DTS, Inc./Xperi; no hay              decodificador propio ni licencia verificada ni conformidad              medida en EdiT",
        )
    } else if n.starts_with("Dolby TrueHD") {
        Some(
            "Dolby TrueHD (MLP) es propietario de Dolby; no hay              decodificador propio ni licencia verificada ni conformidad              medida en EdiT",
        )
    } else if n.starts_with("HE-AAC") {
        Some(
            "HE-AAC (SBR/PS, patentes MPEG/Via Licensing) no está medido:              el AAC de la tabla es AAC-LC exacto y no se extiende en              silencio a SBR/PS sin corpus de conformidad",
        )
    } else {
        None
    }
}

/// ¿El AudioSpecificConfig declara HE-AAC? AOT 5 (SBR) o 29 (PS),
/// también tras el escape AOT 31. El SBR implícito (extensión
/// 0x2b7 tras el GASpecificConfig) no se adivina: solo el AOT
/// explícito abstiene; el resto lo decide el decodificador medido.
pub fn es_he_aac(extradata: &[u8]) -> bool {
    if extradata.len() < 2 {
        return false;
    }
    let mut aot = u32::from(extradata[0] >> 3);
    if aot == 31 {
        if extradata.len() < 3 {
            return false;
        }
        aot = 32 + (u32::from(extradata[0] & 0x07) << 3 | u32::from(extradata[1] >> 5));
    }
    matches!(aot, 5 | 29)
}

/// Nombre de frontera del audio de una pista, si abstiene por
/// perfil (HE-AAC dentro de un AAC que sí está en tabla).
fn frontera_audio(pista: &Pista) -> Option<&'static str> {
    if pista.params.codec == CodecId::Aac && es_he_aac(&pista.params.extradata) {
        Some("HE-AAC (SBR/PS)")
    } else {
        None
    }
}

/// Abstención nombrada de una pista fuera de tabla, con su razón
/// de frontera si la hay. La usan capacidad y las rutas directas
/// de decodificación: ninguna cae a un error genérico ni a otro
/// decodificador en silencio.
fn abstencion_pista(pista: &Pista, es_video: bool) -> String {
    let nombre = frontera_audio(pista)
        .map(str::to_string)
        .or_else(|| pista.motivo.clone())
        .unwrap_or_else(|| format!("{:?}", pista.params.codec));
    match razon_frontera(&nombre) {
        Some(razon) => format!("abstención de frontera: {nombre}; {razon}"),
        None => format!(
            "códec de {} {nombre} fuera de la tabla medida del motor propio",
            if es_video { "vídeo" } else { "audio" }
        ),
    }
}

/// Sabor ProRes declarado por fourcc (A13): tabla medida completa
/// Proxy/LT/422/422 HQ/4444/4444 XQ el 2026-12-29 contra FFmpeg.
fn sabor_prores(tag: Option<[u8; 4]>) -> Option<&'static str> {
    match tag.as_ref().map(|t| t.as_slice()) {
        Some(b"apco") => Some("ProRes 422 Proxy"),
        Some(b"apcs") => Some("ProRes 422 LT"),
        Some(b"apcn") => Some("ProRes 422"),
        Some(b"apch") => Some("ProRes 422 HQ"),
        Some(b"ap4h") => Some("ProRes 4444 (con alfa)"),
        Some(b"ap4x") => Some("ProRes 4444 XQ (con alfa)"),
        _ => None,
    }
}

/// Sabor ProRes escaneando el moov acotado por el fourcc de la
/// entrada de muestra (solo etiqueta editorial, no decide ruta).
fn sabor_prores_moov(path: &Path) -> Option<&'static str> {
    let file = std::fs::File::open(path).ok()?;
    let total = file.len();
    let mut pos = 0u64;
    let mut cab = [0u8; 16];
    while pos + 8 <= total {
        file.read_at(pos, &mut cab[..8]).ok()?;
        let mut size = u64::from(u32::from_be_bytes(cab[..4].try_into().ok()?));
        let tipo: [u8; 4] = cab[4..8].try_into().ok()?;
        let mut header = 8u64;
        if size == 1 {
            file.read_at(pos + 8, &mut cab[8..16]).ok()?;
            size = u64::from_be_bytes(cab[8..16].try_into().ok()?);
            header = 16;
        } else if size == 0 {
            size = total - pos;
        }
        if size < header || pos + size > total {
            return None;
        }
        if &tipo == b"moov" && size <= 256 * 1024 * 1024 {
            let mut moov = vec![0u8; size as usize];
            file.read_at(pos, &mut moov).ok()?;
            for tag in [b"apco", b"apcs", b"apcn", b"apch", b"ap4h", b"ap4x"] {
                if moov.windows(4).any(|w| w == tag) {
                    return sabor_prores(Some(*tag));
                }
            }
            return None;
        }
        pos += size;
    }
    None
}

fn es_vfr(pista: &Pista) -> bool {
    let mut pts: Vec<i64> = pista.muestras.iter().map(|m| m.pts).collect();
    pts.sort_unstable();
    let deltas: Vec<i64> = pts
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|d| *d > 0)
        .collect();
    if deltas.len() < 3 {
        return false;
    }
    let (min, max) = (*deltas.iter().min().unwrap(), *deltas.iter().max().unwrap());
    // VFR si el intervalo mayor supera al menor en >25% (tolerancia de redondeo).
    max * 4 > min * 5
}

pub fn inspeccionar(path: &Path) -> std::result::Result<InfoCamara, String> {
    let (_file, fuente) = abrir(path)?;
    let video = fuente.pistas.iter().find(|p| p.es_video);
    let audio = fuente
        .pistas
        .iter()
        .find(|p| !p.es_video && (p.params.codec.is_audio() || p.motivo.is_some()));
    let duracion = fuente
        .pistas
        .iter()
        .map(|p| p.duracion_muestras)
        .max()
        .unwrap_or(0);
    let alto = video.and_then(|p| p.params.height).unwrap_or(0) as usize;
    let color = video
        .and_then(|p| p.color)
        .unwrap_or_else(|| ColorAutoridad::inferida(alto));
    Ok(InfoCamara {
        contenedor: fuente.contenedor,
        codec_video: video.map(|p| {
            if p.params.codec == CodecId::Unknown {
                p.motivo
                    .clone()
                    .unwrap_or_else(|| "desconocido".to_string())
            } else {
                format!("{:?}", p.params.codec)
            }
        }),
        ancho: video.and_then(|p| p.params.width).map(|w| w as usize),
        alto: video.and_then(|p| p.params.height).map(|h| h as usize),
        cuadros: video.map(|p| p.muestras.len()).unwrap_or(0),
        // Span PTS de la pista (último−primero+duración): inmune al
        // priming/edit-list que infla la duración del contenedor.
        fps_num: video.and_then(|p| {
            (!p.muestras.is_empty()).then(|| p.muestras.len() as u64 * SR)
        }),
        fps_den: video.and_then(|p| {
            let primera = p.muestras.iter().map(|m| m.pts).min()?;
            let ultima = p.muestras.iter().max_by_key(|m| m.pts)?;
            u64::try_from(ultima.pts - primera).ok()
                .map(|span| span + ultima.dur)
                .filter(|span| *span > 0)
        }),
        duracion_muestras: duracion,
        tiene_audio: audio.is_some(),
        codec_audio: audio.map(|p| {
            if p.params.codec == CodecId::Unknown {
                p.motivo
                    .clone()
                    .unwrap_or_else(|| "desconocido".to_string())
            } else {
                format!("{:?}", p.params.codec)
            }
        }),
        detalle_video: video.and_then(|p| {
            sabor_prores(p.params.tag)
                .or_else(|| {
                    (p.params.codec == CodecId::ProRes)
                        .then(|| sabor_prores_moov(path))
                        .flatten()
                })
                .map(str::to_string)
                .or_else(|| {
                    (p.params.codec == CodecId::Unknown)
                        .then(|| p.motivo.clone())
                        .flatten()
                })
        }),
        detalle_audio: audio.and_then(|p| {
            frontera_audio(p).map(str::to_string).or_else(|| {
                (p.params.codec == CodecId::Unknown)
                    .then(|| p.motivo.clone())
                    .flatten()
            })
        }),
        color: color.descripcion(),
        color_autoridad: color,
        hdr: color.senal_hdr().map(str::to_owned),
        vfr: video.is_some_and(es_vfr),
        tiene_alfa: video.is_some_and(|p| {
            sabor_prores(p.params.tag)
                .or_else(|| {
                    (p.params.codec == CodecId::ProRes)
                        .then(|| sabor_prores_moov(path))
                        .flatten()
                })
                .is_some_and(|sabor| sabor.contains("4444"))
        }),
    })
}

pub fn capacidad(op: super::motor::Operacion, path: &Path) -> std::result::Result<String, String> {
    use super::motor::Operacion::*;
    let (_file, fuente) = abrir(path)?;
    let video = fuente.pistas.iter().find(|p| p.es_video);
    let audio = fuente
        .pistas
        .iter()
        .find(|p| !p.es_video && (p.params.codec.is_audio() || p.motivo.is_some()));
    let duracion = fuente
        .pistas
        .iter()
        .map(|p| p.duracion_muestras)
        .max()
        .unwrap_or(0);
    let larga = duracion > MAX_SEGUNDOS * SR;
    match op {
        Probe => Ok(format!(
            "material de cámara {}: {} pista(s) legibles por el motor propio",
            fuente.contenedor.to_uppercase(),
            fuente.pistas.len()
        )),
        Gris5 | ProxyPreview | VideoRgb => match video {
            // En tabla pero variante no soportada (p. ej. FFV1
            // Golomb-Rice): abstención con motivo, no promesa falsa.
            Some(p) if pista_video_medida(p) && !larga => {
                match DecodificadorVideo::nuevo(p) {
                    Ok(_) => Ok(format!(
                        "material de cámara {} {}×{}: se decodifica en el motor propio, sin proveedor externo{}",
                        fuente.contenedor.to_uppercase(),
                        p.params.width.unwrap_or(0),
                        p.params.height.unwrap_or(0),
                        if es_dv(p) {
                            " (DV 25/50 Mb/s IEC 61834/SMPTE 314M; DVCPRO HD abstiene)".into()
                        } else if p.params.codec == CodecId::Ffv1 {
                            match super::ffv1::DecodificadorFfv1::nuevo(
                                p.params.width.unwrap_or(0),
                                p.params.height.unwrap_or(0),
                                &p.params.extradata,
                            ) {
                                Ok(d) => format!(" ({}; decodificador propio RFC 9043)", d.descripcion),
                                Err(_) => String::new(),
                            }
                        } else {
                            match sabor_prores(p.params.tag).or_else(|| sabor_prores_moov(path)) {
                                Some(sabor) if sabor.contains("4444") => format!(
                                    " ({sabor}; alfa preservado en la ruta RGBA/alfa,                                      proyección canónica YUV420 opaca declarada)"
                                ),
                                Some(sabor) => format!(" ({sabor})"),
                                None => String::new(),
                            }
                        }
                    )),
                    Err(e) => Err(format!(
                        "códec de vídeo {:?} en variante fuera de la tabla medida: {e}",
                        p.params.codec
                    )),
                }
            }
            Some(_p) if larga => Err(format!(
                "material de cámara de más de {MAX_SEGUNDOS} s: el análisis nativo se abstiene por presupuesto declarado"
            )),
            Some(p) => Err({
                let nombre = p
                    .motivo
                    .clone()
                    .unwrap_or_else(|| format!("{:?}", p.params.codec));
                match razon_frontera(&nombre) {
                    Some(razon) => format!(
                        "abstención de frontera: {nombre} fuera de la tabla medida; {razon}"
                    ),
                    None => format!(
                        "códec de vídeo {nombre} fuera de la tabla medida del motor propio"
                    ),
                }
            }),
            None => Err("el material no lleva pista de imagen".into()),
        },
        AudioMono48 | AudioEstereo48 => match audio {
            Some(p) if frontera_audio(p).is_some() => Err(format!(
                "abstención de frontera: {} fuera de la tabla medida; {}",
                frontera_audio(p).unwrap(),
                razon_frontera(frontera_audio(p).unwrap()).unwrap()
            )),
            Some(p) if audio_medida(p.params.codec) && !larga => Ok(format!(
                "audio de cámara {}: se decodifica en el motor propio, sin proveedor externo{}",
                p.params.codec.name(),
                match p.params.channels {
                    Some(c) if c > 2 => format!(
                        " ({c} canales: downmix ITU declarado a estéreo, LFE fuera)"
                    ),
                    _ => String::new(),
                }
            )),
            Some(_p) if larga => Err(format!(
                "material de más de {MAX_SEGUNDOS} s: el audio nativo se abstiene por presupuesto declarado"
            )),
            Some(p) => Err({
                let nombre = p
                    .motivo
                    .clone()
                    .unwrap_or_else(|| format!("{:?}", p.params.codec));
                match razon_frontera(&nombre) {
                    Some(razon) => format!(
                        "abstención de frontera: {nombre} fuera de la tabla medida; {razon}"
                    ),
                    None => format!(
                        "códec de audio {nombre} fuera de la tabla medida del motor propio"
                    ),
                }
            }),
            None => Err("el material no lleva pista de sonido".into()),
        },
    }
}

fn muestra8(plane: &Plane, x: usize, y: usize) -> u8 {
    let (x, y) = (
        x.min(plane.width() as usize - 1),
        y.min(plane.height() as usize - 1),
    );
    if let Some(row) = plane.row_u8(y as u32) {
        row[x]
    } else if let Some(row) = plane.row_u16(y as u32) {
        let bits = u32::from(plane.bit_depth());
        let v = u32::from(row[x]);
        if bits > 8 {
            (v >> (bits - 8)) as u8
        } else {
            v as u8
        }
    } else {
        0
    }
}

/// Decodifica desde la muestra `desde` (seek: el llamador elige una
/// sync) entregando (índice de presentación, pts_muestras, cuadro).
/// Lee cada muestra con seek; memoria O(muestra + cuadro).
fn decodificar_desde(
    path: &Path,
    desde: usize,
    sink: &mut dyn FnMut(usize, i64, &VideoFrame) -> Result<()>,
) -> Result<usize> {
    let (file, fuente) =
        abrir(path).map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
    let pista = fuente
        .pistas
        .iter()
        .find(|p| pista_video_medida(p))
        .ok_or_else(|| -> Box<dyn std::error::Error + Send + Sync> {
            match fuente.pistas.iter().find(|p| p.es_video) {
                Some(p) => abstencion_pista(p, true).into(),
                None => "el material no lleva pista de imagen".into(),
            }
        })?;
    // PTS de presentación ordenados: el decodificador emite en orden
    // de presentación; se empareja con los PTS ordenados desde `desde`.
    let mut pts_ordenados: Vec<i64> = pista.muestras.iter().map(|m| m.pts).collect();
    pts_ordenados.sort_unstable();
    let mut dec = DecodificadorVideo::nuevo(pista)
        .map_err(|e| format!("decodificador de cámara: {e}"))?;
    // Seek en FFV1 inter / DV: cada cuadro DV es independiente;
    // FFV1 inter conserva estado entrópico, así que si `desde` no
    // es sync se decodifica desde la sync anterior descartando
    // la salida hasta `desde` (nunca estado inventado).
    let arranque = if pista.params.codec == CodecId::Ffv1 && desde > 0 {
        pista
            .muestras
            .iter()
            .take(desde + 1)
            .rposition(|m| m.sync)
            .unwrap_or(0)
    } else {
        desde
    };
    let mut emitidos = 0usize;
    let mut pkt = Vec::new();
    for m in pista.muestras.iter().skip(arranque) {
        leer_muestra(&file, &fuente, pista, m, &mut pkt)?;
        let frames = dec.decodificar(&pkt, m.pts)?;
        for frame in &frames {
            if arranque + emitidos >= desde {
                let pts = pts_ordenados
                    .get(arranque + emitidos)
                    .copied()
                    .unwrap_or(m.pts);
                sink(arranque + emitidos, pts, frame)?;
            }
            emitidos += 1;
        }
    }
    emitidos = emitidos.saturating_sub(desde - arranque);
    let frames = dec.vaciar()?;
    for frame in &frames {
        let pts = pts_ordenados
            .get(desde + emitidos)
            .copied()
            .unwrap_or_else(|| pts_ordenados.last().copied().unwrap_or(0));
        sink(desde + emitidos, pts, frame)?;
        emitidos += 1;
    }
    Ok(emitidos)
}

fn decodificar(
    path: &Path,
    sink: &mut dyn FnMut(usize, &VideoFrame) -> Result<()>,
) -> Result<usize> {
    decodificar_desde(path, 0, &mut |i, _pts, f| sink(i, f))
}

pub fn contar_cuadros_decodificados(path: &Path) -> Result<usize> {
    decodificar(path, &mut |_, _| Ok(()))
}

/// Decodifica en flujo cada cuadro presentado como YUV420 BT.709
/// limitado (la misma proyección del render), en orden de
/// presentación y con su PTS en muestras 48 kHz: la base del QC de
/// señal sobre el archivo comprimido ya producido, no sobre el
/// máster. Memoria O(cuadro).
pub fn decodificar_yuv420(
    path: &Path,
    sink: &mut dyn FnMut(usize, i64, usize, usize, &[u8]) -> Result<()>,
) -> Result<usize> {
    let indice = indice_presentacion(path)
        .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
    let mut lector = LectorCamara::abrir(path)?;
    let (ancho, alto) = (lector.ancho, lector.alto);
    let mut buf = Vec::new();
    for i in 0..indice.entradas.len() {
        let muestra = indice.muestra48k(i).unwrap_or(0).max(0) as u64;
        lector.cuadro_en(muestra, &mut buf)?;
        sink(i, muestra as i64, ancho, alto, &buf)?;
    }
    Ok(indice.entradas.len())
}

/// Geometría de planos del primer cuadro decodificado
/// (ancho, alto, profundidad por plano): sonda de conformidad.
/// El plano alfa, si el cuadro lo trae (ProRes 4444, FFV1 con
/// alfa), va último: no se omite en silencio.
pub fn geometria_planos(path: &Path) -> Result<Vec<(u32, u32, u32)>> {
    let mut geo = Vec::new();
    decodificar(path, &mut |i, frame| {
        if i == 0 {
            geo = frame
                .planes()
                .iter()
                .chain(frame.alpha())
                .map(|p| (p.width(), p.height(), u32::from(p.bit_depth())))
                .collect();
        }
        Ok(())
    })?;
    Ok(geo)
}

/// Plano alfa de un cuadro decodificado: (ancho, alto,
/// profundidad, muestras u16 crudas en orden raster). `None` si
/// el material no trae alfa (opaco de origen, no inventado).
fn alfa_de_cuadro(frame: &VideoFrame) -> Option<(u32, u32, u8, Vec<u16>)> {
    let plano = frame.alpha()?;
    let mut v = Vec::with_capacity((plano.width() * plano.height()) as usize);
    for fila in 0..plano.height() {
        if let Some(row) = plano.row_u8(fila) {
            v.extend(row.iter().map(|&x| u16::from(x)));
        } else if let Some(row) = plano.row_u16(fila) {
            v.extend_from_slice(&row[..plano.width() as usize]);
        }
    }
    Some((plano.width(), plano.height(), plano.bit_depth(), v))
}

/// Alfa del primer cuadro (ProRes 4444/4444 XQ preservado, no
/// proyectado a opaco): sonda y ruta de composición.
pub fn primer_cuadro_alfa(path: &Path) -> Result<Option<(u32, u32, u8, Vec<u16>)>> {
    let mut alfa = None;
    decodificar(path, &mut |i, frame| {
        if i == 0 {
            alfa = alfa_de_cuadro(frame);
        }
        Ok(())
    })?;
    Ok(alfa)
}

/// Índice de presentación VFR journalable: PTS y duración en
/// ticks de origen con su base racional (segundos por tick =
/// `base_num/base_den`), en orden de presentación. Se serializa
/// tal cual al journal; no pasa por float ni por fps medio, y la
/// conversión a muestras 48 kHz es suelo exacto por entrada.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndicePresentacion {
    pub version: u32,
    pub contenedor: String,
    pub base_num: u64,
    pub base_den: u64,
    /// (pts_ticks, dur_ticks, sync) en orden de presentación.
    pub entradas: Vec<(i64, u64, bool)>,
}

impl IndicePresentacion {
    pub fn validar(&self) -> std::result::Result<(), String> {
        if self.version != 1 || self.base_num == 0 || self.base_den == 0 {
            return Err("índice de presentación: versión o base inválida".into());
        }
        if self.entradas.is_empty() {
            return Err("índice de presentación: sin entradas".into());
        }
        if self.entradas.windows(2).any(|w| w[0].0 >= w[1].0) {
            return Err(
                "índice de presentación: PTS no estrictamente crecientes;                  abstención en vez de reordenar en silencio"
                    .into(),
            );
        }
        Ok(())
    }
    /// true si los intervalos no son uniformes (>25% entre el
    /// menor y el mayor, misma regla que `es_vfr`).
    pub fn es_vfr(&self) -> bool {
        let deltas: Vec<i64> = self
            .entradas
            .windows(2)
            .map(|w| w[1].0 - w[0].0)
            .filter(|d| *d > 0)
            .collect();
        if deltas.len() < 3 {
            return false;
        }
        let (min, max) = (*deltas.iter().min().unwrap(), *deltas.iter().max().unwrap());
        max * 4 > min * 5
    }
    /// Muestra 48 kHz (suelo exacto) del PTS de la entrada `i`,
    /// relativa al primer PTS presentado.
    pub fn muestra48k(&self, i: usize) -> Option<i64> {
        let origen = self.entradas.first()?.0;
        let pts = self.entradas.get(i)?.0;
        Some(a_muestras(pts - origen, self.base_num, self.base_den))
    }
    /// Ordinal del cuadro que cubre el instante racional
    /// `seg_num/seg_den` segundos desde el primer PTS, por
    /// comparación cruzada entera (sin float).
    pub fn ordinal_en(&self, seg_num: i64, seg_den: u64) -> Option<usize> {
        self.validar().ok()?;
        if seg_den == 0 {
            return None;
        }
        let origen = i128::from(self.entradas[0].0);
        // (pts-origen)*base_num/base_den <= seg_num/seg_den
        let cubre = |pts: i64| {
            (i128::from(pts) - origen) * i128::from(self.base_num) * i128::from(seg_den)
                <= i128::from(seg_num) * i128::from(self.base_den)
        };
        Some(
            self.entradas
                .partition_point(|e| cubre(e.0))
                .saturating_sub(1),
        )
    }
}

/// Índice racional de la pista de vídeo del material, para
/// journalarlo junto al asset: la presentación VFR se reproduce
/// desde estos ticks, no desde un fps supuesto.
pub fn indice_presentacion(path: &Path) -> std::result::Result<IndicePresentacion, String> {
    let (_file, fuente) = abrir(path)?;
    let pista = fuente
        .pistas
        .iter()
        .find(|p| p.es_video)
        .ok_or("el material no lleva pista de imagen")?;
    let mut entradas: Vec<(i64, u64, bool)> = pista
        .muestras
        .iter()
        .map(|m| (m.pts_ticks, m.dur_ticks, m.sync))
        .collect();
    entradas.sort_by_key(|e| e.0);
    let indice = IndicePresentacion {
        version: 1,
        contenedor: fuente.contenedor.to_string(),
        base_num: pista.base.0,
        base_den: pista.base.1,
        entradas,
    };
    indice.validar()?;
    Ok(indice)
}

/// Planos del primer cuadro como muestras u16 (8-bit expandido
/// ×257 no: valor crudo): sonda de conformidad contra referencia.
pub fn primer_cuadro_planos(path: &Path) -> Result<Vec<Vec<u16>>> {
    let mut planos = Vec::new();
    decodificar(path, &mut |i, frame| {
        if i == 0 {
            planos = frame
                .planes()
                .iter()
                .chain(frame.alpha())
                .map(|p| {
                    let mut v = Vec::with_capacity((p.width() * p.height()) as usize);
                    for fila in 0..p.height() {
                        if let Some(row) = p.row_u8(fila) {
                            v.extend(row.iter().map(|&x| u16::from(x)));
                        } else if let Some(row) = p.row_u16(fila) {
                            v.extend_from_slice(row);
                        }
                    }
                    v
                })
                .collect();
        }
        Ok(())
    })?;
    Ok(planos)
}

/// Hash FNV-1a 64 por cuadro decodificado (geometría, profundidad
/// y muestras de cada plano en orden, alfa incluido si lo hay):
/// la sonda de conformidad con
/// la que se mide la tabla contra la referencia FFmpeg sin
/// materializar cuadros. No es identidad de archivo ni de journal.
pub fn hash_cuadros_decodificados(path: &Path) -> Result<Vec<u64>> {
    let mut hashes = Vec::new();
    decodificar(path, &mut |_, frame| {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mezcla = |b: u8| {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for v in [frame.width(), frame.height()] {
            for b in v.to_le_bytes() {
                mezcla(b);
            }
        }
        for plano in frame.planes().iter().chain(frame.alpha()) {
            for v in [plano.width(), plano.height(), u32::from(plano.bit_depth())] {
                for b in v.to_le_bytes() {
                    mezcla(b);
                }
            }
            for fila in 0..plano.height() {
                if let Some(row) = plano.row_u8(fila) {
                    for &b in row {
                        mezcla(b);
                    }
                } else if let Some(row) = plano.row_u16(fila) {
                    for &v in row {
                        for b in v.to_le_bytes() {
                            mezcla(b);
                        }
                    }
                }
            }
        }
        hashes.push(h);
        Ok(())
    })?;
    Ok(hashes)
}

/// Extrae un cuadro como YUV420 8-bit BT.709 rango limitado (el
/// perfil canónico del editor): planos directos si la fuente ya es
/// 709 limitado; si no, conversión por RGB con la autoridad de
/// color declarada/inferida (601/2020 SDR, rango completo), croma
/// promediado 2×2 al bajar. HDR no entra aquí: el llamador se
/// abstiene antes (la entrega SDR no lo reinterpreta).
fn extraer_yuv420(frame: &VideoFrame, color: ColorAutoridad, buf: &mut Vec<u8>) {
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let planes = frame.planes();
    buf.clear();
    buf.resize(w * h * 3 / 2, 128);
    if frame.family() == ColorFamily::Gray {
        // Mono (p. ej. FFV1 gray): luma al rango limitado
        // canónico y croma neutro (buf ya nace en 128).
        let y = &planes[0];
        for fila in 0..h {
            for col in 0..w {
                let v = muestra8(y, col, fila);
                buf[fila * w + col] = if color.rango_completo {
                    (16. + 219. * f32::from(v) / 255.).round() as u8
                } else {
                    v
                };
            }
        }
        return;
    }
    if color.matriz == 1
        && !color.rango_completo
        && frame.family() == ColorFamily::YCbCr
        && planes.len() >= 3
    {
        let (y, u, v) = (&planes[0], &planes[1], &planes[2]);
        for fila in 0..h {
            for col in 0..w {
                buf[fila * w + col] = muestra8(y, col, fila);
            }
        }
        for i in 0..2 {
            let plano = if i == 0 { u } else { v };
            let base = w * h + i * w * h / 4;
            for fila in 0..h / 2 {
                for col in 0..w / 2 {
                    buf[base + fila * (w / 2) + col] = muestra8(
                        plano,
                        col * plano.width() as usize / (w / 2).max(1),
                        fila * plano.height() as usize / (h / 2).max(1),
                    );
                }
            }
        }
        return;
    }
    // Conversión por RGB: Y por píxel, Cb/Cr promediados 2×2.
    // Familia RGB (p. ej. FFV1 RCT): los planos ya son R,G,B en
    // rango completo; YCbCr pasa por la autoridad de color.
    let (y, u, v) = (&planes[0], &planes[1], &planes[2]);
    let es_rgb = frame.family() == ColorFamily::Rgb;
    let rgb_en = |col: usize, fila: usize| {
        if es_rgb {
            (
                muestra8(y, col, fila),
                muestra8(u, col, fila),
                muestra8(v, col, fila),
            )
        } else {
            color.a_rgb(
                muestra8(y, col, fila),
                muestra8(
                    u,
                    col * u.width() as usize / w.max(1),
                    fila * u.height() as usize / h.max(1),
                ),
                muestra8(
                    v,
                    col * v.width() as usize / w.max(1),
                    fila * v.height() as usize / h.max(1),
                ),
            )
        }
    };
    let yuv709 = |(r, g, b): (u8, u8, u8)| {
        let (r, g, b) = (r as f32 / 255., g as f32 / 255., b as f32 / 255.);
        let yy = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        (
            (16. + 219. * yy).round().clamp(16., 235.) as u8,
            (128. + 224. * (b - yy) / 1.8556).round().clamp(16., 240.) as u8,
            (128. + 224. * (r - yy) / 1.5748).round().clamp(16., 240.) as u8,
        )
    };
    for fila in 0..h {
        for col in 0..w {
            buf[fila * w + col] = yuv709(rgb_en(col, fila)).0;
        }
    }
    for fila in 0..h / 2 {
        for col in 0..w / 2 {
            let mut suma = [0u32; 2];
            for (dc, df) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (_, cb, cr) = yuv709(rgb_en(col * 2 + dc, fila * 2 + df));
                suma[0] += cb as u32;
                suma[1] += cr as u32;
            }
            buf[w * h + fila * (w / 2) + col] = (suma[0] / 4) as u8;
            buf[w * h + w * h / 4 + fila * (w / 2) + col] = (suma[1] / 4) as u8;
        }
    }
}

/// Lector secuencial de material de cámara para la entrega: el
/// cuadro que cubre cada instante (muestras 48 kHz) como YUV420
/// BT.709 limitado, decodificando en orden de presentación con
/// memoria O(cuadro + GOP en vuelo). Retroceder antes del cuadro
/// actual reinicia desde la sync anterior (seek declarado, como
/// `muestrear`); avanzar es el camino del render.
/// Cuadro decodificado en vuelo: PTS 48 kHz, proyección YUV420
/// opaca y plano alfa preservado si el material lo trae.
type CuadroPendiente = (i64, Vec<u8>, Option<(u8, Vec<u16>)>);

pub struct LectorCamara {
    file: std::fs::File,
    fuente: Fuente,
    pista: usize,
    color: ColorAutoridad,
    pub ancho: usize,
    pub alto: usize,
    pub duracion_muestras: u64,
    /// Primer PTS presentado (muestras 48 kHz): la duración
    /// presentada es duracion_muestras - inicio_muestras.
    pub inicio_muestras: u64,
    pub cuadros: usize,
    pts_ordenados: Vec<i64>,
    dec: DecodificadorVideo,
    siguiente_paquete: usize,
    emitidos: usize,
    pendientes: std::collections::VecDeque<CuadroPendiente>,
    actual: Option<CuadroPendiente>,
    fin: bool,
}

impl LectorCamara {
    pub fn abrir(path: &Path) -> Result<Self> {
        let info = inspeccionar(path)
            .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
        if let Some(hdr) = &info.hdr {
            return Err(format!(
                "abstención de motor: material {hdr}; la entrega SDR no lo reinterpreta sin tone mapping declarado"
            )
            .into());
        }
        let (file, fuente) =
            abrir(path).map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
        let pista = fuente
            .pistas
            .iter()
            .position(|p| pista_video_medida(p))
            .ok_or_else(|| -> Box<dyn std::error::Error + Send + Sync> {
                match fuente.pistas.iter().find(|p| p.es_video) {
                    Some(p) => abstencion_pista(p, true).into(),
                    None => "el material no lleva pista de imagen".into(),
                }
            })?;
        let p = &fuente.pistas[pista];
        let (ancho, alto) = (
            p.params.width.unwrap_or(0) as usize,
            p.params.height.unwrap_or(0) as usize,
        );
        if ancho < 2 || alto < 2 || ancho % 2 != 0 || alto % 2 != 0 {
            return Err("geometría de cámara fuera del perfil de entrega".into());
        }
        let color = p.color.unwrap_or_else(|| ColorAutoridad::inferida(alto));
        let mut pts_ordenados: Vec<i64> = p.muestras.iter().map(|m| m.pts).collect();
        pts_ordenados.sort_unstable();
        let dec = DecodificadorVideo::nuevo(p)
            .map_err(|e| format!("decodificador de cámara: {e}"))?;
        Ok(Self {
            file,
            duracion_muestras: p.duracion_muestras,
            inicio_muestras: pts_ordenados.first().copied().unwrap_or(0).max(0) as u64,
            cuadros: p.muestras.len(),
            fuente,
            pista,
            color,
            ancho,
            alto,
            pts_ordenados,
            dec,
            siguiente_paquete: 0,
            emitidos: 0,
            pendientes: std::collections::VecDeque::new(),
            actual: None,
            fin: false,
        })
    }

    fn reiniciar(&mut self, desde_paquete: usize) -> Result<()> {
        let p = &self.fuente.pistas[self.pista];
        self.dec = DecodificadorVideo::nuevo(p)
            .map_err(|e| format!("decodificador de cámara: {e}"))?;
        self.siguiente_paquete = desde_paquete;
        self.emitidos = desde_paquete;
        self.pendientes.clear();
        self.actual = None;
        self.fin = false;
        Ok(())
    }

    /// Decodifica hasta tener un cuadro pendiente o llegar al fin.
    fn avanzar(&mut self) -> Result<()> {
        let mut pkt = Vec::new();
        while self.pendientes.is_empty() && !self.fin {
            let p = &self.fuente.pistas[self.pista];
            if self.siguiente_paquete >= p.muestras.len() {
                let frames = self.dec.vaciar()?;
                for frame in &frames {
                    let pts = self
                        .pts_ordenados
                        .get(self.emitidos)
                        .copied()
                        .unwrap_or_else(|| self.pts_ordenados.last().copied().unwrap_or(0));
                    let mut buf = Vec::new();
                    extraer_yuv420(frame, self.color, &mut buf);
                    let alfa = alfa_de_cuadro(frame).map(|(_, _, bits, v)| (bits, v));
                    self.pendientes.push_back((pts, buf, alfa));
                    self.emitidos += 1;
                }
                self.fin = true;
                break;
            }
            let m = &p.muestras[self.siguiente_paquete];
            let pts_paquete = m.pts;
            leer_muestra(&self.file, &self.fuente, p, m, &mut pkt)?;
            self.siguiente_paquete += 1;
            let frames = self.dec.decodificar(&pkt, pts_paquete)?;
            for frame in &frames {
                let pts = self
                    .pts_ordenados
                    .get(self.emitidos)
                    .copied()
                    .unwrap_or(pts_paquete);
                let mut buf = Vec::new();
                extraer_yuv420(frame, self.color, &mut buf);
                let alfa = alfa_de_cuadro(frame).map(|(_, _, bits, v)| (bits, v));
                self.pendientes.push_back((pts, buf, alfa));
                self.emitidos += 1;
            }
        }
        Ok(())
    }

    /// Cuadro que cubre `muestra` (el último con PTS ≤ muestra; si
    /// precede al primero, el primero; tras el último, el último).
    pub fn cuadro_en(&mut self, muestra: u64, buf: &mut Vec<u8>) -> Result<()> {
        let objetivo = muestra as i64;
        if let Some((pts, _, _)) = &self.actual
            && objetivo < *pts
        {
            // Retroceso: seek a la sync anterior al objetivo.
            let indice = self
                .pts_ordenados
                .partition_point(|p| *p <= objetivo)
                .saturating_sub(1);
            let p = &self.fuente.pistas[self.pista];
            let desde = p
                .muestras
                .iter()
                .take(indice + 1)
                .rposition(|m| m.sync)
                .unwrap_or(0);
            self.reiniciar(desde)?;
        }
        loop {
            self.avanzar()?;
            match self.pendientes.front() {
                Some((pts, _, _)) if *pts <= objetivo || self.actual.is_none() => {
                    self.actual = self.pendientes.pop_front();
                }
                _ => break,
            }
        }
        let (_, cuadro, _) = self
            .actual
            .as_ref()
            .ok_or("sin cuadros decodificables en el material de cámara")?;
        buf.clone_from(cuadro);
        Ok(())
    }

    /// Como `cuadro_en`, entregando además el plano alfa
    /// preservado (profundidad y muestras crudas) o `None` si el
    /// material es opaco de origen. La composición con alfa usa
    /// esta ruta; `cuadro_en` es la proyección opaca declarada.
    pub fn cuadro_con_alfa_en(
        &mut self,
        muestra: u64,
        buf: &mut Vec<u8>,
        alfa: &mut Option<(u8, Vec<u16>)>,
    ) -> Result<()> {
        self.cuadro_en(muestra, buf)?;
        *alfa = self.actual.as_ref().and_then(|(_, _, a)| a.clone());
        Ok(())
    }
}

/// Prueba de muestra decodificada con el motor propio (la que la
/// importación exige antes de registrar): primer cuadro de vídeo
/// decodificado y, si hay audio en la tabla medida, primer paquete
/// de audio decodificado. Sin FFmpeg.
pub fn probar_muestra(path: &Path) -> Result<()> {
    let mut lector = LectorCamara::abrir(path)?;
    let mut buf = Vec::new();
    lector.cuadro_en(0, &mut buf)?;
    if buf.len() != lector.ancho * lector.alto * 3 / 2 {
        return Err("muestra de vídeo decodificada con geometría inesperada".into());
    }
    let (file, fuente) =
        abrir(path).map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
    if let Some(pista) = fuente
        .pistas
        .iter()
        .find(|p| !p.es_video && audio_medida(p.params.codec))
    {
        let mut lookahead: Vec<Vec<u8>> = Vec::new();
        let mut paquete = Vec::new();
        for m in pista.muestras.iter().take(craft_audio::LOOKAHEAD_PACKETS) {
            leer_muestra(&file, &fuente, pista, m, &mut paquete)?;
            lookahead.push(paquete.clone());
        }
        let refs: Vec<&[u8]> = lookahead.iter().map(Vec::as_slice).collect();
        let mut dec = craft_audio::TrackDecoder::new(&pista.params, &refs)
            .map_err(|e| format!("audio de cámara: {e:?}"))?;
        let primero = pista
            .muestras
            .first()
            .ok_or("pista de audio sin paquetes")?;
        leer_muestra(&file, &fuente, pista, primero, &mut paquete)?;
        dec.decode(&paquete)
            .map_err(|e| format!("audio de cámara: {e:?}"))?;
    }
    Ok(())
}

/// Luminancia PQ medida sobre lo decodificado, sin truncar a
/// 8-bit: (MaxCLL, MaxFALL) en cd/m² desde el plano Y 10-bit
/// rango limitado (código 64..=940 → PQ normalizado → EOTF
/// ST 2084). Es la medición propia que el QC HDR contrasta
/// contra la metadata declarada en el archivo producido.
pub fn luminancia_pq_medida(path: &Path) -> Result<(f64, f64)> {
    let (mut maxcll, mut maxfall) = (0.0f64, 0.0f64);
    decodificar(path, &mut |_, frame| {
        let y = &frame.planes()[0];
        let (w, h) = (y.width() as usize, y.height() as usize);
        let mut suma = 0.0f64;
        for fila in 0..h {
            if let Some(row) = y.row_u16(fila as u32) {
                for &v in &row[..w.min(row.len())] {
                    let nits = pq_nits(f64::from(v));
                    suma += nits;
                    if nits > maxcll {
                        maxcll = nits;
                    }
                }
            }
        }
        let media = suma / (w * h).max(1) as f64;
        if media > maxfall {
            maxfall = media;
        }
        Ok(())
    })?;
    Ok((maxcll, maxfall))
}

/// Código Y 10-bit limitado → nits por EOTF PQ (ST 2084).
pub fn pq_nits(codigo10: f64) -> f64 {
    let e = ((codigo10 - 64.0) / 876.0).clamp(0.0, 1.0);
    let (m1, m2) = (2610.0 / 16384.0, 2523.0 / 4096.0 * 128.0);
    let (c1, c2, c3) = (
        3424.0 / 4096.0,
        2413.0 / 4096.0 * 32.0,
        2392.0 / 4096.0 * 32.0,
    );
    let ep = e.powf(1.0 / m2);
    let num = (ep - c1).max(0.0);
    let den = c2 - c3 * ep;
    if den <= 0.0 {
        return 10_000.0;
    }
    10_000.0 * (num / den).powf(1.0 / m1)
}

/// Nits → código Y 10-bit limitado PQ (inversa de `pq_nits`).
pub fn pq_codigo10(nits: f64) -> u16 {
    let y = (nits / 10_000.0).clamp(0.0, 1.0);
    let (m1, m2) = (2610.0 / 16384.0, 2523.0 / 4096.0 * 128.0);
    let (c1, c2, c3) = (
        3424.0 / 4096.0,
        2413.0 / 4096.0 * 32.0,
        2392.0 / 4096.0 * 32.0,
    );
    let ym = y.powf(m1);
    let e = ((c1 + c2 * ym) / (1.0 + c3 * ym)).powf(m2);
    (64.0 + 876.0 * e).round().clamp(64.0, 940.0) as u16
}

/// Instantes de muestreo (muestras 48 kHz) para `fps` salidas.
fn instantes(duracion_muestras: u64, fps: u64) -> Vec<i64> {
    let salidas = ((duracion_muestras as u128 * fps as u128) / u128::from(SR)).max(1) as usize;
    (0..salidas)
        .map(|i| (i as u128 * u128::from(SR) / fps as u128) as i64)
        .collect()
}

/// Recoge los cuadros que cubren cada instante (VFR correcto: el
/// último cuadro con PTS ≤ instante; si el instante precede al
/// primero, el primero). Seek: arranca en la sync anterior al
/// primer instante cuando eso ahorra decodificar más de un GOP.
fn muestrear<T: Clone>(
    path: &Path,
    instantes: &[i64],
    mut extraer: impl FnMut(&VideoFrame) -> T,
) -> Result<Vec<T>> {
    let (_file, fuente) =
        abrir(path).map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
    let pista = fuente
        .pistas
        .iter()
        .find(|p| pista_video_medida(p))
        .ok_or_else(|| -> Box<dyn std::error::Error + Send + Sync> {
            match fuente.pistas.iter().find(|p| p.es_video) {
                Some(p) => abstencion_pista(p, true).into(),
                None => "el material no lleva pista de imagen".into(),
            }
        })?;
    // Índice de presentación objetivo por instante.
    let mut pts_ordenados: Vec<i64> = pista.muestras.iter().map(|m| m.pts).collect();
    pts_ordenados.sort_unstable();
    let objetivos: Vec<usize> = instantes
        .iter()
        .map(|t| pts_ordenados.partition_point(|p| p <= t).saturating_sub(1))
        .collect();
    // Seek: sync en orden de decodificación anterior o igual al
    // primer objetivo (aproximación segura: nunca salta un cuadro
    // necesario porque se decodifica desde ahí en adelante).
    let primer = objetivos.first().copied().unwrap_or(0);
    let desde = if primer > 0 {
        pista
            .muestras
            .iter()
            .take(primer + 1)
            .rposition(|m| m.sync)
            .unwrap_or(0)
    } else {
        0
    };
    let mut salida: Vec<Option<std::rc::Rc<T>>> = Vec::new();
    salida.resize_with(instantes.len(), || None);
    let mut ultimo: Option<std::rc::Rc<T>> = None;
    let mut siguiente = 0usize;
    // Los objetivos anteriores a `desde` en presentación se sirven
    // con el primer cuadro decodificado (seek aproximado declarado
    // solo cuando el GOP cruza el instante; en la práctica desde≤primer).
    decodificar_desde(path, desde, &mut |i, _pts, frame| {
        // Extraer una sola vez por cuadro (fusión: salida y último comparten).
        let valor = std::rc::Rc::new(extraer(frame));
        while siguiente < objetivos.len() && objetivos[siguiente] <= i {
            salida[siguiente] = Some(valor.clone());
            siguiente += 1;
        }
        ultimo = Some(valor);
        Ok(())
    })?;
    for slot in salida.iter_mut() {
        if slot.is_none() {
            *slot = ultimo.clone();
        }
    }
    Ok(salida
        .into_iter()
        .map(|s| (*s.expect("muestreo")).clone())
        .collect())
}

pub fn gris5(path: &Path) -> Result<Vec<u8>> {
    let info =
        inspeccionar(path).map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
    let cuadros = muestrear(path, &instantes(info.duracion_muestras, 5), |frame| {
        let y = &frame.planes()[0];
        let mut out = Vec::with_capacity(96 * 54);
        for row in 0..54usize {
            for col in 0..96usize {
                out.push(muestra8(
                    y,
                    col * frame.width() as usize / 96,
                    row * frame.height() as usize / 54,
                ));
            }
        }
        out
    })?;
    Ok(cuadros.concat())
}

pub fn video_rgb(path: &Path, ancho: usize, alto: usize, fps: u64) -> Result<Vec<u8>> {
    let info =
        inspeccionar(path).map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
    let (_f, fuente) =
        abrir(path).map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
    let color = fuente
        .pistas
        .iter()
        .find(|p| p.es_video)
        .and_then(|p| p.color)
        .unwrap_or_else(|| ColorAutoridad::inferida(info.alto.unwrap_or(0)));
    let cuadros = muestrear(path, &instantes(info.duracion_muestras, fps), |frame| {
        let planes = frame.planes();
        let (y, u, v) = (&planes[0], &planes[1], &planes[2]);
        let mut out = Vec::with_capacity(ancho * alto * 3);
        for row in 0..alto {
            let sy = row * frame.height() as usize / alto;
            for col in 0..ancho {
                let sx = col * frame.width() as usize / ancho;
                let (r, g, b) = color.a_rgb(
                    muestra8(y, sx, sy),
                    muestra8(
                        u,
                        sx * u.width() as usize / frame.width() as usize,
                        sy * u.height() as usize / frame.height() as usize,
                    ),
                    muestra8(
                        v,
                        sx * v.width() as usize / frame.width() as usize,
                        sy * v.height() as usize / frame.height() as usize,
                    ),
                );
                out.extend_from_slice(&[r, g, b]);
            }
        }
        out
    })?;
    Ok(cuadros.concat())
}

/// Como `video_rgb` pero RGBA8 con alfa recto preservado
/// (ProRes 4444: el alfa decodificado escalado a 8 bits; material
/// opaco: 255). Es la ruta de composición; `video_rgb` y el
/// canónico YUV420 son proyecciones opacas declaradas.
pub fn video_rgba(path: &Path, ancho: usize, alto: usize, fps: u64) -> Result<Vec<u8>> {
    let info =
        inspeccionar(path).map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
    let (_f, fuente) =
        abrir(path).map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
    let color = fuente
        .pistas
        .iter()
        .find(|p| p.es_video)
        .and_then(|p| p.color)
        .unwrap_or_else(|| ColorAutoridad::inferida(info.alto.unwrap_or(0)));
    let cuadros = muestrear(path, &instantes(info.duracion_muestras, fps), |frame| {
        let planes = frame.planes();
        let (y, u, v) = (&planes[0], &planes[1], &planes[2]);
        let alfa = frame.alpha();
        let mut out = Vec::with_capacity(ancho * alto * 4);
        for row in 0..alto {
            let sy = row * frame.height() as usize / alto;
            for col in 0..ancho {
                let sx = col * frame.width() as usize / ancho;
                let (r, g, b) = color.a_rgb(
                    muestra8(y, sx, sy),
                    muestra8(
                        u,
                        sx * u.width() as usize / frame.width() as usize,
                        sy * u.height() as usize / frame.height() as usize,
                    ),
                    muestra8(
                        v,
                        sx * v.width() as usize / frame.width() as usize,
                        sy * v.height() as usize / frame.height() as usize,
                    ),
                );
                let a = alfa.map_or(255, |plano| {
                    muestra8(
                        plano,
                        sx * plano.width() as usize / frame.width() as usize,
                        sy * plano.height() as usize / frame.height() as usize,
                    )
                });
                out.extend_from_slice(&[r, g, b, a]);
            }
        }
        out
    })?;
    Ok(cuadros.concat())
}

pub fn proxy_y4m(
    path: &Path,
    ancho: usize,
    alto: usize,
    fps: u32,
    duracion_muestras: u64,
    out: &Path,
) -> Result<()> {
    let info =
        inspeccionar(path).map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() })?;
    let (sw, sh) = (
        info.ancho.ok_or("sin ancho de cámara")?,
        info.alto.ok_or("sin alto de cámara")?,
    );
    let (fw, fh) = if sw * alto > sh * ancho {
        (ancho, (sh * ancho / sw).max(2) & !1)
    } else {
        ((sw * alto / sh).max(2) & !1, alto)
    };
    let frames =
        ((duracion_muestras as u128 * fps as u128).div_ceil(u128::from(SR))).max(1) as usize;
    let inst: Vec<i64> = (0..frames)
        .map(|i| (i as u128 * u128::from(SR) / fps as u128) as i64)
        .collect();
    let cuadros = muestrear(path, &inst, |frame| {
        let planes = frame.planes();
        let (y, u, v) = (&planes[0], &planes[1], &planes[2]);
        let mut luma = vec![16u8; ancho * alto];
        let mut cu = vec![128u8; ancho * alto / 4];
        let mut cv = vec![128u8; ancho * alto / 4];
        for row in 0..fh {
            for col in 0..fw {
                luma[(row + (alto - fh) / 2) * ancho + col + (ancho - fw) / 2] =
                    muestra8(y, col * sw / fw, row * sh / fh);
            }
        }
        for row in 0..fh / 2 {
            for col in 0..fw / 2 {
                let sx = col * u.width() as usize / (fw / 2);
                let sy = row * u.height() as usize / (fh / 2);
                cu[(row + (alto - fh) / 4) * (ancho / 2) + col + (ancho - fw) / 4] =
                    muestra8(u, sx, sy);
                cv[(row + (alto - fh) / 4) * (ancho / 2) + col + (ancho - fw) / 4] =
                    muestra8(v, sx, sy);
            }
        }
        (luma, cu, cv)
    })?;
    let mut escritor = std::io::BufWriter::new(std::fs::File::create(out)?);
    write!(
        escritor,
        "YUV4MPEG2 W{ancho} H{alto} F{fps}:1 Ip A1:1 C420jpeg\n"
    )?;
    for (luma, cu, cv) in &cuadros {
        escritor.write_all(b"FRAME\n")?;
        escritor.write_all(luma)?;
        escritor.write_all(cu)?;
        escritor.write_all(cv)?;
    }
    escritor.flush()?;
    Ok(())
}

/// Canales f32 a la frecuencia del decodificador → 48 kHz.
fn a_48(canales: Vec<Vec<f32>>, sample_rate: u32) -> Result<Vec<Vec<f32>>> {
    if u64::from(sample_rate) == SR || sample_rate == 0 {
        return Ok(canales);
    }
    let n_canales = canales.len().max(1);
    let frames = canales.first().map(|c| c.len()).unwrap_or(0);
    let mut data = Vec::with_capacity(frames * n_canales);
    for i in 0..frames {
        for c in &canales {
            data.push((c[i].clamp(-1.0, 1.0) * 32767.0) as i16);
        }
    }
    let pcm = super::native::Pcm {
        channels: n_canales as u16,
        data,
    };
    let conformado = super::native::resample_a_48000(&pcm, sample_rate);
    let mut canales_out = vec![Vec::new(); n_canales];
    for frame in conformado.data.chunks_exact(n_canales) {
        for (c, &v) in frame.iter().enumerate() {
            canales_out[c].push(v as f32 / 32768.0);
        }
    }
    Ok(canales_out)
}

/// Audio por paquetes de la pista demuxada por `abrir`, con el
/// decodificador de pista de craft-audio. Recorta el priming que el
/// contenedor declara (`salto_muestras`) y el exceso sobre la
/// duración presentada de la pista; sin silencio inicial añadido.
fn audio_paquetes(file: &std::fs::File, fuente: &Fuente, pista: &Pista) -> Result<Vec<Vec<f32>>> {
    let mut lookahead: Vec<Vec<u8>> = Vec::new();
    let mut buf = Vec::new();
    for m in pista.muestras.iter().take(craft_audio::LOOKAHEAD_PACKETS) {
        leer_muestra(file, fuente, pista, m, &mut buf)?;
        lookahead.push(buf.clone());
    }
    let refs: Vec<&[u8]> = lookahead.iter().map(Vec::as_slice).collect();
    let mut dec = craft_audio::TrackDecoder::new(&pista.params, &refs)
        .map_err(|e| format!("audio de cámara: {e:?}"))?;
    let rate = dec.sample_rate();
    let mut canales: Vec<Vec<f32>> = Vec::new();
    for m in &pista.muestras {
        leer_muestra(file, fuente, pista, m, &mut buf)?;
        let bloque = match dec.decode(&buf) {
            Ok(b) => b,
            // Paquete dañado: concealment de su longitud, el tiempo se conserva.
            Err(_) => dec
                .conceal(Some(&buf))
                .map_err(|e| format!("audio de cámara: {e:?}"))?,
        };
        if canales.is_empty() {
            canales = vec![Vec::new(); bloque.channels.len()];
        }
        if bloque.channels.len() == canales.len() {
            for (dst, src) in canales.iter_mut().zip(bloque.channels) {
                dst.extend(src);
            }
        } else {
            let n = bloque.frames();
            for dst in &mut canales {
                dst.resize(dst.len() + n, 0.0);
            }
        }
    }
    // Recorte a la presentación: salto inicial y duración de pista,
    // convertidos de muestras 48 kHz a la frecuencia del decodificador.
    let a_rate = |m48: u64| (u128::from(m48) * u128::from(rate) / u128::from(SR)) as usize;
    let salto = a_rate(pista.salto_muestras);
    let primer_pts = pista
        .muestras
        .first()
        .map(|m| m.pts.max(0) as u64)
        .unwrap_or(0);
    let presentado = pista.duracion_muestras.saturating_sub(primer_pts);
    // En Matroska/WebM un SimpleBlock sin BlockDuration ni DefaultDuration
    // tiene duración desconocida. Su PTS marca el inicio, nunca el fin:
    // recortar ahí pierde todo el último bloque de FLAC o Vorbis.
    let fin_desconocido = matches!(fuente.contenedor, "mkv" | "webm")
        && matches!(pista.params.codec, CodecId::Flac | CodecId::Vorbis)
        && pista.muestras.last().is_some_and(|m| m.dur == 0);
    let limite = salto.saturating_add(a_rate(presentado));
    for c in &mut canales {
        if salto > 0 {
            c.drain(..salto.min(c.len()));
        }
        // Solo se recorta el exceso de cuantización de trama final
        // (una trama), nunca audio presentado de verdad.
        let exceso_max = a_rate(4096);
        if !fin_desconocido && presentado > 0
            && c.len() > limite.saturating_sub(salto)
            && c.len() - (limite - salto) <= exceso_max
        {
            c.truncate(limite - salto);
        }
    }
    a_48(canales, rate)
}

/// Audio de cámara → canales f32 a 48 kHz. El formato se elige por
/// contenido, nunca por extensión: `abrir` demuxa por magic y la
/// ruta de archivo de craft-audio recibe `ext_hint = None` (sniff).
/// MP4/MOV/MKV/WebM/Ogg usan esa ruta (aplica priming/pre-skip y
/// recorte exactos), salvo FLAC y Vorbis-en-Matroska, que craft-audio
/// deja a symphonia — fuera por licencia — y aquí van por paquetes.
/// AVI/MPEG-TS/PS/MXF van siempre por paquetes de `abrir`.
/// Excepción declarada de memoria: la ruta de archivo toma slice
/// (archivo entero); la de paquetes lee por rangos.
pub fn audio48(path: &Path) -> Result<Vec<Vec<f32>>> {
    if let Ok((file, fuente)) = abrir(path) {
        if let Some(pista) = fuente
            .pistas
            .iter()
            .find(|p| !p.es_video && frontera_audio(p).is_some())
        {
            let nombre = frontera_audio(pista).unwrap();
            return Err(format!(
                "abstención de frontera: {nombre} fuera de la tabla medida; {}",
                razon_frontera(nombre).unwrap()
            )
            .into());
        }
        let pista = fuente
            .pistas
            .iter()
            .find(|p| !p.es_video && audio_medida(p.params.codec));
        if pista.is_none()
            && let Some(fuera) = fuente
                .pistas
                .iter()
                .find(|p| !p.es_video && (p.params.codec.is_audio() || p.motivo.is_some()))
        {
            return Err(abstencion_pista(fuera, false).into());
        }
        if let Some(pista) = pista {
            let por_paquetes = matches!(fuente.contenedor, "avi" | "mpegts" | "mpegps" | "mxf")
                || pista.params.codec == CodecId::Flac
                || (pista.params.codec == CodecId::Vorbis
                    && matches!(fuente.contenedor, "mkv" | "webm"));
            if por_paquetes {
                return audio_paquetes(&file, &fuente, pista);
            }
            let bytes = std::fs::read(path)?;
            let (_info, buf) =
                craft_audio::decode(&bytes, None).map_err(|e| format!("audio de cámara: {e:?}"))?;
            return a_48(buf.channels, buf.sample_rate);
        }
    }
    // Sin contenedor de cámara: audio suelto por sniff de magic.
    let bytes = std::fs::read(path)?;
    if bytes.starts_with(b"fLaC") {
        // FLAC nativo sin symphonia: decodificador propio de craft-audio.
        let dec =
            craft_audio::flac::decode(&bytes).map_err(|e| format!("audio de cámara: {e:?}"))?;
        let bits = dec.info.bits_per_sample.max(1);
        let escala = 1.0f32 / (1u32 << (bits - 1)) as f32;
        let canales: Vec<Vec<f32>> = dec
            .channels
            .iter()
            .map(|c| c.iter().map(|&v| v as f32 * escala).collect())
            .collect();
        return a_48(canales, dec.info.sample_rate);
    }
    let (_info, buf) =
        craft_audio::decode(&bytes, None).map_err(|e| format!("audio de cámara: {e:?}"))?;
    a_48(buf.channels, buf.sample_rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_709_vs_601_difieren_y_rango_manda() {
        let c709 = ColorAutoridad {
            matriz: 1,
            rango_completo: false,
            primarias: None,
            transferencia: None,
            fuente: "t",
        };
        let c601 = ColorAutoridad { matriz: 6, ..c709 };
        // Verde saturado: las matrices dan RGB distinto (antes todo 601).
        assert_ne!(c709.a_rgb(100, 60, 60), c601.a_rgb(100, 60, 60));
        // Gris neutro limitado: 16→0, 235→255 en ambas.
        assert_eq!(c709.a_rgb(16, 128, 128), (0, 0, 0));
        assert_eq!(c709.a_rgb(235, 128, 128), (255, 255, 255));
        let full = ColorAutoridad {
            rango_completo: true,
            ..c709
        };
        assert_eq!(full.a_rgb(0, 128, 128), (0, 0, 0));
        assert_eq!(full.a_rgb(255, 128, 128), (255, 255, 255));
    }

    #[test]
    fn colr_nclx_se_lee() {
        let mut moov = vec![0u8; 64];
        moov[10..14].copy_from_slice(b"colr");
        moov[14..18].copy_from_slice(b"nclx");
        moov[18..20].copy_from_slice(&9u16.to_be_bytes());
        moov[20..22].copy_from_slice(&16u16.to_be_bytes());
        moov[22..24].copy_from_slice(&9u16.to_be_bytes());
        moov[24] = 0x80;
        let c = buscar_colr(&moov).expect("colr");
        assert_eq!(
            (c.matriz, c.rango_completo, c.transferencia),
            (9, true, Some(16))
        );
    }

    #[test]
    fn pts_vfr_y_escalas() {
        // timescale 30000, pts 1000 ticks = 1/30 s = 1600 muestras.
        assert_eq!(a_muestras(1000, 1, 30000), 1600);
        // MXF edit rate 25/1: 25 cuadros = 1 s.
        assert_eq!(a_muestras(25, 1, 25), 48000);
        let pista = Pista::nueva(
            craft_media::CodecParams::new(CodecId::H264),
            [0, 1600, 3200, 8000, 9600]
                .iter()
                .map(|&pts| Muestra::simple(0, 0, pts, 1600, false))
                .collect(),
            true,
            None,
        );
        assert!(es_vfr(&pista));
    }

    fn temporal(nombre: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join("edit-camara-sintetico");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(nombre);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn avi_sintetico_reconocido() {
        use craft_media::avi::{AudioSpec, AviWriter, MuxOptions, StreamSpec, VideoSpec};
        let mut w = AviWriter::new(
            std::io::Cursor::new(Vec::new()),
            vec![
                StreamSpec::Video(VideoSpec::new(*b"MJPG", 320, 240, 25, 1)),
                StreamSpec::Audio(AudioSpec::pcm(48_000, 2, 16)),
            ],
            MuxOptions::default(),
        )
        .unwrap();
        for _ in 0..50 {
            w.write_chunk(0, &[0xFF, 0xD8, 0xFF, 0xD9], true).unwrap();
            w.write_chunk(1, &vec![0u8; 1920 * 4], true).unwrap();
        }
        let bytes = w.finish().unwrap().into_inner();
        let path = temporal("sintetico.avi", &bytes);
        let info = inspeccionar(&path).unwrap();
        assert_eq!(info.contenedor, "avi");
        assert_eq!(info.codec_video.as_deref(), Some("Mjpeg"));
        assert_eq!(info.codec_audio.as_deref(), Some("Pcm"));
        assert_eq!(info.cuadros, 50);
        assert_eq!(info.duracion_muestras, 96_000);
        // PCM por paquetes: 2 s de silencio exactos.
        assert_eq!(audio48(&path).unwrap()[0].len(), 96_000);
    }

    #[test]
    fn mpegts_sintetico_reconocido() {
        use craft_media::mpegts::mux::{Codec, Config, Frame, Muxer, Stream};
        let mut mux = Muxer::new(
            Vec::new(),
            Config::default(),
            &[
                Stream::new(0x100, Codec::H264),
                Stream::new(
                    0x101,
                    Codec::Aac {
                        object_type: 2,
                        sample_rate_index: 3,
                        channels: 2,
                    },
                ),
            ],
        )
        .unwrap();
        // AUD + slice dummy: reconocimiento, no decode.
        let au = [0, 0, 0, 1, 9, 0x10, 0, 0, 0, 1, 0x65, 0x88];
        for i in 0..50i64 {
            mux.write_frame(
                0,
                &Frame {
                    data: &au,
                    pts: 90_000 + i * 3600,
                    dts: None,
                    key: i == 0,
                },
            )
            .unwrap();
            mux.write_frame(
                1,
                &Frame {
                    data: &[0u8; 20],
                    pts: 90_000 + i * 3600,
                    dts: None,
                    key: true,
                },
            )
            .unwrap();
        }
        let bytes = mux.finish().unwrap();
        let path = temporal("sintetico.ts", &bytes);
        let info = inspeccionar(&path).unwrap();
        assert_eq!(info.contenedor, "mpegts");
        assert_eq!(info.codec_video.as_deref(), Some("H264"));
        assert_eq!(info.codec_audio.as_deref(), Some("Aac"));
        assert_eq!(info.cuadros, 50);
        assert_eq!(info.duracion_muestras, 96_000);
    }

    #[test]
    fn webm_sintetico_por_doctype() {
        use craft_media::matroska::TrackKind;
        use craft_media::matroska::{MkvWriter, MuxOptions, TrackSpec};
        let mut video = TrackSpec::new(TrackKind::Video, "V_VP9");
        video.video_size = Some((320, 240));
        let mut audio = TrackSpec::new(TrackKind::Audio, "A_OPUS");
        audio.codec_private = b"OpusHead\x01\x02\x38\x01\x80\xbb\x00\x00\x00\x00\x00".to_vec();
        audio.audio = Some((48_000.0, 2, None));
        let opts = MuxOptions {
            doc_type: "webm".into(),
            ..MuxOptions::default()
        };
        let mut w =
            MkvWriter::new(std::io::Cursor::new(Vec::new()), vec![video, audio], opts).unwrap();
        for i in 0..50i64 {
            w.write_frame(0, i * 40_000_000, i == 0, &[0x82, 0, 0], Some(40_000_000))
                .unwrap();
            w.write_frame(
                1,
                i * 40_000_000,
                true,
                &[0xF8, 0xFF, 0xFE],
                Some(40_000_000),
            )
            .unwrap();
        }
        let bytes = w.finish().unwrap().into_inner();
        let path = temporal("sintetico.webm", &bytes);
        let info = inspeccionar(&path).unwrap();
        assert_eq!(info.contenedor, "webm");
        assert_eq!(info.codec_video.as_deref(), Some("Vp9"));
        assert_eq!(info.codec_audio.as_deref(), Some("Opus"));
        assert_eq!(info.cuadros, 50);
    }

    #[test]
    fn ogg_opus_sintetico_reconocido() {
        // Páginas Ogg a mano: OpusHead (pre-skip 312), OpusTags y
        // 100 paquetes de 20 ms; granule final 96 312 → 96 000 útiles.
        fn crc(datos: &[u8]) -> u32 {
            let mut crc = 0u32;
            for &b in datos {
                crc ^= u32::from(b) << 24;
                for _ in 0..8 {
                    crc = if crc & 0x8000_0000 != 0 {
                        (crc << 1) ^ 0x04c1_1db7
                    } else {
                        crc << 1
                    };
                }
            }
            crc
        }
        fn pagina(seq: u32, granule: i64, tipo: u8, paquetes: &[&[u8]]) -> Vec<u8> {
            let mut p = Vec::new();
            p.extend_from_slice(b"OggS\x00");
            p.push(tipo);
            p.extend_from_slice(&granule.to_le_bytes());
            p.extend_from_slice(&0x1234u32.to_le_bytes());
            p.extend_from_slice(&seq.to_le_bytes());
            p.extend_from_slice(&[0; 4]); // CRC placeholder
            let mut segmentos = Vec::new();
            for pk in paquetes {
                let mut resto = pk.len();
                while resto >= 255 {
                    segmentos.push(255u8);
                    resto -= 255;
                }
                segmentos.push(resto as u8);
            }
            p.push(segmentos.len() as u8);
            p.extend_from_slice(&segmentos);
            for pk in paquetes {
                p.extend_from_slice(pk);
            }
            let c = crc(&p);
            p[22..26].copy_from_slice(&c.to_le_bytes());
            p
        }
        let head: &[u8] = b"OpusHead\x01\x02\x38\x01\x80\xbb\x00\x00\x00\x00\x00";
        let tags: &[u8] = b"OpusTags\x00\x00\x00\x00\x00\x00\x00\x00";
        let mut bytes = pagina(0, 0, 0x02, &[head]);
        bytes.extend(pagina(1, 0, 0x00, &[tags]));
        for i in 0..100i64 {
            let granule = 312 + (i + 1) * 960;
            let tipo = if i == 99 { 0x04 } else { 0x00 };
            bytes.extend(pagina(2 + i as u32, granule, tipo, &[&[0xF8, 0xFF, 0xFE]]));
        }
        let path = temporal("sintetico.opus", &bytes);
        let info = inspeccionar(&path).unwrap();
        assert_eq!(info.contenedor, "ogg");
        assert_eq!(info.codec_audio.as_deref(), Some("Opus"));
        assert_eq!(info.duracion_muestras, 96_000);
    }
    #[test]
    fn frontera_nombrada_con_razon() {
        assert_eq!(
            nombre_fuera_tabla(Some(*b"dvh5"), None).as_deref(),
            Some("DVCPRO HD (SMPTE 370M)")
        );
        assert_eq!(
            nombre_fuera_tabla(Some(*b"WMV3"), None).as_deref(),
            Some("VC-1 (SMPTE 421M)")
        );
        assert_eq!(
            nombre_fuera_tabla(None, Some("A_DTS")).as_deref(),
            Some("DTS (DCA)")
        );
        assert_eq!(
            nombre_fuera_tabla(Some(*b"mlpa"), None).as_deref(),
            Some("Dolby TrueHD (MLP)")
        );
        for nombre in [
            "VC-1 (SMPTE 421M)",
            "DVCPRO HD (SMPTE 370M)",
            "DTS (DCA)",
            "Dolby TrueHD (MLP)",
            "HE-AAC (SBR/PS)",
        ] {
            assert!(razon_frontera(nombre).is_some(), "{nombre}");
        }
        assert!(razon_frontera("AAC").is_none());
    }

    #[test]
    fn he_aac_por_aot_explicito() {
        // ASC: AOT(5) + índice de frecuencia(4) + canales(4).
        let asc = |aot: u8| vec![aot << 3 | 0b0100 >> 1, 0b0_0010_000];
        assert!(!es_he_aac(&asc(2))); // AAC-LC medido
        assert!(es_he_aac(&asc(5))); // SBR
        assert!(es_he_aac(&asc(29))); // PS
        assert!(!es_he_aac(&[]));
        assert!(!es_he_aac(&[0x12]));
    }

    #[test]
    fn pts_negativo_suelo_exacto() {
        // -1 tick a 1/90000 s = -0.533 muestras: suelo -1, no 0.
        assert_eq!(a_muestras(-1, 1, 90_000), -1);
        assert_eq!(a_muestras(-90_000, 1, 90_000), -48_000);
        assert_eq!(a_muestras(1, 1, 90_000), 0);
    }

    #[test]
    fn indice_vfr_racional_journalable() {
        let indice = IndicePresentacion {
            version: 1,
            contenedor: "mov".into(),
            base_num: 1,
            base_den: 600,
            entradas: vec![
                (0, 20, true),
                (20, 20, false),
                (40, 60, false),
                (100, 20, false),
                (120, 20, true),
            ],
        };
        assert!(indice.es_vfr());
        // 100/600 s = 1/6 s = 8000 muestras exactas.
        assert_eq!(indice.muestra48k(3), Some(8000));
        // Instante 1/12 s cae en el cuadro de PTS 40/600.
        assert_eq!(indice.ordinal_en(1, 12), Some(2));
        assert_eq!(indice.ordinal_en(0, 1), Some(0));
        // Ida y vuelta por JSON de journal sin perder ticks.
        let json = serde_json::to_string(&indice).unwrap();
        let vuelta: IndicePresentacion = serde_json::from_str(&json).unwrap();
        assert_eq!(vuelta, indice);
        // PTS duplicados: abstención, no reordenación silenciosa.
        let mut malo = indice.clone();
        malo.entradas[1].0 = 0;
        assert!(malo.validar().is_err());
    }

    #[test]
    fn alfa_de_cuadro_preservado() {
        let plano = |v: Vec<u16>| {
            Plane::packed(4, 2, 12, Samples::U16(v)).unwrap()
        };
        let alfa: Vec<u16> = vec![0, 0, 4095, 4095, 0, 2048, 4095, 4095];
        let frame = VideoFrame::new(
            4,
            2,
            ColorFamily::YCbCr,
            Subsampling::S444,
            vec![
                plano(vec![2048; 8]),
                plano(vec![2048; 8]),
                plano(vec![2048; 8]),
            ],
            Some(plano(alfa.clone())),
        )
        .unwrap();
        let (w, h, bits, valores) = alfa_de_cuadro(&frame).expect("alfa");
        assert_eq!((w, h, bits), (4, 2, 12));
        assert_eq!(valores, alfa);
        let opaco = VideoFrame::new(
            4,
            2,
            ColorFamily::YCbCr,
            Subsampling::S444,
            vec![
                plano(vec![2048; 8]),
                plano(vec![2048; 8]),
                plano(vec![2048; 8]),
            ],
            None,
        )
        .unwrap();
        assert!(alfa_de_cuadro(&opaco).is_none());
    }

}
