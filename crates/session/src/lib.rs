//! Immutable revisions. One writer per directory; failed edits never publish a revision.
use douno_core::{Command, Project, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs::{self, OpenOptions}, io::Write, path::{Path, PathBuf}};
const FORMAT: u32 = 1;
const MAX_EVENT: u64 = 64 * 1024 * 1024;
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag="kind", rename_all="snake_case")]
enum Action { Base { project: Project }, Edit { commands: Vec<Command> }, Undo, Redo, Snapshot { project: Project, batches: Vec<Vec<Command>>, cursor: usize } }
#[derive(Debug, Serialize, Deserialize)]
struct Record { format: u32, seq: u64, parent: String, action: Action }
fn digest(bytes: &[u8]) -> String { format!("{:x}", Sha256::digest(bytes)) }
fn name(seq: u64) -> String { format!("{seq:020}.json") }
struct Lock(PathBuf);
impl Lock {
    fn acquire(root: &Path) -> Result<Self> {
        let p = root.join("writer.lock");
        let mut f = OpenOptions::new().write(true).create_new(true).open(&p)
            .map_err(|e| format!("session lock unavailable ({e}); only remove a stale lock after ensuring no writer is active"))?;
        let lock = Self(p);
        writeln!(f,"{}",std::process::id())?;
        f.sync_all()?;
        Ok(lock)
    }
}
impl Drop for Lock { fn drop(&mut self) { let _=fs::remove_file(&self.0); } }
// Only used while holding the writer lock. A .pending file is not a revision.
fn publish(root: &Path, record: &Record) -> Result<String> {
    let bytes=serde_json::to_vec(record)?;
    if bytes.len() as u64 > MAX_EVENT { return Err("revision exceeds 64 MiB".into()); }
    let target=root.join(name(record.seq));
    let pending=root.join("revision.pending");
    if target.exists() { return Err("revision already exists".into()); }
    if pending.exists() { fs::remove_file(&pending)?; }
    let mut f=OpenOptions::new().write(true).create_new(true).open(&pending)?;
    f.write_all(&bytes)?; f.sync_all()?; drop(f);
    fs::rename(&pending,&target)?;
    // Directory fsync is not portable via std on Windows.
    #[cfg(unix)] { std::fs::File::open(root)?.sync_all()?; }
    Ok(digest(&bytes))
}
struct State { base: Project, batches: Vec<Vec<Command>>, cursor: usize, project: Project }
impl State {
    fn new(base: Project) -> Result<Self> { douno_timeline::validate(&base)?; Ok(Self { project:base.clone(),base,batches:vec![],cursor:0 }) }
    fn rebuild(&self, cursor: usize) -> Result<Project> {
        let mut p=self.base.clone();
        for batch in &self.batches[..cursor] { douno_timeline::apply_batch(&mut p,batch)?; }
        Ok(p)
    }
    fn apply(&mut self, action: Action) -> Result<()> {
        match action {
            Action::Base{..} => return Err("unexpected base revision".into()),
            Action::Edit{commands} => {
                if commands.is_empty() { return Err("empty edit".into()); }
                douno_timeline::apply_batch(&mut self.project,&commands)?;
                self.batches.truncate(self.cursor); self.batches.push(commands); self.cursor+=1;
            }
            Action::Snapshot{project,batches,cursor} => {
                // Event sourcing con snapshot: el estado materializado
                // debe coincidir con reaplicar los lotes hasta el cursor;
                // si no, el snapshot miente y se rechaza.
                if cursor>batches.len() {return Err("snapshot cursor out of range".into());}
                let check=State{base:self.base.clone(),batches:batches.clone(),cursor,project:project.clone()};
                if serde_json::to_vec(&check.rebuild(cursor)?)?!=serde_json::to_vec(&project)? {return Err("snapshot does not match event replay".into());}
                self.batches=batches; self.cursor=cursor; self.project=project;
            }
            Action::Undo => { if self.cursor==0 {return Err("nothing to undo".into());} let p=self.rebuild(self.cursor-1)?; self.cursor-=1; self.project=p; }
            Action::Redo => { if self.cursor==self.batches.len(){return Err("nothing to redo".into());} let p=self.rebuild(self.cursor+1)?; self.cursor+=1; self.project=p; }
        }
        Ok(())
    }
}
pub struct Session { root: PathBuf, _lock: Lock, seq: u64, head: String, state: State, poisoned: bool, snapshots: usize }
#[derive(Debug, Serialize)]
pub struct Status { pub revision: u64, pub cursor: usize, pub undo: usize, pub redo: usize, pub head: String, pub snapshots: usize }
impl Session {
    pub fn create(root: &Path, project: Project) -> Result<Self> {
        let state=State::new(project.clone())?;
        fs::create_dir(root)?;
        let lock=Lock::acquire(root)?;
        let head=publish(root,&Record{format:FORMAT,seq:0,parent:String::new(),action:Action::Base{project}})?;
        Ok(Self{root:root.into(),_lock:lock,seq:0,head,state,poisoned:false,snapshots:0})
    }
    pub fn open(root: &Path) -> Result<Self> {
        let lock=Lock::acquire(root)?;
        let mut revisions=Vec::new();
        for item in fs::read_dir(root)? {
            let item=item?; let n=item.file_name(); let n=n.to_string_lossy();
            if n.len()==25 && n.ends_with(".json") && n.as_bytes()[..20].iter().all(|b|b.is_ascii_digit()) { revisions.push(n[..20].parse::<u64>()?); }
        }
        revisions.sort_unstable();
        let mut head=String::new(); let mut state:Option<State>=None; let mut snapshots=0usize;
        for (i,seq) in revisions.iter().copied().enumerate() {
            if seq!=i as u64 {return Err("missing revision in session".into());}
            let path=root.join(name(seq));
            if fs::metadata(&path)?.len()>MAX_EVENT {return Err("oversized revision".into());}
            let bytes=fs::read(path)?; let r:Record=serde_json::from_slice(&bytes)?;
            if r.format!=FORMAT || r.seq!=seq || r.parent!=head {return Err("revision chain mismatch".into());}
            head=digest(&bytes); if matches!(r.action,Action::Snapshot{..}){snapshots+=1;}
            if let Some(s)=state.as_mut(){s.apply(r.action)?;}else if let Action::Base{project}=r.action{state=Some(State::new(project)?);}else{return Err("missing base revision".into());}
        }
        let seq=*revisions.last().ok_or("empty session")?;
        Ok(Self{root:root.into(),_lock:lock,seq,head,state:state.ok_or("missing state")?,poisoned:false,snapshots})
    }
    fn commit(&mut self, action: Action) -> Result<()> {
        if self.poisoned{return Err("session write failed; close and reopen before continuing".into());}
        // Validate before touching disk. Only publish once; in-memory state follows publication.
        let mut next=State{base:self.state.base.clone(),batches:self.state.batches.clone(),cursor:self.state.cursor,project:self.state.project.clone()};
        next.apply(action.clone())?;
        let seq=self.seq.checked_add(1).ok_or("revision overflow")?;
        let es_snapshot=matches!(action,Action::Snapshot{..}); let head=match publish(&self.root,&Record{format:FORMAT,seq,parent:self.head.clone(),action}){Ok(h)=>h,Err(e)=>{self.poisoned=true;return Err(format!("revision publication uncertain; reopen session: {e}").into());}};
        if es_snapshot{self.snapshots+=1;} self.seq=seq;self.head=head;self.state=next;Ok(())
    }
    pub fn edit(&mut self, commands: Vec<Command>) -> Result<()> { self.commit(Action::Edit{commands}) }
    /// Publica un snapshot del estado materializado (event sourcing):
    /// al reabrir, la reconstrucción parte del snapshot y reaplica
    /// solo la cola posterior; la cadena de hashes se verifica entera.
    pub fn snapshot(&mut self) -> Result<()> { self.commit(Action::Snapshot{project:self.state.project.clone(),batches:self.state.batches.clone(),cursor:self.state.cursor}) }
    pub fn undo(&mut self) -> Result<()> { self.commit(Action::Undo) }
    pub fn redo(&mut self) -> Result<()> { self.commit(Action::Redo) }
    pub fn project(&self)->&Project { &self.state.project }
    pub fn status(&self)->Status { Status{revision:self.seq,cursor:self.state.cursor,undo:self.state.cursor,redo:self.state.batches.len()-self.state.cursor,head:self.head.clone(),snapshots:self.snapshots} }
}

