//! Reconocimiento universal de códecs/contenedores del motor propio.
//!
//! Gate de corpus real: generar material con FFmpeg (2 s, 25 fps =
//! 50 cuadros, tono estéreo 48 kHz = 96 000 muestras) y correr
//! `EDit_CODECS_DIR=/tmp/codecs-corpus cargo test -p douno-media-io
//! --test codecs_universal -- --ignored --nocapture`.
//! La referencia FFmpeg de cada archivo está en la tabla de abajo;
//! lo que no mida conforme sale de la tabla de `camara` con motivo.

use douno_media_io::camara;
use std::path::{Path, PathBuf};

/// (archivo, contenedor, códec vídeo, cuadros, códec audio, muestras48)
/// Cuadros/muestras = referencia ffprobe/ffmpeg del corpus 2026-12-28.
/// Muestras 96 768 = cuantización de trama MP2/AC-3 (1536) que
/// FFmpeg también entrega; 97 920 = padding MP3-en-AVI de FFmpeg;
/// 97 280 = AAC-en-TS según FFmpeg. Se acepta ±1 trama de códec.
type Caso = (
    &'static str,
    &'static str,
    Option<&'static str>,
    usize,
    Option<&'static str>,
    usize,
);
const CORPUS: &[Caso] = &[
    (
        "avi_h264_mp3.avi",
        "avi",
        Some("H264"),
        50,
        Some("Mp3"),
        97_920,
    ),
    (
        "avi_mjpeg_pcm.avi",
        "avi",
        Some("Mjpeg"),
        50,
        Some("Pcm"),
        96_000,
    ),
    (
        "ts_h264_aac.ts",
        "mpegts",
        Some("H264"),
        50,
        Some("Aac"),
        97_280,
    ),
    (
        "ts_mpeg2_mp2.ts",
        "mpegts",
        Some("Mpeg2Video"),
        50,
        Some("Mp2"),
        96_768,
    ),
    (
        "ps_mpeg2_mp2.mpg",
        "mpegps",
        Some("Mpeg2Video"),
        50,
        Some("Mp2"),
        96_768,
    ),
    (
        "ts_h264_ac3.ts",
        "mpegts",
        Some("H264"),
        50,
        Some("Ac3"),
        96_768,
    ),
    (
        "webm_vp9_opus.webm",
        "webm",
        Some("Vp9"),
        50,
        Some("Opus"),
        96_000,
    ),
    (
        "webm_vp8_vorbis.webm",
        "webm",
        Some("Vp8"),
        50,
        Some("Vorbis"),
        96_000,
    ),
    (
        "webm_av1_opus.webm",
        "webm",
        Some("Av1"),
        50,
        Some("Opus"),
        96_000,
    ),
    (
        "mkv_vp9_opus.mkv",
        "mkv",
        Some("Vp9"),
        50,
        Some("Opus"),
        96_000,
    ),
    (
        "mkv_ffv1intra_flac.mkv",
        "mkv",
        Some("Ffv1"),
        50,
        Some("Flac"),
        96_000,
    ),
    (
        "mkv_h264_vorbis.mkv",
        "mkv",
        Some("H264"),
        50,
        Some("Vorbis"),
        96_000,
    ),
    (
        "mp4_av1_aac.mp4",
        "mp4",
        Some("Av1"),
        50,
        Some("Aac"),
        96_000,
    ),
    (
        "mp4_h264_flac.mp4",
        "mp4",
        Some("H264"),
        50,
        Some("Flac"),
        96_000,
    ),
    (
        "mov_mjpeg_pcm.mov",
        "mov",
        Some("Mjpeg"),
        50,
        Some("Pcm"),
        96_000,
    ),
    (
        "mov_dnxhd_pcm.mov",
        "mov",
        Some("Dnxhd"),
        50,
        Some("Pcm"),
        96_000,
    ),
    (
        "mxf_dnxhd_pcm.mxf",
        "mxf",
        Some("Dnxhd"),
        50,
        Some("Pcm"),
        96_000,
    ),
    (
        "mxf_mpeg2_pcm.mxf",
        "mxf",
        Some("Mpeg2Video"),
        50,
        Some("Pcm"),
        96_000,
    ),
    ("ogg_opus.opus", "ogg", None, 0, Some("Opus"), 96_000),
    ("ogg_vorbis.ogg", "ogg", None, 0, Some("Vorbis"), 96_000),
    ("ogg_flac.oga", "ogg", None, 0, Some("Flac"), 96_000),
    // Audio suelto (sin contenedor de cámara): solo audio48 por sniff.
    ("tone.mp3", "", None, 0, None, 96_000),
    ("tone.mp2", "", None, 0, None, 96_768),
    ("tone.ac3", "", None, 0, None, 96_768),
    ("tone.eac3", "", None, 0, None, 96_768),
    ("tone.flac", "", None, 0, None, 96_000),
    ("tone.wav", "", None, 0, None, 96_000),
    ("tone_aac.m4a", "mp4", None, 0, Some("Aac"), 96_000),
    ("tone_alac.m4a", "mp4", None, 0, Some("Alac"), 96_000),
];

