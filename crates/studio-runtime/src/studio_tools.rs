//! Revision-bound tools shared by the desktop and integration tests.
use crate::{
    commands::{self, Action, Edit, Request, View},
    media_ingestion as media, Result, Runner,
};
use douno_core::project_v2::Role;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Layers {
    pub files: Vec<(String, PathBuf, String, bool)>,
    pub revision: u64,
    pub digest: String,
    pub start: i64,
    pub end: i64,
}
impl Layers {
    pub fn read(dir: &Path, revision: u64, digest: String, start: i64, end: i64) -> Result<Self> {
        let data: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("receipt.json"))?)?;
        let rows = data["stems"]
            .as_array()
            .or_else(|| data["outputs"].as_array())
            .ok_or("Faltan las pistas")?;
        let mut files = vec![];
        for row in rows {
            let name = row["file"].as_str().ok_or("Pista sin nombre")?;
            let label = match name {
                "dialogue.wav" => "Diálogo",
                "removed.wav" => "Residuo",
                "bass_band.wav" => "Graves",
                "percussive.wav" => "Percusión",
                "harmonic.wav" => "Armonía",
                "unresolved.wav" => "Resto",
                _ => return Err("Pista desconocida".into()),
            };
            files.push((
                label.to_string(),
                dir.join(name),
                row["sha256"]
                    .as_str()
                    .ok_or("Falta la huella del audio")?
                    .to_string(),
                false,
            ));
        }
        Ok(Self {
            files,
            revision,
            digest,
            start,
            end,
        })
    }
    pub fn insert(&self, j: &Path, r: &Runner) -> Result<View> {
        let v = commands::view(j)?;
        if v.status.revision != self.revision || v.status.document_sha256 != self.digest {
            return Err("El montaje cambió. Vuelve a separar el audio.".into());
        }
        if self.start < 0 || self.end <= self.start || self.end > v.document.sequence.frames {
            return Err("Intervalo de audio fuera del montaje".into());
        }
        let mut ops = vec![];
        let (_, samples) =
            crate::editorial::audio_range(&v.document, self.start as u64, self.end as u64)?;
        let mut known = media::list(&v.document)?;
        for (i, (_, file, hash, _)) in self.files.iter().enumerate().filter(|(_, f)| f.3) {
            let m = media::prepare(j, file, media::Kind::Audio, 0, Some(samples), r)?;
            if m.source_sha256 != *hash {
                return Err("La copia de audio cambió. Vuelve a generarla.".into());
            }
            let asset = m.media_sha256.clone();
            if known.insert(asset.clone(), m.clone()).is_none() {
                ops.push(Edit::RegisterMedia { media: m });
            }
            let track = format!("Audio-{}-{i}", self.revision);
            ops.push(Edit::AddDialogueTrack { id: track.clone() });
            ops.push(Edit::InsertAudio {
                id: format!("stem-{}-{i}", self.revision),
                asset,
                track,
                start_frame: self.start,
                frames: self.end - self.start,
                source_start: 0,
            });
        }
        if ops.is_empty() {
            return Err("Selecciona al menos una pista".into());
        }
        let request = Request {
            expected_revision: self.revision,
            request_id: crate::nonce(),
            change: Action::Edit { ops },
        };
        commands::preview_impact(j, &request)?;
        r.check()?;
        commands::commit(j, request)?;
        commands::view(j)
    }
}

