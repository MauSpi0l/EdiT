pub mod edl;

use douno_core::*;
use std::collections::BTreeSet;

pub fn validate(p: &Project) -> Result<()> {p.profile.validate_compatible()?;validate_with_clock(p,1800)}
/// Native rational compositor only. Legacy compatible exporters keep their old gate.
pub fn validate_native(p:&Project)->Result<()>{p.profile.validate()?;validate_with_clock(p,7200)}
fn validate_with_clock(p:&Project,max_seconds:u64)->Result<()> {
    if p.schema != SCHEMA { return Err("unsupported schema".into()); }
    for (k,v) in &p.params { let mut it=k.splitn(3,'|'); let (d,tg,n)=(it.next().unwrap_or(""),it.next().unwrap_or(""),it.next().unwrap_or("")); validate_param_key(d,tg,n)?; v.validate(d,n)?; }
    let mut ids = BTreeSet::new();
    let mut asset_ids = BTreeSet::new();
    for a in &p.assets { if a.id.trim().is_empty() || !asset_ids.insert(&a.id) { return Err("duplicate or empty asset id".into()); } }
    let mut tracks = BTreeSet::new();
    let mut asset_ids = BTreeSet::new();
    for a in &p.assets { if a.id.is_empty() || !asset_ids.insert(a.id.clone()) { return Err("duplicate or empty asset id".into()); } }
    for t in &p.tracks {
        if !tracks.insert(t.id) { return Err("duplicate track".into()); }
        let mut end = 0;
        let mut clips = t.clips.iter().collect::<Vec<_>>();
        clips.sort_by_key(|c| c.start_frame);
        for c in clips {
            if !ids.insert(c.id) || c.frames == 0 || c.start_frame < end { return Err("duplicate, empty or overlapping clip".into()); }
            let a = p.assets.iter().find(|a| a.id == c.asset_id).ok_or("unknown asset")?;
            end = c.start_frame.checked_add(c.frames).ok_or("frame overflow")?;
            let limit=max_seconds*u64::from(p.profile.fps.num)/u64::from(p.profile.fps.den);
            if end > limit { return Err("timeline exceeds validated duration limit".into()); }
            let duration:u64=(p.profile.checked_samples_at(end)?-p.profile.checked_samples_at(c.start_frame)?).try_into()?;
            if c.source_start.checked_add(duration).ok_or("source overflow")? > a.map.duration { return Err("source range outside asset".into()); }
            if t.kind == TrackKind::Audio && !a.map.has_audio { return Err("audio track requires an audio stream".into()); }
        }
    }
    Ok(())
}
fn index(t: &Track, id: u64) -> Result<usize> { t.clips.iter().position(|c| c.id == id).ok_or_else(|| "unknown clip".into()) }
fn guard(c: &Clip) -> Result<()> { if c.locked { Err("clip locked".into()) } else { Ok(()) } }
fn shift(v: u64, delta: i64) -> Result<u64> { v.checked_add_signed(delta).ok_or_else(|| "time shift outside range".into()) }
fn sample_delta(profile: &OutputProfile, delta: i64) -> Result<i64> {
    if delta.unsigned_abs() > profile.frame_at(SR * 1800) { return Err("delta exceeds limit".into()); }
    let n = i64::try_from(profile.samples_at(delta.unsigned_abs()))?;
    Ok(if delta < 0 { -n } else { n })
}
fn adjacent(a: &Clip, b: &Clip) -> bool { a.start_frame.checked_add(a.frames) == Some(b.start_frame) }
fn mutate(p: &mut Project, cmd: &Command) -> Result<()> {
    if let Command::SetParam{domain,target,name,value}=cmd { validate_param_key(domain,target,name)?; if let Some(v)=value{v.validate(domain,name)?; p.params.insert(param_key(domain,target,name),v.clone());} else {p.params.remove(&param_key(domain,target,name));} return Ok(()); }
    if let Command::AddTrack { id, kind } = cmd { p.tracks.push(Track { id: *id, kind: kind.clone(), clips: vec![] }); return Ok(()); }
    if let Command::RegisterAsset { asset } = cmd {
        if asset.id.trim().is_empty() || asset.map.duration == 0 { return Err("asset sin id o sin duración".into()); }
        if p.assets.iter().any(|a| a.id == asset.id) { return Err("asset ya registrado".into()); }
        p.assets.push(asset.clone()); return Ok(());
    }
    if let Command::RemoveTrack { id } = cmd { let i=p.tracks.iter().position(|t|t.id==*id).ok_or("unknown track")?; if p.tracks[i].clips.iter().any(|c|c.locked) { return Err("track has locked clips".into()); } p.tracks.remove(i); return Ok(()); }
    if let Command::AddAsset { asset } = cmd { if asset.id.is_empty() || p.assets.iter().any(|a|a.id==asset.id) { return Err("duplicate or empty asset id".into()); } p.assets.push(asset.clone()); return Ok(()); }
    if let Command::Lift{start_frame,frames,tracks}=cmd { return lift_extract(p,*start_frame,*frames,tracks,false); }
    if let Command::Extract{start_frame,frames,tracks}=cmd { return lift_extract(p,*start_frame,*frames,tracks,true); }
    let tid = match cmd {
        Command::Insert{track,..}|Command::Remove{track,..}|Command::Move{track,..}|Command::Trim{track,..}|Command::Split{track,..}|Command::Lock{track,..}|Command::RippleTrim{track,..}|Command::Roll{track,..}|Command::Slip{track,..}|Command::Slide{track,..} => *track,
        Command::AddTrack{..}|Command::SetParam{..}|Command::RegisterAsset{..}|Command::RemoveTrack{..}|Command::AddAsset{..}|Command::Lift{..}|Command::Extract{..} => unreachable!(),
    };
    let profile = p.profile.clone();
    let t = p.tracks.iter_mut().find(|t| t.id == tid).ok_or("unknown track")?;
    match cmd {
        Command::Insert{clip,..} => t.clips.push(clip.clone()),
        Command::Remove{id,..} => { let i=index(t,*id)?; guard(&t.clips[i])?; t.clips.remove(i); },
        Command::Move{id,start_frame,..} => { let i=index(t,*id)?; guard(&t.clips[i])?; t.clips[i].start_frame = *start_frame; },
        Command::Trim{id,source_start,frames,..} => { let i=index(t,*id)?; guard(&t.clips[i])?; t.clips[i].source_start = *source_start; t.clips[i].frames = *frames; },
        Command::Lock{id,locked,..} => { let i=index(t,*id)?; t.clips[i].locked = *locked; },
        Command::Split{id,at_frame,new_id,..} => {
            let i=index(t,*id)?; let mut right=t.clips[i].clone(); guard(&right)?;
            let n=at_frame.checked_sub(right.start_frame).ok_or("split before clip")?;
            if n==0 || n>=right.frames { return Err("split outside interior".into()); }
            t.clips[i].frames=n; right.id = *new_id; right.start_frame = *at_frame;
            right.source_start=right.source_start.checked_add(profile.samples_at(n)).ok_or("source overflow")?; right.frames-=n; t.clips.push(right);
        },
        Command::RippleTrim{id,delta_frames,..} => {
            let i=index(t,*id)?; guard(&t.clips[i])?;
            let end=t.clips[i].start_frame.checked_add(t.clips[i].frames).ok_or("overflow")?;
            t.clips[i].frames=shift(t.clips[i].frames,*delta_frames)?;
            for (j,c) in t.clips.iter_mut().enumerate() { if j!=i && c.start_frame>=end { guard(c)?; c.start_frame=shift(c.start_frame,*delta_frames)?; } }
        },
        Command::Slip{id,delta_frames,..} => { let i=index(t,*id)?; guard(&t.clips[i])?; t.clips[i].source_start=shift(t.clips[i].source_start,sample_delta(&profile,*delta_frames)?)?; },
        Command::Roll{left,right,delta_frames,..} => {
            let (l,r)=(index(t,*left)?,index(t,*right)?); if l==r || !adjacent(&t.clips[l],&t.clips[r]) { return Err("roll requires adjacent clips".into()); }
            guard(&t.clips[l])?; guard(&t.clips[r])?;
            let inv=delta_frames.checked_neg().ok_or("delta overflow")?;
            t.clips[l].frames=shift(t.clips[l].frames,*delta_frames)?;
            t.clips[r].start_frame=shift(t.clips[r].start_frame,*delta_frames)?;
            t.clips[r].frames=shift(t.clips[r].frames,inv)?;
            t.clips[r].source_start=shift(t.clips[r].source_start,sample_delta(&profile,*delta_frames)?)?;
        },
        Command::Slide{left,id,right,delta_frames,..} => {
            let (l,i,r)=(index(t,*left)?,index(t,*id)?,index(t,*right)?);
            if l==i || i==r || l==r || !adjacent(&t.clips[l],&t.clips[i]) || !adjacent(&t.clips[i],&t.clips[r]) { return Err("slide requires three adjacent clips".into()); }
            for j in [l,i,r] { guard(&t.clips[j])?; }
            let inv=delta_frames.checked_neg().ok_or("delta overflow")?;
            t.clips[l].frames=shift(t.clips[l].frames,*delta_frames)?;
            t.clips[i].start_frame=shift(t.clips[i].start_frame,*delta_frames)?;
            t.clips[r].start_frame=shift(t.clips[r].start_frame,*delta_frames)?;
            t.clips[r].frames=shift(t.clips[r].frames,inv)?;
            t.clips[r].source_start=shift(t.clips[r].source_start,sample_delta(&profile,*delta_frames)?)?;
        },
        Command::AddTrack{..}|Command::SetParam{..}|Command::RegisterAsset{..}|Command::RemoveTrack{..}|Command::AddAsset{..}|Command::Lift{..}|Command::Extract{..} => unreachable!(),
    }
    Ok(())
}

