//! Bounded selection audition. The callback owns immutable stereo PCM and two grains.
use super::*;
use cpal::traits::{DeviceTrait, StreamTrait};
use std::time::Instant;
pub struct Prepared {
    pcm: Vec<[f32; 2]>,
    clock: timebase::Clock,
    origin: u64,
    key: String,
}
pub fn prepare(
    j: &Path,
    cache: &Path,
    m: &sequence_audio::Mix,
    a: u64,
    b: u64,
    r: &Runner,
) -> Result<Prepared> {
    if m.es_51() {
        return Err(err("Escucha al arrastrar es estéreo; con master_layout 5.1 exporta sequence-wav 5.1"));
    }
    let v = commands::view(j)?;
    let clock = timebase::Clock::new(v.document.sequence.profile.fps)?;
    let (origin, n) = editorial::audio_range(&v.document, a, b)?;
    if n == 0 || n > 60 * 48000 {
        return Err("Selecciona hasta 60 segundos para la escucha al arrastrar".into());
    }
    let temp = Temp::new(&env::temp_dir())?;
    let path = temp.0.join("scrub.raw");
    let mut mix = m.clone();
    mix.expected_revision = Some(v.status.revision);
    mix.expected_document_sha256 = Some(v.status.document_sha256.clone());
    sequence_audio::render_cached(
        j,
        &path,
        cache,
        origin,
        n,
        &mix,
        r,
        2048,
        &cache.with_extension("mix-blocks"),
        256,
    )?;
    let mut file = BufReader::new(File::open(path)?);
    let mut pcm = Vec::with_capacity(n as usize);
    for i in 0..n {
        if i % 4096 == 0 {
            r.check()?
        }
        let mut data = [0; 8];
        file.read_exact(&mut data)?;
        let frame = [
            f32::from_le_bytes(data[..4].try_into()?),
            f32::from_le_bytes(data[4..].try_into()?),
        ];
        if !frame.iter().all(|x| x.is_finite()) {
            return Err("PCM inválido".into());
        }
        pcm.push(frame);
    }
    Ok(Prepared {
        pcm,
        clock,
        origin,
        key: key(&(v.status.document_sha256, m))?,
    })
}
#[derive(Clone, Copy, Default)]
struct Grain {
    at: f64,
    speed: f64,
    left: u32,
    len: u32,
}
impl Grain {
    fn next(&mut self, pcm: &[[f32; 2]]) -> [f32; 2] {
        if self.left == 0 || self.at < 0. || self.at >= pcm.len() as f64 {
            return [0.; 2];
        }
        let i = self.at as usize;
        let j = (i + 1).min(pcm.len() - 1);
        let frac = self.at.fract() as f32;
        let w = ((self.len - self.left).min(self.left - 1).min(240) as f32) / 240.;
        self.left -= 1;
        self.at += self.speed;
        std::array::from_fn(|c| (pcm[i][c] + frac * (pcm[j][c] - pcm[i][c])) * w)
    }
}
#[derive(Default)]
struct Player {
    old: Grain,
    new: Grain,
    last: u64,
}
impl Player {
    fn fill(&mut self, pcm: &[[f32; 2]], command: u64, out: &mut [f32]) {
        if command != self.last {
            self.last = command;
            self.old = self.new;
            self.old.left = self.old.left.min(241);
            let speed = ((command >> 32) as u16 as i16) as f64 / 256.;
            let at = command as u32 as usize;
            let max = if speed < 0. {
                at + 1
            } else {
                pcm.len().saturating_sub(at)
            };
            let len =
                ((command >> 48) as u32).min((max as f64 / speed.abs().max(0.001)).ceil() as u32);
            self.new = Grain {
                at: at as f64,
                speed,
                left: len,
                len,
            };
        }
        out.fill(0.);
        for pair in out.chunks_exact_mut(2) {
            if self.old.left == 0 && self.new.left == 0 {
                break;
            }
            let a = self.old.next(pcm);
            let b = self.new.next(pcm);
            for c in 0..2 {
                pair[c] = (a[c] + b[c]).clamp(-1., 1.);
            }
        }
    }
}
pub struct Session {
    _stream: cpal::Stream,
    cmd: Arc<AtomicU64>,
    fault: Arc<AtomicBool>,
    clock: timebase::Clock,
    origin: u64,
    n: u64,
    key: String,
    last: (u64, Instant),
}
impl Prepared {
    pub fn start(self, frame: u64) -> Result<Session> {
        let (dev, cfg) = playback::output_device()?;
        let cmd = Arc::new(AtomicU64::new(0));
        let read = cmd.clone();
        let fault = Arc::new(AtomicBool::new(false));
        let err = fault.clone();
        let mut player = Player::default();
        let pcm = self.pcm;
        let n = pcm.len() as u64;
        let stream = dev.build_output_stream(
            &cfg,
            move |data: &mut [f32], _| player.fill(&pcm, read.load(Ordering::Acquire), data),
            move |_| err.store(true, Ordering::Release),
            None,
        )?;
        stream.play()?;
        Ok(Session {
            _stream: stream,
            cmd,
            fault,
            clock: self.clock,
            origin: self.origin,
            n,
            key: self.key,
            last: (frame, Instant::now()),
        })
    }
}
impl Session {
    pub fn seek(&mut self, frame: u64, hash: &str, m: &sequence_audio::Mix) -> Result<()> {
        if self.fault.load(Ordering::Acquire) || key(&(hash, m))? != self.key {
            return Err("Prepara de nuevo la escucha tras cambiar la mezcla o el montaje".into());
        }
        let (prev, then) = self.last;
        if prev == frame {
            return Ok(());
        }
        let now = Instant::now();
        self.last = (frame, now);
        let at = self.clock.boundary(frame)?;
        if at < self.origin || at - self.origin >= self.n {
            self.cmd.store(0, Ordering::Release);
            return Ok(());
        }
        let dt = now.duration_since(then).as_secs_f64().max(0.001);
        let step = frame.abs_diff(prev) == 1;
        let speed = if step {
            1.
        } else {
            (at.abs_diff(self.clock.boundary(prev)?) as f64 / 48000. / dt).clamp(0.25, 4.)
        };
        let len = if step {
            self.clock.span(frame, frame + 1)?
        } else {
            2880
        };
        let offset = if frame < prev && step {
            (at - self.origin + len - 1).min(self.n - 1)
        } else {
            at - self.origin
        };
        let signed = if frame < prev { -speed } else { speed };
        self.cmd.store(
            offset | (((signed * 256.).round() as i16 as u16 as u64) << 32) | (len << 48),
            Ordering::Release,
        );
        Ok(())
    }
}
#[test]
fn reverse_idle_and_half_speed() {
    let pcm: Vec<_> = (0..5000).map(|i| [i as f32 / 5000.; 2]).collect();
    let mut p = Player::default();
    let mut out = [0.; 3600];
    let cmd = 3000 | (u64::from((-256i16) as u16) << 32) | (1600 << 48);
    p.fill(&pcm, cmd, &mut out);
    assert!(out[800] > out[1000]);
    assert_eq!(out[0], 0.);
    assert_eq!(out[3198], 0.);
    p.fill(&pcm, cmd, &mut out);
    assert!(out.iter().all(|x| *x == 0.));
    p.fill(&pcm, (128 << 32) | (1600 << 48), &mut out);
    assert!((out[1002] - 250.5 / 5000.).abs() < 1e-6);
}
