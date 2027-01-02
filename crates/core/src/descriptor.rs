//! Descriptor de medios único (paquete 1, arquitectura integral 2026-12-29).
//!
//! Contrato: lo que el contenedor declara se representa **sin normalizar**.
//! PTS/DTS viven como ticks enteros en su base de tiempo racional de origen
//! (90 kHz, 30000/1001, 44,1 kHz…); nunca se degradan a 48 kHz ni a fps
//! entero en la ingesta. Convertir a otra base es una operación explícita:
//! exacta (o abstención nombrada [`DescriptorError::InexactConversion`]) o
//! con política de redondeo declarada. SAR, rotación y entrelazado se
//! representan en el tipo en vez de rechazarse. Proxies y reconexión son
//! datos del proyecto ([`ProxyAttachment`]/[`RelinkOutcome`]), no de caché.
//!
//! Backend oculto: estos tipos son el contrato interno; la interfaz habla
//! en lenguaje de edición y nunca muestra bases de tiempo ni ticks.

use crate::Rational;
use crate::time::{RationalTime, Rounding, TimeError};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

pub const MEDIA_DESCRIPTOR_SCHEMA: u32 = 1;

/// Abstenciones y errores nombrados del descriptor. Nada se sustituye en
/// silencio: si un dato falta o no convierte exacto, se nombra aquí.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DescriptorError {
    InvalidTimebase {
        num: u32,
        den: u32,
    },
    /// La conversión pedida no es exacta en la base destino.
    InexactConversion,
    Overflow,
    NegativeDuration,
    MissingVideoGeometry,
    MissingAudioLayout,
    InvalidGeometry,
    InvalidSampleAspect {
        num: u32,
        den: u32,
    },
    DuplicateStreamIndex(u32),
    NoStreams,
    UnsupportedSchema(u32),
    DuplicateProxyId(String),
    ProxyStreamMissing(u32),
    ProxyFingerprintMismatch {
        expected: String,
        found: String,
    },
    InvalidProxyScale {
        num: u32,
        den: u32,
    },
}

impl fmt::Display for DescriptorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "descriptor: {self:?}")
    }
}
impl std::error::Error for DescriptorError {}

impl From<TimeError> for DescriptorError {
    fn from(e: TimeError) -> Self {
        match e {
            TimeError::InvalidRate { num, den } => DescriptorError::InvalidTimebase { num, den },
            TimeError::Inexact => DescriptorError::InexactConversion,
            _ => DescriptorError::Overflow,
        }
    }
}

fn validate_timebase(tb: Rational) -> Result<(), DescriptorError> {
    if tb.num == 0 || tb.den == 0 {
        Err(DescriptorError::InvalidTimebase {
            num: tb.num,
            den: tb.den,
        })
    } else {
        Ok(())
    }
}

/// Tiempos de un paquete tal como los declara el contenedor: ticks enteros
/// en `timebase` (ticks/segundo racional). `None` = el contenedor no lo
/// declara; no se inventa (p. ej. DTS ausente no se copia del PTS).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PacketTiming {
    pub pts: Option<i64>,
    pub dts: Option<i64>,
    pub duration_ticks: Option<i64>,
    pub timebase: Rational,
}

impl PacketTiming {
    pub fn validate(&self) -> Result<(), DescriptorError> {
        validate_timebase(self.timebase)?;
        if self.duration_ticks.is_some_and(|d| d < 0) {
            return Err(DescriptorError::NegativeDuration);
        }
        Ok(())
    }

    /// PTS como tiempo racional exacto en su base de origen. Sin pérdida.
    pub fn pts_time(&self) -> Result<Option<RationalTime>, DescriptorError> {
        self.validate()?;
        match self.pts {
            Some(t) => Ok(Some(RationalTime::new(t, self.timebase)?)),
            None => Ok(None),
        }
    }

    pub fn dts_time(&self) -> Result<Option<RationalTime>, DescriptorError> {
        self.validate()?;
        match self.dts {
            Some(t) => Ok(Some(RationalTime::new(t, self.timebase)?)),
            None => Ok(None),
        }
    }

    /// PTS en otra base solo si es exacto; si no, abstención nombrada.
    /// Es la vía que impide degradar 90 kHz/44,1 kHz a 48 kHz en silencio.
    pub fn pts_exact(&self, target: Rational) -> Result<Option<RationalTime>, DescriptorError> {
        match self.pts_time()? {
            Some(t) => Ok(Some(t.convert_exact(target)?)),
            None => Ok(None),
        }
    }

    pub fn dts_exact(&self, target: Rational) -> Result<Option<RationalTime>, DescriptorError> {
        match self.dts_time()? {
            Some(t) => Ok(Some(t.convert_exact(target)?)),
            None => Ok(None),
        }
    }

