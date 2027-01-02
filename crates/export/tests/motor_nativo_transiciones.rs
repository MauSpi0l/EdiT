//! Fundido cruzado y títulos quemados en la salida nativa
//! Y4M+WAV sin FFmpeg: paridad medida (cuadro medio = promedio
//! exacto, título solo altera su zona, sin opciones salida
//! idéntica) y abstención previa sin crear archivos.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_export::{OpcionesNativas, TituloNativo, render_nativo_con};
use douno_media_io::native::{self, Pcm};

const W: usize = 160;
const H: usize = 90;

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-motor-transiciones-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Y4M constante (Y,U,V) de 30 cuadros a 30 fps = 1 s.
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

/// Proyecto 160×90 a 30 fps: dos clips consecutivos de 30 cuadros
/// (A: Y=60,U=90,V=170; B: Y=180,U=170,V=90) o uno solo de 60
/// reutilizando A dos veces no: un clip de 30. Música silencio 2 s.
fn proyecto(dir: &Path, dos_clips: bool) -> Project {
    let a = clip_constante(dir, "a.y4m", 60, 90, 170);
    let b = clip_constante(dir, "b.y4m", 180, 170, 90);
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
            analyzer: "transiciones".into(),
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
    let clips = if dos_clips {
        vec![clip(1, "a", 0), clip(2, "b", 30)]
    } else {
        vec![clip(1, "a", 0)]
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
            analyzer: "transiciones".into(),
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
            clips,
        }],
        commands: vec![],
        notes: vec![],
        params: Default::default(),
    }
}

