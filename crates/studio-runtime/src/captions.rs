//! Caption export and bounded local alignment against timed dialogue.
use super::*;
use douno_core::Rational;
use studio_tools::Cue;
fn wrap(text: &str, width: usize) -> String {
    let text = text.trim();
    let n = text.chars().count();
    if n <= width {
        return text.into();
    }
    let mut best = None;
    for (len, (at, ch)) in text.char_indices().enumerate() {
        if !ch.is_whitespace() || len > width || n - len - 1 > width {
            continue;
        }
        let left = text[..at]
            .split_whitespace()
            .last()
            .unwrap_or("")
            .to_lowercase();
        let penalty = if matches!(
            left.as_str(),
            "el" | "un" | "la" | "los" | "las" | "una" | "de" | "the" | "a"
        ) {
            width
        } else {
            0
        };
        let score = len.abs_diff(n - len - 1) + penalty;
        if best.is_none_or(|(s, _)| s > score) {
            best = Some((score, at));
        }
    }
    if let Some((_, at)) = best {
        format!("{}\n{}", text[..at].trim(), text[at..].trim())
    } else {
        text.into()
    }
}
pub fn sidecar(
    cues: &[Cue],
    fps: Rational,
    shift: i64,
    frames: i64,
    format: &str,
    width: usize,
) -> Result<String> {
    let srt = rhythm::srt(cues, fps, shift, frames)?;
    let mut out=match format{"srt"=>String::new(),"vtt"=>"WEBVTT\n\n".into(),"ttml"=>r#"<?xml version="1.0" encoding="UTF-8"?><tt xmlns="http://www.w3.org/ns/ttml" xml:lang="und"><body><div>"#.to_owned(),_=>return Err("Formato de subtítulos desconocido".into())};
    for (i, block) in srt.trim().split("\n\n").enumerate() {
        let times = block.lines().nth(1).ok_or("Faltan tiempos")?;
        let text = wrap(&cues[i].text, width.clamp(12, 80));
        if text.chars().any(|c| c.is_control() && c != '\n') {
            return Err("Texto de subtítulo inválido".into());
        }
        if format == "srt" {
            out += &format!("{}\n{times}\n{text}\n\n", i + 1);
            continue;
        }
        let escaped = text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let times = times.replace(',', ".");
        if format == "vtt" {
            out += &format!("{times}\n{escaped}\n\n");
        } else {
            let (a, b) = times
                .split_once(" --> ")
                .ok_or("Tiempo de subtítulo inválido")?;
            out += &format!(
                "<p begin=\"{a}\" end=\"{b}\">{}</p>\n",
                escaped.replace('\n', "<br/>")
            );
        }
    }
    if format == "ttml" {
        out += "</div></body></tt>"
    }
    Ok(out)
}
fn words(s: &str) -> impl Iterator<Item = String> + '_ {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| {
            if let Some(n) = w.parse::<usize>().ok().filter(|n| *n <= 10) {
                return [
                    "cero", "uno", "dos", "tres", "cuatro", "cinco", "seis", "siete", "ocho",
                    "nueve", "diez",
                ][n]
                    .into();
            }
            w.to_lowercase()
                .replace('á', "a")
                .replace('é', "e")
                .replace('í', "i")
                .replace('ó', "o")
                .replace('ú', "u")
        })
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Hit {
    pub first: usize,
    pub last: usize,
    pub score: i32,
    pub complete: bool,
}
/// Smith-Waterman with two rolling rows. Scores are relative to a perfect match.
pub fn takes(line: &str, cues: &[Cue]) -> Result<Vec<Hit>> {
    let q: Vec<_> = words(line).take(129).collect();
    if q.is_empty() || q.len() > 128 {
        return Err("Elige una frase de 1 a 128 palabras".into());
    }
    let mut prev = vec![Hit::default(); q.len() + 1];
    let mut row = prev.clone();
    let mut best = vec![Hit::default(); cues.len()];
    let mut budget = 4_000_000usize;
    for (i, cue) in cues.iter().enumerate() {
        if i > 0 && cue.start.saturating_sub(cues[i - 1].end) > 60 {
            prev.fill(Hit::default())
        }
        for word in words(&cue.text) {
            budget = budget
                .checked_sub(q.len())
                .ok_or("Acorta la frase o el intervalo")?;
            for (j, w) in q.iter().enumerate() {
                let mut h = prev[j];
                if h.score == 0 {
                    h.first = i;
                }
                h.score += if *w == word { 3 } else { -2 };
                for gap in [prev[j + 1], row[j]] {
                    if gap.score - 2 > h.score {
                        h = gap;
                        h.score -= 2;
                    }
                }
                if h.score <= 0 {
                    h = Hit::default()
                }
                h.last = i;
                row[j + 1] = h;
                if h.score > best[i].score {
                    best[i] = h;
                }
            }
            std::mem::swap(&mut prev, &mut row);
        }
    }
    let max = 3 * q.len() as i32;
    best.sort_by_key(|h| std::cmp::Reverse(h.score));
    let mut hits: Vec<Hit> = vec![];
    for mut h in best {
        if h.score * 2 < max || hits.len() == 32 {
            break;
        }
        if hits.iter().any(|a| a.last >= h.first && a.first <= h.last) {
            continue;
        }
        h.complete = h.score == max;
        h.score = h.score * 100 / max;
        hits.push(h);
    }
    Ok(hits)
}
#[test]
fn formats_and_script() {
    let cues = vec![
        Cue {
            start: 0,
            end: 30,
            text: "Son 2 <soles> & más".into(),
        },
        Cue {
            start: 32,
            end: 65,
            text: "Son dos soles y más".into(),
        },
    ];
    let fps = Rational { num: 30, den: 1 };
    let export = |s| sidecar(&cues, fps, 0, 90, s, 12).unwrap();
    assert!(export("ttml").contains("&lt;soles&gt;"));
    assert!(export("vtt").contains("00:00:01.000"));
    assert_eq!(
        studio_tools::parse_srt(&export("srt"), fps).unwrap()[0].text,
        cues[0].text
    );
    let hits = takes("son dos soles", &cues).unwrap();
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().all(|h| h.complete));
    assert!(!takes("son dos soles distintos", &cues).unwrap()[0].complete);
}
