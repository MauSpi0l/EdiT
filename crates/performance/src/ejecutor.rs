//! Ejecución paralela con dependencias, pool persistente y búferes
//! reutilizables (paquete A rendimiento, 2026-12-30).
//!
//! Hasta ahora el DAG incremental de `douno-nucleos` evaluaba en serie
//! y `mapa_paralelo` creaba hilos por llamada. Aquí:
//! - [`planificar`]: planificación por dependencias con rango
//!   ascendente (HLFET: camino crítico desde cada tarea), niveles,
//!   asignación a hilos por list-scheduling y cota inferior honesta
//!   (`max(camino_crítico, trabajo/hilos)`); el makespan estimado
//!   nunca se declara menor que esa cota.
//! - [`Pool`]: hilos persistentes con cola compartida (reparto
//!   dinámico: quien termina toma la siguiente tarea), envío
//!   asíncrono con [`Handle`] (`poll`/`esperar`/`cancelar` antes de
//!   arrancar). Sin runtime externo: `std::thread` + `Condvar`.
//! - [`ejecutar_grafo`]: ejecuta el DAG en el pool respetando
//!   dependencias; un pánico en una tarea se propaga como error
//!   nombrado, nunca cuelga el grafo.
//! - [`PoolBuferes`]: reutilización de `Vec<f32>` por capacidad
//!   (best-fit) con adopción zero-copy de vectores existentes y
//!   contadores de asignaciones/reutilizaciones para medir el ahorro.
//! - [`ResumenBanco`]: percentiles p50/p95/p99 (nearest-rank) y
//!   veredicto contra el plazo 4K60 (16,667 ms) sobre p95 y p99,
//!   no sobre la media.

use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};

// ---------------------------------------------------------------- tareas

/// Tarea del grafo: dependencias por índice y costo estimado (ns).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Tarea {
    pub nombre: String,
    pub dependencias: Vec<usize>,
    pub costo_ns: u64,
}

