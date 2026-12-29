//! Información compartida sin redundancia: caché por digest de contenido.
//!
//! Los vectores de movimiento de un par de cuadros y la representación
//! espectral de un audio se calculan una vez y se comparten entre
//! consumidores (estabilización, estilo, subtítulos, ritmo…) bajo una clave
//! que es el SHA-256 de los datos y los parámetros que afectan al cálculo.
//! Si el contenido cambia, la clave cambia: imposible servir un resultado
//! viejo de otro material. LRU acotada, segura entre hilos, con contadores
//! de aciertos/fallos para medir el ahorro.

use crate::audio::Complejo;
use crate::video::{Plano, VectorMovimiento};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Clave por contenido: digest SHA-256 de partes con prefijo de longitud
/// (sin ambigüedad de concatenación).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ClaveContenido(pub [u8; 32]);

impl ClaveContenido {
    pub fn desde_partes(partes: &[&[u8]]) -> Self {
        let mut h = Sha256::new();
        for parte in partes {
            h.update((parte.len() as u64).to_le_bytes());
            h.update(parte);
        }
        Self(h.finalize().into())
    }
    pub fn hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }
}

fn bytes_f32(datos: &[f32]) -> Vec<u8> {
    datos
        .iter()
        .flat_map(|v| v.to_bits().to_le_bytes())
        .collect()
}

/// Clave de un campo de movimiento: contenido de ambos planos, dimensiones
/// y radio de ventana Lucas-Kanade.
pub fn clave_movimiento(previo: &Plano, actual: &Plano, radio: usize) -> ClaveContenido {
    let dims = format!(
        "{}x{}x{}x{}r{}",
        previo.ancho, previo.alto, actual.ancho, actual.alto, radio
    );
    ClaveContenido::desde_partes(&[
        b"movimiento-lk-v1",
        dims.as_bytes(),
        &bytes_f32(&previo.datos),
        &bytes_f32(&actual.datos),
    ])
}

/// Representación espectral compartida: tramas STFT con sus parámetros.
#[derive(Clone, Debug)]
pub struct RepresentacionEspectral {
    pub ventana: usize,
    pub salto: usize,
    pub tramas: Vec<Vec<Complejo>>,
}

/// Clave de una representación espectral: muestras + ventana + salto.
pub fn clave_espectral(muestras: &[f32], ventana: usize, salto: usize) -> ClaveContenido {
    let params = format!("v{ventana}s{salto}");
    ClaveContenido::desde_partes(&[
        b"espectral-stft-v1",
        params.as_bytes(),
        &bytes_f32(muestras),
    ])
}

struct Interior<V> {
    mapa: HashMap<ClaveContenido, (Arc<V>, u64)>,
    reloj: u64,
    aciertos: u64,
    fallos: u64,
}

/// Caché LRU acotada y compartible entre hilos. El valor viaja en `Arc`:
/// todos los consumidores leen el mismo cálculo, sin copias.
pub struct CacheCompartida<V> {
    capacidad: usize,
    interior: Mutex<Interior<V>>,
}

/// Caché de campos de movimiento (Lucas-Kanade denso).
pub type CacheMovimiento = CacheCompartida<Vec<VectorMovimiento>>;
/// Caché de representaciones espectrales STFT.
pub type CacheEspectral = CacheCompartida<RepresentacionEspectral>;

impl<V> CacheCompartida<V> {
    pub fn nueva(capacidad: usize) -> Self {
        assert!(capacidad >= 1);
        Self {
            capacidad,
            interior: Mutex::new(Interior {
                mapa: HashMap::new(),
                reloj: 0,
                aciertos: 0,
                fallos: 0,
            }),
        }
    }

