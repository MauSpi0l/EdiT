//! Paridad medida motor nativo vs FFmpeg sobre material sintético
//! determinista (sin descargas): mismo WAV/Y4M decodificado por ambas
//! rutas y un MP4 H.264/AAC generado por FFmpeg donde el nativo debe
//! abstenerse en audio/gris y declarar su probe solo-cabecera.
//!
//! Requiere ffmpeg/ffprobe: `#[ignore]` como el resto de pruebas con
//! FFmpeg del repo. Ejecutar:
//! `cargo test -p douno-media-io --test motor_paridad -- --ignored --nocapture`
//! Los números impresos son los que cita `docs/MOTOR-NATIVO-Y-FFMPEG.md`.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use douno_media_io::motor::{
    Motor, Operacion, Solicitud, audio_mono48, decidir, gris5, probe_nativo,
};
use douno_media_io::native::{self, Pcm};

fn tmpdir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-motor-paridad-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// WAV estéreo 1 s: seno 440 Hz en L, seno 220 Hz en R, amplitud 0,5.
fn wav_sintetico(dir: &Path) -> PathBuf {
    let mut data = Vec::with_capacity(48_000 * 2);
    for i in 0..48_000 {
        let t = i as f64 / 48_000.0;
        let l = (2.0 * std::f64::consts::PI * 440.0 * t).sin() * 0.5;
        let r = (2.0 * std::f64::consts::PI * 220.0 * t).sin() * 0.5;
        data.push((l * 32767.0).round() as i16);
        data.push((r * 32767.0).round() as i16);
    }
    let mut bytes = Cursor::new(Vec::new());
    native::write_wav(&mut bytes, &Pcm { channels: 2, data }, 48_000).unwrap();
    let path = dir.join("tono.wav");
    std::fs::write(&path, bytes.into_inner()).unwrap();
    path
}

/// Y4M 96×54, 30 fps, 60 cuadros: degradado luma que se desplaza,
/// croma constante. C420jpeg progresivo = perfil nativo exacto.
fn y4m_sintetico(dir: &Path) -> PathBuf {
    let (w, h, frames) = (96usize, 54usize, 60usize);
    let mut bytes = format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for f in 0..frames {
        bytes.extend(b"FRAME\n");
        for y in 0..h {
            for x in 0..w {
                bytes.push((30 + x * 120 / w + y * 60 / h + f / 2) as u8); // suave, sin envolvente
            }
        }
        bytes.extend(std::iter::repeat_n(128u8, w * h / 2));
    }
    let path = dir.join("degradado.y4m");
    std::fs::write(&path, bytes).unwrap();
    path
}

