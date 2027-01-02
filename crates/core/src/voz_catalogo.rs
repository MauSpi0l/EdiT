//! Catálogo de voces EdiT sobre Kokoro-82M (pesos Apache-2.0,
//! ~116 MB int8, NO viajan en el repo: se instalan aparte y el
//! backend los localiza; sin modelo, fallback por formantes
//! declarado, nunca otra voz en silencio).
//!
//! 26 perfiles propios EdiT creados mezclando vectores de estilo de
//! las 54 voces Kokoro, medidos hablando español (F0, rango,
//! declinación) contra prosodia agregada Common Voice es-MX CC0.
//! Son un punto de partida, no una lista cerrada: `au.voice` /
//! `edit_voice` aceptan CUALQUIER `catalogo_id` (también uno
//! inventado), cualquier mezcla de voces con pesos, cualquier
//! emoción/acento en texto libre, velocidad/semitonos fuera del
//! rango cómodo (se acotan y el ajuste se declara en el recibo) y
//! campos extra (se conservan en el perfil journalado). Ningún
//! tipo de voz se rechaza por no estar en el catálogo.

use serde_json::{Value, json};

/// Un perfil del catálogo medido. `mezcla` es la spec Kokoro
/// `voz:peso,voz:peso` (pesos propios EdiT sobre vectores de
/// estilo Kokoro); `f0_hz`/`rango_st`/`declinacion_st` son la
/// medición de la frase de muestra, no una promesa para otro texto.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VozCatalogo {
    pub id: &'static str,
    pub nombre: &'static str,
    pub mezcla: &'static str,
    pub tonalidad: &'static str,
    pub edad: &'static str,
    pub energia: &'static str,
    pub emocion: &'static str,
    pub acento: &'static str,
    pub velocidad_base: f64,
    /// Semitonos base del perfil (graves/agudos naturales: la
    /// mezcla pone el timbre y ±1..3 st el registro, sin el
    /// artefacto de desplazar una octava). 0 en el resto.
    pub semitonos_base: f64,
    pub uso: &'static str,
    pub f0_hz: f64,
    pub rango_st: f64,
    pub declinacion_st: f64,
}

const fn v(
    id: &'static str,
    nombre: &'static str,
    mezcla: &'static str,
    tonalidad: &'static str,
    edad: &'static str,
    energia: &'static str,
    emocion: &'static str,
    acento: &'static str,
    velocidad_base: f64,
    uso: &'static str,
    f0_hz: f64,
    rango_st: f64,
    declinacion_st: f64,
) -> VozCatalogo {
    VozCatalogo {
        id,
        nombre,
        mezcla,
        tonalidad,
        edad,
        energia,
        emocion,
        acento,
        velocidad_base,
        semitonos_base: 0.0,
        uso,
        f0_hz,
        rango_st,
        declinacion_st,
    }
}

impl VozCatalogo {
    const fn con_semitonos(mut self, semitonos_base: f64) -> Self {
        self.semitonos_base = semitonos_base;
        self
    }
}