    /// Conversión con redondeo **declarado** por quien llama (frontera de
    /// presentación/export), nunca implícita en la ingesta.
    pub fn pts_rounded(
        &self,
        target: Rational,
        rounding: Rounding,
    ) -> Result<Option<RationalTime>, DescriptorError> {
        match self.pts_time()? {
            Some(t) => Ok(Some(t.convert(target, rounding)?)),
            None => Ok(None),
        }
    }

    /// Desplazamiento de reordenación PTS−DTS en ticks de origen (B-frames).
    pub fn reorder_offset_ticks(&self) -> Result<Option<i64>, DescriptorError> {
        self.validate()?;
        match (self.pts, self.dts) {
            (Some(p), Some(d)) => p.checked_sub(d).map(Some).ok_or(DescriptorError::Overflow),
            _ => Ok(None),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamKind {
    Video,
    Audio,
    Subtitle,
    Data,
    Attachment,
    Unknown,
}

/// Orden de campos tal como lo declara el medio. El entrelazado se
/// representa; desentrelazar es una decisión posterior y explícita.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldOrder {
    Progressive,
    TopFirst,
    BottomFirst,
    Unknown,
}

/// Geometría de vídeo de origen, sin conformar: píxeles almacenados, SAR
/// racional (anamórfico), rotación declarada y tasa racional (VFR: la tasa
/// es nominal; la verdad por paquete es [`PacketTiming`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VideoGeometry {
    pub width: u32,
    pub height: u32,
    /// `None` = no declarado (no se asume 1:1 en silencio al validar;
    /// quien presenta decide y lo declara).
    pub sar: Option<Rational>,
    /// Grados tal como los declara el contenedor (puede ser -90, 270…).
    pub rotation_degrees: i32,
    pub field_order: FieldOrder,
    pub frame_rate: Option<Rational>,
}

fn reduce_i128(mut n: i128, mut d: i128) -> (i128, i128) {
    if d < 0 {
        n = -n;
        d = -d;
    }
    let (mut a, mut b) = (n.unsigned_abs(), d.unsigned_abs());
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    let g = if a == 0 { 1 } else { a as i128 };
    (n / g, d / g)
}

impl VideoGeometry {
    pub fn validate(&self) -> Result<(), DescriptorError> {
        if self.width == 0 || self.height == 0 {
            return Err(DescriptorError::InvalidGeometry);
        }
        if let Some(sar) = self.sar {
            if sar.num == 0 || sar.den == 0 {
                return Err(DescriptorError::InvalidSampleAspect {
                    num: sar.num,
                    den: sar.den,
                });
            }
        }
        if let Some(fr) = self.frame_rate {
            validate_timebase(fr)?;
        }
        Ok(())
    }

    pub fn is_interlaced(&self) -> bool {
        matches!(
            self.field_order,
            FieldOrder::TopFirst | FieldOrder::BottomFirst
        )
    }

    /// Rotación normalizada a [0, 360). El valor declarado se conserva en
    /// `rotation_degrees`; esto es solo lectura derivada.
    pub fn normalized_rotation(&self) -> i32 {
        self.rotation_degrees.rem_euclid(360)
    }

    /// Ancho de presentación exacto `width * SAR` como racional reducido.
    /// SAR no declarado ⇒ se devuelve el ancho almacenado (1:1) y es el
    /// llamador quien declara esa asunción; el dato sigue siendo `None`.
    pub fn display_width_rational(&self) -> (i128, i128) {
        match self.sar {
            Some(sar) => reduce_i128(
                i128::from(self.width) * i128::from(sar.num),
                i128::from(sar.den),
            ),
            None => (i128::from(self.width), 1),
        }
    }

    pub fn display_dimensions_rational(&self) -> ((i128, i128), (i128, i128)) {
        (self.display_width_rational(), (i128::from(self.height), 1))
    }

    /// Dimensiones tras aplicar la rotación declarada (90/270 intercambia).
    pub fn presented_dimensions_rational(&self) -> ((i128, i128), (i128, i128)) {
        let (w, h) = self.display_dimensions_rational();
        if matches!(self.normalized_rotation(), 90 | 270) {
            (h, w)
        } else {
            (w, h)
        }
    }
}

/// Audio de origen sin conformar: frecuencia nativa (44,1/96 kHz se quedan),
/// canales y disposición tal como se declaran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioLayout {
    pub sample_rate: u32,
    pub channels: u16,
    pub channel_layout: Option<String>,
    pub bits_per_sample: Option<u16>,
}

impl AudioLayout {
    pub fn validate(&self) -> Result<(), DescriptorError> {
        if self.sample_rate == 0 || self.channels == 0 {
            return Err(DescriptorError::MissingAudioLayout);
        }
        Ok(())
    }
}

