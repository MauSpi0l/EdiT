//! Medición del flujo de un clic: tiempo de propuesta y DPM a escala
//! 1×/10×/100× sobre material sintético (doctrina §4.4). Ejecutar con:
//! `cargo run --release -p douno-corrientes --example escala`

use std::time::Instant;

use douno_corrientes::entrega::Destino;
use douno_corrientes::flujo::{Estado, proponer_todo, sintetico};
use douno_corrientes::geodesica::Pesos;

fn main() {
    for escala in [1u64, 10, 100] {
        let (referencia, material) = sintetico(escala);
        let inicio = Instant::now();
        let propuesta = proponer_todo(
            &referencia,
            &material,
            Destino::Horizontal,
            &Pesos::default(),
            &Estado::default(),
        )
        .expect("flujo sintético");
        let ms = inicio.elapsed().as_secs_f64() * 1000.0;
        println!(
            "escala {escala}× ({} min, {} candidatos): propuesta en {ms:.1} ms, {} cortes, {} transiciones DP, {} excepciones, DPM {:.3} frente a modelo manual {:.2}",
            escala,
            material.candidatos.len(),
            propuesta.geodesica.datos.cortes.len(),
            propuesta.geodesica.datos.transiciones,
            propuesta.excepciones.len(),
            propuesta.dpm.dpm,
            propuesta.dpm_manual_modelo.dpm
        );
        if escala == 1 {
            println!("\n{}", propuesta.resumen());
        }
    }
}
