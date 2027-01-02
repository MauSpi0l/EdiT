//! Schema 2. Media time is measured in samples, sequence time in frames.
use crate::{
    time::{Rate, TimeRange},
    OutputProfile, Result, SR,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Video,
    Dialogue,
    Music,
    Graphics,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Media(String),
    Composition(String),
    Loop(String),
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub path: String,
    pub audio: bool,
    pub available_samples: Option<i64>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Composition {
    pub text: String,
    pub template: String,
    pub owner: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub id: String,
    pub source: Source,
    pub timeline: TimeRange,
    pub source_range: TimeRange,
    pub linked_group: Option<String>,
    pub locked: bool,
    pub effects: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Track {
    pub id: String,
    /// Nombre visible de la pista (`ed.rename` nativo): el `id` es la
    /// identidad estable que referencian clips/mezcla/conexiones y
    /// nunca cambia al renombrar. Ausente en journals previos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub role: Role,
    pub items: Vec<Item>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Sequence {
    pub id: String,
    pub profile: OutputProfile,
    pub frames: i64,
    pub samples: i64,
    pub assets: BTreeMap<String, Asset>,
    pub compositions: BTreeMap<String, Composition>,
    pub tracks: Vec<Track>,
}
impl Sequence {
    pub fn validate(&self) -> Result<()> {
        self.validate_tracks(true)
    }

    /// New editorial sessions can have an empty bin or audio before the first picture.
    /// The normal delivery and migration contract still requires a video item.
    pub fn validate_authoring(&self) -> Result<()> {
        if !self.tracks.iter().any(|track| track.role == Role::Video) {
            return Err("missing video track".into());
        }
        self.validate_tracks(false)
    }

    fn validate_tracks(&self, require_video: bool) -> Result<()> {
        self.profile.validate()?;
        let fps = self.profile.fps;
        if self.id.is_empty()
            || self.frames <= 0
            || self.samples != self.profile.checked_samples_at(self.frames.try_into()?)?
        {
            return Err("invalid sequence duration".into());
        }
        for (id, a) in &self.assets {
            if id.len() != 64
                || !id.bytes().all(|b| b.is_ascii_hexdigit())
                || a.path.is_empty()
                || a.available_samples.is_some_and(|v| v <= 0)
            {
                return Err("invalid asset".into());
            }
        }
        let mut tracks = HashSet::new();
        let mut ids = HashSet::new();
        let mut effects = HashSet::new();
        let mut links: HashMap<&str, Vec<(&Role, &Item)>> = HashMap::new();
        let mut videos = HashMap::new();
        for t in &self.tracks {
            if t.id.is_empty() || !tracks.insert(&t.id) {
                return Err("duplicate track".into());
            }
            if t.name.as_ref().is_some_and(|n| {
                n.trim().is_empty() || n.chars().count() > 128 || n.chars().any(char::is_control)
            }) {
                return Err("invalid track name".into());
            }
            let mut end = 0;
            for c in &t.items {
                let r = c.timeline;
                let s = c.source_range;
                if c.id.is_empty()
                    || !ids.insert(&c.id)
                    || r.start.rate() != fps
                    || r.end_exclusive.rate() != fps
                    || r.start.ticks < end
                    || r.end_exclusive.ticks <= r.start.ticks
                    || r.end_exclusive.ticks > self.frames
                {
                    return Err("duplicate, unordered, empty or overlapping item".into());
                }
                end = r.end_exclusive.ticks;
                let (a, b) = r.sample_span(SR as u32)?;
                if s.start.ticks < 0 || s.end_exclusive.ticks <= s.start.ticks {
                    return Err("invalid source bounds".into());
                }
                let (rate, duration) = match (&t.role, &c.source) {
                    (Role::Graphics, Source::Composition(id)) => {
                        let comp = self.compositions.get(id).ok_or("unknown composition")?;
                        if comp.text.is_empty() || s.start.ticks != 0 {
                            return Err("invalid title".into());
                        }
                        (fps, end - r.start.ticks)
                    }
                    (Role::Music, Source::Loop(id)) => {
                        if !self.assets.get(id).is_some_and(|v| v.audio) || s.start.ticks != 0 {
                            return Err("invalid loop".into());
                        }
                        (Rate::AUDIO_48K, b - a)
                    }
                    (Role::Video | Role::Dialogue, Source::Media(id)) => {
                        let media = self.assets.get(id).ok_or("unknown media")?;
                        if media
                            .available_samples.is_none_or(|limit| s.end_exclusive.ticks > limit)
                            || (t.role == Role::Dialogue
                                && !media.audio)
                        {
                            return Err("invalid media bounds or dialogue".into());
                        }
                        if t.role == Role::Video {
                            videos.insert(&c.id, c);
                        }
                        (Rate::AUDIO_48K, b - a)
                    }
                    _ => return Err("source does not match track".into()),
                };
                if s.start.rate() != rate
                    || s.end_exclusive.rate() != rate
                    || s.end_exclusive.ticks - s.start.ticks != duration
                {
                    return Err("source duration mismatch".into());
                }
                if let Some(g) = &c.linked_group {
                    if g.is_empty() {
                        return Err("empty link".into());
                    }
                    links.entry(g).or_default().push((&t.role, c));
                }
                if c.effects.iter().any(|e| e.is_empty() || !effects.insert(e)) {
                    return Err("invalid effect id".into());
                }
            }
        }
        if require_video && videos.is_empty() {
            return Err("missing video".into());
        }
        for pair in links.values() {
            if pair.len() != 2
                || !pair.iter().any(|x| *x.0 == Role::Video)
                || !pair.iter().any(|x| *x.0 == Role::Dialogue)
            {
                return Err("invalid AV group".into());
            }
            let (v, a) = (pair[0].1, pair[1].1);
            if v.timeline != a.timeline
                || v.source != a.source
                || v.source_range != a.source_range
                || v.locked != a.locked
            {
                return Err("AV desync".into());
            }
        }
        for t in &self.tracks {
            for item in &t.items {
                if let Source::Composition(id) = &item.source {
                    let owner = videos
                        .get(&self.compositions[id].owner)
                        .ok_or("missing title owner")?;
                    if item.timeline.start.ticks < owner.timeline.start.ticks
                        || item.timeline.end_exclusive.ticks > owner.timeline.end_exclusive.ticks
                        || item.locked != owner.locked
                    {
                        return Err("title outside owner".into());
                    }
                }
            }
        }
        Ok(())
    }
}
