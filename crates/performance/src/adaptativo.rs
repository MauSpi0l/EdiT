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
        ram_disponible_mib: super::available_mib(),
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Presupuesto {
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
pub fn presupuesto(ram_gb: u32, nucleos: usize) -> Presupuesto {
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
    Presupuesto {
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
pub fn candidatos(p: &Presupuesto, ancho: u32, alto: u32) -> Vec<Candidato> {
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

/// Arena reutilizable: asigna una vez, reusa sin asignar en caliente.
#[derive(Default)]
pub struct Arena {
    buf: Vec<u8>,
    pub reutilizaciones: u64,
    pub crecimientos: u64,
}
impl Arena {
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
        let mut a = Arena::default();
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
}
