//! PR-005: authored V2 sequence delivery through the existing linear compositor.
//! Initial scope: SDR/30fps, hard cuts, ordered opaque video tracks, linked dialogue,
//! one full-span music loop, existing vector titles. Unsupported styles fail closed.
use super::*;
use douno_core::{self as core, project_v2::{Role, Source, Item}};
use douno_linear_render::{self as linear, compositor::{Style, Layer}};
use std::collections::BTreeMap;

struct Prepared {
    groups:Vec<super::graphic_pick::Binding>,
    timeline: core::Project,
    style: Style,
    original: Project,
    dialogue: Vec<(u64, Shot)>,
    dialogue_tracks: usize,
    standalone_audio: bool,
    status: commands::Status,
    frames: u64,
    input_hash: String,
    /// Mezcla/cues de escritorio journalados y pista aprobada, tal
    /// como viven en el documento de esta revisión: el MP4 los
    /// incluye (mezcla que manda, subtítulos como pista mov_text).
    mezcla_journal: Option<sequence_audio::Mix>,
    cues_journal: Option<super::mezcla_cues::Cues>,
    pista: Option<super::primitivas::PistaGuardada>,
}
fn span(item: &Item) -> Result<(u64,u64)> {
    Ok((item.timeline.start.ticks.try_into()?,
        (item.timeline.end_exclusive.ticks-item.timeline.start.ticks).try_into()?))
}
fn prepare(journal: &Path, r: &Runner) -> Result<Prepared> {prepare_mode(journal,r,None)}
fn prepare_mode(journal:&Path,r:&Runner,hdr:Option<&linear::hdr_delivery::Settings>)->Result<Prepared>{prepare_mode_scene(journal,r,hdr,None)}
fn prepare_mode_scene(journal:&Path,r:&Runner,hdr:Option<&linear::hdr_delivery::Settings>,scene_override:Option<Option<linear::scene_program::SceneProgram>>)->Result<Prepared>{
    let (doc, original, status)=commands::render_snapshot(journal)?;
    prepare_snapshot(doc,original,status,r,hdr,scene_override)
}
fn prepare_snapshot(doc:migration::Document,original:Project,status:commands::Status,r:&Runner,hdr:Option<&linear::hdr_delivery::Settings>,scene_override:Option<Option<linear::scene_program::SceneProgram>>)->Result<Prepared>{
    let seq=&doc.sequence;
    seq.validate()?;
    let clock=timebase::Clock::new(seq.profile.fps)?;clock.check_duration(seq.frames.try_into()?)?;
    if doc.effects.values().any(|e|!matches!(e.domain.as_str(),"roto_static_v1"|"raster_static_v1"|"contour_static_v1"|"motion_color_v1"|"color_program_v1"|"temporal_mask_v1"|"projective_placement_v1"|"graphic_matte_v1"|"title_style_v1"))||seq.tracks.iter().filter(|t|!matches!(t.role,Role::Video|Role::Graphics)).flat_map(|t|&t.items).any(|i|!i.effects.is_empty()) {
        return Err(err("Unsupported sequence-local effect; no style is silently dropped"));
    }
    let frames=seq.frames as u64;
    let (w,h)=(seq.profile.width,seq.profile.height);
    if dimensions(&original.profile)? != (w,h) {return Err(err("Profile differs from verified source project"))}
    // render_snapshot has already rebuilt and verified the baseline dependencies.
    let input_hash=doc.dependencies_sha256.clone();
    // Map identities to the verified original sources, not to arbitrary paths in a journal.
    let mut sources=BTreeMap::<String,&Shot>::new();
    for s in &original.shots {sources.entry(s.sha256.clone()).or_insert(s);}
    let mut assets=BTreeMap::new();
    let mut tracks=Vec::new();
    let mut dialogue=Vec::new();
    let mut style=Style::default();let mut groups=vec![];
    let cuts=crate::transitions::plan(&doc)?;style.bridges=cuts.bridges;
    if hdr.is_some(){if let Some(v)=std::env::var_os("EDIT_HDR_RENDER_PROVIDER"){style.render.provider=match v.to_str(){Some("cpu")=>linear::tiles::Provider::Cpu,Some("gpu")=>linear::tiles::Provider::Gpu,Some("auto")=>linear::tiles::Provider::Auto,_=>return Err(err("EDIT_HDR_RENDER_PROVIDER must be cpu, auto or gpu"))};}}
    let mut next=1u64;
    let mut music_count=0;
    let mut dialogue_tracks=0;
    let mut standalone_audio=!cuts.audio.is_empty();
    let mut latest=0;
    let mut video_count=0;
    let roles=crate::roles::Roles::load(&doc)?;
    let primitivas=super::primitivas::read(&doc)?;
    // Con τ aplicado, el diálogo lo estira la mezcla journalada
    // (WSOLA): la ruta legacy de shots no sabe hacerlo, así que el
    // audio es standalone y el freeze_reverse del plan sí puede
    // convivir con diálogo vinculado (su retime de audio existe).
    let estiramiento=super::primitivas::estiramiento(&doc)?;
    if estiramiento.is_some(){standalone_audio=true;}
    let mut geometry_cache=BTreeMap::new();
    for track in &seq.tracks {
        r.check()?;
        match track.role {
            Role::Video => {
                let mut clips=Vec::new();
                for i in &track.items {
                    let Source::Media(id)=&i.source else{return Err(err("Expected video media"))};
                    let s=sources.get(id).ok_or_else(||err("Unverified video source"))?;
                    let (at,n)=span(i)?;
                    let start:u64=i.source_range.start.ticks.try_into()?;
                    let duration=s.available.checked_mul(SPF).ok_or_else(||err("Source duration overflow"))?;
                    assets.entry(id.clone()).or_insert_with(||core::Asset{id:id.clone(),path:PathBuf::from(&s.path),map:core::ClipMap{schema:core::SCHEMA,hash:id.clone(),analyzer:"sequence-adapter".into(),duration,motion:vec![],scene_candidates:vec![],voice_candidates:vec![],has_audio:s.has_audio}});
                    if original.fit=="cover" {
                        let [sw,sh]=if let Some(v)=geometry_cache.get(id){*v}else{let v=source_geometry(r,Path::new(&s.path),hdr.is_none()&&original.assume_sdr)?;geometry_cache.insert(id.clone(),v);v};
                        let (zoom,position)=linear::framing::cover([sw,sh],[w,h],[0.5,0.5]);
                        style.layers.insert(next,Layer{zoom,position,..Default::default()});
                    }
                    if !i.effects.is_empty(){
                        if i.effects.len()>3{return Err(err("Only one mask, motion and grade per clip supported"))}
                        let mut domains=std::collections::BTreeSet::new();
                        for fx_id in &i.effects{
                        let fx=doc.effects.get(fx_id).ok_or("Missing clip effect")?;
                        if !domains.insert(if fx.domain=="motion_color_v1"{"motion"}else if fx.domain=="color_program_v1"{"color"}else{"mask"}){return Err(err("Duplicate effect family"))}
                        if fx.owner!=i.id||fx.digest!=key(&fx.parameters)?{return Err(err("Mask effect integrity mismatch"))}
                        let op:commands::Edit=serde_json::from_value(fx.parameters.clone())?;
                        match op{
                         ref op @ commands::Edit::SetProjectivePlacement{ref reference_sha256,ref quad,..} if fx.domain=="projective_placement_v1"=>{
                          commands::projective_binding(&doc,op)?;
                          let ref_shot=sources.get(reference_sha256).ok_or("Unverified placement reference")?;
                          let dims=if let Some(v)=geometry_cache.get(reference_sha256){*v}else{let v=source_geometry(r,Path::new(&ref_shot.path),hdr.is_none()&&original.assume_sdr)?;geometry_cache.insert(reference_sha256.clone(),v);v};
                          let q=quad.canvas(dims,[w,h],original.fit=="cover").ok_or("Projective placement outside fitted canvas")?;
                          style.layers.insert(next,Layer{projective:Some(q),..Default::default()});
                         },
                         commands::Edit::SetTemporalMask{id:owner,source_sha256,source_start,mask,..} if fx.domain=="temporal_mask_v1"=>{
                          if owner!=i.id||source_sha256!=*id||source_start!=i.source_range.start.ticks||!mask.valid()||mask.frames.len() as u64!=n{return Err(err("Temporal mask timing mismatch"))}
                          style.layers.entry(next).or_default().temporal_mask=Some(mask);
                         },
                         commands::Edit::SetColorProgram{id:owner,source_sha256,program} if fx.domain=="color_program_v1"=>{
                          if owner!=i.id||source_sha256!=*id{return Err(err("Grade source mismatch"))}
                          let compiled=program.compile(n)?;if compiled.is_hdr()!=hdr.is_some(){return Err(err("Grade domain differs from requested working space"))}
                          style.layers.entry(next).or_default().color_program=Some(compiled);
                         },
                         commands::Edit::SetMotion{id:owner,source_sha256,motion} if fx.domain=="motion_color_v1"=>{
                          if owner!=i.id||source_sha256!=*id{return Err(err("Motion source mismatch"))}
                          if motion.stabilization.as_ref().is_some_and(|s|s.start_sample!=start){return Err(err("Camera analysis origin changed"))}
                          motion.apply_at(style.layers.entry(next).or_default(),n,super::timeline_effects::content_frame(start,seq.profile.fps))?;
                         },
                         commands::Edit::SetRotoMask{id:owner,source_sha256,points_ppm,feather_ppm} if fx.domain=="roto_static_v1"=>{
                          if owner!=i.id||source_sha256!=*id{return Err(err("Mask source mismatch"))}
                          style.layers.entry(next).or_default().roto=Some(commands::mask_roto(&points_ppm,feather_ppm)?);
                         },
                         commands::Edit::SetContourMask{id:owner,source_sha256,loops_ppm} if fx.domain=="contour_static_v1"=>{
                          if owner!=i.id||source_sha256!=*id{return Err(err("Mask source mismatch"))}
                          let m=linear::raster_mask::ContourMask{loops_ppm};if m.prepare().is_none(){return Err(err("Invalid contour mask"))}
                          style.layers.entry(next).or_default().contour_mask=Some(m);
                         },
                         commands::Edit::SetRasterMask{id:owner,source_sha256,width,height,runs_hex} if fx.domain=="raster_static_v1"=>{
                          if owner!=i.id||source_sha256!=*id{return Err(err("Mask source mismatch"))}
                          let m=linear::raster_mask::RasterMask{width,height,runs_hex};if !m.valid(){return Err(err("Invalid raster mask"))}
                          style.layers.entry(next).or_default().raster_mask=Some(m);
                         },_=>return Err(err("Invalid clip effect"))
                        }
                        }
                    }
                    // Primitivas journaladas del clip: se consumen aquí o se
                    // rechazan; nunca se descartan en silencio.
                    for r in primitivas.iter().filter(|r|r.enabled&&r.item.as_deref()==Some(i.id.as_str())){
                        match r.clase.as_str(){
                            "keying"=>{
                                let l=style.layers.entry(next).or_default();
                                if l.keyer.is_some()||l.chroma.is_some(){return Err(err("Keying duplicado o en conflicto con chroma"))}
                                l.keyer=Some(serde_json::from_value(r.payload.clone())?);
                            }
                            "feather_mask"=>{
                                let l=style.layers.entry(next).or_default();
                                if l.feather_mask.is_some()||l.roto.is_some()||l.raster_mask.is_some()||l.contour_mask.is_some()||l.temporal_mask.is_some(){return Err(err("Máscara feather en conflicto con otra máscara del clip"))}
                                l.feather_mask=Some(serde_json::from_value(r.payload.clone())?);
                            }
                            "tracked_mask"=>{
                                let m:linear::tracked_mask::TrackedMask=serde_json::from_value(r.payload.clone())?;
                                if !m.valid()||m.steps.len() as u64!=n{return Err(err("Máscara trackeada no cubre el clip frame a frame"))}
                                let l=style.layers.entry(next).or_default();
                                if l.tracked_mask.is_some()||l.feather_mask.is_some()||l.roto.is_some()||l.raster_mask.is_some()||l.contour_mask.is_some()||l.temporal_mask.is_some(){return Err(err("Máscara trackeada en conflicto con otra máscara del clip"))}
                                l.tracked_mask=Some(m);
                            }
                            "stabilization"=>{
                                #[derive(serde::Deserialize)]
                                struct Estab{offsets:Vec<[i32;2]>,zoom_ppm:u32}
                                let e:Estab=serde_json::from_value(r.payload.clone())?;
                                let l=style.layers.entry(next).or_default();
                                if l.stabilization.is_some(){return Err(err("Estabilización duplicada: motion y primitiva"))}
                                l.stabilization=Some(linear::layer_fx::Stabilizer{start_sample:start,offsets:e.offsets,zoom_ppm:e.zoom_ppm});
                            }
                            "freeze_reverse"=>{
                                if estiramiento.is_none()&&i.linked_group.is_some()&&seq.tracks.iter().filter(|t|t.role==Role::Dialogue).flat_map(|t|&t.items).any(|a|a.linked_group==i.linked_group){return Err(err("Freeze/reverse con diálogo vinculado requiere retime de audio; separa el diálogo primero"))}
                                let ramp:linear::retime::Ramp=serde_json::from_value(r.payload.clone())?;
                                ramp.validate()?;
                                if style.retime.insert(next,ramp).is_some(){return Err(err("Retime duplicado"))}
                            }
                            // tracking: semilla+evidencia de análisis; la
                            // máscara resultante entra como temporal_mask.
                            // transition: ya consumida vía bridges.
                            _=>{}
                        }
                    }
                    if !roles.enabled(&i.id,&track.role){let l=style.layers.entry(next).or_default();l.opacity=0.;l.opacity_keys.clear();}
                    clips.push(core::Clip{id:next,asset_id:id.clone(),start_frame:at,frames:n,source_start:start,locked:i.locked});
                    next+=1; video_count+=1; latest=latest.max(at+n);
                }
                tracks.push(core::Track{id:tracks.len() as u64+1,kind:core::TrackKind::Video,clips});
            }
            Role::Dialogue => {
                dialogue_tracks+=usize::from(!track.items.is_empty());
                for i in &track.items {
                    if !roles.enabled(&i.id,&track.role)||roles.bus(&i.id,&track.role)!="dialogue"{standalone_audio=true;continue}
                    let Source::Media(id)=&i.source else{return Err(err("Expected dialogue media"))};
                    if i.linked_group.is_none(){if !media_ingestion::is_audio(&doc,id)?{return Err(err("Unlinked dialogue requires verified audio-only import"))}standalone_audio=true;continue}
                    let mut s=(**sources.get(id).ok_or_else(||err("Unverified dialogue source"))?).clone();
                    let (at,n)=span(i)?;
                    let start:u64=i.source_range.start.ticks.try_into()?;
                    let samples=clock.span(at,at+n)?;
                    if start%SPF!=0||samples%SPF!=0{standalone_audio=true;}
                    s.start=start/SPF; s.frames=samples/SPF; s.dialogue=true; s.title.clear();s.template="none".into();
                    dialogue.push((at,s));
                }
            }
            Role::Music => {
                for i in &track.items {
                    music_count+=1;
                    if !roles.enabled(&i.id,&track.role)||roles.bus(&i.id,&track.role)!="music"{standalone_audio=true;}
                    let Source::Loop(id)=&i.source else{return Err(err("Expected music loop"))};
                    if original.music.is_empty() || hash(Path::new(&original.music))?!=*id || span(i)?!=(0,frames) {
                        return Err(err("Music must be the verified original full-span loop"));
                    }
                }
            }
            Role::Graphics => {
                for i in &track.items {
                    if !roles.enabled(&i.id,&track.role){continue}
                    let Source::Composition(id)=&i.source else{return Err(err("Expected vector title"))};
                    let comp=&seq.compositions[id];
                    let owner=seq.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|v|v.id==comp.owner).ok_or_else(||err("Missing title owner"))?;
                    let Source::Media(asset)=&owner.source else{return Err(err("Missing title source"))};
                    let mut s=(**sources.get(asset).ok_or_else(||err("Unverified title source"))?).clone();
                    let (at,n)=span(i)?;
                    s.id=i.id.clone();s.frames=n;s.title=comp.text.clone();s.template=comp.template.clone();
                    let title_style=commands::title_style(&doc,&i.id)?;if (if title_style.is_some(){!(3..=600).contains(&n)}else{n<read_frames(&s.title)})||s.title.chars().count()>80||s.title.chars().any(char::is_control)||!matches!(s.template.as_str(),"rise"|"slide"|"center") {return Err(err("Unsupported title interval or template"))}
                    let before=style.motion.layers.len();
                    typography::append_styled(&original,&s,w,h,&mut style.motion,title_style.as_ref())?;
                    // Keyframes journalados del título, evaluados en
                    // τ(t) del clip dueño (freeze congela, reverse
                    // retrocede): sin título espacial se hornean en las
                    // capas locales; con título espacial la transformada
                    // animada entra en la malla (Animation), no se
                    // hornea en capas que la extrusión muestrea una vez.
                    let kf:Vec<_>=primitivas.iter().filter(|r|r.enabled&&r.clase=="title_keyframes"&&r.item.as_deref()==Some(i.id.as_str())).collect();
                    if kf.len()>1{return Err(err("Keyframes de título duplicados"))}
                    let mut kf_espacial=None;
                    if let Some(r)=kf.first(){
                        let keys:linear::title_keyframes::TitleKeyframes=serde_json::from_value(r.payload.clone())?;
                        let (owner_at,_)=span(owner)?;
                        let offset=at.checked_sub(owner_at).ok_or("Title starts before its owner clip")?;
                        let ramp=primitivas.iter().find(|p|p.enabled&&p.clase=="freeze_reverse"&&p.item.as_deref()==Some(owner.id.as_str())).map(|p|serde_json::from_value::<linear::retime::Ramp>(p.payload.clone())).transpose()?;
                        let tau0=ramp.as_ref().map_or(0.,|r|r.integral(offset as f64));
                        let tau_of=|f:u64|ramp.as_ref().map_or(f as f64,|r|r.integral((offset+f) as f64)-tau0);
                        if title_style.as_ref().is_some_and(|s|s.spatial.is_some()){
                            if !keys.valid(Some(n)){return Err(err("Keyframes de título espacial fuera de duración"))}
                            kf_espacial=Some((keys,(0..n).map(|f|(tau_of(f)*1000.).round() as i64).collect::<Vec<_>>()));
                        }else{
                            keys.apply_to_layers(&mut style.motion.layers[before..],n,tau_of)?;
                        }
                    }
                    for layer in &mut style.motion.layers[before..] {
                        if layer.end!=n {return Err(err("Title duration differs from its explicit range"))}
                        layer.start+=at; layer.end+=at;
                    }
                    if let Some(cfg)=title_style.as_ref().filter(|s|s.spatial.is_some()){let mut t=linear::spatial_title::Title::from_layers(&style.motion.layers[before..],cfg.spatial.as_ref().unwrap(),cfg.rgb,cfg.opacity)?;if let Some((keys,tau_milli))=kf_espacial.take(){t=t.with_tau(keys,tau_milli)?;}style.spatial_titles.push(t);for layer in &mut style.motion.layers[before..]{layer.opacity=douno_motion_graphics::Scalar::Constant(0.);}}
                    groups.push(super::graphic_pick::Binding{id:i.id.clone(),layers:before..style.motion.layers.len(),spatial:title_style.as_ref().filter(|s|s.spatial.is_some()).map(|_|style.spatial_titles.len()-1)});
                    for fx_id in &i.effects{let fx=doc.effects.get(fx_id).ok_or("Missing graphic matte")?;if fx.domain=="title_style_v1"{continue}if fx.owner!=i.id||fx.domain!="graphic_matte_v1"||fx.digest!=key(&fx.parameters)?{return Err(err("Invalid graphic effect"))}let op:commands::Edit=serde_json::from_value(fx.parameters.clone())?;commands::graphic_matte_binding(&doc,&op)?;let commands::Edit::SetGraphicMatte{mask,inside,first,..}=op else{return Err(err("Invalid graphic matte operation"))};let dims=if let Some(v)=geometry_cache.get(asset){*v}else{let v=source_geometry(r,Path::new(&s.path),hdr.is_none()&&original.assume_sdr)?;geometry_cache.insert(asset.clone(),v);v};style.graphic_mattes.push(linear::graphic_matte::GraphicMatte{layers:style.motion.layers[before..].iter().map(|l|l.id.clone()).collect(),start:u64::try_from(owner.timeline.start.ticks)?.checked_add(first).ok_or("Graphic matte range overflow")?,mask,source_size:dims.map(|v|v as u32),cover:original.fit=="cover",inside});}
                }
            }
        }
    }
    if video_count==0 || latest!=frames {return Err(err("Trailing video gap not yet supported by sequence delivery"))}
    if music_count!=usize::from(!original.music.is_empty()) {return Err(err("Music track differs from verified project"))}
    // The native look is a sequence-wide transform, not a per-shot transcode.
    let name=match original.look.as_str() {"neutral"=>None,"editorial"=>Some("editorial"),"vivid"=>Some("vivid"),"mono"=>Some("noir"),"warm"=>Some("golden"),_=>return Err(err("Unknown look"))};
    if let Some(name)=name {style.color_layers=linear::looks::catalog()?.into_iter().find(|p|p.id==name).ok_or_else(||err("Native look missing"))?.layers;}
    // Panel VFX · Motion: sólidos, plantillas y expresiones journaladas
    // se componen en la misma escena motion (preview = export).
    style.motion.layers.extend(super::panel::capas_de_registros(&primitivas,frames)?);
    // Escenas 3D journaladas: misma preparación preview/export.
    style.escenas3d.extend(super::panel3d::escenas_de_registros(&primitivas,frames)?);
    // Etapas finales de cuadro completo (mismo Engine en preview,
    // proof y entrega SDR): pipeline de color journalado, plugins
    // WASM journalados y splats con cámara interpolada por cuadro.
    // En entrega HDR PQ el pipeline (trim→SDR) y el plugin (contrato
    // RGB8 SDR) se abstienen nombrados: no se aplican ni se
    // descartan en silencio sobre el máster PQ. Los splats en HDR
    // conservan la escena horneada al ángulo inicial, declarado.
    style.pipeline_color=super::timeline_color::pipeline_render(&doc)?;
    style.plugins_wasm=super::plugin_wasm_journal::capas_de_registros(&primitivas,frames)?;
    style.composiciones=super::comp_espacial::composiciones_de_registros(&primitivas,frames)?;
    if hdr.is_some()&&(style.pipeline_color.is_some()||!style.plugins_wasm.is_empty()||!style.composiciones.is_empty()){
        return Err(err("Pipeline de color/plugin WASM journalados son etapas finales SDR; la entrega HDR PQ se abstiene nombrándolo: entrega SDR o retira la etapa del montaje"));
    }
    if hdr.is_some(){
        for r in primitivas.iter().filter(|r|r.enabled&&r.clase=="splats"){
            let pieza:super::superficie_splats::PiezaSplats=serde_json::from_value(r.payload.clone())?;
            style.escenas3d.push(super::superficie_splats::escena_de_pieza(&pieza)?);
        }
    }else{
        style.capas_splats=super::superficie_splats::capas_de_registros(&primitivas,frames)?;
    }
    let adjustment_layers=super::timeline_color::layers(&doc)?;if hdr.is_some()&&!adjustment_layers.is_empty(){return Err(err("Timeline adjustment layers currently require SDR"))}style.color_layers.extend(adjustment_layers);super::timeline_color::film(&doc)?.apply(&mut style)?;super::timeline_color::apply_cameras(&doc,&mut style)?;
    style.scene_program=match scene_override{Some(p)=>p,None=>super::timeline_color::scene(&doc)?};style.validate()?;if let Some(cfg)=hdr{linear::hdr_pipeline::check_style(cfg,&style)?;}
    let timeline=core::Project{schema:core::SCHEMA,seed:0,tone:original.tone.clone(),profile:seq.profile.clone(),music:PathBuf::new(),music_map:core::MusicMap{schema:core::SCHEMA,hash:String::new(),analyzer:"sequence-adapter".into(),sample_rate:core::SR,duration:0,bpm:None,confidence:0.,meter_candidate:None,beats:vec![],energy:vec![],sections:vec![]},assets:assets.into_values().collect(),tracks,commands:vec![],notes:vec![],params:Default::default()};
    // Reject ambiguous audio start timestamps rather than quietly shifting dialogue.
    if !dialogue.is_empty() {
        let e=if let Some(cfg)=hdr{linear::Engine::new_hdr(&timeline,&style,linear::budget_default(),cfg)?}else{linear::Engine::new_tiled(&timeline,&style,None,linear::budget_default(),original.assume_sdr)?};
        for (_,s) in &dialogue {if e.audio_aligned(&s.sha256)!=Some(true){return Err(err("Dialogue source A/V origins differ or are unknown; conform or sync explicitly"))}}
    }
    let mezcla_journal=super::mezcla_cues::mezcla(&doc)?;
    let cues_journal=super::mezcla_cues::cues(&doc)?;
    let pista=super::primitivas::pista_subtitulos(&doc)?;
    Ok(Prepared{groups,timeline,style,original,dialogue,dialogue_tracks,standalone_audio,status,frames,input_hash,mezcla_journal,cues_journal,pista})
}
pub fn proof(journal:&Path,frame:u64,side:u32,out:&Path,r:&Runner)->Result<Value>{
    let p=prepare(journal,r)?;
    if out.exists()||frame>=p.frames{return Err(err("New proof path and frame inside sequence required"))}
    let stage=Temp::new(parent(out))?;
    let path=stage.0.join("proof.ppm");
    let report=linear::proof::frame(&p.timeline,&p.style,frame,side,linear::budget_default(),p.original.assume_sdr,&path)?;
    if fingerprint(&p.original)?!=p.input_hash{return Err(err("Dependencies changed during proof"))}
    fs::hard_link(path,out)?;
    Ok(json!({"revision":p.status.revision,"document_sha256":p.status.document_sha256,"proof":report}))
}
pub fn render(journal:&Path,out:&Path,cache:&Path,r:&Runner,budget_mib:u64)->Result<Value>{
    if out.exists()||out.extension().and_then(|v|v.to_str())!=Some("mp4")||!(64..=32768).contains(&budget_mib){return Err(err("New MP4 and valid cache budget required"))}
    render_checked(journal,out,cache,r,budget_mib,None)
}
pub fn render_checked(journal:&Path,out:&Path,cache:&Path,r:&Runner,budget_mib:u64,expected:Option<(u64,String)>)->Result<Value>{render_mode(journal,out,cache,r,budget_mib,expected,None,None)}
pub fn render_hdr(journal:&Path,out:&Path,cache:&Path,r:&Runner,budget_mib:u64,cfg:&linear::hdr_delivery::Settings)->Result<Value>{render_mode(journal,out,cache,r,budget_mib,None,Some(cfg),None)}
pub fn render_hdr_checked(journal:&Path,out:&Path,cache:&Path,r:&Runner,budget_mib:u64,cfg:&linear::hdr_delivery::Settings,expected:(u64,String))->Result<Value>{render_mode(journal,out,cache,r,budget_mib,Some(expected),Some(cfg),None)}
/// Opt-in SDR MP4 delivery using the real native graph; legacy export remains available.
pub fn render_mixed(journal:&Path,out:&Path,cache:&Path,r:&Runner,budget_mib:u64,mix:&sequence_audio::Mix,blocks:&Path,block_budget_mib:u64)->Result<Value>{
    render_mode(journal,out,cache,r,budget_mib,None,None,Some((mix,blocks,block_budget_mib)))
}
/// Studio full-program delivery. Monitor solo and WAV stem selection must
/// never leak into an MP4. Both color paths bind the same audio snapshot.
pub fn render_program(
    journal: &Path, out: &Path, cache: &Path, r: &Runner, budget_mib: u64,
    mix: &sequence_audio::Mix, blocks: &Path, block_budget_mib: u64,
    hdr: Option<&linear::hdr_delivery::Settings>, expected: (u64, String),
) -> Result<Value> {
    if let Some(cfg) = hdr {
        cfg.validate()?;
        if cfg.mode != "pq" || cfg.white_nits > cfg.peak_nits {
            return Err(err("HDR requires PQ and diffuse white at or below peak"));
        }
    }
    let mut program = mix.clone();
    program.stem_role = None;
    for track in program.tracks.values_mut() {
        track.solo = false;
    }
    render_mode(journal, out, cache, r, budget_mib, Some(expected), hdr,
        Some((&program, blocks, block_budget_mib)))
}
/// SRT + idioma + informe de subtítulos para el mux MP4, desde el
/// journal de esta revisión. `None` si no hay cues ni pista.
fn subtitulos_para_mp4(p:&Prepared)->Result<Option<(String,String,Value)>>{
    if let Some(cues)=&p.cues_journal{
        let (srt,muxados,excluidos,recortados,error)=super::mezcla_cues::srt_de_cues(cues,p.timeline.profile.fps,p.frames as i64)?;
        if muxados==0{
            return Ok(Some((String::new(),"und".into(),json!({"ruta":"pista_mov_text","origen":"cues_escritorio_journal","cues":0,"excluidos_fuera_de_secuencia":excluidos,"nota":"todos los cues caen fuera de la secuencia: sin pista en el MP4, declarado"}))));
        }
        let mut perdidas=vec!["texto plano y tiempos: el panel no guarda estilo por cue".to_string()];
        if p.pista.is_some(){perdidas.push("la pista aprobada del documento no se muxea: esta ruta lleva una sola pista y mandan los cues de escritorio journalados".into());}
        return Ok(Some((srt,"und".into(),json!({"ruta":"pista_mov_text","origen":"cues_escritorio_journal","cues":muxados,"excluidos_fuera_de_secuencia":excluidos,"recortados_al_fin":recortados,"error_max_muestras_48k":error,"precision_contenedor_ms":1,"perdidas_declaradas":perdidas}))));
    }
    if let Some(guardada)=&p.pista{
        let (srt,perdidas,error)=super::primitivas::srt_de_pista_para_entrega(&guardada.pista)?;
        let idioma=guardada.pista.idioma.as_deref().filter(|i|(2..=3).contains(&i.len())&&i.bytes().all(|b|b.is_ascii_alphabetic())).unwrap_or("und").to_string();
        return Ok(Some((srt,idioma,json!({"ruta":"pista_mov_text","origen":"pista_aprobada_journal","registro":guardada.origen,"digest":guardada.digest,"cues":guardada.pista.cues.len(),"error_max_muestras_48k":error,"precision_contenedor_ms":1,"perdidas_declaradas":perdidas}))));
    }
    Ok(None)
}
fn render_mode(journal:&Path,out:&Path,cache:&Path,r:&Runner,budget_mib:u64,expected:Option<(u64,String)>,hdr:Option<&linear::hdr_delivery::Settings>,native:Option<(&sequence_audio::Mix,&Path,u64)>)->Result<Value>{
    if out.exists()||out.extension().and_then(|v|v.to_str())!=Some("mp4")||!(64..=32768).contains(&budget_mib){return Err(err("New MP4 and valid cache budget required"))}
    let p=prepare_mode(journal,r,hdr)?;
    if (p.dialogue_tracks>1||p.standalone_audio||p.timeline.profile.fps!=core::Rational::FPS_30)&&native.is_none(){return Err(err("Non-30fps, standalone audio or multiple dialogue tracks require sequence-render-mixed; legacy path refused"))}
    if expected.is_some_and(|(rev,hash)|rev!=p.status.revision||hash!=p.status.document_sha256){return Err(err("Journal changed; reload before delivery"))}
    let clock=timebase::Clock::new(p.timeline.profile.fps)?;let samples=clock.boundary(p.frames)?;
    let scratch=Temp::new(parent(out))?;let t=&scratch.0;
    // La mezcla journalada manda en el MP4: si el documento trae
    // mezcla de escritorio, la ruta nativa debe renderizar esa y no
    // otra en silencio (el escritorio la journala antes de exportar;
    // una mezcla explícita distinta se abstiene con motivo). La ruta
    // legacy no sabe aplicarla: también se abstiene.
    let mezcla_origen=match (&p.mezcla_journal,&native){
        (Some(journal),Some((mix,_,_)))=>{
            let sin_solo=|m:&sequence_audio::Mix|{let mut m=super::mezcla_cues::mezcla_canonica(m);for t in m.tracks.values_mut(){t.solo=false;}m};
            if serde_json::to_value(sin_solo(journal))?!=serde_json::to_value(sin_solo(mix))?{
                return Err(err("Abstención de export: la mezcla pedida difiere de la journalada en el documento; guarda la mezcla en el montaje (journal) o retira la journalada, no se exporta otra en silencio"));
            }
            "journal"
        }
        (Some(_),None)=>return Err(err("Abstención de export: el documento trae mezcla journalada y la ruta legacy no la aplica; usa la entrega con mezcla (sequence-render-mixed / Exportar MP4 del escritorio)")),
        (None,Some(_))=>"explicita_sin_journal",
        (None,None)=>"legacy_sin_mezcla_journalada",
    };
    let mut native_report=None;
    if let Some((mix,blocks,budget))=native{
        let mut mix=mix.clone();
        if mix.expected_revision.is_some_and(|v|v!=p.status.revision)||mix.expected_document_sha256.as_ref().is_some_and(|v|v!=&p.status.document_sha256){return Err(err("Stale native mix controls"))}
        mix.expected_revision=Some(p.status.revision);mix.expected_document_sha256=Some(p.status.document_sha256.clone());
        let rep=sequence_audio::render_cached(journal,&t.join("master.raw"),cache,0,samples,&mix,r,budget_mib,blocks,budget)?;
        if rep["input_sha256"].as_str()!=Some(p.input_hash.as_str()){return Err(err("Native mix source identity differs from video"))}
        native_report=Some(rep);
    }
    // The native mixer owns its cache lock only during audio preparation.
    let _lock=Lock::new(cache)?;
    let cache=fs::canonicalize(cache)?;
    let (w,h)=(p.timeline.profile.width,p.timeline.profile.height);
    // Keep a single compositor and encoder for the entire authored timeline.
    let informe_etapas=if let Some(cfg)=hdr{connector::encode_hdr_timeline(&p.timeline,&p.style,p.frames,t,r,cfg)?;}else{connector::encode_timeline(&p.timeline,&p.style,p.original.assume_sdr,p.frames,t,r)?;};
    verify(r,&t.join("video.mp4"),p.frames,w,h)?;
    let mut hits=0usize;
    let mut norm=if let Some(rep)=&native_report{
        hits=rep["source_cache_hits"].as_u64().unwrap_or(0) as usize;
        json!({"status":"native_mix_no_legacy_normalization"})
    }else{
    let mut pcm=File::create(t.join("dialogue.raw"))?;
    pcm.set_len(samples*8)?; // zero-filled gaps, no unbounded RAM buffer
    let provider=key(&r.run(&env::var("DOUNO_FFMPEG").unwrap_or_else(|_|"ffmpeg".into()),&ss(&["-version"]),None)?.0)?;
    let noise_hash=if p.original.room_tone.is_empty(){String::new()}else{hash(Path::new(&p.original.room_tone))?};
    let mut dly=None;
    for (at,s) in &p.dialogue {
        r.check()?;
        let unit=Temp::new(t)?;
        let (raw,hit)=audio_mix::cached_shot(&p.original,s,&cache,budget_mib*MIB,&provider,&noise_hash,&unit.0,r,&mut dly)?;
        pcm.seek(SeekFrom::Start(at*SPF*8))?;
        let n=io::copy(&mut File::open(raw)?,&mut pcm)?;
        if n!=s.frames*SPF*8{return Err(err("Dialogue sample count differs"))}
        hits+=usize::from(hit);
    }
    if pcm.metadata()?.len()!=samples*8{return Err(err("Dialogue timeline exceeds duration"))}
    drop(pcm);
    audio_mix::master(&p.original,p.frames,t,r)?};
    let audio_channels=native_report.as_ref().and_then(|rep|rep["channels"].as_u64()).unwrap_or(2);
    if !matches!(audio_channels,2|6){return Err(err("Master PCM channel count unsupported"))}
    if fs::metadata(t.join("master.raw"))?.len()!=samples*audio_channels*4{return Err(err("Master PCM length mismatch"))}
    // Codificación AAC del PCM nativo: FFmpeg solo codifica/muxa, la
    // mezcla ya viene del BusGraph (5.1(side) si el mix es 5.1).
    // Subtítulos del journal como pista mov_text (ruta real de este
    // mux: el vídeo va en copy, quemarlos exigiría recomponer; la
    // pista lleva texto y tiempos, declarado en el informe). Los
    // cues de escritorio mandan sobre la pista aprobada si conviven
    // (una sola pista en esta ruta), también declarado.
    let subtitulos=subtitulos_para_mp4(&p)?;
    let (ac,layout,bitrate)=if audio_channels==6{("6","5.1(side)","384k")}else{("2","stereo","192k")};
    let mut args=ss(&["-i","video.mp4","-f","f32le","-ar","48000","-ac",ac,"-channel_layout",layout,"-i","master.raw"]);
    let con_pista=subtitulos.as_ref().is_some_and(|(srt,_,_)|!srt.is_empty());
    if con_pista{
        fs::write(t.join("subtitulos.srt"),&subtitulos.as_ref().unwrap().0)?;
        args.extend(ss(&["-i","subtitulos.srt"]));
    }
    args.extend(ss(&["-map","0:v:0","-map","1:a:0"]));
    if con_pista{
        let idioma=&subtitulos.as_ref().unwrap().1;
        args.extend(ss(&["-map","2:s:0","-c:s","mov_text","-metadata:s:s:0",&format!("language={idioma}")]));
    }
    args.extend(ss(&["-c:v","copy","-c:a","aac","-b:a",bitrate,"-movflags","+faststart","final.mp4"]));
    r.ff(args,Some(t),false)?;
    let finalp=t.join("final.mp4");
    let info=verify(r,&finalp,p.frames,w,h)?;
    let subtitulos_informe=match &subtitulos{
        Some((_,_,informe)) if con_pista=>{
            let stream=info["streams"].as_array().and_then(|a|a.iter().find(|s|s["codec_type"]=="subtitle"))
                .ok_or("MP4 sin pista de subtítulos tras muxear mov_text")?;
            if stream["codec_name"]!="mov_text"{return Err(err(format!("Pista de subtítulos no es mov_text: {stream}")))}
            let mut informe=informe.clone();
            informe["codec_verificado"]="mov_text".into();
            informe
        }
        Some((_,_,informe))=>informe.clone(),
        None=>json!({"ruta":"sin_subtitulos_en_journal","cues":0}),
    };
    if hdr.is_some(){let v=stream(&info,"video")?;if v["color_primaries"]!="bt2020"||v["color_space"]!="bt2020nc"||v["color_transfer"]!="smpte2084"||v["pix_fmt"]!="yuv420p10le"||v["color_range"]!="tv"{return Err(err(format!("HDR final tags invalid: {v}")))}}
    if hdr.is_none(){let v=stream(&info,"video")?;if v["color_primaries"]!="bt709"||v["color_space"]!="bt709"||v["color_transfer"]!="bt709"||v["color_range"]!="tv"{return Err(err(format!("SDR final tags invalid: {v}")))}}
    let period=f64::from(clock.rate.den)/f64::from(clock.rate.num);let dur=p.frames as f64*period;
    let video=stream(&info,"video")?;let (rn,rd)=video["avg_frame_rate"].as_str().and_then(|s|s.split_once('/')).ok_or("Missing encoded frame rate")?;if core::Rational::new(rn.parse()?,rd.parse()?)?.reduced()!=clock.rate{return Err(err("Encoded rate differs from sequence"))}
    let vd=num(&video["duration"]).ok_or_else(||err("Missing video duration"))?;
    let audio_stream=stream(&info,"audio")?;
    let ad=num(&audio_stream["duration"]).ok_or_else(||err("Missing audio duration"))?;
    if (vd-dur).abs()>period+0.002||(ad-dur).abs()>0.04{return Err(err("Audio/video duration mismatch"))}
    if audio_stream["channels"].as_u64()!=Some(audio_channels)||audio_stream["sample_rate"]!="48000"{return Err(err(format!("Final audio channels/layout mismatch: {audio_stream}")))}
    let audio_layout=audio_stream["channel_layout"].as_str().unwrap_or("").to_string();
    if audio_channels==6&&!audio_layout.contains("5.1"){return Err(err(format!("Final 5.1 layout not verified: {audio_layout}")))}
    if norm["status"]=="applied" {
        let m=loud(r,&finalp)?;let l=num(&m["input_i"]);let tp=num(&m["input_tp"]);
        norm=json!({"status":if l.is_some_and(|x|(x+16.).abs()<=1.)&&tp.is_some_and(|x|x<=-1.3){"verified"}else{"outside_target"},"output_lufs":l,"output_dbtp":tp});
    }
    r.check()?;
    if fingerprint(&p.original)?!=p.input_hash{return Err(err("Dependencies changed during delivery"))}
    let sha=hash(&finalp)?;
    let pcm_sha=hash(&t.join("master.raw"))?;
    if let Some(rep)=&native_report{
        if sequence_audio::output_sha256(&rep)!=Some(pcm_sha.as_str()){return Err(err("Native PCM master hash mismatch"))}
        let current=commands::status(journal)?;
        if current.revision!=p.status.revision||current.document_sha256!=p.status.document_sha256{return Err(err("Journal changed during native MP4 export"))}
    }
    r.check()?;fs::hard_link(finalp,out)?;
    Ok(json!({"revision":p.status.revision,"document_sha256":p.status.document_sha256,"input_sha256":p.input_hash,"frames":p.frames,"fps":clock.rate,"samples_per_channel":samples,"video_tracks":p.timeline.tracks.len(),"dialogue_tracks":p.dialogue_tracks,"audio_cache_hits":hits,"sha256":sha,"master_pcm_sha256":pcm_sha,"normalization":norm,"audio_provider":if native_report.is_some(){"native_range_graph"}else{"native_bus_graph_premix"},"audio_channels":audio_channels,"audio_layout":audio_layout,"mezcla_origen":mezcla_origen,"subtitulos":subtitulos_informe,"native_mix":native_report,"etapas_finales":informe_etapas,"provider":if hdr.is_some(){"native_pq_sequence_cpu"}else{"native_sdr_sequence_cpu"},"hdr_settings":hdr,"color_tags_verified":true,"color_tags":{"primaries":video["color_primaries"],"transfer":video["color_transfer"],"matrix":video["color_space"],"range":video["color_range"],"pixel_format":video["pix_fmt"]}}))
}

