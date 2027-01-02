//! Familias ESL fase 4 (autoridad común LUMA/DOUNO/MCP): imagen,
//! web, gráficos, 3D, Motion, VFX, ramas creativas, selección de
//! motor y macrooperaciones.
//!
//! Misma regla que el resto de ECAP: una sola semántica aquí,
//! traducida a `Command::SetParam` journalados en 1 revisión con
//! undo exacto en ambas superficies (puente shell HTML y MCP
//! nativo). Los params usan los formatos que el consumidor de
//! preview/export ya ejecuta (capas `motion|layer:<id>|campo`,
//! grafo `vfx|proyecto|grafo`, objetos `3d|obj:<id>|campo`), así
//! ninguna familia queda declarada sin consumidor: lo que no puede
//! ejecutarse sin un insumo (posiciones para intercambiar, web sin
//! compilar, rama inexistente) abstiene nombrando el insumo.

use crate::ecap::{arg, arg_str, param_target, set_param_cmd, texto_param, Params};
use crate::{Command, ParamValue};
use serde_json::{Value, json};

/// Mutaciones fase 4 (entran en ECAP_MUT vía `ecap.rs`, que deriva
/// su lista de esta: ninguna mutación fase 4 queda fuera de la
/// puerta ECAP ni de `macro.define`).
pub const FASE4_MUT: &[&str] = &[
    "img.trace",
    "img.pieza",
    "img.parts",
    "comp.escena",
    "comp.direccion",
    "comp.rama",
    "web.compile",
    "web.export",
    "web.sync",
    "gx.link",
    "gx.swap",
    "gx.group",
    "d3.depth",
    "d3.extrude",
    "d3.material",
    "mo.bind",
    "vx.relight",
    "vx.occlude",
    "cr.branch",
    "cr.set",
    "cr.merge",
    "engine.select",
    "macro.define",
    "macro.run",
    "ir.sistema",
];

/// Lecturas fase 4.
pub const FASE4_READ: &[&str] = &["cr.compare", "macro.list"];

type Res = Result<Vec<Command>, (bool, String)>;

fn err<T>(m: impl Into<String>) -> Result<T, (bool, String)> {
    Err((false, m.into()))
}
fn abst<T>(m: impl Into<String>) -> Result<T, (bool, String)> {
    Err((true, m.into()))
}

fn id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':'))
}

fn pide_id(a: &Value, claves: &[&str], c: &str) -> Result<String, (bool, String)> {
    match arg_str(a, claves) {
        Some(id) if id_ok(id) => Ok(id.to_string()),
        Some(id) => err(format!("{c}: id inválido «{id}» (1..64 [A-Za-z0-9_:-])")),
        None => err(format!("falta arg id para {c} (ver catálogo)")),
    }
}

fn num_rango(
    a: &Value,
    claves: &[&str],
    def: f64,
    lo: f64,
    hi: f64,
    c: &str,
) -> Result<f64, (bool, String)> {
    match arg(a, claves).and_then(|v| v.as_f64()) {
        Some(v) if v.is_finite() && (lo..=hi).contains(&v) => Ok(v),
        Some(v) => err(format!("{c}: valor {v} fuera de {lo}..={hi}")),
        None => Ok(def),
    }
}

fn cmd(domain: &str, target: &str, name: &str, value: Value) -> Result<Command, (bool, String)> {
    set_param_cmd(domain, target, name, &value).map_err(|e| (false, e))
}

/// Tope real de un param de texto (contrato MCP): el payload
/// inline de una pieza/escena no puede superarlo; por encima, la
/// pieza vive una sola vez en el journal y el param guarda
/// referencia + digest (`ref_pieza`), nunca un troceo duplicado.
pub const MAX_PAYLOAD_INLINE: usize = crate::mcp_contract::MAX_TEXT_CHARS;

