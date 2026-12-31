//! Frontera RAW de EdiT (paquete 3).
//!
//! Contrato, en lenguaje de editor y sin backend a la vista:
//!
//! - **RAW foto** (Canon CR2/CR3, Nikon NEF, Sony ARW, Fujifilm RAF,
//!   Panasonic RW2 y DNG): el contenedor lo decodifica `rawler`
//!   (Rust, LGPL-2.1, pin exacto `=0.8.0`) **solo dentro de este
//!   crate**; ningún tipo suyo cruza la frontera. El demosaic
//!   (Bayer Malvar-He-Cutler 5×5, X-Trans ponderado), los niveles
//!   negro/blanco, el balance de blancos, el recorte activo, la
//!   orientación, el QC y el inventario son código propio de EdiT.
//!   Cumplimiento LGPL-2.1: aviso y texto en `third_party/rawler/`,
//!   fuente de rawler identificada por pin y checksum en
//!   `Cargo.lock`, y recompilación con un rawler modificado vía
//!   `[patch.crates-io]` documentada (la vía de reenlace de un
//!   binario Rust estático). LibRaw (LGPL-2.1 o CDDL-1.0 a elegir,
//!   C++) no se incorpora: no aporta sobre rawler para estos
//!   formatos, metería C++ en un producto 100 % Rust y sus packs de
//!   demosaic son GPL; si algún día aporta un formato que rawler no
//!   cubre, entrará por esta misma frontera y con su aviso.
//! - **RAW de cine** (Blackmagic RAW `.braw`, RED R3D, Canon Cinema
//!   RAW Light `.crm`): formato propietario sin decodificador libre
//!   completo. EdiT lo reconoce por contenido, inventaría el SDK
//!   propietario **instalado por la persona** (variable de entorno
//!   declarada, hash de cada biblioteca, sin copiar ni redistribuir
//!   nada) y se abstiene nombrando qué falta. Nunca se finge una
//!   decodificación ni se cae a otro motor en silencio.
//! - **Abstenciones nombradas**: modo de cámara nuevo o no cubierto
//!   (C-RAW, NEF de alta eficiencia, ARW comprimido con pérdida,
//!   RAF comprimido, Quad Bayer, RGBE/CYGM, sensor Fuji rotado…),
//!   cámara fuera de la base medida, SDK ausente o presente sin
//!   puente certificado en esta plataforma: cada una con código
//!   estable, motivo en lenguaje de editor y ruta de cierre.
//! - Sin IA, sin red, sin compras. Reconocer lee cabecera y cola
//!   acotadas (512 KiB en total); decodificar foto lee el archivo.
//!
//! La superficie del editor consume [`FotoRaw`] (RGB16 lineal +
//! QC + inventario firmado) y [`ReconocimientoRaw`]; el nombre del
//! decodificador de contenedor solo aparece en el detalle técnico
//! del inventario, nunca como elección que la persona deba hacer.

pub mod demosaic;
pub mod runtime;
pub mod sdk;

#[cfg(feature = "rawler")]
mod puente_rawler;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// ¿Está compilada la frontera de decodificación foto (rawler)?
/// La superficie lo declara; sin ella, reconocer sigue funcionando
/// y decodificar se abstiene nombrándolo.
pub const FRONTERA_FOTO_COMPILADA: bool = cfg!(feature = "rawler");

/// Pin exacto del decodificador de contenedor RAW foto.
pub const RAW_PIN: &str = "rawler =0.8.0 (LGPL-2.1)";

/// Licencias exactas de esta frontera, para el inventario y el
/// parte. No es asesoría legal: es el registro de lo verificado en
/// el crate descargado y en las páginas de cada SDK (2026-12-29).
pub const LICENCIAS: &[(&str, &str, &str)] = &[
    (
        "rawler 0.8.0 (decodificador de contenedor RAW foto)",
        "LGPL-2.1",
        "aislado en este crate; aviso y texto en third_party/rawler/; \
         fuente identificada por pin y checksum de Cargo.lock; \
         reenlace recompilando con [patch.crates-io]",
    ),
    (
        "LibRaw (no incorporado)",
        "LGPL-2.1 o CDDL-1.0, a elegir por quien lo usa",
        "no aporta sobre rawler en CR2/CR3/NEF/ARW/RAF/RW2 y es C++; \
         sus packs de demosaic separados son GPL-2.0/GPL-3.0",
    ),
    (
        "Blackmagic RAW SDK (no copiado ni redistribuido)",
        "propietaria de Blackmagic Design (Developer License Agreement)",
        "runtime instalado por la persona; EdiT solo lo inventaría por hash",
    ),
    (
        "RED R3D SDK (no copiado ni redistribuido)",
        "propietaria de RED Digital Cinema",
        "runtime instalado por la persona; EdiT solo lo inventaría por hash",
    ),
    (
        "Canon Cinema RAW Development SDK (no copiado ni redistribuido)",
        "propietaria de Canon Inc.",
        "runtime instalado por la persona; EdiT solo lo inventaría por hash",
    ),
    (
        "código propio de esta frontera (reconocimiento, demosaic, QC, inventario)",
        "MIT OR Apache-2.0",
        "como el resto de EdiT",
    ),
];

