//! Presets de entrega por destino, como datos versionados con QC.
//!
//! Un preset es un dato (`edit.delivery-preset` v1), no código escondido:
//! geometría, fps, loudness objetivo con tolerancia, techo de true-peak,
//! bitrates y ancho de subtítulo. El catálogo se serializa a JSON canónico
//! con digest SHA-256, igual que el perfil de estilo por referencia, para
//! que un preset compartido sea el mismo preset en otra máquina.
//!
//! Dos decisiones, ambas con evidencia:
//! - [`evaluar`]: ¿califica este material para este preset? Aplica la regla
//!   única de normalización (`douno_core::normalization`) sobre la medición
//!   del material y devuelve el plan, o se abstiene con motivos si el
//!   material no califica (silencio sin medición, upscale que inventaría
//!   píxeles, techo de true-peak que impide llegar al objetivo dentro de
//!   tolerancia sin remodelar la dinámica).
//! - [`verificar_salida`]: QC del archivo ya exportado contra el preset,
//!   chequeo a chequeo con esperado/medido, nunca un aprobado opaco.
//!
//! Sin IA: aritmética sobre mediciones declaradas por quien llama.

use douno_core::normalization::{NormalizationPlan, normalization_gain};
use douno_core::{OutputProfile, Rational};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::entrega::Destino;
use crate::subtitulos::ReglasCue;

pub const PRESET_SCHEMA: &str = "edit.delivery-preset";
pub const PRESET_VERSION: u32 = 1;

/// Familia de destino: la geometría que la persona eligió al pensar el vídeo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Familia {
    Horizontal16x9,
    Vertical9x16,
    Cuadrado1x1,
}

impl Familia {
    pub fn destino(&self) -> Destino {
        match self {
            Familia::Horizontal16x9 => Destino::Horizontal,
            Familia::Vertical9x16 => Destino::Vertical,
            Familia::Cuadrado1x1 => Destino::Cuadrado,
        }
    }
}

/// Preset de entrega versionado. Todos los campos son el contrato de QC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetEntrega {
    pub schema: String,
    pub version: u32,
    /// Identificador estable, p. ej. `horizontal-1080p30`.
    pub id: String,
    pub familia: Familia,
    pub ancho: u32,
    pub alto: u32,
    pub fps: Rational,
    pub objetivo_lufs: f64,
    /// Tolerancia de QC alrededor del objetivo, en LU.
    pub tolerancia_lufs: f64,
    /// Techo de true-peak, dBTP. La salida no puede superarlo.
    pub techo_dbtp: f64,
    pub bitrate_video_kbps: u32,
    pub bitrate_audio_kbps: u32,
    pub codec_video: String,
    pub codec_audio: String,
    /// Upscale máximo aceptado (lado de salida / lado de fuente útil).
    /// 1.0 = nunca inventar píxeles; por encima, abstención.
    pub upscale_max: f64,
    pub reglas_cue: ReglasCue,
}

fn preset(
    id: &str,
    familia: Familia,
    ancho: u32,
    alto: u32,
    objetivo_lufs: f64,
    bitrate_video_kbps: u32,
    caracteres: usize,
) -> PresetEntrega {
    preset_fps(id, familia, ancho, alto, 30, 1, objetivo_lufs, bitrate_video_kbps, caracteres)
}

#[allow(clippy::too_many_arguments)]
fn preset_fps(
    id: &str,
    familia: Familia,
    ancho: u32,
    alto: u32,
    fps_num: u32,
    fps_den: u32,
    objetivo_lufs: f64,
    bitrate_video_kbps: u32,
    caracteres: usize,
) -> PresetEntrega {
    PresetEntrega {
        schema: PRESET_SCHEMA.to_string(),
        version: PRESET_VERSION,
        id: id.to_string(),
        familia,
        ancho,
        alto,
        fps: Rational {
            num: fps_num,
            den: fps_den,
        },
        objetivo_lufs,
        tolerancia_lufs: 1.0,
        techo_dbtp: -1.0,
        bitrate_video_kbps,
        bitrate_audio_kbps: 160,
        codec_video: "h264".to_string(),
        codec_audio: "aac".to_string(),
        upscale_max: 1.0,
        reglas_cue: ReglasCue {
            max_caracteres_linea: caracteres,
            ..ReglasCue::default()
        },
    }
}

