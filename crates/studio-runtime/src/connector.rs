//! The Studio schema is an editorial adapter, not a second compositor.
//! Connect to the original Rust timeline and PTS-driven compositor in process.
use super::*;
use douno_core as core;
use douno_linear_render::{self as linear, compositor::Style};

/// Explicit provider selection; legacy projects remain readable without changing their look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all="snake_case")]
pub enum VideoBackend { #[default] Compatible, Native }

pub fn style_hash(s:&Shot)->Result<String>{
    if s.native_style.is_empty(){return Ok(String::new())}
    let (style,digest)=read_style(s)?;
    style.validate()?;
    Ok(digest)
}
fn read_style(s:&Shot)->Result<(Style,String)>{
    if s.native_style.is_empty(){return Ok((Style::default(),String::new()))}
    let path=Path::new(&s.native_style);
    if fs::metadata(path)?.len()>4*MIB{return Err(err("Style exceeds 4 MiB"))}
    let bytes=fs::read(path)?;
    let mut st:Style=serde_json::from_slice(&bytes)?;
    if st.render.provider!=linear::tiles::Provider::Cpu{return Err(err("Native Studio cache uses verified CPU route; GPU acceptance is separate"))}
    if st.render.proxy_dir.is_some(){return Err(err("Studio export uses originals, not proxy paths"))}
    if st.retime.keys().any(|id|*id!=1)||(!st.retime.is_empty()&&s.dialogue){return Err(err("Studio retime is supported for clip 1 without retained dialogue; retime audio separately"))}
    if st.audio.enabled{return Err(err("Studio owns audio mixing; remove audio processing from native shot style"))}
    if st.layers.keys().any(|id|*id!=1)||st.clip_groups.keys().any(|id|*id!=1){return Err(err("Per-shot native styles use clip ID 1"))}
    let lut=if let Some(l)=&mut st.lut_cube{*l=resolve(parent(path),l)?;hash(l)?}else{String::new()};
    let digest=key(&(bytes,lut))?;
    Ok((st,digest))
}

fn prepare_base(p:&Project,s:&Shot,w:u32,h:u32)->Result<(core::Project,Style)>{
    
    let id=s.sha256.clone();
    let timeline=core::Project{schema:core::SCHEMA,seed:0,tone:p.tone.clone(),profile:core::OutputProfile{width:w,height:h,fps:core::Rational{num:30,den:1}},music:PathBuf::new(),music_map:core::MusicMap{schema:core::SCHEMA,hash:String::new(),analyzer:"studio-adapter".into(),sample_rate:core::SR,duration:0,bpm:None,confidence:0.,meter_candidate:None,beats:vec![],energy:vec![],sections:vec![]},assets:vec![core::Asset{id:id.clone(),path:PathBuf::from(&s.path),map:core::ClipMap{schema:core::SCHEMA,hash:id.clone(),analyzer:"studio-adapter".into(),duration:s.available*SPF,motion:vec![],scene_candidates:vec![],voice_candidates:vec![],has_audio:s.has_audio}}],tracks:vec![core::Track{id:1,kind:core::TrackKind::Video,clips:vec![core::Clip{id:1,asset_id:id,start_frame:0,frames:s.frames,source_start:s.start*SPF,locked:s.locked}]}],commands:vec![],notes:vec![]};
    let (mut style,_)=read_style(s)?;
    // User style overrides geometry; default cover is a dimensionless scale.
    if p.fit=="cover"&&!style.layers.contains_key(&1){
        let [sw,sh]=source_geometry(&Runner::default(),Path::new(&s.path),p.assume_sdr)?;let (zoom,position)=linear::framing::cover([sw,sh],[w,h],[0.5,0.5]);
        style.layers.insert(1,linear::compositor::Layer{zoom,position,..Default::default()});
    }
    Ok((timeline,style))
}
pub fn prepare(p:&Project,s:&Shot,w:u32,h:u32)->Result<(core::Project,Style)>{
    let (timeline,mut style)=prepare_base(p,s,w,h)?;
    // Built-in look precedes the user's global chromatic stack. No double application.
    let name=match p.look.as_str(){"neutral"=>None,"editorial"=>Some("editorial"),"vivid"=>Some("vivid"),"mono"=>Some("noir"),"warm"=>Some("golden"),_=>return Err(err("Unknown look"))};
    if let Some(name)=name{let preset=linear::looks::catalog()?.into_iter().find(|v|v.id==name).ok_or_else(||err("Native look missing"))?;let mut layers=preset.layers;layers.append(&mut style.color_layers);style.color_layers=layers;}
    typography::append(p,s,w,h,&mut style.motion)?;
    // Kinetic graphic for the existing slide-title contract; never alter locked shots
    // or explicitly authored sidecars. Same preparation path for proof and export.
    if !s.locked && s.native_style.is_empty() && !s.title.is_empty() && s.template=="slide" {
        douno_motion_graphics::append_accent(&mut style.motion,"studio-kinetic-accent",0,s.frames.min(24),[0.12,0.65,0.85]).map_err(err)?;
    }
    style.validate()?;
    Ok((timeline,style))
}

/// Same native compositor can supply an exact PPM proof and the RGB48 encoder stream.
pub fn proof(p:&Project,index:usize,frame:u64,side:u32,out:&Path)->Result<Value>{
    validate(p)?;
    if p.video_backend!=VideoBackend::Native{return Err(err("Select Rust / PTS compositor"))}
    let s=p.shots.get(index).ok_or_else(||err("Shot index out of range"))?;
    if frame>=s.frames{return Err(err("Frame outside shot"))}
    let (w,h)=dimensions(&p.profile)?;let (t,st)=prepare(p,s,w,h)?;
    linear::proof::frame(&t,&st,frame,side,linear::budget_default(),p.assume_sdr,out)
}

struct Encoder(Option<std::process::Child>);
impl Drop for Encoder{fn drop(&mut self){if let Some(c)=&mut self.0{let _=c.kill();let _=c.wait();}}}

/// Bounded RGB48 streaming. The original Engine owns source decoding and tile rendering.
pub fn render_video(p:&Project,s:&Shot,w:u32,h:u32,dir:&Path,r:&Runner)->Result<()> {
    let (timeline,style)=prepare(p,s,w,h)?;
    encode_timeline(&timeline,&style,p.assume_sdr,s.frames,dir,r)
}

/// One persistent encoder and compositor, shared by the legacy and V2 routes.
pub(crate) fn encode_timeline(timeline:&core::Project,style:&Style,assume_sdr:bool,frames:u64,dir:&Path,r:&Runner)->Result<()> {encode_mode(timeline,style,assume_sdr,frames,dir,r,None)}
pub(crate) fn encode_hdr_timeline(timeline:&core::Project,style:&Style,frames:u64,dir:&Path,r:&Runner,cfg:&linear::hdr_delivery::Settings)->Result<()>{encode_mode(timeline,style,false,frames,dir,r,Some(cfg))}
fn encode_mode(timeline:&core::Project,style:&Style,assume_sdr:bool,frames:u64,dir:&Path,r:&Runner,hdr:Option<&linear::hdr_delivery::Settings>)->Result<()> {
    let (w,h)=(timeline.profile.width,timeline.profile.height);
    let mut engine=if let Some(cfg)=hdr{linear::Engine::new_hdr(timeline,style,linear::budget_default(),cfg)?}else{linear::Engine::new_tiled(timeline,style,None,linear::budget_default(),assume_sdr)?};
    if engine.end!=frames{return Err(err("Timeline and delivery duration differ"))}
    let filter=if hdr.is_some(){"format=gbrp16le,zscale=pin=2020:tin=smpte2084:min=gbr:rin=full:p=2020:t=smpte2084:m=2020_ncl:r=limited,format=yuv420p10le,setparams=range=limited:color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc".to_string()}else{"scale=in_range=pc:out_color_matrix=bt709:out_range=tv:flags=accurate_rnd,format=yuv420p".to_string()};
    let log=dir.join("native-encoder.log");
    let mut cmd=Command::new(env::var("DOUNO_FFMPEG").unwrap_or_else(|_|"ffmpeg".into()));
    cmd.current_dir(dir).args(["-hide_banner","-nostdin","-loglevel","error","-n","-filter_threads","1","-f","rawvideo","-pixel_format","rgb48le","-video_size",&format!("{w}x{h}"),"-framerate","30","-i","pipe:0","-an","-vf",&filter]);
    if hdr.is_some(){cmd.args(["-c:v","libx265","-preset","fast","-crf","16","-threads","2","-x265-params","pools=2:frame-threads=1:colorprim=bt2020:transfer=smpte2084:colormatrix=bt2020nc:log-level=error","-pix_fmt","yuv420p10le","-color_primaries","bt2020","-color_trc","smpte2084","-colorspace","bt2020nc","-color_range","tv","-tag:v","hvc1","-movflags","+faststart+write_colr"]);}else{cmd.args(["-c:v","libx264","-preset","veryfast","-crf","18","-threads","2","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv"]);}
    cmd.arg("video.mp4").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(File::create(&log)?);
    #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
    let mut child=Encoder(Some(cmd.spawn()?));
    let mut pipe=child.0.as_mut().unwrap().stdin.take().ok_or_else(||err("Encoder stdin unavailable"))?;
    let mut rgb=Vec::new();
    for f in 0..frames{r.check()?;engine.frame_bytes(f,false,&mut rgb,&||r.cancel.load(Ordering::Relaxed))?;pipe.write_all(&rgb)?;}
    drop(pipe);let status=loop{r.check()?;if let Some(s)=child.0.as_mut().unwrap().try_wait()?{break s}std::thread::sleep(Duration::from_millis(25));};
    child.0.take();
    if !status.success(){return Err(err(format!("Native encoding failed: {}",fs::read_to_string(log).unwrap_or_default())))}
    engine.verify_sources()?;
    Ok(())
}

/// Apply the existing adaptive master to editable per-shot sidecars. No duplicate LUT/grade.
/// Store the final sidecars and diagnostic project in a new persistent directory.
pub fn adaptive_project(p:&Project,dir:&Path,strength:f32,r:&Runner)->Result<Project>{
    validate(p)?;if dir.exists()||p.video_backend!=VideoBackend::Native||!(0.0..=1.).contains(&strength){return Err(err("Select native SDR compositor and a new adaptive output directory"))}
    let before=fingerprint(p)?;let (w,h)=dimensions(&p.profile)?;let root=Temp::new(parent(dir))?;let stage=root.0.join("styles");fs::create_dir(&stage)?;let final_dir=fs::canonicalize(parent(dir))?.join(dir.file_name().ok_or_else(||err("Invalid style directory"))?);let mut next=p.clone();let mut count=0;
    for (i,shot) in p.shots.iter().enumerate(){r.check()?;if shot.locked{continue}let (timeline,mut style)=prepare_base(p,shot,w,h)?;let cfg=linear::adaptive_master::Settings{strength,..Default::default()};let folder=format!("shot-{i:04}");let report=linear::adaptive_master::project(&timeline,&mut style,&cfg,p.assume_sdr,&stage.join(&folder))?;if report["clips"].as_array().is_some_and(|a|a.iter().any(|v|v.get("diagnostic").is_some())){next.shots[i].native_style=strpath(&final_dir.join(folder).join("style.json"))?;count+=1;}}
    if count==0{return Err(err("No unlocked shots with sufficient color evidence"))}r.check()?;if fingerprint(p)?!=before{return Err(err("Source changed during adaptive correction"))}let next=edit(p,next)?;save_new(&stage.join("production.studio.json"),&next)?;if final_dir.exists(){return Err(err("Adaptive destination appeared"))}fs::rename(&stage,&final_dir)?;Ok(next)
}

/// Analyze a selected shot and optionally publish a new native reframe package.
/// The original project and existing sidecars remain untouched.
pub fn object_track(p:&Project,index:usize,seed:[f32;4],out:&Path,apply:bool,r:&Runner)->Result<Value>{
 validate(p)?;if out.exists(){return Err(err("Choose a new tracking output directory"))}
 let s=p.shots.get(index).ok_or("Shot index outside project")?;
 if apply&&p.video_backend!=VideoBackend::Native{return Err(err("Select native compositor before applying reframe"))}
 let before=fingerprint(p)?;let(w,h)=dimensions(&p.profile)?;let (timeline,mut style)=prepare_base(p,s,w,h)?;
 let report=linear::object_tracking::clip(&timeline,&style,1,seed,p.assume_sdr,&||r.check().is_err())?;
 let mut result=json!({"shot":index,"source_sha256":s.sha256,"project_fingerprint":before,"tracking":report,"applied":false,"provider":"native_appearance_v1","scope":"seeded single object; bounding boxes, not segmentation"});
 let dir=fs::canonicalize(parent(out))?.join(out.file_name().ok_or("Invalid output directory")?);
 let temp=Temp::new(parent(out))?;let stage=temp.0.join("package");fs::create_dir(&stage)?;
 if apply&&report.complete{
 let keys=linear::object_tracking::framing_keys(&report)?;
 let framing=linear::framing::apply(&timeline,&mut style,1,&keys,p.assume_sdr)?;
 // Reject crops that cannot contain the entire tracked bounding box.
 let src=source_geometry(r,Path::new(&s.path),p.assume_sdr)?;
 let ratio=(w as f32/src[0] as f32).max(h as f32/src[1] as f32);
 let visible=[w as f32/(src[0]as f32*ratio),h as f32/(src[1]as f32*ratio)];
 let safe=report.observations.iter().all(|q|{let b=q.bbox.unwrap();let center=[b[0]+b[2]/2.,b[1]+b[3]/2.];(0..2).all(|k|{let start=(center[k]-visible[k]/2.).clamp(0.,(1.-visible[k]).max(0.));b[k]>=start-0.00001&&b[k]+b[k+2]<=start+visible[k]+0.00001})});
 if safe{style.validate()?;save_new(&stage.join("tracked.style.json"),&style)?;let mut next=p.clone();next.shots[index].native_style=strpath(&dir.join("tracked.style.json"))?;let next=edit(p,next)?;save_new(&stage.join("project.json"),&next)?;result["applied"]=json!(true);result["framing"]=framing;}else{result["reason"]=json!("Object bounding box cannot fit cover crop; review manually");}
 }else if apply{result["reason"]=json!("Tracking has gaps; no reframe published");}
 save_new(&stage.join("report.json"),&result)?;r.check()?;if fingerprint(p)?!=before||dir.exists(){return Err(err("Project inputs or destination changed"))}fs::rename(stage,&dir)?;Ok(result)
}
