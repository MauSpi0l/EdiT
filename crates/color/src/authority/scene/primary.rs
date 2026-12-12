//! CE2.2: opt-in, open-domain primary controls. No implicit gamut or output clipping.
use super::{ScenePixel,GradeCoordinates};
use crate::{authority::Result,craft_full::{Gamut,spaces::{Mat3,IDENTITY,D65,mul,mul_vec,inverse,gamut_matrix,to_f32,apply3}}};
use serde::{Serialize,Deserialize};

fn finite(x:f32)->bool{x.is_finite()}
fn smooth(t:f32)->f32{let t=t.clamp(0.,1.);t*t*(3.-2.*t)}
fn dot(a:[f32;3],b:[f32;3])->f32{a[0]*b[0]+a[1]*b[1]+a[2]*b[2]}
fn exposure(y:f32)->f32{if y<=0.{f32::NEG_INFINITY}else{y.log2()-0.18f32.log2()}}
fn mix(a:[f32;3],b:[f32;3],w:f32)->[f32;3]{if w==0.||a==b{a}else if w==1.{b}else{std::array::from_fn(|i|a[i]*(1.-w)+b[i]*w)}}
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(tag="kind",rename_all="snake_case",deny_unknown_fields)]
pub enum Influence {
    All,
    /// Smooth plateau with separate left/right transitions, stops relative to 18% gray.
    Window{low:f32,high:f32,feather:f32},
    Shadows{end:f32,feather:f32},
    Highlights{start:f32,feather:f32},
}
impl Influence{
    fn valid(self)->bool{match self{Self::All=>true,Self::Window{low,high,feather}=>finite(low)&&finite(high)&&low<=high&&finite(feather)&&feather>0.&&finite(low-feather)&&finite(high+feather),Self::Shadows{end,feather}|Self::Highlights{start:end,feather}=>finite(end)&&finite(feather)&&feather>0.&&finite(end-feather)&&finite(end+feather)}}
    pub fn weight(self,ev:f32)->f32{match self{Self::All=>1.,Self::Window{low,high,feather}=>smooth((ev-low+feather)/feather)*smooth((high+feather-ev)/feather),Self::Shadows{end,feather}=>1.-smooth((ev-end+feather)/feather),Self::Highlights{start,feather}=>smooth((ev-start)/feather)}}
}
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Adaptation{Bradford,Cat16}
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(tag="kind",rename_all="snake_case",deny_unknown_fields)]
pub enum WhitePoint{D65,Xy{x:f64,y:f64},Temperature{kelvin:f64,tint_duv:f64}}
fn locus(t:f64)->[f64;2]{
    let x=if t<=4000.{-0.2661239e9/t.powi(3)-0.2343580e6/t.powi(2)+0.8776956e3/t+0.179910}else{-3.0258469e9/t.powi(3)+2.1070379e6/t.powi(2)+0.2226347e3/t+0.240390};
    let y=if t<=2222.{-1.1063814*x.powi(3)-1.34811020*x*x+2.18555832*x-0.20219683}else if t<=4000.{-0.9549476*x.powi(3)-1.37418593*x*x+2.09137015*x-0.16748867}else{3.0817580*x.powi(3)-5.87338670*x*x+3.75112997*x-0.37001483};
    [x,y]
}
fn uv([x,y]:[f64;2])->[f64;2]{let d=-2.*x+12.*y+3.;[4.*x/d,6.*y/d]}
impl WhitePoint{
    pub fn xy(self)->Result<[f64;2]>{
        let p=match self{Self::D65=>D65,Self::Xy{x,y}=>[x,y],Self::Temperature{kelvin:t,tint_duv:d}=>{
            if !(1667.0..=25000.).contains(&t)||!(-0.05..=0.05).contains(&d){return Err("Temperature/tint outside approximation domain".into())}
            let [u,v]=uv(locus(t));let a=uv(locus((t-1.).max(1667.)));let b=uv(locus((t+1.).min(25000.)));
            let du=b[0]-a[0];let dv=b[1]-a[1];let n=du.hypot(dv);
            if n==0.||!n.is_finite(){return Err("Invalid locus tangent".into())}
            // Positive tint moves toward increasing v along the locus normal.
            let s=if -du>=0.{1.}else{-1.};let u=u+s*dv/n*d;let v=v-s*du/n*d;
            let k=2.*u-8.*v+4.;[3.*u/k,2.*v/k]
        }};
        if p.iter().all(|v|v.is_finite()&&*v>0.)&&p[0]+p[1]<1.{Ok(p)}else{Err("Invalid white chromaticity".into())}
    }
}
fn xyz([x,y]:[f64;2])->[f64;3]{[x/y,1.,(1.-x-y)/y]}
pub fn adaptation_matrix(gamut:Gamut,source:WhitePoint,target:WhitePoint,method:Adaptation)->Result<Mat3>{
    let a=source.xy()?;let b=target.xy()?;if a==b{return Ok(IDENTITY)}
    let m=match method{Adaptation::Bradford=>[[0.8951,0.2664,-0.1614],[-0.7502,1.7135,0.0367],[0.0389,-0.0685,1.0296]],Adaptation::Cat16=>[[0.401288,0.650173,-0.051461],[-0.250268,1.204414,0.045854],[-0.002079,0.048952,0.953127]]};
    let a=mul_vec(&m,xyz(a));let b=mul_vec(&m,xyz(b));
    if a.iter().chain(&b).any(|v|!v.is_finite()||*v<=1e-9){return Err("Invalid adaptation cone response".into())}
    let d=[[b[0]/a[0],0.,0.],[0.,b[1]/a[1],0.],[0.,0.,b[2]/a[2]]];
    let g=gamut.to_xyz();let result=mul(&inverse(&g),&mul(&inverse(&m),&mul(&d,&mul(&m,&g))));
    if result.iter().flatten().all(|v|v.is_finite()&&(*v as f32).is_finite()){Ok(result)}else{Err("Adaptation overflow".into())}
}
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(rename_all="snake_case")]
pub enum Axis{Channels,Luminance}
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
#[serde(tag="kind",rename_all="snake_case",deny_unknown_fields)]
pub enum Primary{
    Lggo{lift:[f32;3],gamma:[f32;3],gain:[f32;3],offset:[f32;3],coordinates:GradeCoordinates},
    WhiteBalance{source:WhitePoint,target:WhitePoint,method:Adaptation},
    Contrast{pivot:f32,slope:f32,toe:f32,shoulder:f32,axis:Axis},
    Exposure{ev:f32},
    Wheel{ev:f32,tint:[f32;3]},
    PerceptualSaturation{factor:f32},
    ColorBoost{amount:f32,threshold:f32},
    SoftClip{low:f32,high:f32,knee:f32,axis:Axis},
}
#[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control{pub influence:Influence,pub strength:f32,pub operations:Vec<Primary>}
#[derive(Clone,Debug,PartialEq,Default,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrimaryStack{pub controls:Vec<Control>}
enum Kernel{Op(Primary),Adapt([[f32;3];3])}
struct PreparedControl{influence:Influence,strength:f32,ops:Vec<Kernel>}
pub struct PreparedPrimaries{gamut:Gamut,luma:[f32;3],to709:[[f32;3];3],from709:[[f32;3];3],controls:Vec<PreparedControl>}
fn nonnegative(v:f32)->bool{finite(v)&&v>=0.}
fn positive(v:f32)->bool{finite(v)&&v>0.}
impl Primary{
    fn prepare(&self,gamut:Gamut)->Result<Kernel>{
        let valid=match self{
            Self::Lggo{lift,gamma,gain,offset,..}=>lift.iter().chain(offset).all(|v|finite(*v))&&gamma.iter().all(|v|positive(*v))&&gain.iter().all(|v|nonnegative(*v)),
            Self::WhiteBalance{source,target,method}=>return Ok(Kernel::Adapt(to_f32(&adaptation_matrix(gamut,*source,*target,*method)?))),
            Self::Contrast{pivot,slope,toe,shoulder,..}=>finite(*pivot)&&positive(*slope)&&nonnegative(*toe)&&nonnegative(*shoulder),
            Self::Exposure{ev}|Self::Wheel{ev,..}=>finite(*ev)&&positive(2f32.powf(*ev))&&match self{Self::Wheel{tint,..}=>tint.iter().all(|v|finite(*v)),_=>true},
            Self::PerceptualSaturation{factor}=>nonnegative(*factor),
            Self::ColorBoost{amount,threshold}=>nonnegative(*amount)&&positive(*threshold),
            Self::SoftClip{low,high,knee,..}=>finite(*low)&&finite(*high)&&low<high&&nonnegative(*knee),
        };
        if valid{Ok(Kernel::Op(self.clone()))}else{Err("Invalid primary parameters".into())}
    }
}
impl PrimaryStack{
    pub fn prepare(&self,gamut:Gamut)->Result<PreparedPrimaries>{
        if self.controls.len()>64{return Err("Primary control budget".into())}
        let mut controls=Vec::new();
        for c in &self.controls{
            if !c.influence.valid()||!(0.0..=1.).contains(&c.strength)||c.operations.is_empty()||c.operations.len()>16{return Err("Invalid primary control".into())}
            controls.push(PreparedControl{influence:c.influence,strength:c.strength,ops:c.operations.iter().map(|o|o.prepare(gamut)).collect::<Result<Vec<_>>>()?});
        }
        Ok(PreparedPrimaries{gamut,luma:gamut.luma().map(|v|v as f32),to709:to_f32(&gamut_matrix(gamut,Gamut::Bt709)),from709:to_f32(&gamut_matrix(Gamut::Bt709,gamut)),controls})
    }
}
// C1 at pivot, slope stays positive for finite distance; no hard boundary.
fn contrast(x:f32,p:f32,s:f32,t:f32,h:f32)->f32{
    let d=(x as f64-p as f64)*s as f64;let k=(if d<0.{t}else{h}) as f64;
    (p as f64+d/(1.+k*d.abs())) as f32
}
// C1 at threshold, asymptotic beyond it. knee=0 is exact identity.
fn soft(x:f32,low:f32,high:f32,k:f32)->f32{
    if k==0.{return x}
    let (p,d)=if x<low{(low,x as f64-low as f64)}else if x>high{(high,x as f64-high as f64)}else{return x};
    (p as f64+d/(1.+k as f64*d.abs())) as f32
}
fn axis(x:[f32;3],l:[f32;3],a:Axis,f:impl Fn(f32)->f32)->[f32;3]{
    match a{Axis::Channels=>x.map(f),Axis::Luminance=>{let y=dot(x,l);let d=f(y)-y;x.map(|v|v+d)}}
}
// Oklab uses linear Rec.709/sRGB D65 coordinates; signed cube roots extend
// the algebra, not a claim of perceptual validity for extreme HDR values.
fn lab([r,g,b]:[f32;3])->[f32;3]{
    let l=(0.41222147*r+0.53633255*g+0.051445995*b).cbrt();
    let m=(0.2119035*r+0.6806995*g+0.10739696*b).cbrt();
    let s=(0.08830246*r+0.28171885*g+0.6299787*b).cbrt();
    [0.21045426*l+0.7936178*m-0.004072047*s,1.9779985*l-2.4285922*m+0.4505937*s,0.025904037*l+0.78277177*m-0.80867577*s]
}
fn rgb([l,a,b]:[f32;3])->[f32;3]{
    let u=(l+0.39633778*a+0.21580376*b).powi(3);let v=(l-0.105561346*a-0.06385417*b).powi(3);let w=(l-0.08948418*a-1.2914855*b).powi(3);
    [4.0767417*u-3.3077116*v+0.23096994*w,-1.268438*u+2.6097574*v-0.3413194*w,-0.0041960863*u-0.7034186*v+1.7076147*w]
}
impl PreparedPrimaries{
    pub fn apply(&self,p:ScenePixel)->Result<ScenePixel>{
        if p.gamut()!=self.gamut{return Err("Primary gamut mismatch".into())}
        let mut x=p.rgb();
        for c in &self.controls{
            let w=if c.influence==Influence::All{c.strength}else{let y=dot(x,self.luma);if !finite(y){return Err("Primary luminance overflow".into())}c.strength*c.influence.weight(exposure(y))};
            if w==0.{continue}
            let mut y=x;
            for op in &c.ops{
                y=self.apply_op(y,op);
                if !y.iter().all(|v|finite(*v)){return Err("Nonfinite primary result".into())}
            }
            x=mix(x,y,w);
        }
        ScenePixel::new(x,p.alpha(),p.gamut())
    }
    fn chroma(&self,x:[f32;3],factor:impl Fn(f32)->f32)->[f32;3]{
        if x[0]==x[1]&&x[1]==x[2]{return x}
        let [l,a,b]=lab(apply3(&self.to709,x));
        let k=factor(a.hypot(b)/l.abs().max(1e-6));
        apply3(&self.from709,rgb([l,a*k,b*k]))
    }
    fn apply_op(&self,x:[f32;3],op:&Kernel)->[f32;3]{
        let p=match op{Kernel::Adapt(m)=>return if *m==to_f32(&IDENTITY){x}else{apply3(m,x)},Kernel::Op(p)=>p};
        match p{
            Primary::Lggo{lift,gamma,gain,offset,coordinates}=>{
                if *lift==[0.;3]&&*gamma==[1.;3]&&*gain==[1.;3]&&*offset==[0.;3]{return x}
                let q=coordinates.encode(x);
                let y=std::array::from_fn(|i|{
                    let v=q[i];let t=v+lift[i]*(1.-smooth(v));
                    t.signum()*t.abs().powf(1./gamma[i])*gain[i]+offset[i]
                });coordinates.decode(y)
            },
            Primary::WhiteBalance{..}=>x, // prepared into Adapt above
            Primary::Contrast{pivot,slope,toe,shoulder,axis:a}=>if *slope==1.&&*toe==0.&&*shoulder==0.{x}else{axis(x,self.luma,*a,|v|contrast(v,*pivot,*slope,*toe,*shoulder))},
            Primary::Exposure{ev}=>x.map(|v|v*2f32.powf(*ev)),
            Primary::Wheel{ev,tint}=>{if *ev==0.&&*tint==[0.;3]{return x}let k=2f32.powf(*ev);let n=dot(*tint,self.luma);std::array::from_fn(|i|x[i]*k+tint[i]-n)},
            Primary::PerceptualSaturation{factor}=>if *factor==1.{x}else{self.chroma(x,|_|*factor)},
            Primary::ColorBoost{amount,threshold}=>if *amount==0.{x}else{self.chroma(x,|c|1.+amount*(1.-smooth(c/threshold)))},
            Primary::SoftClip{low,high,knee,axis:a}=>if *knee==0.{x}else{axis(x,self.luma,*a,|v|soft(v,*low,*high,*knee))},
        }
    }
}
/// Local detail uses a supplied alpha-aware neighborhood base, independent
/// of the spatial backend. An additive neutral-axis delta retains RGB
/// differences; it does not guarantee perceptual hue invariance.
#[derive(Clone,Copy,Debug,PartialEq,Serialize,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TonalDetail{pub amount:f32,pub influence:Influence,pub scale:f32}
impl TonalDetail{
    pub fn apply(self,p:ScenePixel,base_luma:f32)->Result<ScenePixel>{
        if !finite(self.amount)||!positive(self.scale)||!finite(base_luma)||!self.influence.valid(){return Err("Invalid tonal detail".into())}
        if self.amount==0.||p.alpha()==0.{return Ok(p)}
        let l=p.gamut().luma().map(|v|v as f32);self.apply_prepared(p,base_luma,l)
    }
    fn apply_prepared(self,p:ScenePixel,base_luma:f32,l:[f32;3])->Result<ScenePixel>{
        if self.amount==0.||p.alpha()==0.{return Ok(p)}
        let y=dot(p.rgb(),l);if !finite(y)||!finite(base_luma){return Err("Detail luminance overflow".into())}let w=self.influence.weight(exposure(y));
        if w==0.||y==base_luma{return Ok(p)}
        let k=self.scale as f64;let a=(y as f64/k).asinh();let b=(base_luma as f64/k).asinh();
        let target=(k*(a+self.amount as f64*w as f64*(a-b)).sinh()) as f32;
        ScenePixel::new(p.rgb().map(|v|v+(target-y)),p.alpha(),p.gamut())
    }
    /// Bounded reference box neighborhood; integral image, O(W*H), alpha-weighted.
    /// Call on straight scene pixels. No mutation on error. Not an edge-aware filter.
    pub fn frame(self,pixels:&[ScenePixel],width:usize,height:usize,radius:usize)->Result<Vec<ScenePixel>>{
        if width==0||height==0||width>7680||height>4320||width.checked_mul(height)!=Some(pixels.len())||!(1..=128).contains(&radius){return Err("Invalid detail geometry".into())}
        let g=pixels[0].gamut();if pixels.iter().any(|p|p.gamut()!=g){return Err("Mixed detail gamut".into())}
        if !finite(self.amount)||!positive(self.scale)||!self.influence.valid(){return Err("Invalid tonal detail".into())}
        if self.amount==0.{return Ok(pixels.to_vec())}
        let stride=width+1;let n=stride*(height+1);let mut sum=Vec::new();sum.try_reserve_exact(n).map_err(|_|"Detail allocation")?;sum.resize(n,[0f64;2]);
        let l=g.luma().map(|v|v as f32);
        for y in 0..height{let mut row=[0.;2];for x in 0..width{let p=pixels[y*width+x];let a=p.alpha() as f64;let lum=dot(p.rgb(),l);if !finite(lum){return Err("Detail luminance overflow".into())}row[0]+=lum as f64*a;row[1]+=a;let i=(y+1)*stride+x+1;sum[i]=[row[0]+sum[i-stride][0],row[1]+sum[i-stride][1]];}}
        let mut out=Vec::new();out.try_reserve_exact(pixels.len()).map_err(|_|"Detail allocation")?;
        for y in 0..height{for x in 0..width{let x0=x.saturating_sub(radius);let y0=y.saturating_sub(radius);let x1=(x+radius+1).min(width);let y1=(y+radius+1).min(height);
            let s:[f64;2]=std::array::from_fn(|i|sum[y1*stride+x1][i]-sum[y0*stride+x1][i]-sum[y1*stride+x0][i]+sum[y0*stride+x0][i]);
            let p=pixels[y*width+x];out.push(if s[1]<=0.{p}else{self.apply_prepared(p,(s[0]/s[1]) as f32,l)?});
        }}Ok(out)
    }
}
#[cfg(test)]
#[path="primary_tests.rs"]
mod tests;
