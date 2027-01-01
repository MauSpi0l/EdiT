//! Consumidor real de `Project.params`: los parámetros que la
//! shell/IA journalan (color/audio/motion/vfx/export/subtítulos/
//! timeline) cambian píxeles y muestras de verdad en preview,
//! render y entrega con recibo/QC; lo no consumible abstiene
//! nombrado en el recibo, nunca se ignora en silencio.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, ParamValue, Project, Rational, SCHEMA, Track,
    TrackKind,
};
use douno_export::{
    aplicar_preview_rgb8, consumir_params, entregar_desde_params, render_con_params,
};
use douno_media_io::native::{self, Pcm, Y4m};

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-consumidor-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn wav_constante(path: &Path, valor: i16, muestras: usize) {
    let mut buf = Cursor::new(Vec::new());
    native::write_wav(
        &mut buf,
        &Pcm {
            channels: 2,
            data: vec![valor; muestras * 2],
        },
        muestras,
    )
    .unwrap();
    std::fs::write(path, buf.into_inner()).unwrap();
}

/// 128x72@30, 60 cuadros (2 s): video Y4M gris medio, música
/// constante y voz constante en pista de audio.
fn proyecto(dir: &Path, params: BTreeMap<String, ParamValue>) -> Project {
    let (w, h, frames) = (128usize, 72usize, 60usize);
    let mut bytes = format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for _ in 0..frames {
        bytes.extend(b"FRAME\n");
        bytes.extend(vec![100u8; w * h]);
        bytes.extend(vec![128u8; w * h / 4]);
        bytes.extend(vec![128u8; w * h / 4]);
    }
    let video = dir.join("clip.y4m");
    std::fs::write(&video, bytes).unwrap();
    let music = dir.join("musica.wav");
    wav_constante(&music, 4000, 96_000);
    let voz = dir.join("voz.wav");
    wav_constante(&voz, 8000, 96_000);
    let mapa = |has_audio: bool| ClipMap {
        schema: SCHEMA,
        hash: String::new(),
        analyzer: "consumidor".into(),
        duration: 96_000,
        motion: vec![],
        scene_candidates: vec![],
        voice_candidates: vec![],
        has_audio,
    };
    Project {
        schema: SCHEMA,
        seed: 7,
        tone: "prueba".into(),
        profile: OutputProfile {
            width: w as u32,
            height: h as u32,
            fps: Rational { num: 30, den: 1 },
        },
        music,
        music_map: MusicMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "consumidor".into(),
            sample_rate: 48_000,
            duration: 96_000,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![
            Asset {
                id: "video".into(),
                path: video,
                map: mapa(false),
            },
            Asset {
                id: "voz".into(),
                path: voz,
                map: mapa(true),
            },
        ],
        tracks: vec![
            Track {
                id: 1,
                kind: TrackKind::Video,
                clips: vec![Clip {
                    id: 101,
                    asset_id: "video".into(),
                    start_frame: 0,
                    frames: 60,
                    source_start: 0,
                    locked: false,
                }],
            },
            Track {
                id: 2,
                kind: TrackKind::Audio,
                clips: vec![Clip {
                    id: 201,
                    asset_id: "voz".into(),
                    start_frame: 0,
                    frames: 60,
                    source_start: 0,
                    locked: false,
                }],
            },
        ],
        commands: vec![],
        notes: vec![],
        params,
    }
}

