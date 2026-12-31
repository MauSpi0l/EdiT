//! Puerta única de importar (superficie, paquete 1/3).
//!
//! Una sola entrada para todo lo que la persona trae —selector o
//! arrastrar—: clasificar por extensión y firma ligera, enseñar el
//! inventario visual «entra / cambia / no entra» en lenguaje llano
//! (informativo: nadie aprueba nada) y despachar en modo autónomo
//! —activado por defecto, desactivable— a las clases que ya
//! existen, con journal y deshacer exacto. Líneas rojas: los
//! originales nunca se borran ni se tocan, y nada se publica sin
//! la persona; importar solo lee y registra en el montaje. Lo que en esta base no
//! tiene llamador (`.aep`, `.ffx`, `.blend`, RAW foto/vídeo, Dolby
//! Vision, HTML) se abstiene nombrándolo y ofreciendo la ruta que sí
//! entra hoy; nunca se sustituye ni se pierde en silencio.
//!
//! Backend oculto: la superficie solo ve nombres de editor y
//! motivos llanos; el digest de integridad es interno y jamás se
//! teclea ni se enseña como trámite. Sin IA: clasificación determinista
//! por extensión y cabecera acotada, sin pánico ante prefijos
//! truncados o mutados (fuzz de prefijos en los tests).

use super::{Result, commands, err, interop, key, media_ingestion, panel, panel3d, primitivas};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

/// Extensiones que el selector de importar muestra: medios de
/// siempre más RAW foto/vídeo, proyectos y presets de After
/// Effects, escenas de Blender, modelos OBJ/glTF (con su `.mtl`),
/// composición HTML y subtítulos. Fuente única para el filtro de
/// Windows y el de zenity (`picker.rs` no escribe su propia lista).
pub const EXTENSIONES_IMPORTAR: &[&str] = &[
    // Vídeo, audio e imagen de siempre.
    "mp4", "mov", "m4v", "mkv", "avi", "webm", "wav", "mp3", "m4a", "aac", "flac", "opus", "ogg",
    "png", "jpg", "jpeg", // RAW de foto.
    "dng", "cr2", "cr3", "nef", "nrw", "arw", "srf", "sr2", "raf", "orf", "rw2", "pef", "srw",
    "x3f", "3fr", "fff", "erf", "kdc", "dcr", "mos", "mrw", // RAW de vídeo / cine.
    "braw", "r3d", "ari", "crm", "nev",
    // Proyectos, escenas, modelos, composición y subtítulos.
    "aep", "ffx", "blend", "obj", "mtl", "gltf", "html", "htm", "srt", "vtt",
];

/// Filtro del selector de Windows, derivado de la lista canónica.
pub fn filtro_windows_importar() -> String {
    let patrones = EXTENSIONES_IMPORTAR
        .iter()
        .map(|e| format!("*.{e}"))
        .collect::<Vec<_>>()
        .join(";");
    format!("Material, RAW, proyectos y modelos\0{patrones}\0Todos\0*.*\0\0")
}

/// Filtro del selector zenity (Linux), de la misma lista.
pub fn filtro_zenity_importar() -> String {
    let patrones = EXTENSIONES_IMPORTAR
        .iter()
        .map(|e| format!("*.{e}"))
        .collect::<Vec<_>>()
        .join(" ");
    format!("Material, RAW, proyectos y modelos | {patrones}")
}

/// Qué es el archivo, en lenguaje de editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clase {
    Video,
    Audio,
    Imagen,
    RawFoto,
    RawVideo,
    ProyectoAfterEffects,
    PresetAfterEffects,
    EscenaBlender,
    ModeloObj,
    MaterialesObj,
    ModeloGltf,
    ComposicionHtml,
    Subtitulos,
    DolbyVision,
    Desconocido,
}

impl Clase {
    /// Nombre visible, sin jerga de backend.
    pub fn etiqueta(self) -> &'static str {
        match self {
            Self::Video => "Vídeo",
            Self::Audio => "Audio",
            Self::Imagen => "Imagen",
            Self::RawFoto => "Foto RAW de cámara",
            Self::RawVideo => "Vídeo RAW de cine",
            Self::ProyectoAfterEffects => "Proyecto de After Effects",
            Self::PresetAfterEffects => "Preset de After Effects",
            Self::EscenaBlender => "Escena de Blender",
            Self::ModeloObj => "Modelo 3D (OBJ)",
            Self::MaterialesObj => "Materiales del modelo (MTL)",
            Self::ModeloGltf => "Modelo 3D (glTF)",
            Self::ComposicionHtml => "Composición HTML",
            Self::Subtitulos => "Subtítulos",
            Self::DolbyVision => "Metadatos Dolby Vision",
            Self::Desconocido => "Archivo no reconocido",
        }
    }
    /// Clave interna estable para el dispatch declarativo; no se
    /// enseña en la superficie principal.
    pub fn clave(self) -> &'static str {
        match self {
            Self::Video => "media_video",
            Self::Audio => "media_audio",
            Self::Imagen => "media_imagen",
            Self::RawFoto => "raw_foto",
            Self::RawVideo => "raw_video",
            Self::ProyectoAfterEffects => "aep",
            Self::PresetAfterEffects => "ffx",
            Self::EscenaBlender => "blend",
            Self::ModeloObj => "obj",
            Self::MaterialesObj => "mtl",
            Self::ModeloGltf => "gltf",
            Self::ComposicionHtml => "html",
            Self::Subtitulos => "subtitulos",
            Self::DolbyVision => "dolby_vision",
            Self::Desconocido => "desconocido",
        }
    }
}

