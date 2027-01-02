//! Harness de preparación fase6: imprime el registro de puertas
//! de certificación con su estado honesto. Sin hardware ni
//! insumos todas son NOT_MEASURED con el insumo exacto y el
//! comando que las certifica en la máquina objetivo.
//!
//! Uso: fase6-cert [--exigir]
//! Exit 0 si el informe se produjo; con --exigir, exit 2 si
//! queda alguna puerta NOT_MEASURED (fail-closed para CI de
//! certificación en la máquina física).

fn main() {
    let exigir = std::env::args().any(|a| a == "--exigir");
    let informe = douno_estabilidad::fase6::informe_sin_hardware();
    println!(
        "{}",
        serde_json::to_string_pretty(&informe).expect("informe serializable")
    );
    let pendientes = informe["resumen"]["not_measured"].as_u64().unwrap_or(0);
    if exigir && pendientes > 0 {
        eprintln!("FALLO CERRADO: fase6 incompleta en este entorno ({pendientes} NOT_MEASURED)");
        std::process::exit(2);
    }
}
