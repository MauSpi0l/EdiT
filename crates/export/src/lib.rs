pub mod consumidor;
pub mod entrega_preset;
pub mod entrega_unificada;
pub mod formatos;
pub mod cola_entrega;
pub mod loudness;
pub mod qc_senal;
pub mod render_plan;
mod native;
use douno_core::*;
pub use douno_media_io::native::PerfilY4m;
use douno_media_io::{checked, ffmpeg};
pub use entrega_preset::{
    ArchivoQc, BitrateFijo, InformeEntregaNativa, PresetNativo, QcEntrega, TOLERANCIA_BITRATE_FIJO,
    exportar_preset_nativo, exportar_preset_nativo_con_bitrate,
    exportar_preset_nativo_con_revision,
};
pub use render_plan::{
    Calidad, IdentidadDocumento, IdentidadMezcla, ParityReceipt, RenderPlan,
    grafo_desde_opciones, recibo_paridad,
};
pub use entrega_unificada::{
    EstadoFila, FORMATOS_NO_APLICABLES, FilaPlan, FormatoEntrega, InformeEntregaUnificada,
    PlanEntregaUnificada, QcFormato, entregar_todo, plan_entrega_unificada,
};
pub use loudness::{InformeLoudness, MedicionLoudness, ObjetivoLoudness};
pub use qc_senal::{AnalizadorQcSenal, HallazgoQc, InformeQcSenal, UmbralesQcSenal};
pub use cola_entrega::{
    ColaEntrega, EstadoTrabajo, InformeCola, ProgresoCola, TrabajoEntrega,
};
pub use consumidor::{
    ArtefactoWeb, ConsumoParams, ReciboConsumo, SalidaExport, TrabajoColaParams, aplicar_preview_rgb8,
    aplicar_salida_export,
    consumir_params, cuadro_preview_en_muestra, cuadro_vfr_en_muestra, fusionar_opciones,
    entregar_cola_desde_params, entregar_cola_desde_params_con_control,
    entregar_desde_params, entregar_desde_params_con_control, render_con_params,
};
pub use native::{
    AjusteMezcla, BalanceTramo, ControlEntrega, CueNativo, EfectoNativo, ENTREGA_CANCELADA,
    EstabilizacionNativa, FormatoSubtitulos, monitor_51_a_estereo, niveles_canales_db,
    FxClipConsumo, GranoConsumo, InformeNativo, LimpiezaNativa, MatrizTramo, MezclaConsumo,
    OpcionesNativas,
    OpacidadConsumo, RetimeNativo, TituloNativo, TransicionNativa, escribir_subtitulos,
    parse_srt_cues,
};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Native,
    /// Entrega MP4 comprimida del motor propio (preset
    /// `mp4_distribucion`): lo que `auto` entrega para `.mp4`
    /// desde que los encoders propios están medidos
    /// (2026-12-28); antes era la excepción FFmpeg declarada.
    NativeDistribucion,
    External,
}
/// Decisión de exportación con motivo y frontera declarada, mismo
/// contrato que `douno_media_io::motor::Decision`: en `auto` el
/// motor nuestro trabaja por defecto — Y4M+WAV o MP4 de
/// distribución comprimido propio — y FFmpeg solo si se pide
/// explícitamente.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionExport {
    pub backend: Backend,
    pub motivo: String,
    pub excepcion: bool,
}

