//! Bounded background poster and source waveform cache. The program image always
//! comes from the sequence compositor. No synthetic peaks or thumbnails.
use super::library::Asset;
use super::*;
use std::collections::{HashMap, VecDeque};
use studio::media_ingestion::Kind;
const W: usize = 160;
const H: usize = 90;
const LIMIT: usize = 96;
const PEAKS: usize = 2048;
type Data = (Vec<Vec<u8>>, Vec<f32>);
struct Pending {
    key: String,
    r: Runner,
    rx: mpsc::Receiver<Result<Data>>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.r.cancel.store(true, Ordering::Relaxed)
    }
}
pub(super) struct Preview {
    images: Vec<egui::TextureHandle>,
    peaks: Vec<f32>,
    pub error: Option<String>,
}
#[derive(Default)]
pub(super) struct Cache {
    ready: HashMap<String, Preview>,
    lru: VecDeque<String>,
    job: Option<Pending>,
}
fn read(a: &Asset, r: &Runner) -> Result<Data> {
    let path = a.path.to_str().ok_or("Ruta de origen inválida")?;
    // Only handle local, verified sources. Never interpret a media name as a URL.
    if !a.path.is_absolute() || !a.path.is_file() {
        return Err("Origen desconectado".into());
    }
    if studio::hash(&a.path)? != a.id {
        return Err("El archivo de origen cambió".into());
    }
    let input = [
        "-protocol_whitelist",
        "file,pipe",
        "-format_whitelist",
        douno_media_io::format_router::LOCAL_FORMATS,
        "-threads",
        "1",
    ];
    let seconds = a.samples as f64 / 48000.;
    let mut images = vec![];
    if a.kind != Kind::Audio {
        let points = if a.kind == Kind::Image || seconds < 0.4 {
            &[0.0][..]
        } else {
            &[0.0, 0.45, 0.85][..]
        };
        for point in points {
            let time = format!("{:.6}", point * seconds);
            let output=["-ss",&time,"-i",path,"-map","0:v:0","-frames:v","1","-an","-sn","-dn",
                "-vf","scale=160:90:force_original_aspect_ratio=decrease,pad=160:90:(ow-iw)/2:(oh-ih)/2,setsar=1",
                "-threads","1","-pix_fmt","rgb24","-f","rawvideo","pipe:1"];
            let (bytes, _) = r.ff(
                input.iter().chain(&output).map(|s| s.to_string()).collect(),
                None,
                false,
            )?;
            if bytes.len() == W * H * 3 {
                images.push(bytes)
            }
        }
        if images.is_empty() {
            return Err("No se pudo leer la miniatura".into());
        }
    }
    let mut peaks = vec![];
    if a.audio {
        let span = seconds.min(1800.).to_string();
        let output = [
            "-i", path, "-map", "0:a:0", "-vn", "-sn", "-dn", "-t", &span, "-ac", "2", "-ar",
            "2000", "-f", "s16le", "pipe:1",
        ];
        let (bytes, _) = r.ff(
            input.iter().chain(&output).map(|s| s.to_string()).collect(),
            None,
            false,
        )?;
        let total = (a.samples as usize / 24).clamp(1, 3600000);
        peaks = vec![0f32; total.min(PEAKS)];
        for (i, p) in bytes.chunks_exact(4).take(total).enumerate() {
            let peak = i16::from_le_bytes([p[0], p[1]])
                .unsigned_abs()
                .max(i16::from_le_bytes([p[2], p[3]]).unsigned_abs());
            let k = i * peaks.len() / total;
            peaks[k] = peaks[k].max(peak as f32 / 32768.);
        }
    }
    Ok((images, peaks))
}
impl Cache {
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.job else { return };
        let data = match job.rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(80));
                return;
            }
            Err(_) => Err("Se detuvo la lectura del archivo".into()),
            Ok(v) => v,
        };
        let key = job.key.clone();
        self.job = None;
        let preview = match data {
            Ok((rgb, peaks)) => {
                let images = rgb
                    .into_iter()
                    .map(|b| {
                        ctx.load_texture(
                            "poster",
                            egui::ColorImage::from_rgb([W, H], &b),
                            egui::TextureOptions::LINEAR,
                        )
                    })
                    .collect();
                Preview {
                    images,
                    peaks,
                    error: None,
                }
            }
            Err(e) => Preview {
                images: vec![],
                peaks: vec![],
                error: Some(e.to_string()),
            },
        };
        if self.lru.len() >= LIMIT {
            if let Some(k) = self.lru.pop_front() {
                self.ready.remove(&k);
            }
        }
        self.lru.push_back(key.clone());
        self.ready.insert(key, preview);
    }
    pub fn get(&mut self, ctx: &egui::Context, a: &Asset) -> Option<&Preview> {
        if self.ready.contains_key(&a.id) {
            if let Some(i) = self.lru.iter().position(|s| *s == a.id) {
                self.lru.remove(i);
            }
            self.lru.push_back(a.id.clone());
        } else if self.job.is_none() {
            let (tx, rx) = mpsc::channel();
            let r = Runner::default();
            self.job = Some(Pending {
                key: a.id.clone(),
                r: r.clone(),
                rx,
            });
            let a = a.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(read(&a, &r));
                ctx.request_repaint();
            });
        }
        self.ready.get(&a.id)
    }
}
impl Preview {
    pub fn paint(
        &self,
        p: &egui::Painter,
        r: Rect,
        audio: bool,
        start: f32,
        end: f32,
        strip: bool,
    ) {
        if !r.is_positive() {
            return;
        }
        let p = p.with_clip_rect(p.clip_rect().intersect(r));
        if audio {
            if self.peaks.is_empty() {
                return;
            }
            let width = r.width().ceil().max(1.) as usize;
            let sample = |x: usize| {
                ((start + (end - start) * x as f32 / width as f32).clamp(0., 1.)
                    * self.peaks.len() as f32) as usize
            };
            let from = (p.clip_rect().left() - r.left()).max(0.) as usize;
            let to = width.min((p.clip_rect().right() - r.left()).ceil().max(0.) as usize);
            for x in (from..to).step_by(2) {
                let lo = sample(x).min(self.peaks.len() - 1);
                let hi = sample(x + 2).min(self.peaks.len()).max(lo + 1);
                let peak = self.peaks[lo..hi].iter().copied().fold(0f32, f32::max);
                let h = (peak.sqrt() * r.height() * 0.48).max(0.45);
                let mid = egui::pos2(r.left() + x as f32, r.center().y);
                let dy = egui::vec2(0., h);
                p.line_segment(
                    [mid - dy, mid + dy],
                    Stroke::new(1., Color32::from_rgb(124, 229, 192)),
                );
            }
        } else if !self.images.is_empty() {
            let n = if strip {
                (r.width() / (r.height() * 1.78)).round().clamp(1., 1024.) as usize
            } else {
                1
            };
            let step = r.width() / n as f32;
            let first = ((p.clip_rect().left() - r.left()) / step).max(0.) as usize;
            for i in first..n {
                let at = r.left() + i as f32 * step;
                if at > p.clip_rect().right() {
                    break;
                }
                let t = start + (end - start) * (i as f32 + 0.5) / n as f32;
                let k = (t.clamp(0., 1.) * (self.images.len() - 1) as f32).round() as usize;
                let rect =
                    Rect::from_min_size(egui::pos2(at, r.top()), egui::vec2(step, r.height()));
                p.image(
                    self.images[k].id(),
                    rect,
                    Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
        }
    }
}
