use douno_core::*;
use serde::{Serialize,Deserialize};
#[derive(Debug,Clone,Serialize,Deserialize)]
pub struct Rule {pub name:String,pub min_shot_ms:u64,pub beats_per_cut:usize,pub fallback_ms:u64,pub motion_weight:f32,pub pre_roll_beats:u8,pub seed:u64}
/// Tope de entrada TOML: una regla son siete campos; antes se
/// deserializaba sin límite previo (hallazgo de auditoría).
pub const MAX_RULE_BYTES: usize = 64 * 1024;
impl Rule {pub fn parse(s:&str)->Result<Self>{if s.len()>MAX_RULE_BYTES{return Err("rule file too large".into());}let r:Self=toml::from_str(s)?;if r.name.chars().count()>128{return Err("invalid rule".into());}if r.min_shot_ms==0||r.fallback_ms<r.min_shot_ms||r.beats_per_cut==0||!r.motion_weight.is_finite()||!(0.0..=1.0).contains(&r.motion_weight){return Err("invalid rule".into());}Ok(r)}}
fn mix(mut x:u64)->u64{x^=x>>30;x=x.wrapping_mul(0xbf58476d1ce4e5b9);x^=x>>27;x=x.wrapping_mul(0x94d049bb133111eb);x^(x>>31)}
pub fn plan(p:&mut Project,r:&Rule)->Result<()> {
 if !p.tracks.iter().all(|t|t.clips.is_empty()){return Err("replanning nonempty timelines disabled; existing edits and locks preserved".into());}
 if p.assets.is_empty(){return Err("no video assets".into());}p.profile.validate_compatible()?;let end=p.profile.frame_at(p.music_map.duration);if end==0{return Err("empty music".into());}
 let mut cuts=vec![0];let min=p.profile.frame_at(r.min_shot_ms*SR/1000).max(1);let fallback=p.profile.frame_at(r.fallback_ms*SR/1000).max(min);if p.music_map.confidence>=0.15 && !p.music_map.beats.is_empty(){for (i,b) in p.music_map.beats.iter().enumerate(){if i%r.beats_per_cut!=0{continue;}let f=p.profile.frame_at(b.sample);if f>=cuts.last().unwrap()+min && f+min<=end{cuts.push(f);}}}if cuts.len()==1{let mut f=fallback;while f+min<=end{cuts.push(f);f+=fallback;}}cuts.push(end);
 let mut notes=vec![];let mut used=vec![0u32;p.assets.len()];let mut last=None;let mut commands=vec![];
 for (i,w) in cuts.windows(2).enumerate(){let frames=w[1]-w[0];let len=p.profile.samples_at(frames);let midpoint=p.profile.samples_at(w[0]+frames/2);let target=p.music_map.energy.iter().min_by_key(|e|e.sample.abs_diff(midpoint)).map(|e|(e.rms*5.0).clamp(0.,1.)).unwrap_or(0.);
 let mut best:Option<(f32,usize,u64)>=None;
 for (j,a) in p.assets.iter().enumerate(){if a.map.duration<len{continue;}let max=a.map.duration-len;let step=(SR/2).max(1);let mut starts:Vec<u64>=(0..=max).step_by(step as usize).collect();if starts.last().copied()!=Some(max){starts.push(max);}for s in starts{if a.map.voice_candidates.iter().any(|v|v.contains_interior(s)||v.contains_interior(s+len)){continue;}let (sum,n)=a.map.motion.iter().filter(|m|m.sample>=s&&m.sample<s+len).fold((0.,0u32),|(sum,n),m|(sum+m.difference,n+1));let motion=if n>0{(sum/n as f32*5.).clamp(0.,1.)}else{0.};let tie=(mix(r.seed^(i as u64).rotate_left(16)^((j as u64)<<32)^s)%1000) as f32/100000.;let score=-(motion-target).abs()*r.motion_weight-used[j] as f32*0.35-(if last==Some(j){0.5}else{0.})+tie;if best.as_ref().is_none_or(|b|score>b.0){best=Some((score,j,s));}}}
 let (_,j,s)=best.ok_or("no voice-safe segment long enough; manual intervention required")?;if used[j]>0{notes.push(format!("reused asset {}",p.assets[j].id));}used[j]+=1;last=Some(j);commands.push(Command::Insert{track:1,clip:Clip{id:i as u64+1,asset_id:p.assets[j].id.clone(),start_frame:w[0],frames,source_start:s,locked:false}});
 }
 let mut next=p.clone();next.notes.extend(notes);douno_timeline::apply_batch(&mut next,&commands)?;next.notes.push("hard cuts only; candidate acoustic activity protected at source boundaries; original audio and music gain depend on export backend".into());*p=next;Ok(())
}
pub mod editorial;

pub mod sfx;
#[cfg(test)]
mod tests {
    use super::*;
    const VALID: &str = "name=\"cine\"\nmin_shot_ms=800\nbeats_per_cut=4\nfallback_ms=2000\nmotion_weight=0.5\npre_roll_beats=1\nseed=7\n";
    #[test]
    fn parse_bounds_input_size() {
        assert_eq!(Rule::parse(VALID).unwrap().name, "cine");
        let big = format!("{VALID}#{}", "x".repeat(MAX_RULE_BYTES));
        assert!(Rule::parse(&big).unwrap_err().to_string().contains("too large"));
    }
}
