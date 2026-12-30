//! Frontera RAW de cine: SDK propietario instalado por la persona.
//!
//! Blackmagic RAW, RED R3D y Canon Cinema RAW Light se decodifican
//! con el SDK de cada fabricante, bajo su licencia propietaria.
//! EdiT **no copia, no redistribuye y no descarga** ningún SDK: la
//! persona lo instala desde el fabricante y declara su carpeta en
//! una variable de entorno. Aquí solo se inventaría lo instalado
//! (nombre, tamaño y huella de cada biblioteca esperada) y se
//! declara el estado con abstención nombrada. El puente de
//! decodificación contra cada SDK se certifica por plataforma con
//! el SDK real delante; sin esa certificación no se finge imagen.

use crate::{AbstencionRaw, FormatoRaw};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

/// SDK propietario de RAW de cine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SdkKind {
    BlackmagicRaw,
    RedR3d,
    CanonCinemaRaw,
}

impl SdkKind {
    pub const TODOS: [Self; 3] = [Self::BlackmagicRaw, Self::RedR3d, Self::CanonCinemaRaw];
    pub fn nombre_editor(self) -> &'static str {
        match self {
            Self::BlackmagicRaw => "SDK de Blackmagic RAW",
            Self::RedR3d => "SDK RED R3D",
            Self::CanonCinemaRaw => "SDK Canon Cinema RAW Development",
        }
    }
    pub fn formato(self) -> FormatoRaw {
        match self {
            Self::BlackmagicRaw => FormatoRaw::Braw,
            Self::RedR3d => FormatoRaw::R3d,
            Self::CanonCinemaRaw => FormatoRaw::Crm,
        }
    }
    /// Variable donde la persona declara la carpeta de su SDK.
    pub fn variable_entorno(self) -> &'static str {
        match self {
            Self::BlackmagicRaw => "EDIT_BRAW_SDK_DIR",
            Self::RedR3d => "EDIT_R3D_SDK_DIR",
            Self::CanonCinemaRaw => "EDIT_CANON_CRM_SDK_DIR",
        }
    }
    /// Licencia exacta declarada, sin reproducir su texto.
    pub fn licencia(self) -> &'static str {
        match self {
            Self::BlackmagicRaw => {
                "propietaria de Blackmagic Design (Developer License Agreement del \
                 Blackmagic RAW SDK); las bibliotecas API pueden distribuirse en \
                 código objeto según ese acuerdo, pero EdiT no las copia ni las \
                 redistribuye: las instala la persona"
            }
            Self::RedR3d => {
                "propietaria de RED Digital Cinema (RED R3D SDK); EdiT no copia \
                 ni redistribuye sus bibliotecas: las instala la persona"
            }
            Self::CanonCinemaRaw => {
                "propietaria de Canon Inc. (Canon Cinema RAW Development SDK); \
                 EdiT no copia ni redistribuye sus bibliotecas: las instala la persona"
            }
        }
    }
    /// Bibliotecas runtime esperadas por plataforma (nombres del
    /// SDK de cada fabricante; se buscan, no se copian).
    pub fn bibliotecas_esperadas(self) -> &'static [&'static str] {
        match (self, std::env::consts::OS) {
            (Self::BlackmagicRaw, "windows") => &["BlackmagicRawAPI.dll"],
            (Self::BlackmagicRaw, "macos") => &["BlackmagicRawAPI.framework"],
            (Self::BlackmagicRaw, _) => &["libBlackmagicRawAPI.so"],
            (Self::RedR3d, "windows") => &["R3DSDK.dll", "REDR3D.dll"],
            (Self::RedR3d, "macos") => &["R3DSDK.framework", "libR3DSDK.dylib"],
            (Self::RedR3d, _) => &["libR3DSDK.so"],
            (Self::CanonCinemaRaw, "windows") => &["CrmDec.dll", "CanonCRM.dll"],
            (Self::CanonCinemaRaw, "macos") => &["libCrmDec.dylib"],
            (Self::CanonCinemaRaw, _) => &["libCrmDec.so"],
        }
    }
}

/// Una biblioteca del SDK tal como está instalada (sin tocarla).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BibliotecaSdk {
    pub nombre: String,
    pub bytes: u64,
    pub sha256: String,
}

/// Estado inventariado de un SDK propietario.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EstadoSdk {
    pub sdk: SdkKind,
    pub variable: String,
    /// Carpeta declarada por la persona, si la declaró.
    pub carpeta: Option<String>,
    pub bibliotecas: Vec<BibliotecaSdk>,
    /// `true` si al menos una biblioteca esperada está presente.
    pub presente: bool,
    pub licencia: String,
    pub motivo: String,
}

fn huella(path: &Path) -> Option<(u64, String)> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 65536];
    let mut total = 0u64;
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        total += n as u64;
        h.update(&buf[..n]);
    }
    Some((total, format!("{:x}", h.finalize())))
}

