//! E2E del selector de motor en el panel del editor (2026-12-28).
//!
//! Desde la superficie del editor (journal + preview/digest/commit):
//! seleccionar cada motor (`auto|nativo|ffmpeg|craft`) persiste como
//! clase journalada única `motor`, sustituye sin apilar, undo restaura
//! el hash exacto y redo reaplica. Las filas de abstención salen del
//! contrato existente (`motor::decidir` + `Backend::select`) sobre el
//! material real del fixture demo: `music.wav` PCM16 48 kHz (perfil
//! nativo) y `red.mp4` ISO-BMFF (fuera de perfil: abstención nativa
//! declarada, sin fallback silencioso).
use douno_studio::{
    commands::{self, Action, Request},
    migration, panel_motor, primitivas,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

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
            "studio-panel-motor-e2e-{}-{}",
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
    fn status(&self) -> commands::Status {
        commands::status(&self.journal()).unwrap()
    }
    fn vista(&self) -> serde_json::Value {
        let view = commands::view(&self.journal()).unwrap();
        panel_motor::vista(&view.document).unwrap()
    }
    /// Paso completo del editor: preview con motivos → digest alterado
    /// rechaza sin publicar → commit → undo exacto → redo.
    fn paso(&self, rev: u64, solicitud: &str) -> u64 {
        let antes = self.status();
        assert_eq!(antes.revision, rev);
        let op = panel_motor::op_motor(solicitud).unwrap();
        let preview = primitivas::preview(&self.journal(), &op).unwrap();
        let motivos = preview["motivos"].as_array().unwrap();
        assert!(motivos.len() >= 2, "selector sin motivos visibles");
        assert!(
            motivos
                .iter()
                .any(|m| m.as_str().unwrap().contains("abstención")),
            "motivos sin abstención declarada: {motivos:?}"
        );
        let approval = preview["approval_sha256"].as_str().unwrap().to_string();
        assert!(
            primitivas::commit(&self.journal(), op.clone(), &"0".repeat(64)).is_err(),
            "digest alterado debió rechazar"
        );
        assert_eq!(self.status().revision, rev, "rechazo sin publicar");
        let out = primitivas::commit(&self.journal(), op, &approval).unwrap();
        let receipt: commands::Receipt = serde_json::from_value(out["receipt"].clone()).unwrap();
        assert_eq!(receipt.revision, rev + 1);
        let undo = |r: u64, id: &str, change: Action| {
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
        undo(rev + 1, &format!("undo-{rev}"), Action::Undo);
        assert_eq!(
            self.status().document_sha256,
            antes.document_sha256,
            "undo no restaura el hash exacto"
        );
        undo(rev + 2, &format!("redo-{rev}"), Action::Redo);
        assert_eq!(self.status().document_sha256, receipt.document_sha256);
        rev + 3
    }
    fn registros_motor(&self) -> usize {
        let view = commands::view(&self.journal()).unwrap();
        primitivas::read(&view.document)
            .unwrap()
            .iter()
            .filter(|r| r.clase == panel_motor::CLASE)
            .count()
    }
}

#[test]
fn selector_cada_motor_journal_undo_redo_y_abstenciones() {
    let fx = Fixture::new();
    // Sin registro: auto declarado, no journalado.
    let vista = fx.vista();
    assert_eq!(vista["solicitud"], "auto");
    assert_eq!(vista["journalado"], false);
    assert_eq!(vista["opciones"].as_array().unwrap().len(), 4);

    // Seleccionar cada motor desde el editor; sustituye, no apila.
    let mut rev = fx.status().revision;
    for solicitud in ["nativo", "ffmpeg", "craft", "auto"] {
        rev = fx.paso(rev, solicitud);
        let vista = fx.vista();
        assert_eq!(vista["solicitud"], solicitud);
        assert_eq!(vista["journalado"], true);
        assert!(vista["digest"].as_str().is_some_and(|d| d.len() == 64));
        assert_eq!(fx.registros_motor(), 1, "selector apilado tras {solicitud}");
        let seleccionadas: Vec<_> = vista["opciones"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["seleccionada"] == true)
            .collect();
        assert_eq!(seleccionadas.len(), 1);
        assert_eq!(seleccionadas[0]["nombre"], solicitud);
    }

    // Filas sobre el material real del fixture (rutas absolutas del
    // temporal; los assets del documento demo son relativos y la vista
    // los declara no localizados en vez de juzgar su perfil).
    let materiales = vec![
        ("music.wav".into(), fx.0.join("music.wav")),
        ("red.mp4".into(), fx.0.join("red.mp4")),
    ];
    let fila = |filas: &[panel_motor::FilaMotor], material: &str, op: &str| {
        filas
            .iter()
            .find(|f| f.material == material && f.operacion == op)
            .unwrap()
            .clone()
    };
    // nativo: WAV en perfil y MP4 de cámara en tabla medida trabajan.
    let f = panel_motor::filas(
        panel_motor::Solicitud::parse("nativo").unwrap(),
        &materiales,
    );
    assert_eq!(
        fila(&f, "music.wav", "audio").motor.as_deref(),
        Some("nativo")
    );
    let mp4 = fila(&f, "red.mp4", "audio");
    assert_eq!(
        mp4.motor.as_deref(),
        Some("nativo"),
        "MP4 AAC en tabla medida debe ser nativo: {mp4:?}"
    );
    assert!(!mp4.excepcion);
    // auto: el nuestro por defecto sin elegir; MP4 de cámara y WAV
    // cubiertos son nativos sin excepción.
    let f = panel_motor::filas(panel_motor::Solicitud::Auto, &materiales);
    let mp4 = fila(&f, "red.mp4", "audio");
    assert_eq!(mp4.motor.as_deref(), Some("nativo"));
    assert!(!mp4.excepcion, "MP4 en tabla no es excepción: {mp4:?}");
    let wav = fila(&f, "music.wav", "audio");
    assert_eq!(wav.motor.as_deref(), Some("nativo"));
    assert!(!wav.excepcion);
    // Exportar .mp4 en auto: distribución propia, sin excepción.
    assert!(!fila(&f, "exportación salida.mp4", "exportar").excepcion);
    assert_eq!(fila(&f, "exportación salida.mp4", "exportar").motor.as_deref(), Some("nativo"));
    assert!(!fila(&f, "exportación salida.y4m", "exportar").excepcion);
    // La vista declara el nuestro por defecto y cuenta excepciones.
    let vista = fx.vista();
    assert_eq!(vista["por_defecto"], "nativo");
    // craft: probe y exportación fuera de contrato, abstención legible.
    let f = panel_motor::filas(panel_motor::Solicitud::parse("craft").unwrap(), &materiales);
    assert_eq!(fila(&f, "music.wav", "probe").motor, None);
    assert_eq!(fila(&f, "exportación salida.mp4", "exportar").motor, None);
    // ffmpeg: salida Y4M se abstiene (ruta nativa), MP4 trabaja.
    let f = panel_motor::filas(
        panel_motor::Solicitud::parse("ffmpeg").unwrap(),
        &materiales,
    );
    assert_eq!(fila(&f, "exportación salida.y4m", "exportar").motor, None);
    assert_eq!(
        fila(&f, "exportación salida.mp4", "exportar")
            .motor
            .as_deref(),
        Some("ffmpeg")
    );
    // Material ausente: abstención declarada, no juicio de perfil.
    let f = panel_motor::filas(
        panel_motor::Solicitud::Auto,
        &[("ausente.mp4".into(), fx.0.join("ausente.mp4"))],
    );
    assert!(
        f.iter()
            .all(|fila| fila.operacion == "exportar" || fila.motor.is_none())
    );
    assert!(
        fila(&f, "ausente.mp4", "probe")
            .motivo
            .contains("no localizado")
    );
}
