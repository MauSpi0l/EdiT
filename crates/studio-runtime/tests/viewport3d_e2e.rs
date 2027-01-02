//! E2E del viewport/autoría visual 3D desde la superficie del editor.
//!
//! crear la escena como lo hace la ventana → pintar el viewport a
//! buffer con selección y gizmo → agarrar el asa X y arrastrar →
//! clave journalada con motivos/digest (digest alterado rechaza) →
//! undo restaura el hash exacto y redo reaplica → rotar el suelo
//! desde su anillo Y. Las etiquetas y motivos visibles no llevan
//! jerga de backend.
use douno_studio::{
    commands::{self, Action, Edit, Request},
    migration, panel3d, primitivas,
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
            "studio-viewport3d-e2e-{}-{}",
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
        assert_eq!(commands::status(&self.journal()).unwrap().revision, rev);
        let out = primitivas::commit(&self.journal(), op, &approval).unwrap();
        let receipt: commands::Receipt = serde_json::from_value(out["receipt"].clone()).unwrap();
        assert_eq!(receipt.revision, rev + 1);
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
            "undo restaura el documento exacto"
        );
        accion(rev + 2, &format!("redo-{rev}"), Action::Redo);
        assert_eq!(
            commands::status(&self.journal()).unwrap().document_sha256,
            receipt.document_sha256,
            "redo reaplica el documento exacto"
        );
        rev + 3
    }
    fn pieza(&self, frame: u64) -> (String, panel3d::PiezaEscena3d) {
        let view = commands::view(&self.journal()).unwrap();
        let registros = primitivas::read(&view.document).unwrap();
        panel3d::pieza_en_frame(&registros, frame)
            .unwrap()
            .expect("escena activa en el frame")
    }
}

#[test]
fn viewport_pinta_selecciona_y_arrastra_al_journal() {
    let fx = Fixture::new();
    // Crear la escena como la ventana: pieza inicial en el cursor.
    let mut rev = fx.paso(
        0,
        panel3d::op_escena3d("escena3d-0-0", &panel3d::pieza_inicial(0, 90)).unwrap(),
    );

    // Pintar el viewport con la esfera elegida y agarrar el asa X.
    let (registro, pieza) = fx.pieza(45);
    let pintado = panel3d::pintar_viewport(
        &pieza,
        45,
        480,
        270,
        Some("esfera"),
        panel3d::ModoGizmo::Mover,
    )
    .unwrap();
    assert_eq!(pintado.rgba.len(), 480 * 270 * 4);
    let centro = pintado.centro.unwrap();
    assert!((centro[0] - 240.).abs() < 1. && (centro[1] - 135.).abs() < 1.);
    // Clic en el centro elige la esfera (lo que se ve se selecciona).
    let sel =
        panel3d::viewport_seleccionar(&pieza, 45, 480, 270, centro[0] as usize, centro[1] as usize)
            .unwrap()
            .unwrap();
    assert_eq!(sel.objeto, "esfera");
    // Superficie sin jerga de backend.
    for asa in &pintado.asas {
        for jerga in ["digest", "journal", "payload", "scene3d", "registro"] {
            assert!(
                !asa.etiqueta.to_lowercase().contains(jerga),
                "{}",
                asa.etiqueta
            );
        }
    }
    let i_x = pintado.asas.iter().position(|a| a.etiqueta == "X").unwrap();
    let punta = pintado.asas[i_x].hasta;
    assert_eq!(panel3d::asa_en(&pintado, punta, 10.), Some(i_x));
    let arrastre = panel3d::arrastre_desde_asa(
        &pintado,
        i_x,
        panel3d::ModoGizmo::Mover,
        45,
        punta,
        [punta[0] + 60., punta[1]],
        Some(0.25),
    )
    .unwrap();
    let op = panel3d::op_gizmo(&registro, &pieza, &arrastre).unwrap();
    let Edit::SetPrimitive { registro: reg } = &op else {
        panic!("op de gizmo")
    };
    assert!(
        reg.motivos[0].contains("mover «esfera» en X"),
        "{:?}",
        reg.motivos
    );
    rev = fx.paso(rev, op);

    // La clave τ=45 quedó en la pieza y el centro pintado se movió.
    let (_, pieza) = fx.pieza(45);
    let claves = &pieza.escena.objetos[0].claves;
    assert_eq!(claves.len(), 1);
    assert_eq!(claves[0].frame, 45);
    assert!(claves[0].pos[0] > 0.4, "{:?}", claves[0].pos);
    let pintado = panel3d::pintar_viewport(
        &pieza,
        45,
        480,
        270,
        Some("esfera"),
        panel3d::ModoGizmo::Mover,
    )
    .unwrap();
    assert!(pintado.centro.unwrap()[0] > centro[0] + 20.);

    // Rotar el suelo 90° desde su anillo Y, también al journal.
    let (registro, pieza) = fx.pieza(45);
    let pintado = panel3d::pintar_viewport(
        &pieza,
        45,
        480,
        270,
        Some("suelo"),
        panel3d::ModoGizmo::Rotar,
    )
    .unwrap();
    let i_y = pintado.asas.iter().position(|a| a.etiqueta == "Y").unwrap();
    let c = pintado.centro.unwrap();
    let radio = pintado.asas[i_y].hasta[0] - c[0];
    let desde = [c[0] + radio, c[1]];
    assert_eq!(panel3d::asa_en(&pintado, desde, 8.), Some(i_y));
    let arrastre = panel3d::arrastre_desde_asa(
        &pintado,
        i_y,
        panel3d::ModoGizmo::Rotar,
        45,
        desde,
        [c[0], c[1] - radio],
        Some(15.),
    )
    .unwrap();
    rev = fx.paso(
        rev,
        panel3d::op_gizmo(&registro, &pieza, &arrastre).unwrap(),
    );
    let (_, pieza) = fx.pieza(45);
    let suelo = pieza
        .escena
        .objetos
        .iter()
        .find(|o| o.id == "suelo")
        .unwrap();
    assert_eq!(suelo.claves.len(), 1);
    assert!(
        (suelo.claves[0].rot_deg[1] - 90.).abs() < 1e-9,
        "{:?}",
        suelo.claves[0]
    );
    let _ = rev;
}
