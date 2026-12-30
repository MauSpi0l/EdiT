//! CLI del paquete 3: manifiesto del corpus, fuzz largo y banco
//! p95/p99+RSS con gate de regresión >10%.
//!
//! ```text
//! cargo run --release --locked -p douno-media-io --example banco_p95 -- manifiesto
//! cargo run --release --locked -p douno-media-io --example banco_p95 -- fuzz 5000
//! cargo run --release --locked -p douno-media-io --example banco_p95 -- banco --reps 30 --salida banco.json [--base banco-anterior.json]
//! ```
//! Sale con código 1 si hay pánicos/errores sin nombre o regresión.

use douno_media_io::fuzz_bancos::{bancos_json, correr_bancos, correr_fuzz, manifiesto_json, regresiones};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let modo = args.first().map(String::as_str).unwrap_or("banco");
    match modo {
        "manifiesto" => println!("{}", manifiesto_json()),
        "fuzz" => {
            let mutaciones: usize = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(1000);
            let informe = correr_fuzz(mutaciones, 3);
            println!("{}", serde_json::to_string_pretty(&informe.a_json()).unwrap());
            if !(informe.bytes.limpio() && informe.archivo.limpio()) {
                eprintln!("GATE G2 ROJO: pánicos o errores sin nombre (ver hallazgos)");
                std::process::exit(1);
            }
        }
        "banco" => {
            let mut reps = 30usize;
            let mut salida: Option<String> = None;
            let mut base: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--reps" => { reps = args.get(i + 1).and_then(|a| a.parse().ok()).unwrap_or(30); i += 2; }
                    "--salida" => { salida = args.get(i + 1).cloned(); i += 2; }
                    "--base" => { base = args.get(i + 1).cloned(); i += 2; }
                    otro => { eprintln!("argumento desconocido: {otro}"); std::process::exit(2); }
                }
            }
            let json = bancos_json(&correr_bancos(reps));
            let texto = serde_json::to_string_pretty(&json).unwrap();
            match &salida {
                Some(ruta) => std::fs::write(ruta, &texto).expect("escribir banco JSON"),
                None => println!("{texto}"),
            }
            for r in json["resultados"].as_array().unwrap() {
                eprintln!(
                    "{}: mediana {} ns, p95 {} ns, p99 {} ns, RSS pico {} KiB",
                    r["nombre"].as_str().unwrap_or("?"),
                    r["mediana_ns"], r["p95_ns"], r["p99_ns"], r["rss_pico_kib"]
                );
            }
            if let Some(ruta_base) = base {
                let base_json: serde_json::Value = serde_json::from_str(
                    &std::fs::read_to_string(&ruta_base).expect("leer banco base"),
                )
                .expect("banco base JSON válido");
                let regresiones = regresiones(&base_json, &json);
                if !regresiones.is_empty() {
                    for r in &regresiones {
                        eprintln!("GATE G4 ROJO: {r}");
                    }
                    std::process::exit(1);
                }
                eprintln!("gate G4 verde: sin regresión >10% contra {ruta_base}");
            }
        }
        otro => {
            eprintln!("modo desconocido: {otro} (manifiesto|fuzz|banco)");
            std::process::exit(2);
        }
    }
}
