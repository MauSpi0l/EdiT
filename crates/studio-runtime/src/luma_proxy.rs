//! Compressed, video-only editing proxy with exact CFR ordinal correspondence.
//! Original media remains authoritative; not used by final render or proof.
#![forbid(unsafe_code)]
use super::*;
#[derive(Debug,Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct Receipt{schema:u32,source_sha256:String,proxy_sha256:String,frames:u64,source_width:u32,source_height:u32,proxy_width:u32,proxy_height:u32,side:u32,range:String,ffmpeg_sha256:String,codec:String}
fn source_limit(p:&Path)->Result<()>{if !regular(p)||!(1..=16*1024*MIB).contains(&fs::metadata(p)?.len()){return Err(err("Proxy requires regular source <=16 GiB"))}Ok(())}
fn inspect_proxy_source(p:&Path,r:&Runner)->Result<(u32,u32,u64,String,bool)>{
 source_limit(p)?;
 let info=r.probe(p,false)?;let streams=info["streams"].as_array().ok_or("Missing stream table")?;
 if streams.iter().filter(|s|s["codec_type"]=="video").count()!=1{return Err(err("Proxy requires exactly one video stream"))}
 let v=stream(&info,"video")?;
 if v["color_transfer"]!="bt709"||v["color_primaries"]!="bt709"||v["color_space"]!="bt709"||!matches!(v["color_range"].as_str(),Some("tv"|"pc"))||v["tags"]["rotate"].as_str().is_some_and(|x|x!="0")||v["side_data_list"].as_array().is_some_and(|a|a.iter().any(|x|x["rotation"].as_i64().is_some_and(|n|n!=0)))||v["sample_aspect_ratio"].as_str().is_some_and(|x|x!="1:1"){return Err(err("Proxy requires explicit BT.709 SDR, square pixels and no rotation"))}
 let w:u32=v["width"].as_u64().ok_or("Missing width")?.try_into()?;let h:u32=v["height"].as_u64().ok_or("Missing height")?.try_into()?;
 if !(2..=8192).contains(&w)||!(2..=8192).contains(&h){return Err(err("Proxy geometry outside limits"))}
 let idx=douno_media_io::vfr::inspect(p)?;if !luma_bridge::exact_cfr(&idx)||idx.pts.len()as u64>MAX_FRAMES{return Err(err("Proxy requires exact zero-origin 30 fps <=30 minutes"))}
 Ok((w,h,idx.pts.len()as u64,v["color_range"].as_str().unwrap().into(),idx.key_ordinals.len()==idx.pts.len()))
}
fn dimensions(w:u32,h:u32,side:u32)->(u32,u32){let target=side.min(w.max(h));let scale=target as u64;let base=w.max(h)as u64;((((w as u64*scale/base)as u32)&!1).max(2),(((h as u64*scale/base)as u32)&!1).max(2))}
fn side_ok(side:u32)->bool{matches!(side,480|720|960|1280)}
pub fn build(source:&Path,out:&Path,side:u32,r:&Runner)->Result<Receipt>{
 if !side_ok(side)||out.exists(){return Err(err("New proxy directory and side 480/720/960/1280 required"))}
 source_limit(source)?;let source=fs::canonicalize(source)?;let sha=hash(&source)?;let (w,h,frames,range,_)=inspect_proxy_source(&source,r)?;let (pw,ph)=dimensions(w,h,side);
 let stage=Temp::new(parent(out))?;let video=stage.0.join("proxy.mp4");let scale=format!("scale={pw}:{ph}:in_range={range}:out_range=tv,setsar=1,format=yuv420p");let n=frames.to_string();
 let provider=r.run(&env::var("DOUNO_FFMPEG").unwrap_or_else(|_|"ffmpeg".into()),&ss(&["-version"]),None)?.0;
 r.ff(ss(&["-i",&strpath(&source)?,"-map","0:v:0","-an","-sn","-dn","-map_metadata","-1","-vf",&scale,"-fps_mode","passthrough","-frames:v",&n,"-c:v","libx264","-preset","fast","-crf","22","-g","1","-bf","0","-threads","2","-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709:range=tv","-movflags","+faststart",&strpath(&video)?]),None,false)?;
 let (vw,vh,vframes,vrange,intra)=inspect_proxy_source(&video,r)?;
 if !intra||(vw,vh,vframes,vrange.as_str())!=(pw,ph,frames,"tv")||hash(&source)?!=sha||fs::metadata(&video)?.len()>4*1024*MIB{return Err(err("Proxy correspondence or output budget failed"))}
 let receipt=Receipt{schema:1,source_sha256:sha,proxy_sha256:hash(&video)?,frames,source_width:w,source_height:h,proxy_width:pw,proxy_height:ph,side,range:"tv".into(),ffmpeg_sha256:format!("{:x}",Sha256::digest(provider)),codec:"h264_intra_video_only".into()};
 save_new(&stage.0.join("PROXY-RECEIPT.json"),&receipt)?;r.check()?;fs::create_dir(out)?;
 fs::rename(&video,out.join("proxy.mp4"))?;fs::rename(stage.0.join("PROXY-RECEIPT.json"),out.join("PROXY-RECEIPT.json"))?;Ok(receipt)
}
pub fn verify(source:&Path,dir:&Path,r:&Runner)->Result<Receipt>{
 source_limit(source)?;let rp=dir.join("PROXY-RECEIPT.json");let video=dir.join("proxy.mp4");
 if !regular(&rp)||!regular(&video)||fs::metadata(&rp)?.len()>16384||fs::metadata(&video)?.len()>4*1024*MIB{return Err(err("Invalid proxy files"))}
 let rec:Receipt=serde_json::from_slice(&fs::read(&rp)?)?;
 if rec.schema!=1||!side_ok(rec.side)||rec.codec!="h264_intra_video_only"||rec.range!="tv"||hash(source)?!=rec.source_sha256||hash(&video)?!=rec.proxy_sha256{return Err(err("Proxy identity mismatch"))}
 let (w,h,n,_,_)=inspect_proxy_source(source,r)?;let (pw,ph,pn,range,intra)=inspect_proxy_source(&video,r)?;
 let info=r.probe(&video,false)?;let v=stream(&info,"video")?;
 if !intra||(w,h,n)!=(rec.source_width,rec.source_height,rec.frames)||(pw,ph,pn)!=(rec.proxy_width,rec.proxy_height,rec.frames)||(pw,ph)!=dimensions(w,h,rec.side)||range!="tv"||v["codec_name"]!="h264"||v["pix_fmt"]!="yuv420p"||info["streams"].as_array().is_none_or(|a|a.len()!=1)||hash(source)?!=rec.source_sha256||hash(&video)?!=rec.proxy_sha256{return Err(err("Proxy correspondence failed"))}
 Ok(rec)
}
#[cfg(test)]mod tests{use super::*;#[test]fn dimensions_never_upscale(){assert_eq!(dimensions(3840,2160,960),(960,540));assert_eq!(dimensions(90,160,480),(90,160));assert_eq!(dimensions(2160,3840,720),(404,720));}}

