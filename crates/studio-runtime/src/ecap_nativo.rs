//! ECAP rico nativo (journal v2): organización (`org.*`), AV
//! Signature (`ref.profile/set/get`) y entrega (`ex.out`) ejecutados
//! por `project_ecap` sobre el documento v2, con las mismas claves
//! de params que el puente (`meta|…`, `ref|<id>|sig:*`,
//! `memoria|audiovisual|ref:<id>`, `export|proyecto|n`) para que
//! ambas superficies lean lo que la otra journaló.
//!
//! Honestidad: solo se clasifica/mide/entrega sobre assets ya
//! registrados por el operador (ninguna ruta por RPC registra
//! media); sin material real en disco se abstiene nombrado. La
//! entrega escribe solo en `<journal>/entregas/`, nunca sobrescribe
//! ni publica. Este módulo traduce/mide; el journal, permisos,
//! `base_rev`, protegidos y undo los aplica `local_agent` igual que
//! el resto de mutaciones ECAP.

use super::{Result, media_ingestion, migration};
use douno_core::av_signature::{
    AV_SIG_V, AvSignature, CortesFirma, Decision, Evidencia, LoudnessFirma, MAX_CORTES,
    PaletaFirma, Procedencia, Rasgo, RitmoFirma, trocear,
};
use douno_core::ecap::{self, Params, arg, arg_bool, arg_str, set_param_cmd};
use douno_core::organizacion::{self, Regla};
use douno_core::project_v2::{Role, Source};
use douno_core::{Command, ParamValue};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

type Cmds = std::result::Result<Vec<Command>, (bool, String)>;

fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

fn cmd(domain: &str, target: &str, name: &str, value: Value) -> Cmds {
    set_param_cmd(domain, target, name, &value)
        .map(|c| vec![c])
        .map_err(|e| (false, e))
}

// ------------------------------------------------------------ org.*

fn asset_sha(a: &Value) -> Option<String> {
    arg_str(a, &["as", "asset", "asset_id", "id", "tgt", "target"])
        .map(|s| s.strip_prefix("asset:").unwrap_or(s).to_string())
}

/// `org.tag`/`org.save` nativos: validan contra el documento v2
/// (asset registrado por sha256) y journalan params `meta|…`
/// idénticos a los del puente.
pub fn org_cmds(c: &str, a: &Value, doc: &migration::Document) -> Cmds {
    match c {
        "org.tag" => {
            let sha =
                asset_sha(a).ok_or((false, "org.tag necesita as:sha256 registrado".to_string()))?;
            if !doc.sequence.assets.contains_key(&sha) {
                return Err((
                    true,
                    format!(
                        "org.tag: asset {sha} no registrado en el proyecto; insumo: registrarlo el operador (ed.media) primero; registrados: {}",
                        doc.sequence
                            .assets
                            .keys()
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(",")
                    ),
                ));
            }
            let mut cmds = Vec::new();
            if let Some(r) = arg(a, &["rating", "estrellas"]) {
                if r.is_null() {
                    cmds.extend(cmd("meta", &format!("asset:{sha}"), "rating", Value::Null)?);
                } else {
                    let v = r.as_f64().filter(|v| (0.0..=5.0).contains(v)).ok_or((
                        false,
                        "org.tag rating fuera de 0..5 (null borra)".to_string(),
                    ))?;
                    cmds.extend(cmd("meta", &format!("asset:{sha}"), "rating", json!(v))?);
                }
            }
            if let Some(tag) = arg_str(a, &["tag", "etiqueta"]) {
                organizacion::validar_tag(tag).map_err(|e| (false, e.to_string()))?;
                let on = arg_bool(a, &["on"]).unwrap_or(true);
                cmds.extend(cmd(
                    "meta",
                    &format!("asset:{sha}"),
                    &format!("tag:{tag}"),
                    json!(on),
                )?);
            }
            if cmds.is_empty() {
                return Err((false, "org.tag necesita rating y/o tag".into()));
            }
            Ok(cmds)
        }
        "org.save" => {
            let nombre = arg_str(a, &["nombre", "name", "id"])
                .ok_or((false, "org.save necesita nombre".to_string()))?;
            organizacion::validar_nombre_coleccion(nombre).map_err(|e| (false, e.to_string()))?;
            match arg(a, &["regla", "rule"]) {
                Some(v) if v.is_null() => {
                    cmd("meta", &format!("coleccion:{nombre}"), "regla", Value::Null)
                }
                Some(v) => {
                    let regla: Regla = serde_json::from_value(v.clone())
                        .map_err(|e| (false, format!("org.save regla ilegible: {e}")))?;
                    regla.validate().map_err(|e| (false, e.to_string()))?;
                    let texto =
                        serde_json::to_string(&regla).map_err(|e| (false, e.to_string()))?;
                    cmd(
                        "meta",
                        &format!("coleccion:{nombre}"),
                        "regla",
                        json!(texto),
                    )
                }
                None => Err((
                    false,
                    "org.save necesita regla (o regla:null para borrar)".into(),
                )),
            }
        }
        _ => Err((false, format!("{c} no es org.*"))),
    }
}

fn rating_de(params: &Params, sha: &str) -> f64 {
    match params.get(&format!("meta|asset:{sha}|rating")) {
        Some(ParamValue::Num { v }) => *v,
        _ => 0.0,
    }
}

