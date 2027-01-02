//! Catálogo de voces EdiT sobre Kokoro-82M (pesos Apache-2.0,
//! ~116 MB int8, NO viajan en el repo: se instalan aparte y el
//! backend los localiza; sin modelo, fallback por formantes
//! declarado, nunca otra voz en silencio).
//!
//! 57 perfiles propios EdiT creados mezclando vectores de estilo de
//! las 54 voces Kokoro, medidos hablando español mexicano (F0, rango,
//! declinación) contra prosodia agregada Common Voice es-MX CC0:
//! las 20 originales, graves/agudas naturales (las de semitonos base
//! y las medidas por mezcla), 16 voces de la fase de emociones y las
//! frescas mexicanas LUMA Citlali/Xóchitl y DOUNO Rodrigo/Cuauhtémoc
//! (ef_dora/em_alex dominantes). La LUMA Cristal de mezcla if_sara
//! del catálogo externo no pisa la Cristal ya medida en el repo
//! (ef_dora/jf_alpha +1 st): un id, una medición, sin pérdida
//! silenciosa. Fonética es-MX por defecto: R/rr mexicana pesada y
//! poderosa (`peso_rr=2` -> rɾ, abierto), modismos mexas con
//! prosodia propia y emociones centradas (la identidad de la voz
//! manda) como modos independientes de cualquier voz.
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

