use douno_studio::*;
use std::{env,fs::File,io::BufReader,path::{Path,PathBuf}};
#[cfg(feature="desktop")] mod desktop;
#[cfg(feature="desktop")] mod desktop_sequence;
fn main(){if let Err(e)=run(){eprintln!("BY MAUCHRYS: {e}");std::process::exit(1);}}
fn run()->Result<()>{let a:Vec<String>=env::args().skip(1).collect();let usage="douno-studio: plan-hdr OUT MUSIC_OR_- TONE TITLE CLIP... | sequence-hdr-render JOURNAL SETTINGS OUT CACHE | sequence-hdr-proof JOURNAL SETTINGS FRAME OUT | sequence-proof JOURNAL FRAME SIDE OUT | sequence-render JOURNAL OUT CACHE | edit-init V2 JOURNAL | edit-status JOURNAL | edit-preview JOURNAL REQUEST_JSON | edit-commit JOURNAL REQUEST_JSON | edit-snapshot JOURNAL NEW_V2 | migrate INPUT NEW_V2 | restore INPUT NEW_V1 | gui | plan OUT MUSIC_OR_- TONE TITLE CLIP... | render PROJECT OUT CACHE REPORT | publish PROJECT REVIEW REPORT OUT | batch JOBS JOURNAL | check PROJECT | adaptive PROJECT DIR STRENGTH | premix PROJECT PCM CACHE | transport-check PCM CAPACITY | transport-seek-check PCM CAPACITY | transport-bench CAPACITY FRAMES | transport-concurrent CAPACITY FRAMES | audio-graph MANIFEST OUT START COUNT | audio-graph-cached MANIFEST OUT BLOCK_CACHE START COUNT | sequence-audio JOURNAL OUT CACHE START COUNT [MIX_JSON] | sequence-audio-cached JOURNAL OUT CACHE BLOCK_CACHE START COUNT [MIX_JSON] | hdr-conform INPUT SETTINGS OUT | proof PROJECT SHOT_INDEX FRAME SIDE OUT";let r=Runner::default();let cmd=a.first().map(String::as_str).unwrap_or("gui");match cmd{
 "sequence-hdr-render" if a.len()==5=>{let cfg:douno_linear_render::hdr_delivery::Settings=serde_json::from_reader(BufReader::new(File::open(&a[2])?))?;println!("{}",sequence::render_hdr(Path::new(&a[1]),Path::new(&a[3]),Path::new(&a[4]),&r,2048,&cfg)?);},
 "sequence-hdr-proof" if a.len()==5=>{let cfg:douno_linear_render::hdr_delivery::Settings=serde_json::from_reader(BufReader::new(File::open(&a[2])?))?;println!("{}",sequence::proof_hdr(Path::new(&a[1]),a[3].parse()?,Path::new(&a[4]),&r,&cfg)?);},
 "plan-hdr" if a.len()>=6=>{let p=plan_hdr(&r,&a[5..].iter().map(PathBuf::from).collect::<Vec<_>>(),if a[2]=="-"{""}else{&a[2]},&a[3],&a[4],false)?;save_new(Path::new(&a[1]),&p)?;},
 "sequence-proof" if a.len()==5=>{println!("{}",sequence::proof(Path::new(&a[1]),a[2].parse()?,a[3].parse()?,Path::new(&a[4]),&r)?);},
 "sequence-render" if a.len()==4=>{println!("{}",sequence::render(Path::new(&a[1]),Path::new(&a[2]),Path::new(&a[3]),&r,2048)?);},
 "edit-init" if a.len()==3=>{println!("{}",serde_json::to_string_pretty(&commands::init(Path::new(&a[1]),Path::new(&a[2]))?)?);},
 "edit-status" if a.len()==2=>{println!("{}",serde_json::to_string_pretty(&commands::status(Path::new(&a[1]))?)?);},
 "edit-preview" if a.len()==3=>{let request=commands::read_request(Path::new(&a[2]))?;println!("{}",serde_json::to_string_pretty(&commands::preview(Path::new(&a[1]),&request)?)?);},
 "edit-commit" if a.len()==3=>{let request=commands::read_request(Path::new(&a[2]))?;println!("{}",serde_json::to_string_pretty(&commands::commit(Path::new(&a[1]),request)?)?);},
 "edit-snapshot" if a.len()==3=>{println!("{}",serde_json::to_string_pretty(&commands::snapshot(Path::new(&a[1]),Path::new(&a[2]))?)?);},
 "migrate" if a.len()==3=>{let d=migration::migrate(Path::new(&a[1]),Path::new(&a[2]))?;println!("{} frames, {} samples. {:?}",d.sequence.frames,d.sequence.samples,d.warnings);},
 "restore" if a.len()==3=>migration::restore(Path::new(&a[1]),Path::new(&a[2]))?,
 "gui"=>{#[cfg(feature="desktop")]{desktop::run()?;}#[cfg(not(feature="desktop"))]{return Err("Build with --features desktop".into());}},
 "plan" if a.len()>=6=>{let p=plan(&r,&a[5..].iter().map(PathBuf::from).collect::<Vec<_>>(),if a[2]=="-"{""}else{&a[2]},&a[3],&a[4],false)?;save_new(Path::new(&a[1]),&p)?;},
 "render" if a.len()==5=>{let p=load(Path::new(&a[1]))?;if Path::new(&a[4]).exists(){return Err("Report exists".into())}let rep=render(&p,Path::new(&a[2]),Path::new(&a[3]),&r,2048)?;save_new(Path::new(&a[4]),&rep)?;println!("{}",serde_json::to_string_pretty(&rep)?);},
 "publish" if a.len()==5=>{let p=load(Path::new(&a[1]))?;let rep:Report=serde_json::from_reader(BufReader::new(File::open(&a[3])?))?;println!("{}",publish_review(&p,Path::new(&a[2]),&rep,Path::new(&a[4]))?);},
 "batch" if a.len()==3=>{let (count,v)=automation::execute(Path::new(&a[1]),Path::new(&a[2]),&r)?;println!("{}",serde_json::to_string_pretty(&v)?);if v.len()!=count||v.iter().any(|x|x["status"]!="ok"){return Err("Some jobs incomplete or failed; successful receipts retained".into())}},
 "proof" if a.len()==6=>{let p=load(Path::new(&a[1]))?;println!("{}",connector::proof(&p,a[2].parse()?,a[3].parse()?,a[4].parse()?,Path::new(&a[5]))?);},
 "adaptive" if a.len()==4=>{let p=load(Path::new(&a[1]))?;let q=connector::adaptive_project(&p,Path::new(&a[2]),a[3].parse()?,&r)?;println!("{} shots; see production.studio.json",q.shots.len());},
 "transport-seek-check" if a.len()==3=>{let report=douno_linear_render::seek_transport::audit_seek(Path::new(&a[1]),a[2].parse()?)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "transport-concurrent" if a.len()==3=>{let report=douno_linear_render::transport_bench::compare(a[1].parse()?,a[2].parse()?)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "sequence-audio-cached" if a.len()==7||a.len()==8=>{let options=if let Some(p)=a.get(7){sequence_audio::read_mix(Path::new(p))?}else{sequence_audio::Mix::default()};let report=sequence_audio::render_cached(Path::new(&a[1]),Path::new(&a[2]),Path::new(&a[3]),a[5].parse()?,a[6].parse()?,&options,&r,2048,Path::new(&a[4]),256)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "sequence-audio" if a.len()==6||a.len()==7=>{let options=if let Some(p)=a.get(6){sequence_audio::read_mix(Path::new(p))?}else{sequence_audio::Mix::default()};let report=sequence_audio::render(Path::new(&a[1]),Path::new(&a[2]),Path::new(&a[3]),a[4].parse()?,a[5].parse()?,&options,&r,2048)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "audio-graph-cached" if a.len()==6=>{let report=audio_graph::render_cached(Path::new(&a[1]),Path::new(&a[2]),a[4].parse()?,a[5].parse()?,&r,Path::new(&a[3]),256)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "audio-graph" if a.len()==5=>{let report=audio_graph::render(Path::new(&a[1]),Path::new(&a[2]),a[3].parse()?,a[4].parse()?,&r)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "transport-bench" if a.len()==3=>{let report=douno_linear_render::seek_transport::benchmark(a[1].parse()?,a[2].parse()?)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "transport-check" if a.len()==3=>{let report=douno_linear_render::spsc_pcm::audit_file(Path::new(&a[1]),a[2].parse()?)?;println!("{}",serde_json::to_string_pretty(&report)?);},
 "premix" if a.len()==4=>{let p=load(Path::new(&a[1]))?;println!("{} PCM frames",audio_mix::premix(&p,Path::new(&a[2]),Path::new(&a[3]),&r,2048)?);},
 "hdr-conform" if a.len()==4=>{let cfg:douno_linear_render::hdr_delivery::Settings=serde_json::from_reader(BufReader::new(File::open(&a[2])?))?;println!("{}",douno_linear_render::hdr_delivery::conform(Path::new(&a[1]),Path::new(&a[3]),&cfg)?);},
 "check" if a.len()==2=>{let p=load(Path::new(&a[1]))?;println!("{} frames; SHA256 {}",validate(&p)?,fingerprint(&p)?);},
 _=>return Err(usage.into())}Ok(())}
