//! Ruta de entrega unificada: exportar con preset de destino como una
//! operación real del editor, no como una mux manual del llamador.
//!
//! [`exportar_con_preset`] compone en una sola llamada lo que antes el
//! E2E hacía a mano con el proveedor FFmpeg directo:
//!
//! 1. **Evaluación previa con abstención** (`presets::evaluar`): geometría
//!    de la fuente más pequeña del montaje (probe), medición loudness del
//!    audio limpio y regla única de normalización. Si el material no
//!    califica —upscale que inventaría píxeles, silencio sin medición,
//!    techo de true-peak que impide el objetivo, fps del proyecto distinto
//!    del preset, sin audio limpio medible o sin subtítulos— se devuelve
//!    [`ErrorEntrega::Abstencion`] con motivos y **no se crea archivo**.
//! 2. **Render** por el grafo interno compartido con `render_with`:
//!    geometría/fps/bitrates del preset, audio limpio aprobado sustituyendo
//!    a la mezcla del proyecto (sin música ni voz duplicadas) con la
//!    ganancia del plan aplicada y sin limitador que remodelara dinámica,
//!    grade/look y LUT `.cube` validados aplicados tras la concatenación,
//!    subtítulos SRT/WebVTT muxados como `mov_text`.
//! 3. **QC sobre el archivo producido** (`presets::verificar_salida`):
//!    se mide el archivo en staging (ffprobe + loudness del proveedor) y
//!    solo se publica en el destino si pasa chequeo a chequeo. Si falla,
//!    el resultado es [`ErrorEntrega::QcFallido`] con el informe completo
//!    y no queda archivo publicado: nunca un éxito fingido.
//!
//! Medición loudness: `loudnorm` del proveedor FFmpeg (BS.1770) en
//! streaming, para material y salida con el mismo instrumento; la ganancia
//! la decide la regla única (`douno_core::normalization` vía `evaluar`),
//! igual que el medidor de studio. Sin IA: señal y aritmética.
//!
//! TTML de entrada: el proveedor de esta máquina no tiene demuxer TTML
//! (solo muxer), así que un `.ttml` se abstiene con motivo en vez de
//! fingir el mux; studio convierte TTML→SRT/VTT con su modelo completo.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use douno_core::{Project, Rational, TrackKind};
use douno_corrientes::presets::{
    Decision, InformeQc, MaterialMedido, PlanEntrega, PresetEntrega, SalidaMedida, evaluar,
    verificar_salida,
};

use crate::{AudioInterno, RenderInterno, VideoInterno, es_pcm_crudo, render_interno};

/// Audio ya limpio que sustituye a la mezcla del proyecto: PCM crudo
/// f32le estéreo 48 kHz (salida de la limpieza aprobada por streaming de
/// `sequence_audio`) o cualquier contenedor que el proveedor decodifique.
/// `digest_aprobacion` es el digest del registro journalado que aprobó la
/// limpieza, cuando existe; queda en el informe para trazabilidad.
#[derive(Debug, Clone)]
pub struct AudioLimpio {
    pub path: PathBuf,
    pub digest_aprobacion: Option<String>,
}

/// Opciones de la entrega con preset. El preset manda en geometría, fps,
/// objetivo LUFS/techo y bitrates; `draft` solo acelera el encoder
/// (ultrafast/crf 23) para previews con la misma cadena, sin cambiar el
/// contrato de QC del preset que se pase (una preview usa su propio
/// preset derivado, p. ej. 640×360, y se verifica contra él).
#[derive(Debug, Clone)]
pub struct OpcionesEntrega {
    pub preset: PresetEntrega,
    pub audio_limpio: Option<AudioLimpio>,
    /// LUT creativa `.cube` (validada con `douno-color` antes de renderizar).
    pub lut_cube: Option<PathBuf>,
    /// Grade/look de color (se hornea a cubo 33³, como en studio).
    pub grade: Option<douno_color::PreviewGrade>,
    /// Subtítulos SRT/WebVTT a muxear como `mov_text`. El QC del preset
    /// exige subtítulos presentes: sin ellos hay abstención previa.
    pub subtitulos: Option<PathBuf>,
    pub draft: bool,
}

