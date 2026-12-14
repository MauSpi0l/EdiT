//! Source review never inserts temporary timeline clips. The requested
//! position is a sequence frame converted to the source time in seconds.
use super::*;
use library::Asset;
use studio::media_ingestion::Kind;

#[derive(Clone, Debug, PartialEq, Eq)]
struct SourceKey {
    asset: String,
    path: PathBuf,
    frame: u64,
    rate_bits: u64,
}

impl SourceKey {
    fn new(asset: &str, path: &std::path::Path, frame: u64, rate: f64) -> Self {
        Self {
            asset: asset.to_owned(),
            path: path.to_path_buf(),
            frame,
            rate_bits: rate.to_bits(),
        }
    }
}

struct Reading {
    key: SourceKey,
    r: Runner,
    rx: mpsc::Receiver<Result<Vec<u8>>>,
}
impl Drop for Reading {
    fn drop(&mut self) {
        self.r.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct SourceMonitor {
    pub active: bool,
    pub frame: u64,
    job: Option<Reading>,
    ready: Option<SourceKey>,
    texture: Option<egui::TextureHandle>,
    error: Option<String>,
}
impl SourceMonitor {
    fn read(&mut self, ctx: &egui::Context, asset: &Asset, rate: f64) {
        let key = SourceKey::new(&asset.id, &asset.path, self.frame, rate);
        // A previous result must not be presented as the requested frame.
        // Keep at most one worker in flight, but hide obsolete pixels immediately.
        if self.ready.as_ref() != Some(&key) {
            self.ready = None;
            self.texture = None;
            self.error = None;
        }
        if let Some(job) = &self.job {
            match job.rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(35));
                    return;
                }
                Ok(res) if job.key == key => {
                    self.ready = Some(key.clone());
                    self.error = None;
                    self.texture = None;
                    match res {
                        Ok(buf) => {
                            self.texture = Some(ctx.load_texture(
                                "Origen",
                                egui::ColorImage::from_rgb([640, 360], &buf),
                                egui::TextureOptions::LINEAR,
                            ))
                        }
                        Err(e) => self.error = Some(e.to_string()),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) if job.key == key => {
                    self.ready = Some(key.clone());
                    self.error = Some("No se pudo abrir el origen".into());
                }
                _ => {}
            }
            self.job = None;
        }
        if self.ready.as_ref() == Some(&key) || ctx.input(|i| i.pointer.primary_down()) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let r = Runner::default();
        self.job = Some(Reading {
            key,
            r: r.clone(),
            rx,
        });
        let a = asset.clone();
        let time = self.frame as f64 / rate;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(frame(&a, time, &r));
            ctx.request_repaint();
        });
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        bin: &mut library::Library,
        v: &View,
        busy: bool,
    ) {
        let Some(a) = bin.current().cloned() else {
            return;
        };
        let fps = v.document.sequence.profile.fps;
        let rate = fps.num as f64 / fps.den as f64;
        let count = a.count(v);
        self.frame = self.frame.min(count - 1);
        if a.kind == Kind::Audio {
            if let Some(data) = bin.cache.get(ui.ctx(), &a) {
                data.paint(ui.painter(), rect, true, 0., 1., false);
            }
            let x = rect.left() + rect.width() * self.frame as f32 / count as f32;
            ui.painter()
                .vline(x, rect.y_range(), Stroke::new(2., components::playhead()));
        } else {
            self.read(ui.ctx(), &a, rate);
            if let Some(t) = &self.texture {
                let size = t.size_vec2();
                let scale = (rect.width() / size.x).min(rect.height() / size.y);
                ui.painter().image(
                    t.id(),
                    Rect::from_center_size(rect.center(), size * scale),
                    Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
            if self.texture.is_none() || self.error.is_some() {
                ui.painter().with_clip_rect(rect).text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    self.error.as_deref().unwrap_or("Leyendo…"),
                    egui::FontId::proportional(13.),
                    Color32::WHITE,
                );
            }
        }
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().slider_width = (rect.width() - 245.).clamp(70., 370.);
                components::time_readout(ui, transport::time(self.frame, rate));
                ui.add(egui::Slider::new(&mut self.frame, 0..=count - 1).show_value(false));
                let key = |k| {
                    !busy
                        && !ui.ctx().wants_keyboard_input()
                        && ui
                            .ctx()
                            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, k))
                };
                let enter = key(egui::Key::I);
                let exit = key(egui::Key::O);
                if ui
                    .button("Entrada")
                    .on_hover_text("I · Primer cuadro incluido")
                    .clicked()
                    || enter
                {
                    bin.input = self.frame;
                    bin.output = bin.output.max(self.frame + 1);
                }
                if ui
                    .button("Salida")
                    .on_hover_text("O · Último cuadro incluido")
                    .clicked()
                    || exit
                {
                    bin.output = self.frame + 1;
                    bin.input = bin.input.min(self.frame);
                }
            })
        });
    }
}

fn frame(a: &Asset, seconds: f64, r: &Runner) -> Result<Vec<u8>> {
    if !a.path.is_absolute() || !a.path.is_file() || studio::hash(&a.path)? != a.id {
        return Err("Verifica el archivo de origen.".into());
    }
    r.check()?;
    let t = format!("{seconds:.6}");
    let path = a.path.to_str().ok_or("Ruta no válida")?;
    let args=["-protocol_whitelist","file,pipe","-format_whitelist",douno_media_io::format_router::LOCAL_FORMATS,
        "-threads","1","-ss",&t,"-i",path,"-map","0:v:0","-frames:v","1","-an","-sn","-dn","-vf",
        "scale=640:360:force_original_aspect_ratio=decrease,pad=640:360:(ow-iw)/2:(oh-ih)/2,setsar=1","-threads","1","-pix_fmt","rgb24","-f","rawvideo","pipe:1"];
    let (buf, _) = r.ff(args.iter().map(|s| s.to_string()).collect(), None, false)?;
    if buf.len() != 640 * 360 * 3 {
        return Err("Fotograma de origen no disponible".into());
    }
    Ok(buf)
}

#[cfg(test)]
mod source_key_tests {
    use super::SourceKey;
    use std::path::Path;

    #[test]
    fn distinguishes_requested_media_frame_and_timebase() {
        let key = SourceKey::new("asset", Path::new("one.mp4"), 24, 24.);
        assert_eq!(key, SourceKey::new("asset", Path::new("one.mp4"), 24, 24.));
        assert_ne!(key, SourceKey::new("asset", Path::new("one.mp4"), 24, 30.));
        assert_ne!(key, SourceKey::new("asset", Path::new("two.mp4"), 24, 24.));
        assert_ne!(key, SourceKey::new("other", Path::new("one.mp4"), 24, 24.));
        assert_ne!(key, SourceKey::new("asset", Path::new("one.mp4"), 25, 24.));
    }
}
