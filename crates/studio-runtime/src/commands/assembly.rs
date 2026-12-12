//! All positions refer to the unmodified sequence. Split from right to left
//! using the same source-sample accounting and ownership checks as manual cuts.
use super::*;
pub(super) fn apply_plan(
    d: &mut migration::Document,
    prefix: &str,
    cuts: &[i64],
    remove: &[[i64; 2]],
) -> Result<()> {
    let total = d.sequence.frames;
    if !valid_id(prefix)
        || prefix.len() > 64
        || cuts.len() + remove.len() > 32
        || cuts.is_empty() == remove.is_empty()
    {
        return Err(err("Selecciona entre uno y 32 cortes o intervalos"));
    }
    if cuts.iter().any(|&n| n <= 0 || n >= total)
        || cuts.windows(2).any(|p| p[0] >= p[1])
        || remove.iter().any(|&[a, b]| a < 0 || a >= b || b > total)
        || remove.windows(2).any(|p| p[0][1] > p[1][0])
    {
        return Err(err("Revisa el orden y los límites de los cortes"));
    }
    let shortened = total - remove.iter().map(|[a, b]| b - a).sum::<i64>();
    if shortened < 1 {
        return Err(err("Conserva parte del montaje"));
    }
    let mut points = cuts.to_vec();
    points.extend(remove.iter().flatten().copied());
    points.sort_unstable();
    points.dedup();
    let mut serial = 0;
    for at in points.into_iter().rev() {
        let ids: Vec<_> = d
            .sequence
            .tracks
            .iter()
            .filter(|t| t.role == Role::Video)
            .flat_map(|t| &t.items)
            .filter(|i| i.timeline.start.ticks < at && at < i.timeline.end_exclusive.ticks)
            .map(|i| i.id.clone())
            .collect();
        if !cuts.is_empty() && ids.is_empty() {
            return Err(err("Hay un corte sobre un hueco o límite existente"));
        }
        for id in ids {
            serial += 1;
            if serial > 128 {
                return Err(err("Reduce el número de pistas o cortes"));
            }
            mutate(
                d,
                &Edit::SplitVideo {
                    id,
                    at_frame: at,
                    new_id: format!("{prefix}:{serial}"),
                },
            )?;
        }
    }
    if remove.is_empty() {
        return Ok(());
    }
    let samples = d
        .sequence
        .profile
        .checked_samples_at(shortened.try_into()?)?;
    let mut deletes = Vec::new();
    for track in &d.sequence.tracks {
        for item in &track.items {
            let a = item.timeline.start.ticks;
            let b = item.timeline.end_exclusive.ticks;
            if track.role == Role::Music {
                continue;
            }
            if remove.iter().any(|&[l, r]| a < r && l < b) {
                match track.role {
                    Role::Video => deletes.push(item.id.clone()),
                    Role::Dialogue if item.linked_group.is_some() => (),
                    _ => return Err(err(
                        "El recorte afecta un gráfico o audio independiente. Revisa el intervalo",
                    )),
                }
            }
        }
    }
    if deletes.len() > 256 {
        return Err(err("Reduce el tamaño del lote"));
    }
    for id in deletes {
        mutate(d, &Edit::RemoveMedia { id })?
    }
    for track in &mut d.sequence.tracks {
        for i in &mut track.items {
            if track.role == Role::Music {
                if i.locked
                    || i.timeline.start.ticks != 0
                    || i.timeline.end_exclusive.ticks != total
                    || !matches!(i.source, Source::Loop(_))
                {
                    return Err(err(
                        "La base musical debe cubrir la secuencia y estar desbloqueada",
                    ));
                }
                i.timeline.end_exclusive.ticks = shortened;
                i.source_range.end_exclusive.ticks = samples;
                continue;
            }
            let a = i.timeline.start.ticks;
            let delta = remove
                .iter()
                .filter(|p| p[1] <= a)
                .map(|[l, r]| r - l)
                .sum::<i64>();
            if delta > 0 {
                if i.locked || !i.effects.is_empty() {
                    return Err(err(
                        "Hay un clip bloqueado o con efectos que requiere revisión",
                    ));
                }
                i.timeline.start.ticks -= delta;
                i.timeline.end_exclusive.ticks -= delta;
            }
        }
    }
    d.sequence.frames = shortened;
    d.sequence.samples = samples;
    Ok(())
}
