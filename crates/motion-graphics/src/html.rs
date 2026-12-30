//! Composición de video desde HTML/CSS declarativo (paquete 4).
//!
//! Lógica tipo HyperFrames (heygen-com/hyperframes, Apache-2.0
//! verificado en `docs/UNIVERSAL-COLOR-PIPELINE-PLAN.md` y
//! `docs/MOTION-MAPA-DIRECTOR.md`; atribución en
//! `third_party/hyperframes/NOTICE.md`): una composición HTML con
//! `data-composition-id/data-width/data-height/data-fps/
//! data-duration`, elementos con `data-start/data-duration/
//! data-track-index` y animaciones CSS `@keyframes` se compila —
//! con parser y layout propios en Rust, sin Chromium, sin Node y
//! sin ejecutar JavaScript — a una timeline determinista de capas
//! motion ordinarias. El mismo cuadro se obtiene por seek directo
//! en cualquier orden (función pura del cuadro, sin estado de
//! reproducción) y se compone igual en revisión y en entrega.
//!
//! HDR: los gráficos SDR se convierten a luz lineal en el blanco
//! de referencia declarado (203 nits, como el patrón HyperFrames
//! de aislar la capa SDR del maestro HDR); un elemento con
//! `data-hdr-nits="1000"` compone con factor 1000/203 sobre el
//! fondo lineal, sin recorte a 1 y sin captura SDR del maestro.
//! Sin `data-hdr-nits` la composición por fotograma es bit a bit
//! la de la escena motion (paridad con preview/export).
//!
//! Inventario honesto: cada elemento y propiedad se clasifica
//! conserva / transforma / abstiene. Lo que no se puede honrar
//! (script, recurso externo, propiedad desconocida, carácter sin
//! glifo) queda nombrado en el inventario; el panel se abstiene
//! si hay abstenciones, nunca sustituye en silencio. Sin IA en
//! el producto: parser, layout y animación son deterministas.
use crate::mapa::{ancho_texto, capa_simple, capa_texto};
use crate::{Blend, Key, Layer, Paint, Scalar, Scene, Shape};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Blanco de referencia SDR→HDR declarado, en nits.
pub const BLANCO_REFERENCIA_NITS: f64 = 203.0;
const MAX_HTML: usize = 262_144;
const MAX_ELEMENTOS: usize = 128;
const MAX_CAPAS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Destino {
    Conserva,
    Transforma,
    Abstiene,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntradaInventario {
    pub elemento: String,
    pub destino: Destino,
    pub motivo: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InformeHtml {
    pub elementos: usize,
    pub capas: usize,
    pub abstenciones: usize,
    pub transformaciones: usize,
    pub duracion_frames: u64,
    pub fps: u32,
    pub ancho: u32,
    pub alto: u32,
    /// Mayor factor HDR declarado (1 = todo SDR en blanco ref.).
    pub factor_hdr_max: f64,
    /// Peor contraste texto/fondo declarado (razón WCAG aprox.).
    pub contraste_min: f64,
}

/// Estado de un elemento en un cuadro, por seek puro.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EstadoElemento {
    pub id: String,
    pub visible: bool,
    /// Centro y tamaño en píxeles de la composición.
    pub centro: [f64; 2],
    pub tamano: [f64; 2],
    pub rotacion_deg: f64,
    pub opacidad: f64,
    pub factor_hdr: f64,
}

#[derive(Clone, Debug)]
struct Animacion {
    dur_frames: f64,
    retraso_frames: f64,
    bezier: [f32; 4],
    repite: bool,
    relleno: String,
    claves: Vec<(f64, EstiloAnim)>, // u 0..1
}

#[derive(Clone, Copy, Debug, Default)]
struct EstiloAnim {
    opacidad: Option<f64>,
    dx: f64,
    dy: f64,
    escala: f64,
    rot: f64,
    tiene_transform: bool,
}

#[derive(Clone, Debug)]
struct Elemento {
    id: String,
    start: u64,
    end: u64,
    z: i64,
    orden: usize,
    rect: [f64; 4], // x,y,w,h px
    opacidad: f64,
    rot: f64,
    escala: f64,
    dx: f64,
    dy: f64,
    factor_hdr: f64,
    anim: Option<Animacion>,
    capas: Vec<usize>,
}

impl Elemento {
    fn estado(&self, frame: u64) -> EstadoElemento {
        let visible = frame >= self.start && frame < self.end;
        let (mut op, mut dx, mut dy, mut esc, mut rot) =
            (self.opacidad, self.dx, self.dy, self.escala, self.rot);
        if let Some(a) = &self.anim {
            let local = frame as f64 - self.start as f64 - a.retraso_frames;
            let u = if local < 0. {
                if a.relleno == "both" || a.relleno == "backwards" {
                    Some(0.)
                } else {
                    None
                }
            } else if a.repite {
                Some((local / a.dur_frames).fract())
            } else if local >= a.dur_frames {
                if a.relleno == "both" || a.relleno == "forwards" {
                    Some(1.)
                } else {
                    None
                }
            } else {
                Some(local / a.dur_frames)
            };
            if let Some(u) = u {
                let e = crate::geometry::ease(u as f32, a.bezier) as f64;
                let s = muestrear_claves(&a.claves, e);
                if let Some(o) = s.opacidad {
                    op = o;
                }
                if s.tiene_transform {
                    dx = s.dx;
                    dy = s.dy;
                    esc = if s.escala == 0. { 1. } else { s.escala };
                    rot = s.rot;
                }
            }
        }
        EstadoElemento {
            id: self.id.clone(),
            visible,
            centro: [
                self.rect[0] + self.rect[2] / 2. + dx,
                self.rect[1] + self.rect[3] / 2. + dy,
            ],
            tamano: [self.rect[2] * esc, self.rect[3] * esc],
            rotacion_deg: rot,
            opacidad: op.clamp(0., 1.),
            factor_hdr: self.factor_hdr,
        }
    }
}

fn muestrear_claves(claves: &[(f64, EstiloAnim)], u: f64) -> EstiloAnim {
    if claves.is_empty() {
        return EstiloAnim::default();
    }
    if u <= claves[0].0 {
        return claves[0].1;
    }
    for par in claves.windows(2) {
        let (u0, a) = par[0];
        let (u1, b) = par[1];
        if u <= u1 {
            let f = if u1 > u0 { (u - u0) / (u1 - u0) } else { 1. };
            let mezcla = |x: f64, y: f64| x + (y - x) * f;
            return EstiloAnim {
                opacidad: match (a.opacidad, b.opacidad) {
                    (Some(x), Some(y)) => Some(mezcla(x, y)),
                    (x, y) => y.or(x),
                },
                dx: mezcla(a.dx, b.dx),
                dy: mezcla(a.dy, b.dy),
                escala: mezcla(
                    if a.escala == 0. { 1. } else { a.escala },
                    if b.escala == 0. { 1. } else { b.escala },
                ),
                rot: mezcla(a.rot, b.rot),
                tiene_transform: a.tiene_transform || b.tiene_transform,
            };
        }
    }
    claves[claves.len() - 1].1
}

/// Composición compilada: timeline determinista + inventario.
#[derive(Clone, Debug)]
pub struct ComposicionHtml {
    pub ancho: u32,
    pub alto: u32,
    pub fps: u32,
    pub duracion_frames: u64,
    pub escena: Scene,
    pub inventario: Vec<EntradaInventario>,
    elementos: Vec<Elemento>,
    contraste_min: f64,
}

impl ComposicionHtml {
    pub fn abstenciones(&self) -> Vec<&EntradaInventario> {
        self.inventario
            .iter()
            .filter(|e| e.destino == Destino::Abstiene)
            .collect()
    }
    pub fn informe(&self) -> InformeHtml {
        InformeHtml {
            elementos: self.elementos.len(),
            capas: self.escena.layers.len(),
            abstenciones: self.abstenciones().len(),
            transformaciones: self
                .inventario
                .iter()
                .filter(|e| e.destino == Destino::Transforma)
                .count(),
            duracion_frames: self.duracion_frames,
            fps: self.fps,
            ancho: self.ancho,
            alto: self.alto,
            factor_hdr_max: self
                .elementos
                .iter()
                .map(|e| e.factor_hdr)
                .fold(1., f64::max),
            contraste_min: self.contraste_min,
        }
    }
    /// Seek por fotograma: estado puro, en cualquier orden.
    pub fn estado_en(&self, frame: u64) -> Vec<EstadoElemento> {
        self.elementos.iter().map(|e| e.estado(frame)).collect()
    }
    /// Composición por fotograma en luz lineal premultiplicada
    /// sobre `fondo` (que puede ser HDR, >1). Sin elementos HDR
    /// es exactamente `escena.prepare(frame).pixel(...)`.
    pub fn componer(&self, frame: u64, w: usize, h: usize, fondo: [f32; 4]) -> Vec<[f32; 4]> {
        let mut salida = vec![fondo; w * h];
        if self.elementos.iter().all(|e| e.factor_hdr == 1.) {
            let prep = self.escena.prepare(frame);
            for y in 0..h {
                for x in 0..w {
                    salida[y * w + x] = prep.pixel(x, y, w, h, fondo);
                }
            }
            return salida;
        }
        // HDR: cada elemento se compone aislado y se escala por su
        // factor (nits/blanco de referencia) antes de ir sobre el
        // fondo; el alfa no se escala y nada se recorta a 1.
        let mut orden: Vec<&Elemento> = self.elementos.iter().collect();
        orden.sort_by_key(|e| (e.z, e.orden));
        for el in orden {
            if el.capas.is_empty() || frame < el.start || frame >= el.end {
                continue;
            }
            let sub = Scene {
                layers: el
                    .capas
                    .iter()
                    .map(|&i| self.escena.layers[i].clone())
                    .collect(),
                ..Default::default()
            };
            let prep = sub.prepare(frame);
            let f = el.factor_hdr as f32;
            for y in 0..h {
                for x in 0..w {
                    let p = prep.pixel(x, y, w, h, [0., 0., 0., 0.]);
                    if p[3] <= 0. {
                        continue;
                    }
                    let dst = &mut salida[y * w + x];
                    for c in 0..3 {
                        dst[c] = p[c] * f + dst[c] * (1. - p[3]);
                    }
                    dst[3] = p[3] + dst[3] * (1. - p[3]);
                }
            }
        }
        salida
    }
}

// ------------------------------------------------------------ DOM propio
#[derive(Clone, Debug, Default)]
struct Nodo {
    tag: String,
    attrs: BTreeMap<String, String>,
    hijos: Vec<Nodo>,
    texto: String,
}

fn parsear_html(html: &str, inv: &mut Vec<EntradaInventario>) -> Result<Nodo, String> {
    let bytes = html.as_bytes();
    let mut pila: Vec<Nodo> = vec![Nodo {
        tag: "#raiz".into(),
        ..Default::default()
    }];
    let mut i = 0usize;
    let vacias = ["img", "br", "hr", "input", "meta", "link", "source"];
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if html[i..].starts_with("<!--") {
                i = html[i..].find("-->").map_or(bytes.len(), |p| i + p + 3);
                continue;
            }
            let Some(fin) = html[i..].find('>') else {
                return Err("HTML: etiqueta sin cerrar".into());
            };
            let dentro = html[i + 1..i + fin].trim();
            i += fin + 1;
            if dentro.starts_with('!') || dentro.starts_with('?') {
                continue;
            }
            if let Some(cierre) = dentro.strip_prefix('/') {
                let nombre = cierre.trim().to_ascii_lowercase();
                // Cierra hasta la etiqueta coincidente; sin ella, abstención.
                if let Some(pos) = pila.iter().rposition(|n| n.tag == nombre) {
                    while pila.len() > pos {
                        let nodo = pila.pop().unwrap();
                        pila.last_mut().unwrap().hijos.push(nodo);
                    }
                } else {
                    inv.push(EntradaInventario {
                        elemento: nombre,
                        destino: Destino::Abstiene,
                        motivo: "cierre sin apertura".into(),
                    });
                }
                continue;
            }
            let autocierre = dentro.ends_with('/');
            let dentro = dentro.trim_end_matches('/').trim();
            let (nombre, resto) = match dentro.find(char::is_whitespace) {
                Some(p) => (&dentro[..p], &dentro[p..]),
                None => (dentro, ""),
            };
            let nombre = nombre.to_ascii_lowercase();
            let mut nodo = Nodo {
                tag: nombre.clone(),
                attrs: parsear_attrs(resto),
                ..Default::default()
            };
            if nombre == "script" {
                inv.push(EntradaInventario {
                    elemento: "script".into(),
                    destino: Destino::Abstiene,
                    motivo: "JavaScript no se ejecuta: la composición es declarativa".into(),
                });
                // Salta el contenido hasta </script>.
                if let Some(p) = html[i..].to_ascii_lowercase().find("</script") {
                    i += p;
                } else {
                    i = bytes.len();
                }
                continue;
            }
            if nombre == "style" {
                if let Some(p) = html[i..].to_ascii_lowercase().find("</style") {
                    nodo.texto = html[i..i + p].to_string();
                    i += p;
                }
            }
            if autocierre || vacias.contains(&nombre.as_str()) {
                pila.last_mut().unwrap().hijos.push(nodo);
            } else {
                pila.push(nodo);
            }
        } else {
            let fin = html[i..].find('<').map_or(bytes.len(), |p| i + p);
            let texto = decodificar_entidades(&html[i..fin]);
            if !texto.trim().is_empty() {
                let actual = pila.last_mut().unwrap();
                if !actual.texto.is_empty() {
                    actual.texto.push(' ');
                }
                actual.texto.push_str(texto.trim());
            }
            i = fin;
        }
    }
    while pila.len() > 1 {
        let nodo = pila.pop().unwrap();
        pila.last_mut().unwrap().hijos.push(nodo);
    }
    Ok(pila.pop().unwrap())
}

