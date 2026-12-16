//! Original bounded PCM DSP, independent of external process providers.
//! Interleaved channels, shared timing and alignment, exact output lengths.
use crate::{err,Result};
const MAX:usize=16_000_000;
fn validate(x:&[f32],ch:usize)->Result<usize>{
    if !(1..=8).contains(&ch)||x.len()%ch!=0||x.len()>MAX||x.iter().any(|v|!v.is_finite()||v.abs()>16.){
        return Err(err("Invalid PCM"));
    }
    Ok(x.len()/ch)
}
/// Windowed sinc, 64–1536 taps according to downsampling ratio, 1024 phases.
/// The longer filter preserves the transition band during heavy downsampling.
pub fn resample(x:&[f32],ch:usize,src:u32,dst:u32,cancel:&dyn Fn()->bool)->Result<Vec<f32>>{
    let n=validate(x,ch)?;
    if !(8000..=192000).contains(&src)||!(8000..=192000).contains(&dst){return Err(err("Invalid sample rate"));}
    if cancel(){return Err(err("Cancelled"));}
    if src==dst{return Ok(x.to_vec());}
    let m=((n as u64*dst as u64+src as u64/2)/src as u64) as usize;
    if m>MAX/ch{return Err(err("PCM output budget"));}
    if n==0{return Ok(vec![]);}
    let cutoff=0.94*(dst as f64/src as f64).min(1.);
    let taps=(64usize*usize::try_from(src.div_ceil(dst))?).clamp(64,1536);
    let half=taps as f64/2.;
    let mut bank=vec![0f32;1024*taps];
    for (p,row) in bank.chunks_exact_mut(taps).enumerate(){
        if p%32==0&&cancel(){return Err(err("Cancelled"));}
        let mut sum=0.;
        for (k,w) in row.iter_mut().enumerate(){
            let t=k as f64-(half-1.)-p as f64/1024.;
            let z=std::f64::consts::PI*t*cutoff;
            let sinc=if z.abs()<1e-12{1.}else{z.sin()/z};
            let win=0.42+0.5*(std::f64::consts::PI*t/half).cos()+0.08*(2.*std::f64::consts::PI*t/half).cos();
            *w=(cutoff*sinc*win) as f32;sum+=*w;
        }
        for w in row{*w/=sum;}
    }
    let mut y=vec![0.;m*ch];
    for i in 0..m{
        if i%256==0&&cancel(){return Err(err("Cancelled"));}
        let q=i as u64*src as u64;
        let base=(q/dst as u64) as i64;
        let phase=((q%dst as u64)*1024/dst as u64) as usize;
        for c in 0..ch{
            let mut v=0f64;
            for (k,&w) in bank[phase*taps..(phase+1)*taps].iter().enumerate(){
                let j=(base+k as i64-(taps as i64/2-1)).clamp(0,n as i64-1) as usize;
                v+=x[j*ch+c] as f64*w as f64;
            }
            y[i*ch+c]=v as f32;
        }
    }
    Ok(y)
}
/// WSOLA: shared multichannel normalized correlation and complementary overlap.
/// Input must contain enough samples for the requested output and analysis window.
pub fn stretch(x:&[f32],ch:usize,rate:u32,speed_permille:u32,out:usize,cancel:&dyn Fn()->bool)->Result<Vec<f32>>{
    let n=validate(x,ch)?;
    if !(8000..=192000).contains(&rate)||!(500..=2000).contains(&speed_permille)||out>MAX/ch{return Err(err("Invalid stretch budget"));}
    if cancel(){return Err(err("Cancelled"));}
    if out==0{return Ok(vec![]);}
    if speed_permille==1000{return x.get(..out*ch).map(|v|v.to_vec()).ok_or_else(||err("Insufficient PCM"));}
    let hop=rate as usize/50;
    let window=2*hop;
    let search=rate as usize/200;
    let need=((out as u64*speed_permille as u64+999)/1000) as usize;
    if n<window||n<need{return Err(err("Insufficient PCM"));}
    let mut y=vec![0.;out*ch];
    let first=window.min(out);
    y[..first*ch].copy_from_slice(&x[..first*ch]);
    let mut at=hop;
    while at<out{
        if cancel(){return Err(err("Cancelled"));}
        let expected=((at as u64*speed_permille as u64+500)/1000) as usize;
        let center=expected.min(n-window);
        let lo=center.saturating_sub(search);let hi=(center+search).min(n-window);
        let overlap=hop.min(out-at);
        let mut best=center;let mut score=f64::NEG_INFINITY;
        for j in (lo..=hi).step_by(4){
            let(mut ab,mut aa,mut bb)=(0f64,0f64,0f64);
            for k in (0..overlap).step_by(8){
                for c in 0..ch{
                    let a=y[(at+k)*ch+c] as f64;let b=x[(j+k)*ch+c] as f64;
                    ab+=a*b;aa+=a*a;bb+=b*b;
                }
            }
            let s=ab/(aa*bb+1e-24).sqrt()-0.0001*j.abs_diff(center) as f64/search.max(1) as f64;
            if s>score{score=s;best=j;}
        }
        for k in 0..window.min(out-at){
            let w=(k as f32/hop as f32).min(1.);
            for c in 0..ch{
                let i=(at+k)*ch+c;
                y[i]=y[i]*(1.-w)+x[(best+k)*ch+c]*w;
            }
        }
        at+=hop;
    }
    Ok(y)
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn dc_and_length(){let x=vec![0.25;4410];let y=resample(&x,1,44100,48000,&||false).unwrap();assert_eq!(y.len(),4800);assert!(y.iter().all(|v|(*v-0.25).abs()<1e-5));}
    #[test]fn stereo_and_tone(){let x:Vec<f32>=(0..48000).flat_map(|i|{let a=(i as f32*440.*std::f32::consts::TAU/48000.).sin();[a,-a]}).collect();let y=stretch(&x,2,48000,1250,38400,&||false).unwrap();assert_eq!(y.len(),76800);assert!(y.chunks_exact(2).all(|p|(p[0]+p[1]).abs()<1e-6));let crossings=y.chunks_exact(2).map(|p|p[0]).collect::<Vec<_>>().windows(2).filter(|p|p[0]<=0.&&p[1]>0.).count();assert!((crossings as i32-352).abs()<8);}
    #[test]fn reject(){assert!(resample(&[f32::NAN],1,48000,44100,&||false).is_err());assert!(stretch(&[0.;100],1,48000,1250,100,&||false).is_err());}
}

#[test]fn native_resample_alias_and_cancellation(){
 let x:Vec<f32>=(0..19200).map(|i|(2.*std::f64::consts::PI*36000.*i as f64/192000.).sin() as f32).collect();
 let y=resample(&x,1,192000,8000,&||false).unwrap();
 assert_eq!(y.len(),800);
 let rms=(y[80..720].iter().map(|v|f64::from(*v).powi(2)).sum::<f64>()/640.).sqrt();
 assert!(rms<0.003,"stopband alias RMS {rms}");
 assert!(resample(&[0.],1,48000,48000,&||true).is_err());
 assert!(stretch(&[0.],1,48000,1000,1,&||true).is_err());
}
