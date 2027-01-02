//! Paquete B: mezcla (`Mix`) y cues de subtítulos del escritorio
//! dentro del journal transaccional — undo/redo exacto por hash,
//! MP4 de escritorio con subtítulos como pista `mov_text` declarada
//! y mezcla journalada mandando en preview/export (WAV y MP4).
use douno_studio::{
    commands::{self, Action, Edit, Request},
    mezcla_cues::{self, Cue, Cues},
    migration, sequence, sequence_audio, Runner,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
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
            "studio-journal-mezcla-cues-{}-{}-{}",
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
    fn commit(&self, rev: u64, id: &str, change: Action) -> commands::Receipt {
        commands::commit(
            &self.journal(),
            Request { expected_revision: rev, request_id: id.into(), change },
        )
        .unwrap()
    }
}

fn cues() -> Cues {
    Cues::nuevos(
        15,
        vec![
            Cue { start: 0, end: 60, text: "Hola desde el journal".into() },
            Cue { start: 90, end: 150, text: "Segunda frase".into() },
        ],
    )
}

fn mezcla() -> sequence_audio::Mix {
    let mut mix = sequence_audio::Mix::default();
    mix.master_gain = 0.25;
    mix.dialogue_bus_gain = 0.5;
    mix.tracks.insert(
        "A1".into(),
        sequence_audio::TrackMix { gain: 0.75, balance: -0.25, mute: false, solo: false },
    );
    mix
}

#[test]
fn mezcla_y_cues_en_journal_con_undo_redo_exacto() {
    let f = Fixture::new("undo");
    let inicial = commands::status(&f.journal()).unwrap();
    let view = commands::view(&f.journal()).unwrap();
    assert!(mezcla_cues::mezcla(&view.document).unwrap().is_none());
    assert!(mezcla_cues::cues(&view.document).unwrap().is_none());

    // Una transacción: mezcla + cues juntos.
    let recibo = f.commit(
        0,
        "mezcla-cues-1",
        Action::Edit {
            ops: vec![
                Edit::SetMix { mezcla: Some(serde_json::to_value(mezcla()).unwrap()) },
                Edit::SetSubtitleCues { cues: Some(serde_json::to_value(cues()).unwrap()) },
            ],
        },
    );
    assert!(recibo.affected_items.contains(&"mezcla".to_string()), "{recibo:?}");
    assert!(recibo.affected_items.contains(&"subtitulos".to_string()), "{recibo:?}");
    let view = commands::view(&f.journal()).unwrap();
    let guardada = mezcla_cues::mezcla(&view.document).unwrap().unwrap();
    assert_eq!(guardada.master_gain, 0.25);
    assert_eq!(guardada.tracks["A1"].balance, -0.25);
    assert!(guardada.expected_revision.is_none(), "sin pines de exportación en el journal");
    assert_eq!(mezcla_cues::cues(&view.document).unwrap(), Some(cues()));

    // Undo restaura el hash exacto y retira ambos registros; redo los devuelve.
    let undo = f.commit(1, "undo-1", Action::Undo);
    assert_eq!(undo.document_sha256, inicial.document_sha256);
    let view = commands::view(&f.journal()).unwrap();
    assert!(mezcla_cues::mezcla(&view.document).unwrap().is_none());
    assert!(mezcla_cues::cues(&view.document).unwrap().is_none());
    let redo = f.commit(2, "redo-1", Action::Redo);
    assert_eq!(redo.document_sha256, recibo.document_sha256);

    // Inválidos rechazan sin mover la revisión: cues solapados y
    // ganancia fuera de cota nunca entran al journal.
    let solapados = Cues::nuevos(
        0,
        vec![
            Cue { start: 0, end: 60, text: "a".into() },
            Cue { start: 30, end: 90, text: "b".into() },
        ],
    );
    assert!(commands::commit(
        &f.journal(),
        Request {
            expected_revision: 3,
            request_id: "cues-malos".into(),
            change: Action::Edit {
                ops: vec![Edit::SetSubtitleCues {
                    cues: Some(serde_json::to_value(solapados).unwrap())
                }],
            },
        },
    )
    .is_err());
    let mut mala = mezcla();
    mala.master_gain = 99.0;
    assert!(commands::commit(
        &f.journal(),
        Request {
            expected_revision: 3,
            request_id: "mezcla-mala".into(),
            change: Action::Edit {
                ops: vec![Edit::SetMix { mezcla: Some(serde_json::to_value(mala).unwrap()) }],
            },
        },
    )
    .is_err());
    assert_eq!(commands::status(&f.journal()).unwrap().revision, 3);

    // journalar es idempotente si ya está guardado.
    let status = mezcla_cues::journalar(&f.journal(), &mezcla(), Some(&cues())).unwrap();
    assert_eq!(status.revision, 3);
}