/// Las 57 voces EdiT: 20 originales + 6 graves/agudas de
/// semitonos base + 11 graves/agudas medidas por mezcla + 16 de
/// la fase de emociones + 4 frescas mexicanas. F0/rango/
/// declinación medidos en la frase de muestra de cada tanda.
pub const CATALOGO_VOCES: &[VozCatalogo] = &[
    v("luma-clara", "LUMA Clara", "ef_dora:0.7,af_bella:0.3", "media cálida", "adulta joven", "media", "cálida", "español mexicano", 0.98, "narración principal, marca", 170.2, 5.72, -5.63),
    v("luma-amanecer", "LUMA Amanecer", "ef_dora:0.5,af_heart:0.5", "luminosa", "joven", "alta", "alegre", "español mexicano", 1.03, "redes, anuncios, energía", 175.2, 6.78, -3.29),
    v("luma-brisa", "LUMA Brisa", "ef_dora:0.6,af_sky:0.4", "ligera aguda", "joven", "media-alta", "fresca", "español mexicano", 1.02, "lifestyle, viajes", 160.0, 6.87, -5.59),
    v("luma-serena", "LUMA Serena", "ef_dora:0.7,af_nicole:0.3", "suave íntima", "adulta", "baja", "íntima", "español mexicano", 0.90, "documental íntimo, ASMR suave", 151.9, 6.89, -4.00),
    v("luma-aurora", "LUMA Aurora", "ef_dora:0.5,bf_emma:0.5", "elegante", "adulta", "media", "serena", "toque británico", 0.95, "lujo, editorial", 165.5, 6.35, -5.71),
    v("luma-rio", "LUMA Río", "ef_dora:0.5,af_river:0.5", "natural media", "adulta joven", "media", "natural", "español mexicano", 1.00, "vlog, testimonio", 166.7, 5.72, -4.97),
    v("luma-nova", "LUMA Nova", "ef_dora:0.5,af_nova:0.5", "moderna brillante", "joven", "alta", "dinámica", "español mexicano", 1.05, "tech, promos", 156.9, 6.34, -5.58),
    v("luma-kore", "LUMA Kore", "ef_dora:0.5,af_kore:0.5", "redonda", "adulta", "media", "confiable", "español mexicano", 0.97, "corporativo, tutorial", 157.9, 8.84, -8.99),
    v("luma-sara", "LUMA Sara", "ef_dora:0.5,if_sara:0.5", "mediterránea", "adulta joven", "media", "expresiva", "toque italiano", 0.99, "cultura, cocina, viaje", 183.2, 7.31, -5.88),
    v("luma-latina", "LUMA Latina", "ef_dora:0.5,pf_dora:0.5", "cálida latina", "adulta", "media-alta", "cercana", "toque portugués", 1.00, "latinoamérica, comunidad", 168.4, 6.34, -5.54),
    v("douno-narrador", "DOUNO Narrador", "em_alex:0.7,am_michael:0.3", "grave serena", "adulto", "media", "autoridad suave", "español mexicano", 0.95, "documental, narración", 119.4, 8.10, -3.77),
    v("douno-cine", "DOUNO Cine", "em_santa:0.6,am_onyx:0.4", "muy grave profunda", "adulto mayor", "baja-media", "cinematográfica", "español mexicano", 0.90, "tráiler, cine", 108.1, 7.50, -5.39),
    v("douno-energia", "DOUNO Energía", "em_alex:0.6,am_puck:0.4", "media juvenil", "joven", "alta", "enérgica", "español mexicano", 1.06, "deporte, redes", 112.7, 9.02, -8.42),
    v("douno-autoridad", "DOUNO Autoridad", "em_santa:0.7,bm_george:0.3", "grave formal", "adulto", "media", "formal", "toque británico", 0.94, "institucional, noticias", 130.1, 9.36, -4.57),
    v("douno-joven", "DOUNO Joven", "em_alex:0.5,am_liam:0.5", "media clara", "joven", "media-alta", "cercana", "español mexicano", 1.02, "vlog, gaming", 118.2, 9.24, -7.13),
    v("douno-eco", "DOUNO Eco", "em_alex:0.5,am_echo:0.5", "media resonante", "adulto joven", "media", "reflexiva", "español mexicano", 0.96, "podcast, ensayo", 111.1, 8.02, -4.95),
    v("douno-fenrir", "DOUNO Fenrir", "em_santa:0.5,am_fenrir:0.5", "oscura intensa", "adulto", "media-alta", "intensa", "español mexicano", 0.93, "terror, suspenso, épica", 129.7, 10.98, -9.15),
    v("douno-calido", "DOUNO Cálido", "em_santa:0.7,am_santa:0.3", "grave cálida", "adulto mayor", "baja-media", "amable", "español mexicano", 0.92, "cuentos, familia, Navidad", 136.8, 11.05, -4.11),
    v("edit-neutra", "EdiT Neutra", "ef_dora:0.5,em_alex:0.5", "media neutra", "adulta joven", "media", "neutra", "español mexicano", 1.00, "asistente, accesibilidad", 144.2, 7.79, -7.47),
    v("edit-androgina", "EdiT Andrógina", "ef_dora:0.4,em_alex:0.3,af_alloy:0.3", "media flexible", "joven", "media", "expresiva", "español mexicano", 1.00, "personajes, ficción", 140.8, 6.80, -6.33),
    // Graves naturales: timbre grave de mezcla + -2/-3 st.
    v("douno-profundo", "DOUNO Profundo", "am_onyx:0.6,em_santa:0.4", "muy grave profunda natural", "adulto", "baja-media", "cinematográfica", "español mexicano", 0.90, "tráiler, villano, locución grave", 85.8, 6.37, -3.36).con_semitonos(-2.0),
    v("douno-grave", "DOUNO Grave", "em_santa:0.7,am_onyx:0.3", "grave cálida natural", "adulto", "media", "autoridad suave", "español mexicano", 0.92, "documental grave, podcast", 96.0, 7.69, -5.34).con_semitonos(-2.0),
    v("luma-grave", "LUMA Grave", "ef_dora:0.6,af_nicole:0.4", "grave femenina cálida", "adulta", "baja-media", "íntima", "español mexicano", 0.94, "documental, audiolibro grave", 118.5, 5.44, -3.36).con_semitonos(-3.0),
    // Agudas naturales: timbre luminoso de mezcla +1..+3 st.
    v("luma-aguda", "LUMA Aguda", "ef_dora:0.4,af_bella:0.6", "aguda luminosa natural", "joven", "alta", "alegre", "español mexicano", 1.00, "redes, anuncios agudos", 213.8, 6.22, -3.51).con_semitonos(2.0),
    v("luma-cristal", "LUMA Cristal", "ef_dora:0.5,jf_alpha:0.5", "muy aguda cristalina", "joven", "alta", "fresca", "toque japonés", 1.00, "personajes, anime, promos", 219.2, 7.29, -4.63).con_semitonos(1.0),
    v("douno-agudo", "DOUNO Agudo", "em_alex:0.5,am_liam:0.5", "aguda masculina juvenil", "joven", "media-alta", "enérgica", "español mexicano", 1.02, "gaming, vlog agudo", 152.9, 9.08, -5.84).con_semitonos(3.0),
    // Graves/agudas medidas por mezcla, 16 de emociones y 4
    // frescas mexicanas (catálogo externo medido 2027-01-01/02).
    v("luma-alba", "LUMA Alba", "ef_dora:-0.05,af_heart:1.05", "aguda luminosa", "joven", "alta", "luminosa", "español mexicano", 1.0, "anuncios, redes, marca fresca", 190.5, 6.61, -3.07),
    v("luma-perla", "LUMA Perla", "ef_dora:-0.05,bf_isabella:1.05", "aguda pulida", "adulta joven", "media-alta", "elegante", "español mexicano", 1.0, "belleza, editorial, lujo suave", 201.7, 5.48, -1.72),
    v("luma-sol", "LUMA Sol", "ef_dora:0.1,af_jessica:0.9", "aguda calida", "joven", "alta", "alegre", "español mexicano", 1.0, "comercial, energia, familia", 198.3, 7.66, -5.77),
    v("luma-violeta", "LUMA Violeta", "ef_dora:0.1,zf_xiaoni:0.9", "aguda dulce", "joven", "media", "dulce", "español mexicano", 1.0, "cuentos, personajes, infantil suave", 216.2, 7.95, -2.69),
    v("luma-cielo", "LUMA Cielo", "ef_dora:0.2,jf_nezumi:0.8", "muy aguda natural", "joven", "media-alta", "fresca", "español mexicano", 1.0, "personajes, animacion, redes", 226.4, 6.95, -3.59),
    v("douno-onix", "DOUNO Ónix", "am_onyx:1.0", "muy gruesa profunda", "adulto", "media", "cinematografica", "español mexicano", 0.95, "trailer, cine, marca grave", 82.1, 4.82, -4.93),
    v("douno-roble", "DOUNO Roble", "jm_kumo:1.0", "gruesa firme", "adulto", "media", "autoridad", "español mexicano", 0.95, "documental, institucional", 92.5, 7.47, -4.7),
    v("douno-bronce", "DOUNO Bronce", "em_alex:0.25,bm_lewis:0.75", "gruesa resonante", "adulto", "media", "solemne", "español mexicano", 0.95, "historia, epopeya, museo", 99.8, 10.69, -4.65),
    v("douno-tierra", "DOUNO Tierra", "em_alex:0.2,im_nicola:0.8", "gruesa calida", "adulto", "media-baja", "cercana", "español mexicano", 0.95, "campo, familia, testimonio", 92.7, 6.58, -6.3),
    v("douno-basalto", "DOUNO Basalto", "em_alex:0.15,jm_kumo:0.85", "gruesa oscura", "adulto", "media", "intensa", "español mexicano", 0.95, "suspenso, deporte, promos", 96.4, 7.1, -5.21),
    v("douno-trueno", "DOUNO Trueno", "em_alex:0.1,am_onyx:0.9", "gruesa potente natural", "adulto joven", "media-alta", "potente", "español mexicano", 0.95, "deporte, anuncios, gaming", 85.9, 5.6, -5.6),
    v("luma-luna", "LUMA Luna", "ef_dora:0.5,af_aoede:0.5", "media suave", "joven", "media", "soñadora", "español mexicano", 1.0, "cuentos, noche", 169.0, 7.62, -7.55),
    v("luma-miel", "LUMA Miel", "ef_dora:0.5,af_sarah:0.5", "cálida dulce", "joven", "media", "dulce", "español mexicano", 1.0, "familia, cocina", 173.9, 7.89, -5.76),
    v("luma-alicia", "LUMA Alicia", "ef_dora:0.5,bf_alice:0.5", "clara fina", "joven", "media", "curiosa", "español mexicano", 1.0, "educación, infantil", 179.1, 8.02, -5.61),
    v("luma-lirio", "LUMA Lirio", "ef_dora:0.5,bf_lily:0.5", "suave elegante", "joven", "media", "serena", "español mexicano", 1.0, "belleza, editorial", 169.0, 8.34, -7.24),
    v("luma-paris", "LUMA París", "ef_dora:0.5,ff_siwis:0.5", "aterciopelada", "joven", "media", "romántica", "español mexicano", 1.0, "moda, viaje", 177.8, 5.81, -4.85),
    v("luma-asha", "LUMA Asha", "ef_dora:0.5,hf_alpha:0.5", "brillante", "joven", "media", "viva", "español mexicano", 1.0, "redes, cultura", 184.6, 8.32, -6.83),
    v("luma-nila", "LUMA Nila", "ef_dora:0.5,hf_beta:0.5", "media redonda", "joven", "media", "cercana", "español mexicano", 1.0, "comunidad, podcast", 170.2, 8.12, -7.2),
    v("luma-xiao", "LUMA Xiao", "ef_dora:0.5,zf_xiaoxiao:0.5", "aguda ligera", "joven", "media", "alegre", "español mexicano", 1.0, "animación, redes", 184.6, 7.62, -7.23),
    v("luma-yi", "LUMA Yi", "ef_dora:0.5,zf_xiaoyi:0.5", "aguda clara", "joven", "media", "fresca", "español mexicano", 1.0, "tech, juvenil", 224.3, 7.21, -5.26),
    v("douno-adan", "DOUNO Adán", "em_alex:0.5,am_adam:0.5", "media firme", "adulto", "media", "segura", "español mexicano", 1.0, "noticias, deporte", 119.4, 7.79, -3.04),
    v("douno-eric", "DOUNO Eric", "em_alex:0.5,am_eric:0.5", "media clara", "adulto", "media", "directa", "español mexicano", 1.0, "tutorial, gaming", 134.8, 8.79, -8.08),
    v("douno-daniel", "DOUNO Daniel", "em_santa:0.5,bm_daniel:0.5", "grave formal", "adulto", "media", "solemne", "español mexicano", 1.0, "institucional", 123.4, 8.5, -3.35),
    v("douno-fabula", "DOUNO Fábula", "em_santa:0.5,bm_fable:0.5", "grave narrativa", "adulto", "media", "dramática", "español mexicano", 1.0, "cuentos, audiolibro", 121.8, 9.17, -6.63),
    v("douno-omega", "DOUNO Omega", "em_alex:0.5,hm_omega:0.5", "grave resonante", "adulto", "media", "épica", "español mexicano", 1.0, "tráiler, ficción", 126.3, 9.3, -5.24),
    v("douno-psi", "DOUNO Psi", "em_alex:0.5,hm_psi:0.5", "media profunda", "adulto", "media", "reflexiva", "español mexicano", 1.0, "ensayo, documental", 127.7, 10.26, -5.83),
    v("douno-paulista", "DOUNO Paulista", "em_alex:0.5,pm_alex:0.5", "media cálida", "adulto", "media", "cercana", "español mexicano", 1.0, "latinoamérica, vlog", 128.0, 7.61, -6.21),
    v("luma-citlali", "LUMA Citlali", "ef_dora:0.75,af_heart:0.25", "fresca luminosa, ef_dora dominante", "joven", "media-alta", "fresca", "español mexicano", 1.0, "redes, marca joven", 175.8, 7.57, -2.67),
    v("luma-xochitl", "LUMA Xóchitl", "ef_dora:0.7,af_aoede:0.3", "fresca clara, ef_dora dominante", "joven", "media", "fresca", "español mexicano", 1.0, "narración cercana", 169.0, 7.29, -5.05),
    v("douno-rodrigo", "DOUNO Rodrigo", "em_alex:0.8,am_liam:0.2", "fresco cercano, em_alex dominante", "joven", "media-alta", "fresco", "español mexicano", 1.0, "vlog, deportes", 131.9, 8.63, -5.48),
    v("douno-cuauhtemoc", "DOUNO Cuauhtémoc", "em_santa:0.7,am_onyx:0.3", "pesado poderoso", "adulto", "media", "poderosa", "español mexicano", 1.0, "tráiler, épica", 118.2, 9.18, -4.34),
];

