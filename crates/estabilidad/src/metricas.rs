//! Latencias p50/p95/p99, RSS y contador de asignaciones para fugas.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

#[derive(Clone, Debug, Default)]
pub struct Resumen {
    pub n: usize,
    pub min: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
    pub media: f64,
}

/// Percentil por rango más cercano (nearest-rank), muestras sin ordenar.
pub fn percentil(muestras: &[f64], p: f64) -> f64 {
    if muestras.is_empty() {
        return 0.0;
    }
    let mut ordenadas = muestras.to_vec();
    ordenadas.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let rango = ((p / 100.0) * ordenadas.len() as f64).ceil() as usize;
    ordenadas[rango.clamp(1, ordenadas.len()) - 1]
}

pub fn resumir(muestras: &[f64]) -> Resumen {
    if muestras.is_empty() {
        return Resumen::default();
    }
    Resumen {
        n: muestras.len(),
        min: muestras.iter().copied().fold(f64::INFINITY, f64::min),
        p50: percentil(muestras, 50.0),
        p95: percentil(muestras, 95.0),
        p99: percentil(muestras, 99.0),
        max: muestras.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        media: muestras.iter().sum::<f64>() / muestras.len() as f64,
    }
}

/// Mide `f` n veces; devuelve resumen en microsegundos.
pub fn medir<F: FnMut()>(n: usize, mut f: F) -> Resumen {
    // Calentamiento fuera de medición.
    for _ in 0..(n / 20).max(1) {
        f();
    }
    let mut muestras = Vec::with_capacity(n);
    for _ in 0..n {
        let t0 = Instant::now();
        f();
        muestras.push(t0.elapsed().as_secs_f64() * 1e6);
    }
    resumir(&muestras)
}

pub fn rss_bytes() -> Option<u64> {
    let estado = std::fs::read_to_string("/proc/self/status").ok()?;
    for linea in estado.lines() {
        if let Some(resto) = linea.strip_prefix("VmRSS:") {
            let kb: u64 = resto.split_whitespace().next()?.parse().ok()?;
            return Some(kb * 1024);
        }
    }
    None
}

static BYTES_VIVOS: AtomicUsize = AtomicUsize::new(0);
static BYTES_TOTALES: AtomicUsize = AtomicUsize::new(0);

/// Asignador contador: instalar como `#[global_allocator]` en el binario o
/// test que mida fugas; delega en System y lleva la cuenta de bytes vivos.
pub struct Contador;

unsafe impl GlobalAlloc for Contador {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            BYTES_VIVOS.fetch_add(layout.size(), Ordering::Relaxed);
            BYTES_TOTALES.fetch_add(layout.size(), Ordering::Relaxed);
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        BYTES_VIVOS.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, nuevo: usize) -> *mut u8 {
        let nuevo_ptr = unsafe { System.realloc(ptr, layout, nuevo) };
        if !nuevo_ptr.is_null() {
            BYTES_VIVOS.fetch_add(nuevo, Ordering::Relaxed);
            BYTES_VIVOS.fetch_sub(layout.size(), Ordering::Relaxed);
            BYTES_TOTALES.fetch_add(nuevo, Ordering::Relaxed);
        }
        nuevo_ptr
    }
}

pub fn bytes_vivos() -> usize {
    BYTES_VIVOS.load(Ordering::Relaxed)
}
pub fn bytes_totales() -> usize {
    BYTES_TOTALES.load(Ordering::Relaxed)
}