fn parsear_attrs(s: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && (b[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let ini = i;
        while i < b.len() && !(b[i] as char).is_whitespace() && b[i] != b'=' {
            i += 1;
        }
        let nombre = s[ini..i].to_ascii_lowercase();
        while i < b.len() && (b[i] as char).is_whitespace() {
            i += 1;
        }
        let mut valor = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            while i < b.len() && (b[i] as char).is_whitespace() {
                i += 1;
            }
            if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                let q = b[i];
                i += 1;
                let ini = i;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
                valor = s[ini..i].to_string();
                i = (i + 1).min(b.len());
            } else {
                let ini = i;
                while i < b.len() && !(b[i] as char).is_whitespace() {
                    i += 1;
                }
                valor = s[ini..i].to_string();
            }
        }
        if !nombre.is_empty() {
            out.insert(nombre, decodificar_entidades(&valor));
        }
    }
    out
}

fn decodificar_entidades(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

// ------------------------------------------------------------ CSS propio
#[derive(Clone, Debug)]
struct Regla {
    selector: Vec<String>, // cadena descendiente
    especificidad: (u32, u32, u32),
    orden: usize,
    decls: Vec<(String, String)>,
}

#[derive(Default)]
struct Hoja {
    reglas: Vec<Regla>,
    keyframes: BTreeMap<String, Vec<(f64, Vec<(String, String)>)>>,
}

fn parsear_css(css: &str, hoja: &mut Hoja, inv: &mut Vec<EntradaInventario>) {
    let mut limpio = String::new();
    let mut resto = css;
    while let Some(p) = resto.find("/*") {
        limpio.push_str(&resto[..p]);
        resto = resto[p..].find("*/").map_or("", |q| &resto[p + q + 2..]);
    }
    limpio.push_str(resto);
    let mut s = limpio.as_str();
    loop {
        s = s.trim_start();
        if s.is_empty() {
            break;
        }
        let Some(llave) = s.find('{') else { break };
        let cabecera = s[..llave].trim().to_string();
        // Bloque balanceado.
        let mut nivel = 0i32;
        let mut fin = None;
        for (idx, c) in s[llave..].char_indices() {
            match c {
                '{' => nivel += 1,
                '}' => {
                    nivel -= 1;
                    if nivel == 0 {
                        fin = Some(llave + idx);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(fin) = fin else { break };
        let cuerpo = &s[llave + 1..fin];
        if let Some(nombre) = cabecera.strip_prefix("@keyframes") {
            let nombre = nombre.trim().to_string();
            let mut claves = Vec::new();
            let mut c = cuerpo;
            loop {
                c = c.trim_start();
                if c.is_empty() {
                    break;
                }
                let Some(l) = c.find('{') else { break };
                let Some(f) = c[l..].find('}') else { break };
                let decls = parsear_decls(&c[l + 1..l + f]);
                for parte in c[..l].split(',') {
                    let parte = parte.trim();
                    let u = match parte {
                        "from" => Some(0.),
                        "to" => Some(1.),
                        _ => parte
                            .strip_suffix('%')
                            .and_then(|v| v.trim().parse::<f64>().ok())
                            .map(|v| v / 100.),
                    };
                    if let Some(u) = u {
                        claves.push((u.clamp(0., 1.), decls.clone()));
                    }
                }
                c = &c[l + f + 1..];
            }
            claves.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            hoja.keyframes.insert(nombre, claves);
        } else if cabecera.starts_with('@') {
            inv.push(EntradaInventario {
                elemento: cabecera.clone(),
                destino: Destino::Abstiene,
                motivo: "regla @ no soportada".into(),
            });
        } else {
            let decls = parsear_decls(cuerpo);
            for sel in cabecera.split(',') {
                let cadena: Vec<String> = sel.split_whitespace().map(|x| x.to_string()).collect();
                if cadena.is_empty() {
                    continue;
                }
                let mut esp = (0, 0, 0);
                for parte in &cadena {
                    if parte.contains('#') {
                        esp.0 += 1;
                    }
                    esp.1 += parte.matches('.').count() as u32;
                    if parte
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphabetic())
                    {
                        esp.2 += 1;
                    }
                }
                let orden = hoja.reglas.len();
                hoja.reglas.push(Regla {
                    selector: cadena,
                    especificidad: esp,
                    orden,
                    decls: decls.clone(),
                });
            }
        }
        s = &s[fin + 1..];
    }
}

fn parsear_decls(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut nivel = 0i32;
    let mut ini = 0usize;
    let mut partes = Vec::new();
    for (i, c) in s.char_indices() {
        match c {
            '(' => nivel += 1,
            ')' => nivel -= 1,
            ';' if nivel == 0 => {
                partes.push(&s[ini..i]);
                ini = i + 1;
            }
            _ => {}
        }
    }
    partes.push(&s[ini..]);
    for parte in partes {
        if let Some((k, v)) = parte.split_once(':') {
            let k = k.trim().to_ascii_lowercase();
            let v = v.trim().trim_end_matches("!important").trim().to_string();
            if !k.is_empty() && !v.is_empty() {
                out.push((k, v));
            }
        }
    }
    out
}

fn coincide_simple(sel: &str, nodo: &Nodo) -> bool {
    if sel == "*" {
        return true;
    }
    let (mut tag, mut resto): (Option<&str>, &str) = (None, "");
    if let Some(p) = sel.find(['.', '#']) {
        if p > 0 {
            tag = Some(&sel[..p]);
        }
        resto = &sel[p..];
    } else {
        tag = Some(sel);
        resto = "";
    }
    if let Some(t) = tag {
        if nodo.tag != t.to_ascii_lowercase() {
            return false;
        }
    }
    let clases: Vec<&str> = nodo
        .attrs
        .get("class")
        .map(|c| c.split_whitespace().collect())
        .unwrap_or_default();
    let mut r = resto;
    while !r.is_empty() {
        let (tipo, resto2) = r.split_at(1);
        let fin = resto2.find(['.', '#']).unwrap_or(resto2.len());
        let nombre = &resto2[..fin];
        match tipo {
            "." if clases.contains(&nombre) => {}
            "#" if nodo.attrs.get("id").map(|s| s.as_str()) == Some(nombre) => {}
            _ => return false,
        }
        r = &resto2[fin..];
    }
    true
}

fn estilo_de(nodo: &Nodo, ancestros: &[&Nodo], hoja: &Hoja) -> BTreeMap<String, String> {
    let mut aplicadas: Vec<&Regla> = hoja
        .reglas
        .iter()
        .filter(|r| {
            let (ultimo, previos) = r.selector.split_last().unwrap();
            if !coincide_simple(ultimo, nodo) {
                return false;
            }
            // Descendientes: cada previo debe casar con algún ancestro en orden.
            let mut desde = 0;
            for sel in previos {
                match ancestros[desde..]
                    .iter()
                    .position(|a| coincide_simple(sel, a))
                {
                    Some(p) => desde += p + 1,
                    None => return false,
                }
            }
            true
        })
        .collect();
    aplicadas.sort_by_key(|r| (r.especificidad, r.orden));
    let mut estilo = BTreeMap::new();
    for r in aplicadas {
        for (k, v) in &r.decls {
            estilo.insert(k.clone(), v.clone());
        }
    }
    if let Some(inline) = nodo.attrs.get("style") {
        for (k, v) in parsear_decls(inline) {
            estilo.insert(k, v);
        }
    }
    // Variables CSS propias (--x) y var(--x, reserva).
    let vars: BTreeMap<String, String> = estilo
        .iter()
        .filter(|(k, _)| k.starts_with("--"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    for v in estilo.values_mut() {
        for _ in 0..4 {
            let Some(p) = v.find("var(") else { break };
            let Some(f) = v[p..].find(')') else { break };
            let dentro = v[p + 4..p + f].to_string();
            let (nombre, reserva) = match dentro.split_once(',') {
                Some((n, r)) => (n.trim().to_string(), r.trim().to_string()),
                None => (dentro.trim().to_string(), String::new()),
            };
            let valor = vars.get(&nombre).cloned().unwrap_or(reserva);
            *v = format!("{}{}{}", &v[..p], valor, &v[p + f + 1..]);
        }
    }
    estilo
}

// ------------------------------------------------------------ valores
fn srgb_a_lineal(c: f64) -> f32 {
    let c = c.clamp(0., 1.);
    (if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }) as f32
}

fn parsear_color(s: &str) -> Option<([f32; 3], f32)> {
    let s = s.trim().to_ascii_lowercase();
    let nombrados: &[(&str, [u8; 3])] = &[
        ("black", [0, 0, 0]),
        ("white", [255, 255, 255]),
        ("red", [255, 0, 0]),
        ("green", [0, 128, 0]),
        ("blue", [0, 0, 255]),
        ("yellow", [255, 255, 0]),
        ("cyan", [0, 255, 255]),
        ("magenta", [255, 0, 255]),
        ("orange", [255, 165, 0]),
        ("purple", [128, 0, 128]),
        ("pink", [255, 192, 203]),
        ("gray", [128, 128, 128]),
        ("grey", [128, 128, 128]),
        ("transparent", [0, 0, 0]),
    ];
    if s == "transparent" {
        return Some(([0.; 3], 0.));
    }
    if let Some((_, rgb)) = nombrados.iter().find(|(n, _)| *n == s) {
        return Some((
            std::array::from_fn(|i| srgb_a_lineal(rgb[i] as f64 / 255.)),
            1.,
        ));
    }
    if let Some(hex) = s.strip_prefix('#') {
        let v = |a: &str| u8::from_str_radix(a, 16).ok().map(|x| x as f64 / 255.);
        return match hex.len() {
            3 => Some((
                [
                    srgb_a_lineal(v(&hex[0..1].repeat(2))?),
                    srgb_a_lineal(v(&hex[1..2].repeat(2))?),
                    srgb_a_lineal(v(&hex[2..3].repeat(2))?),
                ],
                1.,
            )),
            6 | 8 => Some((
                [
                    srgb_a_lineal(v(&hex[0..2])?),
                    srgb_a_lineal(v(&hex[2..4])?),
                    srgb_a_lineal(v(&hex[4..6])?),
                ],
                if hex.len() == 8 {
                    v(&hex[6..8])? as f32
                } else {
                    1.
                },
            )),
            _ => None,
        };
    }
    for prefijo in ["rgba(", "rgb(", "color(display-p3 "] {
        if let Some(dentro) = s.strip_prefix(prefijo).and_then(|x| x.strip_suffix(')')) {
            let partes: Vec<&str> = dentro
                .split([' ', ',', '/'])
                .filter(|p| !p.trim().is_empty())
                .collect();
            if partes.len() < 3 {
                return None;
            }
            let canal = |p: &str| -> Option<f64> {
                if let Some(pc) = p.strip_suffix('%') {
                    pc.parse::<f64>().ok().map(|x| x / 100.)
                } else {
                    let x: f64 = p.parse().ok()?;
                    Some(if x > 1. { x / 255. } else { x })
                }
            };
            let alfa = partes.get(3).and_then(|p| canal(p)).unwrap_or(1.) as f32;
            return Some((
                [
                    srgb_a_lineal(canal(partes[0])?),
                    srgb_a_lineal(canal(partes[1])?),
                    srgb_a_lineal(canal(partes[2])?),
                ],
                alfa,
            ));
        }
    }
    None
}

fn parsear_paint(s: &str) -> Option<(Paint, f32, bool)> {
    let bajo = s.trim().to_ascii_lowercase();
    if let Some(dentro) = bajo
        .strip_prefix("linear-gradient(")
        .and_then(|x| x.strip_suffix(')'))
    {
        let partes = dividir_comas(dentro);
        let mut colores = Vec::new();
        let mut angulo = 180f32;
        for parte in &partes {
            let p = parte.trim();
            if let Some(grados) = p.strip_suffix("deg") {
                angulo = grados.trim().parse().unwrap_or(180.);
            } else if p.starts_with("to ") {
                angulo = match p {
                    "to right" => 90.,
                    "to left" => 270.,
                    "to top" => 0.,
                    _ => 180.,
                };
            } else if let Some(c) = parsear_color(p.split_whitespace().next().unwrap_or(p)) {
                colores.push(c);
            }
        }
        if colores.len() >= 2 {
            // CSS 0deg = hacia arriba; Paint mide desde +x: se rota.
            return Some((
                Paint::Linear {
                    from: colores[0].0,
                    to: colores[colores.len() - 1].0,
                    angle: angulo - 90.,
                },
                colores[0].1,
                colores.len() > 2,
            ));
        }
        return None;
    }
    if bajo.starts_with("radial-gradient(") {
        let dentro = &bajo["radial-gradient(".len()..bajo.len().saturating_sub(1)];
        for parte in dividir_comas(dentro) {
            if let Some(c) = parsear_color(parte.trim().split_whitespace().next().unwrap_or("")) {
                return Some((Paint::Solid { rgb: c.0 }, c.1, true));
            }
        }
        return None;
    }
    parsear_color(s).map(|(rgb, a)| (Paint::Solid { rgb }, a, false))
}

fn dividir_comas(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut nivel = 0i32;
    let mut ini = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' => nivel += 1,
            ')' => nivel -= 1,
            ',' if nivel == 0 => {
                out.push(s[ini..i].to_string());
                ini = i + 1;
            }
            _ => {}
        }
    }
    out.push(s[ini..].to_string());
    out
}

/// Longitud CSS a píxeles: px, %, vw, vh, rem, em, calc(a ± b).
fn longitud(s: &str, base: f64, comp: [f64; 2], fuente: f64) -> Option<f64> {
    let s = s.trim();
    if let Some(dentro) = s.strip_prefix("calc(").and_then(|x| x.strip_suffix(')')) {
        // Suma/resta de términos con signo, sin precedencia.
        let mut total = 0.;
        let mut signo = 1.;
        let mut termino = String::new();
        let mut primero = true;
        for c in dentro.chars() {
            if (c == '+' || c == '-') && !termino.trim().is_empty() {
                total += signo * longitud(termino.trim(), base, comp, fuente)?;
                signo = if c == '+' { 1. } else { -1. };
                termino.clear();
                primero = false;
            } else {
                termino.push(c);
            }
        }
        let _ = primero;
        return Some(total + signo * longitud(termino.trim(), base, comp, fuente)?);
    }
    let (num, unidad) = {
        let p = s
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
            .unwrap_or(s.len());
        (s[..p].parse::<f64>().ok()?, &s[p..])
    };
    Some(match unidad {
        "" | "px" => num,
        "%" => num / 100. * base,
        "vw" => num / 100. * comp[0],
        "vh" => num / 100. * comp[1],
        "rem" => num * 16.,
        "em" => num * fuente,
        _ => return None,
    })
}

fn segundos(s: &str, fps: u32) -> Option<f64> {
    let s = s.trim();
    if let Some(ms) = s.strip_suffix("ms") {
        ms.trim()
            .parse::<f64>()
            .ok()
            .map(|v| v / 1000. * fps as f64)
    } else if let Some(seg) = s.strip_suffix('s') {
        seg.trim().parse::<f64>().ok().map(|v| v * fps as f64)
    } else {
        s.parse::<f64>().ok().map(|v| v * fps as f64)
    }
}

fn parsear_transform(s: &str, comp: [f64; 2], fuente: f64) -> EstiloAnim {
    let mut out = EstiloAnim {
        escala: 1.,
        tiene_transform: true,
        ..Default::default()
    };
    let bajo = s.to_ascii_lowercase();
    let mut resto = bajo.as_str();
    while let Some(p) = resto.find('(') {
        let nombre = resto[..p]
            .split_whitespace()
            .last()
            .unwrap_or("")
            .to_string();
        let Some(f) = resto[p..].find(')') else { break };
        let args: Vec<&str> = resto[p + 1..p + f]
            .split([',', ' '])
            .filter(|a| !a.trim().is_empty())
            .collect();
        match nombre.as_str() {
            "translate" | "translatex" | "translatey" => {
                let x = args
                    .first()
                    .and_then(|a| longitud(a, comp[0], comp, fuente))
                    .unwrap_or(0.);
                let y = if nombre == "translatey" {
                    x
                } else {
                    args.get(1)
                        .and_then(|a| longitud(a, comp[1], comp, fuente))
                        .unwrap_or(0.)
                };
                out.dx += if nombre == "translatey" { 0. } else { x };
                out.dy += y;
            }
            "scale" | "scalex" | "scaley" => {
                if let Some(v) = args.first().and_then(|a| a.parse::<f64>().ok()) {
                    out.escala *= v;
                }
            }
            "rotate" => {
                if let Some(a) = args.first() {
                    out.rot += a
                        .strip_suffix("deg")
                        .unwrap_or(a)
                        .parse::<f64>()
                        .unwrap_or(0.);
                }
            }
            _ => {}
        }
        resto = &resto[p + f + 1..];
    }
    out
}

// ------------------------------------------------------------ compilación
const PROPS_CONOCIDAS: &[&str] = &[
    "position",
    "left",
    "top",
    "right",
    "bottom",
    "width",
    "height",
    "background",
    "background-color",
    "color",
    "opacity",
    "border-radius",
    "border",
    "box-shadow",
    "font-size",
    "text-align",
    "transform",
    "z-index",
    "display",
    "flex-direction",
    "gap",
    "justify-content",
    "align-items",
    "padding",
    "margin",
    "animation",
    "animation-name",
    "animation-duration",
    "animation-delay",
    "animation-timing-function",
    "animation-iteration-count",
    "animation-fill-mode",
    "overflow",
    "box-sizing",
    "font-family",
    "font-weight",
    "letter-spacing",
    "line-height",
    "object-fit",
    "--hdr-nits",
];
const PROPS_TRANSFORMA: &[&str] = &[
    "overflow",
    "box-sizing",
    "font-family",
    "font-weight",
    "letter-spacing",
    "line-height",
    "object-fit",
];

struct Contexto<'a> {
    hoja: &'a Hoja,
    comp: [f64; 2],
    fps: u32,
    duracion: u64,
    inv: Vec<EntradaInventario>,
    capas: Vec<Layer>,
    elementos: Vec<Elemento>,
    contraste_min: f64,
    fondo_raiz: [f32; 3],
}

impl Contexto<'_> {
    fn a_unidades(&self, rect: [f64; 4]) -> ([f32; 2], [f32; 2]) {
        let (w, h) = (self.comp[0], self.comp[1]);
        (
            [
                (((rect[0] + rect[2] / 2.) / w - 0.5) * (w / h)) as f32,
                ((rect[1] + rect[3] / 2.) / h - 0.5) as f32,
            ],
            [(rect[2] / h) as f32, (rect[3] / h) as f32],
        )
    }
    fn escalares(
        &self,
        el: &Elemento,
        centro_u: [f32; 2],
        tam_u: [f32; 2],
    ) -> (Scalar, Scalar, Scalar, Scalar, Scalar, Scalar) {
        // Sin animación: constantes. Con animación: claves por
        // cuadro en τ local (seek exacto, revisable en el editor).
        if el.anim.is_none() {
            let dx = (el.dx / self.comp[1]) as f32;
            let dy = (el.dy / self.comp[1]) as f32;
            return (
                Scalar::Constant(centro_u[0] + dx),
                Scalar::Constant(centro_u[1] + dy),
                Scalar::Constant(tam_u[0] * el.escala as f32),
                Scalar::Constant(tam_u[1] * el.escala as f32),
                Scalar::Constant(el.rot as f32),
                Scalar::Constant(el.opacidad as f32),
            );
        }
        let dur = el.end - el.start;
        let mut claves: [Vec<Key>; 6] = Default::default();
        for f in 0..dur {
            let e = el.estado(el.start + f);
            let valores = [
                (((e.centro[0] / self.comp[0]) - 0.5) * (self.comp[0] / self.comp[1])) as f32,
                (e.centro[1] / self.comp[1] - 0.5) as f32,
                ((e.tamano[0] / self.comp[1]) as f32).max(0.0011),
                ((e.tamano[1] / self.comp[1]) as f32).max(0.0011),
                e.rotacion_deg as f32,
                e.opacidad as f32,
            ];
            for (i, v) in valores.into_iter().enumerate() {
                claves[i].push(Key {
                    frame: f,
                    value: v,
                    bezier: [0., 0., 1., 1.],
                });
            }
        }
        let [x, y, w, h, r, o] = claves;
        (
            Scalar::Animated(x),
            Scalar::Animated(y),
            Scalar::Animated(w),
            Scalar::Animated(h),
            Scalar::Animated(r),
            Scalar::Animated(o),
        )
    }
}

/// Compila HTML/CSS declarativo a timeline determinista.
/// `ancho/alto/fps/duracion_s` son la reserva si el documento no
/// declara `data-width/data-height/data-fps/data-duration`.
pub fn compilar(
    html: &str,
    ancho: u32,
    alto: u32,
    fps: u32,
    duracion_s: f64,
) -> Result<ComposicionHtml, String> {
    if html.len() > MAX_HTML {
        return Err(format!("HTML: {} bytes supera el presupuesto", html.len()));
    }
    if !(16..=7680).contains(&ancho) || !(16..=4320).contains(&alto) || !(1..=120).contains(&fps) {
        return Err("Composición HTML: lienzo/fps fuera de cotas".into());
    }
    let mut inv = Vec::new();
    let raiz = parsear_html(html, &mut inv)?;
    let mut hoja = Hoja::default();
    fn recoger_estilos(n: &Nodo, hoja: &mut Hoja, inv: &mut Vec<EntradaInventario>) {
        if n.tag == "style" {
            parsear_css(&n.texto, hoja, inv);
        }
        for h in &n.hijos {
            recoger_estilos(h, hoja, inv);
        }
    }
    recoger_estilos(&raiz, &mut hoja, &mut inv);
    // Raíz de composición: primer nodo con data-composition-id o body.
    fn buscar<'a>(n: &'a Nodo, pred: &dyn Fn(&Nodo) -> bool) -> Option<&'a Nodo> {
        if pred(n) {
            return Some(n);
        }
        n.hijos.iter().find_map(|h| buscar(h, pred))
    }
    let comp_nodo = buscar(&raiz, &|n| n.attrs.contains_key("data-composition-id"))
        .or_else(|| buscar(&raiz, &|n| n.tag == "body"))
        .unwrap_or(&raiz);
    let attr_num = |n: &Nodo, k: &str| n.attrs.get(k).and_then(|v| v.parse::<f64>().ok());
    let ancho = attr_num(comp_nodo, "data-width").map_or(ancho, |v| v as u32);
    let alto = attr_num(comp_nodo, "data-height").map_or(alto, |v| v as u32);
    let fps = attr_num(comp_nodo, "data-fps").map_or(fps, |v| v as u32);
    let duracion_s = attr_num(comp_nodo, "data-duration").unwrap_or(duracion_s);
    if !(16..=7680).contains(&ancho)
        || !(16..=4320).contains(&alto)
        || !(1..=120).contains(&fps)
        || !(0.1..=120.).contains(&duracion_s)
    {
        return Err("Composición HTML: data-width/height/fps/duration fuera de cotas".into());
    }
    let duracion = (duracion_s * fps as f64).round() as u64;
    let mut ctx = Contexto {
        hoja: &hoja,
        comp: [ancho as f64, alto as f64],
        fps,
        duracion,
        inv,
        capas: Vec::new(),
        elementos: Vec::new(),
        contraste_min: f64::INFINITY,
        fondo_raiz: [0.; 3],
    };
    let rect = [0., 0., ancho as f64, alto as f64];
    procesar(&mut ctx, comp_nodo, &[], rect, 0, duracion, true)?;
    if ctx.elementos.len() > MAX_ELEMENTOS || ctx.capas.len() > MAX_CAPAS {
        return Err("Composición HTML: presupuesto de elementos/capas".into());
    }
    // Orden de pintor: z, luego orden de documento (estable).
    let mut orden_capas: Vec<(i64, usize, usize)> = Vec::new();
    for el in &ctx.elementos {
        for &c in &el.capas {
            orden_capas.push((el.z, el.orden, c));
        }
    }
    orden_capas.sort();
    let mut capas_ordenadas = Vec::new();
    let mut nuevo_indice = vec![0usize; ctx.capas.len()];
    for (_, _, c) in orden_capas {
        nuevo_indice[c] = capas_ordenadas.len();
        capas_ordenadas.push(ctx.capas[c].clone());
    }
    for el in &mut ctx.elementos {
        for c in &mut el.capas {
            *c = nuevo_indice[*c];
        }
    }
    let escena = Scene {
        layers: capas_ordenadas,
        ..Default::default()
    };
    escena.validate()?;
    Ok(ComposicionHtml {
        ancho,
        alto,
        fps,
        duracion_frames: duracion,
        escena,
        inventario: ctx.inv,
        elementos: ctx.elementos,
        contraste_min: if ctx.contraste_min.is_finite() {
            ctx.contraste_min
        } else {
            21.
        },
    })
}