impl Backend {
    /// Como [`Backend::select`] pero devolviendo motivo y si FFmpeg
    /// trabaja como excepción declarada de `auto`.
    pub fn decidir(out: &Path, requested: &str) -> Result<DecisionExport> {
        let backend = Self::select(out, requested)?;
        let auto = requested.eq_ignore_ascii_case("auto");
        let mp4 = out
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("mp4"));
        let (motivo, excepcion) = match (backend, auto) {
            (Backend::Native, true) => (
                "auto: motor nuestro por defecto; salida Y4M + WAV sidecar sin FFmpeg".into(),
                false,
            ),
            (Backend::NativeDistribucion, _) => (
                "auto: motor nuestro por defecto; MP4 de distribución comprimido propio (preset mp4_distribucion, con QC por re-decodificación), sin FFmpeg".into(),
                false,
            ),
            (Backend::Native, false) if mp4 => (
                "MP4 máster sin comprimir del motor propio (preset mp4_pcm: raw RGB24 + PCM sowt, loudness y QC); el comprimido es el preset mp4_distribucion".into(),
                false,
            ),
            (Backend::Native, false) => ("motor nativo pedido explícitamente".into(), false),
            (Backend::External, true) => (
                "auto: excepción declarada".into(),
                true,
            ),
            (Backend::External, false) => {
                ("proveedor FFmpeg pedido explícitamente".into(), false)
            }
        };
        Ok(DecisionExport {
            backend,
            motivo,
            excepcion,
        })
    }
    /// Selección de motor de exportación, mismo vocabulario que
    /// `douno_media_io::motor`: `auto|nativo|ffmpeg|craft` (alias
    /// históricos `native|external`). Sin fallback silencioso: pedir
    /// nativo para `.mp4` o Craft para exportar se abstiene con el
    /// motivo, no se sustituye por FFmpeg. Mapa completo en
    /// `docs/MOTOR-NATIVO-Y-FFMPEG.md`.
    pub fn select(out: &Path, requested: &str) -> Result<Self> {
        let y4m = douno_media_io::native::is_y4m(out);
        let mp4 = out
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("mp4"));
        match requested.to_ascii_lowercase().as_str() {
            "auto" if y4m => Ok(Self::Native),
            // auto + MP4 = entrega comprimida del motor propio
            // (preset mp4_distribucion); ya no es excepción FFmpeg.
            "auto" if mp4 => Ok(Self::NativeDistribucion),
            // MP4 pedido al motor propio = máster sin comprimir
            // (preset mp4_pcm), elección explícita de archivo.
            "nativo" | "native" if y4m || mp4 => Ok(Self::Native),
            "nativo" | "native" => Err(
                "abstención de motor: el motor propio entrega Y4M + WAV o                  MP4 máster sin comprimir; ese contenedor no está en su                  perfil (pide .y4m, .mp4 máster o la entrega comprimida)"
                    .into(),
            ),
            "ffmpeg" | "external" | "externo" if mp4 => Ok(Self::External),
            "ffmpeg" | "external" | "externo" => Err(
                "abstención de motor: la ruta FFmpeg de exportación muxea                  .mp4; para .y4m + WAV usa --backend nativo"
                    .into(),
            ),
            "craft" => Err(
                "abstención de motor: el puente Craft no tiene contrato de                  exportación/mux (solo audio-mono48 y fotograma preview);                  no se sustituye por otro motor"
                    .into(),
            ),
            "auto" => Err(
                "abstención de motor: salida sin ruta conocida; usa .y4m                  o .mp4 (ambos del motor propio en auto)"
                    .into(),
            ),
            otro => Err(format!(
                "motor desconocido {otro:?}: usa auto, nativo, ffmpeg o craft"
            )
            .into()),
        }
    }
    pub fn nombre(self) -> &'static str {
        match self {
            Backend::Native | Backend::NativeDistribucion => "nativo",
            Backend::External => "ffmpeg",
        }
    }
}
fn seconds(s: u64) -> String {
    format!("{:.9}", s as f64 / SR as f64)
}
pub fn dimensions(p: &OutputProfile, draft: bool) -> (u32, u32) {
    let (mut w, mut h) = (p.width, p.height);
    if draft {
        while w.max(h) > 640 {
            w = (w / 2).max(2) & !1;
            h = (h / 2).max(2) & !1;
        }
    }
    (w, h)
}
pub fn render(p: &Project, out: &Path, draft: bool) -> Result<()> {
    render_with(p, out, draft, Backend::select(out, "auto")?, "mpeg4")
}