fn tags_de(params: &Params, sha: &str) -> Vec<String> {
    let pre = format!("meta|asset:{sha}|tag:");
    params
        .iter()
        .filter_map(|(k, v)| {
            k.strip_prefix(&pre)
                .filter(|_| matches!(v, ParamValue::Bool { v: true }))
                .map(str::to_string)
        })
        .collect()
}

fn colecciones_de(params: &Params) -> Vec<String> {
    params
        .keys()
        .filter_map(|k| {
            k.strip_prefix("meta|coleccion:")
                .and_then(|r| r.strip_suffix("|regla"))
                .map(str::to_string)
        })
        .collect()
}

fn regla_guardada(params: &Params, nombre: &str) -> std::result::Result<Option<Regla>, String> {
    organizacion::validar_nombre_coleccion(nombre).map_err(|e| e.to_string())?;
    match params.get(&format!("meta|coleccion:{nombre}|regla")) {
        Some(ParamValue::Text { v }) => {
            let r: Regla = serde_json::from_str(v)
                .map_err(|e| format!("regla de coleccion {nombre:?} ilegible: {e}"))?;
            r.validate().map_err(|e| e.to_string())?;
            Ok(Some(r))
        }
        Some(_) => Err(format!("regla de coleccion {nombre:?} no es texto JSON")),
        None => Ok(None),
    }
}

/// Duplicados v2 medidos: misma ruta registrada con sha distinto, o
/// mismo origen (`source_sha256`/`source_path` de la ingesta) con
/// derivado distinto. Unión transitiva, como el puente.
fn duplicados_v2(doc: &migration::Document) -> Vec<Vec<String>> {
    let mut por_clave: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (sha, asset) in &doc.sequence.assets {
        por_clave
            .entry(format!("path:{}", asset.path))
            .or_default()
            .push(sha.clone());
    }
    if let Ok(records) = media_ingestion::list(doc) {
        for (sha, rec) in records {
            por_clave
                .entry(format!("src_sha:{}", rec.source_sha256))
                .or_default()
                .push(sha.clone());
            por_clave
                .entry(format!("src_path:{}", rec.source_path))
                .or_default()
                .push(sha);
        }
    }
    let mut padre: BTreeMap<String, String> = BTreeMap::new();
    fn raiz(padre: &mut BTreeMap<String, String>, x: &str) -> String {
        let p = padre.get(x).cloned().unwrap_or_else(|| x.to_string());
        if p == x {
            return p;
        }
        let r = raiz(padre, &p);
        padre.insert(x.to_string(), r.clone());
        r
    }
    for ids in por_clave.into_values() {
        let mut ids = ids;
        ids.sort();
        ids.dedup();
        for par in ids.windows(2) {
            let (ra, rb) = (raiz(&mut padre, &par[0]), raiz(&mut padre, &par[1]));
            if ra != rb {
                padre.insert(rb, ra);
            }
        }
        for id in ids {
            padre.entry(id.clone()).or_insert(id);
        }
    }
    let mut por_raiz: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for id in padre.keys().cloned().collect::<Vec<_>>() {
        let r = raiz(&mut padre, &id);
        por_raiz.entry(r).or_default().push(id);
    }
    let mut grupos: Vec<Vec<String>> = por_raiz.into_values().filter(|g| g.len() > 1).collect();
    for g in &mut grupos {
        g.sort();
    }
    grupos.sort();
    grupos
}

