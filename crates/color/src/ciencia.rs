//! Ciencia de color de referencia (paquete A, 2026-12-30): álgebra
//! lineal f64 sobre la única implementación de matrices del crate
//! (`craft_full::spaces::{npm, mul, inverse, mul_vec}`), adaptación
//! cromática Bradford, CIE Lab, ΔE2000/ΔE76, PQ/HLG completos y un
//! subconjunto honesto de OpenColorIO (parser de `config.ocio` +
//! evaluador de transformaciones).
//!
//! Frontera declarada de OCIO: se parsean roles, espacios (nombre,
//! familia, alias, `isdata`), pantallas/vistas y transformaciones
//! `MatrixTransform`, `ExponentTransform`, `CDLTransform`,
//! `FileTransform` (.cube vía resolutor del llamador),
//! `GroupTransform` y `ColorSpaceTransform`. Construcciones YAML no
//! soportadas (anclas/alias, tags desconocidos, `LookTransform`,
//! `BuiltinTransform`…) se rechazan con error nombrado: nunca se
//! evalúa otra cosa en silencio. No es libOpenColorIO ni pretende
//! certificación OCIO; ACES verdadero vive en [`crate::aces`].

use crate::advanced::Lut3d;
use crate::craft_full::spaces::{Mat3, inverse, mul, mul_vec, npm};
use serde::Serialize;

// ------------------------------------------------------------ álgebra

/// Matriz RGB lineal → XYZ desde primarios xy y blanco xy (RP 177).
pub fn matriz_primarios_a_xyz(primarios: [[f64; 2]; 3], blanco: [f64; 2]) -> Mat3 {
    npm(primarios, blanco)
}

/// Conversión entre primarios con blancos posiblemente distintos:
/// XYZ + adaptación Bradford entre blancos. Sin adaptación si el
/// blanco coincide (misma matriz que el camino directo).
pub fn matriz_entre_primarios(
    src: [[f64; 2]; 3],
    blanco_src: [f64; 2],
    dst: [[f64; 2]; 3],
    blanco_dst: [f64; 2],
) -> Mat3 {
    let a_xyz = npm(src, blanco_src);
    let adaptada = if blanco_src == blanco_dst {
        a_xyz
    } else {
        mul(&adaptacion_bradford(blanco_src, blanco_dst), &a_xyz)
    };
    mul(&inverse(&npm(dst, blanco_dst)), &adaptada)
}

const BRADFORD: Mat3 = [
    [0.8951, 0.2664, -0.1614],
    [-0.7502, 1.7135, 0.0367],
    [0.0389, -0.0685, 1.0296],
];

fn xyz_de_xy(xy: [f64; 2]) -> [f64; 3] {
    [xy[0] / xy[1], 1.0, (1.0 - xy[0] - xy[1]) / xy[1]]
}

/// Adaptación cromática Bradford entre dos blancos xy (matriz XYZ→XYZ).
pub fn adaptacion_bradford(blanco_src: [f64; 2], blanco_dst: [f64; 2]) -> Mat3 {
    let rho_src = mul_vec(&BRADFORD, xyz_de_xy(blanco_src));
    let rho_dst = mul_vec(&BRADFORD, xyz_de_xy(blanco_dst));
    let escala: Mat3 = [
        [rho_dst[0] / rho_src[0], 0.0, 0.0],
        [0.0, rho_dst[1] / rho_src[1], 0.0],
        [0.0, 0.0, rho_dst[2] / rho_src[2]],
    ];
    mul(&inverse(&BRADFORD), &mul(&escala, &BRADFORD))
}

/// Blanco D65 en xy (primarios Rec.709/sRGB).
pub const BLANCO_D65_XY: [f64; 2] = [0.31271, 0.32902];
/// Primarios Rec.709 en xy.
pub const PRIMARIOS_709: [[f64; 2]; 3] = [[0.640, 0.330], [0.300, 0.600], [0.150, 0.060]];

/// Cromaticidad xy del locus planckiano a `kelvin` (Kim et al.,
/// la misma aproximación que usa `authority::WhitePoint`, dominio
/// 1667..=25000 K) con desplazamiento `tint_duv` perpendicular al
/// locus en CIE 1960 uv (positivo = hacia verde, como el slider
/// tint de los editores). Por debajo de 1667 K el polinomio de Kim
/// extrapola mal (a 1000 K daría x≈0,56 frente al x≈0,65 real), así
/// que 1000..1667 K interpola en mired (10⁶/K) entre el ancla
/// tabulada de 1000 K (0.6527, 0.3444) y el valor de Kim a 1667 K:
/// declarado, monótono y continuo en la frontera. Fuera de
/// 1000..=25000 K o con |tint_duv| > 0.05 devuelve `None`: el
/// llamador abstiene nombrado, nunca se extrapola en silencio.
pub fn xy_planckian(kelvin: f64, tint_duv: f64) -> Option<[f64; 2]> {
    if !kelvin.is_finite() || !(1000.0..=25000.0).contains(&kelvin) {
        return None;
    }
    if !tint_duv.is_finite() || !(-0.05..=0.05).contains(&tint_duv) {
        return None;
    }
    fn kim(t: f64) -> [f64; 2] {
        let x = if t <= 4000.0 {
            -0.2661239e9 / t.powi(3) - 0.2343580e6 / t.powi(2) + 0.8776956e3 / t + 0.179910
        } else {
            -3.0258469e9 / t.powi(3) + 2.1070379e6 / t.powi(2) + 0.2226347e3 / t + 0.240390
        };
        let y = if t <= 2222.0 {
            -1.1063814 * x.powi(3) - 1.34811020 * x * x + 2.18555832 * x - 0.20219683
        } else if t <= 4000.0 {
            -0.9549476 * x.powi(3) - 1.37418593 * x * x + 2.09137015 * x - 0.16748867
        } else {
            3.0817580 * x.powi(3) - 5.87338670 * x * x + 3.75112997 * x - 0.37001483
        };
        [x, y]
    }
    fn locus(t: f64) -> [f64; 2] {
        if t >= 1667.0 {
            kim(t)
        } else {
            // Interpolación en mired entre el ancla de 1000 K y Kim(1667).
            let ancla = [0.6527, 0.3444];
            let borde = kim(1667.0);
            let u = (1.0e6 / t - 1.0e6 / 1667.0) / (1000.0 - 1.0e6 / 1667.0);
            [
                borde[0] + (ancla[0] - borde[0]) * u,
                borde[1] + (ancla[1] - borde[1]) * u,
            ]
        }
    }
    let base = locus(kelvin);
    if tint_duv == 0.0 {
        return Some(base);
    }
    // Normal al locus en uv 1960, orientada a v creciente (verde).
    fn uv([x, y]: [f64; 2]) -> [f64; 2] {
        let d = -2.0 * x + 12.0 * y + 3.0;
        [4.0 * x / d, 6.0 * y / d]
    }
    let [u, v] = uv(base);
    let a = uv(locus((kelvin - 1.0).max(1000.0)));
    let b = uv(locus((kelvin + 1.0).min(25000.0)));
    let (du, dv) = (b[0] - a[0], b[1] - a[1]);
    let n = du.hypot(dv);
    if n == 0.0 || !n.is_finite() {
        return None;
    }
    let s = if -du >= 0.0 { 1.0 } else { -1.0 };
    let u = u + s * dv / n * tint_duv;
    let v = v - s * du / n * tint_duv;
    let k = 2.0 * u - 8.0 * v + 4.0;
    let xy = [3.0 * u / k, 2.0 * v / k];
    if xy.iter().all(|c| c.is_finite() && *c > 0.0) && xy[0] + xy[1] < 1.0 {
        Some(xy)
    } else {
        None
    }
}

