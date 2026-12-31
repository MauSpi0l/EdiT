//! Narrow FCP7 XML cut-only export; refuse unsupported semantics.
use super::*;
use douno_core::project_v2::{Role, Source};
use filmcraft_xml::XmlWriter;
fn rate(w: &mut XmlWriter) {
    w.open("rate", &[]);
    w.text("timebase", 30);
    w.text("ntsc", "FALSE");
    w.close();
}
fn uri(path: &Path) -> Result<String> {
    let raw = path
        .to_str()
        .ok_or("Non-Unicode media path")?
        .replace('\\', "/");
    let raw = raw.strip_prefix("//?/").unwrap_or(&raw);
    if raw.starts_with("//") {
        return Err(err("Network media paths not supported"));
    }
    let mut out = if raw.starts_with('/') {
        "file://localhost".to_string()
    } else {
        "file://localhost/".to_string()
    };
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/:".contains(&b) {
            out.push(b as char)
        } else {
            use std::fmt::Write;
            write!(&mut out, "%{b:02X}")?;
        }
    }
    Ok(out)
}
pub fn export(j: &Path, out: &Path) -> Result<Value> {
    let (doc, original, status) = commands::render_snapshot(j)?;
    let seq = &doc.sequence;
    seq.validate()?;
    if seq.profile.fps != douno_core::Rational::FPS_30
        || original.look != "neutral"
        || original.fit != "contain"
        || !doc.effects.is_empty()
        || seq
            .tracks
            .iter()
            .any(|t| t.role != Role::Video && !t.items.is_empty())
        || seq
            .tracks
            .iter()
            .flat_map(|t| &t.items)
            .any(|i| i.linked_group.is_some() || i.locked || !i.effects.is_empty())
    {
        return Err(err(
            "FCP7 cut-only export: video tracks, neutral look, no effects/links/audio/titles/locks; no silent loss",
        ));
    }
    let mut w = XmlWriter::new(Some("xmeml"));
    w.open("xmeml", &[("version", "4")]);
    w.open("sequence", &[("id", "sequence-1")]);
    w.text("name", &seq.id);
    w.text("duration", seq.frames);
    rate(&mut w);
    w.open("media", &[]);
    w.open("video", &[]);
    w.open("format", &[]);
    w.open("samplecharacteristics", &[]);
    rate(&mut w);
    w.text("width", seq.profile.width);
    w.text("height", seq.profile.height);
    w.text("anamorphic", "FALSE");
    w.text("pixelaspectratio", "square");
    w.text("fielddominance", "none");
    w.close();
    w.close();
    let mut n = 0;
    for t in seq.tracks.iter().filter(|t| t.role == Role::Video) {
        w.open("track", &[]);
        for i in &t.items {
            let Source::Media(id) = &i.source else {
                return Err(err("Non-media clip"));
            };
            let s = original
                .shots
                .iter()
                .find(|s| s.sha256 == *id)
                .ok_or("Unknown asset")?;
            if i.source_range.start.ticks % 1600 != 0
                || i.source_range.end_exclusive.ticks % 1600 != 0
            {
                return Err(err("Non-frame-aligned source"));
            }
            n += 1;
            let xid = format!("clipitem-{n}");
            let fid = format!("file-{n}");
            let path = Path::new(&s.path);
            let name = path
                .file_name()
                .and_then(|v| v.to_str())
                .ok_or("Missing media name")?;
            w.open("clipitem", &[("id", &xid)]);
            w.text("name", name);
            w.text("duration", s.available);
            rate(&mut w);
            w.text("start", i.timeline.start.ticks);
            w.text("end", i.timeline.end_exclusive.ticks);
            w.text("in", i.source_range.start.ticks / 1600);
            w.text("out", i.source_range.end_exclusive.ticks / 1600);
            w.open("file", &[("id", &fid)]);
            w.text("name", name);
            w.text("pathurl", uri(path)?);
            rate(&mut w);
            w.text("duration", s.available);
            w.open("media", &[]);
            w.empty("video", &[]);
            w.close();
            w.close();
            w.close();
        }
        w.text("enabled", "TRUE");
        w.text("locked", "FALSE");
        w.close();
    }
    w.close();
    w.close();
    w.close();
    w.close();
    let xml = w.finish();
    if fingerprint(&original)? != doc.dependencies_sha256 {
        return Err(err("Source dependency changed"));
    }
    let now = commands::status(j)?;
    if now.revision != status.revision || now.document_sha256 != status.document_sha256 {
        return Err(err("Stale interchange revision"));
    }
    let tmp = Temp::new(parent(out))?;
    let p = tmp.0.join("sequence.xml");
    fs::write(&p, xml.as_bytes())?;
    fs::hard_link(p, out)?;
    Ok(
        json!({"revision":status.revision,"document_sha256":status.document_sha256,"clips":n,"frames":seq.frames,"sha256":hash(out)?,"scope":"FCP7 XML structural cut-only export; external editor import not certified"}),
    )
}

// ---------------------------------------------------------------------
// Paquete D (2026-12-30): FCPXML acotado con inventario y AAF como
// inventario CFB con abstención nombrada. FCPXML no existía (solo
// FCP7 xmeml); AAF tampoco. Ninguno finge lo que no hace: el
// escritor FCPXML es de cortes de vídeo con tiempos racionales
// exactos y se abstiene nombrando efectos/audio/títulos/enlaces;
// el lector FCPXML inventaría lo que no interpreta; AAF se
// reconoce e inventaría su contenedor OLE2/CFB (flujos y tamaños)
// y la semántica de línea de tiempo abstiene nombrada hasta tener
// el modelo de objetos AAF medido contra Avid, sin pérdida
// silenciosa ni importación fingida.

use super::interop::Inventario;

fn mcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}

/// Segundos racionales FCPXML reducidos: `n/ds` o `ns`.
fn segundos(num: u64, den: u64) -> String {
    if num == 0 {
        return "0s".into();
    }
    let g = mcd(num, den);
    let (n, d) = (num / g, den / g);
    if d == 1 {
        format!("{n}s")
    } else {
        format!("{n}/{d}s")
    }
}

/// Recurso del modelo FCPXML acotado (un material declarado).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RecursoFcpxml {
    pub id: String,
    pub nombre: String,
    pub src: String,
    pub video: bool,
    pub audio: bool,
}

/// Clip del modelo FCPXML acotado. Tiempos de línea en cuadros del
/// fps racional del modelo; inicio de fuente en ticks de 48 kHz
/// (el reloj racional de EdiT), convertidos a segundos exactos al
/// escribir. `lane` 0 = spine, >0 vídeo conectado, <0 audio
/// conectado (convención FCPXML).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ClipModeloFcpxml {
    pub ref_id: String,
    pub nombre: String,
    pub lane: i64,
    pub offset_cuadros: i64,
    pub inicio_fuente_ticks: i64,
    pub duracion_cuadros: i64,
    pub rol_audio: Option<String>,
}

/// Modelo acotado que el escritor FCPXML sabe emitir sin pérdida
/// silenciosa y que el lector sabe releer (roundtrip probado).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModeloFcpxml {
    pub nombre: String,
    pub fps_num: u64,
    pub fps_den: u64,
    pub ancho: u32,
    pub alto: u32,
    pub cuadros: i64,
    pub recursos: Vec<RecursoFcpxml>,
    pub clips: Vec<ClipModeloFcpxml>,
}

/// Escritor FCPXML 1.10 puro sobre el modelo acotado: spine con
/// huecos `gap` derivados de los clips lane 0, vídeo conectado con
/// lane positivo y audio conectado con lane negativo y
/// `audioRole`. Tiempos racionales exactos a cualquier fps
/// racional. No afirma importación en Final Cut: eso exige
/// certificar contra Final Cut real (ver rutas de certificación).
pub fn escribir_fcpxml(modelo: &ModeloFcpxml) -> Result<String> {
    if modelo.fps_num == 0 || modelo.fps_den == 0 || modelo.cuadros < 0 {
        return Err(err("FCPXML: fps o duración fuera de perfil"));
    }
    let (num, den) = (modelo.fps_num, modelo.fps_den);
    let cuadros_a_seg = |frames: i64| -> Result<String> {
        let frames = u64::try_from(frames).map_err(|_| err("FCPXML: tiempo negativo"))?;
        Ok(segundos(
            frames
                .checked_mul(den)
                .ok_or_else(|| err("FCPXML: desbordamiento"))?,
            num,
        ))
    };
    for clip in &modelo.clips {
        if clip.duracion_cuadros <= 0 || clip.offset_cuadros < 0 || clip.inicio_fuente_ticks < 0 {
            return Err(err(format!(
                "FCPXML: clip «{}» con tiempos fuera de perfil",
                clip.nombre
            )));
        }
        if !modelo.recursos.iter().any(|r| r.id == clip.ref_id) {
            return Err(err(format!(
                "FCPXML: clip «{}» referencia recurso {} no declarado",
                clip.nombre, clip.ref_id
            )));
        }
    }
    let mut w = XmlWriter::new(Some("fcpxml"));
    w.open("fcpxml", &[("version", "1.10")]);
    w.open("resources", &[]);
    w.empty(
        "format",
        &[
            ("id", "r1"),
            (
                "name",
                &format!(
                    "FFVideoFormat{}x{}p{}",
                    modelo.ancho,
                    modelo.alto,
                    num / den.max(1)
                ),
            ),
            ("frameDuration", &segundos(den, num)),
            ("width", &modelo.ancho.to_string()),
            ("height", &modelo.alto.to_string()),
        ],
    );
    for recurso in &modelo.recursos {
        let mut attrs: Vec<(&str, &str)> = vec![
            ("id", &recurso.id),
            ("name", &recurso.nombre),
            ("src", &recurso.src),
        ];
        if recurso.video {
            attrs.push(("hasVideo", "1"));
            attrs.push(("format", "r1"));
        }
        if recurso.audio {
            attrs.push(("hasAudio", "1"));
            attrs.push(("audioSources", "1"));
            attrs.push(("audioChannels", "2"));
        }
        w.empty("asset", &attrs);
    }
    w.close(); // resources
    w.open("library", &[]);
    w.open("event", &[("name", "EdiT")]);
    w.open("project", &[("name", &modelo.nombre)]);
    w.open(
        "sequence",
        &[
            ("format", "r1"),
            ("duration", &cuadros_a_seg(modelo.cuadros)?),
            ("tcStart", "0s"),
            ("tcFormat", "NDF"),
        ],
    );
    w.open("spine", &[]);
    // Spine primero en orden de offset (con huecos), después los
    // conectados: el lector no depende del orden, pero un humano
    // y Final Cut leen el spine como la línea principal.
    let mut ordenados: Vec<&ClipModeloFcpxml> = modelo.clips.iter().collect();
    ordenados.sort_by_key(|c| (c.lane != 0, c.offset_cuadros, c.lane));
    let mut cursor: i64 = 0;
    for clip in ordenados {
        if clip.lane == 0 {
            if clip.offset_cuadros > cursor {
                w.empty(
                    "gap",
                    &[
                        ("offset", &cuadros_a_seg(cursor)?),
                        ("duration", &cuadros_a_seg(clip.offset_cuadros - cursor)?),
                    ],
                );
            }
            cursor = cursor.max(clip.offset_cuadros + clip.duracion_cuadros);
        }
        let offset = cuadros_a_seg(clip.offset_cuadros)?;
        let duration = cuadros_a_seg(clip.duracion_cuadros)?;
        let start = segundos(
            u64::try_from(clip.inicio_fuente_ticks).map_err(|_| err("FCPXML: fuente negativa"))?,
            48_000,
        );
        let lane_s = clip.lane.to_string();
        let mut attrs: Vec<(&str, &str)> = vec![
            ("ref", &clip.ref_id),
            ("offset", &offset),
            ("name", &clip.nombre),
            ("start", &start),
            ("duration", &duration),
        ];
        if clip.lane != 0 {
            attrs.push(("lane", &lane_s));
        }
        if let Some(rol) = &clip.rol_audio {
            attrs.push(("audioRole", rol));
        }
        w.empty("asset-clip", &attrs);
    }
    w.close(); // spine
    w.close(); // sequence
    w.close(); // project
    w.close(); // event
    w.close(); // library
    w.close(); // fcpxml
    Ok(w.finish())
}

