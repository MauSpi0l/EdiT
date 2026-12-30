//! Reducción de ruido de imagen temporal + espacial, medida.
//!
//! Dominio: RGB lineal f32 (la reducción en luz lineal no sesga el
//! nivel medio como haría en gamma). Dos etapas componibles:
//!
//! 1. **Temporal recursiva adaptativa al movimiento**: por píxel,
//!    `salida = α·actual + (1−α)·previa_filtrada`, con
//!    `α = 1 − fuerza·exp(−(d/umbral)²)` y `d` = diferencia RMS
//!    entre canales contra la previa. Escena quieta (d≈ruido) → α≈1−fuerza y
//!    la varianza del ruido cae ≈ α/(2−α); movimiento/corte (d≫umbral)
//!    → α→1, sin estela ni fantasma. Sin compensación de movimiento:
//!    declarado, el rechazo por diferencia es el mecanismo.
//! 2. **Espacial bilateral** (radio 1 o 2): pesos gaussiano espacial ×
//!    gaussiano de rango sobre la distancia RGB; preserva bordes de
//!    contraste ≫ sigma_rango.
//!
//! Medición incluida (oráculo para tests y QC): MSE/PSNR contra
//! referencia y estimación de σ de ruido de Immerkäer (Laplaciano
//! [[1,−2,1],[−2,4,−2],[1,−2,1]], σ = √(π/2)/(6(W−2)(H−2))·Σ|L∗I|
//! sobre luma BT.709).
//!
//! Frontera: no es BM3D/NLM ni reducción con IA; es el clásico
//! temporal+b bilateral determinista, con su ganancia medida en dB
//! sobre ruido sintético conocido, no prometida sobre material real
//! (NOT_MEASURED hasta probarlo con material de Mau).

/// Parámetros validados de la reducción.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamsRuido {
    /// Fuerza temporal 0..=0.95 (0 = sin etapa temporal; α_quieto=1−f).
    pub fuerza_temporal: f32,
    /// Diferencia (luz lineal) a la que el rechazo de movimiento actúa.
    pub umbral_movimiento: f32,
    /// Radio bilateral 0..=2 (0 = sin etapa espacial).
    pub radio_espacial: usize,
    /// Sigma espacial del bilateral (píxeles).
    pub sigma_espacial: f32,
    /// Sigma de rango del bilateral (distancia RGB en luz lineal).
    pub sigma_rango: f32,
}

impl Default for ParamsRuido {
    fn default() -> Self {
        Self {
            fuerza_temporal: 0.75,
            umbral_movimiento: 0.06,
            radio_espacial: 1,
            sigma_espacial: 1.0,
            sigma_rango: 0.03,
        }
    }
}

impl ParamsRuido {
    pub fn valida(&self) -> bool {
        self.fuerza_temporal.is_finite()
            && (0.0..=0.95).contains(&self.fuerza_temporal)
            && self.umbral_movimiento.is_finite()
            && self.umbral_movimiento > 0.0
            && self.radio_espacial <= 2
            && self.sigma_espacial.is_finite()
            && self.sigma_espacial > 0.0
            && self.sigma_rango.is_finite()
            && self.sigma_rango > 0.0
    }
}

/// Estado temporal: fotograma filtrado anterior. Cambio de geometría
/// o `reiniciar` ⇒ el siguiente fotograma pasa sin mezcla (corte).
#[derive(Clone, Debug, Default)]
pub struct EstadoTemporal {
    previa: Vec<[f32; 3]>,
    ancho: usize,
}

impl EstadoTemporal {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn reiniciar(&mut self) {
        self.previa.clear();
        self.ancho = 0;
    }
}

