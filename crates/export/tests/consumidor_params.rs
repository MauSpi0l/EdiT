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
    aplicar_preview_rgb8, consumir_params, entregar_cola_desde_params, entregar_desde_params,
    render_con_params,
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
            ("3d|proyecto|obj:esfera", txt("esfera")),
            ("export|proyecto|preset", txt("web-1080")),
            ("intent|proyecto|meta", txt("fiesta calida")),
        ]),
    );
    let consumo = consumir_params(&p);
    let aplicados = consumo.recibo.aplicados.join("\n");
    let abstenciones = consumo.recibo.abstenciones.join("\n");
    for esperado in [
        "color|proyecto|exposicion",
        "color|proyecto|temperatura",
        "mezcla|bus:reverb|gain_db",
        "audio|clip:201|gain_db",
        "motion|proyecto|opacidad",
        "vfx|clip:101|fx:grano",
        "export|proyecto|preset",
        "3d|proyecto|obj:esfera",
    ] {
        assert!(
            aplicados.contains(esperado),
            "falta {esperado}: {aplicados}"
        );
    }
    assert!(
        abstenciones.is_empty(),
        "sin abstenciones de capacidad: {abstenciones}"
    );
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

/// Media de croma (U, V) del primer cuadro Y4M producido.
fn croma_media(path: &Path) -> (f64, f64) {
    let mut y4m = Y4m::open(path).unwrap();
    let mut frame = Vec::new();
    y4m.frame_at(0, &mut frame).unwrap();
    let n = y4m.width * y4m.height;
    let u = &frame[n..n + n / 4];
    let v = &frame[n + n / 4..n + n / 2];
    (
        u.iter().map(|x| f64::from(*x)).sum::<f64>() / u.len() as f64,
        v.iter().map(|x| f64::from(*x)).sum::<f64>() / v.len() as f64,
    )
}

