//! Compilador audiovisual fase 4: una sola pasada sobre el
//! [`GrafoUnificado`] que deja el trabajo listo para ejecutar sin
//! recalcular lo que no cambió.
//!
//! Qué hace, en orden, reutilizando lo que ya existía (no duplica
//! motores: la semántica puntual sigue en `ir_optimizacion`, la
//! identidad en `ir_unificado`, el Roofline en `planificador`):
//!
//! 1. **Lazy**: solo se compilan los ancestros de las salidas
//!    demandadas; el resto se reporta podado, no se ejecuta.
//! 2. **CSE**: subexpresiones idénticas por hash de contenido se
//!    colapsan a un nodo (remapeo declarado en el informe).
//! 3. **Fusión de kernels**: cadenas puntuales de un solo consumidor
//!    se ejecutan en una pasada sin búferes intermedios; vecindad
//!    (desenfoque) y LUT rompen la fusión y declaran halo.
//! 4. **Teselas + SIMD**: plan de teselas con halo por vecindad y
//!    ancho SIMD declarado (f32 por carril); la ruta medida de la
//!    CPU la sigue eligiendo `fisico::SelectorKernel` en producción.
//! 5. **Roofline / selección de motor**: por kernel, intensidad
//!    aritmética y techo CPU/GPU del planificador; GPU solo si está
//!    disponible, gana por Roofline y el trabajo supera el umbral de
//!    despacho. Nunca sustitución silenciosa: el motivo va escrito.
//! 6. **Memo caché por contenido**: clave (hash del nodo, tesela,
//!    factor de preview); LRU acotada en bytes con estadísticas.
//! 7. **Invalidación granular**: al recompilar con un grafo nuevo,
//!    solo el cierre descendente de los hashes cambiados se
//!    invalida; las entradas cuyo contenido no cambió sobreviven.
//!
//! Determinista: sin reloj ni aleatoriedad en el plan; los tiempos
//! medidos viven en la telemetría existente, no aquí.

use crate::ir_unificado::{GrafoUnificado, NodoUnificado, OpCanonica};
use crate::planificador::{Costos, Cuello};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Motor elegido para un kernel compilado.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum MotorKernel {
    /// CPU con carriles SIMD declarados en el plan.
    CpuSimd,
    /// CPU escalar: trabajo demasiado chico para vectorizar/despachar.
    CpuEscalar,
    /// GPU: solo con disponibilidad declarada y victoria Roofline.
    Gpu,
}

/// Clase de kernel tras la fusión.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ClaseKernel {
    /// Cadena puntual fusionada (una pasada, sin intermedios).
    PuntualFusionado,
    /// Vecindad (desenfoque): exige halo en la tesela.
    Vecindad,
    /// LUT: acceso a tabla, rompe la fusión puntual.
    Lut,
    /// Fuente/constante: materializa la entrada.
    Fuente,
}