impl Tarea {
    pub fn nueva(nombre: impl Into<String>, dependencias: Vec<usize>, costo_ns: u64) -> Self {
        Self {
            nombre: nombre.into(),
            dependencias,
            costo_ns: costo_ns.max(1),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ErrorGrafo {
    DependenciaInexistente { tarea: usize, dependencia: usize },
    Autodependencia { tarea: usize },
    Ciclo { tareas_en_ciclo: Vec<usize> },
    SinHilos,
    PanicoEnTarea { tarea: usize },
    Cancelada,
}

impl std::fmt::Display for ErrorGrafo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DependenciaInexistente { tarea, dependencia } => {
                write!(f, "tarea {tarea} depende de {dependencia}, inexistente")
            }
            Self::Autodependencia { tarea } => write!(f, "tarea {tarea} depende de sí misma"),
            Self::Ciclo { tareas_en_ciclo } => write!(f, "ciclo entre tareas {tareas_en_ciclo:?}"),
            Self::SinHilos => write!(f, "planificación sin hilos"),
            Self::PanicoEnTarea { tarea } => write!(f, "pánico ejecutando la tarea {tarea}"),
            Self::Cancelada => write!(f, "tarea cancelada antes de arrancar"),
        }
    }
}
impl std::error::Error for ErrorGrafo {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Asignacion {
    pub tarea: usize,
    pub hilo: usize,
    pub inicio_ns: u64,
    pub fin_ns: u64,
}

/// Plan de ejecución: niveles, camino crítico, makespan estimado por
/// list-scheduling y cota inferior teórica.
#[derive(Clone, Debug, Serialize)]
pub struct Plan {
    pub niveles: Vec<Vec<usize>>,
    pub rango_ascendente_ns: Vec<u64>,
    pub asignaciones: Vec<Asignacion>,
    pub makespan_ns: u64,
    pub camino_critico_ns: u64,
    pub trabajo_total_ns: u64,
    pub cota_inferior_ns: u64,
    pub hilos: usize,
}

impl Plan {
    /// Paralelismo medio realmente aprovechable según el plan.
    pub fn paralelismo_medio(&self) -> f64 {
        if self.makespan_ns == 0 {
            0.0
        } else {
            self.trabajo_total_ns as f64 / self.makespan_ns as f64
        }
    }
    /// Eficiencia frente a la cota inferior (1.0 = óptimo demostrable).
    pub fn eficiencia_vs_cota(&self) -> f64 {
        if self.makespan_ns == 0 {
            1.0
        } else {
            self.cota_inferior_ns as f64 / self.makespan_ns as f64
        }
    }
}

fn sucesores(tareas: &[Tarea]) -> Vec<Vec<usize>> {
    let mut suc = vec![Vec::new(); tareas.len()];
    for (i, t) in tareas.iter().enumerate() {
        for &d in &t.dependencias {
            suc[d].push(i);
        }
    }
    suc
}

fn validar(tareas: &[Tarea]) -> Result<Vec<usize>, ErrorGrafo> {
    // Kahn: devuelve orden topológico o las tareas atrapadas en ciclo.
    let n = tareas.len();
    let mut grado = vec![0usize; n];
    for (i, t) in tareas.iter().enumerate() {
        for &d in &t.dependencias {
            if d == i {
                return Err(ErrorGrafo::Autodependencia { tarea: i });
            }
            if d >= n {
                return Err(ErrorGrafo::DependenciaInexistente {
                    tarea: i,
                    dependencia: d,
                });
            }
            grado[i] += 1;
        }
    }
    let suc = sucesores(tareas);
    let mut cola: VecDeque<usize> = (0..n).filter(|&i| grado[i] == 0).collect();
    let mut orden = Vec::with_capacity(n);
    while let Some(i) = cola.pop_front() {
        orden.push(i);
        for &s in &suc[i] {
            grado[s] -= 1;
            if grado[s] == 0 {
                cola.push_back(s);
            }
        }
    }
    if orden.len() != n {
        let en_ciclo: Vec<usize> = (0..n).filter(|&i| grado[i] > 0).collect();
        return Err(ErrorGrafo::Ciclo {
            tareas_en_ciclo: en_ciclo,
        });
    }
    Ok(orden)
}

/// Planifica por list-scheduling con prioridad de rango ascendente
/// (HLFET). Determinista: empates por índice de tarea e hilo.
pub fn planificar(tareas: &[Tarea], hilos: usize) -> Result<Plan, ErrorGrafo> {
    if hilos == 0 {
        return Err(ErrorGrafo::SinHilos);
    }
    let orden = validar(tareas)?;
    let n = tareas.len();
    let suc = sucesores(tareas);
    // Niveles: cadena de dependencias más larga hasta cada tarea.
    let mut nivel = vec![0usize; n];
    for &i in &orden {
        for &d in &tareas[i].dependencias {
            nivel[i] = nivel[i].max(nivel[d] + 1);
        }
    }
    let max_nivel = nivel.iter().max().copied().unwrap_or(0);
    let mut niveles = vec![Vec::new(); if n == 0 { 0 } else { max_nivel + 1 }];
    for (i, &nv) in nivel.iter().enumerate() {
        niveles[nv].push(i);
    }
    // Rango ascendente: costo propio + peor camino hasta el final.
    let mut rango = vec![0u64; n];
    for &i in orden.iter().rev() {
        rango[i] = tareas[i].costo_ns + suc[i].iter().map(|&s| rango[s]).max().unwrap_or(0);
    }
    let camino_critico = rango.iter().max().copied().unwrap_or(0);
    let trabajo: u64 = tareas.iter().map(|t| t.costo_ns).sum();
    // List-scheduling por eventos: en cada instante, tareas listas
    // (dependencias terminadas) ordenadas por rango descendente se
    // asignan a hilos libres (el de menor índice).
    let mut restantes: Vec<usize> = tareas.iter().map(|t| t.dependencias.len()).collect();
    let mut fin_dep = vec![0u64; n]; // cuándo terminan todas sus dependencias
    let mut libre_en = vec![0u64; hilos];
    let mut asignaciones: Vec<Asignacion> = Vec::with_capacity(n);
    let mut en_curso: Vec<(u64, usize)> = Vec::new(); // (fin, tarea)
    let mut listas: Vec<usize> = (0..n).filter(|&i| restantes[i] == 0).collect();
    let mut ahora = 0u64;
    while asignaciones.len() < n {
        listas.sort_by(|&a, &b| rango[b].cmp(&rango[a]).then(a.cmp(&b)));
        let mut progreso = true;
        while progreso {
            progreso = false;
            if let Some(pos) = listas.iter().position(|&i| fin_dep[i] <= ahora)
                && let Some(hilo) = (0..hilos).find(|&h| libre_en[h] <= ahora)
            {
                let i = listas.remove(pos);
                let fin = ahora + tareas[i].costo_ns;
                libre_en[hilo] = fin;
                asignaciones.push(Asignacion {
                    tarea: i,
                    hilo,
                    inicio_ns: ahora,
                    fin_ns: fin,
                });
                en_curso.push((fin, i));
                progreso = true;
            }
        }
        if asignaciones.len() >= n {
            break;
        }
        // Avanzar al próximo fin de tarea en curso.
        let Some(&proximo) = en_curso.iter().map(|(fin, _)| fin).min() else {
            break; // inalcanzable tras validar (sin ciclos)
        };
        ahora = proximo;
        let terminadas: Vec<usize> = en_curso
            .iter()
            .filter(|(fin, _)| *fin <= ahora)
            .map(|(_, i)| *i)
            .collect();
        en_curso.retain(|(fin, _)| *fin > ahora);
        for i in terminadas {
            for &s in &suc[i] {
                fin_dep[s] = fin_dep[s].max(ahora);
                restantes[s] -= 1;
                if restantes[s] == 0 {
                    listas.push(s);
                }
            }
        }
    }
    asignaciones.sort_by_key(|a| (a.inicio_ns, a.hilo, a.tarea));
    let makespan = asignaciones.iter().map(|a| a.fin_ns).max().unwrap_or(0);
    let cota = camino_critico.max(trabajo.div_ceil(hilos as u64));
    Ok(Plan {
        niveles,
        rango_ascendente_ns: rango,
        asignaciones,
        makespan_ns: makespan,
        camino_critico_ns: camino_critico,
        trabajo_total_ns: trabajo,
        cota_inferior_ns: cota,
        hilos,
    })
}

// ---------------------------------------------------------------- pool

type Trabajo = Box<dyn FnOnce() + Send + 'static>;
type EstadoHandle<R> = Arc<(Mutex<Option<Result<R, ErrorGrafo>>>, Condvar)>;

struct ColaPool {
    cola: Mutex<VecDeque<Trabajo>>,
    aviso: Condvar,
    cerrado: AtomicBool,
    completadas: AtomicU64,
    canceladas: AtomicU64,
}

/// Pool de hilos persistentes. La cola compartida reparte de forma
/// dinámica (quien termina toma la siguiente): no se crean hilos por
/// fotograma ni por llamada.
pub struct Pool {
    interior: Arc<ColaPool>,
    hilos: Vec<std::thread::JoinHandle<()>>,
}

impl Pool {
    pub fn nuevo(hilos: usize) -> Self {
        let hilos = hilos.max(1);
        let interior = Arc::new(ColaPool {
            cola: Mutex::new(VecDeque::new()),
            aviso: Condvar::new(),
            cerrado: AtomicBool::new(false),
            completadas: AtomicU64::new(0),
            canceladas: AtomicU64::new(0),
        });
        let mut handles = Vec::with_capacity(hilos);
        for id in 0..hilos {
            let interior = Arc::clone(&interior);
            handles.push(
                std::thread::Builder::new()
                    .name(format!("edit-pool-{id}"))
                    .spawn(move || {
                        loop {
                            let trabajo = {
                                let mut cola = interior.cola.lock().unwrap();
                                loop {
                                    if let Some(t) = cola.pop_front() {
                                        break Some(t);
                                    }
                                    if interior.cerrado.load(Ordering::Acquire) {
                                        break None;
                                    }
                                    cola = interior.aviso.wait(cola).unwrap();
                                }
                            };
                            let Some(trabajo) = trabajo else { break };
                            // Un pánico en un trabajo no mata el hilo del pool.
                            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(trabajo));
                        }
                    })
                    .expect("crear hilo del pool"),
            );
        }
        Self {
            interior,
            hilos: handles,
        }
    }