/// Lift (deja hueco) / Extract (cierra hueco) de un rango sobre las
/// pistas nombradas — el alcance sync-lock es explícito, nunca se
/// desplaza una pista no nombrada. Los clips que cruzan un borde se
/// parten: la parte izquierda conserva id y la derecha recibe id
/// nuevo determinista (max+1 en orden pista/clip), con
/// `source_start` exacto por el perfil. Clip bloqueado tocado
/// (dentro, partido o desplazado por extract) rechaza entero; el
/// lote atómico deja el proyecto intacto.
fn lift_extract(p:&mut Project,start:u64,frames:u64,tracks:&[u64],extract:bool)->Result<()>{
    if frames==0 { return Err("lift/extract requiere frames>0".into()); }
    let end=start.checked_add(frames).ok_or("lift/extract overflow")?;
    if tracks.is_empty() { return Err("lift/extract requiere pistas nombradas (alcance sync-lock)".into()); }
    let mut seen=BTreeSet::new();
    for id in tracks {
        if !seen.insert(*id) { return Err("lift/extract pista repetida".into()); }
        if !p.tracks.iter().any(|t|t.id==*id) { return Err("lift/extract pista desconocida".into()); }
    }
    let profile=p.profile.clone();
    let mut next_id=p.tracks.iter().flat_map(|t|&t.clips).map(|c|c.id).max().unwrap_or(0);
    for track in p.tracks.iter_mut().filter(|t|seen.contains(&t.id)) {
        let mut out:Vec<Clip>=Vec::with_capacity(track.clips.len());
        for c in track.clips.drain(..) {
            let c_end=c.start_frame.checked_add(c.frames).ok_or("overflow")?;
            if c_end<=start {
                out.push(c); continue;
            }
            if c.start_frame>=end {
                if extract {
                    guard(&c)?;
                    let mut c=c; c.start_frame-=frames; out.push(c);
                } else { out.push(c); }
                continue;
            }
            // Solapa el rango: bloqueado rechaza, nunca se parte ni borra.
            guard(&c)?;
            if c.start_frame<start {
                let mut left=c.clone(); left.frames=start-c.start_frame; out.push(left);
            }
            if c_end>end {
                let offset=end-c.start_frame;
                next_id=next_id.checked_add(1).ok_or("clip id overflow")?;
                let mut right=c.clone();
                right.id=next_id;
                right.start_frame=if extract { start } else { end };
                right.frames=c_end-end;
                right.source_start=c.source_start.checked_add(profile.samples_at(offset)).ok_or("source overflow")?;
                out.push(right);
            }
        }
        track.clips=out;
    }
    Ok(())
}
/// Atomic batch: a failed command leaves the original project untouched.
pub fn apply_batch(p: &mut Project, cmds: &[Command]) -> Result<()> {
    validate(p)?;
    let mut next=p.clone();
    for cmd in cmds { mutate(&mut next,cmd)?; validate(&next)?; next.commands.push(cmd.clone()); }
    *p=next; Ok(())
}
pub fn apply(p: &mut Project, cmd: Command) -> Result<()> { apply_batch(p,&[cmd]) }