/// Un flujo del medio: identidad, códec, base de tiempo propia y tiempos de
/// inicio/duración en ticks de esa base. Es la única representación de
/// flujo; las demás vistas derivan de aquí.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamDescriptor {
    pub index: u32,
    pub kind: StreamKind,
    pub codec: String,
    pub timebase: Rational,
    pub start_pts: Option<i64>,
    pub duration_ticks: Option<i64>,
    pub video: Option<VideoGeometry>,
    pub audio: Option<AudioLayout>,
    pub language: Option<String>,
}

impl StreamDescriptor {
    pub fn validate(&self) -> Result<(), DescriptorError> {
        validate_timebase(self.timebase)?;
        if self.duration_ticks.is_some_and(|d| d < 0) {
            return Err(DescriptorError::NegativeDuration);
        }
        match self.kind {
            StreamKind::Video => match &self.video {
                Some(g) => g.validate()?,
                None => return Err(DescriptorError::MissingVideoGeometry),
            },
            StreamKind::Audio => match &self.audio {
                Some(a) => a.validate()?,
                None => return Err(DescriptorError::MissingAudioLayout),
            },
            _ => {}
        }
        Ok(())
    }

    pub fn start_time(&self) -> Result<Option<RationalTime>, DescriptorError> {
        self.validate()?;
        match self.start_pts {
            Some(t) => Ok(Some(RationalTime::new(t, self.timebase)?)),
            None => Ok(None),
        }
    }

    pub fn duration_time(&self) -> Result<Option<RationalTime>, DescriptorError> {
        self.validate()?;
        match self.duration_ticks {
            Some(t) => Ok(Some(RationalTime::new(t, self.timebase)?)),
            None => Ok(None),
        }
    }
}

/// Proxy adjunto al proyecto (no caché): identidad, escala racional y la
/// huella del origen del que se generó. Si el origen cambia, la huella no
/// coincide y el proxy se declara obsoleto en vez de usarse en silencio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyAttachment {
    pub proxy_id: String,
    pub path: PathBuf,
    pub source_stream_index: u32,
    pub source_fingerprint: String,
    pub scale: Rational,
}

/// Resultado de reconectar un medio ausente. Cada desenlace es nombrado;
/// no hay «reconectado a algo parecido» en silencio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelinkOutcome {
    Relinked {
        path: PathBuf,
        fingerprint: String,
    },
    /// Varios candidatos con la misma huella: decide la persona.
    Ambiguous {
        candidates: Vec<PathBuf>,
    },
    NotFound,
    FingerprintMismatch {
        expected: String,
        found: String,
    },
    /// No se pudo decidir (sin huella registrada, candidato ilegible…).
    Abstained {
        reason: String,
    },
}

/// Descriptor único de un medio: contenedor, huella, flujos y proxies.
/// Autoridad única de la que derivan ingesta, línea de tiempo y export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaDescriptor {
    pub schema: u32,
    pub container: String,
    pub fingerprint: Option<String>,
    pub streams: Vec<StreamDescriptor>,
    pub proxies: Vec<ProxyAttachment>,
}

impl MediaDescriptor {
    pub fn validate(&self) -> Result<(), DescriptorError> {
        if self.schema != MEDIA_DESCRIPTOR_SCHEMA {
            return Err(DescriptorError::UnsupportedSchema(self.schema));
        }
        if self.streams.is_empty() {
            return Err(DescriptorError::NoStreams);
        }
        for (i, s) in self.streams.iter().enumerate() {
            s.validate()?;
            if self.streams[..i].iter().any(|o| o.index == s.index) {
                return Err(DescriptorError::DuplicateStreamIndex(s.index));
            }
        }
        for p in &self.proxies {
            self.validate_proxy(p)?;
        }
        Ok(())
    }

    fn validate_proxy(&self, p: &ProxyAttachment) -> Result<(), DescriptorError> {
        if p.scale.num == 0 || p.scale.den == 0 || p.scale.num > p.scale.den {
            return Err(DescriptorError::InvalidProxyScale {
                num: p.scale.num,
                den: p.scale.den,
            });
        }
        if !self
            .streams
            .iter()
            .any(|s| s.index == p.source_stream_index)
        {
            return Err(DescriptorError::ProxyStreamMissing(p.source_stream_index));
        }
        if let Some(fp) = &self.fingerprint {
            if *fp != p.source_fingerprint {
                return Err(DescriptorError::ProxyFingerprintMismatch {
                    expected: fp.clone(),
                    found: p.source_fingerprint.clone(),
                });
            }
        }
        Ok(())
    }

    pub fn attach_proxy(&mut self, proxy: ProxyAttachment) -> Result<(), DescriptorError> {
        self.validate_proxy(&proxy)?;
        if self.proxies.iter().any(|p| p.proxy_id == proxy.proxy_id) {
            return Err(DescriptorError::DuplicateProxyId(proxy.proxy_id));
        }
        self.proxies.push(proxy);
        Ok(())
    }

    pub fn stream(&self, index: u32) -> Option<&StreamDescriptor> {
        self.streams.iter().find(|s| s.index == index)
    }
}
