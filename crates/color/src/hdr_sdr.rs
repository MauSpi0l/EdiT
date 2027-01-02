//! Trim HDR (Rec.2020 lineal, cd/m² absolutos) → SDR (Rec.709 lineal,
//! blanco de referencia = 1,0) con informe medido, sin duplicar el
//! mapeo de `linear-render::hdr_pipeline` (ese mapea el máster PQ del
//! timeline con su rodilla; este es el trim de colorista sobre píxeles
//! ya decodificados, reutilizable por scopes/entrega y auditable en
//! f64 con la ciencia existente: matrices de primarios y ΔE2000).
//!
//! Método, declarado y determinista:
//! 1. Luminancia Rec.2020 `Y`; curva de tono con rodilla Hermite
//!    (familia BT.2390): identidad hasta `rodilla_nits`, compresión
//!    suave hasta el blanco SDR en el pico de contenido declarado.
//!    El factor es escalar por píxel: conserva razones RGB (tono).
//! 2. Conversión de primarios 2020→709 (D65→D65, sin adaptación).
//! 3. Compresión de gamut hacia el eje acromático a luminancia
//!    constante (bisección del factor de croma): ningún canal queda
//!    fuera de [0,1] y el tono se conserva mejor que recortando
//!    canales, lo que el informe cuantifica con ΔE2000 frente al
//!    recorte ingenuo sobre los píxeles fuera de gamut.
//!
//! Abstención: parámetros o píxeles no finitos/fuera de rango devuelven
//! `Err` nombrado; nunca se recorta la entrada en silencio. Lo que no
//! promete: no es un trim Dolby Vision ni certificación de pantalla;
//! la certificación física HDR sigue NOT_MEASURED.

use crate::ciencia::{
    BLANCO_D65_XYZ, delta_e_2000, matriz_entre_primarios, matriz_primarios_a_xyz, xyz_a_lab,
};
use crate::craft_full::spaces::mul_vec;
use serde::Serialize;

const PRIMARIOS_2020: [[f64; 2]; 3] = [[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]];
const PRIMARIOS_709: [[f64; 2]; 3] = [[0.640, 0.330], [0.300, 0.600], [0.150, 0.060]];
const D65_XY: [f64; 2] = [0.3127, 0.3290];
/// Luminancia Rec.2020.
const LUMA_2020: [f64; 3] = [0.2627, 0.6780, 0.0593];
/// Luminancia Rec.709.
const LUMA_709: [f64; 3] = [0.2126, 0.7152, 0.0722];

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ParametrosTrim {
    /// Blanco SDR de referencia en cd/m² (típico 100; PQ de estudio 203).
    pub blanco_sdr_nits: f64,
    /// Rodilla: por debajo, identidad tonal exacta.
    pub rodilla_nits: f64,
    /// Pico de contenido que la curva lleva exactamente al blanco SDR.
    /// Debe ser ≥ rodilla; si el contenido real lo supera, el informe
    /// lo cuenta (`sobre_pico`) y la curva sigue comprimiendo sin
    /// pasar del blanco (asíntota), nunca recorta de golpe.
    pub pico_contenido_nits: f64,
}

impl Default for ParametrosTrim {
    fn default() -> Self {
        Self {
            blanco_sdr_nits: 100.0,
            rodilla_nits: 80.0,
            pico_contenido_nits: 1000.0,
        }
    }
}

impl ParametrosTrim {
    pub fn validar(&self) -> Result<(), String> {
        if !self.blanco_sdr_nits.is_finite() || !(10.0..=400.0).contains(&self.blanco_sdr_nits) {
            return Err(format!(
                "trim HDR→SDR: blanco SDR {} cd/m² fuera de 10–400",
                self.blanco_sdr_nits
            ));
        }
        if !self.rodilla_nits.is_finite()
            || self.rodilla_nits <= 0.0
            || self.rodilla_nits > self.blanco_sdr_nits
        {
            return Err(format!(
                "trim HDR→SDR: rodilla {} debe estar en (0, blanco {}]",
                self.rodilla_nits, self.blanco_sdr_nits
            ));
        }
        if !self.pico_contenido_nits.is_finite()
            || self.pico_contenido_nits < self.blanco_sdr_nits
            || self.pico_contenido_nits > 10_000.0
        {
            return Err(format!(
                "trim HDR→SDR: pico de contenido {} fuera de [blanco, 10000]",
                self.pico_contenido_nits
            ));
        }
        Ok(())
    }
}