#[allow(clippy::too_many_arguments)]
fn procesar(
    ctx: &mut Contexto,
    nodo: &Nodo,
    ancestros: &[&Nodo],
    rect_padre: [f64; 4],
    start_padre: u64,
    end_padre: u64,
    es_raiz: bool,
) -> Result<[f64; 4], String> {
    if matches!(
        nodo.tag.as_str(),
        "head" | "style" | "meta" | "link" | "title"
    ) {
        if nodo.tag == "link" {
            ctx.inv.push(EntradaInventario {
                elemento: "link".into(),
                destino: Destino::Abstiene,
                motivo: "recurso externo no se descarga; incrusta el CSS en <style>".into(),
            });
        }
        return Ok([rect_padre[0], rect_padre[1], 0., 0.]);
    }
    let estilo = estilo_de(nodo, ancestros, ctx.hoja);
    let id = nodo
        .attrs
        .get("id")
        .cloned()
        .unwrap_or_else(|| format!("{}-{}", nodo.tag, ctx.elementos.len()));
    if estilo.get("display").map(|s| s.as_str()) == Some("none") {
        ctx.inv.push(EntradaInventario {
            elemento: id,
            destino: Destino::Transforma,
            motivo: "display:none no compone".into(),
        });
        return Ok([rect_padre[0], rect_padre[1], 0., 0.]);
    }
    for prop in estilo.keys() {
        if !PROPS_CONOCIDAS.contains(&prop.as_str()) && !prop.starts_with("--") {
            ctx.inv.push(EntradaInventario {
                elemento: id.clone(),
                destino: Destino::Abstiene,
                motivo: format!("propiedad CSS no soportada: {prop}"),
            });
        } else if PROPS_TRANSFORMA.contains(&prop.as_str()) {
            ctx.inv.push(EntradaInventario {
                elemento: id.clone(),
                destino: Destino::Transforma,
                motivo: format!("{prop} se aproxima con la fuente/lienzo propio"),
            });
        }
    }
    let fuente = estilo
        .get("font-size")
        .and_then(|v| longitud(v, rect_padre[3], ctx.comp, 16.))
        .unwrap_or(16.);
    let abs = estilo.get("position").map(|s| s.as_str()) == Some("absolute") || es_raiz;
    let padding = estilo
        .get("padding")
        .and_then(|v| {
            v.split_whitespace()
                .next()
                .and_then(|p| longitud(p, rect_padre[2], ctx.comp, fuente))
        })
        .unwrap_or(0.);
    // Tamaño declarado o por contenido (texto / hijos en flujo).
    let ancho_decl = estilo
        .get("width")
        .and_then(|v| longitud(v, rect_padre[2], ctx.comp, fuente));
    let alto_decl = estilo
        .get("height")
        .and_then(|v| longitud(v, rect_padre[3], ctx.comp, fuente));
    let texto = nodo.texto.trim().to_string();
    let es_texto = !texto.is_empty()
        && matches!(
            nodo.tag.as_str(),
            "h1" | "h2" | "h3" | "h4" | "p" | "span" | "button" | "a" | "li" | "div" | "section"
        );
    let w = ancho_decl.unwrap_or(if abs && !es_raiz {
        rect_padre[2]
    } else {
        rect_padre[2]
    });
    let lineas = if es_texto {
        envolver(&texto, w - 2. * padding, fuente)
    } else {
        Vec::new()
    };
    let h_contenido = if es_texto {
        lineas.len() as f64 * fuente * 1.25 + 2. * padding
    } else {
        0.
    };
    // Hijos primero para medir flujo si falta alto (sin capas aún:
    // se procesan tras fijar el rect, con cursor de flujo).
    let h = alto_decl.unwrap_or(if h_contenido > 0. {
        h_contenido
    } else if es_raiz {
        rect_padre[3]
    } else {
        rect_padre[3]
    });
    let (mut x, mut y) = (rect_padre[0], rect_padre[1]);
    if abs && !es_raiz {
        if let Some(v) = estilo
            .get("left")
            .and_then(|v| longitud(v, rect_padre[2], ctx.comp, fuente))
        {
            x = rect_padre[0] + v;
        }
        if let Some(v) = estilo
            .get("top")
            .and_then(|v| longitud(v, rect_padre[3], ctx.comp, fuente))
        {
            y = rect_padre[1] + v;
        }
        if estilo.get("left").is_none() {
            if let Some(v) = estilo
                .get("right")
                .and_then(|v| longitud(v, rect_padre[2], ctx.comp, fuente))
            {
                x = rect_padre[0] + rect_padre[2] - v - w;
            }
        }
        if estilo.get("top").is_none() {
            if let Some(v) = estilo
                .get("bottom")
                .and_then(|v| longitud(v, rect_padre[3], ctx.comp, fuente))
            {
                y = rect_padre[1] + rect_padre[3] - v - h;
            }
        }
    }
    let rect = [x, y, w, h];
    // Tiempo: data-start/data-duration en segundos (HyperFrames) o frames.
    let start = nodo
        .attrs
        .get("data-start-frame")
        .and_then(|v| v.parse::<u64>().ok())
        .or_else(|| {
            nodo.attrs
                .get("data-start")
                .and_then(|v| segundos(v, ctx.fps))
                .map(|f| f.round() as u64)
        })
        .map_or(start_padre, |f| start_padre.max(f.min(ctx.duracion)));
    let dur_el = nodo
        .attrs
        .get("data-duration-frame")
        .and_then(|v| v.parse::<u64>().ok())
        .or_else(|| {
            nodo.attrs
                .get("data-duration")
                .and_then(|v| segundos(v, ctx.fps))
                .map(|f| f.round() as u64)
        });
    let end = dur_el
        .map_or(end_padre, |d| start.saturating_add(d))
        .min(end_padre)
        .min(ctx.duracion);
    if end <= start {
        ctx.inv.push(EntradaInventario {
            elemento: id.clone(),
            destino: Destino::Abstiene,
            motivo: "intervalo vacío o fuera de la composición".into(),
        });
        return Ok(rect);
    }
    let z = nodo
        .attrs
        .get("data-track-index")
        .and_then(|v| v.parse::<i64>().ok())
        .or_else(|| estilo.get("z-index").and_then(|v| v.parse::<i64>().ok()))
        .unwrap_or(0);
    let opacidad = estilo
        .get("opacity")
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(1.)
        .clamp(0., 1.);
    let transform = estilo
        .get("transform")
        .map(|v| parsear_transform(v, ctx.comp, fuente))
        .unwrap_or(EstiloAnim {
            escala: 1.,
            ..Default::default()
        });
    let factor_hdr = nodo
        .attrs
        .get("data-hdr-nits")
        .and_then(|v| v.parse::<f64>().ok())
        .or_else(|| estilo.get("--hdr-nits").and_then(|v| v.parse::<f64>().ok()))
        .map_or(1., |nits| (nits / BLANCO_REFERENCIA_NITS).clamp(0.05, 50.));
    let anim = parsear_animacion(ctx, nodo, &estilo, &id);
    let orden = ctx.elementos.len();
    let mut el = Elemento {
        id: id.clone(),
        start,
        end,
        z,
        orden,
        rect,
        opacidad,
        rot: transform.rot,
        escala: if transform.escala == 0. {
            1.
        } else {
            transform.escala
        },
        dx: transform.dx,
        dy: transform.dy,
        factor_hdr,
        anim,
        capas: Vec::new(),
    };
    // Fondo / borde / sombra / media / texto → capas.
    let (centro_u, tam_u) = ctx.a_unidades(rect);
    let (sx, sy, sw, sh, srot, sop) = ctx.escalares(&el, centro_u, tam_u);
    let radio = estilo
        .get("border-radius")
        .and_then(|v| {
            longitud(
                v.split_whitespace().next()?,
                rect[2].min(rect[3]),
                ctx.comp,
                fuente,
            )
        })
        .map_or(0., |r| (r / rect[3].max(1.)).clamp(0., 0.5) as f32);
    let forma = Shape::RoundedRect { radius: radio };
    let mut capas_el: Vec<Layer> = Vec::new();
    if let Some(sombra) = estilo.get("box-shadow") {
        let partes: Vec<&str> = sombra.split_whitespace().collect();
        let nums: Vec<f64> = partes
            .iter()
            .filter_map(|p| longitud(p, rect[2], ctx.comp, fuente))
            .collect();
        if nums.len() >= 2 {
            let color = partes
                .iter()
                .find_map(|p| parsear_color(p))
                .map_or([0.; 3], |c| c.0);
            let mut capa = capa_simple(
                &format!("html:{id}:sombra"),
                start,
                end,
                forma.clone(),
                Paint::Solid { rgb: color },
                desplazar(sx.clone(), (nums[0] / ctx.comp[1]) as f32),
                desplazar(sy.clone(), (nums[1] / ctx.comp[1]) as f32),
                sw.clone(),
                sh.clone(),
                srot.clone(),
                escalar_op(sop.clone(), 0.35),
                Blend::Normal,
            );
            capa.id = format!("html:{id}:sombra");
            capas_el.push(capa);
            ctx.inv.push(EntradaInventario {
                elemento: id.clone(),
                destino: Destino::Transforma,
                motivo: "box-shadow sin desenfoque: sombra desplazada translúcida".into(),
            });
        }
    }
    let fondo = estilo
        .get("background")
        .or_else(|| estilo.get("background-color"));
    let es_media = matches!(nodo.tag.as_str(), "img" | "video");
    if es_media {
        let src = nodo.attrs.get("src").cloned().unwrap_or_default();
        if src.starts_with("http://") || src.starts_with("https://") {
            ctx.inv.push(EntradaInventario {
                elemento: id.clone(),
                destino: Destino::Abstiene,
                motivo: format!("media externa no se descarga: {src}"),
            });
        } else {
            ctx.inv.push(EntradaInventario {
                elemento: id.clone(),
                destino: Destino::Transforma,
                motivo: format!(
                    "<{}> es hueco de video del editor ({}): compone el material de la secuencia",
                    nodo.tag,
                    if src.is_empty() { "sin src" } else { &src }
                ),
            });
        }
        capas_el.push(capa_simple(
            &format!("html:{id}:media"),
            start,
            end,
            forma.clone(),
            Paint::Video,
            sx.clone(),
            sy.clone(),
            sw.clone(),
            sh.clone(),
            srot.clone(),
            sop.clone(),
            Blend::Normal,
        ));
    } else if let Some(fondo) = fondo {
        match parsear_paint(fondo) {
            Some((paint, alfa, aprox)) => {
                if aprox {
                    ctx.inv.push(EntradaInventario {
                        elemento: id.clone(),
                        destino: Destino::Transforma,
                        motivo: "degradado aproximado a dos paradas".into(),
                    });
                }
                if es_raiz {
                    if let Paint::Solid { rgb } = paint {
                        ctx.fondo_raiz = rgb;
                    }
                }
                capas_el.push(capa_simple(
                    &format!("html:{id}:fondo"),
                    start,
                    end,
                    forma.clone(),
                    paint,
                    sx.clone(),
                    sy.clone(),
                    sw.clone(),
                    sh.clone(),
                    srot.clone(),
                    escalar_op(sop.clone(), alfa),
                    Blend::Normal,
                ));
            }
            None => ctx.inv.push(EntradaInventario {
                elemento: id.clone(),
                destino: Destino::Abstiene,
                motivo: format!("fondo no parseable: {fondo}"),
            }),
        }
    }
    if let Some(borde) = estilo.get("border") {
        let partes: Vec<&str> = borde.split_whitespace().collect();
        let grosor = partes
            .iter()
            .find_map(|p| longitud(p, rect[2], ctx.comp, fuente))
            .unwrap_or(1.);
        if let Some((rgb, alfa)) = partes.iter().find_map(|p| parsear_color(p)) {
            let g = (grosor / ctx.comp[1]) as f32;
            capas_el.push(capa_simple(
                &format!("html:{id}:borde"),
                start,
                end,
                forma.clone(),
                Paint::Solid { rgb },
                sx.clone(),
                sy.clone(),
                sumar(sw.clone(), 2. * g),
                sumar(sh.clone(), 2. * g),
                srot.clone(),
                escalar_op(sop.clone(), alfa),
                Blend::Normal,
            ));
            // El borde va detrás del fondo: se reordena al insertar.
            let borde_capa = capas_el.pop().unwrap();
            capas_el.insert(0, borde_capa);
        }
    }
    if es_texto {
        let (rgb, alfa) = estilo
            .get("color")
            .and_then(|c| parsear_color(c))
            .unwrap_or(([1.; 3], 1.));
        let lum = |c: [f32; 3]| 0.2126 * c[0] as f64 + 0.7152 * c[1] as f64 + 0.0722 * c[2] as f64;
        // Fondo declarado del propio elemento si lo hay; si no, el de la raíz.
        let fondo_propio = fondo
            .and_then(|f| parsear_paint(f))
            .and_then(|(p, _, _)| match p {
                Paint::Solid { rgb } => Some(rgb),
                Paint::Linear { from, .. } => Some(from),
                _ => None,
            });
        let (l1, l2) = (lum(rgb), lum(fondo_propio.unwrap_or(ctx.fondo_raiz)));
        let contraste = (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05);
        ctx.contraste_min = ctx.contraste_min.min(contraste);
        let alineacion = estilo
            .get("text-align")
            .map(|s| s.as_str())
            .unwrap_or("left");
        let alto_letra = (fuente / ctx.comp[1]) as f32;
        for (i, linea) in lineas.iter().enumerate() {
            let ancho_linea = ancho_texto(linea, alto_letra);
            let cx_u = match alineacion {
                "center" => centro_u[0],
                "right" => {
                    centro_u[0] + tam_u[0] / 2. - ancho_linea / 2. - (padding / ctx.comp[1]) as f32
                }
                _ => {
                    centro_u[0] - tam_u[0] / 2. + ancho_linea / 2. + (padding / ctx.comp[1]) as f32
                }
            };
            let cy_px = rect[1] + padding + fuente * 0.625 + i as f64 * fuente * 1.25;
            let cy_u = (cy_px / ctx.comp[1] - 0.5) as f32;
            // Texto sigue x/y/opacidad animados del elemento.
            let tx = desplazar(sx.clone(), cx_u - centro_u[0]);
            let ty = desplazar(sy.clone(), cy_u - centro_u[1]);
            match capa_texto(
                &format!("html:{id}:texto{i}"),
                linea,
                tx,
                ty,
                alto_letra,
                rgb,
                (alto_letra * 0.09).clamp(0.001, 0.04),
                start,
                end,
                escalar_op(sop.clone(), alfa),
                Blend::Normal,
            ) {
                Ok(mut capa) => {
                    capa.rotation = srot.clone();
                    capas_el.push(capa);
                }
                Err(e) => ctx.inv.push(EntradaInventario {
                    elemento: id.clone(),
                    destino: Destino::Abstiene,
                    motivo: e,
                }),
            }
        }
        ctx.inv.push(EntradaInventario {
            elemento: id.clone(),
            destino: Destino::Transforma,
            motivo: "texto en fuente de trazo propia de EdiT".into(),
        });
    }
    for capa in capas_el {
        el.capas.push(ctx.capas.len());
        ctx.capas.push(capa);
    }
    ctx.inv.push(EntradaInventario {
        elemento: id.clone(),
        destino: Destino::Conserva,
        motivo: format!(
            "<{}> {}x{} en ({:.0},{:.0}), cuadros {start}..{end}, pista {z}",
            nodo.tag, rect[2] as i64, rect[3] as i64, rect[0], rect[1]
        ),
    });
    ctx.elementos.push(el);
    // Hijos en flujo / flex dentro del rect con padding.
    let interior = [
        rect[0] + padding,
        rect[1] + padding,
        (rect[2] - 2. * padding).max(0.),
        (rect[3] - 2. * padding).max(0.),
    ];
    let flex = estilo.get("display").map(|s| s.as_str()) == Some("flex");
    let fila = estilo.get("flex-direction").map(|s| s.as_str()) != Some("column");
    let gap = estilo
        .get("gap")
        .and_then(|v| longitud(v.split_whitespace().next()?, interior[2], ctx.comp, fuente))
        .unwrap_or(0.);
    let mut cursor = [interior[0], interior[1]];
    let mut ancestros_hijos: Vec<&Nodo> = ancestros.to_vec();
    ancestros_hijos.push(nodo);
    for hijo in &nodo.hijos {
        if matches!(
            hijo.tag.as_str(),
            "head" | "style" | "meta" | "link" | "title"
        ) {
            procesar(ctx, hijo, &ancestros_hijos, interior, start, end, false)?;
            continue;
        }
        let estilo_hijo = estilo_de(hijo, &ancestros_hijos, ctx.hoja);
        let absoluto = estilo_hijo.get("position").map(|s| s.as_str()) == Some("absolute");
        let base = if absoluto {
            interior
        } else if flex && fila {
            [
                cursor[0],
                interior[1],
                interior[2] - (cursor[0] - interior[0]),
                interior[3],
            ]
        } else {
            [
                interior[0],
                cursor[1],
                interior[2],
                interior[3] - (cursor[1] - interior[1]),
            ]
        };
        let rect_hijo = procesar(ctx, hijo, &ancestros_hijos, base, start, end, false)?;
        if !absoluto {
            if flex && fila {
                cursor[0] += rect_hijo[2] + gap;
            } else {
                cursor[1] += rect_hijo[3] + gap;
            }
        }
    }
    Ok(rect)
}