/// Matriz 3×3 de balance de blancos por temperatura/tint en RGB
/// lineal Rec.709: adapta Bradford desde el blanco planckiano
/// (kelvin, tint_duv) hasta D65,
/// `M = npm(709,D65)⁻¹ · Bradford(xy→D65) · npm(709,D65)`, de modo
/// que un neutro iluminado a esa temperatura sale neutro D65 y un
/// neutro D65 con kelvin < 6500 sale más azul (semántica del
/// slider Temp: bajar = enfriar, subir = calentar). La matriz se
/// normaliza por la luma de su respuesta al neutro para no mover
/// la exposición. `None` fuera de dominio (ver `xy_planckian`).
pub fn matriz_balance_temperatura(kelvin: f64, tint_duv: f64) -> Option<[[f32; 3]; 3]> {
    let xy = xy_planckian(kelvin, tint_duv)?;
    let a_xyz = npm(PRIMARIOS_709, BLANCO_D65_XY);
    let m = mul(
        &inverse(&a_xyz),
        &mul(&adaptacion_bradford(xy, BLANCO_D65_XY), &a_xyz),
    );
    let neutro = mul_vec(&m, [1.0, 1.0, 1.0]);
    let luma = 0.2126 * neutro[0] + 0.7152 * neutro[1] + 0.0722 * neutro[2];
    if !luma.is_finite() || luma <= 0.0 {
        return None;
    }
    let mut salida = [[0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let v = m[i][j] / luma;
            if !v.is_finite() || v.abs() > 64.0 {
                return None;
            }
            salida[i][j] = v as f32;
        }
    }
    Some(salida)
}

pub fn determinante(m: &Mat3) -> f64 {
    let [[a, b, c], [d, e, f], [g, h, i]] = *m;
    a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
}

/// Inversa con abstención: `None` si singular o no finita.
pub fn inversa_segura(m: &Mat3) -> Option<Mat3> {
    if m.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    let det = determinante(m);
    if !det.is_finite() || det.abs() < 1e-15 {
        return None;
    }
    Some(inverse(m))
}

// ------------------------------------------------------------ Lab / ΔE

/// Blanco D65 en XYZ (Y=1).
pub const BLANCO_D65_XYZ: [f64; 3] = [0.95047, 1.0, 1.08883];
/// Blanco D50 en XYZ (Y=1).
pub const BLANCO_D50_XYZ: [f64; 3] = [0.96422, 1.0, 0.82521];

fn f_lab(t: f64) -> f64 {
    const D: f64 = 6.0 / 29.0;
    if t > D * D * D {
        t.cbrt()
    } else {
        t / (3.0 * D * D) + 4.0 / 29.0
    }
}

