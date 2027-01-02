//! Puente Rust local REAL entre la shell HTML de EdiT y el motor.
//!
//! Sirve `../index.html` y expone una API JSON mínima sobre
//! `douno-session` (journal reversible verdadero) + `douno-core`
//! (`Command` tipado), usando solo `std::net::TcpListener`:
//! sin frameworks, solo 127.0.0.1, con límites de tamaño.
//!
//! Contrato:
//! - `GET  /` y `GET /index.html`  -> la shell (se relee en cada petición)
//! - `GET  /api/health`            -> estado del puente y del journal
//! - `GET  /api/state`             -> status del journal + proyecto resumido
//! - `POST /api/intent`            -> intención tipada de la shell:
//!   `{"kind":"edicion","label":"Cortar","op":{"type":"split","track":1,"id":101,"at_frame":450}}`
//!   o bien `{"kind":"edicion","label":"...","commands":[{"op":"add_track","id":9,"kind":"video"}]}`
//!   (los `commands` son el `Command` de douno-core tal cual, tag `op`).
//! - `GET  /api/project`           -> proyecto abierto (dir, rev, medios reales/demo)
//! - `POST /api/project/open`      -> `{dir, create?}` abre journal existente o
//!   crea proyecto real vacío (sin assets demo); el anterior queda intacto si falla
//! - `POST /api/project/save`      -> snapshot journalado (cada edición ya persiste)
//! - `GET  /api/media`             -> assets registrados con existencia real en disco
//! - `POST /api/media/register`    -> `{path, insert?}` probe+SHA-256 reales,
//!   `Command::RegisterAsset` al journal (id=hash); insert añade clip al final
//! - `GET  /api/frame?asset=&at=&w=&h=` -> PNG de un frame REAL decodificado
//!   (Preview de douno-media-io; Y4M nativo, resto FFmpeg excepción declarada)
//! - `GET  /api/viewer?frame=N`    -> PNG del clip de vídeo superior en ese
//!   frame de timeline; hueco sin clip = abstención nombrada, nunca escena CSS
//! - `GET  /api/fonts` + `GET /fonts/<archivo>` -> fuentes UI desde
//!   `EDIT_UI_FONT_DIR`/`--font-dir` si existen; si no, fallback declarado
//! - IA/MCP/ECAP (ver IA-CONECTIVIDAD.md): `GET /api/ai/catalog`,
//!   `GET /api/ai/state?since=rev`, `POST /api/ai/plan`,
//!   `POST /api/ai/ecap` (familias research/ref/intent/perception/sem/
//!   plan/cap/mem/exec/eval/rev/budget), `GET /api/ai/perception?lv=0..6`,
//!   `GET /api/ai/exec?since=seq`, `GET /api/ai/budget`,
//!   `GET /api/mcp/manifest`, `POST /mcp` (tools/list + tools/call).
//! - Cola de entrega viva: `POST /api/export/cola`
//!   `{cola:[{out,preset?,draft?}]|true}` la arranca en hilo
//!   sobre snapshot de la revisión actual, `GET
//!   /api/export/cola` sondea progreso real en cuadros y
//!   resultado, `POST /api/export/cola/cancelar` cancela seguro
//!   también dentro del trabajo en curso (parcial retirado).
//!   Percepción lv3/4 entrega frames PNG reales embebidos, lv5
//!   fragmento (secuencia de frames + WAV) y lv6 ambos, como
//!   content blocks MCP image/audio acotados por presupuesto
//!   (`media`/`media_bytes`/`frag_s`); sin píxeles reales,
//!   abstención nombrada en abs[].
//!
//! Respuestas JSON: `{ok, rev, undo, redo, latency_ms, error?}` más
//! campos de honestidad (`applied`, `abstained`, `motivo`).
//!
//! Frontera honesta: timeline (add_track, remove_track, split,
//! move, trim, lock, remove, insert, ripple_trim, roll, slip,
//! slide, undo, redo, snapshot, import con probe real) y parámetros
//! color/audio/motion/vfx/3d/exportación aplican al journal real
//! vía `Command::SetParam` -> `Project.params` (clave
//! `domain|target|name`, undo exacto). Los params tienen
//! consumidor real en preview/render/export
//! (`douno_export::consumidor`): `ex.out` con `out` entrega de
//! verdad en `<sesion>/entregas/` con recibo JSON + QC, y lo no
//! consumible abstiene nombrado en ese recibo. exec/budget/
//! historial/abstenciones/contexto persisten en
//! `<sesion>/puente-estado.json` (el journal sigue siendo la
//! verdad del proyecto; meta/intent ya persistían en params).
//! Solo abstiene declarado lo que el puente no puede hacer de verdad:
//! superficie (workspace/cabezal), investigación web externa
//! (research.query: sin red), percepción sin datos e import de
//! contenedores sin probe en el puente. Nunca finge haber
//! aplicado algo que no journaló o no entregó.

use douno_core::token_ledger::{Fase, MediaItem, TokenLedger, UsageReportado};
use douno_core::{
    Asset, Clip, ClipMap, Command, MusicMap, OutputProfile, ParamValue, Project, Rational, Track,
    TrackKind, SCHEMA, SR,
};
use douno_core::ecap::{
    arg, arg_bool, arg_i64, arg_str, arg_u64, dominio_param, eval_q,
    mutation_cmds as ecap_mutation_cmds_core, param_json, param_target, params_prefijo,
    set_param_cmd, texto_param, toca_protegida, DIM22, MOTIVO_RESEARCH,
};
use douno_session::Session;
mod av_ref;
use av_ref::{cmds_firma, firma_compacta, leer_firmas, leer_research, leer_sem, medir_referencia, research_compacto, research_record_desde, sem_compacto, sem_record_desde};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const MAX_HEADER: usize = 16 * 1024;
const MAX_BODY: usize = 256 * 1024;
const MAX_SHELL: u64 = 4 * 1024 * 1024;
const MAX_ABSTENCIONES: usize = 200;
const PUERTO_DEFECTO: u16 = 47831;

// ---------------------------------------------------------------- args

struct Args {
    port: u16,
    session: PathBuf,
    shell: PathBuf,
    media_root: Option<PathBuf>,
    font_dir: Option<PathBuf>,
}

fn uso() -> &'static str {
    "uso: edit-puente [--port N] [--session DIR] [--shell RUTA] [--media-root DIR] [--font-dir DIR]\n  \
     --port       puerto en 127.0.0.1 (defecto 47831; 0 = el que asigne el SO)\n  \
     --session    directorio de sesión douno-session (defecto: <crate>/sesion-demo;\n               \
     se crea con proyecto demo si no existe, se reabre si existe)\n  \
     --shell      ruta al index.html (defecto: <crate>/../index.html)\n  \
     --media-root raíz permitida para registrar medios (defecto: $EDIT_MEDIA_ROOT\n               \
     o $HOME); fuera de ella el registro se rechaza con motivo\n  \
     --font-dir   directorio de fuentes propias EdiT Geo/UI/Mono (defecto:\n               \
     $EDIT_UI_FONT_DIR o shell-html/fonts empaquetado; assets/fonts OFL de respaldo)"
}

fn parse_args() -> Result<Args, String> {
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut args = Args {
        port: PUERTO_DEFECTO,
        session: crate_dir.join("sesion-demo"),
        shell: crate_dir.join("../index.html"),
        media_root: std::env::var_os("EDIT_MEDIA_ROOT").map(PathBuf::from),
        font_dir: std::env::var_os("EDIT_UI_FONT_DIR").map(PathBuf::from)
            .or_else(|| Some(crate_dir.join("../fonts"))), // propias empaquetadas
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--port" => {
                let v = it.next().ok_or("--port necesita un valor")?;
                args.port = v.parse().map_err(|_| format!("puerto inválido: {v}"))?;
            }
            "--session" => {
                args.session = PathBuf::from(it.next().ok_or("--session necesita un valor")?);
            }
            "--shell" => {
                args.shell = PathBuf::from(it.next().ok_or("--shell necesita un valor")?);
            }
            "--media-root" => {
                args.media_root =
                    Some(PathBuf::from(it.next().ok_or("--media-root necesita un valor")?));
            }
            "--font-dir" => {
                args.font_dir =
                    Some(PathBuf::from(it.next().ok_or("--font-dir necesita un valor")?));
            }
            "-h" | "--help" => return Err(uso().to_string()),
            otro => return Err(format!("argumento desconocido: {otro}\n{}", uso())),
        }
    }
    Ok(args)
}

// ------------------------------------------------------- proyecto demo

/// Proyecto base demo válido para el motor (perfil compatible 24/30/60,
/// assets con duración suficiente). Es material de demostración del
/// puente, no material real de Mau: los assets no apuntan a archivos
/// reales y así se declara en `notes`.
fn proyecto_demo() -> Project {
    let asset = |id: &str, has_audio: bool| Asset {
        id: id.to_string(),
        path: PathBuf::from(format!("demo/{id}.mov")),
        map: ClipMap {
            schema: SCHEMA,
            hash: format!("demo-{id}"),
            analyzer: "edit-puente-rust (demo)".to_string(),
            duration: SR * 600,
            motion: vec![],
            scene_candidates: vec![],
            voice_candidates: vec![],
            has_audio,
        },
    };
    let clip = |id: u64, asset_id: &str, start_frame: u64, frames: u64| Clip {
        id,
        asset_id: asset_id.to_string(),
        start_frame,
        frames,
        source_start: 0,
        locked: false,
    };
    Project {
        schema: SCHEMA,
        seed: 7,
        tone: "demo-puente".to_string(),
        profile: OutputProfile {
            width: 1920,
            height: 1080,
            fps: Rational { num: 30, den: 1 },
        },
        music: PathBuf::from("demo/musica.wav"),
        music_map: MusicMap {
            schema: SCHEMA,
            hash: "demo".to_string(),
            analyzer: "edit-puente-rust (demo)".to_string(),
            sample_rate: SR,
            duration: SR * 60,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![asset("demo-video", true), asset("demo-audio", true)],
        tracks: vec![
            Track {
                id: 1,
                kind: TrackKind::Video,
                clips: vec![
                    clip(101, "demo-video", 0, 900),
                    clip(103, "demo-video", 900, 600),
                ],
            },
            Track {
                id: 2,
                kind: TrackKind::Audio,
                clips: vec![clip(201, "demo-audio", 0, 1500)],
            },
        ],
        commands: vec![],
        notes: vec![
            "Proyecto demo creado por edit-puente-rust: assets de demostración, \
             no material real. Sustituir por un proyecto real cuando la shell \
             importe medios de verdad."
                .to_string(),
        ],
        params: Default::default(),
    }
}

/// Reabre la sesión si el directorio ya tiene revisiones; si no existe
/// (o existe vacío) crea el proyecto demo. Un directorio con contenido
/// ajeno o solo con un lock se rechaza con motivo: nada se borra en
/// silencio (el lock puede ser de un escritor vivo).
fn abrir_o_crear(dir: &Path) -> Result<Session, String> {
    if !dir.exists() {
        if let Some(padre) = dir.parent() {
            if !padre.as_os_str().is_empty() {
                std::fs::create_dir_all(padre)
                    .map_err(|e| format!("no se pudo crear {}: {e}", padre.display()))?;
            }
        }
        return Session::create(dir, proyecto_demo())
            .map_err(|e| format!("no se pudo crear la sesión demo en {}: {e}", dir.display()));
    }
    let entradas: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("no se pudo leer {}: {e}", dir.display()))?
        .filter_map(|e| e.ok())
        .collect();
    let hay_revisiones = entradas.iter().any(|e| {
        let n = e.file_name();
        let n = n.to_string_lossy();
        n.len() == 25 && n.ends_with(".json") && n[..20].chars().all(|c| c.is_ascii_digit())
    });
    if hay_revisiones {
        return Session::open(dir)
            .map_err(|e| format!("no se pudo reabrir la sesión {}: {e}", dir.display()));
    }
    if entradas.is_empty() {
        std::fs::remove_dir(dir)
            .map_err(|e| format!("no se pudo retirar el directorio vacío {}: {e}", dir.display()))?;
        return Session::create(dir, proyecto_demo())
            .map_err(|e| format!("no se pudo crear la sesión demo en {}: {e}", dir.display()));
    }
    Err(format!(
        "{} existe pero no contiene revisiones de sesión; no se toca nada. \
         Usa --session con otro directorio o vacíalo tú si es un resto (un \
         writer.lock solo se retira a mano tras confirmar que no hay escritor vivo).",
        dir.display()
    ))
}

// ------------------------------------------------------------ intención

/// Operación de la shell mapeada al motor. Las variantes de timeline
/// corresponden 1:1 a `douno_core::Command`; `param` es la intención
/// genérica de parámetro (color/audio/motion/...) que hoy abstiene.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Op {
    AddTrack {
        #[serde(default)]
        id: Option<u64>,
        #[serde(default = "kind_video")]
        kind: TrackKind,
    },
    Insert {
        track: u64,
        clip: Clip,
    },
    Remove {
        track: u64,
        id: u64,
    },
    Move {
        track: u64,
        id: u64,
        start_frame: u64,
    },
    Trim {
        track: u64,
        id: u64,
        source_start: u64,
        frames: u64,
    },
    Split {
        track: u64,
        id: u64,
        at_frame: u64,
        #[serde(default)]
        new_id: Option<u64>,
    },
    Lock {
        track: u64,
        id: u64,
        locked: bool,
    },
    RippleTrim {
        track: u64,
        id: u64,
        delta_frames: i64,
    },
    Roll {
        track: u64,
        left: u64,
        right: u64,
        delta_frames: i64,
    },
    Slip {
        track: u64,
        id: u64,
        delta_frames: i64,
    },
    Slide {
        track: u64,
        left: u64,
        id: u64,
        right: u64,
        delta_frames: i64,
    },
    RemoveTrack {
        id: u64,
    },
    /// Entrega real ex.out desde la shell: renderiza el proyecto
    /// consumiendo params y deja recibo+QC en <sesion>/entregas/.
    Export {
        out: String,
        #[serde(default)]
        preset: Option<String>,
        #[serde(default)]
        draft: Option<bool>,
    },
    Undo,
    Redo,
    Snapshot,
    /// Parámetro de dominio: aplica vía Command::SetParam al journal
    /// (value null/ausente = borrar el parámetro).
    Param {
        domain: String,
        name: String,
        /// Ausente != null: ausente es error de forma, null borra.
        #[serde(default, deserialize_with = "de_presente")]
        value: Option<Value>,
        #[serde(default)]
        target: Value,
    },
}

fn de_presente<'de, D>(d: D) -> Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    // Presente (incluido null) -> Some(valor); ausente -> default None.
    Value::deserialize(d).map(Some)
}

fn kind_video() -> TrackKind {
    TrackKind::Video
}

#[derive(Debug, Deserialize)]
struct Intent {
    kind: String,
    label: String,
    #[serde(default)]
    commands: Option<Vec<Command>>,
    #[serde(default)]
    op: Option<Op>,
    /// Contexto vivo de la shell: workspace/espacio/selección/playhead.
    /// Así la IA sabe de qué hablamos sin reenviar el proyecto.
    #[serde(default)]
    ctx: Option<Value>,
    #[serde(default)]
    confirm: bool,
}


// ------------------------------------------------------- parámetros

// Params, protegidos y semántica ECAP: `douno_core::ecap`, la misma
// que ejecuta el MCP nativo (project_ecap). Aquí solo queda lo de
// esta superficie: existencia/bloqueo de targets del journal v1.

/// Target clip:/track: debe existir; bus:/asset:/nodo:/objeto: nombre no vacío.
fn target_existe(p: &Project, target: &str) -> Result<(), String> {
    if let Some(n) = target.strip_prefix("clip:") {
        if let Ok(id) = n.parse::<u64>() {
            if p.tracks.iter().flat_map(|t| &t.clips).any(|c| c.id == id && c.locked) {
                return Err(format!("target {target} bloqueado: desbloquea con ed.lock antes de parametrizar"));
            }
        }
    }
    if let Some(n) = target.strip_prefix("clip:") {
        let id: u64 = n.parse().map_err(|_| format!("target clip invalido: {target}"))?;
        if !p.tracks.iter().flat_map(|t| &t.clips).any(|c| c.id == id) {
            return Err(format!("target {target} no existe en el proyecto"));
        }
    } else if let Some(n) = target.strip_prefix("track:") {
        let id: u64 = n.parse().map_err(|_| format!("target track invalido: {target}"))?;
        if !p.tracks.iter().any(|t| t.id == id) {
            return Err(format!("target {target} no existe en el proyecto"));
        }
    } else if let Some(n) = target.strip_prefix("asset:") {
        if !p.assets.iter().any(|a| a.id == n) {
            return Err(format!("target {target} no existe en el proyecto"));
        }
    }
    Ok(())
}

// -------------------------------------------------------------- puente

/// Cola de entrega corriendo en hilo sobre snapshot del
/// proyecto: progreso compartido en cuadros + cancelación.
struct ColaViva {
    cancelar: std::sync::Arc<std::sync::atomic::AtomicBool>,
    progreso: std::sync::Arc<std::sync::Mutex<douno_export::ProgresoCola>>,
    resultado: std::sync::Arc<std::sync::Mutex<Option<Value>>>,
    rev: u64,
}

struct Puente {
    session: Session,
    session_dir: PathBuf,
    shell: PathBuf,
    puerto: u16,
    /// Notas de abstención del puente: persistidas en
    /// puente-estado.json, NO parte del journal del proyecto.
    abstenciones: Vec<Value>,
    /// Seq monótono de abstenciones (para delta IA ?ab=seq).
    abst_seq: u64,
    /// Snapshots compactos por revisión para delta IA ?since=rev;
    /// persistidos (últimos 64) en puente-estado.json.
    historial: Vec<(u64, Value)>,
    /// Registro ECAP exec.* de operaciones IA aplicadas (delta por
    /// seq; persistido; el journal sigue siendo la verdad).
    exec_log: Vec<Value>,
    exec_seq: u64,
    /// Presupuesto ECAP budget.*: contadores agregados heredados
    /// (compatibilidad) + libro integral por fase
    /// (`douno_core::token_ledger`): catálogo, estado, delta,
    /// percepción texto/media, planes, ECAP, herramientas,
    /// razonamiento reportado y reporte. El límite tk_max vive en
    /// params journalados y se espeja en el libro.
    ai_calls: u64,
    ai_req_b: u64,
    ai_resp_b: u64,
    ledger: TokenLedger,
    /// Último contexto de shell recibido (persistido).
    contexto: Value,
    /// Raíz permitida para registrar medios reales (canonicalizada al usar).
    media_root: Option<PathBuf>,
    /// Directorio de fuentes UI (EDIT_UI_FONT_DIR); None = fallback declarado.
    font_dir: Option<PathBuf>,
    /// Preview cacheado por geometría para servir frames reales.
    preview: Option<(douno_media_io::preview::Spec, douno_media_io::preview::Preview)>,
    /// Caché de evidencias direccionada por contenido (sha256):
    /// payloads de perception.get/ref.get en
    /// `<sesion>/evidencias/<sha>.json` + índice persistido.
    /// Entre sesiones: el agente declara `have:[sha16]` y el
    /// payload que ya tiene no se reenvía; `ev_sha` lo recupera
    /// verificado por hash. Ver IA-CONECTIVIDAD.md.
    ev_cache: IndiceEvidencias,
    /// Error de persistencia del estado del puente, si lo hubo:
    /// se declara en health/state, nunca se traga en silencio.
    persistencia_error: Option<String>,
    /// Cola de entrega viva (una a la vez; snapshot por revisión).
    cola_viva: Option<ColaViva>,
}

impl Puente {
    fn base(&self) -> Value {
        let st = self.session.status();
        json!({
            "ok": true,
            "rev": st.revision,
            "undo": st.undo,
            "redo": st.redo,
        })
    }

    fn error(&self, msg: String) -> Value {
        let mut b = self.base();
        b["ok"] = json!(false);
        b["applied"] = json!(false);
        b["abstained"] = json!(false);
        b["error"] = json!(msg);
        b
    }

    fn abstener(&mut self, intent: &Intent, motivo: String) -> Value {
        let rev = self.session.status().revision;
        self.abst_seq += 1;
        self.abstenciones.push(json!({
            "seq": self.abst_seq,
            "kind": intent.kind,
            "label": intent.label,
            "motivo": motivo,
            "rev_en_abstencion": rev,
            "persistente": true,
        }));
        if self.abstenciones.len() > MAX_ABSTENCIONES {
            self.abstenciones.remove(0);
        }
        let mut b = self.base();
        b["ok"] = json!(false);
        b["applied"] = json!(false);
        b["abstained"] = json!(true);
        b["error"] = json!(motivo);
        b["motivo"] = json!(motivo);
        b
    }

    fn siguiente_id_pista(&self) -> u64 {
        self.session
            .project()
            .tracks
            .iter()
            .map(|t| t.id)
            .max()
            .unwrap_or(0)
            + 1
    }

    fn siguiente_id_clip(&self) -> u64 {
        self.session
            .project()
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(|c| c.id))
            .max()
            .unwrap_or(0)
            + 1
    }

    /// Aplica una intención. Devuelve (código HTTP, cuerpo sin latency).
    fn aplicar(&mut self, intent: Intent) -> (u16, Value) {
        if let Some(ctx) = &intent.ctx {
            self.contexto = ctx.clone();
        }
        if intent.commands.is_some() && intent.op.is_some() {
            return (
                400,
                self.error(
                    "intención ambigua: trae commands y op a la vez; manda solo uno".to_string(),
                ),
            );
        }
        if let Some(commands) = intent.commands.clone() {
            if commands.is_empty() {
                return (400, self.error("commands vacío: nada que journalar".to_string()));
            }
            // Mismas reglas que ECAP: protegidos, target existente y
            // confirmación para borrar, también en la ruta raw.
            {
                let proj = self.session.project().clone();
                for cmd in &commands {
                    match cmd {
                        Command::Remove { .. } | Command::RemoveTrack { .. } if !intent.confirm => {
                            return (200, self.abstener(&intent,
                                "abstención declarada: remove destructivo exige confirm:true".into()));
                        }
                        Command::SetParam { domain, target, name, .. } => {
                            if toca_protegida(&proj.params, domain, target, name) {
                                return (200, self.abstener(&intent, format!(
                                    "abstención declarada: {domain}|{target}|{name} está protegida (intent.set prot)")));
                            }
                            if let Err(e) = target_existe(&proj, target) {
                                return (422, self.error(e));
                            }
                        }
                        _ => {}
                    }
                }
            }
            return match self.session.edit(commands) {
                Ok(()) => (200, self.aplicado(&intent)),
                Err(e) => (422, self.error(format!("el motor rechazó el lote: {e}"))),
            };
        }
        let Some(op) = &intent.op else {
            // Sin op ni commands: superficie (workspace/cabezal/...) o
            // dominio sin operación tipada. Abstención declarada.
            let superficie = matches!(
                intent.kind.as_str(),
                "workspace" | "espacio" | "cabezal" | "reproducir" | "pausar" | "seleccion"
                    | "zoom" | "superficie"
            );
            let motivo = if superficie {
                format!(
                    "abstención declarada: «{}» (kind={}) es intención de superficie, \
                     no muta el proyecto; no se journala y la rev no cambia.",
                    intent.label, intent.kind
                )
            } else {
                format!(
                    "abstención declarada: «{}» (kind={}) no trae op ni commands; \
                     sin operación tipada no hay nada que journalar (un parámetro \
                     debe venir como op.type=param domain/name/value/target); \
                     registrada como nota del puente (persistida en puente-estado.json), \
                     no aplicada; la rev no cambia.",
                    intent.label, intent.kind
                )
            };
            return (200, self.abstener(&intent, motivo));
        };
        match op {
            Op::Undo => match self.session.undo() {
                Ok(()) => (200, self.aplicado(&intent)),
                Err(e) => (422, self.error(format!("deshacer rechazado por el motor: {e}"))),
            },
            Op::Redo => match self.session.redo() {
                Ok(()) => (200, self.aplicado(&intent)),
                Err(e) => (422, self.error(format!("rehacer rechazado por el motor: {e}"))),
            },
            Op::Snapshot => match self.session.snapshot() {
                Ok(()) => (200, self.aplicado(&intent)),
                Err(e) => (422, self.error(format!("snapshot rechazado por el motor: {e}"))),
            },
            Op::Param {
                domain,
                name,
                value,
                target,
            } => {
                let Some(value) = value else {
                    return (400, self.error("param sin value: ausente no borra; manda value:null para borrar".into()));
                };
                // Target no canónico no se desvía a proyecto en silencio.
                if matches!(target, Value::Bool(_) | Value::Array(_)) {
                    return (400, self.error(format!("target param invalido: {target}")));
                }
                let destino = param_target(target);
                if toca_protegida(&self.session.project().params, dominio_param(domain).unwrap_or(domain), &destino, name) {
                    return (200, self.abstener(&intent, format!(
                        "abstención declarada: {domain}|{destino}|{name} está protegida")));
                }
                if let Err(e) = target_existe(self.session.project(), &destino) {
                    return (422, self.error(e));
                }
                match set_param_cmd(domain, &destino, name, value) {
                    Ok(cmd) => match self.session.edit(vec![cmd]) {
                        Ok(()) => {
                            let mut b = self.aplicado(&intent);
                            b["param"] = json!(format!(
                                "{}|{}|{}",
                                dominio_param(domain).unwrap_or(domain),
                                destino,
                                name
                            ));
                            (200, b)
                        }
                        Err(e) => (
                            422,
                            self.error(format!(
                                "el motor rechazó el parámetro {domain}/{name} y no se publicó revisión: {e}"
                            )),
                        ),
                    },
                    Err(e) => (400, self.error(e)),
                }
            }
            Op::Remove { .. } if !intent.confirm => {
                return (200, self.abstener(&intent,
                    "abstención declarada: remove destructivo exige confirm:true".into()));
            }
            Op::RemoveTrack { .. } if !intent.confirm => {
                return (200, self.abstener(&intent,
                    "abstención declarada: remove_track destructivo exige confirm:true".into()));
            }
            Op::Export { out, preset, draft } => {
                return match self.entregar(out, preset.as_deref(), *draft, None) {
                    Ok(entrega) => {
                        let mut b = self.aplicado(&intent);
                        b["entrega"] = entrega;
                        (200, b)
                    }
                    Err(e) => (422, self.error(e)),
                };
            }
            _ => {
                let cmd = match op {
                    Op::AddTrack { id, kind } => Command::AddTrack {
                        id: id.unwrap_or_else(|| self.siguiente_id_pista()),
                        kind: kind.clone(),
                    },
                    Op::Insert { track, clip } => Command::Insert {
                        track: *track,
                        clip: clip.clone(),
                    },
                    Op::Remove { track, id } => Command::Remove {
                        track: *track,
                        id: *id,
                    },
                    Op::Move {
                        track,
                        id,
                        start_frame,
                    } => Command::Move {
                        track: *track,
                        id: *id,
                        start_frame: *start_frame,
                    },
                    Op::Trim {
                        track,
                        id,
                        source_start,
                        frames,
                    } => Command::Trim {
                        track: *track,
                        id: *id,
                        source_start: *source_start,
                        frames: *frames,
                    },
                    Op::Split {
                        track,
                        id,
                        at_frame,
                        new_id,
                    } => Command::Split {
                        track: *track,
                        id: *id,
                        at_frame: *at_frame,
                        new_id: new_id.unwrap_or_else(|| self.siguiente_id_clip()),
                    },
                    Op::Lock { track, id, locked } => Command::Lock {
                        track: *track,
                        id: *id,
                        locked: *locked,
                    },
                    Op::RippleTrim {
                        track,
                        id,
                        delta_frames,
                    } => Command::RippleTrim {
                        track: *track,
                        id: *id,
                        delta_frames: *delta_frames,
                    },
                    Op::Roll {
                        track,
                        left,
                        right,
                        delta_frames,
                    } => Command::Roll {
                        track: *track,
                        left: *left,
                        right: *right,
                        delta_frames: *delta_frames,
                    },
                    Op::Slip {
                        track,
                        id,
                        delta_frames,
                    } => Command::Slip {
                        track: *track,
                        id: *id,
                        delta_frames: *delta_frames,
                    },
                    Op::Slide {
                        track,
                        left,
                        id,
                        right,
                        delta_frames,
                    } => Command::Slide {
                        track: *track,
                        left: *left,
                        id: *id,
                        right: *right,
                        delta_frames: *delta_frames,
                    },
                    Op::RemoveTrack { id } => Command::RemoveTrack { id: *id },
                    Op::Undo | Op::Redo | Op::Snapshot | Op::Param { .. } | Op::Export { .. } => unreachable!(),
                };
                match self.session.edit(vec![cmd]) {
                    Ok(()) => (200, self.aplicado(&intent)),
                    Err(e) => (
                        422,
                        self.error(format!(
                            "el motor rechazó «{}» y no se publicó revisión: {e}",
                            intent.label
                        )),
                    ),
                }
            }
        }
    }

    fn aplicado(&self, intent: &Intent) -> Value {
        let mut b = self.base();
        b["applied"] = json!(true);
        b["abstained"] = json!(false);
        b["kind"] = json!(intent.kind);
        b["label"] = json!(intent.label);
        b
    }

    fn health(&self) -> Value {
        let mut b = self.base();
        b["servicio"] = json!("edit-puente-rust");
        b["version"] = json!(env!("CARGO_PKG_VERSION"));
        b["motor"] = json!({
            "session": "douno-session",
            "core": "douno-core",
            "journal": "revisiones inmutables en disco (writer lock único)",
        });
        b["puerto"] = json!(self.puerto);
        b["session_dir"] = json!(self.session_dir.display().to_string());
        b["shell"] = json!(self.shell.display().to_string());
        b["shell_existe"] = json!(self.shell.is_file());
        b["media_reales"] = json!(self.session.project().assets.iter().filter(|a| a.path.is_file()).count());
        b["fuentes"] = self.fuentes_json();
        b["persistencia"] = json!({
            "estado_puente": self.ruta_estado().display().to_string(),
            "error": self.persistencia_error,
            "exec_seq": self.exec_seq,
            "historial_revs": self.historial.len(),
        });
        b
    }

    fn state(&self) -> Value {
        let st = self.session.status();
        let p = self.session.project();
        let mut b = self.base();
        b["status"] = json!({
            "revision": st.revision,
            "cursor": st.cursor,
            "undo": st.undo,
            "redo": st.redo,
            "head": st.head,
            "snapshots": st.snapshots,
        });
        b["proyecto"] = json!({
            "schema": p.schema,
            "seed": p.seed,
            "tone": p.tone,
            "profile": {
                "width": p.profile.width,
                "height": p.profile.height,
                "fps": {"num": p.profile.fps.num, "den": p.profile.fps.den},
            },
            "music": p.music.display().to_string(),
            "notes": p.notes,
            "assets": p.assets.iter().map(|a| json!({
                "id": a.id,
                "path": a.path.display().to_string(),
                "has_audio": a.map.has_audio,
                "duration_samples": a.map.duration,
                "hash": a.map.hash,
                "analyzer": a.map.analyzer,
            })).collect::<Vec<_>>(),
            "tracks": p.tracks.iter().map(|t| json!({
                "id": t.id,
                "kind": serde_json::to_value(&t.kind).unwrap_or(Value::Null),
                "name": texto_param(&p.params, &format!("timeline|track:{}|name", t.id)),
                "mute": matches!(p.params.get(&format!("audio|track:{}|mute", t.id)), Some(ParamValue::Bool { v: true })),
                "solo": matches!(p.params.get(&format!("audio|track:{}|solo", t.id)), Some(ParamValue::Bool { v: true })),
                "clips": t.clips.iter().map(|c| json!({
                    "id": c.id,
                    "asset_id": c.asset_id,
                    "start_frame": c.start_frame,
                    "frames": c.frames,
                    "source_start": c.source_start,
                    "locked": c.locked,
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "clips_total": p.tracks.iter().map(|t| t.clips.len()).sum::<usize>(),
            "commands_en_proyecto": p.commands.len(),
            "params": p.params.iter().map(|(k, v)| (k.clone(), param_json(v)))
                .collect::<serde_json::Map<String, Value>>(),
        });
        b["abstenciones"] = json!(self.abstenciones);
        b["capacidades"] = json!({
            "aplican_al_journal_real": [
                "add_track", "insert", "remove", "move", "trim", "split",
                "lock", "ripple_trim", "roll", "slip", "slide",
                "undo", "redo", "snapshot", "commands[] (Command de douno-core)",
                "param color/audio/motion/vfx/3d/exportación vía SetParam -> Project.params (undo exacto)",
                "ECAP intent/mem/sem/ref/research.note/plan/budget/rev.delta vía params journalados",
                "proyecto real: open/create/save journal, register media (probe+hash, RegisterAsset), frame/viewer PNG real",
                "consumidor de params en preview/render/export + ex.out entrega real con recibo/QC en <sesion>/entregas/",
                "remove_track, import con probe real de contenedores (AddAsset), rename/mute/solo de pista",
                "ECAP intent/mem/sem/ref/research.note/plan/budget/rev.delta vía params journalados; exec/budget/historial persistidos en puente-estado.json"
            ],
            "abstienen_declarado": [
                "intenciones de superficie (workspace/espacio/cabezal/reproducir/pausar)",
                "cualquier kind sin op ni commands",
                "research.query busca memoria del proyecto+catalogo; lo externo se registra con research.note",
                "percepción sin datos: entidades/transcripción/píxeles si el proyecto no los trae"
            ],
        });
        b
    }

    /// Enruta y, si la revisión cambió, retiene su snapshot compacto
    /// para deltas IA. Devuelve (código, content-type, cuerpo).
    fn handle(&mut self, method: &str, raw_path: &str, body: &[u8]) -> (u16, &'static str, Vec<u8>) {
        let r = self.handle_inner(method, raw_path, body);
        // Contabilidad integral: cada intercambio IA/MCP (y la media
        // servida para percibir) cae en una fase del libro mayor.
        let path = raw_path.split('?').next().unwrap_or("/");
        if path.starts_with("/api/ai/") || path == "/mcp" || path.starts_with("/api/mcp/")
            || ((path == "/api/frame" || path == "/api/viewer") && r.1 == "image/png")
        {
            self.ai_calls += 1;
            self.ai_req_b += body.len() as u64;
            self.ai_resp_b += r.2.len() as u64;
            self.contabilizar(method, raw_path, body, &r);
        }
        self.registrar_estado();
        if path.starts_with("/api/") || path == "/mcp" {
            self.persistir_estado();
        }
        r
    }

    fn handle_inner(&mut self, method: &str, raw_path: &str, body: &[u8]) -> (u16, &'static str, Vec<u8>) {
        let inicio = Instant::now();
        let path = raw_path.split('?').next().unwrap_or("/");
        let json_resp = |puente: &Puente, code: u16, mut v: Value| {
            v["latency_ms"] = json!(inicio.elapsed().as_micros() as f64 / 1000.0);
            let _ = puente;
            (
                code,
                "application/json; charset=utf-8",
                serde_json::to_vec(&v).unwrap_or_else(|_| b"{\"ok\":false}".to_vec()),
            )
        };
        match (method, path) {
            ("GET", "/") | ("GET", "/index.html") => match std::fs::metadata(&self.shell) {
                Ok(m) if m.len() > MAX_SHELL => json_resp(
                    self,
                    500,
                    self.error(format!(
                        "la shell {} supera el límite de {} bytes",
                        self.shell.display(),
                        MAX_SHELL
                    )),
                ),
                Ok(_) => match std::fs::read(&self.shell) {
                    Ok(bytes) => (200, "text/html; charset=utf-8", bytes),
                    Err(e) => json_resp(
                        self,
                        500,
                        self.error(format!("no se pudo leer la shell {}: {e}", self.shell.display())),
                    ),
                },
                Err(e) => json_resp(
                    self,
                    500,
                    self.error(format!("la shell {} no existe: {e}", self.shell.display())),
                ),
            },
            ("GET", "/api/health") => {
                let v = self.health();
                json_resp(self, 200, v)
            }
            ("GET", "/api/state") => {
                let v = self.state();
                json_resp(self, 200, v)
            }
            ("GET", "/api/ai/catalog") => {
                let v = self.ai_catalog();
                json_resp(self, 200, v)
            }
            ("GET", "/api/ai/state") => {
                let (code, v) = self.ai_state(
                    query_u64(raw_path, "since"),
                    query_u64(raw_path, "ab"),
                );
                json_resp(self, code, v)
            }
            ("POST", "/api/ai/ecap") => {
                let req: Value = match serde_json::from_slice(body) {
                    Ok(v) => v,
                    Err(e) => {
                        return json_resp(
                            self,
                            400,
                            self.error(format!("ECAP JSON inválido ({{c,a,base_rev?}}): {e}")),
                        );
                    }
                };
                let (code, v) = self.ai_ecap(&req, body.len());
                json_resp(self, code, v)
            }
            ("GET", "/api/ai/perception") => {
                let lv_raw = query_str(raw_path, "lv");
                let lv = match lv_raw.as_deref() {
                    None => 0u8,
                    Some(t) => match t.parse::<u64>() {
                        Ok(n) if n <= 6 => n as u8,
                        _ => return json_resp(self, 400, self.error(format!("lv fuera de 0..6: {t}"))),
                    },
                };
                let opts = MediaOpts {
                    enabled: query_str(raw_path, "media")
                        .map(|t| !matches!(t.as_str(), "0" | "false" | "no"))
                        .unwrap_or(true),
                    bytes: query_u64(raw_path, "media_bytes"),
                    frag_s: query_u64(raw_path, "frag_s"),
                };
                // Cache de evidencias tambien por HTTP: ?have=sha16,..
                // omite el payload que el cliente ya tiene;
                // ?ev_sha=sha lo recupera verificado entre sesiones.
                let mut a_ev = json!({"lv": lv, "media": opts.enabled});
                if let Some(t) = query_str(raw_path, "tgt") { a_ev["tgt"] = json!(t); }
                if let Some(at) = query_u64(raw_path, "at") { a_ev["at"] = json!(at); }
                if let Some(b) = opts.bytes { a_ev["media_bytes"] = json!(b); }
                if let Some(f) = opts.frag_s { a_ev["frag_s"] = json!(f); }
                if let Some(h) = query_str(raw_path, "have") {
                    a_ev["have"] = json!(h.split(',').filter(|x| !x.is_empty())
                        .collect::<Vec<_>>());
                }
                if let Some(e) = query_str(raw_path, "ev_sha") { a_ev["ev_sha"] = json!(e); }
                if let Some((code, v)) = self.evidencia_buscar("perception.get", &a_ev) {
                    let ref_b = self.ref_verboso();
                    return json_resp(self, code, con_medicion(v, ref_b, json!({})));
                }
                let (code, v) = self.ai_perception(
                    lv,
                    query_str(raw_path, "tgt").as_deref(),
                    query_u64(raw_path, "at"),
                    opts,
                );
                let (code, mut v) = self.evidencia_guardar("perception.get", &a_ev, code, v);
                if v.get("m").is_none() {
                    let ref_b = self.ref_verboso();
                    v = con_medicion(v, ref_b, json!({}));
                }
                json_resp(self, code, v)
            }
            ("GET", "/api/ai/exec") => {
                let (code, v) = self.ai_exec(query_u64(raw_path, "since"));
                json_resp(self, code, v)
            }
            ("GET", "/api/ai/budget") => {
                let v = self.ai_budget();
                json_resp(self, 200, v)
            }
            ("POST", "/api/ai/plan") => {
                let req: Value = match serde_json::from_slice(body) {
                    Ok(v) => v,
                    Err(e) => {
                        return json_resp(
                            self,
                            400,
                            self.error(format!(
                                "plan IA JSON inválido ({{base_rev,ops:[{{c,a}}]}}): {e}"
                            )),
                        );
                    }
                };
                let (code, v) = self.ai_plan(&req, None, body.len(), "plan");
                json_resp(self, code, v)
            }
            ("POST", "/api/export/cola") => {
                let req: Value = match serde_json::from_slice(body) {
                    Ok(v) => v,
                    Err(e) => return json_resp(self, 400,
                        self.error(format!("cola JSON inválido ({{cola:[{{out,preset?,draft?}}]|true}}): {e}"))),
                };
                let (code, v) = self.cola_arrancar(&req);
                json_resp(self, code, v)
            }
            ("GET", "/api/export/cola") => {
                let (code, v) = self.cola_estado();
                json_resp(self, code, v)
            }
            ("POST", "/api/export/cola/cancelar") => {
                let (code, v) = self.cola_cancelar();
                json_resp(self, code, v)
            }
            ("GET", "/api/mcp/manifest") => {
                let v = self.mcp_manifest();
                json_resp(self, 200, v)
            }
            ("POST", "/mcp") => {
                let (code, bytes) = self.mcp(body);
                (code, "application/json; charset=utf-8", bytes)
            }
            ("POST", "/api/intent") => {
                let intent: Intent = match serde_json::from_slice(body) {
                    Ok(i) => i,
                    Err(e) => {
                        return json_resp(
                            self,
                            400,
                            self.error(format!(
                                "intención JSON inválida (se espera {{kind,label,op|commands}}): {e}"
                            )),
                        );
                    }
                };
                if intent.kind.trim().is_empty() || intent.label.trim().is_empty() {
                    return json_resp(
                        self,
                        400,
                        self.error("kind y label son obligatorios y no vacíos".to_string()),
                    );
                }
                let (code, v) = self.aplicar(intent);
                json_resp(self, code, v)
            }
            ("GET", "/api/project") => {
                let v = self.proyecto_json();
                json_resp(self, 200, v)
            }
            ("POST", "/api/project/open") => {
                let req: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
                let (code, v) = self.proyecto_abrir(&req);
                json_resp(self, code, v)
            }
            ("POST", "/api/project/save") => {
                let (code, v) = self.proyecto_guardar();
                json_resp(self, code, v)
            }
            ("GET", "/api/media") => {
                let p = self.session.project();
                let mut v = self.base();
                v["media"] = json!(p.assets.iter().map(|a| self.media_json(a)).collect::<Vec<_>>());
                json_resp(self, 200, v)
            }
            ("POST", "/api/media/register") => {
                let req: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
                let (code, v) = self.media_registrar(&req);
                json_resp(self, code, v)
            }
            ("GET", "/api/frame") => self.frame_asset(raw_path),
            ("GET", "/api/viewer") => self.frame_visor(raw_path),
            ("GET", "/api/fonts") => {
                let v = self.fuentes_json();
                json_resp(self, 200, v)
            }
            ("GET", ruta) if ruta.starts_with("/fonts/") => self.fuente_archivo(ruta),
            ("GET", _) | ("POST", _) => json_resp(
                self,
                404,
                self.error(format!(
                    "ruta no encontrada: {method} {path} (rutas: GET /, GET /api/health, GET /api/state, POST /api/intent, GET /api/ai/catalog, GET /api/ai/state, POST /api/ai/plan, POST /api/ai/ecap, GET /api/ai/perception?lv=0..6, GET /api/ai/exec?since=seq, GET /api/ai/budget, GET /api/mcp/manifest, POST /mcp, GET /api/project, POST /api/project/open, POST /api/project/save, GET /api/media, POST /api/media/register, GET /api/frame?asset=&at=, GET /api/viewer?frame=, GET /api/fonts, GET /fonts/<archivo>)"
                )),
            ),
            _ => json_resp(
                self,
                405,
                self.error(format!("método no permitido: {method} {path}")),
            ),
        }
    }
}


// ------------------------------------------- proyecto real / visor / fuentes
//
// Frente visor: la shell deja de ser demo cuando hay proyecto real.
// Abrir/guardar = journal douno-session (cada edición ya persiste como
// revisión inmutable; guardar publica snapshot). Registrar medio =
// probe + SHA-256 reales de douno-media-io y Command::RegisterAsset
// journalado (id = hash, como exige Preview). Frame = PNG decodificado
// de verdad; si no hay clip/medio, abstención nombrada y la shell
// declara visor demo CSS, nunca finge píxeles.

/// Proyecto real vacío: sin assets demo, pistas V1/A1 listas para
/// registrar medios. Es la base de `POST /api/project/open {create:true}`.
fn proyecto_vacio(nombre: &str) -> Project {
    Project {
        schema: SCHEMA,
        seed: 1,
        tone: if nombre.trim().is_empty() { "proyecto".to_string() } else { nombre.trim().to_string() },
        profile: OutputProfile { width: 1920, height: 1080, fps: Rational { num: 30, den: 1 } },
        music: PathBuf::new(),
        music_map: MusicMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "edit-puente (sin música)".to_string(),
            sample_rate: SR,
            duration: 0,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![],
        tracks: vec![
            Track { id: 1, kind: TrackKind::Video, clips: vec![] },
            Track { id: 2, kind: TrackKind::Audio, clips: vec![] },
        ],
        commands: vec![],
        notes: vec!["Proyecto real creado por edit-puente: sin material demo.".to_string()],
        params: Default::default(),
    }
}

fn hay_revisiones(dir: &Path) -> bool {
    std::fs::read_dir(dir).map(|rd| {
        rd.filter_map(|e| e.ok()).any(|e| {
            let n = e.file_name();
            let n = n.to_string_lossy();
            n.len() == 25 && n.ends_with(".json") && n[..20].chars().all(|c| c.is_ascii_digit())
        })
    }).unwrap_or(false)
}

const FUENTES_UI: [&str; 5] = ["editgeo", "editui", "editmono", "outfit", "inter"];

// Fuentes propias embebidas como texto base64 versionado: el puente las
// sirve aunque shell-html/fonts no viaje como binario en el snapshot.
// El directorio en disco, si existe, manda (permite sustituirlas).
const FUENTES_EMBEBIDAS: [(&str, &str); 7] = [
    ("EdiTGeo-Medium.woff2", include_str!("fonts_b64/EdiTGeo-Medium.woff2.b64")),
    ("EdiTGeo-Bold.woff2", include_str!("fonts_b64/EdiTGeo-Bold.woff2.b64")),
    ("EdiTUI-Regular.woff2", include_str!("fonts_b64/EdiTUI-Regular.woff2.b64")),
    ("EdiTUI-SemiBold.woff2", include_str!("fonts_b64/EdiTUI-SemiBold.woff2.b64")),
    ("EdiTUI-Bold.woff2", include_str!("fonts_b64/EdiTUI-Bold.woff2.b64")),
    ("EdiTMono-Regular.woff2", include_str!("fonts_b64/EdiTMono-Regular.woff2.b64")),
    ("EdiTMono-Bold.woff2", include_str!("fonts_b64/EdiTMono-Bold.woff2.b64")),
];

fn decodificar_b64(s: &str) -> Vec<u8> {
    fn valor(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0;
    for c in s.bytes() {
        if c == b'=' { break; }
        let Some(v) = valor(c) else { continue };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

fn fuente_embebida(nombre: &str) -> Option<Vec<u8>> {
    FUENTES_EMBEBIDAS.iter().find(|(n, _)| *n == nombre)
        .map(|(_, b64)| decodificar_b64(b64))
}
const MAX_FUENTE: u64 = 4 * 1024 * 1024;

fn fuente_permitida(nombre: &str) -> Option<&'static str> {
    let bajo = nombre.to_ascii_lowercase();
    if nombre.contains('/') || nombre.contains('\\') || nombre.contains("..") {
        return None;
    }
    let ctype = if bajo.ends_with(".woff2") {
        "font/woff2"
    } else if bajo.ends_with(".woff") {
        "font/woff"
    } else if bajo.ends_with(".ttf") {
        "font/ttf"
    } else if bajo.ends_with(".otf") {
        "font/otf"
    } else {
        return None;
    };
    if FUENTES_UI.iter().any(|f| bajo.contains(f)) { Some(ctype) } else { None }
}

/// Directorio de fuentes empaquetado: `shell-html/fonts` (propias)
/// o `assets/fonts` (Outfit/Inter OFL de respaldo) junto al repo
/// (crate/../../assets/fonts), junto al ejecutable o en el cwd.
/// Solo cuenta si contiene alguna fuente permitida; si no, None y el
/// fallback del sistema se declara en /api/fonts (nunca en silencio).
fn dir_fuentes_empaquetadas() -> Option<PathBuf> {
    let mut candidatos = vec![PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fonts"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidatos.push(dir.join("assets/fonts"));
            candidatos.push(dir.join("../assets/fonts"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidatos.push(cwd.join("assets/fonts"));
    }
    candidatos.into_iter().find(|dir| {
        std::fs::read_dir(dir).map(|rd| rd.filter_map(|e| e.ok()).any(|e| {
            fuente_permitida(&e.file_name().to_string_lossy()).is_some()
        })).unwrap_or(false)
    })
}

/// EDIT_UI_FONT_DIR/--font-dir manda; sin él, shell-html/fonts
/// empaquetado; sin archivos en ninguno, None = fallback declarado.
fn resolver_font_dir(explicito: Option<PathBuf>) -> Option<PathBuf> {
    explicito.or_else(dir_fuentes_empaquetadas)
}

impl Puente {
    fn media_json(&self, a: &Asset) -> Value {
        let existe = a.path.is_file();
        json!({
            "id": a.id,
            "path": a.path.display().to_string(),
            "nombre": a.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            "existe_en_disco": existe,
            "real": existe && a.id.len() == 64 && a.id.bytes().all(|b| b.is_ascii_hexdigit()),
            "has_audio": a.map.has_audio,
            "duration_samples": a.map.duration,
            "duration_s": a.map.duration as f64 / SR as f64,
            "analyzer": a.map.analyzer,
        })
    }

    fn proyecto_json(&self) -> Value {
        let p = self.session.project();
        let mut b = self.base();
        b["dir"] = json!(self.session_dir.display().to_string());
        b["tone"] = json!(p.tone);
        b["profile"] = json!({"width": p.profile.width, "height": p.profile.height,
            "fps": {"num": p.profile.fps.num, "den": p.profile.fps.den}});
        b["media"] = json!(p.assets.iter().map(|a| self.media_json(a)).collect::<Vec<_>>());
        b["media_reales"] = json!(p.assets.iter().filter(|a| a.path.is_file()).count());
        b["tracks"] = json!(p.tracks.iter().map(|t| json!({
            "id": t.id,
            "kind": serde_json::to_value(&t.kind).unwrap_or(Value::Null),
            "clips": t.clips.iter().map(|c| json!({
                "id": c.id, "asset_id": c.asset_id, "start_frame": c.start_frame,
                "frames": c.frames, "source_start": c.source_start, "locked": c.locked,
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>());
        b["visor"] = json!({
            "frame_real": "GET /api/viewer?frame=N (PNG) · GET /api/frame?asset=ID&at=SEG",
            "sin_clip": "abstención nombrada; la shell declara visor demo CSS",
        });
        b
    }

    /// POST /api/project/open {dir, create?, nombre?}
    fn proyecto_abrir(&mut self, req: &Value) -> (u16, Value) {
        let Some(dir_txt) = req.get("dir").and_then(Value::as_str).filter(|d| !d.trim().is_empty()) else {
            return (400, self.error("open necesita {dir: ruta del proyecto/journal}".into()));
        };
        let dir = PathBuf::from(dir_txt.trim());
        let crear = req.get("create").and_then(Value::as_bool).unwrap_or(false);
        let nombre = req.get("nombre").and_then(Value::as_str).unwrap_or("");
        // Mismo proyecto ya abierto: no se reabre (el lock es nuestro).
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        if canon(&dir) == canon(&self.session_dir) {
            let mut b = self.proyecto_json();
            b["ya_abierto"] = json!(true);
            return (200, b);
        }
        let nueva = if hay_revisiones(&dir) {
            Session::open(&dir).map_err(|e| format!("no se pudo abrir {}: {e}", dir.display()))
        } else if crear {
            if dir.exists() && std::fs::read_dir(&dir).map(|mut r| r.next().is_some()).unwrap_or(true) {
                Err(format!("{} existe con contenido ajeno y sin revisiones; no se toca nada", dir.display()))
            } else {
                if dir.exists() { let _ = std::fs::remove_dir(&dir); }
                if let Some(padre) = dir.parent().filter(|p| !p.as_os_str().is_empty()) {
                    let _ = std::fs::create_dir_all(padre);
                }
                Session::create(&dir, proyecto_vacio(nombre))
                    .map_err(|e| format!("no se pudo crear el proyecto en {}: {e}", dir.display()))
            }
        } else {
            Err(format!("{} no contiene un journal de proyecto; manda create:true para crear uno real vacío", dir.display()))
        };
        match nueva {
            Ok(session) => {
                // Sustituir suelta la sesión anterior (libera su lock);
                // su journal en disco queda intacto y reabrible.
                self.session = session;
                self.session_dir = dir;
                self.cargar_cache_evidencias();
                self.historial.clear();
                self.abstenciones.clear();
                self.preview = None;
                self.registrar_estado();
                let mut b = self.proyecto_json();
                b["abierto"] = json!(true);
                (200, b)
            }
            Err(e) => (422, self.error(e)),
        }
    }

    /// POST /api/project/save — snapshot journalado. Cada edición ya
    /// persistió como revisión; guardar deja checkpoint verificable.
    fn proyecto_guardar(&mut self) -> (u16, Value) {
        match self.session.snapshot() {
            Ok(()) => {
                let mut b = self.proyecto_json();
                b["guardado"] = json!(true);
                b["nota"] = json!("snapshot publicado; cada edición ya era revisión inmutable en disco");
                (200, b)
            }
            Err(e) => (422, self.error(format!("guardar rechazado por el motor: {e}"))),
        }
    }

    /// POST /api/media/register {path, insert?, track?}
    fn media_registrar(&mut self, req: &Value) -> (u16, Value) {
        let Some(ruta_txt) = req.get("path").and_then(Value::as_str).filter(|d| !d.trim().is_empty()) else {
            return (400, self.error("register necesita {path: ruta local del medio}".into()));
        };
        let ruta = match std::fs::canonicalize(ruta_txt.trim()) {
            Ok(r) if r.is_file() => r,
            Ok(_) => return (422, self.error(format!("{ruta_txt} no es un archivo"))),
            Err(e) => return (422, self.error(format!("medio no accesible {ruta_txt}: {e}"))),
        };
        // Raíz permitida: --media-root/$EDIT_MEDIA_ROOT o $HOME. El puente
        // es localhost, pero registrar fuera de la raíz se rechaza igual:
        // nada de servir frames de rutas arbitrarias del sistema.
        let raiz = self.media_root.clone()
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from));
        if let Some(raiz) = raiz {
            match std::fs::canonicalize(&raiz) {
                Ok(raiz) if ruta.starts_with(&raiz) => {}
                Ok(raiz) => return (403, self.error(format!(
                    "medio fuera de la raíz permitida {} (ajusta --media-root/EDIT_MEDIA_ROOT): {}",
                    raiz.display(), ruta.display()))),
                Err(e) => return (422, self.error(format!("raíz de medios inválida {}: {e}", raiz.display()))),
            }
        }
        // Probe real primero (cámara/reconocimiento: geometría, fps,
        // códecs, duración); ffprobe solo como excepción declarada si
        // el probe propio no mide duración en este archivo.
        let probe_real = probe_import(&ruta).ok();
        let ((duracion, has_audio), decision) = match &probe_real {
            Some(pr) => ((pr.duracion, pr.has_audio), douno_media_io::motor::Decision {
                motor: douno_media_io::motor::Motor::Nativo, excepcion: false,
                motivo: format!("probe propio: {}", pr.descripcion),
            }),
            None => match douno_media_io::probe_con_decision(&ruta) {
                Ok(x) => x,
                Err(e) => return (422, self.error(format!(
                    "archivo corrupto o no es material de edición: {} ({e})", ruta.display()))),
            },
        };
        if duracion == 0 {
            return (422, self.error(format!(
                "archivo corrupto o truncado: {} sin duración medible; no se registra", ruta.display())));
        }
        let hash = match douno_media_io::hash(&ruta) {
            Ok(h) => h,
            Err(e) => return (422, self.error(format!("no se pudo hashear {}: {e}", ruta.display()))),
        };
        let motor_probe = match decision.motor {
            douno_media_io::motor::Motor::Nativo => "nativo",
            douno_media_io::motor::Motor::Ffmpeg => "ffmpeg-excepcion-declarada",
            douno_media_io::motor::Motor::Craft => "craft-opt-in",
        };
        let ya = self.session.project().assets.iter().find(|a| a.id == hash).cloned();
        let mut cmds: Vec<Command> = vec![];
        if ya.is_none() {
            cmds.push(Command::RegisterAsset { asset: Asset {
                id: hash.clone(),
                path: ruta.clone(),
                map: ClipMap {
                    schema: SCHEMA,
                    hash: hash.clone(),
                    analyzer: match &probe_real { Some(pr) => format!("edit-puente registro real {}", pr.resumen()), None => format!("edit-puente registro real (probe {motor_probe})") },
                    duration: duracion,
                    motion: vec![],
                    scene_candidates: vec![],
                    voice_candidates: vec![],
                    has_audio,
                },
            }});
        }
        let insertar = req.get("insert").and_then(Value::as_bool).unwrap_or(false);
        let mut clip_id: Option<u64> = None;
        if insertar {
            let p = self.session.project();
            let track_req = req.get("track").and_then(Value::as_u64);
            let track_id = match track_req {
                Some(t) if p.tracks.iter().any(|x| x.id == t && x.kind == TrackKind::Video) => t,
                Some(t) => return (422, self.error(format!("track {t} no es una pista de vídeo del proyecto"))),
                None => match p.tracks.iter().find(|x| x.kind == TrackKind::Video) {
                    Some(t) => t.id,
                    None => {
                        let id = self.siguiente_id_pista();
                        cmds.push(Command::AddTrack { id, kind: TrackKind::Video });
                        id
                    }
                },
            };
            let inicio = p.tracks.iter().find(|x| x.id == track_id)
                .map(|t| t.clips.iter().map(|c| c.start_frame + c.frames).max().unwrap_or(0))
                .unwrap_or(0);
            let frames = p.profile.frame_at(duracion);
            if frames == 0 {
                return (422, self.error("medio más corto que un frame del perfil; registrado sin insertar".into()));
            }
            let id = self.siguiente_id_clip();
            clip_id = Some(id);
            cmds.push(Command::Insert { track: track_id, clip: Clip {
                id, asset_id: hash.clone(), start_frame: inicio, frames,
                source_start: 0, locked: false,
            }});
        }
        if !cmds.is_empty() {
            if let Err(e) = self.session.edit(cmds) {
                return (422, self.error(format!("el motor rechazó el registro y no se publicó revisión: {e}")));
            }
        }
        let asset = self.session.project().assets.iter().find(|a| a.id == hash).cloned();
        let mut b = self.base();
        b["applied"] = json!(ya.is_none() || clip_id.is_some());
        b["ya_registrado"] = json!(ya.is_some());
        b["motor_probe"] = json!(motor_probe);
        b["probe"] = probe_real.as_ref().map(|pr| pr.json()).unwrap_or(Value::Null);
        b["motivo_probe"] = json!(decision.motivo);
        b["clip_id"] = json!(clip_id);
        if let Some(a) = asset { b["media"] = self.media_json(&a); }
        (200, b)
    }

    /// PNG de un frame real. Err = (código, motivo nombrado).
    fn frame_png(&mut self, asset_id: &str, sample: u64, w: u32, h: u32)
        -> Result<Vec<u8>, (u16, String)>
    {
        let asset = self.session.project().assets.iter()
            .find(|a| a.id == asset_id).cloned()
            .ok_or((404, format!("asset no registrado en el proyecto: {asset_id}")))?;
        if !asset.path.is_file() {
            return Err((422, format!(
                "abstención declarada: el asset {} apunta a {} que no existe en disco (¿demo?); no se fingen píxeles",
                asset.id, asset.path.display())));
        }
        if sample >= asset.map.duration {
            return Err((422, format!(
                "instante fuera del medio: muestra {sample} >= duración {} ({:.3} s)",
                asset.map.duration, asset.map.duration as f64 / SR as f64)));
        }
        let fps = match self.session.project().profile.fps.num {
            24 | 30 | 60 => self.session.project().profile.fps.num,
            _ => 30,
        };
        let spec = douno_media_io::preview::Spec {
            width: w.clamp(160, 1280) & !1,
            height: h.clamp(90, 720) & !1,
            fps,
        };
        if self.preview.as_ref().map(|(s, _)| *s) != Some(spec) {
            let preview = douno_media_io::preview::Preview::new(spec, None, 64 * 1024 * 1024)
                .map_err(|e| (422, format!("preview rechazado: {e}")))?;
            self.preview = Some((spec, preview));
        }
        let (_, preview) = self.preview.as_mut().unwrap();
        let rgb = preview.frame(&asset, sample)
            .map_err(|e| (422, format!("decodificación del frame rechazada ({}): {e}", asset.path.display())))?;
        douno_media_io::png::codificar(spec.width, spec.height, &rgb, 3)
            .map_err(|e| (500, format!("codificación PNG del frame falló: {e}")))
    }

    /// GET /api/frame?asset=ID&at=SEG|sample=N&w=&h=
    fn frame_asset(&mut self, raw_path: &str) -> (u16, &'static str, Vec<u8>) {
        let Some(asset_id) = query_str(raw_path, "asset") else {
            return (400, "application/json; charset=utf-8",
                serde_json::to_vec(&self.error("frame necesita ?asset=ID&at=SEG".into())).unwrap_or_default());
        };
        let sample = query_u64(raw_path, "sample")
            .or_else(|| query_str(raw_path, "at").and_then(|t| t.parse::<f64>().ok())
                .filter(|s| s.is_finite() && *s >= 0.0)
                .map(|s| (s * SR as f64) as u64))
            .unwrap_or(0);
        let w = query_u64(raw_path, "w").unwrap_or(960) as u32;
        let h = query_u64(raw_path, "h").unwrap_or(540) as u32;
        match self.frame_png(&asset_id, sample, w, h) {
            Ok(png) => (200, "image/png", png),
            Err((code, motivo)) => (code, "application/json; charset=utf-8",
                serde_json::to_vec(&self.error(motivo)).unwrap_or_default()),
        }
    }

    /// GET /api/viewer?frame=N&w=&h= — clip de vídeo superior en N.
    fn frame_visor(&mut self, raw_path: &str) -> (u16, &'static str, Vec<u8>) {
        let frame = query_u64(raw_path, "frame")
            .or_else(|| query_str(raw_path, "at").and_then(|t| t.parse::<f64>().ok())
                .filter(|s| s.is_finite() && *s >= 0.0)
                .map(|s| (s * self.session.project().profile.fps.num as f64
                    / self.session.project().profile.fps.den as f64) as u64))
            .unwrap_or(0);
        let p = self.session.project().clone();
        let elegido = p.tracks.iter().rev()
            .filter(|t| t.kind == TrackKind::Video)
            .find_map(|t| t.clips.iter().find(|c| c.start_frame <= frame && frame < c.start_frame + c.frames));
        let Some(clip) = elegido else {
            return (404, "application/json; charset=utf-8", serde_json::to_vec(&self.error(format!(
                "abstención declarada: hueco sin clip de vídeo en el frame {frame} del proyecto; el visor no inventa imagen"))).unwrap_or_default());
        };
        // Preview=export: el visor consume la rampa tau journalada
        // (speed/speed_ramp) con el mismo muestreo del motor.
        let sample = match douno_export::consumidor::muestra_visor(&p, clip, frame - clip.start_frame) {
            Ok(s) => s,
            Err(e) => {
                return (404, "application/json; charset=utf-8", serde_json::to_vec(&self.error(format!(
                    "abstención declarada: {e}; el visor no inventa imagen"))).unwrap_or_default());
            }
        };
        let w = query_u64(raw_path, "w").unwrap_or(960) as u32;
        let h = query_u64(raw_path, "h").unwrap_or(540) as u32;
        match self.frame_png(&clip.asset_id.clone(), sample, w, h) {
            Ok(png) => (200, "image/png", png),
            Err((code, motivo)) => (code, "application/json; charset=utf-8",
                serde_json::to_vec(&self.error(motivo)).unwrap_or_default()),
        }
    }


    /// Entrega la imagen real del clip de vídeo superior en
    /// `frame` como content block PNG acotado: asset PPM directo
    /// (declarado imagen fija) o frame decodificado del visor
    /// (Preview propio). Hueco/sin archivo = Err nombrado.
    fn entregar_frame(
        &mut self,
        acc: &mut MediaAcc,
        kind: &str,
        frame: u64,
        clips: &[(bool, u64, String, u64, u64, u64)],
        assets: &[(String, PathBuf)],
        profile: &OutputProfile,
        width: u32,
    ) -> Result<bool, String> {
        let clip = clips.iter().rev()
            .find(|(video, _, _, start, frames, _)| *video && *start <= frame && frame < start + frames)
            .ok_or_else(|| format!("hueco sin clip de video en el frame {frame}: no se inventa imagen"))?;
        let (_, _, asset_id, start, _, source_start) = clip.clone();
        let path = assets.iter().find(|(id, _)| *id == asset_id).map(|(_, p)| p.clone());
        if let Some(path) = &path {
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ppm")) && path.exists() {
                let (w, h, rgb) = leer_ppm(path)?;
                // Imagen fija: se reduce al ancho pedido declarado.
                let (dw, dh, drgb) = douno_core::mcp_contract::downscale_rgb(w, h, &rgb, width as usize);
                return Ok(push_rgb_image(acc, kind, frame, dw, dh, &drgb,
                    "asset PPM real (imagen fija del asset, no frame decodificado de video)"));
            }
        }
        let sample = source_start + profile.samples_at(frame - start);
        let h = ((width * profile.height.max(1)) / profile.width.max(1)).clamp(90, 720) & !1;
        let w = width.clamp(160, 1280) & !1;
        let png = self.frame_png(&asset_id, sample, w, h).map_err(|(_, m)| m)?;
        if png.len() <= acc.remaining() {
            return Ok(acc.push_image(kind, frame, &png, w, h, "frame decodificado del visor (Preview propio)"));
        }
        // No cabe: decodificar y reducir geometría declarada.
        let dec = douno_media_io::png::png_decodificar_rgba(&png)
            .map_err(|e| format!("PNG del visor no decodificable para reducir: {e}"))?;
        let rgb: Vec<u8> = dec.rgba.chunks_exact(4).flat_map(|px| [px[0], px[1], px[2]]).collect();
        Ok(push_rgb_image(acc, kind, frame, dec.ancho as usize, dec.alto as usize, &rgb,
            "frame decodificado del visor, geometria reducida por presupuesto"))
    }

    /// GET /api/fonts — estado honesto de fuentes UI.
    fn fuentes_json(&self) -> Value {
        let mut presentes: Vec<String> = vec![];
        let mut licencias: Vec<String> = vec![];
        if let Some(dir) = &self.font_dir {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.filter_map(|e| e.ok()) {
                    let nombre = e.file_name().to_string_lossy().into_owned();
                    if fuente_permitida(&nombre).is_some() {
                        presentes.push(nombre);
                    } else if nombre.to_ascii_lowercase().contains("license")
                        || nombre.to_ascii_lowercase().contains("ofl") {
                        licencias.push(nombre);
                    }
                }
            }
        }
        for (nombre, _) in FUENTES_EMBEBIDAS {
            if !presentes.iter().any(|n| n == nombre) {
                presentes.push(nombre.to_string());
            }
        }
        presentes.sort();
        licencias.sort();
        let esperadas = ["EdiTGeo", "EdiTUI", "EdiTMono"];
        let faltantes: Vec<&str> = esperadas.iter().copied()
            .filter(|f| !presentes.iter().any(|n| n.to_ascii_lowercase().contains(&f.to_ascii_lowercase())))
            .collect();
        let origen = match &self.font_dir {
            None => "sin-directorio",
            Some(d) if d.ends_with("fonts") => "empaquetado shell-html/fonts o assets/fonts",
            Some(_) => "EDIT_UI_FONT_DIR/--font-dir",
        };
        let mut b = self.base();
        b["dir"] = json!(self.font_dir.as_ref().map(|d| d.display().to_string()));
        b["origen"] = json!(origen);
        b["presentes"] = json!(presentes);
        b["esperadas"] = json!(esperadas);
        b["faltantes"] = json!(faltantes);
        b["licencias_junto_a_fuentes"] = json!(licencias);
        b["fallback"] = json!(presentes.is_empty());
        b["nota"] = json!(if presentes.is_empty() {
            "sin fuentes EdiT propias en el directorio: la shell usa el fallback del sistema, declarado"
        } else {
            "fuentes propias EdiT Geo/UI/Mono (OFL 1.1, OFL.txt junto a ellas) servidas en /fonts/<archivo>; Outfit/Inter solo respaldo"
        });
        b
    }

    /// GET /fonts/<archivo> — solo basenames permitidos, sin traversal.
    fn fuente_archivo(&self, path: &str) -> (u16, &'static str, Vec<u8>) {
        let nombre = path.strip_prefix("/fonts/").unwrap_or("");
        let Some(ctype) = fuente_permitida(nombre) else {
            return (404, "application/json; charset=utf-8",
                serde_json::to_vec(&self.error(format!("fuente no permitida: {nombre}"))).unwrap_or_default());
        };
        if let Some(dir) = &self.font_dir {
            let ruta = dir.join(nombre);
            if let Ok(m) = std::fs::metadata(&ruta) {
                if m.is_file() && m.len() <= MAX_FUENTE {
                    return match std::fs::read(&ruta) {
                        Ok(bytes) => (200, ctype, bytes),
                        Err(e) => (500, "application/json; charset=utf-8",
                            serde_json::to_vec(&self.error(format!("no se pudo leer la fuente {nombre}: {e}"))).unwrap_or_default()),
                    };
                }
            }
        }
        match fuente_embebida(nombre) {
            Some(bytes) => (200, ctype, bytes),
            None => (404, "application/json; charset=utf-8",
                serde_json::to_vec(&self.error(format!("fuente no presente ni embebida: {nombre}"))).unwrap_or_default()),
        }
    }
}

// ------------------------------------------------- conectividad IA/MCP
//
// Contrato compacto tipado para que una IA conectada entienda EdiT sin
// gastar tokens en prosa: catálogo semántico con códigos cortos
// estables, estado compacto con delta por revisión, planes compuestos
// validados en seco y aplicados atómicamente, y MCP (JSON-RPC mínimo)
// reutilizando el mismo contrato. Detalle y ejemplos:
// IA-CONECTIVIDAD.md junto a este crate.
//
// Atomicidad verificada en el motor real: `Session::edit(commands[])`
// valida el lote sobre un clon (`commit` + `apply_batch` atómico de
// douno-timeline) y publica UNA revisión; si un comando falla no se
// publica nada. `undo`/`redo`/`snapshot` son commits separados, así
// que en un plan IA deben ir solos: mezclarlos con ed.* sería fingir
// una transacción que el motor no ofrece, y se rechaza por op.
// La simulación dry-run usa `douno_timeline::apply_batch` sobre un
// clon del proyecto: mismas reglas que al aplicar, sin duplicarlas.

const AI_V: u64 = 1;
const MAX_PLAN_OPS: usize = 64;
const MAX_HISTORIAL: usize = 128;

/// Tokens aproximados (chars/4, aquí bytes/4: el JSON compacto es
/// casi todo ASCII). Estimación declarada, no tokenizador exacto.
fn tk_aprox(bytes: usize) -> usize {
    bytes.div_ceil(4)
}

/// Añade medición `m:{b,tk,ref_b,ref_tk,save_pct,...extra}` donde
/// ref_* es el /api/state verboso actual: evidencia del ahorro (o de
/// su ausencia: save_pct puede ser negativo y se dice igual).
fn con_medicion(mut v: Value, ref_b: usize, extra: Value) -> Value {
    let mut m = json!({"b": 0, "tk": 0, "ref_b": ref_b, "ref_tk": tk_aprox(ref_b), "save_pct": 0});
    if let (Some(mo), Some(eo)) = (m.as_object_mut(), extra.as_object()) {
        for (k, val) in eo {
            mo.insert(k.clone(), val.clone());
        }
    }
    v["m"] = m;
    for _ in 0..6 {
        let b = serde_json::to_vec(&v).map(|x| x.len()).unwrap_or(0);
        if v["m"]["b"].as_u64() == Some(b as u64) {
            break;
        }
        v["m"]["b"] = json!(b);
        v["m"]["tk"] = json!(tk_aprox(b));
        v["m"]["save_pct"] = json!(if ref_b > 0 {
            ((ref_b as i64 - b as i64) * 100) / ref_b as i64
        } else {
            0
        });
    }
    v
}

/// Una capacidad del catálogo: (código, dominio, intención, args,
/// precondiciones, efecto, reversible, tokens est., estado, sinónimos).
/// Args: `nombre:tipo[rango]unidad`, `?` = opcional. Unidades:
/// f=frame@fps del perfil, s=muestra de audio (source_start), ids u64.
#[allow(clippy::type_complexity)]
const CATALOGO: &[(&str, &str, &str, &str, &str, &str, bool, u64, &str, [&str; 2])] = &[
    ("ed.trk+", "ed", "anadir pista", "id?:u64,k?:v|a", "id libre", "+1 pista vacia", true, 12, "aplica", ["pista nueva,anadir pista", "add track,new track"]),
    ("ed.trk-", "ed", "quitar pista con sus clips", "t:u64,cf:1", "pista existe, sin clips bloqueados; cf=confirm", "-1 pista", true, 12, "aplica", ["quitar pista,borrar pista", "remove track,delete track"]),
    ("ed.rename", "ed", "renombrar pista", "t:u64,nombre:str", "pista existe", "params[timeline|track:t|name]=nombre", true, 10, "aplica", ["renombrar pista,nombre pista", "rename track"]),
    ("au.trk", "au", "pista: gain/pan/mute/solo", "t:u64,n:gain_db|pan|mute|solo,v:val", "pista existe; rango motor", "params[audio|track:t|n]=v; consumidor mezcla", true, 12, "aplica", ["mute pista,solo pista,volumen pista", "track mute,track solo"]),
    ("ed.import", "ed", "importar material con probe real (mp4/mov/mkv/webm/y4m/wav/audio/imagen)", "path:str,id?:str", "archivo de material legible; id libre; corrupto=no-material rechaza nombrado", "+1 asset journalado (AddAsset) con geometria/fps/duracion/codec medidos y sha256", true, 16, "aplica", ["importar,anadir material,importar video", "import,add media"]),
    ("ed.ins", "ed", "insertar clip", "t:u64,id:u64,as:str|idx,s:u64f,f:u64f>0,ss?:u64s,lk?:bool", "pista y asset existen; sin solape; rango fuente dentro del asset", "+1 clip", true, 22, "aplica", ["insertar,meter clip", "insert,add clip"]),
    ("ed.rm", "ed", "quitar clip", "t:u64,c:u64,cf:1", "clip existe y no bloqueado; cf=confirm obligatorio", "-1 clip", true, 12, "aplica", ["borrar,quitar,eliminar clip", "remove,delete clip"]),
    ("ed.mv", "ed", "mover clip", "t:u64,c:u64,s:u64f", "clip no bloqueado; destino sin solape", "c.s=s", true, 12, "aplica", ["mover,desplazar", "move,shift clip"]),
    ("ed.trim", "ed", "recortar clip", "t:u64,c:u64,ss:u64s,f:u64f>0", "clip no bloqueado; fuente dentro del asset; sin solape", "c.ss=ss,c.f=f", true, 14, "aplica", ["recortar,ajustar duracion", "trim,crop clip"]),
    ("ed.split", "ed", "cortar clip en frame", "t:u64,c:u64,at:u64f,nid?:u64", "at interior estricto (c.s,c.s+c.f); clip no bloqueado; nid libre", "clip partido en 2 en at", true, 14, "aplica", ["cortar,dividir,partir", "split,cut"]),
    ("ed.lock", "ed", "bloquear/desbloquear clip", "t:u64,c:u64,lk:bool", "clip existe", "c.lk=lk; bloqueado rechaza mutaciones", true, 12, "aplica", ["bloquear,proteger", "lock,unlock"]),
    ("ed.ripple", "ed", "ripple trim: cambia duracion y desplaza siguientes", "t:u64,c:u64,d:i64f!=0", "clip y siguientes no bloqueados; f+d>0", "c.f+=d; clips tras c se desplazan d", true, 12, "aplica", ["ripple,recorte en cadena", "ripple trim"]),
    ("ed.roll", "ed", "roll: mueve corte entre 2 clips adyacentes", "t:u64,l:u64,r:u64,d:i64f!=0", "l y r adyacentes (l fin=r inicio), no bloqueados, duraciones>0", "l.f+=d,r.s+=d,r.f-=d", true, 14, "aplica", ["roll,mover corte", "roll edit"]),
    ("ed.slip", "ed", "slip: desplaza fuente sin mover clip", "t:u64,c:u64,d:i64f!=0", "clip no bloqueado; fuente dentro del asset", "c.ss+=d frames en muestras", true, 12, "aplica", ["slip,deslizar fuente", "slip"]),
    ("ed.slide", "ed", "slide: mueve clip entre vecinos adyacentes", "t:u64,l:u64,c:u64,r:u64,d:i64f!=0", "l,c,r adyacentes en cadena, no bloqueados", "l.f+=d,c.s+=d,r.s+=d,r.f-=d", true, 14, "aplica", ["slide,deslizar clip", "slide"]),
    ("jr.undo", "jr", "deshacer ultimo lote", "", "undo>0; debe ir solo en el plan", "cursor-1, rev+1", true, 8, "aplica", ["deshacer", "undo"]),
    ("jr.redo", "jr", "rehacer lote deshecho", "", "redo>0; debe ir solo en el plan", "cursor+1, rev+1", true, 8, "aplica", ["rehacer", "redo"]),
    ("jr.snap", "jr", "snapshot del journal", "", "debe ir solo en el plan", "rev+1 con estado materializado verificable", false, 8, "aplica", ["snapshot,guardar estado", "snapshot,checkpoint"]),
    ("co.adj", "co", "parametro de color (exposicion, ruedas, LUT...)", "n:str,v:num|str|bool|[num]|null,tgt?:str", "rango motor (cap.require); tgt def proyecto|clip:N|track:N|bus:x", "params[color|tgt|n]=v; null borra", true, 14, "aplica", ["color,exposicion,contraste", "color,exposure,grade"]),
    ("au.adj", "au", "parametro de audio (gain dB, pan, EQ...)", "n:str,v:num|str|bool|[num]|null,tgt?:str", "rango motor (cap.require); tgt def proyecto|clip:N|track:N|bus:x", "params[audio|tgt|n]=v; null borra", true, 14, "aplica", ["audio,volumen,ganancia", "audio,gain,pan"]),
    ("mo.adj", "mo", "parametro motion (opacidad, posicion, keyframes...)", "n:str,v:num|str|bool|[num]|null,tgt?:str", "rango motor (cap.require); tgt def proyecto|clip:N|track:N|bus:x", "params[motion|tgt|n]=v; null borra", true, 14, "aplica", ["motion,opacidad,animacion", "motion,opacity,keyframe"]),
    ("vx.adj", "vx", "parametro VFX/efecto", "n:str,v:num|str|bool|[num]|null,tgt?:str", "rango motor (cap.require); tgt def proyecto|clip:N|track:N|bus:x", "params[vfx|tgt|n]=v; null borra", true, 14, "aplica", ["vfx,efecto,filtro", "vfx,effect,filter"]),
    ("d3.adj", "d3", "parametro 3D (transform, material, luz, camara...)", "n:str,v:num|str|bool|[num]|null,tgt?:str", "rango motor (cap.require); tgt def proyecto|clip:N|track:N|bus:x", "params[3d|tgt|n]=v; null borra", true, 14, "aplica", ["3d,camara,luz,material", "3d,camera,light,material"]),
    ("ex.out", "ex", "exportar: param de entrega O entrega real con recibo/QC", "n:preset|canales(2|5.1)|vfr([pts48k])|cola([{out,preset?,draft?}])|...,v:val | out:str,preset?,draft? | cola:true|[{out,preset?,draft?}]", "con out/cola: va solo en el plan; entregas/ sin sobrescribir; 5.1 solo master/png WAV, VFR solo distribucion", "params[export|proyecto|n]=v (undo) | entrega/cola real consumiendo params + recibo.json+QC re-decodificado", true, 20, "aplica", ["exportar,entregar,render", "export,deliver,render"]),
    ("ed.dup", "ed", "duplicar clip en destino libre", "t:u64,c:u64,s:u64f,nid?:u64", "clip existe; destino sin solape; nid libre", "+1 clip copia (asset/fuente/duracion)", true, 14, "aplica", ["duplicar,copiar clip", "duplicate,copy clip"]),
    ("ed.mark", "ed", "marcador de timeline (null borra)", "id:str,at:u64f,txt?:str", "id no vacio", "params[timeline|proyecto|marker:id]=at; texto en marker:id:txt", true, 12, "aplica", ["marcador,marca", "marker"]),
    ("ed.trans", "ed", "transicion en corte del clip", "c:u64,k:str,f:u64f", "clip existe; f>0", "params[timeline|clip:c|transition]=k, transition_frames=f", true, 14, "aplica", ["transicion,disolucion", "transition,dissolve"]),
    ("ed.speed", "ed", "velocidad/retime del clip: constante o rampa curva tau", "c:u64,v:num!=0 | c:u64,ramp:[[frame,rate]..]", "clip existe; |v|<=8; ramp 1..256 claves frame local creciente desde 0, rate -8..8 (0=freeze); v y ramp excluyentes", "params[timeline|clip:c|speed|speed_ramp]; consumidor tau en visor y export, audio WSOLA por media", true, 14, "aplica", ["velocidad,camara lenta,reversa,rampa velocidad", "speed,retime,reverse,speed ramp"]),
    ("ed.lift", "ed", "lift de rango: quita [s,s+f) dejando hueco", "s:u64f,f:u64f>0,tr:[u64],cf:1", "pistas nombradas (alcance sync-lock); clips tocados no bloqueados; cf=confirm", "parte clips en bordes (derecha id nuevo), hueco en tr; undo exacto", true, 14, "aplica", ["lift,quitar rango hueco", "lift range"]),
    ("ed.extract", "ed", "extract de rango: quita [s,s+f) cerrando hueco", "s:u64f,f:u64f>0,tr:[u64],cf:1", "pistas nombradas (alcance sync-lock); clips tocados/desplazados no bloqueados; cf=confirm", "parte en bordes y desplaza siguientes -f solo en tr; undo exacto", true, 14, "aplica", ["extract,quitar rango cerrar", "extract range,ripple delete"]),
    ("org.tag", "org", "clasificar toma: rating/etiqueta de asset", "as:str,rating?:0..5|null,tag?:str,on?:bool", "asset existe; rating null borra; tag con on (def true)", "params[meta|asset:as|rating|tag:tag]; undo exacto", true, 12, "aplica", ["clasificar toma,rating,etiqueta", "rate take,tag asset"]),
    ("org.save", "org", "coleccion inteligente: guarda regla, no lista", "nombre:str,regla:{audio?,usado?,min_s?,max_s?,rating_min?,tag?,texto?,duplicados?}|null", "nombre valido; regla valida; null borra", "params[meta|coleccion:nombre|regla]=JSON; org.query la reevalua", true, 14, "aplica", ["coleccion inteligente,smart bin", "smart collection,smart bin"]),
    ("ed.sel", "ed", "seleccion y playhead compartidos", "c?:u64,at?:u64f", "al menos uno", "params[proyecto|proyecto|selection/playhead]", true, 10, "aplica", ["seleccionar,playhead,cabezal", "select,playhead"]),
    ("fx.add", "vx", "anadir efecto a la pila del clip (null quita)", "c:u64,fx:str,v?:num|bool|{json},cantidad?:0..1,color?,pluma?", "clip existe; fx keying/mascara/grano o pila desenfoque/vineta/nitidez/glitch...", "params[vfx|clip:c|fx:nombre]=v|true + fx:nombre:campo; consumidor efectos/fx_clip/grano", true, 14, "aplica", ["efecto,anadir efecto,pila", "effect,add effect,stack"]),
    ("fx.byp", "vx", "bypass/activar efecto de la pila", "c:u64,fx:str,on:bool", "efecto declarado con fx.add", "params[vfx|clip:c|fx:nombre:bypass]=!on", true, 12, "aplica", ["bypass,desactivar efecto", "bypass,disable effect"]),
    ("mo.kf", "mo", "keyframe de propiedad en frame (null borra)", "tgt:str,prop:str,at:u64f,v:val", "prop no vacia", "params[motion|tgt|kf:prop@at]=v", true, 14, "aplica", ["keyframe,clave,animar", "keyframe,animate"]),
    ("mo.layer", "mo", "capa motion (null borra)", "id:str,k?:solido|elipse|linea|texto|humo|degradado|precomp,v?:val|{json},tipo?,color?,opacidad?,x?,y?,ancho?,alto?,texto?,inicio?,fin?,precomp?,desplazamiento_tiempo?,escala_tiempo?,tgt? (precomp def: mo.adj n=precomp:<id>,v={Scene}; curvas: layer:id:kf:prop@f=[v,x1,y1,x2,y2])", "id no vacio; precomp definida o abst en recibo", "params[motion|tgt|layer:id]=v|k + campos; consumidor capas_motion+precomps en preview/render/export", true, 12, "aplica", ["capa,precomposicion", "layer,precomp"]),
    ("sub.cue", "ex", "cue de subtitulo (null borra)", "id:str,s:u64f,f:u64f,txt:str", "f>0; txt no vacio", "params[subtitulos|cue:id|start/frames/text]", true, 16, "aplica", ["subtitulo,cue,texto", "subtitle,caption,cue"]),
    ("au.bus", "au", "bus de mezcla: gain/pan/mute/solo", "bus:str,n:gain_db|pan|mute|solo,v:val", "rango motor", "params[mezcla|bus:bus|n]=v", true, 12, "aplica", ["bus,mezclador,mute,solo", "bus,mixer,mute,solo"]),
    ("au.voice", "au", "voz EdiT/Kokoro abierta mexicana es-MX: catalogo 57 o cualquier id/mezcla/emocion", "catalogo_id?:str,mezcla?:{voz:peso}|spec,velocidad?:num,semitonos?:num,emocion?:str,intensidad?:num,peso_rr?:num,modismos_mex?:bool,pausas?:{frase,clausula},acento?:str,idioma?:str,texto?:str,out?:str,tgt?:str,+extra libre", "ningun tipo de voz se rechaza; peso_rr=2 defecto (R/rr pesada rɾ), modismos mexas y emocion centrada; velocidad/semitonos/peso_rr se acotan declarados; con texto/out sintetiza tras journalar", "params[voz|tgt|*] journalados undo exacto + WAV/recibo en voces/ (Kokoro Apache-2.0 si modelo instalado; si no fallback formantes declarado)", true, 24, "aplica", ["voz,narracion,locucion,doblaje,texto a voz,kokoro", "voice,narration,tts,dubbing,kokoro"]),
    ("vx.node", "vx", "nodo VFX del grafo (null borra)", "id:str,k?:keying|luma|mascara|grano|pila,v?:val|{json},cantidad?:0..1,color?,pluma?,tgt? (grafo nodal: vx.adj n=grafo,v={nodos:[{id,operacion:{op:entrada|ganancia|mezcla|desenfoque|desplazar|inpainting|...},entradas}],salida})", "id no vacio; grafo solo entrada imagen (profundidad/normal abstienen)", "params[vfx|tgt|node:id] + vfx|proyecto|grafo; consumidor efectos/fx_clip/grano + grafo tipado por canal RGB lineal", true, 14, "aplica", ["nodo,grafo vfx", "node,vfx graph"]),
    ("ir.sistema", "ir", "IR creativa unificada (grafos cooperativos + canal paralelo)", "v:{sistema}|str|null (grafos por dominio imagen_codigo/web/motion/vfx/escena3d/senales, puertos tipados, enlaces, canal lineal/no lineal)", "sistema valido tipado/aciclico o abst en recibo del consumidor; <=32768 chars", "params[ir|proyecto|sistema]=v; consumidor comun preview/export por nodo + canal en luz lineal; null borra", true, 16, "aplica", ["ir creativa,grafo cooperativo,canal paralelo", "creative ir,cooperative graph,parallel channel"]),
    ("d3.obj", "d3", "objeto 3D de la escena (null borra)", "id:str,k?:cubo|esfera|cilindro|cono|toro|plano,v?:val|{json},primitiva?,material?,pos?,escala?,color?,seleccion?:{vertices,caras}|[verts],modificadores?:[{tipo:subdividir|extruir_cara|proporcional|bisel|espejo,...}],tgt?", "id no vacio; seleccion/modificadores validados sobre malla convertida", "params[3d|tgt|obj:id] + campos; consumidor escenas3d con malla editada en preview/export", true, 14, "aplica", ["objeto 3d,escena", "3d object,scene"]),
    ("co.version", "co", "version de grade: guardar/activar/borrar foto del color de secuencia", "accion:guardar|activar|borrar,id:str", "id valido; activar exige version guardada", "params[color|proyecto|version:id]=JSON foto; activar restaura la foto en 1 lote (undo exacto), consumidor color de secuencia", true, 14, "aplica", ["version grade,guardar color", "grade version,save look"]),
    ("co.timeline", "co", "pila de color de secuencia (lote tipado)", "vars:{n:v} | n:str,v:val", "nombres de color validos (sin version:)", "params[color|proyecto|n]=v en lote; consumidor color global preview/export", true, 14, "aplica", ["color secuencia,pila color", "timeline color,adjustment"]),
    ("au.mix", "au", "mezcla completa: buses y pistas en lote tipado", "buses?:{bus:{gain_db?,pan?,mute?,solo?}},pistas?:{t:{gain_db?,pan?,mute?,solo?}}", "al menos un bus/pista; campos de mezcla validos", "params[mezcla|bus:b|n]+params[audio|track:t|n]; consumidor mezcla preview/export", true, 16, "aplica", ["mezcla completa,mixer", "mix,mixer"]),
    ("mo.motion", "mo", "motion del clip en lote tipado", "c:u64,vars:{n:v} | c:u64,n:str,v:val", "clip existe", "params[motion|clip:c|n]=v; consumidor motion preview/export", true, 14, "aplica", ["motion clip,transform", "clip motion,transform"]),
    ("mo.title", "mo", "titulo tipado (capa de texto; null borra)", "id:str,texto:str,x?,y?,ancho?,alto?,color?,opacidad?,inicio?,fin?,v?:null", "id y texto no vacios", "params[motion|proyecto|layer:id]=texto + campos; consumidor capas_motion en preview/export", true, 14, "aplica", ["titulo,texto pantalla", "title,lower third"]),
    ("fx.prim", "vx", "primitiva/clase de efecto abierta en el clip (null quita)", "c:u64,clase:str,v?:val,cantidad?,color?,pluma?", "clip existe; clase sin whitelist, el consumidor valida/abstiene nombrado", "params[vfx|clip:c|fx:clase]=v + campos; consumidor efectos/fx_clip", true, 14, "aplica", ["primitiva efecto,clase", "primitive,effect class"]),
    ("vx.matte", "vx", "matte/mascara tipada (null borra)", "id:str,c?:u64,cantidad?,pluma?,x?,y?,ancho?,alto?,invertir?,v?:null", "id no vacio; clip existe si c", "params[vfx|tgt|node:id]=mascara + campos; consumidor efectos/mascara preview/export", true, 14, "aplica", ["matte,mascara", "matte,mask"]),
    ("d3.scene", "d3", "escena 3D: objetos en lote tipado (camara/luz por defecto declaradas)", "objetos:[{id,k,campos?}]", "1..64 objetos con id/k validos", "params[3d|proyecto|obj:id]=k + campos; consumidor escenas3d preview/export", true, 18, "aplica", ["escena 3d,objetos", "3d scene,objects"]),
    ("ed.replace", "ed", "reemplazar fuente del clip conservando sitio/duracion", "t:u64,c:u64,as:str,ss?:u64s", "clip no bloqueado; asset existe", "clip con asset nuevo en el mismo start/frames (lote atomico, undo exacto)", true, 14, "aplica", ["reemplazar clip,fuente", "replace clip,source"]),
    ("ed.subclip", "ed", "subclip de organizacion: tramo fuente nombrado (null borra)", "id:str,as:str,nombre:str,s:u64f,f:u64f | id:str,v:null", "asset existe; f>s", "params[meta|subclip:id|asset/nombre/inicio/fin]; org.query lo lista", true, 14, "aplica", ["subclip,tramo", "subclip,subclip bin"]),

];


/// Familias ECAP/ESL: códigos compactos [código, args, st, efecto].
/// st: aplica (journala params) | lee (lectura/cómputo) | abst.
/// Se invocan por POST /api/ai/ecap {c,a,base_rev?} o MCP edit_ecap;
/// las mutaciones también entran en planes (atómicas con ed.*).
const ECAP: &[(&str, &str, &str, &str)] = &[
    ("research.note", "titulo:str,texto:str,fuente:str,conf?:0..1,decision?:adaptar|descartar|observar,id?,tgt?,evidencia? | legado n:str,v:str", "aplica", "investigacion del agente registrada con fuente/procedencia/confianza/decision en params+memoria operativa; EdiT sin red, texto acotado sin copias"),
    ("research.query", "q:str,lim?:1..32", "lee", "consulta compacta ordenada en research/ref(AV Signature)/sem/mem/intent/plan y catalogo; hits con decision/confianza"),
    ("research.get", "id?:str", "lee", "registros research.* compactos o uno completo por id"),
    ("ref.profile", "asset:str,nombre?:str,id?:str,decision?:adaptar|descartar|observar,rasgos?:{clave:decision}", "aplica", "AV Signature medida desde asset registrado: ritmo/cortes/paleta/loudness/evidencias temporales/rasgos, journalada troceada+memoria audiovisual; sin copiar contenido"),
    ("ref.set", "id:str,rasgo:str|*,decision:adaptar|descartar|observar,conf? | legado n:str,v:val", "aplica", "decision por rasgo de una firma AV (reescribe su journal) o param ref legado"),
    ("ref.get", "id?:str,compacto?:1,have?:[sha16],ev_sha?:sha", "lee", "firmas AV compactas, una completa por id, + params ref legados; evidencia cacheada sha256 persistente (have omite, ev_sha recupera)"),
    ("intent.set", "meta:str,prot?:[clave]", "aplica", "meta del video + variables protegidas en params intent|proyecto|*"),
    ("intent.get", "", "lee", "meta viva + protegidos y sus valores"),
    ("perception.get", "lv:0..6,tgt?:asset|clip:N,at?:u64f,media?:bool,media_bytes?:u64<=1048576,frag_s?:1..8,have?:[sha16],ev_sha?:sha", "lee", "percepcion selectiva + media real embebida lv3 imagenes PNG, lv5 fragmento frames+WAV, lv6 ambos (content blocks MCP); sin datos=abst nombrada; evidencia en cache unica sha256 entre sesiones (ev/have omite, ev_sha recupera; cache:hit|miss|corrupta)"),
    ("sem.set", "kind:persona|evento|relacion|objeto|accion|lugar|escena,nombre:str,tgt?:clip:N|asset:id|ref:id|proyecto,conf?,decision?,proc?,de/rel/a si relacion,evidencia?[{ini_f,fin_f}] | legado tgt,n,v", "aplica", "entidad/relacion narrativa suministrada con procedencia/confianza/decision/evidencia en params+memoria creativa; nunca inventada"),
    ("sem.get", "id?:str,kind?:str,decision?:str,tgt?:str", "lee", "registros sem.* compactos filtrables o uno completo + etiquetas legadas; sin datos abstiene nombrado"),
    ("plan.set", "goal:str,steps?:[str]", "aplica", "plan declarado en params plan|proyecto|goal/pasos"),
    ("plan.get", "", "lee", "plan.* guardado"),
    ("cap.require", "c:cod", "lee", "limites y alternativas de una capacidad"),
    ("mem.set", "k:creativa|audiovisual|operativa,n:str,v:val", "aplica", "memoria persistida en params memoria|k|n"),
    ("mem.get", "k?:creativa|audiovisual|operativa", "lee", "3 memorias (o una) desde params"),
    ("exec.log", "since?:seq", "lee", "operaciones IA aplicadas + elementos usados, delta por seq"),
    ("eval.q", "I,R,N,E,T,C:0..1|dims:{dim:0..1},w?:{wi,wr,wn,we,wt,wc},store?:1", "lee", "Q=wiI+wrR+wnN+weE+wtT-wcC; store=1 journala eval|proyecto|q"),
    ("rev.delta", "base_rev,vars:{dom|tgt|n:v}|[{d,tgt,n,v}],allow_partial?", "aplica", "direccion incremental: solo variables afectadas, respeta protegidos"),
    ("budget.set", "tk_max:num", "aplica", "limite integral de tokens en params budget|proyecto|tk_max; sobre el limite mutaciones y percepcion lv>=2 se bloquean (lecturas y budget.set nunca)"),
    ("budget.get", "", "lee", "libro integral por fase: catalogo/estado/delta/percepcion texto+media/plan/ecap/herramienta/razonamiento/reporte, formulas declaradas, total proyecto/sesion, resto y reporte compacto"),
    ("org.query", "coleccion?:str | audio?,usado?,min_s?,max_s?,rating_min?,tag?,texto?,duplicados?,lim?:1..256", "lee", "biblioteca evaluada: assets filtrados con rating/tags/usos (relaciones asset->clips), grupos duplicados por huella/ruta y colecciones guardadas; sin journal"),
    ("budget.usage", "input_tk?,output_tk?,razonamiento_tk?,fuente:str", "aplica", "usage declarado por el agente (su proveedor); solo razonamiento suma al total integral, nunca inventado; sin reporte=sin_reportar"),
    ("img.trace", "id:str,tgt?,umbral?:0..1,colores?:2..64,capas?:[{id,tipo,color,x,y,ancho,alto,opacidad}]", "aplica", "capas declaradas por el agente que componen como motion; sin capas abstiene, sin trazado medido fingido"),
    ("img.parts", "id:str,partes:[{id,tipo,color,x,y,ancho,alto}]", "aplica", "imagen en partes editables, cada parte capa motion independiente"),
    ("img.pieza", "id:str,pieza|payload|v:inline<=32768|null | ref_pieza:str,digest:sha256 | codigo?|svg?,inicio?,fin?,fps_num?,fps_den?,capas?", "aplica", "pieza imagen-codigo-web journalada (img|proyecto|pieza:id); con svg compone horneada cuadro a cuadro como capas motion"),
    ("comp.escena", "id:str,escena|payload|v:inline<=32768|null | ref_pieza:str,digest:sha256 | composicion:JSON | capas?:[{id,tipo,color,x,y,ancho,alto}],objetos?:[{id,primitiva,pos,escala,rotacion,profundidad}],opacidad?", "aplica", "escena de composicion espacial: motor espacial etapa final preview/export, o capas motion/objetos 3d en 1 revision con grupo y registro comp"),
    ("comp.direccion", "id:str,intencion?,peso?:0..1 | objetivo?,mood?,energia?,profundidad? | direccion?:[x,y,z],intensidad?,ambiente?", "aplica", "direccion de la escena comp.escena:id (intencion, semantica Q(x) o luz+reluz); sin escena abstiene"),
    ("comp.rama", "id:str,escena?,desde?,nota? | rama?,ops?", "aplica", "rama/memoria de escena espacial con hash del estado al ramificar"),
    ("web.compile", "id:str,fuente:str,inicio?:f,fin?:f", "aplica", "HTML/SVG->IR web propia sin navegador; compone como capas motion"),
    ("web.export", "id:str,formato?:capas|html|json", "aplica", "artefacto real capas|html|json con bytes+sha256, escrito junto a la salida; sin compilar abstiene"),
    ("web.sync", "id:str,fps_num,fps_den,offset?:f", "aplica", "reloj racional web: mismo fotograma preview/export"),
    ("gx.link", "a:str,b:str,prop:x|y|ancho|alto|opacidad|rotacion", "aplica", "enlaza propiedad de capa b a la de a al componer"),
    ("gx.swap", "a:str,b:str", "aplica", "intercambia posiciones journaladas de dos capas"),
    ("gx.group", "id:str,capas:[id],opacidad?:0..1", "aplica", "grupo grafico con opacidad aplicada a sus capas"),
    ("d3.depth", "obj:str,profundidad:num", "aplica", "profundidad z del objeto 3D en la escena"),
    ("d3.extrude", "obj:str,cara?:int,distancia:num", "aplica", "extruye cara en la pila de modificadores no destructiva"),
    ("d3.material", "obj:str,material?,color?,metalness?,roughness?,opacidad?,emisivo?", "aplica", "material del objeto 3D consumido por la escena"),
    ("mo.bind", "layer:str,prop:str,de:str", "aplica", "vincula propiedad Motion a otra capa/expresion"),
    ("vx.relight", "direccion?:[x,y,z],intensidad?,ambiente?", "aplica", "reluz con normal derivada de luma (aproximada declarada)"),
    ("vx.occlude", "foco?:0..1,rango?,radio?", "aplica", "oclusion/profundidad derivada de luma (aproximada declarada)"),
    ("cr.branch", "id:str,desde?,nota?", "aplica", "rama creativa con hash del estado al ramificar"),
    ("cr.compare", "a:str,b:str", "lee", "compara dos ramas creativas"),
    ("cr.set", "id:str,clave:dom|tgt|n,v:val|null", "aplica", "escribe un param en la rama cr (delta contra la base; cr.merge lo aplica o nombra conflicto)"),
    ("cr.merge", "id:str,en?", "aplica", "fusiona el delta rama-base; conflicto tipado sin pisar"),
    ("engine.select", "motor:auto|nativo|ffmpeg|craft|cpu|gpu", "aplica", "ruta ejecutada nativo-cpu declarada; ffmpeg/craft/gpu abstienen nombrados"),
    ("macro.define", "id:str,ops:[{c,a}]", "aplica", "macrooperacion nombrada en el proyecto, sin anidar"),
    ("macro.run", "id:str", "aplica", "expande la macro en 1 revision atomica"),
    ("macro.list", "", "lee", "macros con tokens estimados invocar vs expandido"),

];

/// Parsea el campo `usage` declarado por el agente (su proveedor
/// se lo da; EdiT nunca lo inventa). Acepta input_tk|input,
/// output_tk|output, razonamiento_tk|reasoning_tk, fuente|source.
fn usage_de(v: &Value) -> Option<Result<UsageReportado, String>> {
    let u = v.get("usage")?;
    let num = |claves: &[&str]| claves.iter().find_map(|k| u.get(*k)).and_then(|x| x.as_u64());
    let usage = UsageReportado {
        input_tk: num(&["input_tk", "input"]),
        output_tk: num(&["output_tk", "output"]),
        razonamiento_tk: num(&["razonamiento_tk", "reasoning_tk", "razonamiento"]),
        fuente: u.get("fuente").or_else(|| u.get("source"))
            .and_then(|x| x.as_str()).unwrap_or("").to_string(),
    };
    Some(usage.validar().map(|()| usage))
}

fn tk_de_codigo(c: &str) -> u64 {
    CATALOGO.iter().find(|e| e.0 == c).map(|e| e.7).unwrap_or(16)
}

impl Puente {
    fn nuevo(session: Session, session_dir: PathBuf, shell: PathBuf, puerto: u16) -> Self {
        let mut p = Puente {
            session,
            session_dir,
            shell,
            puerto,
            abstenciones: vec![],
            abst_seq: 0,
            historial: vec![],
            exec_log: vec![],
            exec_seq: 0,
            ai_calls: 0,
            ai_req_b: 0,
            ai_resp_b: 0,
            ledger: TokenLedger::nuevo("proyecto", "sesion-puente"),
            contexto: Value::Null,
            media_root: None,
            font_dir: None,
            preview: None,
            ev_cache: IndiceEvidencias::default(),
            persistencia_error: None,
            cola_viva: None,
        };
        p.cargar_estado();
        p.cargar_cache_evidencias();
        if p.ledger.proyecto == "proyecto" {
            p.ledger.proyecto = p.session.project().tone.clone();
        }
        if p.ledger.sesion == "sesion-puente" {
            p.ledger.sesion = p.session_dir.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "sesion-puente".to_string());
        }
        p.registrar_estado();
        p
    }

    fn ruta_estado(&self) -> PathBuf {
        self.session_dir.join("puente-estado.json")
    }

    /// Carga exec/budget/historial/abstenciones/contexto desde
    /// puente-estado.json. Ausente = arranque limpio declarado;
    /// corrupto = se declara en persistencia_error y se arranca
    /// vacío sin tocar el archivo (nada se borra en silencio).
    fn cargar_estado(&mut self) {
        let ruta = self.ruta_estado();
        let bytes = match std::fs::read(&ruta) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                self.persistencia_error =
                    Some(format!("no se pudo leer {}: {e}", ruta.display()));
                return;
            }
        };
        let v: Value = match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(e) => {
                self.persistencia_error = Some(format!(
                    "{} corrupto ({e}); estado del puente arranca vacío, archivo intacto",
                    ruta.display()
                ));
                return;
            }
        };
        let arr = |k: &str| v.get(k).and_then(|x| x.as_array()).cloned().unwrap_or_default();
        self.abstenciones = arr("abstenciones");
        self.abst_seq = v.get("abst_seq").and_then(|x| x.as_u64()).unwrap_or(0);
        self.exec_log = arr("exec_log");
        self.exec_seq = v.get("exec_seq").and_then(|x| x.as_u64()).unwrap_or(0);
        self.ai_calls = v.get("ai_calls").and_then(|x| x.as_u64()).unwrap_or(0);
        self.ai_req_b = v.get("ai_req_b").and_then(|x| x.as_u64()).unwrap_or(0);
        self.ai_resp_b = v.get("ai_resp_b").and_then(|x| x.as_u64()).unwrap_or(0);
        match v.get("ledger").and_then(|x| serde_json::from_value::<TokenLedger>(x.clone()).ok()) {
            Some(l) => self.ledger = l,
            // Migración honesta: contadores viejos sin fase entran
            // como "otro" declarado, no se reparten inventando.
            None if self.ai_calls > 0 => {
                let (c, rq, rp) = (self.ai_calls, self.ai_req_b, self.ai_resp_b);
                for _ in 0..c {
                    self.ledger.registrar_texto(Fase::Otro, "migracion contadores previos sin fase", 0, 0);
                }
                self.ledger.registrar_texto(Fase::Otro, "migracion bytes previos", rq, rp);
            }
            None => {}
        }
        self.contexto = v.get("contexto").cloned().unwrap_or(Value::Null);
        self.historial = arr("historial")
            .into_iter()
            .filter_map(|par| {
                let par = par.as_array()?;
                Some((par.first()?.as_u64()?, par.get(1)?.clone()))
            })
            .collect();
    }

    /// Persiste el estado del puente (atómico tmp+rename). Un
    /// fallo se declara en persistencia_error; la petición que lo
    /// disparó no se finge persistida.
    fn persistir_estado(&mut self) {
        let historial: Vec<Value> = self
            .historial
            .iter()
            .rev()
            .take(64)
            .rev()
            .map(|(r, snap)| json!([r, snap]))
            .collect();
        let v = json!({
            "v": 1,
            "abstenciones": self.abstenciones,
            "abst_seq": self.abst_seq,
            "exec_log": self.exec_log,
            "exec_seq": self.exec_seq,
            "ai_calls": self.ai_calls,
            "ai_req_b": self.ai_req_b,
            "ai_resp_b": self.ai_resp_b,
            "ledger": serde_json::to_value(&self.ledger).unwrap_or(Value::Null),
            "contexto": self.contexto,
            "historial": historial,
        });
        let ruta = self.ruta_estado();
        let tmp = self.session_dir.join("puente-estado.json.tmp");
        let resultado = serde_json::to_vec(&v)
            .map_err(|e| e.to_string())
            .and_then(|bytes| {
                std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
                std::fs::rename(&tmp, &ruta).map_err(|e| e.to_string())
            });
        match resultado {
            Ok(()) => self.persistencia_error = None,
            Err(e) => {
                self.persistencia_error =
                    Some(format!("no se pudo persistir {}: {e}", ruta.display()))
            }
        }
    }

    /// Síntesis au.voice tras journalar el perfil: WAV + recibo
    /// JSON en `<sesion>/voces/` (nombre base sin rutas, sin
    /// sobrescribir: sufijo de revisión si ya existe). Sin texto
    /// ni out solo declara el perfil journalado y el backend.
    fn sintetizar_voz(&self, args: &Value, rev: u64) -> Result<Value, String> {
        let perfil = douno_core::voz_catalogo::PerfilVozAbierto::desde_json(args);
        let out = arg_str(args, &["out", "salida"]).map(|x| x.to_string());
        if perfil.texto.is_none() && out.is_none() {
            return Ok(json!({
                "ok": 1, "sintetizado": 0, "rev": rev,
                "perfil": perfil.a_json(),
                "backend": douno_gen_audio::kokoro::disponibilidad(),
                "nota": "perfil journalado en voz|tgt|*; aporta texto (y out opcional) para sintetizar WAV+recibo",
            }));
        }
        let texto = perfil
            .texto
            .clone()
            .unwrap_or_else(|| "Hola.".to_string());
        let nombre_crudo = out.unwrap_or_else(|| {
            format!(
                "{}-r{rev}.wav",
                perfil.catalogo_id.as_deref().unwrap_or("voz")
            )
        });
        let nombre: String = nombre_crudo
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let nombre = if nombre.to_lowercase().ends_with(".wav") {
            nombre
        } else {
            format!("{nombre}.wav")
        };
        let dir = self.session_dir.join("voces");
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("no se pudo crear {}: {e}", dir.display()))?;
        let mut destino = dir.join(&nombre);
        if destino.exists() {
            destino = dir.join(format!(
                "{}-r{rev}.wav",
                nombre.trim_end_matches(".wav")
            ));
        }
        let semilla = arg_u64(args, &["semilla", "seed"]).unwrap_or(7);
        let recibo = douno_gen_audio::kokoro::sintetizar_a_wav(
            &perfil, &texto, semilla, &destino,
        )?;
        let recibo_json = serde_json::to_value(&recibo)
            .map_err(|e| format!("recibo de voz no serializable: {e}"))?;
        let recibo_path = destino.with_extension("recibo.json");
        let _ = std::fs::write(
            &recibo_path,
            serde_json::to_string_pretty(&recibo_json).unwrap_or_default(),
        );
        Ok(json!({
            "ok": 1, "sintetizado": 1, "rev": rev,
            "archivo": destino.display().to_string(),
            "recibo": recibo_path.display().to_string(),
            "backend": recibo.backend,
            "motivo_fallback": recibo.motivo_fallback,
            "duracion_s": recibo.duracion_s,
            "huella_pcm16": recibo.huella_pcm16,
            "detalle": recibo_json,
        }))
    }

    /// Arranca la cola de entrega en hilo sobre un snapshot del
    /// proyecto en la revisión actual (editar después no cambia
    /// lo que se entrega; el recibo lleva esa revisión). Una
    /// cola a la vez: otra en curso abstiene nombrada.
    fn cola_arrancar(&mut self, req: &Value) -> (u16, Value) {
        if let Some(viva) = &self.cola_viva {
            let terminada = viva.resultado.lock().map(|r| r.is_some()).unwrap_or(false);
            if !terminada {
                return (409, self.error(
                    "ya hay una cola de entrega en curso; sondea GET /api/export/cola o cancélala".into()));
            }
        }
        let cola = req.get("cola").cloned().unwrap_or(Value::Bool(true));
        let trabajos = match &cola {
            Value::Bool(true) => None,
            Value::Array(lista) => {
                let mut trabajos = Vec::new();
                for t in lista {
                    let salida = t.get("out").or_else(|| t.get("salida"))
                        .and_then(|v| v.as_str()).unwrap_or_default().to_string();
                    let preset_t = match t.get("preset").and_then(|v| v.as_str()) {
                        Some(nombre) => match douno_export::PresetNativo::desde_nombre(nombre) {
                            Ok(p) => Some(p),
                            Err(e) => return (400, self.error(e.to_string())),
                        },
                        None => None,
                    };
                    trabajos.push(douno_export::TrabajoColaParams {
                        salida,
                        preset: preset_t,
                        draft: t.get("draft").and_then(|v| v.as_bool()),
                    });
                }
                Some(trabajos)
            }
            _ => return (400, self.error(
                "cola debe ser true (journalada) o [{out,preset?,draft?}]".into())),
        };
        let rev = self.session.status().revision;
        let proyecto = self.session.project().clone();
        let dir = self.session_dir.join("entregas");
        let cancelar = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let progreso = std::sync::Arc::new(std::sync::Mutex::new(
            douno_export::ProgresoCola::default()));
        let resultado = std::sync::Arc::new(std::sync::Mutex::new(None));
        let (c, pr, res) = (cancelar.clone(), progreso.clone(), resultado.clone());
        std::thread::spawn(move || {
            let valor = match douno_export::entregar_cola_desde_params_con_control(
                &proyecto, &dir, rev, trabajos, c, pr,
            ) {
                Ok((informe, recibo)) => json!({
                    "ok": true, "cola": informe.a_json(),
                    "hechos": informe.hechos(),
                    "recuperados": informe.recuperados,
                    "cancelada": informe.cancelada, "rev": rev,
                    "consumo": recibo.a_json(),
                }),
                Err(e) => json!({"ok": false, "error": format!("cola abstiene/falla: {e}"), "rev": rev}),
            };
            if let Ok(mut guard) = res.lock() { *guard = Some(valor); }
        });
        self.cola_viva = Some(ColaViva { cancelar, progreso, resultado, rev });
        let mut b = self.base();
        b["cola"] = json!({"arrancada": true, "rev": rev,
            "nota": "snapshot de la revisión actual; sondea GET /api/export/cola, cancela con POST /api/export/cola/cancelar"});
        (202, b)
    }

    fn cola_estado(&self) -> (u16, Value) {
        let mut b = self.base();
        match &self.cola_viva {
            None => { b["cola"] = json!({"activa": false}); }
            Some(viva) => {
                let progreso = viva.progreso.lock()
                    .map(|p| p.a_json()).unwrap_or(Value::Null);
                let resultado = viva.resultado.lock()
                    .map(|r| r.clone()).unwrap_or(None);
                b["cola"] = json!({
                    "activa": resultado.is_none(), "rev": viva.rev,
                    "progreso": progreso, "resultado": resultado,
                });
            }
        }
        (200, b)
    }

    fn cola_cancelar(&mut self) -> (u16, Value) {
        let mut b = self.base();
        match &self.cola_viva {
            None => { b["cola"] = json!({"activa": false, "nota": "sin cola en curso"}); }
            Some(viva) => {
                viva.cancelar.store(true, std::sync::atomic::Ordering::SeqCst);
                b["cola"] = json!({"cancelando": true, "rev": viva.rev,
                    "nota": "cancelación segura entre cuadros: el parcial se retira y el manifiesto deja la cola reanudable"});
            }
        }
        (200, b)
    }

    /// Entrega real ex.out: renderiza el proyecto consumiendo
    /// params (douno_export::entregar_desde_params) en
    /// `<sesion>/entregas/<out>` — solo nombre base, sin rutas
    /// que escapen de la sesión — con recibo JSON + QC.
    fn entregar(
        &mut self,
        out: &str,
        preset: Option<&str>,
        draft: Option<bool>,
        cola: Option<&Value>,
    ) -> Result<Value, String> {
        // Cola de entrega: ex.out {cola:[{out,preset?,draft?}]}
        // o {cola:true} para la journalada (export|proyecto|cola).
        // Se ejecuta en serie con ColaEntrega + manifiesto.
        if let Some(cola) = cola {
            let dir = self.session_dir.join("entregas");
            let trabajos = match cola {
                Value::Bool(true) => None,
                Value::Array(lista) => {
                    let mut trabajos = Vec::new();
                    for t in lista {
                        let salida = t.get("out").or_else(|| t.get("salida"))
                            .and_then(|v| v.as_str()).unwrap_or_default().to_string();
                        let preset_t = match t.get("preset").and_then(|v| v.as_str()) {
                            Some(nombre) => Some(
                                douno_export::PresetNativo::desde_nombre(nombre)
                                    .map_err(|e| e.to_string())?,
                            ),
                            None => None,
                        };
                        trabajos.push(douno_export::TrabajoColaParams {
                            salida,
                            preset: preset_t,
                            draft: t.get("draft").and_then(|v| v.as_bool()),
                        });
                    }
                    Some(trabajos)
                }
                _ => return Err("ex.out: cola debe ser true (journalada) o [{out,preset?,draft?}]".into()),
            };
            let rev = self.session.status().revision;
            let (informe, recibo) = douno_export::entregar_cola_desde_params(
                self.session.project(), &dir, rev, trabajos,
            ).map_err(|e| format!("cola ex.out abstiene/falla: {e}"))?;
            return Ok(json!({
                "cola": informe.a_json(),
                "hechos": informe.hechos(),
                "recuperados": informe.recuperados,
                "rev": rev,
                "consumo": recibo.a_json(),
                "nota": "cola secuencial con manifiesto recuperable; para progreso en cuadros y cancelación intra-trabajo usa POST /api/export/cola",
            }));
        }
        let nombre = out.trim();
        if nombre.is_empty()
            || nombre.contains('/')
            || nombre.contains('\\')
            || nombre.contains("..")
        {
            return Err(format!(
                "ex.out: out debe ser nombre base dentro de entregas/ (sin rutas): {out:?}"
            ));
        }
        let preset = match preset {
            Some(nombre_preset) => Some(
                douno_export::PresetNativo::desde_nombre(nombre_preset)
                    .or_else(|_| match nombre_preset {
                        "web-1080" | "web" | "mp4" => {
                            Ok(douno_export::PresetNativo::Mp4Distribucion)
                        }
                        otro => Err(format!("preset desconocido: {otro}").into()),
                    })
                    .map_err(|e: Box<dyn std::error::Error + Send + Sync>| e.to_string())?,
            ),
            None => None,
        };
        let dir = self.session_dir.join("entregas");
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("no se pudo crear {}: {e}", dir.display()))?;
        let destino = dir.join(nombre);
        let rev = self.session.status().revision;
        let (informe, recibo, recibo_path) = douno_export::entregar_desde_params(
            self.session.project(),
            &destino,
            draft,
            preset,
            rev,
        )
        .map_err(|e| format!("entrega ex.out abstiene/falla sin salida parcial declarada: {e}"))?;
        Ok(json!({
            "salida": destino.display().to_string(),
            "recibo": recibo_path.display().to_string(),
            "preset": informe.preset.nombre(),
            "rev": rev,
            "consumo": recibo.a_json(),
            "qc": {
                "cuadros": informe.qc.cuadros,
                "muestras": informe.qc.muestras,
                "duracion_s": informe.qc.duracion_s,
                "ancho": informe.qc.ancho,
                "alto": informe.qc.alto,
                "loudness_lufs": informe.qc.medicion.integrada_lufs,
                "true_peak_dbtp": informe.qc.medicion.true_peak_dbtp,
                "senal": informe.qc.senal.a_json(),
                "senal_resumen": informe.qc.senal.resumen(),
                "senal_redecodificada": informe.qc.senal_redecodificada.as_ref().map(|s| s.a_json()),
                "senal_redecodificada_resumen": informe.qc.senal_redecodificada.as_ref().map(|s| s.resumen()),
                "canales_audio": informe.qc.canales_audio,
                "pts_vfr": informe.qc.pts_vfr,
                "detalle": informe.qc.detalle,
            },
            "archivos": informe.archivos.iter().map(|a| json!({
                "path": a.path.display().to_string(),
                "bytes": a.bytes,
                "sha256": a.sha256,
            })).collect::<Vec<_>>(),
        }))
    }

    /// Retiene el snapshot compacto de la revisión actual (máx.
    /// MAX_HISTORIAL; persistidos los últimos 64) para deltas
    /// ?since=rev también tras reiniciar el puente.
    fn registrar_estado(&mut self) {
        let rev = self.session.status().revision;
        let snap = self.estado_compacto();
        if let Some((r, ultimo)) = self.historial.last_mut() {
            if *r == rev {
                // Mismo rev, contexto de shell nuevo: el snapshot
                // retenido se actualiza para que el delta ?since=rev
                // lleve el ctx/meta/sel vigentes, no los viejos.
                if *ultimo != snap {
                    *ultimo = snap;
                }
                return;
            }
        }
        self.historial.push((rev, snap));
        if self.historial.len() > MAX_HISTORIAL {
            let sobra = self.historial.len() - MAX_HISTORIAL;
            self.historial.drain(..sobra);
        }
    }

    fn ref_verboso(&self) -> usize {
        serde_json::to_vec(&self.state()).map(|x| x.len()).unwrap_or(0)
    }

    /// Estado compacto: tr=[[tid,kind,[[cid,as_idx,s,f,ss,lk],...]]],
    /// as=[asset ids], pf=[w,h,fps_num,fps_den], h=head[:8],
    /// sel=null siempre: el puente no recibe selección de la shell y
    /// no la finge. abn=último seq de abstención registrado.
    fn estado_compacto(&self) -> Value {
        let st = self.session.status();
        let p = self.session.project();
        let mut v = json!({
            "v": AI_V, "ok": 1, "r": st.revision,
            "h": st.head.chars().take(8).collect::<String>(),
            "u": st.undo, "rd": st.redo,
            "pf": [p.profile.width, p.profile.height, p.profile.fps.num, p.profile.fps.den],
            "sel": Value::Null,
            "as": p.assets.iter().map(|a| json!(a.id)).collect::<Vec<_>>(),
            "tr": p.tracks.iter().map(|t| json!([
                t.id,
                if t.kind == TrackKind::Video { "v" } else { "a" },
                t.clips.iter().map(|c| json!([
                    c.id,
                    p.assets.iter().position(|a| a.id == c.asset_id),
                    c.start_frame, c.frames, c.source_start,
                    if c.locked { 1 } else { 0 },
                ])).collect::<Vec<_>>(),
            ])).collect::<Vec<_>>(),
            "abn": self.abst_seq,
            "ctx": self.contexto,
            "meta": texto_param(&p.params, "intent|proyecto|meta"),
        });
        if !p.params.is_empty() {
            // pm=[[clave domain|target|name, valor],...] solo si hay.
            v["pm"] = json!(p
                .params
                .iter()
                .map(|(k, val)| json!([k, param_json(val)]))
                .collect::<Vec<_>>());
        }
        // sh = sha256[:16] del estado compacto canonico (sin sh ni
        // campos de transporte): el cliente que aplica un delta
        // verifica su reconstruccion contra sh antes de confiar.
        v["sh"] = json!(hash_estado(&v));
        v
    }

    fn abst_compactas(&self, desde_seq: Option<u64>, desde_rev: Option<u64>) -> Vec<Value> {
        self.abstenciones
            .iter()
            .filter(|a| match (desde_seq, desde_rev) {
                (Some(s), _) => a["seq"].as_u64().unwrap_or(0) > s,
                (None, Some(r)) => a["rev_en_abstencion"].as_u64().unwrap_or(0) > r,
                (None, None) => true,
            })
            .map(|a| json!([a["seq"], a["rev_en_abstencion"], a["kind"]]))
            .collect()
    }

    /// GET /api/ai/catalog
    fn ai_catalog(&self) -> Value {
        let ops: Vec<Value> = CATALOGO
            .iter()
            .map(|(c, d, i, a, pre, ef, rv, tk, st, syn)| {
                let mut o = json!({
                    "c": c, "d": d, "i": i, "a": a, "pre": pre, "ef": ef,
                    "rv": if *rv { 1 } else { 0 }, "tk": tk, "st": st,
                    "syn": [syn[0], syn[1]],
                });
                if *st == "abst" {
                    o["why"] = json!(MOTIVO_RESEARCH);
                }
                o
            })
            .collect();
        let v = json!({
            "v": AI_V, "ok": 1, "k": "ai-catalog",
            "r": self.session.status().revision,
            "f": {"c":"codigo estable","d":"dominio","i":"intencion","a":"args nombre:tipo[rango]unidad (?=opcional)",
                  "pre":"precondiciones","ef":"efecto","rv":"reversible (undo)","tk":"tokens est. por op",
                  "st":"aplica|abst","why":"motivo abstencion","syn":"[es,en]"},
            "u": {"f":"frame@fps pf","s":"muestra audio","t":"track id","c":"clip id","as":"asset id|indice en as[]"},
            "plan": {"POST /api/ai/plan": "{goal?,base_rev,ops:[{c,a}],dry_run?,allow_partial?,confirm?,usage?:{input_tk?,output_tk?,razonamiento_tk?,fuente}}",
                     "atomic": "ed.*+param+ecap-mut en 1 rev via Session::edit; jr.* solo; abst/err no aplica parcial salvo allow_partial",
                     "rm": "ed.rm exige confirm:true o a.cf=1"},
            "state_f": {"GET /api/ai/state?since=rev&ab=seq": "delta o snapshot compacto; sondear rev con since=ultima_rev (delta vacio) en vez de snapshot",
                        "tr": "[[tid,v|a,[[cid,as_idx,s,f,ss,lk]]]]", "pm": "[[domain|target|name,valor]] si hay params",
                        "sel": "null=desconocida, no fingida",
                        "sh": "sha256[:16] del estado compacto canonico; verificar reconstruccion tras aplicar ch",
                        "ch": "[[pf|as|ctx|meta|sel,v],[tr+,tid,kind],[tr-,tid],[tr~,tid,kind],[c+|c~,tid,clip],[c-,tid,cid],[pm+|pm~,clave,v],[pm-,clave],[trord,[tid]],[cord,tid,[cid]],[pmord,[clave]]] idempotente"},
            "ev": "cache evidencias sha256 persistente (perception.get/ref.get): respuesta trae ev=[sha,bytes,cache,r_ev] cache 0=miss guardada 1=servida de cache 2=omitida por have del cliente 3=reparada; a.have=[sha16..] no reenvia lo que ya tienes, a.ev_sha=sha recupera payload verificado; indice+payloads en <sesion>/evidencias/", 
            "ecap_f": "[codigo,args,st:aplica|lee|abst,efecto]; POST /api/ai/ecap {c,a,base_rev?} o MCP edit_ecap; mutaciones exigen base_rev y tambien entran en plan",
            "ecap": ECAP.iter().map(|(c, a, st, ef)| json!([c, a, st, ef])).collect::<Vec<_>>(),
            "dim22": DIM22.iter().map(|(g, ds)| json!([g, ds])).collect::<Vec<_>>(),
            "q": "Q(x)=wiI+wrR+wnN+weE+wtT-wcC, I..C en 0..1 (o dims dim22), w def wi.25 wr.2 wn.15 we.2 wt.2 wc.2",
            "cap": "cap.require{c} -> limites+alternativas por capacidad",
            "perc": "perception.get lv0 metadatos|1 estructura/cortes|2 ritmo/escenas/loudness medido de WAV real|3 imagenes PNG reales embebidas (visor/PPM)+pixeles medidos|4 entidades/sem|5 fragmento frames+WAV embebido+transcripcion|6 imagenes+fragmento+detalle; media/media_bytes/frag_s acotan; sin datos=abst nombrada en abs[]",
            "mcp": "POST /mcp tools/list|tools/call edit_catalog|edit_state|edit_plan|edit_apply|edit_ecap; GET /api/mcp/manifest",
            "contrato": contrato_compartido(),
            "voces": douno_core::voz_catalogo::catalogo_json(),
            "voz_backend": douno_gen_audio::kokoro::disponibilidad(),
            "ops": ops,
        });
        con_medicion(v, self.ref_verboso(), json!({}))
    }

    /// GET /api/ai/state[?since=rev&ab=seq] — delta si el snapshot de
    /// `since` sigue retenido en memoria; si no, se declara y va
    /// snapshot compacto completo. since futura: 409 + snapshot.
    fn ai_state(&self, since: Option<u64>, ab: Option<u64>) -> (u16, Value) {
        let cur = self.estado_compacto();
        let rev = cur["r"].as_u64().unwrap_or(0);
        let ref_b = self.ref_verboso();
        let Some(desde) = since else {
            let mut v = cur;
            v["snap"] = json!(1);
            v["delta"] = json!(0);
            let ab_lista = self.abst_compactas(ab, None);
            let ultimas: Vec<Value> = ab_lista.iter().rev().take(5).rev().cloned().collect();
            v["ab"] = json!(ultimas);
            return (200, con_medicion(v, ref_b, json!({})));
        };
        if desde > rev {
            let mut v = cur;
            v["ok"] = json!(0);
            v["e"] = json!("since_futuro");
            v["from"] = json!(desde);
            v["snap"] = json!(1);
            v["delta"] = json!(0);
            return (409, con_medicion(v, ref_b, json!({})));
        }
        if desde == rev {
            // Delta vacio salvo ctx/meta/sel/abn que pudieron
            // cambiar sin revision nueva: se difiere contra el
            // snapshot retenido de este rev; sin snapshot se
            // redeclaran ctx/meta/sel (idempotente, no fingido).
            let ch = match self.historial.iter().find(|(r, _)| *r == desde) {
                Some((_, viejo)) => diff_compacto(viejo, &cur),
                None => json!([["ctx", cur["ctx"]], ["meta", cur["meta"]],
                               ["sel", cur["sel"]]]),
            };
            let v = json!({
                "v": AI_V, "ok": 1, "r": rev, "from": desde, "delta": 1,
                "h": cur["h"], "u": cur["u"], "rd": cur["rd"], "abn": cur["abn"],
                "sh": cur["sh"], "ch": ch,
                "ab": self.abst_compactas(ab, Some(desde)),
            });
            return (200, con_medicion(v, ref_b, json!({})));
        }
        match self.historial.iter().find(|(r, _)| *r == desde) {
            Some((_, viejo)) => {
                let v = json!({
                    "v": AI_V, "ok": 1, "r": rev, "from": desde, "delta": 1,
                    "h": cur["h"], "u": cur["u"], "rd": cur["rd"], "abn": cur["abn"],
                    "sh": cur["sh"],
                    "ch": diff_compacto(viejo, &cur),
                    "ab": self.abst_compactas(ab, Some(desde)),
                });
                // Autoverificacion: el delta solo sale si aplicar
                // sobre el snapshot retenido reconstruye el estado
                // actual exacto (sh). Si no, snapshot declarado.
                let verifica = aplicar_delta_compacto(viejo, &v)
                    .is_some_and(|reconstruido| reconstruido["sh"] == cur["sh"]);
                if verifica {
                    (200, con_medicion(v, ref_b, json!({})))
                } else {
                    let mut v = cur;
                    v["snap"] = json!(1);
                    v["delta"] = json!(0);
                    v["from"] = json!(desde);
                    v["why"] = json!(format!(
                        "delta desde rev {desde} no reconstruye el estado (sh no casa): snapshot compacto, no delta dudoso"
                    ));
                    v["ab"] = json!(self.abst_compactas(ab, Some(desde)));
                    (200, con_medicion(v, ref_b, json!({})))
                }
            }
            None => {
                let retenidas = match (self.historial.first(), self.historial.last()) {
                    (Some((a, _)), Some((b, _))) => format!("{a}..{b}"),
                    _ => "ninguna".to_string(),
                };
                let mut v = cur;
                v["snap"] = json!(1);
                v["delta"] = json!(0);
                v["from"] = json!(desde);
                v["why"] = json!(format!(
                    "sin snapshot retenido de rev {desde} (retenidas: {retenidas}; \
                     historial persistido últimos 64): snapshot compacto, no delta fingido"
                ));
                v["ab"] = json!(self.abst_compactas(ab, Some(desde)));
                (200, con_medicion(v, ref_b, json!({})))
            }
        }
    }

    /// POST /api/ai/plan (y MCP edit_plan/edit_apply).
    /// `forzar_dry`: Some(true)=solo validar, Some(false)=aplicar.
    fn ai_plan(&mut self, req: &Value, forzar_dry: Option<bool>, req_b: usize, fuente: &str) -> (u16, Value) {
        let ref_b = self.ref_verboso();
        let rev = self.session.status().revision;
        let fallo = |code: u16, e: &str| {
            (
                code,
                con_medicion(
                    json!({"v": AI_V, "ok": 0, "applied": 0, "r": rev, "e": e}),
                    ref_b,
                    json!({"req_b": req_b, "req_tk": tk_aprox(req_b)}),
                ),
            )
        };
        let Some(ops_in) = req.get("ops").and_then(|o| o.as_array()) else {
            return fallo(400, "ops[] requerido: [{c,a}] (ver GET /api/ai/catalog)");
        };
        if ops_in.is_empty() || ops_in.len() > MAX_PLAN_OPS {
            return fallo(400, "ops debe tener entre 1 y 64 operaciones");
        }
        let Some(base_rev) = req.get("base_rev").and_then(|b| b.as_u64()) else {
            return fallo(400, "base_rev requerido (rev de /api/ai/state sobre la que planeas)");
        };
        if let Some(g) = req.get("goal") {
            if g.as_str().map(|s| s.chars().count() > 200).unwrap_or(true) {
                return fallo(400, "goal debe ser string de <=200 caracteres");
            }
        }
        // Usage declarado por el agente: se registra tal cual
        // (razonamiento suma al integral); inválido = 400, no se
        // inventa ni se traga.
        if let Some(u) = usage_de(req) {
            match u {
                Ok(usage) => { let _ = self.ledger.registrar_usage("usage en plan", usage); }
                Err(e) => return fallo(400, &format!("usage invalido: {e}")),
            }
        }
        let dry = forzar_dry.unwrap_or_else(|| {
            req.get("dry_run").and_then(|d| d.as_bool()).unwrap_or(false)
        });
        let allow_partial = req
            .get("allow_partial")
            .and_then(|d| d.as_bool())
            .unwrap_or(false);
        let confirm_global = req.get("confirm").and_then(|d| d.as_bool()).unwrap_or(false);

        if base_rev != rev {
            let (_, delta) = self.ai_state(Some(base_rev), None);
            let mut delta = delta;
            if let Some(o) = delta.as_object_mut() {
                o.remove("m");
            }
            let v = json!({
                "v": AI_V, "ok": 0, "applied": 0, "e": "base_rev_obsoleta",
                "base_rev": base_rev, "r": rev, "delta": delta,
                "hint": "replanea sobre r con el delta/snapshot adjunto",
            });
            return (
                409,
                con_medicion(v, ref_b, json!({"req_b": req_b, "req_tk": tk_aprox(req_b)})),
            );
        }

        // Validación secuencial sobre clon: op que falla no entra a la
        // simulación y las siguientes se juzgan sin ella (declarado).
        let antes = self.estado_compacto();
        let mut sim = self.session.project().clone();
        let hay_journal = ops_in.iter().any(|o| {
            o.get("c").and_then(|c| c.as_str()).map(|c| c.starts_with("jr.")).unwrap_or(false)
        });
        let mut res: Vec<Value> = vec![];
        let mut norm: Vec<Value> = vec![];
        let mut comandos: Vec<Command> = vec![];
        let mut journal: Option<&'static str> = None;
        let mut entrega: Option<(String, Option<String>, Option<bool>, Option<Value>)> = None;
        let mut voz_args: Option<Value> = None;
        let mut plan_tk: u64 = 8;
        for (i, op) in ops_in.iter().enumerate() {
            let c = op.get("c").and_then(|x| x.as_str()).unwrap_or("");
            let a = op.get("a").cloned().unwrap_or_else(|| json!({}));
            plan_tk += tk_de_codigo(c);
            let mut marca = |st: &str, e: Option<String>| {
                let mut r = json!({"i": i, "c": c, "st": st});
                if let Some(e) = e {
                    r["e"] = json!(e);
                }
                res.push(r);
            };
            if !a.is_object() {
                marca("err", Some("a debe ser objeto de args cortos".into()));
                norm.push(json!({"c": c, "a": a}));
                continue;
            }
            match construir_op(c, &a, &sim, confirm_global) {
                OpPlan::Cmd(cmd) => {
                    let mut prueba = sim.clone();
                    match douno_timeline::apply_batch(&mut prueba, std::slice::from_ref(&cmd)) {
                        Ok(()) => {
                            sim = prueba;
                            norm.push(cmd_norm(c, &cmd));
                            comandos.push(cmd);
                            marca("ok", None);
                        }
                        Err(e) => {
                            norm.push(cmd_norm(c, &cmd));
                            marca("err", Some(format!("motor: {e}")));
                        }
                    }
                }
                OpPlan::Cmds(cmds) => {
                    // Mutación ECAP (varios SetParam): se simula el
                    // lote entero; entra atómica en la misma revisión.
                    let mut prueba = sim.clone();
                    match douno_timeline::apply_batch(&mut prueba, &cmds) {
                        Ok(()) => {
                            sim = prueba;
                            norm.push(json!({"c": c, "pm": usados(&cmds)["pm"]}));
                            comandos.extend(cmds);
                            marca("ok", None);
                        }
                        Err(e) => {
                            norm.push(json!({"c": c, "pm": usados(&cmds)["pm"]}));
                            marca("err", Some(format!("motor: {e}")));
                        }
                    }
                }
                OpPlan::Voz { cmds, args } => {
                    let mut prueba = sim.clone();
                    match douno_timeline::apply_batch(&mut prueba, &cmds) {
                        Ok(()) => {
                            sim = prueba;
                            let perfil = douno_core::voz_catalogo::PerfilVozAbierto::desde_json(&args);
                            norm.push(json!({"c": c, "pm": usados(&cmds)["pm"],
                                "perfil": perfil.a_json(),
                                "backend": douno_gen_audio::kokoro::disponibilidad(),
                                "sintetiza": perfil.texto.is_some() || args.get("out").is_some()}));
                            comandos.extend(cmds);
                            voz_args = Some(args);
                            marca("ok", None);
                        }
                        Err(e) => {
                            norm.push(json!({"c": c, "pm": usados(&cmds)["pm"]}));
                            marca("err", Some(format!("motor: {e}")));
                        }
                    }
                }
                OpPlan::Journal(cual) => {
                    norm.push(json!({"c": c, "a": {}}));
                    if ops_in.len() > 1 {
                        marca("err", Some(format!(
                            "{c} es commit separado: debe ir solo en el plan (mezclarlo con ed.* no seria atomico)"
                        )));
                    } else {
                        let st = self.session.status();
                        let pre = match cual {
                            "undo" => st.undo > 0,
                            "redo" => st.redo > 0,
                            _ => true,
                        };
                        if pre {
                            journal = Some(cual);
                            marca("ok", None);
                        } else {
                            marca("err", Some(format!("nada que {cual} (undo={} redo={})", st.undo, st.redo)));
                        }
                    }
                }
                OpPlan::Entrega { out, preset, draft, cola } => {
                    // Recibo de consumo en seco: la IA ve qué
                    // params aplicarán y cuáles abstienen antes
                    // de renderizar (también en dry_run).
                    let consumo = douno_export::consumir_params(&sim);
                    norm.push(json!({"c": c, "a": {"out": out, "preset": preset, "draft": draft, "cola": cola},
                                     "consumo": consumo.recibo.a_json(),
                                     "cola_journalada": consumo.cola.len()}));
                    if ops_in.len() > 1 {
                        marca("err", Some(
                            "ex.out con out es entrega separada: debe ir solo en el plan".into(),
                        ));
                    } else {
                        entrega = Some((out, preset, draft, cola));
                        marca("ok", None);
                    }
                }
                OpPlan::Abst(why) => {
                    norm.push(json!({"c": c, "a": a}));
                    marca("abst", Some(why));
                }
                OpPlan::Err(e) => {
                    norm.push(json!({"c": c, "a": a}));
                    marca("err", Some(e));
                }
            }
            let _ = hay_journal;
        }
        let n_ok = res.iter().filter(|r| r["st"] == json!("ok")).count();
        let n_abst = res.iter().filter(|r| r["st"] == json!("abst")).count();
        let n_err = res.iter().filter(|r| r["st"] == json!("err")).count();
        let todo_ok = n_ok == ops_in.len();
        let extra_m = json!({"req_b": req_b, "req_tk": tk_aprox(req_b), "plan_tk": plan_tk});

        let mut v = json!({
            "v": AI_V, "ok": if todo_ok { 1 } else { 0 },
            "dry": if dry { 1 } else { 0 }, "applied": 0,
            "base_rev": base_rev, "r": rev,
            "n": norm, "res": res,
            "atomic": "ed.*+param+ecap-mut=1 rev (Session::edit); jr.* solo; sin parcial salvo allow_partial",
        });
        if let Some(g) = req.get("goal") {
            v["goal"] = g.clone();
        }
        if dry {
            return (200, con_medicion(v, ref_b, extra_m));
        }
        if let Some(max) = self.sobre_budget() {
            v["e"] = json!(format!("budget superado (tk_max={max}): plan no aplicado; baja percepcion o sube budget.set"));
            v["abst"] = json!(1);
            return (200, con_medicion(v, ref_b, extra_m));
        }
        // Aplicar: registrar abstenciones como nota del puente
        // (persistida). En dry_run no.
        for r in res.iter().filter(|r| r["st"] == json!("abst")) {
            let intent = Intent {
                kind: r["c"].as_str().unwrap_or("ai").to_string(),
                label: format!("plan IA {}", r["c"].as_str().unwrap_or("")),
                commands: None,
                op: None,
                ctx: None,
                confirm: false,
            };
            let motivo = format!("abstención declarada: {}", r["e"].as_str().unwrap_or(""));
            self.abstener(&intent, motivo);
        }
        if !todo_ok && !allow_partial {
            v["e"] = json!(format!(
                "plan no aplicado: {n_abst} abstencion(es), {n_err} error(es); atomicidad: nada parcial sin allow_partial:true"
            ));
            return (422, con_medicion(v, ref_b, extra_m));
        }
        if n_ok == 0 {
            v["e"] = json!("plan no aplicado: ninguna op aplicable");
            return (422, con_medicion(v, ref_b, extra_m));
        }
        if let Some((out, preset, draft, cola)) = entrega {
            return match self.entregar(&out, preset.as_deref(), draft, cola.as_ref()) {
                Ok(entrega_json) => {
                    v["ok"] = json!(1);
                    v["applied"] = json!(1);
                    v["entrega"] = entrega_json;
                    let codigos = vec![json!("ex.out")];
                    self.registrar_exec(
                        fuente,
                        rev,
                        rev,
                        codigos,
                        json!({"as": [], "cl": [], "tr": [], "pm": []}),
                        req.get("goal").cloned(),
                    );
                    v["exec_seq"] = json!(self.exec_seq);
                    (200, con_medicion(v, ref_b, extra_m))
                }
                Err(e) => {
                    v["ok"] = json!(0);
                    v["e"] = json!(e);
                    (422, con_medicion(v, ref_b, extra_m))
                }
            };
        }
        let comandos_aplicados = comandos.clone();
        let resultado = if let Some(cual) = journal {
            match cual {
                "undo" => self.session.undo(),
                "redo" => self.session.redo(),
                _ => self.session.snapshot(),
            }
        } else {
            self.session.edit(comandos)
        };
        match resultado {
            Ok(()) => {
                let nueva = self.session.status().revision;
                v["ok"] = json!(1);
                v["applied"] = json!(1);
                v["r"] = json!(nueva);
                v["rev_delta"] = json!(nueva - rev);
                if !todo_ok {
                    v["partial"] = json!(1);
                    v["skipped"] = json!(res
                        .iter()
                        .filter(|r| r["st"] != json!("ok"))
                        .map(|r| r["i"].clone())
                        .collect::<Vec<_>>());
                }
                v["ch"] = diff_compacto(&antes, &self.estado_compacto());
                if let Some(args) = &voz_args {
                    // Síntesis DESPUÉS del journal: el perfil ya es
                    // verdad del proyecto (undo exacto); el WAV y
                    // su recibo declaran Kokoro o fallback.
                    match self.sintetizar_voz(args, nueva) {
                        Ok(recibo) => v["voz"] = recibo,
                        Err(e) => v["voz"] = json!({"ok": 0, "e": e,
                            "nota": "perfil journalado; la sintesis no dejo WAV"}),
                    }
                }
                let used = usados(&comandos_aplicados);
                v["used"] = used.clone();
                // Registro exec.* consultable por delta (seq).
                let codigos: Vec<Value> = res
                    .iter()
                    .filter(|r| r["st"] == json!("ok"))
                    .map(|r| r["c"].clone())
                    .collect();
                self.registrar_exec(fuente, rev, nueva, codigos, used, req.get("goal").cloned());
                v["exec_seq"] = json!(self.exec_seq);
                (200, con_medicion(v, ref_b, extra_m))
            }
            Err(e) => {
                // La simulación era exacta; si el motor aun así
                // rechaza, su lote atómico garantiza cero parcial.
                v["ok"] = json!(0);
                v["e"] = json!(format!("motor rechazo el lote atomico, sin revision nueva: {e}"));
                (422, con_medicion(v, ref_b, extra_m))
            }
        }
    }


    /// Registro exec.* de una operación IA aplicada (memoria del
    /// puente, máx. 256; delta por seq en ai_exec/exec.log).
    fn registrar_exec(
        &mut self,
        src: &str,
        from: u64,
        to: u64,
        ops: Vec<Value>,
        used: Value,
        goal: Option<Value>,
    ) {
        self.exec_seq += 1;
        let mut e = json!({
            "seq": self.exec_seq, "src": src, "from": from, "to": to,
            "ops": ops, "used": used,
        });
        if let Some(g) = goal {
            e["goal"] = g;
        }
        self.exec_log.push(e);
        if self.exec_log.len() > 256 {
            let sobra = self.exec_log.len() - 256;
            self.exec_log.drain(..sobra);
        }
    }

    /// GET /api/ai/exec?since=seq — delta del registro IA.
    fn ai_exec(&self, since: Option<u64>) -> (u16, Value) {
        let desde = since.unwrap_or(0);
        let entradas: Vec<Value> = self
            .exec_log
            .iter()
            .filter(|e| e["seq"].as_u64().unwrap_or(0) > desde)
            .take(64)
            .cloned()
            .collect();
        let primero = self.exec_log.first().and_then(|e| e["seq"].as_u64()).unwrap_or(0);
        let total = self.exec_log.iter().filter(|e| e["seq"].as_u64().unwrap_or(0) > desde).count();
        let v = json!({
            "v": AI_V, "ok": 1, "r": self.session.status().revision,
            "seq": self.exec_seq, "from": desde, "log": entradas,
            "total": total, "has_more": total > 64,
            "gap": if desde + 1 < primero { 1 } else { 0 },
            "nota": "registro persistido en puente-estado.json; journal=verdad del proyecto; gap=1 si se truncó antes de since",
        });
        (200, con_medicion(v, self.ref_verboso(), json!({})))
    }

    /// Clasifica un intercambio IA/MCP/media en el libro integral.
    /// Se llama al cerrar `handle`, con los bytes reales de
    /// petición y respuesta; la media PNG tokeniza por resolución
    /// (fórmula declarada), no por peso del archivo.
    fn contabilizar(&mut self, method: &str, raw_path: &str, body: &[u8], r: &(u16, &'static str, Vec<u8>)) {
        let path = raw_path.split('?').next().unwrap_or("/");
        if let Some(ParamValue::Num { v }) =
            self.session.project().params.get("budget|proyecto|tk_max")
        {
            self.ledger.tk_max = Some(*v as u64);
        }
        if (path == "/api/frame" || path == "/api/viewer") && r.1 == "image/png" {
            let w = query_u64(raw_path, "w").unwrap_or(960) as u32;
            let h = query_u64(raw_path, "h").unwrap_or(540) as u32;
            self.ledger.registrar_media(
                &format!("{method} {path} {w}x{h}"),
                body.len() as u64,
                r.2.len() as u64,
                vec![MediaItem::imagen(w, h)],
            );
            return;
        }
        let cuerpo: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        let fase_ecap = |c: &str| match c {
            "perception.get" => Fase::PercepcionTexto,
            "budget.get" | "budget.usage" => Fase::Reporte,
            _ => Fase::Ecap,
        };
        let (fase, detalle) = match path {
            "/api/ai/catalog" => (Fase::Catalogo, String::new()),
            "/api/ai/state" => (
                if query_u64(raw_path, "since").is_some() { Fase::Delta } else { Fase::Estado },
                String::new(),
            ),
            "/api/ai/perception" => (Fase::PercepcionTexto, format!(" lv={}", query_str(raw_path, "lv").unwrap_or_default())),
            "/api/ai/plan" => (Fase::Plan, String::new()),
            "/api/ai/budget" => (Fase::Reporte, String::new()),
            "/api/ai/exec" => (Fase::Ecap, " exec.log".to_string()),
            "/api/ai/ecap" => {
                let c = cuerpo.get("c").and_then(|x| x.as_str()).unwrap_or("");
                (fase_ecap(c), format!(" {c}"))
            }
            "/api/mcp/manifest" => (Fase::Herramienta, " manifest".to_string()),
            "/mcp" => {
                let metodo = cuerpo.get("method").and_then(|x| x.as_str()).unwrap_or("");
                if metodo != "tools/call" {
                    (Fase::Herramienta, format!(" {metodo}"))
                } else {
                    let nombre = cuerpo.pointer("/params/name").and_then(|x| x.as_str()).unwrap_or("");
                    let args = cuerpo.pointer("/params/arguments").cloned().unwrap_or(Value::Null);
                    let fase = match nombre {
                        "edit_catalog" => Fase::Catalogo,
                        "edit_state" => {
                            if args.get("since").is_some() { Fase::Delta } else { Fase::Estado }
                        }
                        "edit_plan" | "edit_apply" => Fase::Plan,
                        "edit_ecap" => fase_ecap(
                            args.get("ecap").unwrap_or(&args).get("c")
                                .and_then(|x| x.as_str()).unwrap_or(""),
                        ),
                        _ => Fase::Herramienta,
                    };
                    (fase, format!(" {nombre}"))
                }
            }
            _ => (Fase::Otro, String::new()),
        };
        self.ledger.registrar_texto(
            fase,
            &format!("{method} {path}{detalle}"),
            body.len() as u64,
            r.2.len() as u64,
        );
    }

    /// GET /api/ai/budget — libro integral por fase + límite.
    /// Los contadores son hasta la llamada anterior; esta respuesta
    /// se contabiliza como fase `reporte` al cerrar.
    fn sobre_budget(&self) -> Option<u64> {
        let limite = match self.session.project().params.get("budget|proyecto|tk_max") {
            Some(ParamValue::Num { v }) => *v as u64,
            _ => return None,
        };
        if self.ledger.tk_total() > limite { Some(limite) } else { None }
    }

    fn ai_budget(&self) -> Value {
        let p = self.session.project();
        let limite = match p.params.get("budget|proyecto|tk_max") {
            Some(ParamValue::Num { v }) => Some(*v as u64),
            _ => None,
        };
        let l = &self.ledger;
        let fases: Vec<Value> = Fase::TODAS.iter()
            .map(|f| (*f, l.totales(*f)))
            .filter(|(_, t)| t.calls > 0)
            .map(|(f, t)| json!([f.clave(), t.calls, t.req_b, t.resp_b, t.bytes(), t.tk_texto, t.tk_media, t.tk()]))
            .collect();
        let mut v = json!({
            "v": AI_V, "ok": 1, "r": self.session.status().revision,
            "calls": self.ai_calls,
            "req_b": self.ai_req_b, "req_tk": tk_aprox(self.ai_req_b as usize),
            "resp_b": self.ai_resp_b, "resp_tk": tk_aprox(self.ai_resp_b as usize),
            "tk_max": limite, "total_tk": l.tk_total(),
            "proyecto": l.proyecto, "sesion": l.sesion,
            "medido_tk": l.tk_medido(),
            "razonamiento_tk": l.usage_razonamiento_tk,
            "total_parcial": if l.total_parcial() { 1 } else { 0 },
            "usage": {
                "reportes": l.usage_reportes,
                "input_tk": l.usage_input_tk, "output_tk": l.usage_output_tk,
                "razonamiento_tk": l.usage_razonamiento_tk,
                "estado": if l.usage_reportes == 0 { "sin_reportar" } else { "reportado" },
            },
            "fases_f": "[fase,calls,req_b,resp_b,bytes,tk_texto,tk_media,tk]",
            "fases": fases,
            "formulas": {
                "texto": douno_core::token_ledger::FORMULA_TEXTO,
                "imagen": douno_core::token_ledger::FORMULA_IMAGEN,
                "audio": douno_core::token_ledger::FORMULA_AUDIO,
                "total": douno_core::token_ledger::REGLA_TOTAL,
            },
            "compacto": l.reporte_compacto(),
            "ev_cache": [self.ev_cache.entradas.len(), self.ev_cache.hits,
                         self.ev_cache.hits_cliente, self.ev_cache.misses,
                         self.ev_cache.bytes_omitidos, self.ev_cache.corruptas],
            "ev_cache_f": "[entradas,hits_servidos,hits_cliente_omitidos,misses,bytes_omitidos,corruptas] cache evidencias sha256 persistente",
            "nota": "libro integral persistido en puente-estado.json (ledger), hasta la llamada anterior; esta respuesta cuenta como reporte; enforcement: sobre tk_max se bloquean mutaciones de plan/ecap y percepcion lv>=2, nunca lecturas ni budget.set",
        });
        if let Some(max) = limite {
            v["resto_tk"] = json!(max.saturating_sub(l.tk_total()));
            v["sobre_limite"] = json!(if l.tk_total() > max { 1 } else { 0 });
        }
        con_medicion(v, self.ref_verboso(), json!({}))
    }

    /// POST /api/ai/ecap {c,a,base_rev?,dry_run?} — familias ECAP.
    /// Lecturas sin base_rev; mutaciones exigen base_rev actual y
    /// journalan params en 1 revisión (atómicas, undo exacto).
    fn ai_ecap(&mut self, req: &Value, req_b: usize) -> (u16, Value) {
        let ref_b = self.ref_verboso();
        let rev = self.session.status().revision;
        let extra = json!({"req_b": req_b, "req_tk": tk_aprox(req_b)});
        let c = req.get("c").and_then(|x| x.as_str()).unwrap_or("");
        let a = req.get("a").cloned().unwrap_or_else(|| json!({}));
        let salida = |code: u16, mut v: Value| {
            v["c"] = json!(c);
            (code, con_medicion(v, ref_b, extra.clone()))
        };
        if !a.is_object() {
            return salida(400, json!({"v": AI_V, "ok": 0, "r": rev, "e": "a debe ser objeto"}));
        }
        if let Some(u) = usage_de(req) {
            match u {
                Ok(usage) => { let _ = self.ledger.registrar_usage("usage en ecap", usage); }
                Err(e) => return salida(400, json!({"v": AI_V, "ok": 0, "r": rev,
                    "e": format!("usage invalido: {e}")})),
            }
        }
        let p = self.session.project().clone();
        // ---- lecturas ricas b2 (AV Signature/entidades/research
        // estructurado, solo puente: miden/leen registros) y resto
        // semantica compartida douno_core::ecap::read (nativo
        // project_ecap: intent/plan/mem/eval + vista params).
        match c {
            "budget.usage" => {
                // a = campos usage directos (o a.usage{...}).
                let envoltorio = if a.get("usage").is_some() { a.clone() } else { json!({"usage": a}) };
                return match usage_de(&envoltorio) {
                    Some(Ok(usage)) => match self.ledger.registrar_usage("budget.usage", usage) {
                        Ok(_) => salida(200, json!({"v": AI_V, "ok": 1, "r": rev,
                            "registrado": 1, "compacto": self.ledger.reporte_compacto(),
                            "total_tk": self.ledger.tk_total(),
                            "nota": "solo razonamiento suma al integral; input/output se guardan para contrastar"})),
                        Err(e) => salida(400, json!({"v": AI_V, "ok": 0, "r": rev, "e": e})),
                    },
                    Some(Err(e)) => salida(400, json!({"v": AI_V, "ok": 0, "r": rev,
                        "e": format!("usage invalido: {e}")})),
                    None => salida(400, json!({"v": AI_V, "ok": 0, "r": rev,
                        "e": "budget.usage necesita a:{input_tk?,output_tk?,razonamiento_tk?,fuente}"})),
                };
            }
            "ref.get" => {
                if let Some((code, v)) = self.evidencia_buscar("ref.get", &a) {
                    return salida(code, v);
                }
                let firmas = leer_firmas(&p);
                if let Some(id) = arg_str(&a, &["id"]) {
                    return match firmas.iter().find(|f| f.id == id) {
                        Some(f) => {
                            let (code, v) = self.evidencia_guardar("ref.get", &a, 200,
                                json!({"v": AI_V, "ok": 1, "r": rev,
                                    "firma": serde_json::to_value(f).unwrap_or(Value::Null)}));
                            salida(code, v)
                        }
                        None => salida(404, json!({"v": AI_V, "ok": 0, "r": rev,
                            "e": format!("sin firma AV {id} (ref.profile desde asset registrado)"),
                            "firmas": firmas.iter().map(|f| f.id.clone()).collect::<Vec<_>>()})),
                    };
                }
                let mut v = json!({"v": AI_V, "ok": 1, "r": rev,
                    "firmas": firmas.iter().map(firma_compacta).collect::<Vec<_>>(),
                    "ref": params_prefijo(&p.params, "ref|proyecto|", 32)});
                if firmas.is_empty() {
                    v["abs"] = json!(["sin AV Signature: registra material y ref.profile{asset} mide ritmo/cortes/paleta/loudness; no se inventa perfil"]);
                }
                let (code, v) = self.evidencia_guardar("ref.get", &a, 200, v);
                return salida(code, v);
            }
            "research.get" => {
                let registros = leer_research(&p);
                if let Some(id) = arg_str(&a, &["id"]) {
                    return match registros.iter().find(|x| x.id == id) {
                        Some(x) => salida(200, json!({"v": AI_V, "ok": 1, "r": rev,
                            "research": serde_json::to_value(x).unwrap_or(Value::Null)})),
                        None => salida(404, json!({"v": AI_V, "ok": 0, "r": rev,
                            "e": format!("sin registro research {id}")})),
                    };
                }
                return salida(200, json!({"v": AI_V, "ok": 1, "r": rev,
                    "research_cols": ["id","titulo","conf","decision","proc","fuente"],
                    "research": registros.iter().map(research_compacto).collect::<Vec<_>>(),
                    "nota": MOTIVO_RESEARCH}));
            }
            "sem.get" => {
                let registros = leer_sem(&p);
                if let Some(id) = arg_str(&a, &["id"]) {
                    return match registros.iter().find(|x| x.id == id) {
                        Some(x) => salida(200, json!({"v": AI_V, "ok": 1, "r": rev,
                            "entidad": serde_json::to_value(x).unwrap_or(Value::Null)})),
                        None => salida(404, json!({"v": AI_V, "ok": 0, "r": rev,
                            "e": format!("sin registro sem {id}")})),
                    };
                }
                let kind = arg_str(&a, &["kind", "tipo"]);
                let decision = arg_str(&a, &["decision", "dec"]);
                let tgt_f = arg_str(&a, &["tgt", "target"]);
                let ent: Vec<Value> = registros.iter()
                    .filter(|x| kind.map(|k| x.tipo.as_str() == k).unwrap_or(true))
                    .filter(|x| decision.map(|d| x.decision.as_str() == d).unwrap_or(true))
                    .filter(|x| tgt_f.map(|t| x.tgt == t).unwrap_or(true))
                    .map(sem_compacto).collect();
                let prefijo = match tgt_f {
                    Some(t) => format!("sem|{t}|"),
                    None => "sem|".to_string(),
                };
                let sem: Vec<Value> = params_prefijo(&p.params, &prefijo, 96).into_iter()
                    .filter(|kv| !kv[0].as_str().unwrap_or("").starts_with("sem|ent:"))
                    .take(64).collect();
                let vacio = ent.is_empty() && sem.is_empty();
                let mut v = json!({"v": AI_V, "ok": 1, "r": rev,
                    "ent_cols": ["id","kind","nombre","tgt","conf","decision","proc","evidencia_f"],
                    "ent": ent, "sem": sem});
                if vacio {
                    v["abs"] = json!(["sin datos semanticos/entidades en el proyecto (sem.* vacio); no se inventan: aporta con sem.set"]);
                }
                return salida(200, v);
            }
            "research.query" => {
                let q = arg_str(&a, &["q", "query", "v"]).unwrap_or("");
                let ql = q.to_lowercase();
                let lim = arg_u64(&a, &["lim", "limit"]).unwrap_or(16).clamp(1, 32) as usize;
                let terminos: Vec<&str> = ql.split_whitespace().collect();
                let puntua = |texto: &str| -> usize {
                    let t = texto.to_lowercase();
                    terminos.iter().filter(|x| t.contains(*x)).count()
                };
                let mut estructurados: Vec<(usize, Value)> = Vec::new();
                for x in leer_research(&p) {
                    let s = puntua(&format!("{} {} {} {}", x.titulo, x.texto, x.fuente, x.id));
                    if terminos.is_empty() || s > 0 {
                        let snippet: String = x.texto.chars().take(160).collect();
                        estructurados.push((s, json!(["research", x.id, x.titulo,
                            x.decision.as_str(), x.conf, x.fuente, snippet])));
                    }
                }
                for f in leer_firmas(&p) {
                    let s = puntua(&format!("{} {} {}", f.nombre, f.resumen(), f.id));
                    if terminos.is_empty() || s > 0 {
                        estructurados.push((s, json!(["ref", f.id, f.resumen()])));
                    }
                }
                for x in leer_sem(&p) {
                    let s = puntua(&format!("{} {} {}", x.nombre, x.resumen(), x.id));
                    if terminos.is_empty() || s > 0 {
                        estructurados.push((s, json!(["sem", x.id, x.resumen()])));
                    }
                }
                estructurados.sort_by(|x, y| y.0.cmp(&x.0));
                let mut hits: Vec<Value> = estructurados.into_iter()
                    .take(lim).map(|(_, v)| v).collect();
                for (k, v) in &p.params {
                    if hits.len() >= lim { break; }
                    let dom = k.split('|').next().unwrap_or("");
                    if !matches!(dom, "research"|"ref"|"memoria"|"intent"|"sem"|"plan") { continue; }
                    if k.contains("|sig:") || k.ends_with("|sig_n") || k.ends_with("|rec") { continue; }
                    let val = param_json(v);
                    let texto = format!("{k} {val}").to_lowercase();
                    if ql.is_empty() || ql.split_whitespace().all(|t| texto.contains(t)) {
                        hits.push(json!([k, val]));
                    }
                }
                let ops: Vec<Value> = CATALOGO.iter().filter(|o| {
                    let t = format!("{} {} {}", o.0, o.2, o.3).to_lowercase();
                    !ql.is_empty() && ql.split_whitespace().any(|x| t.contains(x))
                }).take(16).map(|o| json!([o.0, o.8])).collect();
                return salida(200, json!({"v": AI_V, "ok": 1, "r": rev, "q": q,
                    "hits": hits, "ops": ops, "nota": MOTIVO_RESEARCH,
                    "hit_cols": "[tipo,id,resumen|titulo,decision?,conf?,fuente?,snippet?] o [clave_param,valor] legado"}));
            }
            _ => {}
        }
        // ---- lecturas de params: semántica compartida con el MCP
        // nativo (douno_core::ecap::read); research.query añade las
        // ops de este catálogo (hits idénticos en ambas superficies).
        if let Some(lectura) = douno_core::ecap::read(c, &a, &p.params) {
            return match lectura {
                Ok(mut cuerpo) => {
                    if c == "research.query" {
                        let q = arg_str(&a, &["q", "query", "v"]).unwrap_or("");
                        let ql = q.to_lowercase();
                        cuerpo["ops"] = json!(CATALOGO.iter().filter(|o| {
                            let t = format!("{} {} {}", o.0, o.2, o.3).to_lowercase();
                            !ql.is_empty() && ql.split_whitespace().any(|x| t.contains(x))
                        }).take(16).map(|o| json!([o.0, o.8])).collect::<Vec<_>>());
                    }
                    cuerpo["v"] = json!(AI_V);
                    cuerpo["ok"] = json!(1);
                    cuerpo["r"] = json!(rev);
                    salida(200, cuerpo)
                }
                Err(e) => salida(400, json!({"v": AI_V, "ok": 0, "r": rev, "e": e})),
            };
        }
        // ---- lecturas de superficie (catálogo/medición/contadores)
        match c {
            "org.query" => {
                // Biblioteca/coleccion inteligente: regla guardada o
                // filtro directo, evaluados sobre el proyecto actual.
                let regla = if let Some(nombre) = arg_str(&a, &["coleccion", "collection", "nombre"]) {
                    match douno_core::organizacion::regla_guardada(&p, nombre) {
                        Ok(Some(r)) => r,
                        Ok(None) => return salida(404, json!({"v": AI_V, "ok": 0, "r": rev,
                            "e": format!("sin coleccion inteligente {nombre:?}; guardala con org.save"),
                            "colecciones": douno_core::organizacion::colecciones(&p),
                            "subclips": douno_core::organizacion::subclips_params(&p.params)})),
                        Err(e) => return salida(400, json!({"v": AI_V, "ok": 0, "r": rev, "e": e.to_string()})),
                    }
                } else {
                    let mut filtro = a.clone();
                    if let Some(o) = filtro.as_object_mut() {
                        o.remove("lim"); o.remove("limit");
                    }
                    match serde_json::from_value::<douno_core::organizacion::Regla>(filtro) {
                        Ok(r) => r,
                        Err(e) => return salida(400, json!({"v": AI_V, "ok": 0, "r": rev,
                            "e": format!("filtro org.query invalido: {e}")})),
                    }
                };
                let lim = arg_u64(&a, &["lim", "limit"]).unwrap_or(64).clamp(1, 256) as usize;
                return match douno_core::organizacion::consultar(&p, &regla) {
                    Ok(filas) => {
                        let total = filas.len();
                        salida(200, json!({"v": AI_V, "ok": 1, "r": rev,
                            "regla": serde_json::to_value(&regla).unwrap_or(Value::Null),
                            "total": total,
                            "assets": filas.iter().take(lim).map(|f| json!({
                                "id": f.id, "path": f.path, "audio": f.audio,
                                "dur_s": (f.duracion_s * 1000.0).round() / 1000.0,
                                "rating": f.rating, "tags": f.tags,
                                "usos": f.usos, "duplicado": f.duplicado,
                            })).collect::<Vec<_>>(),
                            "duplicados": douno_core::organizacion::duplicados(&p),
                            "colecciones": douno_core::organizacion::colecciones(&p),
                            "subclips": douno_core::organizacion::subclips_params(&p.params)}))
                    }
                    Err(e) => salida(400, json!({"v": AI_V, "ok": 0, "r": rev, "e": e.to_string()})),
                };
            }
            "cap.require" => {
                let Some(cod) = arg_str(&a, &["c", "cap", "codigo"]) else {
                    return salida(400, json!({"v": AI_V, "ok": 0, "r": rev, "e": "falta a.c (codigo)"}));
                };
                return salida(200, json!({"v": AI_V, "ok": 1, "r": rev, "cap": cap_info(cod)}));
            }
            "perception.get" => {
                let lv_n = arg_u64(&a, &["lv", "nivel"]).unwrap_or(0);
                if lv_n > 6 {
                    return salida(400, json!({"v": AI_V, "ok": 0, "r": rev, "e": "lv fuera de 0..6"}));
                }
                let lv = lv_n as u8;
                let tgt = arg_str(&a, &["tgt", "target"]).map(|x| x.to_string());
                let opts = MediaOpts {
                    enabled: arg_bool(&a, &["media"]).unwrap_or(true),
                    bytes: arg_u64(&a, &["media_bytes"]),
                    frag_s: arg_u64(&a, &["frag_s"]),
                };
                if opts.bytes.is_some_and(|n| n > douno_core::mcp_contract::MAX_MEDIA_BYTES as u64)
                    || opts.frag_s.is_some_and(|n| !(1..=douno_core::mcp_contract::MAX_FRAGMENT_S).contains(&n)) {
                    return salida(400, json!({"v": AI_V, "ok": 0, "r": rev,
                        "e": "media_bytes/frag_s fuera de presupuesto del contrato"}));
                }
                if let Some((code, v)) = self.evidencia_buscar("perception.get", &a) {
                    return salida(code, v);
                }
                let (code, v) = self.ai_perception(lv, tgt.as_deref(), arg_u64(&a, &["at"]), opts);
                let (code, mut v) = self.evidencia_guardar("perception.get", &a, code, v);
                if let Some(o) = v.as_object_mut() {
                    o.remove("m");
                }
                return salida(code, v);
            }
            "exec.log" => {
                let (code, mut v) = self.ai_exec(arg_u64(&a, &["since", "seq"]));
                if let Some(o) = v.as_object_mut() {
                    o.remove("m");
                }
                return salida(code, v);
            }
            "budget.get" => {
                let mut v = self.ai_budget();
                if let Some(o) = v.as_object_mut() {
                    o.remove("m");
                }
                return salida(200, v);
            }
            _ => {}
        }
        // ---- mutaciones (params journalados)
        if !douno_core::ecap::es_mutacion_ecap(&c) && c != "ref.profile" {
            return salida(400, json!({"v": AI_V, "ok": 0, "r": rev,
                "e": format!("codigo ECAP desconocido: {c} (ver catalogo ecap[])")}));
        }
        if c != "budget.set" {
            if let Some(max) = self.sobre_budget() {
                return salida(200, json!({"v": AI_V, "ok": 0, "abst": 1, "applied": 0,
                    "r": rev, "e": format!("budget superado (tk_max={max}, total={}): mutacion ECAP no aplicada; lecturas y budget.set siguen abiertas", self.ledger.tk_total())}));
            }
        }
        let Some(base_rev) = req.get("base_rev").and_then(|b| b.as_u64()) else {
            return salida(400, json!({"v": AI_V, "ok": 0, "r": rev,
                "e": "base_rev requerido para mutacion ECAP"}));
        };
        if base_rev != rev {
            return salida(409, json!({"v": AI_V, "ok": 0, "r": rev, "e": "base_rev_obsoleta",
                "base_rev": base_rev, "hint": "GET /api/ai/state?since=base_rev y replantea"}));
        }
        let cmds = match ecap_mutation_cmds(c, &a, &p) {
            Ok(cmds) => cmds,
            Err((true, m)) => {
                return salida(200, json!({"v": AI_V, "ok": 0, "abst": 1, "applied": 0,
                    "r": rev, "e": m}));
            }
            Err((false, m)) => {
                return salida(400, json!({"v": AI_V, "ok": 0, "applied": 0, "r": rev, "e": m}));
            }
        };
        for cmd in &cmds {
            if let Command::SetParam { domain, target, name, .. } = cmd {
                if toca_protegida(&p.params, domain, target, name) {
                    return salida(200, json!({"v": AI_V, "ok": 0, "abst": 1, "applied": 0,
                        "r": rev, "e": format!("{domain}|{target}|{name} está protegida")}));
                }
                if let Err(e) = target_existe(&p, target) {
                    return salida(422, json!({"v": AI_V, "ok": 0, "applied": 0, "r": rev, "e": e}));
                }
            }
        }
        let used = usados(&cmds);
        if req.get("dry_run").and_then(|d| d.as_bool()).unwrap_or(false) {
            let mut sim = p.clone();
            return match douno_timeline::apply_batch(&mut sim, &cmds) {
                Ok(()) => {
                let mut v = json!({"v": AI_V, "ok": 1, "dry": 1, "applied": 0,
                    "r": rev, "used": used});
                if c == "au.voice" {
                    v["perfil"] = douno_core::voz_catalogo::PerfilVozAbierto::desde_json(&a).a_json();
                    v["backend"] = douno_gen_audio::kokoro::disponibilidad();
                }
                salida(200, v)
            }
                Err(e) => salida(422, json!({"v": AI_V, "ok": 0, "dry": 1, "applied": 0,
                    "r": rev, "e": format!("motor: {e}")})),
            };
        }
        let antes = self.estado_compacto();
        match self.session.edit(cmds) {
            Ok(()) => {
                let nueva = self.session.status().revision;
                let mut v = json!({"v": AI_V, "ok": 1, "applied": 1, "r": nueva,
                    "rev_delta": nueva - rev, "used": used,
                    "ch": diff_compacto(&antes, &self.estado_compacto())});
                if c == "ref.profile" || c == "ref.set" {
                    let firmas = leer_firmas(self.session.project());
                    let elegida = arg_str(&a, &["id"])
                        .and_then(|id| firmas.iter().find(|f| f.id == id))
                        .or_else(|| firmas.last());
                    if let Some(f) = elegida {
                        v["firma"] = firma_compacta(f);
                        v["resumen"] = json!(f.resumen());
                        if !f.abs.is_empty() {
                            v["abs"] = json!(f.abs);
                        }
                    }
                }
                if c == "au.voice" {
                    match self.sintetizar_voz(&a, nueva) {
                        Ok(recibo) => v["voz"] = recibo,
                        Err(e) => v["voz"] = json!({"ok": 0, "e": e,
                            "nota": "perfil journalado; la sintesis no dejo WAV"}),
                    }
                }
                if c == "eval.q" {
                    if let Ok((q, detalle)) = eval_q(&a) {
                        v["q"] = json!(q);
                        v["detalle"] = detalle;
                    }
                }
                self.registrar_exec("ecap", rev, nueva, vec![json!(c)], used, None);
                v["exec_seq"] = json!(self.exec_seq);
                salida(200, v)
            }
            Err(e) => salida(422, json!({"v": AI_V, "ok": 0, "applied": 0, "r": rev,
                "e": format!("motor rechazo el lote atomico, sin revision nueva: {e}")})),
        }
    }

    /// Percepción selectiva ECAP lv 0..6 sobre el proyecto real del
    /// puente. Solo datos que el proyecto trae (music_map, clip maps,
    /// params); lo que falta va en abs[] nombrado, nunca inventado.
    fn ai_perception(&mut self, lv: u8, tgt: Option<&str>, at: Option<u64>, opts: MediaOpts) -> (u16, Value) {
        let ref_b = self.ref_verboso();
        let rev = self.session.status().revision;
        if lv >= 2 {
            if let Some(max) = self.sobre_budget() {
                let v = json!({"v": AI_V, "ok": 0, "abst": 1, "r": rev, "lv": lv,
                    "e": format!("budget superado (tk_max={max}, total={}): percepcion lv>=2 bloqueada; lv0/lv1 y budget.set siguen abiertas", self.ledger.tk_total()),
                    "compacto": self.ledger.reporte_compacto()});
                return (429, con_medicion(v, ref_b, json!({})));
            }
        }
        if lv > 6 {
            let v = json!({"v": AI_V, "ok": 0, "r": rev, "e": "lv fuera de 0..6"});
            return (400, con_medicion(v, ref_b, json!({})));
        }
        // Sin cache aqui dentro: la unica del puente es la capa de
        // evidencias (ev/have/ev_sha sobre douno_core::
        // evidencia_cache) que envuelve a perception.get en HTTP y
        // ECAP; cachear tambien aqui duplicaba almacenamiento.
        let p = self.session.project();
        let fps = p.profile.fps.num as f64 / p.profile.fps.den.max(1) as f64;
        let r3 = |x: f64| (x * 1000.0).round() / 1000.0;
        let mut abs: Vec<Value> = vec![];
        // Filtro de destino: asset id, clip:N o N.
        let clip_filtro: Option<u64> = tgt.and_then(|t| {
            t.strip_prefix("clip:")
                .and_then(|n| n.parse().ok())
                .or_else(|| t.parse().ok())
        });
        let asset_filtro: Option<&str> = tgt.filter(|_| clip_filtro.is_none());
        let clips: Vec<(&Track, &Clip)> = p
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(move |c| (t, c)))
            .filter(|(_, c)| clip_filtro.map(|id| c.id == id).unwrap_or(true))
            .filter(|(_, c)| asset_filtro.map(|a| c.asset_id == a).unwrap_or(true))
            .filter(|(_, c)| {
                at.map(|f| c.start_frame <= f && f < c.start_frame + c.frames)
                    .unwrap_or(true)
            })
            .collect();
        let dur_f = p
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(|c| c.start_frame + c.frames))
            .max()
            .unwrap_or(0);
        // Copias propias para entregar media con &mut self
        // (visor) sin pelear con el préstamo del proyecto.
        let media_clips: Vec<(bool, u64, String, u64, u64, u64)> = clips
            .iter()
            .map(|(t, c)| (t.kind == TrackKind::Video, c.id, c.asset_id.clone(),
                           c.start_frame, c.frames, c.source_start))
            .collect();
        let media_assets: Vec<(String, PathBuf)> = p.assets.iter()
            .filter(|a| asset_filtro.map(|x| a.id == x).unwrap_or(true))
            .map(|a| (a.id.clone(), a.path.clone()))
            .collect();
        let media_profile = p.profile.clone();
        let clips_total = p.tracks.iter().map(|t| t.clips.len()).sum::<usize>();
        let mut v = json!({
            "v": AI_V, "ok": 1, "r": rev, "lv": lv,
            "pf": [p.profile.width, p.profile.height, p.profile.fps.num, p.profile.fps.den],
            "dur_f": dur_f, "dur_s": r3(dur_f as f64 / fps),
            "tone": p.tone,
            "as": p.assets.iter()
                .filter(|a| asset_filtro.map(|x| a.id == x).unwrap_or(true))
                .map(|a| json!([a.id, if a.map.has_audio { 1 } else { 0 },
                                 r3(a.map.duration as f64 / SR as f64)]))
                .collect::<Vec<_>>(),
            "musica": {"bpm": p.music_map.bpm, "conf": r3(p.music_map.confidence as f64),
                       "dur_s": r3(p.music_map.duration as f64 / SR as f64)},
            "n_tr": p.tracks.len(), "n_cl": clips.len(), "n_pm": p.params.len(),
        });
        if lv >= 1 {
            // Estructura y cortes reales de la timeline.
            v["tr"] = json!(p
                .tracks
                .iter()
                .map(|t| json!([
                    t.id,
                    if t.kind == TrackKind::Video { "v" } else { "a" },
                    t.clips
                        .iter()
                        .filter(|c| clips.iter().any(|(_, x)| x.id == c.id))
                        .take(64)
                        .map(|c| json!([
                            c.id,
                            p.assets.iter().position(|a| a.id == c.asset_id),
                            c.start_frame, c.frames,
                            if c.locked { 1 } else { 0 },
                        ]))
                        .collect::<Vec<_>>(),
                ]))
                .collect::<Vec<_>>());
            let cortes: Vec<u64> = {
                let mut xs: Vec<u64> = clips
                    .iter()
                    .filter(|(t, _)| t.kind == TrackKind::Video)
                    .map(|(_, c)| c.start_frame)
                    .filter(|f| *f > 0)
                    .collect();
                xs.sort_unstable();
                xs.dedup();
                xs
            };
            v["cortes_f"] = json!(cortes.iter().take(64).collect::<Vec<_>>());
        }
        if lv >= 2 {
            // Ritmo/escenas desde music_map y clip maps reales.
            let mm = &p.music_map;
            if mm.beats.is_empty() {
                abs.push(json!("sin beats en music_map (bpm/conf pueden venir vacios): ritmo no inventado"));
            }
            v["ritmo"] = json!({
                "bpm": mm.bpm, "conf": r3(mm.confidence as f64),
                "beats_n": mm.beats.len(),
                "beats_f": mm.beats.iter().take(32)
                    .map(|b| p.profile.frame_at(b.sample)).collect::<Vec<_>>(),
                "secciones": mm.sections.iter().take(16).map(|s| json!([
                    serde_json::to_value(&s.kind).unwrap_or(Value::Null),
                    p.profile.frame_at(s.span.start), p.profile.frame_at(s.span.end),
                    r3(s.confidence as f64),
                ])).collect::<Vec<_>>(),
                "energia_n": mm.energy.len(),
                "rms_max": mm.energy.iter().map(|e| e.rms).fold(0.0f32, f32::max),
            });
            let escenas: Vec<Value> = p
                .assets
                .iter()
                .filter(|a| asset_filtro.map(|x| a.id == x).unwrap_or(true))
                .map(|a| {
                    json!([a.id, a.map.scene_candidates.iter().take(16)
                        .map(|s| p.profile.frame_at(*s)).collect::<Vec<_>>()])
                })
                .collect();
            if escenas.iter().all(|e| e[1].as_array().map(|x| x.is_empty()).unwrap_or(true)) {
                abs.push(json!("sin scene_candidates en clip maps: escenas solo por cortes de timeline"));
            }
            v["escenas_cand_f"] = json!(escenas);
            // Loudness/beats medidos de assets WAV reales en disco.
            let mut medidos = vec![];
            for a in p.assets.iter().filter(|a| asset_filtro.map(|x| a.id == x).unwrap_or(true)) {
                if a.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav")) && a.path.exists() {
                    match medir_wav(&a.path) {
                        Ok(mut m) => { m["as"] = json!(a.id); medidos.push(m); }
                        Err(e) => abs.push(json!(format!("loudness de {} no medible: {e}", a.id))),
                    }
                }
            }
            if medidos.is_empty() {
                abs.push(json!("sin loudness medido: ningun asset WAV 48k real en disco (music_map puede traer bpm/beats del analizador); insumo: WAV 48k o MCP nativo project_perception lv2"));
            } else {
                v["audio_medido"] = json!(medidos);
            }
            let firmas = leer_firmas(p);
            if !firmas.is_empty() {
                v["ref_firmas"] = json!(firmas.iter().map(firma_compacta).collect::<Vec<_>>());
            }
        }
        if lv >= 3 {
            // Frames representativos como referencias temporales.
            v["frames_ref"] = json!(clips
                .iter()
                .take(16)
                .map(|(_, c)| {
                    let ini = c.start_frame;
                    let fin = c.start_frame + c.frames.saturating_sub(1);
                    json!([c.id,
                           p.assets.iter().position(|a| a.id == c.asset_id),
                           [ini, (ini + fin) / 2, fin],
                           p.profile.frame_at(c.source_start)])
                })
                .collect::<Vec<_>>());
            // Pixeles medidos de assets PPM reales; el video
            // comprimido lo mide el MCP nativo (proof del motor).
            let mut pixeles = vec![];
            for a in p.assets.iter().filter(|a| asset_filtro.map(|x| a.id == x).unwrap_or(true)) {
                if a.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ppm")) && a.path.exists() {
                    match medir_ppm(&a.path) {
                        Ok(mut m) => { m["as"] = json!(a.id); pixeles.push(m); }
                        Err(e) => abs.push(json!(format!("pixeles de {} no medibles: {e}", a.id))),
                    }
                }
            }
            if pixeles.is_empty() {
                abs.push(json!("frames_ref son referencias temporales [clip,as_idx,[ini,mid,fin],src_frame_ini]; pixeles medidos solo de PPM: la imagen embebida sale del visor si el asset existe en disco"));
            } else {
                v["pixeles"] = json!(pixeles);
            }
        }
        if lv >= 4 {
            let sem: Vec<Value> = params_prefijo(&p.params, "sem|", 96).into_iter()
                .filter(|kv| !kv[0].as_str().unwrap_or("").starts_with("sem|ent:"))
                .take(64).collect();
            let ent: Vec<Value> = leer_sem(p).iter().map(sem_compacto).collect();
            let sin_entidades = sem.is_empty() && ent.is_empty();
            v["ent"] = json!(ent);
            v["sem"] = json!(sem);
            let voz: Vec<Value> = p
                .assets
                .iter()
                .map(|a| {
                    json!([a.id, a.map.voice_candidates.iter().take(8)
                        .map(|s| json!([p.profile.frame_at(s.start), p.profile.frame_at(s.end)]))
                        .collect::<Vec<_>>()])
                })
                .collect();
            v["voz_cand_f"] = json!(voz);
            if sin_entidades {
                abs.push(json!("sin entidades: el proyecto no trae datos de entidades ni sem.*; voz_cand son candidatos de voz del clip map, no entidades; aporta sem.set"));
            }
        }
        if lv >= 5 {
            let cues: Vec<Value> = p
                .params
                .iter()
                .filter(|(k, _)| {
                    k.starts_with("subtitulos|") || k.contains("transcrip")
                })
                .take(32)
                .map(|(k, val)| {
                    let txt = match val {
                        ParamValue::Text { v } => v.chars().take(120).collect::<String>(),
                        otro => param_json(otro).to_string(),
                    };
                    json!([k, txt])
                })
                .collect();
            v["transcripcion"] = json!(cues);
            if cues.is_empty() {
                abs.push(json!("sin transcripcion/subtitulos en params (subtitulos|* o *transcrip*); no se inventa texto"));
            }
            v["fragmentos"] = json!(clips
                .iter()
                .take(64)
                .map(|(_, c)| json!([
                    c.id,
                    p.assets.iter().position(|a| a.id == c.asset_id),
                    c.start_frame, c.frames,
                ]))
                .collect::<Vec<_>>());
        }
        if lv >= 6 {
            v["pm"] = json!(params_prefijo(&p.params, "", 128));
            v["assets_detalle"] = json!(p
                .assets
                .iter()
                .map(|a| {
                    let m = &a.map.motion;
                    let brillo = if m.is_empty() {
                        Value::Null
                    } else {
                        json!(r3(m.iter().map(|x| x.brightness as f64).sum::<f64>()
                            / m.len() as f64))
                    };
                    json!({"as": a.id, "hash": a.map.hash, "analyzer": a.map.analyzer,
                           "motion_n": m.len(), "brillo_medio": brillo,
                           "escenas_n": a.map.scene_candidates.len(),
                           "voz_n": a.map.voice_candidates.len()})
                })
                .collect::<Vec<_>>());
            v["energia_rms"] = json!(p
                .music_map
                .energy
                .iter()
                .take(32)
                .map(|e| r3(e.rms as f64))
                .collect::<Vec<_>>());
        }
        if tgt.is_some() && clips.is_empty() {
            abs.push(json!(format!("tgt {} sin clips en el proyecto: percepcion vacia declarada", tgt.unwrap_or(""))));
        }

        // ---- Media efectiva embebida (lv3/4 imagenes, lv5
        // fragmento, lv6 ambos), presupuesto compartido.
        if lv >= 3 {
            use douno_core::mcp_contract as mc;
            let mut acc = MediaAcc::new(opts);
            if acc.budget > 0 {
                let candidatos: Vec<u64> = media_clips.iter()
                    .filter(|(video, ..)| *video)
                    .flat_map(|(_, _, _, start, frames, _)| {
                        [*start, start + frames.saturating_sub(1) / 2, start + frames.saturating_sub(1)]
                    })
                    .collect();
                if lv != 5 {
                    let frames = match at {
                        Some(f) => vec![f],
                        None => mc::representative_frames(&candidatos, mc::MAX_PIXEL_FRAMES),
                    };
                    if frames.is_empty() {
                        abs.push(json!("sin clips de video: ninguna imagen entregable; insumo: media de video registrada e insertada"));
                    }
                    for f in frames {
                        match self.entregar_frame(&mut acc, "frame_representativo", f,
                                                  &media_clips, &media_assets, &media_profile, mc::MEDIA_FRAME_W) {
                            Ok(true) => {}
                            Ok(false) => abs.push(json!(format!(
                                "frame {f} sin imagen entregada: PNG no cabe en el presupuesto de media ({} B restantes de {} B); sube media_bytes",
                                acc.remaining(), acc.budget))),
                            Err(m) => abs.push(json!(format!(
                                "frame {f} sin imagen: {m}; el puente no decodifica pixeles sin asset real en disco"))),
                        }
                    }
                }
                if lv >= 5 {
                    let frag_s = opts.frag_s.unwrap_or(4).clamp(1, mc::MAX_FRAGMENT_S);
                    let ini_f = at.unwrap_or_else(|| media_clips.iter()
                        .filter(|(video, ..)| *video).map(|(_, _, _, start, ..)| *start).min().unwrap_or(0));
                    let dur = ((frag_s as f64 * fps).round() as u64).max(1);
                    let fin_f = (ini_f + dur).min(dur_f.max(ini_f + 1));
                    let n = mc::MAX_FRAGMENT_FRAMES as u64;
                    let mut entregados = 0usize;
                    for k in 0..n {
                        let f = if fin_f <= ini_f + 1 { ini_f } else { ini_f + k * (fin_f - 1 - ini_f) / (n - 1) };
                        if f >= dur_f && dur_f > 0 { break; }
                        match self.entregar_frame(&mut acc, "fragmento_frame", f,
                                                  &media_clips, &media_assets, &media_profile, mc::MEDIA_FRAGMENT_W) {
                            Ok(true) => entregados += 1,
                            Ok(false) => abs.push(json!(format!(
                                "fragmento frame {f} omitido por presupuesto de media ({} B restantes)", acc.remaining()))),
                            Err(m) => abs.push(json!(format!("fragmento frame {f} sin imagen: {m}"))),
                        }
                    }
                    let wav_asset = media_assets.iter()
                        .find(|(_, path)| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav")) && path.exists());
                    match wav_asset {
                        Some((_, path)) => match excerpt_wav(path, frag_s) {
                            Ok((wav, seconds, fuente)) => {
                                if !acc.push_audio(ini_f, &wav, seconds, &fuente) {
                                    abs.push(json!(format!(
                                        "fragmento de audio ({seconds:.1} s, {} B WAV) no cabe en el presupuesto de media ({} B restantes): sube media_bytes o baja frag_s",
                                        wav.len(), acc.remaining())));
                                }
                            }
                            Err(m) => abs.push(json!(format!("fragmento sin audio entregable: {m}"))),
                        },
                        None => abs.push(json!("fragmento sin audio: ningun asset WAV real en disco en el puente; insumo: WAV registrado o MCP nativo project_perception lv5 (mezcla renderizada)")),
                    }
                    v["fragmento"] = json!({"desde_frame": ini_f, "hasta_frame": fin_f,
                        "frag_s": frag_s, "frames_entregados": entregados,
                        "nota": "secuencia de frames PNG + WAV en content blocks; no es un contenedor de video"});
                    if entregados == 0 {
                        abs.push(json!("fragmento sin frames entregables: sin clips de video con asset real en la ventana"));
                    }
                }
            }
            v["media"] = json!({
                "presupuesto_b": acc.budget, "usados_b": acc.used,
                "tokens_est": acc.tokens, "omitidos": acc.omitted,
                "items": acc.items,
                "nota": if acc.budget == 0 {
                    "media desactivada por media:false o media_bytes:0; solo mediciones"
                } else {
                    "content blocks image/audio base64 en _media (POST /mcp los extrae a content[]); tokens_est aprox pixeles/750 y 32/s audio, no facturacion"
                },
            });
            if !acc.blocks.is_empty() {
                v["_media"] = json!(acc.blocks);
            }
        }
        v["trunc"] = json!({"clips_total": clips_total,
            "nota": "listas con tope 64/32/16/8; total en n_cl/n_tr"});
        if !abs.is_empty() {
            v["abs"] = json!(abs);
        }
        (200, con_medicion(v, ref_b, json!({})))
    }

    /// GET /api/mcp/manifest
    fn mcp_manifest(&self) -> Value {
        json!({
            "v": AI_V, "ok": 1, "proto": "mcp-jsonrpc-min",
            "endpoint": "POST /mcp", "transport": "http solo 127.0.0.1",
            "methods": ["initialize", "ping", "tools/list", "tools/call"],
            "tools": mcp_tools(),
            "catalog": "GET /api/ai/catalog (codigos, args, abstenciones)",
            "contrato": {"v": douno_core::mcp_contract::CONTRACT_V, "digest": douno_core::mcp_contract::digest(),
                         "nota": "mismo catalogo/rangos/permisos que el MCP nativo stdio (project_catalog)"},
        })
    }

    /// POST /mcp — JSON-RPC 2.0 mínimo. Devuelve (HTTP, cuerpo);
    /// notificación (sin id) => 204 sin cuerpo.
    fn mcp(&mut self, body: &[u8]) -> (u16, Vec<u8>) {
        let rpc_err = |id: Value, code: i64, msg: &str| {
            (
                200,
                serde_json::to_vec(&json!({
                    "jsonrpc": "2.0", "id": id,
                    "error": {"code": code, "message": msg},
                }))
                .unwrap_or_default(),
            )
        };
        let req: Value = match serde_json::from_slice(body) {
            Ok(v) => v,
            Err(e) => return rpc_err(Value::Null, -32700, &format!("parse error: {e}")),
        };
        if req.get("jsonrpc").and_then(|v| v.as_str()) != Some("2.0") {
            return rpc_err(req.get("id").cloned().unwrap_or(Value::Null), -32600, "jsonrpc debe ser 2.0");
        }
        let id = req.get("id").cloned();
        let metodo = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
        if id.is_none() {
            if metodo.starts_with("notifications/") {
                return (204, vec![]);
            }
            return rpc_err(Value::Null, -32600, "sin id solo notifications/*; tools/call exige id");
        }
        let id = id.unwrap();
        let ok = |result: Value| {
            (
                200,
                serde_json::to_vec(&json!({"jsonrpc": "2.0", "id": id, "result": result}))
                    .unwrap_or_default(),
            )
        };
        match metodo {
            "initialize" => ok(json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "edit-puente", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "edit_catalog primero (codigos cortos + ecap[] + dim22), edit_state ?since para delta, edit_plan dry-run, edit_apply atomico (ed+param co/au/mo/vx/d3/ex+ecap-mut en 1 rev), edit_ecap familias research/ref/intent/perception/sem/plan/cap/mem/exec/eval/rev/budget.",
            })),
            "ping" => ok(json!({})),
            "tools/list" => ok(json!({"tools": mcp_tools()})),
            "tools/call" => {
                let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
                let nombre = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let (code, valor) = match nombre {
                    "edit_catalog" => (200, self.ai_catalog()),
                    "edit_state" => self.ai_state(
                        args.get("since").and_then(|s| s.as_u64()),
                        args.get("ab").and_then(|s| s.as_u64()),
                    ),
                    "edit_plan" | "edit_apply" => {
                        let plan = args.get("plan").cloned().unwrap_or(args.clone());
                        let req_b = serde_json::to_vec(&plan).map(|x| x.len()).unwrap_or(0);
                        self.ai_plan(&plan, Some(nombre == "edit_plan"), req_b, "mcp")
                    }
                    "edit_ecap" => {
                        let req = args.get("ecap").cloned().unwrap_or(args.clone());
                        let req_b = serde_json::to_vec(&req).map(|x| x.len()).unwrap_or(0);
                        self.ai_ecap(&req, req_b)
                    }
                    otro => {
                        return rpc_err(
                            id,
                            -32602,
                            &format!("tool desconocida: {otro} (edit_catalog|edit_state|edit_plan|edit_apply|edit_ecap)"),
                        )
                    }
                };
                let es_error = code >= 400 || valor["ok"] == json!(0);
                // Texto compacto + content blocks de media reales
                // (image/audio base64 de percepcion lv3/5/6): el
                // _media sale del texto para no duplicar payload.
                let mut valor = valor;
                let media = valor.as_object_mut().and_then(|o| o.remove("_media"));
                let mut content = vec![json!({"type": "text",
                    "text": serde_json::to_string(&valor).unwrap_or_default()})];
                if let Some(blocks) = media.and_then(|m| m.as_array().cloned()) {
                    content.extend(blocks);
                }
                ok(json!({"content": content, "isError": es_error}))
            }
            otro => rpc_err(id, -32601, &format!("metodo no soportado: {otro}")),
        }
    }
}

fn mcp_tools() -> Value {
    let plan_schema = json!({
        "type": "object",
        "properties": {
            "goal": {"type": "string"},
            "base_rev": {"type": "integer"},
            "ops": {"type": "array", "items": {"type": "object",
                "properties": {"c": {"type": "string"}, "a": {"type": "object"}},
                "required": ["c"]}},
            "allow_partial": {"type": "boolean"},
            "confirm": {"type": "boolean"},
        },
        "required": ["base_rev", "ops"],
    });
    json!([
        {"name": "edit_catalog", "description": "Catalogo semantico compacto: codigos, args, precondiciones, aplica/abstiene.",
         "inputSchema": {"type": "object", "properties": {}}},
        {"name": "edit_state", "description": "Estado compacto o delta desde since=rev (ab=seq abstenciones).",
         "inputSchema": {"type": "object", "properties": {
             "since": {"type": "integer"}, "ab": {"type": "integer"}}}},
        {"name": "edit_plan", "description": "Valida plan compuesto en seco (dry-run): no aplica, no cambia rev.",
         "inputSchema": plan_schema},
        {"name": "edit_apply", "description": "Aplica plan atomico en 1 revision (ed.*+param co/au/mo/vx/d3/ex+ecap-mut); abst/err bloquea salvo allow_partial; ed.rm exige confirm.",
         "inputSchema": plan_schema},
        {"name": "edit_ecap", "description": "ECAP {c,a,base_rev?}: research/ref/intent/perception/sem/plan/cap/mem/exec/eval/rev/budget (codigos en catalogo ecap[]).",
         "inputSchema": {"type": "object", "properties": {
             "c": {"type": "string"}, "a": {"type": "object"},
             "base_rev": {"type": "integer"}, "dry_run": {"type": "boolean"}},
             "required": ["c"]}},
    ])
}

/// sha256[:16] del estado compacto canonico: el objeto sin `sh`
/// ni campos de transporte (m/ab/snap/delta/from/why/latency_ms).
/// serde_json serializa claves ordenadas; el cliente Python
/// reproduce el canonico con json.dumps(sort_keys=True,
/// separators=(",",":"), ensure_ascii=False).
fn hash_estado(v: &Value) -> String {
    use sha2::{Digest, Sha256};
    let mut limpio = v.clone();
    if let Some(o) = limpio.as_object_mut() {
        for k in ["sh", "m", "ab", "snap", "delta", "from", "why", "latency_ms"] {
            o.remove(k);
        }
    }
    let bytes = serde_json::to_vec(&limpio).unwrap_or_default();
    format!("{:x}", Sha256::digest(&bytes))[..16].to_string()
}

/// Diff entre dos snapshots compactos: entradas
/// ["pf"|"as"|"ctx"|"meta"|"sel",valor]
/// ["tr+",tid,kind] ["tr-",tid] ["tr~",tid,kind]
/// ["c+",tid,clip] ["c-",tid,cid] ["c~",tid,clip]
/// ["pm+",clave,valor] ["pm~",clave,valor] ["pm-",clave]
/// ["trord",[tid]] ["cord",tid,[cid]] ["pmord",[clave]]
/// Completo y reversible: aplicar_delta_compacto(viejo, delta)
/// reconstruye `nuevo` exacto (verificado contra sh), incluido
/// orden de pistas/clips/params y ctx/meta/sel sin revision.
/// Aplicar dos veces el mismo delta es idempotente.
fn diff_compacto(viejo: &Value, nuevo: &Value) -> Value {
    let mut ch: Vec<Value> = vec![];
    for campo in ["pf", "as", "ctx", "sel"] {
        if viejo[campo] != nuevo[campo] {
            ch.push(json!([campo, nuevo[campo]]));
        }
    }
    // meta se deriva de pm[intent|proyecto|meta] al aplicar: solo
    // viaja explicita si difiere de lo derivado (no duplicar el
    // texto de la meta en cada delta que la toca).
    let meta_derivada = nuevo["pm"].as_array()
        .and_then(|pm| pm.iter().find(|kv| kv[0] == json!("intent|proyecto|meta")))
        .map(|kv| kv[1].clone())
        .unwrap_or(Value::Null);
    if nuevo["meta"] != meta_derivada {
        ch.push(json!(["meta", nuevo["meta"]]));
    }
    let pistas = |v: &Value| -> Vec<(u64, String, Vec<Value>)> {
        v["tr"]
            .as_array()
            .map(|ts| {
                ts.iter()
                    .filter_map(|t| {
                        Some((
                            t[0].as_u64()?,
                            t[1].as_str().unwrap_or("").to_string(),
                            t[2].as_array().cloned().unwrap_or_default(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let (viejas, nuevas) = (pistas(viejo), pistas(nuevo));
    for (tid, kind, clips) in &nuevas {
        match viejas.iter().find(|(id, _, _)| id == tid) {
            None => {
                ch.push(json!(["tr+", tid, kind]));
                for c in clips {
                    ch.push(json!(["c+", tid, c]));
                }
            }
            Some((_, kind_v, clips_v)) => {
                if kind_v != kind {
                    ch.push(json!(["tr~", tid, kind]));
                }
                for c in clips {
                    match clips_v.iter().find(|x| x[0] == c[0]) {
                        None => ch.push(json!(["c+", tid, c])),
                        Some(cv) if cv != c => ch.push(json!(["c~", tid, c])),
                        _ => {}
                    }
                }
                for cv in clips_v {
                    if !clips.iter().any(|c| c[0] == cv[0]) {
                        ch.push(json!(["c-", tid, cv[0]]));
                    }
                }
            }
        }
    }
    for (tid, _, _) in &viejas {
        if !nuevas.iter().any(|(id, _, _)| id == tid) {
            ch.push(json!(["tr-", tid]));
        }
    }
    let params = |v: &Value| -> Vec<(String, Value)> {
        v["pm"]
            .as_array()
            .map(|xs| {
                xs.iter()
                    .filter_map(|x| Some((x[0].as_str()?.to_string(), x[1].clone())))
                    .collect()
            })
            .unwrap_or_default()
    };
    let (pm_v, pm_n) = (params(viejo), params(nuevo));
    for (k, val) in &pm_n {
        match pm_v.iter().find(|(ok, _)| ok == k) {
            None => ch.push(json!(["pm+", k, val])),
            Some((_, ov)) if ov != val => ch.push(json!(["pm~", k, val])),
            _ => {}
        }
    }
    for (k, _) in &pm_v {
        if !pm_n.iter().any(|(nk, _)| nk == k) {
            ch.push(json!(["pm-", k]));
        }
    }
    // Orden: altas/bajas no dicen donde queda cada pista/clip/param
    // si ademas hubo reorden; se declara el orden final solo si la
    // secuencia de ids/claves difiere de la vieja.
    let orden_tr_v: Vec<u64> = viejas.iter().map(|(id, _, _)| *id).collect();
    let orden_tr_n: Vec<u64> = nuevas.iter().map(|(id, _, _)| *id).collect();
    if orden_tr_v != orden_tr_n {
        ch.push(json!(["trord", orden_tr_n]));
    }
    for (tid, _, clips) in &nuevas {
        if let Some((_, _, clips_v)) = viejas.iter().find(|(id, _, _)| id == tid) {
            let ov: Vec<Value> = clips_v.iter().map(|c| c[0].clone()).collect();
            let on: Vec<Value> = clips.iter().map(|c| c[0].clone()).collect();
            if ov != on {
                ch.push(json!(["cord", tid, on]));
            }
        }
    }
    // pm canonico = ordenado por clave (params es BTreeMap y
    // aplicar ordena): pmord solo viaja si el orden nuevo NO es
    // el canonico; mandar la lista entera de claves en cada
    // mutacion costaba mas que el propio cambio.
    let orden_pm_n: Vec<&String> = pm_n.iter().map(|(k, _)| k).collect();
    let mut orden_canonico = orden_pm_n.clone();
    orden_canonico.sort();
    if orden_pm_n != orden_canonico {
        ch.push(json!(["pmord", orden_pm_n]));
    }
    json!(ch)
}

/// Aplica un delta ?since=rev sobre el snapshot compacto base y
/// devuelve el estado reconstruido (con sh recalculado), o None
/// si el delta no encaja con la base (pista/clip/orden ajenos):
/// el cliente debe pedir snapshot, nunca adivinar. Idempotente:
/// aplicar el mismo delta dos veces da el mismo estado.
fn aplicar_delta_compacto(base: &Value, delta: &Value) -> Option<Value> {
    let mut v = base.clone();
    let obj = v.as_object_mut()?;
    for k in ["m", "ab", "snap", "delta", "from", "why", "latency_ms", "ch"] {
        obj.remove(k);
    }
    let ch = delta.get("ch")?.as_array()?;
    let meta_explicita = ch.iter().any(|e| e[0] == json!("meta"));
    for e in ch {
        let e = e.as_array()?;
        let tipo = e.first()?.as_str()?;
        match tipo {
            "pf" | "as" | "ctx" | "meta" | "sel" => {
                v[tipo] = e.get(1)?.clone();
            }
            "tr+" => {
                let (tid, kind) = (e.get(1)?.clone(), e.get(2)?.clone());
                let tr = v.get_mut("tr")?.as_array_mut()?;
                if !tr.iter().any(|t| t[0] == tid) {
                    tr.push(json!([tid, kind, []]));
                }
            }
            "tr-" => {
                let tid = e.get(1)?;
                v.get_mut("tr")?.as_array_mut()?.retain(|t| &t[0] != tid);
            }
            "tr~" => {
                let (tid, kind) = (e.get(1)?, e.get(2)?.clone());
                let tr = v.get_mut("tr")?.as_array_mut()?;
                let pista = tr.iter_mut().find(|t| &t[0] == tid)?;
                pista[1] = kind;
            }
            "c+" | "c~" => {
                let (tid, clip) = (e.get(1)?, e.get(2)?.clone());
                let tr = v.get_mut("tr")?.as_array_mut()?;
                let pista = tr.iter_mut().find(|t| &t[0] == tid)?;
                let clips = pista.get_mut(2)?.as_array_mut()?;
                match clips.iter_mut().find(|c| c[0] == clip[0]) {
                    Some(c) => *c = clip,
                    None => clips.push(clip),
                }
            }
            "c-" => {
                let (tid, cid) = (e.get(1)?, e.get(2)?);
                let tr = v.get_mut("tr")?.as_array_mut()?;
                let pista = tr.iter_mut().find(|t| &t[0] == tid)?;
                pista.get_mut(2)?.as_array_mut()?.retain(|c| &c[0] != cid);
            }
            "pm+" | "pm~" => {
                let (clave, valor) = (e.get(1)?.clone(), e.get(2)?.clone());
                if v.get("pm").is_none() {
                    v["pm"] = json!([]);
                }
                let pm = v.get_mut("pm")?.as_array_mut()?;
                match pm.iter_mut().find(|kv| kv[0] == clave) {
                    Some(kv) => kv[1] = valor,
                    None => pm.push(json!([clave, valor])),
                }
            }
            "pm-" => {
                let clave = e.get(1)?;
                if let Some(pm) = v.get_mut("pm").and_then(|x| x.as_array_mut()) {
                    pm.retain(|kv| &kv[0] != clave);
                }
                // estado_compacto omite pm vacio: la reconstruccion
                // tambien, o el sh no casaria.
                if v["pm"].as_array().is_some_and(|pm| pm.is_empty()) {
                    v.as_object_mut()?.remove("pm");
                }
            }
            "trord" => {
                let orden = e.get(1)?.as_array()?;
                let tr = v.get_mut("tr")?.as_array_mut()?;
                if tr.len() != orden.len()
                    || !orden.iter().all(|id| tr.iter().any(|t| &t[0] == id))
                {
                    return None;
                }
                tr.sort_by_key(|t| orden.iter().position(|id| id == &t[0]).unwrap_or(usize::MAX));
            }
            "cord" => {
                let (tid, orden) = (e.get(1)?, e.get(2)?.as_array()?);
                let tr = v.get_mut("tr")?.as_array_mut()?;
                let pista = tr.iter_mut().find(|t| &t[0] == tid)?;
                let clips = pista.get_mut(2)?.as_array_mut()?;
                if clips.len() != orden.len()
                    || !orden.iter().all(|id| clips.iter().any(|c| &c[0] == id))
                {
                    return None;
                }
                clips.sort_by_key(|c| orden.iter().position(|id| id == &c[0]).unwrap_or(usize::MAX));
            }
            "pmord" => {
                let orden = e.get(1)?.as_array()?;
                if let Some(pm) = v.get_mut("pm").and_then(|x| x.as_array_mut()) {
                    if pm.len() != orden.len()
                        || !orden.iter().all(|k| pm.iter().any(|kv| &kv[0] == k))
                    {
                        return None;
                    }
                    pm.sort_by_key(|kv| {
                        orden.iter().position(|k| k == &kv[0]).unwrap_or(usize::MAX)
                    });
                } else if !orden.is_empty() {
                    return None;
                }
            }
            _ => return None,
        }
    }
    // Orden canonico de pm (pmord explicito, si vino, ya mando
    // durante el bucle; sin pmord el orden es por clave).
    if !ch.iter().any(|e| e[0] == json!("pmord")) {
        if let Some(pm) = v.get_mut("pm").and_then(|x| x.as_array_mut()) {
            pm.sort_by(|a, b| a[0].as_str().cmp(&b[0].as_str()));
        }
    }
    if !meta_explicita {
        v["meta"] = v["pm"].as_array()
            .and_then(|pm| pm.iter().find(|kv| kv[0] == json!("intent|proyecto|meta")))
            .map(|kv| kv[1].clone())
            .unwrap_or(Value::Null);
    }
    for campo in ["r", "h", "u", "rd", "abn"] {
        if let Some(x) = delta.get(campo) {
            v[campo] = x.clone();
        }
    }
    v["sh"] = json!(hash_estado(&v));
    Some(v)
}



// ------------------------------------------------- cache evidencias
//
// Evidencia = payload de perception.get / ref.get (lo que un
// agente re-pide entre sesiones para reorientarse). Direccionada
// por contenido: sha256 del payload canonico (sin r/m/c/latency;
// r_ev declara la revision en que se midio). Persistente en
// <sesion>/evidencias/{indice.json,<sha>.json}: sobrevive al
// reinicio del puente y viaja con el proyecto al abrirlo.
//
// Protocolo (tokens): la respuesta trae ev=[sha,bytes,cache,r_ev]
// con cache 0=miss (calculada y guardada), 1=servida de cache sin
// recalcular, 2=omitida porque el cliente declaro have:[sha16]
// (ya la tiene en su contexto: no se reenvia), 3=reparada (el
// payload guardado no verificaba su sha; se recalculo y se dice).
// a.ev_sha=sha|sha16 recupera el payload verificado por hash;
// corrupto/ausente = abstencion nombrada, nunca payload dudoso.
//
// Clave de indice: sha256(codigo+args sin have/ev_sha+head del
// journal+stat de assets [id,bytes,mtime]): si el proyecto o el
// material en disco cambian, la clave cambia y se recalcula. La
// verificacion sha256 protege la integridad del payload guardado;
// la frescura la da la clave (head+stat), declarada en la doc.
const MAX_EVIDENCIAS: usize = 128;

#[derive(Default)]
struct IndiceEvidencias {
    /// [clave_indice, sha_payload, bytes, r_ev] en orden de uso.
    entradas: Vec<(String, String, u64, u64)>,
    hits: u64,
    hits_cliente: u64,
    misses: u64,
    bytes_omitidos: u64,
    corruptas: u64,
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

/// Prefijo sha valido declarado por el cliente (12..=64 hex).
fn prefijo_sha_valido(t: &str) -> Option<String> {
    let t = t.trim().to_ascii_lowercase();
    if (12..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(t)
    } else {
        None
    }
}

impl Puente {
    fn dir_evidencias(&self) -> PathBuf {
        self.session_dir.join("evidencias")
    }

    /// Carga el indice de evidencias del proyecto/sesion actual.
    /// Ausente = cache vacia; corrupto = se declara y arranca
    /// vacia sin borrar payloads (direccionados por contenido).
    fn cargar_cache_evidencias(&mut self) {
        self.ev_cache = IndiceEvidencias::default();
        let ruta = self.dir_evidencias().join("indice.json");
        let bytes = match std::fs::read(&ruta) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                self.persistencia_error =
                    Some(format!("no se pudo leer {}: {e}", ruta.display()));
                return;
            }
        };
        let v: Value = match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(e) => {
                self.persistencia_error = Some(format!(
                    "{} corrupto ({e}); cache de evidencias arranca vacia, archivo intacto",
                    ruta.display()
                ));
                return;
            }
        };
        let num = |k: &str| v.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
        self.ev_cache.hits = num("hits");
        self.ev_cache.hits_cliente = num("hits_cliente");
        self.ev_cache.misses = num("misses");
        self.ev_cache.bytes_omitidos = num("bytes_omitidos");
        self.ev_cache.corruptas = num("corruptas");
        self.ev_cache.entradas = v
            .get("entradas")
            .and_then(|x| x.as_array())
            .map(|xs| {
                xs.iter()
                    .filter_map(|e| {
                        let e = e.as_array()?;
                        Some((
                            e.first()?.as_str()?.to_string(),
                            prefijo_sha_valido(e.get(1)?.as_str()?)
                                .filter(|sha| sha.len() == 64)?,
                            e.get(2)?.as_u64()?,
                            e.get(3)?.as_u64()?,
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
    }

    fn guardar_cache_evidencias(&mut self) {
        let dir = self.dir_evidencias();
        let v = json!({
            "v": 1,
            "entradas": self.ev_cache.entradas.iter()
                .map(|(k, sha, b, r)| json!([k, sha, b, r])).collect::<Vec<_>>(),
            "hits": self.ev_cache.hits,
            "hits_cliente": self.ev_cache.hits_cliente,
            "misses": self.ev_cache.misses,
            "bytes_omitidos": self.ev_cache.bytes_omitidos,
            "corruptas": self.ev_cache.corruptas,
        });
        let ruta = dir.join("indice.json");
        let tmp = dir.join("indice.json.tmp");
        let resultado = std::fs::create_dir_all(&dir)
            .map_err(|e| e.to_string())
            .and_then(|()| serde_json::to_vec(&v).map_err(|e| e.to_string()))
            .and_then(|bytes| {
                std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
                std::fs::rename(&tmp, &ruta).map_err(|e| e.to_string())
            });
        if let Err(e) = resultado {
            self.persistencia_error =
                Some(format!("no se pudo persistir {}: {e}", ruta.display()));
        }
    }

    /// have declarado por el cliente: a.have=[sha16..] (o string).
    fn evidencia_have(a: &Value) -> Vec<String> {
        match a.get("have") {
            Some(Value::Array(xs)) => xs
                .iter()
                .filter_map(|x| x.as_str().and_then(prefijo_sha_valido))
                .collect(),
            Some(Value::String(t)) => t
                .split(',')
                .filter_map(prefijo_sha_valido)
                .collect(),
            _ => vec![],
        }
    }

    fn clave_evidencia(&self, c: &str, a: &Value) -> String {
        let mut args = a.clone();
        if let Some(o) = args.as_object_mut() {
            o.remove("have");
            o.remove("ev_sha");
        }
        let assets: Vec<Value> = self
            .session
            .project()
            .assets
            .iter()
            .map(|asset| {
                let (bytes, mtime) = match std::fs::metadata(&asset.path) {
                    Ok(m) => (
                        m.len(),
                        m.modified()
                            .ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_nanos().to_string())
                            .unwrap_or_default(),
                    ),
                    Err(_) => (0, String::new()),
                };
                json!([asset.id, bytes, mtime])
            })
            .collect();
        // La musica tambien determina la medicion (dominios la
        // incluia en su clave): su stat entra en la clave unica.
        let musica = {
            let ruta = &self.session.project().music;
            match std::fs::metadata(ruta) {
                Ok(m) => format!("{}:{}:{:?}", ruta.display(), m.len(),
                    m.modified().ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_nanos())),
                Err(_) => format!("{}:0", ruta.display()),
            }
        };
        let args_s = serde_json::to_string(&args).unwrap_or_default();
        let head = self.session.status().head;
        let assets_s = serde_json::to_string(&assets).unwrap_or_default();
        let contrato = format!("{}:{}",
            douno_core::mcp_contract::CONTRACT_V,
            douno_core::mcp_contract::digest());
        douno_core::evidencia_cache::clave(
            &[c, &args_s, &head, &assets_s, &musica, &contrato])
    }

    /// Lee y verifica un payload guardado: None si ausente o si su
    /// sha256 no casa con el nombre (corrupto, nunca se sirve).
    fn evidencia_leer(&self, sha: &str) -> Option<Value> {
        // Almacenamiento unico: douno_core::evidencia_cache (la
        // misma que usa el nativo); el payload se guarda bajo su
        // propio sha, asi ev_sha recupera verificado por huella.
        let cache = douno_core::evidencia_cache::CacheEvidencias::nueva(
            self.dir_evidencias());
        match cache.obtener(sha) {
            douno_core::evidencia_cache::ResultadoCache::Hit(v) => Some(v),
            _ => None,
        }
    }

    fn evidencia_omitida(&self, sha: &str, bytes: u64, r_ev: u64) -> Value {
        json!({"v": AI_V, "ok": 1, "r": self.session.status().revision,
               "omitido": 1, "ev": [sha, bytes, 2, r_ev],
               "nota": "evidencia ya en tu contexto (have): payload no reenviado; ev_sha lo recupera verificado"})
    }

    /// Busca en cache antes de calcular. Some = respuesta lista
    /// (ev_sha recuperada/abstenida, hit servido, u omitida por
    /// have); None = calcular y pasar por evidencia_guardar.
    fn evidencia_buscar(&mut self, c: &str, a: &Value) -> Option<(u16, Value)> {
        let rev = self.session.status().revision;
        // Recuperacion explicita por sha (entre sesiones).
        if let Some(pedido) = a.get("ev_sha").and_then(|x| x.as_str()) {
            let Some(prefijo) = prefijo_sha_valido(pedido) else {
                return Some((400, json!({"v": AI_V, "ok": 0, "r": rev,
                    "e": "ev_sha debe ser sha256 hex (12..64 caracteres)"})));
            };
            let mut candidatos: Vec<String> = self
                .ev_cache
                .entradas
                .iter()
                .map(|(_, sha, _, _)| sha.clone())
                .filter(|sha| sha.starts_with(&prefijo))
                .collect();
            candidatos.sort();
            candidatos.dedup();
            if candidatos.is_empty() && prefijo.len() == 64 {
                candidatos.push(prefijo.clone());
            }
            return Some(match candidatos.as_slice() {
                [sha] => match self.evidencia_leer(sha) {
                    Some(mut payload) => {
                        self.ev_cache.hits += 1;
                        self.guardar_cache_evidencias();
                        let bytes = serde_json::to_vec(&payload)
                            .map(|b| b.len() as u64).unwrap_or(0);
                        payload["r"] = json!(rev);
                        payload["cache"] = json!("hit");
                        payload["ev"] = json!([sha, bytes, 1, rev]);
                        (200, payload)
                    }
                    None => {
                        self.ev_cache.corruptas += 1;
                        self.guardar_cache_evidencias();
                        (404, json!({"v": AI_V, "ok": 0, "r": rev, "abst": 1,
                            "e": format!("evidencia {prefijo} ausente o corrupta en cache (sha256 no verifica): vuelve a pedirla sin ev_sha y se recalcula")}))
                    }
                },
                [] => (404, json!({"v": AI_V, "ok": 0, "r": rev, "abst": 1,
                    "e": format!("sin evidencia cacheada con sha {prefijo}: pidela sin ev_sha y quedara guardada")})),
                _ => (409, json!({"v": AI_V, "ok": 0, "r": rev,
                    "e": format!("ev_sha {prefijo} ambiguo en cache: manda mas caracteres del sha")})),
            });
        }
        let clave = self.clave_evidencia(c, a);
        let pos = self.ev_cache.entradas.iter().position(|(k, _, _, _)| *k == clave)?;
        let (_, sha, bytes, r_ev) = self.ev_cache.entradas[pos].clone();
        // Uso reciente al final (desalojo por antiguedad de uso).
        let entrada = self.ev_cache.entradas.remove(pos);
        self.ev_cache.entradas.push(entrada);
        if Self::evidencia_have(a).iter().any(|h| sha.starts_with(h.as_str())) {
            self.ev_cache.hits_cliente += 1;
            self.ev_cache.bytes_omitidos += bytes;
            self.guardar_cache_evidencias();
            return Some((200, self.evidencia_omitida(&sha, bytes, r_ev)));
        }
        match self.evidencia_leer(&sha) {
            Some(mut payload) => {
                self.ev_cache.hits += 1;
                self.guardar_cache_evidencias();
                payload["r"] = json!(rev);
                payload["cache"] = json!("hit");
                payload["ev"] = json!([sha, bytes, 1, r_ev]);
                Some((200, payload))
            }
            None => {
                // Payload guardado corrupto/ausente: se retira la
                // entrada y se recalcula (evidencia_guardar marca
                // cache=3 reparada); nunca se sirve lo dudoso.
                self.ev_cache.corruptas += 1;
                self.ev_cache.entradas.retain(|(k, _, _, _)| *k != clave);
                self.guardar_cache_evidencias();
                None
            }
        }
    }

    /// Guarda el payload recien calculado (solo 200) y lo devuelve
    /// con ev; si el cliente ya lo tenia (have casa con el sha
    /// calculado), se omite el reenvio igualmente.
    fn evidencia_guardar(
        &mut self,
        c: &str,
        a: &Value,
        code: u16,
        payload: Value,
    ) -> (u16, Value) {
        if code != 200 {
            return (code, payload);
        }
        let rev = self.session.status().revision;
        let mut canon = payload;
        if let Some(o) = canon.as_object_mut() {
            for k in ["m", "latency_ms", "c", "r", "ev", "omitido", "cache"] {
                o.remove(k);
            }
        }
        let bytes = serde_json::to_vec(&canon).unwrap_or_default();
        let sha = sha256_hex(&bytes);
        let clave = self.clave_evidencia(c, a);
        let cache = douno_core::evidencia_cache::CacheEvidencias::nueva(
            self.dir_evidencias());
        let reparada = matches!(cache.obtener(&sha),
            douno_core::evidencia_cache::ResultadoCache::Corrupta(_));
        // Unica cache de almacenamiento (core, compartida con el
        // nativo): payload bajo su propio sha, verificacion y poda
        // por presupuesto alli; aqui solo indice clave->sha y stats.
        let guardada = match cache.guardar(&sha, &canon) {
            Ok(_) => true,
            Err(e) => {
                self.persistencia_error = Some(format!(
                    "evidencia {sha} no guardada en cache: {e}"));
                false
            }
        };
        if guardada {
            self.ev_cache.entradas.retain(|(k, _, _, _)| *k != clave);
            self.ev_cache
                .entradas
                .push((clave, sha.clone(), bytes.len() as u64, rev));
            while self.ev_cache.entradas.len() > MAX_EVIDENCIAS {
                let (_, sha_vieja, _, _) = self.ev_cache.entradas.remove(0);
                if !self.ev_cache.entradas.iter().any(|(_, s, _, _)| *s == sha_vieja) {
                    cache.borrar(&sha_vieja);
                }
            }
        }
        self.ev_cache.misses += 1;
        if guardada && Self::evidencia_have(a).iter()
            .any(|h| sha.starts_with(h.as_str())) {
            self.ev_cache.hits_cliente += 1;
            self.ev_cache.bytes_omitidos += bytes.len() as u64;
            self.guardar_cache_evidencias();
            return (200, self.evidencia_omitida(&sha, bytes.len() as u64, rev));
        }
        self.guardar_cache_evidencias();
        let mut v = canon;
        v["r"] = json!(rev);
        v["cache"] = json!(if !guardada {
            "no guardada (ver persistencia_error)".to_string()
        } else if reparada {
            "corrupta: reparada (re-medida)".to_string()
        } else {
            "miss".to_string()
        });
        v["ev"] = json!([sha, bytes.len(), if reparada { 3 } else { 0 }, rev]);
        (200, v)
    }
}

// ------------------------------------------------------------ ECAP

// Mutaciones/lecturas ECAP, Q dim22 y protegidos: douno_core::ecap
// (compartido con el MCP nativo; mismo plan -> mismos params/rev).
// Formas ricas b2 (research estructurado, ref.profile/firma,
// sem entidad) solo en el puente, que tiene el proyecto/assets;
// el resto delega en douno_core::ecap::mutation_cmds, la misma
// semantica del MCP nativo project_ecap (legado n/v incluido).
fn ecap_mutation_cmds(
    c: &str,
    a: &Value,
    sim: &Project,
) -> Result<Vec<Command>, (bool, String)> {
    let err = |m: String| Err((false, m));
    let falta = |k: &str| err(format!("falta arg {k} para {c} (ver catalogo ecap)"));
    let n = || arg_str(a, &["n", "name"]).map(|x| x.to_string());
    let v = || arg(a, &["v", "value"]).cloned();
    let tgt = |def: &str| {
        arg(a, &["tgt", "target"])
            .map(param_target)
            .unwrap_or_else(|| def.to_string())
    };
    let uno = |domain: &str, target: &str, name: &str, value: &Value| {
        set_param_cmd(domain, target, name, value)
            .map(|cmd| vec![cmd])
            .map_err(|e| (false, e))
    };
    match c {
        "research.note" => {
            // Estructurado (titulo/fuente/id/conf/decision): registro
            // del agente con procedencia; legado n/v se conserva.
            if ["titulo", "title", "fuente", "source", "id", "conf", "decision"]
                .iter().any(|k| a.get(k).is_some())
            {
                let rec = research_record_desde(a, sim).map_err(|e| (false, e))?;
                let texto = serde_json::to_string(&rec).map_err(|e| (false, e.to_string()))?;
                if texto.chars().count() > 3900 {
                    return err("research registro excede 3900 chars: acota texto/evidencia".into());
                }
                Ok(vec![
                    set_param_cmd("research", &format!("nota:{}", rec.id), "rec", &json!(texto))
                        .map_err(|e| (false, e))?,
                    set_param_cmd("memoria", "operativa", &format!("research:{}", rec.id),
                        &json!(rec.resumen())).map_err(|e| (false, e))?,
                ])
            } else {
                match (n(), v()) {
                    (Some(n), Some(v)) => uno("research", &tgt("proyecto"), &n, &v),
                    _ => falta("titulo/texto/fuente o legado n/v"),
                }
            }
        }
        "research.query" | "research.get" => Err((false, format!("{c} es lectura: POST /api/ai/ecap {{c,a}} o MCP edit_ecap"))),
        "ref.profile" => {
            let sig = medir_referencia(sim, a)?;
            cmds_firma(&sig, sim).map_err(|e| (false, e))
        }
        "ref.set" => {
            // Decision por rasgo de una firma AV existente.
            if arg_str(a, &["id"]).is_some()
                && (arg_str(a, &["rasgo", "clave"]).is_some()
                    || arg_str(a, &["decision", "dec"]).is_some())
            {
                let id = arg_str(a, &["id"]).unwrap();
                let mut firmas = leer_firmas(sim);
                let Some(sig) = firmas.iter_mut().find(|f| f.id == id) else {
                    return Err((true, format!(
                        "ref.set: sin firma AV {id} en el proyecto (ref.profile desde asset registrado primero)")));
                };
                let decision = match arg_str(a, &["decision", "dec"])
                    .and_then(douno_core::av_signature::Decision::desde)
                {
                    Some(d) => d,
                    None => return err("ref.set firma necesita decision adaptar|descartar|observar".into()),
                };
                let rasgo = arg_str(a, &["rasgo", "clave"]).unwrap_or("*");
                let mut tocados = 0usize;
                for r in sig.rasgos.iter_mut() {
                    if rasgo == "*" || r.clave == rasgo {
                        r.decision = decision;
                        if let Some(c) = arg(a, &["conf", "confianza"]).and_then(|x| x.as_f64()) {
                            if !(0.0..=1.0).contains(&c) {
                                return err("conf fuera de 0..1".into());
                            }
                            r.conf = c;
                        }
                        tocados += 1;
                    }
                }
                if tocados == 0 {
                    return err(format!("ref.set: firma {id} sin rasgo {rasgo} (rasgos: {})",
                        sig.rasgos.iter().map(|r| r.clave.as_str()).collect::<Vec<_>>().join(",")));
                }
                let sig = sig.clone();
                cmds_firma(&sig, sim).map_err(|e| (false, e))
            } else {
                match (n(), v()) {
                    (Some(n), Some(v)) => uno("ref", "proyecto", &n, &v),
                    _ => falta("id/rasgo/decision o legado n/v"),
                }
            }
        }
        "sem.set" => {
            // Estructurado (kind/id/nombre): persona/evento/relacion
            // con procedencia/confianza/decision/evidencia; legado
            // tgt/n/v se conserva tal cual.
            if ["kind", "tipo", "id", "nombre"].iter().any(|k| a.get(k).is_some()) {
                let rec = sem_record_desde(a, sim).map_err(|e| (false, e))?;
                let texto = serde_json::to_string(&rec).map_err(|e| (false, e.to_string()))?;
                if texto.chars().count() > 3900 {
                    return err("sem registro excede 3900 chars: acota nota/evidencia".into());
                }
                Ok(vec![
                    set_param_cmd("sem", &format!("ent:{}", rec.id), "rec", &json!(texto))
                        .map_err(|e| (false, e))?,
                    set_param_cmd("memoria", "creativa", &format!("sem:{}", rec.id),
                        &json!(rec.resumen())).map_err(|e| (false, e))?,
                ])
            } else {
                match (n(), v()) {
                    (Some(n), Some(v)) => uno("sem", &tgt("proyecto"), &n, &v),
                    _ => falta("kind/nombre o legado tgt/n/v"),
                }
            }
        }
        otro => ecap_mutation_cmds_core(otro, a, &sim.params),
    }
}

/// Límites y alternativas por capacidad (cap.require).

/// Contrato MCP compartido con el nativo stdio: mismo catálogo,
/// rangos, permisos y digest (`douno_core::mcp_contract`). Filas
/// compactas [code,dept,permiso,rv,puente,nativo,frontera].
fn contrato_compartido() -> Value {
    use douno_core::mcp_contract as mc;
    json!({
        "v": mc::CONTRACT_V, "digest": mc::digest(),
        "limites": {"max_ops": mc::MAX_OPS, "max_frame": mc::MAX_FRAME,
                    "max_text_chars": mc::MAX_TEXT_CHARS, "max_nums": mc::MAX_NUMS,
                    "perception_lv": mc::MAX_PERCEPTION_LV, "media_bytes_max": mc::MAX_MEDIA_BYTES, "fragment_frames": mc::MAX_FRAGMENT_FRAMES, "fragment_s_max": mc::MAX_FRAGMENT_S, "source_sha256": mc::SOURCE_SHA256_PATTERN},
        "op_cols": ["code", "dept", "permiso", "reversible", "puente", "nativo", "frontera"],
        "ops": mc::OPS.iter().map(|o| json!([o.code, o.dept, o.perm.as_str(), o.reversible, o.puente, o.nativo, o.why])).collect::<Vec<_>>(),
        "param_cols": ["domain", "name", "min", "max", "unit"],
        "params": mc::PARAM_SPECS.iter().map(|(d, n, lo, hi, u)| json!([d, n, lo, hi, u])).collect::<Vec<_>>(),
        "color_programs": mc::COLOR_PROGRAMS.iter().map(|(d, r)| json!([d, r])).collect::<Vec<_>>(),
        "reglas": mc::JOURNAL_RULES.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "percepcion": mc::PERCEPTION_LEVELS.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "voces": douno_core::voz_catalogo::catalogo_json(),
    })
}


/// Opciones de media embebida de percepción (mismo contrato que
/// el MCP nativo: media/media_bytes/frag_s).
#[derive(Clone, Copy)]
struct MediaOpts {
    enabled: bool,
    bytes: Option<u64>,
    frag_s: Option<u64>,
}
impl Default for MediaOpts {
    fn default() -> Self {
        Self { enabled: true, bytes: None, frag_s: None }
    }
}

/// Acumulador de content blocks con presupuesto duro: lo que no
/// cabe se omite contado y nombrado, nunca truncado.
struct MediaAcc {
    budget: usize,
    used: usize,
    tokens: u64,
    blocks: Vec<Value>,
    items: Vec<Value>,
    omitted: usize,
}
impl MediaAcc {
    fn new(opts: MediaOpts) -> Self {
        use douno_core::mcp_contract as mc;
        Self { budget: mc::media_budget(opts.enabled, opts.bytes), used: 0, tokens: 0,
               blocks: vec![], items: vec![], omitted: 0 }
    }
    fn remaining(&self) -> usize { self.budget.saturating_sub(self.used) }
    fn push_image(&mut self, kind: &str, frame: u64, png: &[u8], w: u32, h: u32, fuente: &str) -> bool {
        use douno_core::mcp_contract as mc;
        use sha2::{Digest, Sha256};
        if png.len() > self.remaining() { self.omitted += 1; return false; }
        let tk = mc::image_tokens_est(w, h);
        self.used += png.len(); self.tokens += tk;
        self.blocks.push(json!({"type": "image", "data": mc::base64_encode(png), "mimeType": "image/png"}));
        self.items.push(json!({"kind": kind, "frame": frame, "mime": "image/png", "w": w, "h": h,
            "bytes": png.len(), "tokens_est": tk,
            "sha256": format!("{:x}", Sha256::digest(png)), "fuente": fuente}));
        true
    }
    fn push_audio(&mut self, frame: u64, wav: &[u8], seconds: f64, fuente: &str) -> bool {
        use douno_core::mcp_contract as mc;
        use sha2::{Digest, Sha256};
        if wav.len() > self.remaining() { self.omitted += 1; return false; }
        let tk = mc::audio_tokens_est(seconds);
        self.used += wav.len(); self.tokens += tk;
        self.blocks.push(json!({"type": "audio", "data": mc::base64_encode(wav), "mimeType": "audio/wav"}));
        self.items.push(json!({"kind": "fragmento_audio", "frame": frame, "mime": "audio/wav",
            "s": (seconds * 1000.0).round() / 1000.0, "bytes": wav.len(), "tokens_est": tk,
            "sha256": format!("{:x}", Sha256::digest(wav)), "fuente": fuente}));
        true
    }
}

/// PPM P6 real -> (w,h,rgb). Una sola lectura para medir y para
/// entregar la imagen PNG del asset.
fn leer_ppm(path: &Path) -> Result<(usize, usize, Vec<u8>), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() > 64 * 1024 * 1024 {
        return Err("PPM excede 64 MiB".into());
    }
    let mut idx = 0usize;
    let mut tokens: Vec<String> = vec![];
    while tokens.len() < 4 {
        while idx < bytes.len() && bytes[idx].is_ascii_whitespace() { idx += 1; }
        if idx < bytes.len() && bytes[idx] == b'#' {
            while idx < bytes.len() && bytes[idx] != b'\n' { idx += 1; }
            continue;
        }
        let ini = idx;
        while idx < bytes.len() && !bytes[idx].is_ascii_whitespace() { idx += 1; }
        if ini == idx { return Err("cabecera PPM incompleta".into()); }
        tokens.push(String::from_utf8_lossy(&bytes[ini..idx]).into_owned());
    }
    idx += 1;
    if tokens[0] != "P6" || tokens[3] != "255" {
        return Err(format!("no es PPM P6 maxval 255 ({})", tokens.join(" ")));
    }
    let w: usize = tokens[1].parse().map_err(|_| "ancho PPM invalido")?;
    let h: usize = tokens[2].parse().map_err(|_| "alto PPM invalido")?;
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return Err("geometria PPM fuera de presupuesto".into());
    }
    let rgb = bytes.get(idx..idx + w * h * 3).ok_or("PPM truncado")?;
    Ok((w, h, rgb.to_vec()))
}

/// PNG desde RGB cabiendo en presupuesto (reduce geometría
/// declarada si el PNG no cabe; nunca trunca).
fn push_rgb_image(acc: &mut MediaAcc, kind: &str, frame: u64, w: usize, h: usize, rgb: &[u8], fuente: &str) -> bool {
    use douno_core::mcp_contract as mc;
    for target in [usize::MAX, 320, 240, 160] {
        let (dw, dh, drgb) = if target == usize::MAX {
            (w, h, rgb.to_vec())
        } else {
            mc::downscale_rgb(w, h, rgb, target)
        };
        if let Ok(png) = douno_media_io::png::codificar(dw as u32, dh as u32, &drgb, 3) {
            if png.len() <= acc.remaining() {
                return acc.push_image(kind, frame, &png, dw as u32, dh as u32, fuente);
            }
        }
        if dw <= 160 { break; }
    }
    acc.omitted += 1;
    false
}

/// Extracto WAV real de un asset para el fragmento lv5: PCM16
/// 48 kHz mono/estéreo se entrega mono 16 kHz (downmix +
/// decimación declarados, mismo contrato que el nativo); otro
/// formato se recorta tal cual a `frag_s` con su fmt original.
fn excerpt_wav(path: &Path, frag_s: u64) -> Result<(Vec<u8>, f64, String), String> {
    use douno_core::mcp_contract as mc;
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() > 256 * 1024 * 1024 || bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("no es WAV RIFF dentro de presupuesto".into());
    }
    let u16le = |b: &[u8]| u16::from_le_bytes(b[..2].try_into().unwrap());
    let u32le = |b: &[u8]| u32::from_le_bytes(b[..4].try_into().unwrap());
    let (mut fmt, mut data) = (None, None);
    let mut i = 12usize;
    while i + 8 <= bytes.len() {
        let (id, len) = (&bytes[i..i + 4], u32le(&bytes[i + 4..]) as usize);
        let cuerpo = bytes.get(i + 8..i + 8 + len).ok_or("chunk WAV truncado")?;
        match id { b"fmt " => fmt = Some(cuerpo), b"data" => data = Some(cuerpo), _ => {} }
        i += 8 + len + (len % 2);
    }
    let fmt = fmt.ok_or("WAV sin fmt")?;
    let data = data.ok_or("WAV sin data")?;
    if fmt.len() < 16 { return Err("fmt WAV corto".into()); }
    let (formato, canales, rate, bits) = (u16le(&fmt[0..]), u16le(&fmt[2..]), u32le(&fmt[4..]), u16le(&fmt[14..]));
    if formato == 1 && bits == 16 && rate == 48_000 && (canales == 1 || canales == 2) {
        let frames = ((frag_s * 48_000) as usize).min(data.len() / (2 * canales as usize));
        if frames == 0 { return Err("WAV sin muestras".into()); }
        let mut raw = Vec::with_capacity(frames * 8);
        for f in 0..frames {
            let l = i16::from_le_bytes(data[f * 2 * canales as usize..][..2].try_into().unwrap());
            let r = if canales == 2 {
                i16::from_le_bytes(data[f * 4 + 2..][..2].try_into().unwrap())
            } else { l };
            raw.extend_from_slice(&(f32::from(l) / 32768.0).to_le_bytes());
            raw.extend_from_slice(&(f32::from(r) / 32768.0).to_le_bytes());
        }
        let (wav, s) = mc::wav_fragment_mono16k(&raw);
        return Ok((wav, s, "asset WAV real, mono 16kHz PCM16 (downmix+decimacion 3:1 declarados)".into()));
    }
    let byte_rate = u32le(&fmt[8..]) as usize;
    if byte_rate == 0 { return Err("WAV sin byte_rate".into()); }
    let take = ((frag_s as usize) * byte_rate).min(data.len());
    let bloque = u16le(&fmt[12..]).max(1) as usize;
    let take = take - (take % bloque);
    if take == 0 { return Err("WAV sin muestras".into()); }
    let mut wav = Vec::with_capacity(44 + take);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&((36 + take) as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&fmt[..16]);
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(take as u32).to_le_bytes());
    wav.extend_from_slice(&data[..take]);
    Ok((wav, take as f64 / byte_rate as f64,
        format!("asset WAV real recortado tal cual ({formato}/{bits} bits {rate} Hz {canales} canales)")))
}

/// Píxeles reales de un asset PPM (P6, maxval 255): media RGB,
/// histograma de luma 8 bins y scopes compactos min/media/max por
/// canal. Es el archivo del asset tal cual, sin decodificar video.
fn medir_ppm(path: &Path) -> Result<Value, String> {
    let (w, h, rgb) = leer_ppm(path)?;
    let n = (w * h) as f64;
    let (mut sum, mut min, mut max, mut hist) = ([0f64; 3], [255u8; 3], [0u8; 3], [0u64; 8]);
    let mut buckets = [[0f64; 4]; 64]; // cuenta + suma rgb por bucket 4x4x4
    for px in rgb.chunks_exact(3) {
        let b = ((px[0] >> 6) as usize) * 16 + ((px[1] >> 6) as usize) * 4 + (px[2] >> 6) as usize;
        buckets[b][0] += 1.0;
        for c in 0..3 { buckets[b][c + 1] += f64::from(px[c]) / 255.0; }
        for c in 0..3 {
            sum[c] += f64::from(px[c]);
            min[c] = min[c].min(px[c]);
            max[c] = max[c].max(px[c]);
        }
        let luma = (0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2])) / 255.0;
        hist[((luma * 8.0) as usize).min(7)] += 1;
    }
    let r3 = |x: f64| (x * 1000.0).round() / 1000.0;
    let mut paleta: Vec<[f64; 4]> = buckets.iter().filter(|b| b[0] > 0.0)
        .map(|b| [r3(b[1] / b[0]), r3(b[2] / b[0]), r3(b[3] / b[0]), r3(b[0] / n)]).collect();
    paleta.sort_by(|a, b| b[3].total_cmp(&a[3]));
    paleta.truncate(6);
    Ok(json!({
        "grid": [w, h],
        "paleta": paleta,
        "mean_rgb": [r3(sum[0] / n / 255.0), r3(sum[1] / n / 255.0), r3(sum[2] / n / 255.0)],
        "luma_hist8": hist.iter().map(|c| r3(*c as f64 / n)).collect::<Vec<_>>(),
        "scopes": {"r": [min[0], r3(sum[0] / n), max[0]], "g": [min[1], r3(sum[1] / n), max[1]],
                   "b": [min[2], r3(sum[2] / n), max[2]],
                   "nota": "min/media/max 0..255 del PPM real; no nits HDR"},
    }))
}

/// Loudness BS.1770 + beats de un asset WAV real (PCM16/24 o
/// float32, 48 kHz, 1/2/6 canales, máx. 30 s medidos). Otro
/// formato/rate: error nombrado, nunca resampling silencioso.
fn medir_wav(path: &Path) -> Result<Value, String> {
    use douno_audio_analysis::loudness::{measure_interleaved, ChannelLayout};
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() > 256 * 1024 * 1024 {
        return Err("WAV excede 256 MiB".into());
    }
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("no es WAV RIFF".into());
    }
    let u16le = |b: &[u8]| u16::from_le_bytes(b[..2].try_into().unwrap());
    let u32le = |b: &[u8]| u32::from_le_bytes(b[..4].try_into().unwrap());
    let (mut fmt, mut data) = (None, None);
    let mut i = 12usize;
    while i + 8 <= bytes.len() {
        let (id, len) = (&bytes[i..i + 4], u32le(&bytes[i + 4..]) as usize);
        let cuerpo = bytes.get(i + 8..i + 8 + len).ok_or("chunk WAV truncado")?;
        match id {
            b"fmt " => fmt = Some(cuerpo),
            b"data" => data = Some(cuerpo),
            _ => {}
        }
        i += 8 + len + (len % 2);
    }
    let fmt = fmt.ok_or("WAV sin fmt")?;
    let data = data.ok_or("WAV sin data")?;
    if fmt.len() < 16 {
        return Err("fmt WAV corto".into());
    }
    let (formato, canales, rate, bits) = (u16le(&fmt[0..]), u16le(&fmt[2..]), u32le(&fmt[4..]), u16le(&fmt[14..]));
    if rate != 48_000 {
        return Err(format!("WAV a {rate} Hz: el medidor BS.1770 es 48 kHz; insumo: WAV 48 kHz o MCP nativo"));
    }
    let layout = match canales {
        1 => ChannelLayout::Mono,
        2 => ChannelLayout::Stereo,
        6 => ChannelLayout::Surround51,
        n => return Err(format!("WAV de {n} canales: layouts medibles mono|stereo|5.1")),
    };
    let bytes_muestra = match (formato, bits) {
        (1, 16) => 2,
        (1, 24) => 3,
        (3, 32) => 4,
        (f, b) => return Err(format!("WAV formato {f}/{b} bits no medible: PCM16/24 o float32")),
    };
    let frame_b = bytes_muestra * canales as usize;
    let max_frames = 30 * 48_000usize;
    let frames = (data.len() / frame_b).min(max_frames);
    if frames == 0 {
        return Err("WAV sin muestras".into());
    }
    let mut x: Vec<f32> = Vec::with_capacity(frames * canales as usize);
    for m in data[..frames * frame_b].chunks_exact(bytes_muestra) {
        x.push(match bytes_muestra {
            2 => f32::from(i16::from_le_bytes(m.try_into().unwrap())) / 32768.0,
            3 => {
                let v = i32::from(m[0]) | (i32::from(m[1]) << 8) | (i32::from(m[2] as i8) << 16);
                v as f32 / 8_388_608.0
            }
            _ => f32::from_le_bytes(m.try_into().unwrap()),
        });
    }
    let loud = measure_interleaved(&x, layout).map_err(|e| e.to_string())?;
    let mono: Vec<f32> = x
        .chunks_exact(canales as usize)
        .map(|f| f.iter().sum::<f32>() / canales as f32)
        .collect();
    let mapa = douno_audio_analysis::analyze(&mono, "wav-puente".into());
    let r3 = |v: f64| (v * 1000.0).round() / 1000.0;
    Ok(json!({
        "canales": canales, "layout": layout.name(), "muestras": frames, "s": r3(frames as f64 / 48000.0),
        "loudness": {"integrated_lufs": loud.integrated_lufs.map(r3),
                     "momentary_max_lufs": loud.momentary_max_lufs.map(r3),
                     "short_term_max_lufs": loud.short_term_max_lufs.map(r3),
                     "lra_lu": loud.loudness_range_lu.map(r3),
                     "nota": "BS.1770 del archivo WAV real (max 30 s)"},
        "ritmo": {"bpm": mapa.bpm.map(|b| r3(f64::from(b))), "conf": r3(f64::from(mapa.confidence)),
                  "beats_n": mapa.beats.len(),
                  "beats_s": mapa.beats.iter().take(32).map(|b| r3(b.sample as f64 / 48000.0)).collect::<Vec<_>>()},
    }))
}

fn cap_info(c: &str) -> Value {
    if let Some((_, _, i, a, pre, ef, rv, tk, st, _)) = CATALOGO.iter().find(|e| e.0 == c) {
        let (lim, alt) = match c {
            "co.adj" => ("exposure/ev [-8,8]; saturacion/contraste [0,4]; temperatura [1000,20000]K; resto num finito |v|<=1e9, text<=4096, nums<=1024",
                         "valor fuera de rango: acota al limite o divide en pasos; tgt clip:N para no tocar todo"),
            "au.voice" => ("abierto mexicano es-MX: cualquier catalogo_id/mezcla/emocion/acento/extra; peso_rr=2 defecto (R/rr pesada poderosa), modismos_mex y emocion centrada/intensidad/pausas; velocidad util [0.5,2], semitonos [-12,12] y peso_rr [0,8] se acotan con ajuste declarado en el recibo, nunca rechazo por tipo de voz; catalogo 57 en GET /api/ai/catalog voces[]",
                         "sin modelo Kokoro instalado suena fallback formantes declarado (EDIT_KOKORO_DIR para instalar ~116MB Apache-2.0); dry_run muestra perfil+backend sin sintetizar"),
            "au.adj" => ("gain_db [-60,24]; pan [-1,1]; lufs [-40,0]; resto como co.adj",
                         "gain fuera: usa mezcla/bus o normaliza; tgt bus:x/track:N"),
            "mo.adj" => ("opacidad [0,1]; resto num finito; keyframes como nums[]",
                         "animacion compleja: nums[] por clave o rev.delta incremental"),
            "vx.adj" | "d3.adj" => ("num finito |v|<=1e9, text<=4096, nums<=1024 por parametro",
                         "efecto sin parametro: sem.set etiqueta + plan.set pasos declarados"),
            "ex.out" => ("con n/v fija params export|proyecto|n; con out entrega de verdad en entregas/ consumiendo params, con recibo.json+QC; va solo en el plan",
                         "dry_run ex.out muestra el recibo de consumo sin renderizar; budget.set para vigilar tokens"),
            "ed.rm" => ("exige confirm; clip no bloqueado; reversible con undo",
                         "sin confirmar: ed.lock para proteger, o trim a minimo"),
            "jr.undo" | "jr.redo" | "jr.snap" => ("commit separado: va solo en el plan",
                         "mezclar con ed.*: manda dos planes"),
            _ => ("precondiciones del catalogo; lote atomico 1 rev; max 64 ops/plan",
                  "si el motor rechaza: delta state y replantea sobre rev actual"),
        };
        return json!({"c": c, "st": st, "i": i, "a": a, "pre": pre, "ef": ef,
                      "rv": if *rv { 1 } else { 0 }, "tk": tk, "lim": lim, "alt": alt});
    }
    if let Some((_, a, st, ef)) = ECAP.iter().find(|e| e.0 == c) {
        let (lim, alt) = match c {
            "research.query" => ("memoria del proyecto + catalogo, sin red; lim 1..32 hits compactos ordenados", "research.note registra hallazgo externo del agente"),
            "research.note" => ("titulo/texto<=2000/fuente declarada/conf 0..1/decision; proc agente|usuario, nunca medido; EdiT sin red", "sin fuente no entra: aporta la cita; texto largo: resume, no copies"),
            "ref.profile" => ("asset registrado con archivo real; muestreo <=96 frames, loudness WAV <=30s; firma troceada en params+memoria", "sin asset: ed.import primero; contenedor sin WAV: loudness abstiene nombrado en abs[]"),
            "sem.set" => ("kind persona|evento|relacion|objeto|accion|lugar|escena; relacion exige de/rel/a; evidencia temporal [ini_f,fin_f)", "sin datos reales no se inventa: aporta el registro con procedencia/confianza"),
            "perception.get" => ("lv 0..6; pixeles medidos si el asset es PPM real, loudness/beats si es WAV 48k real; video comprimido sin decodificador en el puente",
                                 "pixeles de video: MCP nativo project_perception (proof del motor); entidades/transcripcion: sem.set/subtitulos o cues Whisper"),
            "rev.delta" => ("1..64 vars; protegidos intocables sin allow_partial; sin cambio=no journala",
                            "intent.set prot para proteger; plan con ops sueltas"),
            "eval.q" => ("I..C o dims 0..1; pesos >=0; store=1 journala",
                         "dims parciales no: aporta grupo completo o I..C directos"),
            "budget.get" | "budget.set" => ("contadores de esta ejecucion del puente; ~tk=bytes/4",
                                            "delta state + perception lv bajo para gastar menos"),
            _ => ("mutaciones exigen base_rev actual; params text<=4096",
                  "lectura equivalente .get/exec.log para verificar antes"),
        };
        return json!({"c": c, "st": st, "a": a, "ef": ef, "lim": lim, "alt": alt});
    }
    json!({"c": c, "st": "desconocida", "lim": "no esta en catalogo",
           "alt": "GET /api/ai/catalog: ops ed/jr/co/au/mo/vx/d3/ex + ecap[]"})
}

/// Elementos usados por un lote de comandos: assets, clips, pistas
/// y claves de parámetro tocadas (identificados, sin duplicar).
fn usados(cmds: &[Command]) -> Value {
    let (mut assets, mut clips, mut tracks, mut params) =
        (Vec::<String>::new(), Vec::<u64>::new(), Vec::<u64>::new(), Vec::<String>::new());
    let push_s = |v: &mut Vec<String>, x: String| {
        if !v.contains(&x) {
            v.push(x);
        }
    };
    let push_u = |v: &mut Vec<u64>, x: u64| {
        if !v.contains(&x) {
            v.push(x);
        }
    };
    for cmd in cmds {
        match cmd {
            Command::Insert { track, clip } => {
                push_u(&mut tracks, *track);
                push_u(&mut clips, clip.id);
                push_s(&mut assets, clip.asset_id.clone());
            }
            Command::Remove { track, id }
            | Command::Move { track, id, .. }
            | Command::Trim { track, id, .. }
            | Command::Lock { track, id, .. }
            | Command::RippleTrim { track, id, .. }
            | Command::Slip { track, id, .. } => {
                push_u(&mut tracks, *track);
                push_u(&mut clips, *id);
            }
            Command::Split { track, id, new_id, .. } => {
                push_u(&mut tracks, *track);
                push_u(&mut clips, *id);
                push_u(&mut clips, *new_id);
            }
            Command::Roll { track, left, right, .. } => {
                push_u(&mut tracks, *track);
                push_u(&mut clips, *left);
                push_u(&mut clips, *right);
            }
            Command::Slide { track, left, id, right, .. } => {
                push_u(&mut tracks, *track);
                push_u(&mut clips, *left);
                push_u(&mut clips, *id);
                push_u(&mut clips, *right);
            }
            Command::RegisterAsset { asset } => push_s(&mut assets, asset.id.clone()),
            Command::AddTrack { id, .. } | Command::RemoveTrack { id } => {
                push_u(&mut tracks, *id)
            }
            Command::AddAsset { asset } => push_s(&mut assets, asset.id.clone()),
            Command::Lift { tracks: ts, .. } | Command::Extract { tracks: ts, .. } => {
                for t in ts { push_u(&mut tracks, *t); }
            }
            Command::SetParam { domain, target, name, .. } => {
                push_s(&mut params, format!("{domain}|{target}|{name}"));
                if let Some(n) = target.strip_prefix("clip:").and_then(|x| x.parse().ok()) {
                    push_u(&mut clips, n);
                }
                if let Some(n) = target.strip_prefix("track:").and_then(|x| x.parse().ok()) {
                    push_u(&mut tracks, n);
                }
            }
        }
    }
    json!({"as": assets, "cl": clips, "tr": tracks, "pm": params})
}

enum OpPlan {
    Cmd(Command),
    Cmds(Vec<Command>),
    Journal(&'static str),
    /// Entrega real ex.out (solo en el plan, como jr.*).
    Entrega {
        out: String,
        preset: Option<String>,
        draft: Option<bool>,
        cola: Option<Value>,
    },
    /// au.voice: params journalados como Cmds + síntesis con
    /// recibo tras el commit (nunca antes: atomicidad del plan).
    Voz { cmds: Vec<Command>, args: Value },
    Abst(String),
    Err(String),
}

/// Probe medido de import: geometría/fps/duración/codec reales del
/// archivo, reutilizando el demux de cámara y el reconocimiento
/// universal de douno-media-io (MP4/MOV/MKV/WebM/MXF/AVI/TS/Ogg,
/// Y4M/WAV, audio e imagen). Sin abstención por formato: lo único
/// que rechaza es archivo corrupto/no-material, nombrado como tal.
#[derive(Debug, Clone)]
struct ProbeImport {
    formato: String,
    duracion: u64,
    has_audio: bool,
    has_video: bool,
    ancho: Option<usize>,
    alto: Option<usize>,
    fps: Option<(u64, u64)>,
    cuadros: Option<usize>,
    codec_video: Option<String>,
    codec_audio: Option<String>,
    canales: Option<u16>,
    descripcion: String,
}

impl ProbeImport {
    fn json(&self) -> Value {
        json!({
            "formato": self.formato, "duration_samples": self.duracion,
            "duration_s": self.duracion as f64 / SR as f64,
            "has_audio": self.has_audio, "has_video": self.has_video,
            "width": self.ancho, "height": self.alto,
            "fps": self.fps.map(|(n, d)| json!({"num": n, "den": d})),
            "frames": self.cuadros,
            "codec_video": self.codec_video, "codec_audio": self.codec_audio,
            "channels": self.canales, "descripcion": self.descripcion,
        })
    }
    fn resumen(&self) -> String {
        let mut r = format!("probe real {} dur {:.3}s", self.formato, self.duracion as f64 / SR as f64);
        if let (Some(w), Some(h)) = (self.ancho, self.alto) { r.push_str(&format!(" {w}x{h}")); }
        if let Some((n, d)) = self.fps { r.push_str(&format!(" fps {n}/{d}")); }
        if let Some(c) = self.cuadros { r.push_str(&format!(" cuadros {c}")); }
        if let Some(c) = &self.codec_video { r.push_str(&format!(" video {c}")); }
        if let Some(c) = &self.codec_audio { r.push_str(&format!(" audio {c}")); }
        if let Some(c) = self.canales { r.push_str(&format!(" {c}ch")); }
        r
    }
}

fn fps_de_cuadros(cuadros: usize, duracion: u64) -> Option<(u64, u64)> {
    if cuadros == 0 || duracion == 0 { return None; }
    // La duración del contenedor puede incluir priming de audio:
    // si el cociente cae junto a una cadencia estándar (≤2%), esa
    // es la cadencia medida del vídeo; si no, el racional exacto.
    let medido = cuadros as f64 * SR as f64 / duracion as f64;
    let cercana = [(24000, 1001), (24, 1), (25, 1), (30000, 1001), (30, 1),
                   (48, 1), (50, 1), (60000, 1001), (60, 1), (120, 1)]
        .into_iter()
        .min_by(|a, b| {
            let da = (medido - a.0 as f64 / a.1 as f64).abs();
            let db = (medido - b.0 as f64 / b.1 as f64).abs();
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        });
    if let Some((n, d)) = cercana {
        if (medido - n as f64 / d as f64).abs() <= 0.02 * n as f64 / d as f64 {
            return Some((n, d));
        }
    }
    let (mut n, mut d) = (cuadros as u64 * SR, duracion);
    let (mut a, mut b) = (n, d);
    while b != 0 { let t = a % b; a = b; b = t; }
    if a > 0 { n /= a; d /= a; }
    Some((n, d))
}

fn probe_import(path: &Path) -> Result<ProbeImport, String> {
    use douno_media_io::{camara, motor, reconocimiento};
    // 1) Demux de cámara: MP4/MOV/MKV/WebM/MXF/AVI/TS/PS/Ogg con
    //    geometría, códecs, cuadros y duración medidos de las pistas.
    if let Ok(info) = camara::inspeccionar(path) {
        if (info.codec_video.is_some() || info.tiene_audio) && info.duracion_muestras > 0 {
            let fps = match (info.fps_num, info.fps_den) {
                (Some(n), Some(d)) if d > 0 => fps_de_cuadros(
                    usize::try_from(n / SR.max(1)).unwrap_or(0), d)
                    .or(Some((n, d))),
                _ => fps_de_cuadros(info.cuadros, info.duracion_muestras),
            };
            let descripcion = format!(
                "contenedor {} demuxado por el motor propio{}{}",
                info.contenedor,
                info.detalle_video.as_deref().map(|d| format!(" ({d})")).unwrap_or_default(),
                if info.vfr { "; VFR: fps medio medido de cuadros/duración" } else { "" });
            return Ok(ProbeImport {
                formato: info.contenedor.to_string(),
                duracion: info.duracion_muestras,
                has_audio: info.tiene_audio,
                has_video: info.codec_video.is_some(),
                ancho: info.ancho, alto: info.alto, fps,
                cuadros: (info.cuadros > 0).then_some(info.cuadros),
                codec_video: info.codec_video, codec_audio: info.codec_audio,
                canales: None, descripcion,
            });
        }
    }
    // 2) Probe nativo completo: Y4M/WAV/foto y reconocimiento
    //    universal (audio, imagen y contenedores fuera de cámara).
    match motor::probe_nativo(path) {
        Ok(n) => {
            let mut es_imagen_fija = n.reconocimiento.is_none() && n.cuadros == Some(1);
            let mut codec_video = None;
            let mut codec_audio = None;
            let mut descripcion = format!("probe nativo {}", n.formato);
            let (mut ancho, mut alto, mut canales) = (n.ancho, n.alto, n.canales);
            let (mut has_audio, mut has_video) = (n.tiene_audio, n.tiene_video);
            if let Some(info) = &n.reconocimiento {
                es_imagen_fija = info.familia == reconocimiento::Familia::Imagen;
                descripcion = info.descripcion_editor();
                for pista in &info.pistas {
                    match pista.tipo {
                        reconocimiento::TipoPista::Video | reconocimiento::TipoPista::Imagen => {
                            codec_video = Some(pista.codec.clone());
                            ancho = ancho.or(pista.ancho.map(|v| v as usize));
                            alto = alto.or(pista.alto.map(|v| v as usize));
                        }
                        reconocimiento::TipoPista::Audio => {
                            codec_audio = Some(pista.codec.clone());
                            canales = canales.or(pista.canales);
                        }
                        reconocimiento::TipoPista::Otra => {}
                    }
                }
            } else if n.solo_cabecera {
                // ISO-BMFF que el demux no abrió: el reconocimiento
                // nombra contenedor/códecs; la duración de cabecera
                // (mvhd) ya viene medida en el probe.
                if let Ok(info) = reconocimiento::reconocer(path) {
                    descripcion = info.descripcion_editor();
                    has_audio = info.tiene_audio();
                    has_video = info.tiene_imagen();
                    for pista in &info.pistas {
                        match pista.tipo {
                            reconocimiento::TipoPista::Video | reconocimiento::TipoPista::Imagen => {
                                codec_video = Some(pista.codec.clone());
                                ancho = ancho.or(pista.ancho.map(|v| v as usize));
                                alto = alto.or(pista.alto.map(|v| v as usize));
                            }
                            reconocimiento::TipoPista::Audio => {
                                codec_audio = Some(pista.codec.clone());
                                canales = canales.or(pista.canales);
                            }
                            reconocimiento::TipoPista::Otra => {}
                        }
                    }
                }
            } else {
                codec_video = match n.formato {
                    "y4m" => Some("Y4M sin comprimir".to_string()),
                    f if n.tiene_video && !n.tiene_audio => Some(f.to_string()),
                    _ => None,
                };
                codec_audio = match n.formato {
                    "wav-pcm16" => Some("PCM 16 bits".to_string()),
                    "wav-pcm24" => Some("PCM 24 bits".to_string()),
                    _ => None,
                };
            }
            // Imagen fija: 1 s por defecto declarado (editable al
            // insertar); no es duración medida ni se finge como tal.
            let duracion = if n.duracion_muestras == 0 && es_imagen_fija && has_video && !has_audio {
                descripcion.push_str("; imagen fija: duración de asset 1 s por defecto declarado");
                SR
            } else { n.duracion_muestras };
            if duracion == 0 {
                return Err(format!(
                    "archivo corrupto o truncado: {} reconocido como {} pero sin duración medible en su cabecera/pistas; no se registra un asset sin duración",
                    path.display(), n.formato));
            }
            Ok(ProbeImport {
                formato: n.formato.to_string(), duracion, has_audio, has_video,
                ancho, alto,
                fps: match (n.fps_num, n.fps_den) { (Some(a), Some(b)) if b > 0 => Some((a, b)), _ => fps_de_cuadros(n.cuadros.unwrap_or(0), duracion) },
                cuadros: n.cuadros, codec_video, codec_audio, canales, descripcion,
            })
        }
        Err(e) => Err(format!(
            "archivo corrupto o no es material de edición: {} ({})",
            path.display(), e.motivo)),
    }
}

/// ed.import: registra el asset con probe real (cualquier
/// contenedor que el motor reconoce) y SHA-256 real del archivo.
fn importar_asset(path: &Path, id: Option<String>, sim: &Project) -> Result<Command, String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("ed.import: {} no legible: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("ed.import: {} no es archivo", path.display()));
    }
    let probe = probe_import(path).map_err(|e| format!("ed.import: {e}"))?;
    let hash = douno_media_io::hash(path)
        .map_err(|e| format!("ed.import: no se pudo hashear {}: {e}", path.display()))?;
    let id = id.unwrap_or_else(|| {
        path.file_stem()
            .and_then(|x| x.to_str())
            .unwrap_or("asset")
            .chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
            .collect()
    });
    if id.is_empty() || sim.assets.iter().any(|a| a.id == id) {
        return Err(format!("ed.import: id de asset vacío o duplicado: {id:?}"));
    }
    Ok(Command::AddAsset {
        asset: Asset {
            id,
            path: path.to_path_buf(),
            map: ClipMap {
                schema: SCHEMA,
                hash,
                analyzer: format!("edit-puente-rust import {}", probe.resumen()),
                duration: probe.duracion,
                motion: vec![],
                scene_candidates: vec![],
                voice_candidates: vec![],
                has_audio: probe.has_audio,
            },
        },
    })
}

/// Traduce {c,a cortos} a Command usando la simulación para ids
/// automáticos. Errores de forma/precondición declarada aquí; las
/// reglas del motor las juzga apply_batch sobre el clon.

/// Campos tipados de una entidad motion/vfx/3d desde los args:
/// claves directas (`tipo`, `color`, `cantidad`, `primitiva`…)
/// o un objeto `campos:{...}`. Un objeto como valor se journala
/// como texto JSON (payload resoluble del consumidor), nunca se
/// serializa a ciegas: es el formato que `consumir_params` parsea.
fn campos_tipados(a: &Value, nombres: &[&str]) -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = Vec::new();
    let mut push = |k: &str, v: &Value| {
        let v = if v.is_object()
            || v.as_array().is_some_and(|xs| xs.iter().any(|x| !x.is_number()))
        {
            json!(v.to_string())
        } else {
            v.clone()
        };
        if let Some(e) = out.iter_mut().find(|(n, _)| n == k) {
            e.1 = v;
        } else {
            out.push((k.to_string(), v));
        }
    };
    for n in nombres {
        if let Some(v) = a.get(*n) {
            push(n, v);
        }
    }
    if let Some(campos) = a.get("campos").or_else(|| a.get("fields")).and_then(|v| v.as_object()) {
        for (k, v) in campos {
            push(k, v);
        }
    }
    out
}

const CAMPOS_LAYER: &[&str] = &["tipo", "color", "color2", "opacidad", "x", "y", "ancho", "alto", "texto", "inicio", "fin", "duracion", "rotacion", "blend", "radio", "grosor", "densidad", "angulo", "precomp", "desplazamiento_tiempo", "escala_tiempo"];
const CAMPOS_NODE: &[&str] = &["tipo", "cantidad", "color", "pluma", "x", "y", "ancho", "alto", "umbral", "suavidad", "invertir", "radio", "inicio", "fin", "duracion"];
const CAMPOS_OBJ: &[&str] = &["primitiva", "material", "color", "pos", "escala", "rotacion", "inicio", "fin", "duracion", "opacidad", "radio", "alto", "tamano", "metalness", "roughness", "emisivo", "seleccion", "modificadores"];
const CAMPOS_FX: &[&str] = &["cantidad", "color", "pluma", "x", "y", "ancho", "alto", "umbral", "suavidad", "invertir", "radio", "inicio", "fin", "duracion"];

/// Operaciones semánticas que el catálogo IA/shell expone por
/// departamento y que el motor journala como SetParam tipado.
/// Validan existencia/rango aquí; el motor revalida al aplicar.
fn op_semantica(c: &str, a: &Value, sim: &Project) -> Result<Vec<Command>, String> {
    let clip_existe = |id: u64| sim.tracks.iter().any(|t| t.clips.iter().any(|y| y.id == id));
    let txt = |ks: &[&str]| arg_str(a, ks).filter(|v| !v.trim().is_empty()).map(|v| v.trim().to_string());
    let cmd = |d: &str, tgt: String, n: String, v: Value| set_param_cmd(d, &tgt, &n, &v);
    match c {
        "ed.mark" => {
            let id = txt(&["id"]).ok_or("falta id para ed.mark")?;
            let at = arg(a, &["at", "frame"]).cloned().unwrap_or(Value::Null);
            let mut v = vec![cmd("timeline", "proyecto".into(), format!("marker:{id}"), at)?];
            if let Some(t) = txt(&["txt", "text"]) {
                v.push(cmd("timeline", "proyecto".into(), format!("marker:{id}:txt"), json!(t))?);
            }
            Ok(v)
        }
        "ed.trans" => {
            let id = arg_u64(a, &["c", "clip", "id"]).ok_or("falta c para ed.trans")?;
            if !clip_existe(id) { return Err(format!("clip {id} no existe")); }
            let k = txt(&["k", "kind", "type"]).ok_or("falta k para ed.trans")?;
            let f = arg_u64(a, &["f", "frames"]).filter(|f| *f > 0).ok_or("f>0 para ed.trans")?;
            Ok(vec![
                cmd("timeline", format!("clip:{id}"), "transition".into(), json!(k))?,
                cmd("timeline", format!("clip:{id}"), "transition_frames".into(), json!(f))?,
            ])
        }
        "ed.speed" => {
            let id = arg_u64(a, &["c", "clip", "id"]).ok_or("falta c para ed.speed")?;
            if !clip_existe(id) { return Err(format!("clip {id} no existe")); }
            // Curva: ramp [[frame,rate]..] -> speed_ramp nums planos.
            // Excluyente con v: si coexisten en params, el consumidor
            // abstiene nombrando ambas; aqui se borra la otra clave
            // en el mismo lote para que la intencion sea una sola.
            if let Some(ramp) = arg(a, &["ramp", "curva"]) {
                if ramp.is_null() {
                    return Ok(vec![cmd("timeline", format!("clip:{id}"), "speed_ramp".into(), Value::Null)?]);
                }
                let pares = ramp.as_array().ok_or("ramp debe ser [[frame,rate]..]")?;
                if pares.is_empty() || pares.len() > 256 {
                    return Err("ramp requiere 1..256 claves".into());
                }
                let mut nums: Vec<f64> = Vec::with_capacity(pares.len() * 2);
                for par in pares {
                    let par = par.as_array().filter(|x| x.len() == 2)
                        .ok_or("cada clave ramp es [frame,rate]")?;
                    let (f, r) = (par[0].as_f64(), par[1].as_f64());
                    match (f, r) {
                        (Some(f), Some(r)) if f >= 0.0 && f.fract() == 0.0 && r.is_finite() && r.abs() <= 8.0 => {
                            nums.push(f); nums.push(r);
                        }
                        _ => return Err("clave ramp invalida: frame entero >=0, rate -8..8".into()),
                    }
                }
                if nums[0] != 0.0 { return Err("ramp: primera clave en frame 0".into()); }
                if nums.chunks_exact(2).collect::<Vec<_>>().windows(2).any(|w| w[0][0] >= w[1][0]) {
                    return Err("ramp: frames estrictamente crecientes".into());
                }
                return Ok(vec![
                    cmd("timeline", format!("clip:{id}"), "speed".into(), Value::Null)?,
                    cmd("timeline", format!("clip:{id}"), "speed_ramp".into(), json!(nums))?,
                ]);
            }
            let v = arg(a, &["v", "value", "speed"]).cloned().ok_or("falta v o ramp para ed.speed")?;
            if v.is_null() {
                return Ok(vec![cmd("timeline", format!("clip:{id}"), "speed".into(), Value::Null)?]);
            }
            let v = v.as_f64().ok_or("v debe ser num")?;
            if v == 0.0 || !v.is_finite() || v.abs() > 8.0 { return Err("speed fuera de [-8,8] sin 0 (rampa tau del motor)".into()); }
            Ok(vec![
                cmd("timeline", format!("clip:{id}"), "speed_ramp".into(), Value::Null)?,
                cmd("timeline", format!("clip:{id}"), "speed".into(), json!(v))?,
            ])
        }
        "org.tag" => {
            let asset = txt(&["as", "asset", "id"]).ok_or("falta as para org.tag")?;
            if !sim.assets.iter().any(|x| x.id == asset) {
                return Err(format!("asset {asset} no existe"));
            }
            let mut v = Vec::new();
            if let Some(r) = arg(a, &["rating", "estrellas"]) {
                if !r.is_null() && r.as_f64().is_none_or(|x| !(0.0..=5.0).contains(&x)) {
                    return Err("rating fuera de 0..5".into());
                }
                v.push(cmd("meta", format!("asset:{asset}"), "rating".into(), r.clone())?);
            }
            if let Some(tag) = txt(&["tag", "etiqueta"]) {
                douno_core::organizacion::validar_tag(&tag).map_err(|e| e.to_string())?;
                let on = arg_bool(a, &["on"]).unwrap_or(true);
                v.push(cmd("meta", format!("asset:{asset}"), format!("tag:{tag}"), json!(on))?);
            }
            if v.is_empty() { return Err("org.tag requiere rating y/o tag".into()); }
            Ok(v)
        }
        "org.save" => {
            let nombre = txt(&["nombre", "name", "id"]).ok_or("falta nombre para org.save")?;
            douno_core::organizacion::validar_nombre_coleccion(&nombre).map_err(|e| e.to_string())?;
            let regla = arg(a, &["regla", "rule"]).cloned().ok_or("falta regla para org.save (null borra)")?;
            if regla.is_null() {
                return Ok(vec![cmd("meta", format!("coleccion:{nombre}"), "regla".into(), Value::Null)?]);
            }
            let r: douno_core::organizacion::Regla = serde_json::from_value(regla)
                .map_err(|e| format!("regla invalida: {e}"))?;
            r.validate().map_err(|e| e.to_string())?;
            Ok(vec![cmd("meta", format!("coleccion:{nombre}"), "regla".into(),
                json!(serde_json::to_string(&r).map_err(|e| e.to_string())?))?])
        }
        "ed.sel" => {
            let mut v = Vec::new();
            if let Some(id) = arg_u64(a, &["c", "clip", "id"]) {
                if !clip_existe(id) { return Err(format!("clip {id} no existe")); }
                v.push(cmd("proyecto", "proyecto".into(), "selection".into(), json!(id))?);
            }
            if let Some(at) = arg_u64(a, &["at", "frame", "playhead"]) {
                v.push(cmd("proyecto", "proyecto".into(), "playhead".into(), json!(at))?);
            }
            if v.is_empty() { return Err("ed.sel requiere c y/o at".into()); }
            Ok(v)
        }
        "fx.add" | "fx.byp" => {
            let id = arg_u64(a, &["c", "clip", "id"]).ok_or("falta c")?;
            if !clip_existe(id) { return Err(format!("clip {id} no existe")); }
            let fx = txt(&["fx", "name", "n"]).ok_or("falta fx")?;
            if c == "fx.add" {
                let v = arg(a, &["v", "value"]).cloned().unwrap_or(json!(true));
                if v.is_null() {
                    // Borrar quita base, bypass y campos tipados.
                    let mut out = vec![cmd("vfx", format!("clip:{id}"), format!("fx:{fx}"), Value::Null)?,
                        cmd("vfx", format!("clip:{id}"), format!("fx:{fx}:bypass"), Value::Null)?];
                    for campo in CAMPOS_FX {
                        out.push(cmd("vfx", format!("clip:{id}"), format!("fx:{fx}:{campo}"), Value::Null)?);
                    }
                    return Ok(out);
                }
                let v = if v.is_object() { json!(v.to_string()) } else { v };
                let mut out = vec![cmd("vfx", format!("clip:{id}"), format!("fx:{fx}"), v)?];
                for (campo, valor) in campos_tipados(a, CAMPOS_FX) {
                    out.push(cmd("vfx", format!("clip:{id}"), format!("fx:{fx}:{campo}"), valor)?);
                }
                Ok(out)
            } else {
                let on = arg_bool(a, &["on", "enabled"]).ok_or("falta on para fx.byp")?;
                Ok(vec![cmd("vfx", format!("clip:{id}"), format!("fx:{fx}:bypass"), json!(!on))?])
            }
        }
        "mo.kf" => {
            let tgt = arg(a, &["tgt", "target"]).map(param_target).unwrap_or_else(|| "proyecto".into());
            let prop = txt(&["prop", "n", "name"]).ok_or("falta prop para mo.kf")?;
            let at = arg_u64(a, &["at", "frame"]).ok_or("falta at para mo.kf")?;
            let v = arg(a, &["v", "value"]).cloned().ok_or("falta v (null borra) para mo.kf")?;
            Ok(vec![cmd("motion", tgt, format!("kf:{prop}@{at}"), v)?])
        }
        "mo.layer" | "vx.node" | "d3.obj" => {
            let id = txt(&["id"]).ok_or("falta id")?;
            let (dom, pre, campos) = match c {
                "mo.layer" => ("motion", "layer", CAMPOS_LAYER),
                "vx.node" => ("vfx", "node", CAMPOS_NODE),
                _ => ("3d", "obj", CAMPOS_OBJ),
            };
            // Destino: proyecto (defecto histórico), clip:N o tgt.
            let tgt = if let Some(clip) = arg_u64(a, &["c", "clip"]) {
                if !clip_existe(clip) { return Err(format!("clip {clip} no existe")); }
                format!("clip:{clip}")
            } else {
                arg(a, &["tgt", "target"]).map(param_target).unwrap_or_else(|| "proyecto".into())
            };
            let tipados = campos_tipados(a, campos);
            let v = arg(a, &["v", "value"]).cloned();
            if matches!(v, Some(Value::Null)) {
                // Borrar quita base y campos tipados (sin huérfanos
                // que resuciten la entidad en el consumidor).
                let mut out = vec![cmd(dom, tgt.clone(), format!("{pre}:{id}"), Value::Null)?];
                for campo in campos {
                    out.push(cmd(dom, tgt.clone(), format!("{pre}:{id}:{campo}"), Value::Null)?);
                }
                return Ok(out);
            }
            let mut out = Vec::new();
            match v {
                Some(v) => {
                    let v = if v.is_object() { json!(v.to_string()) } else { v };
                    out.push(cmd(dom, tgt.clone(), format!("{pre}:{id}"), v)?);
                }
                None => {
                    if let Some(k) = txt(&["k", "kind", "type"]) {
                        // k = tipo de capa/nodo o primitiva 3D.
                        out.push(cmd(dom, tgt.clone(), format!("{pre}:{id}"), json!(k))?);
                    } else if tipados.is_empty() {
                        return Err("falta k, v o campos tipados (o v null para borrar)".into());
                    }
                }
            }
            for (campo, valor) in tipados {
                out.push(cmd(dom, tgt.clone(), format!("{pre}:{id}:{campo}"), valor)?);
            }
            Ok(out)
        }
        "sub.cue" => {
            let id = txt(&["id"]).ok_or("falta id para sub.cue")?;
            if matches!(arg(a, &["v", "value"]), Some(Value::Null)) {
                return Ok(vec![
                    cmd("subtitulos", format!("cue:{id}"), "text".into(), Value::Null)?,
                    cmd("subtitulos", format!("cue:{id}"), "start".into(), Value::Null)?,
                    cmd("subtitulos", format!("cue:{id}"), "frames".into(), Value::Null)?,
                ]);
            }
            let s = arg_u64(a, &["s", "start"]).ok_or("falta s para sub.cue")?;
            let f = arg_u64(a, &["f", "frames"]).filter(|f| *f > 0).ok_or("f>0 para sub.cue")?;
            let t = txt(&["txt", "text"]).ok_or("falta txt para sub.cue")?;
            Ok(vec![
                cmd("subtitulos", format!("cue:{id}"), "start".into(), json!(s))?,
                cmd("subtitulos", format!("cue:{id}"), "frames".into(), json!(f))?,
                cmd("subtitulos", format!("cue:{id}"), "text".into(), json!(t))?,
            ])
        }
        "au.bus" => {
            let bus = txt(&["bus", "tgt", "target"]).ok_or("falta bus para au.bus")?;
            let n = txt(&["n", "name"]).ok_or("falta n para au.bus")?;
            if !["gain_db", "pan", "mute", "solo"].contains(&n.as_str()) {
                return Err(format!("au.bus n invalido: {n} (gain_db|pan|mute|solo)"));
            }
            let v = arg(a, &["v", "value"]).cloned().ok_or("falta v para au.bus")?;
            Ok(vec![cmd("mezcla", format!("bus:{bus}"), n, v)?])
        }

        // ---- Fase5: equivalentes tipados del puente (antes solo
        // params genericos o sin equivalente). Cada uno journala
        // los params que el consumidor de preview/export ya lee,
        // con recibo aplicados/abstenidos; nada se finge.
        "co.version" => {
            let accion = txt(&["accion", "action", "op"]).ok_or("falta accion para co.version")?;
            let id = txt(&["id", "nombre", "name"]).ok_or("falta id para co.version")?;
            if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return Err("co.version id invalido (a-z0-9-_)".into());
            }
            let clave_version = format!("color|proyecto|version:{id}");
            match accion.as_str() {
                "guardar" | "save" => {
                    // Foto del color de secuencia actual (sin fotos).
                    let foto: serde_json::Map<String, Value> = sim.params.iter()
                        .filter(|(k, _)| k.starts_with("color|proyecto|")
                            && !k.starts_with("color|proyecto|version:"))
                        .map(|(k, v)| (k["color|proyecto|".len()..].to_string(), param_json(v)))
                        .collect();
                    Ok(vec![cmd("color", "proyecto".into(), format!("version:{id}"),
                        json!(Value::Object(foto).to_string()))?])
                }
                "activar" | "activate" => {
                    let Some(ParamValue::Text { v }) = sim.params.get(&clave_version) else {
                        return Err(format!("co.version: sin version {id} guardada"));
                    };
                    let foto: serde_json::Map<String, Value> = serde_json::from_str(v)
                        .map_err(|e| format!("co.version {id} ilegible: {e}"))?;
                    let mut out = Vec::new();
                    // Fuera lo que la foto no trae (salvo versiones).
                    for k in sim.params.keys() {
                        if let Some(n) = k.strip_prefix("color|proyecto|")
                            && !n.starts_with("version:") && !foto.contains_key(n)
                        {
                            out.push(cmd("color", "proyecto".into(), n.to_string(), Value::Null)?);
                        }
                    }
                    for (n, v) in foto {
                        out.push(cmd("color", "proyecto".into(), n, v)?);
                    }
                    if out.is_empty() {
                        return Err(format!("co.version {id}: la foto ya es el color actual"));
                    }
                    Ok(out)
                }
                "borrar" | "remove" | "delete" => {
                    if !sim.params.contains_key(&clave_version) {
                        return Err(format!("co.version: sin version {id} guardada"));
                    }
                    Ok(vec![cmd("color", "proyecto".into(), format!("version:{id}"), Value::Null)?])
                }
                otro => Err(format!("co.version accion invalida: {otro} (guardar|activar|borrar)")),
            }
        }
        "co.timeline" | "mo.motion" => {
            let (dom, tgt) = if c == "co.timeline" {
                ("color", "proyecto".to_string())
            } else {
                let id = arg_u64(a, &["c", "clip", "id"]).ok_or("falta c para mo.motion")?;
                if !clip_existe(id) { return Err(format!("clip {id} no existe")); }
                ("motion", format!("clip:{id}"))
            };
            let mut pares: Vec<(String, Value)> = Vec::new();
            if let Some(vars) = arg(a, &["vars", "params"]).and_then(|v| v.as_object()) {
                for (n, v) in vars { pares.push((n.clone(), v.clone())); }
            } else if let (Some(n), Some(v)) = (txt(&["n", "name"]), arg(a, &["v", "value"]).cloned()) {
                pares.push((n, v));
            }
            if pares.is_empty() || pares.len() > 64 {
                return Err(format!("{c} requiere vars{{n:v}} o n/v (1..64)"));
            }
            let mut out = Vec::new();
            for (n, v) in pares {
                if n.is_empty() || n.contains('|') || n.starts_with("version:") {
                    return Err(format!("{c} nombre invalido: {n}"));
                }
                let v = if v.is_object() { json!(v.to_string()) } else { v };
                out.push(cmd(dom, tgt.clone(), n, v)?);
            }
            Ok(out)
        }
        "au.mix" => {
            let mut out = Vec::new();
            let campos = ["gain_db", "pan", "mute", "solo"];
            if let Some(buses) = arg(a, &["buses"]).and_then(|v| v.as_object()) {
                for (bus, vals) in buses {
                    if bus.is_empty() || bus.contains('|') {
                        return Err(format!("au.mix bus invalido: {bus}"));
                    }
                    let vals = vals.as_object().ok_or("au.mix buses{bus:{campo:v}}")?;
                    for (n, v) in vals {
                        if !campos.contains(&n.as_str()) {
                            return Err(format!("au.mix campo invalido: {n} (gain_db|pan|mute|solo)"));
                        }
                        out.push(cmd("mezcla", format!("bus:{bus}"), n.clone(), v.clone())?);
                    }
                }
            }
            if let Some(pistas) = arg(a, &["pistas", "tracks"]).and_then(|v| v.as_object()) {
                for (t, vals) in pistas {
                    let track: u64 = t.parse().map_err(|_| format!("au.mix pista invalida: {t}"))?;
                    if !sim.tracks.iter().any(|x| x.id == track) {
                        return Err(format!("pista {track} no existe"));
                    }
                    let vals = vals.as_object().ok_or("au.mix pistas{t:{campo:v}}")?;
                    for (n, v) in vals {
                        if !campos.contains(&n.as_str()) {
                            return Err(format!("au.mix campo invalido: {n} (gain_db|pan|mute|solo)"));
                        }
                        out.push(cmd("audio", format!("track:{track}"), n.clone(), v.clone())?);
                    }
                }
            }
            if out.is_empty() || out.len() > 128 {
                return Err("au.mix requiere buses y/o pistas (1..128 campos)".into());
            }
            Ok(out)
        }
        "mo.title" => {
            let id = txt(&["id"]).ok_or("falta id para mo.title")?;
            if matches!(arg(a, &["v", "value"]), Some(Value::Null)) {
                let mut out = vec![cmd("motion", "proyecto".into(), format!("layer:{id}"), Value::Null)?];
                for campo in CAMPOS_LAYER {
                    out.push(cmd("motion", "proyecto".into(), format!("layer:{id}:{campo}"), Value::Null)?);
                }
                return Ok(out);
            }
            let texto = txt(&["texto", "text", "txt"]).ok_or("falta texto para mo.title")?;
            let mut out = vec![cmd("motion", "proyecto".into(), format!("layer:{id}"), json!("texto"))?,
                cmd("motion", "proyecto".into(), format!("layer:{id}:texto"), json!(texto))?];
            for (campo, valor) in campos_tipados(a, CAMPOS_LAYER) {
                if campo != "texto" && campo != "tipo" {
                    out.push(cmd("motion", "proyecto".into(), format!("layer:{id}:{campo}"), valor)?);
                }
            }
            Ok(out)
        }
        "fx.prim" => {
            let id = arg_u64(a, &["c", "clip", "id"]).ok_or("falta c para fx.prim")?;
            if !clip_existe(id) { return Err(format!("clip {id} no existe")); }
            let clase = txt(&["clase", "class", "fx", "name"]).ok_or("falta clase para fx.prim")?;
            if clase.contains('|') || clase.contains(':') {
                return Err("fx.prim clase invalida".into());
            }
            let v = arg(a, &["v", "value"]).cloned().unwrap_or(json!(true));
            if v.is_null() {
                let mut out = vec![cmd("vfx", format!("clip:{id}"), format!("fx:{clase}"), Value::Null)?,
                    cmd("vfx", format!("clip:{id}"), format!("fx:{clase}:bypass"), Value::Null)?];
                for campo in CAMPOS_FX {
                    out.push(cmd("vfx", format!("clip:{id}"), format!("fx:{clase}:{campo}"), Value::Null)?);
                }
                return Ok(out);
            }
            let v = if v.is_object() { json!(v.to_string()) } else { v };
            let mut out = vec![cmd("vfx", format!("clip:{id}"), format!("fx:{clase}"), v)?];
            for (campo, valor) in campos_tipados(a, CAMPOS_FX) {
                out.push(cmd("vfx", format!("clip:{id}"), format!("fx:{clase}:{campo}"), valor)?);
            }
            Ok(out)
        }
        "vx.matte" => {
            let id = txt(&["id"]).ok_or("falta id para vx.matte")?;
            let tgt = if let Some(clip) = arg_u64(a, &["c", "clip"]) {
                if !clip_existe(clip) { return Err(format!("clip {clip} no existe")); }
                format!("clip:{clip}")
            } else { "proyecto".to_string() };
            if matches!(arg(a, &["v", "value"]), Some(Value::Null)) {
                let mut out = vec![cmd("vfx", tgt.clone(), format!("node:{id}"), Value::Null)?];
                for campo in CAMPOS_NODE {
                    out.push(cmd("vfx", tgt.clone(), format!("node:{id}:{campo}"), Value::Null)?);
                }
                return Ok(out);
            }
            let mut out = vec![cmd("vfx", tgt.clone(), format!("node:{id}"), json!("mascara"))?];
            for (campo, valor) in campos_tipados(a, CAMPOS_NODE) {
                if campo != "tipo" {
                    out.push(cmd("vfx", tgt.clone(), format!("node:{id}:{campo}"), valor)?);
                }
            }
            Ok(out)
        }
        "d3.scene" => {
            let objetos = arg(a, &["objetos", "objects"]).and_then(|v| v.as_array())
                .ok_or("d3.scene requiere objetos:[{id,k,campos?}]")?;
            if objetos.is_empty() || objetos.len() > 64 {
                return Err("d3.scene objetos 1..64".into());
            }
            let mut out = Vec::new();
            for o in objetos {
                let id = arg_str(o, &["id"]).filter(|x| !x.trim().is_empty())
                    .ok_or("d3.scene objeto sin id")?;
                let k = arg_str(o, &["k", "kind", "primitiva"]).filter(|x| !x.trim().is_empty())
                    .ok_or("d3.scene objeto sin k (primitiva)")?;
                out.push(cmd("3d", "proyecto".into(), format!("obj:{id}"), json!(k))?);
                for (campo, valor) in campos_tipados(o, CAMPOS_OBJ) {
                    if campo != "primitiva" {
                        out.push(cmd("3d", "proyecto".into(), format!("obj:{id}:{campo}"), valor)?);
                    }
                }
            }
            Ok(out)
        }
        "ed.subclip" => {
            let id = txt(&["id"]).ok_or("falta id para ed.subclip")?;
            if matches!(arg(a, &["v", "value"]), Some(Value::Null)) {
                return Ok(["asset", "nombre", "inicio", "fin"].iter()
                    .map(|campo| cmd("meta", format!("subclip:{id}"), campo.to_string(), Value::Null))
                    .collect::<Result<Vec<_>, _>>()?);
            }
            let asset = txt(&["as", "asset"]).ok_or("falta as para ed.subclip")?;
            if !sim.assets.iter().any(|x| x.id == asset) {
                return Err(format!("asset {asset} no existe"));
            }
            let nombre = txt(&["nombre", "name"]).unwrap_or_else(|| id.clone());
            let ini = arg_u64(a, &["s", "inicio", "start"]).ok_or("falta s para ed.subclip")?;
            let fin = arg_u64(a, &["f", "fin", "end"]).filter(|f| *f > ini)
                .ok_or("ed.subclip requiere f>s (frames de fuente)")?;
            Ok(vec![
                cmd("meta", format!("subclip:{id}"), "asset".into(), json!(asset))?,
                cmd("meta", format!("subclip:{id}"), "nombre".into(), json!(nombre))?,
                cmd("meta", format!("subclip:{id}"), "inicio".into(), json!(ini))?,
                cmd("meta", format!("subclip:{id}"), "fin".into(), json!(fin))?,
            ])
        }
        _ => Err(format!("codigo semantico desconocido: {c}")),
    }
}

fn construir_op(c: &str, a: &Value, sim: &Project, confirm_global: bool) -> OpPlan {
    let falta = |k: &str| OpPlan::Err(format!("falta arg {k} para {c} (ver catalogo)"));
    let t = || arg_u64(a, &["t", "track"]);
    let clip = || arg_u64(a, &["c", "clip", "id"]);
    let d = || arg_i64(a, &["d", "delta", "delta_frames"]);
    match c {
        "ed.trk+" => {
            let id = arg_u64(a, &["id"]).unwrap_or_else(|| {
                sim.tracks.iter().map(|x| x.id).max().unwrap_or(0) + 1
            });
            let kind = match arg_str(a, &["k", "kind"]).unwrap_or("v") {
                "v" | "video" => TrackKind::Video,
                "a" | "audio" => TrackKind::Audio,
                otro => return OpPlan::Err(format!("k invalido: {otro} (v|a)")),
            };
            OpPlan::Cmd(Command::AddTrack { id, kind })
        }
        "ed.trk-" => {
            let confirmado = confirm_global || arg_bool(a, &["cf", "confirm"]).unwrap_or(false);
            if !confirmado {
                return OpPlan::Abst(
                    "ed.trk- destructiva: requiere confirm:true en el plan o a.cf=1".into(),
                );
            }
            match t() {
                Some(id) => OpPlan::Cmd(Command::RemoveTrack { id }),
                None => falta("t"),
            }
        }
        "ed.rename" => {
            let (Some(track), Some(nombre)) = (t(), arg_str(a, &["nombre", "name", "n"])) else {
                return falta("t/nombre");
            };
            if !sim.tracks.iter().any(|x| x.id == track) {
                return OpPlan::Err(format!("pista {track} no existe"));
            }
            match set_param_cmd("timeline", &format!("track:{track}"), "name", &json!(nombre)) {
                Ok(cmd) => OpPlan::Cmd(cmd),
                Err(e) => OpPlan::Err(e),
            }
        }
        "au.trk" => {
            let (Some(track), Some(n)) = (t(), arg_str(a, &["n", "name"])) else {
                return falta("t/n");
            };
            if !["gain_db", "pan", "mute", "solo"].contains(&n) {
                return OpPlan::Err(format!("au.trk n invalido: {n} (gain_db|pan|mute|solo)"));
            }
            if !sim.tracks.iter().any(|x| x.id == track) {
                return OpPlan::Err(format!("pista {track} no existe"));
            }
            let Some(v) = arg(a, &["v", "value"]) else {
                return falta("v (null borra)");
            };
            match set_param_cmd("audio", &format!("track:{track}"), n, v) {
                Ok(cmd) => OpPlan::Cmd(cmd),
                Err(e) => OpPlan::Err(e),
            }
        }
        "ed.import" => {
            let Some(path) = arg_str(a, &["path", "ruta"]) else {
                return falta("path");
            };
            let id = arg_str(a, &["id"]).map(str::to_string);
            match importar_asset(Path::new(path), id, sim) {
                Ok(cmd) => OpPlan::Cmd(cmd),
                Err(e) => OpPlan::Abst(e),
            }
        }
        "ed.ins" => {
            let (Some(track), Some(id)) = (t(), arg_u64(a, &["id", "c"])) else {
                return falta("t/id");
            };
            let asset_id = match arg(a, &["as", "asset", "asset_id"]) {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Number(n)) => match n.as_u64().and_then(|i| sim.assets.get(i as usize)) {
                    Some(asset) => asset.id.clone(),
                    None => return OpPlan::Err("as indice fuera de as[]".into()),
                },
                _ => return falta("as"),
            };
            let (Some(s), Some(f)) = (
                arg_u64(a, &["s", "start", "start_frame"]),
                arg_u64(a, &["f", "frames"]),
            ) else {
                return falta("s/f");
            };
            OpPlan::Cmd(Command::Insert {
                track,
                clip: Clip {
                    id,
                    asset_id,
                    start_frame: s,
                    frames: f,
                    source_start: arg_u64(a, &["ss", "source_start"]).unwrap_or(0),
                    locked: arg_bool(a, &["lk", "locked"]).unwrap_or(false),
                },
            })
        }
        "ed.rm" => {
            let confirmado = confirm_global || arg_bool(a, &["cf", "confirm"]).unwrap_or(false);
            if !confirmado {
                return OpPlan::Abst(
                    "ed.rm destructiva: requiere confirm:true en el plan o a.cf=1; sin confirmacion no se borra nada"
                        .into(),
                );
            }
            match (t(), clip()) {
                (Some(track), Some(id)) => OpPlan::Cmd(Command::Remove { track, id }),
                _ => falta("t/c"),
            }
        }
        "ed.mv" => match (t(), clip(), arg_u64(a, &["s", "start", "start_frame"])) {
            (Some(track), Some(id), Some(start_frame)) => {
                OpPlan::Cmd(Command::Move { track, id, start_frame })
            }
            _ => falta("t/c/s"),
        },
        "ed.trim" => match (
            t(),
            clip(),
            arg_u64(a, &["ss", "source_start"]),
            arg_u64(a, &["f", "frames"]),
        ) {
            (Some(track), Some(id), Some(source_start), Some(frames)) => {
                OpPlan::Cmd(Command::Trim { track, id, source_start, frames })
            }
            _ => falta("t/c/ss/f"),
        },
        "ed.split" => match (t(), clip(), arg_u64(a, &["at", "at_frame"])) {
            (Some(track), Some(id), Some(at_frame)) => {
                let new_id = arg_u64(a, &["nid", "new_id"]).unwrap_or_else(|| {
                    sim.tracks
                        .iter()
                        .flat_map(|x| x.clips.iter().map(|y| y.id))
                        .max()
                        .unwrap_or(0)
                        + 1
                });
                OpPlan::Cmd(Command::Split { track, id, at_frame, new_id })
            }
            _ => falta("t/c/at"),
        },
        "ed.lock" => match (t(), clip(), arg_bool(a, &["lk", "locked"])) {
            (Some(track), Some(id), Some(locked)) => {
                OpPlan::Cmd(Command::Lock { track, id, locked })
            }
            _ => falta("t/c/lk"),
        },
        "ed.ripple" => match (t(), clip(), d()) {
            (Some(track), Some(id), Some(delta_frames)) if delta_frames != 0 => {
                OpPlan::Cmd(Command::RippleTrim { track, id, delta_frames })
            }
            (Some(_), Some(_), Some(_)) => OpPlan::Err("d=0 no cambia nada".into()),
            _ => falta("t/c/d"),
        },
        "ed.roll" => match (
            t(),
            arg_u64(a, &["l", "left"]),
            arg_u64(a, &["r", "right"]),
            d(),
        ) {
            (Some(track), Some(left), Some(right), Some(delta_frames)) if delta_frames != 0 => {
                OpPlan::Cmd(Command::Roll { track, left, right, delta_frames })
            }
            (Some(_), Some(_), Some(_), Some(_)) => OpPlan::Err("d=0 no cambia nada".into()),
            _ => falta("t/l/r/d"),
        },
        "ed.slip" => match (t(), clip(), d()) {
            (Some(track), Some(id), Some(delta_frames)) if delta_frames != 0 => {
                OpPlan::Cmd(Command::Slip { track, id, delta_frames })
            }
            (Some(_), Some(_), Some(_)) => OpPlan::Err("d=0 no cambia nada".into()),
            _ => falta("t/c/d"),
        },
        "ed.slide" => match (
            t(),
            arg_u64(a, &["l", "left"]),
            clip(),
            arg_u64(a, &["r", "right"]),
            d(),
        ) {
            (Some(track), Some(left), Some(id), Some(right), Some(delta_frames))
                if delta_frames != 0 =>
            {
                OpPlan::Cmd(Command::Slide { track, left, id, right, delta_frames })
            }
            (Some(_), Some(_), Some(_), Some(_), Some(_)) => {
                OpPlan::Err("d=0 no cambia nada".into())
            }
            _ => falta("t/l/c/r/d"),
        },
        "ed.lift" | "ed.extract" => {
            let confirmado = confirm_global || arg_bool(a, &["cf", "confirm"]).unwrap_or(false);
            if !confirmado {
                return OpPlan::Abst(format!(
                    "{c} destructiva: requiere confirm:true en el plan o a.cf=1; sin confirmacion no se quita nada"
                ));
            }
            let (Some(start_frame), Some(frames)) = (
                arg_u64(a, &["s", "start", "start_frame"]),
                arg_u64(a, &["f", "frames"]).filter(|f| *f > 0),
            ) else { return falta("s/f>0"); };
            let tracks: Vec<u64> = match arg(a, &["tr", "tracks", "pistas"]) {
                Some(Value::Array(xs)) => xs.iter().filter_map(|x| x.as_u64()).collect(),
                _ => match t() { Some(x) => vec![x], None => return falta("tr:[pistas]") },
            };
            if tracks.is_empty() { return falta("tr:[pistas] no vacio"); }
            if c == "ed.lift" {
                OpPlan::Cmd(Command::Lift { start_frame, frames, tracks })
            } else {
                OpPlan::Cmd(Command::Extract { start_frame, frames, tracks })
            }
        }
        "jr.undo" => OpPlan::Journal("undo"),
        "jr.redo" => OpPlan::Journal("redo"),
        "jr.snap" => OpPlan::Journal("snapshot"),
        "ex.out" if arg_str(a, &["out", "salida"]).is_some() || arg(a, &["cola"]).is_some() => OpPlan::Entrega {
            out: arg_str(a, &["out", "salida"]).unwrap_or_default().to_string(),
            preset: arg_str(a, &["preset"]).map(str::to_string),
            draft: arg_bool(a, &["draft", "borrador"]),
            cola: arg(a, &["cola"]).cloned(),
        },
        "co.adj" | "au.adj" | "mo.adj" | "vx.adj" | "d3.adj" | "ex.out" => {
            let domain = match c {
                "co.adj" => "color",
                "au.adj" => "audio",
                "mo.adj" => "motion",
                "vx.adj" => "vfx",
                "d3.adj" => "3d",
                _ => "export",
            };
            let Some(n) = arg_str(a, &["n", "name"]) else {
                return falta("n");
            };
            // v ausente != v null (null borra): se exige presencia.
            let Some(v) = arg(a, &["v", "value"]) else {
                return falta("v (null borra)");
            };
            let tgt = arg(a, &["tgt", "target"])
                .map(param_target)
                .unwrap_or_else(|| "proyecto".into());
            if toca_protegida(&sim.params, domain, &tgt, n) {
                return OpPlan::Abst(format!("{domain}|{tgt}|{n} está protegida"));
            }
            if let Err(e) = target_existe(sim, &tgt) {
                return OpPlan::Err(e);
            }
            let v = if v.is_object()
                || v.as_array().is_some_and(|xs| xs.iter().any(|x| !x.is_number()))
            {
                json!(v.to_string())
            } else {
                v.clone()
            };
            match set_param_cmd(domain, &tgt, n, &v) {
                Ok(cmd) => OpPlan::Cmd(cmd),
                Err(e) => OpPlan::Err(e),
            }
        }
        "ed.dup" => {
            let (Some(track), Some(id), Some(s)) = (t(), clip(), arg_u64(a, &["s", "start", "start_frame"])) else { return falta("t/c/s"); };
            let Some(orig) = sim.tracks.iter().find(|x| x.id == track).and_then(|x| x.clips.iter().find(|y| y.id == id)) else {
                return OpPlan::Err(format!("clip {id} no existe en pista {track}"));
            };
            let nid = arg_u64(a, &["nid", "new_id"]).unwrap_or_else(|| sim.tracks.iter().flat_map(|x| x.clips.iter().map(|y| y.id)).max().unwrap_or(0) + 1);
            OpPlan::Cmd(Command::Insert { track, clip: Clip { id: nid, asset_id: orig.asset_id.clone(), start_frame: s, frames: orig.frames, source_start: orig.source_start, locked: false } })
        }
        "ed.replace" => {
            let (Some(track), Some(id)) = (t(), clip()) else { return falta("t/c"); };
            let Some(orig) = sim.tracks.iter().find(|x| x.id == track)
                .and_then(|x| x.clips.iter().find(|y| y.id == id)) else {
                return OpPlan::Err(format!("clip {id} no existe en pista {track}"));
            };
            if orig.locked {
                return OpPlan::Abst(format!("clip {id} bloqueado: ed.replace abstiene"));
            }
            let asset_id = match arg(a, &["as", "asset", "asset_id"]) {
                Some(Value::String(x)) => x.clone(),
                Some(Value::Number(n)) => match n.as_u64().and_then(|i| sim.assets.get(i as usize)) {
                    Some(asset) => asset.id.clone(),
                    None => return OpPlan::Err("as indice fuera de as[]".into()),
                },
                _ => return falta("as"),
            };
            if !sim.assets.iter().any(|x| x.id == asset_id) {
                return OpPlan::Err(format!("asset {asset_id} no existe"));
            }
            // Lote atomico quitar+insertar mismo id/sitio/duracion:
            // undo exacto del journal, original intacto.
            OpPlan::Cmds(vec![
                Command::Remove { track, id },
                Command::Insert { track, clip: Clip {
                    id, asset_id, start_frame: orig.start_frame, frames: orig.frames,
                    source_start: arg_u64(a, &["ss", "source_start"]).unwrap_or(orig.source_start),
                    locked: false,
                } },
            ])
        }
        // Operaciones semanticas por departamento: journaladas como
        // SetParam tipado (undo exacto, lote atomico), nunca perdida.
        "ed.mark" | "ed.trans" | "ed.speed" | "ed.sel" | "org.tag" | "org.save" | "fx.add" | "fx.byp"
        | "mo.kf" | "mo.layer" | "sub.cue" | "au.bus" | "vx.node" | "d3.obj"
        | "co.version" | "co.timeline" | "au.mix" | "mo.motion" | "mo.title" | "fx.prim"
        | "vx.matte" | "d3.scene" | "ed.subclip" => {
            match op_semantica(c, a, sim) {
                Ok(cmds) => OpPlan::Cmds(cmds),
                Err(m) => OpPlan::Err(m),
            }
        }
        "au.voice" => match ecap_mutation_cmds(c, a, sim) {
            Ok(cmds) => OpPlan::Voz { cmds, args: a.clone() },
            Err((true, m)) => OpPlan::Abst(m),
            Err((false, m)) => OpPlan::Err(m),
        },
        // Mutaciones ECAP: entran en el plan atómicas con ed.*/param.
        "research.note" | "ref.profile" | "ref.set" | "intent.set" | "sem.set" | "plan.set"
        | "mem.set" | "budget.set" | "rev.delta"
        | "img.trace" | "img.parts" | "img.pieza" | "comp.escena" | "comp.direccion" | "comp.rama"
        | "web.compile" | "web.export" | "web.sync" | "ir.sistema"
        | "gx.link" | "gx.swap" | "gx.group" | "d3.depth" | "d3.extrude" | "d3.material"
        | "mo.bind" | "vx.relight" | "vx.occlude" | "cr.branch" | "cr.set" | "cr.merge"
        | "engine.select" | "macro.define" | "macro.run" | "img.pieza" | "comp.escena" | "comp.direccion" | "comp.rama" => match ecap_mutation_cmds(c, a, sim) {
            Ok(cmds) => OpPlan::Cmds(cmds),
            Err((true, m)) => OpPlan::Abst(m),
            Err((false, m)) => OpPlan::Err(m),
        },
        "eval.q" => {
            if arg_bool(a, &["store"]).unwrap_or(false) {
                match ecap_mutation_cmds(c, a, sim) {
                    Ok(cmds) => OpPlan::Cmds(cmds),
                    Err((_, m)) => OpPlan::Err(m),
                }
            } else {
                OpPlan::Err("eval.q es lectura: POST /api/ai/ecap (o store=1 para journalar)".into())
            }
        }
        "research.query" | "org.query" => OpPlan::Err(format!("{c} es lectura ECAP: POST /api/ai/ecap {{c,a}} o MCP edit_ecap, no un plan")),
        // Lecturas ECAP no van en un plan de mutación.
        "ref.get" | "research.get" | "intent.get" | "perception.get" | "sem.get" | "plan.get"
        | "cap.require" | "mem.get" | "exec.log" | "budget.get" | "cr.compare" | "macro.list" => OpPlan::Err(format!(
            "{c} es lectura ECAP: POST /api/ai/ecap {{c,a}} o MCP edit_ecap, no un plan"
        )),
        "" => OpPlan::Err("op sin c (codigo); ver GET /api/ai/catalog".into()),
        otro => OpPlan::Err(format!("codigo desconocido: {otro}; ver GET /api/ai/catalog")),
    }
}

/// Plan normalizado compacto de un Command ya resuelto (ids
/// automáticos asignados incluidos: la IA ve exactamente qué entra).
fn cmd_norm(c: &str, cmd: &Command) -> Value {
    let a = match cmd {
        Command::AddTrack { id, kind } => json!({
            "id": id, "k": if *kind == TrackKind::Video { "v" } else { "a" },
        }),
        Command::Insert { track, clip } => json!({
            "t": track, "id": clip.id, "as": clip.asset_id, "s": clip.start_frame,
            "f": clip.frames, "ss": clip.source_start, "lk": clip.locked,
        }),
        Command::Remove { track, id } => json!({"t": track, "c": id, "cf": 1}),
        Command::Move { track, id, start_frame } => {
            json!({"t": track, "c": id, "s": start_frame})
        }
        Command::Trim { track, id, source_start, frames } => {
            json!({"t": track, "c": id, "ss": source_start, "f": frames})
        }
        Command::Split { track, id, at_frame, new_id } => {
            json!({"t": track, "c": id, "at": at_frame, "nid": new_id})
        }
        Command::Lock { track, id, locked } => json!({"t": track, "c": id, "lk": locked}),
        Command::RippleTrim { track, id, delta_frames } => {
            json!({"t": track, "c": id, "d": delta_frames})
        }
        Command::Roll { track, left, right, delta_frames } => {
            json!({"t": track, "l": left, "r": right, "d": delta_frames})
        }
        Command::Slip { track, id, delta_frames } => {
            json!({"t": track, "c": id, "d": delta_frames})
        }
        Command::Slide { track, left, id, right, delta_frames } => {
            json!({"t": track, "l": left, "c": id, "r": right, "d": delta_frames})
        }
        Command::SetParam { domain, target, name, value } => json!({
            "d": domain, "tgt": target, "n": name,
            "v": value.as_ref().map(param_json).unwrap_or(Value::Null),
        }),
        Command::RegisterAsset { asset } => json!({
            "as": asset.id, "path": asset.path.display().to_string(),
            "dur": asset.map.duration, "aud": asset.map.has_audio,
        }),
        Command::RemoveTrack { id } => json!({"t": id, "cf": 1}),
        Command::AddAsset { asset } => json!({
            "path": asset.path.display().to_string(), "id": asset.id,
            "dur": asset.map.duration, "has_audio": asset.map.has_audio,
        }),
        Command::Lift { start_frame, frames, tracks } => json!({
            "s": start_frame, "f": frames, "tr": tracks, "cf": 1,
        }),
        Command::Extract { start_frame, frames, tracks } => json!({
            "s": start_frame, "f": frames, "tr": tracks, "cf": 1,
        }),
    };
    json!({"c": c, "a": a})
}

/// Query `?since=3&ab=2` -> pares clave/valor sin decodificar
/// (solo se leen números; cualquier otra cosa se ignora).
fn query_u64(raw_path: &str, clave: &str) -> Option<u64> {
    let q = raw_path.split_once('?')?.1;
    q.split('&').find_map(|par| {
        let (k, v) = par.split_once('=')?;
        if k == clave { v.parse().ok() } else { None }
    })
}

fn pct_decode(t: &str) -> String {
    let b = t.as_bytes();
    let mut out: Vec<u8> = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(n) = u8::from_str_radix(&t[i + 1..i + 3], 16) {
                out.push(n);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query_str(raw_path: &str, clave: &str) -> Option<String> {
    let q = raw_path.split_once('?')?.1;
    q.split('&').find_map(|par| {
        let (k, v) = par.split_once('=')?;
        if k == clave && !v.is_empty() {
            Some(pct_decode(v))
        } else {
            None
        }
    })
}

// ----------------------------------------------------------------- HTTP

fn razon(code: u16) -> &'static str {
    match code {
        200 => "OK",
        204 => "No Content",
        409 => "Conflict",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        403 => "Forbidden",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        422 => "Unprocessable Entity",
        _ => "Error",
    }
}

fn escribir_respuesta(stream: &mut TcpStream, code: u16, ctype: &str, body: &[u8], con_cuerpo: bool) {
    let cabecera = format!(
        "HTTP/1.1 {code} {}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        razon(code),
        body.len()
    );
    let _ = stream.write_all(cabecera.as_bytes());
    if con_cuerpo {
        let _ = stream.write_all(body);
    }
    let _ = stream.flush();
}

/// Lee una petición HTTP/1.1 mínima con límites. Err = (código, motivo).
fn leer_peticion(stream: &mut TcpStream) -> Result<Option<(String, String, Vec<u8>)>, (u16, String)> {
    let mut buf: Vec<u8> = Vec::new();
    let mut trozo = [0u8; 4096];
    let fin_cabecera = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > MAX_HEADER {
            return Err((413, format!("cabecera supera {MAX_HEADER} bytes")));
        }
        let n = stream
            .read(&mut trozo)
            .map_err(|e| (400, format!("error leyendo la petición: {e}")))?;
        if n == 0 {
            if buf.is_empty() {
                return Ok(None);
            }
            return Err((400, "conexión cerrada a mitad de la cabecera".to_string()));
        }
        buf.extend_from_slice(&trozo[..n]);
    };
    let cabecera = String::from_utf8_lossy(&buf[..fin_cabecera]).into_owned();
    let mut lineas = cabecera.lines();
    let primera = lineas.next().unwrap_or_default();
    let mut partes = primera.split_whitespace();
    let method = partes.next().unwrap_or_default().to_string();
    let path = partes.next().unwrap_or_default().to_string();
    if method.is_empty() || !path.starts_with('/') {
        return Err((400, format!("línea de petición inválida: {primera}")));
    }
    let mut content_length: Option<usize> = None;
    let mut espera_continue = false;
    let mut host_ok = false;
    for linea in lineas {
        if let Some((k, v)) = linea.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "content-length" => {
                    content_length = Some(
                        v.trim()
                            .parse()
                            .map_err(|_| (400, "Content-Length inválido".to_string()))?,
                    );
                }
                "transfer-encoding" => {
                    return Err((400, "Transfer-Encoding no soportado; usa Content-Length".to_string()));
                }
                "expect" if v.trim().eq_ignore_ascii_case("100-continue") => {
                    espera_continue = true;
                }
                "host" => {
                    let h = v.trim().to_ascii_lowercase();
                    host_ok = h.starts_with("127.0.0.1") || h.starts_with("localhost") || h.starts_with("[::1]");
                }
                "origin" => {
                    let o = v.trim().to_ascii_lowercase();
                    if !(o.starts_with("http://127.0.0.1") || o.starts_with("http://localhost")) {
                        return Err((403, format!("Origin no autorizado: {o} (puente solo localhost)")));
                    }
                }
                _ => {}
            }
        }
    }
    if !host_ok {
        return Err((403, "Host no localhost: puente solo 127.0.0.1".to_string()));
    }
    let len = content_length.unwrap_or(0);
    if len > MAX_BODY {
        return Err((413, format!("cuerpo de {len} bytes supera el límite de {MAX_BODY}")));
    }
    if method == "POST" && content_length.is_none() {
        return Err((400, "POST sin Content-Length".to_string()));
    }
    if espera_continue {
        let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        let _ = stream.flush();
    }
    let mut body: Vec<u8> = buf[fin_cabecera..].to_vec();
    while body.len() < len {
        let n = stream
            .read(&mut trozo)
            .map_err(|e| (400, format!("error leyendo el cuerpo: {e}")))?;
        if n == 0 {
            return Err((400, "conexión cerrada a mitad del cuerpo".to_string()));
        }
        body.extend_from_slice(&trozo[..n]);
        if body.len() > MAX_BODY {
            return Err((413, format!("cuerpo supera el límite de {MAX_BODY} bytes")));
        }
    }
    body.truncate(len);
    Ok(Some((method, path, body)))
}

fn main() {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let session = match abrir_o_crear(&args.session) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("edit-puente: {e}");
            std::process::exit(1);
        }
    };
    let listener = match TcpListener::bind(("127.0.0.1", args.port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("edit-puente: no se pudo escuchar en 127.0.0.1:{}: {e}", args.port);
            std::process::exit(1);
        }
    };
    let puerto = listener.local_addr().map(|a| a.port()).unwrap_or(args.port);
    let mut puente = Puente::nuevo(
        session,
        args.session.clone(),
        args.shell.clone(),
        puerto,
    );
    puente.media_root = args.media_root.clone();
    puente.font_dir = resolver_font_dir(args.font_dir.clone());
    let st = puente.session.status();
    println!(
        "edit-puente escuchando en http://127.0.0.1:{puerto}/ (solo localhost)\n  \
         shell:   {}\n  sesión:  {} (rev {}, undo {}, redo {})\n  \
         API:     GET /api/health · GET /api/state · POST /api/intent\n  \
         proyecto: GET /api/project · POST /api/project/open|save · POST /api/media/register · GET /api/viewer?frame=N (PNG real)\n  \
         IA:      GET /api/ai/catalog · GET /api/ai/state?since=rev · POST /api/ai/plan · POST /api/ai/ecap · GET /api/ai/perception?lv=0..6 · POST /mcp",
        args.shell.display(),
        args.session.display(),
        st.revision,
        st.undo,
        st.redo
    );
    // Cierre limpio: el writer.lock de douno-session solo se libera al
    // soltar la Session; matar el proceso lo deja huérfano (y la
    // siguiente apertura se niega, con motivo). En terminal, escribir
    // «salir» o Ctrl-D cierra limpio y libera el lock.
    let parar = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        let parar = parar.clone();
        std::thread::spawn(move || {
            let mut linea = String::new();
            loop {
                linea.clear();
                match std::io::stdin().read_line(&mut linea) {
                    Ok(0) => break, // Ctrl-D
                    Ok(_) if matches!(linea.trim(), "salir" | "q" | "quit") => break,
                    Ok(_) => continue,
                    Err(_) => break,
                }
            }
            parar.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        println!("  parar:   escribe «salir» + Enter (o Ctrl-D) para cierre limpio");
    }
    // Secuencial a propósito: Session tiene un solo escritor (lock) y el
    // journal es lineal; atender de una en una mantiene rev/undo/redo
    // siempre coherentes sin locks extra.
    let _ = listener.set_nonblocking(true);
    while !parar.load(std::sync::atomic::Ordering::SeqCst) {
        let mut stream = match listener.accept() {
            Ok((s, _)) => s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(30));
                continue;
            }
            Err(e) => {
                eprintln!("edit-puente: error aceptando conexión: {e}");
                continue;
            }
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        match leer_peticion(&mut stream) {
            Ok(Some((method, path, body))) => {
                // HEAD = GET sin cuerpo.
                let es_head = method == "HEAD";
                let metodo = if es_head { "GET" } else { method.as_str() };
                let (code, ctype, resp) = puente.handle(metodo, &path, &body);
                escribir_respuesta(&mut stream, code, ctype, &resp, !es_head);
            }
            Ok(None) => {}
            Err((code, motivo)) => {
                let v = puente.error(motivo);
                let bytes = serde_json::to_vec(&v).unwrap_or_default();
                escribir_respuesta(&mut stream, code, "application/json; charset=utf-8", &bytes, true);
            }
        }
    }
    drop(puente); // libera el writer.lock
    println!("edit-puente: cierre limpio, writer.lock liberado");
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn raiz_temp(nombre: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "edit-puente-{nombre}-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn cola_viva_estado_cancelar_y_preset_invalido() {
        let (mut p, raiz) = puente_temp("cola-viva");
        // Sin cola: estado y cancelar declaran inactiva.
        let (code, _, body) = p.handle("GET", "/api/export/cola", b"");
        assert_eq!(code, 200);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["cola"]["activa"], false, "{v}");
        let (code, _, body) = p.handle("POST", "/api/export/cola/cancelar", b"{}");
        assert_eq!(code, 200);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["cola"]["activa"], false, "{v}");
        // Preset desconocido: abstiene antes de arrancar hilo.
        let (code, _, body) = p.handle("POST", "/api/export/cola",
            br#"{"cola":[{"out":"x.mp4","preset":"no_existe"}]}"#);
        assert_eq!(code, 400, "{}", String::from_utf8_lossy(&body));
        let (code, _, body) = p.handle("GET", "/api/export/cola", b"");
        assert_eq!(code, 200);
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["cola"]["activa"], false, "{v}");
        drop(p);
        let _ = std::fs::remove_dir_all(raiz);
    }

    fn puente_temp(nombre: &str) -> (Puente, PathBuf) {
        let raiz = raiz_temp(nombre);
        let shell = raiz.join("index.html");
        std::fs::write(&shell, "<!doctype html><title>shell de prueba</title>").unwrap();
        let session_dir = raiz.join("sesion");
        let session = abrir_o_crear(&session_dir).unwrap();
        (Puente::nuevo(session, session_dir, shell, 0), raiz)
    }

    fn post(p: &mut Puente, cuerpo: &str) -> (u16, Value) {
        let (code, _, bytes) = p.handle("POST", "/api/intent", cuerpo.as_bytes());
        (code, serde_json::from_slice(&bytes).unwrap())
    }

    fn b64_decode(t: &str) -> Vec<u8> {
        let val = |c: u8| -> u32 {
            match c {
                b'A'..=b'Z' => u32::from(c - b'A'),
                b'a'..=b'z' => u32::from(c - b'a') + 26,
                b'0'..=b'9' => u32::from(c - b'0') + 52,
                b'+' => 62,
                b'/' => 63,
                _ => 0,
            }
        };
        let b = t.as_bytes();
        let mut out = vec![];
        for c in b.chunks(4) {
            let n = (val(c[0]) << 18) | (val(c[1]) << 12) | (val(c[2]) << 6) | val(c[3]);
            out.push((n >> 16) as u8);
            if c[2] != b'=' { out.push((n >> 8) as u8); }
            if c[3] != b'=' { out.push(n as u8); }
        }
        out
    }

    fn get(p: &mut Puente, ruta: &str) -> (u16, Value) {
        let (code, _, bytes) = p.handle("GET", ruta, b"");
        (code, serde_json::from_slice(&bytes).unwrap())
    }

    #[test]
    fn demo_split_undo_redo_sobre_journal_real() {
        let (mut p, raiz) = puente_temp("split");
        let (code, salud) = get(&mut p, "/api/health");
        assert_eq!(code, 200);
        assert_eq!(salud["ok"], json!(true));
        assert_eq!(salud["rev"], json!(0));
        assert!(salud["latency_ms"].is_number());

        let (code, r) = post(
            &mut p,
            r#"{"kind":"edicion","label":"Cortar clip 101","op":{"type":"split","track":1,"id":101,"at_frame":450}}"#,
        );
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["ok"], json!(true));
        assert_eq!(r["applied"], json!(true));
        assert_eq!(r["rev"], json!(1));
        assert_eq!(r["undo"], json!(1));
        assert_eq!(r["redo"], json!(0));

        let (_, estado) = get(&mut p, "/api/state");
        assert_eq!(estado["proyecto"]["clips_total"], json!(4));
        assert_eq!(estado["status"]["head"].as_str().unwrap().len(), 64);

        let (_, r) = post(&mut p, r#"{"kind":"journal","label":"Deshacer","op":{"type":"undo"}}"#);
        assert_eq!(r["rev"], json!(2));
        assert_eq!(r["undo"], json!(0));
        assert_eq!(r["redo"], json!(1));
        let (_, estado) = get(&mut p, "/api/state");
        assert_eq!(estado["proyecto"]["clips_total"], json!(3));

        let (_, r) = post(&mut p, r#"{"kind":"journal","label":"Rehacer","op":{"type":"redo"}}"#);
        assert_eq!(r["rev"], json!(3));
        assert_eq!(r["undo"], json!(1));
        assert_eq!(r["redo"], json!(0));
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn add_track_auto_y_commands_crudos_del_motor() {
        let (mut p, raiz) = puente_temp("tracks");
        let (code, r) = post(
            &mut p,
            r#"{"kind":"edicion","label":"Añadir pista","op":{"type":"add_track","kind":"audio"}}"#,
        );
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["rev"], json!(1));
        // Command de douno-core tal cual (tag "op").
        let (code, r) = post(
            &mut p,
            r#"{"kind":"edicion","label":"Bloquear clip","commands":[{"op":"lock","track":1,"id":101,"locked":true}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["rev"], json!(2));
        let (_, estado) = get(&mut p, "/api/state");
        let tracks = estado["proyecto"]["tracks"].as_array().unwrap();
        assert_eq!(tracks.len(), 3);
        assert_eq!(tracks[2]["id"], json!(3));
        assert_eq!(tracks[2]["kind"], json!("audio"));
        assert_eq!(tracks[0]["clips"][0]["locked"], json!(true));
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn parametros_aplican_al_journal_y_superficie_abstiene() {
        let (mut p, raiz) = puente_temp("params");
        // Param color/audio/motion aplican vía SetParam (rev +1 c/u).
        for (cuerpo, clave) in [
            (r#"{"kind":"color","label":"Exposición +0.3","op":{"type":"param","domain":"color","name":"exposure","value":0.3,"target":"clip:101"}}"#, "color|clip:101|exposure"),
            (r#"{"kind":"audio","label":"Fader diálogo","op":{"type":"param","domain":"audio","name":"gain_db","value":-6.0,"target":"bus:A1"}}"#, "audio|bus:A1|gain_db"),
            (r#"{"kind":"motion","label":"Opacidad título","op":{"type":"param","domain":"motion","name":"opacity","value":0.8}}"#, "motion|proyecto|opacity"),
            (r#"{"kind":"exportacion","label":"Preset","op":{"type":"param","domain":"exportacion","name":"preset","value":"web-1080"}}"#, "export|proyecto|preset"),
        ] {
            let (code, r) = post(&mut p, cuerpo);
            assert_eq!(code, 200, "{r}");
            assert_eq!(r["ok"], json!(true), "{r}");
            assert_eq!(r["applied"], json!(true), "{r}");
            assert_eq!(r["param"], json!(clave), "{r}");
        }
        let (_, estado) = get(&mut p, "/api/state");
        assert_eq!(estado["rev"], json!(4));
        assert_eq!(estado["proyecto"]["params"]["color|clip:101|exposure"], json!(0.3));
        assert_eq!(estado["proyecto"]["params"]["export|proyecto|preset"], json!("web-1080"));
        // Fuera de rango: el motor rechaza, sin revisión nueva.
        let (code, r) = post(&mut p, r#"{"kind":"color","label":"EV imposible","op":{"type":"param","domain":"color","name":"exposure","value":99}}"#);
        assert_eq!(code, 422, "{r}");
        assert_eq!(r["rev"], json!(4));
        // value null borra el parámetro, journalado.
        let (_, r) = post(&mut p, r#"{"kind":"motion","label":"Quitar opacidad","op":{"type":"param","domain":"motion","name":"opacity","value":null}}"#);
        assert_eq!(r["applied"], json!(true), "{r}");
        let (_, estado) = get(&mut p, "/api/state");
        assert!(estado["proyecto"]["params"].get("motion|proyecto|opacity").is_none());
        // Undo exacto restaura el parámetro borrado.
        post(&mut p, r#"{"kind":"journal","label":"Deshacer","op":{"type":"undo"}}"#);
        let (_, estado) = get(&mut p, "/api/state");
        assert_eq!(estado["proyecto"]["params"]["motion|proyecto|opacity"], json!(0.8));
        // Superficie y kind sin op siguen absteniendo sin tocar rev.
        let rev = estado["rev"].clone();
        for cuerpo in [
            r#"{"kind":"color","label":"Rueda Lift"}"#,
            r#"{"kind":"workspace","label":"Workspace Color"}"#,
        ] {
            let (code, r) = post(&mut p, cuerpo);
            assert_eq!(code, 200, "{r}");
            assert_eq!(r["abstained"], json!(true), "{r}");
            assert_eq!(r["rev"], rev, "{r}");
        }
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn rechazos_del_motor_y_de_forma_no_publican_revision() {
        let (mut p, raiz) = puente_temp("rechazos");
        // Split fuera del interior del clip: el motor rechaza.
        let (code, r) = post(
            &mut p,
            r#"{"kind":"edicion","label":"Corte imposible","op":{"type":"split","track":1,"id":101,"at_frame":900}}"#,
        );
        assert_eq!(code, 422, "{r}");
        assert_eq!(r["ok"], json!(false));
        assert_eq!(r["rev"], json!(0));
        // Undo sin historia.
        let (code, r) = post(&mut p, r#"{"kind":"journal","label":"Deshacer","op":{"type":"undo"}}"#);
        assert_eq!(code, 422, "{r}");
        assert_eq!(r["rev"], json!(0));
        // JSON mal formado, ambiguo y ruta desconocida.
        let (code, _) = post(&mut p, "{no es json");
        assert_eq!(code, 400);
        let (code, _) = post(
            &mut p,
            r#"{"kind":"x","label":"y","op":{"type":"undo"},"commands":[{"op":"add_track","id":9,"kind":"video"}]}"#,
        );
        assert_eq!(code, 400);
        let (code, _) = get(&mut p, "/api/nope");
        assert_eq!(code, 404);
        let (code, _, _) = p.handle("DELETE", "/api/state", b"");
        assert_eq!(code, 405);
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn sirve_shell_y_reabre_la_sesion_con_su_journal() {
        let (mut p, raiz) = puente_temp("reabrir");
        let (code, ctype, bytes) = p.handle("GET", "/?ws=color&space=douno", b"");
        assert_eq!(code, 200);
        assert!(ctype.starts_with("text/html"));
        assert!(String::from_utf8_lossy(&bytes).contains("shell de prueba"));

        post(
            &mut p,
            r#"{"kind":"edicion","label":"Cortar","op":{"type":"split","track":1,"id":101,"at_frame":300}}"#,
        );
        post(&mut p, r#"{"kind":"journal","label":"Deshacer","op":{"type":"undo"}}"#);
        let session_dir = p.session_dir.clone();
        let shell = p.shell.clone();
        drop(p); // libera el writer lock

        // Reabrir: el journal persiste (rev 2, redo disponible); las
        // notas de abstención eran de memoria y no fingen persistir.
        let mut p2 = Puente::nuevo(
            abrir_o_crear(&session_dir).unwrap(),
            session_dir,
            shell,
            0,
        );
        let (_, estado) = get(&mut p2, "/api/state");
        assert_eq!(estado["rev"], json!(2));
        assert_eq!(estado["redo"], json!(1));
        assert_eq!(estado["proyecto"]["clips_total"], json!(3));
        assert_eq!(estado["abstenciones"].as_array().unwrap().len(), 0);
        drop(p2);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    // ------------------------------------------------ tests IA/MCP

    fn post_ruta(p: &mut Puente, ruta: &str, cuerpo: &str) -> (u16, Value) {
        let (code, _, bytes) = p.handle("POST", ruta, cuerpo.as_bytes());
        let v = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (code, v)
    }

    #[test]
    fn paridad_puente_contrato_unico() {
        // Matriz de paridad (apartado 11): todo codigo ejecutable
        // del puente esta en el contrato unico con puente=aplica|lee
        // y viceversa (project.status/catalog se sirven como tools
        // edit_state/edit_catalog, no como codigos de plan).
        use std::collections::BTreeSet;
        let ejecutables: BTreeSet<&str> = CATALOGO.iter().map(|o| o.0)
            .chain(ECAP.iter().map(|o| o.0)).collect();
        // Fase5: ops tipadas ya ejecutables en el puente cuyo
        // contrato (mcp_contract.rs) actualiza la integracion
        // central sobre fase4 (docs/FASE5-INTEGRACION.md). La
        // excepcion es exacta: si el contrato ya las declara
        // aplica, este test obliga a retirarla.
        const PENDIENTES_CONTRATO_FASE5: &[&str] = &[
            "co.version", "co.timeline", "au.mix", "mo.motion", "mo.title",
            "fx.prim", "vx.matte", "d3.scene", "ed.replace", "ed.subclip",
        ];
        for codigo in PENDIENTES_CONTRATO_FASE5 {
            assert!(ejecutables.contains(codigo), "{codigo} pendiente sin ejecutar");
            assert_eq!(douno_core::mcp_contract::op_spec(codigo).unwrap().puente, "-",
                "{codigo} ya esta en el contrato: retira la excepcion fase5");
        }
        let contrato: BTreeSet<&str> = douno_core::mcp_contract::OPS.iter()
            .filter(|o| o.puente != "-")
            .map(|o| o.code)
            .filter(|c| !c.starts_with("project."))
            .chain(PENDIENTES_CONTRATO_FASE5.iter().copied())
            .collect();
        assert_eq!(ejecutables, contrato,
            "puente y contrato unico divergen sin declarar");
        for o in CATALOGO {
            if PENDIENTES_CONTRATO_FASE5.contains(&o.0) { continue; }
            let spec = douno_core::mcp_contract::op_spec(o.0).unwrap();
            assert_eq!(spec.puente, o.8, "{} estado puente != contrato", o.0);
        }
        for o in ECAP {
            let spec = douno_core::mcp_contract::op_spec(o.0).unwrap();
            assert_eq!(spec.puente, o.2, "{} estado ECAP != contrato", o.0);
        }
    }

    #[test]
    fn ia_catalogo_compacto_codigos_unicos_y_abstenciones_marcadas() {
        let (mut p, raiz) = puente_temp("ia-catalogo");
        let (code, cat) = get(&mut p, "/api/ai/catalog");
        assert_eq!(code, 200);
        assert_eq!(cat["v"], json!(1));
        let ops = cat["ops"].as_array().unwrap();
        assert_eq!(ops.len(), 43); // +ir.sistema (IR creativa fase4)
        let mut codigos: Vec<&str> = ops.iter().map(|o| o["c"].as_str().unwrap()).collect();
        codigos.sort_unstable();
        codigos.dedup();
        assert_eq!(codigos.len(), ops.len(), "códigos únicos");
        for esperado in ["ed.split", "ed.rm", "jr.undo", "co.adj", "ex.out", "ed.dup", "ed.mark", "ed.trans", "ed.speed", "ed.sel", "fx.add", "fx.byp", "mo.kf", "mo.layer", "sub.cue", "au.bus", "vx.node", "d3.obj", "ed.trk-", "ed.rename", "au.trk", "ed.import", "ed.lift", "ed.extract", "org.tag", "org.save", "au.voice", "ir.sistema"] {
            assert!(codigos.contains(&esperado), "falta {esperado}");
        }
        for o in ops {
            for campo in ["c", "d", "i", "a", "pre", "ef", "rv", "tk", "st", "syn"] {
                assert!(o.get(campo).is_some(), "{} sin {campo}", o["c"]);
            }
            if o["st"] == json!("abst") {
                assert!(o.get("why").is_some(), "{o}");
            }
            if ["co.adj", "au.adj", "mo.adj", "vx.adj", "d3.adj", "ex.out"]
                .contains(&o["c"].as_str().unwrap())
            {
                assert_eq!(o["st"], json!("aplica"), "param aplica: {o}");
                assert_eq!(o["rv"], json!(1), "{o}");
            }
        }
        // ECAP: familias completas como códigos compactos + dim22.
        let ecap = cat["ecap"].as_array().unwrap();
        let ecod: Vec<&str> = ecap.iter().map(|e| e[0].as_str().unwrap()).collect();
        for fam in ["research.", "ref.", "intent.", "perception.", "sem.", "plan.", "org.",
                    "cap.", "mem.", "exec.", "eval.", "rev.", "budget."] {
            assert!(ecod.iter().any(|c| c.starts_with(fam)), "falta familia {fam}");
        }
        assert!(ecap.iter().any(|e| e[0] == json!("research.query") && e[2] == json!("lee")));
        assert!(ecap.iter().any(|e| e[0] == json!("rev.delta") && e[2] == json!("aplica")));
        let ndim: usize = cat["dim22"].as_array().unwrap().iter()
            .map(|g| g[1].as_str().unwrap().split(',').count()).sum();
        assert_eq!(ndim, 22, "dim22 debe sumar 22");
        assert!(cat["q"].as_str().unwrap().contains("wiI+wrR+wnN+weE+wtT-wcC"));
        // Medición honesta presente y coherente con el tamaño real.
        let bytes = serde_json::to_vec(&cat).unwrap().len();
        let medido = cat["m"]["b"].as_u64().unwrap() as usize;
        assert!(medido.abs_diff(bytes) <= 32, "m.b={medido} real~{bytes} (m.b excluye latency_ms del transporte)");
        assert_eq!(cat["m"]["tk"].as_u64().unwrap(), (medido as u64).div_ceil(4));
        assert!(cat["m"]["ref_b"].as_u64().unwrap() > 0);
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn ia_estado_compacto_y_delta_since() {
        let (mut p, raiz) = puente_temp("ia-delta");
        let (code, st) = get(&mut p, "/api/ai/state");
        assert_eq!(code, 200);
        assert_eq!(st["r"], json!(0));
        assert_eq!(st["sel"], Value::Null, "selección desconocida, no fingida");
        assert_eq!(st["tr"][0][2][0], json!([101, 0, 0, 900, 0, 0]));
        assert!(st["m"]["b"].as_u64().unwrap() < st["m"]["ref_b"].as_u64().unwrap(),
            "compacto < verboso: {st}");

        post(&mut p, r#"{"kind":"edicion","label":"Cortar","op":{"type":"split","track":1,"id":101,"at_frame":450}}"#);
        // Delta desde 0: clip 101 cambiado + clip nuevo, sin snapshot entero.
        let (code, d) = get(&mut p, "/api/ai/state?since=0");
        assert_eq!(code, 200);
        assert_eq!(d["delta"], json!(1));
        assert_eq!(d["r"], json!(1));
        let ch = d["ch"].as_array().unwrap();
        assert!(ch.iter().any(|e| e[0] == json!("c~") && e[2][0] == json!(101)), "{d}");
        assert!(ch.iter().any(|e| e[0] == json!("c+") && e[2][0] == json!(202)), "{d}");
        assert!(d.get("tr").is_none(), "delta no trae tracks enteros");
        // since == rev actual: delta vacío.
        let (_, d) = get(&mut p, "/api/ai/state?since=1");
        assert_eq!(d["delta"], json!(1));
        assert_eq!(d["ch"].as_array().unwrap().len(), 0);
        // since futura: 409 con snapshot.
        let (code, d) = get(&mut p, "/api/ai/state?since=99");
        assert_eq!(code, 409);
        assert_eq!(d["e"], json!("since_futuro"));
        // Delta histórico no retenido: declarado, snapshot compacto.
        p.historial.retain(|(r, _)| *r == 1);
        let (code, d) = get(&mut p, "/api/ai/state?since=0");
        assert_eq!(code, 200);
        assert_eq!(d["delta"], json!(0));
        assert_eq!(d["snap"], json!(1));
        assert!(d["why"].as_str().unwrap().contains("no delta fingido"), "{d}");
        assert!(d["tr"].is_array());
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn delta_compacto_reversible_completo_e_idempotente() {
        // Viejo/nuevo a mano cubriendo TODAS las entradas del diff:
        // pf/as/ctx/meta/sel, tr+/tr-/tr~, c+/c-/c~, pm+/pm~/pm-
        // (hasta vaciar pm en el camino de vuelta), trord/cord/pmord.
        let mut viejo = json!({"v":1,"ok":1,"r":3,"h":"aaaaaaaa","u":1,"rd":0,
            "pf":[1920,1080,30,1],"sel":null,"as":["a1","a2"],
            "tr":[[1,"v",[[101,0,0,90,0,0],[102,1,90,90,0,1]]],
                  [2,"a",[[201,1,0,180,0,0]]],
                  [3,"a",[]]],
            "abn":2,"ctx":null,"meta":"antes",
            "pm":[["color|proyecto|exposure",0.0],["intent|proyecto|meta","antes"]]});
        viejo["sh"] = json!(hash_estado(&viejo));
        let mut nuevo = json!({"v":1,"ok":1,"r":5,"h":"bbbbbbbb","u":2,"rd":1,
            "pf":[1280,720,30,1],"sel":102,"as":["a2","a1","a3"],
            "tr":[[2,"v",[[202,2,0,60,0,0],[201,1,60,120,0,0]]],
                  [1,"v",[[102,1,90,45,10,0],[103,2,135,45,0,0]]],
                  [4,"a",[[401,2,0,180,0,0]]]],
            "abn":4,"ctx":{"ws":"color"},"meta":"despues",
            "pm":[["intent|proyecto|meta","despues"],
                  ["audio|proyecto|gain_db",-3.0]]});
        nuevo["sh"] = json!(hash_estado(&nuevo));
        let delta = json!({"r":5,"h":"bbbbbbbb","u":2,"rd":1,"abn":4,
                           "sh":nuevo["sh"],"ch":diff_compacto(&viejo,&nuevo)});
        let reconstruido = aplicar_delta_compacto(&viejo, &delta).unwrap();
        assert_eq!(reconstruido, nuevo, "delta no reconstruye exacto: {delta}");
        assert_eq!(reconstruido["sh"], delta["sh"]);
        // Idempotente: aplicar otra vez no mueve nada.
        assert_eq!(aplicar_delta_compacto(&reconstruido, &delta).unwrap(), nuevo);
        // Camino de vuelta: pm se vacia y la clave desaparece.
        let mut sin_pm = nuevo.clone();
        sin_pm.as_object_mut().unwrap().remove("pm");
        sin_pm["r"] = json!(6);
        sin_pm["sh"] = json!(hash_estado(&sin_pm));
        let delta2 = json!({"r":6,"h":sin_pm["h"],"u":2,"rd":1,"abn":4,
                            "sh":sin_pm["sh"],"ch":diff_compacto(&nuevo,&sin_pm)});
        let vuelta = aplicar_delta_compacto(&nuevo, &delta2).unwrap();
        assert_eq!(vuelta, sin_pm);
        assert!(vuelta.get("pm").is_none());
        // Delta que no encaja con la base: None, no adivinanza.
        let ajeno = json!({"r":9,"ch":[["c+",99,[1,0,0,1,0,0]]]});
        assert!(aplicar_delta_compacto(&viejo, &ajeno).is_none());
        let orden_ajeno = json!({"r":9,"ch":[["trord",[1,2,99]]]});
        assert!(aplicar_delta_compacto(&viejo, &orden_ajeno).is_none());
    }

    #[test]
    fn ia_delta_since_aplicable_verificado_con_sh() {
        let (mut p, raiz) = puente_temp("ia-delta-sh");
        let (_, st0) = get(&mut p, "/api/ai/state");
        assert_eq!(st0["sh"].as_str().unwrap().len(), 16);
        assert_eq!(st0["sh"], json!(hash_estado(&st0)));
        post(&mut p, r#"{"kind":"edicion","label":"Cortar","op":{"type":"split","track":1,"id":101,"at_frame":450}}"#);
        let (code, d) = get(&mut p, "/api/ai/state?since=0&ab=0");
        assert_eq!(code, 200);
        assert_eq!(d["delta"], json!(1));
        let reconstruido = aplicar_delta_compacto(&st0, &d).unwrap();
        let (_, st1) = get(&mut p, "/api/ai/state");
        let mut esperado = st1.clone();
        for k in ["m", "ab", "snap", "delta", "latency_ms"] {
            esperado.as_object_mut().unwrap().remove(k);
        }
        assert_eq!(reconstruido, esperado);
        assert_eq!(d["sh"], st1["sh"]);
        // Sondeo sin cambio: delta vacio, mucho menor que snapshot.
        let (_, vacio) = get(&mut p, "/api/ai/state?since=1");
        assert_eq!(vacio["ch"].as_array().unwrap().len(), 0);
        assert!(vacio["m"]["b"].as_u64().unwrap() < st1["m"]["b"].as_u64().unwrap(),
            "delta vacio {vacio} no es menor que snapshot {st1}");
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn cache_evidencias_sha256_persistente_entre_sesiones() {
        let (mut p, raiz) = puente_temp("ev-cache");
        let session_dir = p.session_dir.clone();
        let shell = p.shell.clone();
        // Primera vez: miss, payload + ev=[sha,bytes,0,r_ev].
        let (code, r1) = post_ruta(&mut p, "/api/ai/ecap",
            r#"{"c":"ref.get","a":{}}"#);
        assert_eq!(code, 200, "{r1}");
        let ev = r1["ev"].as_array().unwrap().clone();
        let sha = ev[0].as_str().unwrap().to_string();
        assert_eq!(sha.len(), 64);
        assert_eq!(ev[2], json!(0), "primera vez miss: {r1}");
        assert!(r1.get("firmas").is_some());
        assert!(session_dir.join("evidencias").join(format!("{sha}.json")).is_file());
        assert!(session_dir.join("evidencias/indice.json").is_file());
        // El cliente declara have=sha16: no se reenvia el payload.
        let cuerpo = format!(r#"{{"c":"ref.get","a":{{"have":["{}"]}}}}"#, &sha[..16]);
        let (code, r2) = post_ruta(&mut p, "/api/ai/ecap", &cuerpo);
        assert_eq!(code, 200, "{r2}");
        assert_eq!(r2["omitido"], json!(1));
        assert_eq!(r2["ev"][2], json!(2));
        assert!(r2.get("firmas").is_none(), "have no reenvia: {r2}");
        // Sin have: servida de cache sin recalcular (cache=1).
        let (_, r3) = post_ruta(&mut p, "/api/ai/ecap", r#"{"c":"ref.get","a":{}}"#);
        assert_eq!(r3["ev"][2], json!(1), "{r3}");
        assert_eq!(r3["firmas"], r1["firmas"]);
        // Percepcion por HTTP tambien cachea y omite con have.
        let (_, perc1) = get(&mut p, "/api/ai/perception?lv=1");
        let sha_perc = perc1["ev"][0].as_str().unwrap().to_string();
        assert_eq!(perc1["ev"][2], json!(0), "{perc1}");
        let (_, perc2) = get(&mut p,
            &format!("/api/ai/perception?lv=1&have={}", &sha_perc[..16]));
        assert_eq!(perc2["omitido"], json!(1), "{perc2}");
        drop(p);
        // Reinicio del puente (otra sesion): indice+payloads
        // persisten; have sigue omitiendo y ev_sha recupera.
        let session = abrir_o_crear(&session_dir).unwrap();
        let mut p2 = Puente::nuevo(session, session_dir.clone(), shell, 0);
        let (code, r4) = post_ruta(&mut p2, "/api/ai/ecap", &cuerpo);
        assert_eq!(code, 200, "{r4}");
        assert_eq!(r4["omitido"], json!(1), "have tras reinicio: {r4}");
        let cuerpo_ev = format!(r#"{{"c":"ref.get","a":{{"ev_sha":"{sha}"}}}}"#);
        let (code, r5) = post_ruta(&mut p2, "/api/ai/ecap", &cuerpo_ev);
        assert_eq!(code, 200, "{r5}");
        assert_eq!(r5["firmas"], r1["firmas"]);
        assert_eq!(r5["ev"][2], json!(1));
        // Stats en budget: hits/hits_cliente/misses contados.
        let (_, b) = get(&mut p2, "/api/ai/budget");
        let stats = b["ev_cache"].as_array().unwrap();
        assert!(stats[0].as_u64().unwrap() >= 2, "entradas: {b}");
        assert!(stats[2].as_u64().unwrap() >= 3, "hits_cliente: {b}");
        assert!(stats[4].as_u64().unwrap() > 0, "bytes_omitidos: {b}");
        // Corrupcion: el payload que no verifica su sha no se
        // sirve; ev_sha abstiene nombrado y pedir sin ev_sha
        // recalcula y repara (cache=3).
        let ruta = session_dir.join("evidencias").join(format!("{sha}.json"));
        std::fs::write(&ruta, b"{\"firmas\":\"falsas\"}").unwrap();
        let (code, r6) = post_ruta(&mut p2, "/api/ai/ecap", &cuerpo_ev);
        assert_eq!(code, 404, "{r6}");
        assert!(r6["e"].as_str().unwrap().contains("corrupta"), "{r6}");
        let (code, r7) = post_ruta(&mut p2, "/api/ai/ecap", r#"{"c":"ref.get","a":{}}"#);
        assert_eq!(code, 200, "{r7}");
        assert_eq!(r7["firmas"], r1["firmas"], "reparada recalculando: {r7}");
        assert_eq!(r7["ev"][2], json!(3), "reparada declarada: {r7}");
        // ev_sha desconocido: abstencion nombrada, no invento.
        let (code, r8) = post_ruta(&mut p2, "/api/ai/ecap",
            r#"{"c":"ref.get","a":{"ev_sha":"0000000000000000"}}"#);
        assert_eq!(code, 404, "{r8}");
        drop(p2);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn ia_plan_dry_run_no_cambia_rev_ni_registra_abstencion() {
        let (mut p, raiz) = puente_temp("ia-dry");
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"goal":"cortar y bloquear","base_rev":0,"dry_run":true,"ops":[
                {"c":"ed.split","a":{"t":1,"c":101,"at":450,"nid":102}},
                {"c":"ed.lock","a":{"t":1,"c":102,"lk":true}},
                {"c":"co.adj","a":{"n":"exposure","v":0.3}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["dry"], json!(1));
        assert_eq!(r["applied"], json!(0));
        assert_eq!(r["r"], json!(0), "dry_run no journala");
        assert_eq!(r["res"][0]["st"], json!("ok"));
        assert_eq!(r["res"][1]["st"], json!("ok"), "lock sobre clip creado en el plan");
        assert_eq!(r["res"][2]["st"], json!("ok"), "co.adj aplica (en seco no journala)");
        assert_eq!(r["n"][0]["a"]["nid"], json!(102), "plan normalizado");
        assert!(r["m"]["plan_tk"].as_u64().unwrap() > 0);
        assert!(r["m"]["req_tk"].as_u64().unwrap() > 0);
        let (_, st) = get(&mut p, "/api/ai/state");
        assert_eq!(st["r"], json!(0));
        assert_eq!(st["abn"], json!(0), "dry_run sin efectos ni en notas");
        assert!(st.get("pm").is_none(), "dry_run no deja params: {st}");
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn ia_plan_compuesto_aplica_en_una_sola_revision() {
        let (mut p, raiz) = puente_temp("ia-apply");
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":0,"ops":[
                {"c":"ed.split","a":{"t":1,"c":101,"at":450}},
                {"c":"ed.lock","a":{"t":1,"c":103,"lk":true}},
                {"c":"ed.trk+","a":{"k":"a"}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["applied"], json!(1));
        assert_eq!(r["r"], json!(1), "3 ops ed.* = 1 revisión (Session::edit)");
        assert_eq!(r["rev_delta"], json!(1));
        assert_eq!(r["n"][0]["a"]["nid"], json!(202), "id automático normalizado");
        assert_eq!(r["n"][2]["a"]["id"], json!(3));
        assert!(!r["ch"].as_array().unwrap().is_empty(), "delta del plan");
        // jr.* mezclado con ed.* no es atómico: error por op, nada aplica.
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":1,"ops":[{"c":"jr.undo","a":{}},{"c":"ed.lock","a":{"t":1,"c":101,"lk":true}}]}"#,
        );
        assert_eq!(code, 422, "{r}");
        assert_eq!(r["res"][0]["st"], json!("err"));
        assert_eq!(r["r"], json!(1));
        // jr.undo solo sí aplica como su propio commit.
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":1,"ops":[{"c":"jr.undo","a":{}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["r"], json!(2));
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn ia_plan_base_rev_obsoleta_409_con_delta() {
        let (mut p, raiz) = puente_temp("ia-409");
        post(&mut p, r#"{"kind":"edicion","label":"Cortar","op":{"type":"split","track":1,"id":101,"at_frame":450}}"#);
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":0,"ops":[{"c":"ed.lock","a":{"t":1,"c":101,"lk":true}}]}"#,
        );
        assert_eq!(code, 409, "{r}");
        assert_eq!(r["e"], json!("base_rev_obsoleta"));
        assert_eq!(r["r"], json!(1));
        assert_eq!(r["delta"]["delta"], json!(1));
        assert!(!r["delta"]["ch"].as_array().unwrap().is_empty());
        assert_eq!(r["applied"], json!(0));
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn ia_plan_abstencion_no_aplica_parcial_salvo_explicito() {
        let (mut p, raiz) = puente_temp("ia-parcial");
        let plan = r#"{"base_rev":0,"ops":[
            {"c":"ed.split","a":{"t":1,"c":101,"at":450}},
            {"c":"research.query","a":{"q":"tendencias 2027"}}]}"#;
        let (code, r) = post_ruta(&mut p, "/api/ai/plan", plan);
        assert_eq!(code, 422, "{r}");
        assert_eq!(r["applied"], json!(0));
        assert_eq!(r["res"][1]["st"], json!("err"), "lectura en plan = error, no abstencion: {r}");
        let (_, st) = get(&mut p, "/api/ai/state");
        assert_eq!(st["r"], json!(0), "sin parcial silencioso: split tampoco entró");
        assert_eq!(st["abn"], json!(0), "sin abstencion: research.query ya lee memoria");
        // Con allow_partial explícito aplica solo lo aplicable y lo declara.
        let plan_parcial = r#"{"base_rev":0,"allow_partial":true,"ops":[
            {"c":"ed.split","a":{"t":1,"c":101,"at":450}},
            {"c":"research.query","a":{"q":"tendencias 2027"}}]}"#;
        let (code, r) = post_ruta(&mut p, "/api/ai/plan", plan_parcial);
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["applied"], json!(1));
        assert_eq!(r["partial"], json!(1));
        assert_eq!(r["skipped"], json!([1]));
        assert_eq!(r["r"], json!(1));
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn ia_remove_sin_confirm_abstiene_y_con_confirm_aplica() {
        let (mut p, raiz) = puente_temp("ia-rm");
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":0,"ops":[{"c":"ed.rm","a":{"t":1,"c":103}}]}"#,
        );
        assert_eq!(code, 422, "{r}");
        assert_eq!(r["res"][0]["st"], json!("abst"));
        assert!(r["res"][0]["e"].as_str().unwrap().contains("confirm"), "{r}");
        assert_eq!(r["r"], json!(0), "sin confirmación no se borra nada");
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":0,"confirm":true,"ops":[{"c":"ed.rm","a":{"t":1,"c":103}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["applied"], json!(1));
        assert_eq!(r["r"], json!(1));
        assert!(r["ch"].as_array().unwrap().iter().any(|e| e[0] == json!("c-")), "{r}");
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    fn mcp_valor(r: &Value) -> Value {
        serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    #[test]
    fn mcp_manifest_tools_list_y_call() {
        let (mut p, raiz) = puente_temp("mcp");
        let (code, man) = get(&mut p, "/api/mcp/manifest");
        assert_eq!(code, 200);
        assert_eq!(man["tools"].as_array().unwrap().len(), 5);

        let (code, r) = post_ruta(
            &mut p, "/mcp",
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
        );
        assert_eq!(code, 200);
        let nombres: Vec<&str> = r["result"]["tools"].as_array().unwrap()
            .iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(nombres, ["edit_catalog", "edit_state", "edit_plan", "edit_apply", "edit_ecap"]);

        let (_, r) = post_ruta(
            &mut p, "/mcp",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"edit_state","arguments":{}}}"#,
        );
        assert_eq!(r["result"]["isError"], json!(false), "{r}");
        assert_eq!(mcp_valor(&r)["r"], json!(0));

        // edit_plan = dry-run forzado aunque no se pida.
        let (_, r) = post_ruta(
            &mut p, "/mcp",
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"edit_plan","arguments":{"base_rev":0,"ops":[{"c":"ed.split","a":{"t":1,"c":101,"at":450}}]}}}"#,
        );
        assert_eq!(mcp_valor(&r)["dry"], json!(1), "{r}");
        assert_eq!(mcp_valor(&r)["r"], json!(0));

        // edit_apply con param vx.adj aplica atómico en 1 rev.
        let (_, r) = post_ruta(
            &mut p, "/mcp",
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"edit_apply","arguments":{"base_rev":0,"ops":[{"c":"ed.split","a":{"t":1,"c":101,"at":450}},{"c":"vx.adj","a":{"n":"blur","v":5,"tgt":"clip:101"}}]}}}"#,
        );
        assert_eq!(r["result"]["isError"], json!(false), "{r}");
        assert_eq!(mcp_valor(&r)["applied"], json!(1));
        assert_eq!(mcp_valor(&r)["r"], json!(1));
        assert_eq!(mcp_valor(&r)["used"]["pm"], json!(["vfx|clip:101|blur"]));

        // edit_ecap: intent.set journala meta; perception.get lee.
        let (_, r) = post_ruta(
            &mut p, "/mcp",
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"edit_ecap","arguments":{"c":"intent.set","base_rev":1,"a":{"meta":"fiesta calida 60s"}}}}"#,
        );
        assert_eq!(r["result"]["isError"], json!(false), "{r}");
        assert_eq!(mcp_valor(&r)["r"], json!(2));
        let (_, r) = post_ruta(
            &mut p, "/mcp",
            r#"{"jsonrpc":"2.0","id":55,"method":"tools/call","params":{"name":"edit_ecap","arguments":{"c":"perception.get","a":{"lv":1}}}}"#,
        );
        assert_eq!(mcp_valor(&r)["lv"], json!(1), "{r}");
        assert_eq!(mcp_valor(&r)["cortes_f"], json!([450, 900]));

        // Errores JSON-RPC claros + notificación sin respuesta.
        let (_, r) = post_ruta(&mut p, "/mcp", r#"{"jsonrpc":"2.0","id":6,"method":"nope"}"#);
        assert_eq!(r["error"]["code"], json!(-32601));
        let (_, r) = post_ruta(
            &mut p, "/mcp",
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"nope","arguments":{}}}"#,
        );
        assert_eq!(r["error"]["code"], json!(-32602));
        let (code, r) = post_ruta(&mut p, "/mcp", "{roto");
        assert_eq!(code, 200);
        assert_eq!(r["error"]["code"], json!(-32700));
        let (code, _, bytes) = p.handle(
            "POST", "/mcp",
            br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        );
        assert_eq!(code, 204);
        assert!(bytes.is_empty());
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    // ------------------------------------------------ tests ECAP

    fn ecap(p: &mut Puente, cuerpo: &str) -> (u16, Value) {
        post_ruta(p, "/api/ai/ecap", cuerpo)
    }

    #[test]
    fn ia_plan_param_atomico_used_delta_y_undo() {
        let (mut p, raiz) = puente_temp("ia-param");
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":0,"goal":"color+audio","ops":[
                {"c":"ed.split","a":{"t":1,"c":101,"at":450}},
                {"c":"co.adj","a":{"n":"exposure","v":0.3,"tgt":"clip:101"}},
                {"c":"au.adj","a":{"n":"gain_db","v":-6,"tgt":"bus:voz"}},
                {"c":"ex.out","a":{"n":"preset","v":"web-1080"}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["r"], json!(1), "ed+params en 1 revision");
        assert_eq!(r["used"]["pm"], json!([
            "color|clip:101|exposure", "audio|bus:voz|gain_db", "export|proyecto|preset"]));
        assert!(r["used"]["cl"].as_array().unwrap().contains(&json!(101)));
        assert!(r["ch"].as_array().unwrap().iter()
            .any(|e| e[0] == json!("pm+") && e[1] == json!("color|clip:101|exposure")), "{r}");
        let (_, st) = get(&mut p, "/api/ai/state");
        assert!(st["pm"].as_array().unwrap().len() == 3, "{st}");
        let (_, d) = get(&mut p, "/api/ai/state?since=0");
        assert!(d["ch"].as_array().unwrap().iter().filter(|e| e[0] == json!("pm+")).count() == 3);
        // Undo del lote quita también los params.
        let (code, r) = post_ruta(&mut p, "/api/ai/plan",
            r#"{"base_rev":1,"ops":[{"c":"jr.undo","a":{}}]}"#);
        assert_eq!(code, 200, "{r}");
        let (_, st) = get(&mut p, "/api/ai/state");
        assert!(st.get("pm").is_none(), "undo exacto de params: {st}");
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn ecap_intencion_memorias_rev_delta_protegidos_y_persistencia() {
        let (mut p, raiz) = puente_temp("ecap-intent");
        // Mutación sin base_rev / obsoleta: rechazo claro.
        let (code, _) = ecap(&mut p, r#"{"c":"intent.set","a":{"meta":"x"}}"#);
        assert_eq!(code, 400);
        let (code, r) = ecap(&mut p,
            r#"{"c":"intent.set","base_rev":0,"a":{"meta":"fiesta calida 60s vertical","prot":["color|clip:101|exposure"]}}"#);
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["r"], json!(1));
        let (_, r) = ecap(&mut p, r#"{"c":"intent.get","a":{}}"#);
        assert_eq!(r["meta"], json!("fiesta calida 60s vertical"));
        assert_eq!(r["prot"], json!(["color|clip:101|exposure"]));
        // 3 memorias persistidas en params.
        for (k, n, v) in [("creativa", "tono", "\"calido\""),
                          ("audiovisual", "ritmo", "\"cortes en beat\""),
                          ("operativa", "entrega", "\"web-1080\"")] {
            let rev = p.session.status().revision;
            let (code, r) = ecap(&mut p, &format!(
                r#"{{"c":"mem.set","base_rev":{rev},"a":{{"k":"{k}","n":"{n}","v":{v}}}}}"#));
            assert_eq!(code, 200, "{r}");
        }
        let (_, r) = ecap(&mut p, r#"{"c":"mem.get","a":{}}"#);
        assert_eq!(r["mem"]["creativa"][0][0], json!("memoria|creativa|tono"));
        assert_eq!(r["mem"]["audiovisual"][0][1], json!("cortes en beat"));
        assert_eq!(r["mem"]["operativa"][0][1], json!("web-1080"));
        // rev.delta con protegida: abstiene entero sin allow_partial.
        let rev = p.session.status().revision;
        let (code, r) = ecap(&mut p, &format!(
            r#"{{"c":"rev.delta","base_rev":{rev},"a":{{"vars":{{"color|clip:101|exposure":0.5,"audio|proyecto|gain_db":-6}}}}}}"#));
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["abst"], json!(1));
        assert_eq!(r["r"], json!(rev), "protegida: nada aplicado");
        // Con allow_partial solo entra la variable afectada libre.
        let (code, r) = ecap(&mut p, &format!(
            r#"{{"c":"rev.delta","base_rev":{rev},"a":{{"allow_partial":true,"vars":{{"color|clip:101|exposure":0.5,"audio|proyecto|gain_db":-6}}}}}}"#));
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["applied"], json!(1));
        assert_eq!(r["used"]["pm"], json!(["audio|proyecto|gain_db"]));
        // Sin cambio real: no journala ruido.
        let rev = p.session.status().revision;
        let (_, r) = ecap(&mut p, &format!(
            r#"{{"c":"rev.delta","base_rev":{rev},"a":{{"vars":{{"audio|proyecto|gain_db":-6}}}}}}"#));
        assert_eq!(r["abst"], json!(1), "{r}");
        assert_eq!(r["r"], json!(rev));
        // ECAP mutaciones también en plan atómico + research.
        let (code, r) = post_ruta(&mut p, "/api/ai/plan", &format!(
            r#"{{"base_rev":{rev},"ops":[
                {{"c":"ref.set","a":{{"n":"paleta","v":"calida"}}}},
                {{"c":"sem.set","a":{{"tgt":"clip:101","n":"escena","v":"brindis"}}}},
                {{"c":"plan.set","a":{{"goal":"60s","steps":["cortar","color"]}}}},
                {{"c":"research.note","a":{{"n":"fuente","v":"nota suministrada por la IA"}}}}]}}"#));
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["rev_delta"], json!(1));
        let (_, r) = ecap(&mut p, r#"{"c":"research.query","a":{"q":"suministrada"}}"#);
        assert_eq!(r["ok"], json!(1), "{r}");
        assert!(r["hits"].as_array().is_some_and(|h| !h.is_empty()), "{r}");
        // Persistencia: meta/memorias/sem sobreviven reapertura
        // (journal) y el registro exec también (puente-estado.json).
        let session_dir = p.session_dir.clone();
        let shell = p.shell.clone();
        let rev_final = p.session.status().revision;
        drop(p);
        let mut p2 = Puente::nuevo(abrir_o_crear(&session_dir).unwrap(), session_dir, shell, 0);
        let (_, estado) = get(&mut p2, "/api/state");
        assert_eq!(estado["rev"], json!(rev_final));
        assert_eq!(estado["proyecto"]["params"]["intent|proyecto|meta"],
                   json!("fiesta calida 60s vertical"));
        assert_eq!(estado["proyecto"]["params"]["sem|clip:101|escena"], json!("brindis"));
        let (_, r) = ecap(&mut p2, r#"{"c":"exec.log","a":{}}"#);
        assert!(!r["log"].as_array().unwrap().is_empty(), "exec persiste: {r}");
        drop(p2);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn ecap_percepcion_niveles_sin_inventar() {
        let (mut p, raiz) = puente_temp("ecap-perc");
        let (_, v) = get(&mut p, "/api/ai/perception?lv=0");
        assert_eq!(v["lv"], json!(0));
        assert_eq!(v["n_cl"], json!(3));
        assert_eq!(v["musica"]["bpm"], Value::Null, "demo sin bpm: no inventado");
        assert!(v["m"]["tk"].as_u64().unwrap() < 400, "compacto: {}", v["m"]);
        let (_, v) = get(&mut p, "/api/ai/perception?lv=1");
        assert_eq!(v["cortes_f"], json!([900]));
        let (_, v) = get(&mut p, "/api/ai/perception?lv=2");
        assert_eq!(v["ritmo"]["beats_n"], json!(0));
        assert!(v["abs"].to_string().contains("sin beats"), "{v}");
        let (_, v) = get(&mut p, "/api/ai/perception?lv=3");
        assert_eq!(v["frames_ref"].as_array().unwrap().len(), 3);
        assert_eq!(v["frames_ref"][0][2], json!([0, 449, 899]));
        assert!(v["abs"].to_string().contains("no decodifica pixeles"));
        let (_, v) = get(&mut p, "/api/ai/perception?lv=4");
        assert!(v["abs"].to_string().contains("sin entidades"), "{v}");
        let (_, v) = get(&mut p, "/api/ai/perception?lv=5");
        assert!(v["abs"].to_string().contains("sin transcripcion"), "{v}");
        assert_eq!(v["fragmentos"].as_array().unwrap().len(), 3);
        let (code, _) = get(&mut p, "/api/ai/perception?lv=7");
        assert_eq!(code, 400);
        // Filtros por destino.
        let (_, v) = get(&mut p, "/api/ai/perception?lv=1&tgt=clip:103");
        assert_eq!(v["n_cl"], json!(1));
        let (_, v) = get(&mut p, "/api/ai/perception?lv=0&tgt=demo-video");
        assert_eq!(v["n_cl"], json!(2));
        // Con datos reales (subtítulos + sem) lv4/lv5 los sirven.
        post(&mut p, r#"{"kind":"subtitulos","label":"Cue","op":{"type":"param","domain":"subtitulos","name":"cue1","value":"hola fiesta","target":"clip:101"}}"#);
        let rev = p.session.status().revision;
        ecap(&mut p, &format!(
            r#"{{"c":"sem.set","base_rev":{rev},"a":{{"tgt":"clip:101","n":"escena","v":"brindis"}}}}"#));
        let (_, v) = get(&mut p, "/api/ai/perception?lv=5");
        assert_eq!(v["transcripcion"][0][1], json!("hola fiesta"));
        let (_, v) = get(&mut p, "/api/ai/perception?lv=4");
        assert_eq!(v["sem"][0][1], json!("brindis"));
        assert!(!v["abs"].to_string().contains("sin entidades"), "{v}");
        let (_, v) = get(&mut p, "/api/ai/perception?lv=6");
        assert!(v["pm"].as_array().unwrap().len() >= 2);
        assert_eq!(v["assets_detalle"][0]["motion_n"], json!(0));
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn av_signature_ref_profile_sem_research_y_persistencia() {
        let (mut p, raiz) = puente_temp("av-sig");
        p.media_root = Some(raiz.clone());
        // Material real registrado: Y4M con corte duro a mitad y WAV
        // 48k con pulsos (loudness/ritmo medibles, sin red ni demo).
        let y4m = raiz.join("ref-corte.y4m");
        let mut bytes = b"YUV4MPEG2 W64 H36 F30:1 Ip A1:1 C420jpeg\n".to_vec();
        for f in 0..90 {
            bytes.extend_from_slice(b"FRAME\n");
            let (y, u, v) = if f < 45 { (16u8, 128u8, 128u8) } else { (180, 90, 200) };
            bytes.extend(std::iter::repeat(y).take(64 * 36));
            bytes.extend(std::iter::repeat(u).take(32 * 18));
            bytes.extend(std::iter::repeat(v).take(32 * 18));
        }
        std::fs::write(&y4m, bytes).unwrap();
        let wav = raiz.join("ref-ritmo.wav");
        let mut datos: Vec<u8> = Vec::new();
        for i in 0..48_000 * 3 {
            let pulso = (i % 24_000) < 2_400;
            let s = if pulso { 12_000i16 } else { 200 };
            datos.extend_from_slice(&s.to_le_bytes());
        }
        let mut wav_bytes = Vec::new();
        wav_bytes.extend_from_slice(b"RIFF");
        wav_bytes.extend_from_slice(&(36 + datos.len() as u32).to_le_bytes());
        wav_bytes.extend_from_slice(b"WAVEfmt ");
        wav_bytes.extend_from_slice(&16u32.to_le_bytes());
        wav_bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav_bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav_bytes.extend_from_slice(&48_000u32.to_le_bytes());
        wav_bytes.extend_from_slice(&96_000u32.to_le_bytes());
        wav_bytes.extend_from_slice(&2u16.to_le_bytes());
        wav_bytes.extend_from_slice(&16u16.to_le_bytes());
        wav_bytes.extend_from_slice(b"data");
        wav_bytes.extend_from_slice(&(datos.len() as u32).to_le_bytes());
        wav_bytes.extend_from_slice(&datos);
        std::fs::write(&wav, wav_bytes).unwrap();
        let mut ids = Vec::new();
        for ruta in [&y4m, &wav] {
            let (code, r) = post_ruta_json(&mut p, "/api/media/register",
                &json!({"path": ruta.display().to_string()}));
            assert_eq!(code, 200, "{r}");
            ids.push(r["media"]["id"].as_str().unwrap().to_string());
        }
        // ref.profile video: paleta y corte medidos de pixeles.
        let rev = p.session.status().revision;
        let (code, r) = ecap(&mut p, &format!(
            r#"{{"c":"ref.profile","base_rev":{rev},"a":{{"asset":"{}","id":"ref-video","nombre":"corte duro","decision":"adaptar"}}}}"#,
            ids[0]));
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["applied"], json!(1), "{r}");
        assert!(r["firma"]["cortes_n"].as_u64().unwrap() >= 1, "corte medido: {r}");
        assert!(!r["firma"]["paleta"].as_array().unwrap().is_empty(), "{r}");
        assert!(r["resumen"].as_str().unwrap().contains("ref:ref-video"), "{r}");
        assert!(r["abs"].to_string().contains("loudness"), "sin audio abstiene: {r}");
        // ref.profile audio: loudness BS.1770 medido.
        let rev = p.session.status().revision;
        let (code, r) = ecap(&mut p, &format!(
            r#"{{"c":"ref.profile","base_rev":{rev},"a":{{"asset":"{}","id":"ref-audio","nombre":"ritmo pulsos"}}}}"#,
            ids[1]));
        assert_eq!(code, 200, "{r}");
        assert!(r["firma"]["lufs"].is_number(), "LUFS medido: {r}");
        // Consulta compacta + firma completa con evidencias.
        let (_, r) = ecap(&mut p, r#"{"c":"ref.get","a":{}}"#);
        assert_eq!(r["firmas"].as_array().unwrap().len(), 2, "{r}");
        assert!(r["m"]["tk"].as_u64().unwrap() < 500, "compacto: {}", r["m"]);
        let (_, r) = ecap(&mut p, r#"{"c":"ref.get","a":{"id":"ref-video"}}"#);
        assert_eq!(r["firma"]["cortes"]["metodo"], json!("muestreo_pixeles"), "{r}");
        assert!(!r["firma"]["evidencias"].as_array().unwrap().is_empty(), "{r}");
        assert!(r["firma"]["rasgos"].as_array().unwrap().iter()
            .any(|x| x["clave"] == json!("paleta") && x["decision"] == json!("adaptar")
                && x["proc"] == json!("medido")), "{r}");
        // Decision por rasgo: descartar paleta, undo la restaura.
        let rev = p.session.status().revision;
        let (code, r) = ecap(&mut p, &format!(
            r#"{{"c":"ref.set","base_rev":{rev},"a":{{"id":"ref-video","rasgo":"paleta","decision":"descartar"}}}}"#));
        assert_eq!(code, 200, "{r}");
        assert!(r["firma"]["rasgos"].to_string().contains("descartar"), "{r}");
        let rev = p.session.status().revision;
        post_ruta(&mut p, "/api/ai/plan",
            &format!(r#"{{"base_rev":{rev},"ops":[{{"c":"jr.undo","a":{{}}}}]}}"#));
        let (_, r) = ecap(&mut p, r#"{"c":"ref.get","a":{"id":"ref-video"}}"#);
        assert!(r["firma"]["rasgos"].as_array().unwrap().iter()
            .any(|x| x["clave"] == json!("paleta") && x["decision"] == json!("adaptar")),
            "undo exacto de la decision: {r}");
        // Asset no registrado / demo sin archivo: abstencion nombrada.
        let rev = p.session.status().revision;
        let (code, r) = ecap(&mut p, &format!(
            r#"{{"c":"ref.profile","base_rev":{rev},"a":{{"asset":"no-existe"}}}}"#));
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["abst"], json!(1), "{r}");
        let (code, r) = ecap(&mut p, &format!(
            r#"{{"c":"ref.profile","base_rev":{rev},"a":{{"asset":"demo-video"}}}}"#));
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["abst"], json!(1), "{r}");

        // sem.* estructurado: persona, evento y relacion narrativa.
        for cuerpo in [
            r#"{"kind":"persona","id":"karen","nombre":"Karen","tgt":"ref:ref-video","conf":0.9,"decision":"adaptar","evidencia":[{"ini_f":0,"fin_f":45}]}"#,
            r#"{"kind":"evento","id":"brindis","nombre":"brindis","tgt":"clip:101","conf":0.7,"ini_f":45,"fin_f":90}"#,
            r#"{"kind":"relacion","id":"rel-brindis","nombre":"brindis familiar","tgt":"ref:ref-video","de":"karen","rel":"celebra_con","a":"familia","conf":0.6,"decision":"adaptar"}"#,
        ] {
            let rev = p.session.status().revision;
            let (code, r) = ecap(&mut p,
                &format!(r#"{{"c":"sem.set","base_rev":{rev},"a":{cuerpo}}}"#));
            assert_eq!(code, 200, "{r}");
            assert_eq!(r["applied"], json!(1), "{r}");
        }
        let (_, r) = ecap(&mut p, r#"{"c":"sem.get","a":{"kind":"relacion"}}"#);
        assert_eq!(r["ent"].as_array().unwrap().len(), 1, "{r}");
        assert_eq!(r["ent"][0][0], json!("rel-brindis"), "{r}");
        let (_, r) = ecap(&mut p, r#"{"c":"sem.get","a":{"id":"karen"}}"#);
        assert_eq!(r["entidad"]["proc"], json!("agente"), "{r}");
        assert_eq!(r["entidad"]["evidencia"][0]["fin_f"], json!(45), "{r}");
        // Relacion sin destino y tgt inexistente: rechazo nombrado.
        let rev = p.session.status().revision;
        let (code, _) = ecap(&mut p, &format!(
            r#"{{"c":"sem.set","base_rev":{rev},"a":{{"kind":"relacion","nombre":"x","de":"karen","rel":"ama"}}}}"#));
        assert_eq!(code, 400);
        let (code, _) = ecap(&mut p, &format!(
            r#"{{"c":"sem.set","base_rev":{rev},"a":{{"kind":"persona","nombre":"x","tgt":"clip:999"}}}}"#));
        assert_eq!(code, 400);

        // research.* del agente: fuente/confianza/decision, sin red.
        let rev = p.session.status().revision;
        let (code, r) = ecap(&mut p, &format!(
            r#"{{"c":"research.note","base_rev":{rev},"a":{{"titulo":"cortes en beat fiesta","texto":"resumen del agente: cortes en pulso con plano mediano corto","fuente":"https://ejemplo.invalid/guia","conf":0.7,"decision":"adaptar","fecha":"2027-01-01"}}}}"#));
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["applied"], json!(1), "{r}");
        let (_, r) = ecap(&mut p, r#"{"c":"research.get","a":{}}"#);
        assert_eq!(r["research"].as_array().unwrap().len(), 1, "{r}");
        assert_eq!(r["research"][0][3], json!("adaptar"), "{r}");
        // Consulta compacta ordenada cruza research/ref/sem.
        let (_, r) = ecap(&mut p, r#"{"c":"research.query","a":{"q":"cortes beat","lim":8}}"#);
        assert!(r["hits"].to_string().contains("research"), "{r}");
        let (_, r) = ecap(&mut p, r#"{"c":"research.query","a":{"q":"karen"}}"#);
        assert!(r["hits"].to_string().contains("sem"), "{r}");
        // Procedencia fingida y copia larga: rechazo.
        let rev = p.session.status().revision;
        let (code, _) = ecap(&mut p, &format!(
            r#"{{"c":"research.note","base_rev":{rev},"a":{{"titulo":"x","texto":"y","fuente":"z","proc":"medido"}}}}"#));
        assert_eq!(code, 400);
        let largo = "x".repeat(2100);
        let (code, _) = ecap(&mut p, &format!(
            r#"{{"c":"research.note","base_rev":{rev},"a":{{"titulo":"x","texto":"{largo}","fuente":"z"}}}}"#));
        assert_eq!(code, 400);
        // Memoria del proyecto con resumenes (otro agente reanuda).
        let (_, r) = ecap(&mut p, r#"{"c":"mem.get","a":{}}"#);
        assert!(r["mem"]["audiovisual"].to_string().contains("ref:ref-video"), "{r}");
        assert!(r["mem"]["creativa"].to_string().contains("sem:karen"), "{r}");
        assert!(r["mem"]["operativa"].to_string().contains("research:"), "{r}");
        // Percepcion lv4 sirve entidades estructuradas.
        let (_, v) = get(&mut p, "/api/ai/perception?lv=4");
        assert_eq!(v["ent"].as_array().unwrap().len(), 3, "{v}");
        // Persistencia: todo sobrevive reapertura del journal.
        let session_dir = p.session_dir.clone();
        let shell = p.shell.clone();
        drop(p);
        let mut p2 = Puente::nuevo(abrir_o_crear(&session_dir).unwrap(), session_dir, shell, 0);
        let (_, r) = ecap(&mut p2, r#"{"c":"ref.get","a":{}}"#);
        assert_eq!(r["firmas"].as_array().unwrap().len(), 2, "firmas persisten: {r}");
        let (_, r) = ecap(&mut p2, r#"{"c":"sem.get","a":{}}"#);
        assert_eq!(r["ent"].as_array().unwrap().len(), 3, "sem persiste: {r}");
        let (_, r) = ecap(&mut p2, r#"{"c":"research.get","a":{}}"#);
        assert_eq!(r["research"].as_array().unwrap().len(), 1, "research persiste: {r}");
        drop(p2);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn ecap_eval_q_cap_budget_exec() {
        let (mut p, raiz) = puente_temp("ecap-eval");
        // Q directo: .25*1+.2*.5+.15*0+.2*.5+.2*1-.2*.5 = .55
        let (code, r) = ecap(&mut p,
            r#"{"c":"eval.q","a":{"I":1,"R":0.5,"N":0,"E":0.5,"T":1,"C":0.5}}"#);
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["q"], json!(0.55));
        // Q por dims dim22 (todo .5): .5*1.0-.2*.5=.4
        let dims = ["intencion","claridad","coherencia","ritmo","cortes","estructura",
                    "progresion","novedad","estilo","identidad","emocion","energia",
                    "impacto","color","audio","motion","vfx","3d","costo_tokens",
                    "tiempo","riesgo_tecnico","perdida"];
        assert_eq!(dims.len(), 22);
        let dims_json = dims.iter().map(|d| format!("\"{d}\":0.5"))
            .collect::<Vec<_>>().join(",");
        let (code, r) = ecap(&mut p, &format!(r#"{{"c":"eval.q","a":{{"dims":{{{dims_json}}}}}}}"#));
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["q"], json!(0.4));
        // Grupo sin datos: error nombrado, no inventa. Pesos propios.
        let (code, r) = ecap(&mut p, r#"{"c":"eval.q","a":{"dims":{"ritmo":0.5}}}"#);
        assert_eq!(code, 400);
        assert!(r["e"].as_str().unwrap().contains("incompleto"), "{r}");
        let (code, _) = ecap(&mut p,
            r#"{"c":"eval.q","a":{"I":1,"R":0,"N":0,"E":0,"T":0,"C":0,"w":{"wi":2}}}"#);
        assert_eq!(code, 400, "peso >1 rechazado");
        // store=1 journala eval|proyecto|q.
        let (code, r) = ecap(&mut p,
            r#"{"c":"eval.q","base_rev":0,"a":{"I":1,"R":0.5,"N":0,"E":0.5,"T":1,"C":0.5,"store":1}}"#);
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["r"], json!(1));
        assert_eq!(r["q"], json!(0.55));
        // cap.require limites/alternativas.
        let (_, r) = ecap(&mut p, r#"{"c":"cap.require","a":{"c":"co.adj"}}"#);
        assert!(r["cap"]["lim"].as_str().unwrap().contains("exposure"), "{r}");
        assert!(r["cap"]["alt"].as_str().unwrap().len() > 10);
        let (_, r) = ecap(&mut p, r#"{"c":"cap.require","a":{"c":"research.query"}}"#);
        assert_eq!(r["cap"]["st"], json!("lee"));
        assert!(r["cap"]["alt"].as_str().unwrap().contains("research.note"));
        let (_, r) = ecap(&mut p, r#"{"c":"cap.require","a":{"c":"no.existe"}}"#);
        assert_eq!(r["cap"]["st"], json!("desconocida"));
        // budget: limite persistido + medicion de sesion.
        let (code, r) = ecap(&mut p,
            r#"{"c":"budget.set","base_rev":1,"a":{"tk_max":100000}}"#);
        assert_eq!(code, 200, "{r}");
        let (code, b) = get(&mut p, "/api/ai/budget");
        assert_eq!(code, 200);
        assert_eq!(b["tk_max"], json!(100000));
        assert!(b["calls"].as_u64().unwrap() > 0);
        assert!(b["resp_tk"].as_u64().unwrap() > 0);
        assert_eq!(b["sobre_limite"], json!(0));
        assert!(b["m"]["b"].as_u64().unwrap() > 0);
        // exec.log delta con elementos usados.
        let (code, r) = post_ruta(&mut p, "/api/ai/plan",
            r#"{"base_rev":2,"goal":"cortar","ops":[{"c":"ed.split","a":{"t":1,"c":101,"at":450}}]}"#);
        assert_eq!(code, 200, "{r}");
        let seq = r["exec_seq"].as_u64().unwrap();
        assert!(seq >= 3, "eval+budget+plan registrados: {r}");
        let (code, log) = get(&mut p, "/api/ai/exec?since=0");
        assert_eq!(code, 200);
        let ultimo = log["log"].as_array().unwrap().last().unwrap().clone();
        assert_eq!(ultimo["ops"], json!(["ed.split"]));
        assert!(ultimo["used"]["cl"].as_array().unwrap().contains(&json!(101)));
        let (_, log) = get(&mut p, &format!("/api/ai/exec?since={seq}"));
        assert_eq!(log["log"].as_array().unwrap().len(), 0, "delta vacio tras seq");
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn auditoria_excepciones_protegidos_target_lv_ctx() {
        let (mut p, raiz) = puente_temp("auditoria");
        // meta + protegida
        let (code, r) = ecap(&mut p, r#"{"c":"intent.set","base_rev":0,"a":{"meta":"fiesta calida","audiencia":"familia","prot":["color|clip:101|exposicion"]}}"#);
        assert_eq!(code, 200, "{r}");
        // bypass por plan co.adj: abstiene, no aplica
        let (code, r) = post_ruta(&mut p, "/api/ai/plan",
            r#"{"base_rev":1,"ops":[{"c":"co.adj","a":{"n":"exposicion","v":1,"tgt":"clip:101"}}]}"#);
        assert_eq!(code, 422, "{r}");
        // bypass por shell param: abstiene
        let (code, r) = post(&mut p,
            r#"{"kind":"color","label":"exposicion","ctx":{"ws":"color","space":"douno","sel":{"clip":101},"playhead_s":3},"op":{"type":"param","domain":"color","name":"exposicion","value":1,"target":"clip:101"}}"#);
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["abstained"], json!(true), "{r}");
        // ctx visible para IA: sabe de que hablamos
        let (_, st) = get(&mut p, "/api/ai/state");
        assert_eq!(st["ctx"]["ws"], json!("color"), "{st}");
        assert_eq!(st["meta"], json!("fiesta calida"), "{st}");
        // target inexistente rechazado
        let (code, _) = post_ruta(&mut p, "/api/ai/plan",
            r#"{"base_rev":1,"ops":[{"c":"au.adj","a":{"n":"gain_db","v":-3,"tgt":"clip:99999"}}]}"#);
        assert_eq!(code, 422);
        // remove sin confirm por shell abstiene
        let (_, r) = post(&mut p,
            r#"{"kind":"borrar-clip","label":"Eliminar clip","op":{"type":"remove","track":1,"id":101}}"#);
        assert_eq!(r["abstained"], json!(true), "{r}");
        // lv invalido no cae a 0
        let (code, _) = get(&mut p, "/api/ai/perception?lv=256");
        assert_eq!(code, 400);
        let (code, _) = get(&mut p, "/api/ai/perception?lv=abc");
        assert_eq!(code, 400);
        // dominio cruzado: gain_db en color rechazado por motor
        let (code, _) = post_ruta(&mut p, "/api/ai/plan",
            r#"{"base_rev":1,"ops":[{"c":"co.adj","a":{"n":"gain_db","v":-3,"tgt":"clip:103"}}]}"#);
        assert_eq!(code, 422);
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }
    #[test]
    fn fase5_ops_tipadas_puente_journal_undo() {
        let (mut p, raiz) = puente_temp("fase5-tipadas");
        let asset = p.session.project().assets[0].id.clone();
        // Lote con las 10 ops tipadas nuevas en 1 revisión.
        let cuerpo = format!(r#"{{"base_rev":0,"ops":[
          {{"c":"co.timeline","a":{{"vars":{{"exposicion":0.5,"saturacion":1.2}}}}}},
          {{"c":"co.version","a":{{"accion":"guardar","id":"calida"}}}},
          {{"c":"au.mix","a":{{"buses":{{"dialogo":{{"gain_db":-3,"pan":0.1}}}},"pistas":{{"1":{{"mute":false}}}}}}}},
          {{"c":"mo.motion","a":{{"c":101,"vars":{{"opacidad":0.9}}}}}},
          {{"c":"mo.title","a":{{"id":"t1","texto":"Fiesta","x":0.1,"y":0.8}}}},
          {{"c":"fx.prim","a":{{"c":101,"clase":"grano","cantidad":0.3}}}},
          {{"c":"vx.matte","a":{{"id":"m1","c":101,"cantidad":0.5,"pluma":0.1}}}},
          {{"c":"d3.scene","a":{{"objetos":[{{"id":"esfera","k":"esfera"}},{{"id":"cubo","k":"cubo","escala":2}}]}}}},
          {{"c":"ed.subclip","a":{{"id":"sub1","as":"{asset}","nombre":"entrada","s":0,"f":90}}}},
          {{"c":"ed.replace","a":{{"t":1,"c":101,"as":"{asset}","ss":0}}}}
        ]}}"#);
        let (code, r) = post_ruta(&mut p, "/api/ai/plan", &cuerpo);
        assert_eq!(code, 200, "{r}");
        let params = &p.session.project().params;
        for clave in [
            "color|proyecto|exposicion", "color|proyecto|version:calida",
            "mezcla|bus:dialogo|gain_db", "audio|track:1|mute",
            "motion|clip:101|opacidad", "motion|proyecto|layer:t1:texto",
            "vfx|clip:101|fx:grano", "vfx|clip:101|node:m1",
            "3d|proyecto|obj:esfera", "3d|proyecto|obj:cubo:escala",
            "meta|subclip:sub1|fin",
        ] {
            assert!(params.contains_key(clave), "falta {clave}");
        }
        // org.query lista el subclip.
        let (code, r) = ecap(&mut p, r#"{"c":"org.query","a":{}}"#);
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["subclips"][0]["id"], json!("sub1"), "{r}");
        // Cambiar color y activar la versión restaura la foto.
        let (code, r) = post_ruta(&mut p, "/api/ai/plan",
            r#"{"base_rev":1,"ops":[{"c":"co.timeline","a":{"vars":{"exposicion":-1,"contraste":2}}}]}"#);
        assert_eq!(code, 200, "{r}");
        let (code, r) = post_ruta(&mut p, "/api/ai/plan",
            r#"{"base_rev":2,"ops":[{"c":"co.version","a":{"accion":"activar","id":"calida"}}]}"#);
        assert_eq!(code, 200, "{r}");
        let params = &p.session.project().params;
        assert_eq!(params["color|proyecto|exposicion"], ParamValue::Num { v: 0.5 });
        assert!(!params.contains_key("color|proyecto|contraste"),
            "activar retira lo que la foto no trae");
        // Undo exacto de la activación.
        let (code, r) = post_ruta(&mut p, "/api/ai/plan",
            r#"{"base_rev":3,"ops":[{"c":"jr.undo","a":{}}]}"#);
        assert_eq!(code, 200, "{r}");
        assert_eq!(p.session.project().params["color|proyecto|exposicion"],
            ParamValue::Num { v: -1.0 });
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn operaciones_semanticas_departamentos_journal_y_undo() {
        let (mut p, raiz) = puente_temp("ops-semanticas");
        // Plan compuesto: duplicar + marcador + transicion + velocidad +
        // efecto + keyframe + subtitulo + bus + nodo + objeto + seleccion.
        let cuerpo = r#"{"base_rev":0,"ops":[
          {"c":"ed.dup","a":{"t":1,"c":101,"s":3000}},
          {"c":"ed.mark","a":{"id":"intro","at":0,"txt":"Apertura"}},
          {"c":"ed.trans","a":{"c":101,"k":"disolucion","f":24}},
          {"c":"ed.speed","a":{"c":101,"v":0.5}},
          {"c":"fx.add","a":{"c":101,"fx":"grano","v":0.3}},
          {"c":"mo.kf","a":{"tgt":"clip:101","prop":"opacity","at":30,"v":1.0}},
          {"c":"sub.cue","a":{"id":"c1","s":30,"f":60,"txt":"Hola"}},
          {"c":"au.bus","a":{"bus":"voz","n":"gain_db","v":-3.0}},
          {"c":"vx.node","a":{"id":"n1","k":"keying"}},
          {"c":"d3.obj","a":{"id":"esfera","k":"esfera"}},
          {"c":"ed.sel","a":{"c":101,"at":450}}
        ]}"#;
        let (code, r) = post_ruta(&mut p, "/api/ai/plan", cuerpo);
        assert_eq!(code, 200, "{r}");
        let (_, estado) = get(&mut p, "/api/state");
        assert_eq!(estado["proyecto"]["clips_total"], json!(4), "{estado}");
        // Undo del lote completo restaura clips y params.
        let (code, r) = post_ruta(&mut p, "/api/ai/plan", r#"{"base_rev":1,"ops":[{"c":"jr.undo","a":{}}]}"#);
        assert_eq!(code, 200, "{r}");
        let (_, estado) = get(&mut p, "/api/state");
        assert_eq!(estado["proyecto"]["clips_total"], json!(3), "{estado}");
        // Invalido: velocidad 0 y clip inexistente no aplican nada.
        let rev = estado["rev"].clone();
        let (_, r) = post_ruta(&mut p, "/api/ai/plan", r#"{"base_rev":2,"ops":[{"c":"ed.speed","a":{"c":101,"v":0}}]}"#);
        assert_ne!(r["ok"], json!(true), "{r}");
        let (_, estado) = get(&mut p, "/api/state");
        assert_eq!(estado["rev"], rev);
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn payload_tipado_motion_vfx_3d_journal_y_borrado() {
        let (mut p, raiz) = puente_temp("payload-tipado");
        // Campos tipados + JSON objeto: journalan params resolubles
        // por el consumidor (layer/node/obj/fx con campos).
        let cuerpo = r##"{"base_rev":0,"ops":[
          {"c":"mo.layer","a":{"id":"titulo","tipo":"texto","texto":"HOLA","color":"#ffffff","alto":0.2}},
          {"c":"vx.node","a":{"id":"m1","k":"mascara","cantidad":0.25}},
          {"c":"d3.obj","a":{"id":"bola","k":"esfera","material":"metal","color":"rojo","pos":[0,0,0],"escala":1.4}},
          {"c":"fx.add","a":{"c":101,"fx":"vineta","v":{"cantidad":0.9}}}
        ]}"##;
        let (code, r) = post_ruta(&mut p, "/api/ai/plan", cuerpo);
        assert_eq!(code, 200, "{r}");
        let (_, estado) = get(&mut p, "/api/state");
        let params = &estado["proyecto"]["params"];
        assert_eq!(params["motion|proyecto|layer:titulo:tipo"], json!("texto"), "{params}");
        assert_eq!(params["motion|proyecto|layer:titulo:texto"], json!("HOLA"));
        assert_eq!(params["vfx|proyecto|node:m1"], json!("mascara"));
        assert_eq!(params["vfx|proyecto|node:m1:cantidad"], json!(0.25));
        assert_eq!(params["3d|proyecto|obj:bola"], json!("esfera"));
        assert_eq!(params["3d|proyecto|obj:bola:material"], json!("metal"));
        assert_eq!(params["3d|proyecto|obj:bola:pos"], json!([0.0, 0.0, 0.0]));
        assert_eq!(params["vfx|clip:101|fx:vineta"], json!("{\"cantidad\":0.9}"));
        // Borrar la capa quita base y campos: sin huérfanos.
        let (code, r) = post_ruta(&mut p, "/api/ai/plan",
            r#"{"base_rev":1,"ops":[{"c":"mo.layer","a":{"id":"titulo","v":null}}]}"#);
        assert_eq!(code, 200, "{r}");
        let (_, estado) = get(&mut p, "/api/state");
        let params = &estado["proyecto"]["params"];
        assert!(params.get("motion|proyecto|layer:titulo:tipo").is_none(), "{params}");
        assert!(params.get("motion|proyecto|layer:titulo:texto").is_none(), "{params}");
        // Undo restaura el lote de borrado exacto.
        let (code, r) = post_ruta(&mut p, "/api/ai/plan",
            r#"{"base_rev":2,"ops":[{"c":"jr.undo","a":{}}]}"#);
        assert_eq!(code, 200, "{r}");
        let (_, estado) = get(&mut p, "/api/state");
        assert_eq!(estado["proyecto"]["params"]["motion|proyecto|layer:titulo:texto"], json!("HOLA"));
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    fn post_ruta_json(p: &mut Puente, ruta: &str, cuerpo: &Value) -> (u16, Value) {
        let (code, _, bytes) = p.handle("POST", ruta, serde_json::to_vec(cuerpo).unwrap().as_slice());
        (code, serde_json::from_slice(&bytes).unwrap())
    }

    /// Y4M sintético real (no material de Mau): 64×36@30, 60 frames,
    /// luma que sube con el frame para que dos instantes difieran.
    fn y4m_sintetico(ruta: &Path) {
        let mut bytes = b"YUV4MPEG2 W64 H36 F30:1 Ip A1:1 C420jpeg\n".to_vec();
        for f in 0..60u8 {
            bytes.extend_from_slice(b"FRAME\n");
            bytes.extend(std::iter::repeat(30 + f * 3).take(64 * 36));
            bytes.extend(std::iter::repeat(128u8).take(32 * 18));
            bytes.extend(std::iter::repeat(128u8).take(32 * 18));
        }
        std::fs::write(ruta, bytes).unwrap();
    }

    #[test]
    fn proyecto_real_registro_frame_y_reapertura() {
        let (mut p, raiz) = puente_temp("visor");
        p.media_root = Some(raiz.clone());
        // Abrir proyecto real vacío (sin demo) y registrar medio real.
        let dir = raiz.join("proyecto-real");
        let (code, r) = post_ruta_json(&mut p, "/api/project/open",
            &json!({"dir": dir.display().to_string(), "create": true, "nombre": "prueba-visor"}));
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["media_reales"], json!(0));
        let medio = raiz.join("clip-sintetico.y4m");
        y4m_sintetico(&medio);
        let (code, r) = post_ruta_json(&mut p, "/api/media/register",
            &json!({"path": medio.display().to_string(), "insert": true}));
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["applied"], json!(true), "{r}");
        assert_eq!(r["motor_probe"], json!("nativo"), "{r}");
        assert_eq!(r["media"]["real"], json!(true), "{r}");
        let asset_id = r["media"]["id"].as_str().unwrap().to_string();
        assert_eq!(asset_id.len(), 64);
        // Re-registrar el mismo archivo: ya_registrado, sin revisión nueva.
        let rev = r["rev"].as_u64().unwrap();
        let (code, r) = post_ruta_json(&mut p, "/api/media/register",
            &json!({"path": medio.display().to_string()}));
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["ya_registrado"], json!(true));
        assert_eq!(r["rev"].as_u64().unwrap(), rev);
        // Frame real PNG en dos instantes: magia PNG y bytes distintos.
        let (code, ctype, png0) = p.handle("GET",
            &format!("/api/frame?asset={asset_id}&at=0&w=320&h=180"), b"");
        assert_eq!(code, 200);
        assert_eq!(ctype, "image/png");
        assert_eq!(&png0[..8], b"\x89PNG\r\n\x1a\n");
        let (code, _, png1) = p.handle("GET",
            &format!("/api/frame?asset={asset_id}&at=1.5&w=320&h=180"), b"");
        assert_eq!(code, 200);
        assert_ne!(png0, png1, "frames de instantes distintos deben diferir");
        // Visor por frame de timeline y hueco nombrado.
        let (code, ctype, pngv) = p.handle("GET", "/api/viewer?frame=10&w=320&h=180", b"");
        assert_eq!(code, 200);
        assert_eq!(ctype, "image/png");
        assert_eq!(&pngv[..8], b"\x89PNG\r\n\x1a\n");
        let (code, hueco) = get(&mut p, "/api/viewer?frame=99999");
        assert_eq!(code, 404);
        assert!(hueco["error"].as_str().unwrap().contains("hueco sin clip"), "{hueco}");
        // Fuera de la raíz permitida: rechazado con motivo.
        let fuera = raiz_temp("fuera").join("otro.y4m");
        y4m_sintetico(&fuera);
        let (code, r) = post_ruta_json(&mut p, "/api/media/register",
            &json!({"path": fuera.display().to_string()}));
        assert_eq!(code, 403, "{r}");
        // Guardar (snapshot) y reabrir: el medio sigue registrado.
        let (code, r) = post_ruta_json(&mut p, "/api/project/save", &json!({}));
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["guardado"], json!(true));
        let rev_guardado = r["rev"].as_u64().unwrap();
        drop(p);
        let session = Session::open(&dir).unwrap();
        assert_eq!(session.status().revision, rev_guardado);
        assert_eq!(session.project().assets.len(), 1);
        assert_eq!(session.project().assets[0].id, asset_id);
        assert_eq!(session.project().tracks[0].clips.len(), 1);
        drop(session);
        std::fs::remove_dir_all(&raiz).unwrap();
        std::fs::remove_dir_all(fuera.parent().unwrap()).unwrap();
    }

    #[test]
    fn fuentes_fallback_y_servidas_desde_font_dir() {
        let (mut p, raiz) = puente_temp("fuentes");
        // Sin directorio: las propias embebidas en el puente se sirven.
        let (code, r) = get(&mut p, "/api/fonts");
        assert_eq!(code, 200);
        assert_eq!(r["fallback"], json!(false), "{r}");
        assert_eq!(r["faltantes"], json!([]), "{r}");
        assert_eq!(r["origen"], json!("sin-directorio"), "{r}");
        let (code, ctype, bytes) = p.handle("GET", "/fonts/EdiTUI-Regular.woff2", b"");
        assert_eq!(code, 200);
        assert_eq!(ctype, "font/woff2");
        assert_eq!(&bytes[..4], b"wOF2");
        let (code, _) = get(&mut p, "/fonts/Outfit.woff2");
        assert_eq!(code, 404);
        // Con directorio: se sirve solo lo permitido, sin traversal.
        let fdir = raiz.join("fuentes");
        std::fs::create_dir_all(&fdir).unwrap();
        std::fs::write(fdir.join("EdiTUI-Regular.woff2"), b"wOF2-propia-para-test").unwrap();
        std::fs::write(fdir.join("OFL.txt"), b"licencia de prueba").unwrap();
        std::fs::write(fdir.join("secreto.woff2"), b"no").unwrap();
        p.font_dir = Some(fdir);
        let (code, r) = get(&mut p, "/api/fonts");
        assert_eq!(code, 200);
        assert_eq!(r["fallback"], json!(false), "{r}");
        assert!(r["presentes"].as_array().unwrap().iter().any(|n| n == "EdiTUI-Regular.woff2"), "{r}");
        assert_eq!(r["licencias_junto_a_fuentes"], json!(["OFL.txt"]));
        let (code, ctype, bytes) = p.handle("GET", "/fonts/EdiTUI-Regular.woff2", b"");
        assert_eq!(code, 200);
        assert_eq!(ctype, "font/woff2");
        assert_eq!(bytes, b"wOF2-propia-para-test");
        for ruta in ["/fonts/secreto.woff2", "/fonts/../Outfit.woff2", "/fonts/Inter.ttf.exe"] {
            let (code, _, _) = p.handle("GET", ruta, b"");
            assert_eq!(code, 404, "{ruta}");
        }
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }
    #[test]
    fn persistencia_exec_budget_historial_tras_reinicio() {
        let (mut p, raiz) = puente_temp("persistencia");
        let session_dir = p.session_dir.clone();
        let shell = p.shell.clone();
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":0,"goal":"cortar","ops":[{"c":"ed.split","a":{"t":1,"c":101,"at":450}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        let seq = r["exec_seq"].as_u64().unwrap();
        assert!(seq >= 1);
        let (_, b1) = get(&mut p, "/api/ai/budget");
        let calls1 = b1["calls"].as_u64().unwrap();
        assert!(calls1 > 0);
        assert!(session_dir.join("puente-estado.json").is_file());
        drop(p);
        // Reinicio del puente sobre la misma sesión: exec, budget e
        // historial delta sobreviven; el journal manda en rev.
        let session = abrir_o_crear(&session_dir).unwrap();
        let mut p2 = Puente::nuevo(session, session_dir, shell, 0);
        let (_, log) = get(&mut p2, "/api/ai/exec?since=0");
        assert_eq!(log["seq"], json!(seq), "{log}");
        assert_eq!(log["log"][0]["ops"], json!(["ed.split"]));
        let (_, b2) = get(&mut p2, "/api/ai/budget");
        assert!(b2["calls"].as_u64().unwrap() > calls1, "{b2}");
        // Delta desde rev 0 retenido tras reinicio (no snapshot).
        let (_, delta) = get(&mut p2, "/api/ai/state?since=0");
        assert_eq!(delta["delta"], json!(1), "{delta}");
        drop(p2);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn import_remove_track_rename_mute_solo() {
        let (mut p, raiz) = puente_temp("import-trk");
        // Material sintético propio: Y4M 64x36 30 cuadros + WAV.
        let y4m = raiz.join("toma.y4m");
        let mut bytes = b"YUV4MPEG2 W64 H36 F30:1 Ip A1:1 C420jpeg\n".to_vec();
        for _ in 0..30 {
            bytes.extend(b"FRAME\n");
            bytes.extend(vec![90u8; 64 * 36 * 3 / 2]);
        }
        std::fs::write(&y4m, bytes).unwrap();
        let cuerpo = format!(
            r#"{{"base_rev":0,"ops":[{{"c":"ed.import","a":{{"path":{},"id":"toma"}}}}]}}"#,
            json!(y4m.display().to_string())
        );
        let (code, r) = post_ruta(&mut p, "/api/ai/plan", &cuerpo);
        assert_eq!(code, 200, "{r}");
        let (_, estado) = get(&mut p, "/api/state");
        assert!(
            estado["proyecto"]["assets"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["id"] == json!("toma")),
            "{estado}"
        );
        // MP4 falso: error de archivo corrupto nombrado, no abstención por formato.
        let mp4 = raiz.join("toma.mp4");
        std::fs::write(&mp4, b"no-es-mp4").unwrap();
        let cuerpo = format!(
            r#"{{"base_rev":1,"ops":[{{"c":"ed.import","a":{{"path":{}}}}}]}}"#,
            json!(mp4.display().to_string())
        );
        let (code, r) = post_ruta(&mut p, "/api/ai/plan", &cuerpo);
        assert_eq!(code, 422, "{r}");
        assert!(r.to_string().contains("corrupto"), "{r}");
        // Rename + mute/solo de pista journalados y visibles.
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":1,"ops":[{"c":"ed.rename","a":{"t":2,"nombre":"Voz"}},{"c":"au.trk","a":{"t":2,"n":"mute","v":true}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        let (_, estado) = get(&mut p, "/api/state");
        let pista2 = &estado["proyecto"]["tracks"][1];
        assert_eq!(pista2["name"], json!("Voz"), "{estado}");
        assert_eq!(pista2["mute"], json!(true));
        // RemoveTrack exige confirm; con confirm quita y undo restaura.
        let (code, _) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":2,"ops":[{"c":"ed.trk-","a":{"t":2}}]}"#,
        );
        assert_eq!(code, 422);
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":2,"ops":[{"c":"ed.trk-","a":{"t":2,"cf":1}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        let (_, estado) = get(&mut p, "/api/state");
        assert_eq!(estado["proyecto"]["tracks"].as_array().unwrap().len(), 1);
        let (code, _) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":3,"ops":[{"c":"jr.undo","a":{}}]}"#,
        );
        assert_eq!(code, 200);
        let (_, estado) = get(&mut p, "/api/state");
        assert_eq!(estado["proyecto"]["tracks"].as_array().unwrap().len(), 2);
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn import_contenedores_probe_real_y_corrupto_nombrado() {
        let (mut p, raiz) = puente_temp("import-contenedores");
        p.media_root = Some(raiz.clone());
        // MP4 real del repo (demo sintética, no material de Mau):
        // 160x90, 30 fps, 180 cuadros, H.264+AAC, 6 s medidos.
        let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo/red.mp4");
        let mp4 = raiz.join("toma.mp4");
        std::fs::copy(&demo, &mp4).unwrap();
        let probe = probe_import(&mp4).unwrap();
        assert_eq!(probe.formato, "mp4", "{probe:?}");
        assert_eq!((probe.ancho, probe.alto), (Some(160), Some(90)));
        assert_eq!(probe.fps, Some((30, 1)));
        assert_eq!(probe.cuadros, Some(180));
        assert!(probe.duracion >= 288_000, "{probe:?}"); // incluye priming AAC
        assert!(probe.has_audio && probe.has_video);
        assert!(probe.codec_video.as_deref().unwrap_or("").contains("264"), "{probe:?}");
        // ed.import lo journala con hash real y probe en el analyzer.
        let cuerpo = format!(
            r#"{{"base_rev":0,"ops":[{{"c":"ed.import","a":{{"path":{},"id":"toma-mp4"}}}}]}}"#,
            json!(mp4.display().to_string()));
        let (code, r) = post_ruta(&mut p, "/api/ai/plan", &cuerpo);
        assert_eq!(code, 200, "{r}");
        let (_, estado) = get(&mut p, "/api/state");
        let asset = estado["proyecto"]["assets"].as_array().unwrap().iter()
            .find(|a| a["id"] == json!("toma-mp4")).unwrap().clone();
        assert!(asset["duration_samples"].as_u64().unwrap() >= 288_000, "{asset}");
        assert_eq!(asset["hash"].as_str().unwrap().len(), 64, "{asset}");
        assert!(asset["analyzer"].as_str().unwrap().contains("160x90"), "{asset}");
        assert!(asset["analyzer"].as_str().unwrap().contains("fps 30/1"), "{asset}");
        // media/register expone el mismo probe medido en JSON.
        let (code, r) = post_ruta_json(&mut p, "/api/media/register",
            &json!({"path": mp4.display().to_string()}));
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["probe"]["formato"], json!("mp4"), "{r}");
        assert_eq!(r["probe"]["width"], json!(160), "{r}");
        assert_eq!(r["probe"]["fps"], json!({"num": 30, "den": 1}), "{r}");
        // Mismo contenido con extensión .mov: manda el contenido, no
        // la extensión; y un .mkv falso es corrupto nombrado.
        let mov = raiz.join("toma.mov");
        std::fs::copy(&demo, &mov).unwrap();
        assert_eq!(probe_import(&mov).unwrap().formato, "mp4");
        let mkv = raiz.join("falso.mkv");
        std::fs::write(&mkv, b"no-es-matroska").unwrap();
        let err = probe_import(&mkv).unwrap_err();
        assert!(err.contains("corrupto"), "{err}");
        assert!(!err.contains("sin probe"), "{err}");
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    /// Puente con material sintético real (Y4M gris + WAV constante,
    /// 128×72@30, 60 cuadros): base de ex.out/cola sin material externo.
    fn puente_sintetico(nombre: &str) -> (Puente, PathBuf, PathBuf) {
    // Sesión con material sintético real (no demo): Y4M+WAV.
    let raiz = raiz_temp(nombre);
    let shell = raiz.join("index.html");
    std::fs::write(&shell, "<!doctype html><title>shell</title>").unwrap();
    let (w, h, frames) = (128usize, 72usize, 60usize);
    let mut bytes = format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for _ in 0..frames {
        bytes.extend(b"FRAME\n");
        bytes.extend(vec![100u8; w * h]);
        bytes.extend(vec![128u8; w * h / 4]);
        bytes.extend(vec![128u8; w * h / 4]);
    }
    let video = raiz.join("clip.y4m");
    std::fs::write(&video, bytes).unwrap();
    // WAV PCM16 estéreo 48k 2 s constante (cabecera canónica).
    let wav = |path: &Path, valor: i16| {
        let muestras = 96_000usize;
        let datos = muestras * 4;
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend(((36 + datos) as u32).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(48_000u32.to_le_bytes());
        b.extend(192_000u32.to_le_bytes());
        b.extend(4u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend((datos as u32).to_le_bytes());
        for _ in 0..muestras * 2 {
            b.extend(valor.to_le_bytes());
        }
        std::fs::write(path, b).unwrap();
    };
    let musica = raiz.join("musica.wav");
    wav(&musica, 4000);
    let mapa = |has_audio: bool| ClipMap {
        schema: SCHEMA,
        hash: "sintetico".into(),
        analyzer: "test ex.out".into(),
        duration: 96_000,
        motion: vec![],
        scene_candidates: vec![],
        voice_candidates: vec![],
        has_audio,
    };
    let proyecto = Project {
        schema: SCHEMA,
        seed: 7,
        tone: "test".into(),
        profile: OutputProfile {
            width: w as u32,
            height: h as u32,
            fps: Rational { num: 30, den: 1 },
        },
        music: musica,
        music_map: MusicMap {
            schema: SCHEMA,
            hash: "sintetico".into(),
            analyzer: "test".into(),
            sample_rate: SR,
            duration: 96_000,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![Asset {
            id: "video".into(),
            path: video,
            map: mapa(false),
        }],
        tracks: vec![Track {
            id: 1,
            kind: TrackKind::Video,
            clips: vec![Clip {
                id: 101,
                asset_id: "video".into(),
                start_frame: 0,
                frames: 60,
                source_start: 0,
                locked: false,
            }],
        }],
        commands: vec![],
        notes: vec![],
        params: Default::default(),
    };
    let session_dir = raiz.join("sesion");
    let session = Session::create(&session_dir, proyecto).unwrap();
        let p = Puente::nuevo(session, session_dir.clone(), shell, 0);
        (p, raiz, session_dir)
    }

    #[test]
    fn ex_out_entrega_real_con_recibo_y_consumo() {
        let (mut p, raiz, session_dir) = puente_sintetico("ex-out");
        // Params que deben consumirse en la entrega.
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":0,"ops":[{"c":"co.adj","a":{"n":"exposicion","v":1,"tgt":"proyecto"}},{"c":"au.adj","a":{"n":"lufs","v":-38}},{"c":"ex.out","a":{"n":"preset","v":"master_y4m_wav"}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        // Dry: recibo de consumo sin renderizar.
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":1,"dry_run":true,"ops":[{"c":"ex.out","a":{"out":"entrega.y4m"}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        assert!(
            r["n"][0]["consumo"]["aplicados"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a.as_str().unwrap().contains("exposicion")),
            "{r}"
        );
        assert!(!session_dir.join("entregas/entrega.y4m").exists());
        // Entrega real.
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":1,"ops":[{"c":"ex.out","a":{"out":"entrega.y4m"}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["entrega"]["qc"]["cuadros"], json!(60), "{r}");
        assert!(session_dir.join("entregas/entrega.y4m").is_file());
        assert!(session_dir.join("entregas/entrega.y4m.recibo.json").is_file());
        assert!(session_dir.join("entregas/entrega.wav").is_file());
        // Repetir salida: abstiene, no sobrescribe.
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":1,"ops":[{"c":"ex.out","a":{"out":"entrega.y4m"}}]}"#,
        );
        assert_eq!(code, 422, "{r}");
        // Ruta que escapa: rechazada.
        let (code, _) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":1,"ops":[{"c":"ex.out","a":{"out":"../fuera.y4m"}}]}"#,
        );
        assert_eq!(code, 422);
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn ex_out_cola_journalada_y_explicita_con_recuperacion() {
        let (mut p, raiz, session_dir) = puente_sintetico("ex-cola");
        // Cola journalada como param (array de objetos -> texto JSON).
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":0,"ops":[{"c":"au.adj","a":{"n":"lufs","v":-30}},{"c":"ex.out","a":{"n":"cola","v":[{"out":"uno.y4m","preset":"master_y4m_wav","draft":true},{"out":"dos.y4m","preset":"master_y4m_wav","draft":true}]}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        // Dry: la cola journalada se declara sin renderizar.
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":1,"dry_run":true,"ops":[{"c":"ex.out","a":{"cola":true}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["n"][0]["cola_journalada"], json!(2), "{r}");
        assert!(!session_dir.join("entregas/uno.y4m").exists());
        // Ejecución real de la journalada.
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":1,"ops":[{"c":"ex.out","a":{"cola":true}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["entrega"]["hechos"], json!(2), "{r}");
        assert_eq!(r["entrega"]["recuperados"], json!(0), "{r}");
        assert!(session_dir.join("entregas/uno.y4m").is_file());
        assert!(session_dir.join("entregas/dos.y4m.recibo.json").is_file());
        assert!(session_dir.join("entregas/cola-entrega.json").is_file());
        // Repetir: manifiesto verificado por sha256, no re-renderiza.
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":1,"ops":[{"c":"ex.out","a":{"cola":true}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["entrega"]["recuperados"], json!(2), "{r}");
        // Cola explícita en la op, sin journalar.
        let (code, r) = post_ruta(
            &mut p,
            "/api/ai/plan",
            r#"{"base_rev":1,"ops":[{"c":"ex.out","a":{"cola":[{"out":"tres.y4m","preset":"master_y4m_wav","draft":true}]}}]}"#,
        );
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["entrega"]["hechos"], json!(1), "{r}");
        assert!(session_dir.join("entregas/tres.y4m").is_file());
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn percepcion_cache_evidencias_miss_hit_corrupta() {
        let (mut p, raiz) = puente_temp("perc-cache");
        let (code, v) = get(&mut p, "/api/ai/perception?lv=0");
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["cache"], json!("miss"), "{v}");
        let (code, v) = get(&mut p, "/api/ai/perception?lv=0");
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["cache"], json!("hit"), "{v}");
        // Otro nivel: otra clave, miss (no hit incorrecto).
        let (_, v) = get(&mut p, "/api/ai/perception?lv=1");
        assert_eq!(v["cache"], json!("miss"), "{v}");
        // Corromper la caché en disco: se nombra y se re-mide.
        let evidencias = raiz.join("sesion/evidencias");
        let entradas: Vec<_> = std::fs::read_dir(&evidencias).unwrap()
            .filter_map(|e| e.ok().map(|e| e.path())).collect();
        assert_eq!(entradas.len(), 3, "indice + 2 payloads: {entradas:?}");
        for entrada in &entradas {
            std::fs::write(entrada, b"basura").unwrap();
        }
        let (_, v) = get(&mut p, "/api/ai/perception?lv=0");
        assert!(
            v["cache"].as_str().unwrap().starts_with("corrupta:"),
            "{v}"
        );
        let (_, v) = get(&mut p, "/api/ai/perception?lv=0");
        assert_eq!(v["cache"], json!("hit"), "{v}");
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn contrato_compartido_y_percepcion_medida_ppm_wav() {
        // Media sintetica real en disco: PPM rojo 4x2 y WAV seno
        // 997 Hz a -20 dBFS aprox, 2 s estereo 48 kHz.
        let raiz = raiz_temp("perc-medida");
        let ppm = raiz.join("rojo.ppm");
        let mut datos = b"P6\n4 2\n255\n".to_vec();
        for _ in 0..8 { datos.extend_from_slice(&[255, 0, 0]); }
        std::fs::write(&ppm, datos).unwrap();
        let wav = raiz.join("tono.wav");
        let frames = 96_000usize;
        let mut w = Vec::new();
        let data_len = (frames * 4) as u32;
        w.extend_from_slice(b"RIFF"); w.extend_from_slice(&(36 + data_len).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt "); w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes()); w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&48_000u32.to_le_bytes()); w.extend_from_slice(&192_000u32.to_le_bytes());
        w.extend_from_slice(&4u16.to_le_bytes()); w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data"); w.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            let v = (0.1 * (2.0 * std::f64::consts::PI * 997.0 * i as f64 / 48_000.0).sin() * 32767.0) as i16;
            w.extend_from_slice(&v.to_le_bytes()); w.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::write(&wav, w).unwrap();
        let mut proyecto = proyecto_demo();
        proyecto.assets[0].path = ppm;
        proyecto.assets[1].path = wav;
        let session = Session::create(&raiz.join("sesion"), proyecto).unwrap();
        let mut p = Puente::nuevo(session, raiz.join("sesion"), raiz.join("index.html"), 0);
        // Catalogo: contrato compartido con digest de core y deptos.
        let (code, cat) = get(&mut p, "/api/ai/catalog");
        assert_eq!(code, 200);
        assert_eq!(cat["contrato"]["digest"], json!(douno_core::mcp_contract::digest()));
        let ops = cat["contrato"]["ops"].as_array().unwrap();
        for codigo in ["au.mix", "mo.motion", "vx.matte", "d3.scene", "co.program", "perception.get"] {
            assert!(ops.iter().any(|o| o[0] == json!(codigo)), "falta {codigo} en contrato");
        }
        assert!(cat["contrato"]["color_programs"].as_array().unwrap()
            .iter().any(|d| d[0] == json!("hdr_advanced")));
        // Percepcion lv3: pixeles rojos medidos + loudness del tono.
        let (code, perc) = get(&mut p, "/api/ai/perception?lv=3");
        assert_eq!(code, 200, "{perc}");
        let pix = &perc["pixeles"][0];
        assert_eq!(pix["grid"], json!([4, 2]), "{perc}");
        assert_eq!(pix["mean_rgb"], json!([1.0, 0.0, 0.0]), "{perc}");
        let loud = perc["audio_medido"][0]["loudness"]["integrated_lufs"].as_f64().unwrap();
        assert!((loud + 20.0).abs() < 1.0, "loudness tono -20dBFS: {loud}");
        // lv5 sin cues: abstencion nombrada, no texto inventado.
        let (_, perc5) = get(&mut p, "/api/ai/perception?lv=5");
        assert!(perc5["abs"].as_array().unwrap().iter()
            .any(|a| a.as_str().unwrap_or("").contains("transcripcion")), "{perc5}");
        // Entrega efectiva lv3: imagen PNG real embebida del PPM
        // rojo, decodificable, con manifiesto acotado.
        let bloques = perc["_media"].as_array().expect("lv3 con _media");
        assert!(!bloques.is_empty(), "{perc}");
        assert_eq!(bloques[0]["type"], json!("image"));
        assert_eq!(bloques[0]["mimeType"], json!("image/png"));
        let png = b64_decode(bloques[0]["data"].as_str().unwrap());
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let dec = douno_media_io::png::png_decodificar_rgba(&png).unwrap();
        assert_eq!(&dec.rgba[..4], &[255, 0, 0, 255], "pixel rojo real entregado");
        assert_eq!(perc["media"]["items"][0]["bytes"].as_u64().unwrap() as usize, png.len());
        assert!(perc["media"]["usados_b"].as_u64().unwrap()
            <= perc["media"]["presupuesto_b"].as_u64().unwrap());
        assert!(perc["media"]["tokens_est"].as_u64().unwrap() > 0);
        assert_eq!(perc["media"]["items"][0]["sha256"].as_str().unwrap().len(), 64);
        // media=0 apaga la entrega; presupuesto imposible omite nombrado.
        let (_, sin) = get(&mut p, "/api/ai/perception?lv=3&media=0");
        assert!(sin.get("_media").is_none(), "{sin}");
        assert_eq!(sin["media"]["presupuesto_b"], json!(0));
        let (_, mini) = get(&mut p, "/api/ai/perception?lv=3&media_bytes=10");
        assert!(mini.get("_media").is_none(), "{mini}");
        assert!(mini["media"]["omitidos"].as_u64().unwrap() > 0, "{mini}");
        assert!(mini["abs"].to_string().contains("presupuesto de media"), "{mini}");
        // Fragmento lv5: secuencia de frames + WAV real del tono.
        let (_, frag) = get(&mut p, "/api/ai/perception?lv=5&frag_s=2");
        assert!(frag["fragmento"]["frames_entregados"].as_u64().unwrap() > 0, "{frag}");
        let fb = frag["_media"].as_array().expect("fragmento con _media");
        assert!(fb.iter().any(|b| b["type"] == json!("image")), "{frag}");
        let audio = fb.iter().find(|b| b["type"] == json!("audio")).expect("audio en fragmento");
        assert_eq!(audio["mimeType"], json!("audio/wav"));
        let wav = b64_decode(audio["data"].as_str().unwrap());
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(wav.len(), 44 + 32_000 * 2, "2 s mono 16k PCM16");
        // MCP tools/call: content blocks image tras el texto, sin
        // duplicar base64 dentro del texto.
        let (code, r) = post_ruta(&mut p, "/mcp",
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"edit_ecap","arguments":{"c":"perception.get","a":{"lv":3,"at":0}}}}"#);
        assert_eq!(code, 200, "{r}");
        let content = r["result"]["content"].as_array().unwrap();
        assert!(content.len() >= 2, "{r}");
        assert_eq!(content[0]["type"], json!("text"));
        assert!(!content[0]["text"].as_str().unwrap().contains("\"_media\":"));
        assert_eq!(content[1]["type"], json!("image"));
        assert!(content[1]["data"].as_str().unwrap().starts_with("iVBOR"));
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    /// Medición integral barrera 5: un video sintético completo de
    /// principio a fin por la superficie IA/MCP (catálogo, estado,
    /// percepción texto lv0..6, percepción media con frames PNG
    /// reales del Y4M sintético, intención ECAP, plan dry+apply
    /// multidepartamento con usage declarado, delta, exec, MCP y
    /// reporte). Imprime la tabla bytes/tokens por fase
    /// (`-- --nocapture`); la tabla publicada vive en
    /// MEDICION-TOKENS.md junto a este crate.
    #[test]
    fn medicion_integral_video_sintetico_tabla_por_fase() {
        let (mut p, raiz) = puente_temp("medicion-tokens");
        p.media_root = Some(raiz.clone());
        // Material sintético real registrable (Y4M 64x36@30, 2 s).
        let medio = raiz.join("sintetico.y4m");
        y4m_sintetico(&medio);
        let (code, r) = post_ruta_json(&mut p, "/api/media/register",
            &json!({"path": medio.display().to_string(), "insert": true}));
        assert_eq!(code, 200, "{r}");
        let asset_id = r["media"]["id"].as_str().unwrap().to_string();
        let rev0 = p.session.status().revision;

        // 1) Descubrimiento + estado.
        let (code, _) = get(&mut p, "/api/ai/catalog");
        assert_eq!(code, 200);
        let (code, _) = get(&mut p, "/api/ai/state");
        assert_eq!(code, 200);
        // 2) Percepción texto lv0..6.
        for lv in 0..=6 {
            let (code, _) = get(&mut p, &format!("/api/ai/perception?lv={lv}"));
            assert_eq!(code, 200, "lv{lv}");
        }
        // 3) Percepción media: 4 frames 960x540 + 1 miniatura.
        for at in ["0", "0.5", "1", "1.5"] {
            let (code, ctype, png) = p.handle("GET",
                &format!("/api/frame?asset={asset_id}&at={at}&w=960&h=540"), b"");
            assert_eq!((code, ctype), (200, "image/png"));
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        }
        let (code, _, _) = p.handle("GET",
            &format!("/api/frame?asset={asset_id}&at=0&w=320&h=180"), b"");
        assert_eq!(code, 200);
        // 4) Intención + memoria ECAP.
        let rev = p.session.status().revision;
        let (code, r) = ecap(&mut p, &format!(
            r#"{{"c":"intent.set","base_rev":{rev},"a":{{"meta":"video sintetico de medicion","prot":[]}}}}"#));
        assert_eq!(code, 200, "{r}");
        // 5) Plan dry y apply multidepartamento, con usage declarado
        // por el agente (razonamiento 4321: entra al integral).
        let rev = p.session.status().revision;
        let plan = format!(r#"{{"base_rev":{rev},"goal":"montaje sintetico completo",
          "usage":{{"input_tk":9000,"output_tk":800,"razonamiento_tk":4321,"fuente":"agente-medicion-test"}},
          "ops":[
            {{"c":"ed.split","a":{{"t":1,"c":101,"at":450}}}},
            {{"c":"co.adj","a":{{"n":"exposicion","v":0.3,"tgt":"clip:101"}}}},
            {{"c":"au.adj","a":{{"n":"gain_db","v":-3.0,"tgt":"clip:201"}}}},
            {{"c":"mo.layer","a":{{"id":"titulo","tipo":"texto","texto":"SINTETICO"}}}},
            {{"c":"sub.cue","a":{{"id":"c1","s":0,"f":90,"txt":"hola"}}}},
            {{"c":"vx.node","a":{{"id":"n1","k":"grano","cantidad":0.2}}}},
            {{"c":"d3.obj","a":{{"id":"bola","k":"esfera"}}}},
            {{"c":"ex.out","a":{{"n":"preset","v":"web-1080"}}}}
          ]}}"#);
        let (code, r) = post_ruta(&mut p, "/api/ai/plan",
            &plan.replace("\"goal\"", "\"dry_run\":true,\"goal\""));
        assert_eq!(code, 200, "dry: {r}");
        let (code, r) = post_ruta(&mut p, "/api/ai/plan", &plan);
        assert_eq!(code, 200, "apply: {r}");
        assert_eq!(r["applied"], json!(1), "{r}");
        // 6) Delta desde rev0, exec, MCP tools/list + edit_state.
        let (code, d) = get(&mut p, &format!("/api/ai/state?since={rev0}"));
        assert_eq!(code, 200);
        assert_eq!(d["delta"], json!(1), "{d}");
        let (code, _) = get(&mut p, "/api/ai/exec?since=0");
        assert_eq!(code, 200);
        let (code, _) = post_ruta(&mut p, "/mcp",
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
        assert_eq!(code, 200);
        let (code, _) = post_ruta(&mut p, "/mcp",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"edit_state","arguments":{"since":0}}}"#);
        assert_eq!(code, 200);
        // 7) Reporte integral.
        let (code, b) = get(&mut p, "/api/ai/budget");
        assert_eq!(code, 200, "{b}");
        println!("\n=== MEDICION INTEGRAL VIDEO SINTETICO (barrera 5) ===");
        println!("{}", p.ledger.tabla_markdown());
        println!("compacto: {}", p.ledger.reporte_compacto());
        println!("formulas: {} | {} | {}",
            douno_core::token_ledger::FORMULA_TEXTO,
            douno_core::token_ledger::FORMULA_IMAGEN,
            douno_core::token_ledger::FORMULA_AUDIO);
        // Cada fase del recorrido tiene coste medido > 0.
        for fase in [Fase::Catalogo, Fase::Estado, Fase::Delta, Fase::PercepcionTexto,
                     Fase::PercepcionMedia, Fase::Plan, Fase::Ecap, Fase::Herramienta,
                     Fase::Razonamiento, Fase::Reporte] {
            let t = p.ledger.totales(fase);
            assert!(t.calls > 0 && t.tk() > 0, "fase {} sin coste: {t:?}", fase.clave());
        }
        // Media por resolución: 4x(960x540=765) + 320x180=255.
        assert_eq!(p.ledger.totales(Fase::PercepcionMedia).tk_media, 4 * 765 + 255);
        assert_eq!(p.ledger.totales(Fase::PercepcionMedia).calls, 5);
        // Razonamiento: dry+apply declaran 4321 dos veces.
        assert_eq!(p.ledger.usage_razonamiento_tk, Some(8642));
        assert_eq!(b["usage"]["estado"], json!("reportado"));
        assert_eq!(p.ledger.tk_total(), p.ledger.tk_medido() + 8642);
        assert!(p.ledger.reporte_compacto().len() < 500);
        // Persistencia: el libro sobrevive al reinicio del puente.
        let total_antes = p.ledger.tk_total();
        let session_dir = p.session_dir.clone();
        let shell = p.shell.clone();
        drop(p);
        let session = abrir_o_crear(&session_dir).unwrap();
        let mut p2 = Puente::nuevo(session, session_dir, shell, 0);
        assert_eq!(p2.ledger.tk_total(), total_antes, "ledger persistido");
        // Enforcement: límite bajo bloquea mutación y percepción
        // cara; lecturas y budget.set (subir el límite) siguen.
        let rev = p2.session.status().revision;
        let (code, r) = ecap(&mut p2, &format!(
            r#"{{"c":"budget.set","base_rev":{rev},"a":{{"tk_max":10}}}}"#));
        assert_eq!(code, 200, "{r}");
        let rev = p2.session.status().revision;
        let (code, r) = post_ruta(&mut p2, "/api/ai/plan", &format!(
            r#"{{"base_rev":{rev},"ops":[{{"c":"co.adj","a":{{"n":"exposicion","v":0.1,"tgt":"clip:101"}}}}]}}"#));
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["abst"], json!(1), "plan bloqueado sobre limite: {r}");
        let (code, _) = get(&mut p2, "/api/ai/perception?lv=3");
        assert_eq!(code, 429, "percepcion cara bloqueada");
        let (code, _) = get(&mut p2, "/api/ai/perception?lv=0");
        assert_eq!(code, 200, "lectura barata abierta");
        let rev = p2.session.status().revision;
        let (code, r) = ecap(&mut p2, &format!(
            r#"{{"c":"budget.set","base_rev":{rev},"a":{{"tk_max":1000000}}}}"#));
        assert_eq!(code, 200, "subir limite siempre abierto: {r}");
        let (code, _) = get(&mut p2, "/api/ai/perception?lv=3");
        assert_eq!(code, 200, "percepcion reabierta tras subir limite");
        // budget.usage sin fuente: rechazado, no inventado.
        let (code, r) = ecap(&mut p2,
            r#"{"c":"budget.usage","a":{"razonamiento_tk":5}}"#);
        assert_eq!(code, 400, "{r}");
        drop(p2);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn lift_extract_rampa_curva_y_organizacion() {
        let (mut p, raiz) = puente_temp("arq-edicion");
        let plan = |p: &mut Puente, ops: &str| {
            let rev = p.session.status().revision;
            post_ruta(p, "/api/ai/plan",
                &format!(r#"{{"base_rev":{rev},"confirm":true,"ops":[{ops}]}}"#))
        };
        // Sin confirm: abstencion, nada se quita.
        let (code, r) = post_ruta(&mut p, "/api/ai/plan",
            r#"{"base_rev":0,"ops":[{"c":"ed.extract","a":{"s":450,"f":450,"tr":[1,2]}}]}"#);
        assert_eq!(code, 422, "{r}");
        assert_eq!(r["res"][0]["st"], json!("abst"), "{r}");
        // Extract [450,900) en V+A: parte 101 y 201, 103 sube a 450.
        let (code, r) = plan(&mut p, r#"{"c":"ed.extract","a":{"s":450,"f":450,"tr":[1,2]}}"#);
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["applied"], json!(1), "{r}");
        let pr = p.session.project();
        assert_eq!(
            pr.tracks[0].clips.iter().map(|c| (c.id, c.start_frame, c.frames)).collect::<Vec<_>>(),
            vec![(101, 0, 450), (103, 450, 600)]);
        assert_eq!(
            pr.tracks[1].clips.iter().map(|c| (c.start_frame, c.frames)).collect::<Vec<_>>(),
            vec![(0, 450), (450, 600)]);
        // Lift [0,450) solo en video: hueco, audio intacto.
        let (code, r) = plan(&mut p, r#"{"c":"ed.lift","a":{"s":0,"f":450,"tr":[1]}}"#);
        assert_eq!(code, 200, "{r}");
        let pr = p.session.project();
        assert_eq!(pr.tracks[0].clips.len(), 1);
        assert_eq!(pr.tracks[0].clips[0].start_frame, 450);
        assert_eq!(pr.tracks[1].clips.len(), 2);
        // Undo x2 restaura exacto el demo.
        for _ in 0..2 {
            let rev = p.session.status().revision;
            post_ruta(&mut p, "/api/ai/plan",
                &format!(r#"{{"base_rev":{rev},"ops":[{{"c":"jr.undo","a":{{}}}}]}}"#));
        }
        let pr = p.session.project();
        assert_eq!(pr.tracks[0].clips.len(), 2);
        assert_eq!(pr.tracks[1].clips.len(), 1);
        // Rampa curva: journala speed_ramp y borra speed constante.
        let (code, r) = plan(&mut p,
            r#"{"c":"ed.speed","a":{"c":101,"ramp":[[0,0.5],[450,2]]}}"#);
        assert_eq!(code, 200, "{r}");
        let pr = p.session.project();
        assert!(pr.params.contains_key("timeline|clip:101|speed_ramp"), "{:?}", pr.params.keys().collect::<Vec<_>>());
        assert!(!pr.params.contains_key("timeline|clip:101|speed"));
        let consumo = douno_export::consumir_params(pr);
        assert_eq!(consumo.opciones.retimes.len(), 1);
        assert_eq!(consumo.opciones.retimes[0].ramp.keys.len(), 2);
        // Rampa invalida (no empieza en 0): error nombrado.
        let (code, r) = plan(&mut p,
            r#"{"c":"ed.speed","a":{"c":101,"ramp":[[10,1]]}}"#);
        assert_eq!(code, 422, "{r}");
        // Organizacion: clasifica, guarda coleccion y consulta.
        let (code, r) = plan(&mut p,
            r#"{"c":"org.tag","a":{"as":"demo-video","rating":4.5,"tag":"buena"}},
               {"c":"org.save","a":{"nombre":"mejores","regla":{"tag":"buena","rating_min":4}}}"#);
        assert_eq!(code, 200, "{r}");
        let (code, r) = ecap(&mut p, r#"{"c":"org.query","a":{"coleccion":"mejores"}}"#);
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["total"], json!(1), "{r}");
        assert_eq!(r["assets"][0]["id"], json!("demo-video"));
        assert_eq!(r["assets"][0]["usos"].as_array().unwrap().len(), 2, "relaciones: {r}");
        let (code, r) = ecap(&mut p, r#"{"c":"org.query","a":{"usado":false}}"#);
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["total"], json!(0), "ambos assets usados: {r}");
        let (code, _) = ecap(&mut p, r#"{"c":"org.query","a":{"coleccion":"no-existe"}}"#);
        assert_eq!(code, 404);
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }

    #[test]
    fn au_voice_abierta_journala_sintetiza_recibo_y_undo() {
        let (mut p, raiz) = puente_temp("au-voice");
        // Catálogo: 57 voces mexicanas + backend declarado.
        let (code, cat) = get(&mut p, "/api/ai/catalog");
        assert_eq!(code, 200);
        assert_eq!(cat["voces"]["voces"].as_array().unwrap().len(), 57, "{cat}");
        assert_eq!(cat["voces"]["peso_rr_defecto"], json!(2.0), "{cat}");
        assert!(cat["voces"]["voces"].as_array().unwrap().iter().any(|v| v[0] == json!("luma-citlali")), "{cat}");
        assert_eq!(cat["voces"]["emociones_centradas"].as_array().unwrap().len(), 16, "{cat}");
        assert!(cat["ops"].as_array().unwrap().iter().any(|o| o["c"] == json!("au.voice")));
        // Voz inventada, mezcla libre, emoción libre, extremos y
        // extra: journala + WAV + recibo, sin rechazo por tipo.
        let (code, r) = post_ruta(&mut p, "/api/ai/plan",
            r#"{"base_rev":0,"ops":[{"c":"au.voice","a":{
                "catalogo_id":"mi-voz-2099",
                "mezcla":{"inventada":2,"ef_dora":1},
                "velocidad":9.5,"semitonos":-40,
                "emocion":"melancolía cósmica","acento":"marciano",
                "texto":"Hola, soy una voz abierta.","out":"mi-voz.wav",
                "campo_raro":{"x":1}}}]}"#);
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["applied"], json!(1), "{r}");
        assert_eq!(r["voz"]["sintetizado"], json!(1), "{r}");
        assert!(matches!(r["voz"]["backend"].as_str(), Some("kokoro") | Some("fallback_formantes")), "{r}");
        if r["voz"]["backend"] == json!("fallback_formantes") {
            assert!(r["voz"]["motivo_fallback"].is_string(), "{r}");
        }
        let archivo = r["voz"]["archivo"].as_str().unwrap().to_string();
        assert!(std::path::Path::new(&archivo).is_file());
        assert!(std::path::Path::new(r["voz"]["recibo"].as_str().unwrap()).is_file());
        let params = &p.session.project().params;
        assert_eq!(params["voz|proyecto|catalogo_id"], ParamValue::Text { v: "mi-voz-2099".into() });
        assert_eq!(params["voz|proyecto|velocidad"], ParamValue::Num { v: 2.0 });
        assert_eq!(params["voz|proyecto|semitonos"], ParamValue::Num { v: -12.0 });
        assert!(params.contains_key("voz|proyecto|mezcla:inventada"));
        assert!(params["voz|proyecto|perfil_json"].clone() != ParamValue::Text { v: String::new() });
        // Undo quita el perfil journalado exacto (el WAV queda
        // como archivo con recibo, declarado: no se borra material).
        let rev = p.session.status().revision;
        let (code, r) = post_ruta(&mut p, "/api/ai/plan",
            &format!(r#"{{"base_rev":{rev},"ops":[{{"c":"jr.undo","a":{{}}}}]}}"#));
        assert_eq!(code, 200, "{r}");
        assert!(!p.session.project().params.keys().any(|k| k.starts_with("voz|")));
        // Perfil de catálogo sin texto: journala y declara backend.
        let rev = p.session.status().revision;
        let (code, r) = ecap(&mut p, &format!(
            r#"{{"c":"au.voice","base_rev":{rev},"a":{{"catalogo_id":"douno-cine","semitonos":2}}}}"#));
        assert_eq!(code, 200, "{r}");
        assert_eq!(r["voz"]["sintetizado"], json!(0), "{r}");
        assert_eq!(r["voz"]["perfil"]["mezcla_spec"], json!("em_santa:0.6000,am_onyx:0.4000"));
        assert_eq!(r["voz"]["perfil"]["peso_rr"], json!(2.0), "{r}");
        assert_eq!(r["voz"]["perfil"]["modismos_mex"], json!(true), "{r}");
        drop(p);
        std::fs::remove_dir_all(raiz).unwrap();
    }
}
