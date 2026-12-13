//! Derived source-use index. Ranges are half-open in 48 kHz media ticks.
use super::*;
use douno_core::project_v2::Source;
use std::collections::{BTreeMap, BTreeSet};
#[derive(Default, Debug, Serialize)]
pub struct Usage {
    pub path: String,
    pub sequences: BTreeSet<String>,
    pub subclips: BTreeSet<String>,
    pub intervals: Vec<[i64; 2]>,
    pub full_loop: bool,
}
impl Usage {
    pub fn unused(&self) -> bool {
        self.sequences.is_empty() && self.subclips.is_empty()
    }
    fn merge(&mut self) {
        self.intervals.sort_unstable();
        let mut n = 0;
        for j in 0..self.intervals.len() {
            let [a, b] = self.intervals[j];
            if n > 0 && a <= self.intervals[n - 1][1] {
                self.intervals[n - 1][1] = self.intervals[n - 1][1].max(b);
            } else {
                self.intervals[n] = [a, b];
                n += 1;
            }
        }
        self.intervals.truncate(n);
    }
}
pub fn index(doc: &migration::Document, handles: i64) -> Result<BTreeMap<String, Usage>> {
    if handles < 0 {
        return Err("Margen negativo".into());
    }
    let mut out = BTreeMap::<String, Usage>::new();
    let stored = organization::catalog(doc)?;
    for seq in std::iter::once(&doc.sequence).chain(stored.values().map(|s| &s.sequence)) {
        for (id, a) in &seq.assets {
            out.entry(id.clone()).or_default().path.clone_from(&a.path);
        }
        for item in seq.tracks.iter().flat_map(|t| &t.items) {
            let id = match &item.source {
                Source::Media(id) | Source::Loop(id) => id,
                Source::Composition(_) => continue,
            };
            let a = seq.assets.get(id).ok_or("Medio ausente del registro")?;
            let u = out.get_mut(id).ok_or("Medio sin identificar")?;
            u.sequences.insert(seq.id.clone());
            if matches!(item.source, Source::Loop(_)) {
                u.full_loop = true;
                continue;
            }
            u.intervals.push([
                item.source_range.start.ticks.saturating_sub(handles).max(0),
                item.source_range
                    .end_exclusive
                    .ticks
                    .saturating_add(handles)
                    .min(a.available_samples.unwrap_or(i64::MAX)),
            ]);
        }
    }
    for (id, clip) in organization::subclips(doc)? {
        let u = out.get_mut(&clip.asset).ok_or("Subclip sin medio")?;
        u.subclips.insert(id);
        u.intervals.push([
            clip.source_in.saturating_sub(handles).max(0),
            clip.source_out.saturating_add(handles).min(
                doc.sequence
                    .assets
                    .get(&clip.asset)
                    .and_then(|a| a.available_samples)
                    .unwrap_or(i64::MAX),
            ),
        ]);
    }
    for u in out.values_mut() {
        u.merge()
    }
    Ok(out)
}
#[test]
fn merged_ranges() {
    let mut u = Usage {
        intervals: vec![[12, 14], [2, 7], [5, 8], [8, 9], [2, 3]],
        ..Default::default()
    };
    u.merge();
    assert_eq!(u.intervals, [[2, 9], [12, 14]]);
}
