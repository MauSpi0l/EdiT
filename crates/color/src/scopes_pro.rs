//! Scopes profesionales medidos sobre señal RGB f32 (no solo u8 64×64).
//!
//! Dominio declarado: RGB de *señal* (gamma aplicada, nominal 0..=1,
//! puede salir del rango: superblack/superwhite se ven, no se recortan
//! en silencio). Luma Y′ y Cb/Cr con coeficientes BT.709 exactos
//! (Kr=0.2126, Kb=0.0722; Cb=0.5/(1−Kb)·(B−Y′), Cr=0.5/(1−Kr)·(R−Y′)).
//!
//! Incluye: waveform de luma, parade RGB (tres canales separados),
//! vectorscope Cb/Cr, histograma RGB+luma, estadísticas (min/max/media,
//! % recortado, % fuera de legal broadcast, radio cromático medio),
//! objetivos analíticos de barras 75 %/100 % y geometría de la línea
//! de tono de piel. Todo conteo es exacto (u64); píxeles no finitos se
//! cuentan como inválidos y se excluyen, nunca panican.
//!
//! Frontera: no es un scope de hardware (sin retícula renderizada ni
//! CIE xy; la cromaticidad xy vive en `ciencia` como conversión, no
//! como histograma). La UI dibuja estas matrices; aquí se mide.

use serde::Serialize;

/// Coeficientes BT.709.
pub const KR: f64 = 0.2126;
pub const KG: f64 = 0.7152;
pub const KB: f64 = 0.0722;

/// Y′ BT.709 de una señal RGB.
pub fn luma709(rgb: [f64; 3]) -> f64 {
    KR * rgb[0] + KG * rgb[1] + KB * rgb[2]
}

/// (Cb, Cr) BT.709, nominal −0.5..=0.5 para señal legal.
pub fn cb_cr709(rgb: [f64; 3]) -> (f64, f64) {
    let y = luma709(rgb);
    (
        0.5 / (1.0 - KB) * (rgb[2] - y),
        0.5 / (1.0 - KR) * (rgb[0] - y),
    )
}

/// Configuración de resolución/rango de los scopes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConfigScopes {
    /// Columnas del waveform/parade (la imagen se agrupa por columna).
    pub columnas: usize,
    /// Filas de nivel del waveform/parade.
    pub filas: usize,
    /// Nivel inferior representado (IRE/100; −0.2 = −20 IRE).
    pub nivel_min: f64,
    /// Nivel superior representado (1.2 = 120 IRE).
    pub nivel_max: f64,
    /// Lado de la rejilla cuadrada del vectorscope (Cb,Cr ∈ [−0.5,0.5]).
    pub lado_vector: usize,
    /// Bins del histograma por canal.
    pub bins_hist: usize,
    /// Umbrales de legal broadcast en señal normalizada (16/255, 235/255
    /// por defecto: rango limitado 8 bits expresado en 0..=1).
    pub legal_min: f64,
    pub legal_max: f64,
}

impl Default for ConfigScopes {
    fn default() -> Self {
        Self {
            columnas: 256,
            filas: 256,
            nivel_min: -0.2,
            nivel_max: 1.2,
            lado_vector: 256,
            bins_hist: 256,
            legal_min: 16.0 / 255.0,
            legal_max: 235.0 / 255.0,
        }
    }
}

impl ConfigScopes {
    fn valida(&self) -> bool {
        (1..=4096).contains(&self.columnas)
            && (2..=4096).contains(&self.filas)
            && (2..=1024).contains(&self.lado_vector)
            && (2..=4096).contains(&self.bins_hist)
            && self.nivel_min.is_finite()
            && self.nivel_max.is_finite()
            && self.nivel_max > self.nivel_min
            && self.legal_min.is_finite()
            && self.legal_max.is_finite()
            && self.legal_max > self.legal_min
    }
    fn fila(&self, nivel: f64) -> Option<usize> {
        if !(self.nivel_min..=self.nivel_max).contains(&nivel) {
            return None;
        }
        let t = (nivel - self.nivel_min) / (self.nivel_max - self.nivel_min);
        Some(((t * (self.filas - 1) as f64).round() as usize).min(self.filas - 1))
    }
}

