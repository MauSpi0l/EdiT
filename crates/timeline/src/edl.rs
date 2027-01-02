//! Importación CMX 3600 (`.edl`) con informe de fidelidad explícito.
//!
//! Hasta ahora EdiT solo *exportaba* EDL (listas de imagen en
//! `studio-runtime::exchange`, sobre el documento v2) e importaba OTIO; no
//! existía ningún lector EDL en el árbol. Este módulo cierra esa brecha en
//! la crate de timeline, sin tocar el exportador ni duplicarlo:
//!
//! * Parser acotado y sin pánicos: bytes corruptos, UTF-8 inválido, líneas
//!   truncadas o números enormes devuelven `Err` con número de línea, nunca
//!   un panic ni una asignación sin límite.
//! * Timecode racional exacto para las tasas que el propio exportador CMX
//!   admite (23.976/24/25/30/50/60 non-drop y 29.97/59.94 drop-frame). Una
//!   tasa fuera de ese conjunto se rechaza nombrándola: el EDL no declara
//!   su fps, así que adivinarlo sería perder sincronía en silencio.
//! * Nada se pierde en silencio: disoluciones, wipes, keys, efectos M2,
//!   líneas de fabricante desconocidas, slugs negros y redondeos de muestra
//!   quedan nombrados en [`FidelityReport`]. Lo que el modelo de clips
//!   (1:1, sin transiciones) no puede representar se dice; lo que ni
//!   siquiera puede convertirse (velocidad implícita fuente≠registro,
//!   solapes en un canal, reels sin mapear) es `Err`, no una aproximación.
//! * La conversión produce [`Track`]/[`Clip`] del modelo existente, con el
//!   origen de registro normalizado (un EDL que empieza en `01:00:00:00`
//!   no crea una hora de negro) y ese desplazamiento nombrado en el informe.

use douno_core::{Clip, Rational, Result, SR, Track, TrackKind};
use std::collections::BTreeMap;