fn digest_ok(d: &str) -> bool {
    d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Payload de pieza/escena: inline (≤32768) o referencia al
/// registro journal (`ref_pieza` + `digest` sha256 hex). Devuelve
/// el texto que se journala en el param (None = borrar). Inline
/// que supera el tope se rechaza nombrando la ruta `ref_pieza`
/// (antes un chequeo de 4 MB era código muerto: `set_param`
/// rechazaba después con «param text invalido»).
fn texto_payload(a: &Value, claves: &[&str], c: &str) -> Result<Option<String>, (bool, String)> {
    if let Some(r) = arg_str(a, &["ref_pieza", "ref"]) {
        if !id_ok(r) {
            return err(format!("{c}: ref_pieza inválida «{r}» (id del registro journal)"));
        }
        let Some(d) = arg_str(a, &["digest", "sha256"]).filter(|d| digest_ok(d)) else {
            return err(format!(
                "{c}: ref_pieza exige digest sha256 hex de 64 del payload journalado"
            ));
        };
        return Ok(Some(
            json!({"ref_pieza": r, "digest": d.to_ascii_lowercase()}).to_string(),
        ));
    }
    let Some(v) = arg(a, claves) else {
        return err(format!(
            "{c}: falta payload inline ({}) o ref_pieza+digest al registro journal",
            claves.join("|")
        ));
    };
    if v.is_null() {
        return Ok(None);
    }
    if let Some(r) = v.get("ref_pieza").and_then(|x| x.as_str()) {
        let d = v.get("digest").and_then(|x| x.as_str()).unwrap_or("");
        if !id_ok(r) || !digest_ok(d) {
            return err(format!("{c}: ref_pieza/digest inválidos en el payload"));
        }
        return Ok(Some(
            json!({"ref_pieza": r, "digest": d.to_ascii_lowercase()}).to_string(),
        ));
    }
    let texto = match v {
        Value::String(s) => s.clone(),
        otro => otro.to_string(),
    };
    if texto.chars().count() > MAX_PAYLOAD_INLINE {
        return err(format!(
            "{c}: payload inline de {} caracteres supera el tope de param {MAX_PAYLOAD_INLINE}; journala la pieza (registro imagen_web/comp_espacial) y pasa ref_pieza+digest",
            texto.chars().count()
        ));
    }
    Ok(Some(texto))
}

/// Capas declaradas por el agente (contornos/partes desde
/// percepción) -> params motion que el consumidor ya pinta.
fn cmds_capas(capas: &[Value], c: &str) -> Result<Vec<Command>, (bool, String)> {
    if capas.len() > 64 {
        return err(format!("{c}: capas/partes > 64"));
    }
    let mut cmds = Vec::new();
    for capa in capas {
        let id = pide_id(capa, &["id"], c)?;
        let tgt = format!("layer:{id}");
        let mut alguna = false;
        for campo in [
            "tipo", "color", "x", "y", "ancho", "alto", "opacidad", "rotacion", "texto",
        ] {
            if let Some(v) = capa.get(campo) {
                cmds.push(cmd("motion", &tgt, campo, v.clone())?);
                alguna = true;
            }
        }
        if !alguna {
            return err(format!(
                "{c}: capa {id} sin campos (tipo/color/x/y/ancho/alto/opacidad)"
            ));
        }
    }
    Ok(cmds)
}

fn lista(a: &Value, claves: &[&str]) -> Vec<Value> {
    arg(a, claves)
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
}

/// Base de una rama (params al ramificar) desde sus trozos
/// journalados; rama legada sin trozos = base vacía declarada.
fn base_rama(sim: &Params, id: &str, rama: &Value) -> serde_json::Map<String, Value> {
    let trozos = rama["base_trozos"].as_u64().unwrap_or(0) as usize;
    let mut txt = String::new();
    for i in 0..trozos {
        if let Some(t) = texto_param(sim, &format!("cr|proyecto|rama:{id}:base:{i}")) {
            txt.push_str(t);
        }
    }
    serde_json::from_str::<serde_json::Map<String, Value>>(&txt).unwrap_or_default()
}

/// Cambios de una rama contra su base: clave -> valor (null =
/// borrado en la rama).
fn cambios_rama(sim: &Params, id: &str) -> Vec<(String, Value)> {
    let prefijo = format!("cr|rama:{id}|");
    sim.iter()
        .filter(|(k, _)| k.starts_with(&prefijo))
        .map(|(k, v)| {
            let clave = k[prefijo.len()..].replace('~', "|");
            let valor = crate::ecap::param_json(v);
            let valor = if valor == json!("{\"__borrado\":true}") {
                Value::Null
            } else {
                valor
            };
            (clave, valor)
        })
        .collect()
}

/// Foto de identidad del estado (conteo+hash FNV de claves/valores):
/// ramificar/comparar no inventa diferencias.
fn hash_estado(sim: &Params) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (k, v) in sim {
        for b in format!("{k}={:?}", v).bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

/// ¿Trae `a` alguna de estas claves? (forma de la op: las tres
/// formas de img.pieza/comp.* conviven por guarda, sin duplicar
/// brazos inalcanzables).
fn tiene(a: &Value, claves: &[&str]) -> bool {
    claves.iter().any(|k| a.get(k).is_some())
}

/// Mutación fase 4 -> SetParam journalables. `sim` = params actuales
/// (para intercambios, existencia y expansión de macros).
pub fn mutation_cmds(c: &str, a: &Value, sim: &Params) -> Res {
    match c {
        "img.trace" | "img.parts" => {
            let id = pide_id(a, &["id"], c)?;
            let tgt = arg(a, &["tgt", "target"])
                .map(param_target)
                .unwrap_or_else(|| "proyecto".into());
            let (nombre, capas) = if c == "img.trace" {
                (format!("trace:{id}"), lista(a, &["capas", "contornos"]))
            } else {
                (format!("parts:{id}"), lista(a, &["partes", "capas"]))
            };
            let config = json!({
                // Honestidad de recibo: sin asset medido son capas
                // declaradas por el agente, no trazado medido.
                "modo": if arg_str(a, &["asset"]).is_some() {
                    "asset_declarado_sin_trazado_medido_en_esl"
                } else {
                    "capas_declaradas_sin_trazado_medido"
                },
                "asset": arg_str(a, &["asset"]).unwrap_or(""),
                "frame": arg(a, &["frame"]).and_then(|v| v.as_u64()).unwrap_or(0),
                "umbral": num_rango(a, &["umbral"], 0.5, 0.0, 1.0, c)?,
                "colores": num_rango(a, &["colores"], 16.0, 2.0, 64.0, c)?,
                "suavizado": num_rango(a, &["suavizado"], 0.0, 0.0, 8.0, c)?,
                "capas": capas.iter().filter_map(|x| arg_str(x, &["id"])).collect::<Vec<_>>(),
            });
            let mut cmds = vec![cmd("img", &tgt, &nombre, json!(config.to_string()))?];
            cmds.extend(cmds_capas(&capas, c)?);
            Ok(cmds)
        }
        "img.pieza" if !tiene(a, &["svg", "capas", "partes", "inicio"]) => {
            // Pieza imagen↔código: payload inline (código o JSON de
            // pieza {codigo,svg,residuo_codigo,start,end}) o
            // ref_pieza al registro journal `imagen_web`. El
            // consumidor compone sus capas; la referencia se
            // resuelve contra el journal en la entrega nativa y
            // abstiene nombrada donde no hay journal (puente).
            let id = pide_id(a, &["id"], c)?;
            if !tiene(a, &["pieza", "payload", "v", "codigo", "ref_pieza", "ref"]) {
                return abst("img.pieza: falta el insumo codigo/svg o payload/ref_pieza+digest; sin insumo no hay pieza que journalar");
            }
            let texto = texto_payload(a, &["pieza", "payload", "v", "codigo"], c)?;
            Ok(vec![cmd(
                "img",
                "proyecto",
                &format!("pieza:{id}"),
                texto.map_or(Value::Null, Value::String),
            )?])
        }
        "comp.escena" if !tiene(a, &["capas", "layers", "objetos", "objects", "composicion", "comp"]) => {
            // Escena de composición espacial: payload inline o
            // ref_pieza al registro journal `comp_espacial`.
            let id = pide_id(a, &["id"], c)?;
            if !tiene(a, &["escena", "payload", "v", "ref_pieza", "ref"]) {
                return abst("comp.escena: falta el insumo capas/objetos, composicion JSON o payload/ref_pieza+digest; una escena vacía no se journala");
            }
            let texto = texto_payload(a, &["escena", "payload", "v"], c)?;
            Ok(vec![cmd(
                "comp",
                "proyecto",
                &format!("escena:{id}"),
                texto.map_or(Value::Null, Value::String),
            )?])
        }
        "comp.direccion" if !tiene(a, &["objetivo", "goal", "mood", "animo", "direccion", "direction", "intensidad", "ambiente"]) => {
            let id = pide_id(a, &["id"], c)?;
            if !sim.contains_key(&format!("comp|proyecto|escena:{id}")) {
                return abst(format!(
                    "comp.direccion: «{id}» sin escena; primero comp.escena con ese id"
                ));
            }
            let direccion = json!({
                "intencion": arg_str(a, &["intencion", "intent", "v"]).unwrap_or(""),
                "peso": num_rango(a, &["peso", "weight"], 1.0, 0.0, 1.0, c)?,
            });
            Ok(vec![cmd(
                "comp",
                "proyecto",
                &format!("direccion:{id}"),
                json!(direccion.to_string()),
            )?])
        }
        "comp.rama" if tiene(a, &["escena"]) && !tiene(a, &["ops", "desde", "from", "nota", "note"]) => {
            // Memoria de rama de la escena espacial (dominio comp;
            // la rama de proyecto es cr.*): registro con origen.
            let id = pide_id(a, &["id", "rama"], c)?;
            let rama = json!({
                "escena": arg_str(a, &["escena"]).unwrap_or(""),
                "desde": arg_str(a, &["desde", "from"]).unwrap_or("principal"),
                "nota": arg_str(a, &["nota", "note"]).unwrap_or(""),
            });
            Ok(vec![cmd(
                "comp",
                "proyecto",
                &format!("rama:{id}"),
                json!(rama.to_string()),
            )?])
        }
        "ir.sistema" => {
            // IR creativa: misma semántica que el antiguo caso
            // especial del puente, ahora en el catálogo único:
            // ir|proyecto|sistema = JSON SistemaCreativo; null borra.
            let tgt = arg(a, &["tgt", "target"])
                .map(param_target)
                .unwrap_or_else(|| "proyecto".into());
            if tgt != "proyecto" {
                return err("ir.sistema: solo tgt proyecto (ir|proyecto|sistema)");
            }
            let Some(v) = arg(a, &["v", "value", "sistema"]) else {
                return err("ir.sistema: falta v (JSON SistemaCreativo o null para borrar)");
            };
            if v.is_null() {
                return Ok(vec![cmd("ir", "proyecto", "sistema", Value::Null)?]);
            }
            let texto = match v {
                Value::String(s) => s.clone(),
                otro => otro.to_string(),
            };
            if texto.chars().count() > MAX_PAYLOAD_INLINE {
                return err(format!(
                    "ir.sistema: sistema de {} caracteres supera el tope de param {MAX_PAYLOAD_INLINE}; las cargas grandes van por referencia ref:<clase>:<id>:<digest> en el nodo",
                    texto.chars().count()
                ));
            }
            Ok(vec![cmd("ir", "proyecto", "sistema", json!(texto))?])
        }
        "web.compile" => {
            let id = pide_id(a, &["id"], c)?;
            let fuente = arg_str(a, &["fuente", "source", "html"])
                .filter(|f| f.contains('<') && f.len() <= 30_000)
                .ok_or_else(|| {
                    (
                        false,
                        "web.compile: falta fuente HTML/SVG (<=30000 chars)".into(),
                    )
                })?;
            let inicio = num_rango(a, &["inicio", "start"], 0.0, 0.0, 432_000.0, c)? as u64;
            let fin = num_rango(a, &["fin", "end"], 240.0, 1.0, 432_000.0, c)? as u64;
            if fin <= inicio {
                return err("web.compile: fin debe ser > inicio");
            }
            Ok(vec![
                cmd("web", "proyecto", &format!("compilado:{id}"), json!(fuente))?,
                cmd(
                    "web",
                    "proyecto",
                    &format!("rango:{id}"),
                    json!(json!({"inicio": inicio, "fin": fin}).to_string()),
                )?,
            ])
        }
        "web.export" | "web.sync" => {
            let id = pide_id(a, &["id"], c)?;
            if !sim.contains_key(&format!("web|proyecto|compilado:{id}")) {
                return abst(format!(
                    "{c}: «{id}» no está compilada; primero web.compile con ese id"
                ));
            }
            if c == "web.export" {
                let formato = arg_str(a, &["formato", "format"]).unwrap_or("capas");
                if !matches!(formato, "capas" | "html" | "json") {
                    return err("web.export: formato capas|html|json");
                }
                Ok(vec![cmd(
                    "web",
                    "proyecto",
                    &format!("export:{id}"),
                    json!(formato),
                )?])
            } else {
                let fps_num = num_rango(a, &["fps_num"], 24.0, 1.0, 1000.0, c)? as u64;
                let fps_den = num_rango(a, &["fps_den"], 1.0, 1.0, 1000.0, c)? as u64;
                let offset = num_rango(
                    a,
                    &["offset", "desplazamiento"],
                    0.0,
                    -432_000.0,
                    432_000.0,
                    c,
                )? as i64;
                Ok(vec![cmd(
                    "web",
                    "proyecto",
                    &format!("sync:{id}"),
                    json!(
                        json!({"fps_num": fps_num, "fps_den": fps_den, "offset": offset})
                            .to_string()
                    ),
                )?])
            }
        }
        "img.pieza" if tiene(a, &["pieza", "imagen_web"]) => {
            // Pieza imagen-codigo-web sincronizada (PiezaImagenWeb
            // JSON: start/end/fps/codigo/svg/residuo): el
            // consumidor export hornea su SVG cuadro a cuadro a
            // capas motion con reloj racional; la clase journal
            // imagen_web es la misma pieza en la superficie.
            let id = pide_id(a, &["id"], c)?;
            let pieza = arg(a, &["pieza", "imagen_web"])
                .ok_or_else(|| (false, "img.pieza: falta pieza (JSON PiezaImagenWeb)".to_string()))?;
            let texto = match pieza {
                Value::String(s) => s.clone(),
                v => v.to_string(),
            };
            if texto.len() > 4_000_000 {
                return err("img.pieza: pieza > 4 MB");
            }
            let v: Value = serde_json::from_str(&texto)
                .map_err(|e| (false, format!("img.pieza: JSON inválido: {e}")))?;
            for campo in ["start", "end", "svg"] {
                if v.get(campo).is_none() {
                    return err(format!("img.pieza: falta campo {campo}"));
                }
            }
            Ok(vec![cmd("img", "proyecto", &format!("pieza:{id}"), json!(texto))?])
        }
        "comp.escena" if tiene(a, &["composicion", "comp"]) => {
            // Composición espacial fase 4 completa como JSON
            // (ComposicionEspacial serializable): el consumidor
            // export la parsea/valida y la ejecuta como etapa
            // final; JSON inválido abstiene allí con motivo.
            let id = pide_id(a, &["id"], c)?;
            let comp = arg(a, &["composicion", "escena", "comp"])
                .ok_or_else(|| (false, "comp.escena: falta composicion (JSON ComposicionEspacial)".to_string()))?;
            let texto = match comp {
                Value::String(s) => s.clone(),
                v => v.to_string(),
            };
            if texto.len() > 4_000_000 {
                return err("comp.escena: composicion > 4 MB");
            }
            serde_json::from_str::<Value>(&texto)
                .map_err(|e| (false, format!("comp.escena: JSON inválido: {e}")))?;
            Ok(vec![cmd("comp", "proyecto", &format!("escena:{id}"), json!(texto))?])
        }
        "comp.direccion" | "comp.rama" if tiene(a, &["objetivo", "goal", "mood", "animo", "ops"]) => {
            let id = pide_id(a, &["id"], c)?;
            if !sim.contains_key(&format!("comp|proyecto|escena:{id}")) {
                return abst(format!(
                    "{c}: «{id}» no existe; primero comp.escena con ese id"
                ));
            }
            if c == "comp.direccion" {
                let objetivo = arg_str(a, &["objetivo", "goal"]).unwrap_or("");
                if objetivo.trim().is_empty() || objetivo.len() > 512 {
                    return err("comp.direccion: objetivo 1..=512");
                }
                let mood = arg_str(a, &["mood", "animo"]).unwrap_or("cine");
                if !matches!(mood, "cine" | "fiesta" | "producto" | "documental" | "suave" | "dramatico") {
                    return err("comp.direccion: mood cine|fiesta|producto|documental|suave|dramatico");
                }
                let intent = json!({
                    "objetivo": objetivo,
                    "sujeto": arg_str(a, &["sujeto", "subject"]).unwrap_or(""),
                    "mood": mood,
                    "energia": num_rango(a, &["energia"], 0.5, 0.0, 1.0, c)?,
                    "profundidad": num_rango(a, &["profundidad"], 0.5, 0.0, 1.0, c)?,
                    "duracion_frames": num_rango(a, &["duracion_frames"], 90.0, 1.0, 1_000_000.0, c)? as u64,
                    "protegidos": lista(a, &["protegidos"]).iter().filter_map(|v| v.as_str()).collect::<Vec<_>>(),
                });
                Ok(vec![cmd("comp", "proyecto", &format!("intent:{id}"), json!(intent.to_string()))?])
            } else {
                let rama = pide_id(a, &["rama", "nombre"], c)?;
                let ops: Vec<String> = lista(a, &["ops"])
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect();
                if ops.len() > 4096 || ops.iter().any(|o| o.len() > 1024) {
                    return err("comp.rama: ops > 4096 o op > 1024");
                }
                let payload = json!({"rama": rama, "ops": ops});
                Ok(vec![cmd("comp", "proyecto", &format!("rama:{id}"), json!(payload.to_string()))?])
            }
        }
        "gx.link" | "mo.bind" => {
            let (de, a_id, prop) = if c == "gx.link" {
                (
                    pide_id(a, &["a", "de", "from"], c)?,
                    pide_id(a, &["b", "hacia", "to"], c)?,
                    arg_str(a, &["prop", "propiedad"]).unwrap_or("opacidad"),
                )
            } else {
                (
                    arg_str(a, &["de", "from", "expr"])
                        .unwrap_or("")
                        .to_string(),
                    pide_id(a, &["layer", "id", "capa"], c)?,
                    arg_str(a, &["prop", "propiedad"]).unwrap_or("opacidad"),
                )
            };
            if !matches!(prop, "x" | "y" | "ancho" | "alto" | "opacidad" | "rotacion") {
                return err(format!("{c}: prop x|y|ancho|alto|opacidad|rotacion"));
            }
            let expr = if de.contains('.') || de.contains('(') {
                de.clone()
            } else if id_ok(&de) {
                format!("layer:{de}.{prop}")
            } else {
                return err(format!("{c}: falta origen (de/from/expr)"));
            };
            Ok(vec![cmd(
                "motion",
                &format!("layer:{a_id}"),
                &format!("bind:{prop}"),
                json!(expr),
            )?])
        }
        "gx.swap" => {
            let a_id = pide_id(a, &["a"], c)?;
            let b_id = pide_id(a, &["b"], c)?;
            let mut cmds = Vec::new();
            for campo in ["x", "y"] {
                let ka = format!("motion|layer:{a_id}|{campo}");
                let kb = format!("motion|layer:{b_id}|{campo}");
                match (sim.get(&ka), sim.get(&kb)) {
                    (Some(va), Some(vb)) => {
                        cmds.push(cmd(
                            "motion",
                            &format!("layer:{a_id}"),
                            campo,
                            crate::ecap::param_json(vb),
                        )?);
                        cmds.push(cmd(
                            "motion",
                            &format!("layer:{b_id}"),
                            campo,
                            crate::ecap::param_json(va),
                        )?);
                    }
                    _ => {
                        return abst(format!(
                            "gx.swap: falta {campo} journalado en {a_id} o {b_id}; fija posiciones con mo.layer primero"
                        ));
                    }
                }
            }
            Ok(cmds)
        }
        "gx.group" => {
            let id = pide_id(a, &["id", "grupo"], c)?;
            let capas: Vec<String> = lista(a, &["capas", "layers"])
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
            if capas.is_empty() || capas.len() > 64 || !capas.iter().all(|x| id_ok(x)) {
                return err("gx.group: capas [id,...] 1..=64");
            }
            let opacidad = num_rango(a, &["opacidad"], 1.0, 0.0, 1.0, c)?;
            let mut cmds = vec![cmd(
                "motion",
                "proyecto",
                &format!("grupo:{id}"),
                json!(json!({"capas": capas, "opacidad": opacidad}).to_string()),
            )?];
            for capa in &capas {
                cmds.push(cmd("motion", &format!("layer:{capa}"), "grupo", json!(id))?);
            }
            Ok(cmds)
        }
        "d3.depth" => {
            let obj = pide_id(a, &["obj", "id", "objeto"], c)?;
            let z = num_rango(a, &["profundidad", "z", "depth"], 0.0, -100.0, 100.0, c)?;
            Ok(vec![cmd(
                "3d",
                &format!("obj:{obj}"),
                "profundidad",
                json!(z),
            )?])
        }
        "d3.extrude" => {
            let obj = pide_id(a, &["obj", "id", "objeto"], c)?;
            let distancia = num_rango(a, &["distancia", "distance"], 0.0, -10.0, 10.0, c)?;
            if distancia == 0.0 {
                return err("d3.extrude: distancia != 0");
            }
            let cara = num_rango(a, &["cara", "face"], 0.0, 0.0, 4096.0, c)? as u64;
            // Añade a la pila existente sin pisarla (no destructivo).
            let clave = format!("3d|obj:{obj}|modificadores");
            let mut pila: Vec<Value> = texto_param(sim, &clave)
                .and_then(|t| serde_json::from_str(t).ok())
                .unwrap_or_default();
            if pila.len() >= 32 {
                return abst("d3.extrude: pila de modificadores llena (32)");
            }
            pila.push(json!({"tipo": "extruir_cara", "cara": cara, "distancia": distancia}));
            Ok(vec![cmd(
                "3d",
                &format!("obj:{obj}"),
                "modificadores",
                json!(Value::Array(pila).to_string()),
            )?])
        }
        "d3.material" => {
            let obj = pide_id(a, &["obj", "id", "objeto"], c)?;
            let tgt = format!("obj:{obj}");
            let mut cmds = Vec::new();
            for campo in [
                "material",
                "color",
                "metalness",
                "roughness",
                "opacidad",
                "emisivo",
            ] {
                if let Some(v) = a.get(campo) {
                    cmds.push(cmd("3d", &tgt, campo, v.clone())?);
                }
            }
            if cmds.is_empty() {
                return err(
                    "d3.material: falta material/color/metalness/roughness/opacidad/emisivo",
                );
            }
            Ok(cmds)
        }
        "vx.relight" | "vx.occlude" => {
            let grafo = if c == "vx.relight" {
                let dir = lista(a, &["direccion", "direction"]);
                let direccion: Vec<f64> = (0..3)
                    .map(|i| {
                        dir.get(i)
                            .and_then(|v| v.as_f64())
                            .unwrap_or([0.5, 0.5, 1.0][i])
                    })
                    .collect();
                json!({"nodos": [
                    {"id": "in", "operacion": {"op": "entrada", "nombre": "imagen", "tipo": "imagen"}, "entradas": []},
                    {"id": "nrm", "operacion": {"op": "entrada", "nombre": "normal_derivada", "tipo": "normal"}, "entradas": []},
                    {"id": "luz", "operacion": {"op": "reluz", "direccion": direccion,
                        "intensidad": num_rango(a, &["intensidad"], 0.8, 0.0, 4.0, c)?,
                        "ambiente": num_rango(a, &["ambiente"], 0.35, 0.0, 2.0, c)?},
                     "entradas": ["in", "nrm"]}
                ], "salida": "luz"})
            } else {
                json!({"nodos": [
                    {"id": "in", "operacion": {"op": "entrada", "nombre": "imagen", "tipo": "imagen"}, "entradas": []},
                    {"id": "prof", "operacion": {"op": "entrada", "nombre": "profundidad_derivada", "tipo": "profundidad"}, "entradas": []},
                    {"id": "ocl", "operacion": {"op": "desenfoque_profundidad",
                        "foco": num_rango(a, &["foco"], 0.5, 0.0, 1.0, c)?,
                        "rango": num_rango(a, &["rango"], 0.5, 0.05, 2.0, c)?,
                        "radio": num_rango(a, &["radio"], 4.0, 1.0, 32.0, c)? as u64},
                     "entradas": ["in", "prof"]}
                ], "salida": "ocl"})
            };
            // Encadenado tras el grafo principal, sin pisarlo:
            // vfx|proyecto|grafo:relight / grafo:occlude.
            let nombre = if c == "vx.relight" { "grafo:relight" } else { "grafo:occlude" };
            Ok(vec![cmd(
                "vfx",
                "proyecto",
                nombre,
                json!(grafo.to_string()),
            )?])
        }
        "cr.branch" => {
            let id = pide_id(a, &["id", "rama"], c)?;
            if sim.contains_key(&format!("cr|proyecto|rama:{id}")) {
                return err(format!("cr.branch: la rama «{id}» ya existe"));
            }
            // Base real de la rama (I-11): copia de los params al
            // ramificar, troceada en params cr|proyecto|rama:<id>:base:<i>
            // (cada trozo <=28000; la pieza grande no se duplica en
            // un solo param imposible). Sin base no hay delta ni
            // fusión honesta: solo registro, y eso ya no basta.
            let base: serde_json::Map<String, Value> = sim
                .iter()
                .filter(|(k, _)| !k.starts_with("cr|"))
                .map(|(k, v)| (k.clone(), crate::ecap::param_json(v)))
                .collect();
            let base_txt = Value::Object(base).to_string();
            let trozos: Vec<String> = {
                let mut out = Vec::new();
                let mut resto = base_txt.as_str();
                while !resto.is_empty() {
                    let corte = resto
                        .char_indices()
                        .take_while(|(i, _)| *i <= 28_000)
                        .last()
                        .map(|(i, ch)| i + ch.len_utf8())
                        .unwrap_or(resto.len())
                        .min(resto.len());
                    let corte = if corte == 0 { resto.len() } else { corte };
                    out.push(resto[..corte].to_string());
                    resto = &resto[corte..];
                }
                out
            };
            if trozos.len() > 64 {
                return abst(format!(
                    "cr.branch: base de {} caracteres supera 64 trozos journalables; reduce params o ramifica tras entregar",
                    base_txt.len()
                ));
            }
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for b in base_txt.bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
            let rama = json!({
                "desde": arg_str(a, &["desde", "from"]).unwrap_or("principal"),
                "nota": arg_str(a, &["nota", "note"]).unwrap_or(""),
                "estado": "abierta",
                "params_al_ramificar": sim.len(),
                "hash_al_ramificar": format!("{h:016x}"),
                "base_trozos": trozos.len(),
            });
            let mut cmds = vec![cmd(
                "cr",
                "proyecto",
                &format!("rama:{id}"),
                json!(rama.to_string()),
            )?];
            for (i, trozo) in trozos.iter().enumerate() {
                cmds.push(cmd(
                    "cr",
                    "proyecto",
                    &format!("rama:{id}:base:{i}"),
                    json!(trozo),
                )?);
            }
            Ok(cmds)
        }
        "cr.set" => {
            // Escribe un param en la rama: cr|rama:<id>|<clave con
            // | codificado como ~>. El delta contra la base lo
            // aplica cr.merge (conflicto nombrado, nunca pisado).
            // v=null journala tombstone de borrado en la rama.
            let id = pide_id(a, &["id", "rama"], c)?;
            if !sim.contains_key(&format!("cr|proyecto|rama:{id}")) {
                return abst(format!(
                    "cr.set: la rama «{id}» no existe; créala con cr.branch"
                ));
            }
            let clave = arg_str(a, &["clave", "key"]).unwrap_or("");
            let partes: Vec<&str> = clave.split('|').collect();
            if partes.len() != 3 || clave.contains('~') || clave.len() > 128 {
                return err("cr.set: clave dom|tgt|n (<=128, sin ~)");
            }
            if crate::ecap::dominio_param(partes[0]).is_none() {
                return err(format!("cr.set: dominio desconocido en clave «{clave}»"));
            }
            let Some(v) = arg(a, &["v", "value"]) else {
                return err("cr.set: falta v (null borra en la rama)");
            };
            let valor = if v.is_null() {
                json!("{\"__borrado\":true}")
            } else {
                v.clone()
            };
            Ok(vec![cmd(
                "cr",
                &format!("rama:{id}"),
                &clave.replace('|', "~"),
                valor,
            )?])
        }
        "cr.merge" => {
            // Fusión real del delta rama−base sobre principal:
            // claves que principal no tocó desde la base entran;
            // tocadas en ambos = conflicto tipado en el registro,
            // nunca se pisan.
            let id = pide_id(a, &["id", "rama"], c)?;
            let clave = format!("cr|proyecto|rama:{id}");
            let Some(txt) = texto_param(sim, &clave) else {
                return abst(format!(
                    "cr.merge: la rama «{id}» no existe; créala con cr.branch"
                ));
            };
            let mut rama: Value = serde_json::from_str(txt).unwrap_or_else(|_| json!({}));
            if rama["estado"] == "fusionada" {
                return abst(format!("cr.merge: «{id}» ya está fusionada"));
            }
            let base = base_rama(sim, &id, &rama);
            let mut cmds = Vec::new();
            let mut aplicadas: Vec<String> = Vec::new();
            let mut conflictos: Vec<String> = Vec::new();
            let prefijo = format!("cr|rama:{id}|");
            for (k, v) in sim.iter().filter(|(k, _)| k.starts_with(&prefijo)) {
                let clave_orig = k[prefijo.len()..].replace('~', "|");
                let mut partes = clave_orig.splitn(3, '|');
                let (Some(dom), Some(tgt), Some(nom)) =
                    (partes.next(), partes.next(), partes.next())
                else {
                    conflictos.push(format!("{clave_orig}: clave de rama inválida"));
                    continue;
                };
                let valor_rama = crate::ecap::param_json(v);
                let borrado = valor_rama == json!("{\"__borrado\":true}");
                let valor_base = base.get(&clave_orig).cloned();
                let valor_principal = sim.get(&clave_orig).map(crate::ecap::param_json);
                if valor_principal != valor_base {
                    conflictos.push(format!(
                        "{clave_orig}: principal cambió desde la base y la rama también; no se pisa"
                    ));
                    continue;
                }
                if borrado {
                    cmds.push(cmd(dom, tgt, nom, Value::Null)?);
                } else {
                    cmds.push(cmd(dom, tgt, nom, valor_rama)?);
                }
                aplicadas.push(clave_orig);
            }
            rama["estado"] = json!(if conflictos.is_empty() {
                "fusionada"
            } else {
                "fusion_parcial"
            });
            rama["fusionada_en"] = json!(arg_str(a, &["en", "into"]).unwrap_or("principal"));
            rama["aplicadas"] = json!(aplicadas);
            rama["conflictos"] = json!(conflictos);
            cmds.push(cmd(
                "cr",
                "proyecto",
                &format!("rama:{id}"),
                json!(rama.to_string()),
            )?);
            Ok(cmds)
        }
        "engine.select" => {
            let motor = arg_str(a, &["motor", "engine", "v"]).unwrap_or("auto");
            if !matches!(
                motor,
                "auto" | "nativo" | "ffmpeg" | "craft" | "cpu" | "gpu"
            ) {
                return err("engine.select: motor auto|nativo|ffmpeg|craft|cpu|gpu");
            }
            Ok(vec![cmd("engine", "proyecto", "select", json!(motor))?])
        }
        // Pieza imagen↔código↔web (la clase journal `imagen_web` del
        // nativo, por params en ambas superficies): registro
        // img|proyecto|pieza:<id> con código/SVG/rango/fps; con SVG
        // además web|proyecto|compilado:<id>+rango:<id>, así el
        // consumidor web ya existente la compone como capas motion
        // en preview/export sin motor nuevo. Sin código ni SVG no
        // hay pieza: abstiene nombrando el insumo.
        "img.pieza" => {
            let id = pide_id(a, &["id"], c)?;
            let codigo = arg_str(a, &["codigo", "code"]).filter(|t| !t.trim().is_empty());
            let svg = arg_str(a, &["svg", "fuente", "source"])
                .filter(|t| t.contains('<') && t.len() <= 30_000);
            if codigo.is_none() && svg.is_none() {
                return abst(
                    "img.pieza: falta el insumo codigo (documento imagen) o svg editable (<=30000 chars); sin uno de los dos no hay pieza que journalar",
                );
            }
            if codigo.is_some_and(|t| t.len() > 30_000) {
                return err("img.pieza: codigo > 30000 chars");
            }
            let inicio = num_rango(a, &["inicio", "start"], 0.0, 0.0, 432_000.0, c)? as u64;
            let fin = num_rango(a, &["fin", "end"], 240.0, 1.0, 432_000.0, c)? as u64;
            if fin <= inicio {
                return err("img.pieza: fin debe ser > inicio");
            }
            let fps_num = num_rango(a, &["fps_num"], 30.0, 1.0, 100_000.0, c)? as u64;
            let fps_den = num_rango(a, &["fps_den"], 1.0, 1.0, 100_000.0, c)? as u64;
            let capas = lista(a, &["capas", "partes"]);
            let pieza = json!({
                "inicio": inicio, "fin": fin,
                "fps_num": fps_num, "fps_den": fps_den,
                "codigo": codigo, "svg": svg,
                "capas": capas.iter().filter_map(|x| arg_str(x, &["id"])).collect::<Vec<_>>(),
                "compone_por": if svg.is_some() { "web compilado+rango (capas motion)" } else { "capas motion declaradas; codigo sin svg es registro, no pinta solo" },
            });
            let mut cmds = vec![cmd(
                "img",
                "proyecto",
                &format!("pieza:{id}"),
                json!(pieza.to_string()),
            )?];
            if let Some(svg) = svg {
                cmds.push(cmd(
                    "web",
                    "proyecto",
                    &format!("compilado:{id}"),
                    json!(svg),
                )?);
                cmds.push(cmd(
                    "web",
                    "proyecto",
                    &format!("rango:{id}"),
                    json!(json!({"inicio": inicio, "fin": fin}).to_string()),
                )?);
            }
            cmds.extend(cmds_capas(&capas, c)?);
            Ok(cmds)
        }
        // Escena de composición espacial: capas motion y/u objetos
        // 3D declarados en un gesto, con registro
        // comp|proyecto|escena:<id> y grupo motion si hay capas.
        // (En 9d4fe3d no existe clase journal `comp_espacial`: esta
        // es su puerta ECAP sobre params que el consumidor ya
        // compone; la clase nativa, si llega, clasifica aparte.)
        "comp.escena" => {
            let id = pide_id(a, &["id", "escena"], c)?;
            let capas = lista(a, &["capas", "layers"]);
            let objetos = lista(a, &["objetos", "objects"]);
            if capas.is_empty() && objetos.is_empty() {
                return abst(
                    "comp.escena: falta el insumo capas [{id,tipo,color,x,y,ancho,alto}] u objetos [{id,primitiva,pos,escala,rotacion}]; una escena vacía no se journala",
                );
            }
            if objetos.len() > 64 {
                return err("comp.escena: objetos > 64");
            }
            let opacidad = num_rango(a, &["opacidad"], 1.0, 0.0, 1.0, c)?;
            let ids_capas: Vec<String> = capas
                .iter()
                .filter_map(|x| arg_str(x, &["id"]).map(str::to_string))
                .collect();
            let mut ids_objetos = Vec::new();
            let mut cmds = Vec::new();
            for objeto in &objetos {
                let oid = pide_id(objeto, &["id"], c)?;
                if let Some(primitiva) = arg_str(objeto, &["primitiva", "primitive"]) {
                    if !matches!(
                        primitiva,
                        "cubo" | "esfera" | "cilindro" | "cono" | "toro" | "plano"
                    ) {
                        return err(format!(
                            "comp.escena: primitiva «{primitiva}» de {oid} no es cubo|esfera|cilindro|cono|toro|plano"
                        ));
                    }
                }
                let mut alguna = false;
                for campo in [
                    "primitiva",
                    "material",
                    "color",
                    "pos",
                    "escala",
                    "rotacion",
                    "opacidad",
                    "profundidad",
                    "inicio",
                    "fin",
                ] {
                    if let Some(v) = objeto.get(campo) {
                        cmds.push(cmd("3d", &format!("obj:{oid}"), campo, v.clone())?);
                        alguna = true;
                    }
                }
                if !alguna {
                    return err(format!(
                        "comp.escena: objeto {oid} sin campos (primitiva/pos/escala/rotacion/opacidad/profundidad)"
                    ));
                }
                ids_objetos.push(oid);
            }
            cmds.extend(cmds_capas(&capas, c)?);
            if !ids_capas.is_empty() {
                cmds.push(cmd(
                    "motion",
                    "proyecto",
                    &format!("grupo:{id}"),
                    json!(json!({"capas": ids_capas, "opacidad": opacidad}).to_string()),
                )?);
                for capa in &ids_capas {
                    cmds.push(cmd("motion", &format!("layer:{capa}"), "grupo", json!(id))?);
                }
            }
            cmds.push(cmd(
                "comp",
                "proyecto",
                &format!("escena:{id}"),
                json!(
                    json!({"capas": ids_capas, "objetos": ids_objetos, "opacidad": opacidad})
                        .to_string()
                ),
            )?);
            Ok(cmds)
        }
        // Dirección de luz de la escena: registro
        // comp|proyecto|direccion:<id> + grafo VFX de reluz (el
        // mismo que vx.relight compone). Exige la escena previa:
        // dirigir lo que no existe abstiene nombrando comp.escena.
        "comp.direccion" => {
            let id = pide_id(a, &["id", "escena"], c)?;
            if !sim.contains_key(&format!("comp|proyecto|escena:{id}")) {
                return abst(format!(
                    "comp.direccion: la escena «{id}» no existe; créala primero con comp.escena"
                ));
            }
            let dir = lista(a, &["direccion", "direction"]);
            let direccion: Vec<f64> = (0..3)
                .map(|i| {
                    dir.get(i)
                        .and_then(|v| v.as_f64())
                        .unwrap_or([0.5, 0.5, 1.0][i])
                })
                .collect();
            if direccion
                .iter()
                .any(|v| !v.is_finite() || !(-1.0..=1.0).contains(v))
                || direccion.iter().all(|v| *v == 0.0)
            {
                return err("comp.direccion: direccion [x,y,z] en -1..=1 y no nula");
            }
            let intensidad = num_rango(a, &["intensidad"], 0.8, 0.0, 4.0, c)?;
            let ambiente = num_rango(a, &["ambiente"], 0.35, 0.0, 2.0, c)?;
            let grafo = json!({"nodos": [
                {"id": "in", "operacion": {"op": "entrada", "nombre": "imagen", "tipo": "imagen"}, "entradas": []},
                {"id": "nrm", "operacion": {"op": "entrada", "nombre": "normal_derivada", "tipo": "normal"}, "entradas": []},
                {"id": "luz", "operacion": {"op": "reluz", "direccion": direccion.clone(),
                    "intensidad": intensidad, "ambiente": ambiente},
                 "entradas": ["in", "nrm"]}
            ], "salida": "luz"});
            Ok(vec![
                cmd(
                    "comp",
                    "proyecto",
                    &format!("direccion:{id}"),
                    json!(
                        json!({"direccion": direccion, "intensidad": intensidad, "ambiente": ambiente})
                            .to_string()
                    ),
                )?,
                cmd("vfx", "proyecto", "grafo", json!(grafo.to_string()))?,
            ])
        }
        // Rama de composición: foto de identidad del estado al
        // ramificar (como cr.branch, en el dominio comp). Con
        // `desde` = escena existente; sin ella, desde principal.
        "comp.rama" => {
            let id = pide_id(a, &["id", "rama"], c)?;
            if sim.contains_key(&format!("comp|proyecto|rama:{id}")) {
                return err(format!("comp.rama: la rama «{id}» ya existe"));
            }
            let desde = arg_str(a, &["desde", "from", "escena"]).unwrap_or("principal");
            if desde != "principal" && !sim.contains_key(&format!("comp|proyecto|escena:{desde}")) {
                return abst(format!(
                    "comp.rama: la escena «{desde}» no existe; créala con comp.escena o ramifica desde principal"
                ));
            }
            let rama = json!({
                "desde": desde,
                "nota": arg_str(a, &["nota", "note"]).unwrap_or(""),
                "estado": "abierta",
                "params_al_ramificar": sim.len(),
                "hash_al_ramificar": hash_estado(sim),
            });
            Ok(vec![cmd(
                "comp",
                "proyecto",
                &format!("rama:{id}"),
                json!(rama.to_string()),
            )?])
        }
        "macro.define" => {
            let id = pide_id(a, &["id", "macro"], c)?;
            let ops = lista(a, &["ops", "pasos"]);
            if ops.is_empty() || ops.len() > 32 {
                return err("macro.define: ops [{c,a},...] 1..=32");
            }
            for op in &ops {
                let codigo = arg_str(op, &["c"]).unwrap_or("");
                if codigo == "macro.run" || codigo == "macro.define" {
                    return err("macro.define: sin macros anidadas (expansión acotada)");
                }
                if !crate::ecap::es_mutacion_ecap(codigo) {
                    return err(format!(
                        "macro.define: «{codigo}» no es mutación ECAP/ESL journalable en 1 revisión"
                    ));
                }
            }
            let texto = Value::Array(ops).to_string();
            if texto.len() > 30_000 {
                return err("macro.define: definición > 30000 chars");
            }
            Ok(vec![cmd(
                "plan",
                &format!("macro:{id}"),
                "ops",
                json!(texto),
            )?])
        }
        "macro.run" => {
            let id = pide_id(a, &["id", "macro"], c)?;
            let clave = format!("plan|macro:{id}|ops");
            let Some(txt) = texto_param(sim, &clave) else {
                return abst(format!(
                    "macro.run: macro «{id}» no definida; primero macro.define"
                ));
            };
            let ops: Vec<Value> = serde_json::from_str(txt)
                .map_err(|e| (false, format!("macro.run: definición corrupta: {e}")))?;
            // Expansión contra una simulación que avanza paso a paso:
            // cada paso ve los params del anterior, todo en 1 revisión.
            let mut sim2 = sim.clone();
            let mut cmds = Vec::new();
            for op in &ops {
                let codigo = arg_str(op, &["c"]).unwrap_or("");
                let args = op.get("a").cloned().unwrap_or_else(|| json!({}));
                let paso = crate::ecap::mutation_cmds(codigo, &args, &sim2)?;
                for comando in &paso {
                    crate::ecap::aplicar_param(&mut sim2, comando).map_err(|e| (false, e))?;
                }
                cmds.extend(paso);
                if cmds.len() > 64 {
                    return err("macro.run: expansión > 64 comandos (tope de lote)");
                }
            }
            Ok(cmds)
        }
        otro => err(format!("código fase4 no mutable o desconocido: {otro}")),
    }
}

/// Lecturas fase 4 sobre params.
pub fn read(c: &str, a: &Value, params: &Params) -> Option<Result<Value, String>> {
    match c {
        "cr.compare" => {
            // Diff real: cambios de cada rama contra su base y
            // claves que difieren entre ambas ramas.
            let rama = |id: &str| -> Value {
                texto_param(params, &format!("cr|proyecto|rama:{id}"))
                    .and_then(|t| serde_json::from_str(t).ok())
                    .unwrap_or(Value::Null)
            };
            let (ia, ib) = (
                arg_str(a, &["a"]).unwrap_or(""),
                arg_str(a, &["b"]).unwrap_or(""),
            );
            let (ra, rb) = (rama(ia), rama(ib));
            if ra.is_null() || rb.is_null() {
                return Some(Ok(json!({
                    "abs": [format!("cr.compare: rama ausente (a={ia} existe={}, b={ib} existe={})",
                        !ra.is_null(), !rb.is_null())]
                })));
            }
            let cambios_a = cambios_rama(params, ia);
            let cambios_b = cambios_rama(params, ib);
            let mapa_a: std::collections::BTreeMap<&str, &Value> =
                cambios_a.iter().map(|(k, v)| (k.as_str(), v)).collect();
            let mapa_b: std::collections::BTreeMap<&str, &Value> =
                cambios_b.iter().map(|(k, v)| (k.as_str(), v)).collect();
            let difieren: Vec<&str> = mapa_a
                .keys()
                .chain(mapa_b.keys())
                .copied()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .filter(|k| mapa_a.get(k) != mapa_b.get(k))
                .collect();
            Some(Ok(json!({
                "a": [ia, ra], "b": [ib, rb],
                "mismo_origen": ra["hash_al_ramificar"] == rb["hash_al_ramificar"],
                "cambios_a": cambios_a.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
                "cambios_b": cambios_b.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
                "difieren": difieren,
                "params_actuales": params.len(),
            })))
        }
        "macro.list" => {
            let mut macros = Vec::new();
            for (clave, valor) in params {
                if let Some(id) = clave
                    .strip_prefix("plan|macro:")
                    .and_then(|r| r.strip_suffix("|ops"))
                {
                    if let ParamValue::Text { v } = valor {
                        let n_ops = serde_json::from_str::<Vec<Value>>(v)
                            .map(|o| o.len())
                            .unwrap_or(0);
                        // Tokens: invocar la macro cuesta ~id+envoltorio;
                        // expandirla a mano costaría la definición entera.
                        macros.push(json!({
                            "id": id, "ops": n_ops,
                            "tk_invocar_est": (id.len() + 24).div_ceil(4),
                            "tk_expandido_est": v.len().div_ceil(4),
                        }));
                    }
                }
            }
            Some(Ok(json!({"macros": macros,
                "nota": "tk estimados bytes/4 declarados; macro.run journala todo en 1 revision"})))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ecap::aplicar_param;

    fn aplicar(params: &mut Params, c: &str, a: Value) -> Vec<Command> {
        let cmds = mutation_cmds(c, &a, params).unwrap();
        for comando in &cmds {
            aplicar_param(params, comando).unwrap();
        }
        cmds
    }

    #[test]
    fn familias_journalan_params_consumibles() {
        let mut p = Params::new();
        aplicar(
            &mut p,
            "img.trace",
            json!({"id": "logo", "capas": [
            {"id": "logo1", "tipo": "rect", "color": [1.0, 0.0, 0.0], "x": 0.1, "y": 0.2,
             "ancho": 0.3, "alto": 0.2, "opacidad": 0.9}]}),
        );
        assert!(p.contains_key("motion|layer:logo1|x"));
        aplicar(
            &mut p,
            "img.parts",
            json!({"id": "cara", "partes": [
            {"id": "ojo", "tipo": "elipse", "x": -0.1, "y": 0.1, "ancho": 0.05, "alto": 0.03}]}),
        );
        aplicar(
            &mut p,
            "web.compile",
            json!({"id": "intro",
            "fuente": "<svg width=\"640\" height=\"360\"><rect x=\"10\" y=\"10\" width=\"100\" height=\"50\" fill=\"#ff0000\"/></svg>"}),
        );
        aplicar(
            &mut p,
            "web.sync",
            json!({"id": "intro", "fps_num": 24, "fps_den": 1}),
        );
        aplicar(
            &mut p,
            "web.export",
            json!({"id": "intro", "formato": "capas"}),
        );
        assert!(
            mutation_cmds("web.export", &json!({"id": "nope"}), &p)
                .unwrap_err()
                .0,
            "exportar sin compilar abstiene nombrado"
        );
        aplicar(
            &mut p,
            "gx.group",
            json!({"id": "g1", "capas": ["logo1", "ojo"], "opacidad": 0.5}),
        );
        aplicar(
            &mut p,
            "mo.bind",
            json!({"layer": "ojo", "prop": "opacidad", "de": "logo1"}),
        );
        assert_eq!(
            texto_param(&p, "motion|layer:ojo|bind:opacidad"),
            Some("layer:logo1.opacidad")
        );
        aplicar(&mut p, "gx.swap", json!({"a": "logo1", "b": "ojo"}));
        assert!(p.contains_key("3d|obj:pieza|profundidad") == false);
        aplicar(
            &mut p,
            "d3.depth",
            json!({"obj": "pieza", "profundidad": -2.5}),
        );
        aplicar(
            &mut p,
            "d3.extrude",
            json!({"obj": "pieza", "cara": 0, "distancia": 0.4}),
        );
        aplicar(
            &mut p,
            "d3.extrude",
            json!({"obj": "pieza", "cara": 1, "distancia": 0.2}),
        );
        let pila = texto_param(&p, "3d|obj:pieza|modificadores").unwrap();
        assert_eq!(
            pila.matches("extruir_cara").count(),
            2,
            "la pila crece sin pisarse"
        );
        aplicar(
            &mut p,
            "d3.material",
            json!({"obj": "pieza", "material": "metal", "roughness": 0.3}),
        );
        aplicar(
            &mut p,
            "vx.relight",
            json!({"direccion": [0.5, 0.5, 1.0], "intensidad": 1.2}),
        );
        assert!(
            texto_param(&p, "vfx|proyecto|grafo:relight")
                .unwrap()
                .contains("normal_derivada")
        );
        aplicar(&mut p, "vx.occlude", json!({"foco": 0.4, "radio": 6}));
        assert!(
            texto_param(&p, "vfx|proyecto|grafo:occlude")
                .unwrap()
                .contains("profundidad_derivada")
        );
        // comp.*: escena + dirección + rama journaladas; sin
        // escena previa la dirección abstiene nombrada.
        assert!(
            mutation_cmds(
                "comp.direccion",
                &json!({"id": "hero", "objetivo": "producto"}),
                &p
            )
            .unwrap_err()
            .0
        );
        aplicar(
            &mut p,
            "comp.escena",
            json!({"id": "hero", "composicion": {"nombre": "hero", "inicio": 0, "fin": 60}}),
        );
        assert!(p.contains_key("comp|proyecto|escena:hero"));
        aplicar(
            &mut p,
            "comp.direccion",
            json!({"id": "hero", "objetivo": "producto flotando", "mood": "producto",
                   "energia": 0.6, "profundidad": 0.8}),
        );
        assert!(texto_param(&p, "comp|proyecto|intent:hero")
            .unwrap()
            .contains("producto flotando"));
        aplicar(
            &mut p,
            "comp.rama",
            json!({"id": "hero", "rama": "v1", "ops": ["opacidad=0.9"]}),
        );
        assert!(p.contains_key("comp|proyecto|rama:hero"));
        aplicar(&mut p, "engine.select", json!({"motor": "gpu"}));
        assert!(mutation_cmds("engine.select", &json!({"motor": "magia"}), &p).is_err());
    }

    #[test]
    fn catalogo_unico_img_pieza_comp_ir_y_ref_pieza() {
        // I-01: una sola puerta para puente/nativo/macro.
        for c in ["img.pieza", "comp.escena", "comp.direccion", "comp.rama", "ir.sistema", "cr.set"] {
            assert!(crate::ecap::es_mutacion_ecap(c), "{c} en el catálogo único");
        }
        let mut p = Params::new();
        aplicar(&mut p, "img.pieza", json!({"id": "logo", "pieza": "documento_imagen v1 2 2"}));
        assert!(p.contains_key("img|proyecto|pieza:logo"));
        let digest = "a".repeat(64);
        aplicar(&mut p, "comp.escena", json!({"id": "hero", "ref_pieza": "hero", "digest": digest}));
        assert!(texto_param(&p, "comp|proyecto|escena:hero").unwrap().contains("ref_pieza"));
        aplicar(&mut p, "comp.direccion", json!({"id": "hero", "intencion": "producto centro"}));
        aplicar(&mut p, "comp.rama", json!({"id": "alt", "escena": "hero"}));
        aplicar(&mut p, "ir.sistema", json!({"v": {"grafos": []}}));
        assert_eq!(texto_param(&p, "ir|proyecto|sistema"), Some("{\"grafos\":[]}"));
        aplicar(&mut p, "ir.sistema", json!({"v": null}));
        assert!(!p.contains_key("ir|proyecto|sistema"), "null borra");
        // I-02: inline >32768 rechaza nombrando ref_pieza; ref sin
        // digest válido también.
        let grande = "x".repeat(40_000);
        let e = mutation_cmds("comp.escena", &json!({"id": "g", "escena": grande}), &p).unwrap_err();
        assert!(e.1.contains("ref_pieza"), "{}", e.1);
        assert!(mutation_cmds("img.pieza", &json!({"id": "g", "ref_pieza": "g", "digest": "zz"}), &p).is_err());
        // Macro puede contener las ops nuevas (misma puerta).
        aplicar(&mut p, "macro.define", json!({"id": "m1", "ops": [
            {"c": "img.pieza", "a": {"id": "x", "pieza": "documento_imagen v1 1 1"}},
            {"c": "ir.sistema", "a": {"v": null}},
        ]}));
        // Contrato MCP: toda op fase4 aplica está en el catálogo.
        for op in crate::mcp_contract::OPS {
            if op.puente == "aplica" && (op.code.starts_with("img.") || op.code.starts_with("comp.") || op.code == "ir.sistema") {
                assert!(crate::ecap::es_mutacion_ecap(op.code), "{} en contrato sin puerta", op.code);
            }
        }
    }

    #[test]
    fn cr_delta_merge_aplica_y_nombra_conflicto() {
        let mut p = Params::new();
        aplicar(&mut p, "engine.select", json!({"motor": "cpu"}));
        aplicar(&mut p, "cr.branch", json!({"id": "alt"}));
        aplicar(&mut p, "cr.set", json!({"id": "alt", "clave": "engine|proyecto|select", "v": "gpu"}));
        aplicar(&mut p, "cr.set", json!({"id": "alt", "clave": "motion|layer:t1|opacidad", "v": 0.5}));
        // Principal toca engine tras ramificar: conflicto; motion entra.
        aplicar(&mut p, "engine.select", json!({"motor": "nativo"}));
        let cmp = read("cr.compare", &json!({"a": "alt", "b": "alt"}), &p).unwrap().unwrap();
        assert_eq!(cmp["cambios_a"].as_array().unwrap().len(), 2, "diff real: {cmp}");
        aplicar(&mut p, "cr.merge", json!({"id": "alt"}));
        assert_eq!(texto_param(&p, "engine|proyecto|select"), Some("nativo"), "conflicto no pisa");
        assert!(p.contains_key("motion|layer:t1|opacidad"), "delta limpio aplicado");
        let rama: Value = serde_json::from_str(texto_param(&p, "cr|proyecto|rama:alt").unwrap()).unwrap();
        assert_eq!(rama["estado"], json!("fusion_parcial"));
        assert_eq!(rama["conflictos"].as_array().unwrap().len(), 1);
        assert_eq!(rama["aplicadas"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn ramas_y_macro_en_una_revision() {
        let mut p = Params::new();
        aplicar(
            &mut p,
            "cr.branch",
            json!({"id": "calida", "nota": "grade cálido"}),
        );
        aplicar(&mut p, "cr.branch", json!({"id": "fria"}));
        let cmp = read("cr.compare", &json!({"a": "calida", "b": "fria"}), &p)
            .unwrap()
            .unwrap();
        assert_eq!(
            cmp["mismo_origen"],
            json!(true),
            "la base excluye registros cr: mismo origen de params"
        );
        aplicar(&mut p, "cr.merge", json!({"id": "calida"}));
        assert!(
            mutation_cmds("cr.merge", &json!({"id": "calida"}), &p)
                .unwrap_err()
                .0
        );
        aplicar(
            &mut p,
            "macro.define",
            json!({"id": "apertura", "ops": [
                {"c": "engine.select", "a": {"motor": "nativo"}},
                {"c": "gx.group", "a": {"id": "titulos", "capas": ["t1"], "opacidad": 0.8}},
            ]}),
        );
        let lista = read("macro.list", &json!({}), &p).unwrap().unwrap();
        assert_eq!(lista["macros"][0]["ops"], json!(2));
        assert!(
            lista["macros"][0]["tk_invocar_est"].as_u64().unwrap()
                < lista["macros"][0]["tk_expandido_est"].as_u64().unwrap()
        );
        let cmds = aplicar(&mut p, "macro.run", json!({"id": "apertura"}));
        assert!(cmds.len() >= 2);
        assert_eq!(texto_param(&p, "engine|proyecto|select"), Some("nativo"));
        assert!(
            mutation_cmds(
                "macro.define",
                &json!({"id": "x", "ops": [{"c": "macro.run", "a": {"id": "apertura"}}]}),
                &p
            )
            .is_err(),
            "sin macros anidadas"
        );
    }

    #[test]
    fn pieza_y_comp_journalan_y_macro_las_admite() {
        let mut p = Params::new();
        // Sin insumo: abstenciones nombradas, nada journalado.
        for (c, a) in [
            ("img.pieza", json!({"id": "p1"})),
            ("comp.escena", json!({"id": "e1"})),
            ("comp.direccion", json!({"id": "e1"})),
            ("comp.rama", json!({"id": "r1", "desde": "e1"})),
        ] {
            let (abstiene, motivo) = mutation_cmds(c, &a, &p).unwrap_err();
            assert!(abstiene, "{c} debió abstenerse: {motivo}");
        }
        assert!(p.is_empty());
        // Pieza con SVG: registro img + web compilado/rango que el
        // consumidor ya compone + capa motion declarada.
        aplicar(
            &mut p,
            "img.pieza",
            json!({"id": "p1", "svg": "<svg width=\"320\" height=\"180\"></svg>",
                   "inicio": 10, "fin": 100, "fps_num": 30000, "fps_den": 1001,
                   "capas": [{"id": "fondo", "tipo": "rect", "x": 0.5, "y": 0.5}]}),
        );
        assert!(p.contains_key("img|proyecto|pieza:p1"));
        assert!(p.contains_key("web|proyecto|compilado:p1"));
        assert!(p.contains_key("web|proyecto|rango:p1"));
        assert!(p.contains_key("motion|layer:fondo|x"));
        // Escena espacial: capa + objeto 3D + grupo + registro comp.
        aplicar(
            &mut p,
            "comp.escena",
            json!({"id": "e1", "opacidad": 0.9,
                   "capas": [{"id": "titulo", "tipo": "texto", "texto": "Hola", "x": 0.5, "y": 0.2}],
                   "objetos": [{"id": "caja", "primitiva": "cubo", "profundidad": 1.5}]}),
        );
        assert!(p.contains_key("comp|proyecto|escena:e1"));
        assert!(p.contains_key("motion|proyecto|grupo:e1"));
        assert!(p.contains_key("3d|obj:caja|primitiva"));
        assert!(p.contains_key("3d|obj:caja|profundidad"));
        assert!(mutation_cmds(
            "comp.escena",
            &json!({"id": "e2", "objetos": [{"id": "x", "primitiva": "dragon"}]}),
            &p
        )
        .is_err());
        // Dirección y rama sobre la escena existente.
        aplicar(
            &mut p,
            "comp.direccion",
            json!({"id": "e1", "direccion": [0.5, 0.5, 1.0], "intensidad": 1.1}),
        );
        assert!(p.contains_key("comp|proyecto|direccion:e1"));
        assert!(texto_param(&p, "vfx|proyecto|grafo")
            .unwrap()
            .contains("reluz"));
        aplicar(&mut p, "comp.rama", json!({"id": "r1", "desde": "e1"}));
        assert!(p.contains_key("comp|proyecto|rama:r1"));
        assert!(mutation_cmds("comp.rama", &json!({"id": "r1"}), &p).is_err());
        // macro.define las admite (journalables en 1 revisión) y
        // macro.run las expande viendo la escena del paso anterior.
        aplicar(
            &mut p,
            "macro.define",
            json!({"id": "monta", "ops": [
                {"c": "comp.escena", "a": {"id": "e9", "capas": [{"id": "c9", "x": 0.1}]}},
                {"c": "comp.direccion", "a": {"id": "e9"}},
                {"c": "comp.rama", "a": {"id": "r9", "desde": "e9"}},
                {"c": "img.pieza", "a": {"id": "p9", "codigo": "documento"}},
            ]}),
        );
        aplicar(&mut p, "macro.run", json!({"id": "monta"}));
        for clave in [
            "comp|proyecto|escena:e9",
            "comp|proyecto|direccion:e9",
            "comp|proyecto|rama:r9",
            "img|proyecto|pieza:p9",
        ] {
            assert!(p.contains_key(clave), "macro.run no journaló {clave}");
        }
    }
}
