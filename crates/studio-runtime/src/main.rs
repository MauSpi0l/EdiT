use douno_studio::*;
use std::{env,fs::File,io::BufReader,path::{Path,PathBuf}};
#[cfg(feature="desktop")] mod desktop;
fn main(){if let Err(e)=run(){eprintln!("BY MAUCHRYS: {e}");std::process::exit(1);}}
fn run()->Result<()>{let a:Vec<String>=env::args().skip(1).collect();let usage="douno-studio: gui | plan OUT MUSIC_OR_- TONE TITLE CLIP... | render PROJECT OUT CACHE REPORT | publish PROJECT REVIEW REPORT OUT | batch JOBS JOURNAL | check PROJECT";let r=Runner::default();let cmd=a.first().map(String::as_str).unwrap_or("gui");match cmd{
 "gui"=>{#[cfg(feature="desktop")]{desktop::run()?;}#[cfg(not(feature="desktop"))]{return Err("Build with --features desktop".into());}},
 "plan" if a.len()>=6=>{let p=plan(&r,&a[5..].iter().map(PathBuf::from).collect::<Vec<_>>(),if a[2]=="-"{""}else{&a[2]},&a[3],&a[4],false)?;save_new(Path::new(&a[1]),&p)?;},
 "render" if a.len()==5=>{let p=load(Path::new(&a[1]))?;if Path::new(&a[4]).exists(){return Err("Report exists".into())}let rep=render(&p,Path::new(&a[2]),Path::new(&a[3]),&r,2048)?;save_new(Path::new(&a[4]),&rep)?;println!("{}",serde_json::to_string_pretty(&rep)?);},
 "publish" if a.len()==5=>{let p=load(Path::new(&a[1]))?;let rep:Report=serde_json::from_reader(BufReader::new(File::open(&a[3])?))?;println!("{}",publish_review(&p,Path::new(&a[2]),&rep,Path::new(&a[4]))?);},
 "batch" if a.len()==3=>{let jobs:Vec<Job>=serde_json::from_reader(BufReader::new(File::open(&a[1])?))?;let v=batch(&jobs,Path::new(&a[2]),&r)?;println!("{}",serde_json::to_string_pretty(&v)?);if v.len()!=jobs.len()||v.iter().any(|x|x["status"]!="ok"){return Err("Some jobs incomplete or failed; successful receipts retained".into())}},
 "check" if a.len()==2=>{let p=load(Path::new(&a[1]))?;println!("{} frames; SHA256 {}",validate(&p)?,fingerprint(&p)?);},
 _=>return Err(usage.into())}Ok(())}
