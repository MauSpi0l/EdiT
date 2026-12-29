//! Títulos/gráficos por keyframes: posición, opacidad y escala animadas
//! con interpolación determinista declarada, evaluadas en el tiempo
//! propio τ(t) del clip dueño cuando éste tiene retime.
//!
//! Semántica (relativa a la capa gráfica ya construida, para no aplastar
//! los offsets internos de glifos/placas):
//! - `x`/`y`: desplazamiento aditivo en milésimas de altura de lienzo
//!   (las unidades de `douno_motion_graphics`);
//! - `opacity`: multiplicador en milésimas (0..=1000);
//! - `scale`: multiplicador en milésimas sobre ancho y alto.
//!
//! Cada keyframe declara la interpolación de su segmento: `linear` o
//! `smooth` (smoothstep 3t²−2t³). Antes del primer keyframe y después
//! del último el valor se mantiene (hold declarado). Todo entero
//! serializable: el journal guarda exactamente lo aprobado.
//!
//! Render: la transformada se hornea por frame entero en las capas
//! motion (`apply_to_layers`), muestreando la base existente más el
//! keyframe en τ(frame). En frames enteros el valor es exacto; el
//! obturador sub-frame interpola linealmente entre frames horneados.

use crate::retime::Ramp;
use douno_core::Result;
use douno_motion_graphics::{Key as MotionKey, Layer as MotionLayer, Scalar};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Interp {
    #[default]
    Linear,
    /// Smoothstep 3t²−2t³: derivada cero en ambos extremos.
    Smooth,
}

impl Interp {
    pub fn progress(self, t: f64) -> f64 {
        match self {
            Interp::Linear => t,
            Interp::Smooth => t * t * (3. - 2. * t),
        }
    }
    pub fn nombre(self) -> &'static str {
        match self {
            Interp::Linear => "lineal",
            Interp::Smooth => "suavizada (smoothstep)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParamKey {
    /// Frame en tiempo propio τ del clip (no tiempo de timeline).
    pub frame: u64,
    /// Valor en milésimas (ver semántica del módulo).
    pub value_milli: i32,
    /// Interpolación del segmento que empieza en este keyframe.
    #[serde(default)]
    pub interp: Interp,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TitleKeyframes {
    pub x: Vec<ParamKey>,
    pub y: Vec<ParamKey>,
    pub opacity: Vec<ParamKey>,
    pub scale: Vec<ParamKey>,
}

/// Muestra evaluada en un τ dado; `None` = parámetro no animado.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub x_milli: Option<f64>,
    pub y_milli: Option<f64>,
    pub opacity_milli: Option<f64>,
    pub scale_milli: Option<f64>,
}

fn track_valid(keys: &[ParamKey], lo: i32, hi: i32, frames: Option<u64>) -> bool {
    keys.len() <= 4096
        && keys.windows(2).all(|w| w[0].frame < w[1].frame)
        && keys
            .iter()
            .all(|k| (lo..=hi).contains(&k.value_milli) && frames.is_none_or(|n| k.frame < n))
}

fn track_at(keys: &[ParamKey], tau: f64) -> Option<f64> {
    if keys.is_empty() {
        return None;
    }
    if !tau.is_finite() {
        return None;
    }
    let i = keys.partition_point(|k| (k.frame as f64) <= tau);
    if i == 0 {
        return Some(keys[0].value_milli as f64);
    }
    if i == keys.len() {
        return Some(keys[i - 1].value_milli as f64);
    }
    let (a, b) = (keys[i - 1], keys[i]);
    let t = (tau - a.frame as f64) / (b.frame - a.frame) as f64;
    Some(a.value_milli as f64 + (b.value_milli - a.value_milli) as f64 * a.interp.progress(t))
}

impl TitleKeyframes {
    /// `frames`: duración del item gráfico; todo keyframe debe caer
    /// dentro. Sin `frames`, solo cotas de valor/orden.
    pub fn valid(&self, frames: Option<u64>) -> bool {
        !(self.x.is_empty()
            && self.y.is_empty()
            && self.opacity.is_empty()
            && self.scale.is_empty())
            && track_valid(&self.x, -4000, 4000, frames)
            && track_valid(&self.y, -4000, 4000, frames)
            && track_valid(&self.opacity, 0, 1000, frames)
            && track_valid(&self.scale, 50, 8000, frames)
    }

