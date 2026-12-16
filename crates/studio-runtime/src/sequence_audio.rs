//! Journal V2 -> bounded PCM graph. Explicit alternate audio-only export;
//! The optional native dialogue path is independent of the legacy master.
#![forbid(unsafe_code)]
use super::*;
mod level;
mod clip_level;
mod versions;
pub use versions::{save_version,restore_version};
pub use level::{match_loudness,Matched};
use douno_core::project_v2::{Role,Source};
use std::collections::BTreeMap;

const MAX_SOURCE:u64=512*1024*1024;
const MAX_STAGE:u64=2*1024*1024*1024;
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct TrackMix{pub gain:f64,pub balance:f64,pub mute:bool,pub solo:bool}
pub fn audible(ctl:&TrackMix,solo:bool)->bool{if solo{ctl.solo}else{!ctl.mute}}
impl Default for TrackMix{fn default()->Self{Self{gain:1.,balance:0.,mute:false,solo:false}}}
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope{pub start:f64,pub end:f64}
#[derive(Debug,Clone,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Mix{
    #[serde(skip_serializing_if="Option::is_none")] pub match_dialogue_lufs:Option<i32>,
    #[serde(default,skip_serializing_if="BTreeMap::is_empty")] pub strips:BTreeMap<String,crate::strip::Strip>,
    #[serde(skip_serializing_if="Option::is_none")] pub stem_role:Option<String>,
    pub expected_revision:Option<u64>,
    pub expected_document_sha256:Option<String>,
    pub master_gain:f64,
    pub raw_dialogue:bool,
    pub dsp:super::audio_dsp::Settings,
    pub dialogue_bus_gain:f64,
    pub music_bus_gain:Option<f64>,
    pub tracks:BTreeMap<String,TrackMix>,
    pub dialogue_envelopes:BTreeMap<String,Envelope>,
}
impl Default for Mix{fn default()->Self{Self{match_dialogue_lufs:None,strips:Default::default(),stem_role:None,expected_revision:None,expected_document_sha256:None,master_gain:1.,raw_dialogue:false,dsp:Default::default(),dialogue_bus_gain:1.,music_bus_gain:None,tracks:BTreeMap::new(),dialogue_envelopes:BTreeMap::new()}}}
pub fn read_mix(path:&Path)->Result<Mix>{
    const LIMIT:u64=1024*1024;
    let f=File::open(path)?;let m=f.metadata()?;
    if !m.is_file()||m.len()>LIMIT{return Err(err("Invalid mix controls size/type"))}
    let mut b=Vec::new();f.take(LIMIT+1).read_to_end(&mut b)?;
    if b.len() as u64>LIMIT{return Err(err("Mix controls too large"))}
    Ok(serde_json::from_slice(&b)?)
}
/// Load a mix profile and verify its controls against the current journal.
pub fn load_profile(journal:&Path,path:&Path)->Result<Mix>{
    let mix=read_mix(path)?;
    let (doc,original,status)=commands::render_snapshot(journal)?;
    check_mix(&mix,&doc.sequence,&status,original.music_gain)?;
    Ok(mix)
}
/// Save a reusable profile, never overwrite an existing file. Revision pins are
/// validated now and removed from the saved copy; exports pin them again.
pub fn save_profile(journal:&Path,path:&Path,mix:&Mix)->Result<()>{
    let (doc,original,status)=commands::render_snapshot(journal)?;
    check_mix(mix,&doc.sequence,&status,original.music_gain)?;
    let mut saved=mix.clone();saved.expected_revision=None;saved.expected_document_sha256=None;
    save_new(path,&saved)
}
fn gain(v:f64)->bool{v.is_finite()&&(0.0..=4.0).contains(&v)}
fn check_mix(m:&Mix,seq:&douno_core::project_v2::Sequence,status:&commands::Status,music_gain:f64)->Result<()>{
    if m.expected_revision.is_some_and(|x|x!=status.revision)||m.expected_document_sha256.as_ref().is_some_and(|x|x!=&status.document_sha256){return Err(err("Stale mix controls"))}
    m.dsp.validate()?;
    if m.match_dialogue_lufs.is_some_and(|t|!(-36..=-10).contains(&t)){
        return Err(err("Invalid dialogue match target"));
    }
    if m.strips.len()>128||m.strips.iter().any(|(id,c)|!c.valid()||!seq.tracks.iter().filter(|t|t.role==Role::Dialogue).flat_map(|t|&t.items).any(|i|&i.id==id)){return Err(err("Invalid clip strip"))}
    if !gain(m.master_gain)||!gain(m.dialogue_bus_gain)||!gain(m.music_bus_gain.unwrap_or(music_gain)){return Err(err("Invalid bus/master gain"))}
    if m.tracks.len()>32||m.dialogue_envelopes.len()>128{return Err(err("Mix controls exceed limits"))}
    for (id,t) in &m.tracks{
        if !seq.tracks.iter().any(|x|&x.id==id&&matches!(x.role,Role::Dialogue|Role::Music))||!gain(t.gain)||!t.balance.is_finite()||!(-1.0..=1.0).contains(&t.balance){return Err(err("Unknown audio track or invalid mix controls"))}
    }
    for (id,e) in &m.dialogue_envelopes{
        if !seq.tracks.iter().filter(|t|t.role==Role::Dialogue).flat_map(|t|&t.items).any(|i|&i.id==id)||!gain(e.start)||!gain(e.end){return Err(err("Unknown dialogue clip or invalid envelope"))}
    }
    Ok(())
}
/// Explicit isolated diagnostic projection; never mutates the original mix.
pub(crate) fn isolate_diagnostic(j:&Path,m:&Mix,id:&str)->Result<Mix>{
 let (doc,original,status)=commands::render_snapshot(j)?;
 check_mix(m,&doc.sequence,&status,original.music_gain)?;
 let audio:Vec<_>=doc.sequence.tracks.iter().filter(|t|matches!(t.role,Role::Dialogue|Role::Music)).collect();
 if audio.len()>32||!audio.iter().any(|t|t.id==id){return Err(err("Unknown diagnostic audio track"))}
 let mut out=m.clone();
 for t in audio{let ctl=out.tracks.entry(t.id.clone()).or_default();ctl.mute=t.id!=id;ctl.solo=t.id==id;}
 Ok(out)
}
fn charge(used:&mut u64,frames:u64)->Result<u64>{
    let bytes=frames.checked_mul(8).ok_or("PCM byte overflow")?;
    if bytes==0||bytes>MAX_SOURCE{return Err(err("PCM stage exceeds individual source limit"))}
    *used=used.checked_add(bytes).ok_or("PCM stage overflow")?;
    if *used>MAX_STAGE{return Err(err("PCM staging budget exceeded"))}Ok(bytes)
}
fn stage_copy(path:&Path,target:&Path,bytes:u64,r:&Runner)->Result<String>{
    let mut f=File::open(path)?;let m=f.metadata()?;
    if !m.is_file()||m.len()!=bytes{return Err(err("Invalid cached PCM source"))}
    let mut dst=OpenOptions::new().create_new(true).write(true).open(target)?;
    let mut left=bytes;let mut b=[0u8;32768];let mut h=Sha256::new();
    while left>0{r.check()?;let n=left.min(b.len() as u64)as usize;f.read_exact(&mut b[..n])?;dst.write_all(&b[..n])?;h.update(&b[..n]);left-=n as u64;}
    let mut extra=[0;1];if f.read(&mut extra)?!=0{return Err(err("Cached PCM grew during staging"))}
    dst.sync_all()?;Ok(format!("{:x}",h.finalize()))
}
fn span(i:&douno_core::project_v2::Item)->Result<(u64,u64)>{
    let a:u64=i.timeline.start.ticks.try_into()?;let z:u64=i.timeline.end_exclusive.ticks.try_into()?;
    let c=timebase::Clock::new(i.timeline.start.rate())?;Ok((c.boundary(a)?,c.boundary(z)?))
}
fn intersects(a:u64,z:u64,start:u64,end:u64)->bool{a<end&&z>start}
pub fn render(journal:&Path,out:&Path,cache:&Path,start:u64,count:u64,mix:&Mix,r:&Runner,budget_mib:u64)->Result<Value>{render_impl(journal,out,cache,start,count,mix,r,budget_mib,None,None)}
pub fn render_cached(journal:&Path,out:&Path,cache:&Path,start:u64,count:u64,mix:&Mix,r:&Runner,budget_mib:u64,blocks:&Path,block_budget_mib:u64)->Result<Value>{render_cached_metered(journal,out,cache,start,count,mix,r,budget_mib,blocks,block_budget_mib,None)}
pub(crate) fn render_cached_metered(journal:&Path,out:&Path,cache:&Path,start:u64,count:u64,mix:&Mix,r:&Runner,budget_mib:u64,blocks:&Path,block_budget_mib:u64,meter:Option<&mut audio_graph::MeterTimeline>)->Result<Value>{
    fs::create_dir_all(cache)?;fs::create_dir_all(blocks)?;
    let a=fs::canonicalize(cache)?;let b=fs::canonicalize(blocks)?;
    if a.starts_with(&b)||b.starts_with(&a){return Err(err("Source and mix caches must be separate directories"))}
    render_impl(journal,out,&a,start,count,mix,r,budget_mib,Some((&b,block_budget_mib)),meter)
}
fn render_impl(journal:&Path,out:&Path,cache:&Path,start:u64,count:u64,mix:&Mix,r:&Runner,budget_mib:u64,blocks:Option<(&Path,u64)>,meter:Option<&mut audio_graph::MeterTimeline>)->Result<Value>{
    if out.exists()||!(64..=32768).contains(&budget_mib){return Err(err("New output and valid cache budget required"))}
    r.check()?;
    let (doc,original,status)=commands::render_snapshot(journal)?;
    let seq=&doc.sequence;doc.check_edit()?;
    timebase::Clock::new(seq.profile.fps)?.check_duration(seq.frames.try_into()?)?;
    let total:u64=seq.samples.try_into()?;let end=start.checked_add(count).ok_or("range overflow")?;
    if count==0||end>total{return Err(err("Audio range outside sequence"))}
    let preparation_start=if mix.dsp.active(){0}else{start};
    // render_snapshot verified the complete dependency fingerprint already.
    let input=doc.dependencies_sha256.clone();
    check_mix(mix,seq,&status,original.music_gain)?;
    let tracks:Vec<_>=seq.tracks.iter().filter(|t|matches!(t.role,Role::Dialogue|Role::Music)).collect();
    if tracks.len()>32||tracks.iter().map(|t|t.items.len()).sum::<usize>()>128{return Err(err("Audio graph track/clip limit"))}
    if tracks.iter().flat_map(|t|&t.items).any(|i|!i.effects.is_empty()){return Err(err("Audio effects not adapted; cannot silently omit"))}
    let _lock=Lock::new(cache)?;let cache=fs::canonicalize(cache)?;
    let scratch=Temp::new(parent(out))?;let dir=&scratch.0;
    let mut manifest=audio_graph::Manifest{schema:1,sample_rate:48000,frames:total,master_gain:mix.master_gain,
        buses:vec![audio_graph::Bus{id:"dialogue".into(),gain:mix.dialogue_bus_gain},audio_graph::Bus{id:"music".into(),gain:mix.music_bus_gain.unwrap_or(original.music_gain)}],tracks:vec![]};
    let mut pcm24_ranges=0usize;let mut native_music_ranges=0usize;let mut map=Vec::new();let mut hits=0usize;let mut prepared=0usize;let mut used=0u64;let mut dly=None;
    let mut source_alignment=HashSet::new();let mut provider=None;let mut noise_hash=None;
    let music_id=if original.music.is_empty(){None}else{Some(hash(Path::new(&original.music))?)};
    let roles=crate::roles::Roles::load(&doc)?;
    if let Some(k)=&mix.stem_role{if !tracks.iter().any(|t|t.items.iter().any(|i|roles.ancestors(roles.id(&i.id,&t.role)).any(|p|p==k))){return Err(err("No audio for selected stem"))}}
    let cut_plan=crate::transitions::plan(&doc)?;
    let mut music_items=0usize;
    let solo=tracks.iter().any(|t|mix.tracks.get(&t.id).is_some_and(|v|v.solo));
    for (ti,t) in tracks.iter().enumerate(){
        r.check()?;
        let ctl=mix.tracks.get(&t.id).cloned().unwrap_or_default();
        let id=format!("track_{ti}");let mut routed=BTreeMap::new();
        let mut track=audio_graph::Track{id,bus:if t.role==Role::Music{"music".into()}else{"dialogue".into()},gain:ctl.gain,balance:ctl.balance,mute:!audible(&ctl,solo),solo:ctl.solo,clips:vec![]};
        for i in &t.items{
            let (a,z)=span(i)?;
            let strip=mix.strips.get(&i.id).copied().unwrap_or_default();
            let fades=cut_plan.audio.get(&i.id).copied().unwrap_or_default();
            let (a,z)=(a.checked_sub(fades.pre).ok_or("Audio transition underflow")?,z.checked_add(fades.post).ok_or("Audio transition overflow")?);
            if t.role==Role::Music{
                music_items+=1;
                let Source::Loop(asset)=&i.source else{return Err(err("Expected music loop"))};
                if music_id.as_ref()!=Some(asset)||a!=0||z!=total{return Err(err("Music must be the verified full-span loop"))}
            }
            if mix.stem_role.as_ref().is_some_and(|k|!roles.ancestors(roles.id(&i.id,&t.role)).any(|p|p==k))||!roles.enabled(&i.id,&t.role)||!audible(&ctl,solo)||!intersects(a,z,preparation_start,end){continue}
            let bus=roles.bus(&i.id,&t.role);
            let track=if bus==track.bus{&mut track}else{
                if bus=="effects"&&!manifest.buses.iter().any(|b|b.id==bus){manifest.buses.push(audio_graph::Bus{id:bus.into(),gain:1.});}
                routed.entry(bus).or_insert_with(||audio_graph::Track{id:format!("track_{ti}_{bus}"),bus:bus.into(),gain:ctl.gain,balance:ctl.balance,mute:false,solo:ctl.solo,clips:vec![]})
            };
            let file=format!("source-{prepared}.raw");let target=dir.join(&file);
            if t.role==Role::Dialogue{
                let Source::Media(asset)=&i.source else{return Err(err("Expected dialogue media"))};
                let mut s=original.shots.iter().find(|s|&s.sha256==asset).ok_or("Unverified dialogue source")?.clone();
                if i.linked_group.is_none(){
                    if !media_ingestion::is_audio(&doc,asset)?{return Err(err("Unlinked dialogue requires verified audio-only source"))}
                    let offset=u64::try_from(i.source_range.start.ticks)?.checked_sub(fades.pre).ok_or("Audio handle underflow")?;let bytes=charge(&mut used,z-a)?;
                    let mut raw=File::create(&target)?;
                    douno_media_io::pcm24::decode(Path::new(&s.path),offset,z-a,&mut raw,||r.check().is_err())?;
                    drop(raw);pcm24_ranges+=1;
                    if fs::metadata(&target)?.len()!=bytes{return Err(err("Standalone audio PCM span mismatch"))}
                    let digest=apply_fades(&target,z-a,fades,strip,r)?;let envelope=mix.dialogue_envelopes.get(&i.id);track.clips.push(audio_graph::Clip{path:file.into(),sha256:digest,at:a,source_start:0,frames:z-a,gain_start:envelope.map_or(1.,|e|e.start),gain_end:envelope.map_or(1.,|e|e.end)});prepared+=1;continue;
                }
                let offset=u64::try_from(i.source_range.start.ticks)?.checked_sub(fades.pre).ok_or("Audio handle underflow")?;
                if !s.has_audio||z<=a{return Err(err("Dialogue requires aligned source with audio"))}
                s.start=offset/SPF;s.frames=(z-a)/SPF;s.dialogue=true;s.title.clear();s.template="none".into();
                let bytes=charge(&mut used,z-a)?;
                if !source_alignment.contains(asset){
                    r.check()?;let index=douno_media_io::vfr::inspect(Path::new(&s.path))?;let info=r.probe(Path::new(&s.path),false)?;
                    if !douno_linear_render::audio_origin_matches(&index,stream(&info,"audio")?){return Err(err("Dialogue A/V origins differ or are unknown"))}
                    source_alignment.insert(asset.clone());
                }
                if offset%SPF!=0||(z-a)%SPF!=0{
                    // Preserve exact 48k source span. Existing shot DSP is 30fps-
                    // indexed; never silently bypass it for a nonrepresentable trim.
                    if !mix.raw_dialogue{return Err(err("Fractional dialogue trim requires explicit raw_dialogue mix until sample-native restoration is qualified"))}
                    let end_sample=offset.checked_add(z-a).ok_or("Audio source span overflow")?;
                    let filter=format!("aresample=48000,aformat=channel_layouts=stereo,apad,atrim=start_sample={offset}:end_sample={end_sample},asetpts=PTS-STARTPTS");
                    r.ff(ss(&["-i",&s.path,"-map","0:a:0","-vn","-af",&filter,"-ac","2","-ar","48000","-f","f32le",&strpath(&target)?]),None,false)?;
                    if fs::metadata(&target)?.len()!=bytes{return Err(err("Rational dialogue PCM span mismatch"))}
                    let digest=apply_fades(&target,z-a,fades,strip,r)?;let envelope=mix.dialogue_envelopes.get(&i.id);track.clips.push(audio_graph::Clip{path:file.into(),sha256:digest,at:a,source_start:0,frames:z-a,gain_start:envelope.map_or(1.,|e|e.start),gain_end:envelope.map_or(1.,|e|e.end)});prepared+=1;continue;
                }
                if provider.is_none(){provider=Some(key(&r.run(&env::var("DOUNO_FFMPEG").unwrap_or_else(|_|"ffmpeg".into()),&ss(&["-version"]),None)?.0)?);}
                if noise_hash.is_none(){noise_hash=Some(if original.room_tone.is_empty(){String::new()}else{hash(Path::new(&original.room_tone))?});}
                let unit=Temp::new(dir)?;
                let (raw,hit)=audio_mix::cached_shot_mode(&original,&s,&cache,budget_mib*MIB,provider.as_deref().ok_or("missing provider")?,noise_hash.as_deref().ok_or("missing noise hash")?,&unit.0,r,&mut dly,mix.raw_dialogue)?;
                hits+=usize::from(hit);let mut sha=stage_copy(&raw,&target,bytes,r)?;if strip!=Default::default()||fades.incoming.is_some()||fades.outgoing.is_some(){sha=apply_fades(&target,z-a,fades,strip,r)?;}
                let envelope=mix.dialogue_envelopes.get(&i.id);
                track.clips.push(audio_graph::Clip{path:file.into(),sha256:sha,at:a,source_start:0,frames:z-a,gain_start:envelope.map_or(1.,|e|e.start),gain_end:envelope.map_or(1.,|e|e.end)});
            }else{
                // Decode from the loop origin, then trim in the output sample domain.
                // This retains the same loop phase for partial exports; no legacy fade/ducking.
                let a=a.max(preparation_start);let z=z.min(end);let bytes=charge(&mut used,z-a)?;
                if cfg!(feature="native-retime-audio")&&douno_media_io::pcm24::supports_loop(Path::new(&original.music)){
                    let mut raw=File::create(&target)?;
                    douno_media_io::pcm24::decode_loop(Path::new(&original.music),a,z-a,&mut raw,||r.check().is_err())?;
                    drop(raw);native_music_ranges+=1;
                }else{
                let filter=format!("aresample=48000,aformat=channel_layouts=stereo,atrim=start_sample={a}:end_sample={z},asetpts=PTS-STARTPTS");
                r.ff(ss(&["-stream_loop","-1","-i",&original.music,"-map","0:a:0","-vn","-af",&filter,"-t",&format!("{:.9}",(z-a)as f64/48000.),"-ac","2","-ar","48000","-f","f32le",&strpath(&target)?]),None,false)?;
                }
                if fs::metadata(&target)?.len()!=bytes{return Err(err("Music loop range length mismatch"))}
                track.clips.push(audio_graph::Clip{path:file.into(),sha256:hash(&target)?,at:a,source_start:0,frames:z-a,gain_start:1.,gain_end:1.});
            }
            prepared+=1;
        }
        for lane in std::iter::once(track).chain(routed.into_values()){
            map.push(json!({"graph_id":lane.id,"journal_track":t.id,"role":t.role}));
            manifest.tracks.push(lane);
        }
    }
    if music_items!=usize::from(music_id.is_some()){return Err(err("Music loop differs from verified original"))}
    if manifest.tracks.is_empty(){manifest.tracks.push(audio_graph::Track{id:"silence".into(),bus:"dialogue".into(),gain:1.,balance:0.,mute:false,solo:false,clips:vec![]});}
    let clip_match=clip_level::apply(dir,&mut manifest,mix.match_dialogue_lufs,r)?;
    let mp=dir.join("graph.json");save_new(&mp,&manifest)?;
    let pcm=dir.join("result.raw");let receipt=if mix.dsp.active(){
        if let Some((path,_))=blocks{
            let mut name=path.as_os_str().to_os_string();name.push(".dsp-state");let state=PathBuf::from(name);
            fs::create_dir_all(&state)?;let state=fs::canonicalize(state)?;
            if state.starts_with(&cache)||cache.starts_with(&state)||state.starts_with(path)||path.starts_with(&state){return Err(err("DSP state cache must be separate"))}
            audio_graph::render_dsp_checkpointed_metered(&mp,&pcm,start,count,r,&mix.dsp,&state,meter)?
        }else{audio_graph::render_dsp(&mp,&pcm,start,count,r,&mix.dsp)?}
    }else if let Some((path,budget))=blocks{audio_graph::render_cached_metered(&mp,&pcm,start,count,r,path,budget,meter)?}else{audio_graph::render(&mp,&pcm,start,count,r)?};
    r.check()?;
    if fingerprint(&original)?!=input{return Err(err("Sequence dependencies changed during audio export"))}
    let current=commands::status(journal)?;
    if current.revision!=status.revision||current.document_sha256!=status.document_sha256{return Err(err("Journal changed during audio export"))}
    let controls_sha256=key(mix)?;
    let result=json!({"clip_match":clip_match,"provider":"journal_v2_native_range_audio","native_pcm24_ranges":pcm24_ranges,"native_music_ranges":native_music_ranges,"revision":status.revision,"document_sha256":status.document_sha256,"input_sha256":input,"controls_sha256":controls_sha256,"dsp_settings":mix.dsp,"mix_cache_bypass_reason":if mix.dsp.active(){Some("stateful_dsp_uses_prefix_checkpoints_when_available")}else{None},"source_cache_hits":hits,"prepared_sources":prepared,"staged_pcm_bytes":used,"track_map":map,"raw_dialogue":mix.raw_dialogue,"legacy_normalization_applied":false,"legacy_ducking_applied":false,"legacy_music_fade_applied":false,"mix":receipt});
    r.check()?;fs::hard_link(pcm,out)?;Ok(result)
}