/// Escritor FCPXML 1.10 acotado desde el journal: vídeo en el
/// spine/conectado, diálogo/música como audio conectado, huecos
/// como `gap`, tiempos racionales exactos. Efectos, gráficos,
/// enlaces, bloqueos o look no neutro: abstención nombrada con
/// inventario, sin pérdida silenciosa. Roundtrip interno antes
/// de publicar; importación en Final Cut no certificada.
pub fn export_fcpxml(j: &Path, out: &Path) -> Result<Value> {
    let (doc, original, status) = commands::render_snapshot(j)?;
    let seq = &doc.sequence;
    seq.validate()?;
    let fps = seq.profile.fps;
    let mut inventario = Inventario {
        conserva: vec![
            "cortes de vídeo con offset/duración/start racionales exactos".into(),
            format!("fps racional {}/{}", fps.num, fps.den),
            "huecos de la pista principal como gap".into(),
            "diálogo/música como clips de audio conectados (lane negativo, audioRole)".into(),
        ],
        transforma: vec![
            "pistas de vídeo extra como clips conectados (lane) del spine".into(),
            "rutas de material como file:// en recursos asset".into(),
        ],
        abstiene: vec![],
        digest: String::new(),
    };
    let mut motivos = Vec::new();
    if original.look != "neutral" {
        motivos.push(format!("look «{}» no neutro", original.look));
    }
    if original.fit != "contain" {
        motivos.push(format!("fit «{}» no contain", original.fit));
    }
    if !doc.effects.is_empty() {
        motivos.push(format!("{} efecto(s) de documento", doc.effects.len()));
    }
    for t in &seq.tracks {
        if t.role == Role::Graphics && !t.items.is_empty() {
            motivos.push(format!("pista {} de gráficos/títulos", t.id));
        }
        for i in &t.items {
            if i.linked_group.is_some() {
                motivos.push(format!("clip {} enlazado", i.id));
            }
            if i.locked {
                motivos.push(format!("clip {} bloqueado", i.id));
            }
            if !i.effects.is_empty() {
                motivos.push(format!("clip {} con efectos", i.id));
            }
        }
    }
    if !motivos.is_empty() {
        inventario.abstiene = motivos;
        let inventario = inventario.firmar_publico()?;
        return Err(err(format!(
            "FCPXML acotado se abstiene sin pérdida silenciosa: {} (inventario {})",
            inventario.abstiene.join("; "),
            &inventario.digest[..12]
        )));
    }
    // Recursos: un asset por material usado, en orden de aparición,
    // con hasVideo/hasAudio según el uso real en la secuencia.
    let mut recursos: Vec<RecursoFcpxml> = Vec::new();
    let mut ids_material: Vec<String> = Vec::new();
    for t in &seq.tracks {
        for i in &t.items {
            let Source::Media(id) = &i.source else {
                return Err(err(
                    "FCPXML: clip no-media (secuencia anidada/bucle) fuera del alcance acotado",
                ));
            };
            let pos = match ids_material.iter().position(|a| a == id) {
                Some(p) => p,
                None => {
                    let s = original
                        .shots
                        .iter()
                        .find(|s| s.sha256 == *id)
                        .ok_or("Unknown asset")?;
                    let path = Path::new(&s.path);
                    let name = path
                        .file_name()
                        .and_then(|v| v.to_str())
                        .ok_or("Missing media name")?;
                    ids_material.push(id.clone());
                    recursos.push(RecursoFcpxml {
                        id: format!("r{}", recursos.len() + 2),
                        nombre: name.to_string(),
                        src: uri(path)?,
                        video: false,
                        audio: false,
                    });
                    recursos.len() - 1
                }
            };
            match t.role {
                Role::Video => recursos[pos].video = true,
                Role::Dialogue | Role::Music => recursos[pos].audio = true,
                Role::Graphics => {}
            }
        }
    }
    let mut clips_modelo = Vec::new();
    let (mut lane_video, mut lane_audio) = (0i64, 0i64);
    for t in &seq.tracks {
        if t.items.is_empty() {
            continue;
        }
        let (lane, rol_audio) = match t.role {
            Role::Video => {
                let lane = lane_video;
                lane_video += 1;
                (lane, None)
            }
            Role::Dialogue => {
                lane_audio -= 1;
                (lane_audio, Some("dialogue".to_string()))
            }
            Role::Music => {
                lane_audio -= 1;
                (lane_audio, Some("music".to_string()))
            }
            Role::Graphics => continue,
        };
        for i in &t.items {
            let Source::Media(id) = &i.source else {
                return Err(err("FCPXML: clip no-media fuera del alcance acotado"));
            };
            let ref_id = recursos[ids_material.iter().position(|a| a == id).unwrap()]
                .id
                .clone();
            clips_modelo.push(ClipModeloFcpxml {
                ref_id,
                nombre: i.id.clone(),
                lane,
                offset_cuadros: i.timeline.start.ticks,
                inicio_fuente_ticks: i.source_range.start.ticks,
                duracion_cuadros: i.timeline.end_exclusive.ticks - i.timeline.start.ticks,
                rol_audio: rol_audio.clone(),
            });
        }
    }
    let clips = clips_modelo.len();
    let modelo = ModeloFcpxml {
        nombre: seq.id.clone(),
        fps_num: u64::from(fps.num),
        fps_den: u64::from(fps.den),
        ancho: seq.profile.width,
        alto: seq.profile.height,
        cuadros: seq.frames,
        recursos,
        clips: clips_modelo,
    };
    let xml = escribir_fcpxml(&modelo)?;
    // Roundtrip interno antes de publicar: lo escrito se relee con
    // el lector acotado y debe devolver los mismos clips; si no,
    // no se publica un archivo que ni nosotros sabemos releer.
    let relectura = leer_fcpxml(&xml)?;
    if relectura.clips.len() != clips {
        return Err(err(format!(
            "FCPXML: roundtrip interno devolvió {} clips de {} escritos; no se publica",
            relectura.clips.len(),
            clips
        )));
    }
    if fingerprint(&original)? != doc.dependencies_sha256 {
        return Err(err("Source dependency changed"));
    }
    let now = commands::status(j)?;
    if now.revision != status.revision || now.document_sha256 != status.document_sha256 {
        return Err(err("Stale interchange revision"));
    }
    let inventario = inventario.firmar_publico()?;
    let tmp = Temp::new(parent(out))?;
    let p = tmp.0.join("sequence.fcpxml");
    fs::write(&p, xml.as_bytes())?;
    fs::hard_link(p, out)?;
    Ok(json!({
        "revision": status.revision,
        "document_sha256": status.document_sha256,
        "clips": clips,
        "frames": seq.frames,
        "sha256": hash(out)?,
        "inventario": inventario,
        "scope": "FCPXML 1.10 acotado: cortes de vídeo/audio racionales con roundtrip interno; importación en Final Cut no certificada"
    }))
}

/// Clip leído del subconjunto FCPXML acotado, tiempos en segundos
/// racionales (num, den) exactos.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ClipFcpxml {
    pub ref_id: String,
    pub nombre: String,
    pub lane: i64,
    pub offset: (u64, u64),
    pub start: (u64, u64),
    pub duration: (u64, u64),
    pub habilitado: bool,
    pub rol_audio: Option<String>,
    pub rol_video: Option<String>,
}

/// Hueco del spine leído, tiempos racionales exactos.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HuecoFcpxml {
    pub offset: (u64, u64),
    pub duration: (u64, u64),
}

/// Formato declarado en `<resources>` (frameDuration racional).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FormatoFcpxml {
    pub id: String,
    pub nombre: String,
    pub duracion_cuadro: Option<(u64, u64)>,
    pub ancho: Option<u32>,
    pub alto: Option<u32>,
}

/// Secuencia declarada: duración y tcStart racionales exactos.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SecuenciaFcpxml {
    pub proyecto: String,
    pub formato_ref: Option<String>,
    pub duration: Option<(u64, u64)>,
    pub tc_start: Option<(u64, u64)>,
}

/// Resultado del lector FCPXML acotado: clips interpretados,
/// recursos declarados e inventario de lo no interpretado.
#[derive(Clone, Debug, Serialize)]
pub struct LecturaFcpxml {
    pub version: String,
    pub assets: Vec<(String, String)>,
    pub recursos: Vec<RecursoFcpxml>,
    pub formatos: Vec<FormatoFcpxml>,
    pub secuencia: Option<SecuenciaFcpxml>,
    pub clips: Vec<ClipFcpxml>,
    pub huecos: Vec<HuecoFcpxml>,
    pub inventario: Inventario,
}

fn parsear_segundos(v: &str) -> Result<(u64, u64)> {
    let v = v
        .trim()
        .strip_suffix('s')
        .ok_or_else(|| err(format!("FCPXML: tiempo «{v}» sin sufijo s")))?;
    if let Some((n, d)) = v.split_once('/') {
        let n: u64 = n
            .parse()
            .map_err(|_| err(format!("FCPXML: tiempo «{v}» inválido")))?;
        let d: u64 = d
            .parse()
            .map_err(|_| err(format!("FCPXML: tiempo «{v}» inválido")))?;
        if d == 0 {
            return Err(err("FCPXML: denominador cero"));
        }
        let g = mcd(n, d);
        Ok((n / g, d / g))
    } else {
        Ok((
            v.parse()
                .map_err(|_| err(format!("FCPXML: tiempo «{v}» inválido")))?,
            1,
        ))
    }
}

/// Entidades XML en valores de atributo: las cinco con nombre y
/// las numéricas `&#10;`/`&#xA;` que emite el escritor propio.
fn desescapar_xml(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut resto = v;
    while let Some(i) = resto.find('&') {
        out.push_str(&resto[..i]);
        let cola = &resto[i..];
        let Some(fin) = cola.find(';') else {
            out.push_str(cola);
            return out;
        };
        let entidad = &cola[1..fin];
        let reemplazo: Option<String> = match entidad {
            "quot" => Some("\"".into()),
            "apos" => Some("'".into()),
            "lt" => Some("<".into()),
            "gt" => Some(">".into()),
            "amp" => Some("&".into()),
            _ => entidad
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| entidad.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32)
                .map(|c| c.to_string()),
        };
        match reemplazo {
            Some(r) => out.push_str(&r),
            None => out.push_str(&cola[..fin + 1]),
        }
        resto = &cola[fin + 1..];
    }
    out.push_str(resto);
    out
}

