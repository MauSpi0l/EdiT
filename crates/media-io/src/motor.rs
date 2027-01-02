//! Selección explícita de motor de medios: nativo (Rust, sin proceso
//! externo), FFmpeg (proveedor externo) o Craft (puente local opt-in).
//!
//! Contrato, el mismo que ya regía piezas sueltas y aquí se hace único:
//!
//! - Pedir un motor concreto **nunca** cae en silencio a otro: si ese
//!   motor no puede con la operación y el material, se devuelve
//!   [`Abstencion`] con el motivo medible.
//! - `auto` es el motor nuestro por defecto: la persona no elige.
//!   Resuelve NATIVO primero siempre que el nativo cubra
//!   material×operación; FFmpeg solo trabaja como **excepción
//!   declarada** ([`Decision::excepcion`]) en la frontera donde el
//!   nativo no llega, con el motivo visible. Craft jamás entra en
//!   `auto`: es opt-in explícito (`DOUNO_CRAFT_MEDIA`).
//! - La capacidad nativa se decide por contenido y validación de
//!   perfil, no por extensión: Y4M progresivo en perfil base
//!   (8-bit C420/C420jpeg) o extendido con conform propio declarado
//!   (C422/C420p10/C422p10 → canónico 8-bit 4:2:0) y WAV PCM16
//!   48 kHz mono/estéreo o PCM24 48 kHz estéreo, y material de
//!   cámara MP4/MOV/MKV/MXF en la tabla medida de `camara`
//!   (H.264/HEVC/ProRes/MPEG-2 + AAC, conformidad 2026-12-28).
//!   Fuera de tabla: abstención declarada, nunca sustitución.
//! - Reconocer no es decodificar: el probe nativo reconoce todo
//!   material válido por contenido (`reconocimiento`, 34 formatos
//!   de media por firma más Y4M/MXF) con pistas, códecs nombrados
//!   y duración/color de cabecera; ninguna operación de
//!   decodificación fuera de tabla devuelve un «no reconocido»
//!   genérico, sino el motivo exacto por códec/contenedor y su
//!   ruta de cierre.
//!
//! Mapa completo por códec/formato/operación y migración:
//! `docs/MOTOR-NATIVO-Y-FFMPEG.md`.

use douno_core::{Result, SR};
use std::fmt;
use std::path::Path;

use crate::{camara, filmcraft_sniff, native, native_inspector, pcm24, reconocimiento};

/// Motor que ejecuta una operación de medios.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motor {
    /// Rust propio, sin proceso externo: Y4M + WAV PCM (ver módulo).
    Nativo,
    /// Proveedor externo FFmpeg/ffprobe (`DOUNO_FFMPEG`/`DOUNO_FFPROBE`).
    Ffmpeg,
    /// Puente Craft local opt-in (`DOUNO_CRAFT_MEDIA`, ruta absoluta).
    Craft,
}

impl Motor {
    /// Enumeración canónica: el catálogo del editor deriva sus filas
    /// de aquí; añadir un motor sin fila rompe la prueba de contrato.
    pub const TODOS: [Self; 3] = [Self::Nativo, Self::Ffmpeg, Self::Craft];
    pub fn nombre(self) -> &'static str {
        match self {
            Motor::Nativo => "nativo",
            Motor::Ffmpeg => "ffmpeg",
            Motor::Craft => "craft",
        }
    }
    /// Etiqueta de la superficie principal, en lenguaje de editor;
    /// el nombre canónico queda para el detalle técnico avanzado.
    pub fn etiqueta_editor(self) -> &'static str {
        match self {
            Motor::Nativo => "El nuestro",
            Motor::Ffmpeg => "Compatibilidad",
            Motor::Craft => "Puente local",
        }
    }
}

/// Lo que pide la superficie (CLI/panel): un motor concreto o `auto`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Solicitud {
    Auto,
    Solo(Motor),
}

impl Solicitud {
    pub fn parse(texto: &str) -> Result<Self> {
        match texto.to_ascii_lowercase().as_str() {
            "auto" => Ok(Solicitud::Auto),
            // Alias históricos del CLI (`--backend native|external`).
            "nativo" | "native" => Ok(Solicitud::Solo(Motor::Nativo)),
            "ffmpeg" | "external" | "externo" => Ok(Solicitud::Solo(Motor::Ffmpeg)),
            "craft" => Ok(Solicitud::Solo(Motor::Craft)),
            otro => {
                Err(format!("motor desconocido {otro:?}: usa auto, nativo, ffmpeg o craft").into())
            }
        }
    }
    /// Nombre canónico de la solicitud (`auto|nativo|ffmpeg|craft`):
    /// el que viaja a superficies y al journal, sin alias.
    pub fn nombre(self) -> &'static str {
        match self {
            Solicitud::Auto => "auto",
            Solicitud::Solo(motor) => motor.nombre(),
        }
    }
}

/// Operaciones de lectura que hoy tienen más de un motor posible.
/// La exportación se decide en `douno-export::Backend` con el mismo
/// vocabulario; el resto de operaciones (mux MP4/H.264/AAC, loudnorm,
/// filtros) son solo-FFmpeg hoy y el mapa del doc lo declara.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operacion {
    /// Duración/geometría/canales sin decodificar todo el material.
    Probe,
    /// Audio mono f32 a 48 kHz para análisis.
    AudioMono48,
    /// Fotogramas grises 96×54 a 5 fps para análisis de movimiento.
    Gris5,
    /// Proxy de preview Y4M a geometría/fps de `preview::Spec`.
    ProxyPreview,
    /// Vídeo RGB24 muestreado (medición de corrientes, referencia).
    VideoRgb,
    /// Audio estéreo f32 a 48 kHz (medición loudness/RMS).
    AudioEstereo48,
}

