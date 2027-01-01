//! E2E editor → salida nativa: máscara trackeada, estabilización y
//! transición journaladas componen en la salida Y4M+WAV desde el
//! journal (proponer → digest alterado rechaza → commit →
//! `opciones_nativas` → render/QC → undo con hash exacto por
//! paso), midiendo el efecto en píxeles contra renders sin cada
//! primitiva. Lo no representable (Morfosis, keyframes de título,
//! fundido+transición) se abstiene nombrándolo, sin crear archivos.

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, Project, Rational, SCHEMA, Track, TrackKind,
};
use douno_linear_render::{
    compositor::Ease,
    dissolve::{Align, Kind, Spec},
    tracked_mask::{TrackedMask, TrackedStep},
    tracking::TrackParams,
};
use douno_studio::{
    commands::{self, Action, Edit, Request},
    migration, primitivas,
};
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

const RED: &str = "v:8cf4422ae61ce38038243bbb";
const BLUE: &str = "v:bfecacfbe2360231c1f4ce0f";
const FRAMES: u64 = 360;
const W: usize = 160;
const H: usize = 90;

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
            "studio-salida-vfx-e2e-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo");
        for f in ["red.mp4", "blue.mp4", "green.mp4", "music.wav", "production.studio.json"] {
            fs::copy(demo.join(f), p.join(f)).unwrap();
        }
        migration::migrate(&p.join("production.studio.json"), &p.join("v2.json")).unwrap();
        commands::init(&p.join("v2.json"), &p.join("journal")).unwrap();
        Self(p)
    }
    fn journal(&self) -> PathBuf {
        self.0.join("journal")
    }
    fn source(&self, id: &str) -> String {
        let view = commands::view(&self.journal()).unwrap();
        let item = view
            .document
            .sequence
            .tracks
            .iter()
            .flat_map(|t| &t.items)
            .find(|i| i.id == id)
            .unwrap();
        let douno_core::project_v2::Source::Media(sha) = &item.source else {
            panic!("media")
        };
        sha.clone()
    }
    fn frames(&self, id: &str) -> u64 {
        let view = commands::view(&self.journal()).unwrap();
        let item = view
            .document
            .sequence
            .tracks
            .iter()
            .flat_map(|t| &t.items)
            .find(|i| i.id == id)
            .unwrap();
        (item.timeline.end_exclusive.ticks - item.timeline.start.ticks) as u64
    }
    fn unlock_blue(&self) {
        commands::commit(
            &self.journal(),
            Request {
                expected_revision: 0,
                request_id: "unlock".into(),
                change: Action::Edit {
                    ops: vec![Edit::SetLocked {
                        id: BLUE.into(),
                        locked: false,
                    }],
                },
            },
        )
        .unwrap();
    }
    /// Preview con motivos → digest alterado rechaza → commit →
    /// undo restaura hash exacto → redo. Avanza 3 revisiones.
    fn paso(&self, rev: u64, op: Edit) -> u64 {
        let antes = commands::status(&self.journal()).unwrap();
        assert_eq!(antes.revision, rev);
        let preview = primitivas::preview(&self.journal(), &op).unwrap();
        assert!(
            !preview["motivos"].as_array().unwrap().is_empty(),
            "paso sin motivos"
        );
        let approval = preview["approval_sha256"].as_str().unwrap().to_string();
        assert!(primitivas::commit(&self.journal(), op.clone(), &"0".repeat(64)).is_err());
        assert_eq!(commands::status(&self.journal()).unwrap().revision, rev);
        let out = primitivas::commit(&self.journal(), op, &approval).unwrap();
        let receipt: commands::Receipt =
            serde_json::from_value(out["receipt"].clone()).unwrap();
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

/// Proyecto nativo que casa el documento demo (RED 0..150, BLUE
/// 150..240, GREEN 240..360) con handles de fuente a ambos lados:
/// cada clip lee desde el cuadro 20 de una fuente de 200. La cola
/// de A (cuadros fuente ≥170, fuera del clip) es plana Y=240 para
/// medir que la transición lee el handle real y no congela.
fn proyecto_nativo(dir: &Path) -> Project {
    let fuente = |nombre: &str, patron: &dyn Fn(usize, usize, usize) -> (u8, u8, u8)| {
        let mut bytes = format!("YUV4MPEG2 W{W} H{H} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
        for f in 0..200 {
            bytes.extend(b"FRAME\n");
            let mut y = vec![0u8; W * H];
            let mut u = vec![0u8; W * H / 4];
            let mut v = vec![0u8; W * H / 4];
            for yy in 0..H {
                for xx in 0..W {
                    let (py, pu, pv) = patron(f, xx, yy);
                    y[yy * W + xx] = py;
                    u[(yy / 2) * (W / 2) + xx / 2] = pu;
                    v[(yy / 2) * (W / 2) + xx / 2] = pv;
                }
            }
            bytes.extend(y);
            bytes.extend(u);
            bytes.extend(v);
        }
        let path = dir.join(nombre);
        fs::write(&path, bytes).unwrap();
        path
    };
    let a = fuente("a.y4m", &|f, x, _| {
        if f >= 170 {
            (240, 128, 128)
        } else {
            (40 + x as u8, 90, 170)
        }
    });
    let b = fuente("b.y4m", &|_, x, _| {
        (if (x / 8) % 2 == 0 { 60 } else { 200 }, 170, 90)
    });
    let c = fuente("c.y4m", &|_, _, _| (110, 128, 128));
    let mut wav = Cursor::new(Vec::new());
    douno_media_io::native::write_wav(
        &mut wav,
        &douno_media_io::native::Pcm {
            channels: 2,
            data: vec![0; 576_000 * 2],
        },
        576_000,
    )
    .unwrap();
    let music = dir.join("musica.wav");
    fs::write(&music, wav.into_inner()).unwrap();
    let asset = |id: &str, path: PathBuf| Asset {
        id: id.into(),
        path,
        map: ClipMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "e2e".into(),
            duration: 320_000,
            motion: vec![],
            scene_candidates: vec![],
            voice_candidates: vec![],
            has_audio: false,
        },
    };
    let clip = |id: u64, asset_id: &str, start_frame: u64, frames: u64| Clip {
        id,
        asset_id: asset_id.into(),
        start_frame,
        frames,
        source_start: 32_000,
        locked: false,
    };
    Project {
        schema: SCHEMA,
        seed: 1,
        tone: "e2e".into(),
        profile: OutputProfile {
            width: W as u32,
            height: H as u32,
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
        assets: vec![asset("a", a), asset("b", b), asset("c", c)],
        tracks: vec![Track {
            id: 1,
            kind: TrackKind::Video,
            clips: vec![clip(1, "a", 0, 150), clip(2, "b", 150, 90), clip(3, "c", 240, 120)],
        }],
        commands: vec![],
        notes: vec![],
        params: Default::default(),
    }
}

/// Planos Y de cada cuadro del Y4M producido.
fn lumas(path: &Path) -> Vec<Vec<u8>> {
    let bytes = fs::read(path).unwrap();
    let cabecera = bytes.iter().position(|b| *b == b'\n').unwrap() + 1;
    let cuadro = W * H * 3 / 2;
    let mut out = Vec::new();
    let mut pos = cabecera;
    while pos < bytes.len() {
        assert_eq!(&bytes[pos..pos + 6], b"FRAME\n");
        pos += 6;
        out.push(bytes[pos..pos + W * H].to_vec());
        pos += cuadro;
    }
    out
}

fn media_y(cuadro: &[u8]) -> f64 {
    cuadro.iter().map(|v| f64::from(*v)).sum::<f64>() / cuadro.len() as f64
}

fn pixeles_distintos(a: &[u8], b: &[u8]) -> usize {
    a.iter().zip(b).filter(|(x, y)| x.abs_diff(**y) > 4).count()
}

fn registro_transicion(f: &Fixture, kind: Kind) -> Edit {
    let spec = Spec {
        kind,
        duration: 11,
        align: Align::Center,
        ease: Ease::Linear,
        ..Default::default()
    };
    Edit::SetPrimitive {
        registro: primitivas::Registro::nuevo(
            "trans:red-blue".into(),
            "transition".into(),
            Some(RED.into()),
            Some(f.source(RED)),
            serde_json::json!({"a": RED, "b": BLUE, "spec": serde_json::to_value(spec).unwrap()}),
            vec![format!("transición {kind:?} de 11 cuadros entre rojo y azul")],
        )
        .unwrap(),
    }
}

#[test]
fn e2e_tracked_estabilizacion_transicion_a_salida_nativa() {
    let f = Fixture::new();
    f.unlock_blue();
    let mut rev = 1;

    // Máscara trackeada sobre RED: centro avanza, cuadro 5 perdido.
    let n = f.frames(RED);
    assert_eq!(n, 150);
    let steps: Vec<TrackedStep> = (0..n)
        .map(|i| {
            let accepted = i != 5;
            let at = if accepted { i } else { 4 };
            TrackedStep {
                frame: i,
                center_ppm: [300_000 + at as i32 * 1000, 500_000],
                score_milli: if accepted { 970 } else { 120 },
                margin_milli: if accepted { 400 } else { 5 },
                accepted,
            }
        })
        .collect();
    let mask = TrackedMask {
        seed_ppm: [300_000, 500_000],
        source_size: [320, 180],
        polygon_offsets_ppm: vec![
            [-100_000, -150_000],
            [100_000, -150_000],
            [100_000, 150_000],
            [-100_000, 150_000],
        ],
        feather_milli_px: 3000,
        expand_milli_px: 0,
        opacity: 1000,
        invert: false,
        params: TrackParams::default(),
        evidence_sha256: "d".repeat(64),
        steps,
    };
    rev = f.paso(
        rev,
        primitivas::op_mascara_trackeada(RED, &f.source(RED), &mask).unwrap(),
    );

    // Estabilización sobre BLUE: offset +0,10 en x, zoom 1,10.
    let frames_blue = f.frames(BLUE);
    assert_eq!(frames_blue, 90);
    rev = f.paso(
        rev,
        Edit::SetPrimitive {
            registro: primitivas::Registro::nuevo(
                "stab:blue".into(),
                "stabilization".into(),
                Some(BLUE.into()),
                Some(f.source(BLUE)),
                serde_json::json!({
                    "params": serde_json::to_value(
                        douno_linear_render::stabilize::StabilizeParams::default()
                    )
                    .unwrap(),
                    "offsets": vec![[100_000, 0]; frames_blue as usize],
                    "zoom_ppm": 1_100_000,
                    "jitter_before_milli": 7140,
                    "jitter_after_milli": 60,
                }),
                vec!["jitter 7.140 → 0.060 px/frame², zoom 1.10".into()],
            )
            .unwrap(),
        },
    );

    // Transición dissolve de 11 cuadros centrada en el corte 150.
    rev = f.paso(rev, registro_transicion(&f, Kind::Dissolve));
    let _ = rev;

    let view = commands::view(&f.journal()).unwrap();
    let opciones = primitivas::opciones_nativas_journal(&f.journal(), FRAMES, None).unwrap();
    assert_eq!(opciones.efectos.len(), 1);
    assert!(opciones.efectos[0].mascara_trackeada.is_some());
    assert_eq!(opciones.estabilizaciones.len(), 1);
    assert_eq!(opciones.transiciones.len(), 1);
    assert_eq!(opciones.transiciones[0].corte, 150);

    let p = proyecto_nativo(&f.0);
    let out = f.0.join("salida.y4m");
    let informe = douno_export::render_nativo_con(&p, &out, false, &opciones).unwrap();
    println!(
        "informe: cuadros {} muestras {} transiciones {} estabilizaciones {} efectos {}",
        informe.cuadros,
        informe.muestras,
        informe.transiciones,
        informe.estabilizaciones,
        informe.efectos_vfx
    );
    assert_eq!((informe.cuadros, informe.muestras), (360, 576_000));
    assert_eq!(informe.transiciones, 1);
    assert_eq!(informe.estabilizaciones, 1);
    assert_eq!(informe.efectos_vfx, 1);
    // QC del archivo producido.
    let y4m = douno_media_io::native::Y4m::open(&out).unwrap();
    assert_eq!(y4m.frame_count(), 360);
    let wav = douno_media_io::native::read_wav48(&out.with_extension("wav")).unwrap();
    assert_eq!(wav.data.len() / wav.channels as usize, 576_000);
    let con = lumas(&out);

    // Baselines: sin ninguna primitiva y sin solo la transición.
    // Baseline con los títulos horneados (E2) pero sin las
    // primitivas bajo prueba: byte a byte comparable.
    let mut opciones_base = opciones.clone();
    opciones_base.efectos.clear();
    opciones_base.estabilizaciones.clear();
    opciones_base.transiciones.clear();
    let sin_todo = f.0.join("sin-todo.y4m");
    douno_export::render_nativo_con(&p, &sin_todo, false, &opciones_base).unwrap();
    let base = lumas(&sin_todo);
    let mut opciones_sin_transicion = opciones.clone();
    opciones_sin_transicion.transiciones.clear();
    let sin_transicion = f.0.join("sin-transicion.y4m");
    douno_export::render_nativo_con(&p, &sin_transicion, false, &opciones_sin_transicion).unwrap();
    let sin_tr = lumas(&sin_transicion);

    // Máscara trackeada, cuadro 10: dentro del polígono (x≈50,
    // gradiente 40+x) conserva; fuera (x=150) negro. Cuadro 5
    // perdido declarado: capa no compuesta, negro entero.
    let fila = 45 * W;
    println!(
        "tracked f10: dentro Y={} fuera Y={} (base fuera {}); f5 media {:.1}",
        con[10][fila + 50],
        con[10][fila + 150],
        base[10][fila + 150],
        media_y(&con[5])
    );
    assert!((i32::from(con[10][fila + 50]) - 90).abs() <= 3);
    assert!(con[10][fila + 150] <= 17);
    assert!(base[10][fila + 150] >= 185);
    // Frame perdido: negro salvo el título gráfico del demo que
    // ahora sí se hornea en salida (E2); la fracción clara es
    // solo el texto, no la capa trackeada compuesta.
    let claros_5 = con[5].iter().filter(|&&y| y > 17).count();
    assert!(
        claros_5 < W * H / 20,
        "frame perdido no se compone (claros {claros_5})"
    );
    assert!(media_y(&base[5]) > 100.0);

    // Estabilización, cuadro 200 (BLUE): las franjas se desplazan
    // de forma medible; GREEN (300) queda byte a byte.
    let distintos_200 = pixeles_distintos(&con[200], &base[200]);
    println!(
        "estabilización f200: {distintos_200}/{} píxeles distintos; f300 idéntico {}",
        W * H,
        con[300] == base[300]
    );
    assert!(distintos_200 > W * H * 3 / 10);
    assert_eq!(con[300], base[300]);

    // Transición, ventana 145..156: extremos byte a byte contra el
    // render sin transición (mismo efecto/estabilización), centro
    // mezclado, y cola real de A (Y=240 fuera del clip) entrando
    // tras el corte en vez de un cuadro congelado.
    println!(
        "transición: f145 igual {} f155 igual {} f150 media {:.1} (sin {:.1}) \
         f153 media {:.1} f160 media {:.1} f147 distintos {}",
        con[145] == sin_tr[145],
        con[155] == sin_tr[155],
        media_y(&con[150]),
        media_y(&sin_tr[150]),
        media_y(&con[153]),
        media_y(&con[160]),
        pixeles_distintos(&con[147], &sin_tr[147])
    );
    assert_eq!(con[145], sin_tr[145], "extremo inicial exacto");
    assert_eq!(con[155], sin_tr[155], "extremo final exacto");
    assert!(pixeles_distintos(&con[150], &sin_tr[150]) > W * H / 2);
    assert!(
        media_y(&con[153]) > media_y(&con[160]) + 8.0,
        "la cola real de A aclara el cuadro 153"
    );
    assert!(
        pixeles_distintos(&con[147], &sin_tr[147]) > 500,
        "el entrante ya compone antes del corte (handle previo)"
    );
}

#[test]
fn e2e_abstenciones_nombradas_sin_archivos() {
    let f = Fixture::new();
    f.unlock_blue();
    let mut rev = 1;

    // Morfosis (Flow) compone en salida con flujo estimado en el
    // corte (E1: menú 32/32); antes se abstenía nombrándola.
    rev = f.paso(rev, registro_transicion(&f, Kind::Flow));
    let view = commands::view(&f.journal()).unwrap();
    let opciones = primitivas::opciones_nativas_journal(&f.journal(), FRAMES, None).unwrap();
    assert_eq!(opciones.transiciones.len(), 1);
    let p = proyecto_nativo(&f.0);
    let out = f.0.join("morfosis.y4m");
    let informe = douno_export::render_nativo_con(&p, &out, false, &opciones).unwrap();
    assert_eq!(informe.transiciones, 1, "Flow compone en salida");
    assert!(out.exists());
    rev = f.paso(rev, Edit::RemovePrimitive { id: "trans:red-blue".into() });

    // Fundido de entrega + transición aprobada: doble transición.
    rev = f.paso(rev, registro_transicion(&f, Kind::Dissolve));
    rev = f.paso(
        rev,
        primitivas::op_entrega_nativa(&primitivas::EntregaNativa {
            fundido_cruzado_cuadros: 9,
            ..Default::default()
        })
        .unwrap(),
    );
    let view = commands::view(&f.journal()).unwrap();
    let err = primitivas::opciones_nativas(&view.document, FRAMES, None).unwrap_err();
    println!("abstención doble transición: {err}");
    assert!(err.to_string().contains("doble transición"), "{err}");
    rev = f.paso(rev, Edit::RemovePrimitive { id: "entrega:nativa".into() });

    // Keyframes de título gráfico: sin proyecto original el
    // puente se abstiene nombrando el item; con él, hornea.
    use douno_linear_render::title_keyframes::{Interp, ParamKey, TitleKeyframes};
    let title = format!("g:{}", &RED[2..]);
    let n = f.frames(&title);
    let key = |frame, value_milli, interp| ParamKey { frame, value_milli, interp };
    let keys = TitleKeyframes {
        x: vec![key(0, -300, Interp::Linear), key(n - 1, 300, Interp::Linear)],
        y: vec![],
        opacity: vec![],
        scale: vec![],
    };
    rev = f.paso(rev, primitivas::op_titulo_keyframes(&title, &keys).unwrap());
    let _ = rev;
    let view = commands::view(&f.journal()).unwrap();
    let err = primitivas::opciones_nativas(&view.document, FRAMES, None).unwrap_err();
    println!("abstención título: {err}");
    assert!(err.to_string().contains("keyframes del título gráfico"), "{err}");
    assert!(err.to_string().contains(&title), "{err}");
    let opciones = primitivas::opciones_nativas_journal(&f.journal(), FRAMES, None).unwrap();
    assert!(
        !opciones.capas_motion.is_empty(),
        "título gráfico con keyframes horneado como capas motion"
    );
}
