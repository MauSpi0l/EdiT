//! Reconocimiento universal de material por contenido.
//!
//! Orden de producto: ningún vídeo/audio/imagen válido queda
//! «no reconocido». Todo `Kind` de media que `filmcraft_sniff`
//! identifica por firma (34: 14 imagen, 10 audio, 10 vídeo), más
//! Y4M y MXF —que no tienen firma en el sniff— y unas pocas firmas
//! propias (ASF/WMV-WMA, RealMedia, CAF, AU, RF64, H.264/HEVC
//! Annex B), se reconoce aquí con metadatos en lenguaje de editor:
//! contenedor, pistas con códec nombrado, geometría, canales y
//! frecuencia cuando la cabecera los declara, duración cuando la
//! cabecera la declara (o estimación declarada como tal), color
//! cuando está declarado, y por pista si el motor propio ya la
//! decodifica o el motivo exacto y la ruta de cierre.
//!
//! Solo se lee cabecera acotada (256 KiB de cabeza, más rangos
//! puntuales con seek para IFD TIFF o el primer cuadro MP3 tras un
//! ID3 grande): reconocer un archivo de 300 MB cuesta lo mismo que
//! uno de 3 KB. Reconocer no es decodificar: el estado por pista
//! lo dice sin humo y ninguna ruta sustituye en silencio.
//!
//! Para el material de cámara que `camara::inspeccionar` ya
//! demuxa (MP4/MOV/MKV/MXF y derivados) se delega en él; su
//! tabla medida decide qué pistas son decodificables nativas.
//!
//! RAW foto (CR2/CR3/NEF/ARW/RAF/RW2/DNG) y RAW de cine
//! (BRAW/R3D/Cinema RAW Light) se reconocen antes que el sniff
//! genérico —un CR2 es TIFF y un CRM es ISO-BMFF— delegando en
//! la frontera aislada `douno-raw-frontera`: la foto se decodifica
//! en el editor con demosaic propio y el RAW de cine se abstiene
//! nombrando el SDK propietario que la persona debe instalar.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::filmcraft_sniff::{self, Family, Kind};
use crate::{camara, native, native_inspector, pcm24};

/// Cabeza máxima que se lee para reconocer: memoria acotada.
pub const CABECERA_MAX: usize = 256 * 1024;
/// Tope de duración del análisis nativo de cámara (el de `camara`).
const MAX_SEGUNDOS_CAMARA: u64 = camara::MAX_SEGUNDOS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Familia {
    Imagen,
    Audio,
    Video,
}

impl Familia {
    pub fn nombre(self) -> &'static str {
        match self {
            Familia::Imagen => "imagen",
            Familia::Audio => "audio",
            Familia::Video => "vídeo",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoPista {
    Video,
    Audio,
    Imagen,
    /// Pista que no es imagen ni sonido (subtítulos, datos, MIDI…).
    Otra,
}

impl TipoPista {
    pub fn nombre(self) -> &'static str {
        match self {
            TipoPista::Video => "imagen en movimiento",
            TipoPista::Audio => "sonido",
            TipoPista::Imagen => "imagen",
            TipoPista::Otra => "pista auxiliar",
        }
    }
}

/// Estado de una pista frente al motor propio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EstadoPista {
    /// El motor propio la decodifica hoy (tabla medida).
    DecodificableNativo,
    /// Reconocida por cabecera, aún no decodificable: motivo exacto
    /// por códec/contenedor y ruta que lo cierra. Nunca un genérico.
    Reconocido { motivo: String, ruta: String },
}

impl EstadoPista {
    pub fn reconocido(motivo: impl Into<String>, ruta: impl Into<String>) -> Self {
        EstadoPista::Reconocido {
            motivo: motivo.into(),
            ruta: ruta.into(),
        }
    }
    pub fn es_decodificable(&self) -> bool {
        matches!(self, EstadoPista::DecodificableNativo)
    }
}

/// Ruta de cierre estándar para un códec que aún no decodificamos.
fn ruta_codec(codec: &str) -> String {
    format!(
        "decodificador {codec} propio en el motor; mientras tanto trabaja solo la excepción declarada de compatibilidad, nunca una sustitución silenciosa"
    )
}

fn estado_codec(codec: &str) -> EstadoPista {
    EstadoPista::reconocido(
        format!("{codec} reconocido por cabecera; el motor propio aún no lo decodifica"),
        ruta_codec(codec),
    )
}

#[derive(Debug, Clone, PartialEq)]
pub struct PistaReconocida {
    pub tipo: TipoPista,
    /// Códec en lenguaje de editor («H.264», «MP3», «JPEG progresivo»).
    pub codec: String,
    pub ancho: Option<u32>,
    pub alto: Option<u32>,
    pub canales: Option<u16>,
    pub frecuencia_hz: Option<u32>,
    pub bits: Option<u16>,
    pub bitrate_kbps: Option<u32>,
    pub estado: EstadoPista,
    /// Detalle honesto de cabecera (perfil, cuadros, estimación…).
    pub detalle: Option<String>,
}

impl PistaReconocida {
    fn nueva(tipo: TipoPista, codec: impl Into<String>, estado: EstadoPista) -> Self {
        Self {
            tipo,
            codec: codec.into(),
            ancho: None,
            alto: None,
            canales: None,
            frecuencia_hz: None,
            bits: None,
            bitrate_kbps: None,
            estado,
            detalle: None,
        }
    }
    fn imagen(codec: impl Into<String>, ancho: Option<u32>, alto: Option<u32>) -> Self {
        let codec = codec.into();
        let mut p = Self::nueva(TipoPista::Imagen, codec.clone(), estado_codec(&codec));
        p.ancho = ancho.filter(|v| *v > 0);
        p.alto = alto.filter(|v| *v > 0);
        p
    }
    fn resumen(&self) -> String {
        let mut s = format!("{} {}", self.tipo.nombre(), self.codec);
        if let (Some(w), Some(h)) = (self.ancho, self.alto) {
            s.push_str(&format!(" {w}×{h}"));
        }
        if let Some(c) = self.canales {
            s.push_str(&format!(
                ", {}",
                match c {
                    1 => "mono".to_string(),
                    2 => "estéreo".to_string(),
                    n => format!("{n} canales"),
                }
            ));
        }
        if let Some(r) = self.frecuencia_hz {
            if r % 1000 == 0 {
                s.push_str(&format!(", {} kHz", r / 1000));
            } else {
                s.push_str(&format!(", {r} Hz"));
            }
        }
        if let Some(b) = self.bits {
            s.push_str(&format!(", {b} bits"));
        }
        if let Some(k) = self.bitrate_kbps {
            s.push_str(&format!(", {k} kb/s"));
        }
        s
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct InfoReconocida {
    /// Contenedor/formato en lenguaje de editor («vídeo AVI»,
    /// «audio FLAC», «imagen JPEG»).
    pub contenedor: String,
    /// Nombre corto estable para superficies técnicas (`avi`, `flac`).
    pub formato_corto: &'static str,
    pub familia: Familia,
    /// Firma que lo identificó, si vino del sniff.
    pub kind: Option<Kind>,
    pub pistas: Vec<PistaReconocida>,
    /// Duración declarada en cabecera (o estimada, y entonces
    /// `duracion_estimada` lo declara). `None`: la cabecera no la
    /// declara; no se inventa.
    pub duracion_segundos: Option<f64>,
    pub duracion_estimada: bool,
    /// Color declarado en cabecera, en lenguaje de editor.
    pub color: Option<String>,
    pub notas: Vec<String>,
    /// `false` cuando la cabecera acotada no enumeró las pistas
    /// (contenedor identificado, códecs sin leer): la ausencia de
    /// una pista no se afirma entonces.
    pub pistas_completas: bool,
}

impl InfoReconocida {
    fn nueva(
        contenedor: impl Into<String>,
        formato_corto: &'static str,
        familia: Familia,
        kind: Option<Kind>,
    ) -> Self {
        Self {
            contenedor: contenedor.into(),
            formato_corto,
            familia,
            kind,
            pistas: Vec::new(),
            duracion_segundos: None,
            duracion_estimada: false,
            color: None,
            notas: Vec::new(),
            pistas_completas: true,
        }
    }
    pub fn tiene_video(&self) -> bool {
        self.pistas.iter().any(|p| p.tipo == TipoPista::Video)
    }
    pub fn tiene_imagen(&self) -> bool {
        self.pistas
            .iter()
            .any(|p| matches!(p.tipo, TipoPista::Video | TipoPista::Imagen))
    }
    pub fn tiene_audio(&self) -> bool {
        self.pistas.iter().any(|p| p.tipo == TipoPista::Audio)
    }
    pub fn duracion_muestras48(&self) -> Option<u64> {
        self.duracion_segundos
            .filter(|s| s.is_finite() && *s >= 0.0)
            .map(|s| (s * 48_000.0).round() as u64)
    }
    /// ¿Todas las pistas de imagen/sonido se decodifican en casa?
    pub fn todo_decodificable(&self) -> bool {
        let media: Vec<_> = self
            .pistas
            .iter()
            .filter(|p| p.tipo != TipoPista::Otra)
            .collect();
        !media.is_empty() && media.iter().all(|p| p.estado.es_decodificable())
    }
    /// Descripción completa para la superficie, en lenguaje de editor.
    pub fn descripcion_editor(&self) -> String {
        let mut s = self.contenedor.clone();
        if !self.pistas.is_empty() {
            let resumen: Vec<String> = self.pistas.iter().map(|p| p.resumen()).collect();
            s.push_str(&format!(": {}", resumen.join(" + ")));
        }
        if let Some(d) = self.duracion_segundos {
            s.push_str(&format!(
                ", duración {}{}",
                if self.duracion_estimada {
                    "estimada "
                } else {
                    ""
                },
                duracion_texto(d)
            ));
        }
        if let Some(c) = &self.color {
            s.push_str(&format!(", color {c}"));
        }
        for nota in &self.notas {
            s.push_str(&format!("; {nota}"));
        }
        if self.todo_decodificable() {
            s.push_str("; se decodifica en el motor propio");
        } else {
            for p in &self.pistas {
                if let EstadoPista::Reconocido { motivo, ruta } = &p.estado {
                    s.push_str(&format!("; {motivo}; ruta de cierre: {ruta}"));
                }
            }
        }
        s
    }
    /// Motivo exacto cuando una operación de decodificación pide
    /// imagen (`true`) o sonido (`false`) y el motor propio no
    /// puede: nombra códec/contenedor y ruta, nunca «no reconocido».
    pub fn motivo_no_decodificable(&self, necesita_imagen: bool) -> String {
        let buscado = if necesita_imagen {
            [TipoPista::Video, TipoPista::Imagen]
        } else {
            [TipoPista::Audio, TipoPista::Audio]
        };
        if let Some(p) = self.pistas.iter().find(|p| buscado.contains(&p.tipo)) {
            return match &p.estado {
                EstadoPista::DecodificableNativo => format!(
                    "{} {} sí se decodifica en el motor propio; la operación pedida no aplica a este material",
                    self.contenedor, p.codec
                ),
                EstadoPista::Reconocido { motivo, ruta } => {
                    format!("{motivo}; ruta de cierre: {ruta}")
                }
            };
        }
        if !self.pistas_completas
            && let Some(p) = self.pistas.iter().find(|p| !p.estado.es_decodificable())
            && let EstadoPista::Reconocido { motivo, ruta } = &p.estado
        {
            return format!("{motivo}; ruta de cierre: {ruta}");
        }
        if necesita_imagen {
            format!(
                "{} no lleva imagen: es {}; no se inventan fotogramas",
                self.contenedor,
                self.pistas
                    .first()
                    .map(|p| p.resumen())
                    .unwrap_or_else(|| "material sin pista de imagen declarada".into())
            )
        } else {
            format!(
                "{} no lleva sonido: es {}; no se inventa una pista",
                self.contenedor,
                self.pistas
                    .first()
                    .map(|p| p.resumen())
                    .unwrap_or_else(|| "material sin pista de sonido declarada".into())
            )
        }
    }
}

fn duracion_texto(segundos: f64) -> String {
    if segundos < 60.0 {
        format!("{:.1} s", segundos).replace('.', ",")
    } else {
        let total = segundos.round() as u64;
        format!("{}:{:02} min", total / 60, total % 60)
    }
}

/// Cabeza acotada + tamaño total, sin cargar el archivo entero.
struct Cabecera {
    datos: Vec<u8>,
    total: u64,
    path: std::path::PathBuf,
}

impl Cabecera {
    fn abrir(path: &Path) -> Result<Self, String> {
        let mut f = File::open(path).map_err(|e| format!("no se pudo abrir el material: {e}"))?;
        let total = f.metadata().map(|m| m.len()).unwrap_or(0);
        let mut datos = Vec::with_capacity(CABECERA_MAX.min(total as usize));
        f.by_ref()
            .take(CABECERA_MAX as u64)
            .read_to_end(&mut datos)
            .map_err(|e| format!("no se pudo leer la cabecera del material: {e}"))?;
        Ok(Self {
            datos,
            total,
            path: path.to_path_buf(),
        })
    }
    /// Rango puntual con seek (IFD TIFF, cuadro tras ID3 grande…).
    fn rango(&self, offset: u64, max: usize) -> Vec<u8> {
        let Ok(mut f) = File::open(&self.path) else {
            return Vec::new();
        };
        if f.seek(SeekFrom::Start(offset)).is_err() {
            return Vec::new();
        }
        let mut buf = Vec::with_capacity(max);
        let _ = f.take(max as u64).read_to_end(&mut buf);
        buf
    }
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}
fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
fn le16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}
fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
fn le64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// Reconoce el material por contenido. `Err` solo cuando no es
/// material de edición: nombra lo que sí es (un PDF, un ZIP…) o
/// declara acotado que ninguna firma conocida aparece en la
/// cabecera leída. Todo material válido devuelve `Ok`.
pub fn reconocer(path: &Path) -> Result<InfoReconocida, String> {
    let cab = Cabecera::abrir(path)?;
    let b = &cab.datos;
    // RAW antes que el sniff genérico: CR2/NEF/ARW/RW2/DNG son
    // TIFF, CR3/CRM son ISO-BMFF y BRAW es QuickTime sin ftyp.
    // La cola acotada solo se lee si la cabeza sugiere índice al
    // final (crx o wide+mdat), vía reconocer_path.
    let raw = if (b.get(4..8) == Some(b"ftyp".as_slice())
        && b.get(8..12) == Some(b"crx ".as_slice()))
        || (b.get(4..8) == Some(b"wide".as_slice()) && b.get(12..16) == Some(b"mdat".as_slice()))
    {
        douno_raw_frontera::reconocer_path(path)
    } else {
        douno_raw_frontera::reconocer_bytes(b, &[])
    };
    if let Some(raw) = raw {
        return Ok(reconocer_raw(raw));
    }
    if b.starts_with(b"YUV4MPEG2") {
        return Ok(reconocer_y4m(path, b));
    }
    if es_mxf(b) {
        return Ok(match desde_camara(path) {
            Some(info) => info,
            None => {
                let mut info = InfoReconocida::nueva(
                    "vídeo MXF de cámara profesional",
                    "mxf",
                    Familia::Video,
                    None,
                );
                info.pistas_completas = false;
                info.pistas.push(PistaReconocida::nueva(
                    TipoPista::Video,
                    "MXF (códec en la partición de cabecera)",
                    EstadoPista::reconocido(
                        "MXF reconocido por su clave de partición; el demux propio no leyó pistas en este archivo (partición o esencia fuera de la tabla medida)",
                        "ampliar el demux MXF propio a esta partición/esencia; mientras tanto, excepción declarada de compatibilidad",
                    ),
                ));
                info
            }
        });
    }
    match filmcraft_sniff::identify(b) {
        Some(kind) => reconocer_kind(path, &cab, kind),
        None => reconocer_firmas_propias(&cab).ok_or_else(|| {
            format!(
                "sin firma de material conocida en los primeros {} bytes leídos (de {}): no es Y4M, WAV, PNG, cámara MP4/MOV/MKV/MXF ni ninguno de los 34 formatos de media por firma; si es material válido en un formato sin firma (crudo sin cabecera), hay que declararlo a mano, no se adivina",
                b.len(),
                cab.total
            )
        }),
    }
}

/// RAW foto/cine desde la frontera aislada, en el vocabulario del
/// reconocimiento universal. La foto entra como decodificable en
/// el editor (demosaic propio); el RAW de cine se abstiene
/// nombrando el SDK propietario instalado por la persona.
fn reconocer_raw(raw: douno_raw_frontera::ReconocimientoRaw) -> InfoReconocida {
    let foto = raw.formato.es_foto();
    let mut info = InfoReconocida::nueva(
        raw.formato.nombre_editor(),
        raw.formato.id(),
        if foto {
            Familia::Imagen
        } else {
            Familia::Video
        },
        None,
    );
    let codec = match raw.formato {
        douno_raw_frontera::FormatoRaw::Braw => "Blackmagic RAW",
        douno_raw_frontera::FormatoRaw::R3d => "REDCODE RAW",
        douno_raw_frontera::FormatoRaw::Crm => "Canon Cinema RAW Light (CRX)",
        f => f.nombre_editor(),
    };
    let estado = if foto && douno_raw_frontera::FRONTERA_FOTO_COMPILADA {
        EstadoPista::DecodificableNativo
    } else if foto {
        EstadoPista::reconocido(
            format!(
                "{} reconocido por contenido; esta compilación no trae la frontera de decodificación RAW foto",
                raw.formato.nombre_editor()
            ),
            "compilar con la frontera RAW foto (rawler LGPL-2.1 aislado, aviso en third_party/rawler/)",
        )
    } else {
        let sdk = raw.formato.sdk().expect("RAW de cine con SDK");
        EstadoPista::reconocido(
            format!(
                "{} reconocido por contenido; decodificarlo exige tu {} instalado por ti ({}), que EdiT no copia ni redistribuye",
                raw.formato.nombre_editor(),
                sdk.nombre_editor(),
                sdk.variable_entorno()
            ),
            format!(
                "instalar el {} desde el fabricante y declarar su carpeta en {}; el puente se certifica por plataforma con el SDK real",
                sdk.nombre_editor(),
                sdk.variable_entorno()
            ),
        )
    };
    let mut pista = PistaReconocida::nueva(
        if foto {
            TipoPista::Imagen
        } else {
            TipoPista::Video
        },
        codec,
        estado,
    );
    pista.ancho = raw.ancho;
    pista.alto = raw.alto;
    pista.detalle = raw.detalle.clone();
    info.pistas.push(pista);
    // En RAW de cine no se enumeran audio/código de tiempo sin el
    // SDK: la ausencia de esas pistas no se afirma.
    info.pistas_completas = foto;
    if let (Some(marca), Some(modelo)) = (&raw.marca, &raw.modelo) {
        info.notas.push(format!("cámara {marca} {modelo}"));
    }
    info.notas.push(format!("evidencia: {}", raw.evidencia));
    if foto {
        info.notas.push(
            "demosaic propio (Bayer/X-Trans) sobre el plano del sensor; RGB16 lineal de cámara"
                .into(),
        );
    }
    info
}

fn reconocer_kind(path: &Path, cab: &Cabecera, kind: Kind) -> Result<InfoReconocida, String> {
    let b = &cab.datos;
    let info = match kind {
        // Contenedores que camara ya demuxa: delegación primero.
        Kind::Mp4 | Kind::QuickTime | Kind::ThreeGp | Kind::M4a | Kind::WebM | Kind::Matroska => {
            match desde_camara(path) {
                Some(info) => info,
                None => reconocer_iso_o_ebml(cab, kind),
            }
        }
        Kind::Png => reconocer_png(b),
        Kind::Jpeg => reconocer_jpeg(b),
        Kind::Gif => reconocer_gif(b),
        Kind::WebP => reconocer_webp(b),
        Kind::Bmp => reconocer_bmp(b),
        Kind::Tiff => reconocer_tiff(cab),
        Kind::Ico => reconocer_ico(b),
        Kind::Heif | Kind::Avif | Kind::Jxl => reconocer_imagen_iso(b, kind),
        Kind::Psd => reconocer_psd(b),
        Kind::Qoi => reconocer_qoi(b),
        Kind::OpenExr => reconocer_exr(b),
        Kind::Ora => {
            let mut info = InfoReconocida::nueva(
                "imagen por capas OpenRaster (Krita)",
                "ora",
                Familia::Imagen,
                Some(kind),
            );
            let mut p = PistaReconocida::imagen("capas OpenRaster", None, None);
            p.detalle = Some(
                "las dimensiones viven en el stack.xml dentro del ZIP; no se abren capas solo para reconocer"
                    .into(),
            );
            info.pistas.push(p);
            info
        }
        Kind::Mp3 => reconocer_mp3(cab),
        Kind::Aac => reconocer_aac_adts(cab),
        Kind::Flac => reconocer_flac(b),
        Kind::Wav => reconocer_wav(path, cab),
        Kind::Aiff => reconocer_aiff(b),
        Kind::Ogg | Kind::Opus | Kind::OggVideo => reconocer_ogg(b, kind),
        Kind::Midi => reconocer_midi(b),
        Kind::Amr => reconocer_amr(cab),
        Kind::Avi => reconocer_avi(b),
        Kind::Flv => reconocer_flv(b),
        Kind::MpegPs => reconocer_mpeg_ps(b),
        Kind::MpegTs => reconocer_mpeg_ts(b),
        otro => {
            return Err(match otro.family() {
                Family::Image | Family::Audio | Family::Video => format!(
                    "formato de media {otro:?} identificado por firma pero sin lector de cabecera todavía; ruta de cierre: añadir su cabecera a reconocimiento"
                ),
                familia => format!(
                    "esto no es material de edición: es {} ({}), identificado por firma; no se trata como vídeo, audio ni imagen",
                    nombre_no_media(otro),
                    familia_nombre(familia)
                ),
            });
        }
    };
    Ok(info)
}

fn familia_nombre(f: Family) -> &'static str {
    match f {
        Family::Image => "imagen",
        Family::Audio => "audio",
        Family::Video => "vídeo",
        Family::Model => "modelo 3D",
        Family::Archive => "archivo comprimido con varios ficheros",
        Family::Compressed => "flujo comprimido",
        Family::Executable => "programa ejecutable",
        Family::Database => "base de datos",
        Family::Document => "documento",
    }
}