impl Operacion {
    /// Enumeración canónica: filas del inspector y catálogo salen de
    /// aquí, no de una lista copiada en la superficie.
    pub const TODAS: [Self; 6] = [
        Self::Probe,
        Self::AudioMono48,
        Self::Gris5,
        Self::ProxyPreview,
        Self::VideoRgb,
        Self::AudioEstereo48,
    ];
    /// Qué hace, en lenguaje de editor (superficie principal). El
    /// match es exhaustivo: una operación nueva exige su descripción.
    pub fn descripcion_editor(self) -> &'static str {
        match self {
            Self::Probe => "reconocer el material: duración, tamaño de imagen y canales",
            Self::AudioMono48 => "escuchar el material para análisis de voz y ritmo",
            Self::Gris5 => "mirar el movimiento en miniatura para detectar cortes y ritmo",
            Self::ProxyPreview => "previsualizar con una copia ligera sin tocar el original",
            Self::VideoRgb => "medir color y planos sobre fotogramas de muestra",
            Self::AudioEstereo48 => "medir volumen y picos del sonido tal como se oirá",
        }
    }
    pub fn parse(texto: &str) -> Result<Self> {
        match texto.to_ascii_lowercase().as_str() {
            "probe" => Ok(Operacion::Probe),
            "audio" => Ok(Operacion::AudioMono48),
            "gris" | "gray" => Ok(Operacion::Gris5),
            "proxy" => Ok(Operacion::ProxyPreview),
            "rgb" => Ok(Operacion::VideoRgb),
            "estereo" => Ok(Operacion::AudioEstereo48),
            otro => Err(format!(
                "operación desconocida {otro:?}: usa probe, audio, gris, proxy, rgb o estereo"
            )
            .into()),
        }
    }
    pub fn nombre(self) -> &'static str {
        match self {
            Operacion::Probe => "probe",
            Operacion::AudioMono48 => "audio",
            Operacion::Gris5 => "gris",
            Operacion::ProxyPreview => "proxy",
            Operacion::VideoRgb => "rgb",
            Operacion::AudioEstereo48 => "estereo",
        }
    }
}

/// Decisión tomada y por qué; el motivo viaja a la superficie para que
/// la persona vea qué motor trabajó, no solo el resultado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub motor: Motor,
    pub motivo: String,
    /// `true` solo cuando `auto` tuvo que salir del motor nuestro:
    /// FFmpeg trabaja como excepción declarada en la frontera donde
    /// el nativo no llega, nunca como elección silenciosa. Pedir
    /// FFmpeg explícitamente no es excepción: es la solicitud.
    pub excepcion: bool,
}

/// El motor pedido no puede con esto. No es un error operativo: es la
/// respuesta honesta con motivo, y no se crea ni se sustituye nada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Abstencion {
    pub motivo: String,
}

impl fmt::Display for Abstencion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "abstención de motor: {}", self.motivo)
    }
}

impl std::error::Error for Abstencion {}

fn abstencion(motivo: impl Into<String>) -> Abstencion {
    Abstencion {
        motivo: motivo.into(),
    }
}

/// ¿El archivo es Y4M por contenido (no por extensión)?
fn es_y4m_contenido(path: &Path) -> bool {
    use std::io::Read;
    let mut buf = [0u8; 9];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut buf))
        .is_ok_and(|()| &buf == b"YUV4MPEG2")
}

/// Foto decodificada en el editor (PNG/JPEG propios o RAW foto de
/// la frontera aislada con demosaic propio), RGB24 de rango
/// completo: la superficie del editor (probe/gris/RGB/proxy)
/// trabaja sobre esto sin saber el formato de origen.
pub struct FotoNativa {
    pub formato: &'static str,
    pub ancho: u32,
    pub alto: u32,
    pub rgb: Vec<u8>,
    /// Descripción en lenguaje de editor para el motivo de decisión.
    pub descripcion: String,
}

/// `None` si el contenido no es foto PNG/JPEG/RAW; `Some(Err)` con
/// la abstención exacta si lo es pero sale de la tabla medida
/// (modo RAW no cubierto, cámara fuera de la base medida…).
pub fn foto_nativa(path: &Path) -> Option<Result<FotoNativa>> {
    // RAW foto por contenido, sin leer el archivo entero dos veces:
    // la frontera reconoce por cabecera/cola acotadas y decodifica.
    if let Some(raw) = douno_raw_frontera::reconocer_path(path) {
        if raw.formato.es_foto() {
            return Some(
                douno_raw_frontera::decodificar_foto(path)
                    .map(|foto| FotoNativa {
                        formato: foto.formato.id(),
                        ancho: foto.ancho,
                        alto: foto.alto,
                        rgb: foto.rgb8_srgb(),
                        descripcion: format!(
                            "{}; superficie en sRGB declarado desde el RGB16 lineal",
                            foto.descripcion_editor()
                        ),
                    })
                    .map_err(|e| e.to_string().into()),
            );
        }
        // RAW de cine no es foto: sigue el reconocimiento general,
        // que se abstiene nombrando el SDK propietario.
        return None;
    }
    let datos = std::fs::read(path).ok()?;
    if datos.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]) {
        return Some(crate::png::png_decodificar_rgba(&datos).map(|png| {
            let descripcion = format!(
                "imagen PNG {}×{} decodificada por el motor propio (inflate completo, CRC verificado{})",
                png.ancho,
                png.alto,
                if png.notas.is_empty() {
                    String::new()
                } else {
                    format!("; {}", png.notas.join("; "))
                }
            );
            FotoNativa {
                formato: "png",
                ancho: png.ancho,
                alto: png.alto,
                rgb: png
                    .rgba
                    .chunks_exact(4)
                    .flat_map(|p| [p[0], p[1], p[2]])
                    .collect(),
                descripcion,
            }
        }));
    }
    if datos.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(crate::jpeg::jpeg_decodificar_rgb(&datos).map(|jpg| {
            let descripcion = format!(
                "foto JPEG{} {}×{} {} decodificada por el motor propio (Huffman, IDCT propio{})",
                if jpg.progresivo { " progresiva" } else { "" },
                jpg.ancho,
                jpg.alto,
                jpg.muestreo,
                if jpg.notas.is_empty() {
                    String::new()
                } else {
                    format!("; {}", jpg.notas.join("; "))
                }
            );
            FotoNativa {
                formato: "jpeg",
                ancho: jpg.ancho,
                alto: jpg.alto,
                rgb: jpg.rgb,
                descripcion,
            }
        }));
    }
    None
}