/// Formato RAW reconocido por contenido (nunca por extensión).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormatoRaw {
    Cr2,
    Cr3,
    Nef,
    Arw,
    Raf,
    Rw2,
    Dng,
    Braw,
    R3d,
    Crm,
}

impl FormatoRaw {
    pub const TODOS: [Self; 10] = [
        Self::Cr2,
        Self::Cr3,
        Self::Nef,
        Self::Arw,
        Self::Raf,
        Self::Rw2,
        Self::Dng,
        Self::Braw,
        Self::R3d,
        Self::Crm,
    ];
    /// Id corto estable (`cr2`, `braw`…) para superficies técnicas.
    pub fn id(self) -> &'static str {
        match self {
            Self::Cr2 => "cr2",
            Self::Cr3 => "cr3",
            Self::Nef => "nef",
            Self::Arw => "arw",
            Self::Raf => "raf",
            Self::Rw2 => "rw2",
            Self::Dng => "dng",
            Self::Braw => "braw",
            Self::R3d => "r3d",
            Self::Crm => "crm",
        }
    }
    /// Nombre en lenguaje de editor.
    pub fn nombre_editor(self) -> &'static str {
        match self {
            Self::Cr2 => "RAW de foto Canon CR2",
            Self::Cr3 => "RAW de foto Canon CR3",
            Self::Nef => "RAW de foto Nikon NEF",
            Self::Arw => "RAW de foto Sony ARW",
            Self::Raf => "RAW de foto Fujifilm RAF",
            Self::Rw2 => "RAW de foto Panasonic RW2",
            Self::Dng => "RAW de foto DNG",
            Self::Braw => "RAW de cine Blackmagic RAW",
            Self::R3d => "RAW de cine RED R3D",
            Self::Crm => "RAW de cine Canon Cinema RAW Light",
        }
    }
    pub fn es_foto(self) -> bool {
        matches!(
            self,
            Self::Cr2 | Self::Cr3 | Self::Nef | Self::Arw | Self::Raf | Self::Rw2 | Self::Dng
        )
    }
    /// SDK propietario que exige el RAW de cine; `None` en foto.
    pub fn sdk(self) -> Option<sdk::SdkKind> {
        match self {
            Self::Braw => Some(sdk::SdkKind::BlackmagicRaw),
            Self::R3d => Some(sdk::SdkKind::RedR3d),
            Self::Crm => Some(sdk::SdkKind::CanonCinemaRaw),
            _ => None,
        }
    }
}

/// Modos de cámara conocidos y su estado honesto. Un modo nuevo que
/// la base medida no cubre no se decodifica «a ver si sale»: la
/// decodificación se abstiene con el modo nombrado (el error de la
/// frontera trae marca, modelo y modo) y esta tabla dice la ruta.
pub const MODOS_CONOCIDOS: &[(&str, &str)] = &[
    (
        "Canon CR3 C-RAW (comprimido con pérdida)",
        "decodifica la frontera si la cámara está en su base medida; \
         si el modo no está cubierto, abstención «modo_no_cubierto» con el modo nombrado",
    ),
    (
        "Nikon NEF alta eficiencia (HE/HE*)",
        "modo nuevo de cámaras recientes: abstención nombrada hasta medirlo; \
         NEF sin comprimir y comprimido sin pérdida entran por la frontera",
    ),
    (
        "Sony ARW comprimido con pérdida",
        "entra por la frontera en cámaras medidas; el comprimido sin pérdida \
         de modelos nuevos se abstiene nombrado si la base no lo cubre",
    ),
    (
        "Fujifilm RAF comprimido / sin pérdida comprimido",
        "entra por la frontera en cámaras medidas (Bayer y X-Trans); \
         modo no cubierto = abstención nombrada, nunca vista previa JPEG en silencio",
    ),
    (
        "Panasonic RW2 de modelos nuevos",
        "entra si la cámara está en la base medida; si no, abstención \
         «camara_no_cubierta» con marca y modelo",
    ),
    (
        "Quad Bayer / pixel-shift / multi-shot",
        "abstención nombrada «patron_no_cubierto»: el demosaic propio cubre \
         Bayer 2×2 y X-Trans 6×6 RGB; no se inventa la fusión de tomas",
    ),
    (
        "Sensor Fuji rotado 45° (RAF antiguos)",
        "abstención nombrada «sensor_rotado»: no se entrega geometría torcida",
    ),
    (
        "Patrones RGBE/CYGM y monocromo sin CFA",
        "RGBE/CYGM se abstienen nombrados; monocromo entra como gris declarado",
    ),
];

