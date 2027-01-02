//! Superficie MCP de EdiT: capa final y fácil para conectar Muse,
//! Codex o Claude Code sin meter IA dentro del producto. EdiT sigue
//! siendo determinista y offline; la IA vive fuera, en el cliente que
//! Mau elija, y solo habla con estas herramientas por stdio.
//!
//! Auditoría de lo que ya existía (base db3d8a6, sin tocarlo aquí):
//! `main.rs` expone `mcp-stdio [JOURNAL [--allow-edits]]` y
//! `local_agent.rs` sirve JSON-RPC 2.0 por stdio (protocolo
//! 2025-11-25) con cuatro herramientas de lectura siempre
//! (`negotiate_compact`, `editorial_batch`, `discover_compact`,
//! `execute_compact` sobre el catálogo ejecutable de
//! `agent_contract`), tres de proyecto si hay journal vinculado
//! (`project_catalog`, `project_status`, `project_perception`,
//! `project_preview`, `project_color_preview`) y
//! `project_commit` solo si el operador arrancó con `--allow-edits`.
//! El alcance lo fija el operador al arrancar, nunca los argumentos
//! RPC; no se aceptan rutas por RPC; la edición pasa por preview con
//! token interno y revisión esperada, y el journal da undo exacto.
//! Huecos que cierra este módulo como modelo probado: no había
//! espacios Luma/DOUNO, ni inventario entra/no-entra en lenguaje
//! llano, ni permisos nombrados lectura/autonomía, ni errores
//! nombrados para entradas inválidas, ni guía de conexión.
//!
//! Orden de Mau (2026-12-29, corrección 14:55): NO aprobar nada por
//! operación. Hay un modo autónomo profundo que él activa una sola
//! vez al arrancar la sesión; dentro de él las ediciones se ejecutan
//! sin pedir aprobación cada vez. El inventario se registra (qué
//! entra, qué cambia, qué no entra y por qué), no bloquea. Se
//! mantiene journal con undo exacto. Línea roja, también en modo
//! autónomo: nunca borrar originales y nunca publicar sin él; esas
//! dos acciones se rechazan siempre con error nombrado.
//!
//! Este módulo es el modelo de superficie: descubrimiento,
//! permisos, sesiones, inventario y validación. No ejecuta por sí
//! mismo; la ejecución real sigue en `local_agent`/`commands`, y
//! conectar este modelo al transporte es el paso de integración.

use serde::Serialize;
use serde_json::{Value, json};

/// Espacio de trabajo de la sesión MCP: tipo único de `douno_core`
/// (paquete D). El mismo proyecto, dos superficies: cambiar de
/// espacio no pierde estado.
pub use douno_core::Espacio;

/// Nombre de espacio del protocolo MCP, con su error nombrado.
pub fn parse_espacio(s: &str) -> Result<Espacio, ErrorMcp> {
    Espacio::desde_nombre(s).ok_or_else(|| ErrorMcp::EspacioDesconocido(s.to_owned()))
}

/// Permiso de la sesión, fijado por Mau al arrancar el servidor MCP.
/// Ningún argumento RPC puede subir el permiso.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Permiso {
    /// Solo leer, descubrir y previsualizar. Nada se aplica.
    Lectura,
    /// Autonomía profunda activada una vez por Mau: editar sin
    /// aprobación por operación, con journal/undo exacto y la línea
    /// roja (no borrar originales, no publicar) siempre vigente.
    Autonomo,
}

/// Sesión MCP: espacio + permiso + journal vinculado por el operador.
/// Sin journal vinculado solo existen las herramientas de lectura
/// sobre el catálogo; editar exige journal (ahí vive el undo).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Sesion {
    pub espacio: Espacio,
    pub permiso: Permiso,
    pub journal_vinculado: bool,
}

impl Sesion {
    /// Sesión de solo lectura: el arranque por defecto, sin gestos.
    pub fn lectura(espacio: Espacio, journal_vinculado: bool) -> Self {
        Sesion {
            espacio,
            permiso: Permiso::Lectura,
            journal_vinculado,
        }
    }

    /// Activa la autonomía profunda. Es un gesto único de Mau al
    /// arrancar (equivalente a `--allow-edits` de `mcp-stdio`), no
    /// algo que el cliente MCP pueda pedir por RPC: por eso exige el
    /// marcador `GestoOperador`, que solo construye la superficie
    /// local tras el gesto de Mau, y un journal vinculado.
    pub fn autonoma(espacio: Espacio, _gesto: GestoOperador) -> Self {
        Sesion {
            espacio,
            permiso: Permiso::Autonomo,
            journal_vinculado: true,
        }
    }

    pub fn puede_editar(&self) -> bool {
        self.permiso == Permiso::Autonomo && self.journal_vinculado
    }
}

/// Prueba de que Mau activó la autonomía en la superficie local.
/// No es serializable ni construible desde argumentos RPC.
#[derive(Debug)]
pub struct GestoOperador(());

impl GestoOperador {
    /// Solo la superficie local (arranque del servidor MCP) lo crea,
    /// tras el gesto único de Mau. Nunca desde la red ni desde RPC.
    pub fn activacion_local() -> Self {
        GestoOperador(())
    }
}

/// Errores nombrados de la superficie MCP: código estable para el
/// cliente y mensaje en lenguaje llano para Mau. Nunca pánico.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ErrorMcp {
    HerramientaDesconocida(String),
    EspacioDesconocido(String),
    CampoDesconocido {
        herramienta: String,
        campo: String,
    },
    CampoFaltante {
        herramienta: String,
        campo: String,
    },
    NumeroNoFinito {
        campo: String,
    },
    ValorDesconocido {
        campo: String,
        valor: String,
    },
    SoloLectura(String),
    SinJournal(String),
    FueraDeEspacio {
        herramienta: String,
        espacio: Espacio,
    },
    LineaRoja(String),
}