/// Entrega nativa con color (grade/LUT) y sidecars de subtítulos:
/// Y4M + WAV + SRT/VTT/TTML sin invocar FFmpeg. Abstención con
/// motivo fuera de perfil, antes de crear archivos.
pub fn render_nativo_con(
    p: &Project,
    out: &Path,
    draft: bool,
    opciones: &OpcionesNativas,
) -> Result<InformeNativo> {
    if !douno_media_io::native::is_y4m(out) {
        return Err(
            "abstención de motor: render_nativo_con escribe Y4M + WAV; para MP4 máster o PNG usa exportar_preset_nativo"
                .into(),
        );
    }
    native::render_con(p, out, draft, opciones)
}
pub fn render_with(
    p: &Project,
    out: &Path,
    draft: bool,
    backend: Backend,
    codec: &str,
) -> Result<()> {
    // La ruta externa legacy mantiene su puerta compatible
    // (24/30/60); las nativas son el compositor racional y
    // consumen geometría/fps de salida pedidos en params.
    if backend == Backend::External {
        douno_timeline::validate(p)?;
    } else {
        douno_timeline::validate_native(p)?;
    }
    let kind = match backend {
        Backend::Native => "nativo",
        Backend::NativeDistribucion => "auto",
        Backend::External => "ffmpeg",
    };
    if Backend::select(out, kind)? != backend {
        return Err("abstención de motor: la ruta pedida no casa con la salida".into());
    }
    // Los params del proyecto se consumen de verdad en la ruta
    // nativa (color/audio/motion/vfx/export/subtítulos/timeline);
    // en la ruta FFmpeg no hay consumidor y se abstiene nombrando
    // los params en vez de ignorarlos en silencio.
    let consumo = consumir_params(p);
    if backend == Backend::External && !consumo.recibo.aplicados.is_empty() {
        return Err(format!(
            "abstención de motor: {} param(s) del proyecto sin consumidor en la ruta FFmpeg ({}); usa el motor nativo o entregar_desde_params",
            consumo.recibo.aplicados.len(),
            consumo.recibo.aplicados.join("; ")
        )
        .into());
    }
    let (proyecto, opciones) = aplicar_salida_export(p, &consumo);
    if backend == Backend::NativeDistribucion {
        return exportar_preset_nativo(
            &proyecto,
            out,
            draft,
            &opciones,
            PresetNativo::Mp4Distribucion,
        )
        .map(|_| ());
    }
    if backend == Backend::Native {
        // MP4 al motor propio = preset máster sin comprimir con
        // loudness y QC (antes se abstenía: el muxer ya existe).
        if out
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("mp4"))
        {
            return exportar_preset_nativo(&proyecto, out, draft, &opciones, PresetNativo::Mp4Pcm)
                .map(|_| ());
        }
        return native::render_con(&proyecto, out, draft, &opciones).map(|_| ());
    }
    let (w, h) = dimensions(&p.profile, draft);
    render_interno(
        p,
        out,
        &RenderInterno {
            ancho: w,
            alto: h,
            fps: p.profile.fps,
            video: VideoInterno::Legado { codec, draft },
            bitrate_audio_kbps: 160,
            audio: AudioInterno::Proyecto,
            lut_cubes: &[],
            subtitulos: None,
        },
    )
}

/// Audio del grafo interno: la mezcla del proyecto (voz + música con
/// ducking y limitador, comportamiento histórico de `render_with`) o un
/// archivo de audio ya limpio que sustituye a toda la mezcla del proyecto
/// —sin música ni voz duplicadas— con la ganancia de normalización del
/// plan de entrega y sin limitador: el techo ya lo garantiza `evaluar`.
pub(crate) enum AudioInterno<'a> {
    Proyecto,
    ArchivoLimpio { path: &'a Path, ganancia_db: f64 },
}

