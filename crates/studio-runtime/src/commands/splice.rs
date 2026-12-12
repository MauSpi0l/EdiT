//! Editorial E5. Expand on the journal's isolated copy. Each video owns its
//! linked dialogue and graphics, so neither can be shifted independently.
use super::*;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Splice {
    pub id: String,
    pub asset: String,
    pub track: String,
    pub dialogue: Option<String>,
    pub at: i64,
    pub frames: i64,
    pub source_start: i64,
    /// None replaces only the target. Some opens a gap on target plus named video tracks.
    pub sync: Option<Vec<String>>,
}
pub(super) fn apply_splice(d: &mut migration::Document, p: &Splice) -> Result<()> {
    let end =
        p.at.checked_add(p.frames)
            .ok_or("Intervalo fuera de rango")?;
    if p.at < 0 || p.at > d.sequence.frames || p.frames <= 0 || !valid_id(&p.id) || p.id.len() > 80
    {
        return Err(err("Intervalo o identificador inválido"));
    }
    let mut targets = vec![p.track.as_str()];
    if let Some(sync) = &p.sync {
        for t in sync {
            if targets.contains(&t.as_str()) {
                return Err(err("Pista repetida"));
            }
            targets.push(t);
        }
    }
    if targets.iter().any(|id| {
        !d.sequence
            .tracks
            .iter()
            .any(|t| t.role == Role::Video && t.id == *id)
    }) {
        return Err(err("Pista de video inexistente"));
    }
    let selected = |t: &Track| t.role == Role::Video && targets.contains(&t.id.as_str());
    let mut serial = 0;
    for at in [p.at, end] {
        if at == end && p.sync.is_some() {
            break;
        }
        let cuts: Vec<_> = d
            .sequence
            .tracks
            .iter()
            .filter(|t| selected(t))
            .flat_map(|t| &t.items)
            .filter(|i| i.timeline.start.ticks < at && at < i.timeline.end_exclusive.ticks)
            .map(|i| i.id.clone())
            .collect();
        for id in cuts {
            serial += 1;
            mutate(
                d,
                &Edit::SplitVideo {
                    id,
                    at_frame: at,
                    new_id: format!("{}:part:{serial}", p.id),
                },
            )?;
        }
    }
    let mut moves: Vec<_> = d
        .sequence
        .tracks
        .iter()
        .filter(|t| selected(t))
        .flat_map(|t| {
            t.items
                .iter()
                .map(move |i| (t.id.clone(), i.id.clone(), i.timeline.start.ticks))
        })
        .filter(|(_, _, at)| *at >= p.at && (p.sync.is_some() || *at < end))
        .collect();
    if moves.len() > 4096 {
        return Err(err("Demasiados clips para una sola operación"));
    }
    if p.sync.is_some() {
        let mut total = end.max(d.sequence.frames);
        for (_, id, _) in &moves {
            let (t, i) = locate(d, id)?;
            total = total.max(
                d.sequence.tracks[t].items[i]
                    .timeline
                    .end_exclusive
                    .ticks
                    .checked_add(p.frames)
                    .ok_or("Duración excesiva")?,
            );
        }
        let clock = super::super::timebase::Clock::new(d.sequence.profile.fps)?;
        clock.check_duration(total.try_into()?)?;
        if total > d.sequence.frames {
            let samples = clock.boundary(total.try_into()?)?.try_into()?;
            for t in d
                .sequence
                .tracks
                .iter_mut()
                .filter(|t| t.role == Role::Music)
            {
                for i in &mut t.items {
                    if i.locked
                        || i.timeline.start.ticks != 0
                        || i.timeline.end_exclusive.ticks != d.sequence.frames
                        || !matches!(i.source, Source::Loop(_))
                    {
                        return Err(err("No se puede extender la pista musical"));
                    }
                    i.timeline.end_exclusive.ticks = total;
                    i.source_range.end_exclusive.ticks = samples;
                }
            }
            d.sequence.frames = total;
            d.sequence.samples = samples;
        }
    }
    // Shift from the tail; no intermediate position becomes a new input.
    if p.sync.is_some(){moves.sort_by_key(|(_,_,start)|std::cmp::Reverse(*start));}
    for (track, id, start) in moves {
        let op = if p.sync.is_some() {
            Edit::MoveVideo {
                id,
                track,
                start_frame: start + p.frames,
            }
        } else {
            Edit::RemoveMedia { id }
        };
        mutate(d, &op)?;
    }
    mutate(
        d,
        &Edit::InsertMedia {
            id: p.id.clone(),
            asset: p.asset.clone(),
            video_track: p.track.clone(),
            dialogue_track: p.dialogue.clone(),
            start_frame: p.at,
            frames: p.frames,
            source_start: p.source_start,
        },
    )
}