    pub fn hilos(&self) -> usize {
        self.hilos.len()
    }
    pub fn completadas(&self) -> u64 {
        self.interior.completadas.load(Ordering::Relaxed)
    }
    pub fn en_cola(&self) -> usize {
        self.interior.cola.lock().unwrap().len()
    }

    /// Envío asíncrono: devuelve un [`Handle`] sin bloquear.
    pub fn enviar<R, F>(&self, f: F) -> Handle<R>
    where
        R: Send + 'static,
        F: FnOnce() -> R + Send + 'static,
    {
        let cancelada = Arc::new(AtomicBool::new(false));
        let estado: EstadoHandle<R> = Arc::new((Mutex::new(None), Condvar::new()));
        let (c, e) = (Arc::clone(&cancelada), Arc::clone(&estado));
        let interior = Arc::clone(&self.interior);
        let trabajo: Trabajo = Box::new(move || {
            let resultado = if c.load(Ordering::Acquire) {
                interior.canceladas.fetch_add(1, Ordering::Relaxed);
                Err(ErrorGrafo::Cancelada)
            } else {
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
                    Ok(v) => Ok(v),
                    Err(_) => Err(ErrorGrafo::PanicoEnTarea { tarea: usize::MAX }),
                }
            };
            // Contar antes de publicar: quien espera ve el contador al día.
            interior.completadas.fetch_add(1, Ordering::Relaxed);
            let (cerrojo, aviso) = &*e;
            *cerrojo.lock().unwrap() = Some(resultado);
            aviso.notify_all();
        });
        self.interior.cola.lock().unwrap().push_back(trabajo);
        self.interior.aviso.notify_one();
        Handle { estado, cancelada }
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.interior.cerrado.store(true, Ordering::Release);
        self.interior.aviso.notify_all();
        for h in self.hilos.drain(..) {
            let _ = h.join();
        }
    }
}