/// Abstención nombrada de la frontera RAW: código estable, motivo
/// en lenguaje de editor y ruta de cierre. No es un error operativo
/// genérico y nunca se sustituye por otra cosa en silencio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbstencionRaw {
    pub codigo: String,
    pub motivo: String,
    pub ruta: String,
}

impl AbstencionRaw {
    pub fn nueva(codigo: &str, motivo: impl Into<String>, ruta: impl Into<String>) -> Self {
        Self {
            codigo: codigo.into(),
            motivo: motivo.into(),
            ruta: ruta.into(),
        }
    }
}

impl fmt::Display for AbstencionRaw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "abstención RAW [{}]: {}; ruta de cierre: {}",
            self.codigo, self.motivo, self.ruta
        )
    }
}

impl std::error::Error for AbstencionRaw {}

pub type ResultadoRaw<T> = Result<T, AbstencionRaw>;

/// Lo que la cabecera (y la cola acotada) prueban del material.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReconocimientoRaw {
    pub formato: FormatoRaw,
    pub marca: Option<String>,
    pub modelo: Option<String>,
    pub ancho: Option<u32>,
    pub alto: Option<u32>,
    /// Evidencia por contenido que lo identificó (firma/marca de
    /// contenedor), para el detalle técnico.
    pub evidencia: String,
    pub detalle: Option<String>,
}

impl ReconocimientoRaw {
    pub fn descripcion_editor(&self) -> String {
        let mut s = self.formato.nombre_editor().to_string();
        if let (Some(marca), Some(modelo)) = (&self.marca, &self.modelo) {
            s.push_str(&format!(" de {marca} {modelo}"));
        } else if let Some(modelo) = &self.modelo {
            s.push_str(&format!(" de {modelo}"));
        }
        if let (Some(w), Some(h)) = (self.ancho, self.alto) {
            s.push_str(&format!(", {w}×{h}"));
        }
        if let Some(d) = &self.detalle {
            s.push_str(&format!("; {d}"));
        }
        s
    }
    /// Estado frente a la decodificación, en lenguaje de editor.
    pub fn estado_editor(&self) -> String {
        if self.formato.es_foto() {
            if FRONTERA_FOTO_COMPILADA {
                "se decodifica en el editor (demosaic propio sobre el plano del sensor)".into()
            } else {
                "reconocido; esta compilación no trae la frontera de decodificación RAW foto".into()
            }
        } else {
            let sdk = self.formato.sdk().expect("RAW de cine con SDK");
            format!(
                "reconocido; decodificarlo exige el {} instalado por ti ({}), \
                 que EdiT no copia ni redistribuye",
                sdk.nombre_editor(),
                sdk.variable_entorno()
            )
        }
    }
}

/// Inventario firmado de una operación RAW: qué se conserva, qué se
/// transforma y de qué se abstiene. El digest cubre las tres listas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventarioRaw {
    pub conserva: Vec<String>,
    pub transforma: Vec<String>,
    pub abstiene: Vec<String>,
    pub digest: String,
}

impl InventarioRaw {
    pub fn nuevo(conserva: Vec<String>, transforma: Vec<String>, abstiene: Vec<String>) -> Self {
        let digest = Self::firmar(&conserva, &transforma, &abstiene);
        Self {
            conserva,
            transforma,
            abstiene,
            digest,
        }
    }
    pub fn firmar(conserva: &[String], transforma: &[String], abstiene: &[String]) -> String {
        let mut h = Sha256::new();
        h.update(b"edit-raw-inventario-v1\0");
        for lista in [conserva, transforma, abstiene] {
            h.update((lista.len() as u64).to_le_bytes());
            for item in lista {
                h.update((item.len() as u64).to_le_bytes());
                h.update(item.as_bytes());
            }
        }
        format!("{:x}", h.finalize())
    }
    pub fn verificar(&self) -> bool {
        self.digest == Self::firmar(&self.conserva, &self.transforma, &self.abstiene)
    }
}