pub(crate) enum VideoInterno<'a> {
    Legado {
        codec: &'a str,
        draft: bool,
    },
    /// H.264 con bitrate objetivo/máximo del preset de entrega.
    Preset {
        bitrate_kbps: u32,
        draft: bool,
    },
}

/// Parámetros del grafo externo compartido por `render_with` (legado) y
/// por la ruta de entrega con preset (`entrega::exportar_con_preset`).
pub(crate) struct RenderInterno<'a> {
    pub ancho: u32,
    pub alto: u32,
    pub fps: Rational,
    pub video: VideoInterno<'a>,
    pub bitrate_audio_kbps: u32,
    pub audio: AudioInterno<'a>,
    /// Cubos `.cube` ya validados, aplicados en orden tras la concatenación
    /// (grade/look primero, LUT creativa después, como en studio).
    pub lut_cubes: &'a [PathBuf],
    /// SRT/WebVTT a muxear como `mov_text`.
    pub subtitulos: Option<&'a Path>,
}

/// Escapa una ruta para usarla como valor entre comillas en un filtro.
pub(crate) fn escapar_ruta_filtro(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "\\\\")
        .replace('\'', "\\'")
        .replace(':', "\\:")
}

/// ¿Es un PCM crudo f32le estéreo 48 kHz (salida de la limpieza por
/// streaming de `sequence_audio`) en vez de un contenedor decodificable?
pub(crate) fn es_pcm_crudo(path: &Path) -> bool {
    path.extension().is_some_and(|e| {
        e.eq_ignore_ascii_case("f32")
            || e.eq_ignore_ascii_case("raw")
            || e.eq_ignore_ascii_case("pcm")
    })
}

