//! TTML (W3C Timed Text) entrada/salida sobre el mismo modelo que
//! SRT/WebVTT.
//!
//! Subconjunto soportado, con ida y vuelta exacta de modelo
//! (texto/tiempos/estilo básico/posición) y normalización textual
//! declarada al escribir (tiempos reloj `HH:MM:SS.mmm`, definiciones de
//! estilo/región sintetizadas desde el modelo, espacios colapsados
//! salvo `xml:space="preserve"`):
//! - Tiempos reloj (con fracción o fotogramas `HH:MM:SS:FF` si hay
//!   `ttp:frameRate`/`frameRateMultiplier`) y offset (`h/m/s/ms/f/t`,
//!   `f`/`t` exigen frameRate/tickRate), redondeo mitad-hacia-arriba al
//!   milisegundo. Contenedores `par`/`seq` con `begin/end/dur` de
//!   `body`/`div`; el intervalo del cue se intersecta con sus
//!   contenedores, como manda la semántica TTML.
//! - Estilo básico: `fontWeight`, `fontStyle`, `textDecoration`
//!   (underline/lineThrough), `color` (#rgb/#rrggbb/rgb()/nombres
//!   básicos), referencias `style` (clase del modelo, puntos = varias
//!   referencias) con herencia y resolución de cadenas.
//! - Posición: regiones con `origin`/`extent` (% o px, o `auto`),
//!   `textAlign`, `displayAlign`; origen → `position`/`line`, extent →
//!   `size`/`ttml_height`. Atributos de región en línea en `<p>`.
//! - `xml:id` de cue, `xml:lang`, `<br/>`, entidades XML y CDATA.
//!
//! `<metadata>` se preserva serializado canónicamente en el modelo y
//! se reemite tal cual (ida y vuelta sin pérdida).
//! Todo lo demás se rechaza explícitamente con línea, nunca se descarta
//! en silencio: `fontSize`/`fontFamily`, fondos no
//! transparentes, `writingMode`, tiempos `smpte`, spans temporizados,
//! definiciones de estilo/región sin uso, DOCTYPE y entidades
//! desconocidas. Al escribir, lo no representable (voz VTT, vertical,
//! coordenadas SRT, bloques VTT) también es error, no pérdida.
use super::*;

#[derive(Debug)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Child>,
    line: usize,
}
#[derive(Debug)]
enum Child {
    Element(Node),
    Text(String),
}
impl Node {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
    fn elements(&self) -> impl Iterator<Item = &Node> {
        self.children.iter().filter_map(|c| match c {
            Child::Element(n) => Some(n),
            Child::Text(_) => None,
        })
    }
    fn err(&self, msg: impl std::fmt::Display) -> Box<dyn std::error::Error + Send + Sync> {
        format!("TTML línea {}: {msg}", self.line).into()
    }
}

// ---------- parser XML mínimo, estricto ----------
struct Xml {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    nodes: usize,
}
impl Xml {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }
    fn starts_with(&self, s: &str) -> bool {
        s.chars().enumerate().all(|(i, c)| self.chars.get(self.pos + i) == Some(&c))
    }
    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }
    fn expect(&mut self, s: &str) -> Result<()> {
        if self.starts_with(s) {
            for _ in s.chars() {
                self.bump();
            }
            Ok(())
        } else {
            Err(format!("TTML línea {}: se esperaba «{s}»", self.line).into())
        }
    }
    fn skip_ws(&mut self) {
        while self.peek().is_some_and(|c| c.is_whitespace()) {
            self.bump();
        }
    }
    fn name(&mut self) -> Result<String> {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':') {
                out.push(c);
                self.bump();
            } else {
                break;
            }
        }
        if out.is_empty() {
            return Err(format!("TTML línea {}: nombre XML inválido", self.line).into());
        }
        Ok(out)
    }
    fn entity(&mut self) -> Result<char> {
        // Consume &...; with the leading & already peeked.
        let line = self.line;
        self.bump();
        let mut ent = String::new();
        loop {
            match self.bump() {
                Some(';') => break,
                Some(c) if ent.len() < 16 && (c.is_alphanumeric() || c == '#') => ent.push(c),
                _ => return Err(format!("TTML línea {line}: entidad mal formada").into()),
            }
        }
        let decoded = match ent.as_str() {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => ent
                .strip_prefix("#x")
                .or_else(|| ent.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        decoded.ok_or_else(|| format!("TTML línea {line}: entidad no soportada «&{ent};»").into())
    }
    fn attr_value(&mut self) -> Result<String> {
        let quote = self.bump().filter(|c| *c == '"' || *c == '\'');
        let Some(quote) = quote else {
            return Err(format!("TTML línea {}: valor de atributo sin comillas", self.line).into());
        };
        let mut out = String::new();
        loop {
            match self.peek() {
                None => return Err("TTML: atributo sin cerrar".into()),
                Some(c) if c == quote => {
                    self.bump();
                    return Ok(out);
                }
                Some('<') => {
                    return Err(
                        format!("TTML línea {}: «<» en valor de atributo", self.line).into()
                    )
                }
                Some('&') => out.push(self.entity()?),
                Some(c) => {
                    self.bump();
                    // XML attribute normalization: literal tab/newline -> space.
                    out.push(if matches!(c, '\t' | '\n' | '\r') { ' ' } else { c });
                }
            }
        }
    }
    fn comment(&mut self) -> Result<()> {
        self.expect("<!--")?;
        loop {
            if self.starts_with("-->") {
                return self.expect("-->");
            }
            if self.bump().is_none() {
                return Err("TTML: comentario sin cerrar".into());
            }
        }
    }
    fn element(&mut self, depth: usize) -> Result<Node> {
        if depth > 64 {
            return Err(format!("TTML línea {}: anidamiento excesivo", self.line).into());
        }
        self.nodes += 1;
        if self.nodes > 200_000 {
            return Err("TTML: demasiados elementos".into());
        }
        let line = self.line;
        self.expect("<")?;
        let raw_name = self.name()?;
        let name = raw_name.rsplit(':').next().unwrap_or(&raw_name).to_string();
        let mut attrs: Vec<(String, String)> = Vec::new();
        loop {
            self.skip_ws();
            match self.peek() {
                Some('/') => {
                    self.bump();
                    self.expect(">")?;
                    return Ok(Node { name, attrs, children: vec![], line });
                }
                Some('>') => {
                    self.bump();
                    break;
                }
                Some(_) => {
                    let attr_name = self.name()?;
                    if attrs.iter().any(|(n, _)| *n == attr_name) {
                        return Err(format!(
                            "TTML línea {line}: atributo duplicado «{attr_name}»"
                        )
                        .into());
                    }
                    self.skip_ws();
                    self.expect("=")?;
                    self.skip_ws();
                    let value = self.attr_value()?;
                    attrs.push((attr_name, value));
                }
                None => return Err("TTML: etiqueta sin cerrar".into()),
            }
        }
        let mut children = Vec::new();
        loop {
            match self.peek() {
                None => {
                    return Err(format!("TTML línea {line}: elemento <{name}> sin cerrar").into())
                }
                Some('<') => {
                    if self.starts_with("<!--") {
                        self.comment()?;
                    } else if self.starts_with("<![CDATA[") {
                        self.expect("<![CDATA[")?;
                        let mut text = String::new();
                        loop {
                            if self.starts_with("]]>") {
                                self.expect("]]>")?;
                                break;
                            }
                            match self.bump() {
                                Some(c) => text.push(c),
                                None => return Err("TTML: CDATA sin cerrar".into()),
                            }
                        }
                        children.push(Child::Text(text));
                    } else if self.starts_with("</") {
                        self.expect("</")?;
                        let close = self.name()?;
                        let close_local = close.rsplit(':').next().unwrap_or(&close);
                        self.skip_ws();
                        self.expect(">")?;
                        if close_local != name {
                            return Err(format!(
                                "TTML línea {}: cierre </{close}> no coincide con <{name}>",
                                self.line
                            )
                            .into());
                        }
                        return Ok(Node { name, attrs, children, line });
                    } else if self.starts_with("<!") || self.starts_with("<?") {
                        return Err(format!(
                            "TTML línea {}: declaración no soportada dentro del documento",
                            self.line
                        )
                        .into());
                    } else {
                        children.push(Child::Element(self.element(depth + 1)?));
                    }
                }
                Some(_) => {
                    let mut text = String::new();
                    while let Some(c) = self.peek() {
                        if c == '<' {
                            break;
                        }
                        if c == '&' {
                            text.push(self.entity()?);
                        } else {
                            text.push(c);
                            self.bump();
                        }
                    }
                    children.push(Child::Text(text));
                }
            }
        }
    }
    fn document(&mut self) -> Result<Node> {
        if self.peek() == Some('\u{feff}') {
            self.bump();
        }
        self.skip_ws();
        if self.starts_with("<?xml") {
            // XML declaration only, up to ?>.
            while !self.starts_with("?>") {
                if self.bump().is_none() {
                    return Err("TTML: declaración XML sin cerrar".into());
                }
            }
            self.expect("?>")?;
        }
        loop {
            self.skip_ws();
            if self.starts_with("<!--") {
                self.comment()?;
            } else {
                break;
            }
        }
        if self.starts_with("<!DOCTYPE") || self.starts_with("<!") {
            return Err(format!(
                "TTML línea {}: DOCTYPE no soportado (sin entidades externas)",
                self.line
            )
            .into());
        }
        if self.starts_with("<?") {
            return Err(format!(
                "TTML línea {}: instrucción de proceso no soportada",
                self.line
            )
            .into());
        }
        let root = self.element(0)?;
        loop {
            self.skip_ws();
            if self.starts_with("<!--") {
                self.comment()?;
            } else {
                break;
            }
        }
        if self.peek().is_some() {
            return Err(format!("TTML línea {}: contenido tras el elemento raíz", self.line).into());
        }
        Ok(root)
    }
}

// ---------- propiedades de estilo/región ----------
#[derive(Clone, Default, PartialEq)]
struct Props {
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    color: Option<String>,
    text_align: Option<String>,
    display_align: Option<String>,
    origin: Option<(String, String)>,
    extent: Option<(String, String)>,
}
impl Props {
    fn merge(&mut self, other: &Props) {
        if other.bold.is_some() { self.bold = other.bold; }
        if other.italic.is_some() { self.italic = other.italic; }
        if other.underline.is_some() { self.underline = other.underline; }
        if other.strike.is_some() { self.strike = other.strike; }
        if other.color.is_some() { self.color = other.color.clone(); }
        if other.text_align.is_some() { self.text_align = other.text_align.clone(); }
        if other.display_align.is_some() { self.display_align = other.display_align.clone(); }
        if other.origin.is_some() { self.origin = other.origin.clone(); }
        if other.extent.is_some() { self.extent = other.extent.clone(); }
    }
}

fn parse_color(node: &Node, v: &str) -> Result<String> {
    let v = v.trim();
    if let Some(hex) = v.strip_prefix('#') {
        let normalized = if hex.len() == 8 && hex[6..].eq_ignore_ascii_case("ff") {
            normalize_color(&format!("#{}", &hex[..6]))
        } else {
            normalize_color(v)
        };
        return normalized.ok_or_else(|| node.err(format!("color no soportado «{v}»")));
    }
    if let Some(inner) = v.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() == 3 {
            let mut rgb = [0u8; 3];
            for (i, part) in parts.iter().enumerate() {
                rgb[i] = part
                    .parse()
                    .map_err(|_| node.err(format!("color no soportado «{v}»")))?;
            }
            return Ok(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]));
        }
    }
    if let Some(inner) = v.strip_prefix("rgba(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() == 4 && matches!(parts[3], "1" | "1.0" | "255") {
            return parse_color(node, &format!("rgb({},{},{})", parts[0], parts[1], parts[2]));
        }
        return Err(node.err(format!("color con alfa no soportado «{v}»")));
    }
    let named = match v.to_ascii_lowercase().as_str() {
        "black" => "#000000", "white" => "#ffffff", "red" => "#ff0000",
        "green" => "#008000", "blue" => "#0000ff", "yellow" => "#ffff00",
        "cyan" | "aqua" => "#00ffff", "magenta" | "fuchsia" => "#ff00ff",
        "gray" | "grey" => "#808080", "silver" => "#c0c0c0",
        "maroon" => "#800000", "olive" => "#808000", "lime" => "#00ff00",
        "teal" => "#008080", "navy" => "#000080", "purple" => "#800080",
        "orange" => "#ffa500", "pink" => "#ffc0cb", "brown" => "#a52a2a",
        "gold" => "#ffd700",
        _ => return Err(node.err(format!("color no soportado «{v}»"))),
    };
    Ok(named.to_string())
}