/// Entrega publicada y verificada: plan aplicado + QC chequeo a chequeo.
#[derive(Debug, Clone)]
pub struct InformeEntrega {
    pub preset_id: String,
    pub preset_digest: String,
    pub plan: PlanEntrega,
    pub qc: InformeQc,
    pub salida: SalidaMedida,
    pub audio_digest_aprobacion: Option<String>,
}

/// La entrega no se publicó. Nunca se devuelve éxito con QC fallido ni
/// se crea el archivo destino en abstención o fallo de QC.
#[derive(Debug)]
pub enum ErrorEntrega {
    /// El material no califica para el preset; motivos medibles.
    Abstencion(Vec<String>),
    /// Se renderizó en staging pero el QC del archivo producido falló;
    /// el informe dice qué chequeo, esperado y medido.
    QcFallido(Box<QcFallido>),
    /// Error operativo (proyecto inválido, proveedor, E/S).
    Otro(String),
}

/// Detalle de un QC fallido: plan aplicado, informe chequeo a chequeo
/// y medición del archivo que no se publicó.
#[derive(Debug)]
pub struct QcFallido {
    pub plan: PlanEntrega,
    pub qc: InformeQc,
    pub salida: SalidaMedida,
}

impl fmt::Display for ErrorEntrega {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ErrorEntrega::Abstencion(motivos) => {
                write!(f, "abstención de entrega: {}", motivos.join("; "))
            }
            ErrorEntrega::QcFallido(fallo) => {
                write!(
                    f,
                    "QC de entrega falló, no se publicó:\n{}",
                    fallo.qc.resumen()
                )
            }
            ErrorEntrega::Otro(e) => write!(f, "entrega falló: {e}"),
        }
    }
}
impl std::error::Error for ErrorEntrega {}

fn otro(e: impl fmt::Display) -> ErrorEntrega {
    ErrorEntrega::Otro(e.to_string())
}

struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Motivos previos que no necesitan medición: si hay alguno, abstención
/// antes de tocar el proveedor o crear archivo alguno.
fn motivos_previos(p: &Project, opciones: &OpcionesEntrega) -> Vec<String> {
    let mut motivos = Vec::new();
    let preset = &opciones.preset;
    if let Err(e) = preset.validar() {
        motivos.push(e);
    }
    if preset.codec_video != "h264" || preset.codec_audio != "aac" {
        motivos.push(format!(
            "preset {}: códecs {}/{} no soportados por esta ruta (h264/aac)",
            preset.id, preset.codec_video, preset.codec_audio
        ));
    }
    let fps = p.profile.fps;
    if fps.num as u64 * preset.fps.den as u64 != preset.fps.num as u64 * fps.den as u64 {
        motivos.push(format!(
            "fps del proyecto {}/{} distinto del preset {}/{}: convertir la cadencia cambiaría la duración del montaje, no se hace en silencio",
            fps.num, fps.den, preset.fps.num, preset.fps.den
        ));
    }
    match &opciones.audio_limpio {
        None => motivos.push(
            "sin audio limpio medible (limpieza aprobada): el objetivo LUFS del preset no se puede garantizar sobre la mezcla sin medir, no se adivina ganancia"
                .to_string(),
        ),
        Some(audio) => {
            if !audio.path.is_file() {
                motivos.push(format!(
                    "audio limpio no encontrado: {}",
                    audio.path.display()
                ));
            }
            if audio
                .digest_aprobacion
                .as_deref()
                .is_some_and(|d| d.trim().is_empty())
            {
                motivos.push("digest de aprobación de la limpieza vacío".to_string());
            }
        }
    }
    match &opciones.subtitulos {
        None => motivos.push(
            "sin subtítulos: el QC del preset exige subtítulos presentes en la entrega".to_string(),
        ),
        Some(path) => {
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !path.is_file() {
                motivos.push(format!("subtítulos no encontrados: {}", path.display()));
            } else if ext == "ttml" || ext == "xml" {
                motivos.push(
                    "subtítulos TTML: el proveedor FFmpeg no tiene demuxer TTML en esta máquina; convierte a SRT/WebVTT (studio lo hace con su modelo completo) en vez de fingir el mux"
                        .to_string(),
                );
            } else if ext != "srt" && ext != "vtt" {
                motivos.push(format!(
                    "subtítulos .{ext} no soportados por esta ruta (srt/vtt -> mov_text)"
                ));
            }
        }
    }
    if let Some(lut) = &opciones.lut_cube {
        match fs::read_to_string(lut) {
            Ok(texto) => {
                if let Err(e) = douno_color::advanced::Lut3d::parse(&texto) {
                    motivos.push(format!("LUT {} inválida: {e}", lut.display()));
                }
            }
            Err(e) => motivos.push(format!("LUT {} ilegible: {e}", lut.display())),
        }
    }
    if opciones
        .grade
        .as_ref()
        .is_some_and(|grade| douno_color::advanced::grade_cube(grade, 33).is_none())
    {
        motivos.push("grade/look inválido: no se puede hornear a cubo".to_string());
    }
    motivos
}

