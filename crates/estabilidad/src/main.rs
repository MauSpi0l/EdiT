//! Binario de certificación del Paquete C: imprime el informe medido en JSON.
use douno_estabilidad::metricas;

#[global_allocator]
static CONTADOR: metricas::Contador = metricas::Contador;

fn main() {
    let informe = if std::env::args().any(|a| a == "bancos") {
        douno_estabilidad::bancos::ejecutar()
    } else {
        douno_estabilidad::informe_completo()
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&informe).expect("informe serializable")
    );
}
