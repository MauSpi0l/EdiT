use super::*;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Filter {
    #[default]
    Bell,
    HighPass,
    LowPass,
    LowShelf,
    HighShelf,
    Notch,
}
pub(super) fn neutral(v: &[Filter; 3]) -> bool {
    *v == [Filter::Bell; 3]
}
impl Biquad {
    pub(super) fn build(b: Band, kind: Filter) -> Self {
        use Filter::*;
        let w = std::f64::consts::TAU * b.hz / FS;
        let c = w.cos();
        let a = w.sin() / (2. * b.q);
        let den = [1. + a, -2. * c, 1. - a];
        match kind {
            Bell => Self::peak(b),
            LowPass => Self::normalized([(1. - c) / 2., 1. - c, (1. - c) / 2.], den),
            HighPass => Self::normalized([(1. + c) / 2., -1. - c, (1. + c) / 2.], den),
            Notch => Self::normalized([1., -2. * c, 1.], den),
            LowShelf | HighShelf => {
                let k = amp(b.db / 2.);
                let m = k - 1.;
                let p = k + 1.;
                let t = 2. * k.sqrt() * a;
                let s = if kind == LowShelf { 1. } else { -1. };
                Self::normalized(
                    [
                        k * (p - s * m * c + t),
                        2. * k * (s * m - p * c),
                        k * (p - s * m * c - t),
                    ],
                    [p + s * m * c + t, -2. * (s * m + p * c), p + s * m * c - t],
                )
            }
        }
    }
    fn response(&self, hz: f64) -> f64 {
        let w = std::f64::consts::TAU * hz / FS;
        let mag = |a: f64, b: f64, c: f64| ((a + c) * w.cos() + b).hypot((a - c) * w.sin());
        db(mag(self.b0, self.b1, self.b2) / mag(1., self.a1, self.a2))
    }
}
impl Settings {
    pub fn eq_curve(&self) -> Result<[f64; 128]> {
        let chain = Chain::new(self)?;
        Ok(std::array::from_fn(|i| {
            let hz = 20. * 1000f64.powf(i as f64 / 127.);
            chain.filters.iter().map(|b| b.response(hz)).sum()
        }))
    }
}
#[test]
fn measured_filters() {
    use Filter::*;
    for (kind, lo, hi) in [
        (LowPass, 0., -100.),
        (HighPass, -100., 0.),
        (LowShelf, 6., 0.),
        (HighShelf, 0., 6.),
        (Bell, 0., 0.),
        (Notch, 0., 0.),
    ] {
        let f = Biquad::build(
            Band {
                hz: 1200.,
                q: 0.707,
                db: 6.,
            },
            kind,
        );
        for (hz, y) in [(0., lo), (24000., hi)] {
            let got = f.response(hz);
            assert!(if y < -90. {
                got < y
            } else {
                (got - y).abs() < 1e-5
            });
        }
        if kind == Notch {
            assert!(f.response(1200.) < -90.);
        }
    }
}