/// Capacidad nativa exacta para (operación, material):
/// `Ok(motivo)` si el motor nativo puede, `Err(motivo)` si se abstiene.
fn capacidad_nativa(op: Operacion, path: &Path) -> std::result::Result<String, String> {
    if es_y4m_contenido(path) {
        return match native::Y4m::open(path) {
            Ok(v) => match op {
                Operacion::Probe
                | Operacion::Gris5
                | Operacion::ProxyPreview
                | Operacion::VideoRgb => Ok(if v.perfil.es_extendido() {
                    format!(
                        "Y4M {}×{} {} progresivo: perfil extendido con conform propio \
                         declarado al formato de trabajo ({})",
                        v.width,
                        v.height,
                        v.perfil.etiqueta(),
                        v.perfil.descripcion_editor()
                    )
                } else {
                    format!(
                        "Y4M {}×{} C420 progresivo dentro del perfil nativo",
                        v.width, v.height
                    )
                }),
                Operacion::AudioMono48 | Operacion::AudioEstereo48 => {
                    Err("Y4M no lleva audio: el motor nativo no inventa una pista".into())
                }
            },
            Err(e) => Err(format!("Y4M fuera del perfil nativo: {e}")),
        };
    }
    if let Ok((canales, frames, rate)) = native::wav_info48(path) {
        return match op {
            Operacion::Probe | Operacion::AudioMono48 | Operacion::AudioEstereo48 => {
                Ok(match native::wav_sondear(path) {
                    Ok(info) => format!(
                        "WAV {} {}-bit {rate} Hz, {canales} canal(es), {frames} muestras a 48 kHz: perfil nativo{}",
                        if info.flotante { "float" } else { "PCM" },
                        info.bits,
                        info.conform
                            .map(|c| format!(" (conform declarado: {c})"))
                            .unwrap_or_default()
                    ),
                    Err(_) => format!(
                        "WAV {rate} Hz, {canales} canal(es), {frames} muestras: perfil nativo"
                    ),
                })
            }
            Operacion::Gris5 | Operacion::ProxyPreview | Operacion::VideoRgb => {
                Err("WAV no lleva imagen: no hay fotogramas que analizar".into())
            }
        };
    }
    if let Ok(frames) = pcm24::info(path) {
        return match op {
            Operacion::Probe | Operacion::AudioMono48 | Operacion::AudioEstereo48 => Ok(format!(
                "WAV PCM24 48 kHz, {frames} muestras por canal: perfil nativo"
            )),
            Operacion::Gris5 | Operacion::ProxyPreview | Operacion::VideoRgb => {
                Err("WAV no lleva imagen: no hay fotogramas que analizar".into())
            }
        };
    }
    // Foto PNG/JPEG: decodificador propio compartido. Fuera de
    // tabla (Adam7, JPEG aritmético/sin pérdida/12-bit/CMYK) la
    // abstención nombra la variante exacta.
    if let Some(foto) = foto_nativa(path) {
        match foto {
            Ok(foto) => {
                return match op {
                    Operacion::Probe
                    | Operacion::VideoRgb
                    | Operacion::Gris5
                    | Operacion::ProxyPreview => Ok(foto.descripcion),
                    Operacion::AudioMono48 | Operacion::AudioEstereo48 => Err(format!(
                        "la {} no lleva sonido: no se inventa una pista",
                        match foto.formato {
                            "jpeg" => "foto JPEG",
                            "png" => "imagen PNG",
                            _ => "foto RAW",
                        }
                    )),
                };
            }
            Err(e) => {
                // Fuera de tabla: decodificar se abstiene con la
                // variante exacta; el probe sigue reconociendo por
                // cabecera universal (abajo) y el audio nombra la
                // ausencia de pista, no el fallo de decodificación.
                match op {
                    Operacion::Probe => {}
                    Operacion::AudioMono48 | Operacion::AudioEstereo48 => {
                        let es_jpeg =
                            std::fs::read(path).is_ok_and(|d| d.starts_with(&[0xFF, 0xD8, 0xFF]));
                        let es_raw = douno_raw_frontera::reconocer_path(path)
                            .is_some_and(|r| r.formato.es_foto());
                        return Err(format!(
                            "la {} no lleva sonido: no se inventa una pista",
                            if es_raw {
                                "foto RAW"
                            } else if es_jpeg {
                                "foto JPEG"
                            } else {
                                "imagen PNG"
                            }
                        ));
                    }
                    _ => {
                        return Err(e
                            .to_string()
                            .trim_start_matches("abstención de motor: ")
                            .to_string());
                    }
                }
            }
        }
    }
    // Material de cámara en tabla medida: decodificación nativa.
    // El motivo de rechazo viaja tal cual (códec/duración), no un
    // genérico falso: la persona lee por qué no entra.
    let rechazo_camara = match camara::capacidad(op, path) {
        Ok(motivo) => return Ok(motivo),
        Err(motivo) => motivo,
    };
    // Reconocimiento universal por contenido: el probe siempre
    // reconoce el material válido (34 formatos de media por firma
    // más Y4M/MXF y firmas propias) con pistas y códecs nombrados;
    // decodificar fuera de tabla se abstiene con el motivo exacto
    // por códec/contenedor y su ruta de cierre. Solo lo que no es
    // material de edición devuelve Err, y nombra lo que sí es.
    match reconocimiento::reconocer(path) {
        Ok(info) => match op {
            Operacion::Probe => Ok(format!(
                "reconocido por contenido: {}",
                info.descripcion_editor()
            )),
            Operacion::AudioMono48 | Operacion::AudioEstereo48 => {
                Err(info.motivo_no_decodificable(false))
            }
            Operacion::Gris5 | Operacion::ProxyPreview | Operacion::VideoRgb => {
                Err(info.motivo_no_decodificable(true))
            }
        },
        Err(motivo) => {
            // Si es contenedor de cámara, el rechazo medido de
            // camara es más exacto que el de reconocimiento.
            if matches!(
                filmcraft_sniff::inspect(path),
                Ok(Some(
                    filmcraft_sniff::Kind::Mp4
                        | filmcraft_sniff::Kind::QuickTime
                        | filmcraft_sniff::Kind::ThreeGp
                        | filmcraft_sniff::Kind::M4a
                        | filmcraft_sniff::Kind::WebM
                        | filmcraft_sniff::Kind::Matroska
                ))
            ) {
                Err(format!(
                    "material de cámara fuera de la tabla medida: {rechazo_camara}"
                ))
            } else {
                Err(motivo)
            }
        }
    }
}

