//! HCI: timeline virtualizado e UI incremental. Solo se materializa lo
//! visible y solo se emite lo que cambió (diff por id, O(n) con salida O(k)).
use crate::modelo::{Clip, Indice, Proyecto};
use std::collections::HashMap;

#[derive(Clone, PartialEq, Debug)]
pub struct Fila {
    pub id: u64,
    pub hash: u64,
    pub x: i64,
    pub ancho: i64,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Cambio {
    Insertar(Fila),
    Borrar(u64),
    Actualizar(Fila),
}

fn hash_fila(clip: &Clip) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mezcla = |bytes: &[u8]| {
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    mezcla(&clip.id.to_le_bytes());
    mezcla(&clip.pista.to_le_bytes());
    mezcla(&clip.inicio.to_le_bytes());
    mezcla(&clip.duracion.to_le_bytes());
    mezcla(clip.nombre.as_bytes());
    mezcla(clip.fuente.codec.as_bytes());
    h
}

/// Filas visibles en la ventana [desde, hasta): virtualización real sobre el
/// índice, con geometría en píxeles a 1 px por segundo de referencia.
pub fn filas_desde_proyecto(p: &Proyecto, desde: i64, hasta: i64) -> Vec<Fila> {
    filas_con_indice(p, &p.indice(), desde, hasta)
}

/// Ruta caliente HCI: índice construido una vez y reutilizado por frame de UI.
pub fn filas_con_indice(p: &Proyecto, indice: &Indice, desde: i64, hasta: i64) -> Vec<Fila> {
    let mut filas = vec![];
    for pista in &p.pistas {
        for clip in indice.viewport_clips(p, pista.id, desde, hasta) {
            filas.push(Fila {
                id: clip.id,
                hash: hash_fila(clip),
                x: clip.inicio / crate::modelo::TICKS_POR_SEGUNDO,
                ancho: (clip.duracion / crate::modelo::TICKS_POR_SEGUNDO).max(1),
            });
        }
    }
    filas.sort_by_key(|f| f.id);
    filas
}

/// Diff incremental entre dos estados de filas ordenadas por id.
pub fn diff(antes: &[Fila], despues: &[Fila]) -> Vec<Cambio> {
    let mapa_antes: HashMap<u64, &Fila> = antes.iter().map(|f| (f.id, f)).collect();
    let mapa_despues: HashMap<u64, &Fila> = despues.iter().map(|f| (f.id, f)).collect();
    let mut cambios = vec![];
    for fila in antes {
        if !mapa_despues.contains_key(&fila.id) {
            cambios.push(Cambio::Borrar(fila.id));
        }
    }
    for fila in despues {
        match mapa_antes.get(&fila.id) {
            None => cambios.push(Cambio::Insertar(fila.clone())),
            Some(anterior) if *anterior != fila => cambios.push(Cambio::Actualizar(fila.clone())),
            _ => {}
        }
    }
    cambios
}

/// Aplica el diff; el resultado queda ordenado por id, igual que `despues`.
pub fn aplicar(antes: &[Fila], cambios: &[Cambio]) -> Vec<Fila> {
    let mut mapa: HashMap<u64, Fila> = antes.iter().map(|f| (f.id, f.clone())).collect();
    for cambio in cambios {
        match cambio {
            Cambio::Insertar(fila) | Cambio::Actualizar(fila) => {
                mapa.insert(fila.id, fila.clone());
            }
            Cambio::Borrar(id) => {
                mapa.remove(id);
            }
        }
    }
    let mut salida: Vec<Fila> = mapa.into_values().collect();
    salida.sort_by_key(|f| f.id);
    salida
}