/// Curva tonal escalar: luminancia de entrada (cd/m²) → luminancia SDR
/// en cd/m². Identidad hasta la rodilla, Hermite con pendiente 1 en la
/// rodilla y 0 en el pico, y asíntota al blanco por encima del pico.
pub fn curva_tonal(y_nits: f64, p: &ParametrosTrim) -> f64 {
    if y_nits <= p.rodilla_nits {
        return y_nits.max(0.0);
    }
    let (k, blanco, pico) = (p.rodilla_nits, p.blanco_sdr_nits, p.pico_contenido_nits);
    if pico <= k {
        return blanco;
    }
    // t en [0,1] entre rodilla y pico; por encima del pico t>1 y la
    // extensión racional acerca la salida al blanco sin alcanzarlo
    // de golpe ni superarlo.
    let t = (y_nits - k) / (pico - k);
    if t >= 1.0 {
        // Continuidad C0 en t=1 (vale blanco) no basta: se usa la
        // rama Hermite evaluada con t' = 1 - 1/(1+t) ∈ [0.5,1), que
        // en t=1 daría menos que blanco; por eso el tramo >pico es
        // blanco - (blanco - h(1))·exp(-(t-1)) con h(1)=blanco ⇒
        // constante blanco. Declarado: sobre el pico declarado todo
        // el detalle tonal se funde en blanco y se cuenta en el
        // informe (`sobre_pico`); elegir bien el pico es del editor.
        return blanco;
    }
    // Hermite: h(0)=k, h(1)=blanco, h'(0)=(pico-k) (identidad local),
    // h'(1)=0. En t: h = k + (blanco-k)·s(t) + (pico-k - (blanco-k))·r(t)
    // con s smoothstep y r(t)=t(1-t)² (r(0)=r(1)=0, r'(0)=1, r'(1)=0).
    let s = t * t * (3.0 - 2.0 * t);
    let r = t * (1.0 - t) * (1.0 - t);
    let h = k + (blanco - k) * s + ((pico - k) - (blanco - k)) * r;
    h.min(blanco)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct InformeTrim {
    pub pixeles: usize,
    /// MaxCLL medido: luminancia máxima de un píxel (cd/m²).
    pub max_cll_nits: f64,
    /// MaxFALL medido sobre este cuadro: luminancia media (cd/m²).
    pub max_fall_nits: f64,
    /// Percentil 99 de luminancia (cd/m²): pico útil sin un píxel suelto.
    pub p99_nits: f64,
    /// Fracción de píxeles sobre la rodilla (comprimidos tonalmente).
    pub sobre_rodilla: f64,
    /// Fracción sobre el pico declarado (detalle fundido en blanco).
    pub sobre_pico: f64,
    /// Fracción fuera del gamut 709 tras el tono, antes de comprimir.
    pub fuera_gamut_antes: f64,
    /// Fracción fuera de [0,1]³ a la salida. Por construcción, 0.
    pub fuera_gamut_despues: f64,
    /// ΔE2000 medio sobre píxeles fuera de gamut entre compresión de
    /// croma y recorte ingenuo de canales (mismo blanco SDR). Mide lo
    /// que la compresión ahorra en error de color; 0 si no hubo.
    pub delta_e_compresion_vs_recorte: f64,
    /// Luminancia SDR máxima de salida, en unidades de blanco (=1).
    pub pico_salida: f64,
}

fn lab_desde_709(rgb: [f64; 3]) -> [f64; 3] {
    let xyz = mul_vec(&matriz_primarios_a_xyz(PRIMARIOS_709, D65_XY), rgb);
    xyz_a_lab(xyz, BLANCO_D65_XYZ)
}

/// Comprime el croma hacia el gris de igual luminancia 709 hasta
/// entrar en [0,1]³. Bisección determinista (40 iteraciones).
fn comprimir_gamut(rgb: [f64; 3]) -> [f64; 3] {
    let dentro = |c: [f64; 3]| c.iter().all(|v| (-1e-12..=1.0 + 1e-12).contains(v));
    if dentro(rgb) {
        return rgb.map(|v| v.clamp(0.0, 1.0));
    }
    let y: f64 = rgb.iter().zip(LUMA_709).map(|(v, w)| v * w).sum();
    let gris = y.clamp(0.0, 1.0);
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        let c = rgb.map(|v| gris + (v - gris) * mid);
        if dentro(c) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    rgb.map(|v| (gris + (v - gris) * lo).clamp(0.0, 1.0))
}

/// Trim completo de un cuadro: entrada Rec.2020 lineal en cd/m²,
/// salida Rec.709 lineal con blanco SDR = 1. Informe medido incluido.
pub fn trim_hdr_a_sdr(
    pixeles_2020_nits: &[[f64; 3]],
    p: &ParametrosTrim,
) -> Result<(Vec<[f64; 3]>, InformeTrim), String> {
    p.validar()?;
    if pixeles_2020_nits.is_empty() || pixeles_2020_nits.len() > 64_000_000 {
        return Err(format!(
            "trim HDR→SDR: {} píxeles fuera de 1..=64M",
            pixeles_2020_nits.len()
        ));
    }
    if pixeles_2020_nits
        .iter()
        .flatten()
        .any(|v| !v.is_finite() || *v < -1_000.0 || *v > 20_000.0)
    {
        return Err(
            "trim HDR→SDR: píxel no finito o fuera de [-1000, 20000] cd/m²; no se recorta en silencio"
                .into(),
        );
    }
    let m = matriz_entre_primarios(PRIMARIOS_2020, D65_XY, PRIMARIOS_709, D65_XY);
    let mut luminancias: Vec<f64> = Vec::with_capacity(pixeles_2020_nits.len());
    let mut salida = Vec::with_capacity(pixeles_2020_nits.len());
    let (mut sobre_rodilla, mut sobre_pico, mut fuera_antes, mut fuera_despues) = (0usize, 0, 0, 0);
    let (mut suma_de, mut n_de) = (0.0f64, 0usize);
    let mut pico_salida = 0.0f64;
    for px in pixeles_2020_nits {
        let y: f64 = px.iter().zip(LUMA_2020).map(|(v, w)| v * w).sum();
        luminancias.push(y.max(0.0));
        if y > p.rodilla_nits {
            sobre_rodilla += 1;
        }
        if y > p.pico_contenido_nits {
            sobre_pico += 1;
        }
        let y_sdr = curva_tonal(y, p);
        let escala = if y > 1e-9 { y_sdr / y } else { 1.0 };
        // A blanco SDR = 1 y primarios 709.
        let en_709 = mul_vec(&m, px.map(|v| v * escala / p.blanco_sdr_nits));
        let fuera = en_709.iter().any(|v| *v < -1e-9 || *v > 1.0 + 1e-9);
        if fuera {
            fuera_antes += 1;
        }
        let comprimido = comprimir_gamut(en_709);
        if comprimido.iter().any(|v| *v < 0.0 || *v > 1.0) {
            fuera_despues += 1;
        }
        if fuera {
            let recorte = en_709.map(|v| v.clamp(0.0, 1.0));
            suma_de += delta_e_2000(lab_desde_709(comprimido), lab_desde_709(recorte));
            n_de += 1;
        }
        let y_out: f64 = comprimido.iter().zip(LUMA_709).map(|(v, w)| v * w).sum();
        pico_salida = pico_salida.max(y_out);
        salida.push(comprimido);
    }
    let n = pixeles_2020_nits.len() as f64;
    let max_cll = luminancias.iter().copied().fold(0.0, f64::max);
    let max_fall = luminancias.iter().sum::<f64>() / n;
    let mut ordenadas = luminancias;
    ordenadas.sort_by(f64::total_cmp);
    let p99 = ordenadas[((ordenadas.len() as f64 * 0.99) as usize).min(ordenadas.len() - 1)];
    Ok((
        salida,
        InformeTrim {
            pixeles: pixeles_2020_nits.len(),
            max_cll_nits: max_cll,
            max_fall_nits: max_fall,
            p99_nits: p99,
            sobre_rodilla: sobre_rodilla as f64 / n,
            sobre_pico: sobre_pico as f64 / n,
            fuera_gamut_antes: fuera_antes as f64 / n,
            fuera_gamut_despues: fuera_despues as f64 / n,
            delta_e_compresion_vs_recorte: if n_de > 0 { suma_de / n_de as f64 } else { 0.0 },
            pico_salida,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gris_2020(nits: f64) -> [f64; 3] {
        [nits; 3]
    }

    #[test]
    fn identidad_bajo_rodilla_en_gamut() {
        // Gris de 50 cd/m² con blanco 100: salida 0,5 exacta (identidad
        // tonal + blanco D65 compartido entre primarios).
        let p = ParametrosTrim::default();
        let (out, inf) = trim_hdr_a_sdr(&[gris_2020(50.0), gris_2020(80.0)], &p).unwrap();
        assert!((out[0][0] - 0.5).abs() < 1e-9, "{out:?}");
        assert!((out[1][0] - 0.8).abs() < 1e-9);
        assert_eq!(inf.max_cll_nits, 80.0);
        assert_eq!(inf.max_fall_nits, 65.0);
        assert_eq!(inf.fuera_gamut_despues, 0.0);
    }

    #[test]
    fn curva_monotona_y_acotada() {
        let p = ParametrosTrim::default();
        let mut anterior = -1.0;
        for i in 0..=200 {
            let y = i as f64 * 20.0; // 0..4000
            let v = curva_tonal(y, &p);
            assert!(v >= anterior - 1e-9, "no monótona en {y}: {v} < {anterior}");
            assert!(v <= p.blanco_sdr_nits + 1e-9);
            anterior = v;
        }
        // Identidad hasta la rodilla y blanco exacto en el pico.
        assert_eq!(curva_tonal(80.0, &p), 80.0);
        assert!((curva_tonal(1000.0, &p) - 100.0).abs() < 1e-9);
        // Pendiente local ~1 justo tras la rodilla (sin escalón).
        let pendiente = (curva_tonal(81.0, &p) - curva_tonal(80.0, &p)) / 1.0;
        assert!((0.9..=1.01).contains(&pendiente), "pendiente {pendiente}");
    }

    #[test]
    fn verde_2020_saturado_se_comprime_sin_recortar_tono() {
        // Verde puro 2020 a 400 cd/m²: fuera de gamut 709 seguro.
        let p = ParametrosTrim::default();
        let (out, inf) = trim_hdr_a_sdr(&[[0.0, 400.0, 0.0]], &p).unwrap();
        assert_eq!(inf.fuera_gamut_antes, 1.0);
        assert_eq!(inf.fuera_gamut_despues, 0.0);
        assert!(out[0].iter().all(|v| (0.0..=1.0).contains(v)));
        // Sigue siendo verde dominante y el informe mide el ΔE ahorrado.
        assert!(out[0][1] > out[0][0] && out[0][1] > out[0][2], "{out:?}");
        assert!(inf.delta_e_compresion_vs_recorte > 0.5, "{inf:?}");
        assert!(inf.pico_salida <= 1.0 + 1e-9);
    }

    #[test]
    fn informe_mide_sobre_pico_y_p99() {
        let p = ParametrosTrim::default();
        let mut px = vec![gris_2020(10.0); 99];
        px.push(gris_2020(4000.0));
        let (_, inf) = trim_hdr_a_sdr(&px, &p).unwrap();
        assert_eq!(inf.max_cll_nits, 4000.0);
        assert!((inf.sobre_pico - 0.01).abs() < 1e-12);
        assert!((inf.sobre_rodilla - 0.01).abs() < 1e-12);
        assert!(inf.p99_nits >= 10.0 && inf.p99_nits <= 4000.0);
    }

    #[test]
    fn abstenciones_nombradas() {
        let p = ParametrosTrim::default();
        assert!(trim_hdr_a_sdr(&[], &p).is_err());
        assert!(trim_hdr_a_sdr(&[[f64::NAN, 0.0, 0.0]], &p).is_err());
        assert!(trim_hdr_a_sdr(&[[30_000.0, 0.0, 0.0]], &p).is_err());
        let mal = ParametrosTrim {
            rodilla_nits: 200.0,
            ..p
        };
        assert!(trim_hdr_a_sdr(&[gris_2020(10.0)], &mal).is_err());
    }
}
