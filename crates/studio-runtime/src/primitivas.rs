//! Primitivas de la segunda ola como operaciones del journal.
//!
//! Limpieza de audio, keying, máscara feather, tracking, estabilización,
//! transiciones, freeze/reverse, estilo por referencia y flujo de un clic
//! de corrientes entran al editor por la misma puerta que las capas de
//! ajuste de color: un registro versionado en `settings`
//! (`_edit_primitivas_v1`), validado en cada transacción y en cada replay,
//! con motivos visibles y digest de aprobación (patrón EXP-P2: aprobar =
//! firmar el digest exacto de lo revisado; si algo cambió, no se aplica).
//!
//! El payload viaja como JSON y se valida contra el tipo real de cada
//! primitiva (`Keyer::valid`, `FeatherMask::valid`, `Ramp::validate`,
//! `Proposal::approve`, `validar_composicion`, …): el journal nunca guarda
//! parámetros que la primitiva rechazaría al ejecutarse. Nada se hornea en
//! el medio; quitar el registro o deshacer la transacción restaura el
//! documento exacto.
//!
//! La pista de subtítulos del documento vive en `settings`
//! (`_edit_subtitulos_v1`, versionada) y solo entra por un registro
//! aprobado: la clase `subtitle_track` (importar SRT/VTT/TTML) o el plan
//! de corrientes aplicado, cuyos cues se escriben en la misma
//! transacción. La pista guardada cita origen y digest de aprobación y
//! se revalida en cada transacción/replay contra ese registro: alterarla
//! sin reaprobación rechaza. Proyectos previos sin la clave cargan igual
//! (sin pista). Exportar a SRT/VTT/TTML verifica la ida y vuelta contra
//! el modelo de `subtitles`: lo no representable sin pérdida se rechaza
//! explícitamente, nunca se descarta en silencio.
use super::*;
use douno_core::project_v2::{Role, Source};

pub const KEY: &str = "_edit_primitivas_v1";
const MAX_REGISTROS: usize = 64;
const MAX_MOTIVOS: usize = 32;
const MAX_MOTIVO_CHARS: usize = 280;

/// Clases admitidas. Las de clip se atan a un item de video y a la
/// identidad (SHA-256) de su fuente; las de secuencia describen una
/// propuesta aprobada sobre todo el montaje.
pub const CLASES_CLIP: [&str; 6] = [
    "keying",
    "feather_mask",
    "tracked_mask",
    "tracking",
    "stabilization",
    "freeze_reverse",
];
/// Clases atadas a un item gráfico (título/composición), sin fuente de
/// medio: el item es la identidad y su duración acota los keyframes.
pub const CLASES_GRAFICO: [&str; 1] = ["title_keyframes"];
pub const CLASES_SECUENCIA: [&str; 27] = [
    "audio_cleanup",
    "transition",
    "style_reference",
    "corrientes",
    "subtitle_track",
    // Panel VFX · Motion (ver `panel`): sólido, plantilla compartible y
    // expresión segura; multi-instancia en `set`.
    "solid",
    "humo_titulo",
    "motion_template",
    "expression",
    // Escena 3D (ver `panel3d`): multi-instancia en `set`.
    "scene3d",
    // Selector de motor de medios (ver `panel_motor`): clase única,
    // reaplicar sustituye la selección anterior en la misma transacción.
    "motor",
    // Entrega nativa (fundido/títulos/loudness de la salida Y4M+WAV):
    // clase única, reaplicar sustituye.
    "entrega_nativa",
    // Cuentagotas de color de escena (ver `cuentagotas`):
    // multi-instancia; escribe su capa de color al confirmar.
    "cuentagotas",
    // Estilo animado programable (ver `panel::EstiloAnimado`):
    // multi-instancia; programa determinista journalado.
    "estilo_animado",
    // Color profesional (grafo residente journalado): multi-instancia.
    "color_profesional",
    // Plantilla de escena ajustable/compartible (ver `panel`):
    // multi-instancia, partes medidas movibles.
    "plantilla_escena",
    // Anuncio de mapa y de producto programables (paquete D):
    // multi-instancia; la escena se genera al componer.
    "motion_mapa",
    "motion_anuncio",
    // RAW foto importado (ver `raw_editor`): multi-instancia;
    // procedencia, QC e inventario firmado, sin hornear píxeles.
    "raw_frontera",
    // Paquete 4: composición HTML declarativa y video 3D programable.
    "composicion_html",
    "video_3d",
    // Paquete 5 (ver `morph_formas`): morphing atado al clip
    // saliente como transition; forma rápida multi-instancia.
    "morphing",
    "forma_rapida",
    // Paquete 2-3 (ver `grafo_web3d`): grafo creativo persistido con
    // enlaces tipados a parámetros reales; multi-instancia.
    "grafo_creativo",
    // Gaussian Splatting desde foto (ver `superficie_splats`):
    // multi-instancia; render por cuadro con cámara interpolada.
    "splats",
    // Efecto plugin WASM aislado (ver `plugin_wasm_journal`):
    // multi-instancia; journalado y ejecutado en entrega.
    "plugin_wasm",
    // Pieza imagen↔código↔web (ver `imagen_web`): multi-instancia;
    // su consumidor de capas ya existía en `panel::capas_de_registros`
    // pero la clase no estaba en el journal, así que `op_pieza`
    // producía un registro que `validar` rechazaba como desconocido.
    "imagen_web",
    // NOTA conexión total (2027-01-02): no hay clase `comp_espacial`
    // en 9d4fe3d (ni tipo payload ni consumidor; venía sucia en la
    // rama fase4). No se inventa una clase fantasma: la composición
    // espacial entra hoy por ECAP `comp.escena`/`comp.direccion`/
    // `comp.rama` sobre params motion/3d/vfx que el consumidor ya
    // compone. Si la clase llega, se añade aquí con su payload,
    // su brazo en `validar_payload`, fila de catálogo y vía en
    // `catalogo_aplicar` en el mismo gesto (los tests de contrato
    // lo exigen).
];

/// Ámbito de una clase del journal, derivado de las enumeraciones
/// canónicas de arriba. `None` = no es clase del journal (superficie
/// del editor que vive en otro registro). El catálogo del panel
/// deriva de aquí y su prueba de contrato exige una fila por clase:
/// añadir una clase sin fila visible rompe la prueba (P-INT-02).
pub fn ambito_de(clase: &str) -> Option<&'static str> {
    if CLASES_CLIP.contains(&clase) {
        Some("clip")
    } else if CLASES_GRAFICO.contains(&clase) {
        Some("grafico")
    } else if CLASES_SECUENCIA.contains(&clase) {
        Some("secuencia")
    } else {
        None
    }
}

/// Título quemado journalado para la entrega nativa: rango en
/// muestras a 48 kHz y texto (líneas con `\n`), la misma forma que
/// `douno_export::TituloNativo`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TituloEntrega {
    pub inicio: u64,
    pub fin: u64,
    pub texto: String,
}

/// Objetivo loudness journalado (BS.1770 propio de la salida
/// nativa): LUFS, techo true-peak y déficit máximo aceptado.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LoudnessEntrega {
    pub objetivo_lufs: f64,
    pub techo_dbtp: f64,
    pub deficit_maximo_lu: f64,
}

/// Opciones de entrega nativa emitidas desde el journal/panel, no
/// solo por CLI: fundido cruzado en fronteras, títulos quemados y
/// loudness propio. Clase única `entrega_nativa` con motivos y
/// digest; el puente `opciones_nativas` las convierte junto al
/// resto de primitivas (VFX/motion/τ/limpieza/subtítulos) en
/// `OpcionesNativas` para `render_con`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct EntregaNativa {
    pub fundido_cruzado_cuadros: u64,
    pub titulos: Vec<TituloEntrega>,
    pub loudness: Option<LoudnessEntrega>,
    /// Quema los cues de la pista de subtítulos journalada en su
    /// ventana temporal (barra baja, fuente bitmap propia).
    #[serde(default)]
    pub subtitulos_quemados: bool,
    /// Preset de entrega nativa con QC sobre el archivo:
    /// `master_y4m_wav` | `mp4_pcm` | `png_wav` | `mp4_distribucion` (ver
    /// `douno_export::entrega_preset`). `None` = salida Y4M+WAV
    /// histórica sin preset.
    #[serde(default)]
    pub preset: Option<String>,
    /// Entrega completa en un solo gesto: todos los formatos del
    /// perfil (máster, MP4 máster, MP4 de distribución, imágenes, sonido solo y
    /// subtítulos) con control de calidad por formato y
    /// abstenciones declaradas antes de crear archivos
    /// (`douno_export::entregar_todo`). Ausente/`false` en
    /// registros históricos = serialización intacta.
    #[serde(default, skip_serializing_if = "es_falso")]
    pub entrega_unificada: bool,
}

/// Presets de entrega nativa que el journal acepta; el puente los
/// resuelve con `douno_export::PresetNativo::desde_nombre`.
pub const PRESETS_ENTREGA_NATIVA: [&str; 12] = [
    "master_y4m_wav",
    "mp4_pcm",
    "png_wav",
    "mp4_distribucion",
    "mov_distribucion",
    "mkv_distribucion",
    "gif_animado",
    "mp4_hdr10",
    "webm_distribucion",
    "mp4_hevc",
    "mp4_hevc10",
    "mp4_hlg",
];

