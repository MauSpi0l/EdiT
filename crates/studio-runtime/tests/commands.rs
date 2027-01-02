use douno_studio::{commands::{self, Action, Edit, Request}, migration, load};
use std::{fs, path::{Path, PathBuf}, sync::atomic::{AtomicUsize,Ordering}};
const RED:&str="v:8cf4422ae61ce38038243bbb";
const BLUE:&str="v:bfecacfbe2360231c1f4ce0f";
struct Fixture(PathBuf);

#[test]
fn unified_studio_help_lists_each_integrated_route_once() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_douno-studio"))
        .arg("--help").output().unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    for route in ["otio-picture-export", "otio-picture-request", "luma-session",
        "audio-separate", "audio-separate-semantic", "dialogue-restore",
        "dialogue-neural", "nodal-gui", "nodal-journal-spatial", "nodal-render"] {
        assert_eq!(help.lines().filter(|line| line.split_whitespace().nth(1) == Some(route)).count(), 1, "{route}");
    }
}
impl Drop for Fixture {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
impl Fixture {
    fn new()->Self {Self::new_mode(false)}
    fn new_mode(assume_sdr:bool)->Self {Self::new_profile(assume_sdr,"test")}
    fn new_profile(assume_sdr:bool,profile:&str)->Self {
        static N:AtomicUsize=AtomicUsize::new(0);
        let p=std::env::temp_dir().join(format!("studio-pr004-{}-{}",std::process::id(),N.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&p).unwrap();
        let demo=Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo");
        for f in ["red.mp4","blue.mp4","green.mp4","music.wav","production.studio.json"] {fs::copy(demo.join(f),p.join(f)).unwrap();}
        if assume_sdr||profile!="test" {let file=p.join("production.studio.json");let mut doc:serde_json::Value=serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();doc["assume_sdr"]=serde_json::json!(assume_sdr);doc["profile"]=serde_json::json!(profile);fs::write(file,serde_json::to_vec(&doc).unwrap()).unwrap();}
        migration::migrate(&p.join("production.studio.json"),&p.join("v2.json")).unwrap();
        commands::init(&p.join("v2.json"),&p.join("journal")).unwrap();
        Self(p)
    }
    fn journal(&self)->PathBuf { self.0.join("journal") }
    fn request(&self, rev:u64,id:&str,change:Action)->douno_studio::Result<commands::Receipt> {commands::commit(&self.journal(),Request{expected_revision:rev,request_id:id.into(),change})}
    fn status(&self)->commands::Status {commands::status(&self.journal()).unwrap()}
}
fn move_red()->Action {Action::Edit{ops:vec![Edit::AddVideoTrack{id:"V2".into()},Edit::MoveVideo{id:RED.into(),track:"V2".into(),start_frame:10}]}}
#[test] fn linked_move_undo_redo_persistent() {
    let f=Fixture::new(); let initial=f.status();
    let r=f.request(0,"move",move_red()).unwrap(); assert_eq!(r.revision,1);assert_eq!(r.affected_items.len(),3);
    let path=f.0.join("edited.json"); commands::snapshot(&f.journal(),&path).unwrap();
    let d:migration::Document=serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let v2=d.sequence.tracks.iter().find(|t|t.id=="V2").unwrap(); assert_eq!(v2.items[0].timeline.start.ticks,10);assert_eq!(v2.items[0].timeline.end_exclusive.ticks,160);
    for prefix in ["a:","g:"] {let item=d.sequence.tracks.iter().flat_map(|t|&t.items).find(|i|i.id==format!("{}{}",prefix,&RED[2..])).unwrap();assert_eq!(item.timeline.start.ticks,10);}
    assert!(load(&path).is_err(),"never render edited V2 through lossy Compatible projection");
    assert_eq!(f.request(0,"move",move_red()).unwrap(),r);
    assert!(f.request(0,"stale",Action::Undo).is_err());
    assert!(f.request(1,"move",Action::Undo).is_err());
    f.request(1,"undo",Action::Undo).unwrap(); assert_eq!(f.status().document_sha256,initial.document_sha256);assert!(f.status().compatible_projection);
    let restored=f.0.join("undone.json");commands::snapshot(&f.journal(),&restored).unwrap();assert!(load(&restored).is_ok());
    f.request(2,"redo",Action::Redo).unwrap(); assert_eq!(f.status().document_sha256,r.document_sha256);assert!(!f.status().compatible_projection);
    assert_eq!(f.status().revision,3);assert_eq!(f.request(0,"move",move_red()).unwrap(),r);
}
#[test] fn invalid_batch_and_locked_items_do_not_publish(){
    let f=Fixture::new();let before=f.status().document_sha256;
    for (i,ops) in [vec![Edit::AddVideoTrack{id:"V2".into()},Edit::MoveVideo{id:BLUE.into(),track:"V2".into(),start_frame:150}],vec![Edit::MoveVideo{id:RED.into(),track:"V1".into(),start_frame:10}],vec![Edit::MoveVideo{id:RED.into(),track:"V1".into(),start_frame:i64::MAX}],vec![Edit::SetLocked{id:BLUE.into(),locked:false},Edit::MoveVideo{id:BLUE.into(),track:"V1".into(),start_frame:0}]].into_iter().enumerate(){assert!(f.request(0,&format!("bad{i}"),Action::Edit{ops}).is_err());assert_eq!(f.status().revision,0);assert_eq!(f.status().document_sha256,before);}
    assert!(!f.journal().join("event-000001.json").exists());
    f.request(0,"unlock",Action::Edit{ops:vec![Edit::SetLocked{id:BLUE.into(),locked:false}]}).unwrap();assert_eq!(f.status().revision,1);
}
#[test] fn branch_and_chain_tamper(){
    let f=Fixture::new();f.request(0,"move",move_red()).unwrap();f.request(1,"undo",Action::Undo).unwrap();
    f.request(2,"branch",Action::Edit{ops:vec![Edit::AddVideoTrack{id:"Alternate".into()}]}).unwrap();assert_eq!(f.status().redo_depth,0);assert!(f.request(3,"redo",Action::Redo).is_err());
    let event=f.journal().join("event-000002.json");let mut e:serde_json::Value=serde_json::from_slice(&fs::read(&event).unwrap()).unwrap();e["receipt"]["document_sha256"]=serde_json::json!("tampered");fs::write(event,serde_json::to_vec(&e).unwrap()).unwrap();assert!(commands::status(&f.journal()).is_err());
}
#[test] fn exclusive_writer_and_snapshot_rules(){
    let f=Fixture::new();let lock=f.journal().join(".edit.lock");fs::write(&lock,b"external writer").unwrap();assert!(f.request(0,"move",move_red()).is_err());fs::remove_file(lock).unwrap();assert_eq!(f.status().revision,0);
    assert!(commands::snapshot(&f.journal(),&f.0.join("v2.json")).is_err());
    assert!(commands::snapshot(&f.journal(),&f.journal().join("bad.json")).is_err());
    fs::write(f.0.join("red.mp4"),b"tampered media").unwrap();let out=f.0.join("bad.json");assert!(commands::snapshot(&f.journal(),&out).is_err());assert!(!out.exists());
}
#[test] fn cli_edit_path(){
    let f=Fixture::new();let input=f.0.join("request.json");fs::write(&input,serde_json::to_vec(&Request{expected_revision:0,request_id:"cli".into(),change:move_red()}).unwrap()).unwrap();
    let out=std::process::Command::new(env!("CARGO_BIN_EXE_douno-studio")).arg("edit-commit").arg(f.journal()).arg(input).output().unwrap();assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));let r:commands::Receipt=serde_json::from_slice(&out.stdout).unwrap();assert_eq!(r.revision,1);assert_eq!(f.status().revision,1);
}

#[test] fn preflight_matches_commit_and_limits_input(){
    let f=Fixture::new(); let req=Request{expected_revision:0,request_id:"preview".into(),change:move_red()};
    let receipt=commands::preview(&f.journal(),&req).unwrap();assert_eq!(f.status().revision,0);assert!(!f.journal().join("event-000001.json").exists());
    assert_eq!(commands::commit(&f.journal(),req).unwrap(),receipt);
    let path=f.0.join("oversize.json");fs::write(&path,vec![b' ';256*1024+1]).unwrap();assert!(commands::read_request(&path).is_err());
}

#[test] fn trim_linked_group_and_preserve_title(){
 let f=Fixture::new();
 let initial=commands::view(&f.journal()).unwrap();
 let red=initial.document.sequence.tracks.iter().flat_map(|t|&t.items).find(|i|i.id==RED).unwrap();
 let end=red.timeline.end_exclusive.ticks;
 let old_src=red.source_range.start.ticks;
 let g=initial.document.sequence.tracks.iter().find(|t|t.role==douno_core::project_v2::Role::Graphics).unwrap().items.iter().find(|i|i.id==format!("g:{}", &RED[2..])).unwrap();
 let title_end=g.timeline.end_exclusive.ticks;
 assert!(f.request(0,"bad-title",Action::Edit{ops:vec![Edit::TrimVideo{id:RED.into(),start_frame:1,end_frame:end}]}).is_err());
 assert_eq!(f.status().revision,0);
 assert!(title_end<end);
 let action=Action::Edit{ops:vec![Edit::TrimVideo{id:RED.into(),start_frame:0,end_frame:end-1}]};
 f.request(0,"trim",action).unwrap();
 let after=commands::view(&f.journal()).unwrap();
 for prefix in ["v:","a:"]{let i=after.document.sequence.tracks.iter().flat_map(|t|&t.items).find(|i|i.id==format!("{}{}",prefix,&RED[2..])).unwrap();assert_eq!(i.timeline.end_exclusive.ticks,end-1);assert_eq!(i.source_range.start.ticks,old_src);assert_eq!(i.source_range.end_exclusive.ticks,old_src+(end-1)*1600);}
 f.request(1,"undo-trim",Action::Undo).unwrap();assert_eq!(commands::view(&f.journal()).unwrap().document,initial.document);
}

const GREEN:&str="v:605b595a3206b2286a79cca7";
fn edit_op(f:&Fixture,rev:u64,name:&str,op:Edit)->douno_studio::Result<commands::Receipt>{f.request(rev,name,Action::Edit{ops:vec![op]})}
fn item(d:&migration::Document,id:&str)->douno_core::project_v2::Item{d.sequence.tracks.iter().flat_map(|t|&t.items).find(|i|i.id==id).unwrap().clone()}
#[test] fn split_linked_and_graphics_protected(){
 let f=Fixture::new();let initial=commands::view(&f.journal()).unwrap();
 assert!(edit_op(&f,0,"cross",Edit::SplitVideo{id:RED.into(),at_frame:50,new_id:"v:part".into()}).is_err());
 assert_eq!(f.status().revision,0);
 edit_op(&f,0,"split",Edit::SplitVideo{id:RED.into(),at_frame:140,new_id:"v:part".into()}).unwrap();
 let d=commands::view(&f.journal()).unwrap().document;
 assert_eq!(item(&d,RED).timeline.end_exclusive.ticks,140);
 let right=item(&d,"v:part");let audio=item(&d,"a:v:part");assert_eq!(right.timeline,audio.timeline);assert_eq!(right.source_range,audio.source_range);assert_eq!(right.linked_group,audio.linked_group);
 assert_eq!(right.source_range.start.ticks,224000);assert_eq!(right.timeline.end_exclusive.ticks,150);
 assert_eq!(d.sequence.compositions,initial.document.sequence.compositions);
 f.request(1,"undo",Action::Undo).unwrap();assert_eq!(commands::view(&f.journal()).unwrap().document,initial.document);
 f.request(2,"redo",Action::Redo).unwrap();assert_eq!(commands::view(&f.journal()).unwrap().document,d);
}
#[test] fn slip_preserves_timeline_and_bounds(){
 let f=Fixture::new();let initial=commands::view(&f.journal()).unwrap().document;
 assert!(edit_op(&f,0,"bad",Edit::SlipVideo{id:RED.into(),delta_frames:-1}).is_err());
 edit_op(&f,0,"slip",Edit::SlipVideo{id:RED.into(),delta_frames:3}).unwrap();
 let d=commands::view(&f.journal()).unwrap().document;let a=item(&d,RED);let b=item(&initial,RED);
 assert_eq!(a.timeline,b.timeline);assert_eq!(a.source_range.start.ticks,b.source_range.start.ticks+4800);
 assert_eq!(item(&d,&format!("a:{}", &RED[2..])).source_range,a.source_range);
 assert_eq!(d.sequence.compositions,initial.sequence.compositions);
}
#[test] fn roll_and_slide_atomic(){
 let f=Fixture::new();
 assert!(edit_op(&f,0,"locked-roll",Edit::RollVideo{left:RED.into(),right:BLUE.into(),delta_frames:-2}).is_err());
 edit_op(&f,0,"unlock",Edit::SetLocked{id:BLUE.into(),locked:false}).unwrap();
 let initial=commands::view(&f.journal()).unwrap().document;
 edit_op(&f,1,"roll",Edit::RollVideo{left:RED.into(),right:BLUE.into(),delta_frames:-2}).unwrap();
 let d=commands::view(&f.journal()).unwrap().document;assert_eq!(item(&d,RED).timeline.end_exclusive.ticks,148);assert_eq!(item(&d,BLUE).timeline.start.ticks,148);assert_eq!(item(&d,BLUE).source_range.start.ticks,4800);assert_eq!(d.sequence.frames,360);
 f.request(2,"undo",Action::Undo).unwrap();
 edit_op(&f,3,"slide",Edit::SlideVideo{id:BLUE.into(),delta_frames:-2}).unwrap();
 let d=commands::view(&f.journal()).unwrap().document;
 assert_eq!(item(&d,BLUE).source_range,item(&initial,BLUE).source_range);assert_eq!(item(&d,BLUE).timeline.start.ticks,148);assert_eq!(item(&d,GREEN).timeline.start.ticks,238);
 assert_eq!(d.sequence.frames,360);assert_eq!(d.sequence.samples,576000);
 assert!(edit_op(&f,4,"impossible",Edit::SlideVideo{id:BLUE.into(),delta_frames:999}).is_err());assert_eq!(f.status().revision,4);
}
#[test] fn global_ripple_moves_linked_tracks_and_music(){
 let f=Fixture::new();let before=commands::view(&f.journal()).unwrap().document;
 assert!(edit_op(&f,0,"locked-ripple",Edit::RippleVideo{id:RED.into(),delta_frames:-2}).is_err());
 edit_op(&f,0,"unlock",Edit::SetLocked{id:BLUE.into(),locked:false}).unwrap();
 edit_op(&f,1,"ripple",Edit::RippleVideo{id:BLUE.into(),delta_frames:-5}).unwrap();
 let d=commands::view(&f.journal()).unwrap().document;assert_eq!(d.sequence.frames,355);assert_eq!(d.sequence.samples,568000);
 assert_eq!(item(&d,GREEN).timeline.start.ticks,235);assert_eq!(item(&d,&format!("a:{}", &GREEN[2..])).timeline.start.ticks,235);
 assert_eq!(item(&d,&format!("g:{}", &GREEN[2..])).timeline.start.ticks,235);assert_eq!(item(&d,"music:1").timeline.end_exclusive.ticks,355);
 assert_eq!(item(&d,GREEN).source_range,item(&before,GREEN).source_range);
 f.request(2,"undo",Action::Undo).unwrap();assert_eq!(commands::view(&f.journal()).unwrap().document.sequence.frames,360);
}

#[test]fn static_roto_transaction_reversible(){
 let f=Fixture::new();let before=f.status();let view=commands::view(&f.journal()).unwrap();
 let item=view.document.sequence.tracks.iter().flat_map(|t|&t.items).find(|i|i.id==RED).unwrap();
 let douno_core::project_v2::Source::Media(sha)=&item.source else{panic!("media")};
 let make=|points,source|Action::Edit{ops:vec![Edit::SetRotoMask{id:RED.into(),source_sha256:source,points_ppm:points,feather_ppm:0}]};
 let points=vec![[200000,200000],[800000,200000],[800000,800000],[200000,800000]];
 assert!(f.request(0,"wrong",make(points.clone(),"bad".into())).is_err());
 assert!(f.request(0,"cross",make(vec![[200000,200000],[800000,800000],[200000,800000],[700000,200000]],sha.clone())).is_err());
 let receipt=f.request(0,"mask",make(points,sha.clone())).unwrap();assert_eq!(receipt.affected_items,vec![RED.to_string()]);
 assert_eq!(commands::view(&f.journal()).unwrap().document.effects.len(),1);
 f.request(1,"undo-mask",Action::Undo).unwrap();assert_eq!(f.status().document_sha256,before.document_sha256);
 f.request(2,"redo-mask",Action::Redo).unwrap();assert_eq!(f.status().document_sha256,receipt.document_sha256);
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn source_mask_report_to_rendered_journal(){
 let f=Fixture::new_mode(true);let r=douno_studio::Runner::default();let ppm=f.0.join("source.ppm");
 let proof=douno_studio::sequence::mask_source_proof(&f.journal(),RED,0,&ppm,&r).unwrap();
 let report=f.0.join("provider.json");let request=f.0.join("mask.json");
 let mut v=serde_json::json!({"schema":1,"provider":"opencv","state":"mask_candidate","applied":false,"grid":proof["grid"],"input_a_sha256":"wrong","polygon":[[0.2,0.2],[0.8,0.2],[0.8,0.8],[0.2,0.8]]});
 fs::write(&report,serde_json::to_vec(&v).unwrap()).unwrap();
 assert!(douno_studio::sequence::mask_request(&f.journal(),RED,0,0,&report,&request,&r).is_err());
 v["input_a_sha256"]=proof["input_a_sha256"].clone();fs::write(&report,serde_json::to_vec(&v).unwrap()).unwrap();
 let before=f.0.join("before.ppm");douno_studio::sequence::proof(&f.journal(),0,160,&before,&r).unwrap();
 douno_studio::sequence::mask_request(&f.journal(),RED,0,0,&report,&request,&r).unwrap();
 assert_eq!(f.status().revision,0);let req=commands::read_request(&request).unwrap();commands::commit(&f.journal(),req).unwrap();
 let after=f.0.join("after.ppm");douno_studio::sequence::proof(&f.journal(),0,160,&after,&r).unwrap();
 assert_ne!(fs::read(&before).unwrap(),fs::read(&after).unwrap());
 f.request(1,"undo-roto",Action::Undo).unwrap();let restored=f.0.join("restored.ppm");
 douno_studio::sequence::proof(&f.journal(),0,160,&restored,&r).unwrap();assert_eq!(fs::read(&before).unwrap(),fs::read(&restored).unwrap());
}