/// Control de calidad medido sobre el RGB16 lineal producido.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QcRaw {
    pub pixeles: u64,
    /// % de píxeles con algún canal en el techo (≥ 65535).
    pub saturados_pct: f64,
    /// % de píxeles con los tres canales a cero.
    pub negros_pct: f64,
    pub media_rgb: [f64; 3],
    /// Huella del RGB16 lineal producido (paridad revisión/entrega).
    pub huella_rgb16: String,
    pub notas: Vec<String>,
}

impl QcRaw {
    pub fn medir(ancho: u32, alto: u32, rgb16: &[u16], notas: Vec<String>) -> Self {
        let pixeles = u64::from(ancho) * u64::from(alto);
        let mut saturados = 0u64;
        let mut negros = 0u64;
        let mut suma = [0f64; 3];
        for px in rgb16.chunks_exact(3) {
            if px.contains(&65535) {
                saturados += 1;
            }
            if px.iter().all(|v| *v == 0) {
                negros += 1;
            }
            for (i, v) in px.iter().enumerate() {
                suma[i] += f64::from(*v) / 65535.0;
            }
        }
        let n = pixeles.max(1) as f64;
        let mut h = Sha256::new();
        h.update(b"edit-raw-rgb16-v1\0");
        h.update(ancho.to_le_bytes());
        h.update(alto.to_le_bytes());
        for v in rgb16 {
            h.update(v.to_le_bytes());
        }
        Self {
            pixeles,
            saturados_pct: saturados as f64 * 100.0 / n,
            negros_pct: negros as f64 * 100.0 / n,
            media_rgb: [suma[0] / n, suma[1] / n, suma[2] / n],
            huella_rgb16: format!("{:x}", h.finalize()),
            notas,
        }
    }
}

/// Foto RAW decodificada y demosaica en casa: RGB16 lineal
/// (sin curva de tono; la superficie decide la presentación),
/// con QC e inventario. El original nunca se toca.
#[derive(Debug, Clone, PartialEq)]
pub struct FotoRaw {
    pub formato: FormatoRaw,
    pub marca: String,
    pub modelo: String,
    pub ancho: u32,
    pub alto: u32,
    pub rgb16: Vec<u16>,
    /// Patrón del sensor («RGGB», «X-Trans 6×6», «lineal RGB»…).
    pub patron: String,
    pub demosaic: String,
    pub qc: QcRaw,
    pub inventario: InventarioRaw,
}

impl FotoRaw {
    /// RGB8 con codificación sRGB declarada, para la superficie del
    /// editor (miniaturas, medición). No es el máster: el máster es
    /// el RGB16 lineal.
    pub fn rgb8_srgb(&self) -> Vec<u8> {
        self.rgb16
            .iter()
            .map(|v| {
                let lineal = f64::from(*v) / 65535.0;
                let srgb = if lineal <= 0.003_130_8 {
                    lineal * 12.92
                } else {
                    1.055 * lineal.powf(1.0 / 2.4) - 0.055
                };
                (srgb.clamp(0.0, 1.0) * 255.0).round() as u8
            })
            .collect()
    }
    pub fn descripcion_editor(&self) -> String {
        format!(
            "{} de {} {}, {}×{}, demosaic {} propio, RGB16 lineal",
            self.formato.nombre_editor(),
            self.marca,
            self.modelo,
            self.ancho,
            self.alto,
            self.demosaic
        )
    }
}

// ---------------------------------------------------------- reconocer

/// Bytes de cabeza y de cola que reconocer puede leer como máximo.
pub const RECONOCER_MAX: usize = 256 * 1024;

fn contiene(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

fn texto_limpio(b: &[u8]) -> Option<String> {
    let s: String = b
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as char)
        .collect();
    let s = s.trim().to_string();
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
        None
    } else {
        Some(s)
    }
}

/// TIFF mínimo propio para reconocer: marca, modelo, geometría y
/// etiqueta DNG en el IFD0 que quepa en la cabecera leída.
struct TiffCabecera {
    marca: Option<String>,
    modelo: Option<String>,
    ancho: Option<u32>,
    alto: Option<u32>,
    es_dng: bool,
    /// Evidencia RAW en el IFD0 más allá de la marca: variante RW2
    /// (0x55), SubIFDs (330, NEF/ARW) o patrón CFA (33421/33422).
    /// Un TIFF genérico de la misma marca no es RAW.
    evidencia_raw: bool,
}