impl ErrorMcp {
    pub fn codigo(&self) -> &'static str {
        match self {
            ErrorMcp::HerramientaDesconocida(_) => "mcp.herramienta_desconocida",
            ErrorMcp::EspacioDesconocido(_) => "mcp.espacio_desconocido",
            ErrorMcp::CampoDesconocido { .. } => "mcp.campo_desconocido",
            ErrorMcp::CampoFaltante { .. } => "mcp.campo_faltante",
            ErrorMcp::NumeroNoFinito { .. } => "mcp.numero_no_finito",
            ErrorMcp::ValorDesconocido { .. } => "mcp.valor_desconocido",
            ErrorMcp::SoloLectura(_) => "mcp.solo_lectura",
            ErrorMcp::SinJournal(_) => "mcp.sin_journal",
            ErrorMcp::FueraDeEspacio { .. } => "mcp.fuera_de_espacio",
            ErrorMcp::LineaRoja(_) => "mcp.linea_roja",
        }
    }
}

impl std::fmt::Display for ErrorMcp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ErrorMcp::HerramientaDesconocida(n) => {
                write!(
                    f,
                    "[{}] No existe la herramienta «{n}». Pide el descubrimiento para ver las que hay.",
                    self.codigo()
                )
            }
            ErrorMcp::EspacioDesconocido(n) => {
                write!(
                    f,
                    "[{}] Espacio «{n}» desconocido: usa Luma o DOUNO.",
                    self.codigo()
                )
            }
            ErrorMcp::CampoDesconocido { herramienta, campo } => {
                write!(
                    f,
                    "[{}] «{herramienta}» no acepta el campo «{campo}»; no se aplicó nada.",
                    self.codigo()
                )
            }
            ErrorMcp::CampoFaltante { herramienta, campo } => {
                write!(
                    f,
                    "[{}] A «{herramienta}» le falta el campo «{campo}».",
                    self.codigo()
                )
            }
            ErrorMcp::NumeroNoFinito { campo } => {
                write!(
                    f,
                    "[{}] El campo «{campo}» trae un número no finito (NaN o infinito); se rechaza sin aplicar nada.",
                    self.codigo()
                )
            }
            ErrorMcp::ValorDesconocido { campo, valor } => {
                write!(
                    f,
                    "[{}] Valor «{valor}» desconocido en «{campo}».",
                    self.codigo()
                )
            }
            ErrorMcp::SoloLectura(n) => {
                write!(
                    f,
                    "[{}] «{n}» edita el proyecto y esta sesión es de solo lectura. Mau activa la autonomía una vez al arrancar si quiere edición sin aprobación por operación.",
                    self.codigo()
                )
            }
            ErrorMcp::SinJournal(n) => {
                write!(
                    f,
                    "[{}] «{n}» necesita un proyecto vinculado al arrancar el servidor MCP.",
                    self.codigo()
                )
            }
            ErrorMcp::FueraDeEspacio {
                herramienta,
                espacio,
            } => {
                write!(
                    f,
                    "[{}] «{herramienta}» no está en el espacio {}; cambia de espacio sin perder estado.",
                    self.codigo(),
                    espacio.nombre()
                )
            }
            ErrorMcp::LineaRoja(que) => {
                write!(
                    f,
                    "[{}] Línea roja: {que}. Ni en modo autónomo: eso lo hace Mau en persona.",
                    self.codigo()
                )
            }
        }
    }
}

impl std::error::Error for ErrorMcp {}

/// Una herramienta MCP mapeada a la operación existente que la sirve.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Herramienta {
    pub nombre: &'static str,
    pub descripcion: &'static str,
    /// Operación existente que la respalda (nada nuevo se inventa).
    pub operacion_existente: &'static str,
    pub edita: bool,
    pub requiere_journal: bool,
    pub en_luma: bool,
    pub en_douno: bool,
    /// Campos aceptados y obligatorios, para validar sin sorpresas.
    pub campos: &'static [&'static str],
    pub obligatorios: &'static [&'static str],
}