fn valid_length(v: &str) -> bool {
    if v == "auto" {
        return true;
    }
    let Some(num) = v.strip_suffix('%').or_else(|| v.strip_suffix("px")) else {
        return false;
    };
    let num = num.strip_prefix('-').unwrap_or(num);
    let (int, frac) = match num.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (num, None),
    };
    !int.is_empty()
        && int.bytes().all(|b| b.is_ascii_digit())
        && frac.is_none_or(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
}
fn parse_pair(node: &Node, attr: &str, v: &str) -> Result<(String, String)> {
    let parts: Vec<&str> = v.split_whitespace().collect();
    if parts.len() != 2 || !parts.iter().all(|p| valid_length(p)) {
        return Err(node.err(format!(
            "{attr} no soportado «{v}» (se espera «x y» en % o px)"
        )));
    }
    Ok((parts[0].to_string(), parts[1].to_string()))
}

/// Lee los atributos `tts:*` soportados de un nodo. `region_attrs`
/// permite origin/extent/textAlign/displayAlign; sin él se rechazan.
/// Atributos con su valor por defecto exacto (fondo transparente,
/// opacidad 1, visibilidad visible, wrapOption wrap, showBackground
/// always, overflow hidden) se aceptan como no-op declarado.
fn parse_props(node: &Node, region_attrs: bool) -> Result<Props> {
    let mut props = Props::default();
    for (name, value) in &node.attrs {
        let Some(local) = name.strip_prefix("tts:") else { continue };
        let v = value.trim();
        match local {
            "fontWeight" => {
                props.bold = Some(match v {
                    "bold" => true,
                    "normal" => false,
                    _ => return Err(node.err(format!("fontWeight no soportado «{v}»"))),
                })
            }
            "fontStyle" => {
                props.italic = Some(match v {
                    "italic" => true,
                    "normal" => false,
                    _ => return Err(node.err(format!("fontStyle no soportado «{v}»"))),
                })
            }
            "textDecoration" => {
                let (mut u, mut s) = (false, false);
                for token in v.split_whitespace() {
                    match token {
                        "underline" => u = true,
                        "lineThrough" => s = true,
                        "none" => {}
                        _ => {
                            return Err(
                                node.err(format!("textDecoration no soportado «{v}»"))
                            )
                        }
                    }
                }
                props.underline = Some(u);
                props.strike = Some(s);
            }
            "color" => props.color = Some(parse_color(node, v)?),
            "textAlign" if region_attrs => {
                if !matches!(v, "left" | "center" | "right" | "start" | "end") {
                    return Err(node.err(format!("textAlign no soportado «{v}»")));
                }
                props.text_align = Some(v.to_string());
            }
            "displayAlign" if region_attrs => {
                if !matches!(v, "before" | "center" | "after") {
                    return Err(node.err(format!("displayAlign no soportado «{v}»")));
                }
                props.display_align = Some(v.to_string());
            }
            "origin" if region_attrs => props.origin = Some(parse_pair(node, "origin", v)?),
            "extent" if region_attrs => props.extent = Some(parse_pair(node, "extent", v)?),
            "backgroundColor" if v == "transparent" => {}
            "opacity" if matches!(v, "1" | "1.0") => {}
            "visibility" if v == "visible" => {}
            "wrapOption" if v == "wrap" => {}
            "showBackground" if v == "always" => {}
            "overflow" if v == "hidden" => {}
            _ => {
                return Err(node.err(format!(
                    "atributo tts:{local} no soportado en <{}>",
                    node.name
                )))
            }
        }
    }
    Ok(props)
}

