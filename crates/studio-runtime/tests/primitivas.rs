//! Segunda ola: primitivas como operaciones reales del journal.
//! Aplicar → undo restaura el hash exacto → redo reaplica; digest alterado
//! rechaza; motivos visibles en preview/list.
use douno_studio::{
    commands::{self, Action, Edit, Request},
    migration, primitivas,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
const RED: &str = "v:8cf4422ae61ce38038243bbb";
const BLUE: &str = "v:bfecacfbe2360231c1f4ce0f";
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
            "studio-primitivas-{}-{}",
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
    fn request(&self, rev: u64, id: &str, change: Action) -> douno_studio::Result<commands::Receipt> {
        commands::commit(&self.journal(), Request { expected_revision: rev, request_id: id.into(), change })
    }
    fn status(&self) -> commands::Status {
        commands::status(&self.journal()).unwrap()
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
        let douno_core::project_v2::Source::Media(sha) = &item.source else { panic!("media") };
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
    /// Aplica con preview+aprobación y comprueba undo exacto / redo.
    fn aplicar_undo_redo(&self, rev: u64, op: Edit) -> commands::Receipt {
        let before = self.status();
        assert_eq!(before.revision, rev);
        let preview = primitivas::preview(&self.journal(), &op).unwrap();
        let motivos = preview["motivos"].as_array().unwrap();
        assert!(!motivos.is_empty() && motivos.iter().all(|m| !m.as_str().unwrap().is_empty()));
        let approval = preview["approval_sha256"].as_str().unwrap().to_string();
        // Digest de aprobación alterado: rechaza sin publicar.
        assert!(primitivas::commit(&self.journal(), op.clone(), &"0".repeat(64)).is_err());
        assert_eq!(self.status().revision, rev);
        let out = primitivas::commit(&self.journal(), op, &approval).unwrap();
        let receipt: commands::Receipt = serde_json::from_value(out["receipt"].clone()).unwrap();
        assert_eq!(receipt.revision, rev + 1);
        assert!(!receipt.affected_items.is_empty(), "recibo sin afectados");
        self.request(rev + 1, &format!("undo-{rev}"), Action::Undo).unwrap();
        assert_eq!(self.status().document_sha256, before.document_sha256, "undo no exacto");
        self.request(rev + 2, &format!("redo-{rev}"), Action::Redo).unwrap();
        assert_eq!(self.status().document_sha256, receipt.document_sha256, "redo no reaplica");
        receipt
    }
}

fn registro(
    id: &str,
    clase: &str,
    item: Option<&str>,
    source: Option<String>,
    payload: serde_json::Value,
    motivos: Vec<String>,
) -> Edit {
    Edit::SetPrimitive {
        registro: primitivas::Registro::nuevo(
            id.into(),
            clase.into(),
            item.map(str::to_string),
            source,
            payload,
            motivos,
        )
        .unwrap(),
    }
}

#[test]
fn keying_journal_undo_redo_y_digest() {
    let f = Fixture::new();
    let op = registro(
        "keying:red",
        "keying",
        Some(RED),
        Some(f.source(RED)),
        serde_json::to_value(douno_linear_render::keying::Keyer::default()).unwrap(),
        vec!["pantalla verde: keying croma con despill en fleco opaco".into()],
    );
    let receipt = f.aplicar_undo_redo(0, op.clone());
    assert_eq!(receipt.affected_items, vec![RED.to_string()]);
    let lista = primitivas::list(&f.journal()).unwrap();
    assert_eq!(lista["primitivas"][0]["clase"], "keying");
    assert!(lista["primitivas"][0]["motivos"][0].as_str().unwrap().contains("despill"));
    // Registro con digest alterado: el journal lo rechaza al aplicar.
    let Edit::SetPrimitive { mut registro } = op else { unreachable!() };
    registro.motivos.push("motivo no aprobado".into());
    assert!(f
        .request(3, "alterado", Action::Edit { ops: vec![Edit::SetPrimitive { registro }] })
        .is_err());
    assert_eq!(f.status().revision, 3);
    // Quitar la primitiva también es reversible.
    f.aplicar_undo_redo(3, Edit::RemovePrimitive { id: "keying:red".into() });
    assert!(primitivas::list(&f.journal()).unwrap()["primitivas"].as_array().unwrap().is_empty());
}

#[test]
fn mascara_tracking_freeze_estabilizacion_journal() {
    let f = Fixture::new();
    let sha = f.source(RED);
    let mask = douno_linear_render::mask_fx::FeatherMask {
        shape: douno_linear_render::vfx::Roto {
            keys: vec![douno_linear_render::vfx::RotoKey {
                frame: 0,
                points: vec![[0.2, 0.2], [0.8, 0.2], [0.8, 0.8], [0.2, 0.8]],
            }],
            feather: 0.,
            invert: false,
        },
        feather_milli_px: 4000,
        expand_milli_px: 0,
        opacity: 1000,
    };
    f.aplicar_undo_redo(
        0,
        registro(
            "mask:red",
            "feather_mask",
            Some(RED),
            Some(sha.clone()),
            serde_json::to_value(mask).unwrap(),
            vec!["máscara con feather isótropo de 4 px".into()],
        ),
    );
    f.aplicar_undo_redo(
        3,
        registro(
            "track:red",
            "tracking",
            Some(RED),
            Some(sha.clone()),
            serde_json::json!({"seed_ppm":[400000,400000,200000,200000],"search_px":32,"patch_radius":8,"evidence_sha256":"a".repeat(64)}),
            vec!["semilla NCC con evidencia; la máscara resultante entra como temporal".into()],
        ),
    );
    // Freeze: rampa τ con velocidad 0; reverse: velocidad -1.
    for (rev, rate, motivo) in [(6, 0.0, "freeze en el primer frame"), (9, -1.0, "reverse exacto por τ")] {
        f.aplicar_undo_redo(
            rev,
            registro(
                "retime:red",
                "freeze_reverse",
                Some(RED),
                Some(sha.clone()),
                serde_json::json!({"keys":[{"frame":0,"rate":rate}]}),
                vec![motivo.into()],
            ),
        );
    }
    // Estabilización sobre BLUE (90 frames ≤ 120 del Stabilizer): desbloquear antes.
    f.request(12, "unlock", Action::Edit { ops: vec![Edit::SetLocked { id: BLUE.into(), locked: false }] })
        .unwrap();
    let frames = f.frames(BLUE);
    f.aplicar_undo_redo(
        13,
        registro(
            "stab:blue",
            "stabilization",
            Some(BLUE),
            Some(f.source(BLUE)),
            serde_json::json!({
                "params": serde_json::to_value(douno_linear_render::stabilize::StabilizeParams::default()).unwrap(),
                "offsets": vec![[0, 0]; frames as usize],
                "zoom_ppm": 1_050_000,
                "jitter_before_milli": 7140,
                "jitter_after_milli": 60,
            }),
            vec!["jitter 7.140 → 0.060 px/frame², zoom 1.05".into()],
        ),
    );
}

#[test]
fn transicion_aprobada_escribe_puente_y_se_quita() {
    let f = Fixture::new();
    f.request(0, "unlock", Action::Edit { ops: vec![Edit::SetLocked { id: BLUE.into(), locked: false }] })
        .unwrap();
    let spec = douno_linear_render::dissolve::Spec {
        kind: douno_linear_render::dissolve::Kind::Geodesic,
        duration: 10,
        ..Default::default()
    };
    f.aplicar_undo_redo(
        1,
        registro(
            "trans:red-blue",
            "transition",
            Some(RED),
            Some(f.source(RED)),
            serde_json::json!({"a": RED, "b": BLUE, "spec": serde_json::to_value(spec).unwrap()}),
            vec!["barrido geodésico de 10 frames entre rojo y azul".into()],
        ),
    );
    let view = commands::view(&f.journal()).unwrap();
    assert_eq!(
        douno_studio::transitions::cuts(&view.document).unwrap().get(RED),
        Some(&douno_studio::transitions::Corte { b: BLUE.to_string(), spec, morph: None }),
        "el puente real es el aprobado"
    );
    f.aplicar_undo_redo(4, Edit::RemovePrimitive { id: "trans:red-blue".into() });
    let view = commands::view(&f.journal()).unwrap();
    assert!(douno_studio::transitions::cuts(&view.document).unwrap().is_empty());
}

#[test]
fn limpieza_estilo_y_corrientes_journal() {
    let f = Fixture::new();
    // Limpieza de diálogo de un clic con motivos por etapa.
    let op = primitivas::op_limpieza_dialogo().unwrap();
    let preview = primitivas::preview(&f.journal(), &op).unwrap();
    assert!(preview["motivos"].as_array().unwrap().len() >= 4);
    f.aplicar_undo_redo(0, op);

    // Estilo por referencia: perfil desde señal sintética + material propio.
    let rojo = vec![200u8, 40, 40].repeat(16 * 16);
    let azul = vec![40u8, 40, 200].repeat(16 * 16);
    let frames: Vec<douno_style_reference::Frame> = (0..60)
        .map(|i| douno_style_reference::Frame { rgb: if i < 30 { &rojo } else { &azul } })
        .collect();
    let video = douno_style_reference::VideoSignal {
        width: 16,
        height: 16,
        fps: douno_style_reference::Rational::new(30, 1),
        frames: &frames,
    };
    let analysis = douno_style_reference::analyze_reference(
        &video,
        None,
        &douno_style_reference::AnalyzeConfig::default(),
    )
    .unwrap();
    let profile = douno_style_reference::StyleProfile::from_analysis("sintetico", &analysis);
    let material = serde_json::json!({
        "clips": [
            {"id": RED, "duration_s": 5.0, "mean_color": {"r": 0.7, "g": 0.2, "b": 0.2}, "palette": [], "energy": 0.5},
            {"id": BLUE, "duration_s": 3.0, "mean_color": {"r": 0.2, "g": 0.2, "b": 0.7}, "palette": [], "energy": 0.5}
        ],
        "source_audio": {"integrated_lufs": -23.0, "loudness_range_lu": 8.0, "sample_peak_dbfs": -3.0, "crest_factor_db": 12.0},
        "source_mean": {"r": 0.45, "g": 0.2, "b": 0.45},
        "source_luma_std": 0.2,
        "target_duration_s": 4.0
    });
    let op = primitivas::op_estilo(&serde_json::to_value(&profile).unwrap(), &material).unwrap();
    f.aplicar_undo_redo(3, op);

    // Corrientes: flujo de un clic sobre material sintético determinista.
    let (referencia, material) = douno_corrientes::flujo::sintetico(1);
    let op = primitivas::op_corrientes(
        &serde_json::to_value(&referencia).unwrap(),
        &serde_json::to_value(&material).unwrap(),
        "horizontal",
    )
    .unwrap();
    let preview = primitivas::preview(&f.journal(), &op).unwrap();
    let motivos = preview["motivos"].as_array().unwrap();
    assert!(motivos.iter().any(|m| m.as_str().unwrap().contains("DPM")), "{motivos:?}");
    f.aplicar_undo_redo(6, op);
    assert_eq!(primitivas::list(&f.journal()).unwrap()["primitivas"].as_array().unwrap().len(), 3);
}

#[test]
fn proyecto_previo_sin_primitivas_carga_igual() {
    // Compatibilidad: el journal de la primera ola (sin la clave nueva)
    // se lee con cero primitivas y su hash no cambia por esta ola.
    let f = Fixture::new();
    assert!(primitivas::list(&f.journal()).unwrap()["primitivas"].as_array().unwrap().is_empty());
    let view = commands::view(&f.journal()).unwrap();
    assert!(view.document.settings.get(primitivas::KEY).is_none());
    // La clave reservada no puede venir en el baseline V1.
    let mut doc: serde_json::Value =
        serde_json::from_slice(&fs::read(f.0.join("production.studio.json")).unwrap()).unwrap();
    doc[primitivas::KEY] = serde_json::json!([]);
    fs::write(f.0.join("production.studio.json"), serde_json::to_vec(&doc).unwrap()).unwrap();
    assert!(migration::migrate(&f.0.join("production.studio.json"), &f.0.join("v2b.json")).is_err());
}

#[test]
fn cli_primitivas_preview_commit() {
    let f = Fixture::new();
    let bin = env!("CARGO_BIN_EXE_douno-studio");
    let out = std::process::Command::new(bin).arg("primitivas-limpieza-dialogo").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let op_path = f.0.join("op.json");
    fs::write(&op_path, &out.stdout).unwrap();
    let out = std::process::Command::new(bin)
        .args(["primitivas-preview"])
        .arg(f.journal())
        .arg(&op_path)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let preview: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(!preview["motivos"].as_array().unwrap().is_empty());
    assert_eq!(f.status().revision, 0, "preview no publica");
    let approval = preview["approval_sha256"].as_str().unwrap();
    let out = std::process::Command::new(bin)
        .args(["primitivas-commit"])
        .arg(f.journal())
        .arg(&op_path)
        .arg(approval)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(f.status().revision, 1);
    let out = std::process::Command::new(bin)
        .args(["primitivas-list"])
        .arg(f.journal())
        .output()
        .unwrap();
    let lista: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(lista["primitivas"][0]["clase"], "audio_cleanup");
}

#[test]
fn mascara_trackeada_journal_undo_redo_y_abstencion() {
    use douno_linear_render::tracked_mask::{TrackedMask, TrackedStep};
    use douno_linear_render::tracking::TrackParams;
    let f = Fixture::new();
    let n = f.frames(RED);
    // Trayectoria medida sintética: centro avanza, frame 5 perdido
    // declarado (centro = último aceptado, score bajo).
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
    assert!(mask.valid());
    assert_eq!(mask.lost_frames(), vec![5]);
    let op = primitivas::op_mascara_trackeada(RED, &f.source(RED), &mask).unwrap();
    let preview = primitivas::preview(&f.journal(), &op).unwrap();
    let motivos = preview["motivos"].as_array().unwrap();
    assert!(
        motivos.iter().any(|m| m.as_str().unwrap().contains("abstención declarada en 1 frame")),
        "{motivos:?}"
    );
    let receipt = f.aplicar_undo_redo(0, op);
    assert_eq!(receipt.affected_items, vec![RED.to_string()]);
    let lista = primitivas::list(&f.journal()).unwrap();
    assert_eq!(lista["primitivas"][0]["clase"], "tracked_mask");
    assert_eq!(lista["primitivas"][0]["payload"]["steps"].as_array().unwrap().len() as u64, n);
    // Trayectoria que no cubre el clip: el journal rechaza.
    let mut corta = mask.clone();
    corta.steps.truncate(3);
    let op = primitivas::op_mascara_trackeada(RED, &f.source(RED), &corta).unwrap();
    assert!(f.request(3, "corta", Action::Edit { ops: vec![op] }).is_err());
    assert_eq!(f.status().revision, 3);
}

#[test]
fn titulo_keyframes_journal_render_y_undo() {
    use douno_linear_render::title_keyframes::{Interp, ParamKey, TitleKeyframes};
    let f = Fixture::new();
    let title = format!("g:{}", &RED[2..]);
    let n = f.frames(&title);
    let start = {
        let view = commands::view(&f.journal()).unwrap();
        view.document
            .sequence
            .tracks
            .iter()
            .flat_map(|t| &t.items)
            .find(|i| i.id == title)
            .unwrap()
            .timeline
            .start
            .ticks as u64
    };
    let key = |frame, value_milli, interp| ParamKey { frame, value_milli, interp };
    let keys = TitleKeyframes {
        x: vec![key(0, -300, Interp::Linear), key(n - 1, 300, Interp::Linear)],
        y: vec![],
        // Opacidad 0 en todo el título: el proof debe diferir del base.
        opacity: vec![key(0, 0, Interp::Smooth), key(n - 1, 0, Interp::Linear)],
        scale: vec![key(0, 500, Interp::Smooth), key(n - 1, 1500, Interp::Linear)],
    };
    assert!(keys.valid(Some(n)));
    let r = douno_studio::Runner::default();
    let mid = start + n / 2;
    let base = f.0.join("kf-base.ppm");
    douno_studio::sequence::proof(&f.journal(), mid, 160, &base, &r).unwrap();
    let op = primitivas::op_titulo_keyframes(&title, &keys).unwrap();
    let preview = primitivas::preview(&f.journal(), &op).unwrap();
    let motivos = preview["motivos"].as_array().unwrap();
    assert!(
        motivos.iter().any(|m| m.as_str().unwrap().contains("tiempo propio τ(t)")),
        "{motivos:?}"
    );
    let receipt = f.aplicar_undo_redo(0, op);
    assert_eq!(receipt.affected_items, vec![title.clone()]);
    let after = f.0.join("kf-after.ppm");
    douno_studio::sequence::proof(&f.journal(), mid, 160, &after, &r).unwrap();
    assert_ne!(fs::read(&base).unwrap(), fs::read(&after).unwrap(), "render consume los keyframes");
    let lista = primitivas::list(&f.journal()).unwrap();
    assert_eq!(lista["primitivas"][0]["clase"], "title_keyframes");
    // Keyframe fuera de la duración del item: el journal rechaza.
    let mut fuera = keys.clone();
    fuera.x[1].frame = n;
    let op = primitivas::op_titulo_keyframes(&title, &fuera).unwrap();
    assert!(f.request(3, "fuera", Action::Edit { ops: vec![op] }).is_err());
    assert_eq!(f.status().revision, 3);
}

#[test]
fn cli_mascara_trackeada_abstencion_en_clip_plano() {
    // El clip rojo del demo es plano: la superficie decodifica el clip
    // entero y se abstiene explícita (<50% confianza), sin op y sin
    // tocar el journal.
    let f = Fixture::new();
    let bin = env!("CARGO_BIN_EXE_douno-studio");
    let out = std::process::Command::new(bin)
        .args(["primitivas-mascara-trackeada"])
        .arg(f.journal())
        .arg(RED)
        .output()
        .unwrap();
    assert!(!out.status.success(), "clip plano no produce propuesta");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("abstención"), "{stderr}");
    assert_eq!(f.status().revision, 0, "la abstención no publica nada");
    eprintln!("MASCARA-CLI abstención: {}", stderr.trim());
}