fn ffprobe_json(path: &Path) -> Result<serde_json::Value, ErrorEntrega> {
    let mut cmd =
        Command::new(std::env::var_os("DOUNO_FFPROBE").unwrap_or_else(|| "ffprobe".into()));
    cmd.args([
        "-v",
        "error",
        "-show_streams",
        "-show_format",
        "-of",
        "json",
    ])
    .arg(path);
    let out = douno_media_io::checked(&mut cmd).map_err(otro)?;
    serde_json::from_slice(&out.stdout).map_err(otro)
}

/// Geometría útil de la fuente: la más pequeña entre los assets de vídeo
/// del montaje, que es la que manda en el upscale hacia el preset.
fn geometria_fuente(p: &Project) -> Result<(u32, u32), ErrorEntrega> {
    let mut ids: Vec<&str> = Vec::new();
    for t in p.tracks.iter().filter(|t| t.kind == TrackKind::Video) {
        for c in &t.clips {
            if !ids.contains(&c.asset_id.as_str()) {
                ids.push(&c.asset_id);
            }
        }
    }
    if ids.is_empty() {
        return Err(ErrorEntrega::Abstencion(vec![
            "montaje sin clips de vídeo: no hay material que calificar para el preset".to_string(),
        ]));
    }
    let mut geometria: Option<(u32, u32)> = None;
    for id in ids {
        let asset = p
            .assets
            .iter()
            .find(|a| a.id == id)
            .ok_or_else(|| otro("asset missing"))?;
        let probe = ffprobe_json(&asset.path)?;
        let v = probe["streams"]
            .as_array()
            .and_then(|streams| streams.iter().find(|s| s["codec_type"] == "video"))
            .ok_or_else(|| otro(format!("sin stream de vídeo: {}", asset.path.display())))?;
        let ancho = v["width"].as_u64().unwrap_or(0) as u32;
        let alto = v["height"].as_u64().unwrap_or(0) as u32;
        geometria = Some(match geometria {
            None => (ancho, alto),
            Some((w, h)) => (w.min(ancho), h.min(alto)),
        });
    }
    Ok(geometria.unwrap())
}

/// Medición loudness del proveedor (loudnorm BS.1770, streaming):
/// (LUFS integrado, true-peak dBTP); `None` si silencio/sin medición.
fn medir_loudness(path: &Path) -> Result<(Option<f64>, Option<f64>), ErrorEntrega> {
    let mut cmd = douno_media_io::ffmpeg();
    cmd.args(["-v", "info", "-nostdin"]);
    if es_pcm_crudo(path) {
        cmd.args(["-f", "f32le", "-ar", "48000", "-ac", "2"]);
    }
    cmd.arg("-i").arg(path).args([
        "-vn",
        "-af",
        "loudnorm=print_format=json",
        "-f",
        "null",
        "-",
    ]);
    let out = douno_media_io::checked(&mut cmd).map_err(otro)?;
    parse_loudnorm(&String::from_utf8_lossy(&out.stderr))
}