fn tiff_cabecera(b: &[u8]) -> Option<TiffCabecera> {
    let le = if b.starts_with(b"II") {
        true
    } else if b.starts_with(b"MM") {
        false
    } else {
        return None;
    };
    let u16e = |at: usize| -> Option<u16> {
        let v: [u8; 2] = b.get(at..at + 2)?.try_into().ok()?;
        Some(if le {
            u16::from_le_bytes(v)
        } else {
            u16::from_be_bytes(v)
        })
    };
    let u32e = |at: usize| -> Option<u32> {
        let v: [u8; 4] = b.get(at..at + 4)?.try_into().ok()?;
        Some(if le {
            u32::from_le_bytes(v)
        } else {
            u32::from_be_bytes(v)
        })
    };
    // 42 = TIFF; 0x55 = variante Panasonic RW2.
    if !matches!(u16e(2), Some(42) | Some(0x55)) {
        return None;
    }
    let ifd = u32e(4)? as usize;
    let cuenta = u16e(ifd)? as usize;
    let mut t = TiffCabecera {
        marca: None,
        modelo: None,
        ancho: None,
        alto: None,
        es_dng: false,
        evidencia_raw: u16e(2) == Some(0x55),
    };
    for i in 0..cuenta.min(256) {
        let at = ifd + 2 + i * 12;
        let Some(tag) = u16e(at) else { break };
        let tipo = u16e(at + 2).unwrap_or(0);
        let n = u32e(at + 4).unwrap_or(0) as usize;
        let valor_off = at + 8;
        let ascii = |n: usize| -> Option<String> {
            if n == 0 || n > 256 {
                return None;
            }
            if n <= 4 {
                texto_limpio(b.get(valor_off..valor_off + n)?)
            } else {
                let off = u32e(valor_off)? as usize;
                texto_limpio(b.get(off..off + n)?)
            }
        };
        let numero = || -> Option<u32> {
            match tipo {
                3 => u16e(valor_off).map(u32::from),
                4 => u32e(valor_off),
                _ => None,
            }
        };
        match tag {
            271 => t.marca = ascii(n),
            272 => t.modelo = ascii(n),
            256 => t.ancho = numero().filter(|v| *v > 0),
            257 => t.alto = numero().filter(|v| *v > 0),
            50706 => {
                t.es_dng = true;
                t.evidencia_raw = true;
            }
            // SubIFDs (plano RAW junto a la miniatura) o CFA.
            330 | 33421 | 33422 => t.evidencia_raw = true,
            _ => {}
        }
    }
    Some(t)
}

