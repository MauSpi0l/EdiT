//! CE2 v1: explicit scene-light path. Existing project semantics remain unchanged.
use super::{Signal,Intent,Layout,Range,Route,Alpha,Matrix,Result};
use crate::craft_full::{self as craft,Curve,Gamut,ColorSpace,GradeSpace,WorkingSpace};
use craft::spaces::{gamut_matrix,to_f32,apply3};
use serde::{Serialize,Deserialize};

#[derive(Clone,Copy,Debug,PartialEq)]
pub struct ScenePixel { rgb:[f32;3], alpha:f32, gamut:Gamut }
impl ScenePixel {
    pub fn new(rgb:[f32;3],alpha:f32,gamut:Gamut)->Result<Self>{
        if !rgb.iter().all(|x|x.is_finite()) || !(0.0..=1.0).contains(&alpha) {return Err("Invalid scene pixel".into())}
        Ok(Self{rgb,alpha,gamut})
    }
    pub fn rgb(self)->[f32;3]{self.rgb}
    pub fn alpha(self)->f32{self.alpha}
    pub fn gamut(self)->Gamut{self.gamut}
    pub fn premultiplied(self)->super::Vector{
        super::Vector{rgb:self.rgb.map(|v|v*self.alpha),alpha:self.alpha,units:super::Units::RelativeLinear,gamut:self.gamut}
    }
}
/// Native scene input only. Display-referred SDR and PQ require a separate
/// appearance mapping; HLG needs an explicit scene/display contract.
pub struct SceneInput { signal:Signal, curve:Curve, legacy709:bool, matrix:[[f32;3];3], gamut:Gamut }
impl Signal {
    pub fn prepare_scene(self, gamut:Gamut)->Result<SceneInput>{
        self.validate()?;
        if self.route!=Route::NativeHighDepth {return Err("Browser SDR is not scene light".into())}
        let (source,curve,legacy709)=match self.intent{
            Intent::Legacy709Scene=>(Gamut::Bt709,Curve::Linear,true),
            Intent::Linear709=>(Gamut::Bt709,Curve::Linear,false),
            Intent::Managed(s) if s.is_log() || s==ColorSpace::Linear709=>(s.gamut(),s.curve(),false),
            _=>return Err("Explicit scene input required; display mapping is separate".into())
        };
        Ok(SceneInput{signal:self,curve,legacy709,matrix:to_f32(&gamut_matrix(source,gamut)),gamut})
    }
}
impl SceneInput {
    fn normalized(&self,rgb:[f32;3],alpha:f32)->Result<ScenePixel>{
        if !rgb.iter().all(|v|v.is_finite()) || (self.signal.alpha==Alpha::Opaque && alpha!=1.) {return Err("Invalid encoded scene sample".into())}
        let range=match self.signal.range {Range::Full=>craft::Range::Full,Range::Limited=>craft::Range::Limited};
        // Analytical decode beyond the LUT endpoints; no tone or gamut mapping.
        let linear=if self.legacy709 {rgb.map(|v|crate::Transfer::Bt709.decode(v))}
            else {rgb.map(|v|craft::transform::decode_channel(v as f64,self.curve,range) as f32)};
        ScenePixel::new(apply3(&self.matrix,linear),alpha,self.gamut)
    }
    pub fn rgb(&self,mut encoded:[f32;3],alpha:f32)->Result<ScenePixel>{
        if self.signal.layout!=Layout::Rgb{return Err("Expected RGB".into())}
        if self.signal.range==Range::Limited{
            let k=(1u32<<(self.signal.bits-8)) as f32;
            let max=((1u32<<self.signal.bits)-1) as f32;
            encoded=encoded.map(|v|(v*max-16.*k)/(219.*k));
        }
        self.normalized(encoded,alpha)
    }
    pub fn ycbcr(&self,codes:[u32;3],alpha:f32)->Result<ScenePixel>{
        use crate::filmcraft_signal as yuv;
        let m=match self.signal.matrix{Matrix::Bt601=>yuv::Matrix::Bt601,Matrix::Bt709=>yuv::Matrix::Bt709,Matrix::Bt2020Ncl=>yuv::Matrix::Bt2020Ncl,_=>return Err("Expected YUV".into())};
        let r=if self.signal.range==Range::Full{yuv::Range::Full}else{yuv::Range::Limited};
        let v=yuv::decode_codes(codes[0],codes[1],codes[2],self.signal.bits.into(),r,m).ok_or("Invalid YUV code")?;
        self.normalized(v,alpha)
    }
}
/// Coordinate encoding only, not a color appearance transform. Inside [0,1]
/// uses FilmCraft GradeSpace SDR; outside uses its underlying signed transfer.
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum GradeCoordinates{Linear,SignedSrgb}
impl GradeCoordinates{
    pub fn encode(self,x:[f32;3])->[f32;3]{match self{
        Self::Linear=>x, Self::SignedSrgb=>x.map(|v|if (0.0..=1.0).contains(&v){GradeSpace::new(WorkingSpace::Rec709,1000.).encode([v;3])[0]}else{v.signum()*craft::linear_to_srgb(v.abs())})
    }}
    pub fn decode(self,x:[f32;3])->[f32;3]{match self{
        Self::Linear=>x, Self::SignedSrgb=>x.map(|v|if (0.0..=1.0).contains(&v){GradeSpace::new(WorkingSpace::Rec709,1000.).decode([v;3])[0]}else{v.signum()*craft::srgb_to_linear(v.abs())})
    }}
}
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Extrapolation{Linear,Hold,Reject}
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtendedCurve{pub points:Vec<[f32;2]>,pub extrapolation:Extrapolation}
impl ExtendedCurve{
    pub fn valid(&self)->bool{(2..=128).contains(&self.points.len())&&self.points.iter().flatten().all(|v|v.is_finite())&&self.points.windows(2).all(|p|p[0][0]<p[1][0])}
    pub fn sample(&self,x:f32)->Result<f32>{
        if !self.valid() || !x.is_finite(){return Err("Invalid curve".into())}
        self.sample_valid(x)
    }
    fn sample_valid(&self,x:f32)->Result<f32>{
        let p=&self.points; let n=p.len(); let i=p.partition_point(|v|v[0]<=x);
        if x<p[0][0]||x>p[n-1][0]{
            match self.extrapolation{Extrapolation::Hold=>return Ok(if i==0{p[0][1]}else{p[n-1][1]}),Extrapolation::Reject=>return Err("Outside curve domain".into()),Extrapolation::Linear=>{}}
        }
        let j=i.clamp(1,n-1);let (a,b)=(p[j-1],p[j]);
        let y=a[1]+(x-a[0])/(b[0]-a[0])*(b[1]-a[1]);
        if y.is_finite(){Ok(y)}else{Err("Curve overflow".into())}
    }
}
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneGrade{
    pub exposure_ev:f32,pub gain:[f32;3],pub offset:[f32;3],pub contrast:f32,pub pivot:f32,pub saturation:f32,
    pub coordinates:GradeCoordinates,pub channels:[Option<ExtendedCurve>;3]
}
impl Default for SceneGrade{
    fn default()->Self{Self{exposure_ev:0.,gain:[1.;3],offset:[0.;3],contrast:1.,pivot:0.18,saturation:1.,coordinates:GradeCoordinates::Linear,channels:Default::default()}}
}
pub struct PreparedGrade{grade:SceneGrade,gain:f32,luma:[f32;3],gamut:Gamut}
impl SceneGrade{
    pub fn prepare(&self,gamut:Gamut)->Result<PreparedGrade>{
        if !self.exposure_ev.is_finite()||!self.gain.iter().chain(&self.offset).chain([&self.contrast,&self.pivot,&self.saturation]).all(|v|v.is_finite())||self.channels.iter().flatten().any(|c|!c.valid()){return Err("Invalid scene grade".into())}
        let gain=2f32.powf(self.exposure_ev);
        if !gain.is_finite()||gain==0.{return Err("Exposure not representable".into())}
        Ok(PreparedGrade{grade:self.clone(),gain,luma:gamut.luma().map(|v|v as f32),gamut})
    }
}
impl PreparedGrade{
    pub fn apply(&self,p:ScenePixel)->Result<ScenePixel>{
        if p.gamut!=self.gamut{return Err("Working gamut mismatch".into())}
        let g=&self.grade;
        if *g==SceneGrade::default(){return Ok(p)}
        let mut x=std::array::from_fn(|i|{let v=p.rgb[i]*self.gain*g.gain[i]+g.offset[i];if g.contrast==1.{v}else{(v-g.pivot)*g.contrast+g.pivot}});
        let y=self.luma[0]*x[0]+self.luma[1]*x[1]+self.luma[2]*x[2];
        if g.saturation!=1.{x=x.map(|v|y+(v-y)*g.saturation);}
        if g.channels.iter().any(Option::is_some){
            let mut q=g.coordinates.encode(x);
            for (i,c) in g.channels.iter().enumerate(){if let Some(c)=c{q[i]=c.sample_valid(q[i])?;}}
            let decoded=g.coordinates.decode(q);
            for i in 0..3{if g.channels[i].is_some(){x[i]=decoded[i];}}
        }
        ScenePixel::new(x,p.alpha,p.gamut)
    }
}
/// Output boundary only: no implicit compression. Reject is useful in audits;
/// Clip is a deliberate hard delivery policy, not a professional tone mapper.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum DeliveryPolicy{Reject,Clip}
pub fn srgb_delivery(p:ScenePixel,policy:DeliveryPolicy)->Result<[f32;3]>{
    let rgb=apply3(&to_f32(&gamut_matrix(p.gamut,Gamut::Bt709)),p.rgb);
    if !rgb.iter().all(|v|v.is_finite()){return Err("Output overflow".into())}
    if policy==DeliveryPolicy::Reject && rgb.iter().any(|v|!(0.0..=1.0).contains(v)){return Err("Outside SDR delivery gamut".into())}
    Ok(rgb.map(|v|craft::linear_to_srgb(v.clamp(0.,1.))))
}
#[cfg(test)]
#[path="scene_oracle.rs"]
mod oracle;

/// Advanced open-domain primary controls.
pub mod primary;

/// Prepared professional curve contracts.
pub mod curves;