fn envolver(texto: &str, ancho_px: f64, fuente: f64) -> Vec<String> {
    // Avance de la fuente propia: 0.82 · alto por carácter.
    let por_caracter = 0.82 * fuente;
    let max = ((ancho_px.max(por_caracter)) / por_caracter)
        .floor()
        .max(1.) as usize;
    let mut lineas = Vec::new();
    let mut actual = String::new();
    for palabra in texto.split_whitespace() {
        if !actual.is_empty() && actual.chars().count() + 1 + palabra.chars().count() > max {
            lineas.push(actual.clone());
            actual.clear();
        }
        if !actual.is_empty() {
            actual.push(' ');
        }
        actual.push_str(palabra);
    }
    if !actual.is_empty() {
        lineas.push(actual);
    }
    if lineas.is_empty() {
        lineas.push(texto.to_string());
    }
    lineas
}

fn desplazar(s: Scalar, d: f32) -> Scalar {
    match s {
        Scalar::Constant(v) => Scalar::Constant(v + d),
        Scalar::Animated(claves) => Scalar::Animated(
            claves
                .into_iter()
                .map(|k| Key {
                    value: k.value + d,
                    ..k
                })
                .collect(),
        ),
    }
}
fn sumar(s: Scalar, d: f32) -> Scalar {
    desplazar(s, d)
}
fn escalar_op(s: Scalar, f: f32) -> Scalar {
    match s {
        Scalar::Constant(v) => Scalar::Constant((v * f).clamp(0., 1.)),
        Scalar::Animated(claves) => Scalar::Animated(
            claves
                .into_iter()
                .map(|k| Key {
                    value: (k.value * f).clamp(0., 1.),
                    ..k
                })
                .collect(),
        ),
    }
}

