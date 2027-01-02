//! Source-level dialogue matching precedes user envelopes and bus DSP.
//! Verified staged PCM identities make the analysis reusable after a seek.
use super::*;
use std::sync::{LazyLock, Mutex};

type Meter = audio_loudness::ExcerptSummary;
static METERS: LazyLock<Mutex<BTreeMap<String, Meter>>> = LazyLock::new(Default::default);

#[derive(Debug, Default, Serialize)]
pub(super) struct Counts {
    pub matched: usize,
    pub limited: usize,
    pub skipped: usize,
}

fn measure(dir: &Path, c: &audio_graph::Clip, r: &Runner) -> Result<Meter> {
    r.check()?;
    if let Ok(cache) = METERS.lock() {
        if let Some(reading) = cache.get(&c.sha256) {
            return Ok(reading.clone());
        }
    }
    let mut pcm = File::open(dir.join(&c.path))?;
    if c.source_start != 0 || pcm.metadata()?.len() != c.frames * 8 {
        return Err(err("Expected one complete staged PCM clip"));
    }
    let m = audio_loudness::measure_raw_stream(&mut pcm, c.frames, r)?;
    if let Ok(mut cache) = METERS.lock() {
        if cache.len() >= 512 {
            cache.pop_first();
        }
        cache.insert(c.sha256.clone(), m.clone());
    }
    Ok(m)
}

fn scale(c: &mut audio_graph::Clip, m: &Meter, target: f64, counts: &mut Counts) {
    let (Some(lu), Some(peak)) = (m.integrated_lufs, m.estimated_true_peak_db) else {
        counts.skipped += 1;
        return;
    };
    // Limit at source. The user's envelope, faders and downstream processing
    // remain independent. A master measurement still has to check the sum.
    let Some(plan) = audio_loudness::normalization_gain(lu, peak, target, -1.05) else {
        counts.skipped += 1;
        return;
    };
    let gain_db = plan.gain_db;
    let g = 10f64
        .powf(gain_db / 20.)
        .min(4. / c.gain_start.max(c.gain_end).max(1.));
    c.gain_start = (c.gain_start * g).min(4.);
    c.gain_end = (c.gain_end * g).min(4.);
    if (lu + 20. * g.log10() - target).abs() > 0.1 {
        counts.limited += 1;
    } else {
        counts.matched += 1;
    }
}

pub(super) fn apply(
    dir: &Path,
    m: &mut audio_graph::Manifest,
    target: Option<i32>,
    r: &Runner,
) -> Result<Option<Counts>> {
    let Some(target) = target else {
        return Ok(None);
    };
    let mut counts = Counts::default();
    for lane in m.tracks.iter_mut().filter(|t| t.bus == "dialogue") {
        for c in &mut lane.clips {
            if c.frames < 19200 || c.gain_start.max(c.gain_end) == 0. {
                counts.skipped += 1;
                continue;
            }
            let reading = measure(dir, c, r)?;
            scale(c, &reading, target as f64, &mut counts);
        }
    }
    Ok(Some(counts))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_match_adapts_two_takes_without_touching_music() {
        let root = Temp::new(&env::temp_dir()).unwrap();
        let mk = |id: &str, amplitude: f64| {
            let path = root.0.join(id);
            let mut f = std::io::BufWriter::new(File::create(&path).unwrap());
            for n in 0..48000 {
                let v =
                    (amplitude * (std::f64::consts::TAU * 997. * n as f64 / 48000.).sin()) as f32;
                f.write_all(&v.to_le_bytes().repeat(2)).unwrap();
            }
            f.flush().unwrap();
            audio_graph::Clip {
                path: id.into(),
                sha256: hash(&path).unwrap(),
                at: 0,
                source_start: 0,
                frames: 48000,
                gain_start: 1.,
                gain_end: 1.,
            }
        };
        let lane = |bus: &str, clips| audio_graph::Track {
            id: bus.into(),
            bus: bus.into(),
            gain: 1.,
            balance: 0.,
            mute: false,
            solo: false,
            clips,
        };
        let mut m = audio_graph::Manifest {
            schema: 1,
            sample_rate: 48000,
            frames: 48000,
            master_gain: 1.,
            grafo: Default::default(),
            master_layout: None,
            buses: vec![],
            tracks: vec![
                lane(
                    "dialogue",
                    vec![
                        mk("a", 0.05),
                        mk("b", 0.2),
                        mk("silence", 0.),
                        mk("quiet", 0.005),
                    ],
                ),
                lane("music", vec![mk("bed", 0.04)]),
            ],
        };
        let counts = apply(&root.0, &mut m, Some(-20), &Runner::default())
            .unwrap()
            .unwrap();
        assert_eq!((counts.matched, counts.limited, counts.skipped), (2, 1, 1));
        let clips = &m.tracks[0].clips;
        assert!((clips[0].gain_start * 0.05 - clips[1].gain_start * 0.2).abs() < 1e-5);
        assert_eq!(clips[2].gain_end, 1.);
        assert_eq!(clips[3].gain_start, 4.);
        assert_eq!(m.tracks[1].clips[0].gain_start, 1.);
    }
}