/// Rechaza atributos fuera de la lista blanca del elemento.
fn check_attrs(node: &Node, allowed: &[&str]) -> Result<()> {
    for (name, _) in &node.attrs {
        if name.starts_with("tts:") || name.starts_with("xmlns") {
            continue; // tts:* se valida en parse_props; xmlns es declaración
        }
        if !allowed.contains(&name.as_str()) {
            return Err(node.err(format!("atributo «{name}» no soportado en <{}>", node.name)));
        }
    }
    Ok(())
}
fn no_tts(node: &Node) -> Result<()> {
    if let Some((name, _)) = node.attrs.iter().find(|(n, _)| n.starts_with("tts:")) {
        return Err(node.err(format!("atributo {name} no soportado en <{}>", node.name)));
    }
    Ok(())
}
fn no_text(node: &Node) -> Result<()> {
    for child in &node.children {
        if let Child::Text(t) = child {
            if !t.trim().is_empty() {
                return Err(node.err(format!("texto no soportado dentro de <{}>", node.name)));
            }
        }
    }
    Ok(())
}
fn xml_space(node: &Node, inherited: bool) -> Result<bool> {
    match node.attr("xml:space") {
        None => Ok(inherited),
        Some("preserve") => Ok(true),
        Some("default") => Ok(false),
        Some(v) => Err(node.err(format!("xml:space no soportado «{v}»"))),
    }
}
fn style_refs(node: &Node) -> Vec<String> {
    node.attr("style")
        .map(|s| s.split_whitespace().map(str::to_string).collect())
        .unwrap_or_default()
}

// ---------- tiempos ----------
#[derive(Clone, Copy, Default)]
struct Rates {
    frame_rate: Option<(i128, i128)>, // fps racional num/den
    tick_rate: Option<i128>,
}
fn round_div(num: i128, den: i128) -> i128 {
    // num >= 0, den > 0, mitad hacia arriba.
    (2 * num + den) / (2 * den)
}
fn parse_time(node: &Node, v: &str, rates: Rates) -> Result<i64> {
    let v = v.trim();
    let bad = || node.err(format!("tiempo TTML no soportado «{v}»"));
    let ms: i128 = if v.contains(':') {
        // Reloj: [HH:]MM:SS[.frac] o HH:MM:SS:FF
        let (main, frac) = match v.split_once('.') {
            Some((m, f)) => (m, Some(f)),
            None => (v, None),
        };
        let parts: Vec<&str> = main.split(':').collect();
        let num = |s: &str| -> Result<i128> {
            if s.is_empty() || s.len() > 9 || !s.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad());
            }
            Ok(s.parse().map_err(|_| bad())?)
        };
        let (h, m, sec, frames) = match parts.as_slice() {
            [m, s] => (0, num(m)?, num(s)?, None),
            [h, m, s] => (num(h)?, num(m)?, num(s)?, None),
            [h, m, s, f] => (num(h)?, num(m)?, num(s)?, Some(num(f)?)),
            _ => return Err(bad()),
        };
        if m >= 60 || sec >= 60 {
            return Err(bad());
        }
        let mut ms = ((h * 60 + m) * 60 + sec) * 1000;
        if let Some(frac) = frac {
            if frames.is_some()
                || frac.is_empty()
                || frac.len() > 9
                || !frac.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(bad());
            }
            let scale = 10i128.pow(frac.len() as u32);
            ms += round_div(frac.parse::<i128>().map_err(|_| bad())? * 1000, scale);
        }
        if let Some(frames) = frames {
            let (num_fps, den_fps) = rates
                .frame_rate
                .ok_or_else(|| node.err("tiempo en fotogramas sin ttp:frameRate"))?;
            if frames * den_fps >= num_fps {
                return Err(bad());
            }
            ms += round_div(frames * 1000 * den_fps, num_fps);
        }
        ms
    } else {
        // Offset: número + unidad.
        let split = v.find(|c: char| c.is_alphabetic()).ok_or_else(|| bad())?;
        let (number, unit) = v.split_at(split);
        let (int, frac) = match number.split_once('.') {
            Some((i, f)) => (i, Some(f)),
            None => (number, None),
        };
        if int.is_empty()
            || !int.bytes().all(|b| b.is_ascii_digit())
            || frac.is_some_and(|f| f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(bad());
        }
        let scale = frac.map_or(1, |f| 10i128.pow(f.len() as u32));
        let scaled: i128 = int.parse::<i128>().map_err(|_| bad())? * scale
            + frac.map_or(0, |f| f.parse().unwrap_or(0));
        match unit {
            "h" => round_div(scaled * 3_600_000, scale),
            "m" => round_div(scaled * 60_000, scale),
            "s" => round_div(scaled * 1000, scale),
            "ms" => round_div(scaled, scale),
            "f" => {
                if frac.is_some() {
                    return Err(bad());
                }
                let (num_fps, den_fps) = rates
                    .frame_rate
                    .ok_or_else(|| node.err("tiempo en fotogramas sin ttp:frameRate"))?;
                round_div(scaled * 1000 * den_fps, num_fps)
            }
            "t" => {
                if frac.is_some() {
                    return Err(bad());
                }
                let tick = rates
                    .tick_rate
                    .ok_or_else(|| node.err("tiempo en ticks sin ttp:tickRate"))?;
                round_div(scaled * 1000, tick)
            }
            _ => return Err(bad()),
        }
    };
    i64::try_from(ms).map_err(|_| bad())
}
struct Timing {
    begin: Option<i64>,
    end: Option<i64>,
    dur: Option<i64>,
}
fn timing(node: &Node, rates: Rates) -> Result<Timing> {
    let get = |name: &str| -> Result<Option<i64>> {
        node.attr(name).map(|v| parse_time(node, v, rates)).transpose()
    };
    Ok(Timing { begin: get("begin")?, end: get("end")?, dur: get("dur")? })
}

// ---------- interpretación ----------
struct Defs {
    styles: std::collections::BTreeMap<String, (Vec<String>, Props, usize)>,
    regions: std::collections::BTreeMap<String, (Vec<String>, Props, usize)>,
    used_styles: std::collections::BTreeSet<String>,
    used_regions: std::collections::BTreeSet<String>,
}
impl Defs {
    fn resolve_style(&mut self, id: &str, node: &Node, depth: usize) -> Result<Props> {
        if depth > 16 {
            return Err(node.err(format!("cadena de estilos demasiado profunda en «{id}»")));
        }
        let Some((refs, props, _)) = self.styles.get(id).cloned() else {
            return Err(node.err(format!("estilo «{id}» no definido")));
        };
        self.used_styles.insert(id.to_string());
        let mut out = Props::default();
        for r in &refs {
            let inherited = self.resolve_style(r, node, depth + 1)?;
            out.merge(&inherited);
        }
        out.merge(&props);
        Ok(out)
    }
    fn resolve_refs(&mut self, refs: &[String], node: &Node) -> Result<Props> {
        let mut out = Props::default();
        for r in refs {
            let props = self.resolve_style(r, node, 0)?;
            out.merge(&props);
        }
        Ok(out)
    }
    fn resolve_region(&mut self, id: &str, node: &Node) -> Result<Props> {
        let Some((refs, props, _)) = self.regions.get(id).cloned() else {
            return Err(node.err(format!("región «{id}» no definida")));
        };
        self.used_regions.insert(id.to_string());
        let mut out = self.resolve_refs(&refs, node)?;
        out.merge(&props);
        Ok(out)
    }
}

#[derive(Clone)]
struct Context {
    inherited: Props,
    region: Option<String>,
    preserve: bool,
    container_end: Option<i64>,
}

