use douno_studio::{commands::{self, Action, Edit, Request}, migration, load};
use std::{fs, path::{Path, PathBuf}, sync::atomic::{AtomicUsize,Ordering}};
const RED:&str="v:8cf4422ae61ce38038243bbb";
const BLUE:&str="v:bfecacfbe2360231c1f4ce0f";
struct Fixture(PathBuf);
impl Drop for Fixture {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
impl Fixture {
    fn new()->Self {
        static N:AtomicUsize=AtomicUsize::new(0);
        let p=std::env::temp_dir().join(format!("studio-pr004-{}-{}",std::process::id(),N.fetch_add(1,Ordering::Relaxed)));
        fs::create_dir(&p).unwrap();
        let demo=Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo");
        for f in ["red.mp4","blue.mp4","green.mp4","music.wav","production.studio.json"] {fs::copy(demo.join(f),p.join(f)).unwrap();}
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
    let path=f.0.join("oversize.json");fs::write(&path,vec![b' ';65537]).unwrap();assert!(commands::read_request(&path).is_err());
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