/// Etapa temporal en sitio. Devuelve `false` sin tocar la imagen si
/// parámetros/geometría son inválidos o hay píxeles no finitos.
/// Primer fotograma (o tras corte de geometría): identidad exacta.
pub fn temporal(
    img: &mut [[f32; 3]],
    ancho: usize,
    params: &ParamsRuido,
    estado: &mut EstadoTemporal,
) -> bool {
    if !params.valida()
        || ancho == 0
        || img.is_empty()
        || !img.len().is_multiple_of(ancho)
        || !img.iter().flatten().all(|v| v.is_finite())
    {
        return false;
    }
    if params.fuerza_temporal == 0.0 {
        estado.previa = img.to_vec();
        estado.ancho = ancho;
        return true;
    }
    if estado.ancho != ancho || estado.previa.len() != img.len() {
        estado.previa = img.to_vec();
        estado.ancho = ancho;
        return true;
    }
    let f = params.fuerza_temporal as f64;
    let u = params.umbral_movimiento as f64;
    for (px, prev) in img.iter_mut().zip(estado.previa.iter()) {
        // Diferencia RMS entre canales (≈σ del ruido en escena
        // quieta; el máximo de 3 canales la inflaría y estrangularía
        // el promedio, medido: +2 dB en vez de +7 dB).
        let d = ((0..3)
            .map(|c| (px[c] as f64 - prev[c] as f64).powi(2))
            .sum::<f64>()
            / 3.0)
            .sqrt();
        let alfa = 1.0 - f * (-(d / u) * (d / u)).exp();
        for c in 0..3 {
            px[c] = (alfa * px[c] as f64 + (1.0 - alfa) * prev[c] as f64) as f32;
        }
    }
    estado.previa = img.to_vec();
    true
}

/// Etapa espacial bilateral en sitio (copia de entrada; bordes con
/// ventana recortada, sin inventar píxeles). Radio 0 = identidad.
/// `false` sin tocar si parámetros/geometría inválidos o no finitos.
pub fn espacial_bilateral(img: &mut [[f32; 3]], ancho: usize, params: &ParamsRuido) -> bool {
    if !params.valida()
        || ancho == 0
        || img.is_empty()
        || !img.len().is_multiple_of(ancho)
        || !img.iter().flatten().all(|v| v.is_finite())
    {
        return false;
    }
    let r = params.radio_espacial as isize;
    if r == 0 {
        return true;
    }
    let alto = (img.len() / ancho) as isize;
    let src = img.to_vec();
    let inv_2ss = 1.0 / (2.0 * (params.sigma_espacial as f64).powi(2));
    let inv_2sr = 1.0 / (2.0 * (params.sigma_rango as f64).powi(2));
    for y in 0..alto {
        for x in 0..ancho as isize {
            let centro = src[(y as usize) * ancho + x as usize];
            let (mut suma, mut peso_total) = ([0f64; 3], 0f64);
            for dy in -r..=r {
                for dx in -r..=r {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= ancho as isize || ny >= alto {
                        continue;
                    }
                    let v = src[(ny as usize) * ancho + nx as usize];
                    let dist2: f64 = (0..3)
                        .map(|c| (v[c] as f64 - centro[c] as f64).powi(2))
                        .sum();
                    let w = (-((dx * dx + dy * dy) as f64) * inv_2ss - dist2 * inv_2sr).exp();
                    for c in 0..3 {
                        suma[c] += w * v[c] as f64;
                    }
                    peso_total += w;
                }
            }
            // peso_total ≥ peso del centro = 1: nunca divide por cero.
            let dst = &mut img[(y as usize) * ancho + x as usize];
            for c in 0..3 {
                dst[c] = (suma[c] / peso_total) as f32;
            }
        }
    }
    true
}

/// Pipeline completo: temporal (si hay estado) y después espacial.
pub fn reducir(
    img: &mut [[f32; 3]],
    ancho: usize,
    params: &ParamsRuido,
    estado: &mut EstadoTemporal,
) -> bool {
    temporal(img, ancho, params, estado) && espacial_bilateral(img, ancho, params)
}

// ------------------------------------------------------------ medición

