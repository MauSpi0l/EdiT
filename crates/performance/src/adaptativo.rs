//! Orquestación adaptativa: hardware, presupuestos RAM y selección
//! multiobjetivo. Invariante: la degradación afecta preview/tiempo,
//! nunca la calidad final (final_scale siempre 1.0).
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Simd {
    Escalar,
    Sse42,
    Avx2,
    Avx512,
    Neon,
}
#[derive(Clone, Debug, Serialize)]
pub struct Hardware {
    pub arch: &'static str,
    pub os: &'static str,
    pub nucleos: usize,
    pub simd: Simd,
    pub ram_disponible_mib: Option<u64>,
}

pub fn detectar() -> Hardware {
    let simd = {
        #[cfg(target_arch = "x86_64")]
        {
            if std::is_x86_feature_detected!("avx512f") {
                Simd::Avx512
            } else if std::is_x86_feature_detected!("avx2") {
                Simd::Avx2
            } else if std::is_x86_feature_detected!("sse4.2") {
                Simd::Sse42
            } else {
                Simd::Escalar
            }
        }
        #[cfg(target_arch = "aarch64")]
        {
            Simd::Neon
        }
        #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
        {
            Simd::Escalar
        }
    };
    Hardware {
        arch: std::env::consts::ARCH,
        os: std::env::consts::OS,
        nucleos: std::thread::available_parallelism()
            .map(|v| v.get())
            .unwrap_or(1),
        simd,
        // Fuente preferente única: lectura FFI de `fisico`
        // (MemAvailable+cgroup / GlobalMemoryStatusEx /
        // host_statistics64); el comando del SO de
        // `crate::available_mib` queda solo como respaldo.
        ram_disponible_mib: crate::fisico::leer_memoria_libre()
            .map(|m| m.disponible_mib)
            .or_else(super::available_mib),
    }
}

/// Presupuesto de RAM/caché/tile según memoria de la máquina.
/// No es `planificador::PresupuestoRuta` (plazo/VRAM de una ruta)
/// ni `douno_gen_audio::PresupuestoAudio` (segmentos de síntesis):
/// tres conceptos, tres nombres (paquete D).
#[derive(Clone, Copy, Debug, Serialize)]
pub struct PresupuestoRam {
    pub ram_gb: u32,
    pub cache_mib: u64,
    pub arena_mib: u64,
    pub tile_px: u32,
    pub preview_escala: f64,
    pub proxy: bool,
    pub hilos: usize,
    pub profesional_completo: bool,
}