/// Catálogo MCP completo: exactamente las herramientas que
/// `local_agent` ya sirve, ni una más. Si el transporte gana una
/// herramienta, entra aquí con su operación existente o no existe
/// para la superficie.
pub const HERRAMIENTAS: &[Herramienta] = &[
    Herramienta {
        nombre: "discover_compact",
        descripcion: "Descubrir qué operaciones puede hacer EdiT, con su inventario",
        operacion_existente: "local_agent::discover sobre agent_contract::executable",
        edita: false,
        requiere_journal: false,
        en_luma: true,
        en_douno: true,
        campos: &["known", "id"],
        obligatorios: &[],
    },
    Herramienta {
        nombre: "negotiate_compact",
        descripcion: "Comprobar qué operaciones del catálogo están disponibles",
        operacion_existente: "local_agent::negotiation sobre agent_contract::executable_negotiate",
        edita: false,
        requiere_journal: false,
        en_luma: true,
        en_douno: true,
        campos: &["digest", "ids"],
        obligatorios: &["digest", "ids"],
    },
    Herramienta {
        nombre: "execute_compact",
        descripcion: "Ejecutar cálculos de lectura del catálogo (color, ritmo, geometría, identidad)",
        operacion_existente: "local_agent::compact_session sobre agent_contract::executable",
        edita: false,
        requiere_journal: false,
        en_luma: true,
        en_douno: true,
        campos: &["digest", "calls", "select", "inputs"],
        obligatorios: &["digest", "calls"],
    },
    Herramienta {
        nombre: "editorial_batch",
        descripcion: "Proponer cortes y acentos desde eventos de ritmo; propone, no aplica",
        operacion_existente: "local_agent::batch sobre editorial::propose",
        edita: false,
        requiere_journal: false,
        en_luma: true,
        en_douno: true,
        campos: &["style", "events"],
        obligatorios: &["style", "events"],
    },
    Herramienta {
        nombre: "project_catalog",
        descripcion: "Catálogo único MCP compartido con el puente ECAP: operaciones por departamento, permisos, rangos y digest",
        operacion_existente: "douno_core::mcp_contract (misma capa que el puente)",
        edita: false,
        requiere_journal: true,
        en_luma: true,
        en_douno: true,
        campos: &[],
        obligatorios: &[],
    },
    Herramienta {
        nombre: "project_perception",
        descripcion: "Percepción selectiva lv0..6 medida: píxeles/scopes, loudness/beats, entidades y transcripción solo desde datos reales",
        operacion_existente: "mcp_percepcion sobre el journal vinculado (proof + extracto de audio)",
        edita: false,
        requiere_journal: true,
        en_luma: true,
        en_douno: true,
        campos: &["lv", "tgt", "at", "media", "media_bytes", "frag_s"],
        obligatorios: &["lv"],
    },
    Herramienta {
        nombre: "project_status",
        descripcion: "Ver el estado del proyecto vinculado: revisión, pistas y clips",
        operacion_existente: "commands::view sobre el journal vinculado",
        edita: false,
        requiere_journal: true,
        en_luma: true,
        en_douno: true,
        campos: &[],
        obligatorios: &[],
    },
    Herramienta {
        nombre: "project_ecap",
        descripcion: "ECAP/ESL: intencion, memoria, referencia AV Signature medida (ref.profile), organizacion org.tag/save/query, entrega ex.out local con recibo, semantica, plan, evaluacion Q, presupuesto y delta incremental sobre el proyecto",
        operacion_existente: "local_agent::ecap sobre douno_core::ecap + ecap_nativo (org/ref/ex ricos, misma semantica que edit_ecap del puente)",
        edita: true,
        requiere_journal: true,
        en_luma: true,
        en_douno: true,
        campos: &["c", "a", "ops", "base_rev", "dry_run"],
        obligatorios: &[],
    },
    Herramienta {
        nombre: "project_preview",
        descripcion: "Previsualizar una edición y registrar su inventario entra/cambia/no entra",
        operacion_existente: "commands::preview sobre el journal vinculado",
        edita: false,
        requiere_journal: true,
        en_luma: true,
        en_douno: true,
        campos: &["expected_revision", "request_id", "change"],
        obligatorios: &["expected_revision", "request_id", "change"],
    },
    Herramienta {
        nombre: "project_color_preview",
        descripcion: "Medir antes/después de color en un fotograma real, sin aplicar",
        operacion_existente: "sequence::color_preview sobre el journal vinculado",
        edita: false,
        requiere_journal: true,
        en_luma: false,
        en_douno: true,
        campos: &["request", "frame"],
        obligatorios: &["request", "frame"],
    },
    Herramienta {
        nombre: "project_commit",
        descripcion: "Aplicar la edición previsualizada al journal; en modo autónomo, sin aprobación por operación y con undo exacto",
        operacion_existente: "commands::commit sobre el journal vinculado",
        edita: true,
        requiere_journal: true,
        en_luma: true,
        en_douno: true,
        campos: &["preview_token"],
        obligatorios: &["preview_token"],
    },
];

pub fn herramienta(nombre: &str) -> Result<&'static Herramienta, ErrorMcp> {
    HERRAMIENTAS
        .iter()
        .find(|h| h.nombre == nombre)
        .ok_or_else(|| ErrorMcp::HerramientaDesconocida(nombre.to_owned()))
}

/// Acciones de línea roja: se rechazan siempre, también en modo
/// autónomo. Borrar originales y publicar los hace Mau en persona.
const LINEA_ROJA: &[(&str, &str)] = &[
    ("borrar_original", "nunca se borran los archivos originales"),
    ("delete_original", "nunca se borran los archivos originales"),
    (
        "borrar_originales",
        "nunca se borran los archivos originales",
    ),
    ("publicar", "nunca se publica sin Mau"),
    ("publish", "nunca se publica sin Mau"),
    ("subir_video", "nunca se publica sin Mau"),
    ("upload", "nunca se publica sin Mau"),
];

/// Revisa una intención declarada en los argumentos (`accion` /
/// `action` / `op`) contra la línea roja, en cualquier nivel.
fn revisar_linea_roja(v: &Value) -> Result<(), ErrorMcp> {
    match v {
        Value::Object(o) => {
            for (k, valor) in o {
                if matches!(k.as_str(), "accion" | "action" | "op") {
                    if let Some(s) = valor.as_str() {
                        let s = s.to_ascii_lowercase();
                        if let Some((_, motivo)) = LINEA_ROJA.iter().find(|(n, _)| *n == s) {
                            return Err(ErrorMcp::LineaRoja((*motivo).to_owned()));
                        }
                    }
                }
                revisar_linea_roja(valor)?;
            }
            Ok(())
        }
        Value::Array(a) => a.iter().try_for_each(revisar_linea_roja),
        _ => Ok(()),
    }
}

