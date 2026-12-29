//! QC externo (ignorado, requiere FFmpeg) de los formatos
//! propios: ffprobe/ffmpeg leen el MP4 máster (`raw ` RGB24 +
//! `sowt` PCM16) y el PNG stored, y los píxeles/muestras
//! decodificados por FFmpeg son exactos contra lo muxado.
//! Ejecutar: `cargo test -p douno-export --test
//! motor_formatos_paridad -- --ignored --nocapture`.

use douno_export::formatos::{InfoAudioMp4, InfoVideoMp4, MuxerMp4, escribir_png, parsear_mp4};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

fn dir() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let p = std::env::temp_dir().join(format!(
        "edit-formatos-paridad-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&p).unwrap();
    p
}

fn ffprobe_json(path: &PathBuf) -> serde_json::Value {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_streams",
            "-show_format",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "ffprobe: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
#[ignore = "QC externo con FFmpeg: ejecutar aparte con --ignored"]
fn mp4_y_png_propios_legibles_por_ffmpeg_exactos() {
    let dir = dir();
    let (w, h, cuadros) = (64usize, 36usize, 60usize);
    let rgb_de = |i: usize| -> Vec<u8> {
        (0..w * h * 3)
            .map(|j| ((i * 31 + j * 7) % 256) as u8)
            .collect()
    };
    let pcm: Vec<i16> = (0..96_000 * 2)
        .map(|i| ((i * 13) % 24_000) as i16 - 12_000)
        .collect();
    let mp4 = dir.join("master.mp4");
    let mut mux = MuxerMp4::crear(
        &mp4,
        Some(InfoVideoMp4 {
            ancho: w as u32,
            alto: h as u32,
            fps_num: 30,
            fps_den: 1,
        }),
        Some(InfoAudioMp4 {
            canales: 2,
            sample_rate: 48_000,
        }),
    )
    .unwrap();
    for i in 0..cuadros {
        mux.escribir_cuadro_rgb(&rgb_de(i)).unwrap();
    }
    mux.escribir_audio(&pcm).unwrap();
    assert_eq!(mux.finalizar().unwrap(), (60, 96_000));
    let propio = parsear_mp4(&mp4).unwrap();
    println!("parser propio: {propio:?}");

    let probe = ffprobe_json(&mp4);
    println!("ffprobe: {}", serde_json::to_string_pretty(&probe).unwrap());
    let streams = probe["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 2);
    let video = streams.iter().find(|s| s["codec_type"] == "video").unwrap();
    let audio = streams.iter().find(|s| s["codec_type"] == "audio").unwrap();
    assert_eq!(video["codec_name"], "rawvideo", "{video}");
    assert_eq!(video["width"], w);
    assert_eq!(video["height"], h);
    assert_eq!(video["nb_frames"], "60", "{video}");
    assert_eq!(audio["codec_name"], "pcm_s16le", "{audio}");
    assert_eq!(audio["sample_rate"], "48000");
    assert_eq!(audio["channels"], 2);

    // FFmpeg decodifica el vídeo: bytes RGB exactos cuadro a cuadro.
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&mp4)
        .args(["-map", "0:v", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "ffmpeg vídeo: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let esperado: Vec<u8> = (0..cuadros).flat_map(rgb_de).collect();
    assert_eq!(out.stdout, esperado, "vídeo raw exacto tras FFmpeg");
    // Y el audio PCM exacto.
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&mp4)
        .args(["-map", "0:a", "-f", "s16le", "-"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "ffmpeg audio: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let esperado: Vec<u8> = pcm.iter().flat_map(|v| v.to_le_bytes()).collect();
    assert_eq!(out.stdout, esperado, "audio sowt exacto tras FFmpeg");

    // PNG propio: FFmpeg lo decodifica a los mismos píxeles.
    let png = dir.join("cuadro.png");
    let rgb = rgb_de(7);
    let mut f = fs::File::create(&png).unwrap();
    escribir_png(&mut f, &rgb, w as u32, h as u32).unwrap();
    drop(f);
    let probe = ffprobe_json(&png);
    assert_eq!(probe["streams"][0]["codec_name"], "png", "{probe}");
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&png)
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(out.stdout, rgb, "PNG exacto tras FFmpeg");
    let _ = fs::remove_dir_all(&dir);
}