#[test]fn raster_mask_transaction_reversible(){
 let f=Fixture::new();let before=f.status();let view=commands::view(&f.journal()).unwrap();
 let douno_core::project_v2::Source::Media(sha)=&item(&view.document,RED).source else{panic!("media")};
 let make=|hex:&str|Edit::SetRasterMask{id:RED.into(),source_sha256:sha.clone(),width:3,height:3,runs_hex:hex.into()};
 assert!(edit_op(&f,0,"bad-raster",make("000affff")).is_err());
 let receipt=edit_op(&f,0,"raster",make("0004ffff000180000004ffff")).unwrap();
 assert_eq!(receipt.affected_items,vec![RED.to_string()]);
 f.request(1,"undo-raster",Action::Undo).unwrap();assert_eq!(f.status().document_sha256,before.document_sha256);
 f.request(2,"redo-raster",Action::Redo).unwrap();assert_eq!(f.status().document_sha256,receipt.document_sha256);
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn raster_and_contours_render_and_undo(){
 let f=Fixture::new_mode(true);let r=douno_studio::Runner::default();let before=f.0.join("base.ppm");douno_studio::sequence::proof(&f.journal(),0,160,&before,&r).unwrap();
 let view=commands::view(&f.journal()).unwrap().document;let douno_core::project_v2::Source::Media(sha)=&item(&view,RED).source else{panic!("media")};
 let raster=Edit::SetRasterMask{id:RED.into(),source_sha256:sha.clone(),width:3,height:3,runs_hex:"0004ffff000100000004ffff".into()};
 edit_op(&f,0,"raster-render",raster).unwrap();let after=f.0.join("raster.ppm");douno_studio::sequence::proof(&f.journal(),0,160,&after,&r).unwrap();assert_ne!(fs::read(&before).unwrap(),fs::read(&after).unwrap());
 let rect=|a,b|vec![[a,a],[b,a],[b,b],[a,b]];
 edit_op(&f,1,"nested-render",Edit::SetContourMask{id:RED.into(),source_sha256:sha.clone(),loops_ppm:vec![rect(100000,900000),rect(300000,700000)]}).unwrap();
 let vector=f.0.join("vector.ppm");douno_studio::sequence::proof(&f.journal(),0,160,&vector,&r).unwrap();assert_ne!(fs::read(&before).unwrap(),fs::read(&vector).unwrap());
 f.request(2,"undo-vector",Action::Undo).unwrap();let replay=f.0.join("replay.ppm");douno_studio::sequence::proof(&f.journal(),0,160,&replay,&r).unwrap();assert_eq!(fs::read(&after).unwrap(),fs::read(&replay).unwrap());
 f.request(3,"undo-raster",Action::Undo).unwrap();let restored=f.0.join("restored-raster.ppm");douno_studio::sequence::proof(&f.journal(),0,160,&restored,&r).unwrap();assert_eq!(fs::read(&before).unwrap(),fs::read(&restored).unwrap());
}

#[test] fn timeline_effect_dependency_and_undo(){
 let f=Fixture::new();let before=douno_studio::timeline_plan::plan(&f.journal(),0,12).unwrap();let view=commands::view(&f.journal()).unwrap();
 let item=view.document.sequence.tracks.iter().flat_map(|t|&t.items).find(|i|i.id==RED).unwrap();
 let douno_core::project_v2::Source::Media(source)=&item.source else{panic!("media")};
 let motion=douno_studio::timeline_effects::Motion{zoom_ppm:1000000,x_ppm:0,y_ppm:0,rotation_mdeg:0,opacity_ppm:1000000,exposure_milli_ev:1000,opacity_keys:vec![],..Default::default()};
 let op=Edit::SetMotion{id:RED.into(),source_sha256:source.clone(),motion};
 f.request(0,"motion",Action::Edit{ops:vec![op]}).unwrap();
 let after=douno_studio::timeline_plan::plan(&f.journal(),0,12).unwrap();
 for (a,b) in before["frames"].as_array().unwrap().iter().zip(after["frames"].as_array().unwrap()){
 assert_eq!(a["audio"],b["audio"]);assert_eq!(a["source_video"],b["source_video"]);assert_eq!(a["spatial_inputs"],b["spatial_inputs"]);assert_ne!(a["visual"],b["visual"]);}
 f.request(1,"undo-motion",Action::Undo).unwrap();let undo=douno_studio::timeline_plan::plan(&f.journal(),0,12).unwrap();assert_eq!(before["frames"],undo["frames"]);assert_eq!(before["document_sha256"],undo["document_sha256"]);
}

#[test] fn multitrack_insert_route_reorder_remove_undo(){
 use douno_core::project_v2::{Role,Source};
 let f=Fixture::new();let initial=f.status();
 let path=f.0.join("original.json");commands::snapshot(&f.journal(),&path).unwrap();
 let doc:migration::Document=serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
 let red=doc.sequence.tracks.iter().flat_map(|t|&t.items).find(|i|i.id==RED).unwrap();
 let Source::Media(asset)=&red.source else{panic!("media")};
 let source_start=red.source_range.start.ticks;
 let r=f.request(0,"multi",Action::Edit{ops:vec![
  Edit::AddVideoTrack{id:"V2".into()},Edit::AddDialogueTrack{id:"A3".into()},
  Edit::InsertMedia{id:"overlay".into(),asset:asset.clone(),video_track:"V2".into(),dialogue_track:Some("A3".into()),start_frame:10,frames:15,source_start}
 ]}).unwrap();
 let read=|name:&str|{let p=f.0.join(name);commands::snapshot(&f.journal(),&p).unwrap();serde_json::from_slice::<migration::Document>(&fs::read(p).unwrap()).unwrap()};
 let d=read("inserted.json");assert_eq!(d.sequence.tracks.iter().filter(|t|t.role==Role::Video).count(),2);
 assert_eq!(d.sequence.tracks.iter().find(|t|t.id=="A3").unwrap().items[0].id,"a:overlay");
 assert_eq!(d.sequence.tracks.iter().find(|t|t.id=="V2").unwrap().items[0].timeline.start.ticks,10);
 assert!(f.request(1,"collision",Action::Edit{ops:vec![Edit::MoveDialogueTrack{video_id:"overlay".into(),track:"A1".into()}]}).is_err());
 assert_eq!(f.status().document_sha256,r.document_sha256);
 f.request(1,"reorder",Action::Edit{ops:vec![Edit::ReorderVideoTrack{id:"V2".into(),position:0}]}).unwrap();
 let d=read("reordered.json");assert_eq!(d.sequence.tracks.iter().filter(|t|t.role==Role::Video).next().unwrap().id,"V2");
 f.request(2,"remove",Action::Edit{ops:vec![Edit::RemoveMedia{id:"overlay".into()}]}).unwrap();
 let d=read("removed.json");assert!(d.sequence.tracks.iter().flat_map(|t|&t.items).all(|i|i.id!="overlay"&&i.id!="a:overlay"));
 for rev in 3..6{f.request(rev,&format!("undo-{rev}"),Action::Undo).unwrap();}
 assert_eq!(f.status().document_sha256,initial.document_sha256);
}

#[test] fn multitrack_visual_and_audio_proof(){
 use douno_core::project_v2::Source;
 use douno_studio::{sequence,sequence_audio,Runner};
 let f=Fixture::new_mode(true);let j=f.journal();let source=f.0.join("original-proof.json");commands::snapshot(&j,&source).unwrap();
 let doc:migration::Document=serde_json::from_slice(&fs::read(source).unwrap()).unwrap();
 let blue=doc.sequence.tracks.iter().flat_map(|t|&t.items).find(|i|i.id==BLUE).unwrap();
 let Source::Media(asset)=&blue.source else{panic!("media")};
 let before=f.0.join("before.ppm");sequence::proof(&j,20,96,&before,&Runner::default()).unwrap();
 f.request(0,"insert-blue",Action::Edit{ops:vec![
  Edit::AddVideoTrack{id:"V2".into()},Edit::AddDialogueTrack{id:"A3".into()},
  Edit::InsertMedia{id:"overlay-blue".into(),asset:asset.clone(),video_track:"V2".into(),dialogue_track:Some("A3".into()),start_frame:10,frames:30,source_start:blue.source_range.start.ticks}
 ]}).unwrap();
 let top=f.0.join("top.ppm");sequence::proof(&j,20,96,&top,&Runner::default()).unwrap();
 assert_ne!(fs::read(&before).unwrap(),fs::read(&top).unwrap(),"top layer must change rendered pixels");
 f.request(1,"lower",Action::Edit{ops:vec![Edit::ReorderVideoTrack{id:"V2".into(),position:0}]}).unwrap();
 let lower=f.0.join("lower.ppm");sequence::proof(&j,20,96,&lower,&Runner::default()).unwrap();
 assert_eq!(fs::read(&before).unwrap(),fs::read(&lower).unwrap(),"lower layer covered by original opaque clip");
 let cache=f.0.join("mix-cache");fs::create_dir(&cache).unwrap();
 let mut mix=sequence_audio::Mix::default();mix.raw_dialogue=true;
 mix.tracks.insert("A3".into(),sequence_audio::TrackMix{solo:true,..Default::default()});
 let pcm=f.0.join("solo.raw");sequence_audio::render(&j,&pcm,&cache,16000,16000,&mix,&Runner::default(),128).unwrap();
 let bytes=fs::read(pcm).unwrap();assert_eq!(bytes.len(),16000*8);
 assert!(bytes.chunks_exact(4).any(|b|f32::from_le_bytes(b.try_into().unwrap()).abs()>0.001),"routed audio must be audible");
 let out=f.0.join("multi.mp4");let blocks=f.0.join("blocks");
 fs::create_dir_all(&blocks).unwrap();
 assert!(sequence::render(&j,&out,&cache,&Runner::default(),128).is_err(),"legacy path must not overwrite overlapping audio");
 let result=sequence::render_mixed(&j,&out,&cache,&Runner::default(),128,&mix,&blocks,32).unwrap();
 assert_eq!(result["video_tracks"],2);assert_eq!(result["dialogue_tracks"],2);
 assert_eq!(result["samples_per_channel"],360*1600);assert!(out.is_file());
}

#[test]fn verified_insertion_extends_sequence_and_music_atomically(){
 use douno_core::project_v2::{Role,Source};
 let f=Fixture::new();let before=commands::view(&f.journal()).unwrap();let seq=&before.document.sequence;
 let clip=seq.tracks.iter().flat_map(|t|&t.items).find(|i|i.id==RED).unwrap();
 let Source::Media(asset)=&clip.source else{panic!("media")};
 let old=seq.frames;let at=old+3;
 f.request(0,"extend",Action::Edit{ops:vec![Edit::InsertMedia{id:"tail".into(),asset:asset.clone(),video_track:"V1".into(),dialogue_track:None,start_frame:at,frames:12,source_start:0}]}).unwrap();
 let after=commands::view(&f.journal()).unwrap();let s=&after.document.sequence;
 assert_eq!((s.frames,s.samples),(old+15,(old+15)*1600));
 assert!(s.tracks.iter().filter(|t|t.role==Role::Music).flat_map(|t|&t.items).all(|i|i.timeline.end_exclusive.ticks==old+15&&i.source_range.end_exclusive.ticks==(old+15)*1600));
 f.request(1,"undo-extension",Action::Undo).unwrap();assert_eq!(commands::view(&f.journal()).unwrap().document,before.document);
}

#[test]
fn editorial_cut_all_atomic_linked_and_replay() {
    use douno_core::project_v2::Source;
    use douno_studio::editorial::{audio_range, cut_all};
    let f = Fixture::new();
    let doc = || commands::view(&f.journal()).unwrap().document;
    let Source::Media(asset) = item(&doc(), RED).source else { panic!() };
    f.request(0, "stack", Action::Edit { ops: vec![
        Edit::AddVideoTrack{id:"V2".into()}, Edit::AddDialogueTrack{id:"A3".into()},
        Edit::InsertMedia{id:"overlay".into(),asset,video_track:"V2".into(),
            dialogue_track:Some("A3".into()),start_frame:130,frames:20,source_start:0}
    ]}).unwrap();
    let before = doc();
    assert_eq!(cut_all(&before,130,1).len(),1);
    assert!(cut_all(&before,150,1).is_empty());
    let ops = cut_all(&before,140,1);
    assert_eq!(ops.len(),2);
    let mut mixed = ops.clone();
    if let Edit::SplitVideo {at_frame,..} = &mut mixed[1] { *at_frame += 1; }
    assert!(commands::apply(&before,&mixed).is_err());
    edit_op(&f,1,"lock-overlay",Edit::SetLocked{id:"overlay".into(),locked:true}).unwrap();
    let locked = doc();
    assert!(f.request(2,"blocked",Action::Edit{ops:ops.clone()}).is_err());
    assert_eq!(doc(),locked);
    f.request(2,"restore",Action::Undo).unwrap();
    f.request(3,"cut-all",Action::Edit{ops}).unwrap();
    let after = doc();
    for (index,start) in [224000,16000].into_iter().enumerate(){
        let v = item(&after,&format!("v:all-1-140-{index}"));
        let a = item(&after,&format!("a:{}",v.id));
        assert_eq!(v.source_range.start.ticks,start);
        assert_eq!(a.source_range,v.source_range);
        assert_eq!(a.timeline,v.timeline);
        assert_eq!(v.linked_group,a.linked_group);
    }
    assert_eq!(before.sequence.frames,after.sequence.frames);
    f.request(4,"undo-all",Action::Undo).unwrap();
    assert_eq!(doc(),before);
    f.request(5,"redo-all",Action::Redo).unwrap();
    assert_eq!(doc(),after);
    let mut fractional = before;
    fractional.sequence.profile.fps = douno_core::time::Rate::FPS_29_97;
    assert_eq!(audio_range(&fractional,4,5).unwrap(),(6406,1602));
    assert!(audio_range(&fractional,5,5).is_err());
}

#[test]
fn editorial_nodes_preserve_history_and_render(){
    use douno_studio::editorial::{append_step,LookStep};
    use douno_studio::{sequence,Runner};
    let f=Fixture::new_mode(true);
    let doc=||commands::view(&f.journal()).unwrap().document;
    let proof=|name:&str|{
        let path=f.0.join(name);
        sequence::proof(&f.journal(),0,96,&path,&Runner::default()).unwrap();
        fs::read(path).unwrap()
    };
    let original=proof("original.ppm");
    let first=append_step(&doc(),RED,LookStep::Monochrome,100).unwrap();
    edit_op(&f,0,"mono",first).unwrap();
    let mono=proof("mono.ppm");
    assert_ne!(mono,original);
    let one=doc();
    let second=append_step(&one,RED,LookStep::Light,75).unwrap();
    edit_op(&f,1,"light",second).unwrap();
    let two=doc();
    let a=&one.effects[&format!("color:{RED}")].parameters["program"];
    let b=&two.effects[&format!("color:{RED}")].parameters["program"];
    assert_eq!(a["nodes"][0],b["nodes"][0]);
    assert_eq!(b["nodes"][1]["input"],1);
    assert_eq!(b["output"],2);
    assert_ne!(proof("light.ppm"),mono);
    f.request(2,"restore-mono",Action::Undo).unwrap();
    assert_eq!(proof("again.ppm"),mono);
}

#[test]
fn editorial_recut_preserves_pixels_and_rejects_animation() {
    use douno_studio::{editorial::{append_step,LookStep},sequence,Runner,timeline_effects::{Motion,Opacity}};
    let f=Fixture::new_mode(true);
    let doc=||commands::view(&f.journal()).unwrap().document;
    let proof=|name:&str|{
        let path=f.0.join(name);
        sequence::proof(&f.journal(),143,96,&path,&Runner::default()).unwrap();
        fs::read(path).unwrap()
    };
    let douno_core::project_v2::Source::Media(sha)=item(&doc(),RED).source else{panic!()};
    let motion=|opacity_keys|Edit::SetMotion{id:RED.into(),source_sha256:sha.clone(),
        motion:Motion{zoom_ppm:1100000,opacity_keys,..Default::default()}};
    edit_op(&f,0,"contrast",append_step(&doc(),RED,LookStep::Contrast,70).unwrap()).unwrap();
    edit_op(&f,1,"zoom",motion(vec![])).unwrap();
    let before=proof("before.ppm");
    let original=doc();
    let cut=Edit::SplitVideo{id:RED.into(),at_frame:140,new_id:"part".into()};
    edit_op(&f,2,"split",cut.clone()).unwrap();
    assert_eq!(item(&doc(),"part").effects.len(),2);
    assert_eq!(proof("split.ppm"),before);
    edit_op(&f,3,"trim",Edit::TrimVideo{id:"part".into(),start_frame:142,end_frame:148}).unwrap();
    assert_eq!(proof("trim.ppm"),before);
    f.request(4,"restore-trim",Action::Undo).unwrap();
    f.request(5,"restore-split",Action::Undo).unwrap();
    assert_eq!(doc(),original);
    edit_op(&f,6,"animate",motion(vec![Opacity{frame:145,value_ppm:500000,smooth:false,bezier_ppm:None}])).unwrap();
    let animated=doc();
    assert!(edit_op(&f,7,"reject",cut).is_err());
    assert_eq!(doc(),animated);
}