fn num(v: f64) -> ParamValue {
    ParamValue::Num { v }
}
fn txt(v: &str) -> ParamValue {
    ParamValue::Text { v: v.into() }
}
fn params(pares: &[(&str, ParamValue)]) -> BTreeMap<String, ParamValue> {
    pares
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

fn luma_media(path: &Path) -> f64 {
    let mut y4m = Y4m::open(path).unwrap();
    let mut frame = Vec::new();
    y4m.frame_at(0, &mut frame).unwrap();
    let n = y4m.width * y4m.height;
    frame[..n].iter().map(|v| f64::from(*v)).sum::<f64>() / n as f64
}

fn rms_wav(path: &Path) -> f64 {
    let pcm = native::read_wav(path).unwrap();
    let suma: f64 = pcm.data.iter().map(|v| f64::from(*v).powi(2)).sum();
    (suma / pcm.data.len() as f64).sqrt()
}

#[test]
fn recibo_aplica_y_abstiene_nombrado() {
    let dir = tmpdir("recibo");
    let p = proyecto(
        &dir,
        params(&[
            ("color|proyecto|exposicion", num(1.0)),
            ("color|proyecto|temperatura", num(3200.0)),
            ("audio|clip:201|gain_db", num(-6.0)),
            ("mezcla|bus:reverb|gain_db", num(3.0)),
            ("motion|proyecto|opacidad", num(0.5)),
            ("vfx|clip:101|fx:grano", num(0.4)),
            ("3d|proyecto|obj:esfera", txt("mesh")),
            ("export|proyecto|preset", txt("web-1080")),
            ("intent|proyecto|meta", txt("fiesta calida")),
        ]),
    );
    let consumo = consumir_params(&p);
    let aplicados = consumo.recibo.aplicados.join("\n");
    let abstenciones = consumo.recibo.abstenciones.join("\n");
    for esperado in [
        "color|proyecto|exposicion",
        "audio|clip:201|gain_db",
        "motion|proyecto|opacidad",
        "vfx|clip:101|fx:grano",
        "export|proyecto|preset",
    ] {
        assert!(
            aplicados.contains(esperado),
            "falta {esperado}: {aplicados}"
        );
    }
    for esperado in [
        "color|proyecto|temperatura",
        "mezcla|bus:reverb|gain_db",
        "3d|proyecto|obj:esfera",
    ] {
        assert!(
            abstenciones.contains(esperado),
            "falta abstención {esperado}: {abstenciones}"
        );
    }
    assert_eq!(consumo.recibo.otros_params, 1, "intent no es render");
    assert_eq!(
        consumo.preset.map(|p| p.nombre()),
        Some("mp4_distribucion"),
        "alias web-1080 mapeado declarado"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn color_opacidad_y_mute_cambian_pixeles_y_muestras() {
    let dir = tmpdir("pixeles");
    // Base sin params.
    let base = proyecto(&dir, BTreeMap::new());
    let out_base = dir.join("base.y4m");
    let (_, recibo) = render_con_params(&base, &out_base, false).unwrap();
    assert!(recibo.aplicados.is_empty());
    let luma_base = luma_media(&out_base);
    let rms_base = rms_wav(&out_base.with_extension("wav"));

    // Exposición +1 EV: la luma sube de verdad.
    let p = proyecto(&dir, params(&[("color|proyecto|exposicion", num(1.0))]));
    let out = dir.join("ev.y4m");
    render_con_params(&p, &out, false).unwrap();
    assert!(
        luma_media(&out) > luma_base + 10.0,
        "EV+1 debe aclarar: base {luma_base} ev {}",
        luma_media(&out)
    );

    // Opacidad 0.5: la luma baja hacia negro limitado (16).
    let p = proyecto(&dir, params(&[("motion|proyecto|opacidad", num(0.5))]));
    let out = dir.join("opacidad.y4m");
    render_con_params(&p, &out, false).unwrap();
    let esperado = 16.0 + (luma_base - 16.0) * 0.5;
    assert!(
        (luma_media(&out) - esperado).abs() < 2.0,
        "opacidad 0.5: esperado ~{esperado}, real {}",
        luma_media(&out)
    );

    // Mute de la pista de voz: queda solo música atenuada.
    let p = proyecto(
        &dir,
        params(&[("audio|track:2|mute", ParamValue::Bool { v: true })]),
    );
    let out = dir.join("mute.y4m");
    render_con_params(&p, &out, false).unwrap();
    let rms_mute = rms_wav(&out.with_extension("wav"));
    assert!(
        rms_mute < rms_base * 0.6,
        "mute de voz debe bajar el RMS: base {rms_base} mute {rms_mute}"
    );

    // Preview RGB8 con el mismo grade+opacidad.
    let p = proyecto(
        &dir,
        params(&[
            ("color|proyecto|exposicion", num(1.0)),
            ("motion|proyecto|opacidad", num(0.5)),
        ]),
    );
    let mut rgb = vec![100u8; 3 * 16];
    let recibo = aplicar_preview_rgb8(&p, &mut rgb, 0).unwrap();
    assert_eq!(recibo.aplicados.len(), 2);
    assert_ne!(rgb[0], 100, "preview debe reflejar grade+opacidad");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn entrega_ex_out_con_recibo_qc_y_cues() {
    let dir = tmpdir("entrega");
    let p = proyecto(
        &dir,
        params(&[
            ("color|clip:101|exposicion", num(0.5)),
            ("audio|proyecto|lufs", num(-30.0)),
            ("export|proyecto|preset", txt("master_y4m_wav")),
            ("subtitulos|cue:c1|start", num(0.0)),
            ("subtitulos|cue:c1|frames", num(30.0)),
            ("subtitulos|cue:c1|text", txt("Hola")),
        ]),
    );
    let out = dir.join("entrega.y4m");
    let (informe, recibo, recibo_path) = entregar_desde_params(&p, &out, None, None, 3).unwrap();
    assert_eq!(informe.qc.cuadros, 60);
    assert!(out.is_file());
    assert!(recibo_path.is_file(), "recibo junto a la salida");
    let documento: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&recibo_path).unwrap()).unwrap();
    assert_eq!(documento["entrega"]["preset"], "master_y4m_wav");
    assert_eq!(documento["entrega"]["revision"], 3);
    assert_eq!(documento["qc"]["cuadros"], 60);
    assert!(
        documento["consumo_params"]["aplicados"]
            .as_array()
            .unwrap()
            .len()
            >= 5,
        "{documento}"
    );
    assert!(recibo.abstenciones.is_empty(), "{:?}", recibo.abstenciones);
    // Sidecar de subtítulos del cue consumido.
    assert!(out.with_extension("srt").is_file());
    // Segunda entrega a la misma salida: abstiene, no sobrescribe.
    assert!(entregar_desde_params(&p, &out, None, None, 3).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}
