//! Telemetría CPU/GPU y bancos reproducibles (ampliación 2026-12-30).
//!
//! - [`Telemetria`]: única telemetría del crate (paquete D: absorbe
//!   la copia en nanosegundos que vivía en `ir_optimizacion`).
//!   Muestras por fotograma en ns (CPU, GPU si hay medición real,
//!   bytes movidos) con resumen FPS/latencia p50/p95/p99 en ms
//!   ([`Telemetria::resumen`]) o en ns ([`Telemetria::resumen_ns`]).
//!   Sin GPU física `gpu` es `NOT_MEASURED`, y el consumo en vatios
//!   solo se declara si un sensor lo entrega: nunca se estima un
//!   consumo como si fuera medido.
//! - Proceso: RSS y tiempo CPU desde `/proc` en Linux (`None` fuera).
//! - [`BancoReproducible`]: entrada determinista por semilla
//!   (xorshift64*), checksum FNV-1a de la salida y configuración
//!   serializable: mismo banco, misma entrada, mismo checksum o el
//!   cambio de resultado queda detectado.

use crate::ejecutor::{PLAZO_4K60_MS, ResumenBanco, resumir_banco};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct MuestraFotograma {
    pub cpu_ms: f64,
    /// Solo con medición GPU real; `None` = NOT_MEASURED.
    pub gpu_ms: Option<f64>,
    pub bytes_movidos: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ResumenTelemetria {
    pub fotogramas: usize,
    pub cpu: Option<ResumenBanco>,
    /// FPS sostenidos según p95 de CPU (no la media).
    pub fps_p95: Option<f64>,
    pub gpu_estado: &'static str,
    pub gpu_p95_ms: Option<f64>,
    pub bytes_movidos_total: u64,
    pub ancho_banda_gb_s_p95: Option<f64>,
    /// Consumo medido por sensor; `None` = NOT_MEASURED.
    pub consumo_w: Option<f64>,
    pub consumo_estado: &'static str,
}

/// Resumen en nanosegundos (la forma que publicaba la telemetría
/// duplicada de `ir_optimizacion`; mismos campos y textos).
#[derive(Clone, Debug, Serialize)]
pub struct ResumenTelemetriaNs {
    pub muestras: usize,
    pub cpu_p50_ns: Option<u64>,
    pub cpu_p95_ns: Option<u64>,
    pub cpu_p99_ns: Option<u64>,
    pub gpu_p50_ns: Option<u64>,
    pub gpu_estado: &'static str,
    pub fps_desde_p50: Option<f64>,
    pub consumo: String,
}

fn percentil_ns(muestras: &[u64], p: usize) -> Option<u64> {
    if muestras.is_empty() {
        return None;
    }
    let mut ordenadas = muestras.to_vec();
    ordenadas.sort_unstable();
    let idx = (ordenadas.len() * p).div_ceil(100).saturating_sub(1);
    Some(ordenadas[idx.min(ordenadas.len() - 1)])
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Telemetria {
    pub muestras_cpu_ns: Vec<u64>,
    pub muestras_gpu_ns: Vec<u64>,
    /// Vatios medidos por sensor; `None` = NOT_MEASURED, no se estima.
    pub consumo_w: Option<f64>,
    bytes_movidos_total: u64,
}

impl Telemetria {
    pub fn nueva() -> Self {
        Self::default()
    }
    pub fn registrar(&mut self, muestra: MuestraFotograma) {
        if muestra.cpu_ms.is_finite() && muestra.cpu_ms >= 0.0 {
            self.muestras_cpu_ns
                .push((muestra.cpu_ms * 1_000_000.0).round() as u64);
            if let Some(gpu_ms) = muestra.gpu_ms.filter(|g| g.is_finite() && *g >= 0.0) {
                self.muestras_gpu_ns
                    .push((gpu_ms * 1_000_000.0).round() as u64);
            }
            self.bytes_movidos_total += muestra.bytes_movidos;
        }
    }
    /// Muestra cruda en ns (bancos de IR: `Instant::elapsed`).
    pub fn registrar_ns(&mut self, cpu_ns: u64, gpu_ns: Option<u64>) {
        self.muestras_cpu_ns.push(cpu_ns);
        if let Some(g) = gpu_ns {
            self.muestras_gpu_ns.push(g);
        }
    }
    pub fn resumen_ns(&self) -> ResumenTelemetriaNs {
        let p50 = percentil_ns(&self.muestras_cpu_ns, 50);
        ResumenTelemetriaNs {
            muestras: self.muestras_cpu_ns.len(),
            cpu_p50_ns: p50,
            cpu_p95_ns: percentil_ns(&self.muestras_cpu_ns, 95),
            cpu_p99_ns: percentil_ns(&self.muestras_cpu_ns, 99),
            gpu_p50_ns: percentil_ns(&self.muestras_gpu_ns, 50),
            gpu_estado: if self.muestras_gpu_ns.is_empty() {
                "NOT_MEASURED"
            } else {
                "MEDIDO"
            },
            fps_desde_p50: p50.filter(|&v| v > 0).map(|v| 1e9 / v as f64),
            consumo: match self.consumo_w {
                Some(w) => format!("{w:.2} W"),
                None => "NOT_MEASURED".into(),
            },
        }
    }
    /// Consumo solo desde sensor real (p. ej. NVML/RAPL del llamador).
    pub fn registrar_consumo_sensor(&mut self, vatios: f64) {
        if vatios.is_finite() && vatios >= 0.0 {
            self.consumo_w = Some(vatios);
        }
    }
    pub fn resumen(&self, plazo_ms: f64) -> ResumenTelemetria {
        let cpu_ms: Vec<f64> = self
            .muestras_cpu_ns
            .iter()
            .map(|&ns| ns as f64 / 1_000_000.0)
            .collect();
        let cpu = resumir_banco(&cpu_ms, plazo_ms);
        let gpu_ms: Vec<f64> = self
            .muestras_gpu_ns
            .iter()
            .map(|&ns| ns as f64 / 1_000_000.0)
            .collect();
        let gpu = resumir_banco(&gpu_ms, plazo_ms);
        let bytes = self.bytes_movidos_total;
        ResumenTelemetria {
            fotogramas: self.muestras_cpu_ns.len(),
            fps_p95: cpu.map(|c| 1000.0 / c.p95_ms.max(1e-9)),
            ancho_banda_gb_s_p95: cpu.map(|c| {
                let por_fotograma = bytes as f64 / self.muestras_cpu_ns.len().max(1) as f64;
                por_fotograma / (c.p95_ms / 1000.0) / 1e9
            }),
            cpu,
            gpu_estado: if gpu.is_some() {
                "MEDIDO_EN_HARDWARE"
            } else {
                "NOT_MEASURED"
            },
            gpu_p95_ms: gpu.map(|g| g.p95_ms),
            bytes_movidos_total: bytes,
            consumo_w: self.consumo_w,
            consumo_estado: if self.consumo_w.is_some() {
                "MEDIDO_POR_SENSOR"
            } else {
                "NOT_MEASURED"
            },
        }
    }
}

/// RSS del proceso en bytes (Linux `/proc/self/status`); `None` fuera.
pub fn rss_bytes() -> Option<u64> {
    let estado = std::fs::read_to_string("/proc/self/status").ok()?;
    let linea = estado.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kib: u64 = linea.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

/// Tiempo CPU del proceso en ms (Linux `/proc/self/stat`, campos
/// utime+stime; ticks a 100 Hz, el estándar de facto en Linux).
pub fn cpu_proceso_ms() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    // El nombre entre paréntesis puede llevar espacios: cortar tras ')'.
    let resto = stat.rsplit_once(')')?.1;
    let campos: Vec<&str> = resto.split_whitespace().collect();
    // Tras ')' el primer campo es state (campo 3); utime=14, stime=15.
    let utime: u64 = campos.get(11)?.parse().ok()?;
    let stime: u64 = campos.get(12)?.parse().ok()?;
    Some((utime + stime) as f64 * 10.0)
}

// ------------------------------------------------------- banco reproducible

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct ConfigBanco {
    pub semilla: u64,
    pub ancho: u32,
    pub alto: u32,
    pub repeticiones: usize,
    pub hilos: usize,
}

impl ConfigBanco {
    pub fn pixeles(&self) -> u64 {
        u64::from(self.ancho) * u64::from(self.alto)
    }
}

/// Generador determinista xorshift64*: misma semilla, misma entrada
/// en cualquier máquina (sin reloj ni aleatoriedad del SO).
pub struct GeneradorDeterminista(u64);

impl GeneradorDeterminista {
    pub fn nuevo(semilla: u64) -> Self {
        Self(if semilla == 0 {
            0x9e37_79b9_7f4a_7c15
        } else {
            semilla
        })
    }
    pub fn siguiente_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    /// f32 en [0,1) con 24 bits de mantisa.
    pub fn siguiente_f32(&mut self) -> f32 {
        (self.siguiente_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn llenar(&mut self, destino: &mut [f32]) {
        for v in destino.iter_mut() {
            *v = self.siguiente_f32();
        }
    }
}

/// Checksum FNV-1a sobre los bits exactos de la salida.
pub fn checksum_f32(datos: &[f32]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for v in datos {
        for byte in v.to_bits().to_le_bytes() {
            h ^= u64::from(byte);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

#[derive(Clone, Debug, Serialize)]
pub struct InformeBanco {
    pub config: ConfigBanco,
    pub escenario: String,
    pub resumen: ResumenBanco,
    pub fps_p95: f64,
    pub checksum_salida: String,
    pub plazo_ms: f64,
    pub cumple_4k60_p95: bool,
    pub gpu_estado: &'static str,
    pub consumo_estado: &'static str,
}

impl InformeBanco {
    pub fn nuevo(
        config: ConfigBanco,
        escenario: impl Into<String>,
        muestras_ms: &[f64],
        checksum: u64,
    ) -> Option<Self> {
        let resumen = resumir_banco(muestras_ms, PLAZO_4K60_MS)?;
        Some(Self {
            config,
            escenario: escenario.into(),
            fps_p95: 1000.0 / resumen.p95_ms.max(1e-9),
            cumple_4k60_p95: resumen.cumple_p95,
            resumen,
            checksum_salida: format!("{checksum:016x}"),
            plazo_ms: PLAZO_4K60_MS,
            gpu_estado: "NOT_MEASURED",
            consumo_estado: "NOT_MEASURED",
        })
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn telemetria_fps_latencia_y_fronteras() {
        let mut t = Telemetria::nueva();
        for _ in 0..100 {
            t.registrar(MuestraFotograma {
                cpu_ms: 10.0,
                gpu_ms: None,
                bytes_movidos: 100_000_000,
            });
        }
        let r = t.resumen(PLAZO_4K60_MS);
        assert_eq!(r.fotogramas, 100);
        assert!((r.fps_p95.unwrap() - 100.0).abs() < 1e-9);
        assert_eq!(r.gpu_estado, "NOT_MEASURED");
        assert_eq!(r.consumo_estado, "NOT_MEASURED");
        assert!(r.consumo_w.is_none());
        // 100 MB en 10 ms = 10 GB/s.
        assert!((r.ancho_banda_gb_s_p95.unwrap() - 10.0).abs() < 1e-9);
        t.registrar_consumo_sensor(65.0);
        assert_eq!(t.resumen(PLAZO_4K60_MS).consumo_estado, "MEDIDO_POR_SENSOR");
        #[cfg(target_os = "linux")]
        {
            assert!(rss_bytes().unwrap() > 0);
            assert!(cpu_proceso_ms().unwrap() >= 0.0);
        }
    }

    #[test]
    fn telemetria_unica_ms_y_ns_misma_muestra() {
        // La copia de ir_optimizacion (ns) y esta (ms) son ahora el
        // mismo acumulador: registrar por las dos vías suma.
        let mut t = Telemetria::nueva();
        t.registrar(MuestraFotograma {
            cpu_ms: 10.0,
            gpu_ms: Some(5.0),
            bytes_movidos: 1_000,
        });
        t.registrar_ns(12_000_000, None);
        let ns = t.resumen_ns();
        assert_eq!(ns.muestras, 2);
        assert_eq!(ns.cpu_p50_ns, Some(10_000_000));
        assert_eq!(ns.gpu_p50_ns, Some(5_000_000));
        assert_eq!(ns.gpu_estado, "MEDIDO");
        assert_eq!(ns.consumo, "NOT_MEASURED");
        let ms = t.resumen(PLAZO_4K60_MS);
        assert_eq!(ms.fotogramas, 2);
        assert_eq!(ms.bytes_movidos_total, 1_000);
        assert_eq!(ms.gpu_estado, "MEDIDO_EN_HARDWARE");
    }

    #[test]
    fn banco_reproducible_misma_semilla_mismo_checksum() {
        let mut a = vec![0.0f32; 10_000];
        let mut b = vec![0.0f32; 10_000];
        GeneradorDeterminista::nuevo(42).llenar(&mut a);
        GeneradorDeterminista::nuevo(42).llenar(&mut b);
        assert_eq!(a, b);
        assert_eq!(checksum_f32(&a), checksum_f32(&b));
        let mut c = vec![0.0f32; 10_000];
        GeneradorDeterminista::nuevo(43).llenar(&mut c);
        assert_ne!(checksum_f32(&a), checksum_f32(&c));
        assert!(a.iter().all(|v| (0.0..1.0).contains(v)));
        let informe = InformeBanco::nuevo(
            ConfigBanco {
                semilla: 42,
                ancho: 3840,
                alto: 2160,
                repeticiones: 30,
                hilos: 4,
            },
            "matriz-planos",
            &[10.0; 30],
            checksum_f32(&a),
        )
        .unwrap();
        assert!(informe.cumple_4k60_p95);
        assert_eq!(informe.gpu_estado, "NOT_MEASURED");
        assert_eq!(informe.config.pixeles(), 8_294_400);
    }
}