/// Reconoce RAW por contenido desde la cabecera (y la cola acotada
/// cuando el contenedor la necesita: CR3/CRM y BRAW guardan su
/// índice al final). `None` = no es RAW de los formatos de esta
/// frontera; quien llama sigue con su reconocimiento general.
pub fn reconocer_bytes(cabecera: &[u8], cola: &[u8]) -> Option<ReconocimientoRaw> {
    let b = cabecera;
    // Fujifilm RAF: firma propia.
    if b.starts_with(b"FUJIFILMCCD-RAW") {
        let modelo = b
            .get(28..60)
            .and_then(texto_limpio)
            .or_else(|| b.get(20..52).and_then(texto_limpio));
        return Some(ReconocimientoRaw {
            formato: FormatoRaw::Raf,
            marca: Some("FUJIFILM".into()),
            modelo,
            ancho: None,
            alto: None,
            evidencia: "firma FUJIFILMCCD-RAW".into(),
            detalle: Some(
                "la geometría y el patrón (Bayer o X-Trans) se leen al decodificar".into(),
            ),
        });
    }
    // RED R3D: átomo RED1/RED2 en el byte 4, R1/R2 en el 10.
    if (b.get(4..8) == Some(b"RED1".as_slice()) && b.get(10..12) == Some(b"R1".as_slice()))
        || (b.get(4..8) == Some(b"RED2".as_slice()) && b.get(10..12) == Some(b"R2".as_slice()))
    {
        return Some(ReconocimientoRaw {
            formato: FormatoRaw::R3d,
            marca: Some("RED".into()),
            modelo: None,
            ancho: None,
            alto: None,
            evidencia: "átomo RED1/RED2 de cabecera".into(),
            detalle: Some(
                "clip por segmentos .R3D; la geometría vive en la cabecera del clip \
                 y la decodificación es del SDK de RED"
                    .into(),
            ),
        });
    }
    // Canon CR3 foto / Cinema RAW Light: mismo contenedor ISO-BMFF
    // con marca «crx »; los distingue la cadena CNCV CanonCR3 /
    // CanonCRM en el índice (cabeza o cola acotadas).
    if b.get(4..8) == Some(b"ftyp".as_slice()) && b.get(8..12) == Some(b"crx ".as_slice()) {
        let es_crm = contiene(b, b"CanonCRM") || contiene(cola, b"CanonCRM");
        let es_cr3 = contiene(b, b"CanonCR3") || contiene(cola, b"CanonCR3");
        if es_crm && !es_cr3 {
            return Some(ReconocimientoRaw {
                formato: FormatoRaw::Crm,
                marca: Some("Canon".into()),
                modelo: None,
                ancho: None,
                alto: None,
                evidencia: "contenedor crx con CNCV CanonCRM".into(),
                detalle: Some("cada muestra es un cuadro RAW CRX; audio PCM y metadatos CTMD en pistas propias".into()),
            });
        }
        return Some(ReconocimientoRaw {
            formato: FormatoRaw::Cr3,
            marca: Some("Canon".into()),
            modelo: None,
            ancho: None,
            alto: None,
            evidencia: if es_cr3 {
                "contenedor crx con CNCV CanonCR3".into()
            } else {
                "contenedor crx sin CNCV en la cabeza/cola acotadas".into()
            },
            detalle: if es_cr3 {
                None
            } else {
                Some(
                    "sin CNCV legible en lo acotado se trata como foto CR3; \
                     si fuera un clip Cinema RAW Light, la decodificación foto \
                     se abstendrá nombrándolo y no se fingirá un cuadro"
                        .into(),
                )
            },
        });
    }
    // Blackmagic RAW: contenedor QuickTime sin ftyp (wide + mdat) y
    // cabecera de cuadro bmdf / códec br** en cabeza o cola.
    if b.get(4..8) == Some(b"wide".as_slice()) && b.get(12..16) == Some(b"mdat".as_slice()) {
        let codecs: [&[u8]; 6] = [b"brlt", b"brxq", b"brvl", b"brst", b"brhq", b"brvm"];
        let evidencia = if contiene(b, b"bmdf") || contiene(b, b"braw") {
            Some("contenedor wide+mdat con cabecera de cuadro Blackmagic RAW")
        } else if codecs.iter().any(|c| contiene(cola, c) || contiene(b, c)) {
            Some("contenedor wide+mdat con códec Blackmagic RAW en el índice")
        } else {
            None
        };
        if let Some(evidencia) = evidencia {
            return Some(ReconocimientoRaw {
                formato: FormatoRaw::Braw,
                marca: Some("Blackmagic Design".into()),
                modelo: None,
                ancho: None,
                alto: None,
                evidencia: evidencia.into(),
                detalle: Some(
                    "índice al final del archivo; audio PCM y código de tiempo en pistas propias"
                        .into(),
                ),
            });
        }
        return None;
    }
    // Familia TIFF: CR2 (firma CR), RW2 (variante 0x55), DNG
    // (etiqueta DNGVersion) y NEF/ARW por marca del IFD0.
    if b.starts_with(b"II") || b.starts_with(b"MM") {
        if b.get(8..10) == Some(b"CR".as_slice()) && b.get(10) == Some(&2) {
            let t = tiff_cabecera(b);
            return Some(ReconocimientoRaw {
                formato: FormatoRaw::Cr2,
                marca: Some("Canon".into()),
                modelo: t.as_ref().and_then(|t| t.modelo.clone()),
                ancho: t.as_ref().and_then(|t| t.ancho),
                alto: t.as_ref().and_then(|t| t.alto),
                evidencia: "cabecera TIFF con firma CR2".into(),
                detalle: None,
            });
        }
        let t = tiff_cabecera(b)?;
        // La marca sola no basta: un TIFF genérico de Nikon/Sony/
        // Panasonic/Canon no es RAW. Sin evidencia RAW en el IFD0
        // (SubIFDs, CFA, DNG o variante RW2) no se reconoce.
        if !t.evidencia_raw {
            return None;
        }
        let marca = t.marca.clone().unwrap_or_default();
        let formato = if t.es_dng {
            Some(FormatoRaw::Dng)
        } else if marca.starts_with("NIKON") || marca == "Nikon" {
            Some(FormatoRaw::Nef)
        } else if marca == "SONY" {
            Some(FormatoRaw::Arw)
        } else if marca == "Panasonic" || marca.starts_with("LEICA") {
            Some(FormatoRaw::Rw2)
        } else {
            None
        }?;
        return Some(ReconocimientoRaw {
            formato,
            marca: t.marca,
            modelo: t.modelo,
            ancho: t.ancho,
            alto: t.alto,
            evidencia: if t.es_dng {
                "TIFF con etiqueta DNGVersion".into()
            } else {
                "TIFF con marca de cámara RAW en el IFD0".into()
            },
            detalle: None,
        });
    }
    None
}