/// Estadísticas exactas de la imagen medida.
#[derive(Clone, Debug, Serialize)]
pub struct EstadisticasScopes {
    pub pixeles: u64,
    pub invalidos: u64,
    pub min_rgb: [f64; 3],
    pub max_rgb: [f64; 3],
    pub media_rgb: [f64; 3],
    pub min_luma: f64,
    pub max_luma: f64,
    pub media_luma: f64,
    /// Fracción 0..=1 de píxeles con algún canal ≤ 0 / ≥ 1.
    pub frac_recorte_bajo: f64,
    pub frac_recorte_alto: f64,
    /// Fracción con algún canal fuera de [legal_min, legal_max].
    pub frac_fuera_legal: f64,
    /// Radio cromático medio √(Cb²+Cr²) y máximo (saturación medida).
    pub radio_cromatico_medio: f64,
    pub radio_cromatico_max: f64,
    pub media_cb: f64,
    pub media_cr: f64,
}

/// Resultado completo: matrices de conteo + estadísticas.
#[derive(Clone, Debug, Serialize)]
pub struct ScopesPro {
    pub config_columnas: usize,
    pub config_filas: usize,
    /// waveform[columna][fila] de luma Y′.
    pub waveform_luma: Vec<Vec<u64>>,
    /// parade[canal][columna][fila].
    pub parade_rgb: Vec<Vec<Vec<u64>>>,
    /// vectorscope[bin_cb][bin_cr], Cb/Cr ∈ [−0.5, 0.5] (fuera se
    /// cuenta en `vector_fuera`, no se clampea al borde).
    pub vectorscope: Vec<Vec<u64>>,
    pub vector_fuera: u64,
    /// histograma[canal 0..3 = RGB, 3 = luma][bin] sobre
    /// [nivel_min, nivel_max]; fuera de rango en `hist_fuera`.
    pub histograma: Vec<Vec<u64>>,
    pub hist_fuera: [u64; 4],
    pub estadisticas: EstadisticasScopes,
}