/// Resultado asíncrono de una tarea enviada al pool.
pub struct Handle<R> {
    estado: EstadoHandle<R>,
    cancelada: Arc<AtomicBool>,
}

impl<R> Handle<R> {
    /// `Some` si ya terminó; no bloquea.
    pub fn poll(&self) -> Option<Result<R, ErrorGrafo>>
    where
        R: Clone,
    {
        self.estado.0.lock().unwrap().clone()
    }
    pub fn terminada(&self) -> bool {
        self.estado.0.lock().unwrap().is_some()
    }
    /// Pide cancelación: solo surte efecto si aún no arrancó.
    pub fn cancelar(&self) {
        self.cancelada.store(true, Ordering::Release);
    }
    /// Bloquea hasta terminar y consume el resultado.
    pub fn esperar(self) -> Result<R, ErrorGrafo> {
        let (cerrojo, aviso) = &*self.estado;
        let mut g = cerrojo.lock().unwrap();
        loop {
            if let Some(r) = g.take() {
                return r;
            }
            g = aviso.wait(g).unwrap();
        }
    }
}

/// Ejecuta el grafo en el pool respetando dependencias. `calcular`
/// recibe el índice de tarea y los valores `Arc` de sus dependencias
/// en el orden declarado. Determinista en resultados (no en orden de
/// terminación). Un pánico se devuelve como [`ErrorGrafo::PanicoEnTarea`].
pub fn ejecutar_grafo<R, F>(
    pool: &Arc<Pool>,
    tareas: &[Tarea],
    calcular: F,
) -> Result<Vec<Arc<R>>, ErrorGrafo>
where
    R: Send + Sync + 'static,
    F: Fn(usize, &[Arc<R>]) -> R + Send + Sync + 'static,
{
    planificar(tareas, pool.hilos())?; // valida ciclos/dependencias
    let n = tareas.len();
    if n == 0 {
        return Ok(Vec::new());
    }
    struct Estado<R> {
        restantes: Vec<usize>,
        resultados: Vec<Option<Arc<R>>>,
        pendientes: usize,
        error: Option<ErrorGrafo>,
    }
    let estado = Arc::new((
        Mutex::new(Estado {
            restantes: tareas.iter().map(|t| t.dependencias.len()).collect(),
            resultados: (0..n).map(|_| None).collect(),
            pendientes: n,
            error: None,
        }),
        Condvar::new(),
    ));
    let suc = Arc::new(sucesores(tareas));
    let deps: Arc<Vec<Vec<usize>>> =
        Arc::new(tareas.iter().map(|t| t.dependencias.clone()).collect());
    let calcular = Arc::new(calcular);

    fn enviar<R, F>(
        pool: &Arc<Pool>,
        estado: &Arc<(Mutex<Estado<R>>, Condvar)>,
        suc: &Arc<Vec<Vec<usize>>>,
        deps: &Arc<Vec<Vec<usize>>>,
        calcular: &Arc<F>,
        tarea: usize,
    ) where
        R: Send + Sync + 'static,
        F: Fn(usize, &[Arc<R>]) -> R + Send + Sync + 'static,
    {
        let (pool2, estado2, suc2, deps2, calc2) = (
            Arc::clone(pool),
            Arc::clone(estado),
            Arc::clone(suc),
            Arc::clone(deps),
            Arc::clone(calcular),
        );
        // El Handle se descarta: el estado compartido es el canal.
        let _ = pool.enviar(move || {
            let valores: Vec<Arc<R>> = {
                let g = estado2.0.lock().unwrap();
                deps2[tarea]
                    .iter()
                    .map(|&d| Arc::clone(g.resultados[d].as_ref().expect("dependencia lista")))
                    .collect()
            };
            let resultado =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| calc2(tarea, &valores)));
            let mut listas = Vec::new();
            {
                let mut g = estado2.0.lock().unwrap();
                match resultado {
                    Ok(v) => {
                        g.resultados[tarea] = Some(Arc::new(v));
                        // Saturating: tras un pánico otra tarea en vuelo
                        // puede terminar después; nunca underflow.
                        g.pendientes = g.pendientes.saturating_sub(1);
                        for &s in &suc2[tarea] {
                            g.restantes[s] = g.restantes[s].saturating_sub(1);
                            if g.restantes[s] == 0 && g.error.is_none() {
                                listas.push(s);
                            }
                        }
                    }
                    Err(_) => {
                        if g.error.is_none() {
                            g.error = Some(ErrorGrafo::PanicoEnTarea { tarea });
                        }
                        g.pendientes = 0; // despertar al esperante con el error
                    }
                }
                estado2.1.notify_all();
            }
            for s in listas {
                enviar(&pool2, &estado2, &suc2, &deps2, &calc2, s);
            }
        });
    }

    for (i, tarea) in tareas.iter().enumerate() {
        if tarea.dependencias.is_empty() {
            enviar(pool, &estado, &suc, &deps, &calcular, i);
        }
    }
    let mut g = estado.0.lock().unwrap();
    while g.pendientes > 0 && g.error.is_none() {
        g = estado.1.wait(g).unwrap();
    }
    if let Some(e) = g.error.take() {
        return Err(e);
    }
    Ok(g.resultados
        .iter_mut()
        .map(|r| r.take().expect("toda tarea produjo resultado"))
        .collect())
}