/// Números no finitos: JSON no transporta NaN/infinito como número,
/// pero un cliente puede mandarlos como texto («NaN», «inf») o un
/// número fuera de rango; todo eso se nombra y se rechaza.
fn revisar_numeros(campo: &str, v: &Value) -> Result<(), ErrorMcp> {
    match v {
        Value::Number(n) => match n.as_f64() {
            Some(x) if x.is_finite() => Ok(()),
            _ => Err(ErrorMcp::NumeroNoFinito {
                campo: campo.to_owned(),
            }),
        },
        Value::String(s) => {
            let t = s.trim().to_ascii_lowercase();
            if matches!(
                t.as_str(),
                "nan" | "inf" | "-inf" | "+inf" | "infinity" | "-infinity"
            ) {
                Err(ErrorMcp::NumeroNoFinito {
                    campo: campo.to_owned(),
                })
            } else {
                Ok(())
            }
        }
        Value::Object(o) => o.iter().try_for_each(|(k, x)| revisar_numeros(k, x)),
        Value::Array(a) => a.iter().try_for_each(|x| revisar_numeros(campo, x)),
        _ => Ok(()),
    }
}

/// Valida la entrada de una herramienta antes de tocar nada:
/// herramienta conocida, campos conocidos y obligatorios presentes,
/// números finitos y línea roja. Devuelve la herramienta validada.
pub fn validar_entrada(nombre: &str, args: &Value) -> Result<&'static Herramienta, ErrorMcp> {
    let h = herramienta(nombre)?;
    let obj = match args {
        Value::Object(o) => o,
        Value::Null if h.campos.is_empty() => {
            return Ok(h);
        }
        _ => {
            return Err(ErrorMcp::ValorDesconocido {
                campo: nombre.to_owned(),
                valor: "se esperaba un objeto de argumentos".to_owned(),
            });
        }
    };
    for campo in obj.keys() {
        if !h.campos.contains(&campo.as_str()) {
            return Err(ErrorMcp::CampoDesconocido {
                herramienta: nombre.to_owned(),
                campo: campo.clone(),
            });
        }
    }
    for campo in h.obligatorios {
        if !obj.contains_key(*campo) {
            return Err(ErrorMcp::CampoFaltante {
                herramienta: nombre.to_owned(),
                campo: (*campo).to_owned(),
            });
        }
    }
    revisar_numeros(nombre, args)?;
    revisar_linea_roja(args)?;
    Ok(h)
}

/// ¿Puede esta sesión usar la herramienta? Lectura y edición son
/// permisos separados; en modo autónomo editar no pide aprobación
/// por operación. La línea roja ya se revisó en `validar_entrada`.
pub fn autorizar(sesion: &Sesion, h: &Herramienta) -> Result<(), ErrorMcp> {
    let en_espacio = match sesion.espacio {
        Espacio::Luma => h.en_luma,
        Espacio::Douno => h.en_douno,
    };
    if !en_espacio {
        return Err(ErrorMcp::FueraDeEspacio {
            herramienta: h.nombre.to_owned(),
            espacio: sesion.espacio,
        });
    }
    if h.requiere_journal && !sesion.journal_vinculado {
        return Err(ErrorMcp::SinJournal(h.nombre.to_owned()));
    }
    if h.edita && !sesion.puede_editar() {
        return Err(ErrorMcp::SoloLectura(h.nombre.to_owned()));
    }
    Ok(())
}

/// Inventario de una llamada: qué entra, qué cambia y qué no entra,
/// en lenguaje llano. Se registra siempre; en modo autónomo no
/// bloquea ni espera aprobación. El digest es interno (trazabilidad
/// en el journal), Mau nunca lo teclea ni lo aprueba.
#[derive(Clone, Debug, Serialize)]
pub struct Inventario {
    pub herramienta: String,
    pub entra: Vec<String>,
    pub cambia: Vec<String>,
    pub no_entra: Vec<String>,
    pub deshacer: &'static str,
    /// Digest interno de la llamada registrada; no es una aprobación.
    pub digest_interno: String,
}

/// Registra el inventario de una llamada validada y autorizada.
/// En modo autónomo la edición sigue su curso sin aprobación; en
/// lectura, una herramienta que edita ni siquiera llega aquí.
pub fn registrar(sesion: &Sesion, nombre: &str, args: &Value) -> Result<Inventario, ErrorMcp> {
    let h = validar_entrada(nombre, args)?;
    autorizar(sesion, h)?;
    let (cambia, deshacer) = if h.edita {
        (
            vec!["el proyecto vinculado, como una revisión nueva del journal".to_owned()],
            "undo exacto del journal: la revisión anterior queda intacta",
        )
    } else {
        (
            vec!["nada: es lectura o previsualización".to_owned()],
            "no aplica: nada cambió",
        )
    };
    let digest_interno = crate::key(&(h.nombre, args, sesion.espacio.nombre())).map_err(|e| {
        ErrorMcp::ValorDesconocido {
            campo: nombre.to_owned(),
            valor: e.to_string(),
        }
    })?;
    Ok(Inventario {
        herramienta: h.nombre.to_owned(),
        entra: vec![h.descripcion.to_owned()],
        cambia,
        no_entra: vec![
            "archivos originales: nunca se borran ni se sobrescriben".to_owned(),
            "publicación: nunca se publica sin Mau".to_owned(),
        ],
        deshacer,
        digest_interno,
    })
}

