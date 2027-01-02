//! Native deterministic range mixer. PCM source -> clip envelope ->
//! track -> subgroup bus (dialogue/music/effects) -> BusGraph inserts/
//! sends/PDC -> master. Layout estéreo o 5.1 real: cada bus declara su
//! destino 5.1 (`centro`, `lr_surround` con LFE por cruce 120 Hz,
//! `lr`, `surround`) y el recibo trae QC medido sobre el PCM entregado
//! (pico/RMS por canal, true-peak y LUFS BS.1770 del layout).
#![forbid(unsafe_code)]
use super::*;
use std::io::BufWriter;
pub use douno_audio_analysis::grafo_consumidor::GrafoConfig;
use douno_audio_analysis::grafo_consumidor::{construir,BusDeclarado,PuntoAutomatizacion};
use douno_audio_analysis::loudness::{ChannelLayout,LoudnessMeter};
use douno_audio_analysis::true_peak::TruePeakMeter;
fn grafo_vacio(g:&GrafoConfig)->bool{!g.activo()}
fn layout_de(v:Option<&str>)->Result<ChannelLayout>{match v{None|Some("stereo")=>Ok(ChannelLayout::Stereo),Some("5.1")=>Ok(ChannelLayout::Surround51),Some(otro)=>Err(err(format!("Layout de bus no soportado: {otro} (stereo|5.1)")))}}
const BLOCK:usize=1024;
const MAX_MANIFEST:u64=1024*1024;
const MAX_SOURCE:u64=512*1024*1024;
const MAX_TOTAL_SOURCE:u64=2*1024*1024*1024;
const MAX_SAMPLES:u64=48_000*crate::timebase::MAX_SECONDS;