/// Mide scopes sobre señal RGB f32 fila a fila. `None` si la geometría
/// o la configuración son inválidas (ancho 0, longitud no múltiplo,
/// configuración fuera de límites). Sin pánicos con NaN/∞/extremos.
pub fn medir_scopes(rgb: &[[f32; 3]], ancho: usize, cfg: &ConfigScopes) -> Option<ScopesPro> {
    if ancho == 0 || rgb.is_empty() || !rgb.len().is_multiple_of(ancho) || !cfg.valida() {
        return None;
    }
    let mut waveform = vec![vec![0u64; cfg.filas]; cfg.columnas];
    let mut parade = vec![vec![vec![0u64; cfg.filas]; cfg.columnas]; 3];
    let mut vector = vec![vec![0u64; cfg.lado_vector]; cfg.lado_vector];
    let mut hist = vec![vec![0u64; cfg.bins_hist]; 4];
    let mut hist_fuera = [0u64; 4];
    let mut vector_fuera = 0u64;
    let (mut pixeles, mut invalidos) = (0u64, 0u64);
    let (mut bajo, mut alto, mut fuera_legal) = (0u64, 0u64, 0u64);
    let mut min_rgb = [f64::INFINITY; 3];
    let mut max_rgb = [f64::NEG_INFINITY; 3];
    let mut suma_rgb = [0f64; 3];
    let (mut min_l, mut max_l, mut suma_l) = (f64::INFINITY, f64::NEG_INFINITY, 0f64);
    let (mut suma_radio, mut max_radio, mut suma_cb, mut suma_cr) = (0f64, 0f64, 0f64, 0f64);

    for (i, p) in rgb.iter().enumerate() {
        if !p.iter().all(|v| v.is_finite()) {
            invalidos += 1;
            continue;
        }
        let x = [p[0] as f64, p[1] as f64, p[2] as f64];
        let y = luma709(x);
        let (cb, cr) = cb_cr709(x);
        let col = (i % ancho) * cfg.columnas / ancho;
        if let Some(f) = cfg.fila(y) {
            waveform[col][f] += 1;
        }
        for c in 0..3 {
            if let Some(f) = cfg.fila(x[c]) {
                parade[c][col][f] += 1;
            }
            min_rgb[c] = min_rgb[c].min(x[c]);
            max_rgb[c] = max_rgb[c].max(x[c]);
            suma_rgb[c] += x[c];
        }
        // Vectorscope: bin exacto, fuera de [−0.5,0.5]² se declara.
        if (-0.5..=0.5).contains(&cb) && (-0.5..=0.5).contains(&cr) {
            let bc = (((cb + 0.5) * (cfg.lado_vector - 1) as f64).round() as usize)
                .min(cfg.lado_vector - 1);
            let br = (((cr + 0.5) * (cfg.lado_vector - 1) as f64).round() as usize)
                .min(cfg.lado_vector - 1);
            vector[bc][br] += 1;
        } else {
            vector_fuera += 1;
        }
        for (c, &v) in x.iter().chain(std::iter::once(&y)).enumerate() {
            if (cfg.nivel_min..=cfg.nivel_max).contains(&v) {
                let t = (v - cfg.nivel_min) / (cfg.nivel_max - cfg.nivel_min);
                let b = ((t * (cfg.bins_hist - 1) as f64).round() as usize).min(cfg.bins_hist - 1);
                hist[c][b] += 1;
            } else {
                hist_fuera[c] += 1;
            }
        }
        pixeles += 1;
        if x.iter().any(|&v| v <= 0.0) {
            bajo += 1;
        }
        if x.iter().any(|&v| v >= 1.0) {
            alto += 1;
        }
        if x.iter().any(|&v| v < cfg.legal_min || v > cfg.legal_max) {
            fuera_legal += 1;
        }
        min_l = min_l.min(y);
        max_l = max_l.max(y);
        suma_l += y;
        let radio = (cb * cb + cr * cr).sqrt();
        suma_radio += radio;
        max_radio = max_radio.max(radio);
        suma_cb += cb;
        suma_cr += cr;
    }
    if pixeles == 0 {
        return None;
    }
    let n = pixeles as f64;
    Some(ScopesPro {
        config_columnas: cfg.columnas,
        config_filas: cfg.filas,
        waveform_luma: waveform,
        parade_rgb: parade,
        vectorscope: vector,
        vector_fuera,
        histograma: hist,
        hist_fuera,
        estadisticas: EstadisticasScopes {
            pixeles,
            invalidos,
            min_rgb,
            max_rgb,
            media_rgb: suma_rgb.map(|s| s / n),
            min_luma: min_l,
            max_luma: max_l,
            media_luma: suma_l / n,
            frac_recorte_bajo: bajo as f64 / n,
            frac_recorte_alto: alto as f64 / n,
            frac_fuera_legal: fuera_legal as f64 / n,
            radio_cromatico_medio: suma_radio / n,
            radio_cromatico_max: max_radio,
            media_cb: suma_cb / n,
            media_cr: suma_cr / n,
        },
    })
}

/// Objetivo de vectorscope de una barra de color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjetivoBarra {
    pub nombre: &'static str,
    pub cb: f64,
    pub cr: f64,
    /// Ángulo en grados desde el eje +Cb (sentido antihorario).
    pub angulo_grados: f64,
    pub radio: f64,
}