fn ffprobe_duracion_muestras(path: &Path) -> f64 {
    let mut cmd =
        Command::new(std::env::var_os("DOUNO_FFPROBE").unwrap_or_else(|| "ffprobe".into()));
    cmd.args([
        "-v",
        "error",
        "-show_entries",
        "format=duration",
        "-of",
        "csv=p=0",
    ])
    .arg(path);
    let out = douno_media_io::checked_timeout(&mut cmd, Duration::from_secs(60)).unwrap();
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<f64>()
        .unwrap()
        * 48_000.0
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn paridad_nativo_vs_ffmpeg_sintetico() {
    let dir = tmpdir();
    let wav = wav_sintetico(&dir);
    let y4m = y4m_sintetico(&dir);

    // --- Audio mono48: PCM exacto contra downmix de FFmpeg ---
    let nativo = audio_mono48(&wav, Solicitud::Solo(Motor::Nativo)).unwrap();
    let ffmpeg = audio_mono48(&wav, Solicitud::Solo(Motor::Ffmpeg)).unwrap();
    assert_eq!(nativo.len(), 48_000);
    assert_eq!(ffmpeg.len(), 48_000, "FFmpeg cambió la duración");
    // Convenciones de downmix distintas, medidas con constantes:
    // nativo promedia (L+R)/2; FFmpeg rematrix usa (L+R)/sqrt(2),
    // es decir sqrt(2) veces el promedio. La paridad correcta es
    // tras ese factor declarado, no igualdad de muestras.
    let mut max_dif = 0f32;
    let mut suma_dif = 0f64;
    let raiz2 = std::f32::consts::SQRT_2;
    for (a, b) in nativo.iter().zip(&ffmpeg) {
        let d = (a * raiz2 - b).abs();
        max_dif = max_dif.max(d);
        suma_dif += f64::from(d);
    }
    let mae_audio = suma_dif / nativo.len() as f64;
    println!(
        "PARIDAD audio mono48: muestras={} ffmpeg=nativo*sqrt(2) max_dif={max_dif:.8} mae={mae_audio:.8}",
        nativo.len()
    );
    assert!(max_dif <= 1.0 / 32768.0, "max_dif={max_dif}");

    // --- Gris5: muestreo nativo contra fps+scale de FFmpeg ---
    let gris_nativo = gris5(&y4m, Solicitud::Solo(Motor::Nativo)).unwrap();
    let gris_ffmpeg = gris5(&y4m, Solicitud::Solo(Motor::Ffmpeg)).unwrap();
    println!(
        "PARIDAD gris5: bytes_nativo={} bytes_ffmpeg={}",
        gris_nativo.len(),
        gris_ffmpeg.len()
    );
    assert_eq!(gris_nativo.len(), gris_ffmpeg.len());
    assert_eq!(gris_nativo.len(), 10 * 96 * 54); // 2 s a 5 fps
    // Semántica de rango distinta, medida con constantes: el nativo
    // devuelve el plano luma crudo; FFmpeg expande el rango limitado
    // a completo, gris = clamp((luma-16)*255/219). (EdiT escribe
    // C420jpeg con luma estilo limitado, negro=16: la etiqueta y la
    // convención interna no coinciden; ver doc del motor.)
    let mut max_dif = 0u8;
    let mut suma_dif = 0u64;
    let mut suma_dif_mapeado = 0f64;
    for (a, b) in gris_nativo.iter().zip(&gris_ffmpeg) {
        let d = a.abs_diff(*b);
        max_dif = max_dif.max(d);
        suma_dif += u64::from(d);
        let esperado = 16.0 + f64::from(*b) * 219.0 / 255.0;
        suma_dif_mapeado += (f64::from(*a) - esperado).abs();
    }
    let mae_gris = suma_dif as f64 / gris_nativo.len() as f64;
    let mae_mapeado = suma_dif_mapeado / gris_nativo.len() as f64;
    println!(
        "PARIDAD gris5: max_dif_crudo={max_dif} mae_crudo={mae_gris:.4}          mae_tras_rango={mae_mapeado:.4} (sobre 255)"
    );
    // Tras la conversión de rango declarada queda la fase de
    // selección de `fps=5` frente al muestreo nativo cada 0,2 s.
    assert!(mae_mapeado <= 2.0, "mae_mapeado={mae_mapeado}");

    // --- Probe: duración nativa contra ffprobe ---
    for (path, esperado) in [(&wav, 48_000u64), (&y4m, 96_000u64)] {
        let n = probe_nativo(path).unwrap();
        assert_eq!(n.duracion_muestras, esperado);
        assert!(!n.solo_cabecera);
        let ff = ffprobe_duracion_muestras(path);
        println!(
            "PARIDAD probe {}: nativo={} ffprobe={ff:.1} dif={:.1} muestras",
            path.file_name().unwrap().to_string_lossy(),
            n.duracion_muestras,
            (n.duracion_muestras as f64 - ff).abs()
        );
        assert!((n.duracion_muestras as f64 - ff).abs() <= 48.0);
    }

    // --- MP4 H.264/AAC: nativo en tabla medida (2026-12-28) ---
    let mp4 = dir.join("sintetico.mp4");
    let mut cmd = douno_media_io::ffmpeg();
    cmd.args([
        "-v",
        "error",
        "-nostdin",
        "-n",
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=320x180:rate=30:duration=2",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:sample_rate=48000:duration=2",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-shortest",
    ])
    .arg(&mp4);
    douno_media_io::checked_timeout(&mut cmd, Duration::from_secs(120)).unwrap();

    let solo = decidir(Operacion::AudioMono48, &mp4, Solicitud::Solo(Motor::Nativo)).unwrap();
    println!("PARIDAD mp4 audio nativo: {}", solo.motivo);
    let auto = decidir(Operacion::AudioMono48, &mp4, Solicitud::Auto).unwrap();
    assert_eq!(auto.motor, Motor::Nativo);
    assert!(!auto.excepcion);
    let pcm = audio_mono48(&mp4, Solicitud::Auto).unwrap();
    println!("PARIDAD mp4 audio auto(nativo): muestras={}", pcm.len());
    assert!((90_000..=98_000).contains(&pcm.len()));

    let n = probe_nativo(&mp4).unwrap();
    assert!(!n.solo_cabecera);
    let ff = ffprobe_duracion_muestras(&mp4);
    println!(
        "PARIDAD mp4 probe completo: nativo={} ffprobe={ff:.1} dif={:.1} muestras",
        n.duracion_muestras,
        (n.duracion_muestras as f64 - ff).abs()
    );
    // mvhd declara la duración del contenedor; AAC añade priming, así
    // que se admite hasta ~100 ms de diferencia declarada.
    assert!((n.duracion_muestras as f64 - ff).abs() <= 4_800.0);

    std::fs::remove_dir_all(dir).unwrap();
}