/// Catálogo v1. Los objetivos LUFS siguen la convención ya declarada en
/// `entrega::PerfilDestino` (-14 horizontal/vertical, -16 cuadrado); el 4K
/// comparte objetivo con el 1080p horizontal y solo cambia geometría/bitrate.
/// Variantes de cadencia reales (24/25/60) en las familias principales:
/// bitrate escalado declarado (60 fps ≈1,5× el de 30; 24/25 ≈0,85×),
/// mismo objetivo y QC de fps exacto.
pub fn catalogo() -> Vec<PresetEntrega> {
    vec![
        preset(
            "horizontal-1080p30",
            Familia::Horizontal16x9,
            1920,
            1080,
            -14.0,
            12_000,
            42,
        ),
        preset(
            "horizontal-4k30",
            Familia::Horizontal16x9,
            3840,
            2160,
            -14.0,
            45_000,
            42,
        ),
        preset(
            "vertical-1080x1920-30",
            Familia::Vertical9x16,
            1080,
            1920,
            -14.0,
            10_000,
            32,
        ),
        // Vertical ligero para material que no llega a 1080×1920 sin
        // inventar píxeles: misma familia y objetivo, geometría
        // 720×1280 y upscale_max 1.0 como todo el catálogo — si la
        // fuente útil no cubre 720×1280, evaluar se abstiene igual.
        preset(
            "vertical-720x1280-30",
            Familia::Vertical9x16,
            720,
            1280,
            -14.0,
            6_000,
            32,
        ),
        preset(
            "cuadrado-1080-30",
            Familia::Cuadrado1x1,
            1080,
            1080,
            -16.0,
            10_000,
            36,
        ),
        // Cadencias de cine/TV y alta cadencia, misma geometría y
        // objetivo que su familia a 30.
        preset_fps(
            "horizontal-1080p24",
            Familia::Horizontal16x9,
            1920,
            1080,
            24,
            1,
            -14.0,
            10_000,
            42,
        ),
        preset_fps(
            "horizontal-1080p25",
            Familia::Horizontal16x9,
            1920,
            1080,
            25,
            1,
            -14.0,
            10_000,
            42,
        ),
        preset_fps(
            "horizontal-1080p60",
            Familia::Horizontal16x9,
            1920,
            1080,
            60,
            1,
            -14.0,
            18_000,
            42,
        ),
        preset_fps(
            "horizontal-4k60",
            Familia::Horizontal16x9,
            3840,
            2160,
            60,
            1,
            -14.0,
            68_000,
            42,
        ),
        preset_fps(
            "vertical-1080x1920-60",
            Familia::Vertical9x16,
            1080,
            1920,
            60,
            1,
            -14.0,
            15_000,
            32,
        ),
        preset_fps(
            "vertical-720x1280-60",
            Familia::Vertical9x16,
            720,
            1280,
            60,
            1,
            -14.0,
            9_000,
            32,
        ),
        preset_fps(
            "cuadrado-1080-60",
            Familia::Cuadrado1x1,
            1080,
            1080,
            60,
            1,
            -16.0,
            15_000,
            36,
        ),
    ]
}

pub fn buscar(id: &str) -> Option<PresetEntrega> {
    catalogo().into_iter().find(|p| p.id == id)
}

impl PresetEntrega {
    /// Perfil que consume el export existente.
    pub fn output_profile(&self) -> OutputProfile {
        OutputProfile {
            width: self.ancho,
            height: self.alto,
            fps: self.fps,
        }
    }

    /// Validación estructural del dato (también para presets importados).
    pub fn validar(&self) -> Result<(), String> {
        if self.schema != PRESET_SCHEMA || self.version != PRESET_VERSION {
            return Err(format!(
                "preset {}: schema/version no soportados ({}/{})",
                self.id, self.schema, self.version
            ));
        }
        if self.id.is_empty()
            || self.ancho == 0
            || self.alto == 0
            || !self.ancho.is_multiple_of(2)
            || !self.alto.is_multiple_of(2)
            || self.ancho > 7680
            || self.alto > 4320
        {
            return Err(format!("preset {}: geometría inválida", self.id));
        }
        self.output_profile()
            .validate()
            .map_err(|e| format!("preset {}: {e}", self.id))?;
        if !self.objetivo_lufs.is_finite()
            || !(-24.0..=-9.0).contains(&self.objetivo_lufs)
            || !self.tolerancia_lufs.is_finite()
            || !(0.0..=3.0).contains(&self.tolerancia_lufs)
            || !self.techo_dbtp.is_finite()
            || !(-6.0..=-0.3).contains(&self.techo_dbtp)
            || self.bitrate_video_kbps == 0
            || self.bitrate_audio_kbps == 0
            || !self.upscale_max.is_finite()
            || !(0.25..=4.0).contains(&self.upscale_max)
            || self.reglas_cue.max_caracteres_linea < 24
        {
            return Err(format!("preset {}: objetivos fuera de rango", self.id));
        }
        Ok(())
    }

