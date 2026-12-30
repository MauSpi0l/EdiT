//! Ingesta hacia el descriptor único y reconexión (paquete 1, arquitectura
//! integral 2026-12-29).
//!
//! Traduce los campos crudos de un probe (contenedor/códecs) a
//! [`MediaDescriptor`] **sin normalizar**: la base de tiempo se conserva
//! como racional, PTS/DTS como ticks de origen, SAR/rotación/entrelazado
//! se representan, y la frecuencia de audio nativa no se conforma a
//! 48 kHz aquí. Campo ausente = `None` o abstención nombrada; nunca un
//! valor inventado (ni 30 fps, ni 1:1, ni 48 kHz por defecto).
//!
//! La reconexión es pura (sin tocar disco): quien llama aporta candidatos
//! con su huella y el desenlace es [`RelinkOutcome`] nombrado.

use douno_core::Rational;
use douno_core::descriptor::{
    AudioLayout, DescriptorError, FieldOrder, MEDIA_DESCRIPTOR_SCHEMA, MediaDescriptor,
    ProxyAttachment, RelinkOutcome, StreamDescriptor, StreamKind, VideoGeometry,
};
use std::path::PathBuf;

/// Campos crudos de un flujo tal como los declara el probe del contenedor.
/// Todo opcional salvo identidad: la ausencia se conserva, no se rellena.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RawStreamProbe {
    pub index: u32,
    /// "video" | "audio" | "subtitle" | "data" | "attachment" | otro.
    pub codec_type: String,
    pub codec_name: String,
    /// Base de tiempo declarada como segundos por tick (num, den), p. ej.
    /// (1, 90000) en MPEG-TS o (1001, 30000) en vídeo 29,97.
    pub time_base: Option<(u32, u32)>,
    pub start_pts: Option<i64>,
    pub duration_ts: Option<i64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// SAR declarado "num:den"; "0:1"/"N/A" = no declarado.
    pub sample_aspect_ratio: Option<String>,
    /// Rotación declarada en grados (side data), si existe.
    pub rotation_degrees: Option<i32>,
    /// "progressive" | "tt" | "bb" | "tb" | "bt" | "unknown".
    pub field_order: Option<String>,
    /// Tasa nominal declarada (num, den); VFR se decide por paquete.
    pub avg_frame_rate: Option<(u32, u32)>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    pub channel_layout: Option<String>,
    pub bits_per_sample: Option<u16>,
    pub language: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RawMediaProbe {
    pub container: String,
    pub fingerprint: Option<String>,
    pub streams: Vec<RawStreamProbe>,
}

/// Abstención nombrada de ingesta: qué campo impide construir el
/// descriptor sin inventar datos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngestAbstention {
    /// Sin base de tiempo declarada no hay PTS interpretable.
    MissingTimebase {
        stream_index: u32,
    },
    InvalidTimebase {
        stream_index: u32,
        num: u32,
        den: u32,
    },
    MissingVideoGeometry {
        stream_index: u32,
    },
    MissingAudioLayout {
        stream_index: u32,
    },
    InvalidSampleAspect {
        stream_index: u32,
        declared: String,
    },
    Descriptor(DescriptorError),
}

impl From<DescriptorError> for IngestAbstention {
    fn from(e: DescriptorError) -> Self {
        IngestAbstention::Descriptor(e)
    }
}

fn parse_sar(index: u32, declared: &str) -> Result<Option<Rational>, IngestAbstention> {
    let invalid = || IngestAbstention::InvalidSampleAspect {
        stream_index: index,
        declared: declared.to_string(),
    };
    if declared == "N/A" {
        return Ok(None);
    }
    let (n, d) = declared.split_once(':').ok_or_else(invalid)?;
    let num: u32 = n.parse().map_err(|_| invalid())?;
    let den: u32 = d.parse().map_err(|_| invalid())?;
    // "0:1" es la forma habitual de «no declarado»: se conserva como None,
    // no como SAR cero ni como 1:1 inventado.
    if num == 0 {
        return Ok(None);
    }
    if den == 0 {
        return Err(invalid());
    }
    Ok(Some(Rational { num, den }))
}

fn field_order(declared: Option<&str>) -> FieldOrder {
    match declared {
        Some("progressive") => FieldOrder::Progressive,
        Some("tt" | "tb") => FieldOrder::TopFirst,
        Some("bb" | "bt") => FieldOrder::BottomFirst,
        _ => FieldOrder::Unknown,
    }
}

