use douno_core::project_v2::Source;
use douno_studio::{hash, load, migration::*, read_frames};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
struct Demo(PathBuf);
impl Drop for Demo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Demo {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "studio-schema2-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo");
        for f in [
            "red.mp4",
            "blue.mp4",
            "green.mp4",
            "music.wav",
            "production.studio.json",
        ] {
            fs::copy(base.join(f), dir.join(f)).unwrap();
        }
        Self(dir)
    }
    fn input(&self) -> PathBuf {
        self.0.join("production.studio.json")
    }
    fn out(&self) -> PathBuf {
        self.0.join("new.json")
    }
    fn import(&self) -> Document {
        migrate(&self.input(), &self.out()).unwrap()
    }
    fn edit(&self, f: impl FnOnce(&mut Value)) {
        let mut v: Value = serde_json::from_slice(&fs::read(self.input()).unwrap()).unwrap();
        f(&mut v);
        fs::write(self.input(), serde_json::to_vec(&v).unwrap()).unwrap();
    }
}
#[test]
fn demo_roundtrip() {
    let d = Demo::new();
    let raw = fs::read(d.input()).unwrap();
    let doc = d.import();
    let p = load(&d.input()).unwrap();
    assert_eq!(p, load(&d.out()).unwrap());
    assert_eq!(doc.settings["music_gain"], 0.22);
    assert!(doc.warnings.iter().any(|s| s.contains("fixture_note")));
    let seq = &doc.sequence;
    assert_eq!((seq.frames, seq.samples), (360, 576000));
    let [v, a, m, g] = &seq.tracks[..] else {
        panic!()
    };
    assert_eq!(
        (v.items.len(), a.items.len(), m.items.len(), g.items.len()),
        (3, 2, 1, 2)
    );
    for (i, c) in v.items.iter().enumerate() {
        let s = &p.shots[i];
        assert_eq!(c.id, format!("v:{}", s.id));
        assert_eq!(c.locked, s.locked);
        assert_eq!(c.source, Source::Media(s.sha256.clone()));
        assert_eq!(c.source_range.start.ticks, s.start as i64 * 1600);
        assert_eq!(c.timeline.start.ticks, [0, 150, 240][i]);
        assert_eq!(c.timeline.end_exclusive.ticks, [150, 240, 360][i]);
    }
    assert_eq!(a.items[1].timeline, v.items[2].timeline);
    assert_eq!(
        m.items[0].source,
        Source::Loop(hash(Path::new(&p.music)).unwrap())
    );
    assert_eq!(g.items[0].timeline.end_exclusive.ticks, 135);
    assert_eq!(g.items[1].timeline.start.ticks, 240);
    let restored = d.0.join("restored.json");
    restore(&d.out(), &restored).unwrap();
    assert_eq!(fs::read(restored).unwrap(), raw);
    assert_eq!(fs::read(d.input()).unwrap(), raw);
    assert!(migrate(&d.input(), &d.out()).is_err());
    assert!(restore(&d.out(), &d.input()).is_err());
}
#[test]
fn reject_overlaps_and_broken_links() {
    let d = Demo::new();
    let seq = d.import().sequence;
    seq.validate().unwrap();
    let mut q = seq.clone();
    q.tracks[0].items[1].timeline.start.ticks -= 1;
    q.tracks[0].items[1].timeline.end_exclusive.ticks -= 1;
    assert!(q.validate().is_err());
    let mut q = seq.clone();
    q.tracks[1].items[0].locked = true;
    assert!(q.validate().is_err());
    let mut q = seq.clone();
    q.tracks[0].items[0].source_range.end_exclusive.ticks += 1;
    assert!(q.validate().is_err());
    let mut q = seq.clone();
    q.tracks[1].items.clear();
    assert!(q.validate().is_err());
    let mut q = seq.clone();
    let mut layer = q.tracks[0].clone();
    layer.id = "V2".into();
    layer.items = vec![layer.items[1].clone()];
    layer.items[0].id = "overlay".into();
    q.tracks.push(layer);
    q.validate().unwrap();
}
#[test]
fn never_discard_v2_edits() {
    let d = Demo::new();
    let mut doc = d.import();
    doc.sequence.tracks[0].items[1].locked = false;
    doc.sequence.validate().unwrap();
    fs::write(d.out(), serde_json::to_vec(&doc).unwrap()).unwrap();
    assert!(load(&d.out()).is_err());
    let path = d.0.join("loss.json");
    assert!(restore(&d.out(), &path).is_err());
    assert!(!path.exists());
}
#[test]
fn changed_media_does_not_publish() {
    let d = Demo::new();
    let raw = fs::read(d.input()).unwrap();
    fs::write(d.0.join("blue.mp4"), b"changed").unwrap();
    assert!(migrate(&d.input(), &d.out()).is_err());
    assert!(!d.out().exists());
    assert_eq!(fs::read(d.input()).unwrap(), raw);
}
#[test]
fn invalid_range_is_atomic() {
    let d = Demo::new();
    d.edit(|v| v["shots"][0]["start"] = json!(u64::MAX));
    assert!(migrate(&d.input(), &d.out()).is_err());
    assert!(!d.out().exists());
}
#[test]
fn remap_local_styles_to_stable_owner() {
    let d = Demo::new();
    fs::write(d.0.join("style.json"), r#"{"layers":{"1":{}}}"#).unwrap();
    d.edit(|v| {
        v["video_backend"] = json!("native");
        for i in [0, 2] {
            v["shots"][i]["native_style"] = json!("style.json");
        }
    });
    let doc = d.import();
    assert_eq!(doc.effects.len(), 2);
    for fx in doc.effects.values() {
        assert!(fx.parameters["layers"].get(&fx.owner).is_some());
        assert!(fx.parameters["layers"].get("1").is_none());
    }
    fs::write(d.0.join("style.json"), "{}").unwrap();
    assert!(load(&d.out()).is_err());
}
#[test]
fn legacy_reading_budget_parity() {
    for n in 0..=80 {
        let old = if n == 0 {
            0
        } else {
            ((0.7 + n as f64 / 18.).max(2.6) * 30.).ceil() as u64
        };
        assert_eq!(read_frames(&"á".repeat(n)), old);
    }
}
