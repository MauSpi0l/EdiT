//! Validación evolutiva del pipeline de color ACES/OCIO (paquete 2).
//!
//! Sobre [`crate::ciencia`] (Lab, ΔE2000, Bradford, OCIO) y
//! [`crate::aces`] (AP0/AP1, RRT, ODT48/sRGB) existentes — sin
//! reimplementar ninguna de las dos — este módulo añade la capa que
//! faltaba para evolucionar el pipeline con evidencia:
//!
//! 1. **ΔE2000 por etapa**: cada etapa (entrada AP0, AP0→AP1, OCIO
//!    opcional sobre AP1, RRT→OCES, ODT→sRGB) se compara contra la
//!    misma etapa en precisión de referencia f64. No se compara contra
//!    la entrada: el RRT/ODT cambia el color a propósito (tonemapping)
//!    y eso no es error. Lo que se mide es el error que introduce la
//!    ruta candidata (f32, FP16 real de [`crate::half`], salida 8 bit)
//!    frente a la referencia, etapa a etapa, en Lab D65 (adaptación
//!    Bradford D60→D65 cuando la etapa vive en blanco ACES).
//! 2. **Presupuesto de error con abstención nombrada**: si alguna
//!    etapa supera el presupuesto (máximo o media), si el total RSS
//!    lo supera, si la entrada no es finita o si OCIO no puede
//!    evaluarse, se devuelve [`AbstencionColor`] con la etapa y los
//!    números. Nunca se degrada en silencio ni se salta una etapa.
//! 3. **Equivalencia preview/export medida**: preview (FP16 por etapa
//!    + salida 8 bit) contra export (f64) sobre la misma carta de
//!    muestras, con ΔE2000 final máximo/medio/p95, diferencia máxima
//!    de canal e identidad bit a bit declarada como booleano medido,
//!    no asumido. Misma precisión en ambas rutas ⇒ ΔE = 0 exacto.
//!
//! Determinista y sin IA: misma carta y mismos parámetros → mismo
//! informe, bit a bit. La carta de referencia es sintética y se
//! declara como tal; no sustituye material real de cámara.

use crate::aces::{
    ACES_WHITE, ap0_rgb_to_ap1, ap0_to_xyz, ap1_rgb_to_ap0, ap1_to_xyz, odt48_to_srgb_display, rrt,
};
use crate::ciencia::{
    BLANCO_D65_XYZ, ConfigOcio, TransformacionOcio, adaptacion_bradford, delta_e_2000,
    matriz_primarios_a_xyz, xyz_a_lab,
};
use crate::craft_full::spaces::mul_vec;
use crate::half::F16;
use serde::Serialize;
use std::fmt;

/// Primarios sRGB (IEC 61966-2-1) y blanco D65, para llevar la salida
/// codificada del ODT a XYZ/Lab al medir ΔE.
const SRGB_PRIMARIOS: [[f64; 2]; 3] = [[0.640, 0.330], [0.300, 0.600], [0.150, 0.060]];
const D65_XY: [f64; 2] = [0.31271, 0.32902];

/// Precisión de la ruta candidata. La referencia es siempre f64.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Precision {
    /// Referencia: sin cuantización (ΔE = 0 por construcción, medido).
    F64,
    /// Cuantización a f32 a la salida de cada etapa.
    F32,
    /// Cuantización a FP16 real (binary16) a la salida de cada etapa,
    /// como el buffer de preview de 8 B/px RGBA.
    Fp16,
}

impl Precision {
    fn cuantizar(self, rgb: [f64; 3]) -> [f64; 3] {
        match self {
            Precision::F64 => rgb,
            Precision::F32 => rgb.map(|v| f64::from(v as f32)),
            Precision::Fp16 => rgb.map(|v| f64::from(F16::from_f32(v as f32).to_f32())),
        }
    }
}

