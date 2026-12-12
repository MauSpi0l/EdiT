//! E18.1 manual source contour + anchored temporal estimates. No semantic detector claim.
use super::*;
use douno_linear_render::{raster_mask::{ContourMask,RasterMask},surface_tracking::Anchor,matte};
pub struct Draft{pub request:Option<commands::Request>,pub range_start:u64,pub source_sha256:String,pub source_start:i64,pub evidence_sha256:String,pub width:usize,pub height:usize,pub count:usize,pub item:String,pub revision:u64,pub digest:String,pub rgb:Vec<u8>,pub masks:Vec<RasterMask>,pub elapsed_ms:u128}
impl Draft{
 pub fn overlay(&self,at:usize,alpha_only:bool)->Result<Vec<u8>>{
 let a=self.masks.get(at).and_then(|m|m.decode()).ok_or("Missing mask frame")?;let n=self.width*self.height;let rgb=self.rgb.get(at*n*3..(at+1)*n*3).ok_or("Missing source frame")?;
 Ok(rgb.chunks_exact(3).zip(a).flat_map(|(p,a)|{let v=f32::from(a)/65535.;if alpha_only{[(v*255.).round()as u8;3]}else{[(f32::from(p[0])*(0.35+0.65*v))as u8,(f32::from(p[1])*(0.35+0.65*v)+65.*(1.-v)).min(255.)as u8,(f32::from(p[2])*(0.35+0.65*v))as u8]}}).collect())
 }
}
fn estimate(rgb:&[u8],w:usize,h:usize,at:usize,points:&[[u32;2]],soft:bool,r:&Runner)->Result<TemporalMask>{
 if !(16..=192).contains(&w)||!(16..=192).contains(&h)||!(3..=64).contains(&points.len())||rgb.len()%(w*h*3)!=0{return Err(err("Contorno o fuente inválidos"))}
 let n=w*h;let count=rgb.len()/(n*3);if !(1..=120).contains(&count)||at>=count{return Err(err("Selecciona una toma de hasta 120 cuadros"))}
 let contour=ContourMask{loops_ppm:vec![points.to_vec()]};let p=contour.prepare().ok_or("Contorno cruzado o inválido")?;
 let seed:Vec<u8>=(0..n).map(|i|u8::from(ContourMask::coverage(&p,[(i%w)as f32/w as f32+0.5/w as f32,(i/w)as f32/h as f32+0.5/h as f32],[w as f32,h as f32])>=0.5)).collect();
 let area=seed.iter().filter(|&&v|v==1).count();if area<32||area>=n-32{return Err(err("Delimita un sujeto con fondo visible"))}
 let grays:Vec<u8>=rgb.chunks_exact(3).map(|p|((54*u32::from(p[0])+183*u32::from(p[1])+19*u32::from(p[2])+128)>>8)as u8).collect();
 let anchor=if count>1{Some(Anchor::prepare_dense(&grays[at*n..(at+1)*n],&seed,w,h)?)}else{None};
 let mut frames=vec![];
 for i in 0..count{r.check()?;let binary=if i==at{seed.clone()}else{let (v,_)=anchor.as_ref().ok_or("missing anchor")?.propagate_adaptive(&grays[i*n..(i+1)*n],12)?;let m=v.mask.ok_or_else(||err(format!("Cuadro {i}: seguimiento incierto. Corrige el contorno o divide la toma.")))?;let a=m.iter().filter(|&&v|v==1).count();if v.points.len()<6||a<area/2||a>area*2||a>=n-16{return Err(err(format!("Cuadro {i}: evidencia espacial insuficiente")))}m};
 let alpha=if soft{let trimap:Vec<u8>=(0..n).map(|j|{let(x,y)=(j%w,j/w);let edge=(y.saturating_sub(1)..=(y+1).min(h-1)).any(|yy|(x.saturating_sub(1)..=(x+1).min(w-1)).any(|xx|binary[yy*w+xx]!=binary[j]));if edge{128}else{binary[j]*255}}).collect();let q=matte::Request{width:w,height:h,transfer:matte::Transfer::Bt709,rgb16:rgb[i*n*3..(i+1)*n*3].chunks_exact(3).map(|p|[u16::from(p[0])*257,u16::from(p[1])*257,u16::from(p[2])*257]).collect(),trimap};let a=matte::solve(&q).map_err(|e|err(format!("Cuadro {i}: borde no resuelto: {e}")))?;let(mut intersection,mut union)=(0usize,0usize);for (&x,&y)in a.alpha16.iter().zip(&binary){intersection+=usize::from(x>=32768&&y==1);union+=usize::from(x>=32768||y==1);}if union==0||100*intersection<95*union{return Err(err(format!("Cuadro {i}: refinamiento altera demasiado el contorno")))}a.alpha16}else{binary.iter().map(|&v|u16::from(v)*65535).collect()};
 frames.push(from_alpha16(w,h,&alpha).ok_or("Máscara excede presupuesto de almacenamiento")?);
 }
 let mask=TemporalMask{frames};if !mask.valid(){return Err(err("Máscara temporal excede almacenamiento: divide la toma"))}Ok(mask)
}
pub fn draft(j:&Path,seed:&guided::Seed,points:Vec<[u32;2]>,soft:bool,r:&Runner)->Result<Draft>{
 let v=commands::view(j)?;let item=v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|i|i.id==seed.item).ok_or("Unknown clip")?;
 draft_range(j,seed,points,soft,0,(item.timeline.end_exclusive.ticks-item.timeline.start.ticks).try_into()?,r)
}
pub fn draft_range(j:&Path,seed:&guided::Seed,points:Vec<[u32;2]>,soft:bool,first:u64,end:u64,r:&Runner)->Result<Draft>{
 let start=std::time::Instant::now();let v=commands::view(j)?;let item=v.document.sequence.tracks.iter().filter(|t|t.role==Role::Video).flat_map(|t|&t.items).find(|i|i.id==seed.item).ok_or("Unknown clip")?;
 let total:u64=(item.timeline.end_exclusive.ticks-item.timeline.start.ticks).try_into()?;let at=seed.frame as u64;
 if !(first..end).contains(&at)||end>total||v.status.revision!=seed.revision||v.status.document_sha256!=seed.digest{return Err(err("La selección debe incluir el cuadro marcado y pertenecer a la revisión actual"))}
 let(m,rgb)=collect_window(j,&seed.item,first,Some(end),r)?;let local=(at-first)as usize;
 if m.revision!=seed.revision||m.document_sha256!=seed.digest||(m.width,m.height)!=(seed.w,seed.h)||m.raster_sha256.get(local)!=Some(&format!("{:x}",Sha256::digest(&seed.rgb))){return Err(err("La revisión o la imagen de origen cambió"))}
 let mask=estimate(&rgb,m.width,m.height,local,&points,soft,r)?;
 let evidence=key(&(&m,first,end,seed.frame,&points,soft,&mask))?;let masks=mask.frames.clone();let count=masks.len();
 let op=commands::Edit::SetTemporalMask{id:m.item.clone(),source_sha256:m.source_sha256.clone(),source_start:m.source_start,track_id:1,association:"guided_roto".into(),evidence_sha256:evidence.clone(),mask};
 let request=commands::Request{expected_revision:m.revision,request_id:format!("roto:{}",key(&(m.revision,&op))?),change:commands::Action::Edit{ops:vec![op]}};
 editorial::reviewed_mask(request.clone(),&m.item,m.revision,15,2)?;let request=if first==0&&end==total{commands::preview(j,&request)?;Some(request)}else{None};r.check()?;
 Ok(Draft{request,range_start:first,source_sha256:m.source_sha256,source_start:m.source_start,evidence_sha256:evidence,width:m.width,height:m.height,count,item:m.item,revision:m.revision,digest:m.document_sha256,rgb,masks,elapsed_ms:start.elapsed().as_millis()})
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn translated_subject_and_loss(){let(w,h)=(96,80);let mut bytes=vec![0u8;w*h*3*3];let mut s=123u32;for y in 15..60{for x in 15..70{s=s.wrapping_mul(1664525).wrapping_add(1013904223);let v=(s>>24)as u8;for t in 0..3{let i=(t*w*h+(y+t)*w+x+2*t)*3;bytes[i..i+3].fill(v);}}}let pts=vec![[166667,200000],[718750,200000],[718750,737500],[166667,737500]];let r=Runner::default();let m=estimate(&bytes,w,h,0,&pts,false,&r).unwrap();let a=m.frames[0].decode().unwrap();let b=m.frames[2].decode().unwrap();assert_eq!(a.iter().filter(|&&v|v!=0).count(),b.iter().filter(|&&v|v!=0).count());let mut intersection=0;for y in 0..h-2{for x in 0..w-4{if a[y*w+x]!=0&&b[(y+2)*w+x+4]!=0{intersection+=1;}}}assert!(intersection*100>=a.iter().filter(|&&v|v!=0).count()*95);bytes[2*w*h*3..].fill(0);assert!(estimate(&bytes,w,h,0,&pts,false,&r).is_err());}
}

impl Draft{
 pub fn title_request(&self,j:&Path,title:&str,inside:bool)->Result<commands::Request>{
 let v=commands::view(j)?;if v.status.revision!=self.revision||v.status.document_sha256!=self.digest{return Err("La revisión cambió".into())}
 let op=commands::Edit::SetGraphicMatte{id:title.into(),reference_id:self.item.clone(),source_sha256:self.source_sha256.clone(),source_start:self.source_start,first:self.range_start,evidence_sha256:self.evidence_sha256.clone(),mask:TemporalMask{frames:self.masks.clone()},inside};
 let req=commands::Request{expected_revision:self.revision,request_id:format!("graphic-matte:{}",key(&(self.revision,&op))?),change:commands::Action::Edit{ops:vec![op]}};
 commands::preview(j,&req)?;Ok(req)
 }
}
