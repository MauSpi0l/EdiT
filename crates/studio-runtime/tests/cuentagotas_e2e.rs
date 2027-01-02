//! E2E cuentagotas de color de escena desde el editor: muestrear el
//! cuadro compuesto → capa de color journalada con motivos/digest/
//! undo exacto → salida con QC; abstenciones honestas (parche
//! recortado, capa parcial en esta salida) sin perder elementos.
use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_studio::{
    commands::{self, Action, Edit, Request},
    cuentagotas, migration, panel, primitivas, timeline_color,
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
            "studio-cuentagotas-e2e-{}-{}",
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
    fn paso(&self, rev: u64, op: Edit) -> u64 {
        let antes = commands::status(&self.journal()).unwrap();
        assert_eq!(antes.revision, rev);
        let preview = primitivas::preview(&self.journal(), &op).unwrap();
        assert!(!preview["motivos"].as_array().unwrap().is_empty());
        let approval = preview["approval_sha256"].as_str().unwrap().to_string();
        assert!(primitivas::commit(&self.journal(), op.clone(), &"0".repeat(64)).is_err());
        let out = primitivas::commit(&self.journal(), op, &approval).unwrap();
        let receipt: commands::Receipt = serde_json::from_value(out["receipt"].clone()).unwrap();
        let accion = |r: u64, id: &str, change: Action| {
            commands::commit(
                &self.journal(),
                Request {
                    expected_revision: r,
                    request_id: id.into(),
                    change,
                },
            )
            .unwrap()
        };
        accion(rev + 1, &format!("undo-{rev}"), Action::Undo);
        assert_eq!(
            commands::status(&self.journal()).unwrap().document_sha256,
            antes.document_sha256,
            "undo exacto"
        );
        accion(rev + 2, &format!("redo-{rev}"), Action::Redo);
        assert_eq!(
            commands::status(&self.journal()).unwrap().document_sha256,
            receipt.document_sha256
        );
        rev + 3
    }
}