/// Niveles 2..32 GB. 16 GB = objetivo profesional completo.
/// Inferiores conservan repertorio: tiles/proxy/preview menor.
pub fn presupuesto(ram_gb: u32, nucleos: usize) -> PresupuestoRam {
    let gb = ram_gb.clamp(2, 64);
    let (cache, tile, preview, proxy) = match gb {
        0..=2 => (128, 256, 0.25, true),
        3..=4 => (384, 384, 0.375, true),
        5..=6 => (768, 512, 0.5, true),
        7..=8 => (1536, 512, 0.5, false),
        9..=12 => (3072, 768, 0.75, false),
        13..=16 => (6144, 1024, 1.0, false),
        17..=24 => (10240, 1024, 1.0, false),
        _ => (16384, 2048, 1.0, false),
    };
    PresupuestoRam {
        ram_gb: gb,
        cache_mib: cache,
        arena_mib: (gb as u64 * 64).min(2048),
        tile_px: tile,
        preview_escala: preview,
        proxy,
        hilos: nucleos.max(1).min((gb as usize).max(1)),
        profesional_completo: gb >= 16,
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Candidato {
    pub tile_px: u32,
    pub hilos: usize,
    pub preview_escala: f64,
    pub final_escala: f64,
    pub tiempo_ms: f64,
    pub memoria_mib: f64,
    pub energia_rel: f64,
}

/// Modelo de coste determinista (no medición de hardware): trabajo
/// fijo repartido entre hilos con overhead por tile; memoria por
/// tile+preview. final_escala jamás <1.
pub fn candidatos(p: &PresupuestoRam, ancho: u32, alto: u32) -> Vec<Candidato> {
    let px = (ancho as f64) * (alto as f64) / 1e6;
    let mut v = Vec::new();
    for tile in [256u32, 512, 1024, 2048] {
        if tile > p.tile_px * 2 {
            continue;
        }
        for hilos in [1usize, 2, 4, 8, 16] {
            if hilos > p.hilos.max(1) {
                continue;
            }
            let tiles = ((ancho + tile - 1) / tile) as f64 * ((alto + tile - 1) / tile) as f64;
            let tiempo = px * 2.0 / (hilos as f64).sqrt() + tiles * 0.02;
            let memoria = (tile as f64) * (tile as f64) * 16.0 / 1048576.0 * (hilos as f64)
                + px * 16.0 * p.preview_escala * p.preview_escala;
            v.push(Candidato {
                tile_px: tile,
                hilos,
                preview_escala: p.preview_escala,
                final_escala: 1.0,
                tiempo_ms: tiempo,
                memoria_mib: memoria,
                energia_rel: tiempo * (hilos as f64).powf(0.7),
            });
        }
    }
    v
}

/// Frente de Pareto tiempo/memoria/energía bajo presupuesto.
pub fn pareto(cs: &[Candidato], memoria_max_mib: f64) -> Vec<Candidato> {
    let ok: Vec<_> = cs
        .iter()
        .copied()
        .filter(|c| c.memoria_mib <= memoria_max_mib && c.final_escala == 1.0)
        .collect();
    ok.iter()
        .copied()
        .filter(|a| {
            !ok.iter().any(|b| {
                b.tiempo_ms <= a.tiempo_ms
                    && b.memoria_mib <= a.memoria_mib
                    && b.energia_rel <= a.energia_rel
                    && (b.tiempo_ms < a.tiempo_ms
                        || b.memoria_mib < a.memoria_mib
                        || b.energia_rel < a.energia_rel)
            })
        })
        .collect()
}

/// Arena de bytes reutilizable: asigna una vez, reusa sin asignar
/// en caliente. No es `douno_nucleos::planificacion::ArenaF32`
/// (bump allocator FP32 de capacidad fija): paquete D desambigua.
#[derive(Default)]
pub struct ArenaBytes {
    buf: Vec<u8>,
    pub reutilizaciones: u64,
    pub crecimientos: u64,
}
impl ArenaBytes {
    pub fn obtener(&mut self, n: usize) -> &mut [u8] {
        if self.buf.len() < n {
            self.buf.resize(n, 0);
            self.crecimientos += 1;
        } else {
            self.reutilizaciones += 1;
        }
        &mut self.buf[..n]
    }
}

/// Cola acotada con backpressure explícito (rechazo contado, no bloqueo).
#[derive(Clone, Debug)]
pub struct ColaAcotada<T> {
    items: std::collections::VecDeque<T>,
    capacidad: usize,
    pub rechazados: u64,
}
impl<T> ColaAcotada<T> {
    pub fn nueva(capacidad: usize) -> Self {
        Self {
            items: Default::default(),
            capacidad: capacidad.max(1),
            rechazados: 0,
        }
    }
    pub fn empujar(&mut self, t: T) -> Result<(), T> {
        if self.items.len() >= self.capacidad {
            self.rechazados += 1;
            Err(t)
        } else {
            self.items.push_back(t);
            Ok(())
        }
    }
    pub fn sacar(&mut self) -> Option<T> {
        self.items.pop_front()
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    /// Vista en orden de llegada; la usa `fisico::ColaTransversal`
    /// para elegir por prioridad sin duplicar el almacén.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.iter()
    }
    /// Extrae por índice (orden de `iter`); `None` fuera de rango.
    pub fn remover(&mut self, indice: usize) -> Option<T> {
        self.items.remove(indice)
    }
}

// ------------------------------------------------- presupuesto continuo
// Cierre de la brecha «escalones estáticos»: el presupuesto responde a
// la memoria LIBRE real en tiempo de ejecución (interpolación continua
// entre las anclas 2..32 GB de `presupuesto`), no solo a la instalada.
// Invariante intacto: final_escala siempre 1.0; degrada preview/proxy.

#[derive(Clone, Copy, Debug, Serialize)]
pub struct PresupuestoContinuo {
    /// Memoria libre real usada; `None` = NOT_MEASURED (se asume el
    /// suelo conservador y se declara en `fuente`).
    pub disponible_mib: Option<u64>,
    pub nivel_equivalente_gb: f64,
    pub cache_mib: u64,
    pub arena_mib: u64,
    pub tile_px: u32,
    pub preview_escala: f64,
    pub proxy: bool,
    pub hilos: usize,
    /// critica (<1 GiB libre) / alta (<2) / media (<4) / baja / desconocida.
    pub presion: &'static str,
    pub final_escala: f64,
    pub fuente: &'static str,
}

/// Anclas (GB libres equivalentes, caché MiB, preview, tile) = niveles
/// de `presupuesto`; entre anclas se interpola, no se salta de escalón.
const ANCLAS: [(f64, f64, f64, u32); 8] = [
    (2.0, 128.0, 0.25, 256),
    (4.0, 384.0, 0.375, 384),
    (6.0, 768.0, 0.5, 512),
    (8.0, 1536.0, 0.5, 512),
    (12.0, 3072.0, 0.75, 768),
    (16.0, 6144.0, 1.0, 1024),
    (24.0, 10240.0, 1.0, 1024),
    (32.0, 16384.0, 1.0, 2048),
];

pub fn presupuesto_desde_disponible(
    disponible_mib: Option<u64>,
    nucleos: usize,
) -> PresupuestoContinuo {
    let (mib, fuente) = match disponible_mib {
        Some(m) => (m, "memoria_libre_real"),
        None => (1024, "NOT_MEASURED_suelo_conservador_1gib"),
    };
    let gb = (mib as f64 / 1024.0).clamp(0.0, 64.0);
    let (cache, preview, tile) = if gb <= ANCLAS[0].0 {
        (ANCLAS[0].1, ANCLAS[0].2, ANCLAS[0].3)
    } else if gb >= ANCLAS[7].0 {
        (ANCLAS[7].1, ANCLAS[7].2, ANCLAS[7].3)
    } else {
        let i = ANCLAS.windows(2).position(|w| gb < w[1].0).unwrap_or(6);
        let (a, b) = (ANCLAS[i], ANCLAS[i + 1]);
        let t = (gb - a.0) / (b.0 - a.0);
        (
            a.1 + t * (b.1 - a.1),
            a.2 + t * (b.2 - a.2),
            if t < 0.5 { a.3 } else { b.3 },
        )
    };
    PresupuestoContinuo {
        disponible_mib,
        nivel_equivalente_gb: gb,
        // La caché jamás promete más de la mitad de lo libre real.
        cache_mib: (cache as u64).min(mib / 2),
        arena_mib: ((gb * 64.0) as u64).min(2048).max(16).min(mib / 8),
        tile_px: tile,
        preview_escala: preview,
        proxy: gb < 7.0,
        hilos: nucleos.max(1).min((gb.ceil() as usize).max(1)),
        presion: match disponible_mib {
            None => "desconocida",
            Some(m) if m < 1024 => "critica",
            Some(m) if m < 2048 => "alta",
            Some(m) if m < 4096 => "media",
            Some(_) => "baja",
        },
        final_escala: 1.0,
        fuente,
    }
}

/// Muestra real de esta máquina: hardware detectado + memoria total y
/// libre medidas + RSS/CPU del proceso (Linux `/proc`; `None` fuera =
/// NOT_MEASURED) + presupuesto continuo derivado de lo libre.
#[derive(Clone, Debug, Serialize)]
pub struct MuestraReal {
    pub hardware: Hardware,
    pub total_mib: Option<u64>,
    pub rss_bytes: Option<u64>,
    pub cpu_proceso_ms: Option<f64>,
    pub presupuesto: PresupuestoContinuo,
}

pub fn muestra_real() -> MuestraReal {
    let hardware = detectar();
    MuestraReal {
        presupuesto: presupuesto_desde_disponible(hardware.ram_disponible_mib, hardware.nucleos),
        hardware,
        total_mib: super::total_mib(),
        rss_bytes: super::telemetria::rss_bytes(),
        cpu_proceso_ms: super::telemetria::cpu_proceso_ms(),
    }
}

// ------------------------------------------- Pareto con telemetría real
// El frente teórico (`candidatos`/`pareto`) sigue como modelo; este es
// el medido: tiempo p95 de muestras reales, memoria declarada/medida y
// energía SOLO si un sensor entregó vatios (si no, NOT_MEASURED y la
// dominancia se decide en tiempo/memoria, sin inventar julios).

#[derive(Clone, Copy, Debug, Serialize)]
pub struct CandidatoMedido {
    pub tile_px: u32,
    pub hilos: usize,
    pub preview_escala: f64,
    pub final_escala: f64,
    pub muestras: usize,
    pub tiempo_p95_ms: f64,
    pub memoria_mib: f64,
    /// Julios por fotograma a p95 si hubo sensor; `None` NOT_MEASURED.
    pub energia_j: Option<f64>,
}

pub fn candidato_medido(
    tile_px: u32,
    hilos: usize,
    preview_escala: f64,
    muestras_ms: &[f64],
    memoria_mib: f64,
    consumo_sensor_w: Option<f64>,
) -> Option<CandidatoMedido> {
    let mut ok: Vec<f64> = muestras_ms
        .iter()
        .copied()
        .filter(|m| m.is_finite() && *m >= 0.0)
        .collect();
    if ok.is_empty() || !memoria_mib.is_finite() || memoria_mib < 0.0 {
        return None;
    }
    ok.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p95 = ok[((ok.len() as f64 * 0.95).ceil() as usize).clamp(1, ok.len()) - 1];
    Some(CandidatoMedido {
        tile_px,
        hilos,
        preview_escala,
        final_escala: 1.0,
        muestras: ok.len(),
        tiempo_p95_ms: p95,
        memoria_mib,
        energia_j: consumo_sensor_w
            .filter(|w| w.is_finite() && *w >= 0.0)
            .map(|w| w * p95 / 1000.0),
    })
}

pub fn pareto_medido(cs: &[CandidatoMedido], memoria_max_mib: f64) -> Vec<CandidatoMedido> {
    let ok: Vec<_> = cs
        .iter()
        .copied()
        .filter(|c| c.memoria_mib <= memoria_max_mib && c.final_escala == 1.0)
        .collect();
    ok.iter()
        .copied()
        .filter(|a| {
            !ok.iter().any(|b| {
                let energia_ok = match (b.energia_j, a.energia_j) {
                    (Some(be), Some(ae)) => be <= ae,
                    _ => true,
                };
                let energia_mejor = match (b.energia_j, a.energia_j) {
                    (Some(be), Some(ae)) => be < ae,
                    _ => false,
                };
                b.tiempo_p95_ms <= a.tiempo_p95_ms
                    && b.memoria_mib <= a.memoria_mib
                    && energia_ok
                    && (b.tiempo_p95_ms < a.tiempo_p95_ms
                        || b.memoria_mib < a.memoria_mib
                        || energia_mejor)
            })
        })
        .collect()
}

// ------------------------------------------------ matriz de certificación

#[derive(Clone, Debug, Serialize)]
pub struct FilaCertificacion {
    pub objetivo: &'static str,
    pub api: &'static str,
    /// DETECTADO (presente, sin batería ejecutada) o NOT_MEASURED.
    /// MEDIDO solo lo declara quien ejecutó la batería con evidencia.
    pub estado: &'static str,
    pub motivo: String,
    pub requisito: &'static str,
}

/// Vendor CPU desde texto `/proc/cpuinfo` (puro, testeable).
pub fn vendor_cpu_desde_cpuinfo(texto: &str) -> &'static str {
    if texto.contains("AuthenticAMD") || texto.contains("AMD") {
        "AMD"
    } else if texto.contains("GenuineIntel") || texto.contains("Intel") {
        "Intel"
    } else if texto.contains("Apple") {
        "Apple"
    } else {
        "desconocido"
    }
}

pub fn vendor_cpu() -> &'static str {
    if let Ok(s) = std::fs::read_to_string("/proc/cpuinfo") {
        return vendor_cpu_desde_cpuinfo(&s);
    }
    if std::env::consts::OS == "macos" && std::env::consts::ARCH == "aarch64" {
        return "Apple";
    }
    "desconocido"
}

