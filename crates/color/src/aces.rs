//! ACES verdadero (1.x): primarios AP0/AP1, RRT con sus módulos
//! (glow, red modifier, desaturación global) y spline segmentado
//! c5, ODT de 48 nits con spline c9, desaturación 0.93, adaptación
//! cromática Bradford D60->D65 y codificación sRGB de pantalla.
//!
//! Esto NO es la curva ajustada de Narkowicz
//! (`x(2.51x+0.03)/(x(2.43x+0.59)+0.14)`), que se conserva con su
//! nombre en [`narkowicz_fitted`] como aproximación barata de un
//! solo canal: no conoce AP0/AP1, ni el RRT, ni el ODT.
//!
//! Las matrices se derivan de las cromaticidades publicadas por el
//! método SMPTE RP 177 (mismo `npm` del motor de espacios), no de
//! constantes copiadas; el test las contrasta con la matriz
//! AP0->AP1 publicada (tol 1e-6) y con las anclas del spline
//! (0.18 -> 4.8 OCES, extremos 0.0001/10000 y 48 nits).
//!
//! Referencia de constantes: ACES CTL (RRT/ODT, ACESlib.Tonescales)
//! de la Academy; valores de spline y factores 0.96/0.93 según esa
//! especificación. Entrada AP0 escena-lineal (gris medio 0.18).

use crate::craft_full::spaces::{Mat3, inverse, mul, mul_vec, npm};

/// Blanco ACES (D60 aproximado de la especificación).
pub const ACES_WHITE: [f64; 2] = [0.32168, 0.33767];
/// Primarios AP0 (ACES2065-1).
pub const AP0_PRIMARIES: [[f64; 2]; 3] = [[0.73470, 0.26530], [0.0, 1.0], [0.00010, -0.07700]];
/// Primarios AP1 (ACEScg / espacio de render).
pub const AP1_PRIMARIES: [[f64; 2]; 3] = [[0.713, 0.293], [0.165, 0.830], [0.128, 0.044]];
const SRGB_PRIMARIES: [[f64; 2]; 3] = [[0.640, 0.330], [0.300, 0.600], [0.150, 0.060]];
const D65: [f64; 2] = [0.31271, 0.32902];

pub fn ap0_to_xyz() -> Mat3 {
    npm(AP0_PRIMARIES, ACES_WHITE)
}
pub fn ap1_to_xyz() -> Mat3 {
    npm(AP1_PRIMARIES, ACES_WHITE)
}
/// AP0 -> AP1 (ambos escena-lineal, mismo blanco: sin adaptación).
pub fn ap0_to_ap1() -> Mat3 {
    mul(&inverse(&ap1_to_xyz()), &ap0_to_xyz())
}
pub fn ap1_to_ap0() -> Mat3 {
    mul(&inverse(&ap0_to_xyz()), &ap1_to_xyz())
}
pub fn ap0_rgb_to_ap1(rgb: [f64; 3]) -> [f64; 3] {
    mul_vec(&ap0_to_ap1(), rgb)
}
pub fn ap1_rgb_to_ap0(rgb: [f64; 3]) -> [f64; 3] {
    mul_vec(&ap1_to_ap0(), rgb)
}

/// Matriz de ajuste de saturación en AP1: mezcla hacia la luminancia
/// AP1 (fila Y de AP1->XYZ) con `factor` (RRT 0.96, ODT 0.93).
fn sat_matrix(factor: f64) -> Mat3 {
    let y = ap1_to_xyz()[1];
    let mut m = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = (1.0 - factor) * y[j] + if i == j { factor } else { 0.0 };
        }
    }
    m
}

// --- Spline segmentado ACES (B-spline cuadrático en log10) ---

struct Spline<const N: usize> {
    coefs_low: [f64; N],
    coefs_high: [f64; N],
    min: (f64, f64),
    mid: (f64, f64),
    max: (f64, f64),
    slope_low: f64,
    slope_high: f64,
}

