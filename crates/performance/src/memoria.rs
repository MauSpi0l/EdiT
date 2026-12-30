//! Caché multinivel y memoria GPU adaptativa (paquete A, 2026-12-30).
//!
//! - [`CacheMultinivel`]: L1 pequeña y caliente + L2 grande, ambas
//!   LRU con presupuesto en bytes. Un acierto en L2 promueve a L1; el
//!   desalojo de L1 degrada a L2 (no se pierde el cálculo); solo el
//!   desalojo de L2 expulsa. Valores en `Arc`: compartir es zero-copy.
//!   Contadores por nivel para medir dónde acierta cada consumidor.
//! - [`MemoriaGpuAdaptativa`]: la fracción útil de VRAM se adapta a
//!   eventos reales (OOM baja de inmediato, presión sostenida baja
//!   con histéresis, fotogramas sanos sostenidos suben despacio) y
//!   alimenta [`crate::vram::plan_tiles`]. Sin GPU física el recibo
//!   sigue siendo `NOT_MEASURED`: esto es el controlador, no una
//!   medición de hardware.

use crate::vram::{TilePlan, VramBudget, VramError, VramReceipt, hardware_receipt, plan_tiles};
use serde::Serialize;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex};

// ------------------------------------------------------------- multinivel

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct EstadisticasCache {
    pub aciertos_l1: u64,
    pub aciertos_l2: u64,
    pub fallos: u64,
    pub promociones: u64,
    pub degradaciones: u64,
    pub expulsiones: u64,
    pub rechazos: u64,
    pub bytes_l1: u64,
    pub bytes_l2: u64,
    pub entradas_l1: usize,
    pub entradas_l2: usize,
}

struct Entrada<V> {
    valor: Arc<V>,
    bytes: u64,
    uso: u64,
}

struct Nivel<K, V> {
    mapa: HashMap<K, Entrada<V>>,
    presupuesto: u64,
    usados: u64,
}

impl<K: Eq + Hash + Clone, V> Nivel<K, V> {
    fn nuevo(presupuesto: u64) -> Self {
        Self {
            mapa: HashMap::new(),
            presupuesto,
            usados: 0,
        }
    }
    fn quitar(&mut self, clave: &K) -> Option<Entrada<V>> {
        let e = self.mapa.remove(clave)?;
        self.usados -= e.bytes;
        Some(e)
    }
    fn victima_lru(&self) -> Option<K> {
        self.mapa
            .iter()
            .min_by_key(|(_, e)| e.uso)
            .map(|(k, _)| k.clone())
    }
}

struct Interior<K, V> {
    l1: Nivel<K, V>,
    l2: Nivel<K, V>,
    reloj: u64,
    stats: EstadisticasCache,
}

/// Caché de dos niveles con presupuestos en bytes, segura entre hilos.
pub struct CacheMultinivel<K, V> {
    interior: Mutex<Interior<K, V>>,
}

impl<K: Eq + Hash + Clone, V> CacheMultinivel<K, V> {
    pub fn nueva(presupuesto_l1: u64, presupuesto_l2: u64) -> Self {
        Self {
            interior: Mutex::new(Interior {
                l1: Nivel::nuevo(presupuesto_l1),
                l2: Nivel::nuevo(presupuesto_l2.max(presupuesto_l1)),
                reloj: 0,
                stats: EstadisticasCache::default(),
            }),
        }
    }

    fn degradar_hasta_caber(g: &mut Interior<K, V>) {
        while g.l1.usados > g.l1.presupuesto {
            let Some(victima) = g.l1.victima_lru() else {
                break;
            };
            let e = g.l1.quitar(&victima).expect("víctima existe");
            g.stats.degradaciones += 1;
            Self::insertar_l2(g, victima, e);
        }
    }

    fn insertar_l2(g: &mut Interior<K, V>, clave: K, entrada: Entrada<V>) {
        if let Some(vieja) = g.l2.quitar(&clave) {
            drop(vieja);
        }
        g.l2.usados += entrada.bytes;
        g.l2.mapa.insert(clave, entrada);
        while g.l2.usados > g.l2.presupuesto {
            let Some(victima) = g.l2.victima_lru() else {
                break;
            };
            g.l2.quitar(&victima);
            g.stats.expulsiones += 1;
        }
    }

    /// Busca en L1 y luego en L2 (promoviendo el acierto). El valor
    /// devuelto es el mismo `Arc` para todos los consumidores.
    pub fn obtener(&self, clave: &K) -> Option<Arc<V>> {
        let mut g = self.interior.lock().unwrap();
        g.reloj += 1;
        let reloj = g.reloj;
        let acierto_l1 = g.l1.mapa.get_mut(clave).map(|e| {
            e.uso = reloj;
            Arc::clone(&e.valor)
        });
        if let Some(valor) = acierto_l1 {
            g.stats.aciertos_l1 += 1;
            return Some(valor);
        }
        if let Some(mut e) = g.l2.quitar(clave) {
            g.stats.aciertos_l2 += 1;
            e.uso = reloj;
            let valor = Arc::clone(&e.valor);
            if e.bytes <= g.l1.presupuesto {
                g.stats.promociones += 1;
                g.l1.usados += e.bytes;
                g.l1.mapa.insert(clave.clone(), e);
                Self::degradar_hasta_caber(&mut g);
            } else {
                Self::insertar_l2(&mut g, clave.clone(), e);
            }
            return Some(valor);
        }
        g.stats.fallos += 1;
        None
    }