/// CIE L*a*b* desde XYZ con blanco de referencia declarado.
pub fn xyz_a_lab(xyz: [f64; 3], blanco: [f64; 3]) -> [f64; 3] {
    let (fx, fy, fz) = (
        f_lab(xyz[0] / blanco[0]),
        f_lab(xyz[1] / blanco[1]),
        f_lab(xyz[2] / blanco[2]),
    );
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// Inversa de [`xyz_a_lab`].
pub fn lab_a_xyz(lab: [f64; 3], blanco: [f64; 3]) -> [f64; 3] {
    const D: f64 = 6.0 / 29.0;
    let fy = (lab[0] + 16.0) / 116.0;
    let fx = fy + lab[1] / 500.0;
    let fz = fy - lab[2] / 200.0;
    let inv = |f: f64| {
        if f > D {
            f * f * f
        } else {
            3.0 * D * D * (f - 4.0 / 29.0)
        }
    };
    [
        blanco[0] * inv(fx),
        blanco[1] * inv(fy),
        blanco[2] * inv(fz),
    ]
}

/// ΔE*ab (CIE76) entre dos Lab del mismo blanco.
pub fn delta_e_76(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// ΔE2000 (CIEDE2000, factores paramétricos unitarios) entre dos Lab
/// del mismo blanco. Validado contra los pares publicados de
/// Sharma/Wu/Dalal (2005) en los tests; es la única implementación
/// del workspace (los llamadores de `linear-render` delegan aquí).
pub fn delta_e_2000(a: [f64; 3], b: [f64; 3]) -> f64 {
    let [l1, a1, b1] = a;
    let [l2, a2, b2] = b;
    let c1 = a1.hypot(b1);
    let c2 = a2.hypot(b2);
    let c_media = (c1 + c2) / 2.0;
    let ratio = |c: f64| {
        let t = (c / 25.0).powi(7);
        (t / (1.0 + t)).sqrt()
    };
    let g = 0.5 * (1.0 - ratio(c_media));
    let a1p = (1.0 + g) * a1;
    let a2p = (1.0 + g) * a2;
    let c1p = a1p.hypot(b1);
    let c2p = a2p.hypot(b2);
    let tono = |ap: f64, b: f64| {
        if ap == 0.0 && b == 0.0 {
            0.0
        } else {
            b.atan2(ap).to_degrees().rem_euclid(360.0)
        }
    };
    let (h1p, h2p) = (tono(a1p, b1), tono(a2p, b2));
    let dh = if c1p * c2p == 0.0 {
        0.0
    } else if (h2p - h1p).abs() <= 180.0 {
        h2p - h1p
    } else if h2p <= h1p {
        h2p - h1p + 360.0
    } else {
        h2p - h1p - 360.0
    };
    let h_media = if c1p * c2p == 0.0 {
        h1p + h2p
    } else if (h1p - h2p).abs() <= 180.0 {
        (h1p + h2p) / 2.0
    } else if h1p + h2p < 360.0 {
        (h1p + h2p + 360.0) / 2.0
    } else {
        (h1p + h2p - 360.0) / 2.0
    };
    let l_media = (l1 + l2) / 2.0;
    let c_media_p = (c1p + c2p) / 2.0;
    let cos = |grados: f64| grados.to_radians().cos();
    let t = 1.0 - 0.17 * cos(h_media - 30.0)
        + 0.24 * cos(2.0 * h_media)
        + 0.32 * cos(3.0 * h_media + 6.0)
        - 0.20 * cos(4.0 * h_media - 63.0);
    let sl = 1.0 + 0.015 * (l_media - 50.0).powi(2) / (20.0 + (l_media - 50.0).powi(2)).sqrt();
    let sc = 1.0 + 0.045 * c_media_p;
    let sh = 1.0 + 0.015 * c_media_p * t;
    let rt = -2.0
        * ratio(c_media_p)
        * (60.0 * (-((h_media - 275.0) / 25.0).powi(2)).exp())
            .to_radians()
            .sin();
    let dl = (l2 - l1) / sl;
    let dc = (c2p - c1p) / sc;
    let dh = 2.0 * (c1p * c2p).sqrt() * (dh / 2.0).to_radians().sin() / sh;
    (dl * dl + dc * dc + dh * dh + rt * dc * dh).max(0.0).sqrt()
}

// ------------------------------------------------------------ PQ / HLG

/// PQ (SMPTE ST 2084) señal 0..=1 → cd/m² absolutos.
pub fn pq_senal_a_nits(v: f64) -> f64 {
    f64::from(douno_nucleos::color::pq_eotf(v as f32))
}
/// PQ cd/m² → señal 0..=1.
pub fn pq_nits_a_senal(nits: f64) -> f64 {
    f64::from(douno_nucleos::color::pq_oetf(nits as f32))
}
/// HLG (BT.2100) luz de escena lineal → señal.
pub fn hlg_escena_a_senal(escena: f64) -> f64 {
    f64::from(douno_nucleos::color::hlg_oetf(escena as f32))
}
/// HLG señal → luz de escena lineal.
pub fn hlg_senal_a_escena(v: f64) -> f64 {
    f64::from(douno_nucleos::color::hlg_inversa_oetf(v as f32))
}

/// Gamma de sistema HLG para una pantalla de pico `pico_nits`
/// (BT.2100: γ = 1.2 + 0.42·log10(Lw/1000)).
pub fn hlg_gamma_sistema(pico_nits: f64) -> f64 {
    1.2 + 0.42 * (pico_nits.max(1.0) / 1000.0).log10()
}

/// OOTF HLG: luz de escena (primarios BT.2020) → luz de pantalla
/// normalizada al pico: `Fd = Lw · Ys^(γ−1) · Es`, con `Ys` la
/// luminancia de escena BT.2020. Devuelve fracción del pico.
pub fn hlg_ootf(escena_rgb: [f64; 3], pico_nits: f64) -> [f64; 3] {
    let ys = 0.2627 * escena_rgb[0] + 0.6780 * escena_rgb[1] + 0.0593 * escena_rgb[2];
    let gamma = hlg_gamma_sistema(pico_nits);
    let escala = if ys > 0.0 { ys.powf(gamma - 1.0) } else { 0.0 };
    escena_rgb.map(|v| v * escala)
}

// ------------------------------------------------------------ OCIO

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum TransformacionOcio {
    /// Matriz 4×4 (fila mayor) + offset RGBA; se evalúa RGB.
    Matriz {
        matriz: [f64; 16],
        offset: [f64; 4],
    },
    /// Exponente por canal RGBA (se evalúa RGB, signo preservado).
    Exponente {
        valor: [f64; 4],
    },
    /// ASC CDL: `(slope·in + offset)^power` + saturación Rec.709.
    Cdl {
        pendiente: [f64; 3],
        desplazamiento: [f64; 3],
        potencia: [f64; 3],
        saturacion: f64,
    },
    /// Archivo LUT (`.cube`); el contenido lo resuelve el llamador.
    Archivo {
        src: String,
        interpolacion: String,
    },
    Grupo(Vec<TransformacionOcio>),
    /// Conversión entre espacios nombrados de la misma config.
    Espacio {
        src: String,
        dst: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EspacioOcio {
    pub nombre: String,
    pub familia: Option<String>,
    pub alias: Vec<String>,
    pub es_datos: bool,
    /// Transformación hacia la referencia (scene-linear).
    pub desde_referencia: Option<TransformacionOcio>,
    /// Transformación desde la referencia (si la config la declara
    /// en vez de la inversa; OCIO admite una de las dos).
    pub hacia_referencia: Option<TransformacionOcio>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VistaOcio {
    pub nombre: String,
    pub espacio: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ConfigOcio {
    pub nombre: Option<String>,
    pub version: Option<String>,
    pub roles: Vec<(String, String)>,
    pub espacios: Vec<EspacioOcio>,
    pub pantallas: Vec<(String, Vec<VistaOcio>)>,
    pub pantallas_activas: Vec<String>,
    pub vistas_activas: Vec<String>,
}

impl ConfigOcio {
    pub fn espacio(&self, nombre_o_alias: &str) -> Option<&EspacioOcio> {
        self.espacios
            .iter()
            .find(|e| e.nombre == nombre_o_alias || e.alias.iter().any(|a| a == nombre_o_alias))
    }
    pub fn rol(&self, rol: &str) -> Option<&EspacioOcio> {
        let destino = self.roles.iter().find(|(r, _)| r == rol).map(|(_, d)| d)?;
        self.espacio(destino)
    }
    pub fn vista(&self, pantalla: &str, vista: &str) -> Option<&VistaOcio> {
        self.pantallas
            .iter()
            .find(|(p, _)| p == pantalla)
            .and_then(|(_, vistas)| vistas.iter().find(|v| v.nombre == vista))
    }

    /// Evalúa una transformación. `resolver` entrega el texto `.cube`
    /// de un `FileTransform` por su `src` (sin red ni disco aquí).
    pub fn evaluar(
        &self,
        transformacion: &TransformacionOcio,
        rgb: [f64; 3],
        resolver: &dyn Fn(&str) -> Option<String>,
    ) -> Result<[f64; 3], String> {
        self.evaluar_con_profundidad(transformacion, rgb, resolver, 0)
    }

    fn evaluar_con_profundidad(
        &self,
        t: &TransformacionOcio,
        rgb: [f64; 3],
        resolver: &dyn Fn(&str) -> Option<String>,
        profundidad: usize,
    ) -> Result<[f64; 3], String> {
        if profundidad > 16 {
            return Err("OCIO: recursión de transformaciones > 16".into());
        }
        match t {
            TransformacionOcio::Matriz { matriz, offset } => Ok(std::array::from_fn(|i| {
                matriz[i * 4] * rgb[0]
                    + matriz[i * 4 + 1] * rgb[1]
                    + matriz[i * 4 + 2] * rgb[2]
                    + matriz[i * 4 + 3]
                    + offset[i]
            })),
            TransformacionOcio::Exponente { valor } => Ok(std::array::from_fn(|i| {
                let v = rgb[i];
                v.signum() * v.abs().powf(valor[i])
            })),
            TransformacionOcio::Cdl {
                pendiente,
                desplazamiento,
                potencia,
                saturacion,
            } => {
                let mut out: [f64; 3] = std::array::from_fn(|i| {
                    let v = pendiente[i] * rgb[i] + desplazamiento[i];
                    v.signum() * v.abs().powf(potencia[i])
                });
                let luma = 0.2126 * out[0] + 0.7152 * out[1] + 0.0722 * out[2];
                for v in &mut out {
                    *v = luma + saturacion * (*v - luma);
                }
                Ok(out)
            }
            TransformacionOcio::Archivo { src, .. } => {
                let texto = resolver(src)
                    .ok_or_else(|| format!("OCIO: FileTransform sin resolver: {src}"))?;
                let lut =
                    Lut3d::parse(&texto).map_err(|e| format!("OCIO: LUT {src} inválida: {e}"))?;
                Ok(lut.sample(rgb.map(|v| v as f32)).map(f64::from))
            }
            TransformacionOcio::Grupo(hijos) => {
                let mut actual = rgb;
                for hijo in hijos {
                    actual =
                        self.evaluar_con_profundidad(hijo, actual, resolver, profundidad + 1)?;
                }
                Ok(actual)
            }
            TransformacionOcio::Espacio { src, dst } => {
                // src → referencia → dst, con las transformaciones
                // declaradas; sin inversa declarada se abstiene.
                let espacio_src = self
                    .espacio(src)
                    .ok_or_else(|| format!("OCIO: espacio src desconocido: {src}"))?;
                let espacio_dst = self
                    .espacio(dst)
                    .ok_or_else(|| format!("OCIO: espacio dst desconocido: {dst}"))?;
                let en_referencia = match &espacio_src.hacia_referencia {
                    Some(t) => self.evaluar_con_profundidad(t, rgb, resolver, profundidad + 1)?,
                    None => {
                        return Err(format!(
                            "OCIO: {src} no declara to_reference; inversa no inventada"
                        ));
                    }
                };
                match &espacio_dst.desde_referencia {
                    Some(t) => {
                        self.evaluar_con_profundidad(t, en_referencia, resolver, profundidad + 1)
                    }
                    None => Err(format!(
                        "OCIO: {dst} no declara from_reference; inversa no inventada"
                    )),
                }
            }
        }
    }
}

// -------------------------------------------------- parser OCIO (YAML subset)

#[derive(Clone, Debug, PartialEq)]
enum Yaml {
    Escalar(String),
    Lista(Vec<Yaml>),
    Mapa(Vec<(String, Yaml)>),
    Etiquetado(String, Box<Yaml>),
}

impl Yaml {
    fn mapa(&self) -> Option<&[(String, Yaml)]> {
        match self {
            Yaml::Mapa(m) => Some(m),
            Yaml::Etiquetado(_, inner) => inner.mapa(),
            _ => None,
        }
    }
    fn campo<'a>(&'a self, clave: &str) -> Option<&'a Yaml> {
        self.mapa()?
            .iter()
            .find(|(k, _)| k == clave)
            .map(|(_, v)| v)
    }
    fn escalar(&self) -> Option<&str> {
        match self {
            Yaml::Escalar(s) => Some(s.trim_matches(|c| c == '"' || c == '\'')),
            _ => None,
        }
    }
    fn lista(&self) -> Option<&[Yaml]> {
        match self {
            Yaml::Lista(l) => Some(l),
            _ => None,
        }
    }
    fn numeros(&self) -> Option<Vec<f64>> {
        self.lista()?
            .iter()
            .map(|v| v.escalar()?.parse::<f64>().ok())
            .collect()
    }
}

fn quitar_comentario(linea: &str) -> &str {
    let bytes = linea.as_bytes();
    let mut en_comillas = false;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'"' | b'\'' => en_comillas = !en_comillas,
            b'#' if !en_comillas && (i == 0 || bytes[i - 1] == b' ') => {
                return &linea[..i];
            }
            _ => {}
        }
    }
    linea
}

struct Flujo<'a> {
    texto: &'a [u8],
    pos: usize,
}

impl Flujo<'_> {
    fn saltar(&mut self) {
        while self.pos < self.texto.len() && self.texto[self.pos] == b' ' {
            self.pos += 1;
        }
    }
    fn valor(&mut self) -> Result<Yaml, String> {
        self.saltar();
        match self.texto.get(self.pos) {
            Some(b'[') => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.saltar();
                    if self.texto.get(self.pos) == Some(&b']') {
                        self.pos += 1;
                        return Ok(Yaml::Lista(items));
                    }
                    items.push(self.valor()?);
                    self.saltar();
                    match self.texto.get(self.pos) {
                        Some(b',') => self.pos += 1,
                        Some(b']') => {}
                        otro => {
                            return Err(format!("OCIO YAML flujo: esperaba , o ], vino {otro:?}"));
                        }
                    }
                }
            }
            Some(b'{') => {
                self.pos += 1;
                let mut pares = Vec::new();
                loop {
                    self.saltar();
                    if self.texto.get(self.pos) == Some(&b'}') {
                        self.pos += 1;
                        return Ok(Yaml::Mapa(pares));
                    }
                    let clave = match self.valor()? {
                        Yaml::Escalar(s) => s,
                        _ => return Err("OCIO YAML flujo: clave no escalar".into()),
                    };
                    self.saltar();
                    if self.texto.get(self.pos) != Some(&b':') {
                        return Err("OCIO YAML flujo: esperaba : en mapa".into());
                    }
                    self.pos += 1;
                    pares.push((clave, self.valor()?));
                    self.saltar();
                    match self.texto.get(self.pos) {
                        Some(b',') => self.pos += 1,
                        Some(b'}') => {}
                        otro => {
                            return Err(format!("OCIO YAML flujo: esperaba , o }}, vino {otro:?}"));
                        }
                    }
                }
            }
            Some(b'"') | Some(b'\'') => {
                let comilla = self.texto[self.pos];
                self.pos += 1;
                let inicio = self.pos;
                while self.pos < self.texto.len() && self.texto[self.pos] != comilla {
                    self.pos += 1;
                }
                let s = String::from_utf8_lossy(&self.texto[inicio..self.pos]).into_owned();
                self.pos += 1; // comilla de cierre (o fin)
                Ok(Yaml::Escalar(s))
            }
            Some(_) => {
                let inicio = self.pos;
                while self.pos < self.texto.len()
                    && !matches!(self.texto[self.pos], b',' | b']' | b'}' | b':')
                {
                    self.pos += 1;
                }
                // En mapas de flujo la clave termina en ':'; en listas
                // el escalar no contiene ':' salvo rutas: si el ':' no
                // va seguido de espacio ni fin, es parte del escalar.
                if self.texto.get(self.pos) == Some(&b':')
                    && !matches!(
                        self.texto.get(self.pos + 1),
                        None | Some(b' ') | Some(b',') | Some(b'}')
                    )
                {
                    while self.pos < self.texto.len()
                        && !matches!(self.texto[self.pos], b',' | b']' | b'}')
                    {
                        self.pos += 1;
                    }
                }
                Ok(Yaml::Escalar(
                    String::from_utf8_lossy(&self.texto[inicio..self.pos])
                        .trim()
                        .to_string(),
                ))
            }
            None => Err("OCIO YAML flujo: fin inesperado".into()),
        }
    }
}

