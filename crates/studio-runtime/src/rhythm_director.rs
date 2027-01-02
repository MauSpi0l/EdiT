//! R2: bounded, explainable music-driven direction. No journal writes.
use crate::{err, timebase::Clock, Result, Runner};
use super::adaptive::{self, BoundProposal, Options};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};

#[derive(Clone, Debug, Serialize)]
pub struct Texture {
    pub start:u64, pub end:u64, pub energy:f64, pub bands:[f64;6],
}
#[derive(Clone, Debug, Serialize)]
pub struct Section {
    pub start:u64, pub end:u64, pub family:usize, pub recurring:bool, pub energy:f64,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub struct MeterCandidate {pub beats:u8,pub phase:usize,pub confidence:f64}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shot {
    pub asset_id:String,
    pub source_start_sample:u64,
    pub source_end_sample:u64,
    /// User or upstream feature-provider annotations, not inferred by this module.
    pub motion:f64, pub energy:f64, pub tags:Vec<String>,
    /// Must be true only for a verified silent or deliberately unlinked video.
    pub allow_visual_retime:bool,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Style { Cut, Dissolve, Wipe, Push }
impl Style {fn index(self)->usize {match self {Self::Cut=>0,Self::Dissolve=>1,Self::Wipe=>2,Self::Push=>3}}}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feedback {
    pub energetic:bool, pub style:Style, pub accepted:bool,
}
#[derive(Clone, Debug, Serialize)]
pub struct Preference {
    pub accepted:[[u32;4];2], pub rejected:[[u32;4];2],
}
impl Preference {
    fn learn(examples:&[Feedback])->Self {
        let mut p=Self{accepted:[[0;4];2],rejected:[[0;4];2]};
        for e in examples {let table=if e.accepted {&mut p.accepted}else{&mut p.rejected};
            table[e.energetic as usize][e.style.index()]+=1;}
        p
    }
    fn bonus(&self, energetic:bool, style:Style)->f64 {
        let i=energetic as usize; let k=style.index();
        let a=f64::from(self.accepted[i][k]);let b=f64::from(self.rejected[i][k]);
        // Beta(4,4) prior; shrink sparse feedback, bound influence.
        (a-b)/(a+b+8.)*0.25
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub protected:Vec<[u64;2]>,
    pub shots:Vec<Shot>,
    pub desired_tags:Vec<String>,
    pub feedback:Vec<Feedback>,
}
#[derive(Clone, Debug, Serialize)]
pub struct SpeedKnot {pub frame:u64,pub rate_permille:u32,pub source_offset_sample:u64}
#[derive(Clone, Debug, Serialize)]
pub struct Assignment {
    pub start:u64,pub end:u64,pub shot_index:Option<usize>,pub asset_id:Option<String>,
    pub source_start_sample:Option<u64>,pub source_end_sample:Option<u64>,
    pub speed:Vec<SpeedKnot>,
}
#[derive(Clone, Debug, Serialize)]
pub struct MotionCue {
    pub frame:u64,pub sample:u64,pub settle_frame:u64,pub scale_permille:u32,pub confidence:f64,
    pub target:MotionTarget,pub keys:Vec<MotionKey>,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub enum MotionTarget { GraphicScale, TitleOpacity }
#[derive(Clone, Debug, Serialize)]
pub struct MotionKey {pub frame:u64,pub value_permille:u32}
#[derive(Clone, Debug, Serialize)]
pub struct Direction {
    pub rhythm:BoundProposal,pub mix_sha256:String,pub request_sha256:String,
    pub textures:Vec<Texture>,pub sections:Vec<Section>,pub meter:Option<MeterCandidate>,
    pub montage:Vec<Assignment>,pub motion:Vec<MotionCue>,pub preferences:Preference,
    /// Preferred styles are suggestions only; do not override validated native bridges.
    pub preferred_styles:Vec<(u64,Style)>,
}
fn normalized(x:f64)->bool {(0.0..=1.0).contains(&x)}
fn protected(a:u64,b:u64,guards:&[[u64;2]])->bool{guards.iter().any(|p|a<p[1]&&b>p[0])}
fn mean(t:&[Texture])->(f64,[f64;6]){
    let n=t.len().max(1) as f64;let mut e=0.;let mut bands=[0.;6];
    for x in t {e+=x.energy;for (s,v) in bands.iter_mut().zip(x.bands){*s+=v;}}
    (e/n,bands.map(|v|v/n))
}
fn distance(a:(f64,[f64;6]),b:(f64,[f64;6]))->f64{
    0.45*(a.0-b.0).abs()+0.55*a.1.iter().zip(b.1).map(|(x,y)|(x-y).abs()).sum::<f64>()/2.
}
/// One-second-ish texture blocks, using the existing FFT. Independent stereo
/// channel power prevents phase cancellation. Sparse spectral windows bound cost.
fn textures(pcm:&[[f32;2]],clock:Clock,start:u64,end:u64,r:&Runner)->Result<Vec<Texture>>{
    let base=clock.boundary(start)?;
    if pcm.len() as u64!=clock.span(start,end)? {return Err(err("Incomplete texture PCM"));}
    let step=(f64::from(clock.rate.num)/f64::from(clock.rate.den)).round().max(1.) as u64;
    let mut out=Vec::new(); let mut a=start;
    let win:[f64;2048]=std::array::from_fn(|i|0.5-0.5*(std::f64::consts::TAU*i as f64/2048.).cos());
    while a<end {
        r.check()?;let b=(a+step).min(end);
        let l=(clock.boundary(a)?-base) as usize;let h=(clock.boundary(b)?-base) as usize;
        let x=&pcm[l..h];
        let rms=(x.iter().flatten().map(|&v|f64::from(v).powi(2)).sum::<f64>()/(2*x.len().max(1)) as f64).sqrt();
        let energy=(1.+9.*rms).ln().min(10f64.ln())/10f64.ln();
        let mut bands=[0.;6];
        for block in x.windows(2048).step_by(4096) {for ch in 0..2 {
            let mut re=std::array::from_fn(|i|f64::from(block[i][ch])*win[i]);
            let mut im=[0.;2048];crate::audio_intelligence::fft(&mut re,&mut im);
            for k in 1..1024 {
                let hz=k as f64*48000./2048.;
                let band=if hz<120.{0}else if hz<500.{1}else if hz<2000.{2}else if hz<5000.{3}else if hz<10000.{4}else{5};
                bands[band]+=re[k]*re[k]+im[k]*im[k];
            }
        }}
        let sum=bands.iter().sum::<f64>();if sum>1e-12{bands=bands.map(|x|x/sum);}
        out.push(Texture{start:a,end:b,energy,bands});a=b;
    }
    Ok(out)
}
/// Adjacent texture novelty, then bounded recurrence clustering. Family IDs
/// are anonymous A/B-like section labels, not claims of verse or chorus.
pub fn sections(t:&[Texture])->Vec<Section>{
    if t.is_empty(){return vec![];}
    let mut novelty=vec![0.;t.len()];
    for i in 2..t.len().saturating_sub(1) {
        novelty[i]=distance(mean(&t[i-2..i]),mean(&t[i..(i+2).min(t.len())]));
    }
    let mut peaks:Vec<usize>=(2..t.len().saturating_sub(1)).filter(|&i|
        novelty[i]>=0.20&&novelty[i]>=novelty[i-1]&&novelty[i]>novelty[i+1]).collect();
    peaks.sort_by(|&a,&b|novelty[b].total_cmp(&novelty[a]).then(a.cmp(&b)));
    let mut boundaries=vec![0,t.len()];
    for i in peaks {if boundaries.iter().all(|&b|b.abs_diff(i)>=3){boundaries.push(i);}}
    boundaries.sort_unstable();
    let mut centers:Vec<(f64,[f64;6])>=Vec::new();let mut out=Vec::new();
    for w in boundaries.windows(2) {
        let chunk=&t[w[0]..w[1]];let v=mean(chunk);
        let family=centers.iter().position(|&c|distance(c,v)<=0.11).unwrap_or_else(||{centers.push(v);centers.len()-1});
        out.push(Section{start:chunk[0].start,end:chunk[chunk.len()-1].end,family,recurring:false,energy:v.0});
    }
    let mut counts=vec![0usize;centers.len()];for s in &out {counts[s.family]+=1;}
    for s in &mut out {s.recurring=counts[s.family]>1;}
    out
}
fn meter(events:&[adaptive::Event])->Option<MeterCandidate>{
    if events.len()<12 || events.iter().any(|e|e.tempo_change||e.pulse.is_none_or(|p|p.confidence<0.65)){return None;}
    if events.windows(2).any(|w|w[0].pulse.is_none_or(|p|(((w[1].frame-w[0].frame) as f64/p.period_frames)-1.).abs()>0.18)){return None;}
    let mut scores=Vec::new();
    for n in [3usize,4] {for phase in 0..n {
        let (mut strong,mut weak,mut a,mut b)=(0.,0.,0usize,0usize);
        for (i,e) in events.iter().enumerate(){if i%n==phase{strong+=e.accent;a+=1}else{weak+=e.accent;b+=1}}
        scores.push((strong/a as f64-weak/b as f64,n,phase));
    }}
    scores.sort_by(|a,b|b.0.total_cmp(&a.0));let best=scores[0];
    if best.0<0.18||best.0-scores[1].0<0.05{return None;}
    Some(MeterCandidate{beats:best.1 as u8,phase:best.2,confidence:best.0.clamp(0.,1.)})
}
/// Integrate a triangular rate envelope on the exact audio sample clock.
/// Return monotone source offsets; neutral fallback if the source lacks room.
fn speed(clock:Clock,a:u64,b:u64,shot:&Shot,energy:f64,tempo:Option<(f64,u64)>)->Result<Option<Vec<SpeedKnot>>>{
    if a>=b{return Ok(None);}
    let n=b-a;let base=clock.span(a,b)?;
    let available=shot.source_end_sample-shot.source_start_sample;
    // SpeedKnot is a serialized view of the one τ(t) authority, never a
    // second integrator: offsets are coverage ceilings read off the ramp.
    let knots=|ramp:&crate::timebase::SpeedRamp|->Result<Vec<SpeedKnot>>{
        ramp.knots().iter().map(|&(frame,rate_permille)|Ok(SpeedKnot{
            frame,rate_permille,source_offset_sample:ramp.coverage_through_frame(frame)?})).collect()
    };
    if let Some((bpm,mid))=tempo.filter(|&(_,f)|shot.allow_visual_retime&&n>=4&&f>a&&f<b) {
        let peak=(1000.*(bpm/120.).clamp(0.8,1.3)+(energy-0.5)*200.).clamp(750.,1450.).round() as u32;
        let ramp=crate::timebase::SpeedRamp::new(clock,&[(a,1000),(mid,peak),(b,1000)])?;
        if ramp.consumed_samples()?<=available{return Ok(Some(knots(&ramp)?));}
    }
    if base>available{return Ok(None);}
    let neutral=crate::timebase::SpeedRamp::new(clock,&[(a,1000),(b,1000)])?;
    Ok(Some(knots(&neutral)?))
}
fn valid(req:&Request)->bool{
    let mut keys=BTreeSet::new();
    req.shots.len()<=64&&req.feedback.len()<=4096&&req.desired_tags.len()<=32
    &&req.desired_tags.iter().all(|t|!t.is_empty()&&t.len()<=64)
    &&req.shots.iter().all(|s|!s.asset_id.is_empty()&&s.asset_id.len()<=128
        &&keys.insert((s.asset_id.as_str(),s.source_start_sample,s.source_end_sample))
        &&s.source_start_sample<s.source_end_sample&&normalized(s.motion)&&normalized(s.energy)
        &&s.tags.len()<=32&&s.tags.iter().all(|t|!t.is_empty()&&t.len()<=64))
}
fn energy_at(t:&[Texture],a:u64,b:u64)->f64{
    let mut total=0.;let mut weight=0u64;for x in t{let n=b.min(x.end).saturating_sub(a.max(x.start));total+=x.energy*n as f64;weight+=n;}
    total/weight.max(1) as f64
}
/// Viterbi-like dynamic programming: minimize mismatch and immediate reuse,
/// with explicit unassigned state when a segment is protected or infeasible.
fn montage(rhythm:&BoundProposal,t:&[Texture],req:&Request,guards:&[[u64;2]],r:&Runner)->Result<Vec<Assignment>>{
    let clock=Clock::new(rhythm.rate)?;let a=&rhythm.analysis;
    let bounds:Vec<u64>=std::iter::once(a.start).chain(a.cuts.iter().map(|c|c.frame)).chain(std::iter::once(a.end)).collect();
    let n=req.shots.len();let states=n+1;let mut prev=vec![0.;states];let mut back=Vec::new();let mut options=Vec::new();
    for w in bounds.windows(2) {
        r.check()?;let (a,b)=(w[0],w[1]);let e=energy_at(t,a,b);let blocked=protected(a,b,guards);
        let middle=a+(b-a)/2;
        let tempo=rhythm.analysis.events.iter().filter(|e|e.frame>a&&e.frame<b)
            .filter_map(|e|e.pulse.filter(|p|p.confidence>=0.65).map(|p|(p.bpm,e.frame)))
            .min_by_key(|&(_,frame)|frame.abs_diff(middle));
        let mut row=Vec::new();let mut costs=vec![f64::INFINITY;states];
        for (i,s) in req.shots.iter().enumerate(){
            let knots=if blocked{None}else{speed(clock,a,b,s,e,tempo)?};
            if knots.is_some(){
                let tags=if req.desired_tags.is_empty(){0.}else{
                    1.-req.desired_tags.iter().filter(|tag|s.tags.contains(tag)).count() as f64/req.desired_tags.len() as f64
                };
                costs[i]=0.55*(s.motion-e).abs()+0.30*(s.energy-e).abs()+0.15*tags;
            }
            row.push(knots);
        }
        costs[n]=if blocked||costs[..n].iter().all(|x|!x.is_finite()){0.}else{2.};
        let mut next=vec![f64::INFINITY;states];let mut parents=vec![n;states];
        for j in 0..states{if !costs[j].is_finite(){continue;}
            for k in 0..states {
                let reuse=if j<n&&k<n&&req.shots[j].asset_id==req.shots[k].asset_id&&!back.is_empty(){0.3}else{0.};
                let v=prev[k]+costs[j]+reuse;
                if v<next[j]{next[j]=v;parents[j]=k;}
            }
        }
        prev=next;back.push(parents);options.push(row);
    }
    let mut state=(0..states).min_by(|&a,&b|prev[a].total_cmp(&prev[b])).unwrap_or(n);
    let mut result=Vec::new();
    for i in (0..back.len()).rev(){
        let (start,end)=(bounds[i],bounds[i+1]);
        let (shot_index,asset_id,source_start_sample,source_end_sample,speed)=if state<n{
            let s=&req.shots[state];let knots=options[i][state].take().ok_or("Invalid montage state")?;
            let last=knots.last().ok_or("Empty speed curve")?.source_offset_sample;
            (Some(state),Some(s.asset_id.clone()),Some(s.source_start_sample),Some(s.source_start_sample+last),knots)
        }else{(None,None,None,None,vec![])};
        result.push(Assignment{start,end,shot_index,asset_id,source_start_sample,source_end_sample,speed});
        state=back[i][state];
    }
    result.reverse();Ok(result)
}
pub fn review(j:&Path,cache:&Path,start:u64,end:u64,mix:&crate::sequence_audio::Mix,req:&Request,r:&Runner)->Result<Direction>{
    if !valid(req){return Err(err("Invalid director request"));}
    let v=crate::commands::view(j)?;
    for s in &req.shots {
        let asset=v.document.sequence.assets.get(&s.asset_id).ok_or("Unknown shot asset")?;
        let available=asset.available_samples.ok_or("Unverified shot duration")?;
        if s.source_end_sample>u64::try_from(available)?{return Err(err("Shot exceeds verified media duration"));}
        if s.allow_visual_retime&&asset.audio{return Err(err("Audio-bearing assets cannot be retimed in this candidate"));}
        if crate::media_ingestion::is_audio(&v.document,&s.asset_id)?{return Err(err("Audio-only media is not a visual shot"));}
    }
    let mut protection=req.protected.clone();
    for track in &v.document.sequence.tracks {
        if track.role==douno_core::project_v2::Role::Dialogue {
            for item in &track.items {
                let a=u64::try_from(item.timeline.start.ticks)?;
                let b=u64::try_from(item.timeline.end_exclusive.ticks)?;
                if a<end&&b>start{protection.push([a,b]);}
            }
        }
    }
    let (rhythm,pcm,mix_sha256,guards)=adaptive::review_with_pcm(j,cache,start,end,mix,&protection,Options::default(),r)?;
    if v.status.revision!=rhythm.revision||v.status.document_sha256!=rhythm.document_sha256{return Err(err("Timeline changed"));}
    let clock=Clock::new(rhythm.rate)?;
    let textures=textures(&pcm,clock,start,end,r)?;
    let sections=sections(&textures);let meter=meter(&rhythm.analysis.events);
    let montage=montage(&rhythm,&textures,req,&guards,r)?;
    let preferences=Preference::learn(&req.feedback);
    let mut motion=Vec::new();let mut preferred_styles=Vec::new();
    for c in &rhythm.analysis.cuts {
        let e=energy_at(&textures,c.frame,(c.frame+1).min(end));let energetic=e>=0.5;
        let style=if let Some(s)=c.transition{match s.kind{
            douno_linear_render::dissolve::Kind::Dissolve=>Style::Dissolve,
            douno_linear_render::dissolve::Kind::Wipe=>Style::Wipe,
            douno_linear_render::dissolve::Kind::Push=>Style::Push,_=>Style::Cut
        }}else{Style::Cut};
        // Feedback ranks only the baseline style versus a hard cut.
        let preferred=if preferences.bonus(energetic,Style::Cut)-preferences.bonus(energetic,style)>0.12{Style::Cut}else{style};
        preferred_styles.push((c.frame,preferred));
        let next=rhythm.analysis.cuts.iter().find(|n|n.frame>c.frame).map_or(end,|n|n.frame);
        let settle=(c.frame+(f64::from(clock.rate.num)/f64::from(clock.rate.den)*0.18).round().max(1.) as u64).min(next);
        if settle>c.frame&&!protected(c.frame,settle,&guards){
            let scale=(1000.+e*80.).round() as u32;
            motion.push(MotionCue{frame:c.frame,sample:c.sample,settle_frame:settle,scale_permille:scale,confidence:c.confidence,
                target:MotionTarget::GraphicScale,keys:vec![MotionKey{frame:c.frame,value_permille:scale},MotionKey{frame:settle,value_permille:1000}]});
            if c.reason==adaptive::Reason::GroupBoundary||c.reason==adaptive::Reason::TempoChange {
                motion.push(MotionCue{frame:c.frame,sample:c.sample,settle_frame:settle,scale_permille:1000,confidence:c.confidence,
                    target:MotionTarget::TitleOpacity,keys:vec![MotionKey{frame:c.frame,value_permille:0},MotionKey{frame:settle,value_permille:1000}]});
            }
        }
    }
    let current=crate::commands::view(j)?.status;
    if current.revision!=rhythm.revision||current.document_sha256!=rhythm.document_sha256{return Err(err("Timeline changed"));}
    // Request digest covers descriptors, protected regions and explicit feedback.
    let request_sha256=crate::key(&serde_json::json!({"protected":req.protected,"desired_tags":req.desired_tags,
        "shots":req.shots.iter().map(|s|serde_json::json!([s.asset_id,s.source_start_sample,s.source_end_sample,s.motion,s.energy,s.tags,s.allow_visual_retime])).collect::<Vec<_>>(),
        "feedback":req.feedback.iter().map(|f|serde_json::json!([f.energetic,f.style,f.accepted])).collect::<Vec<_>>() }))?;
    Ok(Direction{rhythm,mix_sha256,request_sha256,textures,sections,meter,montage,motion,preferences,preferred_styles})
}
#[cfg(test)]
mod tests{
    use super::*;
    use douno_core::Rational;
    #[test] fn recurrence_a_b_a(){
        let mut t=Vec::new();
        for i in 0..12 {let b=(4..8).contains(&i);t.push(Texture{start:i*30,end:(i+1)*30,energy:if b{0.9}else{0.1},bands:if b{[0.,0.,0.,0.,0.,1.]}else{[1.,0.,0.,0.,0.,0.]}});}
        let s=sections(&t);assert!(s.len()>=3);assert_eq!(s.first().unwrap().family,s.last().unwrap().family);assert!(s.first().unwrap().recurring);
    }
    fn shot(allow:bool)->Shot{Shot{asset_id:"x".into(),source_start_sample:0,source_end_sample:96000,motion:0.5,energy:0.5,tags:vec![],allow_visual_retime:allow}}
    #[test]fn speed_bounds_and_neutral_audio(){
        let c=Clock::new(Rational{num:30000,den:1001}).unwrap();
        let s=speed(c,0,30,&shot(true),1.,Some((150.,15))).unwrap().unwrap();
        assert_eq!(s.len(),3);assert!(s.windows(2).all(|w|w[0].source_offset_sample<w[1].source_offset_sample));
        assert!(s.last().unwrap().source_offset_sample<=96000);
        let n=speed(c,0,30,&shot(false),1.,Some((150.,15))).unwrap().unwrap();assert_eq!(n.len(),2);assert_eq!(n[1].source_offset_sample,c.span(0,30).unwrap());
    }
    #[test]fn feedback_is_contextual_and_bounded(){
        let p=Preference::learn(&vec![Feedback{energetic:true,style:Style::Push,accepted:true};100]);
        assert!(p.bonus(true,Style::Push)>0.2&&p.bonus(true,Style::Push)<0.25);
        assert_eq!(p.bonus(false,Style::Push),0.);
    }
    #[test]fn assignment_respects_protection_and_source_bounds(){
        let hits:Vec<_>=(1..10).map(|i|(i*15,5.)).collect();
        let rate=Rational{num:30,den:1};
        let analysis=adaptive::analyze(&hits,rate,0,160,&[],Options::default(),&Runner::default()).unwrap();
        let p=BoundProposal{revision:1,document_sha256:"fixture".into(),rate,analysis};
        let req=Request{protected:vec![[0,20]],shots:vec![shot(false)],desired_tags:vec![],feedback:vec![]};
        let t=vec![Texture{start:0,end:160,energy:0.5,bands:[0.;6]}];
        let m=montage(&p,&t,&req,&req.protected,&Runner::default()).unwrap();
        assert_eq!(m.first().unwrap().start,0);assert_eq!(m.last().unwrap().end,160);
        assert!(m.iter().filter(|x|protected(x.start,x.end,&req.protected)).all(|x|x.shot_index.is_none()));
        assert!(m.iter().filter_map(|x|x.source_end_sample).all(|x|x<=96000));
        assert!(m.windows(2).all(|w|w[0].end==w[1].start));
    }
    #[test]fn stereo_texture_detects_frequency_and_energy(){
        let c=Clock::new(Rational{num:30,den:1}).unwrap();
        let pcm:Vec<_>=(0..48000).map(|i|{let x=(std::f64::consts::TAU*220.*i as f64/48000.).sin() as f32*0.5;[x,-x]}).collect();
        let t=textures(&pcm,c,0,30,&Runner::default()).unwrap();
        assert_eq!(t.len(),1);assert!(t[0].energy>0.);assert!(t[0].bands[1]>0.8);
    }
    #[test]fn distinct_accents_support_four_beat_group(){
        let hits:Vec<_>=(1..=24).map(|i|(i*15,if (i-1)%4==0{20.}else{5.})).collect();
        let a=adaptive::analyze(&hits,Rational{num:30,den:1},0,380,&[],Options::default(),&Runner::default()).unwrap();
        let m=meter(&a.events).unwrap();assert_eq!(m.beats,4);assert_eq!(m.phase,0);
    }
    #[test]fn equal_accents_abstain_from_meter(){
        let hits:Vec<_>=(1..20).map(|i|(i*15,5.)).collect();
        let a=adaptive::analyze(&hits,Rational{num:30,den:1},0,310,&[],Options::default(),&Runner::default()).unwrap();
        assert!(meter(&a.events).is_none());
    }
}