#[derive(Deserialize,Serialize,Debug)]
#[serde(deny_unknown_fields)]
pub struct Manifest{pub schema:u32,pub sample_rate:u32,pub frames:u64,pub master_gain:f64,pub buses:Vec<Bus>,pub tracks:Vec<Track>,
 /// Inserts/sends/automatización del grafo de buses realtime
 /// (restauración, reverb, limitador true-peak, ganancia). Vacío =
 /// camino legacy bit a bit; activo = BusGraph con PDC y latencia
 /// compensada en la salida, procesando desde la muestra 0 para
 /// continuidad DSP exacta en cualquier rango.
 #[serde(default,skip_serializing_if="grafo_vacio")]pub grafo:GrafoConfig,
 /// Layout del máster: "stereo" (defecto) o "5.1". Con 5.1 la salida
 /// es PCM entrelazado de 6 canales (L R C LFE Ls Rs), cada bus es
 /// 5.1 y las pistas estéreo se rutean según `destino_51` del bus.
 #[serde(default,skip_serializing_if="Option::is_none")]pub master_layout:Option<String>}
#[derive(Deserialize,Serialize,Debug)]
#[serde(deny_unknown_fields)]
pub struct Bus{pub id:String,pub gain:f64,#[serde(default,skip_serializing_if="Option::is_none")]pub layout:Option<String>,
 /// Destino 5.1 de las pistas estéreo del bus: "lr" (defecto),
 /// "centro" (diálogo: (L+R)/2 a C), "lr_surround" (L/R + Ls/Rs a
 /// -6 dB + LFE por cruce paso-bajo 120 Hz a -6 dB) o "surround".
 /// Solo válido con layout 5.1; en estéreo se rechaza nombrando.
 #[serde(default,skip_serializing_if="Option::is_none")]pub destino_51:Option<String>}
#[derive(Deserialize,Serialize,Debug)]
#[serde(deny_unknown_fields)]
pub struct Track{pub id:String,pub bus:String,pub gain:f64,pub balance:f64,pub mute:bool,pub solo:bool,pub clips:Vec<Clip>}
#[derive(Deserialize,Serialize,Debug)]
#[serde(deny_unknown_fields)]
pub struct Clip{pub path:PathBuf,pub sha256:String,pub at:u64,pub source_start:u64,pub frames:u64,pub gain_start:f64,pub gain_end:f64}
#[derive(Serialize,Debug)]
pub struct Meter{pub id:String,pub peak:f64,pub rms:f64}
#[derive(Serialize,Debug)]
pub struct BusReport{pub id:String,pub layout:&'static str,pub destino_51:Option<String>,pub latency_samples:usize}
#[derive(Serialize,Debug)]
pub struct GraphReport{pub inserts:Vec<String>,pub sends:usize,pub faders_automatizados:usize,pub latency_samples:usize,pub tail_samples:usize,pub master_layout:&'static str,pub buses:Vec<BusReport>,pub latency_compensated:bool,pub processed_from_zero:bool,pub block_cache_bypassed:bool}
/// QC medido sobre el PCM realmente entregado (tras clamp), solo en
/// ruta de grafo: pico/RMS por canal, true-peak enlazado y loudness
/// BS.1770 del layout. El true-peak remata con silencio declarado.
#[derive(Serialize,Debug)]
pub struct ChannelQc{pub nombre:&'static str,pub peak:f64,pub rms:f64}
#[derive(Serialize,Debug)]
pub struct QcReport{pub layout:&'static str,pub frames:u64,pub canales:Vec<ChannelQc>,pub true_peak_dbtp:Option<f64>,pub integrated_lufs:Option<f64>,pub loudness_range_lu:Option<f64>,pub clipped_samples:u64,pub fuente:&'static str}
#[derive(Serialize,Debug)]
pub struct Receipt{pub grafo:Option<GraphReport>,pub qc:Option<QcReport>,pub dsp_checkpoints:Option<super::DspCheckpointStats>,pub dsp:Option<super::audio_dsp::Report>,pub block_cache:Option<super::AudioBlockCacheStats>,pub provider:&'static str,pub manifest_sha256:String,pub output_sha256:String,pub start:u64,pub frames:u64,pub sample_rate:u32,pub channels:u32,pub tracks:usize,pub buses:usize,pub unique_sources:usize,pub peak:f64,pub rms:f64,pub clipped_samples:u64,pub track_meters:Vec<Meter>,pub bus_meters:Vec<Meter>,pub hardware_tested:bool}
#[derive(Debug)]
pub struct MeterBlock {pub at:u64,pub frames:usize,pub tracks:Vec<[f32;2]>,pub buses:Vec<[f32;2]>}
#[derive(Default,Debug)]
pub struct MeterTimeline {pub blocks:Vec<MeterBlock>,pub bus_channels:usize}
impl MeterTimeline {
 fn push(&mut self,at:u64,n:usize,t:&[(f64,f64)],b:&[(f64,f64)])->Result<()>{
  if n==0||self.blocks.len()>=1500{return Err(err("Meter timeline bounds"))}
  let bus_ch=if self.bus_channels==0{2}else{self.bus_channels};
  let cv=|v:&[(f64,f64)],ch:usize|v.iter().map(|&(p,s)|[p as f32,(s/(ch*n)as f64).sqrt()as f32]).collect::<Vec<_>>();
  self.blocks.push(MeterBlock{at,frames:n,tracks:cv(t,2),buses:cv(b,bus_ch)});Ok(())
 }
 pub fn at_submitted(&self,submitted:u64)->Option<&MeterBlock>{
  let at=submitted.checked_sub(1)?;let b=self.blocks.get(self.blocks.partition_point(|b|b.at<=at).checked_sub(1)?)?;
  (at-b.at<b.frames as u64).then_some(b)
 }
}
struct SourceFile{file:File,bytes:u64,offset:u64,expected:String,path:PathBuf}
// Explicit E14 float WAV dialect only; do not reinterpret arbitrary WAVs.
fn wav_source(p:&Path)->bool{p.extension().is_some_and(|x|x.eq_ignore_ascii_case("wav"))}
fn data_offset(f:&mut File,p:&Path,n:u64)->Result<u64>{
 if !wav_source(p){return if n%8==0{Ok(0)}else{Err(err("Invalid raw PCM size"))}}
 let mut h=[0u8;56];f.read_exact(&mut h)?;
 let u16at=|i:usize|u16::from_le_bytes(h[i..i+2].try_into().unwrap());
 let u32at=|i:usize|u32::from_le_bytes(h[i..i+4].try_into().unwrap());
 if &h[..4]!=b"RIFF"||&h[8..16]!=b"WAVEfmt "||u32at(4)as u64+8!=n||u32at(16)!=16||u16at(20)!=3||u16at(22)!=2||u32at(24)!=48000||u32at(28)!=384000||u16at(32)!=8||u16at(34)!=32||&h[36..40]!=b"fact"||u32at(40)!=4||&h[48..52]!=b"data"||u32at(52)as u64+56!=n||u32at(44)as u64*8!=u32at(52)as u64||u32at(44)==0{return Err(err("Unsupported E14 float WAV contract"))}
 Ok(56)
}

fn gain(x:f64)->bool{x.is_finite()&&(0.0..=4.0).contains(&x)}
fn identifier(x:&str)->bool{!x.is_empty()&&x.len()<=64&&x.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'||b==b'-')}
fn valid_hash(x:&str)->bool{x.len()==64&&x.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
fn verify_source(s:&mut SourceFile,r:&Runner,mut prefixes:Option<&mut Vec<[u8;32]>>)->Result<()>{
    if s.file.metadata()?.len()!=s.bytes{return Err(err("PCM size changed"))}
    s.file.seek(SeekFrom::Start(0))?;let mut remaining=s.bytes;let mut hash=Sha256::new();let mut b=[0u8;32768];
    while remaining>0{r.check()?;let n=remaining.min(b.len() as u64)as usize;s.file.read_exact(&mut b[..n])?;hash.update(&b[..n]);remaining-=n as u64;
        // Save a copy of the running digest while already verifying the PCM.
        // The last staged sample of a music loop varies with the export range.
        if (s.bytes-remaining)%(super::dsp_checkpoint::STEP*8)==0 {
            if let Some(v)=prefixes.as_mut(){v.push(hash.clone().finalize().into());}
        }
    }
    let mut extra=[0u8;1];if s.file.read(&mut extra)?!=0||format!("{:x}",hash.finalize())!=s.expected{return Err(err("PCM SHA-256 mismatch"))}
    // Verify pathname still resolves to the same contents before publication.
    if fs::metadata(&s.path)?.len()!=s.bytes{return Err(err("PCM path changed"))}
    Ok(())
}
fn validate(m:&Manifest,start:u64,count:u64)->Result<()>{
    if m.schema!=1||m.sample_rate!=48000||m.frames==0||m.frames>MAX_SAMPLES||!gain(m.master_gain)||count==0||start.checked_add(count).is_none_or(|v|v>m.frames){return Err(err("Invalid graph profile or render range"))}
    if m.buses.is_empty()||m.buses.len()>16||m.tracks.is_empty()||m.tracks.len()>32{return Err(err("Graph supports 1..16 buses and 1..32 tracks"))}
    let mut ids=HashSet::new();for b in &m.buses{if !identifier(&b.id)||!gain(b.gain)||!ids.insert(b.id.as_str()){return Err(err("Invalid or duplicate bus"))}let layout=layout_de(b.layout.as_deref())?;
        if let Some(d)=&b.destino_51{if layout.channels()!=6||!matches!(d.as_str(),"lr"|"centro"|"lr_surround"|"surround"){return Err(err(format!("destino_51 no válido para el bus {}: {d} (lr|centro|lr_surround|surround, solo con layout 5.1)",b.id)))}}}
    layout_de(m.master_layout.as_deref())?;m.grafo.validar().map_err(|e|err(e.to_string()))?;
    for insert in &m.grafo.inserts{if !ids.contains(insert.bus())&&insert.bus()!="master"{return Err(err(format!("Insert on unknown bus {}",insert.bus())))}}
    for send in &m.grafo.sends{if !ids.contains(send.desde.as_str())||!ids.contains(send.hacia.as_str()){return Err(err("Send between unknown buses"))}}
    for f in &m.grafo.faders{if !ids.contains(f.bus.as_str()){return Err(err("Fader automation on unknown bus"))}}
    let mut tracks=HashSet::new();let mut clips=0usize;
    for t in &m.tracks{
        if !identifier(&t.id)||!tracks.insert(t.id.as_str())||!ids.contains(t.bus.as_str())||!gain(t.gain)||!t.balance.is_finite()||!(-1.0..=1.0).contains(&t.balance){return Err(err("Invalid track or bus route"))}
        clips=clips.checked_add(t.clips.len()).ok_or("clip count overflow")?;
        if clips>128{return Err(err("Graph supports at most 128 clips"))}
        for c in &t.clips{
            if c.frames==0||c.at.checked_add(c.frames).is_none_or(|v|v>m.frames)||c.source_start.checked_add(c.frames).is_none()||!gain(c.gain_start)||!gain(c.gain_end)||!valid_hash(&c.sha256){return Err(err("Invalid clip range, gain or SHA-256"))}
        }
    }
    Ok(())
}
// Version this domain whenever sample arithmetic or cache semantics change.
// Paths, journal revision and non-overlapping clips are deliberately excluded.
// IEEE bit patterns retain exact control values; order preserves accumulation.
type Prefixes<'a>=(&'a [Vec<usize>],&'a [Vec<[u8;32]>]);
fn clip_identity(c:&Clip,ti:usize,ci:usize,end:u64,source:Option<Prefixes<'_>>)->Value{
    // A constant-gain raw source starting at the origin has identical history
    // up to this point regardless of its staged tail. Ramps need full duration.
    if let Some((map,digests))=source {
        let step=super::dsp_checkpoint::STEP;
        if c.at==0 && c.source_start==0 && !wav_source(&c.path) && end<=c.frames
            && end>=step && end%step==0 && c.gain_start.to_bits()==c.gain_end.to_bits() {
            if let Some(sum)=digests[map[ti][ci]].get((end/step-1) as usize) {
                return json!(["raw_prefix",sum,end,c.gain_start.to_bits()]);
            }
        }
    }
    json!([c.sha256,wav_source(&c.path),c.at,c.source_start,c.frames,c.gain_start.to_bits(),c.gain_end.to_bits()])
}
fn block_key(m:&Manifest,at:u64,n:usize,solo:bool,bus_idx:&[usize],source:Option<Prefixes<'_>>)->Result<String>{
    let end=at+n as u64;
    let tracks:Vec<_>=m.tracks.iter().enumerate().map(|(ti,t)|{
        let clips:Vec<_>=if t.mute||(solo&&!t.solo){vec![]}else{t.clips.iter().enumerate().filter(|(_,c)|c.at<end&&c.at+c.frames>at)
          .map(|(ci,c)|clip_identity(c,ti,ci,end,source)).collect()};
        if clips.is_empty(){json!([t.id])}else{json!([t.id,bus_idx[ti],t.gain.to_bits(),t.balance.to_bits(),m.buses[bus_idx[ti]].gain.to_bits(),clips])}
    }).collect();
    let buses:Vec<_>=m.buses.iter().map(|b|&b.id).collect();
    key(&json!(["native_pcm_block_v2",std::env::consts::ARCH,std::env::consts::OS,at,n,m.sample_rate,m.master_gain.to_bits(),buses,tracks,m.grafo,m.master_layout,m.buses.iter().map(|b|(&b.layout,&b.destino_51)).collect::<Vec<_>>()]))
}
fn combine(dst:&mut [(f64,f64)],src:&[(f64,f64)]){
    for (d,s) in dst.iter_mut().zip(src){d.0=d.0.max(s.0);d.1+=s.1;}
}
/// Explicit range render. Does not mutate existing masters or maintain a cache.
/// Source inputs are local stereo f32le PCM or exact E14 float WAV; relative paths resolve
/// to the manifest directory and canonicalized sources must remain inside it.
pub fn render(manifest:&Path,out:&Path,start:u64,count:u64,r:&Runner)->Result<Receipt>{render_impl(manifest,out,start,count,r,None,None,None,None)}
pub fn render_dsp(manifest:&Path,out:&Path,start:u64,count:u64,r:&Runner,settings:&super::audio_dsp::Settings)->Result<Receipt>{
    settings.validate()?;if !settings.active(){return render(manifest,out,start,count,r)}
    render_impl(manifest,out,start,count,r,None,Some(settings),None,None)
}
pub fn render_cached(manifest:&Path,out:&Path,start:u64,count:u64,r:&Runner,cache:&Path,budget_mib:u64)->Result<Receipt>{render_cached_metered(manifest,out,start,count,r,cache,budget_mib,None)}
pub(crate) fn render_cached_metered(manifest:&Path,out:&Path,start:u64,count:u64,r:&Runner,cache:&Path,budget_mib:u64,meter:Option<&mut MeterTimeline>)->Result<Receipt>{
    r.check()?;
    if out.exists(){return Err(err("Audio graph output already exists"))}
    let mut cache=super::audio_block_cache::Cache::open(cache,budget_mib)?;
    if cache.contains(&fs::canonicalize(manifest)?){return Err(err("Manifest must be outside the mix cache"))}
    fs::create_dir_all(parent(out))?;
    if cache.contains(&fs::canonicalize(parent(out))?){return Err(err("Output must be outside the mix cache"))}
    render_impl(manifest,out,start,count,r,Some(&mut cache),None,None,meter)
}
pub fn render_dsp_checkpointed(manifest:&Path,out:&Path,start:u64,count:u64,r:&Runner,settings:&super::audio_dsp::Settings,root:&Path)->Result<Receipt>{render_dsp_checkpointed_metered(manifest,out,start,count,r,settings,root,None)}
pub(crate) fn render_dsp_checkpointed_metered(manifest:&Path,out:&Path,start:u64,count:u64,r:&Runner,settings:&super::audio_dsp::Settings,root:&Path,meter:Option<&mut MeterTimeline>)->Result<Receipt>{
    settings.validate()?;if !settings.active(){return render_impl(manifest,out,start,count,r,None,None,None,meter)}
    r.check()?;if out.exists(){return Err(err("Audio graph output already exists"))}
    let mut states=super::dsp_checkpoint::Cache::open(root)?;
    fs::create_dir_all(parent(out))?;
    if states.contains(&fs::canonicalize(manifest)?)||states.contains(&fs::canonicalize(parent(out))?){return Err(err("Manifest/output inside DSP checkpoint cache"))}
    render_impl(manifest,out,start,count,r,None,Some(settings),Some(&mut states),meter)
}
fn render_impl(manifest:&Path,out:&Path,start:u64,count:u64,r:&Runner,mut cache:Option<&mut super::audio_block_cache::Cache>,settings:Option<&super::audio_dsp::Settings>,mut checkpoints:Option<&mut super::dsp_checkpoint::Cache>,mut meter:Option<&mut MeterTimeline>)->Result<Receipt>{
    if meter.is_some()&&count>30*48000{return Err(err("Metered excerpt exceeds 30 seconds"))}
    let mut dsp=settings.map(super::audio_dsp::Chain::new).transpose()?;
    let mut dsp_report=super::audio_dsp::Report::default();
    if out.exists(){return Err(err("Audio graph output already exists"))}
    let meta=fs::metadata(manifest)?;if !meta.is_file()||meta.len()>MAX_MANIFEST{return Err(err("Invalid graph manifest size/type"))}
    let mut bytes=Vec::new();File::open(manifest)?.take(MAX_MANIFEST+1).read_to_end(&mut bytes)?;
    if bytes.len() as u64>MAX_MANIFEST{return Err(err("Manifest too large"))}
    let m:Manifest=serde_json::from_slice(&bytes)?;validate(&m,start,count)?;
    let root=fs::canonicalize(parent(manifest))?;
    let mut digests=Vec::new();
    let mut sources=Vec::<SourceFile>::new();let mut paths=HashMap::<PathBuf,usize>::new();let mut mapped=Vec::<Vec<usize>>::new();let mut total_bytes=0u64;
    for t in &m.tracks{
        let mut row=Vec::new();
        for c in &t.clips{
            r.check()?;
            if c.path.is_absolute(){return Err(err("PCM path must be relative to manifest"))}
            let path=fs::canonicalize(root.join(&c.path))?;
            if cache.as_deref().is_some_and(|c|c.contains(&path))||checkpoints.as_deref().is_some_and(|c|c.contains(&path)){return Err(err("PCM source must be outside the mix cache"))}
            if !path.starts_with(&root)||!fs::metadata(&path)?.is_file(){return Err(err("PCM path outside graph directory or not a regular file"))}
            let index=if let Some(&i)=paths.get(&path){i}else{
                let mut file=File::open(&path)?;let meta=file.metadata()?;let n=meta.len();
                if !meta.is_file()||n==0||n>MAX_SOURCE{return Err(err("Invalid PCM source size/type"))}
                total_bytes=total_bytes.checked_add(n).ok_or("source bytes overflow")?;
                if total_bytes>MAX_TOTAL_SOURCE{return Err(err("Aggregate PCM source budget exceeded"))}
                let offset=data_offset(&mut file,&c.path,n)?;let i=sources.len();let mut s=SourceFile{file,bytes:n,offset,expected:c.sha256.clone(),path:path.clone()};let mut sums=Vec::new();
                verify_source(&mut s,r,checkpoints.is_some().then_some(&mut sums))?;
                digests.push(sums);
                sources.push(s);paths.insert(path,i);i
            };
            if sources[index].expected!=c.sha256||wav_source(&c.path)!=(sources[index].offset!=0)||c.source_start+c.frames>(sources[index].bytes-sources[index].offset)/8{return Err(err("Clip source hash or bounds mismatch"))}
            row.push(index);
        }
        mapped.push(row);
    }
    if let Some(c)=cache.as_deref_mut(){c.enforce_budget()?;}
    let bus_idx:Vec<usize>=m.tracks.iter().map(|t|m.buses.iter().position(|b|b.id==t.bus).unwrap()).collect();
    let solo=m.tracks.iter().any(|t|t.solo&&!t.mute);
    let dialogue=m.buses.iter().position(|b|b.id=="dialogue");
    let music=m.buses.iter().position(|b|b.id=="music");
    let assist=settings.is_some_and(|s|s.dialogue.active());
    let mut min_music=1f64;
    // Grafo de buses realtime (inserts/sends/automatización/layout):
    // consumidor real de BusGraph en reproducción y exportación. Con
    // grafo activo no hay caché de bloques ni checkpoints DSP: el
    // estado DSP (reverb/limitador/restauración) exige procesar el
    // prefijo desde 0, y se declara en el recibo, nunca en silencio.
    let master_layout=layout_de(m.master_layout.as_deref())?;
    let bus_layouts:Vec<ChannelLayout>=m.buses.iter().map(|b|layout_de(b.layout.as_deref())).collect::<Result<Vec<_>>>()?;
    let graph_active=m.grafo.activo()||master_layout.channels()!=2||bus_layouts.iter().any(|l|l.channels()!=2);
    let cache_bypassed=graph_active&&(cache.is_some()||checkpoints.is_some());
    if graph_active{cache=None;checkpoints=None;}
    // 5.1 con DSP: la asistencia de diálogo trabaja en estéreo
    // pre-bus (antes del ruteo a centro/surrounds) y la cadena máster
    // es multicanal enlazada; ya no hay abstención por layout.
    // Assist + fader automatizado compone: el detector/voz trabaja
    // pre-fader si hay curva de diálogo (la curva la aplica el grafo
    // post-insert) y el ducking atenúa la música antes de su fader.
    let mut graph=if graph_active{
        let declared:Vec<BusDeclarado<'_>>=m.buses.iter().enumerate().map(|(i,b)|BusDeclarado{nombre:&b.id,layout:bus_layouts[i],ganancia:if assist&&Some(i)==dialogue{1.}else{b.gain}}).collect();
        Some(construir(48000,BLOCK,&declared,master_layout,m.master_gain,&m.grafo).map_err(|e|err(e.to_string()))?)
    }else{None};
    let graph_latency=graph.as_ref().map_or(0,|g|g.grafo.latency_samples()) as u64;
    let out_channels=master_layout.channels();
    // Curvas de fader para medidores honestos post-fader.
    let fader_curves:Vec<Option<douno_audio_analysis::realtime::AutomationCurve>>=m.buses.iter().map(|b|m.grafo.faders.iter().find(|f|f.bus==b.id).map(|f|PuntoAutomatizacion::curva(&f.puntos)).transpose().map_err(|e|err(e.to_string()))).collect::<Result<Vec<_>>>()?;
    if let Some(m)=meter.as_deref_mut(){m.bus_channels=out_channels;}
    // Estado del cruce LFE por bus (paso-bajo 120 Hz, un polo):
    // evoluciona desde la muestra 0 con el resto del grafo, así el
    // rango tardío es sufijo bit a bit del render completo.
    let mut lfe_lp=vec![0f64;m.buses.len()];
    const LFE_ALPHA:f64=0.015_585; // 1-exp(-2*pi*120/48000)
    let rutear=|frame:[f64;2],destino:Option<&str>,lp:&mut f64|->[f64;6]{
        let [l,r]=frame;
        match destino{
            Some("centro")=>[0.,0.,(l+r)/2.,0.,0.,0.],
            Some("lr_surround")|Some("surround")=>{
                *lp+=LFE_ALPHA*((l+r)/2.-*lp);
                let lfe=*lp*0.5;
                if destino==Some("surround"){[0.,0.,0.,lfe,l,r]}else{[l,r,0.,lfe,l*0.5,r*0.5]}
            }
            _=>[l,r,0.,0.,0.,0.],
        }
    };
    // QC sobre el PCM entregado (ruta de grafo): true-peak enlazado,
    // LUFS BS.1770 del layout y pico/RMS por canal.
    let mut qc_tp=graph_active.then(||TruePeakMeter::with_channels(out_channels));
    let mut qc_loud=graph_active.then(||LoudnessMeter::new(master_layout));
    let mut qc_peak=vec![0f64;out_channels];let mut qc_sum=vec![0f64;out_channels];
    let scratch=Temp::new(parent(out))?;let target=scratch.0.join("mix.raw");
    let mut writer=BufWriter::new(File::create(&target)?);
    let block_size=if cache.is_some(){super::audio_block_cache::BLOCK}else{BLOCK};
    let mut buses=vec![vec![[0f64;2];block_size];m.buses.len()];let mut track=vec![[0f64;2];block_size];let mut raw=vec![0u8;block_size*8];let mut encoded=vec![0u8;block_size*out_channels*4];
    let mut graph_in=vec![0f32;block_size*out_channels];let mut graph_out=vec![0f32;block_size*out_channels];
    let mut track_stats=vec![(0f64,0f64);m.tracks.len()];let mut bus_stats=vec![(0f64,0f64);m.buses.len()];
    let mut hash=Sha256::new();let mut peak=0f64;let mut sum=0f64;let mut clipped=0u64;let end=start+count;let process_end=end+graph_latency;let mut at=if dsp.is_some()||graph_active{0}else{start};
    // Canonical prefix boundaries are independent of the requested output range.
    // A late edit preserves earlier keys; an early edit invalidates the suffix.
    let mut prefix=Vec::<(u64,String)>::new();
    if let (Some(c),Some(chain),Some(s))=(checkpoints.as_deref_mut(),dsp.as_mut(),settings){
        let mut k=super::dsp_checkpoint::initial(s)?;
        let step=super::dsp_checkpoint::STEP;
        let mut pos=0;
        while pos+step<=end{
            r.check()?;let b=block_key(&m,pos,step as usize,solo,&bus_idx,Some((&mapped,&digests)))?;
            k=key(&(&k,b))?;pos+=step;prefix.push((pos,k.clone()));
        }
        for (pos,k) in prefix.iter().rev().filter(|(p,_)|*p<=start){
            r.check()?;if c.restore(k,chain){at=*pos;c.stats.restored_frames=*pos;break}
        }
    }
    while at<process_end{
        r.check()?;let boundary=if at<start{start}else if at<end{end}else{process_end};let n=(boundary-at).min(block_size as u64-at%block_size as u64)as usize;let block_end=at+n as u64;
        let measure=at>=start&&at<end;
        let k=if cache.is_some(){Some(block_key(&m,at,n,solo,&bus_idx,None)?)}else{None};
        if let (Some(c),Some(k))=(cache.as_deref_mut(),k.as_deref()){
            if let Some(b)=c.get(k,n,m.tracks.len(),m.buses.len())?{
                writer.write_all(&b.pcm)?;hash.update(&b.pcm);peak=peak.max(b.peak);sum+=b.sum;clipped+=b.clipped;
                if let Some(m)=meter.as_deref_mut(){m.push(at-start,n,&b.tracks,&b.buses)?;}
                combine(&mut track_stats,&b.tracks);combine(&mut bus_stats,&b.buses);at=block_end;continue;
            }
        }
        let mut block_tracks=vec![(0f64,0f64);m.tracks.len()];let mut block_buses=vec![(0f64,0f64);m.buses.len()];
        let mut block_peak=0f64;let mut block_sum=0f64;let mut block_clipped=0u64;
        for b in &mut buses{b[..n].fill([0.;2]);}
        for (ti,t) in m.tracks.iter().enumerate(){
            if t.mute||(solo&&!t.solo){continue}
            track[..n].fill([0.;2]);
            for (ci,c) in t.clips.iter().enumerate(){
                let a=at.max(c.at);let z=block_end.min(c.at+c.frames);if a>=z{continue}
                let len=(z-a)as usize;let s=&mut sources[mapped[ti][ci]];
                s.file.seek(SeekFrom::Start(s.offset+(c.source_start+a-c.at)*8))?;s.file.read_exact(&mut raw[..len*8])?;
                for (i,pair) in raw[..len*8].chunks_exact(8).enumerate(){
                    let l=f32::from_le_bytes(pair[..4].try_into().unwrap())as f64;let rr=f32::from_le_bytes(pair[4..].try_into().unwrap())as f64;
                    if !l.is_finite()||!rr.is_finite()||l.abs()>16.||rr.abs()>16.{return Err(err("Nonfinite or out-of-range PCM sample"))}
                    let pos=a-c.at+i as u64;
                    let f=if c.frames==1{0.}else{pos as f64/(c.frames-1)as f64};
                    let g=c.gain_start+(c.gain_end-c.gain_start)*f;
                    let dst=&mut track[(a-at)as usize+i];dst[0]+=l*g;dst[1]+=rr*g;
                }
            }
            let left=1.-t.balance.max(0.);let right=1.+t.balance.min(0.);
            for (dst,src) in buses[bus_idx[ti]][..n].iter_mut().zip(&track[..n]){let l=src[0]*t.gain*left;let rr=src[1]*t.gain*right;block_tracks[ti].0=block_tracks[ti].0.max(l.abs()).max(rr.abs());block_tracks[ti].1+=l*l+rr*rr;dst[0]+=l;dst[1]+=rr;}
        }
        if let Some(g)=graph.as_mut(){
            // Alimentar cada bus (pistas estéreo -> L/R declarados en
            // 5.1, resto silencio), procesar el bloque con
            // automatización por muestra absoluta y emitir la salida
            // compensada en latencia dentro de [start,end).
            let mut bus_in:Vec<Vec<[f64;2]>>=buses.iter().map(|b|b[..n].to_vec()).collect();
            if assist{
                for i in 0..n{
                    let processed=dialogue.zip(dsp.as_mut()).map(|(j,c)|{let g=if fader_curves[j].is_some(){1.}else{m.buses[j].gain};c.dialogue(buses[j][i].map(|x|x*g))});
                    if let Some((voice,attenuation))=processed{
                        if let Some(j)=dialogue{bus_in[j][i]=voice;}
                        if let Some(j)=music{
                            if measure&&attenuation<0.999999&&bus_in[j][i]!=[0.;2]{min_music=min_music.min(attenuation);dsp_report.ducked_frames+=1;}
                            bus_in[j][i]=bus_in[j][i].map(|x|x*attenuation);
                        }
                    }
                }
            }
            // Ruteo estéreo -> layout del bus y medidores post-fader
            // sobre todos los canales del bus (en 5.1, los 6).
            let mut routed:Vec<Vec<[f64;6]>>=Vec::with_capacity(bus_in.len());
            for (bi,frames) in bus_in.iter().enumerate(){
                let ch=bus_layouts[bi].channels();
                let mut bus_frames=Vec::with_capacity(n);
                for (i,frame) in frames.iter().enumerate(){
                    let g=fader_curves[bi].as_ref().map_or(m.buses[bi].gain,|c|c.value_at(at+i as u64));
                    let values=if ch==6{rutear(*frame,m.buses[bi].destino_51.as_deref(),&mut lfe_lp[bi])}else{[frame[0],frame[1],0.,0.,0.,0.]};
                    let meter_gain=if assist&&Some(bi)==dialogue&&fader_curves[bi].is_none(){1.}else{g};
                    for v in &values[..ch]{
                        let v=v*meter_gain;
                        block_buses[bi].0=block_buses[bi].0.max(v.abs());
                        block_buses[bi].1+=v*v;
                    }
                    bus_frames.push(values);
                }
                routed.push(bus_frames);
            }
            g.grafo.begin_block(n).map_err(|e|err(e.to_string()))?;
            for (bi,frames) in routed.iter().enumerate(){
                let ch=bus_layouts[bi].channels();
                for (i,frame) in frames.iter().enumerate(){
                    for c in 0..ch{graph_in[i*ch+c]=frame[c] as f32;}
                }
                g.grafo.write_input(g.buses[bi],&graph_in[..n*ch]).map_err(|e|err(e.to_string()))?;
            }
            g.grafo.process(n,at).map_err(|e|err(e.to_string()))?;
            graph_out[..n*out_channels].copy_from_slice(g.grafo.output());
            let mut emitted=0usize;
            for i in 0..n{
                let t=at+i as u64;
                if t<graph_latency{continue;}
                let compensated=t-graph_latency;
                if compensated>=end{continue;}
                let mut frame:Vec<f64>=graph_out[i*out_channels..(i+1)*out_channels].iter().map(|v|*v as f64).collect();
                if frame.iter().any(|v|!v.is_finite()){return Err(err("Nonfinite bus graph output"))}
                if let Some(chain)=dsp.as_mut(){
                    if out_channels==2{
                        let stereo=chain.process([frame[0],frame[1]],&mut dsp_report,compensated>=start)?;
                        frame[0]=stereo[0];frame[1]=stereo[1];
                    }else{
                        chain.process_multicanal(&mut frame,&mut dsp_report,compensated>=start)?;
                    }
                }
                if compensated<start{continue;}
                let mut delivered=[0f32;6];
                for (ch,v) in frame.iter().enumerate(){
                    block_peak=block_peak.max(v.abs());if v.abs()>1.{block_clipped+=1;}
                    let output=v.clamp(-1.,1.) as f32;block_sum+=(output as f64)*(output as f64);
                    delivered[ch]=output;
                    qc_peak[ch]=qc_peak[ch].max((output as f64).abs());
                    qc_sum[ch]+=(output as f64)*(output as f64);
                    let offset=(emitted*out_channels+ch)*4;encoded[offset..offset+4].copy_from_slice(&output.to_le_bytes());
                }
                if let Some(tp)=qc_tp.as_mut(){tp.push_slice(&delivered[..out_channels]);}
                if let Some(loud)=qc_loud.as_mut(){loud.feed(&delivered[..out_channels]).map_err(|e|err(e.to_string()))?;}
                emitted+=1;
            }
            if measure{
                if let Some(m)=meter.as_deref_mut(){m.push(at-start,n,&block_tracks,&block_buses)?;}
                combine(&mut track_stats,&block_tracks);combine(&mut bus_stats,&block_buses);
            }
            peak=peak.max(block_peak);sum+=block_sum;clipped+=block_clipped;
            let bytes=emitted*out_channels*4;
            writer.write_all(&encoded[..bytes])?;hash.update(&encoded[..bytes]);at=block_end;continue;
        }
        for i in 0..n{
            let mut frame=[0f64;2];
            let processed=if assist {
                dialogue.zip(dsp.as_mut()).map(|(j,c)|c.dialogue(buses[j][i].map(|x|x*m.buses[j].gain)))
            }else{None};
            for (bi,b) in buses.iter().enumerate(){
                let mut values=b[i].map(|x|x*m.buses[bi].gain);
                if let Some((voice,attenuation))=processed{
                    if Some(bi)==dialogue {values=voice;}
                    if Some(bi)==music {
                        if measure && attenuation<0.999999 && values!=[0.;2] {
                            min_music=min_music.min(attenuation);
                            dsp_report.ducked_frames+=1;
                        }
                        values=values.map(|x|x*attenuation);
                    }
                }
                let [l,rr]=values;
                block_buses[bi].0=block_buses[bi].0.max(l.abs()).max(rr.abs());
                block_buses[bi].1+=l*l+rr*rr;frame[0]+=l;frame[1]+=rr;
            }
            frame[0]*=m.master_gain;frame[1]*=m.master_gain;
            if let Some(chain)=dsp.as_mut(){frame=chain.process(frame,&mut dsp_report,measure)?;}
            for ch in 0..2{let v=frame[ch];block_peak=block_peak.max(v.abs());if v.abs()>1.{block_clipped+=1;}
                let output=v.clamp(-1.,1.)as f32;block_sum+=(output as f64)*(output as f64);
                let offset=i*8+ch*4;encoded[offset..offset+4].copy_from_slice(&output.to_le_bytes());
            }
        }
        if let (Some(c),Some(chain))=(checkpoints.as_deref_mut(),dsp.as_ref()){
            if let Ok(i)=prefix.binary_search_by_key(&block_end,|v|v.0){c.stage(&prefix[i].1,chain);}
        }
        if !measure{at=block_end;continue;}
        if let Some(m)=meter.as_deref_mut(){m.push(at-start,n,&block_tracks,&block_buses)?;}
        if let (Some(c),Some(k))=(cache.as_deref_mut(),k.as_deref()){
            r.check()?;
            c.put(k,&super::audio_block_cache::Block{pcm:encoded[..n*8].to_vec(),peak:block_peak,sum:block_sum,clipped:block_clipped,tracks:block_tracks.clone(),buses:block_buses.clone()})?;
        }
        peak=peak.max(block_peak);sum+=block_sum;clipped+=block_clipped;
        combine(&mut track_stats,&block_tracks);combine(&mut bus_stats,&block_buses);
        writer.write_all(&encoded[..n*8])?;hash.update(&encoded[..n*8]);at=block_end;
    }
    dsp_report.max_music_reduction_db=-20.*min_music.log10();
    writer.flush()?;writer.get_ref().sync_all()?;drop(writer);
    for s in &mut sources{
        verify_source(s,r,None)?;
        let resolved=fs::canonicalize(&s.path)?;
        if resolved!=s.path||!resolved.starts_with(&root)||!fs::metadata(&resolved)?.is_file(){return Err(err("PCM pathname changed"))}
        let file=File::open(&resolved)?;
        let meta=file.metadata()?;
        if !meta.is_file()||meta.len()!=s.bytes{return Err(err("PCM pathname size/type changed"))}
        let mut reopened=SourceFile{file,bytes:s.bytes,offset:s.offset,expected:s.expected.clone(),path:resolved};
        verify_source(&mut reopened,r,None)?;
    }
    r.check()?;if fs::metadata(&target)?.len()!=count*(out_channels as u64)*4{return Err(err("Graph output length mismatch"))}
    if let Some(c)=cache.as_deref_mut(){r.check()?;c.commit()?;}
    let block_cache=cache.map(|c|std::mem::take(&mut c.stats));
    if let Some(c)=checkpoints.as_deref_mut(){c.commit(r)?;}
    let dsp_checkpoints=checkpoints.map(|c|std::mem::take(&mut c.stats));
    let grafo_report=graph.as_ref().map(|g|GraphReport{inserts:g.inserts_aplicados.clone(),sends:m.grafo.sends.len(),faders_automatizados:m.grafo.faders.len(),latency_samples:g.grafo.latency_samples(),tail_samples:g.grafo.tail_samples(),master_layout:master_layout.name(),buses:m.buses.iter().enumerate().map(|(i,b)|BusReport{id:b.id.clone(),layout:bus_layouts[i].name(),destino_51:b.destino_51.clone(),latency_samples:g.grafo.bus_latency(g.buses[i]).unwrap_or(0)}).collect(),latency_compensated:true,processed_from_zero:true,block_cache_bypassed:cache_bypassed});
    let qc=if graph_active{
        let mut tp=qc_tp.take().unwrap();tp.finish();
        let loud=qc_loud.take().unwrap().finish();
        let nombres:&[&str]=if out_channels==6{&["L","R","C","LFE","Ls","Rs"]}else{&["L","R"]};
        Some(QcReport{layout:master_layout.name(),frames:count,canales:(0..out_channels).map(|ch|ChannelQc{nombre:nombres[ch],peak:qc_peak[ch],rms:(qc_sum[ch]/count as f64).sqrt()}).collect(),true_peak_dbtp:tp.true_peak_dbtp(),integrated_lufs:loud.integrated_lufs,loudness_range_lu:loud.loudness_range_lu,clipped_samples:clipped,fuente:"pcm_entregado_tras_clamp; true_peak_rematado_con_silencio"})
    }else{None};
    let receipt=Receipt{grafo:grafo_report,qc,dsp_checkpoints,dsp:dsp.map(|_|dsp_report),block_cache,provider:if graph_active{"native_pcm_bus_graph_v2"}else{"native_pcm_range_graph_v1"},manifest_sha256:format!("{:x}",Sha256::digest(&bytes)),output_sha256:format!("{:x}",hash.finalize()),start,frames:count,sample_rate:48000,channels:out_channels as u32,tracks:m.tracks.len(),buses:m.buses.len(),unique_sources:sources.len(),peak,rms:(sum/(count*out_channels as u64)as f64).sqrt(),clipped_samples:clipped,track_meters:m.tracks.iter().zip(track_stats).map(|(t,(peak,sum))|Meter{id:t.id.clone(),peak,rms:(sum/(count*2)as f64).sqrt()}).collect(),bus_meters:m.buses.iter().enumerate().zip(bus_stats).map(|((i,b),(peak,sum))|Meter{id:b.id.clone(),peak,rms:(sum/(count*bus_layouts[i].channels() as u64)as f64).sqrt()}).collect(),hardware_tested:false};
    fs::hard_link(target,out)?;Ok(receipt)
}
#[cfg(test)]mod tests{
    use super::*;
    fn graph()->Manifest{Manifest{schema:1,sample_rate:48000,frames:8,master_gain:1.,buses:vec![Bus{id:"main".into(),gain:1.,layout:None,destino_51:None}],grafo:Default::default(),master_layout:None,tracks:vec![Track{id:"voice".into(),bus:"main".into(),gain:1.,balance:0.,mute:false,solo:false,clips:vec![]}]}}
    #[test]fn bounds_routes_and_nonfinite_rejected(){
        let mut m=graph();assert!(validate(&m,0,8).is_ok());assert!(validate(&m,u64::MAX,2).is_err());m.tracks[0].bus="missing".into();assert!(validate(&m,0,8).is_err());m.tracks[0].bus="main".into();m.tracks[0].gain=f64::NAN;assert!(validate(&m,0,8).is_err());
    }
}

#[test]fn audio_meter_block_alignment(){let mut m=MeterTimeline::default();m.push(0,2,&[(0.5,1.)],&[(0.25,0.25)]).unwrap();m.push(2,1,&[(1.,2.)],&[(0.5,0.5)]).unwrap();assert!(m.at_submitted(0).is_none());assert_eq!(m.at_submitted(2).unwrap().tracks[0],[0.5,0.5]);assert_eq!(m.at_submitted(3).unwrap().buses[0],[0.5,0.5]);assert!(m.at_submitted(4).is_none());}

#[test]fn audio_meter_graph_cache_parity(){
 let r=Runner::default();let tmp=Temp::new(&env::temp_dir()).unwrap();let dir=&tmp.0;
 let source=dir.join("src.raw");let mut f=File::create(&source).unwrap();
 for _ in 0..2048{for x in [0.5f32,-0.5]{f.write_all(&x.to_le_bytes()).unwrap();}}drop(f);
 let m=Manifest{schema:1,sample_rate:48000,frames:2048,master_gain:1.,buses:vec![Bus{id:"b".into(),gain:0.5,layout:None,destino_51:None}],grafo:Default::default(),master_layout:None,tracks:vec![Track{id:"t".into(),bus:"b".into(),gain:0.5,balance:0.,mute:false,solo:false,clips:vec![Clip{path:"src.raw".into(),sha256:hash(&source).unwrap(),at:0,source_start:0,frames:2048,gain_start:1.,gain_end:1.}]}]};
 let manifest=dir.join("m.json");fs::write(&manifest,serde_json::to_vec(&m).unwrap()).unwrap();let cache=dir.join("cache");let mut a=MeterTimeline::default();let mut b=MeterTimeline::default();
 let ra=render_cached_metered(&manifest,&dir.join("a.raw"),0,2048,&r,&cache,64,Some(&mut a)).unwrap();
 let rb=render_cached_metered(&manifest,&dir.join("b.raw"),0,2048,&r,&cache,64,Some(&mut b)).unwrap();
 assert_eq!(ra.output_sha256,rb.output_sha256);assert_eq!(a.blocks.len(),b.blocks.len());
 assert_eq!(a.blocks[0].tracks,b.blocks[0].tracks);assert_eq!(a.blocks[0].buses,b.blocks[0].buses);
 assert_eq!(a.blocks[0].tracks[0],[0.25,0.25]);assert_eq!(a.blocks[0].buses[0],[0.125,0.125]);
}

#[cfg(test)]
mod grafo_e2e_tests{
 use super::*;
 fn escribir(dir:&Path,nombre:&str,frames:usize,f:impl Fn(usize)->[f32;2])->(PathBuf,String){
  let path=dir.join(nombre);let mut file=File::create(&path).unwrap();
  for i in 0..frames{for v in f(i){file.write_all(&v.to_le_bytes()).unwrap();}}
  drop(file);let sha=hash(&path).unwrap();(path,sha)
 }
 fn manifiesto(dir:&Path,grafo:GrafoConfig,master_layout:Option<String>,bus_layout:Option<String>)->PathBuf{
  let (_,sha)=escribir(dir,"src.raw",9600,|i|if i==1000{[0.9,0.9]}else{let v=((i as f32)*0.11).sin()*0.4;[v,v]});
  let m=Manifest{schema:1,sample_rate:48000,frames:9600,master_gain:1.,
   buses:vec![Bus{id:"dialogue".into(),gain:1.,layout:bus_layout.clone(),destino_51:None},Bus{id:"music".into(),gain:0.5,layout:bus_layout,destino_51:None}],
   grafo,master_layout,
   tracks:vec![
    Track{id:"voz".into(),bus:"dialogue".into(),gain:1.,balance:0.,mute:false,solo:false,clips:vec![Clip{path:"src.raw".into(),sha256:sha.clone(),at:0,source_start:0,frames:9600,gain_start:1.,gain_end:1.}]},
    Track{id:"mus".into(),bus:"music".into(),gain:1.,balance:0.,mute:false,solo:false,clips:vec![Clip{path:"src.raw".into(),sha256:sha,at:0,source_start:0,frames:9600,gain_start:0.5,gain_end:0.5}]}]};
  let path=dir.join("m.json");fs::write(&path,serde_json::to_vec(&m).unwrap()).unwrap();path
 }
 fn leer(path:&Path,canales:usize)->Vec<Vec<f32>>{
  let bytes=fs::read(path).unwrap();assert_eq!(bytes.len()%(canales*4),0);
  bytes.chunks_exact(canales*4).map(|f|f.chunks_exact(4).map(|c|f32::from_le_bytes(c.try_into().unwrap())).collect()).collect()
 }
 #[test]
 fn grafo_completo_en_render_rango_exacto_y_latencia_compensada(){
  let r=Runner::default();let tmp=Temp::new(&env::temp_dir()).unwrap();let dir=&tmp.0;
  let grafo:GrafoConfig=serde_json::from_value(json!({
   "inserts":[
    {"tipo":"restauracion","bus":"dialogue","cantidad":[{"muestra":0,"valor":0.0},{"muestra":4800,"valor":1.0,"forma":"smooth"}]},
    {"tipo":"reverb","bus":"music","wet":0.3,"rt60_s":0.8},
    {"tipo":"true_peak","bus":"dialogue","ceiling_dbtp":-3.0}],
   "sends":[{"desde":"dialogue","hacia":"music","ganancia":0.2,"tap":"post_insert"}],
   "faders":[{"bus":"music","puntos":[{"muestra":0,"valor":0.5},{"muestra":9600,"valor":0.25}]}],
   "master":[{"muestra":0,"valor":1.0},{"muestra":9600,"valor":0.9}]
  })).unwrap();
  let manifest=manifiesto(dir,grafo,None,None);
  let full=render(&manifest,&dir.join("full.raw"),0,9600,&r).unwrap();
  let grafo_rep=full.grafo.as_ref().expect("informe de grafo");
  assert_eq!(grafo_rep.inserts.len(),3);assert_eq!(grafo_rep.latency_samples,216);
  assert!(grafo_rep.latency_compensated&&grafo_rep.processed_from_zero);
  assert_eq!(full.channels,2);
  let x=leer(&dir.join("full.raw"),2);assert_eq!(x.len(),9600);
  assert!(x.iter().flatten().all(|v|v.is_finite()&&v.abs()<=1.0));
  // Rango tardío = sufijo bit a bit del render completo
  // (continuidad DSP: prefijo procesado desde 0).
  let rango=render(&manifest,&dir.join("rango.raw"),4800,4800,&r).unwrap();
  assert_eq!(rango.frames,4800);
  let y=leer(&dir.join("rango.raw"),2);
  assert_eq!(y.as_slice(),&x[4800..],"rango exacto contra render completo");
  // Sin grafo: camino legacy, sin informe de grafo.
  let manifest2=manifiesto(dir,GrafoConfig::default(),None,None);
  let legacy=render(&manifest2,&dir.join("legacy.raw"),0,9600,&r).unwrap();
  assert!(legacy.grafo.is_none()&&legacy.provider=="native_pcm_range_graph_v1");
 }
 #[test]
 fn impulso_no_se_desplaza_por_la_latencia_del_limitador(){
  let r=Runner::default();let tmp=Temp::new(&env::temp_dir()).unwrap();let dir=&tmp.0;
  let grafo:GrafoConfig=serde_json::from_value(json!({"inserts":[{"tipo":"true_peak","bus":"dialogue","ceiling_dbtp":-1.0}]})).unwrap();
  // Solo diálogo audible: música a ganancia de clip 0,5 seguiría
  // sonando; se usa el manifiesto y se busca el pico global, que
  // debe caer en el impulso (1000), no 216 muestras después.
  let manifest=manifiesto(dir,grafo,None,None);
  render(&manifest,&dir.join("imp.raw"),0,9600,&r).unwrap();
  let x=leer(&dir.join("imp.raw"),2);
  let (pos,_) = x.iter().enumerate().map(|(i,f)|(i,f[0].abs())).max_by(|a,b|a.1.total_cmp(&b.1)).unwrap();
  assert_eq!(pos,1000,"latencia compensada en exportación");
 }
 #[test]
 fn master_51_salida_seis_canales_sin_truncar(){
  let r=Runner::default();let tmp=Temp::new(&env::temp_dir()).unwrap();let dir=&tmp.0;
  let grafo:GrafoConfig=serde_json::from_value(json!({"inserts":[{"tipo":"ganancia","bus":"dialogue","puntos":[{"muestra":0,"valor":1.0}]}]})).unwrap();
  let manifest=manifiesto(dir,grafo,Some("5.1".into()),Some("5.1".into()));
  let receipt=render(&manifest,&dir.join("51.raw"),0,9600,&r).unwrap();
  assert_eq!(receipt.channels,6);
  assert_eq!(receipt.grafo.as_ref().unwrap().master_layout,"5.1");
  let x=leer(&dir.join("51.raw"),6);assert_eq!(x.len(),9600);
  // Sin destino_51 declarado: L/R con señal, resto silencio.
  assert!(x.iter().any(|f|f[0].abs()>0.01));
  assert!(x.iter().all(|f|f[2..].iter().all(|v|*v==0.0)));
  // QC medido sobre el PCM entregado: 6 canales, true-peak presente.
  let qc=receipt.qc.as_ref().expect("QC en ruta de grafo");
  assert_eq!(qc.layout,"5.1");assert_eq!(qc.canales.len(),6);
  assert!(qc.true_peak_dbtp.is_some());
  assert_eq!(qc.canales[2].peak,0.0);
  // Restauración+reverb+true-peak enlazan 5.1 (antes: rechazo).
  let completo:GrafoConfig=serde_json::from_value(json!({"inserts":[
   {"tipo":"restauracion","bus":"dialogue"},
   {"tipo":"reverb","bus":"music","wet":0.4},
   {"tipo":"true_peak","bus":"master","ceiling_dbtp":-1.5}]})).unwrap();
  let manifest2=manifiesto(dir,completo,Some("5.1".into()),Some("5.1".into()));
  let receipt2=render(&manifest2,&dir.join("51b.raw"),0,9600,&r).unwrap();
  assert_eq!(receipt2.channels,6);
  assert_eq!(receipt2.grafo.as_ref().unwrap().latency_samples,216);
  assert!(receipt2.qc.as_ref().unwrap().true_peak_dbtp.unwrap()<=-1.5+0.1);
 }