/// Inventaría el SDK en una carpeta concreta (o la declarada en la
/// variable de entorno si `carpeta` es `None`). No copia nada, no
/// carga código propietario y no sigue enlaces fuera de la carpeta
/// declarada más allá de un nivel de subcarpetas del propio SDK.
pub fn inspeccionar_sdk(sdk: SdkKind, carpeta: Option<&Path>) -> EstadoSdk {
    let variable = sdk.variable_entorno().to_string();
    let declarada: Option<PathBuf> = carpeta.map(Path::to_path_buf).or_else(|| {
        std::env::var_os(sdk.variable_entorno())
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    });
    let Some(dir) = declarada else {
        return EstadoSdk {
            sdk,
            variable: variable.clone(),
            carpeta: None,
            bibliotecas: Vec::new(),
            presente: false,
            licencia: sdk.licencia().into(),
            motivo: format!(
                "no has declarado tu {}: instálalo desde el fabricante y \
                 declara su carpeta en {variable}",
                sdk.nombre_editor()
            ),
        };
    };
    let mut bibliotecas = Vec::new();
    if dir.is_dir() {
        // La carpeta declarada y un nivel de subcarpetas (los SDK
        // suelen traer lib/, bin/ o el framework dentro).
        let mut candidatas = vec![dir.clone()];
        if let Ok(entradas) = std::fs::read_dir(&dir) {
            for entrada in entradas.flatten().take(64) {
                if entrada.path().is_dir() {
                    candidatas.push(entrada.path());
                }
            }
        }
        for base in candidatas {
            for nombre in sdk.bibliotecas_esperadas() {
                let ruta = base.join(nombre);
                if ruta.is_file() {
                    if let Some((bytes, sha256)) = huella(&ruta) {
                        bibliotecas.push(BibliotecaSdk {
                            nombre: nombre.to_string(),
                            bytes,
                            sha256,
                        });
                    }
                } else if ruta.is_dir() {
                    // Framework de macOS: se inventaría el binario
                    // principal si existe, sin copiar el bundle.
                    let nombre_bin = nombre.trim_end_matches(".framework");
                    let bin = ruta.join(nombre_bin);
                    if bin.is_file()
                        && let Some((bytes, sha256)) = huella(&bin)
                    {
                        bibliotecas.push(BibliotecaSdk {
                            nombre: nombre.to_string(),
                            bytes,
                            sha256,
                        });
                    }
                }
            }
        }
    }
    bibliotecas.sort_by(|a, b| a.nombre.cmp(&b.nombre));
    bibliotecas.dedup_by(|a, b| a.nombre == b.nombre && a.sha256 == b.sha256);
    let presente = !bibliotecas.is_empty();
    EstadoSdk {
        sdk,
        variable: variable.clone(),
        carpeta: Some(dir.display().to_string()),
        presente,
        licencia: sdk.licencia().into(),
        motivo: if presente {
            format!(
                "{} presente en la carpeta declarada ({} biblioteca(s) inventariadas \
                 por huella, sin copiar nada); el puente de decodificación aún no \
                 está certificado en esta plataforma",
                sdk.nombre_editor(),
                bibliotecas.len()
            )
        } else if dir.is_dir() {
            format!(
                "la carpeta declarada en {variable} no contiene las bibliotecas \
                 esperadas del {} para esta plataforma ({})",
                sdk.nombre_editor(),
                sdk.bibliotecas_esperadas().join(", ")
            )
        } else {
            format!("la carpeta declarada en {variable} no existe o no es una carpeta")
        },
        bibliotecas,
    }
}

/// Abstención nombrada para decodificar RAW de cine, con el estado
/// real del SDK de la persona en el motivo.
pub fn abstencion_video(formato: FormatoRaw) -> AbstencionRaw {
    let sdk = formato.sdk().expect("RAW de cine con SDK");
    let estado = inspeccionar_sdk(sdk, None);
    if estado.presente {
        AbstencionRaw::nueva(
            "sdk_sin_puente_certificado",
            format!(
                "{} reconocido y tu {} está instalado e inventariado, pero el \
                 puente de decodificación contra ese SDK aún no está certificado \
                 en esta plataforma; no se finge el cuadro",
                formato.nombre_editor(),
                sdk.nombre_editor()
            ),
            format!(
                "certificar el puente {} en esta plataforma con el SDK real y \
                 material de cámara; mientras tanto el clip se reconoce y se \
                 inventaría, y su decodificación no se sustituye en silencio",
                sdk.nombre_editor()
            ),
        )
    } else {
        AbstencionRaw::nueva(
            "sdk_ausente",
            format!(
                "{} reconocido; decodificarlo exige tu {} y {}",
                formato.nombre_editor(),
                sdk.nombre_editor(),
                estado.motivo
            ),
            format!(
                "instalar el {} desde el fabricante (licencia propietaria; EdiT \
                 no lo copia ni lo redistribuye) y declarar su carpeta en {}",
                sdk.nombre_editor(),
                sdk.variable_entorno()
            ),
        )
    }
}
