//! Harness de certificación GPU: ver `certificacion_gpu`.
//! Uso: edit-gpu-cert [--ancho N] [--alto N] [--cuadros N]
//!      [--banda N] [--calentamiento N]
//!      (por defecto 3840x2160, 180 cuadros medidos + 10 de
//!      calentamiento; certificar 4K60 exige >=120 medidos)
//! Imprime el informe JSON. Exit 0 si el informe se produjo
//! (incluido NOT_MEASURED con causa); 2 si NO_CUMPLE medido.
use douno_linear_render::certificacion_gpu::{OpcionesCert, ejecutar};

fn main() {
    let mut opciones = OpcionesCert::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut valor = || {
            args.next()
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or_else(|| {
                    eprintln!("valor inválido para {arg}");
                    std::process::exit(64);
                })
        };
        match arg.as_str() {
            "--ancho" => opciones.ancho = valor(),
            "--alto" => opciones.alto = valor(),
            "--cuadros" => opciones.cuadros = valor(),
            "--banda" => opciones.banda_filas = valor(),
            "--calentamiento" => opciones.calentamiento = valor(),
            "--help" | "-h" => {
                println!(
                    "edit-gpu-cert [--ancho N] [--alto N] [--cuadros N] [--banda N] [--calentamiento N]"
                );
                return;
            }
            otro => {
                eprintln!("argumento desconocido: {otro}");
                std::process::exit(64);
            }
        }
    }
    let informe = ejecutar(opciones);
    println!(
        "{}",
        serde_json::to_string_pretty(&informe).expect("informe serializable")
    );
    if informe["veredicto"] == "NO_CUMPLE" {
        std::process::exit(2);
    }
}