fn parse_inline(texto: &str) -> Result<Yaml, String> {
    let texto = texto.trim();
    if texto.starts_with('&') || texto.starts_with('*') {
        return Err("OCIO YAML: anclas/alias no soportados (frontera declarada)".into());
    }
    if texto == "|" || texto == ">" || texto.starts_with("|-") || texto.starts_with(">-") {
        return Err("OCIO YAML: escalares de bloque no soportados".into());
    }
    if let Some(resto) = texto.strip_prefix("!<") {
        let fin = resto
            .find('>')
            .ok_or("OCIO YAML: etiqueta !<...> sin cerrar")?;
        let (tag, resto) = (&resto[..fin], resto[fin + 1..].trim());
        if resto.is_empty() {
            // El cuerpo viene en bloque indentado; lo resuelve el llamador.
            return Ok(Yaml::Etiquetado(
                tag.to_string(),
                Box::new(Yaml::Mapa(vec![])),
            ));
        }
        return Ok(Yaml::Etiquetado(
            tag.to_string(),
            Box::new(parse_inline(resto)?),
        ));
    }
    let mut flujo = Flujo {
        texto: texto.as_bytes(),
        pos: 0,
    };
    let valor = flujo.valor()?;
    flujo.saltar();
    if flujo.pos != texto.len() {
        return Err(format!("OCIO YAML: resto sin parsear en «{texto}»"));
    }
    Ok(valor)
}