/// Prepare exactly the revision requested by the monitor; never display a newer revision under an old label.
pub(crate) fn prepare_preview(journal:&Path, revision:u64, document_hash:&str)->Result<(core::Project,Style,bool)>{
 let p=prepare(journal,&Runner::default())?;
 if p.status.revision!=revision||p.status.document_sha256!=document_hash{return Err(err("Journal changed; reload the timeline"))}
 Ok((p.timeline,p.style,p.original.assume_sdr))
}

/// Clip-level A/B preview uses the same validation and layer compilation as
/// delivery. The trial document never reaches commit or the source registry.
pub(crate) fn prepare_clip_draft(journal:&Path,revision:u64,document_hash:&str,edit:&commands::Edit)
 ->Result<(core::Project,Style,bool,Vec<super::graphic_pick::Binding>)>{
 let (doc,original,status)=commands::render_snapshot(journal)?;
 if status.revision!=revision||status.document_sha256!=document_hash{
  return Err(err("Stale clip draft; reload timeline"))
 }
 if !matches!(edit,commands::Edit::SetMotion{..}|commands::Edit::SetColorProgram{..}|commands::Edit::SetTimelineColor{..}|commands::Edit::SetTransition{..}){
  return Err(err("Expected clip motion, SDR color or transition"))
 }
 let trial=commands::apply(&doc,std::slice::from_ref(edit))?;
 let p=prepare_snapshot(trial,original,status,&Runner::default(),None,None)?;
 let now=commands::status(journal)?;
 if now.revision!=revision||now.document_sha256!=document_hash{
  return Err(err("Clip changed during preview"))
 }
 Ok((p.timeline,p.style,p.original.assume_sdr,p.groups))
}