/// Extrae (input_i, input_tp) del bloque JSON de loudnorm en stderr.
/// "-inf" (silencio) se lee como sin medición, no como número.
fn parse_loudnorm(stderr: &str) -> Result<(Option<f64>, Option<f64>), ErrorEntrega> {
    let marca = stderr
        .rfind("\"input_i\"")
        .ok_or_else(|| otro("loudnorm sin informe JSON"))?;
    let inicio = stderr[..marca]
        .rfind('{')
        .ok_or_else(|| otro("loudnorm sin informe JSON"))?;
    let fin = stderr[marca..]
        .find('}')
        .map(|i| marca + i)
        .ok_or_else(|| otro("loudnorm JSON truncado"))?;
    let json: serde_json::Value = serde_json::from_str(&stderr[inicio..=fin]).map_err(otro)?;
    let numero = |clave: &str| -> Option<f64> {
        json[clave]
            .as_str()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite())
    };
    Ok((numero("input_i"), numero("input_tp")))
}

/// Medición del archivo producido para `verificar_salida`.
fn medir_salida(path: &Path, duracion_esperada_s: f64) -> Result<SalidaMedida, ErrorEntrega> {
    let probe = ffprobe_json(path)?;
    let streams = probe["streams"]
        .as_array()
        .ok_or_else(|| otro("salida sin streams"))?;
    let v = streams
        .iter()
        .find(|s| s["codec_type"] == "video")
        .ok_or_else(|| otro("salida sin stream de vídeo"))?;
    let fps_txt = v["avg_frame_rate"].as_str().unwrap_or("0/1");
    let (fps_num, fps_den) = fps_txt
        .split_once('/')
        .and_then(|(n, d)| Some((n.parse::<u32>().ok()?, d.parse::<u32>().ok()?)))
        .unwrap_or((0, 1));
    let duracion_s = probe["format"]["duration"]
        .as_str()
        .and_then(|d| d.parse::<f64>().ok())
        .unwrap_or(0.0);
    let (lufs, tp) = medir_loudness(path)?;
    Ok(SalidaMedida {
        ancho: v["width"].as_u64().unwrap_or(0) as u32,
        alto: v["height"].as_u64().unwrap_or(0) as u32,
        fps: Rational {
            num: fps_num,
            den: fps_den,
        },
        duracion_s,
        duracion_esperada_s,
        lufs_integrado: lufs,
        true_peak_dbtp: tp,
        subtitulos_presentes: streams.iter().any(|s| s["codec_type"] == "subtitle"),
    })
}