 #[test]
 fn ruteo_51_centro_surrounds_lfe_y_continuidad_de_rango(){
  let r=Runner::default();let tmp=Temp::new(&env::temp_dir()).unwrap();let dir=&tmp.0;
  // Diálogo a centro, música a lr_surround: C con diálogo, Ls/Rs a
  // -6 dB de L/R de música y LFE con graves (fuente senoidal baja).
  let (_,sha)=escribir(dir,"src.raw",48000,|i|{let v=((i as f32)*0.00654).sin()*0.4;[v,v]});
  let m=Manifest{schema:1,sample_rate:48000,frames:48000,master_gain:1.,
   buses:vec![
    Bus{id:"dialogue".into(),gain:1.,layout:Some("5.1".into()),destino_51:Some("centro".into())},
    Bus{id:"music".into(),gain:1.,layout:Some("5.1".into()),destino_51:Some("lr_surround".into())}],
   grafo:serde_json::from_value(json!({"inserts":[{"tipo":"true_peak","bus":"dialogue","ceiling_dbtp":-1.0}],
    "faders":[{"bus":"music","puntos":[{"muestra":0,"valor":1.0},{"muestra":48000,"valor":0.5}]}]})).unwrap(),
   master_layout:Some("5.1".into()),
   tracks:vec![
    Track{id:"voz".into(),bus:"dialogue".into(),gain:1.,balance:0.,mute:false,solo:false,clips:vec![Clip{path:"src.raw".into(),sha256:sha.clone(),at:0,source_start:0,frames:48000,gain_start:1.,gain_end:1.}]},
    Track{id:"mus".into(),bus:"music".into(),gain:0.5,balance:0.,mute:false,solo:false,clips:vec![Clip{path:"src.raw".into(),sha256:sha,at:0,source_start:0,frames:48000,gain_start:1.,gain_end:1.}]}]};
  let manifest=dir.join("m51.json");fs::write(&manifest,serde_json::to_vec(&m).unwrap()).unwrap();
  let receipt=render(&manifest,&dir.join("full51.raw"),0,48000,&r).unwrap();
  assert_eq!(receipt.channels,6);
  let grafo=receipt.grafo.as_ref().unwrap();
  assert_eq!(grafo.buses[0].destino_51.as_deref(),Some("centro"));
  assert_eq!(grafo.buses[0].latency_samples,216,"PDC: diálogo con limitador");
  assert_eq!(grafo.latency_samples,216);
  let qc=receipt.qc.as_ref().unwrap();
  let nombres:Vec<_>=qc.canales.iter().map(|c|c.nombre).collect();
  assert_eq!(nombres,["L","R","C","LFE","Ls","Rs"]);
  for (ch,nombre) in nombres.iter().enumerate(){
   assert!(qc.canales[ch].peak>0.01,"canal {nombre} sin señal: pico {}",qc.canales[ch].peak);
  }
  assert!(qc.integrated_lufs.is_some(),"LUFS 5.1 medido");
  let x=leer(&dir.join("full51.raw"),6);
  // Ls = 0.5 * L de música (diálogo no va a L/Ls): relación exacta
  // salvo el fader común, que multiplica ambos igual.
  for i in [1000usize,20000,47999]{
   assert!((x[i][4]-0.5*x[i][0]).abs()<1e-6,"Ls/L en {i}: {} vs {}",x[i][4],x[i][0]);
  }
  // Continuidad DSP + cruce LFE: rango tardío = sufijo bit a bit.
  render(&manifest,&dir.join("rango51.raw"),24000,24000,&r).unwrap();
  let y=leer(&dir.join("rango51.raw"),6);
  assert_eq!(y.as_slice(),&x[24000..],"rango 5.1 exacto contra render completo");
 }
}
