//! Local, bounded spectral analysis and explicit, reversible recommendations.
//! A tone is not necessarily a defect. No model, noise classifier, LUFS or MOS claim.
#![forbid(unsafe_code)]
use super::*;
use crate::audio_dsp::{Band,Settings};
const N:usize=2048;const HOP:usize=N/2;const FS:f64=48000.;const MAX:u64=30*48000;
fn db(x:f64)->f64{20.*x.max(1e-15).log10()}
fn power_db(x:f64)->f64{10.*x.max(1e-30).log10()}
fn percentile(x:&[f64],q:f64)->f64{x[((x.len()-1)as f64*q).round()as usize]}
#[derive(Clone,Debug,Serialize)]
pub struct Peak{pub hz:f64,pub prominence_db:f64,pub persistence:f64}
#[derive(Clone,Debug,Serialize)]
pub struct NoiseEvidence{pub quiet_windows:usize,pub quiet_flatness:Option<f64>,pub quiet_to_active_db:Option<f64>,pub broadband_quiet_candidate:bool}
#[derive(Clone,Debug,Serialize)]
pub struct Analysis{pub frames:u64,pub windows:usize,pub rms_dbfs:f64,pub peak_dbfs:f64,pub crest_db:f64,pub quiet_window_rms_dbfs:f64,pub active_p90_rms_dbfs:Option<f64>,pub active_p50_rms_dbfs:Option<f64>,pub spectral_flatness:f64,pub centroid_hz:f64,pub energy_fraction:[f64;6],pub band_centroid_hz:[f64;6],pub noise_evidence:NoiseEvidence,pub tonal_candidates:Vec<Peak>,pub clipped_samples:u64,pub loudness:audio_loudness::Meter,pub mains_tone:audio_hum::Diagnosis}
#[derive(Debug,Serialize)]
pub struct Comparison{pub rms_matching_gain_db:f64,pub matched_residual_db:f64,pub matched_peak_dbfs:f64,pub crest_change_db:f64,pub band_fraction_change:[f64;6],pub correlation:f64,pub matched_would_clip:bool,pub loudness_delta_lu:Option<f64>,pub loudness_matching_gain_db:Option<f64>,pub mono_fold_change_db:Option<f64>}
#[derive(Debug,Serialize)]
pub struct Advice{pub baseline:Analysis,pub candidate:Option<Settings>,pub processed:Option<Analysis>,pub comparison:Option<Comparison>,pub rationale:Vec<String>,pub warnings:Vec<String>,pub revision:u64,pub document_sha256:String,pub start:u64,pub frames:u64,pub voice_intent:bool,pub diagnostic_track:Option<String>}
pub(crate) fn fft(re:&mut[f64;N],im:&mut[f64;N]){
    let mut j=0;for i in 1..N{let mut bit=N>>1;while j&bit!=0{j^=bit;bit>>=1;}j^=bit;if i<j{re.swap(i,j);im.swap(i,j);}}
    let mut len=2;while len<=N{let a=-2.*std::f64::consts::PI/len as f64;let (si,co)=a.sin_cos();
        for start in (0..N).step_by(len){let (mut wr,mut wi)=(1.,0.);for k in 0..len/2{let i=start+k;let j=i+len/2;let (r,v)=(re[j]*wr-im[j]*wi,re[j]*wi+im[j]*wr);re[j]=re[i]-r;im[j]=im[i]-v;re[i]+=r;im[i]+=v;(wr,wi)=(wr*co-wi*si,wr*si+wi*co);}}
        len*=2;
    }
}
pub(crate) fn load_pcm(path:&Path,r:&Runner)->Result<Vec<[f32;2]>>{
    load_pcm_budgeted(path,r,MAX)
}
/// Same verified loader with an explicit sample budget for callers whose
/// design scales past the 30-second analysis excerpt (rhythm review).
/// The budget is the caller's declared memory bound, never implicit.
pub(crate) fn load_pcm_budgeted(path:&Path,r:&Runner,max_samples:u64)->Result<Vec<[f32;2]>>{
    if !regular(path){return Err(err("Analysis requires regular PCM file"))}
    let mut f=File::open(path)?;let bytes=f.metadata()?.len();
    if bytes%8!=0||!(N as u64..=max_samples).contains(&(bytes/8)){return Err(err("Analysis range outside declared sample budget"))}
    let mut out=Vec::with_capacity((bytes/8)as usize);let mut b=[0u8;8192];
    let mut left=bytes;while left>0{r.check()?;let n=left.min(b.len()as u64)as usize;f.read_exact(&mut b[..n])?;
        for c in b[..n].chunks_exact(8){let x=[f32::from_le_bytes(c[..4].try_into().unwrap()),f32::from_le_bytes(c[4..].try_into().unwrap())];if x.iter().any(|v|!v.is_finite()||v.abs()>16.){return Err(err("Invalid analysis sample"))}out.push(x);}
        left-=n as u64;
    }
    let mut extra=[0];if f.read(&mut extra)?!=0{return Err(err("Analysis input grew"))}Ok(out)
}
fn prominence(s:&[f64],i:usize)->f64{
    let neighbors=(i-6..=i+6).filter(|j|j.abs_diff(i)>=3).map(|j|s[j]).sum::<f64>()/8.;
    power_db(s[i])-power_db(neighbors)
}
pub fn analyze(x:&[[f32;2]],r:&Runner)->Result<Analysis>{
    if !(N..=MAX as usize).contains(&x.len()){return Err(err("Invalid analysis range"))}
    let mut sum=0.;let mut peak=0f64;let mut clipped=0u64;
    for (i,p) in x.iter().enumerate(){if i%8192==0{r.check()?;}for &v in p{let v=v as f64;if !v.is_finite()||v.abs()>16.{return Err(err("Invalid analysis sample"))}sum+=v*v;peak=peak.max(v.abs());if v.abs()>=1.{clipped+=1;}}}
    let rms=(sum/(x.len()*2)as f64).sqrt();
    let win:Vec<_>=(0..N).map(|i|0.5-0.5*(2.*std::f64::consts::PI*i as f64/N as f64).cos()).collect();
    let mut spectrum=vec![0.;N/2+1];let mut persistent=vec![0usize;N/2+1];let mut levels=vec![];let mut window_flatness=vec![];let mut active=0usize;
    let (mut re,mut im)=([0.;N],[0.;N]);let mut p=vec![0.;N/2+1];
    for block in x.windows(N).step_by(HOP){
        r.check()?;let energy=block.iter().map(|v|(v[0]as f64).powi(2)+(v[1]as f64).powi(2)).sum::<f64>()/(2*N)as f64;
        let level=power_db(energy);levels.push(level);if level< -75.{continue}
        active+=1;p.fill(0.);
        for ch in 0..2{
            for i in 0..N{re[i]=block[i][ch]as f64*win[i];im[i]=0.;}fft(&mut re,&mut im);
            for i in 0..=N/2{p[i]+=(re[i]*re[i]+im[i]*im[i])*if i==0||i==N/2{1.}else{2.};}
        }
        let total=p.iter().sum::<f64>().max(1e-30);
        let flat=(p.iter().map(|v|(v/total).max(1e-30).ln()).sum::<f64>()/p.len()as f64).exp()*p.len()as f64;
        window_flatness.push((level,flat.clamp(0.,1.)));
        for (dst,src) in spectrum.iter_mut().zip(&p){*dst+=*src;}
        for i in 7..N/2-6{
            if p[i]>p[i-1]&&p[i]>=p[i+1]&&p[i]/total>0.015&&prominence(&p,i)>12.{persistent[i]+=1;}
        }
    }
    levels.sort_by(f64::total_cmp);
    let quiet=percentile(&levels,0.1);let gate=(quiet+10.).min(-45.).max(-75.);
    let active_levels:Vec<_>=levels.iter().copied().filter(|v|*v>=gate).collect();
    let p50=(!active_levels.is_empty()).then(||percentile(&active_levels,0.5));let p90=(!active_levels.is_empty()).then(||percentile(&active_levels,0.9));
    let total=spectrum.iter().sum::<f64>();let mut fractions=[0.;6];let mut band_centroid=[0.;6];let mut centroid=0.;let mut flatness=0.;
    if total>0.{
        let mut logs=0.;
        for (i,&v) in spectrum.iter().enumerate(){
            let hz=i as f64*FS/N as f64;let b=if hz<80.{0}else if hz<250.{1}else if hz<1000.{2}else if hz<4000.{3}else if hz<8000.{4}else{5};
            fractions[b]+=v/total;band_centroid[b]+=hz*v/total;centroid+=hz*v/total;logs+=(v/total).max(1e-30).ln();
        }
        flatness=(logs/spectrum.len()as f64).exp()*spectrum.len()as f64;
    }
    for i in 0..6{if fractions[i]>0.{band_centroid[i]/=fractions[i];}}
    let quiet_flatness:Vec<_>=window_flatness.iter().filter(|(level,_)|*level<=quiet+3.&&p50.is_some_and(|v|v-*level>=12.)).map(|(_,f)|*f).collect();
    let quiet_mean=(!quiet_flatness.is_empty()).then(||quiet_flatness.iter().sum::<f64>()/quiet_flatness.len()as f64);
    let noise_evidence=NoiseEvidence{quiet_windows:quiet_flatness.len(),quiet_flatness:quiet_mean,quiet_to_active_db:p50.map(|v|quiet-v),broadband_quiet_candidate:quiet_flatness.len()>=5&&quiet_mean.is_some_and(|v|v>=0.25)};
    let mut peaks=vec![];if active>=5{for i in 7..N/2-6{
        let persistence=persistent[i]as f64/active as f64;
        if persistence>=0.5&&spectrum[i]>spectrum[i-1]&&spectrum[i]>=spectrum[i+1]&&prominence(&spectrum,i)>12.{
            let (l,c,r)=(spectrum[i-1].max(1e-30).ln(),spectrum[i].max(1e-30).ln(),spectrum[i+1].max(1e-30).ln());
            let denom=l-2.*c+r;let offset=if denom.abs()>1e-12{(0.5*(l-r)/denom).clamp(-0.5,0.5)}else{0.};
            peaks.push(Peak{hz:(i as f64+offset)*FS/N as f64,prominence_db:prominence(&spectrum,i),persistence});
        }
    }}
    peaks.sort_by(|a,b|b.prominence_db.total_cmp(&a.prominence_db));peaks.truncate(8);
    Ok(Analysis{frames:x.len()as u64,windows:levels.len(),rms_dbfs:db(rms),peak_dbfs:db(peak),crest_db:if peak>0.{db(peak)-db(rms)}else{0.},quiet_window_rms_dbfs:quiet,active_p90_rms_dbfs:p90,active_p50_rms_dbfs:p50,spectral_flatness:flatness,centroid_hz:centroid,energy_fraction:fractions,band_centroid_hz:band_centroid,noise_evidence,tonal_candidates:peaks,clipped_samples:clipped,loudness:audio_loudness::measure(x,r)?,mains_tone:audio_hum::diagnose(x,r)?})
}
fn recommend(a:&Analysis,voice:bool)->(Option<Settings>,Vec<String>){
    let mut why=vec![];let mut s=Settings::default();
    if a.loudness.mono_fold_loss_db.is_some_and(|v|v< -6.){why.push("Mono fold loses more than 6 dB: review stereo phase; no automatic channel inversion".into());}
    if a.loudness.left_dc.abs().max(a.loudness.right_dc.abs())>0.01{why.push("DC component above 1% of full scale: inspect capture chain".into());}
    if a.rms_dbfs< -65.||a.active_p90_rms_dbfs.is_none(){why.push("Insufficient active signal; no automatic adjustment".into());return(None,why)}
    if a.clipped_samples>0{why.push("Baseline reaches full scale; reduce master gain and repeat before recommending".into());return(None,why)}
    if voice&&a.energy_fraction[0]>0.08{
        let hz=(a.band_centroid_hz[0]*1.25).clamp(35.,80.);
        s.eq_enabled=true;s.highpass_hz=Some(hz);why.push(format!("Voice intent and low-band energy {:.1}%: tentative {:.1} Hz highpass derived from band centroid; may remove intended bass",a.energy_fraction[0]*100.,hz));
    }
    if a.noise_evidence.broadband_quiet_candidate{why.push("Separated quiet windows show broadband energy: review possible background noise; no automatic denoising".into());}
    for e in &a.mains_tone.candidates{why.push(format!("Persistent {:.0} Hz tone in separated quiet and active windows; review mains hum or intended bass. Manual trial: -3 dB, Q 8; not applied automatically",e.hz));}
    // A persistent tone is not proof of a resonance. Never auto-notch it.
    if !a.tonal_candidates.is_empty(){why.push("Persistent narrow peaks are review candidates only; no automatic notch".into());}
    if voice&&a.energy_fraction[1]>0.55&&a.energy_fraction[3]<0.12{
        let hz=a.band_centroid_hz[1].clamp(80.,250.);
        let gain=-(1.+(a.energy_fraction[1]-0.55)*5.).clamp(1.,3.);
        s.eq_enabled=true;s.bands[0]=Band{hz,q:0.8,db:gain};why.push(format!("Voice intent: concentrated low-mid energy; tentative broad {:.2} dB cut at {:.1} Hz",gain,hz));
    }
    let p90=a.active_p90_rms_dbfs.unwrap();let spread=p90-a.active_p50_rms_dbfs.unwrap_or(p90);
    if a.crest_db>12.&&spread>5.{
        s.compressor.enabled=true;s.compressor.threshold_db=(p90+4.).clamp(-36.,-6.);s.compressor.ratio=(1.5+spread/12.).clamp(1.5,3.);s.compressor.knee_db=6.;s.compressor.attack_ms=12.;s.compressor.release_ms=150.;
        why.push("High crest and active-window level spread: modest linked compression, no makeup gain".into());
    }
    if a.peak_dbfs> -3.||s.eq_enabled{s.limiter.enabled=true;s.limiter.ceiling_db=-1.5;why.push("Sample-peak headroom: -1.5 dBFS ceiling; not true peak".into());}
    if s.active(){(Some(s),why)}else{why.push("No strong evidence for correction under current rules".into());(None,why)}
}
pub fn compare(a:&[[f32;2]],b:&[[f32;2]],aa:&Analysis,bb:&Analysis,r:&Runner)->Result<Comparison>{
    if a.len()!=b.len()||a.is_empty(){return Err(err("Comparison requires aligned equal-length PCM"))}
    let(mut x2,mut y2,mut xy)=(0.,0.,0.);let(mut peak,mut err2)=(0f64,0.);
    for (i,(a,b)) in a.iter().zip(b).enumerate(){if i%8192==0{r.check()?;}for ch in 0..2{let x=a[ch]as f64;let y=b[ch]as f64;x2+=x*x;y2+=y*y;xy+=x*y;}}
    if x2<=1e-20||y2<=1e-20{return Err(err("Insufficient energy for level-matched comparison"))}
    let gain=(x2/y2).sqrt();
    for (i,(a,b)) in a.iter().zip(b).enumerate(){if i%8192==0{r.check()?;}for ch in 0..2{let y=b[ch]as f64*gain;peak=peak.max(y.abs());err2+=(a[ch]as f64-y).powi(2);}}
    Ok(Comparison{rms_matching_gain_db:db(gain),matched_residual_db:power_db(err2/x2),matched_peak_dbfs:db(peak),crest_change_db:bb.crest_db-aa.crest_db,band_fraction_change:std::array::from_fn(|i|bb.energy_fraction[i]-aa.energy_fraction[i]),correlation:(xy/(x2*y2).sqrt()).clamp(-1.,1.),matched_would_clip:peak>1.,loudness_delta_lu:aa.loudness.integrated_lufs.zip(bb.loudness.integrated_lufs).map(|(a,b)|b-a),loudness_matching_gain_db:aa.loudness.integrated_lufs.zip(bb.loudness.integrated_lufs).map(|(a,b)|a-b),mono_fold_change_db:aa.loudness.mono_fold_loss_db.zip(bb.loudness.mono_fold_loss_db).map(|(a,b)|b-a)})
}
/// Actual journal render twice, no permanent output, same revision and sources.
/// Recommendation is returned for human approval, never mutates the project.
pub fn recommend_sequence(journal:&Path,cache:&Path,blocks:&Path,start:u64,count:u64,mix:&sequence_audio::Mix,voice:bool,r:&Runner)->Result<Advice>{recommend_sequence_budgeted(journal,cache,blocks,start,count,mix,voice,r,2048,256)}
 pub(crate) fn recommend_sequence_budgeted(journal:&Path,cache:&Path,blocks:&Path,start:u64,count:u64,mix:&sequence_audio::Mix,voice:bool,r:&Runner,budget:u64,block_budget:u64)->Result<Advice>{
    if mix.es_51(){return Err(err("Análisis/recomendación DSP es estéreo; con master_layout 5.1 usa el QC de la exportación (mix.qc) o analiza una mezcla estéreo, no se reinterpretan 6 canales como estéreo"))}
    if !(N as u64..=MAX).contains(&count){return Err(err("Select 2048 samples to 30 seconds for analysis"))}
    let status=commands::status(journal)?;let mut m=mix.clone();
    if m.expected_revision.is_some_and(|v|v!=status.revision)||m.expected_document_sha256.as_ref().is_some_and(|v|v!=&status.document_sha256){return Err(err("Stale analysis request"))}
    m.expected_revision=Some(status.revision);m.expected_document_sha256=Some(status.document_sha256.clone());m.dsp=Default::default();
    let t=Temp::new(&env::temp_dir())?;let before=t.0.join("before.raw");let after=t.0.join("after.raw");
    let baseline_report=sequence_audio::render_cached(journal,&before,cache,start,count,&m,r,budget,blocks,block_budget)?;
    let x=load_pcm(&before,r)?;if x.len()as u64!=count||sequence_audio::output_sha256(&baseline_report)!=Some(hash(&before)?.as_str()){return Err(err("Baseline PCM identity mismatch"))}let baseline=analyze(&x,r)?;
    let (mut candidate,mut rationale)=recommend(&baseline,voice);
    if baseline_report["mix"]["clipped_samples"].as_u64().unwrap_or(0)>0{candidate=None;rationale.push("Pre-clamp graph overload detected; lower gain first".into());}
    let mut processed=None;let mut comparison=None;
    if let Some(s)=&candidate{
        m.dsp=s.clone();let report=sequence_audio::render_cached(journal,&after,cache,start,count,&m,r,budget,blocks,block_budget)?;
        if report["input_sha256"]!=baseline_report["input_sha256"]{return Err(err("Sources changed between comparisons"))}
        let y=load_pcm(&after,r)?;if y.len()as u64!=count||sequence_audio::output_sha256(&report)!=Some(hash(&after)?.as_str()){return Err(err("Candidate PCM identity mismatch"))}let a=analyze(&y,r)?;
        if a.clipped_samples>0||report["mix"]["clipped_samples"].as_u64().unwrap_or(0)>0||a.rms_dbfs< -65.{
            candidate=None;rationale.push("Candidate rejected: overload or insufficient output signal; original mix preserved".into());processed=Some(a);
        }else{
            let measured=compare(&x,&y,&baseline,&a,r)?;
            if measured.matched_would_clip{rationale.push("RMS-matched audition would exceed full scale; attenuate both sides equally for listening".into());}
            if measured.mono_fold_change_db.is_some_and(|v|v< -3.){candidate=None;rationale.push("Candidate rejected: mono fold compatibility deteriorated by more than 3 dB".into());}else{comparison=Some(measured);}processed=Some(a);
        }
    }
    let current=commands::status(journal)?;if current.revision!=status.revision||current.document_sha256!=status.document_sha256{return Err(err("Journal changed during analysis"))}
    Ok(Advice{baseline,candidate,processed,comparison,rationale,warnings:vec!["Quiet-window percentile is not an isolated noise floor or SNR".into(),"Spectral peaks may be intentional harmonics; no classification of noise or defects".into(),"RMS matching and gated excerpt LUFS are separate metrics; neither establishes quality; no true peak or broadcast certification".into(),"Analyzes selected mixed output, not an isolated dialogue track unless other tracks are muted".into()],revision:status.revision,document_sha256:status.document_sha256,start,frames:count,voice_intent:voice,diagnostic_track:None})
}
/// Sequential listening comparison: A, 0.5 s silence, B, at matched
/// RMS and a shared sample-peak ceiling. This is not a blind ABX test.
#[derive(Debug,Serialize)]
pub struct Audition {
    pub revision:u64,pub document_sha256:String,pub input_sha256:String,
    pub controls_sha256:String,pub frames_each:u64,pub gap_frames:u64,pub total_frames:u64,
    pub gain_a:f64,pub gain_b:f64,pub matched_rms_a_dbfs:f64,pub matched_rms_b_dbfs:f64,
    pub peak_dbfs:f64,pub sha256:String,pub comparison:Comparison,pub matching_mode:String,pub matched_lufs_a:Option<f64>,pub matched_lufs_b:Option<f64>,
}
const GAP:u64=24000;
fn audition_gains(a:&Analysis,b:&Analysis)->Result<(f64,f64)>{
    if a.rms_dbfs< -65.||b.rms_dbfs< -65.||a.clipped_samples>0||b.clipped_samples>0{return Err(err("Audition requires active nonclipped signals"))}
    let rms_a=10f64.powf(a.rms_dbfs/20.);let rms_b=10f64.powf(b.rms_dbfs/20.);
    let target=rms_a.min(rms_b);
    let ga=target/rms_a;let gb=target/rms_b;
    let peak=(10f64.powf(a.peak_dbfs/20.)*ga).max(10f64.powf(b.peak_dbfs/20.)*gb);
    let common=(10f64.powf(-1./20.)/peak.max(1e-15)).min(1.);
    Ok((ga*common,gb*common))
}
fn loudness_gains(a:&Analysis,b:&Analysis)->Result<(f64,f64)>{
    if a.clipped_samples>0||b.clipped_samples>0{return Err(err("Audition requires nonclipped inputs"))}
    let (a_l,b_l)=a.loudness.integrated_lufs.zip(b.loudness.integrated_lufs).ok_or("Need at least 400 ms of measurable gated loudness")?;
    let target=a_l.min(b_l);let ga=10f64.powf((target-a_l)/20.);let gb=10f64.powf((target-b_l)/20.);
    let peak=(10f64.powf(a.peak_dbfs/20.)*ga).max(10f64.powf(b.peak_dbfs/20.)*gb);
    let common=(10f64.powf(-1./20.)/peak.max(1e-15)).min(1.);
    Ok((ga*common,gb*common))
}
fn audition_wav(path:&Path,a:&[[f32;2]],b:&[[f32;2]],ga:f64,gb:f64,r:&Runner)->Result<(f64,f64,f64)>{
    if a.len()!=b.len()||!(N..=MAX as usize).contains(&a.len())||![ga,gb].iter().all(|g|g.is_finite()&&*g>0.&&*g<=1.){return Err(err("Invalid audition input"))}
    let frames=(a.len()as u64*2+GAP)as u32;let bytes=frames*8;
    let mut w=std::io::BufWriter::new(OpenOptions::new().write(true).create_new(true).open(path)?);
    w.write_all(b"RIFF")?;w.write_all(&(bytes+48).to_le_bytes())?;w.write_all(b"WAVEfmt ")?;
    w.write_all(&16u32.to_le_bytes())?;w.write_all(&3u16.to_le_bytes())?;w.write_all(&2u16.to_le_bytes())?;
    w.write_all(&48000u32.to_le_bytes())?;w.write_all(&384000u32.to_le_bytes())?;
    w.write_all(&8u16.to_le_bytes())?;w.write_all(&32u16.to_le_bytes())?;
    w.write_all(b"fact")?;w.write_all(&4u32.to_le_bytes())?;w.write_all(&frames.to_le_bytes())?;
    w.write_all(b"data")?;w.write_all(&bytes.to_le_bytes())?;
    let mut sums=[0f64;2];let mut peak=0f64;
    for (i,(samples,gain)) in [(a,ga),(b,gb)].into_iter().enumerate(){
        if i==1{let zero=[0u8;8192];let mut left=GAP*8;while left>0{r.check()?;let n=left.min(zero.len()as u64)as usize;w.write_all(&zero[..n])?;left-=n as u64;}}
        for (j,p) in samples.iter().enumerate(){
            if j%8192==0{r.check()?;}
            for &x in p{
                let v=(x as f64*gain)as f32;
                if !v.is_finite()||v.abs()>1.{return Err(err("Audition would clip"))}
                let v64=v as f64;peak=peak.max(v64.abs());sums[i]+=v64*v64;w.write_all(&v.to_le_bytes())?;
            }
        }
    }
    w.flush()?;w.get_ref().sync_all()?;
    Ok((db((sums[0]/(2*a.len())as f64).sqrt()),db((sums[1]/(2*b.len())as f64).sqrt()),db(peak)))
}
/// Render the actual journal twice, with master DSP bypassed/enabled.
/// Does not modify the mix, project or export settings.
pub fn audition_sequence(journal:&Path,out:&Path,cache:&Path,blocks:&Path,start:u64,count:u64,mix:&sequence_audio::Mix,r:&Runner)->Result<Audition>{audition_mode(journal,out,cache,blocks,start,count,mix,r,false)}
pub fn audition_sequence_loudness(journal:&Path,out:&Path,cache:&Path,blocks:&Path,start:u64,count:u64,mix:&sequence_audio::Mix,r:&Runner)->Result<Audition>{audition_mode(journal,out,cache,blocks,start,count,mix,r,true)}
fn audition_mode(journal:&Path,out:&Path,cache:&Path,blocks:&Path,start:u64,count:u64,mix:&sequence_audio::Mix,r:&Runner,lufs:bool)->Result<Audition>{
    if mix.es_51(){return Err(err("Audición A/B DSP es estéreo; con master_layout 5.1 exporta sequence-wav 5.1, no se reinterpretan 6 canales como estéreo"))}
    if !(N as u64..=MAX).contains(&count)||!mix.dsp.active()||out.exists()||out.extension().and_then(|s|s.to_str()).is_none_or(|s|!s.eq_ignore_ascii_case("wav")){return Err(err("Audition requires active DSP, new WAV and 2048 samples to 30 seconds"))}
    let status=commands::status(journal)?;let mut m=mix.clone();
    if m.expected_revision.is_some_and(|v|v!=status.revision)||m.expected_document_sha256.as_ref().is_some_and(|v|v!=&status.document_sha256){return Err(err("Stale audition request"))}
    m.expected_revision=Some(status.revision);m.expected_document_sha256=Some(status.document_sha256.clone());
    let settings=m.dsp.clone();m.dsp=Default::default();
    let t=Temp::new(parent(out))?;let ap=t.0.join("a.raw");let bp=t.0.join("b.raw");let wav=t.0.join("audition.wav");
    let ar=sequence_audio::render_cached(journal,&ap,cache,start,count,&m,r,2048,blocks,256)?;
    m.dsp=settings;let br=sequence_audio::render_cached(journal,&bp,cache,start,count,&m,r,2048,blocks,256)?;
    if ar["input_sha256"]!=br["input_sha256"]||ar["mix"]["clipped_samples"].as_u64()!=Some(0)||br["mix"]["clipped_samples"].as_u64()!=Some(0){return Err(err("Sources changed or mix clipped; no audition published"))}
    let a=load_pcm(&ap,r)?;let b=load_pcm(&bp,r)?;
    if a.len()as u64!=count||b.len()as u64!=count||sequence_audio::output_sha256(&ar)!=Some(hash(&ap)?.as_str())||sequence_audio::output_sha256(&br)!=Some(hash(&bp)?.as_str()){return Err(err("Audition PCM identity mismatch"))}
    let aa=analyze(&a,r)?;let bb=analyze(&b,r)?;
    let comparison=compare(&a,&b,&aa,&bb,r)?;let (ga,gb)=if lufs{loudness_gains(&aa,&bb)?}else{audition_gains(&aa,&bb)?};
    let (ra,rb,peak)=audition_wav(&wav,&a,&b,ga,gb,r)?;
    let la=audio_loudness::measure_scaled(&a,ga,r)?.integrated_lufs;let lb=audio_loudness::measure_scaled(&b,gb,r)?.integrated_lufs;
    if lufs&&la.zip(lb).is_none_or(|(a,b)|(a-b).abs()>0.15){return Err(err("Loudness gate changed after attenuation; no matched audition published"))}
    if (!lufs&&(ra-rb).abs()>0.001)||peak> -0.9999||fs::metadata(&wav)?.len()!=56+(count*2+GAP)*8{return Err(err("Audition level/size acceptance failed"))}
    let current=commands::status(journal)?;if current.revision!=status.revision||current.document_sha256!=status.document_sha256{return Err(err("Journal changed during audition"))}
    let report=Audition{revision:status.revision,document_sha256:status.document_sha256,input_sha256:ar["input_sha256"].as_str().ok_or("Missing input identity")?.to_owned(),controls_sha256:key(&m)?,frames_each:count,gap_frames:GAP,total_frames:count*2+GAP,gain_a:ga,gain_b:gb,matched_rms_a_dbfs:ra,matched_rms_b_dbfs:rb,peak_dbfs:peak,sha256:hash(&wav)?,comparison,matching_mode:if lufs{"gated_lufs"}else{"rms"}.into(),matched_lufs_a:la,matched_lufs_b:lb};
    r.check()?;fs::hard_link(wav,out)?;Ok(report)
}

