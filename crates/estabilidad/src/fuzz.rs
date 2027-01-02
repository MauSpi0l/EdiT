//! Fuzz de formatos determinista: mutaciones con semilla sobre corpus válido;
//! el parser debe responder Ok/Err tipado, jamás entrar en pánico.
use crate::Resultado;
use crate::rng::Rng;
use std::panic::{AssertUnwindSafe, catch_unwind};

pub fn mutar(rng: &mut Rng, datos: &[u8]) -> Vec<u8> {
    let mut salida = datos.to_vec();
    let rondas = 1 + rng.below(8);
    for _ in 0..rondas {
        if salida.is_empty() {
            salida.push(rng.next_u64() as u8);
            continue;
        }
        match rng.below(5) {
            0 => {
                let i = rng.below(salida.len());
                salida[i] ^= 1 << rng.below(8);
            }
            1 => {
                let i = rng.below(salida.len());
                salida[i] = rng.next_u64() as u8;
            }
            2 => {
                let corte = rng.below(salida.len() + 1);
                salida.truncate(corte);
            }
            3 => {
                let i = rng.below(salida.len());
                let b = rng.next_u64() as u8;
                salida.insert(i, b);
            }
            _ => {
                let i = rng.below(salida.len());
                salida.remove(i);
            }
        }
    }
    salida
}

#[derive(Clone, Debug, Default)]
pub struct InformeFuzz {
    pub iteraciones: usize,
    pub ok: usize,
    pub errores: usize,
    pub panicos: usize,
}

pub fn campana<F>(semilla: u64, corpus: &[Vec<u8>], iteraciones: usize, f: F) -> InformeFuzz
where
    F: Fn(&[u8]) -> Resultado<()>,
{
    let mut rng = Rng::new(semilla);
    let mut informe = InformeFuzz {
        iteraciones,
        ..Default::default()
    };
    for _ in 0..iteraciones {
        let base = &corpus[rng.below(corpus.len())];
        let mutado = mutar(&mut rng, base);
        match catch_unwind(AssertUnwindSafe(|| f(&mutado))) {
            Ok(Ok(())) => informe.ok += 1,
            Ok(Err(_)) => informe.errores += 1,
            Err(_) => informe.panicos += 1,
        }
    }
    informe
}