/// Resultado de cotejar la firma ligera (cabecera) con la extensión.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Firma {
    /// La cabecera coincide con lo que anuncia el nombre.
    Coincide,
    /// Formato sin firma ligera conocida: manda la extensión y el
    /// llamador de destino valida el contenido entero.
    SinFirmaConocida,
    /// La cabecera no coincide: no se abre a ciegas.
    Contradice { parece: &'static str },
    /// Archivo demasiado corto para comprobar qué es.
    DemasiadoCorta,
    /// Archivo vacío.
    Vacia,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clasificacion {
    pub clase: Clase,
    /// Extensión en minúsculas, si el nombre trae una.
    pub extension: Option<String>,
    pub firma: Firma,
    /// Reconocido por la cabecera aunque el nombre no lo diga.
    pub por_contenido: bool,
}

fn extension_de(nombre: &str) -> Option<String> {
    let base = nombre.rsplit(['/', '\\']).next().unwrap_or(nombre);
    let (tronco, ext) = base.rsplit_once('.')?;
    if tronco.is_empty() || ext.is_empty() || ext.len() > 10 {
        return None;
    }
    if !ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

fn clase_por_extension(ext: &str) -> Option<Clase> {
    Some(match ext {
        "mp4" | "mov" | "m4v" | "mkv" | "avi" | "webm" | "mxf" | "mts" | "m2ts" | "ts" | "mpg"
        | "mpeg" | "wmv" | "flv" => Clase::Video,
        "wav" | "mp3" | "m4a" | "aac" | "flac" | "opus" | "ogg" => Clase::Audio,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" => Clase::Imagen,
        "dng" | "cr2" | "cr3" | "nef" | "nrw" | "arw" | "srf" | "sr2" | "raf" | "orf" | "rw2"
        | "pef" | "srw" | "x3f" | "3fr" | "fff" | "erf" | "kdc" | "dcr" | "mos" | "mrw" => {
            Clase::RawFoto
        }
        "braw" | "r3d" | "ari" | "crm" | "nev" => Clase::RawVideo,
        "aep" => Clase::ProyectoAfterEffects,
        "ffx" => Clase::PresetAfterEffects,
        "blend" => Clase::EscenaBlender,
        "obj" => Clase::ModeloObj,
        "mtl" => Clase::MaterialesObj,
        "gltf" | "glb" => Clase::ModeloGltf,
        "html" | "htm" => Clase::ComposicionHtml,
        "srt" | "vtt" | "ttml" | "dfxp" => Clase::Subtitulos,
        "rpu" => Clase::DolbyVision,
        _ => return None,
    })
}

fn empieza(cab: &[u8], patron: &[u8]) -> bool {
    cab.len() >= patron.len() && &cab[..patron.len()] == patron
}
fn trozo(cab: &[u8], desde: usize, patron: &[u8]) -> bool {
    cab.len() >= desde + patron.len() && &cab[desde..desde + patron.len()] == patron
}
fn texto(cab: &[u8]) -> Option<String> {
    if cab.contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(cab).to_ascii_lowercase())
}
fn es_tiff(cab: &[u8]) -> bool {
    empieza(cab, b"II*\0") || empieza(cab, b"MM\0*")
}
fn es_ftyp(cab: &[u8]) -> bool {
    trozo(cab, 4, b"ftyp")
        || trozo(cab, 4, b"moov")
        || trozo(cab, 4, b"mdat")
        || trozo(cab, 4, b"free")
        || trozo(cab, 4, b"skip")
        || trozo(cab, 4, b"wide")
}

/// Firma fuerte detectable sin extensión; `None` si no se reconoce.
/// Solo prefijos acotados: cualquier longitud es segura.
fn detectar_firma(cab: &[u8]) -> Option<(Clase, &'static str)> {
    if empieza(cab, b"BLENDER") {
        Some((Clase::EscenaBlender, "una escena de Blender"))
    } else if empieza(cab, b"RIFX") {
        Some((
            Clase::ProyectoAfterEffects,
            "un proyecto o preset de After Effects",
        ))
    } else if empieza(cab, &[0x89, b'P', b'N', b'G']) {
        Some((Clase::Imagen, "una imagen PNG"))
    } else if empieza(cab, &[0xFF, 0xD8, 0xFF]) {
        Some((Clase::Imagen, "una imagen JPEG"))
    } else if empieza(cab, b"GIF8") {
        Some((Clase::Imagen, "una imagen GIF"))
    } else if empieza(cab, b"RIFF") && trozo(cab, 8, b"WEBP") {
        Some((Clase::Imagen, "una imagen WebP"))
    } else if (empieza(cab, b"RIFF") || empieza(cab, b"RF64")) && trozo(cab, 8, b"WAVE") {
        Some((Clase::Audio, "un audio WAV"))
    } else if empieza(cab, b"RIFF") && trozo(cab, 8, b"AVI ") {
        Some((Clase::Video, "un vídeo AVI"))
    } else if empieza(cab, b"fLaC") {
        Some((Clase::Audio, "un audio FLAC"))
    } else if empieza(cab, b"OggS") {
        Some((Clase::Audio, "un audio Ogg/Opus"))
    } else if empieza(cab, &[0x1A, 0x45, 0xDF, 0xA3]) {
        Some((Clase::Video, "un vídeo MKV/WebM"))
    } else if es_ftyp(cab) {
        Some((Clase::Video, "un vídeo MP4/MOV"))
    } else if empieza(cab, b"glTF") {
        Some((Clase::ModeloGltf, "un modelo glTF binario"))
    } else if cab
        .strip_prefix(&[0xEF, 0xBB, 0xBF])
        .unwrap_or(cab)
        .starts_with(b"WEBVTT")
    {
        Some((Clase::Subtitulos, "subtítulos WebVTT"))
    } else if let Some(t) = texto(cab) {
        let t = t.trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
        if t.starts_with("<!doctype html") || t.starts_with("<html") {
            Some((Clase::ComposicionHtml, "una página HTML"))
        } else if t.starts_with('{') && t.contains("\"asset\"") {
            Some((Clase::ModeloGltf, "un modelo glTF"))
        } else if t.contains(" --> ") {
            Some((Clase::Subtitulos, "subtítulos SRT"))
        } else if t.starts_with("v ") || t.contains("\nv ") || t.starts_with("mtllib ") {
            Some((Clase::ModeloObj, "un modelo OBJ"))
        } else {
            None
        }
    } else {
        None
    }
}

/// ¿La cabecera casa con la extensión? `None` = sin firma ligera
/// conocida para ese formato (no es un fallo: valida el destino).
fn firma_esperada(ext: &str, cab: &[u8]) -> Option<bool> {
    Some(match ext {
        "blend" => empieza(cab, b"BLENDER"),
        "aep" | "ffx" => empieza(cab, b"RIFX"),
        "png" => empieza(cab, &[0x89, b'P', b'N', b'G']),
        "jpg" | "jpeg" => empieza(cab, &[0xFF, 0xD8, 0xFF]),
        "gif" => empieza(cab, b"GIF8"),
        "webp" => empieza(cab, b"RIFF") && trozo(cab, 8, b"WEBP"),
        "wav" => (empieza(cab, b"RIFF") || empieza(cab, b"RF64")) && trozo(cab, 8, b"WAVE"),
        "avi" => empieza(cab, b"RIFF") && trozo(cab, 8, b"AVI "),
        "flac" => empieza(cab, b"fLaC"),
        "ogg" | "opus" => empieza(cab, b"OggS"),
        "mp3" => {
            empieza(cab, b"ID3") || (cab.len() >= 2 && cab[0] == 0xFF && cab[1] & 0xE0 == 0xE0)
        }
        "aac" => {
            empieza(cab, b"ID3")
                || (cab.len() >= 2 && cab[0] == 0xFF && cab[1] & 0xF0 == 0xF0)
                || es_ftyp(cab)
        }
        "mp4" | "mov" | "m4v" | "m4a" | "cr3" | "crm" | "nev" => es_ftyp(cab),
        "mkv" | "webm" => empieza(cab, &[0x1A, 0x45, 0xDF, 0xA3]),
        "mxf" => empieza(cab, &[0x06, 0x0E, 0x2B, 0x34]),
        "mts" | "m2ts" | "ts" => cab.first() == Some(&0x47),
        "mpg" | "mpeg" => empieza(cab, &[0, 0, 1]),
        "wmv" => empieza(
            cab,
            &[
                0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0, 0xAA, 0, 0x62, 0xCE,
                0x6C,
            ],
        ),
        "tif" | "tiff" | "dng" | "cr2" | "nef" | "nrw" | "arw" | "srf" | "sr2" | "pef" | "srw"
        | "3fr" | "fff" | "erf" | "kdc" | "dcr" | "mos" => es_tiff(cab),
        "raf" => empieza(cab, b"FUJIFILMCCD-RAW"),
        "orf" => empieza(cab, b"IIRO") || empieza(cab, b"MMOR") || es_tiff(cab),
        "rw2" => empieza(cab, b"IIU\0") || es_tiff(cab),
        "x3f" => empieza(cab, b"FOVb"),
        "mrw" => trozo(cab, 1, b"MRM"),
        "glb" => empieza(cab, b"glTF"),
        "gltf" => texto(cab).is_some_and(|t| {
            let t = t.trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
            t.starts_with('{') && t.contains("\"asset\"")
        }),
        "obj" => texto(cab).is_some_and(|t| {
            t.starts_with("v ")
                || t.contains("\nv ")
                || t.starts_with("mtllib ")
                || t.starts_with("o ")
                || t.starts_with('#')
        }),
        "mtl" => texto(cab).is_some_and(|t| t.contains("newmtl") || t.contains("\nkd ")),
        "html" | "htm" => texto(cab).is_some_and(|t| {
            let t = t.trim_start_matches(['\u{feff}', ' ', '\t', '\r', '\n']);
            t.starts_with("<!doctype html") || t.starts_with("<html") || t.contains("<body")
        }),
        "vtt" => cab
            .strip_prefix(&[0xEF, 0xBB, 0xBF])
            .unwrap_or(cab)
            .starts_with(b"WEBVTT"),
        "srt" => texto(cab).is_some_and(|t| t.contains(" --> ")),
        "ttml" | "dfxp" => texto(cab).is_some_and(|t| t.contains("<tt")),
        // RAW de cine y Dolby Vision: sin firma ligera fiable en
        // esta base; la extensión manda y el destino valida entero.
        "braw" | "r3d" | "ari" | "rpu" | "bmp" | "flv" => return None,
        _ => return None,
    })
}

/// Clasifica un archivo por nombre y cabecera (≤ unos cientos de
/// bytes bastan). Nunca panica: cabeceras truncadas, mutadas o
/// binarias devuelven una clasificación con su firma cotejada.
pub fn clasificar(nombre: &str, cabecera: &[u8]) -> Clasificacion {
    let extension = extension_de(nombre);
    if cabecera.is_empty() {
        let clase = extension
            .as_deref()
            .and_then(clase_por_extension)
            .unwrap_or(Clase::Desconocido);
        return Clasificacion {
            clase,
            extension,
            firma: Firma::Vacia,
            por_contenido: false,
        };
    }
    let detectada = detectar_firma(cabecera);
    match extension.as_deref().and_then(clase_por_extension) {
        Some(clase) => {
            let ext = extension.as_deref().unwrap_or_default();
            let firma = match firma_esperada(ext, cabecera) {
                Some(true) => Firma::Coincide,
                Some(false) => {
                    // ¿Prefijo parcial de la firma esperada? Archivo
                    // cortado, no necesariamente otra cosa.
                    let parcial =
                        cabecera.len() < 8 && detectada.is_none() && texto(cabecera).is_none();
                    if parcial {
                        Firma::DemasiadoCorta
                    } else {
                        Firma::Contradice {
                            parece: detectada.map_or("otra cosa", |(_, p)| p),
                        }
                    }
                }
                None => Firma::SinFirmaConocida,
            };
            Clasificacion {
                clase,
                extension,
                firma,
                por_contenido: false,
            }
        }
        None => match detectada {
            Some((clase, _)) => Clasificacion {
                clase,
                extension,
                firma: Firma::Coincide,
                por_contenido: true,
            },
            None => Clasificacion {
                clase: Clase::Desconocido,
                extension,
                firma: Firma::SinFirmaConocida,
                por_contenido: false,
            },
        },
    }
}

/// A dónde va cada clase al despachar el plan. Declarativo:
/// nombra la clase existente que lo recibe o la abstención si en
/// esta base todavía no hay llamador.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destino {
    /// Registro de medios existente (`media_ingestion`).
    Medios(media_ingestion::Kind),
    /// Pieza 3D del journal (`scene3d`) vía interop OBJ/glTF.
    Pieza3d,
    /// Pista de subtítulos del journal (`subtitle_track`).
    PistaSubtitulos,
    /// Compañero de un OBJ del mismo lote; solo no entra.
    CompaneroObj,
    /// Sin llamador en esta base: abstención nombrada con la ruta
    /// que sí entra hoy. La clase futura se nombra para que el
    /// paquete que la cierre solo tenga que cambiar este destino.
    SinLlamador {
        clase_futura: &'static str,
        motivo: String,
    },
}

