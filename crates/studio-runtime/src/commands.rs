//! PR-004: transactional authoring of the schema-2 document. No media mutation.
//! Rendering edited v2 remains deliberately unsupported by the Compatible adapter.
use super::{err, key, migration, parent, save_new, Result};
use douno_core::project_v2::{Role, Source, Track};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs, io::Write, path::{Path, PathBuf}};

const MAX_EVENTS: usize = 256;
const MAX_OPS: usize = 64;
const MAX_DOCUMENT: u64 = 2 * 1024 * 1024;
const MAX_HISTORY: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    AddVideoTrack { id: String },
    MoveVideo { id: String, track: String, start_frame: i64 },
    SetLocked { id: String, locked: bool },
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action { Edit { ops: Vec<Edit> }, Undo, Redo }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Request { pub expected_revision: u64, pub request_id: String, pub change: Action }
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub revision: u64,
    pub request_id: String,
    pub previous_sha256: String,
    pub document_sha256: String,
    pub affected_items: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Event { request: Request, receipt: Receipt, event_sha256: String }
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Baseline { document: migration::Document, sha256: String }
#[derive(Clone, Debug, Serialize)]
pub struct Status { pub revision: u64, pub document_sha256: String, pub undo_depth: usize, pub redo_depth: usize, pub compatible_projection: bool }

fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_: .".contains(&b))
}
fn read_limited<T: serde::de::DeserializeOwned>(path: &Path, limit: u64) -> Result<T> {
    use std::io::Read;
    let mut data = Vec::new();
    fs::File::open(path)?.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit { return Err(err("Journal record exceeds budget")); }
    Ok(serde_json::from_slice(&data)?)
}
fn locate(d: &migration::Document, id: &str) -> Result<(usize, usize)> {
    d.sequence.tracks.iter().enumerate().find_map(|(t, track)| {
        if track.role != Role::Video { return None; }
        track.items.iter().position(|i| i.id == id).map(|i| (t,i))
    }).ok_or_else(|| err(format!("Unknown video item: {id}")))
}
fn related(d: &migration::Document, id: &str) -> Result<HashSet<String>> {
    let (t, i) = locate(d,id)?;
    let group = &d.sequence.tracks[t].items[i].linked_group;
    let mut ids = HashSet::from([id.to_string()]);
    for track in &d.sequence.tracks { for item in &track.items {
        let linked = group.is_some() && &item.linked_group == group;
        let owned = match &item.source { Source::Composition(c) => d.sequence.compositions.get(c).is_some_and(|v| v.owner == id), _ => false };
        if linked || owned { ids.insert(item.id.clone()); }
    }}
    Ok(ids)
}
/// Apply on an isolated copy. Validate only the final geometry, so a batch may swap positions.
pub fn apply(document: &migration::Document, ops: &[Edit]) -> Result<migration::Document> {
    if ops.is_empty() || ops.len() > MAX_OPS { return Err(err("Transaction must contain 1–64 operations")); }
    if ops.len() != 1 && ops.iter().any(|o| matches!(o, Edit::SetLocked { .. })) { return Err(err("Lock/unlock must be its own transaction")); }
    document.sequence.validate()?;
    let mut d = document.clone();
    for op in ops {
        match op {
            Edit::AddVideoTrack { id } => {
                if !valid_id(id) || d.sequence.tracks.len() >= 64 || d.sequence.tracks.iter().any(|t| &t.id == id) { return Err(err("Invalid or duplicate track, or track budget exceeded")); }
                // Append above existing video tracks (other roles retain their relative order).
                let at = d.sequence.tracks.iter().rposition(|t| t.role == Role::Video).map_or(0, |i| i+1);
                d.sequence.tracks.insert(at, Track { id: id.clone(), role: Role::Video, items: vec![] });
            }
            Edit::SetLocked { id, locked } => {
                let ids = related(&d,id)?;
                for t in &mut d.sequence.tracks { for item in &mut t.items { if ids.contains(&item.id) { item.locked = *locked; } }}
            }
            Edit::MoveVideo { id, track, start_frame } => {
                let (from, idx) = locate(&d,id)?;
                let ids = related(&d,id)?;
                let to = d.sequence.tracks.iter().position(|t| t.id == *track && t.role == Role::Video).ok_or("Destination must be a video track")?;
                let delta = start_frame.checked_sub(d.sequence.tracks[from].items[idx].timeline.start.ticks).ok_or("Move overflow")?;
                for t in &mut d.sequence.tracks { for item in &mut t.items {
                    if ids.contains(&item.id) {
                        if item.locked { return Err(err("Locked video, dialogue or title; unlock separately")); }
                        item.timeline.start.ticks = item.timeline.start.ticks.checked_add(delta).ok_or("Move overflow")?;
                        item.timeline.end_exclusive.ticks = item.timeline.end_exclusive.ticks.checked_add(delta).ok_or("Move overflow")?;
                    }
                }}
                if from != to { let item = d.sequence.tracks[from].items.remove(idx); d.sequence.tracks[to].items.push(item); }
            }
        }
    }
    for t in &mut d.sequence.tracks { t.items.sort_by_key(|i| i.timeline.start.ticks); }
    // Reject any move that changes exact source-sample duration at fractional rates.
    // A future resampling/retime command must handle that explicitly.
    d.sequence.validate()?;
    if &d == document { return Err(err("No change")); }
    Ok(d)
}
fn affected(a: &migration::Document, b: &migration::Document) -> Vec<String> {
    use std::collections::BTreeMap;
    fn index(d: &migration::Document) -> BTreeMap<&str, (&str, &douno_core::project_v2::Item)> {
        d.sequence.tracks.iter().flat_map(|t| t.items.iter().map(move |i| (i.id.as_str(),(t.id.as_str(),i)))).collect()
    }
    let old = index(a); let new = index(b);
    let ids: std::collections::BTreeSet<_> = old.keys().chain(new.keys()).copied().collect();
    ids.into_iter().filter(|id| old.get(id) != new.get(id)).map(str::to_string).collect()
}
struct WriterLock(PathBuf);
impl WriterLock {
    fn acquire(dir: &Path) -> Result<Self> {
        let path = dir.join(".edit.lock");
        let mut f = fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| err(format!("Journal locked; verify writer is stopped before manual recovery: {e}")))?;
        let lock = Self(path);
        writeln!(f,"{}",std::process::id())?;
        f.sync_all()?;
        Ok(lock)
    }
}
impl Drop for WriterLock { fn drop(&mut self) { let _ = fs::remove_file(&self.0); } }
struct State { baseline: migration::Document, undo: Vec<migration::Document>, redo: Vec<migration::Document>, events: Vec<Event>, previous: String, current: migration::Document }
impl State {
    fn step(&mut self, request: &Request) -> Result<Receipt> {
        let revision = self.events.len() as u64;
        if request.expected_revision != revision { return Err(err(format!("Stale revision: expected {}, current {revision}",request.expected_revision))); }
        if !valid_id(&request.request_id) { return Err(err("Invalid request ID")); }
        let old = self.current.clone();
        match &request.change {
            Action::Edit { ops } => { self.current = apply(&old, ops)?; self.undo.push(old.clone()); self.redo.clear(); }
            Action::Undo => { self.current = self.undo.pop().ok_or("Nothing to undo")?; self.redo.push(old.clone()); }
            Action::Redo => { self.current = self.redo.pop().ok_or("Nothing to redo")?; self.undo.push(old.clone()); }
        }
        let mut budget = 0usize;
        for d in self.undo.iter().chain(&self.redo).chain(std::iter::once(&self.current)) {
            let n = serde_json::to_vec(d)?.len();
            if n as u64 > MAX_DOCUMENT { return Err(err("Document exceeds 2 MiB editing budget")); }
            budget = budget.checked_add(n).ok_or("History overflow")?;
            if budget > MAX_HISTORY { return Err(err("History exceeds budget; export a checkpoint before extending this journal")); }
        }
        Ok(Receipt { revision: revision+1, request_id: request.request_id.clone(), previous_sha256: self.previous.clone(), document_sha256: key(&self.current)?, affected_items: affected(&old,&self.current) })
    }
    fn status(&self) -> Result<Status> { Ok(Status { revision:self.events.len() as u64, document_sha256:key(&self.current)?, undo_depth:self.undo.len(), redo_depth:self.redo.len(), compatible_projection:self.current==self.baseline }) }
}
fn replay(dir: &Path) -> Result<State> {
    let b: Baseline = read_limited(&dir.join("baseline.json"), MAX_DOCUMENT * 2)?;
    if b.document.schema != 2 || key(&b.document)? != b.sha256 { return Err(err("Baseline integrity failure")); }
    b.document.sequence.validate()?;
    let mut s = State { baseline:b.document.clone(), undo:vec![], redo:vec![], events:vec![], previous:b.sha256, current:b.document };
    let mut paths = vec![];
    for ent in fs::read_dir(dir)? { let p = ent?.path(); if let Some(name)=p.file_name().and_then(|v| v.to_str()) { if name.starts_with("event-") { paths.push(p); } } }
    paths.sort();
    if paths.len() > MAX_EVENTS { return Err(err("Journal event limit")); }
    for p in paths {
        if p.file_name().and_then(|v|v.to_str()) != Some(format!("event-{:06}.json",s.events.len()+1).as_str()) { return Err(err("Journal sequence gap")); }
        let e:Event = read_limited(&p, 256*1024)?;
        if s.events.iter().any(|x| x.request.request_id == e.request.request_id) { return Err(err("Duplicate request in journal")); }
        let receipt = s.step(&e.request)?;
        if receipt != e.receipt || key(&(&e.request,&e.receipt))? != e.event_sha256 { return Err(err("Journal chain mismatch")); }
        s.previous=e.event_sha256.clone(); s.events.push(e);
    }
    Ok(s)
}
/// Create a new journal adjacent to the migrated V2 JSON. Never overwrite anything.
pub fn init(input:&Path, dir:&Path) -> Result<Status> {
    let input=fs::canonicalize(input)?;
    let base=fs::canonicalize(parent(&input))?;
    if fs::canonicalize(parent(dir))? != base { return Err(err("Journal must be a sibling of its migrated project")); }
    let raw = fs::read_to_string(&input)?;
    if raw.len() as u64 > MAX_DOCUMENT { return Err(err("Input exceeds document budget")); }
    let (document,_) = migration::verified(&raw,&base)?;
    let b = Baseline { sha256:key(&document)?, document };
    fs::create_dir(dir)?;
    if let Err(e)=save_new(&dir.join("baseline.json"),&b) { let _=fs::remove_dir(dir); return Err(e); }
    replay(dir)?.status()
}
pub fn status(dir:&Path)->Result<Status>{ let _lock=WriterLock::acquire(dir)?; replay(dir)?.status() }
/// Atomic append: publish an immutable event file only after validation. A repeated ID
/// with identical request returns its original receipt, even if the head advanced.
pub fn commit(dir:&Path, request:Request)->Result<Receipt>{
    let _lock=WriterLock::acquire(dir)?;
    let mut s=replay(dir)?;
    if let Some(e)=s.events.iter().find(|e|e.request.request_id==request.request_id) {
        if e.request==request { return Ok(e.receipt.clone()); }
        return Err(err("Idempotency key already used for a different request"));
    }
    if s.events.len()>=MAX_EVENTS { return Err(err("Journal full; preserve it and create a checkpoint in a future revision")); }
    let receipt=s.step(&request)?;
    let event=Event { event_sha256:key(&(&request,&receipt))?, request, receipt:receipt.clone() };
    save_new(&dir.join(format!("event-{:06}.json",receipt.revision)),&event)?;
    Ok(receipt)
}
pub fn snapshot(dir:&Path,out:&Path)->Result<Status>{
    let dir=fs::canonicalize(dir)?;
    let base=fs::canonicalize(parent(&dir))?;
    if fs::canonicalize(parent(out))? != base { return Err(err("Snapshot must be a sibling of the journal (relative media paths)")); }
    let _lock=WriterLock::acquire(&dir)?;
    let s=replay(&dir)?;
    // Recheck original dependencies before exporting an authored snapshot.
    migration::verified(&serde_json::to_string(&s.baseline)?, &base)?;
    save_new(out,&s.current)?;
    s.status()
}