/// Tamaño máximo aceptado de un EDL. Un CMX real de 999 eventos ocupa
/// decenas de KiB; 4 MiB deja margen amplio sin asignaciones abusivas.
pub const MAX_EDL_BYTES: usize = 4 * 1024 * 1024;
/// Eventos máximos. CMX clásico numera hasta 999, pero los exportadores
/// modernos renumeran y siguen; el límite es de seguridad, no de formato.
pub const MAX_EDL_EVENTS: usize = 100_000;
const MAX_EDL_LINE_BYTES: usize = 8192;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EdlChannel {
    Video,
    /// Canal de audio 1-based (`A`/`A1` = 1, `A2` = 2, …).
    Audio(u8),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EdlTransition {
    Cut,
    Dissolve {
        frames: u32,
    },
    Wipe {
        pattern: u16,
        frames: u32,
    },
    Key {
        frames: u32,
    },
    /// Transición no reconocida: se conserva el token y se nombra en el
    /// informe; al convertir se trata como corte solo si el llamador
    /// acepta el informe (nunca en silencio).
    Other {
        token: String,
        frames: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdlEvent {
    pub number: u32,
    pub reel: String,
    pub channels: Vec<EdlChannel>,
    pub transition: EdlTransition,
    /// Frames absolutos de fuente (origen = timecode cero del medio).
    pub source_in: u64,
    pub source_out: u64,
    /// Frames absolutos de registro, tal como vienen en el EDL.
    pub record_in: u64,
    pub record_out: u64,
    pub clip_name: Option<String>,
    pub source_file: Option<String>,
    pub comments: Vec<String>,
    /// Línea 1-based en el archivo, para diagnósticos.
    pub line: usize,
}

impl EdlEvent {
    pub fn source_frames(&self) -> u64 {
        self.source_out - self.source_in
    }
    pub fn record_frames(&self) -> u64 {
        self.record_out - self.record_in
    }
    /// Marcador saliente de duración cero que CMX (y el exportador propio)
    /// emite justo antes del evento `D`/`W` entrante.
    pub fn is_zero_marker(&self) -> bool {
        self.source_frames() == 0 && self.record_frames() == 0
    }
    /// `BL` es el slug negro de CMX: no es un medio, es hueco.
    pub fn is_black_slug(&self) -> bool {
        self.reel.eq_ignore_ascii_case("BL")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FidelityKind {
    /// La disolución se conserva en el evento, pero `Clip` no tiene
    /// transiciones: al convertir queda como corte en el inicio de registro.
    DissolveNotInClipModel,
    WipeNotInClipModel,
    KeyNotInClipModel,
    UnknownTransition,
    /// Línea de fabricante no interpretada (nombrada, no descartada).
    UnsupportedLine,
    /// `M2`: efecto de movimiento/velocidad no representado.
    MotionEffect,
    /// Comentario de efecto (`* EFFECTS NAME: …` y similares).
    EffectComment,
    CommentWithoutEvent,
    /// Slug negro convertido en hueco de timeline (negro en `video_schedule`).
    BlackSlugAsGap,
    /// El origen de registro se restó al convertir; el valor va en el detalle.
    RecordOriginNormalized,
    /// `source_start` en muestras a 48 kHz no es exacto a esta tasa
    /// (29.97/59.94): se aplicó el suelo de la frontera absoluta.
    SourceSampleRounding,
    /// Duración de fuente ≠ registro: velocidad implícita no representable.
    SpeedMismatch,
    EventNumbering,
    /// `AA`/`B` expandidos a canales separados del modelo.
    ChannelExpansion,
    /// Marcador saliente de duración cero absorbido por la transición.
    DissolveOutgoingMarker,
    TransitionLongerThanClip,
}

impl FidelityKind {
    /// `true` si algo del EDL no sobrevive a la conversión a clips.
    pub fn is_loss(self) -> bool {
        !matches!(
            self,
            FidelityKind::RecordOriginNormalized
                | FidelityKind::ChannelExpansion
                | FidelityKind::DissolveOutgoingMarker
                | FidelityKind::EventNumbering
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FidelityIssue {
    pub kind: FidelityKind,
    pub line: Option<usize>,
    pub event: Option<u32>,
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FidelityReport {
    pub issues: Vec<FidelityIssue>,
}

impl FidelityReport {
    pub fn is_lossless(&self) -> bool {
        self.issues.iter().all(|i| !i.kind.is_loss())
    }
    pub fn losses(&self) -> impl Iterator<Item = &FidelityIssue> {
        self.issues.iter().filter(|i| i.kind.is_loss())
    }
    fn push(
        &mut self,
        kind: FidelityKind,
        line: Option<usize>,
        event: Option<u32>,
        detail: String,
    ) {
        self.issues.push(FidelityIssue {
            kind,
            line,
            event,
            detail,
        });
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdlDocument {
    pub title: Option<String>,
    pub fps: Rational,
    pub drop_frame: bool,
    pub events: Vec<EdlEvent>,
    /// Problemas detectados al parsear (la conversión añade los suyos).
    pub report: FidelityReport,
}

/// (fps nominal del timecode, frames que se saltan por minuto drop-frame)
fn nominal_drop(fps: Rational) -> Option<(u64, u64)> {
    match fps.reduced() {
        Rational::FPS_29_97 => Some((30, 2)),
        Rational::FPS_59_94 => Some((60, 4)),
        Rational::FPS_23_976 => Some((24, 0)),
        Rational::FPS_24 => Some((24, 0)),
        Rational::FPS_25 => Some((25, 0)),
        Rational::FPS_30 => Some((30, 0)),
        Rational::FPS_50 => Some((50, 0)),
        Rational::FPS_60 => Some((60, 0)),
        _ => None,
    }
}

/// Convierte un timecode `HH:MM:SS:FF` / `HH:MM:SS;FF` a frames absolutos
/// a la tasa dada. Rechaza etiquetas drop-frame inexistentes
/// (`00:01:00;00` a 29.97) en vez de mapearlas a un frame equivocado.
pub fn timecode_to_frames(tc: &str, fps: Rational) -> Result<u64> {
    let (nominal, drop) = nominal_drop(fps)
        .ok_or_else(|| format!("tasa {}/{} no admitida en CMX", fps.num, fps.den))?;
    let parts: Vec<&str> = tc.split([':', ';']).collect();
    if parts.len() != 4 {
        return Err(format!("timecode mal formado: {tc:?}").into());
    }
    let mut v = [0u64; 4];
    for (i, p) in parts.iter().enumerate() {
        if p.len() != 2 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("timecode mal formado: {tc:?}").into());
        }
        v[i] = p
            .parse::<u64>()
            .map_err(|_| format!("timecode mal formado: {tc:?}"))?;
    }
    let (h, m, s, f) = (v[0], v[1], v[2], v[3]);
    if h > 23 || m > 59 || s > 59 || f >= nominal {
        return Err(format!("timecode fuera de rango: {tc:?}").into());
    }
    if drop > 0 && m % 10 != 0 && s == 0 && f < drop {
        return Err(format!("etiqueta drop-frame inexistente: {tc:?}").into());
    }
    let total_minutes = h * 60 + m;
    let frames = ((h * 3600 + m * 60 + s) * nominal + f)
        .checked_sub(drop * (total_minutes - total_minutes / 10))
        .ok_or("timecode fuera de rango")?;
    Ok(frames)
}

fn truncate(s: &str) -> String {
    let mut out: String = s.chars().take(160).collect();
    if s.chars().count() > 160 {
        out.push('…');
    }
    out
}

fn parse_channels(token: &str, line: usize) -> Result<Vec<EdlChannel>> {
    let mut out = Vec::new();
    for part in token.split('/') {
        let up = part.to_ascii_uppercase();
        match up.as_str() {
            "V" => out.push(EdlChannel::Video),
            "A" | "A1" => out.push(EdlChannel::Audio(1)),
            "AA" => {
                out.push(EdlChannel::Audio(1));
                out.push(EdlChannel::Audio(2));
            }
            "B" => {
                out.push(EdlChannel::Video);
                out.push(EdlChannel::Audio(1));
                out.push(EdlChannel::Audio(2));
            }
            _ => {
                if let Some(n) = up.strip_prefix('A').and_then(|d| d.parse::<u8>().ok())
                    && (2..=8).contains(&n)
                {
                    out.push(EdlChannel::Audio(n));
                    continue;
                }
                return Err(format!("línea {line}: canal no reconocido {part:?}").into());
            }
        }
    }
    Ok(out)
}

fn is_channel_token(token: &str) -> bool {
    parse_channels(token, 0).is_ok()
}

/// Parsea un EDL CMX 3600 desde bytes. `fps` es la tasa de la secuencia:
/// el formato no la declara y no se adivina.
pub fn parse_edl_bytes(bytes: &[u8], fps: Rational) -> Result<EdlDocument> {
    if bytes.len() > MAX_EDL_BYTES {
        return Err(format!("EDL supera {} bytes", MAX_EDL_BYTES).into());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "EDL no es UTF-8 válido")?;
    parse_edl(text, fps)
}

pub fn parse_edl(text: &str, fps: Rational) -> Result<EdlDocument> {
    let (_, drop) = nominal_drop(fps)
        .ok_or_else(|| format!("tasa {}/{} no admitida en CMX", fps.num, fps.den))?;
    let drop_frame = drop > 0;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut title = None;
    let mut events: Vec<EdlEvent> = Vec::new();
    let mut report = FidelityReport::default();
    let mut prev_number: Option<u32> = None;

    for (idx, raw) in text.lines().enumerate() {
        let line = idx + 1;
        if raw.len() > MAX_EDL_LINE_BYTES {
            return Err(format!("línea {line}: supera {MAX_EDL_LINE_BYTES} bytes").into());
        }
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let upper = trimmed.to_ascii_uppercase();
        if let Some(rest) = upper.strip_prefix("TITLE:") {
            let _ = rest;
            title = Some(
                trimmed
                    .get("TITLE:".len()..)
                    .unwrap_or("")
                    .trim()
                    .to_owned(),
            );
            continue;
        }
        if upper.starts_with("FCM:") {
            let value = upper.strip_prefix("FCM:").unwrap_or("").trim();
            let declared_drop = if value.contains("NON") {
                false
            } else if value.contains("DROP") {
                true
            } else {
                return Err(format!("línea {line}: FCM no reconocido {value:?}").into());
            };
            if declared_drop != drop_frame {
                return Err(format!(
                    "línea {line}: FCM declara {} pero la tasa {}/{} es {}",
                    if declared_drop {
                        "DROP FRAME"
                    } else {
                        "NON-DROP FRAME"
                    },
                    fps.num,
                    fps.den,
                    if drop_frame { "drop-frame" } else { "non-drop" }
                )
                .into());
            }
            continue;
        }
        if let Some(comment) = trimmed.strip_prefix('*') {
            let comment = comment.trim();
            let cupper = comment.to_ascii_uppercase();
            let Some(event) = events.last_mut() else {
                report.push(
                    FidelityKind::CommentWithoutEvent,
                    Some(line),
                    None,
                    truncate(comment),
                );
                continue;
            };
            let number = event.number;
            let mut attached = false;
            for key in ["FROM CLIP NAME:", "CLIP NAME:", "TO CLIP NAME:"] {
                if cupper.starts_with(key) {
                    let value = comment.get(key.len()..).unwrap_or("").trim().to_owned();
                    if event.clip_name.is_none() {
                        event.clip_name = Some(value);
                    } else {
                        event.comments.push(comment.to_owned());
                    }
                    attached = true;
                    break;
                }
            }
            if !attached && cupper.starts_with("SOURCE FILE:") {
                event.source_file = Some(
                    comment
                        .get("SOURCE FILE:".len()..)
                        .unwrap_or("")
                        .trim()
                        .to_owned(),
                );
                attached = true;
            }
            if !attached {
                if cupper.contains("EFFECT")
                    || cupper.starts_with("ASC_")
                    || cupper.starts_with("CDL")
                {
                    report.push(
                        FidelityKind::EffectComment,
                        Some(line),
                        Some(number),
                        truncate(comment),
                    );
                }
                event.comments.push(comment.to_owned());
            }
            continue;
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        let first = tokens.first().copied().unwrap_or("");
        if first.eq_ignore_ascii_case("M2") || first.eq_ignore_ascii_case("M3") {
            report.push(
                FidelityKind::MotionEffect,
                Some(line),
                events.last().map(|e| e.number),
                truncate(trimmed),
            );
            continue;
        }
        if !first.bytes().all(|b| b.is_ascii_digit()) || first.is_empty() {
            // Línea de fabricante desconocida: se nombra y se sigue, para
            // que un EDL real con extensiones importe con informe en vez
            // de fallar entero o perder la línea en silencio.
            report.push(
                FidelityKind::UnsupportedLine,
                Some(line),
                events.last().map(|e| e.number),
                truncate(trimmed),
            );
            continue;
        }
        // Línea de evento: cualquier malformación aquí es error, porque
        // interpretarla a medias movería cortes sin decirlo.
        if events.len() >= MAX_EDL_EVENTS {
            return Err(format!("EDL supera {MAX_EDL_EVENTS} eventos").into());
        }
        let number: u32 = first
            .parse()
            .map_err(|_| format!("línea {line}: número de evento inválido {first:?}"))?;
        if tokens.len() < 8 {
            return Err(format!("línea {line}: evento incompleto").into());
        }
        let reel = tokens[1];
        if reel.len() > 255 {
            return Err(format!("línea {line}: reel demasiado largo").into());
        }
        let (head, tc_tokens) = tokens.split_at(tokens.len() - 4);
        let middle = &head[2..]; // canales + transición
        if middle.is_empty() {
            return Err(format!("línea {line}: evento sin canal/transición").into());
        }
        let mut channels: Vec<EdlChannel> = Vec::new();
        let mut expanded = false;
        let mut pos = 0;
        while pos < middle.len() && is_channel_token(middle[pos]) {
            let parsed = parse_channels(middle[pos], line)?;
            if parsed.len() > 1 {
                expanded = true;
            }
            for ch in parsed {
                if !channels.contains(&ch) {
                    channels.push(ch);
                }
            }
            pos += 1;
        }
        if channels.is_empty() || pos >= middle.len() {
            return Err(format!("línea {line}: evento sin canal o sin transición").into());
        }
        let trans_token = middle[pos];
        pos += 1;
        let duration = |pos: &mut usize| -> Result<u32> {
            let tok = middle
                .get(*pos)
                .ok_or_else(|| format!("línea {line}: transición sin duración"))?;
            let n: u32 = tok
                .parse()
                .map_err(|_| format!("línea {line}: duración de transición inválida {tok:?}"))?;
            *pos += 1;
            Ok(n)
        };
        let tupper = trans_token.to_ascii_uppercase();
        let transition = if tupper == "C" {
            EdlTransition::Cut
        } else if tupper == "D" {
            EdlTransition::Dissolve {
                frames: duration(&mut pos)?,
            }
        } else if tupper == "K" || tupper == "KB" {
            // Key sin duración explícita en algunos exportadores = 0.
            let frames = if pos < middle.len() {
                duration(&mut pos)?
            } else {
                0
            };
            EdlTransition::Key { frames }
        } else if let Some(pattern) = tupper.strip_prefix('W').and_then(|d| {
            if d.is_empty() {
                Some(0)
            } else {
                d.parse::<u16>().ok()
            }
        }) {
            EdlTransition::Wipe {
                pattern,
                frames: duration(&mut pos)?,
            }
        } else {
            let frames = if pos < middle.len() {
                Some(duration(&mut pos)?)
            } else {
                None
            };
            report.push(
                FidelityKind::UnknownTransition,
                Some(line),
                Some(number),
                format!("transición {trans_token:?} no reconocida"),
            );
            EdlTransition::Other {
                token: trans_token.to_owned(),
                frames,
            }
        };
        if pos != middle.len() {
            return Err(format!("línea {line}: tokens sobrantes en el evento").into());
        }
        let mut tc = [0u64; 4];
        for (i, tok) in tc_tokens.iter().enumerate() {
            tc[i] = timecode_to_frames(tok, fps).map_err(|e| format!("línea {line}: {e}"))?;
        }
        let (source_in, source_out, record_in, record_out) = (tc[0], tc[1], tc[2], tc[3]);
        if source_out < source_in || record_out < record_in {
            return Err(format!("línea {line}: rango invertido en el evento {number}").into());
        }
        if let Some(prev) = prev_number
            && number != prev
            && number != prev.wrapping_add(1)
        {
            report.push(
                FidelityKind::EventNumbering,
                Some(line),
                Some(number),
                format!("numeración salta de {prev} a {number}"),
            );
        }
        prev_number = Some(number);
        if expanded {
            report.push(
                FidelityKind::ChannelExpansion,
                Some(line),
                Some(number),
                "canal compuesto (AA/B) expandido a canales separados".into(),
            );
        }
        events.push(EdlEvent {
            number,
            reel: reel.to_owned(),
            channels,
            transition,
            source_in,
            source_out,
            record_in,
            record_out,
            clip_name: None,
            source_file: None,
            comments: Vec::new(),
            line,
        });
    }
    if events.is_empty() {
        return Err("EDL sin eventos".into());
    }
    Ok(EdlDocument {
        title,
        fps,
        drop_frame,
        events,
        report,
    })
}

impl EdlDocument {
    /// Convierte a pistas del modelo existente. `reel_to_asset` mapea el
    /// reel (o, en su defecto, el `FROM CLIP NAME`) al `asset_id` del
    /// proyecto; un reel sin mapear es error nombrado, nunca un clip
    /// inventado. Devuelve también el informe completo (parseo+conversión).
    pub fn to_tracks(
        &self,
        reel_to_asset: &BTreeMap<String, String>,
        first_track_id: u64,
        first_clip_id: u64,
    ) -> Result<(Vec<Track>, FidelityReport)> {
        let mut report = self.report.clone();
        // Validación previa completa: si algo no puede convertirse, no se
        // entrega media timeline.
        let mut unmapped: Vec<String> = Vec::new();
        for (i, e) in self.events.iter().enumerate() {
            if e.is_zero_marker() {
                let next = self.events.get(i + 1);
                let absorbed = next.is_some_and(|n| {
                    n.transition != EdlTransition::Cut && n.record_in == e.record_in
                });
                if !absorbed {
                    return Err(format!(
                        "evento {} (línea {}): duración cero sin transición entrante que lo absorba",
                        e.number, e.line
                    )
                    .into());
                }
                report.push(
                    FidelityKind::DissolveOutgoingMarker,
                    Some(e.line),
                    Some(e.number),
                    format!(
                        "marcador saliente del reel {} absorbido por la transición",
                        e.reel
                    ),
                );
                continue;
            }
            if e.source_frames() != e.record_frames() {
                report.push(
                    FidelityKind::SpeedMismatch,
                    Some(e.line),
                    Some(e.number),
                    format!(
                        "fuente {} frames ≠ registro {} frames (velocidad implícita)",
                        e.source_frames(),
                        e.record_frames()
                    ),
                );
                return Err(format!(
                    "evento {} (línea {}): fuente {} frames ≠ registro {} frames; \
                     el modelo de clips 1:1 no representa velocidad implícita",
                    e.number,
                    e.line,
                    e.source_frames(),
                    e.record_frames()
                )
                .into());
            }
            if !e.is_black_slug()
                && !reel_to_asset.contains_key(&e.reel)
                && !e
                    .clip_name
                    .as_ref()
                    .is_some_and(|n| reel_to_asset.contains_key(n))
                && !unmapped.contains(&e.reel)
            {
                unmapped.push(e.reel.clone());
            }
        }
        if !unmapped.is_empty() {
            return Err(format!("reels sin mapear a un asset: {}", unmapped.join(", ")).into());
        }
        let origin = self
            .events
            .iter()
            .filter(|e| !e.is_zero_marker())
            .map(|e| e.record_in)
            .min()
            .ok_or("EDL sin eventos convertibles")?;
        if origin > 0 {
            report.push(
                FidelityKind::RecordOriginNormalized,
                None,
                None,
                format!("origen de registro {origin} frames restado al convertir"),
            );
        }
        // Canales presentes, vídeo primero y audio por número.
        let mut channels: Vec<EdlChannel> = Vec::new();
        for e in &self.events {
            if e.is_zero_marker() {
                continue;
            }
            for ch in &e.channels {
                if !channels.contains(ch) {
                    channels.push(*ch);
                }
            }
        }
        channels.sort();
        let mut tracks: Vec<Track> = Vec::new();
        for (i, ch) in channels.iter().enumerate() {
            let id = first_track_id
                .checked_add(i as u64)
                .ok_or("desbordamiento de id de pista")?;
            tracks.push(Track {
                id,
                kind: match ch {
                    EdlChannel::Video => TrackKind::Video,
                    EdlChannel::Audio(_) => TrackKind::Audio,
                },
                clips: Vec::new(),
            });
        }
        let mut next_clip_id = first_clip_id;
        let mut rounding_reported = false;
        for e in &self.events {
            if e.is_zero_marker() {
                continue;
            }
            match &e.transition {
                EdlTransition::Cut => {}
                EdlTransition::Dissolve { frames } => {
                    report.push(
                        FidelityKind::DissolveNotInClipModel,
                        Some(e.line),
                        Some(e.number),
                        format!(
                            "disolución de {frames} frames queda como corte al inicio del clip"
                        ),
                    );
                    if u64::from(*frames) > e.record_frames() {
                        report.push(
                            FidelityKind::TransitionLongerThanClip,
                            Some(e.line),
                            Some(e.number),
                            format!("disolución {frames} > clip {} frames", e.record_frames()),
                        );
                    }
                }
                EdlTransition::Wipe { pattern, frames } => report.push(
                    FidelityKind::WipeNotInClipModel,
                    Some(e.line),
                    Some(e.number),
                    format!("wipe {pattern} de {frames} frames queda como corte"),
                ),
                EdlTransition::Key { frames } => report.push(
                    FidelityKind::KeyNotInClipModel,
                    Some(e.line),
                    Some(e.number),
                    format!("key de {frames} frames queda como corte"),
                ),
                EdlTransition::Other { .. } => {}
            }
            if e.is_black_slug() {
                report.push(
                    FidelityKind::BlackSlugAsGap,
                    Some(e.line),
                    Some(e.number),
                    format!("slug negro de {} frames como hueco", e.record_frames()),
                );
                continue;
            }
            let asset_id = reel_to_asset
                .get(&e.reel)
                .or_else(|| e.clip_name.as_ref().and_then(|n| reel_to_asset.get(n)))
                .ok_or("reel sin mapear")?
                .clone();
            // Frontera absoluta a muestras 48 kHz, suelo explícito (misma
            // convención que OutputProfile::samples_at).
            let num = e.source_in as u128 * SR as u128 * self.fps.den as u128;
            let den = self.fps.num as u128;
            if !num.is_multiple_of(den) && !rounding_reported {
                rounding_reported = true;
                report.push(
                    FidelityKind::SourceSampleRounding,
                    Some(e.line),
                    Some(e.number),
                    "source_start en muestras 48 kHz redondeado al suelo de la frontera absoluta a esta tasa".into(),
                );
            }
            let source_start =
                u64::try_from(num / den).map_err(|_| "source_start fuera de rango")?;
            for ch in &e.channels {
                let idx = channels
                    .iter()
                    .position(|c| c == ch)
                    .ok_or("canal desconocido")?;
                tracks[idx].clips.push(Clip {
                    id: next_clip_id,
                    asset_id: asset_id.clone(),
                    start_frame: e.record_in - origin,
                    frames: e.record_frames(),
                    source_start,
                    locked: false,
                });
                next_clip_id = next_clip_id
                    .checked_add(1)
                    .ok_or("desbordamiento de id de clip")?;
            }
        }
        for track in &mut tracks {
            track.clips.sort_by_key(|c| c.start_frame);
            for w in track.clips.windows(2) {
                let end = w[0]
                    .start_frame
                    .checked_add(w[0].frames)
                    .ok_or("desbordamiento de frames")?;
                if w[1].start_frame < end {
                    return Err(format!(
                        "solape en la pista {}: clip {} empieza en {} antes de que acabe el clip {} en {}",
                        track.id, w[1].id, w[1].start_frame, w[0].id, end
                    )
                    .into());
                }
            }
        }
        if tracks.iter().all(|t| t.clips.is_empty()) {
            return Err("EDL sin clips convertibles (solo slugs/marcadores)".into());
        }
        Ok((tracks, report))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn cortes_basicos_con_audio_y_origen_una_hora() {
        let edl = "TITLE: CORTE\r\nFCM: NON-DROP FRAME\r\n\r\n\
                   001  REEL1    V     C        00:00:10:00 00:00:14:00 01:00:00:00 01:00:04:00\r\n\
                   * FROM CLIP NAME: plano_a.mov\r\n\
                   002  REEL2    A2    C        00:00:00:00 00:00:04:00 01:00:00:00 01:00:04:00\r\n\
                   003  REEL1    V     C        00:00:20:00 00:00:22:12 01:00:04:00 01:00:06:12\r\n";
        let doc = parse_edl(edl, Rational::FPS_25).unwrap();
        assert_eq!(doc.title.as_deref(), Some("CORTE"));
        assert_eq!(doc.events.len(), 3);
        assert_eq!(doc.events[0].clip_name.as_deref(), Some("plano_a.mov"));
        let (tracks, report) = doc
            .to_tracks(&map(&[("REEL1", "asset-a"), ("REEL2", "asset-b")]), 10, 100)
            .unwrap();
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].kind, TrackKind::Video);
        assert_eq!(tracks[1].kind, TrackKind::Audio);
        let v = &tracks[0].clips;
        assert_eq!(
            (v[0].id, v[0].start_frame, v[0].frames, v[0].source_start),
            (100, 0, 100, 10 * SR)
        );
        assert_eq!((v[1].start_frame, v[1].frames), (100, 62));
        assert_eq!(tracks[1].clips[0].asset_id, "asset-b");
        assert!(report.is_lossless(), "{:?}", report.issues);
        assert!(
            report
                .issues
                .iter()
                .any(|i| i.kind == FidelityKind::RecordOriginNormalized)
        );
    }

    #[test]
    fn drop_frame_exacto_y_etiquetas_inexistentes_rechazadas() {
        // Vectores inversos del exportador propio (exchange.rs).
        assert_eq!(
            timecode_to_frames("00:01:00;02", Rational::FPS_29_97).unwrap(),
            1800
        );
        assert_eq!(
            timecode_to_frames("00:10:00;00", Rational::FPS_29_97).unwrap(),
            17982
        );
        assert_eq!(
            timecode_to_frames("01:00:00;00", Rational::FPS_29_97).unwrap(),
            107892
        );
        assert_eq!(
            timecode_to_frames("00:01:00;04", Rational::FPS_59_94).unwrap(),
            3600
        );
        assert!(timecode_to_frames("00:01:00;00", Rational::FPS_29_97).is_err());
        assert!(timecode_to_frames("00:01:00;01", Rational::FPS_29_97).is_err());
        assert!(timecode_to_frames("00:00:00:30", Rational::FPS_29_97).is_err());
        assert!(timecode_to_frames("24:00:00:00", Rational::FPS_25).is_err());
        assert!(timecode_to_frames("00:00:00", Rational::FPS_25).is_err());
        assert!(timecode_to_frames("aa:bb:cc:dd", Rational::FPS_25).is_err());
    }

    #[test]
    fn disolucion_con_marcador_como_la_exporta_edit() {
        // Patrón exacto de studio-runtime::exchange: evento saliente de
        // duración cero con el mismo número y D entrante.
        let edl = "TITLE: EDIT V1\nFCM: NON-DROP FRAME\n\n\
                   001  R0000001 V     C        00:00:00:00 00:00:04:25 00:00:00:00 00:00:04:25\n\
                   * FROM CLIP NAME: hash-a\n\n\
                   002  R0000001 V     C        00:00:04:25 00:00:04:25 00:00:04:25 00:00:04:25\n\
                   002  R0000002 V     D  010   00:00:00:00 00:00:04:25 00:00:04:25 00:00:09:20\n\
                   * FROM CLIP NAME: hash-b\n";
        let doc = parse_edl(edl, Rational::FPS_30).unwrap();
        let (tracks, report) = doc
            .to_tracks(&map(&[("R0000001", "a"), ("R0000002", "b")]), 1, 1)
            .unwrap();
        let clips = &tracks[0].clips;
        assert_eq!(clips.len(), 2);
        assert_eq!((clips[0].start_frame, clips[0].frames), (0, 145));
        assert_eq!((clips[1].start_frame, clips[1].frames), (145, 145));
        assert!(!report.is_lossless());
        assert!(
            report
                .issues
                .iter()
                .any(|i| i.kind == FidelityKind::DissolveNotInClipModel)
        );
        assert!(
            report
                .issues
                .iter()
                .any(|i| i.kind == FidelityKind::DissolveOutgoingMarker)
        );
    }

    #[test]
    fn perdidas_nombradas_wipe_m2_efecto_y_linea_desconocida() {
        let edl = "TITLE: X\nFCM: NON-DROP FRAME\n\
                   001  REEL1 V     W001 025 00:00:00:00 00:00:02:00 00:00:00:00 00:00:02:00\n\
                   * EFFECTS NAME: Cross Dissolve\n\
                   M2   REEL1       012.0    00:00:00:00\n\
                   AUD  1 2\n\
                   002  BL    V     C        00:00:00:00 00:00:01:00 00:00:02:00 00:00:03:00\n";
        let doc = parse_edl(edl, Rational::FPS_25).unwrap();
        let (tracks, report) = doc.to_tracks(&map(&[("REEL1", "a")]), 1, 1).unwrap();
        assert_eq!(tracks[0].clips.len(), 1);
        for kind in [
            FidelityKind::WipeNotInClipModel,
            FidelityKind::EffectComment,
            FidelityKind::MotionEffect,
            FidelityKind::UnsupportedLine,
            FidelityKind::BlackSlugAsGap,
        ] {
            assert!(
                report.issues.iter().any(|i| i.kind == kind),
                "falta {kind:?}: {:?}",
                report.issues
            );
        }
        assert!(!report.is_lossless());
    }

    #[test]
    fn errores_nombrados_sin_aproximar() {
        // Velocidad implícita: parsea, pero convertir es Err.
        let speed = "001  R1 V C 00:00:00:00 00:00:04:00 00:00:00:00 00:00:02:00\n";
        let doc = parse_edl(speed, Rational::FPS_25).unwrap();
        assert!(doc.to_tracks(&map(&[("R1", "a")]), 1, 1).is_err());
        // Reel sin mapear: el error lo nombra.
        let ok = "001  R9 V C 00:00:00:00 00:00:02:00 00:00:00:00 00:00:02:00\n";
        let doc = parse_edl(ok, Rational::FPS_25).unwrap();
        let err = doc.to_tracks(&map(&[]), 1, 1).unwrap_err().to_string();
        assert!(err.contains("R9"), "{err}");
        // Solape en el mismo canal.
        let overlap = "001  R1 V C 00:00:00:00 00:00:04:00 00:00:00:00 00:00:04:00\n\
                       002  R1 V C 00:00:00:00 00:00:04:00 00:00:02:00 00:00:06:00\n";
        let doc = parse_edl(overlap, Rational::FPS_25).unwrap();
        assert!(doc.to_tracks(&map(&[("R1", "a")]), 1, 1).is_err());
        // FCM contradictorio con la tasa y tasa no CMX.
        assert!(
            parse_edl(
                "FCM: DROP FRAME\n001 R1 V C 00:00:00:00 00:00:01:00 00:00:00:00 00:00:01:00\n",
                Rational::FPS_25
            )
            .is_err()
        );
        assert!(parse_edl(ok, Rational { num: 48, den: 1 }).is_err());
        // Evento mal formado / rango invertido / vacío.
        assert!(parse_edl("001 R1 V C 00:00:00:00\n", Rational::FPS_25).is_err());
        assert!(
            parse_edl(
                "001 R1 V C 00:00:02:00 00:00:01:00 00:00:00:00 00:00:01:00\n",
                Rational::FPS_25
            )
            .is_err()
        );
        assert!(parse_edl("", Rational::FPS_25).is_err());
        assert!(parse_edl("TITLE: solo titulo\n", Rational::FPS_25).is_err());
        assert!(parse_edl_bytes(&[0xff, 0xfe, 0x00], Rational::FPS_25).is_err());
        assert!(parse_edl_bytes(&vec![b'x'; MAX_EDL_BYTES + 1], Rational::FPS_25).is_err());
    }

    #[test]
    fn canales_compuestos_y_mapeo_por_clip_name() {
        let edl = "001  AX       B     C        00:00:00:00 00:00:02:00 00:00:00:00 00:00:02:00\n\
                   * FROM CLIP NAME: toma.mov\n";
        let doc = parse_edl(edl, Rational::FPS_25).unwrap();
        let (tracks, report) = doc
            .to_tracks(&map(&[("toma.mov", "asset-toma")]), 5, 50)
            .unwrap();
        assert_eq!(tracks.len(), 3); // V + A1 + A2
        assert!(
            tracks
                .iter()
                .all(|t| t.clips.len() == 1 && t.clips[0].asset_id == "asset-toma")
        );
        assert!(
            report
                .issues
                .iter()
                .any(|i| i.kind == FidelityKind::ChannelExpansion)
        );
    }

    fn tc25(frame: u64) -> String {
        format!(
            "{:02}:{:02}:{:02}:{:02}",
            frame / 25 / 3600,
            frame / 25 / 60 % 60,
            frame / 25 % 60,
            frame % 25
        )
    }

    #[test]
    fn propiedad_edls_generados_reconstruyen_rangos_exactos() {
        // LCG determinista: secuencias válidas aleatorias a 25 fps deben
        // reconstruir start/frames/source exactos, con huecos incluidos.
        let mut state = 0x9e3779b97f4a7c15u64;
        let mut rnd = move || {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (state >> 33) as u32
        };
        for _ in 0..200 {
            let n = 1 + rnd() % 12;
            let mut record = 25 * 3600; // origen 01:00:00:00
            let mut origin = None;
            let mut expected = Vec::new();
            let mut text = String::from("TITLE: PROP\nFCM: NON-DROP FRAME\n");
            for i in 0..n {
                let gap = u64::from(rnd() % 50);
                let len = 1 + u64::from(rnd() % 250);
                let src = u64::from(rnd() % 100_000);
                record += gap;
                text += &format!(
                    "{:03}  R{} V C {} {} {} {}\n",
                    i + 1,
                    i % 3,
                    tc25(src),
                    tc25(src + len),
                    tc25(record),
                    tc25(record + len)
                );
                // El origen se normaliza al primer evento (hueco inicial incluido).
                let origin = *origin.get_or_insert(record);
                expected.push((record - origin, len, src * (SR / 25)));
                record += len;
            }
            let doc = parse_edl(&text, Rational::FPS_25).unwrap();
            let (tracks, report) = doc
                .to_tracks(&map(&[("R0", "a"), ("R1", "b"), ("R2", "c")]), 1, 1)
                .unwrap();
            assert!(report.is_lossless(), "{:?}", report.issues);
            let got: Vec<_> = tracks[0]
                .clips
                .iter()
                .map(|c| (c.start_frame, c.frames, c.source_start))
                .collect();
            assert_eq!(got, expected);
        }
    }

    #[test]
    fn corrupto_nunca_panico() {
        // Mutaciones deterministas de un EDL válido + bytes aleatorios:
        // parsear y convertir puede dar Err, nunca panic.
        let base = b"TITLE: X\nFCM: DROP FRAME\n001  REEL1 V D 010 00:00:00;00 00:00:04;00 01:00:00;00 01:00:04;00\n* FROM CLIP NAME: a.mov\n002 REEL2 A2 C 00:01:00;02 00:01:04;02 01:00:04;00 01:00:08;00\n";
        let mut state = 0x12345678abcdefu64;
        let mut rnd = move || {
            state = state
                .wrapping_mul(2862933555777941757)
                .wrapping_add(3037000493);
            (state >> 33) as u32
        };
        for _ in 0..3000 {
            let mut bytes = base.to_vec();
            for _ in 0..(rnd() % 24) {
                let i = (rnd() as usize) % bytes.len();
                bytes[i] = (rnd() % 256) as u8;
            }
            if rnd() % 3 == 0 {
                bytes.truncate((rnd() as usize) % (bytes.len() + 1));
            }
            if let Ok(doc) = parse_edl_bytes(&bytes, Rational::FPS_29_97) {
                let _ = doc.to_tracks(&map(&[("REEL1", "a"), ("REEL2", "b")]), 1, 1);
                for e in &doc.events {
                    let _ = (e.source_frames(), e.record_frames(), e.is_zero_marker());
                }
            }
            let random: Vec<u8> = (0..(rnd() % 512)).map(|_| (rnd() % 256) as u8).collect();
            let _ = parse_edl_bytes(&random, Rational::FPS_25);
        }
    }
}
