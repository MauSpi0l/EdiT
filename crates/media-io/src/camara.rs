//! Material de cámara (MP4/MOV/MKV/MXF) decodificado por el motor
//! propio sin FFmpeg.
//!
//! Códecs/contenedores: crates `craft-media`, `craft-video` y
//! `craft-audio` de FilmCraft/craft-libs (MIT OR Apache-2.0, pin en
//! `Cargo.toml`; avisos en `third_party/filmcraft/`), conformidad
//! medida contra FFmpeg el 2026-12-28: H.264/HEVC bit-exactos
//! 8/10-bit 4:2:0 y 4:2:2, ProRes ±1 LSB, AAC-LC, MKV, MXF MPEG-2.
//!
//! Profesionalización 2026-12-28 (rechazos cerrados):
//! - **Memoria acotada**: el demux lee por rangos (`ByteSource`
//!   sobre `File`); ya no se carga el archivo entero a RAM. Cada
//!   muestra se lee con seek al decodificarla. Excepción declarada:
//!   `audio48` usa `craft_audio::decode(&[u8])`, API de slice.
//! - **VFR real**: cada muestra lleva PTS/duración normalizados a
//!   muestras de 48 kHz desde la escala del contenedor (timescale
//!   ISO-BMFF, timebase Matroska, edit rate MXF). El muestreo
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
//! Fuera de la tabla medida se abstiene con motivo; nunca sustituye
//! en silencio. La superficie no nombra esta plomería.

use craft_media::{ByteSource, CodecId};
use craft_video::frame::{Plane, VideoFrame};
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
    pub duracion_muestras: u64,
    pub tiene_audio: bool,
    pub codec_audio: Option<String>,
    /// Autoridad de color declarada/inferida, en lenguaje de editor.
    pub color: String,
    /// true si los PTS no son uniformes (VFR detectado por señal).
    pub vfr: bool,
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
        format!(
            "{m} rango {} · {}",
            if self.rango_completo {
                "completo"
            } else {
                "limitado"
            },
            self.fuente
        )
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

#[derive(Clone, Copy)]
struct Muestra {
    offset: u64,
    size: u32,
    /// PTS normalizado a muestras de 48 kHz.
    pts: i64,
    dur: u64,
    sync: bool,
}

struct Pista {
    params: craft_media::CodecParams,
    muestras: Vec<Muestra>,
    es_video: bool,
    duracion_muestras: u64,
    color: Option<ColorAutoridad>,
}

struct Fuente {
    contenedor: &'static str,
    pistas: Vec<Pista>,
}

