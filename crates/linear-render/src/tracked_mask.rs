//! Máscara feather animada conducida por tracking NCC subpíxel.
//!
//! La semilla aprobada (centro + polígono relativo) genera la trayectoria
//! con `tracking::track_sequence` (plantilla anclada, verificación
//! forward-backward); la máscara feather sigue esa trayectoria frame a
//! frame en render. Todo el payload es entero serializable (ppm /
//! milli-px / milli-score): el journal guarda exactamente lo aprobado y
//! quitar el registro restaura el clip sin máscara.
//!
//! Abstención explícita, nunca posición inventada:
//! - cada frame lleva `accepted` con su score/margin medidos; un frame
//!   perdido declara `accepted: false` y su centro es, por construcción
//!   validada, el último centro aceptado (no una extrapolación);
//! - en render, un frame perdido **se abstiene**: la capa no se compone
//!   ese frame (fail-closed) en vez de aplicar la máscara en una posición
//!   vieja o adivinada;
//! - si menos de la mitad de los frames se aceptan, `build` se abstiene
//!   entero y no produce propuesta que aprobar.

use crate::mask_fx::FeatherMask;
use crate::tracking::{TrackParams, track_sequence};
use crate::vfx::{Roto, RotoKey};
use douno_core::Result;
use serde::{Deserialize, Serialize};

