//! Verified prefix-state cache. Cache is not an authentication boundary.
#![forbid(unsafe_code)]
use super::*;
use super::audio_dsp::STATE;
pub const STEP:u64=65536;
const MAGIC:&[u8;8]=b"BYMDSP02";
const SIZE:usize=8+32+STATE*8;
const MAX_ENTRIES:usize=4096;
const MAX_BYTES:u64=4*1024*1024;
#[derive(Debug,Default,Serialize)]
pub struct Stats{pub restored_frames:u64,pub written:u64,pub corrupt:u64,pub skipped_writes:u64,pub candidates:u64}
pub struct Cache{root:PathBuf,_lock:Lock,entries:usize,bytes:u64,pending:Vec<(String,[u64;STATE])>,pub stats:Stats}
impl Cache{
    pub fn open(root:&Path)->Result<Self>{
        if root.exists()&&!fs::symlink_metadata(root)?.file_type().is_dir(){return Err(err("DSP cache must be a real directory"))}
        let lock=Lock::new(root)?;let root=fs::canonicalize(root)?;
        let mut entries=0;let mut bytes=0u64;
        for e in fs::read_dir(&root)?{
            let e=e?;entries+=1;if entries>8192||!e.file_type()?.is_file(){return Err(err("DSP cache must be flat and bounded"))}
            bytes=bytes.checked_add(e.metadata()?.len()).ok_or("DSP cache size overflow")?;
        }
        Ok(Self{root,_lock:lock,entries,bytes,pending:vec![],stats:Default::default()})
    }
    pub fn contains(&self,p:&Path)->bool{p.starts_with(&self.root)}
    fn path(&self,k:&str)->PathBuf{self.root.join(format!("dsp-v2-{k}.bin"))}
    fn checksum(k:&str,p:&[u8])->[u8;32]{let mut h=Sha256::new();h.update(k.as_bytes());h.update(p);h.finalize().into()}
    fn decode(k:&str,p:&Path)->Result<[u64;STATE]>{
        if !regular(p)||fs::metadata(p)?.len()!=SIZE as u64{return Err(err("DSP checkpoint type/size"))}
        let mut b=[0u8;SIZE];let mut f=File::open(p)?;f.read_exact(&mut b)?;let mut extra=[0];if f.read(&mut extra)?!=0{return Err(err("DSP checkpoint length changed"))}
        if &b[..8]!=MAGIC||Self::checksum(k,&b[40..])[..]!=b[8..40]{return Err(err("DSP checkpoint integrity"))}
        let mut bits=[0;STATE];for (i,c) in b[40..].chunks_exact(8).enumerate(){bits[i]=u64::from_le_bytes(c.try_into().unwrap());}Ok(bits)
    }
    pub fn restore(&mut self,k:&str,chain:&mut audio_dsp::Chain)->bool{
        self.stats.candidates+=1;let p=self.path(k);if !p.exists(){return false}
        match Self::decode(k,&p).and_then(|bits|chain.restore(bits)){Ok(())=>true,Err(_)=>{self.stats.corrupt+=1;false}}
    }
    pub fn stage(&mut self,k:&str,chain:&audio_dsp::Chain){
        let p=self.path(k);if Self::decode(k,&p).is_ok(){return}
        if self.pending.len()>=MAX_ENTRIES||self.entries+self.pending.len()>=MAX_ENTRIES||self.bytes.saturating_add(((self.pending.len()+1)*SIZE)as u64)>MAX_BYTES{self.stats.skipped_writes+=1;return}
        self.pending.push((k.into(),chain.snapshot()));
    }
    pub fn commit(&mut self,r:&Runner)->Result<()>{
        for (k,bits) in std::mem::take(&mut self.pending){
            r.check()?;let p=self.path(&k);
            if p.exists(){
                // Repair only our recognizable exact-size entries; preserve unknown files.
                if !regular(&p)||fs::metadata(&p)?.len()!=SIZE as u64{self.stats.skipped_writes+=1;continue}
                let mut magic=[0;8];if File::open(&p)?.read_exact(&mut magic).is_err()||&magic!=MAGIC{self.stats.skipped_writes+=1;continue}
                if Self::decode(&k,&p).is_ok(){continue}
                fs::remove_file(&p)?;
            }
            let mut payload=[0u8;STATE*8];for (i,v) in bits.iter().enumerate(){payload[i*8..i*8+8].copy_from_slice(&v.to_le_bytes());}
            let t=Temp::new(&self.root)?;let file=t.0.join("state");let mut f=File::create(&file)?;
            f.write_all(MAGIC)?;f.write_all(&Self::checksum(&k,&payload))?;f.write_all(&payload)?;f.sync_all()?;drop(f);
            fs::hard_link(&file,&p)?;self.stats.written+=1;
        }Ok(())
    }
}
/// Hash the actual executable to avoid using floating-point state from another
/// build. A prefix key is a rolling digest of every canonical dependency block.
pub fn initial(settings:&audio_dsp::Settings)->Result<String>{
    key(&("dsp_prefix_v2",std::env::consts::OS,std::env::consts::ARCH,hash(&env::current_exe()?)?,settings))
}