/// Export a standards-compatible IEEE float stereo WAV from the actual cached
/// journal mixer. No transcoder is used for the WAV container.
pub fn render_wav(journal:&Path,out:&Path,cache:&Path,start:u64,count:u64,mix:&Mix,r:&Runner,budget_mib:u64,blocks:&Path,block_budget_mib:u64)->Result<Value>{
    if out.exists()||out.extension().and_then(|s|s.to_str()).is_none_or(|s|!s.eq_ignore_ascii_case("wav")){return Err(err("New WAV output required"))}
    let bytes=count.checked_mul(8).ok_or("WAV size overflow")?;
    let data:u32=bytes.try_into()?;let riff=data.checked_add(48).ok_or("RIFF size overflow")?;
    let frames:u32=count.try_into()?;
    if count==0||count>48_000*timebase::MAX_SECONDS{return Err(err("WAV range outside supported duration"))}
    let scratch=Temp::new(parent(out))?;let raw=scratch.0.join("audio.raw");let path=scratch.0.join("audio.wav");
    let mut report=render_cached(journal,&raw,cache,start,count,mix,r,budget_mib,blocks,block_budget_mib)?;
    if fs::metadata(&raw)?.len()!=bytes{return Err(err("WAV PCM length mismatch"))}
    let mut f=File::open(&raw)?;let mut w=std::io::BufWriter::new(OpenOptions::new().write(true).create_new(true).open(&path)?);
    w.write_all(b"RIFF")?;w.write_all(&riff.to_le_bytes())?;w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;w.write_all(&3u16.to_le_bytes())?;w.write_all(&2u16.to_le_bytes())?;
    w.write_all(&48000u32.to_le_bytes())?;w.write_all(&384000u32.to_le_bytes())?;
    w.write_all(&8u16.to_le_bytes())?;w.write_all(&32u16.to_le_bytes())?;
    w.write_all(b"fact")?;w.write_all(&4u32.to_le_bytes())?;w.write_all(&frames.to_le_bytes())?;
    w.write_all(b"data")?;w.write_all(&data.to_le_bytes())?;
    let mut remaining=bytes;let mut buf=[0u8;32768];let mut digest=Sha256::new();
    while remaining>0{r.check()?;let n=remaining.min(buf.len()as u64)as usize;f.read_exact(&mut buf[..n])?;digest.update(&buf[..n]);w.write_all(&buf[..n])?;remaining-=n as u64;}
    let mut extra=[0u8;1];
    let pcm_sha=format!("{:x}",digest.finalize());
    if f.read(&mut extra)?!=0||report["mix"]["output_sha256"].as_str()!=Some(pcm_sha.as_str()){return Err(err("WAV PCM integrity mismatch"))}
    w.flush()?;w.get_ref().sync_all()?;drop(w);
    let sha=hash(&path)?;let current=commands::status(journal)?;
    if report["revision"].as_u64()!=Some(current.revision)||report["document_sha256"].as_str()!=Some(current.document_sha256.as_str()){return Err(err("Journal changed during WAV export"))}
    report["container"]=json!("wav_ieee_float32_stereo");report["file_sha256"]=json!(sha);
    r.check()?;fs::hard_link(path,out)?;Ok(report)
}

