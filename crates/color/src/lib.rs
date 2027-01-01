//! Linear RGB reference math. Not yet wired into export; no color space conversion.
use serde::{Serialize,Deserialize};
#[derive(Debug,Clone,Copy,PartialEq,Serialize,Deserialize)]
pub struct Grade {pub exposure_ev:f32,pub balance:[f32;3],pub contrast:f32,pub pivot:f32,pub saturation:f32}
impl Default for Grade {fn default()->Self{Self{exposure_ev:0.,balance:[1.;3],contrast:1.,pivot:0.18,saturation:1.}}}
impl Grade {
 pub fn apply(&self,rgb:[f32;3])->[f32;3]{let mut x=rgb;for (i,v) in x.iter_mut().enumerate(){*v=((*v*2f32.powf(self.exposure_ev)*self.balance[i])-self.pivot)*self.contrast+self.pivot;}let y=0.2126*x[0]+0.7152*x[1]+0.0722*x[2];x.map(|v|y+(v-y)*self.saturation)}
}
/// Fit independent bounded gains using linear-light per-channel medians.
/// Not perceptual matching; black/invalid inputs decline the operation.
pub fn reference_gain(source:[f32;3],target:[f32;3])->Option<[f32;3]>{let mut g=[1.;3];for i in 0..3{if !source[i].is_finite()||!target[i].is_finite()||source[i]<=0.001||target[i]<=0.001{return None}g[i]=(target[i]/source[i]).clamp(0.5,2.);}Some(g)}
#[cfg(test)]mod tests{use super::*;#[test]fn identity(){let x=[0.12,0.3,1.4];let y=Grade::default().apply(x);for i in 0..3{assert!((x[i]-y[i]).abs()<1e-6);}}#[test]fn exposure(){let g=Grade{exposure_ev:1.,..Grade::default()};assert!((g.apply([0.18;3])[0]-0.36).abs()<1e-6);}#[test]fn matching(){assert_eq!(reference_gain([0.2;3],[0.4;3]),Some([2.;3]));assert_eq!(reference_gain([0.;3],[0.4;3]),None);}}

/// SDR preview transform. Input RGB is full range, already matrix-converted from YCbCr.
/// Grade operates in linear Rec.709 primaries; output uses the sRGB display transfer.
#[derive(Debug,Clone,Copy,Serialize,Deserialize,PartialEq)]#[serde(rename_all="snake_case")]
pub enum Transfer { Bt709, Srgb, Linear }
impl Transfer {pub fn decode(self,v:f32)->f32{match self{Self::Bt709=>if v<0.081{v/4.5}else{((v+0.099)/1.099).powf(1./0.45)},Self::Srgb=>if v<=0.04045{v/12.92}else{((v+0.055)/1.055).powf(2.4)},Self::Linear=>v}}}
fn srgb(v:f32)->f32{let v=v.clamp(0.,1.);if v<=0.0031308{12.92*v}else{1.055*v.powf(1./2.4)-0.055}}
/// Identidad 3x3: matriz por defecto del grade (JSON histórico sin
/// el campo deserializa a identidad, nunca a otra cosa).
pub fn matriz_identidad()->[[f32;3];3]{[[1.,0.,0.],[0.,1.,0.],[0.,0.,1.]]}
/// Aplica una matriz 3x3 a RGB lineal (balance de blancos Bradford
/// de `ciencia::matriz_balance_temperatura` y afines).
pub fn aplicar_matriz(m:&[[f32;3];3],x:[f32;3])->[f32;3]{[0,1,2].map(|i|m[i][0]*x[0]+m[i][1]*x[1]+m[i][2]*x[2])}
#[derive(Debug,Clone,Serialize,Deserialize)]pub struct PreviewGrade{pub input:Transfer,pub grade:Grade,pub lift:[f32;3],pub gamma:[f32;3],pub gain:[f32;3],pub curve:Vec<[f32;2]>,
/// Matriz lineal previa al grade (balance temperatura/tint Bradford
/// consumido de params); identidad = sin balance, byte a byte histórico.
#[serde(default="matriz_identidad")]pub matriz:[[f32;3];3]}
impl Default for PreviewGrade{fn default()->Self{Self{input:Transfer::Bt709,grade:Grade::default(),lift:[0.;3],gamma:[1.;3],gain:[1.;3],curve:vec![[0.,0.],[1.,1.]],matriz:matriz_identidad()}}}
impl PreviewGrade{pub fn validate(&self)->bool{let g=&self.grade;g.exposure_ev.is_finite()&&g.exposure_ev.abs()<=10.&&g.contrast.is_finite()&&(0.0..=4.0).contains(&g.contrast)&&g.pivot.is_finite()&&(0.0..=1.0).contains(&g.pivot)&&g.saturation.is_finite()&&(0.0..=4.0).contains(&g.saturation)&&g.balance.iter().chain(self.gain.iter()).all(|v|v.is_finite()&&(0.0..=8.0).contains(v))&&self.lift.iter().all(|v|v.is_finite()&&v.abs()<=1.)&&self.gamma.iter().all(|v|v.is_finite()&&(0.1..=10.).contains(v))&&self.curve.len()>=2&&self.curve.len()<=64&&self.curve.first().is_some_and(|p|p[0]==0.)&&self.curve.last().is_some_and(|p|p[0]==1.)&&self.curve.iter().flatten().all(|v|v.is_finite()&&(0.0..=1.0).contains(v))&&self.curve.windows(2).all(|p|p[0][0]<p[1][0])&&self.matriz.iter().flatten().all(|v|v.is_finite()&&v.abs()<=64.)}
 pub fn curve_at(&self,v:f32)->f32{let v=v.clamp(0.,1.);let i=self.curve.partition_point(|p|p[0]<v).clamp(1,self.curve.len()-1);let(a,b)=(self.curve[i-1],self.curve[i]);a[1]+(b[1]-a[1])*(v-a[0])/(b[0]-a[0])}
 pub fn apply_rgb8(&self,data:&mut [u8])->bool{if !self.validate()||!data.len().is_multiple_of(3){return false}let lut:Vec<f32>=(0..256).map(|v|self.input.decode(v as f32/255.)).collect();for p in data.chunks_exact_mut(3){let mut x=self.grade.apply(aplicar_matriz(&self.matriz,[lut[p[0]as usize],lut[p[1]as usize],lut[p[2]as usize]]));for i in 0..3{x[i]=(x[i]+self.lift[i]).max(0.).powf(1./self.gamma[i])*self.gain[i];p[i]=(srgb(self.curve_at(x[i]))*255.).round()as u8;}}true}}