fn collect_cues(
    node: &Node,
    defs: &mut Defs,
    rates: Rates,
    ctx: &Context,
    base: i64,
    cues: &mut Vec<SubCue>,
) -> Result<()> {
    // node es body o div: contenedor de temporización.
    check_attrs(
        node,
        &["begin", "end", "dur", "style", "region", "timeContainer", "xml:lang", "xml:space"],
    )?;
    no_text(node)?;
    let own_props = {
        let mut p = defs.resolve_refs(&style_refs(node), node)?;
        p.merge(&parse_props(node, true)?);
        p
    };
    let mut ctx = ctx.clone();
    ctx.inherited.merge(&own_props);
    if let Some(region) = node.attr("region") {
        ctx.region = Some(region.trim().to_string());
    }
    ctx.preserve = xml_space(node, ctx.preserve)?;
    let seq = match node.attr("timeContainer") {
        None | Some("par") => false,
        Some("seq") => true,
        Some(v) => return Err(node.err(format!("timeContainer no soportado «{v}»"))),
    };
    let mut cursor = base;
    for child in node.elements() {
        match child.name.as_str() {
            "div" | "p" => {
                let t = timing(child, rates)?;
                let reference = if seq { cursor } else { base };
                let begin = reference + t.begin.unwrap_or(0);
                let end = match (t.end, t.dur) {
                    (Some(e), Some(d)) => Some((reference + e).min(begin + d)),
                    (Some(e), None) => Some(reference + e),
                    (None, Some(d)) => Some(begin + d),
                    (None, None) => ctx.container_end,
                };
                if child.name == "div" {
                    let mut child_ctx = ctx.clone();
                    child_ctx.container_end = match (ctx.container_end, end) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    };
                    collect_cues(child, defs, rates, &child_ctx, begin, cues)?;
                } else {
                    let Some(end) = end else {
                        return Err(child.err("cue sin end/dur ni fin de contenedor"));
                    };
                    if let Some(cue) = build_cue(child, defs, &ctx, begin, end)? {
                        cues.push(cue);
                        if cues.len() > MAX_CUES {
                            return Err("Demasiados subtítulos".into());
                        }
                    }
                }
                if seq {
                    cursor = end.unwrap_or(begin);
                }
            }
            other => {
                return Err(child.err(format!("elemento <{other}> no soportado en <{}>", node.name)))
            }
        }
    }
    Ok(())
}

fn build_cue(
    node: &Node,
    defs: &mut Defs,
    ctx: &Context,
    begin: i64,
    end: i64,
) -> Result<Option<SubCue>> {
    check_attrs(
        node,
        &["begin", "end", "dur", "style", "region", "xml:id", "xml:lang", "xml:space"],
    )?;
    if end <= begin {
        return Err(node.err("el fin no supera el inicio"));
    }
    // Intersección con el contenedor: fuera de él el cue nunca se muestra.
    let end = ctx.container_end.map_or(end, |c| end.min(c));
    if end <= begin {
        return Ok(None);
    }
    let refs = style_refs(node);
    let mut inherited = ctx.inherited.clone();
    inherited.merge(&defs.resolve_refs(&refs, node)?);
    let inline = parse_props(node, true)?;
    inherited.merge(&inline);
    let region_id = node
        .attr("region")
        .map(|r| r.trim().to_string())
        .or_else(|| ctx.region.clone());
    let mut region_props = match &region_id {
        Some(id) => defs.resolve_region(id, node)?,
        None => Props::default(),
    };
    // Lo heredado/en línea de región (origin/extent/align) manda sobre la
    // definición de región; el resto de propiedades ya va en `inherited`.
    let mut settings = Settings::default();
    region_props.merge(&Props {
        text_align: inherited.text_align.clone(),
        display_align: inherited.display_align.clone(),
        origin: inherited.origin.clone(),
        extent: inherited.extent.clone(),
        ..Default::default()
    });
    settings.region = region_id;
    if let Some((x, y)) = &region_props.origin {
        if x != "auto" {
            settings.position = Some(x.clone());
        }
        if y != "auto" {
            settings.line = Some(y.clone());
        }
    }
    if let Some((w, h)) = &region_props.extent {
        if w != "auto" {
            settings.size = Some(w.clone());
        }
        if h != "auto" {
            settings.ttml_height = Some(h.clone());
        }
    }
    settings.align = region_props.text_align.clone();
    settings.ttml_display_align = region_props.display_align.clone();

    let preserve = xml_space(node, ctx.preserve)?;
    let mut lines: Vec<Vec<Span>> = vec![Vec::new()];
    let class = if refs.is_empty() { None } else { Some(refs.join(".")) };
    collect_spans(node, defs, &inherited, &class, preserve, &mut lines)?;
    // Normalización de espacios por línea (salvo preserve): recorta los
    // extremos y descarta tramos vacíos; fusiona tramos adyacentes con
    // el mismo estilo.
    for line in &mut lines {
        if !preserve {
            if let Some(first) = line.first_mut() {
                first.text = first.text.trim_start_matches(' ').to_string();
            }
            if let Some(last) = line.last_mut() {
                last.text = last.text.trim_end_matches(' ').to_string();
            }
        }
        line.retain(|s| !s.text.is_empty());
        let mut merged: Vec<Span> = Vec::new();
        for span in line.drain(..) {
            match merged.last_mut() {
                Some(prev)
                    if prev.bold == span.bold
                        && prev.italic == span.italic
                        && prev.underline == span.underline
                        && prev.strike == span.strike
                        && prev.color == span.color
                        && prev.class == span.class
                        && prev.voice == span.voice =>
                {
                    prev.text.push_str(&span.text);
                }
                _ => merged.push(span),
            }
        }
        if merged.is_empty() {
            merged.push(Span::plain(""));
        }
        *line = merged;
    }
    let cue = SubCue {
        id: node.attr("xml:id").map(str::to_string),
        start_ms: begin,
        end_ms: end,
        settings,
        lines,
    };
    if cue.char_count() > MAX_CUE_CHARS || cue.plain_text().trim().is_empty() {
        return Err(node.err("texto de subtítulo vacío o demasiado largo"));
    }
    Ok(Some(cue))
}

fn collect_spans(
    node: &Node,
    defs: &mut Defs,
    inherited: &Props,
    class: &Option<String>,
    preserve: bool,
    lines: &mut Vec<Vec<Span>>,
) -> Result<()> {
    for child in &node.children {
        match child {
            Child::Text(text) => {
                let text = if preserve {
                    text.clone()
                } else {
                    text.split_whitespace().collect::<Vec<_>>().join(" ")
                        + if text.ends_with(char::is_whitespace) && !text.trim().is_empty() {
                            " "
                        } else {
                            ""
                        }
                };
                // El colapso pierde el espacio inicial tras una etiqueta;
                // se restaura si el texto crudo empezaba con espacio y la
                // línea ya tiene contenido.
                let text = if !preserve
                    && text.starts_with(|c: char| !c.is_whitespace())
                    && node_text_starts_with_space(text_raw(node, child))
                    && lines.last().is_some_and(|l| !l.is_empty())
                {
                    format!(" {text}")
                } else {
                    text
                };
                if !text.is_empty() {
                    lines.last_mut().expect("línea actual").push(Span {
                        text,
                        bold: inherited.bold.unwrap_or(false),
                        italic: inherited.italic.unwrap_or(false),
                        underline: inherited.underline.unwrap_or(false),
                        strike: inherited.strike.unwrap_or(false),
                        color: inherited.color.clone(),
                        class: class.clone(),
                        voice: None,
                    });
                }
            }
            Child::Element(el) => match el.name.as_str() {
                "br" => {
                    check_attrs(el, &[])?;
                    no_tts(el)?;
                    if !el.children.is_empty() {
                        return Err(el.err("<br> con contenido no soportado"));
                    }
                    lines.push(Vec::new());
                }
                "span" => {
                    check_attrs(el, &["style", "xml:lang", "xml:space"])?;
                    if el.attr("begin").is_some() || el.attr("end").is_some() || el.attr("dur").is_some() {
                        return Err(el.err("span temporizado no soportado"));
                    }
                    let refs = style_refs(el);
                    let mut props = inherited.clone();
                    props.merge(&defs.resolve_refs(&refs, el)?);
                    props.merge(&parse_props(el, false)?);
                    let class = if refs.is_empty() {
                        class.clone()
                    } else {
                        Some(refs.join("."))
                    };
                    let preserve = xml_space(el, preserve)?;
                    collect_spans(el, defs, &props, &class, preserve, lines)?;
                }
                other => {
                    return Err(el.err(format!("elemento <{other}> no soportado en texto")))
                }
            },
        }
    }
    Ok(())
}
fn text_raw<'a>(_node: &Node, child: &'a Child) -> &'a str {
    match child {
        Child::Text(t) => t,
        Child::Element(_) => "",
    }
}
fn node_text_starts_with_space(raw: &str) -> bool {
    raw.starts_with(char::is_whitespace)
}

