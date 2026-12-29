//! Subtítulos SRT/WebVTT/TTML completos: ida y vuelta, QC de legibilidad
//! y temporización por pausas (DSP, sin ASR ni IA).
//!
//! Modelo: tiempos exactos en milisegundos (`i64`), texto por líneas y
//! tramos (`Span`) con estilo en línea, ajustes de posición por cue y
//! bloques VTT `NOTE`/`STYLE`/`REGION` preservados tal cual.
//!
//! Garantías de ida y vuelta (probadas abajo):
//! - SRT → modelo → SRT y VTT → modelo → VTT conservan tiempos al
//!   milisegundo, multilínea, negrita/cursiva/subrayado/tachado, color,
//!   alineación `{\anN}`, posición `{\pos(x,y)}`, coordenadas SRT
//!   `X1:/Y1:…`, identificador VTT, ajustes VTT
//!   (`align/line/position/size/vertical/region`), clases `<c.…>`,
//!   voz `<v …>`, cabecera y bloques `NOTE/STYLE/REGION`.
//! - BOM, CRLF/CR y falta de salto final se aceptan al leer; al escribir
//!   se emite LF y salto final (normalización declarada).
//! - Cruce de formatos, pérdidas declaradas: SRT no tiene id, ajustes
//!   VTT, clases ni voz (se descartan al escribir SRT); VTT no tiene
//!   `{\anN}`/`{\pos}`/coordenadas SRT (se descartan al escribir VTT).
//!   El color cruza como clase `color-rrggbb` en VTT y vuelve a
//!   `<font color>` en SRT. `face`/`size` de `<font>` no se modelan.
//! - Etiquetas en línea no soportadas son error con número de línea,
//!   nunca descarte silencioso.
//!
//! La legibilidad (CPS, duración, líneas, huecos) se evalúa con `qc` y
//! las correcciones se devuelven como `Proposal` revisables: nada se
//! aplica sin que la persona acepte la propuesta.
use super::*;
use douno_core::Rational;

pub const MAX_BYTES: usize = 1_048_576;
pub const MAX_CUES: usize = 4096;
const MAX_CUE_CHARS: usize = 4096;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// `#rrggbb` en minúsculas.
    pub color: Option<String>,
    /// Clases VTT `<c.uno.dos>` sin el punto inicial.
    pub class: Option<String>,
    /// Voz VTT `<v Nombre>`.
    pub voice: Option<String>,
}
impl Span {
    pub fn plain(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Default::default() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub align: Option<String>,
    pub line: Option<String>,
    pub position: Option<String>,
    pub size: Option<String>,
    pub vertical: Option<String>,
    pub region: Option<String>,
    /// Alineación ASS/SRT `{\an1}`…`{\an9}`.
    pub srt_align: Option<u8>,
    /// Posición ASS/SRT `{\pos(x,y)}`.
    pub srt_pos: Option<(i32, i32)>,
    /// Coordenadas SRT tras los tiempos, p. ej. `X1:10 X2:600 Y1:50 Y2:100`.
    pub srt_coords: Option<String>,
    /// Alto de la región TTML (`tts:extent` segunda componente); el ancho
    /// vive en `size`, el origen en `position`/`line`.
    pub ttml_height: Option<String>,
    /// `tts:displayAlign` de la región TTML (`before`/`center`/`after`).
    pub ttml_display_align: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubCue {
    pub id: Option<String>,
    pub start_ms: i64,
    pub end_ms: i64,
    pub settings: Settings,
    pub lines: Vec<Vec<Span>>,
}
impl SubCue {
    pub fn plain_lines(&self) -> Vec<String> {
        self.lines.iter().map(|l| l.iter().map(|s| s.text.as_str()).collect()).collect()
    }
    pub fn plain_text(&self) -> String {
        self.plain_lines().join("\n")
    }
    /// Caracteres visibles (sin etiquetas), espacios incluidos, sin saltos.
    pub fn char_count(&self) -> usize {
        self.plain_lines().iter().map(|l| l.chars().count()).sum()
    }
    pub fn duration_ms(&self) -> i64 {
        self.end_ms - self.start_ms
    }
    /// Caracteres por segundo × 1000, entero exacto.
    pub fn cps_milli(&self) -> i64 {
        let d = self.duration_ms();
        if d <= 0 {
            return i64::MAX;
        }
        (self.char_count() as i64 * 1_000_000) / d
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Document {
    /// Líneas de cabecera VTT tras `WEBVTT` (metadatos), sin la firma.
    pub header: Vec<String>,
    /// Bloques VTT `NOTE`/`STYLE`/`REGION` crudos. Su posición relativa
    /// a los cues no se preserva: se escriben antes del primer cue.
    pub blocks: Vec<String>,
    pub cues: Vec<SubCue>,
    /// Idioma del documento (`xml:lang` en TTML).
    pub lang: Option<String>,
    /// Elemento `<metadata>` de TTML serializado canónicamente
    /// (título, copyright, agentes…), preservado tal cual en la ida
    /// y vuelta TTML→TTML. En cruce a SRT/VTT se descarta, como el
    /// resto de pérdidas declaradas de cruce de formato.
    pub ttml_metadata: Option<String>,
}

// ---------- tiempos ----------

fn parse_num(s: &str) -> Result<i64> {
    if s.is_empty() || s.len() > 3 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Tiempo de subtítulo inválido".into());
    }
    Ok(s.parse()?)
}
fn parse_stamp(s: &str, vtt: bool) -> Result<i64> {
    let s = s.trim();
    let (hms, ms) = if vtt {
        s.split_once('.').ok_or("Tiempo VTT sin milisegundos")?
    } else {
        s.split_once([',', '.']).ok_or("Tiempo SRT sin milisegundos")?
    };
    if ms.len() != 3 || !ms.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Milisegundos de subtítulo inválidos".into());
    }
    let parts: Vec<&str> = hms.split(':').collect();
    let (h, m, sec) = match parts.as_slice() {
        [m, s] if vtt => (0i64, parse_num(m)?, parse_num(s)?),
        [h, m, s] => (parse_num(h)?, parse_num(m)?, parse_num(s)?),
        _ => return Err("Tiempo de subtítulo inválido".into()),
    };
    if !(0..60).contains(&m) || !(0..60).contains(&sec) || h < 0 || h > 999 {
        return Err("Tiempo de subtítulo fuera de rango".into());
    }
    Ok(((h * 60 + m) * 60 + sec) * 1000 + ms.parse::<i64>()?)
}
fn stamp(ms: i64, vtt: bool) -> String {
    format!(
        "{:02}:{:02}:{:02}{}{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        if vtt { '.' } else { ',' },
        ms % 1000
    )
}
/// Milisegundos → fotograma, redondeo mitad-hacia-arriba, racional exacto.
pub fn ms_to_frame(ms: i64, fps: Rational) -> Result<i64> {
    if fps.num == 0 || fps.den == 0 {
        return Err("Frecuencia de fotogramas inválida".into());
    }
    let den = i128::from(fps.den) * 1000;
    Ok(((i128::from(ms) * i128::from(fps.num) + den / 2) / den).try_into()?)
}
/// Fotograma → milisegundos, redondeo mitad-hacia-arriba, racional exacto.
pub fn frame_to_ms(frame: i64, fps: Rational) -> Result<i64> {
    if fps.num == 0 || fps.den == 0 {
        return Err("Frecuencia de fotogramas inválida".into());
    }
    let num = i128::from(fps.num);
    Ok(((i128::from(frame) * 1000 * i128::from(fps.den) + num / 2) / num).try_into()?)
}

// ---------- entidades y etiquetas en línea ----------

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let Some(end) = tail.find(';').filter(|e| *e <= 12) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let ent = &tail[1..end];
        let decoded = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            _ => ent
                .strip_prefix("#x")
                .or_else(|| ent.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}
fn encode_text(s: &str, vtt: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{a0}' if vtt => out.push_str("&nbsp;"),
            _ => out.push(c),
        }
    }
    out
}
fn normalize_color(v: &str) -> Option<String> {
    let hex = v.strip_prefix('#')?;
    if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(format!("#{}", hex.to_ascii_lowercase()))
    } else if hex.len() == 3 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(format!(
            "#{}",
            hex.chars().flat_map(|c| [c, c]).collect::<String>().to_ascii_lowercase()
        ))
    } else {
        None
    }
}

