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
pub struct Analysis{pub frames:u64,pub windows:usize,pub rms_dbfs:f64,pub peak_dbfs:f64,pub crest_db:f64,pub quiet_window_rms_dbfs:f64,pub active_p90_rms_dbfs:Option<f64>,pub active_p50_rms_dbfs:Option<f64>,pub spectral_flatness:f64,pub centroid_hz:f64,pub energy_fraction:[f64;6],pub tonal_candidates:Vec<Peak>,pub clipped_samples:u64}
#[derive(Debug,Serialize)]
pub struct Comparison{pub rms_matching_gain_db:f64,pub matched_residual_db:f64,pub matched_peak_dbfs:f64,pub crest_change_db:f64,pub band_fraction_change:[f64;6],pub correlation:f64,pub matched_would_clip:bool}
#[derive(Debug,Serialize)]
pub struct Advice{pub baseline:Analysis,pub candidate:Option<Settings>,pub processed:Option<Analysis>,pub comparison:Option<Comparison>,pub rationale:Vec<String>,pub warnings:Vec<String>,pub revision:u64,pub document_sha256:String,pub start:u64,pub frames:u64,pub voice_intent:bool}
fn fft(re:&mut[f64;N],im:&mut[f64;N]){
    let mut j=0;for i in 1..N{let mut bit=N>>1;while j&bit!=0{j^=bit;bit>>=1;}j^=bit;if i<j{re.swap(i,j);im.swap(i,j);}}
    let mut len=2;while len<=N{let a=-2.*std::f64::consts::PI/len as f64;let (si,co)=a.sin_cos();
        for start in (0..N).step_by(len){let (mut wr,mut wi)=(1.,0.);for k in 0..len/2{let i=start+k;let j=i+len/2;let (r,v)=(re[j]*wr-im[j]*wi,re[j]*wi+im[j]*wr);re[j]=re[i]-r;im[j]=im[i]-v;re[i]+=r;im[i]+=v;(wr,wi)=(wr*co-wi*si,wr*si+wi*co);}}
        len*=2;
    }
}
fn load_pcm(path:&Path,r:&Runner)->Result<Vec<[f32;2]>>{
    if !regular(path){return Err(err("Analysis requires regular PCM file"))}
    let mut f=File::open(path)?;let bytes=f.metadata()?.len();
    if bytes%8!=0||!(N as u64..=MAX).contains(&(bytes/8)){return Err(err("Analysis range must contain 2048 samples to 30 seconds"))}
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
    let mut spectrum=vec![0.;N/2+1];let mut persistent=vec![0usize;N/2+1];let mut levels=vec![];let mut active=0usize;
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
        for (dst,src) in spectrum.iter_mut().zip(&p){*dst+=*src;}
        for i in 7..N/2-6{
            if p[i]>p[i-1]&&p[i]>=p[i+1]&&p[i]/total>0.015&&prominence(&p,i)>12.{persistent[i]+=1;}
        }
    }
    levels.sort_by(f64::total_cmp);
    let quiet=percentile(&levels,0.1);let gate=(quiet+10.).min(-45.).max(-75.);
    let active_levels:Vec<_>=levels.iter().copied().filter(|v|*v>=gate).collect();
    let p50=(!active_levels.is_empty()).then(||percentile(&active_levels,0.5));let p90=(!active_levels.is_empty()).then(||percentile(&active_levels,0.9));
    let total=spectrum.iter().sum::<f64>();let mut fractions=[0.;6];let mut centroid=0.;let mut flatness=0.;
    if total>0.{
        let mut logs=0.;
        for (i,&v) in spectrum.iter().enumerate(){
            let hz=i as f64*FS/N as f64;let b=if hz<80.{0}else if hz<250.{1}else if hz<1000.{2}else if hz<4000.{3}else if hz<8000.{4}else{5};
            fractions[b]+=v/total;centroid+=hz*v/total;logs+=(v/total).max(1e-30).ln();
        }
        flatness=(logs/spectrum.len()as f64).exp()*spectrum.len()as f64;
    }
    let mut peaks=vec![];if active>=5{for i in 7..N/2-6{
        let persistence=persistent[i]as f64/active as f64;
        if persistence>=0.5&&spectrum[i]>spectrum[i-1]&&spectrum[i]>=spectrum[i+1]&&prominence(&spectrum,i)>12.{
            peaks.push(Peak{hz:i as f64*FS/N as f64,prominence_db:prominence(&spectrum,i),persistence});
        }
    }}
    peaks.sort_by(|a,b|b.prominence_db.total_cmp(&a.prominence_db));peaks.truncate(8);
    Ok(Analysis{frames:x.len()as u64,windows:levels.len(),rms_dbfs:db(rms),peak_dbfs:db(peak),crest_db:if peak>0.{db(peak)-db(rms)}else{0.},quiet_window_rms_dbfs:quiet,active_p90_rms_dbfs:p90,active_p50_rms_dbfs:p50,spectral_flatness:flatness,centroid_hz:centroid,energy_fraction:fractions,tonal_candidates:peaks,clipped_samples:clipped})
}
fn recommend(a:&Analysis,voice:bool)->(Option<Settings>,Vec<String>){
    let mut why=vec![];let mut s=Settings::default();
    if a.rms_dbfs< -65.||a.active_p90_rms_dbfs.is_none(){why.push("Insufficient active signal; no automatic adjustment".into());return(None,why)}
    if a.clipped_samples>0{why.push("Baseline reaches full scale; reduce master gain and repeat before recommending".into());return(None,why)}
    if voice&&a.energy_fraction[0]>0.08{ s.eq_enabled=true;s.highpass_hz=Some(65.);why.push("Voice intent and substantial energy below 80 Hz: conservative 65 Hz highpass; may remove intended bass".into());}
    // A persistent tone is not proof of a resonance. Never auto-notch it.
    if !a.tonal_candidates.is_empty(){why.push("Persistent narrow peaks are review candidates only; no automatic notch".into());}
    if voice&&a.energy_fraction[1]>0.55&&a.energy_fraction[3]<0.12{
        s.eq_enabled=true;s.bands[0]=Band{hz:180.,q:0.8,db:-2.};why.push("Voice intent: low-mid concentration, tentative broad -2 dB cut".into());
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
    Ok(Comparison{rms_matching_gain_db:db(gain),matched_residual_db:power_db(err2/x2),matched_peak_dbfs:db(peak),crest_change_db:bb.crest_db-aa.crest_db,band_fraction_change:std::array::from_fn(|i|bb.energy_fraction[i]-aa.energy_fraction[i]),correlation:(xy/(x2*y2).sqrt()).clamp(-1.,1.),matched_would_clip:peak>1.})
}
/// Actual journal render twice, no permanent output, same revision and sources.
/// Recommendation is returned for human approval, never mutates the project.
pub fn recommend_sequence(journal:&Path,cache:&Path,blocks:&Path,start:u64,count:u64,mix:&sequence_audio::Mix,voice:bool,r:&Runner)->Result<Advice>{
    if !(N as u64..=MAX).contains(&count){return Err(err("Select 2048 samples to 30 seconds for analysis"))}
    let status=commands::status(journal)?;let mut m=mix.clone();
    if m.expected_revision.is_some_and(|v|v!=status.revision)||m.expected_document_sha256.as_ref().is_some_and(|v|v!=&status.document_sha256){return Err(err("Stale analysis request"))}
    m.expected_revision=Some(status.revision);m.expected_document_sha256=Some(status.document_sha256.clone());m.dsp=Default::default();
    let t=Temp::new(&env::temp_dir())?;let before=t.0.join("before.raw");let after=t.0.join("after.raw");
    let baseline_report=sequence_audio::render_cached(journal,&before,cache,start,count,&m,r,2048,blocks,256)?;
    let x=load_pcm(&before,r)?;let baseline=analyze(&x,r)?;
    let (mut candidate,mut rationale)=recommend(&baseline,voice);
    if baseline_report["mix"]["clipped_samples"].as_u64().unwrap_or(0)>0{candidate=None;rationale.push("Pre-clamp graph overload detected; lower gain first".into());}
    let mut processed=None;let mut comparison=None;
    if let Some(s)=&candidate{
        m.dsp=s.clone();let report=sequence_audio::render_cached(journal,&after,cache,start,count,&m,r,2048,blocks,256)?;
        if report["input_sha256"]!=baseline_report["input_sha256"]{return Err(err("Sources changed between comparisons"))}
        let y=load_pcm(&after,r)?;let a=analyze(&y,r)?;comparison=Some(compare(&x,&y,&baseline,&a,r)?);processed=Some(a);
    }
    let current=commands::status(journal)?;if current.revision!=status.revision||current.document_sha256!=status.document_sha256{return Err(err("Journal changed during analysis"))}
    Ok(Advice{baseline,candidate,processed,comparison,rationale,warnings:vec!["Quiet-window percentile is not an isolated noise floor or SNR".into(),"Spectral peaks may be intentional harmonics; no classification of noise or defects".into(),"RMS matching is not perceptual LUFS or a quality score; residual and correlation describe change only".into(),"Analyzes selected mixed output, not an isolated dialogue track unless other tracks are muted".into()],revision:status.revision,document_sha256:status.document_sha256,start,frames:count,voice_intent:voice})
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
    #[test]fn silence_and_overload_abstain(){
        let r=Runner::default();let a=analyze(&vec![[0.;2];N],&r).unwrap();assert!(recommend(&a,true).0.is_none());
        let a=analyze(&vec![[1.;2];N],&r).unwrap();assert!(recommend(&a,true).0.is_none());
    }
}