/// Las 26 voces EdiT (13 LUMA, 11 DOUNO, 2 EdiT): las 20
/// originales más graves y agudas naturales (mezcla de timbre
/// grave/agudo + semitonos base acotados, F0 medido en la frase
/// de muestra con el pipeline real, G2P propio incluido).
pub const CATALOGO_VOCES: &[VozCatalogo] = &[
    v("luma-clara", "LUMA Clara", "ef_dora:0.7,af_bella:0.3", "media cálida", "adulta joven", "media", "cálida", "español neutro", 0.98, "narración principal, marca", 170.2, 5.72, -5.63),
    v("luma-amanecer", "LUMA Amanecer", "ef_dora:0.5,af_heart:0.5", "luminosa", "joven", "alta", "alegre", "español neutro", 1.03, "redes, anuncios, energía", 175.2, 6.78, -3.29),
    v("luma-brisa", "LUMA Brisa", "ef_dora:0.6,af_sky:0.4", "ligera aguda", "joven", "media-alta", "fresca", "español neutro", 1.02, "lifestyle, viajes", 160.0, 6.87, -5.59),
    v("luma-serena", "LUMA Serena", "ef_dora:0.7,af_nicole:0.3", "suave íntima", "adulta", "baja", "íntima", "español neutro", 0.90, "documental íntimo, ASMR suave", 151.9, 6.89, -4.00),
    v("luma-aurora", "LUMA Aurora", "ef_dora:0.5,bf_emma:0.5", "elegante", "adulta", "media", "serena", "toque británico", 0.95, "lujo, editorial", 165.5, 6.35, -5.71),
    v("luma-rio", "LUMA Río", "ef_dora:0.5,af_river:0.5", "natural media", "adulta joven", "media", "natural", "español neutro", 1.00, "vlog, testimonio", 166.7, 5.72, -4.97),
    v("luma-nova", "LUMA Nova", "ef_dora:0.5,af_nova:0.5", "moderna brillante", "joven", "alta", "dinámica", "español neutro", 1.05, "tech, promos", 156.9, 6.34, -5.58),
    v("luma-kore", "LUMA Kore", "ef_dora:0.5,af_kore:0.5", "redonda", "adulta", "media", "confiable", "español neutro", 0.97, "corporativo, tutorial", 157.9, 8.84, -8.99),
    v("luma-sara", "LUMA Sara", "ef_dora:0.5,if_sara:0.5", "mediterránea", "adulta joven", "media", "expresiva", "toque italiano", 0.99, "cultura, cocina, viaje", 183.2, 7.31, -5.88),
    v("luma-latina", "LUMA Latina", "ef_dora:0.5,pf_dora:0.5", "cálida latina", "adulta", "media-alta", "cercana", "toque portugués", 1.00, "latinoamérica, comunidad", 168.4, 6.34, -5.54),
    v("douno-narrador", "DOUNO Narrador", "em_alex:0.7,am_michael:0.3", "grave serena", "adulto", "media", "autoridad suave", "español neutro", 0.95, "documental, narración", 119.4, 8.10, -3.77),
    v("douno-cine", "DOUNO Cine", "em_santa:0.6,am_onyx:0.4", "muy grave profunda", "adulto mayor", "baja-media", "cinematográfica", "español neutro", 0.90, "tráiler, cine", 108.1, 7.50, -5.39),
    v("douno-energia", "DOUNO Energía", "em_alex:0.6,am_puck:0.4", "media juvenil", "joven", "alta", "enérgica", "español neutro", 1.06, "deporte, redes", 112.7, 9.02, -8.42),
    v("douno-autoridad", "DOUNO Autoridad", "em_santa:0.7,bm_george:0.3", "grave formal", "adulto", "media", "formal", "toque británico", 0.94, "institucional, noticias", 130.1, 9.36, -4.57),
    v("douno-joven", "DOUNO Joven", "em_alex:0.5,am_liam:0.5", "media clara", "joven", "media-alta", "cercana", "español neutro", 1.02, "vlog, gaming", 118.2, 9.24, -7.13),
    v("douno-eco", "DOUNO Eco", "em_alex:0.5,am_echo:0.5", "media resonante", "adulto joven", "media", "reflexiva", "español neutro", 0.96, "podcast, ensayo", 111.1, 8.02, -4.95),
    v("douno-fenrir", "DOUNO Fenrir", "em_santa:0.5,am_fenrir:0.5", "oscura intensa", "adulto", "media-alta", "intensa", "español neutro", 0.93, "terror, suspenso, épica", 129.7, 10.98, -9.15),
    v("douno-calido", "DOUNO Cálido", "em_santa:0.7,am_santa:0.3", "grave cálida", "adulto mayor", "baja-media", "amable", "español neutro", 0.92, "cuentos, familia, Navidad", 136.8, 11.05, -4.11),
    v("edit-neutra", "EdiT Neutra", "ef_dora:0.5,em_alex:0.5", "media neutra", "adulta joven", "media", "neutra", "español neutro", 1.00, "asistente, accesibilidad", 144.2, 7.79, -7.47),
    v("edit-androgina", "EdiT Andrógina", "ef_dora:0.4,em_alex:0.3,af_alloy:0.3", "media flexible", "joven", "media", "expresiva", "español neutro", 1.00, "personajes, ficción", 140.8, 6.80, -6.33),
    // Graves naturales: timbre grave de mezcla + -2/-3 st.
    v("douno-profundo", "DOUNO Profundo", "am_onyx:0.6,em_santa:0.4", "muy grave profunda natural", "adulto", "baja-media", "cinematográfica", "español neutro", 0.90, "tráiler, villano, locución grave", 85.8, 6.37, -3.36).con_semitonos(-2.0),
    v("douno-grave", "DOUNO Grave", "em_santa:0.7,am_onyx:0.3", "grave cálida natural", "adulto", "media", "autoridad suave", "español neutro", 0.92, "documental grave, podcast", 96.0, 7.69, -5.34).con_semitonos(-2.0),
    v("luma-grave", "LUMA Grave", "ef_dora:0.6,af_nicole:0.4", "grave femenina cálida", "adulta", "baja-media", "íntima", "español neutro", 0.94, "documental, audiolibro grave", 118.5, 5.44, -3.36).con_semitonos(-3.0),
    // Agudas naturales: timbre luminoso de mezcla +1..+3 st.
    v("luma-aguda", "LUMA Aguda", "ef_dora:0.4,af_bella:0.6", "aguda luminosa natural", "joven", "alta", "alegre", "español neutro", 1.00, "redes, anuncios agudos", 213.8, 6.22, -3.51).con_semitonos(2.0),
    v("luma-cristal", "LUMA Cristal", "ef_dora:0.5,jf_alpha:0.5", "muy aguda cristalina", "joven", "alta", "fresca", "toque japonés", 1.00, "personajes, anime, promos", 219.2, 7.29, -4.63).con_semitonos(1.0),
    v("douno-agudo", "DOUNO Agudo", "em_alex:0.5,am_liam:0.5", "aguda masculina juvenil", "joven", "media-alta", "enérgica", "español neutro", 1.02, "gaming, vlog agudo", 152.9, 9.08, -5.84).con_semitonos(3.0),
];