pub fn parse_ttml(raw: &str) -> Result<Document> {
    if raw.len() > MAX_BYTES {
        return Err("Archivo de subtítulos demasiado grande".into());
    }
    let mut xml = Xml { chars: raw.chars().collect(), pos: 0, line: 1, nodes: 0 };
    let root = xml.document()?;
    if root.name != "tt" {
        return Err(root.err(format!("raíz <{}> no es TTML (<tt>)", root.name)));
    }
    check_attrs(
        &root,
        &[
            "xml:lang",
            "xml:space",
            "ttp:frameRate",
            "ttp:frameRateMultiplier",
            "ttp:tickRate",
            "ttp:timeBase",
        ],
    )?;
    no_tts(&root)?;
    no_text(&root)?;
    if let Some(base) = root.attr("ttp:timeBase") {
        if base != "media" {
            return Err(root.err(format!("ttp:timeBase «{base}» no soportado")));
        }
    }
    let positive_int = |name: &str| -> Result<Option<i128>> {
        match root.attr(name) {
            None => Ok(None),
            Some(v) => {
                let n: i128 = v
                    .trim()
                    .parse()
                    .map_err(|_| root.err(format!("{name} inválido «{v}»")))?;
                if n <= 0 {
                    return Err(root.err(format!("{name} debe ser positivo")));
                }
                Ok(Some(n))
            }
        }
    };
    let frame_rate = match positive_int("ttp:frameRate")? {
        None => {
            if root.attr("ttp:frameRateMultiplier").is_some() {
                return Err(root.err("ttp:frameRateMultiplier sin ttp:frameRate"));
            }
            None
        }
        Some(rate) => {
            let (num, den) = match root.attr("ttp:frameRateMultiplier") {
                None => (1, 1),
                Some(v) => {
                    let parts: Vec<&str> = v.split_whitespace().collect();
                    if parts.len() != 2 {
                        return Err(root.err("ttp:frameRateMultiplier inválido"));
                    }
                    let parse = |s: &str| -> Result<i128> {
                        let n: i128 =
                            s.parse().map_err(|_| root.err("ttp:frameRateMultiplier inválido"))?;
                        if n <= 0 {
                            return Err(root.err("ttp:frameRateMultiplier debe ser positivo"));
                        }
                        Ok(n)
                    };
                    (parse(parts[0])?, parse(parts[1])?)
                }
            };
            Some((rate * num, den))
        }
    };
    let rates = Rates { frame_rate, tick_rate: positive_int("ttp:tickRate")? };

    let mut defs = Defs {
        styles: Default::default(),
        regions: Default::default(),
        used_styles: Default::default(),
        used_regions: Default::default(),
    };
    let mut body: Option<&Node> = None;
    let mut seen_head = false;
    let mut ttml_metadata: Option<String> = None;
    for child in root.elements() {
        match child.name.as_str() {
            "head" => {
                if seen_head || body.is_some() {
                    return Err(child.err("<head> duplicado o tras <body>"));
                }
                seen_head = true;
                check_attrs(child, &[])?;
                no_tts(child)?;
                no_text(child)?;
                for section in child.elements() {
                    match section.name.as_str() {
                        "styling" | "layout" => {
                            check_attrs(section, &[])?;
                            no_tts(section)?;
                            no_text(section)?;
                            for def in section.elements() {
                                let expected =
                                    if section.name == "styling" { "style" } else { "region" };
                                if def.name != expected {
                                    return Err(def.err(format!(
                                        "elemento <{}> no soportado en <{}>",
                                        def.name, section.name
                                    )));
                                }
                                check_attrs(def, &["xml:id", "style"])?;
                                no_text(def)?;
                                if !def.elements().next().is_none() {
                                    return Err(def.err("definición con elementos hijos no soportada"));
                                }
                                let Some(id) = def.attr("xml:id") else {
                                    return Err(def.err("definición sin xml:id"));
                                };
                                let props = parse_props(def, true)?;
                                let map = if expected == "style" {
                                    &mut defs.styles
                                } else {
                                    &mut defs.regions
                                };
                                if map
                                    .insert(id.to_string(), (style_refs(def), props, def.line))
                                    .is_some()
                                {
                                    return Err(def.err(format!("xml:id duplicado «{id}»")));
                                }
                            }
                        }
                        "metadata" => {
                            // Preservado, no interpretado: se serializa
                            // canónicamente desde el árbol parseado y
                            // se reemite tal cual al escribir.
                            if ttml_metadata.is_some() {
                                return Err(section.err("<metadata> duplicado"));
                            }
                            let serialized = serialize_node(section);
                            if serialized.len() > 65_536 {
                                return Err(section.err("<metadata> supera 64 KiB"));
                            }
                            ttml_metadata = Some(serialized);
                        }
                        other => {
                            return Err(section.err(format!("elemento <{other}> no soportado en <head>")))
                        }
                    }
                }
            }
            "body" => {
                if body.is_some() {
                    return Err(child.err("<body> duplicado"));
                }
                body = Some(child);
            }
            other => return Err(child.err(format!("elemento <{other}> no soportado en <tt>"))),
        }
    }
    let Some(body) = body else {
        return Err(root.err("TTML sin <body>"));
    };
    let body_timing = timing(body, rates)?;
    let base = body_timing.begin.unwrap_or(0);
    let container_end = match (body_timing.end, body_timing.dur) {
        (Some(e), Some(d)) => Some(e.min(base + d)),
        (Some(e), None) => Some(e),
        (None, Some(d)) => Some(base + d),
        (None, None) => None,
    };
    let ctx = Context {
        inherited: Props::default(),
        region: None,
        preserve: xml_space(&root, false)?,
        container_end,
    };
    let mut cues = Vec::new();
    collect_cues(body, &mut defs, rates, &ctx, base, &mut cues)?;
    if cues.is_empty() {
        return Err("No hay subtítulos".into());
    }
    // Sin pérdida silenciosa: definiciones sin uso no caben en el modelo.
    for (id, (_, _, line)) in &defs.styles {
        if !defs.used_styles.contains(id) {
            return Err(format!("TTML línea {line}: estilo «{id}» sin uso no soportado").into());
        }
    }
    for (id, (_, _, line)) in &defs.regions {
        if !defs.used_regions.contains(id) {
            return Err(format!("TTML línea {line}: región «{id}» sin uso no soportada").into());
        }
    }
    // xml:id globalmente único entre cues y definiciones.
    let mut ids = std::collections::BTreeSet::new();
    for cue in &cues {
        if let Some(id) = &cue.id {
            if !ids.insert(id.clone())
                || defs.styles.contains_key(id)
                || defs.regions.contains_key(id)
            {
                return Err(format!("TTML: xml:id duplicado «{id}»").into());
            }
        }
    }
    Ok(Document {
        header: vec![],
        blocks: vec![],
        cues,
        lang: root.attr("xml:lang").map(str::to_string),
        ttml_metadata,
    })
}

/// Serialización canónica de un subárbol (para `<metadata>`):
/// atributos en orden de aparición escapados, texto escapado,
/// elementos vacíos como `<x/>`. Reparsear lo serializado produce
/// el mismo árbol y la misma serialización (ida y vuelta estable).
fn serialize_node(node: &Node) -> String {
    let mut out = format!("<{}", node.name);
    for (name, value) in &node.attrs {
        out += &format!(" {name}=\"{}\"", escape_attr(value));
    }
    if node.children.is_empty() {
        out += "/>";
        return out;
    }
    out += ">";
    for child in &node.children {
        match child {
            Child::Element(n) => out += &serialize_node(n),
            Child::Text(t) => out += &escape_text(t),
        }
    }
    out += &format!("</{}>", node.name);
    out
}