fn nombre_no_media(kind: Kind) -> &'static str {
    match kind {
        Kind::Pdf => "un documento PDF",
        Kind::Zip => "un archivo ZIP",
        Kind::Tar => "un archivo TAR",
        Kind::Gzip => "un flujo gzip",
        Kind::Bzip2 => "un flujo bzip2",
        Kind::Xz => "un flujo xz",
        Kind::Zstd => "un flujo zstd",
        Kind::SevenZip => "un archivo 7z",
        Kind::Rar => "un archivo RAR",
        Kind::Cpio => "un archivo cpio",
        Kind::Glb => "un modelo 3D glTF binario",
        Kind::Fbx => "un modelo 3D FBX",
        Kind::Ply => "un modelo 3D PLY",
        Kind::Elf => "un ejecutable ELF",
        Kind::Pe => "un ejecutable de Windows (PE)",
        Kind::DosExecutable => "un ejecutable DOS/Windows (MZ)",
        Kind::MachO | Kind::MachOFat => "un ejecutable de macOS (Mach-O)",
        Kind::JavaClass => "una clase Java compilada",
        Kind::Wasm => "un módulo WebAssembly",
        Kind::Dex => "bytecode Android (DEX)",
        Kind::Sqlite => "una base de datos SQLite",
        Kind::BinaryPlist => "una lista de propiedades binaria de Apple",
        Kind::Studio => "un documento Silhouette Studio",
        _ => "contenido que no es material",
    }
}

/// Clave de partición MXF (SMPTE 377): run-in opcional acotado.
fn es_mxf(b: &[u8]) -> bool {
    const CLAVE: [u8; 11] = [
        0x06, 0x0E, 0x2B, 0x34, 0x02, 0x05, 0x01, 0x01, 0x0D, 0x01, 0x02,
    ];
    b.windows(CLAVE.len()).take(64 * 1024).any(|w| w == CLAVE)
}

/// Delegación en el demux de cámara ya medido. `None` si no abre:
/// el llamador sigue con la cabecera propia, nunca con un genérico.
fn desde_camara(path: &Path) -> Option<InfoReconocida> {
    let info = camara::inspeccionar(path).ok()?;
    if info.codec_video.is_none() && !info.tiene_audio {
        return None;
    }
    let (contenedor, corto) = match info.contenedor {
        "mov" => ("vídeo QuickTime (MOV) de cámara", "mov"),
        "mkv" => ("vídeo Matroska (MKV)", "mkv"),
        "mxf" => ("vídeo MXF de cámara profesional", "mxf"),
        _ => ("vídeo MP4 de cámara", "mp4"),
    };
    let familia = if info.codec_video.is_some() {
        Familia::Video
    } else {
        Familia::Audio
    };
    let mut out = InfoReconocida::nueva(contenedor, corto, familia, None);
    out.duracion_segundos = Some(info.duracion_muestras as f64 / 48_000.0);
    out.color = Some(info.color.clone());
    let larga = info.duracion_muestras > MAX_SEGUNDOS_CAMARA * 48_000;
    let estado = |codec: &str, en_tabla: bool| -> EstadoPista {
        if en_tabla && !larga {
            EstadoPista::DecodificableNativo
        } else if larga {
            EstadoPista::reconocido(
                format!(
                    "{codec} reconocido; el material supera los {MAX_SEGUNDOS_CAMARA} s del presupuesto de análisis nativo declarado"
                ),
                "análisis por tramos en el motor propio; mientras tanto, excepción declarada de compatibilidad",
            )
        } else {
            EstadoPista::reconocido(
                format!(
                    "{codec} reconocido en contenedor {}; fuera de la tabla medida del motor propio (H.264/HEVC/ProRes/MPEG-2 + AAC)",
                    corto.to_uppercase()
                ),
                ruta_codec(codec),
            )
        }
    };
    if let Some(codec_debug) = &info.codec_video {
        let codec = nombre_codec_camara(codec_debug);
        let en_tabla = matches!(
            codec_debug.as_str(),
            "H264"
                | "Hevc"
                | "ProRes"
                | "Mpeg2Video"
                | "Vp8"
                | "Vp9"
                | "Av1"
                | "Dnxhd"
                | "Mjpeg"
                | "Ffv1"
        );
        let mut p =
            PistaReconocida::nueva(TipoPista::Video, codec.clone(), estado(&codec, en_tabla));
        p.ancho = info.ancho.map(|v| v as u32);
        p.alto = info.alto.map(|v| v as u32);
        p.detalle = Some(format!(
            "{} cuadros{}{}{}",
            info.cuadros,
            if info.vfr {
                ", ritmo variable (VFR, índice PTS racional journalable)"
            } else {
                ""
            },
            if info.tiene_alfa {
                ", canal alfa preservado (ruta RGBA/alfa)"
            } else {
                ""
            },
            match &info.detalle_video {
                Some(d) => format!(", {d}"),
                None => String::new(),
            }
        ));
        out.pistas.push(p);
    }
    if info.tiene_audio {
        let codec_debug = info.codec_audio.clone().unwrap_or_default();
        let codec = nombre_codec_camara(&codec_debug);
        // HE-AAC (SBR/PS) viaja dentro de un AAC en tabla: el
        // detalle de frontera manda y no se promete decodificarlo.
        let frontera = info.detalle_audio.clone();
        let en_tabla = frontera.is_none()
            && matches!(
                codec_debug.as_str(),
                "Aac" | "Opus" | "Mp3" | "Mp2" | "Ac3" | "Eac3" | "Alac" | "Vorbis" | "Flac" | "Pcm"
            );
        let codec = frontera.unwrap_or(codec);
        out.pistas.push(PistaReconocida::nueva(
            TipoPista::Audio,
            codec.clone(),
            estado(&codec, en_tabla),
        ));
    }
    Some(out)
}

fn nombre_codec_camara(debug: &str) -> String {
    match debug {
        "H264" => "H.264".into(),
        "Hevc" => "H.265/HEVC".into(),
        "ProRes" => "Apple ProRes".into(),
        "Mpeg2Video" => "MPEG-2 vídeo".into(),
        "Aac" => "AAC".into(),
        "Vp8" => "VP8".into(),
        "Vp9" => "VP9".into(),
        "Av1" => "AV1".into(),
        "Opus" => "Opus".into(),
        "Vorbis" => "Vorbis".into(),
        "Flac" => "FLAC".into(),
        "Mp3" => "MP3".into(),
        "Ac3" => "Dolby Digital (AC-3)".into(),
        "Eac3" => "Dolby Digital Plus (E-AC-3)".into(),
        "Dts" => "DTS".into(),
        "Ffv1" => "FFV1".into(),
        "Dnxhd" => "DNxHD/DNxHR".into(),
        "Mjpeg" => "Motion JPEG".into(),
        "Mp2" => "MP2".into(),
        "Alac" => "ALAC".into(),
        "Pcm" => "PCM".into(),
        "" => "códec sin nombre en la cabecera".into(),
        otro => otro.to_string(),
    }
}

/// ISO-BMFF/EBML que el demux de cámara no abrió: cabecera propia
/// acotada (mvhd + marcas, o DocType + CodecID Matroska).
fn reconocer_iso_o_ebml(cab: &Cabecera, kind: Kind) -> InfoReconocida {
    let b = &cab.datos;
    if matches!(kind, Kind::WebM | Kind::Matroska) {
        let (contenedor, corto) = if kind == Kind::WebM {
            ("vídeo WebM", "webm")
        } else {
            ("vídeo Matroska (MKV)", "mkv")
        };
        let mut info = InfoReconocida::nueva(contenedor, corto, Familia::Video, Some(kind));
        // CodecID Matroska es texto ASCII en la cabecera de pistas.
        const CODECS: &[(&str, TipoPista, &str)] = &[
            ("V_VP9", TipoPista::Video, "VP9"),
            ("V_VP8", TipoPista::Video, "VP8"),
            ("V_AV1", TipoPista::Video, "AV1"),
            ("V_MPEG4/ISO/AVC", TipoPista::Video, "H.264"),
            ("V_MPEGH/ISO/HEVC", TipoPista::Video, "H.265/HEVC"),
            ("V_MPEG2", TipoPista::Video, "MPEG-2 vídeo"),
            ("V_PRORES", TipoPista::Video, "Apple ProRes"),
            ("A_OPUS", TipoPista::Audio, "Opus"),
            ("A_VORBIS", TipoPista::Audio, "Vorbis"),
            ("A_AAC", TipoPista::Audio, "AAC"),
            ("A_FLAC", TipoPista::Audio, "FLAC"),
            ("A_MPEG/L3", TipoPista::Audio, "MP3"),
            ("A_AC3", TipoPista::Audio, "Dolby Digital (AC-3)"),
            ("A_EAC3", TipoPista::Audio, "Dolby Digital Plus (E-AC-3)"),
            ("A_DTS", TipoPista::Audio, "DTS"),
            ("A_PCM/INT/LIT", TipoPista::Audio, "PCM"),
            ("S_TEXT/UTF8", TipoPista::Otra, "subtítulos de texto"),
        ];
        for (id, tipo, nombre) in CODECS {
            if b.windows(id.len()).any(|w| w == id.as_bytes()) {
                info.pistas
                    .push(PistaReconocida::nueva(*tipo, *nombre, estado_codec(nombre)));
            }
        }
        if info.pistas.is_empty() {
            info.pistas_completas = false;
            info.notas.push(
                "la cabecera de pistas no aparece en los primeros bytes leídos; el contenedor sí está identificado"
                    .into(),
            );
            info.pistas.push(PistaReconocida::nueva(
                TipoPista::Video,
                "vídeo Matroska/WebM",
                EstadoPista::reconocido(
                    "contenedor Matroska/WebM reconocido; el demux propio no leyó sus pistas en este archivo",
                    "ampliar el demux Matroska propio a esta variante; mientras tanto, excepción declarada de compatibilidad",
                ),
            ));
        }
        return info;
    }
    let (contenedor, corto, familia) = match kind {
        Kind::QuickTime => ("vídeo QuickTime (MOV)", "mov", Familia::Video),
        Kind::ThreeGp => ("vídeo 3GPP de móvil", "3gp", Familia::Video),
        Kind::M4a => ("audio MPEG-4 (M4A)", "m4a", Familia::Audio),
        _ => ("vídeo MP4", "mp4", Familia::Video),
    };
    let mut info = InfoReconocida::nueva(contenedor, corto, familia, Some(kind));
    let marca = b
        .get(8..12)
        .map(|m| String::from_utf8_lossy(m).trim().to_string())
        .filter(|m| !m.is_empty());
    if let Some(m) = marca {
        info.notas.push(format!("marca del contenedor «{m}»"));
    }
    match native_inspector::inspect(&cab.path) {
        Ok(h) => {
            if h.timescale > 0 {
                info.duracion_segundos = Some(h.duration as f64 / h.timescale as f64);
            }
            info.pistas_completas = false;
            info.notas.push(format!(
                "{} pista(s) declaradas en la cabecera de película",
                h.tracks
            ));
            let tipo = if familia == Familia::Audio {
                TipoPista::Audio
            } else {
                TipoPista::Video
            };
            info.pistas.push(PistaReconocida::nueva(
                tipo,
                if familia == Familia::Audio {
                    "audio MPEG-4"
                } else {
                    "vídeo MP4/MOV"
                },
                EstadoPista::reconocido(
                    format!(
                        "contenedor {} reconocido con duración y pistas de cabecera; el demux de cámara propio no leyó los códecs de este archivo (fuera de la tabla medida o cabecera incompleta)",
                        corto.to_uppercase()
                    ),
                    "ampliar el demux ISO-BMFF propio a este códec/variante; mientras tanto, excepción declarada de compatibilidad",
                ),
            ));
        }
        Err(e) => {
            info.pistas_completas = false;
            info.notas
                .push(format!("cabecera de película no legible en lo leído: {e}"));
            info.pistas.push(PistaReconocida::nueva(
                if familia == Familia::Audio {
                    TipoPista::Audio
                } else {
                    TipoPista::Video
                },
                if familia == Familia::Audio {
                    "audio MPEG-4"
                } else {
                    "vídeo MP4/MOV"
                },
                EstadoPista::reconocido(
                    format!(
                        "material de cámara {} reconocido por firma, fuera de la tabla medida: sin cabecera de película legible en la lectura acotada",
                        corto.to_uppercase()
                    ),
                    "demux ISO-BMFF propio completo para esta variante; mientras tanto, excepción declarada de compatibilidad",
                ),
            ));
        }
    }
    info
}

fn reconocer_y4m(path: &Path, b: &[u8]) -> InfoReconocida {
    let mut info = InfoReconocida::nueva("vídeo Y4M sin comprimir", "y4m", Familia::Video, None);
    match native::Y4m::open(path) {
        Ok(v) => {
            info.duracion_segundos = Some(v.duration() as f64 / 48_000.0);
            let mut p = PistaReconocida::nueva(
                TipoPista::Video,
                format!("YUV {}", v.perfil.etiqueta()),
                EstadoPista::DecodificableNativo,
            );
            p.ancho = Some(v.width as u32);
            p.alto = Some(v.height as u32);
            p.detalle = Some(format!(
                "{} cuadros a {}/{} fps{}",
                v.frame_count(),
                v.fps_num,
                v.fps_den,
                if v.perfil.es_extendido() {
                    ", perfil extendido con conform propio declarado"
                } else {
                    ""
                }
            ));
            info.pistas.push(p);
        }
        Err(e) => {
            // Y4M válido fuera de perfil: reconocido con su motivo.
            let linea = b
                .iter()
                .position(|c| *c == b'\n')
                .map(|n| String::from_utf8_lossy(&b[..n]).into_owned())
                .unwrap_or_default();
            let mut p = PistaReconocida::nueva(
                TipoPista::Video,
                "YUV (Y4M)",
                EstadoPista::reconocido(
                    format!("Y4M reconocido por cabecera, fuera del perfil nativo: {e}"),
                    "ampliar el perfil Y4M propio a este muestreo/rango; mientras tanto, excepción declarada de compatibilidad",
                ),
            );
            for token in linea.split_whitespace() {
                if let Some(w) = token.strip_prefix('W') {
                    p.ancho = w.parse().ok();
                } else if let Some(h) = token.strip_prefix('H') {
                    p.alto = h.parse().ok();
                }
            }
            info.pistas.push(p);
        }
    }
    info
}

fn reconocer_png(b: &[u8]) -> InfoReconocida {
    let mut info = InfoReconocida::nueva("imagen PNG", "png", Familia::Imagen, Some(Kind::Png));
    // IHDR: longitud(4) tipo(4) ancho(4) alto(4) bits(1) tipo color(1)
    // compresión(1) filtro(1) entrelazado(1).
    let ancho = be32(b, 16);
    let alto = be32(b, 20);
    let bits = b.get(24).copied();
    let tipo_color = b.get(25).copied();
    let entrelazado = b.get(28).copied().unwrap_or(0);
    let (codec, canales) = match tipo_color {
        Some(0) => ("PNG en gris", Some(1)),
        Some(2) => ("PNG RGB", Some(3)),
        Some(3) => ("PNG con paleta", Some(1)),
        Some(4) => ("PNG gris con alfa", Some(2)),
        Some(6) => ("PNG RGB con alfa", Some(4)),
        _ => ("PNG", None),
    };
    let estado = if entrelazado == 1 {
        EstadoPista::reconocido(
            "PNG entrelazado Adam7 reconocido; el decodificador PNG propio se abstiene con ese entrelazado",
            "pasadas Adam7 en el decodificador PNG propio; mientras tanto, excepción declarada de compatibilidad",
        )
    } else {
        EstadoPista::DecodificableNativo
    };
    let mut p = PistaReconocida::nueva(TipoPista::Imagen, codec, estado);
    p.ancho = ancho;
    p.alto = alto;
    p.canales = canales;
    p.bits = bits.map(u16::from);
    info.pistas.push(p);
    // Color declarado: gAMA, cHRM, iCCP, sRGB en la cabeza acotada.
    for (firma, nombre) in [
        (&b"gAMA"[..], "gamma declarado (gAMA)"),
        (&b"cHRM"[..], "cromaticidades declaradas (cHRM)"),
        (&b"iCCP"[..], "perfil ICC incrustado"),
        (&b"sRGB"[..], "sRGB declarado"),
    ] {
        if b.windows(4).take(64 * 1024).any(|w| w == firma) {
            info.color = Some(nombre.into());
            break;
        }
    }
    info
}