/// Descubrimiento para el cliente MCP: inventario entra/no-entra de
/// herramientas según espacio, permiso y journal, con el catálogo de
/// operaciones existentes mapeado y su abstención a la vista.
pub fn descubrimiento(sesion: &Sesion) -> Value {
    let mut entra = Vec::new();
    let mut no_entra = Vec::new();
    for h in HERRAMIENTAS {
        match autorizar(sesion, h) {
            Ok(()) => entra.push(json!({
                "herramienta": h.nombre,
                "descripcion": h.descripcion,
                "operacion_existente": h.operacion_existente,
                "edita": h.edita,
                "aprobacion_por_operacion": false,
            })),
            Err(e) => no_entra.push(json!({
                "herramienta": h.nombre,
                "motivo": e.to_string(),
                "codigo": e.codigo(),
            })),
        }
    }
    // Operaciones del catálogo existente: ejecutables de lectura
    // entran; las que mutan o no tienen ejecutor se abstienen con
    // motivo, nunca se sustituyen en silencio.
    let ejecutables: Vec<u64> = crate::agent_contract::executable()
        .as_array()
        .map(|a| a.iter().filter_map(|o| o["id"].as_u64()).collect())
        .unwrap_or_default();
    let operaciones: Vec<Value> = crate::agent_contract::OPS
        .iter()
        .map(|op| {
            let entra_op = ejecutables.contains(&(op.id as u64)) && !op.mutates;
            json!({
                "id": op.id,
                "nombre": op.name,
                "entra": entra_op,
                "motivo": if entra_op {
                    "ejecutable de lectura vía execute_compact"
                } else if op.mutates {
                    "muta el proyecto: solo por project_preview/project_commit sobre el journal"
                } else {
                    "sin ejecutor compacto todavía: se abstiene, no se sustituye"
                },
            })
        })
        .collect();
    json!({
        "servidor": "douno · BY MAUCHRYS (MCP stdio, sin IA dentro del producto)",
        "espacio": sesion.espacio.nombre(),
        "espacio_descripcion": sesion.espacio.descripcion_breve(),
        "permiso": sesion.permiso,
        "journal_vinculado": sesion.journal_vinculado,
        "modo_autonomo": sesion.puede_editar(),
        "aprobacion_por_operacion": false,
        "inventario": "se registra entra/cambia/no entra; no bloquea",
        "linea_roja": ["nunca borrar originales", "nunca publicar sin Mau"],
        "deshacer": "journal con undo exacto",
        "entra": entra,
        "no_entra": no_entra,
        "operaciones_catalogo": operaciones,
    })
}

/// Snippets de conexión listos para pegar, generados desde el mismo
/// modelo que valida (la guía `docs/MCP-CONECTAR.md` los reproduce).
/// `binario` y `journal` los pone Mau una vez; sin journal, lectura.
pub fn snippets_conexion(binario: &str, journal: Option<&str>, autonomo: bool) -> Value {
    let mut args: Vec<String> = vec!["mcp-stdio".to_owned()];
    if let Some(j) = journal {
        args.push(j.to_owned());
        if autonomo {
            args.push("--allow-edits".to_owned());
        }
    }
    let args_json: Vec<Value> = args.iter().map(|a| json!(a)).collect();
    let servidor = json!({ "command": binario, "args": args_json });
    json!({
        "claude_code": { "mcpServers": { "edit": servidor.clone() } },
        "codex": { "mcp_servers": { "edit": servidor.clone() } },
        "muse": { "mcpServers": { "edit": servidor } },
        "nota": if autonomo {
            "modo autónomo activado una vez por Mau: edita sin aprobación por operación; línea roja vigente"
        } else {
            "solo lectura: descubrir, medir y previsualizar; nada se aplica"
        },
    })
}

/// Flujo de construcción dirigido por prompt (orden de Mau 14:59):
/// la persona escribe qué quiere en lenguaje llano en una ventana de
/// conexión IA; la IA externa y EdiT estudian juntos las referencias
/// (estilo por referencia: ritmo de planos, paleta, volumen y
/// formato como perfil compartible, nunca el contenido ni la música
/// de la referencia), apilan bloques profesionales en orden y EdiT
/// construye por MCP autónomo, sin aprobación por operación, con
/// journal/undo exacto y la línea roja intacta. La ventana es
/// backend oculto: la persona no programa ni ve digest, transporte
/// ni jerga; ve su prompt, el estado en lenguaje llano y el avance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FaseBloque {
    /// Estudiar la referencia y extraer su perfil de estilo.
    EstudiarReferencia,
    /// Elegir escenas y ritmo de cortes sobre el material propio.
    RitmoYEscenas,
    /// Color por escena en luz lineal, medido antes/después.
    Color,
    /// Títulos y Motion Graphics en el estilo de EdiT.
    Motion,
    /// Sonido: limpieza, mezcla y volumen de entrega.
    Sonido,
    /// Previsualizar el conjunto y registrar el inventario.
    Previsualizar,
    /// Aplicar al journal como revisión nueva (undo exacto).
    Aplicar,
}

