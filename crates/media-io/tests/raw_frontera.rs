//! Paquete 3 en el motor de medios: RAW foto reconocido y
//! decodificado en el editor (probe/gris/RGB), RAW de cine
//! reconocido con abstención que nombra el SDK propietario.

use douno_media_io::motor::{self, Operacion, Solicitud};
use douno_media_io::reconocimiento::{self, Familia};
use std::path::PathBuf;

fn dir(nombre: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("edit-media-raw-{nombre}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn raw_foto_en_el_motor_y_raw_de_cine_abstiene_nombrando_sdk() {
    let d = dir("motor");
    let dng = d.join("foto.dng");
    std::fs::write(&dng, douno_raw_frontera::fixture_dng_sintetico(64, 48)).unwrap();

    // Reconocimiento universal: foto RAW decodificable en el editor.
    let info = reconocimiento::reconocer(&dng).unwrap();
    assert_eq!(info.familia, Familia::Imagen);
    assert_eq!(info.formato_corto, "dng");
    assert!(info.todo_decodificable(), "{}", info.descripcion_editor());
    assert!(info.descripcion_editor().contains("RAW de foto"));

    // Motor nativo: probe, gris y RGB sin salir del editor.
    let probe = motor::probe_nativo(&dng).unwrap();
    assert_eq!(probe.formato, "dng");
    assert_eq!((probe.ancho, probe.alto), (Some(64), Some(48)));
    let decision = motor::decidir(Operacion::VideoRgb, &dng, Solicitud::Auto).unwrap();
    assert_eq!(decision.motor, motor::Motor::Nativo);
    assert!(!decision.excepcion, "{}", decision.motivo);
    assert!(decision.motivo.contains("demosaic"), "{}", decision.motivo);
    let gris = motor::gris5(&dng, Solicitud::Solo(motor::Motor::Nativo)).unwrap();
    assert_eq!(gris.len(), 96 * 54);
    // Sin sonido: se nombra, no se inventa pista.
    let e = motor::decidir(
        Operacion::AudioMono48,
        &dng,
        Solicitud::Solo(motor::Motor::Nativo),
    )
    .unwrap_err();
    assert!(e.motivo.contains("foto RAW no lleva sonido"), "{e}");

    // RAW de cine: reconocido, probe de cabecera y abstención SDK.
    let braw = d.join("clip.braw");
    let mut bytes = Vec::new();
    bytes.extend(8u32.to_be_bytes());
    bytes.extend(b"wide");
    bytes.extend(0u32.to_be_bytes());
    bytes.extend(b"mdat");
    bytes.extend([0u8; 64]);
    bytes.extend(b"bmdf");
    std::fs::write(&braw, bytes).unwrap();
    let info = reconocimiento::reconocer(&braw).unwrap();
    assert_eq!(info.familia, Familia::Video);
    assert_eq!(info.formato_corto, "braw");
    assert!(!info.todo_decodificable());
    assert!(
        info.descripcion_editor().contains("EDIT_BRAW_SDK_DIR"),
        "{}",
        info.descripcion_editor()
    );
    let probe = motor::probe_nativo(&braw).unwrap();
    assert_eq!(probe.formato, "braw");
    assert!(probe.solo_cabecera);
    let e = motor::decidir(
        Operacion::Gris5,
        &braw,
        Solicitud::Solo(motor::Motor::Nativo),
    )
    .unwrap_err();
    assert!(e.motivo.contains("Blackmagic"), "{e}");
    assert!(e.motivo.contains("EDIT_BRAW_SDK_DIR"), "{e}");
    let _ = std::fs::remove_dir_all(&d);
}