pub fn voz_catalogo(id: &str) -> Option<&'static VozCatalogo> {
    CATALOGO_VOCES.iter().find(|x| x.id == id)
}

/// Filas compactas del catálogo para `project_catalog`/puente:
/// [id, nombre, mezcla, velocidad_base, emocion, tonalidad, uso, f0_hz].
pub fn catalogo_json() -> Value {
    json!({
        "backend": "kokoro-82m-int8 (pesos Apache-2.0 ~116MB, instalados aparte; sin modelo: fallback formantes declarado)",
        "abierto": "au.voice/edit_voice acepta cualquier catalogo_id, mezcla de las 54 voces Kokoro o nombres libres, emocion/acento texto libre, velocidad/semitonos (acotados con ajuste declarado) y campos extra; ningun tipo de voz se rechaza",
        "cols": ["id", "nombre", "mezcla", "velocidad_base", "semitonos_base", "emocion", "tonalidad", "uso", "f0_hz"],
        "voces": CATALOGO_VOCES.iter().map(|x| json!([
            x.id, x.nombre, x.mezcla, x.velocidad_base, x.semitonos_base, x.emocion, x.tonalidad, x.uso, x.f0_hz
        ])).collect::<Vec<_>>(),
    })
}

/// Parsea una spec de mezcla `voz:peso,voz:peso` o una voz suelta.
/// Pesos ilegibles cuentan 1 (declarado por el llamador vía ajustes
/// si hace falta); nunca error: una mezcla rara sigue siendo voz.
pub fn parse_mezcla_spec(spec: &str) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    for trozo in spec.split(',') {
        let trozo = trozo.trim();
        if trozo.is_empty() {
            continue;
        }
        match trozo.rsplit_once(':') {
            Some((nombre, peso)) if !nombre.trim().is_empty() => {
                out.push((
                    nombre.trim().to_string(),
                    peso.trim().parse::<f64>().unwrap_or(1.0),
                ));
            }
            _ => out.push((trozo.to_string(), 1.0)),
        }
    }
    out
}