impl Destino {
    pub fn entra(&self) -> bool {
        !matches!(self, Self::SinLlamador { .. })
    }
    /// Clase existente que lo recibe (detalle técnico, no superficie).
    pub fn clase_destino(&self) -> Option<&'static str> {
        match self {
            Self::Medios(_) => Some("registro de medios"),
            Self::Pieza3d => Some("scene3d"),
            Self::PistaSubtitulos => Some("subtitle_track"),
            Self::CompaneroObj => Some("scene3d (con su OBJ)"),
            Self::SinLlamador { .. } => None,
        }
    }
}

fn destino_de(clasif: &Clasificacion, ruta: &Path) -> Destino {
    match clasif.firma {
        Firma::Vacia => {
            return Destino::SinLlamador {
                clase_futura: "ninguna",
                motivo: "el archivo está vacío: no hay nada que importar".into(),
            };
        }
        Firma::DemasiadoCorta => {
            return Destino::SinLlamador {
                clase_futura: "ninguna",
                motivo: "el archivo es demasiado corto para comprobar qué es; puede estar \
                         cortado al copiarlo"
                    .into(),
            };
        }
        Firma::Contradice { parece } => {
            return Destino::SinLlamador {
                clase_futura: "ninguna",
                motivo: format!(
                    "el nombre anuncia {} pero el contenido parece {parece}: no lo abro a \
                     ciegas; renómbralo con su extensión real o vuelve a exportarlo",
                    clasif.clase.etiqueta().to_lowercase()
                ),
            };
        }
        Firma::Coincide | Firma::SinFirmaConocida => {}
    }
    match clasif.clase {
        Clase::Video | Clase::Audio | Clase::Imagen => match media_ingestion::kind_for(ruta) {
            Some(kind) => Destino::Medios(kind),
            None => Destino::SinLlamador {
                clase_futura: "registro de medios",
                motivo: format!(
                    "reconozco este {} pero la puerta de medios de esta versión aún no \
                         lo registra con esa extensión; no lo convierto en silencio. \
                         Exporta una copia en MP4/MOV, WAV o PNG/JPG mientras tanto",
                    clasif.clase.etiqueta().to_lowercase()
                ),
            },
        },
        Clase::ModeloObj | Clase::ModeloGltf => {
            if clasif.extension.as_deref() == Some("glb") {
                Destino::SinLlamador {
                    clase_futura: "scene3d",
                    motivo: "el glTF binario (.glb) aún no entra; exporta el .gltf con el \
                             búfer incrustado y entra como pieza 3D"
                        .into(),
                }
            } else {
                Destino::Pieza3d
            }
        }
        Clase::MaterialesObj => Destino::CompaneroObj,
        Clase::Subtitulos => Destino::PistaSubtitulos,
        Clase::RawFoto => Destino::SinLlamador {
            clase_futura: "raw_foto",
            motivo: "reconozco la foto RAW de tu cámara, pero esta versión aún no la revela \
                     dentro de EdiT y no la convierto a escondidas. Mientras tanto entra una \
                     copia TIFF o PNG exportada de tu revelador"
                .into(),
        },
        Clase::RawVideo => Destino::SinLlamador {
            clase_futura: "raw_video",
            motivo: "reconozco el vídeo RAW de cine, pero esta versión aún no lo abre dentro \
                     de EdiT (cada fabricante guarda su SDK) y no lo convierto a escondidas. \
                     Mientras tanto entra una copia ProRes o MP4"
                .into(),
        },
        Clase::ProyectoAfterEffects => Destino::SinLlamador {
            clase_futura: "aep",
            motivo: "reconozco tu proyecto de After Effects, pero en esta versión no hay \
                     puerta que lo abra dentro de EdiT y tu montaje queda intacto. Hoy entra \
                     por la ruta abierta: el JSON de claves y expresiones, una LUT .cube o la \
                     plantilla exportada desde After Effects"
                .into(),
        },
        Clase::PresetAfterEffects => Destino::SinLlamador {
            clase_futura: "ffx",
            motivo: "reconozco tu preset de After Effects, pero en esta versión no hay puerta \
                     que lo aplique dentro de EdiT. Hoy entra la plantilla o el JSON de claves \
                     exportado desde After Effects"
                .into(),
        },
        Clase::EscenaBlender => Destino::SinLlamador {
            clase_futura: "blend",
            motivo: "reconozco tu escena de Blender, pero en esta versión no se abre dentro \
                     de EdiT y tu montaje queda intacto. Hoy entra exportada como OBJ con su \
                     MTL o como glTF, con inventario de qué se conserva"
                .into(),
        },
        Clase::ComposicionHtml => Destino::SinLlamador {
            clase_futura: "html",
            motivo: "reconozco la composición HTML, pero en esta versión aún no se compone \
                     dentro de EdiT. Hoy entra el vídeo o la imagen ya renderizados"
                .into(),
        },
        Clase::DolbyVision => Destino::SinLlamador {
            clase_futura: "dolby_vision",
            motivo: "son metadatos Dolby Vision sueltos: sin la imagen a la que pertenecen y \
                     sin puerta en esta versión, no se aplican a nada y no se borran de \
                     ningún archivo"
                .into(),
        },
        Clase::Desconocido => Destino::SinLlamador {
            clase_futura: "ninguna",
            motivo: "no reconozco este archivo por su nombre ni por su contenido; no lo abro \
                     a ciegas"
                .into(),
        },
    }
}

