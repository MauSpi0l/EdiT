//! Cuarta ola: pista de subtítulos en el documento del editor.
//! Cues de corrientes aplicados en la transacción del plan (ya sin
//! abstención por falta de pista), importación SRT/VTT/TTML como
//! primitiva aprobada, ida y vuelta sin pérdida con rechazo explícito
//! de lo no representable, undo con hash exacto y compatibilidad con
//! proyectos previos sin pista.
use douno_studio::{
    commands::{self, Action, Edit, Request},
    migration, primitivas,
};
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
    fn new(tag: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "studio-pista-subs-{}-{}-{}",
            tag,
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo");
        for name in [
            "red.mp4",
            "blue.mp4",
            "green.mp4",
            "music.wav",
            "production.studio.json",
        ] {
            fs::copy(demo.join(name), p.join(name)).unwrap();
        }
        migration::migrate(&p.join("production.studio.json"), &p.join("v2.json")).unwrap();
        commands::init(&p.join("v2.json"), &p.join("journal")).unwrap();
        Self(p)
    }
    fn journal(&self) -> PathBuf {
        self.0.join("journal")
    }
    fn request(&self, rev: u64, id: &str, change: Action) -> commands::Receipt {
        commands::commit(
            &self.journal(),
            Request {
                expected_revision: rev,
                request_id: id.into(),
                change,
            },
        )
        .unwrap()
    }
    fn status(&self) -> commands::Status {
        commands::status(&self.journal()).unwrap()
    }
    fn pista(&self) -> Option<primitivas::PistaGuardada> {
        let view = commands::view(&self.journal()).unwrap();
        primitivas::pista_subtitulos(&view.document).unwrap()
    }
    /// Quita títulos y desbloquea BLUE: el montaje queda calificable.
    fn preparar(&self) -> u64 {
        let view = commands::view(&self.journal()).unwrap();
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
            self.request(
                rev,
                "quitar-titulos",
                Action::Edit {
                    ops: titulos
                        .into_iter()
                        .map(|id| Edit::DeleteTitle { id })
                        .collect(),
                },
            );
            rev += 1;
        }
        self.request(
            rev,
            "desbloquear-blue",
            Action::Edit {
                ops: vec![Edit::SetLocked {
                    id: BLUE.into(),
                    locked: false,
                }],
            },
        );
        rev + 1
    }
    /// Aplica una op de primitiva con preview+digest y devuelve el recibo.
    fn aplicar(&self, op: Edit) -> commands::Receipt {
        let preview = primitivas::preview(&self.journal(), &op).unwrap();
        let motivos = preview["motivos"].as_array().unwrap();
        assert!(!motivos.is_empty(), "sin motivos visibles");
        let approval = preview["approval_sha256"].as_str().unwrap().to_string();
        let rev = self.status().revision;
        assert!(primitivas::commit(&self.journal(), op.clone(), &"0".repeat(64)).is_err());
        assert_eq!(self.status().revision, rev, "digest alterado publicó algo");
        let out = primitivas::commit(&self.journal(), op, &approval).unwrap();
        serde_json::from_value(out["receipt"].clone()).unwrap()
    }
}

fn frase(texto: &str, inicio: u64, por_palabra: u64) -> douno_corrientes::subtitulos::Frase {
    douno_corrientes::subtitulos::Frase {
        palabras: texto
            .split_whitespace()
            .enumerate()
            .map(|(i, p)| douno_corrientes::subtitulos::Palabra {
                texto: p.into(),
                inicio: inicio + i as u64 * por_palabra,
                fin: inicio + (i as u64 + 1) * por_palabra,
            })
            .collect(),
    }
}