pub fn voz_catalogo(id: &str) -> Option<&'static VozCatalogo> {
    CATALOGO_VOCES.iter().find(|x| x.id == id)
}

/// Filas compactas del catálogo para `project_catalog`/puente:
/// [id, nombre, mezcla, velocidad_base, emocion, tonalidad, uso, f0_hz].
pub fn catalogo_json() -> Value {
    json!({
        "backend": "kokoro-82m-int8 (pesos Apache-2.0 ~116MB, instalados aparte; sin modelo: fallback formantes declarado)",
        "total": CATALOGO_VOCES.len(),
        "dialecto": "es-MX (mexicana, no española): seseo, yeísmo, t dental sin aspiración, tj diptongo",
        "peso_rr_defecto": PESO_RR_DEFECTO,
        "peso_rr": "R/rr mexicana pesada y poderosa: 0=ɾ simple, 1=r, 2=rɾ (defecto, se siente el contraste perro/pero), 3=rɾɾ, más toques abierto (acotado 0..8 declarado); la ɾ simple de pero/caro/por nunca se toca",
        "modismos_mex_defecto": true,
        "modismos_mex": "qué onda/órale/ándale/no manches/qué chido/está padrísimo/va que va/tantito/ahorita con prosodia propia; modismos_mex:false lo apaga",
        "emociones_centradas": MODOS_EMOCION.iter().map(|m| json!({
            "modo": m.nombre, "velocidad": m.velocidad, "semitonos": m.semitonos,
            "pausa_frase_s": m.pausa_frase_s, "pausa_clausula_s": m.pausa_clausula_s,
            "estilo_hacia": m.estilo_hacia, "peso_estilo": m.peso_estilo,
            "silencios": m.silencios,
        })).collect::<Vec<_>>(),
        "abierto": "au.voice/edit_voice acepta cualquier catalogo_id, mezcla de las 54 voces Kokoro o nombres libres, emocion (modo centrado o texto libre)/acento texto libre, intensidad/peso_rr/modismos_mex/pausas, velocidad/semitonos (acotados con ajuste declarado) y campos extra; ningun tipo de voz se rechaza",
        "cols": ["id", "nombre", "mezcla", "velocidad_base", "semitonos_base", "emocion", "tonalidad", "uso", "f0_hz"],
        "voces": CATALOGO_VOCES.iter().map(|x| json!([
            x.id, x.nombre, x.mezcla, x.velocidad_base, x.semitonos_base, x.emocion, x.tonalidad, x.uso, x.f0_hz
        ])).collect::<Vec<_>>(),
    })
}