// Explicit session binding: all original video sources must have a verified
// proxy in ROOT/<original SHA256>/ . Never used by reference or delivery.
#[derive(Clone,PartialEq,Eq)]
pub(crate) struct Set{hardware:bool,entries:std::collections::BTreeMap<String,(PathBuf,Receipt)>}
impl Set{
 pub(crate) fn open(j:&Path,root:&Path,r:&Runner)->Result<Self>{
  let (doc,original,_)=commands::render_snapshot(j)?;
  if fingerprint(&original)?!=doc.dependencies_sha256{return Err(err("Original dependencies changed"))}
  let mut entries=std::collections::BTreeMap::new();let mut seen=HashSet::new();
  for shot in &original.shots{
   if entries.contains_key(&shot.sha256){continue}
   let dir=root.join(&shot.sha256);let rec=verify(Path::new(&shot.path),&dir,r)?;
   if rec.source_sha256!=shot.sha256||rec.source_width as u64*rec.proxy_height as u64!=rec.source_height as u64*rec.proxy_width as u64||!seen.insert(rec.proxy_sha256.clone()){return Err(err("Proxy must preserve exact aspect ratio and distinct identity"))}
   entries.insert(shot.sha256.clone(),(fs::canonicalize(dir.join("proxy.mp4"))?,rec));
  }
  if entries.is_empty(){return Err(err("No proxy sources"))}
  Ok(Self{hardware:false,entries})
 }
 pub(crate) fn enable_hardware(mut self)->Result<Self>{if !cfg!(windows){return Err(err("D3D11VA is Windows only"))}self.hardware=true;Ok(self)}
 pub(crate) fn hardware(&self)->bool{self.hardware}
 pub(crate) fn lease_paths(&self)->Vec<PathBuf>{self.entries.values().map(|(path,_)|path.clone()).collect()}
 pub(crate) fn check(&self)->Result<()>{
  for (path,rec) in self.entries.values(){if !regular(path)||hash(path)?!=rec.proxy_sha256{return Err(err("Attached proxy changed; restart session"))}}
  Ok(())
 }
 pub(crate) fn apply(&self,p:&mut douno_core::Project)->Result<()>{
  self.check()?;
  for a in &mut p.assets{let (path,r)=self.entries.get(&a.id).ok_or("Missing verified proxy")?;a.id=r.proxy_sha256.clone();a.path=path.clone();a.map.hash=a.id.clone();a.map.has_audio=false;}
  for c in p.tracks.iter_mut().flat_map(|t|&mut t.clips){c.asset_id=self.entries.get(&c.asset_id).ok_or("Missing clip proxy")?.1.proxy_sha256.clone();}
  Ok(())
 }
}