// ---------------------------------------------------------------- búferes

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct EstadisticasBuferes {
    pub asignaciones: u64,
    pub reutilizaciones: u64,
    pub devueltos: u64,
    pub descartados: u64,
    pub retenidos: usize,
    pub bytes_retenidos: usize,
    pub pico_bytes_retenidos: usize,
}

struct InteriorBuferes {
    libres: Vec<Vec<f32>>,
    stats: EstadisticasBuferes,
}

/// Pool de búferes `f32` reutilizables (planos de fotograma). Best-fit
/// por capacidad; presupuesto duro de bytes retenidos para no crecer
/// sin límite entre fotogramas.
#[derive(Clone)]
pub struct PoolBuferes {
    interior: Arc<Mutex<InteriorBuferes>>,
    max_retenido_bytes: usize,
}

/// Búfer prestado: al caer vuelve al pool (si cabe en el presupuesto).
pub struct Bufer {
    datos: Vec<f32>,
    interior: Arc<Mutex<InteriorBuferes>>,
    max_retenido_bytes: usize,
}

impl PoolBuferes {
    pub fn nuevo(max_retenido_bytes: usize) -> Self {
        Self {
            interior: Arc::new(Mutex::new(InteriorBuferes {
                libres: Vec::new(),
                stats: EstadisticasBuferes::default(),
            })),
            max_retenido_bytes,
        }
    }