/// MSE por canal contra referencia. `None` si geometrías difieren,
/// vacío o no finitos.
pub fn mse(referencia: &[[f32; 3]], prueba: &[[f32; 3]]) -> Option<f64> {
    if referencia.is_empty() || referencia.len() != prueba.len() {
        return None;
    }
    let mut suma = 0f64;
    for (a, b) in referencia.iter().zip(prueba.iter()) {
        for c in 0..3 {
            if !a[c].is_finite() || !b[c].is_finite() {
                return None;
            }
            suma += (a[c] as f64 - b[c] as f64).powi(2);
        }
    }
    Some(suma / (referencia.len() * 3) as f64)
}

/// PSNR en dB con pico declarado (1.0 luz lineal nominal).
/// Idénticas ⇒ `f64::INFINITY`.
pub fn psnr_db(referencia: &[[f32; 3]], prueba: &[[f32; 3]], pico: f64) -> Option<f64> {
    if !pico.is_finite() || pico <= 0.0 {
        return None;
    }
    let m = mse(referencia, prueba)?;
    if m == 0.0 {
        return Some(f64::INFINITY);
    }
    Some(10.0 * (pico * pico / m).log10())
}

/// Estimación σ de ruido (Immerkäer) sobre luma BT.709 de la señal.
/// Válida para ruido gaussiano blanco sobre zonas suaves; sobre
/// textura real sobreestima (declarado). `None` si <3×3 o no finitos.
pub fn estimar_sigma_ruido(img: &[[f32; 3]], ancho: usize) -> Option<f64> {
    if ancho < 3 || img.len() < ancho * 3 || !img.len().is_multiple_of(ancho) {
        return None;
    }
    if !img.iter().flatten().all(|v| v.is_finite()) {
        return None;
    }
    let alto = img.len() / ancho;
    let luma = |x: usize, y: usize| -> f64 {
        let p = img[y * ancho + x];
        0.2126 * p[0] as f64 + 0.7152 * p[1] as f64 + 0.0722 * p[2] as f64
    };
    let mut suma = 0f64;
    for y in 1..alto - 1 {
        for x in 1..ancho - 1 {
            let l = luma(x - 1, y - 1) - 2.0 * luma(x, y - 1) + luma(x + 1, y - 1)
                - 2.0 * luma(x - 1, y)
                + 4.0 * luma(x, y)
                - 2.0 * luma(x + 1, y)
                + luma(x - 1, y + 1)
                - 2.0 * luma(x, y + 1)
                + luma(x + 1, y + 1);
            suma += l.abs();
        }
    }
    let n = ((ancho - 2) * (alto - 2)) as f64;
    Some((std::f64::consts::PI / 2.0).sqrt() / (6.0 * n) * suma)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ruido gaussiano determinista (LCG + Box-Muller), σ conocido.
    struct Ruido(u64);
    impl Ruido {
        fn uniforme(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
        }
        fn gauss(&mut self, sigma: f64) -> f32 {
            let (u1, u2) = (self.uniforme().max(1e-12), self.uniforme());
            (sigma * (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()) as f32
        }
    }

    fn plano_ruidoso(ancho: usize, alto: usize, nivel: f32, sigma: f64, semilla: u64) -> Vec<[f32; 3]> {
        let mut r = Ruido(semilla);
        (0..ancho * alto)
            .map(|_| [nivel + r.gauss(sigma), nivel + r.gauss(sigma), nivel + r.gauss(sigma)])
            .collect()
    }

    #[test]
    fn oraculo_psnr_y_mse() {
        let a = vec![[0.5f32; 3]; 10];
        let b = vec![[0.6f32; 3]; 10];
        // MSE = 0.1² = 0.01 (salvo f32), PSNR pico 1 = 20 dB.
        assert!((mse(&a, &b).unwrap() - 0.01).abs() < 1e-6);
        assert!((psnr_db(&a, &b, 1.0).unwrap() - 20.0).abs() < 1e-4);
        assert_eq!(psnr_db(&a, &a, 1.0), Some(f64::INFINITY));
        assert!(psnr_db(&a, &b[..5], 1.0).is_none());
        assert!(psnr_db(&a, &b, 0.0).is_none());
    }

    #[test]
    fn oraculo_sigma_immerkaer() {
        // σ por canal 0.02; la luma combina canales independientes:
        // σ_luma = 0.02·√(0.2126²+0.7152²+0.0722²) ≈ 0.02·0.7495.
        let img = plano_ruidoso(128, 128, 0.18, 0.02, 42);
        let est = estimar_sigma_ruido(&img, 128).unwrap();
        let esperado = 0.02 * (0.2126f64.powi(2) + 0.7152f64.powi(2) + 0.0722f64.powi(2)).sqrt();
        assert!((est / esperado - 1.0).abs() < 0.15, "est {est} esperado {esperado}");
        // Plano limpio: σ = 0 exacto.
        assert_eq!(estimar_sigma_ruido(&vec![[0.18f32; 3]; 100], 10), Some(0.0));
        assert!(estimar_sigma_ruido(&[[0.18f32; 3]; 4], 2).is_none());
    }

    #[test]
    fn temporal_quieto_gana_db_sin_sesgo() {
        let (ancho, alto, nivel, sigma) = (64, 64, 0.18f32, 0.02);
        let limpia = vec![[nivel; 3]; ancho * alto];
        let params = ParamsRuido { radio_espacial: 0, ..Default::default() };
        let mut estado = EstadoTemporal::new();
        let mut ultimo = Vec::new();
        for t in 0..40u64 {
            let mut img = plano_ruidoso(ancho, alto, nivel, sigma, 1000 + t);
            assert!(temporal(&mut img, ancho, &params, &mut estado));
            ultimo = img;
        }
        let antes = psnr_db(&limpia, &plano_ruidoso(ancho, alto, nivel, sigma, 9999), 1.0).unwrap();
        let despues = psnr_db(&limpia, &ultimo, 1.0).unwrap();
        // Teoría α=0.25: varianza ×α/(2−α)=0.143 ⇒ +8.4 dB; adaptativo
        // por diferencia rinde algo menos. Exigimos >4 dB medidos.
        eprintln!("temporal quieto: {antes:.2} -> {despues:.2} dB");
        assert!(despues - antes > 4.0, "antes {antes:.2} despues {despues:.2}");
        // Sin sesgo de nivel: media ≈ 0.18.
        let media: f64 = ultimo.iter().flatten().map(|v| *v as f64).sum::<f64>()
            / (ultimo.len() * 3) as f64;
        assert!((media - 0.18).abs() < 0.002, "media {media}");
    }

    #[test]
    fn temporal_corte_sin_fantasma() {
        let params = ParamsRuido { radio_espacial: 0, ..Default::default() };
        let mut estado = EstadoTemporal::new();
        let mut a = vec![[0.18f32; 3]; 64];
        assert!(temporal(&mut a, 8, &params, &mut estado));
        // Corte a 0.8: d=0.62 ≫ umbral 0.06 ⇒ α≈1, salida = entrada.
        let mut b = vec![[0.8f32; 3]; 64];
        assert!(temporal(&mut b, 8, &params, &mut estado));
        assert!(b.iter().flatten().all(|v| (v - 0.8).abs() < 1e-6));
        // Cambio de geometría: identidad, estado reiniciado.
        let mut c = vec![[0.3f32; 3]; 16];
        assert!(temporal(&mut c, 4, &params, &mut estado));
        assert!(c.iter().flatten().all(|v| *v == 0.3));
    }

    #[test]
    fn bilateral_plano_gana_y_borde_se_preserva() {
        let (ancho, alto) = (64, 64);
        // Mitad 0.1 / mitad 0.6 (borde duro) + ruido σ=0.02.
        let mut r = Ruido(7);
        let limpia: Vec<[f32; 3]> = (0..ancho * alto)
            .map(|i| if i % ancho < ancho / 2 { [0.1; 3] } else { [0.6; 3] })
            .collect();
        let mut img: Vec<[f32; 3]> = limpia
            .iter()
            .map(|p| [p[0] + r.gauss(0.02), p[1] + r.gauss(0.02), p[2] + r.gauss(0.02)])
            .collect();
        let antes = psnr_db(&limpia, &img, 1.0).unwrap();
        let params = ParamsRuido { fuerza_temporal: 0.0, radio_espacial: 2, sigma_rango: 0.05, ..Default::default() };
        assert!(espacial_bilateral(&mut img, ancho, &params));
        let despues = psnr_db(&limpia, &img, 1.0).unwrap();
        eprintln!("bilateral borde: {antes:.2} -> {despues:.2} dB");
        assert!(despues - antes > 3.0, "antes {antes:.2} despues {despues:.2}");
        // Borde: píxeles junto al corte conservan su lado (contraste
        // 0.5 ≫ sigma_rango 0.05 ⇒ peso cruzado ≈ e^{−50} ≈ 0).
        let izq = img[32 * ancho + ancho / 2 - 1][0];
        let der = img[32 * ancho + ancho / 2][0];
        assert!(izq < 0.2 && der > 0.5, "izq {izq} der {der}");
    }

    #[test]
    fn identidades_y_bordes_sin_panico() {
        let mut img = plano_ruidoso(16, 16, 0.18, 0.02, 3);
        let original = img.clone();
        let sin_nada = ParamsRuido { fuerza_temporal: 0.0, radio_espacial: 0, ..Default::default() };
        let mut estado = EstadoTemporal::new();
        assert!(reducir(&mut img, 16, &sin_nada, &mut estado));
        assert_eq!(img, original);
        // Inválidos: false y sin tocar.
        let mal = ParamsRuido { fuerza_temporal: 2.0, ..Default::default() };
        assert!(!reducir(&mut img, 16, &mal, &mut estado));
        assert_eq!(img, original);
        assert!(!espacial_bilateral(&mut img, 0, &ParamsRuido::default()));
        assert!(!espacial_bilateral(&mut img, 7, &ParamsRuido::default()));
        let mut con_nan = vec![[f32::NAN; 3]; 16];
        assert!(!espacial_bilateral(&mut con_nan, 4, &ParamsRuido::default()));
        assert!(!temporal(&mut con_nan, 4, &ParamsRuido::default(), &mut estado));
        // 1×1 con bilateral radio 2: identidad (solo él mismo).
        let mut uno = vec![[0.42f32; 3]];
        assert!(espacial_bilateral(&mut uno, 1, &ParamsRuido { radio_espacial: 2, ..Default::default() }));
        assert!((uno[0][0] - 0.42).abs() < 1e-7);
    }

    #[test]
    fn pipeline_combinado_supera_etapas() {
        let (ancho, alto, nivel, sigma) = (64, 64, 0.18f32, 0.02);
        let limpia = vec![[nivel; 3]; ancho * alto];
        let params = ParamsRuido::default();
        let mut estado = EstadoTemporal::new();
        let mut ultimo = Vec::new();
        for t in 0..30u64 {
            let mut img = plano_ruidoso(ancho, alto, nivel, sigma, 5000 + t);
            assert!(reducir(&mut img, ancho, &params, &mut estado));
            ultimo = img;
        }
        let antes = psnr_db(&limpia, &plano_ruidoso(ancho, alto, nivel, sigma, 8888), 1.0).unwrap();
        let despues = psnr_db(&limpia, &ultimo, 1.0).unwrap();
        eprintln!("pipeline combinado: {antes:.2} -> {despues:.2} dB");
        assert!(despues - antes > 6.0, "antes {antes:.2} despues {despues:.2}");
    }
}