/// Inventario visual de un archivo: qué entra, qué cambia de forma
/// y qué no entra, en lenguaje llano y antes de tocar nada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ficha {
    pub ruta: PathBuf,
    pub nombre: String,
    pub clase: Clase,
    pub destino: Destino,
    pub entra: Vec<String>,
    pub cambia: Vec<String>,
    pub no_entra: Vec<String>,
    pub tamano_bytes: u64,
}

impl Ficha {
    /// Titular de la fila en la ventana de inventario.
    pub fn titular(&self) -> String {
        format!("{} · {}", self.nombre, self.clase.etiqueta())
    }
}

fn inventario(
    clasif: &Clasificacion,
    destino: &Destino,
) -> (Vec<String>, Vec<String>, Vec<String>) {
    if let Destino::SinLlamador { motivo, .. } = destino {
        return (vec![], vec![], vec![motivo.clone()]);
    }
    let mut entra = Vec::new();
    let mut cambia = Vec::new();
    let mut no_entra = Vec::new();
    if clasif.por_contenido {
        cambia.push("reconocido por su contenido, no por el nombre del archivo".into());
    }
    match clasif.clase {
        Clase::Video => {
            entra.push("la imagen y el sonido del archivo, tal cual".into());
            cambia.push(
                "se coloca en tu línea de tiempo; si le faltan etiquetas de color te \
                 preguntaré antes de asumir Rec.709, nunca en silencio"
                    .into(),
            );
            no_entra.push(
                "si el códec no se puede leer se dirá con su nombre, sin sustituirlo por \
                 otra cosa"
                    .into(),
            );
        }
        Clase::Audio => {
            entra.push("el sonido completo del archivo".into());
            cambia.push("entra como pista de sonido lista para colocar y mezclar".into());
        }
        Clase::Imagen => {
            entra.push("la imagen tal cual".into());
            cambia.push("se vuelve un plano fijo con la duración que elijas".into());
        }
        Clase::ModeloObj => {
            entra.push("la geometría y los materiales declarados del modelo".into());
            cambia.push(
                "se convierte en una pieza 3D de EdiT en el tramo que elijas; el inventario \
                 detallado nombra cualquier material sin equivalente en el inventario"
                    .into(),
            );
            no_entra.push(
                "texturas o elementos sin equivalente quedan nombrados, nunca perdidos en \
                 silencio"
                    .into(),
            );
        }
        Clase::MaterialesObj => {
            entra.push("los colores y materiales de su modelo OBJ".into());
            cambia.push("viaja con el OBJ del mismo nombre; por sí solo no crea nada".into());
            no_entra.push("sin su OBJ en el mismo lote, no entra".into());
        }
        Clase::ModeloGltf => {
            entra.push("la geometría, los materiales y la animación declarados".into());
            cambia.push(
                "se convierte en una pieza 3D de EdiT; los tiempos se pasan a los \
                 fotogramas de tu montaje"
                    .into(),
            );
            no_entra.push(
                "lo que no tenga equivalente (por ejemplo cierto skinning) queda nombrado \
                 en el inventario detallado"
                    .into(),
            );
        }
        Clase::Subtitulos => {
            entra.push("cada texto con su momento de entrada y salida".into());
            cambia.push("se vuelve la pista de subtítulos editable de tu montaje".into());
            no_entra.push(
                "estilos que EdiT no representa se nombran al leer; nada se recorta en \
                 silencio"
                    .into(),
            );
        }
        _ => {}
    }
    (entra, cambia, no_entra)
}

const CABECERA_BYTES: usize = 512;
const MAX_LOTE: usize = 256;

/// Plan de importación con su inventario visual informativo.
/// Nadie aprueba nada: en modo autónomo (por defecto) el despacho
/// sigue solo; el inventario es para mirar, no un trámite. El
/// digest que ata el plan a los archivos exactos es interno y
/// sirve para detectar cambios, nunca se teclea.
#[derive(Clone, Debug)]
pub struct PlanImportacion {
    pub fichas: Vec<Ficha>,
    /// Modo autónomo: activado por defecto. Desactivado, si un
    /// archivo cambia tras enseñar el inventario el despacho se
    /// detiene a re-enseñarlo (informar otra vez, no aprobar).
    pub autonomo: bool,
    digest_interno: String,
}

