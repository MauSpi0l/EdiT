//! Semántica ECAP única de EdiT: intención (meta + protegidos),
//! las tres memorias del proyecto, referencia, semántica, plan,
//! investigación registrada, presupuesto, dirección incremental
//! (`rev.delta`) y evaluación Q(x) sobre las 22 dimensiones.
//!
//! Antes vivía solo en el puente de la shell HTML
//! (`shell-html/puente-rust`, journal sesión v1 `Project.params`);
//! el MCP nativo (`studio-runtime::local_agent`, journal v2) la
//! declaraba en el catálogo compartido pero no la ejecutaba. Ahora
//! ambas superficies llaman a este módulo: misma entrada
//! `{c, a}` -> mismos `Command::SetParam` -> mismos params
//! `domain|target|name` journalados en 1 revisión, con undo
//! exacto en cada journal. Lo que difiere entre superficies es
//! solo el envoltorio (HTTP/MCP, contadores de sesión, percepción
//! medida y el consumidor de params de render), no la semántica.
//!
//! Este módulo no ejecuta ni persiste: traduce y lee. La
//! abstención es un resultado nombrado (`Err((true, motivo))`),
//! nunca un éxito fingido ni un dato inventado.

use crate::{Command, ParamValue};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Params del proyecto: clave `domain|target|name`.
pub type Params = BTreeMap<String, ParamValue>;

/// Las tres memorias del proyecto (ECAP): creativa, audiovisual y
/// operativa. Pertenecen al proyecto, no a la sesión del agente.
pub const MEM_KINDS: &[&str] = &["creativa", "audiovisual", "operativa"];

/// Campos vivos de la intención además de `meta` y `protegidos`.
pub const INTENT_CAMPOS: &[&str] = &[
    "audiencia",
    "emocion",
    "identidad",
    "direccion",
    "libertad",
    "aceptacion",
    "tipo",
];

/// Mutaciones ECAP base (familias research/ref/intent/sem/plan/
/// mem/budget/voz/rev/eval): journalan params en 1 revisión.
const ECAP_MUT_BASE: &[&str] = &[
    "research.note",
    "ref.set",
    "intent.set",
    "sem.set",
    "plan.set",
    "mem.set",
    "budget.set",
    "au.voice",
    "rev.delta",
    "eval.q",
];

/// Mutaciones ECAP: journalan params en 1 revisión atómica.
/// Derivada de `ECAP_MUT_BASE` + `esl_fase4::FASE4_MUT` en tiempo
/// de compilación: una mutación fase 4 nueva entra sola en la
/// puerta ECAP (puente, MCP nativo y `macro.define`, que valida
/// contra esta lista) sin tocar una segunda lista a mano.
pub const ECAP_MUT: &[&str] = &{
    const N: usize = ECAP_MUT_BASE.len() + crate::esl_fase4::FASE4_MUT.len();
    let mut lista = [""; N];
    let mut i = 0;
    while i < ECAP_MUT_BASE.len() {
        lista[i] = ECAP_MUT_BASE[i];
        i += 1;
    }
    let mut j = 0;
    while j < crate::esl_fase4::FASE4_MUT.len() {
        lista[ECAP_MUT_BASE.len() + j] = crate::esl_fase4::FASE4_MUT[j];
        j += 1;
    }
    lista
};
/// ¿Es `c` una mutación ECAP/ESL journalable en 1 revisión?
/// Catálogo único derivado (base ∪ fase 4): puente, nativo y
/// macros preguntan aquí.
pub fn es_mutacion_ecap(c: &str) -> bool {
    ECAP_MUT.contains(&c)
}

/// Todas las mutaciones del catálogo único, sin duplicados.
pub fn mutaciones_ecap() -> Vec<&'static str> {
    ECAP_MUT.to_vec()
}


/// Lecturas ECAP sobre params (sin base_rev, no journalan).
/// `perception.get`, `cap.require`, `exec.log` y `budget.get`
/// dependen de la superficie (medición/journal/contadores) y los
/// resuelve cada una sobre este mismo contrato.
pub const ECAP_READ: &[&str] = &[
    "intent.get",
    "ref.get",
    "sem.get",
    "plan.get",
    "mem.get",
    "eval.q",
    "research.query",
    "research.get",
    "cr.compare",
    "macro.list",
];

/// 22 dimensiones de evaluación ECAP agrupadas en I/R/N/E/T/C.
pub const DIM22: &[(&str, &str)] = &[
    ("I", "intencion,claridad,coherencia"),
    ("R", "ritmo,cortes,estructura,progresion"),
    ("N", "novedad,estilo,identidad"),
    ("E", "emocion,energia,impacto"),
    ("T", "color,audio,motion,vfx,3d"),
    ("C", "costo_tokens,tiempo,riesgo_tecnico,perdida"),
];

/// Pesos por defecto de Q(x)=wiI+wrR+wnN+weE+wtT-wcC.
pub const PESOS_Q: [(&str, f64); 6] = [
    ("wi", 0.25),
    ("wr", 0.20),
    ("wn", 0.15),
    ("we", 0.20),
    ("wt", 0.20),
    ("wc", 0.20),
];

// ------------------------------------------------------------ args

pub fn arg<'a>(a: &'a Value, claves: &[&str]) -> Option<&'a Value> {
    claves.iter().find_map(|k| a.get(*k))
}
pub fn arg_u64(a: &Value, claves: &[&str]) -> Option<u64> {
    arg(a, claves).and_then(|v| v.as_u64())
}
pub fn arg_i64(a: &Value, claves: &[&str]) -> Option<i64> {
    arg(a, claves).and_then(|v| v.as_i64())
}
pub fn arg_bool(a: &Value, claves: &[&str]) -> Option<bool> {
    arg(a, claves).and_then(|v| {
        v.as_bool()
            .or_else(|| v.as_u64().map(|n| n != 0))
            .or_else(|| v.as_str().map(|s| matches!(s, "true" | "1" | "si" | "sí")))
    })
}
pub fn arg_str<'a>(a: &'a Value, claves: &[&str]) -> Option<&'a str> {
    arg(a, claves).and_then(|v| v.as_str())
}

