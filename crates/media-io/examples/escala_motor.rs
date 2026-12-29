//! Banco de escalabilidad 1×/10× del motor nativo (sin FFmpeg).
//!
//! Material sintético determinista: Y4M 320×180@30 + WAV PCM16
//! estéreo 48 kHz, 2 s (1×) y 20 s (10×), más un Y4M 1280×720 de
//! 2 s para el coste por píxel de `gris`. Cada medición corre en su
//! propio proceso para que el pico RSS (`VmHWM`) sea de esa operación
//! y no acumulado de las anteriores.
//!
//! Uso:
//!   escala_motor generar <dir>
//!   escala_motor <op> <escala> <dir>   op: probe|audio|gris|gris720
//!                                      (+ variantes -stream en flujo)
//!
//! Imprime una línea: op, escala, mejor tiempo de 3 repeticiones,
//! tamaño de salida, checksum (equivalencia entre rutas), pico RSS
//! del proceso, modelo de buffers de la ruta y DPM. DPM aquí es
//! honesto y trivial: la operación completa pide 1 decisión humana
//! (elegir motor/salida, `auto` decide el resto), así que
//! DPM = 1 / minutos de material y cae 10× al escalar 10×.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use douno_media_io::motor::{self, Solicitud};
use douno_media_io::native::{self, Pcm};

const SEGUNDOS_1X: u64 = 2;

fn ruta(dir: &Path, nombre: &str) -> PathBuf {
    dir.join(nombre)
}

fn generar_y4m(path: &Path, w: usize, h: usize, segundos: u64) {
    let frames = segundos * 30;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    writeln!(f, "YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg").unwrap();
    let mut frame = vec![0u8; w * h * 3 / 2];
    for i in 0..frames {
        // Patrón determinista que varía por fotograma y posición:
        // el checksum distingue rutas que muestrean mal.
        for (j, b) in frame.iter_mut().enumerate() {
            *b = ((j * 31 + i as usize * 17) % 251) as u8;
        }
        f.write_all(b"FRAME\n").unwrap();
        f.write_all(&frame).unwrap();
    }
    f.flush().unwrap();
}

fn generar_wav(path: &Path, segundos: u64) {
    let muestras = (segundos * 48_000) as usize;
    let data: Vec<i16> = (0..muestras * 2)
        .map(|i| (((i * 37) % 40_001) as i32 - 20_000) as i16)
        .collect();
    let pcm = Pcm { channels: 2, data };
    let mut f = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    native::write_wav(&mut f, &pcm, muestras).unwrap();
    f.flush().unwrap();
}

fn generar(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    for escala in [1u64, 10] {
        generar_y4m(
            &ruta(dir, &format!("video-{escala}x.y4m")),
            320,
            180,
            SEGUNDOS_1X * escala,
        );
        generar_wav(
            &ruta(dir, &format!("audio-{escala}x.wav")),
            SEGUNDOS_1X * escala,
        );
    }
    generar_y4m(&ruta(dir, "video-720p.y4m"), 1280, 720, SEGUNDOS_1X);
}

fn pico_rss_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmHWM:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(0)
}

fn checksum_bytes(semilla: u64, datos: &[u8]) -> u64 {
    datos.iter().fold(semilla, |a, &b| {
        a.wrapping_mul(1_000_003).wrapping_add(u64::from(b))
    })
}

fn checksum_f32(semilla: u64, datos: &[f32]) -> u64 {
    datos.iter().fold(semilla, |a, v| {
        a.wrapping_mul(1_000_003)
            .wrapping_add(u64::from(v.to_bits()))
    })
}

/// Ejecuta la operación una vez: (bytes/muestras de salida, checksum,
/// modelo de buffer pico en bytes de la ruta, sin contar la salida
/// cuando la API la devuelve entera — eso se declara aparte).
fn ejecutar(op: &str, escala: u64, dir: &Path) -> (u64, u64, u64) {
    let video = ruta(dir, &format!("video-{escala}x.y4m"));
    let audio = ruta(dir, &format!("audio-{escala}x.wav"));
    match op {
        "probe" => {
            let p = motor::probe_nativo(&video).unwrap();
            let a = motor::probe_nativo(&audio).unwrap();
            // Índice de offsets: 8 B/fotograma; WAV: solo cabecera.
            let modelo = p.cuadros.unwrap_or(0) as u64 * 8;
            (
                p.duracion_muestras + a.duracion_muestras,
                p.cuadros.unwrap_or(0) as u64,
                modelo,
            )
        }
        "audio" => {
            let v = motor::audio_mono48(&audio, Solicitud::Solo(motor::Motor::Nativo)).unwrap();
            // Salida entera en RAM: 4 B/muestra, crece con la duración.
            (v.len() as u64, checksum_f32(0, &v), v.len() as u64 * 4)
        }
        "audio-stream" => {
            let (mut n, mut suma) = (0u64, 0u64);
            native::wav_mono48_streaming(&audio, &mut |bloque| {
                n += bloque.len() as u64;
                suma = checksum_f32(suma, bloque);
                Ok(())
            })
            .unwrap();
            // Buffer acotado: un bloque de 4096 muestras f32.
            (n, suma, 4096 * 4)
        }
        "gris" | "gris720" => {
            let path = if op == "gris720" {
                ruta(dir, "video-720p.y4m")
            } else {
                video
            };
            let v = motor::gris5(&path, Solicitud::Solo(motor::Motor::Nativo)).unwrap();
            let (w, h) = if op == "gris720" {
                (1280u64, 720u64)
            } else {
                (320, 180)
            };
            // Salida entera (5184 B por fotograma a 5 fps) + una
            // fila fuente; el fotograma completo ya no reside.
            let _ = h;
            (v.len() as u64, checksum_bytes(0, &v), v.len() as u64 + w)
        }
        "gris-stream" | "gris720-stream" => {
            let path = if op == "gris720-stream" {
                ruta(dir, "video-720p.y4m")
            } else {
                video
            };
            let (mut n, mut suma) = (0u64, 0u64);
            native::gray_streaming(&path, &mut |fotograma| {
                n += fotograma.len() as u64;
                suma = checksum_bytes(suma, fotograma);
                Ok(())
            })
            .unwrap();
            let w = if op == "gris720-stream" { 1280u64 } else { 320 };
            // Buffer acotado: una fila fuente + salida 96x54.
            (n, suma, w + 96 * 54)
        }
        otro => panic!("op desconocida {otro}"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = PathBuf::from(args.get(3).or(args.get(2)).expect("falta <dir>"));
    if args[1] == "generar" {
        generar(&dir);
        println!("fixtures en {}", dir.display());
        return;
    }
    let op = &args[1];
    let escala: u64 = args[2].parse().expect("escala 1 o 10");
    let mut mejor_ms = f64::INFINITY;
    let mut resultado = (0, 0, 0);
    for _ in 0..3 {
        let inicio = Instant::now();
        resultado = ejecutar(op, escala, &dir);
        mejor_ms = mejor_ms.min(inicio.elapsed().as_secs_f64() * 1000.0);
    }
    let minutos = (SEGUNDOS_1X * escala) as f64 / 60.0;
    println!(
        "{op} {escala}x tiempo_ms={mejor_ms:.2} salida={} checksum={} pico_rss_kib={} buffer_modelo_b={} dpm={:.2}",
        resultado.0,
        resultado.1,
        pico_rss_kib(),
        resultado.2,
        1.0 / minutos
    );
}
