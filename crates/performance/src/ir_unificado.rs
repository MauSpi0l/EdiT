//! IR unificado (evolución paquete 1, 2026-12-30).
//!
//! Conecta las dos IR existentes sin duplicar motores:
//! - [`crate::ir`] (`GrafoIr`/`OpIr`: matriz afín, LUT, salida explícita,
//!   optimización y kernels) y
//! - [`crate::ir_optimizacion`] (`Programa`/`Op`: constante, saturación,
//!   semántica puntual CPU/WGSL, CSE/plegado/fusión algebraica).
//!
//! Sobre ambas, una sola forma canónica tipada por dominio: cada nodo
//! declara dominio y tipo de valor, sus dependencias son índices a
//! nodos anteriores (acíclico por construcción) y su identidad es un
//! hash de contenido estable (FNV-1a sobre la codificación canónica y
//! los hashes de sus entradas; el nombre no participa, renombrar no
//! cambia la identidad). La validación es cerrada: aridad, rangos,
//! compatibilidad dominio/tipo y salidas; todo rechazo es nombrado,
//! nunca sustitución silenciosa.
//!
//! Equivalencia preview/export: preview y export son el *mismo* grafo
//! semántico con distinto factor de resolución declarado; el hash
//! semántico no depende del factor y la evaluación puntual reutiliza
//! [`crate::ir_optimizacion::aplicar_puntual`], así que a igual
//! entrada el resultado es bit a bit idéntico. Si dos grafos difieren,
//! el informe nombra los nodos que difieren.
//!
//! Determinista y reversible: sin IA, sin reloj, sin aleatoriedad;
//! [`HistorialUnificado`] guarda instantáneas para deshacer/rehacer
//! exactos. La optimización se delega en los motores existentes
//! (primero `ir_optimizacion`, si no es representable ahí, `ir`) y el
//! informe declara la ruta usada.

use crate::ir::{GrafoIr, NodoIr, OpIr};
use crate::ir_optimizacion::{Nodo as NodoOpt, Op as OpOpt, Programa, aplicar_puntual};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

/// Dominio semántico del nodo: qué clase de señal transforma.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum Dominio {
    Fuente,
    ColorLineal,
    Composicion,
    Vecindad,
    Salida,
}

/// Tipo del valor que produce un nodo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum TipoValor {
    /// RGBA en luz lineal (el dominio de trabajo de EdiT).
    ImagenLineal,
    /// RGBA ya referido a pantalla (solo tras la salida).
    ImagenDisplay,
    Mascara,
    Escalar,
}

/// Operación canónica: unión de `OpIr` y `Op` sin pérdida en ninguna
/// dirección representable (ver `a_programa` / `a_grafo_ir`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub enum OpCanonica {
    Fuente {
        huella: u64,
    },
    Constante([f32; 4]),
    Identidad,
    Matriz {
        matriz: [[f32; 3]; 3],
        desplazamiento: [f32; 3],
    },
    Ganancia([f32; 3]),
    Desplazamiento([f32; 3]),
    Gamma(f32),
    Saturacion(f32),
    Lut {
        tamano: u32,
        huella: u64,
    },
    Mezcla {
        peso: f32,
    },
    Desenfoque {
        radio: u32,
    },
    Salida,
}

