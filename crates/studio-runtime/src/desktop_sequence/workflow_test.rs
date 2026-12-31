//! Run with FFmpeg and ffprobe on PATH. Input is sent to the real desktop workspace.
use super::*;
use egui::{Event, FullOutput, Key, Modifiers, PointerButton, RawInput};
use std::time::Instant;

struct Editor {
    w: Workspace,
    ctx: egui::Context,
    size: Vec2,
    files: Vec<egui::DroppedFile>,
}
impl Editor {
    fn start(dir: &std::path::Path, paths: Vec<PathBuf>) -> Self {
        let ctx = egui::Context::default();
        crate::desktop_ui::apply(&ctx);
        let mut editor = Self {
            w: Workspace::new(String::new(), dir.join("cache")),
            ctx,
            size: Vec2::new(1366., 768.),
            files: vec![],
        };
        editor.draw(vec![]);
        editor.files = paths
            .into_iter()
            .map(|p| egui::DroppedFile {
                path: Some(p),
                ..Default::default()
            })
            .collect();
        editor.draw(vec![]);
        editor
    }
    fn draw(&mut self, events: Vec<Event>) -> FullOutput {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            dropped_files: std::mem::take(&mut self.files),
            ..Default::default()
        };
        self.ctx.run(raw, |c| {
            self.w.update(c);
        })
    }
    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(100);
        loop {
            self.draw(vec![]);
            if self.w.work.is_none() && !self.w.waiting && !self.w.panel.desk.ingest {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "{} · {:?}",
                self.w.status,
                self.w.room.error
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    fn point(&mut self, label: &str) -> Pos2 {
        let output = self.draw(vec![]);
        output
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Text(t)
                    if t.galley.text() == label
                        && (!matches!(label, "V1" | "V2" | "A1" | "A2") || t.pos.x < 80.)
                        && c.clip_rect.contains(t.pos + t.galley.size() * 0.5) =>
                {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| {
                panic!(
                    "Missing {label} · {} · {:?}",
                    self.w.status, self.w.room.error
                )
            })
    }
    fn click(&mut self, label: &str) {
        let pos = self.point(label);
        for pressed in [true, false] {
            self.draw(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        self.settle();
    }
    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.draw(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
        self.settle();
    }
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn desktop_drop_retry_cut_undo_and_reopen() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tmp = std::env::temp_dir().join(format!(
        "edit-drop-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let files = [
        "demo/red.mp4",
        "demo/music.wav",
        "frontend/luma/studio/assets/coast.jpg",
    ]
    .map(|p| root.join(p))
    .to_vec();
    let mut editor = Editor::start(&tmp, files);
    editor.settle();
    let j = editor.w.opened.clone().unwrap();
    assert_eq!(commands::view(&j).unwrap().status.revision, 0);
    assert_eq!(editor.w.panel.desk.queue.len(), 3);
    editor.click("Confirmar Rec.709");
    let v = commands::view(&j).unwrap();
    assert_eq!(
        v.document.sequence.assets.len(),
        3,
        "{} {:?}",
        editor.w.status,
        editor.w.room.error
    );
    assert_eq!(studio::cut_room::end(&v), 180);
    assert_eq!(editor.w.shown, Some(0), "{}", editor.w.status);
    assert!(editor.w.panel.desk.queue.is_empty());
    editor.point("Reproducir");
    editor.point("Cortar");
    editor.point("+ Al final");
    editor.w.room.silent = true;
    editor.key(Key::L, Modifiers::NONE);
    std::thread::sleep(Duration::from_millis(150));
    editor.draw(vec![]);
    editor.key(Key::K, Modifiers::NONE);
    assert!(editor.w.frame > 0 && editor.w.frame < 180);
    assert!(editor.w.room.player.is_none());
    editor.key(Key::K, Modifiers::CTRL);
    let cut = commands::view(&j).unwrap();
    assert_eq!(
        cut.document.sequence.tracks[0].items.len(),
        2,
        "{} {:?}",
        editor.w.status,
        editor.w.room.error
    );
    assert_eq!(cut.document.sequence.tracks[2].items.len(), 2);
    editor.key(Key::Z, Modifiers::CTRL);
    assert_eq!(
        commands::view(&j).unwrap().status.document_sha256,
        v.status.document_sha256
    );
    editor.key(Key::Z, Modifiers::CTRL);
    let empty = commands::view(&j).unwrap();
    assert_eq!(studio::cut_room::end(&empty), 0);
    assert_eq!(empty.document.sequence.assets.len(), 3);
    editor.key(Key::Y, Modifiers::CTRL);
    assert_eq!(
        commands::view(&j).unwrap().status.document_sha256,
        v.status.document_sha256
    );
    drop(editor);
    let mut editor = Editor::start(&tmp, vec![j.join("baseline.json")]);
    editor.settle();
    assert_eq!(editor.w.shown, Some(0));
    assert_eq!(
        editor.w.view.as_ref().unwrap().status.document_sha256,
        v.status.document_sha256
    );
    drop(editor);
    std::fs::remove_dir_all(tmp).unwrap();
}

impl Editor {
    fn pointer(&mut self, pos: Pos2, down: Option<bool>, m: Modifiers) {
        let mut events = vec![Event::PointerMoved(pos)];
        if let Some(pressed) = down {
            events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: m,
            });
        }
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            modifiers: m,
            ..Default::default()
        };
        let _ = self.ctx.run(raw, |ctx| {
            self.w.update(ctx);
        });
    }
    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.pointer(from, Some(true), Modifiers::NONE);
        self.pointer(from + egui::vec2(14., 0.), None, Modifiers::NONE);
        self.pointer(to, None, Modifiers::NONE);
        self.pointer(to, Some(false), Modifiers::NONE);
        self.settle();
    }
    fn assert_healthy(&self) {
        assert!(
            self.w.room.error.is_none(),
            "{} {:?}",
            self.w.status,
            self.w.room.error
        );
    }
}
fn fixtures(tmp: &std::path::Path) -> Vec<PathBuf> {
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo");
    let r = Runner::default();
    let create = |name: &str, args: &[&str]| {
        let p = tmp.join(name);
        let mut a = args.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        a.push(p.to_str().unwrap().to_owned());
        r.ff(a, Some(&demo), false).unwrap();
        p
    };
    vec![
        create(
            "Toma México.mov",
            &[
                "-i",
                "red.mp4",
                "-t",
                "1",
                "-c:v",
                "libx264",
                "-x264-params",
                "colorprim=bt709:transfer=bt709:colormatrix=bt709",
                "-c:a",
                "aac",
            ],
        ),
        create(
            "Foto 1.png",
            &[
                "-i",
                "blue.mp4",
                "-frames:v",
                "1",
                "-pix_fmt",
                "rgb24",
                "-threads",
                "1",
            ],
        ),
        create(
            "Voz.mp3",
            &["-i", "music.wav", "-t", "1", "-c:a", "libmp3lame"],
        ),
    ]
}
#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn desktop_source_drag_select_and_deliver() {
    let tmp = std::env::temp_dir().join(format!(
        "edit-cut-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let j = tmp.join("project.edit");
    std::fs::create_dir_all(&tmp).unwrap();
    commands::create(&j, "test").unwrap();
    let files = fixtures(&tmp);
    let hashes = files
        .iter()
        .map(|p| studio::hash(p).unwrap())
        .collect::<Vec<_>>();
    let mut e = Editor::start(&tmp, vec![j.clone()]);
    e.settle();
    e.files = files
        .iter()
        .map(|p| egui::DroppedFile {
            path: Some(p.clone()),
            ..Default::default()
        })
        .collect();
    e.settle();
    e.assert_healthy();
    assert_eq!(e.w.shown, Some(0), "{}", e.w.status);
    assert_eq!(
        commands::view(&j).unwrap().document.sequence.assets.len(),
        3
    );
    e.click("Foto 1.png");
    assert!(e.w.room.source.active);
    e.w.room.source.frame = 4;
    e.key(Key::I, Modifiers::NONE);
    e.w.room.source.frame = 16;
    e.key(Key::O, Modifiers::NONE);
    assert_eq!((e.w.room.bin.input, e.w.room.bin.output), (4, 17));
    let from = e.point("Foto 1.png") - egui::vec2(0., 30.);
    let target = e.point("V2") + egui::vec2(38., 0.);
    e.drag(from, target);
    e.assert_healthy();
    let view = commands::view(&j).unwrap();
    let upper = &view.document.sequence.tracks[1].items;
    assert_eq!(upper.len(), 1, "{}", e.w.status);
    assert_eq!(
        upper[0].timeline.end_exclusive.ticks - upper[0].timeline.start.ticks,
        13
    );
    assert_eq!(upper[0].source_range.start.ticks, 6400);
    assert_eq!(view.document.sequence.tracks[0].items.len(), 1);
    let lower = e.point("V1") + egui::vec2(125., 0.);
    for down in [true, false] {
        e.pointer(lower, Some(down), Modifiers::CTRL);
    }
    e.settle();
    assert_eq!(e.w.tools.ids(e.w.selection.as_deref()).len(), 2);
    e.key(Key::Delete, Modifiers::NONE);
    e.assert_healthy();
    assert_eq!(studio::cut_room::end(&commands::view(&j).unwrap()), 0);
    e.key(Key::Z, Modifiers::CTRL);
    assert_eq!(
        commands::view(&j).unwrap().status.document_sha256,
        view.status.document_sha256
    );
    e.click("Exportar");
    e.click("Fotograma PNG");
    e.assert_healthy();
    let png = PathBuf::from(&e.w.output).with_extension(format!(
        "r{}-f{}.png",
        e.w.view.as_ref().unwrap().status.revision,
        e.w.frame
    ));
    assert_eq!(&std::fs::read(png).unwrap()[..8], b"\x89PNG\r\n\x1a\n");
    e.click("Exportar MP4 SDR Rec.709");
    e.assert_healthy();
    let out = PathBuf::from(&e.w.output);
    let r = Runner::default();
    let info = r.probe(&out, true).unwrap();
    assert_eq!(info["streams"][0]["nb_read_frames"], "30");
    assert_eq!(info["streams"][1]["codec_name"], "aac");
    r.ff(
        vec![
            "-xerror".into(),
            "-i".into(),
            e.w.output.clone(),
            "-f".into(),
            "null".into(),
            "-".into(),
        ],
        None,
        false,
    )
    .unwrap();
    for (p, h) in files.iter().zip(hashes) {
        assert_eq!(studio::hash(p).unwrap(), h);
    }
    drop(e);
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn desktop_audio_first_and_extend() {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo");
    let tmp = std::env::temp_dir().join(format!(
        "edit-audio-first-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut e = Editor::start(&tmp, vec![base.join("music.wav")]);
    e.settle();
    e.assert_healthy();
    let j = e.w.opened.as_ref().unwrap().clone();
    let initial = commands::view(&j).unwrap();
    assert!(e.w.aux_selection.is_some() && !initial.document.has_picture());
    assert_eq!(studio::cut_room::end(&initial), 60);
    let start = e.point("A1") + egui::vec2(118., 0.);
    let finish = e.point("A2") + egui::vec2(118., 0.);
    e.drag(start, finish);
    e.assert_healthy();
    assert_eq!(
        commands::view(&j).unwrap().document.sequence.tracks[3]
            .items
            .len(),
        1
    );
    e.key(Key::Z, Modifiers::CTRL);
    assert_eq!(
        commands::view(&j).unwrap().status.document_sha256,
        initial.status.document_sha256
    );
    let file = tmp.join("mix.wav");
    let r = Runner::default();
    let render = studio::sequence_audio::render_wav(
        &j,
        &file,
        &tmp.join("cache"),
        0,
        96000,
        &Default::default(),
        &r,
        2048,
        &tmp.join("blocks"),
        256,
    )
    .unwrap();
    assert!(file.is_file(), "{render}");
    let mut v =
        studio::cut_room::import(&j, 4, &[base.join("red.mp4")], 90, true, true, &r).unwrap();
    assert!(v.first.is_none());
    let (id, change) =
        studio::cut_room::placement(&v.view, &v.sources[0], "V1", 0, 0, Some(10)).unwrap();
    commands::commit(
        &j,
        Request {
            expected_revision: 5,
            request_id: "insert-first".into(),
            change,
        },
    )
    .unwrap();
    v.view = commands::view(&j).unwrap();
    assert_eq!(v.view.document.sequence.tracks[3].items.len(), 1);
    let change = Action::Edit {
        ops: vec![Edit::TrimVideo {
            id,
            start_frame: 0,
            end_frame: 90,
        }],
    };
    commands::commit(
        &j,
        Request {
            expected_revision: 6,
            request_id: "extend".into(),
            change,
        },
    )
    .unwrap();
    let final_view = commands::view(&j).unwrap();
    assert_eq!(studio::cut_room::end(&final_view), 90);
    assert_eq!(final_view.document.sequence.samples, 144000);
    drop(e);
    std::fs::remove_dir_all(tmp).unwrap();
}

fn short_project(name: &str) -> (PathBuf, PathBuf, Editor) {
    let tmp = std::env::temp_dir().join(format!(
        "edit-{name}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let j = tmp.join("project.edit");
    std::fs::create_dir_all(&tmp).unwrap();
    commands::create(&j, "test").unwrap();
    let mut e = Editor::start(&tmp, vec![j.clone()]);
    e.settle();
    e.files = fixtures(&tmp)
        .into_iter()
        .map(|path| egui::DroppedFile {
            path: Some(path),
            ..Default::default()
        })
        .collect();
    e.settle();
    e.assert_healthy();
    (tmp, j, e)
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn desktop_apply_transform_color_reopen_and_undo() {
    let (tmp, j, mut e) = short_project("grade");
    let base = commands::view(&j).unwrap();
    let base_rgb = e.w.texture_rgb.clone();
    assert!(!base_rgb.is_empty());
    e.click("115 %");
    assert_eq!(e.w.motion.zoom_ppm, 1_150_000);
    assert_eq!(
        commands::view(&j).unwrap().status.revision,
        base.status.revision
    );
    let where_to = e.point("V1") + egui::vec2(221., 0.);
    for pressed in [true, false] {
        e.pointer(where_to, Some(pressed), Modifiers::NONE);
    }
    e.settle();
    assert!(e.w.frame > 0);
    assert_eq!(e.w.motion.zoom_ppm, 1_150_000);
    e.key(Key::Home, Modifiers::NONE);
    e.click("Descartar");
    assert!(e.w.motion == e.w.room.trial.saved);
    assert!(e.w.room.trial.shown.is_none());
    assert!(e.w.texture_rgb == base_rgb);
    assert_eq!(
        commands::view(&j).unwrap().status.revision,
        base.status.revision
    );
    e.click("115 %");
    e.click("Aplicar al clip");
    e.assert_healthy();
    let scaled = commands::view(&j).unwrap();
    assert_eq!(scaled.status.revision, base.status.revision + 1);
    e.click("Color");
    assert!(e.w.room.page == Page::Color && e.w.room.pane == 3);
    let before = e.w.texture_rgb.clone();
    e.click("B y N");
    assert!(e.w.room.trial.shown.is_some(), "{}", e.w.status);
    let trial = e.w.texture_rgb.clone();
    assert!(!trial.is_empty() && trial != before, "{}", e.w.status);
    e.click("Ver original");
    assert!(e.w.texture_rgb == before);
    e.click("Ver cambio");
    assert!(e.w.texture_rgb == trial);
    assert_eq!(
        commands::view(&j).unwrap().status.revision,
        scaled.status.revision
    );
    e.click("Aplicar color");
    e.assert_healthy();
    let graded = commands::view(&j).unwrap();
    assert_eq!(graded.status.revision, scaled.status.revision + 1);
    let image = e.w.texture_rgb.clone();
    assert!(image == trial);
    assert_ne!(base_rgb.as_slice().get(..3), image.as_slice().get(..3));
    let px = &image[..3];
    assert!(
        px[0].abs_diff(px[1]) <= 2 && px[1].abs_diff(px[2]) <= 2,
        "{px:?}"
    );
    drop(e);
    let mut e = Editor::start(&tmp, vec![j.clone()]);
    e.settle();
    assert!(e.w.texture_rgb == image);
    e.key(Key::Z, Modifiers::CTRL);
    assert_eq!(
        commands::view(&j).unwrap().status.document_sha256,
        scaled.status.document_sha256
    );
    e.key(Key::Z, Modifiers::CTRL);
    assert_eq!(
        commands::view(&j).unwrap().status.document_sha256,
        base.status.document_sha256
    );
    assert!(e.w.texture_rgb == base_rgb);
    drop(e);
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn desktop_right_click_match_frame_and_export_shortcut() {
    let (tmp, j, mut e) = short_project("match");
    e.size = Vec2::new(1280., 720.);
    e.w.room.fit = true;
    e.draw(vec![]);
    let at = e.point("V1") + egui::vec2(285., 0.);
    for pressed in [true, false] {
        e.draw(vec![
            Event::PointerMoved(at),
            Event::PointerButton {
                pos: at,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
    e.settle();
    assert!(e.w.frame > 0);
    let cut = e.w.frame;
    e.click("Dividir aquí");
    e.assert_healthy();
    let view = commands::view(&j).unwrap();
    assert_eq!(view.document.sequence.tracks[0].items.len(), 2);
    let pos = at + egui::vec2(130., 0.);
    for pressed in [true, false] {
        e.pointer(pos, Some(pressed), Modifiers::NONE);
    }
    e.settle();
    e.key(Key::F, Modifiers::NONE);
    assert!(e.w.room.source.active);
    assert_eq!(e.w.room.bin.input, cut);
    assert_eq!(e.w.room.source.frame, e.w.frame);
    e.click("Programa");
    e.click("Toma México.mov");
    assert!(e.w.room.source.active);
    e.key(Key::E, Modifiers::CTRL);
    assert!(e.w.room.page == Page::Delivery);
    e.point("Exportar MP4 SDR Rec.709");
    assert_eq!(
        commands::view(&j).unwrap().status.revision,
        view.status.revision
    );
    drop(e);
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn desktop_marquee_audio_track_buttons_and_nudge() {
    let (tmp, j, mut e) = short_project("marquee");
    let base = commands::view(&j).unwrap();
    e.click("M");
    assert!(e.w.mix.tracks["A1"].mute);
    e.click("S");
    assert!(e.w.mix.tracks["A1"].solo && !e.w.mix.tracks["A1"].mute);
    e.click("S");
    assert!(!e.w.mix.tracks["A1"].solo);
    assert_eq!(
        commands::view(&j).unwrap().status.revision,
        base.status.revision
    );
    let split = e.point("V1") + egui::vec2(310., 0.);
    for pressed in [true, false] {
        e.pointer(split, Some(pressed), Modifiers::NONE);
    }
    e.settle();
    e.key(Key::K, Modifiers::CTRL);
    let after = commands::view(&j).unwrap();
    assert_eq!(after.document.sequence.tracks[0].items.len(), 2);
    let from = e.point("V2") + egui::vec2(100., 0.);
    let to = e.point("A1") + egui::vec2(620., 0.);
    e.drag(from, to);
    assert_eq!(e.w.tools.ids(None).len(), 2, "{}", e.w.status);
    e.key(Key::Delete, Modifiers::NONE);
    e.assert_healthy();
    let empty = commands::view(&j).unwrap();
    assert_eq!(studio::cut_room::end(&empty), 0);
    e.key(Key::Z, Modifiers::CTRL);
    assert_eq!(
        commands::view(&j).unwrap().status.document_sha256,
        after.status.document_sha256
    );
    e.key(Key::Z, Modifiers::CTRL);
    let at = e.point("V1") + egui::vec2(124., 0.);
    for pressed in [true, false] {
        e.pointer(at, Some(pressed), Modifiers::NONE);
    }
    e.settle();
    e.key(Key::ArrowRight, Modifiers::SHIFT);
    e.assert_healthy();
    let moved = commands::view(&j).unwrap();
    for index in [0, 2] {
        assert_eq!(
            moved.document.sequence.tracks[index].items[0]
                .timeline
                .start
                .ticks,
            1
        );
    }
    e.key(Key::ArrowLeft, Modifiers::SHIFT);
    e.assert_healthy();
    let back = commands::view(&j).unwrap();
    for index in [0, 2] {
        assert_eq!(
            back.document.sequence.tracks[index].items[0]
                .timeline
                .start
                .ticks,
            0
        );
    }
    drop(e);
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
fn desktop_starts_empty_and_creates_vertical_from_canvas() {
    let tmp = std::env::temp_dir().join(format!(
        "edit-start-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let mut e = Editor::start(&tmp, vec![]);
    e.size = Vec2::new(1280., 720.);
    e.draw(vec![]);
    e.point("Importar medios");
    assert!(e.point("Exportar").x > 1100.);
    assert!(e.w.view.is_none());
    e.click("Vertical");
    e.assert_healthy();
    let v = commands::view(e.w.opened.as_ref().unwrap()).unwrap();
    let p = &v.document.sequence.profile;
    assert_eq!((p.width, p.height), (1080, 1920));
    assert_eq!(studio::cut_room::end(&v), 0);
    drop(e);
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn desktop_zoom_follows_seeks_and_preserves_the_mix_and_journal() {
    let (tmp, j, mut e) = short_project("viewport");
    e.size = egui::vec2(1280., 720.);
    e.key(Key::Z, Modifiers::SHIFT);
    let fit = e.w.zoom;
    let track = e.point("V1");
    let rev = commands::view(&j).unwrap().status.revision;
    e.key(Key::Plus, Modifiers::NONE);
    assert!(e.w.zoom > fit, "{} vs {}", e.w.zoom, fit);
    e.key(Key::End, Modifiers::NONE);
    assert!(e.w.room.nav.offset > 0.);
    assert!((e.point("V1").x - track.x).abs() < 1.);
    e.click("M");
    assert!(e.w.mix.tracks["A1"].mute);
    e.click("M");
    assert!(!e.w.mix.tracks["A1"].mute);
    e.key(Key::Home, Modifiers::NONE);
    assert_eq!(e.w.room.nav.offset, 0.);
    e.key(Key::Z, Modifiers::SHIFT);
    assert!((e.w.zoom - fit).abs() < 0.01);
    assert_eq!(commands::view(&j).unwrap().status.revision, rev);
    let pos = e.point("V1") + egui::vec2(800., 0.);
    for pressed in [true, false] {
        e.pointer(pos, Some(pressed), Modifiers::NONE);
    }
    e.settle();
    e.key(Key::K, Modifiers::CTRL);
    e.assert_healthy();
    assert_eq!(commands::view(&j).unwrap().status.revision, rev + 1);
    for pressed in [true, false] {
        e.pointer(pos + egui::vec2(80., 0.), Some(pressed), Modifiers::NONE);
    }
    e.settle();
    e.key(Key::Z, Modifiers::NONE);
    assert!(e.w.zoom > fit && e.w.room.nav.offset > 0.);
    e.click("Ajustar");
    assert!((e.w.zoom - fit).abs() < 0.01);
    assert_eq!(e.w.room.nav.offset, 0.);
    assert_eq!(commands::view(&j).unwrap().status.revision, rev + 1);
    drop(e);
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn desktop_suite_dual_focus_and_independent_io() {
    use super::suite::Focus;
    let (dir, j, mut e) = short_project("dual");
    let rev = commands::view(&j).unwrap().status.revision;
    e.size = egui::vec2(1280., 720.);
    e.click("Montaje");
    e.click("Toma México.mov");
    assert!(e.w.room.suite.dual_now);
    e.point("Origen");
    e.point("Programa");
    e.point("Reproducir");
    e.w.room.source.frame = 4;
    e.key(Key::I, Modifiers::NONE);
    assert_eq!(e.w.room.bin.input, 4);
    assert_eq!(e.w.audio_start, 0);
    e.w.room.source.frame = 10;
    e.key(Key::O, Modifiers::NONE);
    assert_eq!(e.w.room.bin.output, 11);
    e.key(Key::F6, Modifiers::NONE);
    assert_eq!(e.w.room.suite.focus, Focus::Picture);
    assert!(!e.w.room.suite.dual_now);
    e.point("Reproducir");
    e.key(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(e.w.frame, 1);
    e.key(Key::F7, Modifiers::NONE);
    e.point("V1");
    assert_eq!(e.w.room.suite.focus, Focus::Tracks);
    e.key(Key::Escape, Modifiers::NONE);
    assert!(e.w.room.suite.dual_now);
    e.key(Key::F8, Modifiers::NONE);
    assert!(!e.w.room.suite.dual_now);
    e.click("Edición");
    e.key(Key::F7, Modifiers::NONE);
    e.key(Key::E, Modifiers::CTRL);
    assert!(e.w.room.page == Page::Delivery);
    assert_eq!(e.w.room.suite.focus, Focus::Desk);
    assert_eq!(commands::view(&j).unwrap().status.revision, rev);
    e.assert_healthy();
    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn desktop_review_marks_loop_undo_and_reopen() {
    let (dir, j, mut e) = short_project("review");
    let rev = commands::view(&j).unwrap().status.revision;
    e.key(Key::ArrowRight, Modifiers::NONE);
    e.key(Key::I, Modifiers::NONE);
    e.key(Key::M, Modifiers::NONE);
    e.key(Key::M, Modifiers::NONE);
    assert_eq!(commands::view(&j).unwrap().status.revision, rev + 1);
    e.key(Key::ArrowRight, Modifiers::NONE);
    e.key(Key::ArrowRight, Modifiers::NONE);
    e.key(Key::O, Modifiers::NONE);
    e.key(Key::M, Modifiers::NONE);
    assert_eq!([e.w.audio_start, e.w.audio_end], [1, 4]);
    e.key(Key::M, Modifiers::SHIFT);
    assert_eq!(e.w.frame, 1);
    e.key(Key::M, Modifiers::CTRL | Modifiers::SHIFT);
    assert_eq!(e.w.frame, 3);
    e.key(Key::B, Modifiers::NONE);
    assert!(e.w.room.review.looping);
    e.w.room.silent = true;
    e.key(Key::L, Modifiers::NONE);
    std::thread::sleep(Duration::from_millis(250));
    e.draw(vec![]);
    assert!(e.w.room.player.is_some());
    assert!((1..4).contains(&e.w.frame));
    e.key(Key::K, Modifiers::NONE);
    e.key(Key::Z, Modifiers::CTRL);
    assert_eq!(e.w.index.markers.len(), 1);
    e.key(Key::Y, Modifiers::CTRL);
    assert_eq!(e.w.index.markers.len(), 2);
    e.assert_healthy();
    drop(e);
    let mut e = Editor::start(&dir, vec![j.clone()]);
    e.settle();
    assert!(!e.w.room.review.looping);
    assert_eq!(
        e.w.index.markers.keys().copied().collect::<Vec<_>>(),
        vec![1, 3]
    );
    assert_eq!(commands::view(&j).unwrap().status.revision, rev + 4);
    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn desktop_split_drag_is_visual_only_and_refreshes_on_seek() {
    let (dir, j, mut e) = short_project("split");
    let rev = commands::view(&j).unwrap().status.revision;
    e.click("Color");
    let original = e.w.texture.as_ref().unwrap().id();
    e.click("B y N");
    e.click("Dividir");
    assert_eq!(e.w.room.trial.reference.as_ref().unwrap().id(), original);
    let draft = e.w.texture.as_ref().unwrap().id();
    assert_ne!(draft, original);
    let pos = e.point("Original");
    let end = e.point("Ajuste");
    let from = egui::pos2((pos.x + end.x) * 0.5, pos.y + 30.);
    e.drag(from, from + egui::vec2(80., 0.));
    assert!(e.w.room.trial.fraction.unwrap() > 0.55);
    assert_eq!(draft, e.w.texture.as_ref().unwrap().id());
    let output = e.ctx.run(
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, e.size)),
            modifiers: Modifiers::ALT,
            events: vec![Event::PointerMoved(from)],
            ..Default::default()
        },
        |ctx| {
            e.w.update(ctx);
        },
    );
    assert!(output.shapes.iter().any(
        |c| matches!(&c.shape,egui::Shape::Text(t) if t.galley.text()=="RGB 8 bits · vista SDR")
    ));
    assert!(e.w.room.trial.reference_pixels.is_some());
    e.key(Key::ArrowRight, Modifiers::NONE);
    e.settle();
    assert_eq!(e.w.frame, 1);
    assert_ne!(original, e.w.room.trial.reference.as_ref().unwrap().id());
    e.click("Ver original");
    assert!(e.w.room.trial.reference.is_none());
    assert!(!e.w.room.trial.split);
    e.assert_healthy();
    assert_eq!(commands::view(&j).unwrap().status.revision, rev);
    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn review_import_keeps_local_marks_and_undoes_one_batch() {
    let (dir, j, mut e) = short_project("notes");
    let before = commands::view(&j).unwrap();
    let cut = studio::roles::review_fingerprint(&before.document).unwrap();
    let fps = before.document.sequence.profile.fps;
    let file = dir.join("Revisión del día.editmarks");
    let packet = serde_json::json!({
        "format":"edit-review-1","cut":cut,"frames":before.document.sequence.frames,
        "num":fps.num,"den":fps.den,"notes":[
            {"frame":0,"text":"No debe reemplazar el original"},
            {"frame":3,"text":"Revisar exposición"},
            {"frame":1,"text":"Bajar música"}
        ]
    });
    std::fs::write(&file, packet.to_string()).unwrap();
    e.key(Key::M, Modifiers::NONE);
    let prior = e.w.index.markers.clone();
    assert_eq!(prior.len(), 1);
    let load = |e: &mut Editor| {
        e.files = vec![egui::DroppedFile {
            path: Some(file.clone()),
            ..Default::default()
        }];
        e.draw(vec![]);
        e.draw(vec![]);
        assert!(e.w.room.inbox.is_some(), "{:?}", e.w.room.error);
    };
    load(&mut e);
    e.click("Cerrar");
    assert_eq!(e.w.index.markers, prior);
    load(&mut e);
    e.click("Añadir marcas");
    assert_eq!(e.w.index.markers.len(), 3, "{:?}", e.w.room.error);
    assert_eq!(e.w.index.markers[&0], prior[&0]);
    assert_eq!(e.w.index.markers[&1], "Bajar música");
    assert_eq!(e.w.index.markers[&3], "Revisar exposición");
    let applied = commands::view(&j).unwrap();
    assert_eq!(applied.status.revision, before.status.revision + 2);
    let page = review_file::page(&applied, true).unwrap();
    assert!(page.contains("Revisar exposición"));
    assert!(!page.contains(dir.to_str().unwrap()));
    assert!(!review_file::page(&applied, false)
        .unwrap()
        .contains("Bajar música"));
    load(&mut e);
    e.point("Todos los cuadros ya tienen marca.");
    e.click("Cerrar");
    e.key(Key::Z, Modifiers::CTRL);
    assert_eq!(e.w.index.markers, prior);
    e.key(Key::Y, Modifiers::CTRL);
    assert_eq!(e.w.index.markers.len(), 3);
    e.assert_healthy();
    drop(e);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn desktop_mastering_layer_grade_and_range() {
    let (tmp, j, mut e) = short_project("layers");
    let base = commands::view(&j).unwrap();
    e.click("Color");
    e.click("Capas");
    e.w.audio_start = 2;
    e.w.audio_end = 8;
    e.w.frame = 4;
    e.w.request(&e.ctx);
    e.settle();
    let before = e.w.texture_rgb.clone();
    assert!(!before.is_empty());
    e.click("+ Capa");
    e.assert_healthy();
    let trial = e.w.texture_rgb.clone();
    assert!(before != trial && !trial.is_empty(), "{}", e.w.status);
    e.click("Ver original");
    assert!(before == e.w.texture_rgb);
    e.click("Ver cambio");
    assert!(trial == e.w.texture_rgb);
    assert_eq!(commands::status(&j).unwrap().revision, base.status.revision);
    e.click("Aplicar capa");
    e.assert_healthy();
    let v = commands::view(&j).unwrap();
    let layers = studio::timeline_color::read(&v.document).unwrap();
    assert_eq!(layers.len(), 1);
    assert_eq!((layers[0].start, layers[0].end), (2, 8));
    assert!(trial == e.w.texture_rgb);
    let mut loaded = Editor::start(&tmp, vec![j.clone()]);
    loaded.settle();
    loaded.w.frame = 4;
    loaded.w.request(&loaded.ctx);
    loaded.settle();
    assert!(trial == loaded.w.texture_rgb);
    e.key(Key::Z, Modifiers::CTRL);
    assert_eq!(
        commands::status(&j).unwrap().document_sha256,
        base.status.document_sha256
    );
    drop(loaded);
    drop(e);
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn desktop_mastering_looks_replace_preview_without_stacking() {
    let (tmp, j, mut e) = short_project("styles");
    e.click("Color");
    let before = e.w.texture_rgb.clone();
    e.click("Estilos");
    e.click("Cine");
    e.assert_healthy();
    let cinema = e.w.texture_rgb.clone();
    assert!(!cinema.is_empty() && cinema != before);
    e.click("Cine");
    e.click("Noir");
    let trial = e.w.texture_rgb.clone();
    assert!(cinema != trial && !trial.is_empty());
    e.click("Aplicar color");
    e.assert_healthy();
    let v = commands::view(&j).unwrap();
    let grade = v
        .document
        .effects
        .values()
        .find(|f| f.domain == "color_program_v1")
        .unwrap();
    assert_eq!(
        grade.parameters["program"]["nodes"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(e.w.texture_rgb == trial);
    drop(e);
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn desktop_mastering_clean_duck_match_and_revert() {
    let (tmp, j, mut e) = short_project("match");
    let before = commands::status(&j).unwrap();
    e.click("Audio");
    e.click("Limpiar voz");
    assert_eq!(e.w.mix.dsp.dialogue.hum, studio::audio_dsp::Mains::Hz60);
    e.click("Bajar música");
    assert_eq!(e.w.mix.dsp.dialogue.duck_db, 12.);
    e.click("Igualar clips");
    assert_eq!(e.w.mix.match_dialogue_lufs, Some(-23));
    e.click("Igualar máster");
    e.assert_healthy();
    assert!(e.w.mastering.result.is_some(), "{}", e.w.status);
    e.click("Deshacer igualado");
    assert_eq!(e.w.mix.dsp.output_trim_db, 0.);
    e.click("Guardar mezcla");
    e.assert_healthy();
    assert_eq!(e.w.mastering.version, 1);
    e.click("Limpiar voz");
    e.click("Guardar mezcla");
    assert_eq!(e.w.mastering.version, 2);
    let mut loaded = Editor::start(&tmp, vec![j.clone()]);
    loaded.settle();
    assert_eq!(loaded.w.mastering.version, 2);
    assert_eq!(loaded.w.mix.match_dialogue_lufs, Some(-23));
    assert_eq!(loaded.w.mix.dsp.dialogue.hum, studio::audio_dsp::Mains::Off);
    assert_eq!(loaded.w.mix.dsp.dialogue.duck_db, 12.);
    loaded.click("Audio");
    loaded.click("Versiones · 2");
    loaded.click("Mezcla 1");
    loaded.assert_healthy();
    assert_eq!(
        loaded.w.mix.dsp.dialogue.hum,
        studio::audio_dsp::Mains::Hz60
    );
    drop(loaded);
    // Guardar/restaurar mezcla journala: dos guardados y una
    // restauración son tres transacciones reversibles.
    assert_eq!(commands::status(&j).unwrap().revision, before.revision + 3);
    drop(e);
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn desktop_grafo_guardar_reabrir_exportar() {
    let (tmp, j, mut e) = short_project("grafo");
    e.click("Conexiones");
    e.click("Guardar conexiones");
    e.assert_healthy();
    let v = commands::view(&j).unwrap();
    let registros = studio::primitivas::read(&v.document).unwrap();
    let r = registros.iter().find(|r| r.clase == "grafo_creativo").unwrap();
    assert_eq!(studio::conexiones::leer(r).unwrap(), studio::conexiones::grafo_canonico());
    drop(e);
    let mut e = Editor::start(&tmp, vec![j.clone()]);
    e.settle();
    e.click("Exportar");
    e.click("Exportar MP4 SDR Rec.709");
    e.assert_healthy();
    let info = Runner::default().probe(std::path::Path::new(&e.w.output), true).unwrap();
    assert_eq!(info["streams"][0]["nb_read_frames"], "30");
    drop(e);
    std::fs::remove_dir_all(tmp).unwrap();
}
