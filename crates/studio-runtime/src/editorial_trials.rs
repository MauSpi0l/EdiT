//! E11. Exact cut comparison via the Rust OTIO adapter. Does not infer operator identity,
//! creative quality or display latency from a matching timeline.
use super::*;
use commands::{Action, Edit, View};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, PartialEq, Eq)]
struct Cut {
    track: usize,
    hash: String,
    at: i64,
    frames: i64,
    source_sample: i64,
}
fn cuts(view: &View, path: &Path) -> Result<Vec<Cut>> {
    let Action::Edit { ops } = otio::read(view, path, 0)? else {
        return Err(err("Expected OTIO video edits"));
    };
    let mut map = BTreeMap::new();
    let mut clips = vec![];
    for op in ops {
        match op {
            Edit::AddVideoTrack { id } => {
                map.insert(id, map.len());
            }
            Edit::InsertMedia {
                video_track,
                asset,
                start_frame,
                frames,
                source_start,
                ..
            } => {
                clips.push(Cut {
                    track: *map.get(&video_track).ok_or("Unknown lane")?,
                    hash: asset,
                    at: start_frame,
                    frames,
                    source_sample: source_start,
                });
            }
            _ => return Err(err("Unsupported operation in cut comparison")),
        }
    }
    Ok(clips)
}
pub fn compare(v: &View, reference: &Path, candidate: &Path) -> Result<Value> {
    let a = cuts(v, reference)?;
    let b = cuts(v, candidate)?;
    let diffs: Vec<_> = (0..a.len().max(b.len()))
        .filter(|&i| a.get(i) != b.get(i))
        .collect();
    Ok(
        json!({"scope":"ordered picture cuts, lane, source hash, start sample and frame interval only",
        "reference_cuts":a.len(),"candidate_cuts":b.len(),"match":diffs.is_empty(),"differing_positions":diffs}),
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Study {
    task: String,
    hardware: String,
    premiere_build: String,
    edit_build: String,
    reference: String,
    pairs: Vec<Pair>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    operator: String,
    edit_first: bool,
    edit: Trial,
    premiere: Trial,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trial {
    otio: String,
    recording: String,
    elapsed_ms: u64,
    actions_ms: Vec<u64>,
}
fn evidence(root: &Path, name: &str) -> Result<PathBuf> {
    let p = root.join(name).canonicalize()?;
    if !p.starts_with(root) || !p.is_file() || p.metadata()?.len() == 0 {
        return Err(err("Missing local trial evidence"));
    }
    Ok(p)
}
fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    (values[(values.len() - 1) / 2] + values[values.len() / 2]) / 2.
}
pub fn study(v: &View, path: &Path) -> Result<Value> {
    let path = path.canonicalize()?;
    let root = path.parent().ok_or("No study directory")?;
    if path.metadata()?.len() > 1048576 {
        return Err(err("Study too large"));
    }
    let s: Study = serde_json::from_slice(&fs::read(&path)?)?;
    if [&s.task, &s.hardware, &s.premiere_build, &s.edit_build]
        .iter()
        .any(|x| x.trim().is_empty())
        || !(5..=100).contains(&s.pairs.len())
    {
        return Err(err(
            "Specify task, hardware, both builds and 5–100 paired operators",
        ));
    }
    let first = s.pairs.iter().filter(|p| p.edit_first).count();
    if first.abs_diff(s.pairs.len() - first) > 1 {
        return Err(err("Counterbalance editor order"));
    }
    let reference = evidence(root, &s.reference)?;
    let expected = cuts(v, &reference)?;
    let mut operators = BTreeSet::new();
    let mut recordings = BTreeSet::new();
    let mut elapsed = vec![];
    let mut actions = vec![];
    let mut audit = vec![];
    for p in &s.pairs {
        if p.operator.trim().is_empty() || !operators.insert(p.operator.trim()) {
            return Err(err("Duplicate or empty operator"));
        }
        for trial in [&p.edit, &p.premiere] {
            let a = &trial.actions_ms;
            if trial.elapsed_ms == 0
                || a.is_empty()
                || a.windows(2).any(|w| w[1] <= w[0])
                || a.last().is_some_and(|n| *n > trial.elapsed_ms)
            {
                return Err(err("Invalid action log"));
            }
            let video = hash(&evidence(root, &trial.recording)?)?;
            if !recordings.insert(video.clone()) {
                return Err(err("Reused session recording"));
            }
            let file = evidence(root, &trial.otio)?;
            if cuts(v, &file)? != expected {
                return Err(err("Cut mismatch. No speed claim permitted"));
            }
            audit.push(json!({"recording_sha256":video,"otio_sha256":hash(&file)?}));
        }
        elapsed.push(100. * (1. - p.edit.elapsed_ms as f64 / p.premiere.elapsed_ms as f64));
        actions.push(
            100. * (1. - p.edit.actions_ms.len() as f64 / p.premiere.actions_ms.len() as f64),
        );
    }
    Ok(
        json!({"scope":"paired picture-cut task only; self-reported sessions require independent review",
        "task":s.task,"hardware":s.hardware,"edit":s.edit_build,"premiere":s.premiere_build,
        "operators":operators.len(),"median_time_reduction_percent":median(elapsed),
        "median_action_reduction_percent":median(actions),"evidence":audit,"reference_sha256":hash(&reference)?}),
    )
}