fn reconocer_wav(path: &Path, cab: &Cabecera) -> InfoReconocida {
    let b = &cab.datos;
    let mut info = InfoReconocida::nueva("audio WAV", "wav", Familia::Audio, Some(Kind::Wav));
    if let Ok(sondeo) = native::wav_sondear(path) {
        info.duracion_segundos = Some(sondeo.frames as f64 / f64::from(sondeo.rate.max(1)));
        let codec = if sondeo.flotante {
            "PCM flotante"
        } else {
            "PCM lineal"
        };
        let mut p =
            PistaReconocida::nueva(TipoPista::Audio, codec, EstadoPista::DecodificableNativo);
        p.canales = Some(sondeo.canales);
        p.frecuencia_hz = Some(sondeo.rate);
        p.bits = Some(sondeo.bits);
        p.detalle = sondeo.conform.map(|c| {
            if sondeo.flotante {
                format!("coma flotante; conform declarado: {c}")
            } else if sondeo.canales > 2 {
                format!("{} canales; conform declarado: {c}", sondeo.canales)
            } else {
                format!("conform declarado: {c}")
            }
        });
        info.pistas.push(p);
        return info;
    }
    if let Ok(frames) = pcm24::info(path) {
        info.duracion_segundos = Some(frames as f64 / 48_000.0);
        let mut p = PistaReconocida::nueva(
            TipoPista::Audio,
            "PCM lineal",
            EstadoPista::DecodificableNativo,
        );
        p.canales = Some(2);
        p.frecuencia_hz = Some(48_000);
        p.bits = Some(24);
        info.pistas.push(p);
        return info;
    }
    // WAV fuera de perfil: fmt/data de cabecera, motivo exacto.
    let (mut formato, mut canales, mut rate, mut bits, mut datos) = (None, None, None, None, None);
    let mut pos = 12usize;
    while pos + 8 <= b.len() {
        let id = &b[pos..pos + 4];
        let size = le32(b, pos + 4).unwrap_or(0) as usize;
        let cuerpo = pos + 8;
        match id {
            b"fmt " => {
                formato = le16(b, cuerpo);
                canales = le16(b, cuerpo + 2);
                rate = le32(b, cuerpo + 4);
                bits = le16(b, cuerpo + 14);
            }
            b"data" => {
                datos = Some(size as u64);
                break;
            }
            _ => {}
        }
        if size == 0 && id != b"fmt " {
            break;
        }
        pos = cuerpo + size + (size % 2);
    }
    let (codec, motivo) = match formato {
        Some(1) => (
            "PCM lineal",
            format!(
                "WAV PCM reconocido ({} canales, {} Hz, {} bits) fuera del perfil nativo medido (PCM16 mono/estéreo o PCM24 estéreo 48 kHz)",
                canales.unwrap_or(0),
                rate.unwrap_or(0),
                bits.unwrap_or(0)
            ),
        ),
        Some(3) => (
            "PCM en coma flotante",
            "WAV en coma flotante reconocido; el perfil nativo medido es PCM entero 16/24 bits"
                .into(),
        ),
        Some(6) => (
            "A-law (G.711)",
            "WAV A-law reconocido; sin decodificador G.711 propio todavía".into(),
        ),
        Some(7) => (
            "µ-law (G.711)",
            "WAV µ-law reconocido; sin decodificador G.711 propio todavía".into(),
        ),
        Some(0xFFFE) => (
            "PCM extensible",
            "WAV extensible reconocido; el perfil nativo aún no lee su subformato".into(),
        ),
        Some(0x55) => (
            "MP3 dentro de WAV",
            "WAV con MP3 dentro reconocido; sin decodificador MP3 propio todavía".into(),
        ),
        Some(0x2000) => (
            "Dolby Digital (AC-3) dentro de WAV",
            "WAV con AC-3 dentro reconocido; sin decodificador AC-3 propio todavía".into(),
        ),
        Some(otro) => (
            "audio WAV",
            format!(
                "WAV reconocido con formato de audio 0x{otro:04X} en la cabecera fmt; fuera del perfil nativo medido"
            ),
        ),
        None => (
            "audio WAV",
            "WAV reconocido por firma RIFF/WAVE; sin bloque fmt legible en la cabecera leída"
                .into(),
        ),
    };
    if let (Some(d), Some(r), Some(c), Some(bit)) = (datos, rate, canales, bits) {
        let bytes_por_muestra = u64::from(c) * u64::from(bit.div_ceil(8));
        if r > 0 && bytes_por_muestra > 0 {
            info.duracion_segundos = Some(d as f64 / bytes_por_muestra as f64 / f64::from(r));
        }
    }
    let mut p = PistaReconocida::nueva(
        TipoPista::Audio,
        codec,
        EstadoPista::reconocido(motivo, ruta_codec(codec)),
    );
    p.canales = canales;
    p.frecuencia_hz = rate;
    p.bits = bits;
    info.pistas.push(p);
    info
}

// ------------------------------------------------------------------
// Imagen: cabeceras propias acotadas.
// ------------------------------------------------------------------

fn reconocer_jpeg(b: &[u8]) -> InfoReconocida {
    let mut info = InfoReconocida::nueva("imagen JPEG", "jpeg", Familia::Imagen, Some(Kind::Jpeg));
    let mut pos = 2usize; // tras SOI
    let (mut ancho, mut alto, mut bits, mut componentes, mut progresivo) =
        (None, None, None, None, false);
    let mut sof: Option<u8> = None;
    let mut notas: Vec<String> = Vec::new();
    while pos + 4 <= b.len() {
        if b[pos] != 0xFF {
            break;
        }
        let marcador = b[pos + 1];
        if marcador == 0xFF {
            pos += 1;
            continue;
        }
        if marcador == 0xD9 || marcador == 0xDA {
            break; // EOI / SOS: empieza el barrido
        }
        if (0xD0..=0xD7).contains(&marcador) || marcador == 0x01 {
            pos += 2;
            continue;
        }
        let Some(len) = be16(b, pos + 2).map(usize::from) else {
            break;
        };
        if len < 2 {
            break;
        }
        let seg = b.get(pos + 4..pos + 2 + len).unwrap_or_default();
        match marcador {
            0xC0 | 0xC1 | 0xC2 | 0xC3 | 0xC5 | 0xC6 | 0xC7 | 0xC9 | 0xCA | 0xCB | 0xCD | 0xCE
            | 0xCF => {
                sof = Some(marcador);
                progresivo = matches!(marcador, 0xC2 | 0xC6 | 0xCA | 0xCE);
                bits = seg.first().copied().map(u16::from);
                alto = be16(seg, 1).map(u32::from);
                ancho = be16(seg, 3).map(u32::from);
                componentes = seg.get(5).copied().map(u16::from);
                if marcador == 0xC3 || marcador == 0xC7 || marcador == 0xCB || marcador == 0xCF {
                    notas.push("JPEG sin pérdida (predictivo)".into());
                }
            }
            0xE0 if seg.starts_with(b"JFIF") => notas.push("JFIF".into()),
            0xE1 if seg.starts_with(b"Exif") => notas.push("metadatos EXIF de cámara".into()),
            0xE2 if seg.starts_with(b"ICC_PROFILE") => {
                info.color = Some("perfil ICC incrustado".into())
            }
            0xEE if seg.starts_with(b"Adobe") => {
                notas.push("marcador Adobe (transformación de color declarada)".into())
            }
            _ => {}
        }
        pos += 2 + len;
        if ancho.is_some() && pos > 64 * 1024 {
            break;
        }
    }
    let codec = if progresivo {
        "JPEG progresivo"
    } else {
        "JPEG"
    };
    // Tabla medida del decodificador propio: Huffman baseline/
    // progresivo de 8 bits, gris o 3 componentes. Fuera de ahí,
    // motivo exacto por variante y su ruta de cierre.
    let estado = match (sof, bits, componentes) {
        (Some(0xC0 | 0xC1 | 0xC2), Some(8), Some(1 | 3)) => EstadoPista::DecodificableNativo,
        (Some(m), _, _) if !matches!(m, 0xC0 | 0xC1 | 0xC2) => EstadoPista::reconocido(
            format!(
                "JPEG {} reconocido por cabecera; fuera de la tabla medida del decodificador propio (Huffman baseline/progresivo de 8 bits)",
                match m {
                    0xC3 | 0xC7 => "sin pérdida predictivo",
                    0xC9 | 0xCA | 0xCB | 0xCD | 0xCE | 0xCF => "aritmético",
                    _ => "diferencial",
                }
            ),
            ruta_codec("JPEG de esa variante"),
        ),
        (_, Some(b), _) if b != 8 => EstadoPista::reconocido(
            format!(
                "JPEG de {b} bits por muestra reconocido por cabecera; el decodificador propio es de 8 bits"
            ),
            ruta_codec("JPEG de mayor profundidad"),
        ),
        (_, _, Some(4)) => EstadoPista::reconocido(
            "JPEG de 4 componentes (CMYK/YCCK) reconocido por cabecera; el decodificador propio es gris/color de 3 componentes",
            ruta_codec("JPEG CMYK/YCCK"),
        ),
        _ => estado_codec(codec),
    };
    let mut p = PistaReconocida::nueva(TipoPista::Imagen, codec, estado);
    p.ancho = ancho;
    p.alto = alto;
    p.canales = componentes;
    p.bits = bits;
    if ancho.is_none() {
        p.detalle =
            Some("sin segmento de cuadro (SOF) en la cabecera leída; la firma JPEG sí está".into());
    } else if !notas.is_empty() {
        p.detalle = Some(notas.join(", "));
    }
    info.pistas.push(p);
    info
}

fn reconocer_gif(b: &[u8]) -> InfoReconocida {
    let version = if b.starts_with(b"GIF87a") {
        "87a"
    } else {
        "89a"
    };
    let mut info = InfoReconocida::nueva(
        format!("imagen GIF{version}"),
        "gif",
        Familia::Imagen,
        Some(Kind::Gif),
    );
    let ancho = le16(b, 6).map(u32::from);
    let alto = le16(b, 8).map(u32::from);
    let packed = b.get(10).copied().unwrap_or(0);
    let mut pos = 13usize;
    if packed & 0x80 != 0 {
        pos += 3 * (1usize << ((packed & 0x07) + 1));
    }
    // Paseo de bloques acotado: cuadros y retardos GCE reales.
    let (mut cuadros, mut retardo_cs, mut bucle) = (0u32, 0u64, false);
    let subbloques = |b: &[u8], mut pos: usize| -> usize {
        loop {
            let Some(&n) = b.get(pos) else { return pos };
            pos += 1;
            if n == 0 {
                return pos;
            }
            pos += usize::from(n);
            if pos > b.len() {
                return pos;
            }
        }
    };
    let mut vueltas = 0;
    while pos < b.len() && vueltas < 100_000 {
        vueltas += 1;
        match b[pos] {
            0x3B => break,
            0x21 => {
                let etiqueta = b.get(pos + 1).copied().unwrap_or(0);
                if etiqueta == 0xF9
                    && let Some(d) = le16(b, pos + 4)
                {
                    retardo_cs += u64::from(d);
                }
                if etiqueta == 0xFF && b.get(pos + 3..pos + 14) == Some(b"NETSCAPE2.0".as_slice()) {
                    bucle = true;
                }
                pos = subbloques(b, pos + 2);
            }
            0x2C => {
                cuadros += 1;
                let Some(&ipacked) = b.get(pos + 9) else {
                    break;
                };
                let mut p = pos + 10;
                if ipacked & 0x80 != 0 {
                    p += 3 * (1usize << ((ipacked & 0x07) + 1));
                }
                // byte de código mínimo LZW + subbloques
                pos = subbloques(b, p + 1);
            }
            _ => break,
        }
    }
    let animado = cuadros > 1;
    if animado {
        info.familia = Familia::Video;
        info.contenedor = format!("animación GIF{version}");
        if retardo_cs > 0 {
            info.duracion_segundos = Some(retardo_cs as f64 / 100.0);
        }
    }
    let mut p = PistaReconocida::imagen("GIF (LZW)", ancho, alto);
    if animado {
        p.tipo = TipoPista::Video;
    }
    p.bits = Some(u16::from((packed & 0x07) + 1));
    p.detalle = Some(if cuadros > 0 {
        format!(
            "{cuadros} cuadro(s) en la cabecera explorada{}",
            if bucle { ", en bucle" } else { "" }
        )
    } else {
        "sin cuadros en la cabecera leída".into()
    });
    info.pistas.push(p);
    info
}

fn reconocer_webp(b: &[u8]) -> InfoReconocida {
    let mut info = InfoReconocida::nueva("imagen WebP", "webp", Familia::Imagen, Some(Kind::WebP));
    let mut pos = 12usize;
    let (mut ancho, mut alto, mut codec) = (None, None, "WebP");
    let (mut animado, mut alfa, mut cuadros) = (false, false, 0u32);
    while pos + 8 <= b.len() {
        let id = &b[pos..pos + 4];
        let size = le32(b, pos + 4).unwrap_or(0) as usize;
        let cuerpo = pos + 8;
        let seg = b
            .get(cuerpo..(cuerpo + size).min(b.len()))
            .unwrap_or_default();
        match id {
            b"VP8 " => {
                codec = "WebP con pérdida (VP8)";
                // tag(3) + magia 9d 01 2a + escala/dimensiones 14 bits
                if seg.get(3..6) == Some([0x9D, 0x01, 0x2A].as_slice()) {
                    ancho = le16(seg, 6).map(|v| u32::from(v & 0x3FFF));
                    alto = le16(seg, 8).map(|v| u32::from(v & 0x3FFF));
                }
            }
            b"VP8L" => {
                codec = "WebP sin pérdida (VP8L)";
                if seg.first() == Some(&0x2F) && seg.len() >= 5 {
                    let v = le32(seg, 1).unwrap_or(0);
                    ancho = Some((v & 0x3FFF) + 1);
                    alto = Some(((v >> 14) & 0x3FFF) + 1);
                    alfa = (v >> 28) & 1 == 1;
                }
            }
            b"VP8X" => {
                codec = "WebP extendido (VP8X)";
                if seg.len() >= 10 {
                    let flags = seg[0];
                    alfa = flags & 0x10 != 0;
                    animado = flags & 0x02 != 0;
                    if flags & 0x20 != 0 {
                        info.color = Some("perfil ICC incrustado".into());
                    }
                    ancho =
                        Some(u32::from(seg[4]) | u32::from(seg[5]) << 8 | u32::from(seg[6]) << 16)
                            .map(|v| v + 1);
                    alto =
                        Some(u32::from(seg[7]) | u32::from(seg[8]) << 8 | u32::from(seg[9]) << 16)
                            .map(|v| v + 1);
                }
            }
            b"ANIM" => animado = true,
            b"ANMF" => cuadros += 1,
            b"ALPH" => alfa = true,
            b"ICCP" => info.color = Some("perfil ICC incrustado".into()),
            _ => {}
        }
        if size == 0 {
            break;
        }
        pos = cuerpo + size + (size % 2);
    }
    if animado {
        info.familia = Familia::Video;
        info.contenedor = "animación WebP".into();
    }
    let mut p = PistaReconocida::imagen(codec, ancho, alto);
    if animado {
        p.tipo = TipoPista::Video;
    }
    let mut detalle = Vec::new();
    if alfa {
        detalle.push("con canal alfa".to_string());
    }
    if cuadros > 0 {
        detalle.push(format!("{cuadros} cuadro(s) de animación en lo leído"));
    }
    if !detalle.is_empty() {
        p.detalle = Some(detalle.join(", "));
    }
    info.pistas.push(p);
    info
}

fn reconocer_bmp(b: &[u8]) -> InfoReconocida {
    let mut info = InfoReconocida::nueva("imagen BMP", "bmp", Familia::Imagen, Some(Kind::Bmp));
    let dib = le32(b, 14).unwrap_or(0);
    let (ancho, alto, bits, compresion) = if dib == 12 {
        (
            le16(b, 18).map(u32::from),
            le16(b, 20).map(u32::from),
            le16(b, 24),
            Some(0),
        )
    } else {
        (
            le32(b, 18).map(|v| (v as i32).unsigned_abs()),
            le32(b, 22).map(|v| (v as i32).unsigned_abs()),
            le16(b, 28),
            le32(b, 30),
        )
    };
    let codec = match compresion {
        Some(0) => "BMP sin comprimir",
        Some(1) => "BMP RLE8",
        Some(2) => "BMP RLE4",
        Some(3) => "BMP con máscaras de bits",
        Some(4) => "BMP con JPEG dentro",
        Some(5) => "BMP con PNG dentro",
        _ => "BMP",
    };
    let mut p = PistaReconocida::imagen(codec, ancho, alto);
    p.bits = bits;
    if dib >= 124 {
        info.color = Some("espacio de color declarado en la cabecera V5".into());
    }
    info.pistas.push(p);
    info
}

fn reconocer_tiff(cab: &Cabecera) -> InfoReconocida {
    let b = &cab.datos;
    let le = b.starts_with(b"II");
    let grande = if le {
        le16(b, 2) == Some(43)
    } else {
        be16(b, 2) == Some(43)
    };
    let mut info = InfoReconocida::nueva(
        if grande {
            "imagen TIFF grande (BigTIFF)"
        } else {
            "imagen TIFF"
        },
        "tiff",
        Familia::Imagen,
        Some(Kind::Tiff),
    );
    let u16e = |buf: &[u8], at: usize| if le { le16(buf, at) } else { be16(buf, at) };
    let u32e = |buf: &[u8], at: usize| if le { le32(buf, at) } else { be32(buf, at) };
    let ifd_offset = if grande {
        if le {
            le64(b, 8)
        } else {
            be32(b, 8).map(|hi| (u64::from(hi) << 32) | u64::from(be32(b, 12).unwrap_or(0)))
        }
    } else {
        u32e(b, 4).map(u64::from)
    };
    let (mut ancho, mut alto, mut bits, mut compresion, mut muestras, mut foto) =
        (None, None, None, None, None, None);
    if let Some(off) = ifd_offset.filter(|o| *o > 0) {
        let buf = if (off as usize) < b.len() {
            b[off as usize..].to_vec()
        } else {
            cab.rango(off, 64 * 1024)
        };
        let (cuenta, entrada, cab_ifd): (usize, usize, usize) = if grande {
            (
                if le {
                    le64(&buf, 0).unwrap_or(0) as usize
                } else {
                    0
                },
                20,
                8,
            )
        } else {
            (u16e(&buf, 0).unwrap_or(0) as usize, 12, 2)
        };
        for i in 0..cuenta.min(512) {
            let at = cab_ifd + i * entrada;
            let Some(tag) = u16e(&buf, at) else { break };
            let tipo = u16e(&buf, at + 2).unwrap_or(0);
            // Valor inline: SHORT en los 2 primeros bytes, LONG en 4.
            let valor = match tipo {
                3 => u16e(&buf, at + if grande { 12 } else { 8 }).map(u32::from),
                4 => u32e(&buf, at + if grande { 12 } else { 8 }),
                _ => None,
            };
            match tag {
                256 => ancho = valor,
                257 => alto = valor,
                258 => bits = valor.map(|v| v as u16),
                259 => compresion = valor,
                262 => foto = valor,
                277 => muestras = valor.map(|v| v as u16),
                34675 => info.color = Some("perfil ICC incrustado".into()),
                _ => {}
            }
        }
    }
    let codec = match compresion {
        Some(1) | None => "TIFF sin comprimir",
        Some(5) => "TIFF LZW",
        Some(7) => "TIFF JPEG",
        Some(32773) => "TIFF PackBits",
        Some(32946) | Some(8) => "TIFF Deflate",
        Some(34712) => "TIFF JPEG 2000",
        Some(otro) => {
            let mut p = PistaReconocida::imagen("TIFF", ancho, alto);
            p.bits = bits;
            p.canales = muestras;
            p.detalle = Some(format!("compresión TIFF {otro} en la etiqueta 259"));
            info.pistas.push(p);
            return info;
        }
    };
    let mut p = PistaReconocida::imagen(codec, ancho, alto);
    p.bits = bits;
    p.canales = muestras;
    p.detalle = match foto {
        Some(0) | Some(1) => Some("gris".into()),
        Some(2) => Some("RGB".into()),
        Some(3) => Some("paleta".into()),
        Some(5) => Some("CMYK".into()),
        Some(6) => Some("YCbCr".into()),
        Some(8) => Some("Lab".into()),
        _ => None,
    };
    info.pistas.push(p);
    info
}

