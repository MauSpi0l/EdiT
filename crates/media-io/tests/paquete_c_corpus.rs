//! Paquete C: conformidad medida A10-A13 contra referencia FFmpeg.
//! Gate: `EDit_PC_DIR=/tmp/pc-corpus cargo test -p douno-media-io
//! --test paquete_c_corpus -- --ignored --nocapture`.
//! Corpus (2 s salvo ProRes/DV 1 s, tono 440 Hz): FFV1 inter/Golomb,
//! ProRes 0-5, DV, DTS, TrueHD, PCM24-en-MOV, AAC/AC-3 5.1.

use douno_media_io::camara;
use douno_media_io::motor::Operacion;
use std::path::PathBuf;

#[test]
#[ignore = "gate de corpus FFmpeg paquete C: EDit_PC_DIR=<dir>"]
fn sonda_paquete_c() {
    let dir = PathBuf::from(std::env::var("EDit_PC_DIR").expect("EDit_PC_DIR"));
    let mut nombres: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .filter(|n| !n.ends_with(".md5") && !n.ends_with(".txt") && !n.ends_with(".planos"))
        .collect();
    nombres.sort();
    for nombre in nombres {
        let path = dir.join(&nombre);
        if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) == 0 {
            println!("{nombre}: vacío (codificador de referencia no disponible)");
            continue;
        }
        let info = camara::inspeccionar(&path);
        let cap_v = camara::capacidad(Operacion::Gris5, &path);
        let cap_a = camara::capacidad(Operacion::AudioEstereo48, &path);
        let cuadros = camara::contar_cuadros_decodificados(&path);
        let hashes = camara::hash_cuadros_decodificados(&path)
            .map(|hs| {
                hs.iter()
                    .map(|h| format!("{h:016x}"))
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_else(|e| format!("ERR {e}"));
        let audio = camara::audio48(&path)
            .map(|c| {
                format!(
                    "{} canales × {} muestras, pico {:.4}",
                    c.len(),
                    c.first().map(|x| x.len()).unwrap_or(0),
                    c.iter()
                        .flat_map(|x| x.iter())
                        .fold(0.0f32, |a, v| a.max(v.abs()))
                )
            })
            .unwrap_or_else(|e| format!("ERR {e}"));
        let geo = camara::geometria_planos(&path);
        if let Ok(dir_dump) = std::env::var("EDit_PC_DUMP") {
            if let Ok(planos) = camara::primer_cuadro_planos(&path) {
                let mut bytes = Vec::new();
                for plano in &planos {
                    for v in plano {
                        bytes.extend(v.to_le_bytes());
                    }
                }
                let _ = std::fs::write(
                    std::path::Path::new(&dir_dump).join(format!("{nombre}.planos")),
                    bytes,
                );
            }
        }
        println!(
            "{nombre}: info={info:?}\n  cap_video={cap_v:?}\n  cap_audio={cap_a:?}\n  cuadros={cuadros:?} planos={geo:?}\n  hashes={hashes}\n  audio={audio}"
        );
    }
}