/// Capacidad Craft: puente opt-in con binario absoluto existente.
/// Hoy el contrato del puente es audio mono48 y fotograma preview;
/// probe/gris/exportación no están en ese contrato.
fn capacidad_craft(op: Operacion) -> std::result::Result<String, String> {
    let binario = std::env::var_os("DOUNO_CRAFT_MEDIA")
        .ok_or("Craft es opt-in y DOUNO_CRAFT_MEDIA no está definido")?;
    let ruta = Path::new(&binario);
    if !ruta.is_absolute() {
        return Err("DOUNO_CRAFT_MEDIA debe ser una ruta absoluta local".into());
    }
    if !ruta.is_file() {
        return Err(format!("binario Craft no encontrado en {}", ruta.display()));
    }
    match op {
        Operacion::AudioMono48 => Ok("puente Craft local con contrato audio-mono48".into()),
        Operacion::Probe
        | Operacion::Gris5
        | Operacion::ProxyPreview
        | Operacion::VideoRgb
        | Operacion::AudioEstereo48 => Err(
            "el contrato del puente Craft hoy es audio-mono48 y fotograma preview; \
             probe/gris/proxy/rgb/estereo no están en el contrato"
                .into(),
        ),
    }
}

/// Decide el motor para (operación, material) según la solicitud.
/// Sin fallback silencioso: `Solo(m)` o trabaja `m` o hay abstención.
pub fn decidir(
    op: Operacion,
    path: &Path,
    solicitud: Solicitud,
) -> std::result::Result<Decision, Abstencion> {
    match solicitud {
        Solicitud::Solo(Motor::Nativo) => capacidad_nativa(op, path)
            .map(|motivo| Decision {
                motor: Motor::Nativo,
                motivo,
                excepcion: false,
            })
            .map_err(abstencion),
        Solicitud::Solo(Motor::Craft) => capacidad_craft(op)
            .map(|motivo| Decision {
                motor: Motor::Craft,
                motivo,
                excepcion: false,
            })
            .map_err(abstencion),
        Solicitud::Solo(Motor::Ffmpeg) => Ok(Decision {
            motor: Motor::Ffmpeg,
            motivo: "proveedor FFmpeg pedido explícitamente".into(),
            excepcion: false,
        }),
        Solicitud::Auto => match capacidad_nativa(op, path) {
            Ok(motivo) => Ok(Decision {
                motor: Motor::Nativo,
                motivo: format!("auto: motor nuestro por defecto; {motivo}"),
                excepcion: false,
            }),
            Err(motivo) => Ok(Decision {
                motor: Motor::Ffmpeg,
                motivo: format!(
                    "auto: excepción declarada — el motor nuestro no llega aquí \
                     ({motivo}); trabaja FFmpeg solo en esta frontera"
                ),
                excepcion: true,
            }),
        },
    }
}

/// Probe nativo con su alcance declarado. `solo_cabecera` distingue el
/// probe ISO-BMFF (duración/pistas de `mvhd`, códecs sin tocar) del
/// probe completo Y4M/WAV, para que nadie lo lea como decodificación.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeNativo {
    pub formato: &'static str,
    pub duracion_muestras: u64,
    pub tiene_audio: bool,
    pub tiene_video: bool,
    pub ancho: Option<usize>,
    pub alto: Option<usize>,
    pub fps_num: Option<u64>,
    pub fps_den: Option<u64>,
    pub cuadros: Option<usize>,
    pub canales: Option<u16>,
    pub solo_cabecera: bool,
    /// Reconocimiento completo cuando el probe sale de la cabecera
    /// universal (material válido fuera de las rutas completas):
    /// pistas, códecs nombrados, estado y ruta por pista.
    pub reconocimiento: Option<reconocimiento::InfoReconocida>,
}

pub fn probe_nativo(path: &Path) -> std::result::Result<ProbeNativo, Abstencion> {
    if es_y4m_contenido(path) {
        let v = native::Y4m::open(path).map_err(|e| abstencion(e.to_string()))?;
        return Ok(ProbeNativo {
            formato: "y4m",
            duracion_muestras: v.duration(),
            tiene_audio: false,
            tiene_video: true,
            ancho: Some(v.width),
            alto: Some(v.height),
            fps_num: Some(v.fps_num),
            fps_den: Some(v.fps_den),
            cuadros: Some(v.frame_count()),
            canales: None,
            solo_cabecera: false,
            reconocimiento: None,
        });
    }
    if let Ok((canales, frames, _rate)) = native::wav_info48(path) {
        return Ok(ProbeNativo {
            formato: "wav-pcm16",
            duracion_muestras: frames,
            tiene_audio: true,
            tiene_video: false,
            ancho: None,
            alto: None,
            fps_num: None,
            fps_den: None,
            cuadros: None,
            canales: Some(canales),
            solo_cabecera: false,
            reconocimiento: None,
        });
    }
    if let Ok(frames) = pcm24::info(path) {
        return Ok(ProbeNativo {
            formato: "wav-pcm24",
            duracion_muestras: frames,
            tiene_audio: true,
            tiene_video: false,
            ancho: None,
            alto: None,
            fps_num: None,
            fps_den: None,
            cuadros: None,
            canales: Some(2),
            solo_cabecera: false,
            reconocimiento: None,
        });
    }
    if let Some(Ok(foto)) = foto_nativa(path) {
        return Ok(ProbeNativo {
            formato: foto.formato,
            duracion_muestras: 0,
            tiene_audio: false,
            tiene_video: true,
            ancho: Some(foto.ancho as usize),
            alto: Some(foto.alto as usize),
            fps_num: None,
            fps_den: None,
            cuadros: Some(1),
            canales: None,
            solo_cabecera: false,
            reconocimiento: None,
        });
    }
    if let Ok(info) = camara::inspeccionar(path) {
        if info.codec_video.is_some() || info.tiene_audio {
            return Ok(ProbeNativo {
                formato: info.contenedor,
                duracion_muestras: info.duracion_muestras,
                tiene_audio: info.tiene_audio,
                tiene_video: info.codec_video.is_some(),
                ancho: info.ancho,
                alto: info.alto,
                fps_num: None,
                fps_den: None,
                cuadros: Some(info.cuadros),
                canales: None,
                solo_cabecera: false,
                reconocimiento: None,
            });
        }
    }
    // RAW de cine (BRAW wide+mdat, CRM crx) no es ISO-BMFF de
    // cabecera genérica: su probe es el reconocimiento de la
    // frontera, con la abstención del SDK nombrada.
    let es_raw_cine = douno_raw_frontera::reconocer_path(path)
        .is_some_and(|r| !r.formato.es_foto());
    // Solo cabecera ISO-BMFF, declarado como tal.
    if !es_raw_cine
        && matches!(
        filmcraft_sniff::inspect(path),
        Ok(Some(
            filmcraft_sniff::Kind::Mp4
                | filmcraft_sniff::Kind::QuickTime
                | filmcraft_sniff::Kind::ThreeGp
                | filmcraft_sniff::Kind::M4a
        ))
    ) {
        let h = native_inspector::inspect(path).map_err(|e| abstencion(e.to_string()))?;
        let muestras = (u128::from(h.duration) * u128::from(SR) / u128::from(h.timescale)) as u64;
        return Ok(ProbeNativo {
            formato: "iso-bmff-cabecera",
            duracion_muestras: muestras,
            // Sin leer códecs no se afirma qué lleva cada pista.
            tiene_audio: false,
            tiene_video: false,
            ancho: None,
            alto: None,
            fps_num: None,
            fps_den: None,
            cuadros: None,
            canales: None,
            solo_cabecera: true,
            reconocimiento: None,
        });
    }
    // Reconocimiento universal: todo material válido tiene probe
    // nativo de cabecera con pistas y códecs nombrados, aunque su
    // decodificación aún no esté en la tabla medida. Solo lo que
    // no es material de edición se abstiene, nombrando lo que es.
    match reconocimiento::reconocer(path) {
        Ok(info) => {
            let imagen = info.pistas.iter().find(|p| {
                matches!(
                    p.tipo,
                    reconocimiento::TipoPista::Video | reconocimiento::TipoPista::Imagen
                )
            });
            let audio = info
                .pistas
                .iter()
                .find(|p| p.tipo == reconocimiento::TipoPista::Audio);
            Ok(ProbeNativo {
                formato: info.formato_corto,
                duracion_muestras: info.duracion_muestras48().unwrap_or(0),
                tiene_audio: info.tiene_audio(),
                tiene_video: info.tiene_imagen(),
                ancho: imagen.and_then(|p| p.ancho).map(|v| v as usize),
                alto: imagen.and_then(|p| p.alto).map(|v| v as usize),
                fps_num: None,
                fps_den: None,
                cuadros: None,
                canales: audio.and_then(|p| p.canales),
                solo_cabecera: !info.todo_decodificable(),
                reconocimiento: Some(info),
            })
        }
        Err(motivo) => Err(abstencion(motivo)),
    }
}

