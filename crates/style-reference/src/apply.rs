//! Aplicador: propuesta revisable de montaje (geodésica editorial).
//!
//! Dado el perfil de referencia y el material propio (clips/planos ya
//! analizados), busca por programación dinámica el camino de coste mínimo
//! que asigna clips propios —en su orden, sin reordenar semántica que no
//! conocemos— a los huecos rítmicos del perfil. Cada corte propuesto lleva
//! su coste desglosado y su motivo en lenguaje claro.
//!
//! La propuesta es dato puro: nada se aplica hasta aprobarla por digest
//! (mismo patrón que EXP-P2: aprobar = firmar el hash exacto de lo
//! revisado). Reversible por construcción: conserva el montaje original
//! y `revert()` lo devuelve intacto. Color: LUT 3D extraída por igualación
//! de media/desviación por canal hacia la paleta. Audio: ganancia hacia el
//! LUFS de referencia con techo de pico y sugerencia de dinámica.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::analyze::{AudioStats, ReferenceAnalysis, TransitionKind};
use crate::profile::StyleProfile;
use crate::signal::{PaletteEntry, Rgb};

/// Clip/plano del material propio, ya medido por el analizador.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceClip {
    pub id: String,
    pub duration_s: f64,
    pub mean_color: Rgb,
    pub palette: Vec<PaletteEntry>,
    /// Energía de audio media del clip 0..=1 si se conoce.
    pub energy: Option<f64>,
}