#[derive(Clone, Default)]
struct Style {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    color: Option<String>,
    class: Option<String>,
    voice: Option<String>,
}

/// Analiza una línea con etiquetas. Devuelve tramos y, si aparece al
/// principio, la alineación/posición ASS `{\anN}` / `{\pos(x,y)}`.
fn parse_line(
    raw: &str,
    line_no: usize,
) -> Result<(Vec<Span>, Option<u8>, Option<(i32, i32)>)> {
    let mut rest = raw.trim();
    let mut align = None;
    let mut pos = None;
    while let Some((tag, after)) = rest.strip_prefix("{\\").and_then(|r| r.split_once('}')) {
        if let Some(n) = tag.strip_prefix("an") {
            align = Some(
                n.parse::<u8>()
                    .ok()
                    .filter(|n| (1..=9).contains(n))
                    .ok_or_else(|| format!("Línea {line_no}: alineación ASS inválida"))?,
            );
        } else if let Some(p) = tag.strip_prefix("pos(").and_then(|p| p.strip_suffix(')')) {
            let (x, y) = p
                .split_once(',')
                .ok_or_else(|| format!("Línea {line_no}: posición ASS inválida"))?;
            pos = Some((
                x.trim().parse().map_err(|_| format!("Línea {line_no}: posición ASS inválida"))?,
                y.trim().parse().map_err(|_| format!("Línea {line_no}: posición ASS inválida"))?,
            ));
        } else {
            return Err(format!("Línea {line_no}: anulación ASS no soportada {{\\{tag}}}").into());
        }
        rest = after.trim_start();
    }
    let mut spans: Vec<Span> = Vec::new();
    let mut stack: Vec<(String, Style)> = Vec::new();
    let mut cur = Style::default();
    let mut text = String::new();
    fn flush(spans: &mut Vec<Span>, text: &mut String, cur: &Style) {
        if !text.is_empty() {
            spans.push(Span {
                text: decode_entities(text),
                bold: cur.bold,
                italic: cur.italic,
                underline: cur.underline,
                strike: cur.strike,
                color: cur.color.clone(),
                class: cur.class.clone(),
                voice: cur.voice.clone(),
            });
            text.clear();
        }
    }
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '<' {
            text.push(c);
            continue;
        }
        let mut tag = String::new();
        let mut closed = false;
        for c in chars.by_ref() {
            if c == '>' {
                closed = true;
                break;
            }
            tag.push(c);
            if tag.len() > 128 {
                break;
            }
        }
        if !closed {
            return Err(format!("Línea {line_no}: etiqueta sin cerrar").into());
        }
        let tag = tag.trim();
        if let Some(name) = tag.strip_prefix('/') {
            let name = name.trim().to_ascii_lowercase();
            flush(&mut spans, &mut text, &cur);
            match stack.iter().rposition(|(n, _)| *n == name) {
                Some(at) => {
                    cur = stack[at].1.clone();
                    stack.truncate(at);
                }
                None => {
                    return Err(format!("Línea {line_no}: cierre </{name}> sin apertura").into())
                }
            }
            continue;
        }
        let (name, arg) = match tag.find(|c: char| c.is_whitespace() || c == '.') {
            Some(at) => (
                tag[..at].to_ascii_lowercase(),
                Some(tag[at..].to_string()),
            ),
            None => (tag.to_ascii_lowercase(), None),
        };
        flush(&mut spans, &mut text, &cur);
        stack.push((name.clone(), cur.clone()));
        match name.as_str() {
            "b" => cur.bold = true,
            "i" => cur.italic = true,
            "u" => cur.underline = true,
            "s" => cur.strike = true,
            "font" => {
                let a = arg.unwrap_or_default();
                if let Some(at) = a.to_ascii_lowercase().find("color=") {
                    let v = a[at + 6..].trim().trim_matches(['"', '\'']);
                    let v = v.split_whitespace().next().unwrap_or("").trim_matches(['"', '\'']);
                    cur.color = Some(
                        normalize_color(v)
                            .ok_or_else(|| format!("Línea {line_no}: color inválido"))?,
                    );
                }
            }
            "c" => {
                let classes = arg
                    .map(|raw| raw.trim_start_matches('.').to_string())
                    .unwrap_or_default();
                let mut rest_classes = Vec::new();
                for cl in classes.split('.').filter(|c| !c.is_empty()) {
                    match cl
                        .strip_prefix("color-")
                        .and_then(|h| normalize_color(&format!("#{h}")))
                    {
                        Some(color) => cur.color = Some(color),
                        None => rest_classes.push(cl),
                    }
                }
                if !rest_classes.is_empty() {
                    cur.class = Some(rest_classes.join("."));
                }
            }
            "v" => {
                let name = arg.map(|a| a.trim().to_string()).unwrap_or_default();
                if name.is_empty() || name.chars().any(|c| c.is_control()) {
                    return Err(format!("Línea {line_no}: voz VTT inválida").into());
                }
                cur.voice = Some(decode_entities(&name));
            }
            _ => return Err(format!("Línea {line_no}: etiqueta <{name}> no soportada").into()),
        }
    }
    flush(&mut spans, &mut text, &cur);
    if spans.is_empty() {
        spans.push(Span::plain(""));
    }
    Ok((spans, align, pos))
}
fn write_line(spans: &[Span], vtt: bool) -> String {
    let mut out = String::new();
    for s in spans {
        let mut open = String::new();
        let mut close = String::new();
        if vtt {
            if let Some(voice) = &s.voice {
                open += &format!("<v {}>", encode_text(voice, true));
                close = "</v>".into();
            }
            let mut classes: Vec<String> = s.class.iter().cloned().collect();
            if let Some(color) = &s.color {
                classes.push(format!("color-{}", &color[1..]));
            }
            if !classes.is_empty() {
                open += &format!("<c.{}>", classes.join("."));
                close = format!("</c>{close}");
            }
        } else if let Some(color) = &s.color {
            open += &format!("<font color=\"{color}\">");
            close = "</font>".into();
        }
        for (on, tag) in [(s.bold, "b"), (s.italic, "i"), (s.underline, "u"), (s.strike, "s")] {
            if on {
                open += &format!("<{tag}>");
                close = format!("</{tag}>{close}");
            }
        }
        out += &open;
        out += &encode_text(&s.text, vtt);
        out += &close;
    }
    out
}

