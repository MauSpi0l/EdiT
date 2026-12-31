//! Telemetría física y planificador transversal (2026-12-30).
//!
//! Cierra cinco brechas auditadas sobre `adaptativo`/`telemetria`/
//! `planificador`, sin duplicarlos:
//! 1. Memoria **libre en tiempo real** (no solo instalada): Linux
//!    `/proc/meminfo` (`MemAvailable`, acotado por cgroup), Windows
//!    `GlobalMemoryStatusEx` y macOS `host_statistics64`+`sysctl`
//!    vía FFI sin dependencias nuevas. Muestreo con histéresis y
//!    presupuesto dinámico que reacciona a la presión.
//! 2. Apple Silicon: memoria unificada y detección Metal reales bajo
//!    `cfg(target_os = "macos")`; fuera de macOS el estado es
//!    `NOT_MEASURED` nombrado, nunca una medición fingida.
//! 3. Kernels SIMD ejecutados de verdad (escalar/SSE/AVX2/AVX-512
//!    según detección runtime): igualdad bit-exacta en ganancia y
//!    tolerancia declarada en producto punto; el selector elige la
//!    ruta **medida** más rápida (p95), no la supuesta.
//! 4. Una sola cola transversal color/VFX/audio/render con
//!    prioridades, deadlines, backpressure contado y envejecimiento
//!    (aging) anti-inanición.
//! 5. Pareto alimentado por latencias medidas p50/p95/p99 y energía
//!    RAPL real si `/sys/class/powercap` es legible; si no,
//!    `NOT_MEASURED` explícito. Nunca se inventan vatios.
//!
//! Invariante heredada: `final_escala == 1.0` siempre; la presión
//! degrada preview/caché/tiles, jamás la calidad final.
//!
//! Reincorporado en consol/integracion-20261230 (regresión: existía
//! en 0e411eb, no ancestro, y faltaba en consol) **unificado** con
//! lo que consol ya tenía, sin duplicar planificadores:
//! - Magnitud del presupuesto: `adaptativo::presupuesto_desde_disponible`
//!   (continuo sobre memoria libre real); aquí solo la histéresis de
//!   presión pone topes estables sobre esa base.
//! - Dominancia Pareto medida: `adaptativo::pareto_medido` es la
//!   única; `pareto_fisico` convierte candidatos y delega.
//! - Backpressure de capacidad: `adaptativo::ColaAcotada` es el
//!   almacén de `ColaTransversal`; aquí viven dominio/clase/aging.
//! - Banco: entrada de `telemetria::GeneradorDeterminista` y resumen
//!   de `ejecutor::resumir_banco`; `registrar_en_telemetria` vuelca
//!   el resultado (y vatios RAPL si se midieron) en `telemetria`.
//! - Memoria libre: esta lectura FFI es la preferente también para
//!   `adaptativo::detectar`; `crate::available_mib` (comando del SO)
//!   queda solo como respaldo declarado.

use crate::adaptativo::{
    CandidatoMedido, ColaAcotada, PresupuestoContinuo, Simd, pareto_medido,
    presupuesto_desde_disponible,
};
use crate::ejecutor::resumir_banco;
use serde::Serialize;

// ------------------------------------------------------------ 1. memoria libre

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum FuenteMemoria {
    ProcMeminfo,
    GlobalMemoryStatusEx,
    HostStatistics64,
    NoDisponible,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct MemoriaLibre {
    pub total_mib: u64,
    pub disponible_mib: u64,
    /// Libre sin contar caché reclamable, si la fuente lo distingue.
    pub libre_mib: Option<u64>,
    pub fuente: FuenteMemoria,
    /// Apple Silicon: CPU y GPU comparten el mismo pool físico.
    pub unificada: bool,
}

impl MemoriaLibre {
    pub fn fraccion_disponible(&self) -> f64 {
        if self.total_mib == 0 {
            0.0
        } else {
            self.disponible_mib as f64 / self.total_mib as f64
        }
    }
}

/// Parser puro de `/proc/meminfo` (fixture-testable). Exige
/// `MemTotal` y `MemAvailable`; sin ellos abstención (`None`),
/// no se sustituye por `MemFree` en silencio.
pub fn parse_meminfo(texto: &str) -> Option<MemoriaLibre> {
    let kib = |clave: &str| -> Option<u64> {
        texto
            .lines()
            .find(|l| l.starts_with(clave))?
            .split_whitespace()
            .nth(1)?
            .parse::<u64>()
            .ok()
    };
    let total = kib("MemTotal:")? / 1024;
    let disponible = (kib("MemAvailable:")? / 1024).min(total);
    Some(MemoriaLibre {
        total_mib: total,
        disponible_mib: disponible,
        libre_mib: kib("MemFree:").map(|v| v / 1024),
        fuente: FuenteMemoria::ProcMeminfo,
        unificada: false,
    })
}

/// Acota lo disponible por el cgroup v2 (`memory.max`/`memory.current`)
/// cuando el límite es finito: en contenedor, el host miente.
pub fn acotar_cgroup(m: MemoriaLibre, max: Option<u64>, current: Option<u64>) -> MemoriaLibre {
    match (max, current) {
        (Some(limite), Some(actual)) => MemoriaLibre {
            disponible_mib: m
                .disponible_mib
                .min(limite.saturating_sub(actual) / 1_048_576),
            ..m
        },
        _ => m,
    }
}

#[cfg(target_os = "linux")]
fn leer_memoria_so() -> Option<MemoriaLibre> {
    let texto = std::fs::read_to_string("/proc/meminfo").ok()?;
    let m = parse_meminfo(&texto)?;
    let leer = |ruta: &str| {
        std::fs::read_to_string(ruta)
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
    };
    Some(acotar_cgroup(
        m,
        leer("/sys/fs/cgroup/memory.max"),
        leer("/sys/fs/cgroup/memory.current"),
    ))
}

#[cfg(target_os = "windows")]
fn leer_memoria_so() -> Option<MemoriaLibre> {
    // MEMORYSTATUSEX (kernel32), FFI sin dependencias.
    #[repr(C)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    }
    let mut estado = MemoryStatusEx {
        length: std::mem::size_of::<MemoryStatusEx>() as u32,
        memory_load: 0,
        total_phys: 0,
        avail_phys: 0,
        total_page_file: 0,
        avail_page_file: 0,
        total_virtual: 0,
        avail_virtual: 0,
        avail_extended_virtual: 0,
    };
    // SAFETY: buffer válido y `length` inicializado según la API.
    if unsafe { GlobalMemoryStatusEx(&mut estado) } == 0 || estado.total_phys == 0 {
        return None;
    }
    Some(MemoriaLibre {
        total_mib: estado.total_phys / 1_048_576,
        disponible_mib: (estado.avail_phys / 1_048_576).min(estado.total_phys / 1_048_576),
        libre_mib: None,
        fuente: FuenteMemoria::GlobalMemoryStatusEx,
        unificada: false,
    })
}

#[cfg(target_os = "macos")]
fn leer_memoria_so() -> Option<MemoriaLibre> {
    // Total: sysctlbyname("hw.memsize"). Disponible aproximado real:
    // (free + inactive + speculative + purgeable) * pagesize desde
    // host_statistics64(HOST_VM_INFO64). Los primeros 15 campos de
    // vm_statistics64 son natural_t en ese orden; se lee sobre un
    // buffer holgado y el kernel devuelve su propio conteo.
    use std::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *mut c_void,
            newlen: usize,
        ) -> c_int;
        fn mach_host_self() -> u32;
        fn host_page_size(host: u32, page_size: *mut usize) -> c_int;
        fn host_statistics64(host: u32, flavor: c_int, info: *mut u32, count: *mut u32) -> c_int;
    }
    const HOST_VM_INFO64: c_int = 4;
    let mut total_bytes: u64 = 0;
    let mut len = std::mem::size_of::<u64>();
    // SAFETY: nombre NUL-terminado y buffer de u64 con su longitud.
    let ok = unsafe {
        sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&mut total_bytes as *mut u64).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if ok != 0 || total_bytes == 0 {
        return None;
    }
    // SAFETY: host propio; salidas inicializadas por el kernel.
    let (host, mut page_size) = unsafe {
        let host = mach_host_self();
        let mut page_size: usize = 0;
        if host_page_size(host, &mut page_size) != 0 || page_size == 0 {
            return None;
        }
        (host, page_size)
    };
    let _ = &mut page_size;
    let mut stats = [0u32; 64];
    let mut count = stats.len() as u32;
    // SAFETY: buffer de 64 natural_t; el kernel escribe <= count.
    if unsafe { host_statistics64(host, HOST_VM_INFO64, stats.as_mut_ptr(), &mut count) } != 0
        || count < 15
    {
        return None;
    }
    // free=0, inactive=2, purgeable=13, speculative=14.
    let paginas =
        u64::from(stats[0]) + u64::from(stats[2]) + u64::from(stats[13]) + u64::from(stats[14]);
    let total_mib = total_bytes / 1_048_576;
    Some(MemoriaLibre {
        total_mib,
        disponible_mib: (paginas * page_size as u64 / 1_048_576).min(total_mib),
        libre_mib: Some(u64::from(stats[0]) * page_size as u64 / 1_048_576),
        fuente: FuenteMemoria::HostStatistics64,
        unificada: cfg!(target_arch = "aarch64"),
    })
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn leer_memoria_so() -> Option<MemoriaLibre> {
    None // NOT_MEASURED: sin fuente real en esta plataforma.
}