impl OpCanonica {
    pub fn aridad(self) -> usize {
        match self {
            OpCanonica::Fuente { .. } | OpCanonica::Constante(_) => 0,
            OpCanonica::Mezcla { .. } => 2,
            _ => 1,
        }
    }
    pub fn dominio(self) -> Dominio {
        match self {
            OpCanonica::Fuente { .. } | OpCanonica::Constante(_) => Dominio::Fuente,
            OpCanonica::Mezcla { .. } => Dominio::Composicion,
            OpCanonica::Desenfoque { .. } => Dominio::Vecindad,
            OpCanonica::Salida => Dominio::Salida,
            _ => Dominio::ColorLineal,
        }
    }
    pub fn tipo_salida(self) -> TipoValor {
        match self {
            OpCanonica::Salida => TipoValor::ImagenDisplay,
            _ => TipoValor::ImagenLineal,
        }
    }
    /// Codificación canónica bit a bit (0.0 y -0.0 no se confunden).
    fn codificar(self, salida: &mut Vec<u8>) {
        let f = |v: f32, s: &mut Vec<u8>| s.extend_from_slice(&v.to_bits().to_le_bytes());
        match self {
            OpCanonica::Fuente { huella } => {
                salida.push(1);
                salida.extend_from_slice(&huella.to_le_bytes());
            }
            OpCanonica::Constante(c) => {
                salida.push(2);
                for v in c {
                    f(v, salida);
                }
            }
            OpCanonica::Identidad => salida.push(3),
            OpCanonica::Matriz {
                matriz,
                desplazamiento,
            } => {
                salida.push(4);
                for fila in matriz {
                    for v in fila {
                        f(v, salida);
                    }
                }
                for v in desplazamiento {
                    f(v, salida);
                }
            }
            OpCanonica::Ganancia(g) => {
                salida.push(5);
                for v in g {
                    f(v, salida);
                }
            }
            OpCanonica::Desplazamiento(d) => {
                salida.push(6);
                for v in d {
                    f(v, salida);
                }
            }
            OpCanonica::Gamma(g) => {
                salida.push(7);
                f(g, salida);
            }
            OpCanonica::Saturacion(s) => {
                salida.push(8);
                f(s, salida);
            }
            OpCanonica::Lut { tamano, huella } => {
                salida.push(9);
                salida.extend_from_slice(&tamano.to_le_bytes());
                salida.extend_from_slice(&huella.to_le_bytes());
            }
            OpCanonica::Mezcla { peso } => {
                salida.push(10);
                f(peso, salida);
            }
            OpCanonica::Desenfoque { radio } => {
                salida.push(11);
                salida.extend_from_slice(&radio.to_le_bytes());
            }
            OpCanonica::Salida => salida.push(12),
        }
    }
    fn validar_parametros(self, nodo: usize) -> Result<(), String> {
        let finitos = |vs: &[f32]| vs.iter().all(|v| v.is_finite());
        let ok = match self {
            OpCanonica::Constante(c) => finitos(&c),
            OpCanonica::Matriz {
                matriz,
                desplazamiento,
            } => matriz.iter().all(|fila| finitos(fila)) && finitos(&desplazamiento),
            OpCanonica::Ganancia(g) | OpCanonica::Desplazamiento(g) => finitos(&g),
            OpCanonica::Gamma(g) => g.is_finite() && g > 0.0,
            OpCanonica::Saturacion(s) => s.is_finite() && s >= 0.0,
            OpCanonica::Mezcla { peso } => (0.0..=1.0).contains(&peso),
            OpCanonica::Lut { tamano, .. } => tamano >= 2,
            OpCanonica::Desenfoque { radio } => radio <= 64,
            _ => true,
        };
        if ok {
            Ok(())
        } else {
            Err(format!("nodo {nodo}: parámetro no finito o fuera de rango"))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NodoUnificado {
    pub nombre: String,
    pub dominio: Dominio,
    pub tipo: TipoValor,
    pub op: OpCanonica,
    /// Dependencias: índices a nodos anteriores.
    pub entradas: Vec<usize>,
}

impl NodoUnificado {
    pub fn nuevo(nombre: impl Into<String>, op: OpCanonica, entradas: Vec<usize>) -> Self {
        Self {
            nombre: nombre.into(),
            dominio: op.dominio(),
            tipo: op.tipo_salida(),
            op,
            entradas,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GrafoUnificado {
    pub nodos: Vec<NodoUnificado>,
    pub salidas: Vec<usize>,
}

fn fnv(bytes: &[u8], mut h: u64) -> u64 {
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
const SEMILLA: u64 = 0xcbf2_9ce4_8422_2325;

impl GrafoUnificado {
    pub fn validar(&self) -> Result<(), String> {
        if self.salidas.is_empty() {
            return Err("IR unificado sin salidas".into());
        }
        for (i, nodo) in self.nodos.iter().enumerate() {
            if nodo.entradas.len() != nodo.op.aridad() {
                return Err(format!(
                    "nodo {i} ({}): aridad {} != {}",
                    nodo.nombre,
                    nodo.entradas.len(),
                    nodo.op.aridad()
                ));
            }
            if nodo.dominio != nodo.op.dominio() {
                return Err(format!(
                    "nodo {i} ({}): dominio declarado no coincide con la op",
                    nodo.nombre
                ));
            }
            if nodo.tipo != nodo.op.tipo_salida() {
                return Err(format!(
                    "nodo {i} ({}): tipo declarado no coincide con la op",
                    nodo.nombre
                ));
            }
            nodo.op.validar_parametros(i)?;
            for &e in &nodo.entradas {
                if e >= i {
                    return Err(format!(
                        "nodo {i}: dependencia {e} no anterior (ciclo o inexistente)"
                    ));
                }
                // Solo la salida consume luz lineal y produce display;
                // nada consume display dentro del grafo.
                if self.nodos[e].tipo == TipoValor::ImagenDisplay {
                    return Err(format!(
                        "nodo {i}: consume ImagenDisplay del nodo {e}; la salida es terminal"
                    ));
                }
            }
            if let OpCanonica::Mezcla { .. } = nodo.op {
                if self.nodos[nodo.entradas[0]].tipo != self.nodos[nodo.entradas[1]].tipo {
                    return Err(format!("nodo {i}: mezcla de tipos distintos"));
                }
            }
        }
        let mut vistas = BTreeSet::new();
        for &s in &self.salidas {
            if s >= self.nodos.len() {
                return Err(format!("salida {s} fuera del grafo"));
            }
            if !vistas.insert(s) {
                return Err(format!("salida {s} repetida"));
            }
        }
        Ok(())
    }

    /// Hash de contenido por nodo: op + dominio + tipo + hashes de las
    /// entradas. Independiente del nombre y de la posición absoluta:
    /// dos subgrafos idénticos comparten hash (base de CSE/caché).
    pub fn hashes_nodo(&self) -> Vec<u64> {
        let mut hashes: Vec<u64> = Vec::with_capacity(self.nodos.len());
        for nodo in &self.nodos {
            let mut buf = Vec::new();
            nodo.op.codificar(&mut buf);
            buf.push(nodo.dominio as u8);
            buf.push(nodo.tipo as u8);
            let mut h = fnv(&buf, SEMILLA);
            for &e in &nodo.entradas {
                h = fnv(&hashes[e].to_le_bytes(), h);
            }
            hashes.push(h);
        }
        hashes
    }

    /// Hash semántico del grafo: solo las salidas (en orden) y su
    /// contenido transitivo. Nodos muertos o renombrados no lo cambian.
    pub fn hash_semantico(&self) -> u64 {
        let hashes = self.hashes_nodo();
        let mut h = SEMILLA;
        for &s in &self.salidas {
            h = fnv(&hashes[s].to_le_bytes(), h);
        }
        h
    }

    /// Consumidores directos de cada nodo, en orden creciente.
    pub fn consumidores(&self) -> Vec<Vec<usize>> {
        let mut salida = vec![Vec::new(); self.nodos.len()];
        for (i, nodo) in self.nodos.iter().enumerate() {
            for &e in &nodo.entradas {
                salida[e].push(i);
            }
        }
        salida
    }

    /// Orden topológico determinista (Kahn, desempate por índice menor).
    pub fn orden_topologico(&self) -> Result<Vec<usize>, String> {
        self.validar()?;
        let consumidores = self.consumidores();
        let mut grado: Vec<usize> = self.nodos.iter().map(|n| n.entradas.len()).collect();
        let mut listos: BTreeSet<usize> =
            (0..self.nodos.len()).filter(|&i| grado[i] == 0).collect();
        let mut orden = Vec::with_capacity(self.nodos.len());
        while let Some(&i) = listos.iter().next() {
            listos.remove(&i);
            orden.push(i);
            for &c in &consumidores[i] {
                grado[c] -= 1;
                if grado[c] == 0 {
                    listos.insert(c);
                }
            }
        }
        if orden.len() != self.nodos.len() {
            return Err("ciclo en el IR unificado".into());
        }
        Ok(orden)
    }

    /// Niveles de paralelismo: nodos del mismo nivel no dependen entre
    /// sí y pueden ejecutarse en paralelo (planificador existente).
    pub fn niveles(&self) -> Result<Vec<Vec<usize>>, String> {
        let orden = self.orden_topologico()?;
        let mut nivel = vec![0usize; self.nodos.len()];
        for &i in &orden {
            nivel[i] = self.nodos[i]
                .entradas
                .iter()
                .map(|&e| nivel[e] + 1)
                .max()
                .unwrap_or(0);
        }
        let mut niveles: Vec<Vec<usize>> =
            vec![Vec::new(); nivel.iter().max().map_or(0, |m| m + 1)];
        for (i, &n) in nivel.iter().enumerate() {
            niveles[n].push(i);
        }
        Ok(niveles)
    }

    /// Ancestros transitivos de un nodo (de los que depende), ordenados.
    pub fn ancestros(&self, nodo: usize) -> BTreeSet<usize> {
        let mut vistos = BTreeSet::new();
        let mut pila = vec![nodo];
        while let Some(i) = pila.pop() {
            for &e in &self.nodos[i].entradas {
                if vistos.insert(e) {
                    pila.push(e);
                }
            }
        }
        vistos
    }

    // ------------------------------------------------ conversiones

    pub fn desde_grafo_ir(grafo: &GrafoIr) -> Result<Self, String> {
        grafo
            .validar()
            .map_err(|e| format!("GrafoIr inválido: {e:?}"))?;
        let nodos = grafo
            .nodos
            .iter()
            .map(|n| {
                let op = match n.op {
                    OpIr::Fuente => OpCanonica::Fuente { huella: 0 },
                    OpIr::Matriz {
                        matriz,
                        desplazamiento,
                    } => OpCanonica::Matriz {
                        matriz,
                        desplazamiento,
                    },
                    OpIr::Ganancia(g) => OpCanonica::Ganancia(g),
                    OpIr::Desplazamiento(d) => OpCanonica::Desplazamiento(d),
                    OpIr::Gamma(g) => OpCanonica::Gamma(g),
                    OpIr::Lut { tamano, huella } => OpCanonica::Lut { tamano, huella },
                    OpIr::Mezcla { peso } => OpCanonica::Mezcla { peso },
                    OpIr::Desenfoque { radio } => OpCanonica::Desenfoque { radio },
                    OpIr::Salida => OpCanonica::Salida,
                };
                NodoUnificado::nuevo(n.nombre.clone(), op, n.entradas.clone())
            })
            .collect();
        let g = Self {
            nodos,
            salidas: vec![grafo.salida],
        };
        g.validar()?;
        Ok(g)
    }

    pub fn desde_programa(programa: &Programa) -> Result<Self, String> {
        programa.validar()?;
        let nodos = programa
            .nodos
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let op = match n.op {
                    OpOpt::Fuente { huella } => OpCanonica::Fuente { huella },
                    OpOpt::Constante(c) => OpCanonica::Constante(c),
                    OpOpt::Identidad => OpCanonica::Identidad,
                    OpOpt::Ganancia(g) => OpCanonica::Ganancia(g),
                    OpOpt::Desplazamiento(d) => OpCanonica::Desplazamiento(d),
                    OpOpt::Saturacion(s) => OpCanonica::Saturacion(s),
                    OpOpt::Gamma(g) => OpCanonica::Gamma(g),
                    OpOpt::Mezcla { alpha } => OpCanonica::Mezcla { peso: alpha },
                    OpOpt::Desenfoque { radio } => OpCanonica::Desenfoque { radio },
                };
                NodoUnificado::nuevo(format!("nodo{i}"), op, n.entradas.clone())
            })
            .collect();
        let g = Self {
            nodos,
            salidas: programa.salidas.clone(),
        };
        g.validar()?;
        Ok(g)
    }

    /// Baja a `ir_optimizacion::Programa`. Matriz/LUT/Salida no son
    /// representables ahí: error nombrado, nunca aproximación.
    pub fn a_programa(&self) -> Result<Programa, String> {
        self.validar()?;
        let mut nodos = Vec::with_capacity(self.nodos.len());
        for (i, n) in self.nodos.iter().enumerate() {
            let op = match n.op {
                OpCanonica::Fuente { huella } => OpOpt::Fuente { huella },
                OpCanonica::Constante(c) => OpOpt::Constante(c),
                OpCanonica::Identidad => OpOpt::Identidad,
                OpCanonica::Ganancia(g) => OpOpt::Ganancia(g),
                OpCanonica::Desplazamiento(d) => OpOpt::Desplazamiento(d),
                OpCanonica::Gamma(g) => OpOpt::Gamma(g),
                OpCanonica::Saturacion(s) => OpOpt::Saturacion(s),
                OpCanonica::Mezcla { peso } => OpOpt::Mezcla { alpha: peso },
                OpCanonica::Desenfoque { radio } => OpOpt::Desenfoque { radio },
                OpCanonica::Matriz { .. } | OpCanonica::Lut { .. } | OpCanonica::Salida => {
                    return Err(format!(
                        "nodo {i}: {:?} no representable en ir_optimizacion",
                        n.op
                    ));
                }
            };
            nodos.push(NodoOpt {
                op,
                entradas: n.entradas.clone(),
            });
        }
        Ok(Programa {
            nodos,
            salidas: self.salidas.clone(),
        })
    }

    /// Baja a `ir::GrafoIr` (una sola salida). Constante/Saturación/
    /// Identidad no son representables ahí: error nombrado.
    pub fn a_grafo_ir(&self) -> Result<GrafoIr, String> {
        self.validar()?;
        if self.salidas.len() != 1 {
            return Err(format!(
                "GrafoIr exige una salida, hay {}",
                self.salidas.len()
            ));
        }
        let mut nodos = Vec::with_capacity(self.nodos.len());
        for (i, n) in self.nodos.iter().enumerate() {
            let op = match n.op {
                OpCanonica::Fuente { .. } => OpIr::Fuente,
                OpCanonica::Matriz {
                    matriz,
                    desplazamiento,
                } => OpIr::Matriz {
                    matriz,
                    desplazamiento,
                },
                OpCanonica::Ganancia(g) => OpIr::Ganancia(g),
                OpCanonica::Desplazamiento(d) => OpIr::Desplazamiento(d),
                OpCanonica::Gamma(g) => OpIr::Gamma(g),
                OpCanonica::Lut { tamano, huella } => OpIr::Lut { tamano, huella },
                OpCanonica::Mezcla { peso } => OpIr::Mezcla { peso },
                OpCanonica::Desenfoque { radio } => OpIr::Desenfoque { radio },
                OpCanonica::Salida => OpIr::Salida,
                OpCanonica::Constante(_) | OpCanonica::Saturacion(_) | OpCanonica::Identidad => {
                    return Err(format!("nodo {i}: {:?} no representable en ir", n.op));
                }
            };
            nodos.push(NodoIr {
                nombre: n.nombre.clone(),
                op,
                entradas: n.entradas.clone(),
            });
        }
        Ok(GrafoIr {
            nodos,
            salida: self.salidas[0],
        })
    }

    /// Optimiza delegando en el motor existente que pueda representarlo.
    /// Devuelve el grafo, la ruta usada y nodos antes/después.
    pub fn optimizar(&self) -> Result<(Self, &'static str, usize, usize), String> {
        self.validar()?;
        let antes = self.nodos.len();
        if let Ok(programa) = self.a_programa() {
            let (opt, _inf) = programa.optimizar()?;
            let g = Self::desde_programa(&opt)?;
            let despues = g.nodos.len();
            return Ok((g, "ir_optimizacion", antes, despues));
        }
        let grafo = self.a_grafo_ir()?;
        let (opt, _inf) = grafo
            .optimizar()
            .map_err(|e| format!("optimizar ir: {e:?}"))?;
        let g = Self::desde_grafo_ir(&opt)?;
        let despues = g.nodos.len();
        Ok((g, "ir", antes, despues))
    }

    /// Evalúa la cadena puntual sobre píxeles RGBA reutilizando la
    /// semántica de `ir_optimizacion`. Vecindad/LUT no son puntuales:
    /// error nombrado (los ejecuta el motor de kernels, no esto).
    /// `fuentes`: píxeles por índice de nodo Fuente.
    pub fn evaluar_puntual(
        &self,
        fuentes: &BTreeMap<usize, Vec<[f32; 4]>>,
    ) -> Result<Vec<Vec<[f32; 4]>>, String> {
        self.validar()?;
        let pixeles = fuentes.values().next().map_or(0, |v| v.len());
        let mut buffers: Vec<Vec<[f32; 4]>> = Vec::with_capacity(self.nodos.len());
        for (i, nodo) in self.nodos.iter().enumerate() {
            let buffer = match nodo.op {
                OpCanonica::Fuente { .. } => fuentes
                    .get(&i)
                    .cloned()
                    .ok_or_else(|| format!("nodo {i}: fuente sin píxeles"))?,
                OpCanonica::Desenfoque { .. } | OpCanonica::Lut { .. } => {
                    return Err(format!(
                        "nodo {i}: {:?} no es puntual; lo ejecuta el motor de kernels",
                        nodo.op
                    ));
                }
                OpCanonica::Matriz {
                    matriz,
                    desplazamiento,
                } => buffers[nodo.entradas[0]]
                    .iter()
                    .map(|p| {
                        let rgb: [f32; 3] = std::array::from_fn(|f| {
                            matriz[f][0] * p[0]
                                + matriz[f][1] * p[1]
                                + matriz[f][2] * p[2]
                                + desplazamiento[f]
                        });
                        [rgb[0], rgb[1], rgb[2], p[3]]
                    })
                    .collect(),
                OpCanonica::Salida | OpCanonica::Identidad => buffers[nodo.entradas[0]].clone(),
                op => {
                    let op_opt = match op {
                        OpCanonica::Constante(c) => OpOpt::Constante(c),
                        OpCanonica::Ganancia(g) => OpOpt::Ganancia(g),
                        OpCanonica::Desplazamiento(d) => OpOpt::Desplazamiento(d),
                        OpCanonica::Gamma(g) => OpOpt::Gamma(g),
                        OpCanonica::Saturacion(s) => OpOpt::Saturacion(s),
                        OpCanonica::Mezcla { peso } => OpOpt::Mezcla { alpha: peso },
                        _ => unreachable!("cubierto arriba"),
                    };
                    (0..pixeles.max(
                        buffers
                            .get(nodo.entradas.first().copied().unwrap_or(0))
                            .map_or(0, |b| b.len()),
                    ))
                        .map(|px| {
                            let entradas: Vec<[f32; 4]> =
                                nodo.entradas.iter().map(|&e| buffers[e][px]).collect();
                            aplicar_puntual(op_opt, &entradas)
                        })
                        .collect()
                }
            };
            buffers.push(buffer);
        }
        Ok(self.salidas.iter().map(|&s| buffers[s].clone()).collect())
    }
}

/// Modo de render: mismo grafo semántico, distinto factor declarado.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ModoRender {
    /// Factor entero de reducción (1 = resolución completa).
    Preview {
        factor: u32,
    },
    Export,
}

impl ModoRender {
    pub fn factor(self) -> u32 {
        match self {
            ModoRender::Preview { factor } => factor.max(1),
            ModoRender::Export => 1,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct InformeEquivalenciaIr {
    pub hash_preview: u64,
    pub hash_export: u64,
    pub factor_preview: u32,
    /// Mismo contenido semántico: preview y export solo difieren en
    /// resolución declarada, nunca en operaciones.
    pub equivalente: bool,
    /// Nodos (por hash de salida y posición) que difieren, nombrados.
    pub diferencias: Vec<String>,
}

/// Compara el grafo de preview con el de export. Equivalente si el
/// hash semántico coincide; si no, nombra cada salida que difiere.
pub fn verificar_equivalencia(
    preview: &GrafoUnificado,
    export: &GrafoUnificado,
    factor_preview: u32,
) -> Result<InformeEquivalenciaIr, String> {
    preview.validar()?;
    export.validar()?;
    let hp = preview.hashes_nodo();
    let he = export.hashes_nodo();
    let mut diferencias = Vec::new();
    if preview.salidas.len() != export.salidas.len() {
        diferencias.push(format!(
            "número de salidas: preview {} != export {}",
            preview.salidas.len(),
            export.salidas.len()
        ));
    }
    for (k, (&sp, &se)) in preview
        .salidas
        .iter()
        .zip(export.salidas.iter())
        .enumerate()
    {
        if hp[sp] != he[se] {
            diferencias.push(format!(
                "salida {k}: preview nodo {} ({}) hash {:016x} != export nodo {} ({}) hash {:016x}",
                sp, preview.nodos[sp].nombre, hp[sp], se, export.nodos[se].nombre, he[se]
            ));
        }
    }
    Ok(InformeEquivalenciaIr {
        hash_preview: preview.hash_semantico(),
        hash_export: export.hash_semantico(),
        factor_preview: factor_preview.max(1),
        equivalente: diferencias.is_empty(),
        diferencias,
    })
}

/// Historial reversible del grafo: deshacer/rehacer exactos por
/// instantánea; aplicar tras deshacer descarta el futuro (como el
/// diario de eventos existente, sin duplicarlo: esto es el IR).
#[derive(Clone, Debug, Default)]
pub struct HistorialUnificado {
    pasado: Vec<GrafoUnificado>,
    actual: Option<GrafoUnificado>,
    futuro: Vec<GrafoUnificado>,
}

impl HistorialUnificado {
    pub fn nuevo(inicial: GrafoUnificado) -> Result<Self, String> {
        inicial.validar()?;
        Ok(Self {
            pasado: vec![],
            actual: Some(inicial),
            futuro: vec![],
        })
    }
    pub fn actual(&self) -> &GrafoUnificado {
        self.actual.as_ref().expect("historial con inicial")
    }
    pub fn aplicar(&mut self, nuevo: GrafoUnificado) -> Result<(), String> {
        nuevo.validar()?;
        let anterior = self.actual.replace(nuevo).expect("historial con inicial");
        self.pasado.push(anterior);
        self.futuro.clear();
        Ok(())
    }
    pub fn deshacer(&mut self) -> bool {
        match self.pasado.pop() {
            Some(anterior) => {
                let actual = self
                    .actual
                    .replace(anterior)
                    .expect("historial con inicial");
                self.futuro.push(actual);
                true
            }
            None => false,
        }
    }
    pub fn rehacer(&mut self) -> bool {
        match self.futuro.pop() {
            Some(siguiente) => {
                let actual = self
                    .actual
                    .replace(siguiente)
                    .expect("historial con inicial");
                self.pasado.push(actual);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grafo_base() -> GrafoUnificado {
        GrafoUnificado {
            nodos: vec![
                NodoUnificado::nuevo("fuente", OpCanonica::Fuente { huella: 7 }, vec![]),
                NodoUnificado::nuevo("ganancia", OpCanonica::Ganancia([1.1, 1.0, 0.9]), vec![0]),
                NodoUnificado::nuevo("gamma", OpCanonica::Gamma(0.95), vec![1]),
                NodoUnificado::nuevo("salida", OpCanonica::Salida, vec![2]),
            ],
            salidas: vec![3],
        }
    }

    #[test]
    fn hash_estable_e_independiente_del_nombre_y_muertos() {
        let a = grafo_base();
        let mut b = grafo_base();
        b.nodos[1].nombre = "otro nombre".into();
        b.nodos.push(NodoUnificado::nuevo(
            "muerto",
            OpCanonica::Saturacion(2.0),
            vec![0],
        ));
        assert_eq!(a.hash_semantico(), b.hash_semantico());
        let mut c = grafo_base();
        c.nodos[1].op = OpCanonica::Ganancia([1.2, 1.0, 0.9]);
        assert_ne!(a.hash_semantico(), c.hash_semantico());
    }

    #[test]
    fn validacion_rechaza_ciclo_aridad_y_display_intermedio() {
        let mut g = grafo_base();
        g.nodos[1].entradas = vec![2];
        assert!(g.validar().unwrap_err().contains("no anterior"));
        let mut g = grafo_base();
        g.nodos[2].entradas = vec![0, 1];
        assert!(g.validar().unwrap_err().contains("aridad"));
        let mut g = grafo_base();
        g.nodos.push(NodoUnificado::nuevo(
            "tras-salida",
            OpCanonica::Gamma(1.1),
            vec![3],
        ));
        g.salidas = vec![4];
        assert!(g.validar().unwrap_err().contains("terminal"));
        let mut g = grafo_base();
        g.nodos[2].op = OpCanonica::Gamma(-1.0);
        assert!(g.validar().is_err());
    }

    #[test]
    fn ida_y_vuelta_con_ambas_ir() {
        // ir: matriz + LUT + salida.
        let grafo_ir = GrafoIr {
            nodos: vec![
                NodoIr {
                    nombre: "f".into(),
                    op: OpIr::Fuente,
                    entradas: vec![],
                },
                NodoIr {
                    nombre: "m".into(),
                    op: OpIr::Matriz {
                        matriz: [[1.1, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.9]],
                        desplazamiento: [0.01, 0.0, 0.0],
                    },
                    entradas: vec![0],
                },
                NodoIr {
                    nombre: "lut".into(),
                    op: OpIr::Lut {
                        tamano: 33,
                        huella: 42,
                    },
                    entradas: vec![1],
                },
                NodoIr {
                    nombre: "s".into(),
                    op: OpIr::Salida,
                    entradas: vec![2],
                },
            ],
            salida: 3,
        };
        let unificado = GrafoUnificado::desde_grafo_ir(&grafo_ir).unwrap();
        assert_eq!(unificado.a_grafo_ir().unwrap(), grafo_ir);
        assert!(
            unificado
                .a_programa()
                .unwrap_err()
                .contains("no representable")
        );

        // ir_optimizacion: constante + saturación + mezcla.
        let programa = Programa {
            nodos: vec![
                NodoOpt {
                    op: OpOpt::Fuente { huella: 9 },
                    entradas: vec![],
                },
                NodoOpt {
                    op: OpOpt::Saturacion(1.2),
                    entradas: vec![0],
                },
                NodoOpt {
                    op: OpOpt::Constante([0.1, 0.2, 0.3, 1.0]),
                    entradas: vec![],
                },
                NodoOpt {
                    op: OpOpt::Mezcla { alpha: 0.25 },
                    entradas: vec![1, 2],
                },
            ],
            salidas: vec![3],
        };
        let unificado = GrafoUnificado::desde_programa(&programa).unwrap();
        assert_eq!(unificado.a_programa().unwrap(), programa);
        assert!(
            unificado
                .a_grafo_ir()
                .unwrap_err()
                .contains("no representable")
        );
    }

    #[test]
    fn optimizar_delega_y_conserva_semantica_puntual() {
        let g = GrafoUnificado {
            nodos: vec![
                NodoUnificado::nuevo("f", OpCanonica::Fuente { huella: 1 }, vec![]),
                NodoUnificado::nuevo("id", OpCanonica::Identidad, vec![0]),
                NodoUnificado::nuevo("g1", OpCanonica::Ganancia([2.0, 1.0, 1.0]), vec![1]),
                NodoUnificado::nuevo("g2", OpCanonica::Ganancia([0.5, 1.0, 1.0]), vec![2]),
            ],
            salidas: vec![3],
        };
        let (opt, ruta, antes, despues) = g.optimizar().unwrap();
        assert_eq!(ruta, "ir_optimizacion");
        assert!(despues < antes);
        let fuentes = BTreeMap::from([(0usize, vec![[0.25f32, 0.5, 0.75, 1.0]])]);
        assert_eq!(
            g.evaluar_puntual(&fuentes).unwrap(),
            opt.evaluar_puntual(&fuentes).unwrap()
        );
    }

    #[test]
    fn equivalencia_preview_export_y_diferencia_nombrada() {
        let export = grafo_base();
        let preview = grafo_base();
        let informe = verificar_equivalencia(&preview, &export, 4).unwrap();
        assert!(informe.equivalente);
        assert_eq!(informe.hash_preview, informe.hash_export);
        assert_eq!(ModoRender::Preview { factor: 4 }.factor(), 4);
        assert_eq!(ModoRender::Export.factor(), 1);

        let mut distinto = grafo_base();
        distinto.nodos[2].op = OpCanonica::Gamma(1.2);
        let informe = verificar_equivalencia(&distinto, &export, 4).unwrap();
        assert!(!informe.equivalente);
        assert!(informe.diferencias[0].contains("salida 0"));

        // Evaluación puntual bit a bit igual preview/export.
        let fuentes =
            BTreeMap::from([(0usize, vec![[0.2f32, 0.4, 0.6, 1.0], [0.9, 0.1, 0.3, 0.5]])]);
        assert_eq!(
            preview.evaluar_puntual(&fuentes).unwrap(),
            export.evaluar_puntual(&fuentes).unwrap()
        );
    }

    #[test]
    fn dependencias_niveles_y_ancestros() {
        let g = GrafoUnificado {
            nodos: vec![
                NodoUnificado::nuevo("a", OpCanonica::Fuente { huella: 1 }, vec![]),
                NodoUnificado::nuevo("b", OpCanonica::Fuente { huella: 2 }, vec![]),
                NodoUnificado::nuevo("ga", OpCanonica::Gamma(1.1), vec![0]),
                NodoUnificado::nuevo("mezcla", OpCanonica::Mezcla { peso: 0.5 }, vec![2, 1]),
            ],
            salidas: vec![3],
        };
        assert_eq!(g.orden_topologico().unwrap(), vec![0, 1, 2, 3]);
        assert_eq!(g.niveles().unwrap(), vec![vec![0, 1], vec![2], vec![3]]);
        assert_eq!(g.ancestros(3), BTreeSet::from([0, 1, 2]));
        assert_eq!(g.consumidores()[0], vec![2]);
    }

    #[test]
    fn historial_reversible_exacto() {
        let mut h = HistorialUnificado::nuevo(grafo_base()).unwrap();
        let hash0 = h.actual().hash_semantico();
        let mut cambiado = grafo_base();
        cambiado.nodos[2].op = OpCanonica::Gamma(1.3);
        h.aplicar(cambiado).unwrap();
        assert_ne!(h.actual().hash_semantico(), hash0);
        assert!(h.deshacer());
        assert_eq!(h.actual().hash_semantico(), hash0);
        assert!(h.rehacer());
        assert_ne!(h.actual().hash_semantico(), hash0);
        assert!(h.deshacer());
        h.aplicar(grafo_base()).unwrap();
        assert!(!h.rehacer(), "aplicar tras deshacer descarta el futuro");
    }

    #[test]
    fn evaluar_rechaza_vecindad_nombrado() {
        let g = GrafoUnificado {
            nodos: vec![
                NodoUnificado::nuevo("f", OpCanonica::Fuente { huella: 1 }, vec![]),
                NodoUnificado::nuevo("blur", OpCanonica::Desenfoque { radio: 2 }, vec![0]),
            ],
            salidas: vec![1],
        };
        let fuentes = BTreeMap::from([(0usize, vec![[0.0f32; 4]])]);
        assert!(
            g.evaluar_puntual(&fuentes)
                .unwrap_err()
                .contains("no es puntual")
        );
    }
}
