//! IR del proyecto y su optimización (ampliación 2026-12-30).
//!
//! El grafo de edición se baja a una IR explícita de operaciones con
//! entradas por índice (orden topológico por construcción) y se
//! optimiza antes de planificar/ejecutar:
//! - **Redundantes fuera**: ganancia 1, desplazamiento 0, matriz
//!   identidad y gamma 1 se puentean; ganancia/desplazamiento se
//!   normalizan a matriz afín y matrices consecutivas de un solo
//!   consumidor se componen en una (álgebra lineal, una pasada).
//! - **CSE**: subexpresiones idénticas (misma op, mismos parámetros
//!   bit a bit, mismas entradas) se calculan una vez.
//! - **Muertos fuera**: nodos que no alimentan la salida.
//! - **Fusión de kernels**: cadenas puntuales de un solo consumidor
//!   se agrupan en un kernel (una pasada sobre el fotograma); la
//!   vecindad y las mezclas son frontera de kernel.
//! - **Shaders especializados**: cada kernel puntual genera WGSL con
//!   constantes horneadas y operaciones desenrolladas; la clave de
//!   especialización distingue estructura+constantes. Sin GPU física
//!   el shader se genera y se mide su tamaño, no se ejecuta:
//!   `NOT_MEASURED` en hardware.
//! - **Planificación predictiva**: costo EWMA por clase de op
//!   aprendido de mediciones reales alimenta [`crate::ejecutor::planificar`]
//!   y el veredicto contra el plazo se da antes de ejecutar.
//! - **Precarga especulativa**: predice fotogramas según dirección
//!   de reproducción, los carga en el pool hacia la caché multinivel
//!   y cancela lo que la nueva predicción deja obsoleto.