/// Peso de R/rr por defecto: 2 = rɾ pesada y poderosa (Mau,
/// 2027-01-02). La r vibrante sola dura igual que la ɾ simple en
/// Kokoro (medido); rɾ suma ~54 ms por vibrante y se siente sin
/// rː larga ni tʰ gringa.
pub const PESO_RR_DEFECTO: f64 = 2.0;

/// Modo emocional centrado: transformación suave sobre cualquier
/// voz/mezcla (la identidad manda: peso de estilo <=0.10, tono
/// <=+-0.6 st salvo miedo/asombro +1.0, velocidad 0.94-1.06,
/// pausas moderadas, sin flechas ni vocales alargadas que
/// descentren). La intensidad abierta escala todo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModoEmocion {
    pub nombre: &'static str,
    pub velocidad: f64,
    pub semitonos: f64,
    pub pausa_frase_s: f64,
    pub pausa_clausula_s: f64,
    pub estilo_hacia: Option<&'static str>,
    pub peso_estilo: f64,
    /// Silencios dramáticos (…) entre frases.
    pub silencios: bool,
}

const fn modo(
    nombre: &'static str,
    velocidad: f64,
    semitonos: f64,
    pausa_frase_s: f64,
    pausa_clausula_s: f64,
    estilo_hacia: Option<&'static str>,
    silencios: bool,
) -> ModoEmocion {
    ModoEmocion {
        nombre,
        velocidad,
        semitonos,
        pausa_frase_s,
        pausa_clausula_s,
        estilo_hacia,
        peso_estilo: if estilo_hacia.is_some() { 0.10 } else { 0.0 },
        silencios,
    }
}