#[test]
fn mp4_escritorio_con_subtitulos_mov_text_y_mezcla_journalada() {
    let f = Fixture::new("mp4");
    let j = f.journal();
    let cache = f.0.join("cache");
    let blocks = f.0.join("blocks");
    fs::create_dir_all(&cache).unwrap();
    fs::create_dir_all(&blocks).unwrap();
    let r = Runner::default();

    // Como el escritorio: journalar antes de exportar.
    let status = mezcla_cues::journalar(&j, &mezcla(), Some(&cues())).unwrap();
    let mut mix = mezcla();
    mix.expected_revision = Some(status.revision);
    mix.expected_document_sha256 = Some(status.document_sha256.clone());
    let out = f.0.join("programa.mp4");
    let report = sequence::render_program(
        &j,
        &out,
        &cache,
        &r,
        128,
        &mix,
        &blocks,
        32,
        None,
        (status.revision, status.document_sha256.clone()),
    )
    .unwrap();
    assert_eq!(report["mezcla_origen"], "journal");
    assert_eq!(report["subtitulos"]["ruta"], "pista_mov_text");
    assert_eq!(report["subtitulos"]["origen"], "cues_escritorio_journal");
    assert_eq!(report["subtitulos"]["cues"], 2);
    assert_eq!(report["subtitulos"]["codec_verificado"], "mov_text");
    assert!(report["subtitulos"]["error_max_muestras_48k"].as_u64().unwrap() <= 24);

    // La pista existe en el archivo y lleva los textos journalados.
    let probe = Command::new("ffprobe")
        .args([
            "-v", "error", "-select_streams", "s:0", "-show_entries",
            "stream=codec_name,codec_type", "-of", "json",
        ])
        .arg(&out)
        .output()
        .unwrap();
    let probe: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
    assert_eq!(probe["streams"][0]["codec_name"], "mov_text", "{probe}");
    let srt = f.0.join("extraidos.srt");
    let extraer = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(&out)
        .args(["-map", "0:s:0"])
        .arg(&srt)
        .output()
        .unwrap();
    assert!(extraer.status.success(), "{}", String::from_utf8_lossy(&extraer.stderr));
    let texto = fs::read_to_string(&srt).unwrap();
    assert!(texto.contains("Hola desde el journal"), "{texto}");
    assert!(texto.contains("Segunda frase"), "{texto}");
    // Desfase de 15 cuadros a 30 fps = 0,5 s en el primer cue.
    assert!(texto.contains("00:00:00,500"), "{texto}");

    // Una mezcla distinta de la journalada se abstiene, no exporta otra.
    let mut otra = mezcla();
    otra.master_gain = 1.0;
    otra.expected_revision = Some(status.revision);
    otra.expected_document_sha256 = Some(status.document_sha256.clone());
    let error = sequence::render_program(
        &j,
        &f.0.join("otra.mp4"),
        &cache,
        &r,
        128,
        &otra,
        &blocks,
        32,
        None,
        (status.revision, status.document_sha256.clone()),
    )
    .unwrap_err();
    assert!(error.to_string().contains("difiere de la journalada"), "{error}");

    // WAV de preview/export con la misma mezcla journalada: el PCM
    // difiere del de la mezcla por defecto (la journalada manda).
    let view = commands::view(&j).unwrap();
    let total = view.document.sequence.samples as u64;
    let wav = f.0.join("mezcla.wav");
    let informe_wav =
        sequence_audio::render_wav(&j, &wav, &cache, 0, total, &mix, &r, 128, &blocks, 32)
            .unwrap();
    assert_eq!(informe_wav["revision"], status.revision);

    // Deshacer el guardado retira mezcla y cues: el MP4 ya no lleva
    // pista y la mezcla vuelve a ser la explícita por defecto, con
    // otro PCM máster.
    f.commit(status.revision, "undo-journalar", Action::Undo);
    let status2 = commands::status(&j).unwrap();
    let mut defecto = sequence_audio::Mix::default();
    defecto.expected_revision = Some(status2.revision);
    defecto.expected_document_sha256 = Some(status2.document_sha256.clone());
    let out2 = f.0.join("sin-subs.mp4");
    let report2 = sequence::render_program(
        &j,
        &out2,
        &cache,
        &r,
        128,
        &defecto,
        &blocks,
        32,
        None,
        (status2.revision, status2.document_sha256.clone()),
    )
    .unwrap();
    assert_eq!(report2["subtitulos"]["ruta"], "sin_subtitulos_en_journal");
    assert_eq!(report2["mezcla_origen"], "explicita_sin_journal");
    assert_ne!(
        report["master_pcm_sha256"], report2["master_pcm_sha256"],
        "la mezcla journalada cambia el PCM máster"
    );
}