pub(crate) fn render_interno(p: &Project, out: &Path, params: &RenderInterno) -> Result<()> {
    douno_timeline::validate(p)?;
    if out.exists() {
        return Err("output exists; choose a new path".into());
    }
    let segments = douno_timeline::video_schedule(p)?;
    let end = segments.last().ok_or("empty timeline")?.start + segments.last().unwrap().frames;
    let (w, h) = (params.ancho, params.alto);
    let fps = format!("{}/{}", params.fps.num, params.fps.den);
    let duration = seconds(p.profile.samples_at(end));
    let audio_clips: Vec<_> = match params.audio {
        AudioInterno::ArchivoLimpio { .. } => Vec::new(),
        AudioInterno::Proyecto => p
            .tracks
            .iter()
            .flat_map(|t| {
                t.clips.iter().filter_map(move |c| {
                    let a = p.assets.iter().find(|a| a.id == c.asset_id)?;
                    let active = a.map.has_audio
                        && (t.kind == TrackKind::Audio
                            || a.map.voice_candidates.iter().any(|s| {
                                s.start < c.source_start + p.profile.samples_at(c.frames)
                                    && s.end > c.source_start
                            }));
                    if active { Some((c, a)) } else { None }
                })
            })
            .collect(),
    };
    if segments.len() + audio_clips.len() > 128 {
        return Err("external reference renderer supports up to 128 segment/audio inputs per export; chunking pending".into());
    }
    let mut cmd = ffmpeg();
    cmd.args([
        "-v",
        "error",
        "-nostdin",
        "-n",
        "-filter_complex_threads",
        "1",
    ]);
    let mut filters = Vec::new();
    let mut video_labels = String::new();
    let mut input = 0usize;
    for (i, s) in segments.iter().enumerate() {
        if let Some(c) = &s.clip {
            let a = p
                .assets
                .iter()
                .find(|a| a.id == c.asset_id)
                .ok_or("asset missing")?;
            let dur = seconds(p.profile.samples_at(c.frames));
            cmd.args(["-ss", &seconds(c.source_start), "-t", &dur, "-i"])
                .arg(&a.path);
            filters.push(format!("[{input}:v:0]fps={fps},scale={w}:{h}:force_original_aspect_ratio=decrease:force_divisible_by=2,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,format=yuv420p,tpad=stop_mode=clone:stop_duration=1,trim=end_frame={},setpts=PTS-STARTPTS[v{i}]", s.frames));
            input += 1;
        } else {
            filters.push(format!(
                "color=c=black:s={w}x{h}:r={fps},trim=end_frame={},setpts=PTS-STARTPTS[v{i}]",
                s.frames
            ));
        }
        video_labels.push_str(&format!("[v{i}]"));
    }
    let mut cadena_video = format!("{video_labels}concat=n={}:v=1:a=0", segments.len());
    for cube in params.lut_cubes {
        cadena_video.push_str(&format!(",lut3d=file='{}'", escapar_ruta_filtro(cube)));
    }
    cadena_video.push_str("[v]");
    filters.push(cadena_video);
    match &params.audio {
        AudioInterno::ArchivoLimpio { path, ganancia_db } => {
            if es_pcm_crudo(path) {
                cmd.args(["-f", "f32le", "-ar", "48000", "-ac", "2"]);
            }
            cmd.arg("-i").arg(path);
            filters.push(format!(
                "[{input}:a:0]aresample=48000,aformat=channel_layouts=stereo,apad,atrim=duration={duration},asetpts=PTS-STARTPTS,volume={ganancia_db:.3}dB[a]"
            ));
            input += 1;
        }
        AudioInterno::Proyecto => {
            let mut audio_labels = String::new();
            for (i, (c, a)) in audio_clips.iter().enumerate() {
                let dur = seconds(p.profile.samples_at(c.frames));
                let samples = p.profile.samples_at(c.start_frame);
                cmd.args(["-ss", &seconds(c.source_start), "-t", &dur, "-i"])
                    .arg(&a.path);
                filters.push(format!("[{input}:a:0]aresample=48000,aformat=channel_layouts=stereo,apad,atrim=duration={dur},asetpts=PTS-STARTPTS,adelay={samples}S:all=1,apad,atrim=duration={duration}[a{i}]"));
                audio_labels.push_str(&format!("[a{i}]"));
                input += 1;
            }
            cmd.arg("-i").arg(&p.music);
            filters.push(format!("[{input}:a:0]aresample=48000,aformat=channel_layouts=stereo,apad,atrim=duration={duration},asetpts=PTS-STARTPTS,volume=0.9[music]"));
            if audio_clips.is_empty() {
                filters.push("[music]alimiter=limit=0.95:latency=1[a]".into());
            } else {
                filters.push(format!("{audio_labels}amix=inputs={}:duration=longest:normalize=0,asplit=2[voice][side]", audio_clips.len()));
                filters.push("[music][side]sidechaincompress=threshold=0.025:ratio=8:attack=15:release=250[ducked]".into());
                filters.push("[ducked][voice]amix=inputs=2:duration=longest:normalize=0,alimiter=limit=0.95:latency=1[a]".into());
            }
            input += 1;
        }
    }
    let indice_subtitulos = params.subtitulos.map(|path| {
        cmd.arg("-i").arg(path);
        let indice = input;
        input += 1;
        indice
    });
    let _ = input;
    cmd.args([
        "-filter_complex",
        &filters.join(";"),
        "-map",
        "[v]",
        "-map",
        "[a]",
        "-r",
        &fps,
    ]);
    if let Some(indice) = indice_subtitulos {
        cmd.args(["-map", &format!("{indice}:s"), "-c:s", "mov_text"]);
    }
    match &params.video {
        VideoInterno::Legado { codec, draft } => match *codec {
            "mpeg4" => {
                cmd.args(["-c:v", "mpeg4", "-q:v", if *draft { "7" } else { "3" }]);
            }
            "h264" => {
                cmd.args([
                    "-c:v",
                    "libx264",
                    "-preset",
                    if *draft { "ultrafast" } else { "medium" },
                    "-crf",
                    if *draft { "28" } else { "18" },
                ]);
            }
            _ => return Err("unsupported codec (mpeg4 or h264)".into()),
        },
        VideoInterno::Preset {
            bitrate_kbps,
            draft,
        } => {
            cmd.args([
                "-c:v",
                "libx264",
                "-preset",
                if *draft { "ultrafast" } else { "veryfast" },
                "-crf",
                if *draft { "23" } else { "18" },
                "-b:v",
                &format!("{bitrate_kbps}k"),
                "-maxrate",
                &format!("{bitrate_kbps}k"),
                "-bufsize",
                &format!("{}k", bitrate_kbps * 2),
            ]);
        }
    }
    cmd.args([
        "-c:a",
        "aac",
        "-b:a",
        &format!("{}k", params.bitrate_audio_kbps),
        "-t",
        &duration,
        "-movflags",
        "+faststart",
    ])
    .arg(out);
    checked(&mut cmd)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backend_selection() {
        assert_eq!(
            Backend::select(Path::new("a.mp4"), "auto").unwrap(),
            Backend::NativeDistribucion
        );
        assert_eq!(
            Backend::select(Path::new("a.y4m"), "auto").unwrap(),
            Backend::Native
        );
        assert_eq!(
            Backend::select(Path::new("a.mp4"), "native").unwrap(),
            Backend::Native
        );
        assert!(Backend::select(Path::new("a.mkv"), "auto").is_err());
        // Vocabulario de motor + abstención con motivo, sin fallback.
        assert_eq!(
            Backend::select(Path::new("a.y4m"), "nativo").unwrap(),
            Backend::Native
        );
        assert_eq!(
            Backend::select(Path::new("a.mp4"), "ffmpeg").unwrap(),
            Backend::External
        );
        // MP4 al motor propio: máster sin comprimir, motivo visible.
        let d = Backend::decidir(Path::new("a.mp4"), "nativo").unwrap();
        assert_eq!(d.backend, Backend::Native);
        assert!(d.motivo.contains("preset mp4_pcm"), "{}", d.motivo);
        let err = Backend::select(Path::new("a.mkv"), "nativo").unwrap_err();
        assert!(err.to_string().contains("no está en su"), "{err}");
        // auto: nuestro por defecto también en MP4 comprimido.
        let d = Backend::decidir(Path::new("a.y4m"), "auto").unwrap();
        assert_eq!(d.backend, Backend::Native);
        assert!(!d.excepcion);
        let d = Backend::decidir(Path::new("a.mp4"), "auto").unwrap();
        assert_eq!(d.backend, Backend::NativeDistribucion);
        assert!(
            !d.excepcion && d.motivo.contains("mp4_distribucion"),
            "{}",
            d.motivo
        );
        let d = Backend::decidir(Path::new("a.mp4"), "ffmpeg").unwrap();
        assert!(!d.excepcion);
        let err = Backend::select(Path::new("a.mp4"), "craft").unwrap_err();
        assert!(err.to_string().contains("no tiene contrato"), "{err}");
        assert!(Backend::select(Path::new("a.mp4"), "gpu").is_err());
    }
    #[test]
    fn draft_dimensions() {
        let p = OutputProfile {
            width: 1080,
            height: 1920,
            fps: Rational { num: 30, den: 1 },
        };
        assert_eq!(dimensions(&p, true), (270, 480));
        assert_eq!(dimensions(&p, false), (1080, 1920));
    }
    #[test]
    fn pcm_crudo_y_escape_de_ruta() {
        assert!(es_pcm_crudo(Path::new("limpio.f32")));
        assert!(es_pcm_crudo(Path::new("limpio.RAW")));
        assert!(!es_pcm_crudo(Path::new("limpio.wav")));
        assert_eq!(
            escapar_ruta_filtro(Path::new("/tmp/a:b/c'd.cube")),
            "/tmp/a\\:b/c\\'d.cube"
        );
    }
}

pub mod entrega;
pub mod studio;