/// Render-only edit on a verified immutable revision. No journal writes or undo entries.
pub(crate) fn prepare_graphic_draft(journal:&Path,revision:u64,document_hash:&str,edit:&commands::Edit)->Result<(core::Project,Style,bool,Vec<super::graphic_pick::Binding>)>{
 let (mut doc,original,status)=commands::render_snapshot(journal)?;
 if status.revision!=revision||status.document_sha256!=document_hash{return Err(err("Stale graphic draft; reload timeline"))}
 let commands::Edit::SetTitleStyle{id,style}=edit else{return Err(err("Graphic draft requires one title style"))};
 let unchanged=commands::title_style(&doc,id)?.as_ref().is_some_and(|old|serde_json::to_value(old).ok()==serde_json::to_value(style).ok());
 if !unchanged{doc=commands::apply(&doc,std::slice::from_ref(edit))?;}
 let p=prepare_snapshot(doc,original,status,&Runner::default(),None,None)?;
 Ok((p.timeline,p.style,p.original.assume_sdr,p.groups))
}

pub(crate) fn prepare_visual_preview(journal:&Path,revision:u64,document_hash:&str)->Result<(core::Project,Style,bool,Vec<super::graphic_pick::Binding>)>{let p=prepare(journal,&Runner::default())?;if p.status.revision!=revision||p.status.document_sha256!=document_hash{return Err(err("Journal changed; reload timeline"))}Ok((p.timeline,p.style,p.original.assume_sdr,p.groups))}

pub(crate) fn prepare_video_solo(journal:&Path,revision:u64,hash:&str,track:&str)->Result<(core::Project,Style,bool,Vec<super::graphic_pick::Binding>)>{
 let v=commands::view(journal)?;if v.status.revision!=revision||v.status.document_sha256!=hash{return Err(err("Journal changed; reload Solo"))}
 let pos=v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video).position(|t|t.id==track).ok_or("Unknown Solo video track")?;
 let(mut p,mut style,assume,_)=prepare_visual_preview(journal,revision,hash)?;
 if pos>=p.tracks.len(){return Err(err("Solo track mapping mismatch"))}
 for (i,t) in p.tracks.iter_mut().enumerate(){if i!=pos{t.clips.clear();}}
 let used:std::collections::BTreeSet<_>=p.tracks.iter().flat_map(|t|&t.clips).map(|c|c.id).collect();
 style.layers.retain(|id,_|used.contains(id));style.clip_groups.retain(|id,_|used.contains(id));style.retime.retain(|id,_|used.contains(id));style.motion=Default::default();style.graphic_mattes.clear();style.spatial_titles.clear();
 style.validate()?;Ok((p,style,assume,vec![]))
}
pub(crate) fn prepare_hdr_monitor(journal:&Path,revision:u64,document_hash:&str)->Result<(core::Project,Style,bool)>{
 let p=prepare_mode(journal,&Runner::default(),Some(&linear::hdr_delivery::Settings::default()))?;
 if p.status.revision!=revision||p.status.document_sha256!=document_hash{return Err(err("Journal changed; reload HDR monitor"))}
 Ok((p.timeline,p.style,false))
}
/// Portable probe of the exact native monitor packet and seek route. Does not call Present.
pub fn hdr_monitor_probe(journal:&Path,out:&Path,frames:&[u64],r:&Runner)->Result<Value>{
 if out.exists()||frames.is_empty()||frames.len()>32{return Err(err("New monitor probe directory and 1–32 frames required"))}
 let cfg=linear::hdr_delivery::Settings::default();let p=prepare_mode(journal,r,Some(&cfg))?;
 if frames.iter().any(|f|*f>=p.frames){return Err(err("Monitor probe frame outside sequence"))}
 let mut engine=linear::Engine::new_hdr_monitor(&p.timeline,&p.style,linear::budget_default(),&cfg)?;
 let t=std::time::Instant::now();let stage=Temp::new(parent(out))?;let mut bytes=Vec::new();let mut records=Vec::new();
 for (i,&frame) in frames.iter().enumerate(){
  engine.hdr_pq10(frame,&mut bytes,&||r.check().is_err())?;
  let name=format!("frame-{i}.pq10");let file=stage.0.join(&name);fs::write(&file,&bytes)?;
  records.push(json!({"frame":frame,"file":name,"sha256":hash(&file)?,"bytes":bytes.len()}));
 }
 engine.verify_sources()?;if fingerprint(&p.original)?!=p.input_hash{return Err(err("Monitor probe sources changed"))}
 let status=commands::status(journal)?;if status.revision!=p.status.revision||status.document_sha256!=p.status.document_sha256{return Err(err("Monitor probe revision changed"))}
 let report=json!({"scope":"native PQ10 packet only; not physical presentation","revision":p.status.revision,"width":engine.width,"height":engine.height,"decoder_opens":engine.opens,"elapsed_ms":t.elapsed().as_millis(),"frames":records});
 save_new(&stage.0.join("report.json"),&report)?;fs::rename(&stage.0,out)?;Ok(report)
}
/// Portable execution of the exact interactive capture and resident sink
/// contract, with a CPU oracle; no claim about physical GPU presentation.
pub fn chromium_monitor_probe(journal:&Path,q:&chromium_layers::Request,exe:&Path,out:&Path,r:&Runner)->Result<Value>{
 use linear::{tiles::{HdrSurfaceSink,Region},compositor::{Pixel,Blend}};
 struct Oracle{width:usize,cfg:linear::hdr_delivery::Settings,region:Option<Region>,pixels:Vec<Pixel>,out:Vec<u8>}
 impl HdrSurfaceSink for Oracle{
  fn begin_tile(&mut self,r:Region)->Result<()>{self.region=Some(r);self.pixels.resize(r.w*r.h,Pixel::default());self.pixels.fill(Pixel{rgb:[0.;3],a:1.});Ok(())}
  fn layer(&mut self,p:&[Pixel])->Result<()>{if p.len()!=self.pixels.len(){return Err(err("Oracle tile mismatch"))}for(a,b)in p.iter().zip(&mut self.pixels){*b=a.over(*b,Blend::Normal)}Ok(())}
  fn end_tile(&mut self)->Result<()>{let r=self.region.take().ok_or("Missing oracle tile")?;for y in 0..r.h{for x in 0..r.w{let i=((r.y+y)*self.width+r.x+x)*4;self.out[i..i+4].copy_from_slice(&linear::hdr_pipeline::pq10_word(self.pixels[y*r.w+x].rgb,&self.cfg).to_le_bytes());}}Ok(())}
 }
 if out.exists()||q.frames.len()>32{return Err(err("New probe output and <=32 requested frames required"))}
 let(doc,_,status)=commands::render_snapshot(journal)?;
 let scene=chromium_layers::Configured::new(q.clone(),&doc,status.revision,&status.document_sha256,exe)?;
 let cfg=linear::hdr_delivery::Settings::default();let mut p=prepare_mode(journal,r,Some(&cfg))?;p.style.render.provider=linear::tiles::Provider::Cpu;
 if p.status.revision!=status.revision||p.status.document_sha256!=status.document_sha256{return Err(err("Changed interactive revision"))}
 let mut browser=chromium_layers::DeliveryWindows::interactive(&scene)?;
 let mut engine=linear::Engine::new_hdr_monitor(&p.timeline,&p.style,linear::budget_default(),&cfg)?;
 let transform=linear::hdr_pipeline::BrowserTransform::new(cfg.white_nits)?;
 let stage=Temp::new(parent(out))?;let mut packed=Vec::new();let mut records=vec![];let mut seen=BTreeMap::new();
 let mut oracle=Oracle{width:q.width as usize,cfg:cfg.clone(),region:None,pixels:vec![],out:vec![0;q.width as usize*q.height as usize*4]};
 for (i,&frame) in q.frames.iter().enumerate(){
  let raw=browser.frame(frame,r)?;let bands:Vec<_>=scene.anchors.iter().map(|(anchor,index)|(*anchor,raw[*index].as_slice())).collect();
  engine.hdr_surface_bands(frame,&bands,&transform,&mut oracle,&||r.check().is_err())?;
  engine.hdr_pq10_bands(frame,&bands,&transform,&mut packed,&||r.check().is_err())?;
  if oracle.out!=packed{return Err(err(format!("Interactive surface parity mismatch at {frame}")))}
  let digest=format!("{:x}",Sha256::digest(&packed));if let Some(previous)=seen.insert(frame,digest.clone()){if previous!=digest{return Err(err("Interactive repeated frame differs"))}}
  let name=format!("frame-{i}.pq10");fs::write(stage.0.join(&name),&packed)?;
  records.push(json!({"frame":frame,"file":name,"sha256":digest,"bytes":packed.len(),"sample_start":timebase::Clock::new(doc.sequence.profile.fps)?.boundary(frame)?}));
 }
 browser.verify()?;engine.verify_sources()?;let(_,_,end)=commands::render_snapshot(journal)?;
 if end.revision!=status.revision||end.document_sha256!=status.document_sha256||fingerprint(&p.original)?!=p.input_hash{return Err(err("Interactive probe identity changed"))}
 let report=json!({"scope":"real Chromium CDP, exact CPU resident-sink parity; not physical GPU","scene_sha256":scene.scene_sha,"chromium":browser.receipt(),"width":q.width,"height":q.height,"frames":records,"exact_surface_parity":true});
 save_new(&stage.0.join("report.json"),&report)?;fs::rename(&stage.0,out)?;Ok(report)
}
pub fn proof_hdr(journal:&Path,frame:u64,out:&Path,r:&Runner,cfg:&linear::hdr_delivery::Settings)->Result<Value>{
 let p=prepare_mode(journal,r,Some(cfg))?;if out.exists()||frame>=p.frames{return Err(err("New proof and valid frame required"))}
 let mut e=linear::Engine::new_hdr(&p.timeline,&p.style,linear::budget_default(),cfg)?;
 let stage=Temp::new(parent(out))?;let path=stage.0.join("proof.ppm");e.frame_file(frame,&path)?;
 e.verify_sources()?;if fingerprint(&p.original)?!=p.input_hash{return Err(err("Dependencies changed"))}fs::hard_link(&path,out)?;
 Ok(json!({"revision":p.status.revision,"document_sha256":p.status.document_sha256,"frame":frame,"view":"SDR tone-mapped proof of PQ master, not calibrated HDR display","hdr_settings":cfg}))
}