type Linea = (usize, String);

fn es_clave_mapa(contenido: &str) -> Option<(&str, &str)> {
    // clave: valor | clave:  (la clave no lleva espacios salvo comillas)
    if contenido.starts_with("!<") {
        return None;
    }
    let pos = contenido.find(':')?;
    let (clave, resto) = (&contenido[..pos], &contenido[pos + 1..]);
    if clave.is_empty() || clave.contains(['[', ']', '{', '}', ',']) {
        return None;
    }
    if resto.is_empty() {
        Some((clave.trim(), ""))
    } else if let Some(valor) = resto.strip_prefix(' ') {
        Some((clave.trim(), valor.trim()))
    } else {
        None
    }
}

fn parse_nodo(lineas: &mut [Linea], i: &mut usize, indent: usize) -> Result<Yaml, String> {
    if *i >= lineas.len() || lineas[*i].0 < indent {
        return Ok(Yaml::Escalar(String::new()));
    }
    let contenido = lineas[*i].1.clone();
    if contenido == "-" || contenido.starts_with("- ") {
        let mut items = Vec::new();
        while *i < lineas.len()
            && lineas[*i].0 == indent
            && (lineas[*i].1 == "-" || lineas[*i].1.starts_with("- "))
        {
            let resto = lineas[*i].1[1..].trim_start().to_string();
            if resto.is_empty() {
                *i += 1;
                let siguiente = lineas.get(*i).map_or(indent + 1, |l| l.0);
                items.push(parse_nodo(lineas, i, siguiente.max(indent + 1))?);
            } else {
                // Reescribir la línea como nodo virtual indentado.
                lineas[*i] = (indent + 2, resto);
                items.push(parse_nodo(lineas, i, indent + 2)?);
            }
        }
        return Ok(Yaml::Lista(items));
    }
    if es_clave_mapa(&contenido).is_some() {
        let mut pares = Vec::new();
        while *i < lineas.len() && lineas[*i].0 == indent {
            let linea = lineas[*i].1.clone();
            let Some((clave, valor)) = es_clave_mapa(&linea) else {
                break;
            };
            let (clave, valor) = (clave.to_string(), valor.to_string());
            *i += 1;
            let nodo = if valor.is_empty() {
                match lineas.get(*i) {
                    Some((ind, _)) if *ind > indent => parse_nodo(lineas, i, *ind)?,
                    Some((ind, c)) if *ind == indent && (c == "-" || c.starts_with("- ")) => {
                        parse_nodo(lineas, i, indent)?
                    }
                    _ => Yaml::Escalar(String::new()),
                }
            } else {
                let inline = parse_inline(&valor)?;
                // Etiqueta sola con cuerpo en bloque (p. ej.
                // `from_reference: !<GroupTransform>` + children:).
                if let Yaml::Etiquetado(tag, cuerpo) = &inline
                    && matches!(&**cuerpo, Yaml::Mapa(m) if m.is_empty())
                    && lineas.get(*i).is_some_and(|(ind, _)| *ind > indent)
                {
                    let ind = lineas[*i].0;
                    let cuerpo = parse_nodo(lineas, i, ind)?;
                    Yaml::Etiquetado(tag.clone(), Box::new(cuerpo))
                } else {
                    inline
                }
            };
            pares.push((clave, nodo));
        }
        return Ok(Yaml::Mapa(pares));
    }
    // Escalar suelto o etiqueta con cuerpo en bloque.
    *i += 1;
    let inline = parse_inline(&contenido)?;
    if let Yaml::Etiquetado(tag, cuerpo) = &inline
        && matches!(&**cuerpo, Yaml::Mapa(m) if m.is_empty())
        && lineas
            .get(*i)
            .is_some_and(|(ind, c)| *ind > indent || (*ind == indent && es_clave_mapa(c).is_some()))
    {
        let ind = lineas[*i].0;
        let cuerpo = parse_nodo(lineas, i, ind)?;
        return Ok(Yaml::Etiquetado(tag.clone(), Box::new(cuerpo)));
    }
    Ok(inline)
}