/// Los 16 modos centrados, independientes de la voz elegida.
pub const MODOS_EMOCION: &[ModoEmocion] = &[
    modo("neutra", 1.00, 0.0, 0.25, 0.10, None, false),
    modo("alegria", 1.04, 0.6, 0.20, 0.08, Some("af_heart"), false),
    modo("tristeza", 0.94, -0.5, 0.38, 0.18, Some("af_nicole"), false),
    modo("confianza", 0.98, -0.2, 0.28, 0.11, Some("af_kore"), false),
    modo("congruencia", 0.98, -0.1, 0.29, 0.12, Some("bf_emma"), false),
    modo("dramatica", 0.94, -0.2, 0.55, 0.26, Some("am_fenrir"), true),
    modo("epica", 0.96, -0.3, 0.42, 0.18, Some("am_onyx"), false),
    modo("suspenso", 0.94, -0.2, 0.60, 0.28, Some("am_echo"), true),
    modo("ternura", 0.96, 0.3, 0.34, 0.15, Some("af_nicole"), false),
    modo("intima", 0.95, -0.2, 0.38, 0.17, Some("af_nicole"), false),
    modo("energia", 1.06, 0.5, 0.19, 0.08, Some("af_heart"), false),
    modo("enojo", 1.03, -0.6, 0.22, 0.09, Some("am_fenrir"), false),
    modo("miedo", 1.01, 1.0, 0.34, 0.15, Some("af_sky"), false),
    modo("asombro", 0.99, 1.0, 0.32, 0.13, Some("af_heart"), false),
    modo("calma", 0.95, -0.4, 0.38, 0.17, Some("bf_emma"), false),
    modo("solemne", 0.94, -0.8, 0.48, 0.22, Some("bm_george"), false),
];

fn sin_acentos(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' => 'a',
            'é' | 'è' => 'e',
            'í' | 'ì' => 'i',
            'ó' | 'ò' => 'o',
            'ú' | 'ù' | 'ü' => 'u',
            otro => otro,
        })
        .collect()
}