/// Source raster proof associated with an immutable journal revision and local clip frame.
pub(crate) fn mask_source(journal:&Path,item:&str,frame:u64,r:&Runner)->Result<(commands::Status,String,usize,usize,Vec<u8>)>{
 let (doc,original,status)=commands::render_snapshot(journal)?;
 let i=doc.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|i|i.id==item).ok_or("Unknown mask item")?;
 if i.locked||frame>=span(i)?.1{return Err(err("Unlocked item and in-range local frame required"))}
 let Source::Media(id)=&i.source else{return Err(err("Expected source media"))};
 let s=original.shots.iter().find(|s|s.sha256==*id).ok_or("Unverified source")?;
 let duration=s.available.checked_mul(SPF).ok_or("Source duration overflow")?;
 let start:u64=i.source_range.start.ticks.try_into()?;
 let clock=timebase::Clock::new(doc.sequence.profile.fps)?;let at:u64=i.timeline.start.ticks.try_into()?;let sample=start.checked_add(clock.span(at,at.checked_add(frame).ok_or("Frame overflow")?)?).ok_or("Sample overflow")?;
 let asset=core::Asset{id:id.clone(),path:PathBuf::from(&s.path),map:core::ClipMap{schema:core::SCHEMA,hash:id.clone(),analyzer:"mask-source".into(),duration,motion:vec![],scene_candidates:vec![],voice_candidates:vec![],has_audio:s.has_audio}};
 let (w,h,ppm)=linear::tracking::source_raster(&asset,sample,original.assume_sdr,&||r.check().is_err())?;
 let now=commands::status(journal)?;if now.revision!=status.revision||now.document_sha256!=status.document_sha256{return Err(err("Journal changed during mask proof"))}
 Ok((status,id.clone(),w,h,ppm))
}
pub fn mask_source_proof(journal:&Path,item:&str,frame:u64,out:&Path,r:&Runner)->Result<Value>{
 let (status,sha,w,h,ppm)=mask_source(journal,item,frame,r)?;
 let tmp=Temp::new(parent(out))?;let file=tmp.0.join("source.ppm");fs::write(&file,&ppm)?;fs::hard_link(&file,out)?;
 Ok(json!({"revision":status.revision,"document_sha256":status.document_sha256,"source_sha256":sha,"grid":[w,h],"input_a_sha256":format!("{:x}",Sha256::digest(&ppm)),"item":item,"frame":frame,"coordinates":"untransformed source raster"}))
}
/// A provider polygon is bound to exact decoded source bytes. Explicit hold makes
/// this a static mask across the entire clip; no implicit temporal propagation.
pub fn mask_request(journal:&Path,item:&str,frame:u64,expected:u64,report:&Path,out:&Path,r:&Runner)->Result<Value>{
 if fs::metadata(report)?.len()>65536{return Err(err("Mask report budget"))}
 let value:Value=serde_json::from_slice(&fs::read(report)?)?;
 let (status,sha,w,h,ppm)=mask_source(journal,item,frame,r)?;
 if status.revision!=expected||value["schema"]!=1||!matches!(value["provider"].as_str(),Some("opencv"|"sam2"))||!matches!(value["state"].as_str(),Some("mask_candidate"|"raster_journal_candidate"|"contour_journal_candidate"))||value["applied"]!=false||value["grid"]!=json!([w,h])||value["input_a_sha256"]!=format!("{:x}",Sha256::digest(&ppm)){return Err(err("Stale revision or mismatched source mask evidence"))}
 let op=if value["state"]=="contour_journal_candidate"{
 if !value["vector_agreement"].as_f64().is_some_and(|v|(0.98..=1.).contains(&v)){return Err(err("Contour fidelity evidence missing"))}
 let loops:Vec<Vec<[f64;2]>>=serde_json::from_value(value["loops"].clone())?;
 if loops.len()>16||loops.iter().map(Vec::len).sum::<usize>()>256||loops.iter().flatten().flatten().any(|v|!v.is_finite()||!(0.0..=1.).contains(v)){return Err(err("Contour coordinate budget"))}
 let loops_ppm=loops.into_iter().map(|p|p.into_iter().map(|v|v.map(|x|(x*1000000.).round()as u32)).collect()).collect();
 commands::Edit::SetContourMask{id:item.into(),source_sha256:sha,loops_ppm}
 }else if value["state"]=="raster_journal_candidate"{
 if value["unknown_pixels"]!=0{return Err(err("Unresolved alpha cannot be committed"))}
 let runs_hex=value["runs_hex"].as_str().ok_or("Missing raster data")?.to_string();
 let m=linear::raster_mask::RasterMask{width:w,height:h,runs_hex:runs_hex.clone()};if !m.valid(){return Err(err("Invalid raster payload"))}
 commands::Edit::SetRasterMask{id:item.into(),source_sha256:sha,width:w,height:h,runs_hex}
 }else{
 let points:Vec<[f64;2]>=serde_json::from_value(value["polygon"].clone())?;
 if !(3..=64).contains(&points.len())||points.iter().flatten().any(|x|!x.is_finite()||!(0.0..=1.).contains(x)){return Err(err("Mask polygon outside source space"))}
 let points_ppm=points.into_iter().map(|p|p.map(|x|(x*1000000.).round()as u32)).collect();
 commands::Edit::SetRotoMask{id:item.into(),source_sha256:sha,points_ppm,feather_ppm:0}};
 let request=commands::Request{expected_revision:expected,request_id:format!("mask:{}",key(&(expected,&op))?),change:commands::Action::Edit{ops:vec![op]}};
 let receipt=commands::preview(journal,&request)?;save_new(out,&request)?;
 Ok(json!({"preview":receipt,"request":strpath(out)?,"scope":"explicit static mask hold, commit separately; no temporal propagation","applied":false}))
}

/// End-to-end high-depth composition of a freshly captured, revision-bound
/// Chromium scene with native decoded media. Only the typed scene goes to
/// Chromium; the full native sources are read by the existing tiled engine.
/// Emits pre-tone-map float32 RGB and two explicit output transforms.
pub fn chromium_hdr(journal:&Path,q:&chromium_layers::Request,exe:&Path,out:&Path,r:&Runner,cfg:&linear::hdr_delivery::Settings)->Result<Value>{
 if out.exists(){return Err(err("New heterogeneous output directory required"))}cfg.validate()?;
 let(doc,_,status)=commands::render_snapshot(journal)?;
 if status.revision!=q.revision||status.document_sha256!=q.document_sha256{return Err(err("Stale heterogeneous revision"))}
 let anchors=chromium_layers::anchors(q,&doc)?;
 let p=prepare_mode(journal,r,Some(cfg))?;
 if p.status.revision!=q.revision||p.status.document_sha256!=q.document_sha256{return Err(err("Changed heterogeneous revision"))}
 if q.width!=p.timeline.profile.width||q.height!=p.timeline.profile.height{return Err(err("Capture geometry must equal native output geometry"))}
 let pixels=u64::from(q.width)*u64::from(q.height);
 let unique:HashSet<_>=q.frames.iter().copied().collect();
 if pixels.checked_mul(21).and_then(|v|v.checked_mul(unique.len()as u64)).is_none_or(|n|n>256*MIB){return Err(err("Heterogeneous artifact budget exceeds 256 MiB"))}
 let stage=Temp::new(parent(out))?;let captures=stage.0.join("graphics");
 let manifest=chromium_layers::capture(journal,q,exe,&captures,r)?;
 let dest=stage.0.join("result");fs::create_dir(&dest)?;
 let t=std::time::Instant::now();let mut engine=linear::Engine::new_hdr(&p.timeline,&p.style,linear::budget_default(),cfg)?;
 let transform=linear::hdr_pipeline::BrowserTransform::new(cfg.white_nits)?;
 let mut frame=Vec::new();let mut records=vec![];let mut done=BTreeMap::<u64,Value>::new();
 let entries=manifest["frames"].as_array().ok_or("Missing capture records")?;
 if entries.len()!=q.frames.len(){return Err(err("Capture record count mismatch"))}
 for (&f,entry) in q.frames.iter().zip(entries){
  r.check()?;if entry["frame"]!=f{return Err(err("Capture frame mismatch"))}
  if let Some(rec)=done.get(&f){records.push(rec.clone());continue}
  let layers=entry["layers"].as_array().ok_or("Missing captured bands")?;
  let mut owned=vec![];
  for &(anchor,b) in &anchors{
   let l=layers.get(b).ok_or("Missing band")?;let name=format!("frame-{f}-band-{b}.rgba");
   let sig:linear::authority::Signal=serde_json::from_value(l["signal"].clone())?;sig.validate()?;
   if sig.route!=linear::authority::Route::ChromiumSdrLayer||l["file"]!=name||l["band"]!=b as u64||l["bytes"]!=pixels*4{return Err(err("Invalid captured graphics receipt"))}
   let raw=fs::read(captures.join(name))?;
   if raw.len()as u64!=pixels*4||l["sha256"]!=format!("{:x}",Sha256::digest(&raw)){return Err(err("Capture content changed"))}
   owned.push((anchor,raw));
  }
  let bands:Vec<_>=owned.iter().map(|(i,b)|(*i,b.as_slice())).collect();
  engine.hdr_linear_bands(f,&bands,&transform,&mut frame,&||r.check().is_err())?;
  if frame.len()as u64!=pixels*12{return Err(err("Linear frame length mismatch"))}
  let stem=format!("frame-{f}");let linear_name=format!("{stem}.rgbf32le");let pq_name=format!("{stem}.pq16le");let proof_name=format!("{stem}.ppm");
  fs::write(dest.join(&linear_name),&frame)?;
  let mut pq=io::BufWriter::new(File::create(dest.join(&pq_name))?);let mut proof=io::BufWriter::new(File::create(dest.join(&proof_name))?);write!(proof,"P6\n{} {}\n255\n",q.width,q.height)?;
  let mut max=0f32;let mut min=f32::INFINITY;
  for pixel in frame.chunks_exact(12){let rgb=std::array::from_fn(|i|f32::from_le_bytes(pixel[4*i..4*i+4].try_into().unwrap()));if rgb.iter().any(|v|!v.is_finite()){return Err(err("Nonfinite composed light"))}for x in rgb{max=max.max(x);min=min.min(x)}
   for v in linear::hdr_pipeline::pq_rgb(rgb,cfg){pq.write_all(&v.to_le_bytes())?}proof.write_all(&linear::hdr_pipeline::proof_rgb(rgb,cfg))?;
  }pq.flush()?;proof.flush()?;drop(pq);drop(proof);
  let rec=json!({"frame":f,"sample_start":entry["sample_start"],"sample_end":entry["sample_end"],"order":entry["order"],"linear_file":linear_name,"linear_sha256":hash(&dest.join(&linear_name))?,"pq_file":pq_name,"pq_sha256":hash(&dest.join(&pq_name))?,"proof_file":proof_name,"proof_sha256":hash(&dest.join(&proof_name))?,"min_channel_nits":min*10000.,"max_channel_nits":max*10000.});
  done.insert(f,rec.clone());records.push(rec);
 }
 engine.verify_sources()?;let(end_doc,_,end)=commands::render_snapshot(journal)?;
 if end.revision!=q.revision||end.document_sha256!=q.document_sha256||end_doc.dependencies_sha256!=p.input_hash||fingerprint(&p.original)?!=p.input_hash{return Err(err("Heterogeneous dependencies changed"))}
 let report=json!({"schema":1,"revision":q.revision,"document_sha256":q.document_sha256,"scene_sha256":manifest["scene_sha256"],"chromium_sha256":manifest["chromium_sha256"],"width":q.width,"height":q.height,"fps":p.timeline.profile.fps,"working_space":"linear_rec2020_absolute_10000_nits","linear_layout":"rgb_interleaved_f32le","hdr_settings":cfg,"hlg_reference_peak_nits":1000,"hlg_system_gamma":1.2,"native_sources":engine.color_receipts(),"native_decoder_opens":engine.opens,"browser_starts":manifest["browser_starts"],"browser_window_hits":manifest["window_hits"],"composition_ms":t.elapsed().as_millis(),"frames":records,"native_hdr_composited":true,"output_scope":"linear and PQ frame artifacts, SDR approximation; not a video container or physical HDR display"});
 save_new(&dest.join("manifest.json"),&report)?;if out.exists(){return Err(err("Destination appeared during composition"))}fs::rename(dest,out)?;Ok(report)
}

/// Nonmutating before/after proof of one exact SDR grade transaction. Reuse the
/// sequence adapter and Filmcraft scopes; no synthetic replacement of the frame.
/// Isolate verified original media; omit editorial masks, composite, titles and
/// grades on purpose. Samples are from the clip range, not an unrelated shot.
fn color_samples(p:&Prepared,doc:&migration::Document,id:&str,r:&Runner)->Result<(Vec<Vec<[f32;3]>>,Vec<u64>,String,[usize;2])>{color_samples_at(p,doc,id,None,r)}
fn color_samples_at(p:&Prepared,doc:&migration::Document,id:&str,timeline_frame:Option<u64>,r:&Runner)->Result<(Vec<Vec<[f32;3]>>,Vec<u64>,String,[usize;2])>{color_samples_window(p,doc,id,timeline_frame,None,r)}
fn color_samples_window(p:&Prepared,doc:&migration::Document,id:&str,timeline_frame:Option<u64>,window:Option<(u64,u32)>,r:&Runner)->Result<(Vec<Vec<[f32;3]>>,Vec<u64>,String,[usize;2])>{
 let(index,item)=doc.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|t.items.iter()).enumerate().find(|(_,i)|i.id==id).ok_or("Unknown color clip")?;
 let Source::Media(sha)=&item.source else{return Err(err("Color analysis requires media"))};
 let clip=p.timeline.tracks.iter().flat_map(|t|&t.clips).find(|c|c.id==index as u64+1).ok_or("Missing color source")?.clone();
 let mut project=p.timeline.clone();project.tracks=vec![core::Track{id:1,kind:core::TrackKind::Video,clips:vec![clip.clone()]}];project.assets.retain(|a|a.id==clip.asset_id);
 let asset=project.assets.first().ok_or("Missing color media")?;
 // Match the source aspect ratio, avoiding black letterbox statistics.
 let [w,h]=source_geometry(r,&asset.path,p.original.assume_sdr)?;project.profile.width=u32::try_from(w&!1)?;project.profile.height=u32::try_from(h&!1)?;project.profile.validate()?;
 let style=Style::default();let mut engine=linear::Engine::new_tiled(&project,&style,Some(192),linear::budget_default(),p.original.assume_sdr)?;
 let mut positions=if let Some((start,count))=window{if !(3..=12).contains(&count)||start.checked_add(count as u64).is_none_or(|e|e>clip.frames){return Err(err("Temporal window outside clip"))} (start..start+count as u64).collect()}else if let Some(f)=timeline_frame{let local=f.checked_sub(clip.start_frame).filter(|v|*v<clip.frames).ok_or("Comparison outside clip")?;vec![local]}else{vec![0,clip.frames/4,clip.frames/2,clip.frames.saturating_mul(3)/4,clip.frames-1]};positions.sort_unstable();positions.dedup();
 let table=linear::compositor::bt709_table();
 let mut frames=Vec::new();let mut raw=Vec::new();for &f in &positions{
  r.check()?;engine.frame_bytes(clip.start_frame+f,false,&mut raw,&||r.check().is_err())?;
  if raw.is_empty()||raw.len()%6!=0||raw.len()>240000{return Err(err("Color sample geometry"))}
  frames.push(raw.chunks_exact(6).map(|p|std::array::from_fn(|k|table[u16::from_le_bytes([p[k*2],p[k*2+1]])as usize])).collect());
 }
 engine.verify_sources()?;Ok((frames,positions,sha.clone(),[engine.width as usize,engine.height as usize]))
}
pub(crate) fn color_advise(j:&Path,rev:u64,digest:&str,id:&str,reference:Option<&str>,strength:u32,protect_hue:Option<u32>,r:&Runner)->Result<Value>{
 let(doc,_,status)=commands::render_snapshot(j)?;if status.revision!=rev||status.document_sha256!=digest{return Err(err("Stale color analysis"))}
 if reference==Some(id){return Err(err("Select a different reference clip"))}
 let item=doc.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|i|i.id==id).ok_or("Unknown color clip")?;
 if item.locked{return Err(err("Locked color clip"))}
 let p=prepare(j,r)?;if p.status.revision!=rev||p.status.document_sha256!=digest{return Err(err("Analysis revision changed"))}
 let(mut frames,positions,sha,_)=color_samples(&p,&doc,id,r)?;normalized_samples(&p,&doc,id,&mut frames)?;
 let reference_stats=if let Some(id)=reference{let(mut f,_,_,_)=color_samples(&p,&doc,id,r)?;normalized_samples(&p,&doc,id,&mut f)?;Some(linear::auto_color::diagnose(&f)?)}else{None};
 let advice=linear::auto_color::propose(&frames,reference_stats.as_ref(),strength,protect_hue)?;
 let end=commands::status(j)?;if end.revision!=rev||end.document_sha256!=digest||fingerprint(&p.original)?!=p.input_hash{return Err(err("Analysis dependencies changed"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"id":id,"source_sha256":sha,"sample_frames_local":positions,"reference":reference,"reference_diagnosis":reference_stats,"advice":advice,"scope":"isolated SDR source with shared camera stage; five bounded sampled frames, static clip correction; not full temporal or semantic certification"}))
}

