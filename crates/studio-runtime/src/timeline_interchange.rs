//! Narrow FCP7 XML cut-only export; refuse unsupported semantics.
use super::*;
use douno_core::project_v2::{Role,Source};
use filmcraft_xml::XmlWriter;
fn rate(w:&mut XmlWriter){w.open("rate",&[]);w.text("timebase",30);w.text("ntsc","FALSE");w.close();}
fn uri(path:&Path)->Result<String>{let raw=path.to_str().ok_or("Non-Unicode media path")?.replace('\\',"/");let raw=raw.strip_prefix("//?/").unwrap_or(&raw);if raw.starts_with("//"){return Err(err("Network media paths not supported"))}let mut out=if raw.starts_with('/'){"file://localhost".to_string()}else{"file://localhost/".to_string()};for b in raw.bytes(){if b.is_ascii_alphanumeric()||b"-._~/:".contains(&b){out.push(b as char)}else{use std::fmt::Write;write!(&mut out,"%{b:02X}")?;}}Ok(out)}
pub fn export(j:&Path,out:&Path)->Result<Value>{
 let(doc,original,status)=commands::render_snapshot(j)?;let seq=&doc.sequence;seq.validate()?;
 if seq.profile.fps!=douno_core::Rational::FPS_30||original.look!="neutral"||original.fit!="contain"||!doc.effects.is_empty()||seq.tracks.iter().any(|t|t.role!=Role::Video&&!t.items.is_empty())||seq.tracks.iter().flat_map(|t|&t.items).any(|i|i.linked_group.is_some()||i.locked||!i.effects.is_empty()){return Err(err("FCP7 cut-only export: video tracks, neutral look, no effects/links/audio/titles/locks; no silent loss"))}
 let mut w=XmlWriter::new(Some("xmeml"));w.open("xmeml",&[("version","4")]);w.open("sequence",&[("id","sequence-1")]);w.text("name",&seq.id);w.text("duration",seq.frames);rate(&mut w);w.open("media",&[]);w.open("video",&[]);w.open("format",&[]);w.open("samplecharacteristics",&[]);rate(&mut w);w.text("width",seq.profile.width);w.text("height",seq.profile.height);w.text("anamorphic","FALSE");w.text("pixelaspectratio","square");w.text("fielddominance","none");w.close();w.close();let mut n=0;
 for t in seq.tracks.iter().filter(|t|t.role==Role::Video){w.open("track",&[]);for i in &t.items{let Source::Media(id)=&i.source else{return Err(err("Non-media clip"))};let s=original.shots.iter().find(|s|s.sha256==*id).ok_or("Unknown asset")?;
 if i.source_range.start.ticks%1600!=0||i.source_range.end_exclusive.ticks%1600!=0{return Err(err("Non-frame-aligned source"))}
 n+=1;let xid=format!("clipitem-{n}");let fid=format!("file-{n}");let path=Path::new(&s.path);let name=path.file_name().and_then(|v|v.to_str()).ok_or("Missing media name")?;
 w.open("clipitem",&[("id",&xid)]);w.text("name",name);w.text("duration",s.available);rate(&mut w);w.text("start",i.timeline.start.ticks);w.text("end",i.timeline.end_exclusive.ticks);w.text("in",i.source_range.start.ticks/1600);w.text("out",i.source_range.end_exclusive.ticks/1600);w.open("file",&[("id",&fid)]);w.text("name",name);w.text("pathurl",uri(path)?);rate(&mut w);w.text("duration",s.available);w.open("media",&[]);w.empty("video",&[]);w.close();w.close();w.close();}w.text("enabled","TRUE");w.text("locked","FALSE");w.close();}
 w.close();w.close();w.close();w.close();let xml=w.finish();
 if fingerprint(&original)?!=doc.dependencies_sha256{return Err(err("Source dependency changed"))}let now=commands::status(j)?;if now.revision!=status.revision||now.document_sha256!=status.document_sha256{return Err(err("Stale interchange revision"))}
 let tmp=Temp::new(parent(out))?;let p=tmp.0.join("sequence.xml");fs::write(&p,xml.as_bytes())?;fs::hard_link(p,out)?;
 Ok(json!({"revision":status.revision,"document_sha256":status.document_sha256,"clips":n,"frames":seq.frames,"sha256":hash(out)?,"scope":"FCP7 XML structural cut-only export; external editor import not certified"}))
}
