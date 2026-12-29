//! Perfil de estilo: archivo propio, compartible, versionado y legible.
//!
//! JSON con esquema `edit.style-profile` v1. Contiene técnica (ritmo,
//! color, audio, formato, transiciones, subtítulos por señal), nunca
//! contenido: ni frames, ni audio, ni texto. Ida y vuelta exacta
//! (serde_json/ryu conserva f64 bit a bit) y validación de rangos al leer.
//! El digest SHA-256 del JSON canónico identifica el perfil sin ambigüedad.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::analyze::{
    AudioStats, CadenceStats, DurationDistribution, ReferenceAnalysis, RhythmStats,
    SubtitleSignalStyle, TransitionKind,
};
use crate::signal::{PaletteEntry, Rational, Rgb};

pub const PROFILE_SCHEMA: &str = "edit.style-profile";
pub const PROFILE_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransitionMix {
    pub cut_fraction: f64,
    pub dissolve_fraction: f64,
    pub fade_fraction: f64,
    /// Duración media de las transiciones graduales, segundos.
    pub mean_gradual_duration_s: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColorStyle {
    pub palette: Vec<PaletteEntry>,
    pub mean_color: Rgb,
    pub luma_mean: f64,
    pub luma_std: f64,
    pub saturation_mean: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FormatStyle {
    pub aspect: Rational,
    pub fps: Rational,
    pub cadence: CadenceStats,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StyleProfile {
    pub schema: String,
    pub version: u32,
    /// Nombre dado por la persona ("ritmo documental", ...).
    pub name: String,
    /// Etiqueta libre de origen. Nunca rutas ni contenido.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_label: Option<String>,
    /// Duración de la referencia analizada (contexto, no se transfiere).
    pub reference_duration_s: f64,
    pub rhythm: RhythmStats,
    pub shot_durations: DurationDistribution,
    /// Secuencia de duraciones de plano en orden: el patrón rítmico.
    pub shot_duration_sequence_s: Vec<f64>,
    pub transitions: TransitionMix,
    pub color: ColorStyle,
    pub audio: AudioStats,
    pub format: FormatStyle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitles: Option<SubtitleSignalStyle>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProfileError {
    Json(String),
    BadSchema(String),
    UnsupportedVersion(u32),
    Invalid(String),
}

impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(e) => write!(f, "JSON inválido: {e}"),
            Self::BadSchema(s) => write!(f, "esquema no reconocido: {s}"),
            Self::UnsupportedVersion(v) => write!(f, "versión de perfil no soportada: {v}"),
            Self::Invalid(e) => write!(f, "perfil inválido: {e}"),
        }
    }
}
impl std::error::Error for ProfileError {}

impl StyleProfile {
    pub fn from_analysis(name: impl Into<String>, a: &ReferenceAnalysis) -> Self {
        let total = a.transitions.len().max(1) as f64;
        let count = |k: TransitionKind| {
            a.transitions.iter().filter(|t| t.kind == k).count() as f64 / total
        };
        let gradual: Vec<f64> = a
            .transitions
            .iter()
            .filter(|t| t.kind != TransitionKind::Cut)
            .map(|t| (t.end_frame + 1 - t.start_frame) as f64 / a.fps.as_f64())
            .collect();
        Self {
            schema: PROFILE_SCHEMA.to_string(),
            version: PROFILE_VERSION,
            name: name.into(),
            source_label: None,
            reference_duration_s: a.duration_s,
            rhythm: a.rhythm,
            shot_durations: a.durations.clone(),
            shot_duration_sequence_s: a.shots.iter().map(|s| s.duration_s).collect(),
            transitions: TransitionMix {
                cut_fraction: if a.transitions.is_empty() {
                    1.0
                } else {
                    count(TransitionKind::Cut)
                },
                dissolve_fraction: count(TransitionKind::Dissolve),
                fade_fraction: count(TransitionKind::Fade),
                mean_gradual_duration_s: if gradual.is_empty() {
                    0.0
                } else {
                    gradual.iter().sum::<f64>() / gradual.len() as f64
                },
            },
            color: ColorStyle {
                palette: a.global_palette.clone(),
                mean_color: a.mean_color,
                luma_mean: a.luma_mean,
                luma_std: a.luma_std,
                saturation_mean: a.saturation_mean,
            },
            audio: a.audio,
            format: FormatStyle {
                aspect: a.aspect,
                fps: a.fps,
                cadence: a.cadence.clone(),
            },
            subtitles: a.subtitles,
        }
    }

    /// JSON legible (pretty) para guardar/compartir como archivo propio.
    pub fn to_json(&self) -> Result<String, ProfileError> {
        serde_json::to_string_pretty(self).map_err(|e| ProfileError::Json(e.to_string()))
    }

    pub fn from_json(text: &str) -> Result<Self, ProfileError> {
        let profile: Self =
            serde_json::from_str(text).map_err(|e| ProfileError::Json(e.to_string()))?;
        profile.validate()?;
        Ok(profile)
    }

    /// Digest SHA-256 hex del JSON canónico compacto (orden de campos fijo
    /// por la estructura). Identifica el perfil exacto, bit a bit.
    pub fn digest(&self) -> String {
        let canonical = serde_json::to_string(self).unwrap_or_default();
        let hash = Sha256::digest(canonical.as_bytes());
        hash.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn validate(&self) -> Result<(), ProfileError> {
        let bad = |m: &str| ProfileError::Invalid(m.to_string());
        if self.schema != PROFILE_SCHEMA {
            return Err(ProfileError::BadSchema(self.schema.clone()));
        }
        if self.version != PROFILE_VERSION {
            return Err(ProfileError::UnsupportedVersion(self.version));
        }
        if self.name.trim().is_empty() {
            return Err(bad("nombre vacío"));
        }
        let finite = |x: f64| x.is_finite();
        if !finite(self.reference_duration_s) || self.reference_duration_s < 0.0 {
            return Err(bad("reference_duration_s fuera de rango"));
        }
        if self.shot_duration_sequence_s.is_empty()
            || self
                .shot_duration_sequence_s
                .iter()
                .any(|&d| !finite(d) || d <= 0.0)
        {
            return Err(bad("secuencia de duraciones vacía o no positiva"));
        }
        let fracs = [
            self.transitions.cut_fraction,
            self.transitions.dissolve_fraction,
            self.transitions.fade_fraction,
        ];
        if fracs.iter().any(|&f| !finite(f) || !(0.0..=1.0).contains(&f))
            || (fracs.iter().sum::<f64>() - 1.0).abs() > 0.01
        {
            return Err(bad("fracciones de transición no suman 1"));
        }
        if self.color.palette.is_empty()
            || self.color.palette.iter().any(|p| {
                !finite(p.weight)
                    || !(0.0..=1.0).contains(&p.weight)
                    || [p.color.r, p.color.g, p.color.b]
                        .iter()
                        .any(|&c| !finite(c) || !(0.0..=1.0).contains(&c))
            })
        {
            return Err(bad("paleta vacía o fuera de rango"));
        }
        if let Some(lufs) = self.audio.integrated_lufs
            && (!finite(lufs) || !(-70.0..=0.0).contains(&lufs)) {
                return Err(bad("LUFS fuera de rango [-70, 0]"));
            }
        if self.format.aspect.num == 0 || self.format.fps.num == 0 {
            return Err(bad("formato sin aspecto/fps"));
        }
        Ok(())
    }
}
