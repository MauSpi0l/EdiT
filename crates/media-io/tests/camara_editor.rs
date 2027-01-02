//! Material de cámara desde la superficie del motor: MP4 H.264+AAC
//! sintético generado en la propia prueba con el codificador
//! propio (sin fixtures binarios en el repo) se importa/analiza
//! con el motor propio, sin FFmpeg y sin excepción declarada.
//! Fuera de tabla, abstención con motivo.

use douno_media_io::motor::{
    Motor, Operacion, Solicitud, audio_estereo48, audio_mono48, decidir, gris5, probe_nativo,
    video_rgb,
};
use std::path::PathBuf;

fn dir_prueba(nombre: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("camara-{nombre}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn cuadro_yuv(ancho: usize, alto: usize, n: usize) -> Vec<u8> {
    let mut yuv = vec![128u8; ancho * alto * 3 / 2];
    for y in 0..alto {
        for x in 0..ancho {
            yuv[y * ancho + x] = ((x * 255 / ancho + y * 128 / alto + n * 16) % 256) as u8;
        }
    }
    yuv
}

/// MP4 H.264+AAC 64×64, 5 fps, 1 s, seno 440 Hz: el mismo perfil
/// que el fixture binario anterior, generado con el encoder propio.
fn fixture() -> PathBuf {
    let mp4 = dir_prueba("sintetica").join("camara-sintetica.mp4");
    let mut cod =
        douno_media_io::distribucion::CodificadorDistribucion::crear(64, 64, 5, 1).unwrap();
    for n in 0..5 {
        cod.cuadro(&cuadro_yuv(64, 64, n)).unwrap();
    }
    let pcm: Vec<i16> = (0..48_000)
        .map(|i| {
            (0.25 * 32767.0 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / 48_000.0).sin())
                as i16
        })
        .collect();
    cod.finalizar(&mp4, &pcm, 1).unwrap();
    mp4
}

/// MP4 H.264 128×72 VFR real (30 cuadros a 1/30 s + 10 a 1/10 s)
/// con color BT.709 señalizado por el encoder propio: muestras con
/// duración variable escritas con el muxer propio, sin binarios.
fn fixture_vfr() -> PathBuf {
    use craft_media::isobmff::{
        AvcConfig, Brand, CodecConfig, FourCc, Mp4Writer, SampleEntry, TrackConfig, WriteSample,
        WriterOptions,
    };
    use craft_video::h264::{Encoder, EncoderConfig, PacketFormat, Preset, RateControl, YuvFrame};
    let mp4 = dir_prueba("vfr709").join("camara-vfr709.mp4");
    let mut cfg = EncoderConfig::new(128, 72, 30, 1);
    cfg.preset = Preset::Balanced;
    cfg.rate = RateControl::Crf(20.0);
    cfg.bframes = 0;
    cfg.keyint = 60;
    cfg.format = PacketFormat::LengthPrefixed;
    cfg.writer = "EdiT".into();
    let mut enc = Encoder::new(cfg).unwrap();
    let avcc = enc.avcc();
    let mut paquetes = Vec::new();
    for n in 0..40 {
        let yuv = cuadro_yuv(128, 72, n);
        let (y, resto) = yuv.split_at(128 * 72);
        let (u, v) = resto.split_at(128 * 72 / 4);
        paquetes.extend(
            enc.encode(
                &YuvFrame { y, u, v, y_stride: 128, uv_stride: 64 },
                n as i64,
            )
            .unwrap(),
        );
    }
    paquetes.extend(enc.flush());
    assert_eq!(paquetes.len(), 40);
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&mp4)
        .unwrap();
    let mut wr = Mp4Writer::new(f, WriterOptions::new(Brand::Mp4)).unwrap();
    let avc = AvcConfig::parse(&avcc).unwrap();
    // Timescale 3000: 100 ticks = 1/30 s; la segunda mitad dura 300.
    let vcfg = TrackConfig::new(
        SampleEntry::video(FourCc(*b"avc1"), CodecConfig::Avc(avc), 128, 72),
        3000,
    );
    let vt = wr.add_track(vcfg).unwrap();
    for (i, p) in paquetes.iter().enumerate() {
        wr.write_sample(
            vt,
            WriteSample {
                data: &p.data,
                duration: if i < 30 { 100 } else { 300 },
                composition_offset: 0,
                is_sync: p.keyframe,
            },
        )
        .unwrap();
    }
    wr.finish_faststart().unwrap();
    mp4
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
    // Material generado: 1 s a 30 fps + 1 s a 10 fps (VFR real),
    // BT.709 señalizado por el encoder propio. Antes: muestreo CFR
    // supuesto y RGB con matriz 601 fija.
    let mp4 = fixture_vfr();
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