/// Presupuesto de error ΔE2000. Todos los límites deben ser finitos y
/// positivos; si no, abstención nombrada (un presupuesto inválido no
/// se interpreta como «sin límite»).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PresupuestoError {
    /// ΔE2000 máximo admisible en cualquier muestra de una etapa.
    pub max_por_etapa: f64,
    /// ΔE2000 medio admisible por etapa.
    pub media_por_etapa: f64,
    /// Total admisible: raíz de la suma de cuadrados de los máximos
    /// por etapa (RSS, declarado; no es la suma lineal).
    pub max_total_rss: f64,
}

impl Default for PresupuestoError {
    /// ΔE2000 ≈ 1 es el umbral clásico de diferencia apenas
    /// perceptible; el defecto exige estar por debajo en cada etapa.
    fn default() -> Self {
        Self {
            max_por_etapa: 1.0,
            media_por_etapa: 0.5,
            max_total_rss: 2.0,
        }
    }
}

impl PresupuestoError {
    fn validar(&self) -> Result<(), AbstencionColor> {
        for (nombre, v) in [
            ("max_por_etapa", self.max_por_etapa),
            ("media_por_etapa", self.media_por_etapa),
            ("max_total_rss", self.max_total_rss),
        ] {
            if !v.is_finite() || v <= 0.0 {
                return Err(AbstencionColor::PresupuestoInvalido {
                    campo: nombre,
                    valor: v,
                });
            }
        }
        Ok(())
    }
}

/// Abstención nombrada de la validación: qué etapa, qué muestra y
/// qué números. El llamador decide; aquí no se corrige en silencio.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum AbstencionColor {
    SinMuestras,
    PresupuestoInvalido {
        campo: &'static str,
        valor: f64,
    },
    EntradaNoFinita {
        muestra: String,
    },
    SalidaNoFinita {
        etapa: String,
        muestra: String,
    },
    /// OCIO no pudo evaluarse (p. ej. FileTransform sin resolver o
    /// espacio sin inversa declarada): se propaga el error de
    /// [`crate::ciencia`], no se omite la etapa.
    OcioNoEvaluable {
        detalle: String,
    },
    PresupuestoExcedido {
        etapa: String,
        delta_e_max: f64,
        delta_e_media: f64,
        peor_muestra: String,
        max_por_etapa: f64,
        media_por_etapa: f64,
    },
    TotalExcedido {
        total_rss: f64,
        max_total_rss: f64,
    },
    EquivalenciaExcedida {
        delta_e_max: f64,
        delta_e_media: f64,
        peor_muestra: String,
        limite: f64,
    },
}

impl fmt::Display for AbstencionColor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SinMuestras => write!(f, "validación de color: carta de muestras vacía"),
            Self::PresupuestoInvalido { campo, valor } => {
                write!(
                    f,
                    "validación de color: presupuesto {campo}={valor} no finito o ≤ 0"
                )
            }
            Self::EntradaNoFinita { muestra } => {
                write!(
                    f,
                    "validación de color: muestra «{muestra}» con componente no finita"
                )
            }
            Self::SalidaNoFinita { etapa, muestra } => {
                write!(
                    f,
                    "validación de color: salida no finita en etapa {etapa}, muestra «{muestra}»"
                )
            }
            Self::OcioNoEvaluable { detalle } => {
                write!(f, "validación de color: OCIO no evaluable: {detalle}")
            }
            Self::PresupuestoExcedido {
                etapa,
                delta_e_max,
                delta_e_media,
                peor_muestra,
                max_por_etapa,
                media_por_etapa,
            } => write!(
                f,
                "validación de color: etapa {etapa} excede presupuesto (ΔE max {delta_e_max:.4} > {max_por_etapa}, media {delta_e_media:.4} vs {media_por_etapa}, peor «{peor_muestra}»)"
            ),
            Self::TotalExcedido {
                total_rss,
                max_total_rss,
            } => {
                write!(
                    f,
                    "validación de color: total RSS {total_rss:.4} > presupuesto {max_total_rss}"
                )
            }
            Self::EquivalenciaExcedida {
                delta_e_max,
                delta_e_media,
                peor_muestra,
                limite,
            } => write!(
                f,
                "equivalencia preview/export excedida: ΔE max {delta_e_max:.4} (media {delta_e_media:.4}, peor «{peor_muestra}») > límite {limite}"
            ),
        }
    }
}