fn transformacion_desde_yaml(yaml: &Yaml) -> Result<TransformacionOcio, String> {
    let Yaml::Etiquetado(tag, cuerpo) = yaml else {
        return Err("OCIO: transformación sin etiqueta !<...>".into());
    };
    if let Some(dir) = cuerpo.campo("direction").and_then(Yaml::escalar)
        && dir != "forward"
    {
        return Err(format!(
            "OCIO: direction {dir} no soportada (frontera declarada)"
        ));
    }
    let numeros = |clave: &str, n: usize| -> Result<Vec<f64>, String> {
        let v = cuerpo
            .campo(clave)
            .and_then(Yaml::numeros)
            .ok_or_else(|| format!("OCIO {tag}: falta {clave} numérico"))?;
        if v.len() != n {
            return Err(format!("OCIO {tag}: {clave} debe tener {n} valores"));
        }
        Ok(v)
    };
    match tag.as_str() {
        "MatrixTransform" => {
            let matriz = numeros("matrix", 16)?;
            let offset = match cuerpo.campo("offset") {
                Some(_) => numeros("offset", 4)?,
                None => vec![0.0; 4],
            };
            Ok(TransformacionOcio::Matriz {
                matriz: matriz.try_into().unwrap(),
                offset: offset.try_into().unwrap(),
            })
        }
        "ExponentTransform" => Ok(TransformacionOcio::Exponente {
            valor: numeros("value", 4)?.try_into().unwrap(),
        }),
        "CDLTransform" => Ok(TransformacionOcio::Cdl {
            pendiente: numeros("slope", 3)?.try_into().unwrap(),
            desplazamiento: numeros("offset", 3)?.try_into().unwrap(),
            potencia: numeros("power", 3)?.try_into().unwrap(),
            saturacion: cuerpo
                .campo("saturation")
                .and_then(Yaml::escalar)
                .map(|s| {
                    s.parse::<f64>()
                        .map_err(|_| "OCIO CDL: saturation no numérica")
                })
                .transpose()?
                .unwrap_or(1.0),
        }),
        "FileTransform" => Ok(TransformacionOcio::Archivo {
            src: cuerpo
                .campo("src")
                .and_then(Yaml::escalar)
                .ok_or("OCIO FileTransform: falta src")?
                .to_string(),
            interpolacion: cuerpo
                .campo("interpolation")
                .and_then(Yaml::escalar)
                .unwrap_or("linear")
                .to_string(),
        }),
        "GroupTransform" => {
            let hijos = cuerpo
                .campo("children")
                .and_then(Yaml::lista)
                .ok_or("OCIO GroupTransform: falta children")?;
            Ok(TransformacionOcio::Grupo(
                hijos
                    .iter()
                    .map(transformacion_desde_yaml)
                    .collect::<Result<_, _>>()?,
            ))
        }
        "ColorSpaceTransform" => Ok(TransformacionOcio::Espacio {
            src: cuerpo
                .campo("src")
                .and_then(Yaml::escalar)
                .ok_or("OCIO ColorSpaceTransform: falta src")?
                .to_string(),
            dst: cuerpo
                .campo("dst")
                .and_then(Yaml::escalar)
                .ok_or("OCIO ColorSpaceTransform: falta dst")?
                .to_string(),
        }),
        otro => Err(format!(
            "OCIO: transformación {otro} no soportada (frontera declarada)"
        )),
    }
}