fn parsear_animacion(
    ctx: &mut Contexto,
    _nodo: &Nodo,
    estilo: &BTreeMap<String, String>,
    id: &str,
) -> Option<Animacion> {
    let mut nombre = estilo.get("animation-name").cloned();
    let mut dur = estilo
        .get("animation-duration")
        .and_then(|v| segundos(v, ctx.fps));
    let mut retraso = estilo
        .get("animation-delay")
        .and_then(|v| segundos(v, ctx.fps))
        .unwrap_or(0.);
    let mut timing = estilo.get("animation-timing-function").cloned();
    let mut repite =
        estilo.get("animation-iteration-count").map(|s| s.as_str()) == Some("infinite");
    let mut relleno = estilo
        .get("animation-fill-mode")
        .cloned()
        .unwrap_or_else(|| "both".into());
    if let Some(corta) = estilo.get("animation") {
        for token in corta.split_whitespace() {
            let t = token.trim_end_matches(',');
            if t.ends_with('s') && t[..t.len() - 1].parse::<f64>().is_ok() {
                if dur.is_none() {
                    dur = segundos(t, ctx.fps);
                } else {
                    retraso = segundos(t, ctx.fps).unwrap_or(0.);
                }
            } else if matches!(
                t,
                "ease" | "linear" | "ease-in" | "ease-out" | "ease-in-out"
            ) || t.starts_with("cubic-bezier")
            {
                timing = Some(t.to_string());
            } else if t == "infinite" {
                repite = true;
            } else if matches!(t, "both" | "forwards" | "backwards" | "none") {
                relleno = t.to_string();
            } else if nombre.is_none() {
                nombre = Some(t.to_string());
            }
        }
    }
    let nombre = nombre?;
    let Some(claves_css) = ctx.hoja.keyframes.get(&nombre) else {
        ctx.inv.push(EntradaInventario {
            elemento: id.into(),
            destino: Destino::Abstiene,
            motivo: format!("animación «{nombre}» sin @keyframes"),
        });
        return None;
    };
    let mut claves = Vec::new();
    for (u, decls) in claves_css {
        let mut est = EstiloAnim {
            escala: 1.,
            ..Default::default()
        };
        for (k, v) in decls {
            match k.as_str() {
                "opacity" => est.opacidad = v.parse::<f64>().ok(),
                "transform" => {
                    let t = parsear_transform(v, ctx.comp, 16.);
                    est.dx = t.dx;
                    est.dy = t.dy;
                    est.escala = t.escala;
                    est.rot = t.rot;
                    est.tiene_transform = true;
                }
                otro => ctx.inv.push(EntradaInventario {
                    elemento: id.into(),
                    destino: Destino::Abstiene,
                    motivo: format!("@keyframes {nombre}: propiedad no soportada {otro}"),
                }),
            }
        }
        claves.push((*u, est));
    }
    let bezier = match timing.as_deref() {
        Some("linear") => [0., 0., 1., 1.],
        Some("ease-in") => [0.42, 0., 1., 1.],
        Some("ease-out") => [0., 0., 0.58, 1.],
        Some("ease-in-out") => [0.42, 0., 0.58, 1.],
        Some(t) if t.starts_with("cubic-bezier(") => {
            let nums: Vec<f32> = t
                .trim_start_matches("cubic-bezier(")
                .trim_end_matches(')')
                .split(',')
                .filter_map(|p| p.trim().parse().ok())
                .collect();
            if nums.len() == 4 {
                [nums[0], nums[1], nums[2], nums[3]]
            } else {
                [0.25, 0.1, 0.25, 1.]
            }
        }
        _ => [0.25, 0.1, 0.25, 1.],
    };
    Some(Animacion {
        dur_frames: dur.unwrap_or(ctx.fps as f64).max(1.),
        retraso_frames: retraso,
        bezier,
        repite,
        relleno,
        claves,
    })
}