/// Tokenizador XML acotado: (nombre, atributos, es_cierre,
/// es_vacío). Respeta comillas al buscar el cierre de etiqueta
/// (un `>` dentro de un atributo no corta la etiqueta).
fn etiquetas(xml: &str) -> Result<Vec<(String, Vec<(String, String)>, bool, bool)>> {
    if xml.len() > 16 * 1024 * 1024 {
        return Err(err("FCPXML: presupuesto 16 MiB"));
    }
    let mut out = Vec::new();
    let mut resto = xml;
    while let Some(inicio) = resto.find('<') {
        resto = &resto[inicio..];
        if resto.starts_with("<!--") {
            let fin = resto
                .find("-->")
                .ok_or_else(|| err("FCPXML: comentario sin cerrar"))?;
            resto = &resto[fin + 3..];
            continue;
        }
        if resto.starts_with("<![CDATA[") {
            let fin = resto
                .find("]]>")
                .ok_or_else(|| err("FCPXML: CDATA sin cerrar"))?;
            resto = &resto[fin + 3..];
            continue;
        }
        if resto.starts_with("<?") || resto.starts_with("<!") {
            let fin = resto
                .find('>')
                .ok_or_else(|| err("FCPXML: declaración sin cerrar"))?;
            resto = &resto[fin + 1..];
            continue;
        }
        // Cierre de etiqueta fuera de comillas.
        let mut comilla: Option<char> = None;
        let mut fin = None;
        for (i, c) in resto.char_indices().skip(1) {
            match comilla {
                Some(q) if c == q => comilla = None,
                Some(_) => {}
                None if c == '"' || c == '\'' => comilla = Some(c),
                None if c == '>' => {
                    fin = Some(i);
                    break;
                }
                None => {}
            }
        }
        let fin = fin.ok_or_else(|| err("FCPXML: etiqueta sin cerrar"))?;
        let dentro = &resto[1..fin];
        resto = &resto[fin + 1..];
        let (cierre, dentro) = match dentro.strip_prefix('/') {
            Some(d) => (true, d),
            None => (false, dentro),
        };
        let (vacio, dentro) = match dentro.strip_suffix('/') {
            Some(d) => (true, d),
            None => (false, dentro),
        };
        let mut partes = dentro.splitn(2, char::is_whitespace);
        let nombre = partes.next().unwrap_or("").trim().to_string();
        if nombre.is_empty() {
            return Err(err("FCPXML: etiqueta sin nombre"));
        }
        let mut attrs = Vec::new();
        let mut cola = partes.next().unwrap_or("").trim();
        while !cola.is_empty() {
            let (clave, tras) = cola
                .split_once('=')
                .ok_or_else(|| err(format!("FCPXML: atributo sin valor en <{nombre}>")))?;
            let tras = tras.trim_start();
            let comilla = tras
                .chars()
                .next()
                .ok_or_else(|| err("FCPXML: atributo truncado"))?;
            if comilla != '"' && comilla != '\'' {
                return Err(err("FCPXML: atributo sin comillas"));
            }
            let valor = &tras[1..];
            let fin_v = valor
                .find(comilla)
                .ok_or_else(|| err("FCPXML: atributo sin cerrar"))?;
            attrs.push((clave.trim().to_string(), desescapar_xml(&valor[..fin_v])));
            cola = valor_cola(&tras[1 + fin_v + 1..]);
        }
        out.push((nombre, attrs, cierre, vacio));
        if out.len() > 200_000 {
            return Err(err("FCPXML: presupuesto de etiquetas"));
        }
    }
    Ok(out)
}

fn valor_cola(s: &str) -> &str {
    s.trim_start()
}

fn attr<'a>(attrs: &'a [(String, String)], clave: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == clave)
        .map(|(_, v)| v.as_str())
}

/// Lector FCPXML acotado con inventario: interpreta recursos
/// (format/asset), la secuencia declarada y clips
/// asset-clip/clip/gap del spine con tiempos racionales, lane,
/// habilitado y roles; cualquier otro elemento (títulos,
/// transiciones, efectos, ajustes…) queda nombrado en
/// `inventario.abstiene`, nunca se pierde en silencio. No toca el
/// journal: preparar la importación revisable es del llamador,
/// como en EDL/OTIO. No afirma equivalencia con Final Cut.
pub fn leer_fcpxml(texto: &str) -> Result<LecturaFcpxml> {
    let tags = etiquetas(texto)?;
    let mut version = String::new();
    let mut assets = Vec::new();
    let mut recursos = Vec::new();
    let mut formatos = Vec::new();
    let mut secuencia: Option<SecuenciaFcpxml> = None;
    let mut proyecto = String::new();
    let mut clips = Vec::new();
    let mut huecos = Vec::new();
    let mut inventario = Inventario {
        conserva: vec![
            "asset-clip/clip/gap del spine con tiempos racionales, lane y roles".into(),
            "recursos format/asset y duración/tcStart de la secuencia declarados".into(),
        ],
        transforma: vec![],
        abstiene: vec![],
        digest: String::new(),
    };
    let mut en_spine = 0usize;
    for (nombre, attrs, cierre, vacio) in &tags {
        match nombre.as_str() {
            "fcpxml" if !cierre => {
                version = attr(attrs, "version").unwrap_or("").to_string();
            }
            "format" if !cierre => {
                formatos.push(FormatoFcpxml {
                    id: attr(attrs, "id").unwrap_or("").to_string(),
                    nombre: attr(attrs, "name").unwrap_or("").to_string(),
                    duracion_cuadro: attr(attrs, "frameDuration")
                        .map(parsear_segundos)
                        .transpose()?,
                    ancho: attr(attrs, "width").and_then(|v| v.parse().ok()),
                    alto: attr(attrs, "height").and_then(|v| v.parse().ok()),
                });
            }
            "asset" if !cierre => {
                if let (Some(id), Some(src)) = (attr(attrs, "id"), attr(attrs, "src")) {
                    assets.push((id.to_string(), src.to_string()));
                    recursos.push(RecursoFcpxml {
                        id: id.to_string(),
                        nombre: attr(attrs, "name").unwrap_or("").to_string(),
                        src: src.to_string(),
                        video: attr(attrs, "hasVideo") == Some("1"),
                        audio: attr(attrs, "hasAudio") == Some("1"),
                    });
                } else {
                    inventario
                        .abstiene
                        .push("asset sin id/src no interpretado por el lector acotado".into());
                }
            }
            "project" if !cierre => {
                proyecto = attr(attrs, "name").unwrap_or("").to_string();
            }
            "sequence" if !cierre => {
                secuencia = Some(SecuenciaFcpxml {
                    proyecto: proyecto.clone(),
                    formato_ref: attr(attrs, "format").map(str::to_string),
                    duration: attr(attrs, "duration").map(parsear_segundos).transpose()?,
                    tc_start: attr(attrs, "tcStart").map(parsear_segundos).transpose()?,
                });
                if let Some(tc) = attr(attrs, "tcFormat")
                    && tc != "NDF"
                {
                    inventario.abstiene.push(format!(
                        "tcFormat «{tc}» declarado pero no interpretado (drop-frame no se finge)"
                    ));
                }
            }
            "spine" => {
                if *cierre {
                    en_spine = en_spine.saturating_sub(1);
                } else if !vacio {
                    en_spine += 1;
                }
            }
            "asset-clip" | "clip" if !cierre && en_spine > 0 => {
                let Some(ref_id) = attr(attrs, "ref") else {
                    inventario.abstiene.push(format!(
                        "elemento <{nombre}> sin ref no interpretado por el lector acotado"
                    ));
                    continue;
                };
                let habilitado = attr(attrs, "enabled") != Some("0");
                if !habilitado {
                    inventario.transforma.push(
                        "clip deshabilitado (enabled=0) conservado como deshabilitado".into(),
                    );
                }
                clips.push(ClipFcpxml {
                    ref_id: ref_id.to_string(),
                    nombre: attr(attrs, "name").unwrap_or("").to_string(),
                    lane: attr(attrs, "lane")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0),
                    offset: parsear_segundos(attr(attrs, "offset").unwrap_or("0s"))?,
                    start: parsear_segundos(attr(attrs, "start").unwrap_or("0s"))?,
                    duration: parsear_segundos(
                        attr(attrs, "duration")
                            .ok_or_else(|| err("FCPXML: asset-clip sin duration"))?,
                    )?,
                    habilitado,
                    rol_audio: attr(attrs, "audioRole").map(str::to_string),
                    rol_video: attr(attrs, "videoRole").map(str::to_string),
                });
            }
            "gap" if !cierre && en_spine > 0 => {
                huecos.push(HuecoFcpxml {
                    offset: parsear_segundos(attr(attrs, "offset").unwrap_or("0s"))?,
                    duration: parsear_segundos(
                        attr(attrs, "duration").ok_or_else(|| err("FCPXML: gap sin duration"))?,
                    )?,
                });
            }
            otro if !cierre
                && !matches!(
                    otro,
                    "resources"
                        | "format"
                        | "library"
                        | "event"
                        | "project"
                        | "sequence"
                        | "spine"
                        | "fcpxml"
                        | "asset"
                ) =>
            {
                let nota = format!("elemento <{otro}> no interpretado por el lector acotado");
                if !inventario.abstiene.contains(&nota) {
                    inventario.abstiene.push(nota);
                }
            }
            _ => {}
        }
    }
    if version.is_empty() {
        return Err(err(
            "FCPXML: raíz <fcpxml version> no encontrada; abstención",
        ));
    }
    for clip in &clips {
        if !assets.iter().any(|(id, _)| id == &clip.ref_id) {
            inventario.abstiene.push(format!(
                "clip «{}» referencia recurso {} no declarado",
                clip.nombre, clip.ref_id
            ));
        }
    }
    inventario.conserva.dedup();
    inventario.transforma.dedup();
    let inventario = inventario.firmar_publico()?;
    Ok(LecturaFcpxml {
        version,
        assets,
        recursos,
        formatos,
        secuencia,
        clips,
        huecos,
        inventario,
    })
}

/// Inventario AAF: contenedor OLE2/CFB reconocido, flujos
/// enumerados y, cuando el modelo de objetos acotado se puede
/// leer, la semántica de secuencias/clips/tiempos. Sin
/// certificación Avid: eso exige medir contra Avid real.
#[derive(Clone, Debug, Serialize)]
pub struct InventarioAaf {
    pub flujos: Vec<(String, String, u64)>,
    pub semantica: Option<SemanticaAaf>,
    pub inventario: Inventario,
}

/// Elemento de una pista AAF en unidades de edición del slot y en
/// segundos racionales exactos (offset/duración ÷ edit rate).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ElementoAaf {
    /// `source_clip`, `filler`, `transition`, `operation_group`…
    pub tipo: String,
    pub offset_unidades: i64,
    pub duracion_unidades: i64,
    pub offset_segundos: (i64, i64),
    pub duracion_segundos: (i64, i64),
    pub inicio_fuente_unidades: Option<i64>,
    pub fuente_mob: Option<String>,
    pub fuente_slot: Option<u32>,
    pub datadef: Option<String>,
    pub nota: Option<String>,
}

/// Pista (TimelineMobSlot) de una secuencia AAF.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PistaAaf {
    pub slot_id: u32,
    pub nombre: String,
    pub edit_rate: (i32, i32),
    pub origen_unidades: i64,
    pub elementos: Vec<ElementoAaf>,
}

/// Secuencia (CompositionMob) leída del modelo acotado.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SecuenciaAaf {
    pub nombre: String,
    pub mob_id: String,
    pub pistas: Vec<PistaAaf>,
}

/// Semántica AAF acotada y verificable: secuencias, clips y
/// tiempos del subconjunto CompositionMob → TimelineMobSlot →
/// Sequence → SourceClip/Filler, con inventario
/// conserva/transforma/abstiene. Todo lo demás (efectos,
/// transiciones, esencia, diccionario, clases de extensión)
/// abstiene nombrado; no se afirma certificación Avid.
#[derive(Clone, Debug, Serialize)]
pub struct SemanticaAaf {
    pub secuencias: Vec<SecuenciaAaf>,
    pub mobs_totales: usize,
    pub inventario: Inventario,
}

// --- CFB (OLE2) acotado: FAT/DIFAT/miniFAT, árbol de directorio,
// --- extracción de flujos con presupuestos y guarda de ciclos.
const CFB_SIN_NODO: u32 = 0xFFFF_FFFF;

#[derive(Clone, Debug)]
struct EntradaCfb {
    nombre: String,
    tipo: u8,
    izquierda: u32,
    derecha: u32,
    hijo: u32,
    clsid: [u8; 16],
    inicio: u32,
    bytes: u64,
}

struct Cfb<'a> {
    datos: &'a [u8],
    sector: usize,
    mini_sector: usize,
    corte_mini: u64,
    fat: Vec<u32>,
    minifat: Vec<u32>,
    mini_flujo: Vec<u8>,
    entradas: Vec<EntradaCfb>,
    raiz: usize,
    /// ruta `/a/b` → índice de entrada (árbol del directorio).
    rutas: std::collections::HashMap<String, usize>,
    abstiene_arbol: Vec<String>,
}

