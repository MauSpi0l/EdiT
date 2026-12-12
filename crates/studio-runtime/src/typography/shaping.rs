//! Single-line OpenType layout. Visual order and clusters remain separate from outline geometry.
use super::*;
use unicode_bidi::BidiInfo;
use unicode_script::{Script,UnicodeScript};
use rustybuzz::{Direction,UnicodeBuffer,Feature};
#[derive(Clone,Debug,Serialize)]pub struct Glyph{pub id:u16,pub cluster:usize,pub x:i64,pub y:i64,pub advance:i32,pub rtl:bool}
#[derive(Clone,Debug,Serialize)]pub struct Layout{pub units_per_em:u16,pub advance:i64,pub glyphs:Vec<Glyph>}
fn segments(text:&str,range:std::ops::Range<usize>)->Vec<std::ops::Range<usize>>{
 let mut out=vec![];let mut start=range.start;let mut previous=None;
 for (off,ch) in text[range.clone()].char_indices(){let s=ch.script();if matches!(s,Script::Common|Script::Inherited|Script::Unknown){continue}let at=range.start+off;
 if previous.is_some_and(|p|p!=s){out.push(start..at);start=at;}previous=Some(s);}
 if start<range.end{out.push(start..range.end)}out
}
pub fn layout(bytes:&[u8],text:&str,features:&[Feature])->Result<Layout>{layout_styled(bytes,text,features,&super::kinetic::Style::default())}
pub fn layout_styled(bytes:&[u8],text:&str,features:&[Feature],style:&super::kinetic::Style)->Result<Layout>{
 if bytes.is_empty()||bytes.len() as u64>32*MIB||text.trim().is_empty()||text.chars().count()>80||text.chars().any(char::is_control){return Err(err("Single-line title/font budget"))}
 let mut metrics=ttf_parser::Face::parse(bytes,0).map_err(|_|err("Unsupported font"))?;super::kinetic::configure(&mut metrics,style)?;let mut face=rustybuzz::Face::from_face(metrics.clone());let variations:Vec<_>=style.axes.iter().map(|a|rustybuzz::Variation{tag:ttf_parser::Tag::from_bytes(a.tag.as_bytes().try_into().expect("validated four-byte tag")),value:a.milli as f32/1000.}).collect();face.set_variations(&variations);
 let mut active=features.to_vec();for tag in &style.features{if !super::kinetic::FEATURES.contains(&tag.as_str()){return Err(err("Unsupported OpenType feature"))}active.push(format!("{tag}=1").parse::<Feature>().map_err(|_|err("Invalid OpenType feature"))?);}let language=if style.language.is_empty(){None}else{Some(style.language.parse::<rustybuzz::Language>().map_err(|_|err("Invalid shaping language"))?)};let bidi=BidiInfo::new(text,None);if bidi.paragraphs.len()!=1{return Err(err("One paragraph required"))}let para=&bidi.paragraphs[0];let(levels,runs)=bidi.visual_runs(para,para.range.clone());
 let mut glyphs=vec![];let mut pen=0i64;
 for run in runs{if run.is_empty(){continue}let rtl=levels[run.start].is_rtl();let mut items=segments(text,run);if rtl{items.reverse();}
 for item in items{let mut buf=UnicodeBuffer::new();buf.push_str(&text[item.clone()]);buf.set_direction(if rtl{Direction::RightToLeft}else{Direction::LeftToRight});if let Some(lang)=&language{buf.set_language(lang.clone());}buf.guess_segment_properties();
 let shaped=rustybuzz::shape(&face,&active,buf);let mut py=0i64;
 for(info,pos)in shaped.glyph_infos().iter().zip(shaped.glyph_positions()){
 let id=u16::try_from(info.glyph_id)?;let cluster=item.start+info.cluster as usize;
 if id==0||cluster>=item.end||!text.is_char_boundary(cluster)||glyphs.len()>=240{return Err(err("Missing glyph or invalid shaped cluster; choose a compatible font"))}
 glyphs.push(Glyph{id,cluster,x:pen+i64::from(pos.x_offset),y:py+i64::from(pos.y_offset),advance:pos.x_advance,rtl});
 pen+=i64::from(pos.x_advance);py+=i64::from(pos.y_advance);
 }
 if py!=0{return Err(err("Vertical writing is not admitted by horizontal title layout"))}
 }}
 if glyphs.is_empty()||pen<=0||pen>i64::from(metrics.units_per_em())*320{return Err(err("Invalid shaped title extent"))}
 Ok(Layout{units_per_em:metrics.units_per_em(),advance:pen,glyphs})
}
pub fn inspect(path:&Path,text:&str,features:&[Feature])->Result<Value>{inspect_styled(path,text,features,&super::kinetic::Style::default())}
pub fn inspect_styled(path:&Path,text:&str,features:&[Feature],style:&super::kinetic::Style)->Result<Value>{
 if fs::metadata(path)?.len()>32*MIB{return Err(err("Font exceeds 32 MiB"))}
 let bytes=fs::read(path)?;let l=layout_styled(&bytes,text,features,style)?;
 Ok(json!({"engine":"rustybuzz-0.20.1","font_sha256":format!("{:x}",Sha256::digest(&bytes)),"text":text,"layout":l,"axes":super::kinetic::axes(&bytes)?,"selected_axes":style.axes,"scope":"single-line horizontal OpenType shaping, one font, script and bidi runs, UTF-8 byte clusters"}))
}
#[cfg(test)]mod tests{use super::*;
 fn font_bytes()->Vec<u8>{let p=if cfg!(windows){PathBuf::from(std::env::var("WINDIR").unwrap_or_else(|_|"C:/Windows".into())).join("Fonts/segoeui.ttf")}else{PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf")};fs::read(p).expect("CI must provide test font")}
 #[test]fn real_font_layout_contract(){let b=font_bytes();let a=layout(&b,"AV office", &[]).unwrap();let z=layout(&b,"AV office",&["kern=0".parse().unwrap(),"liga=0".parse().unwrap()]).unwrap();assert!(a.advance<=z.advance);assert!(a.glyphs.len()<=z.glyphs.len());if !cfg!(windows){assert!(a.advance<z.advance);assert!(a.glyphs.len()<z.glyphs.len());}let c=layout(&b,"A\u{0301}",&[]).unwrap();assert!(c.glyphs.iter().all(|g|g.cluster==0));let mixed=layout(&b,"ABC אבג 123",&[]).unwrap();assert!(mixed.glyphs.iter().any(|g|g.rtl));assert!(mixed.glyphs.iter().all(|g| "ABC אבג 123".is_char_boundary(g.cluster)));assert!(layout(&b,"\u{10ffff}",&[]).is_err());}
}