impl std::error::Error for AbstencionColor {}

/// Muestra de la carta: nombre + RGB AP0 escena-lineal (gris medio
/// 0.18). Componentes negativas se admiten (fuera de gama AP1/sRGB
/// es material real); no finitas, no.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MuestraColor {
    pub nombre: String,
    pub ap0: [f64; 3],
}

/// Carta sintética determinista: neutros por exposición, primarios y
/// secundarios AP1 a varias exposiciones llevados a AP0, y tonos
/// medios desaturados. Declarada sintética: sirve para medir error
/// de ruta, no para certificar color de cámara.
pub fn carta_referencia() -> Vec<MuestraColor> {
    let mut carta = Vec::new();
    for ev in -6..=6 {
        let v = 0.18 * 2f64.powi(ev);
        carta.push(MuestraColor {
            nombre: format!("neutro_ev{ev:+}"),
            ap0: [v; 3],
        });
    }
    let bases: [(&str, [f64; 3]); 9] = [
        ("rojo_ap1", [1.0, 0.0, 0.0]),
        ("verde_ap1", [0.0, 1.0, 0.0]),
        ("azul_ap1", [0.0, 0.0, 1.0]),
        ("cian_ap1", [0.0, 1.0, 1.0]),
        ("magenta_ap1", [1.0, 0.0, 1.0]),
        ("amarillo_ap1", [1.0, 1.0, 0.0]),
        ("piel_clara_ap1", [0.45, 0.30, 0.22]),
        ("piel_media_ap1", [0.28, 0.17, 0.12]),
        ("follaje_ap1", [0.08, 0.22, 0.05]),
    ];
    for (nombre, ap1) in bases {
        for ev in [-2, 0, 2] {
            let escala = 2f64.powi(ev);
            let ap0 = ap1_rgb_to_ap0(ap1.map(|v| v * escala));
            carta.push(MuestraColor {
                nombre: format!("{nombre}_ev{ev:+}"),
                ap0,
            });
        }
    }
    carta
}

/// Informe de una etapa: ΔE2000 candidato vs referencia f64.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InformeEtapa {
    pub etapa: String,
    pub delta_e_max: f64,
    pub delta_e_media: f64,
    pub delta_e_p95: f64,
    pub peor_muestra: String,
}

/// Informe completo del pipeline validado.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InformeValidacion {
    pub precision_candidata: Precision,
    pub con_ocio: bool,
    pub muestras: usize,
    pub etapas: Vec<InformeEtapa>,
    /// RSS de los máximos por etapa (ver [`PresupuestoError`]).
    pub total_rss: f64,
    /// Salida sRGB codificada de la ruta candidata, por muestra.
    pub salida_srgb: Vec<[f64; 3]>,
}

/// Equivalencia preview/export medida sobre la misma carta.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InformeEquivalencia {
    pub muestras: usize,
    pub delta_e_max: f64,
    pub delta_e_media: f64,
    pub delta_e_p95: f64,
    pub peor_muestra: String,
    /// Diferencia máxima de canal sRGB codificado (0..=1).
    pub diferencia_canal_max: f64,
    /// Identidad bit a bit de las salidas, medida (no asumida).
    pub identico_bit_a_bit: bool,
}

fn p95(valores: &[f64]) -> f64 {
    if valores.is_empty() {
        return 0.0;
    }
    let mut ordenados = valores.to_vec();
    ordenados.sort_by(f64::total_cmp);
    let idx = ((ordenados.len() as f64 * 0.95).ceil() as usize).clamp(1, ordenados.len()) - 1;
    ordenados[idx]
}

/// Lab D65 desde XYZ en blanco ACES (D60), adaptando Bradford.
fn lab_desde_xyz_aces(xyz: [f64; 3]) -> [f64; 3] {
    let adaptada = mul_vec(&adaptacion_bradford(ACES_WHITE, D65_XY), xyz);
    xyz_a_lab(adaptada, BLANCO_D65_XYZ)
}