    /// Devuelve el valor cacheado o lo calcula, lo guarda y lo comparte.
    /// El cálculo corre fuera del cerrojo: dos hilos pueden calcular a la
    /// vez el mismo fallo (resultado idéntico, gana el primero en guardar).
    pub fn obtener_o_calcular(
        &self,
        clave: ClaveContenido,
        calcular: impl FnOnce() -> V,
    ) -> Arc<V> {
        {
            let mut g = self.interior.lock().unwrap();
            g.reloj += 1;
            let reloj = g.reloj;
            let encontrado = g.mapa.get_mut(&clave).map(|(valor, uso)| {
                *uso = reloj;
                Arc::clone(valor)
            });
            if let Some(valor) = encontrado {
                g.aciertos += 1;
                return valor;
            }
            g.fallos += 1;
        }
        let valor = Arc::new(calcular());
        let mut g = self.interior.lock().unwrap();
        if let Some((existente, _)) = g.mapa.get(&clave) {
            return Arc::clone(existente);
        }
        if g.mapa.len() >= self.capacidad
            && let Some(&victima) = g
                .mapa
                .iter()
                .min_by_key(|&(_, &(_, uso))| uso)
                .map(|(k, _)| k)
        {
            g.mapa.remove(&victima);
        }
        g.reloj += 1;
        let reloj = g.reloj;
        g.mapa.insert(clave, (Arc::clone(&valor), reloj));
        valor
    }

    /// (aciertos, fallos, entradas vivas).
    pub fn estadisticas(&self) -> (u64, u64, usize) {
        let g = self.interior.lock().unwrap();
        (g.aciertos, g.fallos, g.mapa.len())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::audio::stft;
    use crate::video::lucas_kanade;

    #[test]
    fn clave_depende_del_contenido() {
        let a = Plano::ceros(4, 4);
        let mut b = Plano::ceros(4, 4);
        b.datos[0] = 1.0;
        assert_ne!(clave_movimiento(&a, &a, 2), clave_movimiento(&a, &b, 2));
        assert_ne!(clave_movimiento(&a, &a, 2), clave_movimiento(&a, &a, 3));
        assert_eq!(clave_movimiento(&a, &a, 2), clave_movimiento(&a, &a, 2));
        assert_eq!(clave_movimiento(&a, &a, 2).hex().len(), 64);
    }

    #[test]
    fn comparte_un_solo_calculo_y_expulsa_lru() {
        let cache: CacheMovimiento = CacheCompartida::nueva(2);
        let previo = Plano::ceros(8, 8);
        let actual = Plano::ceros(8, 8);
        let clave = clave_movimiento(&previo, &actual, 2);
        let uno = cache.obtener_o_calcular(clave, || lucas_kanade(&previo, &actual, 2));
        let dos = cache.obtener_o_calcular(clave, || panic!("no debe recalcular"));
        assert!(
            Arc::ptr_eq(&uno, &dos),
            "mismo cálculo compartido, sin copia"
        );
        assert_eq!(cache.estadisticas(), (1, 1, 1));
        // Llenar más allá de la capacidad expulsa el menos reciente.
        for i in 0..3u8 {
            let k = ClaveContenido::desde_partes(&[&[i]]);
            cache.obtener_o_calcular(k, Vec::new);
        }
        assert_eq!(cache.estadisticas().2, 2);
        let _ = cache.obtener_o_calcular(clave, Vec::new);
        assert_eq!(cache.estadisticas().1, 5, "la clave expulsada es fallo");
    }

    #[test]
    fn espectral_compartida() {
        let cache: CacheEspectral = CacheCompartida::nueva(4);
        let x: Vec<f32> = (0..4096).map(|i| (i as f32 * 0.2).sin()).collect();
        let clave = clave_espectral(&x, 1024, 256);
        let rep = cache.obtener_o_calcular(clave, || RepresentacionEspectral {
            ventana: 1024,
            salto: 256,
            tramas: stft(&x, 1024, 256),
        });
        assert_eq!(rep.tramas.len(), 16);
        let otra = cache.obtener_o_calcular(clave, || panic!("sin recálculo"));
        assert!(Arc::ptr_eq(&rep, &otra));
    }
}