/// Reconoce un archivo leyendo cabeza y cola acotadas.
pub fn reconocer_path(path: &Path) -> Option<ReconocimientoRaw> {
    let mut f = std::fs::File::open(path).ok()?;
    let total = f.metadata().ok()?.len();
    let mut cabecera = Vec::new();
    f.by_ref()
        .take(RECONOCER_MAX as u64)
        .read_to_end(&mut cabecera)
        .ok()?;
    // La cola solo hace falta si la cabeza sugiere contenedor con
    // índice al final (crx o wide+mdat); no se lee por deporte.
    let necesita_cola = (cabecera.get(4..8) == Some(b"ftyp".as_slice())
        && cabecera.get(8..12) == Some(b"crx ".as_slice()))
        || (cabecera.get(4..8) == Some(b"wide".as_slice())
            && cabecera.get(12..16) == Some(b"mdat".as_slice()));
    let cola = if necesita_cola && total > cabecera.len() as u64 {
        let desde = total.saturating_sub(RECONOCER_MAX as u64);
        let mut buf = Vec::new();
        if f.seek(SeekFrom::Start(desde)).is_ok() {
            let _ = f.take(RECONOCER_MAX as u64).read_to_end(&mut buf);
        }
        buf
    } else {
        Vec::new()
    };
    reconocer_bytes(&cabecera, &cola)
}

/// Decodifica una foto RAW a RGB16 lineal con demosaic propio.
/// RAW de cine y modos no cubiertos: abstención nombrada.
pub fn decodificar_foto(path: &Path) -> ResultadoRaw<FotoRaw> {
    let reconocimiento = reconocer_path(path).ok_or_else(|| {
        AbstencionRaw::nueva(
            "no_es_raw",
            "el contenido no es RAW foto ni RAW de cine de esta frontera",
            "reconocer el material por su formato real; no se adivina por la extensión",
        )
    })?;
    if !reconocimiento.formato.es_foto() {
        return Err(sdk::abstencion_video(reconocimiento.formato));
    }
    #[cfg(feature = "rawler")]
    {
        puente_rawler::decodificar(path, &reconocimiento)
    }
    #[cfg(not(feature = "rawler"))]
    {
        Err(AbstencionRaw::nueva(
            "frontera_no_compilada",
            format!(
                "{} reconocido, pero esta compilación no trae la frontera de \
                 decodificación RAW foto",
                reconocimiento.formato.nombre_editor()
            ),
            "compilar con la feature rawler de douno-raw-frontera (LGPL-2.1, \
             aviso en third_party/rawler/)",
        ))
    }
}

/// RAW de cine: decodifica solo vía el runtime opcional de la
/// persona (helper contra su SDK, ver [`runtime`]); sin helper
/// declarado inventaría el SDK instalado y se abstiene nombrando
/// el estado exacto. EdiT no copia ningún SDK propietario.
pub fn decodificar_video(path: &Path) -> ResultadoRaw<runtime::CuadroRuntime> {
    decodificar_video_cuadro(path, 0)
}

/// Igual que [`decodificar_video`] para un cuadro concreto.
pub fn decodificar_video_cuadro(
    path: &Path,
    frame: u64,
) -> ResultadoRaw<runtime::CuadroRuntime> {
    let reconocimiento = reconocer_path(path).ok_or_else(|| {
        AbstencionRaw::nueva(
            "no_es_raw",
            "el contenido no es RAW de cine de esta frontera",
            "reconocer el material por su formato real",
        )
    })?;
    if reconocimiento.formato.es_foto() {
        return Err(AbstencionRaw::nueva(
            "es_foto",
            format!(
                "{} es una foto, no un clip",
                reconocimiento.formato.nombre_editor()
            ),
            "decodificarla como foto RAW en el editor",
        ));
    }
    if runtime::helper_declarado(reconocimiento.formato).is_some() {
        return runtime::decodificar_via_runtime(reconocimiento.formato, path, frame);
    }
    Err(sdk::abstencion_video(reconocimiento.formato))
}