#[derive(Clone, Debug)]
pub struct Cue {
    pub start: i64,
    pub end: i64,
    pub text: String,
}
fn frame(time: &str, fps: douno_core::Rational) -> Result<i64> {
    let parts = time.trim().split([':', ',', '.']).collect::<Vec<_>>();
    if parts.len() != 4
        || parts[3].len() != 3
        || parts
            .iter()
            .any(|s| s.is_empty() || s.len() > 3 || !s.bytes().all(|x| x.is_ascii_digit()))
        || fps.den == 0
        || fps.num == 0
    {
        return Err("Tiempo de subtítulo inválido".into());
    }
    let n = parts
        .iter()
        .map(|x| x.parse::<i64>())
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if n[1] >= 60 || n[2] >= 60 {
        return Err("Tiempo fuera de rango".into());
    }
    let ms = ((n[0] * 60 + n[1]) * 60 + n[2]) * 1000 + n[3];
    let den = i128::from(fps.den) * 1000;
    Ok(((i128::from(ms) * i128::from(fps.num) + den / 2) / den).try_into()?)
}
pub fn parse_srt(raw: &str, fps: douno_core::Rational) -> Result<Vec<Cue>> {
    if raw.len() > 1_048_576 {
        return Err("Archivo de subtítulos demasiado grande".into());
    }
    let mut cues = Vec::new();
    let mut last = 0;
    for block in raw
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .split("\n\n")
        .filter(|x| !x.trim().is_empty())
    {
        let mut lines = block.trim().lines();
        let line = lines.next().ok_or("Falta tiempo")?;
        let times = if line.contains("-->") {
            line
        } else {
            line.trim().parse::<u32>()?;
            lines.next().ok_or("Falta tiempo")?
        };
        let (a, b) = times.split_once("-->").ok_or("Revisa el formato SRT")?;
        let start = frame(a, fps)?;
        let end = frame(b, fps)?;
        let text = lines
            .flat_map(str::split_whitespace)
            .collect::<Vec<_>>()
            .join(" ");
        if start < last
            || end <= start
            || text.is_empty()
            || text.contains("-->")
            || cues.len() >= 4096
        {
            return Err("Revisa los tiempos, el orden y el texto de los subtítulos".into());
        }
        cues.push(Cue { start, end, text });
        last = end;
    }
    if cues.is_empty() {
        return Err("No hay subtítulos".into());
    }
    Ok(cues)
}
pub fn titles(v: &View, track: &str, cues: &[Cue], shift: i64, font: String) -> Result<Action> {
    animated_titles(v, track, cues, shift, font, 0)
}
pub fn animated_titles(
    v: &View,
    track: &str,
    cues: &[Cue],
    shift: i64,
    font: String,
    motion: u8,
) -> Result<Action> {
    let t = v
        .document
        .sequence
        .tracks
        .iter()
        .find(|t| t.role == Role::Video && t.id == track)
        .ok_or("Elige una pista de video")?;
    let mut ops = vec![];
    let mut last = 0;
    for c in cues {
        let mut a = c.start.checked_add(shift).ok_or("Inicio inválido")?;
        let end = c.end.checked_add(shift).ok_or("Fin inválido")?;
        if a < last || end <= a || c.text.trim().is_empty() || c.text.chars().count() > 80 {
            return Err("Ajusta duración, solapamiento o texto (máximo 80 caracteres)".into());
        }
        while a < end {
            let item = t
                .items
                .iter()
                .find(|i| {
                    i.timeline.start.ticks <= a && a < i.timeline.end_exclusive.ticks && !i.locked
                })
                .ok_or("Hay un hueco o clip bloqueado bajo los subtítulos")?;
            let b = end.min(item.timeline.end_exclusive.ticks);
            if !(3..=600).contains(&(b - a)) || ops.len() >= 64 {
                return Err("Usa tramos de 3 a 600 cuadros y hasta 32 títulos por lote".into());
            }
            let id = format!("sub-{}-{}", v.status.revision, ops.len() / 2);
            ops.push(Edit::CreateTitle {
                id: id.clone(),
                owner: item.id.clone(),
                text: c.text.clone(),
                start_frame: a,
                frames: b - a,
                font_sha256: font.clone(),
            });
            let mut style = crate::typography::kinetic::Style::default();
            style.font_sha256 = Some(font.clone());
            style.position = [0, 340];
            style.size = 42;
            if motion != 0 && a == c.start + shift {
                let from = if motion == 1 { [0, 425] } else { [-350, 340] };
                style.put_position_key(0, from, true);
                style.put_position_key(((b - a - 1) as u16).min(10), style.position, false);
            }
            ops.push(Edit::SetTitleStyle { id, style });
            a = b;
        }
        last = end;
    }
    if ops.is_empty() || ops.len() / 2 + v.document.sequence.tracks.len() > 64 {
        return Err("Revisa el número de pistas disponibles".into());
    }
    Ok(Action::Edit { ops })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn captions() {
        let fps = douno_core::Rational {
            num: 30000,
            den: 1001,
        };
        let c = parse_srt(
            "\u{feff}1\r\n00:00:01,001 --> 00:00:02,002\r\nHola\r\nmundo",
            fps,
        )
        .unwrap();
        assert_eq!(
            (c[0].start, c[0].end, c[0].text.as_str()),
            (30, 60, "Hola mundo")
        );
        assert!(parse_srt("00:60:00,000 --> 01:00:03,000\na", fps).is_err());
        assert!(parse_srt(
            "00:00:00,000 --> 00:00:02,000\na\n\n00:00:01,000 --> 00:00:03,000\nb",
            fps
        )
        .is_err());
    }
}

pub fn compare_current(j: &Path, revision: u64, reference: &Path) -> Result<String> {
    let v = commands::view(j)?;
    if v.status.revision != revision {
        return Err("Actualiza el montaje".into());
    }
    let temp = crate::Temp::new(&std::env::temp_dir())?;
    let current = temp.0.join("actual.otio");
    crate::save_new(&current, &crate::otio::picture(&v)?)?;
    let report = crate::editorial_trials::compare(&v, reference, &current)?;
    let diffs = report["differing_positions"]
        .as_array()
        .ok_or("Comparación incompleta")?;
    Ok(if diffs.is_empty() {
        format!(
            "Coinciden los {} cortes de imagen.",
            report["reference_cuts"]
        )
    } else {
        format!(
            "{} diferencias. Revisa las posiciones {}.",
            diffs.len(),
            diffs
                .iter()
                .take(8)
                .filter_map(|v| v.as_u64())
                .map(|n| (n + 1).to_string())
                .collect::<Vec<_>>()
                .join(", ")
        )
    })
}

