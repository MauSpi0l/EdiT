//! Organización/inteligencia de producción sobre el proyecto v1:
//! clasificación de tomas (rating/etiquetas), colecciones
//! inteligentes (regla guardada, evaluada al consultar — nunca una
//! lista congelada que envejece en silencio), duplicados medidos
//! (misma huella de contenido o misma ruta) y relaciones
//! asset→clips que lo usan. Todo vive en `Project.params` dominio
//! `meta` journalado con undo exacto; la consulta es lectura pura
//! sobre el proyecto, sin motor paralelo ni estado propio.
//!
//! Claves: `meta|asset:<id>|rating` (0..5), `meta|asset:<id>|tag:<tag>`
//! (bool), `meta|coleccion:<nombre>|regla` (texto JSON de [`Regla`]).

use crate::{param_key, ParamValue, Project, Result, SR};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Regla de colección inteligente / filtro de biblioteca. Todo
/// campo ausente = sin restricción; los presentes se combinan AND.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Regla {
    /// Solo assets con/sin audio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<bool>,
    /// Solo assets usados / sin usar en la timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usado: Option<bool>,
    /// Duración mínima/máxima en segundos (medida del ClipMap).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_s: Option<f64>,
    /// Rating mínimo (sin rating = 0, nunca inventado).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating_min: Option<f64>,
    /// Etiqueta que el asset debe llevar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// Subcadena (sin distinción de caso) en id o ruta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texto: Option<String>,
    /// Solo assets que forman parte de un grupo duplicado.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duplicados: Option<bool>,
}

impl Regla {
    pub fn validate(&self) -> Result<()> {
        for (n, v) in [("min_s", self.min_s), ("max_s", self.max_s)] {
            if let Some(v) = v {
                if !v.is_finite() || v < 0.0 {
                    return Err(format!("regla {n} invalida").into());
                }
            }
        }
        if let (Some(a), Some(b)) = (self.min_s, self.max_s) {
            if a > b {
                return Err("regla min_s > max_s".into());
            }
        }
        if let Some(r) = self.rating_min {
            if !r.is_finite() || !(0.0..=5.0).contains(&r) {
                return Err("regla rating_min fuera de 0..5".into());
            }
        }
        if let Some(t) = &self.tag {
            validar_tag(t)?;
        }
        if let Some(t) = &self.texto {
            if t.chars().count() > 128 {
                return Err("regla texto demasiado largo".into());
            }
        }
        Ok(())
    }
}

pub fn validar_tag(tag: &str) -> Result<()> {
    if tag.is_empty()
        || tag.chars().count() > 64
        || tag.chars().any(|c| c.is_control() || c == '|' || c == '/' || c == '\\')
    {
        return Err(format!("etiqueta invalida: {tag:?}").into());
    }
    Ok(())
}

pub fn validar_nombre_coleccion(nombre: &str) -> Result<()> {
    validar_tag(nombre).map_err(|_| format!("nombre de coleccion invalido: {nombre:?}").into())
}

/// Rating journalado del asset (0 si nunca se clasificó).
pub fn rating(p: &Project, asset_id: &str) -> f64 {
    match p.params.get(&param_key("meta", &format!("asset:{asset_id}"), "rating")) {
        Some(ParamValue::Num { v }) => *v,
        _ => 0.0,
    }
}

/// Etiquetas activas del asset, ordenadas.
pub fn tags(p: &Project, asset_id: &str) -> Vec<String> {
    let pre = format!("meta|asset:{asset_id}|tag:");
    p.params
        .iter()
        .filter_map(|(k, v)| {
            k.strip_prefix(&pre)
                .filter(|_| matches!(v, ParamValue::Bool { v: true }))
                .map(str::to_string)
        })
        .collect()
}

/// Relaciones: clips (pista, clip) que usan cada asset.
pub fn usos(p: &Project) -> BTreeMap<String, Vec<(u64, u64)>> {
    let mut out: BTreeMap<String, Vec<(u64, u64)>> = BTreeMap::new();
    for t in &p.tracks {
        for c in &t.clips {
            out.entry(c.asset_id.clone()).or_default().push((t.id, c.id));
        }
    }
    out
}

/// Grupos duplicados medidos: misma huella de contenido
/// (`map.hash` no vacía) o misma ruta, con ids distintos. La
/// identidad es la registrada; no se hashea disco aquí ni se
/// declara duplicado por parecido.
pub fn duplicados(p: &Project) -> Vec<Vec<String>> {
    let mut por_clave: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for a in &p.assets {
        if !a.map.hash.trim().is_empty() {
            por_clave
                .entry(format!("hash:{}", a.map.hash))
                .or_default()
                .push(a.id.clone());
        }
        por_clave
            .entry(format!("path:{}", a.path.display()))
            .or_default()
            .push(a.id.clone());
    }
    // Unión transitiva: a=b por huella y b=c por ruta es un solo
    // grupo {a,b,c}, no dos grupos solapados que se contradicen.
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
    let mut grupos: Vec<Vec<String>> =
        por_raiz.into_values().filter(|g| g.len() > 1).collect();
    for g in &mut grupos {
        g.sort();
    }
    grupos.sort();
    grupos
}

