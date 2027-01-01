//! E2E escena 3D compuesta en la salida desde el editor: pieza
//! journalada con preview/digest/undo exacto → puente → salida con
//! QC; la cobertura del render coincide con el preview del panel.
use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_linear_render::scene3d::{Escena, Geometria, Luz, LuzTipo, Material, Objeto, Transform};
use douno_studio::{
    commands::{self, Action, Request},
    migration, panel3d, primitivas,
};
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

const FRAMES: u64 = 360;

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Fixture {
    fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "studio-escena3d-salida-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo");
        for f in [
            "red.mp4",
            "blue.mp4",
            "green.mp4",
            "music.wav",
            "production.studio.json",
        ] {
            fs::copy(demo.join(f), p.join(f)).unwrap();
        }
        migration::migrate(&p.join("production.studio.json"), &p.join("v2.json")).unwrap();
        commands::init(&p.join("v2.json"), &p.join("journal")).unwrap();
        Self(p)
    }
    fn journal(&self) -> PathBuf {
        self.0.join("journal")
    }
}

fn pieza() -> panel3d::PiezaEscena3d {
    panel3d::PiezaEscena3d {
        start: 0,
        end: FRAMES,
        escena: Escena {
            start: 0,
            end: FRAMES,
            muestras: 1,
            res_sombra: 0,
            luces: vec![Luz {
                id: "sol".into(),
                tipo: LuzTipo::Direccional {
                    dir: [-0.5, -1.0, -0.4],
                    color: [1.0; 3],
                    intensidad: 1.2,
                    sombra: false,
                },
                claves_intensidad: vec![],
                claves: vec![],
            }],
            objetos: vec![Objeto {
                id: "esfera".into(),
                nombre: String::new(),
                padre: None,
                geometria: Some(Geometria::Esfera {
                    radio: 0.8,
                    segmentos: 16,
                    anillos: 8,
                }),
                material: Material {
                    base: [0.65, 0.63, 0.96],
                    metalness: 0.9,
                    roughness: 0.25,
                    ..Default::default()
                },
                transform: Transform::default(),
                claves: vec![],
                visible: true,
                proyecta_sombra: false,
                recibe_sombra: false,
            }],
            ..Default::default()
        },
        expresiones: vec![panel3d::ExpresionEscena {
            objeto: Some("esfera".into()),
            canal: "rot.y".into(),
            expresion: "frame * 2".into(),
            rango_milli: [0, 720_000],
        }],
    }
}

fn proyecto(dir: &Path) -> Project {
    let (w, h) = (160usize, 90usize);
    let mut bytes = format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for _ in 0..360 {
        bytes.extend(b"FRAME\n");
        bytes.extend(vec![40; w * h]);
        bytes.extend(vec![128; w * h / 4]);
        bytes.extend(vec![128; w * h / 4]);
    }
    let clip_path = dir.join("a.y4m");
    fs::write(&clip_path, bytes).unwrap();
    let data: Vec<i16> = (0..576_000)
        .map(|i| {
            (0.3 * (2.0 * std::f64::consts::PI * 220.0 * i as f64 / 48_000.0).sin() * 32767.0)
                as i16
        })
        .collect();
    let mut wav = Cursor::new(Vec::new());
    douno_media_io::native::write_wav(
        &mut wav,
        &douno_media_io::native::Pcm {
            channels: 2,
            data: data.iter().flat_map(|&v| [v, v]).collect(),
        },
        576_000,
    )
    .unwrap();
    let music = dir.join("musica.wav");
    fs::write(&music, wav.into_inner()).unwrap();
    Project {
        schema: SCHEMA,
        seed: 1,
        tone: "e2e".into(),
        profile: OutputProfile {
            width: w as u32,
            height: h as u32,
            fps: Rational { num: 30, den: 1 },
        },
        music,
        music_map: MusicMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "e2e".into(),
            sample_rate: 48_000,
            duration: 576_000,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![Asset {
            id: "a".into(),
            path: clip_path,
            map: ClipMap {
                schema: SCHEMA,
                hash: String::new(),
                analyzer: "e2e".into(),
                duration: 576_000,
                motion: vec![],
                scene_candidates: vec![],
                voice_candidates: vec![],
                has_audio: false,
            },
        }],
        tracks: vec![Track {
            id: 1,
            kind: TrackKind::Video,
            clips: vec![Clip {
                id: 1,
                asset_id: "a".into(),
                start_frame: 0,
                frames: 360,
                source_start: 0,
                locked: false,
            }],
        }],
        commands: vec![],
        notes: vec![],
        params: Default::default(),
    }
}

#[test]
fn e2e_escena3d_en_salida_con_qc() {
    let f = Fixture::new();
    let op = panel3d::op_escena3d("esc:esfera", &pieza()).unwrap();
    let preview = primitivas::preview(&f.journal(), &op).unwrap();
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    let antes = commands::status(&f.journal()).unwrap();
    primitivas::commit(&f.journal(), op, &approval).unwrap();
    commands::commit(
        &f.journal(),
        Request {
            expected_revision: 1,
            request_id: "undo".into(),
            change: Action::Undo,
        },
    )
    .unwrap();
    assert_eq!(
        commands::status(&f.journal()).unwrap().document_sha256,
        antes.document_sha256
    );
    commands::commit(
        &f.journal(),
        Request {
            expected_revision: 2,
            request_id: "redo".into(),
            change: Action::Redo,
        },
    )
    .unwrap();

    let view = commands::view(&f.journal()).unwrap();
    let opciones = primitivas::opciones_nativas_journal(&f.journal(), FRAMES, None).unwrap();
    assert_eq!(
        opciones.escenas3d.len(),
        1,
        "la escena ya compone en salida"
    );
    // Cobertura del preview (mismo render) para paridad.
    let (pixeles, _, _) = opciones.escenas3d[0]
        .render(30, 160, 90, &|| false)
        .unwrap();
    let cobertura = pixeles.iter().filter(|p| p.a > 0.5).count();
    assert!(cobertura > 500, "esfera visible en preview: {cobertura}");

    let p = proyecto(&f.0);
    let out = f.0.join("salida.y4m");
    let informe = douno_export::render_nativo_con(&p, &out, false, &opciones).unwrap();
    assert_eq!(
        (informe.cuadros, informe.muestras, informe.escenas3d),
        (360, 576_000, 1)
    );
    let y4m = douno_media_io::native::Y4m::open(&out).unwrap();
    assert_eq!(y4m.frame_count(), 360);
    // Cuadro 30: el centro ya no es el fondo plano Y=40 y la esquina
    // sigue siendo fondo; píxeles distintos del fondo ≈ cobertura.
    let bytes = fs::read(&out).unwrap();
    let cabecera = bytes.iter().position(|b| *b == b'\n').unwrap() + 1;
    let tam = 6 + 160 * 90 * 3 / 2;
    let cuadro = &bytes[cabecera + 30 * tam + 6..cabecera + 30 * tam + 6 + 160 * 90];
    let distintos = cuadro
        .iter()
        .filter(|y| (**y as i32 - 40).abs() > 8)
        .count();
    println!("escena3d salida: cobertura preview {cobertura}, píxeles distintos {distintos}");
    assert!(distintos > 400, "la esfera llegó a la salida: {distintos}");
    assert_eq!(cuadro[0], 40, "esquina = fondo intacto");
}
