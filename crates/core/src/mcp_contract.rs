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
pub const CONTRACT_V: u32 = 1;
/// Ops máximas por lote/plan en ambas superficies.
pub const MAX_OPS: usize = 64;
/// Presupuesto editorial: 2 h a 60 fps (Clock::MAX_SECONDS del nativo).
pub const MAX_FRAME: i64 = 432_000;
/// Ids de item/track en el journal v2 (`valid_id`).
pub const MAX_ID_CHARS: usize = 128;
/// Texto de parámetro (ParamValue::Text).
pub const MAX_TEXT_CHARS: usize = 4096;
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

/// Dominios de parámetro del journal v1 (validate_param_key).
pub const PARAM_DOMAINS: &[&str] = &[
    "color", "audio", "motion", "vfx", "3d", "export", "mezcla", "subtitulos", "meta", "intent",
    "memoria", "eval", "plan", "perception", "sem", "ref", "research", "cap", "budget", "rev",
    "exec", "timeline", "proyecto",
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
    ("confirm", "quitar clip exige confirm:true (puente ed.rm); en nativo remove_media pasa por preview+commit del operador"),
    ("operator", "registrar media nueva y publicar/borrar originales son del operador local, nunca de un argumento RPC"),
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
    op("ed.dup", "ed", Perm::Write, true, "aplica", "-", "nativo: sin duplicar clip tipado (duplicate_sequence es otra cosa); insumo: op Edit nueva"),
    op("ed.mark", "ed", Perm::Write, true, "aplica", "index_marker", ""),
    op("ed.trans", "ed", Perm::Write, true, "aplica", "set_transition", "puente journala params; nativo spec tipada dissolve/morph"),
    op("ed.speed", "ed", Perm::Write, true, "aplica", "-", "nativo: sin retime tipado en Edit; insumo: comando retime con resampling declarado"),
    op("ed.sel", "ed", Perm::Write, true, "aplica", "-", "seleccion/playhead compartidos viven en params del puente; nativo no los journala"),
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
    op("co.film", "co", Perm::Write, true, "-", "set_film_finish|set_camera_group", "puente: sin film finish tipado"),
    op("co.preview", "co", Perm::Read, false, "-", "project_color_preview", "mide frames reales antes/despues+scopes; puente sin decodificador"),
    // Audio
    op("au.adj", "au", Perm::Write, true, "aplica", "set_mix", "puente params gain_db/pan/lufs con rango; nativo mezcla canonica del documento"),
    op("au.bus", "au", Perm::Write, true, "aplica", "set_mix", "buses dialogue/music/effects/master, grafo de inserts, stereo|5.1 en nativo"),
    op("au.mix", "au", Perm::Write, true, "-", "set_mix", "puente: mezcla por params au.bus, no el objeto Mix"),
    // Motion / títulos
    op("mo.adj", "mo", Perm::Write, true, "aplica", "set_motion", "puente params; nativo Motion tipado+source_sha256"),
    op("mo.kf", "mo", Perm::Write, true, "aplica", "set_motion", "keyframes por canal en nativo (channels/curves)"),
    op("mo.layer", "mo", Perm::Write, true, "aplica", "create_title|set_title_style|set_title_text", "capas/composiciones tipadas en nativo"),
    op("mo.motion", "mo", Perm::Write, true, "-", "set_motion", "puente: motion por params mo.adj/mo.kf"),
    // VFX
    op("vx.adj", "vx", Perm::Write, true, "aplica", "set_roto_mask|set_raster_mask|set_contour_mask", "mascaras tipadas+source_sha256 en nativo"),
    op("fx.add", "vx", Perm::Write, true, "aplica", "-", "nativo: pila fx vive en Motion.stack via set_motion, sin op suelta"),
    op("fx.byp", "vx", Perm::Write, true, "aplica", "set_primitive_enabled", "primitivas/efectos habilitados en nativo"),
    op("vx.node", "vx", Perm::Write, true, "aplica", "-", "nativo: grafo VFX sin op Edit suelta; insumo: op de grafo tipada"),
    op("vx.matte", "vx", Perm::Write, true, "-", "set_graphic_matte|set_temporal_mask|set_projective_placement", "puente: sin matte tipado con evidencia sha"),
    // 3D
    op("d3.adj", "d3", Perm::Write, true, "aplica", "set_scene_program", "puente params; nativo programa de escena tipado"),
    op("d3.obj", "d3", Perm::Write, true, "aplica", "set_scene_program", "objetos dentro del programa de escena nativo"),
    op("d3.scene", "d3", Perm::Write, true, "-", "set_scene_program", "puente: escena por params d3.obj"),
    // Subtítulos / exportación
    op("sub.cue", "ex", Perm::Write, true, "aplica", "set_subtitle_cues", "cues del documento con undo y pista mov_text en nativo"),
    op("ex.out", "ex", Perm::Abstain, true, "aplica", "-", "journala preset/params; la entrega renderizada no la dispara ningun MCP todavia: insumo op de entrega con recibo/QC"),
    // Percepción y estado (lectura medida)
    op("perception.get", "perc", Perm::Read, false, "lee", "project_perception", "lv0..6; pixeles/scopes/loudness/beats medidos o abstencion nombrada por insumo"),
    op("project.status", "jr", Perm::Read, false, "lee", "project_status", "revision, tracks, items con source_sha256, lock, undo/redo"),
    op("project.catalog", "jr", Perm::Read, false, "lee", "project_catalog", "este catalogo unico + digest + rangos"),
    // ECAP (puente; nativo las declara para no divergir)
    op("research.note", "ecap", Perm::Write, true, "aplica", "-", "memoria ECAP del puente; nativo sin params ECAP"),
    op("research.query", "ecap", Perm::Abstain, false, "-", "-", "sin red en ninguna superficie MCP; registra con research.note"),
    op("ref.set", "ecap", Perm::Write, true, "aplica", "-", "perfil de referencia en params del puente"),
    op("ref.get", "ecap", Perm::Read, false, "lee", "-", ""),
    op("intent.set", "ecap", Perm::Write, true, "aplica", "-", "meta+protegidos del puente"),
    op("intent.get", "ecap", Perm::Read, false, "lee", "-", ""),
    op("sem.set", "ecap", Perm::Write, true, "aplica", "-", "etiquetas semanticas suministradas, nunca inventadas"),
    op("sem.get", "ecap", Perm::Read, false, "lee", "-", ""),
    op("plan.set", "ecap", Perm::Write, true, "aplica", "-", ""),
    op("plan.get", "ecap", Perm::Read, false, "lee", "-", ""),
    op("cap.require", "ecap", Perm::Read, false, "lee", "project_catalog", "limites desde este contrato en ambas"),
    op("mem.set", "ecap", Perm::Write, true, "aplica", "-", ""),
    op("mem.get", "ecap", Perm::Read, false, "lee", "-", ""),
    op("exec.log", "ecap", Perm::Read, false, "lee", "-", "log ECAP en memoria del puente; journal es la verdad"),
    op("eval.q", "ecap", Perm::Read, false, "lee", "-", "Q 22 dims; store journala en puente"),
    op("rev.delta", "ecap", Perm::Write, true, "aplica", "-", "direccion incremental por variables en puente"),
    op("budget.set", "ecap", Perm::Write, true, "aplica", "-", ""),
    op("budget.get", "ecap", Perm::Read, false, "lee", "-", ""),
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
    ("lv3", "frames representativos con pixeles medidos (media decodificable o proof del motor) + scopes compactos"),
    ("lv4", "entidades/acciones solo desde datos reales (sem.*, titulos/composiciones, efectos, voz candidata)"),
    ("lv5", "transcripcion solo desde cues/subtitulos existentes (Whisper o panel); sin cues = abstencion nombrada"),
    ("lv6", "detalle: params/efectos/mezcla y metricas completas acotadas"),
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
        for dept in ["ed", "co", "au", "mo", "vx", "d3", "ex", "jr", "perc", "ecap"] {
            assert!(OPS.iter().any(|o| o.dept == dept), "sin ops de {dept}");
        }
        // Audio/Motion/VFX/3D ejecutables en nativo, no solo params.
        for code in ["au.mix", "mo.motion", "vx.matte", "d3.scene", "co.program"] {
            let o = op_spec(code).unwrap();
            assert_ne!(o.nativo, "-", "{code} sin ejecucion nativa");
            assert_eq!(o.perm, Perm::Write);
        }
        // Lo que ninguna superficie ejecuta se declara abstencion.
        assert_eq!(op_spec("research.query").unwrap().perm, Perm::Abstain);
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
}