/// Exporta el proyecto según el preset, con abstención previa y QC del
/// archivo producido. Ver el módulo para el contrato completo.
pub fn exportar_con_preset(
    p: &Project,
    out: &Path,
    opciones: &OpcionesEntrega,
) -> Result<InformeEntrega, ErrorEntrega> {
    if !out
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("mp4"))
    {
        return Err(otro(
            "la entrega con preset publica MP4; elige una ruta .mp4",
        ));
    }
    if out.exists() {
        return Err(otro("output exists; choose a new path"));
    }
    douno_timeline::validate(p).map_err(otro)?;
    let preset = &opciones.preset;

    // 1. Abstención previa: motivos sin medición + evaluación del preset
    //    sobre el material medido. Nada se crea si no califica.
    let motivos = motivos_previos(p, opciones);
    if !motivos.is_empty() {
        return Err(ErrorEntrega::Abstencion(motivos));
    }
    let audio = opciones.audio_limpio.as_ref().expect("motivos previos");
    let segments = douno_timeline::video_schedule(p).map_err(otro)?;
    let end = segments.last().ok_or_else(|| otro("empty timeline"))?.start
        + segments.last().unwrap().frames;
    let duracion_s = p.profile.samples_at(end) as f64 / douno_core::SR as f64;
    let (ancho_fuente, alto_fuente) = geometria_fuente(p)?;
    let (lufs, tp) = medir_loudness(&audio.path)?;
    let material = MaterialMedido {
        ancho: ancho_fuente,
        alto: alto_fuente,
        fps: p.profile.fps,
        duracion_s,
        lufs_integrado: lufs,
        true_peak_dbtp: tp,
    };
    let plan = match evaluar(preset, &material) {
        Decision::Aceptado(plan) => plan,
        Decision::Abstencion(m) => return Err(ErrorEntrega::Abstencion(m)),
    };

    // 2. Render en staging junto al destino (mismo sistema de archivos
    //    para publicar con hard_link sin sobrescribir nunca).
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = fs::canonicalize(parent).map_err(otro)?;
    let stage = parent.join(format!(
        ".entrega-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(otro)?
            .as_nanos()
    ));
    fs::create_dir(&stage).map_err(otro)?;
    let guard = Stage(stage);
    let stage = &guard.0;
    let mut lut_cubes: Vec<PathBuf> = Vec::new();
    if let Some(grade) = &opciones.grade {
        let cube = douno_color::advanced::grade_cube(grade, 33)
            .ok_or_else(|| otro("grade/look inválido"))?;
        let path = stage.join("grade.cube");
        fs::write(&path, cube).map_err(otro)?;
        lut_cubes.push(path);
    }
    if let Some(lut) = &opciones.lut_cube {
        // Copia a staging: la ruta del filtro queda corta y sin escapes
        // exóticos, y el cubo usado es el validado en motivos_previos.
        let texto = fs::read_to_string(lut).map_err(otro)?;
        douno_color::advanced::Lut3d::parse(&texto).map_err(otro)?;
        let path = stage.join("creative.cube");
        fs::write(&path, texto).map_err(otro)?;
        lut_cubes.push(path);
    }
    let producido = stage.join("entrega.mp4");
    render_interno(
        p,
        &producido,
        &RenderInterno {
            ancho: preset.ancho,
            alto: preset.alto,
            fps: preset.fps,
            video: VideoInterno::Preset {
                bitrate_kbps: preset.bitrate_video_kbps,
                draft: opciones.draft,
            },
            bitrate_audio_kbps: preset.bitrate_audio_kbps,
            audio: AudioInterno::ArchivoLimpio {
                path: &audio.path,
                ganancia_db: plan.normalizacion.gain_db,
            },
            lut_cubes: &lut_cubes,
            subtitulos: opciones.subtitulos.as_deref(),
        },
    )
    .map_err(otro)?;

    // 3. QC sobre el archivo producido; publicar solo si pasa todo.
    let salida = medir_salida(&producido, duracion_s)?;
    let qc = verificar_salida(preset, &salida);
    if !qc.pasa_todo() {
        return Err(ErrorEntrega::QcFallido(Box::new(QcFallido {
            plan,
            qc,
            salida,
        })));
    }
    let destino = parent.join(out.file_name().ok_or_else(|| otro("missing output name"))?);
    fs::hard_link(&producido, &destino).map_err(otro)?;
    Ok(InformeEntrega {
        preset_id: preset.id.clone(),
        preset_digest: preset.digest(),
        plan,
        qc,
        salida,
        audio_digest_aprobacion: audio.digest_aprobacion.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use douno_core::{Asset, Clip, ClipMap, MusicMap, OutputProfile, Track};

    fn proyecto() -> Project {
        Project {
            schema: douno_core::SCHEMA,
            seed: 1,
            tone: "test".into(),
            profile: OutputProfile {
                width: 1280,
                height: 720,
                fps: Rational { num: 30, den: 1 },
            },
            music: "music.wav".into(),
            music_map: MusicMap {
                schema: douno_core::SCHEMA,
                hash: "music".into(),
                analyzer: "test".into(),
                sample_rate: douno_core::SR,
                duration: douno_core::SR * 8,
                bpm: None,
                confidence: 0.0,
                meter_candidate: None,
                beats: vec![],
                energy: vec![],
                sections: vec![],
            },
            assets: vec![Asset {
                id: "material".into(),
                path: "material.mp4".into(),
                map: ClipMap {
                    schema: douno_core::SCHEMA,
                    hash: "material".into(),
                    analyzer: "test".into(),
                    duration: douno_core::SR * 10,
                    motion: vec![],
                    scene_candidates: vec![],
                    voice_candidates: vec![],
                    has_audio: true,
                },
            }],
            tracks: vec![Track {
                id: 1,
                kind: TrackKind::Video,
                clips: vec![Clip {
                    id: 1,
                    asset_id: "material".into(),
                    start_frame: 0,
                    frames: 240,
                    source_start: 0,
                    locked: false,
                }],
            }],
            commands: vec![],
            notes: vec![],
        params: Default::default(),
    }
    }

    fn opciones() -> OpcionesEntrega {
        let mut preset = douno_corrientes::presets::buscar("horizontal-1080p30").unwrap();
        preset.ancho = 1280;
        preset.alto = 720;
        OpcionesEntrega {
            preset,
            audio_limpio: None,
            lut_cube: None,
            grade: None,
            subtitulos: None,
            draft: false,
        }
    }

    #[test]
    fn abstencion_previa_sin_audio_ni_subtitulos_no_crea_archivo() {
        let dir = std::env::temp_dir().join(format!("edit-entrega-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let out = dir.join("entrega.mp4");
        match exportar_con_preset(&proyecto(), &out, &opciones()) {
            Err(ErrorEntrega::Abstencion(motivos)) => {
                assert!(
                    motivos.iter().any(|m| m.contains("audio limpio")),
                    "{motivos:?}"
                );
                assert!(
                    motivos.iter().any(|m| m.contains("subtítulos")),
                    "{motivos:?}"
                );
            }
            otro => panic!("debió abstenerse: {otro:?}"),
        }
        assert!(!out.exists(), "la abstención no crea archivo");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_loudnorm_y_silencio() {
        let stderr = "[Parsed_loudnorm_0 @ 0x0] \n{\n\t\"input_i\" : \"-14.20\",\n\t\"input_tp\" : \"-3.10\"\n}\n[out] done";
        assert_eq!(parse_loudnorm(stderr).unwrap(), (Some(-14.20), Some(-3.10)));
        let silencio = "{\"input_i\" : \"-inf\", \"input_tp\" : \"-inf\"}";
        assert_eq!(parse_loudnorm(silencio).unwrap(), (None, None));
        assert!(parse_loudnorm("sin json").is_err());
    }

    #[test]
    fn abstencion_fps_ttml_y_lut_invalida() {
        let mut p = proyecto();
        p.profile.fps = Rational { num: 24, den: 1 };
        let mut op = opciones();
        op.audio_limpio = Some(AudioLimpio {
            path: "no-existe.f32".into(),
            digest_aprobacion: Some("  ".into()),
        });
        let dir = std::env::temp_dir().join(format!("edit-entrega2-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let ttml = dir.join("subs.ttml");
        fs::write(&ttml, "<tt/>").unwrap();
        let lut = dir.join("mala.cube");
        fs::write(&lut, "no es un cubo").unwrap();
        op.subtitulos = Some(ttml);
        op.lut_cube = Some(lut);
        let motivos = motivos_previos(&p, &op);
        assert!(
            motivos.iter().any(|m| m.contains("fps del proyecto")),
            "{motivos:?}"
        );
        assert!(motivos.iter().any(|m| m.contains("TTML")), "{motivos:?}");
        assert!(motivos.iter().any(|m| m.contains("LUT")), "{motivos:?}");
        assert!(motivos.iter().any(|m| m.contains("digest")), "{motivos:?}");
        let _ = fs::remove_dir_all(&dir);
    }
}
