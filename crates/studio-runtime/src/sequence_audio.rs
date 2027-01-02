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
    /// Perfil de ruido (0,25–10 s, medio o PCM f32le `.raw`) para la etapa
    /// espectral de la limpieza aprobada. Sin él se usa el room tone del
    /// proyecto; sin ninguno, la etapa espectral se abstiene en el export.
    #[serde(default,skip_serializing_if="Option::is_none")] pub cleanup_noise:Option<String>,
    pub expected_revision:Option<u64>,
    pub expected_document_sha256:Option<String>,
    pub master_gain:f64,
    pub raw_dialogue:bool,
    pub dsp:super::audio_dsp::Settings,
    pub dialogue_bus_gain:f64,
    pub music_bus_gain:Option<f64>,
    /// Inserts/sends/automatización del grafo de buses realtime
    /// (restauración, reverb, limitador true-peak, ganancia) sobre
    /// los buses dialogue/music/effects y el máster (`"master"`).
    /// Vacío = mezcla sin inserts (el layout 5.1 sigue siendo grafo).
    #[serde(default,skip_serializing_if="grafo_vacio")] pub grafo:audio_graph::GrafoConfig,
    /// Layout de la mezcla de secuencia: "stereo" (defecto) o "5.1".
    /// Con 5.1 los buses dialogue/music/effects son 5.1 reales:
    /// diálogo a centro, música/efectos a L/R+Ls/Rs(-6 dB)+LFE por
    /// cruce 120 Hz, inserts enlazados a 6 canales, PDC y
    /// automatización por muestra, salida PCM/WAV de 6 canales con
    /// QC medido en el informe (`mix.qc`).
    #[serde(default,skip_serializing_if="Option::is_none")] pub master_layout:Option<String>,
    pub tracks:BTreeMap<String,TrackMix>,
    pub dialogue_envelopes:BTreeMap<String,Envelope>,
}
fn grafo_vacio(g:&audio_graph::GrafoConfig)->bool{!g.activo()}
impl Mix{
    pub fn es_51(&self)->bool{self.master_layout.as_deref()==Some("5.1")}
    pub fn channels(&self)->usize{if self.es_51(){6}else{2}}
}
/// Bus de secuencia con su layout/destino según la mezcla: en 5.1
/// diálogo a centro y música/efectos a lr_surround.
fn bus_secuencia(id:&str,gain:f64,es_51:bool)->audio_graph::Bus{
    if es_51{
        audio_graph::Bus{id:id.into(),gain,layout:Some("5.1".into()),destino_51:Some(if id=="dialogue"{"centro".into()}else{"lr_surround".into()})}
    }else{
        audio_graph::Bus{id:id.into(),gain,layout:None,destino_51:None}
    }
}
impl Default for Mix{fn default()->Self{Self{grafo:Default::default(),master_layout:None,match_dialogue_lufs:None,strips:Default::default(),stem_role:None,cleanup_noise:None,expected_revision:None,expected_document_sha256:None,master_gain:1.,raw_dialogue:false,dsp:Default::default(),dialogue_bus_gain:1.,music_bus_gain:None,tracks:BTreeMap::new(),dialogue_envelopes:BTreeMap::new()}}}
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
/// Validación estructural de la mezcla (sin referencias a la
/// secuencia): es la que exige el journal en cada transacción/replay
/// para la mezcla de escritorio journalada (`mezcla_cues`). Las
/// referencias a pistas/clips las gatea `check_mix` al renderizar.
pub fn validar_estructura(m:&Mix)->Result<()>{
    m.dsp.validate()?;
    m.grafo.validar().map_err(|e|err(e.to_string()))?;
    if !matches!(m.master_layout.as_deref(),None|Some("stereo")|Some("5.1")){return Err(err("master_layout de secuencia no soportado: stereo|5.1"))}
    let buses_grafo=["dialogue","music","effects"];
    if m.grafo.inserts.iter().any(|i|!buses_grafo.contains(&i.bus())&&i.bus()!="master")||m.grafo.sends.iter().any(|x|!buses_grafo.contains(&x.desde.as_str())||!buses_grafo.contains(&x.hacia.as_str()))||m.grafo.faders.iter().any(|f|!buses_grafo.contains(&f.bus.as_str())){return Err(err("El grafo de buses solo admite dialogue/music/effects/master en la mezcla de secuencia"))}
    if m.match_dialogue_lufs.is_some_and(|t|!(-36..=-10).contains(&t)){
        return Err(err("Invalid dialogue match target"));
    }
    if m.strips.len()>128||m.strips.values().any(|c|!c.valid()){return Err(err("Invalid clip strip"))}
    if !gain(m.master_gain)||!gain(m.dialogue_bus_gain)||m.music_bus_gain.is_some_and(|g|!gain(g)){return Err(err("Invalid bus/master gain"))}
    if m.tracks.len()>32||m.dialogue_envelopes.len()>128{return Err(err("Mix controls exceed limits"))}
    for t in m.tracks.values(){
        if !gain(t.gain)||!t.balance.is_finite()||!(-1.0..=1.0).contains(&t.balance){return Err(err("Invalid mix track controls"))}
    }
    for e in m.dialogue_envelopes.values(){
        if !gain(e.start)||!gain(e.end){return Err(err("Invalid dialogue envelope"))}
    }
    Ok(())
}
fn check_mix(m:&Mix,seq:&douno_core::project_v2::Sequence,status:&commands::Status,music_gain:f64)->Result<()>{
    if m.expected_revision.is_some_and(|x|x!=status.revision)||m.expected_document_sha256.as_ref().is_some_and(|x|x!=&status.document_sha256){return Err(err("Stale mix controls"))}
    validar_estructura(m)?;
    if !gain(m.music_bus_gain.unwrap_or(music_gain)){return Err(err("Invalid bus/master gain"))}
    if m.strips.keys().any(|id|!seq.tracks.iter().filter(|t|t.role==Role::Dialogue).flat_map(|t|&t.items).any(|i|&i.id==id)){return Err(err("Invalid clip strip"))}
    for id in m.tracks.keys(){
        if !seq.tracks.iter().any(|x|&x.id==id&&matches!(x.role,Role::Dialogue|Role::Music)){return Err(err("Unknown audio track or invalid mix controls"))}
    }
    for id in m.dialogue_envelopes.keys(){
        if !seq.tracks.iter().filter(|t|t.role==Role::Dialogue).flat_map(|t|&t.items).any(|i|&i.id==id){return Err(err("Unknown dialogue clip or invalid envelope"))}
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
    // render_snapshot verified the complete dependency fingerprint already.
    let input=doc.dependencies_sha256.clone();
    check_mix(mix,seq,&status,original.music_gain)?;
    // Ganancia LUFS del plan aprobado (mezcla journalada): se aplica sobre
    // el master del grafo, antes de la limpieza aprobada. Fuera del
    // presupuesto del grafo se abstiene explícita, nunca se recorta.
    let mezcla=super::primitivas::mezcla(&doc)?;
    let master_gain=match &mezcla{
        Some(m)=>{
            let g=mix.master_gain*10f64.powf(m.gain_db/20.);
            if !(0.0..=4.0).contains(&g){return Err(err(format!("Abstención de export: master {:.2} x ganancia del plan {:+.2} dB = {g:.2} fuera del presupuesto 0..4 del grafo",mix.master_gain,m.gain_db)))}
            g
        }
        None=>mix.master_gain,
    };
    // Limpieza de audio journalada aprobada por digest. Solo cadena DSP:
    // es el DSP efectivo del grafo (como hasta ahora). Con etapas de
    // excerpt (de-click/de-hum/espectral/de-esser/normalización, incluido
    // el preset de diálogo completo) el export completo la ejecuta por
    // streaming con memoria acotada (`clean_stream`, bit-exacto salvo el
    // umbral de de-click y la ganancia LUFS declarados) sobre la mezcla
    // ya renderizada: el grafo va sin DSP —la cadena DSP viaja dentro de
    // la limpieza, sin duplicar— y el diálogo va crudo, porque la cadena
    // aprobada sustituye a la restauración legacy en vez de sumarse a ella.
    let limpieza=super::primitivas::read(&doc)?.into_iter().find(|r|r.enabled&&r.clase=="audio_cleanup");
    let cleanup:Option<super::audio_cleanup::Cleanup>=match &limpieza{
        Some(r)=>Some(serde_json::from_value(r.payload.clone())?),
        None=>None,
    };
    let streaming=cleanup.as_ref().is_some_and(|c|c.declick.is_some()||c.dehum.is_some()||c.deesser.is_some()||c.noise_reduction_db.is_some()||c.target_lufs.is_some());
    if streaming&&count>super::audio_cleanup::MAX_STREAM_FRAMES{return Err(err("Limpieza por streaming: el rango supera el límite de 2 h"))}
    if streaming&&mix.es_51(){return Err(err("Abstención de export: limpieza aprobada por streaming (estéreo, sobre la mezcla) con master_layout 5.1 no está cableada; exporta en estéreo o retira la limpieza del journal, no se publica un 5.1 limpiado por pares"))}
    // Estiramiento τ journalado del plan de corrientes: la geometría ya
    // vive en el dominio de salida y cada clip de diálogo consume
    // τ(z) − τ(a) muestras de fuente, estiradas con WSOLA determinista
    // hasta su span de salida. La restauración legacy por shot es
    // indexada a frames del material, así que el diálogo va crudo
    // (declarado en el informe), como con la limpieza por streaming.
    let estiramiento=super::primitivas::estiramiento(&doc)?;
    let mapa_tau=match &estiramiento{Some(e)=>Some(e.mapa()?),None=>None};
    let raw_forced=(streaming||mapa_tau.is_some())&&!mix.raw_dialogue;
    let mix_owned;
    let mix=if cleanup.is_some()||mapa_tau.is_some(){
        if let Some(c)=&cleanup{
            if mix.dsp.active()&&serde_json::to_value(&mix.dsp)?!=serde_json::to_value(&c.dsp)?{return Err(err("Conflicto: el mix trae DSP propio y el journal una limpieza aprobada; elige uno"))}
        }
        mix_owned=Mix{dsp:cleanup.as_ref().map_or_else(||mix.dsp.clone(),|c|c.dsp.clone()),raw_dialogue:mix.raw_dialogue||streaming||mapa_tau.is_some(),..mix.clone()};
        &mix_owned
    }else{mix};
    // Con grafo activo el estado DSP exige el prefijo desde 0
    // (continuidad exacta del rango), como con la cadena DSP.
    let preparation_start=if (mix.dsp.active()&&!streaming)||mix.grafo.activo()||mix.es_51(){0}else{start};
    let tracks:Vec<_>=seq.tracks.iter().filter(|t|matches!(t.role,Role::Dialogue|Role::Music)).collect();
    if tracks.len()>32||tracks.iter().map(|t|t.items.len()).sum::<usize>()>128{return Err(err("Audio graph track/clip limit"))}
    if tracks.iter().flat_map(|t|&t.items).any(|i|!i.effects.is_empty()){return Err(err("Audio effects not adapted; cannot silently omit"))}
    let _lock=Lock::new(cache)?;let cache=fs::canonicalize(cache)?;
    let scratch=Temp::new(parent(out))?;let dir=&scratch.0;
    let es_51=mix.es_51();
    let mut manifest=audio_graph::Manifest{schema:1,sample_rate:48000,frames:total,master_gain,
        buses:vec![bus_secuencia("dialogue",mix.dialogue_bus_gain,es_51),bus_secuencia("music",mix.music_bus_gain.unwrap_or(original.music_gain),es_51)],grafo:mix.grafo.clone(),master_layout:mix.master_layout.clone(),tracks:vec![]};
    // Un insert/send sobre effects sin material enrutado sigue
    // siendo un bus real (silencio), no un error de bus desconocido.
    if (mix.grafo.inserts.iter().any(|i|i.bus()=="effects")||mix.grafo.sends.iter().any(|x|x.desde=="effects"||x.hacia=="effects")||mix.grafo.faders.iter().any(|f|f.bus=="effects"))&&!manifest.buses.iter().any(|b|b.id=="effects"){manifest.buses.push(bus_secuencia("effects",1.,es_51));}
    let mut pcm24_ranges=0usize;let mut native_music_ranges=0usize;let mut map=Vec::new();let mut hits=0usize;let mut prepared=0usize;let mut used=0u64;let mut dly=None;let mut estirados=0usize;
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
                if bus=="effects"&&!manifest.buses.iter().any(|b|b.id==bus){manifest.buses.push(bus_secuencia(bus,1.,es_51));}
                routed.entry(bus).or_insert_with(||audio_graph::Track{id:format!("track_{ti}_{bus}"),bus:bus.into(),gain:ctl.gain,balance:ctl.balance,mute:false,solo:ctl.solo,clips:vec![]})
            };
            let file=format!("source-{prepared}.raw");let target=dir.join(&file);
            if t.role==Role::Dialogue{
                let Source::Media(asset)=&i.source else{return Err(err("Expected dialogue media"))};
                let mut s=original.shots.iter().find(|s|&s.sha256==asset).ok_or("Unverified dialogue source")?.clone();
                // Recorte local de τ para este clip: consume
                // τ(z) − τ(a) muestras de fuente y produce z − a.
                let local_tau=match &mapa_tau{
                    Some(m)=>{
                        if fades.pre>0||fades.post>0{return Err(err(format!("Abstención de export: el diálogo {} tiene handles de transición sobre un τ aplicado; esa composición no está cableada y no se aproxima en silencio",i.id)))}
                        Some(m.recorte(a,z).map_err(|e|err(format!("Abstención de export: diálogo {} no estirable con WSOLA: {e}",i.id)))?)
                    }
                    None=>None,
                };
                let consumida=local_tau.as_ref().map_or(z-a,|m|m.duracion_fuente());
                if i.linked_group.is_none(){
                    if !media_ingestion::is_audio(&doc,asset)?{return Err(err("Unlinked dialogue requires verified audio-only source"))}
                    let offset=u64::try_from(i.source_range.start.ticks)?.checked_sub(fades.pre).ok_or("Audio handle underflow")?;let _bytes=charge(&mut used,consumida.max(z-a))?;
                    let mut raw=File::create(&target)?;
                    douno_media_io::pcm24::decode(Path::new(&s.path),offset,consumida,&mut raw,||r.check().is_err())?;
                    drop(raw);pcm24_ranges+=1;
                    if fs::metadata(&target)?.len()!=consumida*8{return Err(err("Standalone audio PCM span mismatch"))}
                    if let Some(m)=&local_tau{estirar_archivo(&target,m,r)?;estirados+=1;}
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
                if let Some(m)=&local_tau{
                    // τ aplicado: decodificación exacta en muestras de
                    // la fuente consumida y WSOLA hasta el span de
                    // salida; sin restauración legacy (diálogo crudo
                    // forzado y declarado en el informe).
                    let _bytes=charge(&mut used,consumida.max(z-a))?;
                    let end_sample=offset.checked_add(consumida).ok_or("Audio source span overflow")?;
                    let filter=format!("aresample=48000,aformat=channel_layouts=stereo,apad,atrim=start_sample={offset}:end_sample={end_sample},asetpts=PTS-STARTPTS");
                    r.ff(ss(&["-i",&s.path,"-map","0:a:0","-vn","-af",&filter,"-ac","2","-ar","48000","-f","f32le",&strpath(&target)?]),None,false)?;
                    if fs::metadata(&target)?.len()!=consumida*8{return Err(err("Dialogue PCM span mismatch before WSOLA stretch"))}
                    estirar_archivo(&target,m,r)?;estirados+=1;
                    let digest=apply_fades(&target,z-a,fades,strip,r)?;let envelope=mix.dialogue_envelopes.get(&i.id);track.clips.push(audio_graph::Clip{path:file.into(),sha256:digest,at:a,source_start:0,frames:z-a,gain_start:envelope.map_or(1.,|e|e.start),gain_end:envelope.map_or(1.,|e|e.end)});prepared+=1;continue;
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
    let pcm=dir.join("result.raw");let receipt=if mix.dsp.active()&&!streaming{
        if let Some((path,_))=blocks{
            let mut name=path.as_os_str().to_os_string();name.push(".dsp-state");let state=PathBuf::from(name);
            fs::create_dir_all(&state)?;let state=fs::canonicalize(state)?;
            if state.starts_with(&cache)||cache.starts_with(&state)||state.starts_with(path)||path.starts_with(&state){return Err(err("DSP state cache must be separate"))}
            audio_graph::render_dsp_checkpointed_metered(&mp,&pcm,start,count,r,&mix.dsp,&state,meter)?
        }else{audio_graph::render_dsp(&mp,&pcm,start,count,r,&mix.dsp)?}
    }else if let Some((path,budget))=blocks{audio_graph::render_cached_metered(&mp,&pcm,start,count,r,path,budget,meter)?}else{audio_graph::render(&mp,&pcm,start,count,r)?};
    r.check()?;
    // Limpieza aprobada por streaming sobre la mezcla del rango. La
    // salida limpia vive en el scratch hasta verificar journal y
    // dependencias: un error a mitad descarta el parcial explícito y el
    // export no se publica (nunca un prefijo limpio como si fuera total).
    let mut final_pcm=pcm.clone();
    let mut cleanup_report:Value=Value::Null;
    if streaming{
        let c=cleanup.as_ref().expect("streaming implies cleanup");
        let (profile,profile_info)=if c.noise_reduction_db.is_some(){
            let (path,origin)=match &mix.cleanup_noise{
                Some(p)=>(PathBuf::from(p),"mix.cleanup_noise"),
                None if !original.room_tone.is_empty()=>(PathBuf::from(&original.room_tone),"room_tone"),
                None=>return Err(err("Abstención de export: la limpieza aprobada incluye reducción espectral y no hay perfil de ruido (mix.cleanup_noise ni room tone del proyecto); no se publica nada parcial")),
            };
            let frames=noise_profile(&path,dir,r)?;
            let info=json!({"origin":origin,"path":strpath(&path)?,"sha256":hash(&path)?,"frames":frames.len()});
            (Some(frames),info)
        }else{(None,Value::Null)};
        let cleaned=dir.join("cleaned.raw");
        let report=run_cleanup_stream(&pcm,&cleaned,count,profile.as_deref(),c,r)
            .map_err(|e|err(format!("Limpieza aprobada por streaming falló ({e}); salida parcial descartada, no se publicó export")))?;
        cleanup_report=json!({
            "registro":limpieza.as_ref().map(|r|json!({"id":r.id,"digest":r.digest,"motivos":r.motivos})),
            "mode":"streaming_bounded_memory",
            "range_start":start,"frames":count,
            "noise_profile":profile_info,
            "raw_dialogue_forced":raw_forced,
            "meter_scope":"pistas/buses de la mezcla antes de la limpieza master",
            "report":report,
        });
        final_pcm=cleaned;
    }
    if fingerprint(&original)?!=input{return Err(err("Sequence dependencies changed during audio export"))}
    let current=commands::status(journal)?;
    if current.revision!=status.revision||current.document_sha256!=status.document_sha256{return Err(err("Journal changed during audio export"))}
    let controls_sha256=key(mix)?;
    // Origen declarado: journal si la mezcla renderizada es la
    // journalada en el documento (sin pines/stem/solo de entrega);
    // explícita si es una variante diagnóstica (A/B, análisis).
    let mezcla_origen=match super::mezcla_cues::mezcla(&doc)?{
        Some(journal)=>{
            let sin_solo=|m:&Mix|{let mut m=super::mezcla_cues::mezcla_canonica(m);for t in m.tracks.values_mut(){t.solo=false;}m};
            if serde_json::to_value(sin_solo(&journal))?==serde_json::to_value(sin_solo(mix))?{"journal"}else{"explicita_difiere_del_journal"}
        }
        None=>"explicita_sin_journal",
    };
    let output_sha256=hash(&final_pcm)?;
    let result=json!({"audio_cleanup_registro":limpieza.as_ref().map(|r|json!({"id":r.id,"digest":r.digest,"motivos":r.motivos})),"audio_cleanup":cleanup_report,"mezcla_aplicada":mezcla.as_ref().map(|m|json!({"gain_db":m.gain_db,"ceiling_dbtp":m.ceiling_dbtp,"origen":m.origen,"digest":m.digest,"master_gain_efectivo":master_gain,"orden":"antes_de_la_limpieza_aprobada"})),"estiramiento_aplicado":estiramiento.as_ref().map(|e|json!({"nodos":e.nodos,"origen":e.origen,"digest":e.digest,"velocidad_media":mapa_tau.as_ref().map(|m|m.velocidad_media()),"clips_dialogo_estirados":estirados,"metodo":"WSOLA determinista (granos 1024, salto 256, rango seguro [0,5x, 2x])","raw_dialogue_forced":raw_forced})),"output_sha256":output_sha256,"clip_match":clip_match,"provider":"journal_v2_native_range_audio","native_pcm24_ranges":pcm24_ranges,"native_music_ranges":native_music_ranges,"revision":status.revision,"document_sha256":status.document_sha256,"input_sha256":input,"controls_sha256":controls_sha256,"mezcla_origen":mezcla_origen,"dsp_settings":mix.dsp,"master_layout":if es_51{"5.1"}else{"stereo"},"channels":mix.channels(),"mix_cache_bypass_reason":if mix.grafo.activo()||es_51{Some("bus_graph_stateful_inserts_process_prefix_from_zero")}else if mix.dsp.active()&&!streaming{Some("stateful_dsp_uses_prefix_checkpoints_when_available")}else{None},"source_cache_hits":hits,"prepared_sources":prepared,"staged_pcm_bytes":used,"track_map":map,"raw_dialogue":mix.raw_dialogue,"legacy_normalization_applied":false,"legacy_ducking_applied":false,"legacy_music_fade_applied":false,"mix":receipt});
    r.check()?;fs::hard_link(final_pcm,out)?;Ok(result)
}

/// SHA-256 del PCM realmente publicado por un export de audio: con
/// limpieza por streaming es el PCM limpio; sin ella, el del grafo
/// (`mix.output_sha256`). Los consumidores verifican contra esto.
pub fn output_sha256(report:&Value)->Option<&str>{
    report["output_sha256"].as_str().or_else(||output_sha256(&report))
}

/// Bloques PCM f32le estéreo releídos del scratch en cada pasada de
/// `clean_stream`: memoria acotada por bloque, nunca por duración.
struct PcmBlocks{file:BufReader<File>,remaining:u64}
impl Iterator for PcmBlocks{
    type Item=Result<Vec<[f32;2]>>;
    fn next(&mut self)->Option<Self::Item>{
        if self.remaining==0{return None}
        let n=self.remaining.min(48000) as usize;
        let mut bytes=vec![0u8;n*8];
        match self.file.read_exact(&mut bytes){
            Ok(())=>{self.remaining-=n as u64;Some(Ok(bytes.chunks_exact(8).map(|c|[f32::from_le_bytes(c[..4].try_into().unwrap()),f32::from_le_bytes(c[4..].try_into().unwrap())]).collect()))}
            Err(e)=>{self.remaining=0;Some(Err(Box::new(e)))}
        }
    }
}

/// Ejecuta la limpieza aprobada por streaming de `input` a `cleaned`.
/// Ante cualquier error borra la salida parcial antes de propagar: el
/// llamador nunca puede publicar un prefijo como export completo.
fn run_cleanup_stream(input:&Path,cleaned:&Path,count:u64,noise:Option<&[[f32;2]]>,c:&super::audio_cleanup::Cleanup,r:&Runner)->Result<super::audio_cleanup::CleanupStreamReport>{
    let run=||->Result<super::audio_cleanup::CleanupStreamReport>{
        if fs::metadata(input)?.len()!=count*8{return Err(err("PCM de mezcla con longitud inesperada antes de limpiar"))}
        let mut writer=io::BufWriter::new(OpenOptions::new().create_new(true).write(true).open(cleaned)?);
        let mut written=0u64;
        let report=super::audio_cleanup::clean_stream(
            ||Ok(PcmBlocks{file:BufReader::new(File::open(input)?),remaining:count}),
            noise,c,r,
            |block|{
                let mut bytes=Vec::with_capacity(block.len()*8);
                for f in block{bytes.extend_from_slice(&f[0].to_le_bytes());bytes.extend_from_slice(&f[1].to_le_bytes());}
                writer.write_all(&bytes)?;
                written+=block.len() as u64;
                Ok(())
            },
        )?;
        writer.flush()?;writer.get_ref().sync_all()?;
        if written!=count||report.frames!=count||fs::metadata(cleaned)?.len()!=count*8{return Err(err("La limpieza por streaming cambió la longitud del programa"))}
        Ok(report)
    };
    match run(){
        Ok(report)=>Ok(report),
        Err(e)=>{let _=fs::remove_file(cleaned);Err(e)}
    }
}

/// Perfil de ruido 0,25–10 s: PCM f32le `.raw` directo o medio decodificado
/// a estéreo 48 kHz (mismo contrato que el room tone legacy).
fn noise_profile(path:&Path,dir:&Path,r:&Runner)->Result<Vec<[f32;2]>>{
    let raw=if path.extension().and_then(|s|s.to_str()).is_some_and(|s|s.eq_ignore_ascii_case("raw")){
        fs::read(path)?
    }else{
        let decoded=dir.join("cleanup-noise.raw");
        r.ff(ss(&["-i",&strpath(path)?,"-map","0:a:0","-vn","-af","aresample=48000,aformat=channel_layouts=stereo","-t","10.001","-ac","2","-ar","48000","-f","f32le",&strpath(&decoded)?]),None,false)?;
        fs::read(&decoded)?
    };
    if raw.is_empty()||raw.len()%8!=0{return Err(err("Perfil de ruido PCM f32le estéreo inválido"))}
    let frames:Vec<[f32;2]>=raw.chunks_exact(8).map(|c|[f32::from_le_bytes(c[..4].try_into().unwrap()),f32::from_le_bytes(c[4..].try_into().unwrap())]).collect();
    if !(12000..=480000).contains(&frames.len())||frames.iter().flatten().any(|v|!v.is_finite()){return Err(err("Perfil de ruido fuera de 0,25–10 s o con muestras inválidas"))}
    Ok(frames)
}

/// Export a standards-compatible IEEE float WAV (stereo, or 5.1
/// WAVE_FORMAT_EXTENSIBLE with channel mask FL FR FC LFE SL SR) from
/// the actual cached journal mixer. No transcoder is used for the
/// WAV container; el QC del informe viene medido sobre este PCM.
pub fn render_wav(journal:&Path,out:&Path,cache:&Path,start:u64,count:u64,mix:&Mix,r:&Runner,budget_mib:u64,blocks:&Path,block_budget_mib:u64)->Result<Value>{
    if out.exists()||out.extension().and_then(|s|s.to_str()).is_none_or(|s|!s.eq_ignore_ascii_case("wav")){return Err(err("New WAV output required"))}
    let channels=mix.channels() as u64;
    let bytes=count.checked_mul(channels*4).ok_or("WAV size overflow")?;
    let data:u32=bytes.try_into()?;
    let header:u32=if channels==6{72}else{48};
    let riff=data.checked_add(header).ok_or("RIFF size overflow")?;
    let frames:u32=count.try_into()?;
    if count==0||count>48_000*timebase::MAX_SECONDS{return Err(err("WAV range outside supported duration"))}
    let scratch=Temp::new(parent(out))?;let raw=scratch.0.join("audio.raw");let path=scratch.0.join("audio.wav");
    let mut report=render_cached(journal,&raw,cache,start,count,mix,r,budget_mib,blocks,block_budget_mib)?;
    if report["channels"].as_u64()!=Some(channels)||report["mix"]["channels"].as_u64()!=Some(channels){return Err(err("WAV channel count differs from mix layout"))}
    if fs::metadata(&raw)?.len()!=bytes{return Err(err("WAV PCM length mismatch"))}
    let mut f=File::open(&raw)?;let mut w=std::io::BufWriter::new(OpenOptions::new().write(true).create_new(true).open(&path)?);
    w.write_all(b"RIFF")?;w.write_all(&riff.to_le_bytes())?;w.write_all(b"WAVEfmt ")?;
    if channels==6{
        w.write_all(&40u32.to_le_bytes())?;w.write_all(&0xFFFEu16.to_le_bytes())?;w.write_all(&6u16.to_le_bytes())?;
        w.write_all(&48000u32.to_le_bytes())?;w.write_all(&1_152_000u32.to_le_bytes())?;
        w.write_all(&24u16.to_le_bytes())?;w.write_all(&32u16.to_le_bytes())?;
        w.write_all(&22u16.to_le_bytes())?;w.write_all(&32u16.to_le_bytes())?;
        // FL|FR|FC|LFE|SL|SR = 5.1(side), orden L R C LFE Ls Rs.
        w.write_all(&0x60Fu32.to_le_bytes())?;
        w.write_all(&[0x03,0x00,0x00,0x00,0x00,0x00,0x10,0x00,0x80,0x00,0x00,0xAA,0x00,0x38,0x9B,0x71])?;
    }else{
        w.write_all(&16u32.to_le_bytes())?;w.write_all(&3u16.to_le_bytes())?;w.write_all(&2u16.to_le_bytes())?;
        w.write_all(&48000u32.to_le_bytes())?;w.write_all(&384000u32.to_le_bytes())?;
        w.write_all(&8u16.to_le_bytes())?;w.write_all(&32u16.to_le_bytes())?;
    }
    w.write_all(b"fact")?;w.write_all(&4u32.to_le_bytes())?;w.write_all(&frames.to_le_bytes())?;
    w.write_all(b"data")?;w.write_all(&data.to_le_bytes())?;
    let mut remaining=bytes;let mut buf=[0u8;32768];let mut digest=Sha256::new();
    while remaining>0{r.check()?;let n=remaining.min(buf.len()as u64)as usize;f.read_exact(&mut buf[..n])?;digest.update(&buf[..n]);w.write_all(&buf[..n])?;remaining-=n as u64;}
    let mut extra=[0u8;1];
    let pcm_sha=format!("{:x}",digest.finalize());
    if f.read(&mut extra)?!=0||output_sha256(&report)!=Some(pcm_sha.as_str()){return Err(err("WAV PCM integrity mismatch"))}
    w.flush()?;w.get_ref().sync_all()?;drop(w);
    let sha=hash(&path)?;let current=commands::status(journal)?;
    if report["revision"].as_u64()!=Some(current.revision)||report["document_sha256"].as_str()!=Some(current.document_sha256.as_str()){return Err(err("Journal changed during WAV export"))}
    report["container"]=json!(if channels==6{"wav_ieee_float32_5.1_side_extensible"}else{"wav_ieee_float32_stereo"});report["file_sha256"]=json!(sha);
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
    #[test]fn cleanup_stream_error_descarta_salida_parcial(){
        // Muestra inválida a mitad de programa: clean_stream ya escribió un
        // prefijo en el sink; el parcial se borra y el error se propaga.
        let dir=std::env::temp_dir().join(format!("seq-audio-cleanup-{}",std::process::id()));
        let _=fs::remove_dir_all(&dir);fs::create_dir(&dir).unwrap();
        let input=dir.join("in.raw");let cleaned=dir.join("cleaned.raw");
        let mut x=vec![[0.1f32,0.1];96000];x[70000]=[f32::NAN,0.];
        let bytes:Vec<u8>=x.iter().flat_map(|f|f.iter().flat_map(|v|v.to_le_bytes())).collect();
        fs::write(&input,&bytes).unwrap();
        let profile=vec![[0.01f32,0.01];48000];
        let r=Runner::default();
        assert!(run_cleanup_stream(&input,&cleaned,96000,Some(&profile),&super::audio_cleanup::Cleanup::dialogue(),&r).is_err());
        assert!(!cleaned.exists(),"salida parcial descartada");
        let _=fs::remove_dir_all(&dir);
    }
    #[test]fn controls_defaults_and_unknown_fields(){
        let m:Mix=serde_json::from_str("{}").unwrap();assert_eq!(m.master_gain,1.);assert!(m.music_bus_gain.is_none());
        assert!(serde_json::from_str::<Mix>("{\"unexpected\":1}").is_err());
        assert!(serde_json::from_str::<TrackMix>("{\"gain\":1,\"typo\":2}").is_err());
    }
}

#[test]fn editorial_tools_solo_audibility(){let mut t=TrackMix::default();assert!(audible(&t,false));assert!(!audible(&t,true));t.mute=true;assert!(!audible(&t,false));t.solo=true;assert!(audible(&t,true));assert!(!audible(&t,false));}

/// Estira en sitio el PCM f32le estéreo staged de un clip de diálogo
/// según su recorte local de τ (WSOLA determinista). La longitud de
/// salida es exacta; cualquier abstención del DSP se propaga como error
/// de export, nunca como truncamiento silencioso.
fn estirar_archivo(path:&Path,mapa:&super::audio_stretch::Mapa,r:&Runner)->Result<()>{
    r.check()?;
    let raw=fs::read(path)?;
    if raw.len()%8!=0{return Err(err("PCM de diálogo inválido antes del stretch WSOLA"))}
    let x:Vec<[f32;2]>=raw.chunks_exact(8).map(|c|[f32::from_le_bytes(c[..4].try_into().unwrap()),f32::from_le_bytes(c[4..].try_into().unwrap())]).collect();
    let y=super::audio_stretch::estirar(&x,mapa)
        .map_err(|e|err(format!("Abstención de export: time-stretch WSOLA no aplicado: {e}")))?;
    r.check()?;
    let mut bytes=Vec::with_capacity(y.len()*8);
    for f in &y{bytes.extend_from_slice(&f[0].to_le_bytes());bytes.extend_from_slice(&f[1].to_le_bytes());}
    fs::write(path,&bytes)?;
    if fs::metadata(path)?.len()!=mapa.duracion_salida()*8{return Err(err("El stretch WSOLA cambió la longitud esperada del clip"))}
    Ok(())
}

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