/// Lectura real del SO en este instante. `None` = NOT_MEASURED.
pub fn leer_memoria_libre() -> Option<MemoriaLibre> {
    leer_memoria_so()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum PresionMemoria {
    Normal,
    Presion,
    Critica,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct PresupuestoDinamico {
    pub presion: PresionMemoria,
    /// Base continua de `adaptativo` sobre la memoria libre real;
    /// los campos siguientes son esa base con topes de presión.
    pub continuo: PresupuestoContinuo,
    pub cache_mib: u64,
    pub arena_mib: u64,
    pub tile_px: u32,
    pub preview_escala: f64,
    pub hilos: usize,
    pub proxy: bool,
    /// Invariante: jamás < 1.
    pub final_escala: f64,
}

/// Muestreador con histéresis: entrar en presión exige fracción
/// disponible < 0.15 sostenida 3 muestras; salir exige > 0.22
/// sostenida 3. Crítica (< 0.07) entra al instante (proteger el
/// proceso) y sale a presión con > 0.12 sostenida. Sin oscilación
/// por una sola muestra ruidosa.
#[derive(Clone, Debug)]
pub struct MuestreadorMemoria {
    pub presion: PresionMemoria,
    pub muestras: u64,
    pub cambios: u64,
    racha: u32,
    candidata: Option<PresionMemoria>,
    ultima: Option<MemoriaLibre>,
}

impl Default for MuestreadorMemoria {
    fn default() -> Self {
        Self::nuevo()
    }
}

impl MuestreadorMemoria {
    pub fn nuevo() -> Self {
        Self {
            presion: PresionMemoria::Normal,
            muestras: 0,
            cambios: 0,
            racha: 0,
            candidata: None,
            ultima: None,
        }
    }

    fn nivel_objetivo(&self, fraccion: f64) -> PresionMemoria {
        match self.presion {
            PresionMemoria::Normal => {
                if fraccion < 0.07 {
                    PresionMemoria::Critica
                } else if fraccion < 0.15 {
                    PresionMemoria::Presion
                } else {
                    PresionMemoria::Normal
                }
            }
            PresionMemoria::Presion => {
                if fraccion < 0.07 {
                    PresionMemoria::Critica
                } else if fraccion > 0.22 {
                    PresionMemoria::Normal
                } else {
                    PresionMemoria::Presion
                }
            }
            PresionMemoria::Critica => {
                if fraccion > 0.22 {
                    PresionMemoria::Normal
                } else if fraccion > 0.12 {
                    PresionMemoria::Presion
                } else {
                    PresionMemoria::Critica
                }
            }
        }
    }

    /// Inyecta una muestra (real o de fixture) y devuelve la presión.
    pub fn observar(&mut self, m: MemoriaLibre) -> PresionMemoria {
        self.muestras += 1;
        self.ultima = Some(m);
        let objetivo = self.nivel_objetivo(m.fraccion_disponible());
        if objetivo == self.presion {
            self.racha = 0;
            self.candidata = None;
            return self.presion;
        }
        if objetivo == PresionMemoria::Critica {
            self.presion = objetivo;
            self.cambios += 1;
            self.racha = 0;
            self.candidata = None;
            return self.presion;
        }
        if self.candidata == Some(objetivo) {
            self.racha += 1;
        } else {
            self.candidata = Some(objetivo);
            self.racha = 1;
        }
        if self.racha >= 3 {
            self.presion = objetivo;
            self.cambios += 1;
            self.racha = 0;
            self.candidata = None;
        }
        self.presion
    }

    /// Lee del SO y observa. `None` = NOT_MEASURED en esta plataforma.
    pub fn muestrear(&mut self) -> Option<PresionMemoria> {
        leer_memoria_libre().map(|m| self.observar(m))
    }

    pub fn ultima(&self) -> Option<MemoriaLibre> {
        self.ultima
    }

    /// Presupuesto unificado: magnitud continua de
    /// `adaptativo::presupuesto_desde_disponible` (memoria libre
    /// real, interpolada, sin escalones) con topes estables según
    /// la presión con histéresis de este muestreador. La presión
    /// no recalcula la magnitud (eso duplicaría el planificador):
    /// solo acota preview/tile/caché y fuerza proxy para que una
    /// oscilación de memoria libre no haga oscilar la superficie.
    pub fn presupuesto_dinamico(&self, nucleos: usize) -> Option<PresupuestoDinamico> {
        let m = self.ultima?;
        let continuo = presupuesto_desde_disponible(Some(m.disponible_mib), nucleos);
        let (cache_tope, tile_tope, preview_tope, proxy) = match self.presion {
            PresionMemoria::Normal => (u64::MAX, u32::MAX, 1.0, continuo.proxy),
            PresionMemoria::Presion => (m.disponible_mib / 2, 512, 0.5, true),
            PresionMemoria::Critica => (m.disponible_mib / 4, 256, 0.25, true),
        };
        Some(PresupuestoDinamico {
            presion: self.presion,
            continuo,
            // Sin suelo: bajo presión extrema la caché jamás supera
            // la base continua ni la memoria realmente disponible.
            cache_mib: continuo.cache_mib.min(cache_tope),
            arena_mib: continuo.arena_mib,
            tile_px: continuo.tile_px.min(tile_tope),
            preview_escala: continuo.preview_escala.min(preview_tope),
            hilos: continuo.hilos,
            proxy,
            final_escala: continuo.final_escala,
        })
    }
}

// ------------------------------------------------------------ 2. Apple Silicon

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum EstadoMetal {
    /// Dispositivo Metal físico creado en macOS.
    MedidoEnHardware,
    /// No es macOS o no hay dispositivo: abstención nombrada.
    NotMeasured,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct PlataformaApple {
    pub es_macos: bool,
    pub es_apple_silicon: bool,
    /// `None` fuera de macOS (NOT_MEASURED); en macOS, real.
    pub memoria_unificada: Option<bool>,
    pub metal: EstadoMetal,
    pub estado: &'static str,
}

#[cfg(target_os = "macos")]
fn metal_disponible() -> bool {
    use std::ffi::c_void;
    #[link(name = "Metal", kind = "framework")]
    unsafe extern "C" {
        fn MTLCreateSystemDefaultDevice() -> *mut c_void;
    }
    // SAFETY: devuelve un dispositivo retenido o NULL. Se detecta una
    // sola vez por proceso y la referencia se conserva (no se libera)
    // para no depender del runtime ObjC sin dependencias.
    static DISPOSITIVO: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *DISPOSITIVO.get_or_init(|| unsafe { MTLCreateSystemDefaultDevice() as usize }) != 0
}

/// Detección Apple honesta: en Linux/Windows todo NOT_MEASURED.
pub fn detectar_apple() -> PlataformaApple {
    #[cfg(target_os = "macos")]
    {
        let silicon = cfg!(target_arch = "aarch64");
        let metal = if metal_disponible() {
            EstadoMetal::MedidoEnHardware
        } else {
            EstadoMetal::NotMeasured
        };
        PlataformaApple {
            es_macos: true,
            es_apple_silicon: silicon,
            memoria_unificada: Some(silicon),
            metal,
            estado: if metal == EstadoMetal::MedidoEnHardware {
                "MEDIDO_EN_HARDWARE"
            } else {
                "NOT_MEASURED"
            },
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        PlataformaApple {
            es_macos: false,
            es_apple_silicon: false,
            memoria_unificada: None,
            metal: EstadoMetal::NotMeasured,
            estado: "NOT_MEASURED",
        }
    }
}

// ------------------------------------------------------------ 3. kernels SIMD medidos

/// Kernel representativo de color: `y = clamp(x*g + o, 0, 1)` con
/// mul+add separados (sin FMA) sobre entradas finitas: cada carril
/// IEEE-754 da el mismo resultado que el escalar, bit a bit.
pub fn ganancia_escalar(datos: &mut [f32], g: f32, o: f32) {
    ganancia_escalar_ex(datos, g, o, true);
}

/// Ganancia escalar con clamp opcional: sin clamp es la operación
/// exacta del balance RGB por tramo (luz lineal puede superar 1).
pub fn ganancia_escalar_ex(datos: &mut [f32], g: f32, o: f32, clamp: bool) {
    for v in datos.iter_mut() {
        let y = *v * g + o;
        *v = if clamp { y.clamp(0.0, 1.0) } else { y };
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse4.2")]
unsafe fn ganancia_sse(datos: &mut [f32], g: f32, o: f32, clamp: bool) {
    use std::arch::x86_64::*;
    // SAFETY: el llamador verificó sse4.2 por detección runtime;
    // accesos acotados a bloques completos + cola escalar.
    unsafe {
        let (vg, vo, cero, uno) = (
            _mm_set1_ps(g),
            _mm_set1_ps(o),
            _mm_setzero_ps(),
            _mm_set1_ps(1.0),
        );
        let n = datos.len() / 4 * 4;
        let mut i = 0;
        while i < n {
            let x = _mm_loadu_ps(datos.as_ptr().add(i));
            let y = _mm_add_ps(_mm_mul_ps(x, vg), vo);
            let y = if clamp { _mm_min_ps(_mm_max_ps(y, cero), uno) } else { y };
            _mm_storeu_ps(datos.as_mut_ptr().add(i), y);
            i += 4;
        }
        ganancia_escalar_ex(&mut datos[n..], g, o, clamp);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn ganancia_avx2(datos: &mut [f32], g: f32, o: f32, clamp: bool) {
    use std::arch::x86_64::*;
    // SAFETY: el llamador verificó avx2 por detección runtime.
    unsafe {
        let (vg, vo, cero, uno) = (
            _mm256_set1_ps(g),
            _mm256_set1_ps(o),
            _mm256_setzero_ps(),
            _mm256_set1_ps(1.0),
        );
        let n = datos.len() / 8 * 8;
        let mut i = 0;
        while i < n {
            let x = _mm256_loadu_ps(datos.as_ptr().add(i));
            let y = _mm256_add_ps(_mm256_mul_ps(x, vg), vo);
            let y = if clamp {
                _mm256_min_ps(_mm256_max_ps(y, cero), uno)
            } else {
                y
            };
            _mm256_storeu_ps(datos.as_mut_ptr().add(i), y);
            i += 8;
        }
        ganancia_escalar_ex(&mut datos[n..], g, o, clamp);
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f")]
unsafe fn ganancia_avx512(datos: &mut [f32], g: f32, o: f32, clamp: bool) {
    use std::arch::x86_64::*;
    // SAFETY: el llamador verificó avx512f por detección runtime.
    unsafe {
        let (vg, vo, cero, uno) = (
            _mm512_set1_ps(g),
            _mm512_set1_ps(o),
            _mm512_setzero_ps(),
            _mm512_set1_ps(1.0),
        );
        let n = datos.len() / 16 * 16;
        let mut i = 0;
        while i < n {
            let x = _mm512_loadu_ps(datos.as_ptr().add(i));
            let y = _mm512_add_ps(_mm512_mul_ps(x, vg), vo);
            let y = if clamp {
                _mm512_min_ps(_mm512_max_ps(y, cero), uno)
            } else {
                y
            };
            _mm512_storeu_ps(datos.as_mut_ptr().add(i), y);
            i += 16;
        }
        ganancia_escalar_ex(&mut datos[n..], g, o, clamp);
    }
}

/// Rutas realmente ejecutables en esta CPU (detección runtime).
pub fn rutas_disponibles() -> Vec<Simd> {
    let mut v = vec![Simd::Escalar];
    #[cfg(target_arch = "x86_64")]
    {
        if std::is_x86_feature_detected!("sse4.2") {
            v.push(Simd::Sse42);
        }
        if std::is_x86_feature_detected!("avx2") {
            v.push(Simd::Avx2);
        }
        if std::is_x86_feature_detected!("avx512f") {
            v.push(Simd::Avx512);
        }
    }
    // NEON: detectado por adaptativo en aarch64, kernel no medido
    // aquí (NOT_MEASURED); no se finge ejecución.
    v
}

/// Ejecuta el kernel por la ruta pedida. `false` si la ruta no está
/// disponible en esta CPU (abstención, no sustitución silenciosa).
pub fn ganancia_ruta(ruta: Simd, datos: &mut [f32], g: f32, o: f32) -> bool {
    ganancia_ruta_ex(ruta, datos, g, o, true)
}

/// Como [`ganancia_ruta`] con clamp opcional. Es el kernel de
/// píxel real del balance de color: la ruta elegida por latencia
/// medida cambia la instrucción ejecutada, con paridad bit-exacta
/// frente al escalar en ambas variantes (mul+add sin FMA).
pub fn ganancia_ruta_ex(ruta: Simd, datos: &mut [f32], g: f32, o: f32, clamp: bool) -> bool {
    match ruta {
        Simd::Escalar => {
            ganancia_escalar_ex(datos, g, o, clamp);
            true
        }
        #[cfg(target_arch = "x86_64")]
        Simd::Sse42 if std::is_x86_feature_detected!("sse4.2") => {
            // SAFETY: feature verificada justo arriba.
            unsafe { ganancia_sse(datos, g, o, clamp) };
            true
        }
        #[cfg(target_arch = "x86_64")]
        Simd::Avx2 if std::is_x86_feature_detected!("avx2") => {
            // SAFETY: feature verificada justo arriba.
            unsafe { ganancia_avx2(datos, g, o, clamp) };
            true
        }
        #[cfg(target_arch = "x86_64")]
        Simd::Avx512 if std::is_x86_feature_detected!("avx512f") => {
            // SAFETY: feature verificada justo arriba.
            unsafe { ganancia_avx512(datos, g, o, clamp) };
            true
        }
        _ => false,
    }
}

/// Producto punto escalar (referencia). La reducción SIMD reordena
/// sumas: tolerancia relativa declarada 1e-5, no bit-exacta.
pub fn producto_punto_escalar(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

pub const TOLERANCIA_PRODUCTO_PUNTO: f64 = 1e-5;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct ResultadoKernel {
    pub ruta: Simd,
    pub elementos: usize,
    pub repeticiones: usize,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    /// Error máximo absoluto vs escalar (0.0 = bit-exacto).
    pub error_max: f64,
    pub bit_exacto: bool,
}

/// Banco real: ejecuta cada ruta disponible sobre la misma entrada
/// determinista, verifica contra el escalar y mide p50/p95/p99.
pub fn banco_kernels(elementos: usize, repeticiones: usize) -> Vec<ResultadoKernel> {
    let n = elementos.max(64);
    let reps = repeticiones.max(3);
    let mut generador = crate::telemetria::GeneradorDeterminista::nuevo(0xED17);
    let mut entrada = vec![0f32; n];
    generador.llenar(&mut entrada);
    let (g, o) = (1.37f32, -0.11f32);
    let mut referencia = entrada.clone();
    ganancia_escalar(&mut referencia, g, o);
    let mut salida = Vec::new();
    for ruta in rutas_disponibles() {
        let mut trabajo = entrada.clone();
        assert!(ganancia_ruta(ruta, &mut trabajo, g, o));
        let error_max = trabajo
            .iter()
            .zip(&referencia)
            .map(|(a, b)| f64::from((a - b).abs()))
            .fold(0.0f64, f64::max);
        let bit_exacto = trabajo
            .iter()
            .zip(&referencia)
            .all(|(a, b)| a.to_bits() == b.to_bits());
        // Calentamiento no medido: fuera ruido de primera ejecución.
        trabajo.copy_from_slice(&entrada);
        let _ = ganancia_ruta(ruta, std::hint::black_box(&mut trabajo), g, o);
        let mut tiempos = Vec::with_capacity(reps);
        for _ in 0..reps {
            trabajo.copy_from_slice(&entrada);
            let t0 = std::time::Instant::now();
            let ok = ganancia_ruta(ruta, std::hint::black_box(&mut trabajo), g, o);
            tiempos.push(t0.elapsed().as_secs_f64() * 1000.0);
            std::hint::black_box(ok);
            std::hint::black_box(&trabajo);
        }
        let r = resumir_banco(&tiempos, f64::MAX).expect("tiempos válidos");
        salida.push(ResultadoKernel {
            ruta,
            elementos: n,
            repeticiones: reps,
            p50_ms: r.p50_ms,
            p95_ms: r.p95_ms,
            p99_ms: r.p99_ms,
            error_max,
            bit_exacto,
        });
    }
    salida
}

/// La ruta elegida es la medida más rápida en p95 entre las
/// correctas; si AVX-512 pierde en esta CPU, no se elige.
pub fn elegir_ruta_medida(resultados: &[ResultadoKernel]) -> Option<Simd> {
    resultados
        .iter()
        .filter(|r| r.bit_exacto)
        .min_by(|a, b| a.p95_ms.total_cmp(&b.p95_ms))
        .map(|r| r.ruta)
}

/// Selector del planificador alimentado por el banco, no por la
/// jerarquía supuesta de `adaptativo::detectar`.
#[derive(Clone, Debug, Serialize)]
pub struct SelectorKernel {
    pub ruta_elegida: Simd,
    pub resultados: Vec<ResultadoKernel>,
    pub cpu: String,
}

pub fn nombre_cpu() -> String {
    #[cfg(target_os = "linux")]
    {
        if let Ok(cpuinfo) = std::fs::read_to_string("/proc/cpuinfo")
            && let Some(linea) = cpuinfo.lines().find(|l| l.starts_with("model name"))
            && let Some((_, nombre)) = linea.split_once(':')
        {
            return nombre.trim().to_string();
        }
    }
    format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS)
}

impl SelectorKernel {
    pub fn medir(elementos: usize, repeticiones: usize) -> Self {
        let resultados = banco_kernels(elementos, repeticiones);
        Self {
            ruta_elegida: elegir_ruta_medida(&resultados).unwrap_or(Simd::Escalar),
            resultados,
            cpu: nombre_cpu(),
        }
    }
}


// ------------------------------------------------- 3b. adaptador GPU / VRAM

/// Adaptador gráfico detectado por el sistema, sin que el llamador
/// declare GPU. Solo se afirma lo leído: en Linux, sysfs DRM
/// (`/sys/class/drm/card*/device/{vendor,device,mem_info_vram_total}`,
/// este último en AMDGPU); en macOS, Metal físico ya sondeado
/// arriba (memoria unificada, sin VRAM separada que inventar); en
/// el resto, abstención nombrada `NOT_MEASURED` con causa. El
/// presupuesto VRAM aplicado a la cola sale de aquí o no existe:
/// nunca de una cifra supuesta.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum EstadoAdaptador {
    Detectado {
        nombre: String,
        /// VRAM total leída del adaptador; `None` = adaptador
        /// presente pero VRAM no legible (integrada/unificada o
        /// driver sin sysfs): presupuesto VRAM sigue NOT_MEASURED.
        vram_total_mib: Option<u64>,
        fuente: &'static str,
    },
    Abstencion {
        causa: String,
    },
}

impl EstadoAdaptador {
    /// Presupuesto VRAM aplicable (75 % del total leído; el resto
    /// es presentación/driver). `None` = NOT_MEASURED: ninguna
    /// etapa puede retener VRAM en la cola.
    pub fn vram_presupuesto_mib(&self) -> Option<u64> {
        match self {
            EstadoAdaptador::Detectado {
                vram_total_mib: Some(total),
                ..
            } => Some(total * 3 / 4),
            _ => None,
        }
    }
    pub fn descripcion(&self) -> String {
        match self {
            EstadoAdaptador::Detectado {
                nombre,
                vram_total_mib: Some(total),
                fuente,
            } => format!(
                "adaptador detectado {nombre} vía {fuente}: VRAM total {total} MiB, presupuesto aplicado {} MiB (75 %)",
                total * 3 / 4
            ),
            EstadoAdaptador::Detectado {
                nombre, fuente, ..
            } => format!(
                "adaptador detectado {nombre} vía {fuente}: VRAM NOT_MEASURED (no legible; integrada/unificada o driver sin exposición), presupuesto VRAM 0 en cola"
            ),
            EstadoAdaptador::Abstencion { causa } => {
                format!("VRAM NOT_MEASURED: {causa}; presupuesto VRAM 0 en cola")
            }
        }
    }
}

/// Nombre de vendor PCI conocido; desconocido se nombra por id.
pub fn nombre_vendor_pci(vendor: &str) -> String {
    match vendor.trim().to_ascii_lowercase().as_str() {
        "0x10de" => "NVIDIA".into(),
        "0x1002" => "AMD".into(),
        "0x8086" => "Intel".into(),
        "0x106b" => "Apple".into(),
        otro => format!("vendor PCI {otro}"),
    }
}

/// Bytes sysfs (`mem_info_vram_total`) a MiB; basura o 0 = None.
pub fn parse_vram_sysfs(texto: &str) -> Option<u64> {
    let bytes: u64 = texto.trim().parse().ok()?;
    (bytes > 0).then_some(bytes / (1024 * 1024))
}

/// Detecta el adaptador sin declaración del llamador.
pub fn detectar_adaptador() -> EstadoAdaptador {
    #[cfg(target_os = "linux")]
    {
        if let Ok(entradas) = std::fs::read_dir("/sys/class/drm") {
            let mut tarjetas: Vec<_> = entradas
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .is_some_and(|n| n.to_string_lossy().starts_with("card"))
                        && !p.to_string_lossy().contains('-')
                })
                .collect();
            tarjetas.sort();
            for tarjeta in tarjetas {
                let dev = tarjeta.join("device");
                let Ok(vendor) = std::fs::read_to_string(dev.join("vendor")) else {
                    continue;
                };
                let device = std::fs::read_to_string(dev.join("device"))
                    .map(|d| d.trim().to_string())
                    .unwrap_or_default();
                let vram = std::fs::read_to_string(dev.join("mem_info_vram_total"))
                    .ok()
                    .and_then(|t| parse_vram_sysfs(&t));
                return EstadoAdaptador::Detectado {
                    nombre: format!("{} {device}", nombre_vendor_pci(&vendor)),
                    vram_total_mib: vram,
                    fuente: "sysfs DRM",
                };
            }
        }
        return EstadoAdaptador::Abstencion {
            causa: "sin adaptador DRM en /sys/class/drm (VM sin GPU física o sin driver DRM cargado)"
                .into(),
        };
    }
    #[cfg(target_os = "macos")]
    {
        if metal_disponible() {
            return EstadoAdaptador::Detectado {
                nombre: "Apple Metal".into(),
                vram_total_mib: None,
                fuente: "Metal (memoria unificada)",
            };
        }
        return EstadoAdaptador::Abstencion {
            causa: "Metal no creó dispositivo físico en esta máquina".into(),
        };
    }
    #[allow(unreachable_code)]
    EstadoAdaptador::Abstencion {
        causa: format!(
            "detección de adaptador no implementada en {}; el harness edit-gpu-cert (wgpu/DX12/Vulkan) es la vía de certificación en esta plataforma",
            std::env::consts::OS
        ),
    }
}

// ------------------------------------------------------------ 4. cola transversal

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Dominio {
    Audio,
    Color,
    Vfx,
    Render,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum ClaseTarea {
    /// Audio en tiempo real: primero siempre.
    TiempoReal = 0,
    /// Preview interactiva (color/VFX visibles).
    Preview = 1,
    /// Render/exportación en fondo.
    Fondo = 2,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct TareaTransversal {
    pub id: u64,
    pub dominio: Dominio,
    pub clase: ClaseTarea,
    pub llegada_ns: u64,
    pub deadline_ns: Option<u64>,
    pub coste_estimado_ns: u64,
    pub memoria_mib: u64,
    /// Generación de la petición (preview/scrub): cancelar una
    /// generación retira sus tareas en cola sin tocar las demás.
    pub generacion: u64,
    /// VRAM que la tarea retiene mientras espera/ejecuta; 0 en CPU.
    pub vram_mib: u64,
}

/// Una sola cola/presupuesto para color/VFX/audio/render.
/// Orden: clase efectiva (con aging) → deadline → llegada → id.
/// Aging: cada `aging_ns` de espera baja la clase efectiva un
/// escalón, con suelo Preview para no-RT (el audio RT nunca es
/// desplazado, pero Fondo alcanza a Preview y gana por antigüedad
/// frente a preview recién llegada: sin inanición).
/// Backpressure: capacidad total y presupuesto de memoria; todo
/// rechazo se cuenta por dominio, nunca se bloquea ni se pierde
/// en silencio.
#[derive(Clone, Debug)]
pub struct ColaTransversal {
    memoria_max_mib: u64,
    vram_max_mib: u64,
    aging_ns: u64,
    /// Almacén y backpressure de capacidad compartidos con
    /// `adaptativo` (única cola acotada del crate).
    cola: ColaAcotada<TareaTransversal>,
    rechazadas_memoria: u64,
    rechazadas_vram: u64,
    pub canceladas: u64,
    pub rechazadas: u64,
    pub rechazadas_por_dominio: [u64; 4],
    pub admitidas: u64,
    pub servidas_por_dominio: [u64; 4],
}

fn indice_dominio(d: Dominio) -> usize {
    match d {
        Dominio::Audio => 0,
        Dominio::Color => 1,
        Dominio::Vfx => 2,
        Dominio::Render => 3,
    }
}

impl ColaTransversal {
    pub fn nueva(capacidad: usize, memoria_max_mib: u64, aging_ns: u64) -> Self {
        Self::con_presupuestos(capacidad, memoria_max_mib, u64::MAX, aging_ns)
    }

    /// Con presupuesto VRAM explícito además del RAM: una tarea
    /// GPU que no cabe en VRAM se rechaza contada, no se encola
    /// esperando un OOM.
    pub fn con_presupuestos(
        capacidad: usize,
        memoria_max_mib: u64,
        vram_max_mib: u64,
        aging_ns: u64,
    ) -> Self {
        Self {
            memoria_max_mib,
            vram_max_mib,
            aging_ns: aging_ns.max(1),
            cola: ColaAcotada::nueva(capacidad),
            rechazadas_memoria: 0,
            rechazadas_vram: 0,
            canceladas: 0,
            rechazadas: 0,
            rechazadas_por_dominio: [0; 4],
            admitidas: 0,
            servidas_por_dominio: [0; 4],
        }
    }

    pub fn len(&self) -> usize {
        self.cola.len()
    }
    pub fn is_empty(&self) -> bool {
        self.cola.is_empty()
    }
    /// Ajusta admisión sin vaciar ni duplicar la cola. Si baja el límite
    /// se drenan primero las tareas admitidas antes de aceptar más.
    pub fn aplicar_presupuesto(&mut self, p: &PresupuestoDinamico) {
        self.memoria_max_mib = p.arena_mib;
    }

    pub fn memoria_en_cola_mib(&self) -> u64 {
        self.cola.iter().map(|t| t.memoria_mib).sum()
    }

    pub fn vram_en_cola_mib(&self) -> u64 {
        self.cola.iter().map(|t| t.vram_mib).sum()
    }

    pub fn presupuestos(&self) -> (u64, u64) {
        (self.memoria_max_mib, self.vram_max_mib)
    }

    /// Cancelación generacional: retira de la cola las tareas de
    /// `generacion` (p. ej. el scrub que ya no se va a mostrar) y
    /// devuelve cuántas cayeron. Lo ya extraído no se toca: el
    /// llamador comprueba su generación al publicar.
    pub fn cancelar_generacion(&mut self, generacion: u64) -> usize {
        self.cancelar_si(|t| t.generacion == generacion)
    }

    /// Retira todo lo anterior a `generacion` (latest-wins).
    pub fn cancelar_anteriores_a(&mut self, generacion: u64) -> usize {
        self.cancelar_si(|t| t.generacion < generacion)
    }

    /// Retira tareas concretas por id (rollback de una admisión
    /// por tiles que sufrió backpressure a mitad: ningún cuadro
    /// parcial queda encolado). Cuenta como canceladas.
    pub fn cancelar_ids(&mut self, ids: &[u64]) -> usize {
        self.cancelar_si(|t| ids.contains(&t.id))
    }

    /// Marca servida una generación entera ya ejecutada (los
    /// tiles restantes del cuadro renderizado): retira sin contar
    /// cancelación y suma a servidas por dominio.
    pub fn completar_generacion(&mut self, generacion: u64) -> usize {
        let mut retiradas = 0usize;
        let mut i = 0usize;
        while i < self.cola.len() {
            let tarea = self.cola.iter().nth(i).copied();
            match tarea {
                Some(t) if t.generacion == generacion => {
                    self.cola.remover(i);
                    self.servidas_por_dominio[indice_dominio(t.dominio)] += 1;
                    retiradas += 1;
                }
                _ => i += 1,
            }
        }
        retiradas
    }

    fn cancelar_si(&mut self, predicado: impl Fn(&TareaTransversal) -> bool) -> usize {
        let mut retiradas = 0usize;
        let mut i = 0usize;
        while i < self.cola.len() {
            if self.cola.iter().nth(i).is_some_and(&predicado) {
                self.cola.remover(i);
                retiradas += 1;
            } else {
                i += 1;
            }
        }
        self.canceladas += retiradas as u64;
        retiradas
    }

    pub fn empujar(&mut self, t: TareaTransversal) -> Result<(), TareaTransversal> {
        let sin_vram = self.vram_en_cola_mib().saturating_add(t.vram_mib) > self.vram_max_mib;
        if sin_vram {
            self.rechazadas_vram += 1;
            self.rechazadas =
                self.cola.rechazados + self.rechazadas_memoria + self.rechazadas_vram;
            self.rechazadas_por_dominio[indice_dominio(t.dominio)] += 1;
            return Err(t);
        }
        let sin_memoria =
            self.memoria_en_cola_mib().saturating_add(t.memoria_mib) > self.memoria_max_mib;
        if sin_memoria {
            self.rechazadas_memoria += 1;
            self.rechazadas =
                self.cola.rechazados + self.rechazadas_memoria + self.rechazadas_vram;
            self.rechazadas_por_dominio[indice_dominio(t.dominio)] += 1;
            return Err(t);
        }
        match self.cola.empujar(t) {
            Ok(()) => {
                self.admitidas += 1;
                Ok(())
            }
            Err(t) => {
                // Rechazo de capacidad contado por ColaAcotada.
                self.rechazadas =
                    self.cola.rechazados + self.rechazadas_memoria + self.rechazadas_vram;
                self.rechazadas_por_dominio[indice_dominio(t.dominio)] += 1;
                Err(t)
            }
        }
    }

    fn clase_efectiva(&self, t: &TareaTransversal, ahora_ns: u64) -> u8 {
        let base = t.clase as u8;
        if base == 0 {
            return 0;
        }
        let espera = ahora_ns.saturating_sub(t.llegada_ns);
        let escalones = (espera / self.aging_ns).min(u64::from(base - 1)) as u8;
        base - escalones // suelo 1: nunca desplaza audio RT
    }

    /// Extrae la siguiente tarea según prioridad/deadline/aging.
    pub fn siguiente(&mut self, ahora_ns: u64) -> Option<TareaTransversal> {
        if self.cola.is_empty() {
            return None;
        }
        let items: Vec<TareaTransversal> = self.cola.iter().copied().collect();
        let mut mejor = 0usize;
        for i in 1..items.len() {
            let (a, b) = (items[i], items[mejor]);
            let clave = |t: &TareaTransversal| {
                (
                    self.clase_efectiva(t, ahora_ns),
                    t.deadline_ns.unwrap_or(u64::MAX),
                    t.llegada_ns,
                    t.id,
                )
            };
            if clave(&a) < clave(&b) {
                mejor = i;
            }
        }
        let t = self.cola.remover(mejor).expect("índice en cola");
        self.servidas_por_dominio[indice_dominio(t.dominio)] += 1;
        Some(t)
    }

    /// Reparte una ventana de tiempo entre dominios según la demanda
    /// en cola: audio RT primero (tope 70 % si otros esperan),
    /// resto ponderado color/VFX/render 3/3/2 con suelo del 10 %
    /// del resto para render con demanda (anti-inanición también
    /// en presupuesto). Suma ≤ ventana, determinista.
    pub fn repartir_ventana(&self, ventana_ns: u64) -> [(Dominio, u64); 4] {
        let dominios = [
            Dominio::Audio,
            Dominio::Color,
            Dominio::Vfx,
            Dominio::Render,
        ];
        let demanda = |d: Dominio| -> u64 {
            self.cola
                .iter()
                .filter(|t| t.dominio == d)
                .map(|t| t.coste_estimado_ns)
                .sum()
        };
        let demandas: [u64; 4] = dominios.map(demanda);
        let mut asignado = [0u64; 4];
        let otros_con_demanda = demandas[1..].iter().any(|&d| d > 0);
        let tope_audio = if otros_con_demanda {
            ventana_ns * 7 / 10
        } else {
            ventana_ns
        };
        asignado[0] = demandas[0].min(tope_audio);
        let resto = ventana_ns - asignado[0];
        let pesos = [3u64, 3, 2];
        let peso_total: u64 = (0..3)
            .filter(|&i| demandas[i + 1] > 0)
            .map(|i| pesos[i])
            .sum();
        if resto > 0 && peso_total > 0 {
            for i in 0..3 {
                if demandas[i + 1] > 0 {
                    asignado[i + 1] = (resto * pesos[i] / peso_total).min(demandas[i + 1]);
                }
            }
            // Suelo render: 10 % del resto si tiene demanda y cupo.
            if demandas[3] > 0 {
                let suelo = (resto / 10).min(demandas[3]);
                if asignado[3] < suelo {
                    let falta = suelo - asignado[3];
                    // Se toma del mayor asignado no-render con margen.
                    let donante = (1..3).max_by_key(|&i| asignado[i]);
                    if let Some(d) = donante {
                        let quita = falta.min(asignado[d]);
                        asignado[d] -= quita;
                        asignado[3] += quita;
                    }
                }
            }
            // Sobrante por topes de demanda: al primero con demanda
            // insatisfecha en orden color, VFX, render, audio.
            let mut sobrante = ventana_ns - asignado.iter().sum::<u64>();
            for i in [1usize, 2, 3, 0] {
                if sobrante == 0 {
                    break;
                }
                let margen = demandas[i].saturating_sub(asignado[i]);
                let extra = margen.min(sobrante);
                asignado[i] += extra;
                sobrante -= extra;
            }
        }
        [
            (dominios[0], asignado[0]),
            (dominios[1], asignado[1]),
            (dominios[2], asignado[2]),
            (dominios[3], asignado[3]),
        ]
    }
}

// ------------------------------------------------------------ 5. Pareto físico + RAPL

#[derive(Clone, Copy, Debug, Serialize)]
pub struct LecturaRapl {
    pub energia_uj: u64,
    pub rango_max_uj: Option<u64>,
    pub zona: &'static str,
}

/// Parser puro de `energy_uj` (fixture-testable).
pub fn parse_energy_uj(texto: &str) -> Option<u64> {
    texto.trim().parse::<u64>().ok()
}

/// Lee la primera zona RAPL legible de `/sys/class/powercap`.
/// En esta VM el directorio está vacío → `None` = NOT_MEASURED.
pub fn leer_rapl() -> Option<LecturaRapl> {
    let entradas = std::fs::read_dir("/sys/class/powercap").ok()?;
    for entrada in entradas.flatten() {
        let ruta = entrada.path();
        let nombre = entrada.file_name().to_string_lossy().into_owned();
        if !nombre.starts_with("intel-rapl:") || nombre.matches(':').count() != 1 {
            continue;
        }
        let energia = std::fs::read_to_string(ruta.join("energy_uj"))
            .ok()
            .and_then(|s| parse_energy_uj(&s))?;
        let rango = std::fs::read_to_string(ruta.join("max_energy_range_uj"))
            .ok()
            .and_then(|s| parse_energy_uj(&s));
        return Some(LecturaRapl {
            energia_uj: energia,
            rango_max_uj: rango,
            zona: "intel-rapl",
        });
    }
    None
}

/// Delta de energía con wraparound del contador RAPL.
pub fn delta_energia_j(antes: &LecturaRapl, despues: &LecturaRapl) -> Option<f64> {
    let delta_uj = if despues.energia_uj >= antes.energia_uj {
        despues.energia_uj - antes.energia_uj
    } else {
        let rango = antes.rango_max_uj.or(despues.rango_max_uj)?;
        rango.saturating_sub(antes.energia_uj) + despues.energia_uj
    };
    Some(delta_uj as f64 / 1e6)
}

/// Mide energía real alrededor de un trabajo. `None` si RAPL no es
/// legible: NOT_MEASURED, jamás vatios inventados.
pub fn medir_energia_j<F: FnOnce()>(trabajo: F) -> Option<f64> {
    let antes = leer_rapl()?;
    trabajo();
    let despues = leer_rapl()?;
    delta_energia_j(&antes, &despues)
}

#[derive(Clone, Debug, Serialize)]
pub struct CandidatoFisico {
    pub nombre: String,
    pub ruta: Simd,
    pub hilos: usize,
    pub tile_px: u32,
    /// Latencias medidas (banco real), no modelo.
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub memoria_mib: f64,
    /// Energía medida por RAPL; `None` = NOT_MEASURED.
    pub energia_j: Option<f64>,
    pub final_escala: f64,
}

/// Candidatos desde el banco de kernels: latencia = medición real
/// por ruta; memoria = búfer de trabajo; energía solo si RAPL
/// midió durante el banco (el llamador la pasa, no se estima).
pub fn candidatos_desde_banco(
    resultados: &[ResultadoKernel],
    energia_j: Option<f64>,
) -> Vec<CandidatoFisico> {
    resultados
        .iter()
        .map(|r| CandidatoFisico {
            nombre: format!("kernel-{:?}", r.ruta),
            ruta: r.ruta,
            hilos: 1,
            tile_px: 0,
            p50_ms: r.p50_ms,
            p95_ms: r.p95_ms,
            p99_ms: r.p99_ms,
            memoria_mib: (r.elementos * 4) as f64 / 1_048_576.0,
            energia_j,
            final_escala: 1.0,
        })
        .collect()
}

/// Frente Pareto físico delegando la dominancia en la única
/// implementación medida del crate, `adaptativo::pareto_medido`
/// (p95 + memoria + energía cuando ambos candidatos la tienen
/// medida). Aquí solo se convierte el candidato (ruta/nombre/p50/
/// p99 no entran en la dominancia) y se declara el estado de la
/// energía: `MEDIDO_RAPL` solo si **todos** la traen medida; si
/// falta en alguno, `NOT_MEASURED` aunque el frente se calcule.
pub fn pareto_fisico(
    cs: &[CandidatoFisico],
    memoria_max_mib: f64,
) -> (Vec<CandidatoFisico>, &'static str) {
    let medidos: Vec<CandidatoMedido> = cs
        .iter()
        .map(|c| CandidatoMedido {
            tile_px: c.tile_px,
            hilos: c.hilos,
            preview_escala: 1.0,
            final_escala: c.final_escala,
            muestras: 0,
            tiempo_p95_ms: c.p95_ms,
            memoria_mib: c.memoria_mib,
            energia_j: c.energia_j,
        })
        .collect();
    let frente = pareto_medido(&medidos, memoria_max_mib);
    // Reasociar por la tupla que entró en la dominancia, consumiendo
    // multiplicidades: candidatos idénticos en esa tupla son
    // intercambiables para el frente.
    let mut restantes: Vec<&CandidatoFisico> = cs.iter().collect();
    let mut salida = Vec::with_capacity(frente.len());
    for f in &frente {
        if let Some(pos) = restantes.iter().position(|c| {
            c.tile_px == f.tile_px
                && c.hilos == f.hilos
                && c.p95_ms == f.tiempo_p95_ms
                && c.memoria_mib == f.memoria_mib
                && c.energia_j == f.energia_j
                && c.final_escala == f.final_escala
        }) {
            salida.push(restantes.remove(pos).clone());
        }
    }
    let ok: Vec<_> = cs
        .iter()
        .filter(|c| c.memoria_mib <= memoria_max_mib && c.final_escala == 1.0)
        .collect();
    let con_energia = !ok.is_empty() && ok.iter().all(|c| c.energia_j.is_some());
    (
        salida,
        if con_energia {
            "MEDIDO_RAPL"
        } else {
            "NOT_MEASURED"
        },
    )
}

/// Selección bajo presupuesto: entre los que cumplen p95 y memoria
/// con final_escala=1, el de menor p99 (cola, no media).
pub fn elegir_bajo_presupuesto(
    cs: &[CandidatoFisico],
    p95_max_ms: f64,
    memoria_max_mib: f64,
) -> Option<&CandidatoFisico> {
    cs.iter()
        .filter(|c| {
            c.final_escala == 1.0 && c.p95_ms <= p95_max_ms && c.memoria_mib <= memoria_max_mib
        })
        .min_by(|a, b| a.p99_ms.total_cmp(&b.p99_ms))
}

// ------------------------------------------------- puente unificado

/// Vuelca un resultado de banco en `telemetria::Telemetria`: el
/// p95 medido como muestra de CPU y, solo si RAPL midió energía
/// durante un intervalo conocido, los vatios medios como consumo
/// de sensor. Sin energía o sin duración: consumo NOT_MEASURED,
/// jamás estimado desde el modelo de `adaptativo::candidatos`.
pub fn registrar_en_telemetria(
    telemetria: &mut crate::telemetria::Telemetria,
    resultado: &ResultadoKernel,
    energia_j: Option<f64>,
    duracion_s: Option<f64>,
) {
    telemetria.registrar(crate::telemetria::MuestraFotograma {
        cpu_ms: resultado.p95_ms,
        gpu_ms: None,
        bytes_movidos: (resultado.elementos * 4) as u64,
    });
    if let (Some(j), Some(s)) = (energia_j, duracion_s)
        && j.is_finite()
        && j >= 0.0
        && s.is_finite()
        && s > 0.0
    {
        telemetria.registrar_consumo_sensor(j / s);
    }
}

/// Muestra única del planificador transversal: hardware y
/// presupuesto continuo de `adaptativo`, memoria libre FFI y
/// Apple/Metal de este módulo, RSS/CPU de proceso de `telemetria`
/// (vía `adaptativo::muestra_real`) y estado RAPL nombrado.
#[derive(Clone, Debug, Serialize)]
pub struct MuestraFisica {
    pub real: crate::adaptativo::MuestraReal,
    pub memoria_libre: Option<MemoriaLibre>,
    pub apple: PlataformaApple,
    /// `MEDIDO_RAPL` si la zona es legible ahora; si no,
    /// `NOT_MEASURED`.
    pub rapl_estado: &'static str,
}

pub fn muestra_fisica() -> MuestraFisica {
    MuestraFisica {
        real: crate::adaptativo::muestra_real(),
        memoria_libre: leer_memoria_libre(),
        apple: detectar_apple(),
        rapl_estado: if leer_rapl().is_some() {
            "MEDIDO_RAPL"
        } else {
            "NOT_MEASURED"
        },
    }
}

// ------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;

    fn memoria(total: u64, disponible: u64) -> MemoriaLibre {
        MemoriaLibre {
            total_mib: total,
            disponible_mib: disponible,
            libre_mib: None,
            fuente: FuenteMemoria::ProcMeminfo,
            unificada: false,
        }
    }

    #[test]
    fn parser_meminfo_fixture_y_abstencion() {
        let fixture = "MemTotal: 16384000 kB\nMemFree: 1024000 kB\nMemAvailable: 8192000 kB\nBuffers: 512000 kB\n";
        let m = parse_meminfo(fixture).unwrap();
        assert_eq!(m.total_mib, 16000);
        assert_eq!(m.disponible_mib, 8000);
        assert_eq!(m.libre_mib, Some(1000));
        assert!((m.fraccion_disponible() - 0.5).abs() < 1e-9);
        // Sin MemAvailable no se sustituye por MemFree.
        assert!(parse_meminfo("MemTotal: 16384000 kB\nMemFree: 1024000 kB\n").is_none());
        assert!(parse_meminfo("basura").is_none());
        // Disponible > total se acota.
        let m2 = parse_meminfo("MemTotal: 1024000 kB\nMemAvailable: 2048000 kB\n").unwrap();
        assert_eq!(m2.disponible_mib, m2.total_mib);
    }

    #[test]
    fn cgroup_acota_disponible() {
        let m = memoria(16000, 8000);
        let acotada = acotar_cgroup(m, Some(2 * 1_073_741_824), Some(1_610_612_736));
        assert_eq!(acotada.disponible_mib, 512);
        assert_eq!(acotar_cgroup(m, None, None).disponible_mib, 8000);
    }

    #[test]
    fn lectura_real_so_acotada() {
        // En Linux debe medir de verdad; fuera, abstención válida.
        if cfg!(target_os = "linux") {
            let m = leer_memoria_libre().expect("MemAvailable real en Linux");
            assert!(m.total_mib > 0 && m.disponible_mib <= m.total_mib);
            assert_eq!(m.fuente, FuenteMemoria::ProcMeminfo);
            eprintln!(
                "memoria real: total={} MiB disponible={} MiB libre={:?} MiB",
                m.total_mib, m.disponible_mib, m.libre_mib
            );
        }
    }

    #[test]
    fn histeresis_presion_sin_oscilacion() {
        let mut s = MuestreadorMemoria::nuevo();
        // Una sola muestra baja no cambia (hace falta racha de 3).
        assert_eq!(s.observar(memoria(16000, 1600)), PresionMemoria::Normal); // 10 %
        assert_eq!(s.observar(memoria(16000, 8000)), PresionMemoria::Normal);
        for _ in 0..3 {
            s.observar(memoria(16000, 1600));
        }
        assert_eq!(s.presion, PresionMemoria::Presion);
        // Banda muerta 15-22 %: se mantiene en presión.
        for _ in 0..5 {
            assert_eq!(s.observar(memoria(16000, 2880)), PresionMemoria::Presion); // 18 %
        }
        // Salida solo con >22 % sostenido.
        s.observar(memoria(16000, 4800));
        s.observar(memoria(16000, 4800));
        assert_eq!(s.presion, PresionMemoria::Presion);
        s.observar(memoria(16000, 4800));
        assert_eq!(s.presion, PresionMemoria::Normal);
        // Crítica entra al instante.
        assert_eq!(s.observar(memoria(16000, 800)), PresionMemoria::Critica); // 5 %
        assert_eq!(s.cambios, 3);
    }

    #[test]
    fn presupuesto_dinamico_reacciona_y_preserva_final() {
        let mut s = MuestreadorMemoria::nuevo();
        s.observar(memoria(16384, 8192));
        let normal = s.presupuesto_dinamico(8).unwrap();
        for _ in 0..3 {
            s.observar(memoria(16384, 1638)); // 10 %
        }
        let presion = s.presupuesto_dinamico(8).unwrap();
        assert!(presion.cache_mib < normal.cache_mib);
        assert!(presion.tile_px < normal.tile_px);
        assert!(presion.preview_escala < normal.preview_escala);
        assert!(presion.proxy);
        assert!(presion.cache_mib <= 1638 / 2);
        s.observar(memoria(16384, 819)); // 5 % crítica
        let critica = s.presupuesto_dinamico(8).unwrap();
        assert!(critica.cache_mib <= presion.cache_mib);
        for p in [normal, presion, critica] {
            assert_eq!(p.final_escala, 1.0);
        }
    }

    #[test]
    fn apple_honesto_fuera_de_macos() {
        let a = detectar_apple();
        if cfg!(target_os = "macos") {
            assert!(a.es_macos && a.memoria_unificada.is_some());
        } else {
            assert!(!a.es_macos && !a.es_apple_silicon);
            assert_eq!(a.memoria_unificada, None);
            assert_eq!(a.metal, EstadoMetal::NotMeasured);
            assert_eq!(a.estado, "NOT_MEASURED");
        }
    }

    #[test]
    fn kernels_bit_exactos_y_ruta_medida() {
        let resultados = banco_kernels(1 << 20, 31);
        eprintln!("CPU: {}", nombre_cpu());
        for r in &resultados {
            eprintln!(
                "kernel {:?}: p50={:.4} ms p95={:.4} ms p99={:.4} ms error_max={} bit_exacto={}",
                r.ruta, r.p50_ms, r.p95_ms, r.p99_ms, r.error_max, r.bit_exacto
            );
            assert!(
                r.bit_exacto && r.error_max == 0.0,
                "ruta {:?} no bit-exacta",
                r.ruta
            );
            assert!(r.p50_ms > 0.0 && r.p95_ms >= r.p50_ms && r.p99_ms >= r.p95_ms);
        }
        // En esta CPU x86_64 con AVX-512 deben ejecutarse las 4 rutas.
        #[cfg(target_arch = "x86_64")]
        {
            assert!(resultados.iter().any(|r| r.ruta == Simd::Escalar));
            if std::is_x86_feature_detected!("avx512f") {
                assert!(resultados.iter().any(|r| r.ruta == Simd::Avx512));
                assert!(resultados.iter().any(|r| r.ruta == Simd::Avx2));
                assert!(resultados.iter().any(|r| r.ruta == Simd::Sse42));
            }
        }
        let elegida = elegir_ruta_medida(&resultados).unwrap();
        let mejor_p95 = resultados.iter().map(|r| r.p95_ms).fold(f64::MAX, f64::min);
        let elegida_p95 = resultados
            .iter()
            .find(|r| r.ruta == elegida)
            .unwrap()
            .p95_ms;
        assert_eq!(elegida_p95, mejor_p95);
        eprintln!("ruta elegida por medición p95: {elegida:?}");
        // Ruta no disponible = abstención, no sustitución.
        let mut datos = vec![0.5f32; 8];
        assert!(!ganancia_ruta(Simd::Neon, &mut datos, 1.0, 0.0));
        assert_eq!(datos, vec![0.5f32; 8]);
    }

    #[test]
    fn producto_punto_tolerancia_declarada() {
        let mut generador = crate::telemetria::GeneradorDeterminista::nuevo(7);
        let (mut a, mut b) = (vec![0f32; 4096], vec![0f32; 4096]);
        generador.llenar(&mut a);
        generador.llenar(&mut b);
        let referencia = f64::from(producto_punto_escalar(&a, &b));
        // Reordenación por bloques (como haría una reducción SIMD):
        let por_bloques: f32 = a
            .chunks(8)
            .zip(b.chunks(8))
            .map(|(x, y)| producto_punto_escalar(x, y))
            .sum();
        let error_rel = (f64::from(por_bloques) - referencia).abs() / referencia.abs();
        assert!(
            error_rel <= TOLERANCIA_PRODUCTO_PUNTO,
            "error_rel {error_rel}"
        );
    }

    fn tarea(id: u64, dominio: Dominio, clase: ClaseTarea, llegada: u64) -> TareaTransversal {
        TareaTransversal {
            id,
            dominio,
            clase,
            llegada_ns: llegada,
            deadline_ns: None,
            coste_estimado_ns: 1_000_000,
            memoria_mib: 16,
            generacion: 0,
            vram_mib: 0,
        }
    }

    #[test]
    fn cola_prioridades_y_deadlines() {
        let mut q = ColaTransversal::nueva(16, 1024, 10_000_000);
        q.empujar(tarea(1, Dominio::Render, ClaseTarea::Fondo, 0))
            .unwrap();
        q.empujar(tarea(2, Dominio::Color, ClaseTarea::Preview, 0))
            .unwrap();
        q.empujar(tarea(3, Dominio::Audio, ClaseTarea::TiempoReal, 5))
            .unwrap();
        assert_eq!(q.siguiente(10).unwrap().id, 3); // audio RT primero
        assert_eq!(q.siguiente(10).unwrap().id, 2); // preview
        assert_eq!(q.siguiente(10).unwrap().id, 1); // fondo
        // Dentro de clase manda el deadline más próximo.
        let mut a = tarea(4, Dominio::Vfx, ClaseTarea::Preview, 0);
        a.deadline_ns = Some(900);
        let mut b = tarea(5, Dominio::Color, ClaseTarea::Preview, 0);
        b.deadline_ns = Some(100);
        q.empujar(a).unwrap();
        q.empujar(b).unwrap();
        assert_eq!(q.siguiente(10).unwrap().id, 5);
        assert_eq!(q.servidas_por_dominio, [1, 2, 0, 1]); // VFX sigue en cola
    }

    #[test]
    fn cola_aging_sin_inanicion_ni_desplazar_audio() {
        // Fondo espera; llega preview nueva sin parar: tras aging
        // (10 ms) Fondo sube a clase Preview y gana por antigüedad.
        let mut q = ColaTransversal::nueva(4096, 1 << 20, 10_000_000);
        q.empujar(tarea(1, Dominio::Render, ClaseTarea::Fondo, 0))
            .unwrap();
        let mut servida_fondo_en = None;
        for paso in 0..1000u64 {
            let ahora = paso * 1_000_000; // 1 ms por paso
            q.empujar(tarea(
                100 + paso,
                Dominio::Color,
                ClaseTarea::Preview,
                ahora,
            ))
            .unwrap();
            let t = q.siguiente(ahora).unwrap();
            if t.id == 1 {
                servida_fondo_en = Some(ahora);
                break;
            }
        }
        let cuando = servida_fondo_en.expect("fondo no debe morir de inanición");
        assert!(cuando <= 11_000_000, "fondo servida en {cuando} ns");
        // Pero jamás desplaza audio RT, ni tras envejecer mucho.
        let mut q2 = ColaTransversal::nueva(16, 1024, 10_000_000);
        q2.empujar(tarea(1, Dominio::Render, ClaseTarea::Fondo, 0))
            .unwrap();
        q2.empujar(tarea(
            2,
            Dominio::Audio,
            ClaseTarea::TiempoReal,
            999_000_000,
        ))
        .unwrap();
        assert_eq!(q2.siguiente(1_000_000_000).unwrap().id, 2);
    }

    #[test]
    fn cola_backpressure_contado() {
        let mut q = ColaTransversal::nueva(2, 32, 10_000_000);
        assert!(
            q.empujar(tarea(1, Dominio::Color, ClaseTarea::Preview, 0))
                .is_ok()
        );
        assert!(
            q.empujar(tarea(2, Dominio::Vfx, ClaseTarea::Preview, 0))
                .is_ok()
        );
        // Capacidad llena:
        assert!(
            q.empujar(tarea(3, Dominio::Render, ClaseTarea::Fondo, 0))
                .is_err()
        );
        // Presupuesto de memoria (32 MiB) también rechaza y cuenta:
        let mut q2 = ColaTransversal::nueva(16, 32, 10_000_000);
        q2.empujar(tarea(1, Dominio::Color, ClaseTarea::Preview, 0))
            .unwrap();
        q2.empujar(tarea(2, Dominio::Color, ClaseTarea::Preview, 0))
            .unwrap();
        assert!(
            q2.empujar(tarea(3, Dominio::Audio, ClaseTarea::TiempoReal, 0))
                .is_err()
        );
        assert_eq!(q.rechazadas, 1);
        assert_eq!(q.rechazadas_por_dominio[3], 1);
        assert_eq!(q2.rechazadas_por_dominio[0], 1);
    }

    #[test]
    fn ventana_reparto_audio_primero_y_suelo_render() {
        let mut q = ColaTransversal::nueva(64, 1 << 20, 10_000_000);
        for i in 0..10 {
            let mut t = tarea(i, Dominio::Audio, ClaseTarea::TiempoReal, 0);
            t.coste_estimado_ns = 10_000_000;
            q.empujar(t).unwrap();
        }
        for (d, clase) in [
            (Dominio::Color, ClaseTarea::Preview),
            (Dominio::Vfx, ClaseTarea::Preview),
            (Dominio::Render, ClaseTarea::Fondo),
        ] {
            let mut t = tarea(100 + indice_dominio(d) as u64, d, clase, 0);
            t.coste_estimado_ns = 100_000_000;
            q.empujar(t).unwrap();
        }
        let ventana = 100_000_000u64;
        let reparto = q.repartir_ventana(ventana);
        let total: u64 = reparto.iter().map(|(_, ns)| ns).sum();
        assert!(total <= ventana);
        assert_eq!(reparto[0].1, 70_000_000); // audio tope 70 %
        assert!(reparto[3].1 >= 3_000_000, "suelo render 10% del resto");
        assert!(reparto[1].1 > 0 && reparto[2].1 > 0);
        // Sin otros dominios, audio usa toda la ventana que demande.
        let mut solo = ColaTransversal::nueva(64, 1 << 20, 10_000_000);
        let mut t = tarea(1, Dominio::Audio, ClaseTarea::TiempoReal, 0);
        t.coste_estimado_ns = 500_000_000;
        solo.empujar(t).unwrap();
        assert_eq!(solo.repartir_ventana(ventana)[0].1, ventana);
    }

    #[test]
    fn rapl_parser_y_delta_con_wraparound() {
        assert_eq!(parse_energy_uj("123456\n"), Some(123456));
        assert_eq!(parse_energy_uj("max"), None);
        let antes = LecturaRapl {
            energia_uj: 900_000,
            rango_max_uj: Some(1_000_000),
            zona: "intel-rapl",
        };
        let despues = LecturaRapl {
            energia_uj: 100_000,
            rango_max_uj: Some(1_000_000),
            zona: "intel-rapl",
        };
        assert!((delta_energia_j(&antes, &despues).unwrap() - 0.2).abs() < 1e-12);
        let sin_rango = LecturaRapl {
            rango_max_uj: None,
            ..antes
        };
        let despues_sin_rango = LecturaRapl {
            rango_max_uj: None,
            ..despues
        };
        assert!(delta_energia_j(&sin_rango, &despues_sin_rango).is_none());
        // En esta VM powercap está vacío: NOT_MEASURED honesto.
        eprintln!("RAPL en esta máquina: {:?}", leer_rapl());
    }

    #[test]
    fn pareto_fisico_con_latencias_medidas() {
        let resultados = banco_kernels(1 << 18, 9);
        let energia = medir_energia_j(|| {
            let mut datos = vec![0.5f32; 1 << 18];
            ganancia_escalar(&mut datos, 1.1, 0.0);
            std::hint::black_box(&datos);
        });
        eprintln!("energía RAPL medida: {energia:?}");
        let candidatos = candidatos_desde_banco(&resultados, energia);
        assert!(
            candidatos
                .iter()
                .all(|c| c.final_escala == 1.0 && c.p95_ms > 0.0)
        );
        let (frente, estado) = pareto_fisico(&candidatos, 1024.0);
        assert!(!frente.is_empty());
        assert_eq!(
            estado,
            if energia.is_some() {
                "MEDIDO_RAPL"
            } else {
                "NOT_MEASURED"
            }
        );
        // Presupuesto generoso: elige menor p99; imposible: abstención.
        let elegido = elegir_bajo_presupuesto(&candidatos, f64::MAX, 1024.0).unwrap();
        let menor_p99 = candidatos.iter().map(|c| c.p99_ms).fold(f64::MAX, f64::min);
        assert_eq!(elegido.p99_ms, menor_p99);
        assert!(elegir_bajo_presupuesto(&candidatos, 0.0, 1024.0).is_none());
        // Dominancia sintética determinista con energía medida:
        let mk = |nombre: &str, p95: f64, mem: f64, j: f64| CandidatoFisico {
            nombre: nombre.into(),
            ruta: Simd::Escalar,
            hilos: 1,
            tile_px: 0,
            p50_ms: p95,
            p95_ms: p95,
            p99_ms: p95,
            memoria_mib: mem,
            energia_j: Some(j),
            final_escala: 1.0,
        };
        let (f2, e2) = pareto_fisico(
            &[
                mk("a", 1.0, 10.0, 5.0),
                mk("b", 2.0, 20.0, 9.0),
                mk("c", 0.5, 30.0, 9.0),
            ],
            100.0,
        );
        assert_eq!(e2, "MEDIDO_RAPL");
        assert_eq!(f2.len(), 2); // b dominado por a
        assert!(f2.iter().all(|c| c.nombre != "b"));
    }

    #[test]
    fn unificado_continuo_y_pareto_de_adaptativo() {
        // La magnitud viene del continuo de adaptativo sobre lo
        // libre real; la presión solo pone topes.
        let mut s = MuestreadorMemoria::nuevo();
        s.observar(memoria(16384, 8192));
        let p = s.presupuesto_dinamico(8).unwrap();
        let continuo = presupuesto_desde_disponible(Some(8192), 8);
        assert_eq!(p.continuo.cache_mib, continuo.cache_mib);
        assert_eq!(p.cache_mib, continuo.cache_mib);
        assert_eq!(p.continuo.fuente, "memoria_libre_real");
        // Dominancia idéntica a pareto_medido con los mismos datos.
        let mk = |p95: f64, mem: f64, j: Option<f64>| CandidatoFisico {
            nombre: format!("{p95}"),
            ruta: Simd::Escalar,
            hilos: 1,
            tile_px: 0,
            p50_ms: p95,
            p95_ms: p95,
            p99_ms: p95,
            memoria_mib: mem,
            energia_j: j,
            final_escala: 1.0,
        };
        let cs = vec![
            mk(1.0, 10.0, Some(5.0)),
            mk(2.0, 20.0, Some(9.0)),
            mk(0.5, 30.0, Some(9.0)),
        ];
        let (frente, estado) = pareto_fisico(&cs, 100.0);
        assert_eq!(estado, "MEDIDO_RAPL");
        assert_eq!(frente.len(), 2);
        // Energía parcial: estado NOT_MEASURED declarado.
        let parcial = vec![mk(1.0, 10.0, Some(5.0)), mk(0.5, 30.0, None)];
        let (_, estado2) = pareto_fisico(&parcial, 100.0);
        assert_eq!(estado2, "NOT_MEASURED");
    }

    #[test]
    fn puente_telemetria_y_muestra_unificada() {
        let resultados = banco_kernels(1 << 16, 5);
        let mut t = crate::telemetria::Telemetria::nueva();
        registrar_en_telemetria(&mut t, &resultados[0], None, None);
        let r = t.resumen(crate::ejecutor::PLAZO_4K60_MS);
        assert_eq!(r.fotogramas, 1);
        assert_eq!(r.consumo_estado, "NOT_MEASURED");
        registrar_en_telemetria(&mut t, &resultados[0], Some(0.65), Some(0.01));
        let r2 = t.resumen(crate::ejecutor::PLAZO_4K60_MS);
        assert_eq!(r2.consumo_estado, "MEDIDO_POR_SENSOR");
        assert!((r2.consumo_w.unwrap() - 65.0).abs() < 1e-9);
        let m = muestra_fisica();
        assert_eq!(m.real.presupuesto.final_escala, 1.0);
        assert!(m.rapl_estado == "MEDIDO_RAPL" || m.rapl_estado == "NOT_MEASURED");
        #[cfg(target_os = "linux")]
        assert!(m.memoria_libre.is_some());
    }
}