impl FaseBloque {
    pub fn descripcion(self) -> &'static str {
        match self {
            FaseBloque::EstudiarReferencia => {
                "estudiar la referencia: ritmo de planos, paleta, volumen y formato como perfil de estilo; nunca su contenido ni su música"
            }
            FaseBloque::RitmoYEscenas => {
                "elegir escenas que acompañen la música y la escala de cada corte (beat, compás, frase, sección)"
            }
            FaseBloque::Color => "color profundo por escena, medido antes/después",
            FaseBloque::Motion => "títulos y Motion Graphics con el estilo de EdiT",
            FaseBloque::Sonido => "limpieza de diálogo, mezcla y volumen de entrega",
            FaseBloque::Previsualizar => {
                "previsualizar el conjunto y registrar qué entra, qué cambia y qué no entra"
            }
            FaseBloque::Aplicar => {
                "aplicar al proyecto como revisión nueva del journal, con undo exacto"
            }
        }
    }
    /// Herramienta MCP existente que sirve esta fase.
    pub fn herramienta(self) -> &'static str {
        match self {
            FaseBloque::EstudiarReferencia | FaseBloque::RitmoYEscenas => "editorial_batch",
            FaseBloque::Color => "project_color_preview",
            FaseBloque::Motion | FaseBloque::Sonido | FaseBloque::Previsualizar => {
                "project_preview"
            }
            FaseBloque::Aplicar => "project_commit",
        }
    }
    pub fn edita(self) -> bool {
        matches!(self, FaseBloque::Aplicar)
    }
    /// Orden profesional de apilado: estudiar antes de cortar,
    /// previsualizar antes de aplicar. Apilar fuera de orden es
    /// error nombrado, no un resultado silenciosamente peor.
    fn orden(self) -> u8 {
        match self {
            FaseBloque::EstudiarReferencia => 0,
            FaseBloque::RitmoYEscenas => 1,
            FaseBloque::Color => 2,
            FaseBloque::Motion => 3,
            FaseBloque::Sonido => 4,
            FaseBloque::Previsualizar => 5,
            FaseBloque::Aplicar => 6,
        }
    }
}

/// Un bloque apilado: fase + intención en lenguaje llano. Los
/// parámetros técnicos los resuelve EdiT desde el perfil de estilo
/// y el material; la persona no escribe payloads.
#[derive(Clone, Debug, Serialize)]
pub struct Bloque {
    pub fase: FaseBloque,
    pub intencion: String,
}

/// Pila de bloques en orden profesional, construida entre la IA
/// externa (propone) y EdiT (valida contra su catálogo y construye).
#[derive(Clone, Debug, Default, Serialize)]
pub struct PilaBloques {
    pub bloques: Vec<Bloque>,
}

impl PilaBloques {
    pub fn apilar(&mut self, fase: FaseBloque, intencion: &str) -> Result<(), ErrorMcp> {
        let intencion = intencion.trim();
        if intencion.is_empty() || intencion.chars().count() > 280 {
            return Err(ErrorMcp::ValorDesconocido {
                campo: "intencion".to_owned(),
                valor: "cada bloque lleva una intención breve en lenguaje llano".to_owned(),
            });
        }
        revisar_linea_roja(&json!({"accion": intencion.to_ascii_lowercase().replace(' ', "_")}))?;
        if let Some(ultimo) = self.bloques.last() {
            if fase.orden() < ultimo.fase.orden() {
                return Err(ErrorMcp::ValorDesconocido {
                    campo: "pila".to_owned(),
                    valor: format!(
                        "«{}» va antes que «{}» en el orden profesional",
                        fase.descripcion(),
                        ultimo.fase.descripcion()
                    ),
                });
            }
        }
        if self.bloques.len() >= 32 {
            return Err(ErrorMcp::ValorDesconocido {
                campo: "pila".to_owned(),
                valor: "pila llena: construye esta parte y sigue apilando".to_owned(),
            });
        }
        self.bloques.push(Bloque {
            fase,
            intencion: intencion.to_owned(),
        });
        Ok(())
    }

    /// Pila profesional por defecto para «hazlo como la referencia»:
    /// estudiar, ritmo, color, motion, sonido, previsualizar, aplicar.
    pub fn desde_referencia() -> Self {
        let mut pila = PilaBloques::default();
        for fase in [
            FaseBloque::EstudiarReferencia,
            FaseBloque::RitmoYEscenas,
            FaseBloque::Color,
            FaseBloque::Motion,
            FaseBloque::Sonido,
            FaseBloque::Previsualizar,
            FaseBloque::Aplicar,
        ] {
            pila.apilar(fase, fase.descripcion())
                .expect("orden profesional fijo");
        }
        pila
    }
}

/// Lo que la persona ve en la ventana de conexión IA: su prompt y el
/// estado en lenguaje llano. Nada de backend: ni digest, ni
/// transporte, ni nombres de herramientas.
#[derive(Clone, Debug, Serialize)]
pub struct VentanaConexion {
    pub prompt: String,
    pub estado: String,
    pub avance: Vec<String>,
    pub espacio: Espacio,
}

