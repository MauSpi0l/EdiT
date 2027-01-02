//! Explicit lossless import. Studio may use the v1 projection only after exact verification.
use super::*;
use douno_core::{
    project_v2::*,
    time::{Rate, RationalTime, TimeRange},
    Clip, OutputProfile,
};
use std::collections::BTreeMap;
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub schema: u32,
    pub sequence: Sequence,
    pub effects: BTreeMap<String, Effect>,
    pub settings: Value,
    pub original_v1: String,
    pub original_sha256: String,
    pub dependencies_sha256: String,
    pub warnings: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Effect {
    pub owner: String,
    pub domain: String,
    pub digest: String,
    pub parameters: Value,
}
fn range(a: i64, b: i64, rate: Rate) -> Result<TimeRange> {
    Ok(TimeRange::new_timeline(
        RationalTime::new(a, rate)?,
        RationalTime::new(b, rate)?,
    )?)
}
fn track(id: &str, role: Role) -> Track {
    Track {
        id: id.into(),
        name: None,
        role,
        items: vec![],
    }
}
fn digest(s: &str) -> String {
    format!("{:x}", Sha256::digest(s.as_bytes()))
}
// This sentinel cannot be a V1 JSON document. Only the journal accepts it.
const NEW_SEQUENCE: &str = "edit:empty-sequence:1";

impl Document {
    pub fn native_start(&self) -> bool {
        self.original_v1 == NEW_SEQUENCE
    }

    pub(crate) fn check_edit(&self) -> Result<()> {
        if self.native_start() {
            self.sequence.validate_authoring()?;
        } else {
            self.sequence.validate()?;
        }
        Ok(())
    }

    pub fn has_picture(&self) -> bool {
        self.sequence.tracks.iter().any(|t| t.role == Role::Video && !t.items.is_empty())
    }
}

/// Keep the positive clock invariant without creating a clip, asset or output frame.
pub(crate) fn new_sequence(profile: &str) -> Result<(Document, Project)> {
    let (width, height) = dimensions(profile)?;
    let p = Project {
        profile: profile.into(), video_backend: VideoBackend::Native,
        normalize: false, clean_dialogue: false, ..Default::default()
    };
    let mut settings = serde_json::to_value(&p)?;
    settings.as_object_mut().ok_or("Invalid project settings")?.remove("shots");
    let sequence = Sequence {
        id: "sequence:1".into(),
        profile: OutputProfile {width, height, fps: Rate::FPS_30},
        frames: 1, samples: SPF as i64,
        tracks: vec![track("V1",Role::Video),track("V2",Role::Video),
                     track("A1",Role::Dialogue),track("A2",Role::Dialogue),track("G1",Role::Graphics)],
        assets: BTreeMap::new(), compositions: BTreeMap::new(),
    };
    sequence.validate_authoring()?;
    Ok((Document {
        schema: 2, sequence, settings, effects: BTreeMap::new(),
        original_v1: NEW_SEQUENCE.into(), original_sha256: digest(NEW_SEQUENCE),
        dependencies_sha256: fingerprint(&p)?, warnings: vec![],
    },p))
}

pub(crate) fn journal_origin(doc: &Document, base: &Path) -> Result<Project> {
    if !doc.native_start() {
        return verified(&serde_json::to_string(doc)?, base).map(|(_,p)|p);
    }
    let (expected, p) = new_sequence(doc.settings["profile"].as_str().ok_or("Missing profile")?)?;
    if doc != &expected {
        return Err(err("Altered new project baseline"));
    }
    Ok(p)
}