fn reconocer_ico(b: &[u8]) -> InfoReconocida {
    let mut info = InfoReconocida::nueva(
        "icono de Windows (ICO)",
        "ico",
        Familia::Imagen,
        Some(Kind::Ico),
    );
    let cuenta = le16(b, 4).unwrap_or(0);
    let mut mayor: Option<(u32, u32, u16, bool)> = None;
    for i in 0..usize::from(cuenta).min(64) {
        let at = 6 + i * 16;
        let Some(&w) = b.get(at) else { break };
        let Some(&h) = b.get(at + 1) else { break };
        let w = if w == 0 { 256 } else { u32::from(w) };
        let h = if h == 0 { 256 } else { u32::from(h) };
        let bits = le16(b, at + 6).unwrap_or(0);
        let offset = le32(b, at + 12).unwrap_or(0) as usize;
        let png = b.get(offset..offset + 4) == Some([137, 80, 78, 71].as_slice());
        if mayor.is_none_or(|(mw, _, _, _)| w > mw) {
            mayor = Some((w, h, bits, png));
        }
    }
    let (ancho, alto, bits, png) = mayor.unwrap_or((0, 0, 0, false));
    let mut p = PistaReconocida::imagen(
        if png {
            "icono con PNG dentro"
        } else {
            "icono BMP"
        },
        Some(ancho),
        Some(alto),
    );
    p.bits = Some(bits);
    p.detalle = Some(format!("{cuenta} tamaño(s) de icono; se nombra el mayor"));
    info.pistas.push(p);
    info
}

/// HEIF/AVIF/JPEG XL en contenedor ISO: marca + caja ispe + colr.
fn reconocer_imagen_iso(b: &[u8], kind: Kind) -> InfoReconocida {
    let (contenedor, corto, codec) = match kind {
        Kind::Heif => ("imagen HEIF/HEIC de cámara", "heic", "HEVC (HEIF)"),
        Kind::Avif => ("imagen AVIF", "avif", "AV1 (AVIF)"),
        _ => ("imagen JPEG XL", "jxl", "JPEG XL"),
    };
    let mut info = InfoReconocida::nueva(contenedor, corto, Familia::Imagen, Some(kind));
    let mut dims = None;
    if let Some(at) = b.windows(4).take(128 * 1024).position(|w| w == b"ispe") {
        // ispe: versión/banderas(4) ancho(4) alto(4)
        dims = match (be32(b, at + 8), be32(b, at + 12)) {
            (Some(w), Some(h)) if w > 0 && h > 0 => Some((w, h)),
            _ => None,
        };
    }
    if b.windows(4).take(128 * 1024).any(|w| w == b"colr") {
        info.color = Some("declarado en el contenedor (colr)".into());
    }
    let mut p = PistaReconocida::imagen(codec, dims.map(|d| d.0), dims.map(|d| d.1));
    if dims.is_none() {
        p.detalle = Some(
            "sin caja de geometría (ispe) en la cabecera leída; la marca del contenedor sí identifica el formato"
                .into(),
        );
    }
    info.pistas.push(p);
    info
}

fn reconocer_psd(b: &[u8]) -> InfoReconocida {
    let version = be16(b, 4).unwrap_or(1);
    let mut info = InfoReconocida::nueva(
        if version == 2 {
            "documento Photoshop grande (PSB)"
        } else {
            "documento Photoshop (PSD)"
        },
        "psd",
        Familia::Imagen,
        Some(Kind::Psd),
    );
    let canales = be16(b, 12);
    let alto = be32(b, 14);
    let ancho = be32(b, 18);
    let bits = be16(b, 22);
    let modo = be16(b, 24);
    let mut p = PistaReconocida::imagen("capas Photoshop", ancho, alto);
    p.canales = canales;
    p.bits = bits;
    p.detalle = Some(
        match modo {
            Some(0) => "mapa de bits",
            Some(1) => "gris",
            Some(2) => "indexado",
            Some(3) => "RGB",
            Some(4) => "CMYK",
            Some(7) => "multicanal",
            Some(8) => "duotono",
            Some(9) => "Lab",
            _ => "modo de color en cabecera",
        }
        .into(),
    );
    info.pistas.push(p);
    info
}

fn reconocer_qoi(b: &[u8]) -> InfoReconocida {
    let mut info = InfoReconocida::nueva("imagen QOI", "qoi", Familia::Imagen, Some(Kind::Qoi));
    let mut p = PistaReconocida::imagen("QOI", be32(b, 4), be32(b, 8));
    p.canales = b.get(12).copied().map(u16::from);
    info.color = Some(match b.get(13) {
        Some(1) => "lineal declarado".into(),
        _ => "sRGB declarado".into(),
    });
    info.pistas.push(p);
    info
}

fn reconocer_exr(b: &[u8]) -> InfoReconocida {
    let mut info = InfoReconocida::nueva(
        "imagen OpenEXR de alto rango",
        "exr",
        Familia::Imagen,
        Some(Kind::OpenExr),
    );
    // Atributos: nombre\0 tipo\0 tamaño i32 valor; nombre vacío cierra.
    let mut pos = 8usize; // magia(4) + versión(4)
    let (mut ancho, mut alto) = (None, None);
    let (mut canales, mut compresion) = (Vec::new(), None);
    for _ in 0..128 {
        let Some(fin) = b[pos.min(b.len())..].iter().position(|c| *c == 0) else {
            break;
        };
        if fin == 0 {
            break;
        }
        let nombre = String::from_utf8_lossy(&b[pos..pos + fin]).into_owned();
        pos += fin + 1;
        let Some(fin) = b[pos.min(b.len())..].iter().position(|c| *c == 0) else {
            break;
        };
        pos += fin + 1;
        let Some(size) = be32(b, pos).map(|v| (v as i32).max(0) as usize) else {
            break;
        };
        // El tamaño EXR es little-endian.
        let size = le32(b, pos)
            .map(|v| (v as i32).max(0) as usize)
            .unwrap_or(size);
        pos += 4;
        let valor = b.get(pos..(pos + size).min(b.len())).unwrap_or_default();
        match nombre.as_str() {
            "dataWindow" if valor.len() >= 16 => {
                let x0 = le32(valor, 0).unwrap_or(0) as i32;
                let y0 = le32(valor, 4).unwrap_or(0) as i32;
                let x1 = le32(valor, 8).unwrap_or(0) as i32;
                let y1 = le32(valor, 12).unwrap_or(0) as i32;
                ancho = u32::try_from(x1 - x0 + 1).ok();
                alto = u32::try_from(y1 - y0 + 1).ok();
            }
            "channels" => {
                let mut p = 0usize;
                while p < valor.len() {
                    let Some(fin) = valor[p..].iter().position(|c| *c == 0) else {
                        break;
                    };
                    if fin == 0 {
                        break;
                    }
                    canales.push(String::from_utf8_lossy(&valor[p..p + fin]).into_owned());
                    p += fin + 1 + 12; // tipo píxel + pLinear + reservado + muestreo x/y
                }
            }
            "compression" => {
                compresion = valor.first().copied().map(|c| match c {
                    0 => "sin comprimir",
                    1 => "RLE",
                    2 => "ZIPS",
                    3 => "ZIP",
                    4 => "PIZ",
                    5 => "PXR24",
                    6 => "B44",
                    7 => "B44A",
                    8 => "DWAA",
                    9 => "DWAB",
                    _ => "compresión EXR",
                });
            }
            "chromaticities" => {
                info.color = Some("cromaticidades declaradas en la cabecera".into())
            }
            _ => {}
        }
        pos += size;
        if pos >= b.len() {
            break;
        }
    }
    let codec = match compresion {
        Some(c) => format!("OpenEXR {c}"),
        None => "OpenEXR".into(),
    };
    let mut p = PistaReconocida::imagen(codec, ancho, alto);
    if !canales.is_empty() {
        p.canales = Some(canales.len() as u16);
        p.detalle = Some(format!("canales {}", canales.join(", ")));
    }
    info.pistas.push(p);
    info
}

// ------------------------------------------------------------------
// Audio: cabeceras propias acotadas.
// ------------------------------------------------------------------

fn reconocer_mp3(cab: &Cabecera) -> InfoReconocida {
    let b = &cab.datos;
    let mut info = InfoReconocida::nueva("audio MP3", "mp3", Familia::Audio, Some(Kind::Mp3));
    let mut inicio = 0usize;
    let mut nota_id3 = None;
    if b.starts_with(b"ID3") && b.len() >= 10 {
        // Tamaño syncsafe de 28 bits + cabecera de 10 (+ pie opcional).
        let size = (usize::from(b[6] & 0x7F) << 21)
            | (usize::from(b[7] & 0x7F) << 14)
            | (usize::from(b[8] & 0x7F) << 7)
            | usize::from(b[9] & 0x7F);
        inicio = 10 + size + if b[5] & 0x10 != 0 { 10 } else { 0 };
        nota_id3 = Some(format!(
            "etiqueta ID3v2.{}.{} de {} bytes",
            b[3], b[4], size
        ));
    }
    // Primer cuadro: en la cabeza o con seek tras un ID3 grande.
    let ventana;
    let datos: &[u8] = if inicio < b.len() {
        &b[inicio..]
    } else {
        ventana = cab.rango(inicio as u64, 4096);
        &ventana
    };
    let cuadro = (0..datos.len().saturating_sub(4).min(4096))
        .find_map(|i| parse_cuadro_mp3(&datos[i..i + 4]));
    let mut p = PistaReconocida::nueva(TipoPista::Audio, "MP3", estado_codec("MP3"));
    match cuadro {
        Some((codec, rate, canales, kbps)) => {
            p.codec = codec.clone();
            p.estado = estado_codec(&codec);
            p.frecuencia_hz = Some(rate);
            p.canales = Some(canales);
            p.bitrate_kbps = Some(kbps);
            if kbps > 0 && cab.total > inicio as u64 {
                info.duracion_segundos =
                    Some((cab.total - inicio as u64) as f64 * 8.0 / (f64::from(kbps) * 1000.0));
                info.duracion_estimada = true;
                info.notas.push(
                    "duración estimada por tamaño y bitrate del primer cuadro (bitrate variable la mueve)"
                        .into(),
                );
            }
        }
        None => {
            p.detalle = Some(
                "sin cuadro MPEG legible tras la etiqueta en lo leído; la firma MP3 sí está".into(),
            );
        }
    }
    if let Some(n) = nota_id3 {
        info.notas.push(n);
    }
    info.pistas.push(p);
    info
}