// ------------------------------------------------------- parámetros

/// Normaliza dominio de shell/IA al del motor (alias declarados).
pub fn dominio_param(d: &str) -> Option<&'static str> {
    let d = d.trim().to_ascii_lowercase();
    let canon = match d.as_str() {
        "exportacion" | "exportación" | "ex" => "export",
        "d3" => "3d",
        "co" => "color",
        "au" => "audio",
        "mo" => "motion",
        "vx" => "vfx",
        "subtitulos" | "subtítulos" => "subtitulos",
        otro => otro,
    };
    crate::mcp_contract::PARAM_DOMAINS
        .iter()
        .find(|x| **x == canon)
        .copied()
}

/// JSON -> ParamValue tipado. null = borrar (None). Objetos y arrays
/// no numéricos se rechazan con motivo: nunca se serializa a ciegas.
pub fn param_value(v: &Value) -> Result<Option<ParamValue>, String> {
    match v {
        Value::Null => Ok(None),
        Value::Bool(b) => Ok(Some(ParamValue::Bool { v: *b })),
        Value::Number(n) => n
            .as_f64()
            .map(|x| Some(ParamValue::Num { v: x }))
            .ok_or_else(|| format!("número no representable: {n}")),
        Value::String(t) => Ok(Some(ParamValue::Text { v: t.clone() })),
        Value::Array(xs) => {
            let mut out = Vec::with_capacity(xs.len());
            for x in xs {
                match x.as_f64() {
                    Some(n) => out.push(n),
                    None => return Err("array de parámetro: solo números (Nums)".into()),
                }
            }
            Ok(Some(ParamValue::Nums { v: out }))
        }
        Value::Object(_) => Err(
            "valor de parámetro objeto no soportado: usa num|str|bool|[nums]|null(borra)".into(),
        ),
    }
}

/// ParamValue -> JSON compacto (número/bool/string/array tal cual).
pub fn param_json(v: &ParamValue) -> Value {
    match v {
        ParamValue::Num { v } => json!(v),
        ParamValue::Bool { v } => json!(v),
        ParamValue::Text { v } => json!(v),
        ParamValue::Nums { v } => json!(v),
    }
}

/// Destino de parámetro desde JSON de shell/IA: string tal cual,
/// número = clip:N, {clip|track|id:N} = clip:/track:, null = proyecto.
pub fn param_target(v: &Value) -> String {
    match v {
        Value::Null => "proyecto".to_string(),
        Value::String(t) if !t.trim().is_empty() => t.trim().to_string(),
        Value::Number(n) => format!("clip:{n}"),
        Value::Object(o) => {
            if let Some(c) = o.get("clip").and_then(|x| x.as_u64()) {
                format!("clip:{c}")
            } else if let Some(t) = o.get("track").and_then(|x| x.as_u64()) {
                format!("track:{t}")
            } else if let Some(t) = o.get("target").and_then(|x| x.as_str()) {
                t.to_string()
            } else {
                "proyecto".to_string()
            }
        }
        _ => "proyecto".to_string(),
    }
}

pub fn set_param_cmd(
    domain: &str,
    target: &str,
    name: &str,
    value: &Value,
) -> Result<Command, String> {
    let domain = dominio_param(domain)
        .ok_or_else(|| format!("dominio de parámetro desconocido: {domain} (ver catálogo)"))?;
    Ok(Command::SetParam {
        domain: domain.to_string(),
        target: target.to_string(),
        name: name.to_string(),
        value: param_value(value)?,
    })
}

/// Aplica un `Command::SetParam` sobre un mapa de params (simulación
/// de plan / dirección incremental). Valida clave y rango igual que
/// el journal v1 (`douno-timeline`) y que el documento v2 nativo.
pub fn aplicar_param(params: &mut Params, cmd: &Command) -> Result<(), String> {
    let Command::SetParam {
        domain,
        target,
        name,
        value,
    } = cmd
    else {
        return Err("aplicar_param solo acepta SetParam".into());
    };
    crate::validate_param_key(domain, target, name).map_err(|e| e.to_string())?;
    let clave = crate::param_key(domain, target, name);
    match value {
        Some(v) => {
            v.validate(domain, name).map_err(|e| e.to_string())?;
            params.insert(clave, v.clone());
        }
        None => {
            params.remove(&clave);
        }
    }
    Ok(())
}

// -------------------------------------------------------- protegidos

/// Variables protegidas declaradas en intent|proyecto|protegidos
/// (texto separado por comas de claves domain|target|name o nombres).
pub fn protegidos(params: &Params) -> Vec<String> {
    match params.get("intent|proyecto|protegidos") {
        Some(ParamValue::Text { v }) => v
            .split(',')
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect(),
        _ => vec![],
    }
}

pub fn es_protegida(prot: &[String], clave: &str, name: &str) -> bool {
    prot.iter().any(|x| x == clave || x == name)
}

/// ¿Este SetParam toca una variable protegida? La política se aplica
/// en TODAS las rutas, no solo rev.delta; la única excepción es
/// cambiar la propia lista de protegidos vía intent.set.
pub fn toca_protegida(params: &Params, domain: &str, target: &str, name: &str) -> bool {
    if domain == "intent" && name == "protegidos" {
        return false;
    }
    let clave = format!("{domain}|{target}|{name}");
    es_protegida(&protegidos(params), &clave, name)
}

// ------------------------------------------------------------ lecturas

/// Params con prefijo de clave, compactos [[clave,valor],...] (tope).
pub fn params_prefijo(params: &Params, prefijo: &str, tope: usize) -> Vec<Value> {
    params
        .iter()
        .filter(|(k, _)| k.starts_with(prefijo))
        .take(tope)
        .map(|(k, v)| json!([k, param_json(v)]))
        .collect()
}

pub fn texto_param<'a>(params: &'a Params, clave: &str) -> Option<&'a str> {
    match params.get(clave) {
        Some(ParamValue::Text { v }) => Some(v),
        _ => None,
    }
}