#[cfg(test)]mod tests{
    use super::*;
    #[test]fn spectrum_stereo_antiphase_and_level_match(){
        let x:Vec<_>=(0..48000).map(|i|{let v=(0.2*(2.*std::f64::consts::PI*1000.*i as f64/FS).sin())as f32;[v,-v]}).collect();
        let y:Vec<_>=x.iter().map(|p|[p[0]*0.5,p[1]*0.5]).collect();let r=Runner::default();
        let a=analyze(&x,&r).unwrap();let b=analyze(&y,&r).unwrap();assert!((a.centroid_hz-1000.).abs()<30.);assert!(!a.tonal_candidates.is_empty());
        let c=compare(&x,&y,&a,&b,&r).unwrap();assert!((c.rms_matching_gain_db-6.0206).abs()<1e-4);assert!(c.matched_residual_db< -120.);assert!(c.correlation>0.99999);
        let (_,why)=recommend(&a,true);assert!(why.iter().any(|s|s.contains("no automatic notch")));
    }
    #[test]fn measured_voice_eq_and_quiet_broadband_evidence(){
        let r=Runner::default();
        let x:Vec<_>=(0..48000).map(|i|{let t=2.*std::f64::consts::PI*i as f64/FS;let v=(0.2*(187.5*t).sin()+0.1*(46.875*t).sin())as f32;[v,v]}).collect();
        let a=analyze(&x,&r).unwrap();let (s,_)=recommend(&a,true);let s=s.unwrap();
        assert!(s.eq_enabled);assert!(s.highpass_hz.is_some_and(|v|(35.0..=80.).contains(&v)));assert!((s.bands[0].hz-187.5).abs()<30.);assert!((-3.0..=-1.).contains(&s.bands[0].db));
        let mut state=123456789u32;
        let z:Vec<_>=(0..96000).map(|i|{if i<48000{let mut next=||{state=state.wrapping_mul(1664525).wrapping_add(1013904223);((state>>8)as f32/16777216.-0.5)*0.01};[next(),next()]}else{let v=(0.2*(2.*std::f64::consts::PI*1000.*i as f64/FS).sin())as f32;[v,v]}}).collect();
        let a=analyze(&z,&r).unwrap();assert!(a.noise_evidence.broadband_quiet_candidate);assert!(a.noise_evidence.quiet_windows>=5);
    }
    #[test]fn audition_wav_equal_rms_and_shared_headroom(){
        let r=Runner::default();let a=vec![[0.5f32,-0.5];N];let b=vec![[0.95f32,0.95];N];
        let aa=analyze(&a,&r).unwrap();let bb=analyze(&b,&r).unwrap();
        let (ga,gb)=audition_gains(&aa,&bb).unwrap();assert_eq!(ga,1.);assert!(gb<1.);
        let t=Temp::new(&env::temp_dir()).unwrap();let p=t.0.join("ab.wav");
        let (ra,rb,peak)=audition_wav(&p,&a,&b,ga,gb,&r).unwrap();assert!((ra-rb).abs()<0.001);assert!(peak<= -1.);
        let bytes=fs::read(&p).unwrap();assert_eq!(&bytes[..4],b"RIFF");assert_eq!(&bytes[48..52],b"data");
        assert_eq!(bytes.len(),56+(2*N+GAP as usize)*8);
        assert!(bytes[56+N*8..56+(N+GAP as usize)*8].iter().all(|x|*x==0));
        assert!(audition_wav(&p,&a,&b,ga,gb,&r).is_err());
        let loud=vec![[0.99f32,0.99];N];let la=analyze(&loud,&r).unwrap();let (ga,gb)=audition_gains(&la,&la).unwrap();assert!(ga<1.&&gb==ga);
    }
    #[test]fn loudness_match_frequency_sensitive(){
        let r=Runner::default();let x:Vec<_>=(0..48000).map(|i|{let v=(0.1*(2.*std::f64::consts::PI*50.*i as f64/FS).sin())as f32;[v,v]}).collect();let y:Vec<_>=(0..48000).map(|i|{let v=(0.1*(2.*std::f64::consts::PI*3000.*i as f64/FS).sin())as f32;[v,v]}).collect();
        let a=analyze(&x,&r).unwrap();let b=analyze(&y,&r).unwrap();let (ga,gb)=loudness_gains(&a,&b).unwrap();assert!(ga==1.&&gb<0.8);
        let la=audio_loudness::measure_scaled(&x,ga,&r).unwrap().integrated_lufs.unwrap();let lb=audio_loudness::measure_scaled(&y,gb,&r).unwrap().integrated_lufs.unwrap();assert!((la-lb).abs()<0.01);
    }
    #[test]fn silence_and_overload_abstain(){
        let r=Runner::default();let a=analyze(&vec![[0.;2];N],&r).unwrap();assert!(recommend(&a,true).0.is_none());
        let a=analyze(&vec![[1.;2];N],&r).unwrap();assert!(recommend(&a,true).0.is_none());
    }
}