/// Matriz honesta Intel/AMD/Apple × Metal/Vulkan/DX12 en ESTE entorno:
/// GPU/API jamás se certifican desde detección; sin adaptador
/// enumerado y batería ejecutada quedan NOT_MEASURED nombradas.
pub fn matriz_certificacion() -> Vec<FilaCertificacion> {
    let hw = detectar();
    let vendor = vendor_cpu();
    let hay_dri = std::path::Path::new("/dev/dri").exists();
    let fila_cpu = |objetivo: &'static str, v: &'static str| FilaCertificacion {
        objetivo,
        api: "CPU",
        estado: if vendor == v {
            "DETECTADO"
        } else {
            "NOT_MEASURED"
        },
        motivo: if vendor == v {
            format!(
                "CPU {v} detectada ({} {}, {} núcleos, SIMD {:?}); kernel ejecutado y banco en el ejemplo certificacion_adaptativa",
                hw.arch, hw.os, hw.nucleos, hw.simd
            )
        } else {
            format!("NOT_MEASURED: vendor presente = {vendor}, no {v}")
        },
        requisito: "máquina física del vendor con batería banco_4k60 + checksum de paridad escalar/SIMD",
    };
    let fila_gpu = |objetivo: &'static str, api: &'static str, requisito: &'static str| {
        FilaCertificacion {
            objetivo,
            api,
            estado: "NOT_MEASURED",
            motivo: format!(
                "NOT_MEASURED: sin adaptador GPU enumerado ni batería ejecutada en este entorno (/dev/dri {}, SO {})",
                if hay_dri { "presente" } else { "ausente" },
                hw.os
            ),
            requisito,
        }
    };
    vec![
        fila_cpu("CPU Intel x86_64 (SSE/AVX2/AVX-512)", "Intel"),
        fila_cpu("CPU AMD x86_64 (SSE/AVX2/AVX-512)", "AMD"),
        fila_cpu("CPU Apple Silicon ARM64 (NEON)", "Apple"),
        fila_gpu(
            "GPU NVIDIA",
            "Vulkan/DX12",
            "RTX física + driver registrado; paridad GPU/CPU y p99 4K",
        ),
        fila_gpu(
            "GPU AMD",
            "Vulkan/DX12",
            "RX/APU RDNA física + driver registrado; paridad y p99 4K",
        ),
        fila_gpu(
            "GPU Intel",
            "Vulkan/DX12",
            "Arc/Iris Xe física + driver registrado; paridad y p99 4K",
        ),
        fila_gpu(
            "GPU Apple Silicon",
            "Metal",
            "Mac físico Apple Silicon; paridad Metal/CPU, memoria unificada y p99 4K",
        ),
        fila_gpu(
            "API DX12",
            "DX12",
            "Windows físico con adaptador DX12; WARP no certifica hardware",
        ),
        fila_gpu(
            "API Vulkan",
            "Vulkan",
            "adaptador Vulkan físico (Linux/Windows) con driver registrado",
        ),
        fila_gpu(
            "API Metal",
            "Metal",
            "macOS físico; memoria disponible vm_stat + batería Metal",
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn niveles_ram_y_16gb_profesional() {
        for gb in [2, 4, 6, 8, 12, 16, 24, 32] {
            let p = presupuesto(gb, 16);
            assert!(p.cache_mib > 0 && p.preview_escala <= 1.0);
            assert_eq!(p.profesional_completo, gb >= 16);
        }
        assert!(presupuesto(2, 16).proxy && !presupuesto(16, 16).proxy);
        assert!(presupuesto(32, 16).cache_mib > presupuesto(16, 16).cache_mib);
    }
    #[test]
    fn pareto_preserva_calidad_final() {
        let p = presupuesto(4, 8);
        let cs = candidatos(&p, 3840, 2160);
        assert!(!cs.is_empty() && cs.iter().all(|c| c.final_escala == 1.0));
        let f = pareto(&cs, p.cache_mib as f64);
        assert!(!f.is_empty() && f.iter().all(|c| c.memoria_mib <= p.cache_mib as f64));
    }
    #[test]
    fn arena_y_backpressure() {
        let mut a = ArenaBytes::default();
        a.obtener(1024);
        a.obtener(512);
        assert_eq!((a.crecimientos, a.reutilizaciones), (1, 1));
        let mut q = ColaAcotada::nueva(2);
        assert!(q.empujar(1).is_ok() && q.empujar(2).is_ok() && q.empujar(3).is_err());
        assert_eq!(q.rechazados, 1);
        assert_eq!(q.sacar(), Some(1));
    }
    #[test]
    fn hardware_detectado() {
        let h = detectar();
        assert!(h.nucleos >= 1 && !h.arch.is_empty());
    }
    #[test]
    fn continuo_responde_a_libre_real_no_a_escalones() {
        // Entre anclas interpola: 10 GiB libres no salta al escalón 12.
        let p10 = presupuesto_desde_disponible(Some(10 * 1024), 16);
        let p12 = presupuesto_desde_disponible(Some(12 * 1024), 16);
        let p8 = presupuesto_desde_disponible(Some(8 * 1024), 16);
        assert!(p8.cache_mib < p10.cache_mib && p10.cache_mib < p12.cache_mib);
        assert!(p8.preview_escala < p10.preview_escala && p10.preview_escala < p12.preview_escala);
        // Presión real: 1,1 GiB libres en máquina grande => crítica/alta,
        // caché acotada a la mitad de lo libre, final intacta.
        let presion = presupuesto_desde_disponible(Some(1141), 4);
        assert_eq!(presion.presion, "alta");
        assert!(presion.cache_mib <= 1141 / 2 && presion.proxy);
        assert_eq!(presion.final_escala, 1.0);
        // 2..32 GiB libres: monótono y final siempre 1.
        let mut anterior = 0;
        for gb in [2u64, 4, 6, 8, 12, 16, 24, 32] {
            let p = presupuesto_desde_disponible(Some(gb * 1024), 16);
            assert!(p.cache_mib >= anterior && p.final_escala == 1.0);
            anterior = p.cache_mib;
        }
        let sin = presupuesto_desde_disponible(None, 4);
        assert_eq!(sin.presion, "desconocida");
        assert!(sin.fuente.contains("NOT_MEASURED"));
    }
    #[test]
    fn pareto_medido_sin_sensor_no_inventa_energia() {
        let rapido = candidato_medido(512, 4, 0.5, &[10.0; 20], 256.0, None).unwrap();
        let lento = candidato_medido(512, 1, 0.5, &[30.0; 20], 256.0, None).unwrap();
        let ligero = candidato_medido(256, 1, 0.25, &[30.0; 20], 64.0, None).unwrap();
        assert!(rapido.energia_j.is_none());
        let frente = pareto_medido(&[rapido, lento, ligero], 1024.0);
        assert_eq!(frente.len(), 2);
        assert!(frente.iter().all(|c| c.final_escala == 1.0));
        let con_sensor = candidato_medido(512, 4, 0.5, &[10.0; 20], 256.0, Some(65.0)).unwrap();
        assert!((con_sensor.energia_j.unwrap() - 0.65).abs() < 1e-12);
        assert!(candidato_medido(512, 4, 0.5, &[], 1.0, None).is_none());
    }
    #[test]
    fn matriz_honesta_y_vendor() {
        assert_eq!(
            vendor_cpu_desde_cpuinfo("vendor_id : AuthenticAMD\nmodel name: AMD EPYC"),
            "AMD"
        );
        assert_eq!(
            vendor_cpu_desde_cpuinfo("vendor_id : GenuineIntel"),
            "Intel"
        );
        let m = matriz_certificacion();
        assert_eq!(m.len(), 10);
        for fila in &m {
            assert!(
                fila.estado == "DETECTADO" || fila.estado == "NOT_MEASURED",
                "{} {}",
                fila.objetivo,
                fila.estado
            );
            if fila.api != "CPU" {
                assert_eq!(fila.estado, "NOT_MEASURED", "{}", fila.objetivo);
            }
        }
        assert!(m.iter().any(|f| f.api == "Metal"));
        assert!(m.iter().any(|f| f.api == "DX12"));
        assert!(m.iter().any(|f| f.api == "Vulkan"));
    }
}