// ---------- escritura ----------
fn escape_text(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}
fn escape_attr(s: &str) -> String {
    escape_text(s).replace('"', "&quot;")
}
fn valid_xml_id(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}
fn clock(ms: i64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}
fn props_attrs(props: &Props, region_attrs: bool) -> String {
    let mut out = String::new();
    if let Some(b) = props.bold {
        out += &format!(" tts:fontWeight=\"{}\"", if b { "bold" } else { "normal" });
    }
    if let Some(i) = props.italic {
        out += &format!(" tts:fontStyle=\"{}\"", if i { "italic" } else { "normal" });
    }
    if props.underline.is_some() || props.strike.is_some() {
        let mut tokens = Vec::new();
        if props.underline == Some(true) {
            tokens.push("underline");
        }
        if props.strike == Some(true) {
            tokens.push("lineThrough");
        }
        if tokens.is_empty() {
            tokens.push("none");
        }
        out += &format!(" tts:textDecoration=\"{}\"", tokens.join(" "));
    }
    if let Some(color) = &props.color {
        out += &format!(" tts:color=\"{color}\"");
    }
    if region_attrs {
        if let Some((x, y)) = &props.origin {
            out += &format!(" tts:origin=\"{x} {y}\"");
        }
        if let Some((w, h)) = &props.extent {
            out += &format!(" tts:extent=\"{w} {h}\"");
        }
        if let Some(align) = &props.text_align {
            out += &format!(" tts:textAlign=\"{align}\"");
        }
        if let Some(align) = &props.display_align {
            out += &format!(" tts:displayAlign=\"{align}\"");
        }
    }
    out
}
fn span_props(span: &Span) -> Props {
    Props {
        bold: span.bold.then_some(true),
        italic: span.italic.then_some(true),
        underline: span.underline.then_some(true),
        strike: span.strike.then_some(true),
        color: span.color.clone(),
        ..Default::default()
    }
}
/// Propiedades en línea necesarias para que `span` se vea como es,
/// dada la definición de su clase. Error si haría falta «desactivar»
/// un color de clase, que TTML no puede expresar.
fn span_overrides(span: &Span, class_def: Option<&Props>) -> Result<Props> {
    let Some(def) = class_def else {
        return Ok(span_props(span));
    };
    let mut out = Props::default();
    if def.bold.unwrap_or(false) != span.bold {
        out.bold = Some(span.bold);
    }
    if def.italic.unwrap_or(false) != span.italic {
        out.italic = Some(span.italic);
    }
    if def.underline.unwrap_or(false) != span.underline
        || def.strike.unwrap_or(false) != span.strike
    {
        out.underline = Some(span.underline);
        out.strike = Some(span.strike);
    }
    match (&def.color, &span.color) {
        (a, b) if a == b => {}
        (_, Some(color)) => out.color = Some(color.clone()),
        (Some(_), None) => {
            return Err(
                "TTML: no se puede desactivar el color de una clase en un tramo".into(),
            )
        }
        (None, None) => {}
    }
    Ok(out)
}
fn region_props_of(cue: &SubCue) -> Result<Props> {
    let s = &cue.settings;
    let mut props = Props::default();
    let (mut align, mut display) = (s.align.clone(), s.ttml_display_align.clone());
    let mut origin = match (&s.position, &s.line) {
        (None, None) => None,
        (x, y) => Some((
            x.clone().unwrap_or_else(|| "auto".into()),
            y.clone().unwrap_or_else(|| "auto".into()),
        )),
    };
    if let Some((x, y)) = s.srt_pos {
        if origin.is_some() {
            return Err("TTML: posición SRT y posición VTT/TTML en conflicto".into());
        }
        origin = Some((format!("{x}px"), format!("{y}px")));
    }
    if let Some(an) = s.srt_align {
        if align.is_some() || display.is_some() {
            return Err("TTML: alineación SRT y alineación VTT/TTML en conflicto".into());
        }
        // Rejilla ASS \an1..\an9 -> textAlign + displayAlign (declarado:
        // al volver se lee como align/displayAlign, no como \anN).
        align = Some(
            match an {
                1 | 4 | 7 => "left",
                2 | 5 | 8 => "center",
                3 | 6 | 9 => "right",
                _ => return Err("TTML: alineación SRT fuera de rango".into()),
            }
            .to_string(),
        );
        display = Some(
            match an {
                1..=3 => "after",
                4..=6 => "center",
                _ => "before",
            }
            .to_string(),
        );
    }
    if s.srt_coords.is_some() {
        return Err("TTML: coordenadas SRT no representables".into());
    }
    if s.vertical.is_some() {
        return Err("TTML: texto vertical VTT no representable".into());
    }
    for value in [&origin.as_ref().map(|(x, _)| x), &origin.as_ref().map(|(_, y)| y)]
        .into_iter()
        .flatten()
    {
        if !valid_length(value) {
            return Err(format!("TTML: posición no representable «{value}»").into());
        }
    }
    let extent = match (&s.size, &s.ttml_height) {
        (None, None) => None,
        (w, h) => Some((
            w.clone().unwrap_or_else(|| "auto".into()),
            h.clone().unwrap_or_else(|| "auto".into()),
        )),
    };
    if let Some((w, h)) = &extent {
        if !valid_length(w) || !valid_length(h) {
            return Err("TTML: tamaño de región no representable".into());
        }
    }
    if let Some(a) = &align {
        if !matches!(a.as_str(), "left" | "center" | "right" | "start" | "end") {
            return Err(format!("TTML: alineación no representable «{a}»").into());
        }
    }
    if let Some(d) = &display {
        if !matches!(d.as_str(), "before" | "center" | "after") {
            return Err(format!("TTML: displayAlign no representable «{d}»").into());
        }
    }
    props.origin = origin;
    props.extent = extent;
    props.text_align = align;
    props.display_align = display;
    Ok(props)
}

