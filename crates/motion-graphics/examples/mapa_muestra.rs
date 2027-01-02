//! Muestra del anuncio de mapa: renderiza cuadros clave a PPM en el
//! directorio dado (archivo de prueba; no entra al repo ni a GitHub).
//! Uso: cargo run -p douno-motion-graphics --example mapa_muestra -- DIR [DESTINO]
use douno_motion_graphics::mapa::{huella, muestrear, MapaMotion};
use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = args.get(1).map(String::as_str).unwrap_or("/tmp/mapa-muestra");
    let mut params = MapaMotion::default();
    if let Some(destino) = args.get(2) {
        params.destino = destino.clone();
    }
    let (escena, informe) = params.generar().expect("escena válida");
    std::fs::create_dir_all(dir).unwrap();
    let (w, h) = (360usize, 640usize);
    let mut cuadros: Vec<u64> = vec![20];
    cuadros.extend(informe.cortes.iter().map(|c| c + 18));
    cuadros.push(params.duracion - 5);
    for (i, &f) in cuadros.iter().enumerate() {
        let buf = muestrear(&escena, f, w, h);
        let ruta = format!("{dir}/mapa-{i:02}-cuadro{f}.ppm");
        let mut archivo = std::fs::File::create(&ruta).unwrap();
        write!(archivo, "P6\n{w} {h}\n255\n").unwrap();
        archivo.write_all(&buf).unwrap();
        println!("{ruta} huella={}", huella(&buf));
    }
    println!(
        "informe: capas={} cortes={:?} beat={:.2} error_ritmo_max={:.1}ms contraste={:.2} duracion={:.1}s",
        informe.capas,
        informe.cortes,
        informe.cuadros_por_beat,
        informe.error_ritmo_max_ms,
        informe.contraste_texto,
        informe.duracion_s
    );
}