/// Cabecera de cuadro MPEG audio: (códec, Hz, canales, kb/s).
fn parse_cuadro_mp3(h: &[u8]) -> Option<(String, u32, u16, u32)> {
    if h.len() < 4 || h[0] != 0xFF || h[1] & 0xE0 != 0xE0 {
        return None;
    }
    let version = (h[1] >> 3) & 0b11; // 3=MPEG1, 2=MPEG2, 0=MPEG2.5
    let capa = (h[1] >> 1) & 0b11; // 3=I, 2=II, 1=III
    if version == 0b01 || capa == 0 {
        return None;
    }
    let indice_bitrate = usize::from(h[2] >> 4);
    let indice_rate = usize::from((h[2] >> 2) & 0b11);
    if indice_bitrate == 0 || indice_bitrate == 15 || indice_rate == 3 {
        return None;
    }
    const V1_L1: [u32; 15] = [
        0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
    ];
    const V1_L2: [u32; 15] = [
        0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
    ];
    const V1_L3: [u32; 15] = [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    const V2_L1: [u32; 15] = [
        0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
    ];
    const V2_L23: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let kbps = match (version == 3, capa) {
        (true, 3) => V1_L1[indice_bitrate],
        (true, 2) => V1_L2[indice_bitrate],
        (true, _) => V1_L3[indice_bitrate],
        (false, 3) => V2_L1[indice_bitrate],
        (false, _) => V2_L23[indice_bitrate],
    };
    let base = [44_100u32, 48_000, 32_000][indice_rate];
    let rate = match version {
        3 => base,
        2 => base / 2,
        _ => base / 4,
    };
    let canales = if (h[3] >> 6) == 0b11 { 1 } else { 2 };
    let codec = match capa {
        3 => "MP1 (MPEG capa I)",
        2 => "MP2 (MPEG capa II)",
        _ => "MP3",
    };
    Some((codec.into(), rate, canales, kbps))
}

fn reconocer_aac_adts(cab: &Cabecera) -> InfoReconocida {
    let b = &cab.datos;
    let mut info = InfoReconocida::nueva(
        "audio AAC en flujo ADTS",
        "aac",
        Familia::Audio,
        Some(Kind::Aac),
    );
    const RATES: [u32; 13] = [
        96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025,
        8_000, 7_350,
    ];
    let mut p = PistaReconocida::nueva(TipoPista::Audio, "AAC", estado_codec("AAC"));
    if b.len() >= 7 && b[0] == 0xFF && b[1] & 0xF6 == 0xF0 {
        let perfil = (b[2] >> 6) + 1;
        let indice = usize::from((b[2] >> 2) & 0x0F);
        let canales = ((b[2] & 1) << 2) | (b[3] >> 6);
        let largo_cuadro =
            (usize::from(b[3] & 0x03) << 11) | (usize::from(b[4]) << 3) | usize::from(b[5] >> 5);
        let codec = match perfil {
            1 => "AAC Main",
            2 => "AAC-LC",
            3 => "AAC-SSR",
            4 => "AAC-LTP",
            _ => "AAC",
        };
        p.codec = codec.into();
        p.estado = estado_codec(codec);
        if let Some(&rate) = RATES.get(indice) {
            p.frecuencia_hz = Some(rate);
            if largo_cuadro > 0 {
                // 1024 muestras por cuadro AAC.
                p.bitrate_kbps =
                    Some((largo_cuadro as u64 * 8 * u64::from(rate) / 1024 / 1000) as u32);
                info.duracion_segundos =
                    Some(cab.total as f64 / largo_cuadro as f64 * 1024.0 / f64::from(rate));
                info.duracion_estimada = true;
                info.notas
                    .push("duración estimada por el tamaño del primer cuadro ADTS".into());
            }
        }
        if canales > 0 {
            p.canales = Some(u16::from(canales));
        }
        p.detalle = Some(if b[1] & 1 == 0 {
            "ADTS con CRC".into()
        } else {
            "ADTS sin CRC".into()
        });
    }
    info.pistas.push(p);
    info
}

fn reconocer_flac(b: &[u8]) -> InfoReconocida {
    let mut info = InfoReconocida::nueva(
        "audio FLAC sin pérdida",
        "flac",
        Familia::Audio,
        Some(Kind::Flac),
    );
    let mut p = PistaReconocida::nueva(TipoPista::Audio, "FLAC", estado_codec("FLAC"));
    // STREAMINFO tras «fLaC» + cabecera de bloque (4): 34 bytes.
    if b.len() >= 4 + 4 + 34 && b[4] & 0x7F == 0 {
        let s = &b[8..8 + 34];
        let rate = (u32::from(s[10]) << 12) | (u32::from(s[11]) << 4) | u32::from(s[12] >> 4);
        let canales = ((s[12] >> 1) & 0x07) + 1;
        let bits = (((s[12] & 1) << 4) | (s[13] >> 4)) + 1;
        let total_muestras = (u64::from(s[13] & 0x0F) << 32)
            | (u64::from(s[14]) << 24)
            | (u64::from(s[15]) << 16)
            | (u64::from(s[16]) << 8)
            | u64::from(s[17]);
        if rate > 0 {
            p.frecuencia_hz = Some(rate);
            if total_muestras > 0 {
                info.duracion_segundos = Some(total_muestras as f64 / f64::from(rate));
            } else {
                info.notas.push(
                    "la cabecera no declara el total de muestras: duración sin declarar".into(),
                );
            }
        }
        p.canales = Some(u16::from(canales));
        p.bits = Some(u16::from(bits));
    } else {
        p.detalle = Some("sin bloque STREAMINFO legible en la cabecera leída".into());
    }
    info.pistas.push(p);
    info
}

fn reconocer_aiff(b: &[u8]) -> InfoReconocida {
    let aifc = b.get(8..12) == Some(b"AIFC".as_slice());
    let mut info = InfoReconocida::nueva(
        if aifc { "audio AIFF-C" } else { "audio AIFF" },
        "aiff",
        Familia::Audio,
        Some(Kind::Aiff),
    );
    let mut p = PistaReconocida::nueva(
        TipoPista::Audio,
        "PCM lineal (AIFF)",
        estado_codec("PCM en AIFF"),
    );
    let mut pos = 12usize;
    while pos + 8 <= b.len() {
        let id = &b[pos..pos + 4];
        let size = be32(b, pos + 4).unwrap_or(0) as usize;
        let cuerpo = pos + 8;
        if id == b"COMM" && cuerpo + 18 <= b.len() {
            let canales = be16(b, cuerpo);
            let cuadros = be32(b, cuerpo + 2).unwrap_or(0);
            let bits = be16(b, cuerpo + 6);
            let rate = float80(&b[cuerpo + 8..cuerpo + 18]);
            p.canales = canales;
            p.bits = bits;
            if let Some(r) = rate.filter(|r| *r > 0.0) {
                p.frecuencia_hz = Some(r.round() as u32);
                if cuadros > 0 {
                    info.duracion_segundos = Some(f64::from(cuadros) / r);
                }
            }
            if aifc && let Some(comp) = b.get(cuerpo + 18..cuerpo + 22) {
                let (codec, _) = match comp {
                    b"NONE" | b"sowt" => ("PCM lineal (AIFF-C)", ()),
                    b"fl32" => ("PCM en coma flotante (AIFF-C)", ()),
                    b"fl64" => ("PCM flotante 64 bits (AIFF-C)", ()),
                    b"ima4" => ("IMA ADPCM (AIFF-C)", ()),
                    b"ulaw" => ("µ-law (AIFF-C)", ()),
                    b"alaw" => ("A-law (AIFF-C)", ()),
                    _ => ("audio AIFF-C", ()),
                };
                p.codec = codec.into();
                p.estado = estado_codec(codec);
                p.detalle = Some(format!(
                    "compresión declarada «{}»",
                    String::from_utf8_lossy(comp)
                ));
            }
            break;
        }
        if size == 0 {
            break;
        }
        pos = cuerpo + size + (size % 2);
    }
    info.pistas.push(p);
    info
}

/// Flotante extendido de 80 bits de AIFF (signo, exponente, mantisa).
fn float80(b: &[u8]) -> Option<f64> {
    if b.len() < 10 {
        return None;
    }
    let signo = if b[0] & 0x80 != 0 { -1.0 } else { 1.0 };
    let exponente = i32::from(be16(b, 0)? & 0x7FFF) - 16383;
    let mantisa = u64::from_be_bytes(b[2..10].try_into().ok()?);
    if exponente == -16383 && mantisa == 0 {
        return Some(0.0);
    }
    Some(signo * (mantisa as f64 / 9_223_372_036_854_775_808.0) * 2f64.powi(exponente))
}

fn reconocer_ogg(b: &[u8], kind: Kind) -> InfoReconocida {
    // Primera página Ogg: cabecera 27 + tabla de segmentos + datos.
    let segmentos = usize::from(b.get(26).copied().unwrap_or(0));
    let inicio = 27 + segmentos;
    let paquete = b.get(inicio..).unwrap_or_default();
    if paquete.starts_with(b"OpusHead") && paquete.len() >= 19 {
        let mut info = InfoReconocida::nueva(
            "audio Opus en Ogg",
            "opus",
            Familia::Audio,
            Some(Kind::Opus),
        );
        let mut p = PistaReconocida::nueva(TipoPista::Audio, "Opus", estado_codec("Opus"));
        p.canales = paquete.get(9).copied().map(u16::from);
        p.frecuencia_hz = Some(48_000); // Opus siempre decodifica a 48 kHz
        let entrada = le32(paquete, 12).unwrap_or(0);
        p.detalle = Some(format!(
            "OpusHead v{}; frecuencia de entrada declarada {} Hz, salida 48 kHz",
            paquete[8], entrada
        ));
        info.pistas.push(p);
        info.notas.push(
            "la duración vive en la última página (granule); no se lee el final solo para reconocer"
                .into(),
        );
        return info;
    }
    if paquete.starts_with(b"\x01vorbis") && paquete.len() >= 30 {
        let mut info = InfoReconocida::nueva(
            "audio Vorbis en Ogg",
            "ogg",
            Familia::Audio,
            Some(Kind::Ogg),
        );
        let mut p = PistaReconocida::nueva(TipoPista::Audio, "Vorbis", estado_codec("Vorbis"));
        p.canales = paquete.get(11).copied().map(u16::from);
        p.frecuencia_hz = le32(paquete, 12);
        let nominal = le32(paquete, 20).unwrap_or(0);
        if nominal > 0 {
            p.bitrate_kbps = Some(nominal / 1000);
        }
        info.pistas.push(p);
        return info;
    }
    if paquete.starts_with(b"\x80theora") && paquete.len() >= 42 {
        let mut info = InfoReconocida::nueva(
            "vídeo Theora en Ogg",
            "ogv",
            Familia::Video,
            Some(Kind::OggVideo),
        );
        let mut p = PistaReconocida::nueva(TipoPista::Video, "Theora", estado_codec("Theora"));
        // PICW/PICH de 24 bits tras FMBW/FMBH y versión.
        let picw =
            (u32::from(paquete[14]) << 16) | (u32::from(paquete[15]) << 8) | u32::from(paquete[16]);
        let pich =
            (u32::from(paquete[17]) << 16) | (u32::from(paquete[18]) << 8) | u32::from(paquete[19]);
        p.ancho = Some(picw).filter(|v| *v > 0);
        p.alto = Some(pich).filter(|v| *v > 0);
        let fps_num = be32(paquete, 22).unwrap_or(0);
        let fps_den = be32(paquete, 26).unwrap_or(0);
        if fps_num > 0 && fps_den > 0 {
            p.detalle = Some(format!("{fps_num}/{fps_den} fps declarados"));
        }
        info.pistas.push(p);
        return info;
    }
    if paquete.starts_with(b"\x7fFLAC") {
        let mut info =
            InfoReconocida::nueva("audio FLAC en Ogg", "ogg", Familia::Audio, Some(Kind::Ogg));
        info.pistas.push(PistaReconocida::nueva(
            TipoPista::Audio,
            "FLAC",
            estado_codec("FLAC"),
        ));
        return info;
    }
    if paquete.starts_with(b"Speex   ") {
        let mut info =
            InfoReconocida::nueva("audio Speex en Ogg", "ogg", Familia::Audio, Some(Kind::Ogg));
        let mut p = PistaReconocida::nueva(TipoPista::Audio, "Speex", estado_codec("Speex"));
        if paquete.len() >= 48 {
            p.frecuencia_hz = le32(paquete, 36);
            p.canales = le32(paquete, 48).map(|v| v as u16);
        }
        info.pistas.push(p);
        return info;
    }
    let (contenedor, familia) = match kind {
        Kind::OggVideo => ("vídeo en Ogg", Familia::Video),
        Kind::Opus => ("audio Opus en Ogg", Familia::Audio),
        _ => ("audio en Ogg", Familia::Audio),
    };
    let mut info = InfoReconocida::nueva(contenedor, "ogg", familia, Some(kind));
    let huella: String = paquete
        .iter()
        .take(8)
        .map(|c| {
            if c.is_ascii_graphic() {
                char::from(*c)
            } else {
                '·'
            }
        })
        .collect();
    info.pistas.push(PistaReconocida::nueva(
        if familia == Familia::Video {
            TipoPista::Video
        } else {
            TipoPista::Audio
        },
        "códec Ogg",
        EstadoPista::reconocido(
            format!(
                "contenedor Ogg reconocido; el paquete inicial «{huella}» no es Opus, Vorbis, Theora, FLAC ni Speex en la cabecera leída"
            ),
            "lector del paquete inicial Ogg de este códec en el motor propio; mientras tanto, excepción declarada de compatibilidad",
        ),
    ));
    info
}

fn reconocer_midi(b: &[u8]) -> InfoReconocida {
    let mut info = InfoReconocida::nueva(
        "partitura MIDI (no es audio grabado)",
        "midi",
        Familia::Audio,
        Some(Kind::Midi),
    );
    let formato = be16(b, 8).unwrap_or(0);
    let pistas = be16(b, 10).unwrap_or(0);
    let division = be16(b, 12).unwrap_or(0);
    let mut p = PistaReconocida::nueva(
        TipoPista::Otra,
        "MIDI",
        EstadoPista::reconocido(
            "MIDI reconocido: es una partitura de notas, no sonido; no hay pista de audio que decodificar",
            "sintetizador MIDI propio si se quiere oír como audio; como partitura se puede montar tal cual",
        ),
    );
    p.detalle = Some(format!(
        "formato {formato}, {pistas} pista(s), {}",
        if division & 0x8000 != 0 {
            format!("división SMPTE {} fps", 256 - (division >> 8))
        } else {
            format!("{division} pulsos por negra")
        }
    ));
    info.pistas.push(p);
    info
}

fn reconocer_amr(cab: &Cabecera) -> InfoReconocida {
    let b = &cab.datos;
    let wb = b.starts_with(b"#!AMR-WB");
    let mut info = InfoReconocida::nueva(
        if wb {
            "audio AMR de banda ancha (voz de móvil)"
        } else {
            "audio AMR (voz de móvil)"
        },
        "amr",
        Familia::Audio,
        Some(Kind::Amr),
    );
    let cabecera = if wb { 9 } else { 6 };
    let mut p = PistaReconocida::nueva(
        TipoPista::Audio,
        if wb { "AMR-WB" } else { "AMR-NB" },
        estado_codec(if wb { "AMR-WB" } else { "AMR-NB" }),
    );
    p.canales = Some(1);
    p.frecuencia_hz = Some(if wb { 16_000 } else { 8_000 });
    // Primer cuadro: tipo en bits 3..7; tamaño total con cabecera.
    const NB: [(u32, usize); 8] = [
        (4750, 13),
        (5150, 14),
        (5900, 16),
        (6700, 18),
        (7400, 20),
        (7950, 21),
        (10200, 27),
        (12200, 32),
    ];
    const WB: [(u32, usize); 9] = [
        (6600, 18),
        (8850, 24),
        (12650, 33),
        (14250, 37),
        (15850, 41),
        (18250, 47),
        (19850, 51),
        (23050, 59),
        (23850, 61),
    ];
    if let Some(&primero) = b.get(cabecera) {
        let tipo = usize::from((primero >> 3) & 0x0F);
        let tabla: &[(u32, usize)] = if wb { &WB } else { &NB };
        if let Some(&(bps, bytes)) = tabla.get(tipo) {
            p.bitrate_kbps = Some(bps / 1000);
            if cab.total > cabecera as u64 {
                info.duracion_segundos =
                    Some((cab.total - cabecera as u64) as f64 / bytes as f64 * 0.020);
                info.duracion_estimada = true;
                info.notas.push(
                    "duración estimada suponiendo cuadros como el primero (20 ms cada uno)".into(),
                );
            }
        }
    }
    info.pistas.push(p);
    info
}

// ------------------------------------------------------------------
// Vídeo en contenedores clásicos: cabeceras propias acotadas.
// ------------------------------------------------------------------

fn fourcc_texto(id: &[u8]) -> String {
    id.iter()
        .map(|c| {
            if c.is_ascii_graphic() || *c == b' ' {
                char::from(*c)
            } else {
                '·'
            }
        })
        .collect()
}

fn nombre_fourcc_video(id: &[u8]) -> Option<&'static str> {
    Some(match id {
        b"H264" | b"h264" | b"X264" | b"AVC1" | b"avc1" => "H.264",
        b"H265" | b"HEVC" | b"hevc" => "H.265/HEVC",
        b"XVID" | b"xvid" => "Xvid (MPEG-4)",
        b"DIVX" | b"DX50" | b"divx" => "DivX (MPEG-4)",
        b"FMP4" | b"MP4V" | b"mp4v" => "MPEG-4 vídeo",
        b"MJPG" | b"mjpg" | b"JPEG" => "Motion JPEG",
        b"MP42" | b"MP43" => "Microsoft MPEG-4",
        b"WMV1" => "WMV7",
        b"WMV2" => "WMV8",
        b"WMV3" => "WMV9",
        b"WVC1" => "VC-1",
        b"VP60" | b"VP61" | b"VP62" => "VP6",
        b"VP80" => "VP8",
        b"VP90" => "VP9",
        b"AV01" => "AV1",
        b"dvsd" | b"DVSD" | b"dvcp" | b"DVCP" => "DV",
        b"LAGS" => "Lagarith sin pérdida",
        b"HFYU" | b"FFVH" => "HuffYUV sin pérdida",
        b"UTVideo" | b"ULRA" | b"ULRG" => "Ut Video sin pérdida",
        b"CVID" => "Cinepak",
        b"IV31" | b"IV32" => "Indeo",
        b"MSVC" | b"CRAM" => "Microsoft Video 1",
        b"MPG1" | b"MPG2" | b"MPEG" => "MPEG vídeo",
        b"FLV1" => "Sorenson Spark",
        b"TSCC" => "TechSmith",
        b"QPEG" => "QPEG",
        _ => return None,
    })
}

fn nombre_formato_audio_wav(tag: u16) -> Option<&'static str> {
    Some(match tag {
        0x0001 => "PCM lineal",
        0x0003 => "PCM en coma flotante",
        0x0006 => "A-law (G.711)",
        0x0007 => "µ-law (G.711)",
        0x0011 => "IMA ADPCM",
        0x0055 => "MP3",
        0x00FF => "AAC",
        0x0161 => "WMA",
        0x0162 => "WMA Pro",
        0x0163 => "WMA sin pérdida",
        0x2000 => "Dolby Digital (AC-3)",
        0x2001 => "DTS",
        0xFFFE => "PCM extensible",
        _ => return None,
    })
}