    /// JSON canónico del dato versionado (orden de campos del struct).
    pub fn a_json(&self) -> String {
        serde_json::to_string(self).expect("preset serializable")
    }

    pub fn desde_json(json: &str) -> Result<Self, String> {
        let p: PresetEntrega =
            serde_json::from_str(json).map_err(|e| format!("preset JSON inválido: {e}"))?;
        p.validar()?;
        Ok(p)
    }

    /// Digest del JSON canónico: aprobar/compartir = firmar este hash.
    pub fn digest(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.a_json().as_bytes());
        format!("{:x}", h.finalize())
    }
}

/// Material ya medido (media-io/analizadores alimentan esto; aquí no se
/// decodifica nada). `None` en loudness = sin medición o silencio: no se
/// adivina una ganancia.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialMedido {
    pub ancho: u32,
    pub alto: u32,
    pub fps: Rational,
    pub duracion_s: f64,
    pub lufs_integrado: Option<f64>,
    pub true_peak_dbtp: Option<f64>,
}

/// Plan aceptado: qué se hará, con los números predichos por la regla única.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanEntrega {
    pub preset_id: String,
    pub normalizacion: NormalizationPlan,
    /// Factor de escala geométrico aplicado (<= upscale_max del preset).
    pub escala: f64,
    pub bitrate_video_kbps: u32,
    pub bitrate_audio_kbps: u32,
}

/// Decisión de calificación: plan o abstención con motivos medibles.
#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Aceptado(PlanEntrega),
    Abstencion(Vec<String>),
}

/// ¿Califica el material para el preset? Abstención explícita si no.
pub fn evaluar(preset: &PresetEntrega, material: &MaterialMedido) -> Decision {
    let mut motivos = Vec::new();
    if let Err(e) = preset.validar() {
        return Decision::Abstencion(vec![e]);
    }
    if material.ancho == 0 || material.alto == 0 || !(material.duracion_s > 0.0) {
        motivos.push("material sin geometría o duración medible".to_string());
    }
    // Escala para cubrir el preset recortando (cover): el lado que manda es
    // el mayor factor; si supera upscale_max se inventarían píxeles.
    let escala = (preset.ancho as f64 / material.ancho.max(1) as f64)
        .max(preset.alto as f64 / material.alto.max(1) as f64);
    if escala > preset.upscale_max {
        motivos.push(format!(
            "fuente {}x{} exige upscale {escala:.2}x para {}x{} (máximo declarado {:.2}x): no se inventan píxeles",
            material.ancho, material.alto, preset.ancho, preset.alto, preset.upscale_max
        ));
    }
    if material.fps.num == 0 || material.fps.den == 0 {
        motivos.push("fps de fuente desconocido".to_string());
    }
    let plan = match (material.lufs_integrado, material.true_peak_dbtp) {
        (Some(lufs), Some(tp)) => {
            match normalization_gain(lufs, tp, preset.objetivo_lufs, preset.techo_dbtp) {
                Some(n) => {
                    if (n.predicted_lufs - preset.objetivo_lufs).abs() > preset.tolerancia_lufs {
                        motivos.push(format!(
                            "el techo {:.1} dBTP limita la ganancia a {:+.2} dB: LUFS predicho {:.2}, fuera de {:.1}±{:.1}; llegar exigiría remodelar dinámica (limitador), no se hace en silencio",
                            preset.techo_dbtp, n.gain_db, n.predicted_lufs,
                            preset.objetivo_lufs, preset.tolerancia_lufs
                        ));
                    }
                    Some(n)
                }
                None => {
                    motivos.push(format!(
                        "medición fuera de rango para la regla de normalización (LUFS {lufs:.2}, TP {tp:.2} dBTP)"
                    ));
                    None
                }
            }
        }
        _ => {
            motivos.push(
                "sin medición de loudness/true-peak (silencio o no analizado): no se adivina ganancia"
                    .to_string(),
            );
            None
        }
    };
    match (motivos.is_empty(), plan) {
        (true, Some(normalizacion)) => Decision::Aceptado(PlanEntrega {
            preset_id: preset.id.clone(),
            normalizacion,
            escala,
            bitrate_video_kbps: preset.bitrate_video_kbps,
            bitrate_audio_kbps: preset.bitrate_audio_kbps,
        }),
        _ => Decision::Abstencion(motivos),
    }
}

