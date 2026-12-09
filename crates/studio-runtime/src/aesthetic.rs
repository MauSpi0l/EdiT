//! Reference-led aesthetic montage, using CYGNUS and the shared temporal contract.
//! Analysis is sampled on the existing CFR30 preview grid; source PTS/VFR is not certified.
use super::*;
use douno_core::semantic::{self,Aesthetic,Cue};
const W:usize=32;const H:usize=18;const RGB:usize=W*H*3;
const MAX_ANALYSIS:u64=3600;
#[derive(Clone,Debug)]
struct Visual{luma:Vec<f32>,motion:Vec<f32>,scene:Vec<f32>,cuts:Vec<u64>,spatial:Vec<spatial_evidence::Spatial>,composition:Vec<spatial_evidence::Analysis>}
fn analyze_rgb(bytes:&[u8])->Result<Visual>{
 if bytes.is_empty()||bytes.len()%RGB!=0||bytes.len()/RGB>MAX_ANALYSIS as usize{return Err(err("Visual analysis frame budget/alignment"))}
 let mut v=Visual{luma:vec![],motion:vec![],scene:vec![],cuts:vec![0],spatial:vec![],composition:vec![]};let mut prev=None;
 for f in bytes.chunks_exact(RGB){
 let y=f.chunks_exact(3).map(|p|(0.2126*p[0] as f32+0.7152*p[1] as f32+0.0722*p[2] as f32)/255.).sum::<f32>()/(W*H)as f32;
 let e=prev.and_then(|p|douno_audio_analysis::editorial::visual(p,f));
 v.spatial.push(spatial_evidence::describe(f,W,H).ok_or("Invalid spatial frame")?);v.composition.push(spatial_evidence::composition(f,W,H).ok_or("Invalid composition frame")?);v.luma.push(y);v.motion.push(e.map(|x|x.motion_proxy).unwrap_or(0.));v.scene.push(e.map(|x|x.scene).unwrap_or(0.));prev=Some(f);
 }
 // Compare against a local baseline; strong adjacent spikes are not silently classified as cuts.
 for i in 1..v.scene.len(){let a=i.saturating_sub(5);let b=(i+6).min(v.scene.len());let mut nearby:Vec<_>=(a..b).filter(|j|*j!=i).map(|j|v.scene[j]).collect();nearby.sort_by(f32::total_cmp);let median=nearby.get(nearby.len()/2).copied().unwrap_or(0.);
 let flash=i+1<v.scene.len()&&v.scene[i+1]>=0.45&&(v.luma[i-1]-v.luma[i+1]).abs()<0.04;
 if !flash&&v.scene[i]>=0.45&&v.scene[i]>=median*2.5&&i as u64-*v.cuts.last().unwrap()>=6&&v.scene.len()-i>=6{v.cuts.push(i as u64);}
 }
 v.cuts.push(v.scene.len() as u64);Ok(v)
}
fn decode(r:&Runner,s:&Shot)->Result<Visual>{
 if s.available>MAX_ANALYSIS{return Err(err("Aesthetic R1 analyzes at most 120 seconds per source"))}
 let temp=Temp::new(&env::temp_dir())?;let raw=temp.0.join("visual.rgb");
 r.ff(ss(&["-i",&s.path,"-map","0:v:0","-an","-sn","-dn","-vf","fps=30,scale=32:18:flags=area,format=rgb24","-frames:v",&s.available.to_string(),"-threads","1","-f","rawvideo",&strpath(&raw)?]),None,false)?;
 r.check()?;let len=fs::metadata(&raw)?.len();if len>MAX_ANALYSIS*RGB as u64{return Err(err("Visual analysis byte limit"))}
 let bytes=fs::read(raw)?;if hash(Path::new(&s.path))?!=s.sha256{return Err(err("Visual source changed during analysis"))}
 analyze_rgb(&bytes)
}
fn stats(v:&Visual,a:u64,b:u64)->(f32,f32){
 let a=a as usize;let b=b as usize;let n=(b-a).max(1)as f32;
 (v.luma[a..b].iter().sum::<f32>()/n,v.motion[a+1..b].iter().sum::<f32>()/(n-1.).max(1.))
}
fn space(v:&Visual,a:u64,b:u64)->spatial_evidence::Spatial{
 // At most 12 frames per candidate; deterministic temporal sampling.
 let n=b-a;let mut z=spatial_evidence::Spatial::default();let count=n.min(12);
 for i in 0..count{let q=v.spatial[(a+i*n/count)as usize];for k in 0..2{z.center[k]+=q.center[k]/count as f32;z.spread[k]+=q.spread[k]/count as f32;}for k in 0..3{z.rgb[k]+=q.rgb[k]/count as f32;}z.occupancy+=q.occupancy/count as f32;z.contrast+=q.contrast/count as f32;z.confidence+=q.confidence/count as f32;}z
}
fn composition_span(v:&Visual,a:u64,b:u64)->spatial_evidence::Composition{
 let n=b-a;let count=n.min(12);let mut out=spatial_evidence::Composition::default();
 for i in 0..count{out.add(&v.composition[(a+i*n/count)as usize].descriptor,1./count as f32)}out
}
fn boundary_difference(a:&Visual,af:u64,b:&Visual,bf:u64)->spatial_evidence::Differences{
 spatial_evidence::compare(&a.composition[af as usize].descriptor,&b.composition[bf as usize].descriptor)
}
fn boundaries(v:&Visual,p:&Aesthetic,cues:&[Cue])->(Vec<u64>,Vec<Value>){
 let mut out=vec![0];let mut report=vec![];let end=v.scene.len()as u64;
 // Each actual reference cut is a target; only interior cuts may shift by up to six CFR frames.
 for (idx,&f) in v.cuts.iter().enumerate().skip(1).take(v.cuts.len().saturating_sub(2)){
 let prev=*out.last().unwrap();let next=v.cuts[idx+1];let min=(p.min_ms*30/1000).max(6);
 let lo=prev+min.min(f-prev);let hi=next-min.min(next-f);
 let mut local:Vec<Cue>=cues.iter().filter(|c|c.sample.abs_diff(f*SPF)<=6*SPF).map(|c|{let at=((c.sample+SPF/2)/SPF).min(end-1)as usize;Cue{sample:c.sample,audio:c.audio,visual:v.scene[at],motion:(v.motion[at]*5.).clamp(0.,1.)}}).collect();
 let at=f as usize;local.push(Cue{sample:f*SPF,audio:0.,visual:v.scene[at],motion:(v.motion[at]*5.).clamp(0.,1.)});
 let best=semantic::snap(f*SPF,lo*SPF,hi*SPF,6*SPF,&local,&[],p);
 let picked=best.map(|b|((b.sample+SPF/2)/SPF).clamp(lo,hi)).unwrap_or(f);
 out.push(picked);report.push(json!({"reference_frame":f,"output_frame":picked,"offset_frames":picked as i64-f as i64,"evidence_score":best.map(|b|b.score)}));
 }
 out.push(end);(out,report)
}
/// Add bounded accent-driven cuts only for fast music-led profiles. Reference
/// statistics are mapped proportionally into each resulting subshot.
fn expand_bursts(base:&[u64],reference:&[u64],pulses:&[semantic::Pulse],p:&Aesthetic,strength:f32)->(Vec<u64>,Vec<(u64,u64)>,Vec<u64>){
 let mut cuts=vec![base[0]];let mut spans=vec![];let mut added=vec![];
 let min=(p.min_ms*30/1000).max(9);
 for (i,w) in base.windows(2).enumerate(){let a=w[0];let b=w[1];let ra=reference[i];let rb=reference[i+1];let mut local=vec![a];
 if strength>=0.6&&p.audio>=0.4&&!p.dialogue_first&&b-a>=min*2{
 for pulse in pulses{let f=(pulse.sample+SPF/2)/SPF;if pulse.recurrence>=0.8&&pulse.strength>=0.65&&f>=*local.last().unwrap()+min&&f+min<=b&&local.len()<=2{local.push(f);added.push(f)}}
 }
 local.push(b);for pair in local.windows(2){let x=ra+(pair[0]-a)*(rb-ra)/(b-a);let y=ra+(pair[1]-a)*(rb-ra)/(b-a);spans.push((x.min(rb-1),y.max(x+1).min(rb)));cuts.push(pair[1]);}
 }(cuts,spans,added)
}
fn profile_summary(v:&Visual)->Value{
 let mut lengths:Vec<_>=v.cuts.windows(2).map(|w|w[1]-w[0]).collect();lengths.sort_unstable();let frames=v.scene.len()as u64;let (l,m)=stats(v,0,frames);
 json!({"frames":frames,"shots":lengths.len(),"mean_shot_seconds":frames as f64/(30.*lengths.len()as f64),"median_shot_seconds":lengths[lengths.len()/2]as f64/30.,"mean_luma_code":l,"mean_pixel_motion":m,"spatial":space(v,0,frames),"composition":composition_span(v,0,frames),"shots_composition":v.cuts.windows(2).map(|w|json!({"span":w,"descriptor":composition_span(v,w[0],w[1]),"first_regions":v.composition[w[0] as usize].regions})).collect::<Vec<_>>(),"cut_frames":v.cuts})
}
pub fn describe(r:&Runner,reference:&Path)->Result<Value>{let s=inspect_mode(r,reference,false)?;let v=decode(r,&s)?;Ok(json!({"reference_sha256":s.sha256,"visual":profile_summary(&v),"clock":"CFR30 analysis; not source PTS","profiles":semantic::PROFILES}))}
pub fn plan(r:&Runner,reference:&Path,paths:&[PathBuf],music:&str,style:&str)->Result<(Project,Value)>{plan_mode(r,reference,paths,music,style,0.)}
fn plan_mode(r:&Runner,reference:&Path,paths:&[PathBuf],music:&str,style:&str,burst:f32)->Result<(Project,Value)>{
 let p=semantic::profile(style).ok_or_else(||err("Unknown aesthetic profile"))?;
 if p.dialogue_first{return Err(err("Reference montage R1 requires a visual-first profile; dialogue-first requires protected narrative analysis"))}
 if paths.is_empty()||paths.len()>24{return Err(err("Provide 1–24 candidate sources"))}
 let refshot=inspect_mode(r,reference,false)?;let rv=decode(r,&refshot)?;
 if rv.cuts.len()>501{return Err(err("Reference cut count exceeds project budget"))}
 let music=if music.is_empty(){String::new()}else{strpath(&fs::canonicalize(music)?)?};
 let (_,map)=music_features(r,&music)?;let cues=map.as_ref().map(semantic::music_cues).unwrap_or_default();
 let (base_cuts,snaps)=boundaries(&rv,p,&cues);
 let pulses=map.as_ref().map(semantic::pulses).unwrap_or_default();
 let (cuts,reference_spans,burst_cuts)=expand_bursts(&base_cuts,&rv.cuts,&pulses,p,burst);
 if cuts.len()>501{return Err(err("Dynamic cut count exceeds project budget"))}
 let mut assets=vec![];let mut excluded=vec![];let mut budget=0u64;
 let mut seen=HashSet::new();
 for path in paths{r.check()?;let s=inspect_mode(r,path,false)?;if !seen.insert(s.sha256.clone()){continue}
 if s.has_audio{excluded.push(json!({"sha256":s.sha256,"reason":"audio present; speech protection unknown"}));continue}
 if s.sha256==refshot.sha256{excluded.push(json!({"sha256":s.sha256,"reason":"reference is not candidate footage"}));continue}
 budget=budget.checked_add(s.available).ok_or("Analysis budget overflow")?;if budget>18000{return Err(err("Candidate analysis exceeds ten minutes total"))}
 let v=decode(r,&s)?;assets.push((s,v));
 }
 if assets.is_empty(){return Err(err("No eligible silent candidate sources; extract authorized B-roll without audio first"))}
 let mut project=Project{tone:p.tone.into(),music,..Default::default()};let mut used=vec![Vec::<(u64,u64)>::new();assets.len()];let mut choices=vec![];let mut last=None;let mut previous:Option<(usize,u64,u64)>=None;
 for (i,w) in cuts.windows(2).enumerate(){r.check()?;let n=w[1]-w[0];let (ra,rb)=reference_spans[i];let (rl,rm)=stats(&rv,ra,rb);let rs=space(&rv,ra,rb);let rc=composition_span(&rv,ra,rb);let mut best:Option<(f32,usize,u64)>=None;
 for (j,(s,v)) in assets.iter().enumerate(){let available=(v.scene.len()as u64).min(s.available);if n>available{continue}let max=available-n;let step=(max/64).max(1);let starts=(0..=max).step_by(step as usize).chain(std::iter::once(max)).chain(v.cuts.iter().copied().filter(|x|*x<=max));
 for a in starts{let b=a+n;if used[j].iter().any(|(x,y)|a<*y&&b>*x)||v.cuts.iter().any(|c|a<*c&&*c<b){continue}
 let(l,m)=stats(v,a,b);let candidate=composition_span(v,a,b);let diff=spatial_evidence::compare(&rc,&candidate);
 // Preserve the reference's degree of contrast across cuts rather than
 // blindly smoothing every cut (a deliberate contrast is also a match).
 let continuity=previous.map_or(0.,|(pj,pe,re)|{let target=boundary_difference(&rv,re,&rv,ra);let actual=boundary_difference(&assets[pj].1,pe,v,a);(target.total-actual.total).abs()});
 let score=1.-p.visual*(0.20*(l-rl).abs()+0.20*spatial_evidence::distance(rs,space(v,a,b))+0.45*diff.total+0.15*continuity)-p.motion*((m-rm).abs()*5.).min(1.)-if last==Some(j){if burst_cuts.contains(&w[0]){0.25}else{0.05}}else{0.};
 if best.as_ref().is_none_or(|x|score>x.0){best=Some((score,j,a))}
 }}
 let (score,j,a)=best.ok_or_else(||err(format!("Insufficient nonrepeating footage for reference shot {}; no project published",i+1)))?;
 let mut s=assets[j].0.clone();s.start=a;s.frames=n;s.id=key(&(i,&s.sha256,a,n))?[..24].into();s.reason=format!("Reference shot {}; visual match score {:.3}; no source overlap",i+1,score);used[j].push((a,a+n));last=Some(j);let continuity=previous.map(|(pj,pe,re)|json!({"reference":boundary_difference(&rv,re,&rv,ra),"candidate":boundary_difference(&assets[pj].1,pe,&assets[j].1,a)}));previous=Some((j,a+n-1,rb-1));
 choices.push(json!({"shot":i+1,"timeline":[w[0],w[1]],"source_sha256":s.sha256,"source":[a,a+n],"score":score,"reference_luma":rl,"reference_motion":rm,"reference_spatial":rs,"candidate_spatial":space(&assets[j].1,a,a+n),"composition_difference":spatial_evidence::compare(&rc,&composition_span(&assets[j].1,a,a+n)),"boundary_continuity":continuity}));project.shots.push(s);
 }
 let frames=validate(&project)?;r.check()?;if hash(Path::new(&refshot.path))?!=refshot.sha256{return Err(err("Reference changed before publication"))}fingerprint(&project)?;
 Ok((project,json!({"profile":p,"reference_sha256":refshot.sha256,"reference":profile_summary(&rv),"frames":frames,"snapping":snaps,"matches":choices,"excluded":excluded,"music_bpm":map.as_ref().and_then(|m|m.bpm),"music_confidence":map.as_ref().map(|m|m.confidence),"audio_pulses":pulses,"burst_cut_frames":burst_cuts,"clock":"CFR30 analysis; no source PTS claim","review_required":true,"limitations":"2D composition, color-code distributions, contrast regions and boundary evidence; no semantic object, narrative, color grade, effect or lip sync matching"})))
}
#[cfg(test)]mod tests{use super::*;
 #[test]fn reference_boundaries(){let mut b=vec![0;RGB*30];b.extend(vec![255;RGB*30]);let v=analyze_rgb(&b).unwrap();assert_eq!(v.cuts,vec![0,30,60]);let (w,_)=boundaries(&v,semantic::profile("music_video").unwrap(),&[]);assert_eq!(w,vec![0,30,60]);}
 #[test]fn static_not_fabricated(){let v=analyze_rgb(&vec![24;RGB*60]).unwrap();assert_eq!(v.cuts,vec![0,60]);}
}

 /// Prepare cues once for the exact bound journal revision. Only a single unshifted
 /// music loop is supported. Never expose paths or invent cues beyond source duration.
 pub fn journal_cues(j:&Path,revision:u64,digest:&str,r:&Runner)->Result<Value>{
 use douno_core::project_v2::{Role,Source};
 let (doc,original,stamp)=commands::render_snapshot(j)?;
 if stamp.revision!=revision||stamp.document_sha256!=digest{return Err(err("Stale semantic cue request"))}
 let seq=&doc.sequence;let music:Vec<_>=seq.tracks.iter().filter(|t|t.role==Role::Music).flat_map(|t|&t.items).collect();
 if seq.profile.fps.num!=30||seq.profile.fps.den!=1||music.len()!=1||original.music.is_empty(){return Err(err("Semantic cues require one native CFR30 music item"))}
 let i=music[0];if i.timeline.start.ticks!=0||i.source_range.start.ticks!=0||!matches!(&i.source,Source::Loop(_)){return Err(err("Shifted music is not supported"))}
 let (_,map)=music_features(r,&original.music)?;let map=map.ok_or("Missing music map")?;
 if !matches!(&i.source,Source::Loop(id) if id==&map.hash){return Err(err("Music identity mismatch"))}
 let mut protected:Vec<douno_core::Span>=vec![];
 for t in &seq.tracks{for i in &t.items{if t.role==Role::Dialogue||i.locked{protected.push(douno_core::Span{start:i.timeline.start.ticks as u64*SPF,end:i.timeline.end_exclusive.ticks as u64*SPF});}}}
 let limit=(seq.samples as u64).min(i.timeline.end_exclusive.ticks as u64*SPF).min(map.duration);
 let safe=|sample:u64|{let frame=(sample+SPF/2)/SPF;sample<limit&&frame*SPF<limit&&!protected.iter().any(|p|p.start<=sample&&sample<p.end||p.start<=frame*SPF&&frame*SPF<p.end)};
 let mut ranked=std::collections::BTreeMap::<u64,f32>::new();for c in semantic::music_cues(&map){if safe(c.sample){let f=(c.sample+SPF/2)/SPF;ranked.entry(f).and_modify(|v|*v=v.max(c.audio)).or_insert(c.audio);}}
 let pulses:Vec<_>=semantic::pulses(&map).into_iter().filter(|c|c.recurrence>=0.65&&c.strength>=0.5&&safe(c.sample)).collect();
 for c in &pulses{let f=(c.sample+SPF/2)/SPF;let score=c.recurrence*c.strength;ranked.entry(f).and_modify(|v|*v=v.max(score)).or_insert(score);}
 let cues:Vec<_>=ranked.into_iter().map(|(f,c)|json!([f,c])).collect();
 let after=commands::status(j)?;if after.revision!=revision||after.document_sha256!=digest{return Err(err("Journal changed during semantic analysis"))}
 Ok(json!({"revision":revision,"document_sha256":digest,"cues":cues,"recurring_accents":pulses,"bpm":map.bpm,"confidence":map.confidence,"scope":"first music pass, excludes dialogue and locked intervals; CFR30"}))
 }

