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
    let n=b-a;let base=clock.span(a,b)?;
    let available=shot.source_end_sample-shot.source_start_sample;
    let neutral=||vec![SpeedKnot{frame:a,rate_permille:1000,source_offset_sample:0},
        SpeedKnot{frame:b,rate_permille:1000,source_offset_sample:base}];
    if let Some((bpm,mid))=tempo.filter(|&(_,f)|shot.allow_visual_retime&&n>=4&&f>a&&f<b) {
        let peak=(1000.*(bpm/120.).clamp(0.8,1.3)+(energy-0.5)*200.).clamp(750.,1450.).round() as u32;
        // One shared sample-domain ramp; no independently rounded segment sums.
        let ramp=crate::timebase::SpeedRamp::new(clock,&[(a,1000),(mid,peak),(b,1000)])?;
        let x=ramp.coverage_through_frame(mid)?;let y=ramp.consumed_samples()?;
        if y<=available{return Ok(Some(vec![SpeedKnot{frame:a,rate_permille:1000,source_offset_sample:0},
            SpeedKnot{frame:mid,rate_permille:peak,source_offset_sample:x},SpeedKnot{frame:b,rate_permille:1000,source_offset_sample:y}]));}
    }
    Ok((base<=available).then(neutral))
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


/// EXP-P2: explicit selection of Rhythm Director segments to place on a free
/// non-magnetic video lane. No overwrite or implicit audio/retime in this stage.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacementSelection {
    pub target_track: String,
    pub segments: Vec<usize>,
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
                    selection: &PlacementSelection, prefix: &str, protected_ranges: &[[u64;2]])
                    -> Result<crate::commands::Action> {
    use crate::commands::{self,Action};
    use crate::editorial_tools::{self,Policy,Resolved};
    use douno_core::project_v2::Role;
    if !(1..=64).contains(&selection.segments.len())
        || selection.segments.windows(2).any(|w|w[0]>=w[1]) {
        return Err(err("Select 1–64 distinct segments in chronological order"));
    }
    let target = doc.sequence.tracks.iter().find(|t|t.id==selection.target_track && t.role==Role::Video)
        .ok_or("Unknown video track")?;
    if editorial_tools::track_locked(doc,&target.id)
        || crate::organization::primary(doc)?.as_deref()==Some(target.id.as_str()) {
        return Err(err("Placement requires an unlocked non-magnetic video lane"));
    }
    let clock=Clock::new(doc.sequence.profile.fps)?;
    let mut ops=Vec::new();
    let mut previous_end=0u64;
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
        if asset.audio || crate::media_ingestion::is_audio(doc,asset_id)? {
            return Err(err("First placement route accepts silent visuals only"));
        }
        let (start,end)=(i64::try_from(a.start)?,i64::try_from(a.end)?);
        if target.items.iter().any(|i|i.timeline.start.ticks<end && i.timeline.end_exclusive.ticks>start)
            || doc.sequence.tracks.iter().filter(|t|t.role==Role::Dialogue)
                .flat_map(|t|&t.items).any(|i|i.timeline.start.ticks<end && i.timeline.end_exclusive.ticks>start) {
            return Err(err("Placement would intersect existing target media or dialogue"));
        }
        let action=editorial_tools::placement(doc,format!("{prefix}:{index}"),asset_id.clone(),
            target.id.clone(),None,vec![],Policy::Reject,Resolved{
                source_in:si.try_into()?,source_out:so.try_into()?,timeline_in:start,timeline_out:end})?;
        let Action::Edit{ops: individual}=action else {return Err(err("Expected native placement edit"));};
        ops.extend(individual);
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
    let action=placement_action(&v.document,&d.montage,selection,&format!("rhythm-{}",&identity[..20]),&req.protected)?;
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
    fn fixture()->(crate::migration::Document,String) {
        let (mut doc,_)=crate::migration::new_sequence("16:9").unwrap();
        let id="a".repeat(64);
        let path=std::env::temp_dir().join("edit-placement-test.mov").to_string_lossy().into_owned();
        media_ingestion::register(&mut doc,&Record{assumed_709:false,kind:Kind::Video,
            source_path:path.clone(),source_sha256:id.clone(),media_path:path,
            media_sha256:id.clone(),frames:90,has_audio:false}).unwrap();
        let d=commands::apply(&doc,&[Edit::InsertMedia{id:"base".into(),asset:id.clone(),
            video_track:"V1".into(),dialogue_track:None,start_frame:0,frames:30,source_start:0}]).unwrap();
        (d,id)
    }
    fn assignment(id:&str,start:u64,end:u64)->Assignment {
        let duration=(end-start)*1600;
        Assignment{start,end,shot_index:Some(0),asset_id:Some(id.into()),
            source_start_sample:Some(1600),source_end_sample:Some(1600+duration),
            speed:vec![SpeedKnot{frame:start,rate_permille:1000,source_offset_sample:0},
                       SpeedKnot{frame:end,rate_permille:1000,source_offset_sample:duration}]}
    }
    fn selected(track:&str,segments:Vec<usize>)->PlacementSelection {
        PlacementSelection{target_track:track.into(),segments}
    }
    #[test]
    fn batch_uses_native_validator_and_leaves_original_unchanged() {
        let (doc,id)=fixture();
        let a=[assignment(&id,0,10),assignment(&id,10,20)];
        let Action::Edit{ops}=placement_action(&doc,&a,&selected("V2",vec![0,1]),"test",&[]).unwrap()
            else {panic!("expected edit");};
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
        assert!(placement_action(&doc,&a,&selected("V1",vec![0]),"t",&[]).is_err());
        assert!(placement_action(&doc,&a,&selected("V2",vec![0]),"t",&[[5,6]]).is_err());
        assert!(placement_action(&doc,&a,&selected("V2",vec![0,0]),"t",&[]).is_err());
        a[0].speed[0].rate_permille=1250;
        assert!(placement_action(&doc,&a,&selected("V2",vec![0]),"t",&[]).is_err());
        a[0]=assignment(&id,0,10);
        a[0].source_start_sample=Some(144000);
        a[0].source_end_sample=Some(160000);
        assert!(placement_action(&doc,&a,&selected("V2",vec![0]),"t",&[]).is_err());
    }
}