/// Medición del archivo exportado, para QC contra el preset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SalidaMedida {
    pub ancho: u32,
    pub alto: u32,
    pub fps: Rational,
    pub duracion_s: f64,
    pub duracion_esperada_s: f64,
    pub lufs_integrado: Option<f64>,
    pub true_peak_dbtp: Option<f64>,
    pub subtitulos_presentes: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChequeoQc {
    pub nombre: &'static str,
    pub esperado: String,
    pub medido: String,
    pub pasa: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InformeQc {
    pub preset_id: String,
    pub chequeos: Vec<ChequeoQc>,
}

impl InformeQc {
    pub fn pasa_todo(&self) -> bool {
        self.chequeos.iter().all(|c| c.pasa)
    }
    pub fn resumen(&self) -> String {
        let mut s = format!(
            "QC {}: {}\n",
            self.preset_id,
            if self.pasa_todo() { "OK" } else { "FALLA" }
        );
        for c in &self.chequeos {
            s.push_str(&format!(
                "  [{}] {}: esperado {}, medido {}\n",
                if c.pasa { "ok" } else { "X" },
                c.nombre,
                c.esperado,
                c.medido
            ));
        }
        s
    }
}

/// Tolerancia de duración de QC: un fotograma del preset.
pub fn tolerancia_duracion_s(preset: &PresetEntrega) -> f64 {
    preset.fps.den as f64 / preset.fps.num.max(1) as f64
}

/// QC de salida contra el preset: geometría/fps exactos, duración a un
/// fotograma, LUFS dentro de tolerancia declarada, true-peak bajo techo,
/// subtítulos presentes.
pub fn verificar_salida(preset: &PresetEntrega, salida: &SalidaMedida) -> InformeQc {
    let fps_ok = salida.fps.num as u64 * preset.fps.den as u64
        == preset.fps.num as u64 * salida.fps.den as u64
        && salida.fps.num > 0
        && salida.fps.den > 0;
    let tol_dur = tolerancia_duracion_s(preset);
    let chequeos = vec![
        ChequeoQc {
            nombre: "resolucion",
            esperado: format!("{}x{}", preset.ancho, preset.alto),
            medido: format!("{}x{}", salida.ancho, salida.alto),
            pasa: salida.ancho == preset.ancho && salida.alto == preset.alto,
        },
        ChequeoQc {
            nombre: "fps",
            esperado: format!("{}/{}", preset.fps.num, preset.fps.den),
            medido: format!("{}/{}", salida.fps.num, salida.fps.den),
            pasa: fps_ok,
        },
        ChequeoQc {
            nombre: "duracion",
            esperado: format!("{:.3}s ±{:.3}s", salida.duracion_esperada_s, tol_dur),
            medido: format!("{:.3}s", salida.duracion_s),
            pasa: (salida.duracion_s - salida.duracion_esperada_s).abs() <= tol_dur,
        },
        ChequeoQc {
            nombre: "lufs",
            esperado: format!(
                "{:.1} ±{:.1} LUFS",
                preset.objetivo_lufs, preset.tolerancia_lufs
            ),
            medido: salida
                .lufs_integrado
                .map(|v| format!("{v:.2} LUFS"))
                .unwrap_or_else(|| "sin medición".to_string()),
            pasa: salida
                .lufs_integrado
                .is_some_and(|v| (v - preset.objetivo_lufs).abs() <= preset.tolerancia_lufs),
        },
        ChequeoQc {
            nombre: "true_peak",
            esperado: format!("<= {:.1} dBTP", preset.techo_dbtp),
            medido: salida
                .true_peak_dbtp
                .map(|v| format!("{v:.2} dBTP"))
                .unwrap_or_else(|| "sin medición".to_string()),
            pasa: salida
                .true_peak_dbtp
                .is_some_and(|v| v <= preset.techo_dbtp),
        },
        ChequeoQc {
            nombre: "subtitulos",
            esperado: "presentes".to_string(),
            medido: if salida.subtitulos_presentes {
                "presentes"
            } else {
                "ausentes"
            }
            .to_string(),
            pasa: salida.subtitulos_presentes,
        },
    ];
    InformeQc {
        preset_id: preset.id.clone(),
        chequeos,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn material_ok() -> MaterialMedido {
        MaterialMedido {
            ancho: 1920,
            alto: 1080,
            fps: Rational { num: 30, den: 1 },
            duracion_s: 12.0,
            lufs_integrado: Some(-23.0),
            true_peak_dbtp: Some(-12.0),
        }
    }

    #[test]
    fn catalogo_valido_y_versionado() {
        let cat = catalogo();
        assert_eq!(cat.len(), 12);
        for p in &cat {
            p.validar().unwrap();
            assert_eq!(p.schema, PRESET_SCHEMA);
            assert_eq!(p.version, 1);
            // Ida y vuelta JSON exacta + digest estable.
            let q = PresetEntrega::desde_json(&p.a_json()).unwrap();
            assert_eq!(q, *p);
            assert_eq!(q.digest(), p.digest());
            assert_eq!(p.digest().len(), 64);
        }
        // Familias pedidas: 16:9 1080p, 9:16, 1:1, 4K.
        assert!(buscar("horizontal-1080p30").is_some());
        assert!(buscar("horizontal-4k30").is_some());
        assert!(buscar("vertical-1080x1920-30").is_some());
        assert!(buscar("vertical-720x1280-30").is_some());
        assert!(buscar("cuadrado-1080-30").is_some());
        assert!(buscar("no-existe").is_none());
        // Cadencias reales con fps exacto en el dato.
        for (id, num) in [
            ("horizontal-1080p24", 24),
            ("horizontal-1080p25", 25),
            ("horizontal-1080p60", 60),
            ("horizontal-4k60", 60),
            ("vertical-1080x1920-60", 60),
            ("vertical-720x1280-60", 60),
            ("cuadrado-1080-60", 60),
        ] {
            let p = buscar(id).unwrap_or_else(|| panic!("falta {id}"));
            assert_eq!((p.fps.num, p.fps.den), (num, 1), "{id}");
            p.validar().unwrap();
        }
        let cadencias: std::collections::BTreeSet<u32> =
            cat.iter().map(|p| p.fps.num).collect();
        assert_eq!(cadencias, [24, 25, 30, 60].into_iter().collect());
    }

    #[test]
    fn preset_importado_invalido_se_rechaza() {
        let mut p = buscar("horizontal-1080p30").unwrap();
        p.version = 99;
        assert!(PresetEntrega::desde_json(&p.a_json()).is_err());
        let mut p = buscar("horizontal-1080p30").unwrap();
        p.ancho = 1919;
        assert!(p.validar().is_err());
    }

    #[test]
    fn acepta_con_plan_de_la_regla_unica() {
        let p = buscar("horizontal-1080p30").unwrap();
        match evaluar(&p, &material_ok()) {
            Decision::Aceptado(plan) => {
                // -23 -> -14 LUFS: +9 dB; TP -12+9 = -3 <= -1, manda loudness.
                assert_eq!(plan.normalizacion.gain_db, 9.0);
                assert_eq!(plan.normalizacion.predicted_lufs, -14.0);
                assert_eq!(plan.normalizacion.predicted_true_peak_dbtp, -3.0);
                assert!(!plan.normalizacion.limited_by_true_peak);
                assert_eq!(plan.escala, 1.0);
            }
            Decision::Abstencion(m) => panic!("debió aceptar: {m:?}"),
        }
    }

    #[test]
    fn abstencion_silencio_upscale_y_techo() {
        let p = buscar("horizontal-1080p30").unwrap();
        // Silencio / sin medición.
        let mut m = material_ok();
        m.lufs_integrado = None;
        m.true_peak_dbtp = None;
        match evaluar(&p, &m) {
            Decision::Abstencion(motivos) => {
                assert!(motivos.iter().any(|x| x.contains("sin medición")))
            }
            _ => panic!("debió abstenerse"),
        }
        // Upscale: 640x360 -> 1080p inventaría píxeles.
        let mut m = material_ok();
        m.ancho = 640;
        m.alto = 360;
        match evaluar(&p, &m) {
            Decision::Abstencion(motivos) => assert!(motivos.iter().any(|x| x.contains("upscale"))),
            _ => panic!("debió abstenerse"),
        }
        // Techo manda: LUFS -23 con TP -2; +9 dB pondría TP en +7.
        let mut m = material_ok();
        m.true_peak_dbtp = Some(-2.0);
        match evaluar(&p, &m) {
            Decision::Abstencion(motivos) => assert!(motivos.iter().any(|x| x.contains("techo"))),
            _ => panic!("debió abstenerse"),
        }
        // 4K desde 1080p también es upscale: abstención, no promesa falsa.
        let p4k = buscar("horizontal-4k30").unwrap();
        assert!(matches!(
            evaluar(&p4k, &material_ok()),
            Decision::Abstencion(_)
        ));
    }

    #[test]
    fn vertical_720_sin_upscale_ni_pixeles_inventados() {
        let p = buscar("vertical-720x1280-30").unwrap();
        assert_eq!((p.ancho, p.alto, p.upscale_max), (720, 1280, 1.0));
        assert_eq!(p.familia, Familia::Vertical9x16);
        assert_eq!(p.objetivo_lufs, -14.0);
        // Fuente exacta 720×1280: escala 1, acepta.
        let mut m = material_ok();
        m.ancho = 720;
        m.alto = 1280;
        match evaluar(&p, &m) {
            Decision::Aceptado(plan) => assert_eq!(plan.escala, 1.0),
            Decision::Abstencion(motivos) => panic!("debió aceptar: {motivos:?}"),
        }
        // Fuente mayor 1080×1920: baja de escala, nunca sube.
        m.ancho = 1080;
        m.alto = 1920;
        match evaluar(&p, &m) {
            Decision::Aceptado(plan) => assert!(plan.escala < 1.0, "{}", plan.escala),
            Decision::Abstencion(motivos) => panic!("debió aceptar: {motivos:?}"),
        }
        // Fuente menor 540×960: exigiría upscale 1,33×, abstención.
        m.ancho = 540;
        m.alto = 960;
        match evaluar(&p, &m) {
            Decision::Abstencion(motivos) => {
                assert!(motivos.iter().any(|x| x.contains("upscale")), "{motivos:?}")
            }
            _ => panic!("debió abstenerse por upscale"),
        }
        // Horizontal 1280×720 cubriendo 9:16 también inventaría
        // píxeles en vertical (escala cover 1,78×): abstención, no
        // recorte con upscale silencioso.
        m.ancho = 1280;
        m.alto = 720;
        assert!(matches!(evaluar(&p, &m), Decision::Abstencion(_)));
        // QC: la geometría entregada es exactamente 720×1280.
        let salida = SalidaMedida {
            ancho: 720,
            alto: 1280,
            fps: Rational { num: 30, den: 1 },
            duracion_s: 12.0,
            duracion_esperada_s: 12.0,
            lufs_integrado: Some(-14.2),
            true_peak_dbtp: Some(-1.4),
            subtitulos_presentes: true,
        };
        assert!(verificar_salida(&p, &salida).pasa_todo());
    }

    #[test]
    fn qc_salida_chequeo_a_chequeo() {
        let p = buscar("vertical-1080x1920-30").unwrap();
        let ok = SalidaMedida {
            ancho: 1080,
            alto: 1920,
            fps: Rational { num: 30, den: 1 },
            duracion_s: 12.01,
            duracion_esperada_s: 12.0,
            lufs_integrado: Some(-14.4),
            true_peak_dbtp: Some(-1.3),
            subtitulos_presentes: true,
        };
        assert!(verificar_salida(&p, &ok).pasa_todo());
        // Cada dimensión puede fallar por separado y se nombra.
        for (mut mala, nombre) in [
            (ok, "resolucion"),
            (ok, "fps"),
            (ok, "duracion"),
            (ok, "lufs"),
            (ok, "true_peak"),
            (ok, "subtitulos"),
        ] {
            match nombre {
                "resolucion" => mala.ancho = 720,
                "fps" => mala.fps = Rational { num: 24, den: 1 },
                "duracion" => mala.duracion_s = 13.0,
                "lufs" => mala.lufs_integrado = Some(-20.0),
                "true_peak" => mala.true_peak_dbtp = Some(-0.2),
                _ => mala.subtitulos_presentes = false,
            }
            let informe = verificar_salida(&p, &mala);
            assert!(!informe.pasa_todo(), "{nombre}");
            let c = informe
                .chequeos
                .iter()
                .find(|c| c.nombre == nombre)
                .unwrap();
            assert!(!c.pasa, "{nombre}: {}", informe.resumen());
        }
        // Sin medición de loudness el QC no aprueba a ciegas.
        let mut ciega = ok;
        ciega.lufs_integrado = None;
        assert!(!verificar_salida(&p, &ciega).pasa_todo());
    }
}