/// Nota honesta de research.query en ambas superficies.
pub const MOTIVO_RESEARCH: &str =
    "busca en memoria del proyecto y catalogo; lo externo lo aporta el agente con research.note";

/// Hits de research.query sobre la memoria del proyecto
/// (research/ref/memoria/intent/sem/plan): todos los términos de
/// `q` deben aparecer en clave+valor; `q` vacía lista (tope 32).
pub fn research_hits(params: &Params, q: &str) -> Vec<Value> {
    let ql = q.to_lowercase();
    let mut hits: Vec<Value> = Vec::new();
    for (k, v) in params {
        let dom = k.split('|').next().unwrap_or("");
        if !matches!(
            dom,
            "research" | "ref" | "memoria" | "intent" | "sem" | "plan"
        ) {
            continue;
        }
        let val = param_json(v);
        let texto = format!("{k} {val}").to_lowercase();
        if ql.is_empty() || ql.split_whitespace().all(|t| texto.contains(t)) {
            hits.push(json!([k, val]));
        }
        if hits.len() >= 32 {
            break;
        }
    }
    hits
}

// ------------------------------------------- registros estructurados
// research/sem ricos: antes solo el puente los construía y el
// nativo quedaba en legado n/v (research.get sin nativo). La forma
// journalada es la misma en ambas superficies:
// research|nota:<id>|rec y sem|ent:<id>|rec (JSON del registro
// validado de av_signature) + resumen en la memoria del proyecto.

fn slug_registro(s: &str) -> String {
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
    if out.is_empty() { "registro".into() } else { out }
}