/// `org.query` nativo: evalúa la regla (guardada o filtro directo)
/// sobre assets/usos reales del documento v2. Lectura, sin journal.
/// Duración = `available_samples/48000`; si no consta, `dur_s:null`
/// y los filtros de duración no lo dejan pasar (no se inventa).
pub fn org_query(
    a: &Value,
    doc: &migration::Document,
    params: &Params,
) -> std::result::Result<Value, String> {
    let regla = if let Some(nombre) = arg_str(a, &["coleccion", "collection", "nombre"]) {
        match regla_guardada(params, nombre)? {
            Some(r) => r,
            None => {
                return Err(format!(
                    "org.query: coleccion {nombre:?} no existe; guardadas: {}",
                    colecciones_de(params).join(",")
                ));
            }
        }
    } else {
        let filtro = arg(a, &["regla", "rule", "filtro"])
            .cloned()
            .unwrap_or_else(|| a.clone());
        // Filtro directo: solo campos de Regla; el resto de args
        // (lim) no entra. deny_unknown_fields en Regla lo vigila.
        let mut obj = serde_json::Map::new();
        if let Some(o) = filtro.as_object() {
            for k in [
                "audio",
                "usado",
                "min_s",
                "max_s",
                "rating_min",
                "tag",
                "texto",
                "duplicados",
            ] {
                if let Some(v) = o.get(k) {
                    obj.insert(k.to_string(), v.clone());
                }
            }
        }
        let r: Regla = serde_json::from_value(Value::Object(obj))
            .map_err(|e| format!("org.query filtro ilegible: {e}"))?;
        r.validate().map_err(|e| e.to_string())?;
        r
    };
    let lim = ecap::arg_u64(a, &["lim", "limit"])
        .unwrap_or(64)
        .clamp(1, 256) as usize;
    let mut usos: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for t in &doc.sequence.tracks {
        for i in &t.items {
            if let Source::Media(sha) | Source::Loop(sha) = &i.source {
                usos.entry(sha.clone())
                    .or_default()
                    .push(json!([t.id, i.id]));
            }
        }
    }
    let grupos = duplicados_v2(doc);
    let en_dup: BTreeSet<String> = grupos.iter().flatten().cloned().collect();
    let texto = regla.texto.as_ref().map(|t| t.to_lowercase());
    let mut filas = Vec::new();
    let mut total = 0usize;
    for (sha, asset) in &doc.sequence.assets {
        let dur_s = asset.available_samples.map(|n| n as f64 / 48000.0);
        let rating = rating_de(params, sha);
        let tags = tags_de(params, sha);
        let u = usos.get(sha).cloned().unwrap_or_default();
        let dup = en_dup.contains(sha);
        let ok = regla.audio.is_none_or(|v| v == asset.audio)
            && regla.usado.is_none_or(|v| v == !u.is_empty())
            && regla.min_s.is_none_or(|v| dur_s.is_some_and(|d| d >= v))
            && regla.max_s.is_none_or(|v| dur_s.is_some_and(|d| d <= v))
            && regla.rating_min.is_none_or(|v| rating >= v)
            && regla.tag.as_ref().is_none_or(|t| tags.contains(t))
            && texto.as_ref().is_none_or(|t| {
                sha.to_lowercase().contains(t) || asset.path.to_lowercase().contains(t)
            })
            && regla.duplicados.is_none_or(|v| v == dup);
        if ok {
            total += 1;
            if filas.len() < lim {
                filas.push(json!({
                    "id": sha, "path": asset.path, "audio": asset.audio,
                    "dur_s": dur_s.map(r3), "rating": rating, "tags": tags,
                    "usos": u, "duplicado": dup,
                }));
            }
        }
    }
    Ok(json!({
        "regla": serde_json::to_value(&regla).unwrap_or(Value::Null),
        "total": total, "assets": filas,
        "usos_cols": ["track_id", "item_id"],
        "duplicados": grupos, "colecciones": colecciones_de(params),
        "subclips": douno_core::organizacion::subclips_params(params),
    }))
}

// ------------------------------------------------------------ ref.*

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

