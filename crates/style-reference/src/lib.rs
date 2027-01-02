//! Estilo por referencia — Corriente Geodésica, componiendo con el resto de
//! corrientes de EdiT como un solo sistema (paquete nocturno G).
//!
//! Mau entrega un vídeo de referencia; EdiT extrae su *técnica* de edición
//! (ritmo de planos, transiciones, paleta, loudness, formato, subtítulos
//! por señal) como perfil compartible y propone aplicarla a su material
//! con coste visible por corte, reversible y aprobable por digest.
//!
//! Sin IA en lo esencial: estadística de señal determinista y offline.
//! Se transfiere técnica/estilo, nunca contenido, música ni identidad.
//! Sin semántica de planos, la similitud es estadística/estructural.
//!
//! Puntos de conexión (sin invadir paquetes vecinos):
//! - Entrada: frames RGB24 + PCM decodificados (media-io / linear-render
//!   alimentan `VideoSignal`/`AudioSignal`; aquí no hay FFmpeg).
//! - Salida: `Proposal` (segmentos/costes/motivos) para que timeline/
//!   session la conviertan en comandos validados tras aprobar el digest;
//!   LUT `.cube` para color; ganancia/techo para audio. τ(t) (paquete A)
//!   puede remapear `timeline_start_s` sin tocar este crate.

pub mod analyze;
pub mod apply;
pub mod profile;
pub mod signal;
pub mod similarity;

pub use analyze::{
    analyze_audio, analyze_reference, duration_distribution, AnalyzeConfig, AnalyzeError,
    AudioStats, CadenceStats, DurationDistribution, ReferenceAnalysis, RhythmStats, ShotStats,
    SubtitleSignalStyle, Transition, TransitionKind,
};
pub use apply::{
    propose, ApplyConfig, ApplyError, ApprovedProposal, AudioInstruction, ColorInstruction,
    CostBreakdown, Lut3d, Proposal, ProposedSegment, SourceClip,
};
pub use profile::{ProfileError, StyleProfile, PROFILE_SCHEMA, PROFILE_VERSION};
pub use signal::{AudioSignal, Frame, PaletteEntry, Rational, Rgb, VideoSignal};
pub use similarity::{compare, palette_distance, ks_statistic, wasserstein1, CandidateStats, SimilarityReport};
