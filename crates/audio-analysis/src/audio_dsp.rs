//! Native 48 kHz stereo mastering DSP. Independently authored from public
//! filter equations and dynamics literature. No unsafe, heap allocation per
//! sample, lookahead, oversampling or physical real-time guarantee.
#![forbid(unsafe_code)]
use douno_core::Result;
use serde::{Deserialize, Serialize};
fn err(m: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> { m.into().into() }
mod dialogue;
pub use dialogue::{Dialogue,Mains};
pub const STATE: usize = 30;
fn zero(n:&f64)->bool{*n==0.}
mod eq;pub use eq::Filter;
const FS:f64=48_000.;
fn db(v:f64)->f64{20.*v.max(1e-30).log10()}
fn amp(d:f64)->f64{10f64.powf(d/20.)}
fn within(v:f64,min:f64,max:f64)->bool{v.is_finite()&&(min..=max).contains(&v)}
fn smoothing(ms:f64)->f64{(-1000./(ms*FS)).exp()}
#[derive(Clone,Copy,Debug,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band{pub hz:f64,pub q:f64,pub db:f64}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Compressor{pub enabled:bool,pub threshold_db:f64,pub ratio:f64,pub knee_db:f64,pub attack_ms:f64,pub release_ms:f64,pub makeup_db:f64}
impl Default for Compressor{fn default()->Self{Self{enabled:false,threshold_db:-18.,ratio:3.,knee_db:6.,attack_ms:10.,release_ms:120.,makeup_db:0.}}}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Limiter{pub enabled:bool,pub ceiling_db:f64,pub release_ms:f64}
impl Default for Limiter{fn default()->Self{Self{enabled:false,ceiling_db:-1.,release_ms:80.}}}
#[derive(Clone,Debug,Serialize,Deserialize)]
#[serde(default,deny_unknown_fields)]
pub struct Settings{
    #[serde(skip_serializing_if="Dialogue::neutral")] pub dialogue:Dialogue,
    #[serde(skip_serializing_if="zero")] pub output_trim_db:f64,
    #[serde(skip_serializing_if="eq::neutral")]pub filters:[Filter;3],pub eq_enabled:bool,pub highpass_hz:Option<f64>,pub bands:[Band;3],pub compressor:Compressor,pub limiter:Limiter}
impl Default for Settings{fn default()->Self{Self{dialogue:Default::default(),output_trim_db:0.,filters:Default::default(),eq_enabled:false,highpass_hz:None,bands:[Band{hz:150.,q:0.707,db:0.},Band{hz:1500.,q:1.,db:0.},Band{hz:6500.,q:0.707,db:0.}],compressor:Default::default(),limiter:Default::default()}}}
impl Settings{
    pub fn active(&self)->bool{self.dialogue.active()||self.output_trim_db!=0.||self.eq_enabled||self.compressor.enabled||self.limiter.enabled}
    pub fn validate(&self)->Result<()>{
        self.dialogue.validate()?;
        if !within(self.output_trim_db,-48.,24.){return Err(err("Invalid master output trim"))}
        if self.highpass_hz.is_some_and(|v|!within(v,20.,500.))||self.bands.iter().any(|b|!within(b.hz,20.,20000.)||!within(b.q,0.25,12.)||!within(b.db,-18.,18.)){return Err(err("Invalid DSP EQ parameters"))}
        let c=&self.compressor;let l=&self.limiter;
        if !within(c.threshold_db,-60.,0.)||!within(c.ratio,1.,20.)||!within(c.knee_db,0.,24.)||!within(c.attack_ms,0.1,200.)||!within(c.release_ms,5.,2000.)||!within(c.makeup_db,-12.,18.)||!within(l.ceiling_db,-24.,0.)||!within(l.release_ms,5.,2000.){return Err(err("Invalid DSP dynamics parameters"))}Ok(())
    }
    /// Editable starting point, not an adaptive model or a loudness guarantee.
    pub fn dialogue_preset()->Self{
        let mut s=Self::default();s.eq_enabled=true;s.highpass_hz=Some(75.);
        s.bands=[Band{hz:250.,q:1.,db:-2.},Band{hz:3000.,q:0.9,db:2.},Band{hz:8500.,q:1.,db:0.}];
        s.compressor.enabled=true;s.compressor.threshold_db=-20.;s.compressor.ratio=3.;s.compressor.makeup_db=2.;s.limiter.enabled=true;s
    }
}
#[derive(Clone,Copy)]
struct Biquad{b0:f64,b1:f64,b2:f64,a1:f64,a2:f64,z:[[f64;2];2]}
impl Biquad{
    fn normalized(b:[f64;3],a:[f64;3])->Self{Self{b0:b[0]/a[0],b1:b[1]/a[0],b2:b[2]/a[0],a1:a[1]/a[0],a2:a[2]/a[0],z:[[0.;2];2]}}
    fn identity()->Self{Self::normalized([1.,0.,0.],[1.,0.,0.])}
    // Bilinear-transform biquad equations; gain is linear amplitude squared
    // root for the peaking section. Coefficients only computed at configuration.
    fn peak(b:Band)->Self{
        if b.db==0.{return Self::identity()}
        let w=2.*std::f64::consts::PI*b.hz/FS;let c=w.cos();let alpha=w.sin()/(2.*b.q);let a=amp(b.db/2.);
        Self::normalized([1.+alpha*a,-2.*c,1.-alpha*a],[1.+alpha/a,-2.*c,1.-alpha/a])
    }
    fn highpass(hz:f64)->Self{
        let w=2.*std::f64::consts::PI*hz/FS;let c=w.cos();let alpha=w.sin()/std::f64::consts::SQRT_2;
        Self::normalized([(1.+c)/2.,-(1.+c),(1.+c)/2.],[1.+alpha,-2.*c,1.-alpha])
    }
    fn process(&mut self,mut x:[f64;2])->[f64;2]{
        for (i,v) in x.iter_mut().enumerate(){
            let y=self.b0**v+self.z[i][0];
            let z1=self.b1**v-self.a1*y+self.z[i][1];let z2=self.b2**v-self.a2*y;
            self.z[i]=[if z1.abs()<1e-24{0.}else{z1},if z2.abs()<1e-24{0.}else{z2}];*v=y;
        }x
    }
}
fn peak(x:[f64;2])->f64{x[0].abs().max(x[1].abs())}
fn reduction(level:f64,c:&Compressor)->f64{
    let over=level-c.threshold_db;let k=c.knee_db;let slope=1.-1./c.ratio;
    if k==0.{return -slope*over.max(0.)}
    if over<=-k/2.{0.}else if over>=k/2.{-slope*over}else{-slope*(over+k/2.).powi(2)/(2.*k)}
}
#[derive(Debug,Default,Serialize)]
pub struct Report{pub max_music_reduction_db:f64,pub ducked_frames:u64,pub processed_frames:u64,pub preroll_frames:u64,pub input_peak:f64,pub output_peak:f64,pub max_compressor_reduction_db:f64,pub max_limiter_reduction_db:f64,pub limiter_active_frames:u64}
pub struct Chain{sidechain:dialogue::Sidechain,trim:f64,settings:Settings,filters:[Biquad;4],eq_por_canal:Vec<[Biquad;4]>,comp_gain_db:f64,limit_gain:f64,attack:f64,release:f64,limit_release:f64,ceiling:f64,makeup:f64}
impl Chain{
    pub fn new(s:&Settings)->Result<Self>{
        s.validate()?;
        Ok(Self{sidechain:dialogue::Sidechain::new(&s.dialogue),trim:amp(s.output_trim_db),settings:s.clone(),filters:[s.highpass_hz.map_or_else(Biquad::identity,Biquad::highpass),Biquad::build(s.bands[0],s.filters[0]),Biquad::build(s.bands[1],s.filters[1]),Biquad::build(s.bands[2],s.filters[2])],eq_por_canal:Vec::new(),comp_gain_db:0.,limit_gain:1.,attack:smoothing(s.compressor.attack_ms),release:smoothing(s.compressor.release_ms),limit_release:smoothing(s.limiter.release_ms),ceiling:amp(s.limiter.ceiling_db),makeup:amp(s.compressor.makeup_db)})
    }
    /// Exact IEEE state bits; coefficients are reconstructed from validated settings.
    pub fn snapshot(&self)->[u64;STATE]{
        let mut bits=[0u64;STATE];let mut n=0;
        for f in &self.filters{for channel in &f.z{for v in channel{bits[n]=v.to_bits();n+=1;}}}
        bits[16]=self.comp_gain_db.to_bits();bits[17]=self.limit_gain.to_bits();self.sidechain.save(&mut bits[18..]);bits
    }
    pub fn restore(&mut self,bits:[u64;STATE])->Result<()>{
        let v=bits.map(f64::from_bits);
        if v.iter().any(|x|!x.is_finite()||x.abs()>1e15)||!(-1000.0..=0.).contains(&v[16])||!(0.0..=1.).contains(&v[17]){return Err(err("Invalid DSP checkpoint state"))}
        self.sidechain.load(&v[18..])?;
        let mut n=0;for f in &mut self.filters{for channel in &mut f.z{for z in channel{*z=v[n];n+=1;}}}
        self.comp_gain_db=v[16];self.limit_gain=v[17];Ok(())
    }
    pub fn dialogue(&mut self,x:[f64;2])->([f64;2],f64){self.sidechain.process(x)}
    /// Shared gain for both channels preserves their relative balance.
    /// Limiter has instantaneous downward gain and smoothed recovery; bounds
    /// sample peaks, not reconstructed intersample/true peaks or AAC output.
    pub fn process(&mut self,mut x:[f64;2],report:&mut Report,measure:bool)->Result<[f64;2]>{
        if x.iter().any(|v|!v.is_finite()){return Err(err("Nonfinite DSP input"))}
        let input=peak(x);
        if self.settings.eq_enabled{for f in &mut self.filters{x=f.process(x);}}
        if self.settings.compressor.enabled{
            let target=reduction(db(peak(x)),&self.settings.compressor);
            let a=if target<self.comp_gain_db{self.attack}else{self.release};
            self.comp_gain_db=a*self.comp_gain_db+(1.-a)*target;
            let gain=amp(self.comp_gain_db)*self.makeup;x[0]*=gain;x[1]*=gain;
        }
        if self.settings.limiter.enabled{
            let desired=(self.ceiling/peak(x).max(1e-30)).min(1.);
            let recovery=self.limit_release*self.limit_gain+(1.-self.limit_release);
            self.limit_gain=desired.min(recovery);
            x[0]*=self.limit_gain;x[1]*=self.limit_gain;
        }
        // Last, linear makeup for a measured mix. The sample ceiling is
        // still binding if the user already has a limiter enabled.
        if self.trim != 1. {
            let g=if self.settings.limiter.enabled {
                self.trim.min(self.ceiling/peak(x).max(1e-30))
            }else{self.trim};
            x=x.map(|v|v*g);
        }
        if x.iter().any(|v|!v.is_finite()){return Err(err("Nonfinite DSP output"))}
        if measure{
            report.processed_frames+=1;report.input_peak=report.input_peak.max(input);report.output_peak=report.output_peak.max(peak(x));
            report.max_compressor_reduction_db=report.max_compressor_reduction_db.max(-self.comp_gain_db);
            report.max_limiter_reduction_db=report.max_limiter_reduction_db.max(-db(self.limit_gain));
            if self.limit_gain<0.999999{report.limiter_active_frames+=1;}
        }else{report.preroll_frames+=1;}
        Ok(x)
    }
    /// Cadena máster multicanal (5.1: L R C LFE Ls Rs) en sitio sobre
    /// un frame entrelazado. EQ por canal con estado propio, salvo el
    /// LFE (índice 3 en 6 canales) que no recibe EQ de programa;
    /// compresor con detector enlazado sin LFE y ganancia común a
    /// todos los canales; limitador de pico de muestra enlazado
    /// incluyendo el LFE. La asistencia de diálogo sigue siendo
    /// estéreo pre-bus (`dialogue`), no forma parte de esta etapa.
    pub fn process_multicanal(
        &mut self,
        x: &mut [f64],
        report: &mut Report,
        measure: bool,
    ) -> Result<()> {
        if x.is_empty() || x.len() > 8 || x.iter().any(|v| !v.is_finite()) {
            return Err(err("Nonfinite DSP input"));
        }
        let channels = x.len();
        let lfe = if channels == 6 { Some(3) } else { None };
        let input = x.iter().fold(0f64, |a, v| a.max(v.abs()));
        if self.settings.eq_enabled {
            if self.eq_por_canal.len() != channels {
                let s = &self.settings;
                self.eq_por_canal = (0..channels)
                    .map(|_| {
                        [
                            s.highpass_hz
                                .map_or_else(Biquad::identity, Biquad::highpass),
                            Biquad::build(s.bands[0], s.filters[0]),
                            Biquad::build(s.bands[1], s.filters[1]),
                            Biquad::build(s.bands[2], s.filters[2]),
                        ]
                    })
                    .collect();
            }
            for (ch, v) in x.iter_mut().enumerate() {
                if Some(ch) == lfe {
                    continue;
                }
                let mut mono = [*v, *v];
                for f in &mut self.eq_por_canal[ch] {
                    mono = f.process(mono);
                }
                *v = mono[0];
            }
        }
        let detector = |x: &[f64]| {
            x.iter()
                .enumerate()
                .filter(|(ch, _)| Some(*ch) != lfe)
                .fold(0f64, |a, (_, v)| a.max(v.abs()))
        };
        if self.settings.compressor.enabled {
            let target = reduction(db(detector(x)), &self.settings.compressor);
            let a = if target < self.comp_gain_db {
                self.attack
            } else {
                self.release
            };
            self.comp_gain_db = a * self.comp_gain_db + (1. - a) * target;
            let gain = amp(self.comp_gain_db) * self.makeup;
            for v in x.iter_mut() {
                *v *= gain;
            }
        }
        let pico = |x: &[f64]| x.iter().fold(0f64, |a, v| a.max(v.abs()));
        if self.settings.limiter.enabled {
            let desired = (self.ceiling / pico(x).max(1e-30)).min(1.);
            let recovery = self.limit_release * self.limit_gain + (1. - self.limit_release);
            self.limit_gain = desired.min(recovery);
            for v in x.iter_mut() {
                *v *= self.limit_gain;
            }
        }
        if self.trim != 1. {
            let g = if self.settings.limiter.enabled {
                self.trim.min(self.ceiling / pico(x).max(1e-30))
            } else {
                self.trim
            };
            for v in x.iter_mut() {
                *v *= g;
            }
        }
        if x.iter().any(|v| !v.is_finite()) {
            return Err(err("Nonfinite DSP output"));
        }
        if measure {
            report.processed_frames += 1;
            report.input_peak = report.input_peak.max(input);
            report.output_peak = report.output_peak.max(pico(x));
            report.max_compressor_reduction_db =
                report.max_compressor_reduction_db.max(-self.comp_gain_db);
            report.max_limiter_reduction_db =
                report.max_limiter_reduction_db.max(-db(self.limit_gain));
            if self.limit_gain < 0.999999 {
                report.limiter_active_frames += 1;
            }
        } else {
            report.preroll_frames += 1;
        }
        Ok(())
    }
}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn bypass_and_invalid_config(){
        let mut s=Settings::default();let mut c=Chain::new(&s).unwrap();let mut r=Report::default();
        assert_eq!(c.process([0.25,-0.5],&mut r,true).unwrap(),[0.25,-0.5]);s.bands[0].q=f64::NAN;assert!(Chain::new(&s).is_err());
        s=Settings::default();s.limiter.release_ms=0.;assert!(Chain::new(&s).is_err());
    }
    #[test]fn peak_eq_has_expected_center_gain(){
        let mut s=Settings::default();s.eq_enabled=true;s.bands[1]=Band{hz:1000.,q:1.,db:6.};
        let mut c=Chain::new(&s).unwrap();let mut r=Report::default();let mut input=0.;let mut output=0.;
        for i in 0..48000{let v=0.1*(2.*std::f64::consts::PI*1000.*i as f64/FS).sin();let y=c.process([v,v],&mut r,true).unwrap();if i>=24000{input+=v*v;output+=y[0]*y[0];}}
        assert!((10.*(output/input).log10()-6.).abs()<0.02);
    }
    #[test]fn highpass_rejects_dc_and_stays_finite(){
        let mut s=Settings::default();s.eq_enabled=true;s.highpass_hz=Some(80.);
        let mut c=Chain::new(&s).unwrap();let mut r=Report::default();let mut y=[0.;2];
        for _ in 0..48000{y=c.process([0.5,-0.5],&mut r,true).unwrap();}
        assert!(peak(y)<1e-9);
    }
    #[test]fn compression_static_curve_and_stereo_link(){
        let mut s=Settings::default();s.compressor.enabled=true;s.compressor.threshold_db=-20.;s.compressor.ratio=4.;s.compressor.knee_db=0.;s.compressor.attack_ms=1.;
        let mut c=Chain::new(&s).unwrap();let mut r=Report::default();let mut y=[0.;2];
        for _ in 0..48000{y=c.process([1.,0.5],&mut r,true).unwrap();}
        assert!((db(y[0])+15.).abs()<1e-6);assert!((y[0]/y[1]-2.).abs()<1e-12);
        s.compressor.knee_db=6.;assert!((reduction(-20.,&s.compressor)+0.5625).abs()<1e-12);
    }
    #[test]fn limiter_bounds_overload_and_recovers(){
        let mut s=Settings::default();s.limiter.enabled=true;s.limiter.ceiling_db=-3.;
        let mut c=Chain::new(&s).unwrap();let mut r=Report::default();
        let y=c.process([4.,-2.],&mut r,true).unwrap();assert!(peak(y)<=amp(-3.)+1e-12);assert!((y[0]/y[1]+2.).abs()<1e-12);
        let mut y=[0.;2];for _ in 0..48000{y=c.process([0.1,0.1],&mut r,true).unwrap();}
        assert!((y[0]-0.1).abs()<1e-5);assert!(r.max_limiter_reduction_db>12.);
    }
}