fn lab_ap0(rgb: [f64; 3]) -> [f64; 3] {
    lab_desde_xyz_aces(mul_vec(&ap0_to_xyz(), rgb))
}
fn lab_ap1(rgb: [f64; 3]) -> [f64; 3] {
    lab_desde_xyz_aces(mul_vec(&ap1_to_xyz(), rgb))
}
/// OCES: escala de luminancia de salida (gris medio 4.8). Se
/// normaliza para que el gris medio caiga en Y=0.18 como en escena,
/// declarado para que el ΔE sea comparable entre etapas.
fn lab_oces(oces_ap0: [f64; 3]) -> [f64; 3] {
    let xyz = mul_vec(&ap0_to_xyz(), oces_ap0);
    lab_desde_xyz_aces(xyz.map(|v| v * (0.18 / 4.8)))
}
fn lab_srgb_codificado(rgb: [f64; 3]) -> [f64; 3] {
    let lineal = rgb.map(|v| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    let xyz = mul_vec(&matriz_primarios_a_xyz(SRGB_PRIMARIOS, D65_XY), lineal);
    xyz_a_lab(xyz, BLANCO_D65_XYZ)
}

/// Una etapa evaluada para toda la carta en ambas rutas.
struct EtapaEvaluada {
    nombre: &'static str,
    lab_referencia: Vec<[f64; 3]>,
    lab_candidata: Vec<[f64; 3]>,
}

type EtapasLab = Vec<(&'static str, Vec<[f64; 3]>)>;

/// Ejecuta el pipeline en una precisión y devuelve las etapas en Lab
/// más la salida sRGB. Con `salida_8bit`, la salida final se
/// cuantiza a 8 bit (ruta preview de pantalla).
fn ejecutar_pipeline(
    muestras: &[MuestraColor],
    precision: Precision,
    ocio: Option<(&ConfigOcio, &TransformacionOcio)>,
    resolver: &dyn Fn(&str) -> Option<String>,
    salida_8bit: bool,
) -> Result<(EtapasLab, Vec<[f64; 3]>), AbstencionColor> {
    let n = muestras.len();
    let mut etapa_entrada = Vec::with_capacity(n);
    let mut etapa_ap1 = Vec::with_capacity(n);
    let mut etapa_ocio = Vec::with_capacity(n);
    let mut etapa_oces = Vec::with_capacity(n);
    let mut etapa_srgb = Vec::with_capacity(n);
    let mut salida = Vec::with_capacity(n);
    for muestra in muestras {
        let entrada = precision.cuantizar(muestra.ap0);
        etapa_entrada.push(lab_ap0(entrada));
        let ap1 = precision.cuantizar(ap0_rgb_to_ap1(entrada));
        etapa_ap1.push(lab_ap1(ap1));
        // OCIO trabaja sobre AP1 (espacio de trabajo declarado) y se
        // vuelve a AP0 para el RRT, que es su entrada especificada.
        let ap1_tras_ocio = match ocio {
            Some((config, transformacion)) => {
                let evaluado = config
                    .evaluar(transformacion, ap1, resolver)
                    .map_err(|detalle| AbstencionColor::OcioNoEvaluable { detalle })?;
                precision.cuantizar(evaluado)
            }
            None => ap1,
        };
        if ocio.is_some() {
            etapa_ocio.push(lab_ap1(ap1_tras_ocio));
        }
        let ap0_tras_ocio = ap1_rgb_to_ap0(ap1_tras_ocio);
        let oces = precision.cuantizar(rrt(ap0_tras_ocio));
        etapa_oces.push(lab_oces(oces));
        let mut srgb = precision.cuantizar(odt48_to_srgb_display(oces));
        if salida_8bit {
            srgb = srgb.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() / 255.0);
        }
        etapa_srgb.push(lab_srgb_codificado(srgb));
        salida.push(srgb);
    }
    let mut etapas = vec![("entrada_ap0", etapa_entrada), ("ap0_a_ap1", etapa_ap1)];
    if ocio.is_some() {
        etapas.push(("ocio_sobre_ap1", etapa_ocio));
    }
    etapas.push(("rrt_oces", etapa_oces));
    etapas.push(("odt_srgb", etapa_srgb));
    Ok((etapas, salida))
}

fn comprobar_muestras(muestras: &[MuestraColor]) -> Result<(), AbstencionColor> {
    if muestras.is_empty() {
        return Err(AbstencionColor::SinMuestras);
    }
    for m in muestras {
        if m.ap0.iter().any(|v| !v.is_finite()) {
            return Err(AbstencionColor::EntradaNoFinita {
                muestra: m.nombre.clone(),
            });
        }
    }
    Ok(())
}

fn informe_etapa(
    etapa: &EtapaEvaluada,
    muestras: &[MuestraColor],
) -> Result<InformeEtapa, AbstencionColor> {
    let mut deltas = Vec::with_capacity(muestras.len());
    for (i, (r, c)) in etapa
        .lab_referencia
        .iter()
        .zip(&etapa.lab_candidata)
        .enumerate()
    {
        if r.iter().chain(c.iter()).any(|v| !v.is_finite()) {
            return Err(AbstencionColor::SalidaNoFinita {
                etapa: etapa.nombre.to_string(),
                muestra: muestras[i].nombre.clone(),
            });
        }
        deltas.push(delta_e_2000(*r, *c));
    }
    let (peor_idx, &max) = deltas
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .expect("carta no vacía comprobada antes");
    Ok(InformeEtapa {
        etapa: etapa.nombre.to_string(),
        delta_e_max: max,
        delta_e_media: deltas.iter().sum::<f64>() / deltas.len() as f64,
        delta_e_p95: p95(&deltas),
        peor_muestra: muestras[peor_idx].nombre.clone(),
    })
}

/// Valida el pipeline ACES (+ OCIO opcional sobre AP1) en la
/// precisión candidata contra la referencia f64, etapa a etapa,
/// contra el presupuesto. `resolver` entrega el texto `.cube` de un
/// `FileTransform` OCIO por su `src`, como en [`crate::ciencia`].
pub fn validar_pipeline_aces_ocio(
    muestras: &[MuestraColor],
    precision_candidata: Precision,
    ocio: Option<(&ConfigOcio, &TransformacionOcio)>,
    resolver: &dyn Fn(&str) -> Option<String>,
    presupuesto: &PresupuestoError,
) -> Result<InformeValidacion, AbstencionColor> {
    comprobar_muestras(muestras)?;
    presupuesto.validar()?;
    let (etapas_ref, _) = ejecutar_pipeline(muestras, Precision::F64, ocio, resolver, false)?;
    let (etapas_cand, salida) =
        ejecutar_pipeline(muestras, precision_candidata, ocio, resolver, false)?;
    let mut informes = Vec::with_capacity(etapas_ref.len());
    for ((nombre, lab_ref), (_, lab_cand)) in etapas_ref.into_iter().zip(etapas_cand) {
        let informe = informe_etapa(
            &EtapaEvaluada {
                nombre,
                lab_referencia: lab_ref,
                lab_candidata: lab_cand,
            },
            muestras,
        )?;
        if informe.delta_e_max > presupuesto.max_por_etapa
            || informe.delta_e_media > presupuesto.media_por_etapa
        {
            return Err(AbstencionColor::PresupuestoExcedido {
                etapa: informe.etapa,
                delta_e_max: informe.delta_e_max,
                delta_e_media: informe.delta_e_media,
                peor_muestra: informe.peor_muestra,
                max_por_etapa: presupuesto.max_por_etapa,
                media_por_etapa: presupuesto.media_por_etapa,
            });
        }
        informes.push(informe);
    }
    let total_rss = informes
        .iter()
        .map(|e| e.delta_e_max.powi(2))
        .sum::<f64>()
        .sqrt();
    if total_rss > presupuesto.max_total_rss {
        return Err(AbstencionColor::TotalExcedido {
            total_rss,
            max_total_rss: presupuesto.max_total_rss,
        });
    }
    Ok(InformeValidacion {
        precision_candidata,
        con_ocio: ocio.is_some(),
        muestras: muestras.len(),
        etapas: informes,
        total_rss,
        salida_srgb: salida,
    })
}

/// Mide la equivalencia preview/export: preview = FP16 por etapa +
/// salida 8 bit; export = f64. Abstención nombrada si el ΔE2000
/// final máximo supera `limite_delta_e`. Con
/// [`equivalencia_entre_precisiones`] se puede medir cualquier par
/// (misma precisión ⇒ identidad bit a bit y ΔE 0, como control).
pub fn equivalencia_preview_export(
    muestras: &[MuestraColor],
    ocio: Option<(&ConfigOcio, &TransformacionOcio)>,
    resolver: &dyn Fn(&str) -> Option<String>,
    limite_delta_e: f64,
) -> Result<InformeEquivalencia, AbstencionColor> {
    equivalencia_entre_precisiones(
        muestras,
        (Precision::Fp16, true),
        (Precision::F64, false),
        ocio,
        resolver,
        limite_delta_e,
    )
}

/// Equivalencia medida entre dos rutas `(precisión, salida_8bit)`.
pub fn equivalencia_entre_precisiones(
    muestras: &[MuestraColor],
    ruta_a: (Precision, bool),
    ruta_b: (Precision, bool),
    ocio: Option<(&ConfigOcio, &TransformacionOcio)>,
    resolver: &dyn Fn(&str) -> Option<String>,
    limite_delta_e: f64,
) -> Result<InformeEquivalencia, AbstencionColor> {
    comprobar_muestras(muestras)?;
    if !limite_delta_e.is_finite() || limite_delta_e <= 0.0 {
        return Err(AbstencionColor::PresupuestoInvalido {
            campo: "limite_delta_e",
            valor: limite_delta_e,
        });
    }
    let (_, salida_a) = ejecutar_pipeline(muestras, ruta_a.0, ocio, resolver, ruta_a.1)?;
    let (_, salida_b) = ejecutar_pipeline(muestras, ruta_b.0, ocio, resolver, ruta_b.1)?;
    let mut deltas = Vec::with_capacity(muestras.len());
    let mut diferencia_canal_max = 0.0f64;
    let mut identico = true;
    for (i, (a, b)) in salida_a.iter().zip(&salida_b).enumerate() {
        if a.iter().chain(b.iter()).any(|v| !v.is_finite()) {
            return Err(AbstencionColor::SalidaNoFinita {
                etapa: "equivalencia_preview_export".to_string(),
                muestra: muestras[i].nombre.clone(),
            });
        }
        for c in 0..3 {
            diferencia_canal_max = diferencia_canal_max.max((a[c] - b[c]).abs());
            if a[c].to_bits() != b[c].to_bits() {
                identico = false;
            }
        }
        deltas.push(delta_e_2000(
            lab_srgb_codificado(*a),
            lab_srgb_codificado(*b),
        ));
    }
    let (peor_idx, &max) = deltas
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .expect("carta no vacía comprobada antes");
    let media = deltas.iter().sum::<f64>() / deltas.len() as f64;
    if max > limite_delta_e {
        return Err(AbstencionColor::EquivalenciaExcedida {
            delta_e_max: max,
            delta_e_media: media,
            peor_muestra: muestras[peor_idx].nombre.clone(),
            limite: limite_delta_e,
        });
    }
    Ok(InformeEquivalencia {
        muestras: muestras.len(),
        delta_e_max: max,
        delta_e_media: media,
        delta_e_p95: p95(&deltas),
        peor_muestra: muestras[peor_idx].nombre.clone(),
        diferencia_canal_max,
        identico_bit_a_bit: identico,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn sin_resolver(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn referencia_f64_delta_e_cero_exacto() {
        let carta = carta_referencia();
        let informe = validar_pipeline_aces_ocio(
            &carta,
            Precision::F64,
            None,
            &sin_resolver,
            &PresupuestoError::default(),
        )
        .unwrap();
        assert_eq!(informe.etapas.len(), 4);
        for etapa in &informe.etapas {
            assert_eq!(etapa.delta_e_max, 0.0, "etapa {}", etapa.etapa);
            assert_eq!(etapa.delta_e_media, 0.0);
        }
        assert_eq!(informe.total_rss, 0.0);
        // Gris medio AP0 -> sRGB de pantalla en rango fotográfico.
        let gris = &informe.salida_srgb[6];
        assert!(
            gris.iter().all(|v| (0.35..0.55).contains(v)),
            "gris medio {gris:?}"
        );
    }

    #[test]
    fn fp16_y_f32_dentro_de_presupuesto_con_error_medido() {
        let carta = carta_referencia();
        for precision in [Precision::F32, Precision::Fp16] {
            let informe = validar_pipeline_aces_ocio(
                &carta,
                precision,
                None,
                &sin_resolver,
                &PresupuestoError::default(),
            )
            .unwrap();
            for etapa in &informe.etapas {
                println!(
                    "{precision:?} {}: ΔE max {:.5} media {:.5} p95 {:.5} peor {}",
                    etapa.etapa,
                    etapa.delta_e_max,
                    etapa.delta_e_media,
                    etapa.delta_e_p95,
                    etapa.peor_muestra
                );
                assert!(etapa.delta_e_max < 1.0);
                assert!(etapa.delta_e_p95 <= etapa.delta_e_max);
            }
            assert!(informe.total_rss < 2.0);
        }
        // FP16 debe medir error mayor que f32 en alguna etapa: si no,
        // la cuantización no se está aplicando de verdad.
        let f32_inf = validar_pipeline_aces_ocio(
            &carta,
            Precision::F32,
            None,
            &sin_resolver,
            &PresupuestoError::default(),
        )
        .unwrap();
        let fp16_inf = validar_pipeline_aces_ocio(
            &carta,
            Precision::Fp16,
            None,
            &sin_resolver,
            &PresupuestoError::default(),
        )
        .unwrap();
        assert!(fp16_inf.total_rss > f32_inf.total_rss);
        assert!(fp16_inf.total_rss > 0.0);
    }

    #[test]
    fn presupuesto_imposible_abstiene_nombrando_etapa() {
        let carta = carta_referencia();
        let imposible = PresupuestoError {
            max_por_etapa: 1e-9,
            media_por_etapa: 1e-9,
            max_total_rss: 1e-9,
        };
        let err =
            validar_pipeline_aces_ocio(&carta, Precision::Fp16, None, &sin_resolver, &imposible)
                .unwrap_err();
        match &err {
            AbstencionColor::PresupuestoExcedido {
                etapa, delta_e_max, ..
            } => {
                assert!(!etapa.is_empty());
                assert!(*delta_e_max > 1e-9);
            }
            otro => panic!("abstención inesperada: {otro}"),
        }
        assert!(err.to_string().contains("excede presupuesto"));
    }

    #[test]
    fn entradas_invalidas_abstienen_sin_inventar() {
        let p = PresupuestoError::default();
        assert_eq!(
            validar_pipeline_aces_ocio(&[], Precision::F64, None, &sin_resolver, &p).unwrap_err(),
            AbstencionColor::SinMuestras
        );
        let mala = vec![MuestraColor {
            nombre: "nan".into(),
            ap0: [f64::NAN, 0.0, 0.0],
        }];
        assert!(matches!(
            validar_pipeline_aces_ocio(&mala, Precision::F64, None, &sin_resolver, &p).unwrap_err(),
            AbstencionColor::EntradaNoFinita { .. }
        ));
        let carta = carta_referencia();
        let invalido = PresupuestoError {
            max_por_etapa: 0.0,
            ..p
        };
        assert!(matches!(
            validar_pipeline_aces_ocio(&carta, Precision::F64, None, &sin_resolver, &invalido)
                .unwrap_err(),
            AbstencionColor::PresupuestoInvalido {
                campo: "max_por_etapa",
                ..
            }
        ));
    }

    #[test]
    fn ocio_identidad_y_ganancia_se_validan_por_etapa() {
        let carta = carta_referencia();
        let config = ConfigOcio::default();
        let identidad = TransformacionOcio::Matriz {
            matriz: [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ],
            offset: [0.0; 4],
        };
        let con = validar_pipeline_aces_ocio(
            &carta,
            Precision::Fp16,
            Some((&config, &identidad)),
            &sin_resolver,
            &PresupuestoError::default(),
        )
        .unwrap();
        assert!(con.con_ocio);
        assert_eq!(con.etapas.len(), 5);
        assert_eq!(con.etapas[2].etapa, "ocio_sobre_ap1");
        // CDL con pendiente 1.2: cambia el color a propósito, pero el
        // error de ruta FP16 frente a f64 con el mismo CDL sigue
        // dentro de presupuesto (se mide error, no intención).
        let cdl = TransformacionOcio::Cdl {
            pendiente: [1.2, 1.0, 0.9],
            desplazamiento: [0.0; 3],
            potencia: [1.0; 3],
            saturacion: 1.1,
        };
        let informe_cdl = validar_pipeline_aces_ocio(
            &carta,
            Precision::Fp16,
            Some((&config, &cdl)),
            &sin_resolver,
            &PresupuestoError::default(),
        )
        .unwrap();
        assert!(informe_cdl.total_rss < 2.0);
        // FileTransform sin resolver: abstención nombrada, no omisión.
        let archivo = TransformacionOcio::Archivo {
            src: "look.cube".into(),
            interpolacion: "tetrahedral".into(),
        };
        let err = validar_pipeline_aces_ocio(
            &carta,
            Precision::F64,
            Some((&config, &archivo)),
            &sin_resolver,
            &PresupuestoError::default(),
        )
        .unwrap_err();
        assert!(
            matches!(err, AbstencionColor::OcioNoEvaluable { .. }),
            "{err}"
        );
        assert!(err.to_string().contains("look.cube"));
    }

    #[test]
    fn equivalencia_preview_export_medida_y_control_bit_a_bit() {
        let carta = carta_referencia();
        let eq = equivalencia_preview_export(&carta, None, &sin_resolver, 2.0).unwrap();
        println!(
            "preview/export: ΔE max {:.4} media {:.4} p95 {:.4} peor {} canal_max {:.5} idéntico {}",
            eq.delta_e_max,
            eq.delta_e_media,
            eq.delta_e_p95,
            eq.peor_muestra,
            eq.diferencia_canal_max,
            eq.identico_bit_a_bit
        );
        assert!(eq.delta_e_max <= 2.0);
        assert!(
            eq.delta_e_max > 0.0,
            "8 bit + FP16 debe medir diferencia real"
        );
        assert!(!eq.identico_bit_a_bit);
        // Control: misma ruta en ambos lados ⇒ identidad exacta.
        let control = equivalencia_entre_precisiones(
            &carta,
            (Precision::Fp16, true),
            (Precision::Fp16, true),
            None,
            &sin_resolver,
            1.0,
        )
        .unwrap();
        assert!(control.identico_bit_a_bit);
        assert_eq!(control.delta_e_max, 0.0);
        assert_eq!(control.diferencia_canal_max, 0.0);
        // Límite imposible ⇒ abstención nombrada con la peor muestra.
        let err = equivalencia_preview_export(&carta, None, &sin_resolver, 1e-9).unwrap_err();
        assert!(
            matches!(err, AbstencionColor::EquivalenciaExcedida { .. }),
            "{err}"
        );
    }

    #[test]
    fn determinista_misma_carta_mismo_informe() {
        let carta = carta_referencia();
        let a = validar_pipeline_aces_ocio(
            &carta,
            Precision::Fp16,
            None,
            &sin_resolver,
            &PresupuestoError::default(),
        )
        .unwrap();
        let b = validar_pipeline_aces_ocio(
            &carta,
            Precision::Fp16,
            None,
            &sin_resolver,
            &PresupuestoError::default(),
        )
        .unwrap();
        assert_eq!(a, b);
        assert_eq!(carta.len(), 13 + 27);
    }
}
