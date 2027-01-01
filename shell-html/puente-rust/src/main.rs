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
//! - IA/MCP (ver IA-CONECTIVIDAD.md): `GET /api/ai/catalog`,
//!   `GET /api/ai/state?since=rev`, `POST /api/ai/plan`,
//!   `GET /api/mcp/manifest`, `POST /mcp` (tools/list + tools/call).
//!
//! Respuestas JSON: `{ok, rev, undo, redo, latency_ms, error?}` más
//! campos de honestidad (`applied`, `abstained`, `motivo`).
//!
//! Frontera honesta: las intenciones de timeline (add_track, split,
//! move, trim, lock, remove, insert, ripple_trim, roll, slip, slide,
//! undo, redo, snapshot) aplican al journal real. Los parámetros
//! color/audio/motion/vfx/3d/exportación NO tienen `Command` directo
//! en douno-core hoy: el puente se abstiene de forma declarada
//! (`ok:false, abstained:true`, motivo nombrado, rev sin cambio) y
//! registra la nota en memoria (visible en `/api/state`, no
//! persistente). Nunca finge haber aplicado algo que no journaló.

use douno_core::{
    Asset, Clip, ClipMap, Command, MusicMap, OutputProfile, Project, Rational, Track, TrackKind,
    SCHEMA, SR,
};
use douno_session::Session;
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
}

fn uso() -> &'static str {
    "uso: edit-puente [--port N] [--session DIR] [--shell RUTA]\n  \
     --port     puerto en 127.0.0.1 (defecto 47831; 0 = el que asigne el SO)\n  \
     --session  directorio de sesión douno-session (defecto: <crate>/sesion-demo;\n             \
     se crea con proyecto demo si no existe, se reabre si existe)\n  \
     --shell    ruta al index.html (defecto: <crate>/../index.html)"
}

fn parse_args() -> Result<Args, String> {
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut args = Args {
        port: PUERTO_DEFECTO,
        session: crate_dir.join("sesion-demo"),
        shell: crate_dir.join("../index.html"),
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
    Undo,
    Redo,
    Snapshot,
    /// Parámetro sin Command directo en el motor (color/audio/motion/
    /// vfx/3d/exportación...): abstención declarada, nunca fingida.
    Param {
        domain: String,
        name: String,
        #[serde(default)]
        value: Value,
        #[serde(default)]
        target: Value,
    },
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
}

// -------------------------------------------------------------- puente

struct Puente {
    session: Session,
    session_dir: PathBuf,
    shell: PathBuf,
    puerto: u16,
    /// Notas de abstención de esta ejecución del puente (memoria,
    /// no persistentes y NO parte del journal): se declaran así.
    abstenciones: Vec<Value>,
    /// Seq monótono de abstenciones (para delta IA ?ab=seq).
    abst_seq: u64,
    /// Snapshots compactos por revisión retenidos en memoria para
    /// servir delta IA ?since=rev (no sobreviven al reinicio).
    historial: Vec<(u64, Value)>,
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
            "persistente": false,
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
            return match self.session.edit(commands) {
                Ok(()) => (200, self.aplicado(&intent)),
                Err(e) => (422, self.error(format!("el motor rechazó el lote: {e}"))),
            };
        }
        let Some(op) = &intent.op else {
            // Sin op ni commands: superficie (workspace/cabezal/...) o
            // dominio sin Command directo. Abstención declarada.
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
                    "abstención declarada: «{}» (kind={}) no trae op ni commands y \
                     douno-core::Command no tiene comando directo para ese dominio; \
                     registrada como nota del puente (memoria, no persistente), \
                     no aplicada ni journalada; la rev no cambia.",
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
                let motivo = format!(
                    "abstención declarada: douno-core::Command no tiene comando de \
                     parámetro {domain}/{name} (valor {value}, destino {target}); \
                     «{}» queda registrada como nota del puente (memoria, no \
                     persistente) y NO se aplicó ni se journaló; la rev no cambia. \
                     Para aplicarla hace falta un Command tipado de parámetros en \
                     el motor conectado al journal completo.",
                    intent.label
                );
                (200, self.abstener(&intent, motivo))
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
                    Op::Undo | Op::Redo | Op::Snapshot | Op::Param { .. } => unreachable!(),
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
            })).collect::<Vec<_>>(),
            "tracks": p.tracks.iter().map(|t| json!({
                "id": t.id,
                "kind": serde_json::to_value(&t.kind).unwrap_or(Value::Null),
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
        });
        b["abstenciones"] = json!(self.abstenciones);
        b["capacidades"] = json!({
            "aplican_al_journal_real": [
                "add_track", "insert", "remove", "move", "trim", "split",
                "lock", "ripple_trim", "roll", "slip", "slide",
                "undo", "redo", "snapshot", "commands[] (Command de douno-core)"
            ],
            "abstienen_declarado": [
                "param color/audio/motion/vfx/3d/exportación (sin Command de parámetro en douno-core)",
                "intenciones de superficie (workspace/espacio/cabezal/reproducir/pausar)",
                "cualquier kind sin op ni commands"
            ],
        });
        b
    }

    /// Enruta y, si la revisión cambió, retiene su snapshot compacto
    /// para deltas IA. Devuelve (código, content-type, cuerpo).
    fn handle(&mut self, method: &str, raw_path: &str, body: &[u8]) -> (u16, &'static str, Vec<u8>) {
        let r = self.handle_inner(method, raw_path, body);
        self.registrar_estado();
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
                let (code, v) = self.ai_plan(&req, None, body.len());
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
            ("GET", _) | ("POST", _) => json_resp(
                self,
                404,
                self.error(format!(
                    "ruta no encontrada: {method} {path} (rutas: GET /, GET /api/health, GET /api/state, POST /api/intent, GET /api/ai/catalog, GET /api/ai/state, POST /api/ai/plan, GET /api/mcp/manifest, POST /mcp)"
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
const MOTIVO_PARAM: &str = "sin Command de parametro en douno-core; no aplica ni journala";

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

fn arg<'a>(a: &'a Value, claves: &[&str]) -> Option<&'a Value> {
    claves.iter().find_map(|k| a.get(*k))
}
fn arg_u64(a: &Value, claves: &[&str]) -> Option<u64> {
    arg(a, claves).and_then(|v| v.as_u64())
}
fn arg_i64(a: &Value, claves: &[&str]) -> Option<i64> {
    arg(a, claves).and_then(|v| v.as_i64())
}
fn arg_bool(a: &Value, claves: &[&str]) -> Option<bool> {
    arg(a, claves).and_then(|v| {
        v.as_bool()
            .or_else(|| v.as_u64().map(|n| n != 0))
            .or_else(|| v.as_str().map(|s| matches!(s, "true" | "1" | "si" | "sí")))
    })
}
fn arg_str<'a>(a: &'a Value, claves: &[&str]) -> Option<&'a str> {
    arg(a, claves).and_then(|v| v.as_str())
}

