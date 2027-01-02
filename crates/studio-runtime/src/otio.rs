//! E9 · OTIO JSON picture cuts. Inspired by FilmCraft interchange/otio.rs
//! (MIT notice in third_party/filmcraft). No external media reads on import.
use super::*;
use commands::{Action, Edit, View};
use douno_core::project_v2::{Role, Source};
fn rate(v: &View) -> f64 {
    let f = v.document.sequence.profile.fps;
    f.num as f64 / f.den as f64
}
fn rt(n: f64, fps: f64) -> Value {
    json!({"OTIO_SCHEMA":"RationalTime.1","value":n,"rate":fps})
}
fn range(start: f64, n: i64, fps: f64) -> Value {
    json!({"OTIO_SCHEMA":"TimeRange.1","start_time":rt(start,fps),"duration":rt(n as f64,fps)})
}
fn gap(n: i64, fps: f64) -> Value {
    json!({"OTIO_SCHEMA":"Gap.1","name":"","source_range":range(0.,n,fps),"effects":[],"markers":[],"metadata":{}})
}
fn url(path: &str) -> String {
    use std::fmt::Write;
    let path = path
        .strip_prefix("\\\\?\\")
        .unwrap_or(path)
        .replace('\\', "/");
    let mut s = if path.starts_with('/') {
        "file://"
    } else if path.as_bytes().get(1) == Some(&b':') {
        "file:///"
    } else {
        ""
    }
    .to_owned();
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/:-_.~".contains(&b) {
            s.push(b as char)
        } else {
            let _ = write!(s, "%{b:02X}");
        }
    }
    s
}
pub fn picture(v: &View) -> Result<Value> {
    let seq = &v.document.sequence;
    seq.validate()?;
    let fps = rate(v);
    let mut tracks = vec![];
    for t in seq.tracks.iter().filter(|t| t.role == Role::Video) {
        let mut cursor = 0;
        let mut clips = vec![];
        for i in &t.items {
            let Source::Media(hash) = &i.source else {
                return Err(err("Referencia no admitida"));
            };
            let at = i.timeline.start.ticks;
            let n = i.timeline.end_exclusive.ticks - at;
            if at > cursor {
                clips.push(gap(at - cursor, fps));
            }
            let target = url(&seq.assets.get(hash).ok_or("Missing asset")?.path);
            clips.push(json!({"OTIO_SCHEMA":"Clip.2","name":i.id,"enabled":true,"effects":[],"markers":[],
                "source_range":range(i.source_range.start.ticks as f64*fps/48000.,n,fps),
                "metadata":{"edit":{"sha256":hash}},
                "active_media_reference_key":"DEFAULT_MEDIA","media_references":{"DEFAULT_MEDIA":{
                "OTIO_SCHEMA":"ExternalReference.1","name":"","metadata":{},"target_url":target,"available_range":null}}}));
            cursor = at + n;
        }
        if cursor < seq.frames {
            clips.push(gap(seq.frames - cursor, fps));
        }
        tracks.push(json!({"OTIO_SCHEMA":"Track.1","name":t.name.as_deref().unwrap_or(&t.id),"kind":"Video","children":clips,"source_range":null,"metadata":{},"effects":[],"markers":[]}));
    }
    Ok(
        json!({"OTIO_SCHEMA":"Timeline.1","name":seq.id,"global_start_time":null,
      "metadata":{"edit":{"scope":"picture cuts only; excludes audio, titles, effects and locks","revision":v.status.revision}},
      "tracks":{"OTIO_SCHEMA":"Stack.1","name":"tracks","source_range":null,"children":tracks,"effects":[],"markers":[],"metadata":{}}}),
    )
}
fn time(v: &Value, units: f64) -> Result<i64> {
    let rate = v["rate"].as_f64().ok_or("Missing rate")?;
    let x = v["value"].as_f64().ok_or("Missing time")? * units / rate;
    if v["OTIO_SCHEMA"] != "RationalTime.1"
        || rate <= 0.
        || !x.is_finite()
        || !(0.0..=345600000.).contains(&x)
        || (x - x.round()).abs() > 1e-5
    {
        return Err(err("Tiempo OTIO fuera de la rejilla exacta"));
    }
    Ok(x.round() as i64)
}
fn plain(v: &Value) -> Result<()> {
    if v["enabled"] == false
        || ["effects", "markers"]
            .iter()
            .any(|k| !v[*k].is_null() && v[*k].as_array().is_none_or(|x| !x.is_empty()))
    {
        return Err(err(
            "Elimina efectos, marcadores y elementos desactivados antes de importar",
        ));
    }
    Ok(())
}
struct Builder<'a> {
    v: &'a View,
    ops: Vec<Edit>,
    serial: usize,
}
impl Builder<'_> {
    fn stack(&mut self, stack: &Value, base: i64, depth: usize) -> Result<i64> {
        plain(stack)?;
        if depth > 8 || stack["OTIO_SCHEMA"] != "Stack.1" || !stack["source_range"].is_null() {
            return Err(err("Solo pilas completas de hasta ocho niveles"));
        }
        let mut length = 0;
        for track in stack["children"].as_array().ok_or("Missing tracks")? {
            plain(track)?;
            if track["OTIO_SCHEMA"] != "Track.1"
                || track["kind"] != "Video"
                || !track["source_range"].is_null()
            {
                return Err(err("Importa únicamente pistas de video completas"));
            }
            let lane = format!("OT-{}-{}", self.v.status.revision, self.serial);
            self.serial += 1;
            self.ops.push(Edit::AddVideoTrack { id: lane.clone() });
            let mut cursor = base;
            for c in track["children"].as_array().ok_or("Missing clips")? {
                if self.ops.len() > 64 {
                    return Err(err("Más de 64 operaciones OTIO"));
                }
                plain(c)?;
                if c["OTIO_SCHEMA"] == "Stack.1" {
                    cursor = cursor
                        .checked_add(self.stack(c, cursor, depth + 1)?)
                        .ok_or("Stack overflow")?;
                    continue;
                }
                let r = &c["source_range"];
                if r["OTIO_SCHEMA"] != "TimeRange.1" {
                    return Err(err("Falta rango OTIO"));
                }
                let n = time(&r["duration"], rate(self.v))?;
                if n <= 0 {
                    return Err(err("Duración OTIO vacía"));
                }
                if c["OTIO_SCHEMA"] == "Clip.2" || c["OTIO_SCHEMA"] == "Clip.1" {
                    let media = if c["OTIO_SCHEMA"] == "Clip.1" {
                        &c["media_reference"]
                    } else {
                        let k = c["active_media_reference_key"]
                            .as_str()
                            .ok_or("Missing active media")?;
                        &c["media_references"][k]
                    };
                    if media["OTIO_SCHEMA"] != "ExternalReference.1" {
                        return Err(err("Se requiere referencia de archivo"));
                    }
                    let target = media["target_url"].as_str().ok_or("Missing target")?;
                    let (hash, _) = self
                        .v
                        .document
                        .sequence
                        .assets
                        .iter()
                        .find(|(_, a)| url(&a.path) == target)
                        .ok_or("La fuente no está registrada en este proyecto")?;
                    if c["metadata"]["edit"]["sha256"]
                        .as_str()
                        .is_some_and(|h| h != hash)
                    {
                        return Err(err("Identidad de fuente distinta"));
                    }
                    self.ops.push(Edit::InsertMedia {
                        id: format!("{lane}-{}", self.ops.len()),
                        asset: hash.clone(),
                        video_track: lane.clone(),
                        dialogue_track: None,
                        start_frame: cursor,
                        frames: n,
                        source_start: time(&r["start_time"], 48000.)?,
                    });
                } else if c["OTIO_SCHEMA"] != "Gap.1" {
                    return Err(err("Transición o elemento OTIO no admitido"));
                }
                cursor = cursor.checked_add(n).ok_or("OTIO overflow")?;
            }
            length = length.max(cursor - base);
        }
        Ok(length)
    }
}
pub fn import(v: &View, root: &Value, at: i64) -> Result<Action> {
    if root["OTIO_SCHEMA"] != "Timeline.1"
        || at < 0
        || at > v.document.sequence.frames
        || (!root["global_start_time"].is_null() && time(&root["global_start_time"], rate(v))? != 0)
    {
        return Err(err("Inicio de secuencia OTIO no admitido"));
    }
    let mut b = Builder {
        v,
        serial: 0,
        ops: vec![],
    };
    let length = b.stack(&root["tracks"], at, 0)?;
    let next = commands::apply(&v.document, &b.ops)?;
    if at
        .checked_add(length)
        .is_none_or(|n| n > next.sequence.frames)
        || !b
            .ops
            .iter()
            .any(|op| matches!(op, Edit::InsertMedia { .. }))
    {
        return Err(err(
            "Falta material o hay un hueco final fuera de la secuencia",
        ));
    }
    Ok(Action::Edit { ops: b.ops })
}
pub fn read(v: &View, path: &Path, at: i64) -> Result<Action> {
    let mut buf = Vec::new();
    File::open(path)?.take(4194305).read_to_end(&mut buf)?;
    if buf.len() > 4194304 {
        return Err(err("OTIO supera 4 MiB"));
    }
    import(v, &serde_json::from_slice(&buf)?, at)
}
/// Punch picture on a program track from already synchronized source angles.
pub fn angle(v: &View, track: &str, at: i64, frames: i64) -> Result<Action> {
    let seq = &v.document.sequence;
    let program = "Programa";
    if track == program || frames < 1 {
        return Err(err("Selecciona una cámara de origen"));
    }
    let clip = seq
        .tracks
        .iter()
        .find(|t| t.role == Role::Video && t.id == track)
        .and_then(|t| {
            t.items.iter().find(|i| {
                i.timeline.start.ticks <= at
                    && i.timeline.end_exclusive.ticks >= at.saturating_add(frames)
            })
        })
        .ok_or("La cámara no cubre todo el intervalo")?;
    let Source::Media(asset) = &clip.source else {
        return Err(err("Se requiere medio"));
    };
    if !clip.effects.is_empty() {
        return Err(err("Usa un ángulo sin efectos"));
    }
    let clock = timebase::Clock::new(seq.profile.fps)?;
    let offset = clock.span(clip.timeline.start.ticks.try_into()?, at.try_into()?)? as i64;
    let p = commands::Splice {
        id: format!("angle-{}-{at}", v.status.revision),
        asset: asset.clone(),
        track: program.into(),
        dialogue: None,
        at,
        frames,
        source_start: clip
            .source_range
            .start
            .ticks
            .checked_add(offset)
            .ok_or("Offset overflow")?,
        sync: None,
    };
    let op = if let Some(t) = seq.tracks.iter().find(|t| t.id == program) {
        if t.role != Role::Video
            || t.items
                .iter()
                .any(|i| i.linked_group.is_some() || !i.id.starts_with("angle-"))
            || seq
                .tracks
                .iter()
                .rfind(|t| t.role == Role::Video)
                .is_none_or(|t| t.id != program)
        {
            return Err(err(
                "Reserva Programa como pista superior exclusiva de cámaras",
            ));
        }
        vec![Edit::Splice { plan: p }]
    } else {
        vec![
            Edit::AddVideoTrack { id: program.into() },
            Edit::InsertMedia {
                id: p.id,
                asset: p.asset,
                video_track: p.track,
                dialogue_track: None,
                start_frame: p.at,
                frames: p.frames,
                source_start: p.source_start,
            },
        ]
    };
    commands::apply(&v.document, &op)?;
    Ok(Action::Edit { ops: op })
}