#[test]
fn temperatura_y_tint_bradford_cambian_pixeles() {
    let dir = tmpdir("temperatura");
    // Preview RGB8 neutro: 3200 K enfría (B>R), 10000 K calienta
    // (R>B), tint positivo quita verde frente a tint negativo.
    let neutro = |pares: &[(&str, ParamValue)]| {
        let p = proyecto(&dir, params(pares));
        let mut rgb = vec![128u8; 3 * 16];
        let recibo = aplicar_preview_rgb8(&p, &mut rgb, 0).unwrap();
        assert!(recibo.abstenciones.is_empty(), "{:?}", recibo.abstenciones);
        (rgb[0], rgb[1], rgb[2])
    };
    let (r, _, b) = neutro(&[("color|proyecto|temperatura", num(3200.0))]);
    assert!(b > r + 10, "3200 K debe enfriar el neutro: R{r} B{b}");
    let (r, _, b) = neutro(&[("color|proyecto|temperatura", num(10000.0))]);
    assert!(r > b + 5, "10000 K debe calentar el neutro: R{r} B{b}");
    let (_, g_pos, _) = neutro(&[
        ("color|proyecto|temperatura", num(6500.0)),
        ("color|proyecto|tint", num(100.0)),
    ]);
    let (_, g_neg, _) = neutro(&[
        ("color|proyecto|temperatura", num(6500.0)),
        ("color|proyecto|tint", num(-100.0)),
    ]);
    assert!(
        g_pos + 3 < g_neg,
        "tint +100 quita verde frente a -100: {g_pos} vs {g_neg}"
    );
    // Temperatura por clip: dentro del tramo cambia, fuera no.
    let p = proyecto(&dir, params(&[("color|clip:101|temperatura", num(3200.0))]));
    let mut rgb = vec![128u8; 3 * 16];
    aplicar_preview_rgb8(&p, &mut rgb, 0).unwrap();
    assert!(rgb[2] > rgb[0] + 10, "clip 3200 K enfría: {rgb:?}");
    let mut rgb = vec![128u8; 3 * 16];
    aplicar_preview_rgb8(&p, &mut rgb, 10_000).unwrap();
    assert_eq!(rgb[0], rgb[2], "fuera del tramo no se toca: {rgb:?}");

    // Render nativo: el neutro Y=100,U=V=128 con 3200 K sube U
    // (azul) y baja V (rojo) de verdad en el Y4M producido.
    let base = proyecto(&dir, BTreeMap::new());
    let out_base = dir.join("base.y4m");
    render_con_params(&base, &out_base, false).unwrap();
    let (u_base, v_base) = croma_media(&out_base);
    let p = proyecto(&dir, params(&[("color|proyecto|temperatura", num(3200.0))]));
    let out = dir.join("frio.y4m");
    let (_, recibo) = render_con_params(&p, &out, false).unwrap();
    assert!(recibo.abstenciones.is_empty(), "{:?}", recibo.abstenciones);
    let (u, v) = croma_media(&out);
    assert!(
        u > u_base + 5.0 && v < v_base - 5.0,
        "3200 K en render: U {u_base}->{u}, V {v_base}->{v}"
    );
    // Fuera de rango abstiene nombrado, no se aplica a medias.
    let p = proyecto(&dir, params(&[("color|proyecto|temperatura", num(500.0))]));
    let consumo = consumir_params(&p);
    assert!(
        consumo
            .recibo
            .abstenciones
            .iter()
            .any(|a| a.contains("temperatura")),
        "{:?}",
        consumo.recibo.abstenciones
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn resolucion_y_fps_de_salida_son_consumidor_real() {
    let dir = tmpdir("salida");
    // Entrega máster 64x36@25 desde perfil 128x72@30 (60 cuadros,
    // 2 s): geometría, cadencia y cuadros cambian; el audio no.
    let p = proyecto(
        &dir,
        params(&[
            ("export|proyecto|preset", txt("master_y4m_wav")),
            ("audio|proyecto|lufs", num(-30.0)),
            ("export|proyecto|resolucion", txt("64x36")),
            ("export|proyecto|fps", num(25.0)),
        ]),
    );
    let out = dir.join("entrega.y4m");
    let (informe, recibo, _) = entregar_desde_params(&p, &out, None, None, 1).unwrap();
    assert!(recibo.abstenciones.is_empty(), "{:?}", recibo.abstenciones);
    assert_eq!((informe.qc.ancho, informe.qc.alto), (64, 36));
    assert_eq!((informe.qc.fps_num, informe.qc.fps_den), (25, 1));
    assert_eq!(informe.qc.cuadros, 50, "2 s a 25 fps");
    assert_eq!(informe.qc.muestras, 96_000, "audio conservado");

    // Render 60 fps: el doble de cuadros, misma duración.
    let p = proyecto(&dir, params(&[("export|proyecto|fps", num(60.0))]));
    let out = dir.join("sesenta.y4m");
    let (informe, _) = render_con_params(&p, &out, false).unwrap();
    assert_eq!(informe.cuadros, 120);
    assert_eq!(informe.muestras, 96_000);
    let y4m = Y4m::open(&out).unwrap();
    assert_eq!((y4m.fps_num, y4m.fps_den), (60, 1));

    // NTSC 29.97 como num mapea a 30000/1001 en cabecera.
    let p = proyecto(&dir, params(&[("export|proyecto|fps", num(29.97))]));
    let out = dir.join("ntsc.y4m");
    let (informe, recibo) = render_con_params(&p, &out, false).unwrap();
    assert!(recibo.abstenciones.is_empty(), "{:?}", recibo.abstenciones);
    // 60 cuadros a 29.97 serían 2.002 s: la fuente de 2 s no cubre
    // el último periodo de salida y el guard lo recorta a 59,
    // declarado en el transform (no se inventa fuente).
    assert_eq!(informe.cuadros, 59);
    let y4m = Y4m::open(&out).unwrap();
    assert_eq!((y4m.fps_num, y4m.fps_den), (30000, 1001));

    // "36p" deriva el ancho por aspecto (128x72 -> 64x36) y
    // ancho explícito deriva el alto; draft reduce sobre lo pedido.
    let p = proyecto(&dir, params(&[("export|proyecto|resolucion", txt("36p"))]));
    let consumo = consumir_params(&p);
    assert_eq!(consumo.salida.geometria, Some((64, 36)));
    let p = proyecto(&dir, params(&[("export|proyecto|ancho", num(96.0))]));
    assert_eq!(consumir_params(&p).salida.geometria, Some((96, 54)));
    let p = proyecto(
        &dir,
        params(&[("export|proyecto|resolucion", txt("1280x720"))]),
    );
    let out = dir.join("draft.y4m");
    render_con_params(&p, &out, true).unwrap();
    let y4m = Y4m::open(&out).unwrap();
    assert_eq!((y4m.width, y4m.height), (640, 360), "draft sobre lo pedido");

    // Cadencia/resolución fuera de la tabla abstienen nombradas.
    let p = proyecto(
        &dir,
        params(&[
            ("export|proyecto|fps", num(48.0)),
            ("export|proyecto|resolucion", txt("enorme")),
        ]),
    );
    let consumo = consumir_params(&p);
    assert_eq!(consumo.recibo.abstenciones.len(), 1, "{:?}", consumo.recibo);
    assert_eq!(consumo.salida.fps.map(|f| (f.num, f.den)), Some((48, 1)));
    std::fs::remove_dir_all(dir).unwrap();
}

fn booleano(v: bool) -> ParamValue {
    ParamValue::Bool { v }
}

fn datos_wav(path: &Path) -> Vec<i16> {
    native::read_wav(path).unwrap().data
}

fn rms_canal(path: &Path, canal: usize) -> f64 {
    let pcm = native::read_wav(path).unwrap();
    let valores: Vec<f64> = pcm
        .data
        .iter()
        .skip(canal)
        .step_by(pcm.channels as usize)
        .map(|v| f64::from(*v))
        .collect();
    (valores.iter().map(|v| v * v).sum::<f64>() / valores.len() as f64).sqrt()
}

/// Amplitud estimada de un tono (Goertzel) sobre el canal L.
fn amplitud_tono(path: &Path, hz: f64) -> f64 {
    let pcm = native::read_wav(path).unwrap();
    let mono: Vec<f64> = pcm
        .data
        .iter()
        .step_by(pcm.channels as usize)
        .map(|&v| f64::from(v) / 32768.0)
        .collect();
    let w = 2.0 * std::f64::consts::PI * hz / 48_000.0;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, v) in mono.iter().enumerate() {
        re += v * (w * i as f64).cos();
        im -= v * (w * i as f64).sin();
    }
    2.0 * (re * re + im * im).sqrt() / mono.len() as f64
}

#[test]
fn buses_genericos_enrutan_y_cambian_muestras() {
    let dir = tmpdir("buses");
    let base = proyecto(&dir, BTreeMap::new());
    let out_base = dir.join("base.y4m");
    render_con_params(&base, &out_base, false).unwrap();
    let rms_base = rms_wav(&out_base.with_extension("wav"));

    // Gain del bus sobre el clip enrutado (bus=fx).
    let p = proyecto(
        &dir,
        params(&[
            ("mezcla|bus:fx|gain_db", num(-6.0)),
            ("audio|clip:201|bus", txt("fx")),
        ]),
    );
    let out = dir.join("gain.y4m");
    let (_, recibo) = render_con_params(&p, &out, false).unwrap();
    assert!(recibo.abstenciones.is_empty(), "{:?}", recibo.abstenciones);
    let rms = rms_wav(&out.with_extension("wav"));
    assert!(
        rms < rms_base * 0.8,
        "gain bus -6: base {rms_base} bus {rms}"
    );

    // Mute del bus sobre la pista enrutada: queda solo música.
    let p = proyecto(
        &dir,
        params(&[
            ("mezcla|bus:fx|mute", booleano(true)),
            ("audio|track:2|bus", txt("FX")),
        ]),
    );
    let out = dir.join("mute.y4m");
    render_con_params(&p, &out, false).unwrap();
    let rms = rms_wav(&out.with_extension("wav"));
    assert!(rms < rms_base * 0.6, "mute bus: base {rms_base} bus {rms}");

    // Solo del bus: la música calla, queda la voz constante.
    let p = proyecto(
        &dir,
        params(&[
            ("mezcla|bus:fx|solo", booleano(true)),
            ("audio|clip:201|bus", txt("fx")),
        ]),
    );
    let out = dir.join("solo.y4m");
    render_con_params(&p, &out, false).unwrap();
    let rms = rms_wav(&out.with_extension("wav"));
    assert!(
        (rms - 8000.0).abs() < 100.0,
        "solo bus = voz sola: rms {rms}"
    );

    // Pan del bus a la izquierda: el derecho pierde la voz.
    let p = proyecto(
        &dir,
        params(&[
            ("mezcla|bus:fx|pan", num(-1.0)),
            ("audio|clip:201|bus", txt("fx")),
        ]),
    );
    let out = dir.join("pan.y4m");
    render_con_params(&p, &out, false).unwrap();
    let (l, r) = (
        rms_canal(&out.with_extension("wav"), 0),
        rms_canal(&out.with_extension("wav"), 1),
    );
    assert!(r < l * 0.6, "pan bus -1: L {l} R {r}");

    // Música enrutada a un bus muteado: queda la voz sola.
    let p = proyecto(
        &dir,
        params(&[
            ("mezcla|bus:fx|mute", booleano(true)),
            ("audio|musica|bus", txt("fx")),
        ]),
    );
    let out = dir.join("musica-bus.y4m");
    let (_, recibo) = render_con_params(&p, &out, false).unwrap();
    assert!(recibo.abstenciones.is_empty(), "{:?}", recibo.abstenciones);
    let rms = rms_wav(&out.with_extension("wav"));
    assert!((rms - 8000.0).abs() < 100.0, "mute bus música: rms {rms}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn bus_sin_ruta_no_toca_muestras_y_mezcla_completa_si() {
    let dir = tmpdir("bus-alcance");
    let base = proyecto(&dir, BTreeMap::new());
    let out_base = dir.join("base.y4m");
    render_con_params(&base, &out_base, false).unwrap();
    let datos_base = datos_wav(&out_base.with_extension("wav"));
    let rms_base = rms_wav(&out_base.with_extension("wav"));

    // Bus con gain pero sin ruta ni alcance: muestras idénticas,
    // declarado en el recibo (no aplicado a todo en silencio).
    let p = proyecto(&dir, params(&[("mezcla|bus:fx|gain_db", num(12.0))]));
    let out = dir.join("sin-ruta.y4m");
    let (_, recibo) = render_con_params(&p, &out, false).unwrap();
    assert_eq!(datos_wav(&out.with_extension("wav")), datos_base);
    assert!(
        recibo
            .aplicados
            .join("\n")
            .contains("sin ruta ni alcance no toca muestras"),
        "{:?}",
        recibo.aplicados
    );

    // Alcance mezcla declarado: -6 dB sobre la suma completa.
    let p = proyecto(
        &dir,
        params(&[
            ("mezcla|bus:fx|gain_db", num(-6.0)),
            ("mezcla|bus:fx|alcance", txt("mezcla")),
        ]),
    );
    let out = dir.join("completa.y4m");
    let (_, recibo) = render_con_params(&p, &out, false).unwrap();
    assert!(recibo.abstenciones.is_empty(), "{:?}", recibo.abstenciones);
    let ratio = rms_wav(&out.with_extension("wav")) / rms_base;
    assert!(
        (ratio - 10f64.powf(-6.0 / 20.0)).abs() < 0.03,
        "mezcla completa -6 dB: ratio {ratio}"
    );

    // La asignación en proyecto también declara mezcla completa.
    let p = proyecto(
        &dir,
        params(&[
            ("mezcla|bus:salida|mute", booleano(true)),
            ("audio|proyecto|bus", txt("salida")),
        ]),
    );
    let out = dir.join("completa-mute.y4m");
    render_con_params(&p, &out, false).unwrap();
    assert_eq!(
        rms_wav(&out.with_extension("wav")),
        0.0,
        "mute mezcla completa"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Música = tono 220 Hz + hum 50 Hz + click, como la prueba de
/// la cadena nativa; la voz constante no tapa el hum en Goertzel.
fn proyecto_con_hum(dir: &Path, params: BTreeMap<String, ParamValue>) -> Project {
    let p = proyecto(dir, params);
    let data: Vec<i16> = (0..96_000)
        .map(|i| {
            let t = i as f64 / 48_000.0;
            let mut v = 0.3 * (2.0 * std::f64::consts::PI * 220.0 * t).sin()
                + 0.2 * (2.0 * std::f64::consts::PI * 50.0 * t).sin();
            if i == 50_000 {
                v += 0.9;
            }
            (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
        })
        .collect();
    let mut buf = Cursor::new(Vec::new());
    native::write_wav(
        &mut buf,
        &Pcm {
            channels: 2,
            data: data.iter().flat_map(|&v| [v, v]).collect(),
        },
        96_000,
    )
    .unwrap();
    std::fs::write(dir.join("musica.wav"), buf.into_inner()).unwrap();
    p
}

#[test]
fn limpieza_bool_y_texto_desde_params() {
    let dir = tmpdir("limpieza-params");
    let base = proyecto_con_hum(&dir, BTreeMap::new());
    let out_base = dir.join("base.y4m");
    render_con_params(&base, &out_base, false).unwrap();
    let hum_antes = amplitud_tono(&out_base.with_extension("wav"), 50.0);
    let tono_antes = amplitud_tono(&out_base.with_extension("wav"), 220.0);
    assert!(hum_antes > 0.01, "hum presente: {hum_antes}");

    // limpieza=true: perfil por defecto medido, etapas reales.
    let p = proyecto_con_hum(&dir, params(&[("audio|proyecto|limpieza", booleano(true))]));
    let consumo = consumir_params(&p);
    let limpieza = consumo.opciones.limpieza.as_ref().expect("cadena real");
    assert!(limpieza.declick.is_some() && limpieza.deesser.is_some());
    assert!(limpieza.dehum.is_some_and(|d| d.auto), "dehum auto medido");
    assert!(
        limpieza.reduccion_ruido_db.is_none(),
        "sin perfil no hay espectral"
    );
    let out = dir.join("bool.y4m");
    let (informe, recibo) = render_con_params(&p, &out, false).unwrap();
    assert!(recibo.abstenciones.is_empty(), "{:?}", recibo.abstenciones);
    let etapas = informe.limpieza.expect("etapas aplicadas");
    assert!(etapas.iter().any(|e| e == "declick"), "{etapas:?}");
    assert_ne!(
        datos_wav(&out.with_extension("wav")),
        datos_wav(&out_base.with_extension("wav")),
        "limpieza cambia muestras"
    );

    // limpieza="suave": declick + dehum auto; el hum cae y el
    // tono se conserva.
    let p = proyecto_con_hum(&dir, params(&[("audio|proyecto|limpieza", txt("suave"))]));
    let out = dir.join("suave.y4m");
    render_con_params(&p, &out, false).unwrap();
    let hum = amplitud_tono(&out.with_extension("wav"), 50.0);
    let tono = amplitud_tono(&out.with_extension("wav"), 220.0);
    assert!(hum < hum_antes / 5.0, "hum {hum_antes} -> {hum}");
    assert!(tono > tono_antes * 0.5, "tono {tono_antes} -> {tono}");

    // Etapa suelta sobre el preset: deesser=false lo apaga.
    let p = proyecto_con_hum(
        &dir,
        params(&[
            ("audio|proyecto|limpieza", booleano(true)),
            ("audio|proyecto|deesser", booleano(false)),
        ]),
    );
    let limpieza = consumir_params(&p).opciones.limpieza.expect("cadena");
    assert!(limpieza.deesser.is_none() && limpieza.declick.is_some());

    // limpieza=false: muestras idénticas a la base.
    let p = proyecto_con_hum(
        &dir,
        params(&[("audio|proyecto|limpieza", booleano(false))]),
    );
    assert!(consumir_params(&p).opciones.limpieza.is_none());
    let out = dir.join("off.y4m");
    render_con_params(&p, &out, false).unwrap();
    assert_eq!(
        datos_wav(&out.with_extension("wav")),
        datos_wav(&out_base.with_extension("wav"))
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn limpieza_reduccion_exige_perfil_y_con_perfil_aplica() {
    let dir = tmpdir("limpieza-perfil");
    // Sin perfil: abstención nombrada, sin cadena inventada.
    let p = proyecto(
        &dir,
        params(&[("audio|proyecto|reduccion_ruido_db", num(12.0))]),
    );
    let consumo = consumir_params(&p);
    assert!(consumo.opciones.limpieza.is_none());
    assert!(
        consumo
            .recibo
            .abstenciones
            .join("\n")
            .contains("exige perfil_ruido"),
        "{:?}",
        consumo.recibo.abstenciones
    );

    // Con perfil WAV de solo ruido (0,5 s): etapa real aplicada.
    let perfil = dir.join("ruido.wav");
    let ruido: Vec<i16> = (0..24_000)
        .map(|i| {
            let v = ((i * 2654435761usize) >> 16) % 2000;
            v as i16 - 1000
        })
        .collect();
    let mut buf = Cursor::new(Vec::new());
    native::write_wav(
        &mut buf,
        &Pcm {
            channels: 2,
            data: ruido.iter().flat_map(|&v| [v, v]).collect(),
        },
        24_000,
    )
    .unwrap();
    std::fs::write(&perfil, buf.into_inner()).unwrap();
    let p = proyecto(
        &dir,
        params(&[
            ("audio|proyecto|reduccion_ruido_db", num(12.0)),
            ("audio|proyecto|perfil_ruido", txt(perfil.to_str().unwrap())),
        ]),
    );
    let consumo = consumir_params(&p);
    assert!(
        consumo.recibo.abstenciones.is_empty(),
        "{:?}",
        consumo.recibo.abstenciones
    );
    let limpieza = consumo.opciones.limpieza.as_ref().expect("cadena");
    assert_eq!(limpieza.reduccion_ruido_db, Some(12.0));
    assert_eq!(limpieza.perfil_ruido.as_ref().map(Vec::len), Some(24_000));
    let out = dir.join("espectral.y4m");
    let (informe, _) = render_con_params(&p, &out, false).unwrap();
    assert!(
        informe
            .limpieza
            .expect("etapas")
            .iter()
            .any(|e| e.starts_with("reduccion_espectral")),
        "etapa espectral aplicada"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

fn cuadro(path: &Path, t: usize) -> Vec<u8> {
    let mut y4m = Y4m::open(path).unwrap();
    let mut frame = Vec::new();
    y4m.read_ordinal(t, &mut frame).unwrap();
    frame
}

#[test]
fn motion_layer_campos_json_y_texto_cambian_pixeles() {
    let dir = tmpdir("layer");
    let base = proyecto(&dir, BTreeMap::new());
    let out_base = dir.join("base.y4m");
    render_con_params(&base, &out_base, false).unwrap();
    let base_f = cuadro(&out_base, 0);

    // Campos tipados: sólido rojo centrado 0.5x0.5 (alto de lienzo).
    let p = proyecto(
        &dir,
        params(&[
            ("motion|proyecto|layer:placa:tipo", txt("solido")),
            (
                "motion|proyecto|layer:placa:color",
                ParamValue::Nums { v: vec![1.0, 0.0, 0.0] },
            ),
            ("motion|proyecto|layer:placa:ancho", num(0.5)),
            ("motion|proyecto|layer:placa:alto", num(0.5)),
            ("motion|proyecto|layer:placa:opacidad", num(1.0)),
        ]),
    );
    let consumo = consumir_params(&p);
    assert_eq!(consumo.opciones.capas_motion.len(), 1, "{:?}", consumo.recibo);
    assert!(consumo.recibo.abstenciones.is_empty(), "{:?}", consumo.recibo);
    let out = dir.join("placa.y4m");
    let (informe, _) = render_con_params(&p, &out, false).unwrap();
    assert_eq!(informe.capas_motion, 1);
    let f = cuadro(&out, 0);
    // Centro: rojo lineal (1,0,0) -> Y≈63; esquina intacta.
    let centro = f[36 * 128 + 64];
    assert!((i32::from(centro) - 63).abs() <= 3, "centro rojo Y={centro}");
    assert_eq!(f[0], base_f[0], "fuera de la capa, píxel intacto");

    // Texto JSON: título blanco con la fuente vectorial propia.
    let p = proyecto(
        &dir,
        params(&[(
            "motion|proyecto|layer:titulo",
            txt(r##"{"tipo":"texto","texto":"HOLA","color":"#ffffff","alto":0.25,"y":0.25}"##),
        )]),
    );
    let consumo = consumir_params(&p);
    assert_eq!(consumo.opciones.capas_motion.len(), 1, "{:?}", consumo.recibo);
    assert!(consumo.recibo.abstenciones.is_empty(), "{:?}", consumo.recibo);
    let out = dir.join("titulo.y4m");
    render_con_params(&p, &out, false).unwrap();
    let f = cuadro(&out, 0);
    let claros = f[..128 * 72].iter().filter(|v| **v > 180).count();
    assert!(claros > 20, "trazos del título visibles: {claros} píxeles claros");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn vfx_node_y_fx_otros_cambian_pixeles() {
    let dir = tmpdir("vfx-otros");
    let base = proyecto(&dir, BTreeMap::new());
    let out_base = dir.join("base.y4m");
    render_con_params(&base, &out_base, false).unwrap();
    let base_f = cuadro(&out_base, 0);

    // Nodo máscara cantidad 0.5: mitad derecha a negro declarado.
    let p = proyecto(
        &dir,
        params(&[
            ("vfx|proyecto|node:m1:tipo", txt("mascara")),
            ("vfx|proyecto|node:m1:cantidad", num(0.5)),
        ]),
    );
    let consumo = consumir_params(&p);
    assert_eq!(consumo.opciones.efectos.len(), 1, "{:?}", consumo.recibo);
    assert!(consumo.recibo.abstenciones.is_empty(), "{:?}", consumo.recibo);
    let out = dir.join("mascara.y4m");
    render_con_params(&p, &out, false).unwrap();
    let f = cuadro(&out, 0);
    assert!(f[36 * 128 + 110] <= 17, "derecha enmascarada a negro");
    assert!((i32::from(f[36 * 128 + 10]) - i32::from(base_f[36 * 128 + 10])).abs() <= 2);

    // fx viñeta de la pila clip_fx: esquinas más oscuras.
    let p = proyecto(
        &dir,
        params(&[("vfx|clip:101|fx:vineta", num(0.9))]),
    );
    let consumo = consumir_params(&p);
    assert_eq!(consumo.opciones.fx_clip.len(), 1, "{:?}", consumo.recibo);
    assert!(consumo.recibo.abstenciones.is_empty(), "{:?}", consumo.recibo);
    let out = dir.join("vineta.y4m");
    let (informe, _) = render_con_params(&p, &out, false).unwrap();
    assert_eq!(informe.efectos_vfx, 1);
    let f = cuadro(&out, 0);
    assert!(
        i32::from(f[0]) < i32::from(base_f[0]) - 5,
        "esquina con viñeta {} vs base {}",
        f[0],
        base_f[0]
    );

    // Bypass generalizado: viñeta en bypass no compone.
    let p = proyecto(
        &dir,
        params(&[
            ("vfx|clip:101|fx:vineta", num(0.9)),
            ("vfx|clip:101|fx:vineta:bypass", ParamValue::Bool { v: true }),
        ]),
    );
    let consumo = consumir_params(&p);
    assert!(consumo.opciones.fx_clip.is_empty(), "{:?}", consumo.recibo);
    assert!(consumo.recibo.abstenciones.is_empty(), "{:?}", consumo.recibo);

    // Nodo keying con color de pantalla = gris del clip: a negro.
    let p = proyecto(
        &dir,
        params(&[(
            "vfx|proyecto|node:k1",
            txt(r##"{"tipo":"keying","cantidad":0.5,"color":"#606060"}"##),
        )]),
    );
    let consumo = consumir_params(&p);
    assert_eq!(consumo.opciones.efectos.len(), 1, "{:?}", consumo.recibo);
    let out = dir.join("keying.y4m");
    render_con_params(&p, &out, false).unwrap();
    assert!(
        luma_media(&out) < luma_media(&out_base) - 20.0,
        "keying del gris debe llevar a negro"
    );

    // fx grano bool: cantidad por defecto declarada, ya no abstiene.
    let p = proyecto(
        &dir,
        params(&[("vfx|clip:101|fx:grano", ParamValue::Bool { v: true })]),
    );
    let consumo = consumir_params(&p);
    assert_eq!(consumo.opciones.grano.len(), 1, "{:?}", consumo.recibo);
    assert!(consumo.recibo.abstenciones.is_empty(), "{:?}", consumo.recibo);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn objeto_3d_campos_y_json_cambian_pixeles() {
    let dir = tmpdir("obj3d");
    let base = proyecto(&dir, BTreeMap::new());
    let out_base = dir.join("base.y4m");
    render_con_params(&base, &out_base, false).unwrap();
    let base_f = cuadro(&out_base, 0);

    // Campos tipados: esfera metálica roja centrada.
    let p = proyecto(
        &dir,
        params(&[
            ("3d|proyecto|obj:bola:primitiva", txt("esfera")),
            ("3d|proyecto|obj:bola:material", txt("metal")),
            ("3d|proyecto|obj:bola:color", txt("rojo")),
            (
                "3d|proyecto|obj:bola:pos",
                ParamValue::Nums { v: vec![0.0, 0.0, 0.0] },
            ),
            ("3d|proyecto|obj:bola:escala", num(1.4)),
        ]),
    );
    let consumo = consumir_params(&p);
    assert_eq!(consumo.opciones.escenas3d.len(), 1, "{:?}", consumo.recibo);
    assert_eq!(consumo.opciones.escenas3d[0].objetos.len(), 1);
    assert!(consumo.recibo.abstenciones.is_empty(), "{:?}", consumo.recibo);
    let out = dir.join("bola.y4m");
    let (informe, _) = render_con_params(&p, &out, false).unwrap();
    assert_eq!(informe.escenas3d, 1);
    let f = cuadro(&out, 0);
    let centro = 36 * 128 + 64;
    assert_ne!(f[centro], base_f[centro], "la esfera cambia el centro");
    assert_eq!(f[0], base_f[0], "esquina fuera de la esfera intacta");

    // JSON: cubo con material objeto.
    let p = proyecto(
        &dir,
        params(&[(
            "3d|proyecto|obj:caja",
            txt(r##"{"primitiva":"cubo","material":{"base":[0,0,1],"roughness":0.3},"pos":[0,0,0],"escala":1.2}"##),
        )]),
    );
    let consumo = consumir_params(&p);
    assert_eq!(consumo.opciones.escenas3d.len(), 1, "{:?}", consumo.recibo);
    assert!(consumo.recibo.abstenciones.is_empty(), "{:?}", consumo.recibo);
    let out = dir.join("caja.y4m");
    render_con_params(&p, &out, false).unwrap();
    let f = cuadro(&out, 0);
    assert_ne!(f[centro], base_f[centro], "el cubo cambia el centro");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn no_resoluble_abstiene_nombrado_sin_fingir() {
    let dir = tmpdir("abstiene");
    let p = proyecto(
        &dir,
        params(&[
            ("3d|proyecto|obj:cosa", txt("mesh")),
            ("vfx|proyecto|node:n1:tipo", txt("inventado")),
            ("motion|proyecto|layer:pre:tipo", txt("precomp")),
            ("vfx|clip:101|fx:datamosh", num(0.5)),
        ]),
    );
    let consumo = consumir_params(&p);
    assert!(consumo.opciones.escenas3d.is_empty());
    assert!(consumo.opciones.efectos.is_empty());
    assert!(consumo.opciones.fx_clip.is_empty());
    assert!(consumo.opciones.capas_motion.is_empty());
    let abstenciones = consumo.recibo.abstenciones.join("\n");
    for esperado in ["mesh sin geometría", "desconocido: inventado", "precomp sin referencia", "datamosh exige"] {
        assert!(abstenciones.contains(esperado), "falta {esperado}: {abstenciones}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn keyframes_transform_capa_mueven_pixeles() {
    let dir = tmpdir("kf");
    let p = proyecto(&dir, params(&[
        ("motion|proyecto|layer:placa:tipo", txt("solido")),
        ("motion|proyecto|layer:placa:color", ParamValue::Nums { v: vec![1.0, 0.0, 0.0] }),
        ("motion|proyecto|layer:placa:ancho", num(0.3)),
        ("motion|proyecto|layer:placa:alto", num(0.3)),
        ("motion|layer:placa|kf:x@0", num(-0.6)),
        ("motion|proyecto|layer:placa:kf:x@59", num(0.6)),
    ]));
    let consumo = consumir_params(&p);
    assert!(consumo.recibo.abstenciones.is_empty(), "{:?}", consumo.recibo);
    let out = dir.join("kf.y4m");
    render_con_params(&p, &out, false).unwrap();
    let f0 = cuadro(&out, 0);
    let f59 = cuadro(&out, 59);
    // Placa roja: izquierda en cuadro 0, derecha en 59 (centro fila 36).
    assert!((i32::from(f0[36 * 128 + 20]) - 63).abs() <= 3, "izq f0 {}", f0[36*128+20]);
    assert_eq!(f0[36 * 128 + 108], 100, "der f0 intacto");
    assert!((i32::from(f59[36 * 128 + 108]) - 63).abs() <= 3, "der f59 {}", f59[36*128+108]);
    assert_eq!(f59[36 * 128 + 20], 100, "izq f59 intacto");
    std::fs::remove_dir_all(dir).unwrap();
}

/// Fase 2 frente D: precomp Motion journalada (definición Scene
/// JSON + instancia layer:precomp) pinta en preview y export, la
/// referencia inexistente abstiene sin pintar la contenedora, y la
/// curva Bézier journalada [valor,x1,y1,x2,y2] mueve distinto que
/// el ease lineal en el mismo cuadro de preview.
#[test]
fn motion_precomp_y_curva_bezier_en_preview_y_export() {
    let dir = tmpdir("precomp");
    let escena = r#"{"layers":[{"id":"interna","start":0,"end":60,"shape":{"kind":"rounded_rect","radius":0},"paint":{"kind":"solid","rgb":[1,0,0]},"x":0,"y":0,"width":0.5,"height":0.5,"rotation":0,"opacity":1}]}"#;
    let p = proyecto(
        &dir,
        params(&[
            ("motion|proyecto|precomp:titulo", txt(escena)),
            ("motion|proyecto|layer:instancia:tipo", txt("precomp")),
            ("motion|proyecto|layer:instancia:precomp", txt("titulo")),
            ("motion|proyecto|layer:instancia:ancho", num(0.8)),
            ("motion|proyecto|layer:instancia:alto", num(0.8)),
        ]),
    );
    let consumo = consumir_params(&p);
    assert!(consumo.recibo.abstenciones.is_empty(), "{:?}", consumo.recibo);
    assert_eq!(consumo.opciones.precomposiciones.len(), 1);
    assert_eq!(consumo.opciones.precomp_de.len(), 1);
    // Preview RGB8 del perfil: centro rojo de la subescena.
    let mut rgb = vec![100u8; 128 * 72 * 3];
    aplicar_preview_rgb8(&p, &mut rgb, 0).unwrap();
    let centro = (36 * 128 + 64) * 3;
    assert!(rgb[centro] > 200 && rgb[centro + 1] < 60, "centro preview {:?}", &rgb[centro..centro + 3]);
    assert_eq!(rgb[0], 100, "esquina intacta");
    // Export Y4M: centro con luma de rojo, esquina gris base.
    let out = dir.join("precomp.y4m");
    render_con_params(&p, &out, false).unwrap();
    let f = cuadro(&out, 0);
    assert!((i32::from(f[36 * 128 + 64]) - 63).abs() <= 4, "centro export {}", f[36 * 128 + 64]);
    assert_eq!(f[0], 100);
    // Referencia inexistente: abstiene nombrada y no pinta sólido.
    let p_mala = proyecto(
        &dir,
        params(&[
            ("motion|proyecto|layer:instancia:tipo", txt("precomp")),
            ("motion|proyecto|layer:instancia:precomp", txt("fantasma")),
        ]),
    );
    let consumo = consumir_params(&p_mala);
    assert!(consumo.opciones.precomp_de.is_empty());
    assert!(
        consumo.recibo.abstenciones.join("\n").contains("fantasma"),
        "{:?}", consumo.recibo
    );
    let mut rgb = vec![100u8; 128 * 72 * 3];
    aplicar_preview_rgb8(&p_mala, &mut rgb, 0).unwrap();
    assert_eq!(&rgb[centro..centro + 3], &[100, 100, 100], "contenedora sin pintar");
    // Curva Bézier vs lineal: misma placa, cuadro 30.
    let placa = |kf0: ParamValue| {
        proyecto(
            &dir,
            params(&[
                ("motion|proyecto|layer:placa:tipo", txt("solido")),
                ("motion|proyecto|layer:placa:color", ParamValue::Nums { v: vec![1.0, 0.0, 0.0] }),
                ("motion|proyecto|layer:placa:ancho", num(0.3)),
                ("motion|proyecto|layer:placa:alto", num(0.3)),
                ("motion|proyecto|layer:placa:kf:x@0", kf0),
                ("motion|proyecto|layer:placa:kf:x@59", num(0.6)),
            ]),
        )
    };
    let centro_en = |p: &Project| {
        let mut rgb = vec![100u8; 128 * 72 * 3];
        aplicar_preview_rgb8(p, &mut rgb, 30).unwrap();
        rgb[centro]
    };
    let lineal = centro_en(&placa(num(-0.6)));
    let bezier = centro_en(&placa(ParamValue::Nums {
        v: vec![-0.6, 0.9, 0.0, 1.0, 0.0],
    }));
    assert!(lineal > 200, "lineal llega al centro en 30: {lineal}");
    assert_eq!(bezier, 100, "Bézier ease-in aún no llega al centro en 30");
    std::fs::remove_dir_all(dir).unwrap();
}

/// Grafo VFX nodal journalado: ganancia sobre la entrada imagen
/// cambia preview y export; una entrada de profundidad sin insumo
/// real abstiene nombrada y no se inventa.
#[test]
fn vfx_grafo_journalado_preview_export_y_abstencion() {
    let dir = tmpdir("grafo");
    let grafo = r#"{"nodos":[{"id":"in","operacion":{"op":"entrada","nombre":"imagen","tipo":"imagen"},"entradas":[]},{"id":"g","operacion":{"op":"ganancia","ganancia":0.25,"desplazamiento":0.0},"entradas":["in"]}],"salida":"g"}"#;
    let p = proyecto(&dir, params(&[("vfx|proyecto|grafo", txt(grafo))]));
    let consumo = consumir_params(&p);
    assert!(consumo.recibo.abstenciones.is_empty(), "{:?}", consumo.recibo);
    assert!(!consumo.opciones.grafos_vfx.is_empty());
    let mut rgb = vec![200u8; 128 * 72 * 3];
    let recibo = aplicar_preview_rgb8(&p, &mut rgb, 0).unwrap();
    assert!(recibo.abstenciones.is_empty(), "{recibo:?}");
    assert!(rgb[0] < 130, "ganancia 0.25 en lineal oscurece preview: {}", rgb[0]);
    let out = dir.join("grafo.y4m");
    let (informe, _) = render_con_params(&p, &out, false).unwrap();
    assert_eq!(informe.nodos_vfx, 2);
    let f = cuadro(&out, 0);
    assert!(f[0] < 70, "export oscurecido por el grafo: {}", f[0]);
    // Entrada profundidad: sin insumo real, abstención nombrada.
    let grafo_z = r#"{"nodos":[{"id":"in","operacion":{"op":"entrada","nombre":"imagen","tipo":"imagen"},"entradas":[]},{"id":"z","operacion":{"op":"entrada","nombre":"profundidad","tipo":"profundidad"},"entradas":[]},{"id":"d","operacion":{"op":"desenfoque_profundidad","foco":0.5,"rango":0.5,"radio":2},"entradas":["in","z"]}],"salida":"d"}"#;
    let p_z = proyecto(&dir, params(&[("vfx|proyecto|grafo", txt(grafo_z))]));
    let consumo = consumir_params(&p_z);
    assert!(consumo.opciones.grafos_vfx.is_empty());
    assert!(
        consumo.recibo.abstenciones.join("\n").contains("sin insumo real"),
        "{:?}", consumo.recibo
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// 3D journalado: selección de vértice + bisel (con vértices
/// vacíos = selección) convierte el cubo en malla real con más
/// triángulos; selección fuera de rango y modificador inválido
/// abstienen nombrados.
#[test]
fn objeto3d_seleccion_bisel_modificadores() {
    let dir = tmpdir("obj3d");
    let obj = r#"{"primitiva":"cubo","pos":[0,0,0],"escala":1.2,"seleccion":{"vertices":[0]},"modificadores":[{"tipo":"bisel","vertices":[],"fraccion":0.25}]}"#;
    let p = proyecto(&dir, params(&[("3d|proyecto|obj:caja", txt(obj))]));
    let consumo = consumir_params(&p);
    assert!(consumo.recibo.abstenciones.is_empty(), "{:?}", consumo.recibo);
    assert_eq!(consumo.opciones.escenas3d.len(), 1);
    let objeto = &consumo.opciones.escenas3d[0].objetos[0];
    let geometria = objeto.geometria.as_ref().unwrap();
    assert!(
        format!("{geometria:?}").starts_with("Malla"),
        "objeto resultante es malla: {geometria:?}"
    );
    assert!(geometria.triangulos() > 12, "bisel añade triángulos: {}", geometria.triangulos());
    let aplicados = consumo.recibo.aplicados.join("\n");
    assert!(aplicados.contains("selección 1 vértice"), "{aplicados}");
    assert!(aplicados.contains("modificadores [bisel]"), "{aplicados}");
    // Selección fuera de rango: abstención nombrada, sin escena.
    let obj_malo = r#"{"primitiva":"cubo","seleccion":{"vertices":[9999]},"modificadores":[{"tipo":"bisel","vertices":[],"fraccion":0.25}]}"#;
    let p_malo = proyecto(&dir, params(&[("3d|proyecto|obj:caja", txt(obj_malo))]));
    let consumo = consumir_params(&p_malo);
    assert!(consumo.opciones.escenas3d.is_empty());
    assert!(
        consumo.recibo.abstenciones.join("\n").contains("fuera de rango"),
        "{:?}", consumo.recibo
    );
    // Modificador inválido (fracción fuera de (0,0.5)): nombra posición/tipo.
    let obj_inv = r#"{"primitiva":"cubo","modificadores":[{"tipo":"bisel","vertices":[0],"fraccion":0.9}]}"#;
    let p_inv = proyecto(&dir, params(&[("3d|proyecto|obj:caja", txt(obj_inv))]));
    let consumo = consumir_params(&p_inv);
    assert!(consumo.opciones.escenas3d.is_empty());
    assert!(
        consumo.recibo.abstenciones.join("\n").contains("modificador 0 (bisel)"),
        "{:?}", consumo.recibo
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Entrega 5.1 journalada: máster con WAV de 6 canales en orden
/// L R C LFE Ls Rs con la ley de upmix declarada; el preset
/// comprimido abstiene nombrado sin crear archivo ni bajar a
/// estéreo en silencio.
#[test]
fn entrega_51_master_y_abstencion_comprimido() {
    let dir = tmpdir("51");
    let p = proyecto(
        &dir,
        params(&[
            ("export|proyecto|preset", txt("master_y4m_wav")),
            ("export|proyecto|canales", txt("5.1")),
            // Objetivo alcanzable con ganancia lineal (defecto -14
            // abstiene nombrado con esta mezcla constante).
            ("audio|proyecto|lufs", num(-30.0)),
        ]),
    );
    let out = dir.join("master.y4m");
    let (informe, recibo, recibo_path) =
        entregar_desde_params(&p, &out, Some(true), None, 3).unwrap();
    assert!(recibo.abstenciones.is_empty(), "{recibo:?}");
    assert_eq!(informe.qc.canales_audio, 6);
    assert_eq!(informe.informe.canales_audio, 6);
    assert!(informe.qc.detalle.contains("upmix 5.1 declarado"), "{}", informe.qc.detalle);
    assert!(recibo_path.exists());
    let wav = informe
        .archivos
        .iter()
        .map(|a| a.path.clone())
        .find(|p| p.extension().is_some_and(|e| e == "wav"))
        .expect("WAV sidecar en archivos QC");
    // Lector que conserva canales (read_wav baja a mono/estéreo).
    let pcm = native::read_wav48_canales(&wav).unwrap();
    assert_eq!(pcm.channels, 6);
    assert_eq!(pcm.data.len(), 96_000 * 6);
    // Ley de upmix: L=R (mezcla constante), C=mono*0.7071,
    // LFE=mono*0.5, Ls=Rs=L*0.5.
    let rms = |canal: usize| {
        let valores: Vec<f64> = pcm.data.iter().skip(canal).step_by(6)
            .map(|v| f64::from(*v)).collect();
        (valores.iter().map(|v| v * v).sum::<f64>() / valores.len() as f64).sqrt()
    };
    let l = rms(0);
    assert!(l > 0.0);
    assert!((rms(1) / l - 1.0).abs() < 0.02, "R=L");
    assert!((rms(2) / l - 0.7071).abs() < 0.02, "C=-3dB");
    assert!((rms(3) / l - 0.5).abs() < 0.02, "LFE=0.5");
    assert!((rms(4) / l - 0.5).abs() < 0.02, "Ls=-6dB");
    assert!((rms(5) / l - 0.5).abs() < 0.02, "Rs=-6dB");
    // Comprimido con 5.1: abstención antes de crear.
    let p_mp4 = proyecto(
        &dir,
        params(&[
            ("export|proyecto|preset", txt("mp4_distribucion")),
            ("export|proyecto|canales", txt("5.1")),
        ]),
    );
    let out_mp4 = dir.join("no.mp4");
    let err = entregar_desde_params(&p_mp4, &out_mp4, Some(true), None, 3).unwrap_err();
    assert!(err.to_string().contains("5.1"), "{err}");
    assert!(!out_mp4.exists(), "sin archivo tras abstención 5.1");
    std::fs::remove_dir_all(dir).unwrap();
}

/// Entrega VFR journalada en MP4/MOV/MKV de distribución: PTS
/// irregulares muxados y reparseados, QC de señal sobre el
/// comprimido re-decodificado presente con los 60 cuadros.
#[test]
fn entrega_vfr_y_qc_redecodificado() {
    let dir = tmpdir("vfr");
    let pts: Vec<u64> = (0..60u64).map(|i| i * 1600 + (i % 3) * 200).collect();
    for (preset, nombre) in [
        ("mp4_distribucion", "vfr.mp4"),
        ("mov_distribucion", "vfr.mov"),
        ("mkv_distribucion", "vfr.mkv"),
    ] {
        let p = proyecto(
            &dir,
            params(&[
                ("export|proyecto|preset", txt(preset)),
                ("audio|proyecto|lufs", num(-30.0)),
                (
                    "export|proyecto|vfr",
                    ParamValue::Nums { v: pts.iter().map(|x| *x as f64).collect() },
                ),
            ]),
        );
        let out = dir.join(nombre);
        let (informe, recibo, _) =
            entregar_desde_params(&p, &out, Some(true), None, 5).unwrap();
        assert!(recibo.abstenciones.is_empty(), "{preset}: {recibo:?}");
        assert_eq!(informe.qc.pts_vfr.as_deref(), Some(pts.as_slice()), "{preset}");
        let redec = informe
            .qc
            .senal_redecodificada
            .as_ref()
            .unwrap_or_else(|| panic!("{preset}: QC re-decodificado ausente: {}", informe.qc.detalle));
        assert_eq!(redec.cuadros, 60, "{preset} cuadros re-decodificados");
        assert!(out.exists() && std::fs::metadata(&out).unwrap().len() > 0);
    }
    // VFR en máster (fase3): entrega con sidecar racional exacto.
    let p_master = proyecto(
        &dir,
        params(&[
            ("export|proyecto|preset", txt("master_y4m_wav")),
            ("audio|proyecto|lufs", num(-30.0)),
            (
                "export|proyecto|vfr",
                ParamValue::Nums { v: pts.iter().map(|x| *x as f64).collect() },
            ),
        ]),
    );
    let out = dir.join("master-vfr.y4m");
    let (informe, _, _) = entregar_desde_params(&p_master, &out, Some(true), None, 5).unwrap();
    assert_eq!(informe.qc.pts_vfr.as_deref(), Some(pts.as_slice()));
    assert!(out.with_extension("vfr.json").exists(), "sidecar VFR del máster");
    std::fs::remove_dir_all(dir).unwrap();
}

/// Cola de entrega journalada con caller de superficie: dos
/// trabajos reales con recibo/manifiesto y recuperación por
/// sha256 en la segunda ejecución sin sobrescribir.
#[test]
fn cola_journalada_entrega_y_recupera() {
    let dir = tmpdir("cola");
    let cola = r#"[{"out":"uno.y4m","preset":"master_y4m_wav","draft":true},{"out":"dos.y4m","preset":"master_y4m_wav","draft":true}]"#;
    let p = proyecto(
        &dir,
        params(&[
            ("export|proyecto|cola", txt(cola)),
            ("audio|proyecto|lufs", num(-30.0)),
        ]),
    );
    let consumo = consumir_params(&p);
    assert_eq!(consumo.cola.len(), 2, "{:?}", consumo.recibo);
    let entregas = dir.join("entregas");
    let (informe, recibo) = entregar_cola_desde_params(&p, &entregas, 7, None).unwrap();
    assert!(recibo.abstenciones.is_empty(), "{recibo:?}");
    assert_eq!(informe.hechos(), 2, "{:?}", informe.trabajos);
    assert_eq!(informe.recuperados, 0);
    assert!(informe.manifiesto.exists());
    for nombre in ["uno.y4m", "dos.y4m"] {
        assert!(entregas.join(nombre).exists(), "{nombre}");
        assert!(entregas.join(format!("{nombre}.recibo.json")).exists(), "recibo {nombre}");
    }
    // Segunda ejecución: recupera por sha256, no sobrescribe.
    let (informe2, _) = entregar_cola_desde_params(&p, &entregas, 7, None).unwrap();
    assert_eq!(informe2.hechos(), 2);
    assert_eq!(informe2.recuperados, 2, "{:?}", informe2.trabajos);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fase4_esl_a_consumidor_preview_y_recibo() {
    // Autoridad común: los params salen de douno_core::ecap (la
    // misma semántica puente/nativo), no escritos a mano.
    let mut mapa: BTreeMap<String, ParamValue> = BTreeMap::new();
    fn aplicar(mapa: &mut BTreeMap<String, ParamValue>, c: &str, a: serde_json::Value) {
        let cmds = douno_core::ecap::mutation_cmds(c, &a, mapa).unwrap();
        for cmd in &cmds {
            douno_core::ecap::aplicar_param(mapa, cmd).unwrap();
        }
    }
    aplicar(&mut mapa, "img.trace", serde_json::json!({"id": "logo", "capas": [
        {"id": "logo1", "tipo": "rect", "color": [1.0, 0.0, 0.0], "x": 0.0, "y": 0.0,
         "ancho": 0.8, "alto": 0.8, "opacidad": 1.0}]}));
    aplicar(&mut mapa, "web.compile", serde_json::json!({"id": "intro", "inicio": 0, "fin": 60,
        "fuente": "<svg width=\"128\" height=\"72\"><rect x=\"0\" y=\"0\" width=\"64\" height=\"36\" fill=\"#00ff00\"/></svg>"}));
    aplicar(&mut mapa, "web.sync", serde_json::json!({"id": "intro", "fps_num": 30, "fps_den": 1}));
    aplicar(&mut mapa, "gx.group", serde_json::json!({"id": "g1", "capas": ["logo1"], "opacidad": 0.5}));
    aplicar(&mut mapa, "d3.depth", serde_json::json!({"obj": "pieza", "profundidad": -2.0}));
    aplicar(&mut mapa, "d3.material", serde_json::json!({"obj": "pieza", "material": "metal", "roughness": 0.3}));
    // Objeto base para que profundidad/material tengan escena.
    mapa.insert("3d|obj:pieza|primitiva".into(), txt("cubo"));
    aplicar(&mut mapa, "vx.relight", serde_json::json!({"direccion": [0.5, 0.5, 1.0], "intensidad": 0.6, "ambiente": 0.7}));
    aplicar(&mut mapa, "engine.select", serde_json::json!({"motor": "cpu"}));
    aplicar(&mut mapa, "cr.branch", serde_json::json!({"id": "calida"}));

    let dir = tmpdir("fase4");
    let p = proyecto(&dir, mapa);
    let consumo = consumir_params(&p);
    assert_eq!(consumo.opciones.motor_solicitado.as_deref(), Some("cpu"));
    assert!(!consumo.opciones.grafos_vfx.is_empty(), "relight -> grafo VFX");
    assert!(consumo.opciones.capas_motion.iter().any(|c| c.id == "logo1"),
        "img.trace capa: {:?}", consumo.recibo);
    assert!(consumo.opciones.capas_motion.iter().any(|c| c.id.starts_with("web:intro")),
        "web.compile capas: {:?}", consumo.recibo);
    assert!(!consumo.opciones.escenas3d.is_empty(), "d3 objeto en escena");
    let logo = consumo.opciones.capas_motion.iter().find(|c| c.id == "logo1").unwrap();
    assert!(matches!(logo.opacity, douno_motion_graphics::Scalar::Constant(v) if (v - 0.5).abs() < 1e-6),
        "opacidad de grupo aplicada: {:?}", logo.opacity);
    // Preview compone grafo derivado + capas: píxeles cambian.
    let mut rgb = vec![128u8; 128 * 72 * 3];
    let antes = rgb.clone();
    aplicar_preview_rgb8(&p, &mut rgb, 0).unwrap();
    assert_ne!(rgb, antes, "preview fase4 compone de verdad");
    // Compilador sobre el grafo de entrega: identidad + motores.
    let informe = douno_export::render_plan::compilar_entrega(&p, &consumo.opciones, false).unwrap();
    assert!(informe.kernels >= 2 && !informe.motores.is_empty(), "{informe:?}");
    std::fs::remove_dir_all(dir).unwrap();
}
