//! Contrato MCP/IA único de EdiT: la capa compartida que consumen el
//! MCP nativo stdio (`studio-runtime::local_agent`, journal v2) y el
//! puente ECAP de la shell HTML (`shell-html/puente-rust`, journal
//! sesión v1). Antes cada uno declaraba su catálogo (puente 33 ops
//! ECAP; nativo 9 ops video+color en schema aunque el runtime acepta
//! casi todo `Edit`) con rangos divergentes: la IA no podía saber qué
//! existe de verdad ni con qué límites.
//!
//! Aquí vive la única verdad declarativa: catálogo de operaciones
//! con departamento, permiso, reversibilidad y en qué superficie se
//! ejecuta de verdad (o abstención nombrada), rangos de parámetros
//! por (dominio,nombre) que `ParamValue::validate` aplica, límites
//! de frame/id/texto, dominios de color SDR/HDR/HDR-advanced con sus
//! rangos, y reglas lock/undo/redo. Ambas superficies sirven este
//! catálogo y el mismo `digest()`; si difieren, es un bug, no dos
//! contratos. La ejecución sigue en cada motor (journal v1 params /
//! journal v2 `Edit` tipado): este módulo no ejecuta ni finge.

/// Versión del contrato compartido. Sube cuando cambia el catálogo.
pub const CONTRACT_V: u32 = 5;
/// Ops máximas por lote/plan en ambas superficies.
pub const MAX_OPS: usize = 64;
/// Presupuesto editorial: 2 h a 60 fps (Clock::MAX_SECONDS del nativo).
pub const MAX_FRAME: i64 = 432_000;
/// Ids de item/track en el journal v2 (`valid_id`).
pub const MAX_ID_CHARS: usize = 128;
/// Texto de parámetro (ParamValue::Text). 32768: los payloads JSON
/// journalados de dominios (escena de precomposición Motion, grafo
/// VFX nodal, modificadores 3D, cola de entrega) superan 4096 en
/// uso real; el límite sigue acotando journal y tokens por param.
pub const MAX_TEXT_CHARS: usize = 32768;
/// Números por parámetro array (ParamValue::Nums).
pub const MAX_NUMS: usize = 1024;
/// Magnitud máxima de un número de parámetro genérico.
pub const MAX_NUM_ABS: f64 = 1e9;
/// Niveles de percepción selectiva 0..=6 en ambas superficies.
pub const MAX_PERCEPTION_LV: u8 = 6;
/// Frames representativos con píxeles por llamada de percepción.
pub const MAX_PIXEL_FRAMES: usize = 4;
/// Extracto de audio medido por llamada (loudness/beats), segundos.
pub const MAX_AUDIO_EXCERPT_S: u64 = 30;
/// Media embebida por llamada de percepción (bytes crudos PNG+WAV,
/// antes de base64): lv3 frames, lv5 fragmento, lv6 ambos. El
/// agente puede pedir menos (`media_bytes`) o nada (`media:false`);
/// nunca más: un frame que no cabe se reintenta más chico o se
/// abstiene nombrado, jamás se trunca en silencio.
pub const MAX_MEDIA_BYTES: usize = 1_048_576;
/// Frames de la secuencia de un fragmento lv5/lv6.
pub const MAX_FRAGMENT_FRAMES: usize = 8;
/// Duración máxima del fragmento lv5/lv6, segundos.
pub const MAX_FRAGMENT_S: u64 = 8;
/// Ancho de frame lv3/lv6 (proof/visor) y del fragmento lv5.
pub const MEDIA_FRAME_W: u32 = 480;
pub const MEDIA_FRAGMENT_W: u32 = 320;

/// Base64 estándar (RFC 4648, con padding) propio: el contrato no
/// añade dependencia para codificar los content blocks MCP
/// `{"type":"image"|"audio","data":b64,"mimeType":...}`.
pub fn base64_encode(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Tokens estimados de una imagen para un agente multimodal
/// (aprox. píxeles/750, la regla pública habitual; estimación
/// declarada, no facturación de ningún proveedor).
pub fn image_tokens_est(w: u32, h: u32) -> u64 {
    (u64::from(w) * u64::from(h)).div_ceil(750).max(1)
}

/// Tokens estimados de audio embebido (aprox. 32/s de voz).
pub fn audio_tokens_est(seconds: f64) -> u64 {
    (seconds.max(0.0) * 32.0).ceil() as u64
}

/// Selección representativa de frames: candidatos ini/mid/fin por
/// clip repartidos uniformemente por toda la timeline hasta `cap`
/// (no solo el primer clip). Misma selección en ambas superficies.
pub fn representative_frames(candidates: &[u64], cap: usize) -> Vec<u64> {
    let mut xs: Vec<u64> = candidates.to_vec();
    xs.sort_unstable();
    xs.dedup();
    if xs.len() <= cap || cap == 0 {
        return if cap == 0 { vec![] } else { xs };
    }
    (0..cap)
        .map(|i| xs[i * (xs.len() - 1) / (cap - 1).max(1)])
        .collect()
}

/// Reducción RGB por promedio de caja a `target_w`: un frame
/// ruidoso cabe en presupuesto reduciendo geometría declarada,
/// nunca truncando el PNG.
pub fn downscale_rgb(w: usize, h: usize, rgb: &[u8], target_w: usize) -> (usize, usize, Vec<u8>) {
    if w <= target_w || w == 0 || rgb.len() < w * h * 3 {
        return (w, h, rgb.to_vec());
    }
    let nw = target_w;
    let nh = ((h * target_w) / w).max(1);
    let mut out = vec![0u8; nw * nh * 3];
    for y in 0..nh {
        let (y0, y1) = (y * h / nh, ((y + 1) * h / nh).max(y * h / nh + 1).min(h));
        for x in 0..nw {
            let (x0, x1) = (x * w / nw, ((x + 1) * w / nw).max(x * w / nw + 1).min(w));
            let mut sum = [0u64; 3];
            let mut n = 0u64;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = (sy * w + sx) * 3;
                    for c in 0..3 {
                        sum[c] += u64::from(rgb[i + c]);
                    }
                    n += 1;
                }
            }
            let o = (y * nw + x) * 3;
            for c in 0..3 {
                out[o + c] = (sum[c] / n.max(1)) as u8;
            }
        }
    }
    (nw, nh, out)
}

