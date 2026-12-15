//! Project-wide labels and sequence-local overrides. Missing assignments resolve by media kind.
use crate::{
    migration::Document,
    organization::{put, read},
    Result,
};
use douno_core::project_v2::Role;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub(crate) const LINKS: &str = "_edit_role_links_v1";
const REG: &str = "_edit_roles_v1";
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Label {
    pub name: String,
    pub color: [u8; 3],
    pub parent: Option<String>,
    pub enabled: bool,
}
#[derive(Clone, Debug, Default)]
pub struct Roles {
    pub labels: BTreeMap<String, Label>,
    pub links: BTreeMap<String, String>,
}
pub fn base(kind: &Role) -> &'static str {
    match kind {
        Role::Music => "music",
        Role::Dialogue => "dialogue",
        Role::Video => "video",
        Role::Graphics => "graphics",
    }
}
impl Roles {
    pub fn load(d: &Document) -> Result<Self> {
        let mut r = Self {
            labels: read(d, REG)?,
            links: read(d, LINKS)?,
        };
        for (id, name, parent, color) in [
            ("audio", "Audio", None, [111, 190, 173]),
            ("dialogue", "Diálogo", Some("audio"), [68, 185, 157]),
            ("music", "Música", Some("audio"), [166, 193, 91]),
            ("effects", "Efectos", Some("audio"), [232, 150, 78]),
            ("video", "Video", None, [93, 143, 227]),
            ("graphics", "Gráficos", None, [178, 128, 227]),
        ] {
            r.labels.entry(id.into()).or_insert_with(|| Label {
                name: name.into(),
                parent: parent.map(String::from),
                color,
                enabled: true,
            });
        }
        r.check()?;
        Ok(r)
    }
    fn check(&self) -> Result<()> {
        if self.labels.len() > 256 || self.links.values().any(|x| !self.labels.contains_key(x)) {
            return Err("Invalid role registry".into());
        }
        for (id, v) in &self.labels {
            if id.is_empty()
                || id.len() > 64
                || v.name.trim().is_empty()
                || v.name.len() > 96
                || v.name.chars().any(char::is_control)
            {
                return Err("Invalid role name".into());
            }
            let mut cur = Some(id);
            for _ in 0..16 {
                let Some(k) = cur else { break };
                cur = self
                    .labels
                    .get(k)
                    .ok_or("Unknown role parent")?
                    .parent
                    .as_ref();
            }
            if cur.is_some() {
                return Err("Role cycle or depth >16".into());
            }
        }
        Ok(())
    }
    pub fn id(&self, item: &str, kind: &Role) -> &str {
        self.links.get(item).map_or(base(kind), String::as_str)
    }
    pub fn ancestors<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a str> {
        std::iter::successors(Some(id), |v| self.labels.get(*v)?.parent.as_deref()).take(16)
    }
    pub fn path(&self, id: &str) -> String {
        let mut names = self
            .ancestors(id)
            .map(|x| self.labels[x].name.as_str())
            .collect::<Vec<_>>();
        names.reverse();
        names.join(" › ")
    }
    pub fn enabled(&self, item: &str, kind: &Role) -> bool {
        self.ancestors(self.id(item, kind))
            .all(|k| self.labels[k].enabled)
    }
    pub fn bus(&self, item: &str, kind: &Role) -> &'static str {
        for k in self.ancestors(self.id(item, kind)) {
            match k {
                "music" => return "music",
                "effects" => return "effects",
                "dialogue" => return "dialogue",
                _ => (),
            }
        }
        base(kind)
    }
}
pub(crate) fn define(d: &mut Document, id: &str, label: &Label) -> Result<()> {
    let mut r = Roles::load(d)?;
    if matches!(
        id,
        "audio" | "video" | "graphics" | "dialogue" | "music" | "effects"
    ) && r.labels[id].parent != label.parent
    {
        return Err("Fixed root role".into());
    }
    r.labels.insert(id.into(), label.clone());
    r.check()?;
    put(d, REG, &r.labels)
}
pub(crate) fn assign(d: &mut Document, id: &str, role: &str) -> Result<()> {
    let mut r = Roles::load(d)?;
    let t = d
        .sequence
        .tracks
        .iter()
        .find(|t| t.items.iter().any(|i| i.id == id && !i.locked))
        .ok_or("Unknown or locked clip")?;
    if crate::editorial_tools::track_locked(d, &t.id) || !r.labels.contains_key(role) {
        return Err("Locked track or unknown role".into());
    }
    if role == base(&t.role) {
        r.links.remove(id);
    } else {
        r.links.insert(id.into(), role.into());
    }
    put(d, LINKS, &r.links)
}
pub(crate) fn reconcile(d: &mut Document, ops: &[crate::commands::Edit]) -> Result<()> {
    if d.settings.get(LINKS).is_none() {
        return Ok(());
    }
    let mut links: BTreeMap<String, String> = read(d, LINKS)?;
    for op in ops {
        if let crate::commands::Edit::SplitVideo { id, new_id, .. } = op {
            if let Some(v) = links.get(id).cloned() {
                links.insert(new_id.clone(), v);
            }
        }
    }
    let ids: BTreeSet<_> = d
        .sequence
        .tracks
        .iter()
        .flat_map(|t| t.items.iter().map(|i| &i.id))
        .collect();
    links.retain(|k, _| ids.contains(k));
    put(d, LINKS, &links)
}
pub(crate) const MARKS: &str = "_edit_index_markers_v1";
/// Bind feedback to the cut, but let two reviewers return notes independently.
pub fn review_fingerprint(d: &Document) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut settings = d.settings.clone();
    if let Some(fields) = settings.as_object_mut() {
        fields.remove(MARKS);
    }
    let mut digest = Sha256::new();
    serde_json::to_writer(&mut digest, &(&d.sequence, &d.effects, settings))?;
    Ok(format!("{:x}", digest.finalize()))
}

pub fn markers(d: &Document) -> Result<BTreeMap<u64, String>> {
    let raw: BTreeMap<String, String> = read(d, MARKS)?;
    raw.into_iter().map(|(k, v)| Ok((k.parse()?, v))).collect()
}
pub(crate) fn mark(d: &mut Document, frame: u64, text: Option<&str>) -> Result<()> {
    let mut m = markers(d)?;
    if let Some(name) = text {
        if frame >= d.sequence.frames as u64 || name.trim().is_empty() || name.len() > 160 {
            return Err("Invalid timeline marker".into());
        }
        m.insert(frame, name.into());
    } else {
        m.remove(&frame);
    }
    if m.len() > 4096 {
        return Err("Marker limit".into());
    }
    put(d, MARKS, &m)
}