/// Una fila de biblioteca ya evaluada.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FilaAsset {
    pub id: String,
    pub path: String,
    pub audio: bool,
    pub duracion_s: f64,
    pub rating: f64,
    pub tags: Vec<String>,
    /// (pista, clip) que usan el asset; vacío = sin usar.
    pub usos: Vec<(u64, u64)>,
    pub duplicado: bool,
}

/// Evalúa la regla sobre la biblioteca actual. Determinista:
/// orden de registro de assets.
pub fn consultar(p: &Project, regla: &Regla) -> Result<Vec<FilaAsset>> {
    regla.validate()?;
    let usos = usos(p);
    let en_dup: std::collections::BTreeSet<String> =
        duplicados(p).into_iter().flatten().collect();
    let texto = regla.texto.as_ref().map(|t| t.to_lowercase());
    let mut out = Vec::new();
    for a in &p.assets {
        let dur_s = a.map.duration as f64 / SR as f64;
        let r = rating(p, &a.id);
        let tg = tags(p, &a.id);
        let u = usos.get(&a.id).cloned().unwrap_or_default();
        let dup = en_dup.contains(&a.id);
        let ok = regla.audio.is_none_or(|v| v == a.map.has_audio)
            && regla.usado.is_none_or(|v| v == !u.is_empty())
            && regla.min_s.is_none_or(|v| dur_s >= v)
            && regla.max_s.is_none_or(|v| dur_s <= v)
            && regla.rating_min.is_none_or(|v| r >= v)
            && regla.tag.as_ref().is_none_or(|t| tg.contains(t))
            && texto.as_ref().is_none_or(|t| {
                a.id.to_lowercase().contains(t)
                    || a.path.display().to_string().to_lowercase().contains(t)
            })
            && regla.duplicados.is_none_or(|v| v == dup);
        if ok {
            out.push(FilaAsset {
                id: a.id.clone(),
                path: a.path.display().to_string(),
                audio: a.map.has_audio,
                duracion_s: dur_s,
                rating: r,
                tags: tg,
                usos: u,
                duplicado: dup,
            });
        }
    }
    Ok(out)
}

/// Regla guardada de una colección inteligente, si existe.
pub fn regla_guardada(p: &Project, nombre: &str) -> Result<Option<Regla>> {
    validar_nombre_coleccion(nombre)?;
    match p.params.get(&param_key(
        "meta",
        &format!("coleccion:{nombre}"),
        "regla",
    )) {
        Some(ParamValue::Text { v }) => {
            let r: Regla = serde_json::from_str(v)
                .map_err(|e| format!("regla de coleccion {nombre:?} ilegible: {e}"))?;
            r.validate()?;
            Ok(Some(r))
        }
        Some(_) => Err(format!("regla de coleccion {nombre:?} no es texto JSON").into()),
        None => Ok(None),
    }
}

/// Subclip de organización: tramo fuente nombrado de un asset,
/// journalado en `meta|subclip:<id>|asset|nombre|inicio|fin`
/// (frames de fuente). Lo crea `ed.subclip` del puente; el nativo
/// tiene subclips tipados del documento y esta misma lectura de
/// params para los journalados por params en ambas superficies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Subclip {
    pub id: String,
    pub asset: String,
    pub nombre: String,
    pub inicio: u64,
    pub fin: u64,
}

/// Subclips journalados en params (completos y con fin>inicio).
pub fn subclips_params(params: &BTreeMap<String, ParamValue>) -> Vec<Subclip> {
    let mut por_id: BTreeMap<String, (Option<String>, Option<String>, Option<u64>, Option<u64>)> =
        BTreeMap::new();
    for (k, v) in params {
        let Some(resto) = k.strip_prefix("meta|subclip:") else { continue };
        let Some((id, campo)) = resto.split_once('|') else { continue };
        let e = por_id.entry(id.to_string()).or_default();
        match (campo, v) {
            ("asset", ParamValue::Text { v }) => e.0 = Some(v.clone()),
            ("nombre", ParamValue::Text { v }) => e.1 = Some(v.clone()),
            ("inicio", ParamValue::Num { v }) if *v >= 0.0 => e.2 = Some(*v as u64),
            ("fin", ParamValue::Num { v }) if *v >= 0.0 => e.3 = Some(*v as u64),
            _ => {}
        }
    }
    por_id
        .into_iter()
        .filter_map(|(id, (asset, nombre, inicio, fin))| match (asset, nombre, inicio, fin) {
            (Some(asset), Some(nombre), Some(inicio), Some(fin)) if fin > inicio => {
                Some(Subclip { id, asset, nombre, inicio, fin })
            }
            _ => None,
        })
        .collect()
}

