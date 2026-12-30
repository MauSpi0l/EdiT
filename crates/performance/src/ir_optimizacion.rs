//! IR del proyecto + optimización (Paquete D, 2026-12-30).
//!
//! Una sola representación intermedia para el grafo de efectos:
//! nodos con entradas por índice menor (acíclico por construcción),
//! pasadas de optimización verificables (CSE, identidades, plegado de
//! constantes, fusión algebraica, código muerto), fusión de kernels
//! puntuales en una sola pasada CPU y generación de WGSL especializado
//! con constantes incrustadas (sin despacho por modo) para la misma
//! cadena. Sobre el IR: planificación predictiva reutilizando el
//! planificador por costo existente, precarga especulativa acotada por
//! presupuesto, telemetría CPU/GPU con percentiles y abstención
//! `NOT_MEASURED` cuando no hay sensor/adaptador, aritmética racional
//! exacta, Bézier/splines/IK deterministas, event sourcing con
//! snapshots y contrato de plugins WASM aislados (sin runtime se
//! abstiene nombrado, nunca ejecuta a medias).
//!
//! Banco reproducible: mide solo EdiT en esta máquina. Premiere y
//! DaVinci quedan `NOT_MEASURED`: no se inventan cifras ajenas.

use crate::planificador::{ClaseOp, Costos, Predictor, Ruta, Subgrafo, estimar};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------- racional

/// Racional exacto normalizado (`den > 0`, fracción reducida).
/// Para tiempos (frame/fps), parámetros de curva y velocidades sin
/// deriva de coma flotante; `f64` solo al mostrar o al rasterizar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Racional {
    pub num: i128,
    pub den: i128,
}

fn mcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

impl Racional {
    pub fn nuevo(num: i128, den: i128) -> Option<Self> {
        if den == 0 {
            return None;
        }
        let g = mcd(num.unsigned_abs(), den.unsigned_abs()) as i128;
        let (mut n, mut d) = (num / g, den / g);
        if d < 0 {
            n = n.checked_neg()?;
            d = d.checked_neg()?;
        }
        Some(Self { num: n, den: d })
    }
    pub fn entero(n: i128) -> Self {
        Self { num: n, den: 1 }
    }
    pub fn sumar(self, o: Self) -> Option<Self> {
        Self::nuevo(
            self.num
                .checked_mul(o.den)?
                .checked_add(o.num.checked_mul(self.den)?)?,
            self.den.checked_mul(o.den)?,
        )
    }
    pub fn restar(self, o: Self) -> Option<Self> {
        self.sumar(Self {
            num: o.num.checked_neg()?,
            den: o.den,
        })
    }
    pub fn multiplicar(self, o: Self) -> Option<Self> {
        Self::nuevo(self.num.checked_mul(o.num)?, self.den.checked_mul(o.den)?)
    }
    pub fn dividir(self, o: Self) -> Option<Self> {
        if o.num == 0 {
            return None;
        }
        Self::nuevo(self.num.checked_mul(o.den)?, self.den.checked_mul(o.num)?)
    }
    pub fn comparar(self, o: Self) -> Option<std::cmp::Ordering> {
        Some(
            self.num
                .checked_mul(o.den)?
                .cmp(&o.num.checked_mul(self.den)?),
        )
    }
    pub fn a_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }
    /// Instante exacto de un fotograma a `fps` racional (p. ej. 30000/1001).
    pub fn instante_frame(frame: i128, fps: Racional) -> Option<Self> {
        Self::entero(frame).dividir(fps)
    }
}

// ------------------------------------------------------------------- IR

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    /// Entrada externa identificada por huella de contenido.
    Fuente {
        huella: u64,
    },
    Constante([f32; 4]),
    Identidad,
    Ganancia([f32; 3]),
    Desplazamiento([f32; 3]),
    Saturacion(f32),
    Gamma(f32),
    /// `a*(1-alpha) + b*alpha`, dos entradas.
    Mezcla {
        alpha: f32,
    },
    /// Vecindad: rompe la fusión puntual, ping-pong residente.
    Desenfoque {
        radio: u32,
    },
}