/// EXP-P2: explicit selection of Rhythm Director segments to place on a
/// non-magnetic video lane. Policies are explicit and never implicit:
/// `Reject` places a batch on free space, `Insert` ripples the selected
/// segments open (shifting the target and named sync tracks),
/// `Overwrite` clears each segment's interval on the target. Multi-
/// segment Insert semantics: contiguous runs of segments insert as one
/// block at the run start; material between runs keeps its content and
/// shifts by the runs before it, so a segment's final start is its
/// montage start plus the total duration of earlier runs. Linked audio
/// is placed only
/// when the selection names a dialogue track; an audio-bearing asset
/// without one is rejected rather than silently muted. Transitions are
/// opt-in and validated against real source handles. Variable speed
/// still requires a separately verified derivative. The whole batch is
/// one reversible journal transaction behind the approval digest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacementPolicy {
    #[default]
    Reject,
    Insert,
    Overwrite,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacementSelection {
    pub target_track: String,
    pub segments: Vec<usize>,
    /// Dialogue lane for linked audio. Required when any selected asset
    /// carries audio; silent assets in a mixed batch place video only.
    #[serde(default)]
    pub dialogue_track: Option<String>,
    #[serde(default)]
    pub policy: PlacementPolicy,
    /// Extra video/dialogue lanes shifted with an `Insert` ripple.
    #[serde(default)]
    pub sync_tracks: Vec<String>,
    /// Apply the director's transition at each adjacent segment junction.
    #[serde(default)]
    pub transitions: bool,
}
#[derive(Serialize)]
pub struct PlacementPreview {
    pub approval_sha256: String,
    pub mix_sha256: String,
    pub director_request_sha256: String,
    pub request: crate::commands::Request,
    pub impact: crate::commands::Impact,
}
fn placement_action(doc: &crate::migration::Document, assignments: &[Assignment],
                    selection: &PlacementSelection, prefix: &str, protected_ranges: &[[u64;2]],
                    transition_specs: &[(u64, Option<douno_linear_render::dissolve::Spec>)])
                    -> Result<crate::commands::Action> {
    use crate::commands::{self,Action,Edit};
    use crate::editorial_tools::{self,Policy,Resolved};
    use douno_core::project_v2::Role;
    if !(1..=64).contains(&selection.segments.len())
        || selection.segments.windows(2).any(|w|w[0]>=w[1]) {
        return Err(err("Select 1–64 distinct segments in chronological order"));
    }
    if selection.policy!=PlacementPolicy::Insert && !selection.sync_tracks.is_empty() {
        return Err(err("Sync tracks apply only to Insert placement"));
    }
    let target = doc.sequence.tracks.iter().find(|t|t.id==selection.target_track && t.role==Role::Video)
        .ok_or("Unknown video track")?;
    if editorial_tools::track_locked(doc,&target.id)
        || crate::organization::primary(doc)?.as_deref()==Some(target.id.as_str()) {
        return Err(err("Placement requires an unlocked non-magnetic video lane"));
    }
    if let Some(dialogue)=&selection.dialogue_track {
        let track=doc.sequence.tracks.iter().find(|t|&t.id==dialogue && t.role==Role::Dialogue)
            .ok_or("Unknown dialogue track")?;
        if editorial_tools::track_locked(doc,&track.id) {
            return Err(err("Placement dialogue lane is locked"));
        }
    }
    {
        let mut seen=BTreeSet::new();
        for id in &selection.sync_tracks {
            let track=doc.sequence.tracks.iter().find(|t|&t.id==id
                && matches!(t.role,Role::Video|Role::Dialogue)).ok_or("Unknown sync track")?;
            if !seen.insert(id) || id==&selection.target_track
                || editorial_tools::track_locked(doc,&track.id) {
                return Err(err("Sync tracks must be distinct, unlocked and not the target"));
            }
        }
    }
    let clock=Clock::new(doc.sequence.profile.fps)?;
    let mut ops=Vec::new();
    let mut plans:Vec<commands::Splice>=Vec::new();
    // id, final start, final end, si, so, asset, montage end
    let mut placed:Vec<(String,u64,u64,u64,u64,String,u64)>=Vec::new();
    let mut previous_end=0u64;
    // Insert ripple: offset accumulates whole runs of adjacent
    // segments; a new run starts where a gap separates segments.
    let mut run_offset=0u64;
    let mut run_duration=0u64;
    let mut prev_segment_end:Option<u64>=None;
    for &index in &selection.segments {
        let a=assignments.get(index).ok_or("Unknown montage segment")?;
        let asset_id=a.asset_id.as_ref().ok_or("Unassigned or protected segment")?;
        let (Some(si),Some(so))=(a.source_start_sample,a.source_end_sample) else {
            return Err(err("Missing verified source range"));
        };
        if a.shot_index.is_none() || a.start>=a.end || a.start<previous_end
            || a.end>u64::try_from(doc.sequence.frames)?
            || protected(a.start,a.end,protected_ranges) {
            return Err(err("Protected, unordered or out-of-range placement"));
        }
        previous_end=a.end;
        let duration=clock.span(a.start,a.end)?;
        if so.checked_sub(si)!=Some(duration) || a.speed.len()!=2
            || a.speed[0].frame!=a.start || a.speed[1].frame!=a.end
            || a.speed[0].source_offset_sample!=0 || a.speed[1].source_offset_sample!=duration
            || a.speed.iter().any(|k|k.rate_permille!=1000) {
            return Err(err("Variable speed placement requires a separately verified derivative"));
        }
        let asset=doc.sequence.assets.get(asset_id).ok_or("Source not registered")?;
        if crate::media_ingestion::is_audio(doc,asset_id)? {
            return Err(err("Audio-only media is not a visual shot"));
        }
        if asset.audio && selection.dialogue_track.is_none() {
            return Err(err("Asset carries audio: name a dialogue track for linked placement"));
        }
        if asset.available_samples.is_none_or(|n|i64::try_from(so).map_or(true,|so|so>n)) {
            return Err(err("Placement exceeds verified source handles"));
        }
        if selection.policy==PlacementPolicy::Insert
            && prev_segment_end.is_some_and(|e|a.start>e) {
            run_offset+=run_duration;
            run_duration=0;
        }
        if selection.policy==PlacementPolicy::Insert {
            run_duration+=a.end-a.start;
        }
        let final_start=if selection.policy==PlacementPolicy::Insert {
            a.start+run_offset
        } else { a.start };
        let final_end=final_start+(a.end-a.start);
        let (start,end)=(i64::try_from(final_start)?,i64::try_from(final_end)?);
        let overlaps=|t:&douno_core::project_v2::Track|
            t.items.iter().any(|i|i.timeline.start.ticks<end && i.timeline.end_exclusive.ticks>start);
        if selection.policy==PlacementPolicy::Reject && overlaps(target) {
            return Err(err("Placement would intersect existing target media"));
        }
        // Existing dialogue is protected in final coordinates: only the
        // named dialogue lane may receive linked audio, and only where
        // it is free. Dialogue on a sync track ripples with the insert
        // (the splice itself rejects independent audio crossing an
        // insertion point or linked audio whose video is not synced);
        // dialogue anywhere else must not intersect the final interval.
        for t in doc.sequence.tracks.iter().filter(|t|t.role==Role::Dialogue) {
            let rippled=selection.policy==PlacementPolicy::Insert
                && selection.sync_tracks.iter().any(|id|id==&t.id);
            if rippled {
                continue;
            }
            if Some(&t.id)==selection.dialogue_track.as_ref() {
                if asset.audio && overlaps(t) {
                    return Err(err("Linked audio would intersect existing dialogue"));
                }
            } else if overlaps(t) {
                return Err(err("Placement would intersect existing dialogue"));
            }
        }
        let policy=match selection.policy{
            PlacementPolicy::Reject=>Policy::Reject,
            PlacementPolicy::Insert=>Policy::Insert,
            PlacementPolicy::Overwrite=>Policy::Overwrite,
        };
        let dialogue=asset.audio.then(||selection.dialogue_track.clone()).flatten();
        let id=format!("{prefix}:{index}");
        if selection.policy!=PlacementPolicy::Reject && selection.segments.len()>1 {
            // One SpliceBatch transaction: plans in final coordinates,
            // applied in order so each run opens its own gap.
            plans.push(commands::Splice{
                id:id.clone(),asset:asset_id.clone(),track:target.id.clone(),
                dialogue,at:start,frames:end-start,
                source_start:si.try_into()?,
                sync:(selection.policy==PlacementPolicy::Insert)
                    .then(||selection.sync_tracks.clone())});
        } else {
            let action=editorial_tools::placement(doc,id.clone(),asset_id.clone(),
                target.id.clone(),dialogue,selection.sync_tracks.clone(),policy,Resolved{
                    source_in:si.try_into()?,source_out:so.try_into()?,timeline_in:start,timeline_out:end})?;
            let Action::Edit{ops: individual}=action else {return Err(err("Expected native placement edit"));};
            ops.extend(individual);
        }
        placed.push((id,final_start,final_end,si,so,asset_id.clone(),a.end));
        prev_segment_end=Some(a.end);
    }
    if !plans.is_empty() {
        ops.push(Edit::SpliceBatch{plans});
    }
    if selection.transitions {
        let mut junctions=0usize;
        for pair in placed.windows(2) {
            let (left,right)=(&pair[0],&pair[1]);
            if left.2!=right.1 { continue; }
            junctions+=1;
            let cut=left.2;
            let montage_cut=left.6;
            // Director suggestion for this cut; a junction the director
            // did not propose gets the default dissolve, a proposed hard
            // cut stays a hard cut.
            let spec=match transition_specs.iter().find(|(f,_)|*f==montage_cut) {
                Some((_,spec))=>*spec,
                None=>Some(douno_linear_render::dissolve::Spec::default()),
            };
            let Some(spec)=spec else { continue };
            if !spec.valid() || !crate::transitions::exportable(spec) {
                return Err(err("Invalid transition specification"));
            }
            let (tail,head)=spec.handles();
            if head>left.2-left.1 || tail>right.2-right.1 {
                return Err(err("Transition exceeds placed segment duration"));
            }
            // Real handles: outgoing post-roll and incoming pre-roll in
            // exact 48 kHz samples, checked before anything is published.
            let post=clock.span(cut,cut+tail)?;
            let pre=clock.span(cut-head,cut)?;
            let available=|asset:&str|doc.sequence.assets.get(asset)
                .and_then(|a|a.available_samples).unwrap_or(0);
            if i64::try_from(left.4+post).map_or(true,|n|n>available(&left.5))
                || right.3<pre {
                return Err(err("Insufficient source handles for transition"));
            }
            ops.push(Edit::SetTransition{a:left.0.clone(),b:right.0.clone(),spec:Some(spec),morph:None});
        }
        if junctions==0 {
            return Err(err("Transitions require an adjacent segment pair"));
        }
    }
    // All selected placements must pass native validation together.
    commands::apply(doc,&ops)?;
    Ok(Action::Edit{ops})
}
fn verify_selected_media(doc: &crate::migration::Document, assignments: &[Assignment],
                         selection: &PlacementSelection, r: &Runner) -> Result<()> {
    let records=crate::media_ingestion::list(doc)?;
    let mut seen=BTreeSet::new();
    for &i in &selection.segments {
        r.check()?;
        let id=assignments.get(i).and_then(|a|a.asset_id.as_ref()).ok_or("Missing placement asset")?;
        if !seen.insert(id) {continue;}
        let record=records.get(id).ok_or("Placement requires a verified imported media record")?;
        if &record.media_sha256!=id || crate::hash(Path::new(&record.media_path))?!=*id {
            return Err(err("Placement media changed or digest mismatch"));
        }
    }
    Ok(())
}
/// Re-run direction against the exact current document and mix, then expose
/// the native journal's before/after geometry. No event is published here.
pub fn placement_preview(j:&Path, cache:&Path, start:u64, end:u64,
                         mix:&crate::sequence_audio::Mix, req:&Request,
                         selection:&PlacementSelection, r:&Runner) -> Result<PlacementPreview> {
    let d=review(j,cache,start,end,mix,req,r)?;
    let v=crate::commands::view(j)?;
    if v.status.revision!=d.rhythm.revision || v.status.document_sha256!=d.rhythm.document_sha256 {
        return Err(err("Timeline changed before placement preview"));
    }
    let identity=crate::key(&(d.rhythm.revision,&d.rhythm.document_sha256,&d.mix_sha256,
                             &d.request_sha256,selection))?;
    let specs:Vec<(u64,Option<douno_linear_render::dissolve::Spec>)>=d.rhythm.analysis.cuts.iter()
        .map(|c|{
            let preferred=d.preferred_styles.iter().find(|(f,_)|*f==c.frame).map(|(_,s)|*s);
            (c.frame,if preferred==Some(Style::Cut){None}else{c.transition})
        }).collect();
    let action=placement_action(&v.document,&d.montage,selection,&format!("rhythm-{}",&identity[..20]),&req.protected,&specs)?;
    verify_selected_media(&v.document,&d.montage,selection,r)?;
    let request=crate::commands::Request{expected_revision:v.status.revision,
        request_id:format!("rhythm-place:{identity}"),change:action};
    let impact=crate::commands::preview_impact(j,&request)?;
    let approval_sha256=crate::key(&(&request,&impact.receipt,&d.mix_sha256,&d.request_sha256))?;
    Ok(PlacementPreview{approval_sha256,mix_sha256:d.mix_sha256,
        director_request_sha256:d.request_sha256,request,impact})
}
/// Explicit approval of the exact preview digest. Recompute rather than
/// trusting a caller-supplied action or stale montage report.
pub fn placement_commit(j:&Path,cache:&Path,start:u64,end:u64,mix:&crate::sequence_audio::Mix,
                        req:&Request,selection:&PlacementSelection,approval:&str,r:&Runner)
                        ->Result<crate::commands::Receipt> {
    let p=placement_preview(j,cache,start,end,mix,req,selection,r)?;
    if p.approval_sha256!=approval {return Err(err("Placement changed; review the new preview"));}
    r.check()?;
    crate::commands::commit(j,p.request)
}

