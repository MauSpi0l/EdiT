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
pub(crate) fn style_dependencies(s:&Shot)->Result<Vec<PathBuf>>{if s.native_style.is_empty(){return Ok(vec![])}let(style,_)=read_style(s)?;let mut paths=vec![PathBuf::from(&s.native_style)];if let Some(lut)=style.lut_cube{paths.push(lut);}Ok(paths)}
fn read_style(s:&Shot)->Result<(Style,String)>{
    if s.native_style.is_empty(){return Ok((Style::default(),String::new()))}
    let path=Path::new(&s.native_style);
    if fs::metadata(path)?.len()>4*MIB{return Err(err("Style exceeds 4 MiB"))}
    let bytes=fs::read(path)?;
    let mut st:Style=serde_json::from_slice(&bytes)?;
    // Auto es el defecto del programa (planificador medido, backend
    // oculto); cpu/gpu explícitos en el estilo también se aceptan.
    if st.render.proxy_dir.is_some(){return Err(err("Studio export uses originals, not proxy paths"))}
    if st.retime.keys().any(|id|*id!=1)||(!st.retime.is_empty()&&s.dialogue){return Err(err("Studio retime is supported for clip 1 without retained dialogue; retime audio separately"))}
    if st.audio.enabled{return Err(err("Studio owns audio mixing; remove audio processing from native shot style"))}
    if st.layers.iter().any(|(id,l)|*id!=1&&(!(2..=5).contains(id)||l.roto.is_none()))||st.clip_groups.keys().any(|id|*id!=1){return Err(err("Per-shot styles use clip 1 and at most four explicit roto overlays (2–5)"))}
    if st.layers.iter().filter(|(id,_)|**id!=1).any(|(_,l)|l.roto.as_ref().is_some_and(|r|r.keys.last().is_none_or(|k|k.frame>=s.frames))){return Err(err("Overlay mask key outside shot"))}
    let lut=if let Some(l)=&mut st.lut_cube{*l=resolve(parent(path),l)?;hash(l)?}else{String::new()};
    let digest=key(&(bytes,lut))?;
    Ok((st,digest))
}