fn proyecto(dir: &Path) -> Project {
    let (w, h) = (160usize, 90usize);
    let mut bytes = format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for _ in 0..360 {
        bytes.extend(b"FRAME\n");
        bytes.extend(vec![90; w * h]);
        bytes.extend(vec![90; w * h / 4]);
        bytes.extend(vec![170; w * h / 4]);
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
fn e2e_cuentagotas_capa_salida_y_qc() {
    let f = Fixture::new();
    // Cuadro compuesto cálido uniforme, como lo ve la persona.
    let cuadro: Vec<u8> = [180u8, 140, 100]
        .iter()
        .copied()
        .cycle()
        .take(160 * 90 * 3)
        .collect();
    let muestra = cuentagotas::muestrear(&cuadro, 160, 90, 500_000, 500_000, 4).unwrap();
    let correccion = cuentagotas::proponer(
        muestra,
        "a".repeat(64),
        12,
        [500_000, 500_000],
        4,
        "neutralizar",
        None,
        0,
        FRAMES,
    )
    .unwrap();
    assert_eq!(correccion.residual_ppm, 0);
    let rev = f.paso(
        0,
        cuentagotas::op_cuentagotas("cuenta:neutro", &correccion).unwrap(),
    );

    // La capa existe, es reordenable/apagable y fiel a la muestra.
    let view = commands::view(&f.journal()).unwrap();
    let capas = timeline_color::read(&view.document).unwrap();
    assert_eq!(capas.len(), 1);
    assert_eq!(capas[0].id, "cuenta:neutro");
    assert_eq!(
        capas[0].grade.matrix_ppm[0][0],
        correccion.ganancias_ppm[0] as i32
    );
    // Catálogo: superficie profesional sin jerga de backend.
    let catalogo = panel::catalogo();
    let entrada = catalogo["operaciones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["clase"] == "cuentagotas")
        .expect("cuentagotas en el catálogo");
    let texto = format!(
        "{} {} {}",
        entrada["nombre"].as_str().unwrap(),
        entrada["parametros"].as_str().unwrap(),
        entrada["abstencion"].as_str().unwrap()
    )
    .to_lowercase();
    for jerga in ["ffmpeg", "digest", "backend", "journal", "ppm"] {
        assert!(!texto.contains(jerga), "jerga {jerga} en la superficie");
    }

    // Salida con QC: el balance compone y el archivo se verifica.
    let opciones = primitivas::opciones_nativas_journal(&f.journal(), FRAMES, None).unwrap();
    let grade = opciones.grade.clone().expect("balance del cuentagotas");
    for i in 0..3 {
        assert!(
            (grade.grade.balance[i] - correccion.ganancias_ppm[i] as f32 / 1_000_000.0).abs()
                < 1e-6
        );
    }
    let p = proyecto(&f.0);
    let out = f.0.join("salida.y4m");
    let informe = douno_export::render_nativo_con(&p, &out, false, &opciones).unwrap();
    assert_eq!((informe.cuadros, informe.muestras), (360, 576_000));
    assert!(
        informe.color.is_some(),
        "color compuesto declarado: {informe:?}"
    );
    let y4m = douno_media_io::native::Y4m::open(&out).unwrap();
    assert_eq!(y4m.frame_count(), 360);
    // Sin corrección el croma sería U=90/V=170; neutralizar un parche
    // cálido enfría: V baja hacia el neutro 128.
    let bytes = fs::read(&out).unwrap();
    let cabecera = bytes.iter().position(|b| *b == b'\n').unwrap() + 1 + 6;
    let v_media: f64 = bytes[cabecera + 160 * 90 + 160 * 90 / 4..cabecera + 160 * 90 * 3 / 2]
        .iter()
        .map(|b| *b as f64)
        .sum::<f64>()
        / (160.0 * 90.0 / 4.0);
    println!("cuentagotas E2E: V media {v_media:.1} (sin corrección 170, neutro 128)");
    assert!(
        v_media < 165.0,
        "la corrección llegó a la salida: V={v_media}"
    );

    // Quitar el registro quita su capa en la misma transacción.
    let rev = f.paso(
        rev,
        Edit::RemovePrimitive {
            id: "cuenta:neutro".into(),
        },
    );
    let _ = rev;
    let view = commands::view(&f.journal()).unwrap();
    assert!(timeline_color::read(&view.document).unwrap().is_empty());
    assert!(primitivas::read(&view.document).unwrap().is_empty());
}

#[test]
fn e2e_cuentagotas_abstenciones() {
    let f = Fixture::new();
    // Parche recortado: neutralizar se abstiene, color declarado sí.
    let cuadro: Vec<u8> = [255u8, 250, 240]
        .iter()
        .copied()
        .cycle()
        .take(64 * 64 * 3)
        .collect();
    let m = cuentagotas::muestrear(&cuadro, 64, 64, 500_000, 500_000, 1).unwrap();
    assert!(
        cuentagotas::proponer(
            m.clone(),
            "b".repeat(64),
            0,
            [0, 0],
            1,
            "neutralizar",
            None,
            0,
            FRAMES
        )
        .is_err()
    );
    let color = cuentagotas::proponer(
        m,
        "b".repeat(64),
        0,
        [0, 0],
        1,
        "color_elemento",
        None,
        0,
        FRAMES,
    )
    .unwrap();
    let rev = f.paso(
        0,
        cuentagotas::op_cuentagotas("cuenta:color", &color).unwrap(),
    );
    // Color de elemento no escribe capa.
    let view = commands::view(&f.journal()).unwrap();
    assert!(timeline_color::read(&view.document).unwrap().is_empty());

    // Capa parcial: válida en el editor y compone en esta salida
    // solo en su tramo (color por plano), no a toda la secuencia.
    let cuadro: Vec<u8> = [180u8, 140, 100]
        .iter()
        .copied()
        .cycle()
        .take(64 * 64 * 3)
        .collect();
    let m = cuentagotas::muestrear(&cuadro, 64, 64, 500_000, 500_000, 1).unwrap();
    let parcial =
        cuentagotas::proponer(m, "c".repeat(64), 0, [0, 0], 1, "neutralizar", None, 0, 90).unwrap();
    let _ = f.paso(
        rev,
        cuentagotas::op_cuentagotas("cuenta:parcial", &parcial).unwrap(),
    );
    let view = commands::view(&f.journal()).unwrap();
    let opciones = primitivas::opciones_nativas_journal(&f.journal(), FRAMES, None).unwrap();
    assert_eq!(opciones.balances_tramo.len(), 1);
    assert_eq!(
        (opciones.balances_tramo[0].inicio, opciones.balances_tramo[0].fin),
        (0, 90),
        "el balance vive solo en su tramo"
    );
    assert!(opciones.grade.is_none(), "no se aplica a toda la secuencia");
}
