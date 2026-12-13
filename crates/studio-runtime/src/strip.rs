use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Shape {
    Linear,
    #[default]
    Power,
    Exponential,
    Smooth,
}
impl Shape {
    fn at(self, x: f32) -> f32 {
        if x >= 1. {
            return 1.;
        }
        match self {
            Self::Linear => x,
            Self::Power => (x * std::f32::consts::FRAC_PI_2).sin(),
            Self::Exponential => x * x * x,
            Self::Smooth => x * x * (3. - 2. * x),
        }
    }
}
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Law {
    #[default]
    Stereo,
    Power,
    Mid,
    Deep,
}
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct Strip {
    pub db_tenths: i16,
    pub pan: i16,
    pub law: Law,
    pub fade_ms: [u32; 2],
    pub shape: [Shape; 2],
    pub micro: bool,
}
impl Strip {
    pub fn valid(self) -> bool {
        (-960..=120).contains(&self.db_tenths)
            && self.pan.unsigned_abs() <= 1000
            && self.fade_ms.iter().all(|v| *v <= 60000)
    }
    pub fn matrix(self) -> [f32; 2] {
        let a = 10f32.powf(self.db_tenths as f32 / 200.);
        let p = self.pan as f32 / 1000.;
        if self.law == Law::Stereo {
            return [a * (1. - p.max(0.)), a * (1. + p.min(0.))];
        }
        let k = match self.law {
            Law::Mid => 1.5,
            Law::Deep => 2.,
            _ => 1.,
        };
        let theta = (1. + p) * std::f32::consts::FRAC_PI_4;
        [theta.cos().max(0.), theta.sin()].map(|x| a * x.powf(k))
    }
    pub fn gain(self, i: u64, n: u64, f: crate::transitions::Fades) -> f32 {
        let edge = |j: usize, t: u64, cross: bool| {
            let len = (self.fade_ms[j] as u64 * 48)
                .max(if self.micro && !cross { 240 } else { 0 })
                .min(n);
            if len == 0 || t >= len {
                1.
            } else {
                self.shape[j].at(t as f32 / len.saturating_sub(1).max(1) as f32)
            }
        };
        edge(0, i, f.incoming.is_some()) * edge(1, n - 1 - i, f.outgoing.is_some())
    }
}
#[test]
fn laws_and_edges() {
    for shape in [
        Shape::Linear,
        Shape::Power,
        Shape::Smooth,
        Shape::Exponential,
    ] {
        let s = Strip {
            shape: [shape; 2],
            micro: true,
            law: Law::Power,
            ..Default::default()
        };
        let [l, r] = s.matrix();
        assert!((l * l + r * r - 1.).abs() < 1e-6);
        for i in [0, 999] {
            assert_eq!(s.gain(i, 1000, Default::default()), 0.);
        }
        assert_eq!(s.gain(500, 1000, Default::default()), 1.);
    }
}