// ---------- análisis de documentos ----------

fn blocks_of(raw: &str) -> Result<Vec<(usize, Vec<String>)>> {
    if raw.len() > MAX_BYTES {
        return Err("Archivo de subtítulos demasiado grande".into());
    }
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut blocks = Vec::new();
    let mut cur: Vec<String> = Vec::new();
    let mut start = 1usize;
    for (i, line) in normalized.lines().enumerate() {
        if line.trim().is_empty() {
            if !cur.is_empty() {
                blocks.push((start, std::mem::take(&mut cur)));
            }
        } else {
            if cur.is_empty() {
                start = i + 1;
            }
            cur.push(line.to_string());
        }
    }
    if !cur.is_empty() {
        blocks.push((start, cur));
    }
    Ok(blocks)
}

fn parse_cue(
    id: Option<String>,
    timing: &str,
    text_lines: &[String],
    line_no: usize,
    vtt: bool,
) -> Result<SubCue> {
    let (a, rest) = timing
        .split_once("-->")
        .ok_or_else(|| format!("Línea {line_no}: faltan tiempos de subtítulo"))?;
    let mut parts = rest.trim().splitn(2, char::is_whitespace);
    let end_raw = parts.next().unwrap_or("");
    let extra = parts.next().unwrap_or("").trim();
    let start_ms = parse_stamp(a, vtt).map_err(|e| format!("Línea {line_no}: {e}"))?;
    let end_ms = parse_stamp(end_raw, vtt).map_err(|e| format!("Línea {line_no}: {e}"))?;
    if end_ms <= start_ms {
        return Err(format!("Línea {line_no}: el fin no supera el inicio").into());
    }
    let mut settings = Settings::default();
    if !extra.is_empty() {
        if vtt {
            for token in extra.split_whitespace() {
                let (key, value) = token
                    .split_once(':')
                    .ok_or_else(|| format!("Línea {line_no}: ajuste VTT inválido «{token}»"))?;
                if value.is_empty() || value.chars().any(|c| c.is_control()) {
                    return Err(format!("Línea {line_no}: ajuste VTT inválido «{token}»").into());
                }
                let slot = match key {
                    "align" => &mut settings.align,
                    "line" => &mut settings.line,
                    "position" => &mut settings.position,
                    "size" => &mut settings.size,
                    "vertical" => &mut settings.vertical,
                    "region" => &mut settings.region,
                    _ => {
                        return Err(
                            format!("Línea {line_no}: ajuste VTT no soportado «{key}»").into()
                        )
                    }
                };
                *slot = Some(value.to_string());
            }
        } else {
            settings.srt_coords = Some(extra.to_string());
        }
    }
    if text_lines.is_empty() {
        return Err(format!("Línea {line_no}: cue sin texto").into());
    }
    let mut lines = Vec::new();
    for (i, raw) in text_lines.iter().enumerate() {
        let (spans, align, pos) = parse_line(raw, line_no + 1 + i)?;
        if i == 0 {
            settings.srt_align = align;
            settings.srt_pos = pos;
        } else if align.is_some() || pos.is_some() {
            return Err(format!(
                "Línea {}: alineación ASS solo en la primera línea",
                line_no + 1 + i
            )
            .into());
        }
        lines.push(spans);
    }
    let cue = SubCue { id, start_ms, end_ms, settings, lines };
    if cue.char_count() > MAX_CUE_CHARS || cue.plain_text().trim().is_empty() {
        return Err(format!("Línea {line_no}: texto de subtítulo vacío o demasiado largo").into());
    }
    Ok(cue)
}

pub fn parse_srt(raw: &str) -> Result<Document> {
    let mut cues = Vec::new();
    for (line_no, block) in blocks_of(raw)? {
        let timing_at = if block[0].contains("-->") {
            0
        } else {
            if block[0].trim().parse::<u64>().is_err() {
                return Err(format!("Línea {line_no}: se esperaba número o tiempos SRT").into());
            }
            1
        };
        let timing = block
            .get(timing_at)
            .ok_or_else(|| format!("Línea {line_no}: faltan tiempos SRT"))?;
        cues.push(parse_cue(None, timing, &block[timing_at + 1..], line_no + timing_at, false)?);
        if cues.len() > MAX_CUES {
            return Err("Demasiados subtítulos".into());
        }
    }
    if cues.is_empty() {
        return Err("No hay subtítulos".into());
    }
    Ok(Document { header: vec![], blocks: vec![], cues, lang: None, ttml_metadata: None })
}

