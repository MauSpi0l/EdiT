//! Lógicas de ingeniería traducidas a Rust propio, sin copiar código
//! ajeno: alineación texto→voz (idea de marcas por palabra, sin IA),
//! grafo de filtros tipado con DAG, composición por fotograma con
//! interpolación/resorte/secuencia y manifiesto de flujo autorizado
//! HLS/DASH con selector explicado. Todo determinista, acotado y con
//! abstención nombrada; la superficie del editor lo expone en el
//! catálogo del panel en lenguaje de edición.
use super::{err, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// ---------------------------------------------------------- texto → voz
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PalabraTiempo {
    pub palabra: String,
    pub inicio_s: f64,
    pub fin_s: f64,
    /// 0..=1: cobertura de voz medida sobre el tramo asignado.
    pub confianza: f64,
}

/// Alinea un texto ya transcrito por la persona a los tramos de voz
/// medidos por señal. No reconoce habla: reparte palabras por peso
/// (caracteres) solo dentro de voz, nunca sobre silencios.
pub fn alinear_texto_voz(
    texto: &str,
    tramos_voz_s: &[(f64, f64)],
) -> Result<Vec<PalabraTiempo>> {
    let palabras: Vec<&str> = texto.split_whitespace().collect();
    if palabras.is_empty() || palabras.len() > 4096 {
        return Err(err("Alinear texto: trae entre 1 y 4096 palabras"));
    }
    let mut tramos: Vec<(f64, f64)> = tramos_voz_s
        .iter()
        .copied()
        .filter(|(a, b)| a.is_finite() && b.is_finite() && b > a && *a >= 0.0)
        .collect();
    tramos.sort_by(|a, b| a.0.total_cmp(&b.0));
    if tramos.is_empty() {
        return Err(err(
            "Alinear texto: no se midió voz en el material; no se inventan tiempos",
        ));
    }
    let voz_total: f64 = tramos.iter().map(|(a, b)| b - a).sum();
    let peso_total: f64 = palabras.iter().map(|p| p.chars().count() as f64 + 1.0).sum();
    let confianza = (voz_total / (tramos.last().unwrap().1 - tramos[0].0)).clamp(0.0, 1.0);
    // Cada palabra vive entera dentro de un tramo de voz: se asigna
    // al tramo que contiene su punto medio en tiempo de voz y dentro
    // de él se reparte por peso. Ninguna cruza un silencio.
    let mut asignadas: Vec<Vec<usize>> = vec![Vec::new(); tramos.len()];
    let mut acumulado = 0.0;
    for (i, p) in palabras.iter().enumerate() {
        let peso = p.chars().count() as f64 + 1.0;
        let medio = (acumulado + peso / 2.0) / peso_total * voz_total;
        acumulado += peso;
        let mut borde = 0.0;
        let mut destino = tramos.len() - 1;
        for (j, (a, b)) in tramos.iter().enumerate() {
            borde += b - a;
            if medio <= borde {
                destino = j;
                break;
            }
        }
        asignadas[destino].push(i);
    }
    let mut out: Vec<Option<PalabraTiempo>> = vec![None; palabras.len()];
    for (j, indices) in asignadas.iter().enumerate() {
        if indices.is_empty() { continue; }
        let (a, b) = tramos[j];
        let peso_tramo: f64 = indices.iter().map(|i| palabras[*i].chars().count() as f64 + 1.0).sum();
        let mut dentro = 0.0;
        for i in indices {
            let peso = palabras[*i].chars().count() as f64 + 1.0;
            let inicio_s = a + dentro / peso_tramo * (b - a);
            dentro += peso;
            let fin_s = a + dentro / peso_tramo * (b - a);
            out[*i] = Some(PalabraTiempo { palabra: palabras[*i].to_string(), inicio_s, fin_s, confianza });
        }
    }
    Ok(out.into_iter().map(Option::unwrap).collect())
}


// ------------------------------------- complemento propio de Whisper
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CueVoz {
    pub inicio_s: f64,
    pub fin_s: f64,
    pub texto: String,
    pub turno: usize,
}

/// Segmenta palabras con tiempo en cues por programación dinámica
/// (Bellman): minimiza coste de lectura sujeto a duración, caracteres
/// y caracteres por segundo. Determinista; nunca parte una palabra.
pub fn segmentar_cues_dp(palabras: &[PalabraTiempo]) -> Result<Vec<CueVoz>> {
    if palabras.is_empty() || palabras.len() > 8192 {
        return Err(err("Subtítulos: entre 1 y 8192 palabras con tiempo"));
    }
    let n = palabras.len();
    let mut coste = vec![f64::INFINITY; n + 1];
    let mut padre = vec![usize::MAX; n + 1];
    coste[0] = 0.0;
    for i in 0..n {
        if !coste[i].is_finite() { continue; }
        let mut chars = 0usize;
        for j in i..n.min(i + 24) {
            chars += palabras[j].palabra.chars().count() + usize::from(j > i);
            let dur = palabras[j].fin_s - palabras[i].inicio_s;
            if dur <= 0.0 || dur > 7.0 || chars > 84 { break; }
            let cps = chars as f64 / dur.max(0.4);
            if cps > 25.0 && j > i { continue; }
            let pausa = if j + 1 < n { (palabras[j + 1].inicio_s - palabras[j].fin_s).max(0.0) } else { 1.0 };
            let puntuacion = palabras[j].palabra.ends_with(['.', '?', '!', '…']);
            let c = coste[i] + 1.0 + (cps - 17.0).max(0.0).powi(2) * 0.05
                + (1.2 - dur).max(0.0) - pausa.min(1.0) * 0.8
                - if puntuacion { 0.7 } else { 0.0 };
            if c < coste[j + 1] { coste[j + 1] = c; padre[j + 1] = i; }
        }
    }
    if padre[n] == usize::MAX { return Err(err("Subtítulos: no hay segmentación legible para esas palabras")); }
    let mut rangos = Vec::new();
    let mut fin = n;
    while fin > 0 { let ini = padre[fin]; rangos.push((ini, fin)); fin = ini; }
    rangos.reverse();
    // Turnos deterministas: pausa larga abre turno nuevo; no afirma
    // identidad de hablante, solo cambio de turno para revisión.
    let mut turno = 1usize;
    let mut anterior_fin: Option<f64> = None;
    Ok(rangos.into_iter().map(|(a, b)| {
        if let Some(f) = anterior_fin {
            if palabras[a].inicio_s - f >= 1.2 { turno += 1; }
        }
        anterior_fin = Some(palabras[b - 1].fin_s);
        CueVoz {
            inicio_s: palabras[a].inicio_s,
            fin_s: palabras[b - 1].fin_s,
            texto: palabras[a..b].iter().map(|p| p.palabra.as_str()).collect::<Vec<_>>().join(" "),
            turno,
        }
    }).collect())
}

/// Tasa de error de palabra (WER) por distancia de Levenshtein sobre
/// palabras normalizadas en español (minúsculas, sin puntuación).
pub fn tasa_error_palabras(referencia: &str, hipotesis: &str) -> f64 {
    fn norm(t: &str) -> Vec<String> {
        t.split_whitespace().map(|p| p.chars().filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase).collect::<String>())
            .filter(|p| !p.is_empty()).collect()
    }
    let (r, h) = (norm(referencia), norm(hipotesis));
    if r.is_empty() { return if h.is_empty() { 0.0 } else { 1.0 }; }
    let mut prev: Vec<usize> = (0..=h.len()).collect();
    for (i, rw) in r.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, hw) in h.iter().enumerate() {
            cur.push((prev[j] + usize::from(rw != hw)).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[h.len()] as f64 / r.len() as f64
}

// ------------------------------------------------- grafo de filtros DAG
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Puerto {
    Video,
    Audio,
    Texto,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodoFiltro {
    pub id: String,
    pub operacion: String,
    pub entradas: Vec<String>,
    pub salida: Puerto,
    /// Puntual = fusionable en una pasada con vecinos puntuales.
    pub puntual: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct GrafoValidado {
    pub orden: Vec<String>,
    /// Grupos de nodos puntuales consecutivos fusionables en una pasada.
    pub fusiones: Vec<Vec<String>>,
}

/// Valida un grafo de filtros como DAG tipado: ids únicos, entradas
/// existentes y del mismo puerto, sin ciclos. Devuelve orden de
/// ejecución y grupos fusionables; cualquier defecto se nombra.
pub fn validar_grafo(nodos: &[NodoFiltro]) -> Result<GrafoValidado> {
    if nodos.is_empty() || nodos.len() > 512 {
        return Err(err("Grafo: entre 1 y 512 operaciones"));
    }
    let mut por_id: BTreeMap<&str, &NodoFiltro> = BTreeMap::new();
    for n in nodos {
        if n.id.is_empty() || por_id.insert(&n.id, n).is_some() {
            return Err(err(format!("Grafo: id vacío o duplicado «{}»", n.id)));
        }
        for e in &n.entradas {
            match nodos.iter().find(|x| &x.id == e) {
                None => return Err(err(format!("Grafo: «{}» usa «{e}» que no existe", n.id))),
                Some(src) if src.salida != n.salida => {
                    return Err(err(format!(
                        "Grafo: «{}» mezcla puertos incompatibles desde «{e}»",
                        n.id
                    )))
                }
                _ => {}
            }
        }
    }
    // Kahn determinista (orden alfabético entre listos).
    let mut grado: BTreeMap<&str, usize> =
        nodos.iter().map(|n| (n.id.as_str(), n.entradas.len())).collect();
    let mut orden = Vec::new();
    loop {
        let listo = grado
            .iter()
            .find(|(_, g)| **g == 0)
            .map(|(id, _)| *id);
        let Some(id) = listo else { break };
        grado.remove(id);
        orden.push(id.to_string());
        for n in nodos {
            if n.entradas.iter().any(|e| e == id) {
                if let Some(g) = grado.get_mut(n.id.as_str()) {
                    *g -= 1;
                }
            }
        }
    }
    if orden.len() != nodos.len() {
        return Err(err("Grafo: hay un ciclo; una operación se alimenta de sí misma"));
    }
    let mut fusiones: Vec<Vec<String>> = Vec::new();
    for id in &orden {
        let n = por_id[id.as_str()];
        if n.puntual && n.entradas.len() <= 1 {
            if let Some(grupo) = fusiones.last_mut() {
                let ultimo: &String = grupo.last().unwrap();
                if n.entradas.first() == Some(ultimo) {
                    grupo.push(id.clone());
                    continue;
                }
            }
            fusiones.push(vec![id.clone()]);
        }
    }
    fusiones.retain(|g| g.len() > 1);
    Ok(GrafoValidado { orden, fusiones })
}

// ------------------------------------------- composición por fotograma
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FueraDeRango {
    Recortar,
    Extender,
}

/// Interpolación por fotograma con rangos de entrada/salida y política
/// fuera de rango explícita (nunca extrapola en silencio).
pub fn interpolar(
    fotograma: f64,
    entrada: (f64, f64),
    salida: (f64, f64),
    fuera: FueraDeRango,
) -> Result<f64> {
    if !(entrada.1 > entrada.0) || !fotograma.is_finite() {
        return Err(err("Interpolar: rango de entrada vacío o fotograma no finito"));
    }
    let mut t = (fotograma - entrada.0) / (entrada.1 - entrada.0);
    if fuera == FueraDeRango::Recortar {
        t = t.clamp(0.0, 1.0);
    }
    Ok(salida.0 + t * (salida.1 - salida.0))
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Resorte {
    pub masa: f64,
    pub rigidez: f64,
    pub amortiguacion: f64,
}

/// Resorte analítico amortiguado 0→1 por fotograma: la misma entrada
/// da el mismo valor en revisión y entrega, sin integrar a pasos.
pub fn resorte(fotograma: f64, fps: f64, r: Resorte) -> Result<f64> {
    if fps <= 0.0 || r.masa <= 0.0 || r.rigidez <= 0.0 || r.amortiguacion < 0.0 {
        return Err(err("Resorte: masa, rigidez y fotogramas por segundo positivos"));
    }
    let t = (fotograma / fps).max(0.0);
    let w0 = (r.rigidez / r.masa).sqrt();
    let zeta = r.amortiguacion / (2.0 * (r.rigidez * r.masa).sqrt());
    let valor = if zeta < 1.0 {
        let wd = w0 * (1.0 - zeta * zeta).sqrt();
        1.0 - (-zeta * w0 * t).exp()
            * ((wd * t).cos() + (zeta * w0 / wd) * (wd * t).sin())
    } else {
        1.0 - (-w0 * t).exp() * (1.0 + w0 * t)
    };
    Ok(valor)
}

/// Fotograma local dentro de una secuencia [desde, desde+duración):
/// fuera de la secuencia no hay fotograma (abstención, no recorte).
pub fn fotograma_local(fotograma: u64, desde: u64, duracion: u64) -> Option<u64> {
    fotograma
        .checked_sub(desde)
        .filter(|local| *local < duracion)
}

// ------------------------------------------ flujo autorizado HLS/DASH
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rendicion {
    pub uri: String,
    pub ancho: Option<u32>,
    pub alto: Option<u32>,
    pub bits_por_segundo: Option<u64>,
    pub es_audio: bool,
    pub es_texto: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetFlujo {
    Editar,
    Proxy,
    SoloAudio,
}

fn atributo<'a>(linea: &'a str, clave: &str) -> Option<&'a str> {
    let resto = linea.split(&format!("{clave}=")).nth(1)?;
    Some(resto.split(',').next()?.trim().trim_matches('"'))
}

/// Analiza un manifiesto HLS maestro o de medios. Cifrado de contenido
/// (METHOD distinto de NONE) se rechaza nombrándolo: EdiT importa
/// material propio/autorizado, no elude protecciones.
pub fn analizar_hls(texto: &str) -> Result<Vec<Rendicion>> {
    if !texto.starts_with("#EXTM3U") {
        return Err(err("Flujo: el manifiesto no es HLS válido"));
    }
    let mut out = Vec::new();
    let mut pendiente: Option<Rendicion> = None;
    for linea in texto.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(clave) = linea.strip_prefix("#EXT-X-KEY:") {
            let metodo = atributo(clave, "METHOD").unwrap_or("");
            if metodo != "NONE" {
                return Err(err(format!(
                    "Flujo protegido ({metodo}): impórtalo como archivo por la vía oficial"
                )));
            }
        } else if let Some(attrs) = linea.strip_prefix("#EXT-X-STREAM-INF:") {
            let (ancho, alto) = atributo(attrs, "RESOLUTION")
                .and_then(|r| r.split_once('x'))
                .map(|(a, b)| (a.parse().ok(), b.parse().ok()))
                .unwrap_or((None, None));
            pendiente = Some(Rendicion {
                uri: String::new(),
                ancho,
                alto,
                bits_por_segundo: atributo(attrs, "BANDWIDTH").and_then(|v| v.parse().ok()),
                es_audio: false,
                es_texto: false,
            });
        } else if let Some(attrs) = linea.strip_prefix("#EXT-X-MEDIA:") {
            let tipo = atributo(attrs, "TYPE").unwrap_or("");
            if let Some(uri) = atributo(attrs, "URI") {
                out.push(Rendicion {
                    uri: uri.to_string(),
                    ancho: None,
                    alto: None,
                    bits_por_segundo: None,
                    es_audio: tipo == "AUDIO",
                    es_texto: tipo == "SUBTITLES",
                });
            }
        } else if !linea.starts_with('#') {
            if let Some(mut r) = pendiente.take() {
                r.uri = linea.to_string();
                out.push(r);
            }
        }
    }
    if out.is_empty() {
        return Err(err("Flujo: el manifiesto no declara rendiciones importables"));
    }
    Ok(out)
}

/// Analiza un MPD DASH estático mínimo. `ContentProtection` se
/// rechaza nombrándolo, igual que el cifrado HLS.
pub fn analizar_dash(texto: &str) -> Result<Vec<Rendicion>> {
    if !texto.contains("<MPD") {
        return Err(err("Flujo: el manifiesto no es DASH válido"));
    }
    if texto.contains("ContentProtection") {
        return Err(err(
            "Flujo protegido (ContentProtection): impórtalo como archivo por la vía oficial",
        ));
    }
    let mut out = Vec::new();
    for trozo in texto.split("<Representation").skip(1) {
        let cabecera = trozo.split('>').next().unwrap_or("");
        let get = |k: &str| {
            cabecera
                .split(&format!("{k}=\""))
                .nth(1)
                .and_then(|r| r.split('"').next())
        };
        let mime = get("mimeType").unwrap_or("");
        out.push(Rendicion {
            uri: get("id").unwrap_or("").to_string(),
            ancho: get("width").and_then(|v| v.parse().ok()),
            alto: get("height").and_then(|v| v.parse().ok()),
            bits_por_segundo: get("bandwidth").and_then(|v| v.parse().ok()),
            es_audio: mime.starts_with("audio"),
            es_texto: mime.starts_with("text"),
        });
    }
    if out.is_empty() {
        return Err(err("Flujo: el manifiesto no declara rendiciones importables"));
    }
    Ok(out)
}

/// Selector de rendición con explicación visible de la elección.
pub fn elegir_rendicion(
    rendiciones: &[Rendicion],
    preset: PresetFlujo,
) -> Result<(Rendicion, String)> {
    let video: Vec<&Rendicion> = rendiciones
        .iter()
        .filter(|r| !r.es_audio && !r.es_texto)
        .collect();
    let elegida = match preset {
        PresetFlujo::SoloAudio => rendiciones.iter().find(|r| r.es_audio),
        PresetFlujo::Editar => video
            .iter()
            .max_by_key(|r| (r.alto.unwrap_or(0), r.bits_por_segundo.unwrap_or(0)))
            .copied(),
        PresetFlujo::Proxy => video
            .iter()
            .filter(|r| r.alto.unwrap_or(u32::MAX) <= 720)
            .max_by_key(|r| (r.alto.unwrap_or(0), r.bits_por_segundo.unwrap_or(0)))
            .copied()
            .or_else(|| {
                video
                    .iter()
                    .min_by_key(|r| r.alto.unwrap_or(u32::MAX))
                    .copied()
            }),
    }
    .ok_or_else(|| err("Flujo: ninguna rendición casa con el preset elegido"))?;
    let motivo = match (preset, elegida.alto) {
        (PresetFlujo::Editar, Some(h)) => {
            format!("máxima calidad editable declarada ({h}p) para montar sin proxy")
        }
        (PresetFlujo::Proxy, Some(h)) => {
            format!("rendición ligera ({h}p) para revisar rápido; el máster queda declarado")
        }
        (PresetFlujo::SoloAudio, _) => "solo la pista de sonido declarada".to_string(),
        _ => "única rendición compatible declarada".to_string(),
    };
    Ok((elegida.clone(), motivo))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alinea_solo_dentro_de_voz() {
        let p = alinear_texto_voz("hola mundo otra vez", &[(1.0, 2.0), (4.0, 5.0)]).unwrap();
        assert_eq!(p.len(), 4);
        assert!(p.iter().all(|w| w.fin_s <= 2.0 || w.inicio_s >= 4.0));
        assert!(p.windows(2).all(|w| w[0].fin_s <= w[1].inicio_s + 1e-9));
        assert!(alinear_texto_voz("hola", &[]).is_err());
    }

    #[test]
    fn grafo_dag_tipado_y_fusion() {
        let n = |id: &str, e: &[&str], puntual: bool| NodoFiltro {
            id: id.into(),
            operacion: id.into(),
            entradas: e.iter().map(|s| s.to_string()).collect(),
            salida: Puerto::Video,
            puntual,
        };
        let g = validar_grafo(&[n("a", &[], true), n("b", &["a"], true), n("c", &["b"], false)])
            .unwrap();
        assert_eq!(g.orden, ["a", "b", "c"]);
        assert_eq!(g.fusiones, [vec!["a".to_string(), "b".to_string()]]);
        assert!(validar_grafo(&[n("a", &["b"], true), n("b", &["a"], true)]).is_err());
    }

    #[test]
    fn composicion_por_fotograma_determinista() {
        assert_eq!(
            interpolar(15.0, (0.0, 30.0), (0.0, 100.0), FueraDeRango::Recortar).unwrap(),
            50.0
        );
        assert_eq!(
            interpolar(60.0, (0.0, 30.0), (0.0, 100.0), FueraDeRango::Recortar).unwrap(),
            100.0
        );
        let r = Resorte { masa: 1.0, rigidez: 100.0, amortiguacion: 10.0 };
        assert_eq!(resorte(0.0, 30.0, r).unwrap(), 0.0);
        assert!((resorte(90.0, 30.0, r).unwrap() - 1.0).abs() < 0.01);
        assert_eq!(fotograma_local(45, 30, 30), Some(15));
        assert_eq!(fotograma_local(60, 30, 30), None);
    }

    #[test]
    fn flujo_autorizado_selector_y_proteccion() {
        let hls = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,URI=\"audio.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\n360.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080\n1080.m3u8\n";
        let r = analizar_hls(hls).unwrap();
        let (e, motivo) = elegir_rendicion(&r, PresetFlujo::Editar).unwrap();
        assert_eq!(e.alto, Some(1080));
        assert!(motivo.contains("1080p"));
        let (p, _) = elegir_rendicion(&r, PresetFlujo::Proxy).unwrap();
        assert_eq!(p.alto, Some(360));
        assert!(analizar_hls("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXT-X-STREAM-INF:BANDWIDTH=1\nx.m3u8\n").is_err());
        let dash = "<MPD><AdaptationSet><Representation id=\"v1\" mimeType=\"video/mp4\" width=\"1280\" height=\"720\" bandwidth=\"2500000\"/></AdaptationSet></MPD>";
        assert_eq!(analizar_dash(dash).unwrap()[0].alto, Some(720));
        assert!(analizar_dash("<MPD><ContentProtection/></MPD>").is_err());
    }

    #[test]
    fn cues_dp_turnos_y_wer_espanol() {
        let palabras = alinear_texto_voz(
            "hola mundo esto es una prueba. otra voz responde aquí ahora",
            &[(0.0, 3.0), (5.0, 8.0)],
        ).unwrap();
        let cues = segmentar_cues_dp(&palabras).unwrap();
        assert!(!cues.is_empty());
        assert!(cues.iter().all(|c| c.fin_s > c.inicio_s && c.texto.chars().count() <= 84));
        assert!(cues.last().unwrap().turno >= 2, "pausa larga abre turno: {cues:?}");
        assert_eq!(tasa_error_palabras("Hola, mundo.", "hola mundo"), 0.0);
        assert!((tasa_error_palabras("el arco iris", "el arco botas") - 1.0/3.0).abs() < 1e-9);
    }
}