    /// Evalúa en tiempo propio τ (frames, puede ser fraccionario o
    /// negativo en reverse: hold en los extremos).
    pub fn at_tau(&self, tau: f64) -> Sample {
        Sample {
            x_milli: track_at(&self.x, tau),
            y_milli: track_at(&self.y, tau),
            opacity_milli: track_at(&self.opacity, tau),
            scale_milli: track_at(&self.scale, tau),
        }
    }

    /// Evalúa en un frame local del clip dueño: τ(frame) si hay retime
    /// (freeze ⇒ τ constante; reverse ⇒ keyframes hacia atrás), o el
    /// propio frame sin retime.
    pub fn at_clip_frame(&self, frame: u64, ramp: Option<&Ramp>) -> Sample {
        let tau = ramp.map_or(frame as f64, |r| r.integral(frame as f64));
        self.at_tau(tau)
    }

    pub fn motivos(&self) -> Vec<String> {
        let describe = |nombre: &str, keys: &[ParamKey], unidad: &str| -> Option<String> {
            if keys.is_empty() {
                return None;
            }
            let interps: Vec<&str> = {
                let mut v: Vec<&str> = keys.iter().map(|k| k.interp.nombre()).collect();
                v.dedup();
                v
            };
            Some(format!(
                "{nombre}: {} keyframe(s) en τ [{}..={}], {}..={} {unidad}, interpolación {}",
                keys.len(),
                keys[0].frame,
                keys[keys.len() - 1].frame,
                keys.iter().map(|k| k.value_milli).min().unwrap(),
                keys.iter().map(|k| k.value_milli).max().unwrap(),
                interps.join("+")
            ))
        };
        let mut m: Vec<String> = [
            describe("posición x", &self.x, "milli-altura"),
            describe("posición y", &self.y, "milli-altura"),
            describe("opacidad", &self.opacity, "milli"),
            describe("escala", &self.scale, "milli"),
        ]
        .into_iter()
        .flatten()
        .collect();
        m.push(
            "evaluado en tiempo propio τ(t) del clip dueño si tiene retime; hold fuera de rango"
                .into(),
        );
        m
    }