fn reconocer_avi(b: &[u8]) -> InfoReconocida {
    let mut info = InfoReconocida::nueva("vídeo AVI", "avi", Familia::Video, Some(Kind::Avi));
    // Paseo RIFF acotado: LIST hdrl > avih + LIST strl (strh/strf).
    let (mut usec_cuadro, mut cuadros_totales) = (0u32, 0u32);
    let mut pistas: Vec<PistaReconocida> = Vec::new();
    #[allow(clippy::too_many_arguments)] // estado del paseo RIFF, local
    fn pasear(
        b: &[u8],
        inicio: usize,
        fin: usize,
        profundidad: usize,
        usec: &mut u32,
        cuadros: &mut u32,
        pistas: &mut Vec<PistaReconocida>,
        pista_actual: &mut Option<usize>,
    ) {
        let mut pos = inicio;
        while pos + 8 <= fin.min(b.len()) && profundidad <= 4 {
            let id = &b[pos..pos + 4];
            let size = le32(b, pos + 4).unwrap_or(0) as usize;
            let cuerpo = pos + 8;
            let cuerpo_fin = (cuerpo + size).min(b.len());
            match id {
                b"LIST" if cuerpo + 4 <= b.len() => {
                    let tipo = &b[cuerpo..cuerpo + 4];
                    if tipo == b"strl" {
                        *pista_actual = None;
                    }
                    if matches!(tipo, b"hdrl" | b"strl" | b"odml") {
                        pasear(
                            b,
                            cuerpo + 4,
                            cuerpo_fin,
                            profundidad + 1,
                            usec,
                            cuadros,
                            pistas,
                            pista_actual,
                        );
                    }
                }
                b"avih" => {
                    *usec = le32(b, cuerpo).unwrap_or(0);
                    *cuadros = le32(b, cuerpo + 16).unwrap_or(0);
                }
                b"strh" if cuerpo + 48 <= b.len() => {
                    let tipo = &b[cuerpo..cuerpo + 4];
                    let handler = &b[cuerpo + 4..cuerpo + 8];
                    let escala = le32(b, cuerpo + 20).unwrap_or(0);
                    let ritmo = le32(b, cuerpo + 24).unwrap_or(0);
                    let largo = le32(b, cuerpo + 32).unwrap_or(0);
                    let (tipo_pista, codec) = match tipo {
                        b"vids" => (
                            TipoPista::Video,
                            nombre_fourcc_video(handler)
                                .map(str::to_string)
                                .unwrap_or_else(|| {
                                    format!("vídeo AVI «{}»", fourcc_texto(handler))
                                }),
                        ),
                        b"auds" => (TipoPista::Audio, "audio AVI".to_string()),
                        b"txts" => (TipoPista::Otra, "subtítulos AVI".to_string()),
                        _ => (
                            TipoPista::Otra,
                            format!("pista AVI «{}»", fourcc_texto(tipo)),
                        ),
                    };
                    let mut p =
                        PistaReconocida::nueva(tipo_pista, codec.clone(), estado_codec(&codec));
                    if escala > 0 && ritmo > 0 && tipo_pista == TipoPista::Video {
                        p.detalle =
                            Some(format!("{ritmo}/{escala} fps, {largo} cuadros declarados"));
                    }
                    pistas.push(p);
                    *pista_actual = Some(pistas.len() - 1);
                }
                b"strf" => {
                    if let Some(&i) = pista_actual.as_ref()
                        && let Some(p) = pistas.get_mut(i)
                    {
                        match p.tipo {
                            TipoPista::Video if cuerpo + 40 <= b.len() => {
                                p.ancho = le32(b, cuerpo + 4).map(|v| (v as i32).unsigned_abs());
                                p.alto = le32(b, cuerpo + 8).map(|v| (v as i32).unsigned_abs());
                                p.bits = le16(b, cuerpo + 14);
                                let comp = &b[cuerpo + 16..cuerpo + 20];
                                if let Some(nombre) = nombre_fourcc_video(comp) {
                                    p.codec = nombre.into();
                                    p.estado = estado_codec(nombre);
                                } else if comp != [0, 0, 0, 0] {
                                    p.codec = format!("vídeo AVI «{}»", fourcc_texto(comp));
                                    p.estado = EstadoPista::reconocido(
                                        format!(
                                            "AVI reconocido con códec de vídeo «{}» en la cabecera strf; fuera de la tabla medida",
                                            fourcc_texto(comp)
                                        ),
                                        ruta_codec(&p.codec.clone()),
                                    );
                                } else {
                                    p.codec = "vídeo AVI sin comprimir".into();
                                    p.estado = estado_codec("vídeo AVI sin comprimir");
                                }
                            }
                            TipoPista::Audio if cuerpo + 18 <= b.len() => {
                                let tag = le16(b, cuerpo).unwrap_or(0);
                                p.canales = le16(b, cuerpo + 2);
                                p.frecuencia_hz = le32(b, cuerpo + 4);
                                p.bits = le16(b, cuerpo + 14);
                                let codec = nombre_formato_audio_wav(tag)
                                    .map(str::to_string)
                                    .unwrap_or_else(|| format!("audio AVI formato 0x{tag:04X}"));
                                p.estado = estado_codec(&codec);
                                p.codec = codec;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            if size == 0 {
                break;
            }
            pos = cuerpo + size + (size % 2);
        }
    }
    let mut actual = None;
    pasear(
        b,
        12,
        b.len(),
        0,
        &mut usec_cuadro,
        &mut cuadros_totales,
        &mut pistas,
        &mut actual,
    );
    if usec_cuadro > 0 && cuadros_totales > 0 {
        info.duracion_segundos =
            Some(f64::from(cuadros_totales) * f64::from(usec_cuadro) / 1_000_000.0);
    }
    if pistas.is_empty() {
        info.pistas_completas = false;
        info.notas.push(
            "sin cabecera de pistas (hdrl/strl) en lo leído; el contenedor AVI sí está identificado"
                .into(),
        );
        pistas.push(PistaReconocida::nueva(
            TipoPista::Video,
            "vídeo AVI",
            EstadoPista::reconocido(
                "AVI reconocido por firma RIFF/AVI; sin pistas legibles en la cabecera acotada",
                "demux AVI propio completo; mientras tanto, excepción declarada de compatibilidad",
            ),
        ));
    }
    info.pistas = pistas;
    info
}

fn reconocer_flv(b: &[u8]) -> InfoReconocida {
    let mut info =
        InfoReconocida::nueva("vídeo Flash (FLV)", "flv", Familia::Video, Some(Kind::Flv));
    let banderas = b.get(4).copied().unwrap_or(0);
    let offset = be32(b, 5).unwrap_or(9) as usize;
    let (mut video, mut audio) = (None::<PistaReconocida>, None::<PistaReconocida>);
    let mut pos = offset;
    let mut ultimo_ms = 0u32;
    for _ in 0..4096 {
        // PreviousTagSize(4) + cabecera de etiqueta(11)
        let Some(&tipo) = b.get(pos + 4) else { break };
        let size = (usize::from(b.get(pos + 5).copied().unwrap_or(0)) << 16)
            | (usize::from(b.get(pos + 6).copied().unwrap_or(0)) << 8)
            | usize::from(b.get(pos + 7).copied().unwrap_or(0));
        let ts = (u32::from(b.get(pos + 8).copied().unwrap_or(0)) << 16)
            | (u32::from(b.get(pos + 9).copied().unwrap_or(0)) << 8)
            | u32::from(b.get(pos + 10).copied().unwrap_or(0))
            | (u32::from(b.get(pos + 11).copied().unwrap_or(0)) << 24);
        ultimo_ms = ultimo_ms.max(ts);
        let datos = pos + 15;
        match tipo {
            9 if video.is_none() => {
                let codec_id = b.get(datos).copied().unwrap_or(0) & 0x0F;
                let codec = match codec_id {
                    2 => "Sorenson Spark",
                    3 => "vídeo de pantalla Flash",
                    4 => "VP6",
                    5 => "VP6 con alfa",
                    6 => "vídeo de pantalla Flash v2",
                    7 => "H.264 (AVC en FLV)",
                    12 => "H.265/HEVC en FLV",
                    _ => "vídeo FLV",
                };
                video = Some(PistaReconocida::nueva(
                    TipoPista::Video,
                    codec,
                    EstadoPista::reconocido(
                        format!(
                            "{codec} reconocido en contenedor FLV; el demux propio aún no lee FLV"
                        ),
                        "demux FLV propio y decodificador del códec; mientras tanto, excepción declarada de compatibilidad",
                    ),
                ));
            }
            8 if audio.is_none() => {
                let cab = b.get(datos).copied().unwrap_or(0);
                let formato = cab >> 4;
                let codec = match formato {
                    0 => "PCM lineal (FLV)",
                    1 => "ADPCM (FLV)",
                    2 => "MP3",
                    7 => "A-law (G.711)",
                    8 => "µ-law (G.711)",
                    10 => "AAC",
                    11 => "Speex",
                    _ => "audio FLV",
                };
                let mut p = PistaReconocida::nueva(
                    TipoPista::Audio,
                    codec,
                    EstadoPista::reconocido(
                        format!(
                            "{codec} reconocido en contenedor FLV; el demux propio aún no lee FLV"
                        ),
                        "demux FLV propio y decodificador del códec; mientras tanto, excepción declarada de compatibilidad",
                    ),
                );
                p.frecuencia_hz = Some(match (cab >> 2) & 0b11 {
                    0 => 5_512,
                    1 => 11_025,
                    2 => 22_050,
                    _ => 44_100,
                });
                p.canales = Some(if cab & 1 == 1 { 2 } else { 1 });
                audio = Some(p);
            }
            _ => {}
        }
        if video.is_some() && audio.is_some() {
            break;
        }
        if size == 0 && tipo == 0 {
            break;
        }
        pos = datos + size;
        if pos >= b.len() {
            break;
        }
    }
    if video.is_none() && banderas & 1 != 0 {
        video = Some(PistaReconocida::nueva(
            TipoPista::Video,
            "vídeo FLV",
            estado_codec("vídeo FLV"),
        ));
    }
    if audio.is_none() && banderas & 4 != 0 {
        audio = Some(PistaReconocida::nueva(
            TipoPista::Audio,
            "audio FLV",
            estado_codec("audio FLV"),
        ));
    }
    if let Some(v) = video {
        info.pistas.push(v);
    }
    if let Some(a) = audio {
        info.pistas.push(a);
    }
    if info.pistas.is_empty() {
        info.pistas.push(PistaReconocida::nueva(
            TipoPista::Video,
            "vídeo FLV",
            estado_codec("vídeo FLV"),
        ));
    }
    info.notas
        .push("FLV no declara duración en cabecera sin metadatos; no se inventa".into());
    let _ = ultimo_ms;
    info
}

fn reconocer_mpeg_ps(b: &[u8]) -> InfoReconocida {
    let mut info = InfoReconocida::nueva(
        "vídeo MPEG (flujo de programa, DVD/VOB)",
        "mpeg-ps",
        Familia::Video,
        Some(Kind::MpegPs),
    );
    let (mut ancho, mut alto, mut fps) = (None, None, None);
    let (mut hay_video, mut hay_audio, mut hay_privado) = (false, false, false);
    let mut i = 0usize;
    while i + 4 <= b.len() {
        if b[i..i + 3] == [0, 0, 1] {
            match b[i + 3] {
                // Cabecera de secuencia: ancho12 alto12 aspecto4 fps4
                0xB3 if i + 8 <= b.len() => {
                    ancho = Some((u32::from(b[i + 4]) << 4) | u32::from(b[i + 5] >> 4));
                    alto = Some((u32::from(b[i + 5] & 0x0F) << 8) | u32::from(b[i + 6]));
                    fps = Some(match b[i + 7] & 0x0F {
                        1 => "24000/1001",
                        2 => "24",
                        3 => "25",
                        4 => "30000/1001",
                        5 => "30",
                        6 => "50",
                        7 => "60000/1001",
                        8 => "60",
                        _ => "?",
                    });
                }
                0xE0..=0xEF => hay_video = true,
                0xC0..=0xDF => hay_audio = true,
                0xBD => hay_privado = true,
                _ => {}
            }
            i += 4;
        } else {
            i += 1;
        }
    }
    let mut v = PistaReconocida::nueva(
        TipoPista::Video,
        "MPEG-1/2 vídeo",
        EstadoPista::reconocido(
            "MPEG vídeo reconocido en flujo de programa; el demux propio aún no lee MPEG-PS/VOB (el MPEG-2 de MXF sí entra por cámara)",
            "demux MPEG-PS propio reutilizando el decodificador MPEG-2 medido; mientras tanto, excepción declarada de compatibilidad",
        ),
    );
    v.ancho = ancho.filter(|x| *x > 0);
    v.alto = alto.filter(|x| *x > 0);
    if let Some(f) = fps.filter(|f| *f != "?") {
        v.detalle = Some(format!("{f} fps declarados en la secuencia"));
    }
    if !hay_video && ancho.is_none() {
        v.detalle = Some(
            "sin cabecera de secuencia en lo leído; el flujo de programa sí está identificado"
                .into(),
        );
    }
    info.pistas.push(v);
    if hay_audio {
        info.pistas.push(PistaReconocida::nueva(
            TipoPista::Audio,
            "MP2 (MPEG capa II)",
            estado_codec("MP2"),
        ));
    }
    if hay_privado {
        info.pistas.push(PistaReconocida::nueva(
            TipoPista::Audio,
            "audio privado MPEG-PS (AC-3/DTS en DVD)",
            EstadoPista::reconocido(
                "pista privada MPEG-PS reconocida (en DVD suele ser AC-3 o DTS); el subflujo exacto vive dentro del paquete",
                "demux MPEG-PS propio con lectura de subflujo; mientras tanto, excepción declarada de compatibilidad",
            ),
        ));
    }
    info
}

fn nombre_stream_type_ts(t: u8) -> Option<(TipoPista, &'static str)> {
    Some(match t {
        0x01 => (TipoPista::Video, "MPEG-1 vídeo"),
        0x02 => (TipoPista::Video, "MPEG-2 vídeo"),
        0x10 => (TipoPista::Video, "MPEG-4 vídeo"),
        0x1B => (TipoPista::Video, "H.264"),
        0x24 => (TipoPista::Video, "H.265/HEVC"),
        0x42 => (TipoPista::Video, "AVS vídeo"),
        0xD1 => (TipoPista::Video, "Dirac"),
        0xEA => (TipoPista::Video, "VC-1"),
        0x03 => (TipoPista::Audio, "MP1 (MPEG capa I)"),
        0x04 => (TipoPista::Audio, "MP2 (MPEG capa II)"),
        0x0F => (TipoPista::Audio, "AAC (ADTS)"),
        0x11 => (TipoPista::Audio, "AAC (LATM)"),
        0x81 => (TipoPista::Audio, "Dolby Digital (AC-3)"),
        0x87 => (TipoPista::Audio, "Dolby Digital Plus (E-AC-3)"),
        0x8A => (TipoPista::Audio, "DTS"),
        0x06 => (
            TipoPista::Otra,
            "pista privada (subtítulos/AC-3 según descriptor)",
        ),
        0x05 => (TipoPista::Otra, "sección privada"),
        0x86 => (TipoPista::Otra, "señalización SCTE-35"),
        _ => return None,
    })
}

fn reconocer_mpeg_ts(b: &[u8]) -> InfoReconocida {
    let mut info = InfoReconocida::nueva(
        "vídeo MPEG-TS (grabación de TV/cámara)",
        "mpeg-ts",
        Familia::Video,
        Some(Kind::MpegTs),
    );
    // PAT (PID 0) -> PID de PMT -> stream_type por pista. Acotado a
    // la cabeza leída (1365 paquetes de 188 en 256 KiB).
    let mut pmt_pids: Vec<u16> = Vec::new();
    let mut pistas: Vec<PistaReconocida> = Vec::new();
    let paquetes = b.len() / 188;
    for n in 0..paquetes {
        let pkt = &b[n * 188..(n + 1) * 188];
        if pkt[0] != 0x47 {
            continue;
        }
        let pusi = pkt[1] & 0x40 != 0;
        let pid = (u16::from(pkt[1] & 0x1F) << 8) | u16::from(pkt[2]);
        let adaptacion = (pkt[3] >> 4) & 0b11;
        let mut pos = 4usize;
        if adaptacion == 0 || adaptacion == 2 {
            continue; // sin carga útil
        }
        if adaptacion == 3 {
            pos += 1 + usize::from(pkt[4]);
            if pos >= 188 {
                continue;
            }
        }
        if !pusi {
            continue;
        }
        let puntero = usize::from(pkt[pos]);
        pos += 1 + puntero;
        if pos >= 188 {
            continue;
        }
        let seccion = &pkt[pos..];
        if pid == 0 && seccion.first() == Some(&0x00) {
            // PAT: cabecera 8, entradas de 4 hasta el CRC.
            if let Some(len) = seccion
                .get(1..3)
                .map(|s| ((usize::from(s[0] & 0x0F)) << 8) | usize::from(s[1]))
            {
                let fin = (3 + len).min(seccion.len()).saturating_sub(4);
                let mut e = 8usize;
                while e + 4 <= fin {
                    let programa = be16(seccion, e).unwrap_or(0);
                    let pid_pmt =
                        (u16::from(seccion[e + 2] & 0x1F) << 8) | u16::from(seccion[e + 3]);
                    if programa != 0 && !pmt_pids.contains(&pid_pmt) {
                        pmt_pids.push(pid_pmt);
                    }
                    e += 4;
                }
            }
        } else if pmt_pids.contains(&pid) && seccion.first() == Some(&0x02) {
            // PMT: cabecera 12 + info de programa + entradas.
            if seccion.len() < 12 {
                continue;
            }
            let len = ((usize::from(seccion[1] & 0x0F)) << 8) | usize::from(seccion[2]);
            let fin = (3 + len).min(seccion.len()).saturating_sub(4);
            let info_programa = ((usize::from(seccion[10] & 0x0F)) << 8) | usize::from(seccion[11]);
            let mut e = 12 + info_programa;
            while e + 5 <= fin {
                let tipo = seccion[e];
                let pid_es = (u16::from(seccion[e + 1] & 0x1F) << 8) | u16::from(seccion[e + 2]);
                let info_es =
                    ((usize::from(seccion[e + 3] & 0x0F)) << 8) | usize::from(seccion[e + 4]);
                let (tipo_pista, codec) = nombre_stream_type_ts(tipo)
                    .map(|(t, c)| (t, c.to_string()))
                    .unwrap_or_else(|| (TipoPista::Otra, format!("flujo TS tipo 0x{tipo:02X}")));
                if !pistas.iter().any(|p: &PistaReconocida| {
                    p.detalle.as_deref() == Some(&format!("PID {pid_es}"))
                }) {
                    let mut p = PistaReconocida::nueva(
                        tipo_pista,
                        codec.clone(),
                        EstadoPista::reconocido(
                            format!(
                                "{codec} reconocido en MPEG-TS por la tabla PMT; el demux propio aún no lee TS"
                            ),
                            "demux MPEG-TS propio reutilizando los decodificadores medidos; mientras tanto, excepción declarada de compatibilidad",
                        ),
                    );
                    p.detalle = Some(format!("PID {pid_es}"));
                    pistas.push(p);
                }
                e += 5 + info_es;
            }
        }
        if !pistas.is_empty() && n > 200 {
            break;
        }
    }
    if pistas.is_empty() {
        info.pistas_completas = false;
        info.notas.push(
            "sin tabla PAT/PMT en los paquetes leídos; el flujo TS sí está identificado por sincronía"
                .into(),
        );
        pistas.push(PistaReconocida::nueva(
            TipoPista::Video,
            "vídeo MPEG-TS",
            EstadoPista::reconocido(
                "MPEG-TS reconocido por sincronía de paquetes de 188 bytes; sin PMT en la cabecera acotada para nombrar códecs",
                "demux MPEG-TS propio; mientras tanto, excepción declarada de compatibilidad",
            ),
        ));
    }
    info.pistas = pistas;
    info.notas
        .push("TS no declara duración en cabecera; no se inventa".into());
    info
}

// ------------------------------------------------------------------
// Firmas propias que el sniff no cubre.
// ------------------------------------------------------------------

fn reconocer_firmas_propias(cab: &Cabecera) -> Option<InfoReconocida> {
    let b = &cab.datos;
    if b.starts_with(&[
        0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE,
        0x6C,
    ]) {
        return Some(reconocer_asf(b));
    }
    if b.starts_with(b".RMF") {
        let mut info = InfoReconocida::nueva("vídeo RealMedia", "rm", Familia::Video, None);
        info.pistas.push(PistaReconocida::nueva(
            TipoPista::Video,
            "RealVideo/RealAudio",
            estado_codec("RealVideo/RealAudio"),
        ));
        info.notas
            .push(format!("cabecera .RMF versión {}", be16(b, 4).unwrap_or(0)));
        return Some(info);
    }
    if b.starts_with(b"caff") {
        return Some(reconocer_caf(b));
    }
    if b.starts_with(b".snd") {
        return Some(reconocer_au(cab));
    }
    if b.starts_with(b"RF64") && b.get(8..12) == Some(b"WAVE".as_slice()) {
        // WAV grande: misma lectura fmt que WAV, sin perfil nativo.
        let mut info =
            InfoReconocida::nueva("audio WAV grande (RF64)", "rf64", Familia::Audio, None);
        let mut p = PistaReconocida::nueva(
            TipoPista::Audio,
            "PCM lineal (RF64)",
            EstadoPista::reconocido(
                "RF64 reconocido (WAV de más de 4 GB); el perfil nativo aún no lee su bloque ds64",
                "bloque ds64 en el lector WAV propio; mientras tanto, excepción declarada de compatibilidad",
            ),
        );
        let mut pos = 12usize;
        while pos + 8 <= b.len() {
            let size = le32(b, pos + 4).unwrap_or(0) as usize;
            if &b[pos..pos + 4] == b"fmt " {
                p.canales = le16(b, pos + 10);
                p.frecuencia_hz = le32(b, pos + 12);
                p.bits = le16(b, pos + 22);
                break;
            }
            if size == 0 {
                break;
            }
            pos += 8 + size + (size % 2);
        }
        info.pistas.push(p);
        return Some(info);
    }
    // Flujo elemental Annex B: primer NAL SPS (H.264) o VPS (HEVC).
    if b.starts_with(&[0, 0, 0, 1]) || b.starts_with(&[0, 0, 1]) {
        let at = if b.starts_with(&[0, 0, 0, 1]) { 4 } else { 3 };
        if let Some(&nal) = b.get(at) {
            if nal & 0x1F == 7 && nal & 0x80 == 0 {
                let mut info = InfoReconocida::nueva(
                    "vídeo H.264 en flujo elemental (sin contenedor)",
                    "h264",
                    Familia::Video,
                    None,
                );
                info.pistas.push(PistaReconocida::nueva(
                    TipoPista::Video,
                    "H.264",
                    EstadoPista::reconocido(
                        "H.264 Annex B reconocido por su SPS inicial; sin contenedor no hay duración ni sonido declarados, y el demux propio entra hoy por MP4/MOV/MKV/MXF",
                        "entrada Annex B al decodificador H.264 medido; mientras tanto, excepción declarada de compatibilidad",
                    ),
                ));
                return Some(info);
            }
            if (nal >> 1) & 0x3F == 32 {
                let mut info = InfoReconocida::nueva(
                    "vídeo H.265/HEVC en flujo elemental (sin contenedor)",
                    "h265",
                    Familia::Video,
                    None,
                );
                info.pistas.push(PistaReconocida::nueva(
                    TipoPista::Video,
                    "H.265/HEVC",
                    EstadoPista::reconocido(
                        "H.265/HEVC Annex B reconocido por su VPS inicial; sin contenedor no hay duración ni sonido declarados, y el demux propio entra hoy por MP4/MOV/MKV/MXF",
                        "entrada Annex B al decodificador HEVC medido; mientras tanto, excepción declarada de compatibilidad",
                    ),
                ));
                return Some(info);
            }
        }
    }
    None
}

fn reconocer_asf(b: &[u8]) -> InfoReconocida {
    const FILE_PROPS: [u8; 16] = [
        0xA1, 0xDC, 0xAB, 0x8C, 0x47, 0xA9, 0xCF, 0x11, 0x8E, 0xE4, 0x00, 0xC0, 0x0C, 0x20, 0x53,
        0x65,
    ];
    const STREAM_PROPS: [u8; 16] = [
        0x91, 0x07, 0xDC, 0xB7, 0xB7, 0xA9, 0xCF, 0x11, 0x8E, 0xE6, 0x00, 0xC0, 0x0C, 0x20, 0x53,
        0x65,
    ];
    const AUDIO_MEDIA: [u8; 16] = [
        0x40, 0x9E, 0x69, 0xF8, 0x4D, 0x5B, 0xCF, 0x11, 0xA8, 0xFD, 0x00, 0x80, 0x5F, 0x5C, 0x44,
        0x2B,
    ];
    const VIDEO_MEDIA: [u8; 16] = [
        0xC0, 0xEF, 0x19, 0xBC, 0x4D, 0x5B, 0xCF, 0x11, 0xA8, 0xFD, 0x00, 0x80, 0x5F, 0x5C, 0x44,
        0x2B,
    ];
    let mut info = InfoReconocida::nueva("vídeo/audio ASF (WMV/WMA)", "asf", Familia::Video, None);
    let objetos = le32(b, 24).unwrap_or(0);
    let mut pos = 30usize;
    for _ in 0..objetos.min(256) {
        let Some(guid) = b.get(pos..pos + 16) else {
            break;
        };
        let Some(size) = le64(b, pos + 16).map(|v| v as usize) else {
            break;
        };
        if size < 24 {
            break;
        }
        let cuerpo = pos + 24;
        if guid == FILE_PROPS {
            // play duration en unidades de 100 ns, tras preroll.
            if let Some(dur) = le64(b, cuerpo + 40) {
                let preroll_ms = le64(b, cuerpo + 56).unwrap_or(0);
                let segundos = dur as f64 / 10_000_000.0 - preroll_ms as f64 / 1000.0;
                if segundos > 0.0 {
                    info.duracion_segundos = Some(segundos);
                }
            }
        } else if guid == STREAM_PROPS {
            let tipo = b.get(cuerpo..cuerpo + 16).unwrap_or_default();
            let especifico = cuerpo + 54; // GUIDs(32)+tamaños(8+4)+flags(4)+reservado(4)+…
            if tipo == AUDIO_MEDIA {
                let tag = le16(b, especifico).unwrap_or(0);
                let codec = nombre_formato_audio_wav(tag)
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("audio ASF formato 0x{tag:04X}"));
                let mut p = PistaReconocida::nueva(
                    TipoPista::Audio,
                    codec.clone(),
                    EstadoPista::reconocido(
                        format!(
                            "{codec} reconocido en contenedor ASF; el demux propio aún no lee ASF/WMV/WMA"
                        ),
                        "demux ASF propio y decodificador del códec; mientras tanto, excepción declarada de compatibilidad",
                    ),
                );
                p.canales = le16(b, especifico + 2);
                p.frecuencia_hz = le32(b, especifico + 4);
                p.bits = le16(b, especifico + 14);
                info.pistas.push(p);
            } else if tipo == VIDEO_MEDIA {
                let ancho = le32(b, especifico);
                let alto = le32(b, especifico + 4);
                // BITMAPINFOHEADER tras ancho/alto/reservado/tamaño formato.
                let comp_at = especifico + 13 + 16;
                let comp = b.get(comp_at..comp_at + 4).unwrap_or_default();
                let codec = nombre_fourcc_video(comp)
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("vídeo ASF «{}»", fourcc_texto(comp)));
                let mut p = PistaReconocida::nueva(
                    TipoPista::Video,
                    codec.clone(),
                    EstadoPista::reconocido(
                        format!(
                            "{codec} reconocido en contenedor ASF; el demux propio aún no lee ASF/WMV/WMA"
                        ),
                        "demux ASF propio y decodificador del códec; mientras tanto, excepción declarada de compatibilidad",
                    ),
                );
                p.ancho = ancho;
                p.alto = alto;
                info.pistas.push(p);
            }
        }
        pos += size;
        if pos >= b.len() {
            break;
        }
    }
    if info.tiene_audio() && !info.tiene_video() {
        info.familia = Familia::Audio;
        info.contenedor = "audio WMA (ASF)".into();
    }
    if info.pistas.is_empty() {
        info.pistas_completas = false;
        info.pistas.push(PistaReconocida::nueva(
            TipoPista::Video,
            "ASF (WMV/WMA)",
            EstadoPista::reconocido(
                "ASF reconocido por su GUID de cabecera; sin objetos de pista en lo leído",
                "demux ASF propio; mientras tanto, excepción declarada de compatibilidad",
            ),
        ));
    }
    info
}

fn reconocer_caf(b: &[u8]) -> InfoReconocida {
    let mut info = InfoReconocida::nueva("audio CAF de Apple", "caf", Familia::Audio, None);
    let mut p = PistaReconocida::nueva(TipoPista::Audio, "audio CAF", estado_codec("audio CAF"));
    let mut pos = 8usize;
    let mut bytes_datos = None;
    let mut bytes_cuadro = 0u32;
    while pos + 12 <= b.len() {
        let id = &b[pos..pos + 4];
        let size = be32(b, pos + 4)
            .map(|hi| (i64::from(hi as i32) << 32) | i64::from(be32(b, pos + 8).unwrap_or(0)));
        let cuerpo = pos + 12;
        match id {
            b"desc" if cuerpo + 32 <= b.len() => {
                let rate = f64::from_be_bytes(b[cuerpo..cuerpo + 8].try_into().unwrap());
                let formato = &b[cuerpo + 8..cuerpo + 12];
                let codec = match formato {
                    b"lpcm" => "PCM lineal (CAF)",
                    b"aac " => "AAC (CAF)",
                    b"alac" => "Apple Lossless (ALAC)",
                    b"opus" => "Opus (CAF)",
                    b"flac" => "FLAC (CAF)",
                    b"ima4" => "IMA ADPCM (CAF)",
                    _ => "audio CAF",
                };
                p.codec = codec.into();
                p.estado = estado_codec(codec);
                if rate > 0.0 {
                    p.frecuencia_hz = Some(rate.round() as u32);
                }
                bytes_cuadro = be32(b, cuerpo + 16).unwrap_or(0);
                p.canales = be32(b, cuerpo + 24).map(|v| v as u16);
                p.bits = be32(b, cuerpo + 28).map(|v| v as u16);
            }
            b"data" => {
                bytes_datos = size.filter(|s| *s > 0).map(|s| s as u64);
                break;
            }
            _ => {}
        }
        let Some(size) = size.filter(|s| *s >= 0) else {
            break;
        };
        pos = cuerpo + size as usize;
    }
    if let (Some(datos), Some(rate)) = (bytes_datos, p.frecuencia_hz)
        && bytes_cuadro > 0
        && rate > 0
    {
        info.duracion_segundos = Some(datos as f64 / f64::from(bytes_cuadro) / f64::from(rate));
    }
    info.pistas.push(p);
    info
}

fn reconocer_au(cab: &Cabecera) -> InfoReconocida {
    let b = &cab.datos;
    let mut info = InfoReconocida::nueva("audio AU de Sun/NeXT", "au", Familia::Audio, None);
    let offset = be32(b, 4).unwrap_or(24);
    let datos = be32(b, 8).unwrap_or(0xFFFF_FFFF);
    let codificacion = be32(b, 12).unwrap_or(0);
    let rate = be32(b, 16);
    let canales = be32(b, 20).map(|v| v as u16);
    let (codec, bits) = match codificacion {
        1 => ("µ-law (G.711)", 8),
        2 => ("PCM lineal 8 bits", 8),
        3 => ("PCM lineal 16 bits", 16),
        4 => ("PCM lineal 24 bits", 24),
        5 => ("PCM lineal 32 bits", 32),
        6 => ("PCM flotante 32 bits", 32),
        7 => ("PCM flotante 64 bits", 64),
        27 => ("A-law (G.711)", 8),
        _ => ("audio AU", 0),
    };
    let mut p = PistaReconocida::nueva(TipoPista::Audio, codec, estado_codec(codec));
    p.canales = canales;
    p.frecuencia_hz = rate;
    if bits > 0 {
        p.bits = Some(bits);
    }
    let total_datos = if datos == 0xFFFF_FFFF {
        cab.total.saturating_sub(u64::from(offset))
    } else {
        u64::from(datos)
    };
    if let (Some(r), Some(c)) = (rate, canales) {
        let bytes = u64::from(c) * u64::from(bits.div_ceil(8));
        if r > 0 && bytes > 0 {
            info.duracion_segundos = Some(total_datos as f64 / bytes as f64 / f64::from(r));
        }
    }
    info.pistas.push(p);
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reconocer_bytes(nombre: &str, bytes: &[u8]) -> Result<InfoReconocida, String> {
        let p = std::env::temp_dir().join(format!(
            "reconocimiento-{}-{}-{nombre}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&p, bytes).unwrap();
        let r = reconocer(&p);
        std::fs::remove_file(p).unwrap();
        r
    }
    fn ok(nombre: &str, bytes: &[u8]) -> InfoReconocida {
        reconocer_bytes(nombre, bytes).unwrap_or_else(|e| panic!("{nombre}: {e}"))
    }
    fn pista<'a>(info: &'a InfoReconocida, codec: &str) -> &'a PistaReconocida {
        info.pistas
            .iter()
            .find(|p| p.codec.contains(codec))
            .unwrap_or_else(|| panic!("sin pista {codec} en {:?}", info.pistas))
    }
    fn motivo(p: &PistaReconocida) -> &str {
        match &p.estado {
            EstadoPista::Reconocido { motivo, ruta } => {
                assert!(!ruta.is_empty(), "ruta de cierre vacía");
                motivo
            }
            EstadoPista::DecodificableNativo => panic!("se esperaba reconocido: {p:?}"),
        }
    }

    fn jpeg() -> Vec<u8> {
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 16];
        b.extend(b"JFIF\0");
        b.extend([1, 1, 0, 0, 1, 0, 1, 0, 0]);
        // SOF0: 8 bits, 480x640, 3 componentes
        b.extend([0xFF, 0xC0, 0, 17, 8, 0x01, 0xE0, 0x02, 0x80, 3]);
        b.extend([1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
        b.extend([0xFF, 0xDA, 0, 12, 3, 1, 0, 2, 0x11, 3, 0x11, 0, 0x3F, 0]);
        b
    }
    fn gif() -> Vec<u8> {
        let mut b = b"GIF89a".to_vec();
        b.extend(320u16.to_le_bytes());
        b.extend(240u16.to_le_bytes());
        b.extend([0x70, 0, 0]); // sin paleta global
        for _ in 0..2 {
            b.extend([0x21, 0xF9, 4, 0, 50, 0, 0, 0]); // GCE 50 cs
            b.push(0x2C);
            b.extend([0, 0, 0, 0]);
            b.extend(320u16.to_le_bytes());
            b.extend(240u16.to_le_bytes());
            b.extend([0, 2, 1, 0x44, 0]); // sin paleta local, LZW, subbloque
        }
        b.push(0x3B);
        b
    }
    fn webp_vp8l() -> Vec<u8> {
        let mut chunk = vec![0x2F];
        let v: u32 = (639) | (479 << 14) | (1 << 28); // 640x480 con alfa
        chunk.extend(v.to_le_bytes());
        chunk.extend([0; 8]);
        let mut b = b"RIFF".to_vec();
        b.extend((4 + 8 + chunk.len() as u32).to_le_bytes());
        b.extend(b"WEBPVP8L");
        b.extend((chunk.len() as u32).to_le_bytes());
        b.extend(chunk);
        b
    }
    fn bmp() -> Vec<u8> {
        let mut b = vec![0u8; 54];
        b[0] = b'B';
        b[1] = b'M';
        b[14..18].copy_from_slice(&40u32.to_le_bytes());
        b[18..22].copy_from_slice(&1920i32.to_le_bytes());
        b[22..26].copy_from_slice(&1080i32.to_le_bytes());
        b[26..28].copy_from_slice(&1u16.to_le_bytes());
        b[28..30].copy_from_slice(&24u16.to_le_bytes());
        b
    }
    fn tiff() -> Vec<u8> {
        let mut b = b"II*\0".to_vec();
        b.extend(8u32.to_le_bytes());
        let entradas: [(u16, u16, u32, u32); 5] = [
            (256, 4, 1, 6000),
            (257, 4, 1, 4000),
            (258, 3, 1, 16),
            (259, 3, 1, 5), // LZW
            (277, 3, 1, 3),
        ];
        b.extend((entradas.len() as u16).to_le_bytes());
        for (tag, tipo, cuenta, valor) in entradas {
            b.extend(tag.to_le_bytes());
            b.extend(tipo.to_le_bytes());
            b.extend(cuenta.to_le_bytes());
            b.extend(valor.to_le_bytes());
        }
        b.extend(0u32.to_le_bytes());
        b
    }
    fn exr() -> Vec<u8> {
        let mut b = vec![0x76, 0x2F, 0x31, 0x01, 2, 0, 0, 0];
        let attr = |b: &mut Vec<u8>, nombre: &str, tipo: &str, valor: &[u8]| {
            b.extend(nombre.as_bytes());
            b.push(0);
            b.extend(tipo.as_bytes());
            b.push(0);
            b.extend((valor.len() as i32).to_le_bytes());
            b.extend(valor);
        };
        let mut ventana = Vec::new();
        for v in [0i32, 0, 1919, 1079] {
            ventana.extend(v.to_le_bytes());
        }
        attr(&mut b, "dataWindow", "box2i", &ventana);
        let mut canales = Vec::new();
        for nombre in ["B", "G", "R"] {
            canales.extend(nombre.as_bytes());
            canales.push(0);
            canales.extend(1i32.to_le_bytes()); // half
            canales.extend([0, 0, 0, 0]);
            canales.extend(1i32.to_le_bytes());
            canales.extend(1i32.to_le_bytes());
        }
        canales.push(0);
        attr(&mut b, "channels", "chlist", &canales);
        attr(&mut b, "compression", "compression", &[3]); // ZIP
        attr(&mut b, "chromaticities", "chromaticities", &[0; 32]);
        b.push(0);
        b
    }
    fn iso(marca: &[u8; 4]) -> Vec<u8> {
        let mut b = Vec::new();
        let mut ftyp = marca.to_vec();
        ftyp.extend(0u32.to_be_bytes());
        ftyp.extend(marca);
        ftyp.extend(b"isom");
        b.extend(((ftyp.len() + 8) as u32).to_be_bytes());
        b.extend(b"ftyp");
        b.extend(ftyp);
        b
    }
    fn iso_con_ispe(marca: &[u8; 4]) -> Vec<u8> {
        let mut b = iso(marca);
        b.extend(20u32.to_be_bytes());
        b.extend(b"ispe");
        b.extend(0u32.to_be_bytes());
        b.extend(4032u32.to_be_bytes());
        b.extend(3024u32.to_be_bytes());
        b
    }
    fn mp3() -> Vec<u8> {
        let mut b = b"ID3".to_vec();
        b.extend([4, 0, 0, 0, 0, 0, 10]); // ID3v2.4, 10 bytes de etiqueta
        b.extend([0; 10]);
        // MPEG1 capa III, 128 kb/s, 44,1 kHz, estéreo; relleno de cuadros
        for _ in 0..100 {
            b.extend([0xFF, 0xFB, 0x90, 0x00]);
            b.extend([0; 413]);
        }
        b
    }
    fn aac() -> Vec<u8> {
        let mut b = Vec::new();
        for _ in 0..100 {
            // AAC-LC 48 kHz estéreo, cuadro de 200 bytes
            b.extend([0xFF, 0xF1, 0x4C, 0x80, 25, 0x1F, 0xFC]);
            b.extend([0; 193]);
        }
        b
    }
    fn flac() -> Vec<u8> {
        let mut b = b"fLaC".to_vec();
        b.extend([0x80, 0, 0, 34]); // último bloque, STREAMINFO
        let mut s = [0u8; 34];
        let rate: u32 = 48_000;
        let canales_menos1: u32 = 1;
        let bits_menos1: u32 = 15;
        let total: u64 = 144_000; // 3 s
        let packed: u64 = (u64::from(rate) << 44)
            | (u64::from(canales_menos1) << 41)
            | (u64::from(bits_menos1) << 36)
            | total;
        s[10..18].copy_from_slice(&packed.to_be_bytes());
        b.extend(s);
        b
    }
    fn ogg_pagina(paquete: &[u8]) -> Vec<u8> {
        let mut b = b"OggS".to_vec();
        b.extend([0, 2]); // versión, primera página
        b.extend(0u64.to_le_bytes()); // granule
        b.extend(1u32.to_le_bytes()); // serial
        b.extend(0u32.to_le_bytes()); // secuencia
        b.extend(0u32.to_le_bytes()); // crc (no se verifica al reconocer)
        b.push(1);
        b.push(paquete.len() as u8);
        b.extend(paquete);
        b
    }
    fn opus() -> Vec<u8> {
        let mut p = b"OpusHead".to_vec();
        p.extend([1, 2]); // versión, canales
        p.extend(312u16.to_le_bytes()); // pre-skip
        p.extend(48_000u32.to_le_bytes());
        p.extend([0, 0, 0]);
        ogg_pagina(&p)
    }
    fn vorbis() -> Vec<u8> {
        let mut p = b"\x01vorbis".to_vec();
        p.extend(0u32.to_le_bytes());
        p.push(2);
        p.extend(44_100u32.to_le_bytes());
        p.extend(0i32.to_le_bytes());
        p.extend(128_000i32.to_le_bytes());
        p.extend(0i32.to_le_bytes());
        p.extend([0xB8, 1]);
        ogg_pagina(&p)
    }
    fn theora() -> Vec<u8> {
        let mut p = vec![0x80];
        p.extend(b"theora");
        p.extend([3, 2, 1]);
        p.extend(80u16.to_be_bytes()); // FMBW
        p.extend(45u16.to_be_bytes()); // FMBH
        p.extend([0, 0x05, 0x00]); // PICW 1280
        p.extend([0, 0x02, 0xD0]); // PICH 720
        p.extend([0, 0]);
        p.extend(25u32.to_be_bytes());
        p.extend(1u32.to_be_bytes());
        p.extend([0; 12]);
        ogg_pagina(&p)
    }
    fn aiff() -> Vec<u8> {
        let mut comm = Vec::new();
        comm.extend(2i16.to_be_bytes());
        comm.extend(48_000u32.to_be_bytes());
        comm.extend(16i16.to_be_bytes());
        // 48000 en flotante de 80 bits
        let exponente: u16 = 16383 + 15;
        let mantisa = ((48_000f64 / 32_768.0) * 9_223_372_036_854_775_808.0) as u64;
        comm.extend(exponente.to_be_bytes());
        comm.extend(mantisa.to_be_bytes());
        let mut b = b"FORM".to_vec();
        b.extend((4 + 8 + comm.len() as u32).to_be_bytes());
        b.extend(b"AIFFCOMM");
        b.extend((comm.len() as u32).to_be_bytes());
        b.extend(comm);
        b
    }
    fn avi() -> Vec<u8> {
        fn chunk(id: &[u8; 4], cuerpo: &[u8]) -> Vec<u8> {
            let mut b = id.to_vec();
            b.extend((cuerpo.len() as u32).to_le_bytes());
            b.extend(cuerpo);
            if cuerpo.len() % 2 == 1 {
                b.push(0);
            }
            b
        }
        fn lista(tipo: &[u8; 4], hijos: &[u8]) -> Vec<u8> {
            let mut cuerpo = tipo.to_vec();
            cuerpo.extend(hijos);
            chunk(b"LIST", &cuerpo)
        }
        let mut avih = vec![0u8; 56];
        avih[0..4].copy_from_slice(&40_000u32.to_le_bytes()); // 25 fps
        avih[16..20].copy_from_slice(&250u32.to_le_bytes()); // 10 s
        avih[24..28].copy_from_slice(&2u32.to_le_bytes());
        avih[32..36].copy_from_slice(&640u32.to_le_bytes());
        avih[36..40].copy_from_slice(&360u32.to_le_bytes());
        let mut strh_v = vec![0u8; 64];
        strh_v[0..4].copy_from_slice(b"vids");
        strh_v[4..8].copy_from_slice(b"XVID");
        strh_v[20..24].copy_from_slice(&1u32.to_le_bytes());
        strh_v[24..28].copy_from_slice(&25u32.to_le_bytes());
        strh_v[32..36].copy_from_slice(&250u32.to_le_bytes());
        let mut strf_v = vec![0u8; 40];
        strf_v[0..4].copy_from_slice(&40u32.to_le_bytes());
        strf_v[4..8].copy_from_slice(&640i32.to_le_bytes());
        strf_v[8..12].copy_from_slice(&360i32.to_le_bytes());
        strf_v[12..14].copy_from_slice(&1u16.to_le_bytes());
        strf_v[14..16].copy_from_slice(&24u16.to_le_bytes());
        strf_v[16..20].copy_from_slice(b"XVID");
        let mut strh_a = vec![0u8; 64];
        strh_a[0..4].copy_from_slice(b"auds");
        let mut strf_a = vec![0u8; 18];
        strf_a[0..2].copy_from_slice(&0x55u16.to_le_bytes()); // MP3
        strf_a[2..4].copy_from_slice(&2u16.to_le_bytes());
        strf_a[4..8].copy_from_slice(&48_000u32.to_le_bytes());
        strf_a[14..16].copy_from_slice(&0u16.to_le_bytes());
        let mut hdrl = chunk(b"avih", &avih);
        let mut strl_v = chunk(b"strh", &strh_v);
        strl_v.extend(chunk(b"strf", &strf_v));
        hdrl.extend(lista(b"strl", &strl_v));
        let mut strl_a = chunk(b"strh", &strh_a);
        strl_a.extend(chunk(b"strf", &strf_a));
        hdrl.extend(lista(b"strl", &strl_a));
        let mut b = b"RIFF".to_vec();
        let cuerpo = lista(b"hdrl", &hdrl);
        b.extend((4 + cuerpo.len() as u32).to_le_bytes());
        b.extend(b"AVI ");
        b.extend(cuerpo);
        b
    }
    fn flv() -> Vec<u8> {
        let mut b = b"FLV".to_vec();
        b.extend([1, 5]); // versión, audio+vídeo
        b.extend(9u32.to_be_bytes());
        let etiqueta = |b: &mut Vec<u8>, tipo: u8, datos: &[u8]| {
            b.extend(0u32.to_be_bytes()); // PreviousTagSize
            b.push(tipo);
            b.extend([
                (datos.len() >> 16) as u8,
                (datos.len() >> 8) as u8,
                datos.len() as u8,
            ]);
            b.extend([0, 0, 0, 0]); // timestamp + extendido
            b.extend([0, 0, 0]); // stream id
            b.extend(datos);
        };
        etiqueta(&mut b, 9, &[0x17, 0, 0, 0, 0]); // keyframe AVC
        etiqueta(&mut b, 8, &[0xAF, 0]); // AAC 44,1 kHz estéreo
        b
    }
    fn mpeg_ps() -> Vec<u8> {
        let mut b = vec![0, 0, 1, 0xBA];
        b.extend([0; 10]);
        b.extend([0, 0, 1, 0xB3]);
        // 720x576, aspecto 3, fps código 3 (25)
        b.extend([0x2D, 0x02, 0x40, 0x33, 0xFF, 0xFF, 0xE1, 0x58]);
        b.extend([0, 0, 1, 0xE0, 0, 0]);
        b.extend([0, 0, 1, 0xC0, 0, 0]);
        b.extend([0, 0, 1, 0xBD, 0, 0]);
        b
    }
    fn paquete_ts(pid: u16, pusi: bool, carga: &[u8]) -> Vec<u8> {
        let mut p = vec![0x47u8];
        p.push((if pusi { 0x40 } else { 0 }) | ((pid >> 8) as u8 & 0x1F));
        p.push(pid as u8);
        p.push(0x10);
        if pusi {
            p.push(0); // pointer_field
        }
        p.extend(carga);
        p.resize(188, 0xFF);
        p
    }
    fn mpeg_ts() -> Vec<u8> {
        // PAT: programa 1 -> PMT PID 0x100
        let mut pat = vec![0x00, 0xB0, 13, 0, 1, 0xC1, 0, 0];
        pat.extend([0, 1, 0xE1, 0x00]);
        pat.extend([0; 4]); // CRC
        // PMT: H.264 PID 0x101, AAC PID 0x102, AC-3 PID 0x103
        let mut pmt = vec![0x02, 0xB0, 0, 0, 1, 0xC1, 0, 0, 0xE1, 0x01, 0xF0, 0];
        for (tipo, pid) in [(0x1Bu8, 0x101u16), (0x0F, 0x102), (0x81, 0x103)] {
            pmt.push(tipo);
            pmt.push(0xE0 | ((pid >> 8) as u8 & 0x1F));
            pmt.push(pid as u8);
            pmt.extend([0xF0, 0]);
        }
        pmt[2] = (9 + 15 + 4) as u8; // longitud de sección tras el campo
        pmt.extend([0; 4]);
        let mut b = paquete_ts(0, true, &pat);
        b.extend(paquete_ts(0x100, true, &pmt));
        b.extend(paquete_ts(0x101, false, &[0; 10]));
        b
    }
    fn ebml(doctype: &str, codecs: &[&str]) -> Vec<u8> {
        let mut b = vec![0x1A, 0x45, 0xDF, 0xA3, 0x42, 0x82];
        b.push(0x80 | doctype.len() as u8);
        b.extend(doctype.as_bytes());
        for c in codecs {
            b.extend(c.as_bytes());
            b.push(0);
        }
        b
    }
    fn png(entrelazado: u8) -> Vec<u8> {
        let mut b = vec![137, 80, 78, 71, 13, 10, 26, 10];
        b.extend(13u32.to_be_bytes());
        b.extend(b"IHDR");
        b.extend(800u32.to_be_bytes());
        b.extend(600u32.to_be_bytes());
        b.extend([8, 6, 0, 0, entrelazado]);
        b.extend([0; 4]);
        b
    }
    fn wav_formato(tag: u16, canales: u16, rate: u32, bits: u16) -> Vec<u8> {
        let mut fmt = Vec::new();
        fmt.extend(tag.to_le_bytes());
        fmt.extend(canales.to_le_bytes());
        fmt.extend(rate.to_le_bytes());
        fmt.extend((rate * u32::from(canales) * u32::from(bits / 8)).to_le_bytes());
        fmt.extend((canales * (bits / 8)).to_le_bytes());
        fmt.extend(bits.to_le_bytes());
        let datos = vec![0u8; rate as usize * canales as usize * (bits / 8) as usize];
        let mut b = b"RIFF".to_vec();
        b.extend((4 + 8 + fmt.len() as u32 + 8 + datos.len() as u32).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend((fmt.len() as u32).to_le_bytes());
        b.extend(fmt);
        b.extend(b"data");
        b.extend((datos.len() as u32).to_le_bytes());
        b.extend(datos);
        b
    }

    #[test]
    fn imagenes_con_geometria_y_motivo_exacto() {
        let info = ok("foto.jpg", &jpeg());
        let p = pista(&info, "JPEG");
        assert_eq!(
            (p.ancho, p.alto, p.canales),
            (Some(640), Some(480), Some(3))
        );
        assert!(p.estado.es_decodificable(), "{p:?}");
        assert!(info.todo_decodificable());

        let info = ok("anim.gif", &gif());
        assert_eq!(info.familia, Familia::Video);
        assert_eq!(info.duracion_segundos, Some(1.0));
        assert_eq!(pista(&info, "GIF").ancho, Some(320));

        let info = ok("foto.webp", &webp_vp8l());
        let p = pista(&info, "VP8L");
        assert_eq!((p.ancho, p.alto), (Some(640), Some(480)));

        let info = ok("foto.bmp", &bmp());
        assert_eq!(pista(&info, "BMP").ancho, Some(1920));

        let info = ok("foto.tif", &tiff());
        let p = pista(&info, "LZW");
        assert_eq!(
            (p.ancho, p.alto, p.bits),
            (Some(6000), Some(4000), Some(16))
        );

        let info = ok("render.exr", &exr());
        let p = pista(&info, "OpenEXR");
        assert_eq!(
            (p.ancho, p.alto, p.canales),
            (Some(1920), Some(1080), Some(3))
        );
        assert!(info.color.is_some());

        let info = ok("foto.heic", &iso_con_ispe(b"heic"));
        assert_eq!(pista(&info, "HEVC").ancho, Some(4032));
        let info = ok("foto.avif", &iso_con_ispe(b"avif"));
        assert!(pista(&info, "AV1").codec.contains("AV1"));

        // PNG normal decodificable; Adam7 reconocido con motivo exacto.
        let info = ok("foto.png", &png(0));
        assert!(info.todo_decodificable());
        let info = ok("foto.png", &png(1));
        assert!(motivo(pista(&info, "PNG")).contains("Adam7"));
    }

    #[test]
    fn audio_con_rate_canales_duracion_y_motivo() {
        let info = ok("musica.mp3", &mp3());
        let p = pista(&info, "MP3");
        assert_eq!(
            (p.frecuencia_hz, p.canales, p.bitrate_kbps),
            (Some(44_100), Some(2), Some(128))
        );
        assert!(info.duracion_estimada && info.duracion_segundos.unwrap() > 2.0);

        let info = ok("voz.aac", &aac());
        let p = pista(&info, "AAC-LC");
        assert_eq!((p.frecuencia_hz, p.canales), (Some(48_000), Some(2)));
        assert!(info.duracion_estimada);

        let info = ok("musica.flac", &flac());
        let p = pista(&info, "FLAC");
        assert_eq!(
            (p.frecuencia_hz, p.canales, p.bits),
            (Some(48_000), Some(2), Some(16))
        );
        assert_eq!(info.duracion_segundos, Some(3.0));
        assert!(!info.duracion_estimada);
        assert!(motivo(p).contains("FLAC"));

        let info = ok("voz.opus", &opus());
        assert_eq!(pista(&info, "Opus").canales, Some(2));
        let info = ok("musica.ogg", &vorbis());
        let p = pista(&info, "Vorbis");
        assert_eq!((p.frecuencia_hz, p.bitrate_kbps), (Some(44_100), Some(128)));

        let info = ok("musica.aiff", &aiff());
        let p = pista(&info, "AIFF");
        assert_eq!((p.frecuencia_hz, p.canales), (Some(48_000), Some(2)));
        assert_eq!(info.duracion_segundos, Some(1.0));

        // WAV flotante y multicanal: decodificables nativos desde
        // C3/C4, con el conform nombrado en el detalle.
        let info = ok("musica.wav", &wav_formato(3, 2, 48_000, 32));
        let p = pista(&info, "flotante");
        assert_eq!(p.estado, EstadoPista::DecodificableNativo);
        assert!(p.detalle.as_deref().unwrap().contains("coma flotante"));
        assert_eq!(info.duracion_segundos, Some(1.0));
        let info = ok("surround.wav", &wav_formato(1, 6, 48_000, 16));
        let p = pista(&info, "PCM");
        assert_eq!(p.estado, EstadoPista::DecodificableNativo);
        assert!(p.detalle.as_deref().unwrap().contains("6 canales"));
    }

    #[test]
    fn video_clasico_con_pistas_nombradas() {
        let info = ok("clip.avi", &avi());
        assert_eq!(pista(&info, "Xvid").ancho, Some(640));
        assert_eq!(pista(&info, "MP3").frecuencia_hz, Some(48_000));
        assert_eq!(info.duracion_segundos, Some(10.0));
        assert!(motivo(pista(&info, "Xvid")).contains("Xvid"));

        let info = ok("clip.flv", &flv());
        assert!(pista(&info, "H.264").codec.contains("FLV"));
        assert_eq!(pista(&info, "AAC").frecuencia_hz, Some(44_100));

        let info = ok("dvd.vob", &mpeg_ps());
        let p = pista(&info, "MPEG-1/2");
        assert_eq!((p.ancho, p.alto), (Some(720), Some(576)));
        assert!(info.tiene_audio());

        let info = ok("tv.ts", &mpeg_ts());
        assert_eq!(info.pistas.len(), 3);
        assert!(pista(&info, "H.264").detalle.as_deref() == Some("PID 257"));
        assert!(pista(&info, "AAC").codec.contains("AAC"));
        assert!(pista(&info, "AC-3").codec.contains("AC-3"));
        assert!(motivo(pista(&info, "H.264")).contains("PMT"));

        let info = ok("clip.ogv", &theora());
        let p = pista(&info, "Theora");
        assert_eq!((p.ancho, p.alto), (Some(1280), Some(720)));

        let info = ok("clip.webm", &ebml("webm", &["V_VP9", "A_OPUS"]));
        assert!(pista(&info, "VP9").codec.contains("VP9"));
        assert!(pista(&info, "Opus").codec.contains("Opus"));
        let info = ok(
            "clip.mkv",
            &ebml("matroska", &["V_MPEG4/ISO/AVC", "A_FLAC"]),
        );
        assert!(pista(&info, "H.264").codec.contains("H.264"));

        // MP4 solo con ftyp: reconocido por firma, motivo exacto.
        let info = ok("camara.mp4", &iso(b"isom"));
        assert!(info.descripcion_editor().contains("MP4"));
        assert!(!info.descripcion_editor().contains("no reconocido"));
    }

    #[test]
    fn firmas_propias_y_no_media_exactos() {
        let info = ok("clip.h264", &[0, 0, 0, 1, 0x67, 0x64, 0, 0x1F]);
        assert!(pista(&info, "H.264").codec.contains("H.264"));
        let info = ok("clip.h265", &[0, 0, 0, 1, 0x40, 0x01]);
        assert!(pista(&info, "HEVC").codec.contains("HEVC"));
        let mut mxf = vec![0u8; 100];
        mxf.extend([
            0x06, 0x0E, 0x2B, 0x34, 0x02, 0x05, 0x01, 0x01, 0x0D, 0x01, 0x02,
        ]);
        let info = ok("camara.mxf", &mxf);
        assert!(info.contenedor.contains("MXF"));
        let info = ok("clip.rm", b".RMF\0\x12\0\0\0\x12");
        assert!(info.contenedor.contains("RealMedia"));

        // Y4M fuera de perfil: reconocido con el motivo del perfil.
        let info = ok("clip.y4m", b"YUV4MPEG2 W320 H240 F25:1 Ip C444\nFRAME\n");
        let p = pista(&info, "YUV");
        assert_eq!(p.ancho, Some(320));
        assert!(motivo(p).contains("fuera del perfil"));

        // No-media y basura: error exacto que nombra lo que es.
        let err = reconocer_bytes("doc.pdf", b"%PDF-1.7\n").unwrap_err();
        assert!(
            err.contains("PDF") && err.contains("no es material"),
            "{err}"
        );
        let err = reconocer_bytes("basura.bin", b"esto no es material en absoluto").unwrap_err();
        assert!(err.contains("sin firma de material conocida"), "{err}");
    }

    #[test]
    fn los_34_kind_de_media_se_reconocen() {
        // Denominador: 14 imagen + 10 audio + 10 vídeo del sniff.
        let psd = {
            let mut b = b"8BPS".to_vec();
            b.extend(1u16.to_be_bytes());
            b.extend([0; 6]);
            b.extend(3u16.to_be_bytes());
            b.extend(1080u32.to_be_bytes());
            b.extend(1920u32.to_be_bytes());
            b.extend(8u16.to_be_bytes());
            b.extend(3u16.to_be_bytes());
            b
        };
        let qoi = {
            let mut b = b"qoif".to_vec();
            b.extend(640u32.to_be_bytes());
            b.extend(480u32.to_be_bytes());
            b.extend([3, 0]);
            b.extend([0; 8]);
            b
        };
        let ico = {
            let mut b = vec![0, 0, 1, 0];
            b.extend(1u16.to_le_bytes());
            b.extend([0, 0, 0, 0]); // 256x256
            b.extend(1u16.to_le_bytes());
            b.extend(32u16.to_le_bytes());
            b.extend(100u32.to_le_bytes());
            b.extend(22u32.to_le_bytes());
            b
        };
        let ora = {
            let mut b = vec![0u8; 30];
            b[0..4].copy_from_slice(b"PK\x03\x04");
            b[18..22].copy_from_slice(&16u32.to_le_bytes());
            b[26..28].copy_from_slice(&8u16.to_le_bytes());
            b.extend(b"mimetype");
            b.extend(b"image/openraster");
            b
        };
        let midi = {
            let mut b = b"MThd".to_vec();
            b.extend(6u32.to_be_bytes());
            b.extend(1u16.to_be_bytes());
            b.extend(4u16.to_be_bytes());
            b.extend(480u16.to_be_bytes());
            b
        };
        let amr = {
            let mut b = b"#!AMR\n".to_vec();
            for _ in 0..50 {
                b.push(0x3C); // tipo 7, 12,2 kb/s, cuadro de 32 bytes
                b.extend([0; 31]);
            }
            b
        };
        let casos: Vec<(&str, Kind, Vec<u8>)> = vec![
            ("png", Kind::Png, png(0)),
            ("jpg", Kind::Jpeg, jpeg()),
            ("gif", Kind::Gif, gif()),
            ("webp", Kind::WebP, webp_vp8l()),
            ("bmp", Kind::Bmp, bmp()),
            ("tif", Kind::Tiff, tiff()),
            ("ico", Kind::Ico, ico),
            ("heic", Kind::Heif, iso_con_ispe(b"heic")),
            ("avif", Kind::Avif, iso_con_ispe(b"avif")),
            ("jxl", Kind::Jxl, iso_con_ispe(b"jxl ")),
            ("psd", Kind::Psd, psd),
            ("qoi", Kind::Qoi, qoi),
            ("exr", Kind::OpenExr, exr()),
            ("ora", Kind::Ora, ora),
            ("mp3", Kind::Mp3, mp3()),
            ("aac", Kind::Aac, aac()),
            ("flac", Kind::Flac, flac()),
            ("wav", Kind::Wav, wav_formato(1, 2, 48_000, 16)),
            ("aiff", Kind::Aiff, aiff()),
            ("ogg", Kind::Ogg, vorbis()),
            ("opus", Kind::Opus, opus()),
            ("m4a", Kind::M4a, iso(b"M4A ")),
            ("mid", Kind::Midi, midi),
            ("amr", Kind::Amr, amr),
            ("mp4", Kind::Mp4, iso(b"isom")),
            ("mov", Kind::QuickTime, iso(b"qt  ")),
            ("3gp", Kind::ThreeGp, iso(b"3gp4")),
            ("webm", Kind::WebM, ebml("webm", &["V_VP8"])),
            ("mkv", Kind::Matroska, ebml("matroska", &["V_VP9"])),
            ("ogv", Kind::OggVideo, theora()),
            ("avi", Kind::Avi, avi()),
            ("flv", Kind::Flv, flv()),
            ("mpg", Kind::MpegPs, mpeg_ps()),
            ("ts", Kind::MpegTs, mpeg_ts()),
        ];
        assert_eq!(casos.len(), 34);
        for (nombre, kind, bytes) in &casos {
            let info = ok(nombre, bytes);
            assert_eq!(info.kind, Some(*kind), "{nombre}");
            assert!(!info.pistas.is_empty(), "{nombre} sin pistas");
            let descripcion = info.descripcion_editor();
            assert!(
                !descripcion.contains("no reconocido"),
                "{nombre}: {descripcion}"
            );
            for p in &info.pistas {
                if let EstadoPista::Reconocido { motivo, ruta } = &p.estado {
                    assert!(!motivo.is_empty() && !ruta.is_empty(), "{nombre}");
                }
            }
        }
    }
}