fn segmented_spline<const N: usize>(x: f64, c: &Spline<N>) -> f64 {
    // Base cuadrática B-spline (matriz M de ACESlib.Tonescales).
    let eval = |coefs: &[f64; N], knot_coord: f64| -> f64 {
        let j = (knot_coord.floor() as usize).min(N - 3);
        let t = knot_coord - j as f64;
        let (c0, c1, c2) = (coefs[j], coefs[j + 1], coefs[j + 2]);
        // [t^2 t 1] * M * [c0 c1 c2], M = [[.5,-1,.5],[-1,1,0],[.5,.5,0]]
        t * t * (0.5 * c0 - c1 + 0.5 * c2) + t * (-c0 + c1) + 0.5 * (c0 + c1)
    };
    let x = if x <= 0.0 { 2f64.powi(-14) } else { x };
    let logx = x.log10();
    let (minx, miny) = (c.min.0.log10(), c.min.1.log10());
    let (midx, _) = (c.mid.0.log10(), c.mid.1.log10());
    let (maxx, maxy) = (c.max.0.log10(), c.max.1.log10());
    let knots = (N - 3) as f64; // (N_KNOTS-1), N_KNOTS = N-2
    let logy = if logx <= minx {
        logx * c.slope_low + (miny - c.slope_low * minx)
    } else if logx < midx {
        eval(&c.coefs_low, knots * (logx - minx) / (midx - minx))
    } else if logx < maxx {
        eval(&c.coefs_high, knots * (logx - midx) / (maxx - midx))
    } else {
        logx * c.slope_high + (maxy - c.slope_high * maxx)
    };
    10f64.powf(logy)
}

/// Curva tonal del RRT (spline c5): 0.18 -> 4.8, rango
/// [0.18*2^-15 -> 0.0001, 0.18*2^18 -> 10000], pendientes 0/0.
pub fn rrt_tonescale(x: f64) -> f64 {
    // 6 coeficientes, 4 nudos por segmento: knot_coord escala x3.
    let c = Spline {
        coefs_low: [
            -4.0,
            -4.0,
            -3.1573765773,
            -0.4852499958,
            1.8477324706,
            1.8477324706,
        ],
        coefs_high: [-0.7185482425, 2.0810307172, 3.6681241237, 4.0, 4.0, 4.0],
        min: (0.18 * 2f64.powi(-15), 0.0001),
        mid: (0.18, 4.8),
        max: (0.18 * 2f64.powi(18), 10000.0),
        slope_low: 0.0,
        slope_high: 0.0,
    };
    segmented_spline(x, &c)
}

/// Curva tonal del ODT de 48 nits (spline c9): entrada OCES,
/// 4.8 -> 4.8 nits, máximo 48 nits, pendiente alta 0.04.
pub fn odt48_tonescale(x: f64) -> f64 {
    // 10 coeficientes, 8 nudos por segmento: knot_coord escala x7.
    let c = Spline {
        coefs_low: [
            -1.6989700043,
            -1.6989700043,
            -1.4779,
            -1.2291,
            -0.8648,
            -0.448,
            0.00518,
            0.4511080334,
            0.9113744414,
            0.9113744414,
        ],
        coefs_high: [
            0.5154386965,
            0.8470437783,
            1.1358,
            1.3802,
            1.5197,
            1.5985,
            1.6467,
            1.6746091357,
            1.6878733390,
            1.6878733390,
        ],
        min: (rrt_tonescale(0.18 * 2f64.powf(-6.5)), 0.02),
        mid: (rrt_tonescale(0.18), 4.8),
        max: (rrt_tonescale(0.18 * 2f64.powf(6.5)), 48.0),
        slope_low: 0.0,
        slope_high: 0.04,
    };
    segmented_spline(x, &c)
}

// --- Módulos del RRT (glow y red modifier, en AP0) ---

fn rgb_2_saturation(rgb: [f64; 3]) -> f64 {
    let mi = rgb.iter().copied().fold(f64::INFINITY, f64::min);
    let ma = rgb.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (ma.max(1e-10) - mi.max(1e-10)) / ma.max(1e-2)
}

fn rgb_2_yc(rgb: [f64; 3]) -> f64 {
    let (r, g, b) = (rgb[0], rgb[1], rgb[2]);
    let chroma = (b * (b - g) + g * (g - r) + r * (r - b)).max(0.0).sqrt();
    (r + g + b + 1.75 * chroma) / 3.0
}

fn glow_fwd(yc: f64, gain: f64, mid: f64) -> f64 {
    if yc <= 2.0 / 3.0 * mid {
        gain
    } else if yc >= 2.0 * mid {
        0.0
    } else {
        gain * (mid / yc - 0.5)
    }
}

fn rgb_2_hue(rgb: [f64; 3]) -> f64 {
    let hue = (3f64.sqrt() * (rgb[1] - rgb[2])).atan2(2.0 * rgb[0] - rgb[1] - rgb[2]);
    let deg = hue.to_degrees();
    if deg < 0.0 { deg + 360.0 } else { deg }
}

fn cubic_basis_shaper(x: f64, width: f64) -> f64 {
    let t = (1.0 - (2.0 * x / width).abs()).max(0.0);
    t * t * (3.0 - 2.0 * t)
}