/// Platform delivery presets are editorial policies, not platform upload limits.
#[derive(Clone,Copy,Serialize)]
pub struct Delivery{pub id:&'static str,pub aspect:&'static str,pub target_seconds:u64,pub dynamic:f32}
pub const DELIVERY:&[Delivery]=&[
 Delivery{id:"reels",aspect:"9:16",target_seconds:30,dynamic:0.85},
 Delivery{id:"shorts",aspect:"9:16",target_seconds:45,dynamic:0.80},
 Delivery{id:"tiktok",aspect:"9:16",target_seconds:30,dynamic:0.90},
 Delivery{id:"feed_square",aspect:"1:1",target_seconds:45,dynamic:0.55},
 Delivery{id:"youtube",aspect:"16:9",target_seconds:120,dynamic:0.45},
 Delivery{id:"cinematic",aspect:"16:9",target_seconds:120,dynamic:0.25},
];
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Override{pub shot:usize,pub frame:u64,pub action:String}
#[derive(Clone,Debug,Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DynamicConfig{pub delivery:String,pub intensity:f32,#[serde(default)]pub overrides:Vec<Override>}
/// The rate curve integrates to exactly the original source span (within floating tolerance).
/// Nonnegative rates preserve ordering; zero plateau is a genuine freeze, not repeated cuts.
fn dynamic_ramp(n:u64,anchor:u64,action:&str)->Result<douno_linear_render::retime::Ramp>{
 use douno_linear_render::retime::{Ramp,RateKey};
 if n<18||anchor<5||anchor+5>=n||!matches!(action,"freeze"|"burst"){return Err(err("Dynamic action outside safe shot range"))}
 let last=n-1;let half=2u64;
 let rates=if action=="freeze"{[1.,1.,0.,0.,1.,1.]}else{[1.,0.65,2.,2.,0.65,1.]};
 let frames=[0,anchor-half-2,anchor-half,anchor+half,anchor+half+2,last];
 if frames.windows(2).any(|w|w[0]>=w[1]){return Err(err("Rate key collision"))}
 let mut ramp=Ramp{keys:frames.into_iter().zip(rates).map(|(frame,rate)|RateKey{frame,rate}).collect()};
 let area=ramp.integral(last as f64);if area<=0.{return Err(err("Empty rate integral"))}
 let scale=last as f64/area;for k in &mut ramp.keys{k.rate*=scale;}
 ramp.validate()?;let (lo,hi)=ramp.bounds(last);
 if lo<0.||hi>last as f64+1e-6||(ramp.integral(last as f64)-last as f64).abs()>1e-6{return Err(err("Rate curve violates source extent"))}Ok(ramp)
}
/// Generate a new project package; never mutate an existing journal or overwrite styles.
/// Both preview and export use the existing native retime sidecar contract.
pub fn dynamic(r:&Runner,reference:&Path,paths:&[PathBuf],music:&str,style:&str,cfg:&DynamicConfig,out:&Path)->Result<Value>{
 let delivery=DELIVERY.iter().find(|p|p.id==cfg.delivery).ok_or("Unknown delivery policy")?;
 if !cfg.intensity.is_finite()||!(0.0..=1.).contains(&cfg.intensity)||cfg.overrides.len()>500||out.exists(){return Err(err("Invalid dynamic config or destination exists"))}
 let (mut p,mut report)=plan_mode(r,reference,paths,music,style,cfg.intensity*delivery.dynamic)?;
 let base_fingerprint=fingerprint(&p)?;
 let aesthetic=semantic::profile(style).ok_or("Unknown aesthetic")?;
 let mut overrides=HashMap::new();for o in &cfg.overrides{if o.shot>=p.shots.len()||!matches!(o.action.as_str(),"hold"|"freeze"|"burst")||overrides.insert(o.shot,o).is_some(){return Err(err("Invalid or duplicate override"))}}
 let dir=fs::canonicalize(parent(out))?.join(out.file_name().ok_or("Invalid output directory")?);
 let temp=Temp::new(parent(out))?;let stage=temp.0.join("package");fs::create_dir(&stage)?;
 p.profile=delivery.aspect.into();p.video_backend=VideoBackend::Native;
 // Contain is deliberate until actual subject tracking certifies a safe crop.
 p.fit="contain".into();
 let pulses=report["audio_pulses"].as_array().ok_or("Missing pulse report")?;
 let intensity=cfg.intensity*delivery.dynamic;
 let mut pos=0;let mut decisions=vec![];
 for (i,s) in p.shots.iter_mut().enumerate(){r.check()?;let n=s.frames;
 let best=pulses.iter().filter_map(|v|{let t=v["sample"].as_u64()?;let f=(t+SPF/2)/SPF;let anchor=f.checked_sub(pos)?;let rec=v["recurrence"].as_f64()?;let strength=v["strength"].as_f64()?;if anchor<5||anchor+5>=n||rec<0.65||strength<0.5{return None}Some((rec*strength,anchor,v["trough_before"].as_bool().unwrap_or(false)))}).max_by(|a,b|a.0.total_cmp(&b.0).then_with(||b.1.cmp(&a.1)));
 let auto=best.filter(|_|intensity>=0.25&&n>=18).map(|(_,f,trough)|(f,if trough&&aesthetic.motion<0.3{"freeze"}else{"burst"}));
 let chosen=if let Some(o)=overrides.get(&i){if o.frame>=n{return Err(err("Override frame outside shot"))}Some((o.frame,o.action.as_str()))}else{auto};
 if let Some((anchor,action))=chosen{if action!="hold"{
 if s.locked||s.dialogue||s.has_audio{return Err(err("Retiming protected media refused"))}
 let ramp=dynamic_ramp(n,anchor,action)?;let mut native=douno_linear_render::compositor::Style::default();native.retime.insert(1,ramp.clone());native.validate()?;
 let name=format!("shot-{i:04}.style.json");save_new(&stage.join(&name),&native)?;s.native_style=strpath(&dir.join(&name))?;
 decisions.push(json!({"shot":i,"timeline_frame":pos+anchor,"local_frame":anchor,"action":action,"origin":if overrides.contains_key(&i){"override"}else{"native_policy"},"keys":ramp.keys,"duration_preserved":true}));
 }}
 pos+=n;
 }
 validate(&p)?;let mut check=p.clone();for s in &mut check.shots{s.native_style.clear();}if fingerprint(&check)?!=base_fingerprint{return Err(err("Media changed before dynamic publication"))}
 report["delivery"]=json!(delivery);report["dynamic_actions"]=json!(decisions);report["output_aspect"]=json!(p.profile);report["target_duration_met"]=json!(pos<=delivery.target_seconds*30);
 report["reframe_policy"]=json!("contain; no inferred subject crop");report["dynamic_scope"]=json!("native retime sidecars; burst cuts use distinct-source preference, not verified object identity or camera angle; review required");
 save_new(&stage.join("project.json"),&p)?;save_new(&stage.join("report.json"),&report)?;
 r.check()?;if dir.exists(){return Err(err("Destination appeared"))}fs::rename(&stage,&dir)?;Ok(report)
}
#[cfg(test)]mod dynamic_tests{use super::*;
 #[test]fn freeze_and_burst_preserve_span(){for action in ["freeze","burst"]{let r=dynamic_ramp(60,30,action).unwrap();assert!((r.integral(59.)-59.).abs()<1e-6);let(a,b)=r.bounds(59);assert_eq!(a,0.);assert!((b-59.).abs()<1e-6);if action=="freeze"{assert_eq!(r.integral(28.),r.integral(32.));}else{assert!(r.integral(32.)-r.integral(28.)>4.);}}assert!(dynamic_ramp(10,5,"freeze").is_err());}
}

