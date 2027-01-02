//! Banco reproducible del IR: `cargo run -p douno-performance --example banco_ir -- 1920 1080 30`
//! Mide solo EdiT; Premiere/DaVinci/consumo/GPU quedan NOT_MEASURED.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let ancho: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1920);
    let alto: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1080);
    let iteraciones: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(30);
    match douno_performance::ir_optimizacion::banco(ancho, alto, iteraciones) {
        Ok(informe) => println!(
            "{}",
            serde_json::to_string_pretty(&informe).expect("serializar informe")
        ),
        Err(e) => {
            eprintln!("banco IR: {e}");
            std::process::exit(1);
        }
    }
}