/// Isolated sample proof, not the composite or calibrated display.
fn sample_still(samples:&[[f32;3]],dims:[usize;2])->Result<String>{
 use std::fmt::Write;
 if dims[0]*dims[1]!=samples.len()||dims.iter().any(|&x|x==0||x>192){return Err(err("Still geometry"))}
 let header=format!("P6\n{} {}\n255\n",dims[0],dims[1]);let mut out=String::new();
 for b in header.bytes(){write!(&mut out,"{b:02x}")?}
 for x in samples{for v in x{write!(&mut out,"{:02x}",(linear::compositor::encode_srgb(*v)*255.).round()as u8)?}}
 Ok(out)
}
pub(crate) fn creative_propose(j:&Path,rev:u64,digest:&str,id:&str,base:&linear::color_program::Program,recipe:&linear::creative_color::Recipe,r:&Runner)->Result<Value>{
 let(doc,_,status)=commands::render_snapshot(j)?;if status.revision!=rev||status.document_sha256!=digest{return Err(err("Stale creative request"))}
 let item=doc.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|i|i.id==id).ok_or("Unknown clip")?;if item.locked{return Err(err("Locked clip"))}
 let(_,n)=span(item)?;recipe.validate()?;base.compile(n)?;
 let p=prepare(j,r)?;if p.status.revision!=rev||p.status.document_sha256!=digest{return Err(err("Creative revision changed"))}
 let(mut samples,positions,sha,[w,h])=color_samples(&p,&doc,id,r)?;normalized_samples(&p,&doc,id,&mut samples)?;
 let proposal=linear::creative_color::propose(recipe,base,n,&positions,&samples,w,h)?;
 let end=commands::status(j)?;if end.revision!=rev||end.document_sha256!=digest||fingerprint(&p.original)?!=p.input_hash{return Err(err("Creative dependencies changed"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"id":id,"source_sha256":sha,"proposal":proposal,"sample_frames_local":positions,"scope":"isolated source clip graph samples, not whole composition"}))
}
pub(crate) fn color_compare_sources(j:&Path,rev:u64,digest:&str,a:&str,b:&str,frame:Option<u64>,r:&Runner)->Result<Value>{
 if a==b{return Err(err("Choose different source clips"))}
 let(doc,_,status)=commands::render_snapshot(j)?;if status.revision!=rev||status.document_sha256!=digest{return Err(err("Stale comparison"))}
 let p=prepare(j,r)?;if p.status.revision!=rev||p.status.document_sha256!=digest{return Err(err("Comparison revision changed"))}
 let range=|id:&str|->Result<(u64,u64)>{let i=doc.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|t.items.iter()).find(|i|i.id==id).ok_or("Unknown comparison clip")?;let (at,n)=span(i)?;Ok((at,at.checked_add(n).ok_or("Comparison range overflow")?))};
 let (a0,a1)=range(a)?;let (b0,b1)=range(b)?;let lo=a0.max(b0);let hi=a1.min(b1);let common=if lo<hi{Some(frame.unwrap_or(lo+(hi-lo)/2).clamp(lo,hi-1))}else{None};
 let read=|id:&str|->Result<Value>{
  let(f,pos,sha,dims)=color_samples_at(&p,&doc,id,common,r)?;let i=f.len()/2;
  use linear::filmcraft_scopes as fc;
  let sig=fc::Signal::from_fn(dims[0],dims[1],|x,y|f[i][y*dims[0]+x].map(linear::compositor::encode709));
  let params=fc::Params{rows:64,vector_size:63,..Default::default()};
  Ok(json!({"id":id,"source_sha256":sha,"frame_local":pos[i],"ppm_hex":sample_still(&f[i],dims)?,"diagnosis":linear::auto_color::diagnose(&f)?,"parade":fc::parade(&sig,fc::ParadeType::Rgb,&params)}))
 };
 let left=read(a)?;let right=read(b)?;
 let end=commands::status(j)?;if end.revision!=rev||end.document_sha256!=digest||fingerprint(&p.original)?!=p.input_hash{return Err(err("Comparison dependencies changed"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"left":left,"right":right,"timeline_frame":common,"scope":if common.is_some(){"same timeline frame; independent ungraded sources, capture sync not inferred"}else{"nonoverlapping clips; independent ungraded midpoint samples"}}))
}

// Color selection is based on an isolated, verified source window, not the
// composited monitor image. No effect or source opacity is modified.
fn spatial_window(j:&Path,rev:u64,digest:&str,id:&str,local:u64,count:u32,r:&Runner)->Result<(String,usize,usize,Vec<Vec<u8>>,u64)>{
 if !(1..=12).contains(&count){return Err(err("Spatial window limit: twelve frames"))}
 let(doc,original,status)=commands::render_snapshot(j)?;
 if status.revision!=rev||status.document_sha256!=digest{return Err(err("Stale spatial color request"))}
 let item=doc.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|i|i.id==id).ok_or("Unknown spatial clip")?;
 let (at,n)=span(item)?;if item.locked||local.checked_add(count as u64).is_none_or(|e|e>n){return Err(err("Unlocked clip and in-range spatial window required"))}
 let Source::Media(sha)=&item.source else{return Err(err("Spatial color requires media"))};
 let shot=original.shots.iter().find(|s|s.sha256==*sha).ok_or("Unverified spatial source")?;
 let duration=shot.available.checked_mul(SPF).ok_or("Source duration overflow")?;
 let start:u64=item.source_range.start.ticks.try_into()?;let clock=timebase::Clock::new(doc.sequence.profile.fps)?;
 let asset=core::Asset{id:sha.clone(),path:PathBuf::from(&shot.path),map:core::ClipMap{schema:core::SCHEMA,hash:sha.clone(),analyzer:"spatial-color".into(),duration,motion:vec![],scene_candidates:vec![],voice_candidates:vec![],has_audio:shot.has_audio}};
 let mut samples=Vec::new();for f in local..local+count as u64{samples.push(start.checked_add(clock.span(at,at.checked_add(f).ok_or("Frame overflow")?)?).ok_or("Source sample overflow")?)}
 let(w,h,rgb,opens)=linear::tracking::color_rasters(&asset,&samples,original.assume_sdr,&||r.check().is_err())?;
 let now=commands::status(j)?;if now.revision!=rev||now.document_sha256!=digest{return Err(err("Journal changed during spatial analysis"))}
 Ok((sha.clone(),w,h,rgb,opens))
}
fn spatial_hash(rgb:&[u8])->String{format!("{:x}",Sha256::digest(rgb))}
pub(crate) fn spatial_source(j:&Path,rev:u64,digest:&str,id:&str,local:u64,r:&Runner)->Result<Value>{
 let(sha,w,h,rgb,_)=spatial_window(j,rev,digest,id,local,1,r)?;
 let table=linear::compositor::bt709_table();let samples:Vec<[f32;3]>=rgb[0].chunks_exact(3).map(|q|std::array::from_fn(|k|table[q[k]as usize*257])).collect();
 Ok(json!({"revision":rev,"document_sha256":digest,"id":id,"source_sha256":sha,"frame_local":local,"grid":[w,h],"seed_sha256":spatial_hash(&rgb[0]),"ppm_hex":sample_still(&samples,[w,h])?}))
}
pub(crate) fn spatial_select(j:&Path,rev:u64,digest:&str,id:&str,local:u64,count:u32,seed_sha256:&str,trimap:Vec<u8>,hold:bool,invert:bool,r:&Runner)->Result<Value>{
 if trimap.len()>192*192{return Err(err("Trimap budget"))}
 let(sha,w,h,rgb,opens)=spatial_window(j,rev,digest,id,local,count,r)?;
 if spatial_hash(&rgb[0])!=seed_sha256{return Err(err("Spatial seed pixels changed"))}
 let proposal=linear::spatial_color::propose(&rgb,w,h,local,trimap,hold,invert)?;
 let now=commands::status(j)?;if now.revision!=rev||now.document_sha256!=digest{return Err(err("Spatial proposal revision changed"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"id":id,"source_sha256":sha,"frame_local":local,"seed_sha256":seed_sha256,"proposal":proposal,"decoder_opens":opens,"scope":"reviewed source trimap and bounded surface tracking; no semantic class inference"}))
}
/// Reuse the existing provider evidence gate. Import a reviewed static raster
/// report from OpenCV/SAM2, without committing its opacity-mask operation.
pub(crate) fn spatial_import(j:&Path,rev:u64,digest:&str,id:&str,local:u64,report:Value,hold:bool,invert:bool,r:&Runner)->Result<Value>{
 let before=commands::status(j)?;if before.revision!=rev||before.document_sha256!=digest{return Err(err("Stale mask report"))}
 let tmp=Temp::new(&env::temp_dir())?;let file=tmp.0.join("report.json");let request=tmp.0.join("request.json");save_new(&file,&report)?;
 mask_request(j,id,local,rev,&file,&request,r)?;
 let q:commands::Request=serde_json::from_slice(&fs::read(&request)?)?;
 let commands::Action::Edit{ops}=q.change else{return Err(err("Invalid reviewed mask report"))};
 let [commands::Edit::SetRasterMask{id:owner,source_sha256,width,height,runs_hex}]=ops.as_slice() else{return Err(err("Import requires a reviewed raster_journal_candidate report"))};
 if owner!=id{return Err(err("Mask report owner mismatch"))}
 let selection=linear::spatial_color::Selection{start_frame:if hold{0}else{local},hold,invert,masks:vec![linear::raster_mask::RasterMask{width:*width,height:*height,runs_hex:runs_hex.clone()}]};
 if !selection.valid(){return Err(err("Imported color mask budget"))}
 let now=commands::status(j)?;if now.revision!=rev||now.document_sha256!=digest{return Err(err("Mask report revision changed"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"id":id,"source_sha256":source_sha256,"frame_local":local,"selection":selection,"scope":"verified static provider raster; no semantic classification by Studio"}))
}

/// Reuse the previous full temporal evidence gate, including identity,
/// raster hashes, alpha receipt and contiguous source timing. Only read
/// the reviewed operation; do not commit the opacity effect.
pub(crate) fn spatial_import_track(j:&Path,rev:u64,digest:&str,id:&str,track:u64,report:Value,alpha:bool,invert:bool,r:&Runner)->Result<Value>{
 let before=commands::status(j)?;if before.revision!=rev||before.document_sha256!=digest{return Err(err("Stale spatial track report"))}
 if track==0{return Err(err("Choose measured object identity"))}
 let tmp=Temp::new(&env::temp_dir())?;let file=tmp.0.join("tracking.json");let request=tmp.0.join("request.json");save_new(&file,&report)?;
 if fs::metadata(&file)?.len()>2*1024*1024{return Err(err("Studio tracking report budget"))}
 if alpha{super::timeline_tracking::request_alpha(j,id,track,&file,&request,r)?;}else{super::timeline_tracking::request(j,id,track,&file,&request,r)?;}
 let q:commands::Request=serde_json::from_slice(&fs::read(&request)?)?;
 let commands::Action::Edit{ops}=q.change else{return Err(err("Invalid reviewed tracking operation"))};
 let [commands::Edit::SetTemporalMask{id:owner,source_sha256,track_id,mask,..}]=ops.as_slice() else{return Err(err("Expected a reviewed temporal mask"))};
 if owner!=id||*track_id!=track||q.expected_revision!=rev{return Err(err("Tracking report identity mismatch"))}
 let selection=linear::spatial_color::Selection{start_frame:0,hold:false,invert,masks:mask.frames.clone()};if !selection.valid(){return Err(err("Temporal color mask storage budget"))}
 let now=commands::status(j)?;if now.revision!=rev||now.document_sha256!=digest{return Err(err("Tracking report revision changed"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"id":id,"source_sha256":source_sha256,"track_id":track,"selection":selection,"scope":"previous full temporal evidence gate, reviewed object identity; no neural accuracy claim"}))
}

#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CalibrationPair{pub name:String,pub source:linear::color_calibration::Region,pub reference:linear::color_calibration::Region,pub validation:bool}
fn color_frame_at(p:&Prepared,doc:&migration::Document,id:&str,local:u64,r:&Runner)->Result<(Vec<[f32;3]>,String,[usize;2],u64)>{
 let item=doc.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|i|i.id==id).ok_or("Unknown color clip")?;
 let(at,n)=span(item)?;if local>=n{return Err(err("Color measurement outside clip"))}
 let(mut frames,_,sha,dims)=color_samples_at(p,doc,id,Some(at.checked_add(local).ok_or("Frame overflow")?),r)?;
 Ok((frames.pop().ok_or("No color sample")?,sha,dims,n))
}
pub(crate) fn calibration_fit(j:&Path,rev:u64,digest:&str,id:&str,reference:&str,local:u64,reference_local:u64,pairs:&[CalibrationPair],r:&Runner)->Result<Value>{
 if id==reference||pairs.len()>64{return Err(err("Select distinct calibration clips and up to 64 patch pairs"))}
 let(doc,_,status)=commands::render_snapshot(j)?;if status.revision!=rev||status.document_sha256!=digest{return Err(err("Stale calibration request"))}
 let p=prepare(j,r)?;if p.status.revision!=rev||p.status.document_sha256!=digest{return Err(err("Calibration revision changed"))}
 let(a,sha,[w,h],_)=color_frame_at(&p,&doc,id,local,r)?;let(b,reference_sha,[rw,rh],_)=color_frame_at(&p,&doc,reference,reference_local,r)?;
 let mut patches=vec![];let mut measured=vec![];
 // Disallow spatially overlapping patches, including training/holdout.
 let overlap=|a:&linear::color_calibration::Region,b:&linear::color_calibration::Region|{let [x,y,X,Y]=a.bounds_ppm;let [u,v,U,V]=b.bounds_ppm;x<U&&u<X&&y<V&&v<Y};
 for(i,pair)in pairs.iter().enumerate(){
  if pairs[..i].iter().any(|q|overlap(&q.source,&pair.source)||overlap(&q.reference,&pair.reference)){return Err(err("Calibration regions overlap"))}
  let x=linear::color_calibration::measure(&a,w,h,&pair.source)?;let y=linear::color_calibration::measure(&b,rw,rh,&pair.reference)?;
  if x.near_clip_fraction>0.01||y.near_clip_fraction>0.01||x.spread_de76>5.||y.spread_de76>5.{return Err(err(format!("Patch {} contains clipping or nonuniform color",pair.name)))}
  patches.push(linear::color_calibration::Patch{name:pair.name.clone(),measured:x.rgb,target:y.rgb,validation:pair.validation});measured.push(json!({"name":pair.name,"source":x,"reference":y}));
 }
 let fit=linear::color_calibration::fit(&patches)?;
 let end=commands::status(j)?;if end.revision!=rev||end.document_sha256!=digest||fingerprint(&p.original)?!=p.input_hash{return Err(err("Calibration dependencies changed"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"id":id,"source_sha256":sha,"reference":reference,"reference_sha256":reference_sha,"local":local,"reference_local":reference_local,"fit":fit,"patches":measured,"scope":"relative camera/shot matching in decoded SDR Rec.709 D65, not sensor characterization or spectrophotometry"}))
}
pub(crate) fn brand_measure(j:&Path,rev:u64,digest:&str,id:&str,local:u64,roi:&linear::color_calibration::Region,target_srgb:[u8;3],program:&linear::color_program::Program,r:&Runner)->Result<Value>{
 let(doc,_,status)=commands::render_snapshot(j)?;if status.revision!=rev||status.document_sha256!=digest{return Err(err("Stale brand request"))}
 let p=prepare(j,r)?;if p.status.revision!=rev||p.status.document_sha256!=digest{return Err(err("Brand revision changed"))}
 let(mut a,sha,[w,h],n)=color_frame_at(&p,&doc,id,local,r)?;normalized_samples(&p,&doc,id,std::slice::from_mut(&mut a))?;
 let c=program.compile(n)?;if c.is_hdr(){return Err(err("Brand measurement currently requires SDR"))}let g=c.prepare(local);
 let b:Vec<_>=a.iter().enumerate().map(|(i,&x)|g.apply(x,((i%w)as f32+0.5)/w as f32,((i/w)as f32+0.5)/h as f32)).collect();
 let before=linear::color_calibration::measure(&a,w,h,roi)?;let after=linear::color_calibration::measure(&b,w,h,roi)?;
 let target=linear::color_calibration::lab(target_srgb.map(|v|f64::from(linear::compositor::decode_srgb(v as f32/255.))));
 let d0=linear::color_calibration::delta_e(before.lab,target);let d1=linear::color_calibration::delta_e(after.lab,target);
 let end=commands::status(j)?;if end.revision!=rev||end.document_sha256!=digest||fingerprint(&p.original)?!=p.input_hash{return Err(err("Brand dependencies changed"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"id":id,"source_sha256":sha,"local":local,"target_lab_d65":target,"before":before,"after":after,"delta_e00_before":d0,"delta_e00_after":d1,"scope":"regional mean camera-normalized source versus clip color graph including LUT, not full composite/export or physical product measurement"}))
}

