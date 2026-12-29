//! Cuarta ola, paquete 3 (WSOLA): τ no identidad del plan de corrientes
//! se aplica escalando la secuencia y estirando el diálogo con WSOLA
//! determinista en la mezcla journalada; fuera del rango seguro
//! [0,5×, 2×] se abstiene con la razón precisa. Material demo sintético
//! (360 frames = 576 000 muestras), sin red.
use douno_studio::{commands, migration, primitivas, sequence_audio, Runner};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

const BLUE: &str = "v:bfecacfbe2360231c1f4ce0f";

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Fixture {
    fn demo(tag: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "studio-wsola-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo");
        for name in ["red.mp4", "blue.mp4", "green.mp4", "music.wav", "production.studio.json"] {
            fs::copy(demo.join(name), p.join(name)).unwrap();
        }
        migration::migrate(&p.join("production.studio.json"), &p.join("v2.json")).unwrap();
        commands::init(&p.join("v2.json"), &p.join("journal")).unwrap();
        Self(p)
    }
    fn journal(&self) -> PathBuf {
        self.0.join("journal")
    }
}

/// Quita títulos y desbloquea BLUE: el montaje demo queda calificable.
fn preparar(f: &Fixture) -> u64 {
    let view = commands::view(&f.journal()).unwrap();
    let titulos: Vec<String> = view
        .document
        .sequence
        .tracks
        .iter()
        .filter(|t| t.role == douno_core::project_v2::Role::Graphics)
        .flat_map(|t| t.items.iter().map(|i| i.id.clone()))
        .collect();
    let mut rev = view.status.revision;
    if !titulos.is_empty() {
        commands::commit(
            &f.journal(),
            commands::Request {
                expected_revision: rev,
                request_id: "quitar-titulos".into(),
                change: commands::Action::Edit {
                    ops: titulos
                        .into_iter()
                        .map(|id| commands::Edit::DeleteTitle { id })
                        .collect(),
                },
            },
        )
        .unwrap();
        rev += 1;
    }
    commands::commit(
        &f.journal(),
        commands::Request {
            expected_revision: rev,
            request_id: "desbloquear-blue".into(),
            change: commands::Action::Edit {
                ops: vec![commands::Edit::SetLocked { id: BLUE.into(), locked: false }],
            },
        },
    )
    .unwrap();
    rev + 1
}

/// Referencia de `duracion_ref` muestras frente al material demo de
/// 576 000: la velocidad τ pedida es 576000/duracion_ref.
fn op_con_referencia(duracion_ref: u64) -> commands::Edit {
    let duracion = 360 * 1600u64;
    let referencia = douno_corrientes::flujo::Referencia {
        ritmo: douno_corrientes::respira::ReferenciaRitmo {
            duraciones_plano: vec![96000; 6],
            pausas: vec![12000],
            energia: vec![0.5; 6],
        },
        paleta: douno_corrientes::iris::Paleta { mediana_lineal: [0.30, 0.22, 0.16] },
        duracion: duracion_ref,
    };
    let material = douno_corrientes::flujo::Material {
        candidatos: (1..duracion / 24000)
            .map(|k| douno_corrientes::geodesica::Candidato {
                muestra: k * 24000,
                distancia_beat: 0,
                discontinuidad_audio: 0.1,
                salto_movimiento: 0.1,
                repeticion: 0.0,
                confianza: 0.95,
                dialogo_protegido: false,
            })
            .collect(),
        duracion,
        paleta: douno_corrientes::iris::Paleta { mediana_lineal: [0.18, 0.20, 0.24] },
        medicion: douno_corrientes::sonido::MedicionAudio {
            integrado_lufs: Some(-21.0),
            pico_dbfs: -9.0,
            dc: [0.0, 0.0],
        },
        frases: vec![],
    };
    primitivas::op_corrientes(
        &serde_json::to_value(&referencia).unwrap(),
        &serde_json::to_value(&material).unwrap(),
        "horizontal",
    )
    .unwrap()
}

