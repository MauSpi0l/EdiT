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

// ------------------------------------------------------------------
// Adaptadores por marca con carga dinámica (patrón RAW): detección
// e inventario ya existían; aquí el runtime instalado por la
// persona se carga de verdad (dlopen/LoadLibrary) y se resuelven
// los símbolos de entrada declarados. Cargar ejecuta los
// constructores de la biblioteca propietaria: solo ocurre cuando
// el llamador lo pide explícitamente (`cargar_adaptador`), nunca
// al inventariar. EdiT no copia ni redistribuye ningún SDK y no
// llama a ninguna función de decodificación hasta certificar el
// puente contra el SDK real en cada plataforma.

/// Símbolos de entrada declarados por marca. Solo se declara el
/// que consta en la cabecera pública del SDK; donde el símbolo de
/// entrada no está verificado (C++/mangled o cabecera no pública)
/// la lista va vacía y el adaptador abstiene nombrándolo en vez
/// de inventar un nombre.
impl SdkKind {
    pub fn simbolos_entrada(self) -> &'static [&'static str] {
        match self {
            // BlackmagicRawAPI.h: extern "C"
            // IBlackmagicRawFactory* CreateBlackmagicRawFactoryInstance();
            Self::BlackmagicRaw => &["CreateBlackmagicRawFactoryInstance"],
            // R3DSDK expone API C++ (namespace R3DSDK): el símbolo
            // mangled varía por compilador/plataforma; sin SDK real
            // delante no se declara ninguno.
            Self::RedR3d => &[],
            // Canon Cinema RAW Development SDK: cabecera bajo
            // licencia, símbolo de entrada no verificado aquí.
            Self::CanonCinemaRaw => &[],
        }
    }
}

/// Estado de un adaptador tras intentar la carga dinámica.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "estado")]
pub enum EstadoAdaptador {
    /// SDK no declarado o biblioteca esperada ausente.
    Ausente { motivo: String },
    /// Biblioteca presente e inventariada, carga no intentada.
    PresenteSinCargar { biblioteca: String, sha256: String },
    /// Cargada y símbolos declarados resueltos. El puente de
    /// decodificación sigue sin certificar: no se llama a nada.
    Cargado {
        biblioteca: String,
        simbolos: Vec<String>,
    },
    /// La carga dinámica falló (arquitectura, dependencias…).
    CargaFallida { biblioteca: String, motivo: String },
    /// Cargó pero faltan símbolos declarados, o la marca no tiene
    /// símbolo de entrada verificado que resolver.
    SimbolosFaltantes {
        biblioteca: String,
        faltantes: Vec<String>,
        motivo: String,
    },
}

/// Biblioteca dinámica cargada (handle opaco del sistema). Se
/// descarga al soltarla; los punteros a símbolos no salen de aquí.
pub struct BibliotecaDinamica {
    handle: *mut std::ffi::c_void,
}

// El handle solo se usa para resolver símbolos y descargar; no se
// comparten punteros a funciones propietarias entre hilos.
unsafe impl Send for BibliotecaDinamica {}

#[cfg(unix)]
mod carga {
    use std::ffi::{CString, c_char, c_void};
    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flag: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        fn dlclose(handle: *mut c_void) -> i32;
        fn dlerror() -> *mut c_char;
    }
    const RTLD_NOW: i32 = 2;
    pub fn abrir(ruta: &std::path::Path) -> Result<*mut c_void, String> {
        let c = CString::new(ruta.as_os_str().as_encoded_bytes())
            .map_err(|_| "ruta con NUL".to_string())?;
        let h = unsafe { dlopen(c.as_ptr(), RTLD_NOW) };
        if h.is_null() {
            let e = unsafe { dlerror() };
            let motivo = if e.is_null() {
                "dlopen sin detalle".to_string()
            } else {
                unsafe { std::ffi::CStr::from_ptr(e) }
                    .to_string_lossy()
                    .into_owned()
            };
            Err(motivo)
        } else {
            Ok(h)
        }
    }
    pub fn simbolo(handle: *mut c_void, nombre: &str) -> bool {
        let Ok(c) = CString::new(nombre) else {
            return false;
        };
        !unsafe { dlsym(handle, c.as_ptr()) }.is_null()
    }
    pub fn cerrar(handle: *mut c_void) {
        unsafe {
            dlclose(handle);
        }
    }
}

