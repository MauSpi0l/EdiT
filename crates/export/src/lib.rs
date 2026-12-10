mod native;
use douno_core::*;
use douno_media_io::{checked,ffmpeg};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend { Native, External }
impl Backend {
    pub fn select(out: &Path, requested: &str) -> Result<Self> {
        let native=douno_media_io::native::is_y4m(out);
        let mp4=out.extension().is_some_and(|s|s.eq_ignore_ascii_case("mp4"));
        match requested {
            "auto" if native => Ok(Self::Native),
            "auto" if mp4 => Ok(Self::External),
            "native" if native => Ok(Self::Native),
            "external" if mp4 => Ok(Self::External),
            _ => Err("backend/output mismatch: native .y4m or external .mp4".into()),
        }
    }
}
fn seconds(s:u64)->String{format!("{:.9}",s as f64/SR as f64)}
pub fn dimensions(p:&OutputProfile,draft:bool)->(u32,u32){let(mut w,mut h)=(p.width,p.height);if draft{while w.max(h)>640{w=(w/2).max(2)&!1;h=(h/2).max(2)&!1;}}(w,h)}
pub fn render(p:&Project,out:&Path,draft:bool)->Result<()> {render_with(p,out,draft,Backend::select(out,"auto")?,"mpeg4")}
pub fn render_with(p:&Project,out:&Path,draft:bool,backend:Backend,codec:&str)->Result<()> {
    douno_timeline::validate(p)?;
    let kind=match backend {Backend::Native=>"native",Backend::External=>"external"};
    Backend::select(out,kind)?;
    if backend==Backend::Native {return native::render(p,out,draft)}
    if out.exists(){return Err("output exists; choose a new path".into())}
    let segments=douno_timeline::video_schedule(p)?;
    let end=segments.last().ok_or("empty timeline")?.start+segments.last().unwrap().frames;
    let (w,h)=dimensions(&p.profile,draft);let fps=p.profile.fps.num;
    let duration=seconds(p.profile.samples_at(end));
    let audio_clips:Vec<_>=p.tracks.iter().flat_map(|t|t.clips.iter().filter_map(move |c| {
        let a=p.assets.iter().find(|a|a.id==c.asset_id)?;
        let active=a.map.has_audio && (t.kind==TrackKind::Audio || a.map.voice_candidates.iter().any(|s|s.start<c.source_start+p.profile.samples_at(c.frames)&&s.end>c.source_start));
        if active {Some((c,a))}else{None}
    })).collect();
    if segments.len()+audio_clips.len()>128{return Err("external reference renderer supports up to 128 segment/audio inputs per export; chunking pending".into());}
    let mut cmd=ffmpeg();cmd.args(["-v","error","-nostdin","-n","-filter_complex_threads","1"]);
    let mut filters=Vec::new();let mut video_labels=String::new();let mut input=0usize;
    for (i,s) in segments.iter().enumerate() {
        if let Some(c)=&s.clip {
            let a=p.assets.iter().find(|a|a.id==c.asset_id).ok_or("asset missing")?;
            let dur=seconds(p.profile.samples_at(c.frames));
            cmd.args(["-ss",&seconds(c.source_start),"-t",&dur,"-i"]).arg(&a.path);
            filters.push(format!("[{input}:v:0]fps={fps},scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,format=yuv420p,tpad=stop_mode=clone:stop_duration=1,trim=end_frame={},setpts=PTS-STARTPTS[v{i}]",s.frames));
            input+=1;
        }else{
            filters.push(format!("color=c=black:s={w}x{h}:r={fps},trim=end_frame={},setpts=PTS-STARTPTS[v{i}]",s.frames));
        }
        video_labels.push_str(&format!("[v{i}]"));
    }
    filters.push(format!("{video_labels}concat=n={}:v=1:a=0[v]",segments.len()));
    let mut audio_labels=String::new();
    for (i,(c,a)) in audio_clips.iter().enumerate(){
        let dur=seconds(p.profile.samples_at(c.frames));let samples=p.profile.samples_at(c.start_frame);
        cmd.args(["-ss",&seconds(c.source_start),"-t",&dur,"-i"]).arg(&a.path);
        filters.push(format!("[{input}:a:0]aresample=48000,aformat=channel_layouts=stereo,apad,atrim=duration={dur},asetpts=PTS-STARTPTS,adelay={samples}S:all=1,apad,atrim=duration={duration}[a{i}]"));
        audio_labels.push_str(&format!("[a{i}]"));input+=1;
    }
    cmd.arg("-i").arg(&p.music);
    filters.push(format!("[{input}:a:0]aresample=48000,aformat=channel_layouts=stereo,apad,atrim=duration={duration},asetpts=PTS-STARTPTS,volume=0.9[music]"));
    if audio_clips.is_empty(){filters.push("[music]alimiter=limit=0.95:latency=1[a]".into());}else{
        filters.push(format!("{audio_labels}amix=inputs={}:duration=longest:normalize=0,asplit=2[voice][side]",audio_clips.len()));
        filters.push("[music][side]sidechaincompress=threshold=0.025:ratio=8:attack=15:release=250[ducked]".into());
        filters.push("[ducked][voice]amix=inputs=2:duration=longest:normalize=0,alimiter=limit=0.95:latency=1[a]".into());
    }
    cmd.args(["-filter_complex",&filters.join(";"),"-map","[v]","-map","[a]","-r",&fps.to_string()]);
    match codec {
        "mpeg4"=>{cmd.args(["-c:v","mpeg4","-q:v",if draft{"7"}else{"3"}]);},
        "h264"=>{cmd.args(["-c:v","libx264","-preset",if draft{"ultrafast"}else{"medium"},"-crf",if draft{"28"}else{"18"}]);},
        _=>return Err("unsupported codec (mpeg4 or h264)".into()),
    }
    cmd.args(["-c:a","aac","-b:a","160k","-t",&duration,"-movflags","+faststart"]).arg(out);checked(&mut cmd)?;Ok(())
}

#[cfg(test)]mod tests{
    use super::*;
    #[test]fn backend_selection(){assert_eq!(Backend::select(Path::new("a.mp4"),"auto").unwrap(),Backend::External);assert_eq!(Backend::select(Path::new("a.y4m"),"auto").unwrap(),Backend::Native);assert!(Backend::select(Path::new("a.mp4"),"native").is_err());assert!(Backend::select(Path::new("a.mkv"),"auto").is_err());}
    #[test]fn draft_dimensions(){let p=OutputProfile{width:1080,height:1920,fps:Rational{num:30,den:1}};assert_eq!(dimensions(&p,true),(270,480));assert_eq!(dimensions(&p,false),(1080,1920));}
}

pub mod studio;
