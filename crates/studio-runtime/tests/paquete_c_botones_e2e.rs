//! E2E paquete C (botones/consumidores): el formulario del
//! catálogo entra al journal real con preview/commit y deshacer
//! exacto, y la entrega de la ventana compone preset journalado +
//! ruta propia absteniéndose con motivos y sin archivo cuando el
//! montaje no califica; la elección 5.1 se abstiene antes de tocar
//! el journal.

use douno_studio::{
    catalogo_aplicar::{self, ContextoCatalogo, ResultadoCatalogo},
    commands::{self, Action, Request},
    entrega_gui::{self, EleccionEntrega},
};
use std::{
    fs,
    path::PathBuf,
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
            "studio-paquete-c-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        commands::create(&p.join("journal"), "test").unwrap();
        Self(p)
    }
    fn journal(&self) -> PathBuf {
        self.0.join("journal")
    }
}

#[test]
fn catalogo_formulario_entra_al_journal_y_deshace_exacto() {
    let f = Fixture::new();
    let journal = f.journal();
    let antes = commands::view(&journal).unwrap();
    let ctx = ContextoCatalogo {
        frames_secuencia: antes.document.sequence.frames.max(0) as u64,
        cursor: 0,
        clip_seleccionado: None,
        journal: Some(journal.clone()),
        fps_num: antes.document.sequence.profile.fps.num,
        fps_den: antes.document.sequence.profile.fps.den,
    };
    // La secuencia de prueba es corta: el formulario se acota a ella.
    let mut formulario = catalogo_aplicar::formulario_para("solid", &ctx);
    formulario.duracion = formulario.duracion.min(ctx.frames_secuencia.max(1));
    let ResultadoCatalogo::Aplicar(change) =
        catalogo_aplicar::aplicar_formulario(&formulario, &ctx)
    else {
        panic!("el sólido del catálogo debe aplicar");
    };
    let solicitud = Request {
        expected_revision: antes.status.revision,
        request_id: "paquete-c:solid".into(),
        change,
    };
    commands::preview(&journal, &solicitud).unwrap();
    commands::commit(&journal, solicitud).unwrap();
    let despues = commands::view(&journal).unwrap();
    assert_eq!(despues.status.revision, antes.status.revision + 1);
    assert_ne!(despues.status.document_sha256, antes.status.document_sha256);
    // Deshacer restaura el documento exacto.
    let undo = Request {
        expected_revision: despues.status.revision,
        request_id: "paquete-c:undo".into(),
        change: Action::Undo,
    };
    commands::preview(&journal, &undo).unwrap();
    commands::commit(&journal, undo).unwrap();
    assert_eq!(
        commands::view(&journal).unwrap().status.document_sha256,
        antes.status.document_sha256
    );
}

#[test]
fn entrega_ventana_abstiene_con_motivos_sin_archivo_y_51_no_toca_journal() {
    let f = Fixture::new();
    let journal = f.journal();
    let destino = f.0.join("secuencia.mp4");

    // 5.1 por preset: abstención previa, journal intacto, sin archivo.
    let revision_antes = commands::view(&journal).unwrap().status.revision;
    let eleccion_51 = EleccionEntrega {
        sonido_51: true,
        ..Default::default()
    };
    let resumen = entrega_gui::entregar_desde_ventana(&journal, &eleccion_51, &destino).unwrap();
    assert!(!resumen.publicado);
    assert!(resumen.lineas[0].contains("5.1"), "{resumen:?}");
    assert_eq!(
        commands::view(&journal).unwrap().status.revision,
        revision_antes,
        "la abstención 5.1 no debe tocar el journal"
    );
    assert!(!destino.exists());

    // Preset estéreo sobre secuencia sin pista de vídeo: la
    // elección queda journalada y la ruta propia se abstiene
    // nombrando el motivo, sin crear el archivo.
    let resumen =
        entrega_gui::entregar_desde_ventana(&journal, &EleccionEntrega::default(), &destino)
            .unwrap();
    assert!(!resumen.publicado, "{resumen:?}");
    assert!(
        resumen.lineas.iter().any(|l| l.contains("pista")),
        "{resumen:?}"
    );
    assert!(!destino.exists(), "abstención sin archivo");
    let vista = commands::view(&journal).unwrap();
    assert_eq!(vista.status.revision, revision_antes + 1);
    // La elección aprobada vive en el documento (entrega_nativa).
    assert_eq!(
        douno_studio::primitivas::preset_entrega_nativa(&vista.document)
            .unwrap()
            .as_deref(),
        Some("mp4_distribucion")
    );
}
