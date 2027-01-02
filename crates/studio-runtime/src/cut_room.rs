//! Source references and first-cut commands shared by the desktop and CLI.
use crate::{
    Result, Runner, assistant_edit,
    commands::{self, Action, Edit, Request, View},
    editorial_tools::{self, Marks, Policy},
    media_ingestion::{self, Kind},
    timebase::Clock,
};
use douno_core::project_v2::Role;
use std::path::{Path, PathBuf};

pub struct Imported {
    pub view: View,
    pub sources: Vec<String>,
    pub first: Option<String>,
    pub notice: Option<String>,
}

/// Register once, then place the first visual (or sound) as a separate undo step.
/// Failure to place must never conceal an already committed registration.
pub fn import(
    j: &Path,
    rev: u64,
    files: &[PathBuf],
    still: u64,
    assume: bool,
    first_cut: bool,
    r: &Runner,
) -> Result<Imported> {
    // Material de cámara en la tabla medida propia se importa sin
    // FFmpeg; solo se exige cuando algún archivo lo necesita.
    let todo_nativo = !files.is_empty()
        && files.iter().all(|f| {
            media_ingestion::kind_for(f) == Some(Kind::Video)
                && media_ingestion::importable_nativo(f)
        });
    for (key, name) in [("DOUNO_FFPROBE", "ffprobe"), ("DOUNO_FFMPEG", "ffmpeg")] {
        if todo_nativo {
            break;
        }
        let program = std::env::var(key).unwrap_or_else(|_| name.to_string());
        if let Err(e) = r.run(&program, &["-version".to_string()], None) {
            r.check()?;
            return Err(format!("Falta {name} o no se puede ejecutar. Coloca ffmpeg.exe y ffprobe.exe en la carpeta bin de EdiT o en PATH y vuelve a abrir Studio. {e}").into());
        }
    }
    let (view, sources) = assistant_edit::batch_with_color(j, rev, files, still, r, assume)?;
    let mut result = Imported {
        view,
        sources,
        first: None,
        notice: None,
    };
    if !first_cut
        || result.sources.is_empty()
        || result
            .view
            .document
            .sequence
            .tracks
            .iter()
            .any(|t| !t.items.is_empty())
    {
        return Ok(result);
    }
    let place = || -> Result<(View, String)> {
        let v = &result.view;
        let records = media_ingestion::list(&v.document)?;
        let source = result
            .sources
            .iter()
            .find(|id| records[*id].kind != Kind::Audio)
            .unwrap_or(&result.sources[0]);
        let track = if records[source].kind == Kind::Audio {
            "A1"
        } else {
            "V1"
        };
        let (id, change) = placement(v, source, track, 0, 0, None)?;
        r.check()?;
        commands::commit(
            j,
            Request {
                expected_revision: v.status.revision,
                request_id: format!("first-{}", v.status.revision),
                change,
            },
        )?;
        Ok((commands::view(j)?, id))
    };
    match place() {
        Ok((v, id)) => {
            result.view = v;
            result.first = Some(id);
        }
        Err(e) => {
            result.notice = Some(format!("Medios guardados. No se pudo colocar el clip. {e}"))
        }
    }
    Ok(result)
}

pub fn end(v: &View) -> i64 {
    v.document
        .sequence
        .tracks
        .iter()
        .flat_map(|t| &t.items)
        .map(|i| i.timeline.end_exclusive.ticks)
        .max()
        .unwrap_or(0)
}

/// Find the first unlocked dialogue lane with room for linked audio.
fn linked_lane(v: &View, at: i64, end: i64) -> Result<String> {
    v.document
        .sequence
        .tracks
        .iter()
        .find(|t| {
            t.role == Role::Dialogue
                && !editorial_tools::track_locked(&v.document, &t.id)
                && t.items
                    .iter()
                    .all(|i| i.timeline.end_exclusive.ticks <= at || i.timeline.start.ticks >= end)
        })
        .map(|t| t.id.clone())
        .ok_or_else(|| "Añade una pista de audio libre para conservar el sonido del video.".into())
}

// A journal event can insert multiple items. Its revision alone is not a
// unique clip ID, particularly after importing or opening a batch edit.
fn placement_id<'a>(
    revision: u64,
    items: impl Iterator<Item = (&'a str, Option<&'a str>)>,
) -> String {
    let mut used = std::collections::HashSet::new();
    for (id, group) in items {
        used.insert(id.strip_prefix("a:").unwrap_or(id));
        if let Some(id) = group.and_then(|g| g.strip_prefix("insert:")) {
            used.insert(id);
        }
    }
    let base = format!("clip-{revision}");
    if !used.contains(base.as_str()) {
        return base;
    }
    let mut suffix = 1;
    loop {
        let id = format!("{base}-{suffix}");
        if !used.contains(id.as_str()) {
            return id;
        }
        suffix += 1;
    }
}

