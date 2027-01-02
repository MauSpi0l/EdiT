//! Presupuesto VRAM: caché residente con desalojo LRU, planificación
//! de tiles ante OOM y recibo honesto de medición.
//!
//! Es el modelo contable que el planificador usa antes de subir un
//! grafo residente: ninguna asignación supera el presupuesto útil
//! (capacidad menos reserva), los fijados (salida en curso, planos
//! fuente del fotograma) nunca se desalojan, y si algo no cabe se
//! rechaza con error nombrado o se parte en tiles — nunca se baja
//! calidad ni resolución en silencio.
//!
//! Sin GPU física en esta máquina, la medición de hardware es
//! `NOT_MEASURED` ([`hardware_receipt`]); el recibo del caché se
//! nombra `MODELO_CONTABLE`, no medición.

use serde::Serialize;
use std::collections::HashMap;

/// Presupuesto de memoria gráfica: capacidad total y reserva
/// intocable (presentación, driver, salida).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct VramBudget {
    pub capacity_bytes: u64,
    pub reserved_bytes: u64,
}

impl VramBudget {
    pub fn new(capacity_bytes: u64, reserved_bytes: u64) -> Self {
        Self {
            capacity_bytes,
            reserved_bytes: reserved_bytes.min(capacity_bytes),
        }
    }
    pub fn usable_bytes(&self) -> u64 {
        self.capacity_bytes - self.reserved_bytes
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VramError {
    /// La entrada sola supera todo el presupuesto útil.
    ExcedePresupuesto { needed: u64, usable: u64 },
    /// Cabe en el presupuesto, pero lo fijado no deja sitio.
    SinEspacio { needed: u64, usable: u64 },
    /// Ni el tile mínimo (con halo) cabe en el presupuesto.
    TileNoCabe {
        min_tile_bytes: u64,
        budget_bytes: u64,
    },
}

impl std::fmt::Display for VramError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ExcedePresupuesto { needed, usable } => {
                write!(
                    f,
                    "entrada de {needed} B supera el presupuesto VRAM útil de {usable} B"
                )
            }
            Self::SinEspacio { needed, usable } => {
                write!(
                    f,
                    "sin espacio VRAM para {needed} B (útil {usable} B, resto fijado)"
                )
            }
            Self::TileNoCabe {
                min_tile_bytes,
                budget_bytes,
            } => {
                write!(
                    f,
                    "tile mínimo de {min_tile_bytes} B no cabe en {budget_bytes} B de VRAM"
                )
            }
        }
    }
}
impl std::error::Error for VramError {}

#[derive(Clone, Copy, Debug)]
struct Entry {
    bytes: u64,
    pinned: bool,
    last_use: u64,
}

/// Resultado de una inserción: qué se desalojó para hacer sitio.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Evictions {
    pub evicted: Vec<u64>,
    pub evicted_bytes: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct VramStats {
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub evicted_bytes: u64,
    pub insertions: u64,
    pub rejections: u64,
}

/// Caché residente con presupuesto duro y desalojo LRU de no fijados.
#[derive(Clone, Debug)]
pub struct VramCache {
    budget: VramBudget,
    entries: HashMap<u64, Entry>,
    used: u64,
    peak: u64,
    clock: u64,
    stats: VramStats,
}

impl VramCache {
    pub fn new(budget: VramBudget) -> Self {
        Self {
            budget,
            entries: HashMap::new(),
            used: 0,
            peak: 0,
            clock: 0,
            stats: VramStats::default(),
        }
    }
    pub fn budget(&self) -> VramBudget {
        self.budget
    }
    pub fn used_bytes(&self) -> u64 {
        self.used
    }
    pub fn peak_bytes(&self) -> u64 {
        self.peak
    }
    pub fn contains(&self, id: u64) -> bool {
        self.entries.contains_key(&id)
    }
    pub fn stats(&self) -> VramStats {
        self.stats
    }

    /// Marca uso (hit si existe): pasa a ser el más reciente.
    pub fn touch(&mut self, id: u64) -> bool {
        self.clock += 1;
        match self.entries.get_mut(&id) {
            Some(e) => {
                e.last_use = self.clock;
                self.stats.hits += 1;
                true
            }
            None => {
                self.stats.misses += 1;
                false
            }
        }
    }

    pub fn remove(&mut self, id: u64) -> Option<u64> {
        let e = self.entries.remove(&id)?;
        self.used -= e.bytes;
        Some(e.bytes)
    }

    /// Inserta (o reemplaza) una entrada. Desaloja LRU no fijados
    /// hasta que quepa; si ni así cabe, error nombrado y el estado
    /// queda intacto (sin desalojos parciales).
    pub fn insert(&mut self, id: u64, bytes: u64, pinned: bool) -> Result<Evictions, VramError> {
        let usable = self.budget.usable_bytes();
        if bytes > usable {
            self.stats.rejections += 1;
            return Err(VramError::ExcedePresupuesto {
                needed: bytes,
                usable,
            });
        }
        let replaced = self.entries.get(&id).map_or(0, |e| e.bytes);
        let projected = self.used - replaced + bytes;
        // Plan de desalojo sin tocar estado hasta saber que cabe.
        let mut evict: Vec<(u64, u64)> = Vec::new(); // (id, bytes)
        if projected > usable {
            let mut candidates: Vec<(u64, u64, u64)> = self
                .entries
                .iter()
                .filter(|(k, e)| **k != id && !e.pinned)
                .map(|(k, e)| (e.last_use, *k, e.bytes))
                .collect();
            candidates.sort_unstable();
            let mut freed = 0u64;
            for (_, k, b) in candidates {
                if projected - freed <= usable {
                    break;
                }
                freed += b;
                evict.push((k, b));
            }
            if projected - freed > usable {
                self.stats.rejections += 1;
                return Err(VramError::SinEspacio {
                    needed: bytes,
                    usable,
                });
            }
        }
        let mut out = Evictions::default();
        for (k, b) in evict {
            self.entries.remove(&k);
            self.used -= b;
            out.evicted.push(k);
            out.evicted_bytes += b;
        }
        self.stats.evictions += out.evicted.len() as u64;
        self.stats.evicted_bytes += out.evicted_bytes;
        self.clock += 1;
        if let Some(old) = self.entries.insert(
            id,
            Entry {
                bytes,
                pinned,
                last_use: self.clock,
            },
        ) {
            self.used -= old.bytes;
        }
        self.used += bytes;
        self.peak = self.peak.max(self.used);
        self.stats.insertions += 1;
        Ok(out)
    }

