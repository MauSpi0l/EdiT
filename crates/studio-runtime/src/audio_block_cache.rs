//! Dedicated bounded content-addressed mix cache. No unsafe or external dependency.
#![forbid(unsafe_code)]
use super::*;
use std::collections::BTreeMap;

pub const BLOCK:usize=8192;
const MAGIC:&[u8;8]=b"BYMPCM01";
const HEADER:usize=40;
const MAX_ENTRY:usize=HEADER+24+48*16+BLOCK*8;
const MAX_ENTRIES:usize=8192;
const SCAN_LIMIT:usize=16384;
const PREFIX:&str="mix-v1-";
#[derive(Debug,Default,Serialize)]
pub struct Stats{pub hits:u64,pub misses:u64,pub corrupt:u64,pub written:u64,pub evicted:u64,pub reused_frames:u64,pub rendered_frames:u64,pub skipped_writes:u64}
pub struct Block{pub pcm:Vec<u8>,pub peak:f64,pub sum:f64,pub clipped:u64,pub tracks:Vec<(f64,f64)>,pub buses:Vec<(f64,f64)>}
struct Entry{bytes:u64,age:u64}
pub struct Cache{root:PathBuf,pending:Temp,_lock:Lock,budget:u64,used:u64,tick:u64,entries:BTreeMap<String,Entry>,pending_entries:BTreeMap<String,u64>,pending_bytes:u64,pub stats:Stats}
fn digest_name(name:&str)->Option<&str>{
    let v=name.strip_prefix(PREFIX)?.strip_suffix(".bin")?;
    (v.len()==64&&v.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))).then_some(v)
}
fn owned(path:&Path)->bool{
    if !regular(path){return false}
    let mut b=[0u8;8];File::open(path).and_then(|mut f|f.read_exact(&mut b)).is_ok()&&&b==MAGIC
}
impl Cache{
    pub fn open(root:&Path,budget_mib:u64)->Result<Self>{
        if !(4..=1024).contains(&budget_mib){return Err(err("Mix cache budget must be 4..1024 MiB"))}
        if root.exists()&&!fs::symlink_metadata(root)?.file_type().is_dir(){return Err(err("Mix cache must be a regular directory"))}
        let lock=Lock::new(root)?;let root=fs::canonicalize(root)?;
        let mut entries=BTreeMap::new();let mut used=0u64;let mut initial=Vec::new();
        for (i,e) in fs::read_dir(&root)?.enumerate(){
            if i>=SCAN_LIMIT{return Err(err("Mix cache directory entry limit"))}
            let e=e?;if !e.file_type()?.is_file(){return Err(err("Mix cache must be a dedicated flat directory without symlinks"))}
            let m=e.metadata()?;used=used.checked_add(m.len()).ok_or("cache byte overflow")?;
            if let Some(k)=e.file_name().to_str().and_then(digest_name).map(str::to_owned){
                if owned(&e.path()){initial.push((m.modified().unwrap_or(UNIX_EPOCH),k,m.len()));}
            }
        }
        initial.sort_by(|a,b|a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        let mut tick=0;for (_,k,bytes) in initial{tick+=1;entries.insert(k,Entry{bytes,age:tick});}
        let pending=Temp::new(&root)?;
        Ok(Self{root,_lock:lock,budget:budget_mib*MIB,used,tick,entries,pending,pending_entries:BTreeMap::new(),pending_bytes:0,stats:Stats::default()})
    }
    pub fn contains(&self,path:&Path)->bool{path.starts_with(&self.root)}
    pub fn enforce_budget(&mut self)->Result<()> {self.make_room(0,0)?;Ok(())}
    fn path(&self,key:&str)->PathBuf{self.root.join(format!("{PREFIX}{key}.bin"))}
    fn remove(&mut self,key:&str)->Result<bool>{
        let Some(e)=self.entries.get(key)else{return Ok(false)};
        let p=self.path(key);
        if !owned(&p)||fs::metadata(&p)?.len()!=e.bytes{return Err(err("Mix cache entry changed externally"))}
        fs::remove_file(p)?;let e=self.entries.remove(key).unwrap();self.used=self.used.saturating_sub(e.bytes);Ok(true)
    }
    fn make_room(&mut self,bytes:u64,extra:usize)->Result<bool>{
        while self.used.saturating_add(bytes)>self.budget||self.entries.len().saturating_add(extra)>MAX_ENTRIES{
            let Some(k)=self.entries.iter().min_by_key(|(_,v)|v.age).map(|(k,_)|k.clone())else{return Ok(false)};
            if self.remove(&k)?{self.stats.evicted+=1;}
        }Ok(true)
    }
    pub fn get(&mut self,key:&str,n:usize,tracks:usize,buses:usize)->Result<Option<Block>>{
        let path=self.path(key);
        if !self.entries.contains_key(key){self.stats.misses+=1;self.stats.rendered_frames+=n as u64;return Ok(None)}
        let expected=HEADER+24+(tracks+buses)*16+n*8;
        let result=(||->Result<Block>{
            if expected>MAX_ENTRY||!owned(&path)||fs::metadata(&path)?.len()!=expected as u64{return Err(err("Invalid mix block size or marker"))}
            let mut raw=Vec::with_capacity(expected);
            File::open(&path)?.take(expected as u64+1).read_to_end(&mut raw)?;
            if raw.len()!=expected||&raw[..8]!=MAGIC{return Err(err("Invalid cache block"))}
            let mut h=Sha256::new();h.update(key.as_bytes());h.update(&raw[HEADER..]);
            if h.finalize()[..]!=raw[8..HEADER]{return Err(err("Mix cache checksum mismatch"))}
            let mut at=HEADER;
            let mut next=||{let v=u64::from_le_bytes(raw[at..at+8].try_into().unwrap());at+=8;v};
            let peak=f64::from_bits(next());let sum=f64::from_bits(next());let clipped=next();
            let mut read_stats=|count:usize|->Vec<(f64,f64)>{(0..count).map(|_|(f64::from_bits(next()),f64::from_bits(next()))).collect()};
            let t=read_stats(tracks);let b=read_stats(buses);
            let valid=|x:f64|x.is_finite()&&x>=0.;
            if !valid(peak)||!valid(sum)||clipped>n as u64*2||t.iter().chain(&b).any(|&(p,s)|!valid(p)||!valid(s)){return Err(err("Invalid cached meters"))}
            let pcm=raw[at..].to_vec();
            if pcm.chunks_exact(4).any(|v|{let f=f32::from_le_bytes(v.try_into().unwrap());!f.is_finite()||f.abs()>1.}){return Err(err("Invalid cached PCM"))}
            Ok(Block{pcm,peak,sum,clipped,tracks:t,buses:b})
        })();
        match result{
            Ok(block)=>{self.tick+=1;if let Some(e)=self.entries.get_mut(key){e.age=self.tick;}self.stats.hits+=1;self.stats.reused_frames+=n as u64;Ok(Some(block))}
            Err(_)=>{self.stats.corrupt+=1;self.stats.misses+=1;self.stats.rendered_frames+=n as u64;
                // Only remove entries still identifiable as ours. Unknown files are preserved.
                if owned(&path)&&fs::metadata(&path)?.len()==self.entries[key].bytes{self.remove(key)?;}else{self.entries.remove(key);}
                Ok(None)}
        }
    }
    pub fn put(&mut self,key:&str,b:&Block)->Result<()>{
        let path=self.path(key);
        if path.exists()||self.pending_entries.contains_key(key){self.stats.skipped_writes+=1;return Ok(())}
        let mut payload=Vec::with_capacity(24+(b.tracks.len()+b.buses.len())*16+b.pcm.len());
        payload.extend(b.peak.to_bits().to_le_bytes());payload.extend(b.sum.to_bits().to_le_bytes());payload.extend(b.clipped.to_le_bytes());
        for &(p,s) in b.tracks.iter().chain(&b.buses){payload.extend(p.to_bits().to_le_bytes());payload.extend(s.to_bits().to_le_bytes());}
        payload.extend(&b.pcm);let bytes=(HEADER+payload.len())as u64;
        if bytes>MAX_ENTRY as u64||self.pending_entries.len()>=MAX_ENTRIES||!self.make_room(self.pending_bytes.saturating_add(bytes),self.pending_entries.len()+1)?{self.stats.skipped_writes+=1;return Ok(())}
        let mut h=Sha256::new();h.update(key.as_bytes());h.update(&payload);let checksum=h.finalize();
        let temp=self.pending.0.join(key);let mut f=OpenOptions::new().write(true).create_new(true).open(&temp)?;
        f.write_all(MAGIC)?;f.write_all(&checksum)?;f.write_all(&payload)?;f.sync_all()?;drop(f);
        self.pending_entries.insert(key.into(),bytes);self.pending_bytes+=bytes;Ok(())
    }
    pub fn commit(&mut self)->Result<()> {
        for (key,bytes) in std::mem::take(&mut self.pending_entries){
            let path=self.path(&key);let temp=self.pending.0.join(&key);
            if path.exists(){self.stats.skipped_writes+=1;continue;}
            fs::hard_link(&temp,&path)?;self.tick+=1;self.entries.insert(key,Entry{bytes,age:self.tick});self.used+=bytes;self.stats.written+=1;
        }
        self.pending_bytes=0;Ok(())
    }
}