/// Resuelve una emoción pedida a modo centrado. Nombre/alias
/// exacto o palabra clave conocida; texto libre no listado se
/// acepta y queda neutra declarada (`conocido=false`), nunca
/// rechazo. Devuelve (nombre del modo, modo, conocido).
pub fn resolver_modo_emocion(nombre: &str) -> (String, &'static ModoEmocion, bool) {
    let n = sin_acentos(&nombre.trim().to_lowercase());
    let buscar = |clave: &str| MODOS_EMOCION.iter().find(|m| m.nombre == clave);
    if n.is_empty() {
        return ("neutra".into(), buscar("neutra").unwrap(), true);
    }
    if let Some(m) = buscar(&n) {
        return (m.nombre.into(), m, true);
    }
    let alias = match n.as_str() {
        "alegre" | "feliz" | "luminosa" | "viva" => Some("alegria"),
        "triste" | "melancolia" | "melancolica" => Some("tristeza"),
        "confiable" | "segura" | "seguro" | "autoridad" => Some("confianza"),
        "serena" | "sereno" | "reflexiva" | "reflexivo" => Some("congruencia"),
        "dramatico" | "cinematografica" | "cinematografico" | "cine" | "trailer"
        | "oscura" | "intensa" | "intenso" | "terror" => Some("dramatica"),
        "epico" | "poderosa" | "poderoso" | "potente" => Some("epica"),
        "tierna" | "tierno" | "dulce" | "calida" | "calido" | "amable" | "cercana"
        | "cercano" | "sonadora" => Some("ternura"),
        "susurro" | "asmr" | "suave" => Some("intima"),
        "energica" | "energico" | "dinamica" | "publicitaria" | "publicitario"
        | "promo" | "fiesta" => Some("energia"),
        "enojada" | "enojado" | "furia" => Some("enojo"),
        "temor" => Some("miedo"),
        "sorpresa" | "curiosa" | "curioso" => Some("asombro"),
        "tranquila" | "tranquilo" => Some("calma"),
        "grave" | "profunda" | "profundo" | "formal" => Some("solemne"),
        "fresca" | "fresco" | "natural" | "directa" | "directo" => Some("neutra"),
        _ => None,
    };
    if let Some(clave) = alias {
        let m = buscar(clave).unwrap();
        return (m.nombre.into(), m, true);
    }
    // Palabras clave dentro de texto libre («susurro de trailer»).
    for (claves, clave) in [
        (&["susurr", "intim", "asmr"][..], "intima"),
        (&["trailer", "cinemat", "terror", "suspenso"][..], "dramatica"),
        (&["epic", "poderos"][..], "epica"),
        (&["alegr", "feliz"][..], "alegria"),
        (&["energ", "publicit", "promo", "fiesta"][..], "energia"),
        (&["triste", "melancol"][..], "tristeza"),
        (&["miedo", "temor"][..], "miedo"),
        (&["enojo", "furia"][..], "enojo"),
        (&["calma", "seren", "tranquil"][..], "calma"),
        (&["ternura", "tiern", "calid", "amable"][..], "ternura"),
        (&["confianz", "confiable", "segur"][..], "confianza"),
        (&["solemne", "formal"][..], "solemne"),
        (&["asombro", "sorpresa"][..], "asombro"),
        (&["dramatic"][..], "dramatica"),
    ] {
        if claves.iter().any(|c| n.contains(c)) {
            let m = buscar(clave).unwrap();
            return (m.nombre.into(), m, true);
        }
    }
    (n, buscar("neutra").unwrap(), false)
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

fn bool_libre(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_f64().map(|x| x != 0.0),
        Value::String(s) => match s.trim().to_lowercase().as_str() {
            "true" | "si" | "sí" | "1" | "on" => Some(true),
            "false" | "no" | "0" | "off" => Some(false),
            _ => None,
        },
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
    /// Modo emocional centrado resuelto (16 modos o neutra
    /// declarada si la emoción libre no se conoce).
    pub modo_emocion: String,
    pub modo_conocido: bool,
    /// true si la emoción se pidió explícita; la emoción base del
    /// catálogo es descriptiva y no aplica modo encima.
    pub emocion_explicita: bool,
    /// Intensidad abierta del modo (1 = centrado tal cual).
    pub intensidad: f64,
    /// Peso de R/rr mexicana (defecto 2 = rɾ pesada poderosa).
    pub peso_rr: f64,
    /// Modismos mexas con prosodia propia (defecto sí).
    pub modismos_mex: bool,
    /// Pausas explícitas pedidas; `None` = las del modo.
    pub pausa_frase_s: Option<f64>,
    pub pausa_clausula_s: Option<f64>,
    pub acento: String,
    pub idioma: String,
    /// Dialecto declarado: es-MX por defecto, peninsular solo si
    /// se pide, o el idioma pedido si no es español.
    pub dialecto: String,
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
    "semilla", "seed", "peso_rr", "peso_r", "rr", "modismos_mex", "modismos", "mexicano",
    "intensidad", "intensity", "correccion_rt", "correccion_mx", "pausas", "pausa_frase",
    "pausa_frase_s", "pausa_clausula", "pausa_clausula_s", "sentence_pause", "clause_pause",
    "dialecto",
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

        let emocion_pedida = get(&["emocion", "emotion"]).and_then(texto_libre);
        let emocion_explicita = emocion_pedida.is_some();
        let emocion = emocion_pedida
            .unwrap_or_else(|| base.map(|b| b.emocion.to_string()).unwrap_or_else(|| "neutra".into()));
        let (_nombre_pedido, modo_resuelto, modo_conocido) = if emocion_explicita {
            resolver_modo_emocion(&emocion)
        } else {
            ("neutra".to_string(), &MODOS_EMOCION[0], true)
        };
        // El modo que suena (neutra si la libre no se conoce); la
        // emoción pedida se conserva tal cual en `emocion`.
        let modo_emocion = modo_resuelto.nombre.to_string();
        if emocion_explicita && !modo_conocido {
            ajustes.push(format!(
                "emocion libre {emocion:?} sin modo centrado conocido: suena neutra declarada, sin rechazo"
            ));
        }
        let intensidad_cruda = get(&["intensidad", "intensity"])
            .and_then(numero_libre)
            .unwrap_or(1.0);
        let intensidad = if intensidad_cruda.is_finite() {
            intensidad_cruda
        } else {
            ajustes.push("intensidad no finita: usada 1 (centrada)".into());
            1.0
        };
        let peso_rr_crudo = get(&["peso_rr", "peso_r", "rr"])
            .and_then(numero_libre)
            .unwrap_or(PESO_RR_DEFECTO);
        let peso_rr = if peso_rr_crudo.is_finite() {
            peso_rr_crudo.clamp(0.0, 8.0)
        } else {
            PESO_RR_DEFECTO
        };
        if (peso_rr - peso_rr_crudo).abs() > 1e-9 {
            ajustes.push(format!(
                "peso_rr {peso_rr_crudo} acotado a {peso_rr} (0=simple, 1=r, 2=rɾ pesada defecto, 3+=más toques)"
            ));
        }
        // correccion_rt:false histórico = sin peso (ɾ simple) y
        // sin modismos, solo si no se pidió peso/modismos aparte.
        let correccion = get(&["correccion_rt", "correccion_mx"]).and_then(bool_libre);
        let modismos_mex = get(&["modismos_mex", "modismos", "mexicano"])
            .and_then(bool_libre)
            .unwrap_or(correccion.unwrap_or(true));
        let peso_rr = if correccion == Some(false)
            && get(&["peso_rr", "peso_r", "rr"]).is_none()
        {
            0.0
        } else {
            peso_rr
        };
        let pausas_obj = get(&["pausas"]);
        let pausa_de = |claves: &[&str], en_obj: &[&str]| -> Option<f64> {
            get(claves).and_then(numero_libre).or_else(|| {
                pausas_obj.and_then(|o| {
                    en_obj.iter().find_map(|k| o.get(*k)).and_then(numero_libre)
                })
            })
        };
        let pausa_frase_s = pausa_de(
            &["pausa_frase_s", "pausa_frase", "sentence_pause"],
            &["frase", "frase_s", "sentence"],
        )
        .filter(|x| x.is_finite())
        .map(|x| x.max(0.0));
        let pausa_clausula_s = pausa_de(
            &["pausa_clausula_s", "pausa_clausula", "clause_pause"],
            &["clausula", "clausula_s", "clause"],
        )
        .filter(|x| x.is_finite())
        .map(|x| x.max(0.0));
        let acento = get(&["acento", "accent"])
            .and_then(texto_libre)
            .unwrap_or_else(|| {
                base.map(|b| b.acento.to_string())
                    .unwrap_or_else(|| "español mexicano".into())
            });
        let idioma = get(&["idioma", "lang", "language"])
            .and_then(texto_libre)
            .unwrap_or_else(|| "es-MX".into());
        let dialecto = get(&["dialecto"]).and_then(texto_libre).unwrap_or_else(|| {
            let a = acento.to_lowercase();
            if a.contains("peninsular") || a.contains("españa") {
                "es-ES peninsular (pedido en el acento)".into()
            } else if idioma.to_lowercase().starts_with("es") {
                "es-MX (mexicana, no española)".into()
            } else {
                idioma.clone()
            }
        });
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
            modo_emocion,
            modo_conocido,
            emocion_explicita,
            intensidad,
            peso_rr,
            modismos_mex,
            pausa_frase_s,
            pausa_clausula_s,
            acento,
            idioma,
            dialecto,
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
            "modo_emocion": self.modo_emocion,
            "modo_conocido": self.modo_conocido,
            "emocion_explicita": self.emocion_explicita,
            "intensidad": self.intensidad,
            "peso_rr": self.peso_rr,
            "modismos_mex": self.modismos_mex,
            "pausa_frase_s": self.pausa_frase_s,
            "pausa_clausula_s": self.pausa_clausula_s,
            "acento": self.acento,
            "idioma": self.idioma,
            "dialecto": self.dialecto,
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
            ("modo_emocion".into(), json!(self.modo_emocion)),
            ("intensidad".into(), json!(self.intensidad)),
            ("peso_rr".into(), json!(self.peso_rr)),
            ("modismos_mex".into(), json!(self.modismos_mex)),
            ("acento".into(), json!(self.acento)),
            ("idioma".into(), json!(self.idioma)),
            ("dialecto".into(), json!(self.dialecto)),
        ];
        if let Some(p) = self.pausa_frase_s {
            out.push(("pausa_frase_s".into(), json!(p)));
        }
        if let Some(p) = self.pausa_clausula_s {
            out.push(("pausa_clausula_s".into(), json!(p)));
        }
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
    fn catalogo_57_perfiles_medidos_con_graves_y_agudas() {
        assert_eq!(CATALOGO_VOCES.len(), 57);
        let mut ids: Vec<_> = CATALOGO_VOCES.iter().map(|x| x.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 57);
        // Frescas mexicanas y graves/agudas por mezcla presentes.
        for id in [
            "luma-citlali",
            "luma-xochitl",
            "douno-rodrigo",
            "douno-cuauhtemoc",
            "luma-alba",
            "douno-onix",
            "luma-luna",
            "douno-paulista",
        ] {
            assert!(voz_catalogo(id).is_some(), "{id} fuera del catálogo");
        }
        assert_eq!(voz_catalogo("luma-citlali").unwrap().f0_hz, 175.8);
        assert_eq!(voz_catalogo("douno-cuauhtemoc").unwrap().nombre, "DOUNO Cuauhtémoc");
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
    fn defecto_mexicano_peso_rr2_modismos_y_emocion_centrada() {
        let p = PerfilVozAbierto::desde_json(&json!({"catalogo_id": "luma-citlali"}));
        assert!(p.en_catalogo);
        assert_eq!(p.peso_rr, 2.0, "R/rr pesada poderosa por defecto");
        assert!(p.modismos_mex);
        assert_eq!(p.idioma, "es-MX");
        assert!(p.dialecto.contains("es-MX"), "{}", p.dialecto);
        // Emoción base descriptiva: no aplica modo encima.
        assert_eq!(p.modo_emocion, "neutra");
        assert!(!p.emocion_explicita);
        let q = PerfilVozAbierto::desde_json(&json!({
            "catalogo_id": "douno-cuauhtemoc", "emocion": "dramática",
            "intensidad": 1.5, "peso_rr": 3, "modismos_mex": false,
            "pausas": {"frase": 0.9}
        }));
        assert_eq!(q.modo_emocion, "dramatica");
        assert!(q.modo_conocido && q.emocion_explicita);
        assert_eq!(q.intensidad, 1.5);
        assert_eq!(q.peso_rr, 3.0);
        assert!(!q.modismos_mex);
        assert_eq!(q.pausa_frase_s, Some(0.9));
        let params = q.params_journal();
        for clave in ["peso_rr", "modismos_mex", "modo_emocion", "dialecto", "pausa_frase_s"] {
            assert!(params.iter().any(|(k, _)| k == clave), "journal sin {clave}");
        }
        // Abierto sin rechazos: peso extremo se acota declarado,
        // emoción libre desconocida queda neutra declarada.
        let r = PerfilVozAbierto::desde_json(&json!({
            "catalogo_id": "voz-inventada", "peso_rr": 99,
            "emocion": "emoción inventada xyz"
        }));
        assert_eq!(r.peso_rr, 8.0);
        assert_eq!(r.modo_emocion, "neutra");
        assert!(!r.modo_conocido);
        assert!(r.ajustes.iter().any(|x| x.contains("peso_rr")));
        assert!(r.ajustes.iter().any(|x| x.contains("neutra declarada")));
        // correccion_rt:false histórico apaga peso y modismos.
        let t = PerfilVozAbierto::desde_json(&json!({"correccion_rt": false}));
        assert_eq!(t.peso_rr, 0.0);
        assert!(!t.modismos_mex);
    }

    #[test]
    fn modos_centrados_acotados_e_identidad_manda() {
        assert_eq!(MODOS_EMOCION.len(), 16);
        for m in MODOS_EMOCION {
            assert!(m.peso_estilo <= 0.10, "{} estilo", m.nombre);
            assert!((0.94..=1.06).contains(&m.velocidad), "{} vel", m.nombre);
            assert!(m.semitonos.abs() <= 1.0, "{} st", m.nombre);
            if !matches!(m.nombre, "miedo" | "asombro") {
                assert!(m.semitonos.abs() <= 0.8, "{} st centrado", m.nombre);
            }
        }
        assert_eq!(resolver_modo_emocion("alegría").0, "alegria");
        assert_eq!(resolver_modo_emocion("susurro de trailer").0, "intima");
        assert_eq!(resolver_modo_emocion("cinematográfica").0, "dramatica");
        let (nombre, _, conocido) = resolver_modo_emocion("inventada xyz");
        assert_eq!(nombre, "inventada xyz");
        assert!(!conocido);
        let cat = catalogo_json();
        assert_eq!(cat["total"], json!(57));
        assert_eq!(cat["peso_rr_defecto"], json!(2.0));
        assert_eq!(cat["emociones_centradas"].as_array().unwrap().len(), 16);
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