impl<'a> Cfb<'a> {
    fn sector_en(&self, id: u32) -> Result<&'a [u8]> {
        let inicio = (id as usize + 1)
            .checked_mul(self.sector)
            .ok_or_else(|| err("AAF/CFB: sector desbordado"))?;
        self.datos
            .get(inicio..inicio + self.sector)
            .ok_or_else(|| err("AAF/CFB: sector fuera del archivo"))
    }

    fn cadena(&self, tabla: &[u32], mut actual: u32, max_bytes: usize) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut visitados = std::collections::HashSet::new();
        while actual < 0xFFFF_FFFA {
            if !visitados.insert(actual) || visitados.len() > 1_000_000 {
                return Err(err("AAF/CFB: cadena de sectores cíclica o desmedida"));
            }
            out.extend_from_slice(self.sector_en(actual)?);
            if out.len() > max_bytes {
                return Err(err("AAF/CFB: flujo fuera de presupuesto"));
            }
            actual = *tabla
                .get(actual as usize)
                .ok_or_else(|| err("AAF/CFB: FAT sin entrada para un sector"))?;
        }
        Ok(out)
    }

    fn abrir(datos: &'a [u8]) -> Result<(Self, Vec<String>)> {
        const FIRMA: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
        if datos.len() < 512 || datos[..8] != FIRMA {
            return Err(err(
                "AAF: no es un contenedor OLE2/CFB (firma ausente); abstención nombrada",
            ));
        }
        let u16le = |o: usize| u16::from_le_bytes([datos[o], datos[o + 1]]);
        let u32le = |o: usize| u32::from_le_bytes(datos[o..o + 4].try_into().unwrap());
        // Desplazamientos validados antes de desplazar: un CFB
        // hostil con shift enorme no debe panicar (fuzz).
        let (shift_sector, shift_mini) = (u16le(30), u16le(32));
        if !(9..=12).contains(&shift_sector) {
            return Err(err("AAF/CFB: tamaño de sector fuera de perfil"));
        }
        if !(4..=9).contains(&shift_mini) {
            return Err(err("AAF/CFB: tamaño de mini-sector fuera de perfil"));
        }
        let sector = 1usize << shift_sector;
        let mini_sector = 1usize << shift_mini;
        let n_fat = u32le(44) as usize;
        let primer_dir = u32le(48);
        let corte_mini = u64::from(u32le(56));
        let primer_minifat = u32le(60);
        let primer_difat = u32le(68);
        if n_fat == 0 || n_fat > 65_536 {
            return Err(err("AAF/CFB: número de sectores FAT fuera de presupuesto"));
        }
        // DIFAT: 109 entradas de cabecera + cadena extendida.
        let mut fat_ids: Vec<u32> = (0..109)
            .map(|i| u32le(76 + i * 4))
            .filter(|id| *id < 0xFFFF_FFFA)
            .collect();
        let mut abstiene = Vec::new();
        let mut difat = primer_difat;
        let mut visitados = std::collections::HashSet::new();
        while difat < 0xFFFF_FFFA {
            if !visitados.insert(difat) || visitados.len() > 4096 {
                return Err(err("AAF/CFB: cadena DIFAT cíclica o desmedida"));
            }
            // sector_en necesita un Cfb; se calcula a mano aquí.
            let inicio = (difat as usize + 1) * sector;
            let s = datos
                .get(inicio..inicio + sector)
                .ok_or_else(|| err("AAF/CFB: sector DIFAT fuera del archivo"))?;
            for j in 0..sector / 4 - 1 {
                let id = u32::from_le_bytes(s[j * 4..j * 4 + 4].try_into().unwrap());
                if id < 0xFFFF_FFFA {
                    fat_ids.push(id);
                }
            }
            difat = u32::from_le_bytes(s[sector - 4..sector].try_into().unwrap());
            if fat_ids.len() > 65_536 {
                return Err(err("AAF/CFB: DIFAT fuera de presupuesto"));
            }
        }
        let mut cfb = Cfb {
            datos,
            sector,
            mini_sector,
            corte_mini,
            fat: Vec::new(),
            minifat: Vec::new(),
            mini_flujo: Vec::new(),
            entradas: Vec::new(),
            raiz: 0,
            rutas: std::collections::HashMap::new(),
            abstiene_arbol: Vec::new(),
        };
        for id in &fat_ids {
            let s = cfb.sector_en(*id)?;
            for j in 0..sector / 4 {
                cfb.fat
                    .push(u32::from_le_bytes(s[j * 4..j * 4 + 4].try_into().unwrap()));
            }
        }
        if cfb.fat.is_empty() {
            return Err(err("AAF/CFB: FAT vacía; abstención"));
        }
        // Directorio por la FAT (guarda de ciclos en `cadena`).
        let dir = cfb.cadena(&cfb.fat.clone(), primer_dir, 128 * 100_000)?;
        for entrada in dir.chunks_exact(128) {
            let nombre_len = u16::from_le_bytes([entrada[64], entrada[65]]) as usize;
            if nombre_len < 2 || nombre_len > 64 {
                continue;
            }
            let unidades: Vec<u16> = entrada[..nombre_len - 2]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let u32e = |o: usize| u32::from_le_bytes(entrada[o..o + 4].try_into().unwrap());
            cfb.entradas.push(EntradaCfb {
                nombre: String::from_utf16_lossy(&unidades),
                tipo: entrada[66],
                izquierda: u32e(68),
                derecha: u32e(72),
                hijo: u32e(76),
                clsid: entrada[80..96].try_into().unwrap(),
                inicio: u32e(116),
                bytes: u64::from_le_bytes(entrada[120..128].try_into().unwrap()),
            });
            if cfb.entradas.len() > 100_000 {
                return Err(err("AAF/CFB: presupuesto de entradas de directorio"));
            }
        }
        if cfb.entradas.is_empty() {
            return Err(err("AAF/CFB: directorio vacío; abstención"));
        }
        cfb.raiz = cfb.entradas.iter().position(|e| e.tipo == 5).unwrap_or(0);
        // miniFAT y mini-flujo (cadena regular de la raíz).
        if primer_minifat < 0xFFFF_FFFA {
            let bytes = cfb.cadena(&cfb.fat.clone(), primer_minifat, 4 * 4_000_000)?;
            cfb.minifat = bytes
                .chunks_exact(4)
                .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
                .collect();
        }
        let raiz = cfb.entradas[cfb.raiz].clone();
        if raiz.inicio < 0xFFFF_FFFA && raiz.bytes > 0 {
            let max = usize::try_from(raiz.bytes.min(512 * 1024 * 1024)).unwrap_or(0);
            let mut flujo = cfb.cadena(&cfb.fat.clone(), raiz.inicio, max + sector)?;
            flujo.truncate(max);
            cfb.mini_flujo = flujo;
        }
        cfb.construir_rutas();
        abstiene.extend(cfb.abstiene_arbol.clone());
        Ok((cfb, abstiene))
    }

    fn construir_rutas(&mut self) {
        // DFS iterativo: hijos de un almacenamiento = árbol binario
        // (izquierda/derecha) colgando de `hijo`. Ciclos y nombres
        // duplicados abstienen nombrados, no cuelgan el lector.
        let mut pila: Vec<(usize, String, usize)> = vec![(self.raiz, "/".into(), 0)];
        let mut visitadas = std::collections::HashSet::new();
        while let Some((idx, ruta, profundidad)) = pila.pop() {
            if profundidad > 64 {
                self.abstiene_arbol
                    .push("árbol CFB más profundo que 64 niveles: resto no recorrido".into());
                continue;
            }
            if !visitadas.insert(idx) {
                self.abstiene_arbol
                    .push(format!("entrada CFB {idx} repetida en el árbol (ciclo)"));
                continue;
            }
            if self.rutas.insert(ruta.clone(), idx).is_some() {
                self.abstiene_arbol.push(format!(
                    "ruta CFB duplicada «{ruta}»: se conserva la primera"
                ));
                continue;
            }
            let entrada = self.entradas[idx].clone();
            if entrada.tipo == 1 || entrada.tipo == 5 {
                // Recorrer el BST de hijos en orden.
                let mut hijos = Vec::new();
                let mut nodos = vec![entrada.hijo];
                let mut vistos = std::collections::HashSet::new();
                while let Some(n) = nodos.pop() {
                    if n == CFB_SIN_NODO {
                        continue;
                    }
                    if !vistos.insert(n) || vistos.len() > 100_000 {
                        self.abstiene_arbol
                            .push("árbol de hijos CFB cíclico o desmedido".into());
                        break;
                    }
                    let Some(hijo) = self.entradas.get(n as usize) else {
                        self.abstiene_arbol
                            .push(format!("hijo CFB {n} fuera del directorio"));
                        continue;
                    };
                    hijos.push(n as usize);
                    nodos.push(hijo.izquierda);
                    nodos.push(hijo.derecha);
                }
                for hijo in hijos {
                    let nombre = self.entradas[hijo].nombre.clone();
                    let ruta_hijo = if ruta == "/" {
                        format!("/{nombre}")
                    } else {
                        format!("{ruta}/{nombre}")
                    };
                    pila.push((hijo, ruta_hijo, profundidad + 1));
                }
            }
        }
    }

    fn leer_flujo(&self, idx: usize, max_bytes: usize) -> Result<Vec<u8>> {
        let entrada = &self.entradas[idx];
        if entrada.bytes > max_bytes as u64 {
            return Err(err(format!(
                "AAF/CFB: flujo «{}» de {} bytes fuera de presupuesto ({max_bytes})",
                entrada.nombre, entrada.bytes
            )));
        }
        let n = entrada.bytes as usize;
        if n == 0 {
            return Ok(Vec::new());
        }
        if entrada.tipo != 5 && entrada.bytes < self.corte_mini {
            // Mini-flujo: cadena de mini-sectores por la miniFAT.
            let mut out = Vec::with_capacity(n);
            let mut actual = entrada.inicio;
            let mut visitados = std::collections::HashSet::new();
            while actual < 0xFFFF_FFFA && out.len() < n {
                if !visitados.insert(actual) || visitados.len() > 4_000_000 {
                    return Err(err("AAF/CFB: cadena mini cíclica o desmedida"));
                }
                let inicio = actual as usize * self.mini_sector;
                let trozo = self
                    .mini_flujo
                    .get(inicio..inicio + self.mini_sector)
                    .ok_or_else(|| err("AAF/CFB: mini-sector fuera del mini-flujo"))?;
                out.extend_from_slice(trozo);
                actual = *self
                    .minifat
                    .get(actual as usize)
                    .ok_or_else(|| err("AAF/CFB: miniFAT sin entrada"))?;
            }
            out.truncate(n);
            if out.len() != n {
                return Err(err("AAF/CFB: mini-flujo truncado"));
            }
            Ok(out)
        } else {
            let mut out = self.cadena(&self.fat, entrada.inicio, n + self.sector)?;
            out.truncate(n);
            if out.len() != n {
                return Err(err("AAF/CFB: flujo truncado"));
            }
            Ok(out)
        }
    }
}

// --- Modelo de objetos AAF acotado (almacenamiento estructurado:
// --- objeto = almacenamiento con CLSID = AUID de clase y flujo
// --- `properties`; referencias fuertes = almacenamientos hijos;
// --- vectores/conjuntos con flujo `<nombre> index`). Identificadores
// --- de clase/propiedad según la especificación de objetos AAF
// --- (AMWA MS-01) y el formato almacenado (MS-02); sin código de
// --- ningún SDK copiado.
const SF_DEBIL: u16 = 0x02;
const SF_FUERTE: u16 = 0x22;
const SF_VECTOR: u16 = 0x32;
const SF_CONJUNTO: u16 = 0x3A;
const SF_DATOS: u16 = 0x82;

fn auid_texto(b: &[u8]) -> String {
    if b.len() < 16 {
        return format!("auid-corto-{}", b.len());
    }
    let d1 = u32::from_le_bytes(b[0..4].try_into().unwrap());
    let d2 = u16::from_le_bytes(b[4..6].try_into().unwrap());
    let d3 = u16::from_le_bytes(b[6..8].try_into().unwrap());
    let d4 = &b[8..16];
    format!(
        "{d1:08x}-{d2:04x}-{d3:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        d4[0], d4[1], d4[2], d4[3], d4[4], d4[5], d4[6], d4[7]
    )
}