    /// Inserta declarando el tamaño en bytes. `false` si la entrada
    /// sola supera el presupuesto L2 (rechazo nombrado en stats).
    pub fn insertar(&self, clave: K, valor: V, bytes: u64) -> bool {
        let mut g = self.interior.lock().unwrap();
        if bytes > g.l2.presupuesto {
            g.stats.rechazos += 1;
            return false;
        }
        g.reloj += 1;
        let entrada = Entrada {
            valor: Arc::new(valor),
            bytes,
            uso: g.reloj,
        };
        // Sustitución: fuera la copia anterior de cualquier nivel.
        g.l1.quitar(&clave);
        g.l2.quitar(&clave);
        if bytes <= g.l1.presupuesto {
            g.l1.usados += bytes;
            g.l1.mapa.insert(clave, entrada);
            Self::degradar_hasta_caber(&mut g);
        } else {
            Self::insertar_l2(&mut g, clave, entrada);
        }
        true
    }

    pub fn estadisticas(&self) -> EstadisticasCache {
        let g = self.interior.lock().unwrap();
        let mut s = g.stats;
        s.bytes_l1 = g.l1.usados;
        s.bytes_l2 = g.l2.usados;
        s.entradas_l1 = g.l1.mapa.len();
        s.entradas_l2 = g.l2.mapa.len();
        s
    }
}

// ------------------------------------------------------------- GPU adaptativa

/// Evento observado de la ruta GPU (o de su modelo contable).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EventoGpu {
    /// Fotograma dentro del plazo sin presión de memoria.
    FotogramaSano { ms: f64, plazo_ms: f64 },
    /// Presión de memoria declarada por el driver/sistema.
    PresionMemoria,
    /// Asignación rechazada por falta de VRAM.
    Oom,
}

/// Controlador adaptativo de la fracción útil de VRAM.
#[derive(Clone, Debug, Serialize)]
pub struct MemoriaGpuAdaptativa {
    pub capacidad_bytes: u64,
    pub fraccion_util: f64,
    pub fraccion_minima: f64,
    pub fraccion_maxima: f64,
    pub ajustes: u64,
    pub ooms: u64,
    #[serde(skip)]
    racha_sana: u32,
    #[serde(skip)]
    racha_presion: u32,
}

impl MemoriaGpuAdaptativa {
    /// Arranca conservador: 85 % útil, suelo 40 %, techo 95 %.
    pub fn nueva(capacidad_bytes: u64) -> Self {
        Self {
            capacidad_bytes,
            fraccion_util: 0.85,
            fraccion_minima: 0.40,
            fraccion_maxima: 0.95,
            ajustes: 0,
            ooms: 0,
            racha_sana: 0,
            racha_presion: 0,
        }
    }

    pub fn observar(&mut self, evento: EventoGpu) {
        match evento {
            EventoGpu::Oom => {
                self.ooms += 1;
                self.racha_sana = 0;
                self.racha_presion = 0;
                // OOM: recorte inmediato y fuerte, sin esperar histéresis.
                self.fraccion_util = (self.fraccion_util * 0.75).max(self.fraccion_minima);
                self.ajustes += 1;
            }
            EventoGpu::PresionMemoria => {
                self.racha_sana = 0;
                self.racha_presion += 1;
                if self.racha_presion >= 3 {
                    self.racha_presion = 0;
                    self.fraccion_util = (self.fraccion_util * 0.90).max(self.fraccion_minima);
                    self.ajustes += 1;
                }
            }
            EventoGpu::FotogramaSano { ms, plazo_ms } => {
                if !ms.is_finite() || !plazo_ms.is_finite() || plazo_ms <= 0.0 {
                    return;
                }
                if ms <= plazo_ms {
                    self.racha_presion = 0;
                    self.racha_sana += 1;
                    // Subida lenta: 120 fotogramas sanos (2 s a 60 fps)
                    // por cada +2 puntos, para no oscilar.
                    if self.racha_sana >= 120 {
                        self.racha_sana = 0;
                        let nueva = (self.fraccion_util + 0.02).min(self.fraccion_maxima);
                        if nueva > self.fraccion_util {
                            self.fraccion_util = nueva;
                            self.ajustes += 1;
                        }
                    }
                } else {
                    self.racha_sana = 0;
                }
            }
        }
    }

    pub fn presupuesto(&self) -> VramBudget {
        let util = (self.capacidad_bytes as f64 * self.fraccion_util) as u64;
        VramBudget::new(
            self.capacidad_bytes,
            self.capacidad_bytes.saturating_sub(util),
        )
    }