/// Explicit HDR-only proposal. The full-resolution compositor processes
/// Rec.2020 absolute light; only the displayed proof is downsampled.
pub(crate) fn hdr_color_preview(j:&Path,request:&commands::Request,frame:u64,r:&Runner)->Result<Value>{
 let commands::Action::Edit{ops}=&request.change else{return Err(err("Expected HDR grade edit"))};
 let [op]=ops.as_slice()else{return Err(err("One HDR grade edit required"))};
 let(doc,_,status)=commands::render_snapshot(j)?;if status.revision!=request.expected_revision{return Err(err("Stale HDR grade request"))}
 let proposed=commands::apply(&doc,ops)?;let receipt=commands::preview(j,request)?;
 let cfg=linear::hdr_delivery::Settings::default();
 let (p,style,scope)=match op{
  commands::Edit::SetColorProgram{id,program,..}=>{
   let p=prepare_mode(j,r,Some(&cfg))?;
   let(index,item)=doc.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).enumerate().find(|(_,i)|i.id==*id).ok_or("Unknown HDR clip")?;
   let(at,n)=span(item)?;if frame<at||frame>=at+n{return Err(err("Frame outside HDR clip"))}let compiled=program.compile(n)?;if !compiled.is_hdr(){return Err(err("HDR program required"))}
   let mut style=p.style.clone();style.layers.entry(index as u64+1).or_default().color_program=Some(compiled);(p,style,"current grade compared with proposal")
  },
  commands::Edit::SetSceneProgram{..}=>{
   let next=super::timeline_color::scene(&proposed)?;let prior=super::timeline_color::scene(&doc)?;
   // When interpretation changes, compare a neutral grade using the same admitted source contract.
   let changed=prior.as_ref().map(|p|(&p.camera_sources,&p.raw_sources))!=next.as_ref().map(|p|(&p.camera_sources,&p.raw_sources));
   let baseline=if changed{next.as_ref().map(|n|linear::scene_program::SceneProgram{camera_sources:n.camera_sources.clone(),raw_sources:n.raw_sources.clone(),..Default::default()})}else{prior};
   let p=prepare_mode_scene(j,r,Some(&cfg),Some(baseline))?;if frame>=p.frames{return Err(err("Frame outside sequence"))}
   let mut style=p.style.clone();style.scene_program=next;(p,style,if changed{"neutral grade with proposed camera interpretation compared with proposal"}else{"current scene grade compared with proposal"})
  },
  _=>return Err(err("Unsupported HDR grade edit"))
 };
 if p.status.revision!=status.revision||p.status.document_sha256!=status.document_sha256{return Err(err("HDR preview revision changed"))}
 style.validate()?;linear::hdr_pipeline::check_style(&cfg,&style)?;
 let tmp=Temp::new(&env::temp_dir())?;let a=tmp.0.join("before.ppm");let b=tmp.0.join("after.ppm");
 fn render(p:&Prepared,style:&Style,cfg:&linear::hdr_delivery::Settings,frame:u64,path:&Path,r:&Runner)->Result<String>{
  let mut e=linear::Engine::new_hdr_monitor(&p.timeline,style,linear::budget_default(),cfg)?;
  let(w,h)=(e.width as usize,e.height as usize);let mut bytes=vec![];e.frame_bytes(frame,true,&mut bytes,&||r.check().is_err())?;
  if bytes.len()!=w*h*3{return Err(err("Unexpected HDR proof geometry"))}
  let scale=(480./w.max(h)as f64).min(1.);let (dw,dh)=((w as f64*scale).round().max(1.)as usize,(h as f64*scale).round().max(1.)as usize);
  let mut ppm=format!("P6\n{dw} {dh}\n255\n").into_bytes();for y in 0..dh{for x in 0..dw{let k=((y*h/dh)*w+x*w/dw)*3;ppm.extend_from_slice(&bytes[k..k+3])}}fs::write(path,ppm)?;
  bytes.clear();e.hdr_pq10(frame,&mut bytes,&||r.check().is_err())?;if bytes.len()!=w*h*4{return Err(err("Unexpected PQ10 proof geometry"))}
  e.verify_sources()?;Ok(format!("{:x}",Sha256::digest(&bytes)))
 }
 let pq_before=render(&p,&p.style,&cfg,frame,&a,r)?;let pq_after=render(&p,&style,&cfg,frame,&b,r)?;
 let now=commands::status(j)?;if now.revision!=status.revision||now.document_sha256!=status.document_sha256||fingerprint(&p.original)?!=p.input_hash{return Err(err("HDR proof dependencies changed"))}
 fn hex(p:&Path)->Result<String>{use std::fmt::Write;let mut s=String::new();for b in fs::read(p)?{write!(&mut s,"{b:02x}")?}Ok(s)}
 Ok(json!({"revision":status.revision,"document_sha256":status.document_sha256,"proposed_document_sha256":receipt.document_sha256,"frame":frame,"before_ppm_hex":hex(&a)?,"after_ppm_hex":hex(&b)?,"before":timeline_scopes::summarize_visual(&a)?,"after":timeline_scopes::summarize_visual(&b)?,"pq10_before_sha256":pq_before,"pq10_after_sha256":pq_after,"comparison":scope,"settings":cfg,"scope":"absolute linear Rec.2020 HDR processing and PQ10 hashes; downsampled SDR tone-mapped viewing proof, scopes on SDR proof only; no physical HDR calibration"}))
}

/// Optional locally installed, explicitly configured provider adapter.
/// RPC never supplies a command, executable path, model path or shell text.
pub(crate) fn semantic_select(j:&Path,rev:u64,digest:&str,id:&str,local:u64,class:&str,point:[u32;2],hold:bool,invert:bool,r:&Runner)->Result<Value>{
 if !matches!(class,"person"|"face"|"hair"|"garment"|"product"|"sky"|"background")||point.iter().any(|v|*v>1000000){return Err(err("Invalid semantic request"))}
 let configured=env::var_os("EDIT_SEMANTIC_PROVIDER_EXE").ok_or("Configure a trusted local EDIT_SEMANTIC_PROVIDER_EXE adapter first")?;
 let exe=PathBuf::from(configured);if !exe.is_absolute()||!exe.is_file(){return Err(err("Semantic adapter must be an absolute local executable"))}
 let exe=fs::canonicalize(exe)?;
 let tmp=Temp::new(&env::temp_dir())?;let input=tmp.0.join("source.ppm");let report=tmp.0.join("report.json");
 let evidence=mask_source_proof(j,id,local,&input,r)?;if evidence["revision"]!=rev||evidence["document_sha256"]!=digest{return Err(err("Stale semantic request"))}
 let mut cmd=std::process::Command::new(exe);cmd.current_dir(&tmp.0).arg("--input").arg(&input).arg("--output").arg(&report).arg("--class").arg(class).arg("--point-x-ppm").arg(point[0].to_string()).arg("--point-y-ppm").arg(point[1].to_string()).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
 #[cfg(windows)]{use std::os::windows::process::CommandExt;cmd.creation_flags(0x08000000);}
 let mut child=cmd.spawn()?;let start=std::time::Instant::now();let status=loop{
  if let Some(s)=child.try_wait()?{break s}
  if r.check().is_err()||start.elapsed()>std::time::Duration::from_secs(60)||fs::metadata(&report).is_ok_and(|m|m.len()>65536){let _=child.kill();let _=child.wait();return Err(err("Semantic provider cancelled, timed out or exceeded report budget"))}
  std::thread::sleep(std::time::Duration::from_millis(25));
 };
 if !status.success()||!report.is_file()||fs::metadata(&report)?.len()>65536{return Err(err("Semantic adapter did not produce a bounded report"))}
 let v:Value=serde_json::from_slice(&fs::read(&report)?)?;
 // Existing source-bound gate redecodes the exact proof. Result is reviewed
 // before using the color-only selection; no automatic commit.
 let mut result=spatial_import(j,rev,digest,id,local,v,hold,invert,r)?;
 result["requested_class"]=json!(class);result["scope"]=json!("configured local provider candidate; requested class is not a certified semantic classification; review mask before applying");
 Ok(result)
}

pub(crate) fn regional_match(j:&Path,rev:u64,digest:&str,id:&str,local:u64,roi:&linear::color_calibration::Region,reference:&str,reference_local:u64,reference_roi:Option<&linear::color_calibration::Region>,target_srgb:Option<[u8;3]>,program:&linear::color_program::Program,r:&Runner)->Result<Value>{
 let(doc,_,status)=commands::render_snapshot(j)?;if status.revision!=rev||status.document_sha256!=digest{return Err(err("Stale regional match"))}
 let p=prepare(j,r)?;if p.status.revision!=rev||p.status.document_sha256!=digest{return Err(err("Regional match revision changed"))}
 let(mut a,sha,[w,h],n)=color_frame_at(&p,&doc,id,local,r)?;normalized_samples(&p,&doc,id,std::slice::from_mut(&mut a))?;
 let target=if let Some(rgb)=target_srgb{if reference_roi.is_some(){return Err(err("Choose one regional target"))}rgb.map(|v|f64::from(linear::compositor::decode_srgb(v as f32/255.)))}else{let(mut b,_,[rw,rh],_)=color_frame_at(&p,&doc,reference,reference_local,r)?;normalized_samples(&p,&doc,reference,std::slice::from_mut(&mut b))?;linear::color_calibration::measure(&b,rw,rh,reference_roi.ok_or("Missing reference region")?)?.rgb};
 let proposal=linear::color_calibration::match_region(program,n,local,&a,w,h,roi,target)?;
 let end=commands::status(j)?;if end.revision!=rev||end.document_sha256!=digest||fingerprint(&p.original)?!=p.input_hash{return Err(err("Regional match dependencies changed"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"id":id,"source_sha256":sha,"local":local,"proposal":proposal,"scope":"single source-frame soft rectangular selection, actual graph evaluated, not full-clip tracking"}))
}

/// Apply the same pre-clip shared camera stage used by the compositor.
fn normalized_samples(p:&Prepared,doc:&migration::Document,id:&str,frames:&mut [Vec<[f32;3]>])->Result<()>{
 let (index,_)=doc.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).enumerate().find(|(_,i)|i.id==id).ok_or("Unknown clip")?;
 if let Some(group)=p.style.clip_groups.get(&(index as u64+1)){let layers=p.style.groups.get(group).ok_or("Missing camera group")?;let active=linear::looks::active(layers,0);for f in frames{for x in f{*x=linear::looks::apply_stack(*x,&active,0.5,0.5)}}}Ok(())
}
pub(crate) fn color_intelligence(j:&Path,rev:u64,digest:&str,id:&str,reference:Option<&str>,base:&linear::color_program::Program,recipe:Option<&linear::creative_color::Recipe>,window:Option<(u64,u32)>,strength:u32,r:&Runner)->Result<Value>{
 let(doc,_,status)=commands::render_snapshot(j)?;if status.revision!=rev||status.document_sha256!=digest{return Err(err("Stale color intelligence request"))}
 let item=doc.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|i|i.id==id).ok_or("Unknown clip")?;
 if item.locked||reference==Some(id)||recipe.is_some()==window.is_some(){return Err(err("Choose unlocked clip and exactly one intelligence mode"))}
 let(_,n)=span(item)?;let p=prepare(j,r)?;if p.status.revision!=rev||p.status.document_sha256!=digest{return Err(err("Intelligence revision changed"))}
 let(mut samples,pos,sha,[w,h])=color_samples_window(&p,&doc,id,None,window,r)?;normalized_samples(&p,&doc,id,&mut samples)?;
 let proposal=if let Some(recipe)=recipe{
  let ref_stats=if let Some(id)=reference{let(mut f,_,_,_)=color_samples(&p,&doc,id,r)?;normalized_samples(&p,&doc,id,&mut f)?;Some(linear::auto_color::diagnose(&f)?)}else{None};
  serde_json::to_value(linear::color_intelligence::workflow(base,n,&pos,&samples,w,h,ref_stats.as_ref(),recipe,strength)?)?
 }else{serde_json::to_value(linear::color_intelligence::temporal(base,n,&pos,&samples,w,h,strength)?)?};
 let end=commands::status(j)?;if end.revision!=rev||end.document_sha256!=digest||fingerprint(&p.original)?!=p.input_hash{return Err(err("Color intelligence dependencies changed"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"id":id,"source_sha256":sha,"positions":pos,"proposal":proposal,"scope":"bounded isolated source samples with shared camera stage and actual clip graph; not full composition or physical calibration"}))
}

/// Optional sampled audit of a specific delivered SDR file. Compare area
/// means against the full-resolution committed render. No pass threshold is
/// invented for lossy codecs, chroma subsampling or arbitrary client targets.
pub fn audit_color_delivery(j:&Path,path:&Path,rev:u64,digest:&str,sha:&str,r:&Runner)->Result<Value>{
 let p=prepare(j,r)?;if p.status.revision!=rev||p.status.document_sha256!=digest||hash(path)?!=sha{return Err(err("Stale delivery audit identity"))}
 let(w,h)=(p.timeline.profile.width as usize,p.timeline.profile.height as usize);
 if w<16||h<9||w*h>1920*1080||p.frames>300{return Err(err("Sampled audit currently limited to 1080p and 300 timeline frames"))}
 let info=verify(r,path,p.frames,w as u32,h as u32)?;let v=stream(&info,"video")?;
 if v["color_primaries"]!="bt709"||v["color_transfer"]!="bt709"||v["color_space"]!="bt709"||v["color_range"]!="tv"{return Err(err("SDR delivery tags differ from Rec.709 limited"))}
 let mut frames=vec![0,p.frames/2,p.frames-1];frames.sort_unstable();frames.dedup();
 let mut engine=linear::Engine::new_tiled(&p.timeline,&p.style,None,linear::budget_default(),p.original.assume_sdr)?;
 let table=linear::compositor::bt709_table();let mut raw=vec![];let mut rows=vec![];
 for f in frames{
  r.check()?;engine.frame_bytes(f,false,&mut raw,&||r.check().is_err())?;if raw.len()!=w*h*6{return Err(err("Reference RGB48 geometry"))}
  // Decode at source resolution first: both paths use identical area bins.
  let filter=format!("select=eq(n\\,{f}),scale=in_color_matrix=bt709:in_range=tv:out_range=pc,format=rgb48le");
  let (decoded,_)=r.ff(vec!["-i".into(),strpath(path)?,"-an".into(),"-vf".into(),filter,"-frames:v".into(),"1".into(),"-f".into(),"rawvideo".into(),"-pix_fmt".into(),"rgb48le".into(),"pipe:1".into()],None,false)?;
  if decoded.len()!=raw.len(){return Err(err("Decoded delivery geometry"))}
  let mut errors=vec![];let(mut all,mut sum2)=(0f64,0f64);
  for by in 0..9{for bx in 0..16{let mut a=[0f64;3];let mut b=[0f64;3];let mut n=0f64;
   for y in by*h/9..(by+1)*h/9{for x in bx*w/16..(bx+1)*w/16{let i=(y*w+x)*6;n+=1.;for k in 0..3{let k2=i+k*2;let v=table[u16::from_le_bytes([raw[k2],raw[k2+1]])as usize]as f64;let z=table[u16::from_le_bytes([decoded[k2],decoded[k2+1]])as usize]as f64;a[k]+=v;b[k]+=z;sum2+=(v-z).powi(2);all+=1.;}}}
   errors.push(linear::color_calibration::delta_e(linear::color_calibration::lab(a.map(|v|v/n)),linear::color_calibration::lab(b.map(|v|v/n))));
  }}errors.sort_by(f64::total_cmp);rows.push(json!({"frame":f,"cells":errors.len(),"mean_de00":errors.iter().sum::<f64>()/errors.len()as f64,"p95_de00":errors[(errors.len()-1)*95/100],"max_de00":errors.last(),"linear_rgb_rmse":(sum2/all).sqrt()}));
 }
 engine.verify_sources()?;let now=commands::status(j)?;if now.revision!=rev||now.document_sha256!=digest||hash(path)?!=sha||fingerprint(&p.original)?!=p.input_hash{return Err(err("Audit dependencies changed"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"delivery_sha256":sha,"signal":"Rec.709 limited","frames":rows,"scope":"decoded lossy file vs full-resolution committed compositor, 16x9 regional means; no physical display or universal acceptance threshold"}))
}