/// WAV PCM16 mono 16 kHz desde f32 estéreo 48 kHz entrelazado:
/// downmix + decimación 3:1 con promedio (antialias simple
/// declarado en el manifiesto). Devuelve (wav, segundos).
pub fn wav_fragment_mono16k(raw_stereo_f32: &[u8]) -> (Vec<u8>, f64) {
    let frames = raw_stereo_f32.len() / 8;
    let mut pcm: Vec<i16> = Vec::with_capacity(frames / 3);
    for chunk in raw_stereo_f32.chunks_exact(24) {
        let mut sum = 0.0f32;
        for f in chunk.chunks_exact(8) {
            let l = f32::from_le_bytes(f[..4].try_into().unwrap());
            let r = f32::from_le_bytes(f[4..].try_into().unwrap());
            sum += (l + r) / 2.0;
        }
        pcm.push(((sum / 3.0).clamp(-1.0, 1.0) * 32767.0) as i16);
    }
    let seconds = pcm.len() as f64 / 16_000.0;
    let data_len = (pcm.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&16_000u32.to_le_bytes());
    wav.extend_from_slice(&32_000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for v in pcm {
        wav.extend_from_slice(&v.to_le_bytes());
    }
    (wav, seconds)
}

/// Presupuesto de media de una llamada: `media:false` apaga,
/// `media_bytes` acota por debajo del techo del contrato.
pub fn media_budget(enabled: bool, requested: Option<u64>) -> usize {
    if !enabled {
        return 0;
    }
    requested
        .map(|n| usize::try_from(n).unwrap_or(MAX_MEDIA_BYTES).min(MAX_MEDIA_BYTES))
        .unwrap_or(MAX_MEDIA_BYTES)
}

/// Dominios de parámetro del journal v1 (validate_param_key).
pub const PARAM_DOMAINS: &[&str] = &[
    "color", "audio", "motion", "vfx", "3d", "export", "mezcla", "subtitulos", "meta", "intent",
    "memoria", "eval", "plan", "perception", "sem", "ref", "research", "cap", "budget", "rev",
    "exec", "timeline", "proyecto", "voz", "ir", "img", "web", "gx", "cr", "engine", "comp",
];

/// Rango numérico conocido por (dominio, nombre, mínimo, máximo,
/// unidad). Un nombre conocido en otro dominio no hereda rango ni
/// tipo: se rechaza. Es la tabla que aplica `ParamValue::validate`
/// y la que ambas superficies publican en su catálogo.
pub const PARAM_SPECS: &[(&str, &str, f64, f64, &str)] = &[
    ("color", "exposicion", -8.0, 8.0, "ev"),
    ("color", "exposure", -8.0, 8.0, "ev"),
    ("color", "ev", -8.0, 8.0, "ev"),
    ("color", "saturacion", 0.0, 4.0, "x"),
    ("color", "saturation", 0.0, 4.0, "x"),
    ("color", "contraste", 0.0, 4.0, "x"),
    ("color", "contrast", 0.0, 4.0, "x"),
    ("color", "temperatura", 1000.0, 20000.0, "K"),
    ("color", "temperature", 1000.0, 20000.0, "K"),
    ("audio", "gain_db", -60.0, 24.0, "dB"),
    ("audio", "ganancia_db", -60.0, 24.0, "dB"),
    ("audio", "volumen_db", -60.0, 24.0, "dB"),
    ("audio", "pan", -1.0, 1.0, "lr"),
    ("audio", "paneo", -1.0, 1.0, "lr"),
    ("audio", "lufs", -40.0, 0.0, "LUFS"),
    ("audio", "loudness_lufs", -40.0, 0.0, "LUFS"),
    ("mezcla", "gain_db", -60.0, 24.0, "dB"),
    ("mezcla", "pan", -1.0, 1.0, "lr"),
    ("mezcla", "lufs", -40.0, 0.0, "LUFS"),
    ("motion", "opacidad", 0.0, 1.0, "alpha"),
    ("motion", "opacity", 0.0, 1.0, "alpha"),
    ("vfx", "opacidad", 0.0, 1.0, "alpha"),
    ("timeline", "speed", -16.0, 16.0, "x"),
    ("timeline", "velocidad", -16.0, 16.0, "x"),
    ("meta", "rating", 0.0, 5.0, "stars"),
    // Voz abierta: el rango es el útil tras acotar declarado en
    // au.voice (pedir fuera no rechaza: se acota y se nombra).
    ("voz", "velocidad", 0.5, 2.0, "x"),
    ("voz", "semitonos", -12.0, 12.0, "st"),
];

/// ¿Es `name` un parámetro numérico conocido en algún dominio?
pub fn param_numeric_known(name: &str) -> bool {
    PARAM_SPECS.iter().any(|(_, n, ..)| *n == name)
}

/// Rango de (dominio, nombre) si está en la tabla.
pub fn param_range(domain: &str, name: &str) -> Option<(f64, f64, &'static str)> {
    PARAM_SPECS
        .iter()
        .find(|(d, n, ..)| *d == domain && *n == name)
        .map(|(_, _, lo, hi, unit)| (*lo, *hi, *unit))
}

/// Dominios del programa de color tipado nativo
/// (`linear_render::color_program::Program`, tag `domain`) con los
/// rangos reales que su `compile`/`valid` exige. El schema MCP
/// nativo declaraba solo sdr|hdr: hdr_advanced existía y no se
/// descubría. Puente: co.adj journala params, no este programa.
pub const COLOR_PROGRAMS: &[(&str, &str)] = &[
    ("sdr", "nodes<=32,output,lut_cube<=24000B y <=9^3"),
    ("hdr", "exposure_milli_ev[-4000,4000],exposure_keys,region?"),
    (
        "hdr_advanced",
        "exposure_milli_ev[-4000,4000],zone_milli_ev[3]x[-2000,2000],saturation_ppm[0,2000000],exposure_keys,region?",
    ),
];

/// Identidad de fuente que exige toda op nativa ligada a un clip
/// (color/motion/máscaras): sha256 hex de 64 del asset, tal como lo
/// sirve `project_status` en `source_sha256`. Sin él, abstención:
/// nunca se adivina la fuente.
pub const SOURCE_SHA256_PATTERN: &str = "^[a-fA-F0-9]{64}$";

/// Reglas lock/undo/redo idénticas en ambas superficies.
pub const JOURNAL_RULES: &[(&str, &str)] = &[
    ("lock", "clip/track bloqueado rechaza mutaciones y params; desbloquear es su propia transaccion (nativo) u op ed.lock (puente)"),
    ("undo_redo", "undo/redo van solos en el lote y restauran exacto; un lote nuevo tras undo descarta el redo"),
    ("atomic", "lote de 1..=64 ops atomico en 1 revision; abstencion/error no aplica parcial salvo allow_partial declarado (puente)"),
    ("confirm", "quitar clip/pista exige confirm:true (puente ed.rm/ed.trk-); en nativo remove_* pasa por preview+commit y journal con undo exacto, nunca borra el original"),
    ("operator", "publicar/borrar originales: solo Mau en persona, ningun RPC. Registrar media: nativo operador local (ed.media); puente ed.import importa path local con probe en el puente que el operador lanzo, journalado y deshacible"),
    ("revision", "toda mutacion exige la revision base actual (base_rev/expected_revision); obsoleta = rechazo con delta"),
];

/// Permiso de una operación del catálogo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Perm {
    /// Solo lee/mide; no journala.
    Read,
    /// Journala con undo exacto si la sesión permite editar.
    Write,
    /// Destructiva: exige confirmación explícita además de permiso.
    Confirm,
    /// Solo el operador local al arrancar; ningún RPC la concede.
    Operator,
    /// Declarada pero no ejecutable: abstención nombrada en `why`.
    Abstain,
}