/// Source in and duration are in sequence frames. Reuse the sample clock and collision validator.
pub fn placement(
    v: &View,
    asset: &str,
    track: &str,
    at: i64,
    offset: u64,
    length: Option<u64>,
) -> Result<(String, Action)> {
    let d = &v.document;
    let seq = &d.sequence;
    let a = seq
        .assets
        .get(asset)
        .ok_or("El medio ya no está en el proyecto")?;
    let c = Clock::new(seq.profile.fps)?;
    let available = a
        .available_samples
        .ok_or("El medio no tiene duración verificada")?;
    let marks = Marks {
        source_in: Some(c.boundary(offset)?.try_into()?),
        timeline_in: Some(at),
        timeline_out: length
            .map(|n| {
                at.checked_add(i64::try_from(n)?)
                    .ok_or_else(|| crate::err("Duración excesiva"))
            })
            .transpose()?,
        ..Default::default()
    };
    let range = editorial_tools::resolve(c, available, at, marks)?;
    let audio = media_ingestion::is_audio(d, asset)?;
    let id = placement_id(
        v.status.revision,
        seq.tracks
            .iter()
            .flat_map(|t| &t.items)
            .map(|i| (i.id.as_str(), i.linked_group.as_deref())),
    );
    let action = if audio {
        let frames = range.timeline_out - at;
        editorial_tools::validated(
            d,
            Edit::InsertAudio {
                id: id.clone(),
                asset: asset.into(),
                track: track.into(),
                start_frame: at,
                frames,
                source_start: range.source_in,
            },
        )?
    } else {
        let link = a
            .audio
            .then(|| linked_lane(v, at, range.timeline_out))
            .transpose()?;
        editorial_tools::placement(
            d,
            id.clone(),
            asset.into(),
            track.into(),
            link,
            vec![],
            Policy::Reject,
            range,
        )?
    };
    Ok((id, action))
}

/// Export the SDR reference frame. Stage next to the destination so that a
/// canceled or stale preview never replaces a previous deliverable.
pub fn still(j: &Path, revision: u64, digest: &str, at: u64, out: &Path, r: &Runner) -> Result<()> {
    if out.exists() {
        return Err("Elige un nombre nuevo para el fotograma".into());
    }
    let stage = crate::Temp::new(crate::parent(out))?;
    let ppm = stage.0.join("proof.ppm");
    let png = stage.0.join("frame.png");
    let report = crate::sequence::proof(j, at, 1280, &ppm, r)?;
    if report["revision"] != revision || report["document_sha256"] != digest {
        return Err("Cambió el montaje".into());
    }
    let args = [
        "-i",
        crate::strpath(&ppm)?.as_str(),
        "-frames:v",
        "1",
        "-c:v",
        "png",
        "-threads",
        "1",
        crate::strpath(&png)?.as_str(),
    ]
    .map(str::to_owned);
    r.ff(args.to_vec(), None, false)?;
    r.check()?;
    let now = commands::status(j)?;
    if now.revision != revision || now.document_sha256 != digest {
        return Err("Cambió el montaje".into());
    }
    std::fs::hard_link(png, out)?;
    Ok(())
}

#[test]
fn authoring_keeps_empty_delivery_invalid() {
    for profile in ["720p", "16:9", "9:16", "1:1", "4k"] {
        let (mut d, _) = crate::migration::new_sequence(profile).unwrap();
        d.check_edit().unwrap();
        assert!(!d.has_picture());
        assert!(d.sequence.validate().is_err());
        d.sequence.tracks.retain(|t| t.role != Role::Video);
        assert!(d.check_edit().is_err());
        assert!(crate::migration::journal_origin(&d, Path::new(".")).is_err());
    }
}

#[test]
fn batch_placement_avoids_visual_audio_and_group_collisions() {
    let used = [
        ("clip-2", None),
        ("a:clip-2-1", None),
        ("other", Some("insert:clip-2-2")),
    ];
    assert_eq!(placement_id(2, used.into_iter()), "clip-2-3");
    assert_eq!(placement_id(3, used.into_iter()), "clip-3");
}