impl SourceClip {
    /// Los planos del material propio como clips asignables.
    pub fn from_analysis(a: &ReferenceAnalysis, prefix: &str) -> Vec<Self> {
        a.shots
            .iter()
            .enumerate()
            .map(|(i, s)| SourceClip {
                id: format!("{prefix}-{}", i + 1),
                duration_s: s.duration_s,
                mean_color: s.mean_color,
                palette: s.palette.clone(),
                energy: None,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ApplyConfig {
    /// Duración objetivo total; None = suma del material propio.
    pub target_duration_s: Option<f64>,
    pub duration_weight: f64,
    pub color_weight: f64,
    /// Coste de descartar un clip propio (no usarlo).
    pub skip_penalty: f64,
    pub lut_size: usize,
    pub lut_intensity: f64,
}

impl Default for ApplyConfig {
    fn default() -> Self {
        Self {
            target_duration_s: None,
            duration_weight: 1.0,
            color_weight: 0.6,
            skip_penalty: 0.35,
            lut_size: 17,
            lut_intensity: 0.85,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CostBreakdown {
    pub duration: f64,
    pub color: f64,
    pub total: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProposedSegment {
    pub clip_id: String,
    pub source_in_s: f64,
    pub source_out_s: f64,
    pub timeline_start_s: f64,
    pub transition_in: TransitionKind,
    pub transition_duration_s: f64,
    pub cost: CostBreakdown,
    /// Motivo legible: por qué este corte, con números.
    pub reason: String,
}

/// LUT 3D (orden .cube: rojo varía más rápido).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lut3d {
    pub size: usize,
    pub entries: Vec<[f32; 3]>,
}

impl Lut3d {
    /// Igualación afín por canal: lleva media/desviación de la fuente a las
    /// del objetivo (la paleta del perfil resume el objetivo). Ganancia
    /// limitada a [0.5, 2] para no destrozar el material.
    pub fn from_stats(
        size: usize,
        source_mean: Rgb,
        source_std: f64,
        target_mean: Rgb,
        target_std: f64,
    ) -> Self {
        let gain = if source_std > 1e-6 {
            (target_std / source_std).clamp(0.5, 2.0)
        } else {
            1.0
        };
        let map = |x: f64, s: f64, t: f64| (t + (x - s) * gain).clamp(0.0, 1.0) as f32;
        let mut entries = Vec::with_capacity(size * size * size);
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    let d = (size - 1) as f64;
                    entries.push([
                        map(r as f64 / d, source_mean.r, target_mean.r),
                        map(g as f64 / d, source_mean.g, target_mean.g),
                        map(b as f64 / d, source_mean.b, target_mean.b),
                    ]);
                }
            }
        }
        Self { size, entries }
    }

    pub fn apply(&self, c: Rgb, intensity: f64) -> Rgb {
        let n = self.size;
        if n < 2 || self.entries.len() != n * n * n {
            return c;
        }
        let idx = |x: f64| {
            let p = x.clamp(0.0, 1.0) * (n - 1) as f64;
            let lo = (p.floor() as usize).min(n - 2);
            (lo, p - lo as f64)
        };
        let (r0, fr) = idx(c.r);
        let (g0, fg) = idx(c.g);
        let (b0, fb) = idx(c.b);
        let at = |r: usize, g: usize, b: usize| self.entries[(b * n + g) * n + r];
        let mut out = [0.0f64; 3];
        for (dr, wr) in [(0, 1.0 - fr), (1, fr)] {
            for (dg, wg) in [(0, 1.0 - fg), (1, fg)] {
                for (db, wb) in [(0, 1.0 - fb), (1, fb)] {
                    let e = at(r0 + dr, g0 + dg, b0 + db);
                    let w = wr * wg * wb;
                    for ch in 0..3 {
                        out[ch] += w * e[ch] as f64;
                    }
                }
            }
        }
        let mapped = Rgb::new(out[0], out[1], out[2]);
        let t = intensity.clamp(0.0, 1.0);
        Rgb::new(
            c.r + (mapped.r - c.r) * t,
            c.g + (mapped.g - c.g) * t,
            c.b + (mapped.b - c.b) * t,
        )
        .clamp01()
    }

    /// Texto .cube intercambiable con el resto de EdiT / herramientas.
    pub fn to_cube(&self, title: &str) -> String {
        let mut s = format!("TITLE \"{title}\"\nLUT_3D_SIZE {}\n", self.size);
        for e in &self.entries {
            s.push_str(&format!("{:.6} {:.6} {:.6}\n", e[0], e[1], e[2]));
        }
        s
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorInstruction {
    pub lut: Lut3d,
    pub intensity: f64,
    pub source_mean: Rgb,
    pub target_mean: Rgb,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioInstruction {
    pub gain_db: f64,
    pub limiter_ceiling_dbfs: f64,
    /// Ratio de compresión sugerido si la dinámica propia excede la de
    /// referencia; 1.0 = sin compresión.
    pub compression_ratio: f64,
    /// Umbral del compresor en dBFS, derivado y declarado:
    /// LUFS integrado propio + LRA objetivo/2 (la compresión actúa
    /// sobre la mitad superior del rango dinámico objetivo).
    /// `None` en propuestas anteriores a este campo: sin umbral
    /// declarado la aplicación se abstiene, como antes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compression_threshold_dbfs: Option<f64>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    pub profile_name: String,
    pub profile_digest: String,
    pub target_duration_s: f64,
    pub segments: Vec<ProposedSegment>,
    pub skipped_clip_ids: Vec<String>,
    pub color: ColorInstruction,
    pub audio: AudioInstruction,
    pub total_cost: f64,
    /// Montaje original intacto: revertir es devolver esto.
    pub original_clip_ids: Vec<String>,
    /// SHA-256 del resto de la propuesta; aprobar = firmar este digest.
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ApplyError {
    EmptyMaterial,
    DigestMismatch { expected: String, got: String },
}

impl std::fmt::Display for ApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyMaterial => write!(f, "material propio vacío"),
            Self::DigestMismatch { expected, got } => {
                write!(f, "digest no coincide: propuesta {expected}, aprobado {got}")
            }
        }
    }
}
impl std::error::Error for ApplyError {}

/// Huecos rítmicos: la secuencia de duraciones del perfil, escalada y
/// repetida cíclicamente hasta cubrir la duración objetivo.
fn rhythm_slots(profile: &StyleProfile, target_s: f64) -> Vec<f64> {
    let seq = &profile.shot_duration_sequence_s;
    if seq.is_empty() || target_s <= 0.0 {
        return Vec::new();
    }
    let seq_total: f64 = seq.iter().sum();
    // Escala para que un ciclo no sea desproporcionado frente al objetivo.
    let scale = if seq_total > target_s {
        target_s / seq_total
    } else {
        1.0
    };
    let mut slots = Vec::new();
    let mut acc = 0.0;
    let mut i = 0;
    while acc < target_s {
        let mut d = seq[i % seq.len()] * scale;
        if acc + d > target_s {
            d = target_s - acc;
        }
        if d > 0.04 {
            slots.push(d);
            acc += d;
        }
        i += 1;
        if i > 100_000 {
            break;
        }
    }
    slots
}

/// Transición para el corte k según la mezcla del perfil, determinista:
/// reparte disolvencias/fundidos uniformemente según su fracción.
fn transition_for(profile: &StyleProfile, k: usize, total: usize) -> (TransitionKind, f64) {
    if k == 0 || total <= 1 {
        return (TransitionKind::Cut, 0.0);
    }
    let gradual = profile.transitions.dissolve_fraction + profile.transitions.fade_fraction;
    if gradual <= 0.0 {
        return (TransitionKind::Cut, 0.0);
    }
    // ¿Toca gradual en esta posición? Comparación de acumulados (Bresenham).
    let before = ((k - 1) as f64 * gradual).floor();
    let now = (k as f64 * gradual).floor();
    if now <= before {
        return (TransitionKind::Cut, 0.0);
    }
    let fade_share = if gradual > 0.0 {
        profile.transitions.fade_fraction / gradual
    } else {
        0.0
    };
    let kind = if ((k as f64 * fade_share).fract()) < fade_share && fade_share > 0.5 {
        TransitionKind::Fade
    } else if profile.transitions.dissolve_fraction >= profile.transitions.fade_fraction {
        TransitionKind::Dissolve
    } else {
        TransitionKind::Fade
    };
    (kind, profile.transitions.mean_gradual_duration_s.max(0.1))
}

pub fn propose(
    profile: &StyleProfile,
    clips: &[SourceClip],
    source_audio: &AudioStats,
    source_mean: Rgb,
    source_luma_std: f64,
    cfg: &ApplyConfig,
) -> Result<Proposal, ApplyError> {
    if clips.is_empty() {
        return Err(ApplyError::EmptyMaterial);
    }
    let material_total: f64 = clips.iter().map(|c| c.duration_s).sum();
    let target = cfg.target_duration_s.unwrap_or(material_total).max(0.1);
    let slots = rhythm_slots(profile, target);
    let (ns, nc) = (slots.len(), clips.len());

    // Coste de asignar clip j al hueco i (recortando si sobra; si falta,
    // se usa entero y el hueco queda corto: coste por desajuste log).
    let assign_cost = |i: usize, j: usize| -> CostBreakdown {
        let used = clips[j].duration_s.min(slots[i]);
        let duration = cfg.duration_weight * (used / slots[i]).ln().abs();
        let color = cfg.color_weight
            * crate::similarity::palette_distance(&profile.color.palette, &clips[j].palette)
            / 50.0;
        CostBreakdown {
            duration,
            color,
            total: duration + color,
        }
    };

    // DP geodésica: dp[i][j] = coste mínimo cubriendo i huecos con j clips.
    let inf = f64::INFINITY;
    let mut dp = vec![vec![inf; nc + 1]; ns + 1];
    let mut choice = vec![vec![0u8; nc + 1]; ns + 1]; // 1=asignar, 2=saltar clip
    dp[0][0] = 0.0;
    for j in 1..=nc {
        dp[0][j] = dp[0][j - 1] + cfg.skip_penalty;
        choice[0][j] = 2;
    }
    for i in 1..=ns {
        for j in 1..=nc {
            let take = dp[i - 1][j - 1] + assign_cost(i - 1, j - 1).total;
            let skip = dp[i][j - 1] + cfg.skip_penalty;
            if take <= skip {
                dp[i][j] = take;
                choice[i][j] = 1;
            } else {
                dp[i][j] = skip;
                choice[i][j] = 2;
            }
        }
    }
    // Si hay más huecos que clips, los últimos huecos quedan sin cubrir:
    // se retrocede desde el mayor i alcanzable.
    let mut i = ns;
    while i > 0 && dp[i][nc].is_infinite() {
        i -= 1;
    }
    let total_cost = dp[i][nc];
    let mut pairs: Vec<(usize, usize)> = Vec::new(); // (hueco, clip)
    let mut skipped: Vec<String> = Vec::new();
    let (mut ci, mut cj) = (i, nc);
    while cj > 0 {
        if ci > 0 && choice[ci][cj] == 1 {
            pairs.push((ci - 1, cj - 1));
            ci -= 1;
            cj -= 1;
        } else {
            skipped.push(clips[cj - 1].id.clone());
            cj -= 1;
        }
    }
    pairs.reverse();
    skipped.reverse();

    let mut segments = Vec::new();
    let mut timeline = 0.0;
    for (k, &(slot, clip_idx)) in pairs.iter().enumerate() {
        let clip = &clips[clip_idx];
        let used = clip.duration_s.min(slots[slot]);
        let cost = assign_cost(slot, clip_idx);
        let (transition, transition_dur) = transition_for(profile, k, pairs.len());
        let reason = format!(
            "hueco rítmico de {:.2} s (plano {} de la referencia); clip {} aporta {:.2} s{}; coste duración {:.3}, color {:.3}",
            slots[slot],
            slot + 1,
            clip.id,
            used,
            if clip.duration_s > slots[slot] {
                " recortado"
            } else if clip.duration_s < slots[slot] {
                " entero, hueco corto"
            } else {
                ""
            },
            cost.duration,
            cost.color,
        );
        // Ventana centrada en el clip: deja handles de cabeza y cola
        // para las transiciones graduales del propio plan (con
        // source_in=0 el puente centrado nunca tenía cabeza).
        let source_in = ((clip.duration_s - used) / 2.0).max(0.0);
        segments.push(ProposedSegment {
            clip_id: clip.id.clone(),
            source_in_s: source_in,
            source_out_s: source_in + used,
            timeline_start_s: timeline,
            transition_in: transition,
            transition_duration_s: transition_dur,
            cost,
            reason,
        });
        timeline += used;
    }

    let lut = Lut3d::from_stats(
        cfg.lut_size.max(2),
        source_mean,
        source_luma_std,
        profile.color.mean_color,
        profile.color.luma_std,
    );
    let color = ColorInstruction {
        lut,
        intensity: cfg.lut_intensity.clamp(0.0, 1.0),
        source_mean,
        target_mean: profile.color.mean_color,
        reason: format!(
            "LUT hacia la paleta de «{}»: media ({:.2},{:.2},{:.2}) -> ({:.2},{:.2},{:.2}), intensidad {:.2}",
            profile.name,
            source_mean.r, source_mean.g, source_mean.b,
            profile.color.mean_color.r, profile.color.mean_color.g, profile.color.mean_color.b,
            cfg.lut_intensity,
        ),
    };

    let audio = audio_instruction(profile, source_audio);

    let mut proposal = Proposal {
        profile_name: profile.name.clone(),
        profile_digest: profile.digest(),
        target_duration_s: target,
        segments,
        skipped_clip_ids: skipped,
        color,
        audio,
        total_cost,
        original_clip_ids: clips.iter().map(|c| c.id.clone()).collect(),
        digest: String::new(),
    };
    proposal.digest = proposal.compute_digest();
    Ok(proposal)
}

fn audio_instruction(profile: &StyleProfile, source: &AudioStats) -> AudioInstruction {
    let ceiling = -1.0;
    let (gain_db, reason) = match (profile.audio.integrated_lufs, source.integrated_lufs) {
        (Some(target), Some(src)) => {
            let mut gain = (target - src).clamp(-24.0, 24.0);
            if let Some(peak) = source.sample_peak_dbfs {
                // No empujar el pico sobre el techo: el limitador es red de
                // seguridad, no la herramienta principal.
                gain = gain.min(ceiling - peak);
            }
            (
                gain,
                format!(
                    "loudness {src:.1} LUFS -> objetivo {target:.1} LUFS: ganancia {gain:+.1} dB, techo {ceiling:.1} dBFS"
                ),
            )
        }
        _ => (
            0.0,
            "sin loudness medible en referencia o material: ganancia 0 dB".to_string(),
        ),
    };
    let compression_ratio = match (
        profile.audio.loudness_range_lu,
        source.loudness_range_lu,
    ) {
        (Some(target), Some(src)) if src > target + 1.0 && target > 0.5 => {
            (src / target).clamp(1.0, 4.0)
        }
        _ => 1.0,
    };
    let compression_threshold_dbfs = if compression_ratio > 1.0 {
        match (source.integrated_lufs, profile.audio.loudness_range_lu) {
            (Some(lufs), Some(lra)) => Some((lufs + lra / 2.0).clamp(-36.0, -6.0)),
            _ => None,
        }
    } else {
        None
    };
    let reason = match compression_threshold_dbfs {
        Some(t) => format!(
            "{reason}; compresión {compression_ratio:.2}:1 con umbral {t:.1} dBFS (LUFS propio + LRA objetivo/2)"
        ),
        None => reason,
    };
    AudioInstruction {
        gain_db,
        limiter_ceiling_dbfs: ceiling,
        compression_ratio,
        compression_threshold_dbfs,
        reason,
    }
}

impl Proposal {
    fn compute_digest(&self) -> String {
        let mut clone = self.clone();
        clone.digest = String::new();
        let canonical = serde_json::to_string(&clone).unwrap_or_default();
        Sha256::digest(canonical.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// Aprobar firmando el digest exacto de lo revisado (patrón EXP-P2).
    /// Si la propuesta cambió tras revisarla, el digest no coincide y no
    /// se aprueba nada.
    pub fn approve(self, approved_digest: &str) -> Result<ApprovedProposal, ApplyError> {
        if approved_digest != self.digest || self.compute_digest() != self.digest {
            return Err(ApplyError::DigestMismatch {
                expected: self.digest.clone(),
                got: approved_digest.to_string(),
            });
        }
        Ok(ApprovedProposal { proposal: self })
    }

    /// Revertir: el montaje original, intacto. La propuesta nunca tocó el
    /// material; esto lo hace explícito para la interfaz/journal.
    pub fn revert(&self) -> Vec<String> {
        self.original_clip_ids.clone()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApprovedProposal {
    pub proposal: Proposal,
}

impl ApprovedProposal {
    pub fn revert(&self) -> Vec<String> {
        self.proposal.revert()
    }
}