#[test]
fn e5_insert_overwrite_selective_sync_and_atomic_lock(){
    use commands::Splice;
    use douno_core::project_v2::Source;
    let f=Fixture::new();
    let get=||commands::view(&f.journal()).unwrap().document;
    let Source::Media(asset)=item(&get(),RED).source else{panic!()};
    f.request(0,"insert-stack",Action::Edit{ops:vec![Edit::AddVideoTrack{id:"V2".into()},
        Edit::InsertMedia{id:"overlay".into(),asset:asset.clone(),video_track:"V2".into(),dialogue_track:None,start_frame:125,frames:25,source_start:0}]}).unwrap();
    let plan=|track:&str,sync|Edit::Splice{plan:Splice{id:"shot".into(),asset:asset.clone(),track:track.into(),dialogue:None,at:140,frames:5,source_start:0,sync}};
    let initial=get();
    assert!(edit_op(&f,1,"locked",plan("V2",Some(vec!["V1".into()]))).is_err());
    assert_eq!(get(),initial);
    edit_op(&f,1,"insert",plan("V2",Some(vec![]))).unwrap();
    assert_eq!(item(&get(),"shot:part:1").timeline.start.ticks,145);
    assert_eq!(item(&get(),BLUE),item(&initial,BLUE));
    f.request(2,"back",Action::Undo).unwrap();
    edit_op(&f,3,"replace",plan("V1",None)).unwrap();
    let d=get();
    assert_eq!(d.sequence.frames,360);
    assert_eq!(item(&d,"shot:part:2").source_range.start.ticks,145*1600);
    assert_eq!(item(&d,"a:shot:part:2").timeline,item(&d,"shot:part:2").timeline);
    f.request(4,"back2",Action::Undo).unwrap();
    assert_eq!(get(),initial);
    edit_op(&f,5,"free",Edit::SetLocked{id:BLUE.into(),locked:false}).unwrap();
    edit_op(&f,6,"sync",plan("V2",Some(vec!["V1".into()]))).unwrap();
    let d=get();
    assert_eq!(d.sequence.frames,365);
    assert_eq!(item(&d,BLUE).timeline.start.ticks,155);
    assert_eq!(item(&d,"music:1").timeline.end_exclusive.ticks,365);
}

#[test]
fn e8_source_to_region_grade_is_reversible(){
    use douno_studio::{timeline_tracking::guided,Runner};
    let f=Fixture::new_mode(true);
    let j=f.journal();
    let d=commands::view(&j).unwrap().document;
    let douno_core::project_v2::Source::Media(asset)=item(&d,RED).source else{panic!()};
    f.request(0,"solo",Action::Edit{ops:vec![Edit::AddVideoTrack{id:"V2".into()},
        Edit::InsertMedia{id:"seed".into(),asset,video_track:"V2".into(),dialogue_track:None,start_frame:0,frames:1,source_start:0}]}).unwrap();
    let before=f.status();
    let r=Runner::default();
    let s=guided::pick(&j,"seed".into(),0,&r).unwrap();
    let req=guided::proposal(&j,&s,[s.w/2,s.h/2],15,25,&r).unwrap();
    assert_eq!(f.status().revision,1);
    commands::commit(&j,req).unwrap();
    assert!(guided::proposal(&j,&s,[s.w/2,s.h/2],15,25,&r).is_err());
    f.request(2,"undo-follow",Action::Undo).unwrap();
    assert_eq!(f.status().document_sha256,before.document_sha256);
}

#[test]
fn e9_otio_nested_angles_and_rejection(){
    use douno_studio::otio;
    let f=Fixture::new();let v=||commands::view(&f.journal()).unwrap();
    let mut picture=otio::picture(&v()).unwrap();
    let mut bad=picture.clone();
    bad["tracks"]["children"][0]["children"][0]["media_references"]["DEFAULT_MEDIA"]["target_url"]=serde_json::json!("file:///unknown");
    assert!(otio::import(&v(),&bad,0).is_err());
    let nested=picture["tracks"].clone();
    picture["tracks"]["children"][0]["children"]=serde_json::json!([nested]);
    f.request(0,"nested",otio::import(&v(),&picture,0).unwrap()).unwrap();
    let imported=v();
    let track=imported.document.sequence.tracks.iter().find(|t|t.id=="OT-0-1").unwrap();
    assert_eq!(track.items.len(),3);
    assert_eq!(track.items[1].source_range,item(&imported.document,BLUE).source_range);
    f.request(1,"camera1",otio::angle(&v(),"V1",10,30).unwrap()).unwrap();
    f.request(2,"camera2",otio::angle(&v(),"OT-0-1",20,5).unwrap()).unwrap();
    let d=v().document;
    let p=d.sequence.tracks.iter().find(|t|t.id=="Programa").unwrap();
    assert_eq!(p.items.len(),3);
    assert_eq!(p.items[1].source_range.start.ticks,32000);
    assert_eq!(d.sequence.samples,576000);
    assert!(otio::angle(&v(),"V1",149,2).is_err());
    f.request(3,"reverse",Action::Undo).unwrap();
    assert_eq!(item(&v().document,"angle-1-10").timeline.end_exclusive.ticks,40);
}

#[test]
fn e10_native_pcm24_matches_ffmpeg_and_routes_to_mix(){
    use douno_studio::{media_ingestion as media,sequence_audio as audio,Runner};
    let f=Fixture::new_mode(true);let j=f.journal();
    let r=Runner::default();
    let rec=media::ingest(&j,&f.0.join("music.wav"),media::Kind::Audio,0,0,"audio-import".into(),&r).unwrap();
    let path=Path::new(rec["media"]["media_path"].as_str().unwrap());
    let mut decoded=Vec::new();
    douno_media_io::pcm24::decode(path,123,8193,&mut decoded,||false).unwrap();
    let reference=std::process::Command::new("ffmpeg").args(["-v","error","-i"]).arg(path)
        .args(["-af","atrim=start_sample=123:end_sample=8316","-f","f32le","pipe:1"]).output().unwrap();
    assert!(reference.status.success());
    assert_eq!(decoded.len(),8193*8);assert!(decoded==reference.stdout);
    assert!(douno_media_io::pcm24::decode(path,u64::MAX,1,&mut vec![],||false).is_err());
    assert!(douno_media_io::pcm24::decode(path,0,1,&mut vec![],||true).is_err());
    f.request(1,"insert-audio",Action::Edit{ops:vec![Edit::AddDialogueTrack{id:"A3".into()},
        Edit::InsertAudio{id:"standalone".into(),track:"A3".into(),asset:rec["asset"].as_str().unwrap().into(),start_frame:0,source_start:123,frames:6}]}).unwrap();
    let cache=f.0.join("cache");fs::create_dir(&cache).unwrap();
    let mut mix=audio::Mix::default();mix.tracks.insert("A3".into(),audio::TrackMix{solo:true,..Default::default()});
    let report=audio::render(&j,&f.0.join("mix.raw"),&cache,0,8193,&mix,&r,128).unwrap();
    assert_eq!(report["native_pcm24_ranges"],1);
}