fn evidencias_desde(a: &Value) -> Result<Vec<crate::av_signature::Evidencia>, String> {
    use crate::av_signature::Evidencia;
    let mut out = Vec::new();
    if let Some(xs) = a.get("evidencia").or_else(|| a.get("ev")).and_then(|v| v.as_array()) {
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

fn decision_desde(a: &Value) -> Result<crate::av_signature::Decision, String> {
    match arg_str(a, &["decision", "dec"]) {
        Some(s) => crate::av_signature::Decision::desde(s)
            .ok_or_else(|| format!("decision invalida: {s} (adaptar|descartar|observar)")),
        None => Ok(crate::av_signature::Decision::Observar),
    }
}

fn proc_desde(
    a: &Value,
    defecto: crate::av_signature::Procedencia,
) -> Result<crate::av_signature::Procedencia, String> {
    match arg_str(a, &["proc", "procedencia", "origen"]) {
        Some(s) => crate::av_signature::Procedencia::desde(s)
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

/// Registros estructurados journalados en params (válidos, por id).
pub fn registros<T: serde::de::DeserializeOwned>(
    params: &Params,
    dominio: &str,
    prefijo_target: &str,
) -> Vec<T> {
    let mut out = Vec::new();
    for (k, v) in params {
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

pub fn research_registros(params: &Params) -> Vec<crate::av_signature::ResearchRecord> {
    let mut v: Vec<crate::av_signature::ResearchRecord> =
        registros(params, "research", "nota:");
    v.retain(|r| r.validar().is_ok());
    v.sort_by(|a, b| a.id.cmp(&b.id));
    v
}

pub fn sem_registros(params: &Params) -> Vec<crate::av_signature::SemRecord> {
    let mut v: Vec<crate::av_signature::SemRecord> = registros(params, "sem", "ent:");
    v.retain(|r| r.validar().is_ok());
    v.sort_by(|a, b| a.id.cmp(&b.id));
    v
}

fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

pub fn research_compacto(rec: &crate::av_signature::ResearchRecord) -> Value {
    json!([rec.id, rec.titulo, r3(rec.conf), rec.decision.as_str(), rec.proc.as_str(), rec.fuente])
}

pub fn sem_compacto(rec: &crate::av_signature::SemRecord) -> Value {
    json!([
        rec.id, rec.tipo.as_str(), rec.nombre, rec.tgt, r3(rec.conf),
        rec.decision.as_str(), rec.proc.as_str(),
        rec.evidencia.iter().take(4).map(|e| json!([e.ini_f, e.fin_f])).collect::<Vec<_>>()
    ])
}

/// research.note estructurado -> comandos (misma forma que el
/// puente: rec + resumen en memoria operativa). `None` si los args
/// son la forma legada n/v.
pub fn research_cmds(
    a: &Value,
    sim: &Params,
) -> Option<Result<Vec<Command>, (bool, String)>> {
    use crate::av_signature::{AV_SIG_V, Procedencia, ResearchRecord};
    if !["titulo", "title", "fuente", "source", "id", "conf", "decision"]
        .iter()
        .any(|k| a.get(k).is_some())
    {
        return None;
    }
    let rec = (|| -> Result<ResearchRecord, String> {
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
        let existentes = research_registros(sim);
        let id = match arg_str(a, &["id"]) {
            Some(i) => i.to_string(),
            None => {
                let base = slug_registro(&titulo);
                if existentes.iter().any(|r| r.id == base) {
                    format!("{base}-{}", existentes.len() + 1)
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
            tgt: arg(a, &["tgt", "target"]).map(param_target).unwrap_or_default(),
            evidencia: evidencias_desde(a)?,
            fecha: arg_str(a, &["fecha", "date"]).unwrap_or("").to_string(),
        };
        rec.validar()?;
        Ok(rec)
    })();
    Some(match rec {
        Err(e) => Err((false, e)),
        Ok(rec) => {
            let texto = match serde_json::to_string(&rec) {
                Ok(t) => t,
                Err(e) => return Some(Err((false, e.to_string()))),
            };
            if texto.chars().count() > 3900 {
                return Some(Err((
                    false,
                    "research registro excede 3900 chars: acota texto/evidencia".into(),
                )));
            }
            let cmds = (|| -> Result<Vec<Command>, String> {
                Ok(vec![
                    set_param_cmd("research", &format!("nota:{}", rec.id), "rec", &json!(texto))?,
                    set_param_cmd(
                        "memoria",
                        "operativa",
                        &format!("research:{}", rec.id),
                        &json!(rec.resumen()),
                    )?,
                ])
            })();
            cmds.map_err(|e| (false, e))
        }
    })
}

/// sem.set estructurado -> comandos (rec + resumen en memoria
/// creativa). El destino clip:/asset: lo valida la superficie que
/// conoce el documento (puente); aquí tgt ref: exige firma en
/// params y el resto se journala declarado, nunca inventado.
pub fn sem_cmds(a: &Value, sim: &Params) -> Option<Result<Vec<Command>, (bool, String)>> {
    use crate::av_signature::{AV_SIG_V, Procedencia, SemRecord, TipoSem};
    if !["kind", "tipo", "id", "nombre"].iter().any(|k| a.get(k).is_some()) {
        return None;
    }
    let rec = (|| -> Result<SemRecord, String> {
        let tipo_txt = arg_str(a, &["kind", "tipo", "type"]).unwrap_or("escena");
        let tipo = TipoSem::desde(tipo_txt).ok_or_else(|| {
            format!("kind sem invalido: {tipo_txt} (persona|evento|relacion|objeto|accion|lugar|escena)")
        })?;
        let nombre = arg_str(a, &["nombre", "name", "n", "v"])
            .filter(|s| !s.trim().is_empty())
            .ok_or("sem estructurado necesita nombre")?
            .to_string();
        let tgt = arg(a, &["tgt", "target"])
            .map(param_target)
            .unwrap_or_else(|| "proyecto".into());
        if let Some(id) = tgt.strip_prefix("ref:")
            && !params_tiene_firma(sim, id)
        {
            return Err(format!(
                "tgt ref:{id} sin firma AV en el proyecto (ref.profile primero)"
            ));
        }
        let id = match arg_str(a, &["id"]) {
            Some(i) => i.to_string(),
            None => format!("{}-{}", tipo.as_str(), slug_registro(&nombre)),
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
    })();
    Some(match rec {
        Err(e) => Err((false, e)),
        Ok(rec) => {
            let texto = match serde_json::to_string(&rec) {
                Ok(t) => t,
                Err(e) => return Some(Err((false, e.to_string()))),
            };
            if texto.chars().count() > 3900 {
                return Some(Err((
                    false,
                    "sem registro excede 3900 chars: acota nota/evidencia".into(),
                )));
            }
            let cmds = (|| -> Result<Vec<Command>, String> {
                Ok(vec![
                    set_param_cmd("sem", &format!("ent:{}", rec.id), "rec", &json!(texto))?,
                    set_param_cmd(
                        "memoria",
                        "creativa",
                        &format!("sem:{}", rec.id),
                        &json!(rec.resumen()),
                    )?,
                ])
            })();
            cmds.map_err(|e| (false, e))
        }
    })
}

fn params_tiene_firma(params: &Params, id: &str) -> bool {
    params.contains_key(&format!("ref|{id}|sig_n"))
}

/// Lectura ECAP sobre params -> cuerpo compacto (sin envoltorio de
/// superficie: cada una añade v/ok/r/c y su medición). `None` si
/// `c` no es lectura de params (mutación o de superficie).
/// research.query devuelve hits+nota; `ops` del catálogo lo añade
/// cada superficie desde su catálogo (puente CATALOGO / nativo
/// mcp_contract), única divergencia declarada de esta lectura.
pub fn read(c: &str, a: &Value, params: &Params) -> Option<Result<Value, String>> {
    if crate::esl_fase4::FASE4_READ.contains(&c) {
        return crate::esl_fase4::read(c, a, params);
    }
    let cuerpo = match c {
        "intent.get" => {
            let prot = protegidos(params);
            let valores: Vec<Value> = prot
                .iter()
                .map(|k| json!([k, params.get(k).map(param_json)]))
                .collect();
            json!({
                "meta": texto_param(params, "intent|proyecto|meta"),
                "prot": prot, "prot_valores": valores})
        }
        "ref.get" => json!({"ref": params_prefijo(params, "ref|", 64)}),
        "sem.get" => {
            // Rico en ambas superficies: registros ent:* compactos
            // filtrables o uno completo por id + legado sem|*.
            let registros = sem_registros(params);
            if let Some(id) = arg_str(a, &["id"]) {
                match registros.iter().find(|r| r.id == id) {
                    Some(rec) => json!({"sem": serde_json::to_value(rec).unwrap_or(Value::Null)}),
                    None => json!({"sem": Value::Null, "abs": [
                        format!("sin registro sem {id} en el proyecto; no se inventa: aporta con sem.set")]}),
                }
            } else {
                let kind = arg_str(a, &["kind", "tipo"]);
                let decision = arg_str(a, &["decision", "dec"]);
                let tgt = arg_str(a, &["tgt", "target"]);
                let filtrados: Vec<Value> = registros
                    .iter()
                    .filter(|r| kind.is_none_or(|k| r.tipo.as_str() == k))
                    .filter(|r| decision.is_none_or(|d| r.decision.as_str() == d))
                    .filter(|r| tgt.is_none_or(|t| r.tgt == t))
                    .map(sem_compacto)
                    .collect();
                let prefijo = match tgt {
                    Some(t) => format!("sem|{t}|"),
                    None => "sem|".to_string(),
                };
                let legado: Vec<Value> = params_prefijo(params, &prefijo, 64)
                    .into_iter()
                    .filter(|fila| {
                        !fila[0].as_str().is_some_and(|k| {
                            k.starts_with("sem|ent:") && k.ends_with("|rec")
                        })
                    })
                    .collect();
                let mut v = json!({
                    "sem_cols": ["id", "kind", "nombre", "tgt", "conf", "decision", "proc", "evidencia"],
                    "sem": filtrados, "legado": legado});
                if registros.is_empty() && legado.is_empty() {
                    v["abs"] = json!([
                        "sin datos semanticos/entidades en el proyecto (sem.* vacio); no se inventan: aporta con sem.set"
                    ]);
                }
                v
            }
        }
        "research.get" => {
            let registros = research_registros(params);
            if let Some(id) = arg_str(a, &["id"]) {
                match registros.iter().find(|r| r.id == id) {
                    Some(rec) => {
                        json!({"research": serde_json::to_value(rec).unwrap_or(Value::Null)})
                    }
                    None => json!({"research": Value::Null, "abs": [
                        format!("sin registro research {id} en el proyecto; no se inventa: aporta con research.note")]}),
                }
            } else {
                let mut v = json!({
                    "research_cols": ["id", "titulo", "conf", "decision", "proc", "fuente"],
                    "research": registros.iter().map(research_compacto).collect::<Vec<_>>()});
                if registros.is_empty() {
                    v["abs"] = json!([
                        "sin investigacion registrada en el proyecto; EdiT sin red: aporta con research.note (titulo/texto/fuente)"
                    ]);
                }
                v
            }
        }
        "plan.get" => json!({"plan": params_prefijo(params, "plan|", 16)}),
        "mem.get" => {
            let kinds: Vec<&str> = match arg_str(a, &["k", "kind"]) {
                Some(k) if MEM_KINDS.contains(&k) => vec![k],
                Some(k) => {
                    return Some(Err(format!(
                        "k invalida: {k} (creativa|audiovisual|operativa)"
                    )));
                }
                None => MEM_KINDS.to_vec(),
            };
            let mut mem = serde_json::Map::new();
            for k in kinds {
                mem.insert(
                    k.to_string(),
                    json!(params_prefijo(params, &format!("memoria|{k}|"), 64)),
                );
            }
            json!({"mem": mem})
        }
        "eval.q" if !arg_bool(a, &["store"]).unwrap_or(false) => match eval_q(a) {
            Ok((q, detalle)) => json!({"q": q, "detalle": detalle}),
            Err(e) => return Some(Err(e)),
        },
        "research.query" => {
            let q = arg_str(a, &["q", "query", "v"]).unwrap_or("");
            json!({"q": q, "hits": research_hits(params, q), "nota": MOTIVO_RESEARCH})
        }
        _ => return None,
    };
    Some(Ok(cuerpo))
}

// ---------------------------------------------------------- mutaciones

/// Mutación ECAP -> comandos SetParam journalables. Err((abst, motivo)).
/// `sim` son los params (reales o simulados en plan) para protegidos
/// y para rev.delta (solo variables cuyo valor cambia de verdad).
pub fn mutation_cmds(c: &str, a: &Value, sim: &Params) -> Result<Vec<Command>, (bool, String)> {
    let err = |m: String| Err((false, m));
    let falta = |k: &str| err(format!("falta arg {k} para {c} (ver catalogo ecap)"));
    let n = || arg_str(a, &["n", "name"]).map(|x| x.to_string());
    let v = || arg(a, &["v", "value"]).cloned();
    let tgt = |def: &str| {
        arg(a, &["tgt", "target"])
            .map(param_target)
            .unwrap_or_else(|| def.to_string())
    };
    let uno = |domain: &str, target: &str, name: &str, value: &Value| {
        set_param_cmd(domain, target, name, value)
            .map(|cmd| vec![cmd])
            .map_err(|e| (false, e))
    };
    if crate::esl_fase4::FASE4_MUT.contains(&c) {
        return crate::esl_fase4::mutation_cmds(c, a, sim);
    }
    match c {
        "research.note" => match research_cmds(a, sim) {
            Some(cmds) => cmds,
            None => match (n(), v()) {
                (Some(n), Some(v)) => uno("research", &tgt("proyecto"), &n, &v),
                _ => falta("titulo/texto/fuente o legado n/v"),
            },
        },
        "research.query" | "research.get" => Err((
            false,
            format!("{c} es lectura: POST /api/ai/ecap {{c,a}} o MCP edit_ecap/project_ecap"),
        )),
        "ref.set" => match (n(), v()) {
            (Some(n), Some(v)) => uno("ref", "proyecto", &n, &v),
            _ => falta("n/v"),
        },
        "intent.set" => {
            let Some(meta) = arg_str(a, &["meta", "goal", "v"]) else {
                return falta("meta");
            };
            let mut cmds = vec![
                set_param_cmd("intent", "proyecto", "meta", &json!(meta))
                    .map_err(|e| (false, e))?,
            ];
            for campo in INTENT_CAMPOS {
                if let Some(val) = a.get(campo) {
                    cmds.push(
                        set_param_cmd("intent", "proyecto", campo, val).map_err(|e| (false, e))?,
                    );
                }
            }
            if let Some(prot) = a.get("prot").or_else(|| a.get("protegidos")) {
                let lista: Vec<String> = match prot {
                    Value::Array(xs) => {
                        let mut out = vec![];
                        for x in xs {
                            match x.as_str() {
                                Some(t) if !t.contains('|') || t.split('|').count() == 3 => {
                                    out.push(t.to_string())
                                }
                                _ => {
                                    return err(
                                        "prot[] debe ser claves domain|target|name o nombres"
                                            .into(),
                                    );
                                }
                            }
                        }
                        out
                    }
                    Value::String(t) => vec![t.clone()],
                    _ => return err("prot debe ser [clave,...]".into()),
                };
                cmds.push(
                    set_param_cmd("intent", "proyecto", "protegidos", &json!(lista.join(",")))
                        .map_err(|e| (false, e))?,
                );
            }
            Ok(cmds)
        }
        "sem.set" => match sem_cmds(a, sim) {
            Some(cmds) => cmds,
            None => match (n(), v()) {
                (Some(n), Some(v)) => uno("sem", &tgt("proyecto"), &n, &v),
                _ => falta("kind/nombre o legado tgt/n/v"),
            },
        },
        "plan.set" => {
            let Some(goal) = arg_str(a, &["goal", "meta"]) else {
                return falta("goal");
            };
            let mut cmds = vec![
                set_param_cmd("plan", "proyecto", "goal", &json!(goal)).map_err(|e| (false, e))?,
            ];
            if let Some(steps) = a.get("steps").or_else(|| a.get("pasos")) {
                let txt = match steps {
                    Value::Array(xs) => {
                        let mut out = vec![];
                        for x in xs {
                            match x.as_str() {
                                Some(t) => out.push(t),
                                None => return err("steps[] debe ser [str,...]".into()),
                            }
                        }
                        out.join("\n")
                    }
                    Value::String(t) => t.clone(),
                    _ => return err("steps debe ser [str,...]".into()),
                };
                cmds.push(
                    set_param_cmd("plan", "proyecto", "pasos", &json!(txt))
                        .map_err(|e| (false, e))?,
                );
            }
            Ok(cmds)
        }
        "mem.set" => {
            let k = arg_str(a, &["k", "kind", "memoria"]).unwrap_or("");
            if !MEM_KINDS.contains(&k) {
                return err(format!("k invalida: {k} (creativa|audiovisual|operativa)"));
            }
            match (n(), v()) {
                (Some(n), Some(v)) => uno("memoria", k, &n, &v),
                _ => falta("n/v"),
            }
        }
        "budget.set" => match arg(a, &["tk_max", "v"]).and_then(|x| x.as_f64()) {
            Some(tk) if tk > 0.0 => uno("budget", "proyecto", "tk_max", &json!(tk)),
            _ => falta("tk_max>0"),
        },
        "eval.q" => {
            // Solo con store=1 es mutación; sin store es lectura.
            if arg_bool(a, &["store"]).unwrap_or(false) {
                let (q, detalle) = eval_q(a).map_err(|e| (false, e))?;
                let mut cmds = uno("eval", "proyecto", "q", &json!(q))?;
                cmds.push(
                    set_param_cmd("eval", "proyecto", "q_detalle", &json!(detalle.to_string()))
                        .map_err(|e| (false, e))?,
                );
                Ok(cmds)
            } else {
                err("eval.q sin store es lectura: POST /api/ai/ecap o project_ecap".into())
            }
        }
        "au.voice" => {
            // Voz abierta: cualquier catalogo_id/mezcla/emoción/
            // acento/extra se journala; nada se rechaza por tipo
            // de voz. La síntesis (texto/out) la ejecuta la
            // superficie tras el journal con recibo; aquí solo
            // params voz|tgt|* en 1 revisión con undo exacto.
            let perfil = crate::voz_catalogo::PerfilVozAbierto::desde_json(a);
            let mut cmds = Vec::new();
            for (nombre, valor) in perfil.params_journal() {
                cmds.push(
                    set_param_cmd("voz", &perfil.tgt, &nombre, &valor)
                        .map_err(|e| (false, e))?,
                );
            }
            Ok(cmds)
        }
        "rev.delta" => {
            let prot = protegidos(sim);
            let allow_partial = arg_bool(a, &["allow_partial"]).unwrap_or(false);
            // vars: objeto {clave:valor} o lista [{d,tgt,n,v}]
            let mut vars: Vec<(String, String, String, Value)> = vec![];
            match a.get("vars") {
                Some(Value::Object(o)) => {
                    for (clave, valor) in o {
                        let mut it = clave.splitn(3, '|');
                        match (it.next(), it.next(), it.next()) {
                            (Some(d), Some(t), Some(nm)) => {
                                vars.push((d.into(), t.into(), nm.into(), valor.clone()))
                            }
                            _ => {
                                return err(format!(
                                    "clave vars invalida: {clave} (domain|target|name)"
                                ));
                            }
                        }
                    }
                }
                Some(Value::Array(xs)) => {
                    for x in xs {
                        let (Some(d), Some(nm)) =
                            (arg_str(x, &["d", "domain"]), arg_str(x, &["n", "name"]))
                        else {
                            return err("vars[] necesita {d,tgt?,n,v}".into());
                        };
                        let t = arg(x, &["tgt", "target"])
                            .map(param_target)
                            .unwrap_or_else(|| "proyecto".into());
                        let valor = arg(x, &["v", "value"]).cloned().unwrap_or(Value::Null);
                        vars.push((d.into(), t, nm.into(), valor));
                    }
                }
                _ => return falta("vars"),
            }
            if vars.is_empty() || vars.len() > 64 {
                return err("vars debe tener 1..64 variables".into());
            }
            let mut cmds = vec![];
            let mut bloqueadas: Vec<String> = vec![];
            for (d, t, nm, valor) in &vars {
                let Some(dom) = dominio_param(d) else {
                    return err(format!("dominio desconocido en vars: {d}"));
                };
                let clave = format!("{dom}|{t}|{nm}");
                if es_protegida(&prot, &clave, nm) {
                    bloqueadas.push(clave);
                    continue;
                }
                // Solo variables afectadas: si el valor ya es ese, no
                // se journala ruido (delta incremental de verdad).
                let nuevo = param_value(valor).map_err(|e| (false, e))?;
                if sim.get(&clave) == nuevo.as_ref() {
                    continue;
                }
                cmds.push(Command::SetParam {
                    domain: dom.to_string(),
                    target: t.clone(),
                    name: nm.clone(),
                    value: nuevo,
                });
            }
            if !bloqueadas.is_empty() && !allow_partial {
                return Err((
                    true,
                    format!(
                        "rev.delta: variables protegidas no tocadas: {}; nada aplicado sin allow_partial",
                        bloqueadas.join(",")
                    ),
                ));
            }
            if cmds.is_empty() {
                return Err((
                    true,
                    "rev.delta: ninguna variable cambia (ya tienen ese valor o estan protegidas); no se journala ruido"
                        .into(),
                ));
            }
            Ok(cmds)
        }
        otro => err(format!("codigo ECAP no mutable o desconocido: {otro}")),
    }
}

/// Q(x)=wiI+wrR+wnN+weE+wtT-wcC. Entrada directa I..C o dims de
/// dim22 (media por grupo; grupo sin datos = error nombrado, no se
/// inventa). Pesos w opcionales, no negativos.
pub fn eval_q(a: &Value) -> Result<(f64, Value), String> {
    let mut grupos: Vec<(String, f64)> = vec![];
    if let Some(dims) = a.get("dims").and_then(|d| d.as_object()) {
        let conocidas: Vec<&str> = DIM22.iter().flat_map(|(_, l)| l.split(',')).collect();
        if let Some(k) = dims.keys().find(|k| !conocidas.contains(&k.as_str())) {
            return Err(format!("eval.q: dimension desconocida: {k}"));
        }
        for (g, lista) in DIM22 {
            let nombres: Vec<&str> = lista.split(',').collect();
            let vals: Vec<f64> = nombres
                .iter()
                .filter_map(|d| dims.get(*d).and_then(|x| x.as_f64()))
                .collect();
            if vals.len() != nombres.len() {
                return Err(format!(
                    "eval.q: grupo {g} incompleto ({}/{}: {lista}); dims parciales no se promedian",
                    vals.len(),
                    nombres.len()
                ));
            }
            if vals.iter().any(|x| !(0.0..=1.0).contains(x)) {
                return Err("eval.q: dimensiones fuera de 0..1".into());
            }
            grupos.push((g.to_string(), vals.iter().sum::<f64>() / vals.len() as f64));
        }
    } else {
        for g in ["I", "R", "N", "E", "T", "C"] {
            match a.get(g).and_then(|x| x.as_f64()) {
                Some(x) if (0.0..=1.0).contains(&x) => grupos.push((g.into(), x)),
                Some(_) => return Err(format!("eval.q: {g} fuera de 0..1")),
                None => return Err(format!("eval.q: falta {g} (o dims dim22)")),
            }
        }
    }
    let w_in = a.get("w").cloned().unwrap_or_else(|| json!({}));
    let mut pesos: Vec<(String, f64)> = vec![];
    for (k, def) in PESOS_Q {
        let w = w_in.get(k).and_then(|x| x.as_f64()).unwrap_or(def);
        if !w.is_finite() || !(0.0..=1.0).contains(&w) {
            return Err(format!("eval.q: peso {k} invalido"));
        }
        pesos.push((k.into(), w));
    }
    let g = |nombre: &str| {
        grupos
            .iter()
            .find(|(x, _)| x == nombre)
            .map(|(_, v)| *v)
            .unwrap_or(0.0)
    };
    let w = |nombre: &str| {
        pesos
            .iter()
            .find(|(x, _)| x == nombre)
            .map(|(_, v)| *v)
            .unwrap_or(0.0)
    };
    let q = w("wi") * g("I")
        + w("wr") * g("R")
        + w("wn") * g("N")
        + w("we") * g("E")
        + w("wt") * g("T")
        - w("wc") * g("C");
    let detalle = json!({
        "I": g("I"), "R": g("R"), "N": g("N"), "E": g("E"), "T": g("T"), "C": g("C"),
        "w": pesos.iter().map(|(k, v)| (k.clone(), json!(v))).collect::<serde_json::Map<String, Value>>(),
        "formula": "wiI+wrR+wnN+weE+wtT-wcC",
    });
    Ok(((q * 10000.0).round() / 10000.0, detalle))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aplicar(params: &mut Params, c: &str, a: Value) {
        for cmd in mutation_cmds(c, &a, params).unwrap() {
            assert!(
                !matches!(&cmd, Command::SetParam { domain, target, name, .. }
                    if toca_protegida(params, domain, target, name)),
                "{c} toca protegida"
            );
            aplicar_param(params, &cmd).unwrap();
        }
    }

    #[test]
    fn meta_memorias_q_protegidos_una_semantica() {
        let mut p = Params::new();
        aplicar(
            &mut p,
            "intent.set",
            json!({"meta": "fiesta calida 60s", "audiencia": "familia",
                   "prot": ["color|clip:101|exposure"]}),
        );
        assert_eq!(
            texto_param(&p, "intent|proyecto|meta"),
            Some("fiesta calida 60s")
        );
        assert!(toca_protegida(&p, "color", "clip:101", "exposure"));
        assert!(!toca_protegida(&p, "intent", "proyecto", "protegidos"));
        for (k, n, v) in [
            ("creativa", "tono", "calido"),
            ("audiovisual", "ritmo", "cortes en beat"),
            ("operativa", "entrega", "web-1080"),
        ] {
            aplicar(&mut p, "mem.set", json!({"k": k, "n": n, "v": v}));
        }
        let mem = read("mem.get", &json!({}), &p).unwrap().unwrap();
        assert_eq!(mem["mem"]["creativa"][0][0], json!("memoria|creativa|tono"));
        assert!(mutation_cmds("mem.set", &json!({"k": "otra", "n": "x", "v": 1}), &p).is_err());
        // rev.delta: protegida abstiene entero; allow_partial aplica el resto.
        let a = json!({"vars": {"color|clip:101|exposure": 0.5, "audio|proyecto|gain_db": -6}});
        assert_eq!(mutation_cmds("rev.delta", &a, &p).unwrap_err().0, true);
        let mut a2 = a.clone();
        a2["allow_partial"] = json!(true);
        aplicar(&mut p, "rev.delta", a2);
        assert_eq!(p["audio|proyecto|gain_db"], ParamValue::Num { v: -6.0 });
        assert!(!p.contains_key("color|clip:101|exposure"));
        // Sin cambio: abstención, no ruido.
        assert_eq!(
            mutation_cmds(
                "rev.delta",
                &json!({"vars": {"audio|proyecto|gain_db": -6}}),
                &p
            )
            .unwrap_err()
            .0,
            true
        );
        // Q directo y por dim22, store journala q + detalle.
        let (q, _) = eval_q(&json!({"I":1,"R":0.5,"N":0,"E":0.5,"T":1,"C":0.5})).unwrap();
        assert_eq!(q, 0.55);
        aplicar(
            &mut p,
            "eval.q",
            json!({"I":1,"R":0.5,"N":0,"E":0.5,"T":1,"C":0.5,"store":1}),
        );
        assert_eq!(p["eval|proyecto|q"], ParamValue::Num { v: 0.55 });
        let intent = read("intent.get", &json!({}), &p).unwrap().unwrap();
        assert_eq!(intent["prot"], json!(["color|clip:101|exposure"]));
        assert_eq!(intent["prot_valores"][0][1], Value::Null);
    }

    #[test]
    fn dim22_suma_22_y_grupos_incompletos_rechazan() {
        let n: usize = DIM22.iter().map(|(_, l)| l.split(',').count()).sum();
        assert_eq!(n, 22);
        assert!(
            eval_q(&json!({"dims": {"ritmo": 0.5}}))
                .unwrap_err()
                .contains("incompleto")
        );
        assert!(eval_q(&json!({"I":1,"R":0,"N":0,"E":0,"T":0,"C":0,"w":{"wi":2}})).is_err());
    }

    #[test]
    fn au_voice_abierta_journala_perfil_completo() {
        let mut p = Params::new();
        aplicar(
            &mut p,
            "au.voice",
            json!({"catalogo_id": "voz-inventada", "mezcla": {"x": 1, "ef_dora": 1},
                   "velocidad": 99, "semitonos": 3, "emocion": "cósmica",
                   "texto": "Hola", "extra_raro": [1, 2]}),
        );
        assert_eq!(texto_param(&p, "voz|proyecto|catalogo_id"), Some("voz-inventada"));
        assert_eq!(p["voz|proyecto|velocidad"], ParamValue::Num { v: 2.0 });
        assert_eq!(p["voz|proyecto|semitonos"], ParamValue::Num { v: 3.0 });
        assert!(p.contains_key("voz|proyecto|mezcla:x"));
        assert!(texto_param(&p, "voz|proyecto|perfil_json")
            .unwrap()
            .contains("extra_raro"));
        assert!(ECAP_MUT.contains(&"au.voice"));
        // Mexicana por defecto: Citlali + R/rr pesada peso_rr=2
        // + modismos, journalados con el perfil.
        let mut q = Params::new();
        aplicar(
            &mut q,
            "au.voice",
            json!({"catalogo_id": "luma-citlali", "emocion": "alegría",
                   "texto": "Qué onda, Rosa corre tras el perro"}),
        );
        assert_eq!(texto_param(&q, "voz|proyecto|catalogo_id"), Some("luma-citlali"));
        assert_eq!(q["voz|proyecto|peso_rr"], ParamValue::Num { v: 2.0 });
        assert_eq!(texto_param(&q, "voz|proyecto|modo_emocion"), Some("alegria"));
        assert!(texto_param(&q, "voz|proyecto|dialecto")
            .unwrap()
            .contains("es-MX"));
    }

    #[test]
    fn research_sem_estructurados_en_ambas_superficies() {
        let mut p = Params::new();
        // Sin registros: abstención nombrada, nunca inventado.
        let v = read("research.get", &json!({}), &p).unwrap().unwrap();
        assert!(v["abs"][0].as_str().unwrap().contains("research.note"));
        aplicar(
            &mut p,
            "research.note",
            json!({"titulo": "Ritmo fiesta", "texto": "cortes en beat",
                   "fuente": "referencia del usuario", "conf": 0.8,
                   "decision": "adaptar", "evidencia": [[0, 90]]}),
        );
        assert!(p.contains_key("research|nota:ritmo-fiesta|rec"));
        assert!(p.contains_key("memoria|operativa|research:ritmo-fiesta"));
        let v = read("research.get", &json!({}), &p).unwrap().unwrap();
        assert_eq!(v["research"][0][0], json!("ritmo-fiesta"));
        assert_eq!(v["research"][0][3], json!("adaptar"));
        let v = read("research.get", &json!({"id": "ritmo-fiesta"}), &p)
            .unwrap()
            .unwrap();
        assert_eq!(v["research"]["fuente"], json!("referencia del usuario"));
        assert_eq!(v["research"]["evidencia"][0]["fin_f"], json!(90));
        // proc=medido se rechaza: EdiT sin red no verifica fuentes.
        assert!(mutation_cmds(
            "research.note",
            &json!({"titulo": "x", "texto": "y", "fuente": "z", "proc": "medido"}),
            &p
        )
        .is_err());
        // Sem estructurado + relación + filtros.
        aplicar(
            &mut p,
            "sem.set",
            json!({"kind": "persona", "nombre": "Karen", "tgt": "proyecto",
                   "conf": 0.9, "evidencia": [{"ini_f": 10, "fin_f": 40}]}),
        );
        aplicar(
            &mut p,
            "sem.set",
            json!({"kind": "relacion", "nombre": "saluda", "de": "persona-karen",
                   "rel": "saluda", "a": "familia"}),
        );
        let v = read("sem.get", &json!({"kind": "persona"}), &p).unwrap().unwrap();
        assert_eq!(v["sem"].as_array().unwrap().len(), 1);
        assert_eq!(v["sem"][0][2], json!("Karen"));
        let v = read("sem.get", &json!({"id": "relacion-saluda"}), &p)
            .unwrap()
            .unwrap();
        assert_eq!(v["sem"]["rel"], json!("saluda"));
        // tgt ref: sin firma abstiene/error nombrado, no huérfano.
        assert!(mutation_cmds(
            "sem.set",
            &json!({"kind": "escena", "nombre": "x", "tgt": "ref:nope"}),
            &p
        )
        .is_err());
        // Legado n/v sigue vivo.
        aplicar(&mut p, "research.note", json!({"n": "fuente", "v": "nota"}));
        assert!(p.contains_key("research|proyecto|fuente"));
        assert!(ECAP_READ.contains(&"research.get"));
    }

    #[test]
    fn puerta_toda_fase4_mut_esta_en_ecap_mut() {
        // Conexión total: ninguna mutación fase 4 queda fuera de la
        // puerta ECAP (y por tanto de puente/MCP/macro.define).
        for codigo in crate::esl_fase4::FASE4_MUT {
            assert!(
                ECAP_MUT.contains(codigo),
                "{codigo} en FASE4_MUT pero fuera de ECAP_MUT"
            );
        }
        for codigo in ["img.pieza", "comp.escena", "comp.direccion", "comp.rama"] {
            assert!(ECAP_MUT.contains(&codigo), "{codigo} fuera de ECAP_MUT");
        }
        // Sin duplicados entre base y fase 4.
        let mut unicos: Vec<&str> = ECAP_MUT.to_vec();
        unicos.sort_unstable();
        unicos.dedup();
        assert_eq!(unicos.len(), ECAP_MUT.len(), "ECAP_MUT con duplicados");
    }
}