/// Material medido de la secuencia demo: 360 frames = 576000 muestras,
/// con frases temporizadas dentro de la secuencia.
fn material_con_frases() -> (
    douno_corrientes::flujo::Referencia,
    douno_corrientes::flujo::Material,
) {
    let duracion = 360 * 1600u64;
    let referencia = douno_corrientes::flujo::Referencia {
        ritmo: douno_corrientes::respira::ReferenciaRitmo {
            duraciones_plano: vec![96000; 6],
            pausas: vec![12000],
            energia: vec![0.5; 6],
        },
        paleta: douno_corrientes::iris::Paleta {
            mediana_lineal: [0.30, 0.22, 0.16],
        },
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
        paleta: douno_corrientes::iris::Paleta {
            mediana_lineal: [0.18, 0.20, 0.24],
        },
        medicion: douno_corrientes::sonido::MedicionAudio {
            integrado_lufs: Some(-21.0),
            pico_dbfs: -9.0,
            dc: [0.0, 0.0],
        },
        frases: vec![
            frase("el montaje respira", 0, 12_000),
            frase("y la geodésica protege la frase", 192_000, 12_000),
        ],
    };
    (referencia, material)
}

fn op_corrientes(
    referencia: &douno_corrientes::flujo::Referencia,
    material: &douno_corrientes::flujo::Material,
) -> Edit {
    primitivas::op_corrientes(
        &serde_json::to_value(referencia).unwrap(),
        &serde_json::to_value(material).unwrap(),
        "horizontal",
    )
    .unwrap()
}