pub(crate) fn spatial_propagate(j:&Path,rev:u64,digest:&str,id:&str,local:u64,count:u32,seed_sha256:&str,mask:&linear::raster_mask::RasterMask,invert:bool,r:&Runner)->Result<Value>{
 let(sha,w,h,rgb,opens)=spatial_window(j,rev,digest,id,local,count,r)?;
 if spatial_hash(&rgb[0])!=seed_sha256{return Err(err("Reviewed seed source changed"))}
 let proposal=linear::spatial_color::propagate_reviewed(&rgb,w,h,local,mask,invert)?;
 let now=commands::status(j)?;if now.revision!=rev||now.document_sha256!=digest{return Err(err("Tracking revision changed"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"id":id,"source_sha256":sha,"seed_sha256":seed_sha256,"frame_local":local,"proposal":proposal,"decoder_opens":opens,"scope":"explicit reviewed alpha seed, bounded native geometric propagation; semantic identity not inferred"}))
}
pub fn color_preview(j:&Path,request:&commands::Request,frame:u64,r:&Runner)->Result<Value>{color_preview_inner(j,request,frame,r,false)}
pub(crate) fn color_preview_visual(j:&Path,request:&commands::Request,frame:u64,r:&Runner)->Result<Value>{color_preview_inner(j,request,frame,r,true)}
fn color_preview_inner(j:&Path,request:&commands::Request,frame:u64,r:&Runner,images:bool)->Result<Value>{
 let commands::Action::Edit{ops}=&request.change else{return Err(err("Expected grade edit"))};
 if ops.is_empty()||ops.len()>8||(ops.len()>1&&!ops.iter().all(|o|matches!(o,commands::Edit::SetColorProgram{..}))){return Err(err("Expected one to eight clip grades, or one sequence adjustment"))}
 let(doc,_,status)=commands::render_snapshot(j)?;
 if status.revision!=request.expected_revision{return Err(err("Stale grade revision"))}
 let proposed=commands::apply(&doc,ops)?;
 let receipt=commands::preview(j,request)?;
 let p=prepare(j,r)?;
 if p.status.revision!=status.revision||p.status.document_sha256!=status.document_sha256{return Err(err("Grade preview revision changed"))}
 let mut style=p.style.clone();let mut inside=false;let mut seen=std::collections::BTreeSet::new();
 for op in ops{match op{
  commands::Edit::SetColorProgram{id,program,..}=>{
   let(index,item)=doc.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|t.items.iter()).enumerate().find(|(_,i)|i.id==*id).ok_or("Unknown grade item")?;
   let(at,n)=span(item)?;inside|=frame>=at&&frame<at+n;if !seen.insert(id){return Err(err("Duplicate grade target"))}
   let compiled=program.compile(n)?;if compiled.is_hdr(){return Err(err("HDR grade requires explicit HDR composition command"))}style.layers.entry(index as u64+1).or_default().color_program=Some(compiled);
  },
  commands::Edit::SetSceneProgram{..}=>{inside=frame<p.frames;style.scene_program=super::timeline_color::scene(&proposed)?;},
  commands::Edit::SetTimelineColor{adjustment}=>{
   inside=frame>=adjustment.start&&frame<adjustment.end;
   let n=super::timeline_color::layers(&doc)?.len();let keep=style.color_layers.len().checked_sub(n).ok_or("Color stack mismatch")?;
   style.color_layers.truncate(keep);style.color_layers.extend(super::timeline_color::layers(&proposed)?);
  },
  commands::Edit::MoveTimelineColor{..}|commands::Edit::DuplicateTimelineColor{..}|commands::Edit::RemoveTimelineColor{..}=>{
   inside=super::timeline_color::read(&doc)?.iter().chain(super::timeline_color::read(&proposed)?.iter()).any(|a|frame>=a.start&&frame<a.end);
   let n=super::timeline_color::layers(&doc)?.len();let keep=style.color_layers.len().checked_sub(n).ok_or("Color stack mismatch")?;
   style.color_layers.truncate(keep);style.color_layers.extend(super::timeline_color::layers(&proposed)?);
  },
  commands::Edit::SetCameraGroup{..}|commands::Edit::RemoveCameraGroup{..}=>{inside=frame<p.frames;super::timeline_color::apply_cameras(&proposed,&mut style)?;},
  commands::Edit::SetFilmFinish{finish}=>{inside=frame<p.frames;finish.apply(&mut style)?;},
  _=>return Err(err("Expected clip or sequence color edit"))
 }}
 if !inside{return Err(err("Choose frame inside a proposed color interval"))}style.validate()?;
 let tmp=Temp::new(&env::temp_dir())?;let a=tmp.0.join("before.ppm");let b=tmp.0.join("after.ppm");
 linear::proof::frame(&p.timeline,&p.style,frame,480,linear::budget_default(),p.original.assume_sdr,&a)?;
 linear::proof::frame(&p.timeline,&style,frame,480,linear::budget_default(),p.original.assume_sdr,&b)?;
 let(_,_,end)=commands::render_snapshot(j)?;if end.revision!=status.revision||end.document_sha256!=status.document_sha256||fingerprint(&p.original)?!=p.input_hash{return Err(err("Grade preview dependencies changed"))}
 let mut result=json!({"revision":status.revision,"document_sha256":status.document_sha256,"request_sha256":key(request)?,"proposed_document_sha256":receipt.document_sha256,"frame":frame,"applied":false,"before_sha256":hash(&a)?,"after_sha256":hash(&b)?,"before":if images{timeline_scopes::summarize_visual(&a)?}else{timeline_scopes::summarize_ppm(&a)?},"after":if images{timeline_scopes::summarize_visual(&b)?}else{timeline_scopes::summarize_ppm(&b)?}});
 if images{
  // Encode only bounded actual proof bytes; no arbitrary paths or second rendering.
  fn encode(path:&Path)->Result<String>{use std::fmt::Write;let bytes=fs::read(path)?;if bytes.len()>700000{return Err(err("Color proof byte limit"))}let mut out=String::with_capacity(bytes.len()*2);for b in bytes{write!(&mut out,"{b:02x}")?;}Ok(out)}
  result["before_ppm_hex"]=json!(encode(&a)?);result["after_ppm_hex"]=json!(encode(&b)?);
 }
 Ok(result)
}

/// Full sequence export with the same native HDR compositor used by the proof
/// command. No per-frame intermediate files; one decoder/encoder session.
/// Scene frames must be [0] to distinguish full delivery from sampled proofs.
pub fn chromium_delivery(journal:&Path,q:&chromium_layers::Request,exe:&Path,cfg:&linear::hdr_delivery::Settings,target:linear::hdr_pipeline::DeliveryTarget,mix:&sequence_audio::Mix,out:&Path,cache:&Path,r:&Runner)->Result<Value>{
 let timer=std::time::Instant::now();target.validate(cfg)?;
 if out.exists()||out.extension().and_then(|x|x.to_str())!=Some("mp4")||q.frames!=[0]{return Err(err("New MP4 and full-sequence scene frames [0] required"))}
 let(doc,_,status)=commands::render_snapshot(journal)?;
 if status.revision!=q.revision||status.document_sha256!=q.document_sha256{return Err(err("Stale delivery revision"))}
 let anchors=chromium_layers::anchors(q,&doc)?;let p=prepare_mode(journal,r,Some(cfg))?;
 if p.status.revision!=q.revision||p.status.document_sha256!=q.document_sha256||q.width!=p.timeline.profile.width||q.height!=p.timeline.profile.height{return Err(err("Delivery revision or geometry mismatch"))}
 let clock=timebase::Clock::new(p.timeline.profile.fps)?;let samples=clock.boundary(p.frames)?;
 let stage=Temp::new(parent(out))?;let dir=&stage.0;
 let mut mix=mix.clone();if mix.expected_revision.is_some_and(|v|v!=q.revision)||mix.expected_document_sha256.as_ref().is_some_and(|v|v!=&q.document_sha256){return Err(err("Stale mix profile"))}
 mix.expected_revision=Some(q.revision);mix.expected_document_sha256=Some(q.document_sha256.clone());
 let audio=sequence_audio::render(journal,&dir.join("master.raw"),cache,0,samples,&mix,r,2048)?;
 let pcm_sha=hash(&dir.join("master.raw"))?;
 let audio_channels=mix.channels() as u64;
 if audio["input_sha256"]!=p.input_hash||sequence_audio::output_sha256(&audio)!=Some(pcm_sha.as_str())||fs::metadata(dir.join("master.raw"))?.len()!=samples*audio_channels*4{return Err(err("PCM source/length/hash mismatch"))}
 let mut windows=chromium_layers::DeliveryWindows::new(q,&doc,exe)?;
 let encoder_bytes=u64::from(q.width)*u64::from(q.height)*6;let budget=linear::budget_default().checked_sub(encoder_bytes).ok_or("Encoder buffer exceeds budget")?;
 let mut engine=linear::Engine::new_hdr(&p.timeline,&p.style,budget,cfg)?;
 if engine.end!=p.frames{return Err(err("Delivery frame count mismatch"))}
 let transform=linear::hdr_pipeline::BrowserTransform::new(cfg.white_nits)?;
 let mut linear_frame=Vec::new();let mut raw_hash=Sha256::new();let mut linear_hash=Sha256::new();let mut max_channel=0f32;let mut first_rgb_sha=String::new();
 let render_timer=std::time::Instant::now();
 connector::encode_rgb48(&p.timeline,p.frames,dir,r,Some(target),|f,rgb|{
   let raw=windows.frame(f,r)?;
   let bands:Vec<_>=anchors.iter().map(|(anchor,b)|(*anchor,raw[*b].as_slice())).collect();
   engine.hdr_linear_bands(f,&bands,&transform,&mut linear_frame,&||r.check().is_err())?;
   linear_hash.update(&linear_frame);rgb.clear();rgb.reserve(linear_frame.len()/2);
   for pixel in linear_frame.chunks_exact(12){
    let c=std::array::from_fn(|i|f32::from_le_bytes(pixel[i*4..i*4+4].try_into().unwrap()));
    if c.iter().any(|v|!v.is_finite()){return Err(err("Nonfinite delivery light"))}
    for v in c{max_channel=max_channel.max(v)}
    for v in linear::hdr_pipeline::delivery_rgb(c,cfg,target){rgb.extend_from_slice(&v.to_le_bytes());}
   }
   if f==0{first_rgb_sha=format!("{:x}",Sha256::digest(&*rgb));}
   raw_hash.update(&*rgb);Ok(())
 })?;
 let encode_ms=render_timer.elapsed().as_millis();
 engine.verify_sources()?;windows.verify()?;
 let (ac,layout,bitrate)=if audio_channels==6{("6","5.1(side)","384k")}else{("2","stereo","192k")};
 r.ff(ss(&["-i","video.mp4","-f","f32le","-ar","48000","-ac",ac,"-channel_layout",layout,"-i","master.raw","-map","0:v:0","-map","1:a:0","-c:v","copy","-c:a","aac","-b:a",bitrate,"-movflags","+faststart+write_colr","final.mp4"]),Some(dir),false)?;
 let finalp=dir.join("final.mp4");let info=verify(r,&finalp,p.frames,q.width,q.height)?;
 let v=stream(&info,"video")?;let (prim,tr,mat)=target.tags();
 if v["codec_name"]!="hevc"||v["pix_fmt"]!="yuv420p10le"||v["color_primaries"]!=prim||v["color_transfer"]!=tr||v["color_space"]!=mat||v["color_range"]!="tv"{return Err(err(format!("Delivery signal tags failed: {v}")))}
 let (rn,rd)=v["avg_frame_rate"].as_str().and_then(|s|s.split_once('/')).ok_or("Missing encoded rate")?;
 if core::Rational::new(rn.parse()?,rd.parse()?)?.reduced()!=clock.rate{return Err(err("Delivery frame rate mismatch"))}
 let duration=p.frames as f64*f64::from(clock.rate.den)/f64::from(clock.rate.num);
 let vd=num(&v["duration"]).ok_or("Missing video duration")?;let a=stream(&info,"audio")?;
 let ad=num(&a["duration"]).ok_or("Missing audio duration")?;
 if (vd-duration).abs()>0.002||(ad-duration).abs()>0.04||a["sample_rate"]!="48000"||a["channels"].as_u64()!=Some(audio_channels)||(audio_channels==6&&!a["channel_layout"].as_str().unwrap_or("").contains("5.1")){return Err(err("Delivery A/V duration or format mismatch"))}
 let(end_doc,_,end)=commands::render_snapshot(journal)?;
 if end.revision!=q.revision||end.document_sha256!=q.document_sha256||end_doc.dependencies_sha256!=p.input_hash||fingerprint(&p.original)?!=p.input_hash{return Err(err("Delivery dependencies changed"))}
 r.check()?;let sha=hash(&finalp)?;
 let report=json!({"schema":1,"target":target,"revision":q.revision,"document_sha256":q.document_sha256,"scene_sha256":key(q)?,"input_sha256":p.input_hash,"frames":p.frames,"fps":clock.rate,"samples_per_channel":samples,"width":q.width,"height":q.height,"codec":"hevc","pixel_format":"yuv420p10le","primaries":prim,"transfer":tr,"matrix":mat,"range":"tv","static_mastering_metadata":"not asserted","hdr_settings":cfg,"hlg_reference_peak_nits":if target==linear::hdr_pipeline::DeliveryTarget::Hlg{Some(1000)}else{None},"linear_sequence_sha256":format!("{:x}",linear_hash.finalize()),"encoder_rgb48_sha256":format!("{:x}",raw_hash.finalize()),"first_rgb48_sha256":first_rgb_sha,"max_pre_mapping_channel_nits":max_channel*10000.,"master_pcm_sha256":pcm_sha,"sha256":sha,"native_decoder_opens":engine.opens,"graphics":windows.receipt(),"render_encode_ms":encode_ms,"total_ms":timer.elapsed().as_millis(),"audio":audio,"delivery_scope":"mixed HDR working space to selected transfer, HEVC 10-bit; not certified HDR10 mastering metadata or physical monitor"});
 fs::hard_link(finalp,out)?;Ok(report)
}

/// Bounded pre-grade linear sample and histogram from the same CPU compositor.
pub(crate) fn scene_inspect(j:&Path,rev:u64,digest:&str,frame:u64,u:f64,v:f64,r:&Runner)->Result<Value>{
 if !(0.0..=1.).contains(&u)||!(0.0..=1.).contains(&v){return Err(err("Invalid scene sample coordinate"))}
 let p=prepare(j,r)?;if p.status.revision!=rev||p.status.document_sha256!=digest||frame>=p.frames{return Err(err("Stale scene sample"))}
 let mut style=p.style.clone();style.scene_program=Some(Default::default());style.motion=Default::default();style.validate()?;
 let mut e=linear::Engine::new(&p.timeline,&style,Some(480),linear::budget_default(),p.original.assume_sdr)?;
 let c=e.frame(frame,&||false)?;let x=((u*c.w as f64) as usize).min(c.w-1);let y=((v*c.h as f64) as usize).min(c.h-1);
 let sample=c.linear_pixels()[y*c.w+x].straight();let mut hist=vec![vec![0u64;256];3];let mut under=[0u64;3];let mut over=[0u64;3];
 for px in c.linear_pixels(){let rgb=px.straight();for i in 0..3{if rgb[i]<0.{under[i]+=1}else if rgb[i]>1.{over[i]+=1}else{hist[i][(rgb[i]*255.).round() as usize]+=1}}}
 let mut raw=format!("P6\\n{} {}\\n255\\n",c.w,c.h).replace("\\n","\n").into_bytes();let mut rgb=Vec::new();c.rgb8_display(&mut rgb);raw.extend(rgb);let mut hex=String::with_capacity(raw.len()*2);use std::fmt::Write;for b in raw{write!(&mut hex,"{b:02x}")?;}
 e.verify_sources()?;let now=commands::status(j)?;if now.revision!=rev||now.document_sha256!=digest{return Err(err("Scene sample revision changed"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"frame":frame,"rgb":sample,"histogram":hist,"under":under,"over":over,"ppm_hex":hex,"scope":"bounded pre-grade relative Rec709 CPU preview; no motion overlay"}))
}

