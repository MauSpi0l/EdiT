//! AV Signature en el puente ECAP: medición real desde material
//! registrado (`ref.profile`), registros semánticos e investigación
//! del agente (`sem.*`/`research.*`), persistencia journalada en
//! params + memoria del proyecto y lectura compacta.
//!
//! Honestidad: solo se mide lo que el archivo registrado permite
//! (píxeles muestreados del visor, WAV BS.1770, PPM, clip/music
//! maps, estructura timeline); lo demás va en `abs[]` nombrado con
//! su insumo. La firma guarda relaciones agregadas y evidencias
//! temporales, nunca frames/audio/texto de la referencia. EdiT no
//! tiene red: `research.*` registra lo que el agente investigó
//! fuera, con fuente y procedencia declaradas.

use super::*;
use douno_core::av_signature::{
    AV_SIG_V, AvSignature, CortesFirma, Decision, Evidencia, LoudnessFirma, MAX_CORTES,
    PaletaFirma, Procedencia, Rasgo, ResearchRecord, RitmoFirma, SemRecord, TipoSem, trocear,
};

fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

fn texto_param_de(p: &Project, clave: &str) -> Option<String> {
    match p.params.get(clave) {
        Some(ParamValue::Text { v }) => Some(v.clone()),
        _ => None,
    }
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.chars().count() >= 48 {
            break;
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "registro".into()
    } else {
        out
    }
}

