//! Métrica de similitud estadística/estructural entre un perfil de
//! referencia y un candidato (material propio antes/después de aplicar).
//!
//! Distancias de distribuciones, no de contenido:
//! - duraciones de plano: Wasserstein-1 (segundos) + Kolmogorov-Smirnov;
//! - paleta: transporte voraz ponderado con ΔE76 (Lab);
//! - audio: diferencia de LUFS integrado y de rango (LRA).
//!
//! El score 0..=1 es exp(-distancia ponderada); los componentes se
//! reportan siempre por separado para que el número no oculte nada.

use serde::{Deserialize, Serialize};

use crate::analyze::AudioStats;
use crate::profile::StyleProfile;
use crate::signal::PaletteEntry;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SimilarityReport {
    /// Wasserstein-1 entre distribuciones de duración, segundos.
    pub duration_wasserstein_s: f64,
    /// Estadístico KS entre distribuciones de duración, 0..=1.
    pub duration_ks: f64,
    /// Distancia de paleta ponderada, ΔE76 medio.
    pub palette_delta_e: f64,
    pub lufs_diff: Option<f64>,
    pub lra_diff: Option<f64>,
    /// 1 = distribuciones idénticas; decae exponencialmente con la distancia.
    pub score: f64,
}

/// Candidato a comparar: lo medible de un montaje (propio o propuesto).
#[derive(Debug, Clone, PartialEq)]
pub struct CandidateStats {
    pub shot_durations_s: Vec<f64>,
    pub palette: Vec<PaletteEntry>,
    pub audio: AudioStats,
}

fn cdf_at(sorted: &[f64], x: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let n = sorted.partition_point(|&v| v <= x);
    n as f64 / sorted.len() as f64
}

/// Wasserstein-1 empírico: integral de |F_a - F_b| dx.
pub fn wasserstein1(a: &[f64], b: &[f64]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return f64::INFINITY;
    }
    let mut sa = a.to_vec();
    let mut sb = b.to_vec();
    sa.sort_by(|x, y| x.partial_cmp(y).unwrap());
    sb.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let mut points: Vec<f64> = sa.iter().chain(sb.iter()).copied().collect();
    points.sort_by(|x, y| x.partial_cmp(y).unwrap());
    points.dedup();
    let mut total = 0.0;
    for w in points.windows(2) {
        let (x0, x1) = (w[0], w[1]);
        total += (cdf_at(&sa, x0) - cdf_at(&sb, x0)).abs() * (x1 - x0);
    }
    total
}

pub fn ks_statistic(a: &[f64], b: &[f64]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 1.0;
    }
    let mut sa = a.to_vec();
    let mut sb = b.to_vec();
    sa.sort_by(|x, y| x.partial_cmp(y).unwrap());
    sb.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let mut points: Vec<f64> = sa.iter().chain(sb.iter()).copied().collect();
    points.sort_by(|x, y| x.partial_cmp(y).unwrap());
    points
        .iter()
        .map(|&x| (cdf_at(&sa, x) - cdf_at(&sb, x)).abs())
        .fold(0.0, f64::max)
}

/// Transporte voraz entre paletas ponderadas: empareja repetidamente el par
/// más cercano (ΔE) moviendo el peso menor. Determinista (desempate por
/// índice). Peso sobrante penaliza con ΔE=60 (color sin correspondencia).
pub fn palette_distance(a: &[PaletteEntry], b: &[PaletteEntry]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 60.0;
    }
    let norm = |p: &[PaletteEntry]| -> Vec<f64> {
        let sum: f64 = p.iter().map(|e| e.weight.max(0.0)).sum();
        if sum <= 0.0 {
            vec![1.0 / p.len() as f64; p.len()]
        } else {
            p.iter().map(|e| e.weight.max(0.0) / sum).collect()
        }
    };
    let mut wa = norm(a);
    let mut wb = norm(b);
    let mut cost = 0.0;
    loop {
        let mut best: Option<(f64, usize, usize)> = None;
        for i in 0..a.len() {
            if wa[i] <= 1e-12 {
                continue;
            }
            for j in 0..b.len() {
                if wb[j] <= 1e-12 {
                    continue;
                }
                let d = a[i].color.delta_e(b[j].color);
                if best.is_none_or(|(bd, _, _)| d < bd) {
                    best = Some((d, i, j));
                }
            }
        }
        let Some((d, i, j)) = best else { break };
        let moved = wa[i].min(wb[j]);
        cost += moved * d;
        wa[i] -= moved;
        wb[j] -= moved;
    }
    let leftover: f64 = wa.iter().chain(wb.iter()).sum();
    cost + leftover * 60.0
}

pub fn compare(profile: &StyleProfile, candidate: &CandidateStats) -> SimilarityReport {
    let w1 = wasserstein1(
        &profile.shot_durations.sorted_s,
        &candidate.shot_durations_s,
    );
    let ks = ks_statistic(
        &profile.shot_durations.sorted_s,
        &candidate.shot_durations_s,
    );
    let palette_de = palette_distance(&profile.color.palette, &candidate.palette);
    let lufs_diff = match (profile.audio.integrated_lufs, candidate.audio.integrated_lufs) {
        (Some(a), Some(b)) => Some((a - b).abs()),
        _ => None,
    };
    let lra_diff = match (
        profile.audio.loudness_range_lu,
        candidate.audio.loudness_range_lu,
    ) {
        (Some(a), Some(b)) => Some((a - b).abs()),
        _ => None,
    };
    // Pesos documentados: duración relativa a la media de referencia,
    // paleta /25 ΔE, loudness /6 LU, KS directo. Sin audio medible, ese
    // término no penaliza (se reporta None, no se inventa).
    let mean_ref = profile.shot_durations.mean_s.max(0.1);
    let mut distance = (w1 / mean_ref) + 0.5 * ks + palette_de / 25.0;
    if let Some(d) = lufs_diff {
        distance += d / 6.0;
    }
    if let Some(d) = lra_diff {
        distance += d / 12.0;
    }
    SimilarityReport {
        duration_wasserstein_s: w1,
        duration_ks: ks,
        palette_delta_e: palette_de,
        lufs_diff,
        lra_diff,
        score: (-distance).exp(),
    }
}