#[cfg(windows)]
mod carga {
    use std::ffi::c_void;
    unsafe extern "system" {
        fn LoadLibraryW(filename: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> i32;
        fn GetLastError() -> u32;
    }
    pub fn abrir(ruta: &std::path::Path) -> Result<*mut c_void, String> {
        use std::os::windows::ffi::OsStrExt;
        let mut ancho: Vec<u16> = ruta.as_os_str().encode_wide().collect();
        ancho.push(0);
        let h = unsafe { LoadLibraryW(ancho.as_ptr()) };
        if h.is_null() {
            Err(format!("LoadLibraryW error {}", unsafe { GetLastError() }))
        } else {
            Ok(h)
        }
    }
    pub fn simbolo(handle: *mut c_void, nombre: &str) -> bool {
        let mut c = nombre.as_bytes().to_vec();
        c.push(0);
        !unsafe { GetProcAddress(handle, c.as_ptr()) }.is_null()
    }
    pub fn cerrar(handle: *mut c_void) {
        unsafe {
            FreeLibrary(handle);
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod carga {
    use std::ffi::c_void;
    pub fn abrir(_ruta: &std::path::Path) -> Result<*mut c_void, String> {
        Err("carga dinámica no disponible en esta plataforma".into())
    }
    pub fn simbolo(_handle: *mut c_void, _nombre: &str) -> bool {
        false
    }
    pub fn cerrar(_handle: *mut c_void) {}
}

impl BibliotecaDinamica {
    /// Carga una biblioteca por ruta explícita. Ejecutar esto
    /// ejecuta código de esa biblioteca (constructores): el
    /// llamador decide cuándo, con la ruta que la persona declaró.
    pub fn cargar(ruta: &Path) -> Result<Self, String> {
        carga::abrir(ruta).map(|handle| Self { handle })
    }
    pub fn tiene_simbolo(&self, nombre: &str) -> bool {
        carga::simbolo(self.handle, nombre)
    }
}

impl Drop for BibliotecaDinamica {
    fn drop(&mut self) {
        carga::cerrar(self.handle);
    }
}

fn ruta_biblioteca(dir: &Path, nombre: &str) -> Option<PathBuf> {
    let mut candidatas = vec![dir.to_path_buf()];
    if let Ok(entradas) = std::fs::read_dir(dir) {
        for entrada in entradas.flatten().take(64) {
            if entrada.path().is_dir() {
                candidatas.push(entrada.path());
            }
        }
    }
    for base in candidatas {
        let ruta = base.join(nombre);
        if ruta.is_file() {
            return Some(ruta);
        }
        if ruta.is_dir() {
            // Framework macOS: binario principal dentro del bundle.
            let bin = ruta.join(nombre.trim_end_matches(".framework"));
            if bin.is_file() {
                return Some(bin);
            }
        }
    }
    None
}

/// Adaptador por marca listo para corpus/SDK real: detecta e
/// inventaría sin cargar; `cargar` hace la carga dinámica y
/// resuelve los símbolos declarados, con abstención nombrada en
/// cada salida que no sea carga verificada.
pub struct AdaptadorSdk {
    pub sdk: SdkKind,
    pub estado_inventario: EstadoSdk,
    biblioteca: Option<BibliotecaDinamica>,
}

impl AdaptadorSdk {
    pub fn detectar(sdk: SdkKind, carpeta: Option<&Path>) -> Self {
        Self {
            sdk,
            estado_inventario: inspeccionar_sdk(sdk, carpeta),
            biblioteca: None,
        }
    }

    pub fn cargar(&mut self) -> EstadoAdaptador {
        let Some(dir) = self.estado_inventario.carpeta.clone() else {
            return EstadoAdaptador::Ausente {
                motivo: self.estado_inventario.motivo.clone(),
            };
        };
        let dir = PathBuf::from(dir);
        let Some(nombre) = self
            .estado_inventario
            .bibliotecas
            .first()
            .map(|b| b.nombre.clone())
        else {
            return EstadoAdaptador::Ausente {
                motivo: self.estado_inventario.motivo.clone(),
            };
        };
        let Some(ruta) = ruta_biblioteca(&dir, &nombre) else {
            return EstadoAdaptador::Ausente {
                motivo: format!("biblioteca {nombre} inventariada pero no localizada para cargar"),
            };
        };
        match BibliotecaDinamica::cargar(&ruta) {
            Err(motivo) => EstadoAdaptador::CargaFallida {
                biblioteca: nombre,
                motivo,
            },
            Ok(biblioteca) => {
                let declarados = self.sdk.simbolos_entrada();
                if declarados.is_empty() {
                    self.biblioteca = Some(biblioteca);
                    return EstadoAdaptador::SimbolosFaltantes {
                        biblioteca: nombre,
                        faltantes: vec![],
                        motivo: format!(
                            "el {} cargó, pero su símbolo de entrada no está verificado \
                             en esta plataforma (API C++/cabecera bajo licencia): el puente \
                             se certifica con el SDK real delante, sin inventar símbolos",
                            self.sdk.nombre_editor()
                        ),
                    };
                }
                let faltantes: Vec<String> = declarados
                    .iter()
                    .filter(|s| !biblioteca.tiene_simbolo(s))
                    .map(|s| s.to_string())
                    .collect();
                self.biblioteca = Some(biblioteca);
                if faltantes.is_empty() {
                    EstadoAdaptador::Cargado {
                        biblioteca: nombre,
                        simbolos: declarados.iter().map(|s| s.to_string()).collect(),
                    }
                } else {
                    EstadoAdaptador::SimbolosFaltantes {
                        biblioteca: nombre,
                        faltantes,
                        motivo: "la biblioteca cargó pero no expone los símbolos de entrada declarados; versión de SDK distinta o biblioteca equivocada".into(),
                    }
                }
            }
        }
    }

    pub fn esta_cargado(&self) -> bool {
        self.biblioteca.is_some()
    }
}

#[cfg(test)]
mod tests_adaptador {
    use super::*;

    #[test]
    fn ausente_abstiene_nombrado() {
        let mut adaptador =
            AdaptadorSdk::detectar(SdkKind::BlackmagicRaw, Some(Path::new("/no/existe")));
        match adaptador.cargar() {
            EstadoAdaptador::Ausente { motivo } => assert!(
                motivo.contains("EDIT_BRAW_SDK_DIR")
                    || motivo.contains("no existe")
                    || motivo.contains("no contiene"),
                "{motivo}"
            ),
            otro => panic!("se esperaba Ausente, llegó {otro:?}"),
        }
        assert!(!adaptador.esta_cargado());
    }

    #[test]
    fn biblioteca_falsa_falla_cerrado() {
        let dir = std::env::temp_dir().join(format!("edit-sdk-falso-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let nombre = SdkKind::BlackmagicRaw.bibliotecas_esperadas()[0];
        std::fs::write(dir.join(nombre), b"esto no es una biblioteca").unwrap();
        let mut adaptador = AdaptadorSdk::detectar(SdkKind::BlackmagicRaw, Some(&dir));
        assert!(adaptador.estado_inventario.presente);
        match adaptador.cargar() {
            EstadoAdaptador::CargaFallida { .. } => {}
            otro => panic!("se esperaba CargaFallida, llegó {otro:?}"),
        }
        assert!(!adaptador.esta_cargado());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn carga_dinamica_real_y_simbolos() {
        // Mecanismo probado contra una biblioteca del sistema:
        // cargar y resolver un símbolo conocido, y que uno
        // inventado no resuelva.
        let mut cargada = None;
        for candidata in [
            "libm.so.6",
            "libm.so",
            "/usr/lib/libm.dylib",
            "libSystem.B.dylib",
        ] {
            if let Ok(b) = BibliotecaDinamica::cargar(Path::new(candidata)) {
                cargada = Some(b);
                break;
            }
        }
        let biblioteca = cargada.expect("biblioteca matemática del sistema");
        assert!(biblioteca.tiene_simbolo("cos"));
        assert!(!biblioteca.tiene_simbolo("simbolo_inventado_edit_12345"));
    }

    #[test]
    fn simbolos_declarados_solo_verificados() {
        assert_eq!(
            SdkKind::BlackmagicRaw.simbolos_entrada(),
            &["CreateBlackmagicRawFactoryInstance"]
        );
        assert!(SdkKind::RedR3d.simbolos_entrada().is_empty());
        assert!(SdkKind::CanonCinemaRaw.simbolos_entrada().is_empty());
    }
}