    /// Plan de tiles para un plano con el presupuesto adaptado actual.
    pub fn plan_tiles(
        &self,
        ancho: u32,
        alto: u32,
        bytes_por_pixel: u64,
        planos: u64,
        halo: u32,
    ) -> Result<TilePlan, VramError> {
        plan_tiles(
            ancho,
            alto,
            bytes_por_pixel,
            planos,
            self.presupuesto().usable_bytes(),
            halo,
        )
    }

    /// Recibo honesto: sin GPU física medida, `NOT_MEASURED`.
    pub fn recibo_hardware(&self) -> VramReceipt {
        hardware_receipt(self.presupuesto())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::vram::EstadoMedicion;

    #[test]
    fn multinivel_promueve_degrada_y_expulsa() {
        // L1 100 B, L2 300 B; entradas de 60 B.
        let cache: CacheMultinivel<u64, Vec<u8>> = CacheMultinivel::nueva(100, 300);
        assert!(cache.insertar(1, vec![1; 60], 60));
        assert!(cache.insertar(2, vec![2; 60], 60)); // 1 degrada a L2
        let s = cache.estadisticas();
        assert_eq!((s.entradas_l1, s.entradas_l2), (1, 1));
        assert_eq!(s.degradaciones, 1);
        // Acierto L2 promueve 1 y degrada 2.
        let v = cache.obtener(&1).unwrap();
        assert_eq!(v[0], 1);
        let s = cache.estadisticas();
        assert_eq!(s.aciertos_l2, 1);
        assert_eq!(s.promociones, 1);
        // Acierto L1 no toca L2.
        assert!(cache.obtener(&1).is_some());
        assert_eq!(cache.estadisticas().aciertos_l1, 1);
        // Llenar hasta expulsar de L2: caben 1 en L1 + 5 en L2 (300/60).
        for k in 3..=8u64 {
            assert!(cache.insertar(k, vec![k as u8; 60], 60));
        }
        let s = cache.estadisticas();
        assert!(s.bytes_l1 <= 100 && s.bytes_l2 <= 300);
        assert!(s.expulsiones >= 1);
        assert!(cache.obtener(&999).is_none());
        assert_eq!(cache.estadisticas().fallos, 1);
        // Entrada mayor que L2: rechazo; mayor que L1 pero no L2: a L2.
        assert!(!cache.insertar(50, vec![0; 400], 400));
        assert!(cache.insertar(51, vec![0; 150], 150));
        assert!(cache.obtener(&51).is_some());
        assert_eq!(cache.estadisticas().rechazos, 1);
        // Compartir es el mismo Arc.
        let a = cache.obtener(&51).unwrap();
        let b = cache.obtener(&51).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
    }

    #[test]
    fn gpu_adaptativa_oom_presion_y_recuperacion() {
        let mut gpu = MemoriaGpuAdaptativa::nueva(8 * 1024 * 1024 * 1024);
        assert!((gpu.fraccion_util - 0.85).abs() < 1e-12);
        let util_antes = gpu.presupuesto().usable_bytes();
        gpu.observar(EventoGpu::Oom);
        assert!((gpu.fraccion_util - 0.6375).abs() < 1e-12);
        assert!(gpu.presupuesto().usable_bytes() < util_antes);
        // Presión: histéresis de 3.
        gpu.observar(EventoGpu::PresionMemoria);
        gpu.observar(EventoGpu::PresionMemoria);
        assert!((gpu.fraccion_util - 0.6375).abs() < 1e-12);
        gpu.observar(EventoGpu::PresionMemoria);
        assert!((gpu.fraccion_util - 0.57375).abs() < 1e-12);
        // Recuperación lenta: 119 sanos no bastan, 120 sí (+0.02).
        for _ in 0..119 {
            gpu.observar(EventoGpu::FotogramaSano {
                ms: 10.0,
                plazo_ms: 16.667,
            });
        }
        assert!((gpu.fraccion_util - 0.57375).abs() < 1e-12);
        gpu.observar(EventoGpu::FotogramaSano {
            ms: 10.0,
            plazo_ms: 16.667,
        });
        assert!((gpu.fraccion_util - 0.59375).abs() < 1e-12);
        // Suelo duro ante OOMs repetidos.
        for _ in 0..20 {
            gpu.observar(EventoGpu::Oom);
        }
        assert_eq!(gpu.fraccion_util, gpu.fraccion_minima);
        assert_eq!(gpu.ooms, 21);
        // Tiles 4K FP16 ping-pong con el presupuesto adaptado caben o
        // se parten, nunca exceden el presupuesto.
        let plan = gpu.plan_tiles(3840, 2160, 8, 2, 2).unwrap();
        assert!(plan.bytes_per_tile <= gpu.presupuesto().usable_bytes());
        // Recibo de hardware honesto.
        assert_eq!(gpu.recibo_hardware().estado, EstadoMedicion::NotMeasured);
    }
}