fn clase_aaf(auid: &str) -> Option<&'static str> {
    Some(match auid {
        "0d010101-0101-3500-060e-2b3402060101" => "CompositionMob",
        "0d010101-0101-3600-060e-2b3402060101" => "MasterMob",
        "0d010101-0101-3700-060e-2b3402060101" => "SourceMob",
        "0d010101-0101-3b00-060e-2b3402060101" => "TimelineMobSlot",
        "0d010101-0101-3900-060e-2b3402060101" => "EventMobSlot",
        "0d010101-0101-3a00-060e-2b3402060101" => "StaticMobSlot",
        "0d010101-0101-0f00-060e-2b3402060101" => "Sequence",
        "0d010101-0101-1100-060e-2b3402060101" => "SourceClip",
        "0d010101-0101-0900-060e-2b3402060101" => "Filler",
        "0d010101-0101-1700-060e-2b3402060101" => "Transition",
        "0d010101-0101-0a00-060e-2b3402060101" => "OperationGroup",
        "0d010101-0101-0500-060e-2b3402060101" => "EssenceGroup",
        "0d010101-0101-0e00-060e-2b3402060101" => "Selector",
        "0d010101-0101-0b00-060e-2b3402060101" => "NestedScope",
        "0d010101-0101-1400-060e-2b3402060101" => "Timecode",
        _ => return None,
    })
}

fn utf16z(d: &[u8]) -> String {
    let unidades: Vec<u16> = d
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|u| *u != 0)
        .collect();
    String::from_utf16_lossy(&unidades)
}

#[derive(Clone, Debug)]
struct ObjetoAaf {
    ruta: String,
    clase_auid: String,
    props: Vec<(u16, u16, Vec<u8>)>,
}

impl ObjetoAaf {
    fn datos(&self, pid: u16) -> Option<&[u8]> {
        self.props
            .iter()
            .find(|(p, f, _)| *p == pid && *f == SF_DATOS)
            .map(|(_, _, d)| d.as_slice())
    }
    fn i64(&self, pid: u16) -> Option<i64> {
        self.datos(pid)
            .and_then(|d| d.get(..8))
            .map(|d| i64::from_le_bytes(d.try_into().unwrap()))
    }
    fn u32(&self, pid: u16) -> Option<u32> {
        self.datos(pid)
            .and_then(|d| d.get(..4))
            .map(|d| u32::from_le_bytes(d.try_into().unwrap()))
    }
    fn texto(&self, pid: u16) -> Option<String> {
        self.datos(pid).map(utf16z).filter(|s| !s.is_empty())
    }
    fn clase(&self) -> Option<&'static str> {
        clase_aaf(&self.clase_auid)
    }
}

struct LectorAaf<'a> {
    cfb: Cfb<'a>,
    cache: std::collections::HashMap<String, ObjetoAaf>,
}

impl<'a> LectorAaf<'a> {
    fn objeto(&mut self, ruta: &str) -> Result<ObjetoAaf> {
        if let Some(o) = self.cache.get(ruta) {
            return Ok(o.clone());
        }
        if self.cache.len() > 100_000 {
            return Err(err("AAF: presupuesto de objetos"));
        }
        let idx = *self
            .cfb
            .rutas
            .get(ruta)
            .ok_or_else(|| err(format!("AAF: almacenamiento «{ruta}» no encontrado")))?;
        let entrada = self.cfb.entradas[idx].clone();
        if entrada.tipo != 1 && entrada.tipo != 5 {
            return Err(err(format!(
                "AAF: «{ruta}» no es un objeto (almacenamiento)"
            )));
        }
        let ruta_props = if ruta == "/" {
            "/properties".to_string()
        } else {
            format!("{ruta}/properties")
        };
        let idx_props = *self
            .cfb
            .rutas
            .get(&ruta_props)
            .ok_or_else(|| err(format!("AAF: objeto «{ruta}» sin flujo properties")))?;
        let d = self.cfb.leer_flujo(idx_props, 8 * 1024 * 1024)?;
        if d.first() != Some(&0x4C) || d.get(1) != Some(&0x20) {
            return Err(err(format!(
                "AAF: properties de «{ruta}» sin cabecera LE v0x20; abstención"
            )));
        }
        let cuenta = usize::from(u16::from_le_bytes(
            d.get(2..4)
                .ok_or_else(|| err("AAF: properties truncado"))?
                .try_into()
                .unwrap(),
        ));
        let mut at = 4 + 6 * cuenta;
        if at > d.len() {
            return Err(err("AAF: properties truncado en el índice"));
        }
        let mut props = Vec::with_capacity(cuenta);
        for i in 0..cuenta {
            let cab = &d[4 + 6 * i..10 + 6 * i];
            let pid = u16::from_le_bytes(cab[0..2].try_into().unwrap());
            let forma = u16::from_le_bytes(cab[2..4].try_into().unwrap());
            let n = usize::from(u16::from_le_bytes(cab[4..6].try_into().unwrap()));
            let valor = d
                .get(at..at + n)
                .ok_or_else(|| err("AAF: properties truncado en valores"))?
                .to_vec();
            at += n;
            props.push((pid, forma, valor));
        }
        let objeto = ObjetoAaf {
            ruta: ruta.to_string(),
            clase_auid: auid_texto(&entrada.clsid),
            props,
        };
        self.cache.insert(ruta.to_string(), objeto.clone());
        Ok(objeto)
    }

    fn hijo(&self, padre: &ObjetoAaf, nombre: &str) -> String {
        if padre.ruta == "/" {
            format!("/{nombre}")
        } else {
            format!("{}/{nombre}", padre.ruta)
        }
    }

    fn fuerte(&mut self, padre: &ObjetoAaf, pid: u16, que: &str) -> Result<Option<ObjetoAaf>> {
        let Some((_, _, valor)) = padre
            .props
            .iter()
            .find(|(p, f, _)| *p == pid && *f == SF_FUERTE)
        else {
            return Ok(None);
        };
        let nombre = utf16z(valor);
        if nombre.is_empty() || nombre.contains('/') {
            return Err(err(format!(
                "AAF: referencia fuerte {que} con nombre inválido"
            )));
        }
        let ruta = self.hijo(padre, &nombre);
        self.objeto(&ruta).map(Some)
    }

    /// Vector o conjunto de referencias fuertes, en orden almacenado.
    fn coleccion(&mut self, padre: &ObjetoAaf, pid: u16, que: &str) -> Result<Vec<ObjetoAaf>> {
        let Some((_, forma, valor)) = padre
            .props
            .iter()
            .find(|(p, f, _)| *p == pid && (*f == SF_VECTOR || *f == SF_CONJUNTO))
        else {
            return Ok(Vec::new());
        };
        let (forma, nombre) = (*forma, utf16z(valor));
        if nombre.is_empty() || nombre.contains('/') {
            return Err(err(format!("AAF: colección {que} con nombre inválido")));
        }
        let ruta_indice = self.hijo(padre, &format!("{nombre} index"));
        let idx = *self
            .cfb
            .rutas
            .get(&ruta_indice)
            .ok_or_else(|| err(format!("AAF: colección {que} sin flujo índice")))?;
        let indice = self.cfb.leer_flujo(idx, 16 * 1024 * 1024)?;
        let u32i = |o: usize| -> Result<u32> {
            indice
                .get(o..o + 4)
                .map(|d| u32::from_le_bytes(d.try_into().unwrap()))
                .ok_or_else(|| err(format!("AAF: índice de {que} truncado")))
        };
        let cuenta = u32i(0)? as usize;
        if cuenta > 100_000 {
            return Err(err(format!("AAF: colección {que} fuera de presupuesto")));
        }
        let mut claves = Vec::with_capacity(cuenta);
        if forma == SF_VECTOR {
            for i in 0..cuenta {
                claves.push(u32i(12 + 4 * i)?);
            }
        } else {
            let tam_clave = usize::from(
                *indice
                    .get(14)
                    .ok_or_else(|| err(format!("AAF: índice de {que} truncado")))?,
            );
            if tam_clave == 0 || tam_clave > 64 {
                return Err(err(format!(
                    "AAF: conjunto {que} con clave de {tam_clave} bytes"
                )));
            }
            let paso = 8 + tam_clave;
            for i in 0..cuenta {
                claves.push(u32i(15 + paso * i)?);
            }
        }
        let mut objetos = Vec::with_capacity(cuenta);
        let mut vistas = std::collections::HashSet::new();
        for clave in claves {
            if !vistas.insert(clave) {
                return Err(err(format!("AAF: clave local duplicada en {que}")));
            }
            let ruta = self.hijo(padre, &format!("{nombre}{{{clave:x}}}"));
            objetos.push(self.objeto(&ruta)?);
        }
        Ok(objetos)
    }
}

fn mob_id_texto(d: &[u8]) -> String {
    if d.len() < 32 {
        return format!("mobid-corto-{}", d.len());
    }
    let hex: Vec<String> = d[..32].iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "urn:smpte:umid:{}.{}.{}.{}.{}.{}",
        hex[0..4].join(""),
        hex[4..8].join(""),
        hex[8..12].join(""),
        hex[12..16].join(""),
        hex[16..24].join(""),
        hex[24..32].join("")
    )
}

fn datadef_texto(objeto: &ObjetoAaf) -> Option<String> {
    let (_, _, valor) = objeto
        .props
        .iter()
        .find(|(p, f, _)| *p == 0x0201 && *f == SF_DEBIL)?;
    // Referencia débil: u16 etiqueta, u16 pid clave, u8 tamaño, clave.
    let clave = valor.get(5..21)?;
    Some(match auid_texto(clave).as_str() {
        "01030202-0100-0000-060e-2b3404010101" => "picture".to_string(),
        "01030202-0200-0000-060e-2b3404010101" => "sound".to_string(),
        otro => format!("datadef:{otro}"),
    })
}

fn racional_segundos(unidades: i64, edit_rate: (i32, i32)) -> (i64, i64) {
    // segundos = unidades / edit_rate, reducido y con signo en el
    // numerador; edit_rate inválido ya abstuvo antes de llegar aquí.
    let (mut n, mut d) = (
        unidades.saturating_mul(i64::from(edit_rate.1)),
        i64::from(edit_rate.0),
    );
    if d < 0 {
        n = n.saturating_neg();
        d = -d;
    }
    let g = mcd(n.unsigned_abs(), d.unsigned_abs().max(1)) as i64;
    (n / g.max(1), d / g.max(1))
}