/// Audio mono 48 kHz con el motor decidido. La decisión se toma aquí
/// dentro para que ningún llamador pueda pedir nativo y recibir otro.
pub fn audio_mono48(path: &Path, solicitud: Solicitud) -> Result<Vec<f32>> {
    let decision = decidir(Operacion::AudioMono48, path, solicitud)?;
    match decision.motor {
        Motor::Nativo => {
            if pcm24::info(path).is_ok() {
                // PCM24 exacto f32 (sin cuantizar a i16): mono =
                // media de canales tras downmix declarado si >2.
                let (frames, canales, mascara) = pcm24::info_canales(path)?;
                let mut bytes = Vec::new();
                pcm24::decode(path, 0, frames, &mut bytes, || false)?;
                let muestras: Vec<f32> = bytes
                    .chunks_exact(4)
                    .map(|f| f32::from_le_bytes(f.try_into().unwrap()))
                    .collect();
                if canales > 2 {
                    let pcm = native::Pcm {
                        channels: canales,
                        data: muestras
                            .iter()
                            .map(|v| (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
                            .collect(),
                    };
                    Ok(native::downmix_estereo(&pcm, mascara).mono())
                } else {
                    Ok(muestras
                        .chunks_exact(usize::from(canales))
                        .map(|f| f.iter().sum::<f32>() / f32::from(canales))
                        .collect())
                }
            } else if native::wav_info48(path).is_ok() {
                native::wav_mono48(path)
            } else {
                // Audio de cámara en tabla medida; multicanal con
                // downmix ITU declarado antes de mono (A12), nunca
                // media con LFE ni canales descartados en silencio.
                let canales = camara::audio48(path)?;
                Ok(native::downmix_estereo_f32(&canales, 0)
                    .iter()
                    .map(|[l, r]| (l + r) / 2.0)
                    .collect())
            }
        }
        Motor::Craft => crate::craft_provider::audio_mono48(path),
        Motor::Ffmpeg => crate::audio_ffmpeg(path),
    }
}

/// Fotogramas grises 96×54 a 5 fps con el motor decidido.
pub fn gris5(path: &Path, solicitud: Solicitud) -> Result<Vec<u8>> {
    let decision = decidir(Operacion::Gris5, path, solicitud)?;
    match decision.motor {
        Motor::Nativo => {
            if es_y4m_contenido(path) {
                native::gray(path)
            } else if let Some(foto) = foto_nativa(path) {
                // Foto: un cuadro gris 96×54 (luma BT.601 rango completo).
                let foto = foto?;
                let (sw, sh) = (foto.ancho as usize, foto.alto as usize);
                let mut out = Vec::with_capacity(96 * 54);
                for y in 0..54 {
                    for x in 0..96 {
                        let i = ((y * sh / 54) * sw + x * sw / 96) * 3;
                        let (r, g, b) = (
                            u32::from(foto.rgb[i]),
                            u32::from(foto.rgb[i + 1]),
                            u32::from(foto.rgb[i + 2]),
                        );
                        out.push(((299 * r + 587 * g + 114 * b + 500) / 1000) as u8);
                    }
                }
                Ok(out)
            } else {
                camara::gris5(path)
            }
        }
        Motor::Craft => Err(abstencion(
            "Craft no tiene contrato de gris5; no se sustituye por otro motor",
        )
        .into()),
        Motor::Ffmpeg => crate::gray_ffmpeg(path),
    }
}

/// Audio estéreo f32 48 kHz con el motor decidido (medición).
/// Nativo: WAV PCM16 mono (duplicado, declarado) / estéreo y PCM24
/// estéreo, exacto. FFmpeg: excepción declarada fuera de perfil.
pub fn audio_estereo48(path: &Path, solicitud: Solicitud) -> Result<(Vec<[f32; 2]>, Decision)> {
    let decision = decidir(Operacion::AudioEstereo48, path, solicitud)?;
    let muestras = match decision.motor {
        Motor::Nativo => {
            if pcm24::info(path).is_ok() {
                // PCM24 exacto f32; multicanal downmix ITU declarado.
                let (frames, canales, mascara) = pcm24::info_canales(path)?;
                let mut bytes = Vec::new();
                pcm24::decode(path, 0, frames, &mut bytes, || false)?;
                let muestras: Vec<f32> = bytes
                    .chunks_exact(4)
                    .map(|f| f32::from_le_bytes(f.try_into().unwrap()))
                    .collect();
                match canales {
                    1 => muestras.iter().map(|&x| [x, x]).collect(),
                    2 => muestras
                        .chunks_exact(2)
                        .map(|c| [c[0], c[1]])
                        .collect(),
                    _ => {
                        let pcm = native::Pcm {
                            channels: canales,
                            data: muestras
                                .iter()
                                .map(|v| {
                                    (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16
                                })
                                .collect(),
                        };
                        native::downmix_estereo(&pcm, mascara)
                            .data
                            .chunks_exact(2)
                            .map(|c| [c[0] as f32 / 32768.0, c[1] as f32 / 32768.0])
                            .collect()
                    }
                }
            } else if native::wav_info48(path).is_ok() {
                let pcm = native::read_wav48(path)?;
                match pcm.channels {
                    1 => pcm
                        .data
                        .iter()
                        .map(|&v| {
                            let x = v as f32 / 32768.0;
                            [x, x]
                        })
                        .collect(),
                    _ => pcm
                        .data
                        .chunks_exact(2)
                        .map(|c| [c[0] as f32 / 32768.0, c[1] as f32 / 32768.0])
                        .collect(),
                }
            } else {
                // Audio de cámara: mono duplicado declarado,
                // estéreo tal cual, multicanal downmix ITU (A12).
                let canales = camara::audio48(path)?;
                native::downmix_estereo_f32(&canales, 0)
            }
        }
        Motor::Craft => {
            return Err(abstencion(
                "Craft no tiene contrato de audio estéreo; no se sustituye por otro motor",
            )
            .into());
        }
        Motor::Ffmpeg => {
            let o = crate::checked(
                crate::ffmpeg()
                    .args(["-v", "error", "-nostdin", "-i"])
                    .arg(path)
                    .args([
                        "-map", "0:a:0", "-vn", "-ac", "2", "-ar", "48000", "-t", "1800", "-f",
                        "f32le", "pipe:1",
                    ]),
            )?;
            o.stdout
                .chunks_exact(8)
                .map(|f| {
                    [
                        f32::from_le_bytes(f[..4].try_into().unwrap()),
                        f32::from_le_bytes(f[4..].try_into().unwrap()),
                    ]
                })
                .collect()
        }
    };
    Ok((muestras, decision))
}

/// Vídeo RGB24 muestreado a `fps`, estirado a `ancho`×`alto` (misma
/// geometría que `scale=W:H` de la ruta FFmpeg de medición).
/// Nativo: Y4M C420, conversión limitado BT.601 aproximada de preview
/// (declarada: sirve a medición relativa —cortes, paleta mediana—,
/// no es color gestionado; la paridad de gris medida está en el doc).
pub fn video_rgb(
    path: &Path,
    solicitud: Solicitud,
    ancho: usize,
    alto: usize,
    fps: u64,
) -> Result<(Vec<u8>, Decision)> {
    if ancho == 0 || alto == 0 || fps == 0 {
        return Err("video_rgb: geometría/fps deben ser positivos".into());
    }
    let decision = decidir(Operacion::VideoRgb, path, solicitud)?;
    let frames =
        match decision.motor {
            Motor::Nativo if !es_y4m_contenido(path) && foto_nativa(path).is_none() => {
                camara::video_rgb(path, ancho, alto, fps)?
            }
            Motor::Nativo if !es_y4m_contenido(path) => {
                // Foto: un cuadro RGB estirado a la geometría pedida.
                let foto = foto_nativa(path).expect("foto comprobada")?;
                let (sw, sh) = (foto.ancho as usize, foto.alto as usize);
                let mut out = Vec::with_capacity(ancho * alto * 3);
                for y in 0..alto {
                    for x in 0..ancho {
                        let i = ((y * sh / alto) * sw + x * sw / ancho) * 3;
                        out.extend_from_slice(&foto.rgb[i..i + 3]);
                    }
                }
                out
            }
            Motor::Nativo => {
                let mut v = native::Y4m::open(path)?;
                let mut yuv = Vec::new();
                let mut out = Vec::new();
                let paso = (SR as u64 / fps).max(1);
                for sample in (0..v.duration()).step_by(paso as usize) {
                    v.frame_at(sample, &mut yuv)?;
                    out.extend(yuv420_a_rgb24(&yuv, v.width, v.height, ancho, alto));
                }
                out
            }
            Motor::Craft => return Err(abstencion(
                "Craft no tiene contrato de vídeo RGB muestreado; no se sustituye por otro motor",
            )
            .into()),
            Motor::Ffmpeg => {
                let vf = format!("fps={fps},scale={ancho}:{alto},format=rgb24");
                let o = crate::checked(
                    crate::ffmpeg()
                        .args(["-v", "error", "-nostdin", "-i"])
                        .arg(path)
                        .args([
                            "-map", "0:v:0", "-an", "-sn", "-dn", "-vf", &vf, "-threads", "1",
                            "-t", "1800", "-f", "rawvideo", "pipe:1",
                        ]),
                )?;
                let tam = ancho * alto * 3;
                let mut bytes = o.stdout;
                bytes.truncate(bytes.len() / tam * tam);
                bytes
            }
        };
    Ok((frames, decision))
}

/// YUV420 limitado → RGB24 estirado, vecino más cercano, BT.601
/// aproximado (el mismo de `preview::rgb_fit` sin letterbox).
pub fn yuv420_a_rgb24(src: &[u8], sw: usize, sh: usize, ancho: usize, alto: usize) -> Vec<u8> {
    let mut out = vec![0u8; ancho * alto * 3];
    let p = sw * sh;
    for y in 0..alto {
        let sy = y * sh / alto;
        for x in 0..ancho {
            let sx = x * sw / ancho;
            let c = (src[sy * sw + sx] as i32 - 16).max(0);
            let u = src[p + sy / 2 * (sw / 2) + sx / 2] as i32 - 128;
            let v = src[p + p / 4 + sy / 2 * (sw / 2) + sx / 2] as i32 - 128;
            let i = (y * ancho + x) * 3;
            out[i] = ((298 * c + 409 * v + 128) >> 8).clamp(0, 255) as u8;
            out[i + 1] = ((298 * c - 100 * u - 208 * v + 128) >> 8).clamp(0, 255) as u8;
            out[i + 2] = ((298 * c + 516 * u + 128) >> 8).clamp(0, 255) as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn temp(nombre: &str, bytes: &[u8]) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!(
            "motor-{}-{}-{nombre}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&p, bytes).unwrap();
        p
    }

    fn wav_estereo() -> Vec<u8> {
        let pcm = native::Pcm {
            channels: 2,
            data: vec![16384, -16384, 32767, -32768, 0, 0],
        };
        let mut bytes = Cursor::new(Vec::new());
        native::write_wav(&mut bytes, &pcm, 3).unwrap();
        bytes.into_inner()
    }

    fn y4m() -> Vec<u8> {
        let mut b = b"YUV4MPEG2 W2 H2 F30:1 Ip A1:1 C420jpeg\nFRAME\n".to_vec();
        b.extend([16, 20, 30, 40, 128, 128]);
        b.extend(b"FRAME\n");
        b.extend([40, 30, 20, 16, 128, 128]);
        b
    }

    #[test]
    fn solicitud_vocabulario_y_alias() {
        assert_eq!(Solicitud::parse("auto").unwrap(), Solicitud::Auto);
        assert_eq!(
            Solicitud::parse("nativo").unwrap(),
            Solicitud::Solo(Motor::Nativo)
        );
        assert_eq!(
            Solicitud::parse("native").unwrap(),
            Solicitud::Solo(Motor::Nativo)
        );
        assert_eq!(
            Solicitud::parse("external").unwrap(),
            Solicitud::Solo(Motor::Ffmpeg)
        );
        assert_eq!(
            Solicitud::parse("craft").unwrap(),
            Solicitud::Solo(Motor::Craft)
        );
        assert!(Solicitud::parse("gpu").is_err());
    }

    #[test]
    fn auto_prefiere_nativo_en_perfil_y_ffmpeg_fuera() {
        // Sin extensión .wav: manda el contenido, no el nombre.
        let wav = temp("musica.bin", &wav_estereo());
        let d = decidir(Operacion::AudioMono48, &wav, Solicitud::Auto).unwrap();
        assert_eq!(d.motor, Motor::Nativo);
        let video = temp("clip.y4m", &y4m());
        assert_eq!(
            decidir(Operacion::Gris5, &video, Solicitud::Auto)
                .unwrap()
                .motor,
            Motor::Nativo
        );
        let mp4 = temp(
            "clip.mp4",
            b"\0\0\0\x18ftypisom\0\0\0\0isommp42\0\0\0\x08free",
        );
        let d = decidir(Operacion::AudioMono48, &mp4, Solicitud::Auto).unwrap();
        assert_eq!(d.motor, Motor::Ffmpeg);
        assert!(
            d.excepcion && d.motivo.contains("excepción declarada"),
            "{}",
            d.motivo
        );
        for p in [wav, video, mp4] {
            std::fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn nativo_pedido_se_abstiene_sin_fallback() {
        let mp4 = temp(
            "clip.mp4",
            b"\0\0\0\x18ftypisom\0\0\0\0isommp42\0\0\0\x08free",
        );
        let err =
            decidir(Operacion::AudioMono48, &mp4, Solicitud::Solo(Motor::Nativo)).unwrap_err();
        assert!(
            err.motivo.contains("fuera de la tabla medida"),
            "{}",
            err.motivo
        );
        // Y4M no tiene audio y WAV no tiene imagen: abstención, no invento.
        let video = temp("clip.y4m", &y4m());
        assert!(
            decidir(
                Operacion::AudioMono48,
                &video,
                Solicitud::Solo(Motor::Nativo)
            )
            .is_err()
        );
        let wav = temp("musica.wav", &wav_estereo());
        assert!(decidir(Operacion::Gris5, &wav, Solicitud::Solo(Motor::Nativo)).is_err());
        for p in [mp4, video, wav] {
            std::fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn probe_nativo_completo_y_solo_cabecera_declarado() {
        let video = temp("clip.y4m", &y4m());
        let p = probe_nativo(&video).unwrap();
        assert_eq!(p.formato, "y4m");
        assert_eq!(p.cuadros, Some(2));
        assert_eq!(p.duracion_muestras, 3200);
        assert!(!p.solo_cabecera);
        let wav = temp("musica.wav", &wav_estereo());
        let p = probe_nativo(&wav).unwrap();
        assert_eq!(p.formato, "wav-pcm16");
        assert_eq!(p.canales, Some(2));
        assert_eq!(p.duracion_muestras, 3);
        // ISO-BMFF mínimo con mvhd: probe parcial declarado.
        fn atom(k: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
            b.extend(k);
            b.extend(body);
            b
        }
        let mut mvhd = [0u8; 20];
        mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
        mvhd[16..20].copy_from_slice(&2500u32.to_be_bytes());
        let mut moov_body = atom(b"mvhd", &mvhd);
        moov_body.extend(atom(b"trak", &[]));
        let mut bytes = atom(b"ftyp", b"isom\0\0\0\0isommp42");
        bytes.extend(atom(b"moov", &moov_body));
        let mp4 = temp("clip.mp4", &bytes);
        let p = probe_nativo(&mp4).unwrap();
        assert_eq!(p.formato, "iso-bmff-cabecera");
        assert!(p.solo_cabecera);
        assert_eq!(p.duracion_muestras, 120_000); // 2.5 s a 48 kHz
        assert!(!p.tiene_audio && !p.tiene_video);
        for p in [video, wav, mp4] {
            std::fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn audio_nativo_exacto_pcm16_y_pcm24() {
        let wav = temp("musica.wav", &wav_estereo());
        let mono = audio_mono48(&wav, Solicitud::Solo(Motor::Nativo)).unwrap();
        assert_eq!(mono, vec![0.0, (32767.0 / 32768.0 - 1.0) / 2.0, 0.0]);
        let mut bytes = Cursor::new(Vec::new());
        pcm24::write_stereo(&mut bytes, &[0.5, -0.5, 1.0, 0.0]).unwrap();
        let wav24 = temp("musica24.wav", &bytes.into_inner());
        let mono = audio_mono48(&wav24, Solicitud::Solo(Motor::Nativo)).unwrap();
        assert_eq!(mono.len(), 2);
        assert!(mono[0].abs() < 1e-6, "{mono:?}");
        assert!((mono[1] - 0.5).abs() < 1e-6, "{mono:?}");
        // Pedir Craft sin binario configurado se abstiene, no usa FFmpeg.
        // (Si el entorno define DOUNO_CRAFT_MEDIA, esta parte no aplica.)
        if std::env::var_os("DOUNO_CRAFT_MEDIA").is_none() {
            assert!(audio_mono48(&wav, Solicitud::Solo(Motor::Craft)).is_err());
        }
        for p in [wav, wav24] {
            std::fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn auto_nuestro_por_defecto_y_excepcion_solo_en_frontera() {
        let wav = temp("musica.wav", &wav_estereo());
        for op in [
            Operacion::Probe,
            Operacion::AudioMono48,
            Operacion::AudioEstereo48,
        ] {
            let d = decidir(op, &wav, Solicitud::Auto).unwrap();
            assert_eq!(d.motor, Motor::Nativo, "{op:?}");
            assert!(!d.excepcion, "{op:?}: {}", d.motivo);
        }
        let video = temp("clip.y4m", &y4m());
        for op in [
            Operacion::Probe,
            Operacion::Gris5,
            Operacion::ProxyPreview,
            Operacion::VideoRgb,
        ] {
            let d = decidir(op, &video, Solicitud::Auto).unwrap();
            assert_eq!(d.motor, Motor::Nativo, "{op:?}");
            assert!(!d.excepcion, "{op:?}");
        }
        // MP4/H.264: auto declara excepción; pedir ffmpeg no es excepción.
        let mp4 = temp(
            "camara.mp4",
            b"\0\0\0\x18ftypisom\0\0\0\0isommp42\0\0\0\x08free",
        );
        let d = decidir(Operacion::AudioMono48, &mp4, Solicitud::Auto).unwrap();
        assert_eq!(d.motor, Motor::Ffmpeg);
        assert!(d.excepcion);
        let d = decidir(Operacion::AudioMono48, &mp4, Solicitud::Solo(Motor::Ffmpeg)).unwrap();
        assert!(!d.excepcion);
        for p in [wav, video, mp4] {
            std::fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn probe_universal_reconoce_y_decodificar_abstiene_con_motivo_exacto() {
        // JPEG solo cabecera (sin barrido): el probe reconoce con
        // geometría; gris se abstiene nombrando lo que falta,
        // nunca «no reconocido». La foto JPEG completa decodifica
        // en casa (tests/jpeg_nativo.rs).
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xC0, 0, 17, 8, 0x01, 0xE0, 0x02, 0x80, 3];
        jpeg.extend([1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
        let foto = temp("foto.jpg", &jpeg);
        let d = decidir(Operacion::Probe, &foto, Solicitud::Solo(Motor::Nativo)).unwrap();
        assert!(
            d.motivo.contains("JPEG") && d.motivo.contains("640×480"),
            "{}",
            d.motivo
        );
        let probe = probe_nativo(&foto).unwrap();
        assert_eq!(probe.formato, "jpeg");
        assert!(probe.reconocimiento.is_some());
        let err = decidir(Operacion::Gris5, &foto, Solicitud::Solo(Motor::Nativo)).unwrap_err();
        assert!(
            err.motivo.contains("JPEG") && err.motivo.contains("sin barrido"),
            "{}",
            err.motivo
        );
        assert!(!err.motivo.contains("no reconocido"), "{}", err.motivo);
        // Sin sonido: motivo exacto, no invento.
        let err = decidir(
            Operacion::AudioMono48,
            &foto,
            Solicitud::Solo(Motor::Nativo),
        )
        .unwrap_err();
        assert!(err.motivo.contains("no lleva sonido"), "{}", err.motivo);
        // Auto decodificando: excepción declarada con el motivo exacto dentro.
        let d = decidir(Operacion::Gris5, &foto, Solicitud::Auto).unwrap();
        assert_eq!(d.motor, Motor::Ffmpeg);
        assert!(d.excepcion && d.motivo.contains("JPEG"), "{}", d.motivo);
        // Auto en probe: motor nuestro, sin excepción.
        let d = decidir(Operacion::Probe, &foto, Solicitud::Auto).unwrap();
        assert_eq!(d.motor, Motor::Nativo);
        assert!(!d.excepcion);

        // FLAC: duración exacta de cabecera en el probe.
        let mut flac = b"fLaC".to_vec();
        flac.extend([0x80, 0, 0, 34]);
        let mut streaminfo = [0u8; 34];
        let packed: u64 = (48_000u64 << 44) | (1 << 41) | (15 << 36) | 144_000;
        streaminfo[10..18].copy_from_slice(&packed.to_be_bytes());
        flac.extend(streaminfo);
        let musica = temp("musica.flac", &flac);
        let probe = probe_nativo(&musica).unwrap();
        assert_eq!(probe.formato, "flac");
        assert_eq!(probe.duracion_muestras, 144_000);
        assert!(probe.tiene_audio && !probe.tiene_video);
        let err = decidir(
            Operacion::AudioMono48,
            &musica,
            Solicitud::Solo(Motor::Nativo),
        )
        .unwrap_err();
        assert!(
            err.motivo.contains("FLAC") && !err.motivo.contains("no reconocido"),
            "{}",
            err.motivo
        );
        let err = decidir(Operacion::Gris5, &musica, Solicitud::Solo(Motor::Nativo)).unwrap_err();
        assert!(err.motivo.contains("no lleva imagen"), "{}", err.motivo);

        // Lo que no es material se nombra: PDF, no «no reconocido».
        let pdf = temp("doc.pdf", b"%PDF-1.7\n");
        let err = decidir(Operacion::Probe, &pdf, Solicitud::Solo(Motor::Nativo)).unwrap_err();
        assert!(err.motivo.contains("PDF"), "{}", err.motivo);
        assert!(probe_nativo(&pdf).is_err());
        for p in [foto, musica, pdf] {
            std::fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn estereo_y_rgb_nativos_exactos() {
        let wav = temp("musica.wav", &wav_estereo());
        let (m, d) = audio_estereo48(&wav, Solicitud::Auto).unwrap();
        assert_eq!(d.motor, Motor::Nativo);
        assert_eq!(m.len(), 3);
        assert_eq!(m[0], [0.5, -0.5]);
        let video = temp("clip.y4m", &y4m());
        let (rgb, d) = video_rgb(&video, Solicitud::Auto, 2, 2, 5).unwrap();
        assert_eq!(d.motor, Motor::Nativo);
        assert_eq!(rgb.len(), 2 * 2 * 3); // 2 cuadros a 30fps = 1 muestra a 5fps
        for p in [wav, video] {
            std::fs::remove_file(p).unwrap();
        }
    }
}