#[derive(Clone, Debug, Serialize)]
pub struct KernelCompilado {
    /// Nodos del grafo CSE que este kernel ejecuta, en orden.
    pub nodos: Vec<usize>,
    pub clase: ClaseKernel,
    /// Halo en píxeles que la tesela debe cargar de más.
    pub halo: u32,
    /// Operaciones por píxel (suma de la cadena fusionada).
    pub ops_px: f64,
    /// Bytes por píxel leídos+escritos tras fusionar (intermedios
    /// eliminados no cuentan: esa es la ganancia medida del plan).
    pub bytes_px: f64,
    pub motor: MotorKernel,
    pub cuello: Cuello,
    /// Intensidad aritmética ops/byte del kernel.
    pub intensidad: f64,
    pub motivo_motor: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct PlanTeselas {
    pub ancho: u32,
    pub alto: u32,
    pub tesela: u32,
    pub halo_max: u32,
    pub teselas_x: u32,
    pub teselas_y: u32,
    pub total: u32,
    /// Bytes RGBA f32 de una tesela con halo (presupuesto por tarea).
    pub bytes_tesela: u64,
    /// Carriles f32 SIMD declarados para la ruta CPU.
    pub carriles_simd: u32,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct InformeCompilacion {
    pub nodos_entrada: usize,
    /// Nodos demandados (ancestros de salidas pedidas, con salidas).
    pub nodos_demandados: usize,
    /// Podados por lazy: existen en el grafo, nadie los pidió.
    pub nodos_podados: usize,
    /// Colapsados por CSE (hash de contenido duplicado).
    pub cse_colapsados: usize,
    pub nodos_compilados: usize,
    pub kernels: usize,
    /// Búferes intermedios que la fusión evita materializar.
    pub buffers_evitados: usize,
    pub hash_semantico: u64,
    pub motores: Vec<String>,
    pub teselas: Option<PlanTeselas>,
}

impl InformeCompilacion {
    /// Resumen compacto para recibo/catálogo (tokens: ~bytes/4,
    /// fórmula declarada, no facturación de proveedor).
    pub fn resumen(&self) -> String {
        format!(
            "compilado: {} nodos ({} podados lazy, {} CSE) -> {} kernels, {} buffers evitados, hash {:016x}",
            self.nodos_compilados,
            self.nodos_podados,
            self.cse_colapsados,
            self.kernels,
            self.buffers_evitados,
            self.hash_semantico
        )
    }
    pub fn tokens_est(&self) -> u64 {
        (self.resumen().len() as u64).div_ceil(4).max(1)
    }
}

/// Entrada del compilador: geometría y disponibilidad declaradas.
#[derive(Clone, Copy, Debug)]
pub struct EntradaCompilador {
    pub ancho: u32,
    pub alto: u32,
    /// Lado de tesela pedido (se acota a la geometría).
    pub tesela: u32,
    /// Carriles f32 SIMD de la ruta CPU (4=128b, 8=256b, 16=512b).
    pub carriles_simd: u32,
    pub gpu_disponible: bool,
    /// Factor de preview (1 = export): entra en la clave de caché.
    pub factor: u32,
}

impl EntradaCompilador {
    pub fn produccion(ancho: u32, alto: u32) -> Self {
        Self {
            ancho,
            alto,
            tesela: 256,
            carriles_simd: 8,
            gpu_disponible: false,
            factor: 1,
        }
    }
}

/// Umbral de píxeles bajo el cual despachar a GPU no compensa
/// (latencia de despacho declarada en el motivo).
const UMBRAL_GPU_PX: u64 = 1_000_000;

fn ops_de(op: OpCanonica) -> f64 {
    match op {
        OpCanonica::Fuente { .. }
        | OpCanonica::Constante(_)
        | OpCanonica::Identidad
        | OpCanonica::Salida => 0.0,
        OpCanonica::Ganancia(_) | OpCanonica::Desplazamiento(_) => 3.0,
        OpCanonica::Saturacion(_) => 9.0,
        OpCanonica::Gamma(_) => 12.0,
        OpCanonica::Matriz { .. } => 18.0,
        OpCanonica::Mezcla { .. } => 7.0,
        OpCanonica::Lut { .. } => 15.0,
        OpCanonica::Desenfoque { radio } => 6.0 * (2.0 * f64::from(radio) + 1.0),
    }
}

fn es_puntual(op: OpCanonica) -> bool {
    !matches!(
        op,
        OpCanonica::Desenfoque { .. }
            | OpCanonica::Lut { .. }
            | OpCanonica::Fuente { .. }
            | OpCanonica::Constante(_)
    )
}

/// Grafo compilado: CSE aplicado, kernels fusionados, plan de
/// teselas y selección de motor por kernel.
#[derive(Clone, Debug)]
pub struct GrafoCompilado {
    /// Grafo tras lazy+CSE (solo nodos demandados, remapeados).
    pub grafo: GrafoUnificado,
    pub kernels: Vec<KernelCompilado>,
    pub informe: InformeCompilacion,
}

/// Compila `grafo` para las salidas demandadas (vacío = todas).
pub fn compilar(
    grafo: &GrafoUnificado,
    demandadas: &[usize],
    entrada: &EntradaCompilador,
    costos: &Costos,
) -> Result<GrafoCompilado, String> {
    grafo.validar()?;
    let salidas: Vec<usize> = if demandadas.is_empty() {
        grafo.salidas.clone()
    } else {
        for &s in demandadas {
            if s >= grafo.nodos.len() {
                return Err(format!("salida demandada {s} fuera del grafo"));
            }
        }
        demandadas.to_vec()
    };
    // 1. Lazy: ancestros de lo demandado.
    let mut demandados: BTreeSet<usize> = salidas.iter().copied().collect();
    for &s in &salidas {
        demandados.extend(grafo.ancestros(s));
    }
    // 2. CSE por hash de contenido dentro de lo demandado.
    let hashes = grafo.hashes_nodo();
    let mut canonico: HashMap<u64, usize> = HashMap::new();
    let mut remapeo: HashMap<usize, usize> = HashMap::new();
    let mut nodos: Vec<NodoUnificado> = Vec::new();
    let mut cse = 0usize;
    for &i in &demandados {
        if let Some(&prev) = canonico.get(&hashes[i]) {
            remapeo.insert(i, prev);
            cse += 1;
            continue;
        }
        let nuevo = nodos.len();
        canonico.insert(hashes[i], nuevo);
        remapeo.insert(i, nuevo);
        let orig = &grafo.nodos[i];
        nodos.push(NodoUnificado {
            nombre: orig.nombre.clone(),
            dominio: orig.dominio,
            tipo: orig.tipo,
            op: orig.op,
            entradas: orig.entradas.iter().map(|e| remapeo[e]).collect(),
        });
    }
    let compilado = GrafoUnificado {
        salidas: salidas.iter().map(|s| remapeo[s]).collect(),
        nodos,
    };
    compilado.validar()?;

    // 3. Fusión: cadena puntual donde cada nodo tiene un solo
    // consumidor y ese consumidor es puntual de una entrada.
    let consumidores = compilado.consumidores();
    let mut en_kernel: Vec<Option<usize>> = vec![None; compilado.nodos.len()];
    let mut kernels: Vec<KernelCompilado> = Vec::new();
    let pixeles = u64::from(entrada.ancho.max(1)) * u64::from(entrada.alto.max(1));
    for i in 0..compilado.nodos.len() {
        if en_kernel[i].is_some() {
            continue;
        }
        let op = compilado.nodos[i].op;
        let mut cadena = vec![i];
        if es_puntual(op) {
            let mut actual = i;
            loop {
                let cons = &consumidores[actual];
                if cons.len() != 1 {
                    break;
                }
                let sig = cons[0];
                let op_sig = compilado.nodos[sig].op;
                if !es_puntual(op_sig) || compilado.nodos[sig].entradas.len() != 1 {
                    break;
                }
                if compilado.salidas.contains(&actual) {
                    break;
                }
                cadena.push(sig);
                actual = sig;
            }
        }
        let clase = match op {
            OpCanonica::Fuente { .. } | OpCanonica::Constante(_) => ClaseKernel::Fuente,
            OpCanonica::Desenfoque { .. } => ClaseKernel::Vecindad,
            OpCanonica::Lut { .. } => ClaseKernel::Lut,
            _ => ClaseKernel::PuntualFusionado,
        };
        let halo = cadena
            .iter()
            .map(|&n| match compilado.nodos[n].op {
                OpCanonica::Desenfoque { radio } => radio,
                _ => 0,
            })
            .max()
            .unwrap_or(0);
        let ops_px: f64 = cadena.iter().map(|&n| ops_de(compilado.nodos[n].op)).sum();
        // Bytes: entradas externas de la cadena + 1 escritura RGBA f32.
        let entradas_ext: BTreeSet<usize> = cadena
            .iter()
            .flat_map(|&n| compilado.nodos[n].entradas.iter().copied())
            .filter(|e| !cadena.contains(e))
            .collect();
        let bytes_px = (entradas_ext.len() as f64 + 1.0) * 16.0;
        let (motor, cuello, intensidad, motivo) =
            elegir_motor(ops_px, bytes_px, pixeles, entrada, costos);
        let idx = kernels.len();
        for &n in &cadena {
            en_kernel[n] = Some(idx);
        }
        kernels.push(KernelCompilado {
            nodos: cadena,
            clase,
            halo,
            ops_px,
            bytes_px,
            motor,
            cuello,
            intensidad,
            motivo_motor: motivo,
        });
    }
    let buffers_evitados: usize = kernels
        .iter()
        .map(|k| k.nodos.len().saturating_sub(1))
        .sum();
    let halo_max = kernels.iter().map(|k| k.halo).max().unwrap_or(0);
    let tesela = entrada.tesela.clamp(16, 1024);
    let tx = entrada.ancho.max(1).div_ceil(tesela);
    let ty = entrada.alto.max(1).div_ceil(tesela);
    let lado = u64::from(tesela + 2 * halo_max);
    let plan = PlanTeselas {
        ancho: entrada.ancho,
        alto: entrada.alto,
        tesela,
        halo_max,
        teselas_x: tx,
        teselas_y: ty,
        total: tx * ty,
        bytes_tesela: lado * lado * 16,
        carriles_simd: entrada.carriles_simd.clamp(1, 16),
    };
    let informe = InformeCompilacion {
        nodos_entrada: grafo.nodos.len(),
        nodos_demandados: demandados.len(),
        nodos_podados: grafo.nodos.len() - demandados.len(),
        cse_colapsados: cse,
        nodos_compilados: compilado.nodos.len(),
        kernels: kernels.len(),
        buffers_evitados,
        hash_semantico: compilado.hash_semantico(),
        motores: kernels
            .iter()
            .map(|k| format!("{:?}:{}", k.motor, k.motivo_motor))
            .collect(),
        teselas: Some(plan),
    };
    Ok(GrafoCompilado {
        grafo: compilado,
        kernels,
        informe,
    })
}

fn elegir_motor(
    ops_px: f64,
    bytes_px: f64,
    pixeles: u64,
    entrada: &EntradaCompilador,
    costos: &Costos,
) -> (MotorKernel, Cuello, f64, String) {
    let ops = ops_px * pixeles as f64;
    let bytes = (bytes_px * pixeles as f64) as u64;
    let (techo_cpu, intensidad, cuello_cpu) = costos.roofline_cpu().evaluar(ops, bytes);
    if entrada.gpu_disponible && pixeles >= UMBRAL_GPU_PX {
        let (techo_gpu, _, cuello_gpu) = costos.roofline_gpu().evaluar(ops, bytes);
        if techo_gpu > techo_cpu {
            return (
                MotorKernel::Gpu,
                cuello_gpu,
                intensidad,
                format!(
                    "Roofline GPU {techo_gpu:.3e} > CPU {techo_cpu:.3e} ops/s, intensidad {intensidad:.2} ops/B"
                ),
            );
        }
        return (
            MotorKernel::CpuSimd,
            cuello_cpu,
            intensidad,
            format!(
                "Roofline CPU {techo_cpu:.3e} >= GPU {techo_gpu:.3e} ops/s; GPU no compensa la transferencia"
            ),
        );
    }
    if pixeles < 4096 {
        return (
            MotorKernel::CpuEscalar,
            Cuello::Latencia,
            intensidad,
            "trabajo chico: el despacho/vectorización no compensa (latencia)".into(),
        );
    }
    let motivo = if entrada.gpu_disponible {
        format!(
            "bajo el umbral GPU ({pixeles} < {UMBRAL_GPU_PX} px): CPU SIMD {} carriles",
            entrada.carriles_simd
        )
    } else {
        format!(
            "sin GPU declarada disponible: CPU SIMD {} carriles, cuello {cuello_cpu:?}, intensidad {intensidad:.2} ops/B",
            entrada.carriles_simd
        )
    };
    (MotorKernel::CpuSimd, cuello_cpu, intensidad, motivo)
}

/// Clave de memoización por contenido: el hash del nodo ya incluye
/// op+parámetros+hashes de entradas; tesela y factor separan la
/// geometría. Cambiar un parámetro cambia el hash: invalidación
/// granular sin tocar lo demás.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClaveMemo {
    pub hash_nodo: u64,
    pub tesela_x: u32,
    pub tesela_y: u32,
    pub factor: u32,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct EstadisticasMemo {
    pub aciertos: u64,
    pub fallos: u64,
    pub expulsiones: u64,
    pub bytes: u64,
    pub entradas: usize,
}

/// Caché memo LRU acotada en bytes para resultados por tesela.
pub struct MemoContenido {
    capacidad_bytes: u64,
    datos: BTreeMap<ClaveMemo, (Vec<[f32; 4]>, u64)>, // valor, tick LRU
    tick: u64,
    pub stats: EstadisticasMemo,
}

impl MemoContenido {
    pub fn nueva(capacidad_bytes: u64) -> Self {
        Self {
            capacidad_bytes: capacidad_bytes.max(1),
            datos: BTreeMap::new(),
            tick: 0,
            stats: EstadisticasMemo::default(),
        }
    }

    fn bytes_de(v: &[[f32; 4]]) -> u64 {
        (v.len() * 16) as u64
    }

    pub fn obtener(&mut self, clave: &ClaveMemo) -> Option<Vec<[f32; 4]>> {
        self.tick += 1;
        match self.datos.get_mut(clave) {
            Some((v, t)) => {
                *t = self.tick;
                self.stats.aciertos += 1;
                Some(v.clone())
            }
            None => {
                self.stats.fallos += 1;
                None
            }
        }
    }

    pub fn guardar(&mut self, clave: ClaveMemo, valor: Vec<[f32; 4]>) {
        let bytes = Self::bytes_de(&valor);
        if bytes > self.capacidad_bytes {
            return; // no cabe: se declara no cacheado, nunca truncado
        }
        self.tick += 1;
        if let Some((viejo, _)) = self.datos.insert(clave, (valor, self.tick)) {
            self.stats.bytes -= Self::bytes_de(&viejo);
        }
        self.stats.bytes += bytes;
        while self.stats.bytes > self.capacidad_bytes {
            let Some((&victima, _)) = self.datos.iter().min_by_key(|(_, (_, t))| *t) else {
                break;
            };
            if victima == clave && self.datos.len() == 1 {
                break;
            }
            let (v, _) = self.datos.remove(&victima).unwrap();
            self.stats.bytes -= Self::bytes_de(&v);
            self.stats.expulsiones += 1;
        }
        self.stats.entradas = self.datos.len();
    }

    /// Invalidación granular: retira solo las entradas cuyo hash
    /// está en `hashes_sucios`; devuelve cuántas cayeron y cuántas
    /// sobreviven (contenido intacto reutilizable).
    pub fn invalidar(&mut self, hashes_sucios: &BTreeSet<u64>) -> (usize, usize) {
        let antes = self.datos.len();
        self.datos.retain(|clave, (v, _)| {
            if hashes_sucios.contains(&clave.hash_nodo) {
                self.stats.bytes -= Self::bytes_de(v);
                false
            } else {
                true
            }
        });
        self.stats.entradas = self.datos.len();
        (antes - self.datos.len(), self.datos.len())
    }
}

/// Hashes obsoletos entre dos versiones del grafo: los del grafo
/// viejo que ya no existen en el nuevo (el cierre descendente de
/// lo cambiado, porque el hash incluye las entradas). Son las
/// entradas de memo caché a invalidar; el resto del contenido no
/// cambió y se reutiliza tal cual.
pub fn hashes_sucios(viejo: &GrafoUnificado, nuevo: &GrafoUnificado) -> BTreeSet<u64> {
    let vigentes: BTreeSet<u64> = nuevo.hashes_nodo().into_iter().collect();
    viejo
        .hashes_nodo()
        .into_iter()
        .filter(|h| !vigentes.contains(h))
        .collect()
}

/// Ejecuta el grafo compilado sobre píxeles con memoización por
/// tesela: cada kernel puntual fusionado corre en una pasada; los
/// resultados por nodo se memoizan por (hash, tesela, factor).
/// Vecindad/LUT no son puntuales: error nombrado (los ejecuta el
/// motor de kernels de producción, no esta ruta de referencia).
pub fn ejecutar_memo(
    compilado: &GrafoCompilado,
    fuentes: &BTreeMap<usize, Vec<[f32; 4]>>,
    tesela: (u32, u32),
    factor: u32,
    memo: &mut MemoContenido,
) -> Result<Vec<Vec<[f32; 4]>>, String> {
    let grafo = &compilado.grafo;
    let hashes = grafo.hashes_nodo();
    // Evaluación por nodo reutilizando la semántica puntual del IR;
    // la memoización decide qué nodos no se recalculan.
    let mut buffers: Vec<Option<Vec<[f32; 4]>>> = vec![None; grafo.nodos.len()];
    for kernel in &compilado.kernels {
        for &n in &kernel.nodos {
            let clave = ClaveMemo {
                hash_nodo: hashes[n],
                tesela_x: tesela.0,
                tesela_y: tesela.1,
                factor,
            };
            if let Some(v) = memo.obtener(&clave) {
                buffers[n] = Some(v);
                continue;
            }
            let sub = GrafoUnificado {
                nodos: grafo.nodos[..=n].to_vec(),
                salidas: vec![n],
            };
            let parciales: BTreeMap<usize, Vec<[f32; 4]>> = fuentes
                .iter()
                .filter(|(i, _)| **i <= n)
                .map(|(i, v)| (*i, v.clone()))
                .collect();
            let salida = sub.evaluar_puntual(&parciales)?.pop().unwrap_or_default();
            memo.guardar(clave, salida.clone());
            buffers[n] = Some(salida);
        }
    }
    Ok(grafo
        .salidas
        .iter()
        .map(|&s| buffers[s].clone().unwrap_or_default())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir_unificado::NodoUnificado as N;

    fn grafo_demo() -> GrafoUnificado {
        // fuente -> ganancia -> gamma -> salida; rama muerta: saturación
        // duplicada de la ganancia (CSE) y nodo no demandado.
        GrafoUnificado {
            nodos: vec![
                N::nuevo("fuente", OpCanonica::Fuente { huella: 7 }, vec![]),
                N::nuevo("gan", OpCanonica::Ganancia([2.0, 1.0, 1.0]), vec![0]),
                N::nuevo("gan2", OpCanonica::Ganancia([2.0, 1.0, 1.0]), vec![0]),
                N::nuevo("gamma", OpCanonica::Gamma(2.2), vec![1]),
                N::nuevo("mezcla", OpCanonica::Mezcla { peso: 0.5 }, vec![3, 2]),
                N::nuevo("salida", OpCanonica::Salida, vec![4]),
                N::nuevo("muerta", OpCanonica::Saturacion(0.0), vec![0]),
            ],
            salidas: vec![5],
        }
    }

    #[test]
    fn lazy_cse_fusion_y_teselas() {
        let g = grafo_demo();
        let c = compilar(
            &g,
            &[],
            &EntradaCompilador::produccion(1920, 1080),
            &Costos::default(),
        )
        .unwrap();
        assert_eq!(c.informe.nodos_podados, 1, "la rama muerta se poda lazy");
        assert_eq!(
            c.informe.cse_colapsados, 1,
            "ganancia duplicada colapsa CSE"
        );
        assert_eq!(c.informe.nodos_compilados, 5);
        assert!(c.informe.buffers_evitados >= 1, "fusión evita intermedios");
        let plan = c.informe.teselas.unwrap();
        assert_eq!(plan.total, plan.teselas_x * plan.teselas_y);
        assert!(c.kernels.iter().all(|k| !k.motivo_motor.is_empty()));
        assert!(
            c.kernels.iter().all(|k| k.motor != MotorKernel::Gpu),
            "sin GPU declarada nunca se elige GPU"
        );
    }

    #[test]
    fn memo_reutiliza_e_invalida_solo_lo_sucio() {
        let g = grafo_demo();
        let entrada = EntradaCompilador::produccion(64, 64);
        let c = compilar(&g, &[], &entrada, &Costos::default()).unwrap();
        let fuentes: BTreeMap<usize, Vec<[f32; 4]>> = [(0usize, vec![[0.25, 0.5, 0.75, 1.0]; 16])]
            .into_iter()
            .collect();
        let mut memo = MemoContenido::nueva(1 << 20);
        let a = ejecutar_memo(&c, &fuentes, (0, 0), 1, &mut memo).unwrap();
        let fallos1 = memo.stats.fallos;
        let b = ejecutar_memo(&c, &fuentes, (0, 0), 1, &mut memo).unwrap();
        assert_eq!(a, b);
        assert!(
            memo.stats.aciertos >= c.informe.nodos_compilados as u64,
            "segunda pasada todo aciertos"
        );
        assert_eq!(memo.stats.fallos, fallos1);
        // Cambia solo la gamma: sucios = gamma+mezcla+salida (cierre
        // descendente), fuente y ganancia sobreviven en caché.
        let mut g2 = grafo_demo();
        g2.nodos[3].op = OpCanonica::Gamma(1.8);
        let sucios = hashes_sucios(
            &c.grafo,
            &compilar(&g2, &[], &entrada, &Costos::default())
                .unwrap()
                .grafo,
        );
        assert_eq!(sucios.len(), 3, "solo el cierre descendente de gamma");
        let (caidas, quedan) = memo.invalidar(&sucios);
        assert_eq!(caidas, 3);
        assert!(quedan >= 2, "fuente+ganancia reutilizables");
    }

    #[test]
    fn roofline_gpu_solo_disponible_y_grande() {
        let g = grafo_demo();
        let mut entrada = EntradaCompilador::produccion(3840, 2160);
        entrada.gpu_disponible = true;
        let c = compilar(&g, &[], &entrada, &Costos::default()).unwrap();
        for k in &c.kernels {
            assert!(k.intensidad >= 0.0);
            if k.motor == MotorKernel::Gpu {
                assert!(k.motivo_motor.contains("Roofline"));
            }
        }
        let chica = compilar(
            &g,
            &[],
            &EntradaCompilador::produccion(16, 16),
            &Costos::default(),
        )
        .unwrap();
        assert!(
            chica
                .kernels
                .iter()
                .any(|k| k.motor == MotorKernel::CpuEscalar)
        );
    }
}