/// Opaque video layers, ordered bottom-to-top by track array position.
/// Returns a disjoint schedule including black gaps. Audio is a separate policy.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoSegment { pub start: u64, pub frames: u64, pub clip: Option<Clip> }
pub fn video_schedule(p: &Project) -> Result<Vec<VideoSegment>> {
    validate(p)?;
    video_schedule_validado(p)
}
/// Igual que `video_schedule` con la puerta del compositor nativo
/// racional (`validate_native`: 24/25/30/50/60 y NTSC), para el
/// render/entrega propios y el fps de salida pedido en params.
pub fn video_schedule_native(p: &Project) -> Result<Vec<VideoSegment>> {
    validate_native(p)?;
    video_schedule_validado(p)
}
fn video_schedule_validado(p: &Project) -> Result<Vec<VideoSegment>> {
    let mut points=BTreeSet::from([0]);
    for t in &p.tracks { for c in &t.clips { points.insert(c.start_frame); points.insert(c.start_frame+c.frames); } }
    let points:Vec<_>=points.into_iter().collect();
    if points.len()<2 { return Err("empty timeline".into()); }
    let mut result=Vec::new();
    for w in points.windows(2) {
        let visible=p.tracks.iter().rev().filter(|t|t.kind==TrackKind::Video).find_map(|t|t.clips.iter().find(|c|c.start_frame<=w[0] && w[0]<c.start_frame+c.frames));
        let clip=visible.map(|c| { let mut x=c.clone(); x.source_start+=p.profile.samples_at(w[0]-c.start_frame); x.start_frame=w[0]; x.frames=w[1]-w[0]; x });
        result.push(VideoSegment{start:w[0],frames:w[1]-w[0],clip});
    }
    Ok(result)
}
pub struct History { pub project:Project, past:Vec<Project>, future:Vec<Project> }
impl History { pub fn new(project:Project)->Self{Self{project,past:vec![],future:vec![]}} pub fn edit(&mut self,c:Command)->Result<()>{let old=self.project.clone();apply(&mut self.project,c)?;self.past.push(old);self.future.clear();Ok(())} pub fn undo(&mut self)->bool{if let Some(x)=self.past.pop(){self.future.push(std::mem::replace(&mut self.project,x));true}else{false}} pub fn redo(&mut self)->bool{if let Some(x)=self.future.pop(){self.past.push(std::mem::replace(&mut self.project,x));true}else{false}} }