impl PlanImportacion {
    /// Resumen llano para la ventana: «3 entran, 1 no entra».
    pub fn resumen(&self) -> String {
        let entran = self.fichas.iter().filter(|f| f.destino.entra()).count();
        let no_entran = self.fichas.len() - entran;
        match (entran, no_entran) {
            (e, 0) => format!("{e} archivo(s) entran"),
            (0, n) => format!("{n} archivo(s) no entran; tu montaje queda intacto"),
            (e, n) => format!("{e} archivo(s) entran y {n} no entran (con su motivo)"),
        }
    }
    /// Activa o desactiva el modo autónomo (por defecto activado).
    pub fn con_autonomo(mut self, autonomo: bool) -> Self {
        self.autonomo = autonomo;
        self
    }
    /// Relee el lote antes de despachar. Si nada cambió, el mismo
    /// plan; si algo cambió, en modo autónomo se rearma el
    /// inventario con lo que hay ahora y se sigue sin pedir nada,
    /// y sin modo autónomo se detiene solo a re-enseñarlo.
    fn refrescar(&self) -> Result<PlanImportacion> {
        let rutas: Vec<PathBuf> = self.fichas.iter().map(|f| f.ruta.clone()).collect();
        let releido = planificar(&rutas)?.con_autonomo(self.autonomo);
        if releido.digest_interno == self.digest_interno || self.autonomo {
            Ok(releido)
        } else {
            Err(err(
                "Algo cambió en los archivos desde que se enseñó el inventario;                  míralo otra vez y sigue cuando quieras, sin aprobar nada",
            ))
        }
    }
}

/// Puerta única: clasifica el lote y arma el inventario visual.
/// Ruta inexistente, carpeta o lote vacío son error nombrado;
/// un archivo no reconocido no tumba el lote: entra en el
/// inventario como «no entra» con su motivo.
pub fn planificar(rutas: &[PathBuf]) -> Result<PlanImportacion> {
    if rutas.is_empty() {
        return Err(err("Elige al menos un archivo para importar"));
    }
    if rutas.len() > MAX_LOTE {
        return Err(err(format!(
            "El lote admite hasta {MAX_LOTE} archivos; divide la importación"
        )));
    }
    let mut fichas = Vec::with_capacity(rutas.len());
    let mut atadura: Vec<(String, &'static str, u64, Vec<u8>)> = Vec::with_capacity(rutas.len());
    for ruta in rutas {
        let meta = std::fs::metadata(ruta)
            .map_err(|_| err(format!("No existe o no se puede leer: {}", ruta.display())))?;
        if meta.is_dir() {
            return Err(err(format!(
                "Es una carpeta, no un archivo: {}",
                ruta.display()
            )));
        }
        let mut cabecera = vec![0u8; CABECERA_BYTES];
        let leidos = File::open(ruta)
            .and_then(|mut f| {
                let mut total = 0;
                while total < cabecera.len() {
                    match f.read(&mut cabecera[total..])? {
                        0 => break,
                        n => total += n,
                    }
                }
                Ok(total)
            })
            .map_err(|_| {
                err(format!(
                    "No se pudo leer el principio de: {}",
                    ruta.display()
                ))
            })?;
        cabecera.truncate(leidos);
        let nombre = ruta
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| ruta.display().to_string());
        let clasif = clasificar(&nombre, &cabecera);
        let destino = destino_de(&clasif, ruta);
        let (entra, cambia, no_entra) = inventario(&clasif, &destino);
        atadura.push((
            ruta.display().to_string(),
            clasif.clase.clave(),
            meta.len(),
            cabecera,
        ));
        fichas.push(Ficha {
            ruta: ruta.clone(),
            nombre,
            clase: clasif.clase,
            destino,
            entra,
            cambia,
            no_entra,
            tamano_bytes: meta.len(),
        });
    }
    // Digest interno: ata el plan a ruta, clase, tamaño y cabecera
    // de cada archivo. Nunca se enseña ni se teclea.
    let digest_interno = key(&("edit-superficie-importar-v1", &atadura))?;
    Ok(PlanImportacion {
        fichas,
        // Autónomo por defecto: importar no espera aprobación.
        autonomo: true,
        digest_interno,
    })
}

/// Valida un número de la superficie: NaN y no-finitos se rechazan
/// con el nombre del ajuste, nunca contaminan el montaje.
pub fn validar_numero(nombre: &str, valor: f64, min: f64, max: f64) -> Result<f64> {
    if !valor.is_finite() {
        return Err(err(format!(
            "«{nombre}» no es un número válido; escribe un valor entre {min} y {max}"
        )));
    }
    if !(min..=max).contains(&valor) {
        return Err(err(format!(
            "«{nombre}» debe estar entre {min} y {max}; recibí {valor}"
        )));
    }
    Ok(valor)
}

/// Opciones del despacho, en lenguaje de editor.
#[derive(Clone, Copy, Debug)]
pub struct OpcionesImportacion {
    /// Fotograma del montaje donde empieza la pieza importada.
    pub inicio: u64,
    /// Duración en fotogramas de la pieza 3D importada.
    pub duracion: u64,
    /// Fotogramas por segundo para pasar los tiempos glTF.
    pub fps: f64,
}

impl Default for OpcionesImportacion {
    fn default() -> Self {
        Self {
            inicio: 0,
            duracion: 150,
            fps: 30.0,
        }
    }
}

impl OpcionesImportacion {
    pub fn validar(&self) -> Result<()> {
        validar_numero("fotogramas por segundo", self.fps, 1.0, 240.0)?;
        if self.duracion == 0 || self.duracion > 3600 {
            return Err(err(
                "La pieza importada debe durar entre 1 y 3600 fotogramas",
            ));
        }
        self.inicio
            .checked_add(self.duracion)
            .ok_or_else(|| err("El tramo elegido se sale de la línea de tiempo"))?;
        Ok(())
    }
    fn fin(&self) -> u64 {
        self.inicio + self.duracion
    }
}

/// Lo que el despacho produce por archivo, sin aprobación previa.
#[derive(Debug)]
pub enum AccionImportacion {
    /// Operación del journal lista para aplicar (con su undo).
    Editar(commands::Edit),
    /// Medio para registrar por la puerta de medios existente,
    /// que necesita el proyecto y su revisión: lo aplica el
    /// llamador de la GUI/CLI con esa identidad.
    RegistrarMedio {
        ruta: PathBuf,
        tipo: media_ingestion::Kind,
    },
    /// No entra, con su motivo llano. Nunca silencio.
    Abstencion { nombre: String, motivo: String },
}

fn leer_texto(ruta: &Path, tope: u64, que: &str) -> Result<String> {
    let meta = std::fs::metadata(ruta)
        .map_err(|_| err(format!("No existe o no se puede leer: {}", ruta.display())))?;
    if meta.len() > tope {
        return Err(err(format!(
            "{que} supera el tope de {} MiB de esta puerta",
            tope / (1024 * 1024)
        )));
    }
    let bytes =
        std::fs::read(ruta).map_err(|_| err(format!("No se pudo leer: {}", ruta.display())))?;
    String::from_utf8(bytes).map_err(|_| {
        err(format!(
            "{que} no es texto legible; puede estar dañado o ser binario"
        ))
    })
}

