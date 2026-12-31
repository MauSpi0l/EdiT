//! Narrow FCP7 XML cut-only export; refuse unsupported semantics.
use super::*;
use douno_core::project_v2::{Role,Source};
use filmcraft_xml::XmlWriter;
fn rate(w:&mut XmlWriter){w.open("rate",&[]);w.text("timebase",30);w.text("ntsc","FALSE");w.close();}
fn uri(path:&Path)->Result<String>{let raw=path.to_str().ok_or("Non-Unicode media path")?.replace('\\',"/");let raw=raw.strip_prefix("//?/").unwrap_or(&raw);if raw.starts_with("//"){return Err(err("Network media paths not supported"))}let mut out=if raw.starts_with('/'){"file://localhost".to_string()}else{"file://localhost/".to_string()};for b in raw.bytes(){if b.is_ascii_alphanumeric()||b"-._~/:".contains(&b){out.push(b as char)}else{use std::fmt::Write;write!(&mut out,"%{b:02X}")?;}}Ok(out)}
pub fn export(j:&Path,out:&Path)->Result<Value>{
 let(doc,original,status)=commands::render_snapshot(j)?;let seq=&doc.sequence;seq.validate()?;
 if seq.profile.fps!=douno_core::Rational::FPS_30||original.look!="neutral"||original.fit!="contain"||!doc.effects.is_empty()||seq.tracks.iter().any(|t|t.role!=Role::Video&&!t.items.is_empty())||seq.tracks.iter().flat_map(|t|&t.items).any(|i|i.linked_group.is_some()||i.locked||!i.effects.is_empty()){return Err(err("FCP7 cut-only export: video tracks, neutral look, no effects/links/audio/titles/locks; no silent loss"))}
 let mut w=XmlWriter::new(Some("xmeml"));w.open("xmeml",&[("version","4")]);w.open("sequence",&[("id","sequence-1")]);w.text("name",&seq.id);w.text("duration",seq.frames);rate(&mut w);w.open("media",&[]);w.open("video",&[]);w.open("format",&[]);w.open("samplecharacteristics",&[]);rate(&mut w);w.text("width",seq.profile.width);w.text("height",seq.profile.height);w.text("anamorphic","FALSE");w.text("pixelaspectratio","square");w.text("fielddominance","none");w.close();w.close();let mut n=0;
 for t in seq.tracks.iter().filter(|t|t.role==Role::Video){w.open("track",&[]);for i in &t.items{let Source::Media(id)=&i.source else{return Err(err("Non-media clip"))};let s=original.shots.iter().find(|s|s.sha256==*id).ok_or("Unknown asset")?;
 if i.source_range.start.ticks%1600!=0||i.source_range.end_exclusive.ticks%1600!=0{return Err(err("Non-frame-aligned source"))}
 n+=1;let xid=format!("clipitem-{n}");let fid=format!("file-{n}");let path=Path::new(&s.path);let name=path.file_name().and_then(|v|v.to_str()).ok_or("Missing media name")?;
 w.open("clipitem",&[("id",&xid)]);w.text("name",name);w.text("duration",s.available);rate(&mut w);w.text("start",i.timeline.start.ticks);w.text("end",i.timeline.end_exclusive.ticks);w.text("in",i.source_range.start.ticks/1600);w.text("out",i.source_range.end_exclusive.ticks/1600);w.open("file",&[("id",&fid)]);w.text("name",name);w.text("pathurl",uri(path)?);rate(&mut w);w.text("duration",s.available);w.open("media",&[]);w.empty("video",&[]);w.close();w.close();w.close();}w.text("enabled","TRUE");w.text("locked","FALSE");w.close();}
 w.close();w.close();w.close();w.close();let xml=w.finish();
 if fingerprint(&original)?!=doc.dependencies_sha256{return Err(err("Source dependency changed"))}let now=commands::status(j)?;if now.revision!=status.revision||now.document_sha256!=status.document_sha256{return Err(err("Stale interchange revision"))}
 let tmp=Temp::new(parent(out))?;let p=tmp.0.join("sequence.xml");fs::write(&p,xml.as_bytes())?;fs::hard_link(p,out)?;
 Ok(json!({"revision":status.revision,"document_sha256":status.document_sha256,"clips":n,"frames":seq.frames,"sha256":hash(out)?,"scope":"FCP7 XML structural cut-only export; external editor import not certified"}))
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

/// Escritor FCPXML 1.10 acotado: cortes de vídeo (pista principal
/// en el spine, pistas extra como clips conectados con lane),
/// huecos como `gap`, tiempos racionales exactos a cualquier fps
/// racional. Efectos, audio, títulos, enlaces, bloqueos o look no
/// neutro: abstención nombrada con inventario, sin pérdida
/// silenciosa. Devuelve el inventario firmado junto al resumen.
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
        if t.role != Role::Video && !t.items.is_empty() {
            motivos.push(format!("pista {} no es de vídeo (audio/título)", t.id));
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
    let (num, den) = (u64::from(fps.num), u64::from(fps.den));
    let cuadros_a_seg = |frames: i64| -> Result<String> {
        let frames = u64::try_from(frames).map_err(|_| err("FCPXML: tiempo negativo"))?;
        Ok(segundos(
            frames.checked_mul(den).ok_or_else(|| err("FCPXML: desbordamiento"))?,
            num,
        ))
    };
    // Recursos: un asset por material usado, en orden de aparición.
    let mut assets: Vec<(String, String, String)> = Vec::new(); // (id, nombre, uri)
    for t in seq.tracks.iter().filter(|t| t.role == Role::Video) {
        for i in &t.items {
            let Source::Media(id) = &i.source else {
                return Err(err("FCPXML: clip no-media (secuencia anidada) fuera del alcance acotado"));
            };
            if assets.iter().any(|(a, _, _)| a == id) {
                continue;
            }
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
            assets.push((id.clone(), name.to_string(), uri(path)?));
        }
    }
    let mut w = XmlWriter::new(Some("fcpxml"));
    w.open("fcpxml", &[("version", "1.10")]);
    w.open("resources", &[]);
    w.empty(
        "format",
        &[
            ("id", "r1"),
            ("name", &format!("FFVideoFormat{}x{}p{}", seq.profile.width, seq.profile.height, fps.num / fps.den.max(1))),
            ("frameDuration", &segundos(den, num)),
            ("width", &seq.profile.width.to_string()),
            ("height", &seq.profile.height.to_string()),
        ],
    );
    for (n, (_, name, u)) in assets.iter().enumerate() {
        w.empty(
            "asset",
            &[
                ("id", &format!("r{}", n + 2)),
                ("name", name),
                ("src", u),
                ("hasVideo", "1"),
                ("format", "r1"),
            ],
        );
    }
    w.close(); // resources
    w.open("library", &[]);
    w.open("event", &[("name", "EdiT")]);
    w.open("project", &[("name", &seq.id)]);
    w.open(
        "sequence",
        &[
            ("format", "r1"),
            ("duration", &cuadros_a_seg(seq.frames)?),
            ("tcStart", "0s"),
            ("tcFormat", "NDF"),
        ],
    );
    w.open("spine", &[]);
    let mut clips = 0usize;
    let video_tracks: Vec<_> = seq.tracks.iter().filter(|t| t.role == Role::Video).collect();
    for (lane, t) in video_tracks.iter().enumerate() {
        let mut cursor: i64 = 0;
        for i in &t.items {
            let Source::Media(id) = &i.source else {
                return Err(err("FCPXML: clip no-media fuera del alcance acotado"));
            };
            let ref_id = format!(
                "r{}",
                assets.iter().position(|(a, _, _)| a == id).unwrap() + 2
            );
            if lane == 0 && i.timeline.start.ticks > cursor {
                let hueco = i.timeline.start.ticks - cursor;
                w.empty(
                    "gap",
                    &[
                        ("offset", &cuadros_a_seg(cursor)?),
                        ("duration", &cuadros_a_seg(hueco)?),
                    ],
                );
            }
            cursor = i.timeline.end_exclusive.ticks;
            clips += 1;
            let dur = i.timeline.end_exclusive.ticks - i.timeline.start.ticks;
            // start de fuente: ticks de 48 kHz a segundos exactos.
            let start = segundos(
                u64::try_from(i.source_range.start.ticks)
                    .map_err(|_| err("FCPXML: fuente negativa"))?,
                48_000,
            );
            let mut attrs: Vec<(&str, &str)> = vec![("ref", &ref_id)];
            let offset = cuadros_a_seg(i.timeline.start.ticks)?;
            let duration = cuadros_a_seg(dur)?;
            let lane_s = lane.to_string();
            attrs.push(("offset", &offset));
            attrs.push(("name", &i.id));
            attrs.push(("start", &start));
            attrs.push(("duration", &duration));
            if lane > 0 {
                attrs.push(("lane", &lane_s));
            }
            w.empty("asset-clip", &attrs);
        }
    }
    w.close(); // spine
    w.close(); // sequence
    w.close(); // project
    w.close(); // event
    w.close(); // library
    w.close(); // fcpxml
    let xml = w.finish();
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
        "scope": "FCPXML 1.10 acotado: cortes de vídeo racionales; importación en Final Cut no certificada"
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
}

/// Resultado del lector FCPXML acotado: clips interpretados,
/// recursos declarados e inventario de lo no interpretado.
#[derive(Clone, Debug, Serialize)]
pub struct LecturaFcpxml {
    pub version: String,
    pub assets: Vec<(String, String)>,
    pub clips: Vec<ClipFcpxml>,
    pub inventario: Inventario,
}

fn parsear_segundos(v: &str) -> Result<(u64, u64)> {
    let v = v.trim().strip_suffix('s').ok_or_else(|| err(format!("FCPXML: tiempo «{v}» sin sufijo s")))?;
    if let Some((n, d)) = v.split_once('/') {
        let n: u64 = n.parse().map_err(|_| err(format!("FCPXML: tiempo «{v}» inválido")))?;
        let d: u64 = d.parse().map_err(|_| err(format!("FCPXML: tiempo «{v}» inválido")))?;
        if d == 0 {
            return Err(err("FCPXML: denominador cero"));
        }
        let g = mcd(n, d);
        Ok((n / g, d / g))
    } else {
        Ok((v.parse().map_err(|_| err(format!("FCPXML: tiempo «{v}» inválido")))?, 1))
    }
}

/// Tokenizador XML acotado: (nombre, atributos, es_cierre,
/// es_vacío). Sin entidades salvo las cinco de XML en atributos.
fn etiquetas(xml: &str) -> Result<Vec<(String, Vec<(String, String)>, bool, bool)>> {
    if xml.len() > 16 * 1024 * 1024 {
        return Err(err("FCPXML: presupuesto 16 MiB"));
    }
    let mut out = Vec::new();
    let mut resto = xml;
    while let Some(inicio) = resto.find('<') {
        resto = &resto[inicio..];
        if resto.starts_with("<!--") {
            let fin = resto.find("-->").ok_or_else(|| err("FCPXML: comentario sin cerrar"))?;
            resto = &resto[fin + 3..];
            continue;
        }
        if resto.starts_with("<?") || resto.starts_with("<!") {
            let fin = resto.find('>').ok_or_else(|| err("FCPXML: declaración sin cerrar"))?;
            resto = &resto[fin + 1..];
            continue;
        }
        let fin = resto.find('>').ok_or_else(|| err("FCPXML: etiqueta sin cerrar"))?;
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
            let comilla = tras.chars().next().ok_or_else(|| err("FCPXML: atributo truncado"))?;
            if comilla != '"' && comilla != '\'' {
                return Err(err("FCPXML: atributo sin comillas"));
            }
            let valor = &tras[1..];
            let fin_v = valor
                .find(comilla)
                .ok_or_else(|| err("FCPXML: atributo sin cerrar"))?;
            let valor = valor[..fin_v]
                .replace("&quot;", "\"")
                .replace("&apos;", "'")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&");
            attrs.push((clave.trim().to_string(), valor));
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
    attrs.iter().find(|(k, _)| k == clave).map(|(_, v)| v.as_str())
}

/// Lector FCPXML acotado con inventario: interpreta recursos
/// asset y clips asset-clip/gap del spine con tiempos racionales;
/// cualquier otro elemento (títulos, transiciones, efectos,
/// audio…) queda nombrado en `inventario.abstiene`, nunca se
/// pierde en silencio. No toca el journal: preparar la
/// importación revisable es del llamador, como en EDL/OTIO.
pub fn leer_fcpxml(texto: &str) -> Result<LecturaFcpxml> {
    let tags = etiquetas(texto)?;
    let mut version = String::new();
    let mut assets = Vec::new();
    let mut clips = Vec::new();
    let mut inventario = Inventario {
        conserva: vec!["asset-clip/gap del spine con tiempos racionales".into()],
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
            "asset" if !cierre => {
                if let (Some(id), Some(src)) = (attr(attrs, "id"), attr(attrs, "src")) {
                    assets.push((id.to_string(), src.to_string()));
                }
            }
            "spine" => {
                if *cierre {
                    en_spine = en_spine.saturating_sub(1);
                } else if !vacio {
                    en_spine += 1;
                }
            }
            "asset-clip" if !cierre && en_spine > 0 => {
                let ref_id = attr(attrs, "ref")
                    .ok_or_else(|| err("FCPXML: asset-clip sin ref"))?
                    .to_string();
                clips.push(ClipFcpxml {
                    ref_id,
                    nombre: attr(attrs, "name").unwrap_or("").to_string(),
                    lane: attr(attrs, "lane").and_then(|v| v.parse().ok()).unwrap_or(0),
                    offset: parsear_segundos(attr(attrs, "offset").unwrap_or("0s"))?,
                    start: parsear_segundos(attr(attrs, "start").unwrap_or("0s"))?,
                    duration: parsear_segundos(
                        attr(attrs, "duration")
                            .ok_or_else(|| err("FCPXML: asset-clip sin duration"))?,
                    )?,
                });
            }
            "gap" if !cierre && en_spine > 0 => {
                inventario
                    .conserva
                    .push("gap del spine como hueco".into());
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
        return Err(err("FCPXML: raíz <fcpxml version> no encontrada; abstención"));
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
    let inventario = inventario.firmar_publico()?;
    Ok(LecturaFcpxml {
        version,
        assets,
        clips,
        inventario,
    })
}

/// Inventario AAF: contenedor OLE2/CFB reconocido y flujos
/// enumerados (nombre, tipo, bytes); la semántica de línea de
/// tiempo abstiene nombrada en el inventario.
#[derive(Clone, Debug, Serialize)]
pub struct InventarioAaf {
    pub flujos: Vec<(String, String, u64)>,
    pub inventario: Inventario,
}

/// Lector de inventario AAF acotado: valida la cabecera CFB,
/// sigue la cadena del directorio por la FAT (acotado, sin
/// ciclos) y enumera entradas. No interpreta el modelo de
/// objetos AAF (composiciones, esencias, efectos): eso queda
/// nombrado en `inventario.abstiene` hasta medirlo contra Avid;
/// importar fingiendo cortes sería pérdida silenciosa.
pub fn inventario_aaf(datos: &[u8]) -> Result<InventarioAaf> {
    const FIRMA: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    if datos.len() < 512 || datos[..8] != FIRMA {
        return Err(err(
            "AAF: no es un contenedor OLE2/CFB (firma ausente); abstención nombrada",
        ));
    }
    let u16le = |o: usize| u16::from_le_bytes([datos[o], datos[o + 1]]);
    let u32le = |o: usize| u32::from_le_bytes(datos[o..o + 4].try_into().unwrap());
    let sector = 1usize << u16le(30);
    if !(512..=4096).contains(&sector) || !sector.is_power_of_two() {
        return Err(err("AAF/CFB: tamaño de sector fuera de perfil"));
    }
    let n_fat = u32le(44) as usize;
    let primer_dir = u32le(48);
    if n_fat == 0 || n_fat > 4096 {
        return Err(err("AAF/CFB: número de sectores FAT fuera de presupuesto"));
    }
    let sector_en = |id: u32| -> Result<&[u8]> {
        let inicio = (id as usize + 1)
            .checked_mul(sector)
            .ok_or_else(|| err("AAF/CFB: sector desbordado"))?;
        datos
            .get(inicio..inicio + sector)
            .ok_or_else(|| err("AAF/CFB: sector fuera del archivo"))
    };
    // FAT desde el DIFAT de cabecera (109 entradas; DIFAT extra
    // queda nombrado como abstención si aparece).
    let mut fat: Vec<u32> = Vec::new();
    let mut abstiene = vec![
        "modelo de objetos AAF (composiciones, esencias, efectos, automatización) \
         no interpretado: sin medición contra Avid no se finge la línea de tiempo"
            .to_string(),
    ];
    for i in 0..109 {
        let id = u32le(76 + i * 4);
        if id >= 0xFFFF_FFFA {
            continue;
        }
        let s = sector_en(id)?;
        for j in 0..sector / 4 {
            fat.push(u32::from_le_bytes(s[j * 4..j * 4 + 4].try_into().unwrap()));
        }
    }
    if u32le(68) < 0xFFFF_FFFA {
        abstiene.push("DIFAT extendido no seguido por el lector acotado".into());
    }
    // Cadena del directorio con guarda de ciclos y presupuesto.
    let mut flujos = Vec::new();
    let mut actual = primer_dir;
    let mut visitados = std::collections::HashSet::new();
    while actual < 0xFFFF_FFFA {
        if !visitados.insert(actual) || visitados.len() > 4096 {
            return Err(err("AAF/CFB: cadena de directorio cíclica o desmedida"));
        }
        let s = sector_en(actual)?;
        for entrada in s.chunks_exact(128) {
            let nombre_len = u16::from_le_bytes([entrada[64], entrada[65]]) as usize;
            if nombre_len < 2 || nombre_len > 64 {
                continue;
            }
            let unidades: Vec<u16> = entrada[..nombre_len - 2]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let nombre = String::from_utf16_lossy(&unidades);
            let tipo = match entrada[66] {
                1 => "almacenamiento",
                2 => "flujo",
                5 => "raíz",
                otro => {
                    abstiene.push(format!("entrada «{nombre}» de tipo CFB {otro} no clasificada"));
                    "desconocido"
                }
            };
            let bytes = u64::from_le_bytes(entrada[120..128].try_into().unwrap());
            flujos.push((nombre, tipo.to_string(), bytes));
            if flujos.len() > 8192 {
                return Err(err("AAF/CFB: presupuesto de entradas de directorio"));
            }
        }
        actual = *fat
            .get(actual as usize)
            .ok_or_else(|| err("AAF/CFB: FAT sin entrada para el directorio"))?;
    }
    if flujos.is_empty() {
        return Err(err("AAF/CFB: directorio vacío; abstención"));
    }
    let inventario = Inventario {
        conserva: vec![format!(
            "contenedor CFB inventariado: {} entradas de directorio",
            flujos.len()
        )],
        transforma: vec![],
        abstiene,
        digest: String::new(),
    }
    .firmar_publico()?;
    Ok(InventarioAaf { flujos, inventario })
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
        assert!(leer_fcpxml("<fcpxml version=\"1.10\"><spine><asset-clip ref=\"r2\"/></spine></fcpxml>").is_err());
    }

    fn cfb_sintetico() -> Vec<u8> {
        // Cabecera 512 + FAT (sector 0) + directorio (sector 1).
        let mut datos = vec![0u8; 512 * 3];
        datos[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
        datos[30..32].copy_from_slice(&9u16.to_le_bytes()); // sector 512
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
                .any(|a| a.contains("modelo de objetos AAF"))
        );
        assert!(inventario_aaf(b"no es aaf").is_err());
        let mut ciclico = cfb_sintetico();
        ciclico[516..520].copy_from_slice(&1u32.to_le_bytes());
        assert!(inventario_aaf(&ciclico).is_err());
    }
}