#[test]
fn corrientes_con_cues_aplican_pista_y_undo_exacto() {
    let f = Fixture::new("cues");
    let rev = f.preparar();
    let (referencia, material) = material_con_frases();

    // τ no identidad (0,5×, cámara lenta) se abstiene por la fuente
    // representable —límite declarado del paquete WSOLA—, ya no por
    // falta de pista ni por τ en sí.
    let mut referencia_larga = referencia.clone();
    referencia_larga.duracion *= 2;
    let preview =
        primitivas::preview_aplicar(&f.journal(), &op_corrientes(&referencia_larga, &material))
            .unwrap();
    assert_eq!(preview["califica"], false, "{preview}");
    let motivos: Vec<&str> = preview["motivos_abstencion"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();
    assert!(
        motivos.iter().any(|m| m.contains("cámara lenta excede la fuente representable")),
        "{motivos:?}"
    );
    assert!(
        !motivos.iter().any(|m| m.contains("no hay pista")),
        "la abstención de cues sigue presente: {motivos:?}"
    );
    assert_eq!(f.status().revision, rev);

    // Con τ identidad el plan con cues califica y declara la pista.
    let op = op_corrientes(&referencia, &material);
    let Edit::SetPrimitive { registro } = &op else {
        unreachable!()
    };
    let digest_plan = registro.digest.clone();
    let propuesta: douno_corrientes::flujo::PropuestaCompleta =
        serde_json::from_value(registro.payload.clone()).unwrap();
    assert_eq!(propuesta.subtitulos.datos.len(), 2, "cues del plan");
    let before = f.status();
    let preview = primitivas::preview_aplicar(&f.journal(), &op).unwrap();
    assert_eq!(preview["califica"], true, "{preview}");
    assert_eq!(preview["aplicacion"]["subtitulos"]["cues"], 2);
    assert_eq!(
        preview["aplicacion"]["subtitulos"]["reemplaza_pista_previa"],
        false
    );
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    assert!(primitivas::commit_aplicar(&f.journal(), op.clone(), &"0".repeat(64)).is_err());
    assert_eq!(f.status().revision, rev, "digest alterado publicó algo");

    let out = primitivas::commit_aplicar(&f.journal(), op, &approval).unwrap();
    let receipt: commands::Receipt = serde_json::from_value(out["receipt"].clone()).unwrap();
    assert_eq!(receipt.revision, rev + 1, "una sola transacción");

    // La pista quedó en el documento, citada por el plan y su digest,
    // con los cues exactos aprobados (tiempos y líneas sin reescribir).
    let guardada = f.pista().expect("pista tras aplicar el plan");
    assert_eq!(guardada.origen, "corrientes:un-clic");
    assert_eq!(guardada.digest, digest_plan, "digest de aprobación intacto");
    assert_eq!(guardada.pista.cues.len(), 2);
    for (cue_pista, cue_plan) in guardada.pista.cues.iter().zip(&propuesta.subtitulos.datos) {
        assert_eq!(
            (cue_pista.inicio, cue_pista.fin),
            (cue_plan.inicio, cue_plan.fin)
        );
        let lineas: Vec<&str> = cue_pista
            .lineas
            .iter()
            .map(|l| l[0].texto.as_str())
            .collect();
        assert_eq!(
            lineas,
            cue_plan
                .lineas
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
        );
    }
    // Ida y vuelta de la pista aplicada a los tres formatos.
    for formato in ["srt", "vtt", "ttml"] {
        let texto = primitivas::exportar_subtitulos(&f.journal(), formato).unwrap();
        let vuelta = primitivas::importar_a_pista(&texto, Some(formato)).unwrap();
        assert_eq!(vuelta, guardada.pista, "ida y vuelta {formato}");
    }
    assert!(
        primitivas::exportar_subtitulos(&f.journal(), "srt")
            .unwrap()
            .contains("el montaje respira")
    );

    // Undo restaura el hash exacto y se lleva la pista; redo reaplica.
    f.request(rev + 1, "undo-plan", Action::Undo);
    assert_eq!(
        f.status().document_sha256,
        before.document_sha256,
        "undo no exacto"
    );
    assert!(f.pista().is_none());
    f.request(rev + 2, "redo-plan", Action::Redo);
    assert_eq!(
        f.status().document_sha256,
        receipt.document_sha256,
        "redo no reaplica"
    );
    assert_eq!(f.pista().unwrap(), guardada);
    println!("corrientes con cues: pista de 2 cues en la transacción, undo exacto");
}

#[test]
fn plan_sin_cues_conserva_pista_previa_y_con_cues_la_reemplaza() {
    let f = Fixture::new("reemplazo");
    let rev = f.preparar();
    // Pista importada primero.
    let srt = "1\n00:00:00,500 --> 00:00:02,000\npista importada\n\n";
    f.aplicar(primitivas::op_importar_subtitulos(srt, Some("srt")).unwrap());
    let importada = f.pista().unwrap();
    assert_eq!(importada.origen, "subtitulos:pista");

    // Plan sin frases: aplica y conserva la pista importada.
    let (referencia, mut material) = material_con_frases();
    material.frases = vec![];
    let op = op_corrientes(&referencia, &material);
    let preview = primitivas::preview_aplicar(&f.journal(), &op).unwrap();
    assert_eq!(preview["califica"], true, "{preview}");
    assert_eq!(preview["aplicacion"]["subtitulos"]["cues"], 0);
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    primitivas::commit_aplicar(&f.journal(), op, &approval).unwrap();
    assert_eq!(
        f.pista().unwrap(),
        importada,
        "el plan sin cues pisó la pista"
    );
    assert_eq!(f.status().revision, rev + 2);

    // Deshecho ese plan, uno con cues reemplaza la pista importada en
    // su transacción (declarado en la vista previa) y undo la devuelve.
    f.request(rev + 2, "undo-sin-cues", Action::Undo);
    let con_importada = f.status();
    assert_eq!(f.pista().unwrap(), importada);
    let (referencia, material) = material_con_frases();
    let op = op_corrientes(&referencia, &material);
    let preview = primitivas::preview_aplicar(&f.journal(), &op).unwrap();
    assert_eq!(preview["califica"], true, "{preview}");
    assert_eq!(
        preview["aplicacion"]["subtitulos"]["reemplaza_pista_previa"],
        true
    );
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    primitivas::commit_aplicar(&f.journal(), op, &approval).unwrap();
    let del_plan = f.pista().unwrap();
    assert_eq!(del_plan.origen, "corrientes:un-clic");
    assert_eq!(del_plan.pista.cues.len(), 2);
    let lista = primitivas::list(&f.journal()).unwrap();
    assert!(
        lista["primitivas"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["clase"] != "subtitle_track"),
        "el registro de la pista sustituida sigue vivo: {lista}"
    );
    let rev = f.status().revision;
    f.request(rev, "undo-con-cues", Action::Undo);
    assert_eq!(
        f.status().document_sha256,
        con_importada.document_sha256,
        "undo no exacto"
    );
    assert_eq!(f.pista().unwrap(), importada);
    println!("plan sin cues conserva la pista; con cues la reemplaza y undo la devuelve");
}

const SRT_ESTILO: &str = "1\n00:00:00,500 --> 00:00:02,500\n<b>hola</b> <font color=\"#ff8800\">mundo</font>\nsegunda línea\n\n2\n00:00:03,000 --> 00:00:05,000\n<i>geodésica</i> &amp; respiro\n\n";

#[test]
fn importar_exportar_pista_ida_vuelta_y_rechazos() {
    let f = Fixture::new("ida-vuelta");
    let receipt = f.aplicar(primitivas::op_importar_subtitulos(SRT_ESTILO, Some("srt")).unwrap());
    let guardada = f.pista().unwrap();
    assert_eq!(guardada.pista.cues.len(), 2);
    assert_eq!(guardada.pista.cues[0].inicio, 500 * 48);
    // SRT→pista→SRT/VTT/TTML→pista sin pérdida (estilo y color cruzan).
    for formato in ["srt", "vtt", "ttml"] {
        let texto = primitivas::exportar_subtitulos(&f.journal(), formato).unwrap();
        assert_eq!(
            primitivas::importar_a_pista(&texto, Some(formato)).unwrap(),
            guardada.pista,
            "ida y vuelta {formato}: {texto}"
        );
    }

    // VTT con id, voz y ajuste: solo VTT lo representa exacto.
    let vtt =
        "WEBVTT\n\ncue-1\n00:00:01.000 --> 00:00:03.000 align:start\n<v Mau>hola pista</v>\n\n";
    let antes = f.status();
    f.aplicar(primitivas::op_importar_subtitulos(vtt, Some("vtt")).unwrap());
    let pista_vtt = f.pista().unwrap();
    assert_eq!(pista_vtt.pista.cues[0].id.as_deref(), Some("cue-1"));
    let texto = primitivas::exportar_subtitulos(&f.journal(), "vtt").unwrap();
    assert_eq!(
        primitivas::importar_a_pista(&texto, Some("vtt")).unwrap(),
        pista_vtt.pista
    );
    let err = primitivas::exportar_subtitulos(&f.journal(), "srt").unwrap_err();
    assert!(err.to_string().contains("perdería"), "{err}");
    assert!(
        primitivas::exportar_subtitulos(&f.journal(), "ttml").is_err(),
        "voz en TTML"
    );

    // Undo devuelve la pista SRT exacta; redo, la VTT.
    let rev = f.status().revision;
    f.request(rev, "undo-vtt", Action::Undo);
    assert_eq!(
        f.status().document_sha256,
        antes.document_sha256,
        "undo no exacto"
    );
    assert_eq!(f.pista().unwrap(), guardada);
    f.request(rev + 1, "redo-vtt", Action::Redo);
    assert_eq!(f.pista().unwrap(), pista_vtt);
    assert_ne!(receipt.document_sha256, f.status().document_sha256);

    // TTML con idioma y metadata: ida y vuelta TTML; SRT/VTT rechazan.
    let ttml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tt xmlns=\"http://www.w3.org/ns/ttml\" xml:lang=\"es\">\n<head>\n<metadata><title>EdiT</title></metadata>\n</head>\n<body>\n<div>\n<p begin=\"00:00:01.000\" end=\"00:00:03.000\">hola ttml</p>\n</div>\n</body>\n</tt>\n";
    f.aplicar(primitivas::op_importar_subtitulos(ttml, Some("ttml")).unwrap());
    let pista_ttml = f.pista().unwrap();
    assert_eq!(pista_ttml.pista.idioma.as_deref(), Some("es"));
    assert!(pista_ttml.pista.metadata_ttml.is_some());
    let texto = primitivas::exportar_subtitulos(&f.journal(), "ttml").unwrap();
    assert_eq!(
        primitivas::importar_a_pista(&texto, Some("ttml")).unwrap(),
        pista_ttml.pista
    );
    for formato in ["srt", "vtt"] {
        let err = primitivas::exportar_subtitulos(&f.journal(), formato).unwrap_err();
        assert!(err.to_string().contains("perdería"), "{formato}: {err}");
    }

    // Quitar el registro quita la pista; undo la restaura exacta.
    let antes = f.status();
    let rev = antes.revision;
    f.aplicar(Edit::RemovePrimitive {
        id: "subtitulos:pista".into(),
    });
    assert!(f.pista().is_none());
    assert!(primitivas::exportar_subtitulos(&f.journal(), "srt").is_err());
    f.request(rev + 1, "undo-quitar", Action::Undo);
    assert_eq!(
        f.status().document_sha256,
        antes.document_sha256,
        "undo no exacto"
    );
    assert_eq!(f.pista().unwrap(), pista_ttml);

    // Rechazos explícitos, sin pérdida silenciosa.
    assert!(
        primitivas::op_importar_subtitulos(
            "1\n00:00:01,000 --> 00:00:02,000\n<marquee>hola</marquee>\n",
            Some("srt")
        )
        .is_err()
    );
    assert!(
        primitivas::op_importar_subtitulos(
            "WEBVTT\n\n00:00:01.000 --> 00:00:02.000 inventado:si\nhola\n",
            Some("vtt")
        )
        .is_err()
    );
    // Cue no alineado al milisegundo (como puede traer un plan): la
    // exportación rechaza en vez de redondear.
    let mut sub_ms = pista_ttml.pista.clone();
    sub_ms.idioma = None;
    sub_ms.metadata_ttml = None;
    sub_ms.cues[0].inicio += 1;
    let err = primitivas::exportar_pista(&sub_ms, "srt").unwrap_err();
    assert!(
        err.to_string().contains("no alineado al milisegundo"),
        "{err}"
    );
    println!("ida y vuelta SRT/VTT/TTML sobre pista con rechazos explícitos");
}

#[test]
fn proyecto_previo_sin_pista_carga_y_digest_alterado_rechaza() {
    let f = Fixture::new("previo");
    // Compatibilidad: sin la clave nueva, sin pista, hash intacto.
    assert!(f.pista().is_none());
    let lista = primitivas::list(&f.journal()).unwrap();
    assert!(lista["pista_subtitulos"].is_null());
    let view = commands::view(&f.journal()).unwrap();
    assert!(
        view.document
            .settings
            .get(primitivas::SUBTITULOS_KEY)
            .is_none()
    );
    assert!(primitivas::exportar_subtitulos(&f.journal(), "srt").is_err());
    // La clave reservada no puede venir en el baseline V1.
    let mut doc: serde_json::Value =
        serde_json::from_slice(&fs::read(f.0.join("production.studio.json")).unwrap()).unwrap();
    doc[primitivas::SUBTITULOS_KEY] = serde_json::json!({});
    fs::write(
        f.0.join("production.studio.json"),
        serde_json::to_vec(&doc).unwrap(),
    )
    .unwrap();
    assert!(
        migration::migrate(&f.0.join("production.studio.json"), &f.0.join("v2b.json")).is_err()
    );

    // Registro con motivos alterados tras aprobar: el journal rechaza.
    let op = primitivas::op_importar_subtitulos(SRT_ESTILO, Some("srt")).unwrap();
    let Edit::SetPrimitive { mut registro } = op else {
        unreachable!()
    };
    registro.motivos.push("motivo no aprobado".into());
    assert!(
        commands::commit(
            &f.journal(),
            Request {
                expected_revision: 0,
                request_id: "alterado".into(),
                change: Action::Edit {
                    ops: vec![Edit::SetPrimitive { registro }]
                },
            },
        )
        .is_err()
    );
    assert_eq!(f.status().revision, 0);

    // Pista manipulada en el documento sin reaprobación: no valida.
    f.aplicar(primitivas::op_importar_subtitulos(SRT_ESTILO, Some("srt")).unwrap());
    let view = commands::view(&f.journal()).unwrap();
    let mut manipulado = view.document.clone();
    manipulado.settings[primitivas::SUBTITULOS_KEY]["pista"]["cues"][0]["lineas"][0][0]["texto"] =
        serde_json::json!("texto cambiado sin aprobar");
    assert!(primitivas::validate_all(&manipulado).is_err());
    primitivas::validate_all(&view.document).unwrap();

    // Cue fuera de la secuencia (demo: 12 s): rechazo, no recorte.
    let fuera = "1\n00:00:11,000 --> 00:00:20,000\nfuera de la secuencia\n\n";
    let op = primitivas::op_importar_subtitulos(fuera, Some("srt")).unwrap();
    let err = primitivas::preview(&f.journal(), &op).unwrap_err();
    assert!(err.to_string().contains("fuera de la secuencia"), "{err}");
    println!("proyecto previo sin pista carga igual; digest/pista alterados rechazan");
}

#[test]
fn estilo_que_acorta_bajo_la_pista_se_abstiene() {
    // El plan de estilo no reubica la pista: si su nueva duración la
    // deja fuera, abstención precisa en vez de recortarla en silencio.
    const RED: &str = "v:8cf4422ae61ce38038243bbb";
    const GREEN: &str = "v:605b595a3206b2286a79cca7";
    let f = Fixture::new("estilo-pista");
    f.preparar();
    let srt = "1\n00:00:09,000 --> 00:00:11,000\ncue tardío\n\n";
    f.aplicar(primitivas::op_importar_subtitulos(srt, Some("srt")).unwrap());

    let rojo = vec![200u8, 40, 40].repeat(16 * 16);
    let azul = vec![40u8, 40, 200].repeat(16 * 16);
    let verde = vec![40u8, 200, 40].repeat(16 * 16);
    let frames: Vec<douno_style_reference::Frame> = (0..180)
        .map(|i| douno_style_reference::Frame {
            rgb: if i < 60 {
                &rojo
            } else if i < 120 {
                &azul
            } else {
                &verde
            },
        })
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
    let mut profile = douno_style_reference::StyleProfile::from_analysis("ritmo-2s", &analysis);
    profile.audio.integrated_lufs = Some(-16.0);
    profile.audio.loudness_range_lu = Some(8.0);
    profile.audio.sample_peak_dbfs = Some(-3.0);
    let material = serde_json::json!({
        "clips": [
            {"id": RED, "duration_s": 5.0, "mean_color": {"r": 0.7, "g": 0.2, "b": 0.2}, "palette": [], "energy": 0.5},
            {"id": BLUE, "duration_s": 3.0, "mean_color": {"r": 0.2, "g": 0.2, "b": 0.7}, "palette": [], "energy": 0.5},
            {"id": GREEN, "duration_s": 4.0, "mean_color": {"r": 0.2, "g": 0.7, "b": 0.2}, "palette": [], "energy": 0.5}
        ],
        "source_audio": {"integrated_lufs": -23.0, "loudness_range_lu": 8.0, "sample_peak_dbfs": -9.0, "crest_factor_db": 12.0},
        "source_mean": {"r": 0.37, "g": 0.37, "b": 0.37},
        "source_luma_std": 0.2,
        "target_duration_s": 6.0
    });
    let op = primitivas::op_estilo(&serde_json::to_value(&profile).unwrap(), &material).unwrap();
    let rev = f.status().revision;
    let preview = primitivas::preview_aplicar(&f.journal(), &op).unwrap();
    assert_eq!(preview["califica"], false, "{preview}");
    let motivos: Vec<&str> = preview["motivos_abstencion"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();
    assert!(
        motivos.iter().any(|m| m.contains("pista de subtítulos")),
        "{motivos:?}"
    );
    assert_eq!(f.status().revision, rev, "la abstención publicó algo");
    assert!(f.pista().is_some(), "la pista se perdió en la abstención");
}