#[cfg(test)]
mod tests {
 use super::*;
 use douno_core::*;
 fn root()->PathBuf{static NEXT:std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(0);std::env::temp_dir().join(format!("session-{}-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),NEXT.fetch_add(1,std::sync::atomic::Ordering::Relaxed)))}
 fn base()->Project{Project{schema:SCHEMA,seed:7,tone:"test".into(),profile:OutputProfile{width:320,height:180,fps:Rational{num:30,den:1}},music:"music.wav".into(),music_map:MusicMap{schema:SCHEMA,hash:"m".into(),analyzer:"test".into(),sample_rate:SR,duration:SR,bpm:None,confidence:0.,meter_candidate:None,beats:vec![],energy:vec![],sections:vec![]},assets:vec![],tracks:vec![],commands:vec![],notes:vec![]}}
 fn add(id:u64)->Command{Command::AddTrack{id,kind:TrackKind::Video}}
 #[test]fn reopen_branch_and_recovery(){let root=root();{let mut s=Session::create(&root,base()).unwrap();s.edit(vec![add(1),add(2)]).unwrap();s.edit(vec![add(3)]).unwrap();s.undo().unwrap();assert_eq!(s.project().tracks.len(),2);assert!(Session::open(&root).is_err());}fs::write(root.join("revision.pending"),b"truncated").unwrap();{let mut s=Session::open(&root).unwrap();assert_eq!(s.status().redo,1);s.redo().unwrap();assert_eq!(s.project().tracks.len(),3);s.undo().unwrap();s.edit(vec![add(4)]).unwrap();assert!(s.redo().is_err());assert_eq!(s.project().tracks[2].id,4);assert_eq!(s.status().revision,6);}let s=Session::open(&root).unwrap();assert_eq!(s.project().tracks[2].id,4);drop(s);fs::remove_dir_all(root).unwrap();}
 #[test]fn snapshot_reopen_y_undo_tras_snapshot(){let root=root();{let mut s=Session::create(&root,base()).unwrap();s.edit(vec![add(1)]).unwrap();s.edit(vec![add(2)]).unwrap();s.snapshot().unwrap();assert_eq!(s.status().snapshots,1);s.edit(vec![add(3)]).unwrap();}let mut s=Session::open(&root).unwrap();assert_eq!(s.status().snapshots,1);assert_eq!(s.project().tracks.len(),3);s.undo().unwrap();assert_eq!(s.project().tracks.len(),2);s.undo().unwrap();assert_eq!(s.project().tracks.len(),1);drop(s);fs::remove_dir_all(root).unwrap();}
 #[test]fn failed_edit_no_revision(){let root=root();let mut s=Session::create(&root,base()).unwrap();assert!(s.edit(vec![add(1),add(1)]).is_err());assert_eq!(s.status().revision,0);assert!(s.project().tracks.is_empty());assert!(!root.join(name(1)).exists());drop(s);fs::remove_dir_all(root).unwrap();}
 #[test]fn chain_detects_modified_parent(){let root=root();let mut s=Session::create(&root,base()).unwrap();s.edit(vec![add(1)]).unwrap();drop(s);let p=root.join(name(0));let mut bytes=fs::read(&p).unwrap();bytes.push(b' ');fs::write(p,bytes).unwrap();assert!(Session::open(&root).is_err());fs::remove_dir_all(root).unwrap();}
}