// ------------------------------------------------------------ plantillas
fn escapar(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Plantilla anuncio vertical tipo reel (hook → producto →
/// beneficios → llamada) como HTML declarativo compilable.
pub fn plantilla_anuncio_html(marca: &str, beneficios: &[&str], llamada: &str) -> String {
    let tarjetas: String = beneficios
        .iter()
        .take(3)
        .enumerate()
        .map(|(i, b)| {
            format!(
                "<div class=\"beneficio\" data-start=\"{:.1}\" data-duration=\"6\" data-track-index=\"3\" style=\"top:{}px\">{}</div>",
                3.0 + i as f64 * 0.4,
                1180 + i * 150,
                escapar(b)
            )
        })
        .collect();
    format!(
        r##"<!doctype html><html><head><style>
@keyframes entra {{ from {{ opacity:0; transform:translateY(80px) scale(0.92); }} to {{ opacity:1; transform:translateY(0px) scale(1); }} }}
@keyframes pulso {{ 0% {{ transform:scale(1); }} 50% {{ transform:scale(1.06); }} 100% {{ transform:scale(1); }} }}
.fondo {{ position:absolute; left:0px; top:0px; width:1080px; height:1920px; background:linear-gradient(160deg,#101736,#3b1d5e); }}
.marca {{ position:absolute; left:90px; top:180px; width:900px; height:220px; color:#ffffff; font-size:150px; text-align:center; animation:entra 0.7s ease-out both; }}
.producto {{ position:absolute; left:240px; top:480px; width:600px; height:620px; border-radius:48px; background:linear-gradient(200deg,#f5b921,#e2543e); animation:entra 0.9s ease-out 0.4s both; }}
.beneficio {{ position:absolute; left:140px; width:800px; height:120px; border-radius:36px; background:rgba(255,255,255,0.92); color:#141a33; font-size:58px; text-align:center; padding:28px; animation:entra 0.6s ease-out both; }}
.llamada {{ position:absolute; left:240px; top:1680px; width:600px; height:140px; border-radius:70px; background:#22c55e; color:#ffffff; font-size:72px; text-align:center; padding:30px; animation:pulso 1s ease-in-out infinite; }}
</style></head><body>
<div data-composition-id="anuncio" data-width="1080" data-height="1920" data-fps="30" data-duration="10">
<div class="fondo" data-track-index="0"></div>
<h1 class="marca" data-start="0" data-duration="10" data-track-index="2">{marca}</h1>
<div class="producto" data-start="0.4" data-duration="9.6" data-track-index="1"></div>
{tarjetas}
<button class="llamada" data-start="6.5" data-duration="3.5" data-track-index="4">{llamada}</button>
</div></body></html>"##,
        marca = escapar(marca),
        llamada = escapar(llamada)
    )
}

/// Plantilla mapa tipo reel (buscador que teclea por fases, ruta,
/// pin, tarjetas UI y lema) como HTML declarativo compilable.
pub fn plantilla_mapa_html(destino: &str, lema: &str, tarjetas: &[&str]) -> String {
    let tarjetas_html: String = tarjetas
        .iter()
        .take(3)
        .enumerate()
        .map(|(i, t)| {
            format!(
                "<div class=\"tarjeta\" data-start=\"{:.1}\" data-duration=\"6\" data-track-index=\"4\" style=\"top:{}px;left:{}px\">{}</div>",
                5.0 + i as f64 * 0.5,
                1050 + i * 170,
                90 + i * 60,
                escapar(t)
            )
        })
        .collect();
    format!(
        r##"<!doctype html><html><head><style>
@keyframes cae {{ 0% {{ opacity:0; transform:translateY(-260px); }} 70% {{ opacity:1; transform:translateY(24px); }} 100% {{ opacity:1; transform:translateY(0px); }} }}
@keyframes entra {{ from {{ opacity:0; transform:translateY(70px); }} to {{ opacity:1; transform:translateY(0px); }} }}
@keyframes crece {{ from {{ transform:scaleX(0.05); opacity:0.4; }} to {{ transform:scaleX(1); opacity:1; }} }}
.mapa {{ position:absolute; left:0px; top:0px; width:1080px; height:1920px; background:linear-gradient(150deg,#0b1226,#16324f); }}
.buscador {{ position:absolute; left:90px; top:150px; width:900px; height:130px; border-radius:65px; background:#ffffff; color:#141a33; font-size:64px; text-align:center; padding:30px; animation:entra 0.6s ease-out both; }}
.ruta {{ position:absolute; left:180px; top:760px; width:720px; height:36px; border-radius:18px; background:#22d3ee; animation:crece 2.2s ease-in-out 1.2s both; }}
.pin {{ position:absolute; left:450px; top:430px; width:180px; height:180px; border-radius:90px; background:#f43f5e; animation:cae 0.9s ease-out 2.8s both; }}
.tarjeta {{ position:absolute; width:760px; height:130px; border-radius:32px; background:rgba(255,255,255,0.94); color:#141a33; font-size:56px; text-align:center; padding:32px; box-shadow:18px 24px 0px rgba(0,0,0,0.35); animation:entra 0.6s ease-out both; }}
.lema {{ position:absolute; left:90px; top:1640px; width:900px; height:180px; color:#ffffff; font-size:92px; text-align:center; animation:entra 0.8s ease-out both; }}
</style></head><body>
<div data-composition-id="mapa" data-width="1080" data-height="1920" data-fps="30" data-duration="12">
<div class="mapa" data-track-index="0"></div>
<div class="buscador" data-start="0" data-duration="12" data-track-index="5">{destino}</div>
<div class="ruta" data-start="1.2" data-duration="10.8" data-track-index="2"></div>
<div class="pin" data-start="2.8" data-duration="9.2" data-track-index="3"></div>
{tarjetas}
<h2 class="lema" data-start="8" data-duration="4" data-track-index="5">{lema}</h2>
</div></body></html>"##,
        destino = escapar(destino),
        lema = escapar(lema),
        tarjetas = tarjetas_html
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const EJEMPLO: &str = r##"<html><head><style>
      @keyframes entra { from {opacity:0; transform:translateY(60px);} to {opacity:1; transform:translateY(0px);} }
      .fondo{position:absolute;left:0;top:0;width:540px;height:960px;background:#101736;}
      .titulo{position:absolute;left:45px;top:120px;width:450px;height:110px;color:#fff;font-size:72px;text-align:center;animation:entra 1s ease-out both;}
      .tarjeta{position:absolute;left:70px;top:560px;width:400px;height:150px;border-radius:30px;background:linear-gradient(90deg,#f5b921,#e2543e);animation:entra 0.8s ease-out 0.5s both;}
    </style></head><body>
    <div data-composition-id="x" data-width="540" data-height="960" data-fps="30" data-duration="4">
      <div class="fondo" data-track-index="0"></div>
      <h1 class="titulo" data-start="0" data-duration="4" data-track-index="2">Hola EdiT</h1>
      <div class="tarjeta" data-start="0.5" data-duration="3.5" data-track-index="1"></div>
    </div></body></html>"##;

    #[test]
    fn compila_timeline_y_seek_puro() {
        let c = compilar(EJEMPLO, 1080, 1920, 30, 10.).unwrap();
        assert_eq!((c.ancho, c.alto, c.duracion_frames), (540, 960, 120));
        assert!(c.abstenciones().is_empty(), "{:?}", c.inventario);
        // Seek en cualquier orden: mismo estado.
        let a = c.estado_en(90);
        let _ = c.estado_en(0);
        let _ = c.estado_en(119);
        assert_eq!(a, c.estado_en(90));
        let titulo = a.iter().find(|e| e.opacidad > 0.99).unwrap();
        assert!(titulo.visible);
        // Al inicio la tarjeta aún no entra (data-start 0.5 s).
        let ini = c.estado_en(0);
        assert!(ini.iter().any(|e| !e.visible));
        // Composición por fotograma determinista y con contenido.
        let f1 = c.componer(90, 54, 96, [0., 0., 0., 1.]);
        let f2 = c.componer(90, 54, 96, [0., 0., 0., 1.]);
        assert_eq!(f1, f2);
        assert!(f1.iter().any(|p| p[0] > 0.2), "tarjeta visible");
        // Paridad SDR con la escena motion.
        let prep = c.escena.prepare(90);
        assert_eq!(
            f1[48 * 54 + 27],
            prep.pixel(27, 48, 54, 96, [0., 0., 0., 1.])
        );
    }

    #[test]
    fn hdr_sin_recorte_y_blanco_referencia() {
        let html = EJEMPLO.replace(
            "class=\"tarjeta\"",
            "class=\"tarjeta\" data-hdr-nits=\"1000\"",
        );
        let c = compilar(&html, 540, 960, 30, 4.).unwrap();
        assert!((c.informe().factor_hdr_max - 1000. / 203.).abs() < 0.01);
        let f = c.componer(90, 54, 96, [0., 0., 0., 1.]);
        let max = f
            .iter()
            .flat_map(|p| p[..3].iter().copied())
            .fold(0f32, f32::max);
        assert!(max > 1.5, "HDR supera 1 sin recorte: {max}");
    }

    #[test]
    fn inventario_abstiene_sin_silencio() {
        let html = r#"<div data-composition-id="x" data-width="320" data-height="568" data-fps="30" data-duration="2">
          <script>alert(1)</script>
          <div style="position:absolute;left:0;top:0;width:100px;height:100px;background:#f00;filter:blur(4px)"></div>
          <img src="https://ejemplo.invalid/foto.png" style="position:absolute;left:0;top:200px;width:100px;height:100px">
        </div>"#;
        let c = compilar(html, 320, 568, 30, 2.).unwrap();
        let motivos: Vec<&str> = c.abstenciones().iter().map(|e| e.motivo.as_str()).collect();
        assert!(
            motivos.iter().any(|m| m.contains("JavaScript")),
            "{motivos:?}"
        );
        assert!(motivos.iter().any(|m| m.contains("filter")), "{motivos:?}");
        assert!(motivos.iter().any(|m| m.contains("externa")), "{motivos:?}");
    }

    #[test]
    fn flex_y_flujo() {
        let html = r##"<style>.col{position:absolute;left:0;top:0;width:400px;height:800px;background:#111;display:flex;flex-direction:column;gap:20px;padding:40px}
        .a{width:320px;height:100px;background:#f00}.b{width:320px;height:100px;background:#0f0}</style>
        <div data-composition-id="x" data-width="400" data-height="800" data-fps="30" data-duration="2">
        <div class="col"><div class="a"></div><div class="b"></div></div></div>"##;
        let c = compilar(html, 400, 800, 30, 2.).unwrap();
        let estados = c.estado_en(0);
        let centros: Vec<f64> = estados.iter().map(|e| e.centro[1]).collect();
        assert!(centros.iter().any(|y| (*y - 90.).abs() < 1.), "{centros:?}");
        assert!(
            centros.iter().any(|y| (*y - 210.).abs() < 1.),
            "{centros:?}"
        );
    }

    #[test]
    fn plantillas_anuncio_y_mapa_compilan() {
        for html in [
            plantilla_anuncio_html("EdiT", &["Rapido", "Sin IA", "Profesional"], "Pruébalo"),
            plantilla_mapa_html(
                "Casa de Karen",
                "Never miss a turn",
                &["12 min", "Ruta directa"],
            ),
        ] {
            let c = compilar(&html, 1080, 1920, 30, 10.).unwrap();
            assert!(c.abstenciones().is_empty(), "{:?}", c.abstenciones());
            let informe = c.informe();
            assert!(
                informe.capas >= 6 && informe.contraste_min > 1.5,
                "{informe:?}"
            );
            let f = c.componer(informe.duracion_frames - 30, 54, 96, [0., 0., 0., 1.]);
            assert!(f.iter().any(|p| p[0] + p[1] + p[2] > 0.3));
        }
    }
}
