//! Segunda ola, paquete 4 (componer): la limpieza aprobada se ejecuta en
//! el export completo por streaming y el plan de estilo/corrientes se
//! aplica de verdad como una sola transacción del journal.
use douno_studio::{commands, migration, primitivas, sequence_audio, Runner};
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
            "studio-componer-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn journal(&self) -> PathBuf {
        self.0.join("journal")
    }
}

fn ruido(n: usize, seed: u32, amp: f64) -> Vec<f64> {
    let mut s = seed.max(1);
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            (s as f64 / u32::MAX as f64 * 2. - 1.) * amp
        })
        .collect()
}

/// Diálogo sintético conocido + daño (hiss, hum 50 Hz, clicks): la SNR
/// contra la referencia limpia es medible antes y después del export.
fn sintetico(seconds: usize) -> (Vec<[f32; 2]>, Vec<[f32; 2]>, Vec<[f32; 2]>) {
    let n = seconds * 48000;
    let mut clean = vec![[0f32; 2]; n];
    for (i, f) in clean.iter_mut().enumerate() {
        let t = i as f64 / 48000.;
        let phase = t % 1.0;
        let v = if phase < 0.55 {
            (1..=12)
                .map(|k| 0.16 / k as f64 * (2. * std::f64::consts::PI * 180. * k as f64 * t).sin())
                .sum::<f64>()
        } else if phase < 0.7 {
            0.22 * (2. * std::f64::consts::PI * 7600. * t).sin()
                + 0.14 * (2. * std::f64::consts::PI * 8900. * t).sin()
        } else {
            0.
        };
        *f = [v as f32, v as f32];
    }
    let hiss = ruido(n, 12345, 0.045);
    let mut damaged = clean.clone();
    for (i, f) in damaged.iter_mut().enumerate() {
        let t = i as f64 / 48000.;
        let hum: f64 =
            (1..=4).map(|k| 0.03 * (2. * std::f64::consts::PI * 50. * k as f64 * t).sin()).sum();
        let v = f[0] as f64 + hiss[i] + hum;
        *f = [v as f32, v as f32];
    }
    for at in (20000..n).step_by(7 * 48000) {
        damaged[at] = [damaged[at][0] + 0.9, damaged[at][1] + 0.9];
    }
    let profile: Vec<[f32; 2]> =
        ruido(48000, 777, 0.045).into_iter().map(|v| [v as f32, v as f32]).collect();
    (clean, damaged, profile)
}

fn snr_db(clean: &[[f32; 2]], x: &[[f32; 2]]) -> f64 {
    let (mut signal, mut error) = (0f64, 0f64);
    for (a, b) in clean.iter().zip(x) {
        for ch in 0..2 {
            signal += (a[ch] as f64).powi(2);
            error += ((b[ch] - a[ch]) as f64).powi(2);
        }
    }
    10. * (signal / error.max(1e-18)).log10()
}

fn write_wav16(path: &Path, x: &[[f32; 2]]) {
    let data = (x.len() * 4) as u32;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&48000u32.to_le_bytes());
    b.extend_from_slice(&192000u32.to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for f in x {
        for v in f {
            b.extend_from_slice(&((v.clamp(-1., 1.) * 32767.) as i16).to_le_bytes());
        }
    }
    fs::write(path, b).unwrap();
}

fn read_raw(path: &Path) -> Vec<[f32; 2]> {
    fs::read(path)
        .unwrap()
        .chunks_exact(8)
        .map(|c| {
            [
                f32::from_le_bytes(c[..4].try_into().unwrap()),
                f32::from_le_bytes(c[4..].try_into().unwrap()),
            ]
        })
        .collect()
}

fn aprobar(f: &Fixture, op: commands::Edit) {
    let preview = primitivas::preview(&f.journal(), &op).unwrap();
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    primitivas::commit(&f.journal(), op, &approval).unwrap();
}