use crate::ejecutor::{ErrorGrafo, Handle, Plan, Pool, Tarea, planificar};
use crate::memoria::CacheMultinivel;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum OpIr {
    Fuente,
    /// Afín completa: `matriz·rgb + desplazamiento`.
    Matriz {
        matriz: [[f32; 3]; 3],
        desplazamiento: [f32; 3],
    },
    Ganancia([f32; 3]),
    Desplazamiento([f32; 3]),
    Gamma(f32),
    /// LUT 3D por huella de contenido (el dato vive en la caché).
    Lut {
        tamano: u32,
        huella: u64,
    },
    /// Mezcla de dos entradas puntuales.
    Mezcla {
        peso: f32,
    },
    /// Vecindad: frontera de fusión (halo + ping-pong).
    Desenfoque {
        radio: u32,
    },
    Salida,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum ClaseIr {
    Fuente,
    Puntual,
    Vecindad,
    Salida,
}

impl OpIr {
    pub fn clase(&self) -> ClaseIr {
        match self {
            OpIr::Fuente => ClaseIr::Fuente,
            OpIr::Desenfoque { .. } => ClaseIr::Vecindad,
            OpIr::Salida => ClaseIr::Salida,
            _ => ClaseIr::Puntual,
        }
    }
    fn es_identidad(&self) -> bool {
        match self {
            OpIr::Ganancia(g) => *g == [1.0; 3],
            OpIr::Desplazamiento(d) => *d == [0.0; 3],
            OpIr::Gamma(g) => *g == 1.0,
            OpIr::Matriz {
                matriz,
                desplazamiento,
            } => {
                *matriz == [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
                    && *desplazamiento == [0.0; 3]
            }
            _ => false,
        }
    }
    /// Forma afín normalizada si la op es afín puntual.
    fn como_afin(&self) -> Option<([[f32; 3]; 3], [f32; 3])> {
        match self {
            OpIr::Matriz {
                matriz,
                desplazamiento,
            } => Some((*matriz, *desplazamiento)),
            OpIr::Ganancia(g) => Some((
                [[g[0], 0.0, 0.0], [0.0, g[1], 0.0], [0.0, 0.0, g[2]]],
                [0.0; 3],
            )),
            OpIr::Desplazamiento(d) => {
                Some(([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], *d))
            }
            _ => None,
        }
    }
    fn clave_estructural(&self, entradas: &[usize]) -> String {
        // Bits exactos vía Debug: 0.0 y -0.0 no se fusionan.
        format!("{self:?}|{entradas:?}")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NodoIr {
    pub nombre: String,
    pub op: OpIr,
    pub entradas: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GrafoIr {
    pub nodos: Vec<NodoIr>,
    pub salida: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct InformeOptimizacion {
    pub nodos_antes: usize,
    pub nodos_despues: usize,
    pub identidades_eliminadas: usize,
    pub matrices_compuestas: usize,
    pub cse_fusionados: usize,
    pub muertos_eliminados: usize,
    pub kernels: usize,
    /// Pasadas sobre el fotograma ahorradas por la fusión.
    pub pasadas_ahorradas: usize,
}

/// Kernel tras la fusión: cadena puntual ejecutable en una pasada.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Kernel {
    pub nodos: Vec<usize>,
    pub clase: ClaseIr,
}

impl GrafoIr {
    pub fn validar(&self) -> Result<(), ErrorGrafo> {
        if self.salida >= self.nodos.len() {
            return Err(ErrorGrafo::DependenciaInexistente {
                tarea: self.salida,
                dependencia: self.salida,
            });
        }
        for (i, nodo) in self.nodos.iter().enumerate() {
            for &e in &nodo.entradas {
                if e >= i {
                    return Err(ErrorGrafo::DependenciaInexistente {
                        tarea: i,
                        dependencia: e,
                    });
                }
            }
        }
        Ok(())
    }

    fn consumidores(&self) -> Vec<usize> {
        let mut cuenta = vec![0usize; self.nodos.len()];
        for nodo in &self.nodos {
            for &e in &nodo.entradas {
                cuenta[e] += 1;
            }
        }
        cuenta
    }

    /// Optimiza redundantes (identidades, composición afín, CSE,
    /// muertos) y devuelve el grafo nuevo con su informe exacto.
    pub fn optimizar(&self) -> Result<(GrafoIr, InformeOptimizacion), ErrorGrafo> {
        self.validar()?;
        let mut informe = InformeOptimizacion {
            nodos_antes: self.nodos.len(),
            ..Default::default()
        };
        // 1) Puenteo de identidades + normalización afín, con remapeo.
        let mut remapeo: Vec<Option<usize>> = vec![None; self.nodos.len()];
        let mut nodos: Vec<NodoIr> = Vec::new();
        for (i, nodo) in self.nodos.iter().enumerate() {
            let entradas: Vec<usize> = nodo
                .entradas
                .iter()
                .map(|&e| remapeo[e].expect("entrada ya procesada"))
                .collect();
            if nodo.op.es_identidad() && entradas.len() == 1 && i != self.salida {
                remapeo[i] = Some(entradas[0]);
                informe.identidades_eliminadas += 1;
                continue;
            }
            let op = match nodo.op.como_afin() {
                Some((matriz, desplazamiento)) => OpIr::Matriz {
                    matriz,
                    desplazamiento,
                },
                None => nodo.op.clone(),
            };
            remapeo[i] = Some(nodos.len());
            nodos.push(NodoIr {
                nombre: nodo.nombre.clone(),
                op,
                entradas,
            });
        }
        let mut grafo = GrafoIr {
            salida: remapeo[self.salida].unwrap(),
            nodos,
        };
        // 2) Composición de matrices consecutivas de un solo consumidor.
        loop {
            let consumidores = grafo.consumidores();
            let mut compuesto = false;
            for i in 0..grafo.nodos.len() {
                let (Some((m2, d2)), [entrada]) = (
                    grafo.nodos[i].op.como_afin(),
                    grafo.nodos[i].entradas.as_slice(),
                ) else {
                    continue;
                };
                let entrada = *entrada;
                if consumidores[entrada] != 1 || entrada == grafo.salida {
                    continue;
                }
                let Some((m1, d1)) = grafo.nodos[entrada].op.como_afin() else {
                    continue;
                };
                // (m2,d2) ∘ (m1,d1): m = m2·m1, d = m2·d1 + d2.
                let matriz: [[f32; 3]; 3] = std::array::from_fn(|f| {
                    std::array::from_fn(|c| {
                        m2[f][0] * m1[0][c] + m2[f][1] * m1[1][c] + m2[f][2] * m1[2][c]
                    })
                });
                let desplazamiento: [f32; 3] = std::array::from_fn(|f| {
                    m2[f][0] * d1[0] + m2[f][1] * d1[1] + m2[f][2] * d1[2] + d2[f]
                });
                let entradas_abuelo = grafo.nodos[entrada].entradas.clone();
                grafo.nodos[i].op = OpIr::Matriz {
                    matriz,
                    desplazamiento,
                };
                grafo.nodos[i].entradas = entradas_abuelo;
                informe.matrices_compuestas += 1;
                compuesto = true;
                break;
            }
            if !compuesto {
                break;
            }
        }
        // 3) CSE estructural en orden topológico.
        {
            let mut vistos: HashMap<String, usize> = HashMap::new();
            let mut remapeo: Vec<usize> = vec![0; grafo.nodos.len()];
            let mut nodos: Vec<NodoIr> = Vec::new();
            for (i, nodo) in grafo.nodos.iter().enumerate() {
                let entradas: Vec<usize> = nodo.entradas.iter().map(|&e| remapeo[e]).collect();
                // Las fuentes con nombre distinto no se fusionan.
                let clave = if matches!(nodo.op, OpIr::Fuente) {
                    format!("fuente:{}", nodo.nombre)
                } else {
                    nodo.op.clave_estructural(&entradas)
                };
                if let Some(&existente) = vistos.get(&clave)
                    && i != grafo.salida
                {
                    remapeo[i] = existente;
                    informe.cse_fusionados += 1;
                    continue;
                }
                remapeo[i] = nodos.len();
                vistos.insert(clave, nodos.len());
                nodos.push(NodoIr {
                    nombre: nodo.nombre.clone(),
                    op: nodo.op.clone(),
                    entradas,
                });
            }
            grafo = GrafoIr {
                salida: remapeo[grafo.salida],
                nodos,
            };
        }
        // 4) Muertos: solo lo que alimenta la salida.
        {
            let mut vivo = vec![false; grafo.nodos.len()];
            let mut pila = vec![grafo.salida];
            while let Some(i) = pila.pop() {
                if !vivo[i] {
                    vivo[i] = true;
                    pila.extend(grafo.nodos[i].entradas.iter().copied());
                }
            }
            informe.muertos_eliminados = vivo.iter().filter(|v| !**v).count();
            let mut remapeo = vec![0usize; grafo.nodos.len()];
            let mut nodos = Vec::new();
            for (i, nodo) in grafo.nodos.iter().enumerate() {
                if vivo[i] {
                    remapeo[i] = nodos.len();
                    nodos.push(NodoIr {
                        nombre: nodo.nombre.clone(),
                        op: nodo.op.clone(),
                        entradas: nodo.entradas.iter().map(|&e| remapeo[e]).collect(),
                    });
                }
            }
            grafo = GrafoIr {
                salida: remapeo[grafo.salida],
                nodos,
            };
        }
        let kernels = grafo.kernels();
        informe.kernels = kernels.len();
        informe.pasadas_ahorradas = kernels
            .iter()
            .map(|k| k.nodos.len().saturating_sub(1))
            .sum();
        informe.nodos_despues = grafo.nodos.len();
        Ok((grafo, informe))
    }

    /// Agrupa en kernels: cadenas puntuales de un solo consumidor en
    /// una pasada; vecindad/fuente/salida son kernel propio.
    pub fn kernels(&self) -> Vec<Kernel> {
        let consumidores = self.consumidores();
        let mut asignado = vec![false; self.nodos.len()];
        let mut kernels = Vec::new();
        for i in (0..self.nodos.len()).rev() {
            if asignado[i] {
                continue;
            }
            let clase = self.nodos[i].op.clase();
            if clase != ClaseIr::Puntual {
                asignado[i] = true;
                kernels.push(Kernel {
                    nodos: vec![i],
                    clase,
                });
                continue;
            }
            // Absorber productores puntuales de un solo consumidor.
            let mut cadena = vec![i];
            asignado[i] = true;
            let mut actual = i;
            while self.nodos[actual].entradas.len() == 1 {
                let entrada = self.nodos[actual].entradas[0];
                if asignado[entrada]
                    || consumidores[entrada] != 1
                    || self.nodos[entrada].op.clase() != ClaseIr::Puntual
                {
                    break;
                }
                cadena.push(entrada);
                asignado[entrada] = true;
                actual = entrada;
            }
            cadena.reverse();
            kernels.push(Kernel {
                nodos: cadena,
                clase,
            });
        }
        kernels.reverse();
        kernels
    }

    /// Evaluación de referencia por píxel para ops puntuales (la
    /// vecindad no es evaluable por píxel: `None`, abstención).
    /// La LUT se aplica vía `lut(huella, rgb)`.
    pub fn evaluar_pixel(
        &self,
        fuente: [f32; 3],
        lut: &dyn Fn(u64, [f32; 3]) -> [f32; 3],
    ) -> Option<[f32; 3]> {
        let mut valores: Vec<Option<[f32; 3]>> = vec![None; self.nodos.len()];
        for (i, nodo) in self.nodos.iter().enumerate() {
            let entrada = |k: usize| valores[nodo.entradas[k]];
            valores[i] = match &nodo.op {
                OpIr::Fuente => Some(fuente),
                OpIr::Salida => entrada(0),
                OpIr::Desenfoque { .. } => None,
                OpIr::Matriz {
                    matriz,
                    desplazamiento,
                } => entrada(0).map(|x| {
                    std::array::from_fn(|f| {
                        matriz[f][0] * x[0]
                            + matriz[f][1] * x[1]
                            + matriz[f][2] * x[2]
                            + desplazamiento[f]
                    })
                }),
                OpIr::Ganancia(g) => entrada(0).map(|x| std::array::from_fn(|c| x[c] * g[c])),
                OpIr::Desplazamiento(d) => entrada(0).map(|x| std::array::from_fn(|c| x[c] + d[c])),
                OpIr::Gamma(g) => entrada(0).map(|x| x.map(|v| v.signum() * v.abs().powf(*g))),
                OpIr::Lut { huella, .. } => entrada(0).map(|x| lut(*huella, x)),
                OpIr::Mezcla { peso } => match (entrada(0), entrada(1)) {
                    (Some(a), Some(b)) => {
                        Some(std::array::from_fn(|c| a[c] + peso * (b[c] - a[c])))
                    }
                    _ => None,
                },
            };
        }
        valores[self.salida]
    }
}

// ------------------------------------------------------- shaders WGSL

fn fnv1a(datos: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in datos {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Shader WGSL especializado para un kernel puntual: constantes
/// horneadas, ops desenrolladas, una lectura y una escritura por
/// píxel. Devuelve (fuente, clave de especialización).
pub fn shader_especializado(grafo: &GrafoIr, kernel: &Kernel) -> Result<(String, u64), String> {
    if kernel.clase != ClaseIr::Puntual {
        return Err(format!(
            "shader especializado solo para kernels puntuales, no {:?}",
            kernel.clase
        ));
    }
    let mut cuerpo = String::from("    var c: vec3<f32> = entrada[i].rgb;\n");
    for &i in &kernel.nodos {
        match &grafo.nodos[i].op {
            OpIr::Matriz {
                matriz,
                desplazamiento,
            } => {
                // Temporal: ninguna fila lee un canal ya sobrescrito.
                cuerpo += "    {\n        let t = c;\n";
                for f in 0..3 {
                    cuerpo += &format!(
                        "        c[{f}] = {:.9} * t[0] + {:.9} * t[1] + {:.9} * t[2] + {:.9};\n",
                        matriz[f][0], matriz[f][1], matriz[f][2], desplazamiento[f]
                    );
                }
                cuerpo += "    }\n";
            }
            OpIr::Ganancia(g) => {
                cuerpo += &format!(
                    "    c = c * vec3<f32>({:.9}, {:.9}, {:.9});\n",
                    g[0], g[1], g[2]
                );
            }
            OpIr::Desplazamiento(d) => {
                cuerpo += &format!(
                    "    c = c + vec3<f32>({:.9}, {:.9}, {:.9});\n",
                    d[0], d[1], d[2]
                );
            }
            OpIr::Gamma(g) => {
                cuerpo += &format!("    c = sign(c) * pow(abs(c), vec3<f32>({g:.9}));\n");
            }
            OpIr::Lut { tamano, huella } => {
                cuerpo += &format!(
                    "    c = lut_tetraedrica_{huella:016x}(c); // LUT {tamano}^3 residente\n"
                );
            }
            OpIr::Mezcla { peso } => {
                cuerpo += &format!("    c = mix(entrada_b[i].rgb, c, {peso:.9});\n");
            }
            otra => return Err(format!("op {otra:?} no puntual en kernel")),
        }
    }
    let fuente = format!(
        "// EdiT kernel puntual especializado ({} ops fusionadas, constantes horneadas)\n\
         @group(0) @binding(0) var<storage, read> entrada: array<vec4<f32>>;\n\
         @group(0) @binding(1) var<storage, read> entrada_b: array<vec4<f32>>;\n\
         @group(0) @binding(2) var<storage, read_write> salida: array<vec4<f32>>;\n\
         @compute @workgroup_size(256)\n\
         fn main(@builtin(global_invocation_id) id: vec3<u32>) {{\n\
         \x20   let i = id.x;\n\
         \x20   if (i >= arrayLength(&salida)) {{ return; }}\n\
         {cuerpo}\
         \x20   salida[i] = vec4<f32>(c, entrada[i].a);\n\
         }}\n",
        kernel.nodos.len()
    );
    let clave = fnv1a(fuente.as_bytes());
    Ok((fuente, clave))
}

// ------------------------------------------------- planificación predictiva

/// Costos EWMA por clase (ns por píxel) aprendidos de mediciones.
#[derive(Clone, Debug, Serialize)]
pub struct PredictorCostos {
    pub ns_por_pixel: [f64; 4],
    pub muestras: [u64; 4],
}

impl Default for PredictorCostos {
    fn default() -> Self {
        // Conservador sin mediciones: puntual 1 ns/px, vecindad 8.
        Self {
            ns_por_pixel: [0.0, 1.0, 8.0, 0.0],
            muestras: [0; 4],
        }
    }
}

impl PredictorCostos {
    fn indice(clase: ClaseIr) -> usize {
        match clase {
            ClaseIr::Fuente => 0,
            ClaseIr::Puntual => 1,
            ClaseIr::Vecindad => 2,
            ClaseIr::Salida => 3,
        }
    }
    pub fn observar(&mut self, clase: ClaseIr, ns_totales: f64, pixeles: u64) {
        if pixeles == 0 || !ns_totales.is_finite() || ns_totales < 0.0 {
            return;
        }
        let i = Self::indice(clase);
        let muestra = ns_totales / pixeles as f64;
        self.ns_por_pixel[i] = if self.muestras[i] == 0 {
            muestra
        } else {
            self.ns_por_pixel[i] * 0.8 + muestra * 0.2
        };
        self.muestras[i] += 1;
    }
    /// Plan predictivo del grafo (por kernels fusionados) para un
    /// tamaño de fotograma y nº de hilos, antes de ejecutar nada.
    pub fn predecir_plan(
        &self,
        grafo: &GrafoIr,
        pixeles: u64,
        hilos: usize,
    ) -> Result<Plan, ErrorGrafo> {
        let kernels = grafo.kernels();
        // Dependencias entre kernels vía nodos.
        let mut kernel_de = vec![usize::MAX; grafo.nodos.len()];
        for (k, kernel) in kernels.iter().enumerate() {
            for &n in &kernel.nodos {
                kernel_de[n] = k;
            }
        }
        let tareas: Vec<Tarea> = kernels
            .iter()
            .map(|kernel| {
                let mut deps: Vec<usize> = kernel
                    .nodos
                    .iter()
                    .flat_map(|&n| grafo.nodos[n].entradas.iter().copied())
                    .map(|e| kernel_de[e])
                    .filter(|&k| k != kernel_de[kernel.nodos[0]])
                    .collect();
                deps.sort_unstable();
                deps.dedup();
                let costo = (self.ns_por_pixel[Self::indice(kernel.clase)]
                    * pixeles as f64
                    * kernel.nodos.len() as f64)
                    .ceil()
                    .max(1.0) as u64;
                Tarea::nueva(format!("kernel-{:?}", kernel.clase), deps, costo)
            })
            .collect();
        planificar(&tareas, hilos)
    }
}

// ------------------------------------------------- precarga especulativa

/// Precargador especulativo de fotogramas hacia la caché multinivel.
pub struct Precargador<F>
where
    F: Fn(u64) -> Vec<u8> + Send + Sync + 'static,
{
    pool: Arc<Pool>,
    cache: Arc<CacheMultinivel<u64, Vec<u8>>>,
    cargar: Arc<F>,
    en_vuelo: HashMap<u64, Handle<()>>,
    pub aciertos: u64,
    pub fallos: u64,
    pub canceladas: u64,
}

impl<F> Precargador<F>
where
    F: Fn(u64) -> Vec<u8> + Send + Sync + 'static,
{
    pub fn nuevo(pool: Arc<Pool>, cache: Arc<CacheMultinivel<u64, Vec<u8>>>, cargar: F) -> Self {
        Self {
            pool,
            cache,
            cargar: Arc::new(cargar),
            en_vuelo: HashMap::new(),
            aciertos: 0,
            fallos: 0,
            canceladas: 0,
        }
    }

    /// Fotogramas que se predicen desde `actual` en `direccion`
    /// (+1 reproducción, -1 retroceso, 0 pausa: solo el actual).
    pub fn predecir(actual: u64, direccion: i64, adelante: usize) -> Vec<u64> {
        (0..=adelante)
            .filter_map(|k| {
                let desplazamiento = direccion.saturating_mul(k as i64);
                actual.checked_add_signed(desplazamiento)
            })
            .collect()
    }

    /// Lanza la precarga de la predicción y cancela lo obsoleto.
    pub fn precargar(&mut self, prediccion: &[u64]) {
        let obsoletas: Vec<u64> = self
            .en_vuelo
            .keys()
            .copied()
            .filter(|f| !prediccion.contains(f))
            .collect();
        for f in obsoletas {
            if let Some(handle) = self.en_vuelo.remove(&f) {
                handle.cancelar();
                self.canceladas += 1;
            }
        }
        for &fotograma in prediccion {
            if self.en_vuelo.contains_key(&fotograma) || self.cache.obtener(&fotograma).is_some() {
                continue;
            }
            let (cache, cargar) = (Arc::clone(&self.cache), Arc::clone(&self.cargar));
            let handle = self.pool.enviar(move || {
                let datos = cargar(fotograma);
                let bytes = datos.len() as u64;
                cache.insertar(fotograma, datos, bytes);
            });
            self.en_vuelo.insert(fotograma, handle);
        }
    }

    /// Solicita un fotograma: acierto si la precarga/caché lo tenía.
    pub fn solicitar(&mut self, fotograma: u64) -> Arc<Vec<u8>> {
        if let Some(datos) = self.cache.obtener(&fotograma) {
            self.aciertos += 1;
            return datos;
        }
        if let Some(handle) = self.en_vuelo.remove(&fotograma) {
            let _ = handle.esperar();
            if let Some(datos) = self.cache.obtener(&fotograma) {
                self.aciertos += 1;
                return datos;
            }
        }
        self.fallos += 1;
        let datos = (self.cargar)(fotograma);
        let bytes = datos.len() as u64;
        self.cache.insertar(fotograma, datos, bytes);
        self.cache
            .obtener(&fotograma)
            .expect("recién insertado en caché")
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn nodo(nombre: &str, op: OpIr, entradas: Vec<usize>) -> NodoIr {
        NodoIr {
            nombre: nombre.into(),
            op,
            entradas,
        }
    }

    fn grafo_redundante() -> GrafoIr {
        // fuente -> ganancia1 -> matriz A -> desplazamiento -> gamma1
        //        -> LUT -> (rama muerta: gamma 2) ; salida tras LUT
        //        -> CSE: dos gammas 1.2 idénticas sobre la misma entrada
        GrafoIr {
            nodos: vec![
                nodo("fuente", OpIr::Fuente, vec![]),
                nodo("g1", OpIr::Ganancia([1.0; 3]), vec![0]),
                nodo(
                    "matriz",
                    OpIr::Matriz {
                        matriz: [[0.9, 0.1, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.8]],
                        desplazamiento: [0.01, 0.0, 0.0],
                    },
                    vec![1],
                ),
                nodo("desp", OpIr::Desplazamiento([0.0, 0.02, 0.0]), vec![2]),
                nodo("gamma1", OpIr::Gamma(1.0), vec![3]),
                nodo(
                    "lut",
                    OpIr::Lut {
                        tamano: 33,
                        huella: 7,
                    },
                    vec![4],
                ),
                nodo("muerta", OpIr::Gamma(2.0), vec![5]),
                nodo("cse_a", OpIr::Gamma(1.2), vec![5]),
                nodo("cse_b", OpIr::Gamma(1.2), vec![5]),
                nodo("mezcla", OpIr::Mezcla { peso: 0.5 }, vec![7, 8]),
                nodo("salida", OpIr::Salida, vec![9]),
            ],
            salida: 10,
        }
    }

    #[test]
    fn optimiza_redundantes_y_conserva_resultado() {
        let grafo = grafo_redundante();
        let (optimizado, informe) = grafo.optimizar().unwrap();
        assert_eq!(informe.nodos_antes, 11);
        assert_eq!(informe.identidades_eliminadas, 2, "ganancia1 y gamma1");
        assert_eq!(informe.matrices_compuestas, 1, "matriz+desplazamiento");
        assert_eq!(informe.cse_fusionados, 1);
        assert_eq!(
            informe.muertos_eliminados, 2,
            "rama muerta + productor compuesto"
        );
        assert_eq!(informe.nodos_despues, 6);
        let lut = |_: u64, x: [f32; 3]| x.map(|v| v * 1.1);
        for pixel in [[0.2, 0.4, 0.6], [0.0, 0.5, 1.0], [0.9, 0.1, 0.3]] {
            let antes = grafo.evaluar_pixel(pixel, &lut).unwrap();
            let despues = optimizado.evaluar_pixel(pixel, &lut).unwrap();
            assert!(
                (0..3).all(|i| (antes[i] - despues[i]).abs() < 1e-6),
                "{pixel:?}: {antes:?} vs {despues:?}"
            );
        }
        // Fusión: la cadena puntual se agrupa; pasadas ahorradas > 0.
        assert!(informe.kernels >= 2 && informe.pasadas_ahorradas >= 1);
    }

    #[test]
    fn shader_especializado_hornea_constantes() {
        let (grafo, _) = grafo_redundante().optimizar().unwrap();
        let kernel = grafo
            .kernels()
            .into_iter()
            .find(|k| k.clase == ClaseIr::Puntual && k.nodos.len() >= 2)
            .expect("kernel puntual fusionado");
        let (fuente, clave) = shader_especializado(&grafo, &kernel).unwrap();
        assert!(fuente.contains("@workgroup_size(256)"));
        assert!(fuente.contains("let t = c;"), "matriz con temporal");
        assert!(fuente.contains("lut_tetraedrica_0000000000000007"));
        // Otra constante -> otra especialización.
        let mut otro = grafo.clone();
        for nodo in &mut otro.nodos {
            if let OpIr::Gamma(g) = &mut nodo.op {
                *g = 1.3;
            }
        }
        let (_, clave2) = shader_especializado(&otro, &kernel).unwrap();
        assert_ne!(clave, clave2);
        // Vecindad: no es kernel puntual, error nombrado.
        let vecindad = Kernel {
            nodos: vec![0],
            clase: ClaseIr::Vecindad,
        };
        assert!(shader_especializado(&grafo, &vecindad).is_err());
    }

    #[test]
    fn predictor_planifica_con_costos_aprendidos() {
        let (grafo, _) = grafo_redundante().optimizar().unwrap();
        let mut predictor = PredictorCostos::default();
        let plan_frio = predictor.predecir_plan(&grafo, 3840 * 2160, 4).unwrap();
        assert!(plan_frio.makespan_ns > 0);
        // Medición real simulada: puntual cuesta 0.2 ns/px.
        predictor.observar(ClaseIr::Puntual, 0.2 * 8_294_400.0, 8_294_400);
        assert!((predictor.ns_por_pixel[1] - 0.2).abs() < 1e-12);
        let plan = predictor.predecir_plan(&grafo, 3840 * 2160, 4).unwrap();
        assert!(plan.makespan_ns < plan_frio.makespan_ns);
        assert!(plan.makespan_ns >= plan.cota_inferior_ns);
    }

    #[test]
    fn precarga_especulativa_acierta_y_cancela() {
        let pool = Arc::new(Pool::nuevo(2));
        let cache = Arc::new(CacheMultinivel::nueva(1 << 20, 1 << 22));
        let mut precargador = Precargador::nuevo(pool, cache, |f| vec![f as u8; 64]);
        assert_eq!(
            Precargador::<fn(u64) -> Vec<u8>>::predecir(10, 1, 3),
            [10, 11, 12, 13]
        );
        assert_eq!(
            Precargador::<fn(u64) -> Vec<u8>>::predecir(1, -1, 3),
            [1, 0]
        );
        precargador.precargar(&[10, 11, 12, 13]);
        let datos = precargador.solicitar(11);
        assert_eq!(datos[0], 11);
        assert_eq!(precargador.aciertos, 1);
        // Cambio de dirección: lo obsoleto se cancela.
        precargador.precargar(&[9, 8]);
        assert!(precargador.canceladas >= 1);
        let datos = precargador.solicitar(8);
        assert_eq!(datos[0], 8);
        // Sin precarga: fallo contado y carga síncrona correcta.
        let datos = precargador.solicitar(99);
        assert_eq!(datos[0], 99);
        assert_eq!(precargador.fallos, 1);
    }
}
