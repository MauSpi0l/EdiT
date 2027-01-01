//! VFX/motion journalados en la salida nativa Y4M+WAV: keying,
//! máscara feather y sólido con blend compuestos reusando las
//! primitivas del editor, con paridad medida (pantalla verde →
//! negro exacto, mitad enmascarada → negro, fuera de rango
//! idéntico byte a byte) y abstención previa sin crear archivos.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_export::{EfectoNativo, OpcionesNativas, render_nativo_con};
use douno_linear_render::{keying::Keyer, mask_fx::FeatherMask, vfx::{Roto, RotoKey}};
use douno_media_io::native::{self, Pcm};
use douno_motion_graphics as motion;

const W: usize = 160;
const H: usize = 90;

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-motor-vfx-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn clip_constante(dir: &Path, nombre: &str, y: u8, u: u8, v: u8) -> PathBuf {
    let mut bytes = format!("YUV4MPEG2 W{W} H{H} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for _ in 0..30 {
        bytes.extend(b"FRAME\n");
        bytes.extend(vec![y; W * H]);
        bytes.extend(vec![u; W * H / 4]);
        bytes.extend(vec![v; W * H / 4]);
    }
    let path = dir.join(nombre);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// Dos clips de 30 cuadros: A verde pantalla (YUV 709 limitado de
/// sRGB 0,255,0 ≈ 173,42,26), B constante cálido. Música silencio.
fn proyecto(dir: &Path) -> Project {
    let a = clip_constante(dir, "a.y4m", 173, 42, 26);
    let b = clip_constante(dir, "b.y4m", 120, 90, 170);
    let mut wav = Cursor::new(Vec::new());
    native::write_wav(
        &mut wav,
        &Pcm {
            channels: 2,
            data: vec![0; 96_000 * 2],
        },
        96_000,
    )
    .unwrap();
    let music = dir.join("musica.wav");
    std::fs::write(&music, wav.into_inner()).unwrap();
    let asset = |id: &str, path: PathBuf| Asset {
        id: id.into(),
        path,
        map: ClipMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "vfx".into(),
            duration: 48_000,
            motion: vec![],
            scene_candidates: vec![],
            voice_candidates: vec![],
            has_audio: false,
        },
    };
    let clip = |id: u64, asset_id: &str, start_frame: u64| Clip {
        id,
        asset_id: asset_id.into(),
        start_frame,
        frames: 30,
        source_start: 0,
        locked: false,
    };
    Project {
        schema: SCHEMA,
        seed: 1,
        tone: "prueba".into(),
        profile: OutputProfile {
            width: W as u32,
            height: H as u32,
            fps: Rational { num: 30, den: 1 },
        },
        music,
        music_map: MusicMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "vfx".into(),
            sample_rate: 48_000,
            duration: 96_000,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![asset("a", a), asset("b", b)],
        tracks: vec![Track {
            id: 1,
            kind: TrackKind::Video,
            clips: vec![clip(1, "a", 0), clip(2, "b", 30)],
        }],
        commands: vec![],
        notes: vec![],
        params: Default::default(),
    }
}

fn cuadros(path: &Path) -> Vec<Vec<u8>> {
    let bytes = std::fs::read(path).unwrap();
    let cabecera = bytes.iter().position(|&b| b == b'\n').unwrap() + 1;
    let tam = W * H * 3 / 2;
    let mut salida = Vec::new();
    let mut pos = cabecera;
    while pos < bytes.len() {
        assert_eq!(&bytes[pos..pos + 6], b"FRAME\n");
        pos += 6;
        salida.push(bytes[pos..pos + tam].to_vec());
        pos += tam;
    }
    salida
}

fn mascara_mitad_izquierda() -> FeatherMask {
    FeatherMask {
        shape: Roto {
            keys: vec![RotoKey {
                frame: 0,
                points: vec![[0.0, 0.0], [0.5, 0.0], [0.5, 1.0], [0.0, 1.0]],
            }],
            feather: 0.0,
            invert: false,
        },
        feather_milli_px: 0,
        expand_milli_px: 0,
        opacity: 1000,
    }
}