#[test]
#[ignore = "requires FFmpeg"]
fn export_completo_40s_limpia_por_streaming_y_mide() {
    let f = Fixture::new("limpieza");
    let seconds = 40usize;
    let (clean, damaged, profile) = sintetico(seconds);
    write_wav16(&f.0.join("danado.wav"), &damaged);
    write_wav16(&f.0.join("ruido.wav"), &profile);
    // Material >30 s: vídeo color + diálogo dañado PCM (sin pérdida con
    // pérdida que maquille la SNR), generado con FFmpeg.
    let out = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "color=c=red:s=320x180:r=30", "-i"])
        .arg(f.0.join("danado.wav"))
        .args(["-t", "40", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "pcm_s16le", "-shortest"])
        .arg(f.0.join("dialogo.mov"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let sha = douno_studio::hash(&f.0.join("dialogo.mov")).unwrap();
    let project = serde_json::json!({
        "schema": 1, "profile": "test", "tone": "cine", "music": "", "font": "",
        "look": "neutral", "fit": "contain", "music_gain": 0.22,
        "normalize": false, "clean_dialogue": true, "room_tone": "ruido.wav",
        "noise_db": 10.0, "video_backend": "compatible", "assume_sdr": true,
        "shots": [{
            "path": "dialogo.mov", "available": 1200, "has_audio": true,
            "sha256": sha, "id": "dialogo40", "start": 0, "frames": 1200,
            "locked": false, "dialogue": true, "title": "", "template": "none",
            "reason": "sintetico 40 s", "native_style": ""
        }]
    });
    fs::write(f.0.join("proyecto.json"), serde_json::to_vec(&project).unwrap()).unwrap();
    migration::migrate(&f.0.join("proyecto.json"), &f.0.join("v2.json")).unwrap();
    commands::init(&f.0.join("v2.json"), &f.journal()).unwrap();
    let r = Runner::default();
    let cache = f.0.join("cache");
    let total = (seconds * 48000) as u64;
    let snr_before = snr_db(&clean, &damaged);

    // Preset de diálogo completo aprobado por digest: antes se rechazaba
    // en export; ahora se ejecuta entero por streaming.
    aprobar(&f, primitivas::op_limpieza_dialogo().unwrap());
    let pcm = f.0.join("export.raw");
    let report = sequence_audio::render(
        &f.journal(), &pcm, &cache, 0, total, &sequence_audio::Mix::default(), &r, 128,
    )
    .unwrap();
    let cleaned = read_raw(&pcm);
    assert_eq!(cleaned.len() as u64, total);
    let rep = &report["audio_cleanup"]["report"];
    let stages: Vec<&str> = rep["stages"].as_array().unwrap().iter().map(|s| s.as_str().unwrap()).collect();
    println!(
        "export 40s preset completo: etapas {stages:?}; LUFS {} -> {}; TP {} -> {}; pasadas {}; estado {} bytes; SNR {snr_before:.2} -> {:.2} dB",
        rep["before"]["integrated_lufs"], rep["after"]["integrated_lufs"],
        rep["before"]["true_peak_dbtp"], rep["after"]["true_peak_dbtp"],
        rep["passes"], rep["bounded_state_bytes"],
        snr_db(&clean, &cleaned),
    );
    assert_eq!(stages.len(), 6, "{stages:?}");
    assert_eq!(rep["frames"], total);
    assert_eq!(rep["passes"], 3);
    assert!(rep["bounded_state_bytes"].as_u64().unwrap() < 8 * 1024 * 1024);
    let lufs_after = rep["after"]["integrated_lufs"].as_f64().unwrap();
    assert!((lufs_after + 16.).abs() < 0.3, "LUFS final {lufs_after}");
    assert!(rep["after"]["true_peak_dbtp"].as_f64().unwrap() <= -1.45);
    assert!((rep["before"]["integrated_lufs"].as_f64().unwrap() + 16.).abs() > 1.);
    assert_eq!(report["audio_cleanup"]["noise_profile"]["origin"], "room_tone");
    assert_eq!(report["audio_cleanup"]["raw_dialogue_forced"], true);
    assert_eq!(
        sequence_audio::output_sha256(&report),
        Some(douno_studio::hash(&pcm).unwrap().as_str())
    );

    // Configuración de restauración (de-click + de-hum + espectral): la
    // SNR contra la referencia limpia debe mejorar de verdad en export.
    let restauracion = douno_studio::audio_cleanup::Cleanup {
        declick: Some(Default::default()),
        dehum: Some(Default::default()),
        noise_reduction_db: Some(12.),
        ..Default::default()
    };
    let payload = serde_json::to_value(&restauracion).unwrap();
    let motivos = primitivas::motivos_de("audio_cleanup", &payload);
    aprobar(
        &f,
        commands::Edit::SetPrimitive {
            registro: primitivas::Registro::nuevo(
                "limpieza:dialogo".into(),
                "audio_cleanup".into(),
                None,
                None,
                payload,
                motivos,
            )
            .unwrap(),
        },
    );
    let pcm2 = f.0.join("export-restaurado.raw");
    let report2 = sequence_audio::render(
        &f.journal(), &pcm2, &cache, 0, total, &sequence_audio::Mix::default(), &r, 128,
    )
    .unwrap();
    let restored = read_raw(&pcm2);
    let snr_after = snr_db(&clean, &restored);
    println!(
        "export 40s restauración: SNR {snr_before:.2} -> {snr_after:.2} dB; LUFS {} -> {}",
        report2["audio_cleanup"]["report"]["before"]["integrated_lufs"],
        report2["audio_cleanup"]["report"]["after"]["integrated_lufs"],
    );
    assert!(snr_after > snr_before + 3., "SNR {snr_before:.2} -> {snr_after:.2}");

    // Perfil de ruido ilegible: abstención explícita, sin salida publicada.
    let pcm3 = f.0.join("export-fallido.raw");
    let mut mix = sequence_audio::Mix::default();
    mix.cleanup_noise = Some(f.0.join("no-existe.wav").to_string_lossy().into_owned());
    assert!(
        sequence_audio::render(&f.journal(), &pcm3, &cache, 0, total, &mix, &r, 128).is_err()
    );
    assert!(!pcm3.exists(), "no se publica salida parcial");
}

const RED: &str = "v:8cf4422ae61ce38038243bbb";
const BLUE: &str = "v:bfecacfbe2360231c1f4ce0f";
const GREEN: &str = "v:605b595a3206b2286a79cca7";

fn demo(tag: &str) -> Fixture {
    let f = Fixture::new(tag);
    let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo");
    for name in ["red.mp4", "blue.mp4", "green.mp4", "music.wav", "production.studio.json"] {
        fs::copy(demo.join(name), f.0.join(name)).unwrap();
    }
    migration::migrate(&f.0.join("production.studio.json"), &f.0.join("v2.json")).unwrap();
    commands::init(&f.0.join("v2.json"), &f.journal()).unwrap();
    f
}

fn request(f: &Fixture, rev: u64, id: &str, change: commands::Action) {
    commands::commit(
        &f.journal(),
        commands::Request { expected_revision: rev, request_id: id.into(), change },
    )
    .unwrap();
}

/// Quita títulos y desbloquea BLUE: el montaje queda calificable.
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
        request(
            f,
            rev,
            "quitar-titulos",
            commands::Action::Edit {
                ops: titulos
                    .into_iter()
                    .map(|id| commands::Edit::DeleteTitle { id })
                    .collect(),
            },
        );
        rev += 1;
    }
    request(
        f,
        rev,
        "desbloquear-blue",
        commands::Action::Edit {
            ops: vec![commands::Edit::SetLocked { id: BLUE.into(), locked: false }],
        },
    );
    rev + 1
}

