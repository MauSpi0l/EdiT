//! Tercera ola: superficie de producto. `corrientes-flujo` encadena
//! propuesta de corrientes + vista previa con motivos sobre el journal
//! real, sin publicar nada; el commit por digest queda como paso
//! explícito y la exportación con QC nombrada con su ruta y presets.
//! Material sintético determinista (demo + medición declarada), sin FFmpeg.
use douno_studio::{commands, migration, primitivas};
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
            "studio-flujo-{tag}-{}-{}",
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
    fn revision(&self) -> u64 {
        commands::status(&self.journal()).unwrap().revision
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

/// Referencia + material medidos de la secuencia demo (360 frames =
/// 576 000 muestras a 48 kHz): el plan califica sobre el montaje.
fn referencia_material_demo() -> (serde_json::Value, serde_json::Value) {
    let duracion = 360 * 1600u64;
    let referencia = douno_corrientes::flujo::Referencia {
        ritmo: douno_corrientes::respira::ReferenciaRitmo {
            duraciones_plano: vec![96000; 6],
            pausas: vec![12000],
            energia: vec![0.5; 6],
        },
        paleta: douno_corrientes::iris::Paleta { mediana_lineal: [0.30, 0.22, 0.16] },
        duracion,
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
    (
        serde_json::to_value(&referencia).unwrap(),
        serde_json::to_value(&material).unwrap(),
    )
}

#[test]
fn flujo_guiado_propuesta_preview_y_commit_explicito() {
    let f = Fixture::demo("califica");
    let rev = preparar(&f);
    let before = commands::status(&f.journal()).unwrap();
    let (referencia, material) = referencia_material_demo();
    let salida =
        primitivas::flujo_guiado(&f.journal(), &referencia, &material, "horizontal", None)
            .unwrap();
    // El flujo completo se expone en 5 pasos y nada se publica.
    let pasos = salida["pasos"].as_array().unwrap();
    assert_eq!(pasos.len(), 5);
    assert_eq!(pasos[0]["nombre"], "importar");
    assert_eq!(pasos[3]["nombre"], "commit por digest");
    assert_eq!(pasos[4]["nombre"], "exportar con QC");
    assert_eq!(f.revision(), rev, "el flujo guiado no publica");
    assert_eq!(salida["califica"], true, "{salida}");
    let motivos = salida["motivos"].as_array().unwrap();
    assert!(motivos.iter().any(|m| m.as_str().unwrap().contains("DPM")), "{motivos:?}");
    assert!(!salida["aplicacion"]["cortes_frame"].as_array().unwrap().is_empty());
    let approval = salida["approval_sha256"].as_str().unwrap().to_string();
    assert_eq!(approval.len(), 64);
    // El siguiente paso nombra el comando exacto con el digest exacto.
    let siguiente = salida["siguiente_paso"].as_str().unwrap();
    assert!(siguiente.contains("primitivas-aplicar-commit"), "{siguiente}");
    assert!(siguiente.contains(&approval), "{siguiente}");
    // Exportar con QC: comando CLI real ya existente (paso 5), ruta
    // interna y catálogo de presets, sin el límite declarado anterior.
    let paso5 = pasos[4]["detalle"].as_str().unwrap();
    assert!(paso5.contains("corrientes-exportar"), "{paso5}");
    assert!(paso5.contains("horizontal-1080p30"), "{paso5}");
    let comando = salida["exportar"]["comando"].as_str().unwrap();
    assert!(comando.starts_with("douno-studio corrientes-exportar "), "{comando}");
    assert!(comando.contains(&f.journal().display().to_string()), "{comando}");
    assert_eq!(salida["exportar"]["preset_sugerido"], "horizontal-1080p30");
    assert!(
        !salida["exportar"]["nota"].as_str().unwrap().contains("sin comando CLI"),
        "{}",
        salida["exportar"]["nota"]
    );
    assert_eq!(salida["exportar"]["ruta"], "douno_export::entrega::exportar_con_preset");
    let presets = salida["exportar"]["presets"].as_array().unwrap();
    assert!(presets.iter().any(|p| p["id"] == "horizontal-1080p30"), "{presets:?}");
    // La op devuelta es la que el commit explícito firma: digest alterado
    // rechaza, digest exacto aplica en una transacción, undo exacto.
    let op: commands::Edit = serde_json::from_value(salida["op"].clone()).unwrap();
    assert!(primitivas::commit_aplicar(&f.journal(), op.clone(), &"0".repeat(64)).is_err());
    assert_eq!(f.revision(), rev);
    let out = primitivas::commit_aplicar(&f.journal(), op, &approval).unwrap();
    assert_eq!(out["receipt"]["revision"], rev + 1);
    commands::commit(
        &f.journal(),
        commands::Request {
            expected_revision: rev + 1,
            request_id: "undo-flujo".into(),
            change: commands::Action::Undo,
        },
    )
    .unwrap();
    assert_eq!(
        commands::status(&f.journal()).unwrap().document_sha256,
        before.document_sha256,
        "undo exacto tras el commit del flujo guiado"
    );
}

#[test]
fn flujo_guiado_abstencion_sin_digest_ni_publicacion() {
    let f = Fixture::demo("abstencion");
    // Plan sobre otro material (60 s sintéticos): no califica aquí.
    let (referencia, material) = douno_corrientes::flujo::sintetico(1);
    let salida = primitivas::flujo_guiado(
        &f.journal(),
        &serde_json::to_value(&referencia).unwrap(),
        &serde_json::to_value(&material).unwrap(),
        "horizontal",
        None,
    )
    .unwrap();
    assert_eq!(salida["califica"], false, "{salida}");
    assert!(salida["approval_sha256"].is_null(), "sin digest que firmar a ciegas");
    assert!(!salida["motivos_abstencion"].as_array().unwrap().is_empty());
    assert!(salida["siguiente_paso"].as_str().unwrap().contains("abstención"));
    assert_eq!(f.revision(), 0, "la abstención no publica nada");
    // Destino inválido: error claro, no propuesta a medias.
    let (referencia, material) = referencia_material_demo();
    assert!(
        primitivas::flujo_guiado(&f.journal(), &referencia, &material, "diagonal", None)
            .is_err()
    );
}

#[test]
fn cli_corrientes_flujo_ayuda_op_y_commit() {
    let f = Fixture::demo("cli");
    let bin = env!("CARGO_BIN_EXE_douno-studio");
    // Ayuda en español: uso, pasos y commit explícito.
    let out = std::process::Command::new(bin)
        .args(["corrientes-flujo", "--help"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let ayuda = String::from_utf8_lossy(&out.stdout);
    for esperado in ["corrientes-flujo", "Vista previa", "primitivas-aplicar-commit", "corrientes-exportar"] {
        assert!(ayuda.contains(esperado), "ayuda sin «{esperado}»:\n{ayuda}");
    }
    // Flujo completo por CLI con material sintético que califica.
    let rev = preparar(&f);
    let (referencia, material) = referencia_material_demo();
    let ref_path = f.0.join("referencia.json");
    let mat_path = f.0.join("material.json");
    let op_path = f.0.join("op.json");
    fs::write(&ref_path, serde_json::to_vec(&referencia).unwrap()).unwrap();
    fs::write(&mat_path, serde_json::to_vec(&material).unwrap()).unwrap();
    let out = std::process::Command::new(bin)
        .arg("corrientes-flujo")
        .arg(f.journal())
        .arg(&ref_path)
        .arg(&mat_path)
        .arg("horizontal")
        .arg(&op_path)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("motivo:"), "{stderr}");
    assert!(stderr.contains("siguiente paso:"), "{stderr}");
    let salida: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(salida["califica"], true, "{salida}");
    assert_eq!(f.revision(), rev, "el CLI de flujo no publica");
    assert!(op_path.exists(), "la op propuesta queda guardada para firmar");
    // No sobrescribe una op existente.
    let out = std::process::Command::new(bin)
        .arg("corrientes-flujo")
        .arg(f.journal())
        .arg(&ref_path)
        .arg(&mat_path)
        .arg("horizontal")
        .arg(&op_path)
        .output()
        .unwrap();
    assert!(!out.status.success(), "op existente no se sobrescribe");
    assert_eq!(f.revision(), rev);
    // Commit explícito por digest con la op guardada.
    let approval = salida["approval_sha256"].as_str().unwrap();
    let out = std::process::Command::new(bin)
        .arg("primitivas-aplicar-commit")
        .arg(f.journal())
        .arg(&op_path)
        .arg(approval)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(f.revision(), rev + 1, "una sola transacción al firmar");
}
