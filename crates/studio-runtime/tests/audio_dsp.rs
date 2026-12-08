use douno_studio::{audio_dsp,audio_graph,Runner};
use std::{fs,path::PathBuf,time::{SystemTime,UNIX_EPOCH}};
use sha2::{Digest,Sha256};use serde_json::json;
struct Scratch(PathBuf);impl Drop for Scratch{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
#[test]fn dsp_preclip_and_range_parity(){
 let p=Scratch(std::env::temp_dir().join(format!("bym-dsp-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));fs::create_dir(&p.0).unwrap();
 let pcm:Vec<u8>=(0..4099).flat_map(|i|{let v=if i<1000{0.1f32}else{1.5f32};[v,v/2.].into_iter().flat_map(f32::to_le_bytes)}).collect();
 let sha=format!("{:x}",Sha256::digest(&pcm));fs::write(p.0.join("src.raw"),&pcm).unwrap();
 let m=json!({"schema":1,"sample_rate":48000,"frames":4099,"master_gain":2.0,"buses":[{"id":"main","gain":1.0}],"tracks":[{"id":"a","bus":"main","gain":1.0,"balance":0.0,"mute":false,"solo":false,"clips":[{"path":"src.raw","sha256":sha,"at":0,"source_start":0,"frames":4099,"gain_start":1.0,"gain_end":1.0}]}]});
 let path=p.0.join("graph.json");fs::write(&path,serde_json::to_vec(&m).unwrap()).unwrap();
 let r=Runner::default();let mut d=audio_dsp::Settings::default();d.limiter.enabled=true;d.limiter.ceiling_db=-6.;
 let full=p.0.join("full.raw");let f=audio_graph::render_dsp(&path,&full,0,4099,&r,&d).unwrap();assert_eq!(f.clipped_samples,0);assert!(f.dsp.as_ref().unwrap().input_peak>2.9);
 let raw=fs::read(&full).unwrap();let pair=&raw[2000*8..2001*8];let l=f32::from_le_bytes(pair[..4].try_into().unwrap());let rr=f32::from_le_bytes(pair[4..].try_into().unwrap());assert!((l/rr-2.).abs()<1e-6);assert!((l as f64-10f64.powf(-6./20.)).abs()<1e-6);
 let partial=p.0.join("part.raw");let pr=audio_graph::render_dsp(&path,&partial,1031,2033,&r,&d).unwrap();assert_eq!(fs::read(partial).unwrap(),raw[1031*8..3064*8]);assert_eq!(pr.dsp.unwrap().preroll_frames,1031);
 let old=p.0.join("old.raw");let orig=audio_graph::render(&path,&old,0,4099,&r).unwrap();assert!(orig.clipped_samples>0);
 let bypass=p.0.join("bypass.raw");let b=audio_graph::render_dsp(&path,&bypass,0,4099,&r,&Default::default()).unwrap();assert_eq!(b.output_sha256,orig.output_sha256);
}

#[test]fn checkpoint_reuses_prefix_and_invalidates_changed_history(){
 let p=Scratch(std::env::temp_dir().join(format!("bym-dsp-checkpoint-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));fs::create_dir(&p.0).unwrap();
 let pcm:Vec<u8>=(0..140000).flat_map(|i|{let v=(i%101)as f32/100.;[v,-v/2.].into_iter().flat_map(f32::to_le_bytes)}).collect();
 let sha=format!("{:x}",Sha256::digest(&pcm));fs::write(p.0.join("src.raw"),&pcm).unwrap();
 let mut m=json!({"schema":1,"sample_rate":48000,"frames":140000,"master_gain":1.0,"buses":[{"id":"main","gain":1.0}],"tracks":[{"id":"a","bus":"main","gain":1.0,"balance":0.0,"mute":false,"solo":false,"clips":[{"path":"src.raw","sha256":sha,"at":0,"source_start":0,"frames":65536,"gain_start":1.0,"gain_end":1.0},{"path":"src.raw","sha256":sha,"at":65536,"source_start":65536,"frames":74464,"gain_start":1.0,"gain_end":1.0}]}]});
 let path=p.0.join("graph.json");let save=|m:&serde_json::Value|fs::write(&path,serde_json::to_vec(m).unwrap()).unwrap();save(&m);let r=Runner::default();let d=audio_dsp::Settings::dialogue_preset();let cache=p.0.join("states");
 let full=p.0.join("full.raw");let a=audio_graph::render_dsp_checkpointed(&path,&full,0,140000,&r,&d,&cache).unwrap();assert_eq!(a.dsp_checkpoints.unwrap().written,2);
 let part=p.0.join("part.raw");let b=audio_graph::render_dsp_checkpointed(&path,&part,132000,8000,&r,&d,&cache).unwrap();assert_eq!(b.dsp_checkpoints.unwrap().restored_frames,131072);assert_eq!(b.dsp.unwrap().preroll_frames,928);assert_eq!(fs::read(part).unwrap(),fs::read(full).unwrap()[132000*8..]);
 m["tracks"][0]["clips"][1]["gain_end"]=json!(0.5);save(&m);
 let edit=p.0.join("edit.raw");let c=audio_graph::render_dsp_checkpointed(&path,&edit,132000,8000,&r,&d,&cache).unwrap();assert_eq!(c.dsp_checkpoints.unwrap().restored_frames,65536);
 let reference=p.0.join("ref.raw");audio_graph::render_dsp(&path,&reference,132000,8000,&r,&d).unwrap();assert_eq!(fs::read(edit).unwrap(),fs::read(&reference).unwrap());
 for e in fs::read_dir(&cache).unwrap(){let e=e.unwrap();if e.path().extension().and_then(|x|x.to_str())==Some("bin"){let mut b=fs::read(e.path()).unwrap();let n=b.len();b[n-1]^=1;fs::write(e.path(),b).unwrap();}}
 let recovered=p.0.join("recover.raw");let c=audio_graph::render_dsp_checkpointed(&path,&recovered,132000,8000,&r,&d,&cache).unwrap();assert_eq!(c.dsp_checkpoints.unwrap().restored_frames,0);assert_eq!(fs::read(recovered).unwrap(),fs::read(&reference).unwrap());
}