    /// Búfer de `n` elementos (contenido previo no garantizado salvo
    /// que sea asignación nueva, que nace a cero). Reutiliza el libre
    /// de menor capacidad suficiente: cero copias.
    pub fn obtener(&self, n: usize) -> Bufer {
        let mut g = self.interior.lock().unwrap();
        let pos = g
            .libres
            .iter()
            .enumerate()
            .filter(|(_, v)| v.capacity() >= n)
            .min_by_key(|(_, v)| v.capacity())
            .map(|(i, _)| i);
        let mut datos = match pos {
            Some(i) => {
                let v = g.libres.swap_remove(i);
                g.stats.reutilizaciones += 1;
                v
            }
            None => {
                g.stats.asignaciones += 1;
                Vec::with_capacity(n)
            }
        };
        datos.resize(n, 0.0);
        g.stats.retenidos = g.libres.len();
        Bufer {
            datos,
            interior: Arc::clone(&self.interior),
            max_retenido_bytes: self.max_retenido_bytes,
        }
    }

    /// Adopta un vector existente sin copiarlo (zero-copy): al caer
    /// el [`Bufer`] su capacidad queda en el pool.
    pub fn adoptar(&self, datos: Vec<f32>) -> Bufer {
        Bufer {
            datos,
            interior: Arc::clone(&self.interior),
            max_retenido_bytes: self.max_retenido_bytes,
        }
    }

    pub fn estadisticas(&self) -> EstadisticasBuferes {
        let g = self.interior.lock().unwrap();
        let mut s = g.stats;
        s.retenidos = g.libres.len();
        s.bytes_retenidos = g.libres.iter().map(|v| v.capacity() * 4).sum();
        s
    }
}

impl Bufer {
    /// Extrae el vector sin copiar y sin devolverlo al pool.
    pub fn en_vector(self) -> Vec<f32> {
        let mut this = std::mem::ManuallyDrop::new(self);
        std::mem::take(&mut this.datos)
    }
    pub fn capacidad(&self) -> usize {
        self.datos.capacity()
    }
}

impl std::ops::Deref for Bufer {
    type Target = [f32];
    fn deref(&self) -> &[f32] {
        &self.datos
    }
}
impl std::ops::DerefMut for Bufer {
    fn deref_mut(&mut self) -> &mut [f32] {
        &mut self.datos
    }
}
impl Drop for Bufer {
    fn drop(&mut self) {
        if self.datos.capacity() == 0 {
            return;
        }
        let mut g = self.interior.lock().unwrap_or_else(|e| e.into_inner());
        let bytes = self.datos.capacity() * 4;
        let retenido: usize = g.libres.iter().map(|v| v.capacity() * 4).sum();
        if retenido + bytes <= self.max_retenido_bytes {
            g.libres.push(std::mem::take(&mut self.datos));
            g.stats.devueltos += 1;
            let total = retenido + bytes;
            g.stats.pico_bytes_retenidos = g.stats.pico_bytes_retenidos.max(total);
        } else {
            g.stats.descartados += 1;
        }
        g.stats.retenidos = g.libres.len();
    }
}

// ---------------------------------------------------------------- banco

/// Plazo de fotograma 4K60 en milisegundos (1000/60).
pub const PLAZO_4K60_MS: f64 = 1000.0 / 60.0;

/// Resumen de un banco de latencias con percentiles nearest-rank.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct ResumenBanco {
    pub muestras: usize,
    pub media_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    pub plazo_ms: f64,
    /// p95 dentro del plazo (el criterio 4K60 declarado).
    pub cumple_p95: bool,
    pub cumple_p99: bool,
}