pub fn parse_vtt(raw: &str) -> Result<Document> {
    let blocks = blocks_of(raw)?;
    let Some((_, first)) = blocks.first() else {
        return Err("Archivo WebVTT vacío".into());
    };
    let signature = first[0]
        .strip_prefix("WEBVTT")
        .filter(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
        .ok_or("Falta la firma WEBVTT")?;
    let mut header: Vec<String> = Vec::new();
    if !signature.trim().is_empty() {
        header.push(signature.trim().to_string());
    }
    header.extend(first[1..].iter().cloned());
    let mut doc = Document { header, blocks: vec![], cues: vec![], lang: None, ttml_metadata: None };
    for (line_no, block) in blocks.into_iter().skip(1) {
        let head = block[0].trim();
        if head == "STYLE"
            || head == "REGION"
            || head == "NOTE"
            || head.starts_with("NOTE ")
            || head.starts_with("NOTE\t")
        {
            doc.blocks.push(block.join("\n"));
            continue;
        }
        let (id, timing_at) = if block[0].contains("-->") {
            (None, 0)
        } else if block.get(1).is_some_and(|l| l.contains("-->")) {
            if head.chars().any(|c| c.is_control()) {
                return Err(format!("Línea {line_no}: identificador VTT inválido").into());
            }
            (Some(head.to_string()), 1)
        } else {
            return Err(format!("Línea {line_no}: bloque VTT no reconocido").into());
        };
        doc.cues.push(parse_cue(
            id,
            &block[timing_at],
            &block[timing_at + 1..],
            line_no + timing_at,
            true,
        )?);
        if doc.cues.len() > MAX_CUES {
            return Err("Demasiados subtítulos".into());
        }
    }
    if doc.cues.is_empty() {
        return Err("No hay subtítulos".into());
    }
    Ok(doc)
}

/// Detecta el formato por la firma `WEBVTT` o por XML (TTML), con BOM
/// opcional; en otro caso asume SRT.
pub fn parse_auto(raw: &str) -> Result<Document> {
    let body = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    if body.starts_with("WEBVTT") {
        parse_vtt(raw)
    } else if body.trim_start().starts_with('<') {
        parse_ttml(raw)
    } else {
        parse_srt(raw)
    }
}

mod ttml;
pub use ttml::{parse_ttml, write_ttml};

pub fn write_srt(doc: &Document) -> String {
    let mut out = String::new();
    for (i, cue) in doc.cues.iter().enumerate() {
        out += &format!(
            "{}\n{} --> {}",
            i + 1,
            stamp(cue.start_ms, false),
            stamp(cue.end_ms, false)
        );
        if let Some(coords) = &cue.settings.srt_coords {
            out += &format!(" {coords}");
        }
        out += "\n";
        for (j, line) in cue.lines.iter().enumerate() {
            if j == 0 {
                if let Some(a) = cue.settings.srt_align {
                    out += &format!("{{\\an{a}}}");
                }
                if let Some((x, y)) = cue.settings.srt_pos {
                    out += &format!("{{\\pos({x},{y})}}");
                }
            }
            out += &write_line(line, false);
            out += "\n";
        }
        out += "\n";
    }
    out
}

pub fn write_vtt(doc: &Document) -> String {
    let mut out = String::from("WEBVTT\n");
    for line in &doc.header {
        out += line;
        out += "\n";
    }
    out += "\n";
    for block in &doc.blocks {
        out += block;
        out += "\n\n";
    }
    for cue in &doc.cues {
        if let Some(id) = &cue.id {
            out += id;
            out += "\n";
        }
        out += &format!("{} --> {}", stamp(cue.start_ms, true), stamp(cue.end_ms, true));
        let s = &cue.settings;
        for (key, value) in [
            ("align", &s.align),
            ("line", &s.line),
            ("position", &s.position),
            ("size", &s.size),
            ("vertical", &s.vertical),
            ("region", &s.region),
        ] {
            if let Some(value) = value {
                out += &format!(" {key}:{value}");
            }
        }
        out += "\n";
        for line in &cue.lines {
            out += &write_line(line, true);
            out += "\n";
        }
        out += "\n";
    }
    out
}

// ---------- puente con el modelo heredado (fotogramas) ----------

/// Convierte a cues heredados de fotogramas. El estilo/posición se
/// pierde (declarado) y las líneas se unen con un espacio, como hacía
/// el importador anterior. Rechaza solapamientos como el modelo viejo.
pub fn to_legacy(cues: &[SubCue], fps: Rational) -> Result<Vec<studio_tools::Cue>> {
    let mut out = Vec::new();
    let mut last_end = 0i64;
    for cue in cues {
        let start = ms_to_frame(cue.start_ms, fps)?;
        let end = ms_to_frame(cue.end_ms, fps)?;
        if start < last_end || end <= start {
            return Err("Revisa los tiempos, el orden y el texto de los subtítulos".into());
        }
        last_end = end;
        out.push(studio_tools::Cue { start, end, text: cue.plain_lines().join(" ") });
    }
    Ok(out)
}
pub fn from_legacy(cues: &[studio_tools::Cue], fps: Rational) -> Result<Vec<SubCue>> {
    cues.iter()
        .map(|c| {
            Ok(SubCue {
                id: None,
                start_ms: frame_to_ms(c.start, fps)?,
                end_ms: frame_to_ms(c.end, fps)?,
                settings: Settings::default(),
                lines: vec![vec![Span::plain(c.text.clone())]],
            })
        })
        .collect()
}

// ---------- legibilidad: QC y propuestas revisables ----------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    /// Caracteres por segundo máximos (20 = lectura adulta habitual).
    pub max_cps: f64,
    pub min_duration_ms: i64,
    pub max_duration_ms: i64,
    pub max_lines: usize,
    pub max_chars_per_line: usize,
    /// Hueco mínimo entre cues consecutivos.
    pub min_gap_ms: i64,
}
impl Default for Rules {
    fn default() -> Self {
        Self {
            max_cps: 20.0,
            min_duration_ms: 833,
            max_duration_ms: 7000,
            max_lines: 2,
            max_chars_per_line: 42,
            min_gap_ms: 80,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum IssueKind {
    TooFast { cps_milli: i64, limit_milli: i64 },
    TooShort { duration_ms: i64, limit_ms: i64 },
    TooLong { duration_ms: i64, limit_ms: i64 },
    TooManyLines { lines: usize, limit: usize },
    LineTooLong { line: usize, chars: usize, limit: usize },
    GapTooSmall { gap_ms: i64, limit_ms: i64 },
    Overlap { with: usize, overlap_ms: i64 },
}
#[derive(Clone, Debug, PartialEq)]
pub struct Issue {
    pub cue: usize,
    pub kind: IssueKind,
}

pub fn qc(cues: &[SubCue], rules: &Rules) -> Vec<Issue> {
    let mut issues = Vec::new();
    for (i, cue) in cues.iter().enumerate() {
        let limit_milli = (rules.max_cps * 1000.0).round() as i64;
        if cue.cps_milli() > limit_milli {
            issues.push(Issue {
                cue: i,
                kind: IssueKind::TooFast { cps_milli: cue.cps_milli(), limit_milli },
            });
        }
        if cue.duration_ms() < rules.min_duration_ms {
            issues.push(Issue {
                cue: i,
                kind: IssueKind::TooShort {
                    duration_ms: cue.duration_ms(),
                    limit_ms: rules.min_duration_ms,
                },
            });
        }
        if cue.duration_ms() > rules.max_duration_ms {
            issues.push(Issue {
                cue: i,
                kind: IssueKind::TooLong {
                    duration_ms: cue.duration_ms(),
                    limit_ms: rules.max_duration_ms,
                },
            });
        }
        if cue.lines.len() > rules.max_lines {
            issues.push(Issue {
                cue: i,
                kind: IssueKind::TooManyLines { lines: cue.lines.len(), limit: rules.max_lines },
            });
        }
        for (j, line) in cue.plain_lines().iter().enumerate() {
            let chars = line.chars().count();
            if chars > rules.max_chars_per_line {
                issues.push(Issue {
                    cue: i,
                    kind: IssueKind::LineTooLong { line: j, chars, limit: rules.max_chars_per_line },
                });
            }
        }
        if let Some(next) = cues.get(i + 1) {
            let gap = next.start_ms - cue.end_ms;
            if gap < 0 {
                issues.push(Issue {
                    cue: i,
                    kind: IssueKind::Overlap { with: i + 1, overlap_ms: -gap },
                });
            } else if gap < rules.min_gap_ms {
                issues.push(Issue {
                    cue: i,
                    kind: IssueKind::GapTooSmall { gap_ms: gap, limit_ms: rules.min_gap_ms },
                });
            }
        }
    }
    issues
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProposalKind {
    ExtendEnd { to_ms: i64 },
    TrimEnd { to_ms: i64 },
    Rewrap { lines: Vec<String> },
    Split { first: Box<SubCue>, second: Box<SubCue> },
}
#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    pub cue: usize,
    pub kind: ProposalKind,
    /// Motivo legible para que la persona decida.
    pub reason: String,
}

fn needed_ms(cue: &SubCue, rules: &Rules) -> i64 {
    let by_cps = (cue.char_count() as f64 * 1000.0 / rules.max_cps).ceil() as i64;
    by_cps.max(rules.min_duration_ms)
}
fn wrap_plain(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        if cur.is_empty() {
            cur = word.to_string();
        } else if cur.chars().count() + 1 + word.chars().count() <= width {
            cur.push(' ');
            cur.push_str(word);
        } else {
            lines.push(std::mem::take(&mut cur));
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}
fn split_cue(cue: &SubCue, rules: &Rules) -> Option<(SubCue, SubCue)> {
    let plain = cue.plain_lines().join(" ");
    let words: Vec<&str> = plain.split_whitespace().collect();
    if words.len() < 2 {
        return None;
    }
    let total: usize = words.iter().map(|w| w.chars().count()).sum();
    let mut acc = 0usize;
    let mut at = 1usize;
    for (i, w) in words.iter().enumerate().take(words.len() - 1) {
        acc += w.chars().count();
        if acc * 2 >= total {
            at = i + 1;
            break;
        }
        at = i + 2;
    }
    let first_text = words[..at].join(" ");
    let second_text = words[at..].join(" ");
    let first_chars = first_text.chars().count() as i64;
    let second_chars = second_text.chars().count() as i64;
    let usable = cue.duration_ms() - rules.min_gap_ms;
    if usable < 2 * rules.min_duration_ms {
        return None;
    }
    let first_dur = (usable * first_chars / (first_chars + second_chars).max(1))
        .clamp(rules.min_duration_ms, usable - rules.min_duration_ms);
    let mk = |text: &str, start: i64, end: i64| SubCue {
        id: None,
        start_ms: start,
        end_ms: end,
        settings: cue.settings.clone(),
        lines: wrap_plain(text, rules.max_chars_per_line)
            .into_iter()
            .map(|l| vec![Span::plain(l)])
            .collect(),
    };
    Some((
        mk(&first_text, cue.start_ms, cue.start_ms + first_dur),
        mk(&second_text, cue.start_ms + first_dur + rules.min_gap_ms, cue.end_ms),
    ))
}

/// Propuestas deterministas y revisables; no modifica los cues.
pub fn propose(cues: &[SubCue], rules: &Rules) -> Vec<Proposal> {
    let mut out = Vec::new();
    for (i, cue) in cues.iter().enumerate() {
        let need = needed_ms(cue, rules);
        if cue.duration_ms() < need {
            let room_end = cues
                .get(i + 1)
                .map(|n| n.start_ms - rules.min_gap_ms)
                .unwrap_or(i64::MAX);
            let target = (cue.start_ms + need.min(rules.max_duration_ms)).min(room_end);
            if target > cue.end_ms {
                out.push(Proposal {
                    cue: i,
                    kind: ProposalKind::ExtendEnd { to_ms: target },
                    reason: format!(
                        "Duración {} ms insuficiente para {} caracteres a {:.0} CPS; alargar a {} ms",
                        cue.duration_ms(),
                        cue.char_count(),
                        rules.max_cps,
                        target - cue.start_ms
                    ),
                });
            } else if let Some((first, second)) = split_cue(cue, rules) {
                out.push(Proposal {
                    cue: i,
                    kind: ProposalKind::Split { first: Box::new(first), second: Box::new(second) },
                    reason: "Sin hueco para alargar; partir en dos cues".into(),
                });
            }
        }
        if let Some(next) = cues.get(i + 1) {
            let gap = next.start_ms - cue.end_ms;
            if gap < rules.min_gap_ms {
                let to = next.start_ms - rules.min_gap_ms;
                if to - cue.start_ms >= rules.min_duration_ms {
                    out.push(Proposal {
                        cue: i,
                        kind: ProposalKind::TrimEnd { to_ms: to },
                        reason: format!(
                            "Hueco de {gap} ms; recortar el fin para dejar {} ms",
                            rules.min_gap_ms
                        ),
                    });
                }
            }
        }
        let plain = cue.plain_lines();
        if plain.len() > rules.max_lines
            || plain.iter().any(|l| l.chars().count() > rules.max_chars_per_line)
        {
            let wrapped = wrap_plain(&plain.join(" "), rules.max_chars_per_line);
            if wrapped.len() <= rules.max_lines && wrapped != plain {
                out.push(Proposal {
                    cue: i,
                    kind: ProposalKind::Rewrap { lines: wrapped },
                    reason: format!(
                        "Repartir en líneas de hasta {} caracteres",
                        rules.max_chars_per_line
                    ),
                });
            } else if wrapped.len() > rules.max_lines
                && !out
                    .iter()
                    .any(|p| p.cue == i && matches!(p.kind, ProposalKind::Split { .. }))
            {
                if let Some((first, second)) = split_cue(cue, rules) {
                    out.push(Proposal {
                        cue: i,
                        kind: ProposalKind::Split {
                            first: Box::new(first),
                            second: Box::new(second),
                        },
                        reason: "El texto no cabe en las líneas permitidas; partir en dos cues"
                            .into(),
                    });
                }
            }
        }
    }
    out
}

// ---------- temporización por pausas (DSP, sin ASR) ----------

/// Tramos de actividad acústica en milisegundos desde PCM mono 48 kHz:
/// proxy de actividad, no reconocimiento de voz.
///
/// Tramos *finos* propios (ventana RMS de 10 ms, umbral adaptativo al
/// suelo, fusión de huecos <120 ms, padding de 30 ms), no los de
/// protección de `douno-voice-detect`: aquellos fusionan frases
/// separadas por <400 ms y la temporización por pausas perdía la
/// estructura interna — con diálogo de pausas irregulares un cue
/// nacía 680 ms antes de su frase, sobre la frase anterior (medido
/// con material exigente). El umbral es `max(0,004, 3×suelo)` con el
/// suelo en el percentil 20 de RMS por ventana, acotado a 0,008 (el
/// umbral histórico) para no volverse más sordo que antes en material
/// ruidoso ni dispararse con el suelo en material silencioso.
pub fn activity_spans_ms(pcm48k: &[f32]) -> Vec<(i64, i64)> {
    const WIN: usize = 480; // 10 ms a 48 kHz
    if pcm48k.len() < WIN {
        return Vec::new();
    }
    let rms: Vec<f64> = pcm48k
        .chunks(WIN)
        .filter(|w| w.len() == WIN)
        .map(|w| (w.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / WIN as f64).sqrt())
        .collect();
    let mut sorted = rms.clone();
    sorted.sort_by(f64::total_cmp);
    let suelo = sorted[sorted.len() / 5];
    let umbral = (3. * suelo).clamp(0.004, 0.008);
    let mut spans: Vec<(i64, i64)> = Vec::new();
    for (i, &r) in rms.iter().enumerate() {
        if r < umbral {
            continue;
        }
        let (start, end) = ((i * 10) as i64, ((i + 1) * 10) as i64);
        match spans.last_mut() {
            // Fusión de huecos <120 ms (respiración silábica), no de
            // pausas entre frases.
            Some(last) if start - last.1 < 120 => last.1 = end,
            _ => spans.push((start, end)),
        }
    }
    spans
        .into_iter()
        .filter(|(s, e)| e - s >= 80)
        .map(|(s, e)| ((s - 30).max(0), e + 30))
        .collect()
}

/// Asigna tiempos a textos ya escritos usando solo los tramos de
/// actividad y las pausas entre ellos. Cada texto entra al principio de
/// un tramo (o tras el cue anterior dentro del mismo tramo), dura lo
/// que piden las reglas de lectura y puede extenderse por la pausa
/// siguiente sin invadir el próximo tramo. Determinista y reversible.
pub fn time_texts(texts: &[&str], spans: &[(i64, i64)], rules: &Rules) -> Result<Vec<SubCue>> {
    if texts.is_empty() {
        return Err("No hay textos que temporizar".into());
    }
    if spans.is_empty() {
        return Err("No se detectó actividad acústica para temporizar".into());
    }
    let mut cues = Vec::new();
    let mut span_at = 0usize;
    let mut cursor = spans[0].0;
    for (idx, text) in texts.iter().enumerate() {
        // Reserva de tramos: si quedan tantos textos como tramos sin
        // consumir, cada texto toma su tramo (su frase) en vez de
        // empaquetarse en el tramo anterior. El empaquetado queda
        // para cuando hay más textos que tramos. Sin la reserva, con
        // pausas irregulares un cue nacía sobre la frase anterior
        // (medido con material exigente).
        if span_at < spans.len() && cursor > spans[span_at].0 + rules.min_gap_ms {
            let tramos_libres = spans.len() - span_at - 1;
            if texts.len() - idx == tramos_libres && tramos_libres > 0 {
                span_at += 1;
                cursor = cursor.max(spans[span_at].0);
            }
        }
        let plain = text.trim();
        if plain.is_empty() {
            return Err("Texto de subtítulo vacío".into());
        }
        let probe = SubCue {
            id: None,
            start_ms: 0,
            end_ms: 1,
            settings: Settings::default(),
            lines: vec![vec![Span::plain(plain)]],
        };
        let need = needed_ms(&probe, rules).min(rules.max_duration_ms);
        loop {
            let Some(&(span_start, span_end)) = spans.get(span_at) else {
                return Err("La actividad acústica no alcanza para todos los textos".into());
            };
            let start = cursor.max(span_start);
            let limit = spans
                .get(span_at + 1)
                .map(|next| next.0 - rules.min_gap_ms)
                .unwrap_or(span_end + 1000);
            // El cue debe nacer sobre actividad sustancial: o su
            // duración mínima cabe (casi) dentro del tramo, o el
            // solape con el tramo es ≥40 % de esa duración (frase
            // corta entre frases: nace en su frase y se extiende).
            // Sin esto, un texto más se empaquetaba en la pausa larga
            // tras el tramo (medido con material exigente: cue en
            // 2063 ms con la frase en 3790 ms); extenderse por la
            // pausa al final sí está permitido, empezar en ella no.
            let cabe = start + rules.min_duration_ms <= limit
                && start + rules.min_duration_ms <= span_end + rules.min_gap_ms;
            let nace_en_actividad =
                start < span_end && (span_end - start) * 5 >= rules.min_duration_ms * 2;
            if cabe || nace_en_actividad {
                let end = (start + need).min(limit.max(start + rules.min_duration_ms));
                cues.push(SubCue {
                    id: None,
                    start_ms: start,
                    end_ms: end,
                    settings: Settings::default(),
                    lines: wrap_plain(plain, rules.max_chars_per_line)
                        .into_iter()
                        .map(|l| vec![Span::plain(l)])
                        .collect(),
                });
                cursor = end + rules.min_gap_ms;
                if cursor >= span_end {
                    span_at += 1;
                    if let Some(next) = spans.get(span_at) {
                        cursor = cursor.max(next.0);
                    }
                }
                break;
            }
            span_at += 1;
            if let Some(next) = spans.get(span_at) {
                cursor = next.0;
            }
        }
    }
    Ok(cues)
}

/// Propuesta de ajuste: mueve inicios/fines a los bordes de actividad
/// más cercanos dentro de `window_ms` (las pausas mandan). Devuelve los
/// cues ajustados y cuántos bordes se movieron.
pub fn snap_to_pauses(
    cues: &[SubCue],
    spans: &[(i64, i64)],
    window_ms: i64,
) -> (Vec<SubCue>, usize) {
    let mut moved = 0usize;
    let mut out: Vec<SubCue> = cues.to_vec();
    for i in 0..out.len() {
        let prev_end = if i == 0 { 0 } else { out[i - 1].end_ms };
        if let Some(&(s, _)) = spans
            .iter()
            .filter(|(s, _)| (s - out[i].start_ms).abs() <= window_ms && *s >= prev_end)
            .min_by_key(|(s, _)| (s - out[i].start_ms).abs())
        {
            if s != out[i].start_ms && s < out[i].end_ms {
                out[i].start_ms = s;
                moved += 1;
            }
        }
        let next_start = cues.get(i + 1).map(|n| n.start_ms).unwrap_or(i64::MAX);
        if let Some(&(_, e)) = spans
            .iter()
            .filter(|(_, e)| (e - out[i].end_ms).abs() <= window_ms && *e <= next_start)
            .min_by_key(|(_, e)| (e - out[i].end_ms).abs())
        {
            if e != out[i].end_ms && e > out[i].start_ms {
                out[i].end_ms = e;
                moved += 1;
            }
        }
    }
    (out, moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRT: &str = "\u{feff}1\r\n00:00:01,001 --> 00:00:03,500 X1:10 X2:600 Y1:50 Y2:100\r\n{\\an8}Hola <b>mundo</b> &amp; <i>más</i>\r\nsegunda línea\r\n\r\n2\r\n00:00:04,000 --> 00:00:06,250\r\n{\\pos(320,240)}<font color=\"#FF8800\">Color</font> y <u>sub</u> <s>tachado</s>\r\n\r\n3\r\n01:02:03,004 --> 01:02:05,000\r\nFin &lt;sin etiqueta&gt;\r\n";
    const VTT: &str = "WEBVTT - título\nKind: captions\nLanguage: es\n\nNOTE\ncomentario\n\nSTYLE\n::cue { color: lime }\n\nREGION\nid:fred\nwidth:40%\n\nintro\n00:01.001 --> 00:03.500 align:center line:90% position:50% size:80% region:fred\n<v Mau>Hola <c.destacado>mundo</c></v> &nbsp; <b>más</b>\nsegunda línea\n\n00:00:04.000 --> 00:00:06.250 vertical:rl\n<c.color-ff8800>Color</c> y <u>sub</u>\n";

    #[test]
    fn srt_round_trip_exact() {
        let doc = parse_srt(SRT).unwrap();
        assert_eq!(doc.cues.len(), 3);
        assert_eq!((doc.cues[0].start_ms, doc.cues[0].end_ms), (1001, 3500));
        assert_eq!(doc.cues[0].settings.srt_align, Some(8));
        assert_eq!(
            doc.cues[0].settings.srt_coords.as_deref(),
            Some("X1:10 X2:600 Y1:50 Y2:100")
        );
        assert_eq!(doc.cues[0].plain_lines(), ["Hola mundo & más", "segunda línea"]);
        assert!(doc.cues[0].lines[0].iter().any(|s| s.bold && s.text == "mundo"));
        assert_eq!(doc.cues[1].settings.srt_pos, Some((320, 240)));
        assert_eq!(doc.cues[1].lines[0][0].color.as_deref(), Some("#ff8800"));
        assert_eq!(doc.cues[2].start_ms, 3_723_004);
        assert_eq!(doc.cues[2].plain_text(), "Fin <sin etiqueta>");
        let written = write_srt(&doc);
        assert!(written.contains("00:00:01,001 --> 00:00:03,500"));
        assert_eq!(parse_srt(&written).unwrap(), doc);
        assert_eq!(write_srt(&parse_srt(&written).unwrap()), written);
    }

    #[test]
    fn vtt_round_trip_exact() {
        let doc = parse_vtt(VTT).unwrap();
        assert_eq!(doc.header, ["- título", "Kind: captions", "Language: es"]);
        assert_eq!(doc.blocks.len(), 3);
        assert_eq!(doc.cues[0].id.as_deref(), Some("intro"));
        assert_eq!((doc.cues[0].start_ms, doc.cues[0].end_ms), (1001, 3500));
        assert_eq!(doc.cues[0].settings.align.as_deref(), Some("center"));
        assert_eq!(doc.cues[0].settings.line.as_deref(), Some("90%"));
        assert_eq!(doc.cues[0].settings.region.as_deref(), Some("fred"));
        assert_eq!(doc.cues[0].lines[0][0].voice.as_deref(), Some("Mau"));
        assert!(doc.cues[0]
            .lines[0]
            .iter()
            .any(|s| s.class.as_deref() == Some("destacado")));
        assert_eq!(doc.cues[1].settings.vertical.as_deref(), Some("rl"));
        assert_eq!(doc.cues[1].lines[0][0].color.as_deref(), Some("#ff8800"));
        let written = write_vtt(&doc);
        assert_eq!(parse_vtt(&written).unwrap(), doc);
        assert_eq!(write_vtt(&parse_vtt(&written).unwrap()), written);
    }

    #[test]
    fn cross_format_declared_losses() {
        let doc = parse_srt(SRT).unwrap();
        let via_vtt = parse_vtt(&write_vtt(&doc)).unwrap();
        assert_eq!(via_vtt.cues[1].lines[0][0].color.as_deref(), Some("#ff8800"));
        assert_eq!(via_vtt.cues[0].settings.srt_align, None);
        let back = parse_srt(&write_srt(&via_vtt)).unwrap();
        assert_eq!(back.cues[0].plain_text(), doc.cues[0].plain_text());
        assert_eq!(back.cues[1].lines[0][0].color.as_deref(), Some("#ff8800"));
        let doc = parse_vtt(VTT).unwrap();
        let via_srt = parse_srt(&write_srt(&doc)).unwrap();
        assert_eq!(via_srt.cues[0].id, None);
        assert_eq!(via_srt.cues[0].plain_lines(), doc.cues[0].plain_lines());
        assert_eq!(via_srt.cues[1].lines[0][0].color.as_deref(), Some("#ff8800"));
        assert!(parse_auto(VTT).is_ok() && parse_auto(SRT).is_ok());
    }

    #[test]
    fn rejects_broken_input_with_line_numbers() {
        assert!(parse_srt("1\n00:00:02,000 --> 00:00:01,000\nAl revés\n").is_err());
        assert!(parse_srt("1\n00:60:00,000 --> 01:00:03,000\nMal\n").is_err());
        assert!(parse_srt("1\n00:00:01,000 --> 00:00:02,000\n<marquee>no</marquee>\n").is_err());
        assert!(parse_srt("basura sin tiempos\n").is_err());
        assert!(parse_srt("").is_err());
        assert!(parse_vtt("00:01.000 --> 00:02.000\nSin firma\n").is_err());
        assert!(parse_vtt("WEBVTT\n\n00:01.000 --> 00:02.000 inventado:si\nHola\n").is_err());
        let err = parse_srt("1\n00:00:01,000 --> 00:00:02,000\n<blink>x</blink>\n").unwrap_err();
        assert!(err.to_string().contains("Línea 3"), "{err}");
    }

    #[test]
    fn frame_ms_exact_rational() {
        let fps = Rational { num: 30000, den: 1001 };
        assert_eq!(ms_to_frame(1001, fps).unwrap(), 30);
        assert_eq!(frame_to_ms(30, fps).unwrap(), 1001);
        let fps25 = Rational { num: 25, den: 1 };
        for frame in [0, 1, 25, 90_000] {
            assert_eq!(ms_to_frame(frame_to_ms(frame, fps25).unwrap(), fps25).unwrap(), frame);
        }
        let doc = parse_srt(SRT).unwrap();
        let legacy = to_legacy(&doc.cues, Rational { num: 30, den: 1 }).unwrap();
        assert_eq!(legacy[0].text, "Hola mundo & más segunda línea");
        let back = from_legacy(&legacy, Rational { num: 30, den: 1 }).unwrap();
        assert_eq!(back[0].start_ms, 1000);
    }

    fn cue(start: i64, end: i64, text: &str) -> SubCue {
        SubCue {
            id: None,
            start_ms: start,
            end_ms: end,
            settings: Settings::default(),
            lines: text.split('\n').map(|l| vec![Span::plain(l)]).collect(),
        }
    }

    #[test]
    fn qc_and_revisable_proposals() {
        let rules = Rules::default();
        let cues = vec![
            cue(0, 1000, "Una frase demasiado larga para un segundo solo"),
            cue(4000, 6000, "Bien."),
            cue(6050, 7000, "Hueco corto."),
        ];
        let issues = qc(&cues, &rules);
        assert!(issues
            .iter()
            .any(|i| i.cue == 0 && matches!(i.kind, IssueKind::TooFast { .. })));
        assert!(issues
            .iter()
            .any(|i| i.cue == 0 && matches!(i.kind, IssueKind::LineTooLong { .. })));
        assert!(issues.iter().any(|i| i.cue == 1
            && matches!(i.kind, IssueKind::GapTooSmall { gap_ms: 50, .. })));
        let proposals = propose(&cues, &rules);
        assert!(
            proposals
                .iter()
                .any(|p| p.cue == 0 && matches!(p.kind, ProposalKind::ExtendEnd { to_ms: 2300 })),
            "{proposals:?}"
        );
        assert!(proposals.iter().any(|p| p.cue == 0
            && matches!(&p.kind, ProposalKind::Rewrap { lines } if lines.len() == 2
                && lines.iter().all(|l| l.chars().count() <= 42))));
        assert!(proposals
            .iter()
            .any(|p| p.cue == 1 && matches!(p.kind, ProposalKind::TrimEnd { to_ms: 5970 })));
        assert_eq!(cues[0].end_ms, 1000);
        let overlap = vec![cue(0, 2000, "Uno"), cue(1500, 3500, "Dos")];
        assert!(qc(&overlap, &rules)
            .iter()
            .any(|i| matches!(i.kind, IssueKind::Overlap { overlap_ms: 500, .. })));
        assert!(propose(&[cue(0, 2000, "Tranquilo.")], &rules).is_empty());
    }

    #[test]
    fn split_proposal_when_no_room() {
        let rules = Rules::default();
        let cues = vec![
            cue(
                0,
                4000,
                "Primera mitad del texto completo y segunda mitad del texto completo para partir en dos cues seguidos",
            ),
            cue(4080, 6000, "Siguiente."),
        ];
        let proposals = propose(&cues, &rules);
        let split = proposals
            .iter()
            .find_map(|p| match &p.kind {
                ProposalKind::Split { first, second } => Some((first, second)),
                _ => None,
            })
            .expect("debe proponer división");
        assert!(split.0.duration_ms() >= rules.min_duration_ms);
        assert!(split.1.start_ms - split.0.end_ms >= rules.min_gap_ms);
        assert_eq!(split.1.end_ms, 4000);
    }

    #[test]
    fn pause_timing_without_asr() {
        let mut pcm = vec![0.0f32; 48_000 * 6];
        for s in &mut pcm[48_000..48_000 * 3] {
            *s = 0.2;
        }
        for s in &mut pcm[48_000 * 4..48_000 * 5] {
            *s = 0.2;
        }
        let spans = activity_spans_ms(&pcm);
        assert_eq!(spans.len(), 2, "{spans:?}");
        assert!(spans[0].0 <= 1000 && spans[0].1 >= 3000);
        let rules = Rules::default();
        let cues = time_texts(&["Primera frase.", "Segunda frase."], &spans, &rules).unwrap();
        assert_eq!(cues.len(), 2);
        assert!(cues[0].start_ms >= spans[0].0
            && cues[0].end_ms <= spans[1].0 - rules.min_gap_ms);
        assert!(cues[1].start_ms >= cues[0].end_ms + rules.min_gap_ms);
        // Reserva de tramos: el segundo texto nace en el segundo
        // tramo (su frase), no empaquetado en el primero.
        assert_eq!(cues[1].start_ms, spans[1].0);
        assert!(qc(&cues, &rules).is_empty(), "{:?}", qc(&cues, &rules));
        assert!(time_texts(&["Hola"], &[], &rules).is_err());
        assert!(time_texts(&["Uno", "Dos", "Tres", "Cuatro", "Cinco"], &spans[..1], &rules)
            .is_err());
        let rough = vec![cue(spans[0].0 + 120, spans[0].1 - 90, "Primera frase.")];
        let (snapped, moved) = snap_to_pauses(&rough, &spans, 200);
        assert_eq!(moved, 2);
        assert_eq!((snapped[0].start_ms, snapped[0].end_ms), spans[0]);
        let (same, moved) = snap_to_pauses(&rough, &spans, 10);
        assert_eq!(moved, 0);
        assert_eq!(same, rough);
    }
}