fn geometria(f: &Fixture, id: &str) -> (i64, i64) {
    let view = commands::view(&f.journal()).unwrap();
    let item = view
        .document
        .sequence
        .tracks
        .iter()
        .flat_map(|t| &t.items)
        .find(|i| i.id == id)
        .unwrap();
    (item.timeline.start.ticks, item.timeline.end_exclusive.ticks)
}

#[test]
fn estilo_aplicado_cortes_lut_ganancia_undo_exacto() {
    let f = demo("estilo");
    // Referencia sintética: 3 planos de 2 s, cortes secos, paleta y LUFS.
    let rojo = vec![200u8, 40, 40].repeat(16 * 16);
    let azul = vec![40u8, 40, 200].repeat(16 * 16);
    let verde = vec![40u8, 200, 40].repeat(16 * 16);
    let frames: Vec<douno_style_reference::Frame> = (0..180)
        .map(|i| douno_style_reference::Frame {
            rgb: if i < 60 { &rojo } else if i < 120 { &azul } else { &verde },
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

    // Con títulos y BLUE bloqueado: abstención con motivos, sin publicar.
    let preview = primitivas::preview_aplicar(&f.journal(), &op).unwrap();
    assert_eq!(preview["califica"], false, "{preview}");
    let motivos = preview["motivos_abstencion"].as_array().unwrap();
    assert!(motivos.iter().any(|m| m.as_str().unwrap().contains("títulos")), "{motivos:?}");
    assert!(primitivas::commit_aplicar(&f.journal(), op.clone(), &"0".repeat(64)).is_err());
    assert_eq!(commands::status(&f.journal()).unwrap().revision, 0);

    let rev = preparar(&f);
    let before = commands::status(&f.journal()).unwrap();
    assert_eq!(before.revision, rev);
    let preview = primitivas::preview_aplicar(&f.journal(), &op).unwrap();
    assert_eq!(preview["califica"], true, "{preview}");
    assert!(!preview["motivos"].as_array().unwrap().is_empty());
    let cortes = preview["aplicacion"]["cortes"].as_array().unwrap();
    assert_eq!(cortes.len(), 3);
    assert_eq!(preview["aplicacion"]["ganancia_db"], 7.0);
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    // Digest alterado: rechaza sin publicar.
    assert!(primitivas::commit_aplicar(&f.journal(), op.clone(), &"0".repeat(64)).is_err());
    assert_eq!(commands::status(&f.journal()).unwrap().revision, rev);

    let out = primitivas::commit_aplicar(&f.journal(), op, &approval).unwrap();
    let receipt: commands::Receipt = serde_json::from_value(out["receipt"].clone()).unwrap();
    assert_eq!(receipt.revision, rev + 1, "una sola transacción");
    // Timeline con los cortes del plan: 3 segmentos de 60 frames.
    assert_eq!(geometria(&f, RED), (0, 60));
    assert_eq!(geometria(&f, BLUE), (60, 120));
    assert_eq!(geometria(&f, GREEN), (120, 180));
    let view = commands::view(&f.journal()).unwrap();
    assert_eq!(view.document.sequence.frames, 180);
    // LUT de paleta como look aplicado por clip.
    for id in [RED, BLUE, GREEN] {
        let fx = view.document.effects.get(&format!("color:{id}")).unwrap();
        let cube = fx.parameters["program"]["lut_cube"].as_str().unwrap();
        assert!(cube.contains("LUT_3D_SIZE 9"), "{id}");
        let item = view
            .document
            .sequence
            .tracks
            .iter()
            .flat_map(|t| &t.items)
            .find(|i| i.id == id)
            .unwrap();
        assert!(item.effects.contains(&format!("color:{id}")));
    }
    // Ganancia LUFS como ajuste de mezcla journalado.
    let mezcla = primitivas::mezcla(&view.document).unwrap().unwrap();
    assert_eq!(mezcla.gain_db, 7.0);
    assert_eq!(mezcla.ceiling_dbtp, Some(-1.0));
    // Quitar solo el registro no deshace el montaje: se exige undo.
    assert!(commands::commit(
        &f.journal(),
        commands::Request {
            expected_revision: rev + 1,
            request_id: "quitar-plan".into(),
            change: commands::Action::Edit {
                ops: vec![commands::Edit::RemovePrimitive { id: mezcla.origen.clone() }],
            },
        },
    )
    .is_err());

    // La ganancia se aplica de verdad en el export de audio.
    let pcm = f.0.join("mezcla.raw");
    let mut mix = sequence_audio::Mix::default();
    mix.raw_dialogue = true;
    mix.music_bus_gain = Some(0.0);
    let report = sequence_audio::render(
        &f.journal(), &pcm, &f.0.join("cache"), 0, 180 * 1600, &mix, &Runner::default(), 128,
    )
    .unwrap();
    assert_eq!(report["mezcla_aplicada"]["gain_db"], 7.0);
    let efectivo = report["mezcla_aplicada"]["master_gain_efectivo"].as_f64().unwrap();
    assert!((efectivo - 10f64.powf(7. / 20.)).abs() < 1e-9, "{efectivo}");

    // Undo restaura el hash exacto; redo reaplica el plan entero.
    request(&f, rev + 1, "undo-plan", commands::Action::Undo);
    assert_eq!(commands::status(&f.journal()).unwrap().document_sha256, before.document_sha256);
    request(&f, rev + 2, "redo-plan", commands::Action::Redo);
    assert_eq!(commands::status(&f.journal()).unwrap().document_sha256, receipt.document_sha256);
    println!("estilo aplicado: cortes 60/60/60, LUT 9³ por clip, ganancia +7 dB, undo exacto");
}

#[test]
fn corrientes_aplicadas_cortes_capa_ganancia_undo_exacto() {
    let f = demo("corrientes");
    // Plan sobre otro material (60 s): abstención con motivos.
    let (referencia, material) = douno_corrientes::flujo::sintetico(1);
    let op_ajeno = primitivas::op_corrientes(
        &serde_json::to_value(&referencia).unwrap(),
        &serde_json::to_value(&material).unwrap(),
        "horizontal",
    )
    .unwrap();
    let preview = primitivas::preview_aplicar(&f.journal(), &op_ajeno).unwrap();
    assert_eq!(preview["califica"], false, "{preview}");
    assert_eq!(commands::status(&f.journal()).unwrap().revision, 0);

    // Material medido de la secuencia demo: 360 frames = 576000 muestras.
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
    let op = primitivas::op_corrientes(
        &serde_json::to_value(&referencia).unwrap(),
        &serde_json::to_value(&material).unwrap(),
        "horizontal",
    )
    .unwrap();
    let rev = preparar(&f);
    let before = commands::status(&f.journal()).unwrap();
    let preview = primitivas::preview_aplicar(&f.journal(), &op).unwrap();
    assert_eq!(preview["califica"], true, "{preview}");
    let cortes: Vec<i64> = serde_json::from_value(
        preview["aplicacion"]["cortes_frame"].clone(),
    )
    .unwrap();
    assert!(!cortes.is_empty(), "sin cortes propuestos");
    assert_eq!(preview["aplicacion"]["ganancia_db"], 7.0);
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    assert!(primitivas::commit_aplicar(&f.journal(), op.clone(), &"0".repeat(64)).is_err());
    assert_eq!(commands::status(&f.journal()).unwrap().revision, rev);

    let out = primitivas::commit_aplicar(&f.journal(), op, &approval).unwrap();
    let receipt: commands::Receipt = serde_json::from_value(out["receipt"].clone()).unwrap();
    assert_eq!(receipt.revision, rev + 1, "una sola transacción");
    let view = commands::view(&f.journal()).unwrap();
    // Cada corte interior es un límite real de clip en la pista.
    let limites: Vec<i64> = view
        .document
        .sequence
        .tracks
        .iter()
        .filter(|t| t.role == douno_core::project_v2::Role::Video)
        .flat_map(|t| t.items.iter().map(|i| i.timeline.start.ticks))
        .collect();
    for corte in &cortes {
        assert!(limites.contains(corte), "corte {corte} no es límite: {limites:?}");
    }
    assert_eq!(view.document.sequence.frames, 360, "los splits no cambian la duración");
    // Iris como capa de ajuste aplicada sobre toda la secuencia.
    let capas = view.document.settings["_edit_color_adjustments_v1"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(capas.len(), 1);
    assert_eq!(capas[0]["start"], 0);
    assert_eq!(capas[0]["end"], 360);
    assert!(capas[0]["id"].as_str().unwrap().starts_with("corrientes:"));
    // Ganancia de Sonido como mezcla journalada.
    let mezcla = primitivas::mezcla(&view.document).unwrap().unwrap();
    assert_eq!(mezcla.gain_db, 7.0);
    println!("corrientes aplicadas: cortes {cortes:?}, capa Iris, ganancia +7 dB");

    request(&f, rev + 1, "undo-corrientes", commands::Action::Undo);
    assert_eq!(commands::status(&f.journal()).unwrap().document_sha256, before.document_sha256);
    request(&f, rev + 2, "redo-corrientes", commands::Action::Redo);
    assert_eq!(commands::status(&f.journal()).unwrap().document_sha256, receipt.document_sha256);
}

#[test]
fn estilo_gradual_y_compresion_aplicadas_en_una_transaccion() {
    // Tercera ola: las abstenciones de la segunda ola por transición
    // gradual y compresión sugerida se cierran — el plan aplica
    // puentes Dissolve aprobados y la cadena DSP de compresión con
    // umbral declarado, en la misma transacción, con undo exacto.
    let f = demo("gradual");
    let rojo = vec![200u8, 40, 40].repeat(16 * 16);
    let azul = vec![40u8, 40, 200].repeat(16 * 16);
    let verde = vec![40u8, 200, 40].repeat(16 * 16);
    let frames: Vec<douno_style_reference::Frame> = (0..180)
        .map(|i| douno_style_reference::Frame {
            rgb: if i < 60 { &rojo } else if i < 120 { &azul } else { &verde },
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
    let mut profile = douno_style_reference::StyleProfile::from_analysis("disuelve", &analysis);
    // Referencia con disolvencias de 0,5 s y dinámica estrecha (LRA 4)
    // frente a material ancho (LRA 12): compresión 3:1 sugerida.
    profile.transitions.cut_fraction = 0.0;
    profile.transitions.dissolve_fraction = 1.0;
    profile.transitions.fade_fraction = 0.0;
    profile.transitions.mean_gradual_duration_s = 0.5;
    profile.audio.integrated_lufs = Some(-16.0);
    profile.audio.loudness_range_lu = Some(4.0);
    profile.audio.sample_peak_dbfs = Some(-3.0);
    let material = serde_json::json!({
        "clips": [
            {"id": RED, "duration_s": 5.0, "mean_color": {"r": 0.7, "g": 0.2, "b": 0.2}, "palette": [], "energy": 0.5},
            {"id": BLUE, "duration_s": 3.0, "mean_color": {"r": 0.2, "g": 0.2, "b": 0.7}, "palette": [], "energy": 0.5},
            {"id": GREEN, "duration_s": 4.0, "mean_color": {"r": 0.2, "g": 0.7, "b": 0.2}, "palette": [], "energy": 0.5}
        ],
        "source_audio": {"integrated_lufs": -23.0, "loudness_range_lu": 12.0, "sample_peak_dbfs": -9.0, "crest_factor_db": 12.0},
        "source_mean": {"r": 0.37, "g": 0.37, "b": 0.37},
        "source_luma_std": 0.2,
        "target_duration_s": 6.0
    });
    let op = primitivas::op_estilo(&serde_json::to_value(&profile).unwrap(), &material).unwrap();
    let rev = preparar(&f);
    let before = commands::status(&f.journal()).unwrap();
    let preview = primitivas::preview_aplicar(&f.journal(), &op).unwrap();
    assert_eq!(preview["califica"], true, "{preview}");
    let transiciones = preview["aplicacion"]["transiciones"].as_array().unwrap();
    assert_eq!(transiciones.len(), 2, "{transiciones:?}");
    assert!(transiciones.iter().all(|t| t["kind"] == "Dissolve" && t["duracion_frames"] == 15));
    // Umbral declarado: LUFS propio -23 + LRA objetivo 4/2 = -21 dBFS.
    assert_eq!(preview["aplicacion"]["compresion"]["ratio"], 3.0);
    assert_eq!(preview["aplicacion"]["compresion"]["umbral_dbfs"], -21.0);
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    let out = primitivas::commit_aplicar(&f.journal(), op, &approval).unwrap();
    let receipt: commands::Receipt = serde_json::from_value(out["receipt"].clone()).unwrap();
    assert_eq!(receipt.revision, rev + 1, "una sola transacción");
    // Registros: plan + 2 transiciones + compresión, con motivos.
    let lista = primitivas::list(&f.journal()).unwrap();
    let regs = lista["primitivas"].as_array().unwrap();
    let clases: Vec<&str> = regs.iter().map(|r| r["clase"].as_str().unwrap()).collect();
    assert_eq!(clases.iter().filter(|c| **c == "transition").count(), 2, "{clases:?}");
    assert_eq!(clases.iter().filter(|c| **c == "audio_cleanup").count(), 1, "{clases:?}");
    let limpieza = regs.iter().find(|r| r["clase"] == "audio_cleanup").unwrap();
    assert_eq!(limpieza["payload"]["dsp"]["compressor"]["enabled"], true);
    assert_eq!(limpieza["payload"]["dsp"]["compressor"]["ratio"], 3.0);
    assert_eq!(limpieza["payload"]["dsp"]["compressor"]["threshold_db"], -21.0);
    assert!(limpieza["motivos"].as_array().unwrap().iter()
        .any(|m| m.as_str().unwrap().contains("umbral declarado")));
    // Puentes reales en el documento (validate_all los exige).
    let view = commands::view(&f.journal()).unwrap();
    let bridges = &view.document.settings["_edit_bridges_v1"];
    assert!(bridges.get(RED).is_some(), "{bridges}");
    assert!(bridges.get(BLUE).is_some(), "{bridges}");
    println!("gradual+compresión: 2 puentes Dissolve 15f, compresor 3:1 @ -21 dBFS, una transacción");
    // Undo exacto y redo.
    request(&f, rev + 1, "undo-gradual", commands::Action::Undo);
    assert_eq!(commands::status(&f.journal()).unwrap().document_sha256, before.document_sha256);
    request(&f, rev + 2, "redo-gradual", commands::Action::Redo);
    assert_eq!(commands::status(&f.journal()).unwrap().document_sha256, receipt.document_sha256);
}