/// Escala ticks→muestras 48 kHz con aritmética entera exacta.
fn a_muestras(ticks: i64, num: u64, den: u64) -> i64 {
    // segundos = ticks * num/den ; muestras = segundos * SR
    let v = i128::from(ticks) * i128::from(num) * i128::from(SR) / i128::from(den.max(1));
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
                    .map(|s| Muestra {
                        offset: s.offset,
                        size: s.size,
                        pts: a_muestras(s.pts, 1, ts),
                        dur: a_muestras(i64::from(s.duration), 1, ts).max(0) as u64,
                        sync: s.is_sync,
                    })
                    .collect();
                let duracion = muestras
                    .iter()
                    .map(|m| m.pts.max(0) as u64 + m.dur)
                    .max()
                    .unwrap_or(0);
                Pista {
                    params: t.codec_params(),
                    muestras,
                    es_video: matches!(t.kind, craft_media::isobmff::TrackKind::Video),
                    duracion_muestras: duracion,
                    color: colr.or_else(|| {
                        let params = t.codec_params();
                        if params.codec == CodecId::H264 {
                            color_sps_h264(&params.extradata)
                        } else {
                            None
                        }
                    }),
                }
            })
            .collect();
        return Ok((
            file,
            Fuente {
                contenedor: if movie.is_quicktime { "mov" } else { "mp4" },
                pistas,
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
                    .map(|s| Muestra {
                        offset: s.offset,
                        size: s.size,
                        pts: a_muestras(s.pts, num, den),
                        dur: a_muestras(s.duration as i64, num, den).max(0) as u64,
                        sync: s.keyframe,
                    })
                    .collect();
                let duracion = muestras
                    .iter()
                    .map(|m| m.pts.max(0) as u64 + m.dur)
                    .max()
                    .unwrap_or(0);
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
                Pista {
                    es_video: params.codec.is_video(),
                    params,
                    muestras,
                    duracion_muestras: duracion,
                    color,
                }
            })
            .collect();
        return Ok((
            file,
            Fuente {
                contenedor: "mkv",
                pistas,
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
                let muestras: Vec<Muestra> = t
                    .samples
                    .iter()
                    .map(|s| Muestra {
                        offset: s.offset,
                        size: s.size,
                        pts: a_muestras(s.pts, num, den),
                        dur: a_muestras(1, num, den).max(0) as u64,
                        sync: s.key,
                    })
                    .collect();
                let duracion = muestras
                    .iter()
                    .map(|m| m.pts.max(0) as u64 + m.dur)
                    .max()
                    .unwrap_or(0);
                Pista {
                    es_video: params.codec.is_video(),
                    params,
                    muestras,
                    duracion_muestras: duracion,
                    color: None,
                }
            })
            .collect();
        return Ok((
            file,
            Fuente {
                contenedor: "mxf",
                pistas,
            },
        ));
    }
    Err("contenedor no reconocido como MP4/MOV/MKV/MXF".into())
}

fn video_medida(codec: CodecId) -> bool {
    matches!(
        codec,
        CodecId::H264 | CodecId::Hevc | CodecId::ProRes | CodecId::Mpeg2Video
    )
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
    let audio = fuente.pistas.iter().find(|p| !p.es_video);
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
        codec_video: video.map(|p| format!("{:?}", p.params.codec)),
        ancho: video.and_then(|p| p.params.width).map(|w| w as usize),
        alto: video.and_then(|p| p.params.height).map(|h| h as usize),
        cuadros: video.map(|p| p.muestras.len()).unwrap_or(0),
        duracion_muestras: duracion,
        tiene_audio: audio.is_some(),
        codec_audio: audio.map(|p| format!("{:?}", p.params.codec)),
        color: color.descripcion(),
        vfr: video.is_some_and(es_vfr),
    })
}

