//! Percepción selectiva del MCP nativo sobre el journal ligado:
//! niveles 0..=6 del contrato compartido (`douno_core::mcp_contract`),
//! servidos compactos y solo desde datos/mediciones reales del
//! motor. Lo que no existe se abstiene nombrando el insumo exacto:
//! píxeles desde el proof compuesto real (`sequence::proof`),
//! loudness/beats desde un extracto de audio renderizado y medido
//! (BS.1770 + análisis de ritmo), transcripción solo desde cues del
//! documento (Whisper/panel), entidades solo desde composiciones,
//! efectos y roles que el documento trae. Nada se inventa.
use crate::{commands, mezcla_cues, sequence, sequence_audio, Result, Runner};
use douno_core::mcp_contract as mc;
use douno_core::project_v2::{Role, Source};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

struct TempDir(PathBuf);
impl TempDir {
    fn new() -> Result<Self> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("edit-mcp-perc-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Estadísticas de píxeles reales de un PPM P6 del proof: media RGB,
/// histograma de luma en 8 bins y scopes compactos por canal
/// (min/media/max). Es medición del frame compuesto, no del fuente
/// ni nits calibrados HDR, y así se declara.
fn pixel_stats(path: &Path) -> Result<Value> {
    let bytes = std::fs::read(path)?;
    let mut lines = bytes.splitn(4, |&b| b == b'\n');
    if lines.next() != Some(b"P6".as_slice()) {
        return Err("proof no es PPM P6".into());
    }
    let size = std::str::from_utf8(lines.next().ok_or("proof sin tamaño")?)?;
    let dims: Vec<usize> = size
        .split_whitespace()
        .map(str::parse)
        .collect::<std::result::Result<_, _>>()?;
    if dims.len() != 2 || dims.iter().any(|&v| v == 0 || v > 480) || lines.next() != Some(b"255".as_slice()) {
        return Err("geometría de proof inválida".into());
    }
    let rgb = lines.next().ok_or("proof sin píxeles")?;
    let (w, h) = (dims[0], dims[1]);
    if rgb.len() != w * h * 3 {
        return Err("longitud RGB del proof inválida".into());
    }
    let n = (w * h) as f64;
    let mut sum = [0f64; 3];
    let mut min = [255u8; 3];
    let mut max = [0u8; 3];
    let mut hist = [0u64; 8];
    for px in rgb.chunks_exact(3) {
        for c in 0..3 {
            sum[c] += f64::from(px[c]);
            min[c] = min[c].min(px[c]);
            max[c] = max[c].max(px[c]);
        }
        let luma = (0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2])) / 255.0;
        hist[((luma * 8.0) as usize).min(7)] += 1;
    }
    Ok(json!({
        "grid": [w, h],
        "sha256": format!("{:x}", Sha256::digest(&bytes)),
        "mean_rgb": [r3(sum[0] / n / 255.0), r3(sum[1] / n / 255.0), r3(sum[2] / n / 255.0)],
        "luma_hist8": hist.iter().map(|c| r3(*c as f64 / n)).collect::<Vec<_>>(),
        "scopes": {
            "r": [min[0], r3(sum[0] / n), max[0]],
            "g": [min[1], r3(sum[1] / n), max[1]],
            "b": [min[2], r3(sum[2] / n), max[2]],
            "nota": "min/media/max 0..255 del proof SDR compuesto; no nits HDR calibrados"
        }
    }))
}

