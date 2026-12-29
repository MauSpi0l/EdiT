//! DAG incremental compartido: dependencias explícitas, invalidación
//! selectiva y reutilización de intermedios.
//!
//! Cada nodo declara de qué nodos depende y la huella (digest de contenido)
//! de sus entradas propias. Evaluar un nodo reutiliza el valor cacheado si
//! ni él ni sus dependencias cambiaron; cambiar una entrada invalida solo
//! el subgrafo que depende de ella, no el grafo entero. Es el mismo
//! principio que la [`crate::cache`] por contenido, a nivel de grafo de
//! cálculo completo (análisis → corrientes → render).

use crate::cache::ClaveContenido;
use std::sync::Arc;

struct Nodo<V> {
    nombre: String,
    dependencias: Vec<usize>,
    huella: ClaveContenido,
    valor: Option<Arc<V>>,
    sucio: bool,
}

/// Grafo acíclico por construcción: un nodo solo puede depender de nodos ya
/// creados (índices menores), así que no hay ciclos que detectar.
pub struct GrafoIncremental<V> {
    nodos: Vec<Nodo<V>>,
    evaluaciones: u64,
    reutilizaciones: u64,
}

impl<V> Default for GrafoIncremental<V> {
    fn default() -> Self {
        Self::nuevo()
    }
}

impl<V> GrafoIncremental<V> {
    pub fn nuevo() -> Self {
        Self {
            nodos: Vec::new(),
            evaluaciones: 0,
            reutilizaciones: 0,
        }
    }

    /// Agrega un nodo con dependencias explícitas y huella de sus entradas.
    /// Devuelve su id. Dependencias inexistentes → `None`.
    pub fn agregar(
        &mut self,
        nombre: impl Into<String>,
        dependencias: Vec<usize>,
        huella: ClaveContenido,
    ) -> Option<usize> {
        if dependencias.iter().any(|&d| d >= self.nodos.len()) {
            return None;
        }
        self.nodos.push(Nodo {
            nombre: nombre.into(),
            dependencias,
            huella,
            valor: None,
            sucio: true,
        });
        Some(self.nodos.len() - 1)
    }

    /// Declara una nueva huella de entradas para un nodo. Si cambió,
    /// invalida selectivamente ese nodo y todo lo que depende de él
    /// (directa o transitivamente); el resto conserva sus intermedios.
    /// Devuelve cuántos nodos quedaron invalidados.
    pub fn cambiar_huella(&mut self, id: usize, huella: ClaveContenido) -> usize {
        if self.nodos[id].huella == huella {
            return 0;
        }
        self.nodos[id].huella = huella;
        self.invalidar(id)
    }

    /// Invalida un nodo y sus dependientes transitivos.
    pub fn invalidar(&mut self, id: usize) -> usize {
        let mut invalidados = 0;
        // Los dependientes tienen índice mayor: una pasada en orden basta.
        let mut afectado = vec![false; self.nodos.len()];
        afectado[id] = true;
        for i in id..self.nodos.len() {
            if afectado[i] || self.nodos[i].dependencias.iter().any(|&d| afectado[d]) {
                afectado[i] = true;
                if !self.nodos[i].sucio {
                    invalidados += 1;
                }
                self.nodos[i].sucio = true;
            }
        }
        invalidados
    }

    /// Evalúa un nodo reutilizando intermedios limpios. `calcular` recibe
    /// el id y los valores (compartidos en `Arc`) de sus dependencias en
    /// el orden declarado, y solo se invoca para nodos sucios.
    pub fn evaluar(
        &mut self,
        id: usize,
        calcular: &mut impl FnMut(usize, &[Arc<V>]) -> V,
    ) -> Arc<V> {
        if !self.nodos[id].sucio
            && let Some(valor) = &self.nodos[id].valor
        {
            self.reutilizaciones += 1;
            return Arc::clone(valor);
        }
        let dependencias = self.nodos[id].dependencias.clone();
        let valores: Vec<Arc<V>> = dependencias
            .iter()
            .map(|&d| self.evaluar(d, calcular))
            .collect();
        let valor = Arc::new(calcular(id, &valores));
        self.evaluaciones += 1;
        self.nodos[id].valor = Some(Arc::clone(&valor));
        self.nodos[id].sucio = false;
        valor
    }

    pub fn nombre(&self, id: usize) -> &str {
        &self.nodos[id].nombre
    }
    pub fn dependencias(&self, id: usize) -> &[usize] {
        &self.nodos[id].dependencias
    }
    pub fn esta_sucio(&self, id: usize) -> bool {
        self.nodos[id].sucio
    }
    /// (evaluaciones reales, reutilizaciones de intermedios).
    pub fn estadisticas(&self) -> (u64, u64) {
        (self.evaluaciones, self.reutilizaciones)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn huella(n: u8) -> ClaveContenido {
        ClaveContenido::desde_partes(&[&[n]])
    }

    #[test]
    fn invalidacion_selectiva_y_reutilizacion() {
        // a ─┐
        //    ├─> c ─> e
        // b ─┘    d (independiente)
        let mut g: GrafoIncremental<i64> = GrafoIncremental::nuevo();
        let a = g.agregar("a", vec![], huella(1)).unwrap();
        let b = g.agregar("b", vec![], huella(2)).unwrap();
        let c = g.agregar("c", vec![a, b], huella(3)).unwrap();
        let d = g.agregar("d", vec![], huella(4)).unwrap();
        let e = g.agregar("e", vec![c], huella(5)).unwrap();
        assert!(g.agregar("x", vec![99], huella(0)).is_none());

        let mut calcular = |id: usize, deps: &[Arc<i64>]| -> i64 {
            [10, 20, 0, 40, 0][id] + deps.iter().map(|v| **v).sum::<i64>()
        };
        assert_eq!(*g.evaluar(e, &mut calcular), 30);
        assert_eq!(*g.evaluar(d, &mut calcular), 40);
        assert_eq!(g.estadisticas(), (5, 0));
        // Reevaluar sin cambios: todo reutilizado.
        assert_eq!(*g.evaluar(e, &mut calcular), 30);
        assert!(g.estadisticas().1 >= 1);
        // Cambia la entrada de b: se invalidan b, c, e; a y d intactos.
        assert_eq!(g.cambiar_huella(b, huella(22)), 3);
        assert!(!g.esta_sucio(a) && !g.esta_sucio(d));
        assert!(g.esta_sucio(b) && g.esta_sucio(c) && g.esta_sucio(e));
        // Misma huella otra vez: nada que invalidar.
        assert_eq!(g.cambiar_huella(b, huella(22)), 0);
        let antes = g.estadisticas().0;
        assert_eq!(*g.evaluar(e, &mut calcular), 30);
        assert_eq!(g.estadisticas().0 - antes, 3, "solo b, c, e recalculan");
    }
}