impl Perm {
    pub fn as_str(self) -> &'static str {
        match self {
            Perm::Read => "lee",
            Perm::Write => "escribe",
            Perm::Confirm => "confirma",
            Perm::Operator => "operador",
            Perm::Abstain => "abstiene",
        }
    }
}

/// Una operación del catálogo único.
/// `puente`/`nativo`: cómo se ejecuta en cada superficie
/// ("aplica", "lee", el nombre de la op `Edit`/tool nativa) o "-"
/// si esa superficie no la ejecuta; `why` nombra la frontera.
#[derive(Clone, Copy, Debug)]
pub struct OpSpec {
    pub code: &'static str,
    pub dept: &'static str,
    pub perm: Perm,
    pub reversible: bool,
    pub puente: &'static str,
    pub nativo: &'static str,
    pub why: &'static str,
}

const fn op(
    code: &'static str,
    dept: &'static str,
    perm: Perm,
    reversible: bool,
    puente: &'static str,
    nativo: &'static str,
    why: &'static str,
) -> OpSpec {
    OpSpec { code, dept, perm, reversible, puente, nativo, why }
}

/// Catálogo único: operaciones semánticas por departamento (puente
/// ECAP + nativo tipado) y familias ECAP. Ambas superficies sirven
/// esta misma lista; cada una ejecuta lo que su columna declara.
pub const OPS: &[OpSpec] = &[
    // Edición / timeline
    op("ed.trk+", "ed", Perm::Write, true, "aplica", "add_video_track|add_dialogue_track", ""),
    op("ed.trk-", "ed", Perm::Confirm, true, "aplica", "remove_track", "quitar pista con clips: puente RemoveTrack cf; nativo remove_track preview+commit (titulos propios con su clip, companero enlazado desenlazado declarado; bloqueados/storyline/conexiones abstienen); undo exacto"),
    op("ed.rename", "ed", Perm::Write, true, "aplica", "rename_track", "nombre visible de pista: puente params timeline|track:t|name; nativo Track.name en documento (id estable), status/percepcion/OTIO lo pintan; name null retira"),
    op("ed.import", "ed", Perm::Write, true, "aplica", "-", "puente: probe real + AddAsset journalado deshacible en el puente local del operador; nativo: registro de media operador (ed.media), ningun path por RPC"),
    op("au.trk", "au", Perm::Write, true, "aplica", "set_mix", "puente params audio|track:t|gain_db/pan/mute/solo con consumidor mezcla; nativo strips de la mezcla canonica via set_mix"),
    op("ed.ins", "ed", Perm::Write, true, "aplica", "insert_media|insert_audio", "nativo exige asset ya registrado (source_sha256)"),
    op("ed.rm", "ed", Perm::Confirm, true, "aplica", "remove_media|remove_audio", "confirm obligatorio; nunca borra el original"),
    op("ed.mv", "ed", Perm::Write, true, "aplica", "move_video", ""),
    op("ed.trim", "ed", Perm::Write, true, "aplica", "trim_video", ""),
    op("ed.split", "ed", Perm::Write, true, "aplica", "split_video", ""),
    op("ed.lock", "ed", Perm::Write, true, "aplica", "set_locked|set_track_locked", "transaccion propia en nativo"),
    op("ed.ripple", "ed", Perm::Write, true, "aplica", "ripple_video|ripple_start_video", ""),
    op("ed.roll", "ed", Perm::Write, true, "aplica", "roll_video", ""),
    op("ed.slip", "ed", Perm::Write, true, "aplica", "slip_video", ""),
    op("ed.slide", "ed", Perm::Write, true, "aplica", "slide_video", ""),
    op("ed.dup", "ed", Perm::Write, true, "aplica", "duplicate_video", "duplicar clip en destino libre: nativo copia dialogo enlazado a:{new_id}, titulos y efectos color/motion/roto re-ligados, copia desbloqueada; matte/projective abstienen nombrados"),
    op("ed.mark", "ed", Perm::Write, true, "aplica", "index_marker", ""),
    op("ed.trans", "ed", Perm::Write, true, "aplica", "set_transition", "puente journala params; nativo spec tipada dissolve/morph"),
    op("ed.speed", "ed", Perm::Write, true, "aplica", "-", "puente: v constante o ramp [[frame,rate]..] curva tau consumida en preview visor y export; nativo: sin retime tipado en Edit, retime_edit derivado constante"),
    op("ed.sel", "ed", Perm::Write, true, "aplica", "set_selection", "seleccion/playhead compartidos: mismas claves proyecto|selection/playhead journaladas en puente y nativo; nativo valida clip existente y playhead en secuencia, status/percepcion los leen"),
    op("ed.lift", "ed", Perm::Confirm, true, "aplica", "lift_range", "lift de rango multipista deja hueco y parte clips en bordes solo en pistas nombradas: puente cf; nativo lift_range preview+commit, dialogo enlazado/titulos siguen al clip"),
    op("ed.extract", "ed", Perm::Confirm, true, "aplica", "ripple_range", "extract de rango multipista cierra hueco solo en pistas nombradas: puente cf; nativo ripple_range preview+commit (duracion global/musica intactas)"),
    op("org.tag", "org", Perm::Write, true, "aplica", "project_ecap", "clasificacion de tomas rating 0..5/etiquetas por asset en params meta; nativo project_ecap con asset=sha256 registrado (validado antes de journalar)"),
    op("org.save", "org", Perm::Write, true, "aplica", "project_ecap", "coleccion inteligente como regla en params meta en ambas superficies; se reevalua en org.query, nunca lista congelada; regla null borra"),
    op("org.query", "org", Perm::Read, false, "lee", "project_ecap", "biblioteca: filtra assets (audio/usado/duracion/rating/etiqueta/texto), duplicados y relaciones asset->clips; nativo usos [track_id,item_id] y duracion available_samples/48000 (null si no consta)"),
    op("ed.media", "ed", Perm::Operator, false, "-", "register_media|replace_with_derivative", "registro de media = operador local; ningun RPC lo concede"),
    // Journal
    op("jr.undo", "jr", Perm::Write, true, "aplica", "action:undo", "va solo en el lote"),
    op("jr.redo", "jr", Perm::Write, true, "aplica", "action:redo", "va solo en el lote"),
    op("jr.snap", "jr", Perm::Write, false, "aplica", "-", "nativo: checkpoint interno automatico, sin op RPC"),
    // Color
    op("co.adj", "co", Perm::Write, true, "aplica", "set_color_program|set_timeline_color", "puente params con rangos PARAM_SPECS; nativo programa tipado sdr|hdr|hdr_advanced+source_sha256"),
    op("co.program", "co", Perm::Write, true, "-", "set_color_program", "puente: sin programa tipado; usa co.adj params"),
    op("co.nodal", "co", Perm::Write, true, "-", "set_nodal_color", "puente: grafo nodal solo como params vx/co genericos"),
    op("co.pipeline", "co", Perm::Write, true, "-", "set_color_pipeline", "puente: sin pipeline tipado"),
    op("co.film", "co", Perm::Write, true, "-", "set_film_finish|set_camera_group|remove_camera_group", "puente: sin film finish tipado"),
    op("co.version", "co", Perm::Write, true, "-", "save_color_version|activate_color_version|remove_color_version", "versiones de grade de la pila de capas: guardar foto, activar sustituye la pila en la misma transaccion; puente sin versiones"),
    op("co.preview", "co", Perm::Read, false, "-", "project_color_preview", "mide frames reales antes/despues+scopes; puente sin decodificador"),
    // Audio
    op("au.adj", "au", Perm::Write, true, "aplica", "set_mix", "puente params gain_db/pan/lufs con rango; nativo mezcla canonica del documento"),
    op("au.bus", "au", Perm::Write, true, "aplica", "set_mix", "buses dialogue/music/effects/master, grafo de inserts (restauracion/reverb/true_peak/ganancia/eq/compresor/puerta), sends y automatizacion, stereo|5.1 en nativo"),
    op("au.mix", "au", Perm::Write, true, "-", "set_mix", "puente: mezcla por params au.bus, no el objeto Mix"),
    op("au.voice", "au", Perm::Write, true, "aplica", "project_ecap", "EdiT Voice/Kokoro abierto mexicano es-MX: catalogo 57 perfiles (frescas Citlali/Xochitl/Rodrigo/Cuauhtemoc, graves/agudas naturales) (project_catalog voces) o cualquier catalogo_id/mezcla/emocion/acento/extra sin rechazar tipos de voz; peso_rr=2 defecto (R/rr pesada poderosa rɾ, abierto), modismos_mex, emocion centrada/intensidad/pausas; journala params voz|tgt|* (mezcla/velocidad/semitonos/emocion/modo/peso_rr/modismos/dialecto) con undo y con texto/out sintetiza WAV+recibo (Kokoro-82M Apache-2.0 si el modelo esta instalado; si no, fallback formantes declarado en el recibo, nunca otra voz en silencio)"),
    // Motion / títulos
    op("mo.adj", "mo", Perm::Write, true, "aplica", "set_motion", "puente params; nativo Motion tipado+source_sha256"),
    op("mo.kf", "mo", Perm::Write, true, "aplica", "set_motion", "keyframes por canal en nativo (channels/curves)"),
    op("mo.layer", "mo", Perm::Write, true, "aplica", "create_title|set_title_style|set_title_text", "puente params layer:id texto JSON o campos tipo/color/opacidad/x/y/ancho/alto/texto -> capas_motion; nativo capas tipadas; escena Motion con padres (jerarquia), repetidores y precomposiciones (motion|proyecto|precomp:<id>=Scene JSON, layer:<id>:precomp/desplazamiento_tiempo/escala_tiempo) en preview/export; curvas Bezier por clave layer:<id>:kf:<prop>@<frame>=[v,x1,y1,x2,y2]"),
    op("mo.motion", "mo", Perm::Write, true, "-", "set_motion", "puente: motion por params mo.adj/mo.kf"),
    // VFX
    op("vx.adj", "vx", Perm::Write, true, "aplica", "set_roto_mask|set_raster_mask|set_contour_mask|set_temporal_mask|set_projective_placement", "mascaras/colocacion tipadas+source_sha256+evidencia en nativo"),
    op("fx.add", "vx", Perm::Write, true, "aplica", "-", "puente params fx:nombre cantidad/JSON/campos -> efectos keying/mascara, pila clip_fx o grano; nativo pila en Motion.stack via set_motion"),
    op("fx.byp", "vx", Perm::Write, true, "aplica", "set_primitive_enabled", "primitivas/efectos habilitados en nativo"),
    op("fx.prim", "vx", Perm::Write, true, "-", "set_primitive|apply_primitive_plan|remove_primitive|move_primitive|duplicate_primitive", "registro tipado clase/item/source_sha256/payload/motivos/digest; clase abierta sin whitelist (voz/gen-audio incluidos), el motor valida cada clase; puente: clases via params fx/node/layer/obj"),
    op("co.timeline", "co", Perm::Write, true, "-", "set_timeline_color|remove_timeline_color|move_timeline_color|duplicate_timeline_color", "pila de color de secuencia tipada; puente co.adj params"),
    op("mo.title", "mo", Perm::Write, true, "-", "move_title|delete_title|set_title_style|remove_title_style", "puente: titulo por params mo.layer, sin codigo mo.title; nativo titulo tipado mover/borrar/estilo"),
    op("ed.org", "ed", Perm::Write, true, "-", "reorder_video_track|move_dialogue_track|permute_video|stack_video|position_video|set_connection|set_primary_storyline|compact_track|ripple_range|move_video_policy", "organizacion tipada del documento; puente sin equivalente (params no reordenan el documento)"),
    op("ed.multicam", "ed", Perm::Write, true, "-", "camera_cuts|change_camera", "multicamara tipada; puente sin equivalente"),
    op("ed.subclip", "ed", Perm::Write, true, "-", "create_subclip|remove_subclip", "subclips tipados; puente sin equivalente"),
    op("ed.seq", "ed", Perm::Write, true, "-", "duplicate_sequence|activate_sequence", "secuencias tipadas; puente una sola secuencia sesion"),
    op("ed.role", "ed", Perm::Write, true, "-", "define_role|assign_role", "roles/etiquetas tipados; puente params sem legados no equivalen"),
    op("ed.rate", "ed", Perm::Write, true, "-", "set_sequence_rate", "ritmo de secuencia racional tipado; puente perfil de sesion fijo"),
    op("ed.assembly", "ed", Perm::Write, true, "-", "assembly|splice|splice_batch", "montaje/splice tipado atomico; puente ed.ins/ed.rm por clip"),
    op("ed.replace", "ed", Perm::Write, true, "-", "replace_video", "reemplazar fuente del clip tipado (asset registrado); puente ed.rm+ed.ins"),
    op("ed.candidatos", "ed", Perm::Write, true, "-", "set_candidatos_montaje|evento_rama_montaje", "candidatos/ramas de montaje en el documento; puente plan/memoria ECAP no equivalen"),
    op("vx.node", "vx", Perm::Write, true, "aplica", "-", "puente params node:id tipo/cantidad/color/pluma o JSON -> efectos/fx_clip/grano; nativo grafo sin op Edit suelta; grafo VFX tipado journalado vfx|proyecto|grafo={nodos:[{id,operacion:{op,..},entradas}],salida} ejecutado por canal RGB lineal en preview/export; puertos imagen/mascara/escalar/trayectoria/profundidad/normal, solo entrada externa imagen se alimenta (profundidad/normal abstienen nombradas, no se inventan)"),
    op("vx.matte", "vx", Perm::Write, true, "-", "set_graphic_matte|remove_graphic_matte|set_temporal_mask|set_projective_placement", "puente: sin matte tipado con evidencia sha"),
    // 3D
    op("d3.adj", "d3", Perm::Write, true, "aplica", "set_scene_program", "puente params; nativo programa de escena tipado"),
    op("d3.obj", "d3", Perm::Write, true, "aplica", "set_scene_program", "puente params obj:id primitiva/material/pos/escala o JSON -> escenas3d; nativo objetos en programa de escena; malla editable: seleccion {vertices,caras} validada + pila modificadores JSON [subdividir|extruir_cara|proporcional|bisel|espejo] no destructiva sobre la primitiva -> Geometria::Malla en preview/export; export glTF de pieza por CLI panel3d-gltf (primitivas convertidas declaradas en inventario, sin sobrescribir)"),
    op("d3.scene", "d3", Perm::Write, true, "-", "set_scene_program", "puente: escena por params d3.obj (primitivas agrupadas por rango, camara/luz por defecto declaradas)"),
    // Subtítulos / exportación
    op("sub.cue", "ex", Perm::Write, true, "aplica", "set_subtitle_cues", "cues del documento con undo y pista mov_text en nativo"),
    op("ex.out", "ex", Perm::Confirm, false, "aplica", "project_ecap", "con out: entrega real local en entregas/ sin sobrescribir ni publicar, recibo/QC/sha256 (puente consume params; nativo preset entrega_propia o MP4 render_program completo, draft abstiene nombrado); con cola:[{out,preset?,draft?}] o cola:true (journalada export|proyecto|cola) cola secuencial multiformato con manifiesto recuperable sha256, progreso en cuadros y cancelacion segura intra-trabajo (puente /api/export/cola, parcial retirado); canales 2|5.1 (con surround/centro/lfe por fuente/bus mezcla 5.1 de buses real + monitor Lo/Ro y niveles por canal, sin colocacion upmix declarado; master/png/mp4_pcm entero, comprimido abstiene nombrado); vfr PTS racionales exactos [[num,den]]/muestras48k sin resampleo silencioso, mp4/mov/mkv distribucion sin B-frames ni bitrate fijo y master con sidecar .vfr.json, preview mismo mapeo; QC de senal re-decodificado en distribucion/webm (hdr/hevc abstencion declarada si el decoder no casa); con n/v journala preset/params; va solo, base_rev actual"),
    // Percepción y estado (lectura medida)
    op("perception.get", "perc", Perm::Read, false, "lee", "project_perception", "lv0..6; pixeles/scopes/loudness/beats medidos o abstencion nombrada; lv3 imagenes PNG reales y lv5 fragmento frames+WAV como content blocks MCP acotados (media/media_bytes/frag_s); cache de evidencias unica (douno_core::evidencia_cache) entre sesiones verificada sha256 en puente y nativo: puente ev=[sha,bytes,cache,r_ev] con have omite lo que el cliente ya tiene y ev_sha recupera verificado; nativo cache:hit|miss|corrupta re-medida"),
    op("project.status", "jr", Perm::Read, false, "lee", "project_status", "revision, tracks, items con source_sha256, lock, undo/redo"),
    op("project.catalog", "jr", Perm::Read, false, "lee", "project_catalog", "este catalogo unico + digest + rangos"),
    // ECAP: semantica compartida douno_core::ecap (puente edit_ecap,
    // nativo project_ecap); formas ricas b2 solo en el puente, que
    // tiene proyecto/assets para medir (ref.profile/research.get).
    op("research.note", "ecap", Perm::Write, true, "aplica", "project_ecap", "registro estructurado titulo/texto/fuente/conf/decision/evidencia en research|nota:<id>|rec+memoria operativa en ambas superficies (douno_core::ecap, EdiT sin red, nunca proc=medido) o legado n/v"),
    op("research.query", "ecap", Perm::Read, false, "lee", "project_ecap", "consulta compacta sobre memoria del proyecto; puente ordena research/ref(AV Signature)/sem estructurados + legado + catalogo, nativo hits params + catalogo; lo externo se registra con research.note"),
    op("research.get", "ecap", Perm::Read, false, "lee", "project_ecap", "registros research.* compactos o uno completo por id en ambas superficies (douno_core::ecap); sin registros abstiene nombrado"),
    op("ref.profile", "ecap", Perm::Write, true, "aplica", "project_ecap", "AV Signature medida desde asset registrado en ambas superficies (ritmo/cortes/paleta/loudness/evidencias, rasgos adaptar/descartar) journalada troceada+memoria audiovisual, sin copiar contenido; sin material real abstiene nombrado"),
    op("ref.set", "ecap", Perm::Write, true, "aplica", "project_ecap", "decision adaptar/descartar/observar por rasgo de firma (id+rasgo+decision) o legado n/v, en puente y nativo"),
    op("ref.get", "ecap", Perm::Read, false, "lee", "project_ecap", "firmas AV compactas, una completa por id, + params ref legados, en puente y nativo; puente con evidencia cacheada sha256 persistente (ev/have omite, ev_sha recupera verificado, misma cache unica de evidencias)"),
    op("intent.set", "ecap", Perm::Write, true, "aplica", "project_ecap", "meta viva + campos + protegidos en params intent|proyecto|* en ambas; protegida abstiene en toda ruta"),
    op("intent.get", "ecap", Perm::Read, false, "lee", "project_ecap", "meta + protegidos y sus valores"),
    op("sem.set", "ecap", Perm::Write, true, "aplica", "project_ecap", "persona/evento/relacion narrativa/objeto/accion/lugar/escena suministrados con procedencia/confianza/decision/evidencia temporal en sem|ent:<id>|rec+memoria creativa en ambas superficies (puente valida ademas que tgt clip/asset exista; nativo valida tgt ref: contra firma), o legado tgt/n/v; nunca inventadas"),
    op("sem.get", "ecap", Perm::Read, false, "lee", "project_ecap", "registros sem.* compactos filtrables (kind/decision/tgt) o uno completo por id + etiquetas legadas en ambas superficies"),
    op("plan.set", "ecap", Perm::Write, true, "aplica", "project_ecap", "goal+pasos en params plan|proyecto|*"),
    op("plan.get", "ecap", Perm::Read, false, "lee", "project_ecap", ""),
    op("cap.require", "ecap", Perm::Read, false, "lee", "project_catalog", "limites desde este contrato en ambas"),
    op("mem.set", "ecap", Perm::Write, true, "aplica", "project_ecap", "3 memorias creativa|audiovisual|operativa en params memoria|k|n, del proyecto no de la sesion"),
    op("mem.get", "ecap", Perm::Read, false, "lee", "project_ecap", ""),
    op("exec.log", "ecap", Perm::Read, false, "lee", "project_ecap", "puente: registro IA persistido con used/goal; nativo: eventos del journal v2 (seq/request/ops), archivados tras checkpoint solo recibo; journal es la verdad en ambas"),
    op("eval.q", "ecap", Perm::Read, false, "lee", "project_ecap", "Q=wiI+wrR+wnN+weE+wtT-wcC, I..C o dims dim22 completos; store=1 journala eval|proyecto|q+q_detalle en ambas"),
    op("rev.delta", "ecap", Perm::Write, true, "aplica", "project_ecap", "direccion incremental: solo variables que cambian, protegidos abstienen sin allow_partial, sin cambio no journala; params color/audio/... en nativo no sustituyen el programa tipado de render"),
    op("budget.set", "ecap", Perm::Write, true, "aplica", "project_ecap", "tk_max en params budget|proyecto|tk_max en ambas; puente: sobre el limite integral mutaciones/percepcion lv>=2 se bloquean, lecturas y budget.set nunca"),
    op("budget.get", "ecap", Perm::Read, false, "lee", "project_ecap", "puente: libro integral token_ledger por fase (catalogo/estado/delta/percepcion texto+media/plan/ecap/herramienta/razonamiento/reporte), formulas declaradas, reporte compacto y stats ev_cache, persistido; medido y razonamiento declarado siempre separados (sin reporte = sin_reportar, total parcial); nativo: mismo libro integral persistido en token-ledger.json junto al journal (fases ecap/percepcion/reporte de project_ecap) + tk_max journalado"),

    // Fase 4: imagen/web/graficos/3D/Motion/VFX/ramas/motor/macros.
    // Autoridad comun douno_core::esl_fase4 -> SetParam journalado en
    // puente y nativo (project_ecap); consumidor preview/export con
    // recibo (capas motion, grafo VFX, objetos 3D, motor, ramas).
    op("img.trace", "img", Perm::Write, true, "aplica", "project_ecap", "imagen->capas declaradas por el agente (config img|tgt|trace:id + capas motion que componen); sin capas el recibo abstiene y con asset el trazado medido exige pieza_desde_imagen en la superficie: nunca se declara trazado medido sin medir"),
    op("img.parts", "img", Perm::Write, true, "aplica", "project_ecap", "imagen en partes editables: registro img|tgt|parts:id + cada parte como capa motion independiente (mover/animar por separado)"),
    op("img.pieza", "img", Perm::Write, true, "aplica", "project_ecap", "pieza imagen-codigo-web en img|proyecto|pieza:id, tres formas: payload inline <=32768 o ref_pieza+digest al registro journal imagen_web; JSON PiezaImagenWeb {start,end,svg}; o codigo/svg+inicio/fin/capas (con svg tambien web compilado+rango). Con svg el consumidor la hornea cuadro a cuadro como capas motion con reloj racional, con codigo compone sus capas, ref sin journal abstiene nombrada; null borra"),
    op("comp.escena", "comp", Perm::Write, true, "aplica", "project_ecap", "escena de composicion espacial en comp|proyecto|escena:id, tres formas: payload inline o ref_pieza+digest al registro comp_espacial (motor espacial real como etapa final identica preview/export; ref sin journal abstiene nombrada); JSON ComposicionEspacial en composicion; o capas motion/objetos 3d declarados en 1 revision con grupo y registro. Sin insumo abstiene nombrando lo que falta; null borra"),
    op("comp.direccion", "comp", Perm::Write, true, "aplica", "project_ecap", "direccion de la escena comp.escena:id: intencion/peso (registro direccion:id), objetivo/mood/energia (direccion semantica Q(x) en intent:id) o direccion de luz [x,y,z]+intensidad/ambiente (registro + grafo VFX reluz aproximado declarado); sin escena previa abstiene nombrada"),
    op("comp.rama", "comp", Perm::Write, true, "aplica", "project_ecap", "rama de composicion: memoria de escena (escena/desde/nota en rama:id), rama espacial con ops sobre la escena, o rama desde escena/principal con foto de identidad del estado (conteo+hash, duplicada se rechaza); la rama de proyecto con delta es cr.*"),
    op("web.compile", "web", Perm::Write, true, "aplica", "project_ecap", "HTML/SVG declarativo -> IR web propia sin navegador (web|proyecto|compilado:id + rango); el consumidor parsea con web_ir y compone primitivas como capas motion, abstenciones del parseo nombradas"),
    op("web.export", "web", Perm::Write, true, "aplica", "project_ecap", "exporta la composicion web compilada como capas|html|json: artefacto real generado por el consumidor (bytes+sha256 en el recibo) y escrito junto a la salida en la entrega; sin web.compile previa abstiene, nunca ok sin artefacto"),
    op("web.sync", "web", Perm::Write, true, "aplica", "project_ecap", "reloj racional de la composicion web (fps_num/fps_den + offset en cuadros, web|proyecto|sync:id): mismo fotograma en preview y export"),
    op("gx.link", "gx", Perm::Write, true, "aplica", "project_ecap", "enlaza propiedad de una capa a otra (motion|layer:b|bind:prop=layer:a.prop); el consumidor resuelve el enlace al componer"),
    op("gx.swap", "gx", Perm::Write, true, "aplica", "project_ecap", "intercambia posiciones x/y journaladas de dos capas en 1 revision; sin posiciones journaladas abstiene nombrando la capa"),
    op("gx.group", "gx", Perm::Write, true, "aplica", "project_ecap", "grupo grafico: motion|proyecto|grupo:id {capas,opacidad} + marca grupo en cada capa; opacidad del grupo multiplica al componer"),
    op("d3.depth", "d3", Perm::Write, true, "aplica", "project_ecap", "profundidad z del objeto (3d|obj:id|profundidad) aplicada sobre su pos en la escena del consumidor"),
    op("d3.extrude", "d3", Perm::Write, true, "aplica", "project_ecap", "extruye una cara anadiendo extruir_cara a la pila de modificadores no destructiva del objeto (sin pisar la pila existente)"),
    op("d3.material", "d3", Perm::Write, true, "aplica", "project_ecap", "material del objeto: nombre/color/metalness/roughness/opacidad/emisivo en 3d|obj:id|campo, consumido por la escena 3D"),
    op("mo.bind", "mo", Perm::Write, true, "aplica", "project_ecap", "vincula propiedad Motion a otra capa o expresion (motion|layer:id|bind:prop); el consumidor resuelve layer:origen.prop al componer"),
    op("vx.relight", "vx", Perm::Write, true, "aplica", "project_ecap", "reluz lambertiana: grafo VFX tipado con normal derivada del cuadro (gradiente de luma, aproximada y declarada en el recibo, no medida)"),
    op("vx.occlude", "vx", Perm::Write, true, "aplica", "project_ecap", "oclusion/profundidad de campo: grafo VFX con profundidad derivada de luma (aproximada declarada) y desenfoque por |z-foco|"),
    op("cr.branch", "cr", Perm::Write, true, "aplica", "project_ecap", "rama creativa con foto de identidad del estado (conteo+hash de params al ramificar) en cr|proyecto|rama:id; duplicada se rechaza"),
    op("cr.compare", "cr", Perm::Read, false, "lee", "project_ecap", "compara dos ramas (origen, estado, hash al ramificar); rama ausente abstiene nombrada"),
    op("cr.merge", "cr", Perm::Write, true, "aplica", "project_ecap", "fusiona el delta rama-base (base troceada al ramificar, cr.set escribe en la rama) sobre principal: claves tocadas en ambos = conflicto tipado sin pisar (fusion_parcial); inexistente o ya fusionada abstiene"),
    op("engine.select", "engine", Perm::Write, true, "aplica", "project_ecap", "seleccion de motor auto|nativo|ffmpeg|craft|cpu|gpu (engine|proyecto|select): la ruta ejecutada de la entrega nativa es nativo-cpu y el recibo la declara; ffmpeg/craft/gpu abstienen nombrados en la puerta de render, sin fallback silencioso"),
    op("macro.define", "ecap", Perm::Write, true, "aplica", "project_ecap", "macrooperacion nombrada: ops ESL/ECAP journalables guardadas en el proyecto (plan|macro:id|ops), sin anidar macros"),
    op("macro.run", "ecap", Perm::Write, true, "aplica", "project_ecap", "expande la macro contra params simulados paso a paso y journala todo en 1 revision atomica (tope 64 comandos); invocar cuesta ~decenas de tokens frente a expandir a mano"),
    op("macro.list", "ecap", Perm::Read, false, "lee", "project_ecap", "macros del proyecto con ops y tokens estimados invocar vs expandido (bytes/4 declarado)"),
    op("ir.sistema", "ir", Perm::Write, true, "aplica", "project_ecap", "IR creativa unificada: params ir|proyecto|sistema=JSON SistemaCreativo (grafos cooperativos por dominio imagen_codigo/web/motion/vfx/escena3d/senales con puertos tipados unidad/rango, enlaces entre grafos, canal paralelo lineal/no lineal complementario fuera del grafo); consumidor comun preview/export (capas Motion/web/imagen, grafo VFX, escenas 3D, series de senales horneadas en opacidad, canal en luz lineal) con recibo por nodo; sistema invalido abstiene nombrado sin aplicar parcial del sistema; null borra; undo journal"),
    op("budget.usage", "ecap", Perm::Write, false, "aplica", "project_ecap", "usage declarado por el agente {input_tk?,output_tk?,razonamiento_tk?,fuente} en ambas superficies; solo razonamiento suma al total integral, nunca inventado; sin reporte = sin_reportar"),
];

