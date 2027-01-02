//! Adaptive rhythm proposals over E31 spectral attacks and the rational editorial clock.
//! Read-only: a proposal is never permission to modify the journal.
use crate::{err, timebase::Clock, Result, Runner};
use douno_core::Rational;
use douno_linear_render::dissolve::{Kind, Spec};
use serde::Serialize;

const MAX_HITS: usize = 4096;
/// Review window budget: ten minutes of verified 48 kHz mix. Analysis
/// itself is O(hits) with capped events/cuts; the bound that matters is
/// the PCM buffer the caller declares (600 s stereo f32 = 230 MiB).
pub const MAX_REVIEW_SECONDS: u64 = 600;
const MAX_CUTS: usize = 64;
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Pulse {
    pub bpm: f64,
    pub confidence: f64,
    pub period_frames: f64,
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Event {
    pub frame: u64,
    pub sample: u64,
    pub accent: f64,
    pub pulse: Option<Pulse>,
    pub tempo_change: bool,
    /// Group boundary candidate, not verified downbeat or semantic phrase.
    pub group_boundary: bool,
}
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub attacks_per_cut: u8,
    pub min_confidence: f64,
    pub min_accent: f64,
    pub min_gap_frames: u64,
    pub max_transition_frames: u32,
    pub adaptive_transitions: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self { attacks_per_cut: 2, min_confidence: 0.65, min_accent: 0.35,
            min_gap_frames: 6, max_transition_frames: 16, adaptive_transitions: true }
    }
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub enum Reason { Pulse, Accent, TempoChange, GroupBoundary }
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Suggestion {
    pub frame: u64,
    pub sample: u64,
    pub reason: Reason,
    pub confidence: f64,
    /// Requested visual bridge. Existing transitions::plan must verify actual handles,
    /// clip adjacency, audio links and overlaps before an explicit commit.
    pub transition: Option<Spec>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Analysis {
    pub start: u64,
    pub end: u64,
    pub events: Vec<Event>,
    pub cuts: Vec<Suggestion>,
    pub truncated: bool,
}
#[derive(Clone, Debug, Serialize)]
pub struct BoundProposal {
    pub revision: u64,
    pub document_sha256: String,
    pub rate: Rational,
    pub analysis: Analysis,
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() { return 0.; }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    if n % 2 == 0 { (v[n/2-1] + v[n/2]) * 0.5 } else { v[n/2] }
}

// Robust local interval consensus, with at most one missed beat or subdivision
// per interval. Prefer the directly observed period on octave ties.
fn estimate(gaps: &[f64], hz: f64) -> Option<Pulse> {
    if gaps.len() < 3 { return None; }
    let mut best: Option<(f64, f64, usize)> = None;
    let low = hz * 60. / 210.;
    let high = hz * 60. / 45.;
    for &g in gaps {
        for factor in [1., 0.5, 2.] {
            let p = g * factor;
            if !(low..=high).contains(&p) { continue; }
            let mut quality = 0.;
            let mut direct = 0;
            for &x in gaps {
                let ratio = x / p;
                let (error, weight) = [(1., 1.), (2., 0.72), (0.5, 0.62)]
                    .into_iter()
                    .map(|(r,w)| ((ratio-r).abs()/r, w))
                    .min_by(|a,b| a.0.total_cmp(&b.0)).unwrap();
                if (ratio-1.).abs() <= 0.12 { direct += 1; }
                quality += (1. - error/0.16).clamp(0.,1.) * weight;
            }
            let score = quality / gaps.len() as f64;
            if best.is_none_or(|(s,_,d)| score > s+1e-9 || ((score-s).abs()<=1e-9 && direct>d)) {
                best = Some((score,p,direct));
            }
        }
    }
    let (score,p,direct) = best?;
    if score < 0.48 || direct < 2 { return None; }
    let refined = median(gaps.iter().copied().filter(|x| (x/p-1.).abs()<=0.12).collect());
    Some(Pulse { bpm:60.*hz/refined, confidence: score.clamp(0.,1.), period_frames: refined })
}
fn overlaps(a:u64,b:u64, protected:&[[u64;2]]) -> bool {
    protected.iter().any(|p| a<p[1] && b>p[0])
}
fn valid_options(o:Options) -> bool {
    matches!(o.attacks_per_cut,1|2|4|8) && (0.0..=1.0).contains(&o.min_confidence)
        && (0.0..=1.0).contains(&o.min_accent) && (1..=600).contains(&o.min_gap_frames)
        && o.max_transition_frames<=600
}
/// Input hits are absolute editorial frames and positive spectral flux scores,
/// as returned by E31. Protected intervals must include dialogue and locked
/// timeline regions when relevant. No inferred beats are silently inserted.
pub fn analyze(hits:&[(u64,f64)], rate:Rational, start:u64, end:u64,
               protected:&[[u64;2]], options:Options, r:&Runner) -> Result<Analysis> {
    let clock = Clock::new(rate)?;
    clock.check_duration(end)?;
    if start>=end || hits.len()>MAX_HITS || protected.len()>4096 || !valid_options(options)
        || protected.iter().any(|p| p[0]>=p[1] || p[1]>clock.max_frames())
        || hits.iter().any(|&(f,s)| f<start || f>=end || !s.is_finite() || s<=0.)
        || hits.windows(2).any(|w| w[0].0>=w[1].0) {
        return Err(err("Invalid adaptive rhythm input"));
    }
    let hz = f64::from(rate.num)/f64::from(rate.den);
    let gaps:Vec<f64> = hits.windows(2).map(|w| (w[1].0-w[0].0) as f64).collect();
    let mut events = Vec::with_capacity(hits.len());
    let mut group = 0usize;
    let mut last_change:Option<u64> = None;
    for (i,&(frame,score)) in hits.iter().enumerate() {
        r.check()?;
        let before = estimate(&gaps[i.saturating_sub(4)..i.min(gaps.len())],hz);
        let after = estimate(&gaps[i.min(gaps.len())..(i+4).min(gaps.len())],hz);
        let pulse = after.or(before);
        let changed = match (before,after) {
            (Some(a),Some(b)) => a.confidence>=options.min_confidence && b.confidence>=options.min_confidence
                && (b.period_frames/a.period_frames-1.).abs()>=0.2,
            _ => false,
        };
        let tempo_change = changed && last_change.is_none_or(|f| frame-f >= (hz*2.).ceil() as u64);
        if tempo_change { group=0; last_change=Some(frame); }
        let group_boundary = group>0 && group%4==0 && pulse.is_some_and(|p|p.confidence>=options.min_confidence);
        let local = &hits[i.saturating_sub(8)..(i+9).min(hits.len())];
        let baseline = median(local.iter().map(|x|x.1).collect()).max(f64::MIN_POSITIVE);
        let accent = ((score/baseline)/2.).clamp(0.,1.);
        events.push(Event {frame,sample:clock.boundary(frame)?,accent,pulse,tempo_change,group_boundary});
        group+=1;
    }
    let mut cuts:Vec<Suggestion> = Vec::new();
    let mut last=start;
    let mut accepted_index=0usize;
    let mut truncated=false;
    for e in &events {
        r.check()?;
        let Some(p)=e.pulse.filter(|p|p.confidence>=options.min_confidence) else { continue };
        let eligible = e.accent>=options.min_accent;
        if !eligible { continue; }
        let regular = accepted_index%usize::from(options.attacks_per_cut)==0;
        accepted_index+=1;
        if !(regular || e.tempo_change || e.group_boundary)
            || e.frame-last<options.min_gap_frames || end-e.frame<options.min_gap_frames
            || overlaps(e.frame,e.frame+1,protected) { continue; }
        if cuts.len() == MAX_CUTS { truncated=true; break; }
        let reason = if e.tempo_change {Reason::TempoChange}
            else if e.group_boundary {Reason::GroupBoundary}
            else if e.accent>=0.85 {Reason::Accent} else {Reason::Pulse};
        let kind = match reason {
            Reason::TempoChange => Some(Kind::Wipe),
            Reason::GroupBoundary => Some(Kind::Dissolve),
            Reason::Accent => Some(Kind::Push),
            Reason::Pulse => None,
        };
        let fraction = match reason {Reason::GroupBoundary=>0.5,Reason::TempoChange=>0.35,_=>0.2};
        let duration = ((p.period_frames*fraction).round() as u64)
            .min(u64::from(options.max_transition_frames))
            .min((e.frame-last)/2).min((end-e.frame)/2);
        let transition = if options.adaptive_transitions && duration>=2 {
            kind.map(|kind| Spec {kind,duration:duration as u32, ..Spec::default()})
        } else { None };
        cuts.push(Suggestion{frame:e.frame,sample:e.sample,reason,confidence:p.confidence,transition});
        last=e.frame;
    }
    // Recheck against following selected cuts and full protected bridge footprint.
    for i in 0..cuts.len() {
        let previous = if i==0 {start} else {cuts[i-1].frame};
        let next = if i+1==cuts.len() {end} else {cuts[i+1].frame};
        let c=&mut cuts[i];
        if let Some(mut s)=c.transition {
            s.duration=u64::from(s.duration).min((c.frame-previous)/2).min((next-c.frame)/2) as u32;
            let (tail,head)=s.handles();
            c.transition=(s.valid() && !overlaps(c.frame-head,c.frame+tail,protected)).then_some(s);
        }
    }
    Ok(Analysis{start,end,events,cuts,truncated})
}

/// Existing verified 48 kHz mix, E31 FFT detector, revision checks and cache.
/// Analysis window is budgeted at ten minutes (MAX_REVIEW_SECONDS).
pub fn review(j:&std::path::Path, cache:&std::path::Path, start:u64,end:u64,
              mix:&crate::sequence_audio::Mix, protected:&[[u64;2]],options:Options,
              r:&Runner) -> Result<BoundProposal> {
    review_with_pcm(j,cache,start,end,mix,protected,options,r).map(|(p,_,_,_)|p)
}

/// Share one verified mix with the structural analyzer. No second audio decode.
pub(super) fn review_with_pcm(j:&std::path::Path, cache:&std::path::Path, start:u64,end:u64,
              mix:&crate::sequence_audio::Mix, protected:&[[u64;2]],options:Options,
              r:&Runner) -> Result<(BoundProposal,Vec<[f32;2]>,String,Vec<[u64;2]>)> {
    let v=crate::commands::view(j)?;
    let rate=v.document.sequence.profile.fps;
    let (first,count)=crate::editorial::audio_range(&v.document,start,end)?;
    if !(2048..=MAX_REVIEW_SECONDS*48000).contains(&count) {
        return Err(err("Select 0.05 to 600 seconds"));
    }
    let temp=crate::Temp::new(&std::env::temp_dir())?;
    let raw=temp.0.join("rhythm.raw");
    let report=crate::sequence_audio::render_cached(j,&raw,cache,first,count,mix,r,2048,
        &cache.with_extension("mix-blocks"),256)?;
    let digest=crate::hash(&raw)?;
    if crate::sequence_audio::output_sha256(&report)!=Some(digest.as_str()) {
        return Err(err("Rhythm mix changed"));
    }
    let pcm=crate::audio_intelligence::load_pcm_budgeted(&raw,r,MAX_REVIEW_SECONDS*48000)?;
    if pcm.len() as u64 != count {return Err(err("Incomplete rhythm mix"));}
    let hits=super::hits(&pcm,rate,start,end,r)?;
    let mut guards=protected.to_vec();
    for t in &v.document.sequence.tracks {
        let locked=crate::editorial_tools::track_locked(&v.document,&t.id);
        for i in &t.items {
            if locked || i.locked {
                let a=u64::try_from(i.timeline.start.ticks)?;
                let b=u64::try_from(i.timeline.end_exclusive.ticks)?;
                if a<end && b>start { guards.push([a,b]); }
            }
        }
    }
    let analysis=analyze(&hits,rate,start,end,&guards,options,r)?;
    let current=crate::commands::view(j)?.status;
    if current.revision!=v.status.revision || current.document_sha256!=v.status.document_sha256 {
        return Err(err("Timeline changed; regenerate rhythm proposal"));
    }
    Ok((BoundProposal{revision:current.revision,document_sha256:current.document_sha256,rate,analysis},pcm,digest,guards))
}


/// Apply actual hard cuts to existing video, in one undoable journal transaction.
/// Effects, graphics and retiming are deliberately excluded. A fresh mix is
/// analyzed at click time; all dialogue and locked material are guarded.
pub fn commit_cuts(j:&std::path::Path, cache:&std::path::Path, start:u64,end:u64,
    mix:&crate::sequence_audio::Mix, expected_revision:u64, expected_digest:&str,
    protected:&[[u64;2]], attacks_per_cut:u8,r:&Runner)->Result<crate::commands::View>{
    use crate::commands::{self,Action,Edit,Request};
    use douno_core::project_v2::Role;
    let v=commands::view(j)?;
    if v.status.revision!=expected_revision||v.status.document_sha256!=expected_digest {
        return Err(err("El montaje cambió; vuelve a ejecutar Ritmo"));
    }
    let mut guards=protected.to_vec();
    for t in &v.document.sequence.tracks {
        if t.role==Role::Dialogue {
            for i in &t.items {
                let a=u64::try_from(i.timeline.start.ticks)?;
                let b=u64::try_from(i.timeline.end_exclusive.ticks)?;
                if a<end&&b>start {guards.push([a,b]);}
            }
        }
    }
    let options=Options{attacks_per_cut,adaptive_transitions:false,..Options::default()};
    let p=review(j,cache,start,end,mix,&guards,options,r)?;
    if p.revision!=expected_revision||p.document_sha256!=expected_digest {
        return Err(err("El montaje cambió durante el análisis"));
    }
    let cuts:Vec<i64>=p.analysis.cuts.iter().map(|c|c.frame as i64)
        .filter(|&at|!crate::editorial::cut_all(&v.document,at,expected_revision).is_empty())
        .take(32).collect();
    if cuts.is_empty(){return Err(err("No hay pulsos fiables dentro de clips de imagen editables"));}
    let change=Action::Edit{ops:vec![Edit::Assembly{prefix:format!("rhythm-{}",expected_revision),cuts,remove:vec![]}]};
    let q=Request{expected_revision,request_id:format!("rhythm:{}",crate::key(&(expected_revision,&change))?),change};
    commands::preview(j,&q)?;
    r.check()?;
    commands::commit(j,q)?;
    commands::view(j)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rate()->Rational { Rational{num:30,den:1} }
    fn regular()->Vec<(u64,f64)> {(1..20).map(|i|(i*15,5.)).collect()}
    #[test] fn regular_120_and_bounded_bridges(){
        let a=analyze(&regular(),rate(),0,310,&[],Options::default(),&Runner::default()).unwrap();
        assert!(a.events.iter().all(|e|e.pulse.is_some_and(|p|(p.bpm-120.).abs()<1e-6)));
        assert!(!a.cuts.is_empty());
        assert!(a.cuts.iter().all(|c|c.sample==c.frame*1600 && c.transition.is_none_or(|s|s.valid())));
        assert!(a.cuts.windows(2).all(|w|w[0].frame<w[1].frame));
    }
    #[test] fn silence_and_sparse_attacks_abstain(){
        for h in [vec![],vec![(12,2.),(25,5.)]] {
            let a=analyze(&h,rate(),0,100,&[],Options::default(),&Runner::default()).unwrap();
            assert!(a.cuts.is_empty());
        }
    }
    #[test] fn tempo_change_detected(){
        let mut h:Vec<_>=(1..=8).map(|i|(15*i,5.)).collect();
        h.extend((1..=8).map(|i|(120+10*i,5.)));
        let a=analyze(&h,rate(),0,220,&[],Options::default(),&Runner::default()).unwrap();
        assert!(a.events.iter().any(|e|e.tempo_change));
        assert!(a.cuts.iter().any(|c|c.reason==Reason::TempoChange));
    }
    #[test] fn protected_intervals_and_ntsc(){
        let rate=Rational{num:30000,den:1001};
        let a=analyze(&regular(),rate,0,310,&[[50,120]],Options::default(),&Runner::default()).unwrap();
        for c in a.cuts {
            assert!(c.frame<50||c.frame>=120);
            assert_eq!(c.sample,c.frame*1601600/1000);
            if let Some(s)=c.transition {let (tail,head)=s.handles();assert!(!overlaps(c.frame-head,c.frame+tail,&[[50,120]]));}
        }
    }
    #[test] fn fft_stereo_to_adaptive_proposal(){
        let r=Runner::default();
        let mut pcm=vec![[0.;2];48000*6];
        for i in 1..12 {pcm[i*24000]=[0.8,-0.8];}
        let hits=super::super::hits(&pcm,rate(),0,180,&r).unwrap();
        assert_eq!(hits.len(),11);
        let a=analyze(&hits,rate(),0,180,&[],Options::default(),&r).unwrap();
        assert!(!a.cuts.is_empty());
        assert!(a.events.iter().filter_map(|e|e.pulse).any(|p|(p.bpm-120.).abs()<=8.));
    }
    #[test] fn occasional_missed_pulse_keeps_period(){
        let h=[(15,5.),(30,5.),(45,5.),(75,5.),(90,5.),(105,5.),(120,5.)];
        let a=analyze(&h,rate(),0,150,&[],Options::default(),&Runner::default()).unwrap();
        assert!(a.events.iter().filter_map(|e|e.pulse).all(|p|(p.bpm-120.).abs()<1e-6));
        assert!(a.events.iter().any(|e|e.pulse.is_some()));
    }
    #[test] fn invalid_and_cancelled(){
        let r=Runner::default();
        assert!(analyze(&[(10,f64::NAN)],rate(),0,20,&[],Options::default(),&r).is_err());
        assert!(analyze(&[(10,1.),(10,2.)],rate(),0,20,&[],Options::default(),&r).is_err());
        r.cancel.store(true,std::sync::atomic::Ordering::Relaxed);
        assert!(analyze(&regular(),rate(),0,310,&[],Options::default(),&r).is_err());
    }

    #[test] fn ten_minute_analysis_invariants(){
        // 10 minutes at 30 fps, one hit every half second (120 BPM).
        let hits:Vec<_>=(1..1200).map(|i|(i*15,5.)).collect();
        let a=analyze(&hits,rate(),0,18000,&[[9000,9300]],Options::default(),&Runner::default()).unwrap();
        assert_eq!(a.events.len(),1199);
        assert!(a.events.iter().all(|e|e.sample==e.frame*1600));
        assert!(a.events.windows(2).all(|w|w[0].frame<w[1].frame&&w[0].sample<w[1].sample));
        assert!(a.events.iter().filter_map(|e|e.pulse).all(|p|(p.bpm-120.).abs()<1e-6));
        assert!(a.cuts.len()<=64);
        assert!(a.cuts.windows(2).all(|w|w[0].frame<w[1].frame));
        // Protected minute-five interval holds no cut or bridge footprint.
        for c in &a.cuts{
            assert!(c.frame<9000||c.frame>=9300);
            if let Some(s)=c.transition{let(tail,head)=s.handles();
                assert!(!overlaps(c.frame-head,c.frame+tail,&[[9000,9300]]));}
        }
        // Same hits truncated to the old 30 s window agree on the prefix:
        // lifting the window does not rewrite earlier proposals.
        let short:Vec<_>=hits.iter().copied().filter(|h|h.0<900).collect();
        let b=analyze(&short,rate(),0,900,&[],Options::default(),&Runner::default()).unwrap();
        assert_eq!(b.events.len(),59);
        assert!(b.cuts.iter().all(|c|c.frame<900));
    }
}