pub fn write_ttml(doc: &Document) -> Result<String> {
    if !doc.header.is_empty() || !doc.blocks.is_empty() {
        return Err("TTML: cabecera/bloques WebVTT no representables".into());
    }
    if doc.cues.is_empty() {
        return Err("No hay subtítulos".into());
    }
    if let Some(lang) = &doc.lang {
        if lang.is_empty() || !lang.chars().all(|c| c.is_alphabetic() || c == '-') {
            return Err("TTML: idioma no representable".into());
        }
    }
    // Definiciones de clase y región desde el primer uso; el resto de
    // cues/tramos emite diferencias en línea.
    let mut class_defs: std::collections::BTreeMap<String, Props> = Default::default();
    let mut region_defs: std::collections::BTreeMap<String, Props> = Default::default();
    let mut ids = std::collections::BTreeSet::new();
    for cue in &doc.cues {
        if cue.start_ms < 0 || cue.end_ms <= cue.start_ms {
            return Err("TTML: tiempos de cue inválidos".into());
        }
        if let Some(id) = &cue.id {
            if !valid_xml_id(id) || !ids.insert(id.clone()) {
                return Err(format!("TTML: identificador de cue no representable «{id}»").into());
            }
        }
        if let Some(region) = &cue.settings.region {
            if !valid_xml_id(region) {
                return Err(format!("TTML: región no representable «{region}»").into());
            }
            region_defs.entry(region.clone()).or_insert(region_props_of(cue)?);
        }
        for line in &cue.lines {
            for span in line {
                if span.voice.is_some() {
                    return Err("TTML: voz WebVTT no representable".into());
                }
                if span.text.chars().any(|c| c.is_control() && c != '\t') {
                    return Err("TTML: carácter de control en el texto".into());
                }
                if let Some(class) = &span.class {
                    for part in class.split('.') {
                        if !valid_xml_id(part) {
                            return Err(format!("TTML: clase no representable «{class}»").into());
                        }
                        class_defs.entry(part.to_string()).or_insert_with(|| span_props(span));
                    }
                }
            }
        }
    }
    for id in class_defs.keys().chain(region_defs.keys()) {
        if ids.contains(id) {
            return Err(format!("TTML: xml:id en conflicto «{id}»").into());
        }
    }
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tt xmlns=\"http://www.w3.org/ns/ttml\" xmlns:tts=\"http://www.w3.org/ns/ttml#styling\"",
    );
    if let Some(lang) = &doc.lang {
        out += &format!(" xml:lang=\"{}\"", escape_attr(lang));
    }
    out += ">\n";
    if let Some(metadata) = &doc.ttml_metadata {
        // Validación: debe reparsear como un único <metadata> y su
        // serialización canónica debe coincidir; nada de markup
        // arbitrario inyectado en la cabecera.
        if metadata.len() > 65_536 {
            return Err("TTML: <metadata> supera 64 KiB".into());
        }
        let mut xml = Xml {
            chars: metadata.chars().collect(),
            pos: 0,
            line: 1,
            nodes: 0,
        };
        let node = xml.element(0)?;
        xml.skip_ws();
        if node.name != "metadata" || xml.peek().is_some() || serialize_node(&node) != *metadata {
            return Err("TTML: <metadata> no canónico".into());
        }
    }
    if doc.ttml_metadata.is_some() || !class_defs.is_empty() || !region_defs.is_empty() {
        out += "<head>\n";
        if let Some(metadata) = &doc.ttml_metadata {
            out += metadata;
            out += "\n";
        }
        if !class_defs.is_empty() {
            out += "<styling>\n";
            for (id, props) in &class_defs {
                out += &format!("<style xml:id=\"{id}\"{}/>\n", props_attrs(props, false));
            }
            out += "</styling>\n";
        }
        if !region_defs.is_empty() {
            out += "<layout>\n";
            for (id, props) in &region_defs {
                out += &format!("<region xml:id=\"{id}\"{}/>\n", props_attrs(props, true));
            }
            out += "</layout>\n";
        }
        out += "</head>\n";
    }
    out += "<body>\n<div>\n";
    for cue in &doc.cues {
        let mut attrs = String::new();
        if let Some(id) = &cue.id {
            attrs += &format!(" xml:id=\"{}\"", escape_attr(id));
        }
        attrs += &format!(" begin=\"{}\" end=\"{}\"", clock(cue.start_ms), clock(cue.end_ms));
        if let Some(region) = &cue.settings.region {
            attrs += &format!(" region=\"{}\"", escape_attr(region));
        }
        // Diferencias de posición/alineación frente a la definición de
        // región (o todo, si el cue no tiene región) van en línea.
        let mine = region_props_of(cue)?;
        let def = cue.settings.region.as_ref().and_then(|r| region_defs.get(r));
        let mut inline = Props::default();
        match def {
            None => inline = mine,
            Some(def) => {
                if mine.origin != def.origin {
                    inline.origin = mine.origin.clone();
                }
                if mine.extent != def.extent {
                    inline.extent = mine.extent.clone();
                }
                if mine.text_align != def.text_align {
                    inline.text_align = mine.text_align.clone();
                }
                if mine.display_align != def.display_align {
                    inline.display_align = mine.display_align.clone();
                }
                if (mine.origin.is_none() && def.origin.is_some())
                    || (mine.extent.is_none() && def.extent.is_some())
                    || (mine.text_align.is_none() && def.text_align.is_some())
                    || (mine.display_align.is_none() && def.display_align.is_some())
                {
                    return Err(
                        "TTML: no se puede desactivar la posición de la región en un cue"
                            .into(),
                    );
                }
            }
        }
        attrs += &props_attrs(&inline, true);
        let preserve = cue.lines.iter().flatten().any(|s| {
            s.text.starts_with(' ')
                || s.text.ends_with(' ')
                || s.text.contains("  ")
                || s.text.contains('\t')
        });
        if preserve {
            attrs += " xml:space=\"preserve\"";
        }
        out += &format!("<p{attrs}>");
        for (i, line) in cue.lines.iter().enumerate() {
            if i > 0 {
                out += "<br/>";
            }
            // Fusiona adyacentes idénticos: es la forma que el parser
            // devuelve, así la ida y vuelta es estable.
            let mut merged: Vec<Span> = Vec::new();
            for span in line {
                match merged.last_mut() {
                    Some(prev)
                        if prev.bold == span.bold
                            && prev.italic == span.italic
                            && prev.underline == span.underline
                            && prev.strike == span.strike
                            && prev.color == span.color
                            && prev.class == span.class =>
                    {
                        prev.text.push_str(&span.text);
                    }
                    _ => merged.push(span.clone()),
                }
            }
            for span in &merged {
                if span.text.is_empty() {
                    continue;
                }
                let class_def = span
                    .class
                    .as_ref()
                    .and_then(|c| c.split('.').next())
                    .and_then(|first| class_defs.get(first));
                // Con varias clases, la definición que manda es la
                // fusión en orden; se calcula para las diferencias.
                let merged_def = span.class.as_ref().map(|c| {
                    let mut p = Props::default();
                    for part in c.split('.') {
                        if let Some(d) = class_defs.get(part) {
                            p.merge(d);
                        }
                    }
                    p
                });
                let overrides = span_overrides(span, merged_def.as_ref().or(class_def))?;
                let style_attr = span
                    .class
                    .as_ref()
                    .map(|c| format!(" style=\"{}\"", c.replace('.', " ")))
                    .unwrap_or_default();
                let inline_attrs = props_attrs(&overrides, false);
                if style_attr.is_empty() && inline_attrs.is_empty() {
                    out += &escape_text(&span.text);
                } else {
                    out += &format!(
                        "<span{style_attr}{inline_attrs}>{}</span>",
                        escape_text(&span.text)
                    );
                }
            }
        }
        out += "</p>\n";
    }
    out += "</div>\n</body>\n</tt>\n";
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KNOWN: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<tt xmlns="http://www.w3.org/ns/ttml" xmlns:tts="http://www.w3.org/ns/ttml#styling" xml:lang="es">
<head>
<styling>
<style xml:id="base" tts:color="#FFFFFF" tts:fontWeight="bold"/>
<style xml:id="enfasis" style="base" tts:fontStyle="italic"/>
</styling>
<layout>
<region xml:id="abajo" tts:origin="10% 80%" tts:extent="80% 15%" tts:textAlign="center" tts:displayAlign="after"/>
</layout>
</head>
<body>
<div begin="1s">
<p xml:id="c1" begin="00:00:01.500" end="00:00:04.000" region="abajo">Hola <span style="enfasis">mundo</span><br/>segunda &amp; línea</p>
<p begin="5s" dur="2.5s" region="abajo"><span tts:textDecoration="underline lineThrough" tts:color="rgb(255,0,0)">tachado</span></p>
</div>
</body>
</tt>
"##;

    #[test]
    fn ttml_known_document_round_trip_exact() {
        let doc = parse_ttml(KNOWN).unwrap();
        assert_eq!(doc.lang.as_deref(), Some("es"));
        assert_eq!(doc.cues.len(), 2);
        let c1 = &doc.cues[0];
        assert_eq!(c1.id.as_deref(), Some("c1"));
        // div begin=1s desplaza: 1.5s -> 2500ms, fin 4s -> 5000ms.
        assert_eq!((c1.start_ms, c1.end_ms), (2500, 5000));
        assert_eq!(c1.settings.region.as_deref(), Some("abajo"));
        assert_eq!(c1.settings.position.as_deref(), Some("10%"));
        assert_eq!(c1.settings.line.as_deref(), Some("80%"));
        assert_eq!(c1.settings.size.as_deref(), Some("80%"));
        assert_eq!(c1.settings.ttml_height.as_deref(), Some("15%"));
        assert_eq!(c1.settings.align.as_deref(), Some("center"));
        assert_eq!(c1.settings.ttml_display_align.as_deref(), Some("after"));
        assert_eq!(c1.plain_text(), "Hola mundo\nsegunda & línea");
        let mundo = &c1.lines[0][1];
        assert_eq!(mundo.text, "mundo");
        assert!(mundo.bold && mundo.italic);
        assert_eq!(mundo.color.as_deref(), Some("#ffffff"));
        assert_eq!(mundo.class.as_deref(), Some("enfasis"));
        let c2 = &doc.cues[1];
        assert_eq!((c2.start_ms, c2.end_ms), (6000, 8500));
        let tachado = &c2.lines[0][0];
        assert!(tachado.underline && tachado.strike);
        assert_eq!(tachado.color.as_deref(), Some("#ff0000"));
        // Ida y vuelta de modelo exacta y escritura estable.
        let written = write_ttml(&doc).unwrap();
        let reparsed = parse_ttml(&written).unwrap();
        assert_eq!(reparsed, doc);
        assert_eq!(write_ttml(&reparsed).unwrap(), written);
        // parse_auto detecta TTML.
        assert_eq!(parse_auto(KNOWN).unwrap(), doc);
    }

    #[test]
    fn ttml_time_expressions_known_values() {
        let doc = parse_ttml(
            r##"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttp="http://www.w3.org/ns/ttml#parameter" ttp:frameRate="30" ttp:frameRateMultiplier="1000 1001" ttp:tickRate="1000">
<body><div>
<p begin="0.5s" end="1500ms">a</p>
<p begin="00:01:02.250" end="2m">b</p>
<p begin="00:00:10:15" end="00:00:12:00">c</p>
<p begin="2000t" end="3s">d</p>
<p begin="90f" end="4s">e</p>
</div></body></tt>"##,
        )
        .unwrap();
        let times: Vec<(i64, i64)> =
            doc.cues.iter().map(|c| (c.start_ms, c.end_ms)).collect();
        // 15 fotogramas a 29.97 = 500.5ms -> 501 (mitad hacia arriba);
        // 90 fotogramas a 29.97 = 3003.003ms -> 3003.
        assert_eq!(
            times,
            vec![(500, 1500), (62250, 120000), (10501, 12000), (2000, 3000), (3003, 4000)]
        );
        // Sin frameRate/tickRate, f/t y reloj con fotogramas se rechazan.
        for bad in [
            r##"<tt><body><div><p begin="10f" end="2s">x</p></div></body></tt>"##,
            r##"<tt><body><div><p begin="10t" end="2s">x</p></div></body></tt>"##,
            r##"<tt><body><div><p begin="00:00:01:10" end="2s">x</p></div></body></tt>"##,
            r##"<tt><body><div><p begin="-1s" end="2s">x</p></div></body></tt>"##,
        ] {
            assert!(parse_ttml(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn ttml_seq_container_and_clipping() {
        let doc = parse_ttml(
            r##"<tt><body><div timeContainer="seq" begin="1s" dur="5s">
<p dur="2s">uno</p>
<p begin="0.5s" dur="2s">dos</p>
<p dur="4s">tres</p>
</div></body></tt>"##,
        )
        .unwrap();
        let times: Vec<(i64, i64)> =
            doc.cues.iter().map(|c| (c.start_ms, c.end_ms)).collect();
        // seq: uno [1,3), dos [3.5,5.5), tres [5.5,9.5) recortado al
        // fin del contenedor (1+5=6s).
        assert_eq!(times, vec![(1000, 3000), (3500, 5500), (5500, 6000)]);
        // end y dur a la vez: manda el menor.
        let doc = parse_ttml(
            r##"<tt><body><div><p begin="1s" end="9s" dur="2s">x</p></div></body></tt>"##,
        )
        .unwrap();
        assert_eq!((doc.cues[0].start_ms, doc.cues[0].end_ms), (1000, 3000));
    }

    #[test]
    fn ttml_metadata_preservada_sin_perdida() {
        // Metadata realista (título, copyright, agente con atributos
        // y entidades): ida y vuelta de modelo exacta y escritura
        // estable; antes se rechazaba entero.
        let raw = r##"<tt xmlns="http://www.w3.org/ns/ttml" xml:lang="es"><head><metadata><title>La geodésica &amp; el montaje</title><copyright>© 2026 Mau</copyright><agent type="person" xml:id="autor"><name>Mau</name></agent></metadata></head><body><div><p begin="0s" end="1s">Hola</p></div></body></tt>"##;
        let doc = parse_ttml(raw).unwrap();
        let metadata = doc.ttml_metadata.as_deref().unwrap();
        assert!(metadata.contains("<title>La geodésica &amp; el montaje</title>"), "{metadata}");
        assert!(
            metadata.contains(r##"<agent type="person" xml:id="autor"><name>Mau</name></agent>"##),
            "{metadata}"
        );
        let written = write_ttml(&doc).unwrap();
        assert!(written.contains(metadata), "{written}");
        let back = parse_ttml(&written).unwrap();
        assert_eq!(back, doc);
        assert_eq!(write_ttml(&back).unwrap(), written);
        // Metadata no canónica inyectada a mano: error, no markup libre.
        let mut malo = doc.clone();
        malo.ttml_metadata = Some("<metadata><title>x</title></metadata><script/>".into());
        assert!(write_ttml(&malo).is_err());
        malo.ttml_metadata = Some("<otra-cosa/>".into());
        assert!(write_ttml(&malo).is_err());
        // Duplicada: rechazo explícito.
        let dup = r##"<tt><head><metadata/><metadata/></head><body><div><p begin="0s" end="1s">x</p></div></body></tt>"##;
        assert!(parse_ttml(dup).is_err());
    }

    #[test]
    fn ttml_rejects_unsupported_explicitly() {
        for (name, raw) in [
            ("fontSize", r##"<tt xmlns:tts="urn:x"><body><div><p begin="0s" end="1s" tts:fontSize="120%">x</p></div></body></tt>"##),
            ("fondo", r##"<tt xmlns:tts="urn:x"><body><div><p begin="0s" end="1s" tts:backgroundColor="#000000">x</p></div></body></tt>"##),
            ("span temporizado", r##"<tt><body><div><p begin="0s" end="1s"><span begin="0s">x</span></p></div></body></tt>"##),
            ("oblique", r##"<tt xmlns:tts="urn:x"><body><div><p begin="0s" end="1s"><span tts:fontStyle="oblique">x</span></p></div></body></tt>"##),
            ("estilo sin uso", r##"<tt><head><styling><style xml:id="huerfano"/></styling></head><body><div><p begin="0s" end="1s">x</p></div></body></tt>"##),
            ("smpte", r##"<tt xmlns:ttp="urn:x" ttp:timeBase="smpte"><body><div><p begin="0s" end="1s">x</p></div></body></tt>"##),
            ("doctype", r##"<!DOCTYPE tt><tt><body><div><p begin="0s" end="1s">x</p></div></body></tt>"##),
            ("entidad", r##"<tt><body><div><p begin="0s" end="1s">&nbsp;x</p></div></body></tt>"##),
            ("sin fin", r##"<tt><body><div><p begin="0s">x</p></div></body></tt>"##),
            ("elemento", r##"<tt><body><div><p begin="0s" end="1s"><animate/>x</p></div></body></tt>"##),
            ("writingMode", r##"<tt xmlns:tts="urn:x"><head><layout><region xml:id="r" tts:writingMode="tbrl"/></layout></head><body><div><p begin="0s" end="1s" region="r">x</p></div></body></tt>"##),
        ] {
            let err = parse_ttml(raw).unwrap_err();
            println!("rechazo {name}: {err}");
        }
    }

    #[test]
    fn ttml_cross_format_and_write_rejections() {
        // VTT -> modelo -> TTML -> modelo conserva posición/clase/color.
        let vtt = "WEBVTT\n\ncue-1\n00:00:01.000 --> 00:00:03.000 align:center line:80% position:10% size:80% region:abajo\n<c.destacado>Hola</c> <c.color-ff0000>rojo</c>\n";
        let doc = parse_vtt(vtt).unwrap();
        let written = write_ttml(&doc).unwrap();
        let back = parse_ttml(&written).unwrap();
        assert_eq!(back.cues[0].settings.position.as_deref(), Some("10%"));
        assert_eq!(back.cues[0].settings.line.as_deref(), Some("80%"));
        assert_eq!(back.cues[0].settings.size.as_deref(), Some("80%"));
        assert_eq!(back.cues[0].settings.align.as_deref(), Some("center"));
        assert_eq!(back.cues[0].settings.region.as_deref(), Some("abajo"));
        assert_eq!(back.cues[0].lines[0][0].class.as_deref(), Some("destacado"));
        assert_eq!(back.cues[0].lines[0][2].color.as_deref(), Some("#ff0000"));
        // SRT \an2 + \pos cruza a textAlign/displayAlign/origin px.
        let srt = "1\n00:00:01,000 --> 00:00:03,000\n{\\an2}{\\pos(320,900)}Hola\n";
        let doc = parse_srt(srt).unwrap();
        let back = parse_ttml(&write_ttml(&doc).unwrap()).unwrap();
        assert_eq!(back.cues[0].settings.align.as_deref(), Some("center"));
        assert_eq!(back.cues[0].settings.ttml_display_align.as_deref(), Some("after"));
        assert_eq!(back.cues[0].settings.position.as_deref(), Some("320px"));
        assert_eq!(back.cues[0].settings.line.as_deref(), Some("900px"));
        // Voz y vertical no se pierden en silencio: error al escribir.
        let mut doc = parse_vtt("WEBVTT\n\n00:00:01.000 --> 00:00:02.000\n<v Ana>Hola</v>\n").unwrap();
        assert!(write_ttml(&doc).is_err());
        doc.cues[0].lines[0][0].voice = None;
        doc.cues[0].settings.vertical = Some("rl".into());
        assert!(write_ttml(&doc).is_err());
    }

    #[test]
    fn ttml_preserve_whitespace_round_trip() {
        let doc = parse_ttml(
            r##"<tt><body><div><p begin="0s" end="1s" xml:space="preserve">  doble  espacio </p></div></body></tt>"##,
        )
        .unwrap();
        assert_eq!(doc.cues[0].plain_text(), "  doble  espacio ");
        let back = parse_ttml(&write_ttml(&doc).unwrap()).unwrap();
        assert_eq!(back, doc);
    }
}
