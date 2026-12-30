//! OTIO completo (video + audio + huecos + marcadores + transiciones),
//! a diferencia del OTIO anterior de solo picture-cuts. Tiempo exacto:
//! RationalTime con rate = 48000 (rejilla de ticks de EdiT), declarado en
//! metadata; cualquier rate ajeno se acepta solo si cae en la rejilla exacta.
use crate::modelo::{Clip, Fuente, Marcador, Pista, Proyecto, TICKS_POR_SEGUNDO, Transicion};
use crate::{Error, Resultado};
use serde_json::{Value, json};

pub const MAX_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_CLIPS: usize = 2_000_000;
const MAX_PROFUNDIDAD: usize = 32;

fn rt(ticks: i64) -> Value {
    json!({"OTIO_SCHEMA":"RationalTime.1","value":ticks,"rate":TICKS_POR_SEGUNDO})
}
fn rango(inicio: i64, duracion: i64) -> Value {
    json!({"OTIO_SCHEMA":"TimeRange.1","start_time":rt(inicio),"duration":rt(duracion)})
}

pub fn exportar(p: &Proyecto) -> Value {
    let mut pistas = vec![];
    for pista in &p.pistas {
        let mut hijos: Vec<Value> = vec![];
        let mut cursor: i64 = 0;
        let mut transiciones: Vec<&Transicion> = p
            .transiciones
            .iter()
            .filter(|t| t.pista == pista.id)
            .collect();
        transiciones.sort_by_key(|t| t.tick);
        let mut ti = 0usize;
        for clip in p.clips.iter().filter(|c| c.pista == pista.id) {
            if clip.inicio > cursor {
                hijos.push(json!({
                    "OTIO_SCHEMA":"Gap.1","name":"",
                    "source_range":rango(0, clip.inicio - cursor),
                    "effects":[],"markers":[],"metadata":{}
                }));
            }
            while ti < transiciones.len() && transiciones[ti].tick <= clip.inicio {
                let t = transiciones[ti];
                hijos.push(json!({
                    "OTIO_SCHEMA":"Transition.1","name":t.tipo,
                    "transition_type":t.tipo,
                    "in_offset":rt(t.duracion / 2),
                    "out_offset":rt(t.duracion - t.duracion / 2),
                    "metadata":{"edit":{"tick":t.tick,"duracion":t.duracion}}
                }));
                ti += 1;
            }
            hijos.push(json!({
                "OTIO_SCHEMA":"Clip.2","name":clip.nombre,"enabled":true,
                "source_range":rango(clip.fuente_inicio, clip.duracion),
                "effects":[],"markers":[],
                "metadata":{"edit":{
                    "id":clip.id,"sha256":clip.fuente.hash,"codec":clip.fuente.codec,
                    "fps_num":clip.fuente.fps_num,"fps_den":clip.fuente.fps_den,
                    "ancho":clip.fuente.ancho,"alto":clip.fuente.alto,
                    "audio":clip.fuente.audio
                }},
                "active_media_reference_key":"DEFAULT_MEDIA",
                "media_references":{"DEFAULT_MEDIA":{
                    "OTIO_SCHEMA":"ExternalReference.1","name":"","metadata":{},
                    "target_url":format!("edit://sha256/{}", clip.fuente.hash),
                    "available_range":null
                }}
            }));
            cursor = clip.fin();
        }
        while ti < transiciones.len() {
            let t = transiciones[ti];
            hijos.push(json!({
                "OTIO_SCHEMA":"Transition.1","name":t.tipo,
                "transition_type":t.tipo,
                "in_offset":rt(t.duracion / 2),
                "out_offset":rt(t.duracion - t.duracion / 2),
                "metadata":{"edit":{"tick":t.tick,"duracion":t.duracion}}
            }));
            ti += 1;
        }
        pistas.push(json!({
            "OTIO_SCHEMA":"Track.1","name":pista.nombre,
            "kind": if pista.audio {"Audio"} else {"Video"},
            "children":hijos,"source_range":null,
            "metadata":{"edit":{"id":pista.id}},
            "effects":[],"markers":[]
        }));
    }
    let marcadores: Vec<Value> = p
        .marcadores
        .iter()
        .map(|m| {
            json!({
                "OTIO_SCHEMA":"Marker.2","name":m.nombre,"color":"GREEN",
                "marked_range":rango(m.tick, 0),"metadata":{}
            })
        })
        .collect();
    json!({
        "OTIO_SCHEMA":"Timeline.1","name":p.nombre,"global_start_time":null,
        "metadata":{"edit":{
            "scope":"completo: video+audio+huecos+marcadores+transiciones",
            "timebase_ticks":TICKS_POR_SEGUNDO
        }},
        "tracks":{
            "OTIO_SCHEMA":"Stack.1","name":"tracks","source_range":null,
            "children":pistas,"effects":[],"markers":marcadores,"metadata":{}
        }
    })
}

fn ticks_de(valor: &Value) -> Resultado<i64> {
    if valor["OTIO_SCHEMA"] != "RationalTime.1" {
        return Err(Error("RationalTime.1 esperado".into()));
    }
    let rate = valor["rate"]
        .as_f64()
        .ok_or_else(|| Error("rate ausente".into()))?;
    let v = valor["value"]
        .as_f64()
        .ok_or_else(|| Error("value ausente".into()))?;
    if !(rate > 0.0) || !v.is_finite() {
        return Err(Error("tiempo OTIO no finito".into()));
    }
    let ticks = v * TICKS_POR_SEGUNDO as f64 / rate;
    if !(0.0..=8.0 * 3600.0 * TICKS_POR_SEGUNDO as f64 * 4.0).contains(&ticks)
        || (ticks - ticks.round()).abs() > 1e-6
    {
        return Err(Error("tiempo OTIO fuera de la rejilla exacta".into()));
    }
    Ok(ticks.round() as i64)
}