/// Native verified original sample collection for user-declared constraints.
/// No project mutation; all candidates require a separate revision-bound proof.
pub(crate) fn scene_constraints(j:&Path,rev:u64,digest:&str,program:linear::scene_program::SceneProgram,goal:linear::color_constraints::Goal,train:Vec<u64>,holdout:Vec<u64>,hdr:bool,fixed_camera:bool,r:&Runner)->Result<Value>{
 use linear::color_constraints::{Sample,Request,Limits,Weights};
 if !(1..=4).contains(&train.len())||!(1..=4).contains(&holdout.len())||train.windows(2).any(|v|v[0]>=v[1])||holdout.windows(2).any(|v|v[0]>=v[1])||train.iter().any(|v|holdout.contains(v)){return Err(err("Disjoint ordered video frames required"))}
 let cfg=linear::hdr_delivery::Settings::default();let baseline=linear::scene_program::SceneProgram{camera_sources:program.camera_sources.clone(),raw_sources:program.raw_sources.clone(),..Default::default()};
 let p=prepare_mode_scene(j,r,hdr.then_some(&cfg),Some(Some(baseline)))?;
 if p.status.revision!=rev||p.status.document_sha256!=digest||train.iter().chain(&holdout).any(|f|*f>=p.frames){return Err(err("Stale constraint request or frame outside sequence"))}
 let mut style=p.style.clone();style.motion=Default::default();style.render.provider=linear::tiles::Provider::Cpu;style.validate()?;
 let gamut=if hdr{linear::scene_program::working_hdr_gamut()}else{linear::scene_program::working_sdr_gamut()};
 let mut engine=if hdr{linear::Engine::new_hdr_monitor(&p.timeline,&style,linear::budget_default(),&cfg)?}else{linear::Engine::new(&p.timeline,&style,Some(192),linear::budget_default(),p.original.assume_sdr)?};
 let transform=linear::hdr_pipeline::BrowserTransform::new(cfg.white_nits)?;
 let mut collect=|frames:&[u64]|->Result<Vec<Sample>>{let mut samples=vec![];for &frame in frames{r.check()?;
  let (w,h)=(engine.width as usize,engine.height as usize);let mut raw=vec![];
  if hdr{engine.hdr_linear_bands(frame,&[],&transform,&mut raw,&||r.check().is_err())?;if raw.len()!=w*h*12{return Err(err("Unexpected HDR sample geometry"))}}
  let c=if hdr{None}else{Some(engine.frame(frame,&||r.check().is_err())?)};
  for y in 0..16{for x in 0..16{let uv=[(x as f32+0.5)/16.,(y as f32+0.5)/16.];let i=((uv[1]*h as f32)as usize).min(h-1)*w+((uv[0]*w as f32)as usize).min(w-1);
   let rgb=if let Some(c)=c{c.linear_pixels()[i].straight()}else{std::array::from_fn(|k|f32::from_le_bytes(raw[i*12+k*4..i*12+k*4+4].try_into().unwrap())/(cfg.white_nits/10000.)as f32)};
   samples.push(Sample{frame,uv,rgb,target:None,protect:false,track:fixed_camera.then_some((y*16+x)as u32)});
  }}
 }Ok(samples)};
 let train=goal.label(&program,gamut,collect(&train)?)?;let holdout=goal.label(&program,gamut,collect(&holdout)?)?;
 let request=Request{goal:Some(goal.clone()),base:program,gamut,train,holdout,limits:Limits{protected_max:0.005,output_low:0.,output_high:if hdr{(cfg.peak_nits/cfg.white_nits)as f32}else{1.},new_clip_max:0,min_improvement:0.0001,temporal_max:0.02},weights:Weights{objective:1.,color:4.,clipping:10.,temporal:1.,complexity:0.0001},require_protection:goal.protected_region.is_some()||goal.protected_color.is_some()||goal.protect_highlights||goal.region.is_some()};
 let mut proposal=linear::color_constraints::solve(&request)?;
 let recipe=linear::color_constraints::neutral_c6_recipe();let c6=linear::color_constraints::actual_c6(&request,&mut proposal,&recipe).unwrap_or(false);
 engine.verify_sources()?;let now=commands::status(j)?;if now.revision!=rev||now.document_sha256!=digest||fingerprint(&p.original)?!=p.input_hash{return Err(err("Constraint evidence changed"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"proposal":proposal,"c6_executed":c6,"fixed_camera_temporal":fixed_camera,"scope":"disjoint native video frames, 16x16 grid, declared region/color; fixed screen coordinates only if selected; no physical measurement or dense tracking"}))
}

/// Interactive preview is intentionally advisory, with verified source on
/// cache fill and full source verification on authoritative proof/commit.
pub(crate) fn scene_interactive(j:&Path,rev:u64,digest:&str,frame:u64,side:u32,program:linear::scene_program::SceneProgram,gpu:bool,cache:&mut linear::interactive_color::Cache,r:&Runner)->Result<Vec<u8>>{
 let start=std::time::Instant::now();if ![192,384,768].contains(&side)||!program.camera_sources.is_empty()||!program.raw_sources.is_empty(){return Err(err("Interactive SDR preview only; use native HDR proof for camera sources"))}
 let status=commands::status(j)?;if status.revision!=rev||status.document_sha256!=digest{cache.clear();return Err(err("Interactive preview stale"))}
 let k=linear::interactive_color::Key{revision:rev,document:digest.into(),frame,side,source_contract:"verified on fill; authoritative proof revalidates sources; pre-motion SDR".into()};
 let hit=cache.matches(&k);if !hit{
  let p=prepare_mode_scene(j,r,None,Some(Some(Default::default())))?;if p.status.revision!=rev||p.status.document_sha256!=digest||frame>=p.frames{return Err(err("Interactive frame outside verified revision"))}
  let mut style=p.style.clone();style.motion=Default::default();style.render.provider=linear::tiles::Provider::Cpu;style.validate()?;
  let mut engine=linear::Engine::new(&p.timeline,&style,Some(side),linear::budget_default(),p.original.assume_sdr)?;
  let c=engine.frame(frame,&||r.check().is_err())?;let mut canvas=linear::compositor::Canvas::new(c.w,c.h)?;canvas.copy_linear_from(c)?;engine.verify_sources()?;cache.install(k.clone(),canvas)?;
 }
 let source_us=start.elapsed().as_micros()as u64;let result=cache.render(&k,&program,gpu)?;
 let status=commands::status(j)?;if status.revision!=rev||status.document_sha256!=digest{cache.clear();return Err(err("Interactive preview changed revision"))}
 let meta=serde_json::to_vec(&json!({"revision":rev,"document_sha256":digest,"frame":frame,"source_cache_hit":hit,"source_us":source_us,"total_us":start.elapsed().as_micros()as u64,"preview":result,"scope":"advisory cached SDR pre-motion; not export or HDR; reverify media in final proof"}))?;
 let n=result.width.checked_mul(result.height).and_then(|v|v.checked_mul(3)).ok_or("Interactive geometry overflow")?;if result.before.len()!=n||result.after.len()!=n||meta.len()>65536{return Err(err("Interactive response geometry"))}
 let mut out=Vec::with_capacity(8+meta.len()+n*2);out.extend(b"SCV1");out.extend((meta.len()as u32).to_le_bytes());out.extend(meta);out.extend(result.before);out.extend(result.after);Ok(out)
}

/// Reuse existing forward/backward consensus in composed video coordinates.
/// Abort on ambiguity or scene cuts; do not extrapolate protection.
pub(crate) fn scene_track(j:&Path,rev:u64,digest:&str,start:u64,end:u64,seed:[f32;2],r:&Runner)->Result<Value>{
 if end<start||end-start>60||seed.iter().any(|v|!(0.0..=1.).contains(v)){return Err(err("Track window or seed invalid"))}
 let p=prepare_mode_scene(j,r,None,Some(Some(Default::default())))?;if p.status.revision!=rev||p.status.document_sha256!=digest||end>=p.frames{return Err(err("Stale track request"))}
 let mut style=p.style.clone();style.motion=Default::default();style.render.provider=linear::tiles::Provider::Cpu;style.validate()?;
 let mut e=linear::Engine::new(&p.timeline,&style,Some(192),linear::budget_default(),p.original.assume_sdr)?;
 let mut prev=vec![];let mut keys=vec![];let mut hits=vec![];let(mut x,mut y)=(0,0);let mut stopped=None;
 for frame in start..=end{r.check()?;let c=e.frame(frame,&||r.check().is_err())?;let(w,h)=(c.w,c.h);if w<24||h<24{return Err(err("Track preview too small"))}let mut rgb=vec![];c.rgb8_display(&mut rgb);let gray=rgb.chunks_exact(3).map(|p|((p[0]as u32*54+p[1]as u32*183+p[2]as u32*19)/256)as u8).collect::<Vec<_>>();
  if prev.is_empty(){x=(seed[0]*w as f32)as usize;y=(seed[1]*h as f32)as usize;if x<5||y<5||x>=w-5||y>=h-5{return Err(err("Track seed too close to boundary"))}}
  else{let hit=linear::tracking::consensus(&prev,&gray,w,h,x,y,4,12)?;hits.push(json!({"frame":frame,"score":hit.score,"margin":hit.margin,"accepted":hit.accepted}));if !hit.accepted{stopped=Some(frame);break}(x,y)=(hit.x,hit.y);}
  keys.push(json!({"frame":frame,"center":[(x as f32+0.5)/w as f32,(y as f32+0.5)/h as f32]}));prev=gray;
 }
 e.verify_sources()?;let now=commands::status(j)?;if now.revision!=rev||now.document_sha256!=digest{return Err(err("Track evidence changed"))}
 Ok(json!({"revision":rev,"document_sha256":digest,"keys":keys,"hits":hits,"complete":stopped.is_none(),"stopped_at":stopped,"scope":"composed SDR translation; no correction outside verified key interval"}))
}

/// Read-only SDR relative-linear post-composite source for a pinned journal revision.
/// No display encoding/8-bit round trip. This is not an individual timeline layer or HDR.
pub fn nodal_source(journal:&Path,revision:u64,digest:&str,frame:u64,side:u32,r:&Runner)->Result<(u32,u32,Vec<linear::compositor::Pixel>,commands::Status)>{
 if !(64..=1920).contains(&side){return Err(err("nodal preview side outside 64..1920"))}
 let p=prepare(journal,r)?;if p.status.revision!=revision||p.status.document_sha256!=digest||frame>=p.frames{return Err(err("stale journal identity or frame outside sequence"))}
 let mut style=p.style.clone();style.render.provider=linear::tiles::Provider::Cpu;style.render.proxy_dir=None;
 let mut engine=linear::Engine::new(&p.timeline,&style,Some(side),linear::budget_default(),p.original.assume_sdr)?;
 let(w,h)=(engine.width,engine.height);let pixels=engine.frame(frame,&||r.check().is_err())?.linear_pixels().to_vec();engine.verify_sources()?;
 if fingerprint(&p.original)?!=p.input_hash{return Err(err("journal dependencies changed"))}let now=commands::status(journal)?;if now.revision!=revision||now.document_sha256!=digest{return Err(err("journal changed during nodal source preparation"))}Ok((w,h,pixels,now))
}

/// Verified media/sequence lease scoped to one monitor revision. No speculative edit changes media.
pub(crate) struct GraphicLease{journal:PathBuf,witness:commands::JournalWitness,font_bytes:Option<(Vec<u8>,String)>,doc:migration::Document,original:Project,revision:u64,digest:String,stamps:Vec<(PathBuf,u64,std::time::SystemTime)>,base:Style,groups:Vec<super::graphic_pick::Binding>}
impl GraphicLease{
 pub(crate) fn open(journal:&Path,revision:u64,digest:&str,hdr:bool)->Result<(Self,core::Project,Style,bool,Vec<super::graphic_pick::Binding>)>{
  let witness=commands::journal_witness(journal)?;let (doc,original,status)=commands::render_snapshot(journal)?;if status.revision!=revision||status.document_sha256!=digest{return Err(err("Stale resident graphic revision"))}
  let mut paths=std::collections::BTreeSet::new();for shot in &original.shots{paths.insert(PathBuf::from(&shot.path));paths.extend(connector::style_dependencies(shot)?);}for p in [&original.music,&original.room_tone]{if !p.is_empty(){paths.insert(PathBuf::from(p));}}let font_path=if doc.sequence.tracks.iter().any(|t|t.role==Role::Graphics&&!t.items.is_empty()){let p=font(&original)?;paths.insert(p.clone());Some(p)}else{None};
  let mut stamps=vec![];for p in paths{let m=fs::metadata(&p)?;stamps.push((p,m.len(),m.modified()?));}
  let font_bytes=if let Some(path)=font_path{if fs::metadata(&path)?.len()<=8*MIB{let bytes=fs::read(&path)?;let digest=format!("{:x}",Sha256::digest(&bytes));Some((bytes,digest))}else{None}}else{None};let cfg=hdr.then(linear::hdr_delivery::Settings::default);let p=prepare_snapshot(doc.clone(),original.clone(),status,&Runner::default(),cfg.as_ref(),None)?;
  let lease=Self{journal:journal.to_path_buf(),witness,font_bytes,doc,original,revision,digest:digest.into(),stamps,base:p.style.clone(),groups:p.groups.clone()};lease.check()?;Ok((lease,p.timeline,p.style,p.original.assume_sdr&&!hdr,p.groups))
 }
 pub(crate) fn check(&self)->Result<()>{if commands::journal_witness(&self.journal)?!=self.witness{return Err(err("Resident graphic revision changed; reload"))}for(p,len,modified)in &self.stamps{let m=fs::metadata(p)?;if m.len()!=*len||m.modified()?!=*modified{return Err(err("Resident media metadata changed; reload"))}}Ok(())}
 pub(crate) fn draft(&self,edit:Option<&commands::Edit>)->Result<(Style,Vec<super::graphic_pick::Binding>)>{
  self.check()?;let Some(edit)=edit else{return Ok((self.base.clone(),self.groups.clone()))};
  if matches!(edit,commands::Edit::SetSceneProgram{..}){let d=commands::apply(&self.doc,std::slice::from_ref(edit))?;let mut out=self.base.clone();out.scene_program=super::timeline_color::scene(&d)?;out.validate()?;return Ok((out,self.groups.clone()))}
  let commands::Edit::SetTitleStyle{id,style}=edit else{return Err(err("Resident draft accepts one title-style or scene-color edit"))};
  let old=commands::title_style(&self.doc,id)?;if old.as_ref()==Some(style){return Ok((self.base.clone(),self.groups.clone()))}
  let d=commands::apply(&self.doc,std::slice::from_ref(edit))?;let item=d.sequence.tracks.iter().filter(|t|t.role==Role::Graphics).flat_map(|t|&t.items).find(|i|i.id==*id).ok_or("Missing resident graphic item")?;
  let Source::Composition(c)=&item.source else{return Err(err("Expected title composition"))};let comp=d.sequence.compositions.get(c).ok_or("Missing title composition")?;
  let (at,n)=span(item)?;let mut shot=self.original.shots.first().ok_or("Missing source project")?.clone();shot.id=id.clone();shot.title=comp.text.clone();shot.template=comp.template.clone();shot.frames=n;
  let mut scene=douno_motion_graphics::Scene::default();if let Some((bytes,digest))=&self.font_bytes{typography::append_styled_verified(&shot,d.sequence.profile.width,d.sequence.profile.height,&mut scene,Some(style),bytes,digest)?;}else{typography::append_styled(&self.original,&shot,d.sequence.profile.width,d.sequence.profile.height,&mut scene,Some(style))?;}
  // Keyframes journalados del título: el draft reconstruye las capas,
  // así que reaplica la transformada (horneada o en la malla espacial)
  // en τ(t) del clip dueño en vez de perderla en la vista previa.
  let primitivas=super::primitivas::read(&d)?;
  let mut kf_espacial=None;
  if let Some(r)=primitivas.iter().find(|r|r.enabled&&r.clase=="title_keyframes"&&r.item.as_deref()==Some(id.as_str())){
   let keys:linear::title_keyframes::TitleKeyframes=serde_json::from_value(r.payload.clone())?;
   let owner=d.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|v|v.id==comp.owner).ok_or("Missing title owner")?;
   let (owner_at,_)=span(owner)?;
   let offset=at.checked_sub(owner_at).ok_or("Title starts before its owner clip")?;
   let ramp=primitivas.iter().find(|p|p.enabled&&p.clase=="freeze_reverse"&&p.item.as_deref()==Some(owner.id.as_str())).map(|p|serde_json::from_value::<linear::retime::Ramp>(p.payload.clone())).transpose()?;
   let tau0=ramp.as_ref().map_or(0.,|r|r.integral(offset as f64));
   let tau_of=|f:u64|ramp.as_ref().map_or(f as f64,|r|r.integral((offset+f) as f64)-tau0);
   if style.spatial.is_some(){
    if !keys.valid(Some(n)){return Err(err("Keyframes de título espacial fuera de duración"))}
    kf_espacial=Some((keys,(0..n).map(|f|(tau_of(f)*1000.).round() as i64).collect::<Vec<_>>()));
   }else{
    keys.apply_to_layers(&mut scene.layers,n,tau_of)?;
   }
  }
  for l in &mut scene.layers{if l.end!=n{return Err(err("Invalid resident graphic interval"))}l.start+=at;l.end+=at;}
  let title=if let Some(c)=&style.spatial{let mut t=linear::spatial_title::Title::from_layers(&scene.layers,c,style.rgb,style.opacity)?;if let Some((keys,tau_milli))=kf_espacial.take(){t=t.with_tau(keys,tau_milli)?;}for l in &mut scene.layers{l.opacity=douno_motion_graphics::Scalar::Constant(0.);}Some(t)}else{None};
  let mut out=self.base.clone();let old_group=self.groups.iter().find(|g|g.id==*id).ok_or("Missing resident group")?;let old_ids:Vec<_>=self.base.motion.layers[old_group.layers.clone()].iter().map(|l|l.id.clone()).collect();
  for matte in &mut out.graphic_mattes{if matte.layers==old_ids{matte.layers=scene.layers.iter().map(|l|l.id.clone()).collect();}}
  out.motion.layers.clear();out.spatial_titles.clear();let mut groups=vec![];
  for g in &self.groups{let start=out.motion.layers.len();let spatial=if g.id==*id{out.motion.layers.extend(scene.layers.iter().cloned());title.as_ref().map(|t|{out.spatial_titles.push(t.clone());out.spatial_titles.len()-1})}else{out.motion.layers.extend_from_slice(&self.base.motion.layers[g.layers.clone()]);g.spatial.map(|i|{out.spatial_titles.push(self.base.spatial_titles[i].clone());out.spatial_titles.len()-1})};groups.push(super::graphic_pick::Binding{id:g.id.clone(),layers:start..out.motion.layers.len(),spatial});}
  out.validate()?;Ok((out,groups))
 }
}

pub fn proxy_root(journal:&Path)->PathBuf{journal.join("indexed-preview-v1")}
pub fn build_indexed(journal:&Path,r:&Runner)->Result<(String,u64)>{
    let p=prepare(journal,r)?;
    let report=linear::proxy::build_cancel(&p.timeline,&proxy_root(journal),480,8*1024*MIB,p.original.assume_sdr,&||r.cancel.load(std::sync::atomic::Ordering::Relaxed))?;
    r.check()?;
    if commands::view(journal)?.status.document_sha256!=p.status.document_sha256{return Err("Actualiza las copias del montaje".into())}
    Ok((p.status.document_sha256,report.disk_bytes))
}