fn medir(
    path: &Path,
) -> (
    String,
    Option<String>,
    usize,
    Option<String>,
    usize,
    u64,
    usize,
) {
    match camara::inspeccionar(path) {
        Ok(info) => {
            let cuadros = if info.codec_video.is_some() {
                camara::contar_cuadros_decodificados(path).unwrap_or(usize::MAX)
            } else {
                0
            };
            let audio = camara::audio48(path)
                .map(|c| c.first().map(|c| c.len()).unwrap_or(0))
                .unwrap_or(usize::MAX);
            let gris = if info.codec_video.is_some() {
                camara::gris5(path).map(|g| g.len()).unwrap_or(usize::MAX)
            } else {
                0
            };
            (
                info.contenedor.to_string(),
                info.codec_video,
                cuadros,
                info.codec_audio,
                audio,
                info.duracion_muestras,
                gris,
            )
        }
        Err(_) => {
            let audio = camara::audio48(path)
                .map(|c| c.first().map(|c| c.len()).unwrap_or(0))
                .unwrap_or(usize::MAX);
            (String::new(), None, 0, None, audio, 0, 0)
        }
    }
}

#[test]
#[ignore = "gate de corpus FFmpeg: EDit_CODECS_DIR=<dir>"]
fn corpus_ffmpeg_conforme() {
    let dir = std::env::var("EDit_CODECS_DIR").expect("EDit_CODECS_DIR");
    let mut fallos = Vec::new();
    for &(nombre, contenedor, video, cuadros_ref, audio, muestras_ref) in CORPUS {
        let path = PathBuf::from(&dir).join(nombre);
        assert!(path.exists(), "falta {nombre} en el corpus");
        let (cont, vcodec, cuadros, acodec, muestras, duracion, gris) = medir(&path);
        println!(
            "{nombre}: cont={cont} video={vcodec:?} cuadros={cuadros}/{cuadros_ref} \
             audio={acodec:?} muestras48={muestras}/{muestras_ref} duracion={duracion}"
        );
        let mut ok = cont == contenedor
            && vcodec.as_deref() == video
            && acodec.as_deref() == audio
            && cuadros == cuadros_ref
            // gris5: 2 s a 5 fps = 10 cuadros 96×54.
            && (video.is_none() || gris == 10 * 96 * 54);
        // Audio: exacto o dentro de una trama de códec (≤1536) de la
        // referencia FFmpeg; nunca por debajo de lo presentado (96000)
        // salvo recorte exacto a lo presentado.
        ok &= muestras == muestras_ref
            || (muestras >= 96_000 && muestras.abs_diff(muestras_ref) <= 1536);
        if !ok {
            fallos.push(nombre);
        }
    }
    assert!(fallos.is_empty(), "fuera de conformidad: {fallos:?}");

    // FFV1 intra con Golomb-Rice (coder default de FFmpeg): fuera de la tabla
    // medida; capacidad abstiene con el motivo exacto y el audio
    // FLAC del mismo archivo sigue decodificando.
    let golomb = PathBuf::from(&dir).join("mkv_ffv1golombintra_flac.mkv");
    if golomb.exists() {
        use douno_media_io::motor::Operacion;
        let err = camara::capacidad(Operacion::Gris5, &golomb).unwrap_err();
        println!("ffv1 golomb abstención: {err}");
        assert!(err.contains("Golomb"), "{err}");
        assert_eq!(camara::audio48(&golomb).unwrap()[0].len(), 96_000);
    }
    // FFV1 inter (range coder, GOP abierto): abstención declarada.
    let inter = PathBuf::from(&dir).join("mkv_ffv1rc_flac.mkv");
    if inter.exists() {
        use douno_media_io::motor::Operacion;
        let err = camara::capacidad(Operacion::Gris5, &inter).unwrap_err();
        println!("ffv1 inter abstención: {err}");
        assert!(err.contains("inter"), "{err}");
    }
}

/// El formato se elige por contenido: un WebM renombrado a .mp4 y un
/// FLAC renombrado a .mp3 se reconocen igual.
#[test]
#[ignore = "gate de corpus FFmpeg: EDit_CODECS_DIR=<dir>"]
fn sniff_por_contenido_no_extension() {
    let dir = std::env::var("EDit_CODECS_DIR").expect("EDit_CODECS_DIR");
    let tmp = std::env::temp_dir().join("edit-codecs-sniff");
    std::fs::create_dir_all(&tmp).unwrap();
    let falso_mp4 = tmp.join("disfraz.mp4");
    std::fs::copy(PathBuf::from(&dir).join("webm_vp9_opus.webm"), &falso_mp4).unwrap();
    let info = camara::inspeccionar(&falso_mp4).unwrap();
    assert_eq!(info.contenedor, "webm");
    assert_eq!(
        camara::contar_cuadros_decodificados(&falso_mp4).unwrap(),
        50
    );

    let falso_mp3 = tmp.join("disfraz.mp3");
    std::fs::copy(PathBuf::from(&dir).join("tone.flac"), &falso_mp3).unwrap();
    let audio = camara::audio48(&falso_mp3).unwrap();
    assert_eq!(audio[0].len(), 96_000);

    let falso_wav = tmp.join("disfraz.wav");
    std::fs::copy(PathBuf::from(&dir).join("avi_h264_mp3.avi"), &falso_wav).unwrap();
    let info = camara::inspeccionar(&falso_wav).unwrap();
    assert_eq!(info.contenedor, "avi");
    assert_eq!(
        camara::contar_cuadros_decodificados(&falso_wav).unwrap(),
        50
    );
}
