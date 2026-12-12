//! Bake editable Bézier paths into existing journal keys. No new playback format.
use crate::typography::kinetic::Style;
use kurbo::{CubicBez, ParamCurve, ParamCurveArclen, Point};
#[derive(Clone)]
pub struct PathDraft {
    pub points: [[i32; 2]; 4],
    pub constant: bool,
    pub ease: bool,
    pub samples: u16,
}
impl Default for PathDraft {
    fn default() -> Self {
        Self {
            points: [[-400, 160], [-250, -380], [250, -380], [400, 160]],
            constant: true,
            ease: false,
            samples: 16,
        }
    }
}
impl PathDraft {
    pub fn curve(&self) -> CubicBez {
        let [a, b, c, d] = self.points.map(|[x, y]| Point::new(x as f64, y as f64));
        CubicBez::new(a, b, c, d)
    }
    pub fn apply(&self, s: &mut Style, duration: u16) -> bool {
        if !(2..=600).contains(&duration)
            || self
                .points
                .iter()
                .flatten()
                .any(|x| !(-1500..=1500).contains(x))
        {
            return false;
        }
        let curve = self.curve();
        let length = curve.arclen(0.01);
        if length < 1. {
            return false;
        }
        let n = self.samples.clamp(2, 32).min(duration) - 1;
        let mut draft = Style::default();
        for i in 0..=n {
            let frame = (i * (duration - 1) + n / 2) / n;
            let t = f64::from(frame) / f64::from(duration - 1);
            let t = if self.ease { t * t * (3. - 2. * t) } else { t };
            let u = if self.constant && i != 0 && i != n {
                curve.inv_arclen(t * length, 0.01)
            } else {
                t
            };
            let p = curve.eval(u);
            if !draft.put_position_key(frame, [p.x.round() as i32, p.y.round() as i32], false) {
                return false;
            }
        }
        s.position_keys = draft.position_keys;
        true
    }
}
#[test]
fn e34_path() {
    let mut s = Style::default();
    let mut d = PathDraft::default();
    assert!(d.apply(&mut s, 600));
    assert!(s.valid());
    assert_eq!(s.position_at(0.), [-400., 160.]);
    assert_eq!(s.position_at(599.), [400., 160.]);
    assert!(s.position_at(300.)[1] < -100.);
    assert!(d.apply(&mut s, 3));
    assert_eq!(s.position_keys.len(), 3);
    d.points = [[0, 0]; 4];
    assert!(!d.apply(&mut s, 3));
    assert_eq!(s.position_keys.len(), 3);
}

impl PathDraft {
    // Progress by one equal portion of the path per accepted attack.
    pub fn on_hits(&self, s: &mut Style, duration: u16, marks: &[u16]) -> bool {
        if !(2..=32).contains(&marks.len())
            || duration > 600
            || marks.iter().any(|&t| t >= duration)
            || marks.windows(2).any(|m| m[0] >= m[1])
        {
            return false;
        }
        let mut path = self.clone();
        path.samples = marks.len() as u16;
        if !path.apply(s, path.samples) {
            return false;
        }
        for (k, &time) in s.position_keys.iter_mut().zip(marks) {
            k.frame = time
        }
        true
    }
}
#[test]
fn e34_sync() {
    let mut s = Style::default();
    let path = PathDraft::default();
    assert!(path.on_hits(&mut s, 100, &[2, 16, 52, 85]));
    assert!(s.valid());
    assert_eq!(s.position_keys[2].frame, 52);
    assert!(!path.on_hits(&mut s, 100, &[2, 2]));
    assert!(!path.on_hits(&mut s, 100, &[2, 100]));
    assert_eq!(s.position_at(99.), [400., 160.]);
}