/// Flag sudden changes for human review. Never assigns an identity.
pub fn mask_review(masks: &[douno_linear_render::raster_mask::RasterMask]) -> Vec<usize> {
    let mut last: Option<(f64, f64, f64)> = None;
    let mut flags = vec![];
    for (i, m) in masks.iter().enumerate() {
        let Some(alpha) = m.decode() else {
            flags.push(i);
            last = None;
            continue;
        };
        let (mut area, mut x, mut y) = (0., 0., 0.);
        for (k, a) in alpha.into_iter().enumerate() {
            let a = f64::from(a);
            area += a;
            x += a * (k % m.width) as f64;
            y += a * (k / m.width) as f64;
        }
        if area == 0. {
            flags.push(i);
            last = None;
            continue;
        }
        let cx = x / area / m.width as f64;
        let cy = y / area / m.height as f64;
        if last.is_some_and(|(n, u, v)| {
            area < n * 0.6 || area > n * 1.6 || (cx - u).hypot(cy - v) > 0.12
        }) {
            flags.push(i);
        }
        last = Some((area, cx, cy));
    }
    flags
}
#[test]
fn review_motion() {
    let mask =
        |a: [u16; 4]| douno_linear_render::raster_mask::from_alpha16(4, 3, &a.repeat(3)).unwrap();
    assert_eq!(
        mask_review(&[
            mask([65535, 0, 0, 0]),
            mask([65535, 0, 0, 0]),
            mask([0, 0, 0, 65535])
        ]),
        vec![2]
    );
}

/// Rectified pair with square pixels, parallel cameras and centred principal points.
#[derive(Clone, Copy)]
pub struct Pair {
    pub left: u64,
    pub right: u64,
    pub baseline_mm: f64,
    pub horizontal_degrees: f64,
    pub detail: bool,
}
impl Default for Pair {
    fn default() -> Self {
        Self {
            left: 0,
            right: 1,
            baseline_mm: 65.,
            horizontal_degrees: 60.,
            detail: false,
        }
    }
}
impl Pair {
    pub fn measure(
        self,
        j: &Path,
        rev: u64,
        r: &Runner,
    ) -> Result<(usize, usize, Vec<Option<f64>>)> {
        if self.left == self.right
            || !(1.0..=5000.).contains(&self.baseline_mm)
            || !(10.0..=140.).contains(&self.horizontal_degrees)
        {
            return Err("Revisa las cámaras y elige dos cuadros distintos".into());
        }
        let s = commands::status(j)?;
        if s.revision != rev {
            return Err("Actualiza la secuencia".into());
        }
        let (w, h, _, _) =
            crate::sequence::nodal_source(j, rev, &s.document_sha256, self.left, 360, r)?;
        let focal = w as f64 / (2. * (self.horizontal_degrees.to_radians() / 2.).tan());
        let views:Vec<_>=[self.left,self.right].into_iter().enumerate().map(|(i,frame)|serde_json::json!({"frame":frame,"intrinsics":{"fx":focal,"fy":focal,"cx":w as f64/2.,"cy":h as f64/2.},"pose":{"rotation":[[1,0,0],[0,1,0],[0,0,1]],"translation":[i as f64*self.baseline_mm/1000.,0,0]},"raster_sha256":""})).collect();
        let q = serde_json::json!({"revision":rev,"document_sha256":s.document_sha256,"side":360,"request":{"width":w,"height":h,"source_sha256":"","calibration_provenance":"calibrated_external","views":views,"reference_frame":self.left,"roi":[0,0,w,h],"radius":12,"max_error_px":1.0,"stereo":{"detail":self.detail,"other_frame":self.right,"min_disparity":1,"max_disparity":96,"step":12,"max_relative_jump":0.12}}});
        let tmp = crate::Temp::new(&std::env::temp_dir())?;
        let input = tmp.0.join("pair.json");
        crate::save_new(&input, &q)?;
        let report =
            crate::nodal_runtime::journal_spatial(j, &input, &tmp.0.join("depth.json"), r)?;
        let dense = &report["report"]["dense"];
        let [nx, ny]: [usize; 2] = serde_json::from_value(dense["grid"].clone())?;
        let z: Vec<Option<f64>> = serde_json::from_value(dense["depth_samples"].clone())?;
        if nx * ny != z.len() || nx == 0 || ny == 0 {
            return Err("Mapa incompleto".into());
        }
        Ok((nx, ny, z))
    }
}
