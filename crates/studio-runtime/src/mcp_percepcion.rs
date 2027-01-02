//! Percepción selectiva del MCP nativo sobre el journal ligado,
//! con entrega efectiva de media al agente multimodal: lv3/4
//! frames representativos como PNG reales del proof compuesto,
//! lv5 fragmento (secuencia de frames + WAV de la mezcla
//! renderizada), lv6 ambos, todo como content blocks MCP
//! (`_media`, que la superficie stdio extrae a `content[]`)
//! acotado por presupuesto de bytes con tokens estimados en el
//! manifiesto `media`. Sin píxeles/audio reales, abstención
//! nombrada: nunca una imagen inventada.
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
fn pixel_stats(path: &Path) -> Result<(Value, usize, usize, Vec<u8>)> {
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
    Ok((json!({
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
    }), w, h, rgb.to_vec()))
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


/// Opciones de media embebida de una llamada de percepción.
#[derive(Clone, Copy, Debug)]
pub struct MediaOpts {
    pub enabled: bool,
    pub bytes: Option<u64>,
    pub frag_s: Option<u64>,
}
impl Default for MediaOpts {
    fn default() -> Self {
        Self { enabled: true, bytes: None, frag_s: None }
    }
}

/// Acumulador de content blocks con presupuesto duro de bytes
/// crudos: lo que no cabe se omite contado (y el llamador lo
/// nombra en abs[]), nunca se trunca un PNG/WAV a la mitad.
struct MediaAcc {
    budget: usize,
    used: usize,
    tokens: u64,
    blocks: Vec<Value>,
    items: Vec<Value>,
    omitted: usize,
}
impl MediaAcc {
    fn new(opts: MediaOpts) -> Self {
        Self {
            budget: mc::media_budget(opts.enabled, opts.bytes),
            used: 0,
            tokens: 0,
            blocks: vec![],
            items: vec![],
            omitted: 0,
        }
    }
    fn remaining(&self) -> usize {
        self.budget.saturating_sub(self.used)
    }
    fn push_image(&mut self, kind: &str, frame: u64, png: &[u8], w: u32, h: u32, fuente: &str) -> bool {
        if png.len() > self.remaining() {
            self.omitted += 1;
            return false;
        }
        let tk = mc::image_tokens_est(w, h);
        self.used += png.len();
        self.tokens += tk;
        self.blocks.push(json!({"type": "image", "data": mc::base64_encode(png), "mimeType": "image/png"}));
        self.items.push(json!({"kind": kind, "frame": frame, "mime": "image/png",
            "w": w, "h": h, "bytes": png.len(), "tokens_est": tk,
            "sha256": format!("{:x}", Sha256::digest(png)), "fuente": fuente}));
        true
    }
    fn push_audio(&mut self, frame: u64, wav: &[u8], seconds: f64, fuente: &str) -> bool {
        if wav.len() > self.remaining() {
            self.omitted += 1;
            return false;
        }
        let tk = mc::audio_tokens_est(seconds);
        self.used += wav.len();
        self.tokens += tk;
        self.blocks.push(json!({"type": "audio", "data": mc::base64_encode(wav), "mimeType": "audio/wav"}));
        self.items.push(json!({"kind": "fragmento_audio", "frame": frame, "mime": "audio/wav",
            "s": r3(seconds), "bytes": wav.len(), "tokens_est": tk,
            "sha256": format!("{:x}", Sha256::digest(wav)), "fuente": fuente}));
        true
    }
}

/// PNG real desde RGB del proof (encoder propio del motor).
fn png_from_rgb(w: usize, h: usize, rgb: &[u8]) -> Result<Vec<u8>> {
    let mut rgba = Vec::with_capacity(w * h * 4);
    for px in rgb.chunks_exact(3) {
        rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
    }
    crate::interop::png_codificar_rgba(w as u32, h as u32, &rgba)
}


/// Entrega una imagen del proof cabiendo en presupuesto: prueba
/// la geometría del proof y reduce (320/240/160) si el PNG no
/// cabe en lo que queda. Devuelve false si ni reducido cabe.
fn push_proof_image(acc: &mut MediaAcc, kind: &str, frame: u64, w: usize, h: usize, rgb: &[u8]) -> bool {
    for target in [usize::MAX, 320, 240, 160] {
        let (dw, dh, drgb) = if target == usize::MAX {
            (w, h, rgb.to_vec())
        } else {
            mc::downscale_rgb(w, h, rgb, target)
        };
        if let Ok(png) = png_from_rgb(dw, dh, &drgb) {
            if png.len() <= acc.remaining() {
                return acc.push_image(kind, frame, &png, dw as u32, dh as u32, "proof compuesto del motor");
            }
        }
        if dw <= 160 {
            break;
        }
    }
    acc.omitted += 1;
    false
}



/// Audio del fragmento: extracto de la mezcla real renderizada
/// (misma ruta que loudness) convertido a WAV acotado.
fn fragment_audio(
    journal: &Path,
    doc: &crate::migration::Document,
    start_frame: u64,
    frag_s: u64,
    tmp: &Path,
) -> std::result::Result<(Vec<u8>, f64), String> {
    let hay_audio = doc
        .sequence
        .tracks
        .iter()
        .any(|t| matches!(t.role, Role::Dialogue | Role::Music) && !t.items.is_empty());
    if !hay_audio {
        return Err("fragmento sin audio: sin items de dialogo/musica; insumo: pista de audio con media registrada".into());
    }
    let fps = doc.sequence.profile.fps;
    let start = (u128::from(start_frame) * 48_000 * u128::from(fps.den) / u128::from(fps.num)) as u64;
    let total = u64::try_from(doc.sequence.samples).map_err(|_| "samples invalidos")?;
    if start >= total {
        return Err(format!("fragmento desde frame {start_frame} fuera de la secuencia"));
    }
    let count = (frag_s * 48_000).min(total - start);
    let mut mix = mezcla_cues::mezcla(doc).map_err(|e| e.to_string())?.unwrap_or_default();
    mix.expected_revision = None;
    mix.expected_document_sha256 = None;
    let out = tmp.join("fragmento.raw");
    sequence_audio::render(journal, &out, &tmp.join("cache-frag"), start, count, &mix, &Runner::default(), 2048)
        .map_err(|e| format!("fragmento de audio no renderizable: {e}"))?;
    let raw = std::fs::read(&out).map_err(|e| e.to_string())?;
    Ok(mc::wav_fragment_mono16k(&raw))
}

/// Percepción lv0..=6 del journal ligado. `tgt`: id de item o track.
pub fn percepcion(journal: &Path, lv: u8, tgt: Option<&str>, at: Option<u64>, opts: MediaOpts) -> Result<Value> {
    if lv > mc::MAX_PERCEPTION_LV {
        return Err(format!("lv fuera de 0..={}", mc::MAX_PERCEPTION_LV).into());
    }
    let view = commands::view(journal)?;
    // Caché de evidencias entre sesiones: clave por huella del
    // documento + metadatos de assets en disco + lv/tgt/at/media
    // + contrato. Hit verificado se sirve sin re-medir (revisión
    // y undo/redo se refrescan); corrupta se nombra y se re-mide.
    let (cache, clave_cache, cache_estado) = {
        let mut partes: Vec<String> = vec![
            view.status.document_sha256.clone(),
            format!("lv={lv} tgt={} at={at:?} media={} bytes={:?} frag={:?}",
                tgt.unwrap_or(""), opts.enabled, opts.bytes, opts.frag_s),
            format!("contrato={}:{}", mc::CONTRACT_V, mc::digest()),
        ];
        for (id, asset) in &view.document.sequence.assets {
            let meta = std::fs::metadata(&asset.path).ok();
            let (len, mtime) = match &meta {
                Some(m) => (m.len(), m.modified().ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos()).unwrap_or(0)),
                None => (0, 0),
            };
            partes.push(format!("{id}:{}:{len}:{mtime}", asset.path));
        }
        let refs: Vec<&str> = partes.iter().map(String::as_str).collect();
        let clave = douno_core::evidencia_cache::clave(&refs);
        let dir = journal.parent().filter(|d| !d.as_os_str().is_empty())
            .map(|d| d.join("evidencias"))
            .unwrap_or_else(|| PathBuf::from("evidencias"));
        let cache = douno_core::evidencia_cache::CacheEvidencias::nueva(dir);
        let estado = match cache.obtener(&clave) {
            douno_core::evidencia_cache::ResultadoCache::Hit(mut payload) => {
                payload["revision"] = json!(view.status.revision);
                payload["undo"] = json!(view.status.undo_depth);
                payload["redo"] = json!(view.status.redo_depth);
                payload["cache"] = json!("hit");
                return Ok(payload);
            }
            douno_core::evidencia_cache::ResultadoCache::Miss => "miss".to_string(),
            douno_core::evidencia_cache::ResultadoCache::Corrupta(m) => {
                format!("corrupta: {m} (re-medida)")
            }
        };
        (cache, clave, estado)
    };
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
    // Seleccion/playhead/nombres journalados (ed.sel/ed.rename):
    // el agente percibe lo mismo que status, sin releer params.
    {
        let params = crate::params_ecap::params(doc).unwrap_or_default();
        v["selection"] = match params.get("proyecto|proyecto|selection") {
            Some(douno_core::ParamValue::Text { v: x }) => json!(x),
            _ => Value::Null,
        };
        v["playhead"] = match params.get("proyecto|proyecto|playhead") {
            Some(douno_core::ParamValue::Num { v: x }) => json!(*x as i64),
            _ => Value::Null,
        };
        let nombres: Vec<Value> = seq.tracks.iter()
            .filter_map(|t| t.name.as_ref().map(|n| json!([t.id, n])))
            .collect();
        if !nombres.is_empty() { v["tr_nombres"] = json!(nombres); }
    }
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
    let mut acc = MediaAcc::new(opts);
    if lv >= 3 {
        // Frames representativos: at, o ini/mid/fin por item de
        // video repartidos por la timeline (tope MAX_PIXEL_FRAMES).
        let mut candidates: Vec<u64> = vec![];
        for t in seq.tracks.iter().filter(|t| t.role == Role::Video) {
            for i in t.items.iter().filter(|i| item_ok(&i.id, &t.id)) {
                let ini = i.timeline.start.ticks.max(0) as u64;
                let fin = (i.timeline.end_exclusive.ticks - 1).max(0) as u64;
                candidates.extend([ini, (ini + fin) / 2, fin]);
            }
        }
        let frames: Vec<u64> = match at {
            Some(f) => vec![f],
            None => mc::representative_frames(&candidates, mc::MAX_PIXEL_FRAMES),
        };
        if frames.is_empty() {
            abs.push(json!("sin items de video: pixeles no medibles; insumo: media de video registrada en la secuencia"));
        }
        // Imagenes embebidas en lv3/4 y lv6; en lv5 el fragmento
        // (secuencia) sustituye a las representativas.
        let entregar_imagenes = lv != 5 && acc.budget > 0;
        let mut medidos = vec![];
        let mut medias: Vec<[f64; 3]> = vec![];
        for (k, f) in frames.iter().enumerate() {
            let path = tmp.as_ref().unwrap().0.join(format!("proof{k}.ppm"));
            match sequence::proof(journal, *f, mc::MEDIA_FRAME_W, &path, &Runner::default())
                .and_then(|_| pixel_stats(&path))
            {
                Ok((mut stats, w, h, rgb)) => {
                    stats["frame"] = json!(f);
                    if let Some(m) = stats["mean_rgb"].as_array() {
                        medias.push([
                            m[0].as_f64().unwrap_or(0.0),
                            m[1].as_f64().unwrap_or(0.0),
                            m[2].as_f64().unwrap_or(0.0),
                        ]);
                    }
                    if entregar_imagenes
                        && !push_proof_image(&mut acc, "frame_representativo", *f, w, h, &rgb)
                    {
                        abs.push(json!(format!(
                            "frame {f} medido pero su PNG no cabe en el presupuesto de media ({} B restantes de {} B): sube media_bytes o pide lv3 con at",
                            acc.remaining(), acc.budget)));
                    }
                    medidos.push(stats);
                }
                Err(e) => abs.push(json!(format!("frame {f} sin pixeles medibles ni imagen: {e}"))),
            }
        }
        if !medidos.is_empty() {
            v["frames"] = json!(medidos);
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
    if lv >= 5 && acc.budget > 0 {
        // Fragmento efectivo: secuencia de frames del proof +
        // WAV de la mezcla, ventana [at o primer item, +frag_s].
        let frag_s = opts.frag_s.unwrap_or(4).clamp(1, mc::MAX_FRAGMENT_S);
        let ini_f = at.unwrap_or_else(|| {
            seq.tracks
                .iter()
                .filter(|t| t.role == Role::Video)
                .flat_map(|t| t.items.iter().map(|i| i.timeline.start.ticks.max(0) as u64))
                .min()
                .unwrap_or(0)
        });
        let dur_f = ((frag_s as f64 * fps).round() as u64).max(1);
        let total_f = seq.frames.max(0) as u64;
        let fin_f = (ini_f + dur_f).min(total_f.max(ini_f + 1));
        let n = mc::MAX_FRAGMENT_FRAMES as u64;
        let mut entregados = 0usize;
        for k in 0..n {
            let f = if n == 1 || fin_f <= ini_f + 1 {
                ini_f
            } else {
                ini_f + k * (fin_f - 1 - ini_f) / (n - 1)
            };
            if f >= total_f {
                break;
            }
            let path = tmp.as_ref().unwrap().0.join(format!("frag{k}.ppm"));
            match sequence::proof(journal, f, mc::MEDIA_FRAGMENT_W, &path, &Runner::default())
                .and_then(|_| pixel_stats(&path))
            {
                Ok((_, w, h, rgb)) => {
                    if push_proof_image(&mut acc, "fragmento_frame", f, w, h, &rgb) {
                        entregados += 1;
                    }
                }
                Err(e) => abs.push(json!(format!("fragmento frame {f} sin imagen: {e}"))),
            }
        }
        match fragment_audio(journal, doc, ini_f, frag_s, &tmp.as_ref().unwrap().0) {
            Ok((wav, seconds)) => {
                if !acc.push_audio(ini_f, &wav, seconds, "mezcla renderizada, mono 16kHz PCM16 (downmix+decimacion 3:1 declarados)") {
                    abs.push(json!(format!(
                        "fragmento de audio ({seconds:.1} s, {} B WAV) no cabe en el presupuesto de media ({} B restantes): sube media_bytes o baja frag_s",
                        wav.len(), acc.remaining())));
                }
            }
            Err(motivo) => abs.push(json!(motivo)),
        }
        v["fragmento"] = json!({"desde_frame": ini_f, "hasta_frame": fin_f,
            "frag_s": frag_s, "frames_entregados": entregados,
            "nota": "secuencia de frames PNG + WAV en content blocks; no es un contenedor de video"});
        if entregados == 0 {
            abs.push(json!("fragmento sin frames entregables: sin items de video o proof no medible en la ventana; insumo: media de video registrada"));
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
        // Semántica/intención ECAP journaladas en el documento
        // (project_ecap sem.set/intent.set, misma clave que el puente).
        let params = crate::params_ecap::params(doc)?;
        let sem = douno_core::ecap::params_prefijo(&params, "sem|", 64);
        v["sem"] = json!(sem.clone());
        v["meta"] = json!(douno_core::ecap::texto_param(&params, "intent|proyecto|meta"));
        v["entidades"] = json!({
            "titulos": titulos,
            "efectos_n": doc.effects.len(),
            "efectos_dominios": dominios,
            "roles": seq.tracks.iter().map(|t| json!([t.id, serde_json::to_value(&t.role).unwrap_or(Value::Null), t.items.len()])).collect::<Vec<_>>(),
        });
        if titulos.is_empty() && doc.effects.is_empty() && sem.is_empty() {
            abs.push(json!("sin entidades: el documento no trae titulos/composiciones, efectos ni sem.*; insumo: analisis de entidades o project_ecap sem.set, no se inventan"));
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
            "pm": douno_core::ecap::params_prefijo(&crate::params_ecap::params(doc)?, "", 128),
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
    if lv >= 3 {
        v["media"] = json!({
            "presupuesto_b": acc.budget, "usados_b": acc.used,
            "tokens_est": acc.tokens, "omitidos": acc.omitted,
            "items": acc.items,
            "nota": "content blocks image/audio base64 en _media (la superficie MCP los extrae a content[]); tokens_est aprox pixeles/750 y 32/s audio, no facturacion",
        });
        if !acc.blocks.is_empty() {
            v["_media"] = json!(acc.blocks);
        } else if acc.budget == 0 {
            v["media"]["nota"] = json!("media desactivada por media:false o media_bytes:0; solo mediciones");
        }
    }
    // El presupuesto compacto acota el texto; la media va acotada
    // por su propio presupuesto de bytes ya aplicado.
    let mut texto = v.clone();
    if let Some(o) = texto.as_object_mut() {
        o.remove("_media");
    }
    if serde_json::to_vec(&texto)?.len() > 131_072 {
        return Err("percepcion excede presupuesto compacto".into());
    }
    v["cache"] = json!(cache_estado);
    if let Err(e) = cache.guardar(&clave_cache, &v) {
        v["cache"] = json!(format!("{cache_estado} (no guardada: {e})"));
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ppm_rojo(w: usize, h: usize) -> Vec<u8> {
        let mut b = format!("P6\n{w} {h}\n255\n").into_bytes();
        for _ in 0..w * h {
            b.extend_from_slice(&[255, 0, 0]);
        }
        b
    }

    #[test]
    fn ppm_sintetico_a_png_real_decodificable() {
        let dir = TempDir::new().unwrap();
        let path = dir.0.join("rojo.ppm");
        std::fs::write(&path, ppm_rojo(64, 36)).unwrap();
        let (stats, w, h, rgb) = pixel_stats(&path).unwrap();
        assert_eq!(stats["mean_rgb"], json!([1.0, 0.0, 0.0]));
        let png = png_from_rgb(w, h, &rgb).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let dec = crate::interop::png_decodificar_rgba(&png).unwrap();
        assert_eq!((dec.ancho, dec.alto), (64, 36));
        assert_eq!(&dec.rgba[..4], &[255, 0, 0, 255], "pixel rojo real ida y vuelta");
    }

    #[test]
    fn presupuesto_omite_sin_truncar_y_reduce_para_caber() {
        // Ruido determinista: PNG grande que exige reduccion.
        let (w, h) = (480usize, 270usize);
        let mut rgb = vec![0u8; w * h * 3];
        let mut x = 0x1234_5678u32;
        for b in rgb.iter_mut() {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *b = (x >> 24) as u8;
        }
        let mut acc = MediaAcc::new(MediaOpts { enabled: true, bytes: Some(60_000), frag_s: None });
        assert!(push_proof_image(&mut acc, "frame_representativo", 0, w, h, &rgb),
            "reducido debe caber en 60 KB");
        assert!(acc.used <= 60_000);
        assert!(acc.items[0]["w"].as_u64().unwrap() < 480, "geometria reducida declarada: {}", acc.items[0]);
        assert_eq!(acc.blocks[0]["type"], json!("image"));
        assert_eq!(acc.blocks[0]["mimeType"], json!("image/png"));
        // Presupuesto imposible: omite contado, sin bloque parcial.
        let mut acc2 = MediaAcc::new(MediaOpts { enabled: true, bytes: Some(10), frag_s: None });
        assert!(!push_proof_image(&mut acc2, "frame_representativo", 0, w, h, &rgb));
        assert_eq!(acc2.omitted, 1);
        assert!(acc2.blocks.is_empty() && acc2.used == 0);
        // media:false = presupuesto 0.
        assert_eq!(MediaAcc::new(MediaOpts { enabled: false, bytes: None, frag_s: None }).budget, 0);
    }

    #[test]
    fn seleccion_representativa_reparte_por_la_timeline() {
        let cands = vec![0, 450, 899, 900, 1350, 1799, 1800, 2250, 2699];
        assert_eq!(mc::representative_frames(&cands, 4), vec![0, 899, 1799, 2699]);
        assert_eq!(mc::representative_frames(&[5, 5, 9], 4), vec![5, 9]);
    }

    #[test]
    fn wav_fragmento_mono_16k_duracion_y_nivel() {
        // 1 s estereo 48k constante 0.5 -> 16000 muestras mono.
        let mut raw = Vec::new();
        for _ in 0..48_000 {
            raw.extend_from_slice(&0.5f32.to_le_bytes());
            raw.extend_from_slice(&0.5f32.to_le_bytes());
        }
        let (wav, s) = mc::wav_fragment_mono16k(&raw);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(wav.len(), 44 + 16_000 * 2);
        assert!((s - 1.0).abs() < 0.001);
        let v = i16::from_le_bytes(wav[44..46].try_into().unwrap());
        assert!((v - 16383).abs() <= 1, "nivel 0.5 conservado: {v}");
    }

    #[test]
    fn cache_evidencias_miss_hit_y_corrupta_entre_sesiones() {
        let dir = TempDir::new().unwrap();
        let journal = dir.0.join("proyecto.journal");
        commands::create(&journal, "test").unwrap();
        let opts = || MediaOpts { enabled: false, bytes: None, frag_s: None };
        let primera = percepcion(&journal, 0, None, None, opts()).unwrap();
        assert_eq!(primera["cache"], json!("miss"), "{primera}");
        // Segunda llamada (otra «sesión»: la caché vive en disco
        // junto al journal) sirve el hit verificado sin re-medir.
        let segunda = percepcion(&journal, 0, None, None, opts()).unwrap();
        assert_eq!(segunda["cache"], json!("hit"), "{segunda}");
        assert_eq!(segunda["document_sha256"], primera["document_sha256"]);
        assert_eq!(segunda["revision"], primera["revision"]);
        // Otro nivel = otra clave = miss, no hit incorrecto.
        let otro_lv = percepcion(&journal, 1, None, None, opts()).unwrap();
        assert_eq!(otro_lv["cache"], json!("miss"), "{otro_lv}");
        // Corrupta: se nombra, se re-mide y se sobrescribe.
        let evidencias = dir.0.join("evidencias");
        let entradas: Vec<_> = std::fs::read_dir(&evidencias).unwrap()
            .filter_map(|e| e.ok().map(|e| e.path())).collect();
        assert_eq!(entradas.len(), 2, "una entrada por clave: {entradas:?}");
        for entrada in &entradas {
            std::fs::write(entrada, b"basura no json").unwrap();
        }
        let re_medida = percepcion(&journal, 0, None, None, opts()).unwrap();
        assert!(
            re_medida["cache"].as_str().unwrap().starts_with("corrupta:"),
            "{re_medida}"
        );
        let tras = percepcion(&journal, 0, None, None, opts()).unwrap();
        assert_eq!(tras["cache"], json!("hit"), "{tras}");
    }
}