/// Firmas AV persistidas en params: `ref|<id>|sig_n` + trozos
/// `sig:0..n` (mismo formato que el puente).
pub fn leer_firmas(params: &Params) -> Vec<AvSignature> {
    let mut out = Vec::new();
    for (k, v) in params {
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
            match params.get(&format!("ref|{id}|sig:{i}")) {
                Some(ParamValue::Text { v: t }) => texto.push_str(t),
                _ => {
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
pub fn cmds_firma(sig: &AvSignature, sim: &Params) -> Cmds {
    sig.validar().map_err(|e| (false, e))?;
    let texto = serde_json::to_string(sig).map_err(|e| (false, e.to_string()))?;
    let trozos = trocear(&texto);
    if trozos.len() + 2 > 64 {
        return Err((
            true,
            format!(
                "ref.profile: firma de {} trozos excede 64 params en 1 revision; acota evidencias/rasgos",
                trozos.len()
            ),
        ));
    }
    let mut cmds = cmd("ref", &sig.id, "sig_n", json!(trozos.len()))?;
    for (i, t) in trozos.iter().enumerate() {
        cmds.extend(cmd("ref", &sig.id, &format!("sig:{i}"), json!(t))?);
    }
    for k in sim.keys() {
        if let Some(resto) = k.strip_prefix(&format!("ref|{}|sig:", sig.id))
            && let Ok(i) = resto.parse::<usize>()
            && i >= trozos.len()
        {
            cmds.extend(cmd("ref", &sig.id, &format!("sig:{i}"), Value::Null)?);
        }
    }
    cmds.extend(cmd(
        "memoria",
        "audiovisual",
        &format!("ref:{}", sig.id),
        json!(sig.resumen()),
    )?);
    Ok(cmds)
}

pub fn firma_compacta(sig: &AvSignature) -> Value {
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

/// `ref.get` rico nativo: firmas compactas, una completa por id,
/// más params ref legados (sin trozos crudos).
pub fn ref_get(a: &Value, params: &Params) -> std::result::Result<Value, String> {
    let firmas = leer_firmas(params);
    if let Some(id) = arg_str(a, &["id"]) {
        return match firmas.iter().find(|f| f.id == id) {
            Some(sig) => Ok(json!({
                "firma": serde_json::to_value(sig).unwrap_or(Value::Null),
                "resumen": sig.resumen(),
            })),
            None => Err(format!(
                "ref.get: sin firma AV {id}; disponibles: {} (ref.profile desde asset registrado primero)",
                firmas
                    .iter()
                    .map(|f| f.id.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            )),
        };
    }
    let legados: Vec<Value> = params
        .iter()
        .filter(|(k, _)| k.starts_with("ref|proyecto|"))
        .take(32)
        .map(|(k, v)| json!([k, ecap::param_json(v)]))
        .collect();
    let mut out = json!({
        "firmas": firmas.iter().map(firma_compacta).collect::<Vec<_>>(),
        "ref": legados,
    });
    if firmas.is_empty() {
        out["abs"] = json!([
            "sin AV Signature: registra material y ref.profile{asset} mide ritmo/cortes/paleta/loudness; no se inventa perfil"
        ]);
    }
    Ok(out)
}

/// `ref.set` rico (id+rasgo+decision) sobre firma existente.
/// `None` = forma legada n/v, que resuelve `douno_core::ecap`.
pub fn ref_set_cmds(a: &Value, sim: &Params) -> Option<Cmds> {
    let id = arg_str(a, &["id"])?;
    if arg_str(a, &["rasgo", "clave"]).is_none() && arg_str(a, &["decision", "dec"]).is_none() {
        return None;
    }
    Some((|| {
        let mut firmas = leer_firmas(sim);
        let Some(sig) = firmas.iter_mut().find(|f| f.id == id) else {
            return Err((
                true,
                format!(
                    "ref.set: sin firma AV {id} en el proyecto (ref.profile desde asset registrado primero)"
                ),
            ));
        };
        let decision = match arg_str(a, &["decision", "dec"]).and_then(Decision::desde) {
            Some(d) => d,
            None => {
                return Err((
                    false,
                    "ref.set firma necesita decision adaptar|descartar|observar".into(),
                ));
            }
        };
        let rasgo = arg_str(a, &["rasgo", "clave"]).unwrap_or("*");
        let mut tocados = 0usize;
        for r in sig.rasgos.iter_mut() {
            if rasgo == "*" || r.clave == rasgo {
                r.decision = decision;
                if let Some(c) = arg(a, &["conf", "confianza"]).and_then(|x| x.as_f64()) {
                    if !(0.0..=1.0).contains(&c) {
                        return Err((false, "conf fuera de 0..1".into()));
                    }
                    r.conf = c;
                }
                tocados += 1;
            }
        }
        if tocados == 0 {
            return Err((
                false,
                format!(
                    "ref.set: firma {id} sin rasgo {rasgo} (rasgos: {})",
                    sig.rasgos
                        .iter()
                        .map(|r| r.clave.as_str())
                        .collect::<Vec<_>>()
                        .join(",")
                ),
            ));
        }
        let sig = sig.clone();
        cmds_firma(&sig, sim)
    })())
}

fn decision_desde(a: &Value) -> std::result::Result<Decision, String> {
    match arg_str(a, &["decision", "dec"]) {
        Some(s) => Decision::desde(s)
            .ok_or_else(|| format!("decision invalida: {s} (adaptar|descartar|observar)")),
        None => Ok(Decision::Observar),
    }
}

/// Loudness BS.1770 + beats de un WAV 48 kHz real (máx 30 s), igual
/// que el puente. Devuelve (loudness, bpm, bpm_conf, beats_s, s).
fn medir_wav(
    path: &Path,
) -> std::result::Result<(LoudnessFirma, Option<f64>, Option<f64>, Vec<f64>, f64), String> {
    use douno_audio_analysis::loudness::{ChannelLayout, measure_interleaved};
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() > 256 * 1024 * 1024 {
        return Err("WAV excede 256 MiB".into());
    }
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("no es WAV RIFF".into());
    }
    let u16le = |b: &[u8]| u16::from_le_bytes(b[..2].try_into().unwrap());
    let u32le = |b: &[u8]| u32::from_le_bytes(b[..4].try_into().unwrap());
    let (mut fmt, mut data) = (None, None);
    let mut i = 12usize;
    while i + 8 <= bytes.len() {
        let (id, len) = (&bytes[i..i + 4], u32le(&bytes[i + 4..]) as usize);
        let cuerpo = bytes.get(i + 8..i + 8 + len).ok_or("chunk WAV truncado")?;
        match id {
            b"fmt " => fmt = Some(cuerpo),
            b"data" => data = Some(cuerpo),
            _ => {}
        }
        i += 8 + len + (len % 2);
    }
    let fmt = fmt.ok_or("WAV sin fmt")?;
    let data = data.ok_or("WAV sin data")?;
    if fmt.len() < 16 {
        return Err("fmt WAV corto".into());
    }
    let (formato, canales, rate, bits) = (
        u16le(&fmt[0..]),
        u16le(&fmt[2..]),
        u32le(&fmt[4..]),
        u16le(&fmt[14..]),
    );
    if rate != 48_000 {
        return Err(format!(
            "WAV a {rate} Hz: el medidor BS.1770 es 48 kHz; insumo: WAV 48 kHz"
        ));
    }
    let layout = match canales {
        1 => ChannelLayout::Mono,
        2 => ChannelLayout::Stereo,
        6 => ChannelLayout::Surround51,
        n => {
            return Err(format!(
                "WAV de {n} canales: layouts medibles mono|stereo|5.1"
            ));
        }
    };
    let bytes_muestra = match (formato, bits) {
        (1, 16) => 2,
        (1, 24) => 3,
        (3, 32) => 4,
        (f, b) => {
            return Err(format!(
                "WAV formato {f}/{b} bits no medible: PCM16/24 o float32"
            ));
        }
    };
    let frame_b = bytes_muestra * canales as usize;
    let frames = (data.len() / frame_b).min(30 * 48_000);
    if frames == 0 {
        return Err("WAV sin muestras".into());
    }
    let mut x: Vec<f32> = Vec::with_capacity(frames * canales as usize);
    for m in data[..frames * frame_b].chunks_exact(bytes_muestra) {
        x.push(match bytes_muestra {
            2 => f32::from(i16::from_le_bytes(m.try_into().unwrap())) / 32768.0,
            3 => {
                let v = i32::from(m[0]) | (i32::from(m[1]) << 8) | (i32::from(m[2] as i8) << 16);
                v as f32 / 8_388_608.0
            }
            _ => f32::from_le_bytes(m.try_into().unwrap()),
        });
    }
    let loud = measure_interleaved(&x, layout).map_err(|e| e.to_string())?;
    let mono: Vec<f32> = x
        .chunks_exact(canales as usize)
        .map(|f| f.iter().sum::<f32>() / canales as f32)
        .collect();
    let mapa = douno_audio_analysis::analyze(&mono, "wav-nativo".into());
    let s = frames as f64 / 48000.0;
    Ok((
        LoudnessFirma {
            integrado_lufs: loud.integrated_lufs.map(r3),
            rango_lu: loud.loudness_range_lu.map(r3),
            momentary_max_lufs: loud.momentary_max_lufs.map(r3),
            medido_s: r3(s),
        },
        mapa.bpm.map(|b| r3(f64::from(b))),
        Some(r3(f64::from(mapa.confidence))),
        mapa.beats
            .iter()
            .take(32)
            .map(|b| b.sample as f64 / 48000.0)
            .collect(),
        s,
    ))
}

/// `ref.profile` nativo: mide la AV Signature de un asset registrado
/// en el documento v2 (sha256). Err((abst, motivo)): abst=true cuando
/// falta el insumo real; nunca se finge la medición.
pub fn medir_referencia(
    doc: &migration::Document,
    a: &Value,
) -> std::result::Result<AvSignature, (bool, String)> {
    let pedido = asset_sha(a);
    let sha = match &pedido {
        Some(id) if doc.sequence.assets.contains_key(id) => id.clone(),
        Some(id) => {
            return Err((
                true,
                format!(
                    "ref.profile: asset {id} no registrado en el proyecto (lo registra el operador, ed.media); registrados: {}",
                    doc.sequence
                        .assets
                        .keys()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(",")
                ),
            ));
        }
        None => {
            let reales: Vec<&String> = doc
                .sequence
                .assets
                .iter()
                .filter(|(_, asset)| Path::new(&asset.path).is_file())
                .map(|(sha, _)| sha)
                .collect();
            if reales.len() == 1 {
                reales[0].clone()
            } else {
                return Err((
                    true,
                    format!(
                        "ref.profile: sin asset y no hay uno unico real en disco; registrados: {}",
                        doc.sequence
                            .assets
                            .keys()
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(",")
                    ),
                ));
            }
        }
    };
    let asset = &doc.sequence.assets[&sha];
    let path = PathBuf::from(&asset.path);
    if !path.is_file() {
        return Err((
            true,
            format!(
                "ref.profile: el asset {sha} apunta a {} que no existe en disco; no se mide lo que no esta",
                asset.path
            ),
        ));
    }
    let nombre = arg_str(a, &["nombre", "name", "n"])
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            path.file_stem()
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
    let record = media_ingestion::list(doc)
        .ok()
        .and_then(|m| m.get(&sha).cloned());
    let info = douno_media_io::camara::inspeccionar(&path).ok();
    let dur_s = if let Some(n) = asset.available_samples.filter(|n| *n > 0) {
        n as f64 / 48000.0
    } else if let Some(rec) = &record {
        rec.frames as f64 / 30.0
    } else if let Some(info) = &info {
        info.duracion_muestras as f64 / 48000.0
    } else {
        0.0
    };
    if dur_s <= 0.0 {
        return Err((
            true,
            format!(
                "ref.profile: {} sin duracion medible; no se firma una referencia vacia",
                asset.path
            ),
        ));
    }
    let fps_rate = doc.sequence.profile.fps;
    let fps = [fps_rate.num, fps_rate.den.max(1)];
    let frame_at = |sample: u64| -> u64 {
        ((sample as u128 * u128::from(fps[0]) + 48000 * u128::from(fps[1]) / 2)
            / (48000 * u128::from(fps[1]))) as u64
    };
    let dur_f = frame_at((dur_s * 48000.0) as u64).max(1);
    let ext = path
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
    let tiene_video = record
        .as_ref()
        .map(|r| r.kind == media_ingestion::Kind::Video)
        .unwrap_or_else(|| info.as_ref().is_some_and(|i| i.codec_video.is_some()) || ext == "y4m");
    if tiene_video {
        let fps_spec = match fps[0] {
            24 | 30 | 60 => fps[0],
            _ => 30,
        };
        let spec = douno_media_io::preview::Spec {
            width: 160,
            height: 90,
            fps: fps_spec,
        };
        let asset_v1 = douno_core::Asset {
            id: sha.clone(),
            path: path.clone(),
            map: douno_core::ClipMap {
                schema: douno_core::SCHEMA,
                hash: sha.clone(),
                analyzer: "ref-nativo".into(),
                duration: (dur_s * 48000.0) as u64,
                motion: vec![],
                scene_candidates: vec![],
                voice_candidates: vec![],
                has_audio: asset.audio,
            },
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
                    let sample = (((i as f64 + 0.5) / n as f64) * dur_s * 48000.0) as u64;
                    let sample = sample.min(((dur_s * 48000.0) as u64).saturating_sub(1));
                    let Ok(rgb) = preview.frame(&asset_v1, sample) else {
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
                        if cuenta > 0.0 && dif / cuenta > 0.16 && i - ultimo_corte_muestra >= 2 {
                            cortes_f.push(frame_at(sample));
                            ultimo_corte_muestra = i;
                        }
                    }
                    prev = Some((*rgb).clone());
                }
                if muestras_ok == 0 {
                    abs.push("paleta/cortes: el visor no decodifico ningun frame muestreado; insumo: material decodificable".into());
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
    // ---- cortes de respaldo: estructura timeline (declarada)
    if cortes_f.is_empty() {
        let mut inicios: Vec<u64> = doc
            .sequence
            .tracks
            .iter()
            .filter(|t| t.role == Role::Video)
            .flat_map(|t| t.items.iter())
            .filter(|i| {
                i.timeline.start.ticks > 0 && matches!(&i.source, Source::Media(s) if s == &sha)
            })
            .map(|i| i.timeline.start.ticks as u64)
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
    if metodo_cortes == "sin_datos" && tiene_video {
        abs.push("cortes/planos sin datos: ni pixeles muestreados ni clips en timeline".into());
    }
    cortes_f.sort_unstable();
    cortes_f.dedup();
    cortes_f.retain(|f| *f > 0 && *f < dur_f);
    cortes_f.truncate(MAX_CORTES);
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
    if es_wav {
        match medir_wav(&path) {
            Ok((loud, bpm, conf, beats_s, s)) => {
                loudness = loud;
                ritmo.bpm = bpm;
                ritmo.bpm_conf = conf;
                ritmo.beats_f = beats_s
                    .iter()
                    .map(|b| frame_at((b * 48000.0) as u64))
                    .collect();
                metodo_partes.push(format!("loudness BS.1770 + beats de WAV real ({s:.1}s)"));
            }
            Err(e) => abs.push(format!("loudness/ritmo no medibles: {e}")),
        }
    } else if asset.audio {
        abs.push("loudness/ritmo: contenedor con audio sin extracto WAV medible; insumo: WAV 48 kHz registrado del mismo material".into());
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
    let formato = info
        .as_ref()
        .map(|i| i.contenedor.to_string())
        .unwrap_or_else(|| ext.clone());
    let (ancho, alto) = match &info {
        Some(i) => (i.ancho.map(|x| x as u32), i.alto.map(|x| x as u32)),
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
            conf: if metodo_cortes == "muestreo_pixeles" {
                0.7
            } else {
                0.9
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

    let sig = AvSignature {
        v: AV_SIG_V,
        id,
        nombre,
        sha256: Some(sha.clone()),
        asset: sha,
        dur_s: r3(dur_s),
        fps,
        formato,
        ancho,
        alto,
        ritmo,
        cortes: CortesFirma {
            cortes_por_min: (dur_s > 0.0).then(|| r3(cortes_f.len() as f64 / (dur_s / 60.0))),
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

// ------------------------------------------------------------ ex.out

/// `ex.out{n,v}`: journala param `export|proyecto|n` (misma clave
/// que el puente). `None` si no es la forma n/v.
pub fn ex_out_param_cmds(a: &Value) -> Option<Cmds> {
    let n = arg_str(a, &["n", "name"])?;
    let v = arg(a, &["v", "value"])?.clone();
    Some(cmd("export", "proyecto", n, v))
}

fn preset_por_extension(ext: &str) -> Option<&'static str> {
    match ext {
        "y4m" => Some("master_y4m_wav"),
        "mov" => Some("mov_distribucion"),
        "mkv" => Some("mkv_distribucion"),
        "webm" => Some("webm_distribucion"),
        "gif" => Some("gif_animado"),
        _ => None,
    }
}

/// `ex.out{out,preset?,draft?}` nativo: entrega real local en
/// `<journal>/entregas/<out>` + `<out>.recibo.json`, sin sobrescribir
/// ni publicar. Con preset (o extensión de preset) manda
/// `entrega_propia` (abstiene nombrado si la ruta por preset no
/// representa el journal); MP4 sin preset manda el programa completo
/// `render_program` (mezcla journalada o defecto declarada, solo
/// stem/solo retirados). `draft` no tiene equivalente nativo:
/// abstención nombrada. Dry-run valida y declara la ruta sin crear
/// archivos ni fingir QC.
pub fn entregar_ex_out(
    journal: &Path,
    doc: &migration::Document,
    revision: u64,
    document_sha256: &str,
    a: &Value,
    dry_run: bool,
) -> Value {
    let abst = |motivos: Vec<String>| {
        json!({"ok": 0, "abst": 1, "applied": 0, "publicado": false,
               "motivos_abstencion": motivos, "r": revision})
    };
    let Some(out) = arg_str(a, &["out", "salida"]) else {
        return json!({"ok": 0, "applied": 0, "e": "ex.out necesita out (nombre base) o n/v"});
    };
    if out.is_empty()
        || out.chars().count() > 128
        || out.contains(['/', '\\'])
        || out == "."
        || out == ".."
        || out.chars().any(char::is_control)
    {
        return json!({"ok": 0, "applied": 0,
            "e": "ex.out out debe ser nombre base dentro de entregas/ (sin rutas)"});
    }
    if arg_bool(a, &["draft"]).unwrap_or(false) {
        return abst(vec![
            "draft no representado en la entrega nativa; insumo: preset de distribucion (mp4_distribucion) o entrega completa".into(),
        ]);
    }
    let preset = arg_str(a, &["preset"]).map(str::to_string);
    let ext = Path::new(out)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let ruta = if let Some(p) = &preset {
        format!("preset:{p}")
    } else if ext == "mp4" {
        "programa_completo_mp4".to_string()
    } else if let Some(p) = preset_por_extension(&ext) {
        format!("preset:{p}")
    } else if ext.is_empty() {
        "preset:entregar_todo".to_string()
    } else {
        return abst(vec![format!(
            "extension .{ext} sin preset nativo; insumo: preset del catalogo (master_y4m_wav|mp4_pcm|png_wav|mp4_distribucion|mov_distribucion|mkv_distribucion|gif_animado|mp4_hdr10|webm_distribucion|mp4_hevc|mp4_hevc10|mp4_hlg|entregar_todo) o out .mp4 de programa completo"
        )]);
    };
    let dir = journal.join("entregas");
    let destino = dir.join(out);
    let recibo_path = dir.join(format!("{out}.recibo.json"));
    if destino.exists() || recibo_path.exists() {
        return abst(vec![format!(
            "la salida o su recibo ya existen y no se sobrescriben: entregas/{out}"
        )]);
    }
    if dry_run {
        return json!({"ok": 1, "dry": 1, "applied": 0, "publicado": false,
            "ruta": ruta, "destino": format!("entregas/{out}"),
            "recibo": format!("entregas/{out}.recibo.json"),
            "r": revision, "document_sha256": document_sha256,
            "nota": "dry_run: destino libre y ruta declarada; QC solo tras render real"});
    }
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return json!({"ok": 0, "applied": 0, "e": format!("entregas/: {e}")});
    }
    let resultado: Result<Value> = (|| {
        if ruta == "programa_completo_mp4" {
            let mix = super::mezcla_cues::mezcla(doc)?.unwrap_or_default();
            let cache = dir.join(".cache-ex-out");
            let blocks = dir.join(".blocks-ex-out");
            std::fs::create_dir_all(&cache)?;
            std::fs::create_dir_all(&blocks)?;
            super::sequence::render_program(
                journal,
                &destino,
                &cache,
                &super::Runner::default(),
                2048,
                &mix,
                &blocks,
                256,
                None,
                (revision, document_sha256.to_string()),
            )
        } else {
            let preset_id = ruta.strip_prefix("preset:").unwrap();
            super::entrega_propia::entregar(journal, Some(preset_id), &destino)
        }
    })();
    let informe = match resultado {
        Ok(v) => v,
        Err(e) => {
            // Sin salida parcial engañosa: si la ruta creó algo y
            // falló después, se retira solo lo creado por esta op.
            if destino.is_file() {
                let _ = std::fs::remove_file(&destino);
            }
            return json!({"ok": 0, "applied": 0, "publicado": false,
                "e": format!("ex.out {ruta}: {e}")});
        }
    };
    if informe["estado"] == "abstencion" {
        let motivos: Vec<String> = informe["motivos_abstencion"]
            .as_array()
            .map(|xs| {
                xs.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_else(|| vec!["entrega por preset abstiene sin motivo".into()]);
        return abst(motivos);
    }
    // Recibo junto a la salida, sin sobrescribir (save_new).
    let archivos: Vec<Value> = if destino.is_file() {
        vec![json!({"path": format!("entregas/{out}"),
            "bytes": std::fs::metadata(&destino).map(|m| m.len()).unwrap_or(0),
            "sha256": super::hash(&destino).unwrap_or_default()})]
    } else {
        informe["archivos"]
            .clone()
            .as_array()
            .cloned()
            .unwrap_or_default()
    };
    let recibo = json!({
        "v": 1, "op": "ex.out", "ruta": ruta,
        "destino": format!("entregas/{out}"),
        "revision": revision, "document_sha256": document_sha256,
        "publicado": true, "publicacion_externa": false,
        "archivos": archivos, "informe": informe,
        "nota": "entrega local en entregas/ del journal vinculado; nunca se publica",
    });
    match super::save_new(&recibo_path, &recibo) {
        Ok(()) => json!({"ok": 1, "applied": 1, "publicado": true, "ruta": ruta,
            "destino": format!("entregas/{out}"),
            "recibo": format!("entregas/{out}.recibo.json"),
            "archivos": archivos, "r": revision,
            "document_sha256": document_sha256, "informe": informe}),
        Err(e) => json!({"ok": 0, "applied": 0, "publicado": true,
            "e": format!("entrega creada pero recibo no escrito ({}): {e}", recibo_path.display())}),
    }
}

/// `ex.out{cola:[{out,preset?,draft?}]}` nativo: cola secuencial
/// multiformato sobre la misma entrega real de un trabajo, con
/// manifiesto recuperable `entregas/cola-entrega.json`: trabajo
/// hecho y verificado por sha256 se salta al reanudar, salida
/// corrupta se nombra y nunca se sobrescribe. Progreso por
/// trabajo en el resultado (la llamada MCP es síncrona; la
/// cancelación intra-trabajo con progreso en cuadros vive en la
/// cola del puente/shell). Dry-run valida la lista sin crear.
pub fn entregar_ex_out_cola(
    journal: &Path,
    doc: &migration::Document,
    revision: u64,
    document_sha256: &str,
    a: &Value,
    dry_run: bool,
) -> Value {
    let Some(lista) = a.get("cola").and_then(|v| v.as_array()) else {
        return json!({"ok": 0, "applied": 0,
            "e": "ex.out cola debe ser [{out,preset?,draft?}] de 1..32 trabajos"});
    };
    if lista.is_empty() || lista.len() > 32 {
        return json!({"ok": 0, "applied": 0,
            "e": "ex.out cola debe ser [{out,preset?,draft?}] de 1..32 trabajos"});
    }
    let mut vistos = BTreeSet::new();
    for t in lista {
        let out = t.get("out").or_else(|| t.get("salida"))
            .and_then(|v| v.as_str()).unwrap_or_default();
        if out.is_empty() || out.contains(['/', '\\']) || !vistos.insert(out.to_string()) {
            return json!({"ok": 0, "applied": 0,
                "e": format!("ex.out cola: salida {out:?} debe ser nombre base único dentro de entregas/")});
        }
    }
    if dry_run {
        return json!({"ok": 1, "dry": 1, "applied": 0, "publicado": false,
            "cola": lista.len(), "r": revision,
            "nota": "dry_run: lista válida; QC y manifiesto solo tras entrega real"});
    }
    let dir = journal.join("entregas");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return json!({"ok": 0, "applied": 0, "e": format!("entregas/: {e}")});
    }
    let manifiesto_path = dir.join("cola-entrega.json");
    // Hechos previos verificables del manifiesto anterior.
    let previos: BTreeMap<String, Value> = std::fs::read(&manifiesto_path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|doc| doc["trabajos"].as_array().cloned())
        .map(|trabajos| trabajos.iter()
            .filter(|t| t["estado"] == "hecho")
            .filter_map(|t| Some((t["id"].as_str()?.to_string(), t.clone())))
            .collect())
        .unwrap_or_default();
    let mut resultados: Vec<Value> = Vec::new();
    let mut recuperados = 0usize;
    let persistir = |resultados: &[Value]| {
        let doc = json!({"version": 1, "revision": revision,
            "document_sha256": document_sha256, "trabajos": resultados});
        let tmp = manifiesto_path.with_extension("json.tmp");
        if std::fs::write(&tmp, serde_json::to_string_pretty(&doc).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, &manifiesto_path);
        }
    };
    for (i, t) in lista.iter().enumerate() {
        let out = t.get("out").or_else(|| t.get("salida"))
            .and_then(|v| v.as_str()).unwrap_or_default();
        let id = format!("cola-{i}-{out}");
        // Recuperación: hecho anterior con sha256 verificado.
        if let Some(previo) = previos.get(&id) {
            let archivos = previo["archivos"].as_array().cloned().unwrap_or_default();
            let verificado = !archivos.is_empty() && archivos.iter().all(|a| {
                let path = dir.join(a["path"].as_str().unwrap_or_default()
                    .strip_prefix("entregas/").unwrap_or_default());
                super::hash(&path).is_ok_and(|h| h == a["sha256"].as_str().unwrap_or_default())
            });
            if verificado {
                recuperados += 1;
                let mut r = previo.clone();
                r["recuperado"] = json!(true);
                resultados.push(r);
                persistir(&resultados);
                continue;
            }
            if dir.join(out).exists() {
                resultados.push(json!({"id": id, "estado": "fallido",
                    "motivo": format!("recuperación: entregas/{out} existe pero su sha256 no casa con el manifiesto; no se sobrescribe")}));
                persistir(&resultados);
                continue;
            }
        }
        let v = entregar_ex_out(journal, doc, revision, document_sha256, t, false);
        if v["ok"] == 1 {
            resultados.push(json!({"id": id, "estado": "hecho",
                "destino": v["destino"], "recibo": v["recibo"],
                "archivos": v["archivos"], "recuperado": false}));
        } else if v["abst"] == 1 {
            resultados.push(json!({"id": id, "estado": "abstencion",
                "motivos_abstencion": v["motivos_abstencion"]}));
        } else {
            resultados.push(json!({"id": id, "estado": "fallido",
                "motivo": v["e"].as_str().unwrap_or("fallo sin motivo")}));
        }
        persistir(&resultados);
    }
    let hechos = resultados.iter().filter(|t| t["estado"] == "hecho").count();
    json!({"ok": 1, "applied": hechos, "publicado": hechos > 0,
        "publicacion_externa": false,
        "cola": {"trabajos": resultados, "hechos": hechos,
                 "recuperados": recuperados,
                 "manifiesto": "entregas/cola-entrega.json"},
        "r": revision, "document_sha256": document_sha256,
        "nota": "cola secuencial nativa con manifiesto recuperable sha256; nunca se publica"})
}