#[derive(Serialize)]pub struct Scopes{pub hist_rgb:Vec<Vec<u64>>,pub waveform:Vec<Vec<u64>>,pub vectorscope:Vec<Vec<u64>>,pub pixels:u64,pub clipped:u64}
pub fn scopes(data:&[u8],width:usize)->Option<Scopes>{if width==0||!data.len().is_multiple_of(3)||!(data.len() / 3).is_multiple_of(width){return None}let mut s=Scopes{hist_rgb:vec![vec![0;256];3],waveform:vec![vec![0;64];64],vectorscope:vec![vec![0;64];64],pixels:0,clipped:0};for(i,p)in data.chunks_exact(3).enumerate(){for (c,&v) in p.iter().enumerate(){s.hist_rgb[c][v as usize]+=1}let(r,g,b)=(p[0]as f32/255.,p[1]as f32/255.,p[2]as f32/255.);let y=0.2126*r+0.7152*g+0.0722*b;let x=(i%width)*64/width;s.waveform[x][(y*63.).round()as usize]+=1;let u=((b-y)/1.8556+0.5).clamp(0.,1.);let v=((r-y)/1.5748+0.5).clamp(0.,1.);s.vectorscope[(u*63.).round()as usize][(v*63.).round()as usize]+=1;s.pixels+=1;if p.iter().any(|&v|v==0||v==255){s.clipped+=1}}Some(s)}
#[cfg(test)]mod display_tests{use super::*;#[test]fn srgb_identity(){let g=PreviewGrade{input:Transfer::Srgb,..Default::default()};let mut p=vec![0,128,255,40,90,160];let original=p.clone();assert!(g.apply_rgb8(&mut p));assert_eq!(p,original);let s=scopes(&p,2).unwrap();assert_eq!(s.pixels,2);assert_eq!(s.hist_rgb[0][40],1);}}

pub mod advanced;
pub mod signal;

pub mod filmcraft_signal;

/// Full upstream color science engine, namespaced to retain EdiT's existing API.
pub mod craft_full;
pub mod craft_bridge;

pub mod authority;

/// FP16 real (binary16, 8 B/px RGBA) y su gate de error.
pub mod half;
/// ACES verdadero AP0/AP1 con RRT/ODT; Narkowicz nombrada como tal.
pub mod aces;

/// Ciencia de color: álgebra f64, Bradford, Lab, ΔE2000, PQ/HLG y OCIO (subconjunto declarado).
pub mod ciencia;

/// Validación evolutiva ACES/OCIO: ΔE2000 por etapa, presupuesto con
/// abstención nombrada y equivalencia preview/export medida.
pub mod validacion_evolucion;

/// Scopes profesionales medidos (waveform/parade/vectorscope/histograma
/// sobre señal f32 con rango IRE, objetivos de barras y estadísticas).
pub mod scopes_pro;

/// Reducción de ruido temporal adaptativa + bilateral espacial en luz
/// lineal, con medición PSNR/σ (Immerkäer).
pub mod reduccion_ruido;

/// Trim HDR Rec.2020 (cd/m²) → SDR Rec.709 con informe medido
/// (MaxCLL/MaxFALL/p99, gamut, ΔE2000 vs recorte).
pub mod hdr_sdr;