/// Cuadros crudos del Y4M de salida (sin cabeceras).
fn cuadros(path: &Path) -> Vec<Vec<u8>> {
    let bytes = std::fs::read(path).unwrap();
    let cabecera = bytes.iter().position(|&b| b == b'\n').unwrap() + 1;
    let texto = String::from_utf8_lossy(&bytes[..cabecera]).into_owned();
    let dim = |letra: char| -> usize {
        texto
            .split_whitespace()
            .find_map(|t| t.strip_prefix(letra))
            .and_then(|n| n.parse().ok())
            .unwrap_or(if letra == 'W' { W } else { H })
    };
    let tam = dim('W') * dim('H') * 3 / 2;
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

fn constante(cuadro: &[u8], y: u8, u: u8, v: u8) -> bool {
    cuadro[..W * H].iter().all(|&p| p == y)
        && cuadro[W * H..W * H + W * H / 4].iter().all(|&p| p == u)
        && cuadro[W * H + W * H / 4..].iter().all(|&p| p == v)
}

#[test]
fn fundido_paridad_medida_y_sin_opciones_identico() {
    let dir = tmpdir("fundido");
    let p = proyecto(&dir, true);

    let base = dir.join("base.y4m");
    let informe = render_nativo_con(&p, &base, false, &OpcionesNativas::default()).unwrap();
    assert_eq!((informe.cuadros, informe.transiciones), (60, 0));

    // Opciones explícitamente vacías = salida idéntica byte a byte.
    let vacio = dir.join("vacio.y4m");
    render_nativo_con(
        &p,
        &vacio,
        false,
        &OpcionesNativas {
            fundido_cruzado_cuadros: 0,
            titulos: vec![],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        std::fs::read(&base).unwrap(),
        std::fs::read(&vacio).unwrap()
    );
    assert_eq!(
        std::fs::read(base.with_extension("wav")).unwrap(),
        std::fs::read(vacio.with_extension("wav")).unwrap()
    );

    // Fundido de 9 cuadros centrado en el corte (cuadro 30):
    // ventana 26..35, cuadro medio 30 = promedio exacto.
    let fundido = dir.join("fundido.y4m");
    let informe = render_nativo_con(
        &p,
        &fundido,
        false,
        &OpcionesNativas {
            fundido_cruzado_cuadros: 9,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!((informe.cuadros, informe.transiciones), (60, 1));
    let cuadros_base = cuadros(&base);
    let cuadros_fundido = cuadros(&fundido);
    assert_eq!(cuadros_fundido.len(), 60);
    // Fuera de la ventana, idéntico al corte seco.
    for t in (0..26).chain(35..60) {
        assert_eq!(cuadros_fundido[t], cuadros_base[t], "cuadro {t}");
    }
    assert!(constante(&cuadros_fundido[25], 60, 90, 170));
    assert!(
        constante(&cuadros_fundido[26], 72, 98, 162),
        "j=0: 0,9A+0,1B"
    );
    assert!(
        constante(&cuadros_fundido[30], 120, 130, 130),
        "cuadro medio = promedio exacto de A y B"
    );
    assert!(
        constante(&cuadros_fundido[34], 168, 162, 98),
        "j=8: 0,1A+0,9B"
    );
    assert!(constante(&cuadros_fundido[35], 180, 170, 90));
    // Rampa monótona de luma en la ventana.
    let rampa: Vec<u8> = (26..35).map(|t| cuadros_fundido[t][0]).collect();
    println!("fundido N=9, luma en ventana 26..35: {rampa:?}");
    assert!(rampa.windows(2).all(|par| par[0] < par[1]));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn titulo_quemado_solo_en_su_zona_y_tiempo() {
    let dir = tmpdir("titulo");
    let p = proyecto(&dir, true);
    let base = dir.join("base.y4m");
    render_nativo_con(&p, &base, false, &OpcionesNativas::default()).unwrap();

    // Título activo el primer segundo (muestras 0..48 000 =
    // cuadros 0..30 a 30 fps).
    let con_titulo = dir.join("titulo.y4m");
    let informe = render_nativo_con(
        &p,
        &con_titulo,
        false,
        &OpcionesNativas {
            titulos: vec![TituloNativo {
                inicio: 0,
                fin: 48_000,
                texto: "Hola ñandú".into(),
            }],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(informe.titulos_quemados, 1);
    let base_cuadros = cuadros(&base);
    let titulo_cuadros = cuadros(&con_titulo);
    // Fuera de su tiempo: idéntico byte a byte.
    for t in 30..60 {
        assert_eq!(titulo_cuadros[t], base_cuadros[t], "cuadro {t}");
    }
    // Dentro: la mitad superior intacta, la barra baja alterada
    // con glifos blancos reales.
    let cuadro = &titulo_cuadros[0];
    assert_eq!(cuadro[..W * H / 2], base_cuadros[0][..W * H / 2]);
    let blancos = cuadro[..W * H].iter().filter(|&&v| v == 235).count();
    let distintos = cuadro
        .iter()
        .zip(&base_cuadros[0])
        .filter(|(a, b)| a != b)
        .count();
    println!("título 160×90: píxeles de glifo {blancos}, bytes alterados {distintos}");
    assert!(blancos > 50, "glifos quemados: {blancos}");
    assert!(
        distintos > blancos,
        "la barra semitransparente también altera"
    );
    // Todos los cuadros activos llevan el mismo título (fuente
    // constante): determinismo.
    assert_eq!(titulo_cuadros[0], titulo_cuadros[29]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn abstenciones_sin_crear_archivos() {
    let dir = tmpdir("abstencion");
    let p = proyecto(&dir, true);
    let casos: Vec<(&str, OpcionesNativas)> = vec![
        (
            "fundido-largo",
            OpcionesNativas {
                fundido_cruzado_cuadros: 31, // segmentos de 30
                ..Default::default()
            },
        ),
        (
            "titulo-fuera",
            OpcionesNativas {
                titulos: vec![TituloNativo {
                    inicio: 0,
                    fin: 96_001, // timeline: 96 000 muestras
                    texto: "Hola".into(),
                }],
                ..Default::default()
            },
        ),
        (
            "titulo-caracter",
            OpcionesNativas {
                titulos: vec![TituloNativo {
                    inicio: 0,
                    fin: 48_000,
                    texto: "Precio €5".into(),
                }],
                ..Default::default()
            },
        ),
    ];
    for (tag, opciones) in casos {
        let out = dir.join(format!("{tag}.y4m"));
        let err = render_nativo_con(&p, &out, false, &opciones).unwrap_err();
        assert!(
            err.to_string().contains("abstención de motor"),
            "{tag}: {err}"
        );
        assert!(!out.exists(), "{tag}: no debe crear la salida");
        assert!(!out.with_extension("wav").exists(), "{tag}: ni el WAV");
    }
    // Fundido sin fronteras: un solo segmento.
    let p1 = proyecto(&dir, false);
    let out = dir.join("sin-frontera.y4m");
    let err = render_nativo_con(
        &p1,
        &out,
        false,
        &OpcionesNativas {
            fundido_cruzado_cuadros: 9,
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(err.to_string().contains("sin fronteras"), "{err}");
    assert!(!out.exists() && !out.with_extension("wav").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

/// Clip con patrón móvil de 90 cuadros: vecinos/flujo/rampa se
/// distinguen del par de cuadros del corte.
fn clip_patron(dir: &Path, nombre: &str, base: u8) -> PathBuf {
    // 144x80: escala 1 en la rejilla de flujo (nx=144), patrón hash
    // que se desplaza 2 px/cuadro para que Flow estime vectores.
    const W: usize = 144;
    const H: usize = 80;
    let mut bytes = format!("YUV4MPEG2 W{W} H{H} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for f in 0..90usize {
        bytes.extend(b"FRAME\n");
        for y in 0..H {
            for x in 0..W {
                let bx = x as i32 - (f * 2) as i32;
                let mut n = 3u32
                    ^ (bx as u32).wrapping_mul(0x9e37_79b9)
                    ^ (y as u32).wrapping_mul(0x85eb_ca6b);
                n = (n ^ (n >> 16)).wrapping_mul(0x7feb_352d);
                n = (n ^ (n >> 15)).wrapping_mul(0x846c_a68b);
                let h = (n ^ (n >> 16)) as f32 / u32::MAX as f32;
                bytes.push(base + (h * 160.0) as u8);
            }
        }
        bytes.extend(vec![128u8; W * H / 4]);
        bytes.extend(vec![128u8; W * H / 4]);
    }
    let path = dir.join(nombre);
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn menu_entero_33_de_33_compone_en_salida() {
    use douno_export::TransicionNativa;
    use douno_linear_render::dissolve::{Kind, Spec, MENU};
    let dir = tmpdir("menu33");
    let mut p = proyecto(&dir, true);
    // Fuentes con handles reales: 90 cuadros, entrante desde el 30.
    p.assets[0].path = clip_patron(&dir, "pa.y4m", 30);
    p.assets[1].path = clip_patron(&dir, "pb.y4m", 30);
    for a in &mut p.assets {
        a.map.duration = 144_000;
    }
    p.tracks[0].clips[1].source_start = 48_000;
    p.profile.width = 144;
    p.profile.height = 80;
    let base = dir.join("base.y4m");
    render_nativo_con(&p, &base, false, &OpcionesNativas::default()).unwrap();
    let cuadros_base = cuadros(&base);
    let mut medios = std::collections::BTreeMap::new();
    for (kind, nombre) in MENU {
        let salida = dir.join(format!("{nombre}.y4m"));
        let informe = render_nativo_con(
            &p,
            &salida,
            false,
            &OpcionesNativas {
                transiciones: vec![TransicionNativa {
                    corte: 30,
                    spec: Spec {
                        kind: *kind,
                        duration: 11,
                        ..Default::default()
                    },
                    morph: (*kind == Kind::Morphing).then(|| {
                        // Malla real desplazada: no una disolución.
                        let mut m = douno_linear_render::morphing::Morph::defecto();
                        let centro = m.zonas[0].malla.puntos.len() / 2;
                        m.zonas[0].malla.puntos[centro].a_milli = [380, 500];
                        m.zonas[0].malla.puntos[centro].b_milli = [620, 500];
                        Box::new(m)
                    }),
                }],
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("{nombre}: {e}"));
        assert_eq!(informe.transiciones, 1, "{nombre}");
        let cs = cuadros(&salida);
        assert_eq!(cs.len(), 60, "{nombre}");
        // Extremos de la ventana 25..36 byte a byte y fuera intacto.
        assert_eq!(cs[25], cuadros_base[25], "{nombre} inicio");
        assert_eq!(cs[35], cuadros_base[35], "{nombre} fin");
        for t in (0..25).chain(36..60) {
            assert_eq!(cs[t], cuadros_base[t], "{nombre} cuadro {t}");
        }
        medios.insert(format!("{kind:?}"), cs[30].clone());
    }
    assert_eq!(medios.len(), 33);
    // Los cuatro que exigían vecinos/análisis/retime no son un
    // dissolve disfrazado: su cuadro medio difiere del Dissolve.
    for kind in [Kind::Slit, Kind::Echo, Kind::Flow, Kind::Ramp, Kind::Morphing] {
        assert_ne!(
            medios[&format!("{kind:?}")],
            medios["Dissolve"],
            "{kind:?} debe componer su semántica, no el par"
        );
    }
    println!("transiciones en salida nativa: 33/33, extremos exactos");
    std::fs::remove_dir_all(dir).unwrap();
}