fn prepare_base(p:&Project,s:&Shot,w:u32,h:u32)->Result<(core::Project,Style)>{
    
    let id=s.sha256.clone();
    let mut timeline=core::Project{schema:core::SCHEMA,seed:0,tone:p.tone.clone(),profile:core::OutputProfile{width:w,height:h,fps:core::Rational{num:30,den:1}},music:PathBuf::new(),music_map:core::MusicMap{schema:core::SCHEMA,hash:String::new(),analyzer:"studio-adapter".into(),sample_rate:core::SR,duration:0,bpm:None,confidence:0.,meter_candidate:None,beats:vec![],energy:vec![],sections:vec![]},assets:vec![core::Asset{id:id.clone(),path:PathBuf::from(&s.path),map:core::ClipMap{schema:core::SCHEMA,hash:id.clone(),analyzer:"studio-adapter".into(),duration:s.available*SPF,motion:vec![],scene_candidates:vec![],voice_candidates:vec![],has_audio:s.has_audio}}],tracks:vec![core::Track{id:1,kind:core::TrackKind::Video,clips:vec![core::Clip{id:1,asset_id:id,start_frame:0,frames:s.frames,source_start:s.start*SPF,locked:s.locked}]}],commands:vec![],notes:vec![],params:Default::default()};
    let (mut style,_)=read_style(s)?;
    // User style overrides geometry; default cover is a dimensionless scale.
    if p.fit=="cover"&&!style.layers.contains_key(&1){
        let [sw,sh]=source_geometry(&Runner::default(),Path::new(&s.path),p.assume_sdr)?;let (zoom,position)=linear::framing::cover([sw,sh],[w,h],[0.5,0.5]);
        style.layers.insert(1,linear::compositor::Layer{zoom,position,..Default::default()});
    }
    // Explicit roto overlays share source identity and source timing with clip 1.
    // Track array order is bottom-to-top; no audio track is duplicated.
    let ids:Vec<_>=style.layers.keys().copied().filter(|id|*id!=1).collect();
    for id in ids{let mut clip=timeline.tracks[0].clips[0].clone();clip.id=id;
        timeline.tracks.push(core::Track{id,kind:core::TrackKind::Video,clips:vec![clip]});
        if let Some(r)=style.retime.get(&1).cloned(){style.retime.insert(id,r);}
        if let Some(g)=style.clip_groups.get(&1).cloned(){style.clip_groups.insert(id,g);}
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
    encode_timeline(&timeline,&style,p.assume_sdr,s.frames,dir,r).map(|_|())
}

/// One persistent encoder and compositor, shared by the legacy and V2 routes.
pub(crate) fn encode_timeline(timeline:&core::Project,style:&Style,assume_sdr:bool,frames:u64,dir:&Path,r:&Runner)->Result<Value> {encode_mode(timeline,style,assume_sdr,frames,dir,r,None)}
pub(crate) fn encode_hdr_timeline(timeline:&core::Project,style:&Style,frames:u64,dir:&Path,r:&Runner,cfg:&linear::hdr_delivery::Settings)->Result<Value>{encode_mode(timeline,style,false,frames,dir,r,Some(cfg))}
fn encode_mode(timeline:&core::Project,style:&Style,assume_sdr:bool,frames:u64,dir:&Path,r:&Runner,hdr:Option<&linear::hdr_delivery::Settings>)->Result<Value> {
    let mut engine=if let Some(cfg)=hdr{linear::Engine::new_hdr(timeline,style,linear::budget_default(),cfg)?}else{linear::Engine::new_tiled(timeline,style,None,linear::budget_default(),assume_sdr)?};
    if engine.end!=frames{return Err(err("Timeline and delivery duration differ"))}
    encode_rgb48(timeline,frames,dir,r,if hdr.is_some(){Some(linear::hdr_pipeline::DeliveryTarget::Pq)}else{None},|f,rgb|engine.frame_bytes(f,false,rgb,&||r.cancel.load(Ordering::Relaxed)))?;
    engine.verify_sources()?;
    // Informe medido de las etapas finales (último cuadro): pipeline
    // de color (trim/scopes/ΔE2000 en salida), plugins WASM y splats.
    Ok(json!({"pipeline_color":engine.informe_pipeline(),"cuadros_pipeline":engine.cuadros_pipeline,"plugins_wasm":engine.informes_wasm(),"splats":engine.informes_splats(),"cuadros_capas":engine.cuadros_capas}))
}
/// Shared persistent encoder for legacy SDR, native PQ, and heterogeneous
/// 10-bit delivery. Closure must supply exact RGB48 frame bytes.
pub(crate) fn encode_rgb48(timeline:&core::Project,frames:u64,dir:&Path,r:&Runner,target:Option<linear::hdr_pipeline::DeliveryTarget>,mut frame:impl FnMut(u64,&mut Vec<u8>)->Result<()>)->Result<()>{
    use linear::hdr_pipeline::DeliveryTarget;
    let(w,h)=(timeline.profile.width,timeline.profile.height);
    let filter=if let Some(target)=target{
      let (p,t,m)=match target{DeliveryTarget::Sdr=>("709","709","709"),DeliveryTarget::Pq=>("2020","smpte2084","2020_ncl"),DeliveryTarget::Hlg=>("2020","arib-std-b67","2020_ncl")};
      let (prim,tr,mat)=target.tags();format!("format=gbrp16le,zscale=pin={p}:tin={t}:min=gbr:rin=full:p={p}:t={t}:m={m}:r=limited,format=yuv420p10le,setparams=range=limited:color_primaries={prim}:color_trc={tr}:colorspace={mat}")
    }else{"scale=in_range=pc:out_color_matrix=bt709:out_range=tv:flags=accurate_rnd,format=yuv420p,setparams=range=limited:color_primaries=bt709:color_trc=bt709:colorspace=bt709".to_string()};
    let log=dir.join("native-encoder.log");
    let mut cmd=Command::new(env::var("DOUNO_FFMPEG").unwrap_or_else(|_|"ffmpeg".into()));
    cmd.current_dir(dir).args(["-hide_banner","-nostdin","-loglevel","error","-n","-filter_threads","1","-f","rawvideo","-pixel_format","rgb48le","-video_size",&format!("{w}x{h}"),"-framerate",&format!("{}/{}",timeline.profile.fps.num,timeline.profile.fps.den),"-i","pipe:0","-an","-vf",&filter]);
    if let Some(target)=target{let(p,t,m)=target.tags();let params=format!("pools=2:frame-threads=1:colorprim={p}:transfer={t}:colormatrix={m}:range=limited:log-level=error");cmd.args(["-c:v","libx265","-preset","fast","-crf","16","-threads","2","-x265-params",&params,"-pix_fmt","yuv420p10le","-color_primaries",p,"-color_trc",t,"-colorspace",m,"-color_range","tv","-tag:v","hvc1","-movflags","+faststart+write_colr"]);}else{cmd.args(["-c:v","libx264","-preset","veryfast","-crf","18","-threads","2","-pix_fmt","yuv420p","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:fullrange=off","-movflags","+faststart+write_colr"]);}
    cmd.arg("video.mp4").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(File::create(&log)?);
    #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
    let mut child=Encoder(Some(cmd.spawn()?));let mut pipe=child.0.as_mut().unwrap().stdin.take().ok_or_else(||err("Encoder stdin unavailable"))?;
    let mut rgb=Vec::new();let bytes=w as usize*h as usize*6;
    for f in 0..frames{r.check()?;frame(f,&mut rgb)?;if rgb.len()!=bytes{return Err(err("Invalid encoder frame length"))}pipe.write_all(&rgb)?;}
    drop(pipe);let began=std::time::Instant::now();let status=loop{r.check()?;if let Some(s)=child.0.as_mut().unwrap().try_wait()?{break s}if began.elapsed()>r.timeout{return Err(err(format!("Native encoding timed out after {}s",r.timeout.as_secs())))}std::thread::sleep(Duration::from_millis(25));};child.0.take();
    if !status.success(){return Err(err(format!("Native encoding failed: {}",fs::read_to_string(log).unwrap_or_default())))}Ok(())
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

/// A manually authored cutout on a duplicate of the same video source.
/// Exactly one of mask (manual polygon keys) and track (manual point seeds) is required.
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaskOverlay{
 pub mask:Option<linear::vfx::Roto>,pub track:Option<linear::tracking::ManualTrack>,#[serde(default)]pub bezier:Option<linear::vfx::BezierMask>,
 pub scale:f32,pub offset:[f32;2],pub rotation_deg:f32,pub opacity:f32,
}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaskPackage{pub layers:Vec<MaskOverlay>,#[serde(default)]pub isolate:bool}
pub fn mask_layers(p:&Project,index:usize,cfg:&MaskPackage,out:&Path,r:&Runner)->Result<Value>{
 use linear::compositor::{Layer,Key,Ease};
 validate(p)?;if p.video_backend!=VideoBackend::Native||out.exists()||cfg.layers.is_empty()||cfg.layers.len()>4{return Err(err("Native project, new output and 1–4 overlay layers required"))}
 let s=p.shots.get(index).ok_or("Shot index outside project")?;
 if s.locked||s.frames>600{return Err(err("Manual overlay requires an unlocked shot of at most 600 frames"))}
 let before=fingerprint(p)?;let(w,h)=dimensions(&p.profile)?;let(timeline,mut style)=prepare_base(p,s,w,h)?;
 if timeline.tracks.len()!=1{return Err(err("Start from an unlayered shot; edit the existing package configuration to regenerate"))}
 let base=style.layers.get(&1).cloned().unwrap_or_default();
 if base.flip||base.rotation_deg!=0.||!base.zoom_keys.is_empty()||!base.x_keys.is_empty()||!base.y_keys.is_empty()||!base.rotation_keys.is_empty()||base.mask.is_some()||base.roto.is_some()||base.chroma.is_some(){return Err(err("Manual overlay requires an unmasked, nonrotated base with static geometry"))}
 let [sw,sh]=source_geometry(r,Path::new(&s.path),p.assume_sdr)?;
 let fit=(w as f32/sw as f32).min(h as f32/sh as f32)*base.zoom;
 let mut reports=vec![];let mut all_complete=true;
 for (i,o) in cfg.layers.iter().enumerate(){
 r.check()?;if !o.scale.is_finite()||!(0.25..=4.).contains(&o.scale)||!o.offset.iter().all(|v|v.is_finite()&&v.abs()<=1.)||!o.rotation_deg.is_finite()||o.rotation_deg.abs()>360.||!(0.0..=1.).contains(&o.opacity){return Err(err("Invalid overlay transform"))}
 let roto=match (&o.mask,&o.track,&o.bezier){
 (Some(mask),None,None)=>{if !mask.valid()||mask.keys[0].frame!=0||mask.keys.last().unwrap().frame>=s.frames||mask.invert||mask.keys.iter().flat_map(|k|k.points.iter().flatten()).any(|v|!(0.0..=1.).contains(v)){return Err(err("Invalid manual mask keys"))}mask.clone()},
 (None,Some(track),None)=>{let result=linear::tracking::manual_clip(&timeline,&style,1,track,p.assume_sdr,&||r.check().is_err())?;all_complete&=result.complete;reports.push(json!({"layer":i+2,"tracking":result}));result.roto},
 (None,None,Some(bezier))=>{let mask=bezier.to_roto_at_size([sw as f32*fit*o.scale,sh as f32*fit*o.scale],0.5).ok_or("Invalid Bezier mask or 128-point curvature budget exceeded")?;if mask.keys.last().unwrap().frame>=s.frames{return Err(err("Bezier mask key outside shot"))}mask},
 _=>return Err(err("Select exactly one polygon, Bezier or point-tracking specification"))
 };
 let zoom=base.zoom*o.scale;let (sin,cos)=o.rotation_deg.to_radians().sin_cos();
 let mut overlay=Layer{roto:Some(roto.clone()),zoom,rotation_deg:o.rotation_deg,opacity:o.opacity,..base.clone()};
 overlay.opacity_keys.clear();
 for f in 0..s.frames{
 let pts=roto.at(f);let n=pts.len()as f32;let u=pts.iter().map(|p|p[0]).sum::<f32>()/n;let v=pts.iter().map(|p|p[1]).sum::<f32>()/n;
 // Anchor the transform at the mask vertex centroid; offsets use output width/height.
 let x=(u-0.5)*sw as f32*fit;let y=(v-0.5)*sh as f32*fit;
 let px=base.position[0]+(x-o.scale*(cos*x-sin*y))/w as f32+o.offset[0];
 let py=base.position[1]+(y-o.scale*(sin*x+cos*y))/h as f32+o.offset[1];
 overlay.x_keys.push(Key{frame:f,value:px,ease:Ease::Linear});overlay.y_keys.push(Key{frame:f,value:py,ease:Ease::Linear});
 }
 style.layers.insert(i as u64+2,overlay);
 }
 let dir=fs::canonicalize(parent(out))?.join(out.file_name().ok_or("Invalid output directory")?);
 let temp=Temp::new(parent(out))?;let stage=temp.0.join("package");fs::create_dir(&stage)?;
 let mut result=json!({"source_sha256":s.sha256,"shot":index,"frames":s.frames,"layers":cfg.layers.len(),"tracking":reports,"complete":all_complete,"applied":false,"base":if cfg.isolate{"black backing; not alpha export"}else{"original preserved; no background inpainting"}});
 if all_complete{
 if cfg.isolate{let layer=style.layers.entry(1).or_default();layer.opacity=0.;layer.opacity_keys.clear();}
 style.validate()?;save_new(&stage.join("layers.style.json"),&style)?;
 // The same proof compositor measures the visible effect of the overlay before publication.
 let mut preview=p.clone();preview.shots[index].native_style=strpath(&stage.join("layers.style.json"))?;
 let a=stage.join("before.ppm");let b=stage.join("after.ppm");
 proof(p,index,0,192,&a)?;r.check()?;proof(&preview,index,0,192,&b)?;r.check()?;
 let raw_a=fs::read(&a)?;let raw_b=fs::read(&b)?;
 let (aw,ah,ap)=spatial_evidence::proof_pixels(&raw_a).ok_or("Invalid base composition proof")?;
 let (bw,bh,bp)=spatial_evidence::proof_pixels(&raw_b).ok_or("Invalid overlay composition proof")?;
 if (aw,ah)!=(bw,bh){return Err(err("Overlay proof dimensions changed"))}
 let before_analysis=spatial_evidence::composition(ap,aw,ah).ok_or("Invalid base composition")?;
 let after_analysis=spatial_evidence::composition(bp,bw,bh).ok_or("Invalid overlay composition")?;
 result["composition_change"]=json!({"frame":0,"grid":[aw,ah],"before":before_analysis,"after":after_analysis,"difference":spatial_evidence::compare(&before_analysis.descriptor,&after_analysis.descriptor),"scope":"single composed frame, not a quality score"});
 let mut next=p.clone();next.shots[index].native_style=strpath(&dir.join("layers.style.json"))?;let next=edit(p,next)?;
 save_new(&stage.join("project.json"),&next)?;result["applied"]=json!(true);
 }
 save_new(&stage.join("config.json"),cfg)?;save_new(&stage.join("report.json"),&result)?;r.check()?;if fingerprint(p)?!=before||dir.exists(){return Err(err("Inputs or destination changed"))}fs::rename(stage,&dir)?;Ok(result)
}
