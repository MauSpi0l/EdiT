//! Material de cámara desde la superficie del motor: MP4 H.264+AAC
//! sintético (generado con FFmpeg, testsrc2+sine 64×64 1 s) se
//! importa/analiza con el motor propio, sin FFmpeg y sin excepción
//! declarada. Fuera de tabla, abstención con motivo.

use douno_media_io::motor::{
    Motor, Operacion, Solicitud, audio_estereo48, audio_mono48, decidir, gris5, probe_nativo,
    video_rgb,
};
use std::path::PathBuf;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/camara-sintetica.mp4")
}

#[test]
fn camara_mp4_todo_nativo_sin_excepcion() {
    let mp4 = fixture();
    for op in Operacion::TODAS {
        let d = decidir(op, &mp4, Solicitud::Auto).unwrap();
        assert_eq!(d.motor, Motor::Nativo, "{op:?}: {}", d.motivo);
        assert!(!d.excepcion, "{op:?} no debe ser excepción");
        let solo = decidir(op, &mp4, Solicitud::Solo(Motor::Nativo)).unwrap();
        assert_eq!(solo.motor, Motor::Nativo);
    }
    let probe = probe_nativo(&mp4).unwrap();
    assert!(!probe.solo_cabecera);
    assert_eq!(probe.ancho, Some(64));
    assert_eq!(probe.alto, Some(64));
    assert!(probe.tiene_video && probe.tiene_audio);

    let gris = gris5(&mp4, Solicitud::Solo(Motor::Nativo)).unwrap();
    assert_eq!(gris.len() % (96 * 54), 0);
    assert!(!gris.is_empty());

    let mono = audio_mono48(&mp4, Solicitud::Solo(Motor::Nativo)).unwrap();
    assert!((44_000..=52_000).contains(&mono.len()), "{}", mono.len());
    let pico = mono.iter().fold(0f32, |a, v| a.max(v.abs()));
    assert!(pico > 0.05 && pico < 0.5, "pico {pico}");

    let (estereo, decision) = audio_estereo48(&mp4, Solicitud::Auto).unwrap();
    assert_eq!(decision.motor, Motor::Nativo);
    assert!(!estereo.is_empty());

    let (rgb, decision) = video_rgb(&mp4, Solicitud::Auto, 32, 32, 5).unwrap();
    assert_eq!(decision.motor, Motor::Nativo);
    assert_eq!(rgb.len() % (32 * 32 * 3), 0);
    assert!(!rgb.is_empty());
}

#[test]
fn fuera_de_tabla_se_abstiene_con_motivo() {
    let dir = std::env::temp_dir().join(format!("camara-fake-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fake = dir.join("no-es-camara.mp4");
    std::fs::write(&fake, b"esto no es un contenedor de camara").unwrap();
    let err = decidir(Operacion::Gris5, &fake, Solicitud::Solo(Motor::Nativo)).unwrap_err();
    assert!(!err.motivo.is_empty());
    let auto = decidir(Operacion::Gris5, &fake, Solicitud::Auto).unwrap();
    assert_eq!(auto.motor, Motor::Ffmpeg);
    assert!(
        auto.excepcion,
        "fuera de tabla solo como excepción declarada"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn vfr_y_color_por_autoridad() {
    // Fixture: 1 s a 30 fps + 1 s a 10 fps (VFR real), BT.709 tv
    // declarado por FFmpeg en colr/SPS. Antes: muestreo CFR supuesto
    // y RGB con matriz 601 fija.
    let mp4 = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/camara-vfr709.mp4");
    let info = douno_media_io::camara::inspeccionar(&mp4).unwrap();
    assert!(info.vfr, "VFR detectado por PTS: {info:?}");
    assert!(info.color.contains("BT.709"), "autoridad: {}", info.color);
    assert!(
        (1.9 * 48000.0) as u64 <= info.duracion_muestras
            && info.duracion_muestras <= (2.1 * 48000.0) as u64,
        "duración {} muestras",
        info.duracion_muestras
    );
    // Gris a 5 fps sobre 2 s VFR: 10 cuadros por instante PTS.
    let gris = gris5(&mp4, Solicitud::Solo(Motor::Nativo)).unwrap();
    assert_eq!(gris.len(), 10 * 96 * 54);
    let n = douno_media_io::camara::contar_cuadros_decodificados(&mp4).unwrap();
    assert_eq!(n, 40, "30+10 cuadros");
}