#[cfg(test)]mod burst_tests{use super::*;#[test]fn style_and_min_spacing(){let p=semantic::profile("music_video").unwrap();let pulses=vec![semantic::Pulse{sample:30*SPF,strength:1.,recurrence:1.,trough_before:true,interval_samples:Some(24000)},semantic::Pulse{sample:31*SPF,strength:1.,recurrence:1.,trough_before:true,interval_samples:Some(24000)}];let(c,spans,added)=expand_bursts(&[0,60],&[0,60],&pulses,p,1.);assert_eq!(c,vec![0,30,60]);assert_eq!(spans,vec![(0,30),(30,60)]);assert_eq!(added,vec![30]);assert_eq!(expand_bursts(&[0,60],&[0,60],&pulses,p,0.).0,vec![0,60]);}}

/// Inspect one normalized source frame on the existing CFR30 analysis clock.
/// Preserve source raster aspect for directional evidence; no display rotation/SAR inference.
pub fn composition_frame(r:&Runner,path:&Path,frame:u64)->Result<Value>{composition_frame_mode(r,path,frame,false)}
pub fn composition_frame_mode(r:&Runner,path:&Path,frame:u64,selective:bool)->Result<Value>{
 let report=composition_batch(r,path,&[frame],selective,false)?;
 Ok(report["frames"][0].clone())
}
pub fn composition_frame_experimental(r:&Runner,path:&Path,frame:u64)->Result<Value>{let report=composition_batch_mode(r,path,&[frame],true,false,1,None)?;Ok(report["frames"][0].clone())}
pub fn composition_frame_sandwich(r:&Runner,path:&Path,frame:u64)->Result<Value>{let report=composition_batch_mode(r,path,&[frame],true,false,2,None)?;Ok(report["frames"][0].clone())}
/// Same CFR clock and filter as the single-frame analysis. One source lease
/// per bounded batch, exact byte equality for result reuse, no near-match reuse.
pub fn composition_batch(r:&Runner,path:&Path,frames:&[u64],selective:bool,rank_only:bool)->Result<Value>{composition_batch_mode(r,path,frames,selective,rank_only,0,None)}
pub fn composition_batch_sandwich(r:&Runner,path:&Path,frames:&[u64],rank_only:bool)->Result<Value>{composition_batch_mode(r,path,frames,true,rank_only,2,None)}
pub fn composition_batch_shared(r:&Runner,path:&Path,frames:&[u64],output:&Path)->Result<Value>{composition_batch_mode(r,path,frames,true,true,2,Some(output))}
fn composition_batch_mode(r:&Runner,path:&Path,frames:&[u64],selective:bool,rank_only:bool,experimental:u8,shared:Option<&Path>)->Result<Value>{
 if frames.is_empty()||frames.len()>32||frames.windows(2).any(|p|p[0]>=p[1]){return Err(err("Composition batch requires 1–32 increasing unique frames"))}
 if frames.last().unwrap()-frames[0]>900{return Err(err("Composition batch span exceeds 30 seconds"))}
 let started=std::time::Instant::now();let source=inspect_mode(r,path,false)?;
 if frames.iter().any(|&f|f>source.available||f>=MAX_FRAMES){return Err(err("Composition frame outside source"))}
 let info=r.probe(Path::new(&source.path),false)?;let video=stream(&info,"video")?;
 if !matches!(video["sample_aspect_ratio"].as_str(),None|Some("1:1"|"0:1"|"N/A"))||video["tags"]["rotate"].as_str().is_some_and(|x|x!="0")||video["side_data_list"].as_array().is_some_and(|a|a.iter().any(|x|x["side_data_type"]=="Display Matrix")){return Err(err("Composition requires square pixels and no display rotation"))}
 let sw=video["width"].as_u64().filter(|v|*v>0&&*v<=7680).ok_or("Unsupported composition width")? as usize;
 let sh=video["height"].as_u64().filter(|v|*v>0&&*v<=7680).ok_or("Unsupported composition height")? as usize;
 let max=sw.max(sh);let w=(sw*192/max).max(3);let h=(sh*192/max).max(3);let(rw,rh)=(w*2,h*2);
 let terms=frames.iter().map(|frame|format!("eq(n\\,{frame})")).collect::<Vec<_>>().join("+");
 let filter=format!("fps=30,select={terms},scale={rw}:{rh}:flags=area,format=rgb24");
 let temp=Temp::new(&env::temp_dir())?;let raw=temp.0.join("composition.rgb");let count=frames.len().to_string();
 r.ff(ss(&["-noautorotate","-i",&source.path,"-map","0:v:0","-an","-sn","-dn","-vf",&filter,"-fps_mode","passthrough","-frames:v",&count,"-threads","1","-f","rawvideo",&strpath(&raw)?]),None,false)?;
 let size=rw*rh*3;if fs::metadata(&raw)?.len()!=(size*frames.len())as u64{return Err(err("Composition batch frame count mismatch"))}
 let bytes=fs::read(raw)?;r.check()?;if hash(Path::new(&source.path))?!=source.sha256{return Err(err("Composition source changed"))}
 let input_ms=started.elapsed().as_secs_f64()*1000.;let mut out:Vec<Value>=vec![];let mut origins:Vec<usize>=vec![];let mut hits=0;let mut planes=Vec::<u8>::new();
 for (i,(&frame,data)) in frames.iter().zip(bytes.chunks_exact(size)).enumerate(){
  r.check()?;if let Some(j)=origins.iter().copied().find(|&j|&bytes[j*size..(j+1)*size]==data){
   let mut report=out[j].clone();report["frame"]=json!(frame);report["timings_ms"]=json!({"input_verify_decode":0.,"rank":0.,"atlas":0.});report["reused_from_frame"]=json!(frames[j]);out.push(report);hits+=1;
  }else{out.push(composition_pixels(data,w,h,&source.sha256,frame,selective,rank_only,experimental,input_ms/frames.len()as f64,if shared.is_some(){Some(&mut planes)}else{None})?);origins.push(i);}
 }
 r.check()?;if hash(Path::new(&source.path))?!=source.sha256{return Err(err("Composition source changed during analysis"))}
 let mut result=json!({"schema":1,"source_sha256":source.sha256,"frames":out,"decoded_frames":frames.len(),"analysis_cache_hits":hits,"input_verify_decode_ms":input_ms,"total_ms":started.elapsed().as_secs_f64()*1000.,"cache_scope":"exact RGB byte equality within one verified source batch; no temporal approximation","rank_only":rank_only});
 if let Some(output)=shared{use std::io::Write;use sha2::{Digest,Sha256};r.check()?;let mut file=fs::OpenOptions::new().write(true).create_new(true).open(output)?;file.write_all(&planes)?;file.flush()?;drop(file);result["shared_raster"]=json!({"format":"rgb24-packed-low-v1","bytes":planes.len(),"sha256":format!("{:x}",Sha256::digest(&planes)),"unique_planes":origins.len()});result["total_ms"]=json!(started.elapsed().as_secs_f64()*1000.);}
 Ok(result)
}
fn composition_pixels(bytes:&[u8],w:usize,h:usize,sha:&str,frame:u64,selective:bool,rank_only:bool,experimental:u8,input_ms:f64,shared:Option<&mut Vec<u8>>)->Result<Value>{
 let(rw,rh)=(w*2,h*2);let timer=std::time::Instant::now();
 let mut low=vec![0u8;w*h*3];for y in 0..h{for x in 0..w{for k in 0..3{let i=((y*2)*rw+x*2)*3+k;low[(y*w+x)*3+k]=((bytes[i]as u16+bytes[i+3]as u16+bytes[i+rw*3]as u16+bytes[i+rw*3+3]as u16+2)/4)as u8;}}}
 let (ranked,tiles)=if experimental==2{region_rank::selective_sandwich(&bytes,rw,rh,&low,w,h).ok_or("Invalid sandwich grid")?}else if experimental==1{region_rank::selective_experimental(&bytes,rw,rh,&low,w,h).ok_or("Invalid experimental grid")?}else if selective{region_rank::selective(&bytes,rw,rh,&low,w,h).ok_or("Invalid selective grid")?}else{(region_rank::rank(&bytes,rw,rh).ok_or("Invalid ranking grid")?,0)};let rank_ms=timer.elapsed().as_secs_f64()*1000.;let atlas_timer=std::time::Instant::now();let detail=if rank_only{None}else{Some(spatial_evidence::detailed(&low,w,h).ok_or("Invalid composition grid")?)};
 use sha2::{Digest,Sha256};let analysis_raster_sha256=format!("{:x}",Sha256::digest(&low));
 let mut report=json!({"schema":2,"analysis_raster_sha256":analysis_raster_sha256,"source_sha256":sha,"frame":frame,"clock":"CFR30 analysis, not source PTS","grid":[w,h],"ranking_grid":if selective{[w,h]}else{[rw,rh]},"rank_mode":if experimental==2{"sandwich_r13"}else if experimental==1{"experimental_r12"}else if selective{"selective"}else{"full"},"refined_tiles":tiles,"ranked_regions":ranked,"timings_ms":{"input_verify_decode":input_ms,"rank":rank_ms,"atlas":atlas_timer.elapsed().as_secs_f64()*1000.},"region_geometry_scope":"exact threshold support on analysis raster; covariance ellipse is extrapolation, not silhouette or identity","ranking_scope":"approximate BT709 linear opponent contrast; not identity or calibrated confidence","scope":"RGB code-value evidence, not semantic object segmentation"});
 if let Some(planes)=shared{let offset=planes.len();planes.extend_from_slice(&low);report["shared_offset"]=json!(offset);report["shared_length"]=json!(low.len());}
 if let Some(d)=detail{report["analysis"]=json!(d.base);report["geometry"]=json!({"lines":d.lines,"convergence":d.convergence});report["scales"]=json!(d.scales);report["hierarchy"]=json!(d.hierarchy);report["atlas"]=json!(d.atlas);}
 Ok(report)
}
