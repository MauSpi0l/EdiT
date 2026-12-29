use douno_core::*;
pub fn analyze(bytes: &[u8]) -> (Vec<Motion>, Vec<u64>) {
    let mut prev: Option<&[u8]> = None;
    let mut motion = vec![];
    let mut scenes = vec![];
    for (i, f) in bytes.chunks_exact(96 * 54).enumerate() {
        let bright = f.iter().map(|v| *v as u64).sum::<u64>() as f32 / (f.len() as f32 * 255.);
        let d = prev
            .map(|p| {
                p.iter()
                    .zip(f)
                    .map(|(a, b)| a.abs_diff(*b) as u64)
                    .sum::<u64>() as f32
                    / (f.len() as f32 * 255.)
            })
            .unwrap_or(0.);
        let sample = i as u64 * SR / 5;
        if d > 0.35 {
            scenes.push(sample);
        }
        motion.push(Motion {
            sample,
            difference: d,
            brightness: bright,
        });
        prev = Some(f);
    }
    (motion, scenes)
}

/// Flujo óptico Lucas-Kanade entre dos cuadros de luminancia FP32, desde el
/// núcleo compartido (`douno-nucleos::video`) y con la caché de movimiento
/// por contenido: si otro consumidor ya calculó este par de cuadros con el
/// mismo radio, se comparte el mismo campo sin recalcular ni copiar.
pub fn flujo_entre_cuadros(
    previo: &douno_nucleos::video::Plano,
    actual: &douno_nucleos::video::Plano,
    radio: usize,
    cache: &douno_nucleos::cache::CacheMovimiento,
) -> std::sync::Arc<Vec<douno_nucleos::video::VectorMovimiento>> {
    let clave = douno_nucleos::cache::clave_movimiento(previo, actual, radio);
    cache.obtener_o_calcular(clave, || {
        douno_nucleos::video::lucas_kanade(previo, actual, radio)
    })
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use douno_nucleos::video::{Plano, muestra_bicubica};

    #[test]
    fn flujo_compartido_por_contenido() {
        let base = Plano::nuevo(
            48,
            32,
            (0..48 * 32)
                .map(|i| {
                    let (x, y) = ((i % 48) as f32, (i / 48) as f32);
                    0.5 + 0.3 * (x * 0.35).sin() * (y * 0.29).cos()
                })
                .collect(),
        )
        .unwrap();
        let mut actual = Plano::ceros(48, 32);
        for y in 0..32 {
            for x in 0..48 {
                actual.datos[y * 48 + x] = muestra_bicubica(&base, x as f32 - 1.0, y as f32);
            }
        }
        let cache = douno_nucleos::cache::CacheCompartida::nueva(4);
        let uno = flujo_entre_cuadros(&base, &actual, 4, &cache);
        let dos = flujo_entre_cuadros(&base, &actual, 4, &cache);
        assert!(std::sync::Arc::ptr_eq(&uno, &dos));
        let dx = uno.iter().map(|v| v.dx).sum::<f32>() / uno.len() as f32;
        assert!((dx - 1.0).abs() < 0.35, "dx medio {dx}");
    }
}