/// DNG sintético propio (Bayer RGGB sin comprimir, gradiente
/// determinista) para QC de la frontera y pruebas sin material de
/// terceros. No es una foto de cámara: se declara sintético.
pub fn fixture_dng_sintetico(ancho: usize, alto: usize) -> Vec<u8> {
    let mut pixeles = Vec::with_capacity(ancho * alto);
    for y in 0..alto {
        for x in 0..ancho {
            let base = [30000u16, 20000, 20000, 10000][(y % 2) * 2 + (x % 2)];
            pixeles.push(base + ((x * 10 + y * 5) % 5000) as u16);
        }
    }
    let datos: Vec<u8> = pixeles.iter().flat_map(|v| v.to_le_bytes()).collect();
    enum V {
        Corto(u16),
        Largo(u32),
        Bytes(Vec<u8>),
        Racionales(Vec<(i32, i32)>),
    }
    let entradas: Vec<(u16, u16, u32, V)> = vec![
        (254, 4, 1, V::Largo(0)),
        (256, 4, 1, V::Largo(ancho as u32)),
        (257, 4, 1, V::Largo(alto as u32)),
        (258, 3, 1, V::Corto(16)),
        (259, 3, 1, V::Corto(1)),
        (262, 3, 1, V::Corto(32803)),
        (271, 2, 6, V::Bytes(b"Canon\0".to_vec())),
        (272, 2, 12, V::Bytes(b"Canon EOS R5\0".to_vec())),
        (273, 4, 1, V::Largo(0)),
        (277, 3, 1, V::Corto(1)),
        (278, 4, 1, V::Largo(alto as u32)),
        (279, 4, 1, V::Largo(datos.len() as u32)),
        (284, 3, 1, V::Corto(1)),
        (
            33421,
            3,
            2,
            V::Bytes([2u16, 2].iter().flat_map(|v| v.to_le_bytes()).collect()),
        ),
        (33422, 1, 4, V::Bytes(vec![0, 1, 1, 2])),
        (50706, 1, 4, V::Bytes(vec![1, 4, 0, 0])),
        (50707, 1, 4, V::Bytes(vec![1, 1, 0, 0])),
        (50708, 2, 12, V::Bytes(b"Canon EOS R5\0".to_vec())),
        (50714, 3, 1, V::Corto(64)),
        (50717, 3, 1, V::Corto(65535)),
        (50728, 5, 3, V::Racionales(vec![(1, 2), (1, 1), (1, 1)])),
        (50778, 3, 1, V::Corto(21)),
        (
            50779,
            5,
            9,
            V::Racionales(vec![
                (1, 1),
                (0, 1),
                (0, 1),
                (0, 1),
                (1, 1),
                (0, 1),
                (0, 1),
                (0, 1),
                (1, 1),
            ]),
        ),
    ];
    let n = entradas.len();
    let extra_off = 8 + 2 + n * 12 + 4;
    let mut extra = Vec::new();
    let mut valores: Vec<Vec<u8>> = Vec::new();
    let mut strip_idx = 0usize;
    for (i, (tag, _tipo, _cuenta, v)) in entradas.iter().enumerate() {
        if *tag == 273 {
            strip_idx = i;
            valores.push(vec![0; 4]);
            continue;
        }
        let alloc = |extra: &mut Vec<u8>, b: &[u8]| -> u32 {
            let off = (extra_off + extra.len()) as u32;
            extra.extend(b);
            if extra.len() % 2 == 1 {
                extra.push(0);
            }
            off
        };
        let bytes = match v {
            V::Corto(c) => {
                let mut b = c.to_le_bytes().to_vec();
                b.resize(4, 0);
                b
            }
            V::Largo(l) => l.to_le_bytes().to_vec(),
            V::Bytes(b) if b.len() <= 4 => {
                let mut b = b.clone();
                b.resize(4, 0);
                b
            }
            V::Bytes(b) => alloc(&mut extra, b).to_le_bytes().to_vec(),
            V::Racionales(rs) => {
                let b: Vec<u8> = rs
                    .iter()
                    .flat_map(|(num, den)| [num.to_le_bytes(), den.to_le_bytes()].concat())
                    .collect();
                alloc(&mut extra, &b).to_le_bytes().to_vec()
            }
        };
        valores.push(bytes);
    }
    valores[strip_idx] = ((extra_off + extra.len()) as u32).to_le_bytes().to_vec();
    let mut out = Vec::new();
    out.extend(b"II");
    out.extend(42u16.to_le_bytes());
    out.extend(8u32.to_le_bytes());
    out.extend((n as u16).to_le_bytes());
    let mut orden: Vec<usize> = (0..n).collect();
    orden.sort_by_key(|i| entradas[*i].0);
    for i in orden {
        let (tag, tipo, cuenta, _) = &entradas[i];
        out.extend(tag.to_le_bytes());
        out.extend(tipo.to_le_bytes());
        out.extend(cuenta.to_le_bytes());
        out.extend(&valores[i]);
    }
    out.extend(0u32.to_le_bytes());
    out.extend(extra);
    out.extend(datos);
    out
}