fn validar_entrega_nativa(e: &EntregaNativa) -> Result<()> {
    if e.fundido_cruzado_cuadros > 3600 || e.titulos.len() > 64 {
        return Err(err("Entrega nativa fuera de presupuesto (fundido/títulos)"));
    }
    for t in &e.titulos {
        if t.fin <= t.inicio
            || t.texto.trim().is_empty()
            || t.texto.chars().count() > 512
            || t.texto.chars().any(|c| c.is_control() && c != '\n')
        {
            return Err(err("Título de entrega nativa fuera de cotas"));
        }
    }
    if let Some(l) = &e.loudness {
        if !(-70.0..=0.0).contains(&l.objetivo_lufs)
            || !(-24.0..=0.0).contains(&l.techo_dbtp)
            || !(0.0..=12.0).contains(&l.deficit_maximo_lu)
        {
            return Err(err("Loudness de entrega nativa fuera de cotas"));
        }
    }
    if let Some(preset) = &e.preset
        && !PRESETS_ENTREGA_NATIVA.contains(&preset.as_str())
    {
        return Err(err(format!(
            "Preset de entrega nativa desconocido {preset:?}: usa {}",
            PRESETS_ENTREGA_NATIVA.join(", ")
        )));
    }
    if e.entrega_unificada && e.preset.is_some() {
        return Err(err(
            "Entrega completa y preset suelto a la vez: la entrega completa ya incluye todos los formatos del perfil; deja uno",
        ));
    }
    if e.fundido_cruzado_cuadros == 0
        && e.titulos.is_empty()
        && e.loudness.is_none()
        && !e.subtitulos_quemados
        && e.preset.is_none()
        && !e.entrega_unificada
    {
        return Err(err(
            "Entrega nativa vacía: pide fundido, títulos, loudness, subtítulos quemados, preset o entrega completa; no se journala un no-op",
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Registro {
    pub id: String,
    pub clase: String,
    /// Item de video dueño (clases de clip; en `transition`, el clip
    /// saliente). `None` en propuestas de secuencia.
    pub item: Option<String>,
    /// SHA-256 de la fuente del item al aprobar; si la fuente cambia, el
    /// registro deja de validar en vez de aplicarse a otro material.
    pub source_sha256: Option<String>,
    pub payload: Value,
    /// Por qué se aplica, con números. Nunca vacío: una primitiva sin
    /// motivo visible no entra al journal.
    pub motivos: Vec<String>,
    /// SHA-256 de (clase, item, fuente, payload, motivos). Es el digest
    /// que la persona aprueba; alterarlo o alterar cualquier campo sin
    /// recalcularlo rechaza la operación.
    pub digest: String,
    /// Bypass de la pila: apagado no compone en preview ni salida,
    /// pero conserva payload, motivos y procedencia. Ausente en
    /// registros históricos = activo (serialización intacta).
    #[serde(default = "activo", skip_serializing_if = "es_activo")]
    pub enabled: bool,
}

fn activo() -> bool {
    true
}
fn es_activo(b: &bool) -> bool {
    *b
}

impl Registro {
    pub fn digest_de(
        clase: &str,
        item: Option<&str>,
        source_sha256: Option<&str>,
        payload: &Value,
        motivos: &[String],
    ) -> Result<String> {
        key(&(clase, item, source_sha256, payload, motivos))
    }
    /// Constructor para la superficie de comandos: calcula el digest de
    /// aprobación a partir del contenido exacto.
    pub fn nuevo(
        id: String,
        clase: String,
        item: Option<String>,
        source_sha256: Option<String>,
        payload: Value,
        motivos: Vec<String>,
    ) -> Result<Self> {
        let digest = Self::digest_de(
            &clase,
            item.as_deref(),
            source_sha256.as_deref(),
            &payload,
            &motivos,
        )?;
        Ok(Self {
            id,
            clase,
            item,
            source_sha256,
            payload,
            motivos,
            digest,
            enabled: true,
        })
    }
    fn es_de_clip(&self) -> bool {
        CLASES_CLIP.contains(&self.clase.as_str())
    }
}

fn hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// ------------------------------------------------- pista de subtítulos
// Una sola pista por documento, en `settings` bajo clave versionada,
// como el resto de registros del journal. Tiempos en muestras a 48 kHz
// (la línea de tiempo de la secuencia): los cues de corrientes entran
// exactos, sin redondear a milisegundos; importar SRT/VTT/TTML multiplica
// ms×48 exacto y exportar exige cues alineados al milisegundo, con
// rechazo explícito del cue que no lo esté. El contenido es el modelo
// completo de `subtitles` (tramos con estilo, ajustes, cabecera/bloques
// VTT, idioma y metadata TTML), en forma canónica: sin tramos vacíos ni
// adyacentes de igual estilo, ids únicos, cues ordenados por inicio.

pub const SUBTITULOS_KEY: &str = "_edit_subtitulos_v1";
const MAX_CUES_PISTA: usize = 4096;
const MAX_PISTA_BYTES: usize = 768 * 1024;

fn es_falso(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TramoSubtitulo {
    pub texto: String,
    #[serde(default, skip_serializing_if = "es_falso")]
    pub negrita: bool,
    #[serde(default, skip_serializing_if = "es_falso")]
    pub cursiva: bool,
    #[serde(default, skip_serializing_if = "es_falso")]
    pub subrayado: bool,
    #[serde(default, skip_serializing_if = "es_falso")]
    pub tachado: bool,
    /// `#rrggbb` en minúsculas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Clases VTT/TTML separadas por puntos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clase: Option<String>,
    /// Voz VTT `<v Nombre>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voz: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AjustesCue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alineacion: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linea: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posicion: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tamano: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Alineación ASS/SRT `{\an1}`…`{\an9}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alineacion_srt: Option<u8>,
    /// Posición ASS/SRT `{\pos(x,y)}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posicion_srt: Option<(i32, i32)>,
    /// Coordenadas SRT tras los tiempos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coordenadas_srt: Option<String>,
    /// Alto de región TTML (`tts:extent`, segunda componente).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alto_ttml: Option<String>,
    /// `tts:displayAlign` de la región TTML.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alineacion_vertical_ttml: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CuePista {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Inicio en muestras a 48 kHz sobre la línea de tiempo.
    pub inicio: u64,
    pub fin: u64,
    #[serde(default, skip_serializing_if = "AjustesCue::es_vacio")]
    pub ajustes: AjustesCue,
    pub lineas: Vec<Vec<TramoSubtitulo>>,
}

impl AjustesCue {
    fn es_vacio(&self) -> bool {
        *self == AjustesCue::default()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PistaSubtitulos {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idioma: Option<String>,
    /// Líneas de cabecera VTT tras `WEBVTT`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cabecera: Vec<String>,
    /// Bloques VTT `NOTE`/`STYLE`/`REGION` crudos.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bloques: Vec<String>,
    /// `<metadata>` TTML serializado canónicamente.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata_ttml: Option<String>,
    pub cues: Vec<CuePista>,
}

/// La pista tal como vive en el documento: contenido + registro que la
/// aprobó (origen) y su digest. Sin registro que la respalde, no valida.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PistaGuardada {
    pub pista: PistaSubtitulos,
    pub origen: String,
    pub digest: String,
}

fn texto_acotado(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.chars().count() <= max
        && !s.chars().any(|c| c.is_control() && c != '\t')
}

/// Validación estructural de la pista (sin la cota de la secuencia, que
/// depende del documento). Forma canónica obligatoria: es lo que hace
/// exacta la ida y vuelta con SRT/VTT/TTML.
pub fn validar_pista(p: &PistaSubtitulos) -> Result<()> {
    if p.version != 1 {
        return Err(err(format!(
            "Versión de pista de subtítulos no soportada: {}",
            p.version
        )));
    }
    if p.cues.is_empty() || p.cues.len() > MAX_CUES_PISTA {
        return Err(err("Pista de subtítulos: 1..=4096 cues (sin cues, no hay pista)"));
    }
    if serde_json::to_vec(p)?.len() > MAX_PISTA_BYTES {
        return Err(err("Pista de subtítulos fuera del presupuesto del journal"));
    }
    if let Some(idioma) = &p.idioma {
        if idioma.is_empty()
            || idioma.chars().count() > 35
            || !idioma.chars().all(|c| c.is_alphabetic() || c == '-')
        {
            return Err(err("Idioma de la pista inválido"));
        }
    }
    if p.cabecera.len() > 64 || p.cabecera.iter().any(|l| l.chars().count() > 512 || l.chars().any(char::is_control)) {
        return Err(err("Cabecera VTT de la pista fuera de cotas"));
    }
    if p.bloques.len() > 64
        || p.bloques.iter().any(|b| {
            b.len() > 16_384 || b.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
        })
    {
        return Err(err("Bloques VTT de la pista fuera de cotas"));
    }
    if let Some(m) = &p.metadata_ttml {
        if m.len() > 65_536 || m.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
            return Err(err("Metadata TTML de la pista fuera de cotas"));
        }
    }
    let mut ids = std::collections::BTreeSet::new();
    let mut caracteres = 0usize;
    for (i, cue) in p.cues.iter().enumerate() {
        if cue.inicio >= cue.fin || cue.fin > 48_000 * 86_400 {
            return Err(err(format!("Cue {i} de la pista con tiempos inválidos")));
        }
        if i > 0 && cue.inicio < p.cues[i - 1].inicio {
            return Err(err("Cues de la pista no ordenados por inicio"));
        }
        if let Some(id) = &cue.id {
            if !texto_acotado(id, 128) || id.contains('\t') || !ids.insert(id.as_str()) {
                return Err(err(format!("Identificador de cue inválido o duplicado: {id}")));
            }
        }
        let a = &cue.ajustes;
        for valor in [
            &a.alineacion,
            &a.linea,
            &a.posicion,
            &a.tamano,
            &a.vertical,
            &a.region,
            &a.alto_ttml,
            &a.alineacion_vertical_ttml,
        ]
        .into_iter()
        .flatten()
        {
            if !texto_acotado(valor, 128) || valor.chars().any(char::is_whitespace) {
                return Err(err(format!("Ajuste de cue {i} inválido: {valor}")));
            }
        }
        if a.alineacion_srt.is_some_and(|n| !(1..=9).contains(&n))
            || a.posicion_srt
                .is_some_and(|(x, y)| x.abs() > 100_000 || y.abs() > 100_000)
            || a.coordenadas_srt
                .as_ref()
                .is_some_and(|c| !texto_acotado(c, 128) || c.contains('\t'))
        {
            return Err(err(format!("Ajustes SRT del cue {i} fuera de cotas")));
        }
        if cue.lineas.is_empty() || cue.lineas.len() > 16 {
            return Err(err(format!("Cue {i} de la pista: 1..=16 líneas")));
        }
        let mut del_cue = 0usize;
        for linea in &cue.lineas {
            if linea.is_empty() {
                return Err(err(format!("Cue {i} de la pista con línea sin tramos")));
            }
            let plano: String = linea.iter().map(|t| t.texto.as_str()).collect();
            if plano.trim().is_empty() {
                return Err(err(format!("Cue {i} de la pista con línea vacía")));
            }
            for (j, tramo) in linea.iter().enumerate() {
                if tramo.texto.is_empty()
                    || tramo.texto.chars().any(|c| c.is_control() && c != '\t')
                {
                    return Err(err(format!("Tramo vacío o con controles en el cue {i}")));
                }
                if j > 0 {
                    let prev = &linea[j - 1];
                    if prev.negrita == tramo.negrita
                        && prev.cursiva == tramo.cursiva
                        && prev.subrayado == tramo.subrayado
                        && prev.tachado == tramo.tachado
                        && prev.color == tramo.color
                        && prev.clase == tramo.clase
                        && prev.voz == tramo.voz
                    {
                        return Err(err(format!(
                            "Cue {i} no canónico: tramos adyacentes de igual estilo se fusionan"
                        )));
                    }
                }
                if let Some(color) = &tramo.color {
                    let hex = color.strip_prefix('#').unwrap_or("");
                    if hex.len() != 6
                        || !hex.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    {
                        return Err(err(format!("Color de tramo inválido: {color}")));
                    }
                }
                if let Some(clase) = &tramo.clase {
                    if !texto_acotado(clase, 128)
                        || clase.split('.').any(|parte| {
                            parte.is_empty()
                                || !parte
                                    .chars()
                                    .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
                        })
                    {
                        return Err(err(format!("Clase de tramo inválida: {clase}")));
                    }
                }
                if let Some(voz) = &tramo.voz {
                    if !texto_acotado(voz, 128) || voz.trim() != voz {
                        return Err(err(format!("Voz de tramo inválida: {voz}")));
                    }
                }
                del_cue += tramo.texto.chars().count();
            }
        }
        if del_cue > 4096 {
            return Err(err(format!("Cue {i} de la pista demasiado largo")));
        }
        caracteres += del_cue;
    }
    if caracteres > 262_144 {
        return Err(err("Pista de subtítulos fuera del presupuesto de texto"));
    }
    Ok(())
}

fn pista_en_secuencia(d: &migration::Document, p: &PistaSubtitulos) -> Result<()> {
    if let Some(cue) = p.cues.iter().find(|c| c.fin as i64 > d.sequence.samples) {
        return Err(err(format!(
            "Cue de la pista [{}, {}) fuera de la secuencia ({} muestras): no se recorta en silencio; quita o reaprueba la pista en su propia transacción",
            cue.inicio, cue.fin, d.sequence.samples
        )));
    }
    Ok(())
}

/// Lee la pista del documento. `None` en proyectos previos sin pista.
pub fn pista_subtitulos(d: &migration::Document) -> Result<Option<PistaGuardada>> {
    let Some(v) = d.settings.get(SUBTITULOS_KEY) else {
        return Ok(None);
    };
    let guardada: PistaGuardada = serde_json::from_value(v.clone())?;
    validar_pista(&guardada.pista)?;
    if guardada.origen.is_empty() || !hex64(&guardada.digest) {
        return Err(err("Pista de subtítulos sin origen/digest de aprobación"));
    }
    Ok(Some(guardada))
}

fn write_pista(d: &mut migration::Document, guardada: &PistaGuardada) -> Result<()> {
    validar_pista(&guardada.pista)?;
    pista_en_secuencia(d, &guardada.pista)?;
    d.settings
        .as_object_mut()
        .ok_or("Invalid document settings")?
        .insert(SUBTITULOS_KEY.into(), serde_json::to_value(guardada)?);
    Ok(())
}

fn clear_pista(d: &mut migration::Document) -> Result<()> {
    d.settings
        .as_object_mut()
        .ok_or("Invalid document settings")?
        .remove(SUBTITULOS_KEY);
    Ok(())
}

/// Pista derivada de los cues aprobados de un plan de corrientes: líneas
/// tal cual, sin reescribir texto ni redondear tiempos.
fn pista_de_corrientes(
    cues: &[douno_corrientes::subtitulos::CuePropuesto],
) -> PistaSubtitulos {
    PistaSubtitulos {
        version: 1,
        idioma: None,
        cabecera: vec![],
        bloques: vec![],
        metadata_ttml: None,
        cues: cues
            .iter()
            .map(|cue| CuePista {
                id: None,
                inicio: cue.inicio,
                fin: cue.fin,
                ajustes: AjustesCue::default(),
                lineas: cue
                    .lineas
                    .iter()
                    .map(|linea| {
                        vec![TramoSubtitulo {
                            texto: linea.clone(),
                            ..Default::default()
                        }]
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// Atadura pista↔aprobación, en cada transacción y replay: la pista
/// guardada debe ser exactamente la del registro `subtitle_track` que la
/// importó o la derivada de los cues del plan de corrientes aplicado que
/// la escribió, con el mismo digest. Y un registro `subtitle_track` sin
/// su pista (o con otra) es desincronización, no un estado válido.
fn validar_pista_guardada(d: &migration::Document) -> Result<()> {
    let registros = read(d)?;
    let guardada = pista_subtitulos(d)?;
    for r in registros.iter().filter(|r| r.clase == "subtitle_track") {
        let ok = guardada.as_ref().is_some_and(|g| {
            g.origen == r.id
                && g.digest == r.digest
                && serde_json::to_value(&g.pista).ok().as_ref() == Some(&r.payload)
        });
        if !ok {
            return Err(err(
                "Registro de pista de subtítulos desincronizado de la pista del documento",
            ));
        }
    }
    let Some(guardada) = guardada else {
        return Ok(());
    };
    pista_en_secuencia(d, &guardada.pista)?;
    let Some(registro) = registros.iter().find(|r| r.id == guardada.origen) else {
        return Err(err(
            "Pista de subtítulos sin registro de aprobación que la respalde",
        ));
    };
    if registro.digest != guardada.digest {
        return Err(err("Digest de la pista de subtítulos alterado"));
    }
    match registro.clase.as_str() {
        "subtitle_track" => Ok(()), // igualdad ya comprobada arriba
        "corrientes" => {
            let aplicado = planes(d)?
                .iter()
                .any(|p| p.registro_id == registro.id && p.digest == registro.digest);
            let propuesta: douno_corrientes::flujo::PropuestaCompleta =
                serde_json::from_value(registro.payload.clone())?;
            if !aplicado || pista_de_corrientes(&propuesta.subtitulos.datos) != guardada.pista {
                return Err(err(
                    "La pista no es la derivada de los cues del plan aplicado que cita",
                ));
            }
            Ok(())
        }
        otra => Err(err(format!(
            "La pista cita un registro de clase {otra}, que no aprueba subtítulos"
        ))),
    }
}

// Conversión con el modelo de `subtitles` (milisegundos) para importar
// y exportar. Importar es exacto (ms×48); exportar exige alineación al
// milisegundo y verifica la ida y vuelta completa antes de entregar el
// texto: si reimportar no devuelve la misma pista, el formato no puede
// representarla sin pérdida y se rechaza nombrando la diferencia.

fn pista_de_documento(doc: &crate::subtitles::Document) -> Result<PistaSubtitulos> {
    let mut cues = Vec::new();
    for cue in &doc.cues {
        if cue.start_ms < 0 || cue.end_ms <= cue.start_ms {
            return Err(err("Cue importado con tiempos inválidos"));
        }
        let mut lineas = Vec::new();
        for linea in &cue.lines {
            // Forma canónica: fuera tramos vacíos, fusionados los
            // adyacentes de igual estilo (la que devuelve el parser).
            let mut tramos: Vec<TramoSubtitulo> = Vec::new();
            for span in linea {
                if span.text.is_empty() {
                    continue;
                }
                let tramo = TramoSubtitulo {
                    texto: span.text.clone(),
                    negrita: span.bold,
                    cursiva: span.italic,
                    subrayado: span.underline,
                    tachado: span.strike,
                    color: span.color.clone(),
                    clase: span.class.clone(),
                    voz: span.voice.clone(),
                };
                match tramos.last_mut() {
                    Some(prev)
                        if prev.negrita == tramo.negrita
                            && prev.cursiva == tramo.cursiva
                            && prev.subrayado == tramo.subrayado
                            && prev.tachado == tramo.tachado
                            && prev.color == tramo.color
                            && prev.clase == tramo.clase
                            && prev.voz == tramo.voz =>
                    {
                        prev.texto.push_str(&tramo.texto);
                    }
                    _ => tramos.push(tramo),
                }
            }
            if tramos.is_empty() {
                return Err(err("Cue importado con línea sin texto visible"));
            }
            lineas.push(tramos);
        }
        let s = &cue.settings;
        cues.push(CuePista {
            id: cue.id.clone(),
            inicio: (cue.start_ms as u64) * 48,
            fin: (cue.end_ms as u64) * 48,
            ajustes: AjustesCue {
                alineacion: s.align.clone(),
                linea: s.line.clone(),
                posicion: s.position.clone(),
                tamano: s.size.clone(),
                vertical: s.vertical.clone(),
                region: s.region.clone(),
                alineacion_srt: s.srt_align,
                posicion_srt: s.srt_pos,
                coordenadas_srt: s.srt_coords.clone(),
                alto_ttml: s.ttml_height.clone(),
                alineacion_vertical_ttml: s.ttml_display_align.clone(),
            },
            lineas,
        });
    }
    let pista = PistaSubtitulos {
        version: 1,
        idioma: doc.lang.clone(),
        cabecera: doc.header.clone(),
        bloques: doc.blocks.clone(),
        metadata_ttml: doc.ttml_metadata.clone(),
        cues,
    };
    validar_pista(&pista)?;
    Ok(pista)
}

fn documento_de_pista(p: &PistaSubtitulos) -> Result<crate::subtitles::Document> {
    let mut cues = Vec::new();
    for (i, cue) in p.cues.iter().enumerate() {
        if cue.inicio % 48 != 0 || cue.fin % 48 != 0 {
            return Err(err(format!(
                "Cue {i} [{}, {}) no alineado al milisegundo: SRT/VTT/TTML lo redondearía; rechazo sin pérdida silenciosa",
                cue.inicio, cue.fin
            )));
        }
        let a = &cue.ajustes;
        cues.push(crate::subtitles::SubCue {
            id: cue.id.clone(),
            start_ms: (cue.inicio / 48) as i64,
            end_ms: (cue.fin / 48) as i64,
            settings: crate::subtitles::Settings {
                align: a.alineacion.clone(),
                line: a.linea.clone(),
                position: a.posicion.clone(),
                size: a.tamano.clone(),
                vertical: a.vertical.clone(),
                region: a.region.clone(),
                srt_align: a.alineacion_srt,
                srt_pos: a.posicion_srt,
                srt_coords: a.coordenadas_srt.clone(),
                ttml_height: a.alto_ttml.clone(),
                ttml_display_align: a.alineacion_vertical_ttml.clone(),
            },
            lines: cue
                .lineas
                .iter()
                .map(|linea| {
                    linea
                        .iter()
                        .map(|t| crate::subtitles::Span {
                            text: t.texto.clone(),
                            bold: t.negrita,
                            italic: t.cursiva,
                            underline: t.subrayado,
                            strike: t.tachado,
                            color: t.color.clone(),
                            class: t.clase.clone(),
                            voice: t.voz.clone(),
                        })
                        .collect()
                })
                .collect(),
        });
    }
    Ok(crate::subtitles::Document {
        header: p.cabecera.clone(),
        blocks: p.bloques.clone(),
        cues,
        lang: p.idioma.clone(),
        ttml_metadata: p.metadata_ttml.clone(),
    })
}

/// Importa SRT/VTT/TTML a pista (formato explícito o detectado por
/// firma). Lo no soportado lo rechaza el parser con línea; nada se
/// descarta en silencio al entrar.
pub fn importar_a_pista(raw: &str, formato: Option<&str>) -> Result<PistaSubtitulos> {
    let doc = match formato {
        Some("srt") => crate::subtitles::parse_srt(raw)?,
        Some("vtt") => crate::subtitles::parse_vtt(raw)?,
        Some("ttml") => crate::subtitles::parse_ttml(raw)?,
        Some(otro) => return Err(err(format!("Formato de subtítulos desconocido: {otro}"))),
        None => crate::subtitles::parse_auto(raw)?,
    };
    pista_de_documento(&doc)
}

fn diferencia_pista(a: &PistaSubtitulos, b: &PistaSubtitulos) -> String {
    let mut partes = Vec::new();
    if a.idioma != b.idioma {
        partes.push("idioma".into());
    }
    if a.cabecera != b.cabecera {
        partes.push("cabecera VTT".into());
    }
    if a.bloques != b.bloques {
        partes.push("bloques NOTE/STYLE/REGION".into());
    }
    if a.metadata_ttml != b.metadata_ttml {
        partes.push("metadata TTML".into());
    }
    if a.cues.len() != b.cues.len() {
        partes.push(format!("número de cues {}→{}", a.cues.len(), b.cues.len()));
    } else if let Some(i) = a.cues.iter().zip(&b.cues).position(|(x, y)| x != y) {
        partes.push(format!("cue {i} (id/ajustes/estilo/texto)"));
    }
    if partes.is_empty() {
        "forma no canónica".into()
    } else {
        partes.join(", ")
    }
}

/// Exporta la pista a SRT/VTT/TTML con ida y vuelta verificada: el
/// texto solo se entrega si reimportarlo devuelve la pista exacta.
pub fn exportar_pista(p: &PistaSubtitulos, formato: &str) -> Result<String> {
    validar_pista(p)?;
    let doc = documento_de_pista(p)?;
    let texto = match formato {
        "srt" => crate::subtitles::write_srt(&doc),
        "vtt" => crate::subtitles::write_vtt(&doc),
        "ttml" => crate::subtitles::write_ttml(&doc)?,
        otro => return Err(err(format!("Formato de subtítulos desconocido: {otro}"))),
    };
    let vuelta = importar_a_pista(&texto, Some(formato)).map_err(|e| {
        err(format!(
            "Exportar la pista a {formato} no reimporta ({e}): rechazo sin pérdida silenciosa"
        ))
    })?;
    if vuelta != *p {
        return Err(err(format!(
            "Exportar la pista a {formato} perdería: {}; rechazo sin pérdida silenciosa (exporta en el formato que lo represente)",
            diferencia_pista(p, &vuelta)
        )));
    }
    Ok(texto)
}

fn marca_srt(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02},{:03}",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1_000 % 60,
        ms % 1_000
    )
}

/// SRT temporal para muxear la pista del documento como `mov_text` en
/// la entrega con preset. Primero intenta la exportación exacta con
/// ida y vuelta verificada; si la pista no se representa exacta en SRT
/// (cues no alineados al milisegundo, idioma/cabecera/bloques que SRT
/// no lleva…), genera texto plano con tiempos redondeados al
/// milisegundo —la precisión del contenedor— y declara la pérdida y el
/// error máximo en muestras a 48 kHz en vez de esconderlos. Estilo,
/// voz y ajustes de cue nunca viajan a `mov_text`: también declarado.
/// Devuelve (texto SRT, pérdidas declaradas, error máximo en muestras).
pub fn srt_de_pista_para_entrega(
    p: &PistaSubtitulos,
) -> Result<(String, Vec<String>, u64)> {
    validar_pista(p)?;
    if p.cues.is_empty() {
        return Err(err("pista de subtítulos vacía: nada que muxear"));
    }
    let mut perdidas: Vec<String> = Vec::new();
    let hay_estilo = p.cues.iter().any(|cue| {
        cue.id.is_some()
            || cue.ajustes != AjustesCue::default()
            || cue.lineas.iter().flatten().any(|t| {
                t.negrita
                    || t.cursiva
                    || t.subrayado
                    || t.tachado
                    || t.color.is_some()
                    || t.clase.is_some()
                    || t.voz.is_some()
            })
    });
    if hay_estilo {
        perdidas.push(
            "estilo/voz/ajustes de cue no viajan a mov_text: la entrega lleva texto y tiempos"
                .into(),
        );
    }
    if p.idioma.is_some()
        || !p.cabecera.is_empty()
        || !p.bloques.is_empty()
        || p.metadata_ttml.is_some()
    {
        perdidas.push(
            "idioma/cabecera/bloques/metadata de la pista no viajan a mov_text".into(),
        );
    }
    match exportar_pista(p, "srt") {
        Ok(texto) => Ok((texto, perdidas, 0)),
        Err(e) => {
            perdidas.push(format!(
                "la pista no se representa exacta en SRT ({e}); se muxea texto plano con tiempos redondeados al milisegundo"
            ));
            let mut texto = String::new();
            let mut error_max: u64 = 0;
            for (i, cue) in p.cues.iter().enumerate() {
                let inicio_ms = (cue.inicio + 24) / 48;
                let mut fin_ms = (cue.fin + 24) / 48;
                error_max = error_max
                    .max((inicio_ms * 48).abs_diff(cue.inicio))
                    .max((fin_ms * 48).abs_diff(cue.fin));
                if fin_ms <= inicio_ms {
                    fin_ms = inicio_ms + 1;
                    perdidas.push(format!(
                        "cue {i} más corto que 1 ms al redondear: fin extendido a 1 ms en el contenedor"
                    ));
                }
                texto.push_str(&format!(
                    "{}\n{} --> {}\n",
                    i + 1,
                    marca_srt(inicio_ms),
                    marca_srt(fin_ms)
                ));
                for linea in &cue.lineas {
                    for tramo in linea {
                        // Texto literal: sin esto, un «<b>» del cue se
                        // leería como etiqueta al muxear.
                        for c in tramo.texto.chars() {
                            match c {
                                '&' => texto.push_str("&amp;"),
                                '<' => texto.push_str("&lt;"),
                                '>' => texto.push_str("&gt;"),
                                _ => texto.push(c),
                            }
                        }
                    }
                    texto.push('\n');
                }
                texto.push('\n');
            }
            Ok((texto, perdidas, error_max))
        }
    }
}

fn validar_payload(r: &Registro, frames: Option<u64>) -> Result<()> {
    match r.clase.as_str() {
        "grafo_creativo" => {
            // Dos payloads conviven en la clase: el Documento de
            // Conexiones (id fijo) y la PiezaGrafo de grafo_web3d.
            if r.id == "grafo-creativo-v1" {
                crate::conexiones::leer(r)?;
            } else {
                crate::grafo_web3d::validar_payload(&r.payload)?;
            }
        }
        "keying" => {
            let k: douno_linear_render::keying::Keyer =
                serde_json::from_value(r.payload.clone())?;
            if !k.valid() {
                return Err(err("Keying fuera de cotas"));
            }
        }
        "feather_mask" => {
            let m: douno_linear_render::mask_fx::FeatherMask =
                serde_json::from_value(r.payload.clone())?;
            if !m.valid() {
                return Err(err("Máscara feather fuera de cotas"));
            }
            if let Some(n) = frames {
                if m.shape.keys.iter().any(|k| k.frame >= n) {
                    return Err(err("Keyframe de máscara fuera del clip"));
                }
            }
        }
        "tracked_mask" => {
            let m: douno_linear_render::tracked_mask::TrackedMask =
                serde_json::from_value(r.payload.clone())?;
            if !m.valid() {
                return Err(err(
                    "Máscara trackeada fuera de cotas, sin evidencia o con posición inventada",
                ));
            }
            if let Some(n) = frames {
                if m.steps.len() as u64 != n {
                    return Err(err(
                        "Máscara trackeada exige un paso por frame del clip",
                    ));
                }
            }
        }
        "title_keyframes" => {
            let k: douno_linear_render::title_keyframes::TitleKeyframes =
                serde_json::from_value(r.payload.clone())?;
            if !k.valid(frames) {
                return Err(err(
                    "Keyframes de título fuera de cotas o fuera de la duración del item",
                ));
            }
        }
        "tracking" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Tracking {
                seed_ppm: [u32; 4],
                search_px: u32,
                patch_radius: u32,
                evidence_sha256: String,
            }
            let t: Tracking = serde_json::from_value(r.payload.clone())?;
            if t.seed_ppm.iter().any(|v| *v > 1_000_000)
                || t.seed_ppm[2] == 0
                || t.seed_ppm[3] == 0
                || !(1..=256).contains(&t.search_px)
                || !(2..=64).contains(&t.patch_radius)
                || !hex64(&t.evidence_sha256)
            {
                return Err(err("Tracking fuera de cotas o sin evidencia"));
            }
        }
        "stabilization" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Estab {
                params: douno_linear_render::stabilize::StabilizeParams,
                offsets: Vec<[i32; 2]>,
                zoom_ppm: u32,
                jitter_before_milli: u32,
                jitter_after_milli: u32,
            }
            let e: Estab = serde_json::from_value(r.payload.clone())?;
            let stab = douno_linear_render::layer_fx::Stabilizer {
                start_sample: 0,
                offsets: e.offsets.clone(),
                zoom_ppm: e.zoom_ppm,
            };
            if !e.params.valid() || !stab.valid() {
                return Err(err("Estabilización fuera de cotas"));
            }
            if let Some(n) = frames {
                if e.offsets.len() as u64 != n {
                    return Err(err(
                        "Estabilización exige un offset por frame del clip",
                    ));
                }
            }
        }
        "freeze_reverse" => {
            let ramp: douno_linear_render::retime::Ramp =
                serde_json::from_value(r.payload.clone())?;
            ramp.validate()?;
            if let Some(n) = frames {
                if ramp.keys.iter().any(|k| k.frame >= n) {
                    return Err(err("Keyframe de velocidad fuera del clip"));
                }
            }
        }
        "audio_cleanup" => {
            let c: audio_cleanup::Cleanup = serde_json::from_value(r.payload.clone())?;
            validar_cleanup(&c)?;
        }
        "transition" => {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Transicion {
                a: String,
                b: String,
                spec: douno_linear_render::dissolve::Spec,
            }
            let t: Transicion = serde_json::from_value(r.payload.clone())?;
            if t.a.is_empty() || t.b.is_empty() || t.a == t.b || !t.spec.valid() {
                return Err(err("Transición inválida"));
            }
            if t.spec.kind == douno_linear_render::dissolve::Kind::Morphing {
                return Err(err(
                    "El morphing entra por su clase con la malla aprobada, no como transición sin correspondencia",
                ));
            }
            if r.item.as_deref() != Some(t.a.as_str()) {
                return Err(err("La transición se ata a su clip saliente"));
            }
        }
        "morphing" => {
            let p: crate::morph_formas::PiezaMorphing =
                serde_json::from_value(r.payload.clone())?;
            crate::morph_formas::validar_morphing(&p)?;
            if r.item.as_deref() != Some(p.a.as_str()) {
                return Err(err("El morphing se ata a su clip saliente"));
            }
        }
        "style_reference" => {
            let p: douno_style_reference::Proposal =
                serde_json::from_value(r.payload.clone())?;
            // EXP-P2 dentro de la propuesta: su digest interno debe ser el
            // de su contenido exacto, y el perfil citado, un SHA-256.
            if !hex64(&p.profile_digest) || p.segments.is_empty() || p.segments.len() > 512 {
                return Err(err("Propuesta de estilo sin segmentos o sin perfil"));
            }
            let digest=p.digest.clone();
            p.approve(&digest)
                .map_err(|e| err(format!("Digest de propuesta alterado: {e}")))?;
        }
        "corrientes" => {
            let p: douno_corrientes::flujo::PropuestaCompleta =
                serde_json::from_value(r.payload.clone())?;
            douno_corrientes::validar_composicion(douno_corrientes::flujo::CADENA)
                .map_err(|e| err(format!("Composición de corrientes inválida: {e}")))?;
            if p.excepciones.len() > 512
                || !p.dpm.dpm.is_finite()
                || p.geodesica.datos.cortes.len() > 4096
            {
                return Err(err("Propuesta de corrientes fuera de presupuesto"));
            }
        }
        "subtitle_track" => {
            let p: PistaSubtitulos = serde_json::from_value(r.payload.clone())?;
            validar_pista(&p)?;
        }
        "solid" | "humo_titulo" | "motion_template" | "expression" | "scene3d" | "cuentagotas" | "estilo_animado" | "color_profesional" | "plantilla_escena" | "motion_mapa" | "motion_anuncio" | "composicion_html" | "video_3d" | "forma_rapida" | "splats" | "plugin_wasm" | "imagen_web" => {
            crate::panel::validar_payload(&r.clase, &r.payload)?;
        }
        "motor" => {
            crate::panel_motor::validar_payload(&r.payload)?;
        }
        "raw_frontera" => {
            crate::raw_editor::validar_payload(&r.payload)?;
        }
        "entrega_nativa" => {
            let e: EntregaNativa = serde_json::from_value(r.payload.clone())?;
            validar_entrega_nativa(&e)?;
        }
        _ => return Err(err(format!("Clase de primitiva desconocida: {}", r.clase))),
    }
    Ok(())
}

fn validar_cleanup(c: &audio_cleanup::Cleanup) -> Result<()> {
    if c.noise_reduction_db.is_some_and(|db| !(0.0..=24.).contains(&db))
        || c.target_lufs.is_some_and(|t| !(-70.0..=0.).contains(&t))
        || !(-24.0..=0.).contains(&c.ceiling_dbtp)
    {
        return Err(err("Limpieza de audio fuera de cotas"));
    }
    if let Some(d) = &c.declick {
        if !(3.0..=40.).contains(&d.threshold_sigma)
            || !(0.0001..=1.).contains(&d.min_residual)
            || !(1..=4800).contains(&d.max_run)
        {
            return Err(err("De-click fuera de cotas"));
        }
    }
    if let Some(d) = &c.dehum {
        if !(d.mains_hz == 50. || d.mains_hz == 60.)
            || !(1..=8).contains(&d.harmonics)
            || !(4.0..=60.).contains(&d.q)
        {
            return Err(err("De-hum fuera de cotas"));
        }
    }
    if let Some(d) = &c.deesser {
        if !(3000.0..=12000.).contains(&d.freq_hz)
            || !(-60.0..=0.).contains(&d.threshold_db)
            || !(1.0..=20.).contains(&d.ratio)
            || !(0.0..=24.).contains(&d.max_reduction_db)
            || !(0.1..=50.).contains(&d.attack_ms)
            || !(5.0..=1000.).contains(&d.release_ms)
        {
            return Err(err("De-esser fuera de cotas"));
        }
    }
    c.dsp.validate()
}

/// Validación completa de un registro contra el documento: identidad,
/// motivos, digest de aprobación, payload tipado y atadura al item/fuente.
/// `exigir_desbloqueado` solo al aplicar la operación, no en cada replay:
/// bloquear un clip con primitivas es legítimo.
pub fn validar(d: &migration::Document, r: &Registro, exigir_desbloqueado: bool) -> Result<()> {
    if r.id.is_empty()
        || r.id.len() > 128
        || !r.id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_:".contains(&b))
    {
        return Err(err("Identidad de primitiva inválida"));
    }
    if !CLASES_CLIP.contains(&r.clase.as_str())
        && !CLASES_GRAFICO.contains(&r.clase.as_str())
        && !CLASES_SECUENCIA.contains(&r.clase.as_str())
    {
        return Err(err(format!("Clase de primitiva desconocida: {}", r.clase)));
    }
    if r.motivos.is_empty()
        || r.motivos.len() > MAX_MOTIVOS
        || r.motivos.iter().any(|m| {
            m.trim().is_empty()
                || m.chars().count() > MAX_MOTIVO_CHARS
                || m.chars().any(char::is_control)
        })
    {
        return Err(err("Toda primitiva exige motivos visibles y acotados"));
    }
    let esperado = Registro::digest_de(
        &r.clase,
        r.item.as_deref(),
        r.source_sha256.as_deref(),
        &r.payload,
        &r.motivos,
    )?;
    if r.digest != esperado {
        return Err(err(
            "Digest de aprobación alterado: revisa la propuesta y aprueba su digest exacto",
        ));
    }
    let mut frames = None;
    if r.es_de_clip() || r.clase == "transition" || r.clase == "morphing" {
        let id = r.item.as_deref().ok_or("Primitiva de clip sin item")?;
        let item = d
            .sequence
            .tracks
            .iter()
            .filter(|t| t.role == Role::Video)
            .flat_map(|t| &t.items)
            .find(|i| i.id == id)
            .ok_or_else(|| err(format!("Item desconocido para primitiva: {id}")))?;
        if exigir_desbloqueado && item.locked {
            return Err(err("Item bloqueado: desbloquea en su propia transacción"));
        }
        let Source::Media(sha) = &item.source else {
            return Err(err("La primitiva exige una fuente de medio real"));
        };
        if r.source_sha256.as_deref() != Some(sha.as_str()) {
            return Err(err("La fuente del item no coincide con la aprobada"));
        }
        frames = Some(
            (item.timeline.end_exclusive.ticks - item.timeline.start.ticks)
                .try_into()
                .map_err(|_| err("Duración de item inválida"))?,
        );
    } else if r.clase == "title_keyframes" {
        let id = r.item.as_deref().ok_or("Keyframes de título sin item gráfico")?;
        if r.source_sha256.is_some() {
            return Err(err("Keyframes de título sin fuente de medio"));
        }
        let item = d
            .sequence
            .tracks
            .iter()
            .filter(|t| t.role == Role::Graphics)
            .flat_map(|t| &t.items)
            .find(|i| i.id == id)
            .ok_or_else(|| err(format!("Item gráfico desconocido: {id}")))?;
        if exigir_desbloqueado && item.locked {
            return Err(err("Item bloqueado: desbloquea en su propia transacción"));
        }
        frames = Some(
            (item.timeline.end_exclusive.ticks - item.timeline.start.ticks)
                .try_into()
                .map_err(|_| err("Duración de item inválida"))?,
        );
    } else if r.item.is_some() || r.source_sha256.is_some() {
        return Err(err("Propuesta de secuencia sin item ni fuente"));
    }
    validar_payload(r, frames)?;
    if r.clase == "subtitle_track" {
        let p: PistaSubtitulos = serde_json::from_value(r.payload.clone())?;
        pista_en_secuencia(d, &p)?;
    }
    Ok(())
}

pub fn read(d: &migration::Document) -> Result<Vec<Registro>> {
    let entries: Vec<Registro> = match d.settings.get(KEY) {
        Some(v) => serde_json::from_value(v.clone())?,
        None => vec![],
    };
    if entries.len() > MAX_REGISTROS {
        return Err(err("Presupuesto de primitivas: 64"));
    }
    let mut ids = std::collections::BTreeSet::new();
    for r in &entries {
        if !ids.insert(r.id.as_str()) {
            return Err(err("Primitiva duplicada"));
        }
    }
    Ok(entries)
}

fn write(d: &mut migration::Document, entries: Vec<Registro>) -> Result<()> {
    let s = d.settings.as_object_mut().ok_or("Invalid document settings")?;
    if entries.is_empty() {
        s.remove(KEY);
    } else {
        s.insert(KEY.into(), serde_json::to_value(entries)?);
    }
    Ok(())
}

/// Validación de todos los registros; corre en cada transacción (apply) y
/// por tanto en cada replay del journal, como las capas de color.
pub fn validate_all(d: &migration::Document) -> Result<()> {
    validate_mezcla_planes(d)?;
    validar_pista_guardada(d)?;
    // Enlaces pick-whip: validación cruzada contra el documento en
    // cada transacción (origen, ciclos, rango cuadro a cuadro).
    crate::panel::validar_enlaces(&read(d)?)?;
    for r in &read(d)? {
        validar(d, r, false)?;
        if r.clase == "cuentagotas" {
            let c: crate::cuentagotas::Correccion =
                serde_json::from_value(r.payload.clone())?;
            if c.destino != "color_elemento" {
                let esperada = c.capa(&r.id);
                let capas = crate::timeline_color::read(d)?;
                let capa = capas.iter().find(|a| a.id == r.id).ok_or_else(|| {
                    err("La capa del cuentagotas ya no está: quita también su registro o deshaz la transacción")
                })?;
                if capa.start != esperada.start
                    || capa.end != esperada.end
                    || capa.grade != esperada.grade
                {
                    return Err(err(
                        "La capa del cuentagotas cambió sin remuestrear: reaprueba la muestra o quita el registro",
                    ));
                }
            }
        }
        if r.clase == "transition" || r.clase == "morphing" {
            // El puente real debe seguir siendo el aprobado: cambiar la
            // transición por otra vía invalida el registro en vez de
            // dejar un motivo mintiendo sobre el montaje.
            #[derive(Deserialize)]
            struct Transicion {
                a: String,
                b: String,
                spec: douno_linear_render::dissolve::Spec,
                #[serde(default)]
                morph: Option<Box<douno_linear_render::morphing::Morph>>,
            }
            let t: Transicion = serde_json::from_value(r.payload.clone())?;
            let cuts = crate::transitions::cuts(d)?;
            let esperado = crate::transitions::Corte {
                b: t.b,
                spec: t.spec,
                morph: t.morph,
            };
            if cuts.get(&t.a) != Some(&esperado) {
                return Err(err(
                    "La transición aprobada ya no es el puente del montaje; quita o reaprueba el registro",
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn set(d: &mut migration::Document, r: &Registro) -> Result<()> {
    validar(d, r, true)?;
    // Una primitiva por (clase, item): reaplicar sustituye, no apila en
    // silencio dos keyings sobre el mismo clip.
    let mut entries = read(d)?;
    entries.retain(|e| {
        e.id != r.id
            && !(e.clase == r.clase
                && e.item == r.item
                && r.clase != "transition"
                && r.clase != "morphing"
                && !crate::panel::CLASES_PANEL.contains(&r.clase.as_str()))
    });
    if entries.len() >= MAX_REGISTROS {
        return Err(err("Presupuesto de primitivas: 64"));
    }
    if r.clase == "transition" || r.clase == "morphing" {
        #[derive(Deserialize)]
        struct Transicion {
            a: String,
            b: String,
            spec: douno_linear_render::dissolve::Spec,
            #[serde(default)]
            morph: Option<Box<douno_linear_render::morphing::Morph>>,
        }
        let t: Transicion = serde_json::from_value(r.payload.clone())?;
        crate::transitions::set_morph(d, &t.a, &t.b, Some(t.spec), t.morph)?;
    }
    if r.clase == "subtitle_track" {
        // La pista aprobada se escribe en la misma transacción, citada
        // por origen+digest; sustituye a la anterior si la había.
        let p: PistaSubtitulos = serde_json::from_value(r.payload.clone())?;
        write_pista(
            d,
            &PistaGuardada {
                pista: p,
                origen: r.id.clone(),
                digest: r.digest.clone(),
            },
        )?;
    }
    if r.clase == "cuentagotas" {
        let c: crate::cuentagotas::Correccion = serde_json::from_value(r.payload.clone())?;
        if c.destino != "color_elemento" {
            crate::timeline_color::set(d, &c.capa(&r.id))?;
        }
    }
    entries.push(r.clone());
    write(d, entries)
}

pub(crate) fn remove(d: &mut migration::Document, id: &str) -> Result<()> {
    if planes(d)?.iter().any(|p| p.registro_id == id) {
        return Err(err(
            "Este plan ya está aplicado al montaje: deshaz su transacción (undo) en vez de quitar solo el registro",
        ));
    }
    let mut entries = read(d)?;
    let Some(pos) = entries.iter().position(|e| e.id == id) else {
        return Err(err("Primitiva desconocida"));
    };
    let r = entries.remove(pos);
    if r.clase == "subtitle_track" {
        // Quitar el registro quita su pista en la misma transacción;
        // una pista de otro origen (plan aplicado) no se toca por aquí.
        match pista_subtitulos(d)? {
            Some(g) if g.origen == r.id => clear_pista(d)?,
            _ => {
                return Err(err(
                    "La pista actual no viene de este registro; deshaz su transacción (undo) o importa otra pista",
                ))
            }
        }
    }
    if r.clase == "transition" || r.clase == "morphing" {
        #[derive(Deserialize)]
        struct Transicion {
            a: String,
            b: String,
            spec: douno_linear_render::dissolve::Spec,
            #[serde(default)]
            morph: Option<Box<douno_linear_render::morphing::Morph>>,
        }
        let t: Transicion = serde_json::from_value(r.payload.clone())?;
        let _ = t.morph;
        crate::transitions::set(d, &t.a, &t.b, None)?;
    }
    if r.clase == "cuentagotas" {
        let c: crate::cuentagotas::Correccion = serde_json::from_value(r.payload.clone())?;
        if c.destino != "color_elemento" {
            crate::timeline_color::remove(d, &r.id)?;
        }
    }
    write(d, entries)
}


/// Reordenar en la pila: la posición es el orden de montaje dentro
/// de su etapa, así que mover es una edición real journalada.
pub(crate) fn reorder(d: &mut migration::Document, id: &str, position: usize) -> Result<()> {
    let mut entries = read(d)?;
    let i = entries
        .iter()
        .position(|e| e.id == id)
        .ok_or_else(|| err(format!("Efecto desconocido en la pila: {id}")))?;
    if position >= entries.len() {
        return Err(err("Pila: posición fuera de la pila"));
    }
    let r = entries.remove(i);
    entries.insert(position, r);
    write(d, entries)
}

/// Duplicar justo encima del original con id nuevo. Las clases
/// únicas y las atadas a un puente/pista no se duplican: se dice.
pub(crate) fn duplicate(d: &mut migration::Document, id: &str, new_id: &str) -> Result<()> {
    let mut entries = read(d)?;
    if entries.len() >= MAX_REGISTROS {
        return Err(err("Presupuesto de primitivas: 64"));
    }
    if entries.iter().any(|e| e.id == new_id) {
        return Err(err(format!("Pila: ya existe un efecto {new_id}")));
    }
    let i = entries
        .iter()
        .position(|e| e.id == id)
        .ok_or_else(|| err(format!("Efecto desconocido en la pila: {id}")))?;
    let original = entries[i].clone();
    if crate::pila::CLASES_UNICAS.contains(&original.clase.as_str())
        || original.clase == "transition"
        || original.clase == "morphing"
    {
        return Err(err(format!(
            "«{}» es único en su ámbito y no se duplica; reaplica la función para sustituirlo declarando el cambio",
            original.clase
        )));
    }
    if original.clase == "cuentagotas" {
        let c: crate::cuentagotas::Correccion =
            serde_json::from_value(original.payload.clone())?;
        if c.destino != "color_elemento" {
            crate::timeline_color::duplicate(d, id, new_id)?;
        }
    }
    let mut copia = original;
    copia.id = new_id.into();
    entries.insert(i + 1, copia);
    write(d, entries)
}

/// Bypass: apagar/encender sin borrar. Lo que no puede apagarse sin
/// mentir (pista, puente, selector) se abstiene nombrándolo.
pub(crate) fn set_enabled(d: &mut migration::Document, id: &str, enabled: bool) -> Result<()> {
    let mut entries = read(d)?;
    let r = entries
        .iter_mut()
        .find(|e| e.id == id)
        .ok_or_else(|| err(format!("Efecto desconocido en la pila: {id}")))?;
    if matches!(
        r.clase.as_str(),
        "subtitle_track" | "transition" | "morphing" | "motor" | "style_reference" | "corrientes" | "raw_frontera"
    ) {
        return Err(err(format!(
            "«{}» no se apaga con bypass porque su efecto ya vive en el montaje; quítalo o deshaz su transacción",
            r.clase
        )));
    }
    r.enabled = enabled;
    let clase = r.clase.clone();
    let payload = r.payload.clone();
    write(d, entries)?;
    if clase == "cuentagotas" {
        let c: crate::cuentagotas::Correccion = serde_json::from_value(payload)?;
        if c.destino != "color_elemento" {
            let mut capa = crate::timeline_color::read(d)?
                .into_iter()
                .find(|a| a.id == id)
                .ok_or("La capa del cuentagotas ya no está")?;
            capa.enabled = enabled;
            crate::timeline_color::set(d, &capa)?;
        }
    }
    Ok(())
}

/// Items afectados por un cambio de primitivas, para el recibo.
pub fn changed(a: &migration::Document, b: &migration::Document) -> Vec<String> {
    if a.settings.get(KEY) == b.settings.get(KEY)
        && a.settings.get(SUBTITULOS_KEY) == b.settings.get(SUBTITULOS_KEY)
    {
        return vec![];
    }
    let mut ids: Vec<String> = Vec::new();
    for d in [a, b] {
        if let Ok(entries) = read(d) {
            for r in entries {
                if let Some(item) = r.item {
                    if !ids.contains(&item) {
                        ids.push(item);
                    }
                }
            }
        }
    }
    if ids.is_empty() {
        // Propuesta de secuencia: afecta a todo el montaje de video.
        ids = b
            .sequence
            .tracks
            .iter()
            .filter(|t| t.role == Role::Video)
            .flat_map(|t| t.items.iter().map(|i| i.id.clone()))
            .collect();
    }
    ids
}

/// Motivos derivados de la pista: cues, rango y CPS máximo medidos.
fn motivos_pista(p: &PistaSubtitulos) -> Vec<String> {
    let cps_max = p
        .cues
        .iter()
        .map(|cue| {
            let caracteres: usize = cue
                .lineas
                .iter()
                .flatten()
                .map(|t| t.texto.chars().count())
                .sum();
            caracteres as f64 * 48_000.0 / (cue.fin - cue.inicio).max(1) as f64
        })
        .fold(0.0, f64::max);
    let (inicio, fin) = (
        p.cues.first().map_or(0, |c| c.inicio),
        p.cues.last().map_or(0, |c| c.fin),
    );
    let mut m = vec![format!(
        "pista de subtítulos: {} cues entre {:.2} s y {:.2} s, CPS máximo {cps_max:.1}",
        p.cues.len(),
        inicio as f64 / 48_000.0,
        fin as f64 / 48_000.0
    )];
    if let Some(idioma) = &p.idioma {
        m.push(format!("idioma declarado de la pista: {idioma}"));
    }
    m.push(
        "sustituye a la pista anterior en una sola transacción; undo restaura la exacta"
            .into(),
    );
    m
}

/// Motivos derivados del payload cuando la superficie de comandos construye
/// el registro: números de la propia primitiva, no texto libre inventado.
pub fn motivos_de(clase: &str, payload: &Value) -> Vec<String> {
    match clase {
        "audio_cleanup" => {
            let Ok(c) = serde_json::from_value::<audio_cleanup::Cleanup>(payload.clone())
            else {
                return vec![];
            };
            let mut m = vec![];
            if c.declick.is_some() {
                m.push("de-click: repara impulsos cortos por interpolación".into());
            }
            if let Some(d) = &c.dehum {
                if d.auto {
                    m.push(format!(
                        "de-hum: detección automática de red 50/60 Hz × {} armónicos (abstención sin notch si no hay hum claro)",
                        d.harmonics
                    ));
                } else {
                    m.push(format!(
                        "de-hum: notches en {} Hz × {} armónicos",
                        d.mains_hz, d.harmonics
                    ));
                }
            }
            if let Some(db) = c.noise_reduction_db {
                m.push(format!(
                    "reducción espectral de ruido {db} dB con perfil de ruido"
                ));
            }
            if c.deesser.is_some() {
                m.push("de-esser de banda dividida".into());
            }
            if c.dsp.active() {
                m.push("gate/EQ/compresor/limitador de diálogo".into());
            }
            if let Some(t) = c.target_lufs {
                m.push(format!(
                    "normalización a {t} LUFS con techo {} dBTP",
                    c.ceiling_dbtp
                ));
            }
            m
        }
        "style_reference" => {
            let Ok(p) =
                serde_json::from_value::<douno_style_reference::Proposal>(payload.clone())
            else {
                return vec![];
            };
            let mut m: Vec<String> = p.segments.iter().map(|s| s.reason.clone()).collect();
            m.push(p.color.reason.clone());
            m.push(p.audio.reason.clone());
            m.truncate(MAX_MOTIVOS);
            m
        }
        "corrientes" => {
            let Ok(p) = serde_json::from_value::<
                douno_corrientes::flujo::PropuestaCompleta,
            >(payload.clone()) else {
                return vec![];
            };
            let mut m: Vec<String> =
                p.resumen().lines().map(str::to_string).collect();
            for e in &p.excepciones {
                m.push(format!("excepción: {}", e.descripcion));
            }
            m.truncate(MAX_MOTIVOS);
            m
        }
        "subtitle_track" => {
            let Ok(p) = serde_json::from_value::<PistaSubtitulos>(payload.clone()) else {
                return vec![];
            };
            motivos_pista(&p)
        }
        "solid" | "humo_titulo" | "motion_template" | "expression" | "scene3d" | "cuentagotas" | "estilo_animado" | "color_profesional" | "plantilla_escena" | "motion_mapa" | "motion_anuncio" | "composicion_html" | "video_3d" | "splats" => crate::panel::motivos_de(clase, payload),
        "solid" | "humo_titulo" | "motion_template" | "expression" | "scene3d" | "cuentagotas" | "estilo_animado" | "color_profesional" | "plantilla_escena" | "motion_mapa" | "motion_anuncio" | "morphing" | "forma_rapida" | "splats" => crate::panel::motivos_de(clase, payload),
        "grafo_creativo" => serde_json::from_value::<crate::grafo_web3d::PiezaGrafo>(payload.clone())
            .map_or(vec![], |p| crate::grafo_web3d::motivos_de(&p)),
        "motor" => crate::panel_motor::motivos_de(payload),
        "raw_frontera" => crate::raw_editor::motivos_de(payload),
        "entrega_nativa" => {
            let Ok(e) = serde_json::from_value::<EntregaNativa>(payload.clone()) else {
                return vec![];
            };
            let mut m = Vec::new();
            if e.fundido_cruzado_cuadros > 0 {
                m.push(format!(
                    "fundido cruzado de {} cuadros en cada frontera de la salida nativa",
                    e.fundido_cruzado_cuadros
                ));
            }
            for t in &e.titulos {
                m.push(format!(
                    "título quemado [{}, {}) «{}»",
                    t.inicio,
                    t.fin,
                    t.texto.replace('\n', " / ")
                ));
            }
            if let Some(l) = &e.loudness {
                m.push(format!(
                    "loudness propio a {} LUFS con techo {} dBTP (déficit máximo {} LU)",
                    l.objetivo_lufs, l.techo_dbtp, l.deficit_maximo_lu
                ));
            }
            if e.subtitulos_quemados {
                m.push(
                    "subtítulos quemados: cues de la pista en su ventana temporal (barra baja); solape o carácter fuera de repertorio se abstiene nombrando el cue"
                        .into(),
                );
            }
            if let Some(preset) = &e.preset {
                m.push(format!(
                    "preset de entrega nativa {preset} con loudness propio y QC sobre el archivo producido (duración, cuadros, muestras, LUFS/true-peak, hash); si no se puede cumplir, abstención antes de crear archivos"
                ));
            }
            if e.entrega_unificada {
                let formatos = douno_export::FormatoEntrega::TODOS
                    .iter()
                    .map(|f| f.nombre_editor())
                    .collect::<Vec<_>>()
                    .join(", ");
                // Dos motivos acotados: la lista completa de
                // formatos sin pasar el presupuesto por motivo.
                let mitad = formatos.len() / 2;
                let corte = formatos[..mitad].rfind(", ").unwrap_or(mitad);
                m.push(format!(
                    "entrega completa en un solo gesto: {}",
                    &formatos[..corte]
                ));
                m.push(format!("y también: {}", &formatos[corte + 2..]));
                m.push(
                    "cada formato se verifica tras producirse (geometría, duración, volumen y pico, subtítulos cue a cue, huella de cada archivo); lo que no aplica se declara antes de crear archivos, sin perder elementos"
                        .into(),
                );
            }
            m.truncate(MAX_MOTIVOS);
            m
        }
        _ => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registro(payload: Value, motivos: Vec<String>) -> Registro {
        Registro::nuevo(
            "prim:1".into(),
            "audio_cleanup".into(),
            None,
            None,
            payload,
            motivos,
        )
        .unwrap()
    }

    #[test]
    fn digest_alterado_rechaza_y_motivos_son_obligatorios() {
        let (doc, _) = migration::new_sequence("test").unwrap();
        let payload = serde_json::to_value(audio_cleanup::Cleanup::dialogue()).unwrap();
        let motivos = motivos_de("audio_cleanup", &payload);
        assert!(motivos.len() >= 4, "{motivos:?}");
        let ok = registro(payload.clone(), motivos.clone());
        validar(&doc, &ok, false).unwrap();
        let mut alterado = ok.clone();
        alterado.motivos.push("motivo no aprobado".into());
        assert!(validar(&doc, &alterado, false).is_err());
        let mut digest_falso = ok.clone();
        digest_falso.digest = "0".repeat(64);
        assert!(validar(&doc, &digest_falso, false).is_err());
        let sin_motivos = registro(payload, vec![]);
        assert!(validar(&doc, &sin_motivos, false).is_err());
    }

    #[test]
    fn payload_fuera_de_cotas_rechaza() {
        let (doc, _) = migration::new_sequence("test").unwrap();
        let mut c = audio_cleanup::Cleanup::dialogue();
        c.ceiling_dbtp = 3.0;
        let r = registro(
            serde_json::to_value(c).unwrap(),
            vec!["techo imposible".into()],
        );
        assert!(validar(&doc, &r, false).is_err());
        let desconocida = Registro::nuevo(
            "prim:2".into(),
            "magia".into(),
            None,
            None,
            json!({}),
            vec!["x".into()],
        )
        .unwrap();
        assert!(validar(&doc, &desconocida, false).is_err());
    }

    /// Textura suave determinista en movimiento (1.37,-0.62) px/frame,
    /// oclusión plana en frames 10-11: misma familia sintética que
    /// tracked_mask, por la ruta de la superficie CLI.
    fn frames_sinteticos() -> (Vec<Vec<u8>>, usize, usize) {
        let texture = |x: f64, y: f64| -> u8 {
            let hash = |i: i64, j: i64| -> f64 {
                let mut n =
                    (i as u32).wrapping_mul(0x9e3779b9) ^ (j as u32).wrapping_mul(0x85ebca6b);
                n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
                n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
                ((n ^ (n >> 16)) % 251) as f64
            };
            let (gx, gy) = (x / 4., y / 4.);
            let (i, j) = (gx.floor() as i64, gy.floor() as i64);
            let (fx, fy) = (gx - i as f64, gy - j as f64);
            let top = hash(i, j) * (1. - fx) + hash(i + 1, j) * fx;
            let bottom = hash(i, j + 1) * (1. - fx) + hash(i + 1, j + 1) * fx;
            (top * (1. - fy) + bottom * fy).round() as u8
        };
        let (w, h, n) = (128, 96, 24);
        let mut frames: Vec<Vec<u8>> = (0..n)
            .map(|f| {
                (0..w * h)
                    .map(|i| {
                        texture(
                            (i % w) as f64 + 50. - 1.37 * f as f64,
                            (i / w) as f64 + 50. + 0.62 * f as f64,
                        )
                    })
                    .collect()
            })
            .collect();
        for f in [10usize, 11] {
            let cx = 40. + 1.37 * f as f64;
            let cy = 55. - 0.62 * f as f64;
            for y in (cy as usize - 14)..(cy as usize + 14) {
                for x in (cx as usize - 14)..(cx as usize + 14) {
                    frames[f][y * w + x] = 128;
                }
            }
        }
        (frames, w, h)
    }

    #[test]
    fn superficie_mascara_semilla_aprobada_y_propuesta() {
        let (frames, w, h) = frames_sinteticos();
        // Semilla aprobada (40,55) px en ppm + polígono por defecto.
        let req = SemillaMascara {
            seed_ppm: Some([312_500, 572_917]),
            ..Default::default()
        };
        let (mask, motivos) =
            proponer_mascara_trackeada(&frames, w, h, &req, &"e".repeat(64)).unwrap();
        assert!(mask.valid());
        assert_eq!(mask.lost_frames(), vec![10, 11], "perdidos declarados");
        assert_eq!(mask.accepted_count(), 22);
        assert!(motivos.iter().any(|m| m.contains("semilla aprobada")), "{motivos:?}");
        assert!(motivos.iter().any(|m| m.contains("polígono por defecto")), "{motivos:?}");
        assert!(mask.motivos().iter().any(|m| m.contains("10, 11")));
        // Evidencia determinista: misma entrada, mismo digest; otra
        // fuente, otra evidencia.
        let (again, _) = proponer_mascara_trackeada(&frames, w, h, &req, &"e".repeat(64)).unwrap();
        assert_eq!(again.evidence_sha256, mask.evidence_sha256);
        let (otra, _) = proponer_mascara_trackeada(&frames, w, h, &req, &"f".repeat(64)).unwrap();
        assert_ne!(otra.evidence_sha256, mask.evidence_sha256);
        eprintln!(
            "MASCARA-SUPERFICIE accepted={}/{} lost={:?} evidence={}",
            mask.accepted_count(),
            mask.steps.len(),
            mask.lost_frames(),
            &mask.evidence_sha256[..12]
        );
        // Sin semilla: propuesta automática medida, declarada.
        let (auto, motivos) =
            proponer_mascara_trackeada(&frames, w, h, &SemillaMascara::default(), &"e".repeat(64))
                .unwrap();
        assert!(auto.valid());
        assert!(auto.accepted_count() * 2 >= auto.steps.len());
        assert!(
            motivos.iter().any(|m| m.contains("semilla propuesta") && m.contains("sin inferencia semántica")),
            "{motivos:?}"
        );
        eprintln!(
            "MASCARA-SUPERFICIE auto seed_ppm={:?} accepted={}/{} lost={:?}",
            auto.seed_ppm,
            auto.accepted_count(),
            auto.steps.len(),
            auto.lost_frames()
        );
    }

    #[test]
    fn superficie_mascara_abstencion_explicita() {
        // Clip plano: <50% confianza, abstención con y sin semilla.
        let flat = vec![vec![128u8; 96 * 72]; 12];
        let req = SemillaMascara {
            seed_ppm: Some([500_000, 500_000]),
            ..Default::default()
        };
        let err = proponer_mascara_trackeada(&flat, 96, 72, &req, &"e".repeat(64)).unwrap_err();
        assert!(err.to_string().contains("abstención"), "{err}");
        let err = proponer_mascara_trackeada(&flat, 96, 72, &SemillaMascara::default(), &"e".repeat(64))
            .unwrap_err();
        assert!(err.to_string().contains("abstención"), "{err}");
        // Semilla fuera de ppm y parámetros fuera de cotas: rechazo.
        let req = SemillaMascara {
            seed_ppm: Some([1_000_001, 0]),
            ..Default::default()
        };
        assert!(proponer_mascara_trackeada(&flat, 96, 72, &req, "x").is_err());
    }
}

// ---------------------------------------------------------- superficie CLI
// Patrón EXP-P2 (como rhythm-place-preview/commit): la vista previa no
// publica nada y devuelve motivos + digest de aprobación; el commit exige
// ese digest exacto y vuelve a derivarlo del estado actual, así que una
// propuesta alterada o un journal que avanzó rechazan sin tocar nada.

fn request_de(journal: &Path, op: &commands::Edit) -> Result<commands::Request> {
    let view = commands::view(journal)?;
    let id = key(&(view.status.revision, op))?;
    Ok(commands::Request {
        expected_revision: view.status.revision,
        request_id: format!("prim:{}", &id[..24]),
        change: commands::Action::Edit { ops: vec![op.clone()] },
    })
}

fn motivos_op(op: &commands::Edit) -> Vec<String> {
    match op {
        commands::Edit::SetPrimitive { registro } => registro.motivos.clone(),
        commands::Edit::ApplyPrimitivePlan { registro } => registro.motivos.clone(),
        commands::Edit::RemovePrimitive { id } => {
            vec![format!("quitar la primitiva {id}: el documento vuelve al estado sin ella")]
        }
        _ => vec!["operación de journal sin motivos de primitiva".into()],
    }
}

pub fn preview(journal: &Path, op: &commands::Edit) -> Result<Value> {
    let request = request_de(journal, op)?;
    let impact = commands::preview_impact(journal, &request)?;
    let approval_sha256 = key(&(&request, &impact.receipt))?;
    Ok(json!({
        "approval_sha256": approval_sha256,
        "motivos": motivos_op(op),
        "revision": impact.receipt.revision - 1,
        "impact": impact,
        "review_required": true,
    }))
}

pub fn commit(journal: &Path, op: commands::Edit, approval: &str) -> Result<Value> {
    let preview = preview(journal, &op)?;
    if preview["approval_sha256"].as_str() != Some(approval) {
        return Err(err(
            "La propuesta cambió desde la vista previa; revisa los motivos y aprueba el digest nuevo",
        ));
    }
    let request = request_de(journal, &op)?;
    let receipt = commands::commit(journal, request)?;
    Ok(json!({"receipt": receipt, "motivos": motivos_op(&op)}))
}

pub fn list(journal: &Path) -> Result<Value> {
    let view = commands::view(journal)?;
    Ok(json!({
        "revision": view.status.revision,
        "document_sha256": view.status.document_sha256,
        "primitivas": read(&view.document)?,
        "pista_subtitulos": pista_subtitulos(&view.document)?,
    }))
}

/// Constructor: importar SRT/VTT/TTML como pista del documento. La op
/// resultante entra por primitivas-preview/commit (digest de aprobación
/// y motivos como las demás primitivas); no publica nada por sí sola.
pub fn op_importar_subtitulos(raw: &str, formato: Option<&str>) -> Result<commands::Edit> {
    let pista = importar_a_pista(raw, formato)?;
    let mut motivos = vec![format!(
        "importación {} sin pérdida silenciosa: lo no soportado se rechaza al leer",
        formato.unwrap_or("detectada por firma")
    )];
    motivos.extend(motivos_pista(&pista));
    Ok(commands::Edit::SetPrimitive {
        registro: Registro::nuevo(
            "subtitulos:pista".into(),
            "subtitle_track".into(),
            None,
            None,
            serde_json::to_value(&pista)?,
            motivos,
        )?,
    })
}

/// Exporta la pista del journal a SRT/VTT/TTML (ida y vuelta verificada;
/// sin pista o sin representación exacta, error explícito).
pub fn exportar_subtitulos(journal: &Path, formato: &str) -> Result<String> {
    let view = commands::view(journal)?;
    let guardada = pista_subtitulos(&view.document)?
        .ok_or_else(|| err("No hay pista de subtítulos en el documento"))?;
    exportar_pista(&guardada.pista, formato)
}

/// Constructor: máscara feather conducida por tracking. La trayectoria
/// ya viene medida (semilla aprobada + evidencia); los motivos nombran
/// aceptados, mínimos y frames perdidos con abstención.
pub fn op_mascara_trackeada(
    item: &str,
    source_sha256: &str,
    mask: &douno_linear_render::tracked_mask::TrackedMask,
) -> Result<commands::Edit> {
    if !mask.valid() {
        return Err(err("Máscara trackeada fuera de cotas o sin evidencia"));
    }
    Ok(commands::Edit::SetPrimitive {
        registro: Registro::nuevo(
            format!("tracked-mask:{item}"),
            "tracked_mask".into(),
            Some(item.into()),
            Some(source_sha256.into()),
            serde_json::to_value(mask)?,
            mask.motivos(),
        )?,
    })
}

/// Petición de semilla para la superficie de máscara trackeada. Todo es
/// opcional: sin `seed_ppm` la semilla se propone midiendo qué parche
/// trackea mejor (sin inferencia semántica: la persona revisa y aprueba
/// el digest, o pasa su semilla); sin polígono, rectángulo de
/// ±2·radio de parche alrededor del centro, declarado en motivos.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SemillaMascara {
    pub seed_ppm: Option<[u32; 2]>,
    pub polygon_offsets_ppm: Option<Vec<[i32; 2]>>,
    pub feather_milli_px: u32,
    pub expand_milli_px: i32,
    pub opacity: u16,
    pub invert: bool,
    pub params: douno_linear_render::tracking::TrackParams,
}

impl Default for SemillaMascara {
    fn default() -> Self {
        Self {
            seed_ppm: None,
            polygon_offsets_ppm: None,
            feather_milli_px: 3000,
            expand_milli_px: 0,
            opacity: 1000,
            invert: false,
            params: Default::default(),
        }
    }
}

/// Propone la máscara desde frames grises ya decodificados (la misma
/// ruta para el clip real y para frames sintéticos de prueba). La
/// evidencia es el SHA-256 de fuente+semilla+parámetros+frames grises
/// exactos que se midieron. Abstención explícita si <50% de frames
/// alcanza la confianza (la impone `TrackedMask::build`).
pub fn proponer_mascara_trackeada(
    frames: &[Vec<u8>],
    w: usize,
    h: usize,
    req: &SemillaMascara,
    fuente: &str,
) -> Result<(
    douno_linear_render::tracked_mask::TrackedMask,
    Vec<String>,
)> {
    use douno_linear_render::tracked_mask::TrackedMask;
    use douno_linear_render::tracking::track_sequence;
    if frames.is_empty() || w == 0 || h == 0 || frames.iter().any(|f| f.len() != w * h) {
        return Err(err("Frames grises inválidos para proponer la máscara"));
    }
    if !req.params.valid() || req.opacity > 1000 {
        return Err(err("Parámetros de tracking fuera de cotas"));
    }
    let mut motivos = Vec::new();
    let seed_px = match req.seed_ppm {
        Some(seed) => {
            if seed.iter().any(|v| *v > 1_000_000) {
                return Err(err("Semilla fuera del frame fuente (ppm)"));
            }
            motivos.push(format!(
                "semilla aprobada por la persona en ({},{}) ppm; la superficie solo mide su trayectoria",
                seed[0], seed[1]
            ));
            [
                seed[0] as f64 / 1e6 * w as f64,
                seed[1] as f64 / 1e6 * h as f64,
            ]
        }
        None => {
            // Propuesta determinista: rejilla 5x3 de parches candidatos,
            // puntuados trackeando los primeros ≤64 frames (aceptados,
            // luego score y margen sumados). Sin clase semántica: el
            // parche más trackeable puede ser fondo; se declara.
            let k = frames.len().min(64);
            let r = req.params.radius as f64;
            let mut best: Option<([f64; 2], (usize, i64, i64))> = None;
            for fy in [0.25, 0.5, 0.75] {
                for fx in [0.2, 0.35, 0.5, 0.65, 0.8] {
                    let seed = [
                        (fx * w as f64).clamp(r + 1., w as f64 - r - 2.),
                        (fy * h as f64).clamp(r + 1., h as f64 - r - 2.),
                    ];
                    let Ok(steps) = track_sequence(&frames[..k], w, h, seed, &req.params)
                    else {
                        continue;
                    };
                    let score = (
                        steps.iter().filter(|s| s.accepted).count(),
                        steps
                            .iter()
                            .filter(|s| s.accepted)
                            .map(|s| (s.score * 1000.) as i64)
                            .sum(),
                        steps
                            .iter()
                            .filter(|s| s.accepted)
                            .map(|s| (s.margin * 1000.) as i64)
                            .sum(),
                    );
                    if best.as_ref().is_none_or(|(_, b)| score > *b) {
                        best = Some((seed, score));
                    }
                }
            }
            let (seed, (accepted, _, _)) = best.ok_or_else(|| {
                err("abstención: ningún parche candidato trackea; pasa una semilla manual")
            })?;
            motivos.push(format!(
                "semilla propuesta en ({:.0},{:.0}) px del proxy: parche más trackeable de la rejilla 5x3 ({accepted}/{k} frames de puntuación), sin inferencia semántica; revísala antes de aprobar",
                seed[0], seed[1]
            ));
            seed
        }
    };
    let polygon = match &req.polygon_offsets_ppm {
        Some(p) => p.clone(),
        None => {
            let half = req.params.radius as f64 * 2.;
            let dx = (half / w as f64 * 1e6).round() as i32;
            let dy = (half / h as f64 * 1e6).round() as i32;
            motivos.push(format!(
                "polígono por defecto: rectángulo de ±{half:.0} px del proxy alrededor del centro; pasa polygon_offsets_ppm para otra forma"
            ));
            vec![[-dx, -dy], [dx, -dy], [dx, dy], [-dx, dy]]
        }
    };
    let mut hasher = Sha256::new();
    hasher.update(b"tracked-mask-evidence-v1");
    hasher.update(fuente.as_bytes());
    hasher.update((w as u64).to_le_bytes());
    hasher.update((h as u64).to_le_bytes());
    hasher.update(serde_json::to_vec(&req.params)?);
    hasher.update(seed_px[0].to_le_bytes());
    hasher.update(seed_px[1].to_le_bytes());
    for f in frames {
        hasher.update(f);
    }
    let evidence = format!("{:x}", hasher.finalize());
    let mask = TrackedMask::build(
        frames,
        w,
        h,
        seed_px,
        polygon,
        req.feather_milli_px,
        req.expand_milli_px,
        req.opacity,
        req.invert,
        req.params,
        evidence,
    )
    .map_err(|e| err(e.to_string()))?;
    Ok((mask, motivos))
}

/// Superficie CLI: decodifica el clip del journal (proveedor existente,
/// proxy gris ≤192, lease verificado, deadline explícito), propone
/// semilla+evidencia y genera la op JSON lista para
/// primitivas-preview/commit. Muestrea en τ(t) si el clip tiene retime
/// aprobado, para que el paso f sea el frame que se renderiza en f.
/// No publica nada en el journal.
pub fn op_mascara_trackeada_desde_clip(
    journal: &Path,
    item_id: &str,
    req: &SemillaMascara,
    runner: &Runner,
) -> Result<commands::Edit> {
    let (doc, original, status) = commands::render_snapshot(journal)?;
    let item = doc
        .sequence
        .tracks
        .iter()
        .filter(|t| t.role == Role::Video)
        .flat_map(|t| &t.items)
        .find(|i| i.id == item_id)
        .ok_or_else(|| err(format!("Item desconocido para máscara trackeada: {item_id}")))?;
    if item.locked {
        return Err(err("Item bloqueado: desbloquea en su propia transacción"));
    }
    let Source::Media(sha) = &item.source else {
        return Err(err("La máscara trackeada exige una fuente de medio real"));
    };
    let shot = original
        .shots
        .iter()
        .find(|s| s.sha256 == *sha)
        .ok_or_else(|| err("Fuente del clip no verificada"))?;
    let at: u64 = item.timeline.start.ticks.try_into()?;
    let n: u64 = (item.timeline.end_exclusive.ticks - item.timeline.start.ticks).try_into()?;
    if n == 0 || n as usize > douno_linear_render::tracking::MAX_GRAY_FRAMES {
        return Err(err(format!(
            "abstención: clip de {n} frames fuera del presupuesto de superficie ({} frames); la trayectoria exige un paso por frame, nunca parcial",
            douno_linear_render::tracking::MAX_GRAY_FRAMES
        )));
    }
    let source_start: u64 = item.source_range.start.ticks.try_into()?;
    let ramp = read(&doc)?
        .iter()
        .find(|p| p.clase == "freeze_reverse" && p.item.as_deref() == Some(item_id))
        .map(|p| serde_json::from_value::<douno_linear_render::retime::Ramp>(p.payload.clone()))
        .transpose()?;
    let profile = douno_core::OutputProfile {
        width: doc.sequence.profile.width,
        height: doc.sequence.profile.height,
        fps: douno_core::Rational {
            num: doc.sequence.profile.fps.num,
            den: doc.sequence.profile.fps.den,
        },
    };
    let clip = douno_core::Clip {
        id: 1,
        asset_id: sha.clone(),
        start_frame: at,
        frames: n,
        source_start,
        locked: false,
    };
    let samples: Vec<u64> = (0..n)
        .map(|f| douno_linear_render::retime::sample(&profile, &clip, ramp.as_ref(), f))
        .collect::<std::result::Result<_, _>>()
        .map_err(|e| err(e.to_string()))?;
    let duration = shot
        .available
        .checked_mul(SPF)
        .ok_or_else(|| err("Duración de fuente fuera de presupuesto"))?;
    let asset = douno_core::Asset {
        id: sha.clone(),
        path: PathBuf::from(&shot.path),
        map: douno_core::ClipMap {
            schema: douno_core::SCHEMA,
            hash: sha.clone(),
            analyzer: "tracked-mask".into(),
            duration,
            motion: vec![],
            scene_candidates: vec![],
            voice_candidates: vec![],
            has_audio: shot.has_audio,
        },
    };
    let timeout = runner.timeout.min(Duration::from_secs(600));
    let began = std::time::Instant::now();
    let cancel = || runner.cancel.load(Ordering::Relaxed) || began.elapsed() > timeout;
    let (w, h, frames, opens) = douno_linear_render::tracking::gray_rasters(
        &asset,
        &samples,
        original.assume_sdr,
        &cancel,
    )
    .map_err(|e| {
        if began.elapsed() > timeout {
            err(format!(
                "abstención: decodificación del clip superó el timeout de {}s; sin propuesta parcial",
                timeout.as_secs()
            ))
        } else {
            err(e.to_string())
        }
    })?;
    let now = commands::status(journal)?;
    if now.revision != status.revision || now.document_sha256 != status.document_sha256 {
        return Err(err("El journal cambió durante el análisis; repite la propuesta"));
    }
    let (mask, mut motivos) = proponer_mascara_trackeada(&frames, w, h, req, sha)?;
    motivos.push(format!(
        "decodificado el clip entero: {n} frames en proxy gris {w}x{h} ({opens} apertura(s) del proveedor, timeout {}s){}",
        timeout.as_secs(),
        if ramp.is_some() {
            ", muestreado en τ(t) del retime aprobado: si el retime cambia, reaprueba la máscara"
        } else {
            ""
        }
    ));
    motivos.extend(mask.motivos());
    Ok(commands::Edit::SetPrimitive {
        registro: Registro::nuevo(
            format!("tracked-mask:{item_id}"),
            "tracked_mask".into(),
            Some(item_id.into()),
            Some(sha.clone()),
            serde_json::to_value(&mask)?,
            motivos,
        )?,
    })
}

/// Constructor: keyframes de título/gráfico (posición/opacidad/escala
/// en τ del clip dueño), con motivos derivados de las pistas.
pub fn op_titulo_keyframes(
    item: &str,
    keys: &douno_linear_render::title_keyframes::TitleKeyframes,
) -> Result<commands::Edit> {
    if !keys.valid(None) {
        return Err(err("Keyframes de título fuera de cotas"));
    }
    Ok(commands::Edit::SetPrimitive {
        registro: Registro::nuevo(
            format!("title-kf:{item}"),
            "title_keyframes".into(),
            Some(item.into()),
            None,
            serde_json::to_value(keys)?,
            keys.motivos(),
        )?,
    })
}

/// Constructor: preset de limpieza de diálogo de un clic, con motivos
/// derivados de sus etapas reales.
pub fn op_limpieza_dialogo() -> Result<commands::Edit> {
    let payload = serde_json::to_value(audio_cleanup::Cleanup::dialogue())?;
    let motivos = motivos_de("audio_cleanup", &payload);
    Ok(commands::Edit::SetPrimitive {
        registro: Registro::nuevo(
            "limpieza:dialogo".into(),
            "audio_cleanup".into(),
            None,
            None,
            payload,
            motivos,
        )?,
    })
}

/// Constructor: entrega nativa (fundido/títulos/loudness) desde el
/// panel, con motivos derivados de las opciones pedidas.
pub fn op_entrega_nativa(e: &EntregaNativa) -> Result<commands::Edit> {
    validar_entrega_nativa(e)?;
    let payload = serde_json::to_value(e)?;
    let motivos = motivos_de("entrega_nativa", &payload);
    Ok(commands::Edit::SetPrimitive {
        registro: Registro::nuevo(
            "entrega:nativa".into(),
            "entrega_nativa".into(),
            None,
            None,
            payload,
            motivos,
        )?,
    })
}

/// Puente journal → salida nativa: convierte las primitivas del
/// documento en `OpcionesNativas` para `douno_export::render_con`,
/// sin lógica duplicada (capas motion de `panel`, tipos tipados de
/// keying/máscara/trackeada/estabilización/transición/rampa/
/// limpieza). La transición compone con handles reales y el mismo
/// `dissolve::compose` del editor; los tipos que exigen vecinos,
/// análisis o retime de ventana se abstienen nombrándolos en el
/// motor. `tracking` es semilla+evidencia de análisis sin efecto
/// visual propio (como en `sequence`: la máscara resultante entra
/// como `tracked_mask`), así que no compone nada y no se finge que
/// compone. Lo que la salida nativa aún no compone (keyframes de
/// título gráfico, plan de estilo/corrientes sin aplicar) se
/// abstiene nombrándolo: nunca se descarta una primitiva aprobada
/// en silencio. `cuadros` es la duración de la secuencia;
/// `perfil_ruido` alimenta la reducción espectral si la limpieza
/// aprobada la pide.
pub fn opciones_nativas(
    d: &migration::Document,
    cuadros: u64,
    perfil_ruido: Option<Vec<[f32; 2]>>,
) -> Result<douno_export::OpcionesNativas> {
    opciones_nativas_interna(d, cuadros, perfil_ruido, None)
}

/// Como `opciones_nativas`, con el proyecto original verificado:
/// los títulos gráficos de pista (con o sin keyframes journalados)
/// se hornean como capas motion con la misma tipografía y la
/// misma evaluación en τ del clip dueño que el compositor. Título
/// espacial o con matte gráfico: abstención nombrada.
pub fn opciones_nativas_con_proyecto(
    d: &migration::Document,
    cuadros: u64,
    perfil_ruido: Option<Vec<[f32; 2]>>,
    original: &Project,
) -> Result<douno_export::OpcionesNativas> {
    opciones_nativas_interna(d, cuadros, perfil_ruido, Some(original))
}

/// Puerta del programa: snapshot verificado del journal →
/// opciones de salida con títulos gráficos horneados.
pub fn opciones_nativas_journal(
    journal: &Path,
    cuadros: u64,
    perfil_ruido: Option<Vec<[f32; 2]>>,
) -> Result<douno_export::OpcionesNativas> {
    let (doc, original, _) = commands::render_snapshot(journal)?;
    opciones_nativas_con_proyecto(&doc, cuadros, perfil_ruido, &original)
}

fn opciones_nativas_interna(
    d: &migration::Document,
    cuadros: u64,
    perfil_ruido: Option<Vec<[f32; 2]>>,
    original: Option<&Project>,
) -> Result<douno_export::OpcionesNativas> {
    use douno_export::{
        CueNativo, EfectoNativo, EstabilizacionNativa, LimpiezaNativa, ObjetivoLoudness,
        OpcionesNativas, RetimeNativo, TituloNativo, TransicionNativa,
    };
    let registros = read(d)?;
    let rango_item = |item: &str| -> Result<(u64, u64)> {
        let i = d
            .sequence
            .tracks
            .iter()
            .filter(|t| t.role == Role::Video)
            .flat_map(|t| &t.items)
            .find(|i| i.id == item)
            .ok_or_else(|| err(format!("Item desconocido para la entrega nativa: {item}")))?;
        Ok((
            u64::try_from(i.timeline.start.ticks)
                .map_err(|_| err("Inicio de item inválido"))?,
            u64::try_from(i.timeline.end_exclusive.ticks)
                .map_err(|_| err("Fin de item inválido"))?,
        ))
    };
    let mut opciones = OpcionesNativas {
        capas_motion: crate::panel::capas_de_registros(&registros, cuadros)?,
        escenas3d: crate::panel3d::escenas_de_registros(&registros, cuadros)?,
        // Etapas finales journaladas: la entrega nativa ejecuta el
        // mismo pipeline/WASM/splats que el render de secuencia,
        // nunca los descarta en silencio.
        pipeline_color: crate::timeline_color::pipeline_render(d)?,
        plugins_wasm: crate::plugin_wasm_journal::capas_de_registros(&registros, cuadros)?,
        capas_splats: crate::superficie_splats::capas_de_registros(&registros, cuadros)?,
        composiciones: crate::comp_espacial::composiciones_de_registros(&registros, cuadros)?,
        ..Default::default()
    };
    let mut loudness_limpieza: Option<ObjetivoLoudness> = None;
    // Capas de color: las del cuentagotas componen como balance
    // diagonal por su registro; las del editor, ver abajo.
    let ids_cuentagotas: std::collections::BTreeSet<&str> = registros
        .iter()
        .filter(|r| r.clase == "cuentagotas")
        .map(|r| r.id.as_str())
        .collect();
    let mut balance = [1.0f32; 3];
    let mut hay_cuentagotas = false;
    // Capas de color del editor: si toda la pila activa es balance
    // diagonal, viaja por la ruta histórica exacta (grade a
    // secuencia completa / balance por tramo). Si alguna capa no
    // es diagonal (matriz cruzada, exposición, máscara, qualifier)
    // o no cubre la secuencia, la pila entera viaja en orden como
    // capas de color en luz lineal, igual que en el compositor:
    // ninguna capa aprobada se descarta ni se reordena en silencio.
    let capas_editor: Vec<_> = crate::timeline_color::read(d)?
        .into_iter()
        .filter(|c| c.enabled && !ids_cuentagotas.contains(c.id.as_str()))
        .collect();
    let es_diagonal = |capa: &crate::timeline_color::Adjustment| {
        let diagonal = douno_linear_render::color_program::VisualGrade {
            matrix_ppm: capa.grade.matrix_ppm,
            ..Default::default()
        };
        capa.grade == diagonal
            && capa.grade.matrix_ppm[0][1] == 0
            && capa.grade.matrix_ppm[0][2] == 0
            && capa.grade.matrix_ppm[1][0] == 0
            && capa.grade.matrix_ppm[1][2] == 0
            && capa.grade.matrix_ppm[2][0] == 0
            && capa.grade.matrix_ppm[2][1] == 0
    };
    if capas_editor.iter().all(|c| es_diagonal(c)) {
        for capa in &capas_editor {
            if capa.start == 0 && capa.end == cuadros {
                hay_cuentagotas = true;
                for i in 0..3 {
                    balance[i] *= capa.grade.matrix_ppm[i][i] as f32 / 1_000_000.0;
                }
            } else if capa.start < capa.end && capa.end <= cuadros {
                // Color por plano/tramo: balance diagonal solo en su
                // ventana, compone en la entrega propia.
                opciones.balances_tramo.push(douno_export::BalanceTramo {
                    inicio: capa.start,
                    fin: capa.end,
                    ganancias: std::array::from_fn(|i| {
                        capa.grade.matrix_ppm[i][i] as f32 / 1_000_000.0
                    }),
                });
            } else {
                return Err(err(format!(
                    "La capa de color «{}» ({}) cubre los cuadros {}..{} fuera de la secuencia de {}: se abstiene en vez de recortarla en silencio",
                    capa.name, capa.id, capa.start, capa.end, cuadros
                )));
            }
        }
    } else {
        for capa in &capas_editor {
            opciones.capas_color.push(capa.compile(cuadros)?);
        }
    }
    for r in registros.iter().filter(|r| r.enabled) {
        match r.clase.as_str() {
            "solid" | "humo_titulo" | "motion_template" | "expression" | "motor" | "scene3d" | "estilo_animado" | "plantilla_escena" | "motion_mapa" | "motion_anuncio" | "raw_frontera" | "composicion_html" | "video_3d" => {}
            "solid" | "humo_titulo" | "motion_template" | "expression" | "motor" | "scene3d" | "estilo_animado" | "plantilla_escena" | "motion_mapa" | "motion_anuncio" | "composicion_html" | "video_3d" | "forma_rapida" | "splats" | "plugin_wasm" => {}
            "solid" | "humo_titulo" | "motion_template" | "expression" | "motor" | "scene3d" | "estilo_animado" | "plantilla_escena" | "motion_mapa" | "motion_anuncio" | "forma_rapida" => {}
            "color_profesional" => {
                let g: douno_linear_render::residencia::Grafo =
                    serde_json::from_value(r.payload.clone())?;
                crate::panel::validar_color_profesional(&g)?;
                opciones.grafos_color.push(g);
            }
            "corrientes" | "style_reference" => {
                // Plan aplicado: sus efectos ya viven en cortes, capa
                // Iris, mezcla, τ y pista; el registro es procedencia.
                // Sin aplicar, abstención: no se finge el plan.
                if !planes(d)?
                    .iter()
                    .any(|p| p.registro_id == r.id && p.digest == r.digest)
                {
                    return Err(err(format!(
                        "El plan «{}» ({}) está aprobado pero no aplicado al montaje: aplícalo o quítalo antes de entregar, no se entrega sin él en silencio",
                        r.id, r.clase
                    )));
                }
            }
            "cuentagotas" => {
                let c: crate::cuentagotas::Correccion =
                    serde_json::from_value(r.payload.clone())?;
                c.validar()?;
                if c.destino != "color_elemento" {
                    if c.inicio == 0 && c.fin == cuadros {
                        hay_cuentagotas = true;
                        for i in 0..3 {
                            balance[i] *= c.ganancias_ppm[i] as f32 / 1_000_000.0;
                        }
                    } else if c.inicio < c.fin && c.fin <= cuadros {
                        // Cuentagotas de un plano: balance solo en
                        // su tramo (color por plano journalado).
                        opciones.balances_tramo.push(douno_export::BalanceTramo {
                            inicio: c.inicio,
                            fin: c.fin,
                            ganancias: c
                                .ganancias_ppm
                                .map(|v| v as f32 / 1_000_000.0),
                        });
                    } else {
                        return Err(err(format!(
                            "La capa del cuentagotas «{}» cubre los cuadros {}..{} fuera de la secuencia de {}: se abstiene en vez de recortarla en silencio",
                            r.id, c.inicio, c.fin, cuadros
                        )));
                    }
                }
            }
            "keying" | "feather_mask" | "tracked_mask" => {
                let item = r.item.as_deref().ok_or("Primitiva VFX sin item")?;
                let (inicio, fin) = rango_item(item)?;
                let efecto = match opciones
                    .efectos
                    .iter_mut()
                    .find(|e| e.inicio == inicio && e.fin == fin)
                {
                    Some(e) => e,
                    None => {
                        opciones.efectos.push(EfectoNativo {
                            inicio,
                            fin,
                            keyer: None,
                            mascara: None,
                            mascara_trackeada: None,
                        });
                        opciones.efectos.last_mut().expect("recién creado")
                    }
                };
                match r.clase.as_str() {
                    "keying" => {
                        efecto.keyer = Some(serde_json::from_value(r.payload.clone())?);
                    }
                    "feather_mask" => {
                        if efecto.mascara_trackeada.is_some() {
                            return Err(err(format!(
                                "Máscara feather «{}» en conflicto con la trackeada del mismo clip: el editor las declara excluyentes en la capa, deja una",
                                r.id
                            )));
                        }
                        efecto.mascara = Some(serde_json::from_value(r.payload.clone())?);
                    }
                    _ => {
                        if efecto.mascara.is_some() {
                            return Err(err(format!(
                                "Máscara trackeada «{}» en conflicto con la feather del mismo clip: el editor las declara excluyentes en la capa, deja una",
                                r.id
                            )));
                        }
                        let trackeada: douno_linear_render::tracked_mask::TrackedMask =
                            serde_json::from_value(r.payload.clone())?;
                        if trackeada.steps.len() as u64 != fin - inicio {
                            return Err(err(format!(
                                "La máscara trackeada «{}» trae {} pasos y el clip ocupa {} cuadros: reaprueba la trayectoria sobre el clip actual",
                                r.id,
                                trackeada.steps.len(),
                                fin - inicio
                            )));
                        }
                        efecto.mascara_trackeada = Some(trackeada);
                    }
                }
            }
            "stabilization" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Estab {
                    params: douno_linear_render::stabilize::StabilizeParams,
                    offsets: Vec<[i32; 2]>,
                    zoom_ppm: u32,
                    jitter_before_milli: u32,
                    jitter_after_milli: u32,
                }
                let e: Estab = serde_json::from_value(r.payload.clone())?;
                let _ = (e.jitter_before_milli, e.jitter_after_milli);
                if !e.params.valid() {
                    return Err(err(format!(
                        "Estabilización «{}» con parámetros fuera de cotas",
                        r.id
                    )));
                }
                let item = r.item.as_deref().ok_or("Estabilización sin item")?;
                let (inicio, fin) = rango_item(item)?;
                if e.offsets.len() as u64 != fin - inicio {
                    return Err(err(format!(
                        "La estabilización «{}» trae {} offsets y el clip ocupa {} cuadros: reaprueba sobre el clip actual",
                        r.id,
                        e.offsets.len(),
                        fin - inicio
                    )));
                }
                opciones.estabilizaciones.push(EstabilizacionNativa {
                    inicio,
                    fin,
                    offsets: e.offsets,
                    zoom_ppm: e.zoom_ppm,
                });
            }
            "transition" | "morphing" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Transicion {
                    a: String,
                    b: String,
                    spec: douno_linear_render::dissolve::Spec,
                    #[serde(default)]
                    morph: Option<Box<douno_linear_render::morphing::Morph>>,
                }
                let t: Transicion = serde_json::from_value(r.payload.clone())?;
                let (_, fin_a) = rango_item(&t.a)?;
                let (inicio_b, _) = rango_item(&t.b)?;
                if fin_a != inicio_b {
                    return Err(err(format!(
                        "La transición «{}» une {} y {} pero no son contiguos en el montaje ({} ≠ {}): reaprueba el puente sobre el corte actual",
                        r.id, t.a, t.b, fin_a, inicio_b
                    )));
                }
                opciones.transiciones.push(TransicionNativa {
                    corte: inicio_b,
                    spec: t.spec,
                    morph: t.morph,
                });
            }
            "tracking" => {
                // Semilla+evidencia de análisis: sin efecto visual
                // propio en el editor (la máscara resultante entra
                // como tracked_mask/temporal), no compone nada.
            }
            "title_keyframes" => {
                // Con proyecto original se hornean abajo junto a su
                // título; sin él no hay tipografía verificada y se
                // abstiene nombrándolo, nunca en silencio.
                if original.is_none() {
                    return Err(err(format!(
                        "La salida nativa aún no compone los keyframes del título gráfico «{}» ({}) sin el proyecto original: no se descarta en silencio; entrega desde el programa o usa la ruta del compositor",
                        r.item.as_deref().unwrap_or("?"),
                        r.id
                    )));
                }
            }
            "freeze_reverse" => {
                let item = r.item.as_deref().ok_or("Retime sin item")?;
                let (inicio, _) = rango_item(item)?;
                opciones.retimes.push(RetimeNativo {
                    inicio,
                    ramp: serde_json::from_value(r.payload.clone())?,
                });
            }
            "audio_cleanup" => {
                let c: audio_cleanup::Cleanup = serde_json::from_value(r.payload.clone())?;
                validar_cleanup(&c)?;
                if let Some(objetivo) = c.target_lufs {
                    loudness_limpieza = Some(ObjetivoLoudness {
                        objetivo_lufs: objetivo,
                        techo_dbtp: c.ceiling_dbtp,
                        deficit_maximo_lu: 0.5,
                    });
                }
                opciones.limpieza = Some(LimpiezaNativa {
                    declick: c.declick,
                    dehum: c.dehum,
                    reduccion_ruido_db: c.noise_reduction_db,
                    perfil_ruido: perfil_ruido.clone(),
                    deesser: c.deesser,
                    dsp: c.dsp,
                });
            }
            "entrega_nativa" => {
                let e: EntregaNativa = serde_json::from_value(r.payload.clone())?;
                validar_entrega_nativa(&e)?;
                opciones.fundido_cruzado_cuadros = e.fundido_cruzado_cuadros;
                opciones.titulos = e
                    .titulos
                    .iter()
                    .map(|t| TituloNativo {
                        inicio: t.inicio,
                        fin: t.fin,
                        texto: t.texto.clone(),
                    })
                    .collect();
                if let Some(l) = e.loudness {
                    opciones.loudness = Some(ObjetivoLoudness {
                        objetivo_lufs: l.objetivo_lufs,
                        techo_dbtp: l.techo_dbtp,
                        deficit_maximo_lu: l.deficit_maximo_lu,
                    });
                }
                opciones.subtitulos_quemados = e.subtitulos_quemados;
            }
            "subtitle_track" => {
                if let Some(guardada) = pista_subtitulos(d)? {
                    opciones.subtitulos = guardada
                        .pista
                        .cues
                        .iter()
                        .map(|cue| CueNativo {
                            inicio: cue.inicio,
                            fin: cue.fin,
                            lineas: cue
                                .lineas
                                .iter()
                                .map(|linea| {
                                    linea.iter().map(|t| t.texto.as_str()).collect::<String>()
                                })
                                .collect(),
                        })
                        .collect();
                }
            }
            otra => {
                return Err(err(format!(
                    "La salida nativa aún no compone la primitiva «{otra}» ({}): se abstiene \
                     en vez de descartarla en silencio; quítala o usa la ruta del compositor",
                    r.id
                )));
            }
        }
    }
    // Cues del escritorio journalados (paquete B): mandan sobre la
    // pista aprobada, igual que en el MP4 del montaje completo
    // (`sequence::subtitulos_para_mp4`), también en la entrega por
    // preset/Entregar todo (paquete C). Sin esto la entrega propia
    // los perdía en silencio. Cuadros+desfase → muestras 48 kHz
    // alineadas al milisegundo (la precisión que SRT/VTT/TTML y
    // mov_text representan, error ≤ media ms como en el mux).
    if let Some(cues) = crate::mezcla_cues::cues(d)? {
        let fps = d.sequence.profile.fps;
        if fps.num == 0 || fps.den == 0 {
            return Err(err("Secuencia sin fps válido: no se convierten los cues"));
        }
        let muestras = |frame: i64| -> u64 {
            let num = i128::from(frame) * 1000 * i128::from(fps.den);
            let den = i128::from(fps.num);
            (((num + den / 2) / den).max(0) as u64) * 48
        };
        opciones.subtitulos = cues
            .cues
            .iter()
            .map(|cue| {
                let inicio = muestras(cue.start + cues.shift);
                let mut fin = muestras(cue.end + cues.shift);
                if fin <= inicio {
                    fin = inicio + 48;
                }
                CueNativo {
                    inicio,
                    fin,
                    lineas: cue
                        .text
                        .replace('\t', " ")
                        .lines()
                        .map(|l| l.trim().to_string())
                        .filter(|l| !l.is_empty())
                        .collect(),
                }
            })
            .collect();
    }
    if opciones.fundido_cruzado_cuadros > 0 && !opciones.transiciones.is_empty() {
        return Err(err(
            "Fundido cruzado de entrega y transición aprobada a la vez serían doble transición en la misma frontera: deja uno",
        ));
    }
    if opciones.subtitulos_quemados && opciones.subtitulos.is_empty() {
        return Err(err(
            "Subtítulos quemados pedidos sin pista de subtítulos journalada: se abstiene en vez de quemar una pista vacía",
        ));
    }
    // La normalización de la limpieza aprobada es la etapa loudness
    // de la salida; si la entrega también pide una, conflicto
    // declarado, no doble ganancia silenciosa.
    if hay_cuentagotas {
        if balance.iter().any(|v| !v.is_finite() || !(0.0..=8.0).contains(v)) {
            return Err(err(format!(
                "Balance del cuentagotas fuera de cotas de entrega: {balance:?}"
            )));
        }
        opciones.grade = Some(douno_color::PreviewGrade {
            input: douno_color::Transfer::Bt709,
            grade: douno_color::Grade {
                balance,
                ..Default::default()
            },
            ..Default::default()
        });
    }
    // Títulos gráficos de pista: con proyecto original se hornean
    // como capas motion (misma tipografía, plantilla y τ que el
    // compositor); sin él, abstención nombrada si hay alguno
    // habilitado. Espacial/matte: abstención nombrada.
    {
        let roles = crate::roles::Roles::load(d)?;
        let seq = &d.sequence;
        let titulos: Vec<&douno_core::project_v2::Item> = seq
            .tracks
            .iter()
            .filter(|t| t.role == Role::Graphics)
            .flat_map(|t| &t.items)
            .filter(|i| roles.enabled(&i.id, &Role::Graphics))
            .collect();
        if !titulos.is_empty() {
            let Some(original) = original else {
                return Err(err(format!(
                    "{} título(s) gráfico(s) de pista habilitado(s) sin proyecto original en esta ruta: no se descartan en silencio; entrega desde el programa o usa la ruta del compositor",
                    titulos.len()
                )));
            };
            let (w, h) = (seq.profile.width, seq.profile.height);
            for i in titulos {
                let Source::Composition(comp_id) = &i.source else {
                    return Err(err(format!(
                        "El título gráfico «{}» no es una composición vectorial: se abstiene en vez de descartarlo",
                        i.id
                    )));
                };
                let comp = seq.compositions.get(comp_id).ok_or_else(|| {
                    err(format!("Composición del título «{}» ausente", i.id))
                })?;
                let owner = seq
                    .tracks
                    .iter()
                    .filter(|t| t.role == Role::Video)
                    .flat_map(|t| &t.items)
                    .find(|v| v.id == comp.owner)
                    .ok_or_else(|| err(format!("Título «{}» sin clip dueño", i.id)))?;
                let Source::Media(asset) = &owner.source else {
                    return Err(err(format!("Título «{}» sin fuente de medio", i.id)));
                };
                let base = original
                    .shots
                    .iter()
                    .find(|s| &s.sha256 == asset)
                    .ok_or_else(|| {
                        err(format!(
                            "Fuente del título «{}» no verificada en el proyecto original",
                            i.id
                        ))
                    })?;
                let at: u64 = i.timeline.start.ticks.try_into()?;
                let n: u64 = (i.timeline.end_exclusive.ticks - i.timeline.start.ticks)
                    .try_into()?;
                let mut shot = base.clone();
                shot.id = i.id.clone();
                shot.frames = n;
                shot.title = comp.text.clone();
                shot.template = comp.template.clone();
                let title_style = commands::title_style(d, &i.id)?;
                if title_style.as_ref().is_some_and(|s| s.spatial.is_some()) {
                    return Err(err(format!(
                        "El título gráfico «{}» es espacial (3D): la entrega propia aún no lo hornea y no lo aplana en silencio; usa la ruta del compositor",
                        i.id
                    )));
                }
                if i.effects.iter().any(|fx| {
                    d.effects
                        .get(fx)
                        .is_some_and(|e| e.domain == "graphic_matte_v1")
                }) {
                    return Err(err(format!(
                        "El título gráfico «{}» lleva matte gráfico: la entrega propia aún no lo hornea y no lo descarta en silencio; usa la ruta del compositor",
                        i.id
                    )));
                }
                if (if title_style.is_some() {
                    !(3..=600).contains(&n)
                } else {
                    n < read_frames(&shot.title)
                }) || shot.title.chars().count() > 80
                    || shot.title.chars().any(char::is_control)
                    || !matches!(shot.template.as_str(), "rise" | "slide" | "center")
                {
                    return Err(err(format!(
                        "Título gráfico «{}» con intervalo o plantilla no representable en la entrega propia",
                        i.id
                    )));
                }
                let mut escena = douno_motion_graphics::Scene::default();
                typography::append_styled(
                    original,
                    &shot,
                    w,
                    h,
                    &mut escena,
                    title_style.as_ref(),
                )?;
                let kf: Vec<_> = registros
                    .iter()
                    .filter(|r| {
                        r.enabled
                            && r.clase == "title_keyframes"
                            && r.item.as_deref() == Some(i.id.as_str())
                    })
                    .collect();
                if kf.len() > 1 {
                    return Err(err(format!(
                        "Keyframes duplicados del título «{}»",
                        i.id
                    )));
                }
                if let Some(r) = kf.first() {
                    let keys: douno_linear_render::title_keyframes::TitleKeyframes =
                        serde_json::from_value(r.payload.clone())?;
                    let owner_at: u64 = owner.timeline.start.ticks.try_into()?;
                    let offset = at.checked_sub(owner_at).ok_or_else(|| {
                        err(format!(
                            "El título «{}» empieza antes que su clip dueño",
                            i.id
                        ))
                    })?;
                    let ramp = registros
                        .iter()
                        .find(|p| {
                            p.enabled
                                && p.clase == "freeze_reverse"
                                && p.item.as_deref() == Some(owner.id.as_str())
                        })
                        .map(|p| {
                            serde_json::from_value::<douno_linear_render::retime::Ramp>(
                                p.payload.clone(),
                            )
                        })
                        .transpose()?;
                    let tau0 = ramp.as_ref().map_or(0., |r| r.integral(offset as f64));
                    let tau_of = |f: u64| {
                        ramp.as_ref()
                            .map_or(f as f64, |r| r.integral((offset + f) as f64) - tau0)
                    };
                    keys.apply_to_layers(&mut escena.layers, n, tau_of)?;
                }
                for layer in &mut escena.layers {
                    if layer.end != n {
                        return Err(err(format!(
                            "La duración del título «{}» no casa su rango explícito",
                            i.id
                        )));
                    }
                    layer.start += at;
                    layer.end += at;
                }
                opciones.capas_motion.extend(escena.layers);
            }
        }
    }
    // I-03 puente central de autoridad: los params ECAP
    // journalados (project_ecap/MCP) se consumen con el mismo
    // consumidor del puente y se fusionan en estas opciones: lo
    // que el agente haga por ECAP aparece en la entrega del
    // programa y en el preview de secuencia, no solo si entrega
    // el puente HTML. `ref_pieza` se resuelve contra los
    // registros journal (imagen_web/comp_espacial) verificando el
    // digest aprobado; digest que no casa = abstención nombrada.
    {
        let params_ecap = crate::params_ecap::params(d)?;
        if !params_ecap.is_empty() {
            let mut params = params_ecap;
            let mut recibo_ref = douno_export::ReciboConsumo::default();
            for (clave, valor) in params.iter_mut() {
                let clase = if clave.starts_with("img|proyecto|pieza:") {
                    Some("imagen_web")
                } else if clave.starts_with("comp|proyecto|escena:") {
                    Some("comp_espacial")
                } else {
                    None
                };
                let Some(clase) = clase else { continue };
                let douno_core::ParamValue::Text { v } = valor else {
                    continue;
                };
                let Ok(j) = serde_json::from_str::<serde_json::Value>(v) else {
                    continue;
                };
                let Some(ref_id) = j.get("ref_pieza").and_then(|x| x.as_str()) else {
                    continue;
                };
                let digest_ref = j.get("digest").and_then(|x| x.as_str()).unwrap_or("");
                match registros
                    .iter()
                    .find(|r| r.clase == clase && r.id == ref_id && r.enabled)
                {
                    Some(r) if r.digest.eq_ignore_ascii_case(digest_ref) => {
                        *v = r.payload.to_string();
                        recibo_ref.ok(
                            clave,
                            &format!(
                                "ref_pieza resuelta contra el registro journal {clase} «{ref_id}» (digest aprobado verificado)"
                            ),
                        );
                    }
                    Some(r) => recibo_ref.abst(
                        clave,
                        &format!(
                            "ref_pieza «{ref_id}»: digest no casa con el registro {clase} ({}…); no se aplica otra pieza en silencio",
                            &r.digest[..12.min(r.digest.len())]
                        ),
                    ),
                    None => recibo_ref.abst(
                        clave,
                        &format!(
                            "ref_pieza «{ref_id}»: sin registro {clase} habilitado en el journal"
                        ),
                    ),
                }
            }
            // Proyecto core mínimo con el perfil de la secuencia:
            // consumir_params solo lee profile/params/tracks.
            let proyecto = douno_core::Project {
                schema: douno_core::SCHEMA,
                seed: 0,
                tone: original.map(|o| o.tone.clone()).unwrap_or_default(),
                profile: d.sequence.profile.clone(),
                music: std::path::PathBuf::new(),
                music_map: douno_core::MusicMap {
                    schema: douno_core::SCHEMA,
                    hash: String::new(),
                    analyzer: "params-ecap".into(),
                    sample_rate: douno_core::SR,
                    duration: 0,
                    bpm: None,
                    confidence: 0.0,
                    meter_candidate: None,
                    beats: vec![],
                    energy: vec![],
                    sections: vec![],
                },
                assets: vec![],
                tracks: vec![],
                commands: vec![],
                notes: vec![],
                params,
            };
            let consumo = douno_export::consumir_params(&proyecto);
            let mut recibo = consumo.recibo;
            recibo.aplicados.extend(recibo_ref.aplicados);
            recibo.abstenciones.extend(recibo_ref.abstenciones);
            douno_export::fusionar_opciones(&mut opciones, consumo.opciones, &mut recibo);
            opciones.recibo_params = Some(recibo);
        }
    }
    match (opciones.loudness, loudness_limpieza) {
        (Some(_), Some(_)) => Err(err(
            "Loudness pedido dos veces (entrega_nativa y limpieza aprobada): deja uno",
        )),
        (None, Some(l)) => {
            opciones.loudness = Some(l);
            Ok(opciones)
        }
        _ => Ok(opciones),
    }
}

/// Preset de entrega nativa journalado en `entrega_nativa`, si lo
/// hay: la superficie de exportación lo resuelve con
/// `douno_export::PresetNativo::desde_nombre` y entrega con
/// `exportar_preset_nativo` (loudness + QC sobre el archivo).
pub fn preset_entrega_nativa(d: &migration::Document) -> Result<Option<String>> {
    for r in read(d)? {
        if r.clase == "entrega_nativa" && r.enabled {
            let e: EntregaNativa = serde_json::from_value(r.payload.clone())?;
            validar_entrega_nativa(&e)?;
            return Ok(e.preset);
        }
    }
    Ok(None)
}

/// ¿La entrega journalada pide la entrega completa en un solo
/// gesto? La superficie de exportación la resuelve con
/// `douno_export::entregar_todo` sobre las opciones del puente
/// (mismo journal, motivos, digest y undo que el resto).
pub fn entrega_unificada_journalada(d: &migration::Document) -> Result<bool> {
    for r in read(d)? {
        if r.clase == "entrega_nativa" && r.enabled {
            let e: EntregaNativa = serde_json::from_value(r.payload.clone())?;
            validar_entrega_nativa(&e)?;
            return Ok(e.entrega_unificada);
        }
    }
    Ok(false)
}

/// Constructor: estilo por referencia. Perfil compartible + material propio
/// medido → propuesta con coste/motivo por corte; el registro guarda la
/// propuesta aprobada por digest, nunca contenido de la referencia.
pub fn op_estilo(profile: &Value, material: &Value) -> Result<commands::Edit> {
    let profile: douno_style_reference::StyleProfile =
        serde_json::from_value(profile.clone())?;
    profile
        .validate()
        .map_err(|e| err(format!("Perfil de estilo inválido: {e}")))?;
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Material {
        clips: Vec<douno_style_reference::SourceClip>,
        source_audio: douno_style_reference::AudioStats,
        source_mean: douno_style_reference::Rgb,
        source_luma_std: f64,
        target_duration_s: Option<f64>,
    }
    let m: Material = serde_json::from_value(material.clone())?;
    // La LUT de estilo es afín por canal: 9³ la representa igual que 17³
    // y la propuesta aprobada cabe en el presupuesto del journal.
    let cfg = douno_style_reference::ApplyConfig {
        target_duration_s: m.target_duration_s,
        lut_size: 9,
        ..Default::default()
    };
    let proposal = douno_style_reference::propose(
        &profile,
        &m.clips,
        &m.source_audio,
        m.source_mean,
        m.source_luma_std,
        &cfg,
    )
    .map_err(|e| err(format!("Sin propuesta de estilo: {e}")))?;
    let payload = serde_json::to_value(&proposal)?;
    let motivos = motivos_de("style_reference", &payload);
    Ok(commands::Edit::SetPrimitive {
        registro: Registro::nuevo(
            format!("estilo:{}", &proposal.profile_digest[..12]),
            "style_reference".into(),
            None,
            None,
            payload,
            motivos,
        )?,
    })
}

/// Constructor: flujo de un clic de corrientes (todas componiendo como un
/// sistema). Referencia + material + destino → propuesta completa con
/// excepciones ordenadas y DPM; aprobarla es firmar su digest.
pub fn op_corrientes(
    referencia: &Value,
    material: &Value,
    destino: &str,
) -> Result<commands::Edit> {
    let referencia: douno_corrientes::flujo::Referencia =
        serde_json::from_value(referencia.clone())?;
    let material: douno_corrientes::flujo::Material =
        serde_json::from_value(material.clone())?;
    let destino = match destino {
        "horizontal" => douno_corrientes::entrega::Destino::Horizontal,
        "vertical" => douno_corrientes::entrega::Destino::Vertical,
        "cuadrado" => douno_corrientes::entrega::Destino::Cuadrado,
        _ => return Err(err("Destino: horizontal, vertical o cuadrado")),
    };
    let propuesta = douno_corrientes::flujo::proponer_todo(
        &referencia,
        &material,
        destino,
        &douno_corrientes::geodesica::Pesos::default(),
        &douno_corrientes::flujo::Estado::default(),
    )
    .map_err(|e| err(format!("Sin propuesta de corrientes: {e}")))?;
    let payload = serde_json::to_value(&propuesta)?;
    let motivos = motivos_de("corrientes", &payload);
    Ok(commands::Edit::SetPrimitive {
        registro: Registro::nuevo(
            "corrientes:un-clic".into(),
            "corrientes".into(),
            None,
            None,
            payload,
            motivos,
        )?,
    })
}

/// Lee PCM f32le estéreo 48 kHz sin cabecera. El error es el motivo en
/// español (la vista previa lo eleva a error; el productor lo declara
/// abstención): vacío o no múltiplo de un fotograma estéreo no es
/// material medible.
fn leer_pcm_f32le(p: &Path, que: &str) -> std::result::Result<Vec<[f32; 2]>, String> {
    let bytes = fs::read(p).map_err(|e| format!("{que} ilegible ({}): {e}", p.display()))?;
    if bytes.is_empty() {
        return Err(format!("{que} vacío: sin muestras no hay nada que medir"));
    }
    if bytes.len() % 8 != 0 {
        return Err(format!(
            "{que} no es PCM f32le estéreo: {} bytes no son fotogramas de 8 bytes",
            bytes.len()
        ));
    }
    Ok(bytes
        .chunks_exact(8)
        .map(|c| {
            [
                f32::from_le_bytes(c[..4].try_into().unwrap()),
                f32::from_le_bytes(c[4..].try_into().unwrap()),
            ]
        })
        .collect())
}

/// Vista previa acotada de limpieza sobre PCM f32le estéreo 48 kHz
/// (≤30 s): ejecuta la cadena completa y devuelve antes/después con
/// motivos. No toca el journal ni el medio.
pub fn limpieza_preview(
    pcm_f32le: &Path,
    ruido_f32le: Option<&Path>,
    cleanup: &audio_cleanup::Cleanup,
    r: &Runner,
) -> Result<Value> {
    let x = leer_pcm_f32le(pcm_f32le, "audio de entrada").map_err(err)?;
    let ruido = ruido_f32le
        .map(|p| leer_pcm_f32le(p, "perfil de ruido"))
        .transpose()
        .map_err(err)?;
    let (_out, report) = audio_cleanup::clean(&x, ruido.as_deref(), cleanup, r)?;
    let payload = serde_json::to_value(cleanup)?;
    Ok(json!({
        "motivos": motivos_de("audio_cleanup", &payload),
        "report": report,
    }))
}

/// Nivel de hum (dBFS) a la frecuencia de red y sus armónicos, por
/// Goertzel sobre cada canal: amplitud estimada de cada armónico
/// (`2|X|/N`), potencia sumada entre armónicos y canales. `None` si no
/// hay energía en esas frecuencias. Es la medición antes/después que el
/// `report` de la cadena no trae (solo declara los notches aplicados).
fn nivel_hum_dbfs(x: &[[f32; 2]], mains_hz: f64, harmonics: usize) -> Option<f64> {
    if x.is_empty() {
        return None;
    }
    let n = x.len() as f64;
    let mut potencia = 0.0f64;
    for h in 1..=harmonics {
        let w = 2.0 * std::f64::consts::PI * mains_hz * h as f64 / 48_000.0;
        let (cw, sw) = (w.cos(), w.sin());
        for canal in 0..2 {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            // Rotación incremental: sin trigonometría por muestra.
            let (mut c, mut s) = (1.0f64, 0.0f64);
            for frame in x {
                let v = frame[canal] as f64;
                re += v * c;
                im -= v * s;
                let siguiente = c * cw - s * sw;
                s = s * cw + c * sw;
                c = siguiente;
            }
            let amplitud = 2.0 * (re * re + im * im).sqrt() / n;
            potencia += amplitud * amplitud / 2.0;
        }
    }
    let rms = (potencia / 2.0).sqrt();
    (rms > 0.0).then(|| 20.0 * rms.log10())
}

/// WAV PCM f32le estéreo 48 kHz (cabecera RIFF/fmt/fact/data de 56
/// bytes, el mismo contrato que escribe el resto de studio): las
/// muestras viajan exactas, sin cuantizar, y `corrientes-exportar` lo
/// acepta como contenedor decodificable.
fn wav_f32le(x: &[[f32; 2]]) -> Vec<u8> {
    let data = (x.len() * 8) as u32;
    let mut w = Vec::with_capacity(56 + data as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(data + 48).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&48_000u32.to_le_bytes());
    w.extend_from_slice(&384_000u32.to_le_bytes());
    w.extend_from_slice(&8u16.to_le_bytes());
    w.extend_from_slice(&32u16.to_le_bytes());
    w.extend_from_slice(b"fact");
    w.extend_from_slice(&4u32.to_le_bytes());
    w.extend_from_slice(&(x.len() as u32).to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data.to_le_bytes());
    for frame in x {
        for v in frame {
            w.extend_from_slice(&v.to_le_bytes());
        }
    }
    w
}

/// Ayuda en español del comando `primitivas-limpieza-escribir`.
pub const AYUDA_LIMPIEZA_ESCRIBIR: &str = "\
primitivas-limpieza-escribir — producir el audio limpio WAV de la entrega

Uso:
  douno-studio primitivas-limpieza-escribir PCM_F32LE RUIDO_O_- SALIDA_WAV [CLEANUP_JSON]
  douno-studio primitivas-limpieza-escribir --help

  PCM_F32LE     audio sucio: PCM f32le estéreo 48 kHz sin cabecera,
                hasta 30 s (la misma cota acotada del preview).
  RUIDO_O_-     perfil de solo ruido (mismo formato, 0,25–10 s) para la
                reducción espectral; «-» declara que no hay.
  SALIDA_WAV    WAV nuevo a escribir (nunca sobrescribe): PCM f32le
                estéreo 48 kHz, el audio limpio que corrientes-exportar
                exige como AUDIO_LIMPIO.
  CLEANUP_JSON  opcional: parámetros de la cadena (por defecto el
                preset de diálogo, como primitivas-limpieza-preview).

Corre la misma cadena que primitivas-limpieza-preview (de-click →
de-hum → reducción espectral con perfil → de-esser → gate/EQ/
compresor/limitador → normalización LUFS/true-peak) y escribe el
resultado. La salida es JSON: estado (escrito | abstencion), digest
sha256 del archivo producido, cadena y motivos aplicados, y
mediciones antes/después (LUFS, true-peak, RMS, DC, de-click, hum).
Entrada no medible —vacía, con NaN/infinitos, silencio sin medición
LUFS, perfil ausente o no medible, más de 30 s— es abstención con
motivos, sin archivo creado y salida con error. Sin IA: DSP clásico.
";

/// Productor de audio limpio: la misma cadena del preview, escrita a un
/// WAV nuevo que `corrientes-exportar` acepta. Devuelve el JSON en los
/// dos estados (`escrito`, `abstencion`); `Err` solo en errores
/// operativos de la salida (existente o no `.wav`). La abstención nunca
/// crea archivo y la escritura es atómica por staging junto al destino
/// con publicación sin sobrescribir (`hard_link`).
pub fn limpieza_escribir(
    pcm_f32le: &Path,
    ruido_f32le: Option<&Path>,
    salida_wav: &Path,
    cleanup: &audio_cleanup::Cleanup,
    r: &Runner,
) -> Result<Value> {
    if !salida_wav
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
    {
        return Err(err(
            "el audio limpio se produce como WAV; elige una ruta .wav",
        ));
    }
    if salida_wav.exists() {
        return Err(err(format!(
            "la salida ya existe y no se sobrescribe: {}",
            salida_wav.display()
        )));
    }
    let payload = serde_json::to_value(cleanup)?;
    let base = json!({
        "comando": "primitivas-limpieza-escribir",
        "entrada": pcm_f32le.display().to_string(),
        "perfil_ruido": ruido_f32le.map(|p| p.display().to_string()),
        "salida": salida_wav.display().to_string(),
        "motivos": motivos_de("audio_cleanup", &payload),
    });
    let abstencion = |motivos: Vec<String>| -> Value {
        let mut v = base.clone();
        v["estado"] = json!("abstencion");
        v["escrito"] = json!(false);
        v["motivos_abstencion"] = json!(motivos);
        v["sha256"] = Value::Null;
        v["report"] = Value::Null;
        v
    };

    // Calificación previa: todo lo no medible se abstiene con motivo
    // antes de correr la cadena, sin crear archivo.
    let mut motivos: Vec<String> = Vec::new();
    if let Err(e) = validar_cleanup(cleanup) {
        motivos.push(format!("parámetros de limpieza fuera de cotas: {e}"));
    }
    let x = match leer_pcm_f32le(pcm_f32le, "audio de entrada") {
        Ok(x) => Some(x),
        Err(m) => {
            motivos.push(m);
            None
        }
    };
    let ruido = match ruido_f32le {
        None => None,
        Some(p) => match leer_pcm_f32le(p, "perfil de ruido") {
            Ok(v) => Some(v),
            Err(m) => {
                motivos.push(m);
                None
            }
        },
    };
    if cleanup.noise_reduction_db.is_some() && ruido_f32le.is_none() {
        motivos.push(
            "la reducción espectral exige un perfil de solo ruido y se declaró «-»: no se inventa el perfil; pasa RUIDO o desactiva noise_reduction_db en CLEANUP_JSON"
                .into(),
        );
    }
    let no_finitas = |v: &[[f32; 2]]| {
        v.iter()
            .flatten()
            .filter(|s| !s.is_finite() || s.abs() > 16.0)
            .count()
    };
    if let Some(x) = &x {
        if x.len() > douno_audio_analysis::cleanup::MAX_FRAMES {
            motivos.push(format!(
                "entrada de {:.2} s: la cadena del preview está acotada a 30 s; trocea el material o usa la limpieza por streaming del journal",
                x.len() as f64 / 48_000.0
            ));
        }
        let malas = no_finitas(x);
        if malas > 0 {
            motivos.push(format!(
                "entrada no medible: {malas} muestra(s) NaN/infinitas o fuera de rango; no se limpia a ciegas"
            ));
        }
    }
    if let Some(ruido) = &ruido {
        if !(12_000..=480_000).contains(&ruido.len()) {
            motivos.push(format!(
                "perfil de ruido de {:.2} s fuera de la cota 0,25–10 s de la reducción espectral",
                ruido.len() as f64 / 48_000.0
            ));
        }
        let malas = no_finitas(ruido);
        if malas > 0 {
            motivos.push(format!(
                "perfil de ruido no medible: {malas} muestra(s) NaN/infinitas o fuera de rango"
            ));
        } else if ruido.iter().flatten().all(|s| *s == 0.0) {
            motivos.push(
                "perfil de ruido en silencio total: no calibra ninguna reducción espectral"
                    .into(),
            );
        }
    }
    if !motivos.is_empty() {
        return Ok(abstencion(motivos));
    }
    let x = x.expect("sin motivos la entrada leyó");

    // Medible en loudness: sin LUFS integrado no hay normalización que
    // garantizar ni audio que la entrega acepte (silencio total incluido).
    let antes = audio_loudness::measure(&x, r)?;
    if antes.integrated_lufs.is_none() || antes.true_peak_dbtp.is_none() {
        return Ok(abstencion(vec![format!(
            "entrada sin medición LUFS/true-peak (silencio o nivel bajo la puerta absoluta de -70 LUFS; pico de muestra {:?} dBFS): no hay audio limpio medible que producir",
            antes.sample_peak_dbfs
        )]));
    }

    let (out, report) = match audio_cleanup::clean(&x, ruido.as_deref(), cleanup, r) {
        Ok(v) => v,
        Err(e) => {
            return Ok(abstencion(vec![format!(
                "la cadena de limpieza se abstuvo sobre esta entrada: {e}"
            )]));
        }
    };
    if out.len() != x.len() || out.iter().flatten().any(|s| !s.is_finite()) {
        return Ok(abstencion(vec![
            "la cadena produjo salida no finita o de otra longitud: no se escribe".into(),
        ]));
    }

    // Escritura en staging junto al destino y publicación sin
    // sobrescribir; el digest se mide sobre el archivo publicado.
    let parent = salida_wav
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let staging = parent.join(format!(".limpieza-{}.wav", nonce()));
    fs::write(&staging, wav_f32le(&out))?;
    let publicado = fs::hard_link(&staging, salida_wav);
    let _ = fs::remove_file(&staging);
    publicado.map_err(|e| {
        err(format!(
            "no se pudo publicar {} sin sobrescribir: {e}",
            salida_wav.display()
        ))
    })?;
    let sha256 = hash(salida_wav)?;

    let (mains_hz, harmonics) = cleanup
        .dehum
        .as_ref()
        .map(|d| (d.mains_hz, d.harmonics))
        .unwrap_or((50.0, 4));
    let mut v = base;
    v["estado"] = json!("escrito");
    v["escrito"] = json!(true);
    v["motivos_abstencion"] = json!(Vec::<String>::new());
    v["sha256"] = json!(sha256);
    v["formato"] = json!({
        "contenedor": "wav",
        "codec": "pcm_f32le",
        "canales": 2,
        "sample_rate": 48_000,
        "muestras": out.len(),
        "duracion_s": out.len() as f64 / 48_000.0,
        "bytes": fs::metadata(salida_wav)?.len(),
    });
    v["cadena"] = json!(report.stages);
    v["hum"] = json!({
        "frecuencia_red_hz": mains_hz,
        "armonicos": harmonics,
        "antes_dbfs": nivel_hum_dbfs(&x, mains_hz, harmonics),
        "despues_dbfs": nivel_hum_dbfs(&out, mains_hz, harmonics),
    });
    v["report"] = serde_json::to_value(&report)?;
    Ok(v)
}

// ------------------------------------------------- aplicación del plan
// Aprobar un plan de estilo/corrientes no es solo journalarlo: al commit
// con digest los cortes se ejecutan, la LUT/grade queda como capa o look
// aplicado y la ganancia LUFS como ajuste de mezcla, todo en UNA
// transacción (undo restaura el hash exacto). Si algo no califica sobre
// el montaje actual, abstención con todos los motivos y nada parcial:
// la calificación se resuelve entera antes de mutar el documento.

pub const MEZCLA_KEY: &str = "_edit_mezcla_v1";
pub const PLANES_KEY: &str = "_edit_planes_aplicados_v1";
pub const ESTIRAMIENTO_KEY: &str = "_edit_estiramiento_v1";

/// Ajuste de mezcla journalado: la ganancia LUFS del plan aprobado. El
/// export la aplica sobre el master (antes de la limpieza aprobada, cuya
/// normalización final puede absorberla; el informe lo declara).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Mezcla {
    pub gain_db: f64,
    pub ceiling_dbtp: Option<f64>,
    /// Registro del plan que la fijó y su digest de aprobación.
    pub origen: String,
    pub digest: String,
}

pub fn mezcla(d: &migration::Document) -> Result<Option<Mezcla>> {
    let Some(v) = d.settings.get(MEZCLA_KEY) else { return Ok(None) };
    let m: Mezcla = serde_json::from_value(v.clone())?;
    if !m.gain_db.is_finite()
        || !(-24.0..=24.).contains(&m.gain_db)
        || m.ceiling_dbtp.is_some_and(|c| !(-24.0..=0.).contains(&c))
        || m.origen.is_empty()
        || !hex64(&m.digest)
    {
        return Err(err("Ajuste de mezcla journalado fuera de cotas"));
    }
    Ok(Some(m))
}

fn write_mezcla(d: &mut migration::Document, m: &Mezcla) -> Result<()> {
    d.settings
        .as_object_mut()
        .ok_or("Invalid document settings")?
        .insert(MEZCLA_KEY.into(), serde_json::to_value(m)?);
    Ok(())
}

/// Estiramiento τ journalado: la rampa tiempo de secuencia → tiempo de
/// fuente (muestras) que el plan de corrientes aplicó al escalar el
/// montaje. La geometría del documento ya vive en el dominio de salida
/// (timeline y `source_range` casan, como exige la validación); este
/// registro dice cómo volver a la fuente: el vídeo muestrea en τ(t) vía
/// registros `freeze_reverse` por clip y la mezcla journalada estira el
/// diálogo con WSOLA (`audio_stretch`) consumiendo τ(z) − τ(a) muestras
/// de fuente por clip. Sin este registro, un τ aplicado sería
/// indistinguible de un recorte: por eso viaja en la misma transacción
/// y se valida en cada replay.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Estiramiento {
    /// Nodos `(t, s)` de τ en muestras, desde `(0, 0)`.
    pub nodos: Vec<(u64, u64)>,
    /// Registro del plan que lo fijó y su digest de aprobación.
    pub origen: String,
    pub digest: String,
}

impl Estiramiento {
    /// Mapa WSOLA validado (rango seguro [0,5×, 2×] incluido).
    pub fn mapa(&self) -> Result<crate::audio_stretch::Mapa> {
        crate::audio_stretch::Mapa::nuevo(self.nodos.clone())
            .map_err(|e| err(format!("Estiramiento journalado inválido: {e}")))
    }
}

pub fn estiramiento(d: &migration::Document) -> Result<Option<Estiramiento>> {
    let Some(v) = d.settings.get(ESTIRAMIENTO_KEY) else { return Ok(None) };
    let e: Estiramiento = serde_json::from_value(v.clone())?;
    if e.origen.is_empty() || !hex64(&e.digest) {
        return Err(err("Estiramiento journalado fuera de cotas"));
    }
    let mapa = e.mapa()?;
    if mapa.es_identidad() || mapa.duracion_salida() as i64 != d.sequence.samples {
        return Err(err(
            "Estiramiento journalado no cubre la secuencia actual: deshaz su transacción en vez de editar sobre él",
        ));
    }
    Ok(Some(e))
}

fn write_estiramiento(d: &mut migration::Document, e: &Estiramiento) -> Result<()> {
    d.settings
        .as_object_mut()
        .ok_or("Invalid document settings")?
        .insert(ESTIRAMIENTO_KEY.into(), serde_json::to_value(e)?);
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct PlanAplicado {
    registro_id: String,
    digest: String,
    clase: String,
}

fn planes(d: &migration::Document) -> Result<Vec<PlanAplicado>> {
    let entries: Vec<PlanAplicado> = match d.settings.get(PLANES_KEY) {
        Some(v) => serde_json::from_value(v.clone())?,
        None => vec![],
    };
    if entries.len() > MAX_REGISTROS
        || entries.iter().any(|p| p.registro_id.is_empty() || !hex64(&p.digest))
    {
        return Err(err("Registro de planes aplicados fuera de presupuesto"));
    }
    Ok(entries)
}

/// Validación de mezcla/planes en cada transacción y replay.
pub fn validate_mezcla_planes(d: &migration::Document) -> Result<()> {
    mezcla(d)?;
    planes(d)?;
    estiramiento(d)?;
    Ok(())
}

fn item_de<'a>(d: &'a migration::Document, id: &str) -> Option<(&'a douno_core::project_v2::Track, &'a douno_core::project_v2::Item)> {
    d.sequence
        .tracks
        .iter()
        .find_map(|t| t.items.iter().find(|i| i.id == id).map(|i| (t, i)))
}

/// Items vinculados (diálogo) de un clip de vídeo.
fn vinculados(d: &migration::Document, id: &str) -> Vec<String> {
    let Some((_, item)) = item_de(d, id) else { return vec![] };
    let Some(group) = &item.linked_group else { return vec![] };
    d.sequence
        .tracks
        .iter()
        .flat_map(|t| &t.items)
        .filter(|i| i.id != id && i.linked_group.as_deref() == Some(group.as_str()))
        .map(|i| i.id.clone())
        .collect()
}

/// Chequeos comunes de calificación: nada que el plan no sepa mover en
/// silencio (títulos, transiciones previas, bloqueos, efectos, diálogo
/// suelto) puede estar en el camino.
fn chequeos_comunes(d: &migration::Document, afectados: &[String], motivos: &mut Vec<String>) {
    if d.sequence.tracks.iter().any(|t| t.role == Role::Graphics && !t.items.is_empty()) {
        motivos.push("hay títulos/gráficos en el montaje: el plan no los reubica; quítalos o reaprueba tras editarlos".into());
    }
    match crate::transitions::cuts(d) {
        Ok(cuts) if !cuts.is_empty() => {
            motivos.push("ya hay transiciones aprobadas entre clips: el plan no las compone; quítalas antes de aplicar".into())
        }
        Ok(_) => {}
        Err(e) => motivos.push(format!("transiciones ilegibles: {e}")),
    }
    let mut grupos: Vec<String> = Vec::new();
    for id in afectados {
        if let Some((_, item)) = item_de(d, id) {
            if item.locked {
                motivos.push(format!("clip {id} bloqueado: desbloquea en su propia transacción"));
            }
            if !item.effects.is_empty() {
                motivos.push(format!("clip {id} ya tiene efectos/color ({}): el plan no los pisa en silencio", item.effects.join(",")));
            }
            if let Some(g) = &item.linked_group {
                grupos.push(g.clone());
            }
            for vid in vinculados(d, id) {
                if let Some((_, v)) = item_de(d, &vid) {
                    if v.locked {
                        motivos.push(format!("diálogo vinculado {vid} bloqueado"));
                    }
                    if !v.effects.is_empty() {
                        motivos.push(format!("diálogo vinculado {vid} con efectos no adaptados"));
                    }
                }
            }
        }
    }
    for t in &d.sequence.tracks {
        if t.role != Role::Dialogue {
            continue;
        }
        for i in &t.items {
            let vinculado = i
                .linked_group
                .as_ref()
                .is_some_and(|g| grupos.contains(g));
            if !vinculado && !afectados.contains(&i.id) {
                motivos.push(format!("diálogo suelto {} no vinculado a los clips del plan: no se reubica en silencio", i.id));
            }
        }
    }
}

struct SegmentoResuelto {
    clip_id: String,
    start_frame: i64,
    frames: i64,
    source_in_samples: i64,
    source_samples: i64,
    reason: String,
    /// Transición gradual de entrada resuelta (puente con el segmento
    /// anterior), si el plan la pide y los handles califican.
    transicion: Option<douno_linear_render::dissolve::Spec>,
}

/// τ no identidad resuelto y calificado: mapa WSOLA validado y nueva
/// duración de la secuencia en frames exactos.
struct TauResuelto {
    mapa: crate::audio_stretch::Mapa,
    frames_nuevos: i64,
}

enum PlanResuelto {
    Estilo {
        proposal: douno_style_reference::Proposal,
        segmentos: Vec<SegmentoResuelto>,
        total_frames: i64,
    },
    Corrientes {
        propuesta: douno_corrientes::flujo::PropuestaCompleta,
        cortes_frame: Vec<i64>,
        /// Pista derivada de los cues del plan, si trae; se escribe en
        /// la misma transacción que los cortes/capa/mezcla.
        pista: Option<PistaSubtitulos>,
        reemplaza_pista: bool,
        /// `None` si τ es identidad; si no, la secuencia se escala al
        /// dominio de τ y el diálogo se estira con WSOLA en la mezcla.
        tau: Option<TauResuelto>,
    },
}

/// Frame de salida que corresponde a un frame del material bajo τ:
/// τ⁻¹ sobre la frontera de muestras del frame, redondeado al frame
/// más cercano (error ≤ ½ frame, declarado en el resumen del plan).
fn mapear_frame(
    mapa: &crate::audio_stretch::Mapa,
    profile: &douno_core::OutputProfile,
    frame: i64,
) -> i64 {
    let s = profile.samples_at(frame.max(0) as u64) as f64;
    let nodos = mapa.nodos();
    let i = nodos
        .partition_point(|n| (n.1 as f64) <= s)
        .saturating_sub(1)
        .min(nodos.len() - 2);
    let (a, b) = (nodos[i], nodos[i + 1]);
    let t = a.0 as f64 + (s - a.1 as f64) * (b.0 - a.0) as f64 / (b.1 - a.1) as f64;
    (t * profile.fps.num as f64 / (48000.0 * profile.fps.den as f64)).round() as i64
}

fn resolver_estilo(
    d: &migration::Document,
    proposal: douno_style_reference::Proposal,
) -> std::result::Result<PlanResuelto, Vec<String>> {
    let mut motivos: Vec<String> = Vec::new();
    if estiramiento(d).is_ok_and(|e| e.is_some()) {
        motivos.push("ya hay un estiramiento τ aplicado: la geometría vive en el dominio de salida y este plan la leería como fuente; deshaz la transacción de τ antes de aplicar otro plan".into());
    }
    let fps = d.sequence.profile.fps.num as f64 / d.sequence.profile.fps.den as f64;
    let frames_de = |s: f64| (s * fps).round() as i64;
    // Pista única: todos los segmentos y descartados viven en la misma
    // pista de vídeo y la agotan; otras pistas de vídeo, vacías.
    let mut pista: Option<String> = None;
    let mut afectados: Vec<String> = Vec::new();
    for id in proposal
        .segments
        .iter()
        .map(|s| &s.clip_id)
        .chain(&proposal.skipped_clip_ids)
    {
        afectados.push(id.clone());
        match item_de(d, id) {
            Some((t, _)) if t.role == Role::Video => match &pista {
                None => pista = Some(t.id.clone()),
                Some(p) if p != &t.id => {
                    motivos.push(format!("clip {id} está en otra pista de vídeo ({}) que el resto del plan ({p})", t.id))
                }
                _ => {}
            },
            Some(_) => motivos.push(format!("clip {id} del plan no es un item de vídeo")),
            None => motivos.push(format!("clip {id} del plan no existe en el montaje actual")),
        }
    }
    if afectados.len() != afectados.iter().collect::<std::collections::BTreeSet<_>>().len() {
        motivos.push("el plan repite clips entre segmentos y descartados".into());
    }
    let originales: std::collections::BTreeSet<&String> =
        proposal.original_clip_ids.iter().collect();
    let del_plan: std::collections::BTreeSet<&String> = afectados.iter().collect();
    if originales != del_plan {
        motivos.push("los clips del plan no coinciden con su montaje original declarado".into());
    }
    if let Some(p) = &pista {
        for t in &d.sequence.tracks {
            if t.role != Role::Video {
                continue;
            }
            if &t.id == p {
                for i in &t.items {
                    if !afectados.contains(&i.id) {
                        motivos.push(format!("clip {} de la pista no está en el plan: no se descarta en silencio", i.id));
                    }
                }
            } else if !t.items.is_empty() {
                motivos.push(format!("pista de vídeo {} con clips fuera del plan", t.id));
            }
        }
    }
    chequeos_comunes(d, &afectados, &mut motivos);
    // Música: solo el loop de secuencia completa desbloqueado sigue la
    // nueva duración; cualquier otra cosa se abstiene.
    for t in &d.sequence.tracks {
        if t.role != Role::Music {
            continue;
        }
        for i in &t.items {
            let full = i.timeline.start.ticks == 0
                && i.timeline.end_exclusive.ticks == d.sequence.frames
                && matches!(i.source, Source::Loop(_));
            if !full || i.locked {
                motivos.push(format!("música {} no es el loop desbloqueado de secuencia completa: no sigue la nueva duración en silencio", i.id));
            }
        }
    }
    // Orden: los segmentos deben seguir el orden de la pista (los
    // puentes de transición se atan a pares contiguos de la pista).
    if let Some(p) = &pista {
        if let Some(t) = d.sequence.tracks.iter().find(|t| &t.id == p) {
            let orden: Vec<&String> = t
                .items
                .iter()
                .map(|i| &i.id)
                .filter(|id| proposal.segments.iter().any(|s| &s.clip_id == *id))
                .collect();
            let del_plan: Vec<&String> =
                proposal.segments.iter().map(|s| &s.clip_id).collect();
            if orden != del_plan {
                motivos.push(
                    "los segmentos del plan no siguen el orden de la pista de vídeo".into(),
                );
            }
        }
    }
    // Geometría: segmentos contiguos desde 0, dentro del rango de fuente
    // ya colocado (sin inventar handles fuera de lo aprobado).
    let mut segmentos: Vec<SegmentoResuelto> = Vec::new();
    let mut cursor: i64 = 0;
    for (idx, s) in proposal.segments.iter().enumerate() {
        let start = frames_de(s.timeline_start_s);
        let frames = frames_de(s.source_out_s - s.source_in_s);
        if start != cursor {
            motivos.push(format!("segmento {} empieza en frame {start} y el plan acumulado va por {cursor}: hueco o solape", s.clip_id));
        }
        if frames < 1 {
            motivos.push(format!("segmento {} dura menos de un frame", s.clip_id));
        }
        // Transición gradual de entrada: se aplica como puente
        // aprobado en la misma transacción si los handles de fuente
        // existen de verdad; si no, abstención con el motivo exacto
        // (antes toda gradual se abstenía sin mirar handles).
        let mut transicion = None;
        if s.transition_in != douno_style_reference::TransitionKind::Cut {
            let dur = frames_de(s.transition_duration_s);
            if idx == 0 {
                motivos.push(format!(
                    "segmento {} pide transición gradual de entrada sin clip anterior: no hay puente que crear",
                    s.clip_id
                ));
            } else if !(2..=600).contains(&dur) {
                motivos.push(format!(
                    "segmento {} pide transición gradual de {dur} frames fuera de 2..=600",
                    s.clip_id
                ));
            } else {
                let spec = douno_linear_render::dissolve::Spec {
                    kind: match s.transition_in {
                        douno_style_reference::TransitionKind::Dissolve => {
                            douno_linear_render::dissolve::Kind::Dissolve
                        }
                        _ => douno_linear_render::dissolve::Kind::Black,
                    },
                    duration: dur as u32,
                    ..Default::default()
                };
                let (tail, head) = spec.handles();
                let prev = segmentos.last().unwrap();
                let cut = cursor.max(0) as u64;
                let post = d.sequence.profile.samples_at(cut + tail) as i64
                    - d.sequence.profile.samples_at(cut) as i64;
                let pre = d.sequence.profile.samples_at(cut) as i64
                    - d.sequence.profile.samples_at(cut.saturating_sub(head)) as i64;
                let mut ok = true;
                if head as i64 > prev.frames || tail as i64 > frames {
                    motivos.push(format!(
                        "transición de {dur} frames entre {} y {} se solapa con el corte vecino (segmentos de {} y {frames} frames)",
                        prev.clip_id, s.clip_id, prev.frames
                    ));
                    ok = false;
                }
                // Handles de fuente: cola del saliente más allá de su
                // corte y cabeza del entrante antes del suyo, contra
                // la duración verificada del activo.
                let handle_ok = |clip: &str, necesita: i64, desde_inicio: bool| -> bool {
                    let Some((_, item)) = item_de(d, clip) else { return false };
                    let Source::Media(sha) = &item.source else { return false };
                    let Some(disponible) =
                        d.sequence.assets.get(sha).and_then(|a| a.available_samples)
                    else {
                        return false;
                    };
                    if desde_inicio {
                        item.source_range.start.ticks + necesita <= disponible
                    } else {
                        necesita <= disponible
                    }
                };
                let prev_out = {
                    let (_, item) = item_de(d, &prev.clip_id).unwrap();
                    item.source_range.start.ticks + prev.source_in_samples + prev.source_samples
                };
                if !handle_ok(&prev.clip_id, prev_out + post, false) {
                    motivos.push(format!(
                        "transición entre {} y {}: al saliente le faltan handles de cola ({post} muestras más allá del corte no verificadas)",
                        prev.clip_id, s.clip_id
                    ));
                    ok = false;
                }
                let in_start = {
                    let (_, item) = item_de(d, &s.clip_id).unwrap();
                    item.source_range.start.ticks + (s.source_in_s * 48000.).round() as i64
                };
                if in_start < pre {
                    motivos.push(format!(
                        "transición entre {} y {}: al entrante le faltan handles de cabeza (empieza en la muestra {in_start} de su fuente y el puente pide {pre})",
                        prev.clip_id, s.clip_id
                    ));
                    ok = false;
                }
                if ok {
                    transicion = Some(spec);
                }
            }
        }
        let source_in = (s.source_in_s * 48000.).round() as i64;
        let source_samples = (d.sequence.profile.samples_at((cursor + frames).max(0) as u64)
            as i64)
            - (d.sequence.profile.samples_at(cursor.max(0) as u64) as i64);
        if let Some((_, item)) = item_de(d, &s.clip_id) {
            let disponible = item.source_range.end_exclusive.ticks - item.source_range.start.ticks;
            if source_in < 0 || source_in + source_samples > disponible {
                motivos.push(format!(
                    "segmento {} pide fuente [{:.2}, {:.2}) s y el clip colocado solo ofrece {:.2} s desde su inicio",
                    s.clip_id, s.source_in_s, s.source_out_s, disponible as f64 / 48000.
                ));
            }
        }
        segmentos.push(SegmentoResuelto {
            clip_id: s.clip_id.clone(),
            start_frame: cursor,
            frames,
            source_in_samples: source_in,
            source_samples,
            reason: s.reason.clone(),
            transicion,
        });
        cursor += frames.max(0);
    }
    if cursor < 1 {
        motivos.push("el plan deja la secuencia vacía".into());
    }
    // LUT y audio.
    let lut = &proposal.color.lut;
    if !(2..=9).contains(&lut.size)
        || lut.entries.len() != lut.size.pow(3)
        || lut.entries.iter().flatten().any(|v| !v.is_finite() || !(0.0..=1.).contains(v))
        || !(0.0..=1.).contains(&proposal.color.intensity)
    {
        motivos.push("LUT de paleta fuera del presupuesto inline (2³..9³, valores 0..1, intensidad 0..1)".into());
    }
    if !proposal.audio.gain_db.is_finite() || !(-24.0..=24.).contains(&proposal.audio.gain_db) {
        motivos.push(format!("ganancia LUFS {:.2} dB fuera de ±24 dB", proposal.audio.gain_db));
    }
    if !(-24.0..=0.).contains(&proposal.audio.limiter_ceiling_dbfs) {
        motivos.push("techo de limitador fuera de cotas".into());
    }
    // Compresión sugerida: se aplica como cadena DSP aprobada en la
    // misma transacción si la propuesta declara umbral (propuestas
    // anteriores a ese campo se abstienen, como antes) y si no pisa
    // una limpieza ya aprobada por la persona.
    if proposal.audio.compression_ratio > 1.0001 {
        match proposal.audio.compression_threshold_dbfs {
            None => motivos.push(format!(
                "el plan sugiere compresión {:.2}:1 sin umbral declarado (propuesta anterior al campo de umbral); regenera el plan o aprueba la cadena DSP de limpieza",
                proposal.audio.compression_ratio
            )),
            Some(t) if !(-60.0..=0.).contains(&t)
                || !(1.0..=20.).contains(&proposal.audio.compression_ratio) =>
            {
                motivos.push(format!(
                    "compresión {:.2}:1 con umbral {t:.1} dBFS fuera de cotas",
                    proposal.audio.compression_ratio
                ))
            }
            Some(_) => {
                if read(d).is_ok_and(|regs| {
                    regs.iter().any(|r| r.clase == "audio_cleanup")
                }) {
                    motivos.push(
                        "ya hay una limpieza de audio aprobada: el plan no la pisa con su compresión; quítala en su propia transacción".into(),
                    );
                }
            }
        }
    }
    // Pista de subtítulos: el plan de estilo no la reubica; si la nueva
    // duración la deja fuera de la secuencia, abstención precisa en
    // vez de recortarla o dejarla colgando en silencio.
    if cursor >= 1 {
        if let Ok(Some(guardada)) = pista_subtitulos(d) {
            if let Ok(samples) = d.sequence.profile.checked_samples_at(cursor as u64) {
                if guardada.pista.cues.iter().any(|c| c.fin as i64 > samples) {
                    motivos.push(format!(
                        "la pista de subtítulos ({} cues) supera la nueva duración del plan ({} muestras): quítala o reapruébala en su propia transacción",
                        guardada.pista.cues.len(),
                        samples
                    ));
                }
            }
        }
    }
    // Presupuesto de registros: plan + transiciones + compresión.
    let nuevos = 1
        + segmentos.iter().filter(|s| s.transicion.is_some()).count()
        + usize::from(proposal.audio.compression_ratio > 1.0001);
    if read(d).is_ok_and(|regs| regs.len() + nuevos > MAX_REGISTROS) {
        motivos.push("presupuesto de primitivas: el plan con sus transiciones/compresión supera 64 registros".into());
    }
    if motivos.is_empty() {
        Ok(PlanResuelto::Estilo { proposal, segmentos, total_frames: cursor })
    } else {
        Err(motivos)
    }
}

fn resolver_corrientes(
    d: &migration::Document,
    propuesta: douno_corrientes::flujo::PropuestaCompleta,
) -> std::result::Result<PlanResuelto, Vec<String>> {
    use douno_corrientes::CorrienteId;
    let mut motivos: Vec<String> = Vec::new();
    let plan = &propuesta.geodesica.datos;
    if plan.inicio != 0 || plan.fin as i64 != d.sequence.samples {
        motivos.push(format!(
            "el plan de cortes cubre muestras [{}, {}) y la secuencia tiene {}: plan sobre otro material",
            plan.inicio, plan.fin, d.sequence.samples
        ));
    }
    // τ no identidad ya no se abstiene por sistema: si la velocidad
    // local está en el rango seguro WSOLA [0,5×, 2×] y la nueva
    // duración cae en frame exacto, la secuencia se escala al dominio
    // de τ, el vídeo muestrea en τ(t) (freeze_reverse por clip) y la
    // mezcla journalada estira el diálogo con WSOLA sin truncarlo.
    // Fuera de rango o sin frame exacto, abstención con la razón precisa.
    let mut tau: Option<TauResuelto> = None;
    let mapa_tau = &propuesta.tiempo_propio.datos;
    if estiramiento(d).is_ok_and(|e| e.is_some()) {
        motivos.push("ya hay un estiramiento τ aplicado: la geometría vive en el dominio de salida y este plan la leería como fuente; deshaz la transacción de τ antes de aplicar otro plan".into());
    } else if !mapa_tau.nodos().iter().all(|n| n.t == n.s) {
        let nodos: Vec<(u64, u64)> = mapa_tau.nodos().iter().map(|n| (n.t, n.s)).collect();
        if nodos.first() != Some(&(0, 0)) || mapa_tau.tiempo_propio_total() != plan.fin {
            motivos.push(format!(
                "τ(t) recorre {} muestras de fuente desde {:?} y el material tiene {}: mapa sobre otro material",
                mapa_tau.tiempo_propio_total(),
                nodos.first(),
                plan.fin
            ));
        } else {
            match crate::audio_stretch::Mapa::nuevo(nodos) {
                Err(e) => motivos.push(format!(
                    "τ(t) no es identidad y no califica para time-stretch: {e}"
                )),
                Ok(mapa) => {
                    let (num, den) = (
                        d.sequence.profile.fps.num as u128,
                        d.sequence.profile.fps.den as u128,
                    );
                    let salida = mapa.duracion_salida() as u128;
                    if (salida * num) % (48000 * den) != 0 {
                        motivos.push(format!(
                            "τ(t) deja la secuencia en {} muestras, que no cae en frame exacto a {} fps; ajusta la duración de referencia",
                            mapa.duracion_salida(),
                            num as f64 / den as f64
                        ));
                    } else {
                        let frames_nuevos = (salida * num / (48000 * den)) as i64;
                        if frames_nuevos < 1 {
                            motivos.push("τ(t) deja la secuencia vacía".into());
                        } else {
                            tau = Some(TauResuelto { mapa, frames_nuevos });
                        }
                    }
                }
            }
        }
    }
    // Cues: ya hay pista de subtítulos en el documento, así que el plan
    // los aplica en su misma transacción. Solo se abstiene si los cues
    // no califican como pista exacta (fuera de la secuencia, solapados
    // o fuera de presupuesto): nada se recorta ni se reescribe.
    let pista_plan = if propuesta.subtitulos.datos.is_empty() {
        None
    } else {
        let derivada = pista_de_corrientes(&propuesta.subtitulos.datos);
        if propuesta
            .subtitulos
            .datos
            .iter()
            .any(|cue| !cue.cps.is_finite() || cue.cps < 0.0)
        {
            motivos.push("cues del plan con CPS no finito".into());
        }
        if propuesta
            .subtitulos
            .datos
            .windows(2)
            .any(|par| par[0].fin > par[1].inicio)
        {
            motivos.push("cues del plan solapados: la pista del plan no los reordena ni recorta en silencio".into());
        }
        if let Err(e) = validar_pista(&derivada) {
            motivos.push(format!("cues del plan no forman una pista válida: {e}"));
        }
        // Los cues viven en el dominio de salida: con τ no identidad la
        // secuencia efectiva es la escalada, no la del material.
        let muestras_efectivas = tau.as_ref().map_or(d.sequence.samples, |tau| {
            d.sequence.profile.samples_at(tau.frames_nuevos.max(0) as u64) as i64
        });
        if let Some(cue) = derivada.cues.iter().find(|c| c.fin as i64 > muestras_efectivas) {
            motivos.push(format!(
                "cue del plan [{}, {}) fuera de la secuencia efectiva ({} muestras): no se recorta en silencio",
                cue.inicio, cue.fin, muestras_efectivas
            ));
        }
        Some(derivada)
    };
    let reemplaza_pista = pista_plan.is_some()
        && matches!(pista_subtitulos(d), Ok(Some(_)));
    for e in &propuesta.excepciones {
        if matches!(
            e.corriente,
            CorrienteId::Iris | CorrienteId::Sonido | CorrienteId::TiempoPropio | CorrienteId::Subtitulos
        ) {
            motivos.push(format!("excepción {:?}: {}", e.corriente, e.descripcion));
        }
    }
    let sonido = &propuesta.sonido.datos;
    if sonido.lufs_resultante.is_none() {
        motivos.push("sin medición de loudness: no hay ganancia que aplicar".into());
    }
    if sonido.quitar_dc.iter().any(|v| v.abs() > 1e-4) {
        motivos.push(format!("el plan pide retirar DC {:?}: no hay etapa de DC en la mezcla journalada", sonido.quitar_dc));
    }
    if !sonido.ganancia_db.is_finite() || !(-24.0..=24.).contains(&sonido.ganancia_db) {
        motivos.push(format!("ganancia de sonido {:.2} dB fuera de ±24 dB", sonido.ganancia_db));
    }
    let grade = propuesta.iris.datos.grade;
    if grade.contrast != 1. || grade.saturation != 1. || grade.balance.iter().any(|v| !v.is_finite() || !(0.05..=8.).contains(v)) {
        motivos.push("grade Iris no representable exactamente como matriz diagonal (contraste/saturación ≠ 1 o balance fuera de cotas)".into());
    }
    let (w, h) = (d.sequence.profile.width, d.sequence.profile.height);
    let aspecto_ok = match propuesta.entrega.datos.destino {
        douno_corrientes::entrega::Destino::Horizontal => w > h,
        douno_corrientes::entrega::Destino::Vertical => h > w,
        douno_corrientes::entrega::Destino::Cuadrado => w == h,
    };
    if !aspecto_ok {
        motivos.push(format!(
            "destino {:?} no coincide con el aspecto de la secuencia ({w}x{h}): cambia el perfil en su propia transacción",
            propuesta.entrega.datos.destino
        ));
    }
    // Pista principal única con clips; cortes sobre frame exacto dentro
    // de un clip o sobre un corte ya existente.
    let con_clips: Vec<&douno_core::project_v2::Track> = d
        .sequence
        .tracks
        .iter()
        .filter(|t| t.role == Role::Video && !t.items.is_empty())
        .collect();
    if con_clips.len() != 1 {
        motivos.push(format!("se exige una única pista de vídeo con clips y hay {}", con_clips.len()));
    }
    let afectados: Vec<String> = con_clips
        .first()
        .map(|t| t.items.iter().map(|i| i.id.clone()).collect())
        .unwrap_or_default();
    chequeos_comunes(d, &afectados, &mut motivos);
    let (num, den) = (d.sequence.profile.fps.num as u64, d.sequence.profile.fps.den as u64);
    let mut cortes_frame: Vec<i64> = Vec::new();
    for c in &plan.cortes {
        let numerador = c.muestra * num;
        let denominador = 48000 * den;
        if numerador % denominador != 0 {
            motivos.push(format!("corte en muestra {} no cae en frame exacto a {} fps", c.muestra, num as f64 / den as f64));
            continue;
        }
        let frame = (numerador / denominador) as i64;
        if frame <= 0 || frame >= d.sequence.frames {
            motivos.push(format!("corte en frame {frame} fuera de la secuencia"));
            continue;
        }
        if cortes_frame.last().is_some_and(|&prev| frame <= prev) {
            motivos.push("cortes no estrictamente crecientes".into());
        }
        let dentro = con_clips.first().is_some_and(|t| {
            t.items.iter().any(|i| {
                i.timeline.start.ticks <= frame && frame <= i.timeline.end_exclusive.ticks
            })
        });
        if !dentro {
            motivos.push(format!("corte en frame {frame} cae en un hueco de la pista"));
        }
        cortes_frame.push(frame);
    }
    if let Some(tau) = &tau {
        // Escalar la geometría no debe colapsar clips, pisar registros
        // de clip ya aprobados (sus keyframes viven en frames del
        // material), exceder la fuente verificada ni dejar la música
        // fuera de su contrato de loop de secuencia completa.
        let profile = &d.sequence.profile;
        let registros = read(d).unwrap_or_default();
        for id in &afectados {
            if registros.iter().any(|r| r.item.as_deref() == Some(id.as_str())) {
                motivos.push(format!(
                    "clip {id} ya tiene primitivas aprobadas en frames del material: escalar con τ las desalinearia; quítalas en su propia transacción"
                ));
            }
        }
        if crate::timeline_color::read(d).is_ok_and(|capas| !capas.is_empty()) {
            motivos.push("ya hay capas de ajuste de color en frames del material: τ no las reubica en silencio; quítalas antes de aplicar".into());
        }
        for t in &d.sequence.tracks {
            if t.role == Role::Music {
                for i in &t.items {
                    let full = i.timeline.start.ticks == 0
                        && i.timeline.end_exclusive.ticks == d.sequence.frames
                        && matches!(i.source, Source::Loop(_));
                    if !full || i.locked {
                        motivos.push(format!("música {} no es el loop desbloqueado de secuencia completa: no sigue la nueva duración de τ en silencio", i.id));
                    }
                }
                continue;
            }
            if t.role == Role::Graphics {
                continue;
            }
            let mut prev_end = 0i64;
            for i in &t.items {
                let start = mapear_frame(&tau.mapa, profile, i.timeline.start.ticks);
                let end = mapear_frame(&tau.mapa, profile, i.timeline.end_exclusive.ticks);
                if end <= start {
                    motivos.push(format!(
                        "τ colapsa el clip {} (frames {}..{} → {start}..{end}): demasiado corto para la velocidad pedida",
                        i.id, i.timeline.start.ticks, i.timeline.end_exclusive.ticks
                    ));
                    continue;
                }
                if start < prev_end {
                    motivos.push(format!(
                        "τ solapa el clip {} con el anterior al redondear fronteras a frame",
                        i.id
                    ));
                }
                prev_end = end;
                // source_range conserva su inicio de fuente y pasa a
                // durar el span de salida (invariante del documento):
                // si eso excede la fuente verificada, el documento no
                // puede representar la cámara lenta y se abstiene.
                let span_salida =
                    profile.samples_at(end as u64) as i64 - profile.samples_at(start as u64) as i64;
                if let Source::Media(sha) = &i.source {
                    if let Some(disponible) =
                        d.sequence.assets.get(sha).and_then(|a| a.available_samples)
                    {
                        if i.source_range.start.ticks + span_salida > disponible {
                            motivos.push(format!(
                                "τ deja el clip {} en {span_salida} muestras desde su inicio de fuente {} y el activo solo verifica {disponible}: la cámara lenta excede la fuente representable",
                                i.id, i.source_range.start.ticks
                            ));
                        }
                    }
                }
                if t.role == Role::Dialogue {
                    let consumida = (tau.mapa.fuente_en(profile.samples_at(end as u64))
                        - tau.mapa.fuente_en(profile.samples_at(start as u64)))
                    .round() as i64;
                    if span_salida < crate::audio_stretch::MIN_MUESTRAS as i64
                        || consumida < crate::audio_stretch::MIN_MUESTRAS as i64
                    {
                        motivos.push(format!(
                            "diálogo {} quedaría en {span_salida} muestras de salida consumiendo {consumida} de fuente, bajo el mínimo WSOLA de {}",
                            i.id,
                            crate::audio_stretch::MIN_MUESTRAS
                        ));
                    }
                }
            }
        }
        // Presupuesto: plan + un freeze_reverse por clip de vídeo tras
        // los cortes (cada corte interior añade un clip).
        let splits = cortes_frame
            .iter()
            .filter(|&&f| {
                con_clips.first().is_some_and(|t| {
                    t.items
                        .iter()
                        .any(|i| i.timeline.start.ticks < f && f < i.timeline.end_exclusive.ticks)
                })
            })
            .count();
        if registros.len() + 1 + afectados.len() + splits > MAX_REGISTROS {
            motivos.push("presupuesto de primitivas: el plan con τ y su freeze_reverse por clip supera 64 registros".into());
        }
    }
    if motivos.is_empty() {
        Ok(PlanResuelto::Corrientes {
            propuesta,
            cortes_frame,
            pista: pista_plan,
            reemplaza_pista,
            tau,
        })
    } else {
        Err(motivos)
    }
}

fn resolver(
    d: &migration::Document,
    r: &Registro,
) -> std::result::Result<PlanResuelto, Vec<String>> {
    match r.clase.as_str() {
        "style_reference" => {
            let proposal: douno_style_reference::Proposal =
                serde_json::from_value(r.payload.clone())
                    .map_err(|e| vec![format!("propuesta ilegible: {e}")])?;
            resolver_estilo(d, proposal)
        }
        "corrientes" => {
            let propuesta: douno_corrientes::flujo::PropuestaCompleta =
                serde_json::from_value(r.payload.clone())
                    .map_err(|e| vec![format!("propuesta ilegible: {e}")])?;
            resolver_corrientes(d, propuesta)
        }
        otra => Err(vec![format!(
            "la clase {otra} no es un plan aplicable de estilo/corrientes"
        )]),
    }
}

fn resumen_plan(plan: &PlanResuelto) -> Value {
    match plan {
        PlanResuelto::Estilo { proposal, segmentos, total_frames } => json!({
            "cortes": segmentos.iter().map(|s| json!({
                "clip": s.clip_id, "desde_frame": s.start_frame, "frames": s.frames,
                "motivo": s.reason,
            })).collect::<Vec<_>>(),
            "descartados": proposal.skipped_clip_ids,
            "total_frames": total_frames,
            "lut": {"size": proposal.color.lut.size, "intensity": proposal.color.intensity,
                    "motivo": proposal.color.reason},
            "ganancia_db": proposal.audio.gain_db,
            "techo_dbtp": proposal.audio.limiter_ceiling_dbfs,
            "motivo_audio": proposal.audio.reason,
            "transiciones": segmentos.windows(2).filter_map(|par| {
                par[1].transicion.map(|spec| json!({
                    "desde": par[0].clip_id, "hacia": par[1].clip_id,
                    "kind": format!("{:?}", spec.kind),
                    "duracion_frames": spec.duration,
                }))
            }).collect::<Vec<_>>(),
            "compresion": if proposal.audio.compression_ratio > 1.0001 {
                json!({
                    "ratio": proposal.audio.compression_ratio,
                    "umbral_dbfs": proposal.audio.compression_threshold_dbfs,
                })
            } else {
                Value::Null
            },
        }),
        PlanResuelto::Corrientes { propuesta, cortes_frame, pista, reemplaza_pista, tau } => json!({
            "cortes_frame": cortes_frame,
            "grade_balance": propuesta.iris.datos.grade.balance,
            "distancia_paleta": [propuesta.iris.datos.distancia_antes, propuesta.iris.datos.distancia_despues],
            "ganancia_db": propuesta.sonido.datos.ganancia_db,
            "lufs_resultante": propuesta.sonido.datos.lufs_resultante,
            "subtitulos": {
                "cues": pista.as_ref().map_or(0, |p| p.cues.len()),
                "reemplaza_pista_previa": reemplaza_pista,
                "motivo": propuesta.subtitulos.explicacion,
            },
            "tau": tau.as_ref().map(|tau| json!({
                "velocidad_media": tau.mapa.velocidad_media(),
                "muestras_fuente": tau.mapa.duracion_fuente(),
                "muestras_salida": tau.mapa.duracion_salida(),
                "frames_nuevos": tau.frames_nuevos,
                "metodo": "WSOLA determinista (granos 1024, salto 256) en la mezcla journalada; vídeo muestreado en τ(t) por freeze_reverse",
                "rango_seguro": [0.5, 2.0],
                "redondeo_fronteras": "≤½ frame al escalar fronteras de clip",
            })),
            "resumen": propuesta.resumen(),
        }),
    }
}

/// Ejecuta el plan aprobado sobre el documento (una sola transacción del
/// journal vía `Edit::ApplyPrimitivePlan`). Abstención total si no
/// califica: se resuelve antes de tocar nada.
pub(crate) fn aplicar_plan(d: &mut migration::Document, r: &Registro) -> Result<()> {
    validar(d, r, true)?;
    if planes(d)?.iter().any(|p| p.registro_id == r.id) {
        return Err(err("Este plan ya está aplicado; deshaz su transacción (undo) antes de reaplicar"));
    }
    let plan = resolver(d, r).map_err(|motivos| {
        err(format!(
            "Abstención: el plan no califica sobre el montaje actual y no se publica nada parcial:\n- {}",
            motivos.join("\n- ")
        ))
    })?;
    let (gain_db, ceiling) = match &plan {
        PlanResuelto::Estilo { proposal, segmentos, total_frames } => {
            // LUT con la intensidad horneada por entrada (la interpolación
            // trilineal es lineal: equivale a aplicar y mezclar).
            let lut = &proposal.color.lut;
            let n = lut.size;
            let entries: Vec<[f32; 3]> = lut
                .entries
                .iter()
                .enumerate()
                .map(|(idx, e)| {
                    let identidad = [
                        (idx % n) as f64 / (n - 1) as f64,
                        ((idx / n) % n) as f64 / (n - 1) as f64,
                        (idx / (n * n)) as f64 / (n - 1) as f64,
                    ];
                    std::array::from_fn(|ch| {
                        (identidad[ch]
                            + proposal.color.intensity * (e[ch] as f64 - identidad[ch]))
                            .clamp(0., 1.) as f32
                    })
                })
                .collect();
            let cube = douno_style_reference::Lut3d { size: n, entries }
                .to_cube(&format!("estilo:{}", proposal.profile_name));
            let program = douno_linear_render::color_program::Program::Sdr {
                nodes: vec![],
                output: 0,
                lut_cube: Some(cube),
            };
            for s in segmentos {
                program.compile(s.frames as u64)?;
                let vinculados = vinculados(d, &s.clip_id);
                let (source_sha, src_start) = {
                    let (_, item) = item_de(d, &s.clip_id).ok_or("clip del plan desaparecido")?;
                    let Source::Media(sha) = &item.source else {
                        return Err(err("el clip del plan no tiene fuente de medio"));
                    };
                    (sha.clone(), item.source_range.start.ticks)
                };
                for id in std::iter::once(&s.clip_id).chain(&vinculados) {
                    for t in &mut d.sequence.tracks {
                        for item in &mut t.items {
                            if &item.id == id {
                                item.timeline.start.ticks = s.start_frame;
                                item.timeline.end_exclusive.ticks = s.start_frame + s.frames;
                                item.source_range.start.ticks = src_start + s.source_in_samples;
                                item.source_range.end_exclusive.ticks =
                                    src_start + s.source_in_samples + s.source_samples;
                            }
                        }
                    }
                }
                // Look aplicado: programa de color con la LUT sobre el clip.
                let op = commands::Edit::SetColorProgram {
                    id: s.clip_id.clone(),
                    source_sha256: source_sha,
                    program: program.clone(),
                };
                let parameters = serde_json::to_value(&op)?;
                let fx = format!("color:{}", s.clip_id);
                d.effects.insert(
                    fx.clone(),
                    migration::Effect {
                        owner: s.clip_id.clone(),
                        domain: "color_program_v1".into(),
                        digest: key(&parameters)?,
                        parameters,
                    },
                );
                for t in &mut d.sequence.tracks {
                    for item in &mut t.items {
                        if item.id == s.clip_id && !item.effects.contains(&fx) {
                            item.effects.push(fx.clone());
                        }
                    }
                }
            }
            // Descartados fuera, con su diálogo vinculado.
            let mut quitar: Vec<String> = Vec::new();
            for id in &proposal.skipped_clip_ids {
                quitar.push(id.clone());
                quitar.extend(vinculados(d, id));
            }
            for t in &mut d.sequence.tracks {
                t.items.retain(|i| !quitar.contains(&i.id));
            }
            // La música loop sigue la nueva duración.
            let samples = d.sequence.profile.checked_samples_at(*total_frames as u64)?;
            for t in &mut d.sequence.tracks {
                if t.role == Role::Music {
                    for i in &mut t.items {
                        i.timeline.end_exclusive.ticks = *total_frames;
                        i.source_range.end_exclusive.ticks = samples;
                    }
                }
            }
            d.sequence.frames = *total_frames;
            d.sequence.samples = samples;
            // Transiciones graduales del plan como puentes aprobados
            // (registro transition por par, misma transacción).
            for par in segmentos.windows(2) {
                let Some(spec) = par[1].transicion else { continue };
                let (a, b) = (&par[0].clip_id, &par[1].clip_id);
                let sha = {
                    let (_, item) = item_de(d, a).ok_or("clip de transición desaparecido")?;
                    let Source::Media(sha) = &item.source else {
                        return Err(err("el clip de transición no tiene fuente de medio"));
                    };
                    sha.clone()
                };
                let registro = Registro::nuevo(
                    format!("transicion:{}:{a}", r.id),
                    "transition".into(),
                    Some(a.clone()),
                    Some(sha),
                    json!({"a": a, "b": b, "spec": spec}),
                    vec![format!(
                        "transición gradual del plan de estilo: {:?} de {} frames entre {a} y {b}, handles de fuente verificados",
                        spec.kind, spec.duration
                    )],
                )?;
                set(d, &registro)?;
            }
            // Compresión sugerida como cadena DSP aprobada (compresor
            // con el umbral declarado + limitador del plan).
            if proposal.audio.compression_ratio > 1.0001 {
                let umbral = proposal.audio.compression_threshold_dbfs.unwrap_or(-18.);
                let cleanup = audio_cleanup::Cleanup {
                    dsp: audio_dsp::Settings {
                        compressor: audio_dsp::Compressor {
                            enabled: true,
                            threshold_db: umbral,
                            ratio: proposal.audio.compression_ratio,
                            ..Default::default()
                        },
                        limiter: audio_dsp::Limiter {
                            enabled: true,
                            ceiling_db: proposal.audio.limiter_ceiling_dbfs,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    ceiling_dbtp: proposal.audio.limiter_ceiling_dbfs,
                    ..Default::default()
                };
                let mut motivos = vec![format!(
                    "compresión del plan de estilo {:.2}:1 con umbral declarado {umbral:.1} dBFS; limitador a {:.1} dBFS",
                    proposal.audio.compression_ratio,
                    proposal.audio.limiter_ceiling_dbfs
                )];
                if proposal.audio.reason.chars().count() <= MAX_MOTIVO_CHARS {
                    motivos.push(proposal.audio.reason.clone());
                }
                let registro = Registro::nuevo(
                    format!("limpieza:plan:{}", r.id),
                    "audio_cleanup".into(),
                    None,
                    None,
                    serde_json::to_value(&cleanup)?,
                    motivos,
                )?;
                set(d, &registro)?;
            }
            (proposal.audio.gain_db, Some(proposal.audio.limiter_ceiling_dbfs))
        }
        PlanResuelto::Corrientes { propuesta, cortes_frame, pista, tau, .. } => {
            // Cues del plan como pista del documento, en esta misma
            // transacción, citados por el registro/digest del plan. La
            // pista importada anterior queda sustituida (su registro
            // sale con ella; undo restaura ambos exactos).
            if let Some(pista) = pista {
                let mut entries = read(d)?;
                entries.retain(|e| e.clase != "subtitle_track");
                write(d, entries)?;
                write_pista(
                    d,
                    &PistaGuardada {
                        pista: pista.clone(),
                        origen: r.id.clone(),
                        digest: r.digest.clone(),
                    },
                )?;
            }
            // Cortes de atrás hacia adelante: cada split deja intactos los
            // frames anteriores. Sobre un corte ya existente no se duplica.
            for &frame in cortes_frame.iter().rev() {
                let Some((_, item)) = d
                    .sequence
                    .tracks
                    .iter()
                    .filter(|t| t.role == Role::Video)
                    .flat_map(|t| t.items.iter().map(move |i| (t, i)))
                    .find(|(_, i)| {
                        i.timeline.start.ticks < frame && frame < i.timeline.end_exclusive.ticks
                    })
                else {
                    continue;
                };
                let owner = item.id.clone();
                let src_start = item.source_range.start.ticks;
                let delta_samples = d.sequence.profile.samples_at(frame as u64) as i64
                    - d.sequence.profile.samples_at(item.timeline.start.ticks as u64) as i64;
                let cut_samples = src_start + delta_samples;
                let new_id = format!("corte:{}:{}", r.id, frame);
                if item_de(d, &new_id).is_some() {
                    return Err(err(format!("identidad de corte duplicada: {new_id}")));
                }
                let group = format!("split:{new_id}");
                let vinculados = vinculados(d, &owner);
                for t in &mut d.sequence.tracks {
                    let mut added = Vec::new();
                    for item in &mut t.items {
                        if item.id != owner && !vinculados.contains(&item.id) {
                            continue;
                        }
                        let mut right = item.clone();
                        right.effects.clear();
                        right.id = if t.role == Role::Video {
                            new_id.clone()
                        } else {
                            format!("a:{new_id}")
                        };
                        right.timeline.start.ticks = frame;
                        right.source_range.start.ticks = cut_samples;
                        if right.linked_group.is_some() {
                            right.linked_group = Some(group.clone());
                        }
                        item.timeline.end_exclusive.ticks = frame;
                        item.source_range.end_exclusive.ticks = cut_samples;
                        added.push(right);
                    }
                    t.items.extend(added);
                }
            }
            if let Some(tau) = tau {
                // Escalar al dominio de τ: fronteras de clip mapeadas
                // por τ⁻¹ con redondeo ≤½ frame; source_range conserva
                // su inicio de fuente y dura el nuevo span (invariante
                // del documento). El vídeo muestrea en τ(t) vía un
                // freeze_reverse por clip con la velocidad local media
                // del clip, y el diálogo lo estira la mezcla journalada
                // con WSOLA según el estiramiento journalado.
                let profile = d.sequence.profile.clone();
                let mut ramps: Vec<(String, String, f64)> = Vec::new();
                for t in &mut d.sequence.tracks {
                    for item in &mut t.items {
                        if t.role == Role::Music {
                            item.timeline.end_exclusive.ticks = tau.frames_nuevos;
                            item.source_range.end_exclusive.ticks =
                                tau.mapa.duracion_salida() as i64;
                            continue;
                        }
                        let start = mapear_frame(&tau.mapa, &profile, item.timeline.start.ticks);
                        let end =
                            mapear_frame(&tau.mapa, &profile, item.timeline.end_exclusive.ticks);
                        let span = profile.samples_at(end as u64) as i64
                            - profile.samples_at(start as u64) as i64;
                        if t.role == Role::Video {
                            let consumida = tau.mapa.fuente_en(profile.samples_at(end as u64))
                                - tau.mapa.fuente_en(profile.samples_at(start as u64));
                            if let Source::Media(sha) = &item.source {
                                ramps.push((
                                    item.id.clone(),
                                    sha.clone(),
                                    consumida / span as f64,
                                ));
                            }
                        }
                        item.timeline.start.ticks = start;
                        item.timeline.end_exclusive.ticks = end;
                        item.source_range.end_exclusive.ticks =
                            item.source_range.start.ticks + span;
                    }
                }
                d.sequence.frames = tau.frames_nuevos;
                d.sequence.samples = tau.mapa.duracion_salida() as i64;
                for (id, sha, velocidad) in ramps {
                    let registro = Registro::nuevo(
                        format!("tau:{}:{id}", r.id),
                        "freeze_reverse".into(),
                        Some(id.clone()),
                        Some(sha),
                        serde_json::to_value(douno_linear_render::retime::Ramp {
                            keys: vec![douno_linear_render::retime::RateKey {
                                frame: 0,
                                rate: velocidad,
                            }],
                        })?,
                        vec![format!(
                            "τ del plan de corrientes: el clip {id} se muestrea en τ(t) a {velocidad:.3}×; el diálogo vinculado se estira con WSOLA en la mezcla journalada"
                        )],
                    )?;
                    set(d, &registro)?;
                }
                write_estiramiento(
                    d,
                    &Estiramiento {
                        nodos: tau.mapa.nodos().to_vec(),
                        origen: r.id.clone(),
                        digest: r.digest.clone(),
                    },
                )?;
            }
            // Iris como capa de ajuste: la LUT 17³ del grade es balance
            // diagonal; la matriz lo representa exacto, sin clamp a 0..1.
            let grade = propuesta.iris.datos.grade;
            let ganancia = 2f32.powf(grade.exposure_ev);
            let mut matrix = [[0i32; 3]; 3];
            for ch in 0..3 {
                matrix[ch][ch] = (grade.balance[ch] * ganancia * 1_000_000.).round() as i32;
            }
            let capa = crate::timeline_color::Adjustment {
                id: format!("corrientes:{}", &r.digest[..12]),
                name: "Iris paleta referencia".into(),
                start: 0,
                end: d.sequence.frames as u64,
                enabled: true,
                grade: douno_linear_render::color_program::VisualGrade {
                    matrix_ppm: matrix,
                    ..Default::default()
                },
            };
            crate::timeline_color::set(d, &capa)?;
            (
                propuesta.sonido.datos.ganancia_db,
                Some(propuesta.entrega.datos.techo_dbfs),
            )
        }
    };
    // Registro, mezcla y marca de aplicado viajan en la misma transacción.
    set(d, r)?;
    write_mezcla(
        d,
        &Mezcla {
            gain_db,
            ceiling_dbtp: ceiling,
            origen: r.id.clone(),
            digest: r.digest.clone(),
        },
    )?;
    let mut aplicados = planes(d)?;
    aplicados.push(PlanAplicado {
        registro_id: r.id.clone(),
        digest: r.digest.clone(),
        clase: r.clase.clone(),
    });
    d.settings
        .as_object_mut()
        .ok_or("Invalid document settings")?
        .insert(PLANES_KEY.into(), serde_json::to_value(aplicados)?);
    Ok(())
}

fn registro_de_op(op: &commands::Edit) -> Result<&Registro> {
    match op {
        commands::Edit::SetPrimitive { registro } => Ok(registro),
        commands::Edit::ApplyPrimitivePlan { registro } => Ok(registro),
        _ => Err(err("Se espera la operación del plan (primitivas-estilo / primitivas-corrientes)")),
    }
}

/// Vista previa de aplicación: si el plan no califica, abstención con
/// motivos y sin digest de aprobación (nada que firmar a ciegas).
pub fn preview_aplicar(journal: &Path, op: &commands::Edit) -> Result<Value> {
    let registro = registro_de_op(op)?;
    let view = commands::view(journal)?;
    validar(&view.document, registro, true)?;
    match resolver(&view.document, registro) {
        Err(motivos) => Ok(json!({
            "califica": false,
            "motivos_abstencion": motivos,
            "motivos": registro.motivos,
            "revision": view.status.revision,
            "review_required": true,
        })),
        Ok(plan) => {
            let op = commands::Edit::ApplyPrimitivePlan { registro: registro.clone() };
            let mut preview = preview(journal, &op)?;
            preview["califica"] = json!(true);
            preview["aplicacion"] = resumen_plan(&plan);
            Ok(preview)
        }
    }
}

/// Commit de aplicación: exige el digest exacto de la vista previa que
/// calificó; si el journal o el plan cambiaron, rechaza sin publicar.
pub fn commit_aplicar(journal: &Path, op: commands::Edit, approval: &str) -> Result<Value> {
    let preview = preview_aplicar(journal, &op)?;
    if preview["califica"] != json!(true) {
        let motivos: Vec<String> = serde_json::from_value(
            preview["motivos_abstencion"].clone(),
        )
        .unwrap_or_default();
        return Err(err(format!(
            "Abstención: el plan no califica y no se publica nada parcial:\n- {}",
            motivos.join("\n- ")
        )));
    }
    let registro = registro_de_op(&op)?.clone();
    let op = commands::Edit::ApplyPrimitivePlan { registro };
    let mut out = commit(journal, op, approval)?;
    out["califica"] = json!(true);
    out["aplicacion"] = preview["aplicacion"].clone();
    Ok(out)
}

// ------------------------------------------------------- flujo guiado
// Superficie de producto del sistema de corrientes: un solo comando
// encadena propuesta + vista previa con motivos sobre el journal real y
// deja el commit por digest como paso explícito de la persona. No
// publica nada: importar, aprobar y exportar siguen siendo operaciones
// separadas con sus comandos existentes, y la salida las nombra todas
// para que el flujo completo se lea de una vez, sin rehacer la interfaz.

/// Ayuda en español del comando `corrientes-flujo` (CLI de studio).
pub const AYUDA_FLUJO: &str = "\
corrientes-flujo — propuesta de corrientes + vista previa con motivos

Uso:
  douno-studio corrientes-flujo JOURNAL REFERENCIA_JSON MATERIAL_JSON DESTINO [OP_SALIDA_JSON]
  douno-studio corrientes-flujo --help

  JOURNAL         journal del proyecto ya importado (edit-new / edit-import /
                  media-ingest crean e importan; este comando no importa).
  REFERENCIA_JSON referencia medida: ritmo de planos, pausas, energía,
                  paleta y duración (formato de primitivas-corrientes).
  MATERIAL_JSON   material propio medido: candidatos de corte, duración,
                  paleta, medición de audio y frases.
  DESTINO         horizontal | vertical | cuadrado.
  OP_SALIDA_JSON  opcional: guarda la operación propuesta en un archivo
                  nuevo (no sobrescribe) para el paso de aprobación.

Qué hace, en orden:
  1. Importar        ya hecho antes, con los comandos existentes.
  2. Propuesta       las 7 corrientes componen una propuesta con motivos
                     y excepciones ordenadas (sin IA: señal y aritmética).
  3. Vista previa    califica la propuesta sobre el montaje actual; si no
                     califica, abstención con motivos y sin digest.
  4. Commit          NO lo hace este comando: aprobar es firmar el digest
                     exacto con primitivas-aplicar-commit (paso explícito).
  5. Exportar con QC comando corrientes-exportar con preset de destino
                     (ruta interna exportar_con_preset de douno-export);
                     abstención previa o QC fallido no publica.
                     Ayuda: corrientes-exportar --help / --presets.

La salida es JSON: pasos del flujo, motivos, aplicación prevista,
approval_sha256 (solo si califica) y el siguiente paso exacto.
Nada se publica en el journal: la revisión no cambia.
";

/// Flujo guiado de corrientes: propuesta + preview con motivos en una
/// llamada de solo lectura. Devuelve la operación propuesta (`op`), si
/// califica sobre el montaje actual, el digest de aprobación cuando
/// califica y el siguiente paso exacto; el commit por digest y la
/// exportación con QC quedan como pasos explícitos posteriores.
pub fn flujo_guiado(
    journal: &Path,
    referencia: &Value,
    material: &Value,
    destino: &str,
    op_path: Option<&Path>,
) -> Result<Value> {
    let op = op_corrientes(referencia, material, destino)?;
    let preview = preview_aplicar(journal, &op)?;
    let califica = preview["califica"] == json!(true);
    let approval = preview["approval_sha256"].as_str().map(str::to_string);
    let op_ref = op_path
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "<op.json>".into());
    let siguiente_paso = if califica {
        format!(
            "revisa los motivos y, si apruebas, firma el digest exacto: \
             douno-studio primitivas-aplicar-commit {} {} {}",
            journal.display(),
            op_ref,
            approval.as_deref().unwrap_or("<digest>")
        )
    } else {
        "abstención: la propuesta no califica sobre el montaje actual; \
         corrige lo que nombran motivos_abstencion y repite corrientes-flujo. \
         No hay digest que firmar ni nada publicado."
            .into()
    };
    let preset_sugerido = match destino {
        "vertical" => "vertical-1080x1920-30",
        "cuadrado" => "cuadrado-1080-30",
        _ => "horizontal-1080p30",
    };
    let comando_exportar = format!(
        "douno-studio corrientes-exportar {} {} <audio-limpio> <subtitulos.srt> <salida.mp4>",
        journal.display(),
        preset_sugerido
    );
    let presets: Vec<Value> = douno_corrientes::presets::catalogo()
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "geometria": [p.ancho, p.alto],
                "lufs_objetivo": p.objetivo_lufs,
                "techo_dbtp": p.techo_dbtp,
            })
        })
        .collect();
    Ok(json!({
        "flujo": "corrientes-flujo v1",
        "destino": destino,
        "revision": preview["revision"],
        "review_required": true,
        "pasos": [
            {"n": 1, "nombre": "importar", "estado": "previo",
             "detalle": "edit-new / edit-import / media-ingest sobre el journal; corrientes-flujo no importa ni toca el medio"},
            {"n": 2, "nombre": "propuesta de corrientes", "estado": "hecho",
             "detalle": "7 corrientes componiendo: Respira, Geodésica, Tiempo Propio, Iris, Sonido, Subtítulos, Entrega"},
            {"n": 3, "nombre": "vista previa con motivos",
             "estado": if califica { "califica" } else { "abstención" },
             "detalle": "calificación sobre el montaje actual; nada publicado, la revisión no cambia"},
            {"n": 4, "nombre": "commit por digest", "estado": "explícito, pendiente de la persona",
             "detalle": siguiente_paso.clone()},
            {"n": 5, "nombre": "exportar con QC", "estado": "posterior al commit",
             "detalle": format!("{comando_exportar} — abstención previa sin archivo, render en staging, QC del archivo producido y publicación solo si pasa (ayuda: corrientes-exportar --help)")},
        ],
        "califica": califica,
        "motivos": preview["motivos"],
        "motivos_abstencion": preview["motivos_abstencion"],
        "aplicacion": preview["aplicacion"],
        "approval_sha256": approval,
        "op": serde_json::to_value(&op)?,
        "siguiente_paso": siguiente_paso,
        "exportar": {
            "comando": comando_exportar,
            "preset_sugerido": preset_sugerido,
            "ruta": "douno_export::entrega::exportar_con_preset",
            "presets": presets,
            "qc": "geometría y fps exactos, duración a un fotograma, LUFS en tolerancia, true-peak bajo techo, subtítulos presentes",
            "nota": "corrientes-exportar exige audio limpio medible (se produce con primitivas-limpieza-escribir) y subtítulos SRT/VTT o la pista del documento (con «-» muxea la pista _edit_subtitulos_v1 si la hay; sin pista ni archivo se abstiene con motivo y sin archivo); QC fallido no publica. Lo que la ruta con preset no representa del journal (títulos, efectos, transiciones…) también se abstiene con motivo: para eso, sequence-render.",
        },
    }))
}