#[cfg(test)]
mod placement_tests {
    use super::*;
    use crate::{commands::{self,Action,Edit},media_ingestion::{self,Kind,Record}};
    fn fixture_audio(has_audio:bool)->(crate::migration::Document,String) {
        let (mut doc,_)=crate::migration::new_sequence("16:9").unwrap();
        let id="a".repeat(64);
        let path=std::env::temp_dir().join("edit-placement-test.mov").to_string_lossy().into_owned();
        media_ingestion::register(&mut doc,&Record{assumed_709:false,kind:Kind::Video,
            source_path:path.clone(),source_sha256:id.clone(),media_path:path,
            media_sha256:id.clone(),frames:90,has_audio}).unwrap();
        let d=commands::apply(&doc,&[Edit::InsertMedia{id:"base".into(),asset:id.clone(),
            video_track:"V1".into(),dialogue_track:has_audio.then(||"A1".into()),
            start_frame:0,frames:30,source_start:0}]).unwrap();
        (d,id)
    }
    fn fixture()->(crate::migration::Document,String) { fixture_audio(false) }
    fn assignment_at(id:&str,start:u64,end:u64,si:u64)->Assignment {
        let duration=(end-start)*1600;
        Assignment{start,end,shot_index:Some(0),asset_id:Some(id.into()),
            source_start_sample:Some(si),source_end_sample:Some(si+duration),
            speed:vec![SpeedKnot{frame:start,rate_permille:1000,source_offset_sample:0},
                       SpeedKnot{frame:end,rate_permille:1000,source_offset_sample:duration}]}
    }
    fn assignment(id:&str,start:u64,end:u64)->Assignment { assignment_at(id,start,end,1600) }
    fn selected(track:&str,segments:Vec<usize>)->PlacementSelection {
        PlacementSelection{target_track:track.into(),segments,dialogue_track:None,
            policy:PlacementPolicy::Reject,sync_tracks:vec![],transitions:false}
    }
    fn place(doc:&crate::migration::Document,a:&[Assignment],sel:&PlacementSelection)
        ->Result<Vec<Edit>> {
        let Action::Edit{ops}=placement_action(doc,a,sel,"test",&[],&[])? else {
            return Err(err("expected edit"));};
        Ok(ops)
    }
    #[test]
    fn batch_uses_native_validator_and_leaves_original_unchanged() {
        let (doc,id)=fixture();
        let a=[assignment(&id,0,10),assignment(&id,10,20)];
        let ops=place(&doc,&a,&selected("V2",vec![0,1])).unwrap();
        assert_eq!(ops.len(),2);
        let after=commands::apply(&doc,&ops).unwrap();
        assert!(doc.sequence.tracks[1].items.is_empty());
        assert_eq!(after.sequence.tracks[1].items.len(),2);
        assert_eq!(after.sequence.tracks[0].items,doc.sequence.tracks[0].items);
    }
    #[test]
    fn rejects_protected_collision_retime_and_bad_handles() {
        let (doc,id)=fixture();
        let mut a=vec![assignment(&id,0,10)];
        assert!(place(&doc,&a,&selected("V1",vec![0])).is_err());
        assert!(placement_action(&doc,&a,&selected("V2",vec![0]),"t",&[[5,6]],&[]).is_err());
        assert!(place(&doc,&a,&selected("V2",vec![0,0])).is_err());
        a[0].speed[0].rate_permille=1250;
        assert!(place(&doc,&a,&selected("V2",vec![0])).is_err());
        a[0]=assignment(&id,0,10);
        a[0].source_start_sample=Some(144000);
        a[0].source_end_sample=Some(160000);
        assert!(place(&doc,&a,&selected("V2",vec![0])).is_err());
    }
    #[test]
    fn linked_audio_requires_named_dialogue_lane() {
        // Base clip carries linked dialogue on A1 over [0,30).
        let (doc,id)=fixture_audio(true);
        let a=[assignment(&id,0,10)];
        // No dialogue lane named: never silently mute the asset.
        assert!(place(&doc,&a,&selected("V2",vec![0])).is_err());
        // Named lane occupied by existing dialogue: collision.
        let mut sel=selected("V2",vec![0]); sel.dialogue_track=Some("A1".into());
        assert!(place(&doc,&a,&sel).is_err());
        // Free lane A2, but existing dialogue on A1 is still protected.
        sel.dialogue_track=Some("A2".into());
        assert!(place(&doc,&a,&sel).is_err());
        // Beyond the base dialogue the same placement links cleanly:
        // extend the sequence first with a silent-range base extension.
        let doc=commands::apply(&doc,&[Edit::InsertMedia{id:"tail".into(),asset:id.clone(),
            video_track:"V1".into(),dialogue_track:None,start_frame:30,frames:30,
            source_start:48000}]).unwrap();
        let a=[assignment_at(&id,30,40,48000)];
        let ops=place(&doc,&a,&sel).unwrap();
        let after=commands::apply(&doc,&ops).unwrap();
        let v2=&after.sequence.tracks.iter().find(|t|t.id=="V2").unwrap().items;
        let a2=&after.sequence.tracks.iter().find(|t|t.id=="A2").unwrap().items;
        assert_eq!(v2.len(),1); assert_eq!(a2.len(),1);
        assert_eq!(a2[0].id,format!("a:{}",v2[0].id));
        assert_eq!(v2[0].linked_group,a2[0].linked_group);
        assert!(v2[0].linked_group.is_some());
        assert_eq!(v2[0].timeline,a2[0].timeline);
        assert_eq!(v2[0].source_range,a2[0].source_range);
    }
    #[test]
    fn transitions_validate_real_handles() {
        let (doc,id)=fixture();
        // Default dissolve: 10 frames centered, 5 head + 5 tail handles.
        let mut sel=selected("V2",vec![0,1]); sel.transitions=true;
        // Incoming pre-roll is only 1600 samples < 8000 needed.
        let a=[assignment(&id,0,10),assignment(&id,10,20)];
        assert!(place(&doc,&a,&sel).is_err());
        // With real handles on both sides the junction is placed.
        let a=[assignment_at(&id,0,10,16000),assignment_at(&id,10,20,48000)];
        let ops=place(&doc,&a,&sel).unwrap();
        assert_eq!(ops.len(),3);
        let after=commands::apply(&doc,&ops).unwrap();
        let cuts=crate::transitions::cuts(&after).unwrap();
        assert_eq!(cuts.len(),1);
        let corte=cuts.values().next().unwrap();
        assert_eq!(corte.b,"test:1"); assert_eq!(corte.spec.duration,10);
        // Non-adjacent segments have no junction to transition.
        let a=[assignment_at(&id,0,10,16000),assignment_at(&id,20,30,48000)];
        assert!(place(&doc,&a,&sel).is_err());
        // A director hard cut at the junction stays a hard cut.
        let a=[assignment_at(&id,0,10,16000),assignment_at(&id,10,20,48000)];
        let Action::Edit{ops}=placement_action(&doc,&a,&sel,"test",&[],&[(10,None)]).unwrap()
            else {panic!("expected edit");};
        assert_eq!(ops.len(),2);
    }
    #[test]
    fn insert_ripples_and_overwrite_clears_one_segment() {
        let (doc,id)=fixture();
        // Occupy V2 [10,20) so ripple/overwrite have something to move.
        let doc=commands::apply(&doc,&[Edit::InsertMedia{id:"old".into(),asset:id.clone(),
            video_track:"V2".into(),dialogue_track:None,start_frame:10,frames:10,
            source_start:0}]).unwrap();
        let a=[assignment(&id,0,10)];
        let mut sel=selected("V2",vec![0]);
        sel.policy=PlacementPolicy::Insert; sel.sync_tracks=vec!["V1".into()];
        let ops=place(&doc,&a,&sel).unwrap();
        let after=commands::apply(&doc,&ops).unwrap();
        let span=|doc:&crate::migration::Document,track:&str,id:&str|{
            let i=doc.sequence.tracks.iter().find(|t|t.id==track).unwrap()
                .items.iter().find(|i|i.id==id).unwrap();
            (i.timeline.start.ticks,i.timeline.end_exclusive.ticks)};
        assert_eq!(span(&after,"V2","test:0"),(0,10));
        assert_eq!(span(&after,"V2","old"),(20,30));
        assert_eq!(span(&after,"V1","base"),(10,40));
        // Overwrite clears only the target interval, splitting neighbours.
        let a=[assignment(&id,5,15)];
        sel.policy=PlacementPolicy::Overwrite; sel.sync_tracks=vec![];
        let ops=place(&doc,&a,&sel).unwrap();
        let after=commands::apply(&doc,&ops).unwrap();
        let v2:Vec<_>=after.sequence.tracks.iter().find(|t|t.id=="V2").unwrap()
            .items.iter().map(|i|(i.timeline.start.ticks,i.timeline.end_exclusive.ticks)).collect();
        assert_eq!(v2,vec![(5,15),(15,20)]);
        assert_eq!(span(&after,"V1","base"),(0,30));
    }
    #[test]
    fn selection_json_backward_compatible() {
        let old:PlacementSelection=serde_json::from_str(
            r#"{"target_track":"V2","segments":[0,2]}"#).unwrap();
        assert_eq!(old.policy,PlacementPolicy::Reject);
        assert!(old.dialogue_track.is_none()&&!old.transitions);
        let new:PlacementSelection=serde_json::from_str(
            r#"{"target_track":"V2","segments":[0],"dialogue_track":"A2","policy":"insert","sync_tracks":["V1"],"transitions":true}"#).unwrap();
        assert_eq!(new.policy,PlacementPolicy::Insert);
    }

    fn span_of(doc:&crate::migration::Document,track:&str,id:&str)->(i64,i64){
        let i=doc.sequence.tracks.iter().find(|t|t.id==track).unwrap()
            .items.iter().find(|i|i.id==id).unwrap();
        (i.timeline.start.ticks,i.timeline.end_exclusive.ticks)
    }
    fn spans_of(doc:&crate::migration::Document,track:&str)->Vec<(String,i64,i64)>{
        let mut v:Vec<_>=doc.sequence.tracks.iter().find(|t|t.id==track).unwrap()
            .items.iter().map(|i|(i.id.clone(),i.timeline.start.ticks,i.timeline.end_exclusive.ticks)).collect();
        v.sort_by_key(|(_,start,_)|*start);
        v
    }
    #[test]
    fn multi_insert_adjacent_run_and_gap_run() {
        let (doc,id)=fixture();
        let doc=commands::apply(&doc,&[Edit::InsertMedia{id:"old".into(),asset:id.clone(),
            video_track:"V2".into(),dialogue_track:None,start_frame:10,frames:10,
            source_start:0}]).unwrap();
        // Adjacent run [0,10)+[10,20) inserts as one block at 0,
        // displacing old and the sync track by the whole run (20).
        let a=[assignment(&id,0,10),assignment(&id,10,20)];
        let mut sel=selected("V2",vec![0,1]);
        sel.policy=PlacementPolicy::Insert; sel.sync_tracks=vec!["V1".into()];
        let ops=place(&doc,&a,&sel).unwrap();
        assert_eq!(ops.len(),1);
        assert!(matches!(&ops[0],Edit::SpliceBatch{plans} if plans.len()==2));
        let after=commands::apply(&doc,&ops).unwrap();
        assert_eq!(span_of(&after,"V2","test:0"),(0,10));
        assert_eq!(span_of(&after,"V2","test:1"),(10,20));
        assert_eq!(span_of(&after,"V2","old"),(30,40));
        assert_eq!(span_of(&after,"V1","base"),(20,50));
        assert_eq!(after.sequence.frames,50);
        // Original document untouched (apply works on a copy; the
        // journal undo of this one transaction restores it exactly).
        assert_eq!(span_of(&doc,"V2","old"),(10,20));
        // Deterministic ops: the approval digest input is stable, and a
        // different selection produces different ops.
        assert_eq!(place(&doc,&a,&sel).unwrap(),ops);
        let mut other=sel.clone(); other.segments=vec![0];
        assert_ne!(place(&doc,&a,&other).unwrap(),ops);
        // The batch survives journal serialization round-trip.
        let json=serde_json::to_string(&ops).unwrap();
        let back:Vec<Edit>=serde_json::from_str(&json).unwrap();
        assert_eq!(back,ops);
        // Non-adjacent segments: material in the gap keeps its place
        // between them, shifted only by the first run.
        let a=[assignment(&id,0,10),assignment(&id,20,30)];
        let ops=place(&doc,&a,&sel).unwrap();
        let after=commands::apply(&doc,&ops).unwrap();
        assert_eq!(span_of(&after,"V2","test:0"),(0,10));
        assert_eq!(span_of(&after,"V2","old"),(20,30));
        assert_eq!(span_of(&after,"V2","test:1"),(30,40));
        // Sync base [0,30) shifts by run 1, then splits at the second
        // insertion point: [10,30) + [40,50).
        let base:Vec<_>=spans_of(&after,"V1").into_iter()
            .map(|(_,s,e)|(s,e)).collect();
        assert_eq!(base,vec![(10,30),(40,50)]);
        // Three segments, two runs: [0,10)+[10,20) and [25,30).
        let a=[assignment(&id,0,10),assignment(&id,10,20),assignment(&id,25,30)];
        let mut sel3=sel.clone(); sel3.segments=vec![0,1,2];
        let ops=place(&doc,&a,&sel3).unwrap();
        let after=commands::apply(&doc,&ops).unwrap();
        assert_eq!(span_of(&after,"V2","test:0"),(0,10));
        assert_eq!(span_of(&after,"V2","test:1"),(10,20));
        // Third segment final start = 25 + first run duration 20.
        assert_eq!(span_of(&after,"V2","test:2"),(45,50));
        assert_eq!(span_of(&after,"V2","old"),(30,40));
    }
    #[test]
    fn multi_overwrite_clears_each_interval() {
        let (doc,id)=fixture();
        let doc=commands::apply(&doc,&[Edit::InsertMedia{id:"old".into(),asset:id.clone(),
            video_track:"V2".into(),dialogue_track:None,start_frame:10,frames:10,
            source_start:0}]).unwrap();
        let a=[assignment(&id,5,15),assignment(&id,15,25)];
        let mut sel=selected("V2",vec![0,1]);
        sel.policy=PlacementPolicy::Overwrite;
        let ops=place(&doc,&a,&sel).unwrap();
        assert!(matches!(&ops[0],Edit::SpliceBatch{plans} if plans.len()==2
            && plans.iter().all(|p|p.sync.is_none())));
        let after=commands::apply(&doc,&ops).unwrap();
        assert_eq!(spans_of(&after,"V2"),
            vec![("test:0".to_string(),5,15),("test:1".to_string(),15,25)]);
        assert_eq!(span_of(&after,"V1","base"),(0,30));
        assert_eq!(after.sequence.frames,30);
        // Sync tracks with overwrite are still rejected.
        sel.sync_tracks=vec!["V1".into()];
        assert!(place(&doc,&a,&sel).is_err());
    }
    #[test]
    fn multi_insert_linked_dialogue_and_protection() {
        // Base carries linked dialogue on A1 over [0,30); tail extends
        // the sequence to 60 without dialogue.
        let (doc,id)=fixture_audio(true);
        let doc=commands::apply(&doc,&[Edit::InsertMedia{id:"tail".into(),asset:id.clone(),
            video_track:"V1".into(),dialogue_track:None,start_frame:30,frames:30,
            source_start:48000}]).unwrap();
        let a=[assignment_at(&id,30,40,48000),assignment_at(&id,40,50,64000)];
        let mut sel=selected("V2",vec![0,1]);
        sel.policy=PlacementPolicy::Insert;
        sel.dialogue_track=Some("A2".into());
        sel.sync_tracks=vec!["V1".into()];
        let ops=place(&doc,&a,&sel).unwrap();
        let after=commands::apply(&doc,&ops).unwrap();
        assert_eq!(span_of(&after,"V2","test:0"),(30,40));
        assert_eq!(span_of(&after,"V2","test:1"),(40,50));
        // Linked audio follows each segment on A2, same groups.
        for seg in ["test:0","test:1"] {
            let v=after.sequence.tracks.iter().find(|t|t.id=="V2").unwrap()
                .items.iter().find(|i|i.id==seg).unwrap();
            let audio_id=format!("a:{seg}");
            let au=after.sequence.tracks.iter().find(|t|t.id=="A2").unwrap()
                .items.iter().find(|i|i.id==audio_id).unwrap();
            assert_eq!(v.timeline,au.timeline);
            assert_eq!(v.linked_group,au.linked_group);
            assert!(v.linked_group.is_some());
        }
        // Existing dialogue on A1 is not synced and not intersected.
        assert_eq!(spans_of(&after,"A1").len(),1);
        assert_eq!(span_of(&after,"A1","a:base"),(0,30));
        // Segments whose final interval intersects protected dialogue
        // on a non-sync track are rejected before anything publishes.
        let a=[assignment_at(&id,20,30,48000),assignment_at(&id,30,40,64000)];
        assert!(place(&doc,&a,&sel).is_err());
        // Without a dialogue lane, audio-bearing segments still refuse.
        let mut sel2=sel.clone(); sel2.dialogue_track=None;
        let a=[assignment_at(&id,30,40,48000),assignment_at(&id,40,50,64000)];
        assert!(place(&doc,&a,&sel2).is_err());
    }
    #[test]
    fn multi_insert_transitions_and_handles() {
        let (doc,id)=fixture();
        let mut sel=selected("V2",vec![0,1]);
        sel.policy=PlacementPolicy::Insert;
        sel.sync_tracks=vec!["V1".into()];
        sel.transitions=true;
        // Insufficient incoming pre-roll rejects the whole batch.
        let a=[assignment(&id,0,10),assignment(&id,10,20)];
        assert!(place(&doc,&a,&sel).is_err());
        // With real handles: one batch op plus the transition, segments
        // adjacent in final coordinates, cut registered between them.
        let a=[assignment_at(&id,0,10,16000),assignment_at(&id,10,20,48000)];
        let ops=place(&doc,&a,&sel).unwrap();
        assert_eq!(ops.len(),2);
        assert!(matches!(&ops[0],Edit::SpliceBatch{..}));
        assert!(matches!(&ops[1],Edit::SetTransition{..}));
        let after=commands::apply(&doc,&ops).unwrap();
        assert_eq!(span_of(&after,"V2","test:0"),(0,10));
        assert_eq!(span_of(&after,"V2","test:1"),(10,20));
        let cuts=crate::transitions::cuts(&after).unwrap();
        assert_eq!(cuts.len(),1);
        // A director hard cut at the montage junction stays hard.
        let Action::Edit{ops}=placement_action(&doc,&a,&sel,"test",&[],&[(10,None)]).unwrap()
            else {panic!("expected edit");};
        assert_eq!(ops.len(),1);
    }
    #[test]
    fn splice_batch_validation() {
        let (doc,id)=fixture();
        let plan=|id:&str,at:i64,sync:Option<Vec<String>>|commands::Splice{
            id:id.into(),asset:id_asset(&doc),track:"V2".into(),dialogue:None,
            at,frames:10,source_start:0,sync};
        fn id_asset(doc:&crate::migration::Document)->String{
            doc.sequence.assets.keys().next().unwrap().clone()
        }
        let _=id;
        // Mixed sync policies, non-increasing positions, duplicate ids
        // and empty batches are rejected as a whole.
        assert!(commands::apply(&doc,&[Edit::SpliceBatch{plans:vec![
            plan("x",0,Some(vec![])),plan("y",10,None)]}]).is_err());
        assert!(commands::apply(&doc,&[Edit::SpliceBatch{plans:vec![
            plan("x",10,Some(vec![])),plan("y",10,Some(vec![]))]}]).is_err());
        assert!(commands::apply(&doc,&[Edit::SpliceBatch{plans:vec![
            plan("x",0,Some(vec![])),plan("x",10,Some(vec![]))]}]).is_err());
        assert!(commands::apply(&doc,&[Edit::SpliceBatch{plans:vec![]}]).is_err());
        // A batch followed by anything but SetTransition is not a
        // transaction.
        assert!(commands::apply(&doc,&[
            Edit::SpliceBatch{plans:vec![plan("x",0,Some(vec![]))]},
            Edit::RemoveMedia{id:"base".into()}]).is_err());
    }

    #[test]
    fn multi_insert_journal_commit_undo_redo_exact() {
        // One SpliceBatch request through the journal: preview impact,
        // commit, undo restores the exact prior document, redo the
        // exact posterior. A stale expected revision publishes nothing
        // (the same guard the approval digest recomputation relies on).
        let r=Runner::default();
        let stage=crate::Temp::new(&std::env::temp_dir()).unwrap();
        let source=stage.0.join("source.mov");
        r.ff(crate::ss(&["-f","lavfi","-i","testsrc2=size=320x180:rate=30:duration=4",
            "-vf","setsar=1,format=yuv420p",
            "-c:v","libx264","-preset","ultrafast","-crf","18",
            "-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709",
            "-color_range","tv","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709",
            "-video_track_timescale","48000","-use_editlist","0","-an",
            &crate::strpath(&source).unwrap()]),None,false).unwrap();
        let journal=stage.0.join("journal");
        commands::create(&journal,"16:9").unwrap();
        let imported=media_ingestion::ingest(&journal,&source,Kind::Video,0,0,
            "multi:ingest".into(),&r).unwrap();
        let asset=imported["asset"].as_str().unwrap().to_string();
        let mut revision=commands::view(&journal).unwrap().status.revision;
        let mut commit=|change:Action,id:&str|{
            let receipt=commands::commit(&journal,commands::Request{
                expected_revision:revision,request_id:id.into(),change}).unwrap();
            revision=receipt.revision;
            receipt
        };
        commit(Action::Edit{ops:vec![Edit::InsertMedia{id:"base".into(),asset:asset.clone(),
            video_track:"V1".into(),dialogue_track:None,start_frame:0,frames:30,
            source_start:0}]},"multi:base");
        commit(Action::Edit{ops:vec![Edit::InsertMedia{id:"old".into(),asset:asset.clone(),
            video_track:"V2".into(),dialogue_track:None,start_frame:10,frames:10,
            source_start:0}]},"multi:old");
        let before=commands::view(&journal).unwrap();
        assert_eq!(before.status.revision,revision);
        let a=[assignment(&asset,0,10),assignment(&asset,10,20)];
        let mut sel=selected("V2",vec![0,1]);
        sel.policy=PlacementPolicy::Insert;
        sel.sync_tracks=vec!["V1".into()];
        let ops=place(&before.document,&a,&sel).unwrap();
        let request=commands::Request{expected_revision:revision,
            request_id:"multi:ripple".into(),change:Action::Edit{ops}};
        let impact=commands::preview_impact(&journal,&request).unwrap();
        assert_eq!((impact.before_frames,impact.after_frames),(30,50));
        // Stale revision: nothing publishes.
        let stale=commands::Request{expected_revision:revision+9,
            request_id:"multi:stale".into(),change:request.change.clone()};
        assert!(commands::commit(&journal,stale).is_err());
        assert_eq!(commands::view(&journal).unwrap().status.revision,revision);
        let receipt=commands::commit(&journal,request).unwrap();
        assert_eq!(receipt.revision,revision+1);
        let after=commands::view(&journal).unwrap();
        assert_eq!(span_of(&after.document,"V2","old"),(30,40));
        assert_eq!(span_of(&after.document,"V1","base"),(20,50));
        commands::commit(&journal,commands::Request{
            expected_revision:receipt.revision,request_id:"multi:undo".into(),
            change:Action::Undo}).unwrap();
        let undone=commands::view(&journal).unwrap();
        assert_eq!(undone.document,before.document);
        commands::commit(&journal,commands::Request{
            expected_revision:undone.status.revision,request_id:"multi:redo".into(),
            change:Action::Redo}).unwrap();
        let redone=commands::view(&journal).unwrap();
        assert_eq!(redone.document,after.document);
        assert_eq!(crate::hash(&source).unwrap(),asset);
    }
    /// Real-media fixture: generated source with audio, verified ingest,
    /// director preview behind an approval digest, linked-audio commit,
    /// wrong-digest rejection, and undo/redo of the whole placement.
    #[test]
    fn real_media_preview_commit_undo() {
        let r=Runner::default();
        let stage=crate::Temp::new(&std::env::temp_dir()).unwrap();
        let source=stage.0.join("source.mov");
        r.ff(crate::ss(&["-f","lavfi","-i","testsrc2=size=320x180:rate=30:duration=4",
            "-f","lavfi","-i","sine=frequency=440:sample_rate=48000:duration=4",
            "-map","0:v","-map","1:a","-vf","setsar=1,format=yuv420p",
            "-c:v","libx264","-preset","ultrafast","-crf","18",
            "-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709",
            "-color_range","tv","-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709",
            "-video_track_timescale","48000","-use_editlist","0",
            "-c:a","pcm_s16le","-ar","48000","-ac","2",
            &crate::strpath(&source).unwrap()]),None,false).unwrap();
        let journal=stage.0.join("journal");
        commands::create(&journal,"16:9").unwrap();
        let imported=media_ingestion::ingest(&journal,&source,Kind::Video,0,0,
            "ingest:fixture".into(),&r).unwrap();
        let asset=imported["asset"].as_str().unwrap().to_string();
        let frames=imported["media"]["frames"].as_u64().unwrap();
        assert!(frames>=90, "fixture frames {frames}");
        assert_eq!(imported["media"]["has_audio"],true);
        commands::commit(&journal,commands::Request{expected_revision:1,
            request_id:"fixture:base".into(),change:Action::Edit{ops:vec![
                Edit::InsertMedia{id:"base".into(),asset:asset.clone(),
                    video_track:"V1".into(),dialogue_track:None,
                    start_frame:0,frames:60,source_start:0}]}}).unwrap();
        let req=Request{protected:vec![],desired_tags:vec![],feedback:vec![],
            shots:vec![Shot{asset_id:asset.clone(),source_start_sample:0,
                source_end_sample:frames*1600,motion:0.5,energy:0.5,tags:vec![],
                allow_visual_retime:false}]};
        let mut sel=selected("V2",vec![0]);
        sel.dialogue_track=Some("A2".into());
        let cache=stage.0.join("mix-cache.raw");
        let mix=crate::sequence_audio::Mix::default();
        let preview=placement_preview(&journal,&cache,0,60,&mix,&req,&sel,&r).unwrap();
        assert_eq!(preview.approval_sha256.len(),64);
        let revision=commands::view(&journal).unwrap().status.revision;
        // A wrong digest publishes nothing.
        assert!(placement_commit(&journal,&cache,0,60,&mix,&req,&sel,
            &"0".repeat(64),&r).is_err());
        assert_eq!(commands::view(&journal).unwrap().status.revision,revision);
        let receipt=placement_commit(&journal,&cache,0,60,&mix,&req,&sel,
            &preview.approval_sha256,&r).unwrap();
        assert_eq!(receipt.revision,revision+1);
        let view=commands::view(&journal).unwrap();
        let items=|track:&str|view.document.sequence.tracks.iter()
            .find(|t|t.id==track).unwrap().items.len();
        assert_eq!(items("V2"),1);
        assert_eq!(items("A2"),1);
        // One undo reverses video and linked audio together; redo restores.
        commands::commit(&journal,commands::Request{expected_revision:receipt.revision,
            request_id:"fixture:undo".into(),change:Action::Undo}).unwrap();
        let view=commands::view(&journal).unwrap();
        assert!(view.document.sequence.tracks.iter()
            .filter(|t|t.id=="V2"||t.id=="A2").all(|t|t.items.is_empty()));
        commands::commit(&journal,commands::Request{
            expected_revision:view.status.revision,
            request_id:"fixture:redo".into(),change:Action::Redo}).unwrap();
        let view=commands::view(&journal).unwrap();
        assert_eq!(view.document.sequence.tracks.iter()
            .find(|t|t.id=="V2").unwrap().items.len(),1);
        // Original media untouched by the whole cycle.
        assert_eq!(crate::hash(&source).unwrap(),asset);
    }
}