/// Clip sintético codificado con FFmpeg (textura en movimiento conocido
/// 0.3,-0.15 px/frame, 160x90, 180 frames) como fuente del journal:
/// la superficie CLI genera la op, preview/commit la aplican y el undo
/// restaura el hash exacto. Ignored: requiere ffmpeg en PATH.
#[test]
#[ignore = "requiere ffmpeg"]
fn cli_mascara_trackeada_clip_sintetico_ffmpeg() {
    let dir = std::env::temp_dir().join(format!(
        "studio-mascara-sintetica-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo");
    for name in ["blue.mp4", "green.mp4", "music.wav", "production.studio.json"] {
        fs::copy(demo.join(name), dir.join(name)).unwrap();
    }
    // Frames grises crudos con la textura determinista de las pruebas
    // unitarias, trasladada; FFmpeg los codifica a H.264.
    let texture = |x: f64, y: f64| -> u8 {
        let hash = |i: i64, j: i64| -> f64 {
            let mut n = (i as u32).wrapping_mul(0x9e3779b9) ^ (j as u32).wrapping_mul(0x85ebca6b);
            n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
            n = (n ^ (n >> 15)).wrapping_mul(0x846ca68b);
            ((n ^ (n >> 16)) % 251) as f64
        };
        let (gx, gy) = (x / 4., y / 4.);
        let (i, j) = (gx.floor() as i64, gy.floor() as i64);
        let (fx, fy) = (gx - i as f64, gy - j as f64);
        let top = hash(i, j) * (1. - fx) + hash(i + 1, j) * fx;
        let bottom = hash(i, j + 1) * (1. - fx) + hash(i + 1, j + 1) * fx;
        (top * (1. - fy) + bottom * fy).round() as u8
    };
    let (w, h, n) = (160usize, 90usize, 180usize);
    let mut raw = Vec::with_capacity(w * h * n);
    for f in 0..n {
        for i in 0..w * h {
            raw.push(texture(
                (i % w) as f64 + 80. - 0.3 * f as f64,
                (i / w) as f64 + 80. + 0.15 * f as f64,
            ));
        }
    }
    fs::write(dir.join("sintetico.raw"), &raw).unwrap();
    let ffmpeg = std::env::var("DOUNO_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
    let out = std::process::Command::new(&ffmpeg)
        .args([
            "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "gray",
            "-s", "160x90", "-r", "30", "-i",
        ])
        .arg(dir.join("sintetico.raw"))
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "10", "-g", "30"])
        .arg(dir.join("red.mp4"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "ffmpeg sintético: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    // La identidad del shot sintético sustituye a la del rojo plano.
    let sha = douno_studio::hash(&dir.join("red.mp4")).unwrap();
    let item = format!("v:{}", &sha[..24]);
    let mut doc: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.join("production.studio.json")).unwrap()).unwrap();
    doc["shots"][0]["sha256"] = serde_json::json!(sha);
    doc["shots"][0]["id"] = serde_json::json!(&sha[..24]);
    doc["shots"][0]["has_audio"] = serde_json::json!(false);
    doc["shots"][0]["dialogue"] = serde_json::json!(false);
    fs::write(dir.join("production.studio.json"), serde_json::to_vec(&doc).unwrap()).unwrap();
    migration::migrate(&dir.join("production.studio.json"), &dir.join("v2.json")).unwrap();
    commands::init(&dir.join("v2.json"), &dir.join("journal")).unwrap();
    let journal = dir.join("journal");
    // Semilla aprobada en el centro (80,45) px.
    fs::write(dir.join("semilla.json"), br#"{"seed_ppm":[500000,500000]}"#).unwrap();
    let bin = env!("CARGO_BIN_EXE_douno-studio");
    let out = std::process::Command::new(bin)
        .args(["primitivas-mascara-trackeada"])
        .arg(&journal)
        .arg(&item)
        .arg(dir.join("semilla.json"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "superficie CLI: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(stderr.contains("decodificado el clip entero: 150 frames"), "{stderr}");
    let op: Edit = serde_json::from_slice(&out.stdout).unwrap();
    let Edit::SetPrimitive { registro } = &op else { panic!("op de primitiva") };
    assert_eq!(registro.clase, "tracked_mask");
    let steps = registro.payload["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 150, "un paso por frame del clip");
    let accepted = steps.iter().filter(|s| s["accepted"].as_bool().unwrap()).count();
    let lost: Vec<u64> = steps
        .iter()
        .filter(|s| !s["accepted"].as_bool().unwrap())
        .map(|s| s["frame"].as_u64().unwrap())
        .collect();
    eprintln!(
        "MASCARA-CLI sintético accepted={accepted}/150 lost={lost:?} motivos={}",
        registro.motivos.len()
    );
    assert!(accepted * 2 >= 150, "confianza suficiente: {accepted}/150");
    // Centro final cerca de la verdad: (80+0.3·149, 45-0.15·149) px.
    let last = steps.iter().rev().find(|s| s["accepted"].as_bool().unwrap()).unwrap();
    let cx = last["center_ppm"][0].as_i64().unwrap() as f64 / 1e6 * 160.;
    let cy = last["center_ppm"][1].as_i64().unwrap() as f64 / 1e6 * 90.;
    let f_last = last["frame"].as_u64().unwrap() as f64;
    let err = (cx - (80. + 0.3 * f_last)).hypot(cy - (45. - 0.15 * f_last));
    eprintln!("MASCARA-CLI centro final ({cx:.2},{cy:.2}) err={err:.3}px");
    assert!(err < 1.5, "centro final err {err}px");
    // Preview no publica; commit con digest aplica; undo exacto.
    let before = commands::status(&journal).unwrap();
    let preview = primitivas::preview(&journal, &op).unwrap();
    assert_eq!(commands::status(&journal).unwrap().revision, before.revision);
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    primitivas::commit(&journal, op, &approval).unwrap();
    let lista = primitivas::list(&journal).unwrap();
    assert_eq!(lista["primitivas"][0]["clase"], "tracked_mask");
    let undo = commands::commit(
        &journal,
        Request { expected_revision: before.revision + 1, request_id: "undo-mascara".into(), change: Action::Undo },
    )
    .unwrap();
    assert_eq!(undo.document_sha256, before.document_sha256, "undo exacto");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn titulo_espacial_con_keyframes_compone_y_undo_exacto() {
    use douno_linear_render::title_keyframes::{Interp, ParamKey, TitleKeyframes};
    use douno_studio::typography::kinetic as kt;
    let f = Fixture::new();
    let r = douno_studio::Runner::default();
    let id = "g:3d:kf".to_string();
    let hash = kt::journal_font_digest(&f.journal()).unwrap();
    f.request(
        0,
        "create-spatial-kf",
        Action::Edit {
            ops: vec![Edit::CreateTitle {
                id: id.clone(),
                owner: RED.into(),
                text: "O".into(),
                start_frame: 10,
                frames: 60,
                font_sha256: hash.clone(),
            }],
        },
    )
    .unwrap();
    let mut style = kt::Style::default();
    style.font_sha256 = Some(hash);
    style.size = 300;
    style.rgb = [220, 190, 100];
    style.spatial = Some(douno_linear_render::spatial_title::Config::default());
    f.request(1, "extrude-kf", Action::Edit { ops: vec![Edit::SetTitleStyle { id: id.clone(), style }] })
        .unwrap();
    // Proof del título espacial sin keyframes (frame local 30).
    let base = f.0.join("spatial-kf-base.ppm");
    douno_studio::sequence::proof(&f.journal(), 40, 160, &base, &r).unwrap();
    // Keyframes sobre el título espacial: antes se rechazaban en
    // prepare; ahora la transformada entra en la malla. Opacidad 0 en
    // todo el título + desplazamiento x: el proof debe diferir.
    let key = |frame, value_milli, interp| ParamKey { frame, value_milli, interp };
    let keys = TitleKeyframes {
        x: vec![key(0, -300, Interp::Linear), key(59, 300, Interp::Linear)],
        y: vec![],
        opacity: vec![key(0, 0, Interp::Smooth), key(59, 0, Interp::Linear)],
        scale: vec![key(0, 500, Interp::Smooth), key(59, 1500, Interp::Linear)],
    };
    assert!(keys.valid(Some(60)));
    assert_eq!(keys.at_tau(0.).x_milli, Some(-300.));
    assert_eq!(keys.at_tau(59.).x_milli, Some(300.));
    let op = primitivas::op_titulo_keyframes(&id, &keys).unwrap();
    let receipt = f.aplicar_undo_redo(2, op);
    assert_eq!(receipt.affected_items, vec![id.clone()]);
    let after = f.0.join("spatial-kf-after.ppm");
    douno_studio::sequence::proof(&f.journal(), 40, 160, &after, &r).unwrap();
    assert_ne!(
        fs::read(&base).unwrap(),
        fs::read(&after).unwrap(),
        "render espacial consume los keyframes (opacidad 0 apaga la malla)"
    );
    let lista = primitivas::list(&f.journal()).unwrap();
    assert_eq!(lista["primitivas"][0]["clase"], "title_keyframes");
    eprintln!(
        "SPATIAL-KF journal proof base={}B after={}B rev={}",
        fs::metadata(&base).unwrap().len(),
        fs::metadata(&after).unwrap().len(),
        f.status().revision
    );
}