/// Nombres de colecciones inteligentes guardadas.
pub fn colecciones(p: &Project) -> Vec<String> {
    p.params
        .keys()
        .filter_map(|k| {
            k.strip_prefix("meta|coleccion:")
                .and_then(|r| r.strip_suffix("|regla"))
                .map(str::to_string)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Asset, Clip, ClipMap, MusicMap, OutputProfile, Rational, Track, TrackKind, SCHEMA};

    fn asset(id: &str, hash: &str, path: &str, seg: u64, audio: bool) -> Asset {
        Asset {
            id: id.into(),
            path: path.into(),
            map: ClipMap {
                schema: SCHEMA,
                hash: hash.into(),
                analyzer: "t".into(),
                duration: SR * seg,
                motion: vec![],
                scene_candidates: vec![],
                voice_candidates: vec![],
                has_audio: audio,
            },
        }
    }
    fn proyecto() -> Project {
        let mut p = Project {
            schema: SCHEMA,
            seed: 1,
            tone: "t".into(),
            profile: OutputProfile { width: 320, height: 180, fps: Rational { num: 30, den: 1 } },
            music: "m.wav".into(),
            music_map: MusicMap {
                schema: SCHEMA, hash: "m".into(), analyzer: "t".into(), sample_rate: SR,
                duration: SR, bpm: None, confidence: 0., meter_candidate: None,
                beats: vec![], energy: vec![], sections: vec![],
            },
            assets: vec![
                asset("a", "h1", "fiesta/a.mp4", 10, true),
                asset("b", "h1", "copia/b.mp4", 10, true),
                asset("c", "h2", "fiesta/c.mp4", 2, false),
            ],
            tracks: vec![Track {
                id: 1,
                kind: TrackKind::Video,
                clips: vec![Clip {
                    id: 7, asset_id: "a".into(), start_frame: 0, frames: 30,
                    source_start: 0, locked: false,
                }],
            }],
            commands: vec![],
            notes: vec![],
            params: Default::default(),
        };
        p.params.insert(
            param_key("meta", "asset:a", "rating"),
            ParamValue::Num { v: 4.5 },
        );
        p.params.insert(
            param_key("meta", "asset:a", "tag:buena"),
            ParamValue::Bool { v: true },
        );
        p.params.insert(
            param_key("meta", "asset:c", "tag:buena"),
            ParamValue::Bool { v: false },
        );
        p
    }

    #[test]
    fn duplicados_por_huella_y_relaciones() {
        let p = proyecto();
        assert_eq!(duplicados(&p), vec![vec!["a".to_string(), "b".to_string()]]);
        assert_eq!(usos(&p)["a"], vec![(1, 7)]);
        let filas = consultar(&p, &Regla { duplicados: Some(true), ..Default::default() }).unwrap();
        assert_eq!(filas.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert!(filas[0].duplicado && filas[0].usos == vec![(1, 7)]);
    }

    #[test]
    fn duplicados_transitivos_un_solo_grupo() {
        let mut p = proyecto();
        // d comparte ruta con b; b comparte huella con a => {a,b,d}.
        p.assets.push(asset("d", "h9", "copia/b.mp4", 3, true));
        assert_eq!(
            duplicados(&p),
            vec![vec!["a".to_string(), "b".to_string(), "d".to_string()]]
        );
    }

    #[test]
    fn coleccion_inteligente_se_reevalua() {
        let mut p = proyecto();
        let regla = Regla { tag: Some("buena".into()), rating_min: Some(4.0), ..Default::default() };
        p.params.insert(
            param_key("meta", "coleccion:mejores", "regla"),
            ParamValue::Text { v: serde_json::to_string(&regla).unwrap() },
        );
        assert_eq!(colecciones(&p), ["mejores"]);
        let guardada = regla_guardada(&p, "mejores").unwrap().unwrap();
        let filas = consultar(&p, &guardada).unwrap();
        assert_eq!(filas.len(), 1);
        assert_eq!(filas[0].id, "a");
        // Clasificar c después entra sin tocar la colección: la
        // regla se reevalúa, no es lista congelada.
        p.params.insert(param_key("meta", "asset:c", "rating"), ParamValue::Num { v: 5.0 });
        p.params.insert(
            param_key("meta", "asset:c", "tag:buena"),
            ParamValue::Bool { v: true },
        );
        let filas = consultar(&p, &guardada).unwrap();
        assert_eq!(filas.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["a", "c"]);
        assert!(regla_guardada(&p, "no-existe").unwrap().is_none());
        assert!(consultar(&p, &Regla { min_s: Some(9.0), max_s: Some(1.0), ..Default::default() }).is_err());
    }

    #[test]
    fn filtros_audio_usado_duracion_texto() {
        let p = proyecto();
        let ids = |r: Regla| {
            consultar(&p, &r).unwrap().iter().map(|f| f.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(ids(Regla { usado: Some(false), ..Default::default() }), ["b", "c"]);
        assert_eq!(ids(Regla { audio: Some(false), ..Default::default() }), ["c"]);
        assert_eq!(ids(Regla { max_s: Some(5.0), ..Default::default() }), ["c"]);
        assert_eq!(ids(Regla { texto: Some("FIESTA".into()), ..Default::default() }), ["a", "c"]);
    }
}