    /// Recibo del modelo contable (no es medición de hardware).
    pub fn receipt(&self) -> VramReceipt {
        VramReceipt {
            estado: EstadoMedicion::ModeloContable,
            budget_bytes: self.budget.capacity_bytes,
            reserved_bytes: self.budget.reserved_bytes,
            peak_bytes: Some(self.peak),
            used_bytes: Some(self.used),
            evictions: self.stats.evictions,
            nota: "contabilidad del caché residente; sin GPU física no es medición de hardware",
        }
    }
}

/// Plan de tiles para un plano que no cabe entero: tiras de ancho
/// completo si caben; si no, tiles más estrechos. El halo (vecindad)
/// se cobra en cada tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct TilePlan {
    pub tile_w: u32,
    pub tile_h: u32,
    pub cols: u32,
    pub rows: u32,
    pub bytes_per_tile: u64,
    pub budget_bytes: u64,
}

impl TilePlan {
    pub fn total_tiles(&self) -> u32 {
        self.cols * self.rows
    }
}

/// Parte `width`x`height` en tiles que quepan en `budget_bytes`
/// contando `planes` planos simultáneos (ping-pong) de
/// `bytes_per_pixel` (8 en FP16, 16 en FP32) y `halo` píxeles de
/// vecindad por lado. Prefiere el tile más grande posible en tiras.
pub fn plan_tiles(
    width: u32,
    height: u32,
    bytes_per_pixel: u64,
    planes: u64,
    budget_bytes: u64,
    halo: u32,
) -> Result<TilePlan, VramError> {
    let bpp = bytes_per_pixel.max(1) * planes.max(1);
    let tile_bytes = |w: u32, h: u32| -> u64 {
        (w as u64 + 2 * halo as u64) * (h as u64 + 2 * halo as u64) * bpp
    };
    if width == 0 || height == 0 {
        return Ok(TilePlan {
            tile_w: width,
            tile_h: height,
            cols: 0,
            rows: 0,
            bytes_per_tile: 0,
            budget_bytes,
        });
    }
    // ¿Cabe entero?
    if tile_bytes(width, height) <= budget_bytes {
        return Ok(TilePlan {
            tile_w: width,
            tile_h: height,
            cols: 1,
            rows: 1,
            bytes_per_tile: tile_bytes(width, height),
            budget_bytes,
        });
    }
    // Tiras de ancho completo: mayor alto que quepa.
    let row_bytes = (width as u64 + 2 * halo as u64) * bpp;
    let max_rows = (budget_bytes / row_bytes).saturating_sub(2 * halo as u64);
    if max_rows >= 1 {
        let tile_h = (max_rows.min(height as u64)) as u32;
        return Ok(TilePlan {
            tile_w: width,
            tile_h,
            cols: 1,
            rows: height.div_ceil(tile_h),
            bytes_per_tile: tile_bytes(width, tile_h),
            budget_bytes,
        });
    }
    // Ni una fila: tiles cuadrados decrecientes (potencias de dos).
    let mut side = width.min(height).next_power_of_two();
    while side >= 1 {
        let (tw, th) = (side.min(width), side.min(height));
        if tile_bytes(tw, th) <= budget_bytes {
            return Ok(TilePlan {
                tile_w: tw,
                tile_h: th,
                cols: width.div_ceil(tw),
                rows: height.div_ceil(th),
                bytes_per_tile: tile_bytes(tw, th),
                budget_bytes,
            });
        }
        if side == 1 {
            break;
        }
        side /= 2;
    }
    Err(VramError::TileNoCabe {
        min_tile_bytes: tile_bytes(1, 1),
        budget_bytes,
    })
}

/// Estado de medición del recibo. `NOT_MEASURED` es el único valor
/// honesto sin GPU física donde medir.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum EstadoMedicion {
    #[serde(rename = "NOT_MEASURED")]
    NotMeasured,
    #[serde(rename = "MODELO_CONTABLE")]
    ModeloContable,
    #[serde(rename = "MEDIDO_EN_HARDWARE")]
    MedidoEnHardware,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct VramReceipt {
    pub estado: EstadoMedicion,
    pub budget_bytes: u64,
    pub reserved_bytes: u64,
    pub peak_bytes: Option<u64>,
    pub used_bytes: Option<u64>,
    pub evictions: u64,
    pub nota: &'static str,
}

/// Recibo de hardware: sin GPU física accesible desde este proceso,
/// no hay medición que declarar.
pub fn hardware_receipt(budget: VramBudget) -> VramReceipt {
    VramReceipt {
        estado: EstadoMedicion::NotMeasured,
        budget_bytes: budget.capacity_bytes,
        reserved_bytes: budget.reserved_bytes,
        peak_bytes: None,
        used_bytes: None,
        evictions: 0,
        nota: "sin GPU física medida en este entorno; presupuesto y LRU son modelo contable",
    }
}