/// Loudness + beats medidos sobre un extracto renderizado de la
/// mezcla real (máx. `MAX_AUDIO_EXCERPT_S` s desde `at` o 0).
fn audio_metrics(journal: &Path, doc: &crate::migration::Document, at: Option<u64>, tmp: &Path) -> std::result::Result<Value, String> {
    let hay_audio = doc
        .sequence
        .tracks
        .iter()
        .any(|t| matches!(t.role, Role::Dialogue | Role::Music) && !t.items.is_empty());
    if !hay_audio {
        return Err("sin items de dialogo/musica en la secuencia: loudness/beats no medibles; insumo: pista de audio con media registrada".into());
    }
    let fps = doc.sequence.profile.fps;
    let start_frame = at.unwrap_or(0);
    let start = (u128::from(start_frame) * 48_000 * u128::from(fps.den) / u128::from(fps.num)) as u64;
    let total = u64::try_from(doc.sequence.samples).map_err(|_| "samples invalidos")?;
    if start >= total {
        return Err(format!("at={start_frame} fuera de la secuencia ({total} muestras)"));
    }
    let count = (mc::MAX_AUDIO_EXCERPT_S * 48_000).min(total - start);
    let mut mix = mezcla_cues::mezcla(doc)
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    // La medición no es una entrega: la revisión esperada de la
    // mezcla guardada no debe bloquear medir el estado actual.
    mix.expected_revision = None;
    mix.expected_document_sha256 = None;
    let out = tmp.join("extracto.raw");
    let cache = tmp.join("cache");
    sequence_audio::render(journal, &out, &cache, start, count, &mix, &Runner::default(), 2048)
        .map_err(|e| format!("extracto de audio no renderizable: {e}"))?;
    let loud = crate::audio_loudness::measure_raw_excerpt(&out, count, &Runner::default())
        .map_err(|e| format!("loudness no medible: {e}"))?;
    // Beats sobre el mismo extracto (mono), análisis real de ritmo.
    let raw = std::fs::read(&out).map_err(|e| e.to_string())?;
    let mono: Vec<f32> = raw
        .chunks_exact(8)
        .map(|b| {
            let l = f32::from_le_bytes(b[..4].try_into().unwrap());
            let r = f32::from_le_bytes(b[4..].try_into().unwrap());
            (l + r) / 2.0
        })
        .collect();
    let mapa = douno_audio_analysis::analyze(&mono, format!("{:x}", Sha256::digest(&raw)));
    let beats_f: Vec<u64> = mapa
        .beats
        .iter()
        .take(32)
        .map(|b| doc.sequence.profile.frame_at(start + b.sample))
        .collect();
    Ok(json!({
        "extracto": {"desde_frame": start_frame, "muestras": count, "s": r3(count as f64 / 48000.0)},
        "loudness": {
            "integrated_lufs": loud.integrated_lufs.map(r3),
            "momentary_max_lufs": loud.momentary_max_lufs.map(r3),
            "short_term_max_lufs": loud.short_term_max_lufs.map(r3),
            "true_peak_dbtp": loud.estimated_true_peak_db.map(r3),
            "lra_lu": loud.loudness_range_lu.map(r3),
            "nota": "BS.1770 sobre la mezcla renderizada del extracto, no de toda la secuencia si dura mas"
        },
        "ritmo": {
            "bpm": mapa.bpm.map(|b| r3(f64::from(b))),
            "conf": r3(f64::from(mapa.confidence)),
            "beats_n": mapa.beats.len(),
            "beats_f": beats_f,
            "secciones": mapa.sections.iter().take(16).map(|s| json!([
                serde_json::to_value(&s.kind).unwrap_or(Value::Null),
                doc.sequence.profile.frame_at(start + s.span.start),
                doc.sequence.profile.frame_at(start + s.span.end),
                r3(f64::from(s.confidence)),
            ])).collect::<Vec<_>>(),
        }
    }))
}