/// Firmas AV persistidas: `ref|<id>|sig_n` + trozos `sig:0..n`.
pub(crate) fn leer_firmas(p: &Project) -> Vec<AvSignature> {
    let mut out = Vec::new();
    for (k, v) in &p.params {
        let Some(resto) = k.strip_prefix("ref|") else {
            continue;
        };
        let Some((id, campo)) = resto.rsplit_once('|') else {
            continue;
        };
        if campo != "sig_n" {
            continue;
        }
        let ParamValue::Num { v: n } = v else {
            continue;
        };
        let n = *n as usize;
        if n == 0 || n > 64 {
            continue;
        }
        let mut texto = String::new();
        let mut completa = true;
        for i in 0..n {
            match texto_param_de(p, &format!("ref|{id}|sig:{i}")) {
                Some(t) => texto.push_str(&t),
                None => {
                    completa = false;
                    break;
                }
            }
        }
        if completa
            && let Ok(sig) = serde_json::from_str::<AvSignature>(&texto)
            && sig.validar().is_ok()
        {
            out.push(sig);
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Comandos journalables de una firma: trozos + resumen en memoria
/// audiovisual; trozos viejos sobrantes se borran en el mismo lote.
pub(crate) fn cmds_firma(sig: &AvSignature, sim: &Project) -> Result<Vec<Command>, String> {
    sig.validar()?;
    let texto = serde_json::to_string(sig).map_err(|e| e.to_string())?;
    let trozos = trocear(&texto);
    let mut cmds = vec![set_param_cmd(
        "ref",
        &sig.id,
        "sig_n",
        &json!(trozos.len()),
    )?];
    for (i, t) in trozos.iter().enumerate() {
        cmds.push(set_param_cmd(
            "ref",
            &sig.id,
            &format!("sig:{i}"),
            &json!(t),
        )?);
    }
    // Limpieza de trozos de una versión anterior más larga.
    for k in sim.params.keys() {
        if let Some(resto) = k.strip_prefix(&format!("ref|{}|sig:", sig.id))
            && let Ok(i) = resto.parse::<usize>()
            && i >= trozos.len()
        {
            cmds.push(set_param_cmd(
                "ref",
                &sig.id,
                &format!("sig:{i}"),
                &Value::Null,
            )?);
        }
    }
    cmds.push(set_param_cmd(
        "memoria",
        "audiovisual",
        &format!("ref:{}", sig.id),
        &json!(sig.resumen()),
    )?);
    Ok(cmds)
}

fn leer_registros<T: serde::de::DeserializeOwned>(
    p: &Project,
    dominio: &str,
    prefijo_target: &str,
) -> Vec<T> {
    let mut out = Vec::new();
    for (k, v) in &p.params {
        let mut partes = k.splitn(3, '|');
        let (Some(d), Some(t), Some(n)) = (partes.next(), partes.next(), partes.next()) else {
            continue;
        };
        if d != dominio || !t.starts_with(prefijo_target) || n != "rec" {
            continue;
        }
        if let ParamValue::Text { v } = v
            && let Ok(rec) = serde_json::from_str::<T>(v)
        {
            out.push(rec);
        }
    }
    out
}

pub(crate) fn leer_sem(p: &Project) -> Vec<SemRecord> {
    let mut v: Vec<SemRecord> = leer_registros(p, "sem", "ent:");
    v.retain(|r| r.validar().is_ok());
    v.sort_by(|a, b| a.id.cmp(&b.id));
    v
}

pub(crate) fn leer_research(p: &Project) -> Vec<ResearchRecord> {
    let mut v: Vec<ResearchRecord> = leer_registros(p, "research", "nota:");
    v.retain(|r| r.validar().is_ok());
    v.sort_by(|a, b| a.id.cmp(&b.id));
    v
}

/// Evidencias desde args: `evidencia:[{ini_f,fin_f,fuente?,nota?}]`
/// o atajo `ini_f`+`fin_f`. Sin evidencia no se inventa ninguna.
fn evidencias_desde(a: &Value) -> Result<Vec<Evidencia>, String> {
    let mut out = Vec::new();
    if let Some(xs) = a
        .get("evidencia")
        .or_else(|| a.get("ev"))
        .and_then(|v| v.as_array())
    {
        if xs.len() > 32 {
            return Err("evidencia: max 32 tramos por registro".into());
        }
        for x in xs {
            let (ini, fin) = match x {
                Value::Array(par) if par.len() >= 2 => (
                    par[0].as_u64().ok_or("evidencia [ini_f,fin_f] numerica")?,
                    par[1].as_u64().ok_or("evidencia [ini_f,fin_f] numerica")?,
                ),
                Value::Object(_) => (
                    arg_u64(x, &["ini_f", "ini", "start"]).ok_or("evidencia sin ini_f")?,
                    arg_u64(x, &["fin_f", "fin", "end"]).ok_or("evidencia sin fin_f")?,
                ),
                _ => return Err("evidencia: [{ini_f,fin_f}] o [[ini,fin]]".into()),
            };
            out.push(Evidencia {
                ini_f: ini,
                fin_f: fin,
                fuente: arg_str(x, &["fuente", "src"]).unwrap_or("").to_string(),
                nota: arg_str(x, &["nota", "note"]).unwrap_or("").to_string(),
            });
        }
    } else if let (Some(ini), Some(fin)) =
        (arg_u64(a, &["ini_f", "ini"]), arg_u64(a, &["fin_f", "fin"]))
    {
        out.push(Evidencia {
            ini_f: ini,
            fin_f: fin,
            fuente: arg_str(a, &["fuente_evidencia"]).unwrap_or("").to_string(),
            nota: String::new(),
        });
    }
    for e in &out {
        e.validar()?;
    }
    Ok(out)
}

fn decision_desde(a: &Value) -> Result<Decision, String> {
    match arg_str(a, &["decision", "dec"]) {
        Some(s) => Decision::desde(s)
            .ok_or_else(|| format!("decision invalida: {s} (adaptar|descartar|observar)")),
        None => Ok(Decision::Observar),
    }
}

fn proc_desde(a: &Value, defecto: Procedencia) -> Result<Procedencia, String> {
    match arg_str(a, &["proc", "procedencia", "origen"]) {
        Some(s) => Procedencia::desde(s)
            .ok_or_else(|| format!("procedencia invalida: {s} (medido|agente|usuario)")),
        None => Ok(defecto),
    }
}

fn conf_desde(a: &Value, defecto: f64) -> Result<f64, String> {
    match arg(a, &["conf", "confianza"]).and_then(|v| v.as_f64()) {
        Some(c) if (0.0..=1.0).contains(&c) => Ok(c),
        Some(_) => Err("conf fuera de 0..1".into()),
        None => Ok(defecto),
    }
}

/// Registro semántico estructurado desde args ECAP. El destino debe
/// existir si es clip:/asset:/ref: (nada de entidades huérfanas).
pub(crate) fn sem_record_desde(a: &Value, sim: &Project) -> Result<SemRecord, String> {
    let tipo_txt = arg_str(a, &["kind", "tipo", "type"]).unwrap_or("escena");
    let tipo = TipoSem::desde(tipo_txt).ok_or_else(|| {
        format!(
            "kind sem invalido: {tipo_txt} (persona|evento|relacion|objeto|accion|lugar|escena)"
        )
    })?;
    let nombre = arg_str(a, &["nombre", "name", "n", "v"])
        .filter(|s| !s.trim().is_empty())
        .ok_or("sem estructurado necesita nombre")?
        .to_string();
    let tgt = arg(a, &["tgt", "target"])
        .map(param_target)
        .unwrap_or_else(|| "proyecto".into());
    if let Some(id) = tgt.strip_prefix("ref:") {
        if !leer_firmas(sim).iter().any(|f| f.id == id) {
            return Err(format!(
                "tgt ref:{id} sin firma AV en el proyecto (ref.profile primero)"
            ));
        }
    } else {
        target_existe(sim, &tgt)?;
    }
    let id = match arg_str(a, &["id"]) {
        Some(i) => i.to_string(),
        None => format!("{}-{}", tipo.as_str(), slug(&nombre)),
    };
    let rec = SemRecord {
        v: AV_SIG_V,
        id,
        tipo,
        nombre,
        tgt,
        proc: proc_desde(a, Procedencia::Agente)?,
        conf: conf_desde(a, 0.5)?,
        decision: decision_desde(a)?,
        de: arg_str(a, &["de", "from"]).map(|s| s.to_string()),
        a: arg_str(a, &["a", "to", "hacia"]).map(|s| s.to_string()),
        rel: arg_str(a, &["rel", "relacion"]).map(|s| s.to_string()),
        evidencia: evidencias_desde(a)?,
        nota: arg_str(a, &["nota", "note"]).unwrap_or("").to_string(),
    };
    rec.validar()?;
    Ok(rec)
}

/// Investigación del agente desde args ECAP (sin red en EdiT).
pub(crate) fn research_record_desde(a: &Value, sim: &Project) -> Result<ResearchRecord, String> {
    let titulo = arg_str(a, &["titulo", "title", "n"])
        .filter(|s| !s.trim().is_empty())
        .ok_or("research estructurado necesita titulo")?
        .to_string();
    let texto = arg_str(a, &["texto", "v", "resumen", "hallazgo"])
        .filter(|s| !s.trim().is_empty())
        .ok_or("research estructurado necesita texto (resumen del agente)")?
        .to_string();
    let fuente = arg_str(a, &["fuente", "source", "url", "cita"])
        .filter(|s| !s.trim().is_empty())
        .ok_or("research necesita fuente declarada por el agente (EdiT sin red: no la verifica)")?
        .to_string();
    let id = match arg_str(a, &["id"]) {
        Some(i) => i.to_string(),
        None => {
            let base = slug(&titulo);
            if leer_research(sim).iter().any(|r| r.id == base) {
                format!("{base}-{}", leer_research(sim).len() + 1)
            } else {
                base
            }
        }
    };
    let rec = ResearchRecord {
        v: AV_SIG_V,
        id,
        titulo,
        texto,
        fuente,
        proc: proc_desde(a, Procedencia::Agente)?,
        conf: conf_desde(a, 0.5)?,
        decision: decision_desde(a)?,
        tgt: arg(a, &["tgt", "target"])
            .map(param_target)
            .unwrap_or_default(),
        evidencia: evidencias_desde(a)?,
        fecha: arg_str(a, &["fecha", "date"]).unwrap_or("").to_string(),
    };
    rec.validar()?;
    Ok(rec)
}

/// Fila compacta de firma para consulta con pocos tokens.
pub(crate) fn firma_compacta(sig: &AvSignature) -> Value {
    json!({
        "id": sig.id, "nombre": sig.nombre, "dur_s": r3(sig.dur_s),
        "bpm": sig.ritmo.bpm.map(r3), "cortes_n": sig.cortes.cortes_f.len(),
        "planos_n": sig.cortes.planos_n, "plano_med_s": sig.cortes.plano_mediano_s.map(r3),
        "lufs": sig.loudness.integrado_lufs.map(r3),
        "paleta": sig.paleta.colores.iter().take(3).map(|c| json!([r3(c[0]), r3(c[1]), r3(c[2]), r3(c[3])])).collect::<Vec<_>>(),
        "rasgos": sig.rasgos.iter().map(|r| json!([r.clave, r.decision.as_str(), r3(r.conf)])).collect::<Vec<_>>(),
        "ev_n": sig.evidencias.len(), "abs_n": sig.abs.len(),
    })
}

pub(crate) fn sem_compacto(rec: &SemRecord) -> Value {
    json!([
        rec.id,
        rec.tipo.as_str(),
        rec.nombre,
        rec.tgt,
        r3(rec.conf),
        rec.decision.as_str(),
        rec.proc.as_str(),
        rec.evidencia
            .iter()
            .take(4)
            .map(|e| json!([e.ini_f, e.fin_f]))
            .collect::<Vec<_>>()
    ])
}

pub(crate) fn research_compacto(rec: &ResearchRecord) -> Value {
    json!([
        rec.id,
        rec.titulo,
        r3(rec.conf),
        rec.decision.as_str(),
        rec.proc.as_str(),
        rec.fuente
    ])
}

/// Mide la AV Signature de un asset registrado. Err((abst, motivo)):
/// abst=true cuando falta el insumo real (asset no registrado, sin
/// archivo, sin duración), nunca se finge la medición.
pub(crate) fn medir_referencia(sim: &Project, a: &Value) -> Result<AvSignature, (bool, String)> {
    let asset_id = arg_str(a, &["asset", "as", "asset_id", "tgt", "target"])
        .map(|s| s.strip_prefix("asset:").unwrap_or(s).to_string());
    let asset = match &asset_id {
        Some(id) => sim.assets.iter().find(|x| &x.id == id).cloned(),
        None => {
            let reales: Vec<_> = sim.assets.iter().filter(|x| x.path.is_file()).collect();
            if reales.len() == 1 {
                Some(reales[0].clone())
            } else {
                None
            }
        }
    };
    let Some(asset) = asset else {
        return Err((
            true,
            format!(
                "ref.profile: asset {} no registrado en el proyecto (registra el material primero: ed.import / POST /api/media/register); registrados: {}",
                asset_id
                    .as_deref()
                    .unwrap_or("(sin asset y no hay uno unico real)"),
                sim.assets
                    .iter()
                    .map(|x| x.id.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        ));
    };
    if !asset.path.is_file() {
        return Err((
            true,
            format!(
                "ref.profile: el asset {} apunta a {} que no existe en disco (¿demo?); no se mide lo que no esta",
                asset.id,
                asset.path.display()
            ),
        ));
    }
    let nombre = arg_str(a, &["nombre", "name", "n"])
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            asset
                .path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "referencia".into())
        });
    let id = arg_str(a, &["id"])
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("ref-{}", slug(&nombre)));
    let decision_def = decision_desde(a).map_err(|e| (false, e))?;
    let decision_rasgo = |clave: &str| -> Decision {
        a.get("rasgos")
            .and_then(|r| r.get(clave))
            .and_then(|v| v.as_str())
            .and_then(Decision::desde)
            .unwrap_or(decision_def)
    };

    let probe = probe_import(&asset.path).ok();
    let dur_s = if asset.map.duration > 0 {
        asset.map.duration as f64 / SR as f64
    } else if let Some(pr) = &probe {
        pr.duracion as f64 / SR as f64
    } else {
        0.0
    };
    if dur_s <= 0.0 {
        return Err((
            true,
            format!(
                "ref.profile: {} sin duracion medible; no se firma una referencia vacia",
                asset.path.display()
            ),
        ));
    }
    let fps = [sim.profile.fps.num, sim.profile.fps.den.max(1)];
    let dur_f = sim.profile.frame_at((dur_s * SR as f64) as u64).max(1);
    let ext = asset
        .path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let mut abs: Vec<String> = Vec::new();
    let mut metodo_partes: Vec<String> = Vec::new();

    // ---- píxeles: paleta + cortes por diferencia entre muestras
    let mut paleta = PaletaFirma::default();
    let mut cortes_f: Vec<u64> = Vec::new();
    let mut metodo_cortes = "sin_datos".to_string();
    let es_wav = ext == "wav";
    let es_ppm = ext == "ppm";
    let tiene_video = probe.as_ref().map(|p| p.has_video).unwrap_or(!es_wav);
    if es_ppm {
        match medir_ppm(&asset.path) {
            Ok(m) => {
                paleta.media_rgb = m["mean_rgb"]
                    .as_array()
                    .and_then(|xs| Some([xs[0].as_f64()?, xs[1].as_f64()?, xs[2].as_f64()?]));
                paleta.colores = m["paleta"]
                    .as_array()
                    .map(|xs| {
                        xs.iter()
                            .filter_map(|c| {
                                let c = c.as_array()?;
                                Some([
                                    c[0].as_f64()?,
                                    c[1].as_f64()?,
                                    c[2].as_f64()?,
                                    c[3].as_f64()?,
                                ])
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                paleta.muestras = 1;
                metodo_partes.push("paleta PPM real".into());
                abs.push("cortes: imagen fija PPM, sin estructura temporal".into());
            }
            Err(e) => abs.push(format!("paleta no medible: {e}")),
        }
    } else if tiene_video {
        let id_hex = asset.id.len() == 64 && asset.id.bytes().all(|b| b.is_ascii_hexdigit());
        if !id_hex {
            abs.push(format!(
                "paleta/cortes por pixeles: asset {} sin id sha256 (visor exige identidad de fuente); insumo: registrar con ed.import",
                asset.id
            ));
        } else {
            let fps_spec = match sim.profile.fps.num {
                24 | 30 | 60 => sim.profile.fps.num,
                _ => 30,
            };
            let spec = douno_media_io::preview::Spec {
                width: 160,
                height: 90,
                fps: fps_spec,
            };
            match douno_media_io::preview::Preview::new(spec, None, 64 * 1024 * 1024) {
                Ok(mut preview) => {
                    let n = ((dur_s * 2.0).ceil() as usize).clamp(8, 96);
                    let mut buckets = [[0f64; 4]; 64];
                    let (mut suma, mut luma, mut sat, mut px_total) = ([0f64; 3], 0f64, 0f64, 0f64);
                    let mut prev: Option<Vec<u8>> = None;
                    let mut ultimo_corte_muestra = 0usize;
                    let mut muestras_ok = 0usize;
                    for i in 0..n {
                        let sample = (((i as f64 + 0.5) / n as f64) * dur_s * SR as f64) as u64;
                        let sample = sample.min(asset.map.duration.saturating_sub(1));
                        let Ok(rgb) = preview.frame(&asset, sample) else {
                            continue;
                        };
                        muestras_ok += 1;
                        for px in rgb.chunks_exact(3) {
                            let b = ((px[0] >> 6) as usize) * 16
                                + ((px[1] >> 6) as usize) * 4
                                + (px[2] >> 6) as usize;
                            buckets[b][0] += 1.0;
                            for c in 0..3 {
                                buckets[b][c + 1] += f64::from(px[c]) / 255.0;
                                suma[c] += f64::from(px[c]) / 255.0;
                            }
                            let (mx, mn) = (*px.iter().max().unwrap(), *px.iter().min().unwrap());
                            luma += (0.2126 * f64::from(px[0])
                                + 0.7152 * f64::from(px[1])
                                + 0.0722 * f64::from(px[2]))
                                / 255.0;
                            sat += if mx > 0 {
                                f64::from(mx - mn) / f64::from(mx)
                            } else {
                                0.0
                            };
                            px_total += 1.0;
                        }
                        if let Some(p) = &prev {
                            let (mut dif, mut cuenta) = (0f64, 0f64);
                            for (x, y) in rgb.iter().zip(p.iter()).step_by(7) {
                                dif += f64::from(x.abs_diff(*y)) / 255.0;
                                cuenta += 1.0;
                            }
                            if cuenta > 0.0 && dif / cuenta > 0.16 && i - ultimo_corte_muestra >= 2
                            {
                                cortes_f.push(sim.profile.frame_at(sample));
                                ultimo_corte_muestra = i;
                            }
                        }
                        prev = Some((*rgb).clone());
                    }
                    if muestras_ok == 0 {
                        abs.push("paleta/cortes: el visor no decodifico ningun frame muestreado; insumo: material decodificable o MCP nativo".into());
                    } else {
                        paleta.muestras = muestras_ok;
                        paleta.media_rgb =
                            Some([suma[0] / px_total, suma[1] / px_total, suma[2] / px_total]);
                        paleta.luma_media = Some(luma / px_total);
                        paleta.saturacion_media = Some(sat / px_total);
                        let mut colores: Vec<[f64; 4]> = buckets
                            .iter()
                            .filter(|b| b[0] > 0.0)
                            .map(|b| [b[1] / b[0], b[2] / b[0], b[3] / b[0], b[0] / px_total])
                            .collect();
                        colores.sort_by(|x, y| y[3].total_cmp(&x[3]));
                        colores.truncate(6);
                        paleta.colores = colores;
                        metodo_cortes = "muestreo_pixeles".into();
                        metodo_partes.push(format!(
                            "pixeles muestreados {muestras_ok} frames 160x90 ({})",
                            if ext == "y4m" {
                                "Y4M nativo"
                            } else {
                                "preview, FFmpeg excepcion declarada"
                            }
                        ));
                    }
                }
                Err(e) => abs.push(format!("paleta/cortes: preview rechazado: {e}")),
            }
        }
    }
    // ---- cortes de respaldo: clip-map / timeline (declarados)
    if cortes_f.is_empty() && !asset.map.scene_candidates.is_empty() {
        cortes_f = asset
            .map
            .scene_candidates
            .iter()
            .map(|s| sim.profile.frame_at(*s))
            .filter(|f| *f > 0 && *f < dur_f)
            .collect();
        metodo_cortes = "clip_map".into();
        metodo_partes.push("cortes de scene_candidates del clip-map".into());
    }
    if cortes_f.is_empty() {
        let mut inicios: Vec<u64> = sim
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Video)
            .flat_map(|t| t.clips.iter())
            .filter(|c| c.asset_id == asset.id && c.start_frame > 0)
            .map(|c| c.start_frame)
            .collect();
        inicios.sort_unstable();
        inicios.dedup();
        if !inicios.is_empty() {
            cortes_f = inicios;
            metodo_cortes = "timeline".into();
            metodo_partes.push(
                "cortes = estructura timeline del asset (montaje, no interior del material)".into(),
            );
        }
    }
    if metodo_cortes == "sin_datos" && !es_ppm {
        abs.push("cortes/planos sin datos: ni pixeles muestreados ni scene_candidates ni clips en timeline".into());
    }
    cortes_f.sort_unstable();
    cortes_f.dedup();
    cortes_f.retain(|f| *f > 0 && *f < dur_f);
    cortes_f.truncate(MAX_CORTES);
    // Planos y evidencias temporales por plano.
    let mut limites = vec![0u64];
    limites.extend(cortes_f.iter().copied());
    limites.push(dur_f);
    let duraciones: Vec<f64> = limites
        .windows(2)
        .map(|w| (w[1] - w[0]) as f64 * f64::from(fps[1]) / f64::from(fps[0]))
        .collect();
    let planos_n = duraciones.len();
    let plano_medio = if planos_n > 0 {
        Some(duraciones.iter().sum::<f64>() / planos_n as f64)
    } else {
        None
    };
    let plano_mediano = if planos_n > 0 {
        let mut xs = duraciones.clone();
        xs.sort_by(|x, y| x.total_cmp(y));
        Some(xs[xs.len() / 2])
    } else {
        None
    };
    let evidencias: Vec<Evidencia> = limites
        .windows(2)
        .take(64)
        .enumerate()
        .map(|(i, w)| Evidencia {
            ini_f: w[0],
            fin_f: w[1],
            fuente: "asset".into(),
            nota: format!("plano {} ({metodo_cortes})", i + 1),
        })
        .collect();

    // ---- audio: loudness/ritmo medidos o abstención nombrada
    let mut ritmo = RitmoFirma::default();
    let mut loudness = LoudnessFirma::default();
    let musica_coincide = sim.music_map.hash == asset.id || sim.music_map.hash == asset.map.hash;
    if es_wav {
        match medir_wav(&asset.path) {
            Ok(m) => {
                loudness.integrado_lufs = m["loudness"]["integrated_lufs"].as_f64();
                loudness.rango_lu = m["loudness"]["lra_lu"].as_f64();
                loudness.momentary_max_lufs = m["loudness"]["momentary_max_lufs"].as_f64();
                loudness.medido_s = m["s"].as_f64().unwrap_or(0.0);
                ritmo.bpm = m["ritmo"]["bpm"].as_f64();
                ritmo.bpm_conf = m["ritmo"]["conf"].as_f64();
                ritmo.beats_f = m["ritmo"]["beats_s"]
                    .as_array()
                    .map(|xs| {
                        xs.iter()
                            .filter_map(|b| b.as_f64())
                            .map(|s| sim.profile.frame_at((s * SR as f64) as u64))
                            .collect()
                    })
                    .unwrap_or_default();
                metodo_partes.push(format!(
                    "loudness BS.1770 + beats de WAV real ({:.1}s)",
                    loudness.medido_s
                ));
            }
            Err(e) => abs.push(format!("loudness/ritmo no medibles: {e}")),
        }
    } else if musica_coincide && (sim.music_map.bpm.is_some() || !sim.music_map.beats.is_empty()) {
        ritmo.bpm = sim.music_map.bpm.map(f64::from);
        ritmo.bpm_conf = Some(f64::from(sim.music_map.confidence));
        ritmo.beats_f = sim
            .music_map
            .beats
            .iter()
            .take(MAX_CORTES)
            .map(|b| sim.profile.frame_at(b.sample))
            .collect();
        ritmo.secciones = sim
            .music_map
            .sections
            .iter()
            .take(32)
            .map(|s| {
                (
                    serde_json::to_value(&s.kind)
                        .ok()
                        .and_then(|v| v.as_str().map(|x| x.to_string()))
                        .unwrap_or_default(),
                    sim.profile.frame_at(s.span.start),
                    sim.profile.frame_at(s.span.end),
                    f64::from(s.confidence),
                )
            })
            .collect();
        metodo_partes.push("ritmo/secciones del music_map del mismo material".into());
        abs.push(
            "loudness: music_map no trae LUFS; insumo: WAV 48k del material o MCP nativo lv2"
                .into(),
        );
    } else if asset.map.has_audio {
        abs.push("loudness/ritmo: contenedor con audio sin extracto medible en el puente; insumo: WAV 48k registrado o MCP nativo project_perception lv2".into());
    } else {
        abs.push("loudness/ritmo: material sin audio declarado".into());
    }
    ritmo.beats_f.truncate(MAX_CORTES);

    // ---- rasgos transferibles con procedencia/confianza/decisión
    let ev_total = vec![Evidencia {
        ini_f: 0,
        fin_f: dur_f,
        fuente: "asset".into(),
        nota: String::new(),
    }];
    let mut rasgos: Vec<Rasgo> = Vec::new();
    let formato = probe
        .as_ref()
        .map(|p| p.formato.clone())
        .unwrap_or_else(|| ext.clone());
    let (ancho, alto) = match &probe {
        Some(p) => (p.ancho.map(|x| x as u32), p.alto.map(|x| x as u32)),
        None => (None, None),
    };
    rasgos.push(Rasgo {
        clave: "formato".into(),
        valor: format!(
            "{} {}x{} fps {}/{} dur {:.1}s",
            formato,
            ancho.map(|x| x.to_string()).unwrap_or_else(|| "-".into()),
            alto.map(|x| x.to_string()).unwrap_or_else(|| "-".into()),
            fps[0],
            fps[1],
            dur_s
        ),
        proc: Procedencia::Medido,
        conf: 0.95,
        decision: decision_rasgo("formato"),
        evidencia: ev_total.clone(),
    });
    if metodo_cortes != "sin_datos" {
        rasgos.push(Rasgo {
            clave: "ritmo_cortes".into(),
            valor: format!(
                "{} cortes, {} planos, plano mediano {:.2}s ({metodo_cortes})",
                cortes_f.len(),
                planos_n,
                plano_mediano.unwrap_or(0.0)
            ),
            proc: Procedencia::Medido,
            conf: match metodo_cortes.as_str() {
                "muestreo_pixeles" => 0.7,
                "clip_map" => 0.6,
                _ => 0.9,
            },
            decision: decision_rasgo("ritmo_cortes"),
            evidencia: evidencias.iter().take(8).cloned().collect(),
        });
    }
    if !paleta.colores.is_empty() {
        rasgos.push(Rasgo {
            clave: "paleta".into(),
            valor: paleta
                .colores
                .iter()
                .take(3)
                .map(|c| {
                    format!(
                        "#{:02x}{:02x}{:02x}({:.0}%)",
                        (c[0] * 255.0).round() as u8,
                        (c[1] * 255.0).round() as u8,
                        (c[2] * 255.0).round() as u8,
                        c[3] * 100.0
                    )
                })
                .collect::<Vec<_>>()
                .join(" "),
            proc: Procedencia::Medido,
            conf: 0.85,
            decision: decision_rasgo("paleta"),
            evidencia: ev_total.clone(),
        });
    }
    if let Some(lufs) = loudness.integrado_lufs {
        rasgos.push(Rasgo {
            clave: "loudness".into(),
            valor: format!(
                "{lufs:.1} LUFS integrado, LRA {} LU ({:.0}s medidos)",
                loudness
                    .rango_lu
                    .map(|x| format!("{x:.1}"))
                    .unwrap_or_else(|| "-".into()),
                loudness.medido_s
            ),
            proc: Procedencia::Medido,
            conf: 0.9,
            decision: decision_rasgo("loudness"),
            evidencia: ev_total.clone(),
        });
    }
    if let Some(bpm) = ritmo.bpm {
        rasgos.push(Rasgo {
            clave: "bpm".into(),
            valor: format!("{bpm:.1} BPM, {} beats", ritmo.beats_f.len()),
            proc: Procedencia::Medido,
            conf: ritmo.bpm_conf.unwrap_or(0.5).clamp(0.0, 1.0),
            decision: decision_rasgo("bpm"),
            evidencia: ev_total.clone(),
        });
    }
    if !ritmo.secciones.is_empty() {
        rasgos.push(Rasgo {
            clave: "estructura".into(),
            valor: ritmo
                .secciones
                .iter()
                .map(|s| s.0.as_str())
                .collect::<Vec<_>>()
                .join(">"),
            proc: Procedencia::Medido,
            conf: 0.6,
            decision: decision_rasgo("estructura"),
            evidencia: ritmo
                .secciones
                .iter()
                .take(16)
                .map(|s| Evidencia {
                    ini_f: s.1,
                    fin_f: s.2.max(s.1 + 1),
                    fuente: "music_map".into(),
                    nota: s.0.clone(),
                })
                .collect(),
        });
    }
    if !asset.map.voice_candidates.is_empty() {
        rasgos.push(Rasgo {
            clave: "voz_candidata".into(),
            valor: format!(
                "{} tramos de voz candidata del clip-map",
                asset.map.voice_candidates.len()
            ),
            proc: Procedencia::Medido,
            conf: 0.5,
            decision: decision_rasgo("voz_candidata"),
            evidencia: asset
                .map
                .voice_candidates
                .iter()
                .take(16)
                .map(|s| Evidencia {
                    ini_f: sim.profile.frame_at(s.start),
                    fin_f: sim
                        .profile
                        .frame_at(s.end)
                        .max(sim.profile.frame_at(s.start) + 1),
                    fuente: "clip_map".into(),
                    nota: "voz candidata".into(),
                })
                .collect(),
        });
    }

    let sig = AvSignature {
        v: AV_SIG_V,
        id,
        nombre,
        sha256: (asset.id.len() == 64 && asset.id.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| asset.id.clone()),
        asset: asset.id.clone(),
        dur_s: r3(dur_s),
        fps,
        formato,
        ancho,
        alto,
        ritmo,
        cortes: CortesFirma {
            cortes_por_min: (dur_s > 0.0).then(|| cortes_f.len() as f64 / (dur_s / 60.0)),
            cortes_f,
            planos_n,
            plano_medio_s: plano_medio.map(r3),
            plano_mediano_s: plano_mediano.map(r3),
            metodo: metodo_cortes,
        },
        paleta,
        loudness,
        rasgos,
        evidencias,
        abs,
        metodo: if metodo_partes.is_empty() {
            "solo probe de contenedor".into()
        } else {
            metodo_partes.join("; ")
        },
    };
    sig.validar().map_err(|e| (false, e))?;
    Ok(sig)
}