    /// Hornea la transformada en las capas motion del título, frame
    /// entero a frame entero. `tau_of` mapea frame local del título a
    /// τ del clip dueño. Las capas deben ser locales (start 0,
    /// end = duración) — el desplazamiento a timeline va después.
    pub fn apply_to_layers(
        &self,
        layers: &mut [MotionLayer],
        duration: u64,
        tau_of: impl Fn(u64) -> f64,
    ) -> Result<()> {
        if !self.valid(Some(duration)) || duration == 0 || duration > 4096 {
            return Err("keyframes de título fuera de cotas o de duración".into());
        }
        // Muestras por frame una sola vez, compartidas por las capas.
        let samples: Vec<Sample> = (0..duration).map(|f| self.at_tau(tau_of(f))).collect();
        if samples.iter().any(|s| {
            [s.x_milli, s.y_milli, s.opacity_milli, s.scale_milli]
                .iter()
                .flatten()
                .any(|v| !v.is_finite())
        }) {
            return Err("τ(t) no finito para keyframes de título".into());
        }
        let bake =
            |base: &Scalar, f: fn(&Sample) -> Option<f64>, combine: fn(f32, f64) -> f32| {
                Scalar::Animated(
                    samples
                        .iter()
                        .enumerate()
                        .map(|(t, s)| MotionKey {
                            frame: t as u64,
                            value: combine(base.at(t as f64), f(s).unwrap_or(0.)),
                            bezier: [0., 0., 1., 1.],
                        })
                        .collect(),
                )
            };
        for layer in layers.iter_mut() {
            if layer.start != 0 || layer.end != duration {
                return Err("keyframes de título exigen capas locales del título".into());
            }
            if !self.x.is_empty() {
                layer.x = bake(&layer.x, |s| s.x_milli, |b, v| b + (v / 1000.) as f32);
            }
            if !self.y.is_empty() {
                layer.y = bake(&layer.y, |s| s.y_milli, |b, v| b + (v / 1000.) as f32);
            }
            if !self.opacity.is_empty() {
                layer.opacity = bake(
                    &layer.opacity,
                    |s| s.opacity_milli,
                    |b, v| (b * (v / 1000.) as f32).clamp(0., 1.),
                );
            }
            if !self.scale.is_empty() {
                layer.width = bake(
                    &layer.width,
                    |s| s.scale_milli,
                    |b, v| b * (v / 1000.) as f32,
                );
                layer.height = bake(
                    &layer.height,
                    |s| s.scale_milli,
                    |b, v| b * (v / 1000.) as f32,
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::retime::RateKey;
    use douno_motion_graphics::{Paint, Shape};

    fn key(frame: u64, value_milli: i32, interp: Interp) -> ParamKey {
        ParamKey {
            frame,
            value_milli,
            interp,
        }
    }

    fn ejemplo() -> TitleKeyframes {
        TitleKeyframes {
            x: vec![key(0, -200, Interp::Linear), key(20, 200, Interp::Linear)],
            y: vec![key(0, 0, Interp::Smooth), key(20, 100, Interp::Linear)],
            opacity: vec![
                key(0, 0, Interp::Smooth),
                key(10, 1000, Interp::Linear),
                key(20, 0, Interp::Linear),
            ],
            scale: vec![key(0, 500, Interp::Linear), key(20, 1500, Interp::Linear)],
        }
    }

    #[test]
    fn valores_exactos_en_claves_e_intermedios() {
        let k = ejemplo();
        assert!(k.valid(Some(21)));
        // En las claves: exacto.
        assert_eq!(k.at_tau(0.).x_milli, Some(-200.));
        assert_eq!(k.at_tau(20.).x_milli, Some(200.));
        assert_eq!(k.at_tau(10.).opacity_milli, Some(1000.));
        // Lineal intermedio: x(5) = -100, escala(10) = 1000 exactos.
        assert_eq!(k.at_tau(5.).x_milli, Some(-100.));
        assert_eq!(k.at_tau(10.).scale_milli, Some(1000.));
        // Suavizada: smoothstep(0.25)=0.15625, smoothstep(0.5)=0.5.
        assert_eq!(k.at_tau(5.).y_milli, Some(15.625));
        assert_eq!(k.at_tau(10.).y_milli, Some(50.));
        assert_eq!(k.at_tau(2.5).opacity_milli, Some(156.25));
        assert_eq!(k.at_tau(5.).opacity_milli, Some(500.));
        // Hold declarado fuera de rango (incl. τ negativo de reverse).
        assert_eq!(k.at_tau(-30.).x_milli, Some(-200.));
        assert_eq!(k.at_tau(999.).x_milli, Some(200.));
        eprintln!(
            "TITLE-KF x(5)={:?} y(5)={:?} op(2.5)={:?} scale(10)={:?}",
            k.at_tau(5.).x_milli,
            k.at_tau(5.).y_milli,
            k.at_tau(2.5).opacity_milli,
            k.at_tau(10.).scale_milli
        );
        // Fuera de cotas / vacío / desordenado: no valida.
        assert!(!TitleKeyframes::default().valid(Some(21)));
        assert!(
            !k.valid(Some(20)),
            "keyframe en el frame 20 fuera de 20 frames"
        );
        let mut bad = ejemplo();
        bad.opacity[1].value_milli = 1001;
        assert!(!bad.valid(Some(21)));
        let mut bad = ejemplo();
        bad.x.swap(0, 1);
        assert!(!bad.valid(Some(21)));
        // Serializable exacto (payload del journal).
        let json = serde_json::to_string(&k).unwrap();
        assert_eq!(serde_json::from_str::<TitleKeyframes>(&json).unwrap(), k);
    }

    #[test]
    fn tiempo_propio_freeze_reverse_y_doble() {
        let k = ejemplo();
        // Freeze (rate 0): τ constante, el título no avanza.
        let freeze = Ramp {
            keys: vec![RateKey { frame: 0, rate: 0. }],
        };
        assert_eq!(k.at_clip_frame(15, Some(&freeze)).x_milli, Some(-200.));
        // 2x: frame local 5 = τ 10.
        let fast = Ramp {
            keys: vec![RateKey { frame: 0, rate: 2. }],
        };
        assert_eq!(k.at_clip_frame(5, Some(&fast)).x_milli, Some(0.));
        assert_eq!(k.at_clip_frame(5, Some(&fast)).opacity_milli, Some(1000.));
        // Reverse desde τ=20 implícito por rampa que baja: rate -1 tras
        // subir 20 frames en 10 (2x) y volver.
        let vuelta = Ramp {
            keys: vec![
                RateKey { frame: 0, rate: 2. },
                RateKey {
                    frame: 10,
                    rate: 2.,
                },
                RateKey {
                    frame: 12,
                    rate: -2.,
                },
                RateKey {
                    frame: 22,
                    rate: -2.,
                },
            ],
        };
        // τ(10)=20 (x=200); tras el giro τ(17)=10 (x=0): hacia atrás.
        assert_eq!(k.at_clip_frame(10, Some(&vuelta)).x_milli, Some(200.));
        assert_eq!(k.at_clip_frame(17, Some(&vuelta)).x_milli, Some(0.));
        // Sin retime: τ = frame.
        assert_eq!(k.at_clip_frame(5, None).x_milli, Some(-100.));
    }

    #[test]
    fn horneado_en_capas_motion_exacto() {
        let k = ejemplo();
        let layer = |id: &str, x: f32| MotionLayer {
            id: id.into(),
            start: 0,
            end: 21,
            shape: Shape::RoundedRect { radius: 0.1 },
            paint: Paint::Solid { rgb: [1., 1., 1.] },
            x: Scalar::Constant(x),
            y: Scalar::Constant(0.3),
            width: Scalar::Constant(0.4),
            height: Scalar::Constant(0.1),
            rotation: Scalar::Constant(0.),
            opacity: Scalar::Constant(0.8),
            blend: Default::default(),
        };
        let mut layers = vec![layer("glyph-a", -0.1), layer("glyph-b", 0.1)];
        // τ = 2·frame (clip dueño a doble velocidad).
        k.apply_to_layers(&mut layers, 21, |f| 2. * f as f64)
            .unwrap();
        // Frame 5 ⇒ τ 10: x offset 0, opacidad 0.8·1, escala 1.
        assert_eq!(layers[0].x.at(5.), -0.1);
        assert_eq!(layers[1].x.at(5.), 0.1);
        assert_eq!(layers[0].opacity.at(5.), 0.8);
        assert_eq!(layers[0].width.at(5.), 0.4);
        // Frame 0 ⇒ τ 0: x −0.2, opacidad 0, escala 0.5.
        assert!((layers[0].x.at(0.) - -0.3).abs() < 1e-6);
        assert_eq!(layers[0].opacity.at(0.), 0.);
        assert!((layers[0].width.at(0.) - 0.2).abs() < 1e-6);
        assert!((layers[0].y.at(0.) - 0.3).abs() < 1e-6);
        // Frame 10 ⇒ τ 20: x +0.2, y +0.1, escala 1.5, opacidad 0.
        assert!((layers[1].x.at(10.) - 0.3).abs() < 1e-6);
        assert!((layers[0].y.at(10.) - 0.4).abs() < 1e-6);
        assert!((layers[0].height.at(10.) - 0.15).abs() < 1e-6);
        assert_eq!(layers[0].opacity.at(10.), 0.);
        eprintln!(
            "TITLE-KF baked f5 x={} op={} w={} | f10 x={} y={} h={}",
            layers[0].x.at(5.),
            layers[0].opacity.at(5.),
            layers[0].width.at(5.),
            layers[1].x.at(10.),
            layers[0].y.at(10.),
            layers[0].height.at(10.)
        );
        // Capas no locales: rechazo explícito, sin hornear a medias.
        let mut bad = vec![layer("x", 0.)];
        bad[0].start = 3;
        bad[0].end = 24;
        assert!(k.apply_to_layers(&mut bad, 21, |f| f as f64).is_err());
    }
}