fn stream_from_raw(raw: &RawStreamProbe) -> Result<StreamDescriptor, IngestAbstention> {
    // time_base llega como segundos/tick; el descriptor guarda ticks/segundo.
    let (tb_num, tb_den) = raw.time_base.ok_or(IngestAbstention::MissingTimebase {
        stream_index: raw.index,
    })?;
    if tb_num == 0 || tb_den == 0 {
        return Err(IngestAbstention::InvalidTimebase {
            stream_index: raw.index,
            num: tb_num,
            den: tb_den,
        });
    }
    let kind = match raw.codec_type.as_str() {
        "video" => StreamKind::Video,
        "audio" => StreamKind::Audio,
        "subtitle" => StreamKind::Subtitle,
        "data" => StreamKind::Data,
        "attachment" => StreamKind::Attachment,
        _ => StreamKind::Unknown,
    };
    let video = if kind == StreamKind::Video {
        let (width, height) = match (raw.width, raw.height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => (w, h),
            _ => {
                return Err(IngestAbstention::MissingVideoGeometry {
                    stream_index: raw.index,
                });
            }
        };
        Some(VideoGeometry {
            width,
            height,
            sar: match &raw.sample_aspect_ratio {
                Some(s) => parse_sar(raw.index, s)?,
                None => None,
            },
            rotation_degrees: raw.rotation_degrees.unwrap_or(0),
            field_order: field_order(raw.field_order.as_deref()),
            frame_rate: raw
                .avg_frame_rate
                .filter(|(n, d)| *n > 0 && *d > 0)
                .map(|(num, den)| Rational { num, den }),
        })
    } else {
        None
    };
    let audio = if kind == StreamKind::Audio {
        match (raw.sample_rate, raw.channels) {
            (Some(sample_rate), Some(channels)) if sample_rate > 0 && channels > 0 => {
                Some(AudioLayout {
                    sample_rate,
                    channels,
                    channel_layout: raw.channel_layout.clone(),
                    bits_per_sample: raw.bits_per_sample,
                })
            }
            _ => {
                return Err(IngestAbstention::MissingAudioLayout {
                    stream_index: raw.index,
                });
            }
        }
    } else {
        None
    };
    Ok(StreamDescriptor {
        index: raw.index,
        kind,
        codec: raw.codec_name.clone(),
        timebase: Rational {
            num: tb_den,
            den: tb_num,
        },
        start_pts: raw.start_pts,
        duration_ticks: raw.duration_ts,
        video,
        audio,
        language: raw.language.clone(),
    })
}

/// Construye el descriptor único desde el probe crudo, sin pérdida ni
/// valores por defecto. Valida antes de entregar.
pub fn descriptor_from_probe(raw: &RawMediaProbe) -> Result<MediaDescriptor, IngestAbstention> {
    let mut streams = Vec::with_capacity(raw.streams.len());
    for s in &raw.streams {
        streams.push(stream_from_raw(s)?);
    }
    let descriptor = MediaDescriptor {
        schema: MEDIA_DESCRIPTOR_SCHEMA,
        container: raw.container.clone(),
        fingerprint: raw.fingerprint.clone(),
        streams,
        proxies: Vec::new(),
    };
    descriptor.validate()?;
    Ok(descriptor)
}

/// Candidato de reconexión ya localizado por quien llama (disco/red):
/// ruta y huella calculada. La decisión es pura y comprobable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelinkCandidate {
    pub path: PathBuf,
    pub fingerprint: Option<String>,
}

/// Decide la reconexión por huella exacta. Sin huella registrada se
/// abstiene (no adivina por nombre); huella distinta no reconecta; varios
/// candidatos idénticos quedan ambiguos para que decida la persona.
pub fn relink(descriptor: &MediaDescriptor, candidates: &[RelinkCandidate]) -> RelinkOutcome {
    let Some(expected) = &descriptor.fingerprint else {
        return RelinkOutcome::Abstained {
            reason: "sin huella registrada: no se reconecta por nombre".into(),
        };
    };
    let matches: Vec<&RelinkCandidate> = candidates
        .iter()
        .filter(|c| c.fingerprint.as_deref() == Some(expected.as_str()))
        .collect();
    match matches.len() {
        1 => RelinkOutcome::Relinked {
            path: matches[0].path.clone(),
            fingerprint: expected.clone(),
        },
        n if n > 1 => RelinkOutcome::Ambiguous {
            candidates: matches.iter().map(|c| c.path.clone()).collect(),
        },
        _ => match candidates.iter().find_map(|c| c.fingerprint.clone()) {
            Some(found) => RelinkOutcome::FingerprintMismatch {
                expected: expected.clone(),
                found,
            },
            None => RelinkOutcome::NotFound,
        },
    }
}