/// Percepción lv0..=6 del journal ligado. `tgt`: id de item o track.
pub fn percepcion(journal: &Path, lv: u8, tgt: Option<&str>, at: Option<u64>) -> Result<Value> {
    if lv > mc::MAX_PERCEPTION_LV {
        return Err(format!("lv fuera de 0..={}", mc::MAX_PERCEPTION_LV).into());
    }
    let view = commands::view(journal)?;
    let doc = &view.document;
    let seq = &doc.sequence;
    let fps = f64::from(seq.profile.fps.num) / f64::from(seq.profile.fps.den.max(1));
    let mut abs: Vec<Value> = vec![];
    let item_ok = |id: &str, track: &str| tgt.is_none_or(|t| t == id || t == track);
    let mut v = json!({
        "v": mc::CONTRACT_V, "contrato": mc::digest(), "lv": lv,
        "revision": view.status.revision, "document_sha256": view.status.document_sha256,
        "undo": view.status.undo_depth, "redo": view.status.redo_depth,
        "pf": [seq.profile.width, seq.profile.height, seq.profile.fps.num, seq.profile.fps.den],
        "dur_f": seq.frames, "dur_s": r3(seq.frames as f64 / fps),
        "n_tr": seq.tracks.len(),
        "n_items": seq.tracks.iter().map(|t| t.items.len()).sum::<usize>(),
        "assets_n": seq.assets.len(),
    });
    if lv >= 1 {
        v["tr"] = json!(seq
            .tracks
            .iter()
            .map(|t| json!([
                t.id,
                serde_json::to_value(&t.role).unwrap_or(Value::Null),
                t.items
                    .iter()
                    .filter(|i| item_ok(&i.id, &t.id))
                    .take(64)
                    .map(|i| json!([
                        i.id,
                        i.timeline.start.ticks,
                        i.timeline.end_exclusive.ticks,
                        if i.locked { 1 } else { 0 },
                        match &i.source {
                            Source::Media(sha) => json!(sha),
                            Source::Composition(id) => json!(format!("comp:{id}")),
                            Source::Loop(sha) => json!(sha),
                        },
                    ]))
                    .collect::<Vec<_>>(),
            ]))
            .collect::<Vec<_>>());
        v["item_cols"] = json!(["id", "start_f", "end_f", "locked", "source_sha256"]);
        let mut cortes: Vec<i64> = seq
            .tracks
            .iter()
            .filter(|t| t.role == Role::Video)
            .flat_map(|t| t.items.iter().map(|i| i.timeline.start.ticks))
            .filter(|f| *f > 0)
            .collect();
        cortes.sort_unstable();
        cortes.dedup();
        v["cortes_f"] = json!(cortes.iter().take(64).collect::<Vec<_>>());
    }
    let tmp = if lv >= 2 { Some(TempDir::new()?) } else { None };
    if lv >= 2 {
        match audio_metrics(journal, doc, at, &tmp.as_ref().unwrap().0) {
            Ok(m) => v["audio"] = m,
            Err(motivo) => abs.push(json!(motivo)),
        }
        // Escenas: sin análisis de escena guardado en el documento,
        // solo cortes reales; no se inventan escenas.
        abs.push(json!("escenas: el documento no trae scene_candidates; se sirven cortes_f reales y cambio entre frames lv3 si se pide"));
    }
    if lv >= 3 {
        // Frames representativos: at, o ini/mid/fin de los primeros
        // items de video (tope MAX_PIXEL_FRAMES), proof real.
        let mut frames: Vec<u64> = vec![];
        if let Some(f) = at {
            frames.push(f);
        } else {
            for t in seq.tracks.iter().filter(|t| t.role == Role::Video) {
                for i in t.items.iter().filter(|i| item_ok(&i.id, &t.id)) {
                    let ini = i.timeline.start.ticks.max(0) as u64;
                    let fin = (i.timeline.end_exclusive.ticks - 1).max(0) as u64;
                    for f in [ini, (ini + fin) / 2, fin] {
                        if frames.len() < mc::MAX_PIXEL_FRAMES && !frames.contains(&f) {
                            frames.push(f);
                        }
                    }
                }
            }
        }
        if frames.is_empty() {
            abs.push(json!("sin items de video: pixeles no medibles; insumo: media de video registrada en la secuencia"));
        }
        let mut medidos = vec![];
        let mut medias: Vec<[f64; 3]> = vec![];
        for (k, f) in frames.iter().enumerate() {
            let path = tmp.as_ref().unwrap().0.join(format!("proof{k}.ppm"));
            match sequence::proof(journal, *f, 480, &path, &Runner::default())
                .and_then(|_| pixel_stats(&path))
            {
                Ok(mut stats) => {
                    stats["frame"] = json!(f);
                    if let Some(m) = stats["mean_rgb"].as_array() {
                        medias.push([
                            m[0].as_f64().unwrap_or(0.0),
                            m[1].as_f64().unwrap_or(0.0),
                            m[2].as_f64().unwrap_or(0.0),
                        ]);
                    }
                    medidos.push(stats);
                }
                Err(e) => abs.push(json!(format!("frame {f} sin pixeles medibles: {e}"))),
            }
        }
        if !medidos.is_empty() {
            v["frames"] = json!(medidos);
            // Cambio de escena medido entre frames representativos.
            let cambios: Vec<f64> = medias
                .windows(2)
                .map(|w| {
                    r3((0..3).map(|c| (w[1][c] - w[0][c]).abs()).sum::<f64>() / 3.0)
                })
                .collect();
            if !cambios.is_empty() {
                v["cambio_entre_frames"] = json!(cambios);
            }
        }
    }
    if lv >= 4 {
        let titulos: Vec<Value> = seq
            .compositions
            .iter()
            .take(32)
            .map(|(id, c)| json!([id, c.owner, c.text.chars().take(120).collect::<String>()]))
            .collect();
        let mut dominios: Vec<String> = doc.effects.values().map(|e| e.domain.clone()).collect();
        dominios.sort();
        dominios.dedup();
        v["entidades"] = json!({
            "titulos": titulos,
            "efectos_n": doc.effects.len(),
            "efectos_dominios": dominios,
            "roles": seq.tracks.iter().map(|t| json!([t.id, serde_json::to_value(&t.role).unwrap_or(Value::Null), t.items.len()])).collect::<Vec<_>>(),
        });
        if titulos.is_empty() && doc.effects.is_empty() {
            abs.push(json!("sin entidades: el documento no trae titulos/composiciones ni efectos; insumo: analisis de entidades o sem.set en el puente, no se inventan"));
        }
    }
    if lv >= 5 {
        let cues = mezcla_cues::cues(doc)?;
        match cues {
            Some(c) if !c.cues.is_empty() => {
                v["transcripcion"] = json!({
                    "fuente": "cues del documento (Whisper/panel)",
                    "shift_f": c.shift,
                    "cues": c.cues.iter().take(64).map(|q| json!([q.start, q.end, q.text.chars().take(200).collect::<String>()])).collect::<Vec<_>>(),
                    "cues_total": c.cues.len(),
                });
            }
            _ => abs.push(json!("sin transcripcion: el documento no trae cues; insumo exacto: transcripcion Whisper offline o cues del panel via set_subtitle_cues")),
        }
    }
    if lv >= 6 {
        let mezcla = mezcla_cues::mezcla(doc)?;
        v["detalle"] = json!({
            "mezcla": mezcla.as_ref().map(|m| json!({
                "master_gain": m.master_gain,
                "dialogue_bus_gain": m.dialogue_bus_gain,
                "music_bus_gain": m.music_bus_gain,
                "layout": m.master_layout.clone().unwrap_or_else(|| "stereo".into()),
                "strips_n": m.strips.len(),
                "match_dialogue_lufs": m.match_dialogue_lufs,
            })),
            "settings_keys": doc.settings.as_object().map(|o| o.keys().take(32).cloned().collect::<Vec<_>>()).unwrap_or_default(),
            "warnings": doc.warnings.iter().take(8).collect::<Vec<_>>(),
        });
    }
    if tgt.is_some()
        && !seq
            .tracks
            .iter()
            .any(|t| t.id == tgt.unwrap() || t.items.iter().any(|i| i.id == tgt.unwrap()))
    {
        abs.push(json!(format!("tgt {} sin item/track en el documento: percepcion vacia declarada", tgt.unwrap())));
    }
    if !abs.is_empty() {
        v["abs"] = json!(abs);
    }
    if serde_json::to_vec(&v)?.len() > 131_072 {
        return Err("percepcion excede presupuesto compacto".into());
    }
    Ok(v)
}
