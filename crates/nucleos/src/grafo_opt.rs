//! Optimización de grafos de composición/DAG antes de planificar:
//! eliminación de nodos muertos, CSE (subexpresiones comunes por huella
//! estructural + entradas remapeadas) y colapso de identidades
//! (paso directo). Orden topológico preservado; la salida remapeada
//! evalúa exactamente lo mismo con menos nodos.

use std::collections::HashMap;

/// Nodo abstracto: `huella` resume operación+parámetros (el llamador la
/// calcula de su IR); `paso_directo` marca identidad (salida = entradas[0],
/// p. ej. mezcla con peso 0/1 o grade neutro ya detectado por el llamador).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodoGrafo {
    pub huella: u64,
    pub entradas: Vec<usize>,
    pub paso_directo: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EstadisticasOpt {
    pub antes: usize,
    pub despues: usize,
    pub muertos: usize,
    pub cse: usize,
    pub identidades: usize,
}

/// Optimiza y devuelve (nodos, salida, estadísticas). `None` si el grafo
/// no es topológico (entrada ≥ índice propio) o la salida no existe:
/// abstención declarada, nunca un grafo silenciosamente distinto.
pub fn optimizar_grafo(
    nodos: &[NodoGrafo],
    salida: usize,
) -> Option<(Vec<NodoGrafo>, usize, EstadisticasOpt)> {
    if salida >= nodos.len() {
        return None;
    }
    if nodos
        .iter()
        .enumerate()
        .any(|(i, n)| n.entradas.iter().any(|&e| e >= i))
    {
        return None;
    }
    // Vivos: alcanzables desde la salida (identidades cuentan como vivos
    // para el conteo, luego colapsan).
    let mut vivo = vec![false; nodos.len()];
    let mut pila = vec![salida];
    while let Some(i) = pila.pop() {
        if !vivo[i] {
            vivo[i] = true;
            pila.extend_from_slice(&nodos[i].entradas);
        }
    }
    let muertos = vivo.iter().filter(|&&v| !v).count();
    // Recorrido topológico: remapeo con colapso de identidad y CSE.
    let mut remapeo: Vec<Option<usize>> = vec![None; nodos.len()];
    let mut salida_nodos: Vec<NodoGrafo> = Vec::new();
    let mut vistos: HashMap<(u64, Vec<usize>), usize> = HashMap::new();
    let (mut cse, mut identidades) = (0usize, 0usize);
    for (i, nodo) in nodos.iter().enumerate() {
        if !vivo[i] {
            continue;
        }
        let entradas: Vec<usize> = nodo.entradas.iter().map(|&e| remapeo[e].unwrap()).collect();
        if nodo.paso_directo && entradas.len() == 1 {
            remapeo[i] = Some(entradas[0]);
            identidades += 1;
            continue;
        }
        let clave = (nodo.huella, entradas.clone());
        if let Some(&previo) = vistos.get(&clave) {
            remapeo[i] = Some(previo);
            cse += 1;
            continue;
        }
        let nuevo = salida_nodos.len();
        vistos.insert(clave, nuevo);
        salida_nodos.push(NodoGrafo {
            huella: nodo.huella,
            entradas,
            paso_directo: false,
        });
        remapeo[i] = Some(nuevo);
    }
    let nueva_salida = remapeo[salida]?;
    let stats = EstadisticasOpt {
        antes: nodos.len(),
        despues: salida_nodos.len(),
        muertos,
        cse,
        identidades,
    };
    Some((salida_nodos, nueva_salida, stats))
}

/// Cadenas puntuales fusionables: secuencias donde cada nodo tiene un solo
/// consumidor vivo y una sola entrada (candidatas a una pasada Halide).
/// Devuelve la longitud de la cadena más larga y nº de nodos en cadenas ≥2.
pub fn cadenas_fusionables(nodos: &[NodoGrafo], salida: usize) -> (usize, usize) {
    if salida >= nodos.len() {
        return (0, 0);
    }
    let mut consumidores = vec![0usize; nodos.len()];
    let mut vivo = vec![false; nodos.len()];
    let mut pila = vec![salida];
    while let Some(i) = pila.pop() {
        if !vivo[i] {
            vivo[i] = true;
            for &e in &nodos[i].entradas {
                consumidores[e] += 1;
                pila.push(e);
            }
        }
    }
    // Longitud de cadena que termina en i (solo eslabones 1-entrada/1-consumidor,
    // salvo la salida que puede cerrar cadena).
    let mut longitud = vec![0usize; nodos.len()];
    let (mut maxima, mut en_cadenas) = (0usize, 0usize);
    for i in 0..nodos.len() {
        if !vivo[i] {
            continue;
        }
        let eslabon = nodos[i].entradas.len() == 1 && (consumidores[i] == 1 || i == salida);
        longitud[i] = if eslabon {
            longitud[nodos[i].entradas[0]] + 1
        } else if nodos[i].entradas.is_empty() {
            1
        } else {
            1
        };
        maxima = maxima.max(longitud[i]);
        if longitud[i] >= 2 {
            en_cadenas += 1;
        }
    }
    (maxima, en_cadenas)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn nodo(huella: u64, entradas: &[usize]) -> NodoGrafo {
        NodoGrafo {
            huella,
            entradas: entradas.to_vec(),
            paso_directo: false,
        }
    }

    #[test]
    fn optimiza_muertos_cse_e_identidades() {
        // 0 fuente, 1 grade A, 2 grade A (duplicado CSE), 3 identidad de 1,
        // 4 mezcla(3,2), 5 muerto, 6 salida = mezcla(4,4) misma huella que 4?
        // no: entradas distintas. Salida 4.
        let nodos = vec![
            nodo(1, &[]),
            nodo(2, &[0]),
            nodo(2, &[0]),
            NodoGrafo {
                huella: 9,
                entradas: vec![1],
                paso_directo: true,
            },
            nodo(3, &[3, 2]),
            nodo(4, &[0]),
        ];
        let (opt, salida, stats) = optimizar_grafo(&nodos, 4).unwrap();
        println!("opt: {stats:?} salida={salida} nodos={opt:?}");
        assert_eq!(stats.antes, 6);
        assert_eq!(stats.muertos, 1);
        assert_eq!(stats.cse, 1);
        assert_eq!(stats.identidades, 1);
        assert_eq!(stats.despues, 3); // fuente, grade, mezcla
        // La mezcla optimizada consume dos veces el mismo grade (CSE real).
        assert_eq!(opt[salida].entradas, vec![1, 1]);
        // Grafo ya óptimo: identidad de la optimización.
        let (opt2, salida2, stats2) = optimizar_grafo(&opt, salida).unwrap();
        assert_eq!(opt2, opt);
        assert_eq!(salida2, salida);
        assert_eq!(stats2.despues, 3);
        // No topológico → abstención.
        assert!(optimizar_grafo(&[nodo(1, &[0])], 0).is_none());
        assert!(optimizar_grafo(&nodos, 99).is_none());
    }

    #[test]
    fn cadenas_para_fusion() {
        // Cadena puntual 0→1→2→3 y rama muerta 4.
        let nodos = vec![
            nodo(1, &[]),
            nodo(2, &[0]),
            nodo(3, &[1]),
            nodo(4, &[2]),
            nodo(5, &[0]),
        ];
        let (maxima, en_cadenas) = cadenas_fusionables(&nodos, 3);
        println!("cadena máxima={maxima} nodos en cadenas={en_cadenas}");
        assert_eq!(maxima, 4);
        assert_eq!(en_cadenas, 3);
    }
}