#[cfg(test)]mod tests{
    use super::*;
    #[test]fn stage_limits_and_overlap(){
        let mut n=0;assert_eq!(charge(&mut n,1).unwrap(),8);assert!(charge(&mut n,u64::MAX).is_err());
        assert!(!intersects(0,10,10,20));assert!(intersects(0,11,10,20));
        assert!(charge(&mut n,MAX_SOURCE/8+1).is_err());
        let mut n=MAX_STAGE;assert!(charge(&mut n,1).is_err());
    }
    #[test]fn controls_defaults_and_unknown_fields(){
        let m:Mix=serde_json::from_str("{}").unwrap();assert_eq!(m.master_gain,1.);assert!(m.music_bus_gain.is_none());
        assert!(serde_json::from_str::<Mix>("{\"unexpected\":1}").is_err());
        assert!(serde_json::from_str::<TrackMix>("{\"gain\":1,\"typo\":2}").is_err());
    }
}

#[test]fn editorial_tools_solo_audibility(){let mut t=TrackMix::default();assert!(audible(&t,false));assert!(!audible(&t,true));t.mute=true;assert!(!audible(&t,false));t.solo=true;assert!(audible(&t,true));assert!(!audible(&t,false));}

/// The staged file is private to this render. Never touch the original or shared PCM cache.
fn apply_fades(path:&Path,n:u64,f:crate::transitions::Fades,strip:crate::strip::Strip,r:&Runner)->Result<String>{
 use std::io::{Seek,SeekFrom};
 let matrix=strip.matrix();
 if strip==Default::default()&&f.incoming.is_none()&&f.outgoing.is_none(){return hash(path)}
 let mut file=OpenOptions::new().read(true).write(true).open(path)?;
 let mut buf=[0u8;4096];let mut at=0;
 while at<n{
 r.check()?;let len=(n-at).min(512) as usize*8;file.read_exact(&mut buf[..len])?;
 for (i,frame) in buf[..len].chunks_exact_mut(8).enumerate(){
 let gain=f.gain(at+i as u64,n)*strip.gain(at+i as u64,n,f);
 for (c,m) in frame.chunks_exact_mut(4).zip(matrix){let x=f32::from_le_bytes(c.try_into()?);c.copy_from_slice(&(x*gain*m).to_le_bytes());}
 }
 file.seek(SeekFrom::Start(at*8))?;file.write_all(&buf[..len])?;at+=len as u64/8;
 }
 drop(file);hash(path)
}