fn id_pieza(nombre: &str, indice: usize) -> String {
    let tronco: String = nombre
        .rsplit_once('.')
        .map_or(nombre, |(t, _)| t)
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(48)
        .collect();
    format!("importar:{indice}:{tronco}")
}

/// Despacha el plan a las clases existentes, sin aprobación
/// bloqueante: el inventario ya se enseñó como información y en
/// modo autónomo (por defecto) esto sigue solo. OBJ/glTF se
/// convierten en pieza 3D (`scene3d`) con el inventario detallado
/// verificado por dentro; subtítulos en pista (`subtitle_track`);
/// medios quedan como registro para la puerta de medios; el resto
/// se abstiene nombrado. Todo lo que entra lo hace como operación
/// del journal con deshacer exacto. Líneas rojas: aquí solo se
/// lee; los originales nunca se borran ni se modifican, y nada se
/// publica ni se exporta sin la persona. Un archivo que falla al
/// leer su contenido entero se abstiene con su motivo sin tumbar
/// el lote.
pub fn despachar(
    plan: &PlanImportacion,
    opciones: &OpcionesImportacion,
) -> Result<Vec<AccionImportacion>> {
    opciones.validar()?;
    let plan = &plan.refrescar()?;
    // Compañeros MTL por tronco de nombre, dentro del mismo lote.
    let mtl_de = |obj: &Path| -> Option<PathBuf> {
        let tronco = obj.file_stem()?;
        plan.fichas
            .iter()
            .find(|f| f.clase == Clase::MaterialesObj && f.ruta.file_stem() == Some(tronco))
            .map(|f| f.ruta.clone())
    };
    let mut acciones = Vec::with_capacity(plan.fichas.len());
    for (i, ficha) in plan.fichas.iter().enumerate() {
        let accion = match &ficha.destino {
            Destino::Medios(tipo) => AccionImportacion::RegistrarMedio {
                ruta: ficha.ruta.clone(),
                tipo: *tipo,
            },
            Destino::CompaneroObj => {
                let tiene_obj = plan.fichas.iter().any(|f| {
                    f.clase == Clase::ModeloObj && f.ruta.file_stem() == ficha.ruta.file_stem()
                });
                if tiene_obj {
                    // Ya viajó con su OBJ; no es una acción aparte.
                    continue;
                }
                AccionImportacion::Abstencion {
                    nombre: ficha.nombre.clone(),
                    motivo: "es el compañero de materiales de un modelo OBJ; elige también \
                             el .obj del mismo nombre para que entren juntos"
                        .into(),
                }
            }
            Destino::Pieza3d if ficha.clase == Clase::ModeloObj => {
                let resultado = (|| -> Result<commands::Edit> {
                    let obj = leer_texto(&ficha.ruta, 64 * 1024 * 1024, "El modelo OBJ")?;
                    let mtl = match mtl_de(&ficha.ruta) {
                        Some(ruta_mtl) => Some(leer_texto(
                            &ruta_mtl,
                            16 * 1024 * 1024,
                            "Los materiales MTL",
                        )?),
                        None => None,
                    };
                    // Inventario detallado calculado y verificado por
                    // dentro: ningún digest pasa por manos de la
                    // persona ni bloquea la importación.
                    let (_, inventario) = interop::importar_obj_mtl(&obj, mtl.as_deref())?;
                    interop::op_importar_obj(
                        &id_pieza(&ficha.nombre, i),
                        &obj,
                        mtl.as_deref(),
                        opciones.inicio,
                        opciones.fin(),
                        &inventario.digest,
                    )
                })();
                match resultado {
                    Ok(edit) => AccionImportacion::Editar(edit),
                    Err(e) => AccionImportacion::Abstencion {
                        nombre: ficha.nombre.clone(),
                        motivo: e.to_string(),
                    },
                }
            }
            Destino::Pieza3d => {
                let resultado = (|| -> Result<commands::Edit> {
                    let texto = leer_texto(&ficha.ruta, 16 * 1024 * 1024, "El modelo glTF")?;
                    let (objetos, inventario) = interop::importar_gltf(&texto, opciones.fps)?;
                    let pieza = panel3d::PiezaEscena3d {
                        start: opciones.inicio,
                        end: opciones.fin(),
                        escena: douno_linear_render::scene3d::Escena {
                            start: 0,
                            end: opciones.duracion,
                            objetos,
                            ..Default::default()
                        },
                        expresiones: vec![],
                    };
                    panel3d::validar_pieza(&pieza)?;
                    let mut edit = panel3d::op_escena3d(&id_pieza(&ficha.nombre, i), &pieza)?;
                    // Los motivos del inventario detallado viajan en
                    // la operación: lo que se transforma o no entra
                    // queda nombrado en el journal, no en silencio.
                    if let commands::Edit::SetPrimitive { registro } = &mut edit {
                        let mut motivos = inventario.motivos("importar modelo 3D (glTF)");
                        motivos.extend(registro.motivos.iter().cloned());
                        motivos.truncate(32);
                        *registro = primitivas::Registro::nuevo(
                            registro.id.clone(),
                            registro.clase.clone(),
                            registro.item.clone(),
                            registro.source_sha256.clone(),
                            registro.payload.clone(),
                            motivos,
                        )?;
                    }
                    Ok(edit)
                })();
                match resultado {
                    Ok(edit) => AccionImportacion::Editar(edit),
                    Err(e) => AccionImportacion::Abstencion {
                        nombre: ficha.nombre.clone(),
                        motivo: e.to_string(),
                    },
                }
            }
            Destino::PistaSubtitulos => {
                let formato = extension_de(&ficha.nombre);
                let resultado = (|| -> Result<commands::Edit> {
                    let texto = leer_texto(&ficha.ruta, 4 * 1024 * 1024, "Los subtítulos")?;
                    primitivas::op_importar_subtitulos(
                        &texto,
                        formato
                            .as_deref()
                            .filter(|f| matches!(*f, "srt" | "vtt" | "ttml")),
                    )
                })();
                match resultado {
                    Ok(edit) => AccionImportacion::Editar(edit),
                    Err(e) => AccionImportacion::Abstencion {
                        nombre: ficha.nombre.clone(),
                        motivo: e.to_string(),
                    },
                }
            }
            Destino::SinLlamador { motivo, .. } => AccionImportacion::Abstencion {
                nombre: ficha.nombre.clone(),
                motivo: motivo.clone(),
            },
        };
        acciones.push(accion);
    }
    Ok(acciones)
}

// ------------------------------------------------- catálogo accionable

/// Fila tipada del catálogo «Todo lo que puedes hacer»: la
/// superficie pinta botones con esto, sin JSON a la vista.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperacionCatalogo {
    /// Clase interna que el botón devuelve/selecciona.
    pub clase: String,
    pub nombre: String,
    pub parametros: String,
    pub abstencion: String,
    pub en_journal: bool,
}