/// Objetivos analíticos de barras R,G,B,C,M,Y a amplitud `a`
/// (0.75 o 1.0 típicos), calculados con los coeficientes BT.709.
/// Oráculo: rojo 100 % → Cr = +0.5 exacto; azul 100 % → Cb = +0.5.
pub fn objetivos_barras(amplitud: f64) -> Option<[ObjetivoBarra; 6]> {
    if !amplitud.is_finite() || !(0.0..=1.0).contains(&amplitud) {
        return None;
    }
    let a = amplitud;
    let barras: [(&'static str, [f64; 3]); 6] = [
        ("R", [a, 0.0, 0.0]),
        ("G", [0.0, a, 0.0]),
        ("B", [0.0, 0.0, a]),
        ("C", [0.0, a, a]),
        ("M", [a, 0.0, a]),
        ("Y", [a, a, 0.0]),
    ];
    Some(barras.map(|(nombre, rgb)| {
        let (cb, cr) = cb_cr709(rgb);
        ObjetivoBarra {
            nombre,
            cb,
            cr,
            angulo_grados: cr.atan2(cb).to_degrees(),
            radio: (cb * cb + cr * cr).sqrt(),
        }
    }))
}

/// Ángulo (grados desde +Cb) de la línea de tono de piel del
/// vectorscope: eje I aproximado, entre los objetivos R (≈102.9°) e
/// Y (≈174.8°); valor convencional ≈123°.
pub const ANGULO_LINEA_PIEL_GRADOS: f64 = 123.0;

/// Distancia perpendicular con signo de un punto (Cb,Cr) a la línea de
/// tono de piel que pasa por el origen. 0 = sobre la línea.
pub fn distancia_linea_piel(cb: f64, cr: f64) -> f64 {
    let t = ANGULO_LINEA_PIEL_GRADOS.to_radians();
    // Normal unitaria a la dirección (cos t, sin t).
    -cb * t.sin() + cr * t.cos()
}

/// Nivel en IRE de una señal normalizada (0 → 0 IRE, 1 → 100 IRE).
pub fn nivel_ire(senal: f64) -> f64 {
    senal * 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cerca(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() < tol, "{a} vs {b}");
    }

    #[test]
    fn oraculo_barras_100() {
        let o = objetivos_barras(1.0).unwrap();
        // Valores analíticos BT.709 publicados para barras 100 %.
        cerca(o[0].cr, 0.5, 1e-12); // R: Cr exacto
        cerca(o[0].cb, -0.114572, 1e-6);
        cerca(o[2].cb, 0.5, 1e-12); // B: Cb exacto
        cerca(o[2].cr, -0.045847, 1e-6);
        cerca(o[1].cb, -0.385428, 1e-6); // G
        cerca(o[1].cr, -0.454153, 1e-6);
        cerca(o[3].cb, 0.114572, 1e-6); // C = −R en CbCr
        cerca(o[3].cr, -0.5, 1e-12);
        cerca(o[4].cb, 0.385428, 1e-6); // M = −G en CbCr
        cerca(o[4].cr, 0.454153, 1e-6);
        cerca(o[5].cb, -0.5, 1e-12); // Y = −B en CbCr
        cerca(o[5].cr, 0.045847, 1e-6);
        // Ángulos conocidos del vectorscope.
        cerca(o[0].angulo_grados, 102.9, 0.1);
        cerca(o[5].angulo_grados, 174.76, 0.05);
        assert!(objetivos_barras(1.5).is_none());
        assert!(objetivos_barras(f64::NAN).is_none());
    }

    #[test]
    fn oraculo_barras_75_escala_lineal() {
        let o100 = objetivos_barras(1.0).unwrap();
        let o75 = objetivos_barras(0.75).unwrap();
        for i in 0..6 {
            cerca(o75[i].cb, 0.75 * o100[i].cb, 1e-12);
            cerca(o75[i].cr, 0.75 * o100[i].cr, 1e-12);
            cerca(o75[i].angulo_grados, o100[i].angulo_grados, 1e-9);
        }
    }

    #[test]
    fn gris_centro_y_luma_exacta() {
        // Gris 0.5: Cb=Cr=0 (centro), Y'=0.5.
        let img = vec![[0.5f32; 3]; 16];
        let cfg = ConfigScopes { columnas: 4, filas: 141, lado_vector: 101, bins_hist: 141, ..Default::default() };
        let s = medir_scopes(&img, 4, &cfg).unwrap();
        assert_eq!(s.vectorscope[50][50], 16);
        assert_eq!(s.vector_fuera, 0);
        cerca(s.estadisticas.media_luma, 0.5, 1e-9);
        cerca(s.estadisticas.radio_cromatico_max, 0.0, 1e-9);
        // Fila de 0.5 en [−0.2,1.2] con 141 filas: (0.7/1.4)*140 = 70.
        let total_wave: u64 = s.waveform_luma.iter().map(|c| c[70]).sum();
        assert_eq!(total_wave, 16);
        // Parade: cada canal en la misma fila.
        for c in 0..3 {
            let t: u64 = s.parade_rgb[c].iter().map(|col| col[70]).sum();
            assert_eq!(t, 16);
        }
    }

    #[test]
    fn rojo_puro_bins_y_recortes() {
        let img = vec![[1.0f32, 0.0, 0.0]; 8];
        let cfg = ConfigScopes { columnas: 2, filas: 256, lado_vector: 256, ..Default::default() };
        let s = medir_scopes(&img, 2, &cfg).unwrap();
        cerca(s.estadisticas.media_luma, 0.2126, 1e-6);
        cerca(s.estadisticas.media_cr, 0.5, 1e-6);
        cerca(s.estadisticas.frac_recorte_alto, 1.0, 1e-12);
        cerca(s.estadisticas.frac_recorte_bajo, 1.0, 1e-12);
        cerca(s.estadisticas.frac_fuera_legal, 1.0, 1e-12);
        // Cr=0.5 → último bin; Cb=−0.114572 → round((0.385428)*255)=98.
        assert_eq!(s.vectorscope[98][255], 8);
    }

    #[test]
    fn superwhite_se_ve_no_se_recorta() {
        // 1.1 (110 IRE) debe caer en fila propia, no en la de 1.0.
        let img = vec![[1.1f32; 3], [1.0; 3]];
        let cfg = ConfigScopes { columnas: 1, filas: 141, ..Default::default() };
        let s = medir_scopes(&img, 1, &cfg).unwrap();
        // (1.3/1.4)*140=130 ; (1.2/1.4)*140=120.
        assert_eq!(s.waveform_luma[0][130], 1);
        assert_eq!(s.waveform_luma[0][120], 1);
        cerca(nivel_ire(1.1), 110.0, 1e-9);
        cerca(s.estadisticas.max_luma, 1.1, 1e-6);
    }

    #[test]
    fn bordes_sin_panico() {
        let cfg = ConfigScopes::default();
        assert!(medir_scopes(&[], 0, &cfg).is_none());
        assert!(medir_scopes(&[[0.5; 3]], 2, &cfg).is_none());
        let mala = ConfigScopes { columnas: 0, ..cfg };
        assert!(medir_scopes(&[[0.5; 3]], 1, &mala).is_none());
        // NaN/∞/extremos: inválidos contados, extremos fuera de rango
        // declarados en vector_fuera/hist_fuera, sin pánico.
        let img = vec![[f32::NAN, 0.0, 0.0], [f32::INFINITY; 3], [10.0, -5.0, 0.5], [0.5; 3]];
        let s = medir_scopes(&img, 2, &cfg).unwrap();
        assert_eq!(s.estadisticas.invalidos, 2);
        assert_eq!(s.estadisticas.pixeles, 2);
        assert_eq!(s.vector_fuera, 1);
        assert!(s.hist_fuera[0] >= 1);
        // Todo inválido → None, no estadísticas con ∞.
        assert!(medir_scopes(&[[f32::NAN; 3]], 1, &cfg).is_none());
    }

    #[test]
    fn linea_piel_geometria() {
        let t = ANGULO_LINEA_PIEL_GRADOS.to_radians();
        // Punto sobre la línea a radio 0.3: distancia 0.
        cerca(distancia_linea_piel(0.3 * t.cos(), 0.3 * t.sin()), 0.0, 1e-12);
        // Origen (gris) sobre la línea.
        cerca(distancia_linea_piel(0.0, 0.0), 0.0, 1e-12);
        // Rojo 100 % queda a un lado, amarillo al otro (la línea va entre).
        let o = objetivos_barras(1.0).unwrap();
        assert!(distancia_linea_piel(o[0].cb, o[0].cr) * distancia_linea_piel(o[5].cb, o[5].cr) < 0.0);
    }

    #[test]
    fn histograma_suma_pixeles() {
        let img: Vec<[f32; 3]> = (0..100).map(|i| [i as f32 / 100.0, 0.25, 0.75]).collect();
        let s = medir_scopes(&img, 10, &ConfigScopes::default()).unwrap();
        for c in 0..4 {
            let total: u64 = s.histograma[c].iter().sum::<u64>() + s.hist_fuera[c];
            assert_eq!(total, 100);
        }
        cerca(s.estadisticas.media_rgb[1], 0.25, 1e-9);
        cerca(s.estadisticas.min_rgb[0], 0.0, 1e-9);
        cerca(s.estadisticas.max_rgb[0], 0.99, 1e-6);
    }
}
