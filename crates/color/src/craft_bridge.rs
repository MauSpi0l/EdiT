//! Explicit full-color bridge. Does not mutate the legacy renderer or project schema.
use crate::craft_full::{ColorPipeline,ColorSpace,InputTransform,OutputTransform,Range,WorkingSpace,REFERENCE_WHITE_NITS};
/// Input samples are encoded RGB (not YUV); range and source space must be chosen explicitly.
/// Output is target-encoded RGB. Transform objects are prepared once, reused for a frame.
pub struct ColorBridge{input:InputTransform,output:OutputTransform,pipeline:ColorPipeline}
impl ColorBridge{
 pub fn new(src:ColorSpace,range:Range,pipeline:ColorPipeline,target:ColorSpace,peak:Option<f64>)->Option<Self>{
  if peak.is_some_and(|v|!v.is_finite()||!(1.0..=10_000.0).contains(&v)){return None}
  Some(Self{input:InputTransform::new(src,range,&pipeline,peak),output:OutputTransform::new(&pipeline,target),pipeline})
 }
 pub fn working_rgb(&self,encoded:[f32;3])->Option<[f32;3]>{
  if !encoded.iter().all(|v|v.is_finite()){return None}
  let v=self.input.convert(encoded);v.iter().all(|v|v.is_finite()).then_some(v)
 }
 pub fn output_rgb(&self,working:[f32;3])->Option<[f32;3]>{
  if !working.iter().all(|v|v.is_finite()){return None}
  let v=self.output.encode(working);v.iter().all(|v|v.is_finite()).then_some(v)
 }
 /// EdiT HDR renderer stores absolute Rec.2020 light in units of 10000 nits.
 /// Craft HDR working RGB uses Rec.2020 and 203 nits per unit. Reject SDR and wide-gamut override.
 pub fn to_edit_hdr(&self,working:[f32;3])->Option<[f32;3]>{
  if !matches!(self.pipeline.working,WorkingSpace::Rec2100Pq|WorkingSpace::Rec2100Hlg)||self.pipeline.wide_gamut||!working.iter().all(|v|v.is_finite()){return None}
  Some(working.map(|v|v*(REFERENCE_WHITE_NITS as f32/10_000.0)))
 }
 pub fn from_edit_hdr(&self,absolute:[f32;3])->Option<[f32;3]>{
  if !matches!(self.pipeline.working,WorkingSpace::Rec2100Pq|WorkingSpace::Rec2100Hlg)||self.pipeline.wide_gamut||!absolute.iter().all(|v|v.is_finite()){return None}
  Some(absolute.map(|v|v*(10_000.0/REFERENCE_WHITE_NITS as f32)))
 }
 /// Bounded in-place conversion of straight RGB only. Alpha is untouched by caller.
 pub fn convert_frame(&self,pixels:&mut [[f32;3]])->bool{
  if pixels.len()>7680*4320 || pixels.iter().flatten().any(|v|!v.is_finite()){return false}
  // Stage one frame so failures do not partially mutate the destination.
  let mut staged=Vec::new();if staged.try_reserve_exact(pixels.len()).is_err(){return false}
  for &p in pixels.iter(){let Some(v)=self.working_rgb(p).and_then(|w|self.output_rgb(w)) else{return false};staged.push(v);}
  pixels.copy_from_slice(&staged);true
 }
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn hdr_units(){let p=ColorPipeline{working:WorkingSpace::Rec2100Pq,..ColorPipeline::REC709};let b=ColorBridge::new(ColorSpace::Rec2100Pq,Range::Full,p,ColorSpace::Rec2100Pq,None).unwrap();let x=b.to_edit_hdr([1.;3]).unwrap();assert!((x[0]-0.0203).abs()<1e-6);assert!((b.from_edit_hdr(x).unwrap()[0]-1.).abs()<1e-6);}
 #[test]fn all_spaces_finite(){for src in ColorSpace::ALL{let b=ColorBridge::new(src,Range::Full,ColorPipeline::REC709,ColorSpace::Rec709,None).unwrap();let w=b.working_rgb([0.5;3]).unwrap();assert!(b.output_rgb(w).unwrap().iter().all(|v|v.is_finite()));}}
}