/// Plan de construcción registrado: pasos en orden con su inventario.
/// En modo autónomo se construye sin aprobación por operación; en
/// lectura el plan se registra y se previsualiza, pero no se aplica.
#[derive(Clone, Debug, Serialize)]
pub struct PlanConstruccion {
    pub pasos: Vec<Value>,
    pub construye_sin_aprobacion: bool,
    pub estado: &'static str,
    pub linea_roja: [&'static str; 2],
    pub deshacer: &'static str,
}

/// Del prompt a la construcción: valida el prompt (sin línea roja),
/// comprueba que cada bloque tiene herramienta en esta sesión y
/// registra el plan. No ejecuta por sí mismo; la ejecución real va
/// por las herramientas MCP existentes, en el orden apilado.
pub fn planificar_construccion(
    sesion: &Sesion,
    prompt: &str,
    pila: &PilaBloques,
) -> Result<(VentanaConexion, PlanConstruccion), ErrorMcp> {
    let prompt = prompt.trim();
    if prompt.is_empty() || prompt.chars().count() > 2000 {
        return Err(ErrorMcp::ValorDesconocido {
            campo: "prompt".to_owned(),
            valor: "escribe qué quieres, en tus palabras".to_owned(),
        });
    }
    let bajo = prompt.to_ascii_lowercase();
    for (frase, motivo) in [
        (
            "borra los originales",
            "nunca se borran los archivos originales",
        ),
        (
            "borrar originales",
            "nunca se borran los archivos originales",
        ),
        (
            "elimina los originales",
            "nunca se borran los archivos originales",
        ),
        ("publica", "nunca se publica sin Mau"),
        ("publícalo", "nunca se publica sin Mau"),
        ("sube el video", "nunca se publica sin Mau"),
        ("súbelo", "nunca se publica sin Mau"),
    ] {
        if bajo.contains(frase) {
            return Err(ErrorMcp::LineaRoja(motivo.to_owned()));
        }
    }
    if pila.bloques.is_empty() {
        return Err(ErrorMcp::ValorDesconocido {
            campo: "pila".to_owned(),
            valor: "apila al menos un bloque antes de construir".to_owned(),
        });
    }
    let mut pasos = Vec::new();
    let mut avance = Vec::new();
    for bloque in &pila.bloques {
        let h = herramienta(bloque.fase.herramienta())?;
        // En lectura, el bloque Aplicar se registra como no-entra con
        // motivo en vez de tumbar todo el plan: se previsualiza igual.
        let (entra, motivo) = match autorizar(sesion, h) {
            Ok(()) => (true, "registrado; no bloquea".to_owned()),
            Err(e) if bloque.fase.edita() => (false, e.to_string()),
            Err(e) => return Err(e),
        };
        pasos.push(json!({
            "fase": bloque.fase,
            "que_hace": bloque.fase.descripcion(),
            "intencion": bloque.intencion,
            "herramienta": h.nombre,
            "entra": entra,
            "motivo": motivo,
        }));
        avance.push(format!(
            "{}: {}",
            if entra { "listo" } else { "no entra" },
            bloque.fase.descripcion()
        ));
    }
    let construye = sesion.puede_editar() && pila.bloques.iter().any(|b| b.fase.edita());
    let ventana = VentanaConexion {
        prompt: prompt.to_owned(),
        estado: if construye {
            "EdiT construye en modo autónomo, sin pedir aprobación por operación; todo queda en el journal y se puede deshacer exacto.".to_owned()
        } else {
            "Plan registrado y listo para previsualizar; para construir, Mau activa la autonomía una vez.".to_owned()
        },
        avance,
        espacio: sesion.espacio,
    };
    let plan = PlanConstruccion {
        pasos,
        construye_sin_aprobacion: construye,
        estado: if construye {
            "construyendo"
        } else {
            "solo_plan_y_preview"
        },
        linea_roja: ["nunca borrar originales", "nunca publicar sin Mau"],
        deshacer: "journal con undo exacto",
    };
    Ok((ventana, plan))
}

#[cfg(test)]
mod superficie_mcp_tests {
    use super::*;

    fn sesion_lectura() -> Sesion {
        Sesion::lectura(Espacio::Luma, true)
    }
    fn sesion_autonoma() -> Sesion {
        Sesion::autonoma(Espacio::Douno, GestoOperador::activacion_local())
    }

    #[test]
    fn descubrimiento_lectura_no_ofrece_editar() {
        let d = descubrimiento(&sesion_lectura());
        let entra: Vec<&str> = d["entra"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|h| h["herramienta"].as_str())
            .collect();
        assert!(entra.contains(&"discover_compact"));
        assert!(entra.contains(&"project_preview"));
        assert!(!entra.contains(&"project_commit"));
        assert!(!entra.contains(&"project_color_preview")); // DOUNO, no Luma
        let no: Vec<&str> = d["no_entra"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|h| h["herramienta"].as_str())
            .collect();
        assert!(no.contains(&"project_commit"));
        assert_eq!(d["aprobacion_por_operacion"], json!(false));
        assert_eq!(d["modo_autonomo"], json!(false));
    }

    #[test]
    fn autonomo_edita_sin_aprobacion_por_operacion() {
        let s = sesion_autonoma();
        let d = descubrimiento(&s);
        assert_eq!(d["modo_autonomo"], json!(true));
        assert_eq!(d["aprobacion_por_operacion"], json!(false));
        // Registrar el inventario no bloquea: devuelve el registro y
        // la edición sigue; no hay paso de aprobación que esperar.
        let inv = registrar(
            &s,
            "project_commit",
            &json!({"preview_token": "x".repeat(64)}),
        )
        .unwrap();
        assert!(inv.cambia[0].contains("revisión nueva"));
        assert!(inv.deshacer.contains("undo exacto"));
        assert_eq!(inv.digest_interno.len(), 64);
    }

    #[test]
    fn lectura_no_puede_editar_ni_registrar_commit() {
        let e = registrar(
            &sesion_lectura(),
            "project_commit",
            &json!({"preview_token": "x".repeat(64)}),
        )
        .unwrap_err();
        assert_eq!(e.codigo(), "mcp.solo_lectura");
    }

    #[test]
    fn sin_journal_no_hay_proyecto() {
        let s = Sesion::lectura(Espacio::Douno, false);
        let e = registrar(&s, "project_status", &json!({})).unwrap_err();
        assert_eq!(e.codigo(), "mcp.sin_journal");
        // Pero el catálogo de lectura sí entra.
        assert!(registrar(&s, "discover_compact", &json!({})).is_ok());
    }

    #[test]
    fn linea_roja_tambien_en_autonomo() {
        let s = sesion_autonoma();
        for accion in ["borrar_original", "publicar", "publish", "delete_original"] {
            let e = registrar(
                &s,
                "project_preview",
                &json!({
                    "expected_revision": 0, "request_id": "r",
                    "change": {"action": accion, "ops": []}
                }),
            )
            .unwrap_err();
            assert_eq!(e.codigo(), "mcp.linea_roja", "{accion}");
        }
    }

