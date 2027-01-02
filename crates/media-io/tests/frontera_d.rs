//! Paquete D: conformidad de frontera con fixture real generado
//! fuera del repo (FFmpeg prores_ks 4444 con alfa mitad transparente
//! / mitad opaco; origen yuva444p16le para que el alfa codificado
//! sea 0/65535 exacto, medido 2026-12-30 también con alpha_bits=8).
//! Gate por entorno, como el corpus del paquete C:
//! `EDIT_FIXTURE_AP4H=/ruta/ap4h.mov cargo test -p douno-media-io
//! --test frontera_d`. Sin la variable no se afirma nada.
use douno_media_io::camara;
use std::path::PathBuf;

fn fixture() -> Option<PathBuf> {
    std::env::var_os("EDIT_FIXTURE_AP4H").map(PathBuf::from)
}

#[test]
fn prores4444_alfa_preservado() {
    let Some(path) = fixture() else { return };
    let info = camara::inspeccionar(&path).unwrap();
    assert!(info.tiene_alfa, "ap4h declara alfa: {info:?}");
    let geo = camara::geometria_planos(&path).unwrap();
    assert_eq!(geo.len(), 4, "Y/Cb/Cr/alfa: {geo:?}");
    let (w, h, bits, alfa) = camara::primer_cuadro_alfa(&path)
        .unwrap()
        .expect("plano alfa decodificado");
    assert_eq!((w, h), (64, 64));
    let max = (1u32 << bits) - 1;
    for fila in 0..h as usize {
        for col in 0..w as usize {
            let v = u32::from(alfa[fila * w as usize + col]);
            if col < 32 {
                assert_eq!(v, 0, "mitad transparente exacta");
            } else {
                assert_eq!(v, max, "mitad opaca exacta");
            }
        }
    }
    // Ruta RGBA: alfa recto 0 / 255 por mitad.
    let rgba = camara::video_rgba(&path, 64, 64, 25).unwrap();
    assert!(rgba.len() >= 64 * 64 * 4);
    assert_eq!(rgba[3], 0);
    assert_eq!(rgba[(63) * 4 + 3], 255);
    // Índice racional journalable del contenedor.
    let indice = camara::indice_presentacion(&path).unwrap();
    indice.validar().unwrap();
    assert_eq!(indice.entradas.len(), info.cuadros);
    assert!(indice.base_den > 0);
}

/// DTS/TrueHD reales (FFmpeg dca/truehd, solo como fixture de
/// reconocimiento): abstención nombrada con razón, nunca decode
/// fingido ni «Unknown». Gates: EDIT_FIXTURE_DTS / _TRUEHD.
#[test]
fn dts_truehd_abstencion_nombrada() {
    use douno_media_io::motor::Operacion;
    for (var, esperado) in [
        ("EDIT_FIXTURE_DTS", "DTS"),
        ("EDIT_FIXTURE_TRUEHD", "TrueHD"),
    ] {
        let Some(path) = std::env::var_os(var).map(PathBuf::from) else {
            continue;
        };
        let err = camara::capacidad(Operacion::AudioEstereo48, &path)
            .expect_err("la frontera abstiene");
        assert!(err.contains(esperado), "{var}: {err}");
        assert!(err.contains("abstención de frontera"), "{var}: {err}");
        assert!(camara::audio48(&path).is_err(), "{var}: sin decode fingido");
    }
}