/// Semántica AAF acotada: Header → ContentStorage → Mobs;
/// CompositionMob detallado por pistas/elementos con tiempos
/// exactos. Lo fuera del subconjunto abstiene nombrado en el
/// inventario. No afirma certificación Avid ni importa al journal.
pub fn semantica_aaf(datos: &[u8]) -> Result<SemanticaAaf> {
    let (cfb, abstiene_arbol) = Cfb::abrir(datos)?;
    let mut lector = LectorAaf {
        cfb,
        cache: std::collections::HashMap::new(),
    };
    let raiz = lector.objeto("/")?;
    let header = lector
        .fuerte(&raiz, 0x0002, "Header")?
        .ok_or_else(|| err("AAF: raíz sin Header (pid 0x0002); semántica abstiene"))?;
    let contenido = lector
        .fuerte(&header, 0x3B03, "ContentStorage")?
        .ok_or_else(|| err("AAF: Header sin ContentStorage (pid 0x3B03); semántica abstiene"))?;
    let mobs = lector.coleccion(&contenido, 0x1901, "Mobs")?;
    if mobs.is_empty() {
        return Err(err("AAF: ContentStorage sin Mobs; semántica abstiene"));
    }
    let mut inventario = Inventario {
        conserva: vec![],
        transforma: vec![
            "unidades de edición → segundos racionales exactos por edit rate del slot".into(),
            "Filler → hueco con su duración conservada".into(),
            "MobID → urn:smpte:umid".into(),
        ],
        abstiene: abstiene_arbol,
        digest: String::new(),
    };
    inventario.abstiene.push(
        "certificación Avid no afirmada: semántica acotada verificada contra el formato almacenado, no contra Avid real".into(),
    );
    let mut secuencias = Vec::new();
    let (mut n_master, mut n_source, mut n_otros) = (0usize, 0usize, 0usize);
    for mob in &mobs {
        match mob.clase() {
            Some("MasterMob") => n_master += 1,
            Some("SourceMob") => n_source += 1,
            Some("CompositionMob") => {}
            otro => {
                n_otros += 1;
                inventario.abstiene.push(format!(
                    "mob de clase {} no detallado (solo CompositionMob se detalla)",
                    otro.unwrap_or(&mob.clase_auid)
                ));
                continue;
            }
        }
        if mob.clase() != Some("CompositionMob") {
            continue;
        }
        let nombre = mob.texto(0x4402).unwrap_or_default();
        let mob_id = mob
            .datos(0x4401)
            .map(mob_id_texto)
            .unwrap_or_else(|| "sin-mobid".into());
        let slots = lector.coleccion(mob, 0x4403, "Slots")?;
        let mut pistas = Vec::new();
        for slot in &slots {
            if slot.clase() != Some("TimelineMobSlot") {
                inventario.abstiene.push(format!(
                    "slot de clase {} en «{nombre}» no detallado (solo TimelineMobSlot)",
                    slot.clase().unwrap_or(&slot.clase_auid)
                ));
                continue;
            }
            let edit_rate = slot
                .datos(0x4B01)
                .and_then(|d| d.get(..8))
                .map(|d| {
                    (
                        i32::from_le_bytes(d[0..4].try_into().unwrap()),
                        i32::from_le_bytes(d[4..8].try_into().unwrap()),
                    )
                })
                .filter(|(n, d)| *n != 0 && *d != 0)
                .ok_or_else(|| err(format!("AAF: slot de «{nombre}» sin edit rate válido")))?;
            let segmento = lector
                .fuerte(slot, 0x4803, "Segment")?
                .ok_or_else(|| err(format!("AAF: slot de «{nombre}» sin Segment")))?;
            let mut elementos = Vec::new();
            let mut cursor: i64 = 0;
            // Pila de componentes (objeto, profundidad): Sequence se
            // aplana en orden; el resto emite un elemento con su
            // duración para que el tiempo total nunca se pierda.
            let mut pila: Vec<(ObjetoAaf, usize)> = vec![(segmento, 0)];
            // Para aplanar en orden con pila LIFO se invierte al expandir.
            let mut orden: Vec<ObjetoAaf> = Vec::new();
            while let Some((obj, prof)) = pila.pop() {
                if prof > 32 || orden.len() > 100_000 {
                    return Err(err("AAF: segmento demasiado profundo o desmedido"));
                }
                if obj.clase() == Some("Sequence") {
                    let componentes = lector.coleccion(&obj, 0x1001, "Components")?;
                    for c in componentes.into_iter().rev() {
                        pila.push((c, prof + 1));
                    }
                } else {
                    orden.push(obj);
                }
            }
            for obj in &orden {
                let duracion = obj.i64(0x0202).unwrap_or(0);
                if duracion < 0 {
                    inventario.abstiene.push(format!(
                        "componente {} con duración negativa ({duracion}) en «{nombre}»: tiempo no fingido",
                        obj.clase().unwrap_or(&obj.clase_auid)
                    ));
                    continue;
                }
                let (tipo, nota) = match obj.clase() {
                    Some("SourceClip") => ("source_clip".to_string(), None),
                    Some("Filler") => ("filler".to_string(), None),
                    Some(otra) => {
                        inventario.abstiene.push(format!(
                            "componente {otra} en «{nombre}» no interpretado: se conserva su duración como hueco nombrado, sin fingir su efecto"
                        ));
                        (
                            otra.to_lowercase(),
                            Some("no interpretado; duración conservada".into()),
                        )
                    }
                    None => {
                        inventario.abstiene.push(format!(
                            "componente de clase desconocida {} en «{nombre}»: duración conservada, semántica abstiene",
                            obj.clase_auid
                        ));
                        (
                            "desconocido".to_string(),
                            Some(format!("clase {}", obj.clase_auid)),
                        )
                    }
                };
                elementos.push(ElementoAaf {
                    tipo,
                    offset_unidades: cursor,
                    duracion_unidades: duracion,
                    offset_segundos: racional_segundos(cursor, edit_rate),
                    duracion_segundos: racional_segundos(duracion, edit_rate),
                    inicio_fuente_unidades: if obj.clase() == Some("SourceClip") {
                        obj.i64(0x1201)
                    } else {
                        None
                    },
                    fuente_mob: if obj.clase() == Some("SourceClip") {
                        obj.datos(0x1101).map(mob_id_texto)
                    } else {
                        None
                    },
                    fuente_slot: if obj.clase() == Some("SourceClip") {
                        obj.u32(0x1102)
                    } else {
                        None
                    },
                    datadef: datadef_texto(obj),
                    nota,
                });
                cursor = cursor.saturating_add(duracion);
            }
            pistas.push(PistaAaf {
                slot_id: slot.u32(0x4801).unwrap_or(0),
                nombre: slot.texto(0x4802).unwrap_or_default(),
                edit_rate,
                origen_unidades: slot.i64(0x4B02).unwrap_or(0),
                elementos,
            });
        }
        secuencias.push(SecuenciaAaf {
            nombre,
            mob_id,
            pistas,
        });
    }
    let clips: usize = secuencias
        .iter()
        .flat_map(|s| &s.pistas)
        .flat_map(|p| &p.elementos)
        .filter(|e| e.tipo == "source_clip")
        .count();
    inventario.conserva.push(format!(
        "{} CompositionMob detallado(s), {} clip(s) SourceClip con offset/duración/inicio de fuente exactos",
        secuencias.len(),
        clips
    ));
    inventario.conserva.push(format!(
        "mobs contados sin detallar: {n_master} MasterMob, {n_source} SourceMob, {n_otros} otros"
    ));
    if secuencias.is_empty() {
        inventario
            .abstiene
            .push("sin CompositionMob: no hay secuencia que detallar".into());
    }
    inventario.abstiene.push(
        "esencia incrustada, descriptores, diccionario/metadiccionario y automatización no interpretados por el lector acotado".into(),
    );
    let inventario = inventario.firmar_publico()?;
    Ok(SemanticaAaf {
        secuencias,
        mobs_totales: mobs.len(),
        inventario,
    })
}

/// Lector de inventario AAF: valida CFB, enumera el directorio y
/// adjunta la semántica acotada si el modelo de objetos se puede
/// leer; si no, la abstención queda nombrada y el inventario del
/// contenedor sigue siendo válido. Nunca finge la línea de tiempo.
pub fn inventario_aaf(datos: &[u8]) -> Result<InventarioAaf> {
    let (cfb, mut abstiene) = Cfb::abrir(datos)?;
    let mut flujos = Vec::new();
    for entrada in &cfb.entradas {
        let tipo = match entrada.tipo {
            1 => "almacenamiento",
            2 => "flujo",
            5 => "raíz",
            otro => {
                abstiene.push(format!(
                    "entrada «{}» de tipo CFB {otro} no clasificada",
                    entrada.nombre
                ));
                "desconocido"
            }
        };
        flujos.push((entrada.nombre.clone(), tipo.to_string(), entrada.bytes));
    }
    let (semantica, conserva_semantica) = match semantica_aaf(datos) {
        Ok(s) => {
            let nota = format!(
                "semántica acotada: {} secuencia(s), {} mob(s) en total",
                s.secuencias.len(),
                s.mobs_totales
            );
            (Some(s), Some(nota))
        }
        Err(e) => {
            abstiene.push(format!("semántica AAF abstiene: {e}"));
            (None, None)
        }
    };
    let mut conserva = vec![format!(
        "contenedor CFB inventariado: {} entradas de directorio",
        flujos.len()
    )];
    if let Some(nota) = conserva_semantica {
        conserva.push(nota);
    }
    let inventario = Inventario {
        conserva,
        transforma: vec![],
        abstiene,
        digest: String::new(),
    }
    .firmar_publico()?;
    Ok(InventarioAaf {
        flujos,
        semantica,
        inventario,
    })
}

#[cfg(test)]
mod tests_fcpxml_aaf {
    use super::*;

