//! FilmCraft split_track_item (MIT, third_party/filmcraft/LICENSE-MIT),
//! adapted to V2 frame boundaries and the existing linked sample-accurate split.
use crate::{commands::Edit, migration::Document};
use douno_core::project_v2::Role;

/// A track with a gap or a cut exactly at the cursor contributes no command.
/// Do not silently skip locked groups. The journal rejects the entire plan.
pub fn cut_all(doc: &Document, frame: i64, revision: u64) -> Vec<Edit> {
    doc.sequence.tracks.iter()
        .filter(|track| track.role == Role::Video)
        .filter_map(|track| track.items.iter().find(|i| {
            i.timeline.start.ticks < frame && frame < i.timeline.end_exclusive.ticks
        }))
        .enumerate()
        .map(|(index, clip)| Edit::SplitVideo {
            id: clip.id.clone(),
            at_frame: frame,
            new_id: format!("v:all-{revision}-{frame}-{index}"),
        }).collect()
}

/// Batch exception limited to independent clips at one cursor position.
pub(crate) fn parallel_cut(ops: &[Edit]) -> bool {
    let Some(Edit::SplitVideo { at_frame, .. }) = ops.first() else { return false };
    let mut ids = std::collections::HashSet::new();
    ops.iter().all(|op| matches!(op, Edit::SplitVideo { id, at_frame: f, .. }
        if f == at_frame && ids.insert(id)))
}

pub fn audio_range(doc: &Document, start: u64, end: u64) -> crate::Result<(u64,u64)> {
    if start >= end || end > doc.sequence.frames as u64 {
        return Err("Intervalo de audio fuera de la secuencia".into());
    }
    let clock = crate::timebase::Clock::new(doc.sequence.profile.fps)?;
    Ok((clock.boundary(start)?, clock.span(start,end)?))
}