fn motivos(preview: &serde_json::Value) -> Vec<String> {
    preview["motivos_abstencion"]
        .as_array()
        .map(|a| a.iter().filter_map(|m| m.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

#[test]
fn tau_en_rango_escala_estira_y_undo_exacto() {
    let f = Fixture::demo("en-rango");
    let rev = preparar(&f);
    let before = commands::status(&f.journal()).unwrap();
    // Referencia de 10 s frente a material de 12 s: τ a 1,2×.
    let op = op_con_referencia(480_000);
    let preview = primitivas::preview_aplicar(&f.journal(), &op).unwrap();
    assert_eq!(preview["califica"], true, "{preview}");
    let tau = &preview["aplicacion"]["tau"];
    assert!((tau["velocidad_media"].as_f64().unwrap() - 1.2).abs() < 1e-9, "{tau}");
    assert_eq!(tau["frames_nuevos"], 300);
    assert_eq!(tau["muestras_salida"], 480_000);
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    assert!(primitivas::commit_aplicar(&f.journal(), op.clone(), &"0".repeat(64)).is_err());
    let out = primitivas::commit_aplicar(&f.journal(), op, &approval).unwrap();
    assert_eq!(out["receipt"]["revision"], rev + 1, "una sola transacción");

    let view = commands::view(&f.journal()).unwrap();
    assert_eq!(view.document.sequence.frames, 300, "360 → 300 frames a 1,2×");
    assert_eq!(view.document.sequence.samples, 480_000);
    // Estiramiento journalado con la rampa exacta.
    let estiramiento = primitivas::estiramiento(&view.document).unwrap().unwrap();
    assert_eq!(estiramiento.nodos, vec![(0, 0), (480_000, 576_000)]);
    // Un freeze_reverse por clip de vídeo, todos a 1,2×.
    let registros = primitivas::read(&view.document).unwrap();
    let ramps: Vec<_> = registros.iter().filter(|r| r.clase == "freeze_reverse").collect();
    let clips_video = view
        .document
        .sequence
        .tracks
        .iter()
        .filter(|t| t.role == douno_core::project_v2::Role::Video)
        .map(|t| t.items.len())
        .sum::<usize>();
    assert_eq!(ramps.len(), clips_video, "un retime por clip de vídeo");
    for r in &ramps {
        let rate = r.payload["keys"][0]["rate"].as_f64().unwrap();
        assert!((rate - 1.2).abs() < 1e-9, "rate {rate}");
    }
    // La capa Iris cubre la nueva duración y la mezcla sigue journalada.
    let capas = view.document.settings["_edit_color_adjustments_v1"].as_array().unwrap().clone();
    assert_eq!(capas[0]["end"], 300);
    assert_eq!(primitivas::mezcla(&view.document).unwrap().unwrap().gain_db, 7.0);

    // La mezcla journalada estira el diálogo con WSOLA: programa de
    // 480 000 muestras exactas, con diálogo audible y sin música.
    let pcm = f.0.join("mezcla-tau.raw");
    let mut mix = sequence_audio::Mix::default();
    mix.music_bus_gain = Some(0.0);
    let report = sequence_audio::render(
        &f.journal(),
        &pcm,
        &f.0.join("cache"),
        0,
        480_000,
        &mix,
        &Runner::default(),
        128,
    )
    .unwrap();
    let aplicado = &report["estiramiento_aplicado"];
    assert!((aplicado["velocidad_media"].as_f64().unwrap() - 1.2).abs() < 1e-9, "{aplicado}");
    assert!(
        aplicado["clips_dialogo_estirados"].as_u64().unwrap() >= 2,
        "diálogo de rojo y verde estirado: {aplicado}"
    );
    assert_eq!(aplicado["raw_dialogue_forced"], true, "diálogo crudo declarado");
    let bytes = fs::read(&pcm).unwrap();
    assert_eq!(bytes.len(), 480_000 * 8, "duración de salida exacta");
    let energia: f64 = bytes[..4 * 48000 * 8]
        .chunks_exact(4)
        .map(|c| (f32::from_le_bytes(c.try_into().unwrap()) as f64).powi(2))
        .sum();
    assert!(energia > 0.0, "diálogo presente tras el stretch");

    // Undo restaura el hash exacto; redo reaplica τ entero.
    commands::commit(
        &f.journal(),
        commands::Request {
            expected_revision: rev + 1,
            request_id: "undo-tau".into(),
            change: commands::Action::Undo,
        },
    )
    .unwrap();
    assert_eq!(
        commands::status(&f.journal()).unwrap().document_sha256,
        before.document_sha256,
        "undo exacto tras τ"
    );
    commands::commit(
        &f.journal(),
        commands::Request {
            expected_revision: rev + 2,
            request_id: "redo-tau".into(),
            change: commands::Action::Redo,
        },
    )
    .unwrap();
    assert_eq!(commands::view(&f.journal()).unwrap().document.sequence.frames, 300);
    println!("τ 1,2× aplicado: 360→300 frames, {} clips con freeze_reverse, diálogo WSOLA en la mezcla", ramps.len());
}

#[test]
fn tau_fuera_de_rango_abstiene_con_la_razon_precisa() {
    let f = Fixture::demo("fuera");
    let rev = preparar(&f);
    // 2,4× y 0,4×: fuera del rango seguro WSOLA [0,5×, 2×].
    for (duracion_ref, pedida) in [(240_000u64, "2.400"), (1_440_000, "0.400")] {
        let op = op_con_referencia(duracion_ref);
        let preview = primitivas::preview_aplicar(&f.journal(), &op).unwrap();
        assert_eq!(preview["califica"], false, "{preview}");
        let motivos = motivos(&preview);
        assert!(
            motivos.iter().any(|m| m.contains(pedida) && m.contains("[0,5×, 2×]")),
            "motivo preciso con la velocidad pedida: {motivos:?}"
        );
        assert_eq!(commands::status(&f.journal()).unwrap().revision, rev, "nada publicado");
    }
    // En rango pero sin frame exacto (480 800 muestras = 300,5 frames).
    let op = op_con_referencia(480_800);
    let preview = primitivas::preview_aplicar(&f.journal(), &op).unwrap();
    assert_eq!(preview["califica"], false, "{preview}");
    assert!(
        motivos(&preview).iter().any(|m| m.contains("frame exacto")),
        "{preview}"
    );
    assert_eq!(commands::status(&f.journal()).unwrap().revision, rev);
}

#[test]
fn tau_camara_lenta_que_excede_la_fuente_verificada_abstiene() {
    // Límite honesto del modelo de documento: source_range debe casar
    // con el span de timeline y no exceder la fuente verificada. El
    // clip rojo usa 150 de 180 frames del activo: a 0,8× necesitaría
    // 187,5 frames representables y se abstiene nombrándolo.
    let f = Fixture::demo("lenta");
    preparar(&f);
    let op = op_con_referencia(720_000);
    let preview = primitivas::preview_aplicar(&f.journal(), &op).unwrap();
    assert_eq!(preview["califica"], false, "{preview}");
    assert!(
        motivos(&preview)
            .iter()
            .any(|m| m.contains("excede la fuente representable")),
        "{preview}"
    );
}

#[test]
fn tau_identidad_no_escribe_estiramiento() {
    let f = Fixture::demo("identidad");
    let rev = preparar(&f);
    let op = op_con_referencia(576_000);
    let preview = primitivas::preview_aplicar(&f.journal(), &op).unwrap();
    assert_eq!(preview["califica"], true, "{preview}");
    assert!(preview["aplicacion"]["tau"].is_null(), "τ identidad sin stretch");
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    primitivas::commit_aplicar(&f.journal(), op, &approval).unwrap();
    let view = commands::view(&f.journal()).unwrap();
    assert_eq!(view.document.sequence.frames, 360);
    assert!(primitivas::estiramiento(&view.document).unwrap().is_none());
    assert_eq!(commands::status(&f.journal()).unwrap().revision, rev + 1);
}

#[test]
fn segundo_plan_tras_tau_abstiene() {
    let f = Fixture::demo("segundo");
    preparar(&f);
    let op = op_con_referencia(480_000);
    let preview = primitivas::preview_aplicar(&f.journal(), &op).unwrap();
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    primitivas::commit_aplicar(&f.journal(), op, &approval).unwrap();
    // Otro plan sobre la geometría ya escalada leería la salida como
    // fuente: abstención precisa en vez de componer a ciegas.
    let op2 = op_con_referencia(480_000);
    let preview2 = primitivas::preview_aplicar(&f.journal(), &op2).unwrap();
    assert_eq!(preview2["califica"], false, "{preview2}");
    assert!(
        motivos(&preview2)
            .iter()
            .any(|m| m.contains("ya hay un estiramiento τ")),
        "{preview2}"
    );
}