impl Op {
    pub fn aridad(self) -> usize {
        match self {
            Op::Fuente { .. } | Op::Constante(_) => 0,
            Op::Mezcla { .. } => 2,
            _ => 1,
        }
    }
    pub fn es_puntual(self) -> bool {
        !matches!(self, Op::Desenfoque { .. } | Op::Fuente { .. })
    }
    fn clave(self, entradas: &[usize]) -> String {
        let b = |v: f32| v.to_bits();
        let base = match self {
            Op::Fuente { huella } => format!("fuente:{huella}"),
            Op::Constante(c) => format!("const:{}:{}:{}:{}", b(c[0]), b(c[1]), b(c[2]), b(c[3])),
            Op::Identidad => "id".into(),
            Op::Ganancia(g) => format!("gan:{}:{}:{}", b(g[0]), b(g[1]), b(g[2])),
            Op::Desplazamiento(d) => format!("des:{}:{}:{}", b(d[0]), b(d[1]), b(d[2])),
            Op::Saturacion(s) => format!("sat:{}", b(s)),
            Op::Gamma(g) => format!("gamma:{}", b(g)),
            Op::Mezcla { alpha } => format!("mez:{}", b(alpha)),
            Op::Desenfoque { radio } => format!("blur:{radio}"),
        };
        format!("{base}|{entradas:?}")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Nodo {
    pub op: Op,
    pub entradas: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Programa {
    pub nodos: Vec<Nodo>,
    pub salidas: Vec<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct InformeOpt {
    pub nodos_antes: usize,
    pub nodos_despues: usize,
    pub redundantes_cse: usize,
    pub identidades_eliminadas: usize,
    pub constantes_plegadas: usize,
    pub fusiones_algebraicas: usize,
    pub muertos_eliminados: usize,
}

impl Programa {
    pub fn validar(&self) -> Result<(), String> {
        if self.salidas.is_empty() {
            return Err("IR sin salidas".into());
        }
        for (i, n) in self.nodos.iter().enumerate() {
            if n.entradas.len() != n.op.aridad() {
                return Err(format!("nodo {i}: aridad incorrecta"));
            }
            if n.entradas.iter().any(|&e| e >= i) {
                return Err(format!("nodo {i}: entrada no anterior (ciclo)"));
            }
            let finito = match n.op {
                Op::Constante(c) => c.iter().all(|v| v.is_finite()),
                Op::Ganancia(g) | Op::Desplazamiento(g) => g.iter().all(|v| v.is_finite()),
                Op::Saturacion(s) => s.is_finite() && s >= 0.0,
                Op::Gamma(g) => g.is_finite() && g > 0.0,
                Op::Mezcla { alpha } => (0.0..=1.0).contains(&alpha),
                Op::Desenfoque { radio } => radio <= 64,
                _ => true,
            };
            if !finito {
                return Err(format!("nodo {i}: parámetro no finito o fuera de rango"));
            }
        }
        if self.salidas.iter().any(|&s| s >= self.nodos.len()) {
            return Err("salida fuera del programa".into());
        }
        Ok(())
    }

    /// Huella estructural determinista (FNV-1a 64; identidad, no cripto).
    pub fn huella(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mezcla = |bytes: &[u8]| {
            for &b in bytes {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        for n in &self.nodos {
            mezcla(n.op.clave(&n.entradas).as_bytes());
        }
        for s in &self.salidas {
            mezcla(&s.to_le_bytes());
        }
        h
    }

    /// Optimiza sin cambiar la semántica: CSE + identidades + plegado
    /// de constantes + fusión algebraica (ganancia∘ganancia, etc.) +
    /// eliminación de código muerto desde las salidas.
    pub fn optimizar(&self) -> Result<(Programa, InformeOpt), String> {
        self.validar()?;
        let mut inf = InformeOpt {
            nodos_antes: self.nodos.len(),
            ..Default::default()
        };
        let mut nuevos: Vec<Nodo> = Vec::new();
        let mut por_clave: BTreeMap<String, usize> = BTreeMap::new();
        let mut remapeo: Vec<usize> = Vec::with_capacity(self.nodos.len());

        // Inserta con CSE; devuelve el índice canónico.
        macro_rules! insertar {
            ($op:expr, $entradas:expr, $inf:expr) => {{
                let op: Op = $op;
                let entradas: Vec<usize> = $entradas;
                let clave = op.clave(&entradas);
                if let Some(&id) = por_clave.get(&clave) {
                    $inf.redundantes_cse += 1;
                    id
                } else {
                    let id = nuevos.len();
                    nuevos.push(Nodo { op, entradas });
                    por_clave.insert(clave, id);
                    id
                }
            }};
        }

        for nodo in &self.nodos {
            let e: Vec<usize> = nodo.entradas.iter().map(|&i| remapeo[i]).collect();
            let op_de = |id: usize| nuevos[id].op;
            let id = match nodo.op {
                Op::Identidad => {
                    inf.identidades_eliminadas += 1;
                    e[0]
                }
                Op::Ganancia(g) if g == [1.0, 1.0, 1.0] => {
                    inf.identidades_eliminadas += 1;
                    e[0]
                }
                Op::Desplazamiento(d) if d == [0.0, 0.0, 0.0] => {
                    inf.identidades_eliminadas += 1;
                    e[0]
                }
                Op::Saturacion(s) if s == 1.0 => {
                    inf.identidades_eliminadas += 1;
                    e[0]
                }
                Op::Gamma(g) if g == 1.0 => {
                    inf.identidades_eliminadas += 1;
                    e[0]
                }
                Op::Desenfoque { radio: 0 } => {
                    inf.identidades_eliminadas += 1;
                    e[0]
                }
                Op::Mezcla { alpha } if alpha == 0.0 => {
                    inf.identidades_eliminadas += 1;
                    e[0]
                }
                Op::Mezcla { alpha } if alpha == 1.0 => {
                    inf.identidades_eliminadas += 1;
                    e[1]
                }
                Op::Mezcla { .. } if e[0] == e[1] => {
                    inf.identidades_eliminadas += 1;
                    e[0]
                }
                // Plegado de constantes puntuales.
                op if op.es_puntual()
                    && op.aridad() > 0
                    && e.iter().all(|&i| matches!(op_de(i), Op::Constante(_))) =>
                {
                    let valores: Vec<[f32; 4]> = e
                        .iter()
                        .map(|&i| match op_de(i) {
                            Op::Constante(c) => c,
                            _ => unreachable!(),
                        })
                        .collect();
                    inf.constantes_plegadas += 1;
                    insertar!(Op::Constante(aplicar_puntual(op, &valores)), vec![], inf)
                }
                // Fusión algebraica de cadenas unarias del mismo tipo.
                Op::Ganancia(g) => match op_de(e[0]) {
                    Op::Ganancia(previa) => {
                        inf.fusiones_algebraicas += 1;
                        let entrada = nuevos[e[0]].entradas[0];
                        insertar!(
                            Op::Ganancia([g[0] * previa[0], g[1] * previa[1], g[2] * previa[2]]),
                            vec![entrada],
                            inf
                        )
                    }
                    _ => insertar!(nodo.op, e, inf),
                },
                Op::Desplazamiento(d) => match op_de(e[0]) {
                    Op::Desplazamiento(previo) => {
                        inf.fusiones_algebraicas += 1;
                        let entrada = nuevos[e[0]].entradas[0];
                        insertar!(
                            Op::Desplazamiento([
                                d[0] + previo[0],
                                d[1] + previo[1],
                                d[2] + previo[2]
                            ]),
                            vec![entrada],
                            inf
                        )
                    }
                    _ => insertar!(nodo.op, e, inf),
                },
                Op::Gamma(g) => match op_de(e[0]) {
                    Op::Gamma(previa) => {
                        inf.fusiones_algebraicas += 1;
                        let entrada = nuevos[e[0]].entradas[0];
                        insertar!(Op::Gamma(g * previa), vec![entrada], inf)
                    }
                    _ => insertar!(nodo.op, e, inf),
                },
                op => insertar!(op, e, inf),
            };
            remapeo.push(id);
        }

        // Código muerto: solo lo alcanzable desde las salidas.
        let salidas: Vec<usize> = self.salidas.iter().map(|&s| remapeo[s]).collect();
        let mut vivos = BTreeSet::new();
        let mut pila = salidas.clone();
        while let Some(id) = pila.pop() {
            if vivos.insert(id) {
                pila.extend(nuevos[id].entradas.iter().copied());
            }
        }
        inf.muertos_eliminados = nuevos.len() - vivos.len();
        let mut compacto: BTreeMap<usize, usize> = BTreeMap::new();
        let mut nodos = Vec::with_capacity(vivos.len());
        for &id in &vivos {
            compacto.insert(id, nodos.len());
            nodos.push(Nodo {
                op: nuevos[id].op,
                entradas: nuevos[id].entradas.iter().map(|i| compacto[i]).collect(),
            });
        }
        let programa = Programa {
            nodos,
            salidas: salidas.iter().map(|s| compacto[s]).collect(),
        };
        programa.validar()?;
        inf.nodos_despues = programa.nodos.len();
        Ok((programa, inf))
    }
}

/// Semántica puntual compartida CPU/WGSL (luz lineal, alfa intacto
/// salvo mezcla/constante).
pub fn aplicar_puntual(op: Op, entradas: &[[f32; 4]]) -> [f32; 4] {
    match op {
        Op::Constante(c) => c,
        Op::Identidad => entradas[0],
        Op::Ganancia(g) => {
            let v = entradas[0];
            [v[0] * g[0], v[1] * g[1], v[2] * g[2], v[3]]
        }
        Op::Desplazamiento(d) => {
            let v = entradas[0];
            [v[0] + d[0], v[1] + d[1], v[2] + d[2], v[3]]
        }
        Op::Saturacion(s) => {
            let v = entradas[0];
            let luma = 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
            [
                luma + (v[0] - luma) * s,
                luma + (v[1] - luma) * s,
                luma + (v[2] - luma) * s,
                v[3],
            ]
        }
        Op::Gamma(g) => {
            let v = entradas[0];
            let f = |x: f32| x.abs().powf(g) * x.signum();
            [f(v[0]), f(v[1]), f(v[2]), v[3]]
        }
        Op::Mezcla { alpha } => {
            let (a, b) = (entradas[0], entradas[1]);
            [
                a[0] * (1.0 - alpha) + b[0] * alpha,
                a[1] * (1.0 - alpha) + b[1] * alpha,
                a[2] * (1.0 - alpha) + b[2] * alpha,
                a[3] * (1.0 - alpha) + b[3] * alpha,
            ]
        }
        Op::Fuente { .. } | Op::Desenfoque { .. } => entradas.first().copied().unwrap_or([0.0; 4]),
    }
}

// ------------------------------------------------------- kernels y ejecución

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Kernel {
    pub nodos: Vec<usize>,
    pub clase: &'static str, // "puntual" | "vecindad" | "fuente"
}

/// Agrupa cadenas puntuales de un solo consumidor en un kernel: una
/// pasada, intermedios en registro, sin buffers entre operaciones.
pub fn fusionar_kernels(p: &Programa) -> Vec<Kernel> {
    let mut usos = vec![0usize; p.nodos.len()];
    for n in &p.nodos {
        for &e in &n.entradas {
            usos[e] += 1;
        }
    }
    let es_salida: BTreeSet<usize> = p.salidas.iter().copied().collect();
    let mut kernel_de: Vec<Option<usize>> = vec![None; p.nodos.len()];
    let mut kernels: Vec<Kernel> = Vec::new();
    for (i, n) in p.nodos.iter().enumerate() {
        let clase = match n.op {
            Op::Fuente { .. } | Op::Constante(_) => "fuente",
            Op::Desenfoque { .. } => "vecindad",
            _ => "puntual",
        };
        // Unir al kernel de la primera entrada si es puntual, de un
        // solo uso y no es salida (su valor no debe materializarse).
        let unir = if clase == "puntual" && !n.entradas.is_empty() {
            let e = n.entradas[0];
            if p.nodos[e].op.es_puntual()
                && !matches!(p.nodos[e].op, Op::Constante(_))
                && usos[e] == 1
                && !es_salida.contains(&e)
            {
                kernel_de[e]
            } else {
                None
            }
        } else {
            None
        };
        let k = match unir {
            Some(k) => {
                kernels[k].nodos.push(i);
                k
            }
            None => {
                kernels.push(Kernel {
                    nodos: vec![i],
                    clase,
                });
                kernels.len() - 1
            }
        };
        kernel_de[i] = Some(k);
    }
    kernels
}

fn desenfoque_caja(entrada: &[[f32; 4]], ancho: usize, alto: usize, radio: u32) -> Vec<[f32; 4]> {
    let r = radio as i64;
    let mut salida = vec![[0.0f32; 4]; entrada.len()];
    for y in 0..alto as i64 {
        for x in 0..ancho as i64 {
            let mut suma = [0.0f32; 4];
            let mut cuenta = 0.0f32;
            for dy in -r..=r {
                for dx in -r..=r {
                    let xx = (x + dx).clamp(0, ancho as i64 - 1) as usize;
                    let yy = (y + dy).clamp(0, alto as i64 - 1) as usize;
                    let v = entrada[yy * ancho + xx];
                    for c in 0..4 {
                        suma[c] += v[c];
                    }
                    cuenta += 1.0;
                }
            }
            for c in 0..4 {
                suma[c] /= cuenta;
            }
            salida[y as usize * ancho + x as usize] = suma;
        }
    }
    salida
}

/// Ejecuta el programa. `fusionado=true` recorre cada kernel puntual
/// en una sola pasada; `false` es la referencia nodo a nodo. Ambos
/// deben dar lo mismo bit a bit en operaciones puntuales.
pub fn ejecutar(
    p: &Programa,
    fuentes: &BTreeMap<usize, Vec<[f32; 4]>>,
    ancho: usize,
    alto: usize,
    fusionado: bool,
) -> Result<Vec<Vec<[f32; 4]>>, String> {
    p.validar()?;
    let pixeles = ancho.checked_mul(alto).ok_or("dimensiones desbordadas")?;
    let mut buffers: Vec<Option<Vec<[f32; 4]>>> = vec![None; p.nodos.len()];
    let materializar = |buffers: &mut Vec<Option<Vec<[f32; 4]>>>, id: usize| {
        buffers[id]
            .take()
            .unwrap_or_else(|| vec![[0.0; 4]; pixeles])
    };
    if fusionado {
        for kernel in fusionar_kernels(p) {
            if kernel.clase == "puntual" && kernel.nodos.len() > 1 {
                // Una pasada: valores internos por píxel en registro.
                let mut salida = vec![[0.0f32; 4]; pixeles];
                let ultimo = *kernel.nodos.last().unwrap();
                let mut registro: Vec<Option<[f32; 4]>> = vec![None; p.nodos.len()];
                for px in 0..pixeles {
                    for &id in &kernel.nodos {
                        let n = &p.nodos[id];
                        let mut entradas = [[0.0f32; 4]; 2];
                        for (k, &e) in n.entradas.iter().enumerate() {
                            entradas[k] = registro[e].unwrap_or_else(|| {
                                buffers[e].as_ref().map(|b| b[px]).unwrap_or([0.0; 4])
                            });
                        }
                        registro[id] = Some(aplicar_puntual(n.op, &entradas[..n.entradas.len()]));
                    }
                    salida[px] = registro[ultimo].unwrap();
                    for &id in &kernel.nodos {
                        registro[id] = None;
                    }
                }
                buffers[ultimo] = Some(salida);
                continue;
            }
            for &id in &kernel.nodos {
                ejecutar_nodo(p, id, fuentes, ancho, alto, pixeles, &mut buffers);
            }
        }
    } else {
        for id in 0..p.nodos.len() {
            ejecutar_nodo(p, id, fuentes, ancho, alto, pixeles, &mut buffers);
        }
    }
    Ok(p.salidas
        .iter()
        .map(|&s| materializar(&mut buffers, s))
        .collect())
}

fn ejecutar_nodo(
    p: &Programa,
    id: usize,
    fuentes: &BTreeMap<usize, Vec<[f32; 4]>>,
    ancho: usize,
    alto: usize,
    pixeles: usize,
    buffers: &mut Vec<Option<Vec<[f32; 4]>>>,
) {
    let n = &p.nodos[id];
    buffers[id] = Some(match n.op {
        Op::Fuente { .. } => fuentes
            .get(&id)
            .cloned()
            .unwrap_or_else(|| vec![[0.0; 4]; pixeles]),
        Op::Constante(c) => vec![c; pixeles],
        Op::Desenfoque { radio } => {
            let entrada = buffers[n.entradas[0]].clone().unwrap_or_default();
            desenfoque_caja(&entrada, ancho, alto, radio)
        }
        op => (0..pixeles)
            .map(|px| {
                let mut entradas = [[0.0f32; 4]; 2];
                for (k, &e) in n.entradas.iter().enumerate() {
                    entradas[k] = buffers[e].as_ref().map(|b| b[px]).unwrap_or([0.0; 4]);
                }
                aplicar_puntual(op, &entradas[..n.entradas.len()])
            })
            .collect(),
    });
}

// ------------------------------------------------------------- WGSL propio

fn f32_wgsl(v: f32) -> String {
    let s = format!("{v:?}");
    if s.contains('.') || s.contains('e') {
        s
    } else {
        format!("{s}.0")
    }
}

/// WGSL especializado para una cadena puntual unaria: constantes
/// incrustadas, un solo `@compute`, sin despacho por modo ni ramas
/// muertas. Lo que no sabe especializar se abstiene nombrado.
pub fn generar_wgsl(cadena: &[Op]) -> Result<String, String> {
    if cadena.is_empty() {
        return Err("WGSL: cadena vacía (abstención)".into());
    }
    let mut cuerpo = String::from(" var v = src[i];\n");
    for op in cadena {
        match *op {
            Op::Identidad => {}
            Op::Ganancia(g) => cuerpo.push_str(&format!(
                " v = vec4<f32>(v.rgb * vec3<f32>({}, {}, {}), v.a);\n",
                f32_wgsl(g[0]),
                f32_wgsl(g[1]),
                f32_wgsl(g[2])
            )),
            Op::Desplazamiento(d) => cuerpo.push_str(&format!(
                " v = vec4<f32>(v.rgb + vec3<f32>({}, {}, {}), v.a);\n",
                f32_wgsl(d[0]),
                f32_wgsl(d[1]),
                f32_wgsl(d[2])
            )),
            Op::Saturacion(s) => cuerpo.push_str(&format!(
                " {{ let l = dot(v.rgb, vec3<f32>(0.2126, 0.7152, 0.0722)); v = vec4<f32>(vec3<f32>(l) + (v.rgb - vec3<f32>(l)) * {}, v.a); }}\n",
                f32_wgsl(s)
            )),
            Op::Gamma(g) => cuerpo.push_str(&format!(
                " v = vec4<f32>(pow(abs(v.rgb), vec3<f32>({})) * sign(v.rgb), v.a);\n",
                f32_wgsl(g)
            )),
            otro => {
                return Err(format!(
                    "WGSL especializado no cubre {otro:?}: abstención, ruta CPU/residente general"
                ))
            }
        }
    }
    Ok(format!(
        "@group(0) @binding(0) var<storage, read> src: array<vec4<f32>>;\n\
         @group(0) @binding(1) var<storage, read_write> result: array<vec4<f32>>;\n\
         @group(0) @binding(2) var<uniform> count: u32;\n\
         @compute @workgroup_size(64)\n\
         fn main(@builtin(global_invocation_id) id: vec3<u32>) {{\n\
         let i = id.x; if (i >= count) {{ return; }}\n{cuerpo} result[i] = v;\n}}\n"
    ))
}

// ------------------------------------------- planificación y precarga

#[derive(Clone, Debug, Serialize)]
pub struct PlanIr {
    pub kernels: Vec<Kernel>,
    pub ruta: String,
    pub predicho_ns: f64,
    pub plazo_ns: f64,
    pub cumple_plazo: bool,
    /// Escala de vista que cumpliría el plazo (1.0 = sin reducir;
    /// nunca se aplica a la entrega final).
    pub escala_vista: f64,
    pub motivo: String,
}

/// Planificación predictiva: costo por kernel fusionado (no por
/// operación suelta), ruta CPU universal o GPU residente completa, y
/// ajuste con el predictor de latencia medido si existe.
pub fn planificar(
    p: &Programa,
    pixeles: u64,
    costos: &Costos,
    gpu_disponible: bool,
    plazo_ns: f64,
    predictor: Option<&Predictor>,
) -> PlanIr {
    let kernels = fusionar_kernels(p);
    let mut cpu_ns = 0.0;
    let mut gpu_ns = 0.0;
    let mut gpu_posible = gpu_disponible;
    for k in &kernels {
        if k.clase == "fuente" {
            continue;
        }
        let clase = if k.clase == "vecindad" {
            ClaseOp::VecindadLineal
        } else {
            ClaseOp::PuntualLineal
        };
        let est = estimar(
            &Subgrafo {
                pixeles,
                operaciones: k.nodos.len() as u32,
                clase,
                bytes_subida: pixeles * 16,
                bytes_bajada: pixeles * 16,
            },
            costos,
            gpu_disponible,
        );
        cpu_ns += est.cpu_ns;
        match est.gpu_ns {
            Some(g) => gpu_ns += g,
            None => gpu_posible = false,
        }
    }
    // El predictor manda sobre el modelo cuando ya midió fotogramas.
    let medido_ns = predictor.and_then(|pr| pr.predecir()).map(|ms| ms * 1e6);
    let (ruta, predicho_ns, motivo) = if gpu_posible && gpu_ns < cpu_ns * 0.9 {
        (
            Ruta::GpuResidente,
            medido_ns.unwrap_or(gpu_ns),
            "grafo residente completo amortiza despacho y transferencia".to_string(),
        )
    } else if gpu_disponible {
        (
            Ruta::Cpu,
            medido_ns.unwrap_or(cpu_ns),
            "CPU multihilo gana a este tamaño; GPU no amortiza".to_string(),
        )
    } else {
        (
            Ruta::Cpu,
            medido_ns.unwrap_or(cpu_ns),
            "sin GPU: abstención declarada, CPU universal".to_string(),
        )
    };
    let cumple = predicho_ns <= plazo_ns;
    PlanIr {
        kernels,
        ruta: format!("{ruta:?}"),
        predicho_ns,
        plazo_ns,
        cumple_plazo: cumple,
        escala_vista: if cumple || predicho_ns <= 0.0 {
            1.0
        } else {
            (plazo_ns / predicho_ns).sqrt().clamp(0.1, 1.0)
        },
        motivo,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Precarga {
    pub frame: i64,
    /// 1.0 = siguiente fotograma seguro; decae con la distancia.
    pub prioridad: f64,
    pub bytes: u64,
}

/// Precarga especulativa acotada: sigue la velocidad de reproducción
/// (frames/s racional), respeta el presupuesto de bytes y ordena por
/// prioridad decreciente. Determinista para la misma entrada.
pub fn plan_precarga(
    frame_actual: i64,
    velocidad: Racional,
    horizonte_ms: u64,
    bytes_frame: u64,
    presupuesto_bytes: u64,
) -> Vec<Precarga> {
    if velocidad.num == 0 || bytes_frame == 0 {
        return Vec::new();
    }
    let direccion = velocidad.num.signum() as i64;
    let alcance = (velocidad.a_f64().abs() * horizonte_ms as f64 / 1000.0).ceil() as i64;
    let max_por_presupuesto = (presupuesto_bytes / bytes_frame) as i64;
    let cantidad = alcance.min(max_por_presupuesto).max(0);
    (1..=cantidad)
        .map(|d| Precarga {
            frame: frame_actual + direccion * d,
            prioridad: 1.0 / d as f64,
            bytes: bytes_frame,
        })
        .collect()
}

/// Fotogramas a cancelar al cambiar el plan (p. ej. inversión de
/// dirección): los del plan anterior que ya no se piden.
pub fn cancelaciones(anterior: &[Precarga], nuevo: &[Precarga]) -> Vec<i64> {
    let pedidos: BTreeSet<i64> = nuevo.iter().map(|p| p.frame).collect();
    anterior
        .iter()
        .map(|p| p.frame)
        .filter(|f| !pedidos.contains(f))
        .collect()
}

// -------------------------------------------------------------- telemetría

#[derive(Clone, Debug, Default, Serialize)]
pub struct Telemetria {
    pub muestras_cpu_ns: Vec<u64>,
    pub muestras_gpu_ns: Vec<u64>,
    /// Vatios medidos por sensor; `None` = NOT_MEASURED, no se estima.
    pub consumo_w: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ResumenTelemetria {
    pub muestras: usize,
    pub cpu_p50_ns: Option<u64>,
    pub cpu_p95_ns: Option<u64>,
    pub cpu_p99_ns: Option<u64>,
    pub gpu_p50_ns: Option<u64>,
    pub gpu_estado: &'static str,
    pub fps_desde_p50: Option<f64>,
    pub consumo: String,
}

fn percentil(muestras: &[u64], p: usize) -> Option<u64> {
    if muestras.is_empty() {
        return None;
    }
    let mut ordenadas = muestras.to_vec();
    ordenadas.sort_unstable();
    let idx = (ordenadas.len() * p).div_ceil(100).saturating_sub(1);
    Some(ordenadas[idx.min(ordenadas.len() - 1)])
}

impl Telemetria {
    pub fn registrar(&mut self, cpu_ns: u64, gpu_ns: Option<u64>) {
        self.muestras_cpu_ns.push(cpu_ns);
        if let Some(g) = gpu_ns {
            self.muestras_gpu_ns.push(g);
        }
    }
    pub fn resumen(&self) -> ResumenTelemetria {
        let p50 = percentil(&self.muestras_cpu_ns, 50);
        ResumenTelemetria {
            muestras: self.muestras_cpu_ns.len(),
            cpu_p50_ns: p50,
            cpu_p95_ns: percentil(&self.muestras_cpu_ns, 95),
            cpu_p99_ns: percentil(&self.muestras_cpu_ns, 99),
            gpu_p50_ns: percentil(&self.muestras_gpu_ns, 50),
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
}

// ------------------------------------------------------- Bézier / IK

pub type Punto = [f64; 2];

pub fn bezier_cubica(p: [Punto; 4], t: f64) -> Punto {
    let u = 1.0 - t;
    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    [
        a * p[0][0] + b * p[1][0] + c * p[2][0] + d * p[3][0],
        a * p[0][1] + b * p[1][1] + c * p[2][1] + d * p[3][1],
    ]
}

pub fn bezier_derivada(p: [Punto; 4], t: f64) -> Punto {
    let u = 1.0 - t;
    [
        3.0 * u * u * (p[1][0] - p[0][0])
            + 6.0 * u * t * (p[2][0] - p[1][0])
            + 3.0 * t * t * (p[3][0] - p[2][0]),
        3.0 * u * u * (p[1][1] - p[0][1])
            + 6.0 * u * t * (p[2][1] - p[1][1])
            + 3.0 * t * t * (p[3][1] - p[2][1]),
    ]
}

/// De Casteljau: parte la curva en `t` en dos cúbicas exactas.
pub fn bezier_partir(p: [Punto; 4], t: f64) -> ([Punto; 4], [Punto; 4]) {
    let mezcla = |a: Punto, b: Punto| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    let (q0, q1, q2) = (mezcla(p[0], p[1]), mezcla(p[1], p[2]), mezcla(p[2], p[3]));
    let (r0, r1) = (mezcla(q0, q1), mezcla(q1, q2));
    let s = mezcla(r0, r1);
    ([p[0], q0, r0, s], [s, r1, q2, p[3]])
}

/// Bézier escalar con parámetro y controles racionales: exacto.
pub fn bezier_racional(controles: [Racional; 4], t: Racional) -> Option<Racional> {
    let uno = Racional::entero(1);
    let u = uno.restar(t)?;
    let t2 = t.multiplicar(t)?;
    let t3 = t2.multiplicar(t)?;
    let u2 = u.multiplicar(u)?;
    let u3 = u2.multiplicar(u)?;
    let tres = Racional::entero(3);
    controles[0]
        .multiplicar(u3)?
        .sumar(controles[1].multiplicar(tres.multiplicar(u2)?.multiplicar(t)?)?)?
        .sumar(controles[2].multiplicar(tres.multiplicar(u)?.multiplicar(t2)?)?)?
        .sumar(controles[3].multiplicar(t3)?)
}

/// Spline Catmull-Rom → segmentos Bézier (pasa por cada punto).
pub fn spline_catmull_rom(puntos: &[Punto]) -> Vec<[Punto; 4]> {
    if puntos.len() < 2 {
        return Vec::new();
    }
    let en = |i: i64| puntos[i.clamp(0, puntos.len() as i64 - 1) as usize];
    (0..puntos.len() - 1)
        .map(|i| {
            let (p0, p1, p2, p3) = (
                en(i as i64 - 1),
                en(i as i64),
                en(i as i64 + 1),
                en(i as i64 + 2),
            );
            [
                p1,
                [p1[0] + (p2[0] - p0[0]) / 6.0, p1[1] + (p2[1] - p0[1]) / 6.0],
                [p2[0] - (p3[0] - p1[0]) / 6.0, p2[1] - (p3[1] - p1[1]) / 6.0],
                p2,
            ]
        })
        .collect()
}

/// IK analítica de dos huesos. `signo` elige el lado del codo.
/// Objetivo fuera de alcance: se estira hacia él sin inventar longitud.
pub fn ik_dos_huesos(
    origen: Punto,
    l1: f64,
    l2: f64,
    objetivo: Punto,
    signo: f64,
) -> (Punto, Punto) {
    let d = [objetivo[0] - origen[0], objetivo[1] - origen[1]];
    let dist = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-12);
    let alcance = dist.min(l1 + l2).max((l1 - l2).abs());
    let dir = [d[0] / dist, d[1] / dist];
    let muneca = [origen[0] + dir[0] * alcance, origen[1] + dir[1] * alcance];
    let a = (l1 * l1 - l2 * l2 + alcance * alcance) / (2.0 * alcance);
    let h = (l1 * l1 - a * a).max(0.0).sqrt();
    let perp = [-dir[1] * signo.signum(), dir[0] * signo.signum()];
    let codo = [
        origen[0] + dir[0] * a + perp[0] * h,
        origen[1] + dir[1] * a + perp[1] * h,
    ];
    (codo, muneca)
}

/// FABRIK determinista para cadenas de N huesos con longitudes fijas.
pub fn ik_fabrik(
    cadena: &mut [Punto],
    longitudes: &[f64],
    objetivo: Punto,
    iteraciones: usize,
    tolerancia: f64,
) -> bool {
    if cadena.len() < 2 || longitudes.len() != cadena.len() - 1 {
        return false;
    }
    let raiz = cadena[0];
    let total: f64 = longitudes.iter().sum();
    let dist_raiz = ((objetivo[0] - raiz[0]).powi(2) + (objetivo[1] - raiz[1]).powi(2)).sqrt();
    if dist_raiz > total {
        // Estirar hacia el objetivo conservando longitudes.
        let dir = [
            (objetivo[0] - raiz[0]) / dist_raiz,
            (objetivo[1] - raiz[1]) / dist_raiz,
        ];
        let mut acumulado = 0.0;
        for i in 1..cadena.len() {
            acumulado += longitudes[i - 1];
            cadena[i] = [raiz[0] + dir[0] * acumulado, raiz[1] + dir[1] * acumulado];
        }
        return false;
    }
    for _ in 0..iteraciones {
        let fin = *cadena.last().unwrap();
        if ((fin[0] - objetivo[0]).powi(2) + (fin[1] - objetivo[1]).powi(2)).sqrt() < tolerancia {
            return true;
        }
        // Hacia atrás desde el objetivo.
        let n = cadena.len();
        cadena[n - 1] = objetivo;
        for i in (0..n - 1).rev() {
            let d = [
                cadena[i][0] - cadena[i + 1][0],
                cadena[i][1] - cadena[i + 1][1],
            ];
            let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-12);
            cadena[i] = [
                cadena[i + 1][0] + d[0] / l * longitudes[i],
                cadena[i + 1][1] + d[1] / l * longitudes[i],
            ];
        }
        // Hacia adelante desde la raíz fija.
        cadena[0] = raiz;
        for i in 1..n {
            let d = [
                cadena[i][0] - cadena[i - 1][0],
                cadena[i][1] - cadena[i - 1][1],
            ];
            let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-12);
            cadena[i] = [
                cadena[i - 1][0] + d[0] / l * longitudes[i - 1],
                cadena[i - 1][1] + d[1] / l * longitudes[i - 1],
            ];
        }
    }
    let fin = *cadena.last().unwrap();
    ((fin[0] - objetivo[0]).powi(2) + (fin[1] - objetivo[1]).powi(2)).sqrt() < tolerancia
}

// ------------------------------------------------- event sourcing + plugins

/// Registro de eventos con snapshots periódicos: reconstruir es
/// snapshot + cola, no todo el historial. La huella encadena cada
/// evento con el anterior (detecta reordenación o pérdida).
#[derive(Clone, Debug)]
pub struct RegistroEventos<E: Clone> {
    pub eventos: Vec<E>,
    pub snapshot_cada: usize,
    pub snapshots: Vec<(usize, u64)>, // (nº eventos cubiertos, huella)
    huella: u64,
}

impl<E: Clone> RegistroEventos<E> {
    pub fn nuevo(snapshot_cada: usize) -> Self {
        Self {
            eventos: Vec::new(),
            snapshot_cada: snapshot_cada.max(1),
            snapshots: Vec::new(),
            huella: 0xcbf2_9ce4_8422_2325,
        }
    }
    pub fn agregar(&mut self, evento: E, huella_evento: u64) {
        self.huella ^= huella_evento.wrapping_add(self.eventos.len() as u64);
        self.huella = self.huella.wrapping_mul(0x0000_0100_0000_01b3);
        self.eventos.push(evento);
        if self.eventos.len() % self.snapshot_cada == 0 {
            self.snapshots.push((self.eventos.len(), self.huella));
        }
    }
    /// (eventos cubiertos por el último snapshot, cola a reaplicar).
    pub fn plan_reconstruccion(&self) -> (usize, usize) {
        let cubiertos = self.snapshots.last().map(|s| s.0).unwrap_or(0);
        (cubiertos, self.eventos.len() - cubiertos)
    }
    pub fn huella(&self) -> u64 {
        self.huella
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ManifiestoPlugin {
    pub nombre: String,
    pub version: String,
    /// Capacidades pedidas; red y disco se deniegan por defecto.
    pub capacidades: Vec<String>,
    pub memoria_max_bytes: u64,
    pub combustible_max: u64,
}

impl ManifiestoPlugin {
    pub fn validar(&self) -> Result<(), String> {
        if self.nombre.trim().is_empty() || self.version.trim().is_empty() {
            return Err("plugin sin nombre o versión".into());
        }
        if self.memoria_max_bytes == 0 || self.memoria_max_bytes > 256 * 1024 * 1024 {
            return Err("plugin: memoria fuera de 1..=256 MiB".into());
        }
        if self.combustible_max == 0 {
            return Err("plugin: combustible debe ser > 0".into());
        }
        for c in &self.capacidades {
            if !matches!(
                c.as_str(),
                "efecto_puntual" | "efecto_vecindad" | "analisis"
            ) {
                return Err(format!(
                    "capacidad denegada por aislamiento: {c} (sin red ni disco)"
                ));
            }
        }
        Ok(())
    }
}

/// Inspección estructural WASM (magic, versión, secciones con tamaño
/// LEB) sin ejecutar nada: un módulo malformado se rechaza nombrado.
pub fn inspeccionar_wasm(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() < 8 || &bytes[0..4] != b"\0asm" {
        return Err("WASM: magic ausente".into());
    }
    if bytes[4..8] != [1, 0, 0, 0] {
        return Err("WASM: versión no soportada".into());
    }
    let mut secciones = Vec::new();
    let mut pos = 8usize;
    while pos < bytes.len() {
        let id = bytes[pos];
        pos += 1;
        if id > 13 {
            return Err(format!("WASM: sección desconocida {id}"));
        }
        // Tamaño LEB128 sin signo, acotado.
        let (mut tam, mut shift) = (0u64, 0u32);
        loop {
            let byte = *bytes.get(pos).ok_or("WASM: sección truncada")?;
            pos += 1;
            tam |= u64::from(byte & 0x7f) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                break;
            }
            if shift > 35 {
                return Err("WASM: tamaño LEB desbordado".into());
            }
        }
        if tam > (bytes.len() - pos) as u64 {
            return Err("WASM: sección excede el módulo".into());
        }
        pos += tam as usize;
        secciones.push(id);
    }
    Ok(secciones)
}

/// Runtime WASM real (cuando exista): recibe manifiesto ya validado y
/// módulo ya inspeccionado, con memoria y combustible acotados.
pub trait RuntimeWasm {
    fn ejecutar(&self, manifiesto: &ManifiestoPlugin, modulo: &[u8]) -> Result<Vec<u8>, String>;
}

#[derive(Clone, Debug, Serialize)]
pub enum ResultadoPlugin {
    Ejecutado {
        bytes_salida: usize,
    },
    /// Sin runtime no se ejecuta a medias: abstención nombrada.
    Abstencion {
        motivo: String,
    },
}

pub fn ejecutar_plugin(
    manifiesto: &ManifiestoPlugin,
    modulo: &[u8],
    runtime: Option<&dyn RuntimeWasm>,
) -> Result<ResultadoPlugin, String> {
    manifiesto.validar()?;
    inspeccionar_wasm(modulo)?;
    match runtime {
        None => Ok(ResultadoPlugin::Abstencion {
            motivo: "sin runtime WASM en esta build: plugin validado, no ejecutado".into(),
        }),
        Some(rt) => Ok(ResultadoPlugin::Ejecutado {
            bytes_salida: rt.ejecutar(manifiesto, modulo)?.len(),
        }),
    }
}

// ------------------------------------------------------------------ banco

#[derive(Clone, Debug, Serialize)]
pub struct InformeBanco {
    pub ancho: usize,
    pub alto: usize,
    pub iteraciones: usize,
    pub nodos_antes: usize,
    pub nodos_despues: usize,
    pub kernels: usize,
    pub fusionado: ResumenTelemetria,
    pub referencia: ResumenTelemetria,
    /// Medido aquí: p50 referencia / p50 fusionado.
    pub mejora_p50: Option<f64>,
    pub rss_kb: Option<u64>,
    pub consumo: &'static str,
    pub gpu: &'static str,
    /// Solo medición propia: lo ajeno no se inventa.
    pub premiere: &'static str,
    pub davinci: &'static str,
    pub nota: &'static str,
}

fn rss_kb() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let estado = std::fs::read_to_string("/proc/self/status").ok()?;
        estado
            .lines()
            .find(|l| l.starts_with("VmHWM:"))?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Banco reproducible: datos deterministas (LCG con semilla fija),
/// misma cadena para fusionado y referencia, percentiles de latencia
/// y FPS derivados del p50. Consumo y GPU: NOT_MEASURED sin sensor.
pub fn banco(ancho: usize, alto: usize, iteraciones: usize) -> Result<InformeBanco, String> {
    let cadena = [
        Op::Ganancia([1.1, 1.05, 0.95]),
        Op::Desplazamiento([0.01, 0.0, -0.01]),
        Op::Saturacion(1.2),
        Op::Ganancia([0.9, 0.9, 0.9]),
        Op::Gamma(0.95),
        Op::Saturacion(0.9),
    ];
    let mut nodos = vec![Nodo {
        op: Op::Fuente { huella: 42 },
        entradas: vec![],
    }];
    for op in cadena {
        let entrada = nodos.len() - 1;
        nodos.push(Nodo {
            op,
            entradas: vec![entrada],
        });
    }
    let programa = Programa {
        salidas: vec![nodos.len() - 1],
        nodos,
    };
    let (optimizado, informe) = programa.optimizar()?;
    let kernels = fusionar_kernels(&optimizado).len();

    let mut semilla: u64 = 0x1234_5678_9abc_def0;
    let mut siguiente = || {
        semilla = semilla
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((semilla >> 40) as f32) / (1u64 << 24) as f32
    };
    let datos: Vec<[f32; 4]> = (0..ancho * alto)
        .map(|_| [siguiente(), siguiente(), siguiente(), 1.0])
        .collect();
    let fuentes: BTreeMap<usize, Vec<[f32; 4]>> = [(0, datos)].into_iter().collect();

    let medir = |fusionado: bool| -> Result<Telemetria, String> {
        let mut telemetria = Telemetria::default();
        for _ in 0..iteraciones.max(1) {
            let inicio = std::time::Instant::now();
            let salida = ejecutar(&optimizado, &fuentes, ancho, alto, fusionado)?;
            std::hint::black_box(&salida);
            telemetria.registrar(inicio.elapsed().as_nanos() as u64, None);
        }
        Ok(telemetria)
    };
    let fusionado = medir(true)?.resumen();
    let referencia = medir(false)?.resumen();
    let mejora_p50 = match (referencia.cpu_p50_ns, fusionado.cpu_p50_ns) {
        (Some(r), Some(f)) if f > 0 => Some(r as f64 / f as f64),
        _ => None,
    };
    Ok(InformeBanco {
        ancho,
        alto,
        iteraciones: iteraciones.max(1),
        nodos_antes: informe.nodos_antes,
        nodos_despues: informe.nodos_despues,
        kernels,
        fusionado,
        referencia,
        mejora_p50,
        rss_kb: rss_kb(),
        consumo: "NOT_MEASURED",
        gpu: "NOT_MEASURED",
        premiere: "NOT_MEASURED",
        davinci: "NOT_MEASURED",
        nota: "solo medición propia de EdiT en esta máquina; sin cifras ajenas",
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn programa_ejemplo() -> Programa {
        // fuente -> ganancia -> identidad -> ganancia (fusionable)
        //        -> saturación duplicada (CSE) y rama muerta.
        Programa {
            nodos: vec![
                Nodo {
                    op: Op::Fuente { huella: 7 },
                    entradas: vec![],
                },
                Nodo {
                    op: Op::Ganancia([2.0, 1.0, 1.0]),
                    entradas: vec![0],
                },
                Nodo {
                    op: Op::Identidad,
                    entradas: vec![1],
                },
                Nodo {
                    op: Op::Ganancia([0.5, 2.0, 1.0]),
                    entradas: vec![2],
                },
                Nodo {
                    op: Op::Saturacion(1.5),
                    entradas: vec![3],
                },
                Nodo {
                    op: Op::Saturacion(1.5),
                    entradas: vec![3],
                },
                Nodo {
                    op: Op::Gamma(2.0),
                    entradas: vec![0],
                }, // muerta
                Nodo {
                    op: Op::Mezcla { alpha: 0.5 },
                    entradas: vec![4, 5],
                },
            ],
            salidas: vec![7],
        }
    }

    #[test]
    fn optimiza_cse_identidades_fusion_y_muertos() {
        let (opt, inf) = programa_ejemplo().optimizar().unwrap();
        assert_eq!(inf.nodos_antes, 8);
        assert!(inf.identidades_eliminadas >= 1);
        assert!(inf.fusiones_algebraicas >= 1, "{inf:?}");
        assert!(inf.redundantes_cse >= 1, "{inf:?}");
        assert!(inf.muertos_eliminados >= 1, "{inf:?}");
        // fuente + ganancia fusionada + saturación + mezcla consigo
        // misma (identidad) = 3 nodos.
        assert_eq!(opt.nodos.len(), 3, "{opt:?}");
        // Semántica intacta frente al original.
        let datos: Vec<[f32; 4]> = (0..16).map(|i| [i as f32 / 16.0, 0.25, 0.5, 1.0]).collect();
        let fuentes: BTreeMap<_, _> = [(0, datos)].into_iter().collect();
        let a = ejecutar(&programa_ejemplo(), &fuentes, 4, 4, false).unwrap();
        let b = ejecutar(&opt, &fuentes, 4, 4, true).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn plegado_constantes_y_validacion() {
        let p = Programa {
            nodos: vec![
                Nodo {
                    op: Op::Constante([0.5, 0.25, 1.0, 1.0]),
                    entradas: vec![],
                },
                Nodo {
                    op: Op::Ganancia([2.0, 2.0, 0.5]),
                    entradas: vec![0],
                },
            ],
            salidas: vec![1],
        };
        let (opt, inf) = p.optimizar().unwrap();
        assert_eq!(inf.constantes_plegadas, 1);
        assert_eq!(opt.nodos.len(), 1);
        assert_eq!(opt.nodos[0].op, Op::Constante([1.0, 0.5, 0.5, 1.0]));
        let ciclico = Programa {
            nodos: vec![Nodo {
                op: Op::Identidad,
                entradas: vec![0],
            }],
            salidas: vec![0],
        };
        assert!(ciclico.validar().is_err());
    }

    #[test]
    fn kernel_fusionado_igual_referencia_y_blur_rompe() {
        let mut nodos = vec![Nodo {
            op: Op::Fuente { huella: 1 },
            entradas: vec![],
        }];
        for op in [
            Op::Ganancia([1.2, 1.0, 0.8]),
            Op::Saturacion(1.3),
            Op::Desenfoque { radio: 1 },
            Op::Gamma(0.9),
            Op::Desplazamiento([0.05, 0.0, 0.0]),
        ] {
            let e = nodos.len() - 1;
            nodos.push(Nodo {
                op,
                entradas: vec![e],
            });
        }
        let p = Programa {
            salidas: vec![5],
            nodos,
        };
        let kernels = fusionar_kernels(&p);
        assert!(kernels.iter().any(|k| k.clase == "vecindad"));
        assert!(
            kernels
                .iter()
                .any(|k| k.nodos.len() == 2 && k.clase == "puntual")
        );
        let datos: Vec<[f32; 4]> = (0..64)
            .map(|i| [(i % 8) as f32 / 8.0, (i / 8) as f32 / 8.0, 0.4, 1.0])
            .collect();
        let fuentes: BTreeMap<_, _> = [(0, datos)].into_iter().collect();
        assert_eq!(
            ejecutar(&p, &fuentes, 8, 8, true).unwrap(),
            ejecutar(&p, &fuentes, 8, 8, false).unwrap()
        );
    }

    #[test]
    fn wgsl_especializado_sin_despacho() {
        let wgsl = generar_wgsl(&[Op::Ganancia([1.5, 1.0, 0.5]), Op::Saturacion(1.2)]).unwrap();
        assert!(wgsl.contains("1.5") && wgsl.contains("@compute"));
        assert!(!wgsl.contains("mode") && !wgsl.contains("switch"));
        assert_eq!(wgsl.matches('{').count(), wgsl.matches('}').count());
        assert!(generar_wgsl(&[Op::Desenfoque { radio: 2 }]).is_err());
        assert!(generar_wgsl(&[]).is_err());
    }

    #[test]
    fn racional_exacto_y_bezier() {
        let fps = Racional::nuevo(30000, 1001).unwrap();
        let t = Racional::instante_frame(30000, fps).unwrap();
        assert_eq!(t, Racional::entero(1001));
        assert_eq!(
            Racional::nuevo(1, 3)
                .unwrap()
                .sumar(Racional::nuevo(1, 6).unwrap())
                .unwrap(),
            Racional::nuevo(1, 2).unwrap()
        );
        assert!(Racional::nuevo(1, 0).is_none());
        let controles = [
            Racional::entero(0),
            Racional::entero(1),
            Racional::entero(1),
            Racional::entero(0),
        ];
        assert_eq!(
            bezier_racional(controles, Racional::nuevo(1, 2).unwrap()).unwrap(),
            Racional::nuevo(3, 4).unwrap()
        );
        let curva = [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
        assert_eq!(bezier_cubica(curva, 0.0), [0.0, 0.0]);
        assert_eq!(bezier_cubica(curva, 1.0), [1.0, 0.0]);
        let (izq, der) = bezier_partir(curva, 0.5);
        assert_eq!(izq[3], der[0]);
        assert_eq!(izq[3], bezier_cubica(curva, 0.5));
        let spline = spline_catmull_rom(&[[0.0, 0.0], [1.0, 1.0], [2.0, 0.0]]);
        assert_eq!(spline.len(), 2);
        assert_eq!(spline[0][3], [1.0, 1.0]);
    }

    #[test]
    fn ik_dos_huesos_y_fabrik() {
        let (codo, muneca) = ik_dos_huesos([0.0, 0.0], 3.0, 4.0, [5.0, 0.0], 1.0);
        assert!((muneca[0] - 5.0).abs() < 1e-9 && muneca[1].abs() < 1e-9);
        let d1 = (codo[0].powi(2) + codo[1].powi(2)).sqrt();
        let d2 = ((muneca[0] - codo[0]).powi(2) + (muneca[1] - codo[1]).powi(2)).sqrt();
        assert!((d1 - 3.0).abs() < 1e-9 && (d2 - 4.0).abs() < 1e-9);
        // Fuera de alcance: estirado, longitudes intactas.
        let (_, lejos) = ik_dos_huesos([0.0, 0.0], 1.0, 1.0, [10.0, 0.0], 1.0);
        assert!((lejos[0] - 2.0).abs() < 1e-9);
        let mut cadena = vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [3.0, 0.0]];
        assert!(ik_fabrik(
            &mut cadena,
            &[1.0, 1.0, 1.0],
            [1.5, 1.5],
            50,
            1e-6
        ));
        assert_eq!(cadena[0], [0.0, 0.0]);
        for i in 1..cadena.len() {
            let d = ((cadena[i][0] - cadena[i - 1][0]).powi(2)
                + (cadena[i][1] - cadena[i - 1][1]).powi(2))
            .sqrt();
            assert!((d - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn plan_precarga_telemetria() {
        let (opt, _) = programa_ejemplo().optimizar().unwrap();
        let plan = planificar(
            &opt,
            3840 * 2160,
            &Costos::default(),
            false,
            16_700_000.0,
            None,
        );
        assert_eq!(plan.ruta, "Cpu");
        assert!(plan.motivo.contains("abstención"));
        let mut predictor = Predictor::default();
        for _ in 0..10 {
            predictor.observar(50.0);
        }
        let lento = planificar(
            &opt,
            1920 * 1080,
            &Costos::default(),
            true,
            16_700_000.0,
            Some(&predictor),
        );
        assert!(!lento.cumple_plazo && lento.escala_vista < 1.0);

        let precarga = plan_precarga(100, Racional::entero(30), 500, 1_000_000, 10_000_000);
        assert_eq!(precarga.len(), 10); // manda el presupuesto
        assert_eq!(precarga[0].frame, 101);
        assert!(precarga[0].prioridad > precarga[9].prioridad);
        let reversa = plan_precarga(100, Racional::entero(-30), 500, 1_000_000, 10_000_000);
        assert_eq!(cancelaciones(&precarga, &reversa).len(), 10);

        let mut telemetria = Telemetria::default();
        for ns in [10_000_000, 12_000_000, 11_000_000, 40_000_000] {
            telemetria.registrar(ns, None);
        }
        let resumen = telemetria.resumen();
        assert_eq!(resumen.gpu_estado, "NOT_MEASURED");
        assert_eq!(resumen.consumo, "NOT_MEASURED");
        assert!(resumen.fps_desde_p50.unwrap() > 50.0);
        assert!(resumen.cpu_p99_ns.unwrap() >= resumen.cpu_p50_ns.unwrap());
    }

    #[test]
    fn eventos_snapshots_y_plugin_wasm() {
        let mut registro: RegistroEventos<u64> = RegistroEventos::nuevo(4);
        for i in 0..10u64 {
            registro.agregar(i, i * 31 + 7);
        }
        assert_eq!(registro.snapshots.len(), 2);
        assert_eq!(registro.plan_reconstruccion(), (8, 2));

        let manifiesto = ManifiestoPlugin {
            nombre: "efecto".into(),
            version: "1.0".into(),
            capacidades: vec!["efecto_puntual".into()],
            memoria_max_bytes: 16 * 1024 * 1024,
            combustible_max: 1_000_000,
        };
        // Módulo mínimo: magic + versión + sección type vacía.
        let modulo = [0x00, b'a', b's', b'm', 1, 0, 0, 0, 1, 0];
        assert_eq!(inspeccionar_wasm(&modulo).unwrap(), vec![1]);
        match ejecutar_plugin(&manifiesto, &modulo, None).unwrap() {
            ResultadoPlugin::Abstencion { motivo } => assert!(motivo.contains("sin runtime")),
            otro => panic!("debió abstenerse: {otro:?}"),
        }
        let mut con_red = manifiesto.clone();
        con_red.capacidades = vec!["red".into()];
        assert!(ejecutar_plugin(&con_red, &modulo, None).is_err());
        assert!(inspeccionar_wasm(b"no wasm").is_err());
        assert!(inspeccionar_wasm(&[0, b'a', b's', b'm', 1, 0, 0, 0, 1, 99]).is_err());
    }

    #[test]
    fn banco_reproducible_solo_medicion_propia() {
        let informe = banco(640, 360, 5).unwrap();
        eprintln!("BANCO_IR {informe:?}");
        assert_eq!(informe.premiere, "NOT_MEASURED");
        assert_eq!(informe.davinci, "NOT_MEASURED");
        assert_eq!(informe.consumo, "NOT_MEASURED");
        assert_eq!(informe.fusionado.muestras, 5);
        assert!(informe.fusionado.fps_desde_p50.unwrap() > 0.0);
        assert!(informe.mejora_p50.is_some());
        assert!(informe.nodos_despues <= informe.nodos_antes);
    }
}