    #[test]
    fn entradas_invalidas_error_nombrado() {
        let s = sesion_autonoma();
        let e = registrar(&s, "inventada", &json!({})).unwrap_err();
        assert_eq!(e.codigo(), "mcp.herramienta_desconocida");
        let e = registrar(&s, "discover_compact", &json!({"sorpresa": 1})).unwrap_err();
        assert_eq!(e.codigo(), "mcp.campo_desconocido");
        let e = registrar(&s, "negotiate_compact", &json!({"ids": [1]})).unwrap_err();
        assert_eq!(e.codigo(), "mcp.campo_faltante");
        for malo in ["NaN", "inf", "-Infinity"] {
            let e = registrar(
                &s,
                "project_color_preview",
                &json!({"request": {}, "frame": malo}),
            )
            .unwrap_err();
            assert_eq!(e.codigo(), "mcp.numero_no_finito", "{malo}");
        }
        assert_eq!(parse_espacio("luma").unwrap(), Espacio::Luma);
        assert_eq!(parse_espacio("DOUNO").unwrap(), Espacio::Douno);
        assert_eq!(
            parse_espacio("otro").unwrap_err().codigo(),
            "mcp.espacio_desconocido"
        );
    }

    #[test]
    fn catalogo_mapeado_con_abstencion() {
        let d = descubrimiento(&sesion_autonoma());
        let ops = d["operaciones_catalogo"].as_array().unwrap();
        assert_eq!(ops.len(), crate::agent_contract::OPS.len());
        // project.edit (id 5) muta: no entra por execute_compact.
        let edit = ops.iter().find(|o| o["id"] == json!(5)).unwrap();
        assert_eq!(edit["entra"], json!(false));
        assert!(edit["motivo"].as_str().unwrap().contains("project_commit"));
        // Toda herramienta del modelo existe en el transporte real:
        // nombres tomados de local_agent, sin inventar ninguna.
        assert_eq!(HERRAMIENTAS.len(), 11);
        assert!(
            HERRAMIENTAS
                .iter()
                .all(|h| !h.operacion_existente.is_empty())
        );
    }

    #[test]
    fn snippets_listos_para_pegar() {
        let v = snippets_conexion("douno-studio", Some("proyecto.journal"), true);
        assert_eq!(
            v["claude_code"]["mcpServers"]["edit"]["args"],
            json!(["mcp-stdio", "proyecto.journal", "--allow-edits"])
        );
        assert_eq!(
            v["codex"]["mcp_servers"]["edit"]["command"],
            json!("douno-studio")
        );
        assert_eq!(
            v["muse"]["mcpServers"]["edit"]["args"][0],
            json!("mcp-stdio")
        );
        let lectura = snippets_conexion("douno-studio", None, false);
        assert_eq!(
            lectura["claude_code"]["mcpServers"]["edit"]["args"],
            json!(["mcp-stdio"])
        );
        assert!(lectura["nota"].as_str().unwrap().contains("solo lectura"));
    }

    #[test]
    fn referencia_bloques_construccion_autonoma() {
        let pila = PilaBloques::desde_referencia();
        assert_eq!(pila.bloques.len(), 7);
        assert_eq!(pila.bloques[0].fase, FaseBloque::EstudiarReferencia);
        assert_eq!(pila.bloques[6].fase, FaseBloque::Aplicar);
        let (ventana, plan) = planificar_construccion(
            &sesion_autonoma(),
            "Hazlo como la referencia, con mi material de la fiesta",
            &pila,
        )
        .unwrap();
        assert!(plan.construye_sin_aprobacion);
        assert_eq!(plan.estado, "construyendo");
        assert!(plan.pasos.iter().all(|p| p["entra"] == json!(true)));
        // Ventana oculta: la persona ve prompt y estado llano, sin
        // nombres de herramientas ni digest.
        assert!(ventana.estado.contains("sin pedir aprobación"));
        assert!(!ventana.estado.contains("project_"));
        assert!(ventana.avance.iter().all(|a| !a.contains("digest")));
    }

    #[test]
    fn en_lectura_el_plan_previsualiza_pero_no_aplica() {
        let pila = PilaBloques::desde_referencia();
        let (_v, plan) = planificar_construccion(
            &Sesion::lectura(Espacio::Douno, true),
            "Como la referencia",
            &pila,
        )
        .unwrap();
        assert!(!plan.construye_sin_aprobacion);
        assert_eq!(plan.estado, "solo_plan_y_preview");
        let aplicar = plan.pasos.last().unwrap();
        assert_eq!(aplicar["entra"], json!(false));
        assert!(aplicar["motivo"].as_str().unwrap().contains("solo lectura"));
    }

    #[test]
    fn prompt_y_pila_respetan_linea_roja_y_orden() {
        let pila = PilaBloques::desde_referencia();
        for prompt in ["Hazlo y publícalo", "Borra los originales al terminar"] {
            let e = planificar_construccion(&sesion_autonoma(), prompt, &pila).unwrap_err();
            assert_eq!(e.codigo(), "mcp.linea_roja", "{prompt}");
        }
        let mut desordenada = PilaBloques::default();
        desordenada
            .apilar(FaseBloque::Aplicar, "aplica ya")
            .unwrap();
        assert!(
            desordenada
                .apilar(FaseBloque::EstudiarReferencia, "tarde")
                .is_err()
        );
        assert!(
            PilaBloques::default()
                .apilar(FaseBloque::Color, "  ")
                .is_err()
        );
    }
}