fn texto_libre(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Array(xs) => {
            let partes: Vec<String> = xs.iter().filter_map(texto_libre).collect();
            (!partes.is_empty()).then(|| partes.join(", "))
        }
        Value::Object(_) => Some(v.to_string()),
        _ => None,
    }
}

fn numero_libre(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().replace(',', ".").parse().ok(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// Perfil de voz abierto ya normalizado: lo que se journala, lo que
/// consume el backend y lo que declara el recibo. `ajustes` nombra
/// toda acotación/sustitución; vacío = tal cual se pidió.
#[derive(Clone, Debug, PartialEq)]
pub struct PerfilVozAbierto {
    pub catalogo_id: Option<String>,
    pub en_catalogo: bool,
    pub nombre: Option<String>,
    /// Mezcla normalizada (suma 1 salvo pesos con signo exóticos).
    pub mezcla: Vec<(String, f64)>,
    pub velocidad: f64,
    pub semitonos: f64,
    pub emocion: String,
    pub acento: String,
    pub idioma: String,
    pub texto: Option<String>,
    /// Destino del journal: proyecto | clip:N | track:N | voz:<id>…
    pub tgt: String,
    /// Campos extra tal cual llegaron (se conservan, no se juzgan).
    pub extra: Value,
    pub ajustes: Vec<String>,
    /// F0 de referencia: la medida del perfil de catálogo o 140 Hz.
    pub f0_base: f64,
}

const CLAVES_CONOCIDAS: &[&str] = &[
    "catalogo_id", "id", "voz_id", "perfil_id", "nombre", "name", "mezcla", "mix", "spec",
    "voz", "voice", "velocidad", "speed", "ritmo", "semitonos", "semitones", "pitch",
    "tono_semitonos", "emocion", "emotion", "acento", "accent", "idioma", "lang", "language",
    "texto", "text", "tgt", "target", "out", "salida", "perfil_voz", "perfil", "backend",
    "semilla", "seed",
];

impl PerfilVozAbierto {
    /// Normaliza args de `au.voice`/`edit_voice` sin rechazar
    /// ningún tipo de voz: id desconocido se conserva, mezcla libre
    /// se normaliza, emoción/acento son texto libre, velocidad y
    /// semitonos se acotan declarando el ajuste, campos extra se
    /// guardan. Solo falta de todo (sin id, sin mezcla, sin voz)
    /// cae al perfil por defecto `luma-clara`, declarado.
    pub fn desde_json(a: &Value) -> Self {
        let mut ajustes: Vec<String> = Vec::new();
        // Objeto anidado perfil_voz/perfil/voz se fusiona bajo el nivel superior.
        let mut mapa = serde_json::Map::new();
        for clave in ["perfil_voz", "perfil"] {
            if let Some(Value::Object(o)) = a.get(clave) {
                for (k, v) in o {
                    mapa.insert(k.clone(), v.clone());
                }
            }
        }
        if let Value::Object(o) = a {
            for (k, v) in o {
                if !matches!(k.as_str(), "perfil_voz" | "perfil") {
                    mapa.insert(k.clone(), v.clone());
                }
            }
        }
        let get = |claves: &[&str]| claves.iter().find_map(|k| mapa.get(*k));

        let catalogo_id = get(&["catalogo_id", "id", "voz_id", "perfil_id"])
            .and_then(texto_libre);
        let base = catalogo_id.as_deref().and_then(voz_catalogo);
        let en_catalogo = base.is_some();
        if let (Some(id), None) = (&catalogo_id, base) {
            ajustes.push(format!(
                "catalogo_id {id:?} fuera del catalogo de {}: se conserva tal cual (voz abierta, sin rechazo)", CATALOGO_VOCES.len()
            ));
        }

        // Mezcla: objeto {voz:peso}, spec "voz:peso,...", lista
        // [[voz,peso]]/[{voz,peso}], o voz suelta en voz/voice.
        let mut mezcla: Vec<(String, f64)> = Vec::new();
        if let Some(m) = get(&["mezcla", "mix", "spec"]) {
            match m {
                Value::Object(o) => {
                    for (nombre, peso) in o {
                        mezcla.push((
                            nombre.clone(),
                            numero_libre(peso).unwrap_or(1.0),
                        ));
                    }
                }
                Value::String(s) => mezcla = parse_mezcla_spec(s),
                Value::Array(xs) => {
                    for x in xs {
                        match x {
                            Value::Array(par) if par.len() >= 2 => {
                                if let Some(nombre) = texto_libre(&par[0]) {
                                    mezcla.push((nombre, numero_libre(&par[1]).unwrap_or(1.0)));
                                }
                            }
                            Value::Object(o) => {
                                let nombre = ["voz", "voice", "nombre", "name", "id"]
                                    .iter()
                                    .find_map(|k| o.get(*k))
                                    .and_then(texto_libre);
                                if let Some(nombre) = nombre {
                                    let peso = ["peso", "weight", "v", "valor"]
                                        .iter()
                                        .find_map(|k| o.get(*k))
                                        .and_then(numero_libre)
                                        .unwrap_or(1.0);
                                    mezcla.push((nombre, peso));
                                }
                            }
                            otro => {
                                if let Some(nombre) = texto_libre(otro) {
                                    mezcla.extend(parse_mezcla_spec(&nombre));
                                }
                            }
                        }
                    }
                }
                otro => {
                    if let Some(nombre) = texto_libre(otro) {
                        mezcla = parse_mezcla_spec(&nombre);
                    }
                }
            }
        }
        if mezcla.is_empty() {
            if let Some(voz) = get(&["voz", "voice"]).and_then(texto_libre) {
                mezcla = parse_mezcla_spec(&voz);
            }
        }
        if mezcla.is_empty() {
            match base {
                Some(b) => mezcla = parse_mezcla_spec(b.mezcla),
                None => {
                    if catalogo_id.is_none() {
                        ajustes.push(
                            "sin catalogo_id ni mezcla: perfil por defecto luma-clara".into(),
                        );
                        mezcla = parse_mezcla_spec(CATALOGO_VOCES[0].mezcla);
                    } else {
                        ajustes.push(
                            "sin mezcla para id libre: base ef_dora (la voz pedida se conserva en catalogo_id)"
                                .into(),
                        );
                        mezcla = vec![("ef_dora".into(), 1.0)];
                    }
                }
            }
        }
        // Normalización con declaración: pesos no finitos fuera,
        // suma 0 => pesos iguales, suma con signo => por suma.
        let antes = mezcla.len();
        mezcla.retain(|(_, p)| p.is_finite());
        if mezcla.len() != antes {
            ajustes.push("pesos de mezcla no finitos descartados".into());
        }
        if mezcla.is_empty() {
            mezcla = vec![("ef_dora".into(), 1.0)];
            ajustes.push("mezcla vacia tras normalizar: base ef_dora".into());
        }
        let suma: f64 = mezcla.iter().map(|(_, p)| p).sum();
        if suma.abs() < 1e-9 {
            let n = mezcla.len() as f64;
            for (_, p) in &mut mezcla {
                *p = 1.0 / n;
            }
            ajustes.push("pesos de mezcla suman 0: repartidos a partes iguales".into());
        } else {
            for (_, p) in &mut mezcla {
                *p /= suma;
            }
        }

        let velocidad_cruda = get(&["velocidad", "speed", "ritmo"])
            .and_then(numero_libre)
            .unwrap_or_else(|| base.map(|b| b.velocidad_base).unwrap_or(1.0));
        let velocidad = if velocidad_cruda.is_finite() {
            velocidad_cruda.clamp(0.5, 2.0)
        } else {
            1.0
        };
        if (velocidad - velocidad_cruda).abs() > 1e-9 {
            ajustes.push(format!(
                "velocidad {velocidad_cruda} acotada a {velocidad} (rango util 0.5-2.0; catalogo comodo 0.7-1.3)"
            ));
        }
        let semitonos_crudo = get(&["semitonos", "semitones", "pitch", "tono_semitonos"])
            .and_then(numero_libre)
            .unwrap_or_else(|| base.map(|b| b.semitonos_base).unwrap_or(0.0));
        let semitonos = if semitonos_crudo.is_finite() {
            semitonos_crudo.clamp(-12.0, 12.0)
        } else {
            0.0
        };
        if (semitonos - semitonos_crudo).abs() > 1e-9 {
            ajustes.push(format!(
                "semitonos {semitonos_crudo} acotados a {semitonos} (una octava; catalogo comodo -6..+6)"
            ));
        }

        let emocion = get(&["emocion", "emotion"])
            .and_then(texto_libre)
            .unwrap_or_else(|| base.map(|b| b.emocion.to_string()).unwrap_or_else(|| "neutra".into()));
        let acento = get(&["acento", "accent"])
            .and_then(texto_libre)
            .unwrap_or_else(|| {
                base.map(|b| b.acento.to_string())
                    .unwrap_or_else(|| "español neutro".into())
            });
        let idioma = get(&["idioma", "lang", "language"])
            .and_then(texto_libre)
            .unwrap_or_else(|| "es".into());
        let nombre = get(&["nombre", "name"])
            .and_then(texto_libre)
            .or_else(|| base.map(|b| b.nombre.to_string()));
        let texto = get(&["texto", "text"]).and_then(|v| match v {
            Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
            otro => texto_libre(otro),
        });
        let tgt_crudo = get(&["tgt", "target"])
            .and_then(texto_libre)
            .unwrap_or_else(|| "proyecto".into());
        let tgt: String = tgt_crudo
            .chars()
            .map(|c| {
                if c == '|' || c == '/' || c == '\\' || c.is_control() {
                    '_'
                } else {
                    c
                }
            })
            .take(128)
            .collect();
        if tgt != tgt_crudo {
            ajustes.push(format!("tgt {tgt_crudo:?} saneado a {tgt:?} para la clave del journal"));
        }
        let extra: Value = Value::Object(
            mapa.iter()
                .filter(|(k, _)| !CLAVES_CONOCIDAS.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        );
        Self {
            catalogo_id: catalogo_id.or_else(|| {
                if ajustes.iter().any(|x| x.contains("por defecto")) {
                    Some(CATALOGO_VOCES[0].id.to_string())
                } else {
                    None
                }
            }),
            en_catalogo,
            nombre,
            mezcla,
            velocidad,
            semitonos,
            emocion,
            acento,
            idioma,
            texto,
            tgt,
            extra,
            ajustes,
            f0_base: base.map(|b| b.f0_hz).unwrap_or(140.0),
        }
    }

    /// Spec Kokoro de la mezcla normalizada: `voz:peso,voz:peso`.
    pub fn mezcla_spec(&self) -> String {
        self.mezcla
            .iter()
            .map(|(n, p)| format!("{n}:{p:.4}"))
            .collect::<Vec<_>>()
            .join(",")
    }

    pub fn mezcla_json(&self) -> Value {
        Value::Object(
            self.mezcla
                .iter()
                .map(|(n, p)| (n.clone(), json!(p)))
                .collect(),
        )
    }

    /// Perfil completo para recibo/journal (con extra y ajustes).
    pub fn a_json(&self) -> Value {
        json!({
            "catalogo_id": self.catalogo_id,
            "en_catalogo": self.en_catalogo,
            "nombre": self.nombre,
            "mezcla": self.mezcla_json(),
            "mezcla_spec": self.mezcla_spec(),
            "velocidad": self.velocidad,
            "semitonos": self.semitonos,
            "emocion": self.emocion,
            "acento": self.acento,
            "idioma": self.idioma,
            "texto": self.texto,
            "tgt": self.tgt,
            "extra": self.extra,
            "ajustes": self.ajustes,
            "f0_base_hz": self.f0_base,
        })
    }

    /// Params journalables (dominio `voz`, target `tgt`): cada
    /// campo del perfil por separado —mezcla también por
    /// componente— más el perfil entero, para undo exacto y para
    /// que cualquier superficie reconstruya la voz pedida.
    pub fn params_journal(&self) -> Vec<(String, Value)> {
        let mut out: Vec<(String, Value)> = vec![
            ("backend".into(), json!("kokoro-abierto")),
            ("mezcla".into(), json!(self.mezcla_spec())),
            ("velocidad".into(), json!(self.velocidad)),
            ("semitonos".into(), json!(self.semitonos)),
            ("emocion".into(), json!(self.emocion)),
            ("acento".into(), json!(self.acento)),
            ("idioma".into(), json!(self.idioma)),
        ];
        if let Some(id) = &self.catalogo_id {
            out.push(("catalogo_id".into(), json!(id)));
        }
        if let Some(nombre) = &self.nombre {
            out.push(("nombre".into(), json!(nombre)));
        }
        for (voz, peso) in self.mezcla.iter().take(32) {
            let clave: String = voz
                .chars()
                .map(|c| {
                    if c == '|' || c == '/' || c == '\\' || c.is_control() {
                        '_'
                    } else {
                        c
                    }
                })
                .take(96)
                .collect();
            out.push((format!("mezcla:{clave}"), json!(peso)));
        }
        if let Some(texto) = &self.texto {
            // El texto journalado acota al límite de param (4096);
            // el recibo de síntesis lleva el texto completo usado.
            let acotado: String = texto.chars().take(4000).collect();
            out.push(("texto".into(), json!(acotado)));
        }
        let perfil = self.a_json().to_string();
        if perfil.chars().count() <= 4000 {
            out.push(("perfil_json".into(), json!(perfil)));
        } else {
            let mut sin_extra = self.clone();
            sin_extra.extra = json!({"omitido_en_journal": "perfil con extra >4000 caracteres; campos nucleo journalados por separado"});
            out.push(("perfil_json".into(), json!(sin_extra.a_json().to_string())));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogo_26_perfiles_medidos_con_graves_y_agudas() {
        assert_eq!(CATALOGO_VOCES.len(), 26);
        let mut ids: Vec<_> = CATALOGO_VOCES.iter().map(|x| x.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 26);
        for x in CATALOGO_VOCES {
            let mezcla = parse_mezcla_spec(x.mezcla);
            assert!(!mezcla.is_empty(), "{}", x.id);
            let suma: f64 = mezcla.iter().map(|(_, p)| p).sum();
            assert!((suma - 1.0).abs() < 1e-9, "{} suma {suma}", x.id);
            assert!(x.f0_hz > 80.0 && x.f0_hz < 240.0, "{}", x.id);
            assert!(x.semitonos_base.abs() <= 3.0, "{} semitonos base fuera de lo natural", x.id);
        }
        assert_eq!(voz_catalogo("douno-cine").unwrap().nombre, "DOUNO Cine");
    }

    #[test]
    fn perfil_catalogo_hereda_y_sobrescribe() {
        let p = PerfilVozAbierto::desde_json(&json!({"catalogo_id": "luma-clara"}));
        assert!(p.en_catalogo);
        assert_eq!(p.mezcla_spec(), "ef_dora:0.7000,af_bella:0.3000");
        assert_eq!(p.velocidad, 0.98);
        assert_eq!(p.emocion, "cálida");
        let q = PerfilVozAbierto::desde_json(&json!({
            "perfil_voz": {"catalogo_id": "douno-cine", "semitonos": 2, "emocion": "susurro de trailer"},
            "texto": "Hola"
        }));
        assert_eq!(q.semitonos, 2.0);
        assert_eq!(q.emocion, "susurro de trailer");
        assert_eq!(q.texto.as_deref(), Some("Hola"));
    }

    #[test]
    fn graves_y_agudas_heredan_semitonos_base_y_se_pueden_mover() {
        let grave = PerfilVozAbierto::desde_json(&json!({"catalogo_id": "douno-profundo"}));
        assert!(grave.en_catalogo);
        assert_eq!(grave.semitonos, -2.0);
        assert!(grave.f0_base < 100.0, "grave natural: {}", grave.f0_base);
        let aguda = PerfilVozAbierto::desde_json(&json!({"catalogo_id": "luma-cristal"}));
        assert_eq!(aguda.semitonos, 1.0);
        assert!(aguda.f0_base > 200.0, "aguda natural: {}", aguda.f0_base);
        let movida = PerfilVozAbierto::desde_json(
            &json!({"catalogo_id": "douno-profundo", "semitonos": 5}),
        );
        assert_eq!(movida.semitonos, 5.0);
    }

    #[test]
    fn voz_abierta_nunca_rechaza_tipo() {
        // Id inventado, mezcla libre con nombres desconocidos,
        // emoción/acento libres, velocidad/semitonos extremos y
        // campos extra: todo se conserva o se acota declarado.
        let p = PerfilVozAbierto::desde_json(&json!({
            "catalogo_id": "mi-voz-de-robot-2099",
            "mezcla": {"voz_inventada_x": 3, "ef_dora": 1},
            "velocidad": 9.5,
            "semitonos": -40,
            "emocion": "melancolía cósmica nivel 7",
            "acento": "marciano rioplatense",
            "idioma": "es-MX",
            "campo_raro": {"anidado": [1, 2, 3]},
            "texto": "No me rechaces"
        }));
        assert!(!p.en_catalogo);
        assert_eq!(p.catalogo_id.as_deref(), Some("mi-voz-de-robot-2099"));
        assert_eq!(p.mezcla.len(), 2);
        assert!((p.mezcla.iter().map(|(_, x)| x).sum::<f64>() - 1.0).abs() < 1e-9);
        assert_eq!(p.velocidad, 2.0);
        assert_eq!(p.semitonos, -12.0);
        assert_eq!(p.emocion, "melancolía cósmica nivel 7");
        assert_eq!(p.extra["campo_raro"]["anidado"][2], json!(3));
        assert!(p.ajustes.len() >= 3, "{:?}", p.ajustes);
        let params = p.params_journal();
        assert!(params.iter().any(|(k, _)| k == "mezcla:voz_inventada_x"));
        assert!(params.iter().any(|(k, v)| k == "emocion" && v == &json!("melancolía cósmica nivel 7")));
    }

    #[test]
    fn mezcla_formas_y_pesos_exoticos() {
        let spec = PerfilVozAbierto::desde_json(&json!({"mezcla": "ef_dora:2,em_alex:2"}));
        assert_eq!(spec.mezcla_spec(), "ef_dora:0.5000,em_alex:0.5000");
        let lista = PerfilVozAbierto::desde_json(
            &json!({"mezcla": [["af_heart", 1], {"voz": "em_santa", "peso": 3}]}),
        );
        assert_eq!(lista.mezcla.len(), 2);
        let cero = PerfilVozAbierto::desde_json(&json!({"mezcla": {"a": 1, "b": -1}}));
        assert!(cero.ajustes.iter().any(|x| x.contains("suman 0")));
        let vacio = PerfilVozAbierto::desde_json(&json!({}));
        assert_eq!(vacio.catalogo_id.as_deref(), Some("luma-clara"));
    }
}