/// RRT completo: AP0 escena-lineal -> OCES (AP0, escala de luminancia
/// de salida, gris medio 4.8). Glow + red modifier + AP0->AP1 +
/// desaturación 0.96 + spline c5 por canal + AP1->AP0.
pub fn rrt(aces_ap0: [f64; 3]) -> [f64; 3] {
    let mut aces = aces_ap0;
    let saturation = rgb_2_saturation(aces);
    // Glow (ganancia 0.05, centro 0.08).
    let added_glow = 1.0 + glow_fwd(rgb_2_yc(aces), 0.05 * saturation, 0.08);
    aces = aces.map(|v| v * added_glow);
    // Red modifier (escala 0.82, pivote 0.03, tono 0, ancho 135).
    let hue = rgb_2_hue(aces);
    let centered = if hue > 180.0 { hue - 360.0 } else { hue };
    let hue_weight = cubic_basis_shaper(centered, 135.0);
    aces[0] += hue_weight * saturation * (0.03 - aces[0]) * (1.0 - 0.82);
    // A AP1, sin negativos que el matriz vuelva positivos.
    let rgb_pre = mul_vec(&ap0_to_ap1(), aces.map(|v| v.max(0.0))).map(|v| v.clamp(0.0, 65504.0));
    let rgb_pre = mul_vec(&sat_matrix(0.96), rgb_pre);
    let rgb_post = rgb_pre.map(rrt_tonescale);
    mul_vec(&ap1_to_ap0(), rgb_post)
}

/// Adaptación Bradford entre blancos (D60 ACES -> D65 pantalla).
fn bradford(from_white: [f64; 2], to_white: [f64; 2]) -> Mat3 {
    const B: Mat3 = [
        [0.8951, 0.2664, -0.1614],
        [-0.7502, 1.7135, 0.0367],
        [0.0389, -0.0685, 1.0296],
    ];
    let xyz = |w: [f64; 2]| [w[0] / w[1], 1.0, (1.0 - w[0] - w[1]) / w[1]];
    let src = mul_vec(&B, xyz(from_white));
    let dst = mul_vec(&B, xyz(to_white));
    let d = [
        [dst[0] / src[0], 0.0, 0.0],
        [0.0, dst[1] / src[1], 0.0],
        [0.0, 0.0, dst[2] / src[2]],
    ];
    mul(&inverse(&B), &mul(&d, &B))
}

/// ODT de 48 nits + salida sRGB de pantalla: OCES -> AP1 -> spline
/// c9 -> CV lineal [0,1] (negro 0.02, blanco 48) -> desaturación
/// 0.93 -> XYZ -> oscuro-a-tenue (gamma 0.9811) -> Bradford
/// D60->D65 -> primarios sRGB -> EOTF inversa sRGB, acotado [0,1].
pub fn odt48_to_srgb_display(oces: [f64; 3]) -> [f64; 3] {
    let rgb_pre = mul_vec(&ap0_to_ap1(), oces);
    let linear_cv = rgb_pre.map(|v| ((odt48_tonescale(v) - 0.02) / (48.0 - 0.02)).clamp(0.0, 1.0));
    let linear_cv = mul_vec(&sat_matrix(0.93), linear_cv);
    let xyz = mul_vec(&ap1_to_xyz(), linear_cv);
    // Dark surround -> dim surround (gamma 0.9811 anclado en 0.18),
    // escalando por la luminancia para no teñir el neutro.
    let factor = (xyz[1].max(0.0) / 0.18).powf(0.9811 - 1.0);
    let xyz = xyz.map(|v| v * factor);
    let xyz = mul_vec(&bradford(ACES_WHITE, D65), xyz);
    let srgb_lin = mul_vec(&inverse(&npm(SRGB_PRIMARIES, D65)), xyz);
    srgb_lin.map(|v| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
    })
}

/// Cadena completa RRT + ODT48/sRGB: AP0 escena-lineal -> sRGB
/// codificado de pantalla en [0,1].
pub fn aces_ap0_to_srgb_display(aces_ap0: [f64; 3]) -> [f64; 3] {
    odt48_to_srgb_display(rrt(aces_ap0))
}

/// Aproximación ajustada de Narkowicz (2015) a la curva fílmica:
/// un canal, sin primarios ni RRT/ODT. NO es ACES; se nombra como
/// lo que es y queda para rutas baratas declaradas.
pub fn narkowicz_fitted(x: f64) -> f64 {
    let x = x.max(0.0);
    ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
}