/// Busca una operación por código estable.
pub fn op_spec(code: &str) -> Option<&'static OpSpec> {
    OPS.iter().find(|o| o.code == code)
}

/// Niveles de percepción: qué se sirve en cada nivel y qué insumo
/// real exige. Sin insumo, abstención nombrada (nunca inventado).
pub const PERCEPTION_LEVELS: &[(&str, &str)] = &[
    ("lv0", "metadatos: perfil, duracion, assets, revision"),
    ("lv1", "estructura/cortes reales de la timeline"),
    ("lv2", "ritmo/escenas/loudness medidos (music_map/clip maps o extracto de audio renderizado)"),
    ("lv3", "frames representativos como imagenes PNG reales embebidas (content block image base64, proof/visor) + pixeles/scopes medidos"),
    ("lv4", "entidades/acciones solo desde datos reales (sem.*, titulos/composiciones, efectos, voz candidata)"),
    ("lv5", "fragmento embebido (secuencia de frames PNG + audio WAV, content blocks) y transcripcion solo desde cues existentes; sin insumo = abstencion nombrada"),
    ("lv6", "detalle: imagenes lv3 + fragmento lv5 + params/efectos/mezcla y metricas completas acotadas al mismo presupuesto de media"),
];

/// Digest estable del contrato (FNV-1a 64 sobre la forma canónica).
/// Puente y nativo sirven el mismo: si un cliente ve otro digest,
/// está hablando con otra versión y debe redescubrir el catálogo.
pub fn digest() -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |s: &str| {
        for b in s.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= 0xff;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    eat(&CONTRACT_V.to_string());
    for (d, n, lo, hi, u) in PARAM_SPECS {
        eat(&format!("{d}|{n}|{lo}|{hi}|{u}"));
    }
    for o in OPS {
        eat(&format!(
            "{}|{}|{}|{}|{}|{}|{}",
            o.code,
            o.dept,
            o.perm.as_str(),
            o.reversible,
            o.puente,
            o.nativo,
            o.why
        ));
    }
    for (d, r) in COLOR_PROGRAMS {
        eat(&format!("{d}|{r}"));
    }
    eat(&format!(
        "media|{MAX_MEDIA_BYTES}|{MAX_FRAGMENT_FRAMES}|{MAX_FRAGMENT_S}|{MEDIA_FRAME_W}|{MEDIA_FRAGMENT_W}"
    ));
    for voz in crate::voz_catalogo::CATALOGO_VOCES {
        eat(&format!("voz|{}|{}|{}", voz.id, voz.mezcla, voz.velocidad_base));
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogo_codigos_unicos_y_departamentos_cubiertos() {
        let mut codes: Vec<_> = OPS.iter().map(|o| o.code).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), OPS.len(), "codigos duplicados");
        for dept in ["ed", "org", "co", "au", "mo", "vx", "d3", "ex", "jr", "perc", "ecap", "img", "web", "gx", "cr", "engine", "ir", "comp"] {
            assert!(OPS.iter().any(|o| o.dept == dept), "sin ops de {dept}");
        }
        // Audio/Motion/VFX/3D ejecutables en nativo, no solo params.
        for code in ["au.mix", "mo.motion", "vx.matte", "d3.scene", "co.program"] {
            let o = op_spec(code).unwrap();
            assert_ne!(o.nativo, "-", "{code} sin ejecucion nativa");
            assert_eq!(o.perm, Perm::Write);
        }
        // Lo que ninguna superficie ejecuta se declara abstencion.
        assert_eq!(op_spec("research.query").unwrap().perm, Perm::Read);
        // ECAP memoria/intencion/evaluacion ejecutables en nativo.
        for code in ["intent.set", "intent.get", "mem.set", "mem.get", "eval.q",
                     "rev.delta", "research.note", "research.query", "ref.set",
                     "sem.set", "plan.set", "budget.set", "budget.get", "exec.log"] {
            assert_eq!(op_spec(code).unwrap().nativo, "project_ecap", "{code} sin nativo");
        }
        assert_eq!(op_spec("ex.out").unwrap().perm, Perm::Confirm);
        // Paridad nativa fase 2: lift/extract/dup/sel/trk-/rename/org/ref/ex ejecutan en nativo.
        for (code, token) in [("ed.lift","lift_range"),("ed.extract","ripple_range"),
            ("ed.dup","duplicate_video"),("ed.sel","set_selection"),("ed.trk-","remove_track"),
            ("ed.rename","rename_track"),("org.tag","project_ecap"),("org.save","project_ecap"),
            ("org.query","project_ecap"),("ex.out","project_ecap"),("ref.profile","project_ecap")] {
            assert_eq!(op_spec(code).unwrap().nativo, token, "{code} sin ejecucion nativa");
        }
        assert_eq!(op_spec("ed.media").unwrap().perm, Perm::Operator);
        assert_eq!(op_spec("ed.rm").unwrap().perm, Perm::Confirm);
    }

    #[test]
    fn rangos_y_digest_estables() {
        assert_eq!(param_range("color", "exposure"), Some((-8.0, 8.0, "ev")));
        assert_eq!(param_range("audio", "exposure"), None, "sin herencia entre dominios");
        assert!(param_numeric_known("gain_db"));
        assert_eq!(digest().len(), 16);
        assert_eq!(digest(), digest());
        assert!(COLOR_PROGRAMS.iter().any(|(d, _)| *d == "hdr_advanced"));
    }

    #[test]
    fn media_base64_presupuesto_y_tokens() {
        // Vectores RFC 4648.
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(&[0x89, b'P', b'N', b'G']), "iVBORw==");
        assert_eq!(media_budget(false, Some(999_999)), 0);
        assert_eq!(media_budget(true, None), MAX_MEDIA_BYTES);
        assert_eq!(media_budget(true, Some(10)), 10);
        assert_eq!(media_budget(true, Some(u64::MAX)), MAX_MEDIA_BYTES);
        assert_eq!(image_tokens_est(480, 270), 173);
        assert_eq!(audio_tokens_est(4.0), 128);
    }
}