fn project(raw: &str, base: &Path) -> Result<(Document, Project)> {
    let p = resolve_v1(raw, base)?;
    let original: Project = serde_json::from_str(raw)?;
    let total = validate(&p)?;
    let (width, height) = dimensions(&p.profile)?;
    let profile = OutputProfile {
        width,
        height,
        fps: Rate::FPS_30,
    };
    let samples = profile.checked_samples_at(total)?;
    let deps = fingerprint(&p)?;
    let mut settings: Value = serde_json::from_str(raw)?;
    if ["_edit_sequence_catalog_v1","_edit_subclips_v1","_edit_storyline_v1","_edit_connections_v1"].iter().any(|k|settings.get(*k).is_some())||settings.get("_edit_track_locks_v1").is_some()||settings.get("_edit_ingested_v1").is_some()||settings.get("_edit_color_adjustments_v1").is_some()||settings.get("_edit_film_finish_v1").is_some()||settings.get("_edit_camera_groups_v1").is_some()||settings.get("_edit_primitivas_v1").is_some()||settings.get("_edit_mezcla_v1").is_some()||settings.get("_edit_planes_aplicados_v1").is_some()||settings.get("_edit_subtitulos_v1").is_some()||settings.get("_edit_ecap_params_v1").is_some(){return Err(err("Reserved journal ingestion field in baseline"))}
    let shots = settings
        .as_object_mut()
        .ok_or("object required")?
        .remove("shots")
        .ok_or("shots required")?;
    let mut warnings = vec![
        "Compatible projection only. Global mix, fit, look and backend remain Studio settings."
            .into(),
    ];
    let typed = serde_json::to_value(&original)?;
    for k in settings.as_object().ok_or("settings")?.keys() {
        if typed.get(k).is_none() {
            warnings.push(format!("Preserved unmodeled project field: {k}"))
        }
    }
    let mut v = track("V1", Role::Video);
    let mut a = track("A1", Role::Dialogue);
    let mut m = track("A2", Role::Music);
    let mut g = track("G1", Role::Graphics);
    let mut assets = BTreeMap::new();
    let mut compositions = BTreeMap::new();
    let mut effects = BTreeMap::new();
    let mut pos = 0u64;
    for (i, s) in p.shots.iter().enumerate() {
        for k in shots[i].as_object().ok_or("shot")?.keys() {
            if typed["shots"][i].get(k).is_none() {
                warnings.push(format!("Preserved unmodeled shot field: {i}.{k}"))
            }
        }
        let src = &original.shots[i];
        let asset = Asset {
            path: src.path.clone(),
            audio: s.has_audio,
            available_samples: Some(profile.checked_samples_at(s.available)?),
        };
        let existing = assets.entry(s.sha256.clone()).or_insert(asset);
        if existing.audio != s.has_audio
            || existing.available_samples != Some(profile.checked_samples_at(s.available)?)
        {
            return Err(err("Conflicting duplicate asset metadata"));
        }
        let c = Clip {
            id: i as u64,
            asset_id: s.sha256.clone(),
            start_frame: pos,
            frames: s.frames,
            source_start: profile.checked_samples_at(s.start)?.try_into()?,
            locked: s.locked,
        };
        let timing = c.timing(&profile)?;
        let mut item = Item {
            id: format!("v:{}", s.id),
            source: Source::Media(s.sha256.clone()),
            timeline: timing.timeline,
            source_range: timing.source,
            linked_group: s.dialogue.then(|| format!("av:{}", s.id)),
            locked: s.locked,
            effects: vec![],
        };
        if s.dialogue {
            a.items.push(Item {
                id: format!("a:{}", s.id),
                ..item.clone()
            });
        }
        if !s.native_style.is_empty() {
            let id = format!("fx:{}", s.id);
            let mut parameters: Value = serde_json::from_slice(&fs::read(&s.native_style)?)?;
            for k in ["layers", "clip_groups", "retime"] {
                if let Some(map) = parameters.get_mut(k).and_then(Value::as_object_mut) {
                    if let Some(layer) = map.remove("1") {
                        map.insert(item.id.clone(), layer);
                    }
                }
            }
            effects.insert(
                id.clone(),
                Effect {
                    owner: item.id.clone(),
                    domain: "clip".into(),
                    digest: connector::style_hash(s)?,
                    parameters,
                },
            );
            item.effects.push(id);
            warnings.push(format!("{}: native style retained with clip-local timing. Compatible uses the original style file.",s.id));
        }
        if !s.title.is_empty() {
            let id = format!("title:{}", s.id);
            let n = i64::try_from(s.frames.min(read_frames(&s.title).max(135)))?;
            let start = timing.timeline.start.ticks;
            compositions.insert(
                id.clone(),
                Composition {
                    text: s.title.clone(),
                    template: s.template.clone(),
                    owner: item.id.clone(),
                },
            );
            g.items.push(Item {
                id: format!("g:{}", s.id),
                source: Source::Composition(id),
                timeline: range(
                    start,
                    start.checked_add(n).ok_or("title overflow")?,
                    profile.fps,
                )?,
                source_range: range(0, n, profile.fps)?,
                linked_group: None,
                locked: s.locked,
                effects: vec![],
            });
        }
        v.items.push(item);
        pos = pos.checked_add(s.frames).ok_or("sequence overflow")?;
    }
    if !p.music.is_empty() {
        let id = hash(Path::new(&p.music))?;
        assets.entry(id.clone()).or_insert(Asset {
            path: original.music.clone(),
            audio: true,
            available_samples: None,
        });
        m.items.push(Item {
            id: "music:1".into(),
            source: Source::Loop(id),
            timeline: range(0, total.try_into()?, profile.fps)?,
            source_range: range(0, samples, Rate::AUDIO_48K)?,
            linked_group: None,
            locked: false,
            effects: vec![],
        });
    }
    let sequence = Sequence {
        id: "sequence:1".into(),
        profile,
        frames: total.try_into()?,
        samples,
        assets,
        compositions,
        tracks: vec![v, a, m, g],
    };
    sequence.validate()?;
    if deps != fingerprint(&p)? {
        return Err(err("Dependencies changed during migration"));
    }
    Ok((
        Document {
            schema: 2,
            sequence,
            effects,
            settings,
            original_v1: raw.into(),
            original_sha256: digest(raw),
            dependencies_sha256: deps,
            warnings,
        },
        p,
    ))
}
pub fn verified(raw: &str, base: &Path) -> Result<(Document, Project)> {
    let d: Document = serde_json::from_str(raw)?;
    if d.schema != 2 || digest(&d.original_v1) != d.original_sha256 {
        return Err(err("Invalid schema or altered original"));
    }
    d.sequence.validate()?;
    let (expected, p) = project(&d.original_v1, base)?;
    if d != expected {
        return Err(err(
            "Cannot project to Compatible without loss. Check edits and dependencies.",
        ));
    }
    Ok((d, p))
}
fn paths(input: &Path, out: &Path) -> Result<(String, PathBuf)> {
    let src = fs::canonicalize(input)?;
    let base = fs::canonicalize(parent(&src))?;
    if fs::canonicalize(parent(out))? != base || out.exists() {
        return Err(err(
            "Choose a new sibling file to preserve relative media paths",
        ));
    }
    Ok((fs::read_to_string(src)?, base))
}
pub fn migrate(input: &Path, out: &Path) -> Result<Document> {
    let (raw, base) = paths(input, out)?;
    let (d, _) = project(&raw, &base)?;
    let encoded = serde_json::to_string_pretty(&d)?;
    let (roundtrip, _) = verified(&encoded, &base)?;
    if roundtrip.original_v1 != fs::read_to_string(input)? {
        return Err(err("Input changed during migration"));
    }
    save_new(out, &d)?;
    Ok(d)
}
pub fn restore(input: &Path, out: &Path) -> Result<()> {
    let (raw, base) = paths(input, out)?;
    let (d, _) = verified(&raw, &base)?;
    let temp = Temp::new(&base)?;
    let path = temp.0.join("restored");
    let mut f = File::create(&path)?;
    f.write_all(d.original_v1.as_bytes())?;
    f.sync_all()?;
    drop(f);
    fs::hard_link(path, out)?;
    Ok(())
}