#[cfg(test)]
mod tests {
    use super::*;
    fn clip(id:u64,start:u64,frames:u64)->Clip{Clip{id,asset_id:"asset".into(),start_frame:start,frames,source_start:SR,locked:false}}
    #[test]
    fn read_only_clock_preserves_ids_and_schema_gate() {
        let mut p = project();
        p.profile.fps = Rational::FPS_29_97;
        let before = p.clone();
        let rows = p.clip_timings().collect::<std::result::Result<Vec<_>, _>>().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!((rows[1].0, rows[1].1, rows[1].2.audio.start.ticks), (1, 2, 48048));
        assert_eq!(p, before);
        assert!(validate(&p).is_err());assert!(validate_native(&p).is_ok());
    }
    #[test]fn native_late_60fps(){let mut p=project();p.profile.fps=Rational::FPS_60;p.tracks[0].clips=vec![clip(1,60*3601,60)];assert!(validate_native(&p).is_ok());assert!(validate(&p).is_err());p.tracks[0].clips[0].start_frame=60*7200;assert!(validate_native(&p).is_err());}
    fn project()->Project{
        let map=ClipMap{schema:SCHEMA,hash:"asset".into(),analyzer:"fixture".into(),duration:SR*20,motion:vec![],scene_candidates:vec![],voice_candidates:vec![],has_audio:true};
        Project{schema:SCHEMA,seed:42,tone:"test".into(),profile:OutputProfile{width:320,height:180,fps:Rational{num:30,den:1}},music:"music.wav".into(),music_map:MusicMap{schema:SCHEMA,hash:"music".into(),analyzer:"test".into(),sample_rate:SR,duration:SR*3,bpm:None,confidence:0.,meter_candidate:None,beats:vec![],energy:vec![],sections:vec![]},assets:vec![Asset{id:"asset".into(),path:"clip.y4m".into(),map}],tracks:vec![Track{id:1,kind:TrackKind::Video,clips:vec![clip(1,0,30),clip(2,30,30),clip(3,60,30)]}],commands:vec![],notes:vec![],params:Default::default()}
    }
    #[test]fn set_param_undo_exacto_y_atomico(){let mut p=project();let h=History::new(p.clone());let mut h=h;h.edit(Command::SetParam{domain:"color".into(),target:"clip:1".into(),name:"exposicion".into(),value:Some(ParamValue::Num{v:0.5})}).unwrap();assert_eq!(h.project.params["color|clip:1|exposicion"],ParamValue::Num{v:0.5});h.edit(Command::SetParam{domain:"color".into(),target:"clip:1".into(),name:"exposicion".into(),value:None}).unwrap();assert!(h.project.params.is_empty());assert!(h.undo());assert_eq!(h.project.params["color|clip:1|exposicion"],ParamValue::Num{v:0.5});assert!(h.undo());assert!(h.project.params.is_empty());assert!(h.redo());let antes=h.project.clone();assert!(apply_batch(&mut h.project,&[Command::SetParam{domain:"audio".into(),target:"bus:voz".into(),name:"gain_db".into(),value:Some(ParamValue::Num{v:3.})},Command::SetParam{domain:"audio".into(),target:"bus:voz".into(),name:"pan".into(),value:Some(ParamValue::Num{v:9.})}]).is_err());assert_eq!(h.project,antes);}