#[test]
fn e11_cut_oracle_rejects_single_frame_and_reused_sessions(){
    use douno_studio::{otio,editorial_trials as trials};
    let f=Fixture::new();let v=commands::view(&f.journal()).unwrap();
    let mut pic=otio::picture(&v).unwrap();
    let save=|name:&str,x:&serde_json::Value|{let p=f.0.join(name);fs::write(&p,serde_json::to_vec(x).unwrap()).unwrap();p};
    let reference=save("reference.otio",&pic);
    assert!(douno_studio::studio_tools::compare_current(&f.journal(),v.status.revision,&reference).unwrap().contains("Coinciden"));
    let mut pairs=vec![];
    for i in 0..5{
        let trial=|name:&str|{
            let file=format!("{i}-{name}.test");
            fs::write(f.0.join(&file),file.as_bytes()).unwrap();
            serde_json::json!({"otio":"reference.otio","recording":file,"elapsed_ms":100,"actions_ms":[10,20,80]})
        };
        pairs.push(serde_json::json!({"operator":format!("fixture-{i}"),"edit_first":i%2==0,"edit":trial("a"),"premiere":trial("b")}));
    }
    let mut study=serde_json::json!({"hardware":"test","task":"test","edit_build":"fixture","premiere_build":"fixture","reference":"reference.otio","pairs":pairs});
    assert_eq!(trials::study(&v,&save("test.json",&study)).unwrap()["median_time_reduction_percent"],0.);
    study["pairs"][0]["edit"]["recording"]=serde_json::json!("0-b.test");
    assert!(trials::study(&v,&save("test.json",&study)).is_err());
    pic["tracks"]["children"][0]["children"][1]["source_range"]["start_time"]["value"]=serde_json::json!(6);
    let candidate=save("candidate.otio",&pic);
    let report=trials::compare(&v,&reference,&candidate).unwrap();
    assert_eq!(report["match"],false);
    assert_eq!(report["differing_positions"],serde_json::json!([1]));
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn e16_journal_nodal_audition(){
 use douno_linear_render::{nodal::{Graph,incremental::{Session,Options,Rect}},tiles::Provider};
 let f=Fixture::new_mode(true);let st=f.status();let runner=douno_studio::Runner::default();
 let(w,h,pixels,got)=douno_studio::sequence::nodal_source(&f.journal(),st.revision,&st.document_sha256,0,160,&runner).unwrap();assert_eq!(got.document_sha256,st.document_sha256);assert_eq!(pixels.len(),w as usize*h as usize);
 let graph:Graph=serde_json::from_value(serde_json::json!({"schema":1,"width":w,"height":h,"domain":"linear709","output":"grade","nodes":[{"id":"source","op":"source","source":"journal"},{"id":"grade","op":"grade","input":"source","program":{}}]})).unwrap();
 let src=std::collections::BTreeMap::from([("journal".into(),pixels)]);let roi=Rect{x:0,y:0,w:w as usize,h:h as usize};let mut s=Session::new(Options{tile:32,workers:2,cache_bytes:8*1024*1024,pixel_budget_bytes:64*1024*1024,provider:Provider::Cpu}).unwrap();
 let (image,_)=s.render(&graph,0,roi,&src,&||false).unwrap();assert_eq!(&image,&src["journal"]);let (_,rep)=s.render(&graph,0,roi,&src,&||false).unwrap();assert_eq!(rep.cache.misses,0);
 let side=f.0.join("audition.json");douno_studio::nodal_runtime::save_audition(&f.journal(),st.revision,&st.document_sha256,0,&graph,&side).unwrap();assert_eq!(f.status().revision,st.revision);assert!(douno_studio::nodal_runtime::save_audition(&f.journal(),st.revision,&st.document_sha256,0,&graph,&f.journal().join("bad.json")).is_err());assert!(!f.journal().join("bad.json").exists());
 f.request(st.revision,"nodal-change",Action::Edit{ops:vec![Edit::AddVideoTrack{id:"New".into()}]}).unwrap();
 assert!(douno_studio::sequence::nodal_source(&f.journal(),st.revision,&st.document_sha256,0,160,&runner).is_err());assert!(douno_studio::nodal_runtime::save_audition(&f.journal(),st.revision,&st.document_sha256,0,&graph,&f.0.join("stale.json")).is_err());
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn e17_journal_spatial_selected_frames(){
 let f=Fixture::new_mode(true);let st=f.status();let r=douno_studio::Runner::default();
 let(w,h,_,_)=douno_studio::sequence::nodal_source(&f.journal(),st.revision,&st.document_sha256,0,160,&r).unwrap();
 let views:Vec<_>=[0u64,1,2].into_iter().map(|frame|serde_json::json!({"frame":frame,"intrinsics":{"fx":160,"fy":160,"cx":w as f64/2.,"cy":h as f64/2.},"pose":{"rotation":[[1,0,0],[0,1,0],[0,0,1]],"translation":[0,0,0]},"raster_sha256":""})).collect();
 let q=serde_json::json!({"revision":st.revision,"document_sha256":st.document_sha256,"side":160,"request":{"width":w,"height":h,"source_sha256":"","calibration_provenance":"synthetic","views":views,"reference_frame":0,"roi":[0,0,w,h],"radius":5,"max_error_px":1.,"stereo":null}});
 let p=f.0.join("spatial.json");fs::write(&p,serde_json::to_vec(&q).unwrap()).unwrap();let out=f.0.join("spatial-receipt.json");let v=douno_studio::nodal_runtime::journal_spatial(&f.journal(),&p,&out,&r).unwrap();assert_eq!(v["selected_frames"],serde_json::json!([0,1,2]));assert_eq!(v["report"]["sparse"]["accepted"],0);assert!(v["graph"].is_null());assert_eq!(f.status().document_sha256,st.document_sha256);assert!(douno_studio::nodal_runtime::journal_spatial(&f.journal(),&p,&f.journal().join("bad-spatial.json"),&r).is_err());
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn e18_guided_roto_editor_transaction(){
 let f=Fixture::new_mode(true);let r=douno_studio::Runner::default();
 f.request(0,"unlock-roto",Action::Edit{ops:vec![Edit::SetLocked{id:BLUE.into(),locked:false}]}).unwrap();
 f.request(1,"short-roto",Action::Edit{ops:vec![Edit::TrimVideo{id:BLUE.into(),start_frame:150,end_frame:151}]}).unwrap();
 let before=f.status();let seed=douno_studio::timeline_tracking::guided::pick(&f.journal(),BLUE.into(),0,&r).unwrap();
 let d=douno_studio::timeline_tracking::roto::draft(&f.journal(),&seed,vec![[200000,200000],[800000,200000],[800000,800000],[200000,800000]],false,&r).unwrap();
 assert_eq!(d.count,1);assert_eq!(f.status().document_sha256,before.document_sha256);assert_eq!(d.overlay(0,true).unwrap().len(),d.width*d.height*3);
 let base=f.0.join("roto-base.ppm");douno_studio::sequence::proof(&f.journal(),150,160,&base,&r).unwrap();commands::commit(&f.journal(),d.request.unwrap()).unwrap();
 let after=f.0.join("roto-after.ppm");douno_studio::sequence::proof(&f.journal(),150,160,&after,&r).unwrap();assert_ne!(fs::read(&base).unwrap(),fs::read(&after).unwrap());
 f.request(3,"undo-e18",Action::Undo).unwrap();assert_eq!(f.status().document_sha256,before.document_sha256);
}
#[test]#[ignore="requires FFmpeg and ffprobe"]
fn e18_title_matte_range_and_undo(){
 let f=Fixture::new_mode(true);let r=douno_studio::Runner::default();let title=format!("g:{}",&RED[2..]);let before=f.status();
 let seed=douno_studio::timeline_tracking::guided::pick(&f.journal(),RED.into(),20,&r).unwrap();
 let d=douno_studio::timeline_tracking::roto::draft_range(&f.journal(),&seed,vec![[10000,10000],[990000,10000],[990000,990000],[10000,990000]],false,20,21,&r).unwrap();assert!(d.request.is_none());assert_eq!(d.count,1);assert_eq!(f.status().revision,0);
 let base=f.0.join("title-base.ppm");let base2=f.0.join("title-base2.ppm");douno_studio::sequence::proof(&f.journal(),20,160,&base,&r).unwrap();douno_studio::sequence::proof(&f.journal(),21,160,&base2,&r).unwrap();
 let q=d.title_request(&f.journal(),&title,false).unwrap();commands::commit(&f.journal(),q).unwrap();let after=f.0.join("title-after.ppm");let after2=f.0.join("title-after2.ppm");douno_studio::sequence::proof(&f.journal(),20,160,&after,&r).unwrap();douno_studio::sequence::proof(&f.journal(),21,160,&after2,&r).unwrap();assert_ne!(fs::read(&base).unwrap(),fs::read(&after).unwrap());assert_eq!(fs::read(&base2).unwrap(),fs::read(&after2).unwrap());
 let v=commands::view(&f.journal()).unwrap();assert!(item(&v.document,RED).effects.is_empty());assert_eq!(item(&v.document,&title).effects.len(),1);assert!(d.title_request(&f.journal(),&title,false).is_err());
 f.request(1,"title-edit",Action::Edit{ops:vec![Edit::SetTitleText{id:title.clone(),text:"NUEVO TITULO".into(),template:"center".into()}]}).unwrap();assert_eq!(item(&commands::view(&f.journal()).unwrap().document,&title).effects.len(),1);
 f.request(2,"undo-text",Action::Undo).unwrap();f.request(3,"undo-matte",Action::Undo).unwrap();assert_eq!(f.status().document_sha256,before.document_sha256);
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn e22_kinetic_title_transaction(){
 use douno_studio::typography::kinetic as kt;
 let f=Fixture::new_mode(true);let r=douno_studio::Runner::default();let title=format!("g:{}",&RED[2..]);let before=f.status();
 let base=f.0.join("kinetic-base.ppm");douno_studio::sequence::proof(&f.journal(),20,160,&base,&r).unwrap();let mut style=kt::Style::default();style.rgb=[255,20,20];style.size=140;style.animators.push(kt::Animator::default());
 f.request(0,"kinetic-style",Action::Edit{ops:vec![Edit::SetTitleStyle{id:title.clone(),style:style.clone()}]}).unwrap();let out=f.0.join("kinetic-after.ppm");douno_studio::sequence::proof(&f.journal(),20,160,&out,&r).unwrap();assert_ne!(fs::read(&base).unwrap(),fs::read(&out).unwrap());
 let v=commands::view(&f.journal()).unwrap();assert_eq!(item(&v.document,&title).effects,vec![format!("title-style:{title}")]);assert!(item(&v.document,RED).effects.is_empty());
 style.axes.push(kt::Axis{tag:"zzzz".into(),milli:1000});assert!(f.request(1,"invalid-axis",Action::Edit{ops:vec![Edit::SetTitleStyle{id:title.clone(),style}]}).is_err());assert_eq!(f.status().revision,1);
 f.request(1,"undo-kinetic",Action::Undo).unwrap();assert_eq!(f.status().document_sha256,before.document_sha256);
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn e22_create_and_graphic_effects(){
 use douno_studio::typography::kinetic as kt;
 let f=Fixture::new_mode(true);let r=douno_studio::Runner::default();let before=f.status();let id="g:new:test".to_string();let hash=kt::journal_font_digest(&f.journal()).unwrap();
 f.request(0,"create-title",Action::Edit{ops:vec![Edit::CreateTitle{id:id.clone(),owner:RED.into(),text:"VIDEO".into(),start_frame:10,frames:50,font_sha256:hash.clone()}]}).unwrap();
 let mut style=kt::Style::default();style.font_sha256=Some(hash);style.size=200;let mut a=kt::Appearance::default();a.fill=kt::Fill::Video;a.stroke=5;a.shadow=500;a.reveal=kt::Reveal::Left;a.reveal_frames=12;a.arc=20;style.appearance=Some(a);
 let p=f.0.join("before-effects.ppm");douno_studio::sequence::proof(&f.journal(),30,160,&p,&r).unwrap();
 f.request(1,"design",Action::Edit{ops:vec![Edit::SetTitleStyle{id:id.clone(),style}]}).unwrap();let q=f.0.join("after-effects.ppm");douno_studio::sequence::proof(&f.journal(),30,160,&q,&r).unwrap();assert_ne!(fs::read(p).unwrap(),fs::read(q).unwrap());
 f.request(2,"move-title",Action::Edit{ops:vec![Edit::MoveTitle{id:id.clone(),start_frame:20,frames:60}]}).unwrap();
 f.request(3,"delete-title",Action::Edit{ops:vec![Edit::DeleteTitle{id:id.clone()}]}).unwrap();assert!(!commands::view(&f.journal()).unwrap().document.sequence.tracks.iter().flat_map(|t|&t.items).any(|i|i.id==id));
 for rev in 4..8{f.request(rev,&format!("undo-create-{rev}"),Action::Undo).unwrap();}assert_eq!(f.status().document_sha256,before.document_sha256);
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn e22_spatial_title_editor(){
 use douno_studio::typography::kinetic as kt;let f=Fixture::new_mode(true);let r=douno_studio::Runner::default();let before=f.status();let id="g:3d:test".to_string();let hash=kt::journal_font_digest(&f.journal()).unwrap();
 f.request(0,"create-spatial",Action::Edit{ops:vec![Edit::CreateTitle{id:id.clone(),owner:RED.into(),text:"O".into(),start_frame:10,frames:60,font_sha256:hash.clone()}]}).unwrap();
 let mut style=kt::Style::default();style.font_sha256=Some(hash);style.size=300;style.rgb=[220,190,100];style.spatial=Some(douno_linear_render::spatial_title::Config::default());
 let p=f.0.join("spatial-flat.ppm");douno_studio::sequence::proof(&f.journal(),30,160,&p,&r).unwrap();f.request(1,"extrude",Action::Edit{ops:vec![Edit::SetTitleStyle{id:id.clone(),style}]}).unwrap();
 let q=f.0.join("spatial-extruded.ppm");douno_studio::sequence::proof(&f.journal(),30,160,&q,&r).unwrap();assert_ne!(fs::read(p).unwrap(),fs::read(q).unwrap());
 f.request(2,"undo-spatial",Action::Undo).unwrap();f.request(3,"undo-create-spatial",Action::Undo).unwrap();assert_eq!(f.status().document_sha256,before.document_sha256);
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn e225_position_key_transaction(){
 use douno_studio::typography::kinetic as kt;
 let f=Fixture::new_mode(true);let r=douno_studio::Runner::default();let before=f.status();let id="g:e225:test".to_string();let hash=kt::journal_font_digest(&f.journal()).unwrap();
 f.request(0,"create-e225",Action::Edit{ops:vec![Edit::CreateTitle{id:id.clone(),owner:RED.into(),text:"AV".into(),start_frame:10,frames:60,font_sha256:hash.clone()}]}).unwrap();
 let p=f.0.join("e225-before.ppm");douno_studio::sequence::proof(&f.journal(),30,160,&p,&r).unwrap();
 let mut style=kt::Style::default();style.font_sha256=Some(hash);style.size=200;style.language="en".into();style.features=vec!["smcp".into(),"tnum".into()];assert!(style.put_position_key(0,[-300,0],true));assert!(style.put_position_key(40,[300,0],false));
 f.request(1,"e225-keyframes",Action::Edit{ops:vec![Edit::SetTitleStyle{id:id.clone(),style}]}).unwrap();
 let q=f.0.join("e225-after.ppm");douno_studio::sequence::proof(&f.journal(),30,160,&q,&r).unwrap();assert_ne!(fs::read(p).unwrap(),fs::read(q).unwrap());
 f.request(2,"e225-undo-style",Action::Undo).unwrap();f.request(3,"e225-undo-title",Action::Undo).unwrap();assert_eq!(f.status().document_sha256,before.document_sha256);
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn e231_live_graphic_draft(){
 use douno_studio::{preview::{Session,Mode,Frame},typography::kinetic as kt};
 use std::time::{Instant,Duration};
 fn frame(s:&Session)->Frame{let deadline=Instant::now()+Duration::from_secs(60);loop{if let Some(v)=s.take(){return v.unwrap()}assert!(Instant::now()<deadline,"monitor deadline");std::thread::sleep(Duration::from_millis(5));}}
 let f=Fixture::new_mode(true);let before=f.status();let id="g:e231:test".to_string();let hash=kt::journal_font_digest(&f.journal()).unwrap();
 f.request(0,"create-live",Action::Edit{ops:vec![Edit::CreateTitle{id:id.clone(),owner:RED.into(),text:"AV".into(),start_frame:10,frames:60,font_sha256:hash.clone()}]}).unwrap();
 let base=f.status();let monitor=Session::new();monitor.request_sequence(f.journal(),base.revision,base.document_sha256.clone(),30,Mode::Fast);let original=frame(&monitor);
 let mut style=kt::Style::default();style.font_sha256=Some(hash);style.size=200;style.position=[-250,100];
 monitor.request_graphic_draft(f.journal(),base.revision,base.document_sha256.clone(),30,id.clone(),style.clone()).unwrap();
 style.position=[350,-100];monitor.request_graphic_draft(f.journal(),base.revision,base.document_sha256.clone(),30,id.clone(),style.clone()).unwrap();
 let draft=frame(&monitor);assert_ne!(draft.rgb,original.rgb);assert_eq!(f.status().document_sha256,base.document_sha256);assert_eq!(f.status().revision,base.revision);
 f.request(1,"commit-live",Action::Edit{ops:vec![Edit::SetTitleStyle{id:id.clone(),style:style.clone()}]}).unwrap();
 let committed=f.status();monitor.request_sequence(f.journal(),committed.revision,committed.document_sha256.clone(),30,Mode::Fast);assert_eq!(frame(&monitor).rgb,draft.rgb);
 monitor.request_graphic_draft(f.journal(),base.revision,base.document_sha256.clone(),30,id,style).unwrap();
 let deadline=Instant::now()+Duration::from_secs(60);loop{if let Some(v)=monitor.take(){assert!(v.is_err());break}assert!(Instant::now()<deadline);std::thread::sleep(Duration::from_millis(5));}
 f.request(2,"undo-live",Action::Undo).unwrap();assert_eq!(f.status().document_sha256,base.document_sha256);
 f.request(3,"undo-create-live",Action::Undo).unwrap();assert_eq!(f.status().document_sha256,before.document_sha256);
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn e232_visual_transform_transaction(){
 use douno_studio::{preview::{Session,Mode,Frame},typography::kinetic as kt};use std::time::{Instant,Duration};
 fn frame(s:&Session)->Frame{let deadline=Instant::now()+Duration::from_secs(60);loop{if let Some(v)=s.take(){return v.unwrap()}assert!(Instant::now()<deadline);std::thread::sleep(Duration::from_millis(5));}}
 let f=Fixture::new_mode(true);let before=f.status();let id="g:e232:test".to_string();let hash=kt::journal_font_digest(&f.journal()).unwrap();
 f.request(0,"create-visual",Action::Edit{ops:vec![Edit::CreateTitle{id:id.clone(),owner:RED.into(),text:"AV".into(),start_frame:10,frames:60,font_sha256:hash.clone()}]}).unwrap();
 let base=f.status();let monitor=Session::new();monitor.request_sequence_pick(f.journal(),base.revision,base.document_sha256.clone(),30,Mode::Fast);let original=frame(&monitor);assert!(original.pick.as_ref().unwrap().bounds(&id).is_some());
 let mut style=kt::Style::default();style.font_sha256=Some(hash);style.size=200;style.object=Some(kt::ObjectTransform{scale:1600,rotation:35000,pivot:[50,0]});
 monitor.request_graphic_draft(f.journal(),base.revision,base.document_sha256.clone(),30,id.clone(),style.clone()).unwrap();let draft=frame(&monitor);assert_ne!(draft.rgb,original.rgb);assert_ne!(draft.pick.as_ref().unwrap().bounds(&id),original.pick.as_ref().unwrap().bounds(&id));assert_eq!(f.status().revision,base.revision);
 f.request(1,"commit-visual",Action::Edit{ops:vec![Edit::SetTitleStyle{id:id.clone(),style}]}).unwrap();let committed=f.status();monitor.request_sequence_pick(f.journal(),committed.revision,committed.document_sha256.clone(),30,Mode::Fast);let result=frame(&monitor);assert_eq!(result.rgb,draft.rgb);assert_eq!(result.pick.as_ref().unwrap().bounds(&id),draft.pick.as_ref().unwrap().bounds(&id));
 f.request(2,"undo-visual",Action::Undo).unwrap();assert_eq!(f.status().document_sha256,base.document_sha256);f.request(3,"undo-create-visual",Action::Undo).unwrap();assert_eq!(f.status().document_sha256,before.document_sha256);
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn e233_resident_graphics_parity(){
 use douno_studio::{preview::{Session,Mode,Frame},typography::kinetic as kt};use std::time::{Instant,Duration};
 fn frame(s:&Session)->Frame{let deadline=Instant::now()+Duration::from_secs(90);loop{if let Some(v)=s.take(){return v.unwrap()}assert!(Instant::now()<deadline);std::thread::sleep(Duration::from_millis(5));}}
 let f=Fixture::new_mode(true);let id="g:e233:test".to_string();let hash=kt::journal_font_digest(&f.journal()).unwrap();
 f.request(0,"create-resident",Action::Edit{ops:vec![Edit::CreateTitle{id:id.clone(),owner:RED.into(),text:"AV".into(),start_frame:10,frames:60,font_sha256:hash.clone()}]}).unwrap();
 let rev=f.status();let monitor=Session::new();monitor.request_sequence_pick(f.journal(),rev.revision,rev.document_sha256.clone(),30,Mode::Fast);let base=frame(&monitor);let mut style=kt::Style::default();style.font_sha256=Some(hash);style.size=180;let mut timings=vec![];
 for (i,x) in [-300,100,350,-150,0].into_iter().enumerate(){style.position=[x,80];style.object=Some(kt::ObjectTransform{scale:1000+i as u16*100,rotation:i as i32*8000,pivot:[0,0]});monitor.request_graphic_draft(f.journal(),rev.revision,rev.document_sha256.clone(),30,id.clone(),style.clone()).unwrap();let warm=frame(&monitor);
  let cold=Session::new();cold.request_graphic_draft(f.journal(),rev.revision,rev.document_sha256.clone(),30,id.clone(),style.clone()).unwrap();let exact=frame(&cold);assert_eq!(warm.rgb,exact.rgb,"warm/cold frame {i}");assert_eq!(warm.pick.as_ref().unwrap().bounds(&id),exact.pick.as_ref().unwrap().bounds(&id));assert_eq!(warm.decoder_opens,base.decoder_opens,"decoder reopen on same-frame graphic-only edit");let stats=warm.graphics_stats.unwrap();assert_eq!(stats.updates,(i+1)as u64);if stats.background_hits>0{assert!(stats.dirty_pixels<=stats.full_pixels);}timings.push(serde_json::json!({"warm_ms":warm.queue_to_ready_ms,"cold_ms":exact.queue_to_ready_ms,"prepare_ms":warm.prepare_ms,"render_ms":warm.elapsed_ms,"decoder_opens":warm.decoder_opens,"stats":stats}));
 }
 assert_eq!(f.status().document_sha256,rev.document_sha256);monitor.request_sequence_pick(f.journal(),rev.revision,rev.document_sha256.clone(),30,Mode::Fast);assert_eq!(frame(&monitor).rgb,base.rgb,"cancel restores prior background and all graphics");println!("E233_RESIDENT_RECEIPT {}",serde_json::to_string(&timings).unwrap());
 // A media modification cannot silently reuse the lease.
 fs::write(f.0.join("red.mp4"),b"changed media").unwrap();monitor.request_graphic_draft(f.journal(),rev.revision,rev.document_sha256,30,id,style).unwrap();let deadline=Instant::now()+Duration::from_secs(90);loop{if let Some(v)=monitor.take(){assert!(v.is_err());break}assert!(Instant::now()<deadline);std::thread::sleep(Duration::from_millis(5));}
}

#[test]#[ignore="requires FFmpeg and ffprobe"]
fn e233r_effects_tile_parity(){
 use douno_studio::{preview::{Session,Mode,Frame},typography::kinetic as kt};
 use std::time::{Instant,Duration};
 fn ready(s:&Session)->Frame{let deadline=Instant::now()+Duration::from_secs(90);loop{if let Some(v)=s.take(){return v.unwrap()}assert!(Instant::now()<deadline);std::thread::sleep(Duration::from_millis(5));}}
 let f=Fixture::new_mode(true);let id="g:e233r:effects".to_string();let hash=kt::journal_font_digest(&f.journal()).unwrap();
 f.request(0,"create-effects",Action::Edit{ops:vec![Edit::CreateTitle{id:id.clone(),owner:RED.into(),text:"O".into(),start_frame:10,frames:60,font_sha256:hash.clone()}]}).unwrap();
 let rev=f.status();let monitor=Session::new();monitor.request_sequence_pick(f.journal(),rev.revision,rev.document_sha256.clone(),30,Mode::Fast);let base=ready(&monitor);
 let mut style=kt::Style::default();style.font_sha256=Some(hash);style.size=180;style.position=[-240,0];let mut appearances=kt::Appearance::default();appearances.stroke=5;appearances.shadow=300;appearances.arc=20;style.appearance=Some(appearances.clone());let mut cases=vec![style.clone()];
 style.position=[300,0];style.put_position_key(0,[-300,0],true);style.put_position_key(40,[300,80],false);let mut animator=kt::Animator::default();animator.rotation=10000;animator.duration=40;style.animators.push(animator);cases.push(style.clone());
 appearances.fill=kt::Fill::Video;appearances.reveal=kt::Reveal::Left;appearances.reveal_frames=40;style.appearance=Some(appearances);cases.push(style.clone());
 style.appearance=None;style.animators.clear();style.position_keys.clear();style.spatial=Some(douno_linear_render::spatial_title::Config::default());cases.push(style.clone());style.spatial.as_mut().unwrap().yaw=[-30,35];style.spatial.as_mut().unwrap().depth=70;cases.push(style.clone());
 for (i,style) in cases.into_iter().enumerate(){monitor.request_graphic_draft(f.journal(),rev.revision,rev.document_sha256.clone(),30,id.clone(),style.clone()).unwrap();let warm=ready(&monitor);let cold=Session::new();cold.request_graphic_draft(f.journal(),rev.revision,rev.document_sha256.clone(),30,id.clone(),style.clone()).unwrap();let reference=ready(&cold);assert_eq!(warm.rgb,reference.rgb,"effect variant {i}");assert_eq!(warm.decoder_opens,base.decoder_opens);let stats=warm.graphics_stats.unwrap();println!("E233R_EFFECT_RECEIPT {}",serde_json::json!({"case":i,"warm_ms":warm.queue_to_ready_ms,"cold_ms":reference.queue_to_ready_ms,"stats":stats}));}
 monitor.request_sequence_pick(f.journal(),rev.revision,rev.document_sha256.clone(),30,Mode::Fast);assert_eq!(ready(&monitor).rgb,base.rgb);assert_eq!(f.status().document_sha256,rev.document_sha256);
}

#[test]#[ignore="production resolution qualification; FFmpeg, ffprobe and sufficient RAM"]
fn e234_production_graphics(){
 use douno_studio::{preview::{Session,Mode,Frame},typography::kinetic as kt};
 use douno_linear_render::raster_mask::{from_alpha16,TemporalMask};
 use std::time::{Instant,Duration};
 fn ready(s:&Session)->Frame{let deadline=Instant::now()+Duration::from_secs(180);loop{if let Some(v)=s.take(){return v.unwrap()}assert!(Instant::now()<deadline,"production preview deadline");std::thread::sleep(Duration::from_millis(2));}}
 for (profile,w,h) in [("16:9",1920usize,1080usize),("4k",3840,2160)]{
  let f=Fixture::new_profile(true,profile);let id="g:e234:masked".to_string();let font=kt::journal_font_digest(&f.journal()).unwrap();
  edit_op(&f,0,"create-production",Edit::CreateTitle{id:id.clone(),owner:RED.into(),text:"O".into(),start_frame:10,frames:60,font_sha256:font.clone()}).unwrap();
  let owner=item(&commands::view(&f.journal()).unwrap().document,RED);
  let douno_core::project_v2::Source::Media(source_sha256)=owner.source else{panic!("expected media owner")};
  let mask=from_alpha16(4,4,&[0,16000,32768,65535,65535,32768,16000,0,0,65535,0,65535,65535,0,65535,0]).unwrap();
  edit_op(&f,1,"install-matte",Edit::SetGraphicMatte{id:id.clone(),reference_id:RED.into(),source_sha256,source_start:owner.source_range.start.ticks,first:30,evidence_sha256:"a".repeat(64),mask:TemporalMask{frames:vec![mask]},inside:true}).unwrap();
  let rev=f.status();let monitor=Session::new();monitor.request_sequence_pick_resolution(f.journal(),rev.revision,rev.document_sha256.clone(),30,Mode::Fast,true);
  let initial=ready(&monitor);assert_eq!((initial.width,initial.height),(w,h));assert_eq!(initial.rgb.len(),w*h*3);
  let opens=initial.decoder_opens;assert_eq!(initial.graphics_stats.unwrap().display_encoded_pixels,(w*h)as u64);let mut style=kt::Style::default();style.font_sha256=Some(font);style.size=180;style.rgb=[240,210,170];let mut cases=vec![];
  for pos in [[-260,0],[180,80]]{style.position=pos;cases.push(style.clone());}
  style.spatial=Some(douno_linear_render::spatial_title::Config::default());cases.push(style.clone());
  let final_style=cases.last().unwrap().clone();let mut samples:Vec<serde_json::Value>=vec![];let mut final_rgb=vec![];
  for (i,style) in cases.into_iter().enumerate(){
   monitor.request_graphic_draft_resolution(f.journal(),rev.revision,rev.document_sha256.clone(),30,id.clone(),style.clone(),Mode::Fast,true).unwrap();let warm=ready(&monitor);
   let cold=Session::new();cold.request_graphic_draft_resolution(f.journal(),rev.revision,rev.document_sha256.clone(),30,id.clone(),style,Mode::Fast,true).unwrap();let oracle=ready(&cold);
   assert_eq!((warm.width,warm.height),(w,h));assert_eq!(warm.rgb,oracle.rgb,"pixel parity {profile}/{i}");assert_eq!(warm.pick.as_ref().unwrap().bounds(&id),oracle.pick.as_ref().unwrap().bounds(&id));assert_eq!(warm.decoder_opens,opens);
   if i==2{final_rgb=warm.rgb.clone();}let peak=warm.estimated_engine_peak_bytes.unwrap();let budget=warm.engine_budget_bytes.unwrap();assert!(peak<=budget);let stats=warm.graphics_stats.unwrap();assert!(stats.dirty_pixels<=stats.full_pixels);assert_eq!(stats.display_encoded_pixels,(w*h)as u64+stats.dirty_pixels);assert_eq!(stats.display_reused_pixels,stats.full_pixels-stats.dirty_pixels);
   samples.push(serde_json::json!({"case":i,"warm_ms":warm.queue_to_ready_ms,"cold_ms":oracle.queue_to_ready_ms,"render_ms":warm.elapsed_ms,"prepare_ms":warm.prepare_ms,"estimated_engine_peak_bytes":peak,"engine_budget_bytes":budget,"decoder_opens":warm.decoder_opens,"stats":stats,"backend":warm.backend}));
  }
  monitor.request_graphic_draft_resolution(f.journal(),rev.revision,rev.document_sha256.clone(),30,id.clone(),final_style.clone(),Mode::Fast,true).unwrap();let noop=ready(&monitor);assert_eq!(noop.rgb,final_rgb);assert_eq!(noop.graphics_stats.unwrap().display_encoded_pixels,samples.last().unwrap()["stats"]["display_encoded_pixels"].as_u64().unwrap());
  monitor.request_sequence_pick_resolution(f.journal(),rev.revision,rev.document_sha256.clone(),31,Mode::Fast,true);let seek=ready(&monitor);let cold=Session::new();cold.request_sequence_pick_resolution(f.journal(),rev.revision,rev.document_sha256.clone(),31,Mode::Fast,true);assert_eq!(seek.rgb,ready(&cold).rgb);drop(cold);
  monitor.request_sequence_pick_resolution(f.journal(),rev.revision,rev.document_sha256.clone(),30,Mode::Fast,true);assert_eq!(ready(&monitor).rgb,initial.rgb);assert_eq!(f.status().document_sha256,rev.document_sha256);
  monitor.clear();edit_op(&f,rev.revision,"commit-production",Edit::SetTitleStyle{id:id.clone(),style:final_style}).unwrap();let committed=f.status();monitor.request_sequence_pick_resolution(f.journal(),committed.revision,committed.document_sha256.clone(),30,Mode::Fast,true);assert_eq!(ready(&monitor).rgb,final_rgb,"committed full-resolution output must equal last draft");f.request(committed.revision,"undo-production",Action::Undo).unwrap();assert_eq!(f.status().document_sha256,rev.document_sha256);monitor.clear();
  let receipt=serde_json::json!({"profile":profile,"width":w,"height":h,"source":"repository synthetic FFmpeg fixtures, output-resolution test, not native UHD footage","samples":samples,"exact_rgb":true,"commit_parity":true,"display_cache_noop":true,"display_cache_seek_parity":true,"undo_recovery":true,"journal_isolation":true,"physical_present":false});
  println!("E234_PRODUCTION_RECEIPT {}",receipt);
  if let Some(dir)=std::env::var_os("E234_RECEIPT_DIR"){let dir=PathBuf::from(dir);fs::create_dir_all(&dir).unwrap();fs::write(dir.join(format!("e234-{}.json",if profile=="4k"{"uhd"}else{"fhd"})),serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();}
 }
}

#[test]
#[ignore="requires FFmpeg and ffprobe"]
fn studio_audio_copies_leave_timeline_intact() {
    let f=Fixture::new_mode(true);
    let before=f.status();
    let mix=douno_studio::sequence_audio::Mix{
        expected_revision:Some(before.revision),
        expected_document_sha256:Some(before.document_sha256.clone()),
        ..Default::default()
    };
    for room in [false,true] {
        let out=douno_studio::audio_copies(&f.journal(),&f.0.join("cache"),0,48000,&mix,room,&Default::default()).unwrap();
        assert!(out.join("receipt.json").is_file());
        assert_eq!(std::fs::read_dir(out).unwrap().flatten().filter(|e|e.path().extension().is_some_and(|x|x=="wav")).count(),if room{2}else{4});
        assert_eq!(before.document_sha256,f.status().document_sha256);
        assert_eq!(before.revision,f.status().revision);
    }
}

#[test]
#[ignore="requires FFmpeg and ffprobe"]
fn e243_audio_and_captions() {
 use douno_studio::{studio_tools::*,sequence_audio::Mix};
 let f=Fixture::new_mode(true);let j=f.journal();let r=Default::default();
 let v=commands::view(&j).unwrap();
 let mix=Mix{expected_revision:Some(v.status.revision),expected_document_sha256:Some(v.status.document_sha256.clone()),..Default::default()};
 let out=douno_studio::audio_copies(&j,&f.0.join("cache"),0,48000,&mix,false,&r).unwrap();
 let (nx,ny,z)=Pair{detail:true,..Default::default()}.measure(&j,0,&r).unwrap();assert_eq!(nx*ny,z.len());assert!(z.iter().all(Option::is_none));
 let mut layers=Layers::read(&out,0,v.status.document_sha256.clone(),0,30).unwrap();
 for x in &mut layers.files{x.3=true;}
 let count=v.document.sequence.tracks.len();
 let mut stale=layers.clone();stale.end=29;assert!(stale.insert(&j,&r).is_err());assert_eq!(f.status().revision,0);
 let after=layers.insert(&j,&r).unwrap();
 assert_eq!(after.document.sequence.tracks.len(),count+4);
 assert!(layers.insert(&j,&r).is_err());
 f.request(1,"undo-layers",Action::Undo).unwrap();
 assert_eq!(f.status().document_sha256,v.status.document_sha256);
 let v=commands::view(&j).unwrap();
 let track=&v.document.sequence.tracks.iter().find(|t|t.items.iter().any(|i|i.id==RED)).unwrap().id;
 let font=douno_studio::typography::kinetic::journal_font_digest(&j).unwrap();
 let action=titles(&v,track,&[Cue{start:20,end:50,text:"Hola".into()},Cue{start:70,end:100,text:"Mundo".into()}],0,font).unwrap();
 f.request(2,"captions",action).unwrap();
 assert_eq!(commands::view(&j).unwrap().document.sequence.tracks.len(),count+2);
 f.request(3,"undo-captions",Action::Undo).unwrap();
 assert_eq!(f.status().document_sha256,v.status.document_sha256);
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn e34_rhythm_and_animated_captions() {
    use douno_studio::{rhythm::{review, Review}, sequence_audio::Mix, studio_tools::*};
    let f = Fixture::new_mode(true);
    let j = f.journal();
    let v = commands::view(&j).unwrap();
    let mix = Mix {
        expected_revision: Some(v.status.revision),
        expected_document_sha256: Some(v.status.document_sha256.clone()),
        ..Default::default()
    };
    let analyze = || review(&j, &f.0.join("cache"), 5, 35, &mix, None, &Default::default());
    assert!(matches!(analyze().unwrap(), Review::Hits(_)));
    let track = &v.document.sequence.tracks.iter().find(|t|t.items.iter().any(|i|i.id==RED)).unwrap().id;
    let font = douno_studio::typography::kinetic::journal_font_digest(&j).unwrap();
    let action = animated_titles(&v, track, &[Cue{start:20,end:50,text:"Diálogo".into()}],0,font,1).unwrap();
    f.request(0,"animated",action).unwrap();
    assert!(analyze().is_err());
    f.request(1,"undo-animation",Action::Undo).unwrap();
    assert_eq!(f.status().document_sha256,v.status.document_sha256);
}

#[test]
fn e35_transcript_and_rhythm_atomic(){
 let f=Fixture::new();let before=commands::view(&f.journal()).unwrap();
 let plan=|cuts,remove|Edit::Assembly{prefix:"v:rough".into(),cuts,remove};
 for op in [plan(vec![50],vec![]),plan(vec![140,140],vec![]),plan(vec![],vec![[138,142],[141,146]]),plan(vec![],vec![[1,0]])]{
 assert!(commands::apply(&before.document,&[op]).is_err());
 }
 assert!(edit_op(&f,0,"locked",plan(vec![],vec![[136,139]])).is_err());
 edit_op(&f,0,"unlock",Edit::SetLocked{id:BLUE.into(),locked:false}).unwrap();
 let before=commands::view(&f.journal()).unwrap();
 edit_op(&f,1,"rough",plan(vec![],vec![[136,139],[142,145]])).unwrap();
 let d=commands::view(&f.journal()).unwrap().document;
 assert_eq!(d.sequence.frames,before.document.sequence.frames-6);
 assert_eq!(d.sequence.samples,before.document.sequence.samples-9600);
 let right=item(&d,"v:rough:1");
 assert_eq!(right.timeline.start.ticks,139);
 assert_eq!(right.source_range.start.ticks,145*1600);
 assert_eq!(right.timeline,item(&d,"a:v:rough:1").timeline);
 f.request(2,"reverse-rough",Action::Undo).unwrap();
 assert_eq!(commands::view(&f.journal()).unwrap().document,before.document);
 edit_op(&f,3,"rhythm",plan(vec![137,141,145],vec![])).unwrap();
 let d=commands::view(&f.journal()).unwrap().document;
 assert_eq!(d.sequence.frames,before.document.sequence.frames);
 assert_eq!(item(&d,RED).timeline.end_exclusive.ticks,137);
}

#[test]
#[ignore="requires FFmpeg and ffprobe"]
fn e37_batch_ingest_and_levels(){
 use douno_studio::{assistant_edit::*,sequence_audio::Mix};
 let f=Fixture::new_mode(true);let j=f.journal();let r=Default::default();
 let audio=f.0.join("music.wav");let cache=f.0.join("cache");
 assert!(batch(&j,0,&[audio.clone(),f.0.join("unsupported.xyz")],90,&r).is_err());
 assert_eq!(f.status().revision,0);
 let (v,n)=batch(&j,0,&[audio.clone(),audio.clone()],90,&r).unwrap();
 assert_eq!(n,1);
 assert!(batch(&j,0,&[audio],90,&r).is_err());
 let mix=Mix{expected_revision:Some(1),expected_document_sha256:Some(v.status.document_sha256),..Default::default()};
 assert_eq!(levels(&j,&cache,&mix,5,35,&r).unwrap().len(),30);
 if std::env::var_os("STUDIO_TEST_PLAYER").is_some(){audition(&j,&cache,&mix,5,20,&r).unwrap()}
 f.request(1,"undo-batch",Action::Undo).unwrap();
 assert!(douno_studio::media_ingestion::list(&commands::view(&j).unwrap().document).unwrap().is_empty());
}

#[test]
fn e40_assembly_matches_manual_otio_and_linked_samples() {
    use douno_studio::{editorial_trials, otio};
    let f=Fixture::new();
    let save=|name:&str|{
        let v=commands::view(&f.journal()).unwrap();
        let p=f.0.join(name);
        fs::write(&p,serde_json::to_vec(&otio::picture(&v).unwrap()).unwrap()).unwrap();
        let audio:Vec<_>=v.document.sequence.tracks.iter()
            .filter(|t|t.role==douno_core::project_v2::Role::Dialogue)
            .flat_map(|t|&t.items).map(|i|(i.timeline.clone(),i.source.clone(),i.source_range.clone())).collect();
        (p,audio)
    };
    edit_op(&f,0,"unlock",Edit::SetLocked{id:BLUE.into(),locked:false}).unwrap();
    edit_op(&f,1,"split",Edit::SplitVideo{id:RED.into(),at_frame:144,new_id:"manual".into()}).unwrap();
    edit_op(&f,2,"remove",Edit::RippleVideo{id:RED.into(),delta_frames:-4}).unwrap();
    let (reference,a)=save("manual.otio");
    f.request(3,"undo-remove",Action::Undo).unwrap();
    f.request(4,"undo-split",Action::Undo).unwrap();
    edit_op(&f,5,"assemble",Edit::Assembly{prefix:"text".into(),cuts:vec![],remove:vec![[140,144]]}).unwrap();
    let (new,b)=save("batch.otio");
    assert!(!a.is_empty());
    assert_eq!(a,b);
    let v=commands::view(&f.journal()).unwrap();
    assert_eq!(editorial_trials::compare(&v,&reference,&new).unwrap()["match"],true);
}

#[test]
#[ignore = "requires real media fixtures and FFmpeg; executed by editorial CI"]
fn q083_resident_ce2_warm_cold_parity(){
 use douno_studio::preview::{Session,Mode,Frame};
 use std::time::{Duration,Instant};
 fn ready(s:&Session)->Frame{let deadline=Instant::now()+Duration::from_secs(90);loop{if let Some(r)=s.take(){return r.unwrap()}assert!(Instant::now()<deadline);std::thread::sleep(Duration::from_millis(5));}}
 let f=Fixture::new_mode(true);let rev=f.status();let warm=Session::new();
 warm.request_sequence_pick(f.journal(),rev.revision,rev.document_sha256.clone(),30,Mode::Fast);let base=ready(&warm);let mut changed=false;
 for ev in [0.25f32,0.75,-0.25,0.]{
  let program=douno_linear_render::scene_program::SceneProgram{primaries:douno_color::authority::scene::primary::PrimaryStack{controls:vec![douno_color::authority::scene::primary::Control{influence:douno_color::authority::scene::primary::Influence::All,strength:1.,operations:vec![douno_color::authority::scene::primary::Primary::Exposure{ev}]}]},..Default::default()};
  let edit=Edit::SetSceneProgram{program:Some(serde_json::to_value(program).unwrap())};
  warm.request_scene_draft(f.journal(),rev.revision,rev.document_sha256.clone(),30,edit.clone(),Mode::Fast,false).unwrap();let w=ready(&warm);
  let cold=Session::new();cold.request_scene_draft(f.journal(),rev.revision,rev.document_sha256.clone(),30,edit,Mode::Fast,false).unwrap();let c=ready(&cold);
  assert_eq!(w.rgb,c.rgb,"warm/cold CE2 EV {ev}");assert_eq!(w.decoder_opens,base.decoder_opens,"resident color edit must not reopen decoder");changed|=w.rgb!=base.rgb;
  println!("Q083_CE2 {}",serde_json::json!({"ev":ev,"warm_ms":w.queue_to_ready_ms,"cold_ms":c.queue_to_ready_ms,"decoder_opens":w.decoder_opens,"warm_peak_bytes":w.estimated_engine_peak_bytes,"cold_peak_bytes":c.estimated_engine_peak_bytes}));
 }
 assert!(changed);assert_eq!(f.status().document_sha256,rev.document_sha256);
 warm.request_sequence_pick(f.journal(),rev.revision,rev.document_sha256.clone(),30,Mode::Fast);assert_eq!(ready(&warm).rgb,base.rgb,"discard must restore original");
}

#[test]
fn editorial_tools_replace_and_ripple_start_preserve_geometry_and_replay(){
 use douno_core::project_v2::Source;
 use douno_studio::editorial_tools::{replacement,Alignment,handles};
 let f=Fixture::new();let get=||commands::view(&f.journal()).unwrap().document;
 let initial=get();let Source::Media(asset)=item(&initial,RED).source else{panic!("source")};
 f.request(0,"setup",Action::Edit{ops:vec![Edit::AddVideoTrack{id:"V2".into()},Edit::InsertMedia{id:"replace-me".into(),asset:asset.clone(),video_track:"V2".into(),dialogue_track:None,start_frame:345,frames:10,source_start:3200}]}).unwrap();
 let base=get();let original=item(&base,"replace-me");let h=handles(&base,"replace-me").unwrap();assert_eq!(h.backward_ticks,3200);assert_eq!(h.duration_frames,10);
 assert!(replacement(&base,"replace-me",&asset,0,350,Alignment::Reference).is_err());
 let plan=replacement(&base,"replace-me",&asset,16000,350,Alignment::Reference).unwrap();
 assert_eq!(get(),base);
 f.request(1,"replace-reference",plan).unwrap();let replaced=get();let next=item(&replaced,"replace-me");
 assert_eq!(next.timeline,original.timeline);assert_eq!(next.source_range.start.ticks,8000);assert_eq!(replaced.sequence.frames,base.sequence.frames);
 f.request(2,"undo-replace",Action::Undo).unwrap();assert_eq!(get(),base);
 f.request(3,"redo-replace",Action::Redo).unwrap();assert_eq!(get(),replaced);
 // Original fixture has a video crossing frame 355: use a tail outside it.
 // Ripple must reject such a crossing atomically.
 assert!(edit_op(&f,4,"ripple-crossing",Edit::RippleStartVideo{id:"replace-me".into(),delta_frames:2}).is_err());
 assert_eq!(get(),replaced);
}
#[test]
fn editorial_tools_placement_and_targeted_cut(){
 use douno_core::project_v2::Source;
 use douno_studio::{editorial::cut_targeted,editorial_tools::{placement,Policy,Resolved}};
 let f=Fixture::new();let get=||commands::view(&f.journal()).unwrap().document;
 let Source::Media(asset)=item(&get(),RED).source else{panic!("source")};
 f.request(0,"setup-target",Action::Edit{ops:vec![Edit::AddVideoTrack{id:"V2".into()},Edit::InsertMedia{id:"overlay".into(),asset:asset.clone(),video_track:"V2".into(),dialogue_track:None,start_frame:125,frames:25,source_start:0}]}).unwrap();
 let base=get();let range=Resolved{source_in:0,source_out:8000,timeline_in:140,timeline_out:145};
 assert!(placement(&base,"put".into(),asset.clone(),"V2".into(),None,vec![],Policy::Reject,range).is_err());assert_eq!(get(),base);
 let plan=placement(&base,"put".into(),asset,"V2".into(),None,vec![],Policy::Overwrite,range).unwrap();f.request(1,"overwrite",plan).unwrap();
 assert_eq!(get().sequence.frames,base.sequence.frames);
 f.request(2,"undo-overwrite",Action::Undo).unwrap();assert_eq!(get(),base);
 let targets=std::collections::BTreeSet::from(["V2".to_owned()]);let cuts=cut_targeted(&base,140,3,Some(&targets));assert_eq!(cuts.len(),1);
 f.request(3,"target-cut",Action::Edit{ops:cuts}).unwrap();assert_eq!(item(&get(),BLUE),item(&base,BLUE));
}
#[test]
fn editorial_tools_ripple_start_at_tail_preserves_source_out(){
 use douno_core::project_v2::Source;
 let f=Fixture::new();let get=||commands::view(&f.journal()).unwrap().document;
 let before=get();let Source::Media(asset)=item(&before,RED).source else{panic!()};
 f.request(0,"tail-setup",Action::Edit{ops:vec![Edit::AddVideoTrack{id:"V2".into()},Edit::InsertMedia{id:"tail-edit".into(),asset,video_track:"V2".into(),dialogue_track:None,start_frame:360,frames:10,source_start:3200}]}).unwrap();
 let base=get();let old=item(&base,"tail-edit");
 edit_op(&f,1,"ripple-start",Edit::RippleStartVideo{id:"tail-edit".into(),delta_frames:2}).unwrap();
 let after=get();let n=item(&after,"tail-edit");assert_eq!(n.timeline.start.ticks,360);assert_eq!(n.timeline.end_exclusive.ticks,368);assert_eq!(n.source_range.end_exclusive.ticks,old.source_range.end_exclusive.ticks);assert_eq!(n.source_range.start.ticks,6400);assert_eq!(after.sequence.frames,368);
 f.request(2,"undo-tail",Action::Undo).unwrap();assert_eq!(get(),base);
}

#[test]
fn editorial_tools_insert_sync_independent_dialogue(){
 use douno_core::project_v2::{Role,Source,Track};
 use douno_studio::editorial_tools::{placement,Policy,Resolved};
 let f=Fixture::new();let mut doc=commands::view(&f.journal()).unwrap().document;
 let Source::Media(asset)=item(&doc,RED).source else{panic!()};
 let mut independent=doc.sequence.tracks.iter().filter(|t|t.role==Role::Dialogue).flat_map(|t|&t.items).find(|i|i.timeline.start.ticks==0).unwrap().clone();
 independent.id="independent".into();independent.linked_group=None;independent.locked=false;independent.effects.clear();
 independent.timeline.start.ticks=150;independent.timeline.end_exclusive.ticks=160;independent.source_range.end_exclusive.ticks=independent.source_range.start.ticks+16000;
 doc.sequence.tracks.push(Track{id:"A-independent".into(),name:None,role:Role::Dialogue,items:vec![independent.clone()]});doc.sequence.tracks.push(Track{id:"V2".into(),name:None,role:Role::Video,items:vec![]});doc.sequence.validate().unwrap();
 let plan=placement(&doc,"sync-put".into(),asset.clone(),"V2".into(),None,vec!["A-independent".into()],Policy::Insert,Resolved{source_in:0,source_out:8000,timeline_in:140,timeline_out:145}).unwrap();
 let Action::Edit{ops}=plan else{panic!()};let next=commands::apply(&doc,&ops).unwrap();let a=item(&next,"independent");assert_eq!(a.timeline.start.ticks,155);assert_eq!(a.source_range,independent.source_range);
 assert!(placement(&doc,"cross-put".into(),asset,"V2".into(),None,vec!["A-independent".into()],Policy::Insert,Resolved{source_in:0,source_out:8000,timeline_in:155,timeline_out:160}).is_err());
}

#[test]
fn editorial_advanced_lock_blocks_empty_destination_and_linked_group(){
 let f=Fixture::new();let get=||commands::view(&f.journal()).unwrap().document;
 edit_op(&f,0,"add-v2",Edit::AddVideoTrack{id:"V2".into()}).unwrap();
 edit_op(&f,1,"lock-v2",Edit::SetTrackLocked{track:"V2".into(),locked:true}).unwrap();let locked=get();
 assert!(douno_studio::editorial_tools::track_locked(&locked,"V2"));
 assert!(edit_op(&f,2,"move-locked",Edit::MoveVideo{id:RED.into(),track:"V2".into(),start_frame:0}).is_err());assert_eq!(get(),locked);
 f.request(2,"undo-lock",Action::Undo).unwrap();assert!(!douno_studio::editorial_tools::track_locked(&get(),"V2"));
 f.request(3,"redo-lock",Action::Redo).unwrap();assert_eq!(get(),locked);
 let v=item(&locked,RED);let group=v.linked_group.unwrap();let track=locked.sequence.tracks.iter().find(|t|t.role==douno_core::project_v2::Role::Dialogue&&t.items.iter().any(|i|i.linked_group.as_ref()==Some(&group))).unwrap().id.clone();
 edit_op(&f,4,"lock-audio",Edit::SetTrackLocked{track,locked:true}).unwrap();let before=get();
 assert!(edit_op(&f,5,"cut-locked-audio",Edit::SplitVideo{id:RED.into(),at_frame:140,new_id:"blocked".into()}).is_err());assert_eq!(get(),before);
}
#[test]
fn editorial_advanced_slide_gap_and_numeric_clamp(){
 use douno_core::project_v2::Source;
 use douno_studio::editorial_tools::{numeric_plan,TrimKind,NumericMode,delta_limits};
 let f=Fixture::new();let get=||commands::view(&f.journal()).unwrap().document;
 let Source::Media(asset)=item(&get(),RED).source else{panic!()};
 f.request(0,"setup-gap",Action::Edit{ops:vec![Edit::AddVideoTrack{id:"V2".into()},Edit::InsertMedia{id:"slide-gap".into(),asset,video_track:"V2".into(),dialogue_track:None,start_frame:125,frames:25,source_start:0}]}).unwrap();
 let before=get();let limits=delta_limits(&before,"slide-gap",TrimKind::Slide).unwrap();assert_eq!((limits.min,limits.max),(-125,210));
 let (wanted,applied,plan)=numeric_plan(&before,"slide-gap",TrimKind::Slide,"-999",NumericMode::Delta).unwrap();assert_eq!((wanted,applied),(-999,-125));
 f.request(1,"slide",plan).unwrap();let after=get();assert_eq!(item(&after,"slide-gap").timeline.start.ticks,0);assert_eq!(item(&after,"slide-gap").source_range,item(&before,"slide-gap").source_range);assert_eq!(after.sequence.frames,before.sequence.frames);
 f.request(2,"undo-slide",Action::Undo).unwrap();assert_eq!(get(),before);
}
#[test]
fn editorial_advanced_scoped_ripple_and_track_select(){
 use douno_core::project_v2::Source;use douno_studio::editorial_tools::{track_select,edit_points,EdgeKind};
 let f=Fixture::new();let get=||commands::view(&f.journal()).unwrap().document;
 let Source::Media(asset)=item(&get(),RED).source else{panic!()};
 f.request(0,"setup-scope",Action::Edit{ops:vec![Edit::AddVideoTrack{id:"V2".into()},Edit::InsertMedia{id:"scope".into(),asset,video_track:"V2".into(),dialogue_track:None,start_frame:125,frames:25,source_start:0}]}).unwrap();
 let before=get();assert!(track_select(&before,Some("V2"),140,true).contains("scope"));assert!(track_select(&before,Some("V2"),140,false).contains("scope"));assert!(!track_select(&before,Some("V2"),150,true).contains("scope"));
 assert!(edit_points(&before,Some("V1")).iter().any(|p|p.frame==150&&p.kind==EdgeKind::Both));
 edit_op(&f,1,"ripple-scope",Edit::RippleRange{prefix:"scope-r".into(),start:130,end:140,tracks:vec!["V2".into()]}).unwrap();
 let after=get();assert_eq!(item(&after,"scope").timeline.end_exclusive.ticks,130);let right=item(&after,"scope-r:v:1");assert_eq!(right.timeline.start.ticks,130);assert_eq!(right.source_range.start.ticks,15*1600);assert_eq!(item(&after,RED),item(&before,RED));assert_eq!(after.sequence.frames,before.sequence.frames);
 f.request(2,"undo-ripple-scope",Action::Undo).unwrap();assert_eq!(get(),before);
 edit_op(&f,3,"compact",Edit::CompactTrack{track:"V2".into()}).unwrap();assert_eq!(item(&get(),"scope").timeline.start.ticks,0);
}
#[test]
fn editorial_advanced_gap_union_and_move_policy(){
 use douno_core::project_v2::Source;use douno_studio::editorial_tools::{common_gaps,Policy};
 let f=Fixture::new();let get=||commands::view(&f.journal()).unwrap().document;
 let Source::Media(asset)=item(&get(),RED).source else{panic!()};
 f.request(0,"setup-move",Action::Edit{ops:vec![Edit::AddVideoTrack{id:"V2".into()},Edit::AddVideoTrack{id:"V3".into()},Edit::InsertMedia{id:"source".into(),asset:asset.clone(),video_track:"V2".into(),dialogue_track:None,start_frame:365,frames:10,source_start:0},Edit::InsertMedia{id:"target".into(),asset,video_track:"V3".into(),dialogue_track:None,start_frame:120,frames:30,source_start:0}]}).unwrap();
 let before=get();assert!(common_gaps(&before,false).is_empty());assert_eq!(common_gaps(&before,true),vec![[360,365]]);
 let op=|policy|Edit::MoveVideoPolicy{id:"source".into(),track:"V3".into(),start_frame:130,policy,sync:vec![],prefix:"mv".into()};
 assert!(edit_op(&f,1,"reject",op(Policy::Reject)).is_err());assert_eq!(get(),before);
 edit_op(&f,1,"overwrite",op(Policy::Overwrite)).unwrap();let after=get();assert_eq!(item(&after,"source").timeline.start.ticks,130);assert_eq!(item(&after,"source").source_range,item(&before,"source").source_range);assert_eq!(after.sequence.frames,before.sequence.frames);
 f.request(2,"undo-move",Action::Undo).unwrap();assert_eq!(get(),before);
}
#[test]
#[ignore="real media fixture; editorial CI"]
fn editorial_advanced_video_solo_restores_full_monitor(){
 use douno_core::project_v2::Source;use douno_studio::preview::{Session,Mode,Frame};
 fn ready(s:&Session)->Frame{let end=std::time::Instant::now()+std::time::Duration::from_secs(90);loop{if let Some(f)=s.take(){return f.unwrap()}assert!(std::time::Instant::now()<end);std::thread::sleep(std::time::Duration::from_millis(5));}}
 let f=Fixture::new_mode(true);let v=commands::view(&f.journal()).unwrap();let Source::Media(asset)=item(&v.document,BLUE).source else{panic!()};
 f.request(0,"setup-solo",Action::Edit{ops:vec![Edit::AddVideoTrack{id:"V2".into()},Edit::InsertMedia{id:"overlay-solo".into(),asset,video_track:"V2".into(),dialogue_track:None,start_frame:125,frames:25,source_start:0}]}).unwrap();
 let stamp=f.status();let s=Session::new();s.request_sequence_pick(f.journal(),stamp.revision,stamp.document_sha256.clone(),30,Mode::Fast);let full=ready(&s);
 s.request_video_solo(f.journal(),stamp.revision,stamp.document_sha256.clone(),30,"V2".into());let solo=ready(&s);assert_ne!(solo.rgb,full.rgb);
 s.request_sequence_pick(f.journal(),stamp.revision,stamp.document_sha256.clone(),30,Mode::Fast);assert_eq!(ready(&s).rgb,full.rgb);assert_eq!(f.status().document_sha256,stamp.document_sha256);
}

#[test]
fn organization_duplicate_activate_and_undo(){
 let f=Fixture::new();let before=commands::view(&f.journal()).unwrap().document;
 edit_op(&f,0,"duplicate",Edit::DuplicateSequence{id:"VersionB".into()}).unwrap();
 let stored=commands::view(&f.journal()).unwrap().document;assert_eq!(stored.sequence,before.sequence);assert_eq!(stored.effects,before.effects);
 assert_eq!(douno_studio::organization::sequence_names(&stored).unwrap().len(),2);
 edit_op(&f,1,"activate",Edit::ActivateSequence{id:"VersionB".into()}).unwrap();
 let active=commands::view(&f.journal()).unwrap().document;assert_eq!(active.sequence.id,"VersionB");assert_eq!(active.sequence.assets,before.sequence.assets);assert_eq!(active.sequence.frames,before.sequence.frames);
 for(a,b)in before.sequence.tracks.iter().zip(&active.sequence.tracks){assert_eq!(a.role,b.role);assert_ne!(a.id,b.id);for(x,y)in a.items.iter().zip(&b.items){assert_ne!(x.id,y.id);assert_eq!(x.timeline,y.timeline);assert_eq!(x.source_range,y.source_range);}}
 active.sequence.validate().unwrap();f.request(2,"undo-active",Action::Undo).unwrap();assert_eq!(commands::view(&f.journal()).unwrap().document,stored);
 f.request(3,"redo-active",Action::Redo).unwrap();assert_eq!(commands::view(&f.journal()).unwrap().document,active);
 edit_op(&f,4,"open-original",Edit::ActivateSequence{id:before.sequence.id.clone()}).unwrap();assert_eq!(commands::view(&f.journal()).unwrap().document.sequence,before.sequence);
}
#[test]
fn organization_subclip_flattening(){
 use douno_core::project_v2::Source;use douno_studio::organization::{subclips,resolve_subclip};
 let f=Fixture::new();let d=commands::view(&f.journal()).unwrap().document;let Source::Media(asset)=item(&d,RED).source else{panic!()};
 edit_op(&f,0,"subclip",Edit::CreateSubclip{id:"sub1".into(),asset:asset.clone(),name:"Take".into(),source_in:1600,source_out:17600}).unwrap();
 edit_op(&f,1,"sub-of-sub",Edit::CreateSubclip{id:"sub2".into(),asset:"sub1".into(),name:"Detail".into(),source_in:1600,source_out:8000}).unwrap();
 let next=commands::view(&f.journal()).unwrap().document;let s=subclips(&next).unwrap();assert_eq!(s["sub2"].asset,asset);assert_eq!((s["sub2"].source_in,s["sub2"].source_out),(3200,9600));
 assert_eq!(resolve_subclip(&next,"sub2",0,6400).unwrap(),(asset,3200,9600));assert!(resolve_subclip(&next,"sub2",0,6401).is_err());assert_eq!(next.sequence,d.sequence);
 edit_op(&f,2,"remove-parent-sub",Edit::RemoveSubclip{id:"sub1".into()}).unwrap();assert!(subclips(&commands::view(&f.journal()).unwrap().document).unwrap().contains_key("sub2"));
}
#[test]
fn organization_connection_follow_split_detach(){
 use douno_core::project_v2::Source;use douno_studio::organization::{connections,storyline,StoryItem};
 let f=Fixture::new();let get=||commands::view(&f.journal()).unwrap().document;let Source::Media(asset)=item(&get(),RED).source else{panic!()};
 f.request(0,"setup-connected",Action::Edit{ops:vec![Edit::AddVideoTrack{id:"V2".into()},Edit::AddVideoTrack{id:"V3".into()},Edit::InsertMedia{id:"parent".into(),asset:asset.clone(),video_track:"V2".into(),dialogue_track:None,start_frame:20,frames:30,source_start:0},Edit::InsertMedia{id:"child".into(),asset,video_track:"V3".into(),dialogue_track:None,start_frame:25,frames:10,source_start:0}]}).unwrap();
 edit_op(&f,1,"attach",Edit::SetConnection{child:"child".into(),parent:Some("parent".into()),offset:5}).unwrap();
 let before=get();assert!(edit_op(&f,2,"child-move",Edit::MoveVideo{id:"child".into(),track:"V3".into(),start_frame:40}).is_err());assert_eq!(get(),before);
 edit_op(&f,2,"parent-move",Edit::MoveVideo{id:"parent".into(),track:"V2".into(),start_frame:70}).unwrap();assert_eq!(item(&get(),"child").timeline.start.ticks,75);
 edit_op(&f,3,"split-parent",Edit::SplitVideo{id:"parent".into(),at_frame:73,new_id:"parent-right".into()}).unwrap();assert_eq!(connections(&get()).unwrap()["child"].parent,"parent-right");assert_eq!(connections(&get()).unwrap()["child"].offset,2);
 edit_op(&f,4,"primary",Edit::SetPrimaryStoryline{track:Some("V2".into())}).unwrap();assert!(matches!(storyline(&get(),"V2").unwrap().first(),Some(StoryItem::Gap{frames:70})));
 assert!(edit_op(&f,5,"delete-parent",Edit::RemoveMedia{id:"parent-right".into()}).is_err());
 edit_op(&f,5,"detach",Edit::SetConnection{child:"child".into(),parent:None,offset:0}).unwrap();edit_op(&f,6,"delete-parent-detached",Edit::RemoveMedia{id:"parent-right".into()}).unwrap();assert_eq!(item(&get(),"child").timeline.start.ticks,75);
}
#[test]
fn organization_camera_events_and_permutation(){
 use douno_core::project_v2::Source;use douno_studio::organization::{CameraCut,shuffle_order};
 let f=Fixture::new();let get=||commands::view(&f.journal()).unwrap().document;
 let Source::Media(a)=item(&get(),RED).source else{panic!()};let Source::Media(b)=item(&get(),BLUE).source else{panic!()};
 f.request(0,"camera-setup",Action::Edit{ops:vec![Edit::AddVideoTrack{id:"CamA".into()},Edit::AddVideoTrack{id:"CamB".into()},Edit::InsertMedia{id:"cam-a".into(),asset:a.clone(),video_track:"CamA".into(),dialogue_track:None,start_frame:0,frames:30,source_start:0},Edit::InsertMedia{id:"cam-b".into(),asset:b.clone(),video_track:"CamB".into(),dialogue_track:None,start_frame:0,frames:30,source_start:0}]}).unwrap();
 let base=get();edit_op(&f,1,"camera-cuts",Edit::CameraCuts{prefix:"take".into(),start:0,end:30,angles:vec!["CamA".into(),"CamB".into()],cuts:vec![CameraCut{frame:0,angle:0},CameraCut{frame:10,angle:1}]}).unwrap();let next=get();assert_eq!(item(&next,"angle-take-1").source,Source::Media(b));assert_eq!(item(&next,"angle-take-1").source_range.start.ticks,16000);
 assert_eq!(next.sequence.tracks.iter().filter(|t|t.role!=douno_core::project_v2::Role::Video).collect::<Vec<_>>(),base.sequence.tracks.iter().filter(|t|t.role!=douno_core::project_v2::Role::Video).collect::<Vec<_>>());
 edit_op(&f,2,"change-camera",Edit::ChangeCamera{id:"angle-take-1".into(),angle:"CamA".into()}).unwrap();assert_eq!(item(&get(),"angle-take-1").source,Source::Media(a));assert_eq!(item(&get(),"angle-take-1").timeline,item(&next,"angle-take-1").timeline);
 let ids=vec!["angle-take-0".into(),"angle-take-1".into()];let before=get();let order=shuffle_order(&before,"Programa",&ids,7,true).unwrap();assert_eq!(order,shuffle_order(&before,"Programa",&ids,7,true).unwrap());
 edit_op(&f,3,"permute",Edit::PermuteVideo{track:"Programa".into(),ids,order}).unwrap();assert_eq!(item(&get(),"angle-take-1").timeline.start.ticks,0);assert_eq!(get().sequence.frames,before.sequence.frames);
}
#[test]
fn organization_position_overwrite_and_stacking(){
 use douno_core::project_v2::Source;
 let f=Fixture::new();let get=||commands::view(&f.journal()).unwrap().document;let Source::Media(asset)=item(&get(),RED).source else{panic!()};
 f.request(0,"position-setup",Action::Edit{ops:vec![Edit::AddVideoTrack{id:"V2".into()},Edit::InsertMedia{id:"pos-a".into(),asset:asset.clone(),video_track:"V2".into(),dialogue_track:None,start_frame:10,frames:10,source_start:0},Edit::InsertMedia{id:"pos-b".into(),asset,video_track:"V2".into(),dialogue_track:None,start_frame:30,frames:20,source_start:0}]}).unwrap();
 edit_op(&f,1,"position",Edit::PositionVideo{id:"pos-a".into(),track:"V2".into(),start_frame:35,prefix:"pos".into()}).unwrap();let d=get();assert_eq!(item(&d,"pos-a").timeline.start.ticks,35);assert_eq!(item(&d,"pos-b").timeline.end_exclusive.ticks,35);
 edit_op(&f,2,"stack",Edit::StackVideo{id:"pos-a".into(),new_track:"Upper".into()}).unwrap();let n=get();assert_eq!(item(&n,"pos-a").timeline,item(&d,"pos-a").timeline);assert!(n.sequence.tracks.iter().find(|t|t.id=="Upper").unwrap().items.iter().any(|i|i.id=="pos-a"));
}

#[test]
fn adv_roles_markers_audio_and_visual_replay(){
 use douno_studio::{roles::{Roles,Label,markers},sequence,sequence_audio,Runner};
 use douno_core::project_v2::Role;
 let f=Fixture::new_mode(true);let j=f.journal();let r=Runner::default();
 let doc=||commands::view(&j).unwrap().document;
 let mut label=Label{name:"Entrevista".into(),color:[100,77,91],parent:Some("video".into()),enabled:true};
 let set=|l:Label|Edit::DefineRole{id:"interview".into(),label:l};
 let proof=|name:&str|{let path=f.0.join(name);sequence::proof(&j,20,96,&path,&r).unwrap();fs::read(path).unwrap()};
 let original=proof("original.ppm");
 f.request(0,"roles",Action::Edit{ops:vec![set(label.clone()),Edit::AssignRole{id:RED.into(),role:"interview".into()},Edit::IndexMarker{frame:20,text:Some("Toma".into())}]}).unwrap();
 assert_eq!(markers(&doc()).unwrap()[&20],"Toma");
 let mut cycle=label.clone();cycle.parent=Some("interview".into());assert!(commands::apply(&doc(),&[set(cycle)]).is_err());
 label.name="Plano".into();label.enabled=false;
 f.request(1,"disable",Action::Edit{ops:vec![set(label)]}).unwrap();
 let roles=Roles::load(&doc()).unwrap();assert_eq!(roles.path(roles.id(RED,&Role::Video)),"Video › Plano");
 assert_ne!(original,proof("hidden.ppm"));
 f.request(2,"restore",Action::Undo).unwrap();assert_eq!(original,proof("restored.ppm"));
 let cache=f.0.join("cache");fs::create_dir(&cache).unwrap();
 let mix=sequence_audio::Mix{stem_role:Some("music".into()),raw_dialogue:true,..Default::default()};
 let audio=|name:&str|{let out=f.0.join(name);sequence_audio::render(&j,&out,&cache,16000,16000,&mix,&r,128).unwrap();fs::read(out).unwrap()};
 assert!(audio("music.raw").iter().any(|v|*v!=0));
 let mut parent=roles.labels["audio"].clone();parent.enabled=false;
 f.request(3,"mute",Action::Edit{ops:vec![Edit::DefineRole{id:"audio".into(),label:parent}]}).unwrap();
 assert!(audio("muted.raw").iter().all(|v|*v==0));
}

#[test]
fn adv63_transition_proof_handles_and_audio(){
 use douno_linear_render::dissolve::Spec;
 use douno_studio::{sequence,sequence_audio,Runner,editorial_tools};
 let f=Fixture::new_mode(true);let j=f.journal();let r=Runner::default();
 let op=|duration|Edit::SetTransition{a:RED.into(),b:BLUE.into(),spec:Some(Spec{duration,..Default::default()}),morph:None};
 let frame=|i,name:&str|{let path=f.0.join(name);sequence::proof(&j,i,96,&path,&r).unwrap();fs::read(path).unwrap()};
 assert!(commands::apply(&commands::view(&j).unwrap().document,&[op(10)]).is_err());edit_op(&f,0,"unlock",Edit::SetLocked{id:BLUE.into(),locked:false}).unwrap();
 let a=frame(145,"a.ppm");let b=frame(154,"b.ppm");
 let v=commands::view(&j).unwrap();assert!(commands::apply(&v.document,&[op(12)]).is_err());
 f.request(1,"cut",Action::Edit{ops:vec![op(10)]}).unwrap();
 let doc=commands::view(&j).unwrap().document;
 assert_eq!(editorial_tools::handles(&doc,BLUE).unwrap().backward_ticks,0);
 assert_eq!(a,frame(145,"a2.ppm"));assert_eq!(b,frame(154,"b2.ppm"));
 let mid=frame(149,"mid.ppm");assert_ne!(mid,a);assert_ne!(mid,b);
 let cache=f.0.join("pcm");fs::create_dir(&cache).unwrap();
 let mix=sequence_audio::Mix{raw_dialogue:true,..Default::default()};
 let audio=|start,n,path:&str|{let out=f.0.join(path);sequence_audio::render(&j,&out,&cache,start,n,&mix,&r,128).unwrap();fs::read(out).unwrap()};
 let full=audio(145*1600,16000,"whole.raw");let part=audio(145*1600+333,8192,"part.raw");
 assert_eq!(&full[333*8..(333+8192)*8],part);
 f.request(2,"undo-cut",Action::Undo).unwrap();assert_ne!(frame(149,"back.ppm"),mid);
}

#[test]
fn adv62_stack_replay_proof(){
 use douno_linear_render::clip_fx::{Fx,Kind};
 use douno_studio::{sequence,Runner,timeline_effects::Motion};
 let f=Fixture::new_mode(true);let j=f.journal();
 let frame=|name:&str|{let path=f.0.join(name);sequence::proof(&j,45,96,&path,&Runner::default()).unwrap();fs::read(path).unwrap()};
 let before=frame("before.ppm");
 let view=commands::view(&j).unwrap();
 let item=view.document.sequence.tracks.iter().flat_map(|t|&t.items).find(|i|i.id==RED).unwrap();
 let douno_core::project_v2::Source::Media(source)=&item.source else{panic!("media")};
 let motion=Motion{stack:[Kind::Gradient,Kind::Grain,Kind::Blur].map(|kind|Fx{kind,..Default::default()}).to_vec(),..Default::default()};
 let op=Edit::SetMotion{id:RED.into(),source_sha256:source.clone(),motion};
 f.request(0,"filters",Action::Edit{ops:vec![op]}).unwrap();
 let after=frame("filters.ppm");assert_ne!(after,before);
 f.request(1,"undo",Action::Undo).unwrap();assert_eq!(before,frame("undo.ppm"));
 f.request(2,"redo",Action::Redo).unwrap();assert_eq!(after,frame("redo.ppm"));
}

#[test]
fn adv80_cmx_dissolve_and_report(){
 let f=Fixture::new_mode(true);
 edit_op(&f,0,"unlock",Edit::SetLocked{id:BLUE.into(),locked:false}).unwrap();
 edit_op(&f,1,"transition",Edit::SetTransition{a:RED.into(),b:BLUE.into(),spec:Some(Default::default()),morph:None}).unwrap();
 let v=commands::view(&f.journal()).unwrap();
 let path=f.0.join("cut.edl");
 let export=||douno_studio::exchange::export(&v,&path);
 export().unwrap();
 let text=fs::read_to_string(&path).unwrap();
 assert!(text.contains("D 010")&&text.contains("00:00:04:25"),"{text}");
 assert!(path.with_extension("edl.json").exists());
 assert!(export().is_err());assert_eq!(text,fs::read_to_string(&path).unwrap());
}

#[test]
fn adv65_pan_fades_seek(){
 use douno_studio::{sequence_audio,Runner,strip::Strip};
 use douno_core::project_v2::Role;
 let f=Fixture::new_mode(true);let j=f.journal();
 let cache=f.0.join("pcm");fs::create_dir(&cache).unwrap();
 let v=commands::view(&j).unwrap();
 let mut mix=sequence_audio::Mix{raw_dialogue:true,music_bus_gain:Some(0.),..Default::default()};
 for i in v.document.sequence.tracks.iter().filter(|t|t.role==Role::Dialogue).flat_map(|t|&t.items){
 mix.strips.insert(i.id.clone(),Strip{pan:1000,db_tenths:-30,fade_ms:[100,300],..Default::default()});
 }
 let audio=|start,n,path:&str|{let out=f.0.join(path);sequence_audio::render(&j,&out,&cache,start,n,&mix,&Runner::default(),128).unwrap();fs::read(out).unwrap()};
 let all=audio(0,12000,"full.raw");assert_eq!(audio(222,5000,"seek.raw"),&all[222*8..5222*8]);
 let frames:Vec<_>=all.chunks_exact(8).map(|p|[f32::from_le_bytes(p[..4].try_into().unwrap()),f32::from_le_bytes(p[4..].try_into().unwrap())]).collect();
 assert_eq!(frames[0],[0.;2]);assert!(frames.iter().all(|f|f[0]==0.));assert!(frames.iter().any(|f|f[1].abs()>0.0001));
}

#[test]
fn adv78_indexed_reuse_and_cancel(){
 use douno_studio::{sequence,Runner};
 let f=Fixture::new_mode(true);let j=f.journal();let r=Runner::default();
 let first=sequence::build_indexed(&j,&r).unwrap();assert!(first.1>0);
 assert_eq!(first,sequence::build_indexed(&j,&r).unwrap());
 let session=douno_studio::preview::Session::new();
 let rgb=|indexed|{
 session.request_indexed(j.clone(),0,first.0.clone(),45,douno_studio::preview::Mode::Fast,false,indexed);
 for _ in 0..3000{if let Some(frame)=session.take(){return frame.unwrap().rgb;}std::thread::sleep(std::time::Duration::from_millis(10));}
 panic!("timeout")
 };
 assert_eq!(rgb(false),rgb(true));
 r.cancel.store(true,std::sync::atomic::Ordering::Relaxed);
 assert!(sequence::build_indexed(&j,&r).is_err());
}

#[test]
fn adv79_usage_all_versions(){
 let f=Fixture::new();
 edit_op(&f,0,"duplicate",Edit::DuplicateSequence{id:"VersionB".into()}).unwrap();
 let d=commands::view(&f.journal()).unwrap().document;
 let index=douno_studio::usage::index(&d,4800).unwrap();
 let used=index.values().find(|u|u.path.ends_with("red.mp4")).unwrap();
 assert_eq!(used.sequences.len(),2);assert_eq!(used.intervals.len(),1);assert!(!used.unused());
}

#[test]
fn adv62_temporal_history_replay(){
 use douno_linear_render::clip_fx::{Fx,Kind};
 use douno_studio::{sequence,Runner,timeline_effects::Motion};
 let f=Fixture::new_mode(true);let j=f.journal();
 let v=commands::view(&j).unwrap();
 let red=v.document.sequence.tracks.iter().flat_map(|t|&t.items).find(|i|i.id==RED).unwrap();
 let douno_core::project_v2::Source::Media(source)=&red.source else{panic!()};
 let mut motion=Motion{stack:vec![Fx{kind:Kind::Mosh,..Default::default()},Fx{kind:Kind::Grain,..Default::default()}],..Default::default()};
 motion.stack.reverse();assert!(motion.validate(150).is_err());motion.stack.reverse();
 edit_op(&f,0,"temporal",Edit::SetMotion{id:RED.into(),source_sha256:source.clone(),motion}).unwrap();
 let frame=|name:&str|{let path=f.0.join(name);sequence::proof(&j,25,96,&path,&Runner::default()).unwrap();fs::read(path).unwrap()};
 assert_eq!(frame("cold.ppm"),frame("repeat.ppm"));
}

#[test]
#[ignore="requires FFmpeg and the platform narrator (Windows System.Speech or Flite)"]
fn adv75_generated_voice_reimport(){
 use douno_studio::{voice::*,media_ingestion,Runner};
 let f=Fixture::new_mode(true);let j=f.journal();
 let n=Narration{text:"Editorial voice test. One two three.".into(),speed:105,..Narration::default()};
 assert_eq!(n.voice, if cfg!(windows) { Voice::Windows } else { Voice::Slt });
 let v=n.generate(&j,0,&Runner::default()).unwrap();let records=media_ingestion::list(&v.document).unwrap();
 let m=records.values().find(|m|m.source_path.contains("generated-voice")).unwrap();
 let receipt:serde_json::Value=serde_json::from_slice(&fs::read(PathBuf::from(&m.source_path).with_extension("json")).unwrap()).unwrap();
 assert_eq!(receipt["sha256"],m.source_sha256);assert_eq!(receipt["preset"]["text"],n.text);
 assert_eq!(receipt["preset"]["voice"],serde_json::to_value(n.voice).unwrap());
 let resolved=receipt["resolved_voice"].as_str().unwrap();
 assert!(!resolved.trim().is_empty());
 if n.voice==Voice::Slt { assert_eq!(resolved,"slt"); }
 assert_eq!(receipt["cloned"],false);assert!(m.frames>0);
 assert_eq!(n.generate(&j,1,&Runner::default()).unwrap().status.revision,1);
}

#[test]
fn fit_picture_is_atomic_and_recoverable() {
    use douno_studio::editorial_tools::{fit_picture, Marks};
    use douno_core::project_v2::Source;
    let f = Fixture::new();
    f.request(0,"track-fit",Action::Edit{ops:vec![Edit::AddVideoTrack{id:"V2".into()}]}).unwrap();
    let view = || commands::view(&f.journal()).unwrap().document;
    let d = view();
    let Source::Media(asset) = &item(&d,RED).source else { panic!() };
    let marks = Marks{source_in:Some(100),source_out:Some(12900),timeline_in:Some(1),timeline_out:Some(5)};
    let plan = |m| fit_picture(&d,"fit",asset,"V2",m);
    for bad in [Marks{timeline_out:Some(66),..marks}, Marks{source_in:Some(-1),..marks},
                Marks{source_out:None,..marks}, Marks{source_out:Some(i64::MAX),..marks}] {
        assert!(plan(bad).is_err());
    }
    assert!(fit_picture(&d,"fit",asset,"V1",marks).is_err());
    f.request(1,"fit-picture",plan(marks).unwrap()).unwrap();
    let fitted = view();
    let clips = &fitted.sequence.tracks.iter().find(|t| t.id=="V2").unwrap().items;
    assert_eq!(clips.iter().map(|x| x.source_range.start.ticks).collect::<Vec<_>>(), [100,3300,6500,9700]);
    f.request(2,"undo-fit",Action::Undo).unwrap();
    assert_eq!(view(),d);
    f.request(3,"redo-fit",Action::Redo).unwrap();
    assert_eq!(view(),fitted);
}

#[test]
#[ignore="requires FFmpeg, ffprobe and a system font"]
fn studio_unified_reopen_export() {
    use douno_core::project_v2::{Role, Source};
    use douno_studio::{sequence, sequence_audio, strip::Strip, timeline_effects::Motion,
        typography::kinetic, Runner};
    let f = Fixture::new_mode(true);
    let j = f.journal();
    let r = Runner::default();
    let doc = commands::view(&j).unwrap().document;
    let Source::Media(asset) = &item(&doc, RED).source else { panic!() };
    let proof = |name: &str| {
        let path = f.0.join(name);
        sequence::proof(&j,20,160,&path,&r).unwrap();
        fs::read(path).unwrap()
    };
    let initial = proof("initial.ppm");
    let motion = Motion { zoom_ppm:1000000, opacity_ppm:1000000,
        exposure_milli_ev:-800, ..Default::default() };
    f.request(0,"grade",Action::Edit{ops:vec![Edit::SetMotion{
        id:RED.into(),source_sha256:asset.clone(),motion}]}).unwrap();
    let graded = proof("graded.ppm");
    assert_ne!(initial,graded);
    f.request(1,"matte",Action::Edit{ops:vec![Edit::SetRotoMask{
        id:RED.into(),source_sha256:asset.clone(),feather_ppm:0,
        points_ppm:vec![[200000,200000],[800000,200000],[800000,800000],[200000,800000]]}]}).unwrap();
    let masked = proof("masked.ppm");
    assert_ne!(graded,masked);
    let font = kinetic::journal_font_digest(&j).unwrap();
    let receipt = f.request(2,"text",Action::Edit{ops:vec![Edit::CreateTitle{
        id:"g:new:studio".into(),owner:RED.into(),text:"MONTAJE".into(),
        start_frame:10,frames:50,font_sha256:font}]}).unwrap();
    let titled = proof("titled.ppm");
    assert_ne!(masked,titled);
    f.request(3,"undo",Action::Undo).unwrap();
    assert_eq!(proof("undone.ppm"),masked);
    f.request(4,"redo",Action::Redo).unwrap();
    let reopened = commands::view(&f.journal()).unwrap();
    assert_eq!(reopened.status.document_sha256,receipt.document_sha256);
    assert_eq!(proof("reopened.ppm"),titled);
    let mut mix = sequence_audio::Mix{raw_dialogue:true,..Default::default()};
    for clip in reopened.document.sequence.tracks.iter().filter(|t|t.role==Role::Dialogue).flat_map(|t|&t.items){
        mix.strips.insert(clip.id.clone(),Strip{db_tenths:-30,fade_ms:[100,300],..Default::default()});
    }
    assert!(!mix.strips.is_empty());
    let out=f.0.join("studio.mp4");
    let blocks=f.0.join("blocks");
    let cache=f.0.join("cache");
    for dir in [&blocks,&cache] { fs::create_dir(dir).unwrap(); }
    let report=sequence::render_mixed(&j,&out,&cache,&r,128,&mix,&blocks,32).unwrap();
    assert_eq!(report["samples_per_channel"],360*1600);
    let probe=std::process::Command::new("ffprobe").args(["-v","error","-count_frames",
        "-show_entries","stream=codec_type,nb_read_frames,sample_rate","-of","json"]).arg(out).output().unwrap();
    assert!(probe.status.success());
    let data:serde_json::Value=serde_json::from_slice(&probe.stdout).unwrap();
    let streams=data["streams"].as_array().unwrap();
    assert!(streams.iter().any(|s|s["codec_type"]=="video" && s["nb_read_frames"]=="360"));
    assert!(streams.iter().any(|s|s["codec_type"]=="audio" && s["sample_rate"]=="48000"
        && s["nb_read_frames"].as_str().unwrap().parse::<u64>().unwrap()>0));
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn mastering_dialogue_ranges_match_wav_and_profile() {
    use douno_studio::{audio_dsp::Mains, sequence_audio as audio, Runner};
    let f=Fixture::new_mode(true);
    let j=f.journal();
    let r=Runner::default();
    let cache=f.0.join("sources");
    let blocks=f.0.join("blocks");
    let mut mix=audio::Mix{raw_dialogue:true,..Default::default()};
    mix.dsp.dialogue.hum=Mains::Hz60;
    mix.match_dialogue_lufs=Some(-23);
    mix.dsp.dialogue.quiet_db=12.;
    mix.dsp.dialogue.duck_db=15.;
    mix.dsp.dialogue.threshold_db=-48.;
    mix.dsp.compressor.enabled=true;
    let wav=f.0.join("output.wav");
    let report=audio::render_wav(&j,&wav,&cache,0,152000,&mix,&r,128,&blocks,128).unwrap();
    assert!(report["mix"]["dsp"]["max_music_reduction_db"].as_f64().unwrap()>14.);
    assert_eq!(report["clip_match"]["matched"],1);
    let profile=f.0.join("profile.json");
    audio::save_profile(&j,&profile,&mix).unwrap();
    let mut saved=audio::load_profile(&j,&profile).unwrap();
    let range=f.0.join("excerpt.raw");
    let receipt=audio::render_cached(&j,&range,&cache,84237,17003,&saved,&r,128,&blocks,128).unwrap();
    assert_eq!(receipt["mix"]["dsp_checkpoints"]["restored_frames"],65536);
    let pcm=fs::read(wav).unwrap();
    assert_eq!(&pcm[56+84237*8..56+101240*8],fs::read(&range).unwrap());
    saved.dialogue_bus_gain=0.;
    let other=audio::render_cached(&j,&f.0.join("other.raw"),&cache,84237,17003,&saved,&r,128,&blocks,128).unwrap();
    assert_eq!(other["mix"]["dsp_checkpoints"]["restored_frames"],0);
    assert_eq!(other["mix"]["dsp"]["ducked_frames"],0);
    assert_eq!(f.status().revision,0);
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn mastering_two_pass_matches_and_protects_silence_and_revision() {
    use douno_studio::{sequence_audio as audio,Runner};
    let f=Fixture::new_mode(true);
    let j=f.journal();
    let r=Runner::default();
    let cache=f.0.join("sources");
    let mut mix=audio::Mix{raw_dialogue:true,..Default::default()};
    let m=audio::match_loudness(&j,&cache,&mix,-23.,&r).unwrap();
    assert!((m.after_lufs+23.).abs()<0.1 && m.peak_dbtp< -1. && !m.limited,"{m:?}");
    assert_eq!(m.revision,0);
    mix.master_gain=0.;
    assert!(audio::match_loudness(&j,&cache,&mix,-23.,&r).is_err());
    mix.expected_revision=Some(1);
    assert!(audio::match_loudness(&j,&cache,&mix,-16.,&r).is_err());
    assert_eq!(f.status().revision,0);
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn mastering_retime_and_sdr_layer_real_delivery() {
    use douno_linear_render::color_program::VisualGrade;
    use douno_studio::{cut_room,retime_edit,sequence,sequence_audio as audio,timeline_color,Runner};
    use std::process::Command;
    let scratch=Fixture::new();
    let dir=&scratch.0;
    let r=Runner::default();
    let j=dir.join("Cámara 1.edit");
    let src=dir.join("prueba color y audio.mp4");
    let made=Command::new("ffmpeg").args(["-v","error","-f","lavfi","-i","testsrc2=size=160x96:rate=30",
        "-f","lavfi","-i","sine=frequency=440:sample_rate=48000","-t","4","-c:v","libx264","-pix_fmt","yuv420p",
        "-x264-params","colorprim=bt709:transfer=bt709:colormatrix=bt709",
        "-color_primaries","bt709","-color_trc","bt709","-colorspace","bt709","-color_range","tv","-c:a","aac"])
        .arg(&src).status().unwrap();
    assert!(made.success());
    let original=fs::read(&src).unwrap();
    commands::create(&j,"test").unwrap();
    let registered=cut_room::import(&j,0,&[src.clone()],90,false,false,&r).unwrap();
    let (id,change)=cut_room::placement(&registered.view,&registered.sources[0],"V1",0,0,Some(60)).unwrap();
    let commit=|expected_revision,req:&str,change|commands::commit(&j,Request{expected_revision,request_id:req.into(),change}).unwrap();
    let added=commit(1,"insert",change);
    let speed=retime_edit::Settings{rate_permille:1250,optical:false};
    let v=retime_edit::apply(&j,&id,2,&added.document_sha256,speed,&r).unwrap();
    assert_eq!(v.status.revision,3);
    assert_eq!(v.document.sequence.samples,96000);
    assert!(retime_edit::apply(&j,&id,2,&added.document_sha256,speed,&r).is_err());
    assert_eq!(commit(3,"undo",Action::Undo).document_sha256,added.document_sha256);
    assert_eq!(commit(4,"redo",Action::Redo).document_sha256,v.status.document_sha256);

    let frames=[11,12,35,36];
    let proof=|label:&str,f:u64|{
        let path=dir.join(format!("{label}-{f}.ppm"));
        sequence::proof(&j,f,96,&path,&r).unwrap();
        fs::read(path).unwrap()
    };
    let baseline=frames.map(|f|proof("before",f));
    let adjustment=timeline_color::Adjustment{id:"color:range".into(),name:"Mono".into(),start:12,end:36,
        enabled:true,grade:VisualGrade{saturation_ppm:0,..Default::default()}};
    commit(5,"range",Action::Edit{ops:vec![Edit::SetTimelineColor{adjustment}]});
    let graded=frames.map(|f|proof("graded",f));
    for i in 0..4{assert_eq!(graded[i]!=baseline[i],i==1||i==2,"frame {}",frames[i]);}
    let cache=dir.join("acache");
    let mut mix=audio::Mix{raw_dialogue:true,..Default::default()};
    mix.dsp.dialogue.hum=douno_studio::audio_dsp::Mains::Hz60;
    let level=audio::match_loudness(&j,&cache,&mix,-18.,&r).unwrap();
    mix.dsp.output_trim_db=level.trim_db;
    let out=dir.join("final.mp4");
    let result=sequence::render_mixed(&j,&out,&cache,&r,128,&mix,&dir.join("blocks"),64).unwrap();
    assert_eq!(result["samples_per_channel"],96000);
    let checked=Command::new("ffprobe").args(["-v","error","-count_frames","-show_streams","-of","json"]).arg(&out).output().unwrap();
    let info:serde_json::Value=serde_json::from_slice(&checked.stdout).unwrap();
    assert_eq!(info["streams"][0]["nb_read_frames"],"60");
    assert_eq!(info["streams"][0]["color_space"],"bt709");
    assert_eq!(info["streams"][1]["sample_rate"],"48000");
    assert_eq!(info["streams"][1]["duration_ts"],96000);
    let sound=Command::new("ffmpeg").args(["-v","error","-i"]).arg(&out)
        .args(["-vn","-ac","1","-ar","48000","-f","f32le","pipe:1"]).output().unwrap();
    assert!(sound.status.success());
    let x:Vec<_>=sound.stdout.chunks_exact(4).map(|p|f32::from_le_bytes(p.try_into().unwrap())).collect();
    let cycles=x[24000..72000].windows(2).filter(|p|p[0]<=0. && p[1]>0.).count();
    assert!((437..=443).contains(&cycles),"{cycles} Hz");
    assert_eq!(original,fs::read(src).unwrap());
}

/// Paridad nativa fase 2: lift/extract/dup/sel/trk-/rename como ops
/// Edit journaladas con undo exacto, sobre el fixture demo del repo
/// (sin material de Mau).
#[test]
fn paridad_nativa_lift_extract_dup_sel_rename_remove_track() {
    let f = Fixture::new();
    let doc = || commands::view(&f.journal()).unwrap().document;
    let item = |d: &migration::Document, id: &str| {
        d.sequence.tracks.iter().flat_map(|t| &t.items).find(|i| i.id == id).cloned()
    };
    let inicial = f.status();
    // BLUE nace bloqueado: desbloquear para lift/extract.
    f.request(0, "unlock-blue", Action::Edit { ops: vec![Edit::SetLocked { id: BLUE.into(), locked: false }] }).unwrap();
    // ed.lift 100..200 en V1: hueco, posteriores NO se mueven.
    f.request(1, "lift", Action::Edit { ops: vec![Edit::LiftRange {
        prefix: "lift".into(), start: 100, end: 200, tracks: vec!["V1".into()],
    }] }).unwrap();
    let d = doc();
    assert_eq!(item(&d, RED).unwrap().timeline.end_exclusive.ticks, 100);
    assert!(item(&d, BLUE).is_none(), "interior del lift fuera");
    let derecha = item(&d, "lift:v:1").expect("derecha de BLUE partida en 200");
    assert_eq!((derecha.timeline.start.ticks, derecha.timeline.end_exclusive.ticks), (200, 240));
    assert_eq!(item(&d, GREEN).unwrap().timeline.start.ticks, 240, "lift no desplaza");
    assert_eq!(d.sequence.frames, 360);
    f.request(2, "undo-lift", Action::Undo).unwrap();
    assert_eq!(item(&doc(), BLUE).unwrap().timeline.start.ticks, 150);
    // ed.extract 100..200 en V1 (ripple_range): cierra el hueco.
    f.request(3, "extract", Action::Edit { ops: vec![Edit::RippleRange {
        prefix: "ext".into(), start: 100, end: 200, tracks: vec!["V1".into()],
    }] }).unwrap();
    let d = doc();
    assert_eq!(item(&d, "ext:v:1").unwrap().timeline.start.ticks, 100);
    assert_eq!(item(&d, GREEN).unwrap().timeline.start.ticks, 140, "extract desplaza -100");
    f.request(4, "undo-extract", Action::Undo).unwrap();
    // ed.dup: copia de RED en V2 a la misma hora; diálogo/título
    // copiados a pistas deterministas sin pisar los originales.
    f.request(5, "v2", Action::Edit { ops: vec![Edit::AddVideoTrack { id: "V2".into() }] }).unwrap();
    f.request(6, "dup", Action::Edit { ops: vec![Edit::DuplicateVideo {
        id: RED.into(), new_id: "copia-rojo".into(), track: "V2".into(), start_frame: 0,
    }] }).unwrap();
    let d = doc();
    let copia = item(&d, "copia-rojo").unwrap();
    assert_eq!((copia.timeline.start.ticks, copia.timeline.end_exclusive.ticks), (0, 150));
    assert!(!copia.locked);
    let dialogo = item(&d, "a:copia-rojo").expect("diálogo enlazado copiado");
    assert_eq!(dialogo.linked_group.as_deref(), Some("dup:copia-rojo"));
    assert_eq!(copia.linked_group.as_deref(), Some("dup:copia-rojo"));
    assert!(d.sequence.tracks.iter().any(|t| t.id == "A-dup:copia-rojo"));
    assert!(item(&d, "copia-rojo:g:1").is_some(), "título propio copiado");
    assert!(d.sequence.compositions.contains_key("copia-rojo:title:1"));
    // Destino ocupado e id en uso rechazan sin publicar.
    assert!(f.request(7, "dup-ocupado", Action::Edit { ops: vec![Edit::DuplicateVideo {
        id: RED.into(), new_id: "otra".into(), track: "V2".into(), start_frame: 10,
    }] }).is_err());
    assert_eq!(f.status().revision, 7);
    // ed.rename: nombre en documento, id estable; null lo retira.
    f.request(7, "rename", Action::Edit { ops: vec![Edit::RenameTrack {
        track: "V2".into(), name: Some("  Principal  ".into()),
    }] }).unwrap();
    let d = doc();
    assert_eq!(d.sequence.tracks.iter().find(|t| t.id == "V2").unwrap().name.as_deref(), Some("Principal"));
    // ed.sel: selección/playhead journalados en params proyecto|*.
    f.request(8, "sel", Action::Edit { ops: vec![Edit::SetSelection {
        selection: Some("copia-rojo".into()), clear_selection: false, playhead: Some(42),
    }] }).unwrap();
    let params = douno_studio::params_ecap::params(&doc()).unwrap();
    assert_eq!(params["proyecto|proyecto|selection"],
        douno_core::ParamValue::Text { v: "copia-rojo".into() });
    assert_eq!(params["proyecto|proyecto|playhead"],
        douno_core::ParamValue::Num { v: 42.0 });
    assert!(f.request(9, "sel-mala", Action::Edit { ops: vec![Edit::SetSelection {
        selection: Some("no-existe".into()), clear_selection: false, playhead: None,
    }] }).is_err());
    // ed.trk-: quitar V2 se lleva la copia y su título; el diálogo
    // superviviente se desenlaza declarado, no se borra.
    f.request(9, "trk-menos", Action::Edit { ops: vec![Edit::RemoveTrack { track: "V2".into() }] }).unwrap();
    let d = doc();
    assert!(!d.sequence.tracks.iter().any(|t| t.id == "V2"));
    assert!(item(&d, "copia-rojo").is_none());
    assert!(item(&d, "copia-rojo:g:1").is_none(), "título propio con su clip");
    let dialogo = item(&d, "a:copia-rojo").expect("diálogo superviviente");
    assert_eq!(dialogo.linked_group, None, "desenlazado declarado");
    // Última pista de vídeo y pista desconocida abstienen.
    assert!(f.request(10, "trk-v1", Action::Edit { ops: vec![Edit::RemoveTrack { track: "V1".into() }] }).is_err());
    assert!(f.request(10, "trk-nope", Action::Edit { ops: vec![Edit::RemoveTrack { track: "nope".into() }] }).is_err());
    assert_eq!(f.status().revision, 10);
    // Undo en cadena hasta el inicio: documento exacto inicial
    // salvo el desbloqueo de BLUE (rev 1), que también se deshace.
    let mut rev = 10;
    while rev > 0 {
        // Las revisiones de undo también cuentan: se deshace por
        // historial hasta agotar undo_depth.
        if f.status().undo_depth == 0 { break; }
        f.request(rev, &format!("undo-{rev}"), Action::Undo).unwrap();
        rev += 1;
    }
    assert_eq!(f.status().document_sha256, inicial.document_sha256);
}

/// ex.out nativo real: MP4 de programa completo en entregas/ con
/// recibo verificable, sin sobrescribir (fixture demo del repo).
#[test]
fn ex_out_nativo_entrega_real_con_recibo() {
    let f = Fixture::new();
    let view = commands::view(&f.journal()).unwrap();
    let a = serde_json::json!({"out": "prog.mp4"});
    let v = douno_studio::ecap_nativo::entregar_ex_out(
        &f.journal(), &view.document, view.status.revision,
        &view.status.document_sha256, &a, false);
    assert_eq!(v["ok"], serde_json::json!(1), "{v}");
    assert_eq!(v["ruta"], serde_json::json!("programa_completo_mp4"));
    let salida = f.journal().join("entregas/prog.mp4");
    let recibo = f.journal().join("entregas/prog.mp4.recibo.json");
    assert!(salida.is_file() && recibo.is_file());
    let recibo_v: serde_json::Value =
        serde_json::from_slice(&fs::read(&recibo).unwrap()).unwrap();
    assert_eq!(recibo_v["revision"], serde_json::json!(view.status.revision));
    assert_eq!(recibo_v["archivos"][0]["sha256"],
        serde_json::json!(douno_studio::hash(&salida).unwrap()));
    // Segunda vez: abstención, archivo intacto.
    let antes = fs::read(&salida).unwrap();
    let v = douno_studio::ecap_nativo::entregar_ex_out(
        &f.journal(), &view.document, view.status.revision,
        &view.status.document_sha256, &a, false);
    assert_eq!(v["abst"], serde_json::json!(1), "{v}");
    assert_eq!(fs::read(&salida).unwrap(), antes);
}
