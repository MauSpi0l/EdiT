//! Real end-to-end acceptance. Run explicitly with FFmpeg, ffprobe and fonts installed.
use douno_studio::*;
use std::{fs, path::PathBuf,time::{SystemTime,UNIX_EPOCH}};
use serde_json::json;
struct Clean(PathBuf);impl Drop for Clean{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
fn args(a:&[&str])->Vec<String>{a.iter().map(|s|s.to_string()).collect()}
#[test]#[ignore="requires FFmpeg, ffprobe, libx264, drawtext and a system font"]
fn production_roundtrip(){let path=std::env::temp_dir().join(format!("bym-089-test-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&path).unwrap();let _cleanup=Clean(path.clone());let r=Runner::default();let mut sources=vec![];for (i,color)in ["red","blue","green"].iter().enumerate(){let f=path.join(format!("clip{i}.mp4"));let src=format!("color=c={color}:s=160x90:r=30:d=4");r.ff(args(&["-f","lavfi","-i",&src,"-f","lavfi","-i","sine=f=440:r=48000:d=4","-shortest","-c:v","libx264","-threads","2","-c:a","aac","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709",f.to_str().unwrap()]),None,false).unwrap();sources.push(f);}let music=path.join("music.wav");r.ff(args(&["-f","lavfi","-i","sine=f=160:r=48000:d=12",music.to_str().unwrap()]),None,false).unwrap();let mut p=plan(&r,&sources,music.to_str().unwrap(),"cine","BY MAUCHRYS",true).unwrap();p.profile="test".into();p.shots[1].title="Motion / Space".into();p.shots[1].template="slide".into();let total=validate(&p).unwrap();assert_eq!(total,360);let file=path.join("test.studio.json");save_new(&file,&p).unwrap();let p=load(&file).unwrap();let cache=path.join("cache");let out=path.join("first.mp4");let a=render(&p,&out,&cache,&r,256).unwrap();assert_eq!(a.frames,total);assert_eq!(a.video_hits,0);assert_eq!(a.audio_hits,0);assert_eq!(hash(&out).unwrap(),a.sha256);let published=path.join("approved.mp4");publish_review(&p,&out,&a,&published).unwrap();assert_eq!(hash(&published).unwrap(),a.sha256);assert!(publish_review(&p,&out,&a,&published).is_err());let mut q=p.clone();q.shots[1].title="Edited motion".into();let q=edit(&p,q).unwrap();let b=render(&q,&path.join("second.mp4"),&cache,&r,256).unwrap();assert_eq!(b.video_hits,2);assert_eq!(b.audio_hits,3);assert!(publish_review(&q,&out,&a,&path.join("stale.mp4")).is_err());let mut locked=q.clone();locked.shots[1].locked=true;let mut changed=locked.clone();changed.shots[0].frames-=1;assert!(edit(&locked,changed).is_err());let jobs=vec![Job{project:path.join("missing.json"),out:path.join("bad.mp4"),cache:cache.clone(),budget_mib:256},Job{project:file,out:path.join("batch.mp4"),cache,budget_mib:256}];let j=path.join("journal");let first=batch(&jobs,&j,&r).unwrap();assert_eq!(first[0]["status"],"error");assert_eq!(first[1]["status"],"ok");let second=batch(&jobs,&j,&r).unwrap();assert_eq!(second[1]["resumed"],true);println!("NATIVE_ACCEPTANCE {}",json!({"frames":total,"video_hits_after_title":b.video_hits,"audio_hits_after_title":b.audio_hits,"normalization":a.normalization,"approved_sha":a.sha256,"batch_resumed":true}));}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn native_connector_roundtrip(){
 let dir=std::env::temp_dir().join(format!("bym-090-native-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();let clip=dir.join("source.mp4");
 r.ff(args(&["-f","lavfi","-i","color=c=red:s=160x90:r=30:d=1","-c:v","libx264","-threads","2","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709",clip.to_str().unwrap()]),None,false).unwrap();
 let mut p=plan(&r,&[clip],"","cine","",false).unwrap();p.profile="test".into();p.video_backend=VideoBackend::Native;p.assume_sdr=true;p.normalize=false;
 let style=dir.join("style.json");let motion=json!({"motion":{"layers":[{"id":"bar","start":0,"end":30,"shape":{"kind":"rounded_rect","radius":0.05},"paint":{"kind":"solid","rgb":[0.0,1.0,0.0]},"x":0.0,"y":0.0,"width":0.5,"height":0.25,"rotation":0.0,"opacity":1.0}],"shutter":0.0,"temporal_samples":1}});save_new(&style,&motion).unwrap();p.shots[0].native_style=style.to_string_lossy().into_owned();
 let proof=dir.join("proof.ppm");connector::proof(&p,0,10,320,&proof).unwrap();let pix=fs::read(&proof).unwrap();let header=b"P6\n320 180\n255\n";assert!(pix.starts_with(header));let i=header.len()+(90*320+160)*3;assert!(pix[i+1]>245&&pix[i]<10&&pix[i+2]<10);
 let cache=dir.join("cache");let first=dir.join("first.mp4");let a=render(&p,&first,&cache,&r,128).unwrap();assert_eq!(a.frames,30);assert_eq!(a.video_hits,0);assert_eq!(a.audio_hits,0);let b=render(&p,&dir.join("second.mp4"),&cache,&r,128).unwrap();assert_eq!(b.video_hits,1);assert_eq!(b.audio_hits,1);
 let mut altered=motion;altered["motion"]["layers"][0]["paint"]["rgb"]=json!([0.,0.,1.]);fs::write(&style,serde_json::to_vec(&altered).unwrap()).unwrap();assert!(publish_review(&p,&first,&a,&dir.join("stale.mp4")).is_err());let c=render(&p,&dir.join("third.mp4"),&cache,&r,128).unwrap();assert_eq!(c.video_hits,0);assert_eq!(c.audio_hits,1);println!("NATIVE_CONNECTOR_ACCEPTANCE {}",json!({"frames":c.frames,"cache_audio_hits":c.audio_hits,"style_hash_invalidates_video":true,"proof_green":true}));
}

#[test]#[ignore="requires FFmpeg and local vector font"]
fn native_title_and_dsp_roundtrip(){
 let dir=std::env::temp_dir().join(format!("bym-091-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();let clip=dir.join("source.mp4");let noise=dir.join("room.wav");
 r.ff(args(&["-f","lavfi","-i","color=c=black:s=160x90:r=30:d=3","-f","lavfi","-i","sine=f=440:r=48000:d=3","-c:v","libx264","-threads","2","-c:a","aac","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709",clip.to_str().unwrap()]),None,false).unwrap();
 r.ff(args(&["-f","lavfi","-i","anoisesrc=r=48000:a=0.005:d=1:seed=42",noise.to_str().unwrap()]),None,false).unwrap();
 let mut p=plan(&r,&[clip],"","cine","MOTION",true).unwrap();p.profile="test".into();p.video_backend=VideoBackend::Native;p.assume_sdr=true;p.normalize=false;p.room_tone=noise.to_string_lossy().into_owned();p.noise_db=6.;
 let proof=dir.join("proof.ppm");connector::proof(&p,0,20,320,&proof).unwrap();let data=fs::read(&proof).unwrap();assert!(data[b"P6\n320 180\n255\n".len()..].iter().filter(|&&v|v>180).count()>30);
 let cache=dir.join("cache");let a=render(&p,&dir.join("first.mp4"),&cache,&r,128).unwrap();assert_eq!(a.frames,90);assert_eq!(a.audio_hits,0);let mut q=p.clone();q.shots[0].title="VISION".into();let b=render(&q,&dir.join("second.mp4"),&cache,&r,128).unwrap();assert_eq!(b.video_hits,0);assert_eq!(b.audio_hits,1);q.noise_db=9.;let c=render(&q,&dir.join("third.mp4"),&cache,&r,128).unwrap();assert_eq!(c.video_hits,1);assert_eq!(c.audio_hits,0);
 println!("NATIVE_TITLE_DSP_ACCEPTANCE {}",json!({"frames":c.frames,"title_proof":true,"audio_cache_reused":b.audio_hits,"video_cache_reused":c.video_hits}));
}

#[test]#[ignore="requires FFmpeg"]
fn dependency_failure_isolation(){let dir=std::env::temp_dir().join(format!("bym-091-dag-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();let c=dir.join("c.mp4");r.ff(args(&["-f","lavfi","-i","color=c=blue:s=160x90:r=30:d=1","-c:v","libx264","-threads","2",c.to_str().unwrap()]),None,false).unwrap();let mut p=plan(&r,&[c],"","cine","",false).unwrap();p.profile="test".into();p.normalize=false;let path=dir.join("valid.json");save_new(&path,&p).unwrap();let make=|id:&str,project:PathBuf,deps:Vec<String>|automation::Node{id:id.into(),depends_on:deps,job:Job{project,out:dir.join(format!("{id}.mp4")),cache:dir.join("cache"),budget_mib:128}};let graph=automation::Graph{nodes:vec![make("blocked",path.clone(),vec!["bad".into()]),make("bad",dir.join("missing.json"),vec![]),make("independent",path,vec![])]};let results=graph.run(&dir.join("journal"),&r).unwrap();assert_eq!(results[0]["status"],"error");assert_eq!(results[1]["status"],"blocked");assert_eq!(results[2]["status"],"ok");assert!(dir.join("independent.mp4").exists());assert!(!dir.join("blocked.mp4").exists());}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn persistent_preview_roundtrip(){
 use std::{sync::Arc,time::{Duration,Instant}};
 fn wait(s:&preview::Session)->preview::Frame{let end=Instant::now()+Duration::from_secs(90);loop{if let Some(v)=s.take(){return v.unwrap()}assert!(Instant::now()<end,"preview timeout");std::thread::sleep(Duration::from_millis(10));}}
 let dir=std::env::temp_dir().join(format!("bym-092-preview-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();let c=dir.join("source.mp4");
 r.ff(args(&["-f","lavfi","-i","testsrc2=s=160x90:r=30:d=2","-c:v","libx264","-g","15","-threads","2","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709",c.to_str().unwrap()]),None,false).unwrap();let mut p=plan(&r,&[c],"","cine","",false).unwrap();p.profile="test".into();p.video_backend=VideoBackend::Native;p.assume_sdr=true;let p=Arc::new(p);let session=preview::Session::new();
 session.request(p.clone(),0,5,preview::Mode::Proof);let a=wait(&session);assert_eq!(a.frame,5);assert_eq!([a.width,a.height],[320,180]);
 session.request(p.clone(),0,6,preview::Mode::Proof);let b=wait(&session);assert_eq!(b.decoder_opens,a.decoder_opens,"sequential preview must reuse decoder");
 let path=dir.join("reference.ppm");connector::proof(&p,0,6,480,&path).unwrap();let data=fs::read(path).unwrap();assert_eq!(&data[b"P6\n320 180\n255\n".len()..],&b.rgb);
 session.request(p.clone(),0,10,preview::Mode::Fast);session.request(p.clone(),0,20,preview::Mode::Fast);session.request(p.clone(),0,25,preview::Mode::Fast);let last=wait(&session);assert_eq!(last.frame,25);assert_eq!(last.rgb.len(),320*180*3);session.clear();assert!(session.take().is_none());println!("PERSISTENT_PREVIEW_ACCEPTANCE {}",json!({"proof_equal":true,"decoder_reused":true,"latest_frame":last.frame,"last_ms":last.elapsed_ms}));
}

#[test]#[ignore="requires FFmpeg and local vector font"]
fn shared_audio_adaptive_roundtrip(){
 let dir=std::env::temp_dir().join(format!("bym-093-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();let c=dir.join("source.mp4");
 r.ff(args(&["-f","lavfi","-i","color=c=gray:s=160x90:r=30:d=3","-f","lavfi","-i","sine=f=440:r=48000:d=3","-c:v","libx264","-threads","2","-c:a","aac","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709",c.to_str().unwrap()]),None,false).unwrap();
 let mut p=plan(&r,&[c],"","cine","MOTION",true).unwrap();p.profile="test".into();p.video_backend=VideoBackend::Native;p.assume_sdr=true;p.normalize=false;p.clean_dialogue=false;
 let cache=dir.join("cache");let pcm=dir.join("mix.raw");let samples=audio_mix::premix(&p,&pcm,&cache,&r,128).unwrap();assert_eq!(samples,144000);assert_eq!(fs::metadata(&pcm).unwrap().len(),samples*8);let raw=fs::read(&pcm).unwrap();assert!(raw.chunks_exact(4).any(|b|f32::from_le_bytes(b.try_into().unwrap()).abs()>0.001));
 let a=render(&p,&dir.join("original.mp4"),&cache,&r,128).unwrap();assert_eq!(a.audio_hits,1);let styles=dir.join("adaptive");let q=connector::adaptive_project(&p,&styles,0.65,&r).unwrap();assert!(styles.join("shot-0000/clip-1.cube").is_file());assert!(!q.shots[0].native_style.is_empty());let q2=load(&styles.join("production.studio.json")).unwrap();assert_eq!(q,q2);let b=render(&q,&dir.join("graded.mp4"),&cache,&r,128).unwrap();assert_eq!(b.frames,90);assert_eq!(b.audio_hits,1);assert_eq!(b.video_hits,0);let second=dir.join("mix2.raw");audio_mix::premix(&q,&second,&cache,&r,128).unwrap();assert_eq!(hash(&pcm).unwrap(),hash(&second).unwrap());println!("SHARED_AUDIO_ADAPTIVE_ACCEPTANCE {}",json!({"samples":samples,"audio_cache_shared":true,"pcm_unchanged_by_color":true,"adaptive_lut":true}));
}

#[test]
#[ignore="requires FFmpeg, ffprobe and a local vector font"]
fn authored_sequence_roundtrip() {
 use douno_studio::commands::{Action,Edit,Request};
 let dir=std::env::temp_dir().join(format!("bym-pr005-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
 fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();
 let red=dir.join("red.mp4");let blue=dir.join("blue.mp4");let music=dir.join("music.wav");
 for (path,color,duration) in [(&red,"red",3),(&blue,"blue",1)] {
   r.ff(args(&["-f","lavfi","-i",&format!("color=c={color}:s=160x90:r=30:d={duration}"),"-f","lavfi","-i",&format!("sine=f=440:r=48000:d={duration}"),"-shortest","-c:v","libx264","-threads","2","-c:a","aac","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709",path.to_str().unwrap()]),None,false).unwrap();
 }
 r.ff(args(&["-f","lavfi","-i","sine=f=160:r=48000:d=4",music.to_str().unwrap()]),None,false).unwrap();
 let mut p=plan(&r,&[red,blue],music.to_str().unwrap(),"cine","CUT",true).unwrap();p.profile="test".into();p.assume_sdr=true;p.normalize=false;p.clean_dialogue=false;p.shots[1].dialogue=false;
 let total=validate(&p).unwrap();assert_eq!(total,120);
 let id=format!("v:{}",p.shots[0].id);
 let original=dir.join("original.json");save_new(&original,&p).unwrap();let v2=dir.join("v2.json");migration::migrate(&original,&v2).unwrap();let j=dir.join("journal");commands::init(&v2,&j).unwrap();
 commands::commit(&j,Request{expected_revision:0,request_id:"overlay".into(),change:Action::Edit{ops:vec![Edit::AddVideoTrack{id:"V2".into()},Edit::MoveVideo{id,track:"V2".into(),start_frame:10}]}}).unwrap();
 let before=dir.join("gap.ppm");let over=dir.join("over.ppm");let after=dir.join("after.ppm");
 sequence::proof(&j,0,320,&before,&r).unwrap();sequence::proof(&j,95,320,&over,&r).unwrap();sequence::proof(&j,100,320,&after,&r).unwrap();
 let read=|f:&std::path::Path|{let b=fs::read(f).unwrap();let h=b"P6\n320 180\n255\n";assert!(b.starts_with(h));let i=h.len()+(30*320+160)*3;[b[i],b[i+1],b[i+2]]};
 let a=read(&before);let b=read(&over);let c=read(&after);assert!(a.iter().all(|v|*v<8));assert!(b[0]>180&&b[2]<30);assert!(c[2]>180&&c[0]<30);
 // Exercise the same persistent monitor used by the V2 desktop. Compare its pixels to proof.
 let session=preview::Session::new();let status=commands::status(&j).unwrap();
 let wait=||{let deadline=std::time::Instant::now()+std::time::Duration::from_secs(90);loop{if let Some(v)=session.take(){break v}assert!(std::time::Instant::now()<deadline,"sequence monitor timeout");std::thread::sleep(std::time::Duration::from_millis(10));}};
 session.request_sequence(j.clone(),status.revision,status.document_sha256.clone(),94,preview::Mode::Proof);let first=wait().unwrap();
 session.request_sequence(j.clone(),status.revision,status.document_sha256.clone(),95,preview::Mode::Proof);let second=wait().unwrap();
 assert_eq!(first.decoder_opens,second.decoder_opens);assert_eq!(second.frame,95);
 let ppm=fs::read(&over).unwrap();assert_eq!(second.rgb,&ppm[b"P6\n320 180\n255\n".len()..]);
 session.clear();
 let stale=dir.join("stale.mp4");assert!(sequence::render_checked(&j,&stale,&dir.join("cache"),&r,128,Some((0,status.document_sha256.clone()))).is_err());assert!(!stale.exists());
 println!("SEQUENCE_MONITOR_ACCEPTANCE {}",json!({"proof_equal":true,"decoder_reused":true,"stale_render_rejected":true,"last_ms":second.elapsed_ms}));
 // Audio-only graph follows the current journal, including the moved linked dialogue.
 let mix=sequence_audio::Mix{expected_revision:Some(1),expected_document_sha256:Some(status.document_sha256.clone()),music_bus_gain:Some(0.),tracks:[("A2".into(),sequence_audio::TrackMix{mute:true,..Default::default()})].into_iter().collect(),..Default::default()};
 let pcm=dir.join("audio-gap.raw");let ar=sequence_audio::render(&j,&pcm,&dir.join("cache"),0,1600,&mix,&r,128).unwrap();
 assert_eq!(ar["revision"],1);assert_eq!(ar["prepared_sources"],0);assert_eq!(ar["mix"]["frames"],1600);assert!(fs::read(&pcm).unwrap().iter().all(|&b|b==0));
 let a=dir.join("audio-a.raw");let b=dir.join("audio-b.raw");
 let ar=sequence_audio::render(&j,&a,&dir.join("cache"),16000,3200,&mix,&r,128).unwrap();
 let br=sequence_audio::render(&j,&b,&dir.join("cache"),17600,1600,&mix,&r,128).unwrap();
 assert_eq!(ar["prepared_sources"],1);assert_eq!(br["source_cache_hits"],1);
 assert_eq!(fs::read(&b).unwrap(),fs::read(&a).unwrap()[12800..]);
 assert!(fs::read(&a).unwrap().iter().any(|&v|v!=0));
 assert!(ar["mix"]["track_meters"][0]["peak"].as_f64().unwrap()>0.);
 let stale_audio=dir.join("audio-stale.raw");
 let stale_mix=sequence_audio::Mix{expected_revision:Some(0),..Default::default()};
 assert!(sequence_audio::render(&j,&stale_audio,&dir.join("cache"),0,1600,&stale_mix,&r,128).is_err());assert!(!stale_audio.exists());
 let music_only=sequence_audio::Mix{tracks:[("A1".into(),sequence_audio::TrackMix{mute:true,..Default::default()})].into_iter().collect(),..Default::default()};
 let music_pcm=dir.join("audio-music.raw");let mr=sequence_audio::render(&j,&music_pcm,&dir.join("cache"),1600,1600,&music_only,&r,128).unwrap();assert_eq!(mr["prepared_sources"],1);assert_eq!(fs::metadata(music_pcm).unwrap().len(),12800);
 println!("SEQUENCE_AUDIO_GRAPH_ACCEPTANCE {}",br);
 let blocks=dir.join("mix-blocks");let x=dir.join("audio-cached-first.raw");let y=dir.join("audio-cached-second.raw");
 let xrep=sequence_audio::render_cached(&j,&x,&dir.join("cache"),16000,3200,&mix,&r,128,&blocks,4).unwrap();
 let yrep=sequence_audio::render_cached(&j,&y,&dir.join("cache"),16000,3200,&mix,&r,128,&blocks,4).unwrap();
 assert_eq!(xrep["mix"]["block_cache"]["misses"],2);assert_eq!(yrep["mix"]["block_cache"]["hits"],2);
 assert_eq!(fs::read(x).unwrap(),fs::read(&a).unwrap());assert_eq!(fs::read(y).unwrap(),fs::read(&a).unwrap());
 // Actual delivery paths, not only standalone diagnostics.
 let profile=dir.join("native-mix.json");sequence_audio::save_profile(&j,&profile,&mix).unwrap();
 let loaded=sequence_audio::load_profile(&j,&profile).unwrap();assert!(loaded.expected_revision.is_none());assert!(loaded.tracks["A2"].mute);
 assert!(sequence_audio::save_profile(&j,&profile,&mix).is_err());
 let mut invalid_mix=loaded.clone();invalid_mix.tracks.insert("unknown".into(),Default::default());assert!(sequence_audio::save_profile(&j,&dir.join("invalid-mix.json"),&invalid_mix).is_err());
 let wav=dir.join("sequence-native.wav");let wr=sequence_audio::render_wav(&j,&wav,&dir.join("cache"),16000,3200,&mix,&r,128,&blocks,4).unwrap();
 let wb=fs::read(&wav).unwrap();assert_eq!(&wb[..4],b"RIFF");assert_eq!(&wb[8..12],b"WAVE");assert_eq!(&wb[36..40],b"fact");assert_eq!(&wb[48..52],b"data");
 assert_eq!(&wb[56..],fs::read(&a).unwrap().as_slice());assert_eq!(wr["file_sha256"],hash(&wav).unwrap());assert_eq!(wr["mix"]["block_cache"]["hits"],2);
 let wi=r.probe(&wav,false).unwrap();assert_eq!(wi["streams"][0]["codec_name"],"pcm_f32le");assert_eq!(wi["streams"][0]["sample_rate"],"48000");
 assert!(sequence_audio::render_wav(&j,&wav,&dir.join("cache"),0,1600,&mix,&r,128,&blocks,4).is_err());
 let full=dir.join("sequence-native-full.raw");let fr=sequence_audio::render_cached(&j,&full,&dir.join("cache"),0,192000,&mix,&r,128,&blocks,4).unwrap();
 let mixed=dir.join("sequence-native-mix.mp4");let mr=sequence::render_mixed(&j,&mixed,&dir.join("cache"),&r,128,&mix,&blocks,4).unwrap();
 assert_eq!(mr["audio_provider"],"native_range_graph");assert_eq!(mr["master_pcm_sha256"],fr["mix"]["output_sha256"]);assert_eq!(mr["frames"],120);assert_eq!(mr["sha256"],hash(&mixed).unwrap());
 assert_eq!(mr["normalization"]["status"],"native_mix_no_legacy_normalization");
 assert_eq!(mr["native_mix"]["mix"]["block_cache"]["misses"],0);
 println!("NATIVE_MIX_DELIVERY_ACCEPTANCE {}",mr);
 let mut dsp_mix=mix.clone();dsp_mix.dsp=audio_dsp::Settings::dialogue_preset();dsp_mix.dsp.limiter.ceiling_db=-12.;
 let dsp_full=dir.join("dsp-full.raw");let df=sequence_audio::render_cached(&j,&dsp_full,&dir.join("cache"),0,192000,&dsp_mix,&r,128,&blocks,4).unwrap();
 let dsp_wav=dir.join("dsp-range.wav");let dw=sequence_audio::render_wav(&j,&dsp_wav,&dir.join("cache"),16000,3200,&dsp_mix,&r,128,&blocks,4).unwrap();
 let data=fs::read(&dsp_full).unwrap();let w=fs::read(&dsp_wav).unwrap();assert_eq!(&w[56..],&data[16000*8..19200*8]);
 assert_eq!(dw["mix"]["dsp"]["preroll_frames"],16000);assert!(dw["mix"]["block_cache"].is_null());
 assert!(df["mix"]["dsp"]["output_peak"].as_f64().unwrap()<=10f64.powf(-12./20.)+1e-10);
 let dsp_mp4=dir.join("dsp-native.mp4");let dm=sequence::render_mixed(&j,&dsp_mp4,&dir.join("cache"),&r,128,&dsp_mix,&blocks,4).unwrap();
 assert_eq!(dm["master_pcm_sha256"],df["mix"]["output_sha256"]);assert_eq!(dm["native_mix"]["mix"]["dsp"]["processed_frames"],192000);
 assert_ne!(dm["master_pcm_sha256"],mr["master_pcm_sha256"]);
 println!("NATIVE_DSP_DELIVERY_ACCEPTANCE {}",dm);
 let advice=audio_intelligence::recommend_sequence(&j,&dir.join("cache"),&blocks,16000,3200,&mix,true,&r).unwrap();
 assert_eq!(advice.revision,1);assert_eq!(advice.baseline.frames,3200);assert!(advice.voice_intent);
 assert!(advice.baseline.rms_dbfs.is_finite());assert_eq!(advice.candidate.is_some(),advice.comparison.is_some());
 println!("NATIVE_AUDIO_INTELLIGENCE_ACCEPTANCE {}",serde_json::to_string(&advice).unwrap());
 let ab=dir.join("sequence-ab.wav");
 let abrep=audio_intelligence::audition_sequence(&j,&ab,&dir.join("cache"),&blocks,16000,3200,&dsp_mix,&r).unwrap();
 assert_eq!(abrep.revision,1);assert_eq!(abrep.frames_each,3200);assert_eq!(abrep.total_frames,30400);
 assert!((abrep.matched_rms_a_dbfs-abrep.matched_rms_b_dbfs).abs()<0.001);assert!(abrep.peak_dbfs<= -0.9999);
 assert_eq!(abrep.sha256,hash(&ab).unwrap());let bytes=fs::read(&ab).unwrap();
 assert_eq!(bytes.len(),56+30400*8);assert!(bytes[56+3200*8..56+27200*8].iter().all(|x|*x==0));
 assert!(audio_intelligence::audition_sequence(&j,&ab,&dir.join("cache"),&blocks,16000,3200,&dsp_mix,&r).is_err());
 println!("NATIVE_AUDITION_ACCEPTANCE {}",serde_json::to_string(&abrep).unwrap());
 let lab=dir.join("sequence-lufs-ab.wav");let lr=audio_intelligence::audition_sequence_loudness(&j,&lab,&dir.join("cache"),&blocks,16000,48000,&dsp_mix,&r).unwrap();assert_eq!(lr.matching_mode,"gated_lufs");assert!((lr.matched_lufs_a.unwrap()-lr.matched_lufs_b.unwrap()).abs()<=0.15);assert!(lr.peak_dbfs<= -0.9999);assert_eq!(hash(&lab).unwrap(),lr.sha256);println!("NATIVE_LOUDNESS_AUDITION_ACCEPTANCE {}",serde_json::to_string(&lr).unwrap());
 let out=dir.join("sequence.mp4");let rep=sequence::render(&j,&out,&dir.join("cache"),&r,128).unwrap();assert_eq!(rep["frames"],120);assert_eq!(rep["samples_per_channel"],192000);assert_eq!(rep["revision"],1);assert_eq!(rep["video_tracks"],2);assert_eq!(rep["sha256"],hash(&out).unwrap());
 assert!(sequence::render(&j,&out,&dir.join("cache"),&r,128).is_err());
 commands::commit(&j,Request{expected_revision:1,request_id:"undo".into(),change:Action::Undo}).unwrap();let undone=dir.join("undone.ppm");sequence::proof(&j,95,320,&undone,&r).unwrap();assert_eq!(read(&undone),c);
 // R3: split the unlinked blue shot, then shorten its right portion with global ripple.
 let blue_id=format!("v:{}",p.shots[1].id);
 commands::commit(&j,Request{expected_revision:2,request_id:"razor".into(),change:Action::Edit{ops:vec![Edit::SplitVideo{id:blue_id,at_frame:105,new_id:"v:tail".into()}]}}).unwrap();
 commands::commit(&j,Request{expected_revision:3,request_id:"ripple-tail".into(),change:Action::Edit{ops:vec![Edit::RippleVideo{id:"v:tail".into(),delta_frames:-5}]}}).unwrap();
 let trimmed=dir.join("trimmed.mp4");let rep2=sequence::render(&j,&trimmed,&dir.join("cache"),&r,128).unwrap();
 assert_eq!(rep2["frames"],115);assert_eq!(rep2["samples_per_channel"],184000);assert_eq!(rep2["revision"],4);assert_eq!(rep2["sha256"],hash(&trimmed).unwrap());
 assert!(sequence::proof(&j,115,320,&dir.join("outside.ppm"),&r).is_err());
 println!("ADVANCED_EDIT_DELIVERY {}",rep2);
 println!("SEQUENCE_ACCEPTANCE {}",rep);
}

#[test]
#[ignore="requires FFmpeg with zscale and 10-bit x265"]
fn mixed_hdr_sequence_delivery(){
 let dir=std::env::temp_dir().join(format!("bym-pr008-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
 fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();
 let sdr=dir.join("sdr.mp4");let pq=dir.join("pq.mp4");
 r.ff(args(&["-f","lavfi","-i","color=white:s=160x90:r=30:d=1","-vf","format=yuv444p,geq=lum=235:cb=128:cr=128,setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709","-c:v","libx264","-threads","2","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-movflags","+write_colr",sdr.to_str().unwrap()]),None,false).unwrap();
 r.ff(args(&["-f","lavfi","-i","color=white:s=160x90:r=30:d=1","-vf","format=yuv444p10le,geq=lum=646:cb=512:cr=512,setparams=range=limited:color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc","-c:v","libx265","-x265-params","pools=2:frame-threads=1:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:log-level=error","-pix_fmt","yuv420p10le","-color_primaries","bt2020","-color_trc","smpte2084","-colorspace","bt2020nc","-color_range","tv","-movflags","+write_colr",pq.to_str().unwrap()]),None,false).unwrap();
 let cfg=douno_linear_render::hdr_delivery::Settings::default();
 let conform=dir.join("conformed.mp4");douno_linear_render::hdr_delivery::conform(&sdr,&conform,&cfg).unwrap();
 assert!(plan(&r,&[pq.clone()],"","cine","",false).is_err());
 let mut p=plan_hdr(&r,&[sdr,pq],"","cine","",false).unwrap();p.profile="test".into();p.normalize=false;
 assert_eq!(validate(&p).unwrap(),60);
 let v1=dir.join("mixed.json");save_new(&v1,&p).unwrap();let v2=dir.join("mixed.v2.json");migration::migrate(&v1,&v2).unwrap();let journal=dir.join("journal");commands::init(&v2,&journal).unwrap();
 let cache=dir.join("cache");let out=dir.join("mixed-pq.mp4");assert!(sequence::render(&journal,&dir.join("invalid-sdr.mp4"),&cache,&r,128).is_err());
 let rep=sequence::render_hdr(&journal,&out,&cache,&r,128,&cfg).unwrap();assert_eq!(rep["frames"],60);assert_eq!(rep["samples_per_channel"],96000);assert_eq!(rep["provider"],"native_pq_sequence_cpu");
 let snap=commands::status(&journal).unwrap();
 let expected=(snap.revision,snap.document_sha256);
 let program=dir.join("program.mp4");
 let blocks=dir.join("blocks");
 let mix=sequence_audio::Mix{stem_role:Some("wav-only".into()),..Default::default()};
 let deliver=|cfg:&douno_linear_render::hdr_delivery::Settings,stamp|sequence::render_program(&journal,&program,&cache,&r,128,&mix,&blocks,32,Some(cfg),stamp);
 let mut bad=cfg.clone();bad.white_nits=250.;bad.peak_nits=200.;bad.knee_nits=100.;
 assert!(deliver(&bad,expected.clone()).is_err());
 assert!(deliver(&cfg,(expected.0+1,expected.1.clone())).is_err());
 assert!(!program.exists());
 let master=deliver(&cfg,expected).unwrap();
 assert_eq!(master["audio_provider"],"native_range_graph");
 assert_eq!(master["color_tags"]["transfer"],"smpte2084");
 assert_eq!(master["color_tags"]["pixel_format"],"yuv420p10le");
 assert_eq!(master["samples_per_channel"],96000);
 assert_eq!(mix.stem_role.as_deref(),Some("wav-only"));
 let inspect=r.probe(&out,true).unwrap();let stream=inspect["streams"].as_array().unwrap().iter().find(|s|s["codec_type"]=="video").unwrap();assert_eq!(stream["color_transfer"],"smpte2084");assert_eq!(stream["pix_fmt"],"yuv420p10le");
 let get=|frame:u32|{let raw=dir.join(format!("patch-{frame}.raw"));let filter=format!("select=eq(n\\,{frame}),zscale=pin=2020:tin=smpte2084:min=2020_ncl:rin=limited:p=2020:t=smpte2084:m=gbr:r=full,format=gbrp16le,format=rgb48le");r.ff(args(&["-i",out.to_str().unwrap(),"-vf",&filter,"-frames:v","1","-f","rawvideo",raw.to_str().unwrap()]),None,false).unwrap();let bytes=fs::read(raw).unwrap();assert_eq!(bytes.len(),320*180*6);let i=(90*320+160)*6;douno_linear_render::hdr::pq_decode(u16::from_le_bytes([bytes[i],bytes[i+1]])as f64/65535.)};
 let a=get(10);let b=get(40);assert!((a-203.).abs()<15.,"SDR white={a}");assert!(b>400.&&b<800.,"HDR patch={b}");
 let proof=dir.join("proof.ppm");sequence::proof_hdr(&journal,40,&proof,&r,&cfg).unwrap();assert!(fs::read(proof).unwrap().starts_with(b"P6\n320 180\n255\n"));
 let view=commands::view(&journal).unwrap();let item=view.document.sequence.tracks.iter().find(|t|t.role==douno_core::project_v2::Role::Video).unwrap().items.first().unwrap();
 let douno_core::project_v2::Source::Media(source)=&item.source else{panic!("media")};
 let motion=timeline_effects::Motion{zoom_ppm:1000000,x_ppm:0,y_ppm:0,rotation_mdeg:0,opacity_ppm:1000000,exposure_milli_ev:1000,opacity_keys:vec![],..Default::default()};
 commands::commit(&journal,commands::Request{expected_revision:0,request_id:"hdr-motion".into(),change:commands::Action::Edit{ops:vec![commands::Edit::SetMotion{id:item.id.clone(),source_sha256:source.clone(),motion}]}}).unwrap();
 commands::commit(&journal,commands::Request{expected_revision:1,request_id:"hdr-mask".into(),change:commands::Action::Edit{ops:vec![commands::Edit::SetRotoMask{id:item.id.clone(),source_sha256:source.clone(),points_ppm:vec![[0,0],[750000,0],[750000,1000000],[0,1000000]],feather_ppm:0}]}}).unwrap();
 let edited=dir.join("edited-pq.mp4");let edited_rep=sequence::render_hdr(&journal,&edited,&cache,&r,128,&cfg).unwrap();assert_eq!(edited_rep["revision"],2);assert_eq!(edited_rep["frames"],60);assert_eq!(edited_rep["samples_per_channel"],96000);
 let raw=dir.join("edited.raw");r.ff(args(&["-i",edited.to_str().unwrap(),"-vf","select=eq(n\\,10),zscale=pin=2020:tin=smpte2084:min=2020_ncl:rin=limited:p=2020:t=smpte2084:m=gbr:r=full,format=gbrp16le,format=rgb48le","-frames:v","1","-f","rawvideo",raw.to_str().unwrap()]),None,false).unwrap();
 let bytes=fs::read(raw).unwrap();let read=|x:usize|{let i=(90*320+x)*6;douno_linear_render::hdr::pq_decode(u16::from_le_bytes([bytes[i],bytes[i+1]])as f64/65535.)};let lit=read(160);let dark=read(290);assert!(lit>a*1.7&&lit<a*2.3&&dark<5.,"edited HDR {lit}/{dark}, original {a}");
 println!("PR015_HDR_EFFECT_ACCEPTANCE {}",json!({"original_nits":a,"exposure_nits":lit,"masked_nits":dark,"receipt":edited_rep}));
 println!("HDR_SEQUENCE_ACCEPTANCE {}",json!({"frames":60,"samples_per_channel":96000,"sdr_white_nits":a,"hdr_patch_nits":b,"receipt":rep,"proof":"sdr approximation"}));
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn luma_native_handoff_roundtrip(){
 let dir=std::env::temp_dir().join(format!("bym-luma-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();
 let src=dir.join("clip.mp4");r.ff(args(&["-f","lavfi","-i","color=c=red:s=160x90:r=30:d=1","-f","lavfi","-i","sine=f=880:r=48000:d=1","-shortest","-c:v","libx264","-threads","2","-c:a","aac","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv",src.to_str().unwrap()]),None,false).unwrap();
 let signal=r.probe(&src,false).unwrap();println!("LUMA_FIXTURE_SIGNAL {}",signal);
 let music=dir.join("tone.wav");r.ff(args(&["-f","lavfi","-i","sine=f=440:r=48000:d=1","-c:a","pcm_s16le",music.to_str().unwrap()]),None,false).unwrap();
 let fx=json!({"x":0,"y":0,"scale":100,"rotation":0,"anchorX":0,"anchorY":0,"opacity":100,"speed":100,"volume":0,"pan":0,"fadeIn":0,"fadeOut":0,"exposure":0,"contrast":0,"temperature":0,"saturation":100,"text":"THE QUIET NORTH","fontSize":100});
 let mut p=json!({"schema":1,"name":"Handoff","settings":{"fps":30,"resolution":[1920,1080],"sampleRate":48000},"duration":30,"assets":[{"id":"v","name":"clip.mp4","type":"video","duration":30,"still":null,"local":{"name":"clip.mp4","size":fs::metadata(&src).unwrap().len(),"modified":0,"mime":"video/mp4","seconds":1.0,"width":160,"height":90}},{"id":"a","name":"tone.wav","type":"audio","duration":30,"still":null,"local":{"name":"tone.wav","size":fs::metadata(&music).unwrap().len(),"modified":0,"mime":"audio/wav","seconds":1.0,"width":0,"height":0}}],"tracks":[{"id":"V1","name":"Video","type":"video","height":70,"locked":false,"mute":false,"solo":false},{"id":"A1","name":"Audio","type":"audio","height":48,"locked":false,"mute":false,"solo":false}],"clips":[{"id":"c","assetId":"v","trackId":"V1","start":0,"in":5,"out":15,"speed":100,"effects":fx.clone(),"keyframes":{}},{"id":"d","assetId":"v","trackId":"V1","start":10,"in":15,"out":25,"speed":100,"effects":fx.clone(),"keyframes":{}},{"id":"m","assetId":"a","trackId":"A1","start":0,"in":0,"out":20,"speed":100,"effects":fx,"keyframes":{}}],"markers":[],"range":{"in":0,"out":30}});
 let project=dir.join("luma.json");let bind=dir.join("bindings.json");save_new(&project,&p).unwrap();
 save_new(&bind,&json!({"schema":1,"sources":[{"asset_id":"v","path":src,"sha256":hash(&src).unwrap()},{"asset_id":"a","path":music,"sha256":hash(&music).unwrap()}]})).unwrap();
 assert!(luma_bridge::audit(&project).unwrap().ready);let out=dir.join("native");let rep=luma_bridge::import(&project,&bind,&out,&r).unwrap();assert_eq!(rep["frames"],20);assert_eq!(rep["clip_map"][0]["source_in"],5);assert_eq!(commands::status(&out.join("journal")).unwrap().revision,0);
 let mix=sequence_audio::read_mix(&out.join("mix.json")).unwrap();assert!(mix.raw_dialogue);assert_eq!(mix.dialogue_envelopes.len(),2);
 let wav=dir.join("handoff.wav");let wr=sequence_audio::render_wav(&out.join("journal"),&wav,&dir.join("cache"),0,20*1600,&mix,&r,128,&dir.join("blocks"),4).unwrap();assert!(wr["mix"]["peak"].as_f64().unwrap()>0.);assert_eq!(wr["raw_dialogue"],true);assert_eq!(wr["prepared_sources"],3);
 let mut restored=mix.clone();restored.raw_dialogue=false;
 let other=dir.join("restored.wav");let rr=sequence_audio::render_wav(&out.join("journal"),&other,&dir.join("cache"),0,20*1600,&restored,&r,128,&dir.join("blocks"),4).unwrap();assert_ne!(rr["mix"]["output_sha256"],wr["mix"]["output_sha256"]);assert_eq!(rr["raw_dialogue"],false);
 let mp4=dir.join("handoff.mp4");let mr=sequence::render_mixed(&out.join("journal"),&mp4,&dir.join("cache"),&r,128,&mix,&dir.join("blocks"),4).unwrap();assert_eq!(mr["frames"],20);assert_eq!(mr["master_pcm_sha256"],wr["mix"]["output_sha256"]);assert_eq!(mr["sha256"],hash(&mp4).unwrap());
 assert!(luma_bridge::import(&project,&bind,&out,&r).is_err());let wrong=dir.join("wrong-bindings.json");let mut bindings:serde_json::Value=serde_json::from_slice(&fs::read(&bind).unwrap()).unwrap();bindings["sources"][0]["sha256"]=json!("0".repeat(64));save_new(&wrong,&bindings).unwrap();assert!(luma_bridge::import(&project,&wrong,&dir.join("wrong"),&r).is_err());assert!(!dir.join("wrong").exists());p["clips"][0]["effects"]["scale"]=json!(125);fs::write(&project,serde_json::to_vec(&p).unwrap()).unwrap();assert!(!luma_bridge::audit(&project).unwrap().ready);assert!(luma_bridge::import(&project,&bind,&dir.join("reject"),&r).is_err());assert!(!dir.join("reject").exists());
 println!("LUMA_NATIVE_HANDOFF_ACCEPTANCE {}",mr);
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn luma_session_http_roundtrip(){
 use std::{net::{TcpListener,TcpStream},io::{Read,Write}};
 let dir=std::env::temp_dir().join(format!("luma-http-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();
 let src=dir.join("red.mp4");r.ff(args(&["-f","lavfi","-i","color=c=red:s=160x90:r=30:d=2","-c:v","libx264","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709",src.to_str().unwrap()]),None,false).unwrap();
 let mut p=plan(&r,&[src],"","cine","",false).unwrap();p.profile="test".into();p.assume_sdr=true;p.shots[0].frames=60;
 let id=format!("v:{}",p.shots[0].id);let v1=dir.join("v1.json");let v2=dir.join("v2.json");let j=dir.join("journal");save_new(&v1,&p).unwrap();migration::migrate(&v1,&v2).unwrap();commands::init(&v2,&j).unwrap();
 let listener=TcpListener::bind(("127.0.0.1",0)).unwrap();let addr=listener.local_addr().unwrap();let token="a".repeat(64);let t=token.clone();let journal=j.clone();let worker=std::thread::spawn(move||luma_session::serve(listener,&journal,&t).unwrap());
 let request=|origin:&str,secret:&str,payload:&serde_json::Value|{let mut s=TcpStream::connect(addr).unwrap();s.set_read_timeout(Some(std::time::Duration::from_secs(90))).unwrap();let body=serde_json::to_vec(payload).unwrap();write!(s,"POST /rpc HTTP/1.1\r\nHost: {addr}\r\nOrigin: {origin}\r\nX-Luma-Token: {secret}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",body.len()).unwrap();s.write_all(&body).unwrap();let mut out=vec![];s.read_to_end(&mut out).unwrap();let pos=out.windows(4).position(|w|w==b"\r\n\r\n").unwrap()+4;let ok=out.starts_with(b"HTTP/1.1 200");(ok,out[pos..].to_vec())};
 let origin=format!("http://{addr}");assert!(!request("http://evil.invalid",&token,&json!({"method":"view"})).0);assert!(!request(&origin,"wrong",&json!({"method":"view"})).0);
 let (ok,body)=request(&origin,&token,&json!({"method":"view"}));assert!(ok);let v:serde_json::Value=serde_json::from_slice(&body).unwrap();assert_eq!(v["status"]["revision"],0);assert!(!String::from_utf8(body).unwrap().contains("original_v1"));
 let edit=json!({"expected_revision":0,"request_id":"split-1","change":{"action":"edit","ops":[{"op":"split_video","id":id,"at_frame":30,"new_id":"v:new"}]}});
 assert!(request(&origin,&token,&json!({"method":"preview","request":edit})).0);assert_eq!(commands::status(&j).unwrap().revision,0);
 assert!(request(&origin,&token,&json!({"method":"commit","request":edit})).0);assert_eq!(commands::status(&j).unwrap().revision,1);
 assert!(!request(&origin,&token,&json!({"method":"commit","request":{"expected_revision":0,"request_id":"stale","change":{"action":"undo"}}})).0);
 let s=commands::status(&j).unwrap();let (ok,pix)=request(&origin,&token,&json!({"method":"proof","revision":s.revision,"document_sha256":s.document_sha256,"frame":15}));assert!(ok,"{}",String::from_utf8_lossy(&pix));assert!(pix.starts_with(b"P6\n"));
 let preview=json!({"method":"preview_batch","revision":s.revision,"document_sha256":s.document_sha256,"start":14,"count":3});
 let (ok,first)=request(&origin,&token,&preview);assert!(ok,"{}",String::from_utf8_lossy(&first));assert_eq!(&first[..4],b"LMB1");assert_eq!(u32::from_le_bytes(first[12..16].try_into().unwrap()),3);assert_eq!(u32::from_le_bytes(first[24..28].try_into().unwrap()),0);
 let (ok,again)=request(&origin,&token,&preview);assert!(ok);assert_eq!(u32::from_le_bytes(again[24..28].try_into().unwrap()),3);assert_eq!(&first[32..],&again[32..]);
 let source=dir.join("red.mp4");let original=fs::read(&source).unwrap();let mut altered=original.clone();altered.push(0);fs::write(&source,&altered).unwrap();assert!(!request(&origin,&token,&preview).0);fs::write(&source,&original).unwrap();let (ok,recovered)=request(&origin,&token,&preview);assert!(ok);assert_eq!(u32::from_le_bytes(recovered[24..28].try_into().unwrap()),0);assert_eq!(&first[32..],&recovered[32..]);
 assert!(!request(&origin,&token,&json!({"method":"preview_batch","revision":s.revision,"document_sha256":s.document_sha256,"start":0,"count":9})).0);
 let av=json!({"method":"av_batch","revision":s.revision,"document_sha256":s.document_sha256,"start":14,"count":3,"mix":{"raw_dialogue":true,"master_gain":0.65}});
 let (ok,paired)=request(&origin,&token,&av);assert!(ok,"{}",String::from_utf8_lossy(&paired));assert_eq!(&paired[..4],b"LAV1");assert_eq!(&paired[32..first.len()],&first[32..]);assert_eq!(paired.len(),first.len()+3*1600*8);assert!(paired[first.len()..].iter().all(|x|*x==0));
 let (_,stats)=request(&origin,&token,&json!({"method":"av_stats"}));let stats:serde_json::Value=serde_json::from_slice(&stats).unwrap();assert_eq!(stats["window_renders"],1);assert_eq!(stats["requests"],1);
 let (ok,cached)=request(&origin,&token,&av);assert!(ok);assert_eq!(&cached[32..],&paired[32..]);let (_,stats)=request(&origin,&token,&json!({"method":"av_stats"}));let stats:serde_json::Value=serde_json::from_slice(&stats).unwrap();assert_eq!(stats["window_hits"],1);assert_eq!(stats["window_renders"],1);
 let mut cross=av.clone();cross["start"]=json!(30);cross["count"]=json!(8);assert!(request(&origin,&token,&cross).0);let (_,stats)=request(&origin,&token,&json!({"method":"av_stats"}));let stats:serde_json::Value=serde_json::from_slice(&stats).unwrap();assert_eq!(stats["window_renders"],2);assert_eq!(stats["resident_windows"],2);assert!(stats["resident_pcm_bytes"].as_u64().unwrap()<=819200);
 let mut stale=av.clone();stale["mix"]["expected_revision"]=json!(0);assert!(!request(&origin,&token,&stale).0);
 let mut dsp=av.clone();dsp["mix"]["dsp"]=json!({"limiter":{"enabled":true,"ceiling_db":-1.0}});let (ok,processed)=request(&origin,&token,&dsp);assert!(ok,"{}",String::from_utf8_lossy(&processed));assert_eq!(processed.len(),paired.len());assert!(processed[first.len()..].chunks_exact(4).all(|x|f32::from_le_bytes(x.try_into().unwrap())==0.));
 let source_hash=p.shots[0].sha256.clone();let right_preview=json!({"method":"preview_batch","revision":s.revision,"document_sha256":s.document_sha256,"start":30,"count":3});
 let (ok,right)=request(&origin,&token,&right_preview);assert!(ok);
 let motion=json!({"expected_revision":1,"request_id":"motion-right","change":{"action":"edit","ops":[{"op":"set_motion","id":"v:new","source_sha256":source_hash,"motion":{"zoom_ppm":1000000,"x_ppm":0,"y_ppm":0,"rotation_mdeg":0,"opacity_ppm":500000,"exposure_milli_ev":0}}]}});
 assert!(request(&origin,&token,&json!({"method":"commit","request":motion})).0);
 let next=commands::status(&j).unwrap();let mut left_new=preview.clone();left_new["revision"]=json!(next.revision);left_new["document_sha256"]=json!(next.document_sha256);
 let (ok,left)=request(&origin,&token,&left_new);assert!(ok);assert_eq!(u32::from_le_bytes(left[24..28].try_into().unwrap()),3);assert_eq!(&left[32..],&first[32..]);
 let mut right_new=left_new.clone();right_new["start"]=json!(30);let (ok,changed)=request(&origin,&token,&right_new);assert!(ok);assert_eq!(u32::from_le_bytes(changed[24..28].try_into().unwrap()),0);assert_ne!(&changed[32..],&right[32..]);
 println!("PR015_INCREMENTAL_PREVIEW unchanged_hits=3 changed_hits=0 unchanged_rgb_exact=true");
 assert!(request(&origin,&token,&json!({"method":"commit","request":{"expected_revision":2,"request_id":"undo-motion","change":{"action":"undo"}}})).0);
 assert!(request(&origin,&token,&json!({"method":"commit","request":{"expected_revision":3,"request_id":"undo-1","change":{"action":"undo"}}})).0);
 assert!(!request(&origin,&token,&preview).0);assert!(!request(&origin,&token,&av).0);assert_eq!(commands::status(&j).unwrap().revision,4);
 assert!(request(&origin,&token,&json!({"method":"close"})).0);worker.join().unwrap();
 println!("LUMA_NATIVE_SESSION_ACCEPTANCE revision=4 preview_nonmutating=true token_origin_rejected=true native_proof=true");
}

#[test]#[ignore="requires FFmpeg and FFprobe"]
fn luma_compressed_proxy_roundtrip(){let dir=std::env::temp_dir().join(format!("luma-proxy-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();let src=dir.join("source.mp4");r.ff(args(&["-f","lavfi","-i","testsrc2=size=960x540:rate=30:duration=1","-c:v","libx264","-threads","2","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv",src.to_str().unwrap()]),None,false).unwrap();let dest=dir.join("proxy");let receipt=luma_proxy::build(&src,&dest,480,&r).unwrap();assert_eq!(receipt,luma_proxy::verify(&src,&dest,&r).unwrap());assert!(luma_proxy::build(&src,&dest,480,&r).is_err());let mut bytes=fs::read(dest.join("proxy.mp4")).unwrap();bytes.push(0);fs::write(dest.join("proxy.mp4"),bytes).unwrap();assert!(luma_proxy::verify(&src,&dest,&r).is_err());println!("LUMA_PROXY_ACCEPTANCE {}",serde_json::to_string(&receipt).unwrap());}

#[test]#[ignore="requires FFmpeg and FFprobe"]
fn luma_proxy_session_preview(){
 use std::{net::{TcpListener,TcpStream},io::{Read,Write}};
 let dir=std::env::temp_dir().join(format!("luma-proxy-session-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();
 let src=dir.join("clip.mp4");r.ff(args(&["-f","lavfi","-i","testsrc2=size=960x540:rate=30:duration=1","-c:v","libx264","-pix_fmt","yuv420p","-threads","2","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv",src.to_str().unwrap()]),None,false).unwrap();
 let mut p=plan(&r,&[src.clone()],"","cine","",false).unwrap();p.profile="test".into();p.shots[0].frames=30;
 let v1=dir.join("v1.json");let v2=dir.join("v2.json");let j=dir.join("journal");save_new(&v1,&p).unwrap();migration::migrate(&v1,&v2).unwrap();let status=commands::init(&v2,&j).unwrap();
 let root=dir.join("proxies");fs::create_dir(&root).unwrap();let dest=root.join(hash(&src).unwrap());luma_proxy::build(&src,&dest,480,&r).unwrap();
 let listener=TcpListener::bind(("127.0.0.1",0)).unwrap();let addr=listener.local_addr().unwrap();let token="b".repeat(64);let secret=token.clone();let journal=j.clone();let worker=std::thread::spawn(move||luma_session::serve_proxies(listener,&journal,&secret,&root).unwrap());
 let request=|payload:serde_json::Value|{let mut s=TcpStream::connect(addr).unwrap();s.set_read_timeout(Some(std::time::Duration::from_secs(120))).unwrap();let body=serde_json::to_vec(&payload).unwrap();write!(s,"POST /rpc HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nX-Luma-Token: {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",body.len()).unwrap();s.write_all(&body).unwrap();let mut out=vec![];s.read_to_end(&mut out).unwrap();let pos=out.windows(4).position(|w|w==b"\r\n\r\n").unwrap()+4;(out.starts_with(b"HTTP/1.1 200"),out[pos..].to_vec())};
 let (ok,view)=request(json!({"method":"view"}));assert!(ok);assert_eq!(serde_json::from_slice::<serde_json::Value>(&view).unwrap()["preview_provider"],"verified_h264_proxy");
 let req=json!({"method":"preview_batch","revision":status.revision,"document_sha256":status.document_sha256,"start":10,"count":2});let (ok,bytes)=request(req.clone());assert!(ok,"{}",String::from_utf8_lossy(&bytes));assert_eq!(&bytes[..4],b"LMB1");
 let (_,warm)=request(req.clone());assert_eq!(&warm[32..],&bytes[32..]);let proxy=dest.join("proxy.mp4");let mut corrupt=fs::read(&proxy).unwrap();corrupt.push(0);fs::write(&proxy,corrupt).unwrap();assert!(!request(req).0);
 let (ok,proof)=request(json!({"method":"proof","revision":status.revision,"document_sha256":status.document_sha256,"frame":10}));assert!(ok,"{}",String::from_utf8_lossy(&proof));assert!(proof.starts_with(b"P6\n"));assert!(request(json!({"method":"close"})).0);worker.join().unwrap();
}

#[test]#[ignore="requires FFmpeg ebur128 reference"]
fn native_loudness_reference_parity(){
 let dir=std::env::temp_dir().join(format!("luma-loudness-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();
 for hz in [50.,997.,3000.]{
  let x:Vec<[f32;2]>=(0..192000).map(|i|{let a=if i<96000{0.1}else{0.0001};let v=(a*(2.*std::f64::consts::PI*hz*i as f64/48000.).sin())as f32;[v,v]}).collect();
  let path=dir.join(format!("tone-{hz}.raw"));let raw:Vec<u8>=x.iter().flat_map(|p|p.iter().flat_map(|v|v.to_le_bytes())).collect();fs::write(&path,raw).unwrap();
  let own=audio_loudness::measure(&x,&r).unwrap().integrated_lufs.unwrap();
  let (_,log)=r.run(&std::env::var("DOUNO_FFMPEG").unwrap_or_else(|_|"ffmpeg".into()),&args(&["-hide_banner","-nostdin","-f","f32le","-ar","48000","-ac","2","-i",path.to_str().unwrap(),"-af","ebur128","-f","null","-"]),None).unwrap();
  let reference:f64=log.lines().rev().find_map(|v|{let s=v.trim().strip_prefix("I:")?;s.split_whitespace().next()?.parse().ok()}).expect("FFmpeg integrated loudness summary");
  assert!((own-reference).abs()<=0.2,"hz={hz}, native={own}, ffmpeg={reference}");println!("NATIVE_LOUDNESS_PARITY hz={hz} native={own:.4} reference={reference:.2}");
 }
}

 // Exercise the real stdio process, not only the internal JSON dispatcher.
 struct McpProcess{child:std::process::Child,input:std::process::ChildStdin,output:std::io::BufReader<std::process::ChildStdout>,next:u64}
 impl Drop for McpProcess{fn drop(&mut self){let _=self.child.kill();let _=self.child.wait();}}
 impl McpProcess{
 fn start(journal:Option<&std::path::Path>,write:bool)->Self{use std::process::{Command,Stdio};let mut cmd=Command::new(env!("CARGO_BIN_EXE_douno-studio"));cmd.arg("mcp-stdio");if let Some(p)=journal{cmd.arg(p);}if write{cmd.arg("--allow-edits");}let mut child=cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap();let input=child.stdin.take().unwrap();let output=std::io::BufReader::new(child.stdout.take().unwrap());let mut p=Self{child,input,output,next:0};let v=p.rpc("initialize",json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"acceptance","version":"1"}}));assert_eq!(v["result"]["protocolVersion"],"2025-11-25");p.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));p}
 fn send(&mut self,v:serde_json::Value){use std::io::Write;writeln!(self.input,"{v}").unwrap();self.input.flush().unwrap();}
 fn rpc(&mut self,method:&str,params:serde_json::Value)->serde_json::Value{use std::io::BufRead;self.next+=1;let id=self.next;self.send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));let mut line=String::new();assert!(self.output.read_line(&mut line).unwrap()>0,"MCP closed stdout");let v:serde_json::Value=serde_json::from_str(&line).unwrap();assert_eq!(v["id"],id);v}
 fn tool(&mut self,name:&str,arguments:serde_json::Value)->(bool,serde_json::Value){let v=self.rpc("tools/call",json!({"name":name,"arguments":arguments}));let r=&v["result"];let text=r["content"][0]["text"].as_str().expect("tool content");if r["isError"]==true{(false,json!(text))}else{(true,serde_json::from_str(text).unwrap())}}
 fn tool_content(&mut self,name:&str,arguments:serde_json::Value)->serde_json::Value{let v=self.rpc("tools/call",json!({"name":name,"arguments":arguments}));v["result"]["content"].clone()}
 }
 #[test]fn mcp_stdio_real_session(){
 let mut p=McpProcess::start(None,false);let tools=p.rpc("tools/list",json!({}));assert_eq!(tools["result"]["tools"].as_array().unwrap().len(),4);
 let (ok,d)=p.tool("discover_compact",json!({}));assert!(ok);let digest=d["digest"].as_str().unwrap();assert_eq!(d["operations"].as_array().unwrap().len(),9);
 let packet=json!({"digest":digest,"calls":[[1,[97,98,99]],[3,["music",1,1,1]],[11,48000],[11,48000]],"select":[0,1,3]});
 let(ok,a)=p.tool("execute_compact",packet.clone());assert!(ok);assert_eq!(a["executed"],3);assert_eq!(a["reused"],1);
 let(ok,b)=p.tool("execute_compact",packet);assert!(ok);assert_eq!(b["executed"],0);assert_eq!(b["session_hits"],3);assert_eq!(a["selected"],b["selected"]);
 let(ok,c)=p.tool("negotiate_compact",json!({"digest":digest,"ids":[1,5]}));assert!(ok);assert_eq!(c["capabilities"][1][1],false);
 println!("MCP_STDIO_ACCEPTANCE {}",json!({"first_executed":a["executed"],"repeat_executed":b["executed"],"session_hits":b["session_hits"],"packet_bytes":a["metrics"]["packet_bytes"]}));
 }
 #[test]#[ignore="requires FFmpeg and ffprobe"]
 fn mcp_scoped_journal_roundtrip(){
 let dir=std::env::temp_dir().join(format!("bym-mcp-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();let clip=dir.join("source.mp4");
 r.ff(args(&["-f","lavfi","-i","color=c=red:s=160x90:r=30:d=2","-c:v","libx264","-threads","2","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv",clip.to_str().unwrap()]),None,false).unwrap();
 let mut p=plan(&r,&[clip],"","cine","",true).unwrap();p.assume_sdr=true;let original=dir.join("original.json");save_new(&original,&p).unwrap();let v2=dir.join("v2.json");migration::migrate(&original,&v2).unwrap();let j=dir.join("journal");commands::init(&v2,&j).unwrap();
 let request=json!({"expected_revision":0,"request_id":"mcp-add-track","change":{"action":"edit","ops":[{"op":"add_video_track","id":"MCP_V2"}]}});
 {let mut p=McpProcess::start(Some(&j),false);let (ok,s)=p.tool("project_status",json!({}));assert!(ok);assert_eq!(s["status"]["revision"],0);let(ok,preview)=p.tool("project_preview",request.clone());assert!(ok,"{preview}");assert_eq!(preview["applied"],false);assert!(!p.tool("project_commit",json!({"preview_token":preview["preview_token"]})).0);}
 assert_eq!(commands::status(&j).unwrap().revision,0);
 {let mut p=McpProcess::start(Some(&j),true);let(ok,preview)=p.tool("project_preview",request.clone());assert!(ok,"{preview}");assert_eq!(commands::status(&j).unwrap().revision,0);let token=preview["preview_token"].clone();let(ok,c)=p.tool("project_commit",json!({"preview_token":token}));assert!(ok,"{c}");assert_eq!(c["receipt"],preview["receipt"]);assert_eq!(c["applied"],true);assert!(!p.tool("project_commit",json!({"preview_token":token})).0);assert!(!p.tool("project_preview",request).0);}
 assert_eq!(commands::status(&j).unwrap().revision,1);
 // Contrato unificado + percepcion medida + departamentos ejecutables.
 {let mut p=McpProcess::start(Some(&j),true);
  let tools=p.rpc("tools/list",json!({}));assert_eq!(tools["result"]["tools"].as_array().unwrap().len(),11); // +project_ecap (barrera unificacion)
  let (ok,cat)=p.tool("project_catalog",json!({}));assert!(ok,"{cat}");
  assert_eq!(cat["digest"],json!(douno_core::mcp_contract::digest()));
  assert!(cat["ops"].as_array().unwrap().iter().any(|o|o[0]==json!("au.mix")&&o[5]==json!("set_mix")));
  let (ok,st)=p.tool("project_status",json!({}));assert!(ok);
  assert_eq!(st["contrato"],cat["digest"]);
  assert!(st["tracks"].as_array().unwrap().iter().flat_map(|t|t["items"].as_array().unwrap()).any(|i|i[4].as_str().is_some_and(|sha|sha.len()==64)),"source_sha256 en status: {st}");
  // Percepcion lv3: pixeles reales del proof (clip rojo sintetico).
  let (ok,perc)=p.tool("project_perception",json!({"lv":3,"at":0}));assert!(ok,"{perc}");
  assert!(perc["frames"].is_array(),"sin frames medidos: {perc}");let mean=&perc["frames"][0]["mean_rgb"];assert!(mean[0].as_f64().unwrap()>0.5&&mean[2].as_f64().unwrap()<0.2,"rojo medido: {perc}");
  assert!(perc["frames"][0]["scopes"]["r"].is_array());
  // Entrega efectiva: content block image PNG real tras el texto.
  let content=p.tool_content("project_perception",json!({"lv":3,"at":0}));
  assert!(content.as_array().unwrap().len()>=2,"sin bloque image: {content}");
  assert_eq!(content[1]["type"],json!("image"));assert_eq!(content[1]["mimeType"],json!("image/png"));
  assert!(content[1]["data"].as_str().unwrap().starts_with("iVBOR"),"PNG base64 real");
  assert!(!content[0]["text"].as_str().unwrap().contains("\"_media\":"),"sin duplicar base64 en texto");
  let texto:serde_json::Value=serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
  assert!(texto["media"]["usados_b"].as_u64().unwrap()<=texto["media"]["presupuesto_b"].as_u64().unwrap());
  assert!(texto["media"]["tokens_est"].as_u64().unwrap()>0);
  // Fragmento lv5: secuencia de frames entregada (audio segun pista).
  let content5=p.tool_content("project_perception",json!({"lv":5,"frag_s":1}));
  assert!(content5.as_array().unwrap().iter().any(|b|b["type"]==json!("image")),"fragmento sin frames: {content5}");
  // lv5 sin cues: abstencion nombrada.
  let (ok,perc5)=p.tool("project_perception",json!({"lv":5}));assert!(ok);
  assert!(perc5["abs"].as_array().unwrap().iter().any(|a|a.as_str().unwrap_or("").contains("transcripcion")),"{perc5}");
  // Departamento subtitulos+audio ejecutables autorizados, 1 rev.
  let dept=json!({"expected_revision":1,"request_id":"mcp-dept","change":{"action":"edit","ops":[
    {"op":"set_subtitle_cues","cues":{"version":1,"shift":0,"cues":[{"start":0,"end":30,"text":"Hola"}]}},
    {"op":"set_mix","mezcla":{"master_gain":0.5,"raw_dialogue":false,"dsp":{},"dialogue_bus_gain":1.0,"expected_revision":null,"expected_document_sha256":null}}]}});
  let (ok,preview)=p.tool("project_preview",dept);assert!(ok,"{preview}");
  let token=preview["preview_token"].clone();
  let (ok,c)=p.tool("project_commit",json!({"preview_token":token}));assert!(ok,"{c}");
  let (ok,perc5)=p.tool("project_perception",json!({"lv":5}));assert!(ok);
  assert_eq!(perc5["transcripcion"]["cues"][0][2],json!("Hola"),"{perc5}");
  // Undo solo, restaura cues/mezcla.
  let undo=json!({"expected_revision":2,"request_id":"mcp-undo","change":{"action":"undo"}});
  let (ok,preview)=p.tool("project_preview",undo);assert!(ok,"{preview}");
  let token=preview["preview_token"].clone();
  let (ok,c)=p.tool("project_commit",json!({"preview_token":token}));assert!(ok,"{c}");
  let (ok,perc5)=p.tool("project_perception",json!({"lv":5}));assert!(ok);
  assert!(perc5.get("transcripcion").is_none(),"{perc5}");
 }
 println!("MCP_JOURNAL_ACCEPTANCE {}",json!({"readonly_no_mutation":true,"opt_in_commit":true,"stale_rejected":true,"receipt_equivalent":true,"contrato_unificado":true,"percepcion_pixeles":true,"dept_subs_audio":true,"undo_exacto":true}));
 }

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn aesthetic_montage_roundtrip(){
 let dir=std::env::temp_dir().join(format!("bym-aesthetic-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();
 let reference=dir.join("reference.mp4");let black=dir.join("black.mp4");let white=dir.join("white.mp4");
 r.ff(args(&["-f","lavfi","-i","color=black:s=160x90:r=30:d=1","-f","lavfi","-i","color=white:s=160x90:r=30:d=1","-filter_complex","[0:v][1:v]concat=n=2:v=1:a=0","-c:v","libx264","-threads","1","-pix_fmt","yuv420p",reference.to_str().unwrap()]),None,false).unwrap();
 for (color,path) in [("black",&black),("white",&white)]{r.ff(args(&["-f","lavfi","-i",&format!("color={color}:s=160x90:r=30:d=1"),"-c:v","libx264","-threads","1","-pix_fmt","yuv420p",path.to_str().unwrap()]),None,false).unwrap();}
 let (p,report)=aesthetic::plan(&r,&reference,&[white.clone(),black.clone()],"","music_video").unwrap();
 assert_eq!(validate(&p).unwrap(),60);assert_eq!(p.shots.len(),2);assert_eq!(p.shots[0].sha256,hash(&black).unwrap());assert_eq!(p.shots[1].sha256,hash(&white).unwrap());assert_eq!(report["reference"]["cut_frames"],json!([0,30,60]));
 let black_frame=aesthetic::composition_frame(&r,&reference,0).unwrap();let white_frame=aesthetic::composition_frame(&r,&reference,30).unwrap();
 assert_eq!(black_frame["grid"],json!([192,108]));assert_eq!(black_frame["analysis"]["regions"],json!([]));assert_eq!(white_frame["analysis"]["regions"],json!([]));
 assert!(white_frame["analysis"]["descriptor"]["luma_mean"].as_f64().unwrap()-black_frame["analysis"]["descriptor"]["luma_mean"].as_f64().unwrap()>0.8);
 assert!(aesthetic::composition_frame(&r,&reference,60).is_err());assert!(report["matches"][1]["boundary_continuity"].is_object());
 println!("COMPOSITION_2D_ACCEPTANCE {}",json!({"frame_grid":black_frame["grid"],"flat_regions_rejected":true,"reference_boundary":report["matches"][1]["boundary_continuity"],"out_of_range_rejected":true}));

 let (q,again)=aesthetic::plan(&r,&reference,&[white,black.clone()],"","music_video").unwrap();assert_eq!(p,q);assert_eq!(report,again);
 assert!(aesthetic::plan(&r,&reference,&[black],"","music_video").is_err());
 println!("AESTHETIC_MONTAGE_ACCEPTANCE {}",report);
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn dynamic_montage_native_freeze(){
 let dir=std::env::temp_dir().join(format!("bym-dynamic-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();
 let reference=dir.join("reference.mp4");let candidate=dir.join("candidate.mp4");
 for (source,path) in [("color=black:s=160x90:r=30:d=2",&reference),("testsrc2=s=160x90:r=30:d=2",&candidate)]{r.ff(args(&["-f","lavfi","-i",source,"-c:v","libx264","-threads","1","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv",path.to_str().unwrap()]),None,false).unwrap();}
 let cfg:aesthetic::DynamicConfig=serde_json::from_value(json!({"delivery":"youtube","intensity":0.8,"overrides":[{"shot":0,"frame":30,"action":"freeze"}]})).unwrap();
 let out=dir.join("package");let report=aesthetic::dynamic(&r,&reference,&[candidate],"","music_video",&cfg,&out).unwrap();assert_eq!(report["dynamic_actions"][0]["local_frame"],30);assert_eq!(report["frames"],60);
 let mut p=load(&out.join("project.json")).unwrap();p.profile="test".into();p.assume_sdr=true;assert_eq!(p.video_backend,VideoBackend::Native);assert_eq!(validate(&p).unwrap(),60);
 let a=dir.join("a.ppm");let b=dir.join("b.ppm");connector::proof(&p,0,29,160,&a).unwrap();connector::proof(&p,0,31,160,&b).unwrap();assert_eq!(hash(&a).unwrap(),hash(&b).unwrap());
 let v=dir.join("outside.ppm");connector::proof(&p,0,45,160,&v).unwrap();assert_ne!(hash(&a).unwrap(),hash(&v).unwrap());
 println!("DYNAMIC_MONTAGE_ACCEPTANCE {}",json!({"frozen_pixels_equal":true,"outside_differs":true,"duration_preserved":true,"report":report["dynamic_actions"]}));
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn object_tracking_native_roundtrip(){
 let dir=std::env::temp_dir().join(format!("bym-object-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();
 let (w,h)=(160usize,96usize);let raw=dir.join("rgb.raw");let src=dir.join("object.mp4");let mut data=vec![];let mut expected=vec![];
 for f in 0..30{let x=30+f;let y=32;let mut b=vec![24u8;w*h*3];for yy in y..y+24{for xx in x..x+24{let i=(yy*w+xx)*3;b[i..i+3].copy_from_slice(&[220,if xx-x<12{30}else{100},40]);}}data.extend(b);expected.push([x as f32/w as f32,y as f32/h as f32,24./w as f32,24./h as f32]);}
 fs::write(&raw,data).unwrap();
 r.ff(args(&["-f","rawvideo","-pixel_format","rgb24","-video_size","160x96","-framerate","30","-i",raw.to_str().unwrap(),"-c:v","libx264","-crf","10","-threads","1","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv",src.to_str().unwrap()]),None,false).unwrap();
 let mut p=plan(&r,&[src],"","cine","",false).unwrap();p.video_backend=VideoBackend::Native;p.assume_sdr=true;p.profile="test".into();let original=dir.join("original.json");save_new(&original,&p).unwrap();let before=hash(&original).unwrap();
 let out=dir.join("tracked");let start=std::time::Instant::now();let report=connector::object_track(&p,0,expected[0],&out,true,&r).unwrap();let elapsed=start.elapsed().as_secs_f64()*1000.;
 let track=&report["tracking"];let observations=track["observations"].as_array().unwrap();assert_eq!(observations.len(),30);assert_eq!(track["lost"],0);assert_eq!(report["applied"],true);
 let mut ious=vec![];for (row,b) in observations.iter().zip(expected){let a:Vec<f32>=row["bbox"].as_array().unwrap().iter().map(|v|v.as_f64().unwrap()as f32).collect();let i=((a[0]+a[2]).min(b[0]+b[2])-a[0].max(b[0])).max(0.)*((a[1]+a[3]).min(b[1]+b[3])-a[1].max(b[1])).max(0.);ious.push(i/(a[2]*a[3]+b[2]*b[3]-i));}
 let mean=ious.iter().sum::<f32>()/ious.len()as f32;assert!(mean>=0.70,"Mean IoU {mean}");let q=load(&out.join("project.json")).unwrap();assert_eq!(validate(&q).unwrap(),30);assert_eq!(hash(&original).unwrap(),before);let proof=dir.join("tracked.ppm");connector::proof(&q,0,20,160,&proof).unwrap();assert!(proof.exists());
 println!("OBJECT_TRACK_ACCEPTANCE {}",json!({"frames":30,"mean_iou":mean,"elapsed_ms":elapsed,"observations_per_second":30000./elapsed,"lost":track["lost"],"updates":track["updates"],"decoder_opens":track["decoder_opens"],"native_reframe":true,"original_unchanged":true}));
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn manual_mask_layers_native_pixels(){
 let dir=std::env::temp_dir().join(format!("bym-manual-mask-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();
 let raw=dir.join("rgb.raw");let src=dir.join("source.mp4");let(w,h)=(160usize,90usize);let mut data=vec![];
 for f in 0..12{let mut frame=vec![24;w*h*3];for y in 28..52{for x in 32..56{let z=((x*67+y*103+x*y*29)%131)as u8;let k=(y*w+x+f)*3;frame[k..k+3].copy_from_slice(&[230,20+z,16]);}}data.extend(frame)}
 fs::write(&raw,&data).unwrap();r.ff(args(&["-f","rawvideo","-pixel_format","rgb24","-video_size","160x90","-framerate","30","-i",raw.to_str().unwrap(),"-c:v","libx264","-crf","8","-threads","1","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv",src.to_str().unwrap()]),None,false).unwrap();
 let mut p=plan(&r,&[src],"","cine","",false).unwrap();p.video_backend=VideoBackend::Native;p.assume_sdr=true;p.profile="test".into();p.shots[0].frames=12;p.shots[0].title.clear();p.shots[0].template="none".into();
 let original=dir.join("original.json");save_new(&original,&p).unwrap();let original_hash=hash(&original).unwrap();
 let poly=json!([[0.2,28./90.],[0.35,28./90.],[0.35,52./90.],[0.2,52./90.]]);
 let cfg:connector::MaskPackage=serde_json::from_value(json!({"layers":[{"track":{"keys":[{"frame":0,"points":[[44.5/160.,40.5/90.]],"polygon":poly}],"feather":0.0},"scale":1.5,"offset":[0.35,0.0],"rotation_deg":0.0,"opacity":1.0}]})).unwrap();
 let out=dir.join("package");let report=connector::mask_layers(&p,0,&cfg,&out,&r).unwrap();assert_eq!(report["applied"],true,"{report}");assert!(report["composition_change"]["difference"]["total"].as_f64().unwrap()>0.);assert!(out.join("before.ppm").is_file()&&out.join("after.ppm").is_file());
 let keys=report["tracking"][0]["tracking"]["points"].as_array().unwrap();assert_eq!(keys.len(),12);let end=keys[11]["points"][0][0].as_f64().unwrap();assert!((end-55.5/160.).abs()<2./160.,"{end}");
 let q=load(&out.join("project.json")).unwrap();assert_eq!(validate(&q).unwrap(),12);assert_eq!(hash(&original).unwrap(),original_hash);
 let before=dir.join("before.ppm");let after=dir.join("after.ppm");connector::proof(&p,0,0,160,&before).unwrap();connector::proof(&q,0,0,160,&after).unwrap();
 let a=fs::read(before).unwrap();let b=fs::read(after).unwrap();let pixels=|v:&[u8]|v.iter().enumerate().filter(|(_,x)|**x==b'\n').nth(2).unwrap().0+1;
 let aa=pixels(&a);let bb=pixels(&b);let pixel=|v:&[u8],base:usize,x:usize,y:usize|{let i=base+(y*w+x)*3;[v[i],v[i+1],v[i+2]]};
 assert_eq!(pixel(&a,aa,44,40),pixel(&b,bb,44,40),"base object must remain unchanged");
 assert_eq!(pixel(&a,aa,145,10),pixel(&b,bb,145,10),"outside overlay must remain unchanged");
 let prior=pixel(&a,aa,100,40);let overlay=pixel(&b,bb,100,40);assert!(overlay[0]>prior[0].saturating_add(80),"overlay {overlay:?}, base {prior:?}");
 let mut locked=p.clone();locked.shots[0].locked=true;assert!(connector::mask_layers(&locked,0,&cfg,&dir.join("locked"),&r).is_err());
 // An actual missing object must leave a gap even when a later keyframe restores identity.
 let missing=dir.join("missing.mp4");data[5*w*h*3..6*w*h*3].fill(24);fs::write(&raw,&data).unwrap();
 r.ff(args(&["-f","rawvideo","-pixel_format","rgb24","-video_size","160x90","-framerate","30","-i",raw.to_str().unwrap(),"-c:v","libx264","-crf","8","-threads","1","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv",missing.to_str().unwrap()]),None,false).unwrap();
 let mut gap=plan(&r,&[missing],"","cine","",false).unwrap();gap.video_backend=VideoBackend::Native;gap.assume_sdr=true;gap.profile="test".into();gap.shots[0].frames=12;gap.shots[0].title.clear();gap.shots[0].template="none".into();
 let mut corrected=cfg.clone();let tr=corrected.layers[0].track.as_mut().unwrap();let mut k=tr.keys[0].clone();k.frame=8;for p in k.points.iter_mut().chain(k.polygon.iter_mut()){p[0]+=8./160.;}tr.keys.push(k);
 let rejected=dir.join("gap-review");let diagnostic=connector::mask_layers(&gap,0,&corrected,&rejected,&r).unwrap();
 assert_eq!(diagnostic["applied"],false);assert!(!rejected.join("project.json").exists());let tracked=&diagnostic["tracking"][0]["tracking"];assert_eq!(tracked["stopped_at"],5);assert_eq!(tracked["evidence"][5]["state"],"unresolved");assert_eq!(tracked["evidence"][8]["state"],"manual");assert!(tracked["points"].as_array().unwrap().iter().any(|p|p["frame"]==11));assert_eq!(tracked["roto"]["keys"].as_array().unwrap().len(),5);
 println!("MANUAL_RECOVERY_ACCEPTANCE {}",json!({"occluded_frame":5,"correction_frame":8,"later_observations_retained":true,"gap_publication_refused":true}));
 println!("MANUAL_MASK_ACCEPTANCE {}",json!({"frames":12,"point_final_x":end,"base_pixel_unchanged":true,"outside_pixel_unchanged":true,"overlay_pixel":overlay,"original_unchanged":true,"locked_rejected":true}));
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn timeline_tracking_mask_roundtrip(){
 use std::io::Cursor;
 use sha2::{Sha256,Digest};
 let dir=std::env::temp_dir().join(format!("pr015-track-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();
 let src=dir.join("red.mp4");r.ff(args(&["-f","lavfi","-i","color=c=red:s=192x108:r=30:d=1","-c:v","libx264","-threads","2","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv",src.to_str().unwrap()]),None,false).unwrap();
 let mut p=plan(&r,&[src],"","cine","",false).unwrap();p.profile="test".into();p.assume_sdr=true;p.shots[0].frames=3;p.normalize=false;
 let item=format!("v:{}",p.shots[0].id);let v1=dir.join("v1.json");let v2=dir.join("v2.json");let j=dir.join("journal");save_new(&v1,&p).unwrap();migration::migrate(&v1,&v2).unwrap();commands::init(&v2,&j).unwrap();
 let xml=dir.join("cuts.xml");let xr=timeline_interchange::export(&j,&xml).unwrap();assert_eq!(xr["clips"],1);assert!(fs::read_to_string(xml).unwrap().contains("<out>3</out>"));
 let bundle=dir.join("bundle");timeline_tracking::source(&j,&item,&bundle,&r).unwrap();let m:serde_json::Value=serde_json::from_slice(&fs::read(bundle.join("manifest.json")).unwrap()).unwrap();let w=m["width"].as_u64().unwrap()as usize;let h=m["height"].as_u64().unwrap()as usize;
 let hashes=m["raster_sha256"].as_array().unwrap();assert!(hashes.windows(2).all(|z|z[0]==z[1]));
 let frames:Vec<_>=(0..3).map(|i|json!({"frame":i,"pixel_sha256":hashes[i],"proposals":[]})).collect();
 let rows:Vec<_>=(0..3).map(|i|json!({"frame":i,"detections":[{"bbox":[0.,0.,0.5,1.],"class_id":0,"confidence":0.99}]})).collect();
 let req:douno_linear_render::tracking_adaptive_masks::Request=serde_json::from_value(json!({"tracking":{"source_sha256":m["source_sha256"],"frames":rows},"width":w,"height":h,"frames":frames,"exact_reuse":true,"exact_hold":true,"association":"partition_parallel"})).unwrap();
 let mut mask=vec![0u8;w*h];for y in 0..h{mask[y*w..y*w+w/2].fill(1);}
 let mut replies=serde_json::to_vec(&json!({"frame":0,"masks":[{"detection_index":0,"mask_sha256":format!("{:x}",Sha256::digest(&mask))}]})).unwrap();replies.push(b'\n');replies.extend_from_slice(&mask);
 let mut prompts=vec![];let rep=douno_linear_render::tracking_adaptive_masks::run(&req,Cursor::new(fs::read(bundle.join("frames.rgb")).unwrap()),Cursor::new(replies),&mut prompts).unwrap();assert_eq!(rep.audit.provider_calls,1);assert_eq!(rep.audit.propagated,2);
 let track=rep.frames[0].items[0].id;let report=dir.join("report.json");save_new(&report,&rep).unwrap();
 let request=dir.join("edit.json");timeline_tracking::request(&j,&item,track,&report,&request,&r).unwrap();
 let review=dir.join("composition-review.json");let mask_sha=format!("{:x}",Sha256::digest(&mask));let report_sha=format!("{:x}",Sha256::digest(fs::read(&report).unwrap()));let manifest_sha=format!("{:x}",Sha256::digest(fs::read(bundle.join("manifest.json")).unwrap()));
 let focus_rows:Vec<_>=(0..3).map(|i|json!({"frame":i,"raster_sha256":hashes[i],"primary_observed":true,"focus_rank":{"state":"explicit_identity_review","primary":{"track_id":track,"mask_sha256":mask_sha}}})).collect();
 let mut rv=json!({"applied":false,"manifest_sha256":manifest_sha,"mask_report_sha256":report_sha,"source_sha256":m["source_sha256"],"association":"partition_parallel","grid":[w,h],"intent":{"roles":[{"id":track,"role":"primary","protect":true}]},"frames":focus_rows});
 let bad_review=dir.join("composition-bad.json");rv["frames"][1]["focus_rank"]["primary"]["mask_sha256"]=json!("0".repeat(64));save_new(&bad_review,&rv).unwrap();assert!(timeline_tracking::request_composition(&j,&bundle,&bad_review,&report,"primary","-","-",&dir.join("bad-composition-edit.json"),&r).is_err());
 rv["frames"][1]["focus_rank"]["primary"]["mask_sha256"]=json!(mask_sha);save_new(&review,&rv).unwrap();
 let composed=dir.join("composition-edit.json");let receipt=timeline_tracking::request_composition(&j,&bundle,&review,&report,"primary","-","-",&composed,&r).unwrap();assert_eq!(receipt["applied"],false);
 assert_eq!(fs::read(&request).unwrap(),fs::read(&composed).unwrap());
 commands::commit(&j,commands::read_request(&composed).unwrap()).unwrap();
 assert!(timeline_tracking::request_composition(&j,&bundle,&review,&report,"primary","-","-",&dir.join("stale-composition-edit.json"),&r).is_err());
 println!("PR017_COMPOSITION_EDITOR_ACCEPTANCE frames=3 request_parity=true mask_tamper_rejected=true stale_revision_rejected=true");
 assert!(timeline_interchange::export(&j,&dir.join("effect-loss.xml")).is_err());
 let proof=dir.join("tracked.ppm");let receipt=sequence::proof(&j,2,320,&proof,&r).unwrap();assert_eq!(receipt["revision"],1);let bytes=fs::read(&proof).unwrap();let data=bytes.splitn(4,|&x|x==b'\n').nth(3).unwrap();assert_eq!(data.len(),320*180*3);assert!(data[(90*320+70)*3]>180);assert!(data[(90*320+250)*3]<10);
 let scopes=timeline_scopes::read(&j,2,&dir.join("scopes.json"),&r).unwrap();assert_eq!(scopes["revision"],1);assert!(scopes["channels"]["r"]["max"].as_f64().unwrap()>70.);
 let out=dir.join("tracked.mp4");let result=sequence::render(&j,&out,&dir.join("cache"),&r,128).unwrap();assert_eq!(result["frames"],3);assert_eq!(result["samples_per_channel"],4800);
 let mut bad=serde_json::to_value(&rep).unwrap();bad["raster_sha256"][1]=json!("0".repeat(64));let wrong=dir.join("wrong.json");save_new(&wrong,&bad).unwrap();assert!(timeline_tracking::request(&j,&item,track,&wrong,&dir.join("bad-edit.json"),&r).is_err());
 // Explicit reviewed fractional-alpha fixture. This tests transport and
 // compositor, not neural or solver correctness (the source is uniform red).
 let mut av=serde_json::to_value(&rep).unwrap();let mut a:Vec<u16>=mask.iter().map(|&v|u16::from(v)*65535).collect();
 for y in 0..h{a[y*w+w/2-1]=32768;}
 let raw:Vec<u8>=a.iter().flat_map(|v|v.to_le_bytes()).collect();
 let receipts:Vec<_>=(0..3).map(|i|json!({"frame":i,"id":track,"binary_sha256":format!("{:x}",Sha256::digest(&mask)),"alpha_sha256":format!("{:x}",Sha256::digest(&raw)),"alpha16":a,"unknown_count":2*h,"residual":0.0})).collect();
 av["quality"]=json!({"alpha":receipts});let alpha_report=dir.join("alpha-report.json");save_new(&alpha_report,&av).unwrap();
 let mut bad_alpha=av.clone();bad_alpha["quality"]["alpha"][1]["alpha_sha256"]=json!("0".repeat(64));let bad_path=dir.join("alpha-bad.json");save_new(&bad_path,&bad_alpha).unwrap();assert!(timeline_tracking::request_alpha(&j,&item,track,&bad_path,&dir.join("bad-alpha-edit.json"),&r).is_err());
 let alpha_request=dir.join("alpha-edit.json");let ar=timeline_tracking::request_alpha(&j,&item,track,&alpha_report,&alpha_request,&r).unwrap();assert_eq!(ar["alpha_mode"],true);
 let edit=commands::read_request(&alpha_request).unwrap();commands::commit(&j,edit).unwrap();
 let ap=dir.join("alpha.ppm");let receipt=sequence::proof(&j,2,320,&ap,&r).unwrap();assert_eq!(receipt["revision"],2);
 let bytes=fs::read(&ap).unwrap();let data=bytes.splitn(4,|&x|x==b'\n').nth(3).unwrap();
 assert!(data[(90*320+70)*3]>180);assert!(data[(90*320+250)*3]<10);
 assert!((155..160).any(|x|{let n=data[(90*320+x)*3];n>25&&n<220}),"fractional boundary not visible");
 let out_alpha=dir.join("tracked-alpha.mp4");let res=sequence::render(&j,&out_alpha,&dir.join("cache"),&r,128).unwrap();assert_eq!(res["frames"],3);
 println!("PR015_ALPHA_EDITOR_ACCEPTANCE frames=3 alpha16=true hash_rejection=true fractional_boundary=true export=true");
 // Independent synthetic depth on the actual decoded source; both masks
 // are explicit fixture identities, not model predictions.
 let mut masks=serde_json::to_value(&rep).unwrap();let far=track+1;
 let far_runs:Vec<_>=(0..h).map(|y|[y*w+w/2,w-w/2]).collect();
 for i in 0..3{
 let mut other=masks["frames"][i]["items"][0].clone();other["id"]=json!(far);other["measured_index"]=json!(1);other["mask_runs"]=json!(far_runs);other["bbox"]=json!([0.5,0.,0.5,1.]);masks["frames"][i]["items"].as_array_mut().unwrap().push(other);
 let mut o=masks["measured"][i]["observations"][0].clone();o["id"]=json!(far);o["detection_index"]=json!(1);o["bbox"]=json!([0.5,0.,0.5,1.]);masks["measured"][i]["observations"].as_array_mut().unwrap().push(o);
 }
 let depth_bytes:Vec<u8>=mask.iter().flat_map(|&v|(if v==1{0.9f32}else{0.2f32}).to_le_bytes()).collect();
 let maps:Vec<_>=(0..3).map(|i|json!({"frame":i,"raster_sha256":hashes[i],"map_sha256":format!("{:x}",Sha256::digest(&depth_bytes)),"continuity":{"state":if i==0{"reset"}else{"exact"},"shift":if i==0{None}else{Some([0.,0.])},"points":0}})).collect();
 let q:douno_linear_render::spatial_depth::Request=serde_json::from_value(json!({"mask_report":masks,"maps":maps,"provider":"synthetic","model_sha256":"a".repeat(64),"temporal":true})).unwrap();
 let depth=douno_linear_render::spatial_depth::run(&q,Cursor::new(depth_bytes.repeat(3))).unwrap();assert_eq!(depth.audit.ordered,3);assert_eq!(depth.audit.temporal_confirmed,2);
 let dp=dir.join("depth.json");let mp=dir.join("depth-masks.json");save_new(&dp,&depth).unwrap();save_new(&mp,&masks).unwrap();
 let bad_depth=dir.join("bad-depth-order.json");assert!(timeline_tracking::request_depth(&j,&item,far,track,&mp,&dp,&bad_depth,&r).is_err());
 let dr=dir.join("depth-edit.json");let receipt=timeline_tracking::request_depth(&j,&item,track,far,&mp,&dp,&dr,&r).unwrap();assert_eq!(receipt["depth_mode"],true);commands::commit(&j,commands::read_request(&dr).unwrap()).unwrap();
 let depth_proof=dir.join("depth.ppm");sequence::proof(&j,2,320,&depth_proof,&r).unwrap();let bytes=fs::read(depth_proof).unwrap();let data=bytes.splitn(4,|&x|x==b'\n').nth(3).unwrap();assert!(data[(90*320+70)*3]>180);assert!(data[(90*320+250)*3]<10);
 println!("PR016_DEPTH_EDITOR_ACCEPTANCE frames=3 ordered=3 temporal=2 reversed_order_rejected=true synthetic_fixture=true");
 println!("PR015_TRACKING_EDITOR_ACCEPTANCE frames=3 association=partition_parallel provider_calls=1 propagated=2 export_frames=3 samples=4800 source_mismatch_rejected=true scopes=true");
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn timeline_projective_roundtrip(){
 use douno_studio::commands::{Action,Edit,Request};
 let dir=std::env::temp_dir().join(format!("pr016-projective-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();
 let red=dir.join("red.mp4");let blue=dir.join("blue.mp4");
 for(path,color)in [(&red,"red"),(&blue,"blue")]{r.ff(args(&["-f","lavfi","-i",&format!("color=c={color}:s=192x108:r=30:d=1"),"-c:v","libx264","-threads","1","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv",path.to_str().unwrap()]),None,false).unwrap();}
 let mut p=plan(&r,&[red,blue],"","cine","",false).unwrap();p.profile="test".into();p.assume_sdr=true;p.normalize=false;
 for s in &mut p.shots{s.start=0;s.frames=3;s.title.clear();s.template="none".into();}
 let reference=format!("v:{}",p.shots[0].id);let overlay=format!("v:{}",p.shots[1].id);
 let v1=dir.join("v1.json");let v2=dir.join("v2.json");let j=dir.join("journal");save_new(&v1,&p).unwrap();migration::migrate(&v1,&v2).unwrap();commands::init(&v2,&j).unwrap();
 commands::commit(&j,Request{expected_revision:0,request_id:"overlay-pair".into(),change:Action::Edit{ops:vec![Edit::AddVideoTrack{id:"V2".into()},Edit::MoveVideo{id:overlay.clone(),track:"V2".into(),start_frame:0}]}}).unwrap();
 // The imported sequence is six frames long. After overlaying the two
 // clips, fill the original trailing interval with verified reference media,
 // then split it so the paired reference has exactly three local frames.
 commands::commit(&j,Request{expected_revision:1,request_id:"cover-tail".into(),change:Action::Edit{ops:vec![Edit::TrimVideo{id:reference.clone(),start_frame:0,end_frame:6}]}}).unwrap();
 commands::commit(&j,Request{expected_revision:2,request_id:"split-reference".into(),change:Action::Edit{ops:vec![Edit::SplitVideo{id:reference.clone(),at_frame:3,new_id:"reference-tail".into()}]}}).unwrap();
 let bundle=dir.join("bundle");timeline_tracking::source(&j,&reference,&bundle,&r).unwrap();let m:serde_json::Value=serde_json::from_slice(&fs::read(bundle.join("manifest.json")).unwrap()).unwrap();
 let w=m["width"].as_u64().unwrap()as f64;let h=m["height"].as_u64().unwrap()as f64;
 let q=[[w*0.25,h*0.25],[w*0.75,h*0.25],[w*0.65,h*0.75],[w*0.35,h*0.75]];
 let rows:Vec<_>=(0..3).map(|i|json!({"frame":i,"raster_sha256":m["raster_sha256"][i],"state":if i==0{"explicit_anchor"}else{"exact_reuse"},"polygon_px":q})).collect();
 let mut report=json!({"source_sha256":m["source_sha256"],"association":"partition_parallel","track":1,"anchor_frame":0,"frames":rows,"applied":false});
 let bad=dir.join("bad.json");report["frames"][1]["raster_sha256"]=json!("0".repeat(64));save_new(&bad,&report).unwrap();assert!(timeline_tracking::request_projective(&j,&reference,&overlay,1,&bad,&dir.join("bad-edit.json"),&r).is_err());
 report["frames"][1]["raster_sha256"]=m["raster_sha256"][1].clone();let good=dir.join("good.json");save_new(&good,&report).unwrap();
 let req=dir.join("edit.json");timeline_tracking::request_projective(&j,&reference,&overlay,1,&good,&req,&r).unwrap();commands::commit(&j,commands::read_request(&req).unwrap()).unwrap();
 let proof=dir.join("proof.ppm");let receipt=sequence::proof(&j,1,320,&proof,&r).unwrap();assert_eq!(receipt["revision"],4);
 let data=fs::read(&proof).unwrap();let data=data.splitn(4,|&b|b==b'\n').nth(3).unwrap();
 let px=|x:usize,y:usize|[data[(y*320+x)*3],data[(y*320+x)*3+1],data[(y*320+x)*3+2]];
 let a=px(160,90);let b=px(30,90);assert!(a[2]>180&&a[0]<35,"{a:?}");assert!(b[0]>180&&b[2]<35,"{b:?}");
 assert!(commands::preview(&j,&Request{expected_revision:4,request_id:"desync".into(),change:Action::Edit{ops:vec![Edit::MoveVideo{id:overlay.clone(),track:"V2".into(),start_frame:1}]}}).is_err());
 assert!(timeline_interchange::export(&j,&dir.join("unsupported.xml")).is_err());
 let out=dir.join("projected.mp4");let res=sequence::render(&j,&out,&dir.join("cache"),&r,128).unwrap();assert_eq!(res["frames"],6);
 println!("PR016_PROJECTIVE_EDITOR_ACCEPTANCE {}",json!({"overlay_pixel":a,"background_pixel":b,"source_tamper_rejected":true,"desync_rejected":true,"export_frames":res["frames"],"synthetic_fixture":true}));
}


#[test]#[ignore="requires FFmpeg and ffprobe; real Color Studio transaction"]
fn color_studio_visual_roundtrip(){
 use std::{net::{TcpListener,TcpStream},io::{Read,Write}};
 let dir=std::env::temp_dir().join(format!("color-c1-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));fs::create_dir(&dir).unwrap();let _cleanup=Clean(dir.clone());let r=Runner::default();
 let src=dir.join("source.mp4");r.ff(args(&["-f","lavfi","-i","testsrc2=size=160x90:rate=30","-frames:v","6","-c:v","libx264","-pix_fmt","yuv420p","-threads","2","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv",src.to_str().unwrap()]),None,false).unwrap();
 let mut p=plan(&r,&[src],"","cine","",false).unwrap();p.profile="test".into();p.shots[0].frames=6;p.assume_sdr=true;p.normalize=false;
 let v1=dir.join("v1.json");let v2=dir.join("v2.json");let j=dir.join("journal");save_new(&v1,&p).unwrap();migration::migrate(&v1,&v2).unwrap();let status=commands::init(&v2,&j).unwrap();
 let listener=TcpListener::bind(("127.0.0.1",0)).unwrap();let addr=listener.local_addr().unwrap();let token="c".repeat(64);let secret=token.clone();let journal=j.clone();let worker=std::thread::spawn(move||luma_session::serve(listener,&journal,&secret).unwrap());
 let rpc=|payload:serde_json::Value|{let mut s=TcpStream::connect(addr).unwrap();s.set_read_timeout(Some(std::time::Duration::from_secs(120))).unwrap();let route=if matches!(payload["method"].as_str(),Some("spatial_select"|"spatial_import"|"spatial_import_track")){"/spatial-rpc"}else{"/rpc"};let body=serde_json::to_vec(&payload).unwrap();write!(s,"POST {route} HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nX-Luma-Token: {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",body.len()).unwrap();s.write_all(&body).unwrap();let mut out=vec![];s.read_to_end(&mut out).unwrap();let pos=out.windows(4).position(|w|w==b"\r\n\r\n").unwrap()+4;assert!(out.starts_with(b"HTTP/1.1 200"),"{}",String::from_utf8_lossy(&out[pos..]));out[pos..].to_vec()};
 let value=|payload|serde_json::from_slice::<serde_json::Value>(&rpc(payload)).unwrap();
 let view=value(json!({"method":"view"}));let item=view["tracks"].as_array().unwrap().iter().find(|t|t["role"]=="video").unwrap()["items"][0].clone();
 let load=|rev,sha:&str|value(json!({"method":"color_read","revision":rev,"document_sha256":sha,"id":item["id"]}));
 assert!(load(status.revision,&status.document_sha256)["program"].is_null());
 // Test the HDR proposal against a clean, explicitly tagged SDR source
 // promoted by the native HDR compositor; no HDR journal mutation here.
 let hdr_req=json!({"expected_revision":status.revision,"request_id":"visual-c5-hdr-proof","change":{"action":"edit","ops":[{"op":"set_color_program","id":item["id"],"source_sha256":item["source_id"],"program":{"domain":"hdr_advanced","exposure_milli_ev":600,"zone_milli_ev":[0,0,0],"saturation_ppm":1000000}}]}});
 let hp=value(json!({"method":"hdr_color_preview","request":hdr_req,"frame":0}));assert_ne!(hp["pq10_before_sha256"],hp["pq10_after_sha256"]);assert_eq!(commands::status(&j).unwrap().revision,status.revision);

 let program=json!({"domain":"sdr","nodes":[{"op":"visual","input":0,"grade":{"exposure_milli_ev":600,"vibrance_ppm":150000,"master_curve_ppm":[[0,0],[500000,600000],[1000000,1000000]]}}],"output":1,"lut_cube":null});
 let req=json!({"expected_revision":status.revision,"request_id":"visual-c1","change":{"action":"edit","ops":[{"op":"set_color_program","id":item["id"],"source_sha256":item["source_id"],"program":program}]}});
 let preview=value(json!({"method":"color_preview","request":req,"frame":0,"visual":true}));
 assert_ne!(preview["before_sha256"],preview["after_sha256"]);assert_eq!(preview["applied"],false);assert_eq!(preview["after"]["parade"]["traces"].as_array().unwrap().len(),3);
 let from_hex=|hex:&str|hex.as_bytes().chunks_exact(2).map(|p|u8::from_str_radix(std::str::from_utf8(p).unwrap(),16).unwrap()).collect::<Vec<_>>();
 let before=from_hex(preview["before_ppm_hex"].as_str().unwrap());let after=from_hex(preview["after_ppm_hex"].as_str().unwrap());assert!(before.starts_with(b"P6\n")&&after.starts_with(b"P6\n"));assert_ne!(before,after);
 assert_eq!(commands::status(&j).unwrap().revision,status.revision);
 let receipt=value(json!({"method":"commit","request":req}));assert_eq!(receipt["document_sha256"],preview["proposed_document_sha256"]);
 let proof=|stamp:&serde_json::Value|rpc(json!({"method":"proof","revision":stamp["revision"],"document_sha256":stamp["document_sha256"],"frame":0}));
 assert_eq!(proof(&receipt),after);
 let read=load(receipt["revision"].as_u64().unwrap(),receipt["document_sha256"].as_str().unwrap());assert_eq!(read["program"]["nodes"][0]["grade"]["exposure_milli_ev"],600);
 let undo=value(json!({"method":"commit","request":{"expected_revision":receipt["revision"],"request_id":"visual-c1-undo","change":{"action":"undo"}}}));assert_eq!(proof(&undo),before);
 let redo=value(json!({"method":"commit","request":{"expected_revision":undo["revision"],"request_id":"visual-c1-redo","change":{"action":"redo"}}}));assert_eq!(proof(&redo),after);
 let advice=value(json!({"method":"color_advise","revision":redo["revision"],"document_sha256":redo["document_sha256"],"id":item["id"],"reference":null,"strength":800000,"protect_hue":35}));assert_eq!(advice["source_sha256"],item["source_id"]);assert!(advice["sample_frames_local"].as_array().unwrap().len()<=5);assert!(advice["advice"]["accepted"].is_boolean());assert!(advice["advice"]["before"]["p50"].is_number());
 let calibration=value(json!({"method":"color_calibrate"}));assert_eq!(calibration["passed"],true);
 let proof_at=|stamp:&serde_json::Value,frame:u64|rpc(json!({"method":"proof","revision":stamp["revision"],"document_sha256":stamp["document_sha256"],"frame":frame}));
 let outside=proof_at(&redo,0);let within=proof_at(&redo,2);
 let adj=json!({"id":"grade:sequence","name":"Sequence color","start":1,"end":4,"enabled":true,"grade":{"exposure_milli_ev":-700,"primaries":{"lift_ppm":[0,0,0],"gamma_ppm":[1000000,1000000,1000000],"gain_ppm":[900000,1000000,1000000],"offset_ppm":[0,0,0]}}});
 let req2=json!({"expected_revision":redo["revision"],"request_id":"visual-c2-adjustment","change":{"action":"edit","ops":[{"op":"set_timeline_color","adjustment":adj}]}});
 let v=value(json!({"method":"color_preview","request":req2,"frame":2,"visual":true}));let proposed=from_hex(v["after_ppm_hex"].as_str().unwrap());assert_ne!(within,proposed);
 let c=value(json!({"method":"commit","request":req2}));assert_eq!(c["document_sha256"],v["proposed_document_sha256"]);assert_eq!(proof_at(&c,0),outside);assert_eq!(proof_at(&c,2),proposed);
 let current=value(json!({"method":"view"}));assert_eq!(current["color_adjustments"][0]["id"],"grade:sequence");let existing=load(c["revision"].as_u64().unwrap(),c["document_sha256"].as_str().unwrap());assert_eq!(existing["program"]["nodes"][0]["grade"]["exposure_milli_ev"],600);
 let removed=value(json!({"method":"commit","request":{"expected_revision":c["revision"],"request_id":"visual-c2-remove","change":{"action":"edit","ops":[{"op":"remove_timeline_color","id":"grade:sequence"}]}}}));assert_eq!(proof_at(&removed,2),within);
 let restored=value(json!({"method":"commit","request":{"expected_revision":removed["revision"],"request_id":"visual-c2-restore","change":{"action":"undo"}}}));assert_eq!(proof_at(&restored,2),proposed);
 // C3: a second timeline angle using the same verified source. This proves
 // routing and alignment, not the accuracy of matching different cameras.
 let overlay=value(json!({"method":"commit","request":{"expected_revision":restored["revision"],"request_id":"visual-c3-angle","change":{"action":"edit","ops":[{"op":"add_video_track","id":"V2"},{"op":"insert_media","id":"angle:second","asset":item["source_id"],"video_track":"V2","dialogue_track":null,"start_frame":0,"frames":6,"source_start":item["source_start"]}]}}}));
 let compare=value(json!({"method":"color_compare_sources","revision":overlay["revision"],"document_sha256":overlay["document_sha256"],"left":item["id"],"right":"angle:second","frame":2}));
 assert_eq!(compare["timeline_frame"],2);assert_eq!(compare["left"]["frame_local"],2);assert_eq!(compare["left"]["ppm_hex"],compare["right"]["ppm_hex"]);assert_eq!(compare["right"]["parade"]["traces"].as_array().unwrap().len(),3);
 let recipe=json!({"version":1,"name":"Client cinema","client":"Fixture","style":"cinema","second":"editorial","mix_ppm":350000,"intensity_ppm":800000,"depth":10,"warmth":15,"color":-20,"softness":20,"preserve_warm_ppm":0,"adaptive":false,"palette":[{"hue_deg":0,"width_deg":25,"min_chroma_ppm":20000}]});
 let base=load(overlay["revision"].as_u64().unwrap(),overlay["document_sha256"].as_str().unwrap())["program"].clone();
 let left=value(json!({"method":"creative_propose","revision":overlay["revision"],"document_sha256":overlay["document_sha256"],"id":item["id"],"base":base,"recipe":recipe}));
 let right=value(json!({"method":"creative_propose","revision":overlay["revision"],"document_sha256":overlay["document_sha256"],"id":"angle:second","base":{"domain":"sdr","nodes":[],"output":0,"lut_cube":null},"recipe":recipe}));
 assert_eq!(left["proposal"]["accepted"],true);assert_eq!(right["proposal"]["program"]["nodes"].as_array().unwrap().len(),3);assert_eq!(right["proposal"]["program"]["nodes"][2]["op"],"mix");
 let batch=json!({"expected_revision":overlay["revision"],"request_id":"visual-c3-batch","change":{"action":"edit","ops":[{"op":"set_color_program","id":item["id"],"source_sha256":item["source_id"],"program":left["proposal"]["program"]},{"op":"set_color_program","id":"angle:second","source_sha256":item["source_id"],"program":right["proposal"]["program"]}]}});
 let original=proof_at(&overlay,2);let proof_batch=value(json!({"method":"color_preview","request":batch,"frame":2,"visual":true}));let final_pixels=from_hex(proof_batch["after_ppm_hex"].as_str().unwrap());assert_ne!(original,final_pixels);
 let saved=value(json!({"method":"commit","request":batch}));assert_eq!(saved["document_sha256"],proof_batch["proposed_document_sha256"]);assert_eq!(proof_at(&saved,2),final_pixels);
 let undone=value(json!({"method":"commit","request":{"expected_revision":saved["revision"],"request_id":"visual-c3-undo","change":{"action":"undo"}}}));assert_eq!(proof_at(&undone,2),original);
 let redone=value(json!({"method":"commit","request":{"expected_revision":undone["revision"],"request_id":"visual-c3-redo","change":{"action":"redo"}}}));assert_eq!(proof_at(&redone,2),final_pixels);
 // C4: a color-only selection on the top angle, without changing its opacity.
 let source=value(json!({"method":"spatial_source","revision":redone["revision"],"document_sha256":redone["document_sha256"],"id":"angle:second","local":2}));
 let dims=source["grid"].as_array().unwrap();let w=dims[0].as_u64().unwrap()as usize;let h=dims[1].as_u64().unwrap()as usize;
 let trimap:Vec<u8>=(0..w*h).map(|i|if i%w<w/2{255}else{0}).collect();
 let selected=value(json!({"method":"spatial_select","revision":redone["revision"],"document_sha256":redone["document_sha256"],"id":"angle:second","local":2,"count":1,"seed_sha256":source["seed_sha256"],"trimap":trimap,"hold":false,"invert":false}));
 assert_eq!(selected["proposal"]["selection"]["start_frame"],2);assert_eq!(selected["proposal"]["selection"]["masks"].as_array().unwrap().len(),1);
 // Synthetic provider-format fixture, not an actual neural inference run.
 let source_path=dir.join("reviewed-source.ppm");let reviewed=sequence::mask_source_proof(&j,"angle:second",2,&source_path,&r).unwrap();
 let grid=reviewed["grid"].as_array().unwrap();let rw=grid[0].as_u64().unwrap()as usize;let rh=grid[1].as_u64().unwrap()as usize;
 let reviewed_mask=douno_linear_render::raster_mask::from_alpha16(rw,rh,&(0..rw*rh).map(|i|if i%rw<rw/2{65535}else{0}).collect::<Vec<u16>>()).unwrap();
 let report=json!({"schema":1,"provider":"opencv","state":"raster_journal_candidate","applied":false,"grid":reviewed["grid"],"input_a_sha256":reviewed["input_a_sha256"],"unknown_pixels":0,"runs_hex":reviewed_mask.runs_hex});
 let imported=value(json!({"method":"spatial_import","revision":redone["revision"],"document_sha256":redone["document_sha256"],"id":"angle:second","local":2,"report":report,"hold":false,"invert":false}));
 assert_eq!(imported["selection"]["masks"][0]["runs_hex"],report["runs_hex"]);assert_eq!(commands::status(&j).unwrap().revision,redone["revision"].as_u64().unwrap());
 let mut spatial_program=right["proposal"]["program"].clone();let input=spatial_program["output"].as_u64().unwrap();
 spatial_program["nodes"].as_array_mut().unwrap().push(json!({"op":"visual","input":input,"grade":{"exposure_milli_ev":-800,"spatial":selected["proposal"]["selection"]}}));spatial_program["output"]=json!(input+1);
 let outside_spatial=proof_at(&redone,0);let original_spatial=proof_at(&redone,2);
 let spatial_req=json!({"expected_revision":redone["revision"],"request_id":"visual-c4-spatial","change":{"action":"edit","ops":[{"op":"set_color_program","id":"angle:second","source_sha256":item["source_id"],"program":spatial_program}]}});
 let preview_spatial=value(json!({"method":"color_preview","request":spatial_req,"frame":2,"visual":true}));let spatial_pixels=from_hex(preview_spatial["after_ppm_hex"].as_str().unwrap());assert_ne!(original_spatial,spatial_pixels);
 let spatial_saved=value(json!({"method":"commit","request":spatial_req}));assert_eq!(proof_at(&spatial_saved,2),spatial_pixels);assert_eq!(proof_at(&spatial_saved,0),outside_spatial);
 let spatial_undo=value(json!({"method":"commit","request":{"expected_revision":spatial_saved["revision"],"request_id":"visual-c4-undo","change":{"action":"undo"}}}));assert_eq!(proof_at(&spatial_undo,2),original_spatial);
 let spatial_redo=value(json!({"method":"commit","request":{"expected_revision":spatial_undo["revision"],"request_id":"visual-c4-redo","change":{"action":"redo"}}}));assert_eq!(proof_at(&spatial_redo,2),spatial_pixels);

 let brand=value(json!({"method":"brand_measure","revision":spatial_redo["revision"],"document_sha256":spatial_redo["document_sha256"],"id":item["id"],"local":2,"roi":{"bounds_ppm":[100000,100000,300000,300000]},"target_srgb":[180,60,80],"program":left["proposal"]["program"]}));
 assert!(brand["delta_e00_before"].as_f64().unwrap().is_finite()&&brand["delta_e00_after"].as_f64().unwrap().is_finite());assert!(brand["after"]["samples"].as_u64().unwrap()>=9);
 let film_original=proof_at(&spatial_redo,2);
 let film_req=json!({"expected_revision":spatial_redo["revision"],"request_id":"visual-c5-film","change":{"action":"edit","ops":[{"op":"set_film_finish","finish":{"grain_ppm":30000,"bloom_ppm":100000,"halation_ppm":100000,"threshold_ppm":650000,"radius":8,"seed":42}}]}});
 let film_proof=value(json!({"method":"color_preview","request":film_req,"frame":2,"visual":true}));let film_pixels=from_hex(film_proof["after_ppm_hex"].as_str().unwrap());assert_ne!(film_original,film_pixels);
 let film_saved=value(json!({"method":"commit","request":film_req}));assert_eq!(film_saved["document_sha256"],film_proof["proposed_document_sha256"]);assert_eq!(proof_at(&film_saved,2),film_pixels);
 let film_undo=value(json!({"method":"commit","request":{"expected_revision":film_saved["revision"],"request_id":"visual-c5-film-undo","change":{"action":"undo"}}}));assert_eq!(proof_at(&film_undo,2),film_original);
 let film_redo=value(json!({"method":"commit","request":{"expected_revision":film_undo["revision"],"request_id":"visual-c5-film-redo","change":{"action":"redo"}}}));assert_eq!(proof_at(&film_redo,2),film_pixels);

 // Shared camera matrix is journal-persistent and affects both instances of
 // the same verified source. This is routing evidence, not camera accuracy.
 let group_req=json!({"expected_revision":film_redo["revision"],"request_id":"visual-c6-group","change":{"action":"edit","ops":[{"op":"set_camera_group","group":{"id":"cam-a","name":"Camera A","sources":[item["source_id"]],"matrix_ppm":[[900000,0,0],[0,1000000,0],[0,0,1000000]]}}]}});
 let gproof=value(json!({"method":"color_preview","request":group_req,"frame":2,"visual":true}));
 let gp=from_hex(gproof["after_ppm_hex"].as_str().unwrap());assert_ne!(gp,film_pixels);
 let gs=value(json!({"method":"commit","request":group_req}));assert_eq!(gs["document_sha256"],gproof["proposed_document_sha256"]);assert_eq!(proof_at(&gs,2),gp);
 assert_eq!(value(json!({"method":"view"}))["camera_groups"][0]["id"],"cam-a");
 let gu=value(json!({"method":"commit","request":{"expected_revision":gs["revision"],"request_id":"visual-c6-group-undo","change":{"action":"undo"}}}));assert_eq!(proof_at(&gu,2),film_pixels);
 let gr=value(json!({"method":"commit","request":{"expected_revision":gu["revision"],"request_id":"visual-c6-group-redo","change":{"action":"redo"}}}));assert_eq!(proof_at(&gr,2),gp);
 let seed=value(json!({"method":"spatial_source","revision":gr["revision"],"document_sha256":gr["document_sha256"],"id":"angle:second","local":2}));
 let tracked=value(json!({"method":"spatial_propagate","revision":gr["revision"],"document_sha256":gr["document_sha256"],"id":"angle:second","local":2,"count":3,"seed_sha256":seed["seed_sha256"],"mask":selected["proposal"]["selection"]["masks"][0],"invert":false}));
 assert_eq!(tracked["proposal"]["selection"]["masks"][0],selected["proposal"]["selection"]["masks"][0]);
 let read=load(gr["revision"].as_u64().unwrap(),gr["document_sha256"].as_str().unwrap());
 let temporal=value(json!({"method":"color_intelligence","revision":gr["revision"],"document_sha256":gr["document_sha256"],"id":item["id"],"reference":null,"base":read["program"],"recipe":null,"window":[0,6],"strength":1000000}));
 assert_eq!(temporal["positions"],json!([0,1,2,3,4,5]));assert!(temporal["proposal"]["after_ev_rms"].as_f64().unwrap()<=temporal["proposal"]["before_ev_rms"].as_f64().unwrap()+0.0001);
 value(json!({"method":"close"}));worker.join().unwrap();
 let out=dir.join("graded.mp4");let report=sequence::render(&j,&out,&dir.join("cache"),&r,128).unwrap();assert_eq!(report["frames"],6);assert!(out.is_file());
 assert_eq!(report["color_tags_verified"],true);
 let stamp=commands::status(&j).unwrap();let audit=sequence::audit_color_delivery(&j,&out,stamp.revision,&stamp.document_sha256,report["sha256"].as_str().unwrap(),&r).unwrap();
 assert_eq!(audit["frames"].as_array().unwrap().len(),3);
 assert!(audit["frames"].as_array().unwrap().iter().all(|f|f["mean_de00"].as_f64().is_some_and(|v|v.is_finite())&&f["cells"]==144));
 println!("COLOR_C6_DELIVERY_AUDIT {}",audit);
assert_eq!(hash(std::path::Path::new(&p.shots[0].path)).unwrap(),p.shots[0].sha256);
 println!("COLOR_STUDIO_C1_ACCEPTANCE {}",json!({"actual_proof_changed":true,"preview_commit_pixel_equal":true,"undo_redo_pixel_equal":true,"grade_reloaded":true,"rgb_parade":true,"auto_diagnosis":true,"digital_scope_calibration":true,"independent_interval_pixel_equal":true,"outside_interval_unchanged":true,"remove_restores_original_composition":true,"export_active_adjustment":true,"original_unchanged":true,"creative_parallel_mix":true,"aligned_source_comparison":true,"atomic_two_clip_grade_pixel_equal":true,"batch_undo_redo_pixel_equal":true,"spatial_source_verified":true,"reviewed_raster_import_nonmutating":true,"spatial_preview_commit_equal":true,"spatial_outside_frame_equal":true,"spatial_undo_redo_equal":true,"brand_graph_measured":true,"hdr_pq10_preview_changed":true,"film_preview_commit_undo_redo_equal":true,"camera_group_preview_commit_undo_redo_equal":true,"provider_seed_retained":true,"temporal_proposal_nonregression":true,"delivery_color_tags_and_sampled_audit":true,"export_frames":6}));
}
