//! Stereo-linked dialogue processing. The detector reads the routed, audible
//! dialogue bus, including fader automation. No coefficients change per sample.
use super::*;

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mains {
    #[default]
    Off,
    Hz50,
    Hz60,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Dialogue {
    pub hum: Mains,
    pub quiet_db: f64,
    pub duck_db: f64,
    pub threshold_db: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
}

impl Default for Dialogue {
    fn default() -> Self {
        Self {
            hum: Mains::Off,
            quiet_db: 0.,
            duck_db: 0.,
            threshold_db: -36.,
            attack_ms: 15.,
            release_ms: 350.,
        }
    }
}

impl Dialogue {
    pub fn active(&self) -> bool {
        self.hum != Mains::Off || self.quiet_db != 0. || self.duck_db != 0.
    }
    pub(super) fn neutral(&self) -> bool {
        self == &Self::default()
    }
    pub(super) fn validate(&self) -> Result<()> {
        if !within(self.quiet_db, 0., 24.)
            || !within(self.duck_db, 0., 30.)
            || !within(self.threshold_db, -60., -6.)
            || !within(self.attack_ms, 1., 250.)
            || !within(self.release_ms, 30., 2000.)
        {
            return Err(err("Invalid dialogue / music dynamics"));
        }
        Ok(())
    }
}

fn notch(hz: f64) -> Biquad {
    let w = 2. * std::f64::consts::PI * hz / FS;
    let a = w.sin() / (2. * 22.);
    let b = -2. * w.cos();
    Biquad::normalized([1., b, 1.], [1. + a, b, 1. - a])
}

pub(super) struct Sidechain {
    filters: [Biquad; 2],
    levels: [f64; 2],
    gains: [f64; 2],
    floor: [f64; 2],
    attack: [f64; 2],
    release: [f64; 2],
    decay: f64,
    threshold: f64,
    filter: bool,
}

impl Sidechain {
    pub(super) fn new(s: &Dialogue) -> Self {
        let hz = match s.hum {
            Mains::Hz50 => 50.,
            Mains::Hz60 => 60.,
            Mains::Off => 0.,
        };
        Self {
            filters: if hz > 0. {
                [notch(hz), notch(2. * hz)]
            } else {
                [Biquad::identity(); 2]
            },
            levels: [0.; 2],
            gains: [1.; 2],
            floor: [amp(-s.quiet_db), amp(-s.duck_db)],
            attack: [smoothing(1.), smoothing(s.attack_ms)],
            release: [smoothing(110.), smoothing(s.release_ms)],
            decay: smoothing(45.),
            threshold: amp(s.threshold_db),
            filter: hz > 0.,
        }
    }

    // A soft knee in linear amplitude avoids retriggering on every zero crossing.
    fn follow(&mut self, i: usize, peak: f64, threshold: f64) -> f64 {
        self.levels[i] = peak.max(self.decay * self.levels[i]);
        let t = (self.levels[i] / threshold - 0.5).clamp(0., 1.);
        let active = t * t * (3. - 2. * t);
        let f = if i == 0 { active } else { 1. - active };
        let goal = self.floor[i] + (1. - self.floor[i]) * f;
        let prev = self.gains[i];
        let c = if (goal > prev) == (i == 0) {
            self.attack[i]
        } else {
            self.release[i]
        };
        self.gains[i] = goal + c * (prev - goal);
        self.gains[i]
    }

    pub(super) fn process(&mut self, mut voice: [f64; 2]) -> ([f64; 2], f64) {
        if self.filter {
            for f in &mut self.filters {
                voice = f.process(voice);
            }
        }
        // Downward expansion below approximately -48 dBFS. Music and FX bypass it.
        if self.floor[0] < 1. {
            let g = self.follow(0, peak(voice), 0.003981071705534973);
            voice = voice.map(|v| v * g);
        }
        let duck = if self.floor[1] < 1. {
            self.follow(1, peak(voice), self.threshold)
        } else {
            1.
        };
        (voice, duck)
    }

    pub(super) fn save(&self, out: &mut [u64]) {
        let z = self.filters.iter().flat_map(|f| f.z.into_iter().flatten());
        for (v, x) in out.iter_mut().zip(z.chain(self.levels).chain(self.gains)) {
            *v = x.to_bits();
        }
    }

    pub(super) fn load(&mut self, state: &[f64]) -> Result<()> {
        if state[8..10].iter().any(|&x| x < 0.)
            || state[10..].iter().any(|&x| !(0.0..=1.).contains(&x))
        {
            return Err(err("Invalid dialogue checkpoint"));
        }
        for (f, v) in self.filters.iter_mut().zip(state.chunks_exact(4)) {
            f.z = [[v[0], v[1]], [v[2], v[3]]];
        }
        self.levels.copy_from_slice(&state[8..10]);
        self.gains.copy_from_slice(&state[10..]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dialogue_rejects_invalid_dynamics_and_preserves_old_profiles() {
        let mut s: Settings = serde_json::from_str("{}").unwrap();
        let legacy = serde_json::to_value(&s).unwrap();
        assert!(legacy.get("dialogue").is_none() && legacy.get("output_trim_db").is_none());
        s.dialogue.duck_db = f64::NAN;
        assert!(Chain::new(&s).is_err());
        s.dialogue.duck_db = 12.;
        s.dialogue.release_ms = 0.;
        assert!(Chain::new(&s).is_err());
        assert!(serde_json::from_str::<Settings>(r#"{"dialogue":{"hum":"hz55"}}"#).is_err());
    }
    #[test]
    fn dialogue_notches_reject_both_mains_harmonics_and_retain_voice_band() {
        for (hum, f) in [(Mains::Hz50, 50.), (Mains::Hz60, 60.)] {
            for hz in [f, f * 2., 997.] {
                let mut p = Sidechain::new(&Dialogue {
                    hum,
                    ..Default::default()
                });
                let mut energy = 0.;
                for n in 0..96000 {
                    let x = (std::f64::consts::TAU * hz * n as f64 / FS).sin();
                    let (y, g) = p.process([x, -x]);
                    assert_eq!(g, 1.);
                    assert_eq!(y[0], -y[1]);
                    if n >= 72000 {
                        energy += y[0] * y[0];
                    }
                }
                let gain = db((energy / 12000f64).sqrt());
                if hz == 997. {
                    assert!(gain.abs() < 0.02, "{gain}");
                } else {
                    assert!(gain < -65., "{hz} {gain}");
                }
            }
        }
    }
    #[test]
    fn dialogue_ducking_releases_and_quiet_expander_reopens() {
        let mut p = Sidechain::new(&Dialogue {
            duck_db: 12.,
            quiet_db: 18.,
            ..Default::default()
        });
        for _ in 0..48000 {
            p.process([0.1, 0.]);
        }
        let (v, g) = p.process([0.1, 0.]);
        assert!((db(g) + 12.).abs() < 0.01 && (v[0] - 0.1).abs() < 1e-6);
        for _ in 0..144000 {
            p.process([0.0001; 2]);
        }
        let (v, g) = p.process([0.0001; 2]);
        assert!((db(v[0] / 0.0001) + 18.).abs() < 0.01 && db(g) > -0.01);
    }

    #[test]
    fn ducking_threshold_midpoint_and_below_threshold() {
        // Soft knee: at exactly the threshold level the smoothstep is 0.5,
        // so steady duck gain is the linear midpoint between floor and 1.
        let threshold = amp(-36.);
        let mut p = Sidechain::new(&Dialogue { duck_db: 12., ..Default::default() });
        let mut g = 1.;
        for _ in 0..96000 {
            g = p.process([threshold, 0.]).1;
        }
        let expected = (amp(-12.) + 1.) / 2.;
        assert!((g - expected).abs() < 0.001, "gain {g} vs {expected}");
        // At a quarter of threshold there is no ducking at all.
        let mut p = Sidechain::new(&Dialogue { duck_db: 12., ..Default::default() });
        for _ in 0..48000 {
            g = p.process([threshold / 4., 0.]).1;
        }
        assert_eq!(g, 1.);
    }
    #[test]
    fn ducking_attack_trajectory_and_release_recovery() {
        // Step to a loud constant voice: gain follows the exact one-pole
        // attack toward the floor, g_k = floor + (1-floor)*c^k.
        let mut p = Sidechain::new(&Dialogue { duck_db: 12., attack_ms: 15., ..Default::default() });
        let mut g = 1.;
        for _ in 0..480 {
            g = p.process([0.1, 0.]).1;
        }
        let c = smoothing(15.);
        let expected = amp(-12.) + (1. - amp(-12.)) * c.powi(480);
        assert!((g - expected).abs() < 0.002, "gain {g} vs {expected}");
        // Release: monotonic recovery to unity after the voice stops.
        for _ in 0..48000 {
            g = p.process([0.1, 0.]).1;
        }
        assert!((db(g) + 12.).abs() < 0.01);
        let mut previous = g;
        for _ in 0..144000 {
            g = p.process([0., 0.]).1;
            assert!(g >= previous - 1e-12, "release not monotonic");
            previous = g;
        }
        assert!(g > 0.999, "recovered gain {g}");
    }
    #[test]
    fn ducking_checkpoint_restore_is_bit_exact() {
        let settings = Settings {
            dialogue: Dialogue { duck_db: 9., quiet_db: 6., hum: Mains::Hz50, ..Default::default() },
            ..Default::default()
        };
        let voice = |i: usize| {
            let v = 0.2 * (2. * std::f64::consts::PI * 220. * i as f64 / FS).sin();
            [v, v * 0.5]
        };
        let mut a = Chain::new(&settings).unwrap();
        for i in 0..10000 {
            a.dialogue(voice(i));
        }
        let bits = a.snapshot();
        let mut b = Chain::new(&settings).unwrap();
        b.restore(bits).unwrap();
        for i in 10000..30000 {
            let (va, ga) = a.dialogue(voice(i));
            let (vb, gb) = b.dialogue(voice(i));
            assert_eq!(va.map(f64::to_bits), vb.map(f64::to_bits));
            assert_eq!(ga.to_bits(), gb.to_bits());
        }
    }
}