    #[test]fn register_asset_journalado_y_duplicado_rechazado(){
        let mut p=project(); p.assets.clear(); p.tracks[0].clips.clear();
        let asset=Asset{id:"a".repeat(64),path:"real.y4m".into(),map:ClipMap{schema:SCHEMA,hash:"a".repeat(64),analyzer:"test".into(),duration:SR*2,motion:vec![],scene_candidates:vec![],voice_candidates:vec![],has_audio:false}};
        let mut h=History::new(p);
        h.edit(Command::RegisterAsset{asset:asset.clone()}).unwrap();
        assert_eq!(h.project.assets.len(),1);
        assert!(h.edit(Command::RegisterAsset{asset}).is_err());
        assert_eq!(h.project.assets.len(),1);
        assert!(h.undo()); assert!(h.project.assets.is_empty());
        assert!(h.redo()); assert_eq!(h.project.assets.len(),1);
    }
    #[test]fn remove_track_y_add_asset_con_undo(){let mut h=History::new(project());h.edit(Command::AddAsset{asset:Asset{id:"nuevo".into(),path:"nuevo.y4m".into(),map:ClipMap{schema:SCHEMA,hash:"n".into(),analyzer:"t".into(),duration:SR*10,motion:vec![],scene_candidates:vec![],voice_candidates:vec![],has_audio:false}}}).unwrap();assert_eq!(h.project.assets.len(),2);assert!(apply(&mut h.project.clone(),Command::AddAsset{asset:h.project.assets[1].clone()}).is_err());h.edit(Command::AddTrack{id:9,kind:TrackKind::Audio}).unwrap();h.edit(Command::RemoveTrack{id:9}).unwrap();assert_eq!(h.project.tracks.len(),1);assert!(h.undo());assert_eq!(h.project.tracks.len(),2);assert!(h.undo());assert_eq!(h.project.tracks.len(),1);assert!(h.redo());h.edit(Command::Lock{track:1,id:1,locked:true}).unwrap();assert!(apply(&mut h.project.clone(),Command::RemoveTrack{id:1}).is_err(),"pista con clip bloqueado no se quita");assert!(apply(&mut h.project.clone(),Command::RemoveTrack{id:99}).is_err());}
    #[test]fn ripple(){let mut p=project();apply(&mut p,Command::RippleTrim{track:1,id:1,delta_frames:-5}).unwrap();assert_eq!(p.tracks[0].clips[1].start_frame,25);assert_eq!(p.tracks[0].clips[2].start_frame,55);}
    #[test]fn roll(){let mut p=project();apply(&mut p,Command::Roll{track:1,left:1,right:2,delta_frames:5}).unwrap();let c=&p.tracks[0].clips;assert_eq!((c[0].frames,c[1].start_frame,c[1].frames,c[1].source_start),(35,35,25,SR+8000));}
    #[test]fn slip(){let mut p=project();apply(&mut p,Command::Slip{track:1,id:2,delta_frames:-5}).unwrap();let c=&p.tracks[0].clips[1];assert_eq!((c.start_frame,c.frames,c.source_start),(30,30,SR-8000));}
    #[test]fn slide(){let mut p=project();apply(&mut p,Command::Slide{track:1,left:1,id:2,right:3,delta_frames:5}).unwrap();let c=&p.tracks[0].clips;assert_eq!((c[0].frames,c[1].start_frame,c[1].frames,c[2].start_frame,c[2].frames),(35,35,30,65,25));}
    #[test]fn lift_rango_parte_bordes_y_deja_hueco(){
        let mut p=project();
        // rango [15,45): parte clip1 (queda 0..15) y clip2 (derecha 45..60, id nuevo), clip3 intacto
        apply(&mut p,Command::Lift{start_frame:15,frames:30,tracks:vec![1]}).unwrap();
        let c=&p.tracks[0].clips;
        assert_eq!(c.iter().map(|x|(x.id,x.start_frame,x.frames)).collect::<Vec<_>>(),vec![(1,0,15),(4,45,15),(3,60,30)]);
        assert_eq!(c[1].source_start,SR+24000);
    }
    #[test]fn extract_cierra_hueco_solo_en_pistas_nombradas(){
        let mut p=project();
        apply_batch(&mut p,&[Command::AddTrack{id:2,kind:TrackKind::Audio},Command::Insert{track:2,clip:clip(9,0,90)}]).unwrap();
        apply(&mut p,Command::Extract{start_frame:30,frames:30,tracks:vec![1]}).unwrap();
        assert_eq!(p.tracks[0].clips.iter().map(|x|(x.id,x.start_frame,x.frames)).collect::<Vec<_>>(),vec![(1,0,30),(3,30,30)]);
        // pista no nombrada no se desplaza ni se parte
        assert_eq!(p.tracks[1].clips.iter().map(|x|(x.id,x.start_frame,x.frames)).collect::<Vec<_>>(),vec![(9,0,90)]);
        // undo exacto por replay del journal (History)
        let mut h=History::new(project());
        h.edit(Command::Extract{start_frame:15,frames:30,tracks:vec![1]}).unwrap();
        assert_eq!(h.project.tracks[0].clips.iter().map(|x|(x.start_frame,x.frames)).collect::<Vec<_>>(),vec![(0,15),(15,15),(30,30)]);
        assert!(h.undo()); assert_eq!(h.project,project());
        assert!(h.redo());
    }
    #[test]fn lift_extract_bloqueado_y_alcance_invalido_rechazan(){
        let mut p=project();
        apply(&mut p,Command::Lock{track:1,id:3,locked:true}).unwrap();
        let antes=p.clone();
        // extract desplazaría el bloqueado; lift dentro de el tambien
        assert!(apply(&mut p,Command::Extract{start_frame:0,frames:30,tracks:vec![1]}).is_err());
        assert!(apply(&mut p,Command::Lift{start_frame:60,frames:10,tracks:vec![1]}).is_err());
        assert!(apply(&mut p,Command::Lift{start_frame:0,frames:0,tracks:vec![1]}).is_err());
        assert!(apply(&mut p,Command::Extract{start_frame:0,frames:10,tracks:vec![]}).is_err());
        assert!(apply(&mut p,Command::Extract{start_frame:0,frames:10,tracks:vec![99]}).is_err());
        assert!(apply(&mut p,Command::Extract{start_frame:0,frames:10,tracks:vec![1,1]}).is_err());
        assert_eq!(p,antes);
        // lift que no toca al bloqueado si aplica
        apply(&mut p,Command::Lift{start_frame:0,frames:30,tracks:vec![1]}).unwrap();
        assert_eq!(p.tracks[0].clips.len(),2);
    }
    #[test]fn atomic_lock(){let mut p=project();apply(&mut p,Command::Lock{track:1,id:3,locked:true}).unwrap();let before=p.clone();assert!(apply_batch(&mut p,&[Command::Slip{track:1,id:1,delta_frames:1},Command::RippleTrim{track:1,id:1,delta_frames:-5}]).is_err());assert_eq!(p,before);}
    #[test]fn top_layer_and_gap(){let mut p=project();p.tracks[0].clips=vec![clip(1,10,20)];apply_batch(&mut p,&[Command::AddTrack{id:2,kind:TrackKind::Video},Command::Insert{track:2,clip:clip(4,15,5)}]).unwrap();let s=video_schedule(&p).unwrap();assert_eq!(s.iter().map(|s|(s.start,s.frames,s.clip.as_ref().map(|c|c.id))).collect::<Vec<_>>(),vec![(0,10,None),(10,5,Some(1)),(15,5,Some(4)),(20,10,Some(1))]);assert_eq!(s[3].clip.as_ref().unwrap().source_start,SR+16000);}
}

/// Resolve the uppermost visible opaque clip and source sample at a timeline frame.
/// Caller validates the project once before interactive requests.
pub fn visible_at(p:&Project, frame:u64)->Result<Option<(&Clip,u64)>> {
    for track in p.tracks.iter().rev().filter(|t|t.kind==TrackKind::Video) {
        if let Some(c)=track.clips.iter().find(|c|frame>=c.start_frame&&frame-c.start_frame<c.frames) {
            let sample=c.source_start.checked_add(p.profile.samples_at(frame-c.start_frame)).ok_or("source overflow")?;
            return Ok(Some((c,sample)));
        }
    }
    Ok(None)
}