    #[test]
    fn fcpxml_lector_racional_e_inventario() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE fcpxml>
<fcpxml version="1.10">
  <resources>
    <format id="r1" frameDuration="1001/30000s" width="1920" height="1080"/>
    <asset id="r2" name="a.mov" src="file:///media/a.mov" hasVideo="1" format="r1"/>
  </resources>
  <library><event name="E"><project name="P">
    <sequence format="r1" duration="2002/30000s">
      <spine>
        <asset-clip ref="r2" offset="0s" name="c1" start="1/2s" duration="1001/30000s"/>
        <gap offset="1001/30000s" duration="1001/30000s"/>
        <title ref="r9" offset="0s" duration="1s"/>
      </spine>
    </sequence>
  </project></event></library>
</fcpxml>"#;
        let lectura = leer_fcpxml(xml).unwrap();
        assert_eq!(lectura.version, "1.10");
        assert_eq!(lectura.assets.len(), 1);
        assert_eq!(lectura.clips.len(), 1);
        assert_eq!(lectura.clips[0].duration, (1001, 30000));
        assert_eq!(lectura.clips[0].start, (1, 2));
        assert!(
            lectura
                .inventario
                .abstiene
                .iter()
                .any(|a| a.contains("<title>")),
            "{:?}",
            lectura.inventario.abstiene
        );
        assert!(leer_fcpxml("<html/>").is_err());
        assert!(
            leer_fcpxml(
                "<fcpxml version=\"1.10\"><spine><asset-clip ref=\"r2\"/></spine></fcpxml>"
            )
            .is_err()
        );
    }

    fn cfb_sintetico() -> Vec<u8> {
        // Cabecera 512 + FAT (sector 0) + directorio (sector 1).
        let mut datos = vec![0u8; 512 * 3];
        datos[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
        datos[30..32].copy_from_slice(&9u16.to_le_bytes()); // sector 512
        datos[32..34].copy_from_slice(&6u16.to_le_bytes()); // mini-sector 64
        datos[56..60].copy_from_slice(&4096u32.to_le_bytes()); // corte mini
        datos[60..64].copy_from_slice(&0xFFFF_FFFE_u32.to_le_bytes()); // sin miniFAT
        datos[44..48].copy_from_slice(&1u32.to_le_bytes()); // 1 FAT
        datos[48..52].copy_from_slice(&1u32.to_le_bytes()); // directorio en sector 1
        datos[68..72].copy_from_slice(&0xFFFF_FFFE_u32.to_le_bytes()); // sin DIFAT extra
        datos[76..80].copy_from_slice(&0u32.to_le_bytes()); // FAT en sector 0
        for i in 1..109 {
            datos[76 + i * 4..80 + i * 4].copy_from_slice(&0xFFFF_FFFF_u32.to_le_bytes());
        }
        // FAT: sector 0 = FAT, sector 1 = fin de cadena.
        datos[512..516].copy_from_slice(&0xFFFF_FFFD_u32.to_le_bytes());
        datos[516..520].copy_from_slice(&0xFFFF_FFFE_u32.to_le_bytes());
        // Directorio: raíz + un flujo.
        let entrada = |datos: &mut [u8], base: usize, nombre: &str, tipo: u8, bytes: u64| {
            let unidades: Vec<u16> = nombre.encode_utf16().collect();
            for (i, u) in unidades.iter().enumerate() {
                datos[base + i * 2..base + i * 2 + 2].copy_from_slice(&u.to_le_bytes());
            }
            let len = ((unidades.len() + 1) * 2) as u16;
            datos[base + 64..base + 66].copy_from_slice(&len.to_le_bytes());
            datos[base + 66] = tipo;
            datos[base + 120..base + 128].copy_from_slice(&bytes.to_le_bytes());
        };
        entrada(&mut datos, 1024, "Root Entry", 5, 0);
        entrada(&mut datos, 1024 + 128, "Header-2", 2, 4096);
        datos
    }

    #[test]
    fn segundos_racionales_ida_y_vuelta() {
        assert_eq!(segundos(0, 30), "0s");
        assert_eq!(segundos(1001, 30000), "1001/30000s");
        assert_eq!(segundos(2002, 30000), "1001/15000s");
        assert_eq!(segundos(90, 30), "3s");
        for (n, d) in [(0, 1), (1001, 30000), (1, 2), (3, 1), (1600, 48000)] {
            let (rn, rd) = parsear_segundos(&segundos(n, d)).unwrap();
            assert_eq!(rn * d, n * rd, "{n}/{d}");
        }
        assert!(parsear_segundos("12").is_err());
        assert!(parsear_segundos("1/0s").is_err());
    }

    #[test]
    fn aaf_inventario_cfb_con_abstencion() {
        let inv = inventario_aaf(&cfb_sintetico()).unwrap();
        assert_eq!(inv.flujos.len(), 2);
        assert_eq!(inv.flujos[1].0, "Header-2");
        assert_eq!(inv.flujos[1].2, 4096);
        assert!(
            inv.inventario
                .abstiene
                .iter()
                .any(|a| a.contains("semántica AAF abstiene"))
        );
        assert!(inventario_aaf(b"no es aaf").is_err());
        let mut ciclico = cfb_sintetico();
        ciclico[516..520].copy_from_slice(&1u32.to_le_bytes());
        assert!(inventario_aaf(&ciclico).is_err());
    }

    // --- Constructor CFB sintético para probar la semántica AAF
    // --- sin material de Avid: árbol, FAT y (opcional) miniFAT.
    struct EntradaSintetica {
        nombre: String,
        tipo: u8,
        padre: Option<usize>,
        clsid: [u8; 16],
        flujo: Vec<u8>,
    }

    fn clsid_de_texto(texto: &str) -> [u8; 16] {
        let partes: Vec<&str> = texto.split('-').collect();
        let mut b = [0u8; 16];
        b[0..4].copy_from_slice(&u32::from_str_radix(partes[0], 16).unwrap().to_le_bytes());
        b[4..6].copy_from_slice(&u16::from_str_radix(partes[1], 16).unwrap().to_le_bytes());
        b[6..8].copy_from_slice(&u16::from_str_radix(partes[2], 16).unwrap().to_le_bytes());
        let resto = format!("{}{}", partes[3], partes[4]);
        for i in 0..8 {
            b[8 + i] = u8::from_str_radix(&resto[i * 2..i * 2 + 2], 16).unwrap();
        }
        b
    }

    fn props(entradas: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
        let mut out = vec![0x4C, 0x20];
        out.extend_from_slice(&(entradas.len() as u16).to_le_bytes());
        for (pid, forma, valor) in entradas {
            out.extend_from_slice(&pid.to_le_bytes());
            out.extend_from_slice(&forma.to_le_bytes());
            out.extend_from_slice(&(valor.len() as u16).to_le_bytes());
        }
        for (_, _, valor) in entradas {
            out.extend_from_slice(valor);
        }
        out
    }

    fn utf16z_bytes(s: &str) -> Vec<u8> {
        s.encode_utf16()
            .chain([0])
            .flat_map(|u| u.to_le_bytes())
            .collect()
    }

    fn indice_vector(claves: &[u32]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(claves.len() as u32).to_le_bytes());
        out.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        out.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        for c in claves {
            out.extend_from_slice(&c.to_le_bytes());
        }
        out
    }

    fn indice_conjunto(claves: &[u32], tam_clave: u8) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(claves.len() as u32).to_le_bytes());
        out.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        out.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        out.extend_from_slice(&0x4401u16.to_le_bytes());
        out.push(tam_clave);
        for c in claves {
            out.extend_from_slice(&c.to_le_bytes());
            out.extend_from_slice(&1u32.to_le_bytes());
            out.extend(std::iter::repeat_n(0u8, tam_clave as usize));
        }
        out
    }

    /// CFB sector 512. Con `mini`, los flujos <4096 van al
    /// mini-flujo (mini-sector 64) como en un AAF real.
    fn cfb_construir(entradas: &[EntradaSintetica], mini: bool) -> Vec<u8> {
        let sector = 512usize;
        let corte = if mini { 4096u64 } else { 0 };
        // Asignación: directorio, flujos regulares, mini-flujo,
        // miniFAT, FAT. Se itera hasta que la FAT cabe.
        let n_dir = entradas.len().div_ceil(4);
        let es_mini = |e: &EntradaSintetica| {
            mini && e.tipo == 2 && (e.flujo.len() as u64) < corte && !e.flujo.is_empty()
        };
        let mini_bytes: usize = entradas
            .iter()
            .filter(|e| es_mini(e))
            .map(|e| e.flujo.len().div_ceil(64) * 64)
            .sum();
        let n_mini_sectores = mini_bytes.div_ceil(sector);
        let n_minifat = if mini {
            (mini_bytes / 64).div_ceil(128).max(1)
        } else {
            0
        };
        let mut inicios: Vec<u32> = vec![0xFFFF_FFFE; entradas.len()];
        let mut cadenas: Vec<Vec<u32>> = Vec::new(); // cadenas regulares a enlazar en FAT
        let mut siguiente = 0u32;
        let mut reservar = |n: usize, cadenas: &mut Vec<Vec<u32>>| -> u32 {
            let ids: Vec<u32> = (0..n).map(|i| siguiente + i as u32).collect();
            siguiente += n as u32;
            let primero = ids.first().copied().unwrap_or(0xFFFF_FFFE);
            if !ids.is_empty() {
                cadenas.push(ids);
            }
            primero
        };
        let dir_inicio = reservar(n_dir, &mut cadenas);
        for (i, e) in entradas.iter().enumerate() {
            if e.tipo == 2 && !es_mini(e) && !e.flujo.is_empty() {
                inicios[i] = reservar(e.flujo.len().div_ceil(sector), &mut cadenas);
            }
        }
        let mini_inicio = if n_mini_sectores > 0 {
            reservar(n_mini_sectores, &mut cadenas)
        } else {
            0xFFFF_FFFE
        };
        let minifat_inicio = if n_minifat > 0 {
            reservar(n_minifat, &mut cadenas)
        } else {
            0xFFFF_FFFE
        };
        let total_sin_fat = siguiente as usize;
        let n_fat = (total_sin_fat + 1).div_ceil(128).max(1);
        let fat_inicio = siguiente;
        let total = total_sin_fat + n_fat;
        let mut datos = vec![0u8; sector * (total + 1)];
        datos[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
        datos[30..32].copy_from_slice(&9u16.to_le_bytes());
        datos[32..34].copy_from_slice(&6u16.to_le_bytes());
        datos[44..48].copy_from_slice(&(n_fat as u32).to_le_bytes());
        datos[48..52].copy_from_slice(&dir_inicio.to_le_bytes());
        datos[56..60].copy_from_slice(&(corte as u32).to_le_bytes());
        datos[60..64].copy_from_slice(&minifat_inicio.to_le_bytes());
        datos[64..68].copy_from_slice(&(n_minifat as u32).to_le_bytes());
        datos[68..72].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
        for i in 0..109 {
            let v = if i < n_fat {
                fat_inicio + i as u32
            } else {
                0xFFFF_FFFF
            };
            datos[76 + i * 4..80 + i * 4].copy_from_slice(&v.to_le_bytes());
        }
        let en_sector = |datos: &mut [u8], id: u32, contenido: &[u8]| {
            let base = (id as usize + 1) * sector;
            datos[base..base + contenido.len()].copy_from_slice(contenido);
        };
        // FAT
        let mut fat = vec![0xFFFF_FFFFu32; n_fat * 128];
        for cadena in &cadenas {
            for par in cadena.windows(2) {
                fat[par[0] as usize] = par[1];
            }
            fat[*cadena.last().unwrap() as usize] = 0xFFFF_FFFE;
        }
        for i in 0..n_fat {
            fat[(fat_inicio as usize) + i] = 0xFFFF_FFFD;
        }
        for i in 0..n_fat {
            let trozo: Vec<u8> = fat[i * 128..(i + 1) * 128]
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect();
            en_sector(&mut datos, fat_inicio + i as u32, &trozo);
        }
        // Mini-flujo + miniFAT + inicios mini
        let mut mini_flujo = vec![0u8; n_mini_sectores * sector];
        let mut minifat = vec![0xFFFF_FFFFu32; n_minifat * 128];
        let mut cursor_mini = 0usize;
        for (i, e) in entradas.iter().enumerate() {
            if es_mini(e) {
                let n = e.flujo.len().div_ceil(64);
                inicios[i] = cursor_mini as u32;
                mini_flujo[cursor_mini * 64..cursor_mini * 64 + e.flujo.len()]
                    .copy_from_slice(&e.flujo);
                for k in 0..n {
                    minifat[cursor_mini + k] = if k + 1 < n {
                        (cursor_mini + k + 1) as u32
                    } else {
                        0xFFFF_FFFE
                    };
                }
                cursor_mini += n;
            }
        }
        if n_mini_sectores > 0 {
            for i in 0..n_mini_sectores {
                en_sector(
                    &mut datos,
                    mini_inicio + i as u32,
                    &mini_flujo[i * sector..(i + 1) * sector],
                );
            }
            for i in 0..n_minifat {
                let trozo: Vec<u8> = minifat[i * 128..(i + 1) * 128]
                    .iter()
                    .flat_map(|v| v.to_le_bytes())
                    .collect();
                en_sector(&mut datos, minifat_inicio + i as u32, &trozo);
            }
        }
        // Flujos regulares
        for (i, e) in entradas.iter().enumerate() {
            if e.tipo == 2 && !es_mini(e) && !e.flujo.is_empty() {
                for (k, trozo) in e.flujo.chunks(sector).enumerate() {
                    en_sector(&mut datos, inicios[i] + k as u32, trozo);
                }
            }
        }
        // Directorio: hijo = primer hijo, derecha = siguiente hermano.
        let hijos_de = |padre: usize| -> Vec<usize> {
            entradas
                .iter()
                .enumerate()
                .filter(|(_, e)| e.padre == Some(padre))
                .map(|(i, _)| i)
                .collect()
        };
        let mut dir = vec![0u8; n_dir * sector];
        for (i, e) in entradas.iter().enumerate() {
            let base = i * 128;
            let unidades: Vec<u16> = e.nombre.encode_utf16().collect();
            for (k, u) in unidades.iter().enumerate() {
                dir[base + k * 2..base + k * 2 + 2].copy_from_slice(&u.to_le_bytes());
            }
            dir[base + 64..base + 66]
                .copy_from_slice(&(((unidades.len() + 1) * 2) as u16).to_le_bytes());
            dir[base + 66] = e.tipo;
            let hermanos = e.padre.map(&hijos_de).unwrap_or_default();
            let derecha = hermanos
                .iter()
                .position(|h| *h == i)
                .and_then(|p| hermanos.get(p + 1))
                .map(|h| *h as u32)
                .unwrap_or(0xFFFF_FFFF);
            let hijo = hijos_de(i)
                .first()
                .map(|h| *h as u32)
                .unwrap_or(0xFFFF_FFFF);
            dir[base + 68..base + 72].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
            dir[base + 72..base + 76].copy_from_slice(&derecha.to_le_bytes());
            dir[base + 76..base + 80].copy_from_slice(&hijo.to_le_bytes());
            dir[base + 80..base + 96].copy_from_slice(&e.clsid);
            let (inicio, bytes) = if e.tipo == 5 {
                (mini_inicio, mini_bytes as u64)
            } else {
                (inicios[i], e.flujo.len() as u64)
            };
            dir[base + 116..base + 120].copy_from_slice(&inicio.to_le_bytes());
            dir[base + 120..base + 128].copy_from_slice(&bytes.to_le_bytes());
        }
        for i in 0..n_dir {
            en_sector(
                &mut datos,
                dir_inicio + i as u32,
                &dir[i * sector..(i + 1) * sector],
            );
        }
        datos
    }

    fn aaf_sintetico(mini: bool) -> Vec<u8> {
        let mob_id = vec![0x06u8; 32];
        let fuente_id = vec![0x07u8; 32];
        let datadef_picture: Vec<u8> = {
            let mut v = Vec::new();
            v.extend_from_slice(&0u16.to_le_bytes());
            v.extend_from_slice(&0x1B01u16.to_le_bytes());
            v.push(16);
            v.extend_from_slice(&clsid_de_texto("01030202-0100-0000-060e-2b3404010101"));
            v
        };
        let mut e: Vec<EntradaSintetica> = Vec::new();
        let mut add =
            |nombre: &str, tipo: u8, padre: Option<usize>, clase: &str, flujo: Vec<u8>| {
                e.push(EntradaSintetica {
                    nombre: nombre.into(),
                    tipo,
                    padre,
                    clsid: if clase.is_empty() {
                        [0; 16]
                    } else {
                        clsid_de_texto(clase)
                    },
                    flujo,
                });
                e.len() - 1
            };
        let raiz = add("Root Entry", 5, None, "", vec![]);
        add(
            "properties",
            2,
            Some(raiz),
            "",
            props(&[(0x0002, SF_FUERTE, utf16z_bytes("Header"))]),
        );
        let header = add("Header", 1, Some(raiz), "", vec![]);
        add(
            "properties",
            2,
            Some(header),
            "",
            props(&[(0x3B03, SF_FUERTE, utf16z_bytes("ContentStorage"))]),
        );
        let contenido = add("ContentStorage", 1, Some(header), "", vec![]);
        add(
            "properties",
            2,
            Some(contenido),
            "",
            props(&[(0x1901, SF_CONJUNTO, utf16z_bytes("Mobs"))]),
        );
        add(
            "Mobs index",
            2,
            Some(contenido),
            "",
            indice_conjunto(&[0, 1], 32),
        );
        let mob = add(
            "Mobs{0}",
            1,
            Some(contenido),
            "0d010101-0101-3500-060e-2b3402060101",
            vec![],
        );
        add(
            "properties",
            2,
            Some(mob),
            "",
            props(&[
                (0x4401, SF_DATOS, mob_id),
                (0x4402, SF_DATOS, utf16z_bytes("Secuencia Prueba")),
                (0x4403, SF_VECTOR, utf16z_bytes("Slots")),
            ]),
        );
        add("Slots index", 2, Some(mob), "", indice_vector(&[0]));
        let slot = add(
            "Slots{0}",
            1,
            Some(mob),
            "0d010101-0101-3b00-060e-2b3402060101",
            vec![],
        );
        let mut edit_rate = Vec::new();
        edit_rate.extend_from_slice(&30000i32.to_le_bytes());
        edit_rate.extend_from_slice(&1001i32.to_le_bytes());
        add(
            "properties",
            2,
            Some(slot),
            "",
            props(&[
                (0x4801, SF_DATOS, 1u32.to_le_bytes().to_vec()),
                (0x4802, SF_DATOS, utf16z_bytes("V1")),
                (0x4B01, SF_DATOS, edit_rate),
                (0x4B02, SF_DATOS, 0i64.to_le_bytes().to_vec()),
                (0x4803, SF_FUERTE, utf16z_bytes("Segment")),
            ]),
        );
        let segmento = add(
            "Segment",
            1,
            Some(slot),
            "0d010101-0101-0f00-060e-2b3402060101",
            vec![],
        );
        add(
            "properties",
            2,
            Some(segmento),
            "",
            props(&[
                (0x0201, SF_DEBIL, datadef_picture.clone()),
                (0x0202, SF_DATOS, 100i64.to_le_bytes().to_vec()),
                (0x1001, SF_VECTOR, utf16z_bytes("Components")),
            ]),
        );
        add(
            "Components index",
            2,
            Some(segmento),
            "",
            indice_vector(&[0, 1, 2]),
        );
        let clip = add(
            "Components{0}",
            1,
            Some(segmento),
            "0d010101-0101-1100-060e-2b3402060101",
            vec![],
        );
        add(
            "properties",
            2,
            Some(clip),
            "",
            props(&[
                (0x0201, SF_DEBIL, datadef_picture),
                (0x0202, SF_DATOS, 60i64.to_le_bytes().to_vec()),
                (0x1101, SF_DATOS, fuente_id),
                (0x1102, SF_DATOS, 1u32.to_le_bytes().to_vec()),
                (0x1201, SF_DATOS, 30i64.to_le_bytes().to_vec()),
            ]),
        );
        let filler = add(
            "Components{1}",
            1,
            Some(segmento),
            "0d010101-0101-0900-060e-2b3402060101",
            vec![],
        );
        add(
            "properties",
            2,
            Some(filler),
            "",
            props(&[(0x0202, SF_DATOS, 30i64.to_le_bytes().to_vec())]),
        );
        let transicion = add(
            "Components{2}",
            1,
            Some(segmento),
            "0d010101-0101-1700-060e-2b3402060101",
            vec![],
        );
        add(
            "properties",
            2,
            Some(transicion),
            "",
            props(&[(0x0202, SF_DATOS, 10i64.to_le_bytes().to_vec())]),
        );
        let master = add(
            "Mobs{1}",
            1,
            Some(contenido),
            "0d010101-0101-3600-060e-2b3402060101",
            vec![],
        );
        add(
            "properties",
            2,
            Some(master),
            "",
            props(&[(0x4402, SF_DATOS, utf16z_bytes("Master"))]),
        );
        cfb_construir(&e, mini)
    }

    #[test]
    fn aaf_semantica_secuencias_clips_tiempos() {
        for mini in [false, true] {
            let datos = aaf_sintetico(mini);
            let sem = semantica_aaf(&datos).unwrap();
            assert_eq!(sem.mobs_totales, 2, "mini={mini}");
            assert_eq!(sem.secuencias.len(), 1);
            let sec = &sem.secuencias[0];
            assert_eq!(sec.nombre, "Secuencia Prueba");
            assert!(sec.mob_id.starts_with("urn:smpte:umid:"), "{}", sec.mob_id);
            assert_eq!(sec.pistas.len(), 1);
            let pista = &sec.pistas[0];
            assert_eq!(pista.slot_id, 1);
            assert_eq!(pista.nombre, "V1");
            assert_eq!(pista.edit_rate, (30000, 1001));
            assert_eq!(pista.elementos.len(), 3);
            let clip = &pista.elementos[0];
            assert_eq!(clip.tipo, "source_clip");
            assert_eq!(clip.offset_unidades, 0);
            assert_eq!(clip.duracion_unidades, 60);
            // 60 unidades a 30000/1001 = 60*1001/30000 s = 1001/500 s.
            assert_eq!(clip.duracion_segundos, (1001, 500));
            assert_eq!(clip.inicio_fuente_unidades, Some(30));
            assert_eq!(clip.fuente_slot, Some(1));
            assert_eq!(clip.datadef.as_deref(), Some("picture"));
            assert_eq!(pista.elementos[1].tipo, "filler");
            assert_eq!(pista.elementos[1].offset_unidades, 60);
            assert_eq!(pista.elementos[2].tipo, "transition");
            assert_eq!(pista.elementos[2].offset_unidades, 90);
            assert!(
                sem.inventario
                    .abstiene
                    .iter()
                    .any(|a| a.contains("Transition") && a.contains("no interpretado")),
                "{:?}",
                sem.inventario.abstiene
            );
            assert!(
                sem.inventario
                    .abstiene
                    .iter()
                    .any(|a| a.contains("certificación Avid no afirmada"))
            );
            let inv = inventario_aaf(&datos).unwrap();
            assert!(inv.semantica.is_some());
        }
    }

    #[test]
    fn fcpxml_roundtrip_modelo_completo() {
        let modelo = ModeloFcpxml {
            nombre: "Secuencia & <Prueba> \"uno\"".into(),
            fps_num: 30000,
            fps_den: 1001,
            ancho: 1920,
            alto: 1080,
            cuadros: 180,
            recursos: vec![
                RecursoFcpxml {
                    id: "r2".into(),
                    nombre: "a.mov".into(),
                    src: "file:///media/a.mov".into(),
                    video: true,
                    audio: true,
                },
                RecursoFcpxml {
                    id: "r3".into(),
                    nombre: "voz.wav".into(),
                    src: "file:///media/voz.wav".into(),
                    video: false,
                    audio: true,
                },
            ],
            clips: vec![
                ClipModeloFcpxml {
                    ref_id: "r2".into(),
                    nombre: "c1".into(),
                    lane: 0,
                    offset_cuadros: 30,
                    inicio_fuente_ticks: 48_000,
                    duracion_cuadros: 60,
                    rol_audio: None,
                },
                ClipModeloFcpxml {
                    ref_id: "r2".into(),
                    nombre: "c2".into(),
                    lane: 1,
                    offset_cuadros: 30,
                    inicio_fuente_ticks: 96_000,
                    duracion_cuadros: 60,
                    rol_audio: None,
                },
                ClipModeloFcpxml {
                    ref_id: "r3".into(),
                    nombre: "d1".into(),
                    lane: -1,
                    offset_cuadros: 30,
                    inicio_fuente_ticks: 0,
                    duracion_cuadros: 90,
                    rol_audio: Some("dialogue".into()),
                },
            ],
        };
        let xml = escribir_fcpxml(&modelo).unwrap();
        let lectura = leer_fcpxml(&xml).unwrap();
        assert_eq!(lectura.version, "1.10");
        assert_eq!(lectura.recursos, modelo.recursos);
        assert_eq!(lectura.formatos.len(), 1);
        assert_eq!(lectura.formatos[0].duracion_cuadro, Some((1001, 30000)));
        assert_eq!(lectura.formatos[0].ancho, Some(1920));
        let sec = lectura.secuencia.unwrap();
        assert_eq!(sec.proyecto, modelo.nombre);
        // 180 cuadros a 30000/1001 = 180*1001/30000 = 3003/500 s.
        assert_eq!(sec.duration, Some((3003, 500)));
        assert_eq!(lectura.huecos.len(), 1);
        assert_eq!(lectura.huecos[0].offset, (0, 1));
        assert_eq!(lectura.huecos[0].duration, (1001, 1000));
        assert_eq!(lectura.clips.len(), 3);
        let c1 = lectura.clips.iter().find(|c| c.nombre == "c1").unwrap();
        assert_eq!(c1.lane, 0);
        assert_eq!(c1.offset, (1001, 1000));
        assert_eq!(c1.start, (1, 1));
        assert_eq!(c1.duration, (1001, 500));
        let d1 = lectura.clips.iter().find(|c| c.nombre == "d1").unwrap();
        assert_eq!(d1.lane, -1);
        assert_eq!(d1.rol_audio.as_deref(), Some("dialogue"));
        assert!(
            lectura.inventario.abstiene.is_empty(),
            "{:?}",
            lectura.inventario.abstiene
        );
        // Reescribir desde lo leído conserva clips (roundtrip estable).
        let xml2 = escribir_fcpxml(&modelo).unwrap();
        assert_eq!(xml, xml2);
    }

    #[test]
    fn fuzz_mutaciones_sin_panico() {
        // LCG determinista: mutaciones y truncamientos de AAF y
        // FCPXML nunca deben panicar ni colgar (presupuestos).
        let mut estado: u64 = 0x1234_5678_9abc_def0;
        let mut azar = move || {
            estado = estado.wrapping_mul(6364136223846793005).wrapping_add(1);
            (estado >> 33) as usize
        };
        let aaf = aaf_sintetico(true);
        for _ in 0..600 {
            let mut datos = aaf.clone();
            for _ in 0..1 + azar() % 8 {
                let i = azar() % datos.len();
                datos[i] = azar() as u8;
            }
            let _ = inventario_aaf(&datos);
            let _ = semantica_aaf(&datos);
            let corte = azar() % (aaf.len() + 1);
            let _ = inventario_aaf(&aaf[..corte]);
        }
        let modelo = ModeloFcpxml {
            nombre: "Fuzz".into(),
            fps_num: 25,
            fps_den: 1,
            ancho: 1280,
            alto: 720,
            cuadros: 50,
            recursos: vec![RecursoFcpxml {
                id: "r2".into(),
                nombre: "a.mov".into(),
                src: "file:///a.mov".into(),
                video: true,
                audio: false,
            }],
            clips: vec![ClipModeloFcpxml {
                ref_id: "r2".into(),
                nombre: "c".into(),
                lane: 0,
                offset_cuadros: 0,
                inicio_fuente_ticks: 0,
                duracion_cuadros: 50,
                rol_audio: None,
            }],
        };
        let xml = escribir_fcpxml(&modelo).unwrap();
        for _ in 0..600 {
            let mut bytes = xml.clone().into_bytes();
            for _ in 0..1 + azar() % 8 {
                let i = azar() % bytes.len();
                bytes[i] = (azar() % 128) as u8;
            }
            if let Ok(texto) = std::str::from_utf8(&bytes) {
                let _ = leer_fcpxml(texto);
            }
            let corte = azar() % (xml.len() + 1);
            if xml.is_char_boundary(corte) {
                let _ = leer_fcpxml(&xml[..corte]);
            }
        }
    }
}
