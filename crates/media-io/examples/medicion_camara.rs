//! Medición: inspeccionar+gris5 sobre material de cámara reportando
//! RSS pico (VmHWM) para evidenciar memoria acotada por rangos.
fn main() {
    let path = std::env::args().nth(1).expect("ruta");
    let p = std::path::Path::new(&path);
    let info = douno_media_io::camara::inspeccionar(p).unwrap();
    let gris = douno_media_io::camara::gris5(p).unwrap();
    let hwm = std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find(|l| l.starts_with("VmHWM"))
        .unwrap_or("")
        .to_string();
    println!("{info:?} gris={} {hwm}", gris.len());
}