/// Adjunta un proxy al descriptor validando huella y flujo de origen.
pub fn attach_proxy(
    descriptor: &mut MediaDescriptor,
    proxy: ProxyAttachment,
) -> Result<(), DescriptorError> {
    descriptor.attach_proxy(proxy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe() -> RawMediaProbe {
        RawMediaProbe {
            container: "mpegts".into(),
            fingerprint: Some("fp-1".into()),
            streams: vec![
                RawStreamProbe {
                    index: 0,
                    codec_type: "video".into(),
                    codec_name: "h264".into(),
                    time_base: Some((1, 90_000)),
                    start_pts: Some(126_000),
                    duration_ts: Some(324_000_000),
                    width: Some(1440),
                    height: Some(1080),
                    sample_aspect_ratio: Some("4:3".into()),
                    rotation_degrees: Some(90),
                    field_order: Some("tt".into()),
                    avg_frame_rate: Some((30000, 1001)),
                    ..Default::default()
                },
                RawStreamProbe {
                    index: 1,
                    codec_type: "audio".into(),
                    codec_name: "aac".into(),
                    time_base: Some((1, 44_100)),
                    start_pts: Some(61_740),
                    duration_ts: Some(158_760_000),
                    sample_rate: Some(44_100),
                    channels: Some(2),
                    channel_layout: Some("stereo".into()),
                    ..Default::default()
                },
            ],
        }
    }

    #[test]
    fn ingesta_sin_perdida_ni_conformado() {
        let d = descriptor_from_probe(&probe()).unwrap();
        let v = d.stream(0).unwrap();
        assert_eq!(
            v.timebase,
            Rational {
                num: 90_000,
                den: 1
            }
        );
        assert_eq!(v.start_pts, Some(126_000));
        let g = v.video.unwrap();
        assert_eq!(g.sar, Some(Rational { num: 4, den: 3 }));
        assert_eq!(g.rotation_degrees, 90);
        assert_eq!(g.field_order, FieldOrder::TopFirst);
        assert_eq!(
            g.frame_rate,
            Some(Rational {
                num: 30000,
                den: 1001
            })
        );
        let a = d.stream(1).unwrap();
        // 44,1 kHz se queda 44,1 kHz: ningún conformado a 48 kHz en ingesta.
        assert_eq!(a.audio.as_ref().unwrap().sample_rate, 44_100);
        assert_eq!(
            a.timebase,
            Rational {
                num: 44_100,
                den: 1
            }
        );
    }

    #[test]
    fn ausencias_se_conservan_o_se_abstienen_con_nombre() {
        let mut p = probe();
        p.streams[0].sample_aspect_ratio = Some("0:1".into());
        p.streams[0].field_order = None;
        let d = descriptor_from_probe(&p).unwrap();
        assert_eq!(d.stream(0).unwrap().video.unwrap().sar, None);
        assert_eq!(
            d.stream(0).unwrap().video.unwrap().field_order,
            FieldOrder::Unknown
        );

        let mut p = probe();
        p.streams[1].time_base = None;
        assert_eq!(
            descriptor_from_probe(&p),
            Err(IngestAbstention::MissingTimebase { stream_index: 1 })
        );
        let mut p = probe();
        p.streams[0].sample_aspect_ratio = Some("basura".into());
        assert!(matches!(
            descriptor_from_probe(&p),
            Err(IngestAbstention::InvalidSampleAspect {
                stream_index: 0,
                ..
            })
        ));
    }

    #[test]
    fn relink_por_huella_exacta() {
        let d = descriptor_from_probe(&probe()).unwrap();
        let cand = |path: &str, fp: Option<&str>| RelinkCandidate {
            path: path.into(),
            fingerprint: fp.map(str::to_string),
        };
        assert_eq!(
            relink(&d, &[cand("a.ts", Some("fp-1"))]),
            RelinkOutcome::Relinked {
                path: "a.ts".into(),
                fingerprint: "fp-1".into()
            }
        );
        assert!(matches!(
            relink(
                &d,
                &[cand("a.ts", Some("fp-1")), cand("b.ts", Some("fp-1"))]
            ),
            RelinkOutcome::Ambiguous { .. }
        ));
        assert!(matches!(
            relink(&d, &[cand("a.ts", Some("otra"))]),
            RelinkOutcome::FingerprintMismatch { .. }
        ));
        assert_eq!(relink(&d, &[]), RelinkOutcome::NotFound);
        let mut sin_huella = d.clone();
        sin_huella.fingerprint = None;
        assert!(matches!(
            relink(&sin_huella, &[cand("a.ts", Some("fp-1"))]),
            RelinkOutcome::Abstained { .. }
        ));
    }
}
