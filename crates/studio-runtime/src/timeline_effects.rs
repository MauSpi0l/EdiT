//! Canonical journal clip effects. Integer authoring avoids nonfinite JSON and
//! preserves Eq for journal replay. Render uses the existing CPU compositor.
use super::*;
use douno_linear_render::{
    compositor::{Ease, Key, Layer},
    filmcraft_geom::{Affine, Rect, Vec2},
};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Motion {
    pub zoom_ppm: u32,
    pub x_ppm: i32,
    pub y_ppm: i32,
    pub rotation_mdeg: i32,
    pub opacity_ppm: u32,
    pub exposure_milli_ev: i32,
    #[serde(default)]
    pub opacity_keys: Vec<Opacity>,
    #[serde(default, skip_serializing_if = "Optics::neutral")]
    pub optics: Optics,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub channels: BTreeMap<Param, Curve>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stack: Vec<douno_linear_render::clip_fx::Fx>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<PathDraft>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stabilization: Option<douno_linear_render::layer_fx::Stabilizer>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Opacity {
    pub frame: u64,
    pub value_ppm: u32,
    #[serde(default)]
    pub smooth: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bezier_ppm: Option<[u32; 4]>,
}
impl Default for Motion {
    fn default() -> Self {
        Self {
            zoom_ppm: 1000000,
            x_ppm: 0,
            y_ppm: 0,
            rotation_mdeg: 0,
            opacity_ppm: 1000000,
            exposure_milli_ev: 0,
            opacity_keys: vec![],
            optics: Default::default(),
            channels: Default::default(),
            stack: vec![],
            paths: vec![],
            stabilization: None,
        }
    }
}
impl Motion {
    pub fn validate(&self, frames: u64) -> Result<()> {
        if frames == 0
            || self.stack.len() > 16
            || self.stack.iter().any(|fx| !fx.valid())
            || self.paths.len() > 4
            || self.paths.iter().any(|p| p.compile(frames).is_none())
        {
            return Err(err("Invalid Bezier path or frame count"));
        }
        if !(50000..=8000000).contains(&self.zoom_ppm)
            || self.x_ppm.unsigned_abs() > 4000000
            || self.y_ppm.unsigned_abs() > 4000000
            || self.rotation_mdeg.unsigned_abs() > 3600000
            || self.opacity_ppm > 1000000
            || self.exposure_milli_ev.unsigned_abs() > 4000
            || self.opacity_keys.len() > 256
            || self.opacity_keys.iter().any(|k| {
                k.frame >= frames
                    || k.value_ppm > 1000000
                    || k.bezier_ppm.is_some_and(|p| p.iter().any(|&x| x > 1000000))
            })
            || self
                .opacity_keys
                .windows(2)
                .any(|w| w[0].frame >= w[1].frame)
        {
            return Err(err("Invalid motion or exposure key"));
        }
        if self
            .stabilization
            .as_ref()
            .is_some_and(|s| !s.valid() || s.offsets.len() as u64 != frames)
            || !self.optics.valid()
            || self.channels.iter().any(|(p, c)| !c.valid(*p, frames))
            || (!self.opacity_keys.is_empty() && self.channels.contains_key(&Param::Opacity))
        {
            return Err(err("Invalid animation or optics"));
        }
        let m = self.affine();
        let b = m.bounds(&Rect::new(0., 0., 1., 1.));
        if m.inverse().is_none() || ![b.x, b.y, b.w, b.h].iter().all(|v| v.is_finite()) {
            return Err(err("Invalid FilmCraft affine geometry"));
        }
        Ok(())
    }
    /// Normalized authoring-space bounds, not aspect-correct output pixel bounds.
    pub fn affine(&self) -> Affine {
        let z = self.zoom_ppm as f64 / 1e6;
        Affine::motion(
            Vec2::new(0.5 + self.x_ppm as f64 / 1e6, 0.5 + self.y_ppm as f64 / 1e6),
            Vec2::new(z, z),
            self.rotation_mdeg as f64 / 1000.,
            Vec2::new(
                self.optics.anchor[0] as f64 / 1e6,
                self.optics.anchor[1] as f64 / 1e6,
            ),
        )
    }
    pub fn apply(&self, l: &mut Layer, frames: u64) -> Result<()> {
        self.apply_at(l, frames, 0)
    }
    pub fn apply_at(&self, l: &mut Layer, frames: u64, source: u64) -> Result<()> {
        self.validate(frames)?;
        let fit = l.zoom;
        let origin = l.position;
        l.optics = self.optics;
        l.stack.clone_from(&self.stack);
        l.paths = self
            .paths
            .iter()
            .map(|p| p.compile(frames).ok_or_else(|| err("Invalid path")))
            .collect::<Result<_>>()?;
        l.stabilization = self.stabilization.clone();
        l.blend = self.optics.blend;
        l.zoom *= self.zoom_ppm as f32 / 1e6;
        l.position[0] += self.x_ppm as f32 / 1e6;
        l.position[1] += self.y_ppm as f32 / 1e6;
        l.rotation_deg = self.rotation_mdeg as f32 / 1000.;
        l.opacity = self.opacity_ppm as f32 / 1e6;
        l.exposure_ev = self.exposure_milli_ev as f32 / 1000.;
        l.opacity_keys.clear();

        l.opacity_keys.extend(self.opacity_keys.iter().map(|k| Key {
            frame: k.frame,
            value: k.value_ppm as f32 / 1e6,
            ease: k.bezier_ppm.map(Ease::Bezier).unwrap_or(if k.smooth {
                Ease::Smooth
            } else {
                Ease::Linear
            }),
        }));
        for (&param, curve) in &self.channels {
            let (dst, mul, offset, index) = match param {
                Param::X => (&mut l.x_keys, 1., origin[0], 0),
                Param::Y => (&mut l.y_keys, 1., origin[1], 1),
                Param::Scale => (&mut l.zoom_keys, fit, 0., 2),
                Param::Rotation => (&mut l.rotation_keys, 1., 0., 3),
                Param::Opacity => (&mut l.opacity_keys, 1., 0., 4),
            };
            l.key_offsets[index] = if curve.content { source } else { 0 };
            *dst = curve
                .points
                .iter()
                .map(|k| Key {
                    frame: if k.end { frames - 1 } else { k.frame },
                    value: offset + mul * k.value as f32 / param.unit(),
                    ease: k.ease,
                })
                .collect();
        }
        Ok(())
    }
}
pub use douno_linear_render::compositor::Ease as Interpolation;
pub use douno_linear_render::{
    compositor::Blend,
    layer_fx::{Lens, Matte, Optics},
};
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Param {
    X,
    Y,
    Scale,
    Rotation,
    Opacity,
}
impl Param {
    pub fn unit(self) -> f32 {
        if self == Self::Rotation {
            1000.
        } else {
            1e6
        }
    }
    pub fn range(self) -> std::ops::RangeInclusive<i32> {
        match self {
            Self::X | Self::Y => -4000000..=4000000,
            Self::Scale => 50000..=8000000,
            Self::Rotation => -3600000..=3600000,
            Self::Opacity => 0..=1000000,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub frame: u64,
    pub end: bool,
    pub value: i32,
    pub ease: Ease,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Curve {
    pub content: bool,
    pub points: Vec<Point>,
}
impl Curve {
    fn valid(&self, p: Param, n: u64) -> bool {
        (1..=512).contains(&self.points.len())
            && self.points.iter().all(|k| {
                p.range().contains(&k.value)
                    && (!k.end || !self.content)
                    && (self.content || k.end || k.frame < n)
                    && !matches!(k.ease,Ease::Bezier(v) if v.iter().any(|&x|x>1000000))
            })
            && self.points.windows(2).all(|w| {
                !w[0].end
                    && w[0].frame
                        < if w[1].end {
                            n.saturating_sub(1)
                        } else {
                            w[1].frame
                        }
            })
    }
    pub fn put(&mut self, k: Point, n: u64) {
        let f = |v: &Point| if v.end { n.saturating_sub(1) } else { v.frame };
        match self.points.binary_search_by_key(&f(&k), f) {
            Ok(i) => self.points[i] = k,
            Err(i) => self.points.insert(i, k),
        }
    }
}
pub fn content_frame(samples: u64, fps: douno_core::time::Rate) -> u64 {
    ((samples as u128 * fps.num as u128 + 24000 * fps.den as u128) / (48000 * fps.den as u128))
        as u64
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filmcraft_curve_applies_to_existing_compositor() {
        let mut m = Motion::default();
        m.opacity_keys = vec![
            Opacity {
                frame: 0,
                value_ppm: 0,
                smooth: false,
                bezier_ppm: Some([420000, 0, 1000000, 1000000]),
            },
            Opacity {
                frame: 10,
                value_ppm: 1000000,
                smooth: false,
                bezier_ppm: None,
            },
        ];
        let mut l = Layer::default();
        m.apply(&mut l, 11).unwrap();
        assert_eq!(l.opacity_keys.len(), 2);
        assert!(douno_linear_render::compositor::animated(&l.opacity_keys, 5, 0.) < 0.5);
        assert_eq!(
            douno_linear_render::compositor::animated(&l.opacity_keys, 10, 0.),
            1.
        );
    }
}
#[cfg(test)]
mod animation_checks {
    use super::*;
    use douno_linear_render::compositor::animated;
    #[test]
    fn sparse_source_and_pinned_keys() {
        let mut m = Motion::default();
        let point = |frame, value, end| Point {
            frame,
            value,
            end,
            ease: Ease::Linear,
        };
        m.channels.insert(
            Param::X,
            Curve {
                content: true,
                points: vec![point(30, 0, false), point(50, 1000000, false)],
            },
        );
        m.channels.insert(
            Param::Rotation,
            Curve {
                content: false,
                points: vec![point(0, 0, false), point(10, 720000, true)],
            },
        );
        let mut l = Layer::default();
        m.apply_at(&mut l, 101, 40).unwrap();
        assert_eq!(animated(&l.x_keys, l.key_offsets[0], 0.), 0.5);
        assert_eq!(animated(&l.rotation_keys, 50, 0.), 360.);
        assert_eq!(animated(&l.rotation_keys, 100, 0.), 720.);
        assert_eq!(
            serde_json::from_str::<Motion>(&serde_json::to_string(&m).unwrap()).unwrap(),
            m
        );
    }
    #[test]
    fn long_curve_uses_two_keys() {
        let mut m = Motion::default();
        m.opacity_keys = vec![
            Opacity {
                frame: 0,
                value_ppm: 0,
                smooth: false,
                bezier_ppm: Some([420000, 0, 580000, 1000000]),
            },
            Opacity {
                frame: 100000,
                value_ppm: 1000000,
                smooth: false,
                bezier_ppm: None,
            },
        ];
        let mut l = Layer::default();
        m.apply(&mut l, 100001).unwrap();
        assert_eq!(l.opacity_keys.len(), 2);
        assert!((animated(&l.opacity_keys, 50000, 1.) - 0.5).abs() < 1e-6);
    }
}
pub use douno_linear_render::layer_fx::Combine;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PathDraft {
    pub points: Vec<(u64, Vec<[[i32; 2]; 3]>)>,
    pub feather: u16,
    pub expand: i16,
    pub opacity: u16,
    pub invert: bool,
    pub local: bool,
    pub mode: Combine,
}
impl PathDraft {
    pub fn new(ellipse: bool) -> Self {
        use douno_linear_render::vfx::*;
        let pts = if ellipse {
            ellipse_vertices([0.5; 2], [0.25; 2])
        } else {
            [[0.25, 0.25], [0.75, 0.25], [0.75, 0.75], [0.25, 0.75]]
                .map(|p| BezierVertex::smooth(p, [0.; 2]))
                .to_vec()
        };
        Self {
            points: vec![(
                0,
                pts.into_iter()
                    .map(|v| [v.p, v.t_in, v.t_out].map(|p| p.map(|x| (x * 10000.).round() as i32)))
                    .collect(),
            )],
            feather: 5,
            expand: 0,
            opacity: 1000,
            invert: false,
            local: false,
            mode: Combine::Add,
        }
    }
    fn compile(&self, n: u64) -> Option<douno_linear_render::layer_fx::PathMask> {
        use douno_linear_render::{layer_fx::PathMask, vfx::*};
        if self.points.len() > 64 || self.points.iter().any(|(f, _)| *f >= n) {
            return None;
        }
        let keys = self
            .points
            .iter()
            .map(|(f, pts)| BezierKey {
                frame: *f,
                vertices: pts
                    .iter()
                    .map(|p| {
                        let [p, t_in, t_out] = p.map(|q| q.map(|x| x as f32 / 10000.));
                        BezierVertex { p, t_in, t_out }
                    })
                    .collect(),
            })
            .collect();
        let mut path = BezierMask {
            keys,
            feather: self.feather as f32 / 1000.,
        }
        .to_roto()?;
        path.invert = self.invert;
        let m = PathMask {
            path,
            expand: self.expand,
            opacity: self.opacity,
            mode: self.mode,
            local: self.local,
        };
        m.valid().then_some(m)
    }
}
#[test]
fn animated_path_local_and_subtract() {
    use douno_linear_render::layer_fx::coverage;
    let mut m = Motion::default();
    let mut p = PathDraft::new(true);
    p.local = true;
    let mut moved = p.points[0].1.clone();
    for v in &mut moved {
        v[0][0] += 2000;
    }
    p.points.push((10, moved));
    m.paths.push(p);
    let mut l = Layer::default();
    m.apply(&mut l, 11).unwrap();
    assert_eq!(coverage(&[l.paths[0].prepare(0)], 0.35, 0.5), [1., 1.]);
    assert_eq!(coverage(&[l.paths[0].prepare(10)], 0.35, 0.5), [1., 0.]);
    let mut hole = PathDraft::new(false);
    hole.mode = Combine::Subtract;
    m.paths.push(hole);
    m.apply(&mut l, 11).unwrap();
    assert_eq!(coverage(&[l.paths[1].prepare(0)], 0.5, 0.5), [0., 1.]);
}
