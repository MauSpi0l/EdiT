//! E2E consol3 color/WASM/splats: pipeline de color, plugin WASM y
//! splats con cámara interpolada journalados entran al render de
//! cuadros de secuencia (proof = mismo Engine que preview/entrega),
//! con undo/redo exacto y abstención HDR nombrada.
use douno_studio::{
    Runner, commands, migration, plugin_wasm_journal, primitivas, sequence, superficie_splats,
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
            "studio-colorwasm-e2e-{}-{}",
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
    fn commit(&self, id: &str, ops: Vec<commands::Edit>) {
        let vista = commands::view(&self.journal()).unwrap();
        let solicitud = commands::Request {
            expected_revision: vista.status.revision,
            request_id: id.into(),
            change: commands::Action::Edit { ops },
        };
        commands::preview(&self.journal(), &solicitud).unwrap();
        commands::commit(&self.journal(), solicitud).unwrap();
    }
    fn accion(&self, id: &str, change: commands::Action) {
        let vista = commands::view(&self.journal()).unwrap();
        commands::commit(
            &self.journal(),
            commands::Request {
                expected_revision: vista.status.revision,
                request_id: id.into(),
                change,
            },
        )
        .unwrap();
    }
    fn proof(&self, nombre: &str, frame: u64) -> Vec<u8> {
        let out = self.0.join(nombre);
        sequence::proof(&self.journal(), frame, 160, &out, &Runner::default()).unwrap();
        fs::read(out).unwrap()
    }
}

#[test]
fn etapas_finales_en_render_de_secuencia_con_undo_exacto() {
    let f = Fixture::new();
    let base = f.proof("base.ppm", 10);

    // Pipeline de color journalado (trim + reducción + FP16).
    let pipeline = serde_json::json!({
        "trim": {"blanco_sdr_nits": 100.0, "rodilla_nits": 80.0, "pico_contenido_nits": 1000.0},
        "reduccion": {"fuerza_temporal": 0.5, "umbral_movimiento": 0.06, "radio_espacial": 1,
                      "sigma_espacial": 1.0, "sigma_rango": 0.03},
        "precision": "fp16",
        "presupuesto_delta_e": 1.0
    });
    f.commit(
        "pipe",
        vec![commands::Edit::SetColorPipeline {
            pipeline: Some(pipeline),
        }],
    );
    let con_pipeline = f.proof("pipeline.ppm", 10);
    assert_ne!(
        base, con_pipeline,
        "el pipeline no llega al render de secuencia"
    );
    // Determinista: mismo cuadro, mismos bytes (preview = export).
    assert_eq!(con_pipeline, f.proof("pipeline2.ppm", 10));

    // Plugin WASM journalado (inversor de ejemplo) en su tramo.
    let pieza = plugin_wasm_journal::PiezaPluginWasm::desde_bytes(
        "inversor",
        0,
        60,
        &douno_estabilidad::wasm_plugin::modulo_inversor_ejemplo(),
    );
    f.commit(
        "plugin",
        vec![plugin_wasm_journal::op_plugin_wasm("plugin:1", &pieza).unwrap()],
    );
    let con_plugin = f.proof("plugin.ppm", 10);
    assert_ne!(
        con_pipeline, con_plugin,
        "el plugin no llega al render/entrega"
    );
    assert_eq!(con_plugin, f.proof("plugin2.ppm", 10));

    // Splats con cámara interpolada journalados.
    let foto = douno_nucleos::foto3d::Foto::desde_fn(64, 48, |x, y| {
        if (10..54).contains(&x) && (8..40).contains(&y) {
            [220, 90, 40]
        } else {
            [10, 10, 30]
        }
    });
    let mut splats = superficie_splats::PiezaSplats::desde_foto(&foto, 0, 60);
    splats.orbita_grados = -40;
    splats.orbita_final_grados = Some(40);
    f.commit(
        "splats",
        vec![superficie_splats::op_splats("splats:1", &splats).unwrap()],
    );
    let con_splats_inicio = f.proof("splats-inicio.ppm", 2);
    let con_splats_fin = f.proof("splats-fin.ppm", 58);
    assert_ne!(
        con_plugin, con_splats_inicio,
        "los splats no componen en el render"
    );
    assert_ne!(
        con_splats_inicio, con_splats_fin,
        "la cámara de splats no interpola entre cuadros (horneado)"
    );

    // La entrega nativa recoge las mismas etapas del journal.
    let vista = commands::view(&f.journal()).unwrap();
    let cuadros: u64 = vista.document.sequence.frames.try_into().unwrap();
    let opciones = primitivas::opciones_nativas_journal(&f.journal(), cuadros, None).unwrap();
    assert!(opciones.pipeline_color.is_some());
    assert_eq!(opciones.plugins_wasm.len(), 1);
    assert_eq!(opciones.capas_splats.len(), 1);
    assert_eq!(opciones.capas_splats[0].orbita_grados, [-40.0, 40.0]);

    // Entrega HDR PQ con etapas SDR journaladas: abstención nombrada,
    // nunca descarte en silencio.
    let error = sequence::render_hdr(
        &f.journal(),
        &f.0.join("hdr.mp4"),
        &f.0.join("cache"),
        &Runner::default(),
        2048,
        &douno_linear_render::hdr_delivery::Settings::default(),
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("HDR PQ") && error.contains("abstiene"),
        "{error}"
    );
    assert!(!f.0.join("hdr.mp4").exists());

    // Undo x3 restaura el cuadro base exacto; redo x3 vuelve.
    f.accion("undo-splats", commands::Action::Undo);
    f.accion("undo-plugin", commands::Action::Undo);
    f.accion("undo-pipe", commands::Action::Undo);
    assert_eq!(base, f.proof("restaurado.ppm", 10));
    f.accion("redo-pipe", commands::Action::Redo);
    f.accion("redo-plugin", commands::Action::Redo);
    f.accion("redo-splats", commands::Action::Redo);
    assert_eq!(con_splats_inicio, f.proof("redo.ppm", 2));
}