/// Una capacidad del catálogo: (código, dominio, intención, args,
/// precondiciones, efecto, reversible, tokens est., estado, sinónimos).
/// Args: `nombre:tipo[rango]unidad`, `?` = opcional. Unidades:
/// f=frame@fps del perfil, s=muestra de audio (source_start), ids u64.
#[allow(clippy::type_complexity)]
const CATALOGO: &[(&str, &str, &str, &str, &str, &str, bool, u64, &str, [&str; 2])] = &[
    ("ed.trk+", "ed", "anadir pista", "id?:u64,k?:v|a", "id libre", "+1 pista vacia", true, 12, "aplica", ["pista nueva,anadir pista", "add track,new track"]),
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
    ("co.adj", "co", "parametro de color (exposicion, ruedas, LUT...)", "n:str,v:num|str,tgt?:str", "-", "ninguno hoy", false, 14, "abst", ["color,exposicion,contraste", "color,exposure,grade"]),
    ("au.adj", "au", "parametro de audio (gain dB, pan, EQ...)", "n:str,v:num|str,tgt?:str", "-", "ninguno hoy", false, 14, "abst", ["audio,volumen,ganancia", "audio,gain,pan"]),
    ("mo.adj", "mo", "parametro motion (opacidad, posicion, keyframes...)", "n:str,v:num|str,tgt?:str", "-", "ninguno hoy", false, 14, "abst", ["motion,opacidad,animacion", "motion,opacity,keyframe"]),
    ("vx.adj", "vx", "parametro VFX/efecto", "n:str,v:num|str,tgt?:str", "-", "ninguno hoy", false, 14, "abst", ["vfx,efecto,filtro", "vfx,effect,filter"]),
    ("d3.adj", "d3", "parametro 3D (transform, material, luz, camara...)", "n:str,v:num|str,tgt?:str", "-", "ninguno hoy", false, 14, "abst", ["3d,camara,luz,material", "3d,camera,light,material"]),
    ("ex.out", "ex", "exportar/entrega (preset, formato, resolucion...)", "n:str,v:num|str,tgt?:str", "-", "ninguno hoy", false, 14, "abst", ["exportar,entregar,render", "export,deliver,render"]),
];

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
        };
        p.registrar_estado();
        p
    }

    /// Retiene el snapshot compacto de la revisión actual (memoria,
    /// máx. MAX_HISTORIAL) para poder servir deltas ?since=rev.
    /// Tras reiniciar solo existe la revisión de arranque: un since
    /// anterior se declara sin delta y se devuelve snapshot compacto.
    fn registrar_estado(&mut self) {
        let rev = self.session.status().revision;
        if self.historial.last().map(|(r, _)| *r) == Some(rev) {
            return;
        }
        let snap = self.estado_compacto();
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
        json!({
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
        })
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
                    o["why"] = json!(MOTIVO_PARAM);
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
            "plan": {"POST /api/ai/plan": "{goal?,base_rev,ops:[{c,a}],dry_run?,allow_partial?,confirm?}",
                     "atomic": "ed.* en 1 rev via Session::edit; jr.* solo; abst/err no aplica parcial salvo allow_partial",
                     "rm": "ed.rm exige confirm:true o a.cf=1"},
            "state_f": {"GET /api/ai/state?since=rev&ab=seq": "delta o snapshot compacto",
                        "tr": "[[tid,v|a,[[cid,as_idx,s,f,ss,lk]]]]", "sel": "null=desconocida, no fingida"},
            "mcp": "POST /mcp tools/list|tools/call edit_catalog|edit_state|edit_plan|edit_apply; GET /api/mcp/manifest",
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
            let v = json!({
                "v": AI_V, "ok": 1, "r": rev, "from": desde, "delta": 1,
                "h": cur["h"], "u": cur["u"], "rd": cur["rd"], "abn": cur["abn"],
                "ch": [], "ab": self.abst_compactas(ab, Some(desde)),
            });
            return (200, con_medicion(v, ref_b, json!({})));
        }
        match self.historial.iter().find(|(r, _)| *r == desde) {
            Some((_, viejo)) => {
                let v = json!({
                    "v": AI_V, "ok": 1, "r": rev, "from": desde, "delta": 1,
                    "h": cur["h"], "u": cur["u"], "rd": cur["rd"], "abn": cur["abn"],
                    "ch": diff_compacto(viejo, &cur),
                    "ab": self.abst_compactas(ab, Some(desde)),
                });
                (200, con_medicion(v, ref_b, json!({})))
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
                    "sin snapshot retenido de rev {desde} (retenidas en memoria: {retenidas}; \
                     el historial no sobrevive al reinicio): snapshot compacto, no delta fingido"
                ));
                v["ab"] = json!(self.abst_compactas(ab, Some(desde)));
                (200, con_medicion(v, ref_b, json!({})))
            }
        }
    }

    /// POST /api/ai/plan (y MCP edit_plan/edit_apply).
    /// `forzar_dry`: Some(true)=solo validar, Some(false)=aplicar.
    fn ai_plan(&mut self, req: &Value, forzar_dry: Option<bool>, req_b: usize) -> (u16, Value) {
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
            "atomic": "ed.*=1 rev (Session::edit); jr.* solo; sin parcial salvo allow_partial",
        });
        if let Some(g) = req.get("goal") {
            v["goal"] = g.clone();
        }
        if dry {
            return (200, con_medicion(v, ref_b, extra_m));
        }
        // Aplicar: registrar abstenciones como nota del puente (igual
        // que /api/intent; memoria, no persistente). En dry_run no.
        for r in res.iter().filter(|r| r["st"] == json!("abst")) {
            let intent = Intent {
                kind: r["c"].as_str().unwrap_or("ai").to_string(),
                label: format!("plan IA {}", r["c"].as_str().unwrap_or("")),
                commands: None,
                op: None,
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

    /// GET /api/mcp/manifest
    fn mcp_manifest(&self) -> Value {
        json!({
            "v": AI_V, "ok": 1, "proto": "mcp-jsonrpc-min",
            "endpoint": "POST /mcp", "transport": "http solo 127.0.0.1",
            "methods": ["initialize", "ping", "tools/list", "tools/call"],
            "tools": mcp_tools(),
            "catalog": "GET /api/ai/catalog (codigos, args, abstenciones)",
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
        let id = req.get("id").cloned();
        let metodo = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
        if id.is_none() {
            return (204, vec![]); // notificación: sin respuesta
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
                "instructions": "edit_catalog primero (codigos cortos), edit_state ?since para delta, edit_plan dry-run, edit_apply atomico. Param color/audio/motion/vfx/3d/export abstiene declarado.",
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
                        self.ai_plan(&plan, Some(nombre == "edit_plan"), req_b)
                    }
                    otro => {
                        return rpc_err(
                            id,
                            -32602,
                            &format!("tool desconocida: {otro} (edit_catalog|edit_state|edit_plan|edit_apply)"),
                        )
                    }
                };
                let es_error = code >= 400 || valor["ok"] == json!(0);
                // Solo content text compacto: añadir structuredContent
                // duplicaria el payload y los tokens que se quieren ahorrar.
                ok(json!({
                    "content": [{"type": "text", "text": serde_json::to_string(&valor).unwrap_or_default()}],
                    "isError": es_error,
                }))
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
        {"name": "edit_apply", "description": "Aplica plan atomico en 1 revision; abst/err bloquea salvo allow_partial; ed.rm exige confirm.",
         "inputSchema": plan_schema},
    ])
}

/// Diff entre dos snapshots compactos: entradas
/// ["tr+",tid,kind] ["tr-",tid] ["tr~",tid,kind]
/// ["c+",tid,clip] ["c-",tid,cid] ["c~",tid,clip] ["pf",pf] ["as",as]
fn diff_compacto(viejo: &Value, nuevo: &Value) -> Value {
    let mut ch: Vec<Value> = vec![];
    if viejo["pf"] != nuevo["pf"] {
        ch.push(json!(["pf", nuevo["pf"]]));
    }
    if viejo["as"] != nuevo["as"] {
        ch.push(json!(["as", nuevo["as"]]));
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
    json!(ch)
}

enum OpPlan {
    Cmd(Command),
    Journal(&'static str),
    Abst(String),
    Err(String),
}

/// Traduce {c,a cortos} a Command usando la simulación para ids
/// automáticos. Errores de forma/precondición declarada aquí; las
/// reglas del motor las juzga apply_batch sobre el clon.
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
        "jr.undo" => OpPlan::Journal("undo"),
        "jr.redo" => OpPlan::Journal("redo"),
        "jr.snap" => OpPlan::Journal("snapshot"),
        "co.adj" | "au.adj" | "mo.adj" | "vx.adj" | "d3.adj" | "ex.out" => {
            let n = arg_str(a, &["n", "name"]).unwrap_or("?");
            OpPlan::Abst(format!("{c}/{n}: {MOTIVO_PARAM}"))
        }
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

// ----------------------------------------------------------------- HTTP

fn razon(code: u16) -> &'static str {
    match code {
        200 => "OK",
        204 => "No Content",
        409 => "Conflict",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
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
                _ => {}
            }
        }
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
    let st = puente.session.status();
    println!(
        "edit-puente escuchando en http://127.0.0.1:{puerto}/ (solo localhost)\n  \
         shell:   {}\n  sesión:  {} (rev {}, undo {}, redo {})\n  \
         API:     GET /api/health · GET /api/state · POST /api/intent\n  \
         IA:      GET /api/ai/catalog · GET /api/ai/state?since=rev · POST /api/ai/plan · POST /mcp",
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
    fn parametros_y_superficie_abstienen_sin_tocar_la_rev() {
        let (mut p, raiz) = puente_temp("abstencion");
        for cuerpo in [
            r#"{"kind":"color","label":"Exposición +0.3","op":{"type":"param","domain":"color","name":"exposure","value":0.3}}"#,
            r#"{"kind":"audio","label":"Fader diálogo","op":{"type":"param","domain":"audio","name":"gain_db","value":-6.0,"target":"A1"}}"#,
            r#"{"kind":"motion","label":"Opacidad título","op":{"type":"param","domain":"motion","name":"opacity","value":0.8}}"#,
            r#"{"kind":"color","label":"Rueda Lift"}"#,
            r#"{"kind":"workspace","label":"Workspace Color"}"#,
        ] {
            let (code, r) = post(&mut p, cuerpo);
            assert_eq!(code, 200, "{r}");
            assert_eq!(r["ok"], json!(false), "{r}");
            assert_eq!(r["abstained"], json!(true), "{r}");
            assert_eq!(r["applied"], json!(false), "{r}");
            assert_eq!(r["rev"], json!(0), "la abstención no journala: {r}");
            assert!(r["error"].as_str().unwrap().contains("abstención declarada"));
        }
        let (_, estado) = get(&mut p, "/api/state");
        assert_eq!(estado["abstenciones"].as_array().unwrap().len(), 5);
        assert_eq!(estado["abstenciones"][0]["persistente"], json!(false));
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
    fn ia_catalogo_compacto_codigos_unicos_y_abstenciones_marcadas() {
        let (mut p, raiz) = puente_temp("ia-catalogo");
        let (code, cat) = get(&mut p, "/api/ai/catalog");
        assert_eq!(code, 200);
        assert_eq!(cat["v"], json!(1));
        let ops = cat["ops"].as_array().unwrap();
        assert_eq!(ops.len(), 20);
        let mut codigos: Vec<&str> = ops.iter().map(|o| o["c"].as_str().unwrap()).collect();
        codigos.sort_unstable();
        codigos.dedup();
        assert_eq!(codigos.len(), ops.len(), "códigos únicos");
        for esperado in ["ed.split", "ed.rm", "jr.undo", "co.adj", "ex.out"] {
            assert!(codigos.contains(&esperado), "falta {esperado}");
        }
        for o in ops {
            for campo in ["c", "d", "i", "a", "pre", "ef", "rv", "tk", "st", "syn"] {
                assert!(o.get(campo).is_some(), "{} sin {campo}", o["c"]);
            }
            if o["st"] == json!("abst") {
                assert!(o["why"].as_str().unwrap().contains("sin Command"), "{o}");
            }
        }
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
        assert_eq!(r["res"][2]["st"], json!("abst"));
        assert_eq!(r["n"][0]["a"]["nid"], json!(102), "plan normalizado");
        assert!(r["m"]["plan_tk"].as_u64().unwrap() > 0);
        assert!(r["m"]["req_tk"].as_u64().unwrap() > 0);
        let (_, st) = get(&mut p, "/api/ai/state");
        assert_eq!(st["r"], json!(0));
        assert_eq!(st["abn"], json!(0), "dry_run sin efectos ni en notas");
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
    fn ia_plan_abstencion_param_no_aplica_parcial_salvo_explicito() {
        let (mut p, raiz) = puente_temp("ia-parcial");
        let plan = r#"{"base_rev":0,"ops":[
            {"c":"ed.split","a":{"t":1,"c":101,"at":450}},
            {"c":"au.adj","a":{"n":"gain_db","v":-6}}]}"#;
        let (code, r) = post_ruta(&mut p, "/api/ai/plan", plan);
        assert_eq!(code, 422, "{r}");
        assert_eq!(r["applied"], json!(0));
        assert_eq!(r["res"][1]["st"], json!("abst"));
        let (_, st) = get(&mut p, "/api/ai/state");
        assert_eq!(st["r"], json!(0), "sin parcial silencioso: split tampoco entró");
        assert_eq!(st["abn"], json!(1), "abstención registrada como nota");
        // Con allow_partial explícito aplica solo lo aplicable y lo declara.
        let plan_parcial = r#"{"base_rev":0,"allow_partial":true,"ops":[
            {"c":"ed.split","a":{"t":1,"c":101,"at":450}},
            {"c":"au.adj","a":{"n":"gain_db","v":-6}}]}"#;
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
        assert_eq!(man["tools"].as_array().unwrap().len(), 4);

        let (code, r) = post_ruta(
            &mut p, "/mcp",
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
        );
        assert_eq!(code, 200);
        let nombres: Vec<&str> = r["result"]["tools"].as_array().unwrap()
            .iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(nombres, ["edit_catalog", "edit_state", "edit_plan", "edit_apply"]);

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

        // edit_apply aplica; abstención param => isError con motivo, sin parcial.
        let (_, r) = post_ruta(
            &mut p, "/mcp",
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"edit_apply","arguments":{"base_rev":0,"ops":[{"c":"ed.split","a":{"t":1,"c":101,"at":450}},{"c":"vx.adj","a":{"n":"blur","v":5}}]}}}"#,
        );
        assert_eq!(r["result"]["isError"], json!(true), "{r}");
        assert_eq!(mcp_valor(&r)["applied"], json!(0));
        assert_eq!(mcp_valor(&r)["r"], json!(0));

        let (_, r) = post_ruta(
            &mut p, "/mcp",
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"edit_apply","arguments":{"base_rev":0,"ops":[{"c":"ed.split","a":{"t":1,"c":101,"at":450}}]}}}"#,
        );
        assert_eq!(r["result"]["isError"], json!(false), "{r}");
        assert_eq!(mcp_valor(&r)["r"], json!(1));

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
}