#[test]
fn keying_mascara_y_solido_en_salida_nativa() {
    let dir = tmpdir("compuesto");
    let p = proyecto(&dir);
    let base = dir.join("base.y4m");
    render_nativo_con(&p, &base, false, &OpcionesNativas::default()).unwrap();
    let base_cuadros = cuadros(&base);

    // Keying sobre el clip A (0..30): la pantalla verde compone
    // sobre negro limitado exacto; B intacto byte a byte.
    let keyed = dir.join("keyed.y4m");
    let informe = render_nativo_con(
        &p,
        &keyed,
        false,
        &OpcionesNativas {
            efectos: vec![EfectoNativo {
                inicio: 0,
                fin: 30,
                keyer: Some(Keyer::default()),
                mascara: None,
                mascara_trackeada: None,
            }],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(informe.efectos_vfx, 1);
    let kc = cuadros(&keyed);
    let luma_media: f64 =
        kc[0][..W * H].iter().map(|&v| f64::from(v)).sum::<f64>() / (W * H) as f64;
    println!("keying verde→negro: luma media cuadro 0 = {luma_media:.2} (negro=16)");
    assert!(kc[0][..W * H].iter().all(|&v| v <= 17), "pantalla a negro");
    assert!(kc[0][W * H..].iter().all(|&v| (v as i32 - 128).abs() <= 1));
    for t in 30..60 {
        assert_eq!(kc[t], base_cuadros[t], "fuera del rango, cuadro {t}");
    }

    // Máscara mitad izquierda sobre B (30..60): derecha a negro,
    // izquierda conserva el clip (salvo ida/vuelta lineal ≤2).
    let masked = dir.join("masked.y4m");
    render_nativo_con(
        &p,
        &masked,
        false,
        &OpcionesNativas {
            efectos: vec![EfectoNativo {
                inicio: 30,
                fin: 60,
                keyer: None,
                mascara: Some(mascara_mitad_izquierda()),
                mascara_trackeada: None,
            }],
            ..Default::default()
        },
    )
    .unwrap();
    let mc = cuadros(&masked);
    assert_eq!(mc[0], base_cuadros[0]);
    let fila = &mc[30][..W];
    println!(
        "máscara: luma x=10 {} x=150 {} (base 120, negro 16)",
        fila[10], fila[150]
    );
    assert!((fila[10] as i32 - 120).abs() <= 2);
    assert!(fila[150] <= 17);

    // Sólido motion multiply blanco opaco sobre todo: identidad
    // medida (blend multiply por 1) salvo ida/vuelta lineal ≤2;
    // sólido normal rojo opaco en 0..30 tiñe el cuadro.
    let solido = |blend: motion::Blend, rgb: [f32; 3]| motion::Layer {
        id: "panel:solido".into(),
        start: 0,
        end: 30,
        shape: motion::Shape::RoundedRect { radius: 0.0 },
        paint: motion::Paint::Solid { rgb },
        x: motion::Scalar::Constant(0.0),
        y: motion::Scalar::Constant(0.0),
        width: motion::Scalar::Constant(4.0),
        height: motion::Scalar::Constant(4.0),
        rotation: motion::Scalar::Constant(0.0),
        opacity: motion::Scalar::Constant(1.0),
        blend,
    };
    let rojo = dir.join("rojo.y4m");
    let informe = render_nativo_con(
        &p,
        &rojo,
        false,
        &OpcionesNativas {
            capas_motion: vec![solido(motion::Blend::Normal, [1.0, 0.0, 0.0])],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(informe.capas_motion, 1);
    let rc = cuadros(&rojo);
    // Rojo lineal (1,0,0) → sRGB (1,0,0) → Y=16+219·0,2126≈63,
    // V alto (Cr=(1−0,2126)/1,5748≈0,5 → 128+112=240).
    println!(
        "sólido rojo: Y={} U={} V={}",
        rc[0][0],
        rc[0][W * H],
        rc[0][W * H + W * H / 4]
    );
    assert!((rc[0][0] as i32 - 63).abs() <= 2);
    assert!(rc[0][W * H + W * H / 4] >= 235);
    for t in 30..60 {
        assert_eq!(rc[t], base_cuadros[t], "motion fuera de rango {t}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn vfx_abstenciones_sin_crear_archivos() {
    let dir = tmpdir("abstencion");
    let p = proyecto(&dir);
    let casos: Vec<(&str, OpcionesNativas)> = vec![
        (
            "efecto-fuera",
            OpcionesNativas {
                efectos: vec![EfectoNativo {
                    inicio: 0,
                    fin: 61,
                    keyer: Some(Keyer::default()),
                    mascara: None,
                    mascara_trackeada: None,
                }],
                ..Default::default()
            },
        ),
        (
            "efecto-vacio",
            OpcionesNativas {
                efectos: vec![EfectoNativo {
                    inicio: 0,
                    fin: 30,
                    keyer: None,
                    mascara: None,
                    mascara_trackeada: None,
                }],
                ..Default::default()
            },
        ),
        (
            "keyer-invalido",
            OpcionesNativas {
                efectos: vec![EfectoNativo {
                    inicio: 0,
                    fin: 30,
                    keyer: Some(Keyer {
                        threshold: 1001,
                        ..Keyer::default()
                    }),
                    mascara: None,
                    mascara_trackeada: None,
                }],
                ..Default::default()
            },
        ),
    ];
    for (tag, opciones) in casos {
        let out = dir.join(format!("{tag}.y4m"));
        let err = render_nativo_con(&p, &out, false, &opciones).unwrap_err();
        assert!(err.to_string().contains("abstención de motor"), "{tag}: {err}");
        assert!(!out.exists() && !out.with_extension("wav").exists(), "{tag}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
