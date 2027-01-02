//! Costura de integración A–D: los cues del escritorio journalados
//! (paquete B) viajan también en la entrega por preset/ventana
//! (paquete C), y la mezcla journalada no se pierde en silencio en
//! esa ruta: se abstiene nombrándola (el montaje completo la
//! aplica). Sin esto, B+C componían perdiendo estado del journal.
use douno_studio::{
    commands::{self, Action, Edit, Request},
    entrega_gui::{entregar_desde_ventana, EleccionEntrega, SubtitulosEntrega},
    entrega_propia,
    mezcla_cues::{Cue, Cues},
    migration, primitivas, sequence_audio,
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
    fn new(tag: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "studio-integracion-abcd-{}-{}-{}",
            tag,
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
    fn commit(&self, rev: u64, ops: Vec<Edit>) {
        commands::commit(
            &self.journal(),
            Request {
                expected_revision: rev,
                request_id: format!("abcd-{rev}"),
                change: Action::Edit { ops },
            },
        )
        .unwrap();
    }
}

#[test]
fn cues_journalados_viajan_en_opciones_de_entrega_y_mezcla_se_abstiene_nombrada() {
    let f = Fixture::new("cues");
    let view = commands::view(&f.journal()).unwrap();
    let fps = view.document.sequence.profile.fps;
    let cuadros = view.document.sequence.frames as u64;
    let cues = Cues::nuevos(
        15,
        vec![Cue { start: 0, end: 60, text: "Hola desde el journal".into() }],
    );
    f.commit(
        0,
        vec![Edit::SetSubtitleCues { cues: Some(serde_json::to_value(&cues).unwrap()) }],
    );
    // La entrega por preset consume los cues del escritorio:
    // cuadros+desfase a muestras 48 kHz alineadas al milisegundo.
    let opciones = primitivas::opciones_nativas_journal(&f.journal(), cuadros, None).unwrap();
    assert_eq!(opciones.subtitulos.len(), 1);
    let ms = |frame: i64| {
        ((i128::from(frame) * 1000 * i128::from(fps.den) + i128::from(fps.num) / 2)
            / i128::from(fps.num)) as u64
            * 48
    };
    assert_eq!(opciones.subtitulos[0].inicio, ms(15));
    assert_eq!(opciones.subtitulos[0].fin, ms(75));
    assert_eq!(opciones.subtitulos[0].lineas, vec!["Hola desde el journal"]);

    // Con mezcla journalada no-defecto, la entrega por preset se
    // abstiene nombrándola y no crea archivo; no entrega otro
    // sonido en silencio.
    let mut mix = sequence_audio::Mix::default();
    mix.master_gain = 0.25;
    f.commit(
        1,
        vec![Edit::SetMix { mezcla: Some(serde_json::to_value(&mix).unwrap()) }],
    );
    let salida = f.0.join("salida.mp4");
    let informe = entrega_propia::entregar(&f.journal(), Some("mp4_distribucion"), &salida).unwrap();
    assert_eq!(informe["publicado"], false, "{informe}");
    assert!(
        informe["motivos_abstencion"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m.as_str().unwrap().contains("mezcla del escritorio journalada")),
        "{informe}"
    );
    assert!(!salida.exists());
}

#[test]
fn ventana_subtitulos_sin_cues_se_abstiene_sin_tocar_journal() {
    let f = Fixture::new("sin-cues");
    let eleccion = EleccionEntrega {
        subtitulos: SubtitulosEntrega::EnPista,
        ..Default::default()
    };
    let resumen =
        entregar_desde_ventana(&f.journal(), &eleccion, &f.0.join("secuencia.mp4")).unwrap();
    assert!(!resumen.publicado);
    assert!(
        resumen.lineas.iter().any(|l| l.contains("no tiene cues")),
        "{:?}",
        resumen.lineas
    );
    assert_eq!(commands::status(&f.journal()).unwrap().revision, 0);
}