fn rango_de(valor: &Value) -> Resultado<(i64, i64)> {
    if valor["OTIO_SCHEMA"] != "TimeRange.1" {
        return Err(Error("TimeRange.1 esperado".into()));
    }
    Ok((
        ticks_de(&valor["start_time"])?,
        ticks_de(&valor["duration"])?,
    ))
}

fn profundidad(valor: &Value, nivel: usize) -> Resultado<()> {
    if nivel > MAX_PROFUNDIDAD {
        return Err(Error("OTIO demasiado profundo".into()));
    }
    match valor {
        Value::Array(items) => {
            for item in items {
                profundidad(item, nivel + 1)?;
            }
        }
        Value::Object(mapa) => {
            for item in mapa.values() {
                profundidad(item, nivel + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn importar(raiz: &Value) -> Resultado<Proyecto> {
    profundidad(raiz, 0)?;
    if raiz["OTIO_SCHEMA"] != "Timeline.1" {
        return Err(Error("Timeline.1 esperado".into()));
    }
    let nombre = raiz["name"].as_str().unwrap_or("sin-nombre").to_string();
    let stack = &raiz["tracks"];
    if stack["OTIO_SCHEMA"] != "Stack.1" {
        return Err(Error("Stack.1 esperado".into()));
    }
    let mut proyecto = Proyecto::nuevo(&nombre);
    if let Some(marcadores) = stack["markers"].as_array() {
        for m in marcadores {
            let (tick, _) = rango_de(&m["marked_range"])?;
            proyecto.marcadores.push(Marcador {
                tick,
                nombre: m["name"].as_str().unwrap_or("").to_string(),
            });
        }
    }
    let pistas = stack["children"]
        .as_array()
        .ok_or_else(|| Error("pistas ausentes".into()))?;
    if pistas.len() > 512 {
        return Err(Error("demasiadas pistas".into()));
    }
    let mut total_clips = 0usize;
    for (indice_pista, pista_valor) in pistas.iter().enumerate() {
        if pista_valor["OTIO_SCHEMA"] != "Track.1" {
            return Err(Error("Track.1 esperado".into()));
        }
        let audio = pista_valor["kind"] == "Audio";
        let pista_id = pista_valor["metadata"]["edit"]["id"]
            .as_u64()
            .map(|v| v as u16)
            .unwrap_or(indice_pista as u16);
        proyecto.agregar_pista(Pista {
            id: pista_id,
            nombre: pista_valor["name"].as_str().unwrap_or("").to_string(),
            audio,
        });
        let hijos = pista_valor["children"]
            .as_array()
            .ok_or_else(|| Error("children ausentes".into()))?;
        let mut cursor: i64 = 0;
        for hijo in hijos {
            match hijo["OTIO_SCHEMA"].as_str() {
                Some("Gap.1") => {
                    let (_, duracion) = rango_de(&hijo["source_range"])?;
                    cursor += duracion;
                }
                Some("Transition.1") => {
                    let edit = &hijo["metadata"]["edit"];
                    let tick = edit["tick"].as_i64().unwrap_or(cursor);
                    let duracion = edit["duracion"].as_i64().unwrap_or(0);
                    proyecto.transiciones.push(Transicion {
                        pista: pista_id,
                        tick,
                        duracion,
                        tipo: hijo["transition_type"]
                            .as_str()
                            .unwrap_or("CrossDissolve")
                            .to_string(),
                    });
                }
                Some("Clip.2") | Some("Clip.1") => {
                    total_clips += 1;
                    if total_clips > MAX_CLIPS {
                        return Err(Error("demasiados clips".into()));
                    }
                    let (fuente_inicio, duracion) = rango_de(&hijo["source_range"])?;
                    let edit = &hijo["metadata"]["edit"];
                    let id = edit["id"].as_u64().unwrap_or(total_clips as u64);
                    if duracion <= 0 || fuente_inicio < 0 {
                        return Err(Error("clip OTIO fuera de rango".into()));
                    }
                    proyecto.clips.push(Clip {
                        id,
                        pista: pista_id,
                        inicio: cursor,
                        duracion,
                        fuente_inicio,
                        fuente: Fuente {
                            hash: edit["sha256"].as_str().unwrap_or("").to_string(),
                            codec: edit["codec"].as_str().unwrap_or("").to_string(),
                            fps_num: edit["fps_num"].as_u64().unwrap_or(25) as u32,
                            fps_den: edit["fps_den"].as_u64().unwrap_or(1) as u32,
                            ancho: edit["ancho"].as_u64().unwrap_or(0) as u32,
                            alto: edit["alto"].as_u64().unwrap_or(0) as u32,
                            audio: edit["audio"].as_bool().unwrap_or(audio),
                        },
                        nombre: hijo["name"].as_str().unwrap_or("").to_string(),
                    });
                    cursor += duracion;
                }
                otro => {
                    return Err(Error(format!(
                        "elemento OTIO no admitido: {}",
                        otro.unwrap_or("<sin schema>")
                    )));
                }
            }
        }
    }
    proyecto.reordenar();
    proyecto.reconstruir_ids();
    proyecto.validar()?;
    Ok(proyecto)
}

pub fn importar_bytes(bytes: &[u8]) -> Resultado<Proyecto> {
    if bytes.len() > MAX_BYTES {
        return Err(Error(format!("OTIO supera el límite de {MAX_BYTES} bytes")));
    }
    let valor: Value =
        serde_json::from_slice(bytes).map_err(|e| Error(format!("JSON OTIO: {e}")))?;
    importar(&valor)
}