pub fn resumir_banco(muestras_ms: &[f64], plazo_ms: f64) -> Option<ResumenBanco> {
    if muestras_ms.is_empty() || muestras_ms.iter().any(|v| !v.is_finite() || *v < 0.0) {
        return None;
    }
    let mut ordenadas = muestras_ms.to_vec();
    ordenadas.sort_by(f64::total_cmp);
    let percentil = |q: f64| {
        let idx = ((q * ordenadas.len() as f64).ceil() as usize).clamp(1, ordenadas.len()) - 1;
        ordenadas[idx]
    };
    let (p95, p99) = (percentil(0.95), percentil(0.99));
    Some(ResumenBanco {
        muestras: ordenadas.len(),
        media_ms: ordenadas.iter().sum::<f64>() / ordenadas.len() as f64,
        p50_ms: percentil(0.50),
        p95_ms: p95,
        p99_ms: p99,
        max_ms: *ordenadas.last().unwrap(),
        plazo_ms,
        cumple_p95: p95 <= plazo_ms,
        cumple_p99: p99 <= plazo_ms,
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn grafo_diamante() -> Vec<Tarea> {
        // a(10) ─┬─> c(30) ─┐
        // b(20) ─┘          ├─> e(10)
        // d(5) ─────────────┘
        vec![
            Tarea::nueva("a", vec![], 10),
            Tarea::nueva("b", vec![], 20),
            Tarea::nueva("c", vec![0, 1], 30),
            Tarea::nueva("d", vec![], 5),
            Tarea::nueva("e", vec![2, 3], 10),
        ]
    }

    #[test]
    fn plan_respeta_dependencias_y_cota() {
        let plan = planificar(&grafo_diamante(), 2).unwrap();
        assert_eq!(plan.camino_critico_ns, 20 + 30 + 10);
        assert_eq!(plan.trabajo_total_ns, 75);
        assert_eq!(plan.cota_inferior_ns, 60);
        assert_eq!(plan.makespan_ns, 60, "óptimo: b,c,e en cadena");
        assert_eq!(plan.niveles.len(), 3);
        // Ninguna tarea arranca antes de que acaben sus dependencias.
        let fin: Vec<u64> = {
            let mut f = vec![0; 5];
            for a in &plan.asignaciones {
                f[a.tarea] = a.fin_ns;
            }
            f
        };
        for a in &plan.asignaciones {
            for &d in &grafo_diamante()[a.tarea].dependencias {
                assert!(a.inicio_ns >= fin[d]);
            }
        }
        // Un hilo: makespan = trabajo total.
        assert_eq!(planificar(&grafo_diamante(), 1).unwrap().makespan_ns, 75);
        assert!(plan.paralelismo_medio() > 1.2);
    }

    #[test]
    fn plan_rechaza_ciclos_y_referencias() {
        let ciclo = vec![Tarea::nueva("a", vec![1], 1), Tarea::nueva("b", vec![0], 1)];
        assert!(matches!(
            planificar(&ciclo, 2),
            Err(ErrorGrafo::Ciclo { .. })
        ));
        assert!(matches!(
            planificar(&[Tarea::nueva("a", vec![0], 1)], 1),
            Err(ErrorGrafo::Autodependencia { .. })
        ));
        assert!(matches!(
            planificar(&[Tarea::nueva("a", vec![9], 1)], 1),
            Err(ErrorGrafo::DependenciaInexistente { .. })
        ));
        assert!(matches!(planificar(&[], 0), Err(ErrorGrafo::SinHilos)));
        assert_eq!(planificar(&[], 2).unwrap().makespan_ns, 0);
    }

    #[test]
    fn pool_async_poll_cancelar_y_panico() {
        let pool = Pool::nuevo(1);
        let bloqueo = Arc::new((Mutex::new(false), Condvar::new()));
        let b = Arc::clone(&bloqueo);
        let primera = pool.enviar(move || {
            let mut g = b.0.lock().unwrap();
            while !*g {
                g = b.1.wait(g).unwrap();
            }
            1
        });
        let segunda = pool.enviar(|| 2);
        segunda.cancelar(); // aún en cola tras la primera
        assert!(!primera.terminada());
        {
            *bloqueo.0.lock().unwrap() = true;
            bloqueo.1.notify_all();
        }
        assert_eq!(primera.esperar().unwrap(), 1);
        assert!(matches!(segunda.esperar(), Err(ErrorGrafo::Cancelada)));
        // Pánico: error nombrado y el pool sigue vivo.
        let panico = pool.enviar(|| -> i32 { panic!("boom") });
        assert!(matches!(
            panico.esperar(),
            Err(ErrorGrafo::PanicoEnTarea { .. })
        ));
        assert_eq!(pool.enviar(|| 7).esperar().unwrap(), 7);
        assert!(pool.completadas() >= 4);
    }

    #[test]
    fn ejecutar_grafo_paralelo_y_determinista() {
        let pool = Arc::new(Pool::nuevo(4));
        let tareas: Vec<Tarea> = (0..64)
            .map(|i| {
                let deps = if i >= 2 { vec![i - 1, i - 2] } else { vec![] };
                Tarea::nueva(format!("t{i}"), deps, 1000)
            })
            .collect();
        let hilos_vistos = Arc::new(Mutex::new(std::collections::HashSet::new()));
        let hv = Arc::clone(&hilos_vistos);
        let resultados = ejecutar_grafo(&pool, &tareas, move |i, deps| {
            hv.lock().unwrap().insert(std::thread::current().id());
            i as i64 + deps.iter().map(|d| **d).sum::<i64>()
        })
        .unwrap();
        // Fibonacci desplazado: t0=0, t1=1, ti=i+t(i-1)+t(i-2).
        let mut esperado = vec![0i64, 1];
        for i in 2..64 {
            esperado.push(i as i64 + esperado[i - 1] + esperado[i - 2]);
        }
        for (r, e) in resultados.iter().zip(&esperado) {
            assert_eq!(**r, *e);
        }
        // Grafo ancho: 32 raíces independientes deben repartirse.
        let anchas: Vec<Tarea> = (0..32)
            .map(|i| Tarea::nueva(format!("a{i}"), vec![], 1))
            .collect();
        let contador = Arc::new(AtomicUsize::new(0));
        let c = Arc::clone(&contador);
        let hv2 = Arc::clone(&hilos_vistos);
        let r = ejecutar_grafo(&pool, &anchas, move |i, _| {
            c.fetch_add(1, Ordering::SeqCst);
            hv2.lock().unwrap().insert(std::thread::current().id());
            // Trabajo suficiente para que el reparto sea observable.
            let mut acc = 0u64;
            for k in 0..200_000u64 {
                acc = acc.wrapping_add(k).rotate_left(1);
            }
            std::hint::black_box(acc);
            i
        })
        .unwrap();
        assert_eq!(contador.load(Ordering::SeqCst), 32);
        assert!(r.iter().enumerate().all(|(i, v)| **v == i));
        assert!(
            hilos_vistos.lock().unwrap().len() >= 2,
            "más de un hilo del pool trabajó"
        );
        // Pánico en el grafo: error, no cuelgue.
        let err = ejecutar_grafo(&pool, &grafo_diamante(), |i, _| {
            if i == 2 {
                panic!("c explota");
            }
            i
        });
        assert!(matches!(err, Err(ErrorGrafo::PanicoEnTarea { tarea: 2 })));
    }

    #[test]
    fn pool_buferes_reutiliza_sin_copiar_y_acota() {
        let pool = PoolBuferes::nuevo(1024 * 4);
        let ptr;
        {
            let mut b = pool.obtener(1024);
            b[0] = 3.5;
            ptr = b.as_ptr();
        }
        {
            let b = pool.obtener(512);
            assert_eq!(b.as_ptr(), ptr, "mismo bloque reutilizado (zero-copy)");
            assert_eq!(b.len(), 512);
        }
        let s = pool.estadisticas();
        assert_eq!(s.asignaciones, 1);
        assert_eq!(s.reutilizaciones, 1);
        assert_eq!(s.bytes_retenidos, 4096);
        // Presupuesto duro: un búfer mayor que el presupuesto se descarta.
        {
            let _grande = pool.obtener(4096);
        }
        let s = pool.estadisticas();
        assert_eq!(s.descartados, 1);
        assert!(s.bytes_retenidos <= 4096);
        // Adopción zero-copy: mismo puntero al entrar y al salir.
        let v = vec![1.0f32; 16];
        let p = v.as_ptr();
        let b = pool.adoptar(v);
        assert_eq!(b.as_ptr(), p);
        let v2 = b.en_vector();
        assert_eq!(v2.as_ptr(), p);
    }

    #[test]
    fn banco_percentiles_y_veredicto_4k60() {
        let muestras: Vec<f64> = (1..=100).map(|i| i as f64 / 10.0).collect();
        let r = resumir_banco(&muestras, PLAZO_4K60_MS).unwrap();
        assert_eq!(r.muestras, 100);
        assert!((r.p50_ms - 5.0).abs() < 1e-9);
        assert!((r.p95_ms - 9.5).abs() < 1e-9);
        assert!((r.p99_ms - 9.9).abs() < 1e-9);
        assert!(r.cumple_p95 && r.cumple_p99);
        let lento = resumir_banco(&[20.0; 10], PLAZO_4K60_MS).unwrap();
        assert!(!lento.cumple_p95);
        assert!(resumir_banco(&[], PLAZO_4K60_MS).is_none());
        assert!(resumir_banco(&[f64::NAN], PLAZO_4K60_MS).is_none());
    }
}