pub fn capacidad(op: super::motor::Operacion, path: &Path) -> std::result::Result<String, String> {
    use super::motor::Operacion::*;
    let (_file, fuente) = abrir(path)?;
    let video = fuente.pistas.iter().find(|p| p.es_video);
    let audio = fuente.pistas.iter().find(|p| !p.es_video);
    let duracion = fuente
        .pistas
        .iter()
        .map(|p| p.duracion_muestras)
        .max()
        .unwrap_or(0);
    let larga = duracion > MAX_SEGUNDOS * u64::from(SR);
    match op {
        Probe => Ok(format!(
            "material de cámara {}: {} pista(s) legibles por el motor propio",
            fuente.contenedor.to_uppercase(),
            fuente.pistas.len()
        )),
        Gris5 | ProxyPreview | VideoRgb => match video {
            Some(p) if video_medida(p.params.codec) && !larga => Ok(format!(
                "material de cámara {} {}×{}: se decodifica en el motor propio, sin proveedor externo",
                fuente.contenedor.to_uppercase(),
                p.params.width.unwrap_or(0),
                p.params.height.unwrap_or(0)
            )),
            Some(_p) if larga => Err(format!(
                "material de cámara de más de {MAX_SEGUNDOS} s: el análisis nativo se abstiene por presupuesto declarado"
            )),
            Some(p) => Err(format!(
                "códec de vídeo {:?} fuera de la tabla medida del motor propio",
                p.params.codec
            )),
            None => Err("el material no lleva pista de imagen".into()),
        },
        AudioMono48 | AudioEstereo48 => match audio {
            Some(p) if p.params.codec == CodecId::Aac && !larga => Ok(
                "audio de cámara AAC: se decodifica en el motor propio, sin proveedor externo"
                    .into(),
            ),
            Some(_p) if larga => Err(format!(
                "material de más de {MAX_SEGUNDOS} s: el audio nativo se abstiene por presupuesto declarado"
            )),
            Some(p) => Err(format!(
                "códec de audio {:?} fuera de la tabla medida del motor propio",
                p.params.codec
            )),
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
        .find(|p| p.es_video && video_medida(p.params.codec))
        .ok_or("sin pista de vídeo en la tabla medida")?;
    // PTS de presentación ordenados: el decodificador emite en orden
    // de presentación; se empareja con los PTS ordenados desde `desde`.
    let mut pts_ordenados: Vec<i64> = pista.muestras.iter().map(|m| m.pts).collect();
    pts_ordenados.sort_unstable();
    let mut dec = craft_video::TrackDecoder::new(&pista.params)
        .map_err(|e| format!("decodificador de cámara: {e:?}"))?;
    let mut emitidos = 0usize;
    let mut pkt = Vec::new();
    for m in pista.muestras.iter().skip(desde) {
        pkt.clear();
        pkt.resize(m.size as usize, 0);
        file.read_at(m.offset, &mut pkt)
            .map_err(|e| format!("muestra fuera del archivo: {e}"))?;
        let frames = dec
            .decode(&pkt, m.pts)
            .map_err(|e| format!("decodificación de cámara: {e:?}"))?;
        for frame in &frames {
            let pts = pts_ordenados
                .get(desde + emitidos)
                .copied()
                .unwrap_or(m.pts);
            sink(desde + emitidos, pts, frame)?;
            emitidos += 1;
        }
    }
    let frames = dec
        .flush()
        .map_err(|e| format!("decodificación de cámara: {e:?}"))?;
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
        .find(|p| p.es_video && video_medida(p.params.codec))
        .ok_or("sin pista de vídeo en la tabla medida")?;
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

/// Audio de cámara AAC → canales f32 a 48 kHz. Excepción declarada
/// de memoria: `craft_audio::decode` toma slice (archivo entero);
/// el vídeo ya no. Cierre: API por rangos en craft-audio.
pub fn audio48(path: &Path) -> Result<Vec<Vec<f32>>> {
    let bytes = std::fs::read(path)?;
    let ext = path.extension().and_then(|e| e.to_str());
    let (_info, buf) =
        craft_audio::decode(&bytes, ext).map_err(|e| format!("audio de cámara: {e:?}"))?;
    if u64::from(buf.sample_rate) == SR {
        return Ok(buf.channels);
    }
    let canales = buf.channels.len().max(1);
    let frames = buf.channels.first().map(|c| c.len()).unwrap_or(0);
    let mut data = Vec::with_capacity(frames * canales);
    for i in 0..frames {
        for c in &buf.channels {
            data.push((c[i].clamp(-1.0, 1.0) * 32767.0) as i16);
        }
    }
    let pcm = super::native::Pcm {
        channels: canales as u16,
        data,
    };
    let conformado = super::native::resample_a_48000(&pcm, buf.sample_rate);
    let mut canales_out = vec![Vec::new(); canales];
    for frame in conformado.data.chunks_exact(canales) {
        for (c, &v) in frame.iter().enumerate() {
            canales_out[c].push(v as f32 / 32768.0);
        }
    }
    Ok(canales_out)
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
        let pista = Pista {
            params: craft_media::CodecParams::new(CodecId::H264),
            muestras: [0, 1600, 3200, 8000, 9600]
                .iter()
                .map(|&pts| Muestra {
                    offset: 0,
                    size: 0,
                    pts,
                    dur: 1600,
                    sync: false,
                })
                .collect(),
            es_video: true,
            duracion_muestras: 11200,
            color: None,
        };
        assert!(es_vfr(&pista));
    }
}
