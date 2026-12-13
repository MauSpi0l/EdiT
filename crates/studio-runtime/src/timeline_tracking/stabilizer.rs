use super::*;
use douno_linear_render::layer_fx::Stabilizer;
pub fn analyze(j: &Path, id: &str, revision: u64, radius: usize, r: &Runner) -> Result<Stabilizer> {
    let (d, original, status) = commands::render_snapshot(j)?;
    if status.revision != revision || radius > 120 {
        return Err(err("Stale camera analysis"));
    }
    let i = d
        .sequence
        .tracks
        .iter()
        .filter(|t| t.role == Role::Video)
        .flat_map(|t| &t.items)
        .find(|i| i.id == id && !i.locked)
        .ok_or("Select unlocked video")?;
    let Source::Media(sha) = &i.source else {
        return Err(err("Expected media"));
    };
    let shot = original
        .shots
        .iter()
        .find(|s| s.sha256 == *sha)
        .ok_or("Unverified camera source")?;
    let clock = timebase::Clock::new(d.sequence.profile.fps)?;
    let at = i.timeline.start.ticks as u64;
    let n = i.timeline.end_exclusive.ticks as u64 - at;
    if !(2..=120).contains(&n) {
        return Err(err("Camera range 2..120"));
    }
    let start_sample = u64::try_from(i.source_range.start.ticks)?;
    let asset = douno_core::Asset {
        id: sha.clone(),
        path: PathBuf::from(&shot.path),
        map: douno_core::ClipMap {
            schema: douno_core::SCHEMA,
            hash: sha.clone(),
            analyzer: "camera".into(),
            duration: shot.available.checked_mul(SPF).ok_or("Duration overflow")?,
            motion: vec![],
            scene_candidates: vec![],
            voice_candidates: vec![],
            has_audio: shot.has_audio,
        },
    };
    let samples = (0..n)
        .map(|f| {
            Ok(start_sample
                .checked_add(clock.span(at, at + f)?)
                .ok_or("Sample overflow")?)
        })
        .collect::<Result<Vec<_>>>()?;
    let path =
        douno_linear_render::tracking::camera_path(&asset, &samples, original.assume_sdr, &|| {
            r.check().is_err()
        })?;
    let offsets: Vec<[i32; 2]> = path
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let span = &path[i.saturating_sub(radius)..(i + radius + 1).min(path.len())];
            std::array::from_fn(|k| {
                ((p[k] - span.iter().map(|q| q[k]).sum::<f64>() / span.len() as f64) * 1e6).round()
                    as i32
            })
        })
        .collect();
    let edge = offsets
        .iter()
        .flatten()
        .map(|v| v.unsigned_abs())
        .max()
        .unwrap_or(0);
    if edge > 250000 {
        return Err(err("Camera crop requires >2× zoom"));
    }
    let zoom_ppm = (1e6 / (1. - 2. * edge as f64 / 1e6)).ceil() as u32;
    Ok(Stabilizer {
        start_sample,
        offsets,
        zoom_ppm,
    })
}