/// Catálogo derivado del contrato vivo del panel, ya tipado y
/// defensivo: una fila incompleta se salta, nunca panica la GUI.
pub fn catalogo_accionable() -> Vec<OperacionCatalogo> {
    let catalogo = panel::catalogo();
    let Some(ops) = catalogo["operaciones"].as_array() else {
        return Vec::new();
    };
    ops.iter()
        .filter_map(|op| {
            Some(OperacionCatalogo {
                clase: op["clase"].as_str()?.to_string(),
                nombre: op["nombre"].as_str()?.to_string(),
                parametros: op["parametros"].as_str().unwrap_or_default().to_string(),
                abstencion: op["abstencion"].as_str().unwrap_or_default().to_string(),
                en_journal: op["en_journal"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

/// Lo que pasa al pulsar el botón de una operación del catálogo:
/// se abre su formulario tipado y se dice el siguiente paso en
/// lenguaje llano. Aplicar entra al journal o se abstiene
/// nombrando lo que falta (`catalogo_aplicar`); ningún JSON llega
/// a la persona.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccionCatalogo {
    pub clase: String,
    pub nombre: String,
    pub siguiente_paso: String,
}

pub fn accion_de_catalogo(clase: &str) -> Option<AccionCatalogo> {
    let op = catalogo_accionable()
        .into_iter()
        .find(|o| o.clase == clase)?;
    let siguiente_paso = if op.clase == "interop" {
        "Elige los archivos a importar: verás qué entra, qué cambia y qué no entra, \
         y se importa solo, sin aprobar nada."
            .to_string()
    } else {
        format!(
            "«{}»: se abre su formulario; al aplicar entra al montaje con \
             motivos y deshacer exacto, o se abstiene nombrando lo que falta.",
            op.nombre
        )
    };
    Some(AccionCatalogo {
        clase: op.clase,
        nombre: op.nombre,
        siguiente_paso,
    })
}

#[cfg(test)]
mod superficie_importar_tests {
    use super::*;

    fn dir_temporal(nombre: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "edit-superficie-importar-{nombre}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn escribir(dir: &Path, nombre: &str, bytes: &[u8]) -> PathBuf {
        let ruta = dir.join(nombre);
        std::fs::write(&ruta, bytes).unwrap();
        ruta
    }

    #[test]
    fn clasifica_por_extension_y_firma() {
        let casos: &[(&str, &[u8], Clase, Firma)] = &[
            (
                "toma.mp4",
                b"\0\0\0\x18ftypmp42",
                Clase::Video,
                Firma::Coincide,
            ),
            (
                "voz.wav",
                b"RIFF\x24\0\0\0WAVEfmt ",
                Clase::Audio,
                Firma::Coincide,
            ),
            (
                "foto.png",
                &[0x89, b'P', b'N', b'G', 13, 10],
                Clase::Imagen,
                Firma::Coincide,
            ),
            (
                "foto.dng",
                b"II*\0\x08\0\0\0",
                Clase::RawFoto,
                Firma::Coincide,
            ),
            (
                "foto.raf",
                b"FUJIFILMCCD-RAW ",
                Clase::RawFoto,
                Firma::Coincide,
            ),
            (
                "foto.cr3",
                b"\0\0\0\x18ftypcrx ",
                Clase::RawFoto,
                Firma::Coincide,
            ),
            (
                "cine.braw",
                b"\0\0\0\x18ftypxxxx",
                Clase::RawVideo,
                Firma::SinFirmaConocida,
            ),
            (
                "proyecto.aep",
                b"RIFX\0\0\0\x10Egg!",
                Clase::ProyectoAfterEffects,
                Firma::Coincide,
            ),
            (
                "preset.ffx",
                b"RIFX\0\0\0\x10FFX!",
                Clase::PresetAfterEffects,
                Firma::Coincide,
            ),
            (
                "escena.blend",
                b"BLENDER-v400",
                Clase::EscenaBlender,
                Firma::Coincide,
            ),
            (
                "modelo.obj",
                b"v 0 0 0\nv 1 0 0\n",
                Clase::ModeloObj,
                Firma::Coincide,
            ),
            (
                "modelo.gltf",
                b"{\"asset\":{\"version\":\"2.0\"}}",
                Clase::ModeloGltf,
                Firma::Coincide,
            ),
            (
                "anuncio.html",
                b"<!DOCTYPE html><html>",
                Clase::ComposicionHtml,
                Firma::Coincide,
            ),
            (
                "subs.srt",
                b"1\n00:00:01,000 --> 00:00:02,000\nHola\n",
                Clase::Subtitulos,
                Firma::Coincide,
            ),
            (
                "subs.vtt",
                b"WEBVTT\n\n00:01.000 --> 00:02.000\nHola\n",
                Clase::Subtitulos,
                Firma::Coincide,
            ),
            (
                "meta.rpu",
                b"\x19\x00\x00",
                Clase::DolbyVision,
                Firma::SinFirmaConocida,
            ),
            (
                "raro.xyz",
                b"contenido",
                Clase::Desconocido,
                Firma::SinFirmaConocida,
            ),
            // Sin extensión: manda la cabecera.
            (
                "sin_nombre",
                b"BLENDER-v400",
                Clase::EscenaBlender,
                Firma::Coincide,
            ),
            // La extensión miente: contradice y nombra lo que parece.
            (
                "mentira.mp4",
                &[0x89, b'P', b'N', b'G', 13, 10, 26, 10],
                Clase::Video,
                Firma::Contradice {
                    parece: "una imagen PNG",
                },
            ),
            ("vacio.mp4", b"", Clase::Video, Firma::Vacia),
        ];
        for (nombre, cabecera, clase, firma) in casos {
            let c = clasificar(nombre, cabecera);
            assert_eq!(&c.clase, clase, "{nombre}");
            assert_eq!(&c.firma, firma, "{nombre}");
        }
        assert!(clasificar("sin_nombre", b"BLENDER-v400").por_contenido);
    }

    /// Fuzz de prefijos: toda truncación y mutación determinista de
    /// cabeceras conocidas clasifica sin pánico y con el mismo
    /// resultado al repetir (determinista, sin IA).
    #[test]
    fn fuzz_prefijos_clasificacion_nunca_panica() {
        let fixtures: &[(&str, &[u8])] = &[
            ("a.aep", b"RIFX\0\0\0\x10Egg!resto del proyecto"),
            ("a.ffx", b"RIFX\0\0\0\x10FFX!resto del preset"),
            ("a.blend", b"BLENDER-v400RENDH\0\0"),
            (
                "a.png",
                &[0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 0, 0, 13],
            ),
            ("a.mp4", b"\0\0\0\x18ftypmp42\0\0\0\0mp42isom"),
            ("a.html", b"<!DOCTYPE html><html><body>hola"),
            ("a.vtt", b"WEBVTT\n\n00:01.000 --> 00:02.000\nHola"),
            ("a.obj", b"mtllib a.mtl\nv 0 0 0\nf 1 2 3\n"),
            ("a.gltf", b"{\"asset\":{\"version\":\"2.0\"},\"meshes\":[]}"),
            ("a.dng", b"II*\0\x08\0\0\0\x01\0\xfe\0"),
            ("a.srt", b"1\n00:00:01,000 --> 00:00:02,000\nHola\n"),
            ("a.rpu", &[0x19, 0, 0x3c, 0x3d, 0x80, 0xff, 0x10]),
            ("sin_extension", b"\xff\xfe\xfd\xfc\xfb\xfa\xf9\xf8"),
        ];
        for (nombre, datos) in fixtures {
            for n in 0..=datos.len() {
                let c = clasificar(nombre, &datos[..n]);
                assert_eq!(c, clasificar(nombre, &datos[..n]), "{nombre} prefijo {n}");
            }
            // Mutaciones LCG deterministas de cada byte.
            let mut semilla = 0x2545_u64;
            for _ in 0..64 {
                let mut mutado = datos.to_vec();
                for byte in &mut mutado {
                    semilla = semilla
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    if semilla >> 63 == 1 {
                        *byte = (semilla >> 32) as u8;
                    }
                }
                let _ = clasificar(nombre, &mutado);
                for n in 0..=mutado.len() {
                    let _ = clasificar(nombre, &mutado[..n]);
                }
            }
        }
        // Nombres hostiles: sin extensión, puntos, unicode, rutas.
        for nombre in [
            "",
            ".",
            "..",
            ".aep",
            "a.",
            "áéí.blend",
            "C:\\x\\y.aep",
            "/tmp/.hidden",
        ] {
            let _ = clasificar(nombre, b"RIFX");
            let _ = clasificar(nombre, &[]);
        }
    }

    #[test]
    fn plan_inventario_autonomo_sin_aprobacion_y_dispatch() {
        let dir = dir_temporal("plan");
        let video = escribir(&dir, "toma.mp4", b"\0\0\0\x18ftypmp42resto");
        let obj = escribir(
            &dir,
            "cubo.obj",
            b"mtllib cubo.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        );
        let mtl = escribir(&dir, "cubo.mtl", b"newmtl rojo\nKd 1 0 0\n");
        let srt = escribir(
            &dir,
            "subs.srt",
            "1\n00:00:01,000 --> 00:00:02,000\nHola\n".as_bytes(),
        );
        let aep = escribir(&dir, "proyecto.aep", b"RIFX\0\0\0\x10Egg!resto");
        let raro = escribir(&dir, "raro.xyz", b"contenido");
        let plan = planificar(&[video, obj, mtl, srt, aep, raro]).unwrap();
        // Inventario visual: entra/cambia/no-entra en lenguaje llano.
        let ficha = |nombre: &str| plan.fichas.iter().find(|f| f.nombre == nombre).unwrap();
        assert!(ficha("toma.mp4").destino.entra());
        assert!(!ficha("toma.mp4").entra.is_empty());
        assert!(!ficha("toma.mp4").cambia.is_empty());
        assert!(ficha("cubo.obj").destino.entra());
        assert_eq!(ficha("cubo.obj").destino.clase_destino(), Some("scene3d"));
        assert_eq!(
            ficha("subs.srt").destino.clase_destino(),
            Some("subtitle_track")
        );
        assert!(!ficha("proyecto.aep").destino.entra());
        assert!(ficha("proyecto.aep").no_entra[0].contains("After Effects"));
        assert!(!ficha("raro.xyz").no_entra.is_empty());
        assert!(plan.resumen().contains("entran"));
        // Autónomo por defecto y sin aprobación: despacha directo.
        assert!(plan.autonomo);
        let acciones = despachar(&plan, &OpcionesImportacion::default()).unwrap();
        // El MTL viaja con su OBJ: 5 acciones para 6 archivos.
        assert_eq!(acciones.len(), 5);
        assert!(matches!(
            acciones[0],
            AccionImportacion::RegistrarMedio { .. }
        ));
        assert!(matches!(acciones[1], AccionImportacion::Editar(_)));
        assert!(matches!(acciones[2], AccionImportacion::Editar(_)));
        assert!(matches!(
            &acciones[3],
            AccionImportacion::Abstencion { nombre, motivo }
                if nombre == "proyecto.aep" && motivo.contains("After Effects")
        ));
        assert!(matches!(acciones[4], AccionImportacion::Abstencion { .. }));
        // Los originales quedan intactos: importar solo lee.
        assert_eq!(
            std::fs::read(dir.join("cubo.obj")).unwrap(),
            b"mtllib cubo.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n"
        );
        // Si un archivo cambia, en autónomo se rearma el inventario
        // y se sigue sin pedir aprobación; sin autónomo se detiene
        // solo a re-enseñarlo.
        std::fs::write(dir.join("toma.mp4"), b"\0\0\0\x18ftypmp42OTRO!").unwrap();
        assert!(despachar(&plan, &OpcionesImportacion::default()).is_ok());
        let manual = plan.clone().con_autonomo(false);
        let error = despachar(&manual, &OpcionesImportacion::default())
            .unwrap_err()
            .to_string();
        assert!(error.contains("sin aprobar nada"), "{error}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn errores_nombrados_y_validacion_no_finita() {
        let dir = dir_temporal("errores");
        assert!(
            planificar(&[])
                .unwrap_err()
                .to_string()
                .contains("al menos un archivo")
        );
        let falta = dir.join("no-existe.mp4");
        let error = planificar(&[falta]).unwrap_err().to_string();
        assert!(error.contains("No existe"), "{error}");
        let error = planificar(&[dir.clone()]).unwrap_err().to_string();
        assert!(error.contains("carpeta"), "{error}");
        // NaN / infinitos / fuera de rango: error con nombre.
        for malo in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, 241.0] {
            let opciones = OpcionesImportacion {
                fps: malo,
                ..Default::default()
            };
            let error = opciones.validar().unwrap_err().to_string();
            assert!(error.contains("fotogramas por segundo"), "{error}");
        }
        assert!(validar_numero("brillo", f64::NAN, 0.0, 1000.0).is_err());
        assert_eq!(validar_numero("brillo", 500.0, 0.0, 1000.0).unwrap(), 500.0);
        let opciones = OpcionesImportacion {
            duracion: 0,
            ..Default::default()
        };
        assert!(opciones.validar().is_err());
        let opciones = OpcionesImportacion {
            inicio: u64::MAX,
            duracion: 10,
            ..Default::default()
        };
        assert!(opciones.validar().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn selector_y_catalogo_accionable() {
        for ext in [
            "dng", "braw", "aep", "ffx", "blend", "obj", "gltf", "html", "srt", "vtt", "mp4",
        ] {
            assert!(EXTENSIONES_IMPORTAR.contains(&ext), "{ext}");
            assert!(
                filtro_windows_importar().contains(&format!("*.{ext}")),
                "{ext}"
            );
            assert!(
                filtro_zenity_importar().contains(&format!("*.{ext}")),
                "{ext}"
            );
        }
        let catalogo = catalogo_accionable();
        assert!(!catalogo.is_empty());
        for op in &catalogo {
            assert!(!op.nombre.is_empty() && !op.clase.is_empty());
            // Sin JSON ni jerga de payload en lo que ve la persona.
            assert!(!op.nombre.contains("panel-op"), "{}", op.nombre);
            let accion = accion_de_catalogo(&op.clase).unwrap();
            assert_eq!(accion.clase, op.clase);
            assert!(
                !accion.siguiente_paso.contains('{'),
                "{}",
                accion.siguiente_paso
            );
        }
        assert!(accion_de_catalogo("clase-inventada").is_none());
    }
}