/// Parsea un `config.ocio` (subconjunto declarado en el módulo).
pub fn parse_config_ocio(texto: &str) -> Result<ConfigOcio, String> {
    let mut lineas: Vec<Linea> = Vec::new();
    for cruda in texto.lines() {
        if cruda.contains('\t') {
            return Err("OCIO YAML: tabuladores no soportados".into());
        }
        let sin_comentario = quitar_comentario(cruda);
        let contenido = sin_comentario.trim();
        if contenido.is_empty() || contenido == "---" || contenido == "..." {
            continue;
        }
        let indent = sin_comentario.len() - sin_comentario.trim_start().len();
        lineas.push((indent, contenido.to_string()));
    }
    if lineas.is_empty() {
        return Err("OCIO: config vacía".into());
    }
    let indent0 = lineas[0].0;
    let mut i = 0;
    let raiz = parse_nodo(&mut lineas, &mut i, indent0)?;
    if i != lineas.len() {
        return Err(format!(
            "OCIO YAML: línea {} sin consumir: «{}»",
            i + 1,
            lineas[i].1
        ));
    }
    let mut config = ConfigOcio {
        nombre: raiz
            .campo("name")
            .and_then(Yaml::escalar)
            .map(str::to_string),
        version: raiz
            .campo("ocio_profile_version")
            .and_then(Yaml::escalar)
            .map(str::to_string),
        ..Default::default()
    };
    if let Some(roles) = raiz.campo("roles").and_then(Yaml::mapa) {
        for (rol, destino) in roles {
            if let Some(destino) = destino.escalar() {
                config.roles.push((rol.clone(), destino.to_string()));
            }
        }
    }
    if let Some(espacios) = raiz.campo("colorspaces").and_then(Yaml::lista) {
        for entrada in espacios {
            let Yaml::Etiquetado(tag, _) = entrada else {
                return Err("OCIO: colorspace sin etiqueta !<ColorSpace>".into());
            };
            if tag != "ColorSpace" {
                return Err(format!("OCIO: etiqueta {tag} en colorspaces"));
            }
            let nombre = entrada
                .campo("name")
                .and_then(Yaml::escalar)
                .ok_or("OCIO: colorspace sin name")?
                .to_string();
            config.espacios.push(EspacioOcio {
                nombre,
                familia: entrada
                    .campo("family")
                    .and_then(Yaml::escalar)
                    .map(str::to_string),
                alias: entrada
                    .campo("aliases")
                    .and_then(Yaml::lista)
                    .map(|l| {
                        l.iter()
                            .filter_map(|a| a.escalar().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default(),
                es_datos: entrada
                    .campo("isdata")
                    .and_then(Yaml::escalar)
                    .is_some_and(|v| v == "true"),
                desde_referencia: entrada
                    .campo("from_reference")
                    .map(transformacion_desde_yaml)
                    .transpose()?,
                hacia_referencia: entrada
                    .campo("to_reference")
                    .map(transformacion_desde_yaml)
                    .transpose()?,
            });
        }
    }
    if let Some(pantallas) = raiz.campo("displays").and_then(Yaml::mapa) {
        for (pantalla, vistas) in pantallas {
            let mut lista = Vec::new();
            if let Some(vistas) = vistas.lista() {
                for vista in vistas {
                    lista.push(VistaOcio {
                        nombre: vista
                            .campo("name")
                            .and_then(Yaml::escalar)
                            .ok_or("OCIO: vista sin name")?
                            .to_string(),
                        espacio: vista
                            .campo("colorspace")
                            .and_then(Yaml::escalar)
                            .ok_or("OCIO: vista sin colorspace")?
                            .to_string(),
                    });
                }
            }
            config.pantallas.push((pantalla.clone(), lista));
        }
    }
    let lista_texto = |clave: &str| -> Vec<String> {
        match raiz.campo(clave) {
            Some(Yaml::Lista(l)) => l
                .iter()
                .filter_map(|v| v.escalar().map(str::to_string))
                .collect(),
            Some(Yaml::Escalar(s)) => s.split(',').map(|v| v.trim().to_string()).collect(),
            _ => Vec::new(),
        }
    };
    config.pantallas_activas = lista_texto("active_displays");
    config.vistas_activas = lista_texto("active_views");
    Ok(config)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn delta_e_2000_pares_publicados() {
        // Sharma/Wu/Dalal (2005), tabla de pares de referencia.
        for (a, b, esperado) in [
            ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
            ([50.0, 3.1571, -77.2803], [50.0, 0.0, -82.7485], 2.8615),
            ([50.0, 2.8361, -74.0200], [50.0, 0.0, -82.7485], 3.4412),
            ([50.0, -1.3802, -84.2814], [50.0, 0.0, -82.7485], 1.0000),
            ([50.0, 0.0, 0.0], [50.0, -1.0, 2.0], 2.3669),
            ([50.0, 2.49, -0.001], [50.0, -2.49, 0.001], 7.1792),
        ] {
            let d = delta_e_2000(a, b);
            assert!(
                (d - esperado).abs() < 0.0001,
                "{a:?} {b:?}: {d} != {esperado}"
            );
            assert!((delta_e_2000(b, a) - d).abs() < 1e-10, "simetría");
        }
        assert_eq!(delta_e_2000([50.0, 0.0, 0.0], [50.0, 0.0, 0.0]), 0.0);
        assert!((delta_e_76([50.0, 0.0, 0.0], [53.0, 4.0, 0.0]) - 5.0).abs() < 1e-12);
    }

    #[test]
    fn lab_blanco_e_ida_y_vuelta() {
        let blanco = xyz_a_lab(BLANCO_D65_XYZ, BLANCO_D65_XYZ);
        assert!(
            (blanco[0] - 100.0).abs() < 1e-9 && blanco[1].abs() < 1e-9 && blanco[2].abs() < 1e-9
        );
        for xyz in [[0.2, 0.3, 0.1], [0.01, 0.005, 0.02], [0.9, 0.8, 0.7]] {
            let vuelta = lab_a_xyz(xyz_a_lab(xyz, BLANCO_D50_XYZ), BLANCO_D50_XYZ);
            assert!((0..3).all(|i| (xyz[i] - vuelta[i]).abs() < 1e-12));
        }
    }

    #[test]
    fn algebra_primarios_bradford_y_aces() {
        // Rec.709 D65 -> XYZ conocida (fila Y = coeficientes de luma).
        let m709 = matriz_primarios_a_xyz(
            [[0.640, 0.330], [0.300, 0.600], [0.150, 0.060]],
            [0.31271, 0.32902],
        );
        assert!((m709[1][0] - 0.2126).abs() < 0.001);
        assert!((m709[1][1] - 0.7152).abs() < 0.001);
        // Bradford lleva el blanco origen al destino.
        let adapt = adaptacion_bradford([0.31271, 0.32902], [0.34567, 0.35850]);
        let blanco = mul_vec(&adapt, BLANCO_D65_XYZ);
        let esperado = xyz_de_xy([0.34567, 0.35850]);
        assert!((0..3).all(|i| (blanco[i] - esperado[i]).abs() < 1e-4));
        // Ida y vuelta entre primarios con blancos distintos.
        let ida = matriz_entre_primarios(
            [[0.640, 0.330], [0.300, 0.600], [0.150, 0.060]],
            [0.31271, 0.32902],
            [[0.713, 0.293], [0.165, 0.830], [0.128, 0.044]],
            crate::aces::ACES_WHITE,
        );
        let vuelta = inversa_segura(&ida).unwrap();
        let x = [0.2, 0.4, 0.6];
        let y = mul_vec(&vuelta, mul_vec(&ida, x));
        assert!((0..3).all(|i| (x[i] - y[i]).abs() < 1e-12));
        // Consistencia con el módulo ACES (única derivación RP 177).
        let ap1 = matriz_primarios_a_xyz(crate::aces::AP1_PRIMARIES, crate::aces::ACES_WHITE);
        assert_eq!(ap1, crate::aces::ap1_to_xyz());
        assert!(inversa_segura(&[[0.0; 3]; 3]).is_none());
    }

    #[test]
    fn temperatura_bradford_neutraliza_y_enfria() {
        // Locus: 6500 K cerca de D65, 3200 K cálido, 1000 K el ancla.
        let xy65 = xy_planckian(6500.0, 0.0).unwrap();
        assert!((xy65[0] - 0.3135).abs() < 0.002, "{xy65:?}");
        let xy32 = xy_planckian(3200.0, 0.0).unwrap();
        assert!(xy32[0] > 0.42 && xy32[1] > 0.39, "{xy32:?}");
        assert_eq!(xy_planckian(1000.0, 0.0).unwrap(), [0.6527, 0.3444]);
        // Continuidad en la frontera Kim/mired y monotonía en x.
        let (a, b) = (
            xy_planckian(1666.0, 0.0).unwrap(),
            xy_planckian(1667.0, 0.0).unwrap(),
        );
        assert!((a[0] - b[0]).abs() < 0.001 && (a[1] - b[1]).abs() < 0.001);
        assert!(xy_planckian(999.0, 0.0).is_none());
        assert!(xy_planckian(6500.0, 0.06).is_none());
        // Tint positivo desplaza el blanco hacia verde (y sube).
        assert!(xy_planckian(6500.0, 0.01).unwrap()[1] > xy65[1]);
        assert!(xy_planckian(6500.0, -0.01).unwrap()[1] < xy65[1]);

        let aplicar = |m: [[f32; 3]; 3], x: [f64; 3]| {
            [0, 1, 2].map(|i| (0..3).map(|j| f64::from(m[i][j]) * x[j]).sum::<f64>())
        };
        // Un neutro iluminado a 3200 K (su RGB 709/D65 es el blanco
        // planckiano) sale neutro tras la matriz: Bradford de verdad.
        let m32 = matriz_balance_temperatura(3200.0, 0.0).unwrap();
        let a_xyz = npm(PRIMARIOS_709, BLANCO_D65_XY);
        let neutro3200 = mul_vec(&inverse(&a_xyz), xyz_de_xy(xy32));
        let corregido = aplicar(m32, neutro3200);
        let escala = corregido[1];
        for c in corregido {
            assert!((c / escala - 1.0).abs() < 0.01, "{corregido:?}");
        }
        // Semántica slider sobre neutro D65: 3200 enfría (B>R),
        // 10000 calienta (R>B), 6500 casi identidad; luma neutra = 1.
        let frio = aplicar(m32, [1.0, 1.0, 1.0]);
        assert!(frio[2] > frio[0] + 0.2, "{frio:?}");
        let calido = aplicar(
            matriz_balance_temperatura(10000.0, 0.0).unwrap(),
            [1.0, 1.0, 1.0],
        );
        assert!(calido[0] > calido[2] + 0.1, "{calido:?}");
        let casi = aplicar(
            matriz_balance_temperatura(6500.0, 0.0).unwrap(),
            [1.0, 1.0, 1.0],
        );
        assert!(casi.iter().all(|c| (c - 1.0).abs() < 0.05), "{casi:?}");
        for neutro in [frio, calido, casi] {
            let luma = 0.2126 * neutro[0] + 0.7152 * neutro[1] + 0.0722 * neutro[2];
            assert!((luma - 1.0).abs() < 1e-5, "luma {luma}");
        }
        // Tint positivo quita verde al neutro (compensa el blanco verde).
        let con_tint = aplicar(
            matriz_balance_temperatura(6500.0, 0.02).unwrap(),
            [1.0, 1.0, 1.0],
        );
        assert!(con_tint[1] < casi[1] - 0.02, "{con_tint:?} vs {casi:?}");
        assert!(matriz_balance_temperatura(500.0, 0.0).is_none());
    }

    #[test]
    fn pq_hlg_anclas_y_ootf() {
        assert!((pq_senal_a_nits(1.0) - 10_000.0).abs() < 1.0);
        assert!((pq_nits_a_senal(1000.0) - 0.7518).abs() < 0.001);
        assert!((pq_senal_a_nits(pq_nits_a_senal(203.0)) - 203.0).abs() < 0.5);
        assert!((hlg_senal_a_escena(0.75) - 0.2649).abs() < 0.001);
        assert!((hlg_escena_a_senal(hlg_senal_a_escena(0.75)) - 0.75).abs() < 1e-5);
        assert!((hlg_gamma_sistema(1000.0) - 1.2).abs() < 1e-12);
        // Gris de escena 0.75 en pantalla 1000 nits: Ys^(γ-1) = 0.75^0.2.
        let pantalla = hlg_ootf([0.75; 3], 1000.0);
        assert!((pantalla[0] - 0.75 * 0.75f64.powf(0.2)).abs() < 1e-9);
        assert_eq!(hlg_ootf([0.0; 3], 1000.0), [0.0; 3]);
    }

    const CONFIG: &str = r#"
ocio_profile_version: 2.1
name: EdiT ACES de prueba
roles:
  scene_linear: ACEScg
  default: ACEScg
  color_picking: sRGB - Display
colorspaces:
  - !<ColorSpace>
    name: ACEScg
    family: ACES
    aliases: [acescg, lin_ap1]
    bitdepth: 32f
    isdata: false
    to_reference: !<MatrixTransform> {matrix: [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]}
  - !<ColorSpace>
    name: sRGB - Display
    family: Display
    bitdepth: 8ui
    from_reference: !<GroupTransform>
      children:
        - !<MatrixTransform>
          matrix: [2, 0, 0, 0, 0, 2, 0, 0, 0, 0, 2, 0, 0, 0, 0, 1]
          offset: [0.1, 0, 0, 0]
        - !<ExponentTransform> {value: [0.5, 0.5, 0.5, 1]}
  - !<ColorSpace>
    name: Grade CDL
    from_reference: !<CDLTransform>
      slope: [1.1, 1, 0.9]
      offset: [0.01, 0, -0.01]
      power: [1, 1, 1]
      saturation: 0.5
  - !<ColorSpace>
    name: Con LUT
    from_reference: !<FileTransform> {src: identidad.cube, interpolation: tetrahedral}
displays:
  sRGB:
    - !<View> {name: ACES 1.0 SDR, colorspace: sRGB - Display}
active_displays: [sRGB]
active_views: [ACES 1.0 SDR]
"#;

    #[test]
    fn ocio_parsea_resuelve_y_evalua() {
        let config = parse_config_ocio(CONFIG).unwrap();
        assert_eq!(config.nombre.as_deref(), Some("EdiT ACES de prueba"));
        assert_eq!(config.espacios.len(), 4);
        assert_eq!(config.rol("scene_linear").unwrap().nombre, "ACEScg");
        assert_eq!(config.espacio("lin_ap1").unwrap().nombre, "ACEScg");
        assert_eq!(
            config.vista("sRGB", "ACES 1.0 SDR").unwrap().espacio,
            "sRGB - Display"
        );
        assert_eq!(config.pantallas_activas, ["sRGB"]);
        let sin_archivos = |_: &str| None;
        // Grupo matriz+exponente: (2·0.18+0.1)^0.5 en R, (2·0.18)^0.5 en G.
        let t = config
            .espacio("sRGB - Display")
            .unwrap()
            .desde_referencia
            .clone()
            .unwrap();
        let y = config.evaluar(&t, [0.18; 3], &sin_archivos).unwrap();
        assert!((y[0] - 0.46f64.sqrt()).abs() < 1e-12);
        assert!((y[1] - 0.36f64.sqrt()).abs() < 1e-12);
        // CDL con saturación 0.5 sobre gris: queda gris.
        let t = config
            .espacio("Grade CDL")
            .unwrap()
            .desde_referencia
            .clone()
            .unwrap();
        let y = config.evaluar(&t, [0.5; 3], &sin_archivos).unwrap();
        let luma = 0.2126 * y[0] + 0.7152 * y[1] + 0.0722 * y[2];
        assert!(y.iter().all(|v| (v - luma).abs() < 0.035));
        assert!((y[1] - 0.5).abs() < 0.01, "canal neutro casi intacto");
        // FileTransform con LUT identidad resuelta por el llamador.
        let identidad = {
            let mut s = String::from("LUT_3D_SIZE 2\n");
            for b in 0..2 {
                for g in 0..2 {
                    for r in 0..2 {
                        s += &format!("{r} {g} {b}\n");
                    }
                }
            }
            s
        };
        let t = config
            .espacio("Con LUT")
            .unwrap()
            .desde_referencia
            .clone()
            .unwrap();
        let y = config
            .evaluar(&t, [0.2, 0.7, 0.3], &|src| {
                (src == "identidad.cube").then(|| identidad.clone())
            })
            .unwrap();
        assert!((0..3).all(|i| (y[i] - [0.2, 0.7, 0.3][i]).abs() < 1e-6));
        // Sin resolver: error nombrado, no identidad silenciosa.
        assert!(config.evaluar(&t, [0.2; 3], &sin_archivos).is_err());
        // ColorSpaceTransform ACEScg -> sRGB usando lo declarado.
        let conversion = TransformacionOcio::Espacio {
            src: "ACEScg".into(),
            dst: "sRGB - Display".into(),
        };
        let y = config
            .evaluar(&conversion, [0.18; 3], &sin_archivos)
            .unwrap();
        assert!((y[0] - 0.46f64.sqrt()).abs() < 1e-12);
        // Inversa no declarada: abstención.
        let inversa = TransformacionOcio::Espacio {
            src: "sRGB - Display".into(),
            dst: "ACEScg".into(),
        };
        assert!(config.evaluar(&inversa, [0.18; 3], &sin_archivos).is_err());
    }

    #[test]
    fn ocio_rechaza_fuera_de_frontera() {
        let look = CONFIG.replace("CDLTransform", "LookTransform");
        assert!(
            parse_config_ocio(&look)
                .unwrap_err()
                .contains("LookTransform")
        );
        let ancla = "name: &x prueba\nroles:\n  default: *x\n";
        assert!(parse_config_ocio(ancla).is_err());
        assert!(parse_config_ocio("").is_err());
        let direccion = CONFIG.replace(
            "slope: [1.1, 1, 0.9]",
            "direction: inverse\n      slope: [1.1, 1, 0.9]",
        );
        assert!(
            parse_config_ocio(&direccion)
                .unwrap_err()
                .contains("direction")
        );
    }
}