/// Presupuesto de trayectoria: 2 h a 60 fps, como la curva de retime.
pub const MAX_STEPS: usize = 7200 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackedStep {
    pub frame: u64,
    /// Centro medido en ppm del frame fuente. En un frame perdido es el
    /// último centro aceptado, declarado como tal por `accepted: false`.
    pub center_ppm: [i32; 2],
    /// Score NCC medido, en milésimas (-1000..=1000).
    pub score_milli: i32,
    /// Margen sobre el segundo pico distinto, en milésimas.
    pub margin_milli: i32,
    pub accepted: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackedMask {
    /// Semilla aprobada: centro inicial en ppm.
    pub seed_ppm: [u32; 2],
    /// Tamaño del frame fuente donde se midió la trayectoria.
    pub source_size: [u32; 2],
    /// Polígono relativo al centro, en ppm (3..=128 vértices).
    pub polygon_offsets_ppm: Vec<[i32; 2]>,
    pub feather_milli_px: u32,
    pub expand_milli_px: i32,
    pub opacity: u16,
    pub invert: bool,
    pub params: TrackParams,
    /// SHA-256 de la evidencia de análisis (frames/semilla) revisada.
    pub evidence_sha256: String,
    /// Un paso por frame del clip, contiguos desde 0.
    pub steps: Vec<TrackedStep>,
}

fn hex64(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl TrackedMask {
    pub fn valid(&self) -> bool {
        if self.seed_ppm.iter().any(|v| *v > 1_000_000)
            || self.source_size.iter().any(|v| *v == 0 || *v > 16384)
            || !(3..=128).contains(&self.polygon_offsets_ppm.len())
            || self
                .polygon_offsets_ppm
                .iter()
                .flatten()
                .any(|v| v.unsigned_abs() > 1_000_000)
            || self.feather_milli_px > 256_000
            || self.expand_milli_px.unsigned_abs() > 256_000
            || self.opacity > 1000
            || !self.params.valid()
            || !hex64(&self.evidence_sha256)
            || self.steps.is_empty()
            || self.steps.len() > MAX_STEPS
        {
            return false;
        }
        // Pasos contiguos, semilla aceptada en el frame 0, y ningún centro
        // inventado: lo aceptado cumple los umbrales aprobados y lo
        // perdido repite el último centro aceptado.
        let mut last_accepted: Option<[i32; 2]> = None;
        for (i, s) in self.steps.iter().enumerate() {
            if s.frame != i as u64
                || s.center_ppm
                    .iter()
                    .any(|v| !(-1_000_000..=2_000_000).contains(v))
                || !(-1000..=1000).contains(&s.score_milli)
                || !(-1000..=1000).contains(&s.margin_milli)
            {
                return false;
            }
            if s.accepted {
                if i > 0
                    && (s.score_milli < i32::from(self.params.min_score)
                        || s.margin_milli < i32::from(self.params.min_margin))
                {
                    return false;
                }
                last_accepted = Some(s.center_ppm);
            } else if last_accepted != Some(s.center_ppm) {
                return false;
            }
        }
        self.steps[0].accepted
            && self.steps[0].center_ppm == self.seed_ppm.map(|v| v as i32)
            && self.accepted_count() * 2 >= self.steps.len()
    }

    pub fn accepted_count(&self) -> usize {
        self.steps.iter().filter(|s| s.accepted).count()
    }

    /// Frames declarados perdidos (abstención en render).
    pub fn lost_frames(&self) -> Vec<u64> {
        self.steps
            .iter()
            .filter(|s| !s.accepted)
            .map(|s| s.frame)
            .collect()
    }

    /// Centro medido en píxeles de un raster `size`; `None` si el frame
    /// se perdió o está fuera de la trayectoria (abstención).
    pub fn center_px(&self, frame: u64, size: [usize; 2]) -> Option<[f64; 2]> {
        let s = self.steps.get(frame as usize)?;
        if !s.accepted {
            return None;
        }
        Some([
            s.center_ppm[0] as f64 / 1e6 * size[0] as f64,
            s.center_ppm[1] as f64 / 1e6 * size[1] as f64,
        ])
    }

    /// La máscara feather de ese frame, o `None` en abstención.
    pub fn feather_mask_at(&self, frame: u64) -> Option<FeatherMask> {
        let s = self.steps.get(frame as usize)?;
        if !s.accepted {
            return None;
        }
        let points = self
            .polygon_offsets_ppm
            .iter()
            .map(|o| {
                [
                    (s.center_ppm[0] + o[0]) as f32 / 1e6,
                    (s.center_ppm[1] + o[1]) as f32 / 1e6,
                ]
            })
            .collect();
        Some(FeatherMask {
            shape: Roto {
                keys: vec![RotoKey { frame, points }],
                feather: 0.,
                invert: self.invert,
            },
            feather_milli_px: self.feather_milli_px,
            expand_milli_px: self.expand_milli_px,
            opacity: self.opacity,
        })
    }

    /// Cobertura 0..=1 (antes de opacidad); `None` = abstención.
    pub fn coverage(&self, frame: u64, uv: [f32; 2], size: [usize; 2]) -> Option<f32> {
        self.feather_mask_at(frame)
            .map(|m| m.coverage(frame, uv, size))
    }

    /// Alpha rasterizado del frame; `Ok(None)` = abstención declarada.
    pub fn rasterize(&self, frame: u64, w: usize, h: usize) -> Result<Option<Vec<f32>>> {
        match self.feather_mask_at(frame) {
            Some(m) => m.rasterize(frame, w, h).map(Some),
            None => Ok(None),
        }
    }

    /// Motivos con números medidos, para el journal.
    pub fn motivos(&self) -> Vec<String> {
        let lost = self.lost_frames();
        let min_score = self
            .steps
            .iter()
            .skip(1)
            .filter(|s| s.accepted)
            .map(|s| s.score_milli)
            .min()
            .unwrap_or(1000);
        let min_margin = self
            .steps
            .iter()
            .skip(1)
            .filter(|s| s.accepted)
            .map(|s| s.margin_milli)
            .min()
            .unwrap_or(1000);
        let mut m = vec![
            format!(
                "máscara feather {} milli-px sigue tracking NCC subpíxel: {}/{} frames aceptados, score mínimo {min_score}/1000, margen mínimo {min_margin}/1000",
                self.feather_milli_px,
                self.accepted_count(),
                self.steps.len()
            ),
            format!(
                "semilla ({},{}) ppm sobre fuente {}x{}, radio de parche {} px, búsqueda {} px",
                self.seed_ppm[0],
                self.seed_ppm[1],
                self.source_size[0],
                self.source_size[1],
                self.params.radius,
                self.params.search
            ),
        ];
        if lost.is_empty() {
            m.push("sin frames perdidos: la máscara se compone en todos los frames".into());
        } else {
            let shown: Vec<String> = lost.iter().take(24).map(u64::to_string).collect();
            m.push(format!(
                "abstención declarada en {} frame(s) perdido(s) [{}]: la capa no se compone ahí, sin posición inventada",
                lost.len(),
                shown.join(", ")
            ));
        }
        m
    }

    /// Genera la trayectoria desde la semilla aprobada sobre frames en
    /// escala de grises. Se abstiene (error explícito) si menos de la
    /// mitad de los frames alcanza la confianza aprobada.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        frames: &[Vec<u8>],
        w: usize,
        h: usize,
        seed_px: [f64; 2],
        polygon_offsets_ppm: Vec<[i32; 2]>,
        feather_milli_px: u32,
        expand_milli_px: i32,
        opacity: u16,
        invert: bool,
        params: TrackParams,
        evidence_sha256: String,
    ) -> Result<Self> {
        if frames.len() > MAX_STEPS || w == 0 || h == 0 {
            return Err("trayectoria fuera de presupuesto".into());
        }
        let seed_ppm = [
            (seed_px[0] / w as f64 * 1e6).round(),
            (seed_px[1] / h as f64 * 1e6).round(),
        ];
        if seed_ppm.iter().any(|v| !(0.0..=1e6).contains(v)) {
            return Err("semilla fuera del frame fuente".into());
        }
        let steps = track_sequence(frames, w, h, seed_px, &params)?;
        let accepted = steps.iter().filter(|s| s.accepted).count();
        if accepted * 2 < steps.len() {
            return Err(format!(
                "abstención de tracking: solo {accepted}/{} frames con confianza (score>={}/1000, margen>={}/1000); revisa la semilla",
                steps.len(),
                params.min_score,
                params.min_margin
            )
            .into());
        }
        let mask = Self {
            seed_ppm: seed_ppm.map(|v| v as u32),
            source_size: [w as u32, h as u32],
            polygon_offsets_ppm,
            feather_milli_px,
            expand_milli_px,
            opacity,
            invert,
            params,
            evidence_sha256,
            steps: steps
                .iter()
                .map(|s| TrackedStep {
                    frame: s.frame as u64,
                    center_ppm: [
                        (s.x / w as f64 * 1e6).round() as i32,
                        (s.y / h as f64 * 1e6).round() as i32,
                    ],
                    score_milli: (s.score * 1000.).round() as i32,
                    margin_milli: (s.margin * 1000.).round() as i32,
                    accepted: s.accepted,
                })
                .collect(),
        };
        // La semilla aprobada es el centro exacto del frame 0.
        let mut mask = mask;
        mask.steps[0].center_ppm = mask.seed_ppm.map(|v| v as i32);
        if !mask.valid() {
            return Err("máscara trackeada fuera de cotas".into());
        }
        Ok(mask)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Textura suave determinista (ruido de valor, rejilla 4 px): la
    /// misma familia sintética que las pruebas de tracking subpíxel.
    fn texture(x: f64, y: f64) -> u8 {
        let hash = |i: i64, j: i64| -> f64 {
            let mut n = (i as u32).wrapping_mul(0x9e3779b9) ^ (j as u32).wrapping_mul(0x85ebca6b);
            n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
            n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
            ((n ^ (n >> 16)) % 251) as f64
        };
        let (gx, gy) = (x / 4., y / 4.);
        let (i, j) = (gx.floor() as i64, gy.floor() as i64);
        let (fx, fy) = (gx - i as f64, gy - j as f64);
        let top = hash(i, j) * (1. - fx) + hash(i + 1, j) * fx;
        let bottom = hash(i, j + 1) * (1. - fx) + hash(i + 1, j + 1) * fx;
        (top * (1. - fy) + bottom * fy).round() as u8
    }

    fn frame_at(w: usize, h: usize, ox: f64, oy: f64) -> Vec<u8> {
        (0..w * h)
            .map(|i| texture((i % w) as f64 + ox, (i / w) as f64 + oy))
            .collect()
    }

    /// Objeto conocido: centro (40,55) + (1.37,-0.62)·f, 24 frames
    /// 128x96, oclusión plana en frames 10 y 11.
    fn synthetic() -> (Vec<Vec<u8>>, usize, usize) {
        let (w, h, n) = (128, 96, 24);
        let mut frames: Vec<Vec<u8>> = (0..n)
            .map(|i| frame_at(w, h, 50. - 1.37 * i as f64, 50. + 0.62 * i as f64))
            .collect();
        for f in [10usize, 11] {
            let cx = 40. + 1.37 * f as f64;
            let cy = 55. - 0.62 * f as f64;
            for y in (cy as usize - 14)..(cy as usize + 14) {
                for x in (cx as usize - 14)..(cx as usize + 14) {
                    frames[f][y * w + x] = 128;
                }
            }
        }
        (frames, w, h)
    }

    fn build_synthetic() -> TrackedMask {
        let (frames, w, h) = synthetic();
        // Rectángulo de ±12x±9 px alrededor del centro, en ppm.
        let (dx, dy) = (12. / w as f64 * 1e6, 9. / h as f64 * 1e6);
        let offsets = vec![
            [-(dx as i32), -(dy as i32)],
            [dx as i32, -(dy as i32)],
            [dx as i32, dy as i32],
            [-(dx as i32), dy as i32],
        ];
        TrackedMask::build(
            &frames,
            w,
            h,
            [40., 55.],
            offsets,
            3000,
            0,
            1000,
            false,
            TrackParams::default(),
            "a".repeat(64),
        )
        .unwrap()
    }

    #[test]
    fn mascara_sigue_objeto_error_medido_y_perdidos_declarados() {
        let m = build_synthetic();
        assert!(m.valid());
        let lost = m.lost_frames();
        eprintln!(
            "TRACKED-MASK steps={} accepted={} lost={lost:?}",
            m.steps.len(),
            m.accepted_count()
        );
        assert_eq!(lost, vec![10, 11], "oclusión declarada, no inventada");
        // Error de centro de máscara (centroide del alpha) contra verdad.
        let (w, h) = (128, 96);
        let (mut sum_sq, mut max_err, mut counted) = (0f64, 0f64, 0usize);
        for f in 0..24u64 {
            let truth = [40. + 1.37 * f as f64, 55. - 0.62 * f as f64];
            match m.rasterize(f, w, h).unwrap() {
                None => assert!(lost.contains(&f), "abstención solo en perdidos"),
                Some(alpha) => {
                    let (mut sw, mut sx, mut sy) = (0f64, 0f64, 0f64);
                    for (i, a) in alpha.iter().enumerate() {
                        sw += *a as f64;
                        sx += *a as f64 * (i % w) as f64;
                        sy += *a as f64 * (i / w) as f64;
                    }
                    // Centroide en coordenadas de centro de píxel.
                    let centroid = [sx / sw + 0.5, sy / sw + 0.5];
                    let err = (centroid[0] - truth[0]).hypot(centroid[1] - truth[1]);
                    sum_sq += err * err;
                    max_err = max_err.max(err);
                    counted += 1;
                    let center = m.center_px(f, [w, h]).unwrap();
                    assert!(
                        (center[0] - truth[0]).hypot(center[1] - truth[1]) < 0.6,
                        "frame {f} centro {center:?} verdad {truth:?}"
                    );
                }
            }
        }
        let rms = (sum_sq / counted as f64).sqrt();
        eprintln!(
            "TRACKED-MASK centroid err_rms={rms:.3}px err_max={max_err:.3}px frames={counted}"
        );
        assert!(rms < 0.35 && max_err < 0.6, "rms {rms} max {max_err}");
        // Abstención en render: sin cobertura en perdidos, con ella fuera.
        assert_eq!(m.coverage(10, [0.4, 0.5], [w, h]), None);
        assert!(m.coverage(9, [0.4, 0.5], [w, h]).is_some());
        assert_eq!(m.center_px(11, [w, h]), None);
        // Motivos con los perdidos nombrados.
        let motivos = m.motivos();
        assert!(motivos.iter().any(|s| s.contains("10, 11")), "{motivos:?}");
        // Serializable exacto (payload del journal).
        let json = serde_json::to_string(&m).unwrap();
        let back: TrackedMask = serde_json::from_str(&json).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn compositor_se_abstiene_en_frame_perdido() {
        use crate::compositor::{Canvas, Image, Layer, bt709_table};
        let step = |frame, accepted| TrackedStep {
            frame,
            center_ppm: [750_000, 500_000],
            score_milli: if accepted { 990 } else { 0 },
            margin_milli: if accepted { 500 } else { 0 },
            accepted,
        };
        let m = TrackedMask {
            seed_ppm: [750_000, 500_000],
            source_size: [4, 2],
            polygon_offsets_ppm: vec![
                [-250_000, -500_000],
                [250_000, -500_000],
                [250_000, 500_000],
                [-250_000, 500_000],
            ],
            feather_milli_px: 0,
            expand_milli_px: 0,
            opacity: 1000,
            invert: false,
            params: TrackParams::default(),
            evidence_sha256: "c".repeat(64),
            steps: vec![step(0, true), step(1, false)],
        };
        assert!(m.valid());
        let table = bt709_table();
        let raw: Vec<u8> = (0..8).flat_map(|_| [255u8, 0, 0, 255]).collect();
        let img = || Image {
            raw: &raw,
            width: 4,
            height: 2,
            transfer: &table,
        };
        let layer = Layer {
            tracked_mask: Some(m),
            ..Default::default()
        };
        let mut ok = Canvas::new(4, 2).unwrap();
        ok.layer(img(), &layer, 0);
        assert!(ok.linear_pixels()[0].rgb[0] < 0.05, "mitad izquierda fuera");
        assert!(ok.linear_pixels()[3].rgb[0] > 0.9, "objeto dentro");
        let mut lost = Canvas::new(4, 2).unwrap();
        lost.layer(img(), &layer, 1);
        assert!(
            lost.linear_pixels().iter().all(|p| p.rgb == [0.; 3]),
            "frame perdido: la capa no se compone, sin posición vieja"
        );
    }

    #[test]
    fn abstencion_total_y_centro_inventado_rechazados() {
        // Frames planos: ninguna confianza, build se abstiene entero.
        let flat = vec![vec![0u8; 96 * 72]; 8];
        let err = TrackedMask::build(
            &flat,
            96,
            72,
            [48., 36.],
            vec![[-100_000, -100_000], [100_000, -100_000], [0, 100_000]],
            2000,
            0,
            1000,
            false,
            TrackParams::default(),
            "b".repeat(64),
        )
        .unwrap_err();
        assert!(err.to_string().contains("abstención"), "{err}");
        // Un centro perdido que no repite el último aceptado es inventado.
        let mut m = build_synthetic();
        m.steps[10].center_ppm[0] += 5000;
        assert!(!m.valid());
        // Un aceptado bajo umbral tampoco valida.
        let mut m = build_synthetic();
        m.steps[5].score_milli = 100;
        assert!(!m.valid());
        // Hueco en la trayectoria: no valida.
        let mut m = build_synthetic();
        m.steps.remove(3);
        assert!(!m.valid());
    }
}
